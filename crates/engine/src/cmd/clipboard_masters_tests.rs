//! Cut, Copy and Paste for all masters over the states a glyph and a font can be in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::{Alignment, Anchor, Axis, AxisRule, Component, Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

use super::{MAX_OTHER_PARTS, differs};
use crate::Session;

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
        Arc::make_mut(&mut font.axes).push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let first = font.default_master()?.clone();
        let master = |(nth, at): (usize, &f64)| {
            let mut master = first.clone();
            (master.id, master.name, master.location) = (format!("m{:02}", nth + 1), format!("Master {}", nth + 1), vec![*at]);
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

/// What stands on each layer, whatever its order.
fn drawn(glyph: &Glyph) -> Vec<(String, Vec<String>)> {
    let on = |layer: &Layer| {
        let mut parts: Vec<String> = layer.shapes.iter().map(|shape| format!("{shape:?}")).collect();
        parts.extend(layer.anchors.iter().map(|anchor| format!("{anchor:?}")));
        parts.sort();
        (layer.id.clone(), parts)
    };
    glyph.layers.iter().map(on).collect()
}

/// The nodes of the path at `shape` of each layer.
fn nodes(glyph: &Glyph, shape: usize) -> Vec<Vec<(f64, f64)>> {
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
    s.edit("one layer", |font| Ok(font.glyph_mut("e")?.layers.truncate(1))).unwrap();
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("e", "m01", &json!({"json": text})));
    assert_eq!((matched.len(), skipped), (2, vec![]));
    let made = glyph(&s, "e");
    let at = |id: &str| made.layers.iter().position(|layer| layer.id == id).unwrap();
    assert_eq!(["m01", "m02", "m03"].map(|id| nodes(&made, 0)[at(id)].clone()).to_vec(), own);

    let mut large = font(&PLACES);
    large.edit("em", |font| Ok(font.units_per_em = 2000)).unwrap();
    every(&mut large, "edit.paste", on("e", "m01", &json!({"json": text})));
    let twice: Vec<Vec<(f64, f64)>> = own.iter().map(|list| list.iter().map(|(x, y)| (x * 2.0, y * 2.0)).collect()).collect();
    assert_eq!(nodes(&glyph(&large, "e"), 0), twice);

    // Inside a path that runs the same way it is turned to be a hole, in every master.
    large
        .edit("a field", |font| Ok(font.glyph_mut("e")?.layers.iter_mut().for_each(|l| l.shapes = vec![rectangle(-900.0, -900.0, 9000.0, 9000.0)])))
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
        s.edit("apart", |font| Ok(font.glyph_mut("n")?.layers.iter_mut().skip(1).for_each(|l| l.shapes.truncate(2)))).unwrap();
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
    s.edit("apart", |font| Ok(font.glyph_mut("n")?.layers[1].shapes.truncate(2))).unwrap();
    let before = glyph(&s, "n");
    let (cut, matched, skipped) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [1]})));
    assert_eq!((matched, skipped), (vec!["m03".to_string()], vec![("m02".into(), "shapes".into())]));
    assert!(glyph(&s, "n").layers[1] == before.layers[1]);
    // In a glyph where all match, m02 has no shape of its own to get.
    let whole = glyph(&s, "w");
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("w", "m01", &json!({"json": cut["json"]})));
    assert_eq!((matched, skipped), (vec!["m03".to_string()], vec![("m02".into(), "refused".into())]));
    assert!(glyph(&s, "w").layers[1] == whole.layers[1]);
    // Where it was cut the master that didn't match still doesn't, and the others are as they were.
    let (_, _, skipped) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"]})));
    assert_eq!(skipped, vec![("m02".to_string(), "shapes".to_string())]);
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));

    // An empty one is named as such.
    let mut s = font(&PLACES);
    s.edit("empty", |font| Ok(font.glyph_mut("n")?.layers[1].shapes.clear())).unwrap();
    let (_, matched, skipped) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [1]})));
    assert_eq!((matched, skipped), (vec!["m03".to_string()], vec![("m02".into(), "empty".into())]));

    // An anchor that a master lacks is lacking there afterwards too.
    let mut s = font(&PLACES);
    s.edit("no anchor", |font| Ok(font.glyph_mut("n")?.layers[1].anchors.clear())).unwrap();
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
            Some(at) => layer.info.attrs.coordinates = vec![Some(at)],
            None => layer.info.attrs.axis_rules = vec![AxisRule { min: Some(150.0), max: None }],
        }
        s.edit("layer", |font| Ok(font.glyph_mut(name)?.layers.push(layer))).unwrap();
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
    assert_eq!((matched, skipped), (["m01", "m02", "m03"].map(String::from).to_vec(), vec![("other place".into(), "refused".into())]));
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
    assert!(!cut["json"].as_str().unwrap().contains("\"masters\""));
    let after = glyph(&s, "n");
    assert!(after.layers[0].shapes.len() == 2 && after.layers[1..] == before.layers[1..]);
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
    s.edit("no anchor", |font| Ok(font.glyph_mut("n")?.layers[1].anchors.retain(|a| a.name != "top"))).unwrap();
    let before = glyph(&s, "n");
    let (cut, ..) = every(&mut s, "edit.cut", on("n", "m01", &json!({"anchors": ["top"]})));
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("n", "m02", &json!({"json": cut["json"]})));
    assert_eq!((matched, skipped), (vec!["m01".to_string(), "m03".to_string()], vec![]), "pasted in the master that lacked it");
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));

    let mut s = font(&PLACES);
    let before = glyph(&s, "n");
    let text = copy(&mut s, json!({"anchors": ["top"], "everyMaster": true}));
    s.edit("lost in one", |font| Ok(font.glyph_mut("n")?.layers[1].anchors.retain(|a| a.name != "top"))).unwrap();
    let (_, matched, _) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": text})));
    assert_eq!(matched, ["m02"], "the one in hand has it already");
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));
    let (_, matched, _) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": text})));
    assert!(matched.is_empty(), "nothing is left to do");

    s.edit("locked", |font| Ok(font.glyph_mut("n")?.info.locked = true)).unwrap();
    let steps = json!([{"command": "edit.paste", "params": on("n", "m01", &json!({"json": text}))}]);
    assert!(s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).is_err());
}

/// No master gets the shape of another: one that was empty stays so and is named, and the one in hand gets its own when the copy
/// has it, whatever the others get.
#[test]
fn no_master_gets_the_shape_of_another() {
    let mut s = font(&PLACES);
    s.edit("empty", |font| Ok(font.glyph_mut("n")?.layers[2].shapes.clear())).unwrap();
    let before = glyph(&s, "n");
    let (cut, ..) = every(&mut s, "edit.cut", on("n", "m01", &json!({"shapes": [0, 1, 2]})));
    let (_, matched, skipped) = every(&mut s, "edit.paste", on("n", "m01", &json!({"json": cut["json"]})));
    assert_eq!((matched, skipped), (vec![], vec![("m03".to_string(), "refused".to_string())]));
    assert_eq!(drawn(&glyph(&s, "n")), drawn(&before));

    // The copy knows m01 and m02. In w only m02 and m03 match.
    let own = nodes(&before, 1);
    let text = second(&mut s);
    s.edit("apart", |font| Ok(font.glyph_mut("w")?.layers[0].shapes.truncate(2))).unwrap();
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
    between.info.attrs.coordinates = vec![Some(150.0)];
    s.edit("between", |font| Ok(font.glyph_mut("w")?.layers.push(between))).unwrap();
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
    s.edit("far", |font| Ok(font.glyph_mut("n")?.layers[1].shapes[1] = rectangle(30000.0, 0.0, 100.0, 100.0))).unwrap();
    let text = second(&mut s);
    let mut large = font(&PLACES);
    large.edit("em", |font| Ok(font.units_per_em = 2000)).unwrap();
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
