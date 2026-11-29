//! A Word chart part with a model's changes made in it (see [`super::edit`]): only what differs
//! from the part's own model is touched, everything else stays as written.

use deskwerk_docs_doc::chart::{ChartSeries, ChartSpec, ChartType, LegendPos};

use super::book::{self, CellEdit, CellValue, Range, parse_range};
use super::raw::{self, Node, RawEl};
use super::{Edit, num, truthy, word_spec};
use crate::chart_spec::{CAT_AX, NS_A, NS_C, VAL_AX};

const NS_C_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/chart";
const NS_A_STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/main";

const AXES: [&str; 4] = ["catAx", "valAx", "dateAx", "serAx"];
/// What every axis starts with (`EG_AxShared`), in schema order.
const AX_SHARED: [&str; 16] = [
    "axId",
    "scaling",
    "delete",
    "axPos",
    "majorGridlines",
    "minorGridlines",
    "title",
    "numFmt",
    "majorTickMark",
    "minorTickMark",
    "tickLblPos",
    "spPr",
    "txPr",
    "crossAx",
    "crosses",
    "crossesAt",
];
/// What a data label shows, in schema order.
const SHOW: [&str; 6] = ["showLegendKey", "showVal", "showCatName", "showSerName", "showPercent", "showBubbleSize"];
/// What comes before the `show*` flags in data labels.
const BEFORE_SHOW: [&str; 5] = ["dLbl", "numFmt", "spPr", "txPr", "dLblPos"];

/// The prefixes (with their colon, or empty for a default namespace) the part writes the chart
/// and DrawingML namespaces with.
pub(super) struct Ns {
    c: String,
    a: Option<String>,
    strict: bool,
}

impl Ns {
    fn of(root: &RawEl) -> Option<Ns> {
        if root.local() != "chartSpace" {
            return None;
        }
        let p = root.name.rsplit_once(':').map(|(p, _)| p);
        let decl = p.map_or_else(|| "xmlns".to_string(), |p| format!("xmlns:{p}"));
        let strict = match root.attr(&decl)?.trim() {
            NS_C => false,
            NS_C_STRICT => true,
            _ => return None,
        };
        let a_uri = if strict { NS_A_STRICT } else { NS_A };
        let a = root.attrs.iter().find_map(|(k, v)| k.strip_prefix("xmlns:").filter(|_| v.trim() == a_uri).map(|p| format!("{p}:")));
        Some(Ns { c: p.map(|p| format!("{p}:")).unwrap_or_default(), a, strict })
    }

    /// Bind `a:` to DrawingML on the root when the part doesn't have a prefix for it.
    fn need_a(&mut self, root: &mut RawEl) -> Option<()> {
        if self.a.is_some() {
            return Some(());
        }
        if root.attr("xmlns:a").is_some() {
            return None;
        }
        root.set_attr("xmlns:a", if self.strict { NS_A_STRICT } else { NS_A });
        self.a = Some("a:".to_string());
        Some(())
    }

    fn c(&self, local: &str) -> String {
        format!("{}{local}", self.c)
    }

    fn a(&self, local: &str) -> String {
        format!("{}{local}", self.a.as_deref().unwrap_or("a:"))
    }

    fn is(&self, e: &RawEl, local: &str) -> bool {
        e.name.strip_prefix(self.c.as_str()) == Some(local)
    }

    fn is_any(&self, e: &RawEl, locals: &[&str]) -> bool {
        e.name.strip_prefix(self.c.as_str()).is_some_and(|l| locals.contains(&l))
    }

    fn is_type(&self, e: &RawEl) -> bool {
        e.name.strip_prefix(self.c.as_str()).is_some_and(|l| l.ends_with("Chart"))
    }

    fn get<'a>(&self, e: &'a RawEl, local: &str) -> Option<&'a RawEl> {
        e.els().find(|k| self.is(k, local))
    }

    fn get_mut<'a>(&self, e: &'a mut RawEl, local: &str) -> Option<&'a mut RawEl> {
        e.els_mut().find(|k| self.is(k, local))
    }

    fn val_of(&self, e: &RawEl, local: &str) -> Option<String> {
        self.get(e, local).and_then(|k| k.attr("val"))
    }

    /// An element with a `val` attribute.
    fn v(&self, local: &str, val: &str) -> RawEl {
        RawEl::val(&self.c(local), val)
    }

    fn el(&self, local: &str, kids: Vec<RawEl>) -> RawEl {
        let mut e = RawEl::new(&self.c(local));
        e.kids = kids.into_iter().map(Node::El).collect();
        e
    }

    /// Set child `local`'s `val`, adding it after the last of `after` (else first) if missing.
    fn set_val(&self, e: &mut RawEl, local: &str, val: &str, after: &[&str]) {
        match self.get_mut(e, local) {
            Some(k) => k.set_attr("val", val),
            None => e.insert_after(self.v(local, val), after),
        }
    }

    fn remove(&self, e: &mut RawEl, locals: &[&str]) {
        e.remove_where(|k| self.is_any(k, locals));
    }
}

/// An element holding text `t`.
fn text_el(name: &str, t: &str) -> RawEl {
    let mut e = RawEl::new(name);
    e.set_text(t);
    e
}

fn on(e: Option<&RawEl>) -> Option<bool> {
    e.map(|e| e.attr("val").is_none_or(|v| truthy(&v)))
}

fn is_bar(k: ChartType) -> bool {
    matches!(k, ChartType::Column | ChartType::ColumnStacked | ChartType::Bar | ChartType::BarStacked)
}

fn horizontal(k: ChartType) -> bool {
    matches!(k, ChartType::Bar | ChartType::BarStacked)
}

fn stacked(k: ChartType) -> bool {
    matches!(k, ChartType::ColumnStacked | ChartType::BarStacked)
}

/// Whether the series are painted as areas (not lines).
fn fills(k: ChartType) -> bool {
    !matches!(k, ChartType::Line | ChartType::Scatter)
}

fn type_name(k: ChartType) -> &'static str {
    match k {
        ChartType::Column | ChartType::ColumnStacked | ChartType::Bar | ChartType::BarStacked => "barChart",
        ChartType::Line => "lineChart",
        ChartType::Area => "areaChart",
        ChartType::Pie => "pieChart",
        ChartType::Doughnut => "doughnutChart",
        ChartType::Scatter => "scatterChart",
    }
}

/// The category and value elements of a series of type `k`.
fn data_names(k: ChartType) -> (&'static str, &'static str) {
    if k == ChartType::Scatter { ("xVal", "yVal") } else { ("cat", "val") }
}

/// Chart part `chart` with what differs between `from` (its own model) and `to` changed, and its
/// workbook `book` with the cells those changes set (when `with_book`). `None` when the changes
/// can't be made here, or reading the result back doesn't give `to`.
pub(super) fn patch(chart: &[u8], book: Option<&[u8]>, from: &ChartSpec, to: &ChartSpec, with_book: bool) -> Option<Edit> {
    let mut doc = raw::parse(chart)?;
    let mut ns = Ns::of(&doc.root)?;
    let title = from.title != to.title;
    if (title && to.title.is_some()) || (from.kind != to.kind && to.kind == ChartType::Scatter) {
        ns.need_a(&mut doc.root)?;
    }
    let mut edits = Vec::new();
    let ch = ns.get_mut(&mut doc.root, "chart")?;
    if from.kind != to.kind {
        retype(ns.get_mut(ch, "plotArea")?, &ns, from.kind, to.kind)?;
    }
    set_data(type_el(ch, &ns)?, &ns, from, to, &mut edits)?;
    if from.legend != to.legend {
        set_legend(ch, &ns, to.legend);
    }
    if from.data_labels != to.data_labels {
        set_labels(type_el(ch, &ns)?, &ns, to.data_labels);
    }
    if title {
        set_title(ch, &ns, to.title.as_deref())?;
    }
    let bytes = doc.to_bytes();
    let new_book = if with_book && !edits.is_empty() { book.and_then(|b| patched_book(b, &edits)) } else { None };
    let back = word_spec(&bytes, new_book.as_deref().or(book))?;
    let same = back.kind == to.kind
        && back.categories == to.categories
        && back.series == to.series
        && back.legend == to.legend
        && back.data_labels == to.data_labels
        && (!title || back.title == to.title);
    same.then_some(Edit::Changed { chart: bytes, book: new_book })
}

fn patched_book(book: &[u8], edits: &[CellEdit]) -> Option<Vec<u8>> {
    let out = book::patch(book, edits);
    if out.is_none() {
        log::warn!("docx: a chart's workbook can't be changed; the chart keeps the new data, its workbook the old");
    }
    out
}

/// The chart's one chart type element.
fn type_el<'a>(ch: &'a mut RawEl, ns: &Ns) -> Option<&'a mut RawEl> {
    ns.get_mut(ch, "plotArea")?.els_mut().find(|e| ns.is_type(e))
}

// ---- chart type -------------------------------------------------------------------------------

/// Turn the chart in `plot` from type `from` into `to`.
fn retype(plot: &mut RawEl, ns: &Ns, from: ChartType, to: ChartType) -> Option<()> {
    let ty = plot.els_mut().find(|e| ns.is_type(e))?;
    if is_bar(from) && is_bar(to) {
        tweak_bar(ty, ns, from, to);
    } else {
        *ty = rebuild(ty, ns, from, to);
    }
    let x = plot.els().find(|e| ns.is_type(e)).and_then(|t| ns.val_of(t, "axId")).map(|v| v.trim().to_string());
    axes(plot, ns, from, to, x.as_deref())
}

/// One bar chart into another: direction, grouping and the overlap stacking wants.
fn tweak_bar(ty: &mut RawEl, ns: &Ns, from: ChartType, to: ChartType) {
    ns.set_val(ty, "barDir", if horizontal(to) { "bar" } else { "col" }, &[]);
    ns.set_val(ty, "grouping", if stacked(to) { "stacked" } else { "clustered" }, &["barDir"]);
    if stacked(from) == stacked(to) {
        return;
    }
    // Label positions differ between stacked and clustered bars: let them go to the default.
    strip_positions(ty, ns);
    for s in ty.els_mut().filter(|e| ns.is(e, "ser")) {
        strip_positions(s, ns);
    }
    if stacked(to) {
        ns.set_val(ty, "overlap", "100", &["varyColors", "ser", "dLbls", "gapWidth"]);
    } else if ns.val_of(ty, "overlap").is_some_and(|v| v.trim() == "100") {
        ns.remove(ty, &["overlap"]);
    }
}

/// Leave out the label positions of `e`'s data labels.
fn strip_positions(e: &mut RawEl, ns: &Ns) {
    if let Some(d) = ns.get_mut(e, "dLbls") {
        strip_positions_in(d, ns);
    }
}

/// A chart type element of type `to` with `old`'s series and labels.
fn rebuild(old: &RawEl, ns: &Ns, from: ChartType, to: ChartType) -> RawEl {
    let mut kids = head(ns, to);
    let vary = if from.is_round() == to.is_round() { ns.val_of(old, "varyColors") } else { None };
    kids.push(ns.v("varyColors", vary.as_deref().unwrap_or(if to.is_round() { "1" } else { "0" })));
    kids.extend(old.els().filter(|e| ns.is(e, "ser")).map(|s| convert_series(s, ns, from, to)));
    if let Some(d) = ns.get(old, "dLbls") {
        let mut d = d.clone();
        strip_positions_in(&mut d, ns);
        kids.push(d);
    }
    kids.extend(footer(old, ns, from, to));
    if !to.is_round() {
        let ids: Vec<RawEl> = old.els().filter(|e| ns.is(e, "axId")).cloned().collect();
        if !from.is_round() && ids.len() == 2 {
            kids.extend(ids);
        } else {
            kids.push(ns.v("axId", CAT_AX));
            kids.push(ns.v("axId", VAL_AX));
        }
    }
    let mut e = ns.el(type_name(to), kids);
    e.attrs.clone_from(&old.attrs);
    e
}

fn head(ns: &Ns, to: ChartType) -> Vec<RawEl> {
    match to {
        ChartType::Column | ChartType::ColumnStacked | ChartType::Bar | ChartType::BarStacked => {
            vec![ns.v("barDir", if horizontal(to) { "bar" } else { "col" }), ns.v("grouping", if stacked(to) { "stacked" } else { "clustered" })]
        }
        ChartType::Line | ChartType::Area => vec![ns.v("grouping", "standard")],
        ChartType::Scatter => vec![ns.v("scatterStyle", "lineMarker")],
        ChartType::Pie | ChartType::Doughnut => Vec::new(),
    }
}

fn footer(old: &RawEl, ns: &Ns, from: ChartType, to: ChartType) -> Vec<RawEl> {
    let angle = || ns.v("firstSliceAng", ns.val_of(old, "firstSliceAng").filter(|_| from.is_round()).as_deref().unwrap_or("0"));
    match to {
        ChartType::Column | ChartType::ColumnStacked | ChartType::Bar | ChartType::BarStacked => {
            let mut v = vec![ns.v("gapWidth", "150")];
            if stacked(to) {
                v.push(ns.v("overlap", "100"));
            }
            v
        }
        ChartType::Line => vec![ns.v("marker", "1")],
        ChartType::Pie => vec![angle()],
        ChartType::Doughnut => {
            let hole = ns.val_of(old, "holeSize").filter(|_| from == ChartType::Doughnut);
            vec![angle(), ns.v("holeSize", hole.as_deref().unwrap_or("50"))]
        }
        ChartType::Area | ChartType::Scatter => Vec::new(),
    }
}

/// Series `s` of a `from` chart as a series of a `to` chart (`to`'s schema order: idx, order, tx,
/// spPr, invertIfNegative, marker, dPt, dLbls, trendline, errBars, cat/xVal, val/yVal, smooth,
/// extLst), keeping its look where the two types paint alike.
fn convert_series(s: &RawEl, ns: &Ns, from: ChartType, to: ChartType) -> RawEl {
    let take = |local: &str| -> Vec<RawEl> { s.els().filter(|e| ns.is(e, local)).cloned().collect() };
    let (cat0, val0) = data_names(from);
    let (cat1, val1) = data_names(to);
    let mut kids: Vec<RawEl> = Vec::new();
    for l in ["idx", "order", "tx"] {
        kids.extend(take(l));
    }
    if to == ChartType::Scatter {
        // The model's scatter chart shows markers only.
        let mut ln = RawEl::new(&ns.a("ln"));
        ln.set_attr("w", "19050");
        ln.kids.push(Node::El(RawEl::new(&ns.a("noFill"))));
        let mut sp = RawEl::new(&ns.c("spPr"));
        sp.kids.push(Node::El(ln));
        kids.push(sp);
    } else if fills(from) == fills(to) {
        kids.extend(take("spPr").into_iter().filter(|sp| to != ChartType::Line || !no_line(sp)));
    }
    if is_bar(to) {
        kids.push(ns.v("invertIfNegative", "0"));
    }
    if to == ChartType::Line {
        kids.push(ns.el("marker", vec![ns.v("symbol", "none")]));
    }
    if from.is_round() == to.is_round() && fills(from) == fills(to) {
        kids.extend(take("dPt"));
    }
    for mut d in take("dLbls") {
        strip_positions_in(&mut d, ns);
        kids.push(d);
    }
    if !to.is_round() {
        kids.extend(take("trendline"));
        kids.extend(take("errBars"));
    }
    for (old, new) in [(cat0, cat1), (val0, val1)] {
        kids.extend(take(old).into_iter().map(|mut e| {
            e.name = ns.c(new);
            e
        }));
    }
    if matches!(to, ChartType::Line | ChartType::Scatter) {
        let smooth = take("smooth");
        kids.extend(if smooth.is_empty() { vec![ns.v("smooth", "0")] } else { smooth });
    }
    kids.extend(take("extLst"));
    let mut e = ns.el("ser", kids);
    e.name.clone_from(&s.name);
    e.attrs.clone_from(&s.attrs);
    e
}

fn strip_positions_in(d: &mut RawEl, ns: &Ns) {
    ns.remove(d, &["dLblPos"]);
    for l in d.els_mut().filter(|l| ns.is(l, "dLbl")) {
        ns.remove(l, &["dLblPos"]);
    }
}

/// Whether shape properties `sp` hide the outline (`a:ln` with `a:noFill`).
fn no_line(sp: &RawEl) -> bool {
    sp.els().any(|l| l.local() == "ln" && l.els().any(|f| f.local() == "noFill"))
}

/// The axes for a chart turned from `from` into `to` (`x`: the id of its category or X axis).
fn axes(plot: &mut RawEl, ns: &Ns, from: ChartType, to: ChartType, x: Option<&str>) -> Option<()> {
    if to.is_round() {
        ns.remove(plot, &["catAx", "valAx", "dateAx", "serAx", "dTable"]);
        return Some(());
    }
    if from.is_round() {
        ns.remove(plot, &AXES);
        let at = plot.position(|e| ns.is_type(e))? + 1;
        for (i, ax) in new_axes(ns, to).into_iter().enumerate() {
            plot.kids.insert(at + i, Node::El(ax));
        }
        return Some(());
    }
    let switch = (from == ChartType::Scatter) != (to == ChartType::Scatter);
    let turn = horizontal(from) != horizontal(to);
    for ax in plot.els_mut().filter(|e| ns.is_any(e, &AXES)) {
        let is_x = match x {
            Some(x) => ns.val_of(ax, "axId").is_some_and(|id| id.trim() == x),
            None => ns.is_any(ax, &["catAx", "dateAx"]),
        };
        if switch {
            *ax = switch_axis(ax, ns, to, is_x);
        }
        if turn {
            let pos = match (is_x, horizontal(to)) {
                (true, true) | (false, false) => "l",
                (true, false) | (false, true) => "b",
            };
            ns.set_val(ax, "axPos", pos, &["axId", "scaling", "delete"]);
        }
    }
    Some(())
}

/// An axis for a chart that now is (`to` scatter) or no longer is a scatter chart.
fn switch_axis(ax: &RawEl, ns: &Ns, to: ChartType, is_x: bool) -> RawEl {
    let between = if to == ChartType::Scatter { "midCat" } else { "between" };
    if to == ChartType::Scatter && ns.is_any(ax, &["catAx", "dateAx"]) {
        return convert_axis(ax, ns, "valAx", vec![ns.v("crossBetween", between)]);
    }
    if to != ChartType::Scatter && is_x && ns.is(ax, "valAx") {
        return convert_axis(ax, ns, "catAx", category_tail(ns));
    }
    let mut ax = ax.clone();
    if ns.is(&ax, "valAx") {
        ns.set_val(&mut ax, "crossBetween", between, &AX_SHARED);
    }
    ax
}

/// Axis `ax` as an axis element `local`: what every axis has, then `tail`.
fn convert_axis(ax: &RawEl, ns: &Ns, local: &str, tail: Vec<RawEl>) -> RawEl {
    let mut kids: Vec<RawEl> = ax.els().filter(|e| ns.is_any(e, &AX_SHARED)).cloned().collect();
    kids.extend(tail);
    let mut e = ns.el(local, kids);
    e.attrs.clone_from(&ax.attrs);
    e
}

fn category_tail(ns: &Ns) -> Vec<RawEl> {
    vec![ns.v("auto", "1"), ns.v("lblAlgn", "ctr"), ns.v("lblOffset", "100"), ns.v("noMultiLvlLbl", "0")]
}

/// The axes a chart of type `to` that had none gets (those [`crate::chart_spec`] writes).
fn new_axes(ns: &Ns, to: ChartType) -> Vec<RawEl> {
    if to == ChartType::Scatter {
        let mid = || vec![ns.v("crossBetween", "midCat")];
        return vec![axis(ns, "valAx", CAT_AX, VAL_AX, "b", false, mid()), axis(ns, "valAx", VAL_AX, CAT_AX, "l", true, mid())];
    }
    let h = horizontal(to);
    vec![
        axis(ns, "catAx", CAT_AX, VAL_AX, if h { "l" } else { "b" }, false, category_tail(ns)),
        axis(ns, "valAx", VAL_AX, CAT_AX, if h { "b" } else { "l" }, true, vec![ns.v("crossBetween", "between")]),
    ]
}

fn axis(ns: &Ns, local: &str, id: &str, cross: &str, pos: &str, grid: bool, tail: Vec<RawEl>) -> RawEl {
    let mut kids = vec![ns.v("axId", id), ns.el("scaling", vec![ns.v("orientation", "minMax")]), ns.v("delete", "0"), ns.v("axPos", pos)];
    if grid {
        kids.push(ns.el("majorGridlines", Vec::new()));
    }
    kids.extend([
        ns.v("majorTickMark", "none"),
        ns.v("minorTickMark", "none"),
        ns.v("tickLblPos", "nextTo"),
        ns.v("crossAx", cross),
        ns.v("crosses", "autoZero"),
    ]);
    kids.extend(tail);
    ns.el(local, kids)
}

// ---- data -------------------------------------------------------------------------------------

/// The series of chart type element `ty` (series as in `from`) with `to`'s series and categories.
fn set_data(ty: &mut RawEl, ns: &Ns, from: &ChartSpec, to: &ChartSpec, edits: &mut Vec<CellEdit>) -> Option<()> {
    let have = ty.els().filter(|e| ns.is(e, "ser")).count();
    if have != from.series.len() {
        return None;
    }
    let want = to.series.len();
    if want < have {
        let mut n = 0usize;
        ty.kids.retain(|k| match k {
            Node::El(e) if ns.is(e, "ser") => {
                n += 1;
                n <= want
            }
            _ => true,
        });
    } else if want > have {
        add_series(ty, ns, want - have)?;
    }
    let cats = (from.categories != to.categories).then_some(to.categories.as_slice());
    for (i, s) in ty.els_mut().filter(|e| ns.is(e, "ser")).enumerate() {
        set_series(s, ns, to.kind, from.series.get(i), to.series.get(i)?, cats, edits)?;
    }
    Some(())
}

/// Add `n` series after the last, each on the cells next to the one before it (the next column
/// when the series run down columns, else the next row), drawn in the colours of their place.
fn add_series(ty: &mut RawEl, ns: &Ns, n: usize) -> Option<()> {
    let last = ty.els().filter(|e| ns.is(e, "ser")).last()?.clone();
    let max = |local: &str| -> u64 {
        ty.els().filter(|e| ns.is(e, "ser")).filter_map(|s| ns.val_of(s, local)?.trim().parse::<u64>().ok()).max().unwrap_or(0)
    };
    let (idx, order) = (max("idx"), max("order"));
    let at = ty.kids.iter().rposition(|k| matches!(k, Node::El(e) if ns.is(e, "ser")))? + 1;
    for k in 1..=n {
        let k64 = u64::try_from(k).ok()?;
        let s = added_series(&last, ns, i64::try_from(k).ok()?, idx.checked_add(k64)?, order.checked_add(k64)?)?;
        ty.kids.insert(at + k - 1, Node::El(s));
    }
    Some(())
}

fn added_series(last: &RawEl, ns: &Ns, k: i64, idx: u64, order: u64) -> Option<RawEl> {
    let mut s = last.clone();
    ns.remove(&mut s, &["spPr", "dPt", "trendline", "errBars", "extLst", "explosion", "pictureOptions"]);
    if let Some(m) = ns.get_mut(&mut s, "marker") {
        ns.remove(m, &["spPr"]);
    }
    if let Some(d) = ns.get_mut(&mut s, "dLbls") {
        ns.remove(d, &["dLbl"]);
    }
    ns.set_val(&mut s, "idx", &idx.to_string(), &[]);
    ns.set_val(&mut s, "order", &order.to_string(), &["idx"]);
    let columns = in_columns(&s, ns);
    for local in ["tx", "val", "yVal"] {
        if let Some(d) = ns.get_mut(&mut s, local) {
            for r in d.els_mut().filter(|e| ns.is_any(e, &["strRef", "numRef"])) {
                if let Some(f) = ns.get_mut(r, "f").filter(|f| !f.text().trim().is_empty()) {
                    let moved = parse_range(&f.text())?.shifted(k, columns)?;
                    f.set_text(&moved.formula());
                }
            }
        }
    }
    Some(s)
}

/// The range data source `local` of series `s` refers to, when it has one.
fn source_range(s: &RawEl, ns: &Ns, local: &str) -> Option<Range> {
    let d = ns.get(s, local)?;
    let r = d.els().find(|e| ns.is_any(e, &["strRef", "numRef"]))?;
    parse_range(&ns.get(r, "f")?.text())
}

/// Whether series `s` runs down a column (its values', else its categories', range does).
fn in_columns(s: &RawEl, ns: &Ns) -> bool {
    let range = |l: &str| source_range(s, ns, l).filter(|r| r.len() > 1);
    range("val").or_else(|| range("yVal")).or_else(|| range("cat")).or_else(|| range("xVal")).is_none_or(|r| r.vertical())
}

/// Series `s` (as `old` in its part's model; `None` for one just added) with `new`'s name and
/// values, and categories `cats` if they changed.
fn set_series(
    s: &mut RawEl,
    ns: &Ns,
    kind: ChartType,
    old: Option<&ChartSeries>,
    new: &ChartSeries,
    cats: Option<&[String]>,
    edits: &mut Vec<CellEdit>,
) -> Option<()> {
    let (cat, val) = data_names(kind);
    let vertical = in_columns(s, ns);
    if old.map(|o| &o.name) != Some(&new.name) {
        set_name(s, ns, &new.name, edits)?;
    }
    if old.map(|o| &o.values) != Some(&new.values) {
        let items: Vec<String> = new.values.iter().map(|v| v.map(num).unwrap_or_default()).collect();
        set_source(s, ns, val, &Source { items: &items, numeric: true, vertical }, edits)?;
    }
    if let Some(cats) = cats {
        let numbers = cats.iter().all(|c| c.is_empty() || c.trim().parse::<f64>().is_ok_and(f64::is_finite));
        let numeric = numbers
            && match ns.get(s, cat) {
                Some(d) => d.els().any(|e| ns.is_any(e, &["numRef", "numLit"])),
                None => kind == ChartType::Scatter,
            };
        set_source(s, ns, cat, &Source { items: cats, numeric, vertical }, edits)?;
    }
    Some(())
}

fn set_name(s: &mut RawEl, ns: &Ns, name: &str, edits: &mut Vec<CellEdit>) -> Option<()> {
    let Some(tx) = ns.get_mut(s, "tx") else {
        if !name.is_empty() {
            s.insert_after(ns.el("tx", vec![text_el(&ns.c("v"), name)]), &["idx", "order"]);
        }
        return Some(());
    };
    match ns.get_mut(tx, "strRef") {
        Some(r) => set_ref(r, ns, &Source { items: &[name.to_string()], numeric: false, vertical: true }, edits),
        None => {
            tx.kids = vec![Node::El(text_el(&ns.c("v"), name))];
            Some(())
        }
    }
}

/// The points a data source gets.
struct Source<'a> {
    /// The points as text (empty: a gap).
    items: &'a [String],
    /// Numbers (`c:numRef`, `c:numLit`), else text.
    numeric: bool,
    /// For a range that is one cell long: whether it grows down (else across).
    vertical: bool,
}

/// Data source `local` (`c:cat`, `c:val`, ...) of series `s` holding `src`'s points: the range it
/// refers to resized from its start, the cells set and the cache rebuilt; a literal rebuilt.
fn set_source(s: &mut RawEl, ns: &Ns, local: &str, src: &Source, edits: &mut Vec<CellEdit>) -> Option<()> {
    let Some(d) = ns.get_mut(s, local) else {
        if src.items.is_empty() {
            return Some(());
        }
        let lit = cache(ns, if src.numeric { "numLit" } else { "strLit" }, None, src.items);
        let before: &[&str] =
            if matches!(local, "cat" | "xVal") { &["val", "yVal", "smooth", "shape", "extLst"] } else { &["smooth", "shape", "extLst"] };
        s.insert_before(ns.el(local, vec![lit]), before);
        return Some(());
    };
    if let Some(r) = d.els_mut().find(|e| ns.is_any(e, &["strRef", "numRef"])) {
        r.name = ns.c(if src.numeric { "numRef" } else { "strRef" });
        return set_ref(r, ns, src, edits);
    }
    let fmt = d.els().find(|e| ns.is(e, "numLit")).and_then(|l| format_code(l, ns));
    d.kids = vec![Node::El(cache(ns, if src.numeric { "numLit" } else { "strLit" }, fmt, src.items))];
    Some(())
}

/// Reference `r` (`c:strRef` / `c:numRef`, already named for `src`) pointing at as many cells as
/// `src` has points, from where it starts; those cells set; its cache rebuilt.
fn set_ref(r: &mut RawEl, ns: &Ns, src: &Source, edits: &mut Vec<CellEdit>) -> Option<()> {
    let f = ns.get(r, "f").map(|f| f.text()).filter(|f| !f.trim().is_empty());
    if let Some(f) = f {
        let range = parse_range(&f)?.resized(src.items.len(), src.vertical)?;
        ns.get_mut(r, "f")?.set_text(&range.formula());
        for ((col, row), t) in range.cells().into_iter().zip(src.items) {
            edits.push(CellEdit { sheet: range.sheet.clone(), col, row, value: cell_value(t, src.numeric) });
        }
    }
    let fmt = ns.get(r, "numCache").and_then(|c| format_code(c, ns)).filter(|_| src.numeric);
    ns.remove(r, &["numCache", "strCache"]);
    r.insert_after(cache(ns, if src.numeric { "numCache" } else { "strCache" }, fmt, src.items), &["f"]);
    Some(())
}

fn cell_value(t: &str, numeric: bool) -> CellValue {
    if t.is_empty() {
        return CellValue::Empty;
    }
    match t.trim().parse::<f64>().ok().filter(|v| numeric && v.is_finite()) {
        Some(v) => CellValue::Num(v),
        None => CellValue::Text(t.to_string()),
    }
}

fn format_code(cache: &RawEl, ns: &Ns) -> Option<RawEl> {
    ns.get(cache, "formatCode").cloned()
}

/// A cache or literal (`numCache`, `strLit`, ...) of `items`, numbers in format `fmt`
/// (`General` when `None`).
fn cache(ns: &Ns, local: &str, fmt: Option<RawEl>, items: &[String]) -> RawEl {
    let mut kids = Vec::with_capacity(items.len() + 2);
    if local.starts_with("num") {
        kids.push(fmt.unwrap_or_else(|| text_el(&ns.c("formatCode"), "General")));
    }
    kids.push(ns.v("ptCount", &items.len().to_string()));
    for (i, t) in items.iter().enumerate().filter(|(_, t)| !t.is_empty()) {
        let mut pt = ns.el("pt", vec![text_el(&ns.c("v"), t)]);
        pt.set_attr("idx", &i.to_string());
        kids.push(pt);
    }
    ns.el(local, kids)
}

// ---- title, legend, labels --------------------------------------------------------------------

fn set_title(ch: &mut RawEl, ns: &Ns, title: Option<&str>) -> Option<()> {
    let Some(t) = title else {
        ns.remove(ch, &["title"]);
        ns.set_val(ch, "autoTitleDeleted", "1", &[]);
        return Some(());
    };
    if ns.a.is_none() {
        return None;
    }
    match ns.get_mut(ch, "title") {
        Some(el) => {
            let rich = ns.get(el, "tx").is_some_and(|tx| ns.get(tx, "rich").is_some());
            if rich {
                let r = ns.get_mut(ns.get_mut(el, "tx")?, "rich")?;
                set_rich_text(r, ns, t);
            } else {
                ns.remove(el, &["tx"]);
                el.insert_after(rich_tx(ns, t), &[]);
            }
        }
        None => {
            let el = ns.el("title", vec![rich_tx(ns, t), ns.v("overlay", "0")]);
            ch.insert_after(el, &[]);
        }
    }
    if ns.get(ch, "autoTitleDeleted").is_some() {
        ns.set_val(ch, "autoTitleDeleted", "0", &["title"]);
    }
    Some(())
}

fn run(ns: &Ns, t: &str) -> RawEl {
    let mut r = RawEl::new(&ns.a("r"));
    r.kids.push(Node::El(text_el(&ns.a("t"), t)));
    r
}

fn rich_tx(ns: &Ns, t: &str) -> RawEl {
    let mut p = RawEl::new(&ns.a("p"));
    p.kids.push(Node::El(run(ns, t)));
    let mut rich = RawEl::new(&ns.c("rich"));
    rich.kids = [RawEl::new(&ns.a("bodyPr")), RawEl::new(&ns.a("lstStyle")), p].into_iter().map(Node::El).collect();
    let mut tx = RawEl::new(&ns.c("tx"));
    tx.kids.push(Node::El(rich));
    tx
}

/// Rich text `rich` holding `t`: its first paragraph's first run (and its formatting) holds the
/// text, the other runs, fields, breaks and paragraphs go.
fn set_rich_text(rich: &mut RawEl, ns: &Ns, t: &str) {
    let (p, r, f, br, tt) = (ns.a("p"), ns.a("r"), ns.a("fld"), ns.a("br"), ns.a("t"));
    let mut seen = false;
    rich.kids.retain(|k| match k {
        Node::El(e) if e.name == p => !std::mem::replace(&mut seen, true),
        _ => true,
    });
    let Some(para) = rich.child_mut(&p) else {
        let mut para = RawEl::new(&p);
        para.kids.push(Node::El(run(ns, t)));
        rich.kids.push(Node::El(para));
        return;
    };
    let mut seen = false;
    para.kids.retain(|k| match k {
        Node::El(e) if e.name == r => !std::mem::replace(&mut seen, true),
        Node::El(e) => e.name != f && e.name != br,
        _ => true,
    });
    match para.child_mut(&r) {
        Some(run_el) => match run_el.child_mut(&tt) {
            Some(text) => text.set_text(t),
            None => run_el.kids.push(Node::El(text_el(&tt, t))),
        },
        None => para.insert_before(run(ns, t), &["endParaRPr"]),
    }
}

fn set_legend(ch: &mut RawEl, ns: &Ns, pos: Option<LegendPos>) {
    let Some(pos) = pos else {
        ns.remove(ch, &["legend"]);
        return;
    };
    let code = match pos {
        LegendPos::Right => "r",
        LegendPos::Left => "l",
        LegendPos::Top => "t",
        LegendPos::Bottom => "b",
    };
    match ns.get_mut(ch, "legend") {
        Some(l) => {
            ns.set_val(l, "legendPos", code, &[]);
            // A legend placed by hand would stay where it was.
            ns.remove(l, &["layout"]);
        }
        None => ch.insert_after(ns.el("legend", vec![ns.v("legendPos", code), ns.v("overlay", "0")]), &["plotArea"]),
    }
}

/// Chart type element `ty` with every series showing its values (`show`), or none.
fn set_labels(ty: &mut RawEl, ns: &Ns, show: bool) {
    if show && ns.get(ty, "dLbls").is_none() {
        ty.insert_after(ns.el("dLbls", Vec::new()), &["ser"]);
    }
    if let Some(d) = ns.get_mut(ty, "dLbls") {
        show_values(d, ns, show);
    }
    for s in ty.els_mut().filter(|e| ns.is(e, "ser")) {
        let deleted = ns.get(s, "dLbls").map(|d| on(ns.get(d, "delete")) == Some(true));
        match deleted {
            // The series' labels were turned off: let the chart's show.
            Some(true) if show => ns.remove(s, &["dLbls"]),
            Some(false) => {
                if let Some(d) = ns.get_mut(s, "dLbls") {
                    show_values(d, ns, show);
                }
            }
            Some(true) | None => {}
        }
    }
}

/// Data labels `d` with every `show*` flag there (in order) and values shown or not.
fn show_values(d: &mut RawEl, ns: &Ns, show: bool) {
    ns.remove(d, &["delete"]);
    for (i, name) in SHOW.iter().enumerate() {
        if ns.get(d, name).is_none() {
            let after: Vec<&str> = BEFORE_SHOW.iter().chain(SHOW.iter().take(i)).copied().collect();
            d.insert_after(ns.v(name, "0"), &after);
        }
    }
    ns.set_val(d, "showVal", if show { "1" } else { "0" }, &[]);
}
