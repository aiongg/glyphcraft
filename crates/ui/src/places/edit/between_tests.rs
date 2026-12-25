//! At a weight between two masters nothing changes one master alone: it doesn't show, and one is not in it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::cmd::command_specs;
use glyphcraft_engine::model::Layer;
use glyphcraft_engine::params::TargetKind;
use glyphcraft_engine::selection_targets::layer_param;
use glyphcraft_engine::{CommandSpec, Session};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use crate::app::Msg;
use crate::app::clipboard::{PasteKind, paste_msg};
use crate::app::context_menu::item_state::objects_wanted;
use crate::app::targets::between_masters;
use crate::canvas::images::drop;
use crate::dialogs::import_outlines::open_part;
use crate::places::testing::{font, go, key, started};
use crate::testing::TestApp;

/// Edit at n with its path selected, at the weight `weight` of Light, Medium and Bold. Medium has no drawing.
fn at(weight: usize) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 0}));
    t.frames(4);
    t.app.tools.selection = Selection::from_items([Item::Shape(0)]);
    t.frames(4);
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": weight}));
    t.frames(4);
    t.app.tools.selection = Selection::from_items([Item::Shape(0)]);
    t.frames(4);
    t
}

fn drawings(s: &Session) -> Option<Vec<Layer>> {
    let font = s.font().ok()?;
    let glyph = font.glyph("n")?;
    font.masters.iter().map(|m| glyph.layer(&m.id).cloned()).collect()
}

/// Whether the drawing of one master is another one after `run`, and not that of every master.
fn changes_one(run: impl FnOnce(&mut Session)) -> bool {
    let mut s = font();
    let before = drawings(&s);
    run(&mut s);
    let (Some(before), Some(after)) = (before, drawings(&s)) else { return false };
    let other = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    other > 0 && other < before.len()
}

/// What a command that is off between two masters says.
const WHY: &str = "no drawing is open at Medium";

fn is_off(t: &mut TestApp, id: &str) -> bool {
    t.app.fired(CommandRef::new(id)).is_err_and(|why| why.contains(WHY))
}

/// The commands that are off at Medium and not in a master are those whose target is a drawing, and all of those but the pastes,
/// which wait for the clipboard to say what they paste, Delete and Transformations.
#[test]
fn just_the_commands_whose_target_is_a_drawing_are_off_between() {
    let off = |weight: usize| -> Vec<&'static CommandSpec> {
        let mut t = at(weight);
        let mut off = Vec::new();
        for spec in command_specs() {
            t.app.tools.selection = Selection::from_items([Item::Shape(0)]);
            if is_off(&mut t, spec.id) {
                off.push(spec);
            }
        }
        off
    };
    assert_eq!(off(0).iter().map(|spec| spec.id).collect::<Vec<_>>(), Vec::<&str>::new(), "in a master");
    let medium = off(1);
    // Things in a layer, or the layer. Glyphs alone are a drawing when the window adds the layer that shows.
    let drawing = |spec: &CommandSpec| spec.targets.iter().any(|kind| *kind != TargetKind::Glyphs);
    let in_layer = |spec: &CommandSpec| spec.targets.contains(&TargetKind::Glyphs) && layer_param(spec).is_some();
    // Of all masters, and of nothing that is selected in one.
    let every = |spec: &CommandSpec| spec.id.ends_with("AllMasters") && objects_wanted(spec).is_none();
    for spec in &medium {
        let known = drawing(spec) || in_layer(spec) || spec.id.starts_with("hint.") || drop::takes_layer(spec.id);
        assert!(known && !every(spec), "{} has no drawing for a target", spec.id);
    }
    // Delete goes where its key goes, to a list that was used last too. Transformations opens the panel Transform.
    let aside = ["edit.paste", "edit.pasteSpecial", "edit.pasteAttributes", "edit.pasteAfter", "edit.delete", "path.transformations"];
    let ours = |id: &str| matches!(crate::app::GlyphCraftApp::route(CommandRef::new(id)), Msg::Run(_));
    let on: Vec<&str> = command_specs()
        .iter()
        .filter(|spec| spec.journal && !spec.writes_files && (drawing(spec) || in_layer(spec)) && !every(spec))
        .filter(|spec| ours(spec.id) && !aside.contains(&spec.id))
        .filter(|spec| !medium.iter().any(|off| off.id == spec.id))
        .map(|spec| spec.id)
        .collect();
    assert!(on.is_empty(), "these change the drawing that shows and are not off: {on:?}");
}

/// Files, the app, the whole font, scripts and what a caret or Glyphs takes are never off, nor anything in the window with
/// panels.
#[test]
fn what_is_no_drawing_stays_on_between() {
    let whole = [
        "file.save",
        "file.saveAs",
        "file.open",
        "file.new",
        "file.close",
        "file.importMetrics",
        "edit.undo",
        "edit.redo",
        "app.quit",
        "script.run",
        "metrics.importKerning",
        "font.setMathData",
        "font.overlayFonts",
        "glyph.exportArtwork",
        "hint.ps.fixZones",
        "hint.tt.removeImportedHinting",
    ];
    let mut t = at(1);
    for id in whole {
        assert!(!is_off(&mut t, id), "{id}");
    }

    let mut t = at(1);
    go(&mut t, json!({"place": "glyphs", "glyph": "n", "weight": 1}));
    assert!(!is_off(&mut t, "edit.paste"), "a paste in Glyphs");
    let glyphs = r#"{"format": "glyphcraft-glyphs", "glyphs": []}"#;
    let pasted = paste_msg(&mut t.app, glyphs, PasteKind::Paste);
    assert!(!pasted.is_err_and(|why| why.contains(WHY)), "copied glyphs in Glyphs");

    let mut t = at(1);
    key(&mut t, "t", json!({}));
    t.frames(3);
    let bar = t.ok("ui.menu.list", json!({}));
    let rows: Vec<Value> = bar.as_array().unwrap().iter().flat_map(|menu| menu["items"].as_array().unwrap().clone()).collect();
    for id in ["edit.cut", "edit.paste"] {
        let row = rows.iter().find(|row| row["command"] == id).unwrap_or_else(|| panic!("no row {id}"));
        assert_eq!(row["enabled"], true, "{id} at a caret: {row}");
        assert!(!is_off(&mut t, id), "{id} at a caret");
    }

    let mut t = at(1);
    assert!(is_off(&mut t, "path.reverseContours"));
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": false}}));
    t.frames(3);
    for spec in command_specs() {
        assert!(!is_off(&mut t, spec.id), "{} in the window with panels", spec.id);
    }
}

/// Every command there is, fired as a menu, a key and Search fire it.
#[test]
fn no_command_changes_one_master_from_between() {
    // Those that ask for a file or work on one.
    let aside = |id: &str| ["file.", "script.", "pluginManager.", "macroPanel."].iter().any(|start| id.starts_with(start));
    let mut found: [Vec<&str>; 2] = Default::default();
    for (weight, found) in [0, 1].into_iter().zip(&mut found) {
        let mut t = at(weight);
        // What stays on for these is in `what_is_no_drawing_stays_on_between`.
        for spec in command_specs() {
            if !spec.journal || !spec.files.is_empty() || spec.writes_files || aside(spec.id) {
                continue;
            }
            t.app.tools.selection = Selection::from_items([Item::Shape(0)]);
            let Ok(Some(Msg::Run(command))) = t.app.fired(CommandRef::new(spec.id)) else { continue };
            let params = if command.params.is_null() { json!({}) } else { command.params.clone() };
            if changes_one(|s| {
                let _ = s.execute(&command.id, &params);
            }) {
                found.push(spec.id);
            }
        }
    }
    let [light, medium] = found;
    assert!(light.contains(&"transform.mirrorHorizontal") && light.contains(&"path.reverseContours"), "in a master they work: {light:?}");
    assert!(medium.is_empty(), "between two masters these change one: {medium:?}");
}

/// The menu row, the button of the tool bar and a paste are off between two masters and say why; keys change nothing.
#[test]
fn what_changes_a_drawing_is_off_between_and_says_why() {
    for (weight, open) in [(0, true), (1, false), (2, true)] {
        let mut t = at(weight);
        let bar = t.ok("ui.menu.list", json!({}));
        let rows: Vec<Value> = bar.as_array().unwrap().iter().flat_map(|menu| menu["items"].as_array().unwrap().clone()).collect();
        let row = rows.iter().find(|r| r["command"] == "path.reverseContours").unwrap_or_else(|| panic!("no row"));
        assert_eq!(row["enabled"], open, "the menu at {weight}: {row}");
        assert_eq!(row["disabled_reason"].as_str().is_some_and(|words| words.contains(WHY)), !open, "the menu at {weight}: {row}");

        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let button = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Flip Horizontal").cloned();
        assert_eq!(button.unwrap_or_else(|| panic!("no button"))["enabled"], open, "the tool bar at {weight}");

        let pasted = paste_msg(&mut t.app, r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0H10V10Z"/></svg>"#, PasteKind::Paste);
        assert_eq!(pasted.as_ref().is_err_and(|words| words.contains(WHY)), !open, "a paste at {weight}");

        if !open {
            let before = drawings(&t.app.session);
            for name in ["ArrowRight", "ArrowUp", "Backspace", "Delete"] {
                key(&mut t, name, json!({}));
                t.frames(3);
            }
            assert!(drawings(&t.app.session) == before, "keys");
        }
    }
}

/// A command that names its master runs from any weight: the row of a glyph whose masters don't match repairs one so.
#[test]
fn a_command_that_names_its_master_runs_from_between() {
    let mut t = at(1);
    let master = t.app.session.font().unwrap().masters[1].id.clone();
    let named = CommandRef::with_params("path.reverseContours", json!({"glyph": "n", "layer": master}));
    assert!(matches!(t.app.fired(named), Ok(Some(Msg::Run(_)))));
    assert!(t.app.fired(CommandRef::new("glyph.duplicateGlyph")).is_ok(), "a whole glyph is no drawing");
}

/// A command for all masters runs from between, on the glyph: what is selected belongs to a drawing that doesn't show.
#[test]
fn a_command_for_all_masters_runs_from_between_on_the_whole_glyph() {
    let mut t = at(1);
    for id in ["path.reverseContoursForAllMasters", "glyph.addComponentAllMasters"] {
        assert!(!is_off(&mut t, id), "{id}");
    }
    let Ok(Some(Msg::Run(command))) = t.app.fired(CommandRef::new("path.reverseContoursForAllMasters")) else { panic!("it runs") };
    assert!(command.params.get("shapes").is_none(), "{command:?}");
}

/// Images are refused before a file is asked for, when it was chosen, and when it is dropped on the canvas. Outlines become
/// glyphs in every master, but no part of the letter.
#[test]
fn no_file_goes_into_a_master_from_between() {
    let file = std::env::temp_dir().join("n.png");
    for (weight, open) in [(0, true), (1, false)] {
        let mut t = at(weight);
        assert_eq!(is_off(&mut t, "glyph.addImage"), !open, "at {weight}");
        let chosen = CommandRef::with_params("glyph.addImage", json!({"files": [file.to_string_lossy()]}));
        assert_eq!(between_masters(&t.app, &chosen).is_some(), !open, "with a file at {weight}");
        assert!(!is_off(&mut t, "file.importOutlines"), "at {weight}");
        assert_eq!(open_part(&t.app).is_some(), open, "a part of the letter at {weight}");
        t.app.sent.clear();
        t.app.status.clear();
        drop::place(&mut t.app, std::slice::from_ref(&file));
        assert_eq!(t.app.sent.is_empty(), !open, "a drop at {weight}");
        assert_eq!(t.app.status.contains(WHY), !open, "a drop at {weight}");
    }
}
