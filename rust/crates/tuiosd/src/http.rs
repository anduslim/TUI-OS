//! A tiny HTTP/1.0 GET client for the panels' local sources (Prometheus,
//! Hermes). Both are plain HTTP on the Olares host or cluster, so this avoids
//! pulling in a full HTTP stack. HTTP/1.0 means no chunked bodies: the server
//! sends the body and closes.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const MAX_BODY: usize = 8 * 1024 * 1024;

/// `http://host[:port]/path?query` -> (host, port, path).
fn split_url(url: &str) -> Result<(String, u16, String)> {
    let rest = url
        .strip_prefix("http://")
        .context("only http:// URLs are supported for panel sources")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().context("bad port")?),
        None => (authority.to_string(), 80),
    };
    if host.is_empty() {
        bail!("no host in {url}");
    }
    Ok((host, port, path.to_string()))
}

/// Percent-encodes a query parameter value.
pub fn encode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// GETs `url` and returns the body of a 2xx response.
pub async fn get(url: &str, headers: &[(&str, &str)], timeout: Duration) -> Result<Vec<u8>> {
    tokio::time::timeout(timeout, get_inner(url, headers))
        .await
        .with_context(|| format!("{} timed out", redact(url)))?
}

fn redact(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

async fn get_inner(url: &str, headers: &[(&str, &str)]) -> Result<Vec<u8>> {
    let (host, port, path) = split_url(url)?;
    let mut stream = TcpStream::connect((host.as_str(), port))
        .await
        .with_context(|| format!("connecting to {host}:{port}"))?;
    let mut req = format!("GET {path} HTTP/1.0\r\nHost: {host}:{port}\r\nAccept: application/json\r\nUser-Agent: tuiosd\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).await?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_BODY {
            bail!("response from {} too large", redact(url));
        }
    }
    let end = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .context("malformed HTTP response")?;
    let head = String::from_utf8_lossy(&buf[..end]);
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .context("malformed HTTP status line")?;
    if !(200..300).contains(&status) {
        bail!("{} answered HTTP {status}", redact(url));
    }
    Ok(buf[end + 4..].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn urls_split() {
        assert_eq!(
            split_url("http://127.0.0.1:9090/api/v1/query?q=1").unwrap(),
            ("127.0.0.1".into(), 9090, "/api/v1/query?q=1".into())
        );
        assert_eq!(split_url("http://h").unwrap(), ("h".into(), 80, "/".into()));
        assert!(split_url("https://h").is_err());
        assert_eq!(encode_query("a b{x=\"1\"}"), "a%20b%7Bx%3D%221%22%7D");
    }

    #[tokio::test]
    async fn gets_a_body_and_rejects_errors() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            for reply in [
                "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"ok\":1}",
                "HTTP/1.0 401 Unauthorized\r\n\r\nno",
            ] {
                let (mut s, _) = l.accept().await.unwrap();
                let mut b = [0u8; 1024];
                let _ = s.read(&mut b).await;
                s.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        let url = format!("http://{addr}/x");
        let body = get(&url, &[], Duration::from_secs(2)).await.unwrap();
        assert_eq!(body, b"{\"ok\":1}");
        assert!(get(&url, &[], Duration::from_secs(2)).await.is_err());
    }
}
