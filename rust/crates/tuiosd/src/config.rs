//! `tuiosd` settings, read from a TOML file (default `~/.config/tuiosd/config.toml`).
//!
//! The directory holding the config file also holds the server's state: its
//! TLS certificate and key, the paired devices, and a pending pairing code.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::health::HealthConfig;
use crate::hermes::HermesConfig;
use crate::metrics::MetricsConfig;

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct PanelsConfig {
    /// Width of each side panel in columns.
    pub width: u16,
    /// Panels shown to a device that hasn't chosen yet.
    pub metrics_open: bool,
    pub agents_open: bool,
}

impl Default for PanelsConfig {
    fn default() -> Self {
        PanelsConfig {
            width: 30,
            metrics_open: false,
            agents_open: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TabConfig {
    /// Label in the tab bar.
    pub name: String,
    /// Program run in the tab's PTY. Restarted when it exits.
    pub command: Vec<String>,
    /// Working directory (default: $HOME).
    #[serde(default)]
    pub cwd: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Address to listen on.
    pub listen: String,
    /// How clients reach the server; printed by `tuiosd pair`.
    pub url: String,
    /// Tabs, in tab-bar order (Ctrl+1 is the first).
    #[serde(rename = "tab")]
    pub tabs: Vec<TabConfig>,
    /// TERM given to the programs.
    pub term: String,
    /// How long to gather terminal output before sending a frame. Higher
    /// means fewer E-ink refreshes during bursts of output.
    pub coalesce_ms: u64,
    /// Lines of scrollback kept for swipe-to-scroll.
    pub scrollback: usize,
    /// How long a client may reconnect without a new fingerprint while its
    /// screen stays on. The Boox drops the token when the screen turns off
    /// anyway.
    pub resume_hours: u64,
    pub panels: PanelsConfig,
    /// Left panel: Olares metrics from Prometheus.
    pub metrics: MetricsConfig,
    /// Left panel, below the metrics: Apple Health snapshot.
    pub health: HealthConfig,
    /// Right panel, below Claude Code: Hermes status.
    pub hermes: HermesConfig,

    /// Phase 1 settings, still accepted so an old config file loads.
    /// `command` becomes a single "Shell" tab; `token` is ignored.
    pub command: Option<Vec<String>>,
    pub cwd: Option<PathBuf>,
    pub token: Option<String>,

    /// Where the state files live (the config file's directory).
    #[serde(skip)]
    pub state_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            listen: format!("0.0.0.0:{}", tuios_proto::DEFAULT_PORT),
            url: format!("wss://100.64.0.1:{}", tuios_proto::DEFAULT_PORT),
            tabs: Vec::new(),
            term: "xterm-256color".into(),
            coalesce_ms: 50,
            scrollback: 5000,
            resume_hours: 12,
            panels: PanelsConfig::default(),
            metrics: MetricsConfig::default(),
            health: HealthConfig::default(),
            hermes: HermesConfig::default(),
            command: None,
            cwd: None,
            token: None,
            state_dir: Config::default_dir(),
        }
    }
}

impl Config {
    pub fn default_dir() -> PathBuf {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".config/tuiosd")
    }

    pub fn default_path() -> PathBuf {
        Self::default_dir().join("config.toml")
    }

    pub fn load(path: &Path) -> Result<Config> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut cfg = Self::parse(&text).with_context(|| format!("parsing {}", path.display()))?;
        cfg.state_dir = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        Ok(cfg)
    }

    pub fn parse(text: &str) -> Result<Config> {
        let mut cfg: Config = toml::from_str(text)?;
        if cfg.token.is_some() {
            log::warn!("config: `token` is no longer used; devices pair with `tuiosd pair`");
        }
        if cfg.tabs.is_empty() {
            cfg.tabs.push(TabConfig {
                name: "Shell".into(),
                command: cfg.command.clone().unwrap_or_else(|| {
                    ["tmux", "new", "-A", "-s", "main"]
                        .map(String::from)
                        .to_vec()
                }),
                cwd: cfg.cwd.clone(),
            });
        }
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<()> {
        if self.tabs.len() > 9 {
            bail!("at most 9 tabs (Ctrl+1 to Ctrl+9)");
        }
        for t in &self.tabs {
            if t.command.is_empty() {
                bail!("tab {:?}: command must name a program", t.name);
            }
            if t.name.trim().is_empty() {
                bail!("every tab needs a name");
            }
        }
        if !(16..=60).contains(&self.panels.width) {
            bail!("panels.width must be 16 to 60 columns");
        }
        if !self.url.starts_with("wss://") {
            bail!("url must start with wss:// (tuiosd always uses TLS)");
        }
        Ok(())
    }
}

/// `tuiosd --print-config`.
pub const EXAMPLE: &str = r#"# ~/.config/tuiosd/config.toml
# On the Olares One, listen on all interfaces and allow TCP 7420 in
# Olares Settings > VPN (as for the Prometheus proxy on 9090).
listen = "0.0.0.0:7420"
# The address devices use. tuiosd pair puts it in the pairing link.
url = "wss://100.64.0.1:7420"
# Gather output this long before sending a frame (fewer E-ink refreshes).
coalesce_ms = 50
# Reconnects without a new fingerprint while the screen stays on.
resume_hours = 12

# Tabs, in order: Ctrl+1, Ctrl+2, ... or tap the label. Each runs its program
# in a PTY on this machine and restarts it when it exits. Wrapping a program in
# tmux keeps it running while no device is connected.
[[tab]]
name = "Shell"
command = ["tmux", "new", "-A", "-s", "main"]

[[tab]]
name = "Agent"
command = ["tmux", "new", "-A", "-s", "agent", "kubectl exec -it -n claudecode-anduslim deploy/claudecode -c claudecode -- env TERM=xterm-256color COLORTERM=truecolor bash -ilc claude"]

[[tab]]
name = "K9s"
command = ["k9s"]

# Side panels: Ctrl+Shift+M (metrics, left) and Ctrl+Shift+A (agents, right),
# or tap the buttons at the right end of the tab bar.
[panels]
width = 30

[metrics]
# KubeSphere Prometheus through the socat proxy on host port 9090.
prometheus_url = "http://127.0.0.1:9090"
interval_secs = 10

[health]
# Apple Health snapshot from Conduit (written by ~/tuiosd-health/export-health.sh).
# A missing file hides the section.
file = "/home/olares/.local/share/tuiosd/health.json"

# Claude Code reports to the agents panel through hooks; add them with:
#   tuiosd hook claude --print-settings     (merge into ~/.claude/settings.json)

[hermes]
# The hermesgateway service (kubectl get svc -n hermesagent-anduslim).
# Empty url = no Hermes section.
url = ""
# A file holding API_SERVER_KEY from Hermes' /opt/data/.env (chmod 600).
key_file = "/home/olares/.config/tuiosd/hermes.key"
interval_secs = 30
# Open kanban tasks (Conduit's Tasks board):
# kanban_command = ["kubectl", "exec", "-n", "hermesagent-anduslim", "deploy/hermesagent", "--", "hermes", "kanban", "list", "--json"]
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_parses_with_three_tabs() {
        let cfg = Config::parse(EXAMPLE).unwrap();
        let names: Vec<_> = cfg.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Shell", "Agent", "K9s"]);
        assert_eq!(cfg.coalesce_ms, 50);
        assert_eq!(cfg.panels.width, 30);
        assert_eq!(cfg.metrics.prometheus_url, "http://127.0.0.1:9090");
        assert!(!cfg.hermes.enabled());
    }

    #[test]
    fn phase1_config_still_loads_as_one_tab() {
        let cfg =
            Config::parse("token = \"0123456789abcdef\"\ncommand = [\"bash\", \"-l\"]\n").unwrap();
        assert_eq!(cfg.tabs.len(), 1);
        assert_eq!(cfg.tabs[0].command, vec!["bash", "-l"]);
    }

    #[test]
    fn rejects_unknown_keys_and_plain_ws() {
        assert!(Config::parse("bogus = 1").is_err());
        assert!(Config::parse("url = \"ws://h:1\"").is_err());
    }
}
