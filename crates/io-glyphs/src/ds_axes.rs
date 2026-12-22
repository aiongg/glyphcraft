//! The axis data only a designspace states, kept in the font user data under
//! `org.glyphcraft.designspace` so that a designspace saved as `.glyphs` and opened again keeps it:
//! a discrete axis's values, the axis name in other languages, the STAT labels and design-axis
//! order, and a range the axis parameters do not give back.
//!
//! The key holds a dictionary whose `axes` list has one entry per axis with such data, named by
//! its tag:
//!
//! ```text
//! "org.glyphcraft.designspace" = {
//! axes = (
//! {
//! labelNames = { de = Breite; };
//! labels = ({ elidable = 1; name = Normal; userValue = 100; });
//! ordering = 1;
//! range = (75, 100, 125);
//! tag = wdth;
//! values = (75, 100, 125);
//! }
//! );
//! };
//! ```
//!
//! Reading takes the key out of the user data only when every entry parses and names an axis of
//! the font; otherwise the key stays in the user data as it was.

use std::borrow::Cow;

use glyphcraft_model::{Axis, AxisLabel, AxisRange, Font, LangName, LocationLabel, MAX_LOCATION_LABELS, UserData};
use glyphcraft_plist::{Array, Dict, Layout, Num, Number, Str, Value};

use crate::{int, list, string};

/// The font user data key that holds the axis data.
pub(crate) const KEY: &str = "org.glyphcraft.designspace";

/// The font user data key that holds the location labels (`STAT` format 4).
pub(crate) const LABELS_KEY: &str = "org.glyphcraft.locationLabels";

/// The range written for axis `i`: the stated one, when the axis parameters give back another.
fn range_to_keep(font: &Font, i: usize) -> Option<AxisRange> {
    let r = font.axes.get(i)?.range?;
    let m = glyphcraft_model::axes::mapping(font, i);
    ((m.minimum(), m.default, m.maximum()) != (r.minimum, r.default, r.maximum)).then_some(r)
}

/// Whether axis `i` has data the format has no key for.
pub(crate) fn has_data(font: &Font, i: usize) -> bool {
    font.axes.get(i).is_some_and(|a| !a.values.is_empty() || !a.label_names.is_empty() || !a.labels.is_empty() || a.ordering.is_some())
        || range_to_keep(font, i).is_some()
}

fn number(f: f64) -> Option<Value> {
    Number::float(f).map(Value::Number)
}

fn numbers(values: impl IntoIterator<Item = f64>, layout: Layout) -> Value {
    Value::Array(Array { items: values.into_iter().filter_map(number).collect(), layout, ..Default::default() })
}

fn dict(entries: Vec<(&str, Value)>) -> Value {
    Value::Dict(Dict { entries: entries.into_iter().map(|(k, v)| (Str::new(k), v)).collect(), ..Default::default() })
}

fn names(names: &[LangName]) -> Value {
    Value::Dict(Dict { entries: names.iter().map(|n| (Str::new(n.language.as_str()), string(&n.name))).collect(), ..Default::default() })
}

/// A STAT label as a dictionary, keys sorted byte-wise. A label whose value is not finite is
/// left out.
fn label(l: &AxisLabel) -> Option<Value> {
    let mut e = Vec::new();
    if l.elidable {
        e.push(("elidable", int(1)));
    }
    if let Some(v) = l.linked_user_value.and_then(number) {
        e.push(("linkedUserValue", v));
    }
    e.push(("name", string(&l.name)));
    if !l.names.is_empty() {
        e.push(("names", names(&l.names)));
    }
    if l.older_sibling {
        e.push(("olderSibling", int(1)));
    }
    if let Some(v) = l.user_maximum.and_then(number) {
        e.push(("userMaximum", v));
    }
    if let Some(v) = l.user_minimum.and_then(number) {
        e.push(("userMinimum", v));
    }
    e.push(("userValue", number(l.user_value)?));
    Some(dict(e))
}

/// The entry of axis `i`, keys sorted byte-wise.
fn axis_entry(font: &Font, i: usize, a: &Axis) -> Value {
    let mut e = Vec::new();
    if !a.label_names.is_empty() {
        e.push(("labelNames", names(&a.label_names)));
    }
    if !a.labels.is_empty() {
        e.push(("labels", list(a.labels.iter().filter_map(label).collect())));
    }
    if let Some(o) = a.ordering {
        e.push(("ordering", int(o)));
    }
    if let Some(r) = range_to_keep(font, i) {
        e.push(("range", numbers([r.minimum, r.default, r.maximum], Layout::Compact)));
    }
    e.push(("tag", string(&a.tag)));
    if !a.values.is_empty() {
        e.push(("values", numbers(a.values.iter().copied(), Layout::Compact)));
    }
    dict(e)
}

/// A location label as a dictionary, keys sorted byte-wise.
fn location_label(l: &LocationLabel) -> Value {
    let mut e = Vec::new();
    if l.elidable {
        e.push(("elidable", int(1)));
    }
    let mut location: Vec<&(String, f64)> = l.location.iter().collect();
    location.sort_by(|a, b| a.0.cmp(&b.0));
    e.push(("location", dict(location.into_iter().filter_map(|(t, v)| Some((t.as_str(), number(*v)?))).collect())));
    e.push(("name", string(&l.name)));
    if !l.names.is_empty() {
        e.push(("names", names(&l.names)));
    }
    if l.older_sibling {
        e.push(("olderSibling", int(1)));
    }
    dict(e)
}

fn read_location_label(v: &Value) -> Option<LocationLabel> {
    let d = v.as_dict()?;
    let location =
        d.get("location")?.as_dict()?.entries.iter().map(|(k, v)| Some((k.as_str().to_string(), finite(v)?))).collect::<Option<Vec<_>>>()?;
    Some(LocationLabel {
        name: d.get("name")?.as_str()?.to_string(),
        location,
        elidable: flag(d.get("elidable"))?,
        older_sibling: flag(d.get("olderSibling"))?,
        names: read_names(d.get("names"))?,
    })
}

/// Puts `value` under `key` of the user data, at its sorted place or in place of the one there.
fn put(user: &mut UserData, key: &str, value: Value) {
    let entries = &mut user.0.entries;
    match entries.iter().position(|(k, _)| k.as_str() == key) {
        Some(i) => {
            if let Some(slot) = entries.get_mut(i) {
                slot.1 = value;
            }
        }
        None => {
            let at = entries.iter().position(|(k, _)| k.as_str().as_bytes() > key.as_bytes()).unwrap_or(entries.len());
            entries.insert(at, (Str::new(key), value));
        }
    }
}

/// The user data as written: with the keys holding the axis data and the location labels, when
/// the font has any.
pub(crate) fn user_data<'a>(font: &Font, user: Cow<'a, UserData>) -> Cow<'a, UserData> {
    let labels = &font.info.location_labels;
    let user = if labels.is_empty() {
        user
    } else {
        let mut out = user.into_owned();
        put(&mut out, LABELS_KEY, list(labels.iter().map(location_label).collect()));
        Cow::Owned(out)
    };
    let axes: Vec<Value> = font.axes.iter().enumerate().filter(|(i, _)| has_data(font, *i)).map(|(i, a)| axis_entry(font, i, a)).collect();
    if axes.is_empty() {
        return user;
    }
    let value = dict(vec![("axes", list(axes))]);
    let mut out = user.into_owned();
    put(&mut out, KEY, value);
    Cow::Owned(out)
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

/// One axis entry as read.
struct Entry {
    tag: String,
    values: Vec<f64>,
    label_names: Vec<LangName>,
    labels: Vec<AxisLabel>,
    ordering: Option<u32>,
    range: Option<AxisRange>,
}

fn finite(v: &Value) -> Option<f64> {
    let f = v.as_num()?.as_f64();
    f.is_finite().then_some(f)
}

fn flag(v: Option<&Value>) -> Option<bool> {
    match v {
        None => Some(false),
        Some(v) => Some(finite(v)? != 0.0),
    }
}

fn read_names(v: Option<&Value>) -> Option<Vec<LangName>> {
    let Some(v) = v else { return Some(Vec::new()) };
    v.as_dict()?.entries.iter().map(|(k, n)| Some(LangName { language: k.as_str().to_string(), name: n.as_str()?.to_string() })).collect()
}

fn optional(d: &Dict, key: &str) -> Option<Option<f64>> {
    match d.get(key) {
        None => Some(None),
        Some(v) => Some(Some(finite(v)?)),
    }
}

fn read_label(v: &Value) -> Option<AxisLabel> {
    let d = v.as_dict()?;
    Some(AxisLabel {
        name: d.get("name")?.as_str()?.to_string(),
        user_value: finite(d.get("userValue")?)?,
        user_minimum: optional(d, "userMinimum")?,
        user_maximum: optional(d, "userMaximum")?,
        linked_user_value: optional(d, "linkedUserValue")?,
        elidable: flag(d.get("elidable"))?,
        older_sibling: flag(d.get("olderSibling"))?,
        names: read_names(d.get("names"))?,
    })
}

fn read_entry(v: &Value) -> Option<Entry> {
    let d = v.as_dict()?;
    let tag = d.get("tag")?.as_str()?.to_string();
    let values = match d.get("values") {
        Some(v) => v.as_array()?.items.iter().map(finite).collect::<Option<Vec<f64>>>()?,
        None => Vec::new(),
    };
    let labels = match d.get("labels") {
        Some(v) => v.as_array()?.items.iter().map(read_label).collect::<Option<Vec<_>>>()?,
        None => Vec::new(),
    };
    let ordering = match d.get("ordering") {
        Some(v) => match v.as_num()? {
            Num::Int(i) => Some(u32::try_from(i).ok()?),
            _ => return None,
        },
        None => None,
    };
    let range = match d.get("range") {
        Some(v) => match v.as_array()?.items.as_slice() {
            [a, b, c] => Some(AxisRange { minimum: finite(a)?, default: finite(b)?, maximum: finite(c)? }),
            _ => return None,
        },
        None => None,
    };
    Some(Entry { tag, values, label_names: read_names(d.get("labelNames"))?, labels, ordering, range })
}

/// Each entry with the index of the axis it names: the first axis of its tag no earlier entry
/// took. `None` when an entry does not parse or names no axis.
fn matched(font: &Font, v: &Value) -> Option<Vec<(usize, Entry)>> {
    let items = &v.as_dict()?.get("axes")?.as_array()?.items;
    let mut used = vec![false; font.axes.len()];
    let mut out = Vec::new();
    for item in items {
        let e = read_entry(item)?;
        let i = font.axes.iter().enumerate().position(|(i, a)| a.tag == e.tag && !used.get(i).copied().unwrap_or(true))?;
        *used.get_mut(i)? = true;
        out.push((i, e));
    }
    Some(out)
}

/// Moves the axis data out of the font user data into the axes, when the key holds data this
/// module reads and every entry names an axis. The location labels move likewise.
pub(crate) fn take(font: &mut Font) {
    take_location_labels(font);
    take_axes(font);
}

fn take_location_labels(font: &mut Font) {
    let Some(at) = font.info.user_data.0.entries.iter().position(|(k, _)| k.as_str() == LABELS_KEY) else { return };
    let Some(mut labels) = font
        .info
        .user_data
        .0
        .entries
        .get(at)
        .and_then(|(_, v)| v.as_array())
        .and_then(|a| (a.items.len() <= MAX_LOCATION_LABELS).then(|| a.items.iter().map(read_location_label).collect::<Option<Vec<_>>>())?)
    else {
        return;
    };
    // The dictionary lists the axes by tag; the model lists them in axis order.
    for l in &mut labels {
        l.location.sort_by_key(|(t, _)| font.axes.iter().position(|a| a.tag == *t));
    }
    let info = std::sync::Arc::make_mut(&mut font.info);
    info.location_labels = labels;
    info.user_data.0.remove_at(at);
}

fn take_axes(font: &mut Font) {
    let Some(at) = font.info.user_data.0.entries.iter().position(|(k, _)| k.as_str() == KEY) else { return };
    let Some(entries) = font.info.user_data.0.entries.get(at).and_then(|(_, v)| matched(font, v)) else { return };
    let axes = std::sync::Arc::make_mut(&mut font.axes);
    for (i, e) in entries {
        let Some(a) = axes.get_mut(i) else { continue };
        a.values = e.values;
        a.label_names = e.label_names;
        a.labels = e.labels;
        a.ordering = e.ordering;
        if e.range.is_some() {
            a.range = e.range;
        }
    }
    std::sync::Arc::make_mut(&mut font.info).user_data.0.remove_at(at);
}
