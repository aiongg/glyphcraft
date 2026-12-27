//! The dialogs about shapes (23.1).

pub mod assign;
pub mod at_export;
pub mod filter;
pub mod reorder;
pub mod scope;
pub mod size;

use glyphcraft_kit::Cx;
use glyphcraft_widgets::acting;

/// How many letters are named in a sentence.
const NAMED: usize = 6;

/// The selected glyphs of the Glyphs view, else the open letter, else the one after the text cursor.
pub fn letters(cx: &Cx<'_>) -> Vec<String> {
    let targets = acting::targets(cx);
    if !targets.is_empty() {
        return targets;
    }
    let after = || {
        let tab = cx.tab()?;
        let caret = tab.caret();
        let name = tab.lines().get(caret.line)?.letters.get(caret.at)?;
        cx.font()?.glyph(name).map(|glyph| glyph.name.to_string())
    };
    after().into_iter().collect()
}

/// The names in a sentence: `a, b and 4 more`.
fn listed(names: &[String]) -> String {
    let shown = names.get(..names.len().min(NAMED)).unwrap_or(names);
    match (names.len() - shown.len(), shown.split_last()) {
        (0, Some((last, []))) => last.clone(),
        (0, Some((last, others))) => format!("{} and {last}", others.join(", ")),
        (more, _) => format!("{} and {more} more", shown.join(", ")),
    }
}
