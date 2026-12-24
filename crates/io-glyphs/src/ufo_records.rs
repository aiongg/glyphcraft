//! What the UFO and designspace readers keep about their files ([`Extra`] entries of those two
//! families), carried in `.glyphs` user data so that saving as a UFO or designspace again writes
//! it back: the font's, each master's, each glyph's and each layer's under
//! `com.glyphcraft.ufoRecords`, and a background's in its layer's user data under
//! `com.glyphcraft.ufoBackgroundRecords`.
//!
//! The value is a string, the native format's JSON form of the entries, which keeps the XML
//! property-list types (booleans, dates, data) that `.glyphs` has none of. User data entries with a
//! boolean or a date in them are among a level's records too, under [`TYPED`], and so are those of an
//! instance and of each node, component and anchor, of a layer or its background, in the object's own
//! user data; reading gives an entry its types back while the user data still says the same. A level whose text is
//! longer than [`MAX_RECORD_BYTES`] is left out and reported ([`losses`]). Reading takes a key
//! out of the user data when it holds such entries and nothing else; otherwise it stays, with a
//! warning.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::{Anchor, Extra, ExtraEntry, Family, Font, Layer, Shape, UserData};
use glyphcraft_plist::{Dict, Number, Str, Value};

use crate::path_attributes::put;
use crate::string;

pub(crate) const KEY: &str = "com.glyphcraft.ufoRecords";
pub(crate) const BACKGROUND_KEY: &str = "com.glyphcraft.ufoBackgroundRecords";
/// The record of an object's own user data entries that hold types `.glyphs` has none of.
const TYPED: &str = "typedUserData";
/// The longest text of one level's records, written or read.
pub(crate) const MAX_RECORD_BYTES: usize = 16 << 20;
/// Most keys one read warns about.
const MAX_WARNINGS: usize = 20;

fn is_record(e: &ExtraEntry) -> bool {
    matches!(e.family, Family::Ufo | Family::Designspace)
}

/// Whether `v` holds a value `.glyphs` has no type for.
fn has_untyped(v: &Value) -> bool {
    let mut found = false;
    v.visit(&mut |v| found |= matches!(v, Value::Bool(_) | Value::Date(_)));
    found
}

fn user_has_untyped(u: &UserData) -> bool {
    u.0.entries.iter().any(|(_, v)| has_untyped(v))
}

/// Whether an object with these entries and this user data has records.
fn has_records(x: &Extra, u: &UserData) -> bool {
    x.iter().any(is_record) || user_has_untyped(u)
}

/// Makes the booleans in `v` 1 and 0 and the dates text.
fn lose_types(v: &mut Value) {
    // Depth is bounded by MAX_DEPTH for parsed values.
    match v {
        Value::Dict(d) => d.entries.iter_mut().for_each(|(_, v)| lose_types(v)),
        Value::Array(a) => a.items.iter_mut().for_each(lose_types),
        Value::Bool(b) => *v = Value::Number(Number::int(i64::from(*b))),
        Value::Date(s) => *v = Value::String(s.clone()),
        Value::String(_) | Value::Number(_) | Value::Data(_) => {}
    }
}

/// `v` as `.glyphs` holds it.
fn as_glyphs(v: &Value) -> Value {
    let mut v = v.without_spellings();
    lose_types(&mut v);
    v
}

/// The text of the records among `x` and of the types in the user data `u`; `None` when there are
/// none or they are too long.
fn text(x: &Extra, u: &UserData) -> Option<String> {
    if !has_records(x, u) {
        return None;
    }
    let mut records = x.clone();
    records.retain(is_record);
    let typed: Dict = u.0.entries.iter().filter(|(_, v)| has_untyped(v)).map(|(k, v)| (Str::new(k.as_str()), v.without_spellings())).collect();
    if !typed.is_empty() {
        records.push(Family::Ufo, TYPED, Value::Dict(typed));
    }
    serde_json::to_string(&records).ok().filter(|t| t.len() <= MAX_RECORD_BYTES)
}

/// A background has no user data.
fn background_text(x: &Extra) -> Option<String> {
    text(x, &UserData::default())
}

/// The user data of the nodes, components and anchors of a layer and of its background.
fn shape_data(l: &Layer) -> impl Iterator<Item = &UserData> {
    fn of<'a>(shapes: &'a [Shape], anchors: &'a [Anchor]) -> impl Iterator<Item = &'a UserData> {
        let nodes = shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(&p.nodes) } else { None }).flatten();
        let components = shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c) } else { None });
        nodes.map(|n| &n.info.user_data).chain(components.map(|c| &c.info.user_data)).chain(anchors.iter().map(|a| &a.info.user_data))
    }
    of(&l.shapes, &l.anchors).chain(l.info.background.iter().flat_map(|b| of(&b.shapes, &b.anchors)))
}

/// Calls `f` with the user data [`shape_data`] gives that `wanted` picks, and the entries of its object.
fn change_shape_data(l: &mut Layer, wanted: fn(&UserData) -> bool, f: &mut dyn FnMut(&mut UserData, &mut Extra)) {
    fn change(shapes: &mut [Shape], anchors: &mut [Anchor], wanted: fn(&UserData) -> bool, f: &mut dyn FnMut(&mut UserData, &mut Extra)) {
        for s in shapes {
            match s {
                Shape::Path(p) => {
                    for n in p.nodes.iter_mut().filter(|n| wanted(&n.info.user_data)) {
                        let info = &mut *n.info;
                        f(&mut info.user_data, &mut info.extra);
                        n.info.tidy();
                    }
                }
                Shape::Component(c) if wanted(&c.info.user_data) => {
                    f(&mut c.info.user_data, &mut c.extra);
                    c.info.tidy();
                }
                Shape::Component(_) | Shape::Image(_) | Shape::Raw(_) => {}
            }
        }
        for a in anchors.iter_mut().filter(|a| wanted(&a.info.user_data)) {
            f(&mut a.info.user_data, &mut a.extra);
            a.info.tidy();
        }
    }
    change(&mut l.shapes, &mut l.anchors, wanted, f);
    if l.info.background.is_some()
        && let Some(b) = l.info.background.as_mut()
    {
        change(&mut b.shapes, &mut b.anchors, wanted, f);
    }
}

fn layer_has_records(l: &Layer) -> bool {
    has_records(&l.extra, &l.info.user_data)
        || l.info.background.as_ref().is_some_and(|b| b.extra.iter().any(is_record))
        || shape_data(l).any(user_has_untyped)
}

fn add(user: &mut UserData, key: &str, text: Option<String>) {
    if let Some(t) = text {
        put(user, key, string(&t));
    }
}

/// The document as written: every object with records has them in its user data.
pub(crate) fn with_records(mut font: Cow<'_, Font>) -> Cow<'_, Font> {
    if let Some(t) = text(&font.extra, &font.info.user_data) {
        put(&mut Arc::make_mut(&mut font.to_mut().info).user_data, KEY, string(&t));
    }
    if font.masters.iter().any(|m| has_records(&m.extra, &m.user_data)) {
        for m in Arc::make_mut(&mut font.to_mut().masters) {
            let t = text(&m.extra, &m.user_data);
            add(&mut m.user_data, KEY, t);
        }
    }
    // An instance has the types of its user data alone.
    if font.instances.iter().any(|i| user_has_untyped(&i.user_data)) {
        for i in Arc::make_mut(&mut font.to_mut().instances) {
            let t = text(&Extra::new(), &i.user_data);
            add(&mut i.user_data, KEY, t);
        }
    }
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| has_records(&g.extra, &g.info.user_data) || g.layers.iter().any(layer_has_records)) {
            continue;
        }
        let Some(mut g) = font.to_mut().glyphs.get_mut_at(i) else { continue };
        if let Some(t) = text(&g.extra, &g.info.user_data) {
            put(&mut g.info.user_data, KEY, string(&t));
        }
        for l in &mut g.layers {
            let own = text(&l.extra, &l.info.user_data);
            let background = l.info.background.as_ref().and_then(|b| background_text(&b.extra));
            if own.is_some() || background.is_some() {
                add(&mut l.info.user_data, KEY, own);
                add(&mut l.info.user_data, BACKGROUND_KEY, background);
            }
            change_shape_data(l, user_has_untyped, &mut |user, _| {
                let t = text(&Extra::new(), user);
                add(user, KEY, t);
            });
        }
    }
    font
}

/// The records too long to write, one line.
pub(crate) fn losses(font: &Font) -> Vec<String> {
    let too_long = |x: &Extra, u: &UserData| usize::from(has_records(x, u) && text(x, u).is_none());
    let none = UserData::default();
    let mut n = too_long(&font.extra, &font.info.user_data) + font.masters.iter().map(|m| too_long(&m.extra, &m.user_data)).sum::<usize>();
    n += font.instances.iter().map(|i| too_long(&Extra::new(), &i.user_data)).sum::<usize>();
    for g in font.glyphs.iter() {
        n += too_long(&g.extra, &g.info.user_data);
        for l in &g.layers {
            n += too_long(&l.extra, &l.info.user_data) + l.info.background.as_ref().map_or(0, |b| too_long(&b.extra, &none));
            n += shape_data(l).map(|u| too_long(&Extra::new(), u)).sum::<usize>();
        }
    }
    if n == 0 {
        return Vec::new();
    }
    vec![format!("records of the UFO or designspace files longer than {} MB ({n} objects)", MAX_RECORD_BYTES >> 20)]
}

/// The records `value` holds; `None` when it is not their text.
fn read(value: &Value) -> Option<Extra> {
    let t = value.as_str().filter(|t| t.len() <= MAX_RECORD_BYTES)?;
    serde_json::from_str::<Extra>(t).ok().filter(|x| !x.is_empty() && x.iter().all(is_record))
}

fn has_key(u: &UserData) -> bool {
    u.get(KEY).is_some()
}

#[derive(Default)]
struct Unread(Vec<String>, usize);

impl Unread {
    fn warn(&mut self, of: &str, key: &str) {
        self.1 += 1;
        if self.1 <= MAX_WARNINGS {
            self.0.push(format!("{of}: `{key}` does not hold UFO or designspace records and stays user data"));
        }
    }
}

/// Puts the entries of `typed` in the place of those of `user` that say the same without the types.
fn give_types(user: &mut UserData, typed: &Value) {
    let typed: HashMap<&str, &Value> = typed.as_dict().map(Dict::lookup).unwrap_or_default();
    for (k, v) in &mut user.0.entries {
        if let Some(t) = typed.get(k.as_str())
            && as_glyphs(t) == *v
        {
            *v = t.without_spellings();
        }
    }
}

/// Moves the records under `key` into `extra`, and the types among them into the user data.
fn take_one(user: &mut UserData, key: &str, extra: &mut Extra, of: &str, unread: &mut Unread) {
    let Some(value) = user.get(key) else { return };
    let Some(records) = read(value) else {
        unread.warn(of, key);
        return;
    };
    user.0.entries.retain(|(k, _)| k.as_str() != key);
    for e in records.iter() {
        if e.family == Family::Ufo && e.key.as_str() == TYPED {
            give_types(user, &e.value);
        } else {
            extra.push(e.family, e.key.clone(), e.value.clone());
        }
    }
}

/// Takes the records out of the user data of the font, its masters, instances, glyphs and layers, and of
/// the layers' nodes, components and anchors.
pub(crate) fn take(font: &mut Font, warnings: &mut Vec<String>) {
    let mut unread = Unread::default();
    if font.info.user_data.get(KEY).is_some() {
        take_one(&mut Arc::make_mut(&mut font.info).user_data, KEY, Arc::make_mut(&mut font.extra), "the font", &mut unread);
    }
    if font.masters.iter().any(|m| m.user_data.get(KEY).is_some()) {
        let labels: Vec<String> = font.masters.iter().map(|m| font.master_label(m).to_string()).collect();
        for (m, label) in Arc::make_mut(&mut font.masters).iter_mut().zip(&labels) {
            let of = format!("the master `{label}`");
            take_one(&mut m.user_data, KEY, &mut m.extra, &of, &mut unread);
        }
    }
    if font.instances.iter().any(|i| i.user_data.get(KEY).is_some()) {
        for i in Arc::make_mut(&mut font.instances) {
            let of = format!("the instance `{}`", i.name);
            take_one(&mut i.user_data, KEY, &mut i.extra, &of, &mut unread);
        }
    }
    for i in 0..font.glyphs.len() {
        let in_shapes = |l: &Layer| shape_data(l).any(has_key);
        let in_layer = |l: &Layer| has_key(&l.info.user_data) || l.info.user_data.get(BACKGROUND_KEY).is_some() || in_shapes(l);
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| g.info.user_data.get(KEY).is_some() || g.layers.iter().any(in_layer)) {
            continue;
        }
        let Some(mut g) = font.glyphs.get_mut_at(i) else { continue };
        let of = format!("the glyph `{}`", g.name);
        let glyph = &mut *g;
        if glyph.info.user_data.get(KEY).is_some() {
            take_one(&mut glyph.info.user_data, KEY, &mut glyph.extra, &of, &mut unread);
        }
        for l in &mut glyph.layers {
            if !in_layer(l) {
                continue;
            }
            if has_key(&l.info.user_data) {
                take_one(&mut l.info.user_data, KEY, &mut l.extra, &of, &mut unread);
            }
            if let Some(b) = l.info.background.as_ref()
                && l.info.user_data.get(BACKGROUND_KEY).is_some()
            {
                let mut extra = b.extra.clone();
                take_one(&mut l.info.user_data, BACKGROUND_KEY, &mut extra, &of, &mut unread);
                if let Some(b) = l.info.background.as_mut() {
                    b.extra = extra;
                }
            }
            change_shape_data(l, has_key, &mut |user, extra| take_one(user, KEY, extra, &of, &mut unread));
        }
    }
    warnings.extend(unread.0);
}

#[cfg(test)]
mod tests;
