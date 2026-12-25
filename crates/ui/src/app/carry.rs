//! What the window remembers of a font goes along when the font changes.
//!
//! The engine tells of each change once ([`FontChange`]), whoever made it: a command, undo, a script, a file read again. For
//! each of them [`follow`] brings in line what is picked, open or remembered by a name or a place in a list, in the font it is
//! of, whether that one is in front or not. What is kept by an id needs nothing: it is looked up where it is read
//! ([`crate::shell::picked`]). Another font that comes to the front is no change of a font (`shell::tabs::follow_document`).
//!
//! - Glyphs and kerning groups that got another name keep their picks ([`Names`]).
//! - An entry of a list without ids is followed by [`crate::shell::picked::row_after`]. One that can't be told for certain is not
//!   picked any more: the next Delete would take another one.
//! - While a change is open, each preview is worked out from what was picked at its beginning ([`Following`]).
//!
//! What is kept by the number of a row of a font, and where it is carried:
//!
//! | What | Where |
//! |---|---|
//! | The colors of the panel Palettes | `places::edit::panels::palettes` |
//! | The stem or number that gets another name in Properties | `places::properties` |
//! | The rows of Font Info, and texts refused in them | `shell::font_info`, `panels::font_info::param_value` |
//! | The selected TrueType instructions | `shell::tabs::picks` |
//! | The row and the sheet of the editor of TrueType zones and stems | `dialogs::tt::zones` |
//!
//! Nodes, shapes, guides and hints in the drawing have the record of the undo steps (`glyphcraft_editing::past`).

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_engine::font_changes::{ChangeKind, FontChange};
use glyphcraft_engine::model::{Font, Glyph};

use super::GlyphCraftApp;
use crate::shell::kerning_window::{row_id, split_id};

/// Brings what the window remembers in line with every change of a font since the last call.
pub(crate) fn follow(app: &mut GlyphCraftApp) {
    for change in app.session.take_font_changes() {
        crate::shell::tabs::upkeep::carry(app, &change);
        match &mut app.places {
            Some(places) => places.carry(&change),
            // The places are being drawn: they read what waits before their next pass.
            None if app.catalog.in_places() => app.for_places.push(change),
            None => {}
        }
    }
}

/// The names that a change of a font gave or took.
pub(crate) struct Names<'a> {
    change: &'a FontChange,
    renamed: HashMap<&'a str, &'a str>,
    gone: HashSet<&'a str>,
    groups: OnceCell<[Groups<'a>; 2]>,
}

/// The new names of the kerning groups of one side.
type Groups<'a> = HashMap<&'a str, &'a str>;

impl<'a> Names<'a> {
    /// `None` when no glyph changed. A preview takes and gives no names: they follow when it stays.
    pub(crate) fn of(change: &'a FontChange) -> Option<Names<'a>> {
        let (old, new) = (change.before.glyphs.as_arcs(), change.after.glyphs.as_arcs());
        if matches!(change.kind, ChangeKind::Preview | ChangeKind::Cancel) || std::ptr::eq(old, new) {
            return None;
        }
        let renamed: HashMap<&str, &str> = change.renames.iter().filter(|r| r.from != r.to).map(|r| (r.from.as_str(), r.to.as_str())).collect();
        let gone = old.iter().enumerate().filter(|(at, glyph)| {
            // Most glyphs keep their place, which saves looking them up.
            let kept = new.get(*at).is_some_and(|now| now.name == glyph.name) || change.after.glyph(&glyph.name).is_some();
            !kept && !renamed.contains_key(glyph.name.as_str())
        });
        let gone = gone.map(|(_, glyph)| glyph.name.as_str()).collect();
        Some(Names { change, renamed, gone, groups: OnceCell::new() })
    }

    /// Whether every glyph is there under the name it had.
    pub(crate) fn same_glyphs(&self) -> bool {
        self.renamed.is_empty() && self.gone.is_empty()
    }

    pub(crate) fn new_name(&self, glyph: &str) -> Option<&'a str> {
        self.renamed.get(glyph).copied()
    }

    /// Whether the glyph was removed. A name the font did not have before is not gone.
    pub(crate) fn is_gone(&self, glyph: &str) -> bool {
        self.gone.contains(glyph)
    }

    pub(crate) fn glyph(&self, name: &mut String) {
        if let Some(new) = self.new_name(name) {
            *name = new.to_string();
        }
    }

    /// The keys of `map` that name glyphs. All at once: two glyphs can have exchanged their names.
    pub(crate) fn keys<V>(&self, map: &mut BTreeMap<String, V>) {
        if map.keys().any(|key| self.renamed.contains_key(key.as_str())) {
            *map = std::mem::take(map)
                .into_iter()
                .map(|(mut key, value)| {
                    self.glyph(&mut key);
                    (key, value)
                })
                .collect();
        }
    }

    /// The new name of the kerning group `name`: of the glyphs that are left in a pair, or `right`. A font has no list of its
    /// groups. One has another name when all its glyphs are in one other group that was not there before.
    pub(crate) fn new_group(&self, right: bool, name: &str) -> Option<&'a str> {
        let groups = self.groups.get_or_init(|| [false, true].map(|right| self.renamed_groups(right)));
        groups.get(usize::from(right))?.get(name).copied()
    }

    fn renamed_groups(&self, right: bool) -> Groups<'a> {
        let of = |glyph: &'a Glyph| {
            let groups = &glyph.kern_groups;
            // A pair's left glyph is in it with its right side.
            if right { groups.left.as_deref() } else { groups.right.as_deref() }
        };
        let all = |font: &'a Font| font.glyphs.iter().filter_map(|glyph| of(glyph)).collect::<HashSet<&str>>();
        let (before, after) = (&self.change.before, &self.change.after);
        let (had, has) = (all(before), all(after));
        let mut to: HashMap<&str, Option<&str>> = HashMap::new();
        for glyph in before.glyphs.iter() {
            let Some(group) = of(glyph).filter(|group| !has.contains(group)) else { continue };
            let name = self.new_name(&glyph.name).unwrap_or(&glyph.name);
            let Some(now) = after.glyph(name) else { continue };
            let now = of(now).filter(|now| !had.contains(now));
            to.entry(group).and_modify(|to| *to = to.filter(|to| Some(*to) == now)).or_insert(now);
        }
        to.into_iter().filter_map(|(group, to)| Some((group, to?))).collect()
    }

    /// The row `id` of the kerning lists ([`row_id`]) with its glyphs and groups as they are called now.
    pub(crate) fn pair(&self, id: &mut String) {
        let (left, right) = split_id(id);
        // As commands spell a side: `A`, or `@X` for a group.
        let side = |is_right: bool, side: &str| match side.strip_prefix('@') {
            Some(group) => self.new_group(is_right, group).map(|new| format!("@{new}")),
            None => self.new_name(side).map(str::to_string),
        };
        let (new_left, new_right) = (side(false, left), side(true, right));
        if new_left.is_some() || new_right.is_some() {
            *id = row_id(new_left.as_deref().unwrap_or(left), new_right.as_deref().unwrap_or(right));
        }
    }
}

/// Something remembered by rows, over the changes of its font.
///
/// While a change is open, each preview is worked out from what was remembered at its beginning, so that a row one preview does not
/// have is there again in the next. What the person picks meanwhile stands in its place.
#[derive(Clone, Debug)]
pub(crate) struct Following<T> {
    /// What it was at the beginning of the open change, and what the last preview made of it.
    open: Option<(T, T)>,
}

impl<T> Default for Following<T> {
    fn default() -> Self {
        Following { open: None }
    }
}

impl<T: Clone + PartialEq> Following<T> {
    /// Brings `now` in line with `change`. `go` gives what becomes of it from [`FontChange::before`] to [`FontChange::after`].
    pub(crate) fn carry(&mut self, now: &mut T, change: &FontChange, go: impl FnOnce(&T) -> T) {
        let open = self.open.take();
        let start = open.filter(|(_, given)| given == now).map(|(start, _)| start);
        match change.kind {
            ChangeKind::Edit | ChangeKind::Undo | ChangeKind::Redo => *now = go(now),
            ChangeKind::Commit => *now = go(start.as_ref().unwrap_or(now)),
            ChangeKind::Cancel => {
                if let Some(start) = start {
                    *now = start;
                }
            }
            ChangeKind::Preview => {
                let start = start.unwrap_or_else(|| now.clone());
                *now = go(&start);
                self.open = Some((start, now.clone()));
            }
        }
    }
}

/// `rows` of a list that was `old` and is `new`. A row that is gone, or can't be told, is left out.
pub(crate) fn rows_after<T: PartialEq, R: Copy + Into<usize> + TryFrom<usize>, C: FromIterator<R>>(
    rows: impl IntoIterator<Item = R>,
    change: &FontChange,
    old: &[T],
    new: &[T],
) -> C {
    rows.into_iter().filter_map(|row| row_in(change, old, new, row.into()).and_then(|row| R::try_from(row).ok())).collect()
}

/// Where the row `row` of a list stands that was `old` before `change` and is `new` after it.
pub(crate) fn row_in<T: PartialEq>(change: &FontChange, old: &[T], new: &[T], row: usize) -> Option<usize> {
    crate::shell::picked::row_after(old, new, row, change.steps.len() <= 1)
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
