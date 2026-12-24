//! Today's panels in the window with places: each opens from its command, shows what it shows in the window with panels,
//! and closes by Escape and its cross.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeSet;

use craft::behavior::dock::PanelState;
use egui::Rect;
use serde_json::{Value, json};

use super::frame::panels;
use crate::app::Msg;
use crate::dialogs::closing_tests::app;
use crate::shell::dock::{self, PanelId, PanelWords};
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
        PanelId::FontInfo => vec![("font.info", json!({}))],
        PanelId::KerningWindow => vec![("window.kerning", json!({}))],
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

fn open(t: &mut TestApp, panel: PanelId) {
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
    let title = panel.title(&PanelWords::english()).as_str().to_string();
    let found = t.ok("ui.elements", json!({"limit": 5000}))["elements"].as_array().cloned().unwrap();
    let rect = |e: &Value| {
        let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(e["rect"].clone()).unwrap();
        Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1))
    };
    let at = found.iter().find(|e| e["role"] == "dialog" && e["label"] == title.as_str()).map(&rect)?;
    let inside = found.into_iter().filter(|e| e["role"] != "dialog" && at.contains(rect(e).center())).collect();
    Some((at, inside))
}

/// The words painted inside `rect`.
fn words(t: &TestApp, rect: Rect) -> BTreeSet<String> {
    t.frames.texts().iter().filter(|x| rect.contains(x.rect.center())).map(|x| x.text.clone()).collect()
}

#[test]
fn every_panel_opens_over_the_window_fills_and_closes() {
    let mut faults = Vec::new();
    for panel in all() {
        let mut t = app(None, true);
        open(&mut t, panel);
        let Some((rect, inside)) = window(&mut t, panel) else {
            faults.push(format!("{panel:?}: no window: {}", t.app.status));
            continue;
        };
        let here = words(&t, rect);
        // What the same panel says in the window with panels, in front of its group.
        let mut old = app(None, false);
        open(&mut old, panel);
        let there: BTreeSet<String> = old.frames.texts().iter().map(|x| x.text.clone()).collect();
        println!("{panel:?} {rect:?}: {} controls; {here:?}", inside.len());
        println!("   not in the old one: {:?}", here.difference(&there).collect::<Vec<_>>());
        if here.len() < 2 {
            faults.push(format!("{panel:?}: empty"));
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
