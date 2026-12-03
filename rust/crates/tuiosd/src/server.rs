//! TLS WebSocket gateway: authenticates a device, then streams the tab it is
//! looking at (with the tab bar on the top row) and feeds its input in.
//!
//! Tabs are shared by every client (the laptop and the Boox see the same
//! sessions), but each client picks its own current tab.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use futures_util::{SinkExt, StreamExt};
use rand_core::{OsRng, RngCore};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;
use tuios_proto::grid::Screen;
use tuios_proto::{
    auth_payload, decode, encode, mods, Auth, AuthError, Cell, CertFingerprint, ClientMsg, Key,
    ServerMsg, Style, PROTO_VERSION,
};

use crate::auth::{self, ResumeTokens, TlsIdentity};
use crate::config::Config;
use crate::session::{Session, SessionEvent, SessionSpec};

/// How long a client has to answer the challenge. Long enough for the
/// fingerprint prompt on the Boox.
const HELLO_TIMEOUT: Duration = Duration::from_secs(120);
/// How often a connection checks that its device hasn't been revoked.
const REVOKE_CHECK: Duration = Duration::from_secs(5);

pub struct Server {
    pub tabs: Vec<Arc<Session>>,
    pub state_dir: PathBuf,
    pub tls: TlsAcceptor,
    pub cert: CertFingerprint,
    pub resume: ResumeTokens,
}

impl Server {
    /// Starts every tab's program and loads (or makes) the TLS identity.
    pub fn start(cfg: &Config) -> Result<Arc<Server>> {
        let TlsIdentity {
            config,
            fingerprint,
        } = auth::load_or_create_tls(&cfg.state_dir)?;
        let tabs = cfg
            .tabs
            .iter()
            .map(|t| Session::start(SessionSpec::from_tab(cfg, t), 80, 23))
            .collect::<Result<Vec<_>>>()?;
        Ok(Arc::new(Server {
            tabs,
            state_dir: cfg.state_dir.clone(),
            tls: TlsAcceptor::from(config),
            cert: fingerprint,
            resume: ResumeTokens::new(Duration::from_secs(cfg.resume_hours.max(1) * 3600)),
        }))
    }

    pub async fn serve(self: Arc<Self>, listener: TcpListener) -> Result<()> {
        loop {
            let (stream, peer) = listener.accept().await?;
            let _ = stream.set_nodelay(true);
            let server = self.clone();
            tokio::spawn(async move {
                let result = async {
                    let tls =
                        tokio::time::timeout(Duration::from_secs(10), server.tls.accept(stream))
                            .await
                            .context("TLS handshake timed out")?
                            .context("TLS handshake")?;
                    let ws = tokio_tungstenite::accept_async(tls)
                        .await
                        .context("websocket handshake")?;
                    server.handle(ws).await
                }
                .await;
                match result {
                    Ok(()) => log::info!("{peer}: disconnected"),
                    // A Boox going to sleep just drops the socket.
                    Err(e) if format!("{e:#}").contains("close_notify") => {
                        log::info!("{peer}: disconnected")
                    }
                    Err(e) => log::warn!("{peer}: {e:#}"),
                }
            });
        }
    }

    /// Checks the Hello; returns the device's name and key.
    fn authenticate(
        &self,
        nonce: &[u8; 32],
        device: &str,
        auth: Auth,
    ) -> std::result::Result<(String, Vec<u8>), AuthError> {
        let payload = auth_payload(nonce, &self.cert);
        match auth {
            Auth::Key {
                public_key,
                signature,
            } => {
                let d = auth::find_device(&self.state_dir, &public_key)
                    .ok_or(AuthError::UnknownDevice)?;
                if !auth::verify_signature(&public_key, &payload, &signature) {
                    return Err(AuthError::BadSignature);
                }
                Ok((d.name, public_key))
            }
            Auth::Pair {
                public_key,
                signature,
                code_mac,
            } => {
                if !auth::verify_signature(&public_key, &payload, &signature) {
                    return Err(AuthError::BadSignature);
                }
                let name = auth::complete_pairing(
                    &self.state_dir,
                    device,
                    nonce,
                    &self.cert,
                    &public_key,
                    &code_mac,
                )?;
                log::info!("paired new device {name:?}");
                Ok((name, public_key))
            }
            Auth::Resume { token } => {
                let key = self.resume.check(&token).ok_or(AuthError::ResumeExpired)?;
                let d = auth::find_device(&self.state_dir, &key).ok_or(AuthError::UnknownDevice)?;
                Ok((d.name, key))
            }
        }
    }

    async fn handle<S>(&self, mut ws: WebSocketStream<S>) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let mut nonce = [0u8; 32];
        OsRng.fill_bytes(&mut nonce);
        ws.send(Message::binary(encode(&ServerMsg::Challenge { nonce })))
            .await?;

        let hello = tokio::time::timeout(HELLO_TIMEOUT, ws.next())
            .await
            .context("no hello")?;
        let bytes = match hello {
            Some(Ok(Message::Binary(b))) => b,
            _ => bail!("expected a binary hello"),
        };
        let ClientMsg::Hello {
            proto,
            device,
            cols,
            rows,
            auth,
        } = decode::<ClientMsg>(&bytes).context("bad hello")?
        else {
            bail!("first message was not a hello");
        };
        let result = if proto != PROTO_VERSION {
            Err(AuthError::Protocol)
        } else {
            self.authenticate(&nonce, &device, auth)
        };
        let (name, key) = match result {
            Ok(v) => v,
            Err(e) => {
                ws.send(Message::binary(encode(&ServerMsg::Denied(e))))
                    .await
                    .ok();
                bail!("refused {device:?}: {e:?}");
            }
        };
        log::info!("device {name:?} connected at {cols}x{rows}");
        ws.send(Message::binary(encode(&ServerMsg::Welcome {
            server: format!("tuiosd {}", env!("CARGO_PKG_VERSION")),
            device: name.clone(),
            resume: self.resume.issue(&key),
            resume_secs: self.resume.ttl().as_secs(),
        })))
        .await?;

        let mut view = View::new(&self.tabs, cols, rows);
        let mut revoke_check = tokio::time::interval(REVOKE_CHECK);
        let mut bar_check = tokio::time::interval(Duration::from_secs(1));
        loop {
            let session = self.tabs[view.active].clone();
            tokio::select! {
                changed = view.screens[view.active].changed() => {
                    if changed.is_err() {
                        break;
                    }
                    view.screens[view.active].borrow_and_update();
                    if let Some(f) = view.frame() {
                        ws.send(Message::binary(encode(&ServerMsg::Frame(f)))).await?;
                    }
                }
                ev = view.events.recv() => {
                    let msg = match ev {
                        Ok(SessionEvent::Bell) => {
                            view.seen_bells[view.active] = session.bells();
                            ServerMsg::Bell
                        }
                        Ok(SessionEvent::Exited(status)) => ServerMsg::Exited { status },
                        Ok(SessionEvent::Clipboard(text)) => ServerMsg::Clipboard(text),
                        Err(broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(broadcast::error::RecvError::Closed) => break,
                    };
                    ws.send(Message::binary(encode(&msg))).await?;
                }
                _ = bar_check.tick() => {
                    // A background tab rang its bell (Claude Code waiting for you).
                    if view.refresh_marks() {
                        if let Some(f) = view.frame() {
                            ws.send(Message::binary(encode(&ServerMsg::Frame(f)))).await?;
                        }
                    }
                }
                _ = revoke_check.tick() => {
                    if auth::find_device(&self.state_dir, &key).is_none() {
                        log::info!("device {name:?} was revoked; closing");
                        ws.send(Message::binary(encode(&ServerMsg::Denied(AuthError::UnknownDevice)))).await.ok();
                        break;
                    }
                }
                incoming = ws.next() => {
                    let bytes = match incoming {
                        Some(Ok(Message::Binary(b))) => b,
                        Some(Ok(Message::Ping(p))) => { ws.send(Message::Pong(p)).await?; continue; }
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Ok(_)) => continue,
                        Some(Err(e)) => return Err(e.into()),
                    };
                    let msg = match decode::<ClientMsg>(&bytes) {
                        Ok(m) => m,
                        Err(e) => { log::warn!("device {name:?}: undecodable message: {e}"); continue; }
                    };
                    let reply = view.dispatch(msg);
                    if let Some(r) = reply {
                        ws.send(Message::binary(encode(&r))).await?;
                    }
                    // Switching tabs repaints at once rather than waiting for output.
                    if view.needs_frame {
                        if let Some(f) = view.frame() {
                            ws.send(Message::binary(encode(&ServerMsg::Frame(f)))).await?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// One client's view: which tab it shows, at what size, and what it was last
/// sent, so each frame only carries the rows that changed.
struct View {
    tabs: Vec<Arc<Session>>,
    active: usize,
    cols: u16,
    rows: u16,
    screens: Vec<watch::Receiver<Arc<Screen>>>,
    events: broadcast::Receiver<SessionEvent>,
    /// Bell count per tab when this client last looked at it.
    seen_bells: Vec<u64>,
    marked: Vec<bool>,
    last: Option<Screen>,
    next_id: u64,
    needs_frame: bool,
}

impl View {
    fn new(tabs: &[Arc<Session>], cols: u16, rows: u16) -> View {
        let screens = tabs.iter().map(|t| t.subscribe().0).collect();
        let seen_bells = tabs.iter().map(|t| t.bells()).collect();
        let mut v = View {
            tabs: tabs.to_vec(),
            active: 0,
            cols,
            rows,
            screens,
            events: tabs[0].subscribe().1,
            seen_bells,
            marked: vec![false; tabs.len()],
            last: None,
            next_id: 1,
            needs_frame: true,
        };
        v.select(0);
        v
    }

    fn select(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.active = i;
        self.events = self.tabs[i].subscribe().1;
        self.seen_bells[i] = self.tabs[i].bells();
        self.marked[i] = false;
        // The newest viewer decides a tab's size, like tmux's "latest".
        self.tabs[i].resize(self.cols, self.rows.saturating_sub(1).max(1));
        // A full frame gives the E-ink one clean refresh on a tab switch.
        self.last = None;
        self.needs_frame = true;
        self.screens[i].mark_changed();
    }

    fn refresh_marks(&mut self) -> bool {
        let mut changed = false;
        for (i, t) in self.tabs.iter().enumerate() {
            let m = i != self.active && t.bells() > self.seen_bells[i];
            if m != self.marked[i] {
                self.marked[i] = m;
                changed = true;
            }
        }
        changed
    }

    /// Tab-bar labels with the columns each one covers.
    fn labels(&self) -> Vec<(String, u16, u16)> {
        let mut out = Vec::new();
        let mut col = 0u16;
        for (i, t) in self.tabs.iter().enumerate() {
            let mark = if self.marked[i] { "!" } else { "" };
            let text = format!(" {} {}{} ", i + 1, t.name(), mark);
            let w = text.chars().count() as u16;
            out.push((text, col, col + w));
            col += w + 1;
        }
        out
    }

    /// The tab's screen below a tab bar.
    fn compose(&self) -> Screen {
        let inner = self.screens[self.active].borrow().clone();
        let mut screen = Screen::new(inner.cols, inner.rows + 1);
        let bar = screen.row_mut(0);
        for (i, (text, start, _)) in self.labels().into_iter().enumerate() {
            let style = if i == self.active {
                Style {
                    flags: Style::INVERSE | Style::BOLD,
                    ..Style::default()
                }
            } else {
                Style::default()
            };
            for (k, ch) in text.chars().enumerate() {
                if let Some(cell) = bar.get_mut(start as usize + k) {
                    *cell = Cell { ch, style };
                }
            }
            if let Some(cell) = bar.get_mut(start as usize + text.chars().count()) {
                *cell = Cell {
                    ch: '│',
                    style: Style::default(),
                };
            }
        }
        for r in 0..inner.rows {
            screen.row_mut(r + 1).copy_from_slice(inner.row(r));
        }
        screen.cursor = inner.cursor.map(|(c, r)| (c, r + 1));
        screen
    }

    fn frame(&mut self) -> Option<tuios_proto::Frame> {
        self.needs_frame = false;
        let screen = self.compose();
        if self.last.as_ref() == Some(&screen) {
            return None;
        }
        let f = screen.diff(self.last.as_ref(), self.next_id);
        self.next_id += 1;
        self.last = Some(screen);
        Some(f)
    }

    fn dispatch(&mut self, msg: ClientMsg) -> Option<ServerMsg> {
        let session = self.tabs[self.active].clone();
        match msg {
            // Ctrl+1..9 switch tabs (the Boox grabs F-keys and Alt+digit).
            ClientMsg::Key {
                key: Key::Char(c @ '1'..='9'),
                mods: m,
            } if m & !mods::SHIFT == mods::CTRL
                && (c as usize - '1' as usize) < self.tabs.len() =>
            {
                self.select(c as usize - '1' as usize)
            }
            ClientMsg::SelectTab(i) => self.select(i as usize),
            ClientMsg::Key { key, mods } => session.key(key, mods),
            ClientMsg::Text(t) => session.text(&t),
            ClientMsg::Paste(t) => session.paste(&t),
            ClientMsg::Resize { cols, rows } => {
                self.cols = cols;
                self.rows = rows;
                session.resize(cols, rows.saturating_sub(1).max(1));
            }
            ClientMsg::Scroll { lines } => session.scroll(lines),
            ClientMsg::Tap { col, row: 0 } => {
                if let Some(i) = self
                    .labels()
                    .iter()
                    .position(|(_, s, e)| (*s..*e).contains(&col))
                {
                    self.select(i);
                }
            }
            ClientMsg::Tap { col, row } => session.tap(col, row - 1),
            ClientMsg::CopyScreen => return Some(ServerMsg::Clipboard(session.screen_text())),
            ClientMsg::Ack { .. } | ClientMsg::Hello { .. } => {}
        }
        None
    }
}
