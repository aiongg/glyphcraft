//! Recorded macros and runs that name what is chosen (`{"$chosen": word}`, format version 3).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Glyph};
use serde_json::{Value, json};

const MIRROR: &str = "transform.mirrorHorizontal";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = font(s);
    let error = s.execute(id, &p).unwrap_err().to_string();
    assert_eq!(*font(s), *before, "a refused run changes nothing");
    error
}

fn font(s: &Session) -> Arc<Font> {
    Arc::clone(&s.doc().unwrap().font)
}

fn letter(s: &Session, name: &str) -> Arc<Glyph> {
    Arc::clone(s.font().unwrap().glyph(name).unwrap())
}

/// Two weights; E, H and L hold two rectangles of different sizes in both, so that a mirrored letter differs. With the
/// ids of the weights.
fn session() -> (Session, String, String) {
    let mut s = Session::with_document();
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (name, x) in [("E", 100), ("H", 120), ("L", 140)] {
        s.execute("glyph.newGlyph", &json!({"name": name})).ok();
        for layer in &ids {
            run(&mut s, "path.addRectangle", json!({"glyph": name, "layer": layer, "x": x, "y": 0, "width": 80, "height": 700}));
            run(&mut s, "path.addRectangle", json!({"glyph": name, "layer": layer, "x": x + 80, "y": 0, "width": 300, "height": 90}));
        }
    }
    (s, ids[0].clone(), ids[1].clone())
}

/// What a host says while `glyph` is edited in `layer`.
fn editing(glyph: &str, layer: &str) -> Value {
    json!({"front": "editView", "editedGlyph": glyph, "master": layer, "layer": layer})
}

/// Records `steps`, each run while the host says the choice before it, as the macro Mirror.
fn record(s: &mut Session, steps: &[(Value, &str, Value)]) -> Value {
    run(s, "script.recordMacro", json!({"action": "start"}));
    for (choice, command, params) in steps {
        s.extensions_mut().choice = Some(choice.clone());
        run(s, command, params.clone());
    }
    s.extensions_mut().choice = None;
    run(s, "script.recordMacro", json!({"action": "stop", "title": "Mirror"}))["macro"].clone()
}

#[test]
fn a_macro_recorded_on_one_letter_runs_on_the_chosen_letters_and_weight() {
    let (mut s, regular, bold) = session();
    let recorded = record(&mut s, &[(editing("E", &bold), MIRROR, json!({"glyph": "E", "layer": bold}))]);
    assert_eq!(recorded["version"], 3);
    assert_eq!(recorded["steps"][0]["params"], json!({"glyph": {"$chosen": "glyph"}, "layer": {"$chosen": "layer"}}));

    let before = font(&s);
    let steps = s.doc().unwrap().history.undo.len();
    let out = run(&mut s, "script.run", json!({"macro": recorded, "chosen": {"front": "fontView", "glyphs": ["L", "H"], "master": regular}}));
    assert_eq!((&out["changed"], out.get("named")), (&json!(true), None), "the macro names no letter: {out}");
    assert_eq!(*letter(&s, "E"), **before.glyph("E").unwrap(), "the letter it was recorded on stays");
    for name in ["L", "H"] {
        let (old, new) = (before.glyph(name).unwrap(), letter(&s, name));
        assert_ne!(old.layer(&regular), new.layer(&regular), "{name} is mirrored in the weight in hand");
        assert_eq!(old.layer(&bold), new.layer(&bold), "{name} in the other weight");
    }
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "one undo step");

    // The command line names the letters.
    let before = font(&s);
    run(&mut s, "script.run", json!({"macro": recorded, "glyphs": ["E"], "layers": [bold]}));
    assert_ne!(before.glyph("E").unwrap().layer(&bold), letter(&s, "E").layer(&bold));
    assert_eq!(**before.glyph("L").unwrap(), *letter(&s, "L"));
}

#[test]
fn a_run_with_nothing_chosen_says_so_and_changes_nothing() {
    let (mut s, _, bold) = session();
    let recorded = record(&mut s, &[(editing("E", &bold), MIRROR, json!({"glyph": "E", "layer": bold}))]);
    let placeholder = json!({"title": "Widen", "steps": [{"command": "spacing.setWidth", "params": {"glyphs": {"$arg": "glyphs"}, "value": 640}}]});
    for chosen in [json!({"front": "fontView"}), json!({"front": "editView"}), json!({"front": "editView", "editedGlyph": "gone"})] {
        let error = refused(&mut s, "script.run", json!({"macro": recorded, "chosen": chosen}));
        assert!(error.ends_with("Mirror: nothing is chosen: choose letters first"), "{chosen}: {error}");
        let error = refused(&mut s, "script.run", json!({"macro": placeholder, "chosen": chosen}));
        assert!(error.ends_with("Widen: nothing is chosen: choose letters first"), "{chosen}: {error}");
    }
    assert!(refused(&mut s, "script.run", json!({"macro": recorded})).contains("nothing is chosen"));
}

#[test]
fn a_macro_with_names_still_runs_on_them_and_says_which_changed() {
    let (mut s, _, bold) = session();
    let old =
        json!({"format": "glyphcraft.macro", "version": 1, "title": "Old", "steps": [{"command": MIRROR, "params": {"glyph": "E", "layer": bold}}]});
    let before = font(&s);
    let out = run(&mut s, "script.run", json!({"macro": old, "chosen": {"front": "fontView", "glyphs": ["L", "H"]}}));
    assert_eq!((&out["named"], &out["changed"]), (&json!(["E"]), &json!(true)), "{out}");
    assert_eq!(**before.glyph("L").unwrap(), *letter(&s, "L"));

    let width = letter(&s, "E").layer(&bold).unwrap().width;
    let same = json!({"steps": [{"command": "spacing.setWidth", "params": {"glyphs": ["E"], "layer": bold, "value": width}}]});
    let out = run(&mut s, "script.run", json!({"macro": same}));
    assert_eq!((&out["named"], &out["changed"]), (&json!([]), &json!(false)), "{out}");
}

#[test]
fn a_target_that_is_not_the_choice_keeps_its_name() {
    let (mut s, regular, bold) = session();
    let two = json!({"front": "text", "editedGlyph": "E", "glyphs": [{"glyph": "E", "layer": regular}, {"glyph": "H", "layer": regular}], "master": regular});
    let recorded = record(
        &mut s,
        &[
            (editing("E", &bold), MIRROR, json!({"glyph": "H", "layer": regular})),
            (two, MIRROR, json!({"glyph": "E", "layer": regular})),
            (editing("E", &bold), "glyph.newGlyph", json!({"name": "E.alt"})),
            (editing("E.alt", &bold), "spacing.setWidth", json!({"glyphs": ["E.alt"], "value": 510})),
        ],
    );
    let of = |step: usize, key: &str| recorded["steps"][step]["params"][key].clone();
    assert_eq!((of(0, "glyph"), of(0, "layer")), (json!("H"), json!(regular)), "a letter and a weight that are not in hand");
    assert_eq!(of(1, "glyph"), "E", "one of two chosen letters");
    assert_eq!(of(3, "glyphs"), json!(["E.alt"]), "a letter the macro makes itself");
}

#[test]
fn chosen_points_are_recorded_as_the_chosen_points() {
    let (mut s, regular, _) = session();
    let points = |glyph: &str, points: Value| {
        let mut choice = editing(glyph, &regular);
        choice["selection"] = json!({ "points": points });
        choice
    };
    let recorded =
        record(&mut s, &[(points("E", json!([[0, 0], [0, 1]])), MIRROR, json!({"glyph": "E", "layer": regular, "points": [[0, 1], [0, 0]]}))]);
    assert_eq!(recorded["steps"][0]["params"]["points"], json!({"$chosen": "points"}));

    let before = font(&s);
    let mut direct = Session::with_document();
    direct
        .edit("the same font", |font| {
            *font = (*before).clone();
            Ok(())
        })
        .unwrap();
    run(&mut direct, MIRROR, json!({"glyph": "L", "layer": regular, "points": [[1, 1], [1, 2]]}));
    run(&mut s, "script.run", json!({"macro": recorded, "chosen": points("L", json!([[1, 1], [1, 2]]))}));
    assert_eq!(*letter(&s, "L"), *letter(&direct, "L"), "as the command on those points");
    assert_eq!(**before.glyph("E").unwrap(), *letter(&s, "E"));

    for chosen in [editing("L", &regular), json!({"front": "fontView", "glyphs": ["L"]})] {
        let error = refused(&mut s, "script.run", json!({"macro": recorded, "chosen": chosen}));
        assert!(error.contains("Mirror: ") && error.ends_with("works on points of a letter: open one and choose them first"), "{error}");
    }
}

#[test]
fn a_batch_over_the_chosen_letters_runs_for_any_number_of_them() {
    let (mut s, regular, bold) = session();
    let two = json!({"front": "text", "editedGlyph": "E", "glyphs": [{"glyph": "E", "layer": regular}, {"glyph": "H", "layer": regular}], "master": regular});
    let step = |name: &str| json!({"command": MIRROR, "params": {"glyph": name, "layer": regular}});
    let batch = json!({"label": "Mirror Horizontally", "steps": [step("E"), step("H")]});
    let recorded = record(&mut s, &[(two, "command.batch", batch)]);
    let steps = &recorded["steps"][0]["params"]["steps"];
    assert_eq!(steps.as_array().map(Vec::len), Some(1), "{recorded}");
    assert_eq!(steps[0]["params"], json!({"glyph": {"$chosen": "glyph"}, "layer": {"$chosen": "layer"}}));

    let before = font(&s);
    run(&mut s, "script.run", json!({"macro": recorded, "chosen": editing("L", &bold)}));
    assert_ne!(before.glyph("L").unwrap().layer(&bold), letter(&s, "L").layer(&bold));
    for name in ["E", "H"] {
        assert_eq!(**before.glyph(name).unwrap(), *letter(&s, name), "{name}");
    }
}

/// A shape recorded while it went to every weight goes to every weight of the letters chosen for the run.
#[test]
fn what_is_added_to_every_weight_is_added_to_those_of_the_chosen_letters() {
    let (mut s, regular, bold) = session();
    let add = json!({"glyph": "E", "layer": regular, "x": 0, "y": 300, "width": 50, "height": 50});
    let batch = json!({"steps": [{"command": "path.addRectangle", "params": add}], "matchAdded": {"glyphs": ["E"], "layer": regular}});
    let recorded = record(&mut s, &[(editing("E", &regular), "command.batch", batch)]);
    let shapes = |s: &Session| ["E", "H", "L"].map(|name| [&regular, &bold].map(|w| letter(s, name).layer(w).unwrap().shapes.len()));
    assert_eq!(shapes(&s), [[3, 3], [2, 2], [2, 2]], "{recorded}");
    run(&mut s, "script.run", json!({"macro": recorded, "chosen": editing("L", &bold)}));
    assert_eq!(shapes(&s), [[3, 3], [2, 2], [3, 3]], "{recorded}");
}

/// Saves a set of one Remove Overlap with `scope`, as the Actions window does, and returns it as read back.
fn saved_set(s: &mut Session, name: &str, scope: Value) -> Value {
    let dir = glyphcraft_testkit::temp_dir("macro-scope");
    let path = dir.join(format!("{name}.fcmacro"));
    let steps = json!([{"command": MIRROR, "params": {"glyphs": {"$arg": "glyphs"}, "layer": {"$chosen": "layer"}}},
        {"command": "path.removeOverlap", "params": {"glyphs": {"$arg": "glyphs"}, "layers": {"$arg": "layers"}}}]);
    let mut params = json!({"name": name, "steps": steps, "path": path, "replace": true});
    if !scope.is_null() {
        params["scope"] = scope;
    }
    run(s, "script.saveActionSet", params);
    json!(path)
}

/// The letters and weights a run of the set `set` with `chosen` changes, as `E regular`.
fn changed_by(s: &mut Session, set: &Value, chosen: Value) -> Vec<String> {
    let before = font(s);
    run(s, "script.runActionSet", json!({"set": set, "chosen": chosen}));
    let after = font(s);
    let mut out = Vec::new();
    for name in ["E", "H", "L"] {
        for master in &before.masters.to_vec() {
            let of = |font: &Font| font.glyph(name).and_then(|g| g.layer(&master.id)).cloned();
            if of(&before) != of(&after) {
                out.push(format!("{name} {}", master.name));
            }
        }
    }
    run(s, "edit.undo", json!({}));
    out
}

#[test]
fn a_saved_action_set_runs_on_the_letters_and_drawings_it_was_made_for() {
    let (mut s, regular, bold) = session();
    let names: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.name.clone()).collect();
    let (light, heavy) = (names[0].as_str(), names[1].as_str());
    let said = |list: &[(&str, &str)]| list.iter().map(|(letter, weight)| format!("{letter} {weight}")).collect::<Vec<_>>();

    // Without a scope: what is chosen, in the weight in hand. The run from the menu gives no `layers`.
    let set = saved_set(&mut s, "plain", Value::Null);
    assert_eq!(changed_by(&mut s, &set, json!({"front": "fontView", "glyphs": ["H"], "master": bold})), said(&[("H", heavy)]));
    assert_eq!(changed_by(&mut s, &set, editing("E", &regular)), said(&[("E", light)]));

    let set = saved_set(&mut s, "every weight", json!({"glyphs": "selection", "layers": "masters"}));
    let out = changed_by(&mut s, &set, json!({"front": "fontView", "glyphs": ["H", "L"], "master": bold}));
    assert_eq!(out, said(&[("H", light), ("H", heavy), ("L", light), ("L", heavy)]));

    let set = saved_set(&mut s, "every letter", json!({"glyphs": "font", "layers": "active"}));
    let out = changed_by(&mut s, &set, json!({"front": "fontView", "master": bold}));
    assert_eq!(out, said(&[("E", heavy), ("H", heavy), ("L", heavy)]), "with nothing chosen");

    let set = saved_set(&mut s, "letters", json!({"glyphs": "category", "category": "Letter", "layers": "active"}));
    let out = changed_by(&mut s, &set, json!({"front": "fontView", "glyphs": ["H"], "master": regular}));
    assert_eq!(out, said(&[("E", light), ("H", light), ("L", light)]));

    // Letters and layers a run names come before the scope.
    let before = font(&s);
    run(&mut s, "script.runActionSet", json!({"set": set, "glyphs": ["L"], "layers": [bold]}));
    assert_eq!((letter(&s, "E"), letter(&s, "H")), (Arc::clone(before.glyph("E").unwrap()), Arc::clone(before.glyph("H").unwrap())));
    assert_ne!(letter(&s, "L").layer(&bold), before.glyph("L").unwrap().layer(&bold));

    for (scope, why) in [
        (json!({"glyphs": "shown"}), "nothing is chosen"),
        (json!({"glyphs": "selection", "layers": "masters"}), "nothing is chosen"),
        (json!({"glyphs": "category", "category": "Nothing"}), "no letter of the category Nothing"),
    ] {
        let set = saved_set(&mut s, "none", scope);
        let error = refused(&mut s, "script.runActionSet", json!({"set": set, "chosen": {"front": "fontView"}}));
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn a_chosen_word_that_stands_for_nothing_is_refused_before_a_step_runs() {
    let (mut s, regular, _) = session();
    let chosen = editing("E", &regular);
    for (params, why) in [
        (json!({"glyph": {"$chosen": "letters"}}), "`$chosen` is one of"),
        (json!({"glyphs": [{"$chosen": "glyph"}]}), "stands for a whole parameter"),
    ] {
        let steps = json!([{"command": MIRROR, "params": {"glyph": "L", "layer": regular}}, {"command": MIRROR, "params": params}]);
        let error = refused(&mut s, "script.run", json!({"macro": {"steps": steps}, "chosen": chosen}));
        assert!(error.contains("step 2") && error.contains(why), "{error}");
    }
}
