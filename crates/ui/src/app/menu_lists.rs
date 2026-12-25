//! Submenus that stand for one command whose parameter is picked from a list. The command's own row is left out
//! ([`LISTED`]); while the list is empty, one greyed row with the command's label says why.
//!
//! | Submenu | Rows | Command |
//! |---|---|---|
//! | Edit › Selection › Recall Selection | the stored selections of the edited glyph | `edit.recallSelection {"name"}` |
//! | Font › Kerning › Next / Previous Group Member | next and previous, for the left and the right glyph of the pair | `kerning.stepGroupMember {"side", "direction"}` |
//! | Script › Run Action Set | the macros of the Macros folder, which are the saved action sets; the selection becomes their targets, as for the Script menu's own rows | `script.runActionSet {"set"}` |
//!
//! The rows are made again when the document, the edited glyph, the cursor's pair or the Macros folder changed, and not
//! while a tool drags.

use std::hash::{DefaultHasher, Hash, Hasher};

use craft::menu::Row;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use serde_json::{Value, json};

use super::GlyphCraftApp;
use super::menus_dynamic::MAX_ROWS;
use super::notices::plain;

const RECALL: &str = "edit.recallSelection";
const STEP: &str = "kerning.stepGroupMember";
/// Runs a saved action set.
pub const RUN_SET: &str = "script.runActionSet";

/// The commands whose menu row one of these submenus takes.
pub const LISTED: &[&str] = &[RECALL, STEP, RUN_SET];

/// Whether the rows for `id` are names a person gave: stored selections and macros.
pub fn names_its_own(id: &str) -> bool {
    id != STEP
}

craft::ui::words! {
    /// The words of the list submenus.
    pub struct ListMenuWords {
        next_left: "glyphcraftListMenus.nextLeft" = "Next, Left Glyph";
        previous_left: "glyphcraftListMenus.previousLeft" = "Previous, Left Glyph";
        next_right: "glyphcraftListMenus.nextRight" = "Next, Right Glyph";
        previous_right: "glyphcraftListMenus.previousRight" = "Previous, Right Glyph";
        no_glyph: "glyphcraftListMenus.noGlyph" = "edit a glyph first";
        no_selections: "glyphcraftListMenus.noSelections" = "the glyph has no stored selections";
        no_pair: "glyphcraftListMenus.noPair" = "edit a glyph that has another before it in the edit view first";
        no_sets: "glyphcraftListMenus.noSets" = "no action set is saved: save one with Script › Save Action Set";
        /// Before why a file of the Macros folder cannot be read.
        unreadable: template "glyphcraftListMenus.unreadable" = "This action set cannot be read: {error}";
    }
}

/// The listed command `id` with its menu path.
pub(super) fn listed(id: &str) -> Option<(&'static str, &'static [&'static str])> {
    let id = LISTED.iter().find(|listed| **listed == id)?;
    place(id).map(|(_, menu)| (*id, menu))
}

/// The label and menu path of a listed command.
fn place(id: &str) -> Option<(&'static str, &'static [&'static str])> {
    glyphcraft_engine::find_command(id)
        .map(|spec| (spec.label, spec.menu))
        .or_else(|| crate::shell::commands::find(id).map(|(_, c)| (c.label, c.menu)))
}

/// The glyph the edit view edits; `None` while Font View shows.
fn edited_glyph(app: &GlyphCraftApp) -> Option<String> {
    if app.font_view_shows() || !app.targets_chosen() {
        return None;
    }
    let font = app.session.font().ok()?;
    crate::shell::masters::shown_glyph(font, &app.view).map(|g| g.name.clone())
}

/// Whether the edit view has a glyph before the current one, the pair `kerning.stepGroupMember` changes.
fn has_pair(app: &GlyphCraftApp) -> bool {
    let text = &app.view.tab().text;
    let before = text.edited_index().and_then(|current| current.checked_sub(1).map(|left| (left, current)));
    !app.font_view_shows() && before.is_some_and(|(left, right)| text.item_glyph(left).is_some() && text.item_glyph(right).is_some())
}

/// Rebuilds the submenus when what they list changed.
pub fn refresh(app: &mut GlyphCraftApp) {
    if app.tools.toolbox.busy() {
        return;
    }
    let (glyph, pair) = (edited_glyph(app), has_pair(app));
    let mut h = DefaultHasher::new();
    app.session.active().map(|d| (d.id, d.revision)).hash(&mut h);
    app.session.extensions().revision().hash(&mut h);
    (&glyph, pair).hash(&mut h);
    let key = h.finish();
    if app.catalog.lists_made_for(key) {
        return;
    }
    let names = glyph.as_deref().map(|glyph| crate::dialogs::font_questions::stored_names(&mut app.session, glyph));
    let mut rows = recall_rows(names.as_deref());
    rows.extend(member_rows(pair));
    rows.extend(set_rows(app));
    app.catalog.set_list_rows(key, rows);
}

/// The submenu of the command `id` with `rows` as `(parameters, label)`, or its greyed row with `why` for none.
fn submenu(id: &str, rows: Vec<(Value, String)>, why: &str) -> Vec<Row> {
    let Some((label, menu)) = place(id) else { return Vec::new() };
    if rows.is_empty() {
        let mut row = Row::new(menu, CommandRef::new(id), label);
        row.enabled = false;
        row.tooltip = Some(why.to_string());
        return vec![row];
    }
    let path: Vec<&str> = menu.iter().copied().chain([label]).collect();
    rows.into_iter().take(MAX_ROWS).map(|(params, label)| Row::new(&path, CommandRef::with_params(id, params), label)).collect()
}

/// `names`: the stored selections of the edited glyph; `None` without one.
fn recall_rows(names: Option<&[String]>) -> Vec<Row> {
    let words = ListMenuWords::english();
    let why = if names.is_some() { &words.no_selections } else { &words.no_glyph };
    let rows = names.unwrap_or_default().iter().map(|name| (json!({"name": name}), name.clone())).collect();
    submenu(RECALL, rows, why.as_str())
}

fn member_rows(pair: bool) -> Vec<Row> {
    let words = ListMenuWords::english();
    let all = [
        ("left", "next", &words.next_left),
        ("left", "previous", &words.previous_left),
        ("right", "next", &words.next_right),
        ("right", "previous", &words.previous_right),
    ];
    let rows = all.iter().filter(|_| pair).map(|(side, way, label)| (json!({"side": side, "direction": way}), label.as_str().to_string())).collect();
    submenu(STEP, rows, words.no_pair.as_str())
}

/// The saved action sets, in the Script menu's order; a file that cannot be read is greyed out.
fn set_rows(app: &GlyphCraftApp) -> Vec<Row> {
    let words = ListMenuWords::english();
    let macros = &app.session.extensions().macros;
    let rows = macros.iter().map(|e| (json!({"set": e.path}), e.title.clone())).collect();
    let mut out = submenu(RUN_SET, rows, words.no_sets.as_str());
    for (row, entry) in out.iter_mut().zip(macros.iter()) {
        row.enabled = entry.error.is_none();
        row.tooltip = match &entry.error {
            Some(error) => Some(plain(words.unreadable.fill(&[("error", error.as_str())]))),
            None => Some(entry.description.clone()).filter(|d| !d.trim().is_empty()),
        };
    }
    out
}
