//! The pairs whose kerning differs: what a side shows by, the values, and the two glyphs as they stand. A side that is a
//! group shows by its first glyph.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::{Color32, Painter, Rect, pos2};
use glyphcraft_engine::other_font::regrouped;
use glyphcraft_model::{Font, side_group};
use glyphcraft_spacing::kerning::{Position, Side, facing, members};

use super::found::{Dir, Pair};
use super::{Answer, Compare, CompareWords};
use crate::places::kit::number;
use crate::places::shared::ink::Ink;
use crate::places::shared::store::{Drawn, View};
use crate::places::shared::weights::Weight;

/// Where the baseline stands under the middle of a row, in parts of the size.
pub(super) const DOWN: f32 = 0.35;

/// What a side of a pair shows by.
struct Shown {
    here: Option<Arc<str>>,
    there: Option<Arc<str>>,
    /// The glyphs it stands for in this font.
    count: usize,
    /// The glyphs that get their group back with the pair.
    back: Vec<Arc<str>>,
}

/// What sides show by, looked up once for each answer.
#[derive(Default)]
pub struct Sides {
    kept: RefCell<HashMap<(Dir, Position, String), Rc<Shown>>>,
}

impl Sides {
    pub fn clear(&mut self) {
        self.kept.get_mut().clear();
    }

    fn of(&self, answer: &Answer, pair: &Pair, position: Position) -> Rc<Shown> {
        let side = at(pair, position);
        let key = (pair.dir, position, side.to_string());
        if let Some(shown) = self.kept.borrow().get(&key) {
            return Rc::clone(shown);
        }
        let (now, then) = (&answer.of.font, &answer.other.doc.font);
        let shown = Rc::new(match Side::from_stored(side) {
            Side::Glyph(name) => {
                let of = |font: &Font| font.glyph(&name).map(|g| Arc::from(g.name.as_str()));
                Shown { count: usize::from(now.glyph(&name).is_some()), here: of(now), there: of(then), back: Vec::new() }
            }
            Side::Group(group) => {
                let facing = facing(pair.dir.direction(), position);
                let (here, there) = (members(now, facing, &group), members(then, facing, &group));
                let back = regrouped(now, then, facing, &group, |name| answer.name_here(name));
                Shown {
                    count: here.len(),
                    here: here.first().map(|n| Arc::from(*n)),
                    there: there.first().map(|n| Arc::from(*n)),
                    back: back.iter().map(|n| Arc::from(n.as_str())).collect(),
                }
            }
        });
        self.kept.borrow_mut().insert(key, Rc::clone(&shown));
        shown
    }
}

/// The first or the second side of `pair`, as it is spelled there.
fn at(pair: &Pair, position: Position) -> &str {
    match position {
        Position::First => &pair.first,
        Position::Second => &pair.second,
    }
}

/// The value `pair` has at the drawing `master` of `font`.
fn drawn_value(font: &Font, pair: &Pair, master: &str) -> Option<f64> {
    // Groups by any spelling, as this runs for every pair that shows.
    let is = |raw: &str, side: &str| match (side_group(raw), side_group(side)) {
        (None, None) => raw == side,
        (a, b) => a == b,
    };
    let firsts = pair.dir.table(font).0.iter().filter(|m| m.master == master).flat_map(|m| &m.firsts);
    let mut found = firsts.filter(|f| is(&f.first, &pair.first)).flat_map(|f| &f.seconds);
    found.find(|(second, _)| is(second, &pair.second)).map(|(_, value)| *value)
}

/// A number with its sign; a kerning of nothing has none.
pub(super) fn signed(value: f64) -> String {
    if value > 0.0 { format!("+{}", number(value)) } else { number(value) }
}

/// The value of `pair` at a weight of `font`; `None` when no drawing it is made of has one.
fn value(font: &Font, pair: &Pair, weight: &Weight) -> Option<f64> {
    let mut sum = None;
    for (master, part) in &weight.blend {
        if let Some(v) = drawn_value(font, pair, master) {
            sum = Some(sum.unwrap_or(0.0) + v * part);
        }
    }
    sum
}

/// Two glyphs as they stand from left to right, and the kerning between them.
pub(super) struct Kerned {
    left: Option<Rc<Drawn>>,
    right: Option<Rc<Drawn>>,
    kern: f64,
}

impl Kerned {
    /// The glyphs of a pair in the order they stand in: read from right to left, the first one stands at the right.
    fn of(pair: &Pair, first: Option<Rc<Drawn>>, second: Option<Rc<Drawn>>, value: Option<f64>) -> Kerned {
        match pair.dir {
            Dir::Ltr => Kerned { left: first, right: second, kern: value.unwrap_or(0.0) },
            Dir::Rtl => Kerned { left: second, right: first, kern: value.unwrap_or(0.0) },
            // Glyphs one under the other are only named here, not set.
            Dir::Vertical => Kerned { left: first, right: second, kern: 0.0 },
        }
    }

    /// Draws them in the middle of `room`, `most` points per font unit or as small as it takes to fit.
    pub fn draw(&self, painter: &Painter, ink: &Ink, (room, most, em): (Rect, f32, f32), colour: Color32) {
        let wide = |glyph: &Option<Rc<Drawn>>| glyph.as_ref().map_or(0.0, |g| g.width);
        let whole = (wide(&self.left) + self.kern + wide(&self.right)) as f32;
        let scale = if whole > 0.0 { most.min(room.width() / whole) } else { most };
        let (start, base) = (room.center().x - whole * scale / 2.0, room.center().y + em * scale * DOWN);
        if let Some(glyph) = &self.left {
            ink.letter(painter, glyph, pos2(start, base), scale, colour);
        }
        if let Some(glyph) = &self.right {
            ink.letter(painter, glyph, pos2(start + (wide(&self.left) + self.kern) as f32 * scale, base), scale, colour);
        }
    }
}

impl Compare {
    /// The pair as it is in the other font and in this one, at the weight of `view`; `there` is the weight of the other
    /// font that goes with it.
    pub(super) fn both_pairs(&self, answer: &Answer, view: &View, there: Option<&Weight>, pair: &Pair) -> [Kerned; 2] {
        let (first, second) = (self.sides.of(answer, pair, Position::First), self.sides.of(answer, pair, Position::Second));
        let then = |side: &Shown| side.there.as_deref().zip(there).map(|(name, weight)| answer.other.letter(weight, name));
        let now = |side: &Shown| side.here.as_deref().map(|name| view.get(name));
        let old = there.and_then(|weight| value(&answer.other.doc.font, pair, weight));
        let new = view.weight().and_then(|weight| value(&view.doc.font, pair, weight));
        [Kerned::of(pair, then(&first), then(&second), old), Kerned::of(pair, now(&first), now(&second), new)]
    }

    /// What the two sides are called: the glyph, or a glyph of the group and how many more that has.
    pub(super) fn pair_name(&self, answer: &Answer, view: &View, pair: &Pair, words: &CompareWords) -> String {
        let side = |position: Position| {
            let shown = self.sides.of(answer, pair, position);
            match (Side::from_stored(at(pair, position)), &shown.here) {
                (Side::Glyph(name), _) => view.doc.show(&name),
                (Side::Group(_), Some(glyph)) if shown.count == 1 => view.doc.show(glyph),
                (Side::Group(_), Some(glyph)) => {
                    let (glyph, more) = (view.doc.show(glyph), (shown.count - 1).to_string());
                    words.group_of.fill(&[("glyph", glyph.as_str()), ("n", more.as_str())])
                }
                (Side::Group(group), None) => words.empty_group.fill(&[("name", group.as_str())]),
            }
        };
        format!("{}  {}", side(Position::First), side(Position::Second))
    }

    /// The glyphs of this font the two sides show by, the first one first; `None` while a side has none.
    pub(super) fn pair_glyphs(&self, answer: &Answer, pair: &Pair) -> Option<[Arc<str>; 2]> {
        let glyph = |position: Position| self.sides.of(answer, pair, position).here.clone();
        Some([glyph(Position::First)?, glyph(Position::Second)?])
    }

    /// The glyphs that get their group back with the pair.
    pub(super) fn regrouped(&self, answer: &Answer, pair: &Pair) -> Vec<Arc<str>> {
        [Position::First, Position::Second].iter().flat_map(|position| self.sides.of(answer, pair, *position).back.clone()).collect()
    }
}
