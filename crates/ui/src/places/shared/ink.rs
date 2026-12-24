//! Drawing letters fast at any size.
//!
//! A letter is filled once ([`crate::canvas::paint::fill::nonzero`]: exact pixel coverage, overlaps filled once) and the
//! mesh is kept by outline, size, colour and place within a pixel. Drawing it again moves the kept mesh, so a frame
//! costs a fill only for the letters that changed. A letter keeps its place to a quarter of a pixel, which is what
//! judging space needs.

use std::cell::RefCell;
use std::collections::HashMap;

use craft::behavior::kurbo::{Affine, BezPath, PathEl};
use egui::{Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

use super::store::Drawn;

/// Most vertices of kept meshes; past it the meshes not drawn lately go.
const MAX_VERTICES: usize = 3_000_000;
/// The parts of a pixel a letter's place is kept to, across.
const PHASES: f32 = 4.0;
/// How far a line may lie beside its curve, in pixels.
const TOLERANCE: f64 = 0.06;
/// Most points an outline is flattened to.
const MAX_POINTS: usize = 200_000;
/// Farthest from its origin a letter is filled, in points.
const REACH: f32 = 16_384.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    drawn: u64,
    scale: u32,
    pixels: u32,
    phase: u8,
    colour: Color32,
}

struct Kept {
    mesh: Option<Mesh>,
    used: u64,
}

/// The kept meshes.
#[derive(Default)]
pub struct Ink {
    kept: RefCell<(HashMap<Key, Kept>, usize)>,
    pass: u64,
}

impl Ink {
    /// A new pass begins: what is over the budget and was not drawn in the last one goes.
    pub fn begin(&mut self) {
        let (kept, vertices) = self.kept.get_mut();
        if *vertices > MAX_VERTICES {
            let last = self.pass;
            kept.retain(|_, k| k.used >= last);
            *vertices = kept.values().map(|k| k.mesh.as_ref().map_or(0, |m| m.vertices.len())).sum();
        }
        self.pass += 1;
    }

    /// How many meshes are kept (tests).
    pub fn len(&self) -> usize {
        self.kept.borrow().0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Fills `letter` with its origin at `origin`, `scale` points per font unit.
    pub fn letter(&self, painter: &Painter, letter: &Drawn, origin: Pos2, scale: f32, colour: Color32) {
        if letter.outline.elements().is_empty() || !(scale.is_finite() && scale > 0.0 && origin.is_finite()) {
            return;
        }
        if let Some(bounds) = letter.bounds {
            let on = Rect::from_two_pos(
                origin + vec2(bounds.x0 as f32 * scale, -bounds.y0 as f32 * scale),
                origin + vec2(bounds.x1 as f32 * scale, -bounds.y1 as f32 * scale),
            );
            if !painter.clip_rect().intersects(on.expand(1.0)) {
                return;
            }
        }
        let pixels = painter.pixels_per_point();
        let steps = (origin.x * pixels * PHASES).round();
        let phase = steps.rem_euclid(PHASES);
        let x = (steps - phase) / PHASES / pixels;
        let y = (origin.y * pixels).round() / pixels;
        let key = Key { drawn: letter.id, scale: scale.to_bits(), pixels: pixels.to_bits(), phase: phase as u8, colour };
        let mut kept = self.kept.borrow_mut();
        let (meshes, vertices) = &mut *kept;
        let entry = meshes.entry(key).or_insert_with(|| {
            let mesh = fill(&letter.outline, scale, phase / PHASES / pixels, colour, pixels);
            *vertices += mesh.as_ref().map_or(0, |m| m.vertices.len());
            Kept { mesh, used: 0 }
        });
        entry.used = self.pass;
        if let Some(mesh) = &entry.mesh {
            let mut mesh = mesh.clone();
            mesh.translate(vec2(x, y));
            painter.add(Shape::mesh(mesh));
        }
    }

    /// Draws the outline of `letter` as a line.
    pub fn outline(&self, painter: &Painter, letter: &Drawn, origin: Pos2, scale: f32, stroke: Stroke) {
        for contour in contours(&letter.outline, scale, 0.0) {
            let points = contour.iter().map(|p| *p + origin.to_vec2()).collect();
            painter.add(Shape::line(points, stroke));
        }
    }
}

fn fill(outline: &BezPath, scale: f32, shift: f32, colour: Color32, pixels: f32) -> Option<Mesh> {
    let reach = Rect::from_center_size(Pos2::ZERO, egui::Vec2::splat(2.0 * REACH));
    crate::canvas::paint::fill::nonzero(&contours(outline, scale, shift), reach, colour, pixels)
}

/// The contours of `outline` as polylines in points, y down, moved `shift` to the right; the last point is the first.
fn contours(outline: &BezPath, scale: f32, shift: f32) -> Vec<Vec<Pos2>> {
    let map = Affine::new([f64::from(scale), 0.0, 0.0, -f64::from(scale), f64::from(shift), 0.0]);
    let path = map * outline.clone();
    let mut out: Vec<Vec<Pos2>> = Vec::new();
    let mut count = 0usize;
    glyphcraft_geom::flatten(&path, TOLERANCE, |el| {
        count += 1;
        if count > MAX_POINTS {
            return;
        }
        match el {
            PathEl::MoveTo(p) => out.push(vec![pos2(p.x as f32, p.y as f32)]),
            PathEl::LineTo(p) => {
                if let Some(c) = out.last_mut() {
                    c.push(pos2(p.x as f32, p.y as f32));
                }
            }
            PathEl::ClosePath => {
                if let Some(c) = out.last_mut()
                    && let Some(first) = c.first().copied()
                {
                    c.push(first);
                }
            }
            _ => {}
        }
    });
    out.retain(|c| c.len() > 2 && c.iter().all(|p| p.is_finite()));
    out
}
