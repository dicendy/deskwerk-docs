//! The release side of Deskwerk updates: catalog keys, manifests, signing and checking.
//!
//! ```text
//! deskwerk-update-tool keygen --private KEY.p8.pem --public KEY.pub.pem
//! deskwerk-update-tool manifest --config CONFIG.json --release-id N --version X.Y.Z
//!     --package ARCH=MSI=URL [--package ...] [--days 30] [--published-at RFC3339]
//!     [--note LANG=TEXT ...] [--mandatory LANG=TEXT ...] [--min-windows-build N] --out MANIFEST.json
//! deskwerk-update-tool sign --key KEY.p8.pem --key-id ID --payload MANIFEST.json --out catalog.json
//! deskwerk-update-tool verify --config CONFIG.json --catalog catalog.json [--now RFC3339]
//! deskwerk-update-tool check-config CONFIG.json [--release]
//! deskwerk-update-tool package-info MSI          (Windows: signer and MSI tables)
//! ```
//! The private key never goes into a repository or onto the update server.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use base64::Engine as _;
use deskwerk_update::catalog::{self, Arch};
use deskwerk_update::config::{Config, pem_body};
use deskwerk_update::version::Version;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("keygen") => keygen(&Args::new(&args[1..])),
        Some("manifest") => manifest(&Args::new(&args[1..])),
        Some("sign") => sign(&Args::new(&args[1..])),
        Some("verify") => verify(&Args::new(&args[1..])),
        Some("check-config") => check_config(args.get(1).map(String::as_str), args.iter().any(|a| a == "--release")),
        Some("package-info") => package_info(args.get(1).map(PathBuf::from)),
        _ => Err("usage: deskwerk-update-tool keygen|manifest|sign|verify|check-config|package-info (see the source header)".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

struct Args(Vec<(String, String)>);

impl Args {
    fn new(raw: &[String]) -> Args {
        let mut out = Vec::new();
        let mut it = raw.iter();
        while let Some(k) = it.next() {
            if let Some(name) = k.strip_prefix("--") {
                out.push((name.to_owned(), it.next().cloned().unwrap_or_default()));
            }
        }
        Args(out)
    }

    fn one(&self, k: &str) -> Result<&str, String> {
        self.opt(k).ok_or_else(|| format!("--{k} is required"))
    }

    fn opt(&self, k: &str) -> Option<&str> {
        self.0.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    fn all(&self, k: &str) -> Vec<&str> {
        self.0.iter().filter(|(n, _)| n == k).map(|(_, v)| v.as_str()).collect()
    }
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{path}: {e}"))
}

fn write_new(path: &str, bytes: &[u8]) -> Result<(), String> {
    std::fs::write(path, bytes).map_err(|e| format!("{path}: {e}"))
}

fn pem(label: &str, der: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(der);
    let lines: Vec<&str> = b64.as_bytes().chunks(64).map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    format!("-----BEGIN {label}-----\n{}\n-----END {label}-----\n", lines.join("\n"))
}

const SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03,
    0x42, 0x00,
];

fn keygen(a: &Args) -> Result<(), String> {
    use ring::signature::KeyPair as _;
    let private = a.one("private")?;
    let public = a.one("public")?;
    if Path::new(private).exists() {
        return Err(format!("{private} exists; not overwriting a key"));
    }
    let rng = ring::rand::SystemRandom::new();
    let alg = &ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING;
    let pkcs8 = ring::signature::EcdsaKeyPair::generate_pkcs8(alg, &rng).map_err(|_| "key generation failed")?;
    let pair = ring::signature::EcdsaKeyPair::from_pkcs8(alg, pkcs8.as_ref(), &rng).map_err(|_| "key check failed")?;
    let mut spki = SPKI_PREFIX.to_vec();
    spki.extend_from_slice(pair.public_key().as_ref());
    write_new(private, pem("PRIVATE KEY", pkcs8.as_ref()).as_bytes())?;
    write_new(public, pem("PUBLIC KEY", &spki).as_bytes())?;
    println!("private key: {private} (keep it offline or in the CI secret store)");
    println!("public key:  {public} (goes into the update configuration)");
    Ok(())
}

fn texts(list: Vec<&str>) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let mut m = serde_json::Map::new();
    for item in list {
        let (lang, text) = item.split_once('=').ok_or_else(|| format!("`{item}` is not LANG=TEXT"))?;
        m.insert(lang.to_owned(), serde_json::Value::String(text.to_owned()));
    }
    Ok(m)
}

fn manifest(a: &Args) -> Result<(), String> {
    let cfg = Config::parse(&String::from_utf8(read(a.one("config")?)?).map_err(|e| e.to_string())?)?;
    let release_id: i64 = a.one("release-id")?.parse().map_err(|_| "--release-id must be a whole number")?;
    let version = Version::parse(a.one("version")?).ok_or("--version must be X.Y.Z")?;
    let published = match a.opt("published-at") {
        Some(t) => chrono::DateTime::parse_from_rfc3339(t).map_err(|e| e.to_string())?.with_timezone(&chrono::Utc),
        None => chrono::Utc::now(),
    };
    let days: i64 = a.opt("days").unwrap_or("30").parse().map_err(|_| "--days must be a whole number")?;
    let expires = published + chrono::Duration::days(days);
    let notes = texts(a.all("note"))?;
    let reasons = texts(a.all("mandatory"))?;
    let mut packages = Vec::new();
    for spec in a.all("package") {
        let mut parts = spec.splitn(3, '=');
        let (Some(arch), Some(path), Some(url)) = (parts.next(), parts.next(), parts.next()) else {
            return Err(format!("--package `{spec}` is not ARCH=MSI=URL"));
        };
        let arch = Arch::parse(arch).ok_or_else(|| format!("unknown architecture `{arch}`"))?;
        if !catalog::valid_package_url(url) {
            return Err(format!("bad package url `{url}`"));
        }
        let bytes = read(path)?;
        let upgrade_code = cfg.upgrade_code(arch).ok_or_else(|| format!("the config has no upgrade code for {}", arch.as_str()))?;
        let mut p = serde_json::json!({
            "componentId": "app",
            "version": version.to_string(),
            "platform": "windows",
            "architecture": arch.as_str(),
            "format": "msi",
            "url": url,
            "bytes": bytes.len(),
            "sha256": catalog::hex(&catalog::sha256(&bytes)),
            "msi": { "upgradeCode": upgrade_code, "productVersion": version.to_string() },
        });
        let obj = p.as_object_mut().ok_or("internal")?;
        if let Some(b) = a.opt("min-windows-build") {
            obj.insert("minWindowsBuild".into(), serde_json::Value::from(b.parse::<u32>().map_err(|_| "--min-windows-build must be a number")?));
        }
        if !notes.is_empty() {
            obj.insert("notes".into(), serde_json::Value::Object(notes.clone()));
        }
        if !reasons.is_empty() {
            obj.insert("mandatory".into(), serde_json::Value::Bool(true));
            obj.insert("mandatoryReason".into(), serde_json::Value::Object(reasons.clone()));
        }
        packages.push(p);
    }
    let fmt = |t: chrono::DateTime<chrono::Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let m = serde_json::json!({
        "schemaVersion": 1,
        "productId": cfg.product_id,
        "channel": cfg.channel.as_str(),
        "releaseId": release_id,
        "publishedAt": fmt(published),
        "expiresAt": fmt(expires),
        "packages": packages,
    });
    let bytes = serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?;
    catalog::parse_manifest(&bytes)?;
    write_new(a.one("out")?, &bytes)?;
    println!("manifest: release {release_id}, version {version}, expires {}", fmt(expires));
    Ok(())
}

fn sign(a: &Args) -> Result<(), String> {
    let key_pem = String::from_utf8(read(a.one("key")?)?).map_err(|e| e.to_string())?;
    let key_id = a.one("key-id")?;
    if !catalog::valid_key_id(key_id) {
        return Err("bad --key-id".into());
    }
    let payload = read(a.one("payload")?)?;
    catalog::parse_manifest(&payload)?;
    if payload.len() > catalog::MAX_PAYLOAD_BYTES {
        return Err("payload is larger than 256 KiB".into());
    }
    let der = pem_body(&key_pem, "PRIVATE KEY")?;
    let rng = ring::rand::SystemRandom::new();
    let pair = ring::signature::EcdsaKeyPair::from_pkcs8(&ring::signature::ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng)
        .map_err(|e| format!("private key: {e}"))?;
    let sig = pair.sign(&rng, &payload).map_err(|_| "signing failed")?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let env = serde_json::json!({
        "schemaVersion": 1,
        "keyId": key_id,
        "payloadBase64": b64.encode(&payload),
        "signatureBase64": b64.encode(sig.as_ref()),
    });
    let mut bytes = serde_json::to_vec_pretty(&env).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_new(a.one("out")?, &bytes)?;
    println!("signed with `{key_id}`: payload sha256 {}", catalog::hex(&catalog::sha256(&payload)));
    Ok(())
}

fn verify(a: &Args) -> Result<(), String> {
    let cfg = Config::parse(&String::from_utf8(read(a.one("config")?)?).map_err(|e| e.to_string())?)?;
    let body = read(a.one("catalog")?)?;
    let now = match a.opt("now") {
        Some(t) => chrono::DateTime::parse_from_rfc3339(t).map_err(|e| e.to_string())?.with_timezone(&chrono::Utc),
        None => chrono::Utc::now(),
    };
    let v = catalog::verify(&cfg, &body, now).map_err(|e| e.to_string())?;
    let m = &v.manifest;
    println!(
        "OK: {} {} release {} (key {}), published {}, expires {}",
        m.product_id,
        m.channel.as_str(),
        m.release_id,
        v.key_id,
        m.published_at,
        m.expires_at
    );
    println!("payload sha256 {}", catalog::hex(&v.payload_sha256));
    for p in &m.packages {
        println!(
            "  {} {} {} bytes sha256 {} {}{}",
            p.architecture.as_str(),
            p.version,
            p.bytes,
            p.sha256_hex(),
            p.url,
            if p.mandatory { " (mandatory)" } else { "" }
        );
    }
    let problems = cfg.release_problems();
    if !problems.is_empty() {
        println!("note: this configuration is not for a release: {}", problems.join("; "));
    }
    Ok(())
}

/// A build's update configuration; with `--release`, also what keeps it out of a release.
fn check_config(path: Option<&str>, release: bool) -> Result<(), String> {
    let path = path.filter(|p| !p.starts_with("--")).ok_or("check-config needs a configuration file")?;
    let cfg = Config::parse(&String::from_utf8(read(path)?).map_err(|e| e.to_string())?)?;
    println!("{} ({}), {} channel, catalog {}", cfg.app_name, cfg.product_id, cfg.channel.as_str(), cfg.catalog_url());
    let problems = cfg.release_problems();
    if release && !problems.is_empty() {
        return Err(format!("not a release configuration: {}", problems.join("; ")));
    }
    for p in problems {
        println!("note: {p}");
    }
    Ok(())
}

#[cfg(windows)]
fn package_info(path: Option<PathBuf>) -> Result<(), String> {
    let path = path.ok_or("package-info needs an MSI path")?;
    let info = deskwerk_update::win::msi_info(&path)?;
    println!("UpgradeCode    {}", info.upgrade_code);
    println!("ProductVersion {}", info.product_version);
    println!("Template       {}", info.template);
    match deskwerk_update::win::verify_authenticode(&path) {
        Ok(s) => println!("Signer         {} (certificate sha256 {})", s.subject, s.cert_sha256),
        Err(e) => println!("Signature      {e}"),
    }
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    println!("Bytes          {}", bytes.len());
    println!("SHA-256        {}", catalog::hex(&catalog::sha256(&bytes)));
    Ok(())
}

#[cfg(not(windows))]
fn package_info(_path: Option<PathBuf>) -> Result<(), String> {
    Err("package-info reads MSI tables and signatures through Windows".into())
}
