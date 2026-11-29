//! A chart's data ranges (`Sheet1!$B$2:$B$5`, ECMA-376 Part 1 §21.2.2.65 `c:f`) and the workbook
//! embedded with it (`c:externalData`, a SpreadsheetML package): the values its cells hold, and
//! the same workbook with some cells set to new values and everything else kept.
//!
//! New text goes in as inline strings (`t="inlineStr"`), so the shared string table is left as
//! it was. A cell that held a formula holds the value instead; when one did, the calculation
//! chain (which lists formula cells) is left out, as a spreadsheet rebuilds it. A cell that is
//! the anchor of a shared or array formula is not overwritten: the workbook is then kept as it
//! was (see [`patch`]).

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Read, Write};

use super::raw::{self, Node, RawEl};
use crate::package::resolve;
use crate::xml;

/// Most entries in an embedded workbook.
const MAX_ENTRIES: usize = 2000;
/// Most bytes one entry of an embedded workbook decompresses to, and all of them together.
const MAX_ENTRY: u64 = 64 * 1024 * 1024;
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
/// The last column (XFD) and row of a worksheet.
pub(crate) const MAX_COL: u32 = 16_384;
pub(crate) const MAX_ROW: u32 = 1_048_576;

const SML: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const SML_STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";
const NS_EXTRA: &[(&str, &str)] = &[("x", SML), ("x", SML_STRICT)];
const REL_SHEET: &str = "/worksheet";
const REL_STRINGS: &str = "/sharedStrings";
const REL_CALC_CHAIN: &str = "/calcChain";

/// A range of cells on one sheet: one cell, or a run along a column or a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Range {
    /// The sheet name (unquoted).
    pub sheet: String,
    /// The sheet part of the formula as written (`Sheet1`, `'My data'`).
    sheet_raw: String,
    /// First and last column and row, 1-based.
    pub c0: u32,
    pub r0: u32,
    pub c1: u32,
    pub r1: u32,
}

impl Range {
    /// Down a column (one cell counts as one).
    pub fn vertical(&self) -> bool {
        self.c0 == self.c1
    }

    pub fn len(&self) -> usize {
        if self.vertical() { (self.r1 - self.r0 + 1) as usize } else { (self.c1 - self.c0 + 1) as usize }
    }

    /// Its cells in order, (column, row).
    pub fn cells(&self) -> Vec<(u32, u32)> {
        if self.vertical() { (self.r0..=self.r1).map(|r| (self.c0, r)).collect() } else { (self.c0..=self.c1).map(|c| (c, self.r0)).collect() }
    }

    /// The same start, `n` cells long along its direction (`vertical` for a single cell); at
    /// least one cell. `None` past the sheet's edge.
    pub fn resized(&self, n: usize, vertical: bool) -> Option<Range> {
        let n = u32::try_from(n.max(1)).ok()?;
        let mut r = self.clone();
        if vertical && self.vertical() {
            r.r1 = self.r0.checked_add(n - 1).filter(|e| *e <= MAX_ROW)?;
        } else {
            r.c1 = self.c0.checked_add(n - 1).filter(|e| *e <= MAX_COL)?;
            r.r1 = self.r0;
        }
        Some(r)
    }

    /// Moved `k` columns right (`across` false: `k` rows down). `None` off the sheet.
    pub fn shifted(&self, k: i64, columns: bool) -> Option<Range> {
        let mv = |v: u32, max: u32| u32::try_from(i64::from(v) + k).ok().filter(|v| (1..=max).contains(v));
        let mut r = self.clone();
        if columns {
            (r.c0, r.c1) = (mv(self.c0, MAX_COL)?, mv(self.c1, MAX_COL)?);
        } else {
            (r.r0, r.r1) = (mv(self.r0, MAX_ROW)?, mv(self.r1, MAX_ROW)?);
        }
        Some(r)
    }

    /// As a chart formula, absolute (`Sheet1!$B$2:$B$5`).
    pub fn formula(&self) -> String {
        let a = cell_ref(self.c0, self.r0, true);
        if (self.c0, self.r0) == (self.c1, self.r1) {
            format!("{}!{a}", self.sheet_raw)
        } else {
            format!("{}!{a}:{}", self.sheet_raw, cell_ref(self.c1, self.r1, true))
        }
    }
}

/// A chart formula naming one range on one sheet of its own workbook; `None` for anything else
/// (several areas, another workbook, a name, a range more than one cell wide both ways).
pub(crate) fn parse_range(f: &str) -> Option<Range> {
    let f = f.trim().trim_start_matches('=');
    let (sheet_raw, cells) = f.rsplit_once('!')?;
    let sheet = if let Some(q) = sheet_raw.strip_prefix('\'') { q.strip_suffix('\'')?.replace("''", "'") } else { sheet_raw.to_string() };
    if sheet.is_empty() || sheet.contains(['[', ']', '(', ')', ',']) || (!sheet_raw.starts_with('\'') && sheet.contains([' ', '\''])) {
        return None;
    }
    let (a, b) = cells.split_once(':').unwrap_or((cells, cells));
    let (c0, r0) = parse_cell(a)?;
    let (c1, r1) = parse_cell(b)?;
    if c1 < c0 || r1 < r0 || (c0 != c1 && r0 != r1) {
        return None;
    }
    Some(Range { sheet, sheet_raw: sheet_raw.to_string(), c0, r0, c1, r1 })
}

/// `B12` / `$B$12` as (column, row), 1-based.
pub(crate) fn parse_cell(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    let s = s.strip_prefix('$').unwrap_or(s);
    let letters = s.bytes().take_while(u8::is_ascii_alphabetic).count();
    if !(1..=3).contains(&letters) {
        return None;
    }
    let (col, rest) = s.split_at(letters);
    let rest = rest.strip_prefix('$').unwrap_or(rest);
    if rest.is_empty() || rest.len() > 7 || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let c = col.bytes().try_fold(0u32, |acc, b| acc.checked_mul(26)?.checked_add(u32::from(b.to_ascii_uppercase() - b'A' + 1)))?;
    let r: u32 = rest.parse().ok()?;
    ((1..=MAX_COL).contains(&c) && (1..=MAX_ROW).contains(&r)).then_some((c, r))
}

/// Column `c` and row `r` as a cell reference (`B12`; `$B$12` when `abs`).
pub(crate) fn cell_ref(c: u32, r: u32, abs: bool) -> String {
    let mut letters = Vec::new();
    let mut n = c;
    while n > 0 {
        let d = (n - 1) % 26;
        letters.push(char::from(b'A' + d as u8));
        n = (n - 1) / 26;
    }
    let col: String = letters.into_iter().rev().collect();
    if abs { format!("${col}${r}") } else { format!("{col}{r}") }
}

/// What an edit puts in a cell.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum CellValue {
    Num(f64),
    Text(String),
    /// No value (a gap): the cell keeps its format and loses its value.
    Empty,
}

/// One cell an edit sets.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CellEdit {
    pub sheet: String,
    pub col: u32,
    pub row: u32,
    pub value: CellValue,
}

/// An embedded workbook's entries, in their order.
pub(crate) struct Book {
    entries: Vec<(String, Vec<u8>)>,
}

impl Book {
    /// The workbook in `bytes` (bounded); `None` when it isn't a readable zip.
    pub fn open(bytes: &[u8]) -> Option<Book> {
        deskwerk_docs_doc::zip_guard::check(bytes, MAX_ENTRIES as u64).ok()?;
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
        if zip.len() > MAX_ENTRIES {
            return None;
        }
        let mut entries = Vec::new();
        let mut total = 0u64;
        for i in 0..zip.len() {
            let mut f = zip.by_index(i).ok()?;
            if f.is_dir() {
                continue;
            }
            let name = f.name().trim_start_matches('/').to_string();
            let room = MAX_ENTRY.min(MAX_TOTAL.saturating_sub(total));
            let mut buf = Vec::new();
            (&mut f).take(room + 1).read_to_end(&mut buf).ok()?;
            total = total.saturating_add(buf.len() as u64);
            if buf.len() as u64 > room {
                return None;
            }
            entries.push((name, buf));
        }
        Some(Book { entries })
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|(n, _)| n.eq_ignore_ascii_case(name))
    }

    fn get(&self, name: &str) -> Option<&[u8]> {
        self.index(name).and_then(|i| self.entries.get(i)).map(|(_, b)| b.as_slice())
    }

    /// Relationships of part `part`: (id, type, resolved target).
    fn rels(&self, part: &str) -> Vec<(String, String, String)> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let path = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
        let Some(root) = self.get(&path).and_then(|b| xml::parse(b).ok()) else { return Vec::new() };
        root.els()
            .filter(|e| e.local() == "Relationship" && !e.attr("TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External")))
            .filter_map(|e| Some((e.attr("Id")?.to_string(), e.attr("Type").unwrap_or("").to_string(), resolve(dir, e.attr("Target")?))))
            .collect()
    }

    /// The workbook part (from the package relationships; `xl/workbook.xml` by default).
    fn workbook(&self) -> String {
        self.rels("").into_iter().find(|(_, t, _)| t.ends_with("/officeDocument")).map_or_else(|| "xl/workbook.xml".to_string(), |(_, _, p)| p)
    }

    /// The part of sheet `name` (sheet names compare without regard to case).
    fn sheet_part(&self, name: &str) -> Option<String> {
        let wb = self.workbook();
        let root = xml::parse_ns(self.get(&wb)?, NS_EXTRA).ok()?;
        let sheet = root.child("x:sheets")?.children("x:sheet").find(|s| s.attr("name").is_some_and(|n| n.to_lowercase() == name.to_lowercase()))?;
        let id = sheet.attr("r:id")?;
        self.rels(&wb).into_iter().find(|(i, t, _)| i == id && t.ends_with(REL_SHEET)).map(|(_, _, p)| p)
    }

    /// The shared strings, by index.
    fn shared_strings(&self) -> Vec<String> {
        let wb = self.workbook();
        let Some(part) = self.rels(&wb).into_iter().find(|(_, t, _)| t.ends_with(REL_STRINGS)).map(|(_, _, p)| p) else { return Vec::new() };
        let Some(root) = self.get(&part).and_then(|b| xml::parse_ns(b, NS_EXTRA).ok()) else { return Vec::new() };
        root.children("x:si")
            .map(|si| {
                // The text runs, not the phonetic guides (`x:rPh`).
                let mut s = si.child("x:t").map(|t| t.text()).unwrap_or_default();
                for r in si.children("x:r") {
                    s.push_str(&r.child("x:t").map(|t| t.text()).unwrap_or_default());
                }
                s
            })
            .collect()
    }

    /// The values of cells `cells` on sheet `sheet` as text (a missing or empty cell is empty).
    /// `None` when the sheet isn't there.
    pub fn values(&self, sheet: &str, cells: &[(u32, u32)]) -> Option<Vec<String>> {
        let part = self.sheet_part(sheet)?;
        let root = xml::parse_ns(self.get(&part)?, NS_EXTRA).ok()?;
        let want: HashMap<(u32, u32), usize> = cells.iter().enumerate().map(|(i, c)| (*c, i)).collect();
        let mut out = vec![String::new(); cells.len()];
        let mut strings: Option<Vec<String>> = None;
        let mut row = 0u32;
        for r in root.child("x:sheetData").into_iter().flat_map(|d| d.children("x:row")) {
            row = r.attr("r").and_then(|v| v.parse().ok()).unwrap_or(row + 1);
            let mut col = 0u32;
            for c in r.children("x:c") {
                col = c.attr("r").and_then(parse_cell).map_or(col + 1, |(c, _)| c);
                let Some(slot) = want.get(&(col, row)).and_then(|i| out.get_mut(*i)) else { continue };
                let v = c.child("x:v").map(|v| v.text()).unwrap_or_default();
                *slot = match c.attr("t") {
                    Some("s") => {
                        let strings = strings.get_or_insert_with(|| self.shared_strings());
                        v.trim().parse::<usize>().ok().and_then(|i| strings.get(i).cloned()).unwrap_or_default()
                    }
                    Some("inlineStr") => c
                        .child("x:is")
                        .map(|is| is.children("x:t").chain(is.children("x:r").filter_map(|r| r.child("x:t"))).map(|t| t.text()).collect())
                        .unwrap_or_default(),
                    _ => v,
                };
            }
        }
        Some(out)
    }
}

/// `book` with the cells of `edits` set (the last edit of a cell wins). `None` when the workbook
/// can't be read, names a sheet it doesn't have, or a cell to set anchors a shared or array
/// formula.
pub(crate) fn patch(book: &[u8], edits: &[CellEdit]) -> Option<Vec<u8>> {
    let mut b = Book::open(book)?;
    let mut by_sheet: BTreeMap<String, BTreeMap<(u32, u32), &CellValue>> = BTreeMap::new();
    for e in edits {
        by_sheet.entry(e.sheet.to_lowercase()).or_default().insert((e.row, e.col), &e.value);
    }
    let mut dropped_formula = false;
    for (sheet, cells) in &by_sheet {
        let part = b.sheet_part(sheet)?;
        let i = b.index(&part)?;
        let mut doc = raw::parse(&b.entries.get(i)?.1)?;
        dropped_formula |= patch_sheet(&mut doc.root, cells)?;
        b.entries.get_mut(i)?.1 = doc.to_bytes();
    }
    if dropped_formula {
        drop_calc_chain(&mut b);
    }
    write(&b)
}

/// Set `cells` ((row, column) → value) in a worksheet; whether a formula was replaced.
fn patch_sheet(ws: &mut RawEl, cells: &BTreeMap<(u32, u32), &CellValue>) -> Option<bool> {
    let data = ws.els_mut().find(|e| e.local() == "sheetData")?;
    let p = prefix(&data.name);
    let mut rows: BTreeMap<u32, BTreeMap<u32, &CellValue>> = BTreeMap::new();
    for ((r, c), v) in cells {
        rows.entry(*r).or_default().insert(*c, *v);
    }
    let mut dropped = false;
    let mut kids = Vec::with_capacity(data.kids.len() + rows.len());
    let mut last = 0u32;
    for k in std::mem::take(&mut data.kids) {
        let Node::El(mut row) = k else {
            kids.push(k);
            continue;
        };
        if row.local() != "row" {
            kids.push(Node::El(row));
            continue;
        }
        let r = row.attr("r").and_then(|v| v.parse().ok()).unwrap_or(last + 1);
        last = r;
        let before: Vec<u32> = rows.range(..r).map(|(n, _)| *n).collect();
        for n in before {
            if let Some(cells) = rows.remove(&n) {
                kids.push(Node::El(new_row(&p, n, &cells)));
            }
        }
        if let Some(cells) = rows.remove(&r) {
            dropped |= patch_row(&mut row, &p, r, &cells)?;
        }
        kids.push(Node::El(row));
    }
    for (n, cells) in &rows {
        kids.push(Node::El(new_row(&p, *n, cells)));
    }
    data.kids = kids;
    Some(dropped)
}

fn patch_row(row: &mut RawEl, p: &str, r: u32, cells: &BTreeMap<u32, &CellValue>) -> Option<bool> {
    let mut left = cells.clone();
    let mut dropped = false;
    let mut kids = Vec::with_capacity(row.kids.len() + cells.len());
    let mut last = 0u32;
    for k in std::mem::take(&mut row.kids) {
        let Node::El(mut c) = k else {
            kids.push(k);
            continue;
        };
        if c.local() != "c" {
            kids.push(Node::El(c));
            continue;
        }
        let col = c.attr("r").and_then(|v| parse_cell(&v)).map_or(last + 1, |(c, _)| c);
        last = col;
        let before: Vec<u32> = left.range(..col).map(|(n, _)| *n).collect();
        for n in before {
            if let Some(v) = left.remove(&n) {
                kids.push(Node::El(new_cell(p, n, r, v)));
            }
        }
        if let Some(v) = left.remove(&col) {
            dropped |= set_cell(&mut c, p, v)?;
        }
        kids.push(Node::El(c));
    }
    // New cells go before the row's extension list, if it has one.
    let at = kids.iter().position(|k| matches!(k, Node::El(e) if e.local() == "extLst")).unwrap_or(kids.len());
    let tail: Vec<Node> = left.iter().map(|(n, v)| Node::El(new_cell(p, *n, r, v))).collect();
    kids.splice(at..at, tail);
    row.kids = kids;
    // The row's span hint would leave new cells out of it.
    row.remove_attr("spans");
    Some(dropped)
}

fn new_row(p: &str, r: u32, cells: &BTreeMap<u32, &CellValue>) -> RawEl {
    let mut row = RawEl::new(&format!("{p}row"));
    row.set_attr("r", &r.to_string());
    row.kids = cells.iter().map(|(c, v)| Node::El(new_cell(p, *c, r, v))).collect();
    row
}

fn new_cell(p: &str, c: u32, r: u32, v: &CellValue) -> RawEl {
    let mut cell = RawEl::new(&format!("{p}c"));
    cell.set_attr("r", &cell_ref(c, r, false));
    // A new cell can't anchor a formula: setting it always succeeds.
    let _ = set_cell(&mut cell, p, v);
    cell
}

/// Set cell `c` to `v`, keeping its style; whether it held a formula. `None` when it anchors a
/// shared or array formula (other cells depend on its formula).
fn set_cell(c: &mut RawEl, p: &str, v: &CellValue) -> Option<bool> {
    let f = c.els().find(|e| e.local() == "f");
    if f.is_some_and(|f| f.attr("ref").is_some()) {
        return None;
    }
    let dropped = f.is_some();
    c.remove_where(|e| matches!(e.local(), "f" | "v" | "is"));
    c.remove_attr("t");
    let el = match v {
        CellValue::Num(x) => {
            let mut e = RawEl::new(&format!("{p}v"));
            e.set_text(&super::num(*x));
            e
        }
        CellValue::Text(t) => {
            c.set_attr("t", "inlineStr");
            let mut tt = RawEl::new(&format!("{p}t"));
            if t.starts_with(char::is_whitespace) || t.ends_with(char::is_whitespace) {
                tt.set_attr("xml:space", "preserve");
            }
            tt.set_text(t);
            let mut is = RawEl::new(&format!("{p}is"));
            is.kids.push(Node::El(tt));
            is
        }
        CellValue::Empty => return Some(dropped),
    };
    c.insert_before(el, &["extLst"]);
    Some(dropped)
}

/// The prefix of a qualified name, with its colon (`x:`), or nothing.
fn prefix(name: &str) -> String {
    name.rsplit_once(':').map(|(p, _)| format!("{p}:")).unwrap_or_default()
}

/// Leave the calculation chain out: its part, the workbook's relationship to it and its content
/// type override.
fn drop_calc_chain(b: &mut Book) {
    let wb = b.workbook();
    let Some((id, _, part)) = b.rels(&wb).into_iter().find(|(_, t, _)| t.ends_with(REL_CALC_CHAIN)) else { return };
    b.entries.retain(|(n, _)| !n.eq_ignore_ascii_case(&part));
    let (dir, file) = wb.rsplit_once('/').unwrap_or(("", wb.as_str()));
    let rels_path = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
    edit_entry(b, &rels_path, |root| root.remove_where(|e| e.local() == "Relationship" && e.attr("Id").as_deref() == Some(id.as_str())));
    let name = format!("/{part}");
    edit_entry(b, "[Content_Types].xml", |root| {
        root.remove_where(|e| e.local() == "Override" && e.attr("PartName").is_some_and(|p| p.eq_ignore_ascii_case(&name)));
    });
}

fn edit_entry(b: &mut Book, name: &str, f: impl FnOnce(&mut RawEl)) {
    let Some(i) = b.index(name) else { return };
    let Some(mut doc) = b.entries.get(i).and_then(|(_, bytes)| raw::parse(bytes)) else { return };
    f(&mut doc.root);
    if let Some(e) = b.entries.get_mut(i) {
        e.1 = doc.to_bytes();
    }
}

fn write(b: &Book) -> Option<Vec<u8>> {
    let mut zw = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).compression_level(Some(6));
    for (name, bytes) in &b.entries {
        zw.start_file(name.as_str(), opts).ok()?;
        zw.write_all(bytes).ok()?;
    }
    zw.finish().ok().map(Cursor::into_inner)
}
