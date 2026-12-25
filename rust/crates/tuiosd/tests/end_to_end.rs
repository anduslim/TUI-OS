//! Starts a real server (shells in PTYs, TLS, pairing) and connects the real
//! client core to it: pairing, key login, typing, tabs, copy, revoke.

use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::EncodePublicKey;
use rand_core::{OsRng, RngCore};
use tuios_client::{Client, ClientConfig, Event, Model};
use tuios_proto::{mods, CertFingerprint, ClientMsg, Key};
use tuiosd::auth;
use tuiosd::config::{Config, TabConfig};
use tuiosd::server::Server;

struct TestServer {
    url: String,
    dir: PathBuf,
    cert: CertFingerprint,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

async fn start_server(tabs: &[(&str, &[&str])]) -> TestServer {
    let dir = std::env::temp_dir().join(format!("tuiosd-e2e-{}", OsRng.next_u64()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = Config {
        listen: "127.0.0.1:0".into(),
        tabs: tabs
            .iter()
            .map(|(name, cmd)| TabConfig {
                name: name.to_string(),
                command: cmd.iter().map(|s| s.to_string()).collect(),
                cwd: None,
            })
            .collect(),
        coalesce_ms: 10,
        state_dir: dir.clone(),
        metrics: tuiosd::metrics::MetricsConfig {
            prometheus_url: "http://127.0.0.1:1".into(),
            interval_secs: 2,
            ..Default::default()
        },
        health: tuiosd::health::HealthConfig {
            file: dir.join("health.json"),
            interval_secs: 10,
        },
        ..Config::default()
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    std::fs::write(
        dir.join("health.json"),
        serde_json::json!({"schema": 1, "last_sync": now, "today": "2026-12-26",
            "days": [{"date": "2026-12-26", "steps": 4321}]})
        .to_string(),
    )
    .unwrap();
    let listener = tokio::net::TcpListener::bind(&cfg.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = Server::start(&cfg).unwrap();
    let cert = server.cert;
    tokio::spawn(server.serve(listener));
    TestServer {
        url: format!("wss://{addr}"),
        dir,
        cert,
    }
}

struct Device {
    key: SigningKey,
    public: Vec<u8>,
}

fn new_device() -> Device {
    let key = SigningKey::random(&mut OsRng);
    let public = key
        .verifying_key()
        .to_public_key_der()
        .unwrap()
        .as_bytes()
        .to_vec();
    Device { key, public }
}

fn connect(
    srv: &TestServer,
    dev: &Device,
    cert: Option<CertFingerprint>,
    pair_code: Option<String>,
) -> (Client, mpsc::Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    let key = dev.key.clone();
    let cfg = ClientConfig {
        url: srv.url.clone(),
        cert,
        device: "test".into(),
        public_key: dev.public.clone(),
        pair_code,
        signer: Some(Arc::new(move |payload: &[u8]| {
            let sig: Signature = key.sign(payload);
            sig.to_der().as_bytes().to_vec()
        })),
    };
    let client = Client::spawn(cfg, 40, 11, false, move |ev| {
        let _ = tx.send(ev);
    });
    (client, rx)
}

/// Pairs `dev` with a typed code (no pinned certificate yet).
fn pair(srv: &TestServer, dev: &Device) -> CertFingerprint {
    let code = auth::start_pairing(&srv.dir, Some("boox")).unwrap();
    let (_c, rx) = connect(srv, dev, None, Some(code));
    loop {
        match rx.recv_timeout(Duration::from_secs(10)).expect("pairing") {
            Event::Paired { cert } => return cert,
            Event::Fatal(e) => panic!("pairing refused: {e}"),
            _ => {}
        }
    }
}

/// Feeds events into a model until `done` holds or the deadline passes.
fn wait_for(
    rx: &mpsc::Receiver<Event>,
    model: &mut Model,
    what: &str,
    done: impl Fn(&Model) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(model) {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(ev) => model.handle(ev),
            Err(_) => {
                let text = model.screen.as_ref().map(|s| {
                    (0..s.rows)
                        .map(|r| s.row_text(r))
                        .collect::<Vec<_>>()
                        .join("\n")
                });
                panic!(
                    "timed out waiting for {what}; banner {:?}; screen:\n{}",
                    model.banner,
                    text.unwrap_or_default()
                );
            }
        }
    }
}

fn screen_has(m: &Model, needle: &str) -> bool {
    m.screen
        .as_ref()
        .map(|s| (0..s.rows).any(|r| s.row_text(r).contains(needle)))
        .unwrap_or(false)
}

fn connected(m: &Model) -> bool {
    m.banner.is_none() && m.screen.is_some()
}

fn enter(c: &Client, line: &str) {
    c.send(ClientMsg::Text(line.into()));
    c.send(ClientMsg::Key {
        key: Key::Enter,
        mods: 0,
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn pair_then_log_in_type_and_resize() {
    let srv = start_server(&[("Shell", &["sh"])]).await;
    let dev = new_device();
    let cert = pair(&srv, &dev);
    assert_eq!(cert, srv.cert);
    assert_eq!(auth::load_devices(&srv.dir).unwrap()[0].name, "boox");

    let (client, rx) = connect(&srv, &dev, Some(cert), None);
    let mut model = Model::new();
    wait_for(&rx, &mut model, "connect", connected);
    // Row 0 is the tab bar.
    assert!(screen_has(&model, "1 Shell"));

    enter(&client, "echo hel''lo-$((6*7))");
    wait_for(&rx, &mut model, "echo output", |m| {
        screen_has(m, "hello-42")
    });

    // The program gets the client's size minus the tab bar.
    client.send(ClientMsg::Resize { cols: 50, rows: 13 });
    enter(&client, "stty size");
    wait_for(&rx, &mut model, "new size", |m| screen_has(m, "12 50"));
    assert_eq!(
        model.screen.as_ref().map(|s| (s.cols, s.rows)),
        Some((50, 13))
    );

    // Ctrl+C interrupts a running command.
    enter(&client, "sleep 30; echo not-interrupted");
    tokio::time::sleep(Duration::from_millis(300)).await;
    client.send(ClientMsg::Key {
        key: Key::Char('c'),
        mods: mods::CTRL,
    });
    enter(&client, "echo after-ctrl-c");
    wait_for(&rx, &mut model, "ctrl-c", |m| screen_has(m, "after-ctrl-c"));
    let s = model.screen.as_ref().unwrap();
    assert!(!(0..s.rows).any(|r| s.row_text(r) == "not-interrupted"));

    // Copy screen sends the visible text back for the clipboard.
    client.send(ClientMsg::CopyScreen);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Event::Clipboard(t)) => {
                assert!(t.contains("after-ctrl-c"), "{t}");
                break;
            }
            Ok(_) => {}
            Err(_) => panic!("no clipboard"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unpaired_wrong_code_and_wrong_certificate_are_refused() {
    let srv = start_server(&[("Shell", &["sh"])]).await;
    let dev = new_device();

    let fatal = |rx: mpsc::Receiver<Event>| loop {
        match rx.recv_timeout(Duration::from_secs(10)).expect("an answer") {
            Event::Fatal(e) => return e,
            Event::Connected { .. } => panic!("should have been refused"),
            _ => {}
        }
    };

    // Never paired.
    let (_c, rx) = connect(&srv, &dev, Some(srv.cert), None);
    assert!(fatal(rx).contains("isn't paired"));

    // No pairing open.
    let (_c, rx) = connect(&srv, &dev, None, Some("12345678".into()));
    assert!(fatal(rx).contains("no pairing in progress"));

    // Wrong code.
    let code = auth::start_pairing(&srv.dir, None).unwrap();
    let wrong = if code == "00000000" {
        "11111111"
    } else {
        "00000000"
    };
    let (_c, rx) = connect(&srv, &dev, None, Some(wrong.into()));
    assert!(fatal(rx).contains("wrong pairing code"));

    // A different certificate than the pinned one.
    let (_c, rx) = connect(&srv, &dev, Some([9; 32]), None);
    assert!(fatal(rx).contains("certificate changed"));
}

#[tokio::test(flavor = "multi_thread")]
async fn tabs_switch_by_ctrl_digit_and_tap_and_stay_shared() {
    let srv = start_server(&[("One", &["sh"]), ("Two", &["sh"])]).await;
    let dev = new_device();
    let cert = pair(&srv, &dev);
    let (a, rx_a) = connect(&srv, &dev, Some(cert), None);
    let (b, rx_b) = connect(&srv, &dev, Some(cert), None);
    let (mut ma, mut mb) = (Model::new(), Model::new());
    wait_for(&rx_a, &mut ma, "a connects", connected);
    wait_for(&rx_b, &mut mb, "b connects", connected);

    enter(&a, "echo in-tab-$((0+1))");
    wait_for(&rx_b, &mut mb, "b sees tab 1", |m| {
        screen_has(m, "in-tab-1")
    });

    // Ctrl+2 moves only client a to the second tab.
    a.send(ClientMsg::Key {
        key: Key::Char('2'),
        mods: mods::CTRL,
    });
    wait_for(&rx_a, &mut ma, "a on tab 2", |m| !screen_has(m, "in-tab-1"));
    enter(&a, "echo in-tab-$((1+1))");
    wait_for(&rx_a, &mut ma, "tab 2 output", |m| {
        screen_has(m, "in-tab-2")
    });
    // b stays on tab 1 and never sees tab 2's output.
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(ev) = rx_b.try_recv() {
        mb.handle(ev);
    }
    assert!(screen_has(&mb, "in-tab-1") && !screen_has(&mb, "in-tab-2"));

    // b taps the "2 Two" label in the tab bar.
    let bar = mb.screen.as_ref().unwrap().row_text(0);
    let col = bar.find("2 Two").unwrap() as u16;
    b.send(ClientMsg::Tap { col, row: 0 });
    wait_for(&rx_b, &mut mb, "b on tab 2", |m| screen_has(m, "in-tab-2"));
}

#[tokio::test(flavor = "multi_thread")]
async fn background_bell_marks_the_tab() {
    let srv = start_server(&[("One", &["sh"]), ("Two", &["sh"])]).await;
    let dev = new_device();
    let cert = pair(&srv, &dev);
    let (a, rx) = connect(&srv, &dev, Some(cert), None);
    let mut m = Model::new();
    wait_for(&rx, &mut m, "connect", connected);
    // Ring tab 1's bell after we've moved to tab 2.
    enter(&a, "sleep 1; printf '\\a'");
    a.send(ClientMsg::SelectTab(1));
    wait_for(&rx, &mut m, "bell mark", |m| {
        m.screen
            .as_ref()
            .is_some_and(|s| s.row_text(0).contains("1 One!"))
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_a_device_disconnects_it() {
    let srv = start_server(&[("Shell", &["sh"])]).await;
    let dev = new_device();
    let cert = pair(&srv, &dev);
    let (_a, rx) = connect(&srv, &dev, Some(cert), None);
    let mut m = Model::new();
    wait_for(&rx, &mut m, "connect", connected);
    assert!(auth::revoke_device(&srv.dir, "boox").unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Event::Fatal(e)) => {
                assert!(e.contains("isn't paired"), "{e}");
                break;
            }
            Ok(_) => {}
            Err(_) => panic!("not disconnected"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_signer_the_app_is_asked_and_lock_needs_a_new_signature() {
    let srv = start_server(&[("Shell", &["sh"])]).await;
    let dev = new_device();
    let cert = pair(&srv, &dev);
    let (tx, rx) = mpsc::channel();
    let cfg = ClientConfig {
        url: srv.url.clone(),
        cert: Some(cert),
        device: "boox".into(),
        public_key: dev.public.clone(),
        pair_code: None,
        signer: None,
    };
    // Starts locked, like the Boox app before the first fingerprint.
    let client = Client::spawn(cfg, 40, 11, true, move |ev| {
        let _ = tx.send(ev);
    });
    let next_sig_request = |rx: &mpsc::Receiver<Event>| loop {
        match rx.recv_timeout(Duration::from_secs(10)).expect("event") {
            Event::NeedSignature(p) => return p,
            Event::Connected { .. } => panic!("connected without a signature"),
            _ => {}
        }
    };
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(5)).unwrap(),
        Event::Locked
    );
    client.unlock();
    let payload = next_sig_request(&rx);
    let sig: Signature = dev.key.sign(&payload);
    client.signature(Some(sig.to_der().as_bytes().to_vec()));
    let mut m = Model::new();
    wait_for(&rx, &mut m, "connect", connected);

    // Screen off: lock. Unlocking asks for a signature again (no resume).
    client.lock();
    client.unlock();
    let payload = next_sig_request(&rx);
    // Cancelling the prompt leaves it locked.
    client.signature(None);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Event::Locked) => break,
            Ok(Event::Connected { .. }) => panic!("connected after cancel"),
            Ok(_) => {}
            Err(_) => panic!("not locked after cancel"),
        }
    }
    drop(payload);
}

#[tokio::test(flavor = "multi_thread")]
async fn side_panels_open_narrow_the_terminal_and_show_agents_metrics_and_health() {
    let srv = start_server(&[("Shell", &["sh"])]).await;
    // A Claude Code session waiting for permission, as its hooks report it.
    tuiosd::agents::record_event(
        &srv.dir,
        &serde_json::json!({"session_id": "s1", "cwd": "/home/olares/homee",
            "hook_event_name": "Notification", "notification_type": "permission_prompt",
            "message": "Claude needs your permission to use Bash"}),
    )
    .unwrap();
    let dev = new_device();
    let cert = pair(&srv, &dev);
    let (c, rx) = connect(&srv, &dev, Some(cert), None);
    let mut m = Model::new();
    wait_for(&rx, &mut m, "connect", connected);
    c.send(ClientMsg::Resize {
        cols: 120,
        rows: 20,
    });
    enter(&c, "clear; stty size");
    wait_for(&rx, &mut m, "full width", |m| screen_has(m, "19 120"));

    // Ctrl+Shift+A (as the laptop sends it) opens the agents panel on the right.
    c.send(ClientMsg::Key {
        key: Key::Char('A'),
        mods: mods::CTRL,
    });
    wait_for(&rx, &mut m, "agents panel", |m| {
        screen_has(m, "! homee  needs you")
    });
    enter(&c, "clear; stty size");
    wait_for(&rx, &mut m, "narrower terminal", |m| screen_has(m, "19 89"));

    // Tapping " Metrics " on the tab bar opens the left panel; Prometheus is
    // unreachable in the test, and the health snapshot is shown below.
    let bar = m.screen.as_ref().unwrap().row_text(0);
    let col = bar.find("Metrics").unwrap() as u16;
    c.send(ClientMsg::Tap { col, row: 0 });
    wait_for(&rx, &mut m, "metrics panel", |m| {
        screen_has(m, "Metrics offline") && screen_has(m, "Today 4,321 steps")
    });
    enter(&c, "clear; stty size");
    wait_for(&rx, &mut m, "both panels", |m| screen_has(m, "19 58"));
}
