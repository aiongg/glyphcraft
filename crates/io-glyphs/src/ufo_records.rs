//! What the UFO and designspace readers keep about their files ([`Extra`] entries of those two
//! families), carried in `.glyphs` user data so that saving as a UFO or designspace again writes
//! it back: the font's, each master's, each glyph's and each layer's under
//! `com.glyphcraft.ufoRecords`, and a background's in its layer's user data under
//! `com.glyphcraft.ufoBackgroundRecords`.
//!
//! The value is a string, the native format's JSON form of the entries, which keeps the XML
//! property-list types (booleans, dates, data) that `.glyphs` has none of. User data entries with a
//! boolean or a date in them are among a level's records too, and an instance's, under [`TYPED`];
//! reading gives an entry its types back while the user data still says the same. A level whose text is
//! longer than [`MAX_RECORD_BYTES`] is left out and reported ([`losses`]). Reading takes a key
//! out of the user data when it holds such entries and nothing else; otherwise it stays, with a
//! warning.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::{Extra, ExtraEntry, Family, Font, Layer, UserData};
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
pub(crate) fn has_untyped(v: &Value) -> bool {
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

fn layer_has_records(l: &Layer) -> bool {
    has_records(&l.extra, &l.info.user_data) || l.info.background.as_ref().is_some_and(|b| b.extra.iter().any(is_record))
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

/// Takes the records out of the user data of the font, its masters, glyphs and layers.
pub(crate) fn take(font: &mut Font, warnings: &mut Vec<String>) {
    let mut unread = Unread::default();
    if font.info.user_data.get(KEY).is_some() {
        take_one(&mut Arc::make_mut(&mut font.info).user_data, KEY, Arc::make_mut(&mut font.extra), "the font", &mut unread);
    }
    if font.masters.iter().any(|m| m.user_data.get(KEY).is_some()) {
        for m in Arc::make_mut(&mut font.masters) {
            let of = format!("the master `{}`", m.name);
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
        let in_layer = |l: &Layer| l.info.user_data.get(KEY).is_some() || l.info.user_data.get(BACKGROUND_KEY).is_some();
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
            take_one(&mut l.info.user_data, KEY, &mut l.extra, &of, &mut unread);
            if let Some(b) = l.info.background.as_ref()
                && l.info.user_data.get(BACKGROUND_KEY).is_some()
            {
                let mut extra = b.extra.clone();
                take_one(&mut l.info.user_data, BACKGROUND_KEY, &mut extra, &of, &mut unread);
                if let Some(b) = l.info.background.as_mut() {
                    b.extra = extra;
                }
            }
        }
    }
    warnings.extend(unread.0);
}

#[cfg(test)]
mod tests;
