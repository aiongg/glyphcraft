//! What a pair's value is, who shares it, and the commands that change it.
//!
//! A pair has one value per drawing. It belongs to the groups of both letters, or to one letter alone on the side where
//! the font has a pair of its own for it (the engine's locks). A weight between two drawings changes every drawing it
//! is made of by as much.
//!
//! A pair goes by its places on the paper, the engine by the order of reading: a pair read from right to left has its
//! right letter first there.

use std::collections::HashSet;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_spacing::kerning::{Direction, GroupSide, KernIndex, Lock, Locks, Side as Stored, locked_pair, locks};
use glyphcraft_spacing::metrics_source;
use serde_json::{Value, json};

use super::reading::reads;
use crate::places::shared::line::Side;
use crate::places::shared::order::Reads;
use crate::places::shared::store::View;

/// Two letters that stand side by side, the left one first, whichever of them is read first.
pub type Pair = (Arc<str>, Arc<str>);

/// The largest value a pair can have.
pub const LARGEST: f64 = 10_000.0;
/// How far a value may lie off the ones beside it in the row of weights, in parts of the em.
const OFF: f64 = 0.025;

/// The sides on which a pair is kerned for its one letter, without the group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Alone {
    pub left: bool,
    pub right: bool,
}

impl Alone {
    pub fn has(self, side: Side) -> bool {
        if side == Side::Left { self.left } else { self.right }
    }

    pub fn set(&mut self, side: Side, on: bool) {
        if side == Side::Left {
            self.left = on;
        } else {
            self.right = on;
        }
    }
}

/// The letter of a pair on one side.
pub fn letter(pair: &Pair, side: Side) -> &Arc<str> {
    if side == Side::Left { &pair.0 } else { &pair.1 }
}

/// The side of the letter that faces the gap: the left letter has its right side there.
pub fn group_side(side: Side) -> GroupSide {
    if side == Side::Left { GroupSide::Right } else { GroupSide::Left }
}

/// The group a letter of the pair shares its kerning with.
pub fn group<'i>(index: &'i KernIndex, pair: &Pair, side: Side) -> Option<&'i str> {
    index.group(letter(pair, side), group_side(side))
}

/// The letters that share the kerning of one letter of the pair, that letter first, then in the order of the list.
pub fn members(view: &View, pair: &Pair, side: Side) -> Vec<Arc<str>> {
    let own = letter(pair, side);
    let mut out = vec![Arc::clone(own)];
    let Some(index) = &view.doc.kerning else { return out };
    if let Some(group) = group(index, pair, side) {
        let order = &view.doc.order;
        let mut others: Vec<(usize, Arc<str>)> = index
            .members(group_side(side), group)
            .filter(|n| **n != **own)
            .map(|n| (order.at.get(n).copied().unwrap_or(usize::MAX), Arc::from(n)))
            .collect();
        others.sort();
        out.extend(others.into_iter().map(|(_, n)| n));
    }
    out
}

/// The locks of the pair in one drawing.
fn locks_at(index: &KernIndex, master: &str, reads: &Reads<'_>) -> Option<Locks> {
    locks(index, reads.direction, master, reads.first, reads.second).ok()
}

/// What the first and the second letter have, as what the left and the right one have; and the other way round.
fn turn<T>(direction: Direction, (first, second): (T, T)) -> (T, T) {
    if direction == Direction::Rtl { (second, first) } else { (first, second) }
}

/// The sides on which the font has a value of its own for the letter, at the held weight.
pub fn alone(view: &View, pair: &Pair) -> Alone {
    let Some(reads) = reads(view, pair) else { return Alone::default() };
    let locks = view.doc.kerning.as_ref().zip(view.weight().and_then(|w| w.nearest())).and_then(|(index, m)| locks_at(index, m, &reads));
    locks.map_or(Alone::default(), |l| {
        let (left, right) = turn(reads.direction, (l.first == Lock::Open, l.second == Lock::Open));
        Alone { left, right }
    })
}

/// What a change writes in one drawing: the two letters or groups as commands spell them, the one read first as `left`,
/// and the value before it.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    master: String,
    direction: Direction,
    left: String,
    right: String,
    value: f64,
    /// A pair applies there now.
    stored: bool,
    /// Neither side is on its own: without this pair nothing applies.
    whole: bool,
}

impl Held {
    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn direction(&self) -> Direction {
        self.direction
    }
}

/// Where a change of the pair goes at the held weight. The change states values, so it is read once, before the first of
/// them is shown.
pub fn hold(view: &View, pair: &Pair) -> Vec<Held> {
    opened(view, pair, Alone::default())
}

/// The same with the sides `only` kerned alone.
fn opened(view: &View, pair: &Pair, only: Alone) -> Vec<Held> {
    let (Some(index), Some(weight), Some(reads)) = (&view.doc.kerning, view.weight(), reads(view, pair)) else { return Vec::new() };
    let direction = reads.direction;
    let (first, second) = turn(direction, (only.left, only.right));
    let of = |master: &str| {
        let mut locks = locks_at(index, master, &reads)?;
        for (lock, on) in [(&mut locks.first, first), (&mut locks.second, second)] {
            if on && *lock == Lock::Closed {
                *lock = Lock::Open;
            }
        }
        let applied = index.lookup(direction, master, reads.first, reads.second).ok()?;
        let (left, right) = locked_pair(index, direction, reads.first, reads.second, locks);
        Some(Held {
            master: master.to_string(),
            direction,
            left: left.command(),
            right: right.command(),
            value: applied.as_ref().map_or(0.0, |a| a.value),
            stored: applied.is_some(),
            whole: locks.first != Lock::Open && locks.second != Lock::Open,
        })
    };
    weight.sources().filter_map(of).collect()
}

fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

pub fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

/// The pair `delta` units wider than it was.
pub fn change(held: &[Held], delta: f64, label: &str) -> CommandRef {
    let set = |h: &Held| {
        let value = (h.value + delta).round().clamp(-LARGEST, LARGEST);
        step("kerning.setPair", json!({ "left": h.left, "right": h.right, "value": value, "master": h.master, "direction": h.direction.name() }))
    };
    batch(label, held.iter().map(set).collect())
}

/// The pair without a value: it goes, and a letter on its own gets 0. `None` when there is nothing to take away.
pub fn clear(held: &[Held], label: &str) -> Option<CommandRef> {
    let one = |h: &Held| {
        let mut params = json!({ "left": h.left, "right": h.right, "master": h.master, "direction": h.direction.name() });
        if h.whole {
            return h.stored.then(|| step("kerning.removePair", params));
        }
        if let Some(params) = params.as_object_mut() {
            params.insert("value".into(), json!(0));
        }
        Some(step("kerning.setPair", params))
    };
    let steps: Vec<Value> = held.iter().filter_map(one).collect();
    (!steps.is_empty()).then(|| batch(label, steps))
}

/// Where a change of several pairs goes at the held weight. Two pairs that share their value give one place.
pub fn hold_all(view: &View, pairs: &[Pair]) -> Vec<Held> {
    let mut seen = HashSet::new();
    let all = pairs.iter().flat_map(|pair| hold(view, pair));
    all.filter(|h| seen.insert((h.master.clone(), h.direction, h.left.clone(), h.right.clone()))).collect()
}

/// Steps of `command` with `pairs`, one for each drawing and direction.
pub fn by_table(command: &str, pairs: impl IntoIterator<Item = (String, Direction, Value)>) -> Vec<Value> {
    let mut tables: Vec<(String, Direction, Vec<Value>)> = Vec::new();
    for (master, direction, pair) in pairs {
        match tables.iter_mut().find(|t| t.0 == master && t.1 == direction) {
            Some(table) => table.2.push(pair),
            None => tables.push((master, direction, vec![pair])),
        }
    }
    let one = |(master, direction, pairs): (String, Direction, Vec<Value>)| {
        step(command, json!({ "pairs": pairs, "master": master, "direction": direction.name() }))
    };
    tables.into_iter().map(one).collect()
}

/// Gives every place of `held` the value `to` makes of it, in one step for each drawing.
pub fn set_all<'h>(held: impl IntoIterator<Item = &'h Held>, label: &str, to: impl Fn(&Held) -> f64) -> Option<CommandRef> {
    let pair = |h: &Held| {
        let value = to(h).round().clamp(-LARGEST, LARGEST);
        (h.master.clone(), h.direction, json!({ "left": h.left, "right": h.right, "value": value }))
    };
    let steps = by_table("kerning.setPairs", held.into_iter().map(pair));
    (!steps.is_empty()).then(|| batch(label, steps))
}

/// As [`clear`] for several pairs.
pub fn clear_all(held: &[Held], label: &str) -> Option<CommandRef> {
    let gone = held.iter().filter(|h| h.whole && h.stored).map(|h| (h.master.clone(), h.direction, json!({ "left": h.left, "right": h.right })));
    let nought = held.iter().filter(|h| !h.whole).map(|h| (h.master.clone(), h.direction, json!({ "left": h.left, "right": h.right, "value": 0 })));
    let mut steps = by_table("kerning.deletePairs", gone);
    steps.extend(by_table("kerning.setPairs", nought));
    (!steps.is_empty()).then(|| batch(label, steps))
}

/// The pair the font keeps for each of `pairs` in the drawings `masters`, as commands spell it, each once.
pub fn stored_for(view: &View, pairs: &[Pair], masters: &[String]) -> Vec<(String, Direction, Value)> {
    let Some(index) = &view.doc.kerning else { return Vec::new() };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for pair in pairs {
        let Some(reads) = reads(view, pair) else { continue };
        for master in masters {
            let Ok(Some(applied)) = index.lookup(reads.direction, master, reads.first, reads.second) else { continue };
            if seen.insert((master, reads.direction, applied.first, applied.second)) {
                let (left, right) = (Stored::from_stored(applied.first).command(), Stored::from_stored(applied.second).command());
                out.push((master.clone(), reads.direction, json!({ "left": left, "right": right })));
            }
        }
    }
    out
}

/// The drawings that keep kerning of their own.
pub fn own_masters(view: &View) -> Vec<String> {
    let font = &view.doc.font;
    font.masters.iter().filter(|m| metrics_source(font, &m.id).is_none_or(|s| s.id == m.id)).map(|m| m.id.clone()).collect()
}

/// The letter on `side` kerns alone in this pair from now on, in the drawings of the held weight. It begins with the value it
/// has, also with 0.
pub fn open(view: &View, pair: &Pair, side: Side, label: &str) -> Option<CommandRef> {
    let mut only = Alone::default();
    only.set(side, true);
    let own = |h: &Held| {
        let params = json!({ "left": h.left, "right": h.right, "value": h.value, "master": h.master, "direction": h.direction.name() });
        step("kerning.setPair", params)
    };
    let steps: Vec<Value> = opened(view, pair, only).iter().map(own).collect();
    (!steps.is_empty()).then(|| batch(label, steps))
}

/// The letter goes back to its group, in every drawing where it has a value of its own in this pair.
pub fn back(view: &View, pair: &Pair, side: Side, label: &str) -> Option<CommandRef> {
    let index = view.doc.kerning.as_ref()?;
    let reads = reads(view, pair)?;
    let first = (side == Side::Left) == (reads.direction == Direction::Ltr);
    let open = |master: &String| {
        let locks = locks_at(index, master, &reads);
        locks.is_some_and(|l| if first { l.first == Lock::Open } else { l.second == Lock::Open })
    };
    // Commands call the letter read first the left one.
    let name = if first { "left" } else { "right" };
    let one = |master: &String| {
        let params = json!({ "left": reads.first, "right": reads.second, "side": name, "master": master, "direction": reads.direction.name() });
        step("kerning.removeException", params)
    };
    let steps: Vec<Value> = own_masters(view).iter().filter(|m| open(m)).map(one).collect();
    (!steps.is_empty()).then(|| batch(label, steps))
}

/// The pair as commands spell it, shared as widely as the groups allow, for one read from left to right.
pub fn widest(view: &View, pair: &Pair) -> (String, String) {
    let of = |side: Side| {
        let group = view.doc.kerning.as_ref().and_then(|index| group(index, pair, side));
        group.map_or_else(|| letter(pair, side).to_string(), |g| format!("@{g}"))
    };
    (of(Side::Left), of(Side::Right))
}

/// Whether nothing kerns the pair in one of the drawings `masters`.
pub fn missing(view: &View, pair: &Pair, masters: &[String]) -> bool {
    let (Some(index), Some(reads)) = (&view.doc.kerning, reads(view, pair)) else { return false };
    masters.iter().any(|m| matches!(index.lookup(reads.direction, m, reads.first, reads.second), Ok(None)))
}

/// The pair's value at every drawn weight of the row.
pub fn row(view: &View, pair: &Pair) -> Vec<(usize, f64)> {
    let drawn = view.doc.weights.iter().enumerate().filter(|(_, w)| w.drawn.is_some());
    drawn.map(|(i, _)| (i, view.at(i).kern(&pair.0, &pair.1))).collect()
}

/// Whether the value at a drawn weight breaks the row: it lies off the line between its neighbours, or it is missing
/// or turns the other way at an end.
pub fn breaks(along: &[(f64, f64)], at: usize, em: f64) -> bool {
    let limit = em * OFF;
    let Some(&(x, v)) = along.get(at) else { return false };
    let before = at.checked_sub(1).and_then(|i| along.get(i));
    let after = along.get(at + 1);
    match (before, after) {
        (Some(&(x0, a)), Some(&(x1, b))) => {
            let part = if x1 - x0 > 1e-9 { (x - x0) / (x1 - x0) } else { 0.5 };
            (v - (a + (b - a) * part)).abs() > limit
        }
        (Some(&(_, near)), None) | (None, Some(&(_, near))) => (v - near).abs() > limit && v * near <= 0.0 && v.abs() < near.abs(),
        (None, None) => false,
    }
}

/// Whether the pair's value at the weight of `view` breaks the row of weights.
pub fn off(view: &View, pair: &Pair) -> bool {
    let row = row(view, pair);
    let Some(at) = row.iter().position(|(i, _)| *i == view.weight) else { return false };
    let along: Vec<(f64, f64)> = row.iter().map(|(i, v)| (view.doc.weights.get(*i).map_or(0.0, |w| f64::from(w.along)), *v)).collect();
    breaks(&along, at, view.em())
}

#[cfg(test)]
mod tests {
    use super::breaks;

    #[test]
    fn a_value_off_the_line_of_its_neighbours_breaks_the_row() {
        let row = [(0.0, -80.0), (0.4, -75.0), (1.0, -60.0)];
        assert!((0..3).all(|i| !breaks(&row, i, 1000.0)));
        let row = [(0.0, -80.0), (0.4, 0.0), (1.0, -60.0)];
        assert_eq!((0..3).map(|i| breaks(&row, i, 1000.0)).collect::<Vec<_>>(), [false, true, false]);
        assert!(breaks(&[(0.0, 0.0), (1.0, -60.0)], 0, 1000.0), "missing at an end");
        assert!(!breaks(&[(0.0, -20.0), (1.0, -60.0)], 0, 1000.0));
        assert!(!breaks(&[(0.0, -60.0)], 0, 1000.0));
    }
}
