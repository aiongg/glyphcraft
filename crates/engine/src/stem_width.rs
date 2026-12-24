//! How thick a letter's strokes are, as one number, read from the outline alone. It works for any script and for a
//! calculated weight as well as for a drawn one, and it changes evenly with the weight, so that a weight can be looked
//! up by it (`cmd/weight_stems.rs`). For every stem of a drawing with its edges see `autometer.measure`.
//!
//! The outline is cut at several heights. At each the widest filled stretch counts, unless it is so wide that it is a
//! bar or a whole letter; the number is the middle one of these. A letter without upright strokes (一) is measured the
//! other way, from bottom to top.

use glyphcraft_geom::{BezPath, PathEl, Point, Shape as _};

/// How far a line may lie beside its curve, in font units.
const TOLERANCE: f64 = 0.1;
/// Most lines of an outline that is measured.
const MAX_LINES: usize = 50_000;
/// The parts of the letter's height that are looked at, of [`PARTS`].
const FROM: usize = 5;
const TO: usize = 15;
const PARTS: usize = 20;
/// A stretch wider than this part of the em is a bar or a whole letter, not a stroke.
const WIDEST: f64 = 0.28;

/// Which strokes of a letter are measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strokes {
    /// Those that run up and down.
    Upright,
    /// Those that run left and right.
    Lying,
}

/// The strokes that say how thick the letter is, with their width; `None` for one without strokes.
pub fn usual(outline: &BezPath, em: f64) -> Option<(Strokes, f64)> {
    let of = |strokes| width(outline, em, strokes).map(|w| (strokes, w));
    of(Strokes::Upright).or_else(|| of(Strokes::Lying))
}

/// The usual width of the letter's strokes of one kind, in font units.
pub fn width(outline: &BezPath, em: f64, strokes: Strokes) -> Option<f64> {
    if outline.elements().is_empty() || !em.is_finite() {
        return None;
    }
    let bounds = Some(outline.bounding_box()).filter(|b| b.is_finite())?;
    let lines = lines(outline, strokes)?;
    let (low, high) = match strokes {
        // What hangs below the baseline is left out, unless there is nothing else.
        Strokes::Upright if bounds.y1 > 0.0 => (bounds.y0.max(0.0), bounds.y1),
        Strokes::Upright => (bounds.y0, bounds.y1),
        Strokes::Lying => (bounds.x0, bounds.x1),
    };
    let limit = em * WIDEST;
    let mut found: Vec<f64> = Vec::new();
    for part in FROM..=TO {
        let at = low + (high - low) * part as f64 / PARTS as f64;
        found.extend(stretches(&lines, at).into_iter().filter(|w| *w > 0.0 && *w < limit).max_by(f64::total_cmp));
    }
    found.sort_by(f64::total_cmp);
    found.get(found.len() / 2).copied()
}

/// The outline as straight lines, turned on its side for lying strokes. `None` when it has too many.
fn lines(outline: &BezPath, strokes: Strokes) -> Option<Vec<(Point, Point)>> {
    let turned = |p: Point| if strokes == Strokes::Lying { Point::new(p.y, p.x) } else { p };
    let mut out: Vec<(Point, Point)> = Vec::new();
    let (mut first, mut last) = (Point::ZERO, Point::ZERO);
    let mut many = false;
    glyphcraft_geom::flatten(outline, TOLERANCE, |el| {
        if out.len() >= MAX_LINES {
            many = true;
            return;
        }
        match el {
            PathEl::MoveTo(p) => {
                first = turned(p);
                last = first;
            }
            PathEl::LineTo(p) => {
                let p = turned(p);
                out.push((last, p));
                last = p;
            }
            PathEl::ClosePath => {
                out.push((last, first));
                last = first;
            }
            _ => {}
        }
    });
    (!many).then_some(out)
}

/// The widths of the filled stretches at the height `y`; shapes that overlap count as one.
fn stretches(lines: &[(Point, Point)], y: f64) -> Vec<f64> {
    let mut crossings: Vec<(f64, i32)> = Vec::new();
    for (a, b) in lines {
        let turn = if a.y <= y && b.y > y {
            1
        } else if b.y <= y && a.y > y {
            -1
        } else {
            continue;
        };
        crossings.push((a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x), turn));
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut winding, mut begun) = (0, 0.0);
    let mut out = Vec::new();
    for (x, turn) in crossings {
        let before = winding;
        winding += turn;
        if before == 0 {
            begun = x;
        } else if winding == 0 {
            out.push(x - begun);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_geom::Rect;

    fn rects(list: &[(f64, f64, f64, f64)]) -> BezPath {
        list.iter().flat_map(|r| Rect::new(r.0, r.1, r.2, r.3).to_path(0.1)).collect()
    }

    #[test]
    fn an_upright_stroke_counts_and_a_bar_does_not() {
        // H: two stems of 80 and 84, and a bar.
        let h = rects(&[(60.0, 0.0, 140.0, 700.0), (460.0, 0.0, 544.0, 700.0), (140.0, 330.0, 460.0, 390.0)]);
        assert_eq!(usual(&h, 1000.0), Some((Strokes::Upright, 84.0)));
    }

    #[test]
    fn a_letter_of_lying_strokes_is_measured_from_bottom_to_top() {
        let one = rects(&[(40.0, 350.0, 960.0, 412.0)]);
        assert_eq!(usual(&one, 1000.0), Some((Strokes::Lying, 62.0)));
        assert_eq!(usual(&BezPath::new(), 1000.0), None);
    }
}
