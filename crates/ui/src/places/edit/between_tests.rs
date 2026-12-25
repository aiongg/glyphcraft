//! At a weight between two masters nothing changes one master alone: it doesn't show, and one is not in it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::command_specs;
use glyphcraft_engine::model::Layer;
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use crate::app::Msg;
use crate::app::clipboard::{PasteKind, paste_msg};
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

/// Every command there is, fired as a menu, a key and Search fire it.
#[test]
fn no_command_changes_one_master_from_between() {
    // Those that ask for a file or work on one.
    let aside = |id: &str| ["file.", "script.", "pluginManager.", "macroPanel."].iter().any(|start| id.starts_with(start));
    let mut found: [Vec<&str>; 2] = Default::default();
    for (weight, found) in [0, 1].into_iter().zip(&mut found) {
        let mut t = at(weight);
        for spec in command_specs() {
            if !spec.journal || !spec.files.is_empty() || spec.writes_files || aside(spec.id) {
                continue;
            }
            t.app.tools.selection = Selection::from_items([Item::Shape(0)]);
            let Ok(Some(Msg::Run(command))) = t.app.fired(CommandRef::new(spec.id)) else { continue };
            let params = if command.params.is_null() { json!({}) } else { command.params.clone() };
            if changes_one(|s| drop(s.execute(&command.id, &params))) {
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
    let why = "Medium has no drawing of its own";
    for (weight, open) in [(0, true), (1, false), (2, true)] {
        let mut t = at(weight);
        let bar = t.ok("ui.menu.list", json!({}));
        let rows: Vec<Value> = bar.as_array().unwrap().iter().flat_map(|menu| menu["items"].as_array().unwrap().clone()).collect();
        let row = rows.iter().find(|r| r["command"] == "path.reverseContours").unwrap_or_else(|| panic!("no row"));
        assert_eq!(row["enabled"], open, "the menu at {weight}: {row}");
        assert_eq!(row["disabled_reason"].as_str().is_some_and(|words| words.contains(why)), !open, "the menu at {weight}: {row}");

        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let button = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Flip Horizontal").cloned();
        assert_eq!(button.unwrap_or_else(|| panic!("no button"))["enabled"], open, "the tool bar at {weight}");

        let pasted = paste_msg(&mut t.app, r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0H10V10Z"/></svg>"#, PasteKind::Paste);
        assert_eq!(pasted.as_ref().is_err_and(|words| words.contains(why)), !open, "a paste at {weight}");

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
