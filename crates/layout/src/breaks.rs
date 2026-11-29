//! Where a layout breaks its lines and pages, as plain data: the first part of a page-comparison
//! harness (docs/layout-parity.md). Each page lists its lines in the order they were placed, with
//! the paragraph they belong to, the text on them and why they end, so two layouts of one
//! document (this one and, later, one taken from Word's PDF) can be compared line by line.
use super::{DocLayout, Document, LineEnd, Placed, StoryRef};
use serde::Serialize;

/// The lines on every page of a layout.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PageBreaks {
    pub pages: Vec<PageLines>,
}

/// One page: its place in the layout (from 1), the number shown on it, its section (from 0) and
/// its lines.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PageLines {
    pub page: usize,
    pub number: u32,
    pub section: usize,
    pub lines: Vec<LineBreak>,
}

/// One line: the story (`body`, or the kind of note, header, footer or text box it is in, with
/// its id), the paragraph's path, the line's index in the paragraph, its byte range and text, its
/// top and height on the page (points), and how it ends: `wrap`, `line` (manual line break),
/// `page`, `column` or `paragraph`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LineBreak {
    pub story: String,
    pub path: Vec<u32>,
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub top: f32,
    pub height: f32,
    pub ends: &'static str,
}

/// The most characters of a line's text kept in its record (a line that long is a run of text
/// with no break opportunity; its range still says where it ends).
const MAX_LINE_TEXT: usize = 400;

impl PageBreaks {
    /// The lines `l` placed on its pages, read from `doc` (the document laid out): body text,
    /// table cells, notes and text boxes, not the headers and footers or the note separators.
    pub fn of(doc: &Document, l: &DocLayout) -> PageBreaks {
        let pages = l
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut lines = Vec::new();
                collect(doc, &p.items, &mut lines);
                PageLines { page: i + 1, number: p.number, section: p.section, lines }
            })
            .collect();
        PageBreaks { pages }
    }
}

fn collect(doc: &Document, items: &[Placed], out: &mut Vec<LineBreak>) {
    for it in items {
        match it {
            Placed::Lines { story, path, para, l0, l1, y, .. } if *story != super::DECOR_STORY => {
                let Some(first) = para.lines.get(*l0) else { continue };
                let text = doc.para(*story, path).map(|p| p.text.as_str()).unwrap_or("");
                for (k, line) in para.lines.iter().enumerate().take(*l1).skip(*l0) {
                    out.push(LineBreak {
                        story: story_name(doc, *story),
                        path: path.0.clone(),
                        line: k,
                        start: line.start,
                        end: line.stop,
                        text: text.get(line.start..line.stop).unwrap_or("").chars().take(MAX_LINE_TEXT).collect(),
                        top: y + line.top - first.top,
                        height: line.height,
                        ends: match line.end {
                            LineEnd::Wrap => "wrap",
                            LineEnd::LineBreak => "line",
                            LineEnd::PageBreak => "page",
                            LineEnd::ColumnBreak => "column",
                            LineEnd::Para => "paragraph",
                        },
                    });
                }
            }
            Placed::Clip { items, .. } => collect(doc, items, out),
            _ => {}
        }
    }
}

fn story_name(doc: &Document, story: StoryRef) -> String {
    match story {
        StoryRef::Body => "body".into(),
        StoryRef::Part(id) => match doc.parts.get(&id) {
            Some(p) => {
                let kind = format!("{:?}", p.kind).to_lowercase();
                format!("{kind} {id}")
            }
            None => format!("part {id}"),
        },
    }
}
