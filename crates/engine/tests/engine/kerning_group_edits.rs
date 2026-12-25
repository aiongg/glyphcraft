//! `kerning.deleteGroup`, `kerning.joinGroups`, `kerning.newGroup` and `kerning.newGroups`: the exported font kerns the
//! same before and after wherever the kerning is kept, at every master. And every other way by which glyphs come into a group.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_engine::Session;
use glyphcraft_interp::instance::{InterpOptions, instance_font};
use glyphcraft_model::plist::{Array, Dict, Value as Plist};
use glyphcraft_model::{Axis, Family, Font, Instance, KernTable, Layer, Master, PerAxis};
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
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let light = masters[0].id.clone();
        let bold = Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..masters[0].clone() };
        masters.push(bold);
        for at in 0..font.glyphs.len() {
            let mut glyph = font.glyphs.get_mut_at(at).unwrap();
            let layer = glyph.layer_mut(&light).unwrap().clone();
            glyph.layers.push(Layer { id: "bold".into(), master: "bold".into(), ..layer });
        }
        let at = |place: &f64| Instance { name: format!("At {place}"), location: PerAxis::as_read(vec![*place]), ..Instance::default() };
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
    in_instance_along(s, nth, Direction::Ltr)
}

fn in_instance_along(s: &Session, nth: usize, direction: Direction) -> Vec<(String, f64)> {
    let options = InterpOptions { round_kerning: false, ..InterpOptions::default() };
    let instance = instance_font(s.font().unwrap(), nth, &options).unwrap();
    along(&instance, &instance.masters[0].id, direction)
}

/// The left-to-right kerning of every two letters in a master of `font`.
fn of_master(font: &Font, master: &str) -> Vec<(String, f64)> {
    along(font, master, Direction::Ltr)
}

fn along(font: &Font, master: &str, direction: Direction) -> Vec<(String, f64)> {
    let index = KernIndex::new(font);
    let value = |a: char, b: char| index.lookup(direction, master, &a.to_string(), &b.to_string()).unwrap().map_or(0.0, |p| p.value);
    LETTERS.into_iter().flat_map(|a| LETTERS.map(|b| (format!("{a}{b}"), value(a, b)))).collect()
}

/// The instance between the light and the bold master has the middle of their values, for every two letters.
fn assert_middle(s: &Session, direction: Direction, what: &str) {
    let font = s.font().unwrap();
    let bold = along(font, "bold", direction);
    let middle: Vec<(String, f64)> = along(font, "m01", direction).into_iter().zip(bold).map(|((pair, a), (_, b))| (pair, (a + b) / 2.0)).collect();
    assert_same(&in_instance_along(s, 0, direction), &middle, what);
}

/// The pairs of the light and of the bold master in `direction` in place of those there are, with sides as
/// `kerning.setPair` takes them.
fn lay(s: &mut Session, direction: Direction, pairs: [&[(&str, &str, i32)]; 2]) {
    let prefixes = if direction == Direction::Ltr { ["@MMK_L_", "@MMK_R_"] } else { ["@MMK_R_", "@MMK_L_"] };
    let side = |text: &str, at: usize| text.strip_prefix('@').map_or(text.to_string(), |group| format!("{}{group}", prefixes[at]));
    let mut table = KernTable::default();
    for (master, pairs) in ["m01", "bold"].into_iter().zip(pairs) {
        for (first, second, value) in pairs {
            table.set(master, &side(first, 0), &side(second, 1), f64::from(*value));
        }
    }
    s.edit("pairs", |font| {
        *direction.table_mut(Arc::make_mut(&mut font.kerning)) = table;
        Ok(())
    })
    .unwrap();
}

/// What applies between two glyphs in the light and in the bold master, and the pair of the two that is stored there.
fn between(s: &Session, direction: Direction, first: &str, second: &str) -> [(f64, Option<f64>); 2] {
    let font = s.font().unwrap();
    let index = KernIndex::new(font);
    ["m01", "bold"].map(|master| {
        let value = index.lookup(direction, master, first, second).unwrap().map_or(0.0, |p| p.value);
        (value, direction.table(&font.kerning).get(master, first, second))
    })
}

/// Puts glyphs in a group, whose pairs stay as they are.
fn group(s: &mut Session, side: &str, glyphs: &[&str], group: &str) {
    let command = if side == "right" { "kerning.setRightGroup" } else { "kerning.setLeftGroup" };
    run(s, command, json!({"glyphs": glyphs, "group": group}));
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
            Arc::make_mut(&mut font.masters)
                .insert(1, Master { id: "medium".into(), name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..light.clone() });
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

/// Y goes from the group O to N, and T, which has a group of its own on the side that faces it, is kerned with them. Each
/// row has the pairs of T with the group O, of the group T with Y, of T with the group N, and of T with Y; then what
/// applies between T and Y afterwards and the pair the two have where Y stands second, and what applies where it stands
/// first.
type Move = ([Option<i32>; 4], (i32, Option<i32>), i32);
const MOVES: [Move; 8] = [
    // The pair with the old group came before Y's own; without a pair with the new one the own pair applies.
    ([Some(-50), Some(-30), None, None], (-30, None), -30),
    ([Some(-50), Some(-30), Some(-70), None], (-70, None), -30),
    // Y had the value by itself.
    ([None, Some(-30), Some(-70), None], (-30, Some(-30)), -30),
    ([None, Some(0), Some(-70), None], (0, Some(0)), 0),
    ([None, Some(-70), Some(-70), None], (-70, None), -70),
    // Y had none.
    ([Some(-50), None, Some(-70), None], (-70, None), -70),
    ([Some(-50), None, None, None], (0, None), 0),
    ([Some(-50), Some(-30), Some(-70), Some(-10)], (-10, Some(-10)), -10),
];

#[test]
fn a_glyph_has_the_same_values_in_its_new_group_whichever_way_it_came() {
    let ways = ["set", "set, the old group deleted", "joined", "copied", "copied with others"];
    for (direction, first, alone) in [Direction::Ltr, Direction::Rtl].into_iter().flat_map(|d| [(d, false, true), (d, false, false), (d, true, true)])
    {
        let (side, facing) = if first == (direction == Direction::Ltr) { ("right", "left") } else { ("left", "right") };
        let mut s = masters(&[500.0]);
        group(&mut s, facing, &["T"], "T");
        group(&mut s, side, if alone { &["Y"] } else { &["Y", "Q"] }, "O");
        group(&mut s, side, &["C"], "N");
        let pairs = |row: &Move| -> Vec<(&str, &str, i32)> {
            let sides = [("T", "@O"), ("@T", "Y"), ("T", "@N"), ("T", "Y")];
            let pairs = sides.into_iter().zip(row.0).filter_map(|((t, y), value)| Some((t, y, value?)));
            pairs.map(|(t, y, value)| if first { (y, t, value) } else { (t, y, value) }).collect()
        };
        for (way, apart) in ways.into_iter().flat_map(|way| [0, 1, 3].map(|apart| (way, apart))) {
            for (i, light) in MOVES.iter().enumerate() {
                let bold = &MOVES[(i + apart) % MOVES.len()];
                let what = format!("{way}, {direction:?}, first: {first}, alone: {alone}: {:?} and {:?}", light.0, bold.0);
                lay(&mut s, direction, [&pairs(light), &pairs(bold)]);
                let setter = if side == "right" { "kerning.setRightGroup" } else { "kerning.setLeftGroup" };
                match way {
                    "set" => run(&mut s, setter, json!({"glyphs": ["Y"], "group": "N"})),
                    "joined" => run(&mut s, "kerning.joinGroups", json!({"side": side, "into": "N", "from": "O", "keepOthers": false})),
                    "copied" => run(&mut s, "kerning.newGroup", json!({"side": side, "glyphs": ["Y"], "group": "M", "pairsOf": "N"})),
                    "copied with others" => {
                        let sets = json!([{"glyphs": ["G"], "group": "L"}, {"glyphs": ["Y"], "group": "M", "pairsOf": "N"}]);
                        run(&mut s, "kerning.newGroups", json!({"side": side, "sets": sets}))
                    }
                    _ => {
                        let out = run(&mut s, setter, json!({"glyphs": ["Y"], "group": "N", "deleteEmptied": true}));
                        assert_eq!(out["emptied"], if alone { json!(["O"]) } else { json!([]) }, "{what}");
                        let left = serde_json::to_string(&s.font().unwrap().kerning).unwrap();
                        assert!(!alone || !left.contains("_O\""), "{what}: {left}");
                        out
                    }
                };
                let is = if first { between(&s, direction, "Y", "T") } else { between(&s, direction, "T", "Y") };
                for ((value, stored), (own, second, as_first)) in is.into_iter().zip([light, bold]) {
                    let (should, kept) = if first { (*as_first, own[3]) } else { *second };
                    assert_eq!(value, f64::from(should), "{what}");
                    // Where the masters have different pairs, an instance between them can need more.
                    if apart == 0 {
                        assert_eq!(stored, kept.map(f64::from), "{what}");
                    }
                }
                assert_middle(&s, direction, &what);
                run(&mut s, "edit.undo", json!({}));
            }
        }
    }
}

/// The other font has Y in the group N and V in T, on both sides. Its kerning goes into the light master and one direction;
/// the other tables keep their pairs, and Y what it had there.
#[test]
fn an_import_of_groups_and_kerning_keeps_the_values_of_the_tables_it_leaves() {
    let start = || {
        let mut s = masters(&[500.0]);
        for side in ["right", "left"] {
            group(&mut s, side, &["T"], "T");
            group(&mut s, side, &["Y"], "O");
            group(&mut s, side, &["C"], "N");
        }
        s
    };
    let source = |pairs: &[(&str, &str, i32)]| {
        let mut s = start();
        for side in ["right", "left"] {
            group(&mut s, side, &["Y"], "N");
            group(&mut s, side, &["V"], "T");
        }
        lay(&mut s, Direction::Ltr, [pairs, &[]]);
        s.font().unwrap().clone()
    };
    let import = |s: &mut Session, pairs: &[(&str, &str, i32)], kerning: bool| {
        s.add_document(source(pairs), None).unwrap();
        run(s, "document.activate", json!({"index": 0}));
        run(s, "file.importMetrics", json!({"sourceDocument": 1, "importKerning": kerning}));
    };
    let laid = || {
        let mut s = start();
        let light = [("T", "@N", -70), ("@T", "Y", -30), ("V", "@N", -55)];
        lay(&mut s, Direction::Ltr, [&light, &[("T", "@N", -75), ("@T", "Y", -35), ("V", "@N", -65)]]);
        lay(&mut s, Direction::Rtl, [&[("T", "@N", -71), ("@T", "Y", -31)], &[]]);
        s
    };
    let kept = |value: f64| (value, Some(value));

    let mut s = laid();
    import(&mut s, &[("T", "@N", -90), ("@T", "Y", -20)], true);
    assert_eq!(between(&s, Direction::Ltr, "T", "Y"), [(-90.0, None), kept(-35.0)], "the pairs of the file are for its groups");
    assert_eq!(between(&s, Direction::Rtl, "T", "Y"), [kept(-31.0), (0.0, None)], "the file has no pairs of this direction");
    assert_eq!(between(&s, Direction::Ltr, "V", "Y")[1].0, -65.0);
    assert_middle(&s, Direction::Ltr, "kerning and groups");
    assert_middle(&s, Direction::Rtl, "kerning and groups");

    // The groups alone. V was in no group, so the pair of the group T with Y was none of its values.
    let mut s = laid();
    import(&mut s, &[], false);
    assert_eq!(between(&s, Direction::Ltr, "T", "Y"), [kept(-30.0), kept(-35.0)]);
    assert_eq!(between(&s, Direction::Ltr, "V", "Y"), [(-55.0, None), (-65.0, None)]);

    let mut s = laid();
    let text = "@MMK_R_N = [C Y];\nfeature kern {\n  pos T @MMK_R_N -90;\n} kern;\n";
    run(&mut s, "metrics.importKerning", json!({"text": text}));
    assert_eq!(between(&s, Direction::Ltr, "T", "Y"), [(-90.0, None), kept(-35.0)], "from feature code");
    assert_eq!(between(&s, Direction::Rtl, "T", "Y")[0], (-31.0, None), "the right groups stay");
    assert_middle(&s, Direction::Ltr, "from feature code");

    // The pair with the group that came into the light master would hide the bold one's in an instance.
    let mut s = start();
    lay(&mut s, Direction::Ltr, [&[], &[("@T", "Y", -40)]]);
    import(&mut s, &[("T", "@N", -90)], true);
    assert_eq!(between(&s, Direction::Ltr, "T", "Y"), [kept(-90.0), (-40.0, None)]);
    assert_middle(&s, Direction::Ltr, "a pair in one master only");
}

/// Y comes into N by a file, by glyphs taken from another version or put back, and by a paste, as an old glyph and as a new
/// one. It has a pair of its own with the groups of T and of D, and in the old group that with D did not count. What another
/// version has comes as it is there, unless the document has another pair of its own.
#[test]
fn a_group_from_another_version_comes_with_its_values_and_a_document_keeps_its_own() {
    let light = [("T", "@N", -70), ("@T", "Y", -30), ("D", "@O", -50), ("@D", "Y", -20), ("D", "@N", -60)];
    let bold = [("T", "@N", -75), ("@T", "Y", -35), ("D", "@O", -55), ("@D", "Y", -25), ("D", "@N", -65)];
    let with_y_in = |name: &str| {
        let mut s = masters(&[500.0]);
        group(&mut s, "right", &["T"], "T");
        group(&mut s, "right", &["D"], "D");
        group(&mut s, "left", &["C"], "N");
        group(&mut s, "left", &["Y"], name);
        lay(&mut s, Direction::Ltr, [&light, &bold]);
        s
    };
    let opened = || {
        let mut s = Session::new();
        s.add_document(with_y_in("N").font().unwrap().clone(), None).unwrap();
        s
    };
    let copied = run(&mut with_y_in("N"), "edit.copy", json!({"glyphs": ["Y"]}))["json"].clone();
    let dir = std::env::temp_dir().join(format!("glyphcraft-kern-groups-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("There.glyphcraft");
    run(&mut with_y_in("N"), "file.saveAs", json!({"path": path}));

    let ways = ["merge", "revert", "take", "paste over", "paste special", "paste"];
    for (way, own) in ways.into_iter().flat_map(|way| [(way, false), (way, true)]) {
        let mut s = if ["revert", "take"].contains(&way) { opened() } else { with_y_in("O") };
        let kern = |s: &mut Session| {
            if own {
                run(s, "kerning.setPair", json!({"left": "@T", "right": "Y", "value": -28}));
            }
        };
        match way {
            "merge" => {
                kern(&mut s);
                let diff = run(&mut s, "document.compareWithFile", json!({"path": path, "parts": ["kerning"]}));
                let ids: Vec<&Value> = diff["changes"].as_array().unwrap().iter().filter(|c| c["glyph"] == "Y").map(|c| &c["id"]).collect();
                assert_eq!(ids.len(), 1, "{diff}");
                run(&mut s, "document.mergeFromFile", json!({"path": path, "take": ids}));
            }
            "revert" => {
                s.edit("another group", |font| {
                    font.glyph_mut("Y")?.kern_groups.left = Some("O".into());
                    Ok(())
                })
                .unwrap();
                kern(&mut s);
                run(&mut s, "file.revertGlyph", json!({"glyphs": ["Y"]}));
            }
            "paste over" => {
                kern(&mut s);
                run(&mut s, "edit.pasteSpecial", json!({"json": copied, "mode": "sameName", "parts": ["kerningGroups"]}));
            }
            "take" => {
                s.edit("no group N", |font| {
                    font.glyph_mut("Y")?.kern_groups.left = None;
                    font.glyph_mut("C")?.kern_groups.left = None;
                    Ok(())
                })
                .unwrap();
                lay(&mut s, Direction::Ltr, [&[("@T", "Y", -30), ("@D", "Y", -20)], &[("@T", "Y", -35), ("@D", "Y", -25)]]);
                kern(&mut s);
                let pairs = json!([{"left": "T", "right": "@N"}, {"left": "D", "right": "@N"}]);
                run(&mut s, "document.takeFrom", json!({"pairs": pairs}));
            }
            _ => {
                // The pairs of a glyph that is gone stay in the font, and had no part in what it was kerned like in its group.
                run(&mut s, "glyph.removeGlyph", json!({"glyphs": ["Y"]}));
                lay(&mut s, Direction::Ltr, [&light, &bold]);
                if way == "paste" {
                    run(&mut s, "edit.paste", json!({"json": copied}));
                } else {
                    run(&mut s, "edit.pasteSpecial", json!({"json": copied, "mode": "sameName"}));
                }
            }
        }
        assert_eq!(s.font().unwrap().glyph("Y").unwrap().kern_groups.left.as_deref(), Some("N"), "{way}");
        let kept = |value: f64| (value, Some(value));
        let with_t = match way {
            "paste over" => [kept(if own { -28.0 } else { -30.0 }), kept(-35.0)],
            "merge" | "revert" | "take" if own => [kept(-28.0), (-75.0, None)],
            _ => [(-70.0, None), (-75.0, None)],
        };
        assert_eq!(between(&s, Direction::Ltr, "T", "Y"), with_t, "{way}, own: {own}");
        assert_eq!(between(&s, Direction::Ltr, "D", "Y"), [(-60.0, None), (-65.0, None)], "{way}, own: {own}");
        assert_middle(&s, Direction::Ltr, way);
    }
    let _ = std::fs::remove_dir_all(&dir);

    // The copy of a glyph has the kerning of its group too.
    let mut s = with_y_in("N");
    lay(&mut s, Direction::Ltr, [&[("T", "@N", -70), ("@T", "C.x", -30)], &[]]);
    run(&mut s, "glyph.duplicateGlyph", json!({"glyphs": ["C"], "suffix": "x"}));
    assert_eq!(between(&s, Direction::Ltr, "T", "C.x")[0], (-70.0, None));
}

/// The file of the bold master still has C in the group O that the last glyph of the font leaves.
#[test]
fn the_pairs_of_a_group_stay_in_a_master_that_has_a_glyph_in_it() {
    let mut s = masters(&[500.0]);
    group(&mut s, "left", &["Y"], "O");
    group(&mut s, "left", &["C"], "N");
    lay(&mut s, Direction::Ltr, [&[("T", "@O", -50), ("T", "D", -5)], &[("T", "@O", -60)]]);
    let list = |names: &[&str]| Plist::Array(Array { items: names.iter().map(|n| Plist::String((*n).into())).collect(), ..Default::default() });
    s.edit("groups of the files", |font| {
        for (i, (o, n)) in [(["Y"].as_slice(), ["C"].as_slice()), (["Y", "C"].as_slice(), [].as_slice())].into_iter().enumerate() {
            let mut groups = Dict::new();
            groups.insert("public.kern2.O", list(o));
            groups.insert("public.kern2.N", list(n));
            Arc::make_mut(&mut font.masters)[i].extra.push(Family::Ufo, "groups.plist", Plist::Dict(groups));
        }
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "kerning.setLeftGroup", json!({"glyphs": ["Y"], "group": "N", "deleteEmptied": true}));
    assert_eq!(out["emptied"], json!(["O"]));
    let kerning = &s.font().unwrap().kerning.ltr;
    assert_eq!((kerning.get("m01", "T", "@MMK_R_O"), kerning.get("bold", "T", "@MMK_R_O")), (None, Some(-60.0)));
}

/// Every pair of the font in its stored spelling, sorted.
fn all_pairs(s: &Session) -> Vec<String> {
    let font = s.font().unwrap();
    let mut out = Vec::new();
    for direction in Direction::ALL {
        for m in &direction.table(&font.kerning).0 {
            for f in &m.firsts {
                out.extend(f.seconds.iter().map(|(second, value)| format!("{} {} {} {second} {value}", direction.name(), m.master, f.first)));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn many_new_groups_are_what_one_after_the_other_would_be() {
    for side in ["right", "left"] {
        // D is in three sets, and the last glyph of O goes with the last one on the right.
        let sets = [
            json!({"glyphs": ["D", "Q"]}),
            json!({"glyphs": ["C", "G", "D"], "group": "round", "pairsOf": "O"}),
            json!({"glyphs": ["T", "V"], "group": "@flat", "pairsOfGlyph": "T"}),
            json!({"glyphs": ["W"], "group": "solo", "pairsOf": null}),
            json!({"glyphs": ["O", "D"], "group": "last", "pairsOf": "round"}),
        ];
        let start = || {
            let mut s = font();
            for (left, right, value) in [("@V", "@O", -21), ("W", "@O", -8), ("@V", "D", 4), ("@O", "Y", -6), ("D", "@O", 2)] {
                run(&mut s, "kerning.setPair", json!({"left": left, "right": right, "value": value, "direction": "rtl"}));
            }
            s
        };
        let (mut one, mut many) = (start(), start());
        let reports: Vec<Value> = sets
            .iter()
            .map(|set| {
                let mut params = set.clone();
                params["side"] = json!(side);
                let mut report = run(&mut one, "kerning.newGroup", params);
                report.as_object_mut().unwrap().remove("side");
                report
            })
            .collect();
        let (steps, before) = (many.doc().unwrap().history.undo.len(), all_pairs(&many));
        let asked = run(&mut many, "kerning.newGroups", json!({"side": side, "sets": sets, "apply": false}));
        assert_eq!((all_pairs(&many), many.doc().unwrap().history.undo.len()), (before.clone(), steps));
        assert_eq!(run(&mut many, "kerning.newGroups", json!({"side": side, "sets": sets})), asked);
        assert_eq!(asked, json!({"side": side, "groups": reports}), "{side}");
        assert_eq!(all_pairs(&many), all_pairs(&one), "{side}");
        for letter in LETTERS {
            let of = |s: &Session| s.font().unwrap().glyph(&letter.to_string()).unwrap().kern_groups.clone();
            assert_eq!(of(&many), of(&one), "{letter}, {side}");
        }
        assert_middle(&many, Direction::Ltr, side);
        run(&mut many, "edit.undo", json!({}));
        assert_eq!((all_pairs(&many), many.doc().unwrap().history.undo.len()), (before, steps), "one undo step");
    }
}

#[test]
fn a_group_of_many_has_the_plain_name_when_the_old_one_is_gone_in_the_end() {
    let mut s = font();
    let before = kerning(&s);
    let sets = json!([{"glyphs": ["O", "T"], "pairsOfGlyph": "O"}, {"glyphs": ["D", "Q"]}]);
    let out = run(&mut s, "kerning.newGroups", json!({"side": "right", "sets": sets}));
    let told: Vec<Value> = out["groups"].as_array().unwrap().iter().map(|g| json!([g["group"], g["pairsOf"], g["emptied"]])).collect();
    assert_eq!(told, [json!(["O", "O", []]), json!(["D", "O", ["O"]])], "{out}");
    assert_eq!(s.font().unwrap().glyph("T").unwrap().kern_groups.right.as_deref(), Some("O"));
    assert!(!all_pairs(&s).iter().any(|pair| pair.contains("O.2")));
    // T takes the kerning of O, and nothing else moves.
    for ((direction, pair, light, bold), was) in kerning(&s).into_iter().zip(&before) {
        if !pair.starts_with('T') {
            assert_eq!(&(direction, pair, light, bold), was);
        }
    }
    assert_eq!(of(&s, "TV"), (-50.0, -60.0));

    let mut fails = |sets: Value| refused(&mut s, "kerning.newGroups", json!({"side": "right", "sets": sets}));
    assert!(fails(json!([])).contains("`sets` is empty"));
    assert!(fails(json!([{"glyphs": ["V"]}, {"glyphs": ["W"], "pairsOf": "none"}])).contains("`sets[1]`: `pairsOf`"));
    assert!(fails(json!([{"glyphs": ["V"], "group": "D"}])).contains("exists already"));
    assert!(fails(json!([{"glyphs": []}])).contains("`sets[0]`: `glyphs` is empty"));
}
