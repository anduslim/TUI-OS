//! Agents panel: what Claude Code sessions (and Hermes) are doing, and what
//! is waiting on you.
//!
//! Claude Code reports through hooks: each hook runs `tuiosd hook claude`,
//! which folds the event into one small JSON file per session under
//! `<state dir>/agents/claude/`. Nothing goes over the network, a hook takes a
//! few milliseconds, and it works whether or not tuiosd is running. The
//! panel task reads those files every few seconds.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hermes::{self, HermesConfig, HermesStatus};
use crate::panels::{fit, publish, PanelLine, PanelTx};

/// Sessions not heard from in this long are hidden (and their files removed).
const STALE_SECS: u64 = 24 * 3600;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Idle,
    Working,
    /// Needs a permission answer.
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Todo {
    #[serde(default)]
    pub id: String,
    pub text: String,
    /// pending | in_progress | completed
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ClaudeSession {
    pub session_id: String,
    pub cwd: String,
    pub state: State,
    /// What it is doing now, e.g. "Bash: cargo test".
    #[serde(default)]
    pub activity: String,
    /// The permission question while Waiting.
    #[serde(default)]
    pub question: String,
    /// Running subagents: id -> type.
    #[serde(default)]
    pub subagents: BTreeMap<String, String>,
    #[serde(default)]
    pub todos: Vec<Todo>,
    pub updated: u64,
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn one_line(t: &str, max: usize) -> String {
    let flat: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    fit(&flat, max)
}

/// A short description of a tool call.
fn describe_tool(name: &str, input: &Value) -> String {
    let arg = [
        "description",
        "command",
        "file_path",
        "pattern",
        "url",
        "query",
        "prompt",
    ]
    .iter()
    .map(|k| s(input, k))
    .find(|a| !a.is_empty())
    .unwrap_or("");
    let arg = arg
        .rsplit('/')
        .next()
        .filter(|_| s(input, "file_path") == arg)
        .unwrap_or(arg);
    if arg.is_empty() {
        name.to_string()
    } else {
        format!("{name}: {}", one_line(arg, 60))
    }
}

/// Folds one hook event into the session state. Returns false when the
/// session ended (the file should be removed).
pub fn apply_event(sess: &mut ClaudeSession, ev: &Value, now: u64) -> bool {
    let event = s(ev, "hook_event_name");
    if sess.session_id.is_empty() {
        sess.session_id = s(ev, "session_id").to_string();
    }
    if !s(ev, "cwd").is_empty() && sess.cwd.is_empty() {
        sess.cwd = s(ev, "cwd").to_string();
    }
    sess.updated = now;
    let in_subagent = !s(ev, "agent_id").is_empty();
    match event {
        "SessionStart" => {
            sess.state = State::Idle;
            sess.activity.clear();
        }
        "UserPromptSubmit" => {
            sess.state = State::Working;
            sess.question.clear();
            sess.activity = format!("“{}”", one_line(s(ev, "prompt"), 60));
        }
        "PreToolUse" => {
            sess.state = State::Working;
            sess.question.clear();
            let name = s(ev, "tool_name");
            let input = ev.get("tool_input").cloned().unwrap_or(Value::Null);
            // Bookkeeping tools aren't worth showing as the current activity.
            let bookkeeping = matches!(
                name,
                "TodoWrite" | "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet"
            );
            if !in_subagent && !bookkeeping {
                sess.activity = describe_tool(name, &input);
            }
            if name == "TodoWrite" {
                if let Some(list) = input.get("todos").and_then(Value::as_array) {
                    sess.todos = list
                        .iter()
                        .map(|t| Todo {
                            id: String::new(),
                            text: one_line(s(t, "content"), 80),
                            status: s(t, "status").to_string(),
                        })
                        .collect();
                }
            }
        }
        "PostToolUse" => {
            sess.state = State::Working;
            sess.question.clear();
            let name = s(ev, "tool_name");
            let input = ev.get("tool_input").cloned().unwrap_or(Value::Null);
            if name == "TaskUpdate" {
                let id = s(&input, "taskId");
                let status = s(&input, "status");
                if let Some(t) = sess.todos.iter_mut().find(|t| t.id == id) {
                    if status == "deleted" {
                        t.status = "completed".into();
                    } else if !status.is_empty() {
                        t.status = status.into();
                    }
                }
            }
        }
        "TaskCreated" => {
            let id = s(ev, "task_id").to_string();
            sess.todos.retain(|t| t.id.is_empty() || t.id != id);
            sess.todos.push(Todo {
                id,
                text: one_line(s(ev, "task_subject"), 80),
                status: "pending".into(),
            });
        }
        "TaskCompleted" => {
            let id = s(ev, "task_id");
            if let Some(t) = sess.todos.iter_mut().find(|t| t.id == id) {
                t.status = "completed".into();
            }
        }
        "Notification" => match s(ev, "notification_type") {
            "idle_prompt" => {
                sess.state = State::Idle;
                sess.activity = "waiting for your next prompt".into();
            }
            _ => {
                sess.state = State::Waiting;
                sess.question = one_line(s(ev, "message"), 80);
            }
        },
        "PermissionRequest" => {
            sess.state = State::Waiting;
            sess.question = describe_tool(
                s(ev, "tool_name"),
                ev.get("tool_input").unwrap_or(&Value::Null),
            );
        }
        "SubagentStart" => {
            let ty = s(ev, "agent_type");
            sess.subagents.insert(
                s(ev, "agent_id").to_string(),
                if ty.is_empty() {
                    "agent".into()
                } else {
                    ty.into()
                },
            );
        }
        "SubagentStop" => {
            sess.subagents.remove(s(ev, "agent_id"));
        }
        "Stop" => {
            sess.state = State::Idle;
            sess.question.clear();
            sess.activity = "done".into();
            sess.subagents.clear();
        }
        "SessionEnd" => return false,
        _ => {}
    }
    true
}

pub fn claude_dir(state_dir: &Path) -> PathBuf {
    state_dir.join("agents/claude")
}

/// `tuiosd hook claude`: reads one hook event on stdin and updates the
/// session's file. Never fails loudly: a hook error must not disturb Claude.
pub fn hook_claude(state_dir: &Path) -> Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let ev: Value = serde_json::from_str(&input).context("hook input is not JSON")?;
    record_event(state_dir, &ev)
}

pub fn record_event(state_dir: &Path, ev: &Value) -> Result<()> {
    let id: String = s(ev, "session_id")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(80)
        .collect();
    if id.is_empty() {
        return Ok(());
    }
    let dir = claude_dir(state_dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{id}.json"));
    // Hooks of one session can run in parallel (subagents): serialise them.
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".lock"))?;
    lock.lock()?;
    let mut sess: ClaudeSession = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if apply_event(&mut sess, ev, now_secs()) {
        let tmp = path.with_extension("tmp");
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(&serde_json::to_vec(&sess)?)?;
        std::fs::rename(&tmp, &path)?;
    } else {
        let _ = std::fs::remove_file(&path);
    }
    Ok(())
}

/// Live sessions, most recently active first. Stale files are removed.
pub fn load_sessions(state_dir: &Path, now: u64) -> Vec<ClaudeSession> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(claude_dir(state_dir)) else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        match std::fs::read(&p)
            .ok()
            .and_then(|b| serde_json::from_slice::<ClaudeSession>(&b).ok())
        {
            Some(sess) if now.saturating_sub(sess.updated) < STALE_SECS => out.push(sess),
            _ => {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    out.sort_by(|a, b| {
        (b.state == State::Waiting, b.updated).cmp(&(a.state == State::Waiting, a.updated))
    });
    out
}

/// The panel text.
pub fn render(
    sessions: &[ClaudeSession],
    hermes: Option<&HermesStatus>,
    width: usize,
) -> Vec<PanelLine> {
    let w = width;
    let mut out = vec![PanelLine::bold("Claude Code")];
    if sessions.is_empty() {
        out.push(PanelLine::dim("no sessions"));
    }
    for sess in sessions {
        let project = Path::new(&sess.cwd)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("~");
        let (mark, state) = match sess.state {
            State::Working => ("●", "working"),
            State::Waiting => ("!", "needs you"),
            State::Idle => ("◦", "idle"),
        };
        let head = fit(&format!("{mark} {project}  {state}"), w);
        out.push(if sess.state == State::Waiting {
            PanelLine::alert(head)
        } else {
            PanelLine::plain(head)
        });
        if sess.state == State::Waiting && !sess.question.is_empty() {
            out.push(PanelLine::alert(fit(&format!("  {}", sess.question), w)));
        } else if !sess.activity.is_empty() {
            out.push(PanelLine::dim(fit(&format!("  {}", sess.activity), w)));
        }
        if !sess.subagents.is_empty() {
            let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
            for t in sess.subagents.values() {
                *kinds.entry(t.as_str()).or_default() += 1;
            }
            let list: Vec<String> = kinds
                .iter()
                .map(|(k, n)| {
                    if *n > 1 {
                        format!("{k}×{n}")
                    } else {
                        k.to_string()
                    }
                })
                .collect();
            out.push(PanelLine::plain(fit(
                &format!(
                    "  ⇉ {} subagent(s): {}",
                    sess.subagents.len(),
                    list.join(", ")
                ),
                w,
            )));
        }
        let open: Vec<&Todo> = sess
            .todos
            .iter()
            .filter(|t| t.status != "completed")
            .collect();
        let done = sess.todos.len() - open.len();
        if !sess.todos.is_empty() {
            out.push(PanelLine::dim(fit(
                &format!("  tasks {done}/{} done", sess.todos.len()),
                w,
            )));
        }
        for t in open.iter().take(5) {
            let box_ = if t.status == "in_progress" {
                "▶"
            } else {
                "◦"
            };
            out.push(PanelLine::plain(fit(&format!("  {box_} {}", t.text), w)));
        }
        if open.len() > 5 {
            out.push(PanelLine::dim(format!("  … {} more", open.len() - 5)));
        }
    }
    if let Some(h) = hermes {
        out.push(PanelLine::plain(""));
        out.extend(hermes::render(h, w));
    }
    out
}

pub async fn run(state_dir: PathBuf, hermes_cfg: HermesConfig, width: usize, tx: PanelTx) {
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut hermes_status: Option<HermesStatus> = None;
    let mut last_hermes = std::time::Instant::now() - Duration::from_secs(3600);
    loop {
        tick.tick().await;
        if hermes_cfg.enabled()
            && last_hermes.elapsed() >= Duration::from_secs(hermes_cfg.interval_secs.max(5))
        {
            last_hermes = std::time::Instant::now();
            hermes_status = Some(hermes::fetch(&hermes_cfg).await);
        }
        let sessions = load_sessions(&state_dir, now_secs());
        publish(&tx, render(&sessions, hermes_status.as_ref(), width));
    }
}

/// The `hooks` block for `~/.claude/settings.json` (`tuiosd hook claude --print-settings`).
pub fn claude_settings(exe: &str) -> String {
    let events = [
        "SessionStart",
        "UserPromptSubmit",
        "PreToolUse",
        "PostToolUse",
        "PermissionRequest",
        "Notification",
        "SubagentStart",
        "SubagentStop",
        "TaskCreated",
        "TaskCompleted",
        "Stop",
        "SessionEnd",
    ];
    let hook = serde_json::json!([{ "hooks": [{ "type": "command", "command": format!("{exe} hook claude"), "timeout": 5 }] }]);
    let map: serde_json::Map<String, Value> = events
        .iter()
        .map(|e| (e.to_string(), hook.clone()))
        .collect();
    serde_json::to_string_pretty(&serde_json::json!({ "hooks": map })).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ev(v: Value) -> Value {
        let mut v = v;
        v["session_id"] = json!("abc");
        v["cwd"] = json!("/home/olares/tui-os");
        v
    }

    #[test]
    fn a_session_moves_through_its_states() {
        let mut s = ClaudeSession::default();
        apply_event(&mut s, &ev(json!({"hook_event_name":"SessionStart"})), 1);
        assert_eq!(
            (s.state, s.cwd.as_str()),
            (State::Idle, "/home/olares/tui-os")
        );
        apply_event(
            &mut s,
            &ev(json!({"hook_event_name":"UserPromptSubmit","prompt":"fix   the\ntests"})),
            2,
        );
        assert_eq!(s.activity, "“fix the tests”");
        apply_event(
            &mut s,
            &ev(
                json!({"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"cargo test"}}),
            ),
            3,
        );
        assert_eq!(
            (s.state, s.activity.as_str()),
            (State::Working, "Bash: cargo test")
        );
        apply_event(
            &mut s,
            &ev(
                json!({"hook_event_name":"PreToolUse","tool_name":"Edit","tool_input":{"file_path":"/a/b/main.rs"}}),
            ),
            3,
        );
        assert_eq!(s.activity, "Edit: main.rs");
        apply_event(
            &mut s,
            &ev(json!({"hook_event_name":"SubagentStart","agent_id":"a1","agent_type":"Explore"})),
            4,
        );
        apply_event(
            &mut s,
            &ev(json!({"hook_event_name":"SubagentStart","agent_id":"a2","agent_type":"Explore"})),
            4,
        );
        // A subagent's own tool calls don't replace the main activity.
        apply_event(
            &mut s,
            &ev(
                json!({"hook_event_name":"PreToolUse","agent_id":"a1","tool_name":"Grep","tool_input":{"pattern":"x"}}),
            ),
            4,
        );
        assert_eq!(s.activity, "Edit: main.rs");
        assert_eq!(s.subagents.len(), 2);
        apply_event(
            &mut s,
            &ev(json!({"hook_event_name":"SubagentStop","agent_id":"a1"})),
            5,
        );
        assert_eq!(s.subagents.len(), 1);
        apply_event(
            &mut s,
            &ev(
                json!({"hook_event_name":"Notification","notification_type":"permission_prompt","message":"Claude needs your permission to use Bash"}),
            ),
            6,
        );
        assert_eq!(s.state, State::Waiting);
        apply_event(
            &mut s,
            &ev(json!({"hook_event_name":"PostToolUse","tool_name":"Bash"})),
            7,
        );
        assert_eq!((s.state, s.question.as_str()), (State::Working, ""));
        apply_event(&mut s, &ev(json!({"hook_event_name":"Stop"})), 8);
        assert_eq!((s.state, s.subagents.len()), (State::Idle, 0));
        assert!(!apply_event(
            &mut s,
            &ev(json!({"hook_event_name":"SessionEnd"})),
            9
        ));
    }

    #[test]
    fn todos_from_todowrite_and_task_events() {
        let mut s = ClaudeSession::default();
        apply_event(
            &mut s,
            &ev(
                json!({"hook_event_name":"PreToolUse","tool_name":"TodoWrite","tool_input":{"todos":[
            {"content":"Write panel","status":"completed"},{"content":"Add tests","status":"in_progress"},{"content":"Ship","status":"pending"}]}}),
            ),
            1,
        );
        assert_eq!(s.todos.len(), 3);
        let mut t = ClaudeSession::default();
        apply_event(
            &mut t,
            &ev(json!({"hook_event_name":"TaskCreated","task_id":"1","task_subject":"Build it"})),
            1,
        );
        apply_event(
            &mut t,
            &ev(json!({"hook_event_name":"TaskCreated","task_id":"2","task_subject":"Test it"})),
            1,
        );
        apply_event(
            &mut t,
            &ev(
                json!({"hook_event_name":"PostToolUse","tool_name":"TaskUpdate","tool_input":{"taskId":"2","status":"in_progress"}}),
            ),
            2,
        );
        apply_event(
            &mut t,
            &ev(json!({"hook_event_name":"TaskCompleted","task_id":"1"})),
            3,
        );
        let st: Vec<_> = t.todos.iter().map(|t| t.status.as_str()).collect();
        assert_eq!(st, ["completed", "in_progress"]);

        let lines: Vec<String> = render(&[s], None, 30).into_iter().map(|l| l.text).collect();
        assert!(lines.contains(&"  tasks 1/3 done".to_string()), "{lines:?}");
        assert!(lines.contains(&"  ▶ Add tests".to_string()));
        assert!(lines.contains(&"  ◦ Ship".to_string()));
        assert!(!lines.iter().any(|l| l.contains("Write panel")));
    }

    #[test]
    fn hook_files_round_trip_and_waiting_sorts_first() {
        let dir = std::env::temp_dir().join(format!(
            "tuiosd-agents-{}",
            now_secs() ^ std::process::id() as u64
        ));
        let mut a = ev(json!({"hook_event_name":"UserPromptSubmit","prompt":"a"}));
        a["session_id"] = json!("one");
        record_event(&dir, &a).unwrap();
        let mut b = ev(
            json!({"hook_event_name":"Notification","notification_type":"permission_prompt","message":"ok?"}),
        );
        b["session_id"] = json!("two");
        record_event(&dir, &b).unwrap();
        let ss = load_sessions(&dir, now_secs());
        assert_eq!(ss.len(), 2);
        assert_eq!(ss[0].session_id, "two");
        let lines = render(&ss, None, 30);
        assert_eq!(lines[1].text, "! tui-os  needs you");
        assert_eq!(lines[1].style.fg, tuios_proto::Color::Indexed(1));
        let mut end = ev(json!({"hook_event_name":"SessionEnd"}));
        end["session_id"] = json!("two");
        record_event(&dir, &end).unwrap();
        assert_eq!(load_sessions(&dir, now_secs()).len(), 1);
        // Stale sessions disappear.
        assert!(load_sessions(&dir, now_secs() + STALE_SECS + 1).is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn settings_snippet_lists_the_events() {
        let s = claude_settings("/usr/local/bin/tuiosd");
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(
            v["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "/usr/local/bin/tuiosd hook claude"
        );
    }
}
