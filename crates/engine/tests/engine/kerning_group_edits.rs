//! `kerning.deleteGroup`, `kerning.joinGroups` and `kerning.newGroup`: the exported font kerns the
//! same before and after wherever the kerning is kept, at every master.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_engine::Session;
use glyphcraft_interp::instance::{InterpOptions, instance_font};
use glyphcraft_model::plist::{Array, Dict, Value as Plist};
use glyphcraft_model::{Axis, Family, Font, Instance, KernTable, Layer, Master};
use glyphcraft_shaping::{Direction as Run, ShapeRequest, ShapingFont, Tag, shape};
use glyphcraft_spacing::kerning::{Direction, KernIndex};
use serde_json::{Value, json};

const LETTERS: [char; 9] = ['O', 'D', 'Q', 'C', 'G', 'V', 'W', 'Y', 'T'];
const LIGHT: [(&str, &str, i32); 11] = [
    ("@O", "@V", -50),
    ("@O", "W", -41),
    ("D", "@V", -32),
    ("Q", "V", -23),
    ("@C", "@V", -20),
    ("G", "W", -3),
    ("@C", "T", 9),
    ("@O", "Y", -7),
    ("T", "@O", -15),
    ("V", "O", -12),
    ("W", "@O", -9),
];
const BOLD: [(&str, &str, i32); 8] =
    [("@O", "@V", -60), ("@O", "W", -44), ("D", "@V", -30), ("@C", "@V", -35), ("G", "W", -4), ("@C", "Y", -12), ("@O", "Y", -7), ("T", "@O", -18)];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// A refused command, which leaves the font as it was; gives the message.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = Arc::clone(&s.doc().unwrap().font);
    let message = s.execute(id, &p).expect_err(id).to_string();
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p}: a refused command changed the font");
    message
}

/// A light and a bold master without kerning, and static instances at the places `instances` on their axis.
fn masters(instances: &[f64]) -> Session {
    let mut s = Session::with_document();
    s.edit("masters", |font| {
        font.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = vec![100.0];
        let light = masters[0].id.clone();
        let bold = Master { id: "bold".into(), name: "Bold".into(), location: vec![900.0], ..masters[0].clone() };
        masters.push(bold);
        for at in 0..font.glyphs.len() {
            let mut glyph = font.glyphs.get_mut_at(at).unwrap();
            let layer = glyph.layer_mut(&light).unwrap().clone();
            glyph.layers.push(Layer { id: "bold".into(), master: "bold".into(), ..layer });
        }
        let at = |place: &f64| Instance { name: format!("At {place}"), location: vec![*place], ..Instance::default() };
        font.instances = Arc::new(instances.iter().map(at).collect());
        Ok(())
    })
    .unwrap();
    s
}

/// The font of [`masters`] with the right groups O (O D Q) and C (C G), the left groups V (V W)
/// and O (O C Q), and pairs of every kind, not the same ones in both masters.
fn font() -> Session {
    let mut s = masters(&[500.0]);
    for (id, group, glyphs) in [
        ("kerning.setRightGroup", "O", json!(["O", "D", "Q"])),
        ("kerning.setRightGroup", "C", json!(["C", "G"])),
        ("kerning.setLeftGroup", "V", json!(["V", "W"])),
        ("kerning.setLeftGroup", "O", json!(["O", "C", "Q"])),
    ] {
        run(&mut s, id, json!({"glyphs": glyphs, "group": group}));
    }
    for (master, pairs) in [("m01", LIGHT.as_slice()), ("bold", BOLD.as_slice())] {
        for (left, right, value) in pairs {
            run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value, "master": master}));
        }
    }
    s
}

/// The advance of the first of every two letters in the variable font the export compiles, in the
/// light and in the bold master.
fn exported(s: &Session) -> Vec<(String, i32, i32)> {
    let font = Arc::clone(&s.doc().unwrap().font);
    let var = compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap();
    let shaper = ShapingFont::new(Arc::from(var.compiled.bytes.as_slice()), &[]).unwrap();
    let [light, bold] = [100.0, 900.0].map(|wght| shaper.at_location(&[(Tag::new(b"wght"), wght)]));
    let advance = |font: &ShapingFont, text: &str| {
        let req = ShapeRequest { script: Some(Tag::new(b"Latn")), direction: Run::LeftToRight, ..ShapeRequest::new(text) };
        shape(font, &req).unwrap()[0].x_advance
    };
    LETTERS
        .into_iter()
        .flat_map(|a| LETTERS.map(|b| format!("{a}{b}")))
        .map(|text| (text.clone(), advance(&light, &text), advance(&bold, &text)))
        .collect()
}

/// The kerning of every two letters in every direction, in the light and in the bold master.
fn kerning(s: &Session) -> Vec<(Direction, String, f64, f64)> {
    let index = KernIndex::new(s.font().unwrap());
    let value =
        |direction, master: &str, a: char, b: char| index.lookup(direction, master, &a.to_string(), &b.to_string()).unwrap().map_or(0.0, |p| p.value);
    let pairs = LETTERS.into_iter().flat_map(|a| LETTERS.map(|b| (a, b)));
    let pairs: Vec<(char, char)> = pairs.collect();
    [Direction::Ltr, Direction::Rtl]
        .into_iter()
        .flat_map(|d| pairs.iter().map(move |(a, b)| (d, *a, *b)))
        .map(|(d, a, b)| (d, format!("{a}{b}"), value(d, "m01", a, b), value(d, "bold", a, b)))
        .collect()
}

fn of(s: &Session, pair: &str) -> (f64, f64) {
    kerning(s).into_iter().find(|(d, p, ..)| *d == Direction::Ltr && p == pair).map(|(_, _, light, bold)| (light, bold)).unwrap()
}

/// The kerning of every two letters in the static instance `nth`.
fn in_instance(s: &Session, nth: usize) -> Vec<(String, f64)> {
    let options = InterpOptions { round_kerning: false, ..InterpOptions::default() };
    let instance = instance_font(s.font().unwrap(), nth, &options).unwrap();
    of_master(&instance, &instance.masters[0].id)
}

/// The left-to-right kerning of every two letters in a master of `font`.
fn of_master(font: &Font, master: &str) -> Vec<(String, f64)> {
    let index = KernIndex::new(font);
    let value = |a: char, b: char| index.lookup(Direction::Ltr, master, &a.to_string(), &b.to_string()).unwrap().map_or(0.0, |p| p.value);
    LETTERS.into_iter().flat_map(|a| LETTERS.map(|b| (format!("{a}{b}"), value(a, b)))).collect()
}

/// The middle of what two masters have for every two letters.
fn middle(s: &Session, [one, other]: [&str; 2]) -> Vec<(String, f64)> {
    let font = s.font().unwrap();
    of_master(font, one).into_iter().zip(of_master(font, other)).map(|((pair, a), (_, b))| (pair, (a + b) / 2.0)).collect()
}

/// Every two letters have the values they should have; the message lists the others as the pair, its value and the right one.
fn assert_same(is: &[(String, f64)], should: &[(String, f64)], what: &str) {
    assert_eq!(is.len(), should.len(), "{what}");
    let differ = |((_, a), (_, b)): &(&(String, f64), &(String, f64))| (a - b).abs() > 1e-6;
    let wrong: Vec<(&str, f64, f64)> = is.iter().zip(should).filter(differ).map(|((pair, a), (_, b))| (pair.as_str(), *a, *b)).collect();
    assert!(wrong.is_empty(), "{what}: {wrong:?}");
}

/// The changes that keep the kerning of every glyph.
fn keeping() -> Vec<(&'static str, Value)> {
    vec![
        ("kerning.deleteGroup", json!({"side": "right", "group": "O"})),
        ("kerning.deleteGroup", json!({"side": "left", "group": "V"})),
        ("kerning.joinGroups", json!({"side": "right", "into": "O", "from": "C"})),
        ("kerning.joinGroups", json!({"side": "right", "into": "C", "from": "O", "values": "from"})),
        ("kerning.joinGroups", json!({"side": "left", "into": "V", "from": "O", "partners": [{"partner": "@O", "values": "from"}]})),
        ("kerning.newGroup", json!({"side": "right", "glyphs": ["D", "Q"]})),
        ("kerning.newGroup", json!({"side": "left", "glyphs": ["W", "V"]})),
    ]
}

#[test]
fn the_exported_font_kerns_the_same_where_the_kerning_is_kept() {
    let mut s = font();
    let before = exported(&s);
    // The font has the kerning at both ends of the axis, exceptions included.
    let base = |text: &str| {
        before.iter().find(|(t, ..)| t.starts_with(text.chars().next().unwrap()) && t.ends_with('D')).map(|(_, light, _)| *light).unwrap()
    };
    for (text, light, bold) in [("OV", -50, -60), ("OW", -41, -44), ("DW", -32, -30), ("QV", -23, -60), ("CY", 0, -12)] {
        let (_, l, b) = before.iter().find(|(t, ..)| t == text).unwrap();
        assert_eq!((l - base(text), b - base(text)), (light, bold), "{text}");
    }
    for (id, params) in keeping() {
        let steps = s.doc().unwrap().history.undo.len();
        run(&mut s, id, params.clone());
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1, "{id} {params}");
        assert_eq!(exported(&s), before, "{id} {params}");
        run(&mut s, "edit.undo", json!({}));
    }
}

#[test]
fn right_to_left_pairs_keep_their_values_too() {
    let mut s = font();
    // A first glyph in right-to-left text faces the pair with its left side.
    for (left, right, value) in [("@V", "@O", -21), ("W", "@O", -8), ("@V", "D", 4), ("@O", "Y", -6)] {
        run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value, "direction": "rtl"}));
    }
    let before = kerning(&s);
    for (id, params) in keeping() {
        run(&mut s, id, params.clone());
        assert_eq!(kerning(&s), before, "{id} {params}");
        run(&mut s, "edit.undo", json!({}));
    }
}

#[test]
fn an_instance_between_the_masters_keeps_its_kerning_too() {
    let mut s = font();
    let before = middle(&s, ["m01", "bold"]);
    assert_same(&in_instance(&s, 0), &before, "before a change");
    for (id, params) in keeping() {
        run(&mut s, id, params.clone());
        assert_same(&in_instance(&s, 0), &before, &format!("{id} {params}"));
        run(&mut s, "edit.undo", json!({}));
    }
}

/// The joined glyph C keeps its value with the group V as an exception in the light master only, which in an instance
/// hides the value the bold master has for the group with W.
#[test]
fn joined_glyphs_keep_the_value_an_exception_of_another_master_would_hide() {
    // Whether the joined groups stand first in the pair, and how many exceptions each master gets.
    for (first, counts) in [(true, json!([["m01", 2]])), (false, json!([["m01", 1], ["bold", 1]]))] {
        let mut s = masters(&[500.0]);
        let (joined, facing) = if first { ("right", "left") } else { ("left", "right") };
        let command = |side: &str| if side == "right" { "kerning.setRightGroup" } else { "kerning.setLeftGroup" };
        for (side, group, glyphs) in [(joined, "O", json!(["O"])), (joined, "C", json!(["C"])), (facing, "V", json!(["V", "W"]))] {
            run(&mut s, command(side), json!({"glyphs": glyphs, "group": group}));
        }
        for (master, own, other, value) in [
            ("m01", "@O", "@V", -50),
            ("m01", "@C", "@V", -20),
            ("bold", "@O", "@V", -60),
            ("bold", "@O", "W", -40),
            ("bold", "@C", "@V", -60),
            ("bold", "@C", "W", -40),
        ] {
            let (left, right) = if first { (own, other) } else { (other, own) };
            run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value, "master": master}));
        }
        let (before, light, bold) = (middle(&s, ["m01", "bold"]), of_master(s.font().unwrap(), "m01"), of_master(s.font().unwrap(), "bold"));
        assert_same(&in_instance(&s, 0), &before, &format!("first: {first}"));
        let pair = if first { "CW" } else { "WC" };
        assert_eq!(before.iter().find(|(p, _)| p == pair).unwrap().1, -30.0);

        let out = run(&mut s, "kerning.joinGroups", json!({"side": joined, "into": "O", "from": "C"}));
        assert_same(&in_instance(&s, 0), &before, &format!("first: {first}"));
        let font = s.font().unwrap();
        assert_eq!((of_master(font, "m01"), of_master(font, "bold")), (light, bold), "first: {first}");
        let told: Vec<Value> = out["exceptions"].as_array().unwrap().iter().map(|e| json!([e["master"], e["count"]])).collect();
        assert_eq!(json!(told), counts, "first: {first}");
    }
}

/// Many small tables in three masters; each instance is between two of them.
#[test]
fn joined_groups_keep_the_kerning_between_any_two_masters() {
    const OWN: [&str; 6] = ["@O", "@C", "O", "D", "C", "Q"];
    const OTHER: [&str; 4] = ["@V", "V", "W", "T"];
    const VALUES: [f64; 5] = [0.0, -10.0, -20.0, -40.0, -60.0];
    // A fixed sequence of numbers (Knuth's constants for a linear congruential generator).
    let mut state = 1u64;
    let mut next = |below: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    for side in ["right", "left"] {
        let first = side == "right";
        let mut s = masters(&[300.0, 700.0]);
        s.edit("a master in the middle", |font| {
            let light = font.masters[0].clone();
            Arc::make_mut(&mut font.masters).insert(1, Master { id: "medium".into(), name: "Medium".into(), location: vec![500.0], ..light.clone() });
            for at in 0..font.glyphs.len() {
                let mut glyph = font.glyphs.get_mut_at(at).unwrap();
                let layer = glyph.layer_mut(&light.id).unwrap().clone();
                glyph.layers.push(Layer { id: "medium".into(), master: "medium".into(), ..layer });
            }
            Ok(())
        })
        .unwrap();
        let (own, facing) = if first { ("kerning.setRightGroup", "kerning.setLeftGroup") } else { ("kerning.setLeftGroup", "kerning.setRightGroup") };
        for (id, group, glyphs) in [(own, "O", json!(["O", "D"])), (own, "C", json!(["C"])), (facing, "V", json!(["V", "W"]))] {
            run(&mut s, id, json!({"glyphs": glyphs, "group": group}));
        }
        for case in 0..150 {
            let mut table = KernTable::default();
            for master in ["m01", "medium", "bold"] {
                for _ in 0..=next(4) {
                    let (a, b, value) = (OWN[next(OWN.len())], OTHER[next(OTHER.len())], VALUES[next(VALUES.len())]);
                    let (a, b) = if first { (a, b) } else { (b, a) };
                    let side = |text: &str, prefix: &str| text.strip_prefix('@').map_or(text.to_string(), |group| format!("{prefix}{group}"));
                    table.set(master, &side(a, "@MMK_L_"), &side(b, "@MMK_R_"), value);
                }
            }
            s.edit("pairs", |font| {
                Arc::make_mut(&mut font.kerning).ltr = table.clone();
                Ok(())
            })
            .unwrap();
            let before = [middle(&s, ["m01", "medium"]), middle(&s, ["medium", "bold"])];
            let values = if next(2) == 0 { "into" } else { "from" };
            run(&mut s, "kerning.joinGroups", json!({"side": side, "into": "O", "from": "C", "values": values}));
            for (nth, before) in before.iter().enumerate() {
                assert_same(&in_instance(&s, nth), before, &format!("{side}, case {case}, instance {nth}: {table:?}"));
            }
            run(&mut s, "edit.undo", json!({}));
        }
    }
}

/// The bold UFO has Q in the group C, and the light one in O.
#[test]
fn a_master_with_groups_of_its_own_keeps_its_kerning() {
    let mut s = font();
    let list = |names: &[&str]| Plist::Array(Array { items: names.iter().map(|n| Plist::String((*n).into())).collect(), ..Default::default() });
    s.edit("groups of the files", |font| {
        for (i, (o, c)) in
            [(["O", "D", "Q"].as_slice(), ["C", "G"].as_slice()), (["O", "D"].as_slice(), ["C", "G", "Q"].as_slice())].iter().enumerate()
        {
            let mut groups = Dict::new();
            groups.insert("public.kern1.O", list(o));
            groups.insert("public.kern1.C", list(c));
            groups.insert("public.kern2.V", list(&["V", "W"]));
            groups.insert("public.kern2.O", list(&["O", "C", "Q"]));
            Arc::make_mut(&mut font.masters)[i].extra.push(Family::Ufo, "groups.plist", Plist::Dict(groups));
        }
        Ok(())
    })
    .unwrap();
    let before = exported(&s);
    let bold = |text: &str| before.iter().find(|(t, ..)| t == text).unwrap().2;
    assert_eq!(bold("QV") - bold("QD"), -35, "Q has the kerning of C in the bold master");
    for (id, params) in keeping() {
        run(&mut s, id, params.clone());
        assert_eq!(exported(&s), before, "{id} {params}");
        run(&mut s, "edit.undo", json!({}));
    }
}

#[test]
fn deleting_a_group_counts_its_pairs_before_and_after() {
    let mut s = font();
    let expected = json!({"side": "left", "group": "V", "glyphs": ["V", "W"], "masters": [
        {"master": "m01", "direction": "ltr", "pairs": 3, "written": 5, "exceptions": 3},
        {"master": "bold", "direction": "ltr", "pairs": 3, "written": 5, "exceptions": 2},
    ]});
    let asked = run(&mut s, "kerning.deleteGroup", json!({"side": "left", "group": "V", "apply": false}));
    assert_eq!(asked, expected);
    assert_eq!(run(&mut s, "kerning.deleteGroup", json!({"side": "left", "group": "@V"})), expected);
    assert!(s.font().unwrap().glyph("V").unwrap().kern_groups.left.is_none());
    run(&mut s, "edit.undo", json!({}));

    // Without the kerning only the glyphs' own pairs stay.
    let out = run(&mut s, "kerning.deleteGroup", json!({"side": "left", "group": "V", "keepKerning": false}));
    assert_eq!(out["masters"][0], json!({"master": "m01", "direction": "ltr", "pairs": 3, "written": 0, "exceptions": 3}));
    assert_eq!([of(&s, "OV"), of(&s, "OW"), of(&s, "QV"), of(&s, "CV")], [(0.0, 0.0), (-41.0, -44.0), (-23.0, 0.0), (0.0, 0.0)]);

    // A group that only pairs name goes with them.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["V", "W"], "group": null}));
    let out = run(&mut s, "kerning.deleteGroup", json!({"side": "left", "group": "V"}));
    assert_eq!((&out["glyphs"], &out["masters"][0]["pairs"], &out["masters"][0]["written"]), (&json!([]), &json!(3), &json!(0)));
    assert!(refused(&mut s, "kerning.deleteGroup", json!({"side": "left", "group": "V"})).contains("uses the left group `V`"));
    assert!(refused(&mut s, "kerning.deleteGroup", json!({"side": "first", "group": "O"})).contains("`side`"));
}

#[test]
fn joining_lists_the_values_that_differ_and_takes_the_chosen_ones() {
    let mut s = font();
    let row = |partner: &str, masters: Value| json!({"partner": partner, "direction": "ltr", "masters": masters});
    let at = |master: &str, into: f64, from: f64, value: f64| json!({"master": master, "into": into, "from": from, "value": value});
    let out = run(&mut s, "kerning.joinGroups", json!({"side": "right", "into": "O", "from": "C", "apply": false}));
    assert_eq!(out["glyphs"], json!(["C", "G"]));
    assert_eq!(
        out["differences"],
        json!([
            row("@V", json!([at("m01", -50.0, -20.0, -50.0), at("bold", -60.0, -35.0, -60.0)])),
            row("W", json!([at("m01", -41.0, -20.0, -41.0), at("bold", -44.0, -35.0, -44.0)])),
            row("Y", json!([at("m01", -7.0, 0.0, -7.0), at("bold", -7.0, -12.0, -7.0)])),
            row("T", json!([at("m01", 0.0, 9.0, 0.0)])),
        ])
    );
    assert_eq!(out["exceptions"], json!([{"master": "m01", "direction": "ltr", "count": 6}, {"master": "bold", "direction": "ltr", "count": 4}]));

    let choice = json!([{"partner": "@V", "values": "from"}, {"partner": "T", "values": "from", "direction": "ltr"}]);
    let out = run(&mut s, "kerning.joinGroups", json!({"side": "right", "into": "O", "from": "C", "partners": choice, "keepOthers": false}));
    assert_eq!(out["exceptions"], json!([]));
    let glyphs = &s.font().unwrap().glyphs;
    assert!(["O", "D", "Q", "C", "G"].iter().all(|g| glyphs.get(g).unwrap().kern_groups.right.as_deref() == Some("O")));
    for glyph in ["O", "C"] {
        let with = |other: &str| of(&s, &format!("{glyph}{other}"));
        assert_eq!([with("V"), with("W"), with("Y"), with("T")], [(-20.0, -35.0), (-41.0, -44.0), (-7.0, -7.0), (9.0, 0.0)], "{glyph}");
    }
    assert_eq!([of(&s, "DV"), of(&s, "GW")], [(-32.0, -30.0), (-3.0, -4.0)], "a glyph's own pairs stay");

    let mut s = font();
    let mut fails = |params: Value| refused(&mut s, "kerning.joinGroups", params);
    assert!(fails(json!({"side": "right", "into": "O", "from": "O"})).contains("same group"));
    assert!(fails(json!({"side": "right", "into": "O", "from": "V"})).contains("uses the right group `V`"));
    assert!(fails(json!({"side": "right", "into": "O", "from": "C", "values": "both"})).contains("`values`"));
    let unknown = json!([{"partner": "A", "values": "from"}]);
    assert!(fails(json!({"side": "right", "into": "O", "from": "C", "partners": unknown})).contains("no pair with"));
}

#[test]
fn a_new_group_copies_pairs_and_an_emptied_one_goes() {
    let mut s = font();
    let out = run(&mut s, "kerning.newGroup", json!({"side": "right", "glyphs": ["D", "Q"]}));
    assert_eq!(
        out,
        json!({"side": "right", "group": "D", "glyphs": ["D", "Q"], "pairsOf": "O", "emptied": [], "masters": [
            {"master": "m01", "direction": "ltr", "pairs": 3, "exceptions": 0},
            {"master": "bold", "direction": "ltr", "pairs": 3, "exceptions": 0},
        ]})
    );
    // The new group is kerned by itself from now on.
    run(&mut s, "kerning.setPair", json!({"left": "@D", "right": "Y", "value": 30}));
    assert_eq!([of(&s, "OY"), of(&s, "QY")], [(-7.0, -7.0), (30.0, -7.0)]);

    // Glyphs of two groups get no pairs unless a group is named; the name D is taken.
    let out = run(&mut s, "kerning.newGroup", json!({"side": "right", "glyphs": ["D", "C", "G"], "apply": false}));
    assert_eq!((&out["group"], &out["pairsOf"], &out["emptied"]), (&json!("D.2"), &Value::Null, &json!(["C"])));
    run(&mut s, "kerning.newGroup", json!({"side": "right", "glyphs": ["C", "G", "T"], "group": "round", "pairsOf": "O"}));
    assert_eq!([of(&s, "CV"), of(&s, "TV"), of(&s, "GW")], [(-50.0, -60.0), (-50.0, -60.0), (-3.0, -4.0)]);
    let kerning = &s.font().unwrap().kerning.ltr;
    assert!(!kerning.0.iter().flat_map(|m| &m.firsts).any(|f| f.first == "@MMK_L_C"), "the pairs of the group C went with it");

    assert!(refused(&mut s, "kerning.newGroup", json!({"side": "right", "glyphs": ["O"], "group": "round"})).contains("exists already"));
    assert!(refused(&mut s, "kerning.newGroup", json!({"side": "right", "glyphs": []})).contains("empty"));
    assert!(refused(&mut s, "kerning.newGroup", json!({"side": "right", "glyphs": ["O"], "pairsOf": "none"})).contains("`pairsOf`"));
}

/// Every way by which glyphs come into the group of T, on both sides and in both directions, where the group is kerned
/// with a group and with single glyphs. A value a glyph has by itself stays, whatever the group has, in each master for
/// itself, and where it has none it gets that of T; the instance between the masters agrees.
#[test]
fn glyphs_that_come_into_a_group_keep_the_values_they_have_by_themselves() {
    // T, and D with other values, Q with the same ones, C with 0; G has none. D and C have some in one master only.
    let light = [
        ("T", "@V", -50),
        ("T", "W", -41),
        ("T", "Y", -7),
        ("D", "@V", -20),
        ("D", "Y", -3),
        ("D", "O", 11),
        ("Q", "@V", -50),
        ("Q", "Y", -7),
        ("C", "V", 0),
        ("C", "Y", 0),
    ];
    let bold = [("T", "@V", -60), ("T", "W", -44), ("T", "Y", -9), ("D", "Y", -9), ("Q", "@V", -60), ("Q", "Y", -30), ("C", "V", -1)];
    let ways = ["new", "all at once", "one by one", "copied", "joined", "all kept"];
    for (side, direction) in [("right", "ltr"), ("left", "ltr"), ("right", "rtl"), ("left", "rtl")] {
        let first = (side == "right") == (direction == "ltr");
        let (own_setter, other_setter) =
            if side == "right" { ("kerning.setRightGroup", "kerning.setLeftGroup") } else { ("kerning.setLeftGroup", "kerning.setRightGroup") };
        for way in ways {
            let what = format!("{way}, {side}, {direction}");
            let mut s = masters(&[500.0]);
            run(&mut s, other_setter, json!({"glyphs": ["V", "W"], "group": "V"}));
            for (master, pairs) in [("m01", light.as_slice()), ("bold", bold.as_slice())] {
                for (own, other, value) in pairs {
                    let (left, right) = if first { (own, other) } else { (other, own) };
                    let pair = json!({"left": left, "right": right, "value": value, "master": master, "direction": direction});
                    run(&mut s, "kerning.setPair", pair);
                }
            }
            if way != "new" {
                run(&mut s, "kerning.newGroup", json!({"side": side, "glyphs": ["T"], "group": "T", "pairsOfGlyph": "T"}));
            }
            if ["joined", "all kept"].contains(&way) {
                run(&mut s, own_setter, json!({"glyphs": ["D", "Q", "C", "G"], "group": "X"}));
            }
            let along = Direction::from_name(direction).unwrap();
            let values = |s: &Session| -> Vec<(char, char, [Option<f64>; 2])> {
                let index = KernIndex::new(s.font().unwrap());
                let value = |own: char, other: char, master: &str| {
                    let (a, b) = if first { (own, other) } else { (other, own) };
                    index.lookup(along, master, &a.to_string(), &b.to_string()).unwrap().map(|applied| applied.value)
                };
                LETTERS.into_iter().flat_map(|a| LETTERS.map(|b| (a, b, ["m01", "bold"].map(|master| value(a, b, master))))).collect()
            };
            let before = values(&s);
            let entering = ["D", "Q", "C", "G"];
            match way {
                "new" => {
                    run(&mut s, "kerning.newGroup", json!({"side": side, "glyphs": ["T", "D", "Q", "C", "G"], "pairsOfGlyph": "T"}));
                }
                "all at once" => {
                    run(&mut s, own_setter, json!({"glyphs": entering, "group": "T"}));
                }
                "one by one" => {
                    for glyph in entering {
                        run(&mut s, own_setter, json!({"glyphs": [glyph], "group": "T"}));
                    }
                }
                "copied" => {
                    run(&mut s, "kerning.newGroup", json!({"side": side, "glyphs": entering, "pairsOf": "T"}));
                }
                _ => {
                    let keep = way == "all kept";
                    run(&mut s, "kerning.joinGroups", json!({"side": side, "into": "T", "from": "X", "keepOthers": keep}));
                }
            }
            let of_t = |other: char| before.iter().find(|(own, partner, _)| (*own, *partner) == ('T', other)).unwrap().2;
            for ((own, other, was), (.., is)) in before.iter().zip(values(&s)) {
                let takes = "DQCG".contains(*own) && way != "all kept";
                let given = of_t(*other);
                let should: Vec<f64> = (0..2).map(|nth| was[nth].or(given[nth].filter(|_| takes)).unwrap_or(0.0)).collect();
                assert_eq!(is.map(|value| value.unwrap_or(0.0)).to_vec(), should, "{what}: {own} with {other}");
            }
            if direction == "ltr" {
                assert_same(&in_instance(&s, 0), &middle(&s, ["m01", "bold"]), &what);
            }
        }
    }
}

#[test]
fn the_glyph_that_gives_a_new_group_its_pairs_is_one_of_its_glyphs_and_in_no_group() {
    let mut s = font();
    let mut fails = |more: Value| {
        let mut params = json!({"side": "right", "glyphs": ["T", "D"], "group": "new"});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        refused(&mut s, "kerning.newGroup", params)
    };
    assert!(fails(json!({"pairsOfGlyph": "V"})).contains("not one of `glyphs`"));
    assert!(fails(json!({"pairsOfGlyph": "D"})).contains("is in the right group `O`"));
    assert!(fails(json!({"pairsOfGlyph": "T", "pairsOf": "O"})).contains("not both"));
}
