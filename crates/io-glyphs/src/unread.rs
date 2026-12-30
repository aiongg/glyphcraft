//! What the reader cannot read inside a list or a kerning table: the other items become model
//! fields, and these are kept as the file has them and written back among the fields.
//!
//! | Read | Kept | Written |
//! |---|---|---|
//! | an item of a list | in the object's extra data under [`UNREAD_KEY`] and the list's key, by its place in the list | at its place, or at the end of a list that is shorter now |
//! | a value of a kerning table, or what stands where a side or master belongs | the same, as a table of those values alone | in the table, unless the font has the pair |
//! | an item of `axes`, `stems` or `numbers`, whose place the masters' value lists count | in an unnamed axis, stem or number ([`raw_item`]) | in its place, while nothing is set on it |
//! | a key of an axis, a list of plain values (`stemValues`), a dictionary (`attr`), a value that is not the list or dictionary it should be | whole, under its own key | until the field is set |
//!
//! Beside a list of values that count the font's definitions stands how many there were
//! ([`count_definitions`]): after one is removed, nobody can say which value was its.
//!
//! The format versions have some lists under different keys, and version 2 has no place for others
//! ([`key_in`]): [`for_version`] moves the kept parts, or leaves them out.
//!
//! [`warn`] names on opening everything in this table that the reader kept, [`losses`] before a save
//! what that save leaves out or replaces, and [`not_read`], when the format version changes, everything
//! the file had that no field holds. A list with an unread item also keeps its layout
//! ([`crate::LAYOUT_KEY`]), so a file saved without an edit of the list has it as it was.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use glyphcraft_model::{Axis, Extra, Family, Font, GlyphTable, Instance, Layer, Master, NumberDef, StemDef};
use glyphcraft_plist::{Dict, Layout, Num, Str, Value};
use serde_json::Value as Json;

use crate::lenient::MAX_WARNINGS;
use crate::{int, keep_layout, list, take};

/// The prefix of the key under which an object keeps the unread part of the list or table of that
/// key: `{<place>: item}` for a list, the table without what was read for one of [`TABLES`]. A number
/// for a list kept whole ([`count_definitions`]).
const UNREAD_KEY: &str = "com.glyphcraft.glyphsUnread.";
/// The entry of an axis, stem or number that holds the unread item it stands for.
const ITEM: &str = "com.glyphcraft.glyphsUnreadItem";
/// The entry of a version 2 font that says how many axis slots its masters' and instances' values were
/// read from, where the file states more ([`slots_read`]).
const SLOTS_READ: &str = "com.glyphcraft.glyphsUnread.axisSlots";
/// Version 4's contextual kerning, which is read whole or not at all.
const KERNING_CONTEXT: &str = "kerningContext";
/// The keys whose value is a dictionary of dictionaries, not a list.
const TABLES: [&str; 5] = ["kerning", "vertKerning", "kerningLTR", "kerningRTL", "kerningVertical"];
/// How many places a warning about a list names.
const PLACES_NAMED: usize = 5;

/// Whether an extra entry is a record of this module, which no file gets.
pub(crate) fn is_record(key: &str) -> bool {
    key.starts_with(UNREAD_KEY) || key == ITEM
}

/// The unread parts an object keeps, with the key of the list or table each is from.
fn parts(extra: &Extra) -> impl Iterator<Item = (&str, &Dict)> {
    extra.of(Family::Glyphs).filter_map(|e| Some((e.key.as_str().strip_prefix(UNREAD_KEY)?, e.value.as_dict()?)))
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

/// Takes entries with the keys of this module's records out of a document as parsed: they would be
/// taken for what the reader kept, and written into lists that then do not read. User data is not
/// looked at, and stays.
pub(crate) fn drop_records(d: &mut Dict) {
    fn within(v: &mut Value) {
        match v {
            Value::Dict(d) => drop_records(d),
            Value::Array(a) => a.items.iter_mut().for_each(within),
            _ => {}
        }
    }
    d.entries.retain(|(k, _)| !is_record(k.as_str()));
    d.entries.iter_mut().filter(|(k, _)| k.as_str() != "userData").for_each(|(_, v)| within(v));
}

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

/// The masters' lists of values that count definitions of the font, with how many of those it has.
/// Version 2 has other lists, which make its definitions.
fn definitions(font: &Font) -> [(&'static str, usize); 4] {
    [("axesValues", font.axes.len()), ("metricValues", font.metrics.len()), ("stemValues", font.stems.len()), ("numberValues", font.numbers.len())]
}

/// Keeps beside each of these lists that could not be read how many definitions the file has, and
/// for version 2 how many axis slots were read.
pub(crate) fn count_definitions(font: &mut Font) {
    count_slots(font);
    let counts = definitions(font);
    let unread = |m: &Master, key: &str| m.extra.get(Family::Glyphs, key).is_some_and(says_something);
    if font.source.glyphs_version == Some(2) || !font.masters.iter().any(|m| counts.iter().any(|(key, _)| unread(m, key))) {
        return;
    }
    for m in Arc::make_mut(&mut font.masters) {
        for (key, n) in counts {
            if unread(m, key)
                && let Ok(n) = i64::try_from(n)
            {
                m.extra.push(Family::Glyphs, format!("{UNREAD_KEY}{key}"), int(n));
            }
        }
    }
}

/// Keeps how many axis slots a version 2 font has axes for, when a master or instance states one
/// beyond them: that value is in no field, and the axes may be others by the time of a save.
fn count_slots(font: &mut Font) {
    if font.source.glyphs_version != Some(2) {
        return;
    }
    let axes = font.axes.len();
    let beyond = |extra: &Extra, slots: &[&str]| slots.iter().skip(axes).any(|key| extra.get(Family::Glyphs, key).is_some());
    let stated = font.masters.iter().any(|m| beyond(&m.extra, &crate::v2::MASTER_SLOTS))
        || font.instances.iter().any(|i| beyond(&i.extra, &crate::v2::INSTANCE_SLOTS));
    if stated && let Ok(n) = i64::try_from(axes) {
        Arc::make_mut(&mut font.extra).push(Family::Glyphs, SLOTS_READ, int(n));
    }
}

/// How many of version 2's axis slots the font's axis values were read from; a kept slot beyond them
/// is a value without an axis.
pub(crate) fn slots_read(font: &Font) -> usize {
    match font.extra.get(Family::Glyphs, SLOTS_READ).and_then(Value::as_num) {
        Some(Num::Int(n)) => usize::try_from(n).unwrap_or(0),
        _ => usize::MAX,
    }
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

/// The key under which `version` has the list or table `key` of another version, `None` when it has
/// none or its items say something else there: a guide's position and reference have other keys in
/// version 2. `of_font`: of the font itself, whose `properties` are single keys in version 2.
fn key_in(key: &str, of_font: bool, version: u32) -> Option<&str> {
    let v2 = version == 2;
    match key {
        "kerning" | "kerningLTR" => Some(if v2 { "kerning" } else { "kerningLTR" }),
        "vertKerning" | "kerningVertical" => Some(if v2 { "vertKerning" } else { "kerningVertical" }),
        "guides" | "kerningRTL" | "tags" if v2 => None,
        "properties" if v2 && of_font => None,
        "guideLines" if !v2 => None,
        _ => Some(key),
    }
}

/// Whether `version` has not every unread part of `extra` under the key it is kept for.
fn moves(extra: &Extra, of_font: bool, version: u32) -> bool {
    parts(extra).any(|(key, _)| key_in(key, of_font, version) != Some(key))
}

/// Gives the unread parts of `extra` the keys of `version` ([`key_in`]).
fn rekey(extra: &mut Extra, of_font: bool, version: u32) {
    if !moves(extra, of_font, version) {
        return;
    }
    let mut out = Extra::new();
    for e in extra.iter() {
        let part = e.key.as_str().strip_prefix(UNREAD_KEY).filter(|_| e.family == Family::Glyphs);
        match part.map(|key| key_in(key, of_font, version)) {
            None => out.push(e.family, e.key.clone(), e.value.clone()),
            Some(Some(key)) => out.push(e.family, format!("{UNREAD_KEY}{key}"), e.value.clone()),
            Some(None) => {}
        }
    }
    *extra = out;
}

/// The document with its unread parts under the keys `version` has for them, without those it has no
/// place for, which [`losses`] names.
pub(crate) fn for_version(font: &Font, version: u32) -> Cow<'_, Font> {
    let mut out = Cow::Borrowed(font);
    if moves(&font.extra, true, version) {
        rekey(Arc::make_mut(&mut out.to_mut().extra), true, version);
    }
    if font.masters.iter().any(|m| moves(&m.extra, false, version)) {
        for m in Arc::make_mut(&mut out.to_mut().masters) {
            rekey(&mut m.extra, false, version);
        }
    }
    let in_layer = |l: &Layer| moves(&l.extra, false, version) || l.info.background.as_ref().is_some_and(|b| moves(&b.extra, false, version));
    for (i, g) in font.glyphs.iter().enumerate() {
        if !moves(&g.extra, false, version) && !g.layers.iter().any(in_layer) {
            continue;
        }
        let Some(mut g) = out.to_mut().glyphs.get_mut_at(i) else { continue };
        rekey(&mut g.extra, false, version);
        for l in g.layers.iter_mut().filter(|l| in_layer(l)) {
            rekey(&mut l.extra, false, version);
            if let Some(b) = l.info.background.as_mut() {
                rekey(&mut b.extra, false, version);
            }
        }
    }
    out
}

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
    /// With its place in the list.
    Axis(usize, &'a Axis),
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
            Place::Axis(i, a) if a.name.is_empty() => write!(f, "axis number {}", i.saturating_add(1)),
            Place::Axis(_, a) => write!(f, "axis `{}`", a.name),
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
#[allow(clippy::type_complexity)]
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
        // A dictionary is written beside the font's own contexts ([`merge`]).
        let is_dict = font.extra.get(Family::Glyphs, KERNING_CONTEXT).is_some_and(|v| v.as_dict().is_some());
        keys.push((KERNING_CONTEXT, !kerning.context.is_empty() && !is_dict));
    }
    visit(Place::Font, &font.extra, &keys);
    let [name, tag, hidden] = if v2 { ["Name", "Tag", "Hidden"] } else { ["name", "tag", "hidden"] };
    for (i, a) in font.axes.iter().enumerate().filter(|(_, a)| !a.extra.is_empty()) {
        visit(Place::Axis(i, a), &a.extra, &[(name, !a.name.is_empty()), (tag, !a.tag.is_empty()), (hidden, a.hidden)]);
    }
    for s in features.prefixes.iter().chain(&features.classes).chain(&features.features) {
        visit(Place::Snippet(&s.name), &s.extra, &[]);
    }
    for m in font.masters.iter() {
        let mut keys = vec![(guides, !m.guides.is_empty()), ("customParameters", !m.params.is_empty())];
        if v2 {
            let stems = |horizontal: bool| font.stems.iter().zip(&*m.stem_values.in_order(&font.stems)).any(|(s, _)| s.horizontal == horizontal);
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

/// Adds a warning for everything the reader could not read and keeps (the table at the top).
pub(crate) fn warn(font: &Font, warnings: &mut Vec<String>) {
    let version = font.source.glyphs_version.unwrap_or(3);
    let mut found = Vec::new();
    let mut add = |line: String| {
        if found.len() < MAX_WARNINGS {
            found.push(line);
        }
    };
    each(font, version, &mut |place, extra, keys| {
        for (key, part) in parts(extra) {
            if TABLES.contains(&key) {
                add(format!("{place}: some values of `{key}` could not be read and are kept as the file has them"));
                continue;
            }
            let places: Vec<usize> = by_place(part).into_iter().map(|(i, _)| i.saturating_add(1)).collect();
            let named: Vec<String> = places.iter().take(PLACES_NAMED).map(usize::to_string).collect();
            let more = if places.len() > PLACES_NAMED { ", …" } else { "" };
            add(format!(
                "{place}: {} of the items in the list `{key}` could not be read and are kept as the file has them (number {}{more})",
                places.len(),
                named.join(", ")
            ));
        }
        for (key, set) in keys {
            if !set && extra.get(Family::Glyphs, key).is_some_and(says_something) {
                add(format!("{place}: `{key}` could not be read and is kept as the file has it"));
            }
        }
    });
    for (list, i, _) in stand_ins(font) {
        add(format!("the font: number {} in the list `{list}` could not be read and is kept as the file has it, without a name", i + 1));
    }
    if version == 2 && crate::v2::has_unread_axes(font) {
        add("the font: the custom parameter `Axes` could not be read and is kept as the file has it".into());
    }
    if version != 2 && !font.source.glyphs_v2_kerning && font.extra.get(Family::Glyphs, crate::V2_KERNING).is_some_and(says_something) {
        add("the font: `kerning`, which is a key of format version 2, was not read and is kept as the file has it".into());
    }
    warnings.append(&mut found);
}

/// How many values of `kept` have another in `written`, so that [`add_missing`] leaves them out.
fn replaced(written: &Dict, kept: &Dict) -> usize {
    let written = written.lookup();
    let count = |(key, value): &(Str, Value)| match (written.get(key.as_str()), value) {
        (None, _) => 0,
        (Some(Value::Dict(written)), Value::Dict(kept)) => replaced(written, kept),
        (Some(_), _) => 1,
    };
    kept.entries.iter().map(count).sum()
}

/// The kerning tables `version` writes, with how many of their unread values pairs of the font
/// replace.
fn replaced_kerning(font: &Font, version: u32) -> Vec<(&'static str, usize)> {
    let k = &font.kerning;
    let tables = if version == 2 {
        vec![("kerning", &k.ltr), ("vertKerning", &k.vertical)]
    } else {
        vec![("kerningLTR", &k.ltr), ("kerningRTL", &k.rtl), ("kerningVertical", &k.vertical)]
    };
    let mut out = Vec::new();
    for (key, table) in tables {
        let kept = parts(&font.extra).find(|(k, _)| key_in(k, true, version) == Some(key));
        if let Some((_, kept)) = kept
            && let Ok(Value::Dict(written)) = crate::write_kern_table(table)
        {
            out.push((key, replaced(&written, kept)));
        }
    }
    if version >= 4
        && let Some(Value::Dict(kept)) = font.extra.get(Family::Glyphs, KERNING_CONTEXT)
        && let Ok(Value::Dict(written)) = crate::write_kern_context(&k.context)
    {
        out.push((KERNING_CONTEXT, replaced(&written, kept)));
    }
    out
}

/// What the file has that could not be read and that saving in `version` leaves out, replaces or
/// parts from what it belongs to, one line each.
pub(crate) fn losses(font: &Font, version: u32) -> Vec<String> {
    let mut out = Vec::new();
    let mut more = 0usize;
    let mut add = |line: String| if out.len() < MAX_WARNINGS { out.push(line) } else { more = more.saturating_add(1) };
    let counts = definitions(font);
    each(font, version, &mut |place, extra, keys| {
        let of_font = matches!(place, Place::Font);
        for (key, _) in parts(extra).filter(|(key, _)| key_in(key, of_font, version).is_none()) {
            add(format!("{place}: what could not be read of `{key}`, which format version {version} has no place for"));
        }
        for (key, set) in keys {
            if !extra.get(Family::Glyphs, key).is_some_and(says_something) {
                continue;
            }
            // One of a key the object has twice gives way to the unread part of the other.
            if *set || parts(extra).any(|(k, _)| key_in(k, of_font, version) == Some(*key)) {
                add(format!("{place}: `{key}` as the file had it, which could not be read and which the values set since replace"));
                continue;
            }
            let was = match extra.get(Family::Glyphs, &format!("{UNREAD_KEY}{key}")).and_then(Value::as_num) {
                Some(Num::Int(n)) => usize::try_from(n).ok(),
                _ => None,
            };
            let now = counts.iter().find(|(k, _)| k == key).map(|(_, n)| *n);
            if let (Some(was), Some(now)) = (was, now)
                && now < was
            {
                add(format!(
                    "{place}: which value of `{key}` belongs to what: the list could not be read and has the values of {was}, and the font has {now} now"
                ));
            }
        }
    });
    for (key, n) in replaced_kerning(font, version).into_iter().filter(|(_, n)| *n > 0) {
        add(format!("the font: values of `{key}` as the file had them, which could not be read and which the pairs set since replace ({n})"));
    }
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
        out.push(format!("{more} more {values} the file had that could not be read", values = glyphcraft_model::noun(more, "value", "values")));
    }
    out
}

// ── a change of format version ─────────────────────────────────────────────────────────────────

/// One line for each value the file had that no field holds, when a document of version `from` is
/// written as version `to`: what could not be read, and keys this app does not know. Nothing says how
/// `to` reads such a value, so each is named. Those `to` has no place for are [`losses`]'s.
///
/// The values are found in the document's saved form, where every object holds them the same way, so
/// that no kind of object is left out.
pub(crate) fn not_read(font: &Font, from: u32, to: u32) -> Vec<String> {
    if from == to {
        return Vec::new();
    }
    let mut found = NotRead { font, from, to, v2_keys: crate::taken_v2_keys(&font.extra), named: Vec::new(), out: Vec::new(), more: 0 };
    // The glyphs one at a time: the saved form of a large font is large.
    let mut rest = font.clone();
    rest.glyphs = GlyphTable::default();
    rest.files = Default::default();
    rest.bitmap_strikes = Default::default();
    found.document("font", "the font", serde_json::to_value(&rest));
    for g in font.glyphs.iter() {
        found.document("glyph", &format!("glyph `{}`", g.name), serde_json::to_value(g));
    }
    for (list, i, kept) in stand_ins(font) {
        if kept && (to != 2 || list == "axes") {
            found.name("the font", &format!("number {} in the list `{list}`", i.saturating_add(1)));
        }
    }
    if from == 2 && crate::v2::has_unread_axes(font) {
        found.name("the font", "the custom parameter `Axes`");
    }
    found.say_named();
    if found.more > 0 {
        found.out.push(format!(
            "{} more {values} of the version {from} file, kept unread, which version {to} may not read",
            found.more,
            values = glyphcraft_model::noun(found.more, "value", "values")
        ));
    }
    found.out
}

/// Most places a line of [`NotRead`] names.
const MAX_PLACES: usize = 10;

/// The walk of [`not_read`]. An `owner` is the key an object stands under in the saved document.
struct NotRead<'a> {
    font: &'a Font,
    from: u32,
    to: u32,
    /// The version 2 names a version 3 or 4 file holds, which the reader took.
    v2_keys: Vec<String>,
    /// What was kept unread, how often, and the first places it is in.
    named: Vec<(String, usize, Vec<String>)>,
    out: Vec<String>,
    more: usize,
}

impl NotRead<'_> {
    fn name(&mut self, place: &str, what: &str) {
        if let Some((_, count, places)) = self.named.iter_mut().find(|(named, _, _)| named == what) {
            *count = count.saturating_add(1);
            if places.len() < MAX_PLACES {
                places.push(place.to_string());
            }
        } else if self.named.len() < MAX_WARNINGS {
            self.named.push((what.to_string(), 1, vec![place.to_string()]));
        } else {
            self.more = self.more.saturating_add(1);
        }
    }

    /// One line for each kind of value [`Self::name`] was given, with the places it is in.
    fn say_named(&mut self) {
        for (what, count, places) in std::mem::take(&mut self.named) {
            let more = count.saturating_sub(places.len());
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            let tail = format!("of the version {} file, kept unread, which version {} may not read", self.from, self.to);
            self.line(match places.as_slice() {
                [place] => format!("{place}: {what} {tail}"),
                _ => format!("{what} {tail}, in {count} places: {}{more}", places.join("; ")),
            });
        }
    }

    fn line(&mut self, line: String) {
        if self.out.len() < MAX_WARNINGS {
            self.out.push(line);
        } else {
            self.more = self.more.saturating_add(1);
        }
    }

    fn document(&mut self, owner: &str, place: &str, saved: serde_json::Result<Json>) {
        match saved {
            Ok(saved) => self.walk(owner, place, &saved),
            Err(_) => self.out.push(format!("{place}: what was kept unread of it could not be listed for version {}", self.to)),
        }
    }

    fn walk(&mut self, owner: &str, place: &str, saved: &Json) {
        match saved {
            Json::Array(items) => {
                for item in items {
                    let named = item_place(owner, place, item);
                    self.walk(owner, named.as_deref().unwrap_or(place), item);
                }
            }
            Json::Object(object) => {
                for (key, child) in object {
                    if key == "extra"
                        && let Ok(extra) = serde_json::from_value::<Extra>(child.clone())
                    {
                        self.entries(owner, place, &extra);
                    } else if key == "background" {
                        self.walk(key, &format!("{place}, the background"), child);
                    } else {
                        self.walk(key, place, child);
                    }
                }
            }
            _ => {}
        }
    }

    fn entries(&mut self, owner: &str, place: &str, extra: &Extra) {
        for e in extra.of(Family::Glyphs) {
            let key = e.key.as_str();
            // Stand-ins are named by their place in their list.
            if key == ITEM || !says_something(&e.value) {
                continue;
            }
            if let Some(list) = key.strip_prefix(UNREAD_KEY) {
                // A count of definitions is ours; a part without a place is [`losses`]'s.
                if e.value.as_dict().is_some() && key_in(list, owner == "font", self.to).is_some() {
                    self.name(place, &format!("items of `{list}`"));
                }
            } else if self.from == 2 && owner == "instances" && matches!(key, "active" | "exports") {
                // Both go ([`crate::convert`]): later versions refuse an instance with an `exports` they
                // cannot read.
                if !(crate::is_one(&e.value) || crate::is_zero(&e.value)) {
                    self.line(format!("{place}: `{key}` of the version 2 file, which could not be read and is left out"));
                }
            } else if !states_default(owner, key, &e.value) && !self.spells(owner, key, &e.value) {
                self.name(place, &format!("`{key}`"));
            }
        }
    }

    /// Whether an entry only spells a value a field holds, which a writer puts in its own form.
    fn spells(&self, owner: &str, key: &str, value: &Value) -> bool {
        let text = value.as_str().is_some();
        let braced = |n| value.as_str().is_some_and(|s| crate::v2::braced_numbers(s, n).is_some());
        let v2 = self.from == 2;
        let number = v2 && value.as_num().is_some();
        // One beyond the axes the file has is in no field.
        let slot = |slots: &[&str]| number && slots.iter().position(|k| *k == key).is_some_and(|i| i < slots_read(self.font));
        match (owner, key) {
            ("font", ".appVersion") => true,
            ("font", "kerning") => self.font.source.glyphs_v2_kerning,
            ("font", _) => self.v2_keys.iter().any(|k| k == key),
            // Read into the field, also when that was changed or emptied since.
            ("glyph", "unicode") => crate::convert::reads_as_code_points(value, self.from),
            ("component", "transform") => v2 && braced(6),
            ("anchors", "position") => v2 && braced(2),
            ("masters" | "instances", "name") => text,
            ("masters", _) => slot(&crate::v2::MASTER_SLOTS) || (number && crate::v2::metric_keys().any(|k| k == key)),
            ("instances", _) => slot(&crate::v2::INSTANCE_SLOTS),
            // What this app keeps on a guide, which it reads in every version.
            ("guides", "userData") => value.as_dict().is_some_and(|d| d.entries.iter().all(|(k, _)| k.as_str().starts_with("com.glyphcraft."))),
            ("params" | "properties" | "localized", "name" | "value" | "key" | "language") => text,
            _ => false,
        }
    }
}

/// Whether a value says what every version takes when its key is left out (the format documents'
/// defaults). The readers keep a stated default only to write it again.
fn states_default(owner: &str, key: &str, value: &Value) -> bool {
    match key {
        "visible" if owner == "instances" => crate::is_one(value),
        "locked"
        | "visible"
        | "hidden"
        | "fill"
        | "reversePaths"
        | "lockAngle"
        | "showMeasurement"
        | "isBold"
        | "isItalic"
        | "manualInterpolation"
        | "automatic"
        | "disabled"
        | "alignment" => crate::is_zero(value),
        "orientation" => crate::is_zero(value) || value.as_str() == Some("left"),
        _ => false,
    }
}

/// `place` with the item of the list `owner` named, for the lists whose items have names.
fn item_place(owner: &str, place: &str, item: &Json) -> Option<String> {
    let (what, field) = match owner {
        "masters" => ("master", "name"),
        "instances" => ("instance", "name"),
        "layers" => ("layer", "id"),
        "axes" => ("axis", "name"),
        "anchors" => ("anchor", "name"),
        _ => return None,
    };
    let name = item.get(field)?.as_str()?;
    Some(format!("{place}, {what} `{name}`"))
}
