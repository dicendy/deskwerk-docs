//! Word charts edited in place: hand-written chart parts and workbooks from ECMA-376 Part 1
//! §21.2 (charts) and §18 (SpreadsheetML).

use std::io::Write;

use deskwerk_docs_doc::chart::{ChartSeries, ChartSpec, ChartType, LegendPos};

use super::book::{Book, parse_cell};
use super::{Edit, edit, word_spec};

const NS: &str = r#"xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const SML: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main""#;
const PKG_RELS: &str = r#"xmlns="http://schemas.openxmlformats.org/package/2006/relationships""#;
const RT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

const CATS: &str = r##"<c:strRef><c:f>Sheet1!$A$2:$A$4</c:f><c:strCache><c:ptCount val="3"/><c:pt idx="0"><c:v>North</c:v></c:pt><c:pt idx="1"><c:v>South</c:v></c:pt><c:pt idx="2"><c:v>East</c:v></c:pt></c:strCache></c:strRef>"##;

/// A series as Word writes one: name and values from column `col`, its own colour and id.
fn ser(i: usize, col: char, name: &str, vals: [f64; 3]) -> String {
    let pts: String = vals.iter().enumerate().map(|(j, v)| format!(r#"<c:pt idx="{j}"><c:v>{v}</c:v></c:pt>"#)).collect();
    let n = i + 1;
    format!(
        r##"<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx><c:strRef><c:f>Sheet1!${col}$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{name}</c:v></c:pt></c:strCache></c:strRef></c:tx><c:spPr><a:solidFill><a:schemeClr val="accent{n}"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr><c:invertIfNegative val="0"/><c:cat>{CATS}</c:cat><c:val><c:numRef><c:f>Sheet1!${col}$2:${col}$4</c:f><c:numCache><c:formatCode>#,##0.0</c:formatCode><c:ptCount val="3"/>{pts}</c:numCache></c:numRef></c:val><c:extLst><c:ext uri="{{C3380CC4-5D6E-409C-BE32-E72D297353CC}}" xmlns:c16="http://schemas.microsoft.com/office/drawing/2014/chart"><c16:uniqueId val="{{0000000{i}-AAAA}}"/></c:ext></c:extLst></c:ser>"##
    )
}

fn two_series() -> String {
    format!("{}{}", ser(0, 'B', "Sales", [4.3, 2.5, 3.5]), ser(1, 'C', "Costs", [2.0, 1.0, 3.0]))
}

fn bar(sers: &str) -> String {
    format!(
        r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>{sers}<c:dLbls><c:showLegendKey val="0"/><c:showVal val="0"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="0"/><c:showBubbleSize val="0"/></c:dLbls><c:gapWidth val="219"/><c:overlap val="-27"/><c:axId val="10"/><c:axId val="20"/></c:barChart>"#
    )
}

const AXES: &str = r##"<c:catAx><c:axId val="10"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="20"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/><c:noMultiLvlLbl val="0"/></c:catAx><c:valAx><c:axId val="20"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines/><c:numFmt formatCode="#,##0.0" sourceLinked="1"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="10"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx>"##;

/// A chart part as Word saves one around chart type markup `plot` (and the axes `axes`).
fn chart_with(plot: &str, axes: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n{}",
        format_args!(
            r#"<c:chartSpace {NS}><c:date1904 val="0"/><c:lang val="en-US"/><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="c14" xmlns:c14="http://schemas.microsoft.com/office/drawing/2007/8/2/chart"><c14:style val="102"/></mc:Choice><mc:Fallback><c:style val="2"/></mc:Fallback></mc:AlternateContent><c:chart><c:title><c:tx><c:rich><a:bodyPr rot="0"/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1400"/></a:pPr><a:r><a:rPr lang="en-US" b="1"/><a:t>Sales by region</a:t></a:r></a:p></c:rich></c:tx><c:overlay val="0"/></c:title><c:autoTitleDeleted val="0"/><c:plotArea><c:layout/>{plot}{axes}<c:spPr><a:noFill/></c:spPr></c:plotArea><c:legend><c:legendPos val="r"/><c:layout><c:manualLayout><c:xMode val="edge"/><c:yMode val="edge"/><c:x val="0.8"/><c:y val="0.4"/></c:manualLayout></c:layout><c:overlay val="0"/></c:legend><c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart><c:externalData r:id="rId3"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#
        )
    )
}

fn chart() -> String {
    chart_with(&bar(&two_series()), AXES)
}

fn zip(entries: &[(&str, String)]) -> Vec<u8> {
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opts = zip::write::SimpleFileOptions::default();
    for (name, body) in entries {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(body.as_bytes()).unwrap();
    }
    zw.finish().unwrap().into_inner()
}

/// The chart's workbook: names in row 1, regions in column A, values in B and C (`C4` a formula,
/// listed in the calculation chain); `b2` is cell B2's markup.
fn book_with(b2: &str) -> Vec<u8> {
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/><Override PartName="/xl/calcChain.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml"/></Types>"#;
    let sheet = format!(
        r#"<worksheet {SML}><dimension ref="A1:C4"/><sheetData><row r="1" spans="1:3"><c r="B1" t="s"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row><row r="2" spans="1:3"><c r="A2" t="s"><v>2</v></c>{b2}<c r="C2"><v>2</v></c></row><row r="3" spans="1:3"><c r="A3" t="s"><v>3</v></c><c r="B3"><v>2.5</v></c><c r="C3"><v>1</v></c></row><row r="4" spans="1:3"><c r="A4" t="s"><v>4</v></c><c r="B4"><v>3.5</v></c><c r="C4"><f>C2+C3</f><v>3</v></c></row></sheetData></worksheet>"#
    );
    zip(&[
        ("[Content_Types].xml", types.to_string()),
        (
            "_rels/.rels",
            format!(r#"<Relationships {PKG_RELS}><Relationship Id="rId1" Type="{RT}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#),
        ),
        ("xl/workbook.xml", format!(r#"<workbook {SML} xmlns:r="{RT}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#)),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships {PKG_RELS}><Relationship Id="rId1" Type="{RT}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{RT}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId3" Type="{RT}/calcChain" Target="calcChain.xml"/></Relationships>"#
            ),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
        (
            "xl/sharedStrings.xml",
            format!(
                r#"<sst {SML} count="5" uniqueCount="5"><si><t>Sales</t></si><si><t>Costs</t></si><si><t>North</t></si><si><t>South</t></si><si><t>East</t></si></sst>"#
            ),
        ),
        ("xl/calcChain.xml", format!(r#"<calcChain {SML}><c r="C4" i="1"/></calcChain>"#)),
    ])
}

fn book() -> Vec<u8> {
    book_with(r#"<c r="B2"><v>4.3</v></c>"#)
}

fn spec() -> ChartSpec {
    word_spec(chart().as_bytes(), Some(&book())).unwrap()
}

/// The chart part (as text) and workbook `chart` changed to show `to`.
fn changed(chart: &str, book: Option<&[u8]>, to: &ChartSpec) -> (String, Option<Vec<u8>>) {
    match edit(chart.as_bytes(), book, to, true) {
        Edit::Changed { chart, book } => (String::from_utf8(chart).unwrap(), book),
        other => panic!("{other:?}"),
    }
}

/// The values of cells `refs` (`B2`) on the workbook's sheet.
fn cells(book: &[u8], refs: &[&str]) -> Vec<String> {
    let at: Vec<(u32, u32)> = refs.iter().map(|r| parse_cell(r).unwrap()).collect();
    Book::open(book).unwrap().values("Sheet1", &at).unwrap()
}

fn entry(book: &[u8], name: &str) -> Option<String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(book)).unwrap();
    let mut f = z.by_name(name).ok()?;
    let mut s = String::new();
    std::io::Read::read_to_string(&mut f, &mut s).unwrap();
    Some(s)
}

#[test]
fn a_word_chart_reads_as_the_model_and_an_unchanged_model_leaves_it_alone() {
    let s = spec();
    assert_eq!(s.kind, ChartType::Column);
    assert_eq!(s.categories, ["North", "South", "East"]);
    let names: Vec<&str> = s.series.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["Sales", "Costs"]);
    assert_eq!(s.series[0].values, [Some(4.3), Some(2.5), Some(3.5)]);
    assert_eq!(s.series[1].values, [Some(2.0), Some(1.0), Some(3.0)]);
    assert_eq!((s.title.as_deref(), s.legend, s.data_labels), (Some("Sales by region"), Some(LegendPos::Right), false));
    assert_eq!(edit(chart().as_bytes(), Some(&book()), &s, true), Edit::Unchanged);
    // Without caches the workbook's cells say the same.
    let bare = chart().split("<c:strCache>").map(|p| p.split_once("</c:strCache>").map_or(p, |(_, rest)| rest)).collect::<String>();
    let bare = bare.split("<c:numCache>").map(|p| p.split_once("</c:numCache>").map_or(p, |(_, rest)| rest)).collect::<String>();
    assert!(!bare.contains("Cache"), "{bare}");
    assert_eq!(word_spec(bare.as_bytes(), Some(&book())), Some(s));
}

#[test]
fn a_changed_value_changes_its_cache_and_cell_and_nothing_else() {
    let mut to = spec();
    to.series[0].values[1] = Some(9.25);
    let (out, book2) = changed(&chart(), Some(&book()), &to);
    assert_eq!(out, chart().replace(r#"<c:pt idx="1"><c:v>2.5</c:v></c:pt>"#, r#"<c:pt idx="1"><c:v>9.25</c:v></c:pt>"#));
    let book2 = book2.unwrap();
    assert_eq!(cells(&book2, &["B2", "B3", "B4", "C3", "A3"]), ["4.3", "9.25", "3.5", "1", "South"]);
    // No formula was replaced: the calculation chain stays.
    assert!(entry(&book2, "xl/calcChain.xml").is_some());
    assert_eq!(word_spec(out.as_bytes(), Some(&book2)), Some(to.clone()));
    // Without the workbook only the chart changes.
    assert!(matches!(edit(chart().as_bytes(), Some(&book()), &to, false), Edit::Changed { book: None, .. }));
}

#[test]
fn only_the_changed_point_differs() {
    let mut to = spec();
    to.series[1].values[0] = Some(7.0);
    let (out, _) = changed(&chart(), Some(&book()), &to);
    // Costs' first point; Sales' first point (4.3) is left alone.
    let want = chart().replacen(r#"<c:pt idx="0"><c:v>2</c:v></c:pt>"#, r#"<c:pt idx="0"><c:v>7</c:v></c:pt>"#, 1);
    assert_eq!(out, want);
}

#[test]
fn replacing_a_formula_drops_the_calculation_chain() {
    let mut to = spec();
    to.series[1].values[2] = Some(10.0);
    let (_, book2) = changed(&chart(), Some(&book()), &to);
    let book2 = book2.unwrap();
    assert_eq!(cells(&book2, &["C4"]), ["10"]);
    let sheet = entry(&book2, "xl/worksheets/sheet1.xml").unwrap();
    assert!(!sheet.contains("<f>"), "{sheet}");
    assert_eq!(entry(&book2, "xl/calcChain.xml"), None);
    assert!(!entry(&book2, "xl/_rels/workbook.xml.rels").unwrap().contains("calcChain"));
    assert!(!entry(&book2, "[Content_Types].xml").unwrap().contains("calcChain"));
}

#[test]
fn a_shared_formula_anchor_keeps_the_workbook_and_the_chart_still_changes() {
    let book = book_with(r#"<c r="B2"><f t="shared" ref="B2:B3" si="0">1+1</f><v>4.3</v></c>"#);
    let mut to = word_spec(chart().as_bytes(), Some(&book)).unwrap();
    to.series[0].values[0] = Some(1.0);
    let (out, book2) = changed(&chart(), Some(&book), &to);
    assert_eq!(book2, None);
    assert_eq!(word_spec(out.as_bytes(), None).map(|s| s.series[0].values[0]), Some(Some(1.0)));
}

#[test]
fn a_new_series_goes_in_the_next_column_and_one_less_is_left_out() {
    let mut to = spec();
    to.series.push(ChartSeries { name: "Profit".into(), values: vec![Some(2.3), None, Some(0.5)] });
    let (out, book2) = changed(&chart(), Some(&book()), &to);
    assert!(out.contains("<c:f>Sheet1!$D$1</c:f>") && out.contains("<c:f>Sheet1!$D$2:$D$4</c:f>"), "{out}");
    assert!(out.contains(r#"<c:idx val="2"/><c:order val="2"/>"#), "{out}");
    // The new series takes the place's colour, not a copy of the one before.
    assert_eq!(out.matches("<a:schemeClr val=\"accent2\"/>").count(), 1);
    let book2 = book2.unwrap();
    assert_eq!(cells(&book2, &["D1", "D2", "D3", "D4"]), ["Profit", "2.3", "", "0.5"]);
    assert_eq!(word_spec(out.as_bytes(), Some(&book2)), Some(to.clone()));
    // And back to one series.
    let mut one = spec();
    one.series.truncate(1);
    let (out, _) = changed(&chart(), Some(&book()), &one);
    assert!(!out.contains("Costs") && out.contains("Sales"), "{out}");
    assert_eq!(word_spec(out.as_bytes(), None), Some(one));
}

#[test]
fn a_new_category_grows_every_range() {
    let mut to = spec();
    to.categories.push("West".into());
    to.series[0].values.push(Some(1.5));
    let to = to.sanitized();
    let (out, book2) = changed(&chart(), Some(&book()), &to);
    assert_eq!(out.matches("<c:f>Sheet1!$A$2:$A$5</c:f>").count(), 2, "{out}");
    assert!(out.contains("<c:f>Sheet1!$B$2:$B$5</c:f>") && out.contains("<c:f>Sheet1!$C$2:$C$5</c:f>"), "{out}");
    let book2 = book2.unwrap();
    assert_eq!(cells(&book2, &["A5", "B5", "C5"]), ["West", "1.5", ""]);
    // The values keep their number format.
    assert_eq!(out.matches("<c:formatCode>#,##0.0</c:formatCode>").count(), 2);
    assert_eq!(word_spec(out.as_bytes(), Some(&book2)), Some(to));
}

#[test]
fn renaming_a_series_sets_its_name_cell() {
    let mut to = spec();
    to.series[1].name = "Spend & tax".into();
    let (out, book2) = changed(&chart(), Some(&book()), &to);
    assert!(out.contains("<c:v>Spend &amp; tax</c:v>"), "{out}");
    assert_eq!(cells(&book2.unwrap(), &["C1", "B1"]), ["Spend & tax", "Sales"]);
}

#[test]
fn every_model_type_is_reached_and_read_back() {
    for kind in ChartType::ALL.into_iter().filter(|k| *k != ChartType::Column) {
        let mut to = spec();
        to.kind = kind;
        let (out, _) = changed(&chart(), Some(&book()), &to);
        assert_eq!(word_spec(out.as_bytes(), Some(&book())), Some(to.clone()), "{kind:?}: {out}");
        // What the model doesn't hold stays.
        assert!(out.contains("<c14:style val=\"102\"/>") && out.contains("c16:uniqueId"), "{kind:?}");
        let axes = out.matches("<c:catAx>").count() + out.matches("<c:valAx>").count();
        assert_eq!(axes, if kind.is_round() { 0 } else { 2 }, "{kind:?}: {out}");
        // And back to a column chart, axes and all.
        let mut back = to.clone();
        back.kind = ChartType::Column;
        let (col, _) = changed(&out, Some(&book()), &back);
        assert_eq!(word_spec(col.as_bytes(), Some(&book())), Some(back), "{kind:?} back: {col}");
        assert_eq!(col.matches("<c:catAx>").count() + col.matches("<c:valAx>").count(), 2, "{kind:?} back: {col}");
    }
}

#[test]
fn turning_bars_moves_the_axes_and_stacking_overlaps_them() {
    let mut to = spec();
    to.kind = ChartType::BarStacked;
    let (out, _) = changed(&chart(), Some(&book()), &to);
    assert!(out.contains(r#"<c:barDir val="bar"/><c:grouping val="stacked"/>"#), "{out}");
    assert!(out.contains(r#"<c:overlap val="100"/>"#) && !out.contains("-27"), "{out}");
    let cat = out.split("<c:catAx>").nth(1).unwrap();
    assert!(cat.contains(r#"<c:axPos val="l"/>"#), "{cat}");
    let val = out.split("<c:valAx>").nth(1).unwrap();
    assert!(val.contains(r#"<c:axPos val="b"/>"#), "{val}");
    // The bar colours stay.
    assert!(out.contains("accent1") && out.contains("accent2"));
}

#[test]
fn a_scatter_chart_gets_two_value_axes() {
    let mut to = spec();
    to.kind = ChartType::Scatter;
    let (out, _) = changed(&chart(), Some(&book()), &to);
    assert_eq!(out.matches("<c:valAx>").count(), 2, "{out}");
    assert_eq!(out.matches(r#"<c:crossBetween val="midCat"/>"#).count(), 2, "{out}");
    assert!(out.contains("<c:xVal>") && out.contains("<c:yVal>") && !out.contains("<c:cat>"), "{out}");
    // The value axis keeps its format.
    assert!(out.contains(r##"<c:numFmt formatCode="#,##0.0" sourceLinked="1"/>"##));
}

#[test]
fn title_legend_and_labels() {
    let mut to = spec();
    to.title = Some("Revenue <2025>".into());
    to.legend = Some(LegendPos::Bottom);
    to.data_labels = true;
    let (out, _) = changed(&chart(), Some(&book()), &to);
    // The title keeps its run's formatting.
    assert!(out.contains(r#"<a:r><a:rPr lang="en-US" b="1"/><a:t>Revenue &lt;2025&gt;</a:t></a:r>"#), "{out}");
    assert!(out.contains(r#"<c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend>"#), "{out}");
    assert!(out.contains(r#"<c:showLegendKey val="0"/><c:showVal val="1"/>"#), "{out}");
    assert_eq!(word_spec(out.as_bytes(), None), Some(to.clone()));
    let mut none = spec();
    none.title = None;
    none.legend = None;
    let (out, _) = changed(&chart(), Some(&book()), &none);
    assert!(!out.contains("<c:title>") && !out.contains("<c:legend>") && out.contains(r#"<c:autoTitleDeleted val="1"/>"#), "{out}");
    assert_eq!(word_spec(out.as_bytes(), None), Some(none.clone()));
    // A title and legend come back on a chart without them.
    let (again, _) = changed(&out, Some(&book()), &to);
    assert_eq!(word_spec(again.as_bytes(), None), Some(to));
    assert!(again.contains(r#"<c:autoTitleDeleted val="0"/>"#), "{again}");
}

#[test]
fn a_series_with_its_labels_deleted_shows_them_when_turned_on() {
    let deleted = chart().replacen("<c:invertIfNegative val=\"0\"/>", "<c:invertIfNegative val=\"0\"/><c:dLbls><c:delete val=\"1\"/></c:dLbls>", 1);
    let mut to = word_spec(deleted.as_bytes(), None).unwrap();
    assert!(!to.data_labels);
    to.data_labels = true;
    let (out, _) = changed(&deleted, None, &to);
    assert!(!out.contains("<c:delete val=\"1\"/>"), "{out}");
    assert_eq!(word_spec(out.as_bytes(), None).map(|s| s.data_labels), Some(true));
}

#[test]
fn another_prefix_for_the_chart_namespace_is_kept() {
    let cc = chart().replace("<c:", "<cc:").replace("</c:", "</cc:").replace("xmlns:c=", "xmlns:cc=");
    let mut to = word_spec(cc.as_bytes(), Some(&book())).unwrap();
    assert_eq!(to, spec());
    to.title = Some("Other".into());
    to.kind = ChartType::Pie;
    to.series.push(ChartSeries { name: "More".into(), values: vec![Some(1.0); 3] });
    let (out, _) = changed(&cc, Some(&book()), &to);
    assert!(!out.contains("<c:") && out.contains("<cc:pieChart>"), "{out}");
    assert_eq!(word_spec(out.as_bytes(), None), Some(to));
}

#[test]
fn a_literal_chart_without_a_workbook_is_edited_too() {
    let lit = chart()
        .replace(CATS, r#"<c:strLit><c:ptCount val="3"/><c:pt idx="0"><c:v>North</c:v></c:pt><c:pt idx="1"><c:v>South</c:v></c:pt><c:pt idx="2"><c:v>East</c:v></c:pt></c:strLit>"#)
        .replace("<c:externalData r:id=\"rId3\"><c:autoUpdate val=\"0\"/></c:externalData>", "");
    let mut to = word_spec(lit.as_bytes(), None).unwrap();
    to.categories[2] = "West".into();
    let (out, book2) = changed(&lit, None, &to);
    assert_eq!(book2, None);
    assert_eq!(out.matches("<c:strLit>").count(), 2);
    assert_eq!(word_spec(out.as_bytes(), None), Some(to));
}

#[test]
fn charts_the_model_cant_hold_are_left_to_be_kept_as_read() {
    let line = r#"<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/><c:axId val="10"/><c:axId val="20"/></c:lineChart>"#;
    let cases = [
        ("combo", chart().replace("</c:barChart>", &format!("</c:barChart>{line}"))),
        ("100% stacked", chart().replace(r#"<c:grouping val="clustered"/>"#, r#"<c:grouping val="percentStacked"/>"#)),
        ("3-D", chart().replace("c:barChart>", "c:bar3DChart>")),
        ("another workbook", chart().replace("Sheet1!$B$2:$B$4", "[1]Sheet1!$B$2:$B$4")),
        ("a name", chart().replace("Sheet1!$B$2:$B$4", "Sales")),
        ("two areas", chart().replace("Sheet1!$B$2:$B$4", "(Sheet1!$B$2,Sheet1!$B$4)")),
        (
            "own categories",
            chart_with(&bar(&format!("{}{}", ser(0, 'B', "Sales", [1.0; 3]), ser(1, 'C', "Costs", [1.0; 3]).replace("East", "West"))), AXES),
        ),
        ("multi-level", chart().replace(CATS, r#"<c:multiLvlStrRef><c:f>Sheet1!$A$2:$B$4</c:f></c:multiLvlStrRef>"#)),
        ("huge cache", chart().replace(r#"<c:ptCount val="3"/>"#, r#"<c:ptCount val="999999999"/>"#)),
        ("point past the count", chart().replace(r#"<c:pt idx="2">"#, r#"<c:pt idx="7">"#)),
        ("no series", chart_with(&bar(""), AXES)),
        ("not a chart", "<c:userShapes xmlns:c=\"x\"/>".to_string()),
    ];
    for (what, xml) in cases {
        assert_eq!(word_spec(xml.as_bytes(), Some(&book())), None, "{what}");
        assert_eq!(edit(xml.as_bytes(), Some(&book()), &spec(), true), Edit::Failed, "{what}");
    }
}
