//! The Edit View text commands (`docs/spec/03b-edit-view-display.md`, Text mode): type, delete, move the cursor, step
//! the current glyph, set the writing direction and the kerning mode, and read the text and its layout. Each works on
//! the text session ([`crate::text_session`]) of the tab its `tab` parameter names, which it creates when the
//! document has none for that tab, and answers with the session as `editView.getText` reports it. The window runs
//! them on its own tabs' texts; headless callers name their own tabs.

use std::ops::Range;
use std::sync::Arc;

use glyphcraft_model::MAX_GLYPHS;
use glyphcraft_textlayout::shaping::Tag;
use glyphcraft_textlayout::{Item, KerningMode, Options, Shaping, tag};
use serde_json::{Value, json};

use super::edit_view_layout::{apply_layers, chosen_master, line_width, tab_layers};
use super::*;
use crate::params::Params;
use crate::prelude::*;
use crate::preview_shapers::{PreviewPlace, shaper};
use crate::text_session::{DEFAULT_TAB, Extent, SessionTextExt, Step, TabFeatures, TextSession, WritingDirection, check_tab, parse_items};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "editView.insertText",
            "Insert Text",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), text?: string, chars?: string, glyphs?: [names], at?: index, replace?: [start, end]} insert into the tab's text: `text` reads `/name` as the glyph name and `/Placeholder` as a placeholder, `chars` takes every character as typed, `glyphs` names glyphs; they go in place of the selection, at `at`, or in place of the items from start to end, and the cursor ends after them. `chars: \"\"` with `replace` deletes → the text as editView.getText reports it",
            has_doc,
            insert_text
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.setText",
            "Set Tab Text",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), text?: string, chars?: string, glyphs?: [names]} replace the whole text of the tab (`text`, `chars` and `glyphs` as Insert Text reads them); the cursor ends after it → the text as editView.getText reports it",
            has_doc,
            set_text
        ).on_showing_tab(no_tab),
        cmd!(
            query "editView.getText",
            "Get Tab Text",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), layout?: bool (default false), master?: id (default: the one the tab draws in, else the first), width?: units (default: appearance.textViewWidth × unitsPerEm / 1000), layers?: [{item: index, layer: id | null}] (items laid out in another layer of their glyph for this call), bidi?: bool (default: the tab's, off until editView.setWritingDirection turns it on), shaped?: bool (default false), features?: [tags], localized?: {script?: tag, language?: tag}} the tab's text → {tab, items: [glyph name | {placeholder: true} | {lineBreak: true} | {missing: char}], layers?: [layer id | null] (items with their own layer), text (the display string, with /name escapes), cursor, selection: [start, end], current (the glyph after the cursor, which placeholders show), direction, bidi (lines of both directions are on), kerning, layout?: {master, lineHeight, lines: [{start, end, baseline, length}], placed: [{glyph, x, y, advance, kern, line}], levels: [UAX #9 level per item] | null (with `bidi`; null when every item runs in the tab's direction), shaped?: {features: [tags], glyphs: [{item, glyph, x, y}], error: string | null} (with `shaped`)}}. The layout places every item in the master with the tab's direction and kerning mode, lines wrapped at `width` as Edit View wraps them, without the preview features unless `shaped` is set; with `bidi` each line is ordered by the Unicode Bidirectional Algorithm as Text Preview orders it, so a Latin word in right-to-left text keeps its letters in order, each run shaped and kerned in its own direction; top-to-bottom text ignores it. With `shaped` (it needs `layout`) the text is laid out as Edit View draws it with the tab's active preview features (editView.setFeature), or with those `features` names (a tag the font does not have does nothing) and `localized` turns Localized Forms on for a script and language (default DFLT and dflt), and the master's preview font (the font's `GSUB` as the last feature compile built it) substitutes: a ligature merges its items into the first, which gets the ligature (the others get no glyph and no advance), and a one-to-many substitution gives one item every output glyph. `placed` then holds each item's first glyph, its advance holds all of the item's glyphs, and `shaped.glyphs` lists every drawn glyph in text order with the `item` it came from and its own origin. `shaped.error` says why the text was laid out by character instead (the feature code does not compile); without features `shaped` changes nothing. A tab with no text yet answers an empty text",
            has_doc,
            get_text
        ).own_text(const { &["text"] }).on_showing_tab(no_tab),
        cmd!(
            "editView.setCursor",
            "Set Text Cursor",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), index: integer, selectionLength?: integer, anchor?: integer, glyph?: string} put the text cursor before item `index` and select the `selectionLength` items after it, or the items between `anchor` and the cursor; the glyph after the cursor becomes the current glyph, or `glyph` when given → the text as editView.getText reports it",
            has_doc,
            set_cursor
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.moveCursor",
            "Move Text Cursor",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), by: \"item\" | \"word\" | \"text\", forward?: bool (default true), extend?: bool (default false)} move the text cursor one item, to the end of the next word (backward: the start of the word before), or to the end (start) of the text, in text order. A word ends at a space, other white space or a line break. Without `extend` a selection collapses (an item step goes to its edge on that side, a word step starts from there); with it the selection follows the cursor → the text as editView.getText reports it",
            has_doc,
            move_cursor
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.delete",
            "Delete Text",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), forward?: bool (default false)} remove the selected items, else the item before the cursor (forward: the item after it), as Backspace and Delete do; at the start (end) of the text nothing changes → the text as editView.getText reports it",
            has_doc,
            delete
        ).on_showing_tab(no_tab),
        cmd!(
            "edit.addPlaceholder",
            "Add Placeholder",
            ["Edit", "Sample Text"],
            Some("Cmd+Alt+Shift+P"),
            "{tab?: id (default: the showing tab's, else \"1\"), at?: index} insert a placeholder, which shows the current glyph, in place of the selection or at `at` → the text as editView.getText reports it",
            has_doc,
            add_placeholder
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.previousGlyph",
            "Previous Glyph",
            [],
            Some("Home"),
            "{tab?: id (default: the showing tab's, else \"1\")} replace the current glyph in the text with the glyph before it in the font's glyph order (at the first: nothing changes) → the text as editView.getText reports it",
            has_doc,
            previous_glyph
        ).on_showing_tab(no_tab)
        .when("editView"),
        cmd!(
            "editView.nextGlyph",
            "Next Glyph",
            [],
            Some("End"),
            "{tab?: id (default: the showing tab's, else \"1\")} replace the current glyph in the text with the glyph after it in the font's glyph order (at the last: nothing changes) → the text as editView.getText reports it",
            has_doc,
            next_glyph
        ).on_showing_tab(no_tab)
        .when("editView"),
        cmd!(
            "editView.previousVisibleGlyph",
            "Previous Glyph in Font View",
            [],
            Some("Shift+Home"),
            "{tab?: id (default: the showing tab's, else \"1\"), listed?: [names] (default: the glyph order)} replace the current glyph with the glyph before it as Font View lists the glyphs now, which `listed` gives (a glyph not listed: the last one listed) → the text as editView.getText reports it",
            has_doc,
            previous_visible_glyph
        ).on_showing_tab(no_tab)
        .when("editView"),
        cmd!(
            "editView.nextVisibleGlyph",
            "Next Glyph in Font View",
            [],
            Some("Shift+End"),
            "{tab?: id (default: the showing tab's, else \"1\"), listed?: [names] (default: the glyph order)} replace the current glyph with the glyph after it as Font View lists the glyphs now, which `listed` gives (a glyph not listed: the first one listed) → the text as editView.getText reports it",
            has_doc,
            next_visible_glyph
        ).on_showing_tab(no_tab)
        .when("editView"),
        cmd!(
            "editView.setWritingDirection",
            "Writing Direction",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), direction?: \"ltr\" | \"rtl\" | \"ttb\", bidi?: bool} (one of the two at least; the other stays) `direction` lays the tab's text out left to right, right to left or top to bottom; `bidi` (off in a new tab) turns lines of both directions on or off: each line is then ordered by the Unicode Bidirectional Algorithm with the tab's direction as its base, so a Latin word or a number in right-to-left text reads left to right, and every run is shaped and kerned in its own direction, which editView.layout, editView.hit, editView.pointer, editView.key, editView.kerningContext and editView.getText follow. A glyph entered by name counts as its code point, else by its stored direction, else as the glyph its name comes from (alef-ar for alef-ar.fina). Top-to-bottom text ignores `bidi` → the text as editView.getText reports it",
            has_doc,
            set_direction
        ).on_showing_tab(no_tab),
        cmd!(
            "kerning.setMode",
            "Kerning Mode",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), mode?: \"none\" | \"kerning\" | \"locked\"} set the tab's kerning mode (omitted: the next of the three) → the text as editView.getText reports it",
            has_doc,
            set_mode
        ).on_showing_tab(no_tab),
    ]
}

/// Whether the parameters name no tab ([`CommandSpec::showing_tab`]): [`tab`] then gives the one that shows.
pub(super) fn no_tab(params: &Value) -> bool {
    params.get("tab").is_none_or(Value::is_null)
}

/// The tab the parameters name, a string or a whole number: when they name none, the showing Edit View tab, else
/// [`DEFAULT_TAB`].
pub(super) fn tab(s: &Session, p: &Params) -> Result<String> {
    match p.get("tab") {
        Some(v) => tab_id(p, "tab", v),
        None => Ok(s.shown_tab(p.command())?.unwrap_or_else(|| DEFAULT_TAB.to_string())),
    }
}

/// The tab id `value`, given at parameter `key`: a string or a whole number.
pub(super) fn tab_id(p: &Params, key: &str, value: &Value) -> Result<String> {
    let tab = match value {
        Value::String(s) => s.clone(),
        Value::Number(n) if n.as_u64().is_some() => n.to_string(),
        _ => return Err(p.bad(format!("`{key}` must be a string or a whole number"))),
    };
    check_tab(&tab).map_err(|e| p.bad(e))?;
    Ok(tab)
}

/// A place between items, 0 or more.
fn index(p: &Params, key: &str) -> Result<Option<usize>> {
    match p.get(key) {
        None => Ok(None),
        Some(v) => {
            v.as_u64().and_then(|n| usize::try_from(n).ok()).map(Some).ok_or_else(|| p.bad(format!("`{key}` must be a whole number, 0 or more")))
        }
    }
}

/// `replace: [start, end]`.
fn span(p: &Params) -> Result<Option<Range<usize>>> {
    let Some(value) = p.get("replace") else { return Ok(None) };
    let pair = value.as_array().filter(|a| a.len() == 2).ok_or_else(|| p.bad("`replace` must be [start, end]"))?;
    let whole =
        |v: Option<&Value>| v.and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).ok_or_else(|| p.bad("`replace` must hold whole numbers"));
    Ok(Some(whole(pair.first())?..whole(pair.get(1))?))
}

/// Runs `edit` on a copy of tab `tab`'s session (a new one when the document has none) and keeps the copy when it
/// succeeds.
pub(super) fn edit(
    s: &mut Session,
    v: &Value,
    id: &'static str,
    edit: impl FnOnce(&Params, &glyphcraft_model::Font, &mut TextSession) -> Result<()>,
) -> Result<Value> {
    let p = Params::new(id, v)?;
    let tab = tab(s, &p)?;
    let mut session = s.text_session(&tab).cloned().unwrap_or_default();
    let font = s.font()?;
    edit(&p, font, &mut session)?;
    let reply = session.reply(font, &tab);
    s.put_text_session(&tab, session).map_err(|e| p.bad(e.to_string()))?;
    Ok(reply)
}

fn items(p: &Params, font: &glyphcraft_model::Font, v: &Value) -> Result<Vec<Item>> {
    let empty = serde_json::Map::new();
    let map = v.as_object().unwrap_or(&empty);
    parse_items(font, map).map_err(|e| p.bad(e))?.ok_or_else(|| p.bad("give `text`, `chars` or `glyphs`"))
}

fn insert_text(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "editView.insertText", |p, font, session| {
        let items = items(p, font, v)?;
        session.insert(items, index(p, "at")?, span(p)?).map_err(|e| p.bad(e))
    })
}

fn set_text(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "editView.setText", |p, font, session| {
        let items = items(p, font, v)?;
        session.set_text(items).map_err(|e| p.bad(e))
    })
}

fn set_cursor(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "editView.setCursor", |p, font, session| {
        let at = index(p, "index")?.ok_or_else(|| p.bad("`index` (a position between items, 0 to the text's length) is required"))?;
        let extent = match (index(p, "selectionLength")?, index(p, "anchor")?) {
            (Some(_), Some(_)) => return Err(p.bad("give `selectionLength` or `anchor`, not both")),
            (None, Some(anchor)) => Extent::Anchor(anchor),
            (Some(length), None) => Extent::Length(length),
            (None, None) => Extent::None,
        };
        session.set_cursor(font, at, extent, p.opt_str("glyph")?).map_err(|e| p.bad(e))
    })
}

fn move_cursor(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "editView.moveCursor", |p, _, session| {
        let by = p.str("by")?;
        let step = Step::from_name(by).ok_or_else(|| p.bad(format!("`by` must be \"item\", \"word\" or \"text\", got \"{by}\"")))?;
        session.move_cursor(step, p.bool_or("forward", true)?, p.bool_or("extend", false)?);
        Ok(())
    })
}

fn delete(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "editView.delete", |p, _, session| session.delete(p.bool_or("forward", false)?).map_err(|e| p.bad(e)))
}

fn add_placeholder(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "edit.addPlaceholder", |p, _, session| session.insert(vec![Item::Placeholder], index(p, "at")?, None).map_err(|e| p.bad(e)))
}

fn previous_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    step(s, v, "editView.previousGlyph", false, false)
}

fn next_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    step(s, v, "editView.nextGlyph", true, false)
}

fn previous_visible_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    step(s, v, "editView.previousVisibleGlyph", false, true)
}

fn next_visible_glyph(s: &mut Session, v: &Value) -> Result<Value> {
    step(s, v, "editView.nextVisibleGlyph", true, true)
}

/// Replaces the current glyph with the one before or after it in the glyph order, or in `listed` when `listed` is set.
fn step(s: &mut Session, v: &Value, id: &'static str, forward: bool, listed: bool) -> Result<Value> {
    edit(s, v, id, |p, font, session| {
        if !listed {
            return session.step_glyph(font, forward).map_err(|e| p.bad(e));
        }
        let names: Vec<&str> = match p.opt_strings("listed")? {
            Some(names) if names.len() > MAX_GLYPHS => return Err(p.bad(format!("`listed` holds at most {MAX_GLYPHS} names"))),
            Some(names) => names,
            None => font.glyphs.iter().map(|g| g.name.as_str()).collect(),
        };
        session.step_listed(font, &names, forward).map_err(|e| p.bad(e))
    })
}

fn set_direction(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "editView.setWritingDirection", |p, _, session| {
        let name = p.opt_str("direction")?;
        if name.is_none() && p.get("bidi").is_none() {
            return Err(p.bad("give `direction` (\"ltr\", \"rtl\" or \"ttb\"), `bidi` or both"));
        }
        if let Some(name) = name {
            session.direction =
                WritingDirection::from_name(name).ok_or_else(|| p.bad(format!("`direction` must be \"ltr\", \"rtl\" or \"ttb\", got \"{name}\"")))?;
        }
        session.bidi = p.bool_or("bidi", session.bidi)?;
        Ok(())
    })
}

fn set_mode(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "kerning.setMode", |p, _, session| {
        session.kerning = match p.opt_str("mode")? {
            Some(name) => {
                KerningMode::from_name(name).ok_or_else(|| p.bad(format!("`mode` must be \"none\", \"kerning\" or \"locked\", got \"{name}\"")))?
            }
            None => {
                let at = KerningMode::ALL.iter().position(|m| *m == session.kerning).unwrap_or(0);
                KerningMode::ALL.get((at + 1) % KerningMode::ALL.len()).copied().unwrap_or_default()
            }
        };
        Ok(())
    })
}

fn get_text(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.getText", v)?;
    let tab = tab(s, &p)?;
    let session = s.text_session(&tab).cloned().unwrap_or_default();
    let with_layout = p.bool_or("layout", false)?;
    let shaped = p.bool_or("shaped", false)?;
    if shaped && !with_layout {
        return Err(p.bad("`shaped` needs `layout`"));
    }
    if !shaped && (p.get("features").is_some() || p.get("localized").is_some()) {
        return Err(p.bad("`features` and `localized` need `shaped`"));
    }
    let features = if shaped { shaping_features(&p, &session.features)? } else { ShapeFeatures::default() };
    let index = if with_layout && session.kerning.shows_kerning() { Some(s.kern_index()?) } else { None };
    let font = Arc::clone(&s.doc()?.font);
    let mut reply = session.reply(&font, &tab);
    if !with_layout {
        return Ok(reply);
    }
    let master = chosen_master(s, &p, &font, &tab)?;
    let line_width = line_width(s, &p, font.units_per_em)?;
    let mut text = session.text.clone();
    tab_layers(s, &tab, &font, &mut text);
    apply_layers(&p, &font, &mut text)?;
    // Edit View shapes only while a feature is on; the shaper is the master's GSUB-only preview font.
    let made = if features.any() { Some(shaper(s, &PreviewPlace::Master(master.id.clone()))?) } else { None };
    let shaping = match &made {
        Some(Ok(shaper)) => Some(Shaping { shaper: shaper.as_ref(), active: &features.active, localized: features.localized }),
        _ => None,
    };
    let options = Options {
        direction: session.direction.layout(),
        kerning: session.kerning,
        line_width,
        index: index.as_deref(),
        cursive: true,
        bidi: p.bool_or("bidi", session.bidi)?,
        shaping,
        ..Default::default()
    };
    let layout = glyphcraft_textlayout::layout(&font, &master.id, &text, &options).map_err(|e| p.bad(e.to_string()))?;
    let placed: Vec<Value> = layout
        .placed
        .iter()
        .map(|g| json!({"glyph": g.glyph.as_deref(), "x": g.x, "y": g.y, "advance": g.advance, "kern": g.kern, "line": g.line}))
        .collect();
    let lines: Vec<Value> =
        layout.lines.iter().map(|l| json!({"start": l.items.start, "end": l.items.end, "baseline": l.baseline, "length": l.length})).collect();
    let mut value = json!({"master": master.id, "lineHeight": layout.line_height, "lines": lines, "placed": placed, "levels": layout.levels});
    if shaped && let Some(m) = value.as_object_mut() {
        let error = match &made {
            Some(Err(why)) => Some(why.clone()),
            _ => layout.shaping_error.clone(),
        };
        let mut glyphs = Vec::new();
        for (item, g) in layout.placed.iter().enumerate() {
            if let Some(name) = g.glyph.as_deref() {
                glyphs.push(json!({"item": item, "glyph": name, "x": g.x, "y": g.y}));
            }
            glyphs.extend(g.extra.iter().map(|(name, x, y)| json!({"item": item, "glyph": &**name, "x": x, "y": y})));
        }
        let tags: Vec<String> = features.active.iter().map(|t| t.to_string().trim_end().to_string()).collect();
        m.insert("shaped".into(), json!({"features": tags, "glyphs": glyphs, "error": error}));
    }
    if let Some(m) = reply.as_object_mut() {
        m.insert("layout".into(), value);
    }
    Ok(reply)
}

/// The tab's preview features as `editView.getText` takes them.
#[derive(Default)]
struct ShapeFeatures {
    active: Vec<Tag>,
    localized: Option<(Tag, Tag)>,
}

impl ShapeFeatures {
    fn any(&self) -> bool {
        !self.active.is_empty() || self.localized.is_some()
    }
}

/// Most features one text keeps active, as in the window.
const MAX_FEATURES: usize = 256;

/// The features `features` and `localized` name; neither given, the tab's own (`editView.setFeature`).
fn shaping_features(p: &Params, tab: &TabFeatures) -> Result<ShapeFeatures> {
    if p.get("features").is_none() && p.get("localized").is_none() {
        return Ok(ShapeFeatures { active: tab.active_tags(), localized: tab.localized_tags() });
    }
    let parse = |key: &str, text: &str| {
        tag(text).ok_or_else(|| {
            p.bad(format!("`{key}` must be one to four printable ASCII characters, got \"{}\"", text.chars().take(16).collect::<String>()))
        })
    };
    let mut active = Vec::new();
    if let Some(names) = p.opt_strings("features")? {
        if names.len() > MAX_FEATURES {
            return Err(p.bad(format!("`features` holds at most {MAX_FEATURES} tags")));
        }
        for name in names {
            let t = parse("features", name)?;
            if !active.contains(&t) {
                active.push(t);
            }
        }
    }
    let localized = match p.opt_object("localized")? {
        None => None,
        Some(o) => {
            let part = |key: &str, default: &[u8; 4]| match o.get(key) {
                None | Some(Value::Null) => Ok(Tag::new(default)),
                Some(Value::String(text)) => parse(key, text),
                Some(_) => Err(p.bad(format!("`localized.{key}` must be a string"))),
            };
            Some((part("script", b"DFLT")?, part("language", b"dflt")?))
        }
    };
    Ok(ShapeFeatures { active, localized })
}
