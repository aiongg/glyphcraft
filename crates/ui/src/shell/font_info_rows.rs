//! How a row of Font Info goes along with a change of the font ([`crate::app::carry`]). It has no id: it is named by its key and
//! its number among the rows of that key, and shows the values of all selected masters or exports.

use std::any::TypeId;
use std::collections::HashMap;

use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::fontinfo::Scope;
use glyphcraft_engine::fontinfo::rows::{Row, RowKind, rows_of};

use super::font_info::{FontInfoView, InfoDialog, RowKey, Target};
use crate::app::GlyphCraftApp;
use crate::app::carry::{moves_rows, row_in};
use crate::app::models::font_exports::shown_exports;
use crate::app::models::font_masters::shown_masters;

const LOST: &str = "Nothing stored: what the dialog was open for was changed or removed meanwhile";

/// What each open dialog of Font Info writes to, by the type of the dialog.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WritesTo(HashMap<TypeId, Written>);

#[derive(Clone, Debug, PartialEq)]
struct Written {
    doc: u64,
    target: Target,
    /// `None` for a dialog that adds rows.
    row: Option<RowKey>,
}

/// Brings `target`, and the row of it, in line with `change`. Whether something of it is left.
fn carry_place(change: &FontChange, target: &mut Target, row: Option<&mut RowKey>) -> bool {
    if let Some(row) = row {
        let Some(now) = RowsAfter::of(change, target).row(row) else { return false };
        *row = now;
    }
    let scope = target.scope;
    target.indices = target.indices.iter().filter_map(|at| place_after(change, scope, *at)).collect();
    target.indices.sort_unstable();
    !target.below_font() || !target.indices.is_empty()
}

/// The dialog `D` opens over the font in front, for the row `row` of a parameter in `target`, by its name and number, or to add
/// rows there. The font can change until OK.
pub(crate) fn opened<D: 'static>(app: &mut GlyphCraftApp, target: &Target, row: Option<(&str, usize)>) {
    let Some(doc) = app.session.active().map(|doc| doc.id) else { return };
    let row = row.map(|(name, index)| RowKey { param: true, key: name.into(), index });
    app.view.font_info.writes_to.0.insert(TypeId::of::<D>(), Written { doc, target: target.clone(), row });
}

/// Where the dialog `D`, which was closed with OK, writes to now: the masters or styles that are left, and the number of the row, 0
/// for one that adds rows. `None`, which the status line tells, when that is gone or can't be told.
pub(crate) fn answered<D: 'static>(app: &mut GlyphCraftApp) -> Option<(Target, usize)> {
    let to = app.view.font_info.writes_to.0.remove(&TypeId::of::<D>());
    if to.is_none() {
        app.status = LOST.into();
    }
    to.map(|to| (to.target, to.row.map_or(0, |row| row.index)))
}

/// The selected rows, the texts that were refused in a row, and what the open dialogs write to.
pub(crate) fn carry(app: &mut GlyphCraftApp, change: &FontChange) {
    if !moves_rows(change) {
        return;
    }
    let in_front = app.session.active().is_some_and(|doc| doc.id == change.document);
    let view = &mut app.view.font_info;
    view.writes_to.0.retain(|_, to| to.doc != change.document || carry_place(change, &mut to.target, to.row.as_mut()));
    // A dialog that is asked for and not open yet is for the font in front.
    if in_front
        && let Some(asked) = &mut view.request
        && !carry_request(change, asked)
    {
        view.request = None;
        app.status = LOST.into();
    }
    if let Some(ctx) = &app.window {
        let shown = [Scope::Master, Scope::Instance].map(|scope| shown_before(view, change, scope));
        // What is being typed in a field stays in it only while no other row takes its place.
        if ctx.memory(|memory| memory.focused().is_some()) && std::iter::once(&Target::font()).chain(&shown).any(|target| gives_way(change, target)) {
            crate::panels::font_info::param_value::turn_fields(ctx, change.document);
        }
        crate::panels::font_info::param_value::carry_refused(ctx, change, shown);
    }
    let Some(scope) = view.rows.scope.filter(|_| view.rows.doc == Some(change.document) && !view.rows.rows.is_empty()) else { return };
    let shown = shown_before(view, change, scope);
    // Once all the tab showed is gone it shows another master or style, which has rows of the same names.
    if shown.below_font() && shown.indices.iter().all(|at| place_after(change, scope, *at).is_none()) {
        view.rows.rows.clear();
        return;
    }
    let after = RowsAfter::of(change, &shown);
    view.rows.rows = view.rows.rows.iter().filter_map(|row| after.row(row)).collect();
}

fn carry_request(change: &FontChange, asked: &mut InfoDialog) -> bool {
    let (target, name, index) = match asked {
        InfoDialog::FieldPicker(target) | InfoDialog::ParameterPicker(target) => return carry_place(change, target, None),
        InfoDialog::Panose { target, index } => (target, "panose", index),
        InfoDialog::Bits { target, name, index } | InfoDialog::Glyphs { target, name, index } | InfoDialog::Records { target, name, index } => {
            (target, name.as_str(), index)
        }
        InfoDialog::FeaturePicker => return true,
    };
    let mut row = RowKey { param: true, key: name.into(), index: *index };
    let left = carry_place(change, target, Some(&mut row));
    *index = row.index;
    left
}

/// What the rows of the tab of `scope` stood for before `change`.
fn shown_before(view: &FontInfoView, change: &FontChange, scope: Scope) -> Target {
    let (doc, font) = (change.document, &*change.before);
    let indices = match scope {
        Scope::Font => Vec::new(),
        Scope::Master => shown_masters(&view.masters, doc, font),
        Scope::Instance => shown_exports(&view.exports.selected, doc, font),
    };
    Target { scope, indices }
}

/// Where the master or style at `at` stands now.
pub(crate) fn place_after(change: &FontChange, scope: Scope, at: usize) -> Option<usize> {
    let (old, new) = (&*change.before, &*change.after);
    match scope {
        Scope::Font => Some(at),
        Scope::Master => {
            let id = &old.masters.get(at)?.id;
            new.masters.iter().position(|master| master.id == *id)
        }
        Scope::Instance => {
            let id = old.instances.get(at)?.style_id;
            new.instances.iter().position(|style| style.style_id == id)
        }
    }
}

/// `target` in the font as it is now, `None` when a master or style of it is gone.
pub(crate) fn target_after(change: &FontChange, target: &Target) -> Option<Target> {
    let mut indices = target.indices.iter().map(|at| place_after(change, target.scope, *at)).collect::<Option<Vec<_>>>()?;
    // A selection goes in the order of the list.
    indices.sort_unstable();
    Some(Target { scope: target.scope, indices })
}

/// Whether a row stands now where another one of its key stood in the tab that shows `target`.
fn gives_way(change: &FontChange, target: &Target) -> bool {
    if target.below_font() && target.indices.iter().any(|at| place_after(change, target.scope, *at).is_none()) {
        return true;
    }
    let after = RowsAfter::of(change, target);
    after.lists.iter().filter(|(old, new)| old != new).any(|(old, new)| {
        old.iter().enumerate().any(|(at, row)| {
            let same = |other: &&Row| other.kind == row.kind && other.key == row.key;
            let index = old.iter().take(at).filter(same).count();
            let key = RowKey { param: matches!(row.kind, RowKind::Param), key: row.key.clone(), index };
            // One past the end of the new list leaves its field to nobody.
            index < new.iter().filter(same).count() && after.row(&key).is_none_or(|now| now.index != index)
        })
    })
}

/// The rows of a target before and after a change.
pub(crate) struct RowsAfter<'a> {
    change: &'a FontChange,
    /// Of the font, or of each master or style that is still there.
    lists: Vec<(Vec<Row>, Vec<Row>)>,
}

impl<'a> RowsAfter<'a> {
    pub(crate) fn of(change: &'a FontChange, target: &Target) -> RowsAfter<'a> {
        let places = if target.below_font() { target.indices.clone() } else { vec![0] };
        let lists = places.into_iter().filter_map(|at| {
            let now = place_after(change, target.scope, at)?;
            Some((rows_of(&change.before, target.scope, at), rows_of(&change.after, target.scope, now)))
        });
        RowsAfter { change, lists: lists.collect() }
    }

    /// The row as it is named now. `None` when it is gone, when it can't be told, and when it goes different ways in the masters
    /// or styles that have it. A row none of them has, a built-in field, is where it was.
    pub(crate) fn row(&self, row: &RowKey) -> Option<RowKey> {
        let kind = if row.param { RowKind::Param } else { RowKind::Field };
        let mut found = None;
        for (old, new) in &self.lists {
            let [old, new] = [old, new].map(|rows| rows.iter().filter(|r| r.kind == kind && r.key == row.key).collect::<Vec<_>>());
            if row.index >= old.len() {
                continue;
            }
            // The only row of its key is named by it, also with another value.
            let now = if old.len() == 1 && new.len() == 1 { 0 } else { row_in(self.change, &old, &new, row.index)? };
            if *found.get_or_insert(now) != now {
                return None;
            }
        }
        Some(RowKey { index: found.unwrap_or(row.index), ..row.clone() })
    }
}
