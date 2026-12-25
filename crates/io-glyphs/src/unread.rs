//! What the reader cannot read inside a list or a kerning table: the other items become model
//! fields, and these are kept as the file has them and written back among the fields.
//!
//! | Read | Kept | Written |
//! |---|---|---|
//! | an item of a list | in the object's extra data under [`UNREAD_KEY`] and the list's key, by its place in the list | at its place, or at the end of a list that is shorter now |
//! | a value of a kerning table (or a side or master without pairs) | the same, as a table of those values alone | in the table, unless the font has the pair |
//! | an item of `axes`, `stems` or `numbers`, whose place the masters' value lists count | in an unnamed axis, stem or number ([`raw_item`]) | in its place, while nothing is set on it |
//! | a list of plain values (`stemValues`), a dictionary (`attr`) | whole, under its own key | until the field is set: [`losses`] then names it |
//!
//! [`warn`] names all of it on opening. A list with such an item also keeps its layout
//! ([`crate::LAYOUT_KEY`]), so a file saved without an edit of the list has it as it was.

use std::collections::{HashMap, HashSet};
use std::fmt;

use glyphcraft_model::{Axis, Extra, Family, Font, Instance, Layer, Master, NumberDef, StemDef};
use glyphcraft_plist::{Dict, Layout, Str, Value};

use crate::lenient::MAX_WARNINGS;
use crate::{keep_layout, list, take};

/// The prefix of the key under which an object keeps the unread part of the list or table of that
/// key: `{<place>: item}` for a list, the table without what was read for one of [`TABLES`].
const UNREAD_KEY: &str = "com.glyphcraft.glyphsUnread.";
/// The entry of an axis, stem or number that holds the unread item it stands for.
const ITEM: &str = "com.glyphcraft.glyphsUnreadItem";
/// Version 4's contextual kerning, which is read whole or not at all.
const KERNING_CONTEXT: &str = "kerningContext";
/// The keys whose value is a dictionary of dictionaries, not a list.
const TABLES: [&str; 5] = ["kerning", "vertKerning", "kerningLTR", "kerningRTL", "kerningVertical"];
/// How many places a warning about a list names.
const PLACES_NAMED: usize = 5;

/// Whether an extra entry is a record of this module, which no file has.
pub(crate) fn is_record(key: &str) -> bool {
    key.starts_with(UNREAD_KEY) || key == ITEM
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

/// The items of the list under `key` that `read` gives, each with whether the writer writes the
/// same text for it; the others are kept. An empty list stays as written. `layout`: whether a list
/// the writer would lay out otherwise keeps its layout even when every item is read.
pub(crate) fn take_items<T>(d: &mut Dict, key: &str, layout: bool, read: impl Fn(&Value) -> Option<(T, bool)>) -> Vec<T> {
    let Some(Value::Array(a)) = d.get(key) else { return Vec::new() };
    if a.items.is_empty() {
        return Vec::new();
    }
    let other_layout = a.layout != Layout::Multiline;
    let mut same_text = true;
    let mut out = Vec::with_capacity(a.items.len());
    let mut rest = Dict::new();
    for (i, item) in a.items.iter().enumerate() {
        match read(item) {
            Some((t, same)) => {
                same_text &= same;
                out.push(t);
            }
            None => rest.entries.push((Str::new(i.to_string()), item.clone())),
        }
    }
    let Some(source) = take(d, key) else { return out };
    // The unread items alone are written as they are; beside others, the writer may spell those
    // another way than the file.
    let relayout = if rest.is_empty() { !same_text || (layout && other_layout) } else { other_layout || !out.is_empty() };
    if !rest.is_empty() {
        keep(d, key, rest);
    }
    if relayout {
        keep_layout(d, key, source);
    }
    out
}

/// Keeps the unread part of the list or table `key`.
pub(crate) fn keep(d: &mut Dict, key: &str, unread: Dict) {
    d.entries.push((format!("{UNREAD_KEY}{key}").into(), Value::Dict(unread)));
}

/// Puts the items of `source` in the place of the unread ones kept from another form of the list.
pub(crate) fn restore(d: &mut Dict, key: &str, source: &[Value]) {
    let Some(Value::Dict(unread)) = d.get_mut(&format!("{UNREAD_KEY}{key}")) else { return };
    for (place, item) in &mut unread.entries {
        if let Some(whole) = place.as_str().parse::<usize>().ok().and_then(|i| source.get(i)) {
            *item = whole.clone();
        }
    }
}

/// The extra data of an axis, stem or number that stands for the unread item `raw`.
pub(crate) fn item_extra(raw: &Value) -> Extra {
    let mut extra = Extra::new();
    extra.push(Family::Glyphs, ITEM, raw.clone());
    extra
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

/// The unread items of the list `key`, by place.
pub(crate) fn items<'a>(extra: &'a Extra, key: &str) -> Vec<(usize, &'a Value)> {
    let entry = extra.of(Family::Glyphs).find(|e| e.key.as_str().strip_prefix(UNREAD_KEY) == Some(key));
    entry.and_then(|e| e.value.as_dict()).map(by_place).unwrap_or_default()
}

/// A UFO's lib sorts the places as text.
fn by_place(unread: &Dict) -> Vec<(usize, &Value)> {
    let mut out: Vec<_> = unread.entries.iter().map(|(k, v)| (k.as_str().parse().unwrap_or(usize::MAX), v)).collect();
    out.sort_by_key(|(i, _)| *i);
    out
}

/// The places the unread items of the list `key` had in the file.
pub(crate) fn places(extra: &Extra, key: &str) -> HashSet<usize> {
    items(extra, key).into_iter().map(|(i, _)| i).collect()
}

/// The places [`merge`] gives them in a list with `read` other items.
pub(crate) fn written_places(extra: &Extra, key: &str, read: usize) -> HashSet<usize> {
    let mut out = HashSet::new();
    let mut next = 0;
    for (placed, (i, _)) in items(extra, key).into_iter().enumerate() {
        let at = i.min(read.saturating_add(placed)).max(next);
        out.insert(at);
        next = at.saturating_add(1);
    }
    out
}

/// Puts what `extra` keeps unread back into the lists and tables among `entries`, and adds those
/// no field gives.
pub(crate) fn merge(entries: &mut Vec<(Str, Value)>, extra: &Extra) {
    for e in extra.of(Family::Glyphs) {
        let Value::Dict(unread) = &e.value else { continue };
        let kept = e.key.as_str();
        // Contextual kerning that did not read stays under its own key.
        let key = match kept.strip_prefix(UNREAD_KEY) {
            Some(key) => key,
            None if kept == KERNING_CONTEXT => kept,
            None => continue,
        };
        let is_table = TABLES.contains(&key) || key == KERNING_CONTEXT;
        match entries.iter().position(|(k, _)| k.as_str() == key) {
            Some(at) => match entries.get_mut(at) {
                Some((_, Value::Dict(table))) if is_table => add_missing(table, unread),
                Some((_, Value::Array(a))) if !is_table => a.items = woven(std::mem::take(&mut a.items), by_place(unread)),
                _ => {}
            },
            None if key == kept => {}
            None if is_table => entries.push((key.into(), e.value.clone())),
            None => entries.push((key.into(), list(woven(Vec::new(), by_place(unread))))),
        }
    }
}

/// `items` with each of `unread` at its place.
fn woven(items: Vec<Value>, unread: Vec<(usize, &Value)>) -> Vec<Value> {
    let mut out = Vec::with_capacity(items.len() + unread.len());
    let mut items = items.into_iter();
    for (at, value) in unread {
        while out.len() < at {
            let Some(item) = items.next() else { break };
            out.push(item);
        }
        out.push(value.clone());
    }
    out.extend(items);
    out
}

/// Adds the entries of `from` that `into` does not have, also in the dictionaries both have.
fn add_missing(into: &mut Dict, from: &Dict) {
    let places: HashMap<String, usize> = into.entries.iter().enumerate().map(|(i, (k, _))| (k.as_str().to_string(), i)).collect();
    for (key, value) in &from.entries {
        match places.get(key.as_str()) {
            Some(at) => {
                if let Some((_, Value::Dict(into))) = into.entries.get_mut(*at)
                    && let Value::Dict(from) = value
                {
                    add_missing(into, from);
                }
            }
            None => into.entries.push((key.clone(), value.clone())),
        }
    }
}

/// The unread item an axis, stem or number was made for.
fn raw_item(extra: &Extra) -> Option<&Value> {
    extra.get(Family::Glyphs, ITEM)
}

/// The unread item to write for an axis: `None` once something is set on it.
pub(crate) fn kept_axis(a: &Axis) -> Option<&Value> {
    raw_item(&a.extra).filter(|_| a.name.is_empty() && a.tag.is_empty() && !a.hidden)
}

/// [`kept_axis`] for a stem.
pub(crate) fn kept_stem(s: &StemDef) -> Option<&Value> {
    raw_item(&s.extra).filter(|_| s.name.is_empty() && !s.horizontal && s.filter.is_none())
}

/// [`kept_axis`] for a number.
pub(crate) fn kept_number(n: &NumberDef) -> Option<&Value> {
    raw_item(&n.extra).filter(|_| n.name.is_empty())
}

// ── reports ────────────────────────────────────────────────────────────────────────────────────

/// An object that keeps extra data, for a report.
#[derive(Clone, Copy)]
enum Place<'a> {
    Font,
    Master(&'a Master),
    Instance(&'a Instance),
    Snippet(&'a str),
    Glyph(&'a str),
    Layer(&'a str, &'a Layer),
    Background(&'a str, &'a Layer),
}

impl fmt::Display for Place<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Font => write!(f, "the font"),
            Place::Master(m) => write!(f, "master `{}`", if m.name.is_empty() { &m.id } else { &m.name }),
            Place::Instance(i) => write!(f, "instance `{}`", i.name),
            Place::Snippet(name) => write!(f, "feature code `{name}`"),
            Place::Glyph(name) => write!(f, "glyph `{name}`"),
            Place::Layer(glyph, l) => write!(f, "glyph `{glyph}`, layer `{}`", l.id),
            Place::Background(glyph, l) => write!(f, "glyph `{glyph}`, the background of layer `{}`", l.id),
        }
    }
}

/// Every object with extra data, with the keys whose value the reader leaves whole there when it
/// cannot read it, and whether a field is written over each. Not the font's `customParameters`: an
/// opened binary keeps its glyph order there beside the parameters.
fn each<'a>(font: &'a Font, version: u32, visit: &mut dyn FnMut(Place<'a>, &'a Extra, &[(&str, bool)])) {
    let v2 = version == 2;
    let guides = if v2 { "guideLines" } else { "guides" };
    let (features, kerning) = (&font.features, &font.kerning);
    let mut keys = vec![
        ("instances", !font.instances.is_empty()),
        ("featurePrefixes", !features.prefixes.is_empty()),
        ("classes", !features.classes.is_empty() || !font.groups.is_empty()),
        ("features", !features.features.is_empty()),
        ("DisplayStrings", !font.display_strings.is_empty()),
    ];
    if v2 {
        // A version 3 file's `kerning` that was read is kept as the file's spelling of the table.
        keys.push(("kerning", !kerning.ltr.is_empty() && !font.source.glyphs_v2_kerning));
        keys.push(("vertKerning", !kerning.vertical.is_empty()));
    } else {
        keys.extend([
            ("axes", !font.axes.is_empty()),
            ("stems", !font.stems.is_empty()),
            ("numbers", !font.numbers.is_empty()),
            ("properties", !font.info.properties.is_empty()),
            ("kerningLTR", !kerning.ltr.is_empty()),
            ("kerningRTL", !kerning.rtl.is_empty()),
            ("kerningVertical", !kerning.vertical.is_empty()),
        ]);
    }
    if version >= 4 {
        // Written beside the font's own ([`merge`]).
        keys.push((KERNING_CONTEXT, false));
    }
    visit(Place::Font, &font.extra, &keys);
    for s in features.prefixes.iter().chain(&features.classes).chain(&features.features) {
        visit(Place::Snippet(&s.name), &s.extra, &[]);
    }
    for m in font.masters.iter() {
        let mut keys = vec![(guides, !m.guides.is_empty()), ("customParameters", !m.params.is_empty())];
        if v2 {
            let stems = |horizontal: bool| font.stems.iter().zip(&m.stem_values).any(|(s, _)| s.horizontal == horizontal);
            keys.extend([("horizontalStems", stems(true)), ("verticalStems", stems(false))]);
        } else {
            keys.extend([
                ("axesValues", !m.location.is_empty()),
                ("metricValues", !m.metric_values.is_empty()),
                ("stemValues", !m.stem_values.is_empty()),
                ("numberValues", !m.number_values.is_empty()),
                ("properties", !m.properties.is_empty()),
            ]);
        }
        visit(Place::Master(m), &m.extra, &keys);
    }
    for i in font.instances.iter() {
        let keys = [
            ("customParameters", !i.params.is_empty()),
            ("properties", !i.properties.is_empty()),
            ("instanceInterpolations", !i.interpolation.is_empty()),
        ];
        visit(Place::Instance(i), &i.extra, &keys);
    }
    for g in font.glyphs.iter() {
        if !g.extra.is_empty() {
            let keys = [("partsSettings", !g.info.parts.is_empty()), ("tags", !v2 && !g.info.tags.is_empty())];
            visit(Place::Glyph(&g.name), &g.extra, if v2 { keys.get(..1).unwrap_or_default() } else { &keys });
        }
        for l in &g.layers {
            if !l.extra.is_empty() {
                let i = &*l.info;
                let mut keys = vec![
                    (guides, !i.guides.is_empty()),
                    ("annotations", !i.annotations.is_empty()),
                    ("hints", !i.hints.is_empty()),
                    ("backgroundImage", i.image.is_some()),
                    ("background", i.background.is_some()),
                ];
                if !v2 {
                    keys.push(("attr", crate::layer::has_attr_keys(&i.attrs)));
                    keys.push(("partSelection", !i.attrs.smart_poles.is_empty()));
                }
                visit(Place::Layer(&g.name, l), &l.extra, &keys);
            }
            if let Some(b) = &l.info.background
                && !b.extra.is_empty()
            {
                let keys = [
                    (guides, !b.guides.is_empty()),
                    ("annotations", !b.annotations.is_empty()),
                    ("hints", !b.hints.is_empty()),
                    ("backgroundImage", b.image.is_some()),
                ];
                visit(Place::Background(&g.name, l), &b.extra, &keys);
            }
        }
    }
}

/// Whether a value holds anything: an empty list or dictionary is kept only to be written again.
fn says_something(v: &Value) -> bool {
    match v {
        Value::Array(a) => !a.items.is_empty(),
        Value::Dict(d) => !d.is_empty(),
        Value::String(s) => !s.as_str().is_empty(),
        _ => true,
    }
}

/// The axes, stems and numbers made for unread items, with their list and place, and whether the
/// item itself is written still.
fn stand_ins(font: &Font) -> impl Iterator<Item = (&'static str, usize, bool)> {
    let axes = font.axes.iter().enumerate().filter(|(_, a)| raw_item(&a.extra).is_some()).map(|(i, a)| ("axes", i, kept_axis(a).is_some()));
    let stems = font.stems.iter().enumerate().filter(|(_, s)| raw_item(&s.extra).is_some()).map(|(i, s)| ("stems", i, kept_stem(s).is_some()));
    let numbers = font.numbers.iter().enumerate().filter(|(_, n)| raw_item(&n.extra).is_some());
    let numbers = numbers.map(|(i, n)| ("numbers", i, kept_number(n).is_some()));
    axes.chain(stems).chain(numbers)
}

/// Adds a warning for each list and table the reader could not read, or not all of.
pub(crate) fn warn(font: &Font, warnings: &mut Vec<String>) {
    let version = font.source.glyphs_version.unwrap_or(3);
    let mut found = Vec::new();
    each(font, version, &mut |place, extra, keys| {
        for e in extra.of(Family::Glyphs) {
            if found.len() >= MAX_WARNINGS {
                return;
            }
            let Some(key) = e.key.as_str().strip_prefix(UNREAD_KEY) else { continue };
            if TABLES.contains(&key) {
                found.push(format!("{place}: some values of `{key}` could not be read and are kept as the file has them"));
                continue;
            }
            let places: Vec<usize> = items(extra, key).into_iter().map(|(i, _)| i.saturating_add(1)).collect();
            let named: Vec<String> = places.iter().take(PLACES_NAMED).map(usize::to_string).collect();
            let more = if places.len() > PLACES_NAMED { ", …" } else { "" };
            found.push(format!(
                "{place}: {} of the items in the list `{key}` could not be read and are kept as the file has them (number {}{more})",
                places.len(),
                named.join(", ")
            ));
        }
        for (key, set) in keys {
            let unread = |v: &Value| says_something(v) && (matches!(v, Value::Array(_)) || *key == KERNING_CONTEXT || TABLES.contains(key));
            if !set && found.len() < MAX_WARNINGS && extra.get(Family::Glyphs, key).is_some_and(unread) {
                found.push(format!("{place}: `{key}` could not be read and is kept as the file has it"));
            }
        }
    });
    for (list, i, _) in stand_ins(font) {
        if found.len() < MAX_WARNINGS {
            found.push(format!("the font: number {} in the list `{list}` could not be read and is kept as the file has it, without a name", i + 1));
        }
    }
    warnings.append(&mut found);
}

/// What the file has that could not be read and that saving in `version` replaces, one line each.
pub(crate) fn losses(font: &Font, version: u32) -> Vec<String> {
    let mut out = Vec::new();
    let mut more = 0usize;
    let mut add = |line: String| if out.len() < MAX_WARNINGS { out.push(line) } else { more = more.saturating_add(1) };
    each(font, version, &mut |place, extra, keys| {
        for (key, set) in keys {
            if *set && extra.get(Family::Glyphs, key).is_some_and(says_something) {
                add(format!("{place}: `{key}` as the file had it, which could not be read and which the values set since replace"));
            }
        }
    });
    for (list, i, kept) in stand_ins(font) {
        // Version 2 holds the axes' items in its parameter; it has stems without names, and no numbers.
        if !kept || (version == 2 && list != "axes") {
            add(format!("the font: number {} in the list `{list}` as the file had it, which could not be read", i + 1));
        }
    }
    if version == 2 && crate::v2::replaces_unread_axes(font) {
        add("the font: the custom parameter `Axes` as the file had it, which could not be read and which the font's axes replace".into());
    }
    if more > 0 {
        out.push(format!("{more} more values the file had that could not be read"));
    }
    out
}
