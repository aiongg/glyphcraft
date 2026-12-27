//! Part of `cmd::display_strings`: what more than one area uses of it.

use std::sync::Arc;

use glyphcraft_textlayout::{Charmap, MAX_ITEMS, Text, parse_prefix};

use super::*;
use crate::EngineError;
use crate::prelude::*;
use crate::text_session::{MAX_TEXT_SESSIONS, TextSession};

/// Each opened tab's id with the place of its display string, and the warnings.
pub type OpenedTabs = (Vec<(u64, usize)>, Vec<String>);

/// Opens an Edit View tab behind the showing one for each display string of the active document: each tab's id with the
/// string's place, and a warning for each string that was cut or opened no tab.
pub fn open_tabs(s: &mut Session) -> Result<OpenedTabs> {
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
