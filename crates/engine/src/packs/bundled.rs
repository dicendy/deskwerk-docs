//! The Language packs that ship with the desktop app, so German and French text is checked
//! offline from the first start, without a download: craft-i18n's published `<locale>.tar.zst`
//! archives (release [`RELEASE`]), unmodified, in a `language-packs/` folder of the package
//! (`packaging/language-packs.tsv`, fetched and checked by the packaging scripts).
//!
//! At start-up [`seed`] unpacks each one the store doesn't have yet into the store's
//! `language-packs/<locale>/`, where craft-proof reads it like a downloaded pack; the archive is
//! checked against the size and sha256 pinned here first. A pack seeded once is remembered in the
//! packs folder (`.bundled`), so one removed in Options › Language stays removed, and a pack
//! already installed (a download) is never replaced.
//!
//! The archives are data read at runtime, never compiled in: the German dictionary is GPL
//! (igerman98), the French one MPL-2.0 (Grammalecte); each archive carries its licence texts in
//! `LICENCES/` and NOTICE says where they come from. The web build has none of this.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// The craft-i18n release the bundled archives come from (the pinned pack index's).
pub const RELEASE: &str = "language-packs-2";
/// Where the packaging scripts download them from: `<BASE_URL><locale>.tar.zst`.
pub const BASE_URL: &str = "https://github.com/storytold/craft-i18n/releases/download/language-packs-2/";
/// A folder of bundled archives to use instead of the package's own (tests, a portable copy).
pub const ENV: &str = "DESKWERK_DOCS_LANGUAGE_PACKS";
/// The package's folder of archives: next to the executable on Windows, in `Contents/Resources`
/// on macOS, in `share/deskwerk-docs` on Linux and FreeBSD.
pub const DIR_NAME: &str = "language-packs";
/// The locales seeded into a packs folder before (one per line), so a removed pack stays removed.
const SEEDED: &str = ".bundled";

/// One archive the desktop app ships, as craft-i18n's pinned index lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BundledPack {
    /// The pack's locale (lowercase BCP 47).
    pub locale: &'static str,
    /// The archive's sha256, lowercase hex.
    pub sha256: &'static str,
    /// The archive's size in bytes.
    pub size: u64,
}

/// The bundled packs: German (Germany, also read for Austria), Swiss German, and French. The same
/// rows as `packaging/language-packs.tsv` (a test keeps them equal).
pub const BUNDLED: &[BundledPack] = &[
    BundledPack { locale: "de", sha256: "861430d65af4cd3dddc8144bd9eccf1d1e5da24abc0b5d5f0f60ffac8c4c05a1", size: 1_126_821 },
    BundledPack { locale: "de-ch", sha256: "c1242c6da8f44d2539ab5d18a23b1ce80ae527e00d7c22922bc533c98d9903f3", size: 1_124_045 },
    BundledPack { locale: "fr", sha256: "62b340e78f46264c14848f03c8d7475da4e777b5ee9ac047e9fd9b1f58030cd9", size: 311_121 },
];

/// Largest file unpacked from a pack, and all of them together (the font store's limits).
const MAX_FILE_BYTES: u64 = 64 << 20;
const MAX_UNPACKED_BYTES: u64 = 256 << 20;
/// Most files and folders in an archive.
const MAX_ENTRIES: usize = 256;
/// Most zstd frames read from an archive.
const MAX_FRAMES: usize = 4096;
/// The files a pack holds at its root, and the folder of its licence texts.
const ROOT_FILES: [&str; 4] = ["pack.toml", "spelling.aff", "spelling.dic", "hyphenation.pat"];
const LICENCES_DIR: &str = "LICENCES";

/// What [`seed`] did with one bundled pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seeded {
    /// Unpacked into the packs folder now.
    Installed,
    /// The packs folder has it already (seeded or downloaded before): left alone.
    Present,
    /// Seeded before and removed since: left out.
    Removed,
    /// The package has no archive for it.
    Missing,
    /// The archive failed its checks or couldn't be unpacked: nothing was written.
    Failed(String),
}

/// The package's folder of bundled archives: [`ENV`] when set, else the first of the package
/// layouts' folders ([`DIR_NAME`]) that is there.
pub fn bundle_dir() -> Option<PathBuf> {
    if let Some(v) = std::env::var_os(ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(v));
    }
    let exe = std::env::current_exe().ok()?;
    let bin = exe.parent()?;
    [bin.join(DIR_NAME), bin.join("..").join("Resources").join(DIR_NAME), bin.join("..").join("share").join("deskwerk-docs").join(DIR_NAME)]
        .into_iter()
        .find(|d| d.is_dir())
}

/// Unpacks every bundled pack from `bundle` that `packs` (the store's `language-packs/` folder)
/// doesn't have and never had seeded into it ([`Seeded`]). Never panics; a failure leaves that
/// pack out and the others are still seeded.
pub fn seed(bundle: &Path, packs: &Path) -> Vec<(&'static str, Seeded)> {
    seed_with(bundle, packs, BUNDLED)
}

/// [`seed`] with the packs of `list`.
fn seed_with(bundle: &Path, packs: &Path, list: &[BundledPack]) -> Vec<(&'static str, Seeded)> {
    let mut seeded = read_seeded(packs);
    let before = seeded.len();
    let out: Vec<(&'static str, Seeded)> = list
        .iter()
        .map(|p| {
            let r = seed_one(bundle, packs, p, &seeded);
            if matches!(r, Seeded::Installed | Seeded::Present) && !seeded.iter().any(|s| s == p.locale) {
                seeded.push(p.locale.to_string());
            }
            (p.locale, r)
        })
        .collect();
    if seeded.len() != before {
        let mut text = seeded.join("\n");
        text.push('\n');
        if let Err(e) = std::fs::write(packs.join(SEEDED), text) {
            log::warn!("bundled Language packs: can't note the seeded packs in {}: {e}", packs.display());
        }
    }
    out
}

/// The locales noted as seeded in `packs`.
fn read_seeded(packs: &Path) -> Vec<String> {
    let mut buf = String::new();
    let read = std::fs::File::open(packs.join(SEEDED)).and_then(|f| f.take(64 << 10).read_to_string(&mut buf));
    if read.is_err() {
        return Vec::new();
    }
    buf.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

fn seed_one(bundle: &Path, packs: &Path, pack: &BundledPack, seeded: &[String]) -> Seeded {
    let dest = packs.join(pack.locale);
    if std::fs::symlink_metadata(&dest).is_ok() {
        return Seeded::Present;
    }
    if seeded.iter().any(|s| s == pack.locale) {
        return Seeded::Removed;
    }
    let archive = bundle.join(format!("{}.tar.zst", pack.locale));
    if !archive.is_file() {
        return Seeded::Missing;
    }
    match install(&archive, packs, pack) {
        Ok(()) => Seeded::Installed,
        Err(e) => Seeded::Failed(e),
    }
}

/// Checks `archive` against `pack`, unpacks it into a staging folder in `packs` and moves that
/// into `packs/<locale>` with one rename.
fn install(archive: &Path, packs: &Path, pack: &BundledPack) -> Result<(), String> {
    let bytes = read_checked(archive, pack)?;
    std::fs::create_dir_all(packs).map_err(|e| format!("creating {}: {e}", packs.display()))?;
    // A dot folder: craft-proof and the font store skip it while it is being filled.
    let stage = packs.join(format!(".bundled-{}-{}", pack.locale, std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    let done = unpack(&bytes, &stage).and_then(|()| std::fs::rename(&stage, packs.join(pack.locale)).map_err(|e| format!("installing: {e}")));
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&stage);
    }
    done
}

/// The archive's bytes, when its size and sha256 are `pack`'s.
fn read_checked(archive: &Path, pack: &BundledPack) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(archive)
        .and_then(|f| f.take(pack.size.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(|e| format!("reading {}: {e}", archive.display()))?;
    if bytes.len() as u64 != pack.size {
        return Err(format!("{}: {} bytes, expected {}", archive.display(), bytes.len(), pack.size));
    }
    if sha256_hex(&bytes) != pack.sha256 {
        return Err(format!("{}: sha256 mismatch", archive.display()));
    }
    Ok(bytes)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    use std::fmt::Write;
    sha2::Sha256::digest(bytes).iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// The zstd frames of an archive one after another, as one stream.
struct Frames<'a> {
    decoder: Option<ruzstd::decoding::StreamingDecoder<&'a [u8], ruzstd::decoding::FrameDecoder>>,
    frames: usize,
}

impl<'a> Read for Frames<'a> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let Some(d) = self.decoder.as_mut() else { return Ok(0) };
            let n = d.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            // The input left after this frame (a copy of the slice, not a borrow of `d`).
            let rest: &'a [u8] = *d.get_ref();
            if rest.is_empty() {
                self.decoder = None;
                continue;
            }
            self.frames += 1;
            if self.frames > MAX_FRAMES {
                return Err(std::io::Error::other("too many zstd frames"));
            }
            self.decoder = Some(ruzstd::decoding::StreamingDecoder::new(rest).map_err(std::io::Error::other)?);
        }
    }
}

/// Unpacks a pack's `.tar.zst` into `dest` (created): only the files a pack has (`pack.toml`,
/// `spelling.aff`, `spelling.dic`, `hyphenation.pat`, `LICENCES/<name>`), regular files and that
/// folder only, within the size and count limits, and only zeros after the archive's end.
fn unpack(archive: &[u8], dest: &Path) -> Result<(), String> {
    let decoder = ruzstd::decoding::StreamingDecoder::new(archive).map_err(|e| format!("not zstd: {e}"))?;
    let cap = MAX_UNPACKED_BYTES.saturating_add((MAX_ENTRIES as u64 + 2) * 1024 + 20 * 512);
    let mut tar = tar::Archive::new(Frames { decoder: Some(decoder), frames: 1 }.take(cap));
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let (mut total, mut written) = (0u64, Vec::<String>::new());
    for (count, entry) in tar.entries().map_err(|e| format!("not a tar archive: {e}"))?.enumerate() {
        if count >= MAX_ENTRIES {
            return Err("too many files".into());
        }
        let mut entry = entry.map_err(|e| format!("damaged archive: {e}"))?;
        let raw = entry.path().map_err(|e| format!("bad file name: {e}"))?.into_owned();
        let rel = safe_path(&raw).ok_or_else(|| format!("{} is outside the pack", raw.display()))?;
        let parts: Vec<&str> = rel.iter().filter_map(|c| c.to_str()).collect();
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            match parts.as_slice() {
                [] => {}
                [LICENCES_DIR] => std::fs::create_dir_all(dest.join(LICENCES_DIR)).map_err(|e| e.to_string())?,
                _ => return Err(format!("{}: not a folder a pack has", rel.display())),
            }
            continue;
        }
        let allowed = match parts.as_slice() {
            [name] => ROOT_FILES.contains(name),
            [LICENCES_DIR, name] => licence_name(name),
            _ => false,
        };
        let key = parts.join("/");
        if !kind.is_file() || !allowed || written.contains(&key) {
            return Err(format!("{}: not a file a pack has, or listed twice", rel.display()));
        }
        let size = entry.header().size().map_err(|e| e.to_string())?;
        total = total.saturating_add(size);
        if size > MAX_FILE_BYTES || total > MAX_UNPACKED_BYTES {
            return Err(format!("{}: too large", rel.display()));
        }
        let path = dest.join(&rel);
        // `LICENCES/` may have no entry of its own.
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", rel.display()))?;
        }
        let mut out = std::fs::File::options().write(true).create_new(true).open(&path).map_err(|e| format!("{}: {e}", rel.display()))?;
        let copied = std::io::copy(&mut (&mut entry).take(MAX_FILE_BYTES), &mut out).map_err(|e| format!("{}: {e}", rel.display()))?;
        if copied != size {
            return Err(format!("{}: truncated", rel.display()));
        }
        written.push(key);
    }
    only_zeros(tar.into_inner())?;
    let has = |f: &str| written.iter().any(|w| w == f);
    if !has("pack.toml") || !((has("spelling.dic") && has("spelling.aff")) || has("hyphenation.pat")) {
        return Err("not a Language pack: no pack.toml, dictionary or patterns".into());
    }
    Ok(())
}

/// Nothing but zeros (the tar end blocks and padding) is left in `rest`.
fn only_zeros(mut rest: impl Read) -> Result<(), String> {
    let mut buf = [0u8; 8192];
    loop {
        let n = rest.read(&mut buf).map_err(|e| format!("damaged archive: {e}"))?;
        if n == 0 {
            return Ok(());
        }
        if buf.get(..n).is_some_and(|b| b.iter().any(|&x| x != 0)) {
            return Err("data after the end of the archive".into());
        }
    }
}

/// A licence file's name: `[A-Za-z0-9._-]`, at most 100 characters, not starting or ending with a dot.
fn licence_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 100
        && !n.starts_with('.')
        && !n.ends_with('.')
        && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `p` as a plain relative path (`./` dropped), or `None` for a root, a drive, `..` or a name
/// that isn't UTF-8 or holds a backslash, colon or control character.
fn safe_path(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::Normal(n) => {
                let n = n.to_str()?;
                if n.is_empty() || n.contains(['\\', ':']) || n.chars().any(char::is_control) {
                    return None;
                }
                out.push(n);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
