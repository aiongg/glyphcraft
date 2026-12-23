//! The mixed mark on a menu entry: a dash in the mark column, for a switch that is on for some of the items a menu
//! acts on and off for the others (a tag that some of the selected glyphs carry).
//!
//! Meant for craft-ui-contract, `src/contract/entry.rs`: a `Mixed` state beside `checked`, from
//! `craft_behavior::Mixed`. `MenuItem` draws the dash and reports the mixed state (`MenuItem::mixed`), but `Entry` cannot
//! ask for it, so this stand-in wraps an `Entry` in [`MarkedEntry`] and shows a mixed one as a `MenuItem` of its own.

use craft::ui::contract::{Entry, Props as _, Show as _, TooltipSpec};
use craft::ui::menu::{MenuItem, entry_rows as craft_entry_rows};
use egui::Ui;

use super::danger_icon;

/// The mark a menu entry carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EntryMark {
    /// No mark.
    #[default]
    Unchecked,
    /// A check mark.
    Checked,
    /// A dash: on for some of what the menu acts on, off for the rest.
    Mixed,
}

impl EntryMark {
    /// The mark of a switch that is on for `on` of `total` items: none when none is on, the check when all are, the
    /// dash between.
    pub fn of_count(on: usize, total: usize) -> EntryMark {
        match on {
            0 => EntryMark::Unchecked,
            n if n >= total => EntryMark::Checked,
            _ => EntryMark::Mixed,
        }
    }
}

/// An entry with its mark.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkedEntry<T> {
    entry: Entry<T>,
    mark: EntryMark,
    danger: bool,
}

impl<T> MarkedEntry<T> {
    /// `entry` with the mark its checked state gives it.
    pub fn new(entry: Entry<T>) -> Self {
        let mark = if entry.is_checked() { EntryMark::Checked } else { EntryMark::Unchecked };
        MarkedEntry { entry, mark, danger: false }
    }

    /// The entry carries `mark`.
    #[must_use]
    pub fn mark(mut self, mark: EntryMark) -> Self {
        self.entry = self.entry.checked(mark == EntryMark::Checked);
        self.mark = mark;
        self
    }

    /// The entry's command destroys something: the row shows the danger tone ([`super::danger_icon`]).
    #[must_use]
    pub fn danger(mut self, on: bool) -> Self {
        self.danger = on;
        self
    }

    /// Whether the row shows the danger tone.
    pub fn is_danger(&self) -> bool {
        self.danger
    }

    /// The entry it wraps.
    pub fn entry(&self) -> &Entry<T> {
        &self.entry
    }

    /// The mark it carries.
    pub fn marked(&self) -> EntryMark {
        self.mark
    }

    /// The value it reports when picked; `None` for a separator or a heading.
    pub fn value(&self) -> Option<&T> {
        self.entry.value()
    }
}

impl<T> From<Entry<T>> for MarkedEntry<T> {
    fn from(entry: Entry<T>) -> Self {
        MarkedEntry::new(entry)
    }
}

/// [`craft::ui::menu::entry_rows`] over marked entries: one row per entry, a caption for a heading, a rule for a
/// separator; a checked entry carries the check, a mixed one the dash, and a danger one the danger tone. Returns the
/// index of the entry that ran.
pub fn entry_rows<T>(ui: &mut Ui, entries: &[MarkedEntry<T>]) -> Option<usize> {
    let mut ran = None;
    for (at, marked) in entries.iter().enumerate() {
        let picked = if (marked.mark == EntryMark::Mixed || marked.danger) && marked.entry.is_item() {
            marked_row(ui, marked)
        } else {
            craft_entry_rows(ui, std::slice::from_ref(&marked.entry)).is_some()
        };
        if picked {
            ran = Some(at);
        }
    }
    ran
}

/// Shows a mixed or danger entry as a row of its own, with its mark or the danger icon, and returns whether it ran.
fn marked_row<T>(ui: &mut Ui, marked: &MarkedEntry<T>) -> bool {
    let entry = &marked.entry;
    let mut row = MenuItem::new(entry.label().clone()).enabled(entry.is_enabled());
    row = match marked.mark {
        EntryMark::Mixed => row.mixed(),
        EntryMark::Checked => row.check(true),
        EntryMark::Unchecked => row,
    };
    if marked.danger {
        row = row.icon(danger_icon(ui, entry.is_enabled(), entry.icon_spec()));
    } else if let Some(icon) = entry.icon_spec() {
        row = row.icon(icon.clone());
    }
    if let Some(reason) = entry.why_disabled() {
        row = row.description(reason.as_str()).tooltip(TooltipSpec::new(reason.clone()).disabled_text(reason.clone()));
    }
    row.show(ui).ran
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::behavior::Mixed;
    use craft::ui::contract::overlay::Anchor;
    use craft::ui::contract::{Bind, Entry, ShowContainer as _};
    use craft::ui::menu::Menu;
    use craft::ui::testing::Fixture;
    use egui::pos2;

    use super::*;

    #[test]
    fn counts_give_the_mark() {
        assert_eq!(EntryMark::of_count(0, 3), EntryMark::Unchecked);
        assert_eq!(EntryMark::of_count(2, 3), EntryMark::Mixed);
        assert_eq!(EntryMark::of_count(3, 3), EntryMark::Checked);
        assert_eq!(EntryMark::of_count(0, 0), EntryMark::Unchecked);
    }

    /// In an open menu the mixed entry reads as mixed to assistive technology, and picking it reports its index.
    #[test]
    fn a_mixed_entry_reads_as_mixed_and_runs() {
        let picked = Rc::new(RefCell::new(None));
        let seen = Rc::clone(&picked);
        let mut fixture = Fixture::new(move |ui| {
            let mut open = true;
            let opener = ui.response();
            let entries = [
                MarkedEntry::new(Entry::new("all", "Exports").checked(true)),
                MarkedEntry::new(Entry::new("some", "Tag Some")).mark(EntryMark::Mixed),
                MarkedEntry::new(Entry::new("none", "Tag None")),
            ];
            let shown = Menu::context("Glyph Menu", &opener)
                .anchor(Anchor::Point(pos2(20.0, 20.0)))
                .open(Bind::bound(&mut open))
                .show(ui, |ui, _| entry_rows(ui, &entries));
            if let Some(at) = shown.inner.flatten() {
                *seen.borrow_mut() = entries.get(at).and_then(MarkedEntry::value).copied();
            }
        });
        fixture.settle();
        let row = fixture.by_label("Tag Some").expect("the mixed row");
        assert_eq!(fixture.tree().toggled_of(row.node), Some(Mixed::Mixed));
        fixture.click(&row).settle();
        assert_eq!(*picked.borrow(), Some("some"));
    }
}
