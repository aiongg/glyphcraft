//! Which side follows which: read from the metrics keys, and the commands that change a side with all that follow it.
//!
//! The engine keeps a key such as `=n+10` with a glyph but does not apply it again when `n` changes; the side of `n`
//! and its followers therefore change in one batch.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::{Font, Shape};
use glyphcraft_spacing::aligned::offset_amount;
use glyphcraft_spacing::keys::{Body, Op};
use glyphcraft_spacing::{Field, derives_metrics, effective_key, metrics_source, parse_stored};
use serde_json::{Value, json};

use crate::places::shared::line::Side;
use crate::places::shared::weights::Weight;

/// A side of a letter.
pub type Edge = (Arc<str>, Side);

/// What a side follows: another side, and by how much it differs.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub to: Edge,
    pub extra: f64,
    /// The key multiplies or divides: its difference is not a number one can add to.
    pub scaled: bool,
    /// The key as it is kept.
    pub key: String,
}

/// Every link of a font.
#[derive(Debug, Default)]
pub struct Links {
    links: HashMap<Edge, Link>,
    followers: HashMap<Edge, Vec<Edge>>,
}

pub fn field(side: Side) -> Field {
    match side {
        Side::Left => Field::Left,
        Side::Right => Field::Right,
    }
}

fn field_name(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
    }
}

impl Links {
    pub fn read(font: &Font) -> Links {
        let mut out = Links::default();
        for glyph in font.glyphs.iter() {
            // A letter made of parts has the room of its parts, whatever its keys name.
            let Some(layer) = glyph.layers.first().filter(|layer| !derives_metrics(font, layer)) else { continue };
            for side in [Side::Left, Side::Right] {
                let Some((scope, text)) = effective_key(glyph, layer, field(side)) else { continue };
                let Ok(key) = parse_stored(text, scope, field(side), |n| font.glyph(n).is_some()) else { continue };
                let Body::Name { name, mirrored, op, .. } = &key.body else { continue };
                if *name == glyph.name {
                    continue;
                }
                let (extra, scaled) = match op {
                    None => (0.0, false),
                    Some(o) if o.op == Op::Add => (o.operand, false),
                    Some(o) if o.op == Op::Sub => (-o.operand, false),
                    Some(_) => (0.0, true),
                };
                let to: Edge = (name.as_str().into(), if *mirrored { side.other() } else { side });
                let from: Edge = (glyph.name.as_str().into(), side);
                out.followers.entry(to.clone()).or_default().push(from.clone());
                out.links.insert(from, Link { to, extra, scaled, key: text.to_string() });
            }
        }
        out
    }

    pub fn of(&self, name: &str, side: Side) -> Option<&Link> {
        self.links.get(&(Arc::from(name), side))
    }

    /// The side at the end of the chain that starts at a side: itself when it follows none.
    pub fn root(&self, name: &str, side: Side) -> Edge {
        let mut at: Edge = (name.into(), side);
        let mut seen = HashSet::new();
        while let Some(link) = self.links.get(&at) {
            if !seen.insert(at.clone()) {
                break;
            }
            at = link.to.clone();
        }
        at
    }

    /// Every side that follows a side, near ones first.
    pub fn following(&self, name: &str, side: Side) -> Vec<Edge> {
        let start: Edge = (name.into(), side);
        let mut seen: HashSet<Edge> = HashSet::from([start.clone()]);
        let mut queue = VecDeque::from([start]);
        let mut out = Vec::new();
        while let Some(at) = queue.pop_front() {
            for next in self.followers.get(&at).into_iter().flatten() {
                if seen.insert(next.clone()) {
                    out.push(next.clone());
                    queue.push_back(next.clone());
                }
            }
        }
        out
    }

    /// The sides linked with a side, its root first.
    pub fn kin(&self, name: &str, side: Side) -> Vec<Edge> {
        let root = self.root(name, side);
        let mut out = vec![root.clone()];
        out.extend(self.following(&root.0, root.1));
        out
    }
}

/// The key that makes `side` follow `to` with a difference of `extra`.
pub fn key(side: Side, to: &Edge, extra: f64) -> String {
    let mirror = if to.1 == side { "" } else { "|" };
    let extra = tidy(extra);
    let sum = if extra > 0.0 {
        format!("+{extra}")
    } else if extra < 0.0 {
        format!("-{}", -extra)
    } else {
        String::new()
    };
    format!("={mirror}{}{sum}", to.0)
}

/// A value without the crumbs of arithmetic.
fn tidy(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// A step that may move an outline. Letters that hold its shape beside outlines of their own keep their drawing.
fn step(command: &str, mut params: Value) -> Value {
    if let Some(params) = params.as_object_mut() {
        params.insert("keepComposites".into(), true.into());
    }
    json!({ "command": command, "params": params })
}

fn batch(label: &str, steps: Vec<Value>) -> CommandRef {
    CommandRef::with_params("command.batch", json!({ "label": label, "steps": steps }))
}

fn set_command(side: Side) -> &'static str {
    match side {
        Side::Left => "spacing.setLeftSidebearing",
        Side::Right => "spacing.setRightSidebearing",
    }
}

/// The masters that have a layer of `glyph`.
fn masters<'f>(font: &'f Font, glyph: &str) -> Vec<&'f str> {
    let glyph = font.glyph(glyph);
    font.masters.iter().map(|m| m.id.as_str()).filter(|id| glyph.is_some_and(|g| g.layer(id).is_some())).collect()
}

/// The masters on which a side has a key to bring it in line with: imported fonts have some on single drawings, and a
/// master with the spacing of another one has none of its own.
pub fn keyed<'f>(font: &'f Font, name: &str, side: Side) -> Vec<&'f str> {
    let Some(glyph) = font.glyph(name) else { return Vec::new() };
    let own = |id: &str| metrics_source(font, id).is_none_or(|from| from.id == id);
    let has = |id: &str| glyph.layer(id).is_some_and(|layer| effective_key(glyph, layer, field(side)).is_some());
    font.masters.iter().filter(|m| own(&m.id) && has(&m.id)).map(|m| m.id.as_str()).collect()
}

/// Brings `sides` in line with what they follow, on the masters `on`.
fn update(font: &Font, sides: &[Edge], on: &[&str], steps: &mut Vec<Value>) {
    for (name, side) in sides {
        let has = keyed(font, name, *side);
        for master in on.iter().filter(|m| has.contains(*m)) {
            steps.push(step("spacing.updateMetricsKey", json!({ "glyph": &**name, "layer": master, "field": field_name(*side) })));
        }
    }
}

/// Moves a side by `delta` units at `weight`. A drawn weight changes its master; one between masters changes each master
/// it is made of by as much, which is what moves it by `delta`. A side that follows another keeps following it with a
/// new difference, at every weight.
pub fn shift(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, delta: f64, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    let behind = links.following(name, side);
    if let Some(link) = links.of(name, side).filter(|l| !l.scaled) {
        let key = key(side, &link.to, link.extra + delta);
        let on = masters(font, name);
        for master in &on {
            steps.push(step(set_command(side), json!({ "glyphs": [name], "layer": master, "value": key })));
        }
        update(font, &behind, &on, &mut steps);
        return batch(label, steps);
    }
    let on: Vec<&str> = weight.sources().collect();
    let command = match (side, delta >= 0.0) {
        (Side::Left, true) => "spacing.increaseLeftSidebearing",
        (Side::Left, false) => "spacing.decreaseLeftSidebearing",
        (Side::Right, true) => "spacing.increaseRightSidebearing",
        (Side::Right, false) => "spacing.decreaseRightSidebearing",
    };
    for master in &on {
        steps.push(step(command, json!({ "glyphs": [name], "layer": master, "amount": delta.abs() })));
    }
    update(font, &behind, &on, &mut steps);
    batch(label, steps)
}

/// What a side of a letter made of parts has beyond the room its parts give it, in the drawing `master`; `None` for a letter
/// that has its own room there.
fn offset_in(font: &Font, name: &str, master: &str, side: Side) -> Option<f64> {
    let glyph = font.glyph(name)?;
    let layer = glyph.layer(master).filter(|layer| derives_metrics(font, layer))?;
    let own = || {
        let (scope, text) = effective_key(glyph, layer, field(side))?;
        let key = parse_stored(text, scope, field(side), |n| font.glyph(n).is_some()).ok()?;
        offset_amount(&key, field(side))
    };
    Some(own().unwrap_or(0.0))
}

/// What a side of a letter made of parts has beyond the room of its parts at `weight`; `None` where no drawing of it is.
pub fn offset(font: &Font, weight: &Weight, name: &str, side: Side) -> Option<f64> {
    let parts = weight.blend.iter().filter(|(_, part)| part.abs() > 1e-4);
    parts.filter_map(|(master, part)| Some(part * offset_in(font, name, master, side)?)).reduce(|sum, more| sum + more)
}

/// The letter whose room a letter made of parts has at `weight`: its first part.
pub fn base(font: &Font, weight: &Weight, name: &str) -> Option<String> {
    let glyph = font.glyph(name)?;
    let layer = weight.sources().filter_map(|master| glyph.layer(master)).find(|layer| derives_metrics(font, layer))?;
    layer.shapes.iter().find_map(|shape| if let Shape::Component(part) = shape { Some(part.glyph.clone()) } else { None })
}

/// Gives a side of a letter made of parts `delta` units more than it has, beyond the room of its parts, in the drawings of
/// `weight`: it goes on with its parts and keeps the difference. `None` for a letter that has its own room.
pub fn shift_parts(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, delta: f64, label: &str) -> Option<CommandRef> {
    offset(font, weight, name, side)?;
    let all = font.glyph(name).is_some_and(|glyph| field(side).key_in(&glyph.info.metrics_keys).is_some());
    let on: Vec<&str> = weight.sources().collect();
    let mut steps = Vec::new();
    for master in &on {
        let Some(now) = offset_in(font, name, master, side) else {
            let command = if side == Side::Left { "spacing.increaseLeftSidebearing" } else { "spacing.increaseRightSidebearing" };
            steps.push(step(command, json!({ "glyphs": [name], "layer": master, "amount": delta })));
            continue;
        };
        let to = tidy(now + delta);
        // Two signs keep it to this drawing. One with 0 takes it away, where the key of all drawings does not count.
        let sign = if to == 0.0 && !all { "=" } else { "==" };
        let value = format!("{sign}{}{}", if to < 0.0 { "-" } else { "+" }, to.abs());
        steps.push(step(set_command(side), json!({ "glyphs": [name], "layer": master, "value": value })));
    }
    update(font, &links.following(name, side), &on, &mut steps);
    Some(batch(label, steps))
}

/// Brings a side in line with what it follows, then the sides that follow it, in the drawings of `weight`.
pub fn agree(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, label: &str) -> CommandRef {
    let mut sides = vec![(Arc::from(name), side)];
    sides.extend(links.following(name, side));
    let on: Vec<&str> = weight.sources().collect();
    let mut steps = Vec::new();
    update(font, &sides, &on, &mut steps);
    batch(label, steps)
}

/// Lets `sides` follow `to`, each with its difference.
pub fn follow(font: &Font, links: &Links, sides: &[(Edge, f64)], to: &Edge, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    for ((name, side), extra) in sides {
        let on = masters(font, name);
        for master in &on {
            steps.push(step(set_command(*side), json!({ "glyphs": [&**name], "layer": master, "value": key(*side, to, *extra) })));
        }
        update(font, &links.following(name, *side), &on, &mut steps);
    }
    batch(label, steps)
}

/// Lets `sides` stand on their own with the room they have. A number takes a key away, so each master is given its own.
pub fn release(font: &Font, sides: &[Edge], now: impl Fn(&str, &str, Side) -> Option<f64>, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    for (name, side) in sides {
        for master in masters(font, name) {
            if let Some(value) = now(name, master, *side) {
                steps.push(step(set_command(*side), json!({ "glyphs": [&**name], "layer": master, "value": tidy(value) })));
            }
        }
    }
    batch(label, steps)
}

/// What was typed into a side's field.
#[derive(Clone, Debug, PartialEq)]
pub enum Entered {
    Value(f64),
    /// `=+18`: so much beyond the room of its parts for a letter made of parts, the number itself for any other.
    More(f64),
    Follow(Edge, f64),
}

/// Reads a number, a sum such as `50+12`, a difference such as `=+18`, or `= n`, `= n + 10`, `= o right`. `letter` gives the glyph for a character
/// or a name.
pub fn read(text: &str, side: Side, letter: impl Fn(&str) -> Option<Arc<str>>) -> Option<Entered> {
    let text = text.trim().replace(['\u{2212}', '–'], "-");
    if let Some(v) = sum(&text) {
        return Some(Entered::Value(v));
    }
    let signed = text.strip_prefix("==").or_else(|| text.strip_prefix('=')).map(str::trim_start).filter(|t| t.starts_with(['+', '-']));
    if let Some(more) = signed.and_then(sum) {
        return Some(Entered::More(more));
    }
    let rest = text.strip_prefix('=').unwrap_or(&text).trim();
    let (rest, mirrored) = rest.strip_prefix('|').map_or((rest, false), |r| (r.trim(), true));
    // A name may hold a hyphen, so the whole is tried before it is split.
    let split = rest.char_indices().skip(1).filter(|(_, c)| matches!(c, '+' | '-')).map(|(i, _)| i);
    let parts = std::iter::once((rest, "")).chain(split.map(|i| rest.split_at(i)));
    for (name, extra) in parts {
        let extra = if extra.is_empty() { Some(0.0) } else { sum(extra) };
        let mut words = name.split_whitespace();
        let (Some(name), word, None) = (words.next(), words.next(), words.next()) else { continue };
        let to = match word {
            None if mirrored => side.other(),
            None => side,
            Some("left") => Side::Left,
            Some("right") => Side::Right,
            Some(_) => continue,
        };
        if let (Some(extra), Some(glyph)) = (extra, letter(name)) {
            return Some(Entered::Follow((glyph, to), extra));
        }
    }
    None
}

/// The value of a sum: numbers joined by + and -.
fn sum(text: &str) -> Option<f64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    let mut total = 0.0;
    let mut start = 0;
    let cuts = text.char_indices().skip(1).filter(|(_, c)| matches!(c, '+' | '-')).map(|(i, _)| i);
    for end in cuts.chain([text.len()]) {
        total += text.get(start..end)?.parse::<f64>().ok()?;
        start = end;
    }
    (f64::is_finite(total) && total.abs() <= glyphcraft_model::MAX_COORDINATE).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(name: &str) -> Option<Arc<str>> {
        ["n", "o", "a-cy"].contains(&name).then(|| name.into())
    }

    #[test]
    fn what_is_typed_into_a_side_is_a_number_a_sum_or_a_letter() {
        let read = |t: &str| read(t, Side::Left, known);
        let to = |n: &str, side, extra| Some(Entered::Follow((n.into(), side), extra));
        assert_eq!(read(" 50 "), Some(Entered::Value(50.0)));
        assert_eq!(read("50+12-2"), Some(Entered::Value(60.0)));
        assert_eq!(read("\u{2212}6"), Some(Entered::Value(-6.0)));
        assert_eq!(read("= n"), to("n", Side::Left, 0.0));
        assert_eq!(read("n + 10"), to("n", Side::Left, 10.0));
        assert_eq!(read("=o right-4"), to("o", Side::Right, -4.0));
        assert_eq!(read("= o right"), to("o", Side::Right, 0.0));
        assert_eq!(read("=|o-4"), to("o", Side::Right, -4.0));
        assert_eq!(read("=a-cy"), to("a-cy", Side::Left, 0.0), "a hyphen in a name is no minus");
        assert_eq!(read("=+18"), Some(Entered::More(18.0)));
        assert_eq!(read("== \u{2212} 12"), Some(Entered::More(-12.0)));
        assert_eq!(read("= z"), None);
        assert_eq!(read("5++"), None);
    }

    #[test]
    fn a_key_says_the_side_and_the_difference() {
        assert_eq!(key(Side::Left, &("n".into(), Side::Left), 0.0), "=n");
        assert_eq!(key(Side::Left, &("o".into(), Side::Right), -4.0), "=|o-4");
        assert_eq!(key(Side::Right, &("n".into(), Side::Right), 10.004), "=n+10");
    }
}
