//! Word charts through the commands: opening one that can't be saved says so, and copying one
//! into another document brings the parts it is made of.

use std::io::{Read, Write};

use serde_json::{Value, json};

use crate::Session;

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, &v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

const CHART: &str = r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><c:chart><c:plotArea><c:barChart><c:ser><c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>1</c:v></c:pt><c:pt idx="1"><c:v>2</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser></c:barChart></c:plotArea></c:chart><c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#;
const WORKBOOK: &[u8] = b"PK\x03\x04 stand-in workbook";

/// A Word file with "Sales" and an inline chart (with its workbook); without `whole` the chart
/// part is missing, its relationship still there.
fn chart_docx(whole: bool) -> Vec<u8> {
    let doc = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><w:body><w:p><w:r><w:t>Sales</w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="2743200" cy="1371600"/><wp:docPr id="1" name="Chart 1"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId7"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p></w:body></w:document>"#;
    let rels = |list: &str| format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{list}</Relationships>"#);
    let root = rels(
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>"#,
    );
    let doc_rels = rels(
        r#"<Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart" Target="charts/chart1.xml"/>"#,
    );
    let chart_rels = rels(
        r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/package" Target="../embeddings/Book1.xlsx"/>"#,
    );
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="xlsx" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/charts/chart1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawingml.chart+xml"/></Types>"#;
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("word/document.xml", doc.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/charts/_rels/chart1.xml.rels", chart_rels.as_bytes()),
        ("word/embeddings/Book1.xlsx", WORKBOOK),
    ];
    if whole {
        entries.push(("word/charts/chart1.xml", CHART.as_bytes()));
    }
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        zw.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zw.write_all(bytes).unwrap();
    }
    zw.finish().unwrap().into_inner()
}

fn entry(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut f = z.by_name(name).ok()?;
    let mut out = Vec::new();
    f.read_to_end(&mut out).unwrap();
    Some(out)
}

fn open(s: &mut Session, name: &str, bytes: &[u8]) -> Value {
    run(s, "file.open", json!({"path": name, "data": crate::cmd::insert::base64_encode(bytes)}))
}

/// A chart whose part is missing from its file is shown but can't be saved: opening the file
/// says so in the status bar (and the result counts it), rather than the save dropping it
/// silently. A whole chart says nothing.
#[test]
fn opening_a_chart_that_cannot_be_saved_says_so() {
    let mut s = Session::new(deskwerk_docs_doc::Document::new());
    let r = open(&mut s, "lost.docx", &chart_docx(false));
    assert_eq!(r["unkept"], 1, "{r}");
    assert_eq!(s.status, crate::cmd::file::UNKEPT_OBJECTS);

    let mut s = Session::new(deskwerk_docs_doc::Document::new());
    let r = open(&mut s, "whole.docx", &chart_docx(true));
    assert_eq!(r["unkept"], 0, "{r}");
    assert_ne!(s.status, crate::cmd::file::UNKEPT_OBJECTS);
}

/// A chart copied from one open document and pasted into a new one brings its chart part and
/// workbook: the new document, saved as a Word file, holds the chart whole.
#[test]
fn a_chart_pasted_into_another_document_keeps_its_parts() {
    let mut s = Session::new(deskwerk_docs_doc::Document::new());
    open(&mut s, "sales.docx", &chart_docx(true));
    run(&mut s, "select.all", json!({}));
    run(&mut s, "edit.copy", json!({}));
    run(&mut s, "file.new", json!({}));
    assert!(!s.doc.passthrough.keys().any(|k| k.starts_with("word/charts/")), "a new document has no chart parts");
    run(&mut s, "edit.paste", json!({}));
    let out = deskwerk_docs_docx::write(&s.doc).unwrap();
    let body = String::from_utf8(entry(&out, "word/document.xml").unwrap()).unwrap();
    assert!(body.contains("<c:chart "), "the chart is written: {body}");
    let rels = String::from_utf8(entry(&out, "word/_rels/document.xml.rels").unwrap()).unwrap();
    assert!(rels.contains("relationships/chart\""), "{rels}");
    assert_eq!(entry(&out, "word/charts/chart1.xml").as_deref(), Some(CHART.as_bytes()));
    assert_eq!(entry(&out, "word/embeddings/Book1.xlsx").as_deref(), Some(WORKBOOK));
}
