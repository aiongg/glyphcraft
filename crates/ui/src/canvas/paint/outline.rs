//! The edited side's outline: the composite (`compositing.shapesCombineInOrder`) in the foreground stroke colour and,
//! under it, when strokes or masks make it differ, the paths as drawn in light grey (`stroke.display`,
//! `mask.display`). Fill Preview fills its closed contours, without the open corners an export erases, while the Text,
//! Hand or Zoom tool is active, without a stroke, as the glyphs of the text around it are; `Tokens::hollow` tints them
//! otherwise. Where super-smooth nodes make it differ, the path through the nodes as drawn lies under it as a thin gray line,
//! while nodes show. Open paths have no inside: they keep their stroke, except in text mode.

use craft::behavior::kurbo::{BezPath, PathEl};
use egui::{Shape, Stroke};

use super::super::layers::PaintCx;
use super::nodes::drawn_paths;
use super::{fill_shapes, outline_shapes};

pub fn paint(cx: &PaintCx<'_>) {
    cx.painter.extend(shapes(cx));
}

pub fn shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    let Some(glyph) = cx.glyph() else { return Vec::new() };
    let t = cx.tokens;
    let mut out = Vec::new();
    let stroke = Stroke::new(t.outline_width, t.outline);
    if cx.filled() {
        out.extend(fill_shapes(cx, glyph.fill.as_ref().unwrap_or(&glyph.outline), t.outline));
        if !cx.text.text_mode {
            out.extend(outline_shapes(cx, &open(&glyph.outline), stroke));
        }
        return out;
    }
    if let Some(source) = &glyph.source {
        out.extend(outline_shapes(cx, source, Stroke::new(t.source_outline_width, t.source_outline)));
    }
    if let Some(mark) = &t.hollow {
        out.extend(fill_shapes(cx, glyph.fill.as_ref().unwrap_or(&glyph.outline), mark.glyph));
    }
    out.extend(drawn_paths(cx));
    out.extend(outline_shapes(cx, &glyph.outline, stroke));
    out
}

/// The contours of `path` that do not close.
fn open(path: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut contour: Vec<PathEl> = Vec::new();
    for el in path.elements() {
        match el {
            PathEl::MoveTo(_) => {
                out.extend(contour.drain(..));
                contour.push(*el);
            }
            PathEl::ClosePath => contour.clear(),
            _ if contour.is_empty() => {}
            _ => contour.push(*el),
        }
    }
    out.extend(contour);
    out
}
