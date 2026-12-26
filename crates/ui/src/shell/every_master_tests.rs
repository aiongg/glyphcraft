//! What changes how a glyph is built goes to all its masters, as the window sends it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_engine::interp::{Designspace, missing};
use glyphcraft_engine::model::{Anchor, Font, Glyph, Layer, Node, NodeKind, Path, Shape};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::{ONLY, Open, for_chosen, keep, left_out, message, offered};
use crate::app::Msg;
use crate::app::clipboard::{PasteKind, paste_msg};
use crate::app::targets::BATCH;
use crate::places::testing::{font, go, masters, said, steps};
use crate::testing::TestApp;

/// Three masters, Regular, Bold and Black, with a style between the first two. n has two paths that overlap, an o and an
/// anchor, at other places in each master.
fn three() -> Session {
    let mut s = font();
    s.edit("a third master", |font| {
        let mut black = font.masters[1].clone();
        (black.id, black.name, black.location) = ("m03".into(), "Black".into(), PerAxis::as_read(vec![1200.0]));
        Arc::make_mut(&mut font.masters).push(black);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            let mut g = font.glyph_mut(&name)?;
            let mut layer = g.layers[1].clone();
            (layer.id, layer.master) = ("m03".into(), "m03".into());
            layer.width += 90.0;
            g.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    for (nth, master) in ["m01", "m02", "m03"].into_iter().enumerate() {
        let more = 10 * nth;
        let on = |extra: Value| {
            let mut params = json!({"glyph": "n", "layer": master});
            params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            params
        };
        s.execute("path.addRectangle", &on(json!({"x": 300 + more, "y": -50, "width": 200 + more, "height": 200 + more}))).unwrap();
        s.execute("glyph.addComponent", &on(json!({"component": "o"}))).unwrap();
        s.execute("anchor.add", &on(json!({"name": "top", "x": 200 + more, "y": 500 + more}))).unwrap();
    }
    s
}

/// The window with n in Edit at Regular.
fn opened() -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = three();
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    assert_eq!(masters(&t.app.session), ["m01", "m02", "m03"]);
    t
}

fn n(t: &TestApp) -> Arc<Glyph> {
    Arc::clone(t.app.session.font().unwrap().glyph("n").unwrap())
}

/// Runs `command` as a panel or a menu does.
fn run(t: &mut TestApp, command: CommandRef) {
    t.app.sent.push(Msg::Run(command));
    t.frames(3);
}

/// The masters whose drawing differs between the two.
fn changed(before: &Glyph, after: &Glyph) -> Vec<String> {
    before.layers.iter().zip(&after.layers).filter(|(old, new)| old != new).map(|(old, _)| old.id.clone()).collect()
}

/// Whether every style of the font can be calculated for n.
fn calculates(t: &TestApp) -> bool {
    let font = t.app.session.font().unwrap();
    missing::styles(font, &Designspace::new(font).unwrap(), "n").is_empty()
}

type Case = (&'static str, Value, Option<(&'static str, Value)>);

/// The commands of the list, each with what it gets besides the glyph and the layer, and what is done before it in every
/// master.
fn cases() -> Vec<Case> {
    vec![
        ("anchor.add", json!({"name": "bottom", "x": 100, "y": 0}), None),
        ("anchor.remove", json!({"anchors": ["top"]}), None),
        ("anchor.rename", json!({"anchor": "top", "name": "above"}), None),
        ("component.decompose", json!({"components": [2]}), None),
        ("component.setBaseGlyph", json!({"components": [2], "base": "h"}), None),
        ("edit.delete", json!({"points": [[0, 1]]}), None),
        ("edit.delete", json!({"shapes": [1]}), None),
        ("edit.delete", json!({"shapes": [2]}), None),
        ("filter.roundCorners", json!({"radius": 10}), None),
        ("glyph.addComponent", json!({"component": "o"}), None),
        ("glyph.decomposeGlyph", json!({}), None),
        ("glyph.setComponents", json!({"components": ["o", "h"]}), None),
        ("glyph.setShapeOrder", json!({"order": [1, 0, 2]}), None),
        ("glyph.swapShapes", json!({"a": 0, "b": 1}), None),
        ("path.addNodesAtLine", json!({"from": [0, 250], "to": [700, 250]}), None),
        ("path.correctPathDirection", json!({}), Some(("path.reverseContours", json!({"shapes": [0]})))),
        ("path.deleteAndBreak", json!({"points": [[0, 1]]}), None),
        ("path.insertNode", json!({"segment": [0, 1]}), None),
        ("path.eraseOpenCorners", json!({}), Some(("path.openCorner", json!({"points": [[0, 1]]})))),
        ("path.loopCorner", json!({"points": [[0, 1]], "size": 20}), None),
        ("path.makeArc", json!({"segments": [[0, 1]]}), None),
        ("path.makeInkTrap", json!({"points": [[0, 1]], "width": 20}), None),
        ("path.makeNodeFirst", json!({"point": [0, 2]}), None),
        ("path.openCorner", json!({"points": [[0, 1]]}), None),
        ("path.removeOverlap", json!({}), None),
        ("path.reverseContours", json!({"shapes": [0]}), None),
        ("path.setCorner", json!({"points": [[0, 1]], "kind": "round", "size": 20}), None),
        ("transform.booleanSubtract", json!({"shapes": [1]}), None),
        ("transform.booleanUnion", json!({}), None),
        ("transform.mirrorHorizontal", json!({"shapes": [0]}), None),
        ("transform.mirrorVertical", json!({}), None),
        ("transform.rotateClockwise", json!({"angle": 90}), None),
    ]
}

/// Each goes to all three masters with Edit All Masters off, they match and every style is calculated afterwards, and one
/// undo takes all of it back. Kept to one master it changes that one.
#[test]
fn what_builds_a_glyph_goes_to_all_its_masters_and_one_undo_takes_it_back() {
    for (id, extra, first) in cases() {
        let mut t = opened();
        assert!(calculates(&t), "the masters match to begin with");
        for master in masters(&t.app.session) {
            if let Some((id, extra)) = &first {
                let mut params = extra.clone();
                params["glyph"] = json!("n");
                params["layer"] = json!(master);
                t.app.session.execute(id, &params).unwrap();
            }
        }
        t.frames(2);
        let mut params = extra.clone();
        params["glyph"] = json!("n");
        params["layer"] = json!("m01");
        let command = CommandRef::with_params(id, params);
        let (before, start) = (n(&t), steps(&t));

        run(&mut t, command.clone());
        let case = format!("{id} {extra}: {}", t.app.status);
        assert_eq!(changed(&before, &n(&t)), ["m01", "m02", "m03"], "{case}");
        assert!(calculates(&t), "{case}");
        assert_eq!(steps(&t), start + 1, "{case}");
        run(&mut t, CommandRef::new("edit.undo"));
        assert!(*n(&t) == *before, "{case}: undo");

        let mut only = command;
        keep(&mut only, None);
        run(&mut t, only);
        assert_eq!(changed(&before, &n(&t)), ["m01"], "{case}: kept to Regular");
    }
}

/// What only moves something stays with the master in use, and so do turns by another angle.
#[test]
fn what_only_moves_stays_with_the_master_in_use() {
    let cases = [
        ("selection.move", json!({"points": [[0, 1]], "dx": 10, "dy": 0})),
        ("transform.rotateClockwise", json!({"angle": 30})),
        ("transform.scale", json!({"x": 120, "y": 120})),
    ];
    for (id, extra) in cases {
        let mut t = opened();
        let before = n(&t);
        let mut params = extra;
        params["glyph"] = json!("n");
        params["layer"] = json!("m01");
        run(&mut t, CommandRef::with_params(id, params));
        assert_eq!(changed(&before, &n(&t)), ["m01"], "{id}: {}", t.app.status);
    }
}

/// Center in Width moves the drawing, so it follows the switch, and so does Auto Space in Edit. Each master is measured by itself,
/// so one that is built differently takes part.
#[test]
fn spacing_a_glyph_follows_the_switch_whether_the_masters_match_or_not() {
    let cases = [
        ("spacing.centerInWidth", json!({"glyphs": ["n"], "layer": "m01"})),
        ("spacing.autoSpace", json!({"glyphs": ["n"], "method": "custom", "percentOfUpm": 7})),
    ];
    for (id, params) in cases {
        for on in [false, true] {
            let mut t = opened();
            t.app.session.execute("path.insertNode", &json!({"glyph": "n", "layer": "m02", "segment": [0, 1]})).unwrap();
            t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
            t.frames(2);
            let before = n(&t);
            run(&mut t, CommandRef::with_params(id, params.clone()));
            let wanted: &[&str] = if on { &["m01", "m02", "m03"] } else { &["m01"] };
            assert_eq!(changed(&before, &n(&t)), wanted, "{id}, the switch {on}: {}", t.app.status);
        }
    }
}

/// The message says in how many masters it was done, names one that was left out, and after a change of one master the styles
/// that can't be calculated any more. Its button does the command in all masters.
#[test]
fn the_window_says_which_masters_changed() {
    let decompose = || CommandRef::with_params("glyph.decomposeGlyph", json!({"glyphs": ["n"], "layer": "m01"}));
    let mut t = opened();
    let whole = n(&t);
    run(&mut t, decompose());
    assert_eq!(said(&mut t), "Glyph decomposed in 3 masters");
    let everywhere = n(&t);
    run(&mut t, CommandRef::new("edit.undo"));

    t.app.fire(CommandRef::with_params(ONLY, json!({"command": "glyph.decomposeGlyph"})));
    t.frames(3);
    assert_eq!(said(&mut t), "Glyph decomposed in Regular only. Medium is unavailable.");
    assert_eq!(changed(&whole, &n(&t)), ["m01"]);
    let label = t.app.session.active().unwrap().history.undo.last().unwrap().label.to_string();
    assert_eq!(label, "Decompose Glyph in Regular Only");
    crate::places::testing::press(&mut t, "Decompose Glyph in All Masters");
    assert!(*n(&t) == *everywhere, "{}", t.app.status);

    // Bold has a path more: it is left alone, whatever stands at the same place in its list.
    let mut t = opened();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "n", "layer": "m02", "x": 0, "y": 600, "width": 50, "height": 50})).unwrap();
    t.frames(2);
    let before = n(&t);
    run(&mut t, decompose());
    assert_eq!(changed(&before, &n(&t)), ["m01", "m03"]);
    assert_eq!(said(&mut t), "Glyph decomposed in 2 of 3 masters. Bold doesn’t match.");
}

/// Masters with as many nodes, but not the same ones, are named with what comes of it, and Undo beside it, whatever else there is to
/// say.
#[test]
fn a_master_whose_nodes_no_longer_pair_up_is_named() {
    for (other, first) in [(false, " in 3 masters."), (true, " in 2 of 3 masters. Black doesn’t match.")] {
        let mut t = opened();
        t.app
            .session
            .edit("bars", |font| {
                for (nth, layer) in font.glyph_mut("n")?.layers.iter_mut().enumerate() {
                    let (w, h) = if nth == 1 { (240.0, 120.0) } else { (120.0, 240.0) };
                    let nodes = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
                    let bar = Shape::Path(Path::new(true, nodes.into()));
                    (layer.shapes, layer.anchors) = (vec![bar.clone()], Vec::new());
                    if other && nth == 2 {
                        layer.shapes.push(bar);
                    }
                }
                Ok(())
            })
            .unwrap();
        t.frames(2);
        let before = n(&t);
        let rough = json!({"glyphs": ["n"], "layer": "m01", "segmentLength": 60, "horizontal": 5, "vertical": 5, "seed": 1});
        run(&mut t, CommandRef::with_params("filter.roughen", rough));
        let words = said(&mut t);
        assert!(
            words.as_str().is_some_and(|w| w.ends_with(&format!("{first} The nodes in Bold no longer match, so weights in between are distorted."))),
            "{words}"
        );
        crate::places::testing::press(&mut t, "Undo");
        assert!(changed(&before, &n(&t)).is_empty());
    }
}

/// One master is named, also when all that is drawn in it was deleted; of several glyphs the message says how many changed.
#[test]
fn the_message_counts_masters_for_one_glyph_and_glyphs_for_several() {
    let mut t = opened();
    run(&mut t, CommandRef::with_params("edit.delete", json!({"glyph": "n", "layer": "m01", "shapes": [0, 1, 2]})));
    assert_eq!(said(&mut t), "Deleted in Regular only. Medium is unavailable.");

    let mut t = opened();
    t.app.session.execute("path.addRectangle", &json!({"glyph": "n", "layer": "m02", "x": 0, "y": 600, "width": 50, "height": 50})).unwrap();
    t.frames(2);
    run(&mut t, CommandRef::with_params("transform.mirrorHorizontal", json!({"glyphs": ["n", "o"], "layer": "m01"})));
    assert_eq!(said(&mut t), "Flipped in 1 of 2 glyphs, 3 masters. Bold doesn’t match: n.");
}

/// A path put elsewhere is not said to be deleted, and nothing offers to take it out of the other masters.
#[test]
fn a_move_in_one_master_is_said_to_be_a_move() {
    let mut t = opened();
    let before = n(&t);
    let on = json!({"glyph": "n", "layer": "m01", "side": "foreground", "shapes": [0]});
    let mut taken = on.clone();
    taken["matchLayers"] = json!(false);
    let steps = json!([{"command": "path.addSelectionToBackground", "params": on}, {"command": "edit.delete", "params": taken}]);
    run(&mut t, CommandRef::with_params(BATCH, json!({"label": "Move to Background", "steps": steps})));
    assert_eq!(said(&mut t), "Moved in Regular only. Medium is unavailable.");
    let label = t.app.session.active().unwrap().history.undo.last().unwrap().label.to_string();
    assert_eq!(label, "Move to Background");
    let offers = t.ok("ui.elements", json!({"limit": 2000}))["elements"].to_string();
    assert!(!offers.contains("Delete in All Masters"), "{offers}");
    crate::places::testing::press(&mut t, "Undo");
    assert!(changed(&before, &n(&t)).is_empty());
}

/// A long list ends with a number, and the button opens Glyphs at that master with all of them selected.
#[test]
fn the_glyphs_that_were_left_out_are_a_press_away() {
    let mut t = opened();
    for glyph in ["n", "o", "h", "H"] {
        t.app.session.execute("path.insertNode", &json!({"glyph": glyph, "layer": "m02", "segment": [0, 1]})).unwrap();
    }
    t.frames(2);
    run(&mut t, CommandRef::with_params("transform.mirrorHorizontal", json!({"glyphs": ["n", "o", "h", "H"], "layer": "m01"})));
    assert_eq!(said(&mut t), "Flipped in 0 of 4 glyphs, 3 masters. Bold doesn’t match: n, o, h and 1 more.");
    crate::places::testing::press(&mut t, "Show 4 Glyphs");
    t.frames(3);
    assert_eq!(t.app.places.as_ref().unwrap().active().place, crate::places::glyphs::DEF.id);
    assert_eq!(t.app.view.tabs().selected(), ["H", "h", "n", "o"]);
    assert_eq!(super::in_use(&t.app).map(|(_, name)| name).as_deref(), Some("Bold"));
}

/// A locked glyph is not among those that changed, and a locked component does not take its glyph out of them.
#[test]
fn what_is_locked_is_not_said_to_have_changed() {
    let lock = |t: &mut TestApp, glyph: &str| {
        t.app
            .session
            .edit("lock", |font| {
                font.glyph_mut(glyph)?.info.locked = true;
                Ok(())
            })
            .unwrap()
    };
    let flip = |glyphs: Value| CommandRef::with_params("transform.mirrorHorizontal", json!({"glyphs": glyphs, "layer": "m01"}));
    let mut t = opened();
    lock(&mut t, "o");
    run(&mut t, flip(json!(["o"])));
    let words = said(&mut t).to_string();
    assert!(words.contains("Locked") && !words.contains("masters"), "{words}");
    run(&mut t, flip(json!(["n", "o"])));
    assert_eq!(said(&mut t), "Flipped in 1 of 2 glyphs, 3 masters. Locked: o.");

    let mut t = opened();
    for master in masters(&t.app.session) {
        for glyph in ["n", "h"] {
            t.app.session.execute("glyph.addComponent", &json!({"glyph": glyph, "layer": master, "component": "o"})).unwrap();
        }
    }
    t.app
        .session
        .edit("lock a component", |font| {
            let mut glyph = font.glyph_mut("n")?;
            let Some(Shape::Component(o)) = glyph.layers[0].shapes.last_mut() else { panic!("no component") };
            o.info.locked = true;
            Ok(())
        })
        .unwrap();
    t.frames(2);
    run(&mut t, CommandRef::with_params("glyph.decomposeGlyph", json!({"glyphs": ["n", "h"], "layer": "m01"})));
    assert_eq!(said(&mut t), "2 glyphs decomposed in 3 masters");
    assert!(calculates(&t), "the locked component stays in every master");
}

/// Of several glyphs, one that a locked path keeps from a merge is named with that reason.
#[test]
fn a_glyph_that_a_locked_path_keeps_from_a_merge_is_named() {
    let mut t = opened();
    for master in masters(&t.app.session) {
        for at in [1000, 1050] {
            let square = json!({"glyph": "o", "layer": master, "x": at, "y": at - 1000, "width": 100, "height": 100});
            t.app.session.execute("path.addRectangle", &square).unwrap();
        }
    }
    t.app.session.execute("path.lockPath", &json!({"glyph": "n", "layer": "m02", "shapes": [0]})).unwrap();
    t.frames(2);
    run(&mut t, CommandRef::with_params("path.removeOverlap", json!({"glyphs": ["n", "o"], "layer": "m01"})));
    let words = said(&mut t).to_string();
    assert!(words.contains(" of 2 glyphs") && words.contains("Not merged, a locked path would change: n."), "{words}");
}

/// A part that is locked in another master is named with it, and so is one that keeps a command from doing anything. The button
/// shows its row in Layers, at that master.
#[test]
fn a_locked_part_is_named_with_its_master() {
    let lock = |t: &mut TestApp, layer: usize| {
        let edit = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            let mut glyph = font.glyph_mut("n")?;
            let Some(Shape::Component(o)) = glyph.layers[layer].shapes.last_mut() else { panic!("no component") };
            o.info.locked = true;
            Ok(())
        };
        t.app.session.edit("lock", edit).unwrap();
        t.frames(2);
    };
    let decompose = || CommandRef::with_params("glyph.decomposeGlyph", json!({"glyphs": ["n"], "layer": "m01"}));
    let flip = |glyphs: Value| CommandRef::with_params("transform.mirrorHorizontal", json!({"glyphs": glyphs, "layer": "m01"}));
    // Only the row that is lit counts, not any with a lock.
    let layers_show = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let elements = all["elements"].as_array().unwrap();
        elements.iter().any(|e| e["label"] == "Unlock Layer") && elements.iter().any(|e| e["label"] == "o" && e["toggled"] == true)
    };
    let mut t = opened();
    lock(&mut t, 1);
    run(&mut t, flip(json!(["n"])));
    assert_eq!(said(&mut t), "Flipped in 3 masters. The letter o is locked in Bold and stays as it is.");
    assert!(calculates(&t));
    run(&mut t, flip(json!(["n", "h"])));
    assert_eq!(said(&mut t), "Flipped in 1 of 2 glyphs, 3 masters. Locked in Bold: n.");
    let before = n(&t);
    run(&mut t, decompose());
    assert_eq!(said(&mut t), "Nothing changed. The letter o is locked in Bold.");
    assert!(*n(&t) == *before);
    crate::places::testing::press(&mut t, "Show Bold");
    t.frames(3);
    assert_eq!(super::in_use(&t.app).map(|(_, name)| name).as_deref(), Some("Bold"));
    assert!(layers_show(&mut t), "{}", t.app.status);

    let mut t = opened();
    lock(&mut t, 0);
    run(&mut t, decompose());
    assert_eq!(said(&mut t), "Nothing changed. The letter o is locked.");
    crate::places::testing::press(&mut t, "Show in Layers");
    t.frames(3);
    assert!(layers_show(&mut t), "{}", t.app.status);
}

/// In another language the message is translated as a whole, with the name of the master as it is, and the status line keeps the
/// English.
#[test]
fn the_message_of_a_locked_part_is_drawn_in_the_language_of_the_window() {
    let mut t = opened();
    let edit = |font: &mut Font| -> glyphcraft_engine::Result<()> {
        let mut glyph = font.glyph_mut("n")?;
        let Some(Shape::Component(o)) = glyph.layers[1].shapes.last_mut() else { panic!("no component") };
        o.info.locked = true;
        Ok(())
    };
    t.app.session.edit("lock", edit).unwrap();
    t.ok("engine.execute", json!({"command": "settings.set", "params": {"id": crate::app::tongue::SETTING, "value": "pseudo"}}));
    t.frames(2);
    run(&mut t, CommandRef::with_params("transform.mirrorHorizontal", json!({"glyphs": ["n"], "layer": "m01"})));
    assert_eq!(t.app.status, "Flipped in 3 masters. The letter o is locked in Bold and stays as it is.");
    t.frames(10);
    // `ui.inspect` tells a program the English; this is what a person reads.
    let shown = t.frames.texts().iter().find(|run| run.text.contains("Flipped") && run.text.contains("Bold"));
    let shown = shown.expect("the message is drawn").text.clone();
    // The test language stands in brackets around every translated text.
    let mut depth = 0_i32;
    let mut outside = String::new();
    for c in shown.chars() {
        match c {
            '⟦' => depth += 1,
            '⟧' => depth -= 1,
            _ if depth == 0 && c.is_alphabetic() => outside.push(c),
            _ => {}
        }
    }
    assert_eq!(outside, "", "{shown}");
}

/// Also in a font with one master a command says that all it could change is locked.
#[test]
fn a_font_with_one_master_says_that_everything_is_locked() {
    let mut t = opened();
    let one = |font: &mut Font| -> glyphcraft_engine::Result<()> {
        Arc::make_mut(&mut font.masters).truncate(1);
        let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
        for name in names {
            font.glyph_mut(&name)?.layers.truncate(1);
        }
        let mut glyph = font.glyph_mut("n")?;
        let o = glyph.layers[0].shapes[2].clone();
        glyph.layers[0].shapes.push(o);
        for shape in &mut glyph.layers[0].shapes {
            if let Shape::Component(component) = shape {
                component.info.locked = true;
            }
        }
        Ok(())
    };
    t.app.session.edit("one master", one).unwrap();
    t.frames(2);
    run(&mut t, CommandRef::with_params("glyph.decomposeGlyph", json!({"glyphs": ["n"], "layer": "m01"})));
    assert_eq!(said(&mut t), "Nothing changed. All components are locked.");
    go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
    t.frames(2);
    let refused = t.app.run_now(Msg::Shell(CommandRef::with_params(ONLY, json!({"command": "edit.paste"}))), false);
    assert_eq!(refused.err().as_deref(), Some("Open a glyph in Edit to cut or paste in one master only."));
}

/// Correct Path Direction says something each time: in which master a path was turned, also when that is not the one in use, or
/// that all was right.
#[test]
fn correcting_directions_names_the_master_that_was_wrong() {
    let correct = |glyphs: Value| CommandRef::with_params("path.correctPathDirection", json!({"glyphs": glyphs, "layer": "m01"}));
    // The component stands first in n.
    let turn = |t: &mut TestApp, glyph: &str, layers: &[&str]| {
        let at = usize::from(glyph == "n");
        for layer in layers {
            t.app.session.execute("path.reverseContours", &json!({"glyph": glyph, "layer": layer, "shapes": [at]})).unwrap();
        }
        t.frames(2);
    };
    let mut t = opened();
    t.app.session.execute("path.correctPathDirectionForAllMasters", &json!({"glyphs": ["n", "h", "H"]})).unwrap();
    t.frames(2);
    let right = n(&t);
    let start = steps(&t);
    run(&mut t, correct(json!(["n"])));
    assert_eq!(said(&mut t), "Nothing changed. All paths run the right way.");
    assert_eq!(steps(&t), start);
    let cases: [(&[&str], &str); 3] = [
        (&["m02"], "Path direction corrected in Bold only"),
        (&["m02", "m03"], "Path direction corrected in 2 masters"),
        (&["m01", "m02", "m03"], "Path direction corrected in 3 masters"),
    ];
    for (wrong, words) in cases {
        turn(&mut t, "n", wrong);
        run(&mut t, correct(json!(["n"])));
        assert_eq!(said(&mut t), words, "{wrong:?}");
        assert!(changed(&right, &n(&t)).is_empty() && calculates(&t), "{wrong:?}");
    }
    turn(&mut t, "h", &["m02"]);
    run(&mut t, correct(json!(["n", "h", "H"])));
    assert_eq!(said(&mut t), "Path direction corrected in 1 of 3 glyphs, Bold only");
    turn(&mut t, "h", &["m01", "m03"]);
    run(&mut t, correct(json!(["n", "h", "H"])));
    assert_eq!(said(&mut t), "Path direction corrected in 1 of 3 glyphs, 2 masters");
    let mut only = correct(json!(["n"]));
    keep(&mut only, None);
    run(&mut t, only);
    assert_eq!(said(&mut t), "Nothing changed. All paths run the right way in Regular.");
}

/// With the clock the app has, a command that a lock keeps from everything leaves no undo step and an unchanged font, and the
/// message says so.
#[test]
fn a_lock_that_keeps_everything_leaves_no_trace() {
    let mut t = opened();
    let now = std::sync::atomic::AtomicI64::new(1_000);
    let clock = move || Some(now.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    t.app.session.set_clock(Some(Arc::new(clock)));
    let lock = |font: &mut Font| -> glyphcraft_engine::Result<()> {
        let mut glyph = font.glyph_mut("n")?;
        let Some(Shape::Component(o)) = glyph.layers[1].shapes.last_mut() else { panic!("no component") };
        o.info.locked = true;
        Ok(())
    };
    t.app.session.edit("lock", lock).unwrap();
    t.frames(2);
    let (before, start) = (Arc::clone(&t.app.session.doc().unwrap().font), steps(&t));
    for (id, extra) in [("glyph.decomposeGlyph", json!({"glyphs": ["n"]})), ("component.decompose", json!({"glyph": "n", "components": [2]}))] {
        let mut params = extra;
        params["layer"] = json!("m01");
        run(&mut t, CommandRef::with_params(id, params));
        assert_eq!(said(&mut t), "Nothing changed. The letter o is locked in Bold.", "{id}");
        assert_eq!(steps(&t), start, "{id}");
        assert!(Arc::ptr_eq(&t.app.session.doc().unwrap().font, &before), "{id}: the font does not count as modified");
    }
}

/// Backspace that takes back the only node of a path being drawn says nothing of the masters.
#[test]
fn taking_back_the_first_node_of_a_path_says_nothing() {
    for on in [false, true] {
        let mut t = opened();
        t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
        t.ok("ui.tool.select", json!({"tool": "draw"}));
        let event = |kind: &str| json!({"kind": kind, "x": 560, "y": 620});
        let before = n(&t);
        t.ok("ui.pointer", json!({"events": [event("down"), event("up")]}));
        t.frames(2);
        assert!(!changed(&before, &n(&t)).is_empty(), "a node is drawn");
        crate::places::testing::key(&mut t, "Backspace", json!({}));
        assert!(changed(&before, &n(&t)).is_empty(), "and taken back, with the switch {on}");
        assert!(!said(&mut t).to_string().contains("Regular"), "the switch {on}: {}", t.app.status);
    }
}

/// A batch for masters that somebody chose stays with them, also when it is a single one and whatever Edit All Masters says.
#[test]
fn a_batch_for_chosen_masters_goes_to_no_other() {
    for on in [false, true] {
        let mut t = opened();
        t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
        let before = n(&t);
        let steps = json!([{"command": "path.reverseContours", "params": {"glyphs": ["n"], "layer": "m02"}}]);
        run(&mut t, for_chosen(CommandRef::with_params("command.batch", json!({"label": "Test", "steps": steps}))));
        assert_eq!(changed(&before, &n(&t)), ["m02"], "the switch {on}: {}", t.app.status);
    }
}

/// The dialog of a row under "In Regular Only" of the right click is for that master.
#[test]
fn the_right_click_keeps_a_dialog_to_the_master_in_use() {
    use glyphcraft_tools::{Item, Selection};
    let mut t = opened();
    // A path is selected by its nodes: the click on its lower edge keeps them.
    t.app.select(Selection::from_items((0..4).map(|node| Item::Point(1, node))));
    let before = n(&t);
    t.ok("ui.contextMenu.list", json!({"x": 480, "y": -40}));
    t.ok("ui.contextMenu.invoke", json!({"command": ONLY, "value": "glyph.componentFromSelection"}));
    t.ok("ui.dialog.confirm", json!({}));
    assert_eq!(changed(&before, &n(&t)), ["m01"], "{}", t.app.status);
}

/// What stands on each layer, whatever its order in the list and which node a path begins with.
fn drawn(glyph: &Glyph) -> Vec<Vec<String>> {
    let one = |shape: &Shape| match shape {
        Shape::Path(path) => {
            let mut nodes: Vec<String> = path.nodes.iter().map(|n| format!("{} {}", n.x, n.y)).collect();
            nodes.sort();
            format!("path {nodes:?}")
        }
        Shape::Component(c) => format!("{} {:?}", c.glyph, c.transform),
        _ => String::new(),
    };
    let on = |layer: &Layer| -> Vec<String> {
        let anchors = layer.anchors.iter().map(|a| format!("{} {} {}", a.name, a.x, a.y));
        let mut parts: Vec<String> = layer.shapes.iter().map(one).chain(anchors).collect();
        parts.sort();
        parts
    };
    glyph.layers.iter().map(on).collect()
}

/// Runs a clipboard command on n at the first master, as its menu row does, and gives the text for the clipboard, which the next
/// frame hands to the system.
fn clip(t: &mut TestApp, id: &str, more: &Value) -> String {
    let mut params = json!({"glyph": "n", "layer": "m01"});
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    t.app.clipboard.out = None;
    t.app.sent.push(Msg::Run(CommandRef::with_params(id.to_string(), params)));
    t.app.drain();
    let out = t.app.clipboard.out.clone().unwrap_or_default();
    t.frames(3);
    out
}

/// Cut takes from every master and Paste gives each its own back, whatever was cut and whether Edit All Masters is on or off. Each is
/// one step, and the message counts the masters.
#[test]
fn cut_and_paste_leave_every_master_as_it_was() {
    let cuts = [json!({"shapes": [1]}), json!({"points": [[1, 0], [1, 1], [1, 2], [1, 3]]}), json!({"shapes": [2]}), json!({"anchors": ["top"]})];
    for on in [false, true] {
        for cut in &cuts {
            let mut t = opened();
            t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
            let (before, began) = (n(&t), steps(&t));
            let text = clip(&mut t, "edit.cut", cut);
            let less = n(&t);
            assert_eq!(changed(&before, &less), ["m01", "m02", "m03"], "{cut}, the switch {on}: {}", t.app.status);
            assert_eq!((said(&mut t), steps(&t)), (json!("Cut in 3 masters"), began + 1), "{cut}, the switch {on}");
            clip(&mut t, "edit.paste", &json!({"text": text, "holes": true}));
            assert_eq!(drawn(&n(&t)), drawn(&before), "{cut}, the switch {on}: {}", t.app.status);
            assert_eq!((said(&mut t), steps(&t)), (json!("Pasted in 3 masters"), began + 2), "{cut}, the switch {on}");
            assert!(calculates(&t));
            run(&mut t, CommandRef::new("edit.undo"));
            assert_eq!(drawn(&n(&t)), drawn(&less), "one undo takes the paste back");
            run(&mut t, CommandRef::new("edit.undo"));
            assert_eq!(drawn(&n(&t)), drawn(&before), "one undo takes the cut back");
        }
    }
}

/// With Edit All Masters on, a master that was empty stays empty after Cut and Paste, and the message names it.
#[test]
fn a_paste_draws_nothing_in_a_master_that_was_empty() {
    let mut t = opened();
    t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": true}}));
    t.app
        .session
        .edit("empty", |font| {
            font.glyph_mut("n")?.layers[2].shapes.clear();
            Ok(())
        })
        .unwrap();
    t.frames(2);
    let before = n(&t);
    let text = clip(&mut t, "edit.cut", &json!({"shapes": [0, 1, 2]}));
    clip(&mut t, "edit.paste", &json!({"text": text}));
    assert_eq!(drawn(&n(&t)), drawn(&before), "{}", t.app.status);
    assert_eq!(said(&mut t), "Pasted in 1 of 3 masters. The copy has nothing for Black.");
}

/// Empties the drawing of `glyph` in the masters from the one at `first` on.
fn clear(t: &mut TestApp, glyph: &str, first: usize) {
    let edit = |font: &mut Font| -> glyphcraft_engine::Result<()> {
        font.glyph_mut(glyph)?.layers.iter_mut().skip(first).for_each(|layer| layer.shapes.clear());
        Ok(())
    };
    t.app.session.edit("clear", edit).unwrap();
    t.frames(2);
}

/// Takes the second path of n out of the masters `layers`.
fn without_the_second(t: &mut TestApp, layers: &[usize]) {
    let edit = |font: &mut Font| -> glyphcraft_engine::Result<()> {
        let mut glyph = font.glyph_mut("n")?;
        for layer in layers {
            glyph.layers[*layer].shapes.remove(1);
        }
        Ok(())
    };
    t.app.session.edit("without the second", edit).unwrap();
    t.frames(2);
}

fn switch(t: &mut TestApp, on: bool) {
    t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
}

/// A cut that is kept to Regular copies from the other masters too, so a plain Paste brings nothing to one that had nothing, though it
/// matches Regular once the part is gone. The path comes back after the component, so Black, where it stands before it, still
/// doesn't match, and of the two masters that were left alone the message names that one.
#[test]
fn a_cut_in_one_master_brings_nothing_to_the_others() {
    for on in [false, true] {
        for (all, why) in [(true, "The copy has nothing for Black."), (false, "Black doesn’t match.")] {
            let mut t = opened();
            switch(&mut t, on);
            let cut = if all {
                clear(&mut t, "n", 2);
                json!({"shapes": [0, 1, 2], "matchLayers": false})
            } else {
                without_the_second(&mut t, &[1]);
                json!({"shapes": [1], "matchLayers": false})
            };
            let before = n(&t);
            let text = clip(&mut t, "edit.cut", &cut);
            assert_eq!(changed(&before, &n(&t)), ["m01"], "{cut}, the switch {on}");
            clip(&mut t, "edit.paste", &json!({"text": text}));
            assert_eq!(drawn(&n(&t)), drawn(&before), "{cut}, the switch {on}: {}", t.app.status);
            assert_eq!(said(&mut t), format!("Pasted in 1 of 3 masters. {why}"), "{cut}, the switch {on}");
        }
    }
}

/// In another glyph Edit All Masters decides whether a master for which the copy has nothing gets the same as Regular. The message
/// names it in both cases. One that didn't match Regular before is left alone.
#[test]
fn in_another_glyph_the_switch_fills_the_masters_that_match() {
    // The masters of H that are empty, from this one on; the switch; which masters of H change; and the message.
    let cases: [(usize, bool, &[&str], &str); 5] = [
        (0, true, &["m01", "m02", "m03"], "Pasted in 3 masters. Black got the same drawing as Regular."),
        (0, false, &["m01", "m02"], "Pasted in 2 of 3 masters. The copy has nothing for Black."),
        (3, true, &["m01", "m02", "m03"], "Pasted in 3 masters. Black got the same drawing as Regular."),
        (3, false, &["m01", "m02"], "Pasted in 2 of 3 masters. The copy has nothing for Black."),
        (1, true, &["m01"], "Pasted in 1 of 3 masters. Nothing is drawn in Bold yet."),
    ];
    for (first, on, masters, words) in cases {
        let mut t = opened();
        switch(&mut t, on);
        clear(&mut t, "n", 2);
        clear(&mut t, "H", first);
        let text = clip(&mut t, "edit.copy", &json!({"shapes": [1]}));
        let big = |t: &TestApp| Arc::clone(t.app.session.font().unwrap().glyph("H").unwrap());
        let before = big(&t);
        run(&mut t, CommandRef::with_params("edit.paste", json!({"glyph": "H", "layer": "m01", "text": text})));
        let after = big(&t);
        assert_eq!(changed(&before, &after), masters, "from {first}, the switch {on}: {}", t.app.status);
        assert_eq!(said(&mut t), words, "from {first}, the switch {on}");
        assert_eq!(after.layers[0].shapes.last() == after.layers[2].shapes.last(), masters.len() == 3, "from {first}, the switch {on}");
    }
}

/// A master that gets the shape of Regular keeps its anchor, and one that gets nothing so is not named.
#[test]
fn a_filled_master_keeps_its_anchor() {
    for (parts, words) in [
        (json!({"shapes": [1], "anchors": ["top"]}), "Pasted in 3 masters. Black got the same drawing as Regular."),
        (json!({"anchors": ["top"]}), "Pasted in 2 masters"),
    ] {
        let mut t = opened();
        switch(&mut t, true);
        let edit = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            for (nth, layer) in font.glyph_mut("H")?.layers.iter_mut().enumerate() {
                layer.anchors.push(Anchor::new("top", 11.0, 600.0 + nth as f64));
            }
            let mut n = font.glyph_mut("n")?;
            n.layers[2].anchors.clear();
            if parts.get("shapes").is_some() {
                n.layers[2].shapes.clear();
            }
            Ok(())
        };
        t.app.session.edit("anchors", edit).unwrap();
        t.frames(2);
        let text = clip(&mut t, "edit.copy", &parts);
        run(&mut t, CommandRef::with_params("edit.paste", json!({"glyph": "H", "layer": "m01", "text": text})));
        let big = Arc::clone(t.app.session.font().unwrap().glyph("H").unwrap());
        assert_eq!(big.layers[2].anchors, [Anchor::new("top", 11.0, 602.0)], "{parts}");
        assert_eq!(said(&mut t), words, "{parts}");
    }
}

/// An anchor alone that is there already, and that the copy lacks for the master in use, says that nothing changed.
#[test]
fn a_paste_of_what_is_there_says_that_nothing_changed() {
    let mut t = opened();
    switch(&mut t, true);
    let edit = |font: &mut Font| -> glyphcraft_engine::Result<()> {
        for (nth, layer) in font.glyph_mut("n")?.layers.iter_mut().enumerate() {
            layer.anchors = if nth == 0 { vec![Anchor::new("top", 11.0, 600.0)] } else { Vec::new() };
        }
        font.glyph_mut("H")?.layers.iter_mut().for_each(|layer| layer.anchors = vec![Anchor::new("top", 11.0, 600.0)]);
        Ok(())
    };
    t.app.session.edit("anchors", edit).unwrap();
    t.frames(2);
    let text = clip(&mut t, "edit.copy", &json!({"anchors": ["top"]}));
    let big = |t: &TestApp| Arc::clone(t.app.session.font().unwrap().glyph("H").unwrap());
    let before = big(&t);
    run(&mut t, CommandRef::with_params("edit.paste", json!({"glyph": "H", "layer": "m03", "text": text})));
    assert!(changed(&before, &big(&t)).is_empty());
    assert_eq!(said(&mut t), "Nothing changed.");
}

/// Edit All Masters counts as it is when a paste is made, also for one that was named while it was on, as the button of a message
/// makes it again.
#[test]
fn a_paste_goes_by_the_switch_as_it_is() {
    for (on, words) in
        [(true, "Pasted in 3 masters. Black got the same drawing as Regular."), (false, "Pasted in 2 of 3 masters. The copy has nothing for Black.")]
    {
        let mut t = opened();
        clear(&mut t, "n", 2);
        let text = clip(&mut t, "edit.copy", &json!({"shapes": [1]}));
        switch(&mut t, on);
        run(&mut t, CommandRef::with_params("edit.paste", json!({"glyph": "H", "layer": "m01", "text": text, "fillOthers": !on})));
        assert_eq!(said(&mut t), words);
    }
}

/// Which masters got the same drawing as Regular is said whatever else there is to say.
#[test]
fn the_message_names_the_filled_masters_beside_anything_else() {
    // Regular and Black change, Bold no longer matches them, and in Bold a component is locked.
    let mut start = three().font().unwrap().clone();
    if let Some(Shape::Component(o)) = start.glyph_mut("n").unwrap().layers[1].shapes.last_mut() {
        o.info.locked = true;
    }
    let mut after = start.clone();
    for layer in [0, 2] {
        after.glyph_mut("n").unwrap().layers[layer].shapes.remove(0);
    }
    let step = json!({"glyphs": ["n"], "layer": "m01"});
    let filled = json!([{"matched": [{"glyph": "n", "layer": "m03", "filled": true}]}]);
    for (id, key, entry, more) in [
        ("edit.paste", "matched", json!({"glyph": "n", "layer": "m03"}), ""),
        ("edit.paste", "apart", json!({"glyph": "n", "layer": "m02"}), "Medium is unavailable."),
        (
            "edit.paste",
            "apart",
            json!({"glyph": "n", "layer": "m02", "name": "Bold", "why": "twisted"}),
            "The nodes in Bold no longer match, so weights in between are distorted.",
        ),
        ("edit.paste", "replaced", json!({"glyph": "n", "layer": "m02", "name": "Bold"}), "The drawing in Bold was replaced."),
        ("transform.mirrorHorizontal", "matched", json!({"glyph": "n", "layer": "m03"}), "stays as it is."),
    ] {
        let mut reply = json!({"matched": [], "skipped": [], "apart": [], "replaced": [], "results": filled});
        reply[key] = json!([entry]);
        let asked = CommandRef::with_params(id, step.clone());
        let words = message((&start, &after), None, &Open::default(), &asked, &reply).unwrap().words;
        assert!(words.contains(". Black got the same drawing as Regular.") && words.ends_with(more), "{id}, {key}: {words}");
    }
}

/// Every master that was put back is named, before one that didn't match to begin with, in one glyph and in several.
#[test]
fn the_message_names_the_masters_that_were_put_back() {
    let start = three().font().unwrap().clone();
    let entry = |glyph: &str, layer: &str, name: &str, why: &str| json!({"glyph": glyph, "layer": layer, "name": name, "why": why});
    let mut after = start.clone();
    for glyph in ["n", "o"] {
        after.glyph_mut(glyph).unwrap().layers[0].shapes.remove(0);
    }
    for (glyphs, skipped, ends, button) in [
        (json!(["n"]), json!([entry("n", "m02", "Bold", "unsure")]), "Unchanged in Bold, because the nodes might no longer match.", "Undo"),
        (
            json!(["n"]),
            json!([entry("n", "m02", "Bold", "unsure"), entry("n", "m03", "Black", "unsure")]),
            "Unchanged in Bold and Black, because the nodes might no longer match.",
            "Undo",
        ),
        (
            json!(["n", "o"]),
            json!([entry("n", "m02", "Bold", "refused"), entry("n", "m03", "Black", "unsure"), entry("o", "m03", "Black", "unsure")]),
            "Unchanged in Black, because the nodes might no longer match: n, o.",
            "Show 2 Glyphs",
        ),
    ] {
        let reply = json!({"matched": [], "skipped": skipped, "apart": [], "replaced": [], "results": []});
        let asked = CommandRef::with_params("path.removeOverlap", json!({"glyphs": glyphs, "layer": "m01"}));
        let told = message((&start, &after), None, &Open::default(), &asked, &reply).unwrap();
        assert!(told.words.ends_with(ends), "{}", told.words);
        assert_eq!(told.button.map(|(label, _)| label).as_deref(), Some(button), "{}", told.words);
    }
}

/// After a paste kept to Regular the message offers it for all masters only when another one would get something.
#[test]
fn a_paste_in_one_master_offers_the_others_only_what_the_copy_has() {
    // Whether the copy has something for the others, the glyph it is pasted into, the switch, and whether there is an offer.
    let cases = [
        (true, "n", false, true),
        (true, "H", false, true),
        (false, "n", false, false),
        (false, "n", true, false),
        (false, "H", false, false),
        (false, "H", true, true),
    ];
    for (has, glyph, on, offer) in cases {
        let mut t = opened();
        switch(&mut t, on);
        if !has {
            without_the_second(&mut t, &[1, 2]);
        }
        let text = clip(&mut t, "edit.copy", &json!({"shapes": [1]}));
        if !has {
            // Now all of them match.
            without_the_second(&mut t, &[0]);
        }
        run(&mut t, CommandRef::with_params("edit.paste", json!({"glyph": glyph, "layer": "m01", "text": text, "matchLayers": false})));
        let case = format!("something for the others {has}, into {glyph}, the switch {on}");
        assert_eq!(said(&mut t), "Pasted in Regular only. Medium is unavailable.", "{case}");
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        assert_eq!(all["elements"].as_array().unwrap().iter().any(|e| e["label"] == "Paste in All Masters"), offer, "{case}");
    }
}

/// The offer knows the open fonts: n of another one is another glyph, so its masters would get the same as Regular.
#[test]
fn the_offer_after_a_paste_in_one_master_knows_the_open_fonts() {
    for elsewhere in [false, true] {
        let mut t = opened();
        switch(&mut t, true);
        without_the_second(&mut t, &[1, 2]);
        let text = clip(&mut t, "edit.copy", &json!({"shapes": [1]}));
        if elsewhere {
            let font = t.app.session.font().unwrap().clone();
            t.app.session.add_document(font, None).unwrap();
            t.frames(3);
            go(&mut t, json!({"place": "edit", "glyph": "n"}));
        }
        without_the_second(&mut t, &[0]);
        clip(&mut t, "edit.paste", &json!({"text": text, "matchLayers": false}));
        assert_eq!(said(&mut t), "Pasted in Regular only. Medium is unavailable.", "elsewhere {elsewhere}");
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        let offer = all["elements"].as_array().unwrap().iter().any(|e| e["label"] == "Paste in All Masters");
        assert_eq!(offer, elsewhere);
    }
}

/// An anchor comes back in the master that lost it, also when nothing changes in the one in use, and the message says where.
#[test]
fn a_paste_that_changes_another_master_only_says_so() {
    let mut t = opened();
    let before = n(&t);
    let text = clip(&mut t, "edit.copy", &json!({"anchors": ["top"]}));
    t.app.session.execute("edit.delete", &json!({"glyph": "n", "layer": "m02", "anchors": ["top"]})).unwrap();
    clip(&mut t, "edit.paste", &json!({"text": text}));
    assert_eq!(drawn(&n(&t)), drawn(&before), "{}", t.app.status);
    assert_eq!(said(&mut t), "Pasted in Bold only");
}

/// Copy takes every master along. A paste gives each its own with the switch on too, in the master it is kept to the copied shape,
/// and what was copied elsewhere goes by the switch.
#[test]
fn a_paste_goes_by_what_was_copied() {
    let mut t = opened();
    let own = clip(&mut t, "edit.copy", &json!({"shapes": [1]}));
    let kept = json!({"text": own, "matchLayers": false});
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 50 50"><path d="M0 0H50V50H0Z"/></svg>"#;
    // What is pasted is something new, with ids of its own: shapes are equal whatever their ids.
    let last = |t: &TestApp| -> Vec<Option<Shape>> { n(t).layers.iter().map(|layer| layer.shapes.last().cloned()).collect() };
    for on in [false, true] {
        let mut t = opened();
        t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
        let before = n(&t);
        clip(&mut t, "edit.paste", &json!({"text": own}));
        let there: Vec<Option<Shape>> = before.layers.iter().map(|layer| Some(layer.shapes[1].clone())).collect();
        assert_eq!(last(&t), there, "the switch {on}");
        run(&mut t, CommandRef::new("edit.undo"));
        clip(&mut t, "edit.paste", &kept);
        assert_eq!(changed(&before, &n(&t)), ["m01"], "the switch {on}: {}", t.app.status);
        assert!(said(&mut t).to_string().contains("Pasted in Regular only"), "the switch {on}: {}", t.app.status);
        run(&mut t, CommandRef::new("edit.undo"));
        clip(&mut t, "edit.paste", &json!({"text": svg}));
        let all: &[&str] = if on { &["m01", "m02", "m03"] } else { &["m01"] };
        assert_eq!(changed(&before, &n(&t)), all, "the switch {on}: {}", t.app.status);
    }
}

/// "In Regular Only" keeps a cut to that master, and a paste that waits for the text of the clipboard.
#[test]
fn cut_and_paste_in_one_master_only() {
    let mut t = opened();
    let before = n(&t);
    clip(&mut t, "edit.cut", &json!({"shapes": [1], "matchLayers": false}));
    assert_eq!(changed(&before, &n(&t)), ["m01"], "{}", t.app.status);
    run(&mut t, CommandRef::new("edit.undo"));

    let text = clip(&mut t, "edit.copy", &json!({"shapes": [1]}));
    for all in [false, true] {
        if all {
            assert!(crate::app::clipboard::fired(&mut t.app, CommandRef::new("edit.paste")).is_none());
        } else {
            t.app.run_now(Msg::Shell(CommandRef::with_params(ONLY, json!({"command": "edit.paste"}))), false).unwrap();
        }
        assert_eq!(t.app.clipboard.request.take(), Some(PasteKind::Paste));
        let msg = paste_msg(&mut t.app, &text, PasteKind::Paste).unwrap();
        t.app.sent.push(msg);
        t.frames(3);
        let masters: &[&str] = if all { &["m01", "m02", "m03"] } else { &["m01"] };
        assert_eq!(changed(&before, &n(&t)), masters, "{}", t.app.status);
        run(&mut t, CommandRef::new("edit.undo"));
    }
}

/// Fires Edit › Copy or Cut without parameters, as its key does, and gives the text for the clipboard.
fn fire(t: &mut TestApp, id: &str) -> String {
    t.app.clipboard.out = None;
    t.app.fire(CommandRef::new(id.to_string()));
    t.app.drain();
    t.app.clipboard.out.clone().unwrap_or_else(|| panic!("{id}: {}", t.app.status))
}

/// With nothing selected in the open glyph Copy is for the whole glyph, with something selected for that alone. Cut and a Copy that
/// names its glyph are for the drawing.
#[test]
fn copy_with_nothing_selected_is_for_the_whole_glyph() {
    let mut t = opened();
    let read = |text: &str| -> Value { serde_json::from_str(text).unwrap() };
    let whole = read(&fire(&mut t, "edit.copy"));
    assert_eq!((&whole["format"], &whole["activeLayer"]), (&json!("glyphcraft-glyphs"), &json!("m01")));
    assert_eq!(whole["glyphs"][0]["glyph"]["layers"].as_array().unwrap().len(), 3);

    for items in [vec![Item::Shape(1)], vec![Item::Point(0, 0), Item::Point(0, 1)], vec![Item::Anchor("top".into())]] {
        t.app.select(Selection::from_items(items.clone()));
        let part = read(&fire(&mut t, "edit.copy"));
        assert_eq!(part["format"], "glyphcraft-clipboard", "{items:?}");
        let count = |key: &str| part[key].as_array().map_or(0, Vec::len);
        assert_eq!(count("shapes") + count("anchors"), 1, "{items:?}");
    }
    t.app.select(Selection::new());
    assert_eq!(read(&fire(&mut t, "edit.cut"))["format"], "glyphcraft-clipboard");
    run(&mut t, CommandRef::new("edit.undo"));
    assert_eq!(read(&clip(&mut t, "edit.copy", &json!({})))["format"], "glyphcraft-clipboard");
}

/// A glyph copied whole, in Edit or in Glyphs, brings its drawing to the glyph open in Edit, by the rules of every copy; in one
/// master only when asked; and to Glyphs a glyph.
#[test]
fn a_whole_glyph_pastes_by_where_the_paste_is_made() {
    let mut t = opened();
    clear(&mut t, "n", 2);
    let from_edit = fire(&mut t, "edit.copy");
    let from_glyphs = json!({"glyphs": ["n"], "master": "m01"});
    let from_glyphs = t.app.session.execute("edit.copy", &from_glyphs).unwrap()["json"].as_str().unwrap().to_string();
    let big = |t: &TestApp| Arc::clone(t.app.session.font().unwrap().glyph("H").unwrap());
    let cases: [(bool, bool, &[&str], &str); 3] = [
        (true, false, &["m01", "m02", "m03"], "Pasted in 3 masters. Black got the same drawing as Regular."),
        (false, false, &["m01", "m02"], "Pasted in 2 of 3 masters. The copy has nothing for Black."),
        // The others are empty, so that Medium is calculated without them.
        (true, true, &["m01"], "Pasted in Regular only"),
    ];
    for text in [&from_edit, &from_glyphs] {
        for (on, only, masters, words) in cases {
            let mut t = opened();
            switch(&mut t, on);
            clear(&mut t, "n", 2);
            clear(&mut t, "H", 0);
            go(&mut t, json!({"place": "edit", "glyph": "H"}));
            let before = big(&t);
            t.app.clipboard.only = only.then(|| "m01".to_string());
            let msg = paste_msg(&mut t.app, text, PasteKind::Paste).unwrap();
            t.app.sent.push(msg);
            t.frames(3);
            let after = big(&t);
            assert_eq!(changed(&before, &after), masters, "the switch {on}: {}", t.app.status);
            assert_eq!(said(&mut t), words, "the switch {on}");
            assert_eq!(after.kern_groups, before.kern_groups);
            assert!(after.layers.iter().zip(&before.layers).all(|(now, was)| now.width == was.width));
        }
    }

    // Paste Special over another glyph begins with Selected Glyphs.
    for (glyph, mode) in [("H", json!("selected")), ("n", Value::Null)] {
        go(&mut t, json!({"place": "edit", "glyph": glyph}));
        let Msg::Shell(open) = paste_msg(&mut t.app, &from_edit, PasteKind::Special).unwrap() else { panic!("no dialog") };
        assert_eq!((&open.params["params"]["targets"], &open.params["params"]["mode"]), (&json!([glyph]), &mode));
    }

    go(&mut t, json!({"place": "glyphs", "glyph": "H"}));
    let msg = paste_msg(&mut t.app, &from_edit, PasteKind::Paste).unwrap();
    t.app.sent.push(msg);
    t.frames(3);
    assert!(t.app.session.font().unwrap().glyph("n.001").is_some(), "{}", t.app.status);
}

/// Component from Selection takes nothing from a master that is built differently, where another shape stands at that place,
/// and names it before the new glyph is made.
#[test]
fn a_component_from_selection_leaves_a_master_that_does_not_match_alone() {
    let mut t = opened();
    t.app.session.execute("path.cutWithLine", &json!({"glyph": "n", "layer": "m01", "shapes": [0], "from": [0, 300], "to": [700, 300]})).unwrap();
    t.frames(2);
    let before = n(&t);
    t.ok("engine.execute", json!({"command": "dialog.open", "params": {"command": "glyph.componentFromSelection", "params": {"glyph": "n", "layer": "m01", "shapes": [1]}}}));
    let shown = t.ok("ui.dialog.inspect", json!({})).to_string();
    assert!(shown.contains("Bold") && shown.contains("Black") && shown.contains("In Regular Only"), "{shown}");
    t.ok("ui.dialog.confirm", json!({}));
    assert_eq!(changed(&before, &n(&t)), ["m01"]);
}

/// "In Regular Only" stands in the menus of Edit, Glyph and Path while the font has several masters, with the rows that build. Those
/// of Edit are Cut and Paste, and in Glyphs it has none, since they are about whole glyphs there.
#[test]
fn the_menus_offer_the_second_way_for_the_master_in_use() {
    let mut t = opened();
    let bar = t.ok("ui.menu.list", json!({})).to_string();
    assert!(bar.contains("In Regular Only"), "{bar}");
    assert!(!bar.contains("glyph.addComponentAllMasters"), "{bar}");
    let in_edit = |t: &mut TestApp| -> Vec<String> {
        let bar = t.ok("ui.menu.list", json!({}));
        let edit = bar.as_array().unwrap().iter().find(|menu| menu["title"] == "Edit").unwrap()["items"].as_array().unwrap().clone();
        edit.iter().filter(|item| item["command"] == ONLY).map(|item| format!("{} {}", item["path"], item["label"])).collect()
    };
    let rows = in_edit(&mut t);
    assert!(rows.len() == 2 && rows[0].contains("Cut") && rows[1].contains("Paste"), "{rows:?}");
    assert!(rows.iter().all(|row| row.contains("In Regular Only")), "{rows:?}");
    go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
    t.frames(2);
    assert_eq!(in_edit(&mut t), Vec::<String>::new());
    let refused = t.app.run_now(Msg::Shell(CommandRef::with_params(ONLY, json!({"command": "edit.paste"}))), false);
    assert!(t.app.clipboard.request.is_none());
    assert_eq!(refused.err().as_deref(), Some("Open a glyph in Edit to cut or paste in Regular only."));
    go(&mut t, json!({"place": "edit", "glyph": "n"}));
    t.app.clipboard.only = Some("m01".into());
    let glyphs = t.app.session.execute("edit.copy", &json!({"glyphs": ["n", "o"]})).unwrap()["json"].as_str().unwrap().to_string();
    assert!(paste_msg(&mut t.app, &glyphs, PasteKind::Paste).is_err(), "several glyphs are for the font");
    assert!(paste_msg(&mut t.app, &glyphs, PasteKind::Paste).is_ok());
    for (id, there) in [
        ("glyph.decomposeGlyph", true),
        ("path.reverseContours", true),
        ("edit.cut", true),
        ("edit.paste", true),
        ("edit.copy", false),
        ("selection.move", false),
        ("edit.delete", false),
    ] {
        assert_eq!(offered(id, &Value::Null), there, "{id}");
    }
    for (id, out) in [("path.openCornerInAllMasters", true), ("glyph.setAnchorsForAllMasters", true), ("edit.showAllMasters", false)] {
        assert_eq!(left_out(id), out, "{id}");
    }
    let layer = t.app.session.execute("layers.addBackupLayer", &json!({"glyphs": ["n"], "master": "m01", "name": "Saved in"})).is_ok();
    assert!(layer);
    assert_eq!(super::in_use(&t.app).map(|(_, name)| name).as_deref(), Some("Regular"));
}

/// The Knife cuts the master in use. With Edit All Masters it cuts the others at the same share of the same segments, where a
/// line at that height would miss them, and leaves a master that is built differently alone.
#[test]
fn the_knife_cuts_the_same_segments_in_every_master_with_edit_all_masters() {
    // The stem is 500 high in Regular and stands 1000 higher in Black.
    let make = |on: bool| {
        let mut t = opened();
        t.app.session.execute("selection.move", &json!({"glyph": "n", "layer": "m03", "shapes": [0], "dx": 0, "dy": 1000})).unwrap();
        t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
        t.frames(2);
        t
    };
    let cut = |t: &mut TestApp| {
        t.ok("ui.tool.select", json!({"tool": "knife"}));
        let event = |kind: &str, x: i32| json!({"kind": kind, "x": x, "y": 300});
        let done = t.ok("ui.pointer", json!({"events": [event("down", 0), event("drag", 250), event("drag", 700), event("up", 700)]}));
        assert_eq!(done["errors"], json!([]), "{done}");
        t.frames(3);
    };
    let paths = |t: &TestApp| -> Vec<usize> { n(t).layers.iter().map(|l| l.shapes.iter().filter(|s| matches!(s, Shape::Path(_))).count()).collect() };

    let mut t = make(false);
    let before = n(&t);
    cut(&mut t);
    assert_eq!(changed(&before, &n(&t)), ["m01"], "{}", t.app.status);

    let mut t = make(true);
    cut(&mut t);
    assert_eq!(paths(&t), [3, 3, 3], "{}", t.app.status);
    assert!(calculates(&t));
    let at = |t: &TestApp, layer: usize, y: f64| {
        n(t).layers[layer].shapes.iter().any(|s| matches!(s, Shape::Path(p) if p.nodes.iter().filter(|n| (n.y - y).abs() < 0.5).count() == 2))
    };
    assert!(at(&t, 0, 300.0) && at(&t, 2, 1300.0), "the same share of the stem");

    let mut t = make(true);
    t.app.session.execute("path.addRectangle", &json!({"glyph": "n", "layer": "m02", "x": 0, "y": 600, "width": 50, "height": 50})).unwrap();
    t.frames(2);
    let before = n(&t);
    cut(&mut t);
    assert_eq!(changed(&before, &n(&t)), ["m01", "m03"], "{}", t.app.status);
    assert_eq!(said(&mut t), "Paths cut in 2 of 3 masters. Bold doesn’t match.");
}
