//! Wire protocol between `tuiosd` (on the Olares One) and its thin clients.
//!
//! The server owns every terminal and all layout. It sends the client a cell
//! grid as [`Frame`]s: a full snapshot after connecting or resizing, then only
//! the rows that changed. The client draws cells and sends input back. Messages
//! are `postcard`-encoded, one per binary WebSocket message.

pub mod grid;

use serde::{Deserialize, Serialize};

pub use grid::{Cell, Color, Line, Run, Screen, Style};

/// Bumped on any incompatible change to the messages below.
pub const PROTO_VERSION: u16 = 2;

/// Default TCP port `tuiosd` listens on.
pub const DEFAULT_PORT: u16 = 7420;

/// Modifier bits for [`ClientMsg::Key`].
pub mod mods {
    pub const SHIFT: u8 = 1;
    pub const ALT: u8 = 2;
    pub const CTRL: u8 = 4;
    pub const META: u8 = 8;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Key {
    /// A character key pressed together with Ctrl and/or Alt. Plain typing
    /// arrives as [`ClientMsg::Text`] instead, so keyboard layouts just work.
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1 to F12.
    F(u8),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// First message on every connection, answering [`ServerMsg::Challenge`].
    Hello {
        proto: u16,
        /// Device name for logs and the pairing list, e.g. "boox" or "laptop".
        device: String,
        cols: u16,
        rows: u16,
        auth: Auth,
    },
    Key {
        key: Key,
        mods: u8,
    },
    /// Typed text (already resolved by the client's keyboard layout).
    Text(String),
    /// Clipboard paste; the server wraps it in bracketed-paste markers when
    /// the program asked for that.
    Paste(String),
    Resize {
        cols: u16,
        rows: u16,
    },
    /// Scroll the view through the scrollback, positive = up (older output).
    Scroll {
        lines: i32,
    },
    /// A tap on a cell. Forwarded as a mouse click when the program enabled
    /// mouse reporting (tmux, k9s).
    Tap {
        col: u16,
        row: u16,
    },
    /// The last frame the client painted.
    Ack {
        frame: u64,
    },
    /// Copy the visible text of the current tab; answered with
    /// [`ServerMsg::Clipboard`].
    CopyScreen,
    /// Switch to tab `index` (0-based). Ctrl+1..9 and taps on the tab bar do
    /// the same on the server.
    SelectTab(u8),
}

/// How a client proves who it is. The device key lives in the Boox's
/// hardware keystore and is released by a fingerprint touch; the laptop keeps
/// a software key in a 0600 file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Auth {
    /// A paired device signs [`auth_payload`] with its key.
    Key {
        /// SubjectPublicKeyInfo DER of the EC P-256 key.
        public_key: Vec<u8>,
        /// ECDSA P-256 / SHA-256 signature, ASN.1 DER.
        signature: Vec<u8>,
    },
    /// First connection of a new device: as `Key`, plus proof that the user
    /// typed the code `tuiosd pair` printed (see [`pair_mac`]).
    Pair {
        public_key: Vec<u8>,
        signature: Vec<u8>,
        code_mac: [u8; 32],
    },
    /// Reconnect within a short window without a new fingerprint (Wi-Fi drop
    /// while the screen stays on). The token came in [`ServerMsg::Welcome`].
    Resume { token: Vec<u8> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthError {
    /// Client and server speak different protocol versions.
    Protocol,
    /// The key is not paired (or was revoked with `tuiosd devices revoke`).
    UnknownDevice,
    BadSignature,
    /// Wrong pairing code, or too many tries.
    BadCode,
    /// No `tuiosd pair` is waiting, or it expired.
    NoPairing,
    /// The resume token expired or the server restarted; sign again.
    ResumeExpired,
}

impl AuthError {
    /// Text for the client's banner.
    pub fn describe(self) -> &'static str {
        match self {
            AuthError::Protocol => "the app and tuiosd versions don't match; update both",
            AuthError::UnknownDevice => "this device isn't paired; run tuiosd pair on the Olares",
            AuthError::BadSignature => "the device key's signature was rejected",
            AuthError::BadCode => "wrong pairing code; run tuiosd pair again",
            AuthError::NoPairing => "no pairing in progress; run tuiosd pair on the Olares first",
            AuthError::ResumeExpired => "session expired",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMsg {
    /// First message on every connection: the nonce the client signs.
    Challenge {
        nonce: [u8; 32],
    },
    Welcome {
        server: String,
        /// The name this device was paired under.
        device: String,
        /// Token for [`Auth::Resume`], valid `resume_secs`.
        resume: Vec<u8>,
        resume_secs: u64,
    },
    /// Authentication failed; the server closes the connection.
    Denied(AuthError),
    Frame(Frame),
    Bell,
    /// The session's program exited; the server starts a new one.
    Exited {
        status: String,
    },
    Error(String),
    /// Text for the client's clipboard: a copied screen, or an OSC 52 copy
    /// from a program (tmux copy mode).
    Clipboard(String),
}

/// One screen update.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub id: u64,
    /// True when `lines` holds every row and the client should drop its grid.
    pub full: bool,
    pub cols: u16,
    pub rows: u16,
    /// Cursor position (col, row), or None when hidden or scrolled away.
    pub cursor: Option<(u16, u16)>,
    pub lines: Vec<Line>,
}

pub fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    postcard::to_stdvec(msg).expect("protocol messages always serialize")
}

pub fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, postcard::Error> {
    postcard::from_bytes(bytes)
}

/// SHA-256 of the server's TLS certificate (DER). Clients pin it.
pub type CertFingerprint = [u8; 32];

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).into()
}

/// What a device signs to log in: the server's nonce bound to the TLS
/// certificate the client pinned, so a signature can't be relayed to another
/// server or replayed later.
pub fn auth_payload(nonce: &[u8; 32], cert: &CertFingerprint) -> Vec<u8> {
    let mut p = b"tuios2-auth\0".to_vec();
    p.extend_from_slice(nonce);
    p.extend_from_slice(cert);
    p
}

/// Proof of the pairing code, binding it to this connection's nonce, the
/// certificate the client saw, and the key being paired.
pub fn pair_mac(
    code: &str,
    nonce: &[u8; 32],
    cert: &CertFingerprint,
    public_key: &[u8],
) -> [u8; 32] {
    use hmac::{Mac, SimpleHmac};
    let mut mac = SimpleHmac::<sha2::Sha256>::new_from_slice(normalize_code(code).as_bytes())
        .expect("HMAC takes any key length");
    mac.update(b"tuios2-pair\0");
    mac.update(nonce);
    mac.update(cert);
    mac.update(public_key);
    mac.finalize().into_bytes().into()
}

/// Pairing codes are digits; spaces and dashes are for reading only.
pub fn normalize_code(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_digit()).collect()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// The pairing link `tuiosd pair` prints:
/// `tuios2://pair?url=wss://100.64.0.1:7420&code=12345678&fp=<hex>`.
/// The fingerprint is optional when the code is typed by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairLink {
    pub url: String,
    pub code: String,
    pub cert: Option<CertFingerprint>,
}

impl PairLink {
    pub fn to_link(&self) -> String {
        let mut s = format!("tuios2://pair?url={}&code={}", self.url, self.code);
        if let Some(fp) = &self.cert {
            s.push_str("&fp=");
            s.push_str(&hex(fp));
        }
        s
    }

    pub fn parse(link: &str) -> Option<PairLink> {
        let query = link.trim().strip_prefix("tuios2://pair?")?;
        let (mut url, mut code, mut cert) = (None, None, None);
        for kv in query.split('&') {
            let (k, v) = kv.split_once('=')?;
            match k {
                "url" => url = Some(v.to_string()),
                "code" => code = Some(normalize_code(v)),
                "fp" => cert = Some(unhex(v)?.try_into().ok()?),
                _ => {}
            }
        }
        Some(PairLink {
            url: url?,
            code: code?,
            cert,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let msgs = vec![
            ClientMsg::Hello {
                proto: PROTO_VERSION,
                device: "boox".into(),
                cols: 80,
                rows: 24,
                auth: Auth::Pair {
                    public_key: vec![1, 2],
                    signature: vec![3],
                    code_mac: [7; 32],
                },
            },
            ClientMsg::Key {
                key: Key::Char('c'),
                mods: mods::CTRL,
            },
            ClientMsg::Text("héllo 世界".into()),
            ClientMsg::Scroll { lines: -3 },
        ];
        for m in msgs {
            let back: ClientMsg = decode(&encode(&m)).unwrap();
            assert_eq!(back, m);
        }
    }

    #[test]
    fn pair_link_round_trips() {
        let l = PairLink {
            url: "wss://100.64.0.1:7420".into(),
            code: "12345678".into(),
            cert: Some([0xab; 32]),
        };
        assert_eq!(PairLink::parse(&l.to_link()), Some(l));
        let typed = PairLink::parse("tuios2://pair?url=wss://h:1&code=1234-5678").unwrap();
        assert_eq!(typed.code, "12345678");
        assert_eq!(typed.cert, None);
        assert_eq!(PairLink::parse("https://x"), None);
    }

    #[test]
    fn pair_mac_ignores_code_formatting_but_binds_everything_else() {
        let n = [1; 32];
        let c = [2; 32];
        let a = pair_mac("1234-5678", &n, &c, b"key");
        assert_eq!(a, pair_mac("12345678", &n, &c, b"key"));
        assert_ne!(a, pair_mac("12345679", &n, &c, b"key"));
        assert_ne!(a, pair_mac("12345678", &n, &[3; 32], b"key"));
        assert_ne!(a, pair_mac("12345678", &n, &c, b"other"));
    }
}
