//! What the UFO and designspace readers keep about their files ([`Extra`] entries of those two
//! families), carried in `.glyphs` user data so that saving as a UFO or designspace again writes
//! it back: the font's, each master's, each glyph's and each layer's under
//! `com.glyphcraft.ufoRecords`, and a background's in its layer's user data under
//! `com.glyphcraft.ufoBackgroundRecords`.
//!
//! The value is a string, the native format's JSON form of the entries, which keeps the XML
//! property-list types (booleans, dates, data) that `.glyphs` has none of. A level whose text is
//! longer than [`MAX_RECORD_BYTES`] is left out and reported ([`losses`]). Reading takes a key
//! out of the user data when it holds such entries and nothing else; otherwise it stays, with a
//! warning.

use std::borrow::Cow;
use std::sync::Arc;

use glyphcraft_model::{Extra, ExtraEntry, Family, Font, Layer, UserData};
use glyphcraft_plist::Value;

use crate::path_attributes::put;
use crate::string;

pub(crate) const KEY: &str = "com.glyphcraft.ufoRecords";
pub(crate) const BACKGROUND_KEY: &str = "com.glyphcraft.ufoBackgroundRecords";
/// The longest text of one level's records, written or read.
pub(crate) const MAX_RECORD_BYTES: usize = 16 << 20;
/// Most keys one read warns about.
const MAX_WARNINGS: usize = 20;

fn is_record(e: &ExtraEntry) -> bool {
    matches!(e.family, Family::Ufo | Family::Designspace)
}

fn has_records(x: &Extra) -> bool {
    x.iter().any(is_record)
}

/// The text of the records among `x`; `None` when there are none or they are too long.
fn text(x: &Extra) -> Option<String> {
    if !has_records(x) {
        return None;
    }
    let mut records = x.clone();
    records.retain(is_record);
    serde_json::to_string(&records).ok().filter(|t| t.len() <= MAX_RECORD_BYTES)
}

fn layer_has_records(l: &Layer) -> bool {
    has_records(&l.extra) || l.info.background.as_ref().is_some_and(|b| has_records(&b.extra))
}

fn add(user: &mut UserData, key: &str, text: Option<String>) {
    if let Some(t) = text {
        put(user, key, string(&t));
    }
}

/// The document as written: every object with records has them in its user data.
pub(crate) fn with_records(mut font: Cow<'_, Font>) -> Cow<'_, Font> {
    if let Some(t) = text(&font.extra) {
        put(&mut Arc::make_mut(&mut font.to_mut().info).user_data, KEY, string(&t));
    }
    if font.masters.iter().any(|m| has_records(&m.extra)) {
        for m in Arc::make_mut(&mut font.to_mut().masters) {
            let t = text(&m.extra);
            add(&mut m.user_data, KEY, t);
        }
    }
    for i in 0..font.glyphs.len() {
        if !font.glyphs.as_arcs().get(i).is_some_and(|g| has_records(&g.extra) || g.layers.iter().any(layer_has_records)) {
            continue;
        }
        let Some(mut g) = font.to_mut().glyphs.get_mut_at(i) else { continue };
        if let Some(t) = text(&g.extra) {
            put(&mut g.info.user_data, KEY, string(&t));
        }
        for l in &mut g.layers {
            let own = text(&l.extra);
            let background = l.info.background.as_ref().and_then(|b| text(&b.extra));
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
    let too_long = |x: &Extra| usize::from(has_records(x) && text(x).is_none());
    let mut n = too_long(&font.extra) + font.masters.iter().map(|m| too_long(&m.extra)).sum::<usize>();
    for g in font.glyphs.iter() {
        n += too_long(&g.extra);
        for l in &g.layers {
            n += too_long(&l.extra) + l.info.background.as_ref().map_or(0, |b| too_long(&b.extra));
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

/// Moves the records under `key` into `extra`.
fn take_one(user: &mut UserData, key: &str, extra: &mut Extra, of: &str, unread: &mut Unread) {
    let Some(value) = user.get(key) else { return };
    let Some(records) = read(value) else {
        unread.warn(of, key);
        return;
    };
    for e in records.iter() {
        extra.push(e.family, e.key.clone(), e.value.clone());
    }
    user.0.entries.retain(|(k, _)| k.as_str() != key);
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
