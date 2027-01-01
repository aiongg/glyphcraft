//! How thick a letter's strokes are, as one number, read from the outline alone. It works for any script and for a
//! calculated weight as well as for a drawn one, and it changes evenly with the weight, so that a weight can be looked
//! up by it (`cmd/weight_stems.rs`). For every stem of a drawing with its edges see `autometer.measure`.
//!
//! The outline is cut at several heights. At each the widest filled stretch counts, unless it is so wide that it is a
//! bar or a whole letter; the number is the middle one of these. A letter that has no upright strokes but bars (一) is
//! measured the other way, from bottom to top.

use glyphcraft_geom::{BezPath, PathEl, Point, Shape as _};
use glyphcraft_model::{Font, Master};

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
/// A stretch as wide as this part of the letter is a bar.
const BAR: f64 = 0.6;

/// The letters that show the stem of a font, the first that is drawn.
const STEMS: [&str; 5] = ["n", "h", "l", "H", "I"];
/// A stem value the master states counts while it is this near to the drawn one, in parts of that.
const STATED: f64 = 0.15;

/// How thick the upright strokes of `master` are, in font units: its first stem value, where the letters are drawn so or none
/// of them is, else as they are drawn.
pub fn of_master(font: &Font, master: &Master) -> Option<f64> {
    let em = f64::from(font.units_per_em.max(1));
    let drawn = STEMS.iter().find_map(|name| width(&font.outline(name, &master.id).ok()?, em, Strokes::Upright)).filter(|w| *w > 0.0);
    let stated = font.first_stem(master, false);
    stated.filter(|stated| drawn.is_none_or(|drawn| (stated - drawn).abs() <= STATED * drawn)).or(drawn)
}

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
    let cut = Cut::of(outline, Strokes::Upright)?;
    if let Some(width) = cut.usual(em) {
        return Some((Strokes::Upright, width));
    }
    // Uprights may be too wide to count, in a black letter. Its bars do not stand in for them.
    if !cut.bars() {
        return None;
    }
    width(outline, em, Strokes::Lying).map(|w| (Strokes::Lying, w))
}

/// The usual width of the letter's strokes of one kind, in font units.
pub fn width(outline: &BezPath, em: f64, strokes: Strokes) -> Option<f64> {
    Cut::of(outline, strokes)?.usual(em)
}

/// The filled stretches of a letter at several heights, or from side to side for lying strokes: where each begins and ends.
pub struct Cut {
    pub stretches: Vec<Vec<(f64, f64)>>,
    /// How far the letter reaches along the stretches.
    reach: f64,
}

impl Cut {
    pub fn of(outline: &BezPath, strokes: Strokes) -> Option<Cut> {
        if outline.elements().is_empty() {
            return None;
        }
        let bounds = Some(outline.bounding_box()).filter(|b| b.is_finite())?;
        let lines = lines(outline, strokes)?;
        let (low, high, reach) = match strokes {
            // What hangs below the baseline is left out, unless there is nothing else.
            Strokes::Upright if bounds.y1 > 0.0 => (bounds.y0.max(0.0), bounds.y1, bounds.width()),
            Strokes::Upright => (bounds.y0, bounds.y1, bounds.width()),
            Strokes::Lying => (bounds.x0, bounds.x1, bounds.height()),
        };
        let at = |part: usize| low + (high - low) * part as f64 / PARTS as f64;
        Some(Cut { stretches: (FROM..=TO).map(|part| stretches(&lines, at(part))).collect(), reach })
    }

    /// The middle one of the widest strokes.
    fn usual(&self, em: f64) -> Option<f64> {
        let limit = em * WIDEST;
        middle(self.stretches.iter().filter_map(|row| widths(row).filter(|w| *w > 0.0 && *w < limit).max_by(f64::total_cmp)).collect())
    }

    /// Whether the letter is nothing but bars, or bars with air between them.
    fn bars(&self) -> bool {
        let widest = middle(self.stretches.iter().filter_map(|row| widths(row).max_by(f64::total_cmp)).collect());
        widest.is_none_or(|w| w >= self.reach * BAR)
    }
}

fn widths(row: &[(f64, f64)]) -> impl Iterator<Item = f64> + '_ {
    row.iter().map(|(from, to)| to - from)
}

/// The middle one of `values`.
pub fn middle(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied()
}

/// The outline as straight lines, turned on its side for lying strokes. `None` when it has too many.
pub fn lines(outline: &BezPath, strokes: Strokes) -> Option<Vec<(Point, Point)>> {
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

/// The filled stretches at the height `y`, from left to right; shapes that overlap count as one.
pub fn stretches(lines: &[(Point, Point)], y: f64) -> Vec<(f64, f64)> {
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
            out.push((begun, x));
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
        // Two bars, with nothing but air at the heights that are looked at.
        let two = rects(&[(40.0, 0.0, 960.0, 70.0), (100.0, 700.0, 900.0, 770.0)]);
        assert_eq!(usual(&two, 1000.0), Some((Strokes::Lying, 70.0)));
        assert_eq!(usual(&BezPath::new(), 1000.0), None);
    }

    #[test]
    fn the_bar_of_a_black_letter_does_not_stand_in_for_its_stems() {
        let h = rects(&[(0.0, 0.0, 300.0, 700.0), (600.0, 0.0, 900.0, 700.0), (300.0, 300.0, 600.0, 400.0)]);
        assert_eq!(usual(&h, 1000.0), None);
    }
}
