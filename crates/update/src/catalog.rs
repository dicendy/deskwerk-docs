//! The signed catalog (protocol §3): the envelope, the manifest inside it and every rule a
//! client checks before it believes either. Pure: no network, no clock, no files.

use std::fmt;

use base64::Engine as _;
use chrono::{DateTime, Duration, Utc};

use crate::config::Config;
use crate::json::Json;
use crate::version::Version;

pub const MAX_ENVELOPE_BYTES: usize = 512 * 1024;
pub const MAX_PAYLOAD_BYTES: usize = 256 * 1024;
pub const MAX_PACKAGE_BYTES: u64 = 1_073_741_824;
const MAX_URL_LEN: usize = 2048;
const MAX_NOTE_CHARS: usize = 4000;
const MAX_REASON_CHARS: usize = 500;
/// How far `publishedAt` may be ahead of the client's clock.
const CLOCK_SKEW_MINUTES: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    Pilot,
    Stable,
}

impl Channel {
    pub fn parse(s: &str) -> Option<Channel> {
        match s {
            "pilot" => Some(Channel::Pilot),
            "stable" => Some(Channel::Stable),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Pilot => "pilot",
            Channel::Stable => "stable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Arch {
    X64,
    Arm64,
}

impl Arch {
    pub fn parse(s: &str) -> Option<Arch> {
        match s {
            "x64" => Some(Arch::X64),
            "arm64" => Some(Arch::Arm64),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Arch::X64 => "x64",
            Arch::Arm64 => "arm64",
        }
    }

    /// The architecture of this build: an x64 app on ARM64 Windows takes x64 packages.
    pub fn of_this_build() -> Option<Arch> {
        if cfg!(target_arch = "x86_64") {
            Some(Arch::X64)
        } else if cfg!(target_arch = "aarch64") {
            Some(Arch::Arm64)
        } else {
            None
        }
    }
}

/// Localized plain texts in the catalog's key order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Texts(pub Vec<(String, String)>);

impl Texts {
    /// The text in `lang`, else English, else the first non-empty one.
    pub fn pick(&self, lang: &str) -> Option<&str> {
        let non_empty = |(k, v): &(String, String)| (!v.trim().is_empty()).then_some((k.as_str(), v.as_str()));
        let texts: Vec<(&str, &str)> = self.0.iter().filter_map(non_empty).collect();
        let base = |tag: &str| tag.split(['-', '_']).next().unwrap_or(tag).to_ascii_lowercase();
        texts
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(lang))
            .or_else(|| texts.iter().find(|(k, _)| base(k) == base(lang)))
            .or_else(|| texts.iter().find(|(k, _)| base(k) == "en"))
            .or_else(|| texts.first())
            .map(|(_, v)| *v)
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|(_, v)| v.trim().is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub version: Version,
    pub architecture: Arch,
    pub min_windows_build: Option<u32>,
    /// Relative to the product's base URL.
    pub url: String,
    pub bytes: u64,
    pub sha256: [u8; 32],
    /// Braced, upper case.
    pub upgrade_code: String,
    pub notes: Texts,
    pub mandatory: bool,
    pub mandatory_reason: Texts,
}

impl Package {
    pub fn sha256_hex(&self) -> String {
        hex(&self.sha256)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub product_id: String,
    pub channel: Channel,
    pub release_id: i64,
    pub published_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub packages: Vec<Package>,
}

/// A catalog that passed every check, with what the trust state keeps of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    pub manifest: Manifest,
    pub key_id: String,
    /// SHA-256 of the exact payload bytes.
    pub payload_sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejected {
    TooLarge,
    Envelope(String),
    UnknownKey(String),
    BadSignature,
    Manifest(String),
    WrongProduct(String),
    WrongChannel(String),
    NotYetPublished,
    Expired,
    /// An older release than the last one accepted.
    Rollback {
        seen: i64,
        got: i64,
    },
    /// Different bytes under the release number already accepted.
    Conflict(i64),
    /// The package for this architecture belongs to another MSI family.
    WrongFamily(String),
}

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rejected::TooLarge => write!(f, "catalog is too large"),
            Rejected::Envelope(e) => write!(f, "catalog envelope: {e}"),
            Rejected::UnknownKey(k) => write!(f, "catalog signed with unknown key `{k}`"),
            Rejected::BadSignature => write!(f, "catalog signature does not verify"),
            Rejected::Manifest(e) => write!(f, "catalog manifest: {e}"),
            Rejected::WrongProduct(p) => write!(f, "catalog is for another product ({p})"),
            Rejected::WrongChannel(c) => write!(f, "catalog is for another channel ({c})"),
            Rejected::NotYetPublished => write!(f, "catalog is published in the future (check the clock)"),
            Rejected::Expired => write!(f, "catalog has expired"),
            Rejected::Rollback { seen, got } => write!(f, "catalog release {got} is older than release {seen} already seen"),
            Rejected::Conflict(id) => write!(f, "catalog release {id} changed after it was published"),
            Rejected::WrongFamily(c) => write!(f, "package belongs to another MSI family ({c})"),
        }
    }
}

fn b64() -> base64::engine::GeneralPurpose {
    let cfg = base64::engine::GeneralPurposeConfig::new().with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent);
    base64::engine::GeneralPurpose::new(&base64::alphabet::STANDARD, cfg)
}

pub fn valid_key_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub fn valid_segment(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// A package path under the base URL: `/`-separated safe segments, nothing else.
pub fn valid_package_url(url: &str) -> bool {
    url.len() <= MAX_URL_LEN && url.split('/').all(valid_segment)
}

/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}` in upper case; braces optional on input.
pub fn normalize_guid(s: &str) -> Option<String> {
    let inner = s.strip_prefix('{').and_then(|r| r.strip_suffix('}')).unwrap_or(s);
    let groups: Vec<&str> = inner.split('-').collect();
    let lens = [8, 4, 4, 4, 12];
    if groups.len() != 5 || groups.iter().zip(lens).any(|(g, n)| g.len() != n || !g.bytes().all(|b| b.is_ascii_hexdigit())) {
        return None;
    }
    Some(format!("{{{}}}", inner.to_ascii_uppercase()))
}

/// Strictly braced, as the catalog must write it.
fn braced_guid(s: &str) -> Option<String> {
    (s.starts_with('{') && s.ends_with('}')).then(|| normalize_guid(s)).flatten()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn parse_hex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 || !s.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(bytes);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Checks a catalog body: size, envelope, key, signature, then the manifest and its binding to
/// this product, channel and time. The release sequence is [`check_sequence`]'s job.
pub fn verify(cfg: &Config, body: &[u8], now: DateTime<Utc>) -> Result<Verified, Rejected> {
    if body.len() > MAX_ENVELOPE_BYTES {
        return Err(Rejected::TooLarge);
    }
    let env = Json::parse(body).map_err(Rejected::Envelope)?;
    if env.get("schemaVersion").and_then(Json::as_int) != Some(1) {
        return Err(Rejected::Envelope("schemaVersion must be the integer 1".into()));
    }
    let field = |k: &str| env.get(k).and_then(Json::as_str).ok_or_else(|| Rejected::Envelope(format!("`{k}` must be a string")));
    let key_id = field("keyId")?;
    if !valid_key_id(key_id) {
        return Err(Rejected::Envelope("bad keyId".into()));
    }
    let payload_b64 = field("payloadBase64")?;
    let signature_b64 = field("signatureBase64")?;
    if payload_b64.len() > MAX_PAYLOAD_BYTES.div_ceil(3) * 4 {
        return Err(Rejected::TooLarge);
    }
    let payload = b64().decode(payload_b64).map_err(|e| Rejected::Envelope(format!("payloadBase64: {e}")))?;
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err(Rejected::TooLarge);
    }
    let signature = b64().decode(signature_b64).map_err(|e| Rejected::Envelope(format!("signatureBase64: {e}")))?;
    if signature.len() != 64 {
        return Err(Rejected::Envelope("signature must be 64 bytes (r || s)".into()));
    }
    let key = cfg.key(key_id).ok_or_else(|| Rejected::UnknownKey(key_id.to_owned()))?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, key)
        .verify(&payload, &signature)
        .map_err(|_| Rejected::BadSignature)?;
    let manifest = parse_manifest(&payload).map_err(Rejected::Manifest)?;
    if manifest.product_id != cfg.product_id {
        return Err(Rejected::WrongProduct(manifest.product_id));
    }
    if manifest.channel != cfg.channel {
        return Err(Rejected::WrongChannel(manifest.channel.as_str().to_owned()));
    }
    if manifest.published_at > now + Duration::minutes(CLOCK_SKEW_MINUTES) {
        return Err(Rejected::NotYetPublished);
    }
    if manifest.expires_at <= now {
        return Err(Rejected::Expired);
    }
    Ok(Verified { manifest, key_id: key_id.to_owned(), payload_sha256: sha256(&payload) })
}

/// The release sequence against the last accepted one: the same number with the same bytes
/// again is fine, an older number or other bytes under the same number are not.
pub fn check_sequence(last: Option<(i64, [u8; 32])>, release_id: i64, payload_sha256: [u8; 32]) -> Result<(), Rejected> {
    match last {
        Some((seen, _)) if release_id < seen => Err(Rejected::Rollback { seen, got: release_id }),
        Some((seen, sha)) if release_id == seen && sha != payload_sha256 => Err(Rejected::Conflict(seen)),
        _ => Ok(()),
    }
}

fn timestamp(j: &Json, key: &str) -> Result<DateTime<Utc>, String> {
    let s = j.get(key).and_then(Json::as_str).ok_or_else(|| format!("`{key}` must be a string"))?;
    if !s.ends_with('Z') {
        return Err(format!("`{key}` must be UTC with Z"));
    }
    DateTime::parse_from_rfc3339(s).map(|t| t.with_timezone(&Utc)).map_err(|e| format!("`{key}`: {e}"))
}

fn texts(j: Option<&Json>, key: &str, max_chars: usize) -> Result<Texts, String> {
    let Some(j) = j else { return Ok(Texts::default()) };
    let members = j.as_object().ok_or_else(|| format!("`{key}` must be an object"))?;
    let mut out = Vec::new();
    for (lang, text) in members {
        if lang.is_empty() || lang.len() > 35 || !lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err(format!("`{key}`: bad language `{lang}`"));
        }
        let text = text.as_str().ok_or_else(|| format!("`{key}.{lang}` must be a string"))?;
        if text.chars().count() > max_chars {
            return Err(format!("`{key}.{lang}` is longer than {max_chars} characters"));
        }
        out.push((lang.clone(), text.to_owned()));
    }
    Ok(Texts(out))
}

fn parse_package(p: &Json) -> Result<Package, String> {
    let s = |k: &str| p.get(k).and_then(Json::as_str).ok_or_else(|| format!("package `{k}` must be a string"));
    if s("componentId")? != "app" {
        return Err("package componentId must be app".into());
    }
    if s("platform")? != "windows" {
        return Err("package platform must be windows".into());
    }
    if s("format")? != "msi" {
        return Err("package format must be msi".into());
    }
    let architecture = Arch::parse(s("architecture")?).ok_or("package architecture must be x64 or arm64")?;
    let version = Version::parse(s("version")?).ok_or("package version must be major.minor.build")?;
    let min_windows_build = match p.get("minWindowsBuild") {
        None => None,
        Some(v) => Some(v.as_int().and_then(|i| u32::try_from(i).ok()).filter(|b| (1..=2_147_483_647).contains(b)).ok_or("bad minWindowsBuild")?),
    };
    let url = s("url")?.to_owned();
    if !valid_package_url(&url) {
        return Err(format!("bad package url `{url}`"));
    }
    let bytes = p
        .get("bytes")
        .and_then(Json::as_int)
        .and_then(|b| u64::try_from(b).ok())
        .filter(|b| (1..=MAX_PACKAGE_BYTES).contains(b))
        .ok_or("bad package bytes")?;
    let sha256 = parse_hex32(s("sha256")?).ok_or("package sha256 must be 64 hex digits")?;
    let msi = p.get("msi").ok_or("package msi is missing")?;
    let upgrade_code = msi.get("upgradeCode").and_then(Json::as_str).and_then(braced_guid).ok_or("msi.upgradeCode must be a braced GUID")?;
    let product_version = msi.get("productVersion").and_then(Json::as_str).and_then(Version::parse).ok_or("bad msi.productVersion")?;
    if product_version != version {
        return Err("msi.productVersion differs from version".into());
    }
    let notes = texts(p.get("notes"), "notes", MAX_NOTE_CHARS)?;
    let mandatory = match p.get("mandatory") {
        None => false,
        Some(v) => v.as_bool().ok_or("mandatory must be true or false")?,
    };
    let mandatory_reason = texts(p.get("mandatoryReason"), "mandatoryReason", MAX_REASON_CHARS)?;
    if mandatory && mandatory_reason.is_empty() {
        return Err("a mandatory package needs mandatoryReason".into());
    }
    Ok(Package { version, architecture, min_windows_build, url, bytes, sha256, upgrade_code, notes, mandatory, mandatory_reason })
}

pub fn parse_manifest(payload: &[u8]) -> Result<Manifest, String> {
    if payload.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err("payload starts with a byte order mark".into());
    }
    std::str::from_utf8(payload).map_err(|_| "payload is not UTF-8")?;
    let m = Json::parse(payload)?;
    if m.get("schemaVersion").and_then(Json::as_int) != Some(1) {
        return Err("schemaVersion must be the integer 1".into());
    }
    let product_id = m.get("productId").and_then(Json::as_str).ok_or("`productId` must be a string")?.to_owned();
    let channel = m.get("channel").and_then(Json::as_str).and_then(Channel::parse).ok_or("`channel` must be pilot or stable")?;
    let release_id = m
        .get("releaseId")
        .and_then(Json::as_int)
        .and_then(|i| i64::try_from(i).ok())
        .filter(|i| *i >= 1)
        .ok_or("`releaseId` must be a positive integer")?;
    let published_at = timestamp(&m, "publishedAt")?;
    let expires_at = timestamp(&m, "expiresAt")?;
    if expires_at <= published_at {
        return Err("expiresAt must be after publishedAt".into());
    }
    let list = m.get("packages").and_then(Json::as_array).ok_or("`packages` must be an array")?;
    if list.len() > 2 {
        return Err("at most two packages".into());
    }
    let mut packages: Vec<Package> = Vec::new();
    for p in list {
        let p = parse_package(p)?;
        if packages.iter().any(|q| q.architecture == p.architecture) {
            return Err(format!("two packages for {}", p.architecture.as_str()));
        }
        packages.push(p);
    }
    Ok(Manifest { product_id, channel, release_id, published_at, expires_at, packages })
}

/// What a verified catalog offers this installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// No package for this architecture, or not newer than the installed version.
    Nothing,
    Offer(Package),
    /// Newer, but this Windows is below the package's minimum build.
    Incompatible {
        version: Version,
        min_build: u32,
    },
}

pub struct Installed<'a> {
    pub arch: Arch,
    pub version: Version,
    pub windows_build: u32,
    pub upgrade_code: &'a str,
    /// The product's own minimum build.
    pub local_min_build: u32,
}

pub fn select(manifest: &Manifest, installed: &Installed<'_>) -> Result<Selection, Rejected> {
    let Some(p) = manifest.packages.iter().find(|p| p.architecture == installed.arch) else {
        return Ok(Selection::Nothing);
    };
    if normalize_guid(installed.upgrade_code).as_deref() != Some(p.upgrade_code.as_str()) {
        return Err(Rejected::WrongFamily(p.upgrade_code.clone()));
    }
    if p.version <= installed.version {
        return Ok(Selection::Nothing);
    }
    let min_build = installed.local_min_build.max(p.min_windows_build.unwrap_or(0));
    if installed.windows_build < min_build {
        return Ok(Selection::Incompatible { version: p.version, min_build });
    }
    Ok(Selection::Offer(p.clone()))
}

#[cfg(test)]
mod tests {
    use super::{Arch, Installed, Rejected, Selection, check_sequence, select, verify};
    use crate::config::tests::test_config;
    use crate::version::Version;
    use chrono::{DateTime, Utc};

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-04T00:00:00Z").expect("time").with_timezone(&Utc)
    }

    fn vector(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/data/{name}.json", env!("CARGO_MANIFEST_DIR"))).expect("vector")
    }

    fn check(name: &str) -> Result<super::Verified, Rejected> {
        verify(&test_config(), &vector(name), now())
    }

    fn installed(version: &str, build: u32) -> Installed<'static> {
        Installed {
            arch: Arch::X64,
            version: Version::parse(version).expect("version"),
            windows_build: build,
            upgrade_code: "{78337589-0956-416B-B1C6-FA48562A3C8C}",
            local_min_build: 17763,
        }
    }

    #[test]
    fn a_good_catalog_offers_the_newer_msi() {
        let v = check("ok").expect("ok verifies");
        assert_eq!(v.manifest.release_id, 5);
        assert_eq!(v.manifest.packages.len(), 2);
        assert_eq!(
            v.payload_sha256,
            super::sha256(&std::fs::read(format!("{}/tests/data/ok.payload.json", env!("CARGO_MANIFEST_DIR"))).expect("payload"))
        );
        match select(&v.manifest, &installed("1.9.9", 26100)).expect("select") {
            Selection::Offer(p) => {
                assert_eq!(p.version, Version(1, 10, 0));
                assert_eq!(p.notes.pick("ru"), Some("Исправления"));
                assert_eq!(p.notes.pick("de"), Some("Fixes"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(select(&v.manifest, &installed("1.10.0", 26100)).expect("select"), Selection::Nothing);
        assert!(matches!(select(&v.manifest, &installed("1.9.9", 17000)).expect("select"), Selection::Incompatible { min_build: 17763, .. }));
    }

    #[test]
    fn the_sequence_accepts_repeats_and_refuses_rollback_and_changes() {
        let ok = check("ok").expect("ok");
        let seen = Some((5, ok.payload_sha256));
        assert_eq!(check_sequence(seen, 5, ok.payload_sha256), Ok(()));
        let other = check("same-id-other-payload").expect("signed");
        assert_eq!(check_sequence(seen, 5, other.payload_sha256), Err(Rejected::Conflict(5)));
        let older = check("older").expect("signed");
        assert_eq!(check_sequence(seen, 4, older.payload_sha256), Err(Rejected::Rollback { seen: 5, got: 4 }));
        let newer = check("newer-same-packages").expect("signed");
        assert_eq!(check_sequence(seen, 7, newer.payload_sha256), Ok(()));
        assert_eq!(select(&newer.manifest, &installed("1.10.0", 26100)).expect("select"), Selection::Nothing);
    }

    #[test]
    fn every_broken_rule_rejects_the_catalog() {
        let cases: &[(&str, fn(&Rejected) -> bool)] = &[
            ("wrong-product", |r| matches!(r, Rejected::WrongProduct(_))),
            ("wrong-channel", |r| matches!(r, Rejected::WrongChannel(_))),
            ("unknown-key", |r| matches!(r, Rejected::UnknownKey(_))),
            ("bad-signature", |r| matches!(r, Rejected::BadSignature)),
            ("tampered-payload", |r| matches!(r, Rejected::BadSignature)),
            ("dup-key-payload", |r| matches!(r, Rejected::Manifest(_))),
            ("dup-key-envelope", |r| matches!(r, Rejected::Envelope(_))),
            ("expired", |r| matches!(r, Rejected::Expired)),
            ("future", |r| matches!(r, Rejected::NotYetPublished)),
            ("not-utc", |r| matches!(r, Rejected::Manifest(_))),
            ("dup-arch", |r| matches!(r, Rejected::Manifest(_))),
            ("bad-url", |r| matches!(r, Rejected::Manifest(_))),
            ("bad-version", |r| matches!(r, Rejected::Manifest(_))),
            ("version-mismatch", |r| matches!(r, Rejected::Manifest(_))),
            ("float-release", |r| matches!(r, Rejected::Manifest(_))),
            ("bom-payload", |r| matches!(r, Rejected::Manifest(_))),
            ("mandatory-no-reason", |r| matches!(r, Rejected::Manifest(_))),
            ("schema-2", |r| matches!(r, Rejected::Manifest(_))),
        ];
        for (name, expected) in cases {
            match check(name) {
                Err(e) => assert!(expected(&e), "{name}: {e:?}"),
                Ok(_) => panic!("{name} was accepted"),
            }
        }
    }

    #[test]
    fn family_minimum_build_and_mandatory_come_through() {
        let other = check("other-family").expect("signed");
        assert!(matches!(select(&other.manifest, &installed("1.0.0", 26100)), Err(Rejected::WrongFamily(_))));
        let inc = check("incompatible").expect("signed");
        assert!(matches!(select(&inc.manifest, &installed("1.0.0", 26100)).expect("select"), Selection::Incompatible { min_build: 99999, .. }));
        let m = check("mandatory").expect("signed");
        let p = &m.manifest.packages[0];
        assert!(p.mandatory);
        assert_eq!(p.mandatory_reason.pick("fr"), Some("Compatibility fix"));
        let empty = check("empty").expect("signed");
        assert_eq!(select(&empty.manifest, &installed("1.0.0", 26100)).expect("select"), Selection::Nothing);
    }

    #[test]
    fn oversized_bodies_are_refused_before_parsing() {
        let body = vec![b' '; super::MAX_ENVELOPE_BYTES + 1];
        assert_eq!(verify(&test_config(), &body, now()), Err(Rejected::TooLarge));
    }

    #[test]
    fn package_urls_stay_under_the_base() {
        for bad in ["", "/a.msi", "a//b.msi", "a/../b.msi", "./a.msi", "a\\b.msi", "a%2fb.msi", "a.msi?x=1", "a.msi#f", "https://x/a.msi"] {
            assert!(!super::valid_package_url(bad), "{bad}");
        }
        assert!(super::valid_package_url("packages/app/1.8.3/product-win-x64.msi"));
    }
}
