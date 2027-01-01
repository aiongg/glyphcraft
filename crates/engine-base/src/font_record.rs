//! The record: JSON values under names, kept in the font so that they travel with it.
//!
//! | What | Where |
//! |---|---|
//! | the record | the font's user data, one key ([`RECORD`]), one dictionary per [`Kind`] |
//! | a value | its JSON text, so that every format gives back the very same value |
//!
//! **Two kinds, one rule for undo.** What a person made (a set, a text) is [`Kind::Made`]: an edit like any other, with
//! an undo step. What the app notes by itself (what was looked at) is [`Kind::Noted`]: no undo step, and it does not
//! mark the font as changed; the next save writes it. Undo and redo leave the notes as they are.
//!
//! What a file holds here is untrusted: a value that does not read, or is over a limit, counts as not there and stays in
//! the file until its name is set or removed. User data under other keys is never touched.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_model::fc_keys::RECORD;
use glyphcraft_model::plist::{Dict, Str, Value as Plist};
use glyphcraft_model::{Font, FontInfo, Glyph, UserData};
use serde_json::Value;

use crate::{EngineError, Result, Session, clock};

/// Most values the record holds.
pub const MAX_VALUES: usize = 64;
/// Most characters of a name.
pub const MAX_NAME: usize = 64;
/// Most bytes of one value, as JSON text.
pub const MAX_VALUE_BYTES: usize = 256 * 1024;
/// Most bytes of all values together.
pub const MAX_BYTES: usize = 1024 * 1024;
/// How deep a value nests.
pub const MAX_DEPTH: usize = 16;
/// Most parts of a value: every number, text, list and object in it.
pub const MAX_PARTS: usize = 50_000;

/// Who put a value there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A person made it: an edit.
    Made,
    /// The app noted it by itself.
    Noted,
}

pub const KINDS: [Kind; 2] = [Kind::Made, Kind::Noted];

impl Kind {
    /// Its key in the file and its name in the commands.
    pub fn id(self) -> &'static str {
        match self {
            Kind::Made => "made",
            Kind::Noted => "noted",
        }
    }
}

pub fn shelf(data: &UserData, kind: Kind) -> Option<&Dict> {
    data.get(RECORD)?.as_dict()?.get(kind.id())?.as_dict()
}

/// The dictionary at `key` of `d`, made when there is none.
pub fn dict_at<'a>(d: &'a mut Dict, key: &str) -> Option<&'a mut Dict> {
    if d.get(key).and_then(Plist::as_dict).is_none() {
        d.insert(key, Plist::Dict(Dict::new()));
    }
    match d.get_mut(key) {
        Some(Plist::Dict(d)) => Some(d),
        _ => None,
    }
}

/// A name of the record: ASCII letters, digits, `.`, `_` and `-`.
pub fn check_name(name: &str) -> std::result::Result<(), String> {
    if name.is_empty() || name.len() > MAX_NAME {
        return Err(format!("a name has 1 to {MAX_NAME} characters"));
    }
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        return Err("a name holds ASCII letters, digits, `.`, `_` and `-`".into());
    }
    Ok(())
}

fn measure(value: &Value, depth: usize, parts: &mut usize) -> std::result::Result<(), String> {
    *parts = parts.saturating_add(1);
    if *parts > MAX_PARTS {
        return Err(format!("the value has more than {MAX_PARTS} parts"));
    }
    if depth > MAX_DEPTH {
        return Err(format!("the value nests more than {MAX_DEPTH} levels deep"));
    }
    match value {
        Value::Array(items) => {
            for item in items {
                measure(item, depth + 1, parts)?;
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                measure(item, depth + 1, parts)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The JSON text of `value`. Characters an XML file cannot hold, or an editor may change, are written as escapes.
fn write(value: &Value) -> std::result::Result<String, String> {
    measure(value, 0, &mut 0)?;
    let text = serde_json::to_string(value).map_err(|e| e.to_string())?;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\u{7f}'..='\u{9f}' | '\u{2028}' | '\u{2029}' | '\u{fffe}' | '\u{ffff}') {
            out.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            out.push(c);
        }
    }
    if out.len() > MAX_VALUE_BYTES {
        return Err(format!("the value takes {} bytes; at most {MAX_VALUE_BYTES} are kept under one name", out.len()));
    }
    Ok(out)
}

pub fn read(stored: &Plist) -> Option<Value> {
    let text = stored.as_str().filter(|t| t.len() <= MAX_VALUE_BYTES)?;
    let value = serde_json::from_str(text).ok()?;
    measure(&value, 0, &mut 0).ok()?;
    Some(value)
}

/// The value kept in `font` as `name`, and who put it there.
pub fn get(font: &Font, name: &str) -> Option<(Kind, Value)> {
    KINDS.into_iter().find_map(|kind| Some((kind, read(shelf(&font.info.user_data, kind)?.get(name)?)?)))
}

/// Keeps `value` as `name`. `false` when it was there already: nothing changes then.
pub fn put(data: &mut UserData, kind: Kind, name: &str, value: &Value) -> std::result::Result<bool, String> {
    check_name(name)?;
    let text = write(value)?;
    let (mut count, mut bytes, mut before) = (0usize, 0usize, None);
    for k in KINDS {
        for (key, stored) in shelf(data, k).into_iter().flat_map(|s| &s.entries) {
            let long = stored.as_str().map_or(0, str::len);
            if key.as_str() != name {
                count = count.saturating_add(1);
                bytes = bytes.saturating_add(long);
            } else if k != kind {
                return Err(format!("the font has a value called `{name}` that is {}: remove it first", k.id()));
            } else {
                if stored.as_str() == Some(text.as_str()) || read(stored).as_ref() == Some(value) {
                    return Ok(false);
                }
                before = Some(long);
            }
        }
    }
    if before.is_none() && count >= MAX_VALUES {
        return Err(format!("the font keeps at most {MAX_VALUES} values"));
    }
    // A value may always get shorter, also in a record that was read over the limit.
    if bytes.saturating_add(text.len()) > MAX_BYTES && before.is_none_or(|long| text.len() > long) {
        return Err(format!("the values of the font would take more than {MAX_BYTES} bytes together"));
    }
    let Some(shelf) = dict_at(&mut data.0, RECORD).and_then(|root| dict_at(root, kind.id())) else { return Ok(false) };
    shelf.insert(name, Plist::String(Str::new(text)));
    Ok(true)
}

pub fn held(data: &UserData, name: &str) -> Option<Kind> {
    KINDS.into_iter().find(|kind| shelf(data, *kind).is_some_and(|s| s.get(name).is_some()))
}

/// Takes the value `name` out, and the record with its last value. Says whose it was.
/// Takes the value `name` out, and the record with its last value. Says whose it was.
pub fn remove(data: &mut UserData, name: &str) -> Option<Kind> {
    let kind = held(data, name)?;
    let mut left = shelf(data, kind)?.clone();
    left.retain(|key, _| key != name);
    put_shelf(data, kind, (!left.is_empty()).then_some(left));
    Some(kind)
}

pub fn put_shelf(data: &mut UserData, kind: Kind, new: Option<Dict>) {
    match new {
        Some(new) => {
            if let Some(root) = dict_at(&mut data.0, RECORD) {
                root.insert(kind.id(), Plist::Dict(new));
            }
        }
        None => {
            let Some(Plist::Dict(root)) = data.0.get_mut(RECORD) else { return };
            root.retain(|key, _| key != kind.id());
            if root.is_empty() {
                data.0.retain(|key, _| key != RECORD);
            }
        }
    }
}

/// Whether the facts of two fonts differ in nothing but what the app noted by itself.
pub fn same_but_notes(a: &FontInfo, b: &FontInfo) -> bool {
    if shelf(&a.user_data, Kind::Noted) == shelf(&b.user_data, Kind::Noted) {
        return a == b;
    }
    let without = |info: &FontInfo| {
        let mut info = info.clone();
        put_shelf(&mut info.user_data, Kind::Noted, None);
        info
    };
    without(a) == without(b)
}

/// Whether two fonts differ in nothing but what the app noted by itself.
pub fn same_font_but_notes(a: &Font, b: &Font) -> bool {
    if Arc::ptr_eq(&a.info, &b.info) || !same_but_notes(&a.info, &b.info) {
        return a.same_as(b);
    }
    let mut a = a.clone();
    a.info = Arc::clone(&b.info);
    a.same_as(b)
}

/// [`same_font_but_notes`] for fonts whose glyphs may also have other last-change times.
pub fn same_font_but_dates(a: &Font, b: &Font) -> bool {
    let same = |(a, b): (&Arc<Glyph>, &Arc<Glyph>)| Arc::ptr_eq(a, b) || clock::same_but_last_change(a, b);
    if a.glyphs.len() != b.glyphs.len() || !a.glyphs.iter().zip(b.glyphs.iter()).all(same) {
        return false;
    }
    let mut a = a.clone();
    a.glyphs = b.glyphs.clone();
    same_font_but_notes(&a, b)
}

/// Gives fonts the same notes. Fonts and facts that were one stay one, so a document that was as saved still is.
struct Renewed {
    notes: Option<Dict>,
    /// By address; the old ones are held, so that no address comes twice.
    fonts: HashMap<*const Font, (Arc<Font>, Arc<Font>)>,
    infos: HashMap<*const FontInfo, (Arc<FontInfo>, Arc<FontInfo>)>,
}

impl Renewed {
    fn info(&mut self, info: &Arc<FontInfo>) -> Arc<FontInfo> {
        if let Some((_, new)) = self.infos.get(&Arc::as_ptr(info)) {
            return Arc::clone(new);
        }
        let new = if shelf(&info.user_data, Kind::Noted) == self.notes.as_ref() {
            Arc::clone(info)
        } else {
            let mut new = FontInfo::clone(info);
            put_shelf(&mut new.user_data, Kind::Noted, self.notes.clone());
            Arc::new(new)
        };
        self.infos.insert(Arc::as_ptr(info), (Arc::clone(info), Arc::clone(&new)));
        new
    }

    fn font(&mut self, font: &Arc<Font>) -> Arc<Font> {
        if let Some((_, new)) = self.fonts.get(&Arc::as_ptr(font)) {
            return Arc::clone(new);
        }
        let info = self.info(&font.info);
        let new = if Arc::ptr_eq(&info, &font.info) {
            Arc::clone(font)
        } else {
            let mut new = Font::clone(font);
            new.info = info;
            Arc::new(new)
        };
        self.fonts.insert(Arc::as_ptr(font), (Arc::clone(font), Arc::clone(&new)));
        new
    }
}

impl Session {
    /// Changes what the app noted in the active document with `f`, which gets the font's user data and says whether it
    /// changed anything. No undo step comes of it, and a document that was as saved still is: the font, the saved one
    /// and every step of the history get the same notes.
    pub fn note_in_font<T>(&mut self, f: impl FnOnce(&mut UserData) -> Result<(bool, T)>) -> Result<T> {
        if self.interaction.is_some() {
            return Err(EngineError::Interaction("the font takes no notes while an interaction runs: commit or cancel it first".into()));
        }
        let at = self.active.filter(|i| *i < self.docs.len()).ok_or(EngineError::NoDocument)?;
        self.note_at(at, f)
    }

    /// `font.record.note` for a host that keeps notes of its own until a save: into the open document `doc`, which need not
    /// be the active one, and also while an interaction runs, whose snapshot gets the note too. It is no command: neither
    /// the journal nor a macro being recorded has it. Returns whether the font changed.
    pub fn note_in_document(&mut self, doc: u64, name: &str, value: &Value) -> Result<bool> {
        let at = self.position_of(doc).ok_or(EngineError::NoDocument)?;
        self.note_at(at, |data| {
            let bad = |message: String| EngineError::BadParams { command: "font.record.note".into(), message };
            if value.is_null() {
                return Err(bad("a note is not null".into()));
            }
            let changed = put(data, Kind::Noted, name, value).map_err(bad)?;
            Ok((changed, changed))
        })
    }

    /// Changes the notes of the document at `at`, with `f` as in [`Session::note_in_font`].
    fn note_at<T>(&mut self, at: usize, f: impl FnOnce(&mut UserData) -> Result<(bool, T)>) -> Result<T> {
        let doc = self.docs.get_mut(at).ok_or(EngineError::NoDocument)?;
        let mut data = doc.font.info.user_data.clone();
        let (changed, out) = f(&mut data)?;
        if !changed {
            return Ok(out);
        }
        let mut renewed = Renewed { notes: shelf(&data, Kind::Noted).cloned(), fonts: HashMap::new(), infos: HashMap::new() };
        doc.font = renewed.font(&doc.font);
        doc.saved = renewed.font(&doc.saved);
        for step in doc.history.undo.iter_mut().chain(&mut doc.history.redo) {
            step.font = renewed.font(&step.font);
        }
        for before in self.batch.iter_mut().flat_map(|b| &mut b.before).filter(|b| b.doc == doc.id) {
            before.font = renewed.font(&before.font);
        }
        if let Some(running) = self.interaction.as_mut().filter(|running| running.doc == doc.id) {
            running.before = renewed.font(&running.before);
        }
        self.events.same_save(doc);
        Ok(out)
    }
}
