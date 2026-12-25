//! Display aids in front of the outline: the ghost outline, Tunni lines, curve tension, node indexes, curve lengths,
//! the metrics beam and the Lock Outline badge. The switches are `shell::overlays`.
//!
//! | Aid | Drawn as |
//! |---|---|
//! | ghost outline | the shapes a running drag changes, as they were when it began, `ghost` |
//! | Tunni lines | a dashed line joining the ends of a curve's handles and a dot where the lines through them meet, `tunni` |
//! | tension | each handle's length as a share of the distance to that meeting point, beside the handle, `tension` |
//! | curve length | the arc length beside the middle of each curve segment, `curve_length` |
//! | curvature comb | teeth across each curve, `comb_tooth`, the line along their tips and a dot where the curvature jumps at a smooth node, `comb` |
//! | indexes | nodes, segments, paths, components and anchors numbered in the colour of what they number |
//! | metrics beam | a line across the canvas with the sidebearings measured on it, `beam` and `beam_label` |
//! | Lock Outline | a framed badge in the canvas's top right corner, `lock_badge` |

use egui::{Align2, Color32, Pos2, Rect, Shape, Stroke, StrokeKind};
use glyphcraft_geom::Point;
use glyphcraft_tools::aids::{Aid, AidSet, IndexKind, Indexes, Step, Tooth, layer_aids};

use super::tokens::OverlayTokens;
use super::{Drawn, num};
use crate::canvas::layers::PaintCx;

/// Most path elements the ghost outline holds.
pub const MAX_GHOST_ELEMENTS: usize = 200_000;

/// Where a label sits beside its point.
#[derive(Clone, Copy)]
enum Offset {
    AboveRight,
    BelowRight,
    BelowLeft,
    Center,
}

pub fn aids(cx: &PaintCx<'_>) {
    aid_shapes(cx).paint(cx);
}

pub fn aid_shapes(cx: &PaintCx<'_>) -> Drawn {
    let mut out = Drawn::default();
    let t = cx.tokens.overlays;
    let data = cx.overlays.data;
    if let Some(ghost) = &data.ghost {
        out.shapes.extend(crate::canvas::paint::outline_shapes(cx, ghost, Stroke::new(t.ghost_width, t.ghost)));
    }
    let Some(glyph) = cx.glyph() else { return out };
    let sw = &data.switches;
    let set = AidSet {
        tunni: sw.tunni_lines,
        tension: sw.curve_tension,
        length: sw.curve_length,
        indexes: Indexes {
            contours: sw.indexes.contours,
            segments: sw.indexes.segments,
            points: sw.indexes.points,
            components: sw.indexes.components,
            anchors: sw.indexes.anchors,
        },
        comb: sw.curvature.then_some(None),
        beam: data.beam,
    };
    // A component's index sits at the centre of its outline; the canvas model keeps one mark per component.
    let centers: Vec<Option<Point>> = glyph
        .components
        .iter()
        .map(|m| Some(m).filter(|m| !m.outline.elements().is_empty()).map(|m| glyphcraft_geom::Shape::bounding_box(&m.outline).center()))
        .collect();
    for aid in layer_aids(&glyph.layer, &centers, &glyph.outline, glyph.width, &set) {
        match aid {
            Aid::Tunni { from, to, point, .. } => tunni(cx, &mut out, from, to, point, &t),
            Aid::Tension { at, percent, .. } => label(cx, &mut out, at, Offset::AboveRight, format!("{}%", num(percent.round())), t.tension),
            Aid::Length { at, value, .. } => label(cx, &mut out, at, Offset::AboveRight, num((value * 10.0).round() / 10.0), t.curve_length),
            Aid::Index { kind, at, text } => {
                let (offset, color) = match kind {
                    IndexKind::Contour => (Offset::BelowLeft, t.index_contour),
                    IndexKind::Segment => (Offset::BelowRight, t.index_segment),
                    IndexKind::Point => (Offset::AboveRight, t.index_point),
                    IndexKind::Component => (Offset::Center, t.index_component),
                    IndexKind::Anchor => (Offset::BelowRight, t.index_anchor),
                };
                label(cx, &mut out, at, offset, text, color);
            }
            Aid::Beam { y, left, right } => beam(cx, &mut out, glyph.width, y, left.zip(right), &t),
            Aid::Comb { teeth, steps, .. } => comb(cx, &mut out, &teeth, &steps, &t, (glyph.ascender - glyph.descender) * LONGEST_TOOTH),
        }
    }
    if sw.lock_outline {
        let at = Pos2::new(cx.rect.right() - t.lock_badge_margin, cx.rect.top() + t.lock_badge_margin);
        out.label(at, Align2::RIGHT_TOP, cx.overlays.words.locked.as_str().to_string(), t.aid_label_size, t.lock_badge);
        // The frame around the badge's text, sized from the label's length.
        let width = cx.overlays.words.locked.as_str().chars().map(|c| if c.is_ascii() { 0.6 } else { 1.0 }).sum::<f32>() * t.aid_label_size;
        let frame = Rect::from_min_max(Pos2::new(at.x - width, at.y), Pos2::new(at.x, at.y + t.aid_label_size * 1.3)).expand(t.aid_label_gap / 2.0);
        out.shapes.push(Shape::rect_stroke(frame, 2.0, Stroke::new(1.0, t.lock_badge), StrokeKind::Outside));
    }
    out
}

/// The dashed line between the ends of a cubic's handles and the dot where the lines through its handles meet.
fn tunni(cx: &PaintCx<'_>, out: &mut Drawn, from: Point, to: Point, point: Option<Point>, t: &OverlayTokens) {
    let (Some(a), Some(b)) = (screen(cx, from), screen(cx, to)) else { return };
    let stroke = Stroke::new(cx.tokens.handle_line_width, t.tunni);
    let dash = cx.tokens.handle_radius * 2.0;
    out.shapes.extend(Shape::dashed_line(&[a, b], stroke, dash, dash));
    if let Some(p) = point.and_then(|p| screen(cx, p)) {
        out.shapes.push(Shape::circle_filled(p, cx.tokens.handle_radius, t.tunni));
    }
}

/// The longest tooth of the comb, as a part of the height from the descender to the ascender: at a tight corner of a few
/// units it would reach across the canvas and hide the letter.
const LONGEST_TOOTH: f64 = 0.12;

/// The tip of the tooth from `on` to `tip`, no further away than `longest`.
pub(super) fn tooth_end(on: Point, tip: Point, longest: f64) -> Point {
    let length = (tip - on).hypot();
    if length > longest && longest > 0.0 { on + (tip - on) * (longest / length) } else { tip }
}

/// The comb of one path: a line along the tips of each segment's teeth.
fn comb(cx: &PaintCx<'_>, out: &mut Drawn, teeth: &[Tooth], steps: &[Step], t: &OverlayTokens, longest: f64) {
    let width = cx.tokens.handle_line_width;
    for segment in teeth.chunk_by(|a, b| a.segment == b.segment) {
        let ends: Vec<(Pos2, Pos2)> =
            segment.iter().filter_map(|tooth| Some((screen(cx, tooth.on)?, screen(cx, tooth_end(tooth.on, tooth.tip, longest))?))).collect();
        out.shapes.extend(ends.iter().map(|(on, tip)| Shape::line_segment([*on, *tip], Stroke::new(width, t.comb_tooth))));
        out.shapes.push(Shape::line(ends.into_iter().map(|(_, tip)| tip).collect(), Stroke::new(width, t.comb)));
    }
    let jumps = steps.iter().filter_map(|step| screen(cx, step.at));
    out.shapes.extend(jumps.map(|at| Shape::circle_filled(at, cx.tokens.handle_radius, t.comb)));
}

/// The beam at height `y` with the sidebearings measured where it meets the outline, each centred over its gap.
fn beam(cx: &PaintCx<'_>, out: &mut Drawn, width: f64, y: f64, sides: Option<(f64, f64)>, t: &OverlayTokens) {
    let left_end = cx.camera.to_font(cx.rect.left_center());
    let right_end = cx.camera.to_font(cx.rect.right_center());
    if let (Some(a), Some(b)) = (screen(cx, Point::new(left_end.x.min(right_end.x), y)), screen(cx, Point::new(left_end.x.max(right_end.x), y))) {
        out.shapes.push(Shape::line_segment([a, b], Stroke::new(t.beam_width, t.beam)));
    }
    let Some((lsb, rsb)) = sides else { return };
    for (x, value) in [(lsb / 2.0, lsb), (width - rsb / 2.0, rsb)] {
        if let Some(at) = screen(cx, Point::new(x, y)) {
            out.label(at, Align2::CENTER_BOTTOM, num(value), t.beam_label_size, t.beam_label);
        }
    }
}

/// One label beside the font point `p`. Labels off the canvas are skipped.
fn label(cx: &PaintCx<'_>, out: &mut Drawn, p: Point, offset: Offset, text: String, color: Color32) {
    let t = cx.tokens.overlays;
    let Some(at) = screen(cx, p) else { return };
    if !cx.rect.expand(t.aid_label_size * 4.0).contains(at) {
        return;
    }
    let d = t.aid_label_gap;
    let (at, align) = match offset {
        Offset::AboveRight => (at + egui::vec2(d, -d), Align2::LEFT_BOTTOM),
        Offset::BelowRight => (at + egui::vec2(d, d), Align2::LEFT_TOP),
        Offset::BelowLeft => (at + egui::vec2(-d, d), Align2::RIGHT_TOP),
        Offset::Center => (at, Align2::CENTER_CENTER),
    };
    out.label(at, align, text, t.aid_label_size, color);
}

fn screen(cx: &PaintCx<'_>, p: Point) -> Option<Pos2> {
    crate::canvas::paint::screen(cx, [p.x, p.y])
}
