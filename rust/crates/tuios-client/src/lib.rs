//! Thin-client core shared by the Boox app and the laptop app.
//!
//! [`Client`] keeps a WebSocket to `tuiosd` open (reconnecting after sleep or
//! Wi-Fi drops), [`Model`] holds the cell grid and which rows need repainting,
//! and [`render::Renderer`] draws those rows into a pixel buffer.

pub mod render;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::Connector;
use tuios_proto::{
    auth_payload, decode, encode, pair_mac, sha256, Auth, AuthError, CertFingerprint, ClientMsg,
    Frame, Screen, ServerMsg, PROTO_VERSION,
};

/// Signs an auth payload with the device key (ECDSA P-256 / SHA-256, DER).
pub type Signer = Arc<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

#[derive(Clone)]
pub struct ClientConfig {
    /// e.g. `wss://100.64.0.1:7420`
    pub url: String,
    /// The server certificate's SHA-256, pinned at pairing. `None` only while
    /// pairing with a typed code; the code then vouches for the certificate.
    pub cert: Option<CertFingerprint>,
    /// Device name for the server's list, e.g. "boox".
    pub device: String,
    /// SubjectPublicKeyInfo DER of the device key.
    pub public_key: Vec<u8>,
    /// Set for the first connection of a new device (from `tuiosd pair`).
    pub pair_code: Option<String>,
    /// Signs straight away (the laptop's file key). Without one, the client
    /// asks the app with [`Event::NeedSignature`] (the Boox's fingerprint).
    pub signer: Option<Signer>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Connected {
        server: String,
        device: String,
    },
    Disconnected {
        reason: String,
    },
    Frame(Frame),
    Bell,
    Exited(String),
    /// Put this on the device clipboard.
    Clipboard(String),
    /// Sign this payload with the device key and answer with
    /// [`Client::signature`] (None if the user cancelled).
    NeedSignature(Vec<u8>),
    /// Pairing worked: save this certificate fingerprint and stop sending the
    /// pairing code.
    Paired {
        cert: CertFingerprint,
    },
    /// Disconnected until [`Client::unlock`] (screen off, cancelled prompt).
    Locked,
    /// The server refused us (not paired, revoked, certificate changed).
    /// Retried only on [`Client::unlock`].
    Fatal(String),
}

enum Ctl {
    Send(ClientMsg),
    Signature(Option<Vec<u8>>),
    Lock,
    Unlock,
}

/// Handle to the connection thread. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    tx: mpsc::UnboundedSender<Ctl>,
    size: Arc<Mutex<(u16, u16)>>,
}

impl Client {
    /// Starts the connection thread. `on_event` runs on that thread. With
    /// `locked`, nothing connects until [`Client::unlock`].
    pub fn spawn(
        cfg: ClientConfig,
        cols: u16,
        rows: u16,
        locked: bool,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> Client {
        let (tx, rx) = mpsc::unbounded_channel();
        let size = Arc::new(Mutex::new((cols, rows)));
        let s = size.clone();
        std::thread::Builder::new()
            .name("tuios-net".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tokio runtime");
                rt.block_on(run(cfg, s, rx, locked, on_event));
            })
            .expect("spawn network thread");
        Client { tx, size }
    }

    pub fn send(&self, msg: ClientMsg) {
        if let ClientMsg::Resize { cols, rows } = msg {
            *self.size.lock().unwrap() = (cols, rows);
        }
        let _ = self.tx.send(Ctl::Send(msg));
    }

    /// Answers [`Event::NeedSignature`].
    pub fn signature(&self, sig: Option<Vec<u8>>) {
        let _ = self.tx.send(Ctl::Signature(sig));
    }

    /// Disconnects and forgets the resume token: the next connection needs a
    /// fresh signature (fingerprint). Used when the screen turns off.
    pub fn lock(&self) {
        let _ = self.tx.send(Ctl::Lock);
    }

    /// Connects now (after a lock, a refusal, or to skip a reconnect wait).
    pub fn unlock(&self) {
        let _ = self.tx.send(Ctl::Unlock);
    }
}

struct State {
    cfg: ClientConfig,
    resume: Option<Vec<u8>>,
}

enum End {
    /// Every Client handle is gone.
    Quit,
    Locked,
    Fatal(String),
    /// Reason, and whether we had got as far as a Welcome.
    Lost(String, bool),
    /// The resume token was refused; sign instead, straight away.
    Resign,
}

async fn run(
    cfg: ClientConfig,
    size: Arc<Mutex<(u16, u16)>>,
    mut rx: mpsc::UnboundedReceiver<Ctl>,
    mut locked: bool,
    on_event: impl Fn(Event),
) {
    let mut st = State { cfg, resume: None };
    let mut backoff = Duration::from_millis(500);
    loop {
        if locked {
            st.resume = None;
            on_event(Event::Locked);
            if !wait_for_unlock(&mut rx).await {
                return;
            }
            locked = false;
            backoff = Duration::from_millis(500);
        }
        let wait = match session(&mut st, &size, &mut rx, &on_event).await {
            End::Quit => return,
            End::Locked => {
                locked = true;
                continue;
            }
            End::Resign => {
                st.resume = None;
                continue;
            }
            End::Fatal(msg) => {
                on_event(Event::Fatal(msg));
                if !wait_for_unlock(&mut rx).await {
                    return;
                }
                continue;
            }
            End::Lost(reason, was_connected) => {
                on_event(Event::Disconnected { reason });
                if was_connected {
                    backoff = Duration::from_millis(500);
                }
                backoff
            }
        };
        // Input typed while offline would land in the wrong place later; drop
        // it. A pending resize is kept in `size` and sent with the next Hello.
        let sleep = tokio::time::sleep(wait);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                m = rx.recv() => match m {
                    None => return,
                    Some(Ctl::Lock) => { locked = true; break }
                    Some(Ctl::Unlock) => break,
                    Some(_) => {}
                },
            }
        }
        backoff = (backoff * 2).min(Duration::from_secs(10));
    }
}

/// Returns false if the app went away.
async fn wait_for_unlock(rx: &mut mpsc::UnboundedReceiver<Ctl>) -> bool {
    loop {
        match rx.recv().await {
            None => return false,
            Some(Ctl::Unlock) => return true,
            Some(_) => {}
        }
    }
}

/// Accepts exactly the pinned certificate, or (while pairing with a typed
/// code) any certificate, remembering which one it saw.
#[derive(Debug)]
struct Pin {
    want: Option<CertFingerprint>,
    seen: Mutex<Option<CertFingerprint>>,
    mismatch: AtomicBool,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fp = sha256(end_entity.as_ref());
        if self.want.is_some_and(|w| w != fp) {
            self.mismatch.store(true, Ordering::Relaxed);
            return Err(rustls::Error::General(
                "server certificate does not match the pinned one".into(),
            ));
        }
        *self.seen.lock().unwrap() = Some(fp);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

async fn session(
    st: &mut State,
    size: &Mutex<(u16, u16)>,
    rx: &mut mpsc::UnboundedReceiver<Ctl>,
    on_event: &impl Fn(Event),
) -> End {
    let lost = |e: &dyn std::fmt::Display, c: bool| End::Lost(e.to_string(), c);
    if st.cfg.cert.is_none() && st.cfg.pair_code.is_none() {
        return End::Fatal("not paired yet: run tuiosd pair on the Olares".into());
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let pin = Arc::new(Pin {
        want: st.cfg.cert,
        seen: Mutex::new(None),
        mismatch: AtomicBool::new(false),
        provider: provider.clone(),
    });
    let tls = match rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
    {
        Ok(b) => b
            .dangerous()
            .with_custom_certificate_verifier(pin.clone())
            .with_no_client_auth(),
        Err(e) => return End::Fatal(e.to_string()),
    };
    let connect = tokio_tungstenite::connect_async_tls_with_config(
        st.cfg.url.as_str(),
        None,
        true,
        Some(Connector::Rustls(Arc::new(tls))),
    );
    let mut ws = match tokio::time::timeout(Duration::from_secs(10), connect).await {
        Err(_) => return lost(&"connection timed out", false),
        Ok(Err(_)) if pin.mismatch.load(Ordering::Relaxed) => {
            return End::Fatal("the server's certificate changed; pair this device again".into())
        }
        Ok(Err(e)) => return lost(&e, false),
        Ok(Ok((ws, _))) => ws,
    };
    let Some(cert) = *pin.seen.lock().unwrap() else {
        return lost(&"no server certificate", false);
    };

    // Challenge, then Hello.
    let nonce = match tokio::time::timeout(Duration::from_secs(10), ws.next()).await {
        Ok(Some(Ok(Message::Binary(b)))) => match decode::<ServerMsg>(&b) {
            Ok(ServerMsg::Challenge { nonce }) => nonce,
            Ok(ServerMsg::Denied(e)) => return End::Fatal(e.describe().into()),
            _ => return End::Fatal("unexpected first message; update tuiosd".into()),
        },
        Ok(Some(Err(e))) => return lost(&e, false),
        _ => return lost(&"no challenge from the server", false),
    };
    let auth = if let Some(token) = st.resume.clone() {
        Auth::Resume { token }
    } else {
        let payload = auth_payload(&nonce, &cert);
        let signature = match &st.cfg.signer {
            Some(sign) => sign(&payload),
            None => {
                on_event(Event::NeedSignature(payload));
                match wait_for_signature(rx).await {
                    Sig::Signed(s) => s,
                    Sig::Cancelled | Sig::Lock => return End::Locked,
                    Sig::Quit => return End::Quit,
                }
            }
        };
        let public_key = st.cfg.public_key.clone();
        match &st.cfg.pair_code {
            Some(code) => Auth::Pair {
                code_mac: pair_mac(code, &nonce, &cert, &public_key),
                public_key,
                signature,
            },
            None => Auth::Key {
                public_key,
                signature,
            },
        }
    };
    let (cols, rows) = *size.lock().unwrap();
    let hello = ClientMsg::Hello {
        proto: PROTO_VERSION,
        device: st.cfg.device.clone(),
        cols,
        rows,
        auth,
    };
    if let Err(e) = ws.send(Message::binary(encode(&hello))).await {
        return lost(&e, false);
    }

    let mut connected = false;
    let mut ping = tokio::time::interval(Duration::from_secs(15));
    loop {
        tokio::select! {
            incoming = ws.next() => {
                let bytes = match incoming {
                    Some(Ok(Message::Binary(b))) => b,
                    Some(Ok(Message::Close(_))) | None => return lost(&"server closed the connection", connected),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return lost(&e, connected),
                };
                let msg: ServerMsg = match decode(&bytes) {
                    Ok(m) => m,
                    Err(e) => { log::warn!("undecodable server message: {e}"); continue; }
                };
                match msg {
                    ServerMsg::Welcome { server, device, resume, .. } => {
                        connected = true;
                        st.resume = Some(resume);
                        if st.cfg.pair_code.take().is_some() {
                            st.cfg.cert = Some(cert);
                            on_event(Event::Paired { cert });
                        }
                        on_event(Event::Connected { server, device });
                        // The size may have changed between Hello and now.
                        let (c, r) = *size.lock().unwrap();
                        if (c, r) != (cols, rows) {
                            let m = ClientMsg::Resize { cols: c, rows: r };
                            if let Err(e) = ws.send(Message::binary(encode(&m))).await {
                                return lost(&e, true);
                            }
                        }
                    }
                    ServerMsg::Denied(AuthError::ResumeExpired) => return End::Resign,
                    ServerMsg::Denied(e) => return End::Fatal(e.describe().into()),
                    ServerMsg::Frame(f) => {
                        let id = f.id;
                        on_event(Event::Frame(f));
                        let ack = ClientMsg::Ack { frame: id };
                        if let Err(e) = ws.send(Message::binary(encode(&ack))).await {
                            return lost(&e, connected);
                        }
                    }
                    ServerMsg::Bell => on_event(Event::Bell),
                    ServerMsg::Exited { status } => on_event(Event::Exited(status)),
                    ServerMsg::Clipboard(text) => on_event(Event::Clipboard(text)),
                    ServerMsg::Error(e) => log::warn!("server error: {e}"),
                    ServerMsg::Challenge { .. } => {}
                }
            }
            out = rx.recv() => match out {
                None => return End::Quit,
                Some(Ctl::Lock) => {
                    let _ = ws.close(None).await;
                    return End::Locked;
                }
                Some(Ctl::Send(m)) => {
                    if let Err(e) = ws.send(Message::binary(encode(&m))).await {
                        return lost(&e, connected);
                    }
                }
                Some(Ctl::Signature(_)) | Some(Ctl::Unlock) => {}
            },
            _ = ping.tick() => {
                if let Err(e) = ws.send(Message::Ping(Vec::new().into())).await {
                    return lost(&e, connected);
                }
            }
        }
    }
}

enum Sig {
    Signed(Vec<u8>),
    Cancelled,
    Lock,
    Quit,
}

async fn wait_for_signature(rx: &mut mpsc::UnboundedReceiver<Ctl>) -> Sig {
    let deadline = tokio::time::sleep(Duration::from_secs(110));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            _ = &mut deadline => return Sig::Cancelled,
            m = rx.recv() => match m {
                None => return Sig::Quit,
                Some(Ctl::Signature(Some(s))) => return Sig::Signed(s),
                Some(Ctl::Signature(None)) => return Sig::Cancelled,
                Some(Ctl::Lock) => return Sig::Lock,
                // Resizes are already in `size`; other input is dropped.
                Some(Ctl::Send(_)) | Some(Ctl::Unlock) => {}
            },
        }
    }
}

/// Screen state plus what the UI still has to paint.
#[derive(Debug, Default)]
pub struct Model {
    pub screen: Option<Screen>,
    /// Rows changed since the last paint.
    pub dirty_rows: Vec<u16>,
    /// Repaint everything (new size, banner went away, wake from sleep).
    pub full_redraw: bool,
    /// Connection banner text, None while connected.
    pub banner: Option<String>,
    pub bells: u32,
}

impl Model {
    pub fn new() -> Model {
        Model {
            banner: Some("connecting…".into()),
            full_redraw: true,
            ..Default::default()
        }
    }

    pub fn handle(&mut self, ev: Event) {
        match ev {
            Event::Frame(f) => {
                let screen = self
                    .screen
                    .get_or_insert_with(|| Screen::new(f.cols, f.rows));
                let old_cursor = screen.cursor;
                let size_changed = (screen.cols, screen.rows) != (f.cols, f.rows);
                let touched = screen.apply(&f);
                if f.full || size_changed {
                    self.full_redraw = true;
                } else {
                    self.dirty_rows.extend(touched);
                    // Repaint the rows the cursor left and entered.
                    for c in [old_cursor, screen.cursor].into_iter().flatten() {
                        self.dirty_rows.push(c.1);
                    }
                }
            }
            Event::Connected { .. } => {
                self.banner = None;
                self.full_redraw = true;
            }
            Event::NeedSignature(_) => {
                self.banner = Some("Locked. Touch the fingerprint sensor to unlock.".into());
                self.dirty_rows.push(0);
            }
            Event::Locked => {
                self.banner = Some("Locked. Tap to unlock with your fingerprint.".into());
                // Nothing of the session stays on the (always visible) E-ink.
                self.screen = None;
                self.full_redraw = true;
            }
            Event::Clipboard(_) | Event::Paired { .. } => {}
            Event::Disconnected { reason } => {
                self.banner = Some(format!("offline: {reason}. Reconnecting…"));
                self.dirty_rows.push(0);
            }
            Event::Fatal(msg) => {
                self.banner = Some(format!("Refused: {msg}. Tap to retry."));
                self.dirty_rows.push(0);
            }
            Event::Exited(status) => {
                log::info!("session program exited ({status}); server restarts it")
            }
            Event::Bell => self.bells += 1,
        }
    }

    /// Takes the pending rows, sorted and deduplicated. `None` = repaint all.
    pub fn take_dirty(&mut self) -> Option<Vec<u16>> {
        if std::mem::take(&mut self.full_redraw) {
            self.dirty_rows.clear();
            return None;
        }
        let mut rows = std::mem::take(&mut self.dirty_rows);
        rows.sort_unstable();
        rows.dedup();
        Some(rows)
    }

    /// Paints what changed into `target`; returns the changed rectangle.
    pub fn paint(&mut self, r: &mut render::Renderer, target: &mut render::Target) -> render::Rect {
        let dirty = self.take_dirty();
        let mut rect = render::Rect::default();
        match (&self.screen, dirty) {
            (Some(s), None) => {
                rect = r.clear(target);
                let all: Vec<u16> = (0..s.rows).collect();
                r.draw_rows(target, s, &all);
            }
            (Some(s), Some(rows)) => rect = r.draw_rows(target, s, &rows),
            (None, None) => rect = r.clear(target),
            (None, Some(_)) => {}
        }
        if let Some(text) = &self.banner {
            rect = rect.union(r.draw_banner(target, text));
        }
        rect
    }
}
