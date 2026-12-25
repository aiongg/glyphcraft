//! `document.setDisplayStrings` and `document.displayStrings`: the Edit View tab texts a document
//! stores, as data. `editView.openDisplayStrings` and `editView.storeDisplayStrings` move them to and from the text
//! sessions of tabs ([`crate::text_session`]). The window opens and writes its own tabs, through the same
//! `Session::set_display_strings`.

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_textlayout::{Charmap, MAX_ITEMS, Text, parse_prefix};
use serde_json::{Value, json};

use super::text::tab_id;
use super::*;
use crate::EngineError;
use crate::params::Params;
use crate::prelude::*;
use crate::text_session::{MAX_TEXT_SESSIONS, TextSession};

/// Most strings one request stores.
const MAX_STRINGS: usize = 256;
/// Most bytes in one string.
const MAX_STRING_BYTES: usize = 64 * 1024;
/// Most bytes `editView.storeDisplayStrings` stores, over all tabs.
const MAX_STORED_BYTES: usize = 16 * 1024 * 1024;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "document.setDisplayStrings",
            "Set Display Strings",
            [],
            None,
            "{strings: [string] (at most 256, each at most 64 KB; the texts of the Edit View tabs, a glyph with no character written as `/name`)} replaces the active document's display strings. It is document state the file keeps, not an undo step, and an unmodified document stays unmodified. A font whose Write DisplayStrings parameter is off holds them but does not write them → {changed: bool, written: bool}",
            has_doc,
            set_strings
        ),
        cmd!(
            query "document.displayStrings",
            "Display Strings",
            [],
            None,
            "{} the active document's display strings → {strings: [string], written: bool} (written: false when the Write DisplayStrings parameter is off, so saving leaves them out)",
            has_doc,
            get_strings
        ).own_text(const { &["strings"] }),
        cmd!(
            "editView.openDisplayStrings",
            "Open Display Strings",
            [],
            None,
            "{} make one Edit View tab from each of the active document's display strings, in order, at the end of the tab strip and with the cursor at the start; what shows stays showing. The new tabs' ids are the whole numbers after the highest one in use; tabs that exist stay as they are. A string of more than 10,000 items is cut to the first 10,000, one that cannot be read (a glyph name over the length limit) makes no tab, and strings past 256 tabs per document make none → {tabs: [{tab, string: its place among the display strings, from 0}], warnings: [string]}",
            has_doc,
            open_strings
        ).on_showing_tab(|_| true),
        cmd!(
            "editView.storeDisplayStrings",
            "Store Display Strings",
            [],
            None,
            "{tabs?: [id] (default: every tab with a text, ids that are whole numbers first and by value, then the others by name)} replace the active document's display strings with the texts of these tabs, one string per tab in the order given; a tab without a text is refused. It is document state the file keeps, not an undo step, and an unmodified document stays unmodified. When the Write DisplayStrings parameter is off, the document is left with no display strings → {strings: [string], changed: bool, written: bool}",
            has_doc,
            store_strings
        ).own_text(const { &["strings"] }).on_showing_tab(no_tabs),
    ]
}

/// Whether saving writes the document's display strings (the Write DisplayStrings parameter is not off).
fn written(font: &glyphcraft_model::Font) -> bool {
    font.info.params.get("Write DisplayStrings").and_then(glyphcraft_model::param_flag) != Some(false)
}

fn set_strings(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("document.setDisplayStrings", v)?;
    let strings: Vec<String> = p.strings("strings")?.into_iter().map(str::to_string).collect();
    if strings.len() > MAX_STRINGS {
        return Err(p.bad(format!("`strings` holds at most {MAX_STRINGS} strings, got {}", strings.len())));
    }
    if strings.iter().any(|t| t.len() > MAX_STRING_BYTES) {
        return Err(p.bad(format!("each of `strings` is at most {} KB", MAX_STRING_BYTES / 1024)));
    }
    let changed = *s.font()?.display_strings != strings;
    s.set_display_strings(strings)?;
    Ok(json!({"changed": changed, "written": written(s.font()?)}))
}

fn get_strings(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("document.displayStrings", v)?;
    let font = s.font()?;
    Ok(json!({"strings": *font.display_strings, "written": written(font)}))
}

fn open_strings(s: &mut Session, v: &Value) -> Result<Value> {
    Params::new("editView.openDisplayStrings", v)?;
    // A window opens tabs of its own: the strip here is not the one that shows.
    s.shown_tab("editView.openDisplayStrings")?;
    let (tabs, warnings) = open_tabs(s)?;
    let tabs: Vec<Value> = tabs.into_iter().map(|(tab, string)| json!({"tab": tab.to_string(), "string": string})).collect();
    Ok(json!({"tabs": tabs, "warnings": warnings}))
}

/// Each opened tab's id with the place of its display string, and the warnings.
type OpenedTabs = (Vec<(u64, usize)>, Vec<String>);

/// Opens an Edit View tab behind the showing one for each display string of the active document: each tab's id with the
/// string's place, and a warning for each string that was cut or opened no tab.
pub(super) fn open_tabs(s: &mut Session) -> Result<OpenedTabs> {
    let font = Arc::clone(&s.doc()?.font);
    let strings = &font.display_strings;
    let room = MAX_TEXT_SESSIONS.saturating_sub(s.text_tabs().len());
    let map = Charmap::new(&font);
    let mut tabs = Vec::new();
    let mut warnings = Vec::new();
    for (at, string) in strings.iter().take(room).enumerate() {
        let number = at + 1;
        let items = match parse_prefix(&map, string, MAX_ITEMS) {
            Ok((items, cut)) => {
                if cut {
                    warnings.push(format!("display string {number} holds more than {MAX_ITEMS} items; its tab shows the first {MAX_ITEMS}"));
                }
                items
            }
            Err(e) => {
                warnings.push(format!("display string {number} cannot be read and opens no tab: {e}"));
                continue;
            }
        };
        let mut text = Text::new();
        text.replace(0..0, items).map_err(|e| EngineError::Internal(e.to_string()))?;
        text.set_cursor(0);
        let tab = s.add_tab(TextSession { text, ..TextSession::default() }, false).map_err(EngineError::Internal)?;
        tabs.push((tab, at));
    }
    if strings.len() > room {
        warnings.push(format!("the document has {} display strings; only the first {room} open as tabs", strings.len()));
    }
    Ok((tabs, warnings))
}

/// Whether the parameters leave out which tabs are meant ([`CommandSpec::showing_tab`]).
fn no_tabs(params: &Value) -> bool {
    params.get("tabs").is_none_or(Value::is_null)
}

fn store_strings(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("editView.storeDisplayStrings", v)?;
    let tabs = match p.opt_array("tabs")? {
        None => {
            // A window has the texts of its tabs itself.
            s.shown_tab("editView.storeDisplayStrings")?;
            s.text_tabs()
        }
        Some(list) if list.len() > MAX_TEXT_SESSIONS => return Err(p.bad(format!("`tabs` holds at most {MAX_TEXT_SESSIONS} ids"))),
        Some(list) => list.iter().map(|id| tab_id(&p, "tabs", id)).collect::<Result<Vec<String>>>()?,
    };
    let font = s.font()?;
    let written = written(font);
    let mut seen = HashSet::new();
    let mut strings = Vec::with_capacity(tabs.len());
    let mut bytes = 0usize;
    for tab in &tabs {
        if !seen.insert(tab.as_str()) {
            return Err(p.bad(format!("`tabs` names the tab `{tab}` twice")));
        }
        let session = s.text_session(tab).ok_or_else(|| p.bad(format!("the tab `{tab}` has no text")))?;
        if !written {
            continue;
        }
        let string = session.text.to_display_string(font);
        bytes = bytes.saturating_add(string.len());
        if bytes > MAX_STORED_BYTES {
            return Err(p.bad(format!("the texts take more than {} MB: name fewer `tabs`", MAX_STORED_BYTES / (1024 * 1024))));
        }
        strings.push(string);
    }
    let changed = *font.display_strings != strings;
    s.set_display_strings(strings.clone())?;
    Ok(json!({"strings": strings, "changed": changed, "written": written}))
}
