//! What the window remembers of a font goes along when the font changes.
//!
//! The engine tells of each change once ([`FontChange`]), whoever made it: a command, undo, a script, a file read again. For
//! each of them [`follow`] brings in line what is picked, open or remembered by a name or a place in a list, in the font it is
//! of, whether that one is in front or not: first of all the state of the window ([`super::window_state`]). Only the places
//! themselves keep nothing of a font that is not in front. What is kept by an id needs nothing: it is looked up where it is read
//! ([`crate::shell::picked`]). Another font that comes to the front is no change of a font (`shell::tabs::follow_document`).
//!
//! - Glyphs and kerning groups that got another name keep their picks ([`Names`]).
//! - An entry of a list without ids is followed by [`crate::shell::picked::row_after`]. One that can't be told for certain is not
//!   picked any more: the next Delete would take another one.
//! - A preview moves no rows and gives no names: they follow once, when the change is kept, from the font it began with. What
//!   stands on the axes goes along with each preview, from where it stood at the beginning ([`Place::carry`]).
//!
//! What is kept by the number of a row of a font, and where it is carried:
//!
//! | What | Where |
//! |---|---|
//! | The colors of the panel Palettes | `places::edit::panels::palettes` |
//! | The stem or number that gets another name in Properties | `places::properties` |
//! | The rows of Font Info, texts refused in them, and where its open dialogs write to | `shell::font_info_rows` |
//! | The selected TrueType instructions | `shell::tabs::picks` |
//! | The row and the sheet of the editor of TrueType zones and stems | `dialogs::tt::zones` |
//! | The instances ticked in Generate Instances | `dialogs::interp::fonts` |
//! | The metric or stem a dialog is open for | `dialogs::interp::masters` |
//! | The column selected in the Space Center | `shell::tabs::upkeep` |
//! | The instances selected in the panel Project, of which the engine tells no changes | `shell::project` |
//!
//! Nodes, shapes, guides and hints that are selected in the drawing go along in the state of the window, by their ids. What was
//! selected before a step that is undone the record of the undo steps has (`glyphcraft_editing::past`).
//!
//! [`Place::carry`]: crate::places::Place::carry

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_engine::font_changes::{ChangeKind, FontChange};
use glyphcraft_engine::model::{Font, Glyph};

use super::GlyphCraftApp;
use crate::canvas::tools::apply;
use crate::shell::kerning_window::{row_id, split_id};
use crate::shell::tabs::{Was, upkeep};

/// Brings what the window remembers in line with every change of a font since the last call.
pub(crate) fn follow(app: &mut GlyphCraftApp) {
    // The session can be another one than the window began with.
    app.session.report_font_changes();
    crate::shell::project::follow(app);
    let new = super::window_state::meet(app);
    let mut changes = std::mem::take(&mut app.for_places);
    let mut was = Was::of(&app.view);
    for change in app.session.take_font_changes() {
        tell(app, &change, new.contains(&change.document));
        was.follow(&app.view, &change);
        crate::shell::font_info_rows::carry(app, &change);
        app.tt.carry(&change);
        crate::dialogs::interp::fonts::carry(app, &change);
        crate::dialogs::interp::masters::carry(app, &change);
        changes.push(change);
    }
    apply::moved(app, &was);
    match app.places.take() {
        Some(mut places) => {
            changes.iter().for_each(|change| places.carry(app, change));
            app.places = Some(places);
        }
        // The places are being drawn: they take what waits when they read the font next.
        None if app.catalog.in_places() => app.for_places = changes,
        None => {}
    }
}

/// The state of the window, and what is remembered beside the tabs in it, hear of `change`. `met`: the state has the font as it is
/// after it.
fn tell(app: &mut GlyphCraftApp, change: &FontChange, met: bool) {
    let names = Names::of(change);
    let column = names.as_ref().and_then(|_| upkeep::column(&app.view, change));
    if !met {
        super::window_state::changed(app, change);
    }
    upkeep::carry(app, change, names.as_ref(), column);
}

/// What names no glyph.
pub(crate) const NO_GLYPH: &str = "";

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
        if !moves_rows(change) || std::ptr::eq(old, new) {
            return None;
        }
        let mut renamed: HashMap<&str, &str> = change.renames.iter().filter(|r| r.from != r.to).map(|r| (r.from.as_str(), r.to.as_str())).collect();
        let gone = old.iter().enumerate().filter(|(at, glyph)| {
            // Most glyphs keep their place, which saves looking them up.
            let kept = new.get(*at).is_some_and(|now| now.name == glyph.name) || change.after.glyph(&glyph.name).is_some();
            !kept && !renamed.contains_key(glyph.name.as_str())
        });
        let mut gone: HashSet<&str> = gone.map(|(_, glyph)| glyph.name.as_str()).collect();
        // Another glyph has the name of a removed one now. What named that must not come to name the other.
        let taken = renamed.values().copied().filter(|name| !renamed.contains_key(name) && change.before.glyph(name).is_some());
        let taken: Vec<&str> = taken.collect();
        gone.extend(&taken);
        renamed.extend(taken.into_iter().map(|name| (name, NO_GLYPH)));
        Some(Names { change, renamed, gone, groups: OnceCell::new() })
    }

    /// Whether every glyph is there under the name it had.
    pub(crate) fn same_glyphs(&self) -> bool {
        self.renamed.is_empty() && self.gone.is_empty()
    }

    /// [`NO_GLYPH`] for a removed glyph whose name another one took.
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

    /// The names of a list. One that means no glyph any more leaves it.
    pub(crate) fn list(&self, list: &mut Vec<String>) {
        list.iter_mut().for_each(|name| self.glyph(name));
        list.retain(|name| name != NO_GLYPH);
    }

    pub(crate) fn one(&self, name: &mut Option<String>) {
        name.iter_mut().for_each(|name| self.glyph(name));
        name.take_if(|name| name == NO_GLYPH);
    }

    pub(crate) fn shared(&self, name: &mut Arc<str>) {
        if let Some(new) = self.new_name(name) {
            *name = new.into();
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

    /// The row `id` of the kerning lists ([`row_id`]) with its glyphs and groups as they are called now. `None` when none of them has
    /// another name.
    pub(crate) fn new_pair(&self, id: &str) -> Option<String> {
        let (left, right) = split_id(id);
        // As commands spell a side: `A`, or `@X` for a group.
        let side = |is_right: bool, side: &str| match side.strip_prefix('@') {
            Some(group) => self.new_group(is_right, group).map(|new| format!("@{new}")),
            None => self.new_name(side).map(str::to_string),
        };
        let (new_left, new_right) = (side(false, left), side(true, right));
        let renamed = new_left.is_some() || new_right.is_some();
        renamed.then(|| row_id(new_left.as_deref().unwrap_or(left), new_right.as_deref().unwrap_or(right)))
    }

    pub(crate) fn pair(&self, id: &mut String) {
        if let Some(new) = self.new_pair(id) {
            *id = new;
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

/// Whether what is remembered by the number of a row goes along with `change` now (module doc).
pub(crate) fn moves_rows(change: &FontChange) -> bool {
    !matches!(change.kind, ChangeKind::Preview | ChangeKind::Cancel)
}

/// Where the row `row` of a list stands that was `old` before `change` and is `new` after it.
pub(crate) fn row_in<T: PartialEq>(change: &FontChange, old: &[T], new: &[T], row: usize) -> Option<usize> {
    crate::shell::picked::row_after(old, new, row, change.one_edit)
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
