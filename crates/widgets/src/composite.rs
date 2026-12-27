//! Building letters of their parts, for the row *Create Composite* and the question it may ask first.

use glyphcraft_kit::{Cx, Front, Value, plain};

pub const COMMAND: &str = "glyph.createComposite";

/// Builds the glyphs of `params` and says how many it left out.
pub fn build(cx: &Cx<'_>, params: Value) {
    cx.work(move |session, desk, stand| {
        let answer = match session.execute(COMMAND, &params) {
            Ok(answer) => answer,
            Err(e) => return Some(plain(&e)),
        };
        // What was selected in the open letter is gone.
        if let Front::Tab(id) = stand.front
            && let Some(tab) = desk.tab_mut(id)
        {
            tab.selection = Default::default();
        }
        match answer.get("skipped").and_then(Value::as_array).map_or(0, Vec::len) {
            0 => None,
            1 => Some("1 glyph is locked and stays as it is".to_owned()),
            count => Some(format!("{count} glyphs are locked and stay as they are")),
        }
    });
}
