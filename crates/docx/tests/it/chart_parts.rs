//! A Word chart or SmartArt diagram keeps every part it is made of through saves, wherever it
//! sits: the chart with its workbook, user shapes (and their picture), style and colour parts, a
//! fallback picture beside it; the diagram with its data, layout, style, colours and drawing.
//! Hand-written packages, from ECMA-376 Part 1 §21.2 (charts), §21.4 (diagrams) and Part 3
//! (markup compatibility).

use std::collections::BTreeMap;
use std::sync::Arc;

use deskwerk_docs_doc::chart::ChartSpec;
use deskwerk_docs_doc::graphic::GraphicKind;
use deskwerk_docs_doc::{Block, Document, InlineObject};

use crate::fixtures::{ROOT_RELS, W_NS, attr_values, part_at, rel, text, unzip, zip};

type Files = BTreeMap<String, Vec<u8>>;

const CHART_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const DIAGRAM_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const GROUP_URI: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";
const CANVAS_URI: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas";
const RT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A column chart as Word saves one: cached series values beside the workbook range they come
/// from, its own `mc:AlternateContent` (an Office 2010 style), the workbook and user shapes.
const CHART: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><c:date1904 val="0"/><c:lang val="en-US"/><c:roundedCorners val="0"/><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="c14" xmlns:c14="http://schemas.microsoft.com/office/drawing/2007/8/2/chart"><c14:style val="102"/></mc:Choice><mc:Fallback><c:style val="2"/></mc:Fallback></mc:AlternateContent><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/><c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:f>Sheet1!$B$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>Sales</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:f>Sheet1!$A$2:$A$3</c:f><c:strCache><c:ptCount val="2"/><c:pt idx="0"><c:v>North</c:v></c:pt><c:pt idx="1"><c:v>South</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="2"/><c:pt idx="0"><c:v>4.3</c:v></c:pt><c:pt idx="1"><c:v>2.5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:gapWidth val="219"/><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:crossAx val="1"/></c:valAx></c:plotArea><c:plotVisOnly val="1"/></c:chart><c:externalData r:id="rId3"><c:autoUpdate val="0"/></c:externalData><c:userShapes r:id="rId4"/></c:chartSpace>"#;
/// The chart's user shapes: a picture over the chart (its own relationship to an image).
const USER_SHAPES: &str = r#"<c:userShapes xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:cdr="http://schemas.openxmlformats.org/drawingml/2006/chartDrawing"><cdr:relSizeAnchor><cdr:from><cdr:x>0.1</cdr:x><cdr:y>0.1</cdr:y></cdr:from><cdr:to><cdr:x>0.3</cdr:x><cdr:y>0.3</cdr:y></cdr:to><cdr:pic><cdr:nvPicPr><cdr:cNvPr id="2" name="Badge"/><cdr:cNvPicPr/></cdr:nvPicPr><cdr:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></cdr:blipFill><cdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></cdr:spPr></cdr:pic></cdr:relSizeAnchor></c:userShapes>"#;
const STYLE: &str = r#"<cs:chartStyle xmlns:cs="http://schemas.microsoft.com/office/drawing/2012/chartStyle" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" id="201"/>"#;
const COLORS: &str = r#"<cs:colorStyle xmlns:cs="http://schemas.microsoft.com/office/drawing/2012/chartStyle" meth="cycle" id="10"/>"#;
/// Stands in for the chart's workbook: opaque bytes, never opened.
const WORKBOOK: &[u8] = b"PK\x03\x04 stand-in workbook bytes";
const BADGE: &[u8] = b"\x89PNG user shape picture";
const FALLBACK: &[u8] = b"\x89PNG chart fallback picture";

/// The chart's own relationships: (id, type, target, the target's bytes).
const CHART_RELS: [(&str, &str, &str); 4] = [
    ("rId1", "http://schemas.microsoft.com/office/2011/relationships/chartStyle", "style1.xml"),
    ("rId2", "http://schemas.microsoft.com/office/2011/relationships/chartColorStyle", "colors1.xml"),
    ("rId3", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/package", "../embeddings/Microsoft_Excel_Worksheet.xlsx"),
    ("rId4", "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chartUserShapes", "../drawings/drawing1.xml"),
];

fn rels_xml(list: &[(&str, &str, &str)]) -> String {
    let mut s = String::from(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
    for (id, ty, target) in list {
        s.push_str(&format!(r#"<Relationship Id="{id}" Type="{ty}" Target="{target}"/>"#));
    }
    s.push_str("</Relationships>");
    s
}

/// A package whose body is `body`, holding the chart above (body relationship `rIdChart`), its
/// fallback picture (`rIdPic`) and the SmartArt diagram below (`rIdDm`… `rIdDd`). Without
/// `chart_part` the chart part itself is missing (its relationship still there).
fn package(body: &str, chart_part: bool) -> Vec<u8> {
    let doc = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {W_NS}><w:body>{body}</w:body></w:document>"#);
    let doc_rels = rels_xml(&[
        ("rIdChart", &format!("{RT}/chart"), "charts/chart1.xml"),
        ("rIdPic", &format!("{RT}/image"), "media/image1.png"),
        ("rIdDm", &format!("{RT}/diagramData"), "diagrams/data1.xml"),
        ("rIdLo", &format!("{RT}/diagramLayout"), "diagrams/layout1.xml"),
        ("rIdQs", &format!("{RT}/diagramQuickStyle"), "diagrams/quickStyle1.xml"),
        ("rIdCs", &format!("{RT}/diagramColors"), "diagrams/colors1.xml"),
        ("rIdDd", "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing", "diagrams/drawing1.xml"),
    ]);
    let chart_rels = rels_xml(&CHART_RELS);
    let shapes_rels = rels_xml(&[("rId1", &format!("{RT}/image"), "../media/image2.png")]);
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="xlsx" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/charts/chart1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/><Override PartName="/word/charts/style1.xml" ContentType="application/vnd.ms-office.chartstyle+xml"/><Override PartName="/word/charts/colors1.xml" ContentType="application/vnd.ms-office.chartcolorstyle+xml"/><Override PartName="/word/drawings/drawing1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chartshapes+xml"/><Override PartName="/word/diagrams/data1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml"/><Override PartName="/word/diagrams/layout1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.diagramLayout+xml"/><Override PartName="/word/diagrams/quickStyle1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.diagramStyle+xml"/><Override PartName="/word/diagrams/colors1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.diagramColors+xml"/><Override PartName="/word/diagrams/drawing1.xml" ContentType="application/vnd.ms-office.drawingml.diagramDrawing+xml"/></Types>"#;
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", ROOT_RELS.as_bytes()),
        ("word/document.xml", doc.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/charts/_rels/chart1.xml.rels", chart_rels.as_bytes()),
        ("word/charts/style1.xml", STYLE.as_bytes()),
        ("word/charts/colors1.xml", COLORS.as_bytes()),
        ("word/embeddings/Microsoft_Excel_Worksheet.xlsx", WORKBOOK),
        ("word/drawings/drawing1.xml", USER_SHAPES.as_bytes()),
        ("word/drawings/_rels/drawing1.xml.rels", shapes_rels.as_bytes()),
        ("word/media/image1.png", FALLBACK),
        ("word/media/image2.png", BADGE),
        ("word/diagrams/data1.xml", DIAGRAM_DATA.as_bytes()),
        ("word/diagrams/layout1.xml", DIAGRAM_LAYOUT.as_bytes()),
        ("word/diagrams/quickStyle1.xml", DIAGRAM_STYLE.as_bytes()),
        ("word/diagrams/colors1.xml", DIAGRAM_COLORS.as_bytes()),
        ("word/diagrams/drawing1.xml", DIAGRAM_DRAWING.as_bytes()),
    ];
    if chart_part {
        entries.push(("word/charts/chart1.xml", CHART.as_bytes()));
    }
    zip(&entries)
}

/// A paragraph run holding `inner` (a `w:drawing` or an `mc:AlternateContent`).
fn run_of(inner: &str) -> String {
    format!("<w:p><w:r><w:t>Before</w:t></w:r><w:r>{inner}</w:r></w:p>")
}

/// An inline drawing, 432 × 252 pt, holding `graphic_data`.
fn inline(graphic_data: &str) -> String {
    format!(
        r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="5486400" cy="3200400"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="1" name="Chart 1"/><wp:cNvGraphicFramePr/><a:graphic>{graphic_data}</a:graphic></wp:inline></w:drawing>"#
    )
}

fn chart_data() -> String {
    format!(r#"<a:graphicData uri="{CHART_URI}"><c:chart xmlns:c="{CHART_URI}" r:id="rIdChart"/></a:graphicData>"#)
}

fn picture_data() -> String {
    r#"<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="1" name="Chart 1"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdPic"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="5486400" cy="3200400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData>"#.to_string()
}

/// The chart behind a choice requiring `prefix` (bound to `ns`), its picture as the fallback.
fn alternate_chart(prefix: &str, ns: &str) -> String {
    format!(
        r#"<mc:AlternateContent><mc:Choice xmlns:{prefix}="{ns}" Requires="{prefix}">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
        inline(&chart_data()),
        inline(&picture_data())
    )
}

/// A rectangle at the left of a 216 × 72 pt group (or canvas) and the chart in a graphic frame
/// 144 × 72 pt to its right.
fn grouped_chart(canvas: bool) -> String {
    let frame = if canvas { "wpc:graphicFrame" } else { "wpg:graphicFrame" };
    let members = format!(
        r#"<wps:wsp><wps:cNvPr id="2" name="Box"/><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:bodyPr/></wps:wsp><{frame}><wpg:cNvPr id="3" name="Chart 3" descr="sales by region"/><wpg:cNvFrPr/><wpg:xfrm><a:off x="914400" y="0"/><a:ext cx="1828800" cy="914400"/></wpg:xfrm><a:graphic>{}</a:graphic></{frame}>"#,
        chart_data()
    );
    let data = if canvas {
        format!(r#"<a:graphicData uri="{CANVAS_URI}"><wpc:wpc xmlns:wpc="{CANVAS_URI}"><wpc:bg/><wpc:whole/>{members}</wpc:wpc></a:graphicData>"#)
    } else {
        format!(
            r#"<a:graphicData uri="{GROUP_URI}"><wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2743200" cy="914400"/><a:chOff x="0" y="0"/><a:chExt cx="2743200" cy="914400"/></a:xfrm></wpg:grpSpPr>{members}</wpg:wgp></a:graphicData>"#
        )
    };
    format!(
        r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="2743200" cy="914400"/><wp:docPr id="1" name="Group 1"/><wp:cNvGraphicFramePr/><a:graphic>{data}</a:graphic></wp:inline></w:drawing>"#
    )
}

fn read(bytes: &[u8]) -> Document {
    deskwerk_docs_docx::read(bytes).unwrap()
}

fn save(d: &Document) -> Vec<u8> {
    deskwerk_docs_docx::write(d).unwrap()
}

/// The objects of the body's paragraphs, in order.
fn objects(d: &Document) -> Vec<InlineObject> {
    d.body
        .iter()
        .filter_map(|b| match &**b {
            Block::Para(p) => Some(p.objects.clone()),
            Block::Table(_) => None,
        })
        .flatten()
        .collect()
}

/// The body's one chart or diagram, at the top level or as a group member: its kind, size,
/// whether it is drawn and whether it is kept for saving.
fn the_graphic(d: &Document) -> (GraphicKind, f32, f32, bool, bool) {
    let all = objects(d);
    let found = all.iter().find_map(|o| match o {
        InlineObject::Graphic { w, h, graphic, .. } => Some((graphic.kind, *w, *h, !graphic.items.is_empty(), graphic.kept())),
        InlineObject::Group { children, .. } => children.iter().find_map(|c| match &c.obj {
            InlineObject::Graphic { w, h, graphic, .. } => Some((graphic.kind, *w, *h, !graphic.items.is_empty(), graphic.kept())),
            _ => None,
        }),
        _ => None,
    });
    found.unwrap_or_else(|| panic!("no chart or diagram in {all:?}"))
}

/// The part a relationship of the story part names, checked to be of type `kind`.
fn target_of(files: &Files, rels_part: &str, from_dir: &str, id: &str, kind: &str) -> String {
    let (ty, target) = rel(&text(files, rels_part), id);
    assert!(ty.ends_with(kind), "{id} is {ty}, not {kind}");
    part_at(from_dir, &target)
}

fn content_type_of(files: &Files, part: &str) -> String {
    let types = text(files, "[Content_Types].xml");
    let key = format!(r#"PartName="/{part}" ContentType=""#);
    if let Some(rest) = types.split(&key).nth(1) {
        return rest.split('"').next().unwrap_or("").to_string();
    }
    let ext = part.rsplit('.').next().unwrap_or("");
    let key = format!(r#"Extension="{ext}" ContentType=""#);
    types.split(&key).nth(1).and_then(|r| r.split('"').next()).unwrap_or("").to_string()
}

/// A saved package holds the chart the story's relationship `id` names with every part it had:
/// the same bytes, relationship types and content types. Returns the chart's part name.
fn check_chart(files: &Files, id: &str) -> String {
    let chart = check_chart_parts(files, id);
    assert_eq!(text(files, &chart), CHART);
    chart
}

/// [`check_chart`] but for the chart part's own bytes (an edited chart's are its own).
fn check_chart_parts(files: &Files, id: &str) -> String {
    let chart = target_of(files, "word/_rels/document.xml.rels", "word", id, "/chart");
    assert_eq!(content_type_of(files, &chart), "application/vnd.openxmlformats-officedocument.drawingml.chart+xml");
    let (dir, file) = chart.rsplit_once('/').unwrap();
    let chart_rels = format!("{dir}/_rels/{file}.rels");
    let want: [(&[u8], &str); 4] = [
        (STYLE.as_bytes(), "application/vnd.ms-office.chartstyle+xml"),
        (COLORS.as_bytes(), "application/vnd.ms-office.chartcolorstyle+xml"),
        (WORKBOOK, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
        (USER_SHAPES.as_bytes(), "application/vnd.openxmlformats-officedocument.drawingml.chartshapes+xml"),
    ];
    let mut shapes = String::new();
    for ((rid, kind, _), (bytes, ct)) in CHART_RELS.iter().zip(want) {
        let kind = kind.rsplit('/').next().unwrap_or(kind);
        let part = target_of(files, &chart_rels, dir, rid, &format!("/{kind}"));
        assert_eq!(files.get(&part).map(Vec::as_slice), Some(bytes), "{part}");
        assert_eq!(content_type_of(files, &part), ct, "{part}");
        if kind == "chartUserShapes" {
            shapes = part;
        }
    }
    // The user shapes' picture, through the user shapes' own relationship.
    let (dir, file) = shapes.rsplit_once('/').unwrap();
    let badge = target_of(files, &format!("{dir}/_rels/{file}.rels"), dir, "rId1", "/image");
    assert_eq!(files.get(&badge).map(Vec::as_slice), Some(BADGE), "{badge}");
    chart
}

/// The `c:chart` relationship ids in a saved body.
fn chart_ids(files: &Files) -> Vec<String> {
    attr_values(&text(files, "word/document.xml"), "c:chart", "r:id")
}

/// A Word chart opened and saved, twice, with no edit: every part it is made of comes back with
/// its bytes, relationship and content type, and it is drawn from its cached values each time.
#[test]
fn a_word_chart_keeps_every_part_through_two_saves() {
    let mut bytes = package(&run_of(&inline(&chart_data())), true);
    for round in 0..2 {
        let d = read(&bytes);
        assert_eq!(the_graphic(&d), (GraphicKind::Chart, 432.0, 252.0, true, true), "round {round}");
        bytes = save(&d);
        let files = unzip(&bytes);
        let [id] = chart_ids(&files).try_into().unwrap_or_else(|v| panic!("round {round}: {v:?}"));
        check_chart(&files, &id);
        assert_eq!(attr_values(&text(&files, "word/document.xml"), "wp:extent", "cx"), ["5486400"], "round {round}");
    }
}

/// The model of the body's first chart, changed by `f`.
fn edit_chart(d: &mut Document, f: impl Fn(&mut ChartSpec)) {
    for b in &mut d.body {
        let Block::Para(p) = Arc::make_mut(b) else { continue };
        for o in &mut p.objects {
            if let InlineObject::Graphic { graphic, .. } = o {
                let g = Arc::make_mut(graphic);
                let spec = g.chart.as_mut().expect("a Word chart the model can say has a model");
                f(Arc::make_mut(spec));
                return;
            }
        }
    }
    panic!("no chart");
}

/// The model of the body's first chart.
fn chart_spec(d: &Document) -> ChartSpec {
    objects(d)
        .iter()
        .find_map(|o| match o {
            InlineObject::Graphic { graphic, .. } => graphic.chart.as_deref().cloned(),
            _ => None,
        })
        .expect("a chart with a model")
}

/// A Word chart is edited where it is: a value and the title changed in its model are saved in
/// Word's own chart part, which keeps everything else it had (workbook, style, colours, user
/// shapes and their picture); opened again it has the new model, and saved again unchanged it
/// is written as it was read.
#[test]
fn an_edited_word_chart_keeps_its_parts_and_shows_the_change() {
    let mut d = read(&package(&run_of(&inline(&chart_data())), true));
    assert_eq!(chart_spec(&d).series[0].values, [Some(4.3), Some(2.5)]);
    edit_chart(&mut d, |c| {
        c.series[0].values[0] = Some(5.0);
        c.title = Some("Sales & more".into());
    });
    let files = unzip(&save(&d));
    let [id] = chart_ids(&files).try_into().unwrap_or_else(|v| panic!("{v:?}"));
    let chart = check_chart_parts(&files, &id);
    let xml = text(&files, &chart);
    assert!(xml.contains("<c:v>5</c:v>") && !xml.contains("<c:v>4.3</c:v>"), "{xml}");
    assert!(xml.contains("Sales &amp; more") && xml.contains(r#"<c:autoTitleDeleted val="0"/>"#), "{xml}");
    // Everything else as Word wrote it.
    assert!(
        xml.contains(r#"<c14:style val="102"/>"#) && xml.contains(r#"<c:gapWidth val="219"/>"#) && xml.contains(r#"<c:userShapes r:id="rId4"/>"#),
        "{xml}"
    );
    let again = read(&save(&d));
    let spec = chart_spec(&again);
    assert_eq!((spec.series[0].values.clone(), spec.title.as_deref()), (vec![Some(5.0), Some(2.5)], Some("Sales & more")));
    let files2 = unzip(&save(&again));
    let [id2] = chart_ids(&files2).try_into().unwrap_or_else(|v| panic!("{v:?}"));
    let chart2 = check_chart_parts(&files2, &id2);
    assert_eq!(text(&files2, &chart2), xml);
}

/// A chart behind `mc:AlternateContent` whose requirement the writer can name (`cx1`) keeps
/// both branches: the chart with all its parts and the fallback picture with the same frame.
#[test]
fn a_chart_behind_alternate_content_keeps_both_branches() {
    let mut bytes = package(&run_of(&alternate_chart("cx1", "http://schemas.microsoft.com/office/drawing/2015/9/8/chartex")), true);
    for round in 0..2 {
        let d = read(&bytes);
        assert_eq!(the_graphic(&d), (GraphicKind::Chart, 432.0, 252.0, true, true), "round {round}");
        bytes = save(&d);
        let files = unzip(&bytes);
        let body = text(&files, "word/document.xml");
        assert_eq!(attr_values(&body, "mc:Choice", "Requires"), ["cx1"], "round {round}: {body}");
        let [id] = chart_ids(&files).try_into().unwrap_or_else(|v| panic!("round {round}: {v:?}"));
        check_chart(&files, &id);
        let fallback = body.split("<mc:Fallback>").nth(1).unwrap_or_else(|| panic!("round {round}: no fallback in {body}"));
        let [pic] = attr_values(fallback, "a:blip", "r:embed").try_into().unwrap_or_else(|v| panic!("{v:?}"));
        let picture = target_of(&files, "word/_rels/document.xml.rels", "word", &pic, "/image");
        assert_eq!(files.get(&picture).map(Vec::as_slice), Some(FALLBACK));
        assert_eq!(attr_values(&body, "wp:docPr", "id").len(), 2, "both branches are framed: {body}");
    }
}

/// A chart behind a requirement no reader here knows (`c14` at the document level) was read as
/// its fallback picture, losing the chart on save. It is the chart now: drawn, saved as a chart
/// with all its parts (without the picture, whose requirement can't be written back).
#[test]
fn a_chart_behind_an_unknown_requirement_stays_a_chart() {
    let bytes = package(&run_of(&alternate_chart("c14", "http://schemas.microsoft.com/office/drawing/2007/8/2/chart")), true);
    let d = read(&bytes);
    assert_eq!(the_graphic(&d), (GraphicKind::Chart, 432.0, 252.0, true, true));
    let files = unzip(&save(&d));
    let [id] = chart_ids(&files).try_into().unwrap_or_else(|v| panic!("{v:?}"));
    check_chart(&files, &id);
    let again = unzip(&save(&read(&save(&d))));
    let [id] = chart_ids(&again).try_into().unwrap_or_else(|v| panic!("{v:?}"));
    check_chart(&again, &id);
}

/// A chart in a group (`wpg:graphicFrame`) or a drawing canvas (`wpc:graphicFrame`) was dropped
/// on read. It is a member now, at its place and size, and is saved back in its frame with all
/// its parts.
#[test]
fn a_chart_in_a_group_or_canvas_keeps_its_place_and_parts() {
    for canvas in [false, true] {
        let mut bytes = package(&run_of(&grouped_chart(canvas)), true);
        for round in 0..2 {
            let d = read(&bytes);
            let all = objects(&d);
            let Some(InlineObject::Group { children, .. }) = all.iter().find(|o| matches!(o, InlineObject::Group { .. })) else {
                panic!("canvas {canvas} round {round}: {all:?}")
            };
            let placed: Vec<(f32, f32)> = children.iter().map(|c| (c.x, c.y)).collect();
            assert_eq!(placed, [(0.0, 0.0), (72.0, 0.0)], "canvas {canvas} round {round}");
            let InlineObject::Graphic { w, h, alt, graphic, .. } = &children[1].obj else { panic!("{:?}", children[1].obj) };
            assert_eq!((graphic.kind, *w, *h, alt.as_str()), (GraphicKind::Chart, 144.0, 72.0, "sales by region"));
            assert!(graphic.kept() && !graphic.items.is_empty(), "canvas {canvas} round {round}");
            bytes = save(&d);
            let files = unzip(&bytes);
            let body = text(&files, "word/document.xml");
            let frame = if canvas { "<wpc:graphicFrame>" } else { "<wpg:graphicFrame>" };
            assert_eq!(body.matches(frame).count(), 1, "canvas {canvas} round {round}: {body}");
            let [id] = chart_ids(&files).try_into().unwrap_or_else(|v| panic!("{v:?}"));
            check_chart(&files, &id);
        }
    }
}

const DIAGRAM_DATA: &str = r#"<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:ptLst><dgm:pt modelId="{0}" type="doc"/><dgm:pt modelId="{1}"><dgm:t><a:bodyPr/><a:p><a:r><a:t>Plan</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst><dgm:cxnLst><dgm:cxn modelId="{2}" srcId="{0}" destId="{1}" srcOrd="0" destOrd="0"/></dgm:cxnLst><dgm:bg/><dgm:whole/><dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" relId="rIdDd" minVer="http://schemas.openxmlformats.org/drawingml/2006/diagram"/></a:ext></dgm:extLst></dgm:dataModel>"#;
const DIAGRAM_LAYOUT: &str =
    r#"<dgm:layoutDef xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" uniqueId="urn:example:layout/process"/>"#;
const DIAGRAM_STYLE: &str =
    r#"<dgm:styleDef xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" uniqueId="urn:example:style/simple"/>"#;
const DIAGRAM_COLORS: &str =
    r#"<dgm:colorsDef xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" uniqueId="urn:example:colors/accent1"/>"#;
const DIAGRAM_DRAWING: &str = r#"<dsp:drawing xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/><dsp:sp modelId="{1}"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="457200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="4472C4"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr/><a:p><a:r><a:t>Plan</a:t></a:r></a:p></dsp:txBody></dsp:sp></dsp:spTree></dsp:drawing>"#;

/// A SmartArt diagram opened and saved twice keeps its five parts: data, layout, style and
/// colours by the markup's relationships, the drawing by the one its data part names (which
/// follows the drawing's new relationship id).
#[test]
fn a_smart_art_diagram_keeps_its_five_parts_through_two_saves() {
    let data = format!(
        r#"<a:graphicData uri="{DIAGRAM_URI}"><dgm:relIds xmlns:dgm="{DIAGRAM_URI}" r:dm="rIdDm" r:lo="rIdLo" r:qs="rIdQs" r:cs="rIdCs"/></a:graphicData>"#
    );
    let mut bytes = package(&run_of(&inline(&data)), true);
    for round in 0..2 {
        let d = read(&bytes);
        assert_eq!(the_graphic(&d), (GraphicKind::Diagram, 432.0, 252.0, true, true), "round {round}");
        bytes = save(&d);
        let files = unzip(&bytes);
        let body = text(&files, "word/document.xml");
        let rels = "word/_rels/document.xml.rels";
        let id = |attr: &str| {
            let [v] = attr_values(&body, "dgm:relIds", attr).try_into().unwrap_or_else(|v| panic!("round {round}: {attr} {v:?} in {body}"));
            v
        };
        for (attr, kind, want, ct) in [
            ("r:lo", "/diagramLayout", DIAGRAM_LAYOUT, "diagramLayout+xml"),
            ("r:qs", "/diagramQuickStyle", DIAGRAM_STYLE, "diagramStyle+xml"),
            ("r:cs", "/diagramColors", DIAGRAM_COLORS, "diagramColors+xml"),
        ] {
            let part = target_of(&files, rels, "word", &id(attr), kind);
            assert_eq!(text(&files, &part), want, "round {round}");
            assert!(content_type_of(&files, &part).ends_with(ct), "round {round}: {part}");
        }
        let data_part = target_of(&files, rels, "word", &id("r:dm"), "/diagramData");
        let data_xml = text(&files, &data_part);
        let [drawing_id] = attr_values(&data_xml, "dsp:dataModelExt", "relId").try_into().unwrap_or_else(|v| panic!("{v:?}"));
        assert_eq!(data_xml, DIAGRAM_DATA.replace("rIdDd", &drawing_id), "round {round}: only the drawing's id may change");
        let drawing = target_of(&files, rels, "word", &drawing_id, "/diagramDrawing");
        assert_eq!(text(&files, &drawing), DIAGRAM_DRAWING, "round {round}");
        assert_eq!(content_type_of(&files, &drawing), "application/vnd.ms-office.drawingml.diagramDrawing+xml");
    }
}

/// A chart whose chart part is missing from its file can't be written back: the document says
/// it holds one such object (what the app reports on opening it), and a whole one says none.
#[test]
fn a_chart_without_its_part_is_counted_as_not_kept() {
    let body = run_of(&inline(&chart_data()));
    assert_eq!(read(&package(&body, false)).unkept_graphics(), 1);
    assert_eq!(read(&package(&body, true)).unkept_graphics(), 0);
    let grouped = run_of(&grouped_chart(false));
    assert_eq!(read(&package(&grouped, false)).unkept_graphics(), 1);
}

/// Another document's body brought in (Insert › Text from File) brings the chart's parts: the
/// receiving document, saved, holds the chart whole.
#[test]
fn a_chart_inserted_from_another_file_brings_its_parts() {
    let src = read(&package(&run_of(&inline(&chart_data())), true));
    let mut dst = read(&package(&run_of(&inline(&picture_data())), true));
    assert!(!dst.passthrough.contains_key("word/charts/chart1.xml"), "the receiver has no chart of its own");
    let mut perms = 0;
    let blocks = dst.adopt_blocks(src, false, &mut perms);
    dst.body.extend(blocks.into_iter().map(std::sync::Arc::new));
    let files = unzip(&save(&dst));
    let [id] = chart_ids(&files).try_into().unwrap_or_else(|v| panic!("{v:?}"));
    check_chart(&files, &id);
}
