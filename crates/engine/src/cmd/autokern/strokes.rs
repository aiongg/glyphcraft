//! Letters that are another one with a stroke through it, as ø, đ and Ł. `kerning.buildGroups` puts such a letter with the
//! other one on each side where the stroke hardly reaches out, though it changes that side by more than two glyphs of a
//! group may differ.
//!
//! The ink alone says which letters these are, so it is the same whether one is drawn or made of parts. The other letter,
//! moved sideways, lies in the ink of the letter, and what is left over is one stroke:
//!
//! - a straight, thin bar that is no upright: the stem that makes a d of an o, or a P of an I, is none;
//! - with ink along its middle, from end to end: the pieces that make an E of an F, or a G of a C, make no such bar;
//! - which runs through the strokes of the other letter, so that it shows as often before one as after one: the foot of an
//!   E and the bowl of a P only begin at a stem;
//! - and not along its top or bottom: the bar that makes a T of an I is the end of the letter.
//!
//! A side that is changed elsewhere than by the stroke stays out, as the right side of an R that looks like a P with a
//! stroke. The limits were set on some 100 masters, sans, serif and italic.

use std::collections::HashMap;

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::GroupSide;

use super::shapes::{Candidate, Kind};
use super::{GROUP_DIFFERENCE, Outline, Result};
use crate::stem_width::{Strokes, lines, middle, stretches};

/// Most letters that are looked at, each beside all others. With more of them none is.
const MAX_LETTERS: usize = 3_000;
/// The rows in one em.
const ROWS: f64 = 200.0;
/// The ems from the baseline between which a letter must lie.
const LOWEST: f64 = -1.0;
const HIGHEST: f64 = 2.0;
/// Most pieces of one row of a letter.
const MAX_PIECES: usize = 32;
/// Most pieces of all letters of one master, and most steps of laying them over each other. Past either none is looked for.
const MAX_HELD: usize = 4_000_000;
const MAX_WORK: u64 = 2_000_000_000;

/// How much more ink than the other letter one can have, and how much of the other one's can be missing, as shares.
const MOST_INK: f64 = 2.0;
const LOST: f64 = 0.05;
/// The share of the rows in which a side may be changed by something else than the stroke.
const FEW: f64 = 0.1;
/// How thick a stroke can be for its length.
const THICK: f64 = 0.35;
/// The steepest stroke, and up to where one counts as lying, in degrees. One that lies is hardly thicker than it is where it
/// runs through the other letter: by this factor, and two rows.
const STEEPEST: f64 = 80.0;
const LYING: f64 = 15.0;
const EVEN: f64 = 1.2;
/// How often a stroke may show more on one side of the other letter's strokes than on the other, as a share or in rows.
const UNEVEN: f64 = 0.3;
const UNEVEN_ROWS: f64 = 2.0;
/// The points looked at along the middle of a stroke, over which share of its length, and the share of them with ink.
const POINTS: usize = 64;
const INNER: f64 = 0.75;
const INKED: f64 = 0.9;
/// Pieces that end this close to each other touch, in units.
const TOUCHING: f64 = 1e-3;

/// Where a piece of a row begins and ends.
type Span = (f64, f64);

/// The ink of a letter in rows. The row `n` lies at the same height in all letters: [`height`].
struct Ink {
    /// The number of the lowest row.
    first: i64,
    rows: Vec<Vec<Span>>,
    /// The widths of all pieces.
    area: f64,
    /// How many pieces there are, and the most in one row.
    pieces: usize,
    most: usize,
    /// Where the letter begins and ends.
    ends: Span,
}

fn height(row: i64, step: f64) -> f64 {
    (row as f64 + 0.5) * step
}

/// Where the ink of a row begins and ends.
fn ends(row: &[Span]) -> Option<Span> {
    Some((row.first()?.0, row.last()?.1))
}

fn moved((from, to): Span, by: f64) -> Span {
    (from + by, to + by)
}

/// The parts of `row` that `other` leaves free.
fn rest(row: &[Span], other: &[Span]) -> Vec<Span> {
    let mut free = Vec::new();
    for (from, to) in row {
        let mut at = *from;
        for (start, end) in other {
            if *end <= at {
                continue;
            }
            if start >= to {
                break;
            }
            if *start > at {
                free.push((at, *start));
            }
            at = at.max(*end);
        }
        if at < *to {
            free.push((at, *to));
        }
    }
    free
}

impl Ink {
    /// `None` for an outline that is no letter's: too high or deep, or in too many pieces.
    fn of(outline: &Outline, em: f64) -> Option<Ink> {
        if outline.y0 < LOWEST * em || outline.y1 > HIGHEST * em {
            return None;
        }
        let step = em / ROWS;
        let lines = lines(&outline.path, Strokes::Upright)?;
        let first = (outline.y0 / step).floor() as i64;
        let last = (outline.y1 / step).floor() as i64;
        let mut ink = Ink { first, rows: Vec::new(), area: 0.0, pieces: 0, most: 0, ends: (f64::INFINITY, f64::NEG_INFINITY) };
        for n in first..=last {
            let row = stretches(&lines, height(n, step));
            if row.len() > MAX_PIECES {
                return None;
            }
            for (from, to) in &row {
                ink.area += to - from;
                ink.ends = (ink.ends.0.min(*from), ink.ends.1.max(*to));
            }
            ink.pieces += row.len();
            ink.most = ink.most.max(row.len());
            ink.rows.push(row);
        }
        (ink.area > 0.0).then_some(ink)
    }

    fn row(&self, n: i64) -> &[Span] {
        usize::try_from(n - self.first).ok().and_then(|i| self.rows.get(i)).map_or(&[], Vec::as_slice)
    }
}

/// The straight bar that pieces of rows are the ink of, by their moments.
#[derive(Default)]
struct Pieces {
    area: f64,
    x: f64,
    y: f64,
    xx: f64,
    yy: f64,
    xy: f64,
}

struct Bar {
    /// Its middle.
    x: f64,
    y: f64,
    thick: f64,
    long: f64,
    /// How it rises, in radians.
    angle: f64,
}

impl Pieces {
    fn add(&mut self, (from, to): Span, y: f64) {
        let (wide, x) = (to - from, (from + to) / 2.0);
        self.area += wide;
        self.x += wide * x;
        self.y += wide * y;
        self.xx += wide * (x * x + wide * wide / 12.0);
        self.yy += wide * y * y;
        self.xy += wide * x * y;
    }

    fn bar(&self, step: f64) -> Option<Bar> {
        if self.area <= 0.0 {
            return None;
        }
        let of = |sum: f64| sum / self.area;
        let (x, y) = (of(self.x), of(self.y));
        let (xx, yy, xy) = (of(self.xx) - x * x, of(self.yy) - y * y + step * step / 12.0, of(self.xy) - x * y);
        let (mean, half) = ((xx + yy) / 2.0, ((xx - yy) / 2.0).hypot(xy));
        // The ink of a bar spreads by its length, and by its thickness, over the root of 12.
        let [thick, long] = [mean - half, mean + half].map(|spread| (12.0 * spread.max(0.0)).sqrt());
        Some(Bar { x, y, thick, long, angle: (2.0 * xy).atan2(xx - yy) / 2.0 })
    }
}

impl Bar {
    /// How far the point lies from the middle line.
    fn beside(&self, x: f64, y: f64) -> f64 {
        let (sin, cos) = self.angle.sin_cos();
        ((y - self.y) * cos - (x - self.x) * sin).abs()
    }

    /// Whether `letter` has ink along the middle line.
    fn is_inked(&self, letter: &Ink, step: f64) -> bool {
        let (sin, cos) = self.angle.sin_cos();
        let inked = |i: &usize| {
            let along = ((*i as f64 + 0.5) / POINTS as f64 - 0.5) * INNER * self.long;
            let (x, y) = (self.x + along * cos, self.y + along * sin);
            letter.row((y / step).floor() as i64).iter().any(|(from, to)| (*from..=*to).contains(&x))
        };
        (0..POINTS).filter(inked).count() as f64 >= INKED * POINTS as f64
    }
}

/// What makes a letter of another one: a stroke through it.
struct Stroke {
    ink: f64,
    /// How far the letter reaches out over the other one, on the left and on the right. `None` where the side is changed by
    /// something else.
    out: [Option<f64>; 2],
}

/// The stroke that makes `letter` of `base`, if one does. The steps it took are added to `work`.
fn stroke(letter: &Ink, base: &Ink, em: f64, work: &mut u64) -> Option<Stroke> {
    if letter.area <= base.area || letter.area > MOST_INK * base.area {
        return None;
    }
    let (step, slack) = (em / ROWS, GROUP_DIFFERENCE * em);
    *work = work.saturating_add(base.rows.len() as u64);
    let numbered = (base.first..).zip(&base.rows).filter(|(_, own)| !own.is_empty());
    let rows: Vec<(i64, &[Span], &[Span])> = numbered.map(|(n, own)| (n, own.as_slice(), letter.row(n))).collect();
    let few = rows.len() as f64 * FEW;
    let wide = |row: &[Span]| ends(row).map_or(0.0, |(from, to)| to - from);
    // Cheap, and true of most pairs of letters.
    if rows.iter().filter(|(_, own, all)| wide(own) > wide(all) + slack).count() as f64 > few {
        return None;
    }

    *work = work.saturating_add((base.rows.len() * base.most * letter.most) as u64);

    // The base stands where most of the rows begin, or end, as in the letter.
    let both: Vec<(Span, Span)> = rows.iter().filter_map(|(_, own, all)| Some((ends(own)?, ends(all)?))).collect();
    let by_left = middle(both.iter().map(|(own, all)| all.0 - own.0).collect());
    let by_right = middle(both.iter().map(|(own, all)| all.1 - own.1).collect());
    let lost = |by: f64| -> f64 {
        let covered = |own: Span, all: &[Span]| all.iter().map(|one| (own.1.min(one.1) - own.0.max(one.0)).max(0.0)).sum::<f64>();
        rows.iter().map(|(_, own, all)| own.iter().map(|one| one.1 - one.0 - covered(moved(*one, by), all)).sum::<f64>()).sum()
    };
    let places = [by_left, by_right].into_iter().flatten().map(|by| (lost(by), by));
    let (lost, by) = places.min_by(|a, b| a.0.total_cmp(&b.0))?;
    if lost > LOST * base.area {
        return None;
    }

    let mut pieces = Pieces::default();
    let (mut before, mut after) = (0usize, 0usize);
    for (n, own, all) in &rows {
        let own: Vec<Span> = own.iter().map(|one| moved(*one, by)).collect();
        // The base may be drawn a little differently.
        for (from, to) in rest(all, &own).into_iter().filter(|(from, to)| to - from > slack) {
            pieces.add((from, to), height(*n, step));
            before += usize::from(own.iter().any(|one| (one.0 - to).abs() < TOUCHING));
            after += usize::from(own.iter().any(|one| (one.1 - from).abs() < TOUCHING));
        }
    }
    let most = before.max(after) as f64;
    if before.min(after) < 2 || before.abs_diff(after) as f64 > UNEVEN_ROWS.max(UNEVEN * most) {
        return None;
    }
    let bar = pieces.bar(step)?;
    let rises = bar.angle.abs().to_degrees();
    if bar.thick > THICK * bar.long || rises > STEEPEST || (rises < LYING && bar.thick > EVEN * most * step + 2.0 * step) {
        return None;
    }
    let (bottom, top) = (height(rows.first()?.0, step), height(rows.last()?.0, step));
    if bar.y + bar.thick / 2.0 > top - step || bar.y - bar.thick / 2.0 < bottom + step || !bar.is_inked(letter, step) {
        return None;
    }

    let reach = [base.ends.0 + by - letter.ends.0, letter.ends.1 - base.ends.1 - by];
    if reach.iter().any(|out| *out < -slack) {
        return None;
    }
    // Whether the side that begins at `own` in the base and at `all` in the letter is changed by something else.
    let is_strange = |n: i64, own: f64, all: f64, out: f64| {
        let on_bar = || bar.beside((own + all) / 2.0, height(n, step)) <= 0.6 * bar.thick + step;
        out < -slack || (out > slack && !on_bar())
    };
    let strange = |side: usize| {
        let row = |(n, own, all): &&(i64, &[Span], &[Span])| {
            let (Some(own), Some(all)) = (ends(own).map(|own| moved(own, by)), ends(all)) else { return true };
            if side == 0 { is_strange(*n, own.0, all.0, own.0 - all.0) } else { is_strange(*n, own.1, all.1, all.1 - own.1) }
        };
        rows.iter().filter(row).count() as f64
    };
    // Ink above or below the other letter is left over too. More of it than of the stroke makes the letter another one, as
    // the ascender of an l beside an i.
    let beyond: f64 = (letter.first..).zip(&letter.rows).filter(|(n, _)| base.row(*n).is_empty()).flat_map(|(_, row)| row).map(|(a, b)| b - a).sum();
    if beyond > pieces.area {
        return None;
    }

    let [left, right] = reach;
    let out = [(strange(0) <= few).then_some(left), (strange(1) <= few).then_some(right)];
    out.iter().any(Option::is_some).then_some(Stroke { ink: pieces.area + beyond, out })
}

/// A letter that a stroke makes another one of, by its name, and the stroke.
pub(super) struct Base {
    name: String,
    stroke: Stroke,
}

/// For the letters among `glyphs` that are another one of them with a stroke through it in all of `masters`, the letters
/// they are made of. Only letters that stand between the baseline and the x-height or the cap height are looked at.
pub(super) fn bases(font: &Font, masters: &[String], glyphs: &[(String, Kind)]) -> Result<HashMap<String, Vec<Base>>> {
    let em = f64::from(font.units_per_em);
    let letters: Vec<&(String, Kind)> = glyphs.iter().filter(|(_, kind)| kind.has_heights()).collect();
    let mut found: HashMap<String, Vec<Base>> = HashMap::new();
    if letters.len() > MAX_LETTERS {
        return Ok(found);
    }
    let mut work = 0;
    for (nth, master) in masters.iter().enumerate() {
        let mut held = 0;
        let mut inks: HashMap<&str, Ink> = HashMap::with_capacity(letters.len());
        for (name, _) in &letters {
            crate::work::check()?;
            let outline = font.glyph(name).and_then(|glyph| Outline::of(font, glyph, master).ok());
            if let Some(ink) = outline.and_then(|outline| Ink::of(&outline, em)) {
                held += ink.pieces;
                if held > MAX_HELD {
                    return Ok(HashMap::new());
                }
                inks.insert(name, ink);
            }
        }
        if nth == 0 {
            for (name, kind) in &letters {
                crate::work::check()?;
                let Some(ink) = inks.get(name.as_str()) else { continue };
                let alike = letters.iter().filter(|(_, other)| [GroupSide::Left, GroupSide::Right].iter().any(|side| kind.goes_with(other, *side)));
                let mut made = Vec::new();
                for (other, _) in alike {
                    crate::work::check()?;
                    let Some(stroke) = inks.get(other.as_str()).and_then(|base| stroke(ink, base, em, &mut work)) else { continue };
                    made.push(Base { name: other.clone(), stroke });
                }
                if work > MAX_WORK {
                    return Ok(HashMap::new());
                }
                if !made.is_empty() {
                    found.insert(name.clone(), made);
                }
            }
        } else {
            for (name, made) in &mut found {
                crate::work::check()?;
                let ink = inks.get(name.as_str());
                made.retain_mut(|base| {
                    let here = ink.zip(inks.get(base.name.as_str())).and_then(|(ink, other)| stroke(ink, other, em, &mut work));
                    let Some(here) = here else { return false };
                    base.stroke.ink += here.ink;
                    for (out, here) in base.stroke.out.iter_mut().zip(here.out) {
                        *out = out.zip(here).map(|(a, b)| a.max(b));
                    }
                    true
                });
                if work > MAX_WORK {
                    return Ok(HashMap::new());
                }
            }
        }
    }
    Ok(found)
}

/// For each of `candidates`, the place of the letter it is made of by a stroke that reaches out by at most `most` on
/// `side`. Of several such it is the one that leaves the least over.
pub(super) fn places(bases: &HashMap<String, Vec<Base>>, candidates: &[Candidate], side: GroupSide, most: f64) -> Vec<Option<usize>> {
    let at: HashMap<&str, usize> = candidates.iter().enumerate().map(|(i, one)| (one.name.as_str(), i)).collect();
    let place = |letter: &Candidate| {
        let reaches = |stroke: &Stroke| {
            let [left, right] = stroke.out;
            if side == GroupSide::Left { left } else { right }.is_some_and(|out| out <= most)
        };
        let there = bases.get(&letter.name)?.iter().filter(|base| reaches(&base.stroke));
        let there = there.filter_map(|base| Some((&base.stroke, *at.get(base.name.as_str())?)));
        let alike = there.filter(|(_, i)| candidates.get(*i).is_some_and(|other| letter.kind.goes_with(&other.kind, side)));
        alike.min_by(|(a, i), (b, j)| a.ink.total_cmp(&b.ink).then(i.cmp(j))).map(|(_, i)| i)
    };
    candidates.iter().map(place).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stem of `rows` rows, with a slanted bar through it where `struck`.
    fn stem(rows: i64, struck: bool) -> Ink {
        let row = |n: i64| {
            if !struck || !(40..80).contains(&n) {
                return vec![(60.0, 140.0)];
            }
            let middle = 20.0 + 4.0 * (n - 40) as f64;
            let (from, to): Span = (middle - 30.0, middle + 30.0);
            vec![(from.min(60.0), to.max(140.0))]
        };
        let rows: Vec<Vec<Span>> = (0..rows).map(row).collect();
        let area = rows.iter().flatten().map(|(from, to)| to - from).sum();
        let ends = rows.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |all, one| (all.0.min(one.0), all.1.max(one.1)));
        Ink { first: 0, pieces: rows.len(), most: 1, rows, area, ends }
    }

    /// The ł is an l with a stroke, not an i with one: the ascender is more than the stroke.
    #[test]
    fn a_shorter_letter_is_not_the_one_under_the_stroke() {
        let struck = stem(140, true);
        assert!(stroke(&struck, &stem(140, false), 1000.0, &mut 0).is_some());
        assert!(stroke(&struck, &stem(100, false), 1000.0, &mut 0).is_none());
    }
}
