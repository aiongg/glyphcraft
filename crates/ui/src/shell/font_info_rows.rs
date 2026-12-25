//! How a row of Font Info goes along with a change of the font ([`crate::app::carry`]). It has no id: it is named by its key and
//! its number among the rows of that key, and shows the values of all selected masters or exports.

use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::fontinfo::Scope;
use glyphcraft_engine::fontinfo::rows::{Row, RowKind, rows_of};

use super::font_info::{FontInfoView, RowKey, Target};
use crate::app::GlyphCraftApp;
use crate::app::carry::{moves_rows, row_in};
use crate::app::models::font_exports::shown_exports;
use crate::app::models::font_masters::shown_masters;

/// The selected rows, and the texts that were refused in a row.
pub(crate) fn carry(app: &mut GlyphCraftApp, change: &FontChange) {
    if !moves_rows(change) {
        return;
    }
    let view = &mut app.view.font_info;
    if let Some(ctx) = &app.window {
        let shown = [Scope::Master, Scope::Instance].map(|scope| shown_before(view, change, scope));
        crate::panels::font_info::param_value::carry_refused(ctx, change, shown);
    }
    let Some(scope) = view.rows.scope.filter(|_| view.rows.doc == Some(change.document) && !view.rows.rows.is_empty()) else { return };
    let after = RowsAfter::of(change, &shown_before(view, change, scope));
    view.rows.rows = view.rows.rows.iter().filter_map(|row| after.row(row)).collect();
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
