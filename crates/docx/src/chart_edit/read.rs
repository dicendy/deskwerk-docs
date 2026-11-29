//! The model a Word chart part holds, when the model can say what the chart shows.

use deskwerk_docs_doc::chart::{ChartSeries, ChartSpec, ChartType, LegendPos, MAX_CELLS, MAX_POINTS, MAX_SERIES};

use super::book::{Book, parse_range};
use super::truthy;
use crate::xml::{self, El};

/// The model of chart part `chart` (`book`: the workbook embedded with it), sanitized. `None`
/// when the model can't hold what the chart shows: another chart type or more than one (a combo
/// chart), a 3-D or 100% stacked chart, series on categories of their own, multi-level
/// categories, data from a formula other than one range of the chart's own workbook, or more
/// than the chart limits.
pub(crate) fn word_spec(chart: &[u8], book: Option<&[u8]>) -> Option<ChartSpec> {
    let space = xml::parse(chart).ok()?;
    if space.name != "c:chartSpace" {
        return None;
    }
    let chart = space.child("c:chart")?;
    let plot = chart.child("c:plotArea")?;
    let mut types = plot.els().filter(|e| e.name.starts_with("c:") && e.name.ends_with("Chart"));
    let (Some(ty), None) = (types.next(), types.next()) else { return None };
    let kind = kind_of(ty)?;
    let (cat, val) = if kind == ChartType::Scatter { ("c:xVal", "c:yVal") } else { ("c:cat", "c:val") };
    let sers: Vec<&El> = ty.children("c:ser").take(MAX_SERIES + 1).collect();
    if sers.is_empty() || sers.len() > MAX_SERIES {
        return None;
    }
    let mut cells = Cells { bytes: book, book: None };
    let mut categories: Option<Vec<String>> = None;
    let mut series = Vec::with_capacity(sers.len());
    let mut total = 0usize;
    for s in &sers {
        let own = s.child(cat).map_or(Some(Vec::new()), |c| data(c, &mut cells))?;
        // Every series shows the model's one set of categories.
        match &categories {
            Some(c) if *c != own => return None,
            Some(_) => {}
            None => categories = Some(own),
        }
        let values = s.child(val).map_or(Some(Vec::new()), |v| data(v, &mut cells))?;
        total = total.saturating_add(values.len().max(categories.as_ref().map_or(0, Vec::len)));
        if total > MAX_CELLS {
            return None;
        }
        let name = s.child("c:tx").map_or(Some(String::new()), |t| name_of(t, &mut cells))?;
        series.push(ChartSeries { name, values: values.iter().map(|v| v.trim().parse::<f64>().ok().filter(|v| v.is_finite())).collect() });
    }
    let title = title_of(chart, &series);
    let legend = chart.child("c:legend").map(legend_pos);
    let data_labels = labels_on(ty, &sers);
    Some(ChartSpec { kind, categories: categories.unwrap_or_default(), series, title, legend, data_labels }.sanitized())
}

/// The model's chart type for a chart type element, when it has one.
fn kind_of(ty: &El) -> Option<ChartType> {
    let grouping = ty.child_val("c:grouping").map(str::trim);
    match ty.name.as_str() {
        "c:barChart" => {
            let bar = ty.child_val("c:barDir").map(str::trim) == Some("bar");
            match grouping {
                None | Some("clustered" | "standard") => Some(if bar { ChartType::Bar } else { ChartType::Column }),
                Some("stacked") => Some(if bar { ChartType::BarStacked } else { ChartType::ColumnStacked }),
                _ => None,
            }
        }
        "c:lineChart" if matches!(grouping, None | Some("standard")) => Some(ChartType::Line),
        "c:areaChart" if matches!(grouping, None | Some("standard")) => Some(ChartType::Area),
        "c:pieChart" => Some(ChartType::Pie),
        "c:doughnutChart" => Some(ChartType::Doughnut),
        "c:scatterChart" => Some(ChartType::Scatter),
        _ => None,
    }
}

/// The cells of the chart's workbook, opened the first time a range without a cache needs them.
pub(super) struct Cells<'a> {
    pub bytes: Option<&'a [u8]>,
    pub book: Option<Option<Book>>,
}

impl Cells<'_> {
    /// The values of the range formula `f` names.
    fn values(&mut self, f: &str) -> Option<Vec<String>> {
        let r = parse_range(f)?;
        if r.len() > MAX_POINTS {
            return None;
        }
        let bytes = self.bytes;
        let book = self.book.get_or_insert_with(|| bytes.and_then(Book::open)).as_ref()?;
        book.values(&r.sheet, &r.cells())
    }
}

/// The points of a data source (`c:cat`, `c:val`, `c:xVal`, `c:yVal`, `c:tx`) as texts: its cache
/// or literal, else the cells its range names. `None` for data the model can't follow.
pub(super) fn data(el: &El, cells: &mut Cells) -> Option<Vec<String>> {
    for c in el.els() {
        match c.name.as_str() {
            "c:strRef" | "c:numRef" => {
                let f = c.child("c:f").map(|f| f.text());
                let f = f.as_deref().map(str::trim).filter(|f| !f.is_empty());
                if let Some(f) = f {
                    parse_range(f)?;
                }
                let cache = c.child(if c.name == "c:strRef" { "c:strCache" } else { "c:numCache" });
                return match (cache, f) {
                    (Some(cache), _) => points(cache),
                    (None, Some(f)) => cells.values(f),
                    (None, None) => Some(Vec::new()),
                };
            }
            "c:strLit" | "c:numLit" => return points(c),
            "c:multiLvlStrRef" => return None,
            _ => {}
        }
    }
    Some(Vec::new())
}

/// A cache's or literal's points by index, `ptCount` long.
fn points(cache: &El) -> Option<Vec<String>> {
    let n: usize = cache.child_val("c:ptCount").map_or(Some(0), |v| v.trim().parse().ok())?;
    if n > MAX_POINTS {
        return None;
    }
    let mut out = vec![String::new(); n];
    for p in cache.children("c:pt") {
        let i: usize = p.attr("idx")?.trim().parse().ok()?;
        *out.get_mut(i)? = p.child("c:v").map(|v| v.text()).unwrap_or_default();
    }
    Some(out)
}

/// A series name (`c:tx`): one cell, or text.
fn name_of(tx: &El, cells: &mut Cells) -> Option<String> {
    let Some(r) = tx.child("c:strRef") else { return Some(tx.child("c:v").map(|v| v.text()).unwrap_or_default()) };
    if let Some(f) = r.child("c:f").map(|f| f.text()).filter(|f| !f.trim().is_empty()) {
        // A name made of several cells (Word joins them) can't be one name to edit.
        if parse_range(&f)?.len() != 1 {
            return None;
        }
    }
    Some(data(tx, cells)?.into_iter().next().unwrap_or_default())
}

/// The title's text (paragraphs joined by spaces). A title without text of its own shows the
/// name of a chart's one series, else "Chart Title", as Word does.
fn title_of(chart: &El, series: &[ChartSeries]) -> Option<String> {
    let t = chart.child("c:title")?;
    let Some(tx) = t.child("c:tx") else {
        return Some(match series {
            [one] if !one.name.trim().is_empty() => one.name.clone(),
            _ => "Chart Title".to_string(),
        });
    };
    Some(match tx.child("c:rich") {
        Some(rich) => rich.children("a:p").map(paragraph_text).collect::<Vec<_>>().join(" "),
        None => tx.find("c:v").map(|v| v.text()).unwrap_or_default(),
    })
}

fn paragraph_text(p: &El) -> String {
    p.els()
        .filter_map(|e| match e.name.as_str() {
            "a:r" | "a:fld" => e.child("a:t").map(|t| t.text()),
            "a:br" => Some(" ".to_string()),
            _ => None,
        })
        .collect()
}

fn legend_pos(l: &El) -> LegendPos {
    match l.child_val("c:legendPos").map(str::trim) {
        Some("l") => LegendPos::Left,
        Some("t") => LegendPos::Top,
        Some("b") => LegendPos::Bottom,
        _ => LegendPos::Right,
    }
}

/// An `xsd:boolean` element's value (`None` when the element isn't there; `true` without `val`).
pub(super) fn flag(e: Option<&El>) -> Option<bool> {
    e.map(|e| e.attr("val").is_none_or(truthy))
}

/// Whether every series shows its values: its own data labels say so, or (when it has none)
/// the chart type's do.
fn labels_on(ty: &El, sers: &[&El]) -> bool {
    let shows = |d: Option<&El>| -> Option<bool> {
        let d = d?;
        if flag(d.child("c:delete")) == Some(true) {
            return Some(false);
        }
        flag(d.child("c:showVal"))
    };
    let all = shows(ty.child("c:dLbls"));
    sers.iter().all(|s| shows(s.child("c:dLbls")).or(all).unwrap_or(false))
}
