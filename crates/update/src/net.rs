//! HTTPS for the catalog and the MSI: system trust store, no redirects, no conditional or
//! compressed responses, hard size limits, nothing about the user in the request.

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::Digest as _;

use crate::catalog::MAX_ENVELOPE_BYTES;

pub const CATALOG_TIMEOUT: Duration = Duration::from_secs(15);
pub const PACKAGE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetError {
    /// TLS, DNS, connection, timeout.
    Transport(String),
    /// Anything but `200 OK`.
    Status(u16),
    /// The body is longer than allowed.
    TooLarge,
    /// The download is shorter than the catalog says, or its hash differs.
    Mismatch(String),
    Cancelled,
    Disk(String),
}

impl std::fmt::Display for NetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NetError::Transport(e) => write!(f, "{e}"),
            NetError::Status(s) => write!(f, "server answered HTTP {s}"),
            NetError::TooLarge => write!(f, "response is larger than allowed"),
            NetError::Mismatch(e) => write!(f, "{e}"),
            NetError::Cancelled => write!(f, "cancelled"),
            NetError::Disk(e) => write!(f, "{e}"),
        }
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    let config = ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(true)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent("Deskwerk-Update/1")
        .tls_config(tls)
        .build();
    ureq::Agent::new_with_config(config)
}

fn transport(e: ureq::Error) -> NetError {
    match e {
        ureq::Error::BodyExceedsLimit(_) => NetError::TooLarge,
        other => NetError::Transport(other.to_string()),
    }
}

/// `GET <catalog>`: the raw body of a `200`, at most 512 KiB.
pub fn fetch_catalog(url: &str) -> Result<Vec<u8>, NetError> {
    let mut resp =
        agent(CATALOG_TIMEOUT).get(url).header("Accept", "application/json").header("Cache-Control", "no-cache").call().map_err(transport)?;
    if resp.status().as_u16() != 200 {
        return Err(NetError::Status(resp.status().as_u16()));
    }
    let body = resp.body_mut().with_config().limit(MAX_ENVELOPE_BYTES as u64 + 1).read_to_vec().map_err(transport)?;
    if body.len() > MAX_ENVELOPE_BYTES {
        return Err(NetError::TooLarge);
    }
    Ok(body)
}

/// Downloads `url` into `dest` (a new file), reading at most `bytes`, and checks the exact
/// length and SHA-256. A failed download leaves no file behind.
pub fn download(url: &str, dest: &Path, bytes: u64, sha256: &[u8; 32], cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), NetError> {
    let result = download_inner(url, dest, bytes, sha256, cancel, progress);
    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

fn download_inner(url: &str, dest: &Path, bytes: u64, sha256: &[u8; 32], cancel: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), NetError> {
    let resp = agent(PACKAGE_TIMEOUT).get(url).header("Accept", "application/octet-stream").call().map_err(transport)?;
    if resp.status().as_u16() != 200 {
        return Err(NetError::Status(resp.status().as_u16()));
    }
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| NetError::Disk(e.to_string()))?;
    }
    let mut file = std::fs::File::create(dest).map_err(|e| NetError::Disk(e.to_string()))?;
    // One byte over the limit tells "too long" apart from "exactly right".
    let mut reader = resp.into_body().into_with_config().limit(bytes + 1).reader();
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut done: u64 = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(NetError::Cancelled);
        }
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                return Err(if e.to_string().contains("limit") { NetError::TooLarge } else { NetError::Transport(e.to_string()) });
            }
        };
        done += n as u64;
        if done > bytes {
            return Err(NetError::TooLarge);
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| NetError::Disk(e.to_string()))?;
        progress(done);
    }
    file.sync_all().map_err(|e| NetError::Disk(e.to_string()))?;
    if done != bytes {
        return Err(NetError::Mismatch(format!("package is {done} bytes, the catalog says {bytes}")));
    }
    if hasher.finalize().as_slice() != sha256 {
        return Err(NetError::Mismatch("package SHA-256 differs from the catalog".into()));
    }
    Ok(())
}
