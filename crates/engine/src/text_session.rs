//! Edit View text sessions: the text of a tab, its cursor and selection, its writing direction and kerning mode, and
//! the edits the `editView.*` text commands make to it (`cmd/text.rs`). The window keeps the text of each of its tabs
//! and runs these same edits through the commands; headless callers (CLI, MCP, the control channel) keep theirs here,
//! one per tab id they choose.
//!
//! Sessions are document extensions ([`crate::slots`]): a failing command rolls them back with its document, undo does
//! not bring an earlier text back, closing the document drops them, and only `editView.storeDisplayStrings` puts them
//! where a save writes them. When an edit, undo or redo renames or removes glyphs, every session follows
//! ([`follow_glyphs`]).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use glyphcraft_model::{Font, Renamed};
use glyphcraft_textlayout::shaping::Tag;
use glyphcraft_textlayout::{Charmap, Direction, Item, KerningMode, MAX_ITEMS, Text, TextError, parse, tag};
use serde_json::{Map, Value, json};

use crate::edit_tabs::DocTabs;
use crate::{DocState, EngineError, Result, Session};

/// Most text sessions one document keeps.
pub const MAX_TEXT_SESSIONS: usize = 256;
/// Most bytes in a tab id.
pub const MAX_TAB_ID_LEN: usize = 64;
/// The tab a text command works on when it names none and no Edit View tab shows ([`crate::edit_tabs`]).
pub const DEFAULT_TAB: &str = "1";

/// The direction an Edit View tab lays its text out in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WritingDirection {
    #[default]
    Ltr,
    Rtl,
    Ttb,
}

impl WritingDirection {
    pub const ALL: [WritingDirection; 3] = [WritingDirection::Ltr, WritingDirection::Rtl, WritingDirection::Ttb];

    pub fn name(self) -> &'static str {
        match self {
            WritingDirection::Ltr => "ltr",
            WritingDirection::Rtl => "rtl",
            WritingDirection::Ttb => "ttb",
        }
    }

    /// `ltr`, `rtl`, `ttb` or `vertical`.
    pub fn from_name(name: &str) -> Option<WritingDirection> {
        match name {
            "vertical" => Some(WritingDirection::Ttb),
            _ => WritingDirection::ALL.into_iter().find(|d| d.name() == name),
        }
    }

    /// The layout's and the kerning lookup's direction.
    pub fn layout(self) -> Direction {
        match self {
            WritingDirection::Ltr => Direction::Ltr,
            WritingDirection::Rtl => Direction::Rtl,
            WritingDirection::Ttb => Direction::Vertical,
        }
    }
}

/// How far [`TextSession::move_cursor`] moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Item,
    Word,
    /// To the start or the end of the text.
    Text,
}

impl Step {
    pub fn from_name(name: &str) -> Option<Step> {
        match name {
            "item" => Some(Step::Item),
            "word" => Some(Step::Word),
            "text" => Some(Step::Text),
            _ => None,
        }
    }
}

/// What a text command sets beside the cursor: a selection of `Length` items after it, or from `Anchor` to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    None,
    Length(usize),
    Anchor(usize),
}

/// The text of one Edit View tab and how it is laid out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextSession {
    pub text: Text,
    pub direction: WritingDirection,
    /// Lines of both directions: horizontal text is ordered by the Unicode Bidirectional Algorithm with `direction` as
    /// its base, and each run is shaped and kerned in its own direction. Off, every item follows `direction`.
    pub bidi: bool,
    pub kerning: KerningMode,
    /// The cursor index where a pointer drag that selects text began (`editView.pointer`).
    pub drag: Option<usize>,
    /// The measurement line's height above the baseline, once set (`None`: half the x-height).
    pub measurement_height: Option<f64>,
    /// The preview features the text is shaped with.
    pub features: TabFeatures,
    /// The sample string chosen last (`editView.setSampleText`, `editView.stepSampleText`).
    pub sample: Option<SampleChoice>,
}

/// A sample string a tab took its text from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleChoice {
    /// Its place among the strings of all groups, counted from 0.
    pub index: usize,
    /// The string as the settings hold it, to find it again after they changed.
    pub string: String,
}

/// Most features one tab keeps active.
pub const MAX_ACTIVE_FEATURES: usize = 256;

/// The OpenType features a tab's text is shaped with, through the preview font of the document's last feature
/// compile (`editView.setFeature` and its kin).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabFeatures {
    /// The active feature tags, without padding, in the order they were turned on.
    pub active: Vec<String>,
    /// Localized Forms is on.
    pub localized: bool,
    /// The OpenType script and language tags Localized Forms evaluates `locl` for.
    pub script: Option<String>,
    pub language: Option<String>,
}

impl TabFeatures {
    /// Whether the text is shaped at all.
    pub fn any(&self) -> bool {
        !self.active.is_empty() || self.localized
    }

    pub fn active_tags(&self) -> Vec<Tag> {
        self.active.iter().filter_map(|t| tag(t)).collect()
    }

    /// Localized Forms' script and language tags while it is on (a missing one is the default).
    pub fn localized_tags(&self) -> Option<(Tag, Tag)> {
        self.localized.then(|| {
            let script = self.script.as_deref().and_then(tag).unwrap_or(Tag::new(b"DFLT"));
            let language = self.language.as_deref().and_then(tag).unwrap_or(Tag::new(b"dflt"));
            (script, language)
        })
    }
}

impl TextSession {
    /// Whether an item of the text is a glyph.
    pub fn has_glyph(&self) -> bool {
        self.text.items().iter().any(|item| matches!(item, Item::Glyph { .. }))
    }

    /// The selection's anchor: the end of the selection away from the cursor.
    fn anchor(&self) -> usize {
        let (cursor, selection) = (self.text.cursor(), self.text.selection());
        if cursor == selection.start { selection.end } else { selection.start }
    }

    /// Puts `items` in place of the selection, at `at`, or in place of `replace`; the cursor ends after them.
    pub fn insert(&mut self, items: Vec<Item>, at: Option<usize>, replace: Option<Range<usize>>) -> std::result::Result<(), String> {
        let len = self.text.len();
        let range = match (at, replace) {
            (Some(_), Some(_)) => return Err("give `at` or `replace`, not both".into()),
            (Some(at), None) => {
                let at = in_text("at", at, len)?;
                at..at
            }
            (None, Some(range)) => {
                let (start, end) = (in_text("replace", range.start, len)?, in_text("replace", range.end, len)?);
                if start > end {
                    return Err("`replace` must run from a start to an end at or after it".into());
                }
                start..end
            }
            (None, None) => self.text.selection(),
        };
        self.text.replace(range, items).map_err(|e| e.to_string())
    }

    /// Replaces the whole text with `items`; the cursor ends after them.
    pub fn set_text(&mut self, items: Vec<Item>) -> std::result::Result<(), String> {
        let len = self.text.len();
        self.text.replace(0..len, items).map_err(|e| e.to_string())
    }

    /// Puts the cursor before item `index` and selects as `extent` says; `glyph`, when given, becomes the current glyph.
    pub fn set_cursor(&mut self, font: &Font, index: usize, extent: Extent, glyph: Option<&str>) -> std::result::Result<(), String> {
        let len = self.text.len();
        let at = in_text("index", index, len)?;
        let anchor = match extent {
            Extent::Anchor(anchor) => in_text("anchor", anchor, len)?,
            Extent::None => at,
            Extent::Length(length) => at.checked_add(length).filter(|e| *e <= len).ok_or_else(|| {
                format!("`selectionLength` reaches past the end of the text ({len} {items})", items = glyphcraft_model::noun(len, "item", "items"))
            })?,
        };
        if let Some(glyph) = glyph
            && font.glyph(glyph).is_none()
        {
            return Err(format!("the font has no glyph `{glyph}`"));
        }
        self.text.select(anchor, at);
        if let Some(glyph) = glyph {
            self.text.set_current_glyph(Some(glyph));
        }
        Ok(())
    }

    /// Moves the cursor one item, one word or to an end of the text, forward or backward in text order. Without
    /// `extend` a selection collapses: an item step goes to the selection's edge on that side, a word step starts there;
    /// with `extend` the selection follows the cursor.
    pub fn move_cursor(&mut self, step: Step, forward: bool, extend: bool) {
        let (cursor, len, selection) = (self.text.cursor(), self.text.len(), self.text.selection());
        let anchor = self.anchor();
        let edge = if forward { selection.end } else { selection.start };
        let target = match step {
            Step::Item if !extend && !selection.is_empty() => edge,
            Step::Item if forward => cursor.saturating_add(1).min(len),
            Step::Item => cursor.saturating_sub(1),
            Step::Word => self.text.word_boundary(if extend { cursor } else { edge }, forward),
            Step::Text if forward => len,
            Step::Text => 0,
        };
        self.text.select(if extend { anchor } else { target }, target);
    }

    /// Removes the selection, else the item before the cursor (`forward`: after it). At the start (end) of the text
    /// nothing changes.
    pub fn delete(&mut self, forward: bool) -> std::result::Result<(), String> {
        let (selection, cursor, len) = (self.text.selection(), self.text.cursor(), self.text.len());
        let range = if !selection.is_empty() {
            selection
        } else if forward {
            cursor..cursor.saturating_add(1).min(len)
        } else {
            cursor.saturating_sub(1)..cursor
        };
        if range.is_empty() {
            return Ok(());
        }
        self.text.delete(range).map_err(|e| e.to_string())
    }

    /// Replaces the current glyph with the glyph before or after it in the font's glyph order; at either end nothing
    /// changes.
    pub fn step_glyph(&mut self, font: &Font, forward: bool) -> std::result::Result<(), String> {
        let current = self.text.current_glyph().ok_or("the text has no current glyph")?.to_string();
        let position = font.glyphs.position(&current).ok_or_else(|| format!("the font has no glyph `{current}`"))?;
        let at = if forward { position.checked_add(1) } else { position.checked_sub(1) };
        if let Some(name) = at.and_then(|i| font.glyphs.as_arcs().get(i)).map(|g| g.name.clone()) {
            self.replace_current(font, &name);
        }
        Ok(())
    }

    /// Replaces the current glyph with the glyph before or after it in `listed`; a current glyph not listed steps to the
    /// last or the first listed glyph. At either end nothing changes.
    pub fn step_listed(&mut self, font: &Font, listed: &[&str], forward: bool) -> std::result::Result<(), String> {
        let current = self.text.current_glyph().ok_or("the text has no current glyph")?;
        let found = match listed.iter().position(|n| *n == current) {
            Some(at) if forward => at.checked_add(1),
            Some(at) => at.checked_sub(1),
            None if forward => Some(0),
            None => listed.len().checked_sub(1),
        };
        let Some(name) = found.and_then(|i| listed.get(i)).map(|s| s.to_string()) else { return Ok(()) };
        if font.glyph(&name).is_none() {
            return Err(format!("the font has no glyph `{name}`"));
        }
        self.replace_current(font, &name);
        Ok(())
    }

    /// Puts glyph `name` in place of the item that shows the current glyph and makes it the current glyph; the cursor
    /// and the selection stay. A placeholder stays a placeholder and shows it.
    fn replace_current(&mut self, font: &Font, name: &str) {
        let anchor = self.anchor();
        let text = &mut self.text;
        let (at, cursor) = (text.edited_index(), text.cursor());
        let placeholder = at.is_some_and(|i| matches!(text.items().get(i), Some(Item::Placeholder)));
        if let Some(i) = at
            && !placeholder
        {
            // The item keeps its own layer while the new glyph has one of the same id (a master's).
            let own = text.layer(i).filter(|id| font.glyph(name).is_some_and(|g| g.layers.iter().any(|l| l.id == *id))).map(str::to_string);
            if text.replace(i..i + 1, vec![glyph_item(font, name)]).is_ok() {
                text.set_layer(i, own.as_deref());
            }
        }
        text.select(anchor, cursor);
        text.set_current_glyph(Some(name));
    }

    /// The session after the glyphs `fates` names were renamed or removed, or `None` when it shows none of them. The
    /// items kept keep their layers, and the cursor, the selection and a drag their places among them; a current glyph
    /// that was removed gives way to the glyph next to the cursor.
    pub(crate) fn followed(&self, fates: &Fates) -> Option<TextSession> {
        let text = &self.text;
        let named = |item: &Item| matches!(item, Item::Glyph { name, .. } if fates.contains_key(&**name));
        let current_fate = text.current_glyph().and_then(|c| fates.get(c));
        if current_fate.is_none() && !text.items().iter().any(named) {
            return None;
        }
        let mut items = Vec::with_capacity(text.len());
        let mut layers = Vec::new();
        // Each place between the old items as a place between those kept.
        let mut places = Vec::with_capacity(text.len().saturating_add(1));
        for (i, item) in text.items().iter().enumerate() {
            places.push(items.len());
            let kept = match item {
                Item::Glyph { name, typed } => match fates.get(&**name) {
                    Some(Some(new)) => Item::Glyph { name: Arc::clone(new), typed: *typed },
                    Some(None) => continue,
                    None => item.clone(),
                },
                _ => item.clone(),
            };
            if let Some(layer) = text.layer(i) {
                layers.push((items.len(), layer));
            }
            items.push(kept);
        }
        let kept = items.len();
        let place = |at: usize| places.get(at).copied().unwrap_or(kept);
        let mut next = self.clone();
        // No more items than before, so the text cannot outgrow its limit.
        next.text.replace(0..text.len(), items).ok()?;
        for (at, layer) in layers {
            next.text.set_layer(at, Some(layer));
        }
        next.text.set_current_glyph(None);
        next.text.select(place(self.anchor()), place(text.cursor()));
        match current_fate {
            Some(Some(new)) => next.text.set_current_glyph(Some(new)),
            Some(None) => {}
            None => next.text.set_current_glyph(text.current_glyph()),
        }
        next.drag = self.drag.map(place);
        Some(next)
    }

    /// The session as text commands answer: items, layers, display string, cursor, selection, current glyph, direction,
    /// whether lines of both directions are on, and kerning mode.
    pub fn reply(&self, font: &Font, tab: &str) -> Value {
        let text = &self.text;
        let items: Vec<Value> = text
            .items()
            .iter()
            .map(|item| match item {
                Item::Glyph { name, .. } => json!(name.as_ref()),
                Item::Placeholder => json!({"placeholder": true}),
                Item::LineBreak => json!({"lineBreak": true}),
                Item::Missing(c) => json!({"missing": c.to_string()}),
            })
            .collect();
        let selection = text.selection();
        let layers: Vec<Option<&str>> = (0..text.len()).map(|i| text.layer(i)).collect();
        json!({
            "tab": tab,
            "items": items,
            "layers": layers.iter().any(Option::is_some).then_some(layers),
            "text": text.to_display_string(font),
            "cursor": text.cursor(),
            "selection": [selection.start, selection.end],
            "current": text.current_glyph(),
            "direction": self.direction.name(),
            "bidi": self.bidi,
            "kerning": self.kerning.name(),
        })
    }
}

/// `key` as a place in a text of `len` items.
fn in_text(key: &str, at: usize, len: usize) -> std::result::Result<usize, String> {
    (at <= len).then_some(at).ok_or_else(|| format!("`{key}` must lie between 0 and the text's length ({len})"))
}

/// The item for glyph `name`, typed as its first character.
pub fn glyph_item(font: &Font, name: &str) -> Item {
    let typed = font.glyph(name).and_then(|g| g.unicodes.first().copied()).and_then(char::from_u32);
    Item::Glyph { name: name.into(), typed }
}

/// The glyphs `names` as text on one line, for a tab's title: a glyph that has a character shows it, any other shows
/// `/name`, with a space between a name and a character after it.
pub fn text_of<'a>(font: &Font, names: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    let mut named = false;
    for name in names {
        let c = font.glyph(name).and_then(|g| g.unicodes.iter().find_map(|u| char::from_u32(*u).filter(|c| stands_alone(*c))));
        match c {
            Some(c) => {
                if named {
                    out.push(' ');
                }
                out.push(c);
            }
            None => {
                out.push('/');
                out.push_str(name);
            }
        }
        named = c.is_none();
    }
    out
}

/// Whether `c` can be read by itself in a line of text: not a control character, a private-use one or a combining mark.
fn stands_alone(c: char) -> bool {
    let unreadable = matches!(c, '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}' | '\u{20D0}'..='\u{20FF}' | '\u{E000}'..='\u{F8FF}' | '\u{FE20}'..='\u{FE2F}' | '\u{FEFF}' | '\u{F0000}'..='\u{10FFFF}');
    !c.is_control() && !unreadable
}

/// The items one of the parameters `text` (`/name` escapes read), `chars` (every character as typed) or `glyphs` (glyph
/// names) gives; `None` when none of them is there.
pub fn parse_items(font: &Font, p: &Map<String, Value>) -> std::result::Result<Option<Vec<Item>>, String> {
    let present = |k: &str| p.get(k).is_some_and(|v| !v.is_null());
    if ["text", "chars", "glyphs"].iter().filter(|k| present(k)).count() > 1 {
        return Err("give one of `text`, `chars` and `glyphs`".into());
    }
    let string = |k: &str| match p.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(format!("`{k}` must be a string")),
    };
    if let Some(text) = string("text")? {
        return parse(font, text, MAX_ITEMS).map(Some).map_err(|e| e.to_string());
    }
    if let Some(chars) = string("chars")? {
        if chars.chars().nth(MAX_ITEMS).is_some() {
            return Err(TextError::TooManyItems { limit: MAX_ITEMS }.to_string());
        }
        let map = Charmap::new(font);
        return Ok(Some(chars.chars().map(|c| map.item(c)).collect()));
    }
    let Some(glyphs) = p.get("glyphs").filter(|v| !v.is_null()) else { return Ok(None) };
    let list = glyphs.as_array().ok_or("`glyphs` must be a list of glyph names")?;
    if list.len() > MAX_ITEMS {
        return Err(TextError::TooManyItems { limit: MAX_ITEMS }.to_string());
    }
    let mut out = Vec::with_capacity(list.len());
    for name in list {
        let name = name.as_str().ok_or("`glyphs` must be a list of glyph names")?;
        if font.glyph(name).is_none() {
            return Err(format!("no glyph named `{name}`"));
        }
        out.push(glyph_item(font, name));
    }
    Ok(Some(out))
}

/// The text sessions of one document, by tab id.
#[derive(Clone, Debug, Default)]
pub struct TextSessions(BTreeMap<String, Arc<TextSession>>);

/// What became of the glyphs a change renamed or removed, by the name before it: the new name, or `None` when the glyph
/// is gone.
pub(crate) type Fates<'a> = HashMap<&'a str, Option<Arc<str>>>;

/// Brings the text sessions of `doc` up to date after its font replaced `before`: items show the glyphs `renames` names
/// (old name first) under their new names, and items of glyphs the font no longer has go. A name `before` had no glyph
/// for stays as it is. A session left without items stays, empty.
pub(crate) fn follow_glyphs(doc: &mut DocState, before: &Font, renames: &[Renamed]) {
    if doc.ext::<TextSessions>().is_none() && doc.ext::<DocTabs>().is_none() {
        return;
    }
    let font = &doc.font;
    let (old, new) = (before.glyphs.as_arcs(), font.glyphs.as_arcs());
    if std::ptr::eq(old, new) {
        return;
    }
    let mut fates: Fates = renames
        .iter()
        .filter(|r| r.from != r.to && before.glyph(&r.from).is_some())
        .map(|r| (r.from.as_str(), font.glyph(&r.to).map(|g| Arc::from(g.name.as_str()))))
        .collect();
    for (i, g) in old.iter().enumerate() {
        // Most glyphs keep their place, which saves looking them up.
        let kept = new.get(i).is_some_and(|n| n.name == g.name) || font.glyph(&g.name).is_some();
        if !kept {
            fates.entry(g.name.as_str()).or_insert(None);
        }
    }
    if fates.is_empty() {
        return;
    }
    // The tabs whose text loses its last glyph.
    let mut emptied = Vec::new();
    if let Some(sessions) = doc.ext::<TextSessions>() {
        let followed: Vec<(String, TextSession)> = sessions.0.iter().filter_map(|(tab, s)| Some((tab.clone(), s.followed(&fates)?))).collect();
        if !followed.is_empty() {
            let mut next = sessions.clone();
            for (tab, session) in followed {
                if !session.has_glyph() && next.0.get(&tab).is_some_and(|s| s.has_glyph()) {
                    emptied.push(tab.clone());
                }
                next.0.insert(tab, Arc::new(session));
            }
            doc.set_ext(next);
        }
    }
    crate::edit_tabs::follow_glyphs(doc, &fates, &emptied);
}

/// Removes the text session of tab `tab` from `doc`.
pub(crate) fn drop_text(doc: &mut DocState, tab: &str) {
    let Some(mut sessions) = doc.ext::<TextSessions>().cloned() else { return };
    if sessions.0.remove(tab).is_some() {
        doc.set_ext(sessions);
    }
}

/// Checks a tab id: 1 to [`MAX_TAB_ID_LEN`] bytes.
pub fn check_tab(tab: &str) -> std::result::Result<(), String> {
    if tab.is_empty() || tab.len() > MAX_TAB_ID_LEN {
        return Err(format!("a tab id holds 1 to {MAX_TAB_ID_LEN} bytes"));
    }
    Ok(())
}

/// How the ids begin under which a window hands the texts of its own tabs over for one command. No other tab has such an id,
/// and it means nothing in another session.
pub const WINDOW_TAB: &str = "window:";

/// How deep [`without_window_tabs`] looks, as deep as JSON text is read.
const MAX_PARAMS_DEPTH: usize = 128;

/// Whether the parameter `tab` of `params` is a window's own ([`WINDOW_TAB`]).
pub fn names_window_tab(params: &Value) -> bool {
    params.get("tab").is_some_and(is_window_tab)
}

fn is_window_tab(tab: &Value) -> bool {
    tab.as_str().is_some_and(|tab| tab.starts_with(WINDOW_TAB))
}

/// `params` without the tabs of a window ([`WINDOW_TAB`]), wherever they are named in it, also in the steps of a batch or
/// macro. Only for a session with a window: elsewhere such an id is as good as any.
pub fn without_window_tabs(params: &Value) -> Cow<'_, Value> {
    if !holds_window_tab(params, 0) {
        return Cow::Borrowed(params);
    }
    let mut kept = params.clone();
    drop_window_tabs(&mut kept, 0);
    Cow::Owned(kept)
}

fn holds_window_tab(value: &Value, depth: usize) -> bool {
    match value {
        _ if depth > MAX_PARAMS_DEPTH => false,
        Value::Object(map) => names_window_tab(value) || map.values().any(|value| holds_window_tab(value, depth + 1)),
        Value::Array(list) => list.iter().any(|value| holds_window_tab(value, depth + 1)),
        _ => false,
    }
}

fn drop_window_tabs(value: &mut Value, depth: usize) {
    if depth > MAX_PARAMS_DEPTH {
        return;
    }
    match value {
        Value::Object(map) => {
            if map.get("tab").is_some_and(is_window_tab) {
                map.remove("tab");
            }
            map.values_mut().for_each(|value| drop_window_tabs(value, depth + 1));
        }
        Value::Array(list) => list.iter_mut().for_each(|value| drop_window_tabs(value, depth + 1)),
        _ => {}
    }
}

/// The text sessions of the active document.
pub trait SessionTextExt {
    /// The text session of tab `tab`, if the active document has one.
    fn text_session(&self, tab: &str) -> Option<&TextSession>;
    /// Keeps `session` as the text of tab `tab` in the active document.
    fn put_text_session(&mut self, tab: &str, session: TextSession) -> Result<()>;
    /// Removes tab `tab`'s text session from the active document and returns it.
    fn take_text_session(&mut self, tab: &str) -> Option<TextSession>;
    /// The tabs of the active document that have a text session: the ids that are whole numbers first, by value, then
    /// the others by name.
    fn text_tabs(&self) -> Vec<String>;
}

impl SessionTextExt for Session {
    fn text_session(&self, tab: &str) -> Option<&TextSession> {
        self.doc().ok()?.ext::<TextSessions>()?.0.get(tab).map(Arc::as_ref)
    }

    fn put_text_session(&mut self, tab: &str, session: TextSession) -> Result<()> {
        check_tab(tab).map_err(EngineError::Internal)?;
        let doc = self.doc_mut()?;
        let mut sessions = doc.ext::<TextSessions>().cloned().unwrap_or_default();
        if !sessions.0.contains_key(tab) && sessions.0.len() >= MAX_TEXT_SESSIONS {
            return Err(EngineError::Internal(format!("a document keeps at most {MAX_TEXT_SESSIONS} text sessions")));
        }
        sessions.0.insert(tab.to_string(), Arc::new(session));
        doc.set_ext(sessions);
        Ok(())
    }

    fn take_text_session(&mut self, tab: &str) -> Option<TextSession> {
        let doc = self.doc_mut().ok()?;
        let mut sessions = doc.ext::<TextSessions>()?.clone();
        let taken = sessions.0.remove(tab)?;
        doc.set_ext(sessions);
        Some(Arc::unwrap_or_clone(taken))
    }

    fn text_tabs(&self) -> Vec<String> {
        let sessions = self.doc().ok().and_then(|d| d.ext::<TextSessions>());
        let mut tabs: Vec<String> = sessions.into_iter().flat_map(|s| s.0.keys().cloned()).collect();
        // The map gives them by name already, and the sort is stable.
        tabs.sort_by_key(|t| t.parse::<u64>().map_or((true, 0), |n| (false, n)));
        tabs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Characters stand together, a name has its slash, and a space parts it from a character after it.
    #[test]
    fn a_line_of_glyphs_shows_characters_and_the_names_of_the_others() {
        let mut font = Font::new("T");
        for (name, code) in [("H", Some(0x48)), ("a", Some(0x61)), ("a.sc", None), ("acutecomb", Some(0x301))] {
            if font.glyph(name).is_none() {
                assert!(font.add_glyph(name, code.into_iter().collect(), 500.0).is_ok());
            }
        }
        assert_eq!(text_of(&font, ["H", "a"]), "Ha");
        assert_eq!(text_of(&font, ["H", "a.sc", "a", "acutecomb", "gone"]), "H/a.sc a/acutecomb/gone");
        assert_eq!(text_of(&font, []), "");
    }

    #[test]
    fn a_followed_text_keeps_layers_drag_and_current_glyph_at_their_items() {
        let font = Font::new("T");
        let mut session = TextSession { drag: Some(3), ..TextSession::default() };
        let glyphs = ["A", "B", "C", "B", "D"].map(|n| glyph_item(&font, n));
        assert!(session.set_text(glyphs.to_vec()).is_ok());
        assert!(session.text.set_layer(1, Some("gone")) && session.text.set_layer(2, Some("own")));
        // The cursor stands before the last item, the selection reaches back to the third.
        session.text.select(2, 4);
        session.text.set_current_glyph(Some("A"));

        let fates = Fates::from([("B", None), ("C", Some(Arc::from("C.alt")))]);
        let next = session.followed(&fates);
        let text = next.as_ref().map(|s| &s.text);
        let shown: Vec<Option<&str>> = (0..4).map(|i| text.and_then(|t| t.item_glyph(i))).collect();
        assert_eq!(shown, [Some("A"), Some("C.alt"), Some("D"), None]);
        assert_eq!(text.map(|t| (t.layer(0), t.layer(1), t.layer(2))), Some((None, Some("own"), None)));
        assert_eq!(text.map(|t| (t.selection(), t.cursor(), t.current_glyph())), Some((1..2, 2, Some("A"))));
        assert_eq!(next.as_ref().and_then(|s| s.drag), Some(2));

        // Without the current glyph, the glyph after the cursor takes its place.
        let next = session.followed(&Fates::from([("A", None)]));
        assert_eq!(next.as_ref().and_then(|s| s.text.current_glyph()), Some("D"));
        assert!(session.followed(&Fates::from([("Z", None)])).is_none(), "a text without the glyph is left alone");
    }
}
