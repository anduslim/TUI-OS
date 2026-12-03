//! `tuios`: the laptop client. Same protocol and renderer as the Boox app,
//! drawn into a desktop window.
//!
//! ```text
//! tuios pair 'tuios2://pair?...'     once: pair this laptop (link from `tuiosd pair`)
//! tuios [--font-size 18] [--eink]    connect
//! ```
//!
//! The device key is a software key in `~/.config/tuios/device-key.der`
//! (mode 0600); the laptop has no fingerprint sensor to guard it.

use std::io::Write;
use std::num::NonZeroU32;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey, EncodePublicKey};
use serde::{Deserialize, Serialize};
use tuios_client::render::{Palette, PixelFormat, Renderer, Target};
use tuios_client::{Client, ClientConfig, Event, Model, Signer};
use tuios_proto::{hex, mods, unhex, ClientMsg, Key, PairLink};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

const USAGE: &str = "usage:
  tuios pair 'tuios2://pair?...' [--name NAME]   pair this laptop (run tuiosd pair on the server)
  tuios [--font-size PX] [--eink]                connect";

fn config_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config/tuios")
}

#[derive(Serialize, Deserialize)]
struct Saved {
    url: String,
    /// Server certificate SHA-256, hex.
    cert: String,
}

fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(path.parent().unwrap())?;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("writing {}", path.display()))?;
    f.write_all(bytes)?;
    Ok(())
}

/// Loads the device key, making one on first use.
fn device_key() -> Result<SigningKey> {
    let path = config_dir().join("device-key.der");
    if let Ok(der) = std::fs::read(&path) {
        return SigningKey::from_pkcs8_der(&der).context("reading the device key");
    }
    let key = SigningKey::random(&mut rand_core::OsRng);
    write_private(&path, key.to_pkcs8_der()?.as_bytes())?;
    Ok(key)
}

fn public_der(key: &SigningKey) -> Result<Vec<u8>> {
    Ok(key.verifying_key().to_public_key_der()?.as_bytes().to_vec())
}

fn signer(key: SigningKey) -> Signer {
    Arc::new(move |payload: &[u8]| {
        let sig: Signature = key.sign(payload);
        sig.to_der().as_bytes().to_vec()
    })
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "laptop".into())
}

fn pair(link: &str, name: Option<String>) -> Result<()> {
    let link = PairLink::parse(link).context("that is not a tuios2://pair?... link")?;
    let key = device_key()?;
    let (tx, rx) = mpsc::channel();
    let cfg = ClientConfig {
        url: link.url.clone(),
        cert: link.cert,
        device: name.unwrap_or_else(hostname),
        public_key: public_der(&key)?,
        pair_code: Some(link.code.clone()),
        signer: Some(signer(key)),
    };
    let _client = Client::spawn(cfg, 80, 24, false, move |ev| {
        let _ = tx.send(ev);
    });
    loop {
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(Event::Paired { cert }) => {
                let saved = Saved {
                    url: link.url,
                    cert: hex(&cert),
                };
                let path = config_dir().join("client.toml");
                write_private(&path, toml::to_string(&saved)?.as_bytes())?;
                println!("Paired. Run tuios to connect.");
                return Ok(());
            }
            Ok(Event::Fatal(e)) => bail!("pairing refused: {e}"),
            Ok(Event::Disconnected { reason }) => bail!("could not reach the server: {reason}"),
            Ok(_) => {}
            Err(_) => bail!("no answer from the server"),
        }
    }
}

struct Args {
    cfg: ClientConfig,
    font_px: f32,
    palette: Palette,
}

fn parse_args() -> Result<Option<Args>> {
    let mut font_px = 18.0;
    let mut palette = Palette::Full;
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().map(String::as_str) == Some("pair") {
        args.next();
        let link = args.next().context(USAGE)?;
        let name = match (args.next().as_deref(), args.next()) {
            (Some("--name"), Some(n)) => Some(n),
            (None, _) => None,
            _ => bail!(USAGE),
        };
        pair(&link, name)?;
        return Ok(None);
    }
    while let Some(a) = args.next() {
        match a.as_str() {
            "--font-size" => font_px = args.next().context("--font-size needs a value")?.parse()?,
            "--eink" => palette = Palette::Eink,
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(None);
            }
            other => bail!("unknown argument {other:?}\n{USAGE}"),
        }
    }
    let path = config_dir().join("client.toml");
    let saved: Saved = match std::fs::read_to_string(&path) {
        Ok(t) => toml::from_str(&t).with_context(|| format!("parsing {}", path.display()))?,
        Err(_) => bail!("not paired yet. On the server run tuiosd pair, then: tuios pair '<link>'"),
    };
    let cert = unhex(&saved.cert)
        .and_then(|v| v.try_into().ok())
        .context("client.toml: bad cert")?;
    let key = device_key()?;
    Ok(Some(Args {
        cfg: ClientConfig {
            url: saved.url,
            cert: Some(cert),
            device: hostname(),
            public_key: public_der(&key)?,
            pair_code: None,
            signer: Some(signer(key)),
        },
        font_px,
        palette,
    }))
}

/// Model updates plus what the window thread acts on.
enum UiEvent {
    Redraw,
    Clipboard(String),
}

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    /// Our own copy of the pixels, updated row by row, then presented.
    pixels: Vec<u32>,
    width: u32,
    height: u32,
}

struct App {
    args: Args,
    renderer: Renderer,
    model: Arc<Mutex<Model>>,
    proxy: EventLoopProxy<UiEvent>,
    clipboard: Option<arboard::Clipboard>,
    client: Option<Client>,
    gfx: Option<Gfx>,
    mods: ModifiersState,
    cursor_px: (f64, f64),
}

impl App {
    fn send(&self, m: ClientMsg) {
        if let Some(c) = &self.client {
            c.send(m);
        }
    }

    fn resized(&mut self, width: u32, height: u32) {
        let Some(g) = self.gfx.as_mut() else { return };
        let (w, h) = (width.max(1), height.max(1));
        g.width = w;
        g.height = h;
        g.pixels = vec![0; (w * h) as usize];
        let _ = g
            .surface
            .resize(NonZeroU32::new(w).unwrap(), NonZeroU32::new(h).unwrap());
        g.window.request_redraw();
        self.model.lock().unwrap().full_redraw = true;
        let (cols, rows) = self.renderer.grid_size(w, h);
        self.send(ClientMsg::Resize { cols, rows });
    }

    fn redraw(&mut self) {
        let Some(g) = self.gfx.as_mut() else { return };
        let mut target = Target {
            pixels: &mut g.pixels,
            width: g.width,
            height: g.height,
            stride: g.width,
        };
        self.model
            .lock()
            .unwrap()
            .paint(&mut self.renderer, &mut target);
        if let Ok(mut buf) = g.surface.buffer_mut() {
            if buf.len() == g.pixels.len() {
                buf.copy_from_slice(&g.pixels);
                let _ = buf.present();
            }
        }
    }

    fn key(&mut self, event: winit::event::KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }
        let m = self.mods;
        let mut bits = 0;
        if m.shift_key() {
            bits |= mods::SHIFT;
        }
        if m.alt_key() {
            bits |= mods::ALT;
        }
        if m.control_key() {
            bits |= mods::CTRL;
        }
        // Ctrl+Shift+C copies the screen, Ctrl+Shift+V pastes.
        if m.control_key() && m.shift_key() {
            if let WKey::Character(c) = &event.logical_key {
                match c.to_lowercase().as_str() {
                    "c" => return self.send(ClientMsg::CopyScreen),
                    "v" => {
                        let text = self.clipboard.as_mut().and_then(|c| c.get_text().ok());
                        if let Some(t) = text.filter(|t| !t.is_empty()) {
                            self.send(ClientMsg::Paste(t));
                        }
                        return;
                    }
                    _ => {}
                }
            }
        }
        let named = |k: Key| ClientMsg::Key { key: k, mods: bits };
        let msg = match &event.logical_key {
            WKey::Named(n) => match n {
                NamedKey::Enter => named(Key::Enter),
                NamedKey::Tab => named(Key::Tab),
                NamedKey::Backspace => named(Key::Backspace),
                NamedKey::Escape => named(Key::Escape),
                NamedKey::ArrowUp => named(Key::Up),
                NamedKey::ArrowDown => named(Key::Down),
                NamedKey::ArrowLeft => named(Key::Left),
                NamedKey::ArrowRight => named(Key::Right),
                NamedKey::Home => named(Key::Home),
                NamedKey::End => named(Key::End),
                NamedKey::PageUp if m.shift_key() => ClientMsg::Scroll { lines: 10 },
                NamedKey::PageDown if m.shift_key() => ClientMsg::Scroll { lines: -10 },
                NamedKey::PageUp => named(Key::PageUp),
                NamedKey::PageDown => named(Key::PageDown),
                NamedKey::Insert => named(Key::Insert),
                NamedKey::Delete => named(Key::Delete),
                NamedKey::Space if bits & (mods::CTRL | mods::ALT) != 0 => named(Key::Char(' ')),
                NamedKey::Space => ClientMsg::Text(" ".into()),
                NamedKey::F1 => named(Key::F(1)),
                NamedKey::F2 => named(Key::F(2)),
                NamedKey::F3 => named(Key::F(3)),
                NamedKey::F4 => named(Key::F(4)),
                NamedKey::F5 => named(Key::F(5)),
                NamedKey::F6 => named(Key::F(6)),
                NamedKey::F7 => named(Key::F(7)),
                NamedKey::F8 => named(Key::F(8)),
                NamedKey::F9 => named(Key::F(9)),
                NamedKey::F10 => named(Key::F(10)),
                NamedKey::F11 => named(Key::F(11)),
                NamedKey::F12 => named(Key::F(12)),
                _ => return,
            },
            WKey::Character(s) if bits & (mods::CTRL | mods::ALT) != 0 => {
                let Some(c) = s.chars().next() else { return };
                // Shift is already folded into the character.
                ClientMsg::Key {
                    key: Key::Char(c),
                    mods: bits & !mods::SHIFT,
                }
            }
            _ => match event.text {
                Some(t) if !t.is_empty() => ClientMsg::Text(t.to_string()),
                _ => return,
            },
        };
        self.send(msg);
    }
}

impl ApplicationHandler<UiEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("TUI OS")
            .with_inner_size(LogicalSize::new(
                self.renderer.cell_w * 100,
                self.renderer.cell_h * 32,
            ));
        let window = Rc::new(el.create_window(attrs).expect("create window"));
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface =
            softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        let size = window.inner_size();
        self.gfx = Some(Gfx {
            window,
            surface,
            pixels: Vec::new(),
            width: 0,
            height: 0,
        });

        let (cols, rows) = self
            .renderer
            .grid_size(size.width.max(1), size.height.max(1));
        let model = self.model.clone();
        let proxy = self.proxy.clone();
        let cfg = self.args.cfg.clone();
        self.client = Some(Client::spawn(cfg, cols, rows, false, move |ev| {
            if let Event::Clipboard(t) = &ev {
                let _ = proxy.send_event(UiEvent::Clipboard(t.clone()));
            }
            model.lock().unwrap().handle(ev);
            let _ = proxy.send_event(UiEvent::Redraw);
        }));
        self.resized(size.width, size.height);
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, ev: UiEvent) {
        match ev {
            UiEvent::Redraw => {
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            }
            UiEvent::Clipboard(text) => {
                if let Some(c) = self.clipboard.as_mut() {
                    if let Err(e) = c.set_text(text) {
                        log::warn!("clipboard: {e}");
                    }
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => self.resized(s.width, s.height),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, .. } => self.key(event),
            WindowEvent::CursorMoved { position, .. } => self.cursor_px = (position.x, position.y),
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let col = (self.cursor_px.0 / self.renderer.cell_w as f64) as u16;
                let row = (self.cursor_px.1 / self.renderer.cell_h as f64) as u16;
                self.send(ClientMsg::Tap { col, row });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => (y * 3.0).round() as i32,
                    MouseScrollDelta::PixelDelta(p) => {
                        (p.y / self.renderer.cell_h as f64).round() as i32
                    }
                };
                if lines != 0 {
                    self.send(ClientMsg::Scroll { lines });
                }
            }
            _ => {}
        }
    }
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let Some(args) = parse_args()? else {
        return Ok(());
    };
    let event_loop = EventLoop::<UiEvent>::with_user_event().build()?;
    let renderer = Renderer::new(args.font_px, PixelFormat::Xrgb, args.palette);
    let mut app = App {
        args,
        renderer,
        model: Arc::new(Mutex::new(Model::new())),
        proxy: event_loop.create_proxy(),
        clipboard: arboard::Clipboard::new()
            .map_err(|e| log::warn!("no clipboard: {e}"))
            .ok(),
        client: None,
        gfx: None,
        mods: ModifiersState::empty(),
        cursor_px: (0.0, 0.0),
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
