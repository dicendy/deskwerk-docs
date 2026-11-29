//! Charts Word made, edited where they are: the chart commands change a Word chart's own chart
//! part (ECMA-376 Part 1 §21.2) and the workbook embedded with it, so everything Deskwerk Docs
//! doesn't model (colours, fonts, layout, axis settings, styles, the rest of the workbook) stays
//! as Word wrote it.
//!
//! [`word_spec`] reads the model ([`ChartSpec`]) a chart part holds, when the model can say what
//! the chart shows: one chart type the model has, every series on the same categories, data that
//! is literal or a plain range of the chart's own workbook. The chart keeps both its markup as
//! read and that model; [`edit`] compares the model with the part's own and makes only the
//! differences in a copy of the part (and of the workbook): a chart nobody changed is written
//! back byte for byte.

mod book;
mod patch;
mod raw;
mod read;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::Arc;

use deskwerk_docs_doc::chart::ChartSpec;
use deskwerk_docs_doc::graphic::{Embedded, GraphicItem};
use deskwerk_docs_doc::props::Rgb;

pub(crate) use self::read::word_spec;
use crate::chart_spec::num;
use crate::package::{EMBEDDED_PARTS, EmbeddedManifest, rel_is, rt};
use crate::xml;

/// Relationship from a chart part to its embedded workbook.
pub(crate) const REL_PACKAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package";

/// What saving a Word chart with a model writes.
#[derive(Debug, PartialEq)]
pub(crate) enum Edit {
    /// The model is the part's own: the parts as read.
    Unchanged,
    /// The chart part with the model's changes made, and the workbook with the cells they
    /// change (`None`: the workbook as read, when there's none, nothing in it changes, or it
    /// can't be changed: the chart then shows the new data from its own copy of it).
    Changed { chart: Vec<u8>, book: Option<Vec<u8>> },
    /// The changes can't be made in this part: the chart is written from its model.
    Failed,
}

/// The chart part `chart` (with its workbook `book`) changed to show `to`. With `with_book`
/// false the workbook isn't changed (to draw the chart, which shows its own copy of the data).
pub(crate) fn edit(chart: &[u8], book: Option<&[u8]>, to: &ChartSpec, with_book: bool) -> Edit {
    let Some(from) = word_spec(chart, book) else { return Edit::Failed };
    let to = to.clone().sanitized();
    if from == to {
        return Edit::Unchanged;
    }
    patch::patch(chart, book, &from, &to, with_book).unwrap_or(Edit::Failed)
}

/// Where a Word chart kept as read has its parts: the chart part, and its workbook if it has one
/// in the package.
pub(crate) struct WordChart {
    pub chart: String,
    pub book: Option<String>,
}

/// The parts of the Word chart `src` is (the markup of a chart read from a Word file), from the
/// kept parts' `manifest`. `None` for anything else.
pub(crate) fn word_chart(src: &Embedded, manifest: &EmbeddedManifest) -> Option<WordChart> {
    if src.is_odf_object() {
        return None;
    }
    let mut charts = src.refs.iter().filter(|r| !r.external && rel_is(&r.kind, rt::CHART));
    let (Some(chart), None) = (charts.next(), charts.next()) else { return None };
    let book =
        manifest.parts.get(&chart.target).and_then(|p| p.rels.iter().find(|r| !r.external && rel_is(&r.kind, REL_PACKAGE))).map(|r| r.target.clone());
    Some(WordChart { chart: chart.target.clone(), book })
}

/// What the Word chart `src` (its parts in `parts`, a document's kept parts) draws as with model
/// `spec`, `w` × `h` points in the colours of `theme`: the chart as read with `spec`'s changes
/// made. `None` when `src` isn't a Word chart whose parts are kept.
pub fn kept_chart_items(
    parts: &BTreeMap<String, Arc<Vec<u8>>>,
    src: &Embedded,
    spec: &ChartSpec,
    theme: &[Rgb],
    w: f32,
    h: f32,
) -> Option<Vec<GraphicItem>> {
    let manifest = EmbeddedManifest::parse(parts.get(EMBEDDED_PARTS)?);
    let wc = word_chart(src, &manifest)?;
    let chart = parts.get(&wc.chart)?;
    let book = wc.book.as_ref().and_then(|b| parts.get(b)).map(|b| b.as_slice());
    let changed = match edit(chart, book, spec, false) {
        Edit::Unchanged => None,
        Edit::Changed { chart, .. } => Some(chart),
        // Saving writes it from its model: draw that.
        Edit::Failed => return Some(crate::chart_spec::chart_items(spec, theme, w, h)),
    };
    let space = xml::parse(changed.as_deref().unwrap_or(chart)).ok()?;
    Some(crate::read::chart::chart_items(&space, theme, w, h))
}

/// `val="1"` / `"true"` (an `xsd:boolean`).
fn truthy(v: &str) -> bool {
    matches!(v.trim(), "1" | "true")
}
