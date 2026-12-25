//! Which side follows which: read from the metrics keys, and the commands that change a side with all that follow it.
//!
//! The engine keeps a key such as `=n+10` with a glyph but does not apply it again when `n` changes; the side of `n`
//! and its followers therefore change in one batch.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::components::metrics::side_sources;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_spacing::aligned::offset_amount;
use glyphcraft_spacing::keys::{Body, Op};
use glyphcraft_spacing::{Field, derives_metrics, effective_key, glyph_metric, metrics_source, parse_stored};
use serde_json::{Value, json};

use crate::places::shared::line::Side;
use crate::places::shared::weights::Weight;

/// A side of a letter.
pub type Edge = (Arc<str>, Side);

/// What a side follows: another side, and by how much it differs. A width that follows another one has a right side here.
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
#[derive(Clone, Debug, Default)]
pub struct Links {
    links: HashMap<Edge, Link>,
    followers: HashMap<Edge, Vec<Edge>>,
    /// What the width of a letter follows, and the letters whose width follows that of a letter.
    widths: HashMap<Arc<str>, Link>,
    as_wide: HashMap<Arc<str>, Vec<Arc<str>>>,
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

/// What the key of a side of `glyph` follows, or the key of its width with no side.
fn link_of(font: &Font, glyph: &Glyph, layer: &Layer, side: Option<Side>) -> Option<Link> {
    let field = side.map_or(Field::Width, field);
    let (scope, text) = effective_key(glyph, layer, field)?;
    let key = parse_stored(text, scope, field, |n| font.glyph(n).is_some()).ok()?;
    let Body::Name { name, mirrored, op, .. } = &key.body else { return None };
    if *name == glyph.name {
        return None;
    }
    let (extra, scaled) = match op {
        None => (0.0, false),
        Some(o) if o.op == Op::Add => (o.operand, false),
        Some(o) if o.op == Op::Sub => (-o.operand, false),
        Some(_) => (0.0, true),
    };
    // A width that is read at one master shows its key, as a multiple does.
    let scaled = scaled || (side.is_none() && key.master.is_some());
    let side = side.unwrap_or(Side::Right);
    let to: Edge = (name.as_str().into(), if *mirrored { side.other() } else { side });
    Some(Link { to, extra, scaled, key: text.to_string() })
}

impl Links {
    pub fn read(font: &Font) -> Links {
        let mut out = Links::default();
        for glyph in font.glyphs.iter() {
            // A letter made of parts has the room of its parts, whatever its keys name.
            let Some(layer) = glyph.layers.first().filter(|layer| !derives_metrics(font, layer)) else { continue };
            for side in [Side::Left, Side::Right] {
                let Some(link) = link_of(font, glyph, layer, Some(side)) else { continue };
                let from: Edge = (glyph.name.as_str().into(), side);
                out.followers.entry(link.to.clone()).or_default().push(from.clone());
                out.links.insert(from, link);
            }
            if let Some(link) = link_of(font, glyph, layer, None) {
                let from: Arc<str> = glyph.name.as_str().into();
                out.as_wide.entry(Arc::clone(&link.to.0)).or_default().push(Arc::clone(&from));
                out.widths.insert(from, link);
            }
        }
        out
    }

    /// What the width of a letter follows.
    pub fn width(&self, name: &str) -> Option<&Link> {
        self.widths.get(name)
    }

    /// Whether a side of `name`, or its width with no side, would follow itself if it followed `to`. A width has what its
    /// sides give it, and the right side has what a width that follows leaves it.
    pub fn loops(&self, name: &str, side: Option<Side>, to: &Edge) -> bool {
        let mut seen: HashSet<(&str, Option<Side>)> = HashSet::new();
        let mut open = vec![(&*to.0, side.map(|_| to.1))];
        while let Some((at, what)) = open.pop() {
            // The right side of a letter whose width follows depends on that width.
            if at == name && (what == side || (side.is_none() && what == Some(Side::Right))) {
                return true;
            }
            if !seen.insert((at, what)) {
                continue;
            }
            // Where the right side follows, the width does no longer.
            let width = self.widths.get(at).filter(|_| at != name || side != Some(Side::Right));
            match (what, width) {
                (None, Some(link)) => open.push((&link.to.0, None)),
                (None, None) => open.extend([(at, Some(Side::Left)), (at, Some(Side::Right))]),
                (Some(Side::Right), Some(_)) => open.extend([(at, None), (at, Some(Side::Left))]),
                (Some(side), _) => {
                    let link = self.links.get(&(Arc::from(at), side));
                    open.extend(link.map(|link| (&*link.to.0, Some(link.to.1))));
                }
            }
        }
        false
    }

    /// The links without that of one side.
    pub fn without(&self, name: &str, side: Side) -> Links {
        let mut out = self.clone();
        let me: Edge = (name.into(), side);
        if let Some(link) = out.links.remove(&me)
            && let Some(followers) = out.followers.get_mut(&link.to)
        {
            followers.retain(|one| *one != me);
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

/// Whether a master has spacing of its own, and not that of another one.
fn own(font: &Font, master: &str) -> bool {
    metrics_source(font, master).is_none_or(|from| from.id == master)
}

/// The masters that have a layer of `glyph` and spacing of their own.
fn masters<'f>(font: &'f Font, glyph: &str) -> Vec<&'f str> {
    let glyph = font.glyph(glyph);
    font.masters.iter().map(|m| m.id.as_str()).filter(|id| own(font, id) && glyph.is_some_and(|g| g.layer(id).is_some())).collect()
}

/// The masters on which a side has a key to bring it in line with: imported fonts have some on single drawings, and a
/// master with the spacing of another one has none of its own.
pub fn keyed<'f>(font: &'f Font, name: &str, side: Side) -> Vec<&'f str> {
    keyed_in(font, name, field(side))
}

fn keyed_in<'f>(font: &'f Font, name: &str, field: Field) -> Vec<&'f str> {
    let Some(glyph) = font.glyph(name) else { return Vec::new() };
    let has = |id: &str| glyph.layer(id).is_some_and(|layer| effective_key(glyph, layer, field).is_some());
    font.masters.iter().filter(|m| own(font, &m.id) && has(&m.id)).map(|m| m.id.as_str()).collect()
}

/// The sides, and widths with no side, that `steps` let stand on their own: a number there takes the key away, and the
/// engine refuses to bring a side without a key in line.
fn freed(steps: &[Value]) -> HashSet<(String, Option<Side>)> {
    let mut out = HashSet::new();
    for step in steps {
        let side = match step.get("command").and_then(Value::as_str) {
            Some("spacing.setLeftSidebearing") => Some(Side::Left),
            Some("spacing.setRightSidebearing") => Some(Side::Right),
            Some("spacing.setWidth") => None,
            _ => continue,
        };
        let params = step.get("params");
        let number = params.and_then(|p| p.get("value")).is_some_and(Value::is_number);
        let names = params.and_then(|p| p.get("glyphs")).and_then(Value::as_array);
        for name in names.into_iter().flatten().filter_map(Value::as_str) {
            let one = (name.to_string(), side);
            if number {
                out.insert(one)
            } else {
                out.remove(&one)
            };
        }
    }
    out
}

/// Brings `sides` in line with what they follow, on the masters `on`, after `steps`. Those of a locked letter stay.
pub fn update(font: &Font, sides: &[Edge], on: &[&str], steps: &mut Vec<Value>) {
    if sides.is_empty() {
        return;
    }
    let freed = freed(steps);
    for (name, side) in sides {
        if !freed.contains(&(name.to_string(), Some(*side))) {
            update_in(font, name, Some(*side), on, steps);
        }
    }
}

fn update_in(font: &Font, name: &str, side: Option<Side>, on: &[&str], steps: &mut Vec<Value>) {
    if font.glyph(name).is_none_or(|glyph| glyph.info.locked) {
        return;
    }
    let has = keyed_in(font, name, side.map_or(Field::Width, field));
    for master in on.iter().filter(|m| has.contains(*m)) {
        let field = side.map_or("width", field_name);
        steps.push(step("spacing.updateMetricsKey", json!({ "glyph": name, "layer": master, "field": field })));
    }
}

/// Brings the widths in line that follow those of the letters `moved`, and those of the letters whose sides `behind` went
/// along. A width that changes gives the right side another room, so the sides that follow that one come next.
pub fn widths(font: &Font, links: &Links, moved: &[Arc<str>], behind: &[Edge], on: &[&str], steps: &mut Vec<Value>) {
    if links.widths.is_empty() {
        return;
    }
    let freed = freed(steps);
    let update_one = |name: &str, side: Option<Side>, steps: &mut Vec<Value>| {
        if !freed.contains(&(name.to_string(), side)) {
            update_in(font, name, side, on, steps);
        }
    };
    let mut seen: HashSet<Arc<str>> = moved.iter().cloned().collect();
    let mut queue: VecDeque<Arc<str>> = moved.iter().cloned().collect();
    // A letter whose side changed keeps the width it follows.
    let along = |sides: &[Edge], seen: &mut HashSet<Arc<str>>, queue: &mut VecDeque<Arc<str>>, steps: &mut Vec<Value>| {
        for (name, _) in sides {
            if seen.insert(Arc::clone(name)) {
                update_one(name, None, steps);
                queue.push_back(Arc::clone(name));
            }
        }
    };
    along(behind, &mut seen, &mut queue, steps);
    while let Some(at) = queue.pop_front() {
        for next in links.as_wide.get(&at).into_iter().flatten() {
            if !seen.insert(Arc::clone(next)) {
                continue;
            }
            update_one(next, None, steps);
            queue.push_back(Arc::clone(next));
            let after = links.following(next, Side::Right);
            after.iter().for_each(|(name, side)| update_one(name, Some(*side), steps));
            along(&after, &mut seen, &mut queue, steps);
        }
    }
}

/// Lets the width of a letter stand on its own, if it follows another one.
pub fn free_width(font: &Font, links: &Links, name: &str, steps: &mut Vec<Value>) {
    let Some(glyph) = links.width(name).and_then(|_| font.glyph(name)) else { return };
    for master in masters(font, name) {
        if let Some(layer) = glyph.layer(master) {
            steps.push(step("spacing.setWidth", json!({ "glyphs": [name], "layer": master, "value": layer.width })));
        }
    }
}

/// Lets a side stand on its own with the room it has at each master.
fn free_side(font: &Font, name: &str, side: Side, steps: &mut Vec<Value>) {
    let Some(glyph) = font.glyph(name) else { return };
    for master in masters(font, name) {
        let now = glyph.layer(master).and_then(|layer| glyph_metric(font, glyph, layer, field(side)).ok().flatten());
        if let Some(now) = now {
            steps.push(step(set_command(side), json!({ "glyphs": [name], "layer": master, "value": now })));
        }
    }
}

/// Moves a side by `delta` units at `weight`. A drawn weight changes its master; one between masters changes each master
/// it is made of by as much, which is what moves it by `delta`. A side that follows another keeps following it with a
/// new difference, at every weight; one that is a multiple of another stands on its own from then on, and so does a width
/// that followed another one.
pub fn shift(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, delta: f64, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    free_width(font, links, name, &mut steps);
    shift_steps(font, links, weight, name, side, delta, &mut steps);
    batch(label, steps)
}

/// The steps of [`shift`] that leave the link of the width: for a side whose other side gives what it takes.
pub fn shift_steps(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, delta: f64, steps: &mut Vec<Value>) {
    let behind = links.following(name, side);
    let me: Arc<str> = name.into();
    if let Some(link) = links.of(name, side).filter(|l| !l.scaled) {
        let key = key(side, &link.to, link.extra + delta);
        let on = masters(font, name);
        for master in &on {
            steps.push(step(set_command(side), json!({ "glyphs": [name], "layer": master, "value": key })));
        }
        update(font, &behind, &on, steps);
        widths(font, links, &[me], &behind, &on, steps);
        return;
    }
    if links.of(name, side).is_some() {
        free_side(font, name, side, steps);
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
    update(font, &behind, &on, steps);
    widths(font, links, &[me], &behind, &on, steps);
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

/// The letters whose room the left and the right side of a letter made of parts have at `weight`.
pub fn bases(font: &Font, weight: &Weight, name: &str) -> Option<[String; 2]> {
    let glyph = font.glyph(name)?;
    let layer = weight.sources().filter_map(|master| glyph.layer(master)).find(|layer| derives_metrics(font, layer))?;
    side_sources(font, name, &layer.id).ok().flatten()
}

/// The letter whose room `side` of a letter made of parts has at `weight`.
pub fn base(font: &Font, weight: &Weight, name: &str, side: Side) -> Option<String> {
    bases(font, weight, name).map(|[left, right]| if side == Side::Left { left } else { right })
}

/// The letters made of parts that have the room of `name`, their first part.
pub fn built_on(font: &Font, name: &str) -> Vec<Arc<str>> {
    fn first(layer: &Layer) -> Option<&str> {
        layer.shapes.iter().find_map(|shape| if let Shape::Component(part) = shape { Some(part.glyph.as_str()) } else { None })
    }
    let on = |glyph: &Glyph| glyph.layers.first().is_some_and(|layer| first(layer) == Some(name) && derives_metrics(font, layer));
    font.glyphs.iter().filter(|glyph| on(glyph)).map(|glyph| glyph.name.as_str().into()).collect()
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
    let behind = links.following(name, side);
    update(font, &behind, &on, &mut steps);
    widths(font, links, &[name.into()], &behind, &on, &mut steps);
    Some(batch(label, steps))
}

/// Brings a side in line with what it follows, then the sides that follow it, in the drawings of `weight`.
pub fn agree(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, label: &str) -> CommandRef {
    let mut sides = vec![(Arc::from(name), side)];
    sides.extend(links.following(name, side));
    let on: Vec<&str> = weight.sources().collect();
    let mut steps = Vec::new();
    update(font, &sides, &on, &mut steps);
    widths(font, links, &[], &sides, &on, &mut steps);
    batch(label, steps)
}

/// Lets `sides` follow `to`, each with its difference.
pub fn follow(font: &Font, links: &Links, sides: &[(Edge, f64)], to: &Edge, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    for (me, extra) in sides {
        hold_side(font, links, me, &key(me.1, to, *extra), &mut steps);
    }
    batch(label, steps)
}

/// Lets `sides` follow what `key` names.
pub fn hold(font: &Font, links: &Links, sides: &[Edge], key: &str, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    for me in sides {
        hold_side(font, links, me, key, &mut steps);
    }
    batch(label, steps)
}

fn hold_side(font: &Font, links: &Links, me: &Edge, key: &str, steps: &mut Vec<Value>) {
    let (name, side) = me;
    // Beside a width that follows another one the left side can follow too: the right side has what is left.
    if *side == Side::Right {
        free_width(font, links, name, steps);
    }
    let on = masters(font, name);
    for master in &on {
        steps.push(step(set_command(*side), json!({ "glyphs": [&**name], "layer": master, "value": key })));
    }
    let mut behind = links.following(name, *side);
    update(font, &behind, &on, steps);
    if *side == Side::Right {
        widths(font, links, &[Arc::clone(name)], &behind, &on, steps);
    } else {
        behind.insert(0, me.clone());
        widths(font, links, &[], &behind, &on, steps);
    }
}

/// Lets the widths of `names` follow what `key` names. The right side of each has what is left, so it follows no other.
pub fn hold_width(font: &Font, links: &Links, names: &[Arc<str>], key: &str, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    for name in names {
        if links.of(name, Side::Right).is_some() {
            free_side(font, name, Side::Right, &mut steps);
        }
        let on = masters(font, name);
        for master in &on {
            steps.push(step("spacing.setWidth", json!({ "glyphs": [&**name], "layer": master, "value": key })));
        }
        width_went(font, links, name, &on, &mut steps);
    }
    batch(label, steps)
}

/// Gives a letter whose width follows another one a width of its own, `delta` units more at `weight` than it has.
pub fn set_width(font: &Font, links: &Links, weight: &Weight, name: &str, delta: f64, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    free_width(font, links, name, &mut steps);
    if links.of(name, Side::Right).is_some() {
        free_side(font, name, Side::Right, &mut steps);
    }
    let on: Vec<&str> = weight.sources().collect();
    for master in &on {
        if let Some(layer) = font.glyph(name).and_then(|glyph| glyph.layer(master)) {
            let width = tidy(layer.width + delta).max(0.0);
            steps.push(step("spacing.setWidth", json!({ "glyphs": [name], "layer": master, "value": width })));
        }
    }
    width_went(font, links, name, &on, &mut steps);
    batch(label, steps)
}

/// Brings the width of `name` in line after its left side moved: the right side gives what the left one takes.
pub fn keep_width(font: &Font, links: &Links, name: &str, on: &[&str], steps: &mut Vec<Value>) {
    update_in(font, name, None, on, steps);
    width_went(font, links, name, on, steps);
}

/// What follows the right side or the width of `name`, which changed at the masters `on`.
fn width_went(font: &Font, links: &Links, name: &str, on: &[&str], steps: &mut Vec<Value>) {
    let behind = links.following(name, Side::Right);
    update(font, &behind, on, steps);
    widths(font, links, &[name.into()], &behind, on, steps);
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
    /// A multiple or a part of another side, with the key that says so.
    Scaled(Edge, String),
}

impl Entered {
    /// What `side` is to follow, and the key for it; `None` for a number.
    pub fn link(&self, side: Side) -> Option<(&Edge, String)> {
        match self {
            Entered::Follow(to, extra) => Some((to, key(side, to, *extra))),
            Entered::Scaled(to, key) => Some((to, key.clone())),
            Entered::Value(_) | Entered::More(_) => None,
        }
    }

    /// Whether it is a letter or a side alone, with nothing to count.
    pub fn is_bare(&self) -> bool {
        matches!(self, Entered::Follow(_, extra) if *extra == 0.0)
    }
}

/// Reads a number, a sum such as `50+12`, a difference such as `=+18`, or `= n`, `= n + 10`, `= o right`, `= n * 1.2`. `letter` gives the glyph for a character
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
    let edge = |text: &str| -> Option<Edge> {
        let mut words = text.split_whitespace();
        let (Some(name), word, None) = (words.next(), words.next(), words.next()) else { return None };
        let to = match word {
            None if mirrored => side.other(),
            None => side,
            Some("left") => Side::Left,
            Some("right") => Side::Right,
            Some(_) => return None,
        };
        Some((letter(name)?, to))
    };
    if let Some((name, factor)) = rest.rfind(['*', '/']).and_then(|i| rest.split_at_checked(i)) {
        let (op, factor) = factor.split_at_checked(1)?;
        // The engine takes one number without a sign there; `n * 1.2 + 10` is a sum.
        let factor = Some(factor.trim()).filter(|f| f.chars().all(|c| c.is_ascii_digit() || c == '.')).and_then(sum);
        // `5 * 2` counts, also where the font has a five.
        let to = edge(name).filter(|_| sum(name).is_none());
        let (to, factor) = to.zip(factor.filter(|f| op == "*" || *f != 0.0))?;
        let key = format!("{}{op}{factor}", key(side, &to, 0.0));
        return Some(Entered::Scaled(to, key));
    }
    // A name may hold a hyphen, so the whole is tried before it is split.
    let split = rest.char_indices().skip(1).filter(|(_, c)| matches!(c, '+' | '-')).map(|(i, _)| i);
    let parts = std::iter::once((rest, "")).chain(split.map(|i| rest.split_at(i)));
    for (name, extra) in parts {
        let extra = if extra.is_empty() { Some(0.0) } else { sum(extra) };
        if let (Some(extra), Some(to)) = (extra, edge(name)) {
            return Some(Entered::Follow(to, extra));
        }
    }
    None
}

/// Reads what [`read`] does, for a width: a width follows widths, so a side that is named is none.
pub fn read_width(text: &str, letter: impl Fn(&str) -> Option<Arc<str>>) -> Option<Entered> {
    let named = |side: Side| read(text, side, &letter).is_some_and(|entered| entered.link(side).is_some_and(|(to, _)| to.1 != side));
    if named(Side::Left) || named(Side::Right) { None } else { read(text, Side::Right, &letter) }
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
        let scaled = |side, key: &str| Some(Entered::Scaled(("n".into(), side), key.into()));
        assert_eq!(read("= n * 1.20"), scaled(Side::Left, "=n*1.2"));
        assert_eq!(read("=|n/2"), scaled(Side::Right, "=|n/2"));
        assert_eq!(read("n right / 2"), scaled(Side::Right, "=|n/2"));
        for sum in ["=n/0", "=n*-2", "=n+10*2", "=n*2*2", "=(n+o)/2", "=5*2", "=n*1.2+10", "=n/2+10", "=n*2-1"] {
            assert_eq!(read(sum), None, "{sum}");
        }
        assert_eq!(read_width("= n", known), Some(Entered::Follow(("n".into(), Side::Right), 0.0)));
        assert_eq!(read_width("= n * 2", known), scaled(Side::Right, "=n*2"));
        assert_eq!(read_width("520", known), Some(Entered::Value(520.0)));
        for side in ["= n right", "= n left", "=|n"] {
            assert_eq!(read_width(side, known), None, "{side}");
        }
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
