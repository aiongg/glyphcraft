//! A chosen pair, with the letters of its context, stands in the line one works in. The next one takes its place, so that going through the list doesn't
//! make the line longer and longer.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::Cx;
use glyphcraft_kit::state::{Caret, Front, Place, Tab, TabId};

/// Where the pair shown last was put.
#[derive(Clone)]
struct Put {
    tab: TabId,
    line: usize,
    at: usize,
    names: Vec<String>,
}

/// The place of the pair a list has put into the line.
#[derive(Clone, Default)]
pub struct InLine(Rc<RefCell<Option<Put>>>);

impl InLine {
    /// Shows the glyphs `names` side by side in the line, with the cursor between them. Nothing in the Glyphs view.
    pub fn show(&self, cx: &Cx<'_>, names: [String; 2]) {
        self.show_all(cx, names.into(), 1);
    }

    /// Shows the glyphs `names` side by side in the line, with the cursor before the one at `cursor`.
    pub fn show_all(&self, cx: &Cx<'_>, names: Vec<String>, cursor: usize) {
        if cx.tab().is_none() || cursor >= names.len() {
            return;
        }
        let cell = Rc::clone(&self.0);
        cx.desk(move |desk, stand| {
            let Front::Tab(id) = stand.front else { return };
            let Some(tab) = desk.tab_mut(id) else { return };
            let before = cell.borrow_mut().take();
            *cell.borrow_mut() = put(tab, id, before, names, cursor);
        });
    }
}

/// Gives the place to remember, `None` when the line had the pair already and nothing was put there.
fn put(tab: &mut Tab, id: TabId, before: Option<Put>, names: Vec<String>, cursor: usize) -> Option<Put> {
    let line = tab.line_now();
    let letters = &tab.lines().get(line)?.letters;
    let holds = |at: usize, names: &[String]| letters.get(at..at.saturating_add(names.len())) == Some(names);
    // The pair shown before gives its place, where it is still there.
    let old = before.filter(|old| old.tab == id && old.line == line && holds(old.at, &old.names)).map(|old| (old.at, old.names.len()));
    let there = (0..letters.len()).find(|at| holds(*at, &names));
    let open = tab.open_place().filter(|open| open.line == line).map(|open| open.letter.saturating_add(1));
    let caret = Some(tab.caret()).filter(|caret| caret.line == line).map(|caret| caret.at);
    let end = letters.len();
    let (at, ours) = match (old, there) {
        (Some((at, _)), _) => (at, true),
        (None, Some(at)) => (at, false),
        (None, None) => (open.or(caret).unwrap_or(end).min(end), true),
    };
    if ours {
        tab.as_one(|tab| {
            let row = tab.line_mut(line)?;
            let mut after = row.letters.split_off(at.min(row.letters.len()));
            if let Some((_, long)) = old {
                after.drain(..long.min(after.len()));
            }
            row.letters.extend(names.iter().cloned());
            row.letters.extend(after);
            tab.selection.clear();
            Some(())
        })?;
    }
    let second = at.saturating_add(cursor);
    tab.open_at(Place { line, letter: second });
    tab.set_caret(Caret { line, at: second });
    ours.then_some(Put { tab: id, line, at, names })
}
