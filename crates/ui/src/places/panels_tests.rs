//! Today's panels in the window with places: each opens from its command, fills as in the window with panels, and closes
//! by Escape and its cross. A place that lends one room fills it too.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::dock::PanelState;
use craft::ui::contract::{PlainData, Tracked};
use egui::Rect;
use serde_json::{Value, json};

use super::edit::panels::kerning;
use super::testing::{go, started};
use super::{Place, PlaceCx};
use crate::dialogs::closing_tests::app;
use crate::shell::dock::{PanelId, PanelWords};
use crate::testing::TestApp;
use craft::ui::runtime::env::WordSet as _;

/// Frames in which a panel opens and fills.
const SETTLE: usize = 6;

fn all() -> impl Iterator<Item = PanelId> {
    PanelId::ALL.iter().copied().filter(|p| *p != PanelId::Document)
}

/// The commands a menu or a button opens `panel` with, and what the font needs for it.
fn opens(panel: PanelId) -> Vec<(&'static str, Value)> {
    match panel {
        PanelId::FontInfo => vec![("font.info", json!({"tab": "exports"}))],
        PanelId::SpaceCenter => vec![("window.spaceCenter", json!({}))],
        PanelId::TextPreview => vec![("window.textPreview", json!({}))],
        PanelId::CompareFonts => vec![("edit.compareFonts", json!({}))],
        PanelId::CompareFamily => vec![("edit.compareFamily", json!({}))],
        PanelId::KerningPairsPreview => vec![("window.kerningPairsPreview", json!({}))],
        PanelId::KerningGroupsEditor => vec![("dialog.kerningGroupsEditor", json!({}))],
        PanelId::ShapeOrder => vec![("window.shapeOrder", json!({"glyph": "A"}))],
        PanelId::FontAudit => vec![("audit.showPanel", json!({"visible": true}))],
        PanelId::BitmapEditor => vec![("window.bitmapEditor", json!({"glyph": "A"}))],
        PanelId::GlyphInfo => vec![("window.glyphInfo", json!({}))],
        PanelId::CommandConsole => vec![("window.macroPanel", json!({}))],
        PanelId::Preview => vec![("window.previewPanel", json!({"on": true}))],
        _ => vec![("window.togglePanel", json!({"panel": panel.id(), "show": true}))],
    }
}

pub(crate) fn open(t: &mut TestApp, panel: PanelId) {
    for (command, params) in opens(panel) {
        t.ok("engine.execute", json!({"command": command, "params": params}));
    }
    t.frames(SETTLE);
}

fn opened(t: &TestApp, panel: PanelId) -> bool {
    t.app.view.workspace.layout().panel_state(&panel) != PanelState::Hidden
}

/// The window of `panel`: its box, with the names of what is in it.
fn window(t: &mut TestApp, panel: PanelId) -> Option<(Rect, Vec<Value>)> {
    let title = crate::app::names::words(panel.title(&PanelWords::english()).as_str()).into_owned();
    let found = t.ok("ui.elements", json!({"limit": 2000}))["elements"].as_array().cloned().unwrap();
    // An element without a rect is not on screen.
    let rect = |e: &Value| {
        let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(e["rect"].clone()).ok()?;
        Some(Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1)))
    };
    let at = found.iter().find(|e| e["role"] == "dialog" && e["label"] == title.as_str()).and_then(rect)?;
    let inside = found.into_iter().filter(|e| e["role"] != "dialog" && rect(e).is_some_and(|r| at.contains(r.center()))).collect();
    Some((at, inside))
}

/// How many runs of words are painted inside `rect`.
fn words(t: &TestApp, rect: Rect) -> usize {
    t.frames.texts().iter().filter(|x| rect.contains(x.rect.center())).count()
}

fn some<T: PlainData + Default + PartialEq>(model: &Tracked<T>) -> bool {
    **model != T::default()
}

/// Whether the view model of `panel` holds anything; `true` for a panel whose model is not filled for it alone.
fn filled(t: &TestApp, panel: PanelId) -> bool {
    let m = &t.app.models;
    match panel {
        PanelId::Sidebar => some(&m.sidebar) && some(&m.inspector),
        PanelId::SelectionInfo => some(&m.selection_info),
        PanelId::RelatedGlyphs => some(&m.related_glyphs),
        PanelId::Selections => some(&m.selections),
        PanelId::Measurements => some(&m.measurements),
        PanelId::Dimensions => some(&m.dimensions),
        PanelId::ReferenceFont => some(&m.reference_font),
        PanelId::PairsAndPhrases => some(&m.pairs_phrases),
        PanelId::GlyphInfo => some(&m.glyph_info),
        PanelId::GlyphSources => some(&m.glyph_sources),
        PanelId::HintingWaterfall => some(&m.hinting_waterfall),
        PanelId::Layers => some(&m.layers),
        PanelId::CommandConsole => some(&m.console),
        PanelId::KerningWindow => some(&m.kerning_window),
        PanelId::KerningGroupsEditor => some(&m.kerning_groups_editor),
        PanelId::SpaceCenter => some(&m.space_center),
        PanelId::FontAudit => some(&m.font_audit),
        PanelId::FontInfo => some(&m.font_info),
        PanelId::TableViewer => some(&m.table_viewer),
        PanelId::CompareFonts => some(&m.compare_fonts),
        PanelId::CompareFamily => some(&m.compare_family),
        PanelId::CompareInList => some(&m.compare_list),
        PanelId::Preview => some(&m.preview_panel),
        PanelId::ShapeOrder => some(&m.shape_order),
        PanelId::BitmapEditor => some(&m.bitmap_editor),
        _ => true,
    }
}

#[test]
fn every_panel_opens_over_the_window_fills_and_closes() {
    let mut faults = Vec::new();
    // Those of the kerning open Edit with its own.
    for panel in all().filter(|panel| !kerning::DEF.replaces.contains(panel)) {
        let mut t = app(None, true);
        open(&mut t, panel);
        let Some((rect, inside)) = window(&mut t, panel) else {
            faults.push(format!("{panel:?}: no window: {}", t.app.status));
            continue;
        };
        // Its title and its cross are always there.
        if words(&t, rect) < 2 && inside.len() < 2 {
            faults.push(format!("{panel:?}: empty"));
        }
        // Some models hold nothing for this font in either window.
        let mut old = app(None, false);
        open(&mut old, panel);
        if filled(&old, panel) && !filled(&t, panel) {
            faults.push(format!("{panel:?}: fills only in the window with panels"));
        }
        t.ok("ui.key", json!({"key": "Escape"}));
        t.frames(2);
        if opened(&t, panel) || window(&mut t, panel).is_some() {
            faults.push(format!("{panel:?}: Escape does not close it"));
            continue;
        }
        open(&mut t, panel);
        let cross = window(&mut t, panel).and_then(|(rect, all)| {
            let up = |e: &&Value| e["label"] == "Close" && e["rect"][1].as_f64().is_some_and(|y| y < f64::from(rect.top()) + 48.0);
            all.iter().find(up).map(|e| e["id"].clone())
        });
        let Some(cross) = cross else {
            faults.push(format!("{panel:?}: no cross"));
            continue;
        };
        t.ok("ui.click", json!({"element": cross}));
        t.frames(3);
        if opened(&t, panel) {
            faults.push(format!("{panel:?}: its cross does not close it"));
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// A place whose middle is today's sidebar.
struct Lender;

impl Place for Lender {
    fn middle(&mut self, ui: &mut egui::Ui, _: &egui::Response, cx: &mut PlaceCx<'_>) {
        cx.old_panel(ui, PanelId::Sidebar);
    }
}

#[test]
fn a_panel_a_place_lends_room_fills_there_and_opens_no_window() {
    let mut t = started();
    assert!(!t.app.view.panel_shows(PanelId::Sidebar), "Edit lends the sidebar no room");
    t.app.places.as_mut().unwrap().first.made.insert("features", Box::new(Lender));
    go(&mut t, json!({"place": "features"}));
    t.frames(SETTLE);
    assert!(t.app.view.panel_shows(PanelId::Sidebar) && some(&t.app.models.sidebar));
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "sidebar", "show": true}}));
    t.frames(SETTLE);
    assert!(window(&mut t, PanelId::Sidebar).is_none(), "it shows once");
}
