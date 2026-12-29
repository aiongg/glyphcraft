//! A chosen pair stands in a line of its own below the line one works in, so that what one wrote stays as it is. The next
//! one takes its place there.

use glyphcraft_kit::state::{Caret, Front, Place, Tab};
use glyphcraft_kit::{Cx, Tool};

/// Shows the glyphs `names` side by side, with the cursor before the one at `cursor`. Nothing in the Glyphs view.
pub fn show(cx: &Cx<'_>, names: Vec<String>, cursor: usize) {
    if cx.tab().is_none() {
        return;
    }
    cx.desk(move |desk, stand| {
        let Front::Tab(id) = stand.front else { return };
        let Some(tab) = desk.tab_mut(id) else { return };
        put(tab, names, cursor, stand.tool == Tool::Text);
    });
}

fn put(tab: &mut Tab, names: Vec<String>, cursor: usize, typing: bool) {
    let Some(line) = tab.as_one(|tab| {
        let line = tab.show_apart(names)?;
        tab.set_caret(Caret { line, at: cursor });
        Some(line)
    }) else {
        return;
    };
    tab.selection.clear();
    tab.open_at(Place { line, letter: cursor });
    tab.set_caret(Caret { line, at: cursor });
    if typing {
        tab.leave_text();
    }
}
