//! TLS WebSocket gateway: authenticates a device, then streams the tab it is
//! looking at (with the tab bar on the top row) and feeds its input in.
//!
//! Tabs are shared by every client (the laptop and the Boox see the same
//! sessions), but each client picks its own current tab.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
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
use crate::config::{Config, PanelsConfig};
use crate::panels::{self, PanelLine, PanelRx};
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
    pub panels: PanelsConfig,
    pub metrics: PanelRx,
    pub agents: PanelRx,
    /// Which panels each device had open, so a reconnect keeps them.
    open_panels: Mutex<HashMap<String, (bool, bool)>>,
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
        let width = cfg.panels.width as usize;
        let (mtx, metrics) = panels::channel(vec![
            PanelLine::bold("Olares One"),
            PanelLine::dim("loading…"),
        ]);
        // The left panel is the metrics, then Apple Health below them.
        let (sys_tx, mut sys_rx) = panels::channel(vec![
            PanelLine::bold("Olares One"),
            PanelLine::dim("loading…"),
        ]);
        let (health_tx, mut health_rx) = panels::channel(vec![]);
        tokio::spawn(crate::metrics::run(cfg.metrics.clone(), width, sys_tx));
        tokio::spawn(crate::health::run(cfg.health.clone(), width, health_tx));
        tokio::spawn(async move {
            loop {
                let mut lines = sys_rx.borrow_and_update().lines.clone();
                let health = health_rx.borrow_and_update().lines.clone();
                if !health.is_empty() {
                    lines.push(PanelLine::plain(""));
                    lines.extend(health);
                }
                panels::publish(&mtx, lines);
                tokio::select! {
                    r = sys_rx.changed() => if r.is_err() { break },
                    r = health_rx.changed() => if r.is_err() { break },
                }
            }
        });
        let (atx, agents) = panels::channel(vec![PanelLine::bold("Claude Code")]);
        tokio::spawn(crate::agents::run(
            cfg.state_dir.clone(),
            cfg.hermes.clone(),
            width,
            atx,
        ));
        Ok(Arc::new(Server {
            tabs,
            state_dir: cfg.state_dir.clone(),
            tls: TlsAcceptor::from(config),
            cert: fingerprint,
            resume: ResumeTokens::new(Duration::from_secs(cfg.resume_hours.max(1) * 3600)),
            panels: cfg.panels.clone(),
            metrics,
            agents,
            open_panels: Mutex::new(HashMap::new()),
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

        let open = self
            .open_panels
            .lock()
            .unwrap()
            .get(&name)
            .copied()
            .unwrap_or((self.panels.metrics_open, self.panels.agents_open));
        let mut view = View::new(
            &self.tabs,
            cols,
            rows,
            Panels {
                width: self.panels.width,
                left_open: open.0,
                right_open: open.1,
                left: self.metrics.clone(),
                right: self.agents.clone(),
            },
        );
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
                changed = view.panels.left.changed(), if view.panels.left_open => {
                    if changed.is_err() { break; }
                    view.panels.left.borrow_and_update();
                    if let Some(f) = view.frame() {
                        ws.send(Message::binary(encode(&ServerMsg::Frame(f)))).await?;
                    }
                }
                changed = view.panels.right.changed(), if view.panels.right_open => {
                    if changed.is_err() { break; }
                    view.panels.right.borrow_and_update();
                    if let Some(f) = view.frame() {
                        ws.send(Message::binary(encode(&ServerMsg::Frame(f)))).await?;
                    }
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
                    let before = (view.panels.left_open, view.panels.right_open);
                    let reply = view.dispatch(msg);
                    let after = (view.panels.left_open, view.panels.right_open);
                    if before != after {
                        self.open_panels.lock().unwrap().insert(name.clone(), after);
                    }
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

/// The side panels one client sees.
struct Panels {
    width: u16,
    left_open: bool,
    right_open: bool,
    left: PanelRx,
    right: PanelRx,
}

/// Where things go across the screen's width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    left: u16,
    right: u16,
    /// First terminal column and the terminal's width.
    term_x: u16,
    term_cols: u16,
}

/// Fits the open panels beside a terminal at least `MIN_TERM` wide,
/// narrowing them first and dropping the right one if need be.
fn layout(cols: u16, width: u16, left_open: bool, right_open: bool) -> Layout {
    const MIN_TERM: u16 = 20;
    const MIN_PANEL: u16 = 16;
    let try_fit = |l: bool, r: bool| -> Option<(u16, u16)> {
        let n = l as u16 + r as u16;
        if n == 0 {
            return Some((0, 0));
        }
        // Each panel takes its width plus a separator column.
        let room = cols.saturating_sub(MIN_TERM) / n;
        let w = width.min(room.saturating_sub(1));
        (w >= MIN_PANEL).then_some((if l { w } else { 0 }, if r { w } else { 0 }))
    };
    let (left, right) = try_fit(left_open, right_open)
        .or_else(|| try_fit(left_open, false))
        .or_else(|| try_fit(false, right_open))
        .unwrap_or((0, 0));
    let term_x = if left > 0 { left + 1 } else { 0 };
    let used = term_x + if right > 0 { right + 1 } else { 0 };
    Layout {
        left,
        right,
        term_x,
        term_cols: cols.saturating_sub(used).max(2),
    }
}

/// One client's view: which tab it shows, at what size, which panels, and
/// what it was last sent, so each frame only carries the rows that changed.
struct View {
    tabs: Vec<Arc<Session>>,
    active: usize,
    cols: u16,
    rows: u16,
    panels: Panels,
    screens: Vec<watch::Receiver<Arc<Screen>>>,
    events: broadcast::Receiver<SessionEvent>,
    /// Bell count per tab when this client last looked at it.
    seen_bells: Vec<u64>,
    marked: Vec<bool>,
    last: Option<Screen>,
    next_id: u64,
    needs_frame: bool,
}

const BTN_METRICS: &str = " Metrics ";
const BTN_AGENTS: &str = " Agents ";

impl View {
    fn new(tabs: &[Arc<Session>], cols: u16, rows: u16, panels: Panels) -> View {
        let screens = tabs.iter().map(|t| t.subscribe().0).collect();
        let seen_bells = tabs.iter().map(|t| t.bells()).collect();
        let mut v = View {
            tabs: tabs.to_vec(),
            active: 0,
            cols,
            rows,
            panels,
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

    fn layout(&self) -> Layout {
        layout(
            self.cols,
            self.panels.width,
            self.panels.left_open,
            self.panels.right_open,
        )
    }

    /// Gives the current tab the terminal area's size.
    fn resize_active(&self) {
        let l = self.layout();
        self.tabs[self.active].resize(l.term_cols, self.rows.saturating_sub(1).max(1));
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
        self.resize_active();
        self.repaint();
    }

    /// A full frame next: the E-ink gets one clean refresh (tab switch,
    /// panel opened or closed).
    fn repaint(&mut self) {
        self.last = None;
        self.needs_frame = true;
        self.screens[self.active].mark_changed();
    }

    fn toggle(&mut self, left: bool) {
        if left {
            self.panels.left_open = !self.panels.left_open;
        } else {
            self.panels.right_open = !self.panels.right_open;
        }
        self.resize_active();
        self.repaint();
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

    /// Start columns of the Metrics and Agents buttons (right end of the bar).
    fn buttons(&self) -> (u16, u16) {
        let agents = self.cols.saturating_sub(BTN_AGENTS.len() as u16);
        let metrics = agents.saturating_sub(BTN_METRICS.len() as u16 + 1);
        (metrics, agents)
    }

    /// Tab bar, then the panels and the tab's screen side by side.
    fn compose(&self) -> Screen {
        let inner = self.screens[self.active].borrow().clone();
        let lay = self.layout();
        let mut screen = Screen::new(self.cols, self.rows.max(2));
        let inverse = Style {
            flags: Style::INVERSE | Style::BOLD,
            ..Style::default()
        };
        let put = |screen: &mut Screen, row: u16, col: u16, text: &str, style: Style, max: u16| {
            let r = screen.row_mut(row);
            let end = ((col + max) as usize).min(r.len());
            for (c, ch) in (col as usize..end).zip(text.chars()) {
                let ch = match unicode_width::UnicodeWidthChar::width(ch) {
                    Some(1) => ch,
                    _ => '?',
                };
                r[c] = Cell { ch, style };
            }
        };
        for (i, (text, start, _)) in self.labels().into_iter().enumerate() {
            let style = if i == self.active {
                inverse
            } else {
                Style::default()
            };
            let n = text.chars().count() as u16;
            put(&mut screen, 0, start, &text, style, n);
            put(&mut screen, 0, start + n, "│", Style::default(), 1);
        }
        let (bm, ba) = self.buttons();
        let style_of = |open: bool| if open { inverse } else { Style::default() };
        put(
            &mut screen,
            0,
            bm,
            BTN_METRICS,
            style_of(self.panels.left_open),
            9,
        );
        put(
            &mut screen,
            0,
            ba,
            BTN_AGENTS,
            style_of(self.panels.right_open),
            8,
        );

        let body = screen.rows - 1;
        let side = |screen: &mut Screen, rx: &PanelRx, x: u16, w: u16, sep: u16| {
            let panel = rx.borrow().clone();
            for r in 0..body {
                if let Some(line) = panel.lines.get(r as usize) {
                    put(screen, r + 1, x, &line.text, line.style, w);
                }
                put(screen, r + 1, sep, "│", Style::default(), 1);
            }
        };
        if lay.left > 0 {
            side(&mut screen, &self.panels.left, 0, lay.left, lay.left);
        }
        if lay.right > 0 {
            let x = self.cols - lay.right;
            side(&mut screen, &self.panels.right, x, lay.right, x - 1);
        }
        let w = (inner.cols.min(lay.term_cols)) as usize;
        for r in 0..inner.rows.min(body) {
            let dst = screen.row_mut(r + 1);
            let x = lay.term_x as usize;
            dst[x..x + w].copy_from_slice(&inner.row(r)[..w]);
        }
        screen.cursor = inner
            .cursor
            .filter(|(c, r)| *c < lay.term_cols && *r < body)
            .map(|(c, r)| (c + lay.term_x, r + 1));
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
            // Ctrl+Shift+M / Ctrl+Shift+A toggle the panels. The laptop folds
            // Shift into the letter; the Boox sends the Shift bit.
            ClientMsg::Key {
                key: Key::Char(c),
                mods: m,
            } if m & (mods::CTRL | mods::ALT) == mods::CTRL
                && (m & mods::SHIFT != 0 || c.is_ascii_uppercase())
                && matches!(c.to_ascii_lowercase(), 'm' | 'a') =>
            {
                self.toggle(c.eq_ignore_ascii_case(&'m'))
            }
            ClientMsg::SelectTab(i) => self.select(i as usize),
            ClientMsg::Key { key, mods } => session.key(key, mods),
            ClientMsg::Text(t) => session.text(&t),
            ClientMsg::Paste(t) => session.paste(&t),
            ClientMsg::Resize { cols, rows } => {
                self.cols = cols;
                self.rows = rows;
                self.resize_active();
                self.repaint();
            }
            ClientMsg::Scroll { lines } => session.scroll(lines),
            ClientMsg::Tap { col, row: 0 } => {
                let (bm, ba) = self.buttons();
                if (ba..ba + BTN_AGENTS.len() as u16).contains(&col) {
                    self.toggle(false);
                } else if (bm..bm + BTN_METRICS.len() as u16).contains(&col) {
                    self.toggle(true);
                } else if let Some(i) = self
                    .labels()
                    .iter()
                    .position(|(_, s, e)| (*s..*e).contains(&col))
                {
                    self.select(i);
                }
            }
            ClientMsg::Tap { col, row } => {
                let lay = self.layout();
                if (lay.term_x..lay.term_x + lay.term_cols).contains(&col) {
                    session.tap(col - lay.term_x, row - 1);
                }
            }
            ClientMsg::CopyScreen => return Some(ServerMsg::Clipboard(session.screen_text())),
            ClientMsg::Ack { .. } | ClientMsg::Hello { .. } => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_fits_panels_and_drops_them_when_narrow() {
        assert_eq!(
            layout(120, 30, false, false),
            Layout {
                left: 0,
                right: 0,
                term_x: 0,
                term_cols: 120
            }
        );
        assert_eq!(
            layout(120, 30, true, true),
            Layout {
                left: 30,
                right: 30,
                term_x: 31,
                term_cols: 58
            }
        );
        // Narrower panels before dropping one.
        let l = layout(80, 30, true, true);
        assert_eq!((l.left, l.right, l.term_cols), (29, 29, 20));
        // Too narrow for both: the left (metrics) stays.
        let l = layout(50, 30, true, true);
        assert_eq!((l.left, l.right, l.term_x, l.term_cols), (29, 0, 30, 20));
        // Too narrow for any.
        assert_eq!(layout(30, 30, true, false).left, 0);
    }
}
