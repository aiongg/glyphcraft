//! What the pages with one glyph each ([`crate::Sheet::GlyphPerPage`]) show, and the drawings a caller gives for them.

use crate::font::{El, Outline};
use crate::page::{Anchor, Ink, Item};
use crate::vector::Segment;

/// Half the width of an anchor's diamond, in points.
const ANCHOR: f64 = 3.0;
/// The color of anchors.
const ANCHOR_INK: Ink = Ink::Rgb([0xc2, 0x6a, 0x00]);

/// The parts of a page with one glyph. The default is the whole page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlyphPage {
    /// The glyph is filled; otherwise it is a light fill with a contour.
    pub filled: bool,
    /// Point marks and handles.
    pub nodes: bool,
    /// The coordinates beside the points on the curve.
    pub coordinates: bool,
    /// The anchors of the drawings given ([`GlyphDrawing::anchors`]), with their names.
    pub anchors: bool,
    /// The lines of the heights and of the two sides.
    pub metrics: bool,
    /// The name, code point and measures under the drawing, and the small copy of the glyph.
    pub names: bool,
}

impl Default for GlyphPage {
    fn default() -> Self {
        Self { filled: false, nodes: true, coordinates: true, anchors: true, metrics: true, names: true }
    }
}

/// A glyph as it was drawn, shown in place of the compiled outline: its own points and anchors.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphDrawing {
    /// The glyph's name in the compiled font.
    pub glyph: String,
    /// In font units, y up.
    pub outline: Vec<Segment>,
    /// Name and place in font units.
    pub anchors: Vec<(String, [f64; 2])>,
}

/// `drawing` as the outline of a glyph with this advance. Segments with a number that is not finite are left out.
pub(crate) fn outline(drawing: &GlyphDrawing, advance: f64) -> Outline {
    let point = |p: [f64; 2]| {
        let [x, y] = p.map(|v| v as f32);
        (x.is_finite() && y.is_finite()).then_some((x, y))
    };
    let mut els = Vec::with_capacity(drawing.outline.len());
    let mut bounds: Option<[f64; 4]> = None;
    for segment in &drawing.outline {
        let mut take = |x: f32, y: f32| {
            let (x, y) = (f64::from(x), f64::from(y));
            bounds = Some(bounds.map_or([x, y, x, y], |[a, b, c, d]| [a.min(x), b.min(y), c.max(x), d.max(y)]));
        };
        let el = match *segment {
            Segment::Move(p) => point(p).map(|(x, y)| {
                take(x, y);
                El::Move(x, y)
            }),
            Segment::Line(p) => point(p).map(|(x, y)| {
                take(x, y);
                El::Line(x, y)
            }),
            Segment::Quad(c, p) => point(c).zip(point(p)).map(|((cx, cy), (x, y))| {
                take(cx, cy);
                take(x, y);
                El::Quad(cx, cy, x, y)
            }),
            Segment::Cubic(a, b, p) => point(a).zip(point(b)).zip(point(p)).map(|(((ax, ay), (bx, by)), (x, y))| {
                take(ax, ay);
                take(bx, by);
                take(x, y);
                El::Cubic(ax, ay, bx, by, x, y)
            }),
            Segment::Close => Some(El::Close),
        };
        els.extend(el);
    }
    Outline { els, advance, bounds }
}

/// A diamond with its name for each anchor; `at` maps font units to the page.
pub(crate) fn anchors(drawing: &GlyphDrawing, at: &impl Fn(f64, f64) -> [f64; 2], items: &mut Vec<Item>) {
    for (name, [x, y]) in drawing.anchors.iter().filter(|(_, [x, y])| x.is_finite() && y.is_finite()) {
        let [px, py] = at(*x, *y);
        let corners = [[px, py - ANCHOR], [px + ANCHOR, py], [px, py + ANCHOR], [px - ANCHOR, py]];
        for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            items.push(Item::Line { from: *from, to: *to, ink: ANCHOR_INK });
        }
        items.push(Item::Label { x: px + ANCHOR + 1.5, y: py + 2.0, size: 6.0, text: name.clone(), anchor: Anchor::Start, ink: ANCHOR_INK });
    }
}
