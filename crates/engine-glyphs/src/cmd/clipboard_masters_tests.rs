//! Cut, Copy and Paste for all masters over the states a glyph and a font can be in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::HashSet;
use std::sync::Arc;

use glyphcraft_model::{
    Alignment, Anchor, Axis, AxisRule, Background, Component, Glyph, Guide, Layer, Node, NodeId, NodeKind, Path, PerAxis, Shape, ShapeId,
};
use serde_json::{Value, json};

use super::super::node::differs;
use super::{MAX_OTHER_PARTS, Open};
use crate::cmd::clipboard::pastes_into_others;
use glyphcraft_engine::Session;

fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Shape {
    let corners = [(x, y), (x + width, y), (x + width, y + height), (x, y + height)];
    Shape::Path(Path::new(true, corners.into_iter().map(|(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// The layer of the `nth` master in a glyph whose drawing stands `by` further right: two paths, a component and two anchors, at
/// other places in each master.
fn drawing(nth: usize, by: f64) -> Layer {
    let more = 10.0 * nth as f64;
    let mut layer = Layer::new(format!("m{:02}", nth + 1), 900.0 + more);
    let mut component = Component::new("o", 700.0 + by + more, 3.0 * more);
    component.info.alignment = Alignment::Disabled;
    layer.shapes = vec![
        rectangle(50.0 + by + more, 0.0, 100.0 + more, 500.0),
        rectangle(300.0 + by + more, -50.0, 200.0 + more, 200.0 + more),
        Shape::Component(component),
    ];
    layer.anchors = vec![Anchor::new("top", 100.0 + by + more, 700.0 + more), Anchor::new("bottom", 100.0 + by + more, -more)];
    layer
}

/// A font with a master at each place of `at` on a weight axis. n and w have the same shapes at other places, o a rectangle and e
/// nothing.
fn font(at: &[f64]) -> Session {
    let mut s = Session::with_document();
    s.edit("masters", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let first = font.default_master()?.clone();
        let master = |(nth, at): (usize, &f64)| {
            let mut master = first.clone();
            (master.id, master.name, master.location) = (format!("m{:02}", nth + 1), format!("Master {}", nth + 1), PerAxis::as_read(vec![*at]));
            master
        };
        *Arc::make_mut(&mut font.masters) = at.iter().enumerate().map(master).collect();
        for name in ["o", "n", "w", "e"] {
            if font.glyph(name).is_none() {
                font.add_glyph(name, Vec::new(), 600.0)?;
            }
            let layer = |nth: usize| match name {
                "n" => drawing(nth, 0.0),
                "w" => drawing(nth, 1000.0),
                "o" => Layer { shapes: vec![rectangle(0.0, 0.0, 80.0 + nth as f64, 500.0)], ..Layer::new(format!("m{:02}", nth + 1), 300.0) },
                _ => Layer::new(format!("m{:02}", nth + 1), 600.0),
            };
            font.glyph_mut(name)?.layers = (0..at.len()).map(layer).collect();
        }
        Ok(())
    })
    .unwrap();
    s
}

const PLACES: [f64; 3] = [100.0, 200.0, 300.0];

fn glyph(s: &Session, name: &str) -> Arc<Glyph> {
    Arc::clone(s.font().unwrap().glyph(name).unwrap())
}

/// Each shape of a layer and each node in it has an id that no other has there.
fn has_own_ids(layer: &Layer) -> bool {
    let shapes: HashSet<ShapeId> = layer.shapes.iter().map(Shape::id).filter(|id| !id.is_none()).collect();
    let paths = layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None });
    let all: Vec<NodeId> = paths.flat_map(|path| path.nodes.iter().map(|node| node.id)).collect();
    let nodes: HashSet<NodeId> = all.iter().copied().filter(|id| !id.is_none()).collect();
    (shapes.len(), nodes.len()) == (layer.shapes.len(), all.len())
}

/// What stands on each layer, whatever its order and its ids: what is pasted is something new.
fn drawn(glyph: &Glyph) -> Vec<(String, Vec<String>)> {
    let on = |layer: &Layer| {
        assert!(has_own_ids(layer), "{layer:?}");
        let mut layer = layer.clone();
        layer.forget_ids();
        let mut parts: Vec<String> = layer.shapes.iter().map(|shape| format!("{shape:?}")).collect();
        parts.extend(layer.anchors.iter().map(|anchor| format!("{anchor:?}")));
        parts.sort();
        (layer.id.clone(), parts)
    };
    glyph.layers.iter().map(on).collect()
}

/// The nodes of the path at `shape` of each layer.
fn nodes(glyph: &Glyph, shape: usize) -> Vec<Vec<(f64, f64)>> {
    assert!(glyph.layers.iter().all(has_own_ids), "{glyph:?}");
    let of = |layer: &Layer| match layer.shapes.get(shape) {
        Some(Shape::Path(path)) => path.nodes.iter().map(|n| (n.x, n.y)).collect(),
        _ => Vec::new(),
    };
    glyph.layers.iter().map(of).collect()
}

fn alike(glyph: &Glyph) -> bool {
    glyph.layers.iter().all(|layer| differs(layer, &glyph.layers[0], true).is_none())
}

fn on(glyph: &str, layer: &str, more: &Value) -> Value {
    let mut params = json!({"glyph": glyph, "layer": layer});
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    params
}

/// Runs one step for all masters. Gives its own result, the layers that changed with it, and those that were skipped with the
/// reason.
fn every(s: &mut Session, id: &str, params: Value) -> (Value, Vec<String>, Vec<(String, String)>) {
    let reply = s.execute("command.batch", &json!({"label": "Test", "steps": [{"command": id, "params": params}], "everyMaster": true})).unwrap();
    let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().to_string();
    let matched = reply["matched"].as_array().unwrap().iter().map(|entry| text(entry, "layer")).collect();
    let skipped = reply["skipped"].as_array().unwrap().iter().map(|entry| (text(entry, "layer"), text(entry, "why"))).collect();
    (reply["results"][0].clone(), matched, skipped)
}

fn copy(s: &mut Session, params: Value) -> Value {
    s.execute("edit.copy", &on("n", "m01", &params)).unwrap()["json"].clone()
}

/// The second path of n, copied from every master.
fn second(s: &mut Session) -> Value {
    copy(s, json!({"shapes": [1], "everyMaster": true}))
}

#[test]
fn cut_then_paste_gives_every_master_its_own_back() {
    let cases = [
        json!({"shapes": [1]}),
        json!({"points": [[1, 0], [1, 1], [1, 2], [1, 3]]}),
        json!({"shapes": [2]}),
        json!({"anchors": ["top"]}),
        json!({"shapes": [0, 2], "anchors": ["top", "bottom"]}),
    ];
    for parts in &cases {
        for hand in ["m01", "m02"] {
            let mut s = font(&PLACES);
            let before = glyph(&s, "n");
            let others: Vec<&str> = ["m01", "m02", "m03"].into_iter().filter(|id| *id != hand).collect();
            let (cut, matched, skipped) = every(&mut s, "edit.cut", on("n", hand, parts));
            assert_eq!((matched, skipped), (others.iter().map(|id| id.to_string()).collect(), vec![]), "{parts} at {hand}");
            let less = glyph(&s, "n");
            assert!(drawn(&less).iter().zip(drawn(&before)).all(|(now, was)| now.1.len() < was.1.len()), "{parts} at {hand}");
            assert!(alike(&less));

            // Pasted where it was cut, and in another master of the glyph.
            for at in ["m01", "m03"] {
                let (_, matched, skipped) = every(&mut s, "edit.paste", on("n", at, &json!({"text": cut["json"], "holes": true})));
                assert_eq!((matched.len(), skipped), (2, vec![]), "{parts} at {hand}, pasted at {at}");
                let after = glyph(&s, "n");
                assert_eq!(drawn(&after), drawn(&before), "{parts} at {hand}, pasted at {at}");
                assert!(alike(&after));
                s.execute("edit.undo", &json!({})).unwrap();
                assert!(*glyph(&s, "n") == *less, "one undo takes the paste back");
            }
            s.execute("edit.undo", &json!({})).unwrap();
            assert!(*glyph(&s, "n") == *before, "one undo takes the cut back");
            s.execute("edit.redo", &json!({})).unwrap();
            s.execute("edit.redo", &json!({})).unwrap();
            assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));
        }
    }
}

/// Some nodes come back as an open path, in each master where its own nodes were.
#[test]
fn some_nodes_come_back_as_a_path_of_each_master() {
    let mut s = font(&PLACES);
    let before = nodes(&glyph(&s, "n"), 1);
    let (cut, ..) = every(&mut s, "edit.cut", on("n", "m01", &json!({"points": [[1, 0], [1, 1]]})));
    assert!(alike(&glyph(&s, "n")));
    every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"]})));
    let after = glyph(&s, "n");
    assert!(alike(&after));
    let ends: Vec<Vec<(f64, f64)>> = before.iter().map(|nodes| nodes[..2].to_vec()).collect();
    assert_eq!(nodes(&after, 3), ends);
}

/// A paste in another glyph and in another font: moved, scaled and turned alike, as often as one likes, whatever became of what
/// was copied.
#[test]
fn a_paste_elsewhere_gives_each_master_its_own() {
    let mut s = font(&PLACES);
    let own = nodes(&glyph(&s, "n"), 1);
    let text = second(&mut s);
    s.execute("glyph.removeGlyph", &json!({"glyphs": ["n"]})).unwrap();
    for nth in 0..2 {
        let (_, matched, _) = every(&mut s, "edit.paste", on("w", "m02", &json!({"json": text})));
        assert_eq!(matched, ["m01", "m03"]);
        assert_eq!(nodes(&glyph(&s, "w"), 3 + nth), own);
    }
    every(&mut s, "edit.paste", on("w", "m01", &json!({"json": text, "at": [0, 0]})));
    let moved =
        |by: (f64, f64)| -> Vec<Vec<(f64, f64)>> { own.iter().map(|list| list.iter().map(|(x, y)| (x + by.0, y + by.1)).collect()).collect() };
    assert_eq!(nodes(&glyph(&s, "w"), 5), moved((-300.0, 50.0)), "each as far as the one in hand");

    // An empty glyph, also one that has no layer for two of the masters.
    s.edit("one layer", |font| {
        font.glyph_mut("e")?.layers.truncate(1);
        Ok(())
    })
    .unwrap();
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("e", "m01", &json!({"json": text})));
    assert_eq!((matched.len(), skipped), (2, vec![]));
    let made = glyph(&s, "e");
    let at = |id: &str| made.layers.iter().position(|layer| layer.id == id).unwrap();
    assert_eq!(["m01", "m02", "m03"].map(|id| nodes(&made, 0)[at(id)].clone()).to_vec(), own);

    let mut large = font(&PLACES);
    large
        .edit("em", |font| {
            font.units_per_em = 2000;
            Ok(())
        })
        .unwrap();
    every(&mut large, "edit.paste", on("e", "m01", &json!({"json": text})));
    let twice: Vec<Vec<(f64, f64)>> = own.iter().map(|list| list.iter().map(|(x, y)| (x * 2.0, y * 2.0)).collect()).collect();
    assert_eq!(nodes(&glyph(&large, "e"), 0), twice);

    // Inside a path that runs the same way it is turned to be a hole, in every master.
    large
        .edit("a field", |font| {
            font.glyph_mut("e")?.layers.iter_mut().for_each(|l| l.shapes = vec![rectangle(-900.0, -900.0, 9000.0, 9000.0)]);
            Ok(())
        })
        .unwrap();
    every(&mut large, "edit.paste", on("e", "m01", &json!({"json": text, "holes": true})));
    let holed = glyph(&large, "e");
    assert!(alike(&holed));
    let area = |list: &[(f64, f64)]| -> f64 { list.iter().zip(list.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum() };
    assert!(nodes(&holed, 0).iter().zip(&nodes(&holed, 1)).all(|(field, hole)| area(field) * area(hole) < 0.0));
}

/// What is not for these masters, or holds nothing for the others, goes into the one in hand alone, and what can't be read changes
/// nothing.
#[test]
fn a_paste_of_anything_else_stays_in_the_master_in_hand() {
    let mut s = font(&PLACES);
    let text = second(&mut s);
    let own = nodes(&glyph(&s, "n"), 1);
    let edited = |change: fn(&mut Value)| {
        let mut value: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
        change(&mut value);
        json!(value.to_string())
    };
    let one = copy(&mut s, json!({"shapes": [1]}));
    let unmatched = {
        let mut s = font(&PLACES);
        s.edit("apart", |font| {
            font.glyph_mut("n")?.layers.iter_mut().skip(1).for_each(|l| l.shapes.truncate(2));
            Ok(())
        })
        .unwrap();
        second(&mut s)
    };
    let other_axis = edited(|v| v["masters"]["axes"] = json!(["wdth"]));
    let strangers = edited(|v| {
        for layer in v["masters"]["layers"].as_array_mut().unwrap() {
            layer["shapes"] = json!([]);
        }
    });
    // The font it goes into, by the places of its masters, the text, and how many are named as left alone.
    let cases: [(&[f64], &Value, usize); 6] = [
        (&PLACES, &one, 0),
        (&PLACES, &unmatched, 2),
        (&PLACES, &other_axis, 0),
        (&PLACES, &strangers, 2),
        (&[100.0, 200.0, 900.0], &text, 0),
        (&[100.0], &text, 0),
    ];
    for (nth, (at, text, named)) in cases.into_iter().enumerate() {
        let mut s = font(at);
        let before = glyph(&s, "w");
        let (_, matched, skipped) = every(&mut s, "edit.paste", on("w", "m01", &json!({"json": text})));
        assert_eq!((matched.len(), skipped.len()), (0, named), "case {nth}");
        let after = glyph(&s, "w");
        assert_eq!(nodes(&after, 3)[0], own[0], "case {nth}");
        assert!(after.layers[1..] == before.layers[1..], "case {nth}");
    }
    // A font with some of the masters has all it needs.
    let mut s = font(&PLACES[..2]);
    every(&mut s, "edit.paste", on("w", "m01", &json!({"json": text})));
    assert_eq!(nodes(&glyph(&s, "w"), 3), own[..2]);
    // On a background there are no other masters.
    let mut s = font(&PLACES);
    let (_, matched, _) = every(&mut s, "edit.paste", on("w", "m01", &json!({"json": text, "side": "background"})));
    assert!(matched.is_empty() && alike(&glyph(&s, "w")));
    let behind = s.execute("edit.copy", &on("w", "m01", &json!({"side": "background", "everyMaster": true}))).unwrap();
    assert!(!behind["json"].as_str().unwrap().contains("\"masters\""));

    let bad = [
        edited(|v| v["masters"] = json!(7)),
        edited(|v| v["masters"]["layers"][0]["shapes"] = json!([{"path": {"nodes": "x"}}])),
        edited(|v| v["masters"]["layers"][0]["anchors"] = json!([{"name": "a", "x": 1e9, "y": 0}])),
        edited(|v| v["masters"]["layers"] = json!(vec![v["masters"]["layers"][0].clone(); 65])),
    ];
    for (nth, text) in bad.iter().enumerate() {
        let before = glyph(&s, "w");
        let steps = json!([{"command": "edit.paste", "params": on("w", "m01", &json!({"json": text}))}]);
        assert!(s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).is_err(), "case {nth}");
        assert!(*glyph(&s, "w") == *before, "case {nth}");
    }
}

/// A master that is built differently, or for which nothing was copied, is left alone and named; it never gets another's shape.
#[test]
fn a_master_that_can_not_take_part_is_named() {
    let mut s = font(&PLACES);
    s.edit("apart", |font| {
        font.glyph_mut("n")?.layers[1].shapes.truncate(2);
        Ok(())
    })
    .unwrap();
    let before = glyph(&s, "n");
    let (cut, matched, skipped) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [1]})));
    assert_eq!((matched, skipped), (vec!["m03".to_string()], vec![("m02".into(), "shapes".into())]));
    assert!(glyph(&s, "n").layers[1] == before.layers[1]);
    // In a glyph where all match, m02 has no shape of its own to get.
    let whole = glyph(&s, "w");
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("w", "m01", &json!({"json": cut["json"]})));
    assert_eq!((matched, skipped), (vec!["m03".to_string()], vec![("m02".into(), "nothing".into())]));
    assert!(glyph(&s, "w").layers[1] == whole.layers[1]);
    // Where it was cut the master that didn't match still doesn't, and the others are as they were.
    let (_, _, skipped) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"]})));
    assert_eq!(skipped, vec![("m02".to_string(), "shapes".to_string())]);
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));

    // An empty one is named as such.
    let mut s = font(&PLACES);
    s.edit("empty", |font| {
        font.glyph_mut("n")?.layers[1].shapes.clear();
        Ok(())
    })
    .unwrap();
    let (_, matched, skipped) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [1]})));
    assert_eq!((matched, skipped), (vec!["m03".to_string()], vec![("m02".into(), "empty".into())]));

    // An anchor that a master lacks is lacking there afterwards too.
    let mut s = font(&PLACES);
    s.edit("no anchor", |font| {
        font.glyph_mut("n")?.layers[1].anchors.clear();
        Ok(())
    })
    .unwrap();
    let before = glyph(&s, "n");
    let (cut, _, skipped) = every(&mut s, "edit.cut", on("n", "m01", &json!({"anchors": ["top"]})));
    assert!(skipped.is_empty(), "{skipped:?}");
    every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"]})));
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));
}

/// Cutting all there is empties the layer in hand only. Pasted there it matches again, and another glyph gets it in every master.
#[test]
fn cutting_all_there_is_empties_one_master() {
    for parts in [json!({}), json!({"shapes": [0, 1, 2]})] {
        let mut s = font(&PLACES);
        let before = glyph(&s, "n");
        let (cut, matched, _) = every(&mut s, "edit.cut", on("n", "m01", &parts));
        let after = glyph(&s, "n");
        assert!(matched.is_empty() && after.layers[0].shapes.is_empty() && after.layers[1..] == before.layers[1..]);
        let (_, matched, skipped) = every(&mut s, "edit.paste", on("e", "m01", &json!({"json": cut["json"]})));
        assert_eq!((matched.len(), skipped), (2, vec![]));
        assert_eq!(nodes(&glyph(&s, "e"), 1), nodes(&before, 1));
        let (_, matched, skipped) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"]})));
        assert_eq!((matched, skipped), (vec![], vec![]), "it matches the others again");
        assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));
    }
}

/// Layers between the masters are found by where they stand, alternates by their range, in another glyph too.
#[test]
fn layers_between_and_alternates_are_found_by_their_place() {
    let mut s = font(&PLACES);
    let add = |s: &mut Session, name: &str, id: &str, (nth, by): (usize, f64), at: Option<f64>| {
        let mut layer = drawing(nth, by);
        layer.id = id.into();
        match at {
            Some(at) => layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(at)]),
            None => layer.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(150.0), max: None }]),
        }
        s.edit("layer", |font| {
            font.glyph_mut(name)?.layers.push(layer);
            Ok(())
        })
        .unwrap();
    };
    add(&mut s, "n", "between", (0, 5.0), Some(150.0));
    add(&mut s, "w", "same place", (0, 1005.0), Some(150.0));
    add(&mut s, "w", "other place", (0, 1007.0), Some(250.0));
    for (id, nth) in [("light range", 0), ("bold range", 1)] {
        add(&mut s, "n", id, (nth, 40.0), None);
        add(&mut s, "w", &format!("w {id}"), (nth, 1040.0), None);
    }
    let own = nodes(&glyph(&s, "n"), 1);
    let whole = glyph(&s, "w");
    let text = second(&mut s);
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("w", "same place", &json!({"json": text})));
    assert_eq!((matched, skipped), (["m01", "m02", "m03"].map(String::from).to_vec(), vec![("other place".into(), "nothing".into())]));
    let pasted = nodes(&glyph(&s, "w"), 3);
    assert_eq!(pasted[..4], own[..4]);
    assert!(glyph(&s, "w").layers[4..] == whole.layers[4..], "no alternate");

    let before = glyph(&s, "n");
    let (cut, matched, skipped) = every(&mut s, "edit.cut", on("n", "bold range", &json!({"shapes": [1]})));
    assert_eq!((matched, skipped), (vec!["light range".to_string()], vec![]));
    assert!(glyph(&s, "n").layers[..4] == before.layers[..4], "no master");
    let (_, matched, _) = every(&mut s, "edit.paste", on("w", "w light range", &json!({"json": cut["json"]})));
    assert_eq!(matched, ["w bold range"]);
    assert_eq!(nodes(&glyph(&s, "w"), 3)[5..], own[4..]);
}

/// What a copy can't hold of all masters is taken from the one in hand only, so that nothing is lost.
#[test]
fn a_cut_of_too_much_stays_in_the_master_in_hand() {
    let mut s = font(&PLACES);
    s.edit("many nodes", |font| {
        for (nth, layer) in font.glyph_mut("n")?.layers.iter_mut().enumerate() {
            let node = |at: usize| Node::new((at % 1000) as f64, (at / 1000 + nth) as f64, NodeKind::Line);
            layer.shapes[1] = Shape::Path(Path::new(true, (0..MAX_OTHER_PARTS / 2).map(node).collect()));
        }
        Ok(())
    })
    .unwrap();
    let before = glyph(&s, "n");
    let (cut, matched, skipped) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [1]})));
    assert_eq!((matched.len(), skipped), (0, vec![("m02".into(), "refused".into()), ("m03".into(), "refused".into())]));
    let after = glyph(&s, "n");
    assert!(after.layers[0].shapes.len() == 2 && after.layers[1..] == before.layers[1..]);
    // The copy names the masters, so a paste brings nothing of this one to the others.
    assert_eq!(held(&cut["json"]), (3, 0));
    every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"], "fillOthers": true})));
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));
}

/// How many masters a copy names, and of how many other layers it holds the parts.
fn held(text: &Value) -> (usize, usize) {
    let copy: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
    let count = |key: &str| copy["masters"][key].as_array().unwrap().len();
    (count("masters"), count("layers"))
}

/// A font may have more masters than a copy holds the parts of. They are all named, and the text can be read.
#[test]
fn a_copy_names_more_masters_than_it_holds() {
    let many: Vec<f64> = (0..70).map(f64::from).collect();
    let mut s = font(&many);
    let before = glyph(&s, "n");
    let (cut, matched, skipped) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [1]})));
    assert_eq!((held(&cut["json"]), matched.len(), skipped.len()), ((70, 0), 0, 69));
    every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"], "fillOthers": true})));
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));
}

/// A cut kept to one layer copies from the others too, and one for which there was nothing to copy gets nothing afterwards, though
/// it matches the layer in hand once that lacks the part.
#[test]
fn a_cut_from_one_layer_names_the_masters() {
    // What m02 lacks before the cut, what is cut, and of how many other layers the copy holds it.
    type Lacks = fn(&mut Layer);
    let cases: [(Lacks, Value, usize); 3] = [
        (|layer| drop(layer.shapes.remove(1)), json!({"shapes": [1]}), 1),
        (|layer| layer.shapes.clear(), json!({"shapes": [0, 1, 2]}), 1),
        (|_| {}, json!({"anchors": ["top"]}), 2),
    ];
    for (lacks, parts, count) in cases {
        let mut s = font(&PLACES);
        s.edit("lacks", |font| {
            lacks(&mut font.glyph_mut("n")?.layers[1]);
            Ok(())
        })
        .unwrap();
        let before = glyph(&s, "n");
        let mut only = parts.clone();
        only["everyMaster"] = json!(true);
        let cut = s.execute("edit.cut", &on("n", "m01", &only)).unwrap();
        assert!(glyph(&s, "n").layers[1..] == before.layers[1..], "{parts}");
        assert_eq!(held(&cut["json"]), (3, count), "{parts}");
        every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"], "fillOthers": true})));
        assert_eq!(drawn(&glyph(&s, "n")), drawn(&before), "{parts}");
    }
}

/// With `fillOthers` a layer for which the copy has nothing gets the same as the one in hand, in another glyph than the copied one and
/// when it matched the one in hand before. The copy is of n, which is empty in m03.
#[test]
fn in_another_glyph_the_others_can_get_the_shape_in_hand() {
    type Prepare = fn(&mut Glyph);
    /// Glyph, preparation, a second document, `fillOthers`, and why m02 and m03 are skipped.
    type Case = (&'static str, Prepare, bool, bool, [Option<&'static str>; 2]);
    let as_it_is: Prepare = |_| {};
    let anchors_alone: Prepare = |glyph| glyph.layers.iter_mut().skip(1).for_each(|layer| layer.anchors = vec![Anchor::new("top", 1.0, 2.0)]);
    let no_layer: Prepare = |glyph| glyph.layers.truncate(2);
    let empty: Prepare = |glyph| glyph.layers.iter_mut().for_each(|layer| layer.shapes.clear());
    let in_one_only: Prepare = |glyph| glyph.layers.iter_mut().skip(1).for_each(|layer| layer.shapes.clear());
    // The glyph, what is done to it, whether it is in another document, `fillOthers`, and why m02 and m03 are left alone.
    let cases: [Case; 11] = [
        ("e", as_it_is, false, true, [None, None]),
        ("e", as_it_is, false, false, [None, Some("nothing")]),
        ("e", anchors_alone, false, true, [None, None]),
        ("e", no_layer, false, true, [None, None]),
        ("e", no_layer, false, false, [None, Some("nothing")]),
        ("w", as_it_is, false, true, [None, None]),
        ("w", in_one_only, false, true, [Some("empty"), Some("empty")]),
        ("n", empty, false, true, [None, Some("nothing")]),
        ("n", empty, true, true, [None, None]),
        ("n", empty, true, false, [None, Some("nothing")]),
        ("n", as_it_is, false, true, [None, Some("empty")]),
    ];
    for (nth, (name, prepare, elsewhere, fill, why)) in cases.into_iter().enumerate() {
        let mut s = font(&PLACES);
        s.edit("empty", |font| {
            font.glyph_mut("n")?.layers[2].shapes.clear();
            Ok(())
        })
        .unwrap();
        let own = nodes(&glyph(&s, "n"), 1);
        let text = second(&mut s);
        if elsewhere {
            let again = s.font().unwrap().clone();
            s.add_document(again, None).unwrap();
        }
        s.edit("prepare", |font| {
            prepare(&mut *font.glyph_mut(name)?);
            Ok(())
        })
        .unwrap();
        let before = glyph(&s, name);
        let steps = json!([{"command": "edit.paste", "params": on(name, "m01", &json!({"json": text, "fillOthers": fill}))}]);
        let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
        let after = glyph(&s, name);
        let last = |id: &str| after.layers.iter().find(|layer| layer.id == id).and_then(|layer| layer.shapes.last().cloned());
        let shape = |nodes: &[(f64, f64)]| Some(Shape::Path(Path::new(true, nodes.iter().map(|(x, y)| Node::new(*x, *y, NodeKind::Line)).collect())));
        assert_eq!(last("m01"), shape(&own[0]), "case {nth}");
        for (id, why, gets) in [("m02", why[0], &own[1]), ("m03", why[1], &own[0])] {
            let left = reply["skipped"].as_array().unwrap().iter().find(|entry| entry["layer"] == id);
            assert_eq!(left.and_then(|entry| entry["why"].as_str()), why, "case {nth}, {id}: {reply}");
            if why.is_none() {
                assert_eq!(last(id), shape(gets), "case {nth}, {id}");
            } else {
                let there = |glyph: &Glyph| glyph.layers.iter().find(|layer| layer.id == id).cloned();
                assert!(there(&after) == there(&before), "case {nth}, {id}");
                assert_eq!(left.unwrap()["name"], format!("Master {}", id.get(2..).unwrap()), "case {nth}");
            }
        }
        let filled = reply["results"][0]["matched"].as_array().unwrap().iter().filter(|entry| entry["filled"] == true);
        let filled: Vec<&Value> = filled.map(|entry| &entry["layer"]).collect();
        assert_eq!(filled, if why[1].is_none() { vec!["m03"] } else { vec![] }, "case {nth}");
    }

    // A copy that doesn't name its glyph.
    let mut s = font(&PLACES);
    s.edit("empty", |font| {
        font.glyph_mut("n")?.layers[2].shapes.clear();
        Ok(())
    })
    .unwrap();
    let mut copy: Value = serde_json::from_str(second(&mut s).as_str().unwrap()).unwrap();
    copy["masters"].as_object_mut().unwrap().remove("glyph");
    let (_, _, skipped) = every(&mut s, "edit.paste", on("e", "m01", &json!({"json": copy.to_string(), "fillOthers": true})));
    assert_eq!(skipped, vec![("m03".to_string(), "nothing".to_string())]);
}

/// An anchor copied alone, which one master lacks: it stays lacking in the same glyph, and is filled in another.
#[test]
fn an_anchor_that_a_master_lacked_is_filled_in_another_glyph() {
    let mut s = font(&PLACES);
    s.edit("no anchor", |font| {
        font.glyph_mut("n")?.layers[1].anchors.clear();
        Ok(())
    })
    .unwrap();
    let before = glyph(&s, "n");
    let text = copy(&mut s, json!({"anchors": ["top"], "everyMaster": true}));
    every(&mut s, "edit.paste", on("n", "m01", &json!({"json": text, "fillOthers": true})));
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));
    every(&mut s, "edit.paste", on("e", "m01", &json!({"json": text, "fillOthers": true})));
    let after = glyph(&s, "e");
    let top = |glyph: &Glyph, layer: usize| glyph.layers[layer].anchors.iter().map(|a| (a.x, a.y)).collect::<Vec<_>>();
    let was = |layer: usize| vec![(before.layers[layer].anchors[0].x, before.layers[layer].anchors[0].y)];
    assert_eq!([0, 1, 2].map(|layer| top(&after, layer)), [was(0), was(0), was(2)]);
}

/// A master in which the shapes would lie out of range is left alone and named, and the others get theirs.
#[test]
fn a_master_out_of_range_holds_back_no_other() {
    let mut s = font(&PLACES);
    s.edit("far", |font| {
        font.glyph_mut("n")?.layers[2].shapes[1] = rectangle(999_000.0, 0.0, 100.0, 100.0);
        Ok(())
    })
    .unwrap();
    let text = second(&mut s);
    let before = glyph(&s, "w");
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("w", "m01", &json!({"json": text, "at": [2000, 0]})));
    assert_eq!((matched, skipped), (vec!["m02".to_string()], vec![("m03".to_string(), "refused".to_string())]));
    let after = glyph(&s, "w");
    assert_eq!(nodes(&after, 3).iter().map(Vec::len).collect::<Vec<_>>(), [4, 4, 0]);
    assert!(after.layers[2] == before.layers[2]);
}

/// Without `everyMaster` the commands do what their parameters say, on the one layer.
#[test]
fn one_layer_without_the_batch() {
    let mut s = font(&PLACES);
    let plain: Value = serde_json::from_str(copy(&mut s, json!({"shapes": [1]})).as_str().unwrap()).unwrap();
    assert!(plain.get("masters").is_none());
    let text = second(&mut s);
    let before = glyph(&s, "n");
    s.execute("edit.cut", &on("n", "m02", &json!({"shapes": [1], "everyMaster": true}))).unwrap();
    s.execute("edit.paste", &on("n", "m02", &json!({"json": text}))).unwrap();
    let after = glyph(&s, "n");
    assert!(after.layers[0] == before.layers[0] && after.layers[2] == before.layers[2]);
    assert_eq!(nodes(&after, 2)[1], nodes(&before, 1)[0], "the shape as it was copied");
}

/// Whether the layer in hand gets something says nothing of the others: each gets its own back.
#[test]
fn an_anchor_comes_back_where_it_was() {
    let mut s = font(&PLACES);
    s.edit("no anchor", |font| {
        font.glyph_mut("n")?.layers[1].anchors.retain(|a| a.name != "top");
        Ok(())
    })
    .unwrap();
    let before = glyph(&s, "n");
    let (cut, ..) = every(&mut s, "edit.cut", on("n", "m01", &json!({"anchors": ["top"]})));
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("n", "m02", &json!({"json": cut["json"]})));
    assert_eq!((matched, skipped), (vec!["m01".to_string(), "m03".to_string()], vec![]), "pasted in the master that lacked it");
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));

    let mut s = font(&PLACES);
    let before = glyph(&s, "n");
    let text = copy(&mut s, json!({"anchors": ["top"], "everyMaster": true}));
    s.edit("lost in one", |font| {
        font.glyph_mut("n")?.layers[1].anchors.retain(|a| a.name != "top");
        Ok(())
    })
    .unwrap();
    let (_, matched, _) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": text})));
    assert_eq!(matched, ["m02"], "the one in hand has it already");
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));
    let (_, matched, _) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": text})));
    assert!(matched.is_empty(), "nothing is left to do");

    s.edit("locked", |font| {
        font.glyph_mut("n")?.info.locked = true;
        Ok(())
    })
    .unwrap();
    let steps = json!([{"command": "edit.paste", "params": on("n", "m01", &json!({"json": text}))}]);
    assert!(s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).is_err());
}

/// Without `fillOthers` no master gets the shape of another: one that was empty stays so and is named, and the one in hand gets its
/// own when the copy has it, whatever the others get.
#[test]
fn no_master_gets_the_shape_of_another() {
    let mut s = font(&PLACES);
    s.edit("empty", |font| {
        font.glyph_mut("n")?.layers[2].shapes.clear();
        Ok(())
    })
    .unwrap();
    let before = glyph(&s, "n");
    let (cut, ..) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [0, 1, 2]})));
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"]})));
    assert_eq!((matched, skipped), (vec![], vec![("m03".to_string(), "nothing".to_string())]));
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));

    // The copy knows m01 and m02. In w only m02 and m03 match.
    let own = nodes(&before, 1);
    let text = second(&mut s);
    s.edit("apart", |font| {
        font.glyph_mut("w")?.layers[0].shapes.truncate(2);
        Ok(())
    })
    .unwrap();
    let whole = glyph(&s, "w");
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("w", "m02", &json!({"json": text})));
    assert_eq!((matched.len(), skipped.len()), (0, 2));
    let after = glyph(&s, "w");
    assert_eq!(nodes(&after, 3)[1], own[1], "its own, not the copied one");
    assert!(after.layers[0] == whole.layers[0] && after.layers[2] == whole.layers[2]);
}

/// The layer in hand gets the copied shape when the copy has none of its own for it, and the others theirs.
#[test]
fn a_layer_the_copy_does_not_know_stays_in_step() {
    let mut s = font(&PLACES);
    let mut between = drawing(0, 1005.0);
    between.id = "between".into();
    between.info.attrs.coordinates = PerAxis::as_read(vec![Some(150.0)]);
    s.edit("between", |font| {
        font.glyph_mut("w")?.layers.push(between);
        Ok(())
    })
    .unwrap();
    let own = nodes(&glyph(&s, "n"), 1);
    let text = second(&mut s);
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("w", "between", &json!({"json": text})));
    assert_eq!((matched.len(), skipped), (3, vec![]));
    let after = glyph(&s, "w");
    assert!(alike(&after));
    assert_eq!(nodes(&after, 3)[..3], own[..]);
    assert_eq!(nodes(&after, 3)[3], own[0], "as it was copied");
}

/// A shape that a scaling would push out of range is left out with that reason. In the layer in hand it refuses the paste, which
/// would give that layer the shape of another.
#[test]
fn what_can_not_be_scaled_is_named_so() {
    let mut s = font(&PLACES);
    s.edit("far", |font| {
        font.glyph_mut("n")?.layers[1].shapes[1] = rectangle(30000.0, 0.0, 100.0, 100.0);
        Ok(())
    })
    .unwrap();
    let text = second(&mut s);
    let mut large = font(&PLACES);
    large
        .edit("em", |font| {
            font.units_per_em = 2000;
            Ok(())
        })
        .unwrap();
    let batch = |layer: &str| json!({"steps": [{"command": "edit.paste", "params": on("w", layer, &json!({"json": text}))}], "everyMaster": true});
    let before = glyph(&large, "w");
    assert!(large.execute("command.batch", &batch("m02")).is_err());
    assert!(*glyph(&large, "w") == *before);
    let reply = large.execute("command.batch", &batch("m01")).unwrap();
    assert_eq!(reply["skipped"][0]["layer"], "m02");
    assert_eq!(reply["matched"].as_array().unwrap().len(), 1);
    assert!(reply["skipped"][0]["reason"].as_str().unwrap().contains("scal"), "{reply}");
}

/// What goes back unmoved keeps its coordinates beside the grid. What is moved, or comes from outside, stands on it.
#[test]
fn an_own_shape_is_not_rounded() {
    let half = || {
        let mut s = font(&PLACES);
        s.edit("beside the grid", |font| {
            for (nth, layer) in font.glyph_mut("n")?.layers.iter_mut().enumerate() {
                layer.shapes[1] = rectangle(100.5 + 10.0 * nth as f64, 0.25, 50.0, 50.0);
                layer.anchors[0].x += 0.5;
            }
            Ok(())
        })
        .unwrap();
        s
    };
    let on_grid = |nodes: &[(f64, f64)]| nodes.len() == 4 && nodes.iter().all(|(x, y)| x.fract() == 0.0 && y.fract() == 0.0);
    for at in ["m01", "m02"] {
        let mut s = half();
        let before = glyph(&s, "n");
        let (cut, ..) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [1], "anchors": ["top"]})));
        every(&mut s, "edit.paste", on("n", at, &json!({"json": cut["json"]})));
        assert_eq!(drawn(&glyph(&s, "n")), drawn(&before), "pasted at {at}");
        every(&mut s, "edit.paste", on("n", at, &json!({"json": cut["json"], "at": [7, 7]})));
        let moved = nodes(&glyph(&s, "n"), 3);
        assert!(moved.iter().all(|nodes| on_grid(nodes)), "{moved:?}");
    }
    let mut s = half();
    let text = second(&mut s);
    s.execute("edit.paste", &on("w", "m01", &json!({"json": text}))).unwrap();
    assert!(on_grid(&nodes(&glyph(&s, "w"), 3)[0]));
}

/// `others` of selection.move: each layer moves what its own list names.
#[test]
fn a_move_takes_other_things_along_on_other_layers() {
    let mut s = font(&PLACES);
    let before = glyph(&s, "n");
    let params =
        |others: &Value| on("n", "m01", &json!({"shapes": [1], "anchors": ["top"], "dx": 10, "dy": 0, "matchLayers": false, "others": others}));
    s.execute("selection.move", &params(&json!([{"layer": "m02", "shapes": [0]}]))).unwrap();
    let after = glyph(&s, "n");
    let by = |shape: usize, layer: usize| nodes(&after, shape)[layer][0].0 - nodes(&before, shape)[layer][0].0;
    assert_eq!([by(0, 0), by(1, 0), by(0, 1), by(1, 1)], [0.0, 10.0, 10.0, 0.0]);
    assert!(after.layers[0].anchors[0].x > before.layers[0].anchors[0].x && after.layers[1].anchors == before.layers[1].anchors);
    assert!(after.layers[2] == before.layers[2]);
    for bad in [json!([{"shapes": [0]}]), json!([{"layer": "m01", "shapes": [0]}]), json!([{"layer": "m02", "shapes": [9]}]), json!([7])] {
        assert!(s.execute("selection.move", &params(&bad)).is_err(), "{bad}");
        assert!(*glyph(&s, "n") == *after, "{bad}");
    }
}

/// No layer moves twice, however it is named, and what is on a background can't be named.
#[test]
fn a_move_with_others_moves_each_layer_once() {
    let none = json!([]);
    let on_first = json!([{"layer": "m01", "shapes": [0]}]);
    let on_second = json!([{"layer": "m02", "shapes": [0]}]);
    let twice = json!([{"layer": "m02", "shapes": [0]}, {"layer": "m02", "shapes": [1]}]);
    let of_a_side = json!([{"layer": "m02", "side": "foreground", "shapes": [0]}]);
    // The layer in hand, `matchLayers`, `others`, and whether it is done.
    let cases = [
        (Value::Null, Value::Null, &on_second, true),
        (json!("m01"), json!(false), &on_second, true),
        (json!("m01"), json!(true), &none, true),
        (Value::Null, Value::Null, &on_first, false),
        (json!("m02"), Value::Null, &on_second, false),
        (json!("m01"), json!(true), &on_second, false),
        (json!("m01"), json!(["m02"]), &on_second, false),
        (json!("m01"), json!("together"), &on_second, false),
        (json!("m01"), Value::Null, &twice, false),
        (json!("m01"), Value::Null, &of_a_side, false),
    ];
    for (layer, matching, others, done) in cases {
        let mut s = font(&PLACES);
        let before = glyph(&s, "n");
        let params = json!({"glyph": "n", "layer": layer, "shapes": [1], "dx": 10, "dy": 0, "matchLayers": matching, "others": others});
        assert_eq!(s.execute("selection.move", &params).is_ok(), done, "{params}");
        assert_eq!(*glyph(&s, "n") != *before, done, "{params}");
    }
}

/// [`font`] at [`PLACES`] for the copies of a whole n: it is empty in m03, has a kerning group, and on m01 a guide and a background,
/// and it has a layer between the masters and an alternate.
fn many_sided() -> Session {
    let mut s = font(&PLACES);
    s.edit("many sides", |font| {
        let mut n = font.glyph_mut("n")?;
        n.kern_groups.left = Some("n".into());
        n.layers[2].shapes.clear();
        n.layers[0].info.guides = vec![Guide { x: 20.0, angle: 90.0, ..Guide::default() }];
        n.layers[0].info.background = Some(Background { shapes: vec![rectangle(5.0, 5.0, 60.0, 60.0)], ..Background::default() });
        for (id, by) in [("between", 5.0), ("range", 40.0)] {
            let mut layer = Layer { id: id.into(), ..drawing(0, by) };
            match id {
                "between" => layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(150.0)]),
                _ => layer.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(150.0), max: None }]),
            }
            n.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    s
}

/// A glyph copied whole, in Glyphs or in Edit, pastes with `intoGlyph` as its drawing, just as a copy of the drawing that was shown
/// does which holds what all masters draw there, but the anchors that are there stay. So do the width and the kerning groups.
#[test]
fn a_glyph_copied_whole_pastes_as_its_drawing() {
    // What was shown, and the copy of the glyph that shows it.
    let shown = [
        (json!({"layer": "m01"}), json!({"shown": {"layer": "m01"}})),
        (json!({"layer": "m02"}), json!({"shown": {"layer": "m02"}})),
        (json!({"layer": "m01"}), json!({})),
        (json!({"layer": "m02"}), json!({"master": "m02"})),
        (json!({"layer": "m01", "side": "background"}), json!({"shown": {"layer": "m01", "side": "background"}})),
        (json!({"layer": "between"}), json!({"shown": {"layer": "between"}})),
        (json!({"layer": "range"}), json!({"shown": {"layer": "range"}})),
    ];
    let large = || {
        let mut s = font(&PLACES);
        s.edit("em", |font| {
            font.units_per_em = 2000;
            Ok(())
        })
        .unwrap();
        s
    };
    let mut from = many_sided();
    for (drawing, glyph_at) in shown {
        let more = |given: &Value, key: &str, value: Value| {
            let mut params = given.clone();
            params[key] = value;
            params
        };
        let drawn = more(&more(&drawing, "everyMaster", json!(true)), "glyph", json!("n"));
        let drawn = from.execute("edit.copy", &drawn).unwrap();
        let whole = from.execute("edit.copy", &more(&glyph_at, "glyphs", json!(["n"]))).unwrap();
        assert_eq!(whole["glyphs"], json!(["n"]));
        if glyph_at.get("shown").is_some() {
            assert_eq!((&whole["svg"], &whole["glif"]), (&drawn["svg"], &drawn["glif"]), "other apps get what was shown: {drawing}");
        }
        // The same font, one with masters at other places, one with a single master, and one with other units per em.
        for (nth, into) in [many_sided(), font(&[100.0, 200.0, 900.0]), font(&[100.0]), large()].into_iter().enumerate() {
            let mut into = into;
            for (name, fill) in [("e", false), ("e", true), ("w", true), ("n", true)] {
                let case = format!("{drawing} as {glyph_at} into {name} of font {nth}, fillOthers {fill}");
                let before = glyph(&into, name);
                let mut paste = |text: &Value| {
                    let params = on(name, "m01", &json!({"text": text, "fillOthers": fill, "intoGlyph": true}));
                    let got = every(&mut into, "edit.paste", params);
                    let after = glyph(&into, name);
                    into.execute("edit.undo", &json!({})).unwrap();
                    (got, after)
                };
                let (as_drawing, as_glyph) = (paste(&drawn["json"]), paste(&whole["json"]));
                let ((reply, matched, skipped), after) = as_glyph;
                let ((of_drawing, _, skipped_too), mut wanted) = as_drawing;
                for layer in &mut Arc::make_mut(&mut wanted).layers {
                    let there = before.layers.iter().find(|was| was.id == layer.id).map(|was| was.anchors.as_slice()).unwrap_or_default();
                    for anchor in &mut layer.anchors {
                        if let Some(was) = there.iter().find(|was| was.name == anchor.name) {
                            anchor.clone_from(was);
                        }
                    }
                }
                assert!(after == wanted, "{case}: {reply} and not {of_drawing}");
                assert_eq!((&reply["selection"]["shapes"], &skipped), (&of_drawing["selection"]["shapes"], &skipped_too), "{case}");
                let changed = after.layers.iter().filter(|now| !before.layers.iter().any(|was| was == *now)).map(|now| now.id.to_string());
                let mut told: Vec<String> = std::iter::once("m01".into()).chain(matched).collect();
                let mut changed: Vec<String> = changed.collect();
                told.sort();
                changed.sort();
                assert_eq!(told, changed, "{case}");
                assert!(after.layers[0] != before.layers[0], "{case}");
                assert_eq!(after.kern_groups, before.kern_groups, "{case}");
                assert!(after.layers.iter().zip(&before.layers).all(|(now, was)| now.width == was.width), "{case}");
            }
        }
    }
}

/// The anchors that a layer has stay where they are when a glyph is pasted that was copied whole, and it gets those it lacks from
/// its own master. A copy of the anchors themselves replaces them.
#[test]
fn a_glyph_copied_whole_leaves_the_anchors_that_are_there() {
    let place = |glyph: &Glyph, layer: usize, name: &str| glyph.layers[layer].anchors.iter().find(|a| a.name == name).map(|a| (a.x, a.y));
    let here = Some((1.0, 2.0));
    // w has top alone in the first master, bottom alone in the second, neither in the third.
    let into = |s: &mut Session| {
        s.edit("other anchors", |font| {
            for (nth, layer) in font.glyph_mut("w")?.layers.iter_mut().enumerate() {
                layer.anchors = ["top", "bottom"].get(nth).map(|name| Anchor::new(*name, 1.0, 2.0)).into_iter().collect();
            }
            Ok(())
        })
        .unwrap();
    };
    let whole = |s: &mut Session| s.execute("edit.copy", &json!({"glyphs": ["n"], "shown": {"layer": "m01"}})).unwrap()["json"].clone();
    let whole_into = |text: &Value| json!({"text": text, "intoGlyph": true, "fillOthers": true});

    let mut s = font(&PLACES);
    into(&mut s);
    let (n, text) = (glyph(&s, "n"), whole(&mut s));
    let (reply, ..) = every(&mut s, "edit.paste", on("w", "m01", &whole_into(&text)));
    let w = glyph(&s, "w");
    for (layer, top, bottom) in [(0, here, place(&n, 0, "bottom")), (1, place(&n, 1, "top"), here), (2, place(&n, 2, "top"), place(&n, 2, "bottom"))]
    {
        assert_eq!((place(&w, layer, "top"), place(&w, layer, "bottom")), (top, bottom), "{layer}");
        assert_eq!((w.layers[layer].shapes.len(), w.layers[layer].anchors.len()), (6, 2), "{layer}");
    }
    assert_eq!(reply["selection"]["anchors"], json!(["bottom"]));

    // The anchors themselves, copied from every master.
    let anchors = copy(&mut s, json!({"anchors": ["top"], "everyMaster": true}));
    every(&mut s, "edit.paste", on("w", "m01", &json!({"json": anchors})));
    let w = glyph(&s, "w");
    assert!((0..3).all(|layer| place(&w, layer, "top") == place(&n, layer, "top")));

    // The copy has nothing for the second master, which gets the drawing of the first, also the anchor that the first one keeps.
    let mut s = font(&PLACES);
    into(&mut s);
    s.edit("a glyph drawn in two masters", |font| {
        let layer = &mut font.glyph_mut("n")?.layers[1];
        (layer.shapes, layer.anchors) = (Vec::new(), Vec::new());
        Ok(())
    })
    .unwrap();
    let text = whole(&mut s);
    every(&mut s, "edit.paste", on("w", "m01", &whole_into(&text)));
    let w = glyph(&s, "w");
    assert_eq!((place(&w, 0, "top"), place(&w, 1, "top"), place(&w, 1, "bottom")), (here, place(&n, 0, "top"), here));

    // One master alone, and a background.
    for side in ["foreground", "background"] {
        let mut s = font(&[100.0]);
        s.edit("a background", |font| {
            let anchors = vec![Anchor::new("top", 1.0, 2.0)];
            let layer = &mut font.glyph_mut("w")?.layers[0];
            layer.anchors.clone_from(&anchors);
            layer.info.background = Some(Background { anchors, ..Background::default() });
            Ok(())
        })
        .unwrap();
        let text = whole(&mut s);
        s.execute("edit.paste", &on("w", "m01", &json!({"text": text, "intoGlyph": true, "side": side}))).unwrap();
        let w = glyph(&s, "w");
        let of_background = w.layers[0].info.background.as_ref().unwrap();
        let (pasted, other) =
            if side == "background" { (&of_background.anchors, &w.layers[0].anchors) } else { (&w.layers[0].anchors, &of_background.anchors) };
        assert_eq!((pasted.len(), other.len()), (2, 1), "{side}");
        assert_eq!((pasted[0].x, pasted[0].y), (1.0, 2.0), "{side}");
    }

    // Of a glyph with anchors alone nothing is left to paste where all of them are.
    let mut s = font(&PLACES);
    s.edit("anchors alone", |font| {
        font.glyph_mut("n")?.layers.iter_mut().for_each(|layer| layer.shapes.clear());
        Ok(())
    })
    .unwrap();
    let (text, before) = (whole(&mut s), s.font().unwrap().clone());
    let (reply, matched, _) = every(&mut s, "edit.paste", on("w", "m01", &whole_into(&text)));
    assert_eq!((&reply["pasted"], matched.len()), (&json!(0), 0));
    assert!(s.font().unwrap().same_as(&before));
    // It is no step to undo: that goes back to the one before.
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(!glyph(&s, "n").layers[0].shapes.is_empty());

    // Moved to a place, and scaled to other units per em, what is there stays too.
    let mut s = font(&PLACES);
    let (n, text) = (glyph(&s, "n"), whole(&mut s));
    into(&mut s);
    s.edit("em", |font| {
        font.units_per_em = 2000;
        Ok(())
    })
    .unwrap();
    let mut params = whole_into(&text);
    params["at"] = json!([0, 0]);
    every(&mut s, "edit.paste", on("w", "m01", &params));
    let w = glyph(&s, "w");
    assert_eq!((place(&w, 0, "top"), place(&w, 1, "bottom")), (here, here));
    // As far from the shapes as in the copy.
    let from_shape = |glyph: &Glyph, layer: usize, shape: usize, name: &str| {
        let (x, y) = place(glyph, layer, name).unwrap();
        let first = nodes(glyph, shape)[layer][0];
        (x - first.0, y - first.1)
    };
    for (layer, name) in [(0, "bottom"), (1, "top"), (2, "top"), (2, "bottom")] {
        let (dx, dy) = from_shape(&n, layer, 0, name);
        assert_eq!(from_shape(&w, layer, 3, name), (2.0 * dx, 2.0 * dy), "{layer} {name}");
    }
}

/// A kept version can be copied from and not changed; the master stays open to a paste.
#[test]
fn a_paste_into_a_kept_version_is_refused() {
    let mut s = font(&PLACES);
    let drawn = s.execute("edit.copy", &on("n", "m01", &json!({}))).unwrap()["json"].clone();
    s.edit("kept", |font| {
        let mut e = font.glyph_mut("e")?;
        let mut kept = e.layers[0].clone();
        kept.id = "kept".into();
        e.layers.push(kept);
        Ok(())
    })
    .unwrap();
    let before = Arc::clone(&s.doc().unwrap().font);
    assert!(s.execute("edit.paste", &on("e", "kept", &json!({"text": drawn}))).is_err());
    assert!(s.doc().unwrap().font.same_as(&before));
    s.execute("edit.paste", &on("e", "m01", &json!({"text": drawn}))).unwrap();
}

/// Without `intoGlyph` a copied glyph is added to the font. Text of a glyph that doesn't say where the
/// masters stand gives its drawing to the layer in hand alone.
#[test]
fn copied_glyphs_are_added_unless_they_are_for_the_glyph() {
    let mut s = font(&PLACES);
    let whole = |s: &mut Session, names: Value| s.execute("edit.copy", &json!({"glyphs": names})).unwrap()["json"].clone();
    let (one, two) = (whole(&mut s, json!(["n"])), whole(&mut s, json!(["n", "o"])));
    let before = glyph(&s, "e");
    for (text, into, added) in [(&one, false, vec!["n.001"]), (&two, false, vec!["n.001", "o.001"])] {
        let pasted = s.execute("edit.paste", &on("e", "m01", &json!({"text": text, "intoGlyph": into}))).unwrap();
        assert_eq!((&pasted["flavour"], &pasted["glyphs"]), (&json!("glyphs"), &json!(added)));
        assert!(*glyph(&s, "e") == *before);
        s.execute("edit.undo", &json!({})).unwrap();
    }
    // Several for the glyph: their shapes side by side, and no new glyph.
    let count = s.font().unwrap().glyphs.len();
    s.execute("edit.paste", &on("e", "m01", &json!({"text": two, "intoGlyph": true}))).unwrap();
    let shapes = |name: &str| glyph(&s, name).layers[0].shapes.len();
    assert_eq!(shapes("e"), before.layers[0].shapes.len() + shapes("n") + shapes("o"));
    assert_eq!(s.font().unwrap().glyphs.len(), count);
    s.execute("edit.undo", &json!({})).unwrap();

    // A drawing for two glyphs chosen in Glyphs is one step.
    let drawn = s.execute("edit.copy", &on("n", "m01", &json!({}))).unwrap()["json"].clone();
    let first = Arc::clone(&s.doc().unwrap().font);
    let question = json!({"text": drawn, "front": "fontView", "glyphs": ["e", "w"], "master": "m01"});
    let plan = s.query("edit.pasteTarget", &question).unwrap();
    s.execute(plan["command"].as_str().unwrap(), &plan["params"]).unwrap();
    assert!(["e", "w"].iter().all(|name| glyph(&s, name).layers[0] != first.glyph(name).unwrap().layers[0]));
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(s.doc().unwrap().font.same_as(&first));

    let mut old: Value = serde_json::from_str(one.as_str().unwrap()).unwrap();
    old.as_object_mut().unwrap().remove("axes");
    let (_, matched, _) = every(&mut s, "edit.paste", on("e", "m01", &json!({"text": old.to_string(), "intoGlyph": true})));
    assert!(matched.is_empty());
    let after = glyph(&s, "e");
    assert!(after.layers[0].shapes == glyph(&s, "n").layers[0].shapes && after.layers[1..] == before.layers[1..]);
}

/// An empty glyph is copied whole, with its width. Pasted as a drawing it changes nothing and says why, and so does text from outside
/// that can't be a drawing. Paste Special takes the width.
#[test]
fn an_empty_or_broken_copied_glyph_pastes_no_drawing() {
    let mut s = font(&PLACES);
    let copied = s.execute("edit.copy", &json!({"glyphs": ["e"], "shown": {"layer": "m01"}})).unwrap();
    assert!(copied.get("svg").is_none() && copied.get("glif").is_none(), "{copied}");
    let whole = s.execute("edit.copy", &json!({"glyphs": ["n"], "shown": {"layer": "m01"}})).unwrap()["json"].clone();
    let edited = |change: fn(&mut Value)| {
        let mut value: Value = serde_json::from_str(whole.as_str().unwrap()).unwrap();
        change(&mut value);
        json!(value.to_string())
    };
    let far = edited(|clip| clip["glyphs"][0]["glyph"]["layers"][0]["anchors"][0]["x"] = json!(1e9));
    let gone = edited(|clip| clip["activeLayer"] = json!("no such layer"));
    let behind = s.execute("edit.copy", &json!({"glyphs": ["n"], "shown": {"layer": "m01", "side": "background"}})).unwrap()["json"].clone();
    let long = edited(|clip| {
        clip["glyphs"][0]["glyph"]["layers"] = json!([]);
        clip["masters"][0]["name"] = json!("x".repeat(1_000_000));
    });
    // A master without a name is called as elsewhere.
    s.edit("no name", |font| {
        Arc::make_mut(&mut font.masters)[0].name.clear();
        Ok(())
    })
    .unwrap();
    let unnamed = s.execute("edit.copy", &json!({"glyphs": ["e"], "shown": {"layer": "m01"}})).unwrap()["json"].clone();
    let called = s.font().map(|font| font.master_label(&font.masters[0]).to_string()).unwrap();
    let called = format!("Nothing pasted. The copied glyph has no drawing in {called}.");
    let nowhere = "Nothing pasted. The copied glyph has no drawing on the layer it was copied from.";
    let before = s.font().unwrap().clone();
    for (text, why) in [
        (&copied["json"], "Nothing pasted. The copied glyph has no drawing in Master 1."),
        (&unnamed, called.as_str()),
        (&far, "beyond"),
        (&gone, nowhere),
        (&behind, nowhere),
        (&long, nowhere),
    ] {
        let refused = s.execute("edit.paste", &on("w", "m01", &json!({"text": text, "intoGlyph": true}))).unwrap_err().to_string();
        assert!(refused.contains(why), "{refused}");
        assert!(s.font().unwrap().same_as(&before));
    }
    // More axes than a font has are not looked at.
    let axes = edited(|clip| clip["axes"] = json!(vec!["wght"; 100_000]));
    let (_, matched, _) = every(&mut s, "edit.paste", on("w", "m01", &json!({"text": axes, "intoGlyph": true})));
    assert!(matched.is_empty());

    for (params, why) in [
        (json!({"glyphs": ["n", "o"], "shown": {"layer": "m01"}}), "a single one"),
        (json!({"glyphs": ["n"], "shown": {"layer": "m09"}}), "no layer"),
        (json!({"glyphs": ["n"], "shown": {"side": "background"}}), "must name a `layer`"),
        (json!({"glyphs": ["n"], "shown": {"layer": 1}}), "must be a string"),
        (json!({"glyphs": ["n"], "shown": {"layer": "m01", "side": "left"}}), "side"),
        (json!({"glyphs": ["n"], "shown": "m01"}), "must be an object"),
    ] {
        let refused = s.execute("edit.copy", &params).unwrap_err().to_string();
        assert!(refused.contains(why), "{refused}");
    }

    s.execute("edit.pasteSpecial", &json!({"mode": "selected", "targets": ["w"], "json": copied["json"]})).unwrap();
    let w = glyph(&s, "w");
    assert!(w.layers.iter().all(|layer| layer.shapes.is_empty() && layer.width == 600.0));
}

/// `layer` and `side` are targets of a copy of parts: beside `glyphs` they say nothing.
#[test]
fn a_copy_of_glyphs_does_not_look_at_layer_and_side() {
    let mut s = many_sided();
    let mut copy = |params: Value| s.execute("edit.copy", &params).unwrap();
    for names in [json!(["n"]), json!(["n", "o"])] {
        let plain = copy(json!({"glyphs": names}));
        for (layer, side) in [("m02", "background"), ("m09", "left")] {
            assert_eq!(copy(json!({"glyphs": names, "layer": layer, "side": side})), plain, "{names}, {layer}, {side}");
        }
    }
}

/// A glyph copied whole gives every master its own, however many there are and however much they draw.
#[test]
fn a_large_glyph_copied_whole_gives_every_master_its_own() {
    let nodes = || {
        let mut s = font(&PLACES);
        s.edit("many nodes", |font| {
            for (nth, layer) in font.glyph_mut("n")?.layers.iter_mut().enumerate() {
                let node = |at: usize| Node::new((at % 1000) as f64, (at / 1000 + nth) as f64, NodeKind::Line);
                layer.shapes[1] = Shape::Path(Path::new(true, (0..MAX_OTHER_PARTS / 2).map(node).collect()));
            }
            Ok(())
        })
        .unwrap();
        s
    };
    let masters: Vec<f64> = (0..70).map(f64::from).collect();
    for (what, mut s) in [("nodes", nodes()), ("masters", font(&masters))] {
        let text = s.execute("edit.copy", &json!({"glyphs": ["n"], "shown": {"layer": "m01"}})).unwrap()["json"].clone();
        let (n, before) = (glyph(&s, "n"), glyph(&s, "w"));
        let (_, matched, skipped) = every(&mut s, "edit.paste", on("w", "m01", &json!({"text": text, "fillOthers": true, "intoGlyph": true})));
        assert_eq!((matched.len(), skipped.len()), (n.layers.len() - 1, 0), "many {what}");
        for ((now, was), own) in glyph(&s, "w").layers.iter().zip(&before.layers).zip(&n.layers) {
            assert!(now.shapes[was.shapes.len()..] == own.shapes[..], "many {what}: {}", now.id);
        }
    }
}

/// Paste Special replaces the whole glyph by one copied in Edit, whatever drawing was shown. Content of Active Layer is what was
/// shown, and a master's layer it goes into stays one.
#[test]
fn paste_special_takes_a_glyph_copied_in_edit() {
    let mut s = many_sided();
    let n = glyph(&s, "n");
    for shown in [json!({"layer": "m02"}), json!({"layer": "m01", "side": "background"}), json!({"layer": "between"})] {
        let text = s.execute("edit.copy", &json!({"glyphs": ["n"], "shown": shown})).unwrap()["json"].clone();
        let special = |parts: &str| json!({"mode": "selected", "targets": ["w"], "master": "m01", "parts": [parts], "json": text});
        s.execute("edit.pasteSpecial", &special("all")).unwrap();
        let w = glyph(&s, "w");
        assert!(w.layers == n.layers && w.kern_groups == n.kern_groups && w.name == "w", "{shown}");
        s.execute("edit.undo", &json!({})).unwrap();

        s.execute("edit.pasteSpecial", &special("activeLayer")).unwrap();
        let w = glyph(&s, "w");
        let seen = n.layers.iter().find(|layer| layer.id == shown["layer"].as_str().unwrap()).unwrap();
        assert_eq!(w.layers[0].shapes, seen.shapes, "{shown}");
        assert!(w.layers[0].is_master_layer() && w.layers[0].info.attrs.is_empty(), "{shown}");
        s.execute("edit.undo", &json!({})).unwrap();
    }
}

/// A layer that gets the shapes of the one in hand keeps the anchors it has, where they are, and gets those it lacks. One that gets
/// nothing so is not listed.
#[test]
fn a_filled_layer_keeps_the_anchors_it_has() {
    let both = json!({"shapes": [1], "anchors": ["top", "bottom"], "everyMaster": true});
    let top = json!({"anchors": ["top"], "everyMaster": true});
    // What is copied of n, what w lacks in m03, and which anchors that gets, if it is listed.
    let cases: [(&Value, &str, Option<&[&str]>); 4] =
        [(&both, "", Some(&[])), (&both, "bottom", Some(&["bottom"])), (&top, "", None), (&top, "top", Some(&["top"]))];
    for (parts, lacks, gets) in cases {
        let case = format!("{parts}, m03 lacks {lacks:?}");
        let mut s = font(&PLACES);
        // The copy has nothing for m03.
        s.edit("nothing there", |font| {
            {
                let mut n = font.glyph_mut("n")?;
                n.layers[2].anchors.clear();
                if parts.get("shapes").is_some() {
                    n.layers[2].shapes.clear();
                }
            }
            font.glyph_mut("w")?.layers[2].anchors.retain(|anchor| anchor.name != lacks);
            Ok(())
        })
        .unwrap();
        let text = copy(&mut s, parts.clone());
        let (n, before) = (glyph(&s, "n"), glyph(&s, "w"));
        let (reply, ..) = every(&mut s, "edit.paste", on("w", "m01", &json!({"json": text, "fillOthers": true})));
        let after = glyph(&s, "w");
        let listed = reply["matched"].as_array().unwrap().iter().find(|entry| entry["layer"] == "m03");
        let listed = listed.map(|entry| (entry["anchors"].clone(), entry["filled"].clone()));
        assert_eq!(listed, gets.map(|names| (json!(names), json!(true))), "{case}");
        let of = |glyph: &Glyph, layer: usize, name: &str| glyph.layers[layer].anchors.iter().find(|anchor| anchor.name == name).cloned();
        for name in ["top", "bottom"] {
            let there = of(&before, 2, name);
            let expected = if gets.is_some_and(|names| names.contains(&name)) { of(&n, 0, name) } else { there };
            assert_eq!(of(&after, 2, name), expected, "{case}, {name}");
        }
        assert_eq!(after.layers[2].shapes.len(), before.layers[2].shapes.len() + usize::from(parts.get("shapes").is_some()), "{case}");
        // The copy has its own for m02, which replaces what is there.
        assert_eq!(of(&after, 1, "top"), of(&n, 1, "top"), "{case}");
    }

    // So does the layer in hand, m03, when all that was copied is an anchor that n lacks there. Whatever it has, m02, for which the
    // copy has nothing either, gets the anchor if it lacks it.
    let cases: [&[usize]; 4] = [&[], &[2], &[1], &[1, 2]];
    for lacks in cases {
        let mut s = font(&PLACES);
        let without = |glyph: &mut Glyph, layers: &[usize]| layers.iter().for_each(|nth| glyph.layers[*nth].anchors.retain(|a| a.name != "top"));
        s.edit("lacking", |font| {
            without(&mut *font.glyph_mut("n")?, &[1, 2]);
            without(&mut *font.glyph_mut("w")?, lacks);
            Ok(())
        })
        .unwrap();
        let text = copy(&mut s, top.clone());
        let (n, before) = (glyph(&s, "n"), glyph(&s, "w"));
        every(&mut s, "edit.paste", on("w", "m03", &json!({"json": text, "fillOthers": true})));
        let after = glyph(&s, "w");
        let of = |glyph: &Glyph, layer: usize| glyph.layers[layer].anchors.iter().find(|anchor| anchor.name == "top").cloned();
        assert_eq!(of(&after, 0), of(&n, 0), "w lacks it in {lacks:?}");
        for nth in [1, 2] {
            let expected = if lacks.contains(&nth) { of(&n, 0) } else { of(&before, nth) };
            assert_eq!(of(&after, nth), expected, "layer {nth}, w lacks it in {lacks:?}");
        }
    }
}

/// A glyph of the same name in another document is another one while the document of the copy is open too. A font that was closed
/// and opened again is the same, also in another session. What another master would get is told by the same rule.
#[test]
fn a_font_that_is_opened_again_holds_the_same_glyph() {
    // Whether the font is closed after the copy, whether it is opened once more, and whether m02 and m03 get the shape in hand.
    for (closed, again, filled) in [(false, false, false), (false, true, true), (true, true, false)] {
        let mut s = font(&PLACES);
        s.edit("in one alone", |font| {
            font.glyph_mut("n")?.layers.iter_mut().skip(1).for_each(|layer| layer.shapes.clear());
            Ok(())
        })
        .unwrap();
        let text = second(&mut s);
        let copy = s.font().unwrap().clone();
        if closed {
            s.execute("file.close", &json!({"discard": true})).unwrap();
        }
        if again {
            s.add_document(copy, None).unwrap();
        }
        s.edit("empty", |font| {
            font.glyph_mut("n")?.layers[0].shapes.clear();
            Ok(())
        })
        .unwrap();
        let params = on("n", "m01", &json!({"json": text, "fillOthers": true}));
        let told = pastes_into_others(s.font().unwrap(), params.as_object().unwrap(), &Open::of(&s));
        let (_, matched, skipped) = every(&mut s, "edit.paste", params);
        let case = format!("closed {closed}, opened again {again}");
        assert_eq!((told, matched.len(), skipped.len()), (filled, if filled { 2 } else { 0 }, if filled { 0 } else { 2 }), "{case}");
    }
    // In another session its number is that of another document. Text that doesn't name its session goes by the name of the glyph too.
    for whole in [false, true] {
        for (from, filled) in [("this session", true), ("another session", false), ("no session named", false)] {
            let mut s = font(&PLACES);
            s.edit("in one alone", |font| {
                font.glyph_mut("n")?.layers.iter_mut().skip(1).for_each(|layer| layer.shapes.clear());
                Ok(())
            })
            .unwrap();
            let text = if whole {
                s.execute("edit.copy", &json!({"glyphs": ["n"], "shown": {"layer": "m01"}})).unwrap()["json"].clone()
            } else {
                second(&mut s)
            };
            let mut copied: Value = serde_json::from_str(text.as_str().unwrap()).unwrap();
            let place = if whole { &mut copied } else { &mut copied["masters"] };
            assert!(place["document"].is_u64() && place["session"].is_string());
            if from == "no session named" {
                place.as_object_mut().unwrap().remove("session");
            }
            let same = s.font().unwrap().clone();
            // Its first document has the number of the one that was copied from.
            let mut into = if from == "another session" { font(&PLACES) } else { s };
            into.add_document(same, None).unwrap();
            into.edit("empty", |font| {
                font.glyph_mut("n")?.layers[0].shapes.clear();
                Ok(())
            })
            .unwrap();
            let params = on("n", "m01", &json!({"text": copied.to_string(), "fillOthers": true, "intoGlyph": true}));
            let told = pastes_into_others(into.font().unwrap(), params.as_object().unwrap(), &Open::of(&into));
            let (_, matched, skipped) = every(&mut into, "edit.paste", params);
            let case = format!("from {from}, the whole glyph {whole}");
            assert_eq!((told, matched.len(), skipped.len()), (filled, if filled { 2 } else { 0 }, if filled { 0 } else { 2 }), "{case}");
        }
    }
    // An anchor that the others have is nothing for them.
    let mut s = font(&PLACES);
    s.edit("in one alone", |font| {
        font.glyph_mut("n")?.layers.iter_mut().skip(1).for_each(|layer| layer.anchors.clear());
        Ok(())
    })
    .unwrap();
    let text = copy(&mut s, json!({"anchors": ["top"], "everyMaster": true}));
    for (name, told) in [("w", false), ("e", true)] {
        let params = on(name, "m01", &json!({"json": text, "fillOthers": true}));
        assert_eq!(pastes_into_others(s.font().unwrap(), params.as_object().unwrap(), &Open::of(&s)), told, "{name}");
    }
}
