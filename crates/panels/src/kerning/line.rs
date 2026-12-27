//! A chosen pair stands in the line one works in. The next one takes its place, so that going through the list doesn't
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
    names: [String; 2],
}

/// The place of the pair a list has put into the line.
#[derive(Clone, Default)]
pub struct InLine(Rc<RefCell<Option<Put>>>);

impl InLine {
    /// Shows the glyphs `names` side by side in the line, with the cursor between them. Nothing in the Glyphs view.
    pub fn show(&self, cx: &Cx<'_>, names: [String; 2]) {
        if cx.tab().is_none() {
            return;
        }
        let cell = Rc::clone(&self.0);
        cx.desk(move |desk, stand| {
            let Front::Tab(id) = stand.front else { return };
            let Some(tab) = desk.tab_mut(id) else { return };
            let before = cell.borrow_mut().take();
            *cell.borrow_mut() = put(tab, id, before, names);
        });
    }
}

/// Gives the place to remember, `None` when the line had the pair already and nothing was put there.
fn put(tab: &mut Tab, id: TabId, before: Option<Put>, names: [String; 2]) -> Option<Put> {
    let line = tab.line_now();
    let letters = &tab.lines().get(line)?.letters;
    let holds = |at: usize, pair: &[String; 2]| letters.get(at..at.saturating_add(2)) == Some(&pair[..]);
    // The pair shown before gives its place, where it is still there.
    let old = before.filter(|old| old.tab == id && old.line == line && holds(old.at, &old.names)).map(|old| old.at);
    let there = (0..letters.len()).find(|at| holds(*at, &names));
    let open = tab.open_place().filter(|open| open.line == line).map(|open| open.letter.saturating_add(1));
    let cursor = Some(tab.caret()).filter(|caret| caret.line == line).map(|caret| caret.at);
    let end = letters.len();
    let (at, ours) = match (old, there) {
        (Some(at), _) => (at, true),
        (None, Some(at)) => (at, false),
        (None, None) => (open.or(cursor).unwrap_or(end).min(end), true),
    };
    if ours {
        tab.as_one(|tab| {
            let row = tab.line_mut(line)?;
            let pair = names.clone();
            if old.is_some() {
                for (slot, name) in row.letters.iter_mut().skip(at).zip(pair) {
                    *slot = name;
                }
            } else {
                let after = row.letters.split_off(at.min(row.letters.len()));
                row.letters.extend(pair);
                row.letters.extend(after);
            }
            tab.selection.clear();
            Some(())
        })?;
    }
    let second = at.saturating_add(1);
    tab.open_at(Place { line, letter: second });
    tab.set_caret(Caret { line, at: second });
    ours.then_some(Put { tab: id, line, at, names })
}
