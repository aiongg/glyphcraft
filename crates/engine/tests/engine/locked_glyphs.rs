//! Locked glyphs in runs over many glyphs: a locked glyph of a `glyphs` list, or one the command picks itself, stays
//! as it is and is listed in `skipped`; a locked glyph named on its own, in `glyph`, is refused. One table holds the
//! commands that share the rule.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::{Arc, OnceLock};

use glyphcraft_engine::model::plist::openstep::parse_value;
use glyphcraft_engine::model::{AlignmentZone, Component, Font, Glyph, Guide, Param, Shape};
use glyphcraft_engine::{Session, command_specs};
use glyphcraft_testkit::{param_keys, snapshot, temp_dir};
use serde_json::{Value, json};

const LOCKED: &str = "the glyph is locked";

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

fn glyph(s: &Session, name: &str) -> Arc<Glyph> {
    Arc::clone(s.font().unwrap().glyph(name).unwrap())
}

/// An SVG file, written once for every test that runs in this process.
fn drawing() -> String {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        let path = temp_dir("locked-glyphs").join("drawing.svg");
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect x="0" y="0" width="10" height="80"/></svg>"#;
        std::fs::write(&path, svg).unwrap();
        path.to_string_lossy().into_owned()
    })
    .clone()
}

/// An `L` with a stem and a foot `weight` wide.
fn ell(weight: f64) -> Value {
    let (left, right, top) = (100.0, 380.0 + weight, 700.0);
    let points = [(left, 0.0), (right, 0.0), (right, weight), (left + weight, weight), (left + weight, top), (left, top)];
    Value::Array(points.iter().map(|(x, y)| json!({"x": x, "y": y})).collect())
}

/// A weight axis with two masters, `A` and `B` drawn alike in both, bolder in the second, and two backup layers of the
/// first master in each, whose ids are returned.
fn session() -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": [400]}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": [700]}));
    s.edit("zones and stems", |font| {
        for master in Arc::make_mut(&mut font.masters) {
            master.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 700.0, size: 10.0 }];
            for key in ["postscriptStemSnapH", "postscriptStemSnapV"] {
                master.params.0.push(Param::new(key, parse_value("(80)").unwrap()));
            }
        }
        Ok(())
    })
    .unwrap();
    for name in ["A", "B"] {
        run(&mut s, "path.addPath", json!({"glyph": name, "layer": "m01", "nodes": ell(80.0)}));
        run(&mut s, "path.addPath", json!({"glyph": name, "layer": "m02", "nodes": ell(120.0)}));
    }
    let backups = ["First", "Second"].map(|name| {
        let r = run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["A", "B"], "name": name}));
        r["layer"].as_str().unwrap().to_string()
    });
    (s, backups)
}

/// The parameters of a run over the glyphs given.
type ManyParams = Box<dyn Fn(&[&str]) -> Value>;

/// One command of the table.
struct Case {
    id: &'static str,
    many: ManyParams,
    /// The parameters beside `glyph` of a call on one glyph, for a command that takes one.
    single: Option<Value>,
    /// The commands that prepare the glyphs, before one of them is locked.
    prepare: Vec<(&'static str, Value)>,
    /// The glyph that stays unlocked, and the one that is locked.
    pair: [&'static str; 2],
}

/// `extra` with `glyphs`.
fn with_glyphs(extra: &Value, names: &[&str]) -> Value {
    let mut p = extra.clone();
    p["glyphs"] = json!(names);
    p
}

fn case(id: &'static str, extra: Value) -> Case {
    Case { id, many: Box::new(move |names: &[&str]| with_glyphs(&extra, names)), single: None, prepare: Vec::new(), pair: ["A", "B"] }
}

/// A command that also takes one `glyph`, with the same other parameters.
fn either(id: &'static str, extra: Value) -> Case {
    Case { single: Some(extra.clone()), ..case(id, extra) }
}

fn cases([first, second]: &[String; 2]) -> Vec<Case> {
    let copied = {
        let mut source = Session::with_document();
        for (name, weight) in [("O", 90.0), ("Q", 60.0)] {
            run(&mut source, "path.addPath", json!({"glyph": name, "nodes": ell(weight)}));
        }
        run(&mut source, "edit.copy", json!({"glyphs": ["O", "Q"]}))["json"].clone()
    };
    let hints = |id: &'static str| (id, json!({"glyphs": ["A", "B"]}));
    let snap = |name: &str| ("hint.tt.snapPoint", json!({"glyph": name, "nodes": [[0, 0]], "zone": "none"}));

    let mut all = vec![
        // Hinting.
        case("autohint.ps.run", json!({})),
        case("hint.ps.autohintGlyph", json!({})),
        case("autohint.tt.run", json!({})),
        case("hint.tt.autohintGlyph", json!({})),
        Case { prepare: vec![hints("hint.ps.autohintGlyph")], ..case("hint.ps.clearGlyphHints", json!({})) },
        Case { prepare: vec![snap("A"), snap("B")], ..either("hint.tt.removeHints", json!({})) },
        // Layers.
        case("layers.toggleVisibility", json!({"layer": first})),
        case("layers.addBackupLayer", json!({})),
        case("layers.delete", json!({"layers": [first, second]})),
        either("layers.rename", json!({"layer": first, "name": "Renamed"})),
        either("layers.reorder", json!({"layer": first, "toIndex": 1})),
        case("layers.useAsMaster", json!({"layer": first})),
        Case {
            single: Some(json!({"layer": first, "coordinates": {"wght": 550}})),
            ..case("layers.setIntermediate", json!({"coordinates": {"wght": 550}, "allMasters": true}))
        },
        Case {
            single: Some(json!({"layer": first, "ranges": {"wght": {"min": 600}}})),
            ..case("layers.setAlternate", json!({"ranges": {"wght": {"min": 600}}, "allMasters": true}))
        },
        case("edit.copyLayerToLayer", json!({"from": "m01", "to": "m02"})),
        case("file.revertGlyph", json!({})),
        case("glyph.replaceWithInstance", json!({"location": {"wght": 550}})),
        // Spacing.
        case("spacing.setLeftSidebearing", json!({"value": 35})),
        case("spacing.setRightSidebearing", json!({"value": 35})),
        case("spacing.setWidth", json!({"value": 777})),
        case("spacing.setTopSidebearing", json!({"value": 35})),
        case("spacing.setBottomSidebearing", json!({"value": 35})),
        case("spacing.setVerticalOrigin", json!({"value": 35})),
        case("spacing.setVerticalWidth", json!({"value": 1234})),
        // Outlines.
        either("path.reverseContours", json!({})),
        either("path.reverseContoursForAllMasters", json!({})),
        either("path.transformations", json!({"slant": 10})),
        either("transform.mirrorHorizontal", json!({})),
        either("transform.mirrorVertical", json!({})),
        either("transform.scale", json!({"x": 50})),
        either("transform.reverseScale", json!({"x": 50})),
        // Files and pasted data.
        Case {
            many: Box::new(|names: &[&str]| json!({"files": vec![drawing(); names.len()], "glyphs": names})),
            ..case("file.importOutlines", json!({}))
        },
        case("glyph.addImage", json!({"files": [drawing()]})),
        Case {
            many: Box::new({
                let copied = copied.clone();
                move |names: &[&str]| json!({"json": copied, "mode": "asComponents", "targets": names})
            }),
            ..case("edit.pasteSpecial", json!({}))
        },
        Case {
            many: Box::new(move |names: &[&str]| json!({"json": copied, "mode": "selected", "targets": names})),
            ..case("edit.pasteSpecial", json!({}))
        },
        // Whole glyphs.
        Case { many: Box::new(|names: &[&str]| json!({"text": names.join(" "), "onExisting": "replace"})), ..case("glyph.addGlyphs", json!({})) },
        Case {
            many: Box::new(|names: &[&str]| {
                let data: serde_json::Map<String, Value> = names.iter().map(|n| (n.to_string(), json!({"italicCorrection": 40}))).collect();
                json!({"glyphs": data})
            }),
            ..case("font.setMathData", json!({}))
        },
    ];
    for id in ["glyph.createComposite", "glyph.createCompositeAllMasters"] {
        let path = |name: &str| ("path.addPath", json!({"glyph": name, "nodes": ell(80.0)}));
        all.push(Case {
            prepare: vec![("glyph.addGlyphs", json!({"text": "acutecomb gravecomb Aacute Agrave"})), path("Aacute"), path("Agrave")],
            pair: ["Aacute", "Agrave"],
            ..either(id, json!({}))
        });
    }
    for id in [
        "transform.rotateClockwise",
        "transform.rotateCounterclockwise",
        "transform.slantLeft",
        "transform.slantRight",
        "transform.slantUp",
        "transform.slantDown",
    ] {
        all.push(either(id, json!({"angle": 10})));
    }
    for id in [
        "spacing.increaseLeftSidebearing",
        "spacing.increaseLeftSidebearingBy10",
        "spacing.decreaseLeftSidebearing",
        "spacing.decreaseLeftSidebearingBy10",
        "spacing.increaseRightSidebearing",
        "spacing.increaseRightSidebearingBy10",
        "spacing.decreaseRightSidebearing",
        "spacing.decreaseRightSidebearingBy10",
        "spacing.shiftOutlineLeft",
        "spacing.shiftOutlineLeftBy10",
        "spacing.shiftOutlineRight",
        "spacing.shiftOutlineRightBy10",
    ] {
        all.push(case(id, json!({})));
    }
    all
}

/// Whether `reply` lists `name` once under `skipped`, by name alone or as an entry that says it is locked.
fn lists_locked(reply: &Value, name: &str) -> bool {
    let entries = reply["skipped"].as_array().map(Vec::as_slice).unwrap_or_default();
    entries.iter().filter(|e| **e == json!(name) || (e["glyph"] == name && e["reason"] == LOCKED)).count() == 1
}

/// Runs `check` on a fresh session for every case, with the glyphs prepared and the second one locked.
fn each_case(check: impl Fn(&mut Session, &Case)) {
    let count = cases(&session().1).len();
    for i in 0..count {
        let (mut s, backups) = session();
        let case = cases(&backups).swap_remove(i);
        for (id, p) in &case.prepare {
            run(&mut s, id, p.clone());
        }
        run(&mut s, "glyph.toggleLocked", json!({"glyphs": [case.pair[1]], "locked": true}));
        check(&mut s, &case);
    }
}

#[test]
fn a_run_over_several_glyphs_changes_the_unlocked_ones_and_lists_the_locked() {
    each_case(|s, case| {
        let ([free, locked], id) = (case.pair, case.id);
        let (before_free, before_locked, steps) = (glyph(s, free), glyph(s, locked), undo_steps(s));
        let r = run(s, id, (case.many)(&[free, locked]));
        assert!(lists_locked(&r, locked), "{id}: {r}");
        assert!(!lists_locked(&r, free), "{id}: {r}");
        assert!(glyph(s, free) != before_free, "{id}: the unlocked glyph was changed: {r}");
        assert!(glyph(s, locked) == before_locked, "{id}: the locked glyph is as it was");
        assert_eq!(undo_steps(s), steps + 1, "{id}: one undo step");
    });
}

#[test]
fn a_run_that_finds_only_locked_glyphs_succeeds_and_changes_nothing() {
    each_case(|s, case| {
        let (locked, id) = (case.pair[1], case.id);
        let (before, steps) = (Arc::clone(&s.doc().unwrap().font), undo_steps(s));
        let r = run(s, id, (case.many)(&[locked]));
        assert!(lists_locked(&r, locked), "{id}: a list of one is still a list: {r}");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id}: the font is untouched");
        assert_eq!(undo_steps(s), steps, "{id}: no undo step");
    });
}

#[test]
fn a_locked_glyph_named_on_its_own_is_refused() {
    each_case(|s, case| {
        let (Some(extra), [free, locked], id) = (&case.single, case.pair, case.id) else { return };
        let mut p = extra.clone();
        p["glyph"] = json!(locked);
        let before = snapshot(s);
        let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
        assert!(e.contains("locked"), "{id}: {e}");
        assert_eq!(snapshot(s), before, "{id}: a refused call changes nothing");
        // The same call works on the other glyph, so the lock is what refused it.
        p["glyph"] = json!(free);
        run(s, id, p);
    });
}

/// The glyphs a command picks itself are skipped as those of a list are.
#[test]
fn a_run_over_the_whole_font_skips_the_locked_glyphs() {
    for (id, p) in [
        ("autohint.tt.run", json!({})),
        ("file.revertGlyph", json!({})),
        ("edit.copyLayerToLayer", json!({"from": "m01", "to": "m02"})),
        ("glyph.replaceWithInstance", json!({"location": {"wght": 550}})),
    ] {
        let (mut s, _) = session();
        run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["B"], "locked": true}));
        let (a, b) = (glyph(&s, "A"), glyph(&s, "B"));
        let r = run(&mut s, id, p);
        assert!(lists_locked(&r, "B"), "{id}: {r}");
        assert!(glyph(&s, "A") != a && glyph(&s, "B") == b, "{id}: {r}");
    }
}

/// A lock set since the save is no change to take back: it neither comes off nor keeps the other glyphs from going back.
#[test]
fn revert_glyph_leaves_a_lock_set_since_the_save() {
    for names in [json!({}), json!({"glyphs": ["A", "B"]})] {
        for recoded in [false, true] {
            let font = session().0.font().unwrap().clone();
            let mut s = Session::new();
            s.add_document(font, None).unwrap();
            let (a, b) = (glyph(&s, "A"), glyph(&s, "B"));
            s.edit("a width and a code point", |font| {
                let mut glyph = font.glyph_mut("A")?;
                for layer in glyph.layers.iter_mut() {
                    layer.width = 777.0;
                }
                drop(glyph);
                if recoded {
                    font.glyph_mut("B")?.unicodes = vec![0xE000];
                }
                Ok(())
            })
            .unwrap();
            run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["B"], "locked": true}));
            let r = run(&mut s, "file.revertGlyph", names.clone());
            assert_eq!(r["reverted"], if recoded { json!(["A", "B"]) } else { json!(["A"]) }, "{r}");
            assert_eq!(glyph(&s, "A"), a);
            let mut locked = Glyph::clone(&b);
            locked.info.locked = true;
            assert_eq!(*glyph(&s, "B"), locked, "{names}");
        }
    }
}

/// What needs every glyph is refused for a locked one, by name.
#[test]
fn a_command_that_needs_every_glyph_is_refused_for_a_locked_one() {
    for (id, p) in [("font.info.scaleToUnitsPerEm", json!({"unitsPerEm": 2000})), ("font.master.add", json!({"name": "Black"}))] {
        let (mut s, _) = session();
        run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["B"], "locked": true}));
        let before = Arc::clone(&s.doc().unwrap().font);
        let e = s.execute(id, &p).unwrap_err().to_string();
        assert!(e.contains("glyph `B` is locked"), "{id}: {e}");
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id}");
    }
}

/// A value that suits most commands with a parameter of this name; `None` leaves the parameter out.
fn usual(key: &str) -> Option<Value> {
    Some(match key {
        "glyph" => json!("B"),
        "glyphs" | "targets" => json!(["B"]),
        "layer" | "from" | "master" => json!("m01"),
        "to" => json!("m02"),
        "masters" | "layers" => json!(["m01"]),
        "point" | "node" => json!([0, 0]),
        "points" | "nodes" => json!([[0, 0], [0, 1]]),
        "segment" => json!([0, 1]),
        "segments" => json!([[0, 1]]),
        "shape" | "path" | "index" | "hint" | "guide" | "annotation" => json!(0),
        "component" => json!(1),
        "shapes" | "paths" | "hints" | "annotations" => json!([0]),
        "components" => json!([1]),
        "anchor" => json!("top"),
        "anchors" => json!(["top"]),
        "guides" => json!([{"scope": "local", "index": 0}]),
        "name" | "newName" => json!("fresh"),
        "base" | "newBase" => json!("A"),
        "x" | "y" | "dx" | "dy" | "value" | "distance" | "radius" | "size" | "position" | "origin" => json!(30),
        "angle" | "slant" => json!(10),
        "width" | "height" => json!(500),
        "text" => json!("30"),
        "key" => json!("=A"),
        "color" => json!(3),
        "scope" => json!("local"),
        _ => return None,
    })
}

/// Every command that takes glyphs, tried with usual values on a glyph that has something of each kind. Those that change
/// its drawing are run again with the glyph locked: refused for the lock, or done with the glyph named as left out.
#[test]
fn every_command_that_redraws_a_glyph_heeds_its_lock() {
    /// Takes the lock off; go back to a whole earlier font.
    const MAY: [&str; 3] = ["glyph.toggleLocked", "file.revertTo", "file.revertToSaved"];
    let (mut s, _) = session();
    run(&mut s, "anchor.add", json!({"glyph": "B", "name": "top", "x": 200, "y": 700}));
    s.edit("one of each", |font| {
        let mut glyph = font.glyph_mut("B")?;
        for layer in glyph.layers.iter_mut() {
            layer.shapes.push(Shape::Component(Component::new("A", 40.0, 10.0)));
            layer.info.guides.push(Guide { x: 10.0, y: 20.0, ..Guide::default() });
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": "B", "origin": 100, "size": 50}));
    let open = s.font().unwrap().clone();
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["B"], "locked": true}));
    let locked = s.font().unwrap().clone();
    let with = |font: &Font| {
        let mut s = Session::new();
        s.add_document(font.clone(), None).unwrap();
        s
    };
    let drawing = |s: &Session| {
        let font = &s.documents()[0].font;
        font.glyph("B").map(|g| (g.layers.clone(), g.info.metrics_keys.clone()))
    };
    let left_out = |reply: &Value| reply["skipped"].as_array().is_some_and(|list| list.iter().any(|e| *e == json!("B") || e["glyph"] == "B"));
    let before = drawing(&with(&open));
    let (mut redraw, mut wrong) = (0, Vec::new());
    for spec in command_specs().iter().filter(|spec| spec.journal && !MAY.contains(&spec.id)) {
        let keys = param_keys(spec.params);
        // A command that reads or writes files is not given one.
        let known: Vec<(String, Value)> =
            keys.iter().filter(|key| spec.files.iter().all(|f| f.name != **key)).filter_map(|key| Some((key.clone(), usual(key)?))).collect();
        let (glyphs, others): (Vec<_>, Vec<_>) = known.into_iter().partition(|(key, _)| key == "glyph" || key == "glyphs" || key == "targets");
        for (key, name) in glyphs {
            // Alone, with each of the others, with each and a layer, and with all of them.
            let mut sets: Vec<Vec<&(String, Value)>> = vec![vec![], others.iter().collect()];
            for other in &others {
                sets.push(vec![other]);
                sets.push(others.iter().filter(|o| o.0 == "layer" || o.0 == other.0).collect());
                sets.push(others.iter().filter(|o| matches!(o.0.as_str(), "x" | "y" | "dx" | "dy" | "value" | "name") || o.0 == other.0).collect());
            }
            let calls = sets.into_iter().map(|set| {
                let mut p = serde_json::Map::from_iter(set.into_iter().cloned());
                p.insert(key.clone(), name.clone());
                Value::Object(p)
            });
            let suits = |p: &Value| {
                let mut s = with(&open);
                s.execute(spec.id, p).is_ok() && drawing(&s).is_some_and(|now| Some(now) != before)
            };
            let Some(p) = calls.into_iter().find(suits) else { continue };
            redraw += 1;
            let mut s = with(&locked);
            let said = match s.execute(spec.id, &p) {
                Ok(reply) if left_out(&reply) => None,
                Ok(reply) => Some(format!("does not say it left the glyph out: {reply}")),
                Err(e) if e.to_string().contains("locked") => None,
                Err(e) => Some(format!("refuses for another reason: {e}")),
            };
            if drawing(&s) != before || !s.documents()[0].font.glyph("B").is_some_and(|g| g.info.locked) {
                wrong.push(format!("{} {p} changes the locked glyph", spec.id));
            } else if let Some(said) = said {
                wrong.push(format!("{} {p} {said}", spec.id));
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {redraw} commands:\n{}", wrong.len(), wrong.join("\n"));
    // Fewer would mean that the values above no longer suit the commands.
    assert!(redraw >= 60, "only {redraw} commands redraw the glyph");
}

/// The copied glyph meant for a locked target is not pasted elsewhere.
#[test]
fn a_locked_target_keeps_its_place_in_the_pairing_of_a_paste() {
    let mut source = Session::with_document();
    for (name, width) in [("O", 640), ("Q", 720)] {
        run(&mut source, "spacing.setWidth", json!({"glyphs": [name], "value": width}));
    }
    let copied = run(&mut source, "edit.copy", json!({"glyphs": ["O", "Q"]}))["json"].clone();
    let (mut s, _) = session();
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["A"], "locked": true}));
    let r = run(&mut s, "edit.pasteSpecial", json!({"json": copied, "mode": "selected", "targets": ["A", "B"]}));
    assert!(lists_locked(&r, "A"), "{r}");
    assert_eq!(r["glyphs"], json!(["B"]));
    assert_eq!(glyph(&s, "B").layers[0].width, 720.0, "B takes the second copied glyph");
}

/// Runs that issue one command per `glyph` leave the locked glyph out and list it.
#[test]
fn a_menu_item_and_a_components_cell_leave_the_locked_glyph() {
    let (mut s, [first, _]) = session();
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["A"], "locked": true}));
    // The default visibility flips the first glyph the run can change.
    let r = run(&mut s, "layers.toggleVisibility", json!({"glyphs": ["A", "B"], "layer": first}));
    let again = run(&mut s, "layers.toggleVisibility", json!({"glyphs": ["A", "B"], "layer": first}));
    assert_ne!(r["visible"], again["visible"], "{r} {again}");
    let a = glyph(&s, "A");
    let r = run(&mut s, "fontView.setCell", json!({"glyphs": ["A", "B"], "column": "components", "text": "O"}));
    assert!(lists_locked(&r, "A") && glyph(&s, "A") == a, "{r}");
    assert!(s.execute("spaceCenter.setValue", &json!({"glyph": "A", "row": "width", "text": "500"})).is_err());
}

/// A merge from a file leaves a locked glyph and takes the other changes.
#[test]
fn a_merge_from_a_file_leaves_the_locked_glyph() {
    let (mut s, _) = session();
    let path = temp_dir("locked-merge").join("theirs.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let mut theirs = Session::new();
    run(&mut theirs, "file.open", json!({"path": path}));
    run(&mut theirs, "spacing.setWidth", json!({"glyphs": ["A", "B"], "value": 910}));
    run(&mut theirs, "file.save", json!({}));
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["A"], "locked": true}));
    let a = glyph(&s, "A");
    let r = run(&mut s, "document.mergeFromFile", json!({"path": path, "take": "all"}));
    assert!(lists_locked(&r, "A"), "{r}");
    assert!(glyph(&s, "A").layers == a.layers, "{r}");
    assert_eq!(glyph(&s, "B").layers[0].width, 910.0, "{r}");
}

/// A fix that runs one command over the font reports each locked glyph that command left out, once.
#[test]
fn a_font_wide_audit_fix_lists_the_locked_glyphs() {
    const CHECK: &str = "check.hinting.stemHintSanity";
    let mut s = Session::with_document();
    for name in ["A", "B"] {
        run(&mut s, "path.addPath", json!({"glyph": name, "nodes": ell(80.0)}));
        // A stem hint right of the outline.
        run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": name, "origin": 900, "size": 50}));
    }
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["B"], "locked": true}));
    let (a, b) = (glyph(&s, "A"), glyph(&s, "B"));
    let r = run(&mut s, "audit.fix", json!({"profile": "strict", "checks": [CHECK], "safeOnly": false}));
    assert_eq!(r["applied"][0]["command"], "hint.ps.autohintGlyph", "{r}");
    let left: Vec<&Value> = r["skipped"].as_array().unwrap().iter().filter(|e| e["reason"] == LOCKED).collect();
    assert_eq!(left, [&json!({"glyph": "B", "fix": "autohint", "reason": LOCKED, "held": "locked"})], "{r}");
    assert!(glyph(&s, "A") != a && glyph(&s, "B") == b, "{r}");

    // With nothing but locked glyphs left to fix, no call is listed as applied.
    let r = run(&mut s, "audit.fix", json!({"profile": "strict", "checks": [CHECK], "safeOnly": false}));
    assert_eq!(r["applied"], json!([]), "{r}");
}

/// Every command that changes drawings keeps a locked path as it is, and Undo gives back the font from before.
#[test]
fn a_locked_path_stays_under_every_command_that_draws() {
    let drawn = || {
        let mut s = Session::with_document();
        for (x, y) in [(0, 0), (300, 10)] {
            let nodes = json!([{"x": x, "y": y}, {"x": x + 101, "y": y + 5}, {"x": x + 90, "y": y + 203}, {"x": x + 7, "y": y + 190}]);
            s.execute("path.addPath", &json!({"glyph": "a", "nodes": nodes, "closed": true})).unwrap();
        }
        s.edit("Name", |font| {
            let glyphcraft_model::Shape::Path(path) = &mut font.glyph_mut("a")?.layers[0].shapes[0] else { panic!("no path") };
            path.nodes[2].info.name = Some("top".into());
            Ok(())
        })
        .unwrap();
        s.execute("path.lockPath", &json!({"glyph": "a", "shapes": [0]})).unwrap();
        s
    };
    let shapes = |s: &Session| s.font().unwrap().glyph("a").unwrap().layers[0].shapes.clone();
    let steps = [
        ("transform.mirrorHorizontal", json!({}), true),
        ("transform.rotateClockwise", json!({"angle": 10}), true),
        ("path.transformations", json!({"translate": {"x": 20, "y": 0}}), true),
        ("selection.move", json!({"shapes": [0, 1], "dx": 10, "dy": 0}), true),
        ("selection.move", json!({"points": [[0, 1], [1, 1]], "dx": 10, "dy": 0}), true),
        ("selection.move", json!({"shapes": [0], "dx": 10, "dy": 0}), false),
        ("transform.mirrorVertical", json!({"shapes": [0]}), false),
        ("filter.roundCorners", json!({"radius": 20}), true),
        ("path.reverseContours", json!({"shapes": [0]}), false),
        ("path.reconnectNodes", json!({"points": [[0, 1], [0, 2]]}), false),
        ("edit.delete", json!({"shapes": [0]}), false),
    ];
    for (id, params, changes) in steps {
        let mut s = drawn();
        let was = shapes(&s);
        let mut params = params;
        params["glyph"] = json!("a");
        let reply = s.execute(id, &params);
        assert_eq!(reply.is_ok(), changes, "{id} {params}: {reply:?}");
        let now = shapes(&s);
        assert_eq!(now[0], was[0], "{id} {params}");
        assert_eq!(now[1] != was[1], changes, "{id} {params}");
        if changes {
            s.execute("edit.undo", &json!({})).unwrap();
            assert_eq!(shapes(&s), was, "undo {id}");
        }
    }
}

/// Two masters with two alike squares each, the first of them locked in the second master only.
fn locked_in_the_second_master() -> (Session, String) {
    let mut s = Session::with_document();
    let bold = run(&mut s, "font.master.add", json!({"name": "Bold"}))["master"]["id"].as_str().unwrap().to_string();
    let square = |x: f64| glyphcraft_model::Shape::Path(glyphcraft_model::Path::rect(x, 0.0, x + 100.0, 200.0));
    s.edit("draw", |font| {
        for layer in &mut font.glyph_mut("a")?.layers {
            layer.shapes = vec![square(0.0), square(300.0)];
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "path.lockPath", json!({"glyph": "a", "layer": bold, "shapes": [0]}));
    (s, bold)
}

/// A path that is locked in one of the masters a command changes keeps the glyph as it is in all of them, where it would leave them
/// built differently or moved apart.
#[test]
fn masters_stay_alike_where_a_path_is_locked_in_one() {
    let (mut s, bold) = locked_in_the_second_master();
    let before = s.font().unwrap().clone();
    let first = before.masters[0].id.clone();
    let r = run(&mut s, "filter.roundCorners", json!({"glyphs": ["a"], "layers": [first, bold], "radius": 10}));
    assert_eq!((&r["glyphs"], &r["skipped"][0]["glyph"]), (&json!([]), &json!("a")), "{r}");
    assert_eq!(s.font().unwrap(), &before);
    let whole = json!({"glyph": "a", "shapes": [0], "dx": 10, "dy": 0, "matchLayers": true});
    let e = s.execute("selection.move", &whole).unwrap_err().to_string();
    assert!(e.contains("locked") && s.font().unwrap() == &before, "{e}");
    // The master it is not locked in changes by itself.
    let r = run(&mut s, "filter.roundCorners", json!({"glyphs": ["a"], "radius": 10}));
    assert_eq!(r["glyphs"], json!(["a"]), "{r}");
}

/// So does a command that builds the glyph anew or puts another drawing in its place.
#[test]
fn a_locked_path_is_not_replaced() {
    let (mut s, bold) = locked_in_the_second_master();
    let before = s.font().unwrap().clone();
    let first = before.masters[0].id.clone();
    let r = run(&mut s, "edit.copyLayerToLayer", json!({"glyphs": ["a"], "from": first, "to": bold}));
    assert_eq!(r["skipped"][0]["glyph"], json!("a"), "{r}");
    let e = s.execute("glyph.componentFromSelection", &json!({"glyph": "a", "layer": bold, "shapes": [0]})).unwrap_err().to_string();
    assert!(e.contains("locked"), "{e}");
    assert_eq!(s.font().unwrap(), &before);
}

/// A master locked as a whole keeps its anchors, paths and width under commands from outside, until it is unlocked.
#[test]
fn a_locked_master_loses_nothing() {
    let (mut s, _) = session();
    run(&mut s, "anchor.add", json!({"glyph": "A", "layer": "m01", "name": "top", "x": 200, "y": 700}));
    run(&mut s, "layers.setLocked", json!({"glyph": "A", "layer": "m01", "locked": true}));
    let held = glyph(&s, "A").layers[0].clone();
    for (command, params) in [
        ("anchor.setPosition", json!({"glyph": "A", "layer": "m01", "anchor": "top", "x": 0, "y": 0})),
        ("anchor.remove", json!({"glyph": "A", "layer": "m01", "anchors": ["top"]})),
        ("anchor.add", json!({"glyph": "A", "layer": "m01", "name": "bottom", "x": 200, "y": 0})),
        ("edit.delete", json!({"glyph": "A", "layer": "m01", "anchors": ["top"], "shapes": [0]})),
        ("path.addPath", json!({"glyph": "A", "layer": "m01", "nodes": ell(10.0)})),
    ] {
        assert!(s.execute(command, &params).is_err(), "{command} changed a locked master");
    }
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "layer": "m01", "value": 900}));
    assert_eq!(glyph(&s, "A").layers[0], held);
    // The other master is open.
    run(&mut s, "anchor.add", json!({"glyph": "A", "layer": "m02", "name": "top", "x": 200, "y": 700}));
    run(&mut s, "layers.setLocked", json!({"glyph": "A", "layer": "m01", "locked": false}));
    run(&mut s, "anchor.remove", json!({"glyph": "A", "layer": "m01", "anchors": ["top"]}));
    assert!(glyph(&s, "A").layers[0].anchors.is_empty());
}
