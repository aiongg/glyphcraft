//! What hangs on copied paths, over the ways a path is copied and what it is pasted into.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_hinting::{DeltaDir, Deltas, Direction, Edge, NodeRef, PsHint, TtPoint};
use glyphcraft_model::attach::{CapHint, attachment};
use glyphcraft_model::corner::{CornerHint, CornerTarget, corner_hint};
use glyphcraft_model::plist::openstep;
use glyphcraft_model::{Alignment, Axis, Component, Family, Glyph, Node, NodeKind, Path, PerAxis};
use serde_json::{Value, json};

use super::*;
use glyphcraft_engine::Session;

fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Shape {
    let corners = [(x, y), (x + width, y), (x + width, y + height), (x, y + height)];
    Shape::Path(Path::new(true, corners.into_iter().map(|(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// The layer of the `nth` master of n: a component and a rectangle, with a corner on another node in each master, a cap, stems on two
/// nodes, on one and on none, two instructions with a zone and a Delta.
fn drawing(nth: usize) -> Layer {
    let more = 10.0 * nth as f64;
    let mut component = Component::new("o", 700.0 + more, 0.0);
    component.info.alignment = Alignment::Disabled;
    let mut layer = Layer::new(format!("m{:02}", nth + 1), 900.0);
    layer.shapes = vec![Shape::Component(component), rectangle(50.0 + more, 0.0, 100.0 + more, 500.0)];
    let order = NodeOrder::of_shapes(&layer.shapes);
    let node = |node: usize| NodeRef::new(0, node);
    let stem = |origin: Edge, other: Edge| PsHint::stem(true, origin, other).to_hint(Family::Glyphs, &order);
    let instruction =
        |kind: TtKind, at: usize| TtInstruction::new(kind, Direction::Vertical, TtPoint::Node(node(at))).to_hint(Family::Glyphs, &order);
    let cells: Deltas = [("m01".to_string(), [(12, DeltaDir::Up)].into_iter().collect())].into_iter().collect();
    layer.info.hints = vec![
        CornerHint::new("_corner.a", 1, nth).to_hint(),
        CapHint::new("_cap.a", 1, 1).to_hint(),
        stem(Edge::Node(node(0)), Edge::Node(node(1))),
        stem(Edge::Node(node(1)), Edge::Value(100.0)),
        // xHeight and ascender.
        instruction(TtKind::Snap { zone: ZoneRef::Index(2) }, 3),
        instruction(TtKind::Snap { zone: ZoneRef::Index(0) }, 3),
        instruction(TtKind::Delta { cells }, 2),
        stem(Edge::Value(0.0), Edge::Value(20.0)),
    ];
    layer
}

/// A font with two masters. n is drawn, w has a rectangle and e nothing.
fn font() -> Session {
    let mut s = Session::with_document();
    s.edit("fixture", |font| {
        font.family_name = "Source".into();
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let first = font.default_master()?.clone();
        let master = |nth: usize| {
            let mut master = first.clone();
            (master.id, master.name) = (format!("m{:02}", nth + 1), format!("Master {}", nth + 1));
            master.location = PerAxis::as_read(vec![100.0 * nth as f64]);
            master
        };
        *Arc::make_mut(&mut font.masters) = (0..2).map(master).collect();
        for name in ["o", "n", "w", "e", "_corner.a", "_cap.a"] {
            if font.glyph(name).is_none() {
                font.add_glyph(name, Vec::new(), 600.0)?;
            }
            let layer = |nth: usize| match name {
                "n" => drawing(nth),
                "e" => Layer::new(format!("m{:02}", nth + 1), 600.0),
                _ => Layer { shapes: vec![rectangle(-900.0, -900.0, 5000.0, 5000.0)], ..Layer::new(format!("m{:02}", nth + 1), 600.0) },
            };
            font.glyph_mut(name)?.layers = (0..2).map(layer).collect();
        }
        Ok(())
    })
    .unwrap();
    s
}

fn glyph(s: &Session, name: &str) -> Arc<Glyph> {
    Arc::clone(s.font().unwrap().glyph(name).unwrap())
}

/// What hangs in a layer and where: shapes and the file's nodes for corners and caps, paths and the model's nodes for the others.
fn hang(s: &Session, name: &str, layer: &str) -> Vec<String> {
    let glyph = glyph(s, name);
    let layer = glyph.layers.iter().find(|one| one.id == layer).unwrap();
    let order = NodeOrder::of_shapes(&layer.shapes);
    let edge = |edge: &Edge| match edge {
        Edge::Value(value) => format!("{value}"),
        Edge::Node(r) => format!("{}.{}", r.path, r.node),
    };
    let one = |hint: &Hint| {
        if let Some(corner) = corner_hint(hint).unwrap() {
            let CornerTarget::Node { shape, node } = corner.target else { panic!("{corner:?}") };
            return format!("corner {shape}.{node}");
        }
        if let Some(cap) = attachment(hint).unwrap() {
            return format!("cap {}.{}", cap.origin().0, cap.origin().1);
        }
        if let Some(stem) = PsHint::from_hint(0, hint, &order) {
            let stem = stem.unwrap();
            return format!("stem {} {}", edge(&stem.origin), edge(stem.other.as_ref().unwrap()));
        }
        let instruction = TtInstruction::from_hint(0, hint, &order).unwrap().unwrap();
        let TtPoint::Node(at) = instruction.target else { panic!("{instruction:?}") };
        match instruction.kind {
            TtKind::Snap { zone: ZoneRef::Index(zone) } => format!("snap {zone} {}.{}", at.path, at.node),
            TtKind::Snap { .. } => format!("snap auto {}.{}", at.path, at.node),
            TtKind::Delta { .. } => format!("delta {}.{}", at.path, at.node),
            other => panic!("{other:?}"),
        }
    };
    layer.info.hints.iter().map(one).collect()
}

/// What hangs on the rectangle of n in the `nth` master, on a copy of it at `shape`, which is the path at `path`.
fn all(nth: usize, shape: usize, path: usize) -> Vec<String> {
    vec![
        format!("corner {shape}.{nth}"),
        format!("cap {shape}.1"),
        format!("stem {path}.0 {path}.1"),
        format!("stem {path}.1 100"),
        format!("snap 2 {path}.3"),
        format!("snap 0 {path}.3"),
        format!("delta {path}.2"),
    ]
}

fn copy(s: &mut Session, more: Value) -> Value {
    let mut params = json!({"glyph": "n", "layer": "m01"});
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    s.execute("edit.copy", &params).unwrap()["json"].clone()
}

/// The rectangle of n, copied from both masters.
fn both(s: &mut Session) -> Value {
    copy(s, json!({"shapes": [1], "everyMaster": true}))
}

/// Pastes into m01 of `name` for all masters. Gives what the reply warns of.
fn paste(s: &mut Session, name: &str, text: &Value, more: Value) -> Vec<String> {
    let mut params = json!({"glyph": name, "layer": "m01", "text": text});
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let reply = s.execute("command.batch", &json!({"steps": [{"command": "edit.paste", "params": params}], "everyMaster": true})).unwrap();
    let warnings = reply["results"][0]["warnings"].as_array().cloned().unwrap_or_default();
    warnings.iter().map(|one| one.as_str().unwrap().to_string()).collect()
}

#[test]
fn a_pasted_path_has_in_each_master_what_hung_on_it_there() {
    let mut s = font();
    let text = both(&mut s);
    let before = glyph(&s, "w");
    assert_eq!(paste(&mut s, "w", &text, json!({})), Vec::<String>::new());
    assert_eq!((hang(&s, "w", "m01"), hang(&s, "w", "m02")), (all(0, 1, 1), all(1, 1, 1)));
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(glyph(&s, "w") == before, "one Undo takes all of it back");
}

/// A master that gets the shapes of the one in hand gets no hints with them where its hints don't count, on both ways there.
#[test]
fn a_filled_master_gets_the_corners_and_caps() {
    let attached = ["corner 0.0", "cap 0.1"];
    let mut s = font();
    s.edit("one master alone", |font| {
        font.glyph_mut("n")?.layers[1] = Layer::new("m02", 600.0);
        Ok(())
    })
    .unwrap();
    let text = both(&mut s);
    paste(&mut s, "e", &text, json!({"fillOthers": true}));
    assert_eq!(hang(&s, "e", "m01"), all(0, 0, 0));
    assert_eq!(hang(&s, "e", "m02"), attached);

    let mut s = font();
    let text = copy(&mut s, json!({"shapes": [1]}));
    let steps = json!([{"command": "edit.paste", "params": {"glyph": "e", "layer": "m01", "text": text}}]);
    s.execute("command.batch", &json!({"steps": steps, "matchAdded": {"glyphs": ["e"], "layer": "m01"}})).unwrap();
    assert_eq!(hang(&s, "e", "m01"), all(0, 0, 0));
    assert_eq!(hang(&s, "e", "m02"), attached);
}

#[test]
fn a_cut_path_comes_back_with_what_hung_on_it() {
    // In both masters, however often, in one step each.
    let mut s = font();
    let sorted = |s: &Session, layer: &str| {
        let mut hints = hang(s, "n", layer);
        hints.sort();
        hints
    };
    let before = ["m01", "m02"].map(|layer| sorted(&s, layer));
    for _ in 0..2 {
        let steps = json!([{"command": "edit.cut", "params": {"glyph": "n", "layer": "m01", "shapes": [1]}}]);
        let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
        assert_eq!(["m01", "m02"].map(|layer| hang(&s, "n", layer)), [["stem 0 20"], ["stem 0 20"]]);
        paste(&mut s, "n", &reply["results"][0]["json"], json!({}));
        assert_eq!(["m01", "m02"].map(|layer| sorted(&s, layer)), before);
    }

    // A stem that also names a path that stays keeps its other end, and so does the glyph all of it on Undo.
    let mut s = font();
    s.edit("a second path", |font| {
        let mut glyph = font.glyph_mut("n")?;
        let layer = &mut glyph.layers[0];
        layer.shapes.push(rectangle(300.0, 0.0, 50.0, 500.0));
        let order = NodeOrder::of_shapes(&layer.shapes);
        let (here, there) = (Edge::Node(NodeRef::new(0, 2)), Edge::Node(NodeRef::new(1, 0)));
        layer.info.hints.push(PsHint::stem(true, here, there).to_hint(Family::Glyphs, &order));
        Ok(())
    })
    .unwrap();
    let whole = glyph(&s, "n");
    s.execute("edit.cut", &json!({"glyph": "n", "layer": "m01", "shapes": [1]})).unwrap();
    assert_eq!(hang(&s, "n", "m01"), ["stem 0 20", "stem 500 0.0"]);
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(glyph(&s, "n") == whole, "one step");

    // In a font without a name, on one layer.
    let mut s = font();
    s.edit("no name", |font| {
        font.family_name.clear();
        Ok(())
    })
    .unwrap();
    let mut before = hang(&s, "n", "m01");
    let text = s.execute("edit.cut", &json!({"glyph": "n", "layer": "m01", "shapes": [1]})).unwrap()["json"].clone();
    assert_eq!(hang(&s, "n", "m01"), ["stem 0 20"]);
    s.execute("edit.paste", &json!({"glyph": "n", "layer": "m01", "text": text})).unwrap();
    let mut after = hang(&s, "n", "m01");
    before.sort();
    after.sort();
    assert_eq!(after, before);
}

#[test]
fn a_piece_and_a_duplicate_have_what_hangs_on_their_nodes() {
    // Three nodes in a row: not the cap, which sits on the segment after them, and not the instructions on the fourth.
    let mut s = font();
    let text = copy(&mut s, json!({"points": [[1, 0], [1, 1], [1, 2]]}));
    paste(&mut s, "e", &text, json!({}));
    assert_eq!(hang(&s, "e", "m01"), ["corner 0.1", "stem 0.0 0.1", "stem 0.1 100", "delta 0.2"]);

    // The number of a stem that has one end on a node moves with the copy.
    let mut s = font();
    let before = hang(&s, "n", "m01");
    s.execute("selection.move", &json!({"glyph": "n", "layer": "m01", "shapes": [1], "dx": 500, "dy": 50, "duplicate": true})).unwrap();
    let mut copied = all(0, 2, 1);
    copied[3] = "stem 1.1 150".into();
    assert_eq!(hang(&s, "n", "m01"), [before, copied].concat());
}

/// A path that is turned round to be a hole: node 0 stays the first, and node 3 comes after it.
#[test]
fn a_hole_keeps_each_where_it_was() {
    let mut s = font();
    let text = both(&mut s);
    paste(&mut s, "w", &text, json!({"holes": true}));
    let turned = ["corner 1.2", "cap 1.0", "stem 1.0 1.3", "stem 1.3 100", "snap 2 1.1", "snap 0 1.1", "delta 1.2"];
    assert_eq!(hang(&s, "w", "m01"), turned);
    assert_eq!(hang(&s, "w", "m02")[0], "corner 1.1");
}

/// A glyph copied whole says too what its zones are called.
#[test]
fn a_glyph_copied_whole_pastes_with_what_hangs_on_its_paths() {
    let mut s = font();
    let text = s.execute("edit.copy", &json!({"glyphs": ["n"], "shown": {"layer": "m01"}})).unwrap()["json"].clone();
    assert_eq!(paste(&mut s, "e", &text, json!({"intoGlyph": true})), Vec::<String>::new());
    assert_eq!((hang(&s, "e", "m01"), hang(&s, "e", "m02")), (all(0, 1, 0), all(1, 1, 0)));
}

#[test]
fn another_font_gets_what_it_can_use_and_says_the_rest() {
    let mut from = font();
    let text = both(&mut from);
    let mut s = font();
    s.execute("glyph.removeGlyph", &json!({"glyphs": ["_corner.a", "_cap.a"], "components": "remove"})).unwrap();
    s.edit("another font", |font| {
        (font.family_name, font.units_per_em) = ("Other".into(), 2000);
        let zones = openstep::parse_value("({name = baseline; position = 0; size = -20;}, {name = xHeight; position = 1000; size = 20;})").unwrap();
        Arc::make_mut(&mut font.masters)[0].params.set("TTFZones", zones);
        Ok(())
    })
    .unwrap();
    let warnings = paste(&mut s, "e", &text, json!({}));
    assert_eq!(hang(&s, "e", "m01"), ["stem 0.0 0.1", "stem 0.1 200", "snap 1 0.3", "snap auto 0.3"]);
    assert_eq!(warnings.len(), 3, "each is said once for both masters: {warnings:?}");
    for (warning, says) in warnings.iter().zip(["_cap.a, _corner.a", "zone or stem", "Delta"]) {
        assert!(warning.contains(says), "{warning}");
    }

    // A corner in its own glyph.
    let warnings = paste(&mut from, "_corner.a", &text, json!({}));
    assert_eq!(hang(&from, "_corner.a", "m01"), all(0, 1, 1)[1..]);
    assert!(matches!(warnings.as_slice(), [one] if one.contains("this glyph itself")), "{warnings:?}");
}
