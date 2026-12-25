//! Every control of Properties and every dialog that changes a glyph has its rule for Edit All Masters.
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
    include_str!("../places/edit/drawing/pane.rs"),
    include_str!("../places/edit/panels/transform.rs"),
    include_str!("../places/properties/arrange.rs"),
    include_str!("../places/properties/between.rs"),
    include_str!("../places/properties/corners.rs"),
    include_str!("../places/properties/nodes.rs"),
    include_str!("../places/properties/p01_master.rs"),
    include_str!("../places/properties/p04_corner.rs"),
    include_str!("../places/properties/p05_smooth.rs"),
    include_str!("../places/properties/p06_nodes.rs"),
    include_str!("../places/properties/p07_handle.rs"),
    include_str!("../places/properties/p08_path.rs"),
    include_str!("../places/properties/p09_open_path.rs"),
    include_str!("../places/properties/p10_paths.rs"),
    include_str!("../places/properties/p11_component.rs"),
    include_str!("../places/properties/p12_smart.rs"),
    include_str!("../places/properties/p13_anchor.rs"),
    include_str!("../places/properties/p14_guide.rs"),
    include_str!("../places/properties/p21_every_master.rs"),
    include_str!("../places/properties/p22_hint.rs"),
    include_str!("../places/properties/shapes.rs"),
    include_str!("../places/properties/stroke.rs"),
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
        ("edit.pasteSpecial", Follows::Itself),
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
            // Corners that are rounded have more nodes, so they are rounded in every master.
            assert_eq!(after[1] != before[1], on || dialog == "filter.roundCorners", "{dialog}, the switch {on}");
            t.ok("engine.execute", json!({"command": "edit.undo"}));
            assert_eq!(drawn(&t), before, "{dialog}: one step");
        }
    }
}

/// A dialog opened for a drawing that is no master's changes that one alone, with the switch on, and says nothing of others.
#[test]
fn a_dialog_for_a_version_stays_on_it() {
    for (dialog, field, value) in [("path.transformations", "slant", json!(10)), ("filter.roundCorners", "radius", json!(20))] {
        let mut t = started();
        go(&mut t, json!({"place": "edit", "glyph": "n"}));
        t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": true}}));
        for master in masters(&t.app.session) {
            let params = json!({"glyphs": ["n"], "master": master, "name": "Kept"});
            t.ok("engine.execute", json!({"command": "layers.addBackupLayer", "params": params}));
        }
        let glyph = |t: &TestApp| std::sync::Arc::clone(t.app.session.font().unwrap().glyph("n").unwrap());
        let before = glyph(&t);
        let version = before.layers.iter().find(|l| !l.is_master_layer()).unwrap().id.clone();
        let open = json!({"command": dialog, "params": {"glyph": "n", "layer": version}});
        t.ok("engine.execute", json!({"command": "dialog.open", "params": open}));
        t.ok("ui.dialog.set", json!({"field": field, "value": value}));
        let shown = glyph(&t);
        t.ok("ui.dialog.confirm", json!({}));
        let after = glyph(&t);
        assert!(shown == after, "{dialog}: what it shows is what it keeps");
        let changed: Vec<_> = before.layers.iter().zip(&after.layers).filter(|(old, new)| old != new).map(|(old, _)| old.id.clone()).collect();
        assert_eq!(changed, [version], "{dialog}");
    }
}

/// What a change left out goes to the status line and the control channel: no marks of direction there.
#[test]
fn a_hebrew_weight_brings_no_marks_into_the_status() {
    let every = super::Everywhere {
        command: craft::ui::runtime::commands::CommandRef::new("path.makeArc"),
        left_out: vec![("שחור".into(), "is locked".into())],
    };
    assert_eq!(every.notice().as_deref(), Some("Not changed: שחור (is locked)"));
}

/// Aligning what is aligned in every master already is no step: one aligned horizontally only would lose that.
#[test]
fn aligning_what_is_aligned_everywhere_leaves_no_step() {
    let mut t = started();
    let ids = masters(&t.app.session);
    for part in ["n", "o"] {
        t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "h", "component": part, "allMasters": true}}));
    }
    t.app
        .session
        .edit("two parts, across only in the second master", |font| {
            for (nth, layer) in font.glyph_mut("h")?.layers.iter_mut().enumerate() {
                layer.shapes.retain(|shape| matches!(shape, Shape::Component(_)));
                if let (1, Some(Shape::Component(part))) = (nth, layer.shapes.get_mut(1)) {
                    part.info.alignment = glyphcraft_model::Alignment::Horizontal;
                }
            }
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "edit", "glyph": "h"}));
    t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": true}}));
    let params = json!({"glyph": "h", "layer": ids[0], "components": [1]});
    let alone = craft::ui::runtime::commands::CommandRef::with_params(super::ENABLE_ALIGNMENT, params.clone());
    let steps = json!({"label": "Align", "steps": [{"command": super::ENABLE_ALIGNMENT, "params": params}]});
    for command in [alone, craft::ui::runtime::commands::CommandRef::with_params(BATCH, steps)] {
        let every = super::everywhere(&t.app, &command).unwrap_or_else(|| panic!("{} runs as it is", command.id));
        assert_eq!(every.command.params["steps"], json!([]), "{}", command.id);
    }
}

/// A change that goes to every master is called what it is called in one: by the way it turns.
#[test]
fn a_switch_in_every_master_names_its_step_by_the_way_it_went() {
    let mut t = started();
    let ids = masters(&t.app.session);
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": true}}));
    for (id, given, name) in [
        ("path.setMask", json!({"mask": true}), "Mask"),
        ("path.setMask", json!({"mask": false}), "Unmask"),
        ("path.setMask", json!({"mode": "intersect"}), "Intersecting Mask"),
        ("path.setReversePaths", json!({"reverse": true}), "Reverse Paths"),
        ("path.setReversePaths", json!({"reverse": false}), "Stop Reversing Paths"),
    ] {
        let mut params = json!({"glyph": "n", "layer": ids[0], "shapes": [0]});
        params.as_object_mut().unwrap().extend(given.as_object().unwrap().clone());
        let command = craft::ui::runtime::commands::CommandRef::with_params(id, params);
        let every = super::everywhere(&t.app, &command).unwrap_or_else(|| panic!("{id} stays in one master"));
        assert_eq!((every.command.id.as_str(), &every.command.params["label"]), (BATCH, &json!(name)), "{id} {given}");
        assert_eq!(every.command.params["steps"].as_array().map(Vec::len), Some(2), "{id} {given}");
    }
}

/// "Drawn from" gives each master its own layer of the component's glyph. A master without one, and one that stands elsewhere on
/// the axis, keeps what it has and is named.
#[test]
fn a_component_is_drawn_from_its_own_layer_in_every_master() {
    let mut t = started();
    let ids = masters(&t.app.session);
    let (light, bold) = (ids[0].clone(), ids[1].clone());
    t.ok("engine.execute", json!({"command": "glyph.addComponent", "params": {"glyph": "h", "component": "o", "allMasters": true}}));
    t.app
        .session
        .edit("layers of o, and places on the axis", |font| {
            {
                let mut o = font.glyph_mut("o")?;
                for (id, master, name) in
                    [("wide-l", &light, "Wide"), ("wide-b", &bold, "Wide"), ("only-l", &light, "Only"), ("only-b", &bold, "Other")]
                {
                    let mut layer = o.layer(master).cloned().unwrap();
                    layer.id = id.into();
                    layer.info.name = Some(name.into());
                    o.layers.push(layer);
                }
            }
            for (layer, at) in font.glyph_mut("h")?.layers.iter_mut().zip([200.0, 800.0]) {
                let Some(Shape::Component(part)) = layer.shapes.get_mut(1) else { panic!("no component") };
                part.set_location(&[("wght".to_string(), at)].into());
            }
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "edit", "glyph": "h"}));
    t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": true}}));
    for (key, chosen, in_bold) in [
        ("layerName", json!(light), Some(json!(bold))),
        ("layerName", json!(bold), None),
        ("layerName", json!("wide-l"), Some(json!("wide-b"))),
        ("layerName", json!("only-l"), None),
        ("layerName", json!(""), Some(json!(""))),
        ("location", json!({"wght": 450.0}), None),
        ("location", json!({}), Some(json!({}))),
    ] {
        let params = json!({"glyph": "h", "layer": light, "component": 1, key: chosen});
        let command = craft::ui::runtime::commands::CommandRef::with_params(crate::shell::drawn_from::COMMAND, params.clone());
        let every = super::everywhere(&t.app, &command).unwrap_or_else(|| panic!("{key} {chosen} stays in one master"));
        let named: Vec<&str> = every.left_out.iter().map(|(name, _)| name.as_str()).collect();
        let Some(expected) = in_bold else {
            assert_eq!((every.command.id.as_str(), &every.command.params), (command.id.as_str(), &params), "{key} {chosen}");
            assert_eq!(named, ["Bold"], "{key} {chosen}");
            continue;
        };
        let steps = every.command.params["steps"].as_array().unwrap();
        let sent: Vec<(&Value, &Value)> = steps.iter().map(|step| (&step["params"]["layer"], &step["params"][key])).collect();
        assert_eq!(sent, [(&json!(light), &chosen), (&json!(bold), &expected)], "{key} {chosen}");
        assert!(named.is_empty(), "{key} {chosen}: {named:?}");
    }
}

/// What only moves, turns or sizes something. All else that follows the switch adds or takes away something, or says what a
/// part is.
const MOVED: &[&str] = &[
    "capComponent.setScale",
    "component.disableAutomaticAlignment",
    "component.enableAutomaticAlignment",
    "component.setInstanceLocation",
    "component.setTransform",
    "cornerComponent.setScale",
    "filter.adjustStems",
    "filter.changeWeight",
    "filter.changeXHeight",
    "filter.condenseExtend",
    "fitCurve.applyStep",
    "fitCurve.balanceHandles",
    "fitCurve.decrease",
    "fitCurve.increase",
    "fitCurve.setHandleLength",
    "glyph.transformMetrics",
    "path.alignNodesToExtremes",
    "path.harmonizeHandles",
    "path.harmonizeNodes",
    "path.makeParallel",
    "path.reshapeSegment",
    "path.roundCoordinates",
    "path.scaleToSameSize",
    "path.setCurveTension",
    "path.slideNode",
    "path.spacePoints",
    "path.toggleNodeType",
    "path.toggleNodeTypeInAllMasters",
    "path.toggleNodeTypeKeepingOutline",
    "path.toggleSuperSmooth",
    "path.transformations",
    "selection.move",
    "selection.setBoxSize",
    "selection.setHandleVector",
    "selection.setPosition",
    "smartComponent.setValue",
    "spacing.centerInWidth",
    "transform.again",
    "transform.alignBottom",
    "transform.alignCenterHorizontal",
    "transform.alignCenterVertical",
    "transform.alignLeft",
    "transform.alignRight",
    "transform.alignTop",
    "transform.distribute",
    "transform.each",
    "transform.reverseScale",
    "transform.rotateClockwise",
    "transform.rotateCounterclockwise",
    "transform.scale",
    "transform.slantDown",
    "transform.slantLeft",
    "transform.slantRight",
    "transform.slantUp",
];

/// A drawing that is left out between the masters takes what adds or takes away something, so that it still matches, and
/// nothing that only moves something. A flip, a quarter turn and a copy are none of the latter.
#[test]
fn a_drawing_that_is_left_out_takes_only_what_keeps_it_matching() {
    let mut t = started();
    let ids = masters(&t.app.session);
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    let leave = json!({"glyph": "n", "source": ids[1], "active": false});
    t.ok("engine.execute", json!({"command": "glyph.setSourceActive", "params": leave}));
    t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": true}}));
    let reaches = |id: &str, given: &Value| {
        let mut params = json!({"glyph": "n", "layer": ids[0]});
        params.as_object_mut().unwrap().extend(given.as_object().unwrap().clone());
        let command = craft::ui::runtime::commands::CommandRef::with_params(id, params);
        let command = super::everywhere(&t.app, &command).map_or(command, |every| every.command);
        let alone = [json!({"command": command.id, "params": command.params})];
        let steps: &[Value] = if command.id == BATCH { command.params["steps"].as_array().unwrap().as_slice() } else { &alone };
        let there = json!(ids[1]);
        let takes = |step: &Value| {
            let params = &step["params"];
            let names = |key: &str| params[key].as_array().is_some_and(|list| list.contains(&there));
            let all =
                params["matchLayers"] == true || step["command"].as_str().unwrap().ends_with("InAllMasters") && !params["matchLayers"].is_array();
            all || params["layer"] == there || names("layers") || names("matchLayers")
        };
        command.params["everyMaster"] == true || steps.iter().any(takes)
    };
    let follow = |id: &str| matches!(follows(id), Some(Follows::Matches | Follows::Repeats | Follows::Lists));
    let ids = glyphcraft_engine::command_specs().iter().map(|spec| spec.id).filter(|id| *id != BATCH && follow(id));
    let kept: BTreeSet<&str> = ids.filter(|id| !reaches(id, &json!({}))).collect();
    assert_eq!(kept, MOVED.iter().copied().collect());
    for (id, given, goes) in [
        ("selection.move", json!({"points": [[0, 0]], "dx": 5, "duplicate": true}), true),
        ("transform.scale", json!({"x": 120}), false),
        ("transform.scale", json!({"x": -100}), true),
        ("transform.rotateClockwise", json!({"angle": 10}), false),
        ("transform.rotateClockwise", json!({"angle": 90}), true),
        ("transform.each", json!({"scaleX": 120}), false),
        ("transform.each", json!({"scaleY": -100}), true),
        ("transform.each", json!({"rotate": 90}), true),
        ("path.transformations", json!({"string": "Transformations;ScaleX:-100;"}), true),
        ("filter.changeWeight", json!({"amount": 5}), false),
        ("filter.changeWeight", json!({"amount": 5, "cleanup": true}), true),
        ("cornerComponent.setScale", json!({"corners": [0], "scaleX": 80}), false),
        ("cornerComponent.setScale", json!({"corners": [0], "flip": "horizontal"}), true),
    ] {
        assert_eq!(reaches(id, &given), goes, "{id} {given}");
    }

    let space = craft::ui::runtime::commands::CommandRef::with_params(super::AUTO_SPACE, json!({"glyphs": ["n", "o"]}));
    let every = super::everywhere(&t.app, &space).unwrap();
    let steps = every.command.params["steps"].as_array().unwrap();
    let of = |step: &Value| (step["params"]["glyphs"].clone(), step["params"]["masters"].as_array().unwrap().len());
    assert_eq!(steps.iter().map(of).collect::<Vec<_>>(), [(json!(["n"]), 1), (json!(["o"]), 2)]);
}
