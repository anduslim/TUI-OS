//! `tuiosd`: the TUI OS server that runs on the Olares One.
//!
//! ```text
//! tuiosd [--config PATH]                   run the server
//! tuiosd pair [--name NAME]                pair a device (prints a code)
//! tuiosd devices                           list paired devices
//! tuiosd devices revoke NAME               unpair a device
//! tuiosd --print-config                    print an example config
//! ```

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tuios_proto::{hex, PairLink};
use tuiosd::auth;
use tuiosd::config::{Config, EXAMPLE};
use tuiosd::server::Server;

const USAGE: &str = "usage:
  tuiosd [--config PATH]                 run the server
  tuiosd pair [--name NAME]              pair a device (prints a code and an adb command)
  tuiosd devices                         list paired devices
  tuiosd devices revoke NAME             unpair a device; it is disconnected within seconds
  tuiosd hook claude                     (run by Claude Code hooks) record an event for the agents panel
  tuiosd hook claude --print-settings    print the hooks block for ~/.claude/settings.json
  tuiosd --print-config                  print an example config
  tuiosd --version";

#[tokio::main]
async fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let mut path: Option<PathBuf> = None;
    let mut rest = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" | "-c" => path = Some(args.next().context("--config needs a path")?.into()),
            "--print-config" => {
                print!("{EXAMPLE}");
                return Ok(());
            }
            "--version" | "-V" => {
                println!("tuiosd {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            _ => rest.push(arg),
        }
    }
    let path = path.unwrap_or_else(Config::default_path);

    // Hooks run inside Claude Code: no config parsing, never an error exit.
    if rest.first().map(String::as_str) == Some("hook") {
        let state_dir = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        match rest
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["hook", "claude"] => {
                if let Err(e) = tuiosd::agents::hook_claude(&state_dir) {
                    eprintln!("tuiosd hook: {e:#}");
                }
            }
            ["hook", "claude", "--print-settings"] => {
                let exe = std::env::current_exe()
                    .ok()
                    .and_then(|p| p.to_str().map(String::from))
                    .unwrap_or_else(|| "/usr/local/bin/tuiosd".into());
                println!("{}", tuiosd::agents::claude_settings(&exe));
            }
            _ => bail!("usage: tuiosd hook claude [--print-settings]"),
        }
        return Ok(());
    }
    let cfg = Config::load(&path)?;

    match rest
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [] => run(cfg).await,
        ["pair"] => pair(cfg, None).await,
        ["pair", "--name", name] => pair(cfg, Some(name)).await,
        ["devices"] => list_devices(&cfg),
        ["devices", "revoke", name] => {
            if auth::revoke_device(&cfg.state_dir, name)? {
                println!("Revoked {name}. If it is connected, it is dropped within 5 seconds.");
                Ok(())
            } else {
                bail!("no paired device called {name:?} (see: tuiosd devices)")
            }
        }
        _ => bail!("unknown arguments {rest:?}\n{USAGE}"),
    }
}

async fn run(cfg: Config) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(&cfg.listen)
        .await
        .with_context(|| format!("binding {}", cfg.listen))?;
    let server = Server::start(&cfg)?;
    log::info!(
        "tuiosd {} listening on {} (TLS {}), tabs: {}",
        env!("CARGO_PKG_VERSION"),
        cfg.listen,
        auth::pretty_fingerprint(&server.cert),
        cfg.tabs
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    if auth::load_devices(&cfg.state_dir)?.is_empty() {
        log::info!("no devices paired yet: run `tuiosd pair` in another terminal");
    }
    tokio::select! {
        r = server.serve(listener) => r,
        _ = tokio::signal::ctrl_c() => { log::info!("shutting down"); Ok(()) }
    }
}

async fn pair(cfg: Config, name: Option<&str>) -> Result<()> {
    let dir = &cfg.state_dir;
    let fp = auth::load_or_create_tls(dir)?.fingerprint;
    let before = auth::load_devices(dir)?;
    let code = auth::start_pairing(dir, name)?;
    let link = PairLink {
        url: cfg.url.clone(),
        code: code.clone(),
        cert: Some(fp),
    }
    .to_link();
    println!(
        "Pairing is open for {} minutes.\n\n\
         Boox, over USB from your Mac:\n  adb shell \"am start -a android.intent.action.VIEW -d '{link}'\"\n\n\
         Boox, by hand: open TUI OS v2, choose Pair, and enter\n  server  {}\n  code    {}\n\n\
         Laptop:\n  tuios pair '{link}'\n\n\
         Server certificate: {}\n\nWaiting for the device… (Ctrl+C cancels)",
        auth::PAIRING_MINUTES,
        cfg.url,
        auth::pretty_code(&code),
        auth::pretty_fingerprint(&fp),
    );
    let wait = async {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let now = auth::load_devices(dir).unwrap_or_default();
            if let Some(d) = now.iter().find(|d| !before.contains(d)) {
                return Some(d.name.clone());
            }
            if !auth::pairing_pending(dir) {
                return None;
            }
        }
    };
    tokio::select! {
        r = wait => match r {
            Some(name) => { println!("Paired {name}."); Ok(()) }
            None => bail!("pairing ended without a device (expired or too many wrong codes); run tuiosd pair again"),
        },
        _ = tokio::signal::ctrl_c() => {
            auth::cancel_pairing(dir);
            println!("\nCancelled.");
            Ok(())
        }
    }
}

fn list_devices(cfg: &Config) -> Result<()> {
    let devices = auth::load_devices(&cfg.state_dir)?;
    if devices.is_empty() {
        println!("No devices paired. Run: tuiosd pair");
    }
    for d in devices {
        let key = auth::device_key(&d)?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|t| t.as_secs())
            .unwrap_or(0);
        let days = now.saturating_sub(d.paired) / 86_400;
        println!(
            "{:<16} key {}…  paired {} day(s) ago",
            d.name,
            &hex(&tuios_proto::sha256(&key))[..16],
            days
        );
    }
    Ok(())
}
