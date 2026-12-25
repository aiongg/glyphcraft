//! The direction of the paths (View › Nodes › Path Direction): a filled arrowhead in the middle of every segment of the
//! edited layer, in the color of the handles. A path that runs the other way than in the other masters
//! (`Unlike::Direction`) has its arrowheads in `Hollow::warn`, whether the others show or not.

use egui::{Color32, Pos2, Shape, Stroke, Vec2};
use glyphcraft_engine::model::Shape as ModelShape;
use glyphcraft_geom::{Segment, segments};

use super::super::Unlike;
use super::super::layers::PaintCx;

/// Segments shorter than this on the screen, in points, have no arrowhead.
const SHORTEST: f32 = 48.0;
/// The arrowhead, in points from the middle of the segment: its tip, its back and half its height.
const TIP: f32 = 4.0;
const BACK: f32 = 3.0;
const HALF: f32 = 3.5;
/// The pieces in which a curve is measured.
const STEPS: u8 = 24;

pub fn paint(cx: &PaintCx<'_>) {
    cx.painter.extend(shapes(cx));
}

pub fn shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    let turned = match cx.display.unlike {
        Some(Unlike::Direction { shape }) => Some(shape),
        _ => None,
    };
    let Some(glyph) = cx.glyph().filter(|_| cx.display.path_direction || turned.is_some()) else { return Vec::new() };
    let mark = cx.tokens.hollow;
    let mut out = Vec::new();
    for (number, shape) in glyph.layer.shapes.iter().enumerate() {
        let ModelShape::Path(path) = shape else { continue };
        let warns = turned == Some(number);
        if !(cx.display.path_direction || warns) {
            continue;
        }
        let color = mark.map_or(cx.tokens.node_handle, |mark| if warns { mark.warn } else { mark.handle });
        let found = segments(&path.resolved().node_points(), path.closed);
        out.extend(found.iter().filter_map(|segment| middle(cx, segment)).map(|(at, d)| arrowhead(at, d, color)));
    }
    out
}

/// The middle of `segment` on the screen and the direction there; `None` when it is too short.
fn middle(cx: &PaintCx<'_>, segment: &Segment) -> Option<(Pos2, Vec2)> {
    let steps = if segment.is_line() { 1 } else { STEPS };
    let line: Vec<Pos2> =
        (0..=steps).map(|n| segment.eval(f64::from(n) / f64::from(steps)).map(|p| cx.camera.to_screen(p))).collect::<Option<_>>()?;
    let pairs = || line.iter().zip(line.iter().skip(1)).map(|(a, b)| (*a, *b - *a));
    let length: f32 = pairs().map(|(_, step)| step.length()).sum();
    if !length.is_finite() || length < SHORTEST {
        return None;
    }
    let mut left = length / 2.0;
    for (from, step) in pairs() {
        let long = step.length();
        if long > 0.0 && left <= long {
            return Some((from + step * (left / long), step / long));
        }
        left -= long;
    }
    None
}

fn arrowhead(at: Pos2, d: Vec2, color: Color32) -> Shape {
    let side = Vec2::new(-d.y, d.x) * HALF;
    let back = at - d * BACK;
    Shape::convex_polygon(vec![at + d * TIP, back + side, back - side], color, Stroke::NONE)
}
