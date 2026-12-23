//! The nonzero fill of flattened contours with soft edges: one mesh of rectangles on the pixel grid, each in the
//! colour times the share of its pixels the outline covers.
//!
//! Each pixel row is sampled along [`LINES`] lines, all at once where no edge begins, ends or crosses another. The
//! spans a line has inside the outline are exact, so overlapping contours are filled once and counters stay open.
//! Equal neighbours, along a row and from row to row, are one rectangle, and rectangles meet on pixel borders, so no
//! seam shows between them.

use egui::{Color32, Mesh, Pos2, Rect, pos2};

/// Lines sampled in each pixel row.
const LINES: usize = 4;
/// How far the last line of a row lies below its first, in rows.
const LAST: f32 = (LINES - 1) as f32 / LINES as f32;
/// Most pixel rows one fill has; a taller one is drawn in larger pixels.
const MAX_ROWS: f32 = 4_096.0;
/// Most crossings of an edge with a sample line one fill works out; an outline with more is drawn in larger pixels.
const MAX_CROSSINGS: f32 = 400_000.0;

/// An edge, top end first, with its winding: +1 when the contour runs down it.
#[derive(Clone, Copy)]
struct Edge {
    top: Pos2,
    bottom: Pos2,
    /// How far x moves per unit of y.
    slope: f32,
    winding: i32,
}

/// Where an edge crosses a sample line.
#[derive(Clone, Copy)]
struct Crossing {
    x: f32,
    slope: f32,
    winding: i32,
}

/// A rectangle of one row: its columns, its opacity and its first vertex.
#[derive(Clone, Copy)]
struct Run {
    from: i32,
    to: i32,
    alpha: u8,
    base: u32,
}

/// The nonzero fill of the closed ones of `contours` (screen points, the last the same as the first) inside `clip`,
/// for a screen of `pixels_per_point`; `None` when nothing is filled. A contour with a point that is not finite is
/// left out.
pub fn nonzero(contours: &[Vec<Pos2>], clip: Rect, colour: Color32, pixels_per_point: f32) -> Option<Mesh> {
    let mut edges = edges(contours);
    let top = edges.iter().map(|e| e.top.y).fold(f32::INFINITY, f32::min).max(clip.top());
    let bottom = edges.iter().map(|e| e.bottom.y).fold(f32::NEG_INFINITY, f32::max).min(clip.bottom());
    if !(top.is_finite() && bottom.is_finite() && bottom > top) {
        return None;
    }
    let mut pixel = if pixels_per_point.is_finite() && pixels_per_point > 0.0 { 1.0 / pixels_per_point } else { 1.0 };
    // Larger pixels are whole multiples, so they lie on the grid too.
    let height: f32 = edges.iter().map(|e| (e.bottom.y.min(bottom) - e.top.y.max(top)).max(0.0)).sum();
    let least = ((bottom - top) / MAX_ROWS).max(height * LINES as f32 / MAX_CROSSINGS);
    pixel *= (least / pixel).ceil().max(1.0);
    if !(pixel.is_finite() && pixel > 0.0) {
        return None;
    }
    for e in &mut edges {
        (e.top, e.bottom) = (pos2(e.top.x / pixel, e.top.y / pixel), pos2(e.bottom.x / pixel, e.bottom.y / pixel));
    }
    edges.sort_unstable_by(|a, b| a.top.y.total_cmp(&b.top.y));
    let (left, right) = ((clip.left() / pixel).floor(), (clip.right() / pixel).ceil());
    let first = (top / pixel).floor();
    let rows = ((bottom / pixel).ceil() - first).clamp(0.0, MAX_ROWS + 2.0) as usize;

    let mut mesh = Mesh::default();
    let mut coming = edges.into_iter().peekable();
    // The edges a line can cross: those that begin above it and have not ended.
    let mut open: Vec<Edge> = Vec::new();
    let mut crossings: Vec<Crossing> = Vec::new();
    // By how much the covered share changes at a column.
    let mut changes: Vec<(i32, f32)> = Vec::new();
    let (mut above, mut runs): (Vec<Run>, Vec<Run>) = (Vec::new(), Vec::new());
    for row in 0..rows {
        let y0 = first + row as f32;
        changes.clear();
        for line in 0..LINES {
            let y = y0 + (line as f32 + 0.5) / LINES as f32;
            while let Some(edge) = coming.next_if(|e| e.top.y <= y) {
                open.push(edge);
            }
            open.retain(|e| e.bottom.y > y);
            crossings.clear();
            crossings.extend(open.iter().map(|e| Crossing { x: e.top.x + (y - e.top.y) * e.slope, slope: e.slope, winding: e.winding }));
            crossings.sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
            if line == 0 {
                let last = y + LAST;
                let whole = coming.peek().is_none_or(|e| e.top.y > last) && open.iter().all(|e| e.bottom.y > last);
                if whole && crossings.is_sorted_by(|a, b| a.x + a.slope * LAST <= b.x + b.slope * LAST) {
                    spans(&crossings, |c, share| change_row(&mut changes, c, share, [left, right]));
                    break;
                }
            }
            spans(&crossings, |c, share| change(&mut changes, c.x.max(left).min(right), share / LINES as f32));
        }
        changes.sort_unstable_by_key(|c| c.0);
        runs.clear();
        row_runs(&changes, &mut runs);
        draw_row(&mut mesh, &above, &mut runs, [y0 * pixel, (y0 + 1.0) * pixel], pixel, colour);
        std::mem::swap(&mut above, &mut runs);
    }
    (!mesh.is_empty()).then_some(mesh)
}

fn edges(contours: &[Vec<Pos2>]) -> Vec<Edge> {
    let mut edges = Vec::with_capacity(contours.iter().map(Vec::len).sum());
    for contour in contours.iter().filter(|c| c.first() == c.last() && c.iter().all(|p| p.is_finite())) {
        for (&a, &b) in contour.iter().zip(contour.iter().skip(1)) {
            let slope = (b.x - a.x) / (b.y - a.y);
            if a.y < b.y {
                edges.push(Edge { top: a, bottom: b, slope, winding: 1 });
            } else if b.y < a.y {
                edges.push(Edge { top: b, bottom: a, slope, winding: -1 });
            }
        }
    }
    edges
}

/// The ends of the spans inside the outline: `end` gets the crossing each begins at with 1 and the one it ends at
/// with -1.
fn spans(crossings: &[Crossing], mut end: impl FnMut(&Crossing, f32)) {
    let mut winding = 0;
    for c in crossings {
        let was = winding;
        winding += c.winding;
        if was == 0 {
            end(c, 1.0);
        } else if winding == 0 {
            end(c, -1.0);
        }
    }
}

/// [`change`] on every line of a row for an edge that runs through all of it, `c` its crossing with the first.
fn change_row(changes: &mut Vec<(i32, f32)>, c: &Crossing, share: f32, [left, right]: [f32; 2]) {
    if c.x.floor() == (c.x + c.slope * LAST).floor() {
        // Within one column the lines add up to their middle.
        change(changes, (c.x + c.slope * LAST / 2.0).max(left).min(right), share);
        return;
    }
    for line in 0..LINES {
        let x = c.x + c.slope * line as f32 / LINES as f32;
        change(changes, x.max(left).min(right), share / LINES as f32);
    }
}

/// Everything right of `x` is covered by `share` more: the pixel `x` lies in by the part of it right of `x`.
fn change(changes: &mut Vec<(i32, f32)>, x: f32, share: f32) {
    let column = x.floor();
    let part = x - column;
    changes.push((column as i32, share * (1.0 - part)));
    changes.push(((column as i32).saturating_add(1), share * part));
}

/// The runs of equal opacity that `changes`, sorted by column, add up to.
fn row_runs(changes: &[(i32, f32)], runs: &mut Vec<Run>) {
    let mut covered = 0.0;
    let mut run = Run { from: 0, to: 0, alpha: 0, base: 0 };
    for group in changes.chunk_by(|a, b| a.0 == b.0) {
        let Some(&(column, _)) = group.first() else { continue };
        covered += group.iter().map(|c| c.1).sum::<f32>();
        let alpha = (covered * 255.0).round() as u8;
        if alpha == run.alpha {
            continue;
        }
        if run.alpha > 0 {
            runs.push(Run { to: column, ..run });
        }
        run = Run { from: column, to: column, alpha, base: 0 };
    }
}

/// Adds the rectangles of a row from `y0` to `y1`; one that continues a rectangle of the row `above` makes that one
/// taller.
fn draw_row(mesh: &mut Mesh, above: &[Run], runs: &mut [Run], [y0, y1]: [f32; 2], pixel: f32, colour: Color32) {
    let mut above = above.iter().peekable();
    for run in runs {
        while above.next_if(|a| a.from < run.from).is_some() {}
        if let Some(a) = above.next_if(|a| (a.from, a.to, a.alpha) == (run.from, run.to, run.alpha)) {
            run.base = a.base;
            for v in mesh.vertices.iter_mut().skip(a.base as usize + 2).take(2) {
                v.pos.y = y1;
            }
            continue;
        }
        let Ok(base) = u32::try_from(mesh.vertices.len()) else { return };
        run.base = base;
        let ink = if run.alpha == u8::MAX { colour } else { colour.gamma_multiply(f32::from(run.alpha) / 255.0) };
        let (x0, x1) = (run.from as f32 * pixel, run.to as f32 * pixel);
        for p in [pos2(x0, y0), pos2(x1, y0), pos2(x1, y1), pos2(x0, y1)] {
            mesh.colored_vertex(p, ink);
        }
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use egui::{Color32, Mesh, Pos2, Rect, pos2};

    use super::{MAX_CROSSINGS, nonzero};

    const CLIP: Rect = Rect { min: Pos2::ZERO, max: pos2(100.0, 100.0) };

    fn square(from: f32, to: f32, clockwise: bool) -> Vec<Pos2> {
        let mut points = vec![pos2(from, from), pos2(to, from), pos2(to, to), pos2(from, to), pos2(from, from)];
        if !clockwise {
            points.reverse();
        }
        points
    }

    /// The opacity at `p`, which at most one rectangle covers.
    fn alpha(mesh: &Mesh, p: Pos2) -> u8 {
        let over: Vec<u8> = mesh.vertices.chunks(4).filter(|q| Rect::from_min_max(q[0].pos, q[2].pos).contains(p)).map(|q| q[0].color.a()).collect();
        assert!(over.len() <= 1, "rectangles overlap at {p:?}");
        over.first().copied().unwrap_or(0)
    }

    /// An edge through the middle of a pixel covers half of it, at 1x and 2x; the inside is solid, also where
    /// contours overlap or share that edge; a counter stays open.
    #[test]
    fn edges_are_soft_overlaps_solid_and_counters_open() {
        for density in [1.0_f32, 2.0] {
            let px = 1.0 / density;
            let edge = 10.0 + px / 2.0;
            let glyph =
                [square(edge, 40.0, true), square(20.0, 30.0, false), square(60.0 + px / 2.0, 80.0, true), square(60.0 + px / 2.0, 90.0, true)];
            let mesh = nonzero(&glyph, CLIP, Color32::BLACK, density).unwrap();
            let at = |x: f32, y: f32| alpha(&mesh, pos2(x + px / 2.0, y + px / 2.0));
            let half = 127..=128;
            assert!(half.contains(&at(10.0, 15.0)) && half.contains(&at(15.0, 10.0)), "half a pixel at the left and the top");
            assert_eq!([at(10.0 - px, 15.0), at(10.0 + px, 15.0), at(40.0 - px, 15.0), at(40.0, 15.0)], [0, 255, 255, 0]);
            assert_eq!([at(20.0 - px, 25.0), at(20.0, 25.0), at(25.0, 25.0), at(30.0, 25.0)], [255, 0, 0, 255], "the counter");
            assert!(half.contains(&at(60.0, 70.0)), "an edge two contours share is as soft as one");
            assert_eq!([at(70.0, 70.0), at(80.0, 80.0), at(85.0, 70.0)], [255; 3], "the overlap and its far side");
        }
    }

    /// A slanted edge passes through many opacities, and nothing outside the clip is drawn.
    #[test]
    fn slants_are_graded_and_the_clip_holds() {
        let wedge = vec![pos2(-50.0, -50.0), pos2(10.0, -50.0), pos2(30.0, 150.0), pos2(-50.0, 150.0), pos2(-50.0, -50.0)];
        let mesh = nonzero(&[wedge], CLIP, Color32::BLACK, 1.0).unwrap();
        assert!(mesh.vertices.iter().all(|v| CLIP.contains(v.pos)));
        let mut levels: Vec<u8> = mesh.vertices.iter().map(|v| v.color.a()).collect();
        levels.sort_unstable();
        levels.dedup();
        assert!(levels.len() > 8, "{levels:?}");
        assert_eq!((alpha(&mesh, pos2(0.5, 50.5)), alpha(&mesh, pos2(40.5, 50.5))), (255, 0));
    }

    /// An outline with too many edges is drawn in larger pixels, and one that is not finite or far too large not at
    /// all or in part, without a panic.
    #[test]
    fn work_is_bounded() {
        let zigzag: Vec<Pos2> = (0..=97 * 1_000).map(|i| pos2((i % 97) as f32, if i % 2 == 0 { 0.0 } else { 99.0 })).collect();
        let mesh = nonzero(&[zigzag], CLIP, Color32::BLACK, 2.0).unwrap();
        assert!((mesh.vertices.len() as f32) < MAX_CROSSINGS / 10.0, "{}", mesh.vertices.len());
        assert!(nonzero(&[vec![pos2(0.0, 0.0), pos2(f32::NAN, 9.0), pos2(9.0, 9.0), pos2(0.0, 0.0)]], CLIP, Color32::BLACK, 1.0).is_none());
        for size in [1e9, 1e30, f32::MAX] {
            for clip in [CLIP, Rect::EVERYTHING] {
                nonzero(&[square(-size, size, true)], clip, Color32::BLACK, 1.0);
            }
        }
        assert!(nonzero(&[square(1.0, 9.0, true)[..4].to_vec()], CLIP, Color32::BLACK, 1.0).is_none(), "an open contour");
        assert!(nonzero(&[square(1.0, 9.0, true)], CLIP, Color32::BLACK, 0.0).is_some(), "an unknown density is one pixel a point");
    }
}
