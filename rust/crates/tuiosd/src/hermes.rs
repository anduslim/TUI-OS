//! Hermes part of the agents panel, from the Hermes gateway API (port 8642,
//! Bearer `API_SERVER_KEY`): health, open sessions with their subagents,
//! and cron jobs. Optionally the kanban board through a command
//! (`hermes kanban list --json` via kubectl exec), since the board's HTTP API
//! sits behind the dashboard's per-start session token.

use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::http;
use crate::panels::{fit, PanelLine};

#[derive(Debug, Clone, Deserialize, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct HermesConfig {
    /// Gateway base URL, e.g. "http://10.233.51.190:8642" (the hermesgateway
    /// ClusterIP, reachable from the Olares host). Empty = no Hermes section.
    pub url: String,
    /// File holding API_SERVER_KEY (mode 0600). Kept out of config.toml.
    pub key_file: Option<PathBuf>,
    pub interval_secs: u64,
    /// Optional command printing kanban tasks as JSON.
    pub kanban_command: Vec<String>,
}

impl HermesConfig {
    pub fn enabled(&self) -> bool {
        !self.url.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Session {
    pub title: String,
    pub source: String,
    pub children: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Job {
    pub name: String,
    pub next: String,
    pub failed: bool,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct HermesStatus {
    pub error: Option<String>,
    pub active_agents: u64,
    pub active_runs: u64,
    /// Platforms that need attention (e.g. WhatsApp logged out).
    pub attention: Vec<String>,
    pub sessions: Vec<Session>,
    pub jobs: Vec<Job>,
    /// Open kanban tasks: (status, title).
    pub tasks: Vec<(String, String)>,
}

fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(x)) => x.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

pub fn parse_health(v: &Value, st: &mut HermesStatus) {
    st.active_agents = v.get("active_agents").and_then(Value::as_u64).unwrap_or(0);
    st.active_runs = v
        .pointer("/api_server/active_runs")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if let Some(p) = v.get("platforms").and_then(Value::as_object) {
        for (name, info) in p {
            if info.get("needs_attention").and_then(Value::as_bool) == Some(true) {
                st.attention.push(name.clone());
            }
        }
    }
}

/// Open (not ended) top-level sessions, with their open children counted.
pub fn parse_sessions(v: &Value) -> Vec<Session> {
    let items = v
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let open: Vec<&Value> = items
        .iter()
        .filter(|i| i.get("ended_at").is_none_or(Value::is_null))
        .collect();
    let mut out: Vec<(String, Session)> = Vec::new();
    let mut orphan_children: Vec<(String, String, String)> = Vec::new();
    for i in &open {
        let parent = s(i, "parent_session_id");
        if parent.is_empty() {
            let title = s(i, "title");
            out.push((
                s(i, "id"),
                Session {
                    title: if title.is_empty() {
                        s(i, "preview")
                    } else {
                        title
                    },
                    source: s(i, "source"),
                    children: 0,
                },
            ));
        } else {
            orphan_children.push((parent, s(i, "title"), s(i, "source")));
        }
    }
    for (parent, title, source) in orphan_children {
        match out.iter_mut().find(|(id, _)| *id == parent) {
            Some((_, sess)) => sess.children += 1,
            // The parent ended or is off this page: show the child itself.
            None => out.push((
                String::new(),
                Session {
                    title,
                    source,
                    children: 0,
                },
            )),
        }
    }
    out.into_iter().map(|(_, s)| s).collect()
}

/// Enabled jobs: failures first, then by next run.
pub fn parse_jobs(v: &Value) -> Vec<Job> {
    let items = v
        .get("jobs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut jobs: Vec<Job> = items
        .iter()
        .filter(|j| j.get("enabled").and_then(Value::as_bool) != Some(false))
        .map(|j| Job {
            name: s(j, "name"),
            next: s(j, "next_run_at"),
            failed: s(j, "last_status") == "error",
            error: s(j, "last_error"),
        })
        .collect();
    jobs.sort_by(|a, b| (!a.failed, &a.next).cmp(&(!b.failed, &b.next)));
    jobs
}

/// Kanban tasks not done, from `hermes kanban list --json` (an array of
/// tasks, or an object holding one).
pub fn parse_kanban(v: &Value) -> Vec<(String, String)> {
    let list = match v {
        Value::Array(a) => a.clone(),
        Value::Object(o) => o
            .values()
            .find_map(|x| x.as_array().cloned())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    list.iter()
        .map(|t| {
            let status = [s(t, "status"), s(t, "column"), s(t, "state")]
                .into_iter()
                .find(|x| !x.is_empty())
                .unwrap_or_default();
            let title = [s(t, "title"), s(t, "name"), s(t, "summary")]
                .into_iter()
                .find(|x| !x.is_empty())
                .unwrap_or_default();
            (status, title)
        })
        .filter(|(st, t)| {
            !t.is_empty()
                && !matches!(
                    st.to_lowercase().as_str(),
                    "done" | "archived" | "cancelled"
                )
        })
        .collect()
}

async fn get_json(cfg: &HermesConfig, key: &str, path: &str) -> anyhow::Result<Value> {
    let url = format!("{}{path}", cfg.url.trim_end_matches('/'));
    let auth = format!("Bearer {key}");
    let headers: Vec<(&str, &str)> = if key.is_empty() {
        vec![]
    } else {
        vec![("Authorization", auth.as_str())]
    };
    let body = http::get(&url, &headers, Duration::from_secs(5)).await?;
    Ok(serde_json::from_slice(&body)?)
}

pub async fn fetch(cfg: &HermesConfig) -> HermesStatus {
    let mut st = HermesStatus::default();
    let key = match &cfg.key_file {
        Some(p) => match std::fs::read_to_string(p) {
            Ok(k) => k.trim().to_string(),
            Err(e) => {
                st.error = Some(format!("key file {}: {e}", p.display()));
                return st;
            }
        },
        None => String::new(),
    };
    match get_json(cfg, &key, "/health/detailed").await {
        Ok(v) => parse_health(&v, &mut st),
        Err(e) => {
            st.error = Some(format!("{e:#}"));
            return st;
        }
    }
    if let Ok(v) = get_json(cfg, &key, "/api/sessions?limit=50&include_children=true").await {
        st.sessions = parse_sessions(&v);
    }
    if let Ok(v) = get_json(cfg, &key, "/api/jobs").await {
        st.jobs = parse_jobs(&v);
    }
    if !cfg.kanban_command.is_empty() {
        let out = tokio::time::timeout(
            Duration::from_secs(15),
            tokio::process::Command::new(&cfg.kanban_command[0])
                .args(&cfg.kanban_command[1..])
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output(),
        )
        .await;
        if let Ok(Ok(o)) = out {
            if let Ok(v) = serde_json::from_slice::<Value>(&o.stdout) {
                st.tasks = parse_kanban(&v);
            }
        }
    }
    st
}

/// "2026-12-25T16:40:00+08:00" -> "16:40"; other strings unchanged.
fn short_time(t: &str) -> String {
    match t.find('T') {
        Some(i) if t.len() >= i + 6 => t[i + 1..i + 6].to_string(),
        _ => t.to_string(),
    }
}

pub fn render(st: &HermesStatus, w: usize) -> Vec<PanelLine> {
    let mut out = vec![PanelLine::bold("Hermes")];
    if let Some(e) = &st.error {
        out.push(PanelLine::alert("Hermes unreachable"));
        out.push(PanelLine::dim(fit(e, w)));
        return out;
    }
    out.push(PanelLine::plain(fit(
        &format!(
            "{} agent(s) active, {} run(s)",
            st.active_agents, st.active_runs
        ),
        w,
    )));
    for p in &st.attention {
        out.push(PanelLine::alert(fit(&format!("! {p} needs attention"), w)));
    }
    for sess in st.sessions.iter().take(6) {
        let kids = if sess.children > 0 {
            format!(" ⇉{}", sess.children)
        } else {
            String::new()
        };
        out.push(PanelLine::plain(fit(
            &format!("● {}{kids} · {}", sess.title, sess.source),
            w,
        )));
    }
    if !st.tasks.is_empty() {
        out.push(PanelLine::dim(format!("Tasks ({})", st.tasks.len())));
        for (status, title) in st.tasks.iter().take(6) {
            let mark = match status.to_lowercase().as_str() {
                "running" | "in_progress" => "▶",
                "blocked" | "review" => "!",
                _ => "◦",
            };
            out.push(PanelLine::plain(fit(&format!("{mark} {title}"), w)));
        }
    }
    let failed: Vec<&Job> = st.jobs.iter().filter(|j| j.failed).collect();
    for j in failed.iter().take(4) {
        out.push(PanelLine::alert(fit(&format!("✗ {}", j.name), w)));
    }
    if let Some(j) = st.jobs.iter().find(|j| !j.failed && !j.next.is_empty()) {
        out.push(PanelLine::dim(fit(
            &format!("next {} {}", short_time(&j.next), j.name),
            w,
        )));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_the_gateway_shapes() {
        let mut st = HermesStatus::default();
        parse_health(
            &json!({"active_agents": 2, "api_server": {"active_runs": 1},
                    "platforms": {"whatsapp": {"needs_attention": true}, "api_server": {"needs_attention": false}}}),
            &mut st,
        );
        assert_eq!((st.active_agents, st.active_runs), (2, 1));
        assert_eq!(st.attention, ["whatsapp"]);

        let sessions = parse_sessions(&json!({"data": [
            {"id": "p", "title": "Report card", "source": "whatsapp", "ended_at": null, "parent_session_id": null},
            {"id": "c1", "title": "sub", "source": "whatsapp", "ended_at": null, "parent_session_id": "p"},
            {"id": "old", "title": "done", "source": "cron", "ended_at": 123.0},
            {"id": "c2", "title": "Orphan child", "source": "bot_room", "parent_session_id": "gone"}
        ]}));
        assert_eq!(sessions.len(), 2);
        assert_eq!(
            (sessions[0].title.as_str(), sessions[0].children),
            ("Report card", 1)
        );
        assert_eq!(sessions[1].title, "Orphan child");

        let jobs = parse_jobs(&json!({"jobs": [
            {"name": "Styler", "enabled": true, "next_run_at": "2026-12-25T16:40:00+08:00", "last_status": "ok"},
            {"name": "Listing pull", "enabled": true, "next_run_at": "2026-12-26T08:00:00+08:00", "last_status": "error", "last_error": "timeout"},
            {"name": "Off", "enabled": false, "last_status": "error"}
        ]}));
        assert_eq!(jobs.len(), 2);
        assert!(jobs[0].failed);

        st.sessions = sessions;
        st.jobs = jobs;
        st.tasks = parse_kanban(&json!([
            {"title": "Fix map", "status": "running"},
            {"title": "Old", "status": "done"}
        ]));
        let lines: Vec<String> = render(&st, 32).into_iter().map(|l| l.text).collect();
        assert!(
            lines.contains(&"2 agent(s) active, 1 run(s)".to_string()),
            "{lines:?}"
        );
        assert!(lines.contains(&"! whatsapp needs attention".to_string()));
        assert!(
            lines.contains(&"● Report card ⇉1 · whatsapp".to_string()),
            "{lines:?}"
        );
        assert!(lines.contains(&"▶ Fix map".to_string()));
        assert!(lines.contains(&"✗ Listing pull".to_string()));
        assert!(lines.contains(&"next 16:40 Styler".to_string()));
        assert!(!lines.iter().any(|l| l.contains("Old")));
    }

    #[test]
    fn kanban_accepts_wrapped_lists() {
        let t = parse_kanban(&json!({"tasks": [{"name": "A", "column": "Ready"}]}));
        assert_eq!(t, [("Ready".to_string(), "A".to_string())]);
    }
}
