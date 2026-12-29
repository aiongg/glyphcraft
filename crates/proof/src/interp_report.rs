//! The illustrated interpolation report (rows `audit.interpolationReport`, `check interpolation`
//! `--pdf`/`--html`): one page per glyph with problems, showing the two compared layers and their
//! halfway interpolation side by side, then the problems found.
//!
//! The caller supplies the outlines in font units; this module lays them out on US Letter pages at
//! one common scale per page, with point markers, handles, each contour's number at its start
//! point and a ring around every point a problem names. PDF and SVG draw the problem list on the
//! page; HTML gives each page as an inline SVG followed by the problems as text.

use crate::page::{Anchor, Document, GlyphStyle, Ink, Item, MARGIN, Page, ShownGlyph};
use crate::text::escape;
use crate::vector::{MAX_VECTOR_SEGMENTS, Segment, outline};
use crate::{MAX_PAGES, Proof, ProofError, ProofFormat};

/// Most drawings one page shows side by side.
pub const MAX_REPORT_DRAWINGS: usize = 4;
/// Most problems one page lists; the rest are counted.
pub const MAX_REPORT_PROBLEMS: usize = 200;
/// Longest problem text kept, in characters.
const MAX_PROBLEM_CHARS: usize = 2_000;
/// A drawing with more points than this shows its outline without point markers.
const MAX_MARKED_POINTS: usize = 2_000;
/// Largest absolute coordinate used for the page's scale, in font units.
const MAX_UNITS: f64 = 1e7;

const PAGE: [f64; 2] = [612.0, 792.0];
const TITLE_SIZE: f64 = 16.0;
const PANEL_TOP: f64 = MARGIN + 36.0;
const PANEL_HEIGHT: f64 = 400.0;
const PANEL_GAP: f64 = 12.0;
const PANEL_PAD: f64 = 14.0;
const CAPTION_SIZE: f64 = 10.0;
const PROBLEM_SIZE: f64 = 9.0;
const LINE_HEIGHT: f64 = 12.5;
const RING: f64 = 5.0;
/// Colour of a contour's start point.
const START: [u8; 3] = [0x2f, 0xa8, 0x6b];

/// One drawing of a glyph: a layer, or the interpolation between two.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportDrawing {
    /// The caption under the drawing (a master name, "Halfway").
    pub caption: String,
    /// The outline in font units, y up; empty when there is nothing to draw.
    pub segments: Vec<Segment>,
    /// Shown in place of the drawing when `segments` is empty (why it cannot be drawn).
    pub note: Option<String>,
    /// Points to ring, in font units.
    pub highlights: Vec<[f64; 2]>,
}

/// One page: a glyph with problems.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReportGlyph {
    pub name: String,
    pub drawings: Vec<ReportDrawing>,
    /// One sentence per problem, in the order to list them.
    pub problems: Vec<String>,
}

/// What the report shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InterpolationReport {
    pub title: String,
    /// The glyphs with problems, one page each; none gives a report that says so.
    pub glyphs: Vec<ReportGlyph>,
}

fn bad(message: impl Into<String>) -> ProofError {
    ProofError::BadOptions(message.into())
}

/// Writes the report. `pages` of the result counts the glyph pages (HTML sections), so a report
/// without problems has none; its file still says that no problems were found.
pub fn write_interpolation_report(report: &InterpolationReport, format: ProofFormat) -> Result<Proof, ProofError> {
    if report.glyphs.len() > MAX_PAGES {
        return Err(bad(format!("an interpolation report shows at most {MAX_PAGES} glyphs")));
    }
    let mut total = 0usize;
    for g in &report.glyphs {
        if g.drawings.is_empty() || g.drawings.len() > MAX_REPORT_DRAWINGS {
            return Err(bad(format!("a report page shows from 1 to {MAX_REPORT_DRAWINGS} drawings")));
        }
        for d in &g.drawings {
            total = total.saturating_add(d.segments.len()).saturating_add(d.highlights.len());
        }
    }
    if total > MAX_VECTOR_SEGMENTS {
        return Err(bad(format!("the report's outlines have more than {MAX_VECTOR_SEGMENTS} segments")));
    }
    let on_page = format != ProofFormat::Html;
    let doc = layout(report, on_page);
    let pages = report.glyphs.len();
    match format {
        ProofFormat::Pdf => Ok(Proof { files: vec![crate::pdf::write(&doc, None, None, None)?], pages }),
        ProofFormat::Svg => Ok(Proof { files: crate::svg::write(&doc), pages }),
        ProofFormat::Html => Ok(Proof { files: vec![html(report, &doc)], pages }),
    }
}

/// The report as pages. With `problems_on_page` each page lists its problems under the drawings.
/// A report without glyphs has one page with the title and a sentence saying so.
fn layout(report: &InterpolationReport, problems_on_page: bool) -> Document {
    let mut doc = Document { title: report.title.clone(), pages: Vec::new(), glyphs: Vec::new(), embedded: None, art: Vec::new(), label_font: None };
    if report.glyphs.is_empty() {
        let items = vec![
            label(MARGIN, MARGIN + TITLE_SIZE, TITLE_SIZE, &report.title, Ink::Text),
            label(MARGIN, MARGIN + TITLE_SIZE + 28.0, 12.0, "No interpolation problems found.", Ink::Text),
        ];
        doc.pages.push(Page { width: PAGE[0], height: PAGE[1], items });
        return doc;
    }
    for g in &report.glyphs {
        let page = glyph_page(&mut doc.glyphs, g, problems_on_page);
        doc.pages.push(page);
    }
    doc
}

fn label(x: f64, y: f64, size: f64, text: &str, ink: Ink) -> Item {
    Item::Label { x, y, size, text: text.to_string(), anchor: Anchor::Start, ink }
}

/// The union of the drawings' points and the baseline origin, in font units.
fn bounds(drawings: &[ReportDrawing]) -> [f64; 4] {
    let mut b = [0.0f64, 0.0, 0.0, 0.0];
    let mut add = |[x, y]: [f64; 2]| {
        if usable([x, y]) {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    };
    for d in drawings {
        for s in &d.segments {
            for p in points_of(s) {
                add(p.0);
            }
        }
    }
    if b[2] - b[0] < 1.0 || b[3] - b[1] < 1.0 {
        return [0.0, 0.0, 1000.0, 1000.0];
    }
    b
}

/// The points of a segment with whether each is on the curve.
fn points_of(s: &Segment) -> Vec<([f64; 2], bool)> {
    match *s {
        Segment::Move(p) | Segment::Line(p) => vec![(p, true)],
        Segment::Quad(c, p) => vec![(c, false), (p, true)],
        Segment::Cubic(a, b, p) => vec![(a, false), (b, false), (p, true)],
        Segment::Close => Vec::new(),
    }
}

fn glyph_page(shown: &mut Vec<ShownGlyph>, g: &ReportGlyph, problems_on_page: bool) -> Page {
    let mut items = vec![label(MARGIN, MARGIN + TITLE_SIZE, TITLE_SIZE, &g.name, Ink::Text)];
    let n = g.drawings.len().max(1) as f64;
    let width = PAGE[0] - 2.0 * MARGIN;
    let panel_w = (width - PANEL_GAP * (n - 1.0)) / n;
    let [x0, y0, x1, y1] = bounds(&g.drawings);
    let (bw, bh) = (x1 - x0, y1 - y0);
    let inner_w = (panel_w - 2.0 * PANEL_PAD).max(1.0);
    let inner_h = PANEL_HEIGHT - 2.0 * PANEL_PAD;
    let scale = (inner_w / bw).min(inner_h / bh);
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 0.1 };
    for (i, d) in g.drawings.iter().enumerate() {
        let segments = clean(&d.segments);
        let px = MARGIN + i as f64 * (panel_w + PANEL_GAP);
        items.push(Item::Rect { x: px, y: PANEL_TOP, w: panel_w, h: PANEL_HEIGHT, ink: Ink::Guide });
        items.push(label(px, PANEL_TOP + PANEL_HEIGHT + 14.0, CAPTION_SIZE, &d.caption, Ink::Text));
        // The page position of the font-unit origin.
        let ox = px + PANEL_PAD + (inner_w - bw * scale) / 2.0 - x0 * scale;
        let oy = PANEL_TOP + PANEL_PAD + (inner_h - bh * scale) / 2.0 + y1 * scale;
        let at = |[x, y]: [f64; 2]| [ox + x * scale, oy - y * scale];
        items.push(Item::Line { from: [px, oy], to: [px + panel_w, oy], ink: Ink::Guide });
        if segments.is_empty() {
            let note = d.note.as_deref().unwrap_or("Nothing to draw.");
            for (k, line) in wrap(note, CAPTION_SIZE, inner_w).iter().enumerate() {
                items.push(label(px + PANEL_PAD, PANEL_TOP + PANEL_HEIGHT / 2.0 + k as f64 * LINE_HEIGHT, CAPTION_SIZE, line, Ink::Faint));
            }
        } else {
            let index = shown.len();
            let gid = u32::try_from(index).unwrap_or(u32::MAX);
            shown.push(ShownGlyph { font: 0, gid, name: g.name.clone(), unicode: None, outline: outline(&segments) });
            items.push(Item::Glyph { glyph: index, x: ox, y: oy, scale, style: GlyphStyle::Outlined, primary: i == 0 });
            draw_points(&mut items, &segments, &at);
        }
        for h in d.highlights.iter().filter(|h| usable(**h)) {
            let [x, y] = at(*h);
            items.push(Item::Rect { x: x - RING, y: y - RING, w: 2.0 * RING, h: 2.0 * RING, ink: Ink::Point });
        }
    }
    if problems_on_page {
        let mut y = PANEL_TOP + PANEL_HEIGHT + 40.0;
        let bottom = PAGE[1] - MARGIN;
        let shown_problems = g.problems.iter().take(MAX_REPORT_PROBLEMS);
        let mut listed = 0usize;
        'problems: for p in shown_problems {
            let text = format!("\u{2022} {}", clip(p));
            for line in wrap(&text, PROBLEM_SIZE, width) {
                if y + LINE_HEIGHT > bottom {
                    break 'problems;
                }
                items.push(label(MARGIN, y, PROBLEM_SIZE, &line, Ink::Text));
                y += LINE_HEIGHT;
            }
            listed += 1;
        }
        let rest = g.problems.len().saturating_sub(listed);
        if rest > 0 {
            let y = y.min(bottom);
            items.push(label(MARGIN, y, PROBLEM_SIZE, &format!("and {rest} more"), Ink::Faint));
        }
    }
    Page { width: PAGE[0], height: PAGE[1], items }
}

/// Point markers, handles and each contour's number at its start point.
fn draw_points(items: &mut Vec<Item>, segments: &[Segment], at: &impl Fn([f64; 2]) -> [f64; 2]) {
    let count: usize = segments.iter().map(|s| points_of(s).len()).sum();
    let mut last = [0.0, 0.0];
    let mut contour = 0usize;
    for s in segments {
        match *s {
            Segment::Move(p) => {
                contour += 1;
                let [x, y] = at(p);
                items.push(Item::Point { x, y, on_curve: true, ink: Ink::Rgb(START) });
                items.push(label(x + 3.0, y - 3.0, 7.0, &contour.to_string(), Ink::Rgb(START)));
                last = p;
                continue;
            }
            Segment::Quad(c, p) if count <= MAX_MARKED_POINTS => {
                items.push(Item::Line { from: at(last), to: at(c), ink: Ink::Handle });
                items.push(Item::Line { from: at(c), to: at(p), ink: Ink::Handle });
            }
            Segment::Cubic(a, b, p) if count <= MAX_MARKED_POINTS => {
                items.push(Item::Line { from: at(last), to: at(a), ink: Ink::Handle });
                items.push(Item::Line { from: at(b), to: at(p), ink: Ink::Handle });
            }
            _ => {}
        }
        if count <= MAX_MARKED_POINTS {
            for (p, on_curve) in points_of(s) {
                let [x, y] = at(p);
                items.push(Item::Point { x, y, on_curve, ink: if on_curve { Ink::Point } else { Ink::Handle } });
            }
        }
        if let Some((p, _)) = points_of(s).last() {
            last = *p;
        }
    }
}

fn usable([x, y]: [f64; 2]) -> bool {
    x.is_finite() && y.is_finite() && x.abs() <= MAX_UNITS && y.abs() <= MAX_UNITS
}

/// `segments` with every coordinate that is not finite or lies beyond the limit set to 0.
fn clean(segments: &[Segment]) -> Vec<Segment> {
    let f = |p: [f64; 2]| if usable(p) { p } else { [0.0, 0.0] };
    segments
        .iter()
        .map(|s| match *s {
            Segment::Move(p) => Segment::Move(f(p)),
            Segment::Line(p) => Segment::Line(f(p)),
            Segment::Quad(c, p) => Segment::Quad(f(c), f(p)),
            Segment::Cubic(a, b, p) => Segment::Cubic(f(a), f(b), f(p)),
            Segment::Close => Segment::Close,
        })
        .collect()
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_PROBLEM_CHARS).collect()
}

/// `text` broken at spaces into lines no wider than `width` points in Helvetica at `size`; a word
/// wider than the line stands alone.
fn wrap(text: &str, size: f64, width: f64) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && crate::helvetica::width(&candidate, size) > width {
            lines.push(std::mem::replace(&mut line, word.to_string()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// One HTML page: the title, then per glyph its drawings as inline SVG and its problems as a list.
fn html(report: &InterpolationReport, doc: &Document) -> Vec<u8> {
    let title = escape(&report.title);
    let mut out = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n<style>\
body{{font-family:sans-serif;margin:2em;color:#000}}section{{margin:0 0 3em}}svg{{max-width:100%;height:auto}}\
li{{margin:.2em 0}}nav a{{margin-right:.8em}}</style>\n</head>\n<body>\n<h1>{title}</h1>\n"
    );
    if report.glyphs.is_empty() {
        out.push_str("<p>No interpolation problems found.</p>\n</body>\n</html>\n");
        return out.into_bytes();
    }
    out.push_str(&format!(
        "<p>{} {glyphs} with problems.</p>\n<nav>",
        report.glyphs.len(),
        glyphs = glyphcraft_model::noun(report.glyphs.len(), "glyph", "glyphs")
    ));
    for (i, g) in report.glyphs.iter().enumerate() {
        out.push_str(&format!("<a href=\"#glyph-{i}\">{}</a>", escape(&g.name)));
    }
    out.push_str("</nav>\n");
    let svgs = crate::svg::write(doc);
    for (i, g) in report.glyphs.iter().enumerate() {
        out.push_str(&format!("<section id=\"glyph-{i}\">\n"));
        if let Some(svg) = svgs.get(i) {
            let svg = String::from_utf8_lossy(svg);
            // The page SVG starts with an XML declaration, which HTML does not take.
            let body = svg.find("<svg").and_then(|at| svg.get(at..)).unwrap_or(&svg);
            out.push_str(body);
        }
        out.push_str("<ul>\n");
        for p in g.problems.iter().take(MAX_REPORT_PROBLEMS) {
            out.push_str(&format!("<li>{}</li>\n", escape(&clip(p))));
        }
        let rest = g.problems.len().saturating_sub(MAX_REPORT_PROBLEMS);
        if rest > 0 {
            out.push_str(&format!("<li>and {rest} more</li>\n"));
        }
        out.push_str("</ul>\n</section>\n");
    }
    out.push_str("</body>\n</html>\n");
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    fn square(x: f64) -> Vec<Segment> {
        vec![
            Segment::Move([x, 0.0]),
            Segment::Line([x + 400.0, 0.0]),
            Segment::Cubic([x + 400.0, 300.0], [x + 300.0, 700.0], [x, 700.0]),
            Segment::Close,
        ]
    }

    fn glyph(name: &str) -> ReportGlyph {
        let drawing = |caption: &str, x: f64| ReportDrawing { caption: caption.into(), segments: square(x), note: None, highlights: vec![[x, 0.0]] };
        ReportGlyph {
            name: name.into(),
            drawings: vec![
                drawing("Regular", 0.0),
                drawing("Bold", 50.0),
                ReportDrawing { caption: "Halfway".into(), note: Some("These layers do not interpolate.".into()), ..ReportDrawing::default() },
            ],
            problems: vec!["A path in Bold starts at a different node than in Regular (score 0.5).".into()],
        }
    }

    fn report(glyphs: Vec<ReportGlyph>) -> InterpolationReport {
        InterpolationReport { title: "Interpolation report: Test".into(), glyphs }
    }

    #[test]
    fn one_page_per_problem_glyph_in_pdf_and_html() {
        let r = report(vec![glyph("A"), glyph("B&C")]);
        let pdf = write_interpolation_report(&r, ProofFormat::Pdf).unwrap();
        assert_eq!(pdf.pages, 2);
        let doc = lopdf::Document::load_mem(&pdf.files[0]).unwrap();
        assert_eq!(doc.get_pages().len(), 2);
        let html = String::from_utf8(write_interpolation_report(&r, ProofFormat::Html).unwrap().files[0].clone()).unwrap();
        assert_eq!(html.matches("<section").count(), 2, "{html}");
        assert!(html.contains("B&amp;C"), "names are escaped");
        assert!(!html.contains("<?xml"), "inline SVG has no XML declaration");
        assert!(html.contains("<li>A path in Bold starts"), "problems are listed as text");
        assert!(html.contains("These layers do not interpolate."), "the note stands in for the halfway drawing");
        let svg = write_interpolation_report(&r, ProofFormat::Svg).unwrap();
        assert_eq!(svg.files.len(), 2);
    }

    #[test]
    fn a_report_without_problems_says_so() {
        let r = report(Vec::new());
        let pdf = write_interpolation_report(&r, ProofFormat::Pdf).unwrap();
        assert_eq!(pdf.pages, 0);
        assert_eq!(lopdf::Document::load_mem(&pdf.files[0]).unwrap().get_pages().len(), 1, "one page with the sentence");
        let html = String::from_utf8(write_interpolation_report(&r, ProofFormat::Html).unwrap().files[0].clone()).unwrap();
        assert!(html.contains("No interpolation problems found.") && !html.contains("<section"), "{html}");
    }

    #[test]
    fn bad_reports_are_refused_and_odd_values_drawn_safely() {
        let mut g = glyph("A");
        g.drawings.clear();
        assert!(write_interpolation_report(&report(vec![g]), ProofFormat::Pdf).is_err());
        let mut g = glyph("A");
        g.drawings[0].segments.push(Segment::Line([f64::NAN, f64::INFINITY]));
        g.drawings[1].highlights.push([1e300, f64::NAN]);
        g.problems = vec!["word ".repeat(5_000); 300];
        let pdf = write_interpolation_report(&report(vec![g]), ProofFormat::Pdf).unwrap();
        assert_eq!(pdf.pages, 1);
    }

    #[test]
    fn long_text_wraps_at_the_width() {
        let lines = wrap(&"interpolation ".repeat(40), 9.0, 200.0);
        assert!(lines.len() > 1);
        assert!(lines.iter().all(|l| crate::helvetica::width(l, 9.0) <= 200.0));
    }
}
