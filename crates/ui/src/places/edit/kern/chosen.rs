//! Which rows of a list are chosen, and whether the list has the keyboard: one row by a press or an arrow, more with Cmd
//! and Shift.

use std::collections::HashSet;
use std::hash::Hash;
use std::rc::Rc;

use craft::keymap::{Chord, Key, Mods};
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::runtime::keys;
use egui::{EventFilter, Id, Modifiers, Rect, Response, Role, Sense, Ui, WidgetInfo};

use crate::places::kit;

/// Delete in every weight. Elsewhere these keys delete points of an outline, so what has the keyboard claims them.
pub const EVERYWHERE: &[Chord] = &[Chord::new(Mods::ALT, Key::Delete), Chord::new(Mods::ALT, Key::Backspace)];

/// How long the note counts that the list has the keyboard, in seconds: the list may show in a window of its own, and stops
/// showing without a word.
const FRESH: f64 = 0.5;

/// The chosen rows of a list of `T`.
pub struct Chosen<T> {
    set: HashSet<T>,
    /// The row the arrows go on from, and the one Shift counts from.
    lead: Option<T>,
    anchor: Option<T>,
    /// Where the lead stood when it was last found, for when its row is gone.
    at: usize,
    /// Goes up with every change of the set.
    version: u64,
    kept: Option<Kept<T>>,
    /// Bring the lead into view.
    pub reveal: bool,
}

/// The chosen rows in the order of a list, and what that was made from.
struct Kept<T> {
    list: Rc<Vec<T>>,
    version: u64,
    rows: Rc<Vec<T>>,
}

impl<T> Default for Chosen<T> {
    fn default() -> Self {
        Chosen { set: HashSet::new(), lead: None, anchor: None, at: 0, version: 0, kept: None, reveal: false }
    }
}

impl<T: Clone + Eq + Hash> Chosen<T> {
    pub fn has(&self, row: &T) -> bool {
        self.set.contains(row)
    }

    pub fn lead(&self) -> Option<&T> {
        self.lead.as_ref()
    }

    /// Whether more than one row was chosen. Some of them may no longer be in the list.
    pub fn several(&self) -> bool {
        self.set.len() > 1
    }

    /// This row alone.
    pub fn only(&mut self, row: &T) {
        self.set.clear();
        self.set.insert(row.clone());
        self.lead = Some(row.clone());
        self.anchor = Some(row.clone());
        self.version += 1;
    }

    pub fn clear(&mut self) {
        self.set.clear();
        self.lead = None;
        self.anchor = None;
        self.version += 1;
    }

    pub fn all(&mut self, list: &[T]) {
        self.set = list.iter().cloned().collect();
        self.version += 1;
    }

    /// A press on `row`: with Cmd it comes or goes, with Shift the rows from the anchor on are chosen. `true` when the row
    /// is chosen alone.
    pub fn press(&mut self, list: &[T], row: &T, mods: Modifiers) -> bool {
        if mods.shift {
            self.reach(list, row);
        } else if mods.command {
            if !self.set.remove(row) {
                self.set.insert(row.clone());
            }
            self.lead = Some(row.clone());
            self.anchor = Some(row.clone());
            self.version += 1;
        } else {
            self.only(row);
            return true;
        }
        false
    }

    /// The rows from the anchor to `row`.
    fn reach(&mut self, list: &[T], row: &T) {
        let place = |of: &T| list.iter().position(|r| r == of);
        let Some(to) = place(row) else { return };
        let from = self.anchor.as_ref().and_then(place).unwrap_or(to);
        let (low, high) = (from.min(to), from.max(to));
        self.set = list.iter().skip(low).take(high - low + 1).cloned().collect();
        if self.anchor.is_none() {
            self.anchor = Some(row.clone());
        }
        self.lead = Some(row.clone());
        self.at = to;
        self.version += 1;
    }

    /// Goes `by` rows on; with `extend` the rows on the way are chosen too. The row it comes to.
    pub fn step(&mut self, list: &[T], by: isize, extend: bool) -> Option<T> {
        let last = list.len().checked_sub(1)?;
        let now = self.lead.as_ref().and_then(|lead| list.iter().position(|r| r == lead));
        let to = match now {
            Some(now) => now.saturating_add_signed(by).min(last),
            // The row that was there is gone: the one in its place.
            None => self.at.min(last),
        };
        let row = list.get(to)?.clone();
        if extend {
            self.reach(list, &row);
        } else {
            self.only(&row);
        }
        self.at = to;
        self.reveal = true;
        Some(row)
    }

    /// The chosen rows in the order of `list`.
    pub fn rows(&mut self, list: &Rc<Vec<T>>) -> Rc<Vec<T>> {
        if let Some(kept) = &self.kept
            && kept.version == self.version
            && Rc::ptr_eq(&kept.list, list)
        {
            return Rc::clone(&kept.rows);
        }
        let rows = Rc::new(list.iter().filter(|row| self.set.contains(*row)).cloned().collect::<Vec<T>>());
        if let Some(at) = self.lead.as_ref().and_then(|lead| list.iter().position(|r| r == lead)) {
            self.at = at;
        }
        self.kept = Some(Kept { list: Rc::clone(list), version: self.version, rows: Rc::clone(&rows) });
        rows
    }
}

/// The keyboard of a list of egui rows: the list as a whole has it, its rows do not.
#[derive(Default)]
pub struct Keys {
    /// When the list last had it, in seconds.
    seen: Option<f64>,
    /// In how many more passes the list asks for it. A field that ends with Enter gives it to the canvas in the same pass.
    ask: u8,
    leave: bool,
}

impl Keys {
    /// Asks for the keyboard, over what else asks in this pass.
    pub fn take(&mut self) {
        self.ask = 2;
        self.leave = false;
    }

    /// Gives the keyboard back.
    pub fn leave(&mut self) {
        self.ask = 0;
        self.leave = true;
        self.seen = None;
    }

    /// Whether the keys that come now are the list's.
    pub fn here(&self, now: f64) -> bool {
        self.seen.is_some_and(|at| now - at < FRESH)
    }

    /// Whether Delete was pressed with Alt while the list had the keyboard.
    pub fn everywhere(ui: &Ui, id: Id) -> bool {
        keys::take_first_claimed(ui.ctx(), id, EVERYWHERE).is_some()
    }

    /// The list as a widget over `rect`, `now` seconds after the window opened; draw its rows after it.
    pub fn widget(&mut self, ui: &Ui, rect: Rect, id: Id, name: &str, now: f64) -> Response {
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::ListBox, true, name));
        if std::mem::take(&mut self.leave) {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        if self.ask > 0 {
            self.ask -= 1;
            let _ = focus::request(ui.ctx(), FocusTarget::Id(id));
            ui.ctx().request_repaint();
        }
        let has = ui.memory(|m| m.has_focus(id));
        if has {
            let arrows = EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: true };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
            kit::keep_keys(ui.ctx(), id);
            for chord in EVERYWHERE {
                keys::claim(ui.ctx(), id, *chord);
            }
        }
        self.seen = has.then_some(now);
        response
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use std::rc::Rc;

    use egui::Modifiers;

    use super::Chosen;

    #[test]
    fn shift_counts_from_the_row_pressed_before_it_and_cmd_adds_and_takes_out() {
        let list = Rc::new((0..10).collect::<Vec<i32>>());
        let mut chosen = Chosen::default();
        assert!(chosen.press(&list, &4, Modifiers::NONE));
        assert!(!chosen.press(&list, &6, Modifiers::SHIFT));
        assert_eq!(*chosen.rows(&list), [4, 5, 6]);
        chosen.press(&list, &2, Modifiers::SHIFT);
        assert_eq!(*chosen.rows(&list), [2, 3, 4], "from the same row, the other way");
        chosen.press(&list, &9, Modifiers::COMMAND);
        chosen.press(&list, &3, Modifiers::COMMAND);
        assert_eq!(*chosen.rows(&list), [2, 4, 9]);
        assert_eq!(chosen.step(&list, 1, false), Some(4), "on from the row pressed last");
        assert_eq!(chosen.step(&list, 1, true), Some(5));
        assert_eq!(*chosen.rows(&list), [4, 5]);
    }

    #[test]
    fn after_the_chosen_row_is_gone_the_arrows_go_on_in_its_place() {
        let list = Rc::new(vec!["a", "b", "c", "d"]);
        let mut chosen = Chosen::default();
        chosen.only(&"c");
        assert_eq!(chosen.rows(&list).len(), 1);
        let left = Rc::new(vec!["a", "b", "d"]);
        assert!(chosen.rows(&left).is_empty());
        assert_eq!(chosen.step(&left, 1, false), Some("d"));
        assert_eq!(chosen.step(&Vec::new(), 1, false), None);
    }
}
