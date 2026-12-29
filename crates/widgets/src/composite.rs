//! Building letters of their parts, for the row *Create Composite* and the question it may ask first.

use glyphcraft_kit::{Cx, Front, Value, plain};

pub const COMMAND: &str = "glyph.createComposite";
/// How many letters that couldn't be built are named.
const NAMED: usize = 6;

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
        let list = |key: &str| answer.get(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
        let mut said = match list("skipped").len() {
            0 => Vec::new(),
            1 => vec!["1 glyph is locked and stays as it is".to_owned()],
            count => vec![format!("{count} glyphs are locked and stay as they are")],
        };
        match list("kept").len() {
            0 => {}
            1 => said.push("1 drawn or reviewed character is unchanged".to_owned()),
            count => said.push(format!("{count} drawn or reviewed characters are unchanged")),
        }
        let left: Vec<&str> = list("notComposed").iter().filter_map(|one| one.get("glyph").and_then(Value::as_str)).collect();
        if !left.is_empty() {
            let more = left.len().saturating_sub(NAMED);
            let names = left.iter().take(NAMED).copied().collect::<Vec<_>>().join(", ");
            said.push(if more == 0 { format!("Not built: {names}") } else { format!("Not built: {names} and {more} more") });
        }
        Some(said.join(". ")).filter(|said| !said.is_empty())
    });
}
