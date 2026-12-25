//! What the live state says about menu bar rows beyond each engine command's `enabled` rule: the check mark of every
//! on/off switch ([`SWITCHES`], [`checks`]) and the rows the selection greys out ([`greyed`]).
//!
//! An engine row is greyed out when firing it would be refused for what the window gives it as targets:
//!
//! | Window state | Rows greyed out | Why (the row's tooltip, `disabled_reason` in `ui.menu.list`) |
//! |---|---|---|
//! | No glyph chosen ([`GlyphCraftApp::targets_chosen`]) | every command that takes targets | `<label>: select a glyph first`, the refusal firing it gives |
//! | Font View in front with glyphs selected | commands that act on one layer or its nodes, paths, anchors… and not on whole glyphs | `edit a glyph first`, `edit a glyph and select … first` |
//! | A weight held that is calculated from masters (`ViewState::between`) | commands that change the drawing that shows, but for the clipboard's and Delete | `no drawing is open at <weight>: …` |
//! | A glyph in the edit view | commands whose objects the canvas selection does not supply ([`item_state::supplies`]) | `select … first` |
//!
//! A selected placed image supplies the commands that take `image` (Move, Delete, the transformations), with or without
//! other objects selected.
//!
//! Some rows need more than their command's target lists, or something of the font or the window. `menu_needs` greys out
//! those that lack something to work on, rows of commands with a dialog and of shell commands included; `item_targets`
//! those that take one thing of the selection (one segment, a corner node, an image). Both come before the rules above.
//!
//! Never greyed otherwise: commands that open a dialog when fired without parameters (the dialog asks for what is
//! missing), the component pickers, the Edit menu's clipboard rows (a focused list or text mode takes them), and in
//! text mode the Delete row.

use std::hash::{DefaultHasher, Hash, Hasher};

use craft::behavior::dock::PanelState;
use glyphcraft_engine::CommandSpec;
use glyphcraft_engine::view_state::switch_key;

use super::GlyphCraftApp;
use super::context_menu::{item_state, scene_of};
use super::menu_needs;
use crate::places::edit::layers::Peek;
use crate::shell::dock::PanelId;

/// The menu commands that flip an on/off switch: each row shows a check mark while its switch is on. A command that
/// only opens a window (its row never closes it) is not a switch.
pub const SWITCHES: &[&str] = &[
    "audit.toggleLiveAudit",
    "audit.toggleMarkers",
    "view.showNodes",
    "view.showNodesInForeground",
    "view.showNodesInBackground",
    "view.showExtraNodes",
    "view.showPathDirection",
    "view.showMetrics",
    "view.showMetricsNames",
    "view.showAlignmentZones",
    "view.showInfo",
    "view.showBackground",
    "view.showGuides",
    "view.showRulers",
    "view.showBoundingBox",
    "view.showAnnotations",
    "view.showAnchors",
    "view.fillPreview",
    "view.showImage",
    "view.showOutlineAtLocation",
    "view.showMasterCompatibility",
    "edit.keepLayerSelectionInSync",
    "edit.toggleMatchWhenEditing",
    "view.showGroupMembers",
    "view.showHints",
    "view.showTunniLines",
    "view.showCurveTension",
    "view.showCurveLength",
    "view.showCurvature",
    "view.showMarkCloud",
    "view.showIndexes",
    "view.showDetailsAcrossGlyphs",
    "view.lockOutline",
    "view.showMetricsBeam",
    "view.suggestHandles",
    "view.suggestLines",
    "view.suggestDistance",
    "view.suggestStems",
    "view.showStemWidths",
    "view.showCounterWidths",
    "view.showCornerAngles",
    "view.showQuickMeasurement",
    "view.showMeasurementLine",
    "view.setSpacingCutOff",
    "path.editBackground",
    "path.togglePowerNudge",
    "path.toggleMoveAlongSlant",
    "window.palette",
    "window.previewPanel",
    "view.animateAxis",
    "audit.showPanel",
    "script.recordMacro",
    "view.leftPane",
    "view.rightPane",
    crate::places::commands::SPLIT,
    crate::places::commands::ONE_GLYPH,
];

/// Edit menu rows that a focused list or text mode takes before the selection is asked (`app::clipboard`).
const EDIT_ROWS: &[&str] = &["edit.copy", "edit.cut", "edit.paste", "edit.pasteSpecial", "edit.selectAll"];

/// Rows that open the component picker, which asks for what is missing (`dialogs::glyph_picker`).
const PICKER_ROWS: &[&str] =
    &["glyph.addComponent", "glyph.addComponentAllMasters", "cornerComponent.add", "capComponent.add", "segmentComponent.add", "brush.add"];

/// Brings the menu bar's check marks and greyed rows up to date; the bar is rebuilt only when one changed. The greyed
/// rows are worked out again only when what they read moved, and not while a tool drags.
pub fn refresh(app: &mut GlyphCraftApp) {
    let checks = checks(app);
    app.catalog.set_checks(checks);
    app.catalog.set_places(app.places.is_some());
    let font_view = app.font_view_shows();
    app.catalog.set_font_view(font_view);
    if app.tools.toolbox.busy() {
        return;
    }
    refresh_master(app);
    let key = greyed_key(app);
    if !app.catalog.greyed_for(key) {
        let greyed = greyed(app);
        app.catalog.set_make(crate::places::make::label(app));
        app.catalog.set_greyed(key, greyed);
    }
}

/// Names the submenu of the commands for one master after the master in use.
pub fn refresh_master(app: &mut GlyphCraftApp) {
    let master = crate::shell::every_master::in_use(app).map(|(_, name)| name);
    app.catalog.set_master(master);
}

/// What the greyed rows read: the documents, the view state, what is chosen and the canvas selection.
fn greyed_key(app: &GlyphCraftApp) -> u64 {
    let mut h = DefaultHasher::new();
    app.session.documents().len().hash(&mut h);
    app.session.active().map(|d| (d.id, d.revision)).hash(&mut h);
    app.session.active().map(|d| d.path.is_some()).hash(&mut h);
    app.view.actions.set.is_empty().hash(&mut h);
    app.view_revision.hash(&mut h);
    app.targets_chosen().hash(&mut h);
    app.font_view_targets().hash(&mut h);
    app.view.tabs().selected().hash(&mut h);
    app.view.tab().glyph.hash(&mut h);
    app.between().hash(&mut h);
    app.view.edits_background().hash(&mut h);
    crate::canvas::text::text_mode(&app.view).hash(&mut h);
    app.places.as_ref().map(|places| (places.has_pane(true), places.has_pane(false))).hash(&mut h);
    Peek::ALL.map(|peek| crate::places::commands::peek_lacks(app, peek)).hash(&mut h);
    app.makes.came.hash(&mut h);
    app.view.selected().focus.hash(&mut h);
    app.view.selected().image.hash(&mut h);
    serde_json::to_string(&app.view.selected().selection).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Every menu row greyed out for what is missing (`menu_needs`) or not selected, with why.
pub fn greyed(app: &GlyphCraftApp) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = menu_needs::NEEDS.iter().filter_map(|&id| menu_needs::missing(app, id).map(|why| (id, why))).collect();
    if app.session.font().is_err() {
        return out;
    }
    let chosen = app.targets_chosen();
    let font_view = app.font_view_targets();
    let canvas = if chosen && !font_view { scene_of(app) } else { None };
    let text_mode = crate::canvas::text::text_mode(&app.view);
    let image = canvas.is_some() && crate::canvas::images::is_selected(app);
    for spec in glyphcraft_engine::cmd::command_specs() {
        if spec.menu.is_empty() || menu_needs::NEEDS.contains(&spec.id) {
            continue;
        }
        // Those of the Edit menu may be for a caret or a list; on the canvas they say so when they are fired.
        let elsewhere = text_mode || EDIT_ROWS.contains(&spec.id) || spec.id == "edit.delete";
        if !elsewhere && let Some(why) = super::targets::off_between(app, spec) {
            out.push((spec.id, why));
            continue;
        }
        if let Some(why) = super::item_targets::refusal(app, canvas.as_ref(), spec.id) {
            out.push((spec.id, why));
            continue;
        }
        if spec.targets.is_empty() || exempt(app, spec, text_mode) {
            continue;
        }
        let refused = if !chosen {
            Err(super::select_glyph_first(spec.id))
        } else if font_view {
            match item_state::objects_wanted(spec) {
                _ if super::targets::takes_glyphs(spec) => Ok(()),
                Some(what) => Err(format!("edit a glyph and select {what} first")),
                None => Err("edit a glyph first".to_string()),
            }
        } else if image && crate::canvas::tools::targets::takes_param(spec, "image?: bool") {
            Ok(())
        } else {
            canvas.as_ref().map_or(Ok(()), |(scene, selection)| item_state::supplies(scene, selection, spec))
        };
        if let Err(why) = refused {
            out.push((spec.id, why));
        }
    }
    out
}

/// Whether something other than the selection answers for the row of `spec` when it is fired.
fn exempt(app: &GlyphCraftApp, spec: &CommandSpec, text_mode: bool) -> bool {
    EDIT_ROWS.contains(&spec.id) || PICKER_ROWS.contains(&spec.id) || (text_mode && spec.id == "edit.delete") || app.catalog.has_dialog(spec.id)
}

/// Each switch of [`SWITCHES`] that the window has, and whether it is on.
pub fn checks(app: &GlyphCraftApp) -> Vec<(&'static str, bool)> {
    SWITCHES.iter().filter_map(|&id| checked(app, id).map(|on| (id, on))).collect()
}

/// The state of the switch `id` flips; `None` for a command that is no switch. Edit Background reads the edit view's
/// side, Power Nudge the user setting, the panel switches whether their panel shows.
fn checked(app: &GlyphCraftApp, id: &str) -> Option<bool> {
    if let Some(key) = switch_key(id) {
        return app.session.view_switches().get(key);
    }
    let shows = |panel: PanelId| app.view.workspace.layout().panel_state(&panel) != PanelState::Hidden;
    Some(match id {
        "view.setSpacingCutOff" => app.view.space_center.cut_off.on,
        "path.editBackground" => app.view.edits_background(),
        "path.togglePowerNudge" => app.session.settings().get_bool(glyphcraft_tools::drag_aids::POWER_NUDGE_SETTING).unwrap_or(false),
        "path.toggleMoveAlongSlant" => app.session.settings().get_bool(glyphcraft_tools::drag_aids::ALONG_SLANT_SETTING).unwrap_or(false),
        "window.palette" => crate::shell::window::palette_shows(app),
        "view.leftPane" => app.places.as_ref().is_some_and(|places| places.pane_shows(true)),
        "view.rightPane" => app.places.as_ref().is_some_and(|places| places.pane_shows(false)),
        crate::places::commands::SPLIT => app.places.as_ref().is_some_and(|places| places.is_split()),
        crate::places::commands::ONE_GLYPH => app.places.as_ref().is_some_and(|places| places.one_glyph() == Some(true)),
        "window.previewPanel" => shows(PanelId::Preview),
        "view.animateAxis" => app.view.preview.sweep.is_some(),
        "audit.showPanel" => shows(PanelId::FontAudit),
        "script.recordMacro" => app.session.extensions().recording.is_some(),
        _ => return None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::sync::Arc;

    use craft::host::Host;
    use craft::menu::{Item, ItemKind, Node};
    use craft::ui::runtime::commands::CommandRef;
    use glyphcraft_engine::Session;
    use serde_json::json;

    use super::SWITCHES;
    use crate::app::{APP, GlyphCraftApp, Msg, ViewMsg};

    fn app() -> GlyphCraftApp {
        GlyphCraftApp::with_edit_tab(Session::with_document(), Arc::new(Host::builder(APP).build()))
    }

    fn find<'a>(nodes: &'a [Node], id: &str) -> Option<&'a Item> {
        nodes.iter().find_map(|node| match node {
            Node::Item(item) if item.command.id == id => Some(item),
            Node::Submenu { children, .. } => find(children, id),
            _ => None,
        })
    }

    /// The menu bar row that runs `id`.
    fn row<'a>(app: &'a GlyphCraftApp, id: &str) -> Option<&'a Item> {
        app.catalog.menu.menus.iter().find_map(|menu| find(&menu.children, id))
    }

    fn check(app: &GlyphCraftApp, id: &str) -> Option<bool> {
        match row(app, id)?.kind {
            ItemKind::Check(on) => Some(on),
            _ => None,
        }
    }

    /// Every switch with a menu row shows a check mark, and the mark follows the switch whichever way it is flipped.
    #[test]
    fn switch_rows_show_the_switch_state() {
        let mut app = app();
        assert_eq!(check(&app, "view.showMetrics"), Some(true), "metrics show by default");
        assert_eq!(check(&app, "view.lockOutline"), Some(false));
        assert_eq!(check(&app, "view.suggestHandles"), Some(false));
        assert_eq!(check(&app, "path.editBackground"), Some(false));
        assert_eq!(check(&app, "view.showGroupMembers"), Some(false));

        for id in ["view.showMetrics", "view.lockOutline", "view.suggestHandles", "path.editBackground", "view.showGroupMembers"] {
            let before = check(&app, id);
            app.fire(CommandRef::new(id));
            app.drain();
            assert_eq!(check(&app, id), before.map(|on| !on), "{id} flips its check mark");
        }
        app.sent.push(Msg::Shell(CommandRef::with_params("view.lockOutline", json!({"on": false}))));
        app.drain();
        assert_eq!(check(&app, "view.lockOutline"), Some(false), "set from the control channel");

        for id in SWITCHES {
            if row(&app, id).is_some() {
                assert!(check(&app, id).is_some(), "{id}'s row is a check row");
            }
        }
        assert_eq!(check(&app, "view.zoomIn"), None, "a plain command shows no mark");
    }

    fn shell(app: &mut GlyphCraftApp, id: &str, params: serde_json::Value) {
        app.sent.push(Msg::Shell(CommandRef::with_params(id, params)));
        app.drain();
    }

    /// Whether the row of `id` can be chosen, and the tooltip that says why not.
    fn state(app: &GlyphCraftApp, id: &str) -> (bool, Option<String>) {
        let row = row(app, id).unwrap_or_else(|| panic!("{id} has a menu row"));
        (row.enabled, row.tooltip.clone())
    }

    /// A row is greyed out while firing it would be refused for its targets: with nothing chosen it says what firing
    /// says; in Font View a command on nodes asks for a glyph to be edited; in the edit view it waits for the nodes.
    #[test]
    fn rows_grey_out_until_the_selection_supplies_their_targets() {
        let mut app = app();
        shell(&mut app, "fontView.show", json!({}));
        assert!(!app.targets_chosen());
        assert_eq!(state(&app, "path.removeOverlap"), (false, Some("Remove Overlap: select a glyph first".into())));
        app.status.clear();
        app.fire(CommandRef::new("path.removeOverlap"));
        assert_eq!(app.status, "Remove Overlap: select a glyph first", "the row and the refusal agree");
        assert!(row(&app, "edit.copy").is_none_or(|r| r.enabled), "a focused list can take Copy");
        let listed = crate::control::dispatch(&mut app, "ui.menu.list", &json!({})).unwrap();
        let entry = listed
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|menu| menu["items"].as_array().unwrap())
            .find(|item| item["command"] == "path.removeOverlap")
            .unwrap();
        assert_eq!(entry["disabled_reason"], "Remove Overlap: select a glyph first", "{entry}");

        shell(&mut app, "fontView.setSelection", json!({"glyphs": ["A"]}));
        assert!(state(&app, "path.removeOverlap").0, "it acts on the selected glyphs");
        assert_eq!(state(&app, "path.spacePoints"), (false, Some("edit a glyph and select nodes first".into())));

        let mut app = self::app();
        app.sent.push(Msg::View(ViewMsg::SelectGlyph("A".into())));
        app.drain();
        app.session.execute("path.addRectangle", &json!({"glyph": "A", "x": 100, "y": 100, "width": 200, "height": 200})).unwrap();
        app.drain();
        assert!(app.targets_chosen());
        assert!(state(&app, "path.removeOverlap").0, "it acts on the edited glyph");
        assert_eq!(state(&app, "path.spacePoints"), (false, Some("select nodes first".into())));
        app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(0, 0), glyphcraft_tools::Item::Point(0, 2)]));
        app.drain();
        assert_eq!(state(&app, "path.spacePoints"), (true, None), "the selected nodes supply it");
    }

    /// The panel switches read whether their panel shows.
    #[test]
    fn panel_switch_rows_follow_the_panel() {
        let mut app = app();
        let before = check(&app, "window.previewPanel").expect("a check row");
        app.fire(CommandRef::new("window.previewPanel"));
        app.drain();
        assert_eq!(check(&app, "window.previewPanel"), Some(!before));
    }
}
