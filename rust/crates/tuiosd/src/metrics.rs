//! Olares metrics panel: polls Prometheus (the KubeSphere one, reached
//! through the socat proxy on host :9090) and renders a few bars.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::http;
use crate::panels::{bar, fit, human_bytes, publish, PanelLine, PanelTx};

#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct MetricsConfig {
    /// Prometheus HTTP API. On the Olares One the socat proxy serves
    /// KubeSphere's Prometheus on host port 9090.
    pub prometheus_url: String,
    pub interval_secs: u64,
    /// Override any default PromQL by key (cpu, cpu_temp, ram_used,
    /// ram_total, gpu, gpu_temp, gpu_power, vram_used, vram_total, disk_used,
    /// disk_total, data_used, data_total, net_rx, net_tx, load).
    pub queries: HashMap<String, String>,
}

impl Default for MetricsConfig {
    fn default() -> Self {
        MetricsConfig {
            prometheus_url: "http://127.0.0.1:9090".into(),
            interval_secs: 10,
            queries: HashMap::new(),
        }
    }
}

/// Defaults for node-exporter + NVIDIA DCGM, which a stock Olares One runs.
/// Each must reduce to one sample.
pub const DEFAULT_QUERIES: &[(&str, &str)] = &[
    (
        "cpu",
        r#"100 * (1 - avg(rate(node_cpu_seconds_total{mode="idle"}[5m])))"#,
    ),
    ("cpu_temp", "max(node_hwmon_temp_celsius)"),
    (
        "ram_used",
        "sum(node_memory_MemTotal_bytes) - sum(node_memory_MemAvailable_bytes)",
    ),
    ("ram_total", "sum(node_memory_MemTotal_bytes)"),
    ("gpu", "max(DCGM_FI_DEV_GPU_UTIL)"),
    ("gpu_temp", "max(DCGM_FI_DEV_GPU_TEMP)"),
    ("gpu_power", "max(DCGM_FI_DEV_POWER_USAGE)"),
    ("vram_used", "sum(DCGM_FI_DEV_FB_USED) * 1048576"),
    (
        "vram_total",
        "sum(DCGM_FI_DEV_FB_USED + DCGM_FI_DEV_FB_FREE) * 1048576",
    ),
    (
        "disk_used",
        r#"sum(node_filesystem_size_bytes{mountpoint="/"}) - sum(node_filesystem_avail_bytes{mountpoint="/"})"#,
    ),
    (
        "disk_total",
        r#"sum(node_filesystem_size_bytes{mountpoint="/"})"#,
    ),
    // Second disk; empty (and hidden) if there is none.
    (
        "data_used",
        r#"sum(node_filesystem_size_bytes{mountpoint="/olares"}) - sum(node_filesystem_avail_bytes{mountpoint="/olares"})"#,
    ),
    (
        "data_total",
        r#"sum(node_filesystem_size_bytes{mountpoint="/olares"})"#,
    ),
    // KubeSphere scrapes slowly, so raw rate()[1m] is often empty; its
    // recording rules work.
    ("net_rx", "sum(node:node_net_bytes_received:sum_irate)"),
    ("net_tx", "sum(node:node_net_bytes_transmitted:sum_irate)"),
    ("load", "max(node_load1)"),
];

#[derive(Deserialize)]
struct PromResponse {
    status: String,
    #[serde(default)]
    data: Option<PromData>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
struct PromData {
    #[serde(rename = "resultType")]
    result_type: String,
    result: serde_json::Value,
}

/// The single value of a Prometheus instant-query response, if any.
pub fn parse_value(body: &[u8]) -> Result<Option<f64>> {
    let r: PromResponse = serde_json::from_slice(body).context("not a Prometheus response")?;
    if r.status != "success" {
        bail!(r.error.unwrap_or_else(|| "query failed".into()));
    }
    let Some(d) = r.data else { return Ok(None) };
    let sample = match d.result_type.as_str() {
        "scalar" => d.result.get(1).cloned(),
        "vector" => d
            .result
            .get(0)
            .and_then(|s| s.get("value"))
            .and_then(|v| v.get(1))
            .cloned(),
        _ => None,
    };
    let v = sample
        .and_then(|s| s.as_str().and_then(|s| s.parse::<f64>().ok()))
        .filter(|v| v.is_finite());
    Ok(v)
}

async fn query(base: &str, expr: &str) -> Result<Option<f64>> {
    let url = format!(
        "{}/api/v1/query?query={}",
        base.trim_end_matches('/'),
        http::encode_query(expr)
    );
    let body = http::get(&url, &[], Duration::from_secs(5)).await?;
    parse_value(&body)
}

/// Runs forever, publishing the panel every `interval_secs`.
pub async fn run(cfg: MetricsConfig, width: usize, tx: PanelTx) {
    let mut queries: Vec<(String, String)> = DEFAULT_QUERIES
        .iter()
        .map(|(k, q)| (k.to_string(), q.to_string()))
        .collect();
    for (k, q) in queries.iter_mut() {
        if let Some(o) = cfg.queries.get(k.as_str()) {
            *q = o.clone();
        }
    }
    let mut tick = tokio::time::interval(Duration::from_secs(cfg.interval_secs.max(2)));
    loop {
        tick.tick().await;
        let results = futures_util::future::join_all(
            queries.iter().map(|(_, q)| query(&cfg.prometheus_url, q)),
        )
        .await;
        let mut values = HashMap::new();
        let mut errors = Vec::new();
        for ((k, _), r) in queries.iter().zip(results) {
            match r {
                Ok(Some(v)) => {
                    values.insert(k.as_str(), v);
                }
                Ok(None) => {}
                Err(e) => errors.push(format!("{e:#}")),
            }
        }
        let error = (errors.len() == queries.len()).then(|| errors[0].clone());
        publish(&tx, render(&values, error.as_deref(), width));
    }
}

/// The panel text for a set of metric values.
pub fn render(v: &HashMap<&str, f64>, error: Option<&str>, width: usize) -> Vec<PanelLine> {
    let mut out = vec![PanelLine::bold("Olares One")];
    if let Some(e) = error {
        out.push(PanelLine::alert("Metrics offline"));
        for chunk in e.as_bytes().chunks(width.max(1)) {
            out.push(PanelLine::dim(String::from_utf8_lossy(chunk)));
        }
        return out;
    }
    let bw = width.saturating_sub(16).clamp(4, 12);
    let get = |k: &str| v.get(k).copied();
    let temp = |k: &str| get(k).map(|t| format!(" {t:.0}°")).unwrap_or_default();
    let pct_line = |label: &str, pct: Option<f64>, extra: String| -> Option<PanelLine> {
        let p = pct?;
        Some(PanelLine::plain(fit(
            &format!("{label:<5}{} {:>3.0}%{extra}", bar(p / 100.0, bw), p),
            width,
        )))
    };
    let used_line = |label: &str, used: Option<f64>, total: Option<f64>| -> Option<PanelLine> {
        let (u, t) = (used?, total?);
        if t <= 0.0 {
            return None;
        }
        Some(PanelLine::plain(fit(
            &format!(
                "{label:<5}{} {}/{}",
                bar(u / t, bw),
                human_bytes(u).trim_end_matches('B'),
                human_bytes(t)
            ),
            width,
        )))
    };
    out.extend(pct_line("CPU", get("cpu"), temp("cpu_temp")));
    out.extend(used_line("RAM", get("ram_used"), get("ram_total")));
    let watts = get("gpu_power")
        .map(|w| format!(" {w:.0}W"))
        .unwrap_or_default();
    out.extend(pct_line("GPU", get("gpu"), temp("gpu_temp") + &watts));
    out.extend(used_line("VRAM", get("vram_used"), get("vram_total")));
    out.extend(used_line("Disk", get("disk_used"), get("disk_total")));
    out.extend(used_line("Data", get("data_used"), get("data_total")));
    if let (Some(rx), Some(tx)) = (get("net_rx"), get("net_tx")) {
        out.push(PanelLine::plain(fit(
            &format!("Net  ↓{}/s ↑{}/s", human_bytes(rx), human_bytes(tx)),
            width,
        )));
    }
    if let Some(l) = get("load") {
        out.push(PanelLine::plain(format!("Load {l:.1}")));
    }
    if out.len() == 1 {
        out.push(PanelLine::dim("No metrics returned"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vector_scalar_and_empty() {
        let vec = br#"{"status":"success","data":{"resultType":"vector","result":[{"metric":{},"value":[1,"42.5"]}]}}"#;
        assert_eq!(parse_value(vec).unwrap(), Some(42.5));
        let sc = br#"{"status":"success","data":{"resultType":"scalar","result":[1,"7"]}}"#;
        assert_eq!(parse_value(sc).unwrap(), Some(7.0));
        let empty = br#"{"status":"success","data":{"resultType":"vector","result":[]}}"#;
        assert_eq!(parse_value(empty).unwrap(), None);
        let nan = br#"{"status":"success","data":{"resultType":"vector","result":[{"value":[1,"NaN"]}]}}"#;
        assert_eq!(parse_value(nan).unwrap(), None);
        let err = br#"{"status":"error","error":"bad query"}"#;
        assert!(parse_value(err).is_err());
    }

    #[test]
    fn renders_bars_and_hides_missing() {
        let g = 1024.0 * 1024.0 * 1024.0;
        let v: HashMap<&str, f64> = [
            ("cpu", 50.0),
            ("cpu_temp", 61.2),
            ("ram_used", 31.0 * g),
            ("ram_total", 94.0 * g),
            ("vram_used", 12.0 * g),
            ("vram_total", 24.0 * g),
            ("net_rx", 1.5e6),
            ("net_tx", 2048.0),
        ]
        .into_iter()
        .collect();
        let lines: Vec<String> = render(&v, None, 30).into_iter().map(|l| l.text).collect();
        assert_eq!(lines[0], "Olares One");
        assert!(
            lines[1].starts_with("CPU  ███████░░░░░░░") || lines[1].contains(" 50% 61°"),
            "{:?}",
            lines[1]
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with("RAM") && l.contains("31G/94G")),
            "{lines:?}"
        );
        assert!(lines
            .iter()
            .any(|l| l.starts_with("VRAM") && l.contains("12G/24G")));
        assert!(!lines
            .iter()
            .any(|l| l.starts_with("GPU") || l.starts_with("Data")));
        assert!(
            lines.iter().any(|l| l.contains("↓1.4M/s ↑2.0K/s")),
            "{lines:?}"
        );
        assert!(lines.iter().all(|l| l.chars().count() <= 30));
    }

    #[test]
    fn offline_shows_the_error() {
        let lines = render(&HashMap::new(), Some("connecting to 127.0.0.1:9090"), 20);
        assert_eq!(lines[1].text, "Metrics offline");
    }
}
