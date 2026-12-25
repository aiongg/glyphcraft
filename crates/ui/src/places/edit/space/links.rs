//! Which side follows which: read from the metrics keys, and the commands that change a side with all that follow it.
//!
//! The engine keeps a key such as `=n+10` with a glyph but does not apply it again when `n` changes; the side of `n`
//! and its followers therefore change in one batch.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::KeyInterp;
use glyphcraft_engine::components::AnchorCache;
use glyphcraft_engine::components::align::derives_width_cached;
use glyphcraft_engine::components::metrics::side_sources;
use glyphcraft_engine::interp::instance::source_weights;
use glyphcraft_engine::interp::sources::GlyphSources;
use glyphcraft_engine::interp::{Designspace, InterpOptions, Location};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_spacing::aligned::offset_amount;
use glyphcraft_spacing::keys::{Body, Op, Scope};
use glyphcraft_spacing::{
    Entry, Field, Referenced, derives_metrics_with, effective_key, evaluate_key_with, evaluate_with, glyph_metric, metrics_source, parse_field,
    parse_stored, reference,
};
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
    /// The key is one drawing's own, not the letter's.
    pub local: bool,
}

/// Every link of a font.
#[derive(Clone, Debug, Default)]
pub struct Links {
    links: HashMap<Edge, Link>,
    followers: HashMap<Edge, Vec<Edge>>,
    /// What the width of a letter follows, and the letters whose width follows that of a letter.
    widths: HashMap<Arc<str>, Link>,
    as_wide: HashMap<Arc<str>, Vec<Arc<str>>>,
    /// The document's glyph data, which says what alignment places and so which letters have the room of their parts.
    data: Option<GlyphData>,
    /// The sides that are let stand alone, whatever keys the drawings still have.
    alone: HashSet<Edge>,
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
    Some(Link { to, extra, scaled, key: text.to_string(), local: scope == Scope::Local })
}

impl Links {
    #[cfg(test)]
    pub fn read(font: &Font, data: Option<&GlyphData>) -> Links {
        Links::read_at(font, data, None)
    }

    /// The links as the drawings of `master` have them: a key can stand with one drawing alone. A letter without that
    /// drawing, and every letter with no master named, goes by its first one. `data` is the document's glyph data, or `None`
    /// for the built-in one.
    pub fn read_at(font: &Font, data: Option<&GlyphData>, master: Option<&str>) -> Links {
        let mut out = Links { data: data.cloned().or_else(|| GlyphData::new().ok()), ..Links::default() };
        let mut anchors = out.data.as_ref().map(AnchorCache::new);
        for glyph in font.glyphs.iter() {
            let Some(layer) = master.and_then(|id| layer(glyph, id)).or_else(|| glyph.layers.first()) else { continue };
            let sides: Vec<(Side, Link)> =
                [Side::Left, Side::Right].into_iter().filter_map(|side| Some((side, link_of(font, glyph, layer, Some(side))?))).collect();
            let width = link_of(font, glyph, layer, None);
            if sides.is_empty() && width.is_none() {
                continue;
            }
            // A letter made of parts has the room of its parts, whatever its keys name.
            if anchors.as_mut().is_some_and(|anchors| derives_width_cached(font, glyph, layer, anchors)) {
                continue;
            }
            for (side, link) in sides {
                let from: Edge = (glyph.name.as_str().into(), side);
                out.followers.entry(link.to.clone()).or_default().push(from.clone());
                out.links.insert(from, link);
            }
            if let Some(link) = width {
                let from: Arc<str> = glyph.name.as_str().into();
                out.as_wide.entry(Arc::clone(&link.to.0)).or_default().push(Arc::clone(&from));
                out.widths.insert(from, link);
            }
        }
        out
    }

    /// Whether `layer` of `glyph` has the room of its parts, which alignment gives it.
    fn has_parts_room(&self, font: &Font, glyph: &Glyph, layer: &Layer) -> bool {
        derives_metrics_with(font, self.data.as_ref(), glyph, layer)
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
        out.alone.insert(me);
        out
    }

    pub fn of(&self, name: &str, side: Side) -> Option<&Link> {
        self.links.get(&(Arc::from(name), side))
    }

    /// What a side of a letter follows, or its width with no side.
    fn followed(&self, name: &str, side: Option<Side>) -> Option<&Link> {
        side.map_or_else(|| self.width(name), |side| self.of(name, side))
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

/// Whether a key as it is typed has two signs: it links the held weight alone.
pub fn of_one_weight(text: &str) -> bool {
    signs(text.trim_start()).0 == Scope::Local
}

/// Where a key as it is typed holds, and what stands behind its signs.
pub fn signs(text: &str) -> (Scope, &str) {
    let Some(rest) = text.strip_prefix('=').map(str::trim_start) else { return (Scope::Glyph, text) };
    rest.strip_prefix('=').map_or((Scope::Glyph, rest), |rest| (Scope::Local, rest.trim_start()))
}

/// `key`, which has one sign, for where it is to hold.
fn signed(scope: Scope, key: String) -> String {
    if scope == Scope::Local { format!("={key}") } else { key }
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

fn command_of(field: Field) -> &'static str {
    match field {
        Field::Left => set_command(Side::Left),
        Field::Right => set_command(Side::Right),
        _ => "spacing.setWidth",
    }
}

/// Whether a master has spacing of its own, and not that of another one.
fn own(font: &Font, master: &str) -> bool {
    metrics_source(font, master).is_none_or(|from| from.id == master)
}

/// The drawings of `name` that the font is made of and that have spacing of their own, by layer id: its master layers,
/// then its intermediate and alternate layers.
pub fn layers<'f>(font: &'f Font, name: &str) -> Vec<&'f str> {
    let Some(glyph) = font.glyph(name) else { return Vec::new() };
    let masters = font.masters.iter().map(|m| m.id.as_str()).filter(|id| own(font, id) && glyph.layer(id).is_some());
    let others = glyph.layers.iter().filter(|l| !l.is_master_layer() && l.is_source_layer() && own(font, &l.master));
    masters.chain(others.map(|l| l.id.as_str())).collect()
}

/// Whether the drawing `id` can be given a number: an intermediate or alternate layer whose parts set its room cannot.
/// A master layer counts, so that the engine says why it refuses one.
fn takes(font: &Font, links: &Links, name: &str, id: &str) -> bool {
    let Some(glyph) = font.glyph(name) else { return false };
    layer(glyph, id).is_some_and(|l| l.is_master_layer() || !links.has_parts_room(font, glyph, l))
}

/// The [`layers`] of `name` that can be given a number.
pub fn writable<'f>(font: &'f Font, links: &Links, name: &str) -> Vec<&'f str> {
    layers(font, name).into_iter().filter(|id| takes(font, links, name, id)).collect()
}

/// The [`writable`] layers of `name` for the key `text` of `field`: an intermediate or alternate layer where the key has
/// no value, as where the letter it names cannot be calculated, keeps its number.
pub fn keyable<'f>(font: &'f Font, links: &Links, name: &str, field: Field, text: &str) -> Vec<&'f str> {
    let Ok(Entry::Key(key)) = parse_field(text, field, |n| font.glyph(n).is_some()) else { return writable(font, links, name) };
    let interp = KeyInterp::default();
    let master = |id: &str| font.glyph(name).and_then(|glyph| layer(glyph, id)).is_some_and(Layer::is_master_layer);
    let has_value =
        |id: &str| master(id) || links.data.as_ref().is_some_and(|data| evaluate_key_with(font, data, Some(&interp), name, id, field, &key).is_ok());
    writable(font, links, name).into_iter().filter(|id| has_value(id)).collect()
}

/// The drawings of `name` that the key `text` of `field` is given to: the [`keyable`] ones, of `weight` alone where one is
/// named. Where none of those can hold it they are all named, so that the engine says why.
pub fn held_by<'f>(font: &'f Font, links: &Links, weight: Option<&Weight>, name: &str, field: Field, text: &str) -> Vec<&'f str> {
    let can = keyable(font, links, name, field, text);
    let Some(weight) = weight else { return can };
    let known = |id: &String| {
        let drawing = font.glyph(name).and_then(|glyph| layer(glyph, id)).map(|layer| layer.id.as_str());
        drawing.or_else(|| font.master(id).ok().map(|master| master.id.as_str()))
    };
    let there: Vec<&str> = sources(font, weight, name).iter().filter_map(known).collect();
    let held: Vec<&str> = there.iter().copied().filter(|id| can.contains(id)).collect();
    if held.is_empty() { there } else { held }
}

/// The drawing of `glyph` with the id `id`, a master layer or any other.
pub fn layer<'f>(glyph: &'f Glyph, id: &str) -> Option<&'f Layer> {
    glyph.layers.iter().find(|l| l.id == id)
}

/// The drawings of `name` that the letter at `weight` is calculated from, by layer id, each with its part. A drawn weight
/// is its master. Between the drawings they are those the interpolation takes there, which for a glyph with an
/// intermediate layer are not the masters of the font.
pub fn drawings(font: &Font, weight: &Weight, name: &str) -> Vec<(String, f64)> {
    let counts = |parts: &[(String, f64)]| parts.iter().filter(|(_, part)| part.abs() > 1e-4).cloned().collect::<Vec<_>>();
    // A weight with neither a master nor a place lists masters: a change goes to every drawing each letter has at them.
    if weight.drawn.is_none() && weight.location.is_empty() {
        let Some(glyph) = font.glyph(name) else { return Vec::new() };
        let listed = |id: &str| layer(glyph, id).is_some_and(|l| weight.blend.iter().any(|(master, _)| *master == l.master));
        return layers(font, name).into_iter().filter(|id| listed(id)).map(|id| (id.to_string(), 1.0)).collect();
    }
    if weight.drawn.is_none() {
        let location = Location(weight.location.clone());
        let parts = Designspace::for_static(font, &location.0)
            .and_then(|(space, _)| GlyphSources::of(font, &space, name))
            .and_then(|sources| source_weights(font, &sources, &location, &InterpOptions::default()));
        // A letter that cannot be interpolated shows no number of its own to reach.
        if let Ok(parts) = parts {
            return counts(&parts);
        }
    }
    counts(&weight.blend)
}

/// The ids of [`drawings`].
pub fn sources(font: &Font, weight: &Weight, name: &str) -> Vec<String> {
    drawings(font, weight, name).into_iter().map(|(id, _)| id).collect()
}

/// The drawings of `name` that a change goes to when the number is typed for `typed`: those a key of `typed` reads from
/// the drawings `typed` is calculated from, so that a letter that follows gets the number. `None` when `name` lacks one.
pub fn moved(font: &Font, weight: &Weight, typed: &str, name: &str) -> Option<Vec<String>> {
    if typed == name || weight.drawn.is_some() || weight.location.is_empty() {
        return Some(sources(font, weight, name));
    }
    let (from, to) = (font.glyph(typed)?, font.glyph(name)?);
    // The letter's key reads what the engine takes for each drawing, which for a plain alternate layer is the master.
    let there = |id: String| match reference(font, to, layer(from, &id)?, true)? {
        Referenced::Layer(l) => Some(l.id.clone()),
        Referenced::At(_) => None,
    };
    let mut out: Vec<String> = sources(font, weight, typed).into_iter().map(there).collect::<Option<_>>()?;
    out.sort();
    out.dedup();
    Some(out)
}

/// What the drawings that a change at `weight` goes to are called, where the weight is none of them; none at a drawn one.
pub fn named(font: &Font, weight: &Weight, name: &str) -> Vec<String> {
    let Some(glyph) = font.glyph(name).filter(|_| weight.drawn.is_none()) else { return Vec::new() };
    let called = |id: String| {
        if let Ok(master) = font.master(&id) {
            return Some(master.name.clone());
        }
        let layer = layer(glyph, &id)?;
        let own = layer.info.attrs.coordinates.in_order(&font.axes);
        let at = font.axes.iter().zip(&*own).filter_map(|(axis, v)| Some(format!("{} {}", axis.name, (*v)?)));
        let at = at.collect::<Vec<_>>().join(" ");
        Some(layer.info.name.clone().filter(|n| !n.is_empty()).unwrap_or(at))
    };
    sources(font, weight, name).into_iter().filter_map(called).collect()
}

/// `name` and every letter that can change with its sides or its width.
fn concerned(links: &Links, name: &str) -> Vec<Arc<str>> {
    let mut out: Vec<Arc<str>> = vec![name.into()];
    let mut seen: HashSet<Arc<str>> = out.iter().cloned().collect();
    let mut at = 0;
    while let Some(name) = out.get(at).cloned() {
        at += 1;
        let sides = [Side::Left, Side::Right].into_iter().flat_map(|side| links.following(&name, side)).map(|(name, _)| name);
        let as_wide = links.as_wide.get(&name).into_iter().flatten().cloned();
        for next in sides.chain(as_wide) {
            if seen.insert(Arc::clone(&next)) {
                out.push(next);
            }
        }
    }
    out
}

/// The drawings in which what follows `name` is brought in line after a change at `weight`: those each letter concerned is
/// calculated from there.
pub fn reached(font: &Font, links: &Links, weight: &Weight, name: &str) -> Vec<String> {
    let mut out: Vec<String> = concerned(links, name).iter().flat_map(|name| sources(font, weight, name)).collect();
    out.sort();
    out.dedup();
    out
}

/// Every drawing of `name` and of what follows it, for a key that holds at every weight.
pub fn reached_anywhere<'f>(font: &'f Font, links: &Links, name: &str) -> Vec<&'f str> {
    let mut out: Vec<&str> = concerned(links, name).iter().flat_map(|name| layers(font, name)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The drawings in which what follows `name` is brought in line after a key was given to it: those of `weight` alone where
/// one is named.
pub fn brought(font: &Font, links: &Links, weight: Option<&Weight>, name: &str) -> Vec<String> {
    match weight {
        Some(weight) => reached(font, links, weight, name),
        None => reached_anywhere(font, links, name).into_iter().map(str::to_string).collect(),
    }
}

fn refs(ids: &[String]) -> Vec<&str> {
    ids.iter().map(String::as_str).collect()
}

/// The masters on which a side has a key to bring it in line with: imported fonts have some on single drawings, and a
/// master with the spacing of another one has none of its own.
pub fn keyed<'f>(font: &'f Font, name: &str, side: Side) -> Vec<&'f str> {
    keyed_in(font, name, field(side))
}

fn keyed_in<'f>(font: &'f Font, name: &str, field: Field) -> Vec<&'f str> {
    let Some(glyph) = font.glyph(name) else { return Vec::new() };
    let has = |id: &str| layer(glyph, id).is_some_and(|layer| effective_key(glyph, layer, field).is_some());
    layers(font, name).into_iter().filter(|id| has(id)).collect()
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
pub fn update(font: &Font, links: &Links, sides: &[Edge], on: &[&str], steps: &mut Vec<Value>) {
    if sides.is_empty() {
        return;
    }
    let freed = freed(steps);
    for (name, side) in sides {
        if !freed.contains(&(name.to_string(), Some(*side))) {
            update_in(font, links, name, Some(*side), on, steps);
        }
    }
}

fn update_in(font: &Font, links: &Links, name: &str, side: Option<Side>, on: &[&str], steps: &mut Vec<Value>) {
    if font.glyph(name).is_none_or(|glyph| glyph.info.locked) {
        return;
    }
    let has = keyed_in(font, name, side.map_or(Field::Width, field));
    let read = side.map_or(Field::Width, field);
    let interp = KeyInterp::default();
    // A further layer whose key cannot be brought in line stays as it is, and the others change.
    let can = |id: &str| {
        let master = font.glyph(name).and_then(|glyph| layer(glyph, id)).is_some_and(Layer::is_master_layer);
        let gives = |data: &GlyphData| evaluate_with(font, data, Some(&interp), name, id, read).is_ok();
        master || (takes(font, links, name, id) && links.data.as_ref().is_some_and(gives))
    };
    for master in on.iter().filter(|m| has.contains(*m) && can(m)) {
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
            update_in(font, links, name, side, on, steps);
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

/// Lets the width of a letter stand on its own, if it follows another one. A link that is that of a drawing alone goes in the
/// drawings `here`.
pub fn free_width(font: &Font, links: &Links, here: &[String], name: &str, steps: &mut Vec<Value>) {
    let_go(font, links, here, name, None, steps);
}

/// [`free_width`] for a side, or the width with no side.
fn let_go(font: &Font, links: &Links, here: &[String], name: &str, side: Option<Side>, steps: &mut Vec<Value>) {
    let Some(link) = links.followed(name, side) else { return };
    let on = if link.local { refs(here) } else { writable(font, links, name) };
    free_in(font, links, name, side.map_or(Field::Width, field), &on, steps);
}

/// Takes the key of `field` from the drawings `on` of `name`, which keep their numbers. The other drawings keep key and
/// number: where they go by the letter's key, which has to go, each gets it as its own.
pub fn free_in(font: &Font, links: &Links, name: &str, field: Field, on: &[&str], steps: &mut Vec<Value>) {
    let Some(glyph) = font.glyph(name) else { return };
    let scope = |id: &str| effective_key(glyph, layer(glyph, id)?, field).map(|(scope, _)| scope);
    let now = |id: &str| glyph_metric(font, glyph, layer(glyph, id)?, field).ok().flatten();
    let set = |id: &str, value: Value| step(command_of(field), json!({ "glyphs": [name], "layer": id, "value": value }));
    let here: Vec<(&str, Scope)> = on.iter().filter(|id| takes(font, links, name, id)).filter_map(|id| Some((*id, scope(id)?))).collect();
    if here.is_empty() {
        return;
    }
    let letters = field.key_in(&glyph.info.metrics_keys).filter(|text| !text.trim().is_empty());
    let own = letters.and_then(|text| parse_stored(text, Scope::Local, field, |n| font.glyph(n).is_some()).ok()).map(|key| key.display());
    if let (Some(key), Some(data)) = (own, links.data.as_ref()) {
        let interp = KeyInterp::default();
        let nudge = if field == Field::Left { "spacing.increaseLeftSidebearing" } else { "spacing.increaseRightSidebearing" };
        let goes_by_it = |id: &&str| scope(id) == Some(Scope::Glyph) && roomed(font, links, name, id).is_some();
        let others = layers(font, name).into_iter().filter(|id| !here.iter().any(|(one, _)| one == id));
        for id in others.filter(goes_by_it) {
            let given = evaluate_with(font, data, Some(&interp), name, id, field).ok().flatten();
            let Some((now, given)) = now(id).zip(given) else { continue };
            steps.push(set(id, key.as_str().into()));
            // The key brings the drawing in line. One that was out of step stays so.
            if (now - given).abs() > 1e-6 {
                steps.push(step(nudge, json!({ "glyphs": [name], "layer": id, "amount": now - given })));
            }
        }
    }
    let numbers: Vec<Value> = here.iter().filter_map(|(id, _)| Some(set(id, now(id)?.into()))).collect();
    // The first number takes a drawing's own key away, and the letter's comes out from under it.
    let under = letters.is_some() && here.iter().all(|(_, scope)| *scope == Scope::Local);
    let again = numbers.first().filter(|_| under).cloned();
    steps.extend(numbers);
    steps.extend(again);
}

/// Takes the link of the width, or of a side, away where the other one of the two is to follow: in the drawings `to` where the
/// new link is for `weight`, in all with no weight.
fn give_way(font: &Font, links: &Links, weight: Option<&Weight>, name: &str, side: Option<Side>, to: &[&str], steps: &mut Vec<Value>) {
    let Some(glyph) = font.glyph(name) else { return };
    let follows = |id: &str| layer(glyph, id).is_some_and(|layer| link_of(font, glyph, layer, side).is_some());
    let on: Vec<&str> = match weight {
        Some(_) => to.iter().copied().filter(|id| follows(id)).collect(),
        None if links.followed(name, side).is_some() => writable(font, links, name),
        None => return,
    };
    free_in(font, links, name, side.map_or(Field::Width, field), &on, steps);
}

/// The drawing `id` of `name`, where its room is its own and not that of its parts.
fn roomed<'f>(font: &'f Font, links: &Links, name: &str, id: &str) -> Option<(&'f Glyph, &'f Layer)> {
    let glyph = font.glyph(name)?;
    let drawing = layer(glyph, id).filter(|layer| !links.has_parts_room(font, glyph, layer))?;
    Some((glyph, drawing))
}

/// Whether the drawing `id` of `name` has a key of its own on a side, which the letter's key does not reach.
fn own_key(font: &Font, name: &str, id: &str, side: Side) -> bool {
    let drawing = font.glyph(name).and_then(|glyph| Some((glyph, layer(glyph, id)?)));
    drawing.is_some_and(|(glyph, layer)| matches!(effective_key(glyph, layer, field(side)), Some((Scope::Local, _))))
}

/// Lets a side of the drawing `id` stand on its own with the room it has.
fn free_drawing(font: &Font, name: &str, id: &str, side: Side, steps: &mut Vec<Value>) {
    let Some(glyph) = font.glyph(name) else { return };
    let now = layer(glyph, id).and_then(|layer| glyph_metric(font, glyph, layer, field(side)).ok().flatten());
    if let Some(now) = now {
        steps.push(step(set_command(side), json!({ "glyphs": [name], "layer": id, "value": now })));
    }
}

/// Moves a side by `delta` units at `weight`. A drawn weight changes its master; one between masters changes each master
/// it is made of by as much, which is what moves it by `delta`. Each drawing goes by its own key. A side that follows
/// another keeps following it with a new difference: at every weight by the letter's key, at this weight alone by the key
/// of a drawing. One that is a multiple of another stands on its own from then on, and so does a width that followed
/// another one; a drawing's multiple stays where the letter has a key that would take its place.
pub fn shift(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, delta: f64, label: &str) -> CommandRef {
    shift_as(font, links, weight, name, name, side, delta, label)
}

/// [`shift`] of `name` for a number typed or dragged at `typed`, which follows it.
#[allow(clippy::too_many_arguments)]
pub fn shift_as(font: &Font, links: &Links, weight: &Weight, typed: &str, name: &str, side: Side, delta: f64, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    free_width(font, links, &moved(font, weight, typed, name).unwrap_or_default(), name, &mut steps);
    shift_steps(font, links, weight, typed, name, side, delta, &mut steps);
    batch(label, steps)
}

/// The steps of [`shift`] that leave the link of the width: for a side whose other side gives what it takes.
#[allow(clippy::too_many_arguments)]
pub fn shift_steps(font: &Font, links: &Links, weight: &Weight, typed: &str, name: &str, side: Side, delta: f64, steps: &mut Vec<Value>) {
    let own = moved(font, weight, typed, name).unwrap_or_default();
    // The key each of those drawings goes by. A side that stands alone goes by none.
    let alone = links.alone.contains(&(name.into(), side));
    let goes_by: Vec<(&str, Option<Link>)> = own
        .iter()
        .map(|id| {
            let drawing = roomed(font, links, name, id).filter(|_| !alone);
            (id.as_str(), drawing.and_then(|(glyph, layer)| link_of(font, glyph, layer, Some(side))))
        })
        .collect();
    // The letter's key is changed once, for every drawing that takes it.
    let shared = goes_by.iter().filter_map(|(_, link)| link.as_ref()).find(|link| !link.local);
    let shared = shared.or_else(|| links.of(name, side).filter(|link| !link.local));
    let linked = shared.is_some() || goes_by.iter().any(|(_, link)| link.is_some());
    // A key gives each drawing a whole number. Between drawings a whole change keeps the blend of those within half a
    // unit of what was asked, on the side that rounds to it.
    let sums = goes_by.iter().filter_map(|(_, link)| link.as_ref()).any(|link| !link.scaled);
    let keyed = sums || links.of(name, side).is_some() || !links.following(name, side).is_empty();
    let delta = if keyed && weight.drawn.is_none() { (delta - 0.5).ceil() } else { delta };
    let behind = links.following(name, side);
    let me: Arc<str> = name.into();
    let command = match (side, delta >= 0.0) {
        (Side::Left, true) => "spacing.increaseLeftSidebearing",
        (Side::Left, false) => "spacing.decreaseLeftSidebearing",
        (Side::Right, true) => "spacing.increaseRightSidebearing",
        (Side::Right, false) => "spacing.decreaseRightSidebearing",
    };
    let nudge = |id: &str| step(command, json!({ "glyphs": [name], "layer": id, "amount": delta.abs() }));

    // A multiple of the letter's stands on its own from here on, on every drawing that takes it.
    let multiple = shared.is_some_and(|link| link.scaled);
    if multiple {
        let takes_it = |id: &&str| !own_key(font, name, id, side) && roomed(font, links, name, id).is_some();
        for id in writable(font, links, name).into_iter().filter(takes_it) {
            free_drawing(font, name, id, side, steps);
        }
    }
    let sum = shared.filter(|link| !link.scaled);
    if let Some(link) = sum {
        let key = key(side, &link.to, link.extra + delta);
        for id in keyable(font, links, name, field(side), &key).into_iter().filter(|id| !own_key(font, name, id, side)) {
            steps.push(step(set_command(side), json!({ "glyphs": [name], "layer": id, "value": key })));
        }
    }
    // A key of one drawing that is taken away would give way to the letter's, where that stays.
    let letters = font.glyph(name).and_then(|glyph| field(side).key_in(&glyph.info.metrics_keys));
    let gives_way = !multiple && letters.is_some_and(|text| !text.trim().is_empty());
    for (id, link) in &goes_by {
        if linked && font.glyph(name).is_none_or(|glyph| layer(glyph, id).is_none()) {
            continue;
        }
        match link {
            // The letter's key has it.
            Some(link) if !link.local && !link.scaled => {}
            Some(link) if !link.scaled => {
                // Two signs: the key of this drawing.
                let key = signed(Scope::Local, key(side, &link.to, link.extra + delta));
                if keyable(font, links, name, field(side), &key).contains(id) {
                    steps.push(step(set_command(side), json!({ "glyphs": [name], "layer": id, "value": key })));
                } else {
                    // The engine says why it cannot.
                    steps.push(nudge(id));
                }
            }
            _ => {
                // Another key of its own, on a side that is linked, would undo the change.
                if linked && !gives_way && own_key(font, name, id, side) && roomed(font, links, name, id).is_some() {
                    free_drawing(font, name, id, side, steps);
                }
                steps.push(nudge(id));
            }
        }
    }
    let changed;
    let on = if sum.is_some() {
        reached_anywhere(font, links, name)
    } else {
        let mut ids = reached(font, links, weight, name);
        ids.extend(own.iter().cloned());
        ids.sort();
        ids.dedup();
        changed = ids;
        refs(&changed)
    };
    update(font, links, &behind, &on, steps);
    widths(font, links, &[me], &behind, &on, steps);
}

/// What a side of a letter made of parts has beyond the room its parts give it, in the drawing `master`; `None` for a letter
/// that has its own room there.
fn offset_in(font: &Font, links: &Links, name: &str, master: &str, side: Side) -> Option<f64> {
    let glyph = font.glyph(name)?;
    let layer = layer(glyph, master).filter(|layer| links.has_parts_room(font, glyph, layer))?;
    let own = || {
        let (scope, text) = effective_key(glyph, layer, field(side))?;
        let key = parse_stored(text, scope, field(side), |n| font.glyph(n).is_some()).ok()?;
        offset_amount(&key, field(side))
    };
    Some(own().unwrap_or(0.0))
}

/// What a side of a letter made of parts has beyond the room of its parts at `weight`; `None` where no drawing of it is.
pub fn offset(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side) -> Option<f64> {
    let parts = drawings(font, weight, name).into_iter();
    parts.filter_map(|(master, part)| Some(part * offset_in(font, links, name, &master, side)?)).reduce(|sum, more| sum + more)
}

/// The letters whose room the left and the right side of a letter made of parts have at `weight`.
pub fn bases(font: &Font, data: Option<&GlyphData>, weight: &Weight, name: &str) -> Option<[String; 2]> {
    let glyph = font.glyph(name)?;
    let ids = sources(font, weight, name);
    let layer = ids.iter().filter_map(|id| layer(glyph, id)).find(|layer| derives_metrics_with(font, data, glyph, layer))?;
    side_sources(font, data?, name, &layer.id).ok().flatten()
}

/// The letter whose room `side` of a letter made of parts has at `weight`.
pub fn base(font: &Font, data: Option<&GlyphData>, weight: &Weight, name: &str, side: Side) -> Option<String> {
    bases(font, data, weight, name).map(|[left, right]| if side == Side::Left { left } else { right })
}

/// The letters made of parts that have the room of `name`, their first part.
pub fn built_on(font: &Font, links: &Links, name: &str) -> Vec<Arc<str>> {
    fn first(layer: &Layer) -> Option<&str> {
        layer.shapes.iter().find_map(|shape| if let Shape::Component(part) = shape { Some(part.glyph.as_str()) } else { None })
    }
    let on = |glyph: &Glyph| glyph.layers.first().is_some_and(|layer| first(layer) == Some(name) && links.has_parts_room(font, glyph, layer));
    font.glyphs.iter().filter(|glyph| on(glyph)).map(|glyph| glyph.name.as_str().into()).collect()
}

/// Gives a side of a letter made of parts `delta` units more than it has, beyond the room of its parts, in the drawings of
/// `weight`: it goes on with its parts and keeps the difference. `None` for a letter that has its own room.
pub fn shift_parts(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, delta: f64, label: &str) -> Option<CommandRef> {
    offset(font, links, weight, name, side)?;
    let all = font.glyph(name).is_some_and(|glyph| field(side).key_in(&glyph.info.metrics_keys).is_some());
    let mut steps = Vec::new();
    for master in &sources(font, weight, name) {
        let Some(now) = offset_in(font, links, name, master, side) else {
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
    let on = reached(font, links, weight, name);
    let on = refs(&on);
    update(font, links, &behind, &on, &mut steps);
    widths(font, links, &[name.into()], &behind, &on, &mut steps);
    Some(batch(label, steps))
}

/// Brings a side in line with what it follows, then the sides that follow it, in the drawings of `weight`.
pub fn agree(font: &Font, links: &Links, weight: &Weight, name: &str, side: Side, label: &str) -> CommandRef {
    let mut sides = vec![(Arc::from(name), side)];
    sides.extend(links.following(name, side));
    let on = reached(font, links, weight, name);
    let on = refs(&on);
    let mut steps = Vec::new();
    update(font, links, &sides, &on, &mut steps);
    widths(font, links, &[], &sides, &on, &mut steps);
    batch(label, steps)
}

/// Lets `sides` follow `to`, each with its difference.
pub fn follow(font: &Font, links: &Links, sides: &[(Edge, f64)], to: &Edge, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    for (me, extra) in sides {
        hold_side(font, links, None, me, &key(me.1, to, *extra), &mut steps);
    }
    batch(label, steps)
}

/// Lets `sides` follow what `key` names: at every weight, or at `weight` alone for a key with two signs.
pub fn hold(font: &Font, links: &Links, weight: &Weight, sides: &[Edge], key: &str, label: &str) -> CommandRef {
    let weight = of_one_weight(key).then_some(weight);
    let mut steps = Vec::new();
    for me in sides {
        hold_side(font, links, weight, me, key, &mut steps);
    }
    batch(label, steps)
}

/// The steps of [`hold`] for one side; with no weight, at every one.
fn hold_side(font: &Font, links: &Links, weight: Option<&Weight>, me: &Edge, key: &str, steps: &mut Vec<Value>) {
    let (name, side) = me;
    let to = held_by(font, links, weight, name, field(*side), key);
    // Beside a width that follows another one the left side can follow too: the right side has what is left.
    if *side == Side::Right {
        give_way(font, links, weight, name, None, &to, steps);
    }
    for master in to {
        steps.push(step(set_command(*side), json!({ "glyphs": [&**name], "layer": master, "value": key })));
    }
    let on = brought(font, links, weight, name);
    let on = refs(&on);
    let mut behind = links.following(name, *side);
    update(font, links, &behind, &on, steps);
    if *side == Side::Right {
        widths(font, links, &[Arc::clone(name)], &behind, &on, steps);
    } else {
        behind.insert(0, me.clone());
        widths(font, links, &[], &behind, &on, steps);
    }
}

/// Lets the widths of `names` follow what `key` names, where [`hold`] does. The right side of each has what is left, so it
/// follows no other there.
pub fn hold_width(font: &Font, links: &Links, weight: &Weight, names: &[Arc<str>], key: &str, label: &str) -> CommandRef {
    let weight = of_one_weight(key).then_some(weight);
    let mut steps = Vec::new();
    for name in names {
        let to = held_by(font, links, weight, name, Field::Width, key);
        give_way(font, links, weight, name, Some(Side::Right), &to, &mut steps);
        for master in to {
            steps.push(step("spacing.setWidth", json!({ "glyphs": [&**name], "layer": master, "value": key })));
        }
        let on = brought(font, links, weight, name);
        width_went(font, links, name, &refs(&on), &mut steps);
    }
    batch(label, steps)
}

/// Gives a letter whose width follows another one a width of its own, `delta` units more at `weight` than it has.
pub fn set_width(font: &Font, links: &Links, weight: &Weight, name: &str, delta: f64, label: &str) -> CommandRef {
    let mut steps = Vec::new();
    let here = sources(font, weight, name);
    free_width(font, links, &here, name, &mut steps);
    let_go(font, links, &here, name, Some(Side::Right), &mut steps);
    for master in &here {
        if let Some(layer) = font.glyph(name).and_then(|glyph| layer(glyph, master)) {
            let width = tidy(layer.width + delta).max(0.0);
            steps.push(step("spacing.setWidth", json!({ "glyphs": [name], "layer": master, "value": width })));
        }
    }
    let on = reached(font, links, weight, name);
    width_went(font, links, name, &refs(&on), &mut steps);
    batch(label, steps)
}

/// Brings the width of `name` in line after its left side moved: the right side gives what the left one takes.
pub fn keep_width(font: &Font, links: &Links, name: &str, on: &[&str], steps: &mut Vec<Value>) {
    update_in(font, links, name, None, on, steps);
    width_went(font, links, name, on, steps);
}

/// What follows the right side or the width of `name`, which changed at the masters `on`.
fn width_went(font: &Font, links: &Links, name: &str, on: &[&str], steps: &mut Vec<Value>) {
    let behind = links.following(name, Side::Right);
    update(font, links, &behind, on, steps);
    widths(font, links, &[name.into()], &behind, on, steps);
}

/// Lets `sides` stand on their own with the room they have. A number takes a key away, so each master is given its own. A link
/// that is that of a drawing alone goes at `weight` only.
pub fn release(
    font: &Font,
    links: &Links,
    weight: &Weight,
    sides: &[Edge],
    now: impl Fn(&str, &str, Side) -> Option<f64>,
    label: &str,
) -> CommandRef {
    let mut steps = Vec::new();
    for (name, side) in sides {
        if links.of(name, *side).is_some_and(|link| link.local) {
            free_in(font, links, name, field(*side), &refs(&sources(font, weight, name)), &mut steps);
            continue;
        }
        for master in writable(font, links, name) {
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
    Follow(Edge, f64, Scope),
    /// A multiple or a part of another side, with the key that says so.
    Scaled(Edge, String),
}

impl Entered {
    /// What `side` is to follow, and the key for it; `None` for a number.
    pub fn link(&self, side: Side) -> Option<(&Edge, String)> {
        match self {
            Entered::Follow(to, extra, scope) => Some((to, signed(*scope, key(side, to, *extra)))),
            Entered::Scaled(to, key) => Some((to, key.clone())),
            Entered::Value(_) | Entered::More(_) => None,
        }
    }

    /// Whether it is a letter or a side alone, with nothing to count.
    pub fn is_bare(&self) -> bool {
        matches!(self, Entered::Follow(_, extra, _) if *extra == 0.0)
    }
}

/// Reads a number, a sum such as `50+12`, a difference such as `=+18`, or `= n`, `= n + 10`, `= o right`, `= n * 1.2`. Two signs,
/// `== n`, link the held weight alone. `letter` gives the glyph for a character or a name.
pub fn read(text: &str, side: Side, letter: impl Fn(&str) -> Option<Arc<str>>) -> Option<Entered> {
    let text = text.trim().replace(['\u{2212}', '–'], "-");
    if let Some(v) = sum(&text) {
        return Some(Entered::Value(v));
    }
    let (scope, rest) = signs(&text);
    let more = Some(rest).filter(|rest| text.starts_with('=') && rest.starts_with(['+', '-']));
    if let Some(more) = more.and_then(sum) {
        return Some(Entered::More(more));
    }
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
        let key = signed(scope, format!("{}{op}{factor}", key(side, &to, 0.0)));
        return Some(Entered::Scaled(to, key));
    }
    // A name may hold a hyphen, so the whole is tried before it is split.
    let split = rest.char_indices().skip(1).filter(|(_, c)| matches!(c, '+' | '-')).map(|(i, _)| i);
    let parts = std::iter::once((rest, "")).chain(split.map(|i| rest.split_at(i)));
    for (name, extra) in parts {
        // `==5` is a number of the held weight, also where the font has a five.
        if scope == Scope::Local && sum(name).is_some() {
            continue;
        }
        let extra = if extra.is_empty() { Some(0.0) } else { sum(extra) };
        if let (Some(extra), Some(to)) = (extra, edge(name)) {
            return Some(Entered::Follow(to, extra, scope));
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
        let follow = |n: &str, side, extra, scope| Some(Entered::Follow((n.into(), side), extra, scope));
        let to = |n: &str, side, extra| follow(n, side, extra, Scope::Glyph);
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
        assert_eq!(read("== n + 10"), follow("n", Side::Left, 10.0, Scope::Local));
        assert_eq!(read("==|n/2"), scaled(Side::Right, "==|n/2"));
        let own = follow("n", Side::Left, -4.0, Scope::Local).and_then(|entered| Some(entered.link(Side::Left)?.1));
        assert_eq!(own.as_deref(), Some("==n-4"));
        for sum in ["=n/0", "=n*-2", "=n+10*2", "=n*2*2", "=(n+o)/2", "=5*2", "=n*1.2+10", "=n/2+10", "=n*2-1"] {
            assert_eq!(read(sum), None, "{sum}");
        }
        assert_eq!(read_width("= n", known), follow("n", Side::Right, 0.0, Scope::Glyph));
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
