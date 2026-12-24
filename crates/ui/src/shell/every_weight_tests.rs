//! Every control of Properties and every dialog that changes a letter follows "Change every weight" or says that it does not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;

use glyphcraft_engine::find_command;
use glyphcraft_engine::selection_targets::takes_param;
use glyphcraft_model::Shape;
use serde_json::{Value, json};

use super::{BATCH, Follows, follows};
use crate::places::testing::{go, masters, started};
use crate::testing::TestApp;

/// The code of Properties: what stands between quotes in it names the commands it runs.
const PROPERTIES: &[&str] = &[
    include_str!("../places/edit/held/attach.rs"),
    include_str!("../places/edit/held/corner.rs"),
    include_str!("../places/edit/held/line.rs"),
    include_str!("../places/edit/held/mark.rs"),
    include_str!("../places/edit/held/mod.rs"),
    include_str!("../places/edit/held/part.rs"),
    include_str!("../places/edit/held/point.rs"),
    include_str!("../places/edit/drawing/pane.rs"),
    include_str!("../panels/info_box_component_state.rs"),
    include_str!("../panels/info_box_guide.rs"),
    include_str!("../panels/info_box_hoi.rs"),
    include_str!("../panels/info_box_image.rs"),
    include_str!("../panels/info_box_ps_hint.rs"),
    include_str!("../panels/smart_component.rs"),
    include_str!("../panels/transformations.rs"),
];

/// Commands for a layer that do not change its drawing by hand: files, checks, the versions and the kinds of layers, what is
/// copied, and settings.
const NO_DRAWING: &[&str] = &["audit.", "autohint.", "edit.copy", "file.", "font.", "layers.", "script.", "transform.set"];
const NO_DRAWING_COMMANDS: &[&str] = &[
    "component.copyTransformation",
    "edit.storeSelection",
    "filter.glyphAsImage",
    "glyph.exportArtwork",
    "glyph.removeGlyph",
    "glyph.setAutoLayerRecipe",
];

#[test]
fn every_control_and_dialog_follows_the_switch_or_says_that_it_does_not() {
    let mut ids: BTreeSet<&str> = PROPERTIES.iter().flat_map(|code| code.split('"')).filter(|text| text.contains('.')).collect();
    ids.extend(crate::dialogs::commands_with_dialogs());
    // The parameter and not the word, which the text about a command of the whole font has too.
    let names_layers = |spec| ["layer?:", "layer:", "layers?:", "layers:"].iter().any(|param| takes_param(spec, param));
    // A batch goes to the other weights step by step.
    let drawing = |id: &&str| {
        *id != BATCH
            && find_command(id).is_some_and(|spec| spec.journal && names_layers(spec))
            && !NO_DRAWING.iter().any(|area| id.starts_with(area))
            && !NO_DRAWING_COMMANDS.contains(id)
    };
    let missing: Vec<&str> = ids.into_iter().filter(drawing).filter(|id| follows(id).is_none()).collect();
    assert!(missing.is_empty(), "add these to a list in every_weight.rs: {missing:?}");
    for (id, how) in [
        ("transform.rotateClockwise", Follows::Matches),
        ("component.setTransform", Follows::Matches),
        ("selection.setBoxSize", Follows::Matches),
        ("selection.setPosition", Follows::Matches),
        ("selection.setHandleVector", Follows::Matches),
        ("path.transformations", Follows::Matches),
        ("filter.changeWeight", Follows::Repeats),
        ("smartComponent.setValue", Follows::Repeats),
        ("path.expandOutlineForAllMasters", Follows::Itself),
        ("path.setStroke", Follows::Alone),
        ("guide.setProperties", Follows::Alone),
    ] {
        assert_eq!(follows(id), Some(how), "{id}");
    }
}

/// The points of the first path of n at each weight.
fn drawn(t: &TestApp) -> [Vec<(f64, f64)>; 2] {
    let font = t.app.session.font().unwrap();
    [0, 1].map(|w| {
        let Shape::Path(path) = &font.glyph("n").unwrap().layer(&font.masters[w].id).unwrap().shapes[0] else { panic!("no path") };
        path.nodes.iter().map(|n| (n.x, n.y)).collect()
    })
}

/// A dialog that shows its change, over a command that finds the weights itself and over one that is repeated.
#[test]
fn a_dialog_changes_every_weight_while_the_switch_is_on() {
    for (dialog, field, value) in [("path.transformations", "slant", json!(10)), ("filter.roundCorners", "radius", json!(20))] {
        for on in [false, true] {
            let mut t = started();
            go(&mut t, json!({"place": "edit", "glyph": "n"}));
            t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
            let light = masters(&t.app.session)[0].clone();
            let before = drawn(&t);
            let open = json!({"command": dialog, "params": {"glyph": "n", "layer": light}});
            t.ok("engine.execute", json!({"command": "dialog.open", "params": open}));
            let shown = t.ok("ui.dialog.inspect", json!({}));
            let known = shown["fields"].as_array().unwrap().iter().any(|f: &Value| f["id"] == field);
            assert!(known, "no `{field}` in {shown}");
            t.ok("ui.dialog.set", json!({"field": field, "value": value}));
            t.ok("ui.dialog.confirm", json!({}));
            let after = drawn(&t);
            assert_ne!(after[0], before[0], "{dialog}");
            assert_eq!(after[1] != before[1], on, "{dialog}, the switch {on}");
            t.ok("engine.execute", json!({"command": "edit.undo"}));
            assert_eq!(drawn(&t), before, "{dialog}: one step");
        }
    }
}
