//! Apple Health section of the left panel. Reads the read-only snapshot that
//! `~/tuiosd-health/export-health.sh` writes from Conduit's data in the Hermes
//! pod (schema 1, see the project's apple-health/README.md). tuiosd never
//! touches the Hermes database itself.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::Value;

use crate::panels::{fit, publish, PanelLine, PanelTx};

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct HealthConfig {
    /// The snapshot file. A missing file hides the section.
    pub file: PathBuf,
    pub interval_secs: u64,
}

impl Default for HealthConfig {
    fn default() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        HealthConfig {
            file: home.join(".local/share/tuiosd/health.json"),
            interval_secs: 60,
        }
    }
}

fn f(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite())
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// "15m", "3h", "2d": coarse, so the line changes rarely.
fn age(secs: u64) -> String {
    match secs {
        0..=299 => "just now".into(),
        300..=3599 => format!("{}m ago", secs / 300 * 5),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

/// 434 -> "7h14".
fn hm(min: f64) -> String {
    let m = min.max(0.0).round() as u64;
    format!("{}h{:02}", m / 60, m % 60)
}

fn thousands(n: f64) -> String {
    let n = n.max(0.0).round() as u64;
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// One block per value, scaled to the largest.
fn sparkline(vals: &[f64]) -> String {
    const B: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let max = vals.iter().cloned().fold(0.0, f64::max);
    vals.iter()
        .map(|v| {
            if max <= 0.0 {
                B[0]
            } else {
                B[((v / max) * 7.0).round().clamp(0.0, 7.0) as usize]
            }
        })
        .collect()
}

/// "2026-12-25T23:41:00+08:00" -> "23:41".
fn clock(t: &str) -> &str {
    match t.find('T') {
        Some(i) if t.len() >= i + 6 => &t[i + 1..i + 6],
        _ => t,
    }
}

pub fn render(snap: &Value, now: u64, w: usize) -> Vec<PanelLine> {
    let mut out = Vec::new();
    let synced = snap.get("last_sync").and_then(Value::as_u64);
    let stale = synced.is_none_or(|t| now.saturating_sub(t) > 6 * 3600);
    let head = match synced {
        Some(t) => format!("Health  synced {}", age(now.saturating_sub(t))),
        None => "Health  never synced".into(),
    };
    out.push(if stale {
        PanelLine::alert(fit(&head, w))
    } else {
        PanelLine::bold(fit(&head, w))
    });
    let today = snap.get("today").and_then(Value::as_str).unwrap_or("");
    let days: Vec<&Value> = snap
        .get("days")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let day = days
        .iter()
        .rev()
        .find(|d| d.get("date").and_then(Value::as_str) == Some(today))
        .or(days.last())
        .copied();
    if let Some(d) = day {
        let label = if d.get("date").and_then(Value::as_str) == Some(today) {
            "Today"
        } else {
            "Last day"
        };
        if let Some(s) = f(d, "steps") {
            out.push(PanelLine::plain(fit(
                &format!("{label} {} steps", thousands(s)),
                w,
            )));
        }
        let mut ring = Vec::new();
        if let Some(k) = f(d, "active_kcal") {
            ring.push(format!("Move {k:.0}kcal"));
        }
        if let Some(m) = f(d, "exercise_min") {
            ring.push(format!("Ex {m:.0}m"));
        }
        if let Some(m) = f(d, "stand_min") {
            ring.push(format!("St {}h", (m / 60.0).round()));
        }
        if !ring.is_empty() {
            out.push(PanelLine::plain(fit(&ring.join(" "), w)));
        }
    }
    // Heart numbers come in late in the day: use the latest day that has each.
    let latest = |k: &str| days.iter().rev().find_map(|d| f(d, k));
    let mut heart = Vec::new();
    if let Some(r) = latest("resting_hr") {
        heart.push(format!("Rest HR {r:.0}"));
    }
    if let Some(h) = latest("hrv_ms") {
        heart.push(format!("HRV {h:.0}ms"));
    }
    if !heart.is_empty() {
        out.push(PanelLine::plain(fit(&heart.join("  "), w)));
    }
    let mut fit_line = Vec::new();
    if let Some(v) = latest("vo2_max") {
        fit_line.push(format!("VO2max {v:.1}"));
    }
    if let Some(s) = latest("spo2") {
        fit_line.push(format!("SpO2 {s:.0}%"));
    }
    if !fit_line.is_empty() {
        out.push(PanelLine::plain(fit(&fit_line.join("  "), w)));
    }
    if let Some(n) = snap
        .get("nights")
        .and_then(Value::as_array)
        .and_then(|a| a.last())
    {
        if let Some(asleep) = f(n, "asleep") {
            out.push(PanelLine::plain(fit(&format!("Sleep {}", hm(asleep)), w)));
            let stages: Vec<String> = [("deep", "Deep"), ("rem", "REM"), ("core", "Core")]
                .iter()
                .filter_map(|(k, l)| f(n, k).map(|m| format!("{l} {}", hm(m))))
                .collect();
            if !stages.is_empty() {
                out.push(PanelLine::dim(fit(&format!("  {}", stages.join(" ")), w)));
            }
            let bed = n.get("bedtime").and_then(Value::as_str).map(clock);
            let wake = n.get("wake_time").and_then(Value::as_str).map(clock);
            if let (Some(b), Some(wk)) = (bed, wake) {
                let woke = f(n, "wake_count")
                    .filter(|c| *c > 0.0)
                    .map(|c| format!(", woke {c:.0}×"))
                    .unwrap_or_default();
                out.push(PanelLine::dim(fit(&format!("  {b} → {wk}{woke}"), w)));
            }
        }
    }
    let week: Vec<f64> = days
        .iter()
        .rev()
        .take(7)
        .rev()
        .map(|d| f(d, "steps").unwrap_or(0.0))
        .collect();
    if week.len() >= 2 {
        let avg = week.iter().sum::<f64>() / week.len() as f64;
        out.push(PanelLine::plain(fit(
            &format!("7d {} avg {:.1}k", sparkline(&week), avg / 1000.0),
            w,
        )));
    }
    if let Some(wo) = snap
        .get("workouts")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
    {
        let act = wo
            .get("activity")
            .and_then(Value::as_str)
            .unwrap_or("Workout");
        let mut s = format!("Last {act}");
        if let Some(d) = f(wo, "distance_m").filter(|d| *d > 0.0) {
            s.push_str(&format!(" {:.1}km", d / 1000.0));
        }
        if let Some(m) = f(wo, "duration_min") {
            s.push_str(&format!(" {m:.0}m"));
        }
        out.push(PanelLine::plain(fit(&s, w)));
    }
    out
}

fn load(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub async fn run(cfg: HealthConfig, width: usize, tx: PanelTx) {
    let mut tick = tokio::time::interval(Duration::from_secs(cfg.interval_secs.max(10)));
    loop {
        tick.tick().await;
        let lines = match load(&cfg.file) {
            Some(v) if v.get("schema").and_then(Value::as_u64) == Some(1) => {
                render(&v, now_secs(), width)
            }
            Some(_) => vec![
                PanelLine::bold("Health"),
                PanelLine::dim("unknown snapshot format"),
            ],
            None => Vec::new(),
        };
        publish(&tx, lines);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn renders_today_sleep_and_freshness() {
        let now = 1_000_000;
        let snap = json!({
            "schema": 1, "last_sync": now - 900, "today": "2026-12-26",
            "days": [
                {"date": "2026-12-24", "steps": 9000, "resting_hr": 57, "hrv_ms": 41, "vo2_max": 44.12},
                {"date": "2026-12-25", "steps": 12000},
                {"date": "2026-12-26", "steps": 8432, "active_kcal": 412, "exercise_min": 34, "stand_min": 540}
            ],
            "nights": [{"date": "2026-12-26", "asleep": 434, "deep": 65, "rem": 100, "core": 260,
                        "bedtime": "2026-12-25T23:41:00+08:00", "wake_time": "2026-12-26T07:02:00+08:00", "wake_count": 3}],
            "workouts": [{"activity": "Run", "distance_m": 5200, "duration_min": 31}]
        });
        let lines: Vec<String> = render(&snap, now, 30).into_iter().map(|l| l.text).collect();
        assert_eq!(lines[0], "Health  synced 15m ago");
        assert!(
            lines.contains(&"Today 8,432 steps".to_string()),
            "{lines:?}"
        );
        assert!(lines.contains(&"Move 412kcal Ex 34m St 9h".to_string()));
        assert!(lines.contains(&"Rest HR 57  HRV 41ms".to_string()));
        assert!(lines.contains(&"VO2max 44.1".to_string()));
        assert!(lines.contains(&"Sleep 7h14".to_string()));
        assert!(
            lines.contains(&"  Deep 1h05 REM 1h40 Core 4h20".to_string()),
            "{lines:?}"
        );
        assert!(lines.contains(&"  23:41 → 07:02, woke 3×".to_string()));
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("7d ") && l.ends_with("avg 9.8k")),
            "{lines:?}"
        );
        assert!(lines.contains(&"Last Run 5.2km 31m".to_string()));
    }

    #[test]
    fn stale_sync_is_flagged() {
        let lines = render(&json!({"schema": 1, "last_sync": 0}), 3 * 86_400, 30);
        assert_eq!(lines[0].text, "Health  synced 3d ago");
        assert_eq!(lines[0].style.fg, tuios_proto::Color::Indexed(1));
        assert_eq!(age(299), "just now");
        assert_eq!(age(3599), "55m ago");
        assert_eq!(thousands(1234567.0), "1,234,567");
    }
}
