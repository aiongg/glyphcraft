//! How thick a letter is: the usual width of its upright strokes, read from the outline, so that it can be said of a
//! calculated weight as well as of a drawn one.

use std::cell::RefCell;
use std::collections::HashMap;

use craft::behavior::kurbo::{PathEl, Point};

use crate::places::shared::store::Drawn;

/// How far a line may lie beside its curve, in font units.
const TOLERANCE: f64 = 0.5;
/// Most lines of an outline that is measured.
const MAX_LINES: usize = 50_000;
/// Most letters whose thickness is kept.
const MAX_KEPT: usize = 20_000;
/// The parts of the letter's height that are looked at, of [`PARTS`].
const FROM: usize = 5;
const TO: usize = 15;
const PARTS: usize = 20;
/// A stroke wider than this part of the em is a bar or a whole letter, not a stem.
const WIDEST: f64 = 0.28;

/// The thickness of letters, kept by outline.
#[derive(Default)]
pub struct Stems {
    kept: RefCell<HashMap<u64, Option<f64>>>,
}

impl Stems {
    /// The thickness of `letter` in units, `None` for one without upright strokes.
    pub fn of(&self, letter: &Drawn, em: f64) -> Option<f64> {
        let mut kept = self.kept.borrow_mut();
        if kept.len() > MAX_KEPT {
            kept.clear();
        }
        *kept.entry(letter.id).or_insert_with(|| measure(letter, em))
    }
}

/// The widest stroke at each of several heights, and of these the middle one.
fn measure(letter: &Drawn, em: f64) -> Option<f64> {
    let bounds = letter.bounds?;
    let lines = lines(letter)?;
    let foot = if bounds.y1 > 0.0 { bounds.y0.max(0.0) } else { bounds.y0 };
    let height = bounds.y1 - foot;
    let limit = em * WIDEST;
    let mut found: Vec<f64> = Vec::new();
    for part in FROM..=TO {
        let y = foot + height * part as f64 / PARTS as f64;
        let widest = strokes(&lines, y).into_iter().filter(|w| *w > 0.0 && *w < limit).max_by(f64::total_cmp);
        found.extend(widest);
    }
    found.sort_by(f64::total_cmp);
    found.get(found.len() / 2).copied()
}

/// The outline as straight lines. `None` when it has too many.
fn lines(letter: &Drawn) -> Option<Vec<(Point, Point)>> {
    let mut out: Vec<(Point, Point)> = Vec::new();
    let (mut first, mut last) = (Point::ZERO, Point::ZERO);
    let mut many = false;
    glyphcraft_geom::flatten(&letter.outline, TOLERANCE, |el| {
        if out.len() >= MAX_LINES {
            many = true;
            return;
        }
        match el {
            PathEl::MoveTo(p) => {
                first = p;
                last = p;
            }
            PathEl::LineTo(p) => {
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
fn strokes(lines: &[(Point, Point)], y: f64) -> Vec<f64> {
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
