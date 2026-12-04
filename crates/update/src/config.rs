//! The product's public update configuration, embedded at build time (`DESKWERK_UPDATE_CONFIG`,
//! build.rs) or read from a file by `deskwerk-update-tool`. Public keys and public settings
//! only: no private key, password or upload access ever goes in here.

use crate::catalog::{Arch, Channel, normalize_guid};
use crate::json::Json;

include!(concat!(env!("OUT_DIR"), "/embedded_config.rs"));

/// The address must not be a placeholder in a release build (`release_problems`).
const PLACEHOLDER_HOSTS: &[&str] = &["example.com", "example.org", "example.net", "localhost", "127.0.0.1"];

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Reverse-domain product id, equal to the catalog's `productId`.
    pub product_id: String,
    /// Shown in dialogs ("Deskwerk Docs").
    pub app_name: String,
    /// The app's file name in the install folder (`deskwerk-docs.exe`).
    pub exe_name: String,
    /// `https://host[:port]/path/`, ending in `/`: the product's root on the update server.
    pub base_url: String,
    /// The channel this build follows (separate artifacts per channel).
    pub channel: Channel,
    /// Windows build number this product needs at least.
    pub min_windows_build: u32,
    /// Registry key (HKCU for a per-user install, HKLM per machine) with the `InstallDir` value
    /// the MSI writes.
    pub install_dir_key: String,
    /// MSI family (`UpgradeCode`, braced, upper case) for each supported architecture.
    pub upgrade_codes: Vec<(Arch, String)>,
    /// Trusted catalog keys of this product and channel: `keyId` → P-256 public point (65 bytes).
    pub keys: Vec<(String, Vec<u8>)>,
    /// Accepted MSI signers. An entry matches when every field it gives matches.
    pub publishers: Vec<Publisher>,
    /// A local test stand's configuration; a release build refuses it.
    pub test: bool,
    /// Accept MSIs without an Authenticode signature (the product ships unsigned MSIs). The
    /// signed catalog and the MSI's SHA-256 in it still decide what runs. A signed MSI must still
    /// carry a valid signature, from one of `publishers` when that list is not empty.
    pub allow_unsigned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publisher {
    /// The signer certificate's subject name (simple display name, as Windows shows it).
    pub subject: Option<String>,
    /// SHA-256 of the signer certificate (DER), lower-case hex.
    pub cert_sha256: Option<String>,
}

impl Config {
    /// The configuration this build was made with; `None` when it was built without one (no
    /// update checks then).
    pub fn embedded() -> Option<Result<Config, String>> {
        EMBEDDED.map(Config::parse)
    }

    pub fn parse(text: &str) -> Result<Config, String> {
        let j = Json::parse(text.as_bytes()).map_err(|e| format!("config: {e}"))?;
        let s = |k: &str| j.get(k).and_then(Json::as_str).map(str::to_owned).ok_or_else(|| format!("config: `{k}` must be a string"));
        let product_id = s("productId")?;
        if product_id.is_empty() || !product_id.contains('.') {
            return Err("config: `productId` must be a reverse-domain id".into());
        }
        let base_url = s("baseUrl")?;
        check_base_url(&base_url)?;
        let channel = Channel::parse(&s("channel")?).ok_or("config: `channel` must be pilot or stable")?;
        let min_windows_build = match j.get("minWindowsBuild") {
            None => 0,
            Some(v) => v.as_int().and_then(|i| u32::try_from(i).ok()).ok_or("config: `minWindowsBuild` must be a whole number")?,
        };
        let mut upgrade_codes = Vec::new();
        for (arch, code) in j.get("upgradeCodes").and_then(Json::as_object).ok_or("config: `upgradeCodes` must be an object")? {
            let arch = Arch::parse(arch).ok_or_else(|| format!("config: unknown architecture `{arch}`"))?;
            let code = code.as_str().and_then(normalize_guid).ok_or("config: upgrade codes must be braced GUIDs")?;
            upgrade_codes.push((arch, code));
        }
        let mut keys = Vec::new();
        for (id, pem) in j.get("keys").and_then(Json::as_object).ok_or("config: `keys` must be an object")? {
            if !crate::catalog::valid_key_id(id) {
                return Err(format!("config: bad key id `{id}`"));
            }
            let pem = pem.as_str().ok_or("config: keys must be PEM strings")?;
            keys.push((id.clone(), spki_p256_point(pem).map_err(|e| format!("config: key `{id}`: {e}"))?));
        }
        let mut publishers = Vec::new();
        for p in j.get("publishers").and_then(Json::as_array).ok_or("config: `publishers` must be an array")? {
            let subject = p.get("subject").and_then(Json::as_str).map(str::to_owned);
            let cert_sha256 = p.get("certSha256").and_then(Json::as_str).map(str::to_ascii_lowercase);
            if subject.is_none() && cert_sha256.is_none() {
                return Err("config: a publisher needs `subject` or `certSha256`".into());
            }
            if cert_sha256.as_ref().is_some_and(|h| h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit())) {
                return Err("config: `certSha256` must be 64 hex digits".into());
            }
            publishers.push(Publisher { subject, cert_sha256 });
        }
        let test = j.get("test").and_then(Json::as_bool).unwrap_or(false);
        let allow_unsigned = j.get("allowUnsigned").and_then(Json::as_bool).unwrap_or(false);
        Ok(Config {
            product_id,
            app_name: s("appName")?,
            exe_name: s("exeName")?,
            base_url,
            channel,
            min_windows_build,
            install_dir_key: s("installDirKey")?,
            upgrade_codes,
            keys,
            publishers,
            test,
            allow_unsigned,
        })
    }

    /// The catalog of this build's channel.
    pub fn catalog_url(&self) -> String {
        format!("{}{}/catalog.json", self.base_url, self.channel.as_str())
    }

    pub fn upgrade_code(&self, arch: Arch) -> Option<&str> {
        self.upgrade_codes.iter().find(|(a, _)| *a == arch).map(|(_, c)| c.as_str())
    }

    pub fn key(&self, key_id: &str) -> Option<&[u8]> {
        self.keys.iter().find(|(id, _)| id == key_id).map(|(_, k)| k.as_slice())
    }

    /// What keeps this configuration out of a release: placeholder address, test flag, no keys
    /// or publishers.
    pub fn release_problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let host = host_of(&self.base_url);
        if PLACEHOLDER_HOSTS.iter().any(|p| host == *p || host.ends_with(&format!(".{p}"))) || host.ends_with(".invalid") || host.ends_with(".test") {
            out.push(format!("baseUrl host `{host}` is a placeholder"));
        }
        if self.test {
            out.push("`test` is true".into());
        }
        if self.keys.is_empty() {
            out.push("no catalog keys".into());
        }
        if self.publishers.is_empty() && !self.allow_unsigned {
            out.push("no MSI publishers".into());
        }
        out
    }
}

fn host_of(base_url: &str) -> &str {
    let rest = base_url.strip_prefix("https://").unwrap_or(base_url);
    let authority = rest.split('/').next().unwrap_or("");
    authority.rsplit_once(':').map_or(authority, |(h, _)| h)
}

fn check_base_url(url: &str) -> Result<(), String> {
    let rest = url.strip_prefix("https://").ok_or("config: `baseUrl` must start with https://")?;
    let (authority, path) = rest.split_once('/').ok_or("config: `baseUrl` must end with /")?;
    let ok_authority = !authority.is_empty() && authority.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b));
    let ok_path = url.ends_with('/') && path.split('/').filter(|s| !s.is_empty()).all(crate::catalog::valid_segment) && !rest.contains("//");
    if ok_authority && ok_path { Ok(()) } else { Err(format!("config: bad `baseUrl` {url}")) }
}

/// The DER prefix of a P-256 SubjectPublicKeyInfo with an uncompressed point.
const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03,
    0x42, 0x00,
];

/// The uncompressed public point of a P-256 key in SPKI PEM (`-----BEGIN PUBLIC KEY-----`).
pub fn spki_p256_point(pem: &str) -> Result<Vec<u8>, String> {
    let der = pem_body(pem, "PUBLIC KEY")?;
    if der.len() != 91 || der[..26] != P256_SPKI_PREFIX || der[26] != 0x04 {
        return Err("not an uncompressed P-256 public key".into());
    }
    Ok(der[26..].to_vec())
}

pub fn pem_body(pem: &str, label: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let start = pem.find(&begin).ok_or_else(|| format!("no {begin}"))? + begin.len();
    let stop = pem[start..].find(&end).ok_or_else(|| format!("no {end}"))? + start;
    let b64: String = pem[start..stop].chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| format!("PEM: {e}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::Config;

    pub(crate) fn test_config() -> Config {
        Config::parse(&test_config_text()).expect("test config")
    }

    fn test_config_text() -> String {
        let pem = include_str!("../tests/data/test-key.pub.pem");
        serde_json::json!({
            "productId": "pro.winapps.deskwerk.test",
            "appName": "Deskwerk Test",
            "exeName": "deskwerk-test.exe",
            "baseUrl": "https://localhost:5443/",
            "channel": "pilot",
            "minWindowsBuild": 17763,
            "installDirKey": "Software\\DeskwerkTest",
            "upgradeCodes": { "x64": "{78337589-0956-416b-b1c6-fa48562a3c8c}", "arm64": "{78337589-0956-416B-B1C6-FA48562A3C8C}" },
            "keys": { "test-1": pem },
            "publishers": [ { "subject": "Deskwerk Test Signing" } ],
            "test": true
        })
        .to_string()
    }

    #[test]
    fn parses_and_flags_a_test_config_for_release() {
        let c = test_config();
        assert_eq!(c.catalog_url(), "https://localhost:5443/pilot/catalog.json");
        assert_eq!(c.upgrade_code(crate::catalog::Arch::X64), Some("{78337589-0956-416B-B1C6-FA48562A3C8C}"));
        let problems = c.release_problems();
        assert!(problems.iter().any(|p| p.contains("placeholder")), "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("test")), "{problems:?}");
    }

    #[test]
    fn a_release_may_allow_unsigned_msis_without_publishers() {
        let base = || {
            let mut v: serde_json::Value = serde_json::from_str(&test_config_text()).unwrap();
            v["allowUnsigned"] = true.into();
            v["publishers"] = serde_json::json!([]);
            v["test"] = false.into();
            v["baseUrl"] = "https://updates.winapps.pro/pro.winapps.deskwerk.test/".into();
            v
        };
        let c = Config::parse(&base().to_string()).expect("unsigned release");
        assert!(c.allow_unsigned);
        assert_eq!(c.release_problems(), Vec::<String>::new());
        let mut v = base();
        v["allowUnsigned"] = false.into();
        let c = Config::parse(&v.to_string()).expect("signed release without publishers");
        assert!(c.release_problems().iter().any(|p| p.contains("publishers")));
        assert!(!test_config().allow_unsigned);
    }

    #[test]
    fn refuses_plain_http_and_paths_outside_the_rules() {
        for bad in ["http://u.example/", "https://u.example", "https://u.example/a/../", "https://u.example/a b/", "https://u.example//"] {
            assert!(super::check_base_url(bad).is_err(), "{bad}");
        }
        assert!(super::check_base_url("https://updates.winapps.pro/releases/pro.winapps.deskwerk.docs/").is_ok());
    }
}
