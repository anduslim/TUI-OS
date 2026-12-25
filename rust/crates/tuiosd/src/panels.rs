//! Side panels: short text blocks drawn beside the terminal, each fed by a
//! background task (Prometheus metrics, agent status). A panel's contents are
//! published on a watch channel; every client draws the panels it has open.
//!
//! Panels only change when their text changes, and values are rounded, so an
//! idle panel costs no E-ink refreshes.

use std::sync::Arc;

use tokio::sync::watch;
use tuios_proto::{Color, Style};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelLine {
    pub text: String,
    pub style: Style,
}

impl PanelLine {
    pub fn plain(text: impl Into<String>) -> PanelLine {
        PanelLine {
            text: text.into(),
            style: Style::default(),
        }
    }

    pub fn bold(text: impl Into<String>) -> PanelLine {
        PanelLine {
            text: text.into(),
            style: Style {
                flags: Style::BOLD,
                ..Style::default()
            },
        }
    }

    pub fn dim(text: impl Into<String>) -> PanelLine {
        PanelLine {
            text: text.into(),
            style: Style {
                flags: Style::DIM,
                ..Style::default()
            },
        }
    }

    /// An accent line (red on the E-ink palette): needs attention.
    pub fn alert(text: impl Into<String>) -> PanelLine {
        PanelLine {
            text: text.into(),
            style: Style {
                fg: Color::Indexed(1),
                flags: Style::BOLD,
                ..Style::default()
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Panel {
    pub lines: Vec<PanelLine>,
}

pub type PanelRx = watch::Receiver<Arc<Panel>>;
pub type PanelTx = watch::Sender<Arc<Panel>>;

pub fn channel(initial: Vec<PanelLine>) -> (PanelTx, PanelRx) {
    watch::channel(Arc::new(Panel { lines: initial }))
}

/// Publishes `lines` only if they differ from what is shown.
pub fn publish(tx: &PanelTx, lines: Vec<PanelLine>) {
    tx.send_if_modified(|cur| {
        if cur.lines == lines {
            false
        } else {
            *cur = Arc::new(Panel { lines });
            true
        }
    });
}

/// `██████░░░░` for a 0..=1 fraction.
pub fn bar(frac: f64, width: usize) -> String {
    let frac = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let full = (frac * width as f64).round() as usize;
    "█".repeat(full) + &"░".repeat(width - full)
}

/// 1536 -> "1.5K", in powers of 1024, one decimal under 10.
pub fn human_bytes(b: f64) -> String {
    let units = ["B", "K", "M", "G", "T", "P"];
    let mut v = b.max(0.0);
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v < 10.0 && i > 0 {
        format!("{v:.1}{}", units[i])
    } else {
        format!("{v:.0}{}", units[i])
    }
}

/// Cuts `s` to `width` characters, ending in "…" when cut.
pub fn fit(s: &str, width: usize) -> String {
    let n = s.chars().count();
    if n <= width {
        s.to_string()
    } else if width == 0 {
        String::new()
    } else {
        s.chars().take(width - 1).collect::<String>() + "…"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(bar(0.5, 4), "██░░");
        assert_eq!(bar(f64::NAN, 2), "░░");
        assert_eq!(bar(7.0, 2), "██");
        assert_eq!(human_bytes(1536.0), "1.5K");
        assert_eq!(human_bytes(24.0 * 1024.0 * 1024.0 * 1024.0), "24G");
        assert_eq!(human_bytes(12.0), "12B");
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("ab", 4), "ab");
    }

    #[test]
    fn publish_skips_identical_text() {
        let (tx, mut rx) = channel(vec![]);
        rx.borrow_and_update();
        publish(&tx, vec![PanelLine::plain("a")]);
        assert!(rx.has_changed().unwrap());
        rx.borrow_and_update();
        publish(&tx, vec![PanelLine::plain("a")]);
        assert!(!rx.has_changed().unwrap());
    }
}
