//! What the updater keeps on disk, per product, in `%LOCALAPPDATA%\Deskwerk\Updates\<productId>`:
//! the trust state (last accepted release per channel and source), the prepared transaction
//! with the signed catalog it came from, the result of the last installation, the staged MSI
//! and the logs. Every JSON file is replaced atomically (written beside it, then renamed).

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::catalog::{hex, parse_hex32};

pub const TRUST_FILE: &str = "trust.json";
pub const TX_FILE: &str = "transaction.json";
pub const RESULT_FILE: &str = "last-result.json";

/// The per-user state directory of a product, created on demand.
pub fn state_dir(product_id: &str) -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).or_else(|| std::env::var_os("XDG_STATE_HOME").map(PathBuf::from))?;
    Some(base.join("Deskwerk").join("Updates").join(product_id))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    // On Windows this is MoveFileExW(MOVEFILE_REPLACE_EXISTING).
    fs::rename(&tmp, path)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(v) => Some(v),
        Err(e) => {
            log::warn!("update state {}: {e}", path.display());
            None
        }
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    write_atomic(path, &bytes)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrustState {
    #[serde(default)]
    pub entries: Vec<TrustEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrustEntry {
    pub channel: String,
    /// The base URL the catalog came from.
    pub source: String,
    pub release_id: i64,
    pub payload_sha256: String,
}

impl TrustState {
    pub fn load(dir: &Path) -> TrustState {
        read_json(&dir.join(TRUST_FILE)).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_json(&dir.join(TRUST_FILE), self)
    }

    pub fn last(&self, channel: &str, source: &str) -> Option<(i64, [u8; 32])> {
        let e = self.entries.iter().find(|e| e.channel == channel && e.source == source)?;
        Some((e.release_id, parse_hex32(&e.payload_sha256)?))
    }

    /// Records an accepted release (the caller checked the sequence first).
    pub fn accept(&mut self, channel: &str, source: &str, release_id: i64, payload_sha256: &[u8; 32]) {
        let entry = TrustEntry { channel: channel.to_owned(), source: source.to_owned(), release_id, payload_sha256: hex(payload_sha256) };
        match self.entries.iter_mut().find(|e| e.channel == channel && e.source == source) {
            Some(e) => *e = entry,
            None => self.entries.push(entry),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    User,
    Machine,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Downloaded and checked, waiting for the user (or the idle moment of a mandatory update).
    Prepared,
    /// Handed to the helper; the app is closing.
    Handoff,
    /// msiexec is running.
    Installing,
}

/// A prepared update: everything the helper needs to check it again on its own.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Transaction {
    pub id: String,
    pub stage: Stage,
    pub channel: String,
    pub source: String,
    pub release_id: i64,
    pub payload_sha256: String,
    /// The exact catalog body (envelope), Base64.
    pub envelope_base64: String,
    pub from_version: String,
    pub version: String,
    pub architecture: String,
    pub msi_sha256: String,
    pub msi_bytes: u64,
    pub msi_path: PathBuf,
    pub scope: Scope,
    pub mandatory: bool,
    pub created_at: String,
}

impl Transaction {
    pub fn load(dir: &Path) -> Option<Transaction> {
        read_json(&dir.join(TX_FILE))
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_json(&dir.join(TX_FILE), self)
    }

    pub fn remove(dir: &Path) {
        let _ = fs::remove_file(dir.join(TX_FILE));
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Installed, and the new version confirmed it started.
    Healthy,
    /// Installed; Windows needs a restart before the new version runs.
    RebootRequired,
    /// The user cancelled (UAC or the installer).
    Cancelled,
    /// Another installation was running.
    Busy,
    /// Checks before msiexec refused the package; nothing was installed.
    Refused,
    /// msiexec failed.
    InstallFailed,
    /// msiexec succeeded but the new version did not confirm it started.
    LaunchFailed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LastResult {
    pub tx: String,
    pub from_version: String,
    pub version: String,
    pub outcome: Outcome,
    /// msiexec's exit code, when it ran.
    pub code: Option<i64>,
    pub message: String,
    pub msi_log: Option<PathBuf>,
    pub helper_log: Option<PathBuf>,
    pub finished_at: String,
}

impl LastResult {
    pub fn load(dir: &Path) -> Option<LastResult> {
        read_json(&dir.join(RESULT_FILE))
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_json(&dir.join(RESULT_FILE), self)
    }

    /// Shown once: the app takes it and the file goes.
    pub fn take(dir: &Path) -> Option<LastResult> {
        let r = LastResult::load(dir);
        let _ = fs::remove_file(dir.join(RESULT_FILE));
        r
    }
}

pub fn staging_dir(dir: &Path) -> PathBuf {
    dir.join("staging")
}

pub fn logs_dir(dir: &Path) -> PathBuf {
    dir.join("logs")
}

pub fn confirm_file(dir: &Path, tx: &str) -> PathBuf {
    dir.join(format!("confirm-{tx}"))
}

/// Removes staged files other than `keep` (old downloads, partial files).
pub fn clean_staging(dir: &Path, keep: Option<&Path>) {
    let Ok(rd) = fs::read_dir(staging_dir(dir)) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if Some(p.as_path()) != keep {
            let _ = fs::remove_file(&p);
        }
    }
}

/// Appends a line to a log file (best effort).
pub fn log_line(path: &Path, line: &str) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{} {line}", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ"));
    }
}

/// A fresh transaction id: time plus random bits, safe in file names.
pub fn new_tx_id() -> String {
    let mut r = [0u8; 6];
    let _ = getrandom::fill(&mut r);
    format!("{}-{}", chrono::Utc::now().format("%Y%m%dT%H%M%S"), hex(&r))
}

/// Keeps the newest `keep` files of the log directory.
pub fn prune_logs(dir: &Path, keep: usize) {
    let Ok(rd) = fs::read_dir(logs_dir(dir)) else { return };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> =
        rd.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    files.sort();
    let n = files.len().saturating_sub(keep);
    for (_, p) in files.into_iter().take(n) {
        let _ = fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::{TrustState, write_atomic};

    #[test]
    fn trust_state_round_trips_per_channel_and_source() {
        let dir = std::env::temp_dir().join(format!("deskwerk-update-test-{}", super::new_tx_id()));
        let mut t = TrustState::default();
        t.accept("pilot", "https://a/", 5, &[1; 32]);
        t.accept("stable", "https://a/", 2, &[2; 32]);
        t.accept("pilot", "https://a/", 7, &[3; 32]);
        t.save(&dir).expect("save");
        let back = TrustState::load(&dir);
        assert_eq!(back.last("pilot", "https://a/"), Some((7, [3; 32])));
        assert_eq!(back.last("stable", "https://a/"), Some((2, [2; 32])));
        assert_eq!(back.last("pilot", "https://b/"), None);
        write_atomic(&dir.join("x.json"), b"1").expect("write");
        write_atomic(&dir.join("x.json"), b"2").expect("replace");
        assert_eq!(std::fs::read(dir.join("x.json")).expect("read"), b"2");
        let _ = std::fs::remove_dir_all(dir);
    }
}
