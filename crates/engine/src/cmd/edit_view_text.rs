//! A tab's text clipboard, preview features and pair display, headless (`docs/spec/03b-edit-view-display.md` Text
//! mode; rows `text.clipboard`, `editView.featuresMenu`, `text.shaping`, `kerning.showPairInEditView`):
//! `editView.copyText` and `editView.pasteText` move the selection to and from clipboard text with `/name` escapes;
//! `editView.setFeature`, `editView.clearTabFeatures` and `editView.setTabLocalizedForms` choose the OpenType features
//! the tab's text is shaped with, and `editView.featureList` lists what the last feature compile offers;
//! `editView.showPairInTab` puts a kerning pair in place of the pair at the current glyph; `editView.setSampleText` and
//! `editView.stepSampleText` put a sample string in place of the text (row `editView.sampleStrings`). The window keeps its own
//! commands for its tabs (`editView.toggleFeature`, `kerning.showPairInEditView`, Edit › Copy in text mode); these
//! work on the engine's text session of the tab their `tab` parameter names.

use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::{Position, facing, members};
use glyphcraft_textlayout::{Direction, MAX_ITEMS, Text, parse, tag};
use serde_json::{Value, json};

use super::text::{edit, no_tab, tab};
use super::*;
use crate::feature_state::FeatureState;
use crate::params::Params;
use crate::prelude::*;
use crate::sample_strings::{MAX_STRING_BYTES, as_text, groups};
use crate::text_session::{MAX_ACTIVE_FEATURES, SampleChoice, SessionTextExt, WritingDirection, glyph_item};

/// Longest text a paste takes, in bytes.
pub const MAX_PASTE_BYTES: usize = 1 << 20;
/// Most entries `editView.featureList` gives for the compiled features and for the language systems, each.
pub const MAX_LISTED: usize = 512;
/// The `locl` tag.
const LOCL: &str = "locl";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "editView.copyText",
            "Copy Tab Text",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\")} the tab's selected items as clipboard text, as Edit › Copy in text mode puts them: characters as typed, a glyph without one as `/name`, a placeholder as `/Placeholder` → {tab, text: string | null (null with nothing selected)}",
            has_doc,
            copy_text
        ).own_text(const { &["text"] }).on_showing_tab(no_tab),
        cmd!(
            "editView.pasteText",
            "Paste Tab Text",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), text: string} paste clipboard text into the tab's text in place of the selection, as Edit › Paste in text mode does: `/name` reads as the glyph name, `\\r\\n` and `\\r` as line breaks; at most 1 MiB; text that holds copied glyphs (JSON with a `format` key) is refused → the text as editView.getText reports it",
            has_doc,
            paste_text
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.setFeature",
            "Set Tab Feature",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), tag: feature tag, mode?: \"toggle\" | \"add\" | \"remove\" | \"replace\" (default \"toggle\")} turn one OpenType preview feature of the tab's text on or off: `toggle` flips it, `add` and `remove` set it, `replace` leaves it the only active one. Several can be on together; a tag the last feature compile does not have is kept and applies once a compile has it. The tab's text is then shaped with the active features (editView.layout, editView.getText with `shaped`) → the text as editView.getText reports it, with `features`",
            has_doc,
            set_feature
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.clearTabFeatures",
            "Clear Tab Features",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\")} turn off every preview feature of the tab's text, and Localized Forms → the text as editView.getText reports it, with `features`",
            has_doc,
            clear_features
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.setTabLocalizedForms",
            "Tab Localized Forms",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), on?: bool, script?: tag, language?: tag} turn the language-specific forms of the tab's text on or off (omitted: on when a script or language is given, else the other state) and pick the OpenType script and language tags `locl` is evaluated for; turned on without them and with none chosen before, the first pair the compiled `locl` feature has → the text as editView.getText reports it, with `features`",
            has_doc,
            set_localized
        ).on_showing_tab(no_tab),
        cmd!(
            query "editView.featureList",
            "Tab Features",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\")} what the Features menu offers for the tab → {tab, compiled (the document has a feature compile), current (the font has not changed since), features: [{tag, table: \"GSUB\" | \"GPOS\", active}] (the compiled features, each tag once, in feature-list order), languageSystems: [[script, language]] (the pairs Localized Forms offers: the compiled locl feature's, without the default language), active: [tags] (the tab's, compiled or not), localized, script, language}",
            has_doc,
            feature_list
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.showPairInTab",
            "Show Pair in Tab",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), left: glyph name or @group, right: glyph name or @group, direction?: \"ltr\" | \"rtl\" | \"ttb\" (default: the tab's)} put the pair in the tab's text in place of the current glyph and the glyph before it (with no glyph before it, at the cursor), the cursor between the two; a group side shows its first member on the side facing the pair, and `direction` also becomes the tab's writing direction → the text as editView.getText reports it",
            has_doc,
            show_pair
        ).on_showing_tab(no_tab),
        cmd!(
            "editView.setSampleText",
            "Set Sample Text",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), index?: integer, text?: string} replace the tab's whole text with a sample string: `index` counts the strings of all groups in order from 0 (settings.listSampleStrings), `text` gives a string itself (at most 4,096 bytes), stored or not; exactly one of them. `/name`, `/Placeholder` and the two characters `\\n`, a line break, are read as in the settings; the cursor ends after the text. The tab remembers the string for editView.stepSampleText → the text as editView.getText reports it, with `sample`: {index, group, string} | null (null for a `text` that is not stored)",
            has_doc,
            set_sample
        ).own_text(const { &["string", "text"] }).on_showing_tab(no_tab),
        cmd!(
            "editView.stepSampleText",
            "Step Sample Text",
            [],
            None,
            "{tab?: id (default: the showing tab's, else \"1\"), forward?: bool (default true)} replace the tab's whole text with the sample string after the one the tab took last (`forward: false`: before it), through the strings of all groups in order; after the last comes the first, before the first the last. A tab that took none yet, or one the settings no longer hold, takes the first (`forward: false`: the last). Refused when the settings hold no strings → the text as editView.getText reports it, with `sample`: {index, group, string}",
            has_doc,
            step_sample
        ).own_text(const { &["string", "text"] }).on_showing_tab(no_tab),
    ]
}

/// A tag as text, without its padding.
fn tag_text(tag: impl std::fmt::Display) -> String {
    tag.to_string().trim_end().to_string()
}

fn quoted(s: &str) -> String {
    s.chars().take(16).collect()
}

/// The selected items of `text` as clipboard text; `None` when nothing is selected.
pub(crate) fn selected_text(font: &Font, text: &Text) -> Option<String> {
    let items = text.items().get(text.selection())?.to_vec();
    if items.is_empty() {
        return None;
    }
    let mut copy = Text::new();
    copy.replace(0..0, items).ok()?;
    copy.set_current_glyph(text.current_glyph());
    Some(copy.to_display_string(font))
}

fn copy_text(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.copyText", v)?;
    let tab = tab(s, &p)?;
    let font = s.font()?;
    let text = s.text_session(&tab).and_then(|session| selected_text(font, &session.text));
    Ok(json!({"tab": tab, "text": text}))
}

fn paste_text(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "editView.pasteText", |p, font, session| {
        let text = p.str("text")?;
        if text.len() > MAX_PASTE_BYTES {
            return Err(p.bad(format!("the text holds more than {MAX_PASTE_BYTES} bytes")));
        }
        if text.trim_start().starts_with('{') && text.contains("\"format\"") {
            return Err(p.bad("the text holds copied glyphs, not text: paste them into glyphs with edit.paste"));
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.is_empty() {
            return Ok(());
        }
        let items = parse(font, &text, MAX_ITEMS).map_err(|e| p.bad(e.to_string()))?;
        session.insert(items, None, None).map_err(|e| p.bad(e))
    })
}

/// The reply of a feature command: the text with the tab's features.
fn with_features(mut reply: Value, s: &Session, tab: &str) -> Value {
    let features = s.text_session(tab).map(|t| t.features.clone()).unwrap_or_default();
    if let Some(m) = reply.as_object_mut() {
        m.insert(
            "features".into(),
            json!({"active": features.active, "localized": features.localized, "script": features.script, "language": features.language}),
        );
    }
    reply
}

fn set_feature(s: &mut Session, v: &Value) -> Result<Value> {
    let reply = edit(s, v, "editView.setFeature", |p, _, session| {
        let text = p.str("tag")?;
        let t = tag(text).ok_or_else(|| p.bad(format!("`tag` must be one to four printable ASCII characters, got \"{}\"", quoted(text))))?;
        let name = tag_text(t);
        let f = &mut session.features;
        let on = match p.opt_str("mode")?.unwrap_or("toggle") {
            "toggle" => !f.active.contains(&name),
            "add" => true,
            "remove" => false,
            "replace" => {
                f.active.clear();
                true
            }
            other => return Err(p.bad(format!("`mode` must be \"toggle\", \"add\", \"remove\" or \"replace\", got \"{}\"", quoted(other)))),
        };
        f.active.retain(|a| *a != name);
        if on {
            if f.active.len() >= MAX_ACTIVE_FEATURES {
                return Err(p.bad(format!("a tab keeps at most {MAX_ACTIVE_FEATURES} active features")));
            }
            f.active.push(name);
        }
        Ok(())
    })?;
    let tab = tab(s, &Params::new("editView.setFeature", v)?)?;
    Ok(with_features(reply, s, &tab))
}

fn clear_features(s: &mut Session, v: &Value) -> Result<Value> {
    let reply = edit(s, v, "editView.clearTabFeatures", |_, _, session| {
        session.features.active.clear();
        session.features.localized = false;
        Ok(())
    })?;
    let tab = tab(s, &Params::new("editView.clearTabFeatures", v)?)?;
    Ok(with_features(reply, s, &tab))
}

fn set_localized(s: &mut Session, v: &Value) -> Result<Value> {
    let first_pair = localized_pairs(s.feature_state().as_deref()).into_iter().next();
    let reply = edit(s, v, "editView.setTabLocalizedForms", |p, _, session| {
        let part = |key: &str| -> Result<Option<String>> {
            match p.opt_str(key)? {
                None => Ok(None),
                Some(text) => tag(text)
                    .map(|t| Some(tag_text(t)))
                    .ok_or_else(|| p.bad(format!("`{key}` must be one to four printable ASCII characters, got \"{}\"", quoted(text)))),
            }
        };
        let (script, language) = (part("script")?, part("language")?);
        let f = &mut session.features;
        let given = script.is_some() || language.is_some();
        let on = match p.get("on") {
            None => given || !f.localized,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(p.bad("`on` must be true or false")),
        };
        f.localized = on;
        if given {
            f.script = script.or(f.script.take());
            f.language = language.or(f.language.take());
        } else if on
            && f.script.is_none()
            && f.language.is_none()
            && let Some((script, language)) = first_pair
        {
            f.script = Some(script);
            f.language = Some(language);
        }
        Ok(())
    })?;
    let tab = tab(s, &Params::new("editView.setTabLocalizedForms", v)?)?;
    Ok(with_features(reply, s, &tab))
}

/// The script and language pairs Localized Forms offers: the compiled `locl` feature's, without the default
/// language, each once.
fn localized_pairs(state: Option<&FeatureState>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let Some(state) = state else { return out };
    for f in state.features.iter().filter(|f| tag_text(f.tag) == LOCL) {
        for (script, language) in &f.language_systems {
            let pair = (tag_text(script), tag_text(language));
            if out.len() < MAX_LISTED && pair.1 != "dflt" && !out.contains(&pair) {
                out.push(pair);
            }
        }
    }
    out
}

/// The compiled features, each tag once, in feature-list order, with the table each is in.
fn compiled_features(state: Option<&FeatureState>) -> Vec<(String, &'static str)> {
    let mut out: Vec<(String, &'static str)> = Vec::new();
    for f in state.map(|s| s.features.as_slice()).unwrap_or_default() {
        let t = tag_text(f.tag);
        if out.len() < MAX_LISTED && !out.iter().any(|(o, _)| *o == t) {
            let table = match f.table {
                crate::fea::LayoutTable::Gsub => "GSUB",
                crate::fea::LayoutTable::Gpos => "GPOS",
            };
            out.push((t, table));
        }
    }
    out
}

fn feature_list(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.featureList", v)?;
    let tab = tab(s, &p)?;
    let tab_features = s.text_session(&tab).map(|t| t.features.clone()).unwrap_or_default();
    let state = s.feature_state();
    let current = match (state.as_deref(), s.doc()) {
        (Some(st), Ok(doc)) => st.is_current(s, doc),
        _ => false,
    };
    let features: Vec<Value> = compiled_features(state.as_deref())
        .into_iter()
        .map(|(t, table)| {
            let active = tab_features.active.contains(&t);
            json!({"tag": t, "table": table, "active": active})
        })
        .collect();
    let pairs: Vec<Value> = localized_pairs(state.as_deref()).into_iter().map(|(s, l)| json!([s, l])).collect();
    Ok(json!({
        "tab": tab,
        "compiled": state.is_some(),
        "current": current,
        "features": features,
        "languageSystems": pairs,
        "active": tab_features.active,
        "localized": tab_features.localized,
        "script": tab_features.script,
        "language": tab_features.language,
    }))
}

/// The glyph a pair side shows: the glyph itself, or the first member of the group on the side facing the pair.
fn side_glyph(font: &Font, direction: Direction, position: Position, side: &str) -> std::result::Result<String, String> {
    match side.strip_prefix('@') {
        None => font.glyph(side).map(|g| g.name.clone()).ok_or_else(|| format!("the font has no glyph `{}`", quoted(side))),
        Some(group) => {
            let side = facing(direction, position);
            members(font, side, group)
                .first()
                .map(|m| m.to_string())
                .ok_or_else(|| format!("no glyph has the {} kerning group `{}`", side.name(), quoted(group)))
        }
    }
}

/// Every sample string of the settings with its group's name, over all groups in order.
fn samples(s: &Session) -> Vec<(String, String)> {
    groups(s.settings()).into_iter().flat_map(|g| g.strings.into_iter().map(move |string| (g.name.clone(), string))).collect()
}

/// Puts the sample string `string`, stored at `at`, in place of the tab's text.
fn put_sample(s: &mut Session, v: &Value, id: &'static str, samples: &[(String, String)], at: Option<usize>, string: &str) -> Result<Value> {
    let mut reply = edit(s, v, id, |p, font, session| {
        let items = parse(font, &as_text(string), MAX_ITEMS).map_err(|e| p.bad(e.to_string()))?;
        session.set_text(items).map_err(|e| p.bad(e))?;
        session.sample = at.map(|index| SampleChoice { index, string: string.to_string() });
        Ok(())
    })?;
    if let Some(m) = reply.as_object_mut() {
        let sample = at.and_then(|i| samples.get(i).map(|(group, string)| json!({"index": i, "group": group, "string": string})));
        m.insert("sample".into(), json!(sample));
    }
    Ok(reply)
}

fn set_sample(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.setSampleText", v)?;
    let samples = samples(s);
    let (at, string) = match (p.opt_int("index", 0, i64::MAX)?, p.opt_str("text")?) {
        (Some(index), None) => usize::try_from(index)
            .ok()
            .and_then(|i| samples.get(i).map(|(_, string)| (Some(i), string.clone())))
            .ok_or_else(|| p.bad(format!("`index` must be below {}, the number of sample strings", samples.len())))?,
        (None, Some(text)) => {
            if text.len() > MAX_STRING_BYTES {
                return Err(p.bad(format!("`text` holds at most {MAX_STRING_BYTES} bytes")));
            }
            (samples.iter().position(|(_, string)| string == text), text.to_string())
        }
        _ => return Err(p.bad("give `index` or `text`, one of them")),
    };
    put_sample(s, v, "editView.setSampleText", &samples, at, &string)
}

fn step_sample(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.stepSampleText", v)?;
    let tab = tab(s, &p)?;
    let forward = p.bool_or("forward", true)?;
    let samples = samples(s);
    let Some(end) = samples.len().checked_sub(1) else { return Err(p.bad("the settings hold no sample strings")) };
    let is = |i: usize, string: &str| samples.get(i).is_some_and(|(_, stored)| stored == string);
    // The settings may have changed since: the string counts, and its old place only tells equal strings apart.
    let last = s
        .text_session(&tab)
        .and_then(|t| t.sample.as_ref())
        .and_then(|c| if is(c.index, &c.string) { Some(c.index) } else { samples.iter().position(|(_, stored)| *stored == c.string) });
    let at = match (last, forward) {
        (Some(i), true) if i < end => i + 1,
        (_, true) => 0,
        (Some(i), false) => i.checked_sub(1).unwrap_or(end),
        (None, false) => end,
    };
    let string = samples.get(at).map(|(_, string)| string.clone()).unwrap_or_default();
    put_sample(s, v, "editView.stepSampleText", &samples, Some(at), &string)
}

fn show_pair(s: &mut Session, v: &Value) -> Result<Value> {
    edit(s, v, "editView.showPairInTab", |p, font, session| {
        let (left, right) = (p.str("left")?, p.str("right")?);
        let direction = match p.opt_str("direction")? {
            None => session.direction,
            Some(name) => WritingDirection::from_name(name)
                .ok_or_else(|| p.bad(format!("`direction` must be \"ltr\", \"rtl\" or \"ttb\", got \"{}\"", quoted(name))))?,
        };
        let l = side_glyph(font, direction.layout(), Position::First, left).map_err(|e| p.bad(e))?;
        let r = side_glyph(font, direction.layout(), Position::Second, right).map_err(|e| p.bad(e))?;
        session.direction = direction;
        let text = &mut session.text;
        let range = match text.edited_index() {
            Some(i) if i > 0 && text.item_glyph(i - 1).is_some() => i - 1..i + 1,
            _ => {
                let c = text.cursor();
                c..c
            }
        };
        let start = range.start;
        text.replace(range, vec![glyph_item(font, &l), glyph_item(font, &r)]).map_err(|e| p.bad(e.to_string()))?;
        text.set_cursor(start + 1);
        Ok(())
    })
}
