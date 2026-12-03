//! Who may connect: the TLS identity clients pin, paired device keys,
//! pairing codes, and short-lived resume tokens.
//!
//! State files, next to the config file:
//! - `tls-cert.der`, `tls-key.der`: self-signed certificate, made on first run.
//!   Clients pin its SHA-256, so there is no CA to manage.
//! - `devices.toml`: paired devices (name + public key). `tuiosd devices
//!   revoke` edits it and the daemon notices within seconds.
//! - `pairing.toml`: the code from `tuiosd pair`, valid 10 minutes, 5 tries.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tuios_proto::{hex, normalize_code, pair_mac, sha256, unhex, AuthError, CertFingerprint};

pub const PAIRING_MINUTES: u64 = 10;
const PAIRING_TRIES: u32 = 5;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Writes `bytes` to `path` atomically, readable only by this user.
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("writing {}", tmp.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

// ---------------------------------------------------------------- TLS

pub struct TlsIdentity {
    pub config: Arc<rustls::ServerConfig>,
    pub fingerprint: CertFingerprint,
}

/// Loads the server certificate, creating it on first run.
pub fn load_or_create_tls(dir: &Path) -> Result<TlsIdentity> {
    let cert_path = dir.join("tls-cert.der");
    let key_path = dir.join("tls-key.der");
    if !cert_path.exists() || !key_path.exists() {
        std::fs::create_dir_all(dir)?;
        let names = vec!["tuiosd".to_string(), "localhost".to_string()];
        let ck = rcgen::generate_simple_self_signed(names).context("making a TLS certificate")?;
        write_private(&key_path, &ck.key_pair.serialize_der())?;
        write_private(&cert_path, ck.cert.der())?;
        log::info!("created TLS certificate {}", cert_path.display());
    }
    let cert = std::fs::read(&cert_path)?;
    let key = std::fs::read(&key_path)?;
    let fingerprint = sha256(&cert);
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![rustls::pki_types::CertificateDer::from(cert)],
            rustls::pki_types::PrivateKeyDer::Pkcs8(key.into()),
        )
        .context("loading the TLS certificate")?;
    Ok(TlsIdentity {
        config: Arc::new(config),
        fingerprint,
    })
}

/// `ab:cd:...` for people to compare.
pub fn pretty_fingerprint(fp: &CertFingerprint) -> String {
    fp.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

// ---------------------------------------------------------------- devices

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    /// SubjectPublicKeyInfo DER, hex.
    pub key: String,
    /// Unix seconds.
    pub paired: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct DeviceFile {
    #[serde(default, rename = "device")]
    devices: Vec<Device>,
}

pub fn devices_path(dir: &Path) -> PathBuf {
    dir.join("devices.toml")
}

pub fn load_devices(dir: &Path) -> Result<Vec<Device>> {
    let path = devices_path(dir);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(toml::from_str::<DeviceFile>(&text)
            .with_context(|| format!("parsing {}", path.display()))?
            .devices),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

fn save_devices(dir: &Path, devices: Vec<Device>) -> Result<()> {
    let text = toml::to_string(&DeviceFile { devices })?;
    write_private(&devices_path(dir), text.as_bytes())
}

/// Adds a device (replacing one with the same key); returns the name used.
pub fn add_device(dir: &Path, wanted: &str, key: &[u8]) -> Result<String> {
    let key_hex = hex(key);
    let mut devices = load_devices(dir)?;
    devices.retain(|d| d.key != key_hex);
    let base: String = wanted
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    let base = if base.is_empty() {
        "device".into()
    } else {
        base
    };
    let mut name = base.clone();
    let mut n = 2;
    while devices.iter().any(|d| d.name == name) {
        name = format!("{base}-{n}");
        n += 1;
    }
    devices.push(Device {
        name: name.clone(),
        key: key_hex,
        paired: now_secs(),
    });
    save_devices(dir, devices)?;
    Ok(name)
}

/// Removes the device called `name`. Returns false if there was none.
pub fn revoke_device(dir: &Path, name: &str) -> Result<bool> {
    let mut devices = load_devices(dir)?;
    let before = devices.len();
    devices.retain(|d| d.name != name);
    if devices.len() == before {
        return Ok(false);
    }
    save_devices(dir, devices)?;
    Ok(true)
}

pub fn find_device(dir: &Path, key: &[u8]) -> Option<Device> {
    let key_hex = hex(key);
    load_devices(dir)
        .ok()?
        .into_iter()
        .find(|d| d.key == key_hex)
}

/// Checks an ECDSA P-256 / SHA-256 DER signature by a SubjectPublicKeyInfo key.
pub fn verify_signature(public_key: &[u8], payload: &[u8], signature: &[u8]) -> bool {
    let Ok(vk) = VerifyingKey::from_public_key_der(public_key) else {
        return false;
    };
    let Ok(sig) = Signature::from_der(signature) else {
        return false;
    };
    // Android Keystore may return high-S signatures; both forms are valid.
    let sig = sig.normalize_s().unwrap_or(sig);
    vk.verify(payload, &sig).is_ok()
}

// ---------------------------------------------------------------- pairing

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Pairing {
    code: String,
    name: Option<String>,
    expires: u64,
    tries: u32,
}

fn pairing_path(dir: &Path) -> PathBuf {
    dir.join("pairing.toml")
}

/// Starts a pairing window (`tuiosd pair`); returns the 8-digit code.
pub fn start_pairing(dir: &Path, name: Option<&str>) -> Result<String> {
    std::fs::create_dir_all(dir)?;
    let code = format!("{:08}", OsRng.next_u64() % 100_000_000);
    let p = Pairing {
        code: code.clone(),
        name: name.map(String::from),
        expires: now_secs() + PAIRING_MINUTES * 60,
        tries: 0,
    };
    write_private(&pairing_path(dir), toml::to_string(&p)?.as_bytes())?;
    Ok(code)
}

pub fn cancel_pairing(dir: &Path) {
    let _ = std::fs::remove_file(pairing_path(dir));
}

pub fn pairing_pending(dir: &Path) -> bool {
    pairing_path(dir).exists()
}

/// `1234-5678`.
pub fn pretty_code(code: &str) -> String {
    if code.len() == 8 {
        format!("{}-{}", &code[..4], &code[4..])
    } else {
        code.to_string()
    }
}

/// Checks a pairing attempt. On success the device is saved and its name
/// returned; the code can't be used again.
pub fn complete_pairing(
    dir: &Path,
    device_name: &str,
    nonce: &[u8; 32],
    cert: &CertFingerprint,
    public_key: &[u8],
    code_mac: &[u8; 32],
) -> std::result::Result<String, AuthError> {
    let path = pairing_path(dir);
    let mut p: Pairing = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .ok_or(AuthError::NoPairing)?;
    if now_secs() > p.expires {
        cancel_pairing(dir);
        return Err(AuthError::NoPairing);
    }
    let expected = pair_mac(&normalize_code(&p.code), nonce, cert, public_key);
    if !bool::from(expected.ct_eq(code_mac)) {
        p.tries += 1;
        if p.tries >= PAIRING_TRIES {
            cancel_pairing(dir);
        } else if let Ok(text) = toml::to_string(&p) {
            let _ = write_private(&path, text.as_bytes());
        }
        return Err(AuthError::BadCode);
    }
    cancel_pairing(dir);
    let wanted = p.name.as_deref().unwrap_or(device_name);
    add_device(dir, wanted, public_key).map_err(|e| {
        log::error!("saving the paired device: {e:#}");
        AuthError::NoPairing
    })
}

// ---------------------------------------------------------------- resume

/// Token hash -> (device key, expiry).
type TokenMap = HashMap<[u8; 32], (Vec<u8>, Instant)>;

/// Resume tokens, kept only in memory: a daemon restart means one more
/// fingerprint touch, nothing worse.
pub struct ResumeTokens {
    ttl: Duration,
    tokens: Mutex<TokenMap>,
}

impl ResumeTokens {
    pub fn new(ttl: Duration) -> ResumeTokens {
        ResumeTokens {
            ttl,
            tokens: Mutex::new(HashMap::new()),
        }
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }

    pub fn issue(&self, key: &[u8]) -> Vec<u8> {
        let mut token = vec![0u8; 32];
        OsRng.fill_bytes(&mut token);
        let now = Instant::now();
        let mut map = self.tokens.lock().unwrap();
        map.retain(|_, (_, exp)| *exp > now);
        map.insert(sha256(&token), (key.to_vec(), now + self.ttl));
        token
    }

    /// The device key a valid token belongs to. Tokens are reusable until
    /// they expire, so a flaky connection can reconnect several times.
    pub fn check(&self, token: &[u8]) -> Option<Vec<u8>> {
        let map = self.tokens.lock().unwrap();
        match map.get(&sha256(token)) {
            Some((key, exp)) if *exp > Instant::now() => Some(key.clone()),
            _ => None,
        }
    }
}

/// Parses a hex public key from `devices.toml`.
pub fn device_key(d: &Device) -> Result<Vec<u8>> {
    match unhex(&d.key) {
        Some(k) if !k.is_empty() => Ok(k),
        _ => bail!("device {:?} has a malformed key", d.name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::SigningKey;
    use p256::pkcs8::EncodePublicKey;

    fn tempdir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("tuiosd-auth-{}", OsRng.next_u64()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn keypair() -> (SigningKey, Vec<u8>) {
        let sk = SigningKey::random(&mut OsRng);
        let pk = sk
            .verifying_key()
            .to_public_key_der()
            .unwrap()
            .as_bytes()
            .to_vec();
        (sk, pk)
    }

    #[test]
    fn signatures_verify_only_for_the_right_key_and_payload() {
        let (sk, pk) = keypair();
        let (_, other) = keypair();
        let sig: Signature = sk.sign(b"payload");
        let der = sig.to_der().as_bytes().to_vec();
        assert!(verify_signature(&pk, b"payload", &der));
        assert!(!verify_signature(&pk, b"payloaD", &der));
        assert!(!verify_signature(&other, b"payload", &der));
        assert!(!verify_signature(b"junk", b"payload", &der));
    }

    #[test]
    fn pairing_accepts_the_right_code_once() {
        let dir = tempdir();
        let (_, pk) = keypair();
        let (nonce, cert) = ([1; 32], [2; 32]);
        assert_eq!(
            complete_pairing(&dir, "boox", &nonce, &cert, &pk, &[0; 32]),
            Err(AuthError::NoPairing)
        );
        let code = start_pairing(&dir, None).unwrap();
        let wrong = pair_mac("00000000", &nonce, &cert, &pk);
        assert_eq!(
            complete_pairing(&dir, "boox", &nonce, &cert, &pk, &wrong),
            Err(AuthError::BadCode)
        );
        let right = pair_mac(&code, &nonce, &cert, &pk);
        assert_eq!(
            complete_pairing(&dir, "boox", &nonce, &cert, &pk, &right),
            Ok("boox".into())
        );
        assert!(find_device(&dir, &pk).is_some());
        // Used up.
        assert_eq!(
            complete_pairing(&dir, "boox", &nonce, &cert, &pk, &right),
            Err(AuthError::NoPairing)
        );
        // A second device with the same name gets a suffix; revoke removes it.
        let (_, pk2) = keypair();
        assert_eq!(add_device(&dir, "boox", &pk2).unwrap(), "boox-2");
        assert!(revoke_device(&dir, "boox").unwrap());
        assert!(find_device(&dir, &pk).is_none());
        assert!(find_device(&dir, &pk2).is_some());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn pairing_locks_after_five_wrong_codes() {
        let dir = tempdir();
        let (_, pk) = keypair();
        let code = start_pairing(&dir, Some("laptop")).unwrap();
        let wrong = pair_mac("99999999", &[0; 32], &[0; 32], &pk);
        for _ in 0..5 {
            let _ = complete_pairing(&dir, "x", &[0; 32], &[0; 32], &pk, &wrong);
        }
        let right = pair_mac(&code, &[0; 32], &[0; 32], &pk);
        assert_eq!(
            complete_pairing(&dir, "x", &[0; 32], &[0; 32], &pk, &right),
            Err(AuthError::NoPairing)
        );
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn tls_identity_is_stable_across_restarts() {
        let dir = tempdir();
        let a = load_or_create_tls(&dir).unwrap().fingerprint;
        let b = load_or_create_tls(&dir).unwrap().fingerprint;
        assert_eq!(a, b);
        std::fs::remove_dir_all(dir).ok();
    }
}
