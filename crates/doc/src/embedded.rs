//! The package parts kept for objects read from a file (charts and their workbooks, SmartArt
//! diagrams, OLE objects, native ink), carried along with copies of those objects.
//!
//! A reader keeps each such object's markup as an [`Embedded`] and the parts it reaches as bytes in
//! [`Document::passthrough`], listed in a manifest under [`EMBEDDED_PARTS`]: a line
//! `P\t<part>\t<content type>` per part, then `R\t<part>\t<id>\t<type>\t<target>\tE|I` per
//! relationship of a part (`E` external). The parts belong to the document, not the object, so an
//! object copied into another document (paste, Insert › Text from File) brings the parts it needs
//! with it ([`Fragment::embedded`]); without them saving would leave it out.
//!
//! [`Fragment::embedded`]: crate::edit::Fragment::embedded

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::edit::{each_para, each_para_mut};
use crate::graphic::Embedded;
use crate::para::InlineObject;
use crate::{Block, Document};

/// The [`Document::passthrough`] key of the manifest of embedded-object parts.
pub const EMBEDDED_PARTS: &str = "deskwerk-docs:embedded.parts";
/// Most parts a manifest lists (as the readers keep).
pub const MAX_PARTS: usize = 4096;
/// Most relationships one part lists.
const MAX_RELS: usize = 1024;
/// Most names tried for a part renamed because the document already has one by its name.
const MAX_TRIES: u32 = 10_000;

/// One part's manifest entry: its content type and relationships (id, type, target, mode).
#[derive(Clone, Debug, Default, PartialEq)]
struct Entry {
    content_type: String,
    rels: Vec<[String; 4]>,
}

type Manifest = BTreeMap<String, Entry>;

fn parse(bytes: &[u8]) -> Manifest {
    let mut m = Manifest::new();
    for line in String::from_utf8_lossy(bytes).lines() {
        let f: Vec<&str> = line.split('\t').collect();
        match f.as_slice() {
            ["P", part, ct] if m.len() < MAX_PARTS => {
                m.entry((*part).to_string()).or_insert_with(|| Entry { content_type: (*ct).to_string(), rels: Vec::new() });
            }
            ["R", part, id, kind, target, mode] => {
                if let Some(e) = m.get_mut(*part)
                    && e.rels.len() < MAX_RELS
                    && !e.rels.iter().any(|r| r[0] == *id)
                {
                    e.rels.push([(*id).to_string(), (*kind).to_string(), (*target).to_string(), (*mode).to_string()]);
                }
            }
            _ => {}
        }
    }
    m
}

fn to_bytes(m: &Manifest) -> Vec<u8> {
    let mut s = String::new();
    for (part, e) in m {
        s.push_str(&format!("P\t{part}\t{}\n", e.content_type));
    }
    for (part, e) in m {
        for [id, kind, target, mode] in &e.rels {
            s.push_str(&format!("R\t{part}\t{id}\t{kind}\t{target}\t{mode}\n"));
        }
    }
    s.into_bytes()
}

fn internal(rel: &[String; 4]) -> bool {
    rel[3] != "E"
}

/// Every kept object markup in `o` (a group's members too).
fn object_embedded<'a>(o: &'a InlineObject, out: &mut Vec<&'a Arc<Embedded>>) {
    match o {
        InlineObject::Graphic { graphic, .. } => out.extend(graphic.source.as_ref()),
        InlineObject::Image { ole: Some(e), .. } => out.push(e),
        InlineObject::Group { children, .. } => children.iter().for_each(|c| object_embedded(&c.obj, out)),
        _ => {}
    }
}

fn object_embedded_mut(o: &mut InlineObject, f: &mut dyn FnMut(&mut Arc<Embedded>)) {
    match o {
        InlineObject::Graphic { graphic, .. } => {
            if graphic.source.is_some()
                && let Some(e) = Arc::make_mut(graphic).source.as_mut()
            {
                f(e);
            }
        }
        InlineObject::Image { ole: Some(e), .. } => f(e),
        InlineObject::Group { children, .. } => children.iter_mut().for_each(|c| object_embedded_mut(&mut c.obj, f)),
        _ => {}
    }
}

/// The parts the kept markup of the objects in `blocks` names directly.
fn roots<'a>(blocks: impl Iterator<Item = &'a Block>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for b in blocks {
        each_para(b, 0, &mut |p| {
            let mut found = Vec::new();
            p.objects.iter().for_each(|o| object_embedded(o, &mut found));
            for e in found {
                out.extend(e.refs.iter().filter(|r| !r.external).map(|r| r.target.clone()));
            }
        });
    }
    out
}

/// Point the kept markup of the objects in `b` at the parts' new names.
fn retarget_block(b: &mut Block, renamed: &HashMap<String, String>) {
    each_para_mut(b, 0, &mut |p| {
        let mut hit = false;
        for o in &mut p.objects {
            object_embedded_mut(o, &mut |e| {
                if e.refs.iter().any(|r| !r.external && renamed.contains_key(&r.target)) {
                    for r in Arc::make_mut(e).refs.iter_mut().filter(|r| !r.external) {
                        if let Some(n) = renamed.get(&r.target) {
                            r.target = n.clone();
                        }
                    }
                    hit = true;
                }
            });
        }
        if hit {
            p.touch();
        }
    });
}

/// `name` with a number before its extension that names no part `taken` says is in use.
fn fresh_name(name: &str, taken: &dyn Fn(&str) -> bool) -> Option<String> {
    let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
    let (stem, ext) = match file.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (file, String::new()),
    };
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let sep = if dir.is_empty() { "" } else { "/" };
    (1..=MAX_TRIES).map(|n| format!("{dir}{sep}{stem}{n}{ext}")).find(|n| !taken(n))
}

impl Document {
    /// The parts (with their manifest, under [`EMBEDDED_PARTS`]) the kept markup of the objects
    /// in `blocks` needs, and the parts those reach, taken from this document: what a copy of
    /// them carries into another one. Empty when they need none.
    pub fn embedded_parts_of<'a>(&self, blocks: impl Iterator<Item = &'a Block>) -> BTreeMap<String, Arc<Vec<u8>>> {
        let mut out = BTreeMap::new();
        let mut todo: Vec<String> = roots(blocks).into_iter().collect();
        if todo.is_empty() {
            return out;
        }
        let Some(m) = self.passthrough.get(EMBEDDED_PARTS) else { return out };
        let ours = parse(m);
        let mut sub = Manifest::new();
        while let Some(part) = todo.pop() {
            if sub.contains_key(&part) || sub.len() >= MAX_PARTS {
                continue;
            }
            let (Some(entry), Some(bytes)) = (ours.get(&part), self.passthrough.get(&part)) else { continue };
            todo.extend(entry.rels.iter().filter(|r| internal(r)).map(|r| r[2].clone()));
            out.insert(part.clone(), bytes.clone());
            sub.insert(part, entry.clone());
        }
        if !sub.is_empty() {
            out.insert(EMBEDDED_PARTS.to_string(), Arc::new(to_bytes(&sub)));
        }
        out
    }

    /// Bring `parts` (what [`Self::embedded_parts_of`] took from another document) into this
    /// one, for the objects in `blocks` to be placed here. A part
    /// this document already has the same is shared; one whose name it uses for another part is
    /// renamed, and the objects' markup and the parts naming it follow. Parts past
    /// [`MAX_PARTS`] are left out (saving then leaves their objects out, saying so in the log).
    pub(crate) fn merge_embedded<'a>(&mut self, blocks: impl Iterator<Item = &'a mut Block>, parts: &BTreeMap<String, Arc<Vec<u8>>>) {
        let Some(m) = parts.get(EMBEDDED_PARTS) else { return };
        let theirs = parse(m);
        let mut ours = self.passthrough.get(EMBEDDED_PARTS).map(|m| parse(m)).unwrap_or_default();
        let retarget = |e: &Entry, renamed: &HashMap<String, String>| Entry {
            content_type: e.content_type.clone(),
            rels: e
                .rels
                .iter()
                .map(|r| match renamed.get(&r[2]).filter(|_| internal(r)) {
                    Some(n) => [r[0].clone(), r[1].clone(), n.clone(), r[3].clone()],
                    None => r.clone(),
                })
                .collect(),
        };
        // A part keeps its name unless this document uses it for something else: other bytes, or
        // other relationships once the parts it names are renamed. Renaming one renames its
        // owners in turn, so this runs until nothing more changes (at most once per part).
        let mut renamed: HashMap<String, String> = HashMap::new();
        let mut given: BTreeSet<String> = BTreeSet::new();
        for _ in 0..=theirs.len() {
            let mut changed = false;
            for (name, entry) in &theirs {
                if renamed.contains_key(name) {
                    continue;
                }
                let Some(bytes) = parts.get(name) else { continue };
                let here = self.passthrough.get(name);
                if here.is_none() && !ours.contains_key(name) {
                    continue;
                }
                let same = here.is_some_and(|b| Arc::ptr_eq(b, bytes) || **b == **bytes) && ours.get(name) == Some(&retarget(entry, &renamed));
                if same {
                    continue;
                }
                let taken = |n: &str| self.passthrough.contains_key(n) || ours.contains_key(n) || theirs.contains_key(n) || given.contains(n);
                let Some(fresh) = fresh_name(name, &taken) else { continue };
                given.insert(fresh.clone());
                renamed.insert(name.clone(), fresh);
                changed = true;
            }
            if !changed {
                break;
            }
        }
        let (mut left_out, mut added) = (0usize, false);
        for (name, entry) in &theirs {
            let Some(bytes) = parts.get(name) else { continue };
            let target = renamed.get(name).unwrap_or(name);
            if ours.contains_key(target) {
                continue;
            }
            if ours.len() >= MAX_PARTS {
                left_out = left_out.saturating_add(1);
                continue;
            }
            self.passthrough.insert(target.clone(), bytes.clone());
            ours.insert(target.clone(), retarget(entry, &renamed));
            added = true;
        }
        if left_out > 0 {
            log::warn!("{left_out} parts of copied charts or objects are past the {MAX_PARTS} a document keeps; saving leaves their objects out");
        }
        if added {
            self.passthrough.insert(EMBEDDED_PARTS.to_string(), Arc::new(to_bytes(&ours)));
        }
        if !renamed.is_empty() {
            blocks.for_each(|b| retarget_block(b, &renamed));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphic::{EmbeddedRef, Graphic, GraphicKind};
    use crate::para::Float;
    use crate::{Paragraph, props::CharProps};

    fn chart_block(target: &str) -> Block {
        let source = Embedded {
            xml: "<a:graphic/>".into(),
            refs: vec![EmbeddedRef { id: "rId1".into(), kind: "http://x/chart".into(), target: target.into(), external: false }],
        };
        let graphic = Arc::new(Graphic { kind: GraphicKind::Chart, source: Some(Arc::new(source)), ..Default::default() });
        let mut p = Paragraph::with_text("", CharProps::default());
        p.objects.push(InlineObject::Graphic { w: 10.0, h: 10.0, alt: String::new(), float: Float::default(), graphic });
        Block::Para(p)
    }

    fn doc_with_chart(chart: &[u8], book: &[u8]) -> Document {
        let mut d = Document::new();
        d.passthrough.insert("word/charts/chart1.xml".into(), Arc::new(chart.to_vec()));
        d.passthrough.insert("word/embeddings/book1.xlsx".into(), Arc::new(book.to_vec()));
        let m = "P\tword/charts/chart1.xml\tapplication/chart\nP\tword/embeddings/book1.xlsx\tapplication/xlsx\n\
                 R\tword/charts/chart1.xml\trId1\thttp://x/package\tword/embeddings/book1.xlsx\tI\n";
        d.passthrough.insert(EMBEDDED_PARTS.into(), Arc::new(m.as_bytes().to_vec()));
        d
    }

    fn target_of(b: &Block) -> String {
        let Block::Para(p) = b else { return String::new() };
        match p.objects.first() {
            Some(InlineObject::Graphic { graphic, .. }) => graphic.source.as_ref().map(|s| s.refs[0].target.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// A chart copied into a document without its parts brings them, workbook included.
    #[test]
    fn a_copied_chart_brings_its_parts() {
        let src = doc_with_chart(b"chart", b"book");
        let parts = src.embedded_parts_of([chart_block("word/charts/chart1.xml")].iter());
        assert_eq!(parts.len(), 3, "{:?}", parts.keys());
        let mut dst = Document::new();
        let mut blocks = vec![chart_block("word/charts/chart1.xml")];
        dst.merge_embedded(blocks.iter_mut(), &parts);
        assert_eq!(dst.passthrough.get("word/charts/chart1.xml").map(|b| b.as_slice()), Some(&b"chart"[..]));
        assert_eq!(dst.passthrough.get("word/embeddings/book1.xlsx").map(|b| b.as_slice()), Some(&b"book"[..]));
        let m = parse(&dst.passthrough[EMBEDDED_PARTS]);
        assert_eq!(m["word/charts/chart1.xml"].rels.len(), 1);
        assert_eq!(target_of(&blocks[0]), "word/charts/chart1.xml");
    }

    /// Pasting into the document the chart came from shares its parts: nothing is added.
    #[test]
    fn the_same_parts_are_shared() {
        let mut d = doc_with_chart(b"chart", b"book");
        let before = d.passthrough.clone();
        let parts = d.embedded_parts_of([chart_block("word/charts/chart1.xml")].iter());
        let mut blocks = vec![chart_block("word/charts/chart1.xml")];
        d.merge_embedded(blocks.iter_mut(), &parts);
        assert_eq!(parse(&d.passthrough[EMBEDDED_PARTS]), parse(&before[EMBEDDED_PARTS]));
        assert_eq!(d.passthrough.len(), before.len());
        assert_eq!(target_of(&blocks[0]), "word/charts/chart1.xml");
    }

    /// Another document's chart whose part names this one uses gets parts of its own, and the
    /// chart part's relationship follows its renamed workbook even where the chart's bytes match.
    #[test]
    fn clashing_names_are_renamed_and_followed() {
        let src = doc_with_chart(b"chart", b"their book");
        let parts = src.embedded_parts_of([chart_block("word/charts/chart1.xml")].iter());
        let mut dst = doc_with_chart(b"chart", b"our book");
        let mut blocks = vec![chart_block("word/charts/chart1.xml")];
        dst.merge_embedded(blocks.iter_mut(), &parts);
        assert_eq!(dst.passthrough["word/embeddings/book1.xlsx"].as_slice(), b"our book");
        assert_eq!(dst.passthrough["word/embeddings/book2.xlsx"].as_slice(), b"their book");
        let m = parse(&dst.passthrough[EMBEDDED_PARTS]);
        let chart = target_of(&blocks[0]);
        assert_eq!(chart, "word/charts/chart2.xml");
        assert_eq!(m[&chart].rels[0][2], "word/embeddings/book2.xlsx");
        assert_eq!(m["word/charts/chart1.xml"].rels[0][2], "word/embeddings/book1.xlsx");
    }

    #[test]
    fn fresh_names_keep_the_folder_and_extension() {
        let taken = |n: &str| n == "word/charts/chart1.xml";
        assert_eq!(fresh_name("word/charts/chart1.xml", &taken).as_deref(), Some("word/charts/chart2.xml"));
        assert_eq!(fresh_name("blob", &|_| false).as_deref(), Some("blob1"));
    }
}
