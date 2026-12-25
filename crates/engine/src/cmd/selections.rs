//! Stored selections: node, anchor and component selections kept under names in the glyph's user
//! data ([`STORED_SELECTIONS`]), so the same parts can be selected again later, on any compatible
//! layer. Rows: `edit.storeSelection`, `edit.removeStoredSelection`, `edit.getStoredSelections`.
//! The shell's `edit.recallSelection` selects what `edit.getStoredSelections` maps onto the edited
//! layer; the reference font (`view.setReferenceFont`) is view state and lives in the shell.
//!
//! An entry is `{name, nodes: [[shape, node]…], anchors: [names], components: [shape indices], side?: "background"}`.
//! Indexes are kept, not positions, so on another master the nodes with the same indexes are
//! selected; entries a file holds in another shape are skipped, never an error. After an edit they are rewritten, so that they
//! name the same nodes and components ([`follow`]); `side` says that those are in the background now.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use glyphcraft_hinting::{InFile, Renumbered};
use glyphcraft_model::fc_keys::STORED_SELECTIONS;
use glyphcraft_model::plist::{Array, Dict, Num, Number, Str, Value as PValue};
use glyphcraft_model::{Font, Glyph, Kept, Layer, LayerParts, LayerSide, MAX_NAME_LEN};
use serde_json::{Map, json};

use super::*;
use crate::params::{MAX_TARGETS, Params, Targets};

/// Stored selections per glyph (`docs/plans/M13.md` § 3, limits).
pub const MAX_STORED_SELECTIONS: usize = 256;

const TARGETS: &[TargetKind] = &[TargetKind::Layer, TargetKind::Points, TargetKind::Shapes, TargetKind::Anchors];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "edit.storeSelection",
            "Store Selection",
            ["Edit", "Selection"],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", name: string, points?: [[shape, node]], shapes?: [index], anchors?: [name]} keep the given nodes, components and anchors under `name` in the glyph's data, replacing an entry of that name; every address must resolve in the layer and at least one must be given. The entry stays on its nodes and components when the drawing changes. What is deleted leaves it; for a node that lay at the same place as another one, the entry has that one then. A glyph keeps at most 256 entries; other entries the file holds stay as they are → {glyph, name, replaced: bool, count: entries, warnings: [text]}",
            has_doc,
            store
        )
        .targets(TARGETS),
        cmd!(
            "edit.removeStoredSelection",
            "Remove Stored Selection",
            [],
            None,
            "{glyph: name, name: string} delete the stored selection called `name` from the glyph's data; other entries the file holds stay as they are → {glyph, name, count: entries left (at most 256), warnings: [text]}",
            has_doc,
            remove
        ),
        cmd!(
            query "edit.getStoredSelections",
            "Get Stored Selections",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\", name?: string (only that entry)} the glyph's stored selections in stored order, each mapped onto the layer by index: what resolves there as target lists, and how many stored items do not. The `side` of an entry says where its own nodes and components are → {glyph, layer, selections: [{name, side: \"foreground\" | \"background\", points: [[shape, node]], shapes: [index], anchors: [name], missing: count}], warnings: [text] (entries the file holds with more than 100000 items in a list, listed cut)}",
            has_doc,
            get
        ),
    ]
}

/// One stored selection.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stored {
    pub name: String,
    pub nodes: Vec<(usize, usize)>,
    pub anchors: Vec<String>,
    pub components: Vec<usize>,
    /// The nodes and components are those of the background, which [`follow`] goes by: any layer side can be asked for them.
    pub background: bool,
    /// The file held more than [`MAX_TARGETS`] items in one of the lists, and the rest were left
    /// out. Not stored.
    pub truncated: bool,
}

impl Stored {
    fn to_plist(&self) -> PValue {
        let index = |i: usize| PValue::Number(Number::int(i64::try_from(i).unwrap_or(i64::MAX)));
        let array = |items: Vec<PValue>| PValue::Array(Array { items, ..Array::default() });
        let mut d = Dict::new();
        d.insert("name", PValue::String(Str::new(self.name.clone())));
        if !self.nodes.is_empty() {
            d.insert("nodes", array(self.nodes.iter().map(|&(s, n)| array(vec![index(s), index(n)])).collect()));
        }
        if !self.anchors.is_empty() {
            d.insert("anchors", array(self.anchors.iter().map(|a| PValue::String(Str::new(a.clone()))).collect()));
        }
        if !self.components.is_empty() {
            d.insert("components", array(self.components.iter().map(|&s| index(s)).collect()));
        }
        if self.background {
            d.insert(SIDE, PValue::String(Str::new(BACKGROUND)));
        }
        PValue::Dict(d)
    }

    /// An entry as a file holds it; `None` when it has no usable name. Malformed items are left
    /// out, and each list is cut at [`MAX_TARGETS`] (marked in `truncated`).
    fn from_plist(v: &PValue) -> Option<Self> {
        let d = v.as_dict()?;
        let name = d.get("name")?.as_str()?;
        if !usable_name(name) {
            return None;
        }
        let mut truncated = false;
        let mut items = |key: &str| {
            let all = d.get(key).and_then(PValue::as_array).map(|a| a.items.as_slice()).unwrap_or_default();
            truncated |= all.len() > MAX_TARGETS;
            all.iter().take(MAX_TARGETS).collect::<Vec<_>>()
        };
        let nodes = items("nodes")
            .into_iter()
            .filter_map(|p| {
                let pair = p.as_array()?;
                match pair.items.as_slice() {
                    [s, n] => Some((plist_index(s)?, plist_index(n)?)),
                    _ => None,
                }
            })
            .collect();
        let anchors = items("anchors").into_iter().filter_map(|a| a.as_str().filter(|a| usable_name(a)).map(str::to_string)).collect();
        let components = items("components").into_iter().filter_map(plist_index).collect();
        Some(Self { name: name.to_string(), nodes, anchors, components, background: is_background(v), truncated })
    }
}

/// The key of an entry whose nodes are those of the background, and its value.
const SIDE: &str = "side";
const BACKGROUND: &str = "background";

fn is_background(entry: &PValue) -> bool {
    entry.as_dict().and_then(|d| d.get(SIDE)).and_then(PValue::as_str) == Some(BACKGROUND)
}

/// A whole number of zero or more, written as a number or as text.
fn plist_index(v: &PValue) -> Option<usize> {
    let n = match v {
        PValue::Number(n) => n.value(),
        PValue::String(s) => Num::Int(s.as_str().trim().parse::<i64>().ok()?),
        _ => return None,
    };
    match n {
        Num::Int(i) => usize::try_from(i).ok(),
        Num::Float(f) if f.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&f) => Some(f as usize),
        Num::Float(_) => None,
    }
}

fn usable_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= MAX_NAME_LEN && !name.chars().any(char::is_control)
}

/// The stored selections of `glyph` in `font`, in stored order, at most
/// [`MAX_STORED_SELECTIONS`]. A later entry with a name seen before is left out.
pub fn stored(font: &Font, glyph: &str) -> Vec<Stored> {
    let Some(g) = font.glyph(glyph) else { return Vec::new() };
    let Some(list) = g.info.user_data.get(STORED_SELECTIONS).and_then(PValue::as_array) else { return Vec::new() };
    let mut out: Vec<Stored> = Vec::new();
    for item in &list.items {
        if out.len() >= MAX_STORED_SELECTIONS {
            break;
        }
        if let Some(s) = Stored::from_plist(item)
            && !out.iter().any(|o| o.name == s.name)
        {
            out.push(s);
        }
    }
    out
}

/// What of a stored selection resolves in one side of a layer: the target lists, and the count
/// of stored items that do not resolve there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mapped {
    pub points: Vec<(usize, usize)>,
    pub shapes: Vec<usize>,
    pub anchors: Vec<String>,
    pub missing: usize,
}

/// Maps `s` onto `parts` by index (nodes, components) and by name (anchors).
pub fn map_onto(s: &Stored, parts: glyphcraft_model::LayerParts) -> Mapped {
    let mut m = Mapped::default();
    for &(shape, node) in &s.nodes {
        if parts.node(shape, node).is_some() {
            m.points.push((shape, node));
        } else {
            m.missing += 1;
        }
    }
    for &shape in &s.components {
        if parts.shapes.get(shape).is_some() {
            m.shapes.push(shape);
        } else {
            m.missing += 1;
        }
    }
    for a in &s.anchors {
        if parts.anchor(a).is_some() {
            m.anchors.push(a.clone());
        } else {
            m.missing += 1;
        }
    }
    m
}

/// One warning for each entry of `list` that the file held longer than [`MAX_TARGETS`] items;
/// `kept` says what happened to the rest ("are listed").
fn truncation_warnings<'a>(list: impl IntoIterator<Item = &'a Stored>, kept: &str) -> Vec<String> {
    list.into_iter()
        .filter(|e| e.truncated)
        .map(|e| format!("stored selection `{}` holds more than {MAX_TARGETS} items in a list; only the first {MAX_TARGETS} {kept}", e.name))
        .collect()
}

fn selection_name<'a>(p: &Params<'a>) -> Result<&'a str> {
    let name = p.str("name")?;
    if !usable_name(name) {
        return Err(p.bad(format!("`name` must be 1 to {MAX_NAME_LEN} bytes of text without control characters")));
    }
    Ok(name)
}

/// Puts `entry` in place of the glyph's stored selection `name`, or after the others when there is none of that name;
/// without an entry, removes it. The other items of the list stay as the file holds them, those [`stored`] does not
/// read included. An empty list removes the key.
fn write(font: &mut Font, glyph: &str, name: &str, entry: Option<&Stored>) -> Result<()> {
    let named = |v: &PValue| v.as_dict().and_then(|d| d.get("name")).and_then(PValue::as_str) == Some(name);
    let mut g = font.glyph_mut(glyph)?;
    let data = &mut g.info.user_data.0;
    let mut items = match data.get_mut(STORED_SELECTIONS) {
        Some(PValue::Array(a)) => std::mem::take(&mut a.items),
        _ => Vec::new(),
    };
    match entry {
        Some(entry) => match items.iter_mut().find(|v| named(v)) {
            Some(item) => *item = entry.to_plist(),
            None => items.push(entry.to_plist()),
        },
        None => items.retain(|v| !named(v)),
    }
    match data.entries.iter().position(|(k, _)| k.as_str() == STORED_SELECTIONS) {
        Some(i) if items.is_empty() => {
            data.remove_at(i);
        }
        _ if items.is_empty() => {}
        _ => data.insert(STORED_SELECTIONS, PValue::Array(Array { items, ..Array::default() })),
    }
    g.info.tidy();
    Ok(())
}

/// The layers of a glyph before an edit and after it, those that decide first in front.
struct Layers<'a>(Vec<Pair<'a>>);

struct Pair<'a> {
    was: &'a Layer,
    now: &'a Layer,
    /// What went where; `None` when every number still names the same. Worked out when it is asked for.
    kept: OnceCell<Option<Kept<'a>>>,
    /// Which shapes are those of the file the edit took parts of ([`InFile::drawn`]).
    drawn: Option<&'a [Vec<bool>; 2]>,
}

/// What becomes of something a stored selection names.
enum Went<T> {
    /// It says what it said.
    Nowhere,
    To(T),
    Away,
}

/// Something a stored selection names that was there before an edit.
struct Found<T> {
    /// Where it is now.
    at: Option<(LayerSide, T)>,
    /// Whether the shape that has its old index now is the one the file has there ([`InFile`]).
    as_in_file: bool,
}

impl<T> Found<T> {
    /// For a list that is on the side `side` now: what is on the other one is gone from it. With `in_file` the list says the same in
    /// the file, and what is gone stands where the drawing is the file's.
    fn onto(self, side: LayerSide, in_file: bool) -> Went<T> {
        match self.at {
            Some((there, now)) if there == side => Went::To(now),
            _ if in_file && self.as_in_file => Went::Nowhere,
            _ => Went::Away,
        }
    }
}

impl<'a> Pair<'a> {
    /// What became of something in the shape `shape` of the side `side`; `same` is where it was.
    fn found<T>(&self, side: LayerSide, shape: usize, same: T, at: impl Fn(&Kept<'a>) -> Option<(LayerSide, T)>) -> Found<T> {
        let kept = self.kept.get_or_init(|| (!Kept::is_all(self.was, self.now)).then(|| Kept::numbered(self.was, self.now)));
        let at = kept.as_ref().map_or(Some((side, same)), at);
        let drawn = self.drawn.map(|[front, back]| if side == LayerSide::Foreground { front } else { back });
        Found { at, as_in_file: drawn.is_some_and(|drawn| drawn.get(shape) == Some(&true)) }
    }
}

impl<'a> Layers<'a> {
    fn of(was: &'a Glyph, now: &'a Glyph, first: Option<&str>, in_file: &'a InFile) -> Layers<'a> {
        let drawn = in_file.drawn.get(&now.name);
        let pair = |layer: &'a Layer| {
            let now = now.layers.iter().find(|now| now.id == layer.id)?;
            Some(Pair { was: layer, now, kept: OnceCell::new(), drawn: drawn.and_then(|layers| layers.get(&now.id)) })
        };
        let mut pairs: Vec<Pair<'a>> = was.layers.iter().filter_map(pair).collect();
        pairs.sort_by_key(|pair| Some(pair.was.id.as_str()) != first);
        Layers(pairs)
    }

    /// The first layer that had it on its side `side`, which is the one that decides.
    fn first(&self, side: LayerSide, had: impl Fn(LayerParts<'_>) -> bool) -> Option<&Pair<'a>> {
        self.0.iter().find(|pair| had(pair.was.parts(side)))
    }

    /// `None` for a node that no layer had.
    fn node(&self, side: LayerSide, (shape, node): (usize, usize)) -> Option<Found<(usize, usize)>> {
        let pair = self.first(side, |parts| parts.node(shape, node).is_some())?;
        Some(pair.found(side, shape, (shape, node), |kept| kept.node(side, shape, node).map(|(side, shape, node)| (side, (shape, node)))))
    }

    fn shape(&self, side: LayerSide, shape: usize) -> Option<Found<usize>> {
        let pair = self.first(side, |parts| parts.shapes.get(shape).is_some())?;
        Some(pair.found(side, shape, shape, |kept| kept.shape(side, shape)))
    }

    /// Whether some layer had one of these on its side `side`.
    fn had(&self, side: LayerSide, nodes: &[(usize, usize)], shapes: &[usize]) -> bool {
        self.0.iter().map(|pair| pair.was.parts(side)).any(|parts| {
            nodes.iter().any(|(shape, node)| parts.node(*shape, *node).is_some()) || shapes.iter().any(|shape| parts.shapes.get(*shape).is_some())
        })
    }

    /// The side on which the nodes and shapes of `entry` were, and the one on which they are. They change sides when all that is
    /// left of them did, as in a swap with the background.
    fn sides(&self, entry: &PValue) -> (LayerSide, LayerSide) {
        let nodes: Vec<(usize, usize)> = listed(entry, "nodes").iter().filter_map(plist_pair).collect();
        let shapes: Vec<usize> = listed(entry, "components").iter().filter_map(plist_index).collect();
        // One that a file holds without a side may have been stored from the background alone.
        let is_back = is_background(entry) || !self.had(LayerSide::Foreground, &nodes, &shapes) && self.had(LayerSide::Background, &nodes, &shapes);
        let (side, other) = if is_back { (LayerSide::Background, LayerSide::Foreground) } else { (LayerSide::Foreground, LayerSide::Background) };
        fn on<T>(found: Option<Found<T>>) -> Option<LayerSide> {
            found?.at.map(|(side, _)| side)
        }
        let mut now =
            nodes.iter().filter_map(|at| on(self.node(side, *at))).chain(shapes.iter().filter_map(|at| on(self.shape(side, *at)))).peekable();
        let crossed = now.peek().is_some() && now.all(|now| now == other);
        (side, if crossed { other } else { side })
    }
}

/// The items of the list `key` of an entry as a file holds them.
fn listed<'v>(entry: &'v PValue, key: &str) -> &'v [PValue] {
    entry.as_dict().and_then(|d| d.get(key)).and_then(PValue::as_array).map(|a| a.items.as_slice()).unwrap_or_default()
}

fn plist_pair(v: &PValue) -> Option<(usize, usize)> {
    match v.as_array()?.items.as_slice() {
        [shape, node] => Some((plist_index(shape)?, plist_index(node)?)),
        _ => None,
    }
}

/// What an entry says of nodes and components, whatever form a file gives its numbers.
#[derive(PartialEq)]
pub(crate) struct Said {
    pub name: Option<String>,
    nodes: Vec<Option<(usize, usize)>>,
    components: Vec<Option<usize>>,
    background: bool,
}

/// [`Said`] for each stored selection of `glyph`.
pub(crate) fn said(glyph: &Glyph) -> Vec<Said> {
    let list = glyph.info.user_data.get(STORED_SELECTIONS).and_then(PValue::as_array);
    let one = |entry: &PValue| Said {
        name: entry.as_dict().and_then(|d| d.get("name")).and_then(PValue::as_str).map(str::to_string),
        nodes: listed(entry, "nodes").iter().map(plist_pair).collect(),
        components: listed(entry, "components").iter().map(plist_index).collect(),
        background: is_background(entry),
    };
    list.map(|list| list.items.iter().map(one).collect()).unwrap_or_default()
}

/// `items` after an edit, with `had` those before it: each that was there goes where `went` says. In a list as long as it was,
/// another item at a place is one the edit wrote there. Items that can't be read stay. Two that become one are listed once. `None` when
/// all stay as they are.
fn followed<T: Copy + Eq + std::hash::Hash>(
    items: &[PValue],
    had: &[PValue],
    read: impl Fn(&PValue) -> Option<T>,
    went: impl Fn(T) -> Went<T>,
    write: impl Fn(T) -> PValue,
) -> Option<Vec<PValue>> {
    let before: Vec<Option<T>> = had.iter().map(&read).collect();
    let all: HashSet<T> = before.iter().copied().flatten().collect();
    let was_there = |k: usize, item: T| if items.len() == had.len() { before.get(k) == Some(&Some(item)) } else { all.contains(&item) };
    let mut changed = false;
    let mut out = Vec::with_capacity(items.len());
    let mut seen = HashSet::new();
    for (k, value) in items.iter().enumerate() {
        match read(value).filter(|item| was_there(k, *item)).map(|item| (item, went(item))) {
            Some((item, Went::To(now))) if now != item => {
                changed = true;
                if seen.insert(now) {
                    out.push(write(now));
                }
            }
            Some((_, Went::Away)) => changed = true,
            went => {
                if went.is_none_or(|(item, _)| seen.insert(item)) {
                    out.push(value.clone());
                }
            }
        }
    }
    changed.then_some(out)
}

/// Keeps the stored selections of `next`, which an edit made of `old`, on the nodes and components they name; both are numbered
/// states of one document. A selection belongs to the glyph and names no layer: the first master's layer decides where something
/// went, else the first that had it. What is gone leaves the entry, and so does what is left behind on the other side of the layer. A node that went where another
/// one lies is that one ([`Kept::node`]).
pub(crate) fn follow(old: &Font, next: &mut Font, done: &Renumbered) {
    if std::ptr::eq(old.glyphs.as_arcs(), next.glyphs.as_arcs()) {
        return;
    }
    let first = old.masters.first().map(|master| master.id.as_str());
    let index = |i: usize| PValue::Number(Number::int(i64::try_from(i).unwrap_or(i64::MAX)));
    let entries = |glyph: &'_ Glyph| -> Option<Vec<PValue>> {
        let list = glyph.info.user_data.get(STORED_SELECTIONS).and_then(PValue::as_array)?;
        (!list.items.is_empty()).then(|| list.items.clone())
    };
    let mut edits: Vec<(usize, Vec<PValue>)> = Vec::new();
    for (i, glyph) in next.glyphs.as_arcs().iter().enumerate() {
        let Some(was) = glyphcraft_hinting::changed_from(old, i, glyph, done) else { continue };
        let Some(mut items) = entries(glyph).filter(|_| !done.is_put_back(&glyph.name, "")) else { continue };
        let Some(had) = entries(was) else { continue };
        let name = |entry: &PValue| entry.as_dict()?.get("name")?.as_str().map(str::to_string);
        // The first of a name is the one that is read.
        let mut by_name: HashMap<String, &PValue> = HashMap::new();
        for entry in &had {
            if let Some(name) = name(entry) {
                by_name.entry(name).or_insert(entry);
            }
        }
        let layers = Layers::of(was, glyph, first, &done.in_file);
        let same_in_file = done.in_file.selections.get(&glyph.name);
        let mut changed = false;
        for entry in &mut items {
            let Some(name) = name(entry) else { continue };
            let Some(before) = by_name.get(&name).copied() else { continue };
            let (side, to) = layers.sides(before);
            let in_file = side == to && same_in_file.is_some_and(|names| names.contains(&name));
            let node = |at: (usize, usize)| layers.node(side, at).map_or(Went::Nowhere, |found| found.onto(to, in_file));
            let shape = |at: usize| layers.shape(side, at).map_or(Went::Nowhere, |found| found.onto(to, in_file));
            let pair = |(shape, node): (usize, usize)| PValue::Array(Array { items: vec![index(shape), index(node)], ..Array::default() });
            let nodes = followed(listed(entry, "nodes"), listed(before, "nodes"), plist_pair, node, pair);
            let components = followed(listed(entry, "components"), listed(before, "components"), plist_index, shape, index);
            let PValue::Dict(d) = entry else { continue };
            if side != to {
                changed = true;
                match d.entries.iter().position(|(key, _)| key.as_str() == SIDE) {
                    Some(at) if to == LayerSide::Foreground => _ = d.remove_at(at),
                    None if to == LayerSide::Foreground => {}
                    _ => d.insert(SIDE, PValue::String(Str::new(BACKGROUND))),
                }
            }
            for (key, list) in [("nodes", nodes), ("components", components)] {
                let Some(list) = list else { continue };
                changed = true;
                if !list.is_empty() {
                    d.insert(key, PValue::Array(Array { items: list, ..Array::default() }));
                } else if let Some(at) = d.entries.iter().position(|(k, _)| k.as_str() == key) {
                    d.remove_at(at);
                }
            }
        }
        if changed {
            edits.push((i, items));
        }
    }
    for (i, items) in edits {
        if let Some(mut glyph) = next.glyphs.get_mut_at(i) {
            glyph.info.user_data.0.insert(STORED_SELECTIONS, PValue::Array(Array { items, ..Array::default() }));
        }
    }
}

fn store(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.storeSelection", v)?;
    let name = selection_name(&p)?.to_string();
    let t = Targets::parse(&p)?;
    if !t.segments.is_empty() || !t.guides.is_empty() || !t.annotations.is_empty() {
        return Err(p.bad("only `points`, `shapes` and `anchors` can be stored"));
    }
    if !t.has_lists() {
        return Err(p.bad("nothing to store: give `points`, `shapes` or `anchors`"));
    }
    let font = s.font()?;
    t.resolve(font)?;
    let list = stored(font, &t.glyph);
    let entry = Stored {
        name: name.clone(),
        nodes: dedup(&t.points),
        anchors: dedup(&t.anchors),
        components: dedup(&t.shapes),
        background: t.side == LayerSide::Background,
        truncated: false,
    };
    let replaced = list.iter().any(|e| e.name == name);
    if !replaced && list.len() >= MAX_STORED_SELECTIONS {
        return Err(p.bad(format!("glyph `{}` already keeps {MAX_STORED_SELECTIONS} stored selections; remove one first", t.glyph)));
    }
    let warnings: Vec<String> = Vec::new();
    s.edit("Store Selection", |font| write(font, &t.glyph, &name, Some(&entry)))?;
    let count = stored(s.font()?, &t.glyph).len();
    Ok(json!({"glyph": t.glyph, "name": name, "replaced": replaced, "count": count, "warnings": warnings}))
}

/// `items` in their order, each kept once.
fn dedup<T: Clone + Eq + std::hash::Hash>(items: &[T]) -> Vec<T> {
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    items.iter().filter(|item| seen.insert(*item)).cloned().collect()
}

fn remove(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.removeStoredSelection", v)?;
    let glyph = p.str("glyph")?;
    let name = selection_name(&p)?;
    let font = s.font()?;
    if font.glyph(glyph).is_none() {
        return Err(p.bad(format!("there is no glyph `{glyph}`")));
    }
    if !stored(font, glyph).iter().any(|e| e.name == name) {
        return Err(p.bad(format!("glyph `{glyph}` has no stored selection `{name}`")));
    }
    let warnings: Vec<String> = Vec::new();
    s.edit("Remove Stored Selection", |font| write(font, glyph, name, None))?;
    let count = stored(s.font()?, glyph).len();
    Ok(json!({"glyph": glyph, "name": name, "count": count, "warnings": warnings}))
}

fn get(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.getStoredSelections", v)?;
    let only = match p.get("name") {
        Some(_) => Some(selection_name(&p)?),
        None => None,
    };
    let t = Targets::parse(&p)?;
    let font = s.font()?;
    let r = t.resolve(font)?;
    let list = stored(font, &t.glyph);
    if let Some(name) = only
        && !list.iter().any(|e| e.name == name)
    {
        return Err(p.bad(format!("glyph `{}` has no stored selection `{name}`", t.glyph)));
    }
    let shown = || list.iter().filter(|e| only.is_none_or(|n| n == e.name));
    let warnings = truncation_warnings(shown(), "are listed");
    let selections: Vec<Value> = shown()
        .map(|e| {
            let m = map_onto(e, r.parts);
            let mut o = Map::new();
            o.insert("name".into(), json!(e.name));
            o.insert("side".into(), json!(if e.background { BACKGROUND } else { "foreground" }));
            o.insert("points".into(), Value::Array(m.points.iter().map(|(s, n)| json!([s, n])).collect()));
            o.insert("shapes".into(), json!(m.shapes));
            o.insert("anchors".into(), json!(m.anchors));
            o.insert("missing".into(), json!(m.missing));
            Value::Object(o)
        })
        .collect();
    Ok(json!({"glyph": t.glyph, "layer": r.layer.id, "selections": selections, "warnings": warnings}))
}

#[cfg(test)]
mod tests {
    use super::dedup;

    /// A selection of every target a command takes is kept once each, in order, in linear time.
    #[test]
    fn dedup_keeps_the_first_of_each_in_order_and_scales() {
        assert_eq!(dedup(&[3, 1, 3, 2, 1]), [3, 1, 2]);
        let many: Vec<(usize, usize)> = (0..crate::params::MAX_TARGETS).map(|i| (i / 7, i % 7)).collect();
        assert_eq!(dedup(&many).len(), many.len());
    }
}
