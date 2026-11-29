use super::*;

/// A fresh, empty folder for one test.
fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("deskwerk-docs-bundled-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// `data` as zstd frames of raw (stored) blocks, `frames` of them, as craft-i18n's archives may
/// be several frames one after another.
fn zstd_raw(data: &[u8], frames: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let per = data.len().div_ceil(frames.max(1)).max(1);
    let mut chunks: Vec<&[u8]> = data.chunks(per).collect();
    if chunks.is_empty() {
        chunks.push(&[]);
    }
    for chunk in chunks {
        // Magic, a header with no content size and a 128 KiB window, then the blocks.
        out.extend_from_slice(&0xFD2F_B528u32.to_le_bytes());
        out.extend_from_slice(&[0x00, 0x38]);
        let blocks: Vec<&[u8]> = if chunk.is_empty() { vec![&[]] } else { chunk.chunks(100_000).collect() };
        let last = blocks.len() - 1;
        for (k, b) in blocks.iter().enumerate() {
            let header = ((b.len() as u32) << 3) | u32::from(k == last);
            out.extend_from_slice(&header.to_le_bytes()[..3]);
            out.extend_from_slice(b);
        }
    }
    out
}

/// A tar of `files` (path, contents), as the pack archives are made: files only, no folders.
fn tar_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (path, data) in files {
        let mut h = tar::Header::new_gnu();
        // The name set by hand: `set_path` refuses the `..` a hostile archive has.
        h.as_gnu_mut().unwrap().name[..path.len()].copy_from_slice(path.as_bytes());
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_entry_type(tar::EntryType::Regular);
        h.set_cksum();
        b.append(&h, *data).unwrap();
    }
    b.into_inner().unwrap()
}

/// A small German pack's archive, with its licence texts.
fn german_archive(frames: usize) -> Vec<u8> {
    zstd_raw(
        &tar_of(&[
            ("LICENCES/GPL-2.0-only.txt", b"GNU GENERAL PUBLIC LICENSE\n"),
            ("LICENCES/MIT.txt", b"MIT\n"),
            ("hyphenation.pat", b"1ung\n"),
            ("pack.toml", b"locale = \"de\"\nname = \"Deutsch\"\nlicence = \"GPL-2.0-only\"\nclass = \"Download-only\"\n"),
            ("spelling.aff", b"SET UTF-8\n"),
            ("spelling.dic", b"2\nHaus\nStra\xc3\x9fe\n"),
        ]),
        frames,
    )
}

/// `archive` written to `bundle/<locale>.tar.zst`, and its row.
fn bundle(dir: &Path, locale: &'static str, archive: &[u8]) -> BundledPack {
    std::fs::write(dir.join(format!("{locale}.tar.zst")), archive).unwrap();
    BundledPack { locale, sha256: Box::leak(sha256_hex(archive).into_boxed_str()), size: archive.len() as u64 }
}

/// The table here and the one the packaging scripts fetch by are the same rows.
#[test]
fn the_table_is_the_packaging_list() {
    let tsv = include_str!("../../../../../packaging/language-packs.tsv");
    let rows: Vec<BundledPack> = tsv
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 3, "locale, sha256, size: {l:?}");
            BundledPack { locale: f[0], sha256: f[1], size: f[2].parse().unwrap() }
        })
        .collect();
    assert_eq!(rows, BUNDLED);
    assert!(tsv.contains(BASE_URL), "the download address");
    assert!(BASE_URL.contains(RELEASE));
    // The from-source Flatpak manifest downloads the same archives.
    let flatpak = include_str!("../../../../../packaging/linux/flatpak/eu.deskwerk.Docs.yml");
    for p in BUNDLED {
        let url = format!("url: {BASE_URL}{}.tar.zst", p.locale);
        let at = flatpak.find(&url).unwrap_or_else(|| panic!("{url}"));
        let sha = flatpak[at + url.len()..].trim_start().strip_prefix("sha256: ").map(|r| r.split_whitespace().next());
        assert_eq!(sha, Some(Some(p.sha256)), "{}", p.locale);
    }
    assert!(BUNDLED.iter().all(|p| p.sha256.len() == 64 && p.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())));
}

#[test]
fn sha256_is_the_standard_one() {
    assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

/// Seeded once: unpacked as craft-proof reads a pack, left alone after, and once removed it
/// stays removed; a pack downloaded before is never replaced.
#[test]
fn seeds_once_and_a_removed_pack_stays_removed() {
    let root = temp("seed");
    let (b, packs) = (root.join("bundle"), root.join("store").join("language-packs"));
    std::fs::create_dir_all(&b).unwrap();
    let de = bundle(&b, "de", &german_archive(3));
    let fr = BundledPack { locale: "fr", sha256: de.sha256, size: de.size };
    let list = [de, fr];
    assert_eq!(seed_with(&b, &packs, &list), [("de", Seeded::Installed), ("fr", Seeded::Missing)]);
    let dic = std::fs::read(packs.join("de").join("spelling.dic")).unwrap();
    assert_eq!(dic, b"2\nHaus\nStra\xc3\x9fe\n");
    assert!(packs.join("de").join("LICENCES").join("GPL-2.0-only.txt").is_file(), "the licence texts come along");
    // No staging folder is left behind.
    let names: Vec<String> = std::fs::read_dir(&packs).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(names.iter().filter(|n| n.starts_with(".bundled-")).count(), 0, "{names:?}");
    // A changed file stays changed: an installed pack is never written over.
    std::fs::write(packs.join("de").join("spelling.dic"), "1\nHaus\n").unwrap();
    assert_eq!(seed_with(&b, &packs, &list)[0], ("de", Seeded::Present));
    assert_eq!(std::fs::read(packs.join("de").join("spelling.dic")).unwrap(), b"1\nHaus\n");
    std::fs::remove_dir_all(packs.join("de")).unwrap();
    assert_eq!(seed_with(&b, &packs, &list)[0], ("de", Seeded::Removed));
    assert!(!packs.join("de").exists());
    // Downloaded before the first start with bundled packs: present, and not seeded later.
    let other = temp("seed-downloaded");
    std::fs::create_dir_all(other.join("de")).unwrap();
    assert_eq!(seed_with(&b, &other, &list)[0], ("de", Seeded::Present));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&other);
}

/// An archive that isn't the pinned one, or isn't a pack, writes nothing.
#[test]
fn a_wrong_or_hostile_archive_writes_nothing() {
    let root = temp("hostile");
    let (b, packs) = (root.join("bundle"), root.join("packs"));
    std::fs::create_dir_all(&b).unwrap();
    let good = german_archive(1);
    let pinned = bundle(&b, "de", &good);
    // One byte changed: same size, other sha256.
    let mut bad = good.clone();
    let k = bad.len() / 2;
    bad[k] ^= 1;
    std::fs::write(b.join("de.tar.zst"), &bad).unwrap();
    let r = seed_with(&b, &packs, &[pinned]);
    assert!(matches!(&r[0].1, Seeded::Failed(e) if e.contains("sha256")), "{r:?}");
    assert!(!packs.join("de").exists());
    let cases: [(&str, Vec<u8>); 6] = [
        ("dotdot", zstd_raw(&tar_of(&[("pack.toml", b"x"), ("../evil", b"x")]), 1)),
        ("stray", zstd_raw(&tar_of(&[("pack.toml", b"x"), ("spelling.aff", b"x"), ("spelling.dic", b"x"), ("run.sh", b"x")]), 1)),
        ("deep", zstd_raw(&tar_of(&[("pack.toml", b"x"), ("LICENCES/a/b.txt", b"x")]), 1)),
        ("no-toml", zstd_raw(&tar_of(&[("spelling.aff", b"x"), ("spelling.dic", b"x")]), 1)),
        ("no-data", zstd_raw(&tar_of(&[("pack.toml", b"x"), ("spelling.aff", b"x")]), 1)),
        ("not-zstd", tar_of(&[("pack.toml", b"x"), ("hyphenation.pat", b"x")])),
    ];
    for (name, archive) in cases {
        let packs = root.join(format!("packs-{name}"));
        let pinned = bundle(&b, "de", &archive);
        let r = seed_with(&b, &packs, &[pinned]);
        assert!(matches!(r[0].1, Seeded::Failed(_)), "{name}: {r:?}");
        assert!(!packs.join("de").exists() && !root.join("evil").exists(), "{name}");
        let left: Vec<_> = std::fs::read_dir(&packs).map(|d| d.filter_map(Result::ok).map(|e| e.file_name()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "{name}: {left:?}");
    }
    // Data after the archive's end.
    let mut tail = tar_of(&[("pack.toml", b"x"), ("hyphenation.pat", b"x")]);
    tail.extend_from_slice(b"trailing");
    let pinned = bundle(&b, "de", &zstd_raw(&tail, 1));
    assert!(matches!(seed_with(&b, &packs, &[pinned])[0].1, Seeded::Failed(_)));
    // A pack of patterns only is a pack.
    let pinned = bundle(&b, "de", &zstd_raw(&tar_of(&[("pack.toml", b"x"), ("hyphenation.pat", b"x")]), 2));
    assert_eq!(seed_with(&b, &root.join("packs-patterns"), &[pinned])[0].1, Seeded::Installed);
    let _ = std::fs::remove_dir_all(&root);
}

/// The folder the package ships its archives in can be pointed at for a test or a portable copy.
#[test]
fn the_bundle_folder_is_found() {
    // Only when the variable isn't set for the whole run.
    if std::env::var_os(ENV).is_some() {
        assert_eq!(bundle_dir(), std::env::var_os(ENV).map(PathBuf::from));
        return;
    }
    let found = bundle_dir();
    assert!(found.as_ref().is_none_or(|d| d.ends_with(DIR_NAME)), "{found:?}");
}
