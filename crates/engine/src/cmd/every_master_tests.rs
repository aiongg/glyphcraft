//! `everyMaster` of `command.batch` over the states a glyph can be in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::corner::{CornerHint, CornerTarget, corner_hint};
use glyphcraft_model::{Anchor, Axis, Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

use crate::Session;

/// A font with `count` masters m01, m02… on a weight axis, and n with a rectangle in each, wider from master to master.
fn font(count: usize) -> Session {
    let mut s = Session::with_document();
    s.execute("path.addRectangle", &json!({"glyph": "n", "x": 50, "y": 0, "width": 100, "height": 500})).unwrap();
    s.edit("masters", |font| {
        Arc::make_mut(&mut font.axes).push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let first = font.default_master()?.clone();
        let masters = Arc::make_mut(&mut font.masters);
        for nth in 1..=count {
            let mut master = first.clone();
            (master.id, master.name, master.location) = (format!("m{nth:02}"), format!("Master {nth}"), vec![100.0 * nth as f64]);
            if nth == 1 { masters[0] = master } else { masters.push(master) }
        }
        let mut glyph = font.glyph_mut("n")?;
        for nth in 2..=count {
            let mut layer = glyph.layers[0].clone();
            (layer.id, layer.master) = (format!("m{nth:02}"), format!("m{nth:02}"));
            layer.width += 10.0 * nth as f64;
            glyph.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    s
}

fn n(s: &Session) -> Arc<Glyph> {
    Arc::clone(s.font().unwrap().glyph("n").unwrap())
}

/// Runs one step for all masters. Gives the layers of n that changed, those that were skipped with the reason, and the reply.
fn every(s: &mut Session, id: &str, params: Value) -> (Vec<String>, Vec<(String, String)>, Value) {
    let before = n(s);
    let reply = s.execute("command.batch", &json!({"label": "Test", "steps": [{"command": id, "params": params}], "everyMaster": true})).unwrap();
    let after = n(s);
    let was = |id: &str| before.layers.iter().find(|l| l.id == id);
    let changed = after.layers.iter().filter(|l| was(&l.id) != Some(*l)).map(|l| l.id.clone()).collect();
    let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().to_string();
    let skipped = reply["skipped"].as_array().unwrap().iter().map(|e| (text(e, "layer"), text(e, "why"))).collect();
    (changed, skipped, reply)
}

fn reverse(layer: &str) -> Value {
    json!({"glyph": "n", "layer": layer, "shapes": [0]})
}

#[test]
fn masters_that_match_change_and_the_others_are_named() {
    let same = |s: &mut Session| _ = s;
    let empty = |s: &mut Session| s.edit("empty", |f| Ok(f.glyph_mut("n")?.layers[1].shapes.clear())).unwrap();
    let more = |s: &mut Session| _ = s.execute("path.insertNode", &json!({"glyph": "n", "layer": "m02", "segment": [0, 1]})).unwrap();
    type Change = fn(&mut Session);
    let cases: [(usize, Change, &[&str], &[(&str, &str)]); 4] = [
        (1, same, &["m01"], &[]),
        (3, same, &["m01", "m02", "m03"], &[]),
        (3, empty, &["m01", "m03"], &[("m02", "empty")]),
        (3, more, &["m01", "m03"], &[("m02", "shapes")]),
    ];
    for (nth, (count, change, changes, skips)) in cases.into_iter().enumerate() {
        let mut s = font(count);
        change(&mut s);
        let before = n(&s);
        let (changed, skipped, reply) = every(&mut s, "path.reverseContours", reverse("m01"));
        assert_eq!(changed, changes, "case {nth}");
        assert_eq!(skipped, skips.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>(), "case {nth}");
        assert_eq!(reply["apart"], json!([]), "case {nth}: those that matched still do");
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(*n(&s) == *before, "case {nth}: one undo");
        s.execute("edit.redo", &json!({})).unwrap();
        assert!(*n(&s) != *before, "case {nth}: one redo");
    }
}

/// Another start of a path's list is no obstacle to a step on the whole drawing, and one to a step that names a node.
#[test]
fn a_step_that_names_nodes_needs_lists_that_begin_alike() {
    let mut s = font(2);
    s.edit("begins with a handle", |f| {
        let mut glyph = f.glyph_mut("n")?;
        for (nth, layer) in glyph.layers.iter_mut().enumerate() {
            let Shape::Path(path) = &mut layer.shapes[0] else { panic!("no path") };
            let mut handle = path.nodes[1].clone();
            handle.kind = NodeKind::OffCurve;
            let other = handle.clone();
            path.nodes[2].kind = NodeKind::Curve;
            path.nodes.splice(2..2, [handle, other]);
            if nth == 1 {
                path.nodes.rotate_left(2);
            }
        }
        Ok(())
    })
    .unwrap();
    let (changed, skipped, _) = every(&mut s, "edit.delete", json!({"glyph": "n", "layer": "m01", "points": [[0, 0]]}));
    assert_eq!((changed, skipped), (vec!["m01".into()], vec![("m02".into(), "start".into())]));
    s.execute("edit.undo", &json!({})).unwrap();
    let (changed, ..) = every(&mut s, "transform.mirrorHorizontal", json!({"glyph": "n", "layer": "m01"}));
    assert_eq!(changed, ["m01", "m02"]);
}

/// Masters and intermediate layers are one set, the alternates of one range another; a background or a version stays alone.
#[test]
fn a_change_stays_in_its_set_of_layers() {
    let mut s = font(2);
    let brace = s.execute("layers.addIntermediate", &json!({"glyph": "n", "location": {"wght": 150}})).unwrap();
    let brace = brace["layer"].as_str().unwrap().to_string();
    s.execute("layers.setAlternate", &json!({"glyphs": ["n"], "allMasters": true, "ranges": {"wght": {"min": 180}}})).unwrap();
    let kept = s.execute("layers.addBackupLayer", &json!({"glyphs": ["n"], "master": "m01", "name": "Kept"}));
    kept.unwrap();
    let sorted = |mut ids: Vec<String>| {
        ids.sort();
        ids
    };
    let glyph = n(&s);
    let alternates: Vec<String> = glyph.layers.iter().filter(|l| !l.info.attrs.axis_rules.is_empty()).map(|l| l.id.clone()).collect();
    let version = glyph.layers.iter().find(|l| !l.is_source_layer()).unwrap().id.clone();
    let normal = sorted(vec!["m01".into(), "m02".into(), brace.clone()]);
    assert_eq!(alternates.len(), 2);
    for (layer, set) in [("m01", &normal), (&*brace, &normal), (&*alternates[0], &sorted(alternates.clone())), (&*version, &vec![version.clone()])] {
        let (changed, skipped, _) = every(&mut s, "path.reverseContours", reverse(layer));
        assert_eq!((sorted(changed), skipped.len()), (set.clone(), 0), "{layer}");
    }
    let mut background = reverse("m01");
    background["side"] = json!("background");
    s.execute("path.selectionToBackground", &json!({"glyph": "n", "layer": "m01"})).unwrap();
    assert_eq!(every(&mut s, "path.reverseContours", background).0, ["m01"], "a background");
    let mut alone = reverse("m01");
    alone["matchLayers"] = json!(false);
    assert_eq!(every(&mut s, "path.reverseContours", alone).0, ["m01"], "kept to its layer");
}

/// Who deletes all there is draws this weight anew: the other masters keep their drawings.
#[test]
fn deleting_everything_empties_one_master() {
    for params in [json!({"shapes": [0]}), json!({"points": [[0, 0], [0, 1], [0, 2], [0, 3]]})] {
        let mut s = font(3);
        let mut params = params;
        params["glyph"] = json!("n");
        params["layer"] = json!("m02");
        assert_eq!(every(&mut s, "edit.delete", params).0, ["m02"]);
    }
}

/// A step whose results differ from master to master keeps them and says which no longer match.
#[test]
fn results_that_differ_stay_and_are_named() {
    let mut s = font(2);
    // The second path lies over the first one in m01 and beside it in m02.
    for (layer, x) in [("m01", 100), ("m02", 300)] {
        s.execute("path.addRectangle", &json!({"glyph": "n", "layer": layer, "x": x, "y": 100, "width": 100, "height": 100})).unwrap();
    }
    let (_, skipped, reply) = every(&mut s, "path.removeOverlap", json!({"glyph": "n", "layer": "m01"}));
    assert_eq!(skipped, []);
    assert_eq!(reply["apart"][0]["layer"], "m02", "{reply}");
}

/// Changes each layer of n, by its number.
fn each(s: &mut Session, change: impl Fn(usize, &mut Layer)) {
    s.edit("each", |font| {
        font.glyph_mut("n")?.layers.iter_mut().enumerate().for_each(|(nth, layer)| change(nth, layer));
        Ok(())
    })
    .unwrap();
}

/// A master that cannot take a step is named and stays as it was; the others get it.
#[test]
fn a_master_that_refuses_a_step_keeps_no_other_from_it() {
    let mut s = font(4);
    // In Master 2 the node lies on the line between its neighbours, so there is no corner to open.
    each(&mut s, |nth, layer| {
        let Shape::Path(path) = &mut layer.shapes[0] else { panic!("no path") };
        let middle = path.nodes[0].point().midpoint(path.nodes[2].point());
        if nth == 1 {
            (path.nodes[1].x, path.nodes[1].y) = (middle.x, middle.y);
        }
    });
    let (changed, skipped, reply) = every(&mut s, "path.openCorner", json!({"glyph": "n", "layer": "m01", "points": [[0, 1]]}));
    assert_eq!(changed, ["m01", "m03", "m04"], "{reply}");
    assert_eq!(skipped, [("m02".to_string(), "refused".to_string())]);
    assert_eq!(reply["skipped"][0]["name"], "Master 2");
}

/// An anchor is found by its name: a master that has the one a step adds gets no second one, and one that lacks the one a step
/// removes takes all the rest.
#[test]
fn anchors_go_by_their_names() {
    let all = ["m01", "m02", "m03"];
    let but_second = ["m01", "m03"];
    let add = json!({"name": "top", "x": 50, "y": 500});
    let rename = json!({"anchor": "top", "name": "above"});
    // The step, the anchors of Master 2 and of the others before, the masters that change, and the anchor all have after.
    type Case<'a> = (&'a str, Value, &'a [&'a str], &'a [&'a str], &'a [&'a str], &'a [&'a str]);
    let cases: [Case<'_>; 6] = [
        ("anchor.add", add.clone(), &["top"], &[], &but_second, &["top"]),
        ("anchor.add", add, &[], &["top"], &all, &["top_"]),
        ("anchor.rename", rename, &["above"], &["top"], &but_second, &["above"]),
        ("anchor.remove", json!({"anchors": ["top"]}), &[], &["top"], &but_second, &[]),
        ("edit.delete", json!({"anchors": ["top"]}), &[], &["top"], &but_second, &[]),
        ("edit.delete", json!({"points": [[0, 0]], "anchors": ["top"]}), &[], &["top"], &all, &[]),
    ];
    for (id, extra, second, others, changes, after) in cases {
        let mut s = font(3);
        each(&mut s, |nth, layer| {
            let names = if nth == 1 { second } else { others };
            layer.anchors.extend(names.iter().map(|name| Anchor::new(*name, 10.0, 20.0)));
        });
        let mut params = extra.clone();
        params["glyph"] = json!("n");
        params["layer"] = json!("m01");
        let (changed, skipped, reply) = every(&mut s, id, params);
        let case = format!("{id} {extra}: {reply}");
        assert_eq!(changed, changes, "{case}");
        assert!(skipped.is_empty(), "{case}");
        assert_eq!(reply["apart"], json!([]), "{case}");
        for layer in &n(&s).layers {
            assert!(after.iter().all(|name| layer.anchors.iter().any(|a| a.name == *name)), "{case}: {}", layer.id);
            assert!(!after.is_empty() || layer.anchors.is_empty(), "{case}: {}", layer.id);
        }
    }
}

/// Four masters with a corner component on each of the nodes that `nodes` lists for them.
fn with_corners(nodes: [&[usize]; 4]) -> Session {
    let mut s = font(4);
    s.edit("corner", |font| {
        font.add_glyph("_corner.one", Vec::new(), 200.0)?;
        let points = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)];
        let corner = Path::new(false, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
        for layer in &mut font.glyph_mut("_corner.one")?.layers {
            layer.shapes = vec![Shape::Path(corner.clone())];
        }
        Ok(())
    })
    .unwrap();
    each(&mut s, |nth, layer| layer.info.hints.extend(nodes[nth].iter().map(|node| CornerHint::new("_corner.one", 0, *node).to_hint())));
    s
}

/// A master that has only one of two corner components keeps it and is named. When a node goes with them it takes part, for the
/// masters have to stay alike.
#[test]
fn a_master_with_some_of_the_corner_components_loses_none() {
    let corners = |s: &Session| -> Vec<usize> { n(s).layers.iter().map(|layer| layer.info.hints.len()).collect() };
    let mut s = with_corners([&[0, 2], &[2, 0], &[0, 2], &[2]]);
    let (changed, skipped, _) = every(&mut s, "edit.delete", json!({"glyph": "n", "layer": "m01", "hints": [0, 1]}));
    assert_eq!(changed, ["m01", "m02", "m03"]);
    assert_eq!(skipped, [("m04".to_string(), "refused".to_string())]);
    assert_eq!(corners(&s), [0, 0, 0, 1]);

    s.execute("edit.undo", &json!({})).unwrap();
    let (changed, skipped, reply) = every(&mut s, "edit.delete", json!({"glyph": "n", "layer": "m01", "hints": [0, 1], "points": [[0, 1]]}));
    assert_eq!((changed.len(), skipped.len()), (4, 0), "{reply}");
    assert_eq!((corners(&s), &reply["apart"]), (vec![0; 4], &json!([])));
}

/// A corner component is found by its node, wherever it stands in the list of another master. A master without one there is
/// named and keeps those it has.
#[test]
fn corner_components_go_by_the_node_they_sit_on() {
    let steps = [("cornerComponent.decompose", "corners"), ("edit.delete", "hints")];
    for (id, key) in steps {
        let mut s = with_corners([&[0, 2], &[2, 0], &[0, 2], &[2]]);
        let (changed, skipped, reply) = every(&mut s, id, json!({"glyph": "n", "layer": "m01", key: [0]}));
        assert_eq!(changed, ["m01", "m02", "m03"], "{id}: {reply}");
        assert_eq!(skipped, [("m04".to_string(), "refused".to_string())], "{id}");
        let left = |layer: &Layer| -> Vec<CornerTarget> { layer.info.hints.iter().filter_map(|h| Some(corner_hint(h).ok()??.target)).collect() };
        let glyph = n(&s);
        assert_eq!(left(&glyph.layers[0]).len(), 1, "{id}");
        assert!(left(&glyph.layers[1]) == left(&glyph.layers[0]) && left(&glyph.layers[2]) == left(&glyph.layers[0]), "{id}: the other corner stays");
    }
}

/// What is worked out for all masters at once keeps them alike where each by itself would come out in another way.
#[test]
fn curves_become_quadratic_with_as_many_nodes_in_every_master() {
    let mut s = font(3);
    for (layer, size) in [("m01", 60), ("m02", 9000), ("m03", 600)] {
        s.execute("path.addEllipse", &json!({"glyph": "n", "layer": layer, "x": 0, "y": 0, "width": size, "height": size})).unwrap();
    }
    let (changed, skipped, reply) = every(&mut s, "path.convertToQuadratic", json!({"glyphs": ["n"], "layer": "m01", "tolerance": 0.5}));
    assert_eq!((changed.len(), skipped.len()), (3, 0), "{reply}");
    assert_eq!(reply["apart"], json!([]));
}

/// The order, the direction and the start of the paths are those of the master in hand, also where another one stands elsewhere.
#[test]
fn paths_are_put_in_the_order_of_the_master_in_hand() {
    let mut s = font(2);
    // The narrow path lies to the left of the other one in Master 1 and to the right of it in Master 2.
    for (layer, x) in [("m01", -400), ("m02", 900)] {
        s.execute("path.addRectangle", &json!({"glyph": "n", "layer": layer, "x": x, "y": 0, "width": 30, "height": 100})).unwrap();
    }
    s.execute("path.reverseContours", &json!({"glyph": "n", "layer": "m02", "shapes": [1]})).unwrap();
    let (changed, _, reply) = every(&mut s, "path.correctPathDirection", json!({"glyph": "n", "layer": "m01"}));
    assert_eq!(changed, ["m01", "m02"], "{reply}");
    let widths = |layer: &Layer| -> Vec<f64> {
        let width = |path: &Path| {
            let xs = || path.nodes.iter().map(|node| node.x);
            xs().fold(f64::MIN, f64::max) - xs().fold(f64::MAX, f64::min)
        };
        layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(width(path)) } else { None }).collect()
    };
    for layer in &n(&s).layers {
        assert_eq!(widths(layer), [30.0, 100.0], "{}", layer.id);
    }
}

/// Anchors alone make no drawing: a master the glyph has none for gets no empty one.
#[test]
fn anchors_are_not_set_where_nothing_is_drawn() {
    let mut s = font(3);
    s.edit("no Master 3", |f| Ok(f.glyph_mut("n")?.layers.truncate(2))).unwrap();
    let (_, skipped, _) = every(&mut s, "glyph.setAnchors", json!({"glyphs": ["n"], "layer": "m01"}));
    assert_eq!(skipped, [("m03".to_string(), "empty".to_string())]);
    assert_eq!(n(&s).layers.len(), 2);
}

/// A glyph the command leaves alone on the layer in hand is left alone in the other masters and not counted.
#[test]
fn a_locked_glyph_is_left_alone_in_every_master() {
    let mut s = font(2);
    let drawn = n(&s);
    s.edit("locked", |font| {
        font.add_glyph("o", Vec::new(), 500.0)?;
        let mut o = font.glyph_mut("o")?;
        o.layers = drawn.layers.clone();
        o.info.locked = true;
        Ok(())
    })
    .unwrap();
    let steps = json!([{"command": "path.addExtremes", "params": {"glyphs": ["n", "o"], "layer": "m01"}}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
    assert_eq!(reply["matched"], json!([{"glyph": "n", "layer": "m02"}]), "{reply}");
}

/// What is locked in one master, in any of them: a master is named exactly when it did not change, nothing changes anywhere
/// when the one in hand stays as it is, what is locked in hand is left alone in the others, and every lock stays where it was.
#[test]
fn a_lock_keeps_no_master_from_a_step_that_changes_the_one_in_hand() {
    let commands = [
        ("component.decompose", json!({"glyph": "n"})),
        ("edit.delete", json!({"glyph": "n", "points": [[0, 1]]})),
        ("filter.roundCorners", json!({"glyphs": ["n"], "radius": 10})),
        ("glyph.addComponent", json!({"glyph": "n", "component": "part"})),
        ("glyph.decomposeGlyph", json!({"glyphs": ["n"]})),
        ("glyph.swapShapes", json!({"glyph": "n", "a": 0, "b": 2})),
        ("path.reverseContours", json!({"glyph": "n", "shapes": [0]})),
        ("transform.mirrorHorizontal", json!({"glyph": "n"})),
        ("transform.mirrorVertical", json!({"glyphs": ["n"]})),
    ];
    // The masters that have locks, and the components that are locked there.
    let locked: [(&[usize], &[usize]); 6] = [(&[0], &[1]), (&[0], &[1, 2]), (&[1], &[1]), (&[1], &[1, 2]), (&[0, 1, 2], &[1]), (&[0, 1, 2], &[1, 2])];
    for (id, params) in commands {
        for (masters, parts) in locked {
            let mut s = font(3);
            let drawn = n(&s);
            s.edit("part", |font| {
                font.add_glyph("part", Vec::new(), 500.0)?;
                font.glyph_mut("part")?.layers = drawn.layers.clone();
                Ok(())
            })
            .unwrap();
            for layer in ["m01", "m02", "m03"] {
                for _ in 0..2 {
                    s.execute("glyph.addComponent", &json!({"glyph": "n", "layer": layer, "component": "part"})).unwrap();
                }
            }
            each(&mut s, |nth, layer| {
                for (at, shape) in layer.shapes.iter_mut().enumerate() {
                    let Shape::Component(component) = shape else { continue };
                    component.info.locked = masters.contains(&nth) && parts.contains(&at);
                }
            });
            let locks = |s: &Session| -> Vec<usize> {
                let locked = |shape: &&Shape| matches!(shape, Shape::Component(component) if component.info.locked);
                n(s).layers.iter().map(|layer| layer.shapes.iter().filter(locked).count()).collect()
            };
            let before = locks(&s);
            let mut params = params.clone();
            params["layer"] = json!("m01");
            let (changed, skipped, reply) = every(&mut s, id, params);
            let case = format!("{id}, {parts:?} locked in {masters:?}: {reply}");
            assert_eq!(locks(&s), before, "{case}");
            if !changed.contains(&"m01".to_string()) {
                assert_eq!((changed.len(), skipped.len(), reply["matched"].as_array().unwrap().len()), (0, 0, 0), "{case}");
                continue;
            }
            for other in ["m02", "m03"] {
                let took = changed.iter().any(|id| id == other);
                let matched = reply["matched"].as_array().unwrap().iter().any(|entry| entry["layer"] == other);
                let refused = skipped.contains(&(other.to_string(), "refused".to_string()));
                assert_eq!((matched, refused), (took, !took), "{case}: {other}");
            }
            if masters.contains(&0) {
                assert_eq!((changed.len(), &reply["apart"]), (3, &json!([])), "{case}");
            }
        }
    }
}

/// Create Composite draws every master anew, and names those that were drawn in another way. An empty one is not among them.
#[test]
fn create_composite_names_the_masters_whose_own_drawing_it_replaced() {
    let mut s = font(3);
    let drawn = n(&s);
    s.edit("parts", |font| {
        for name in ["A", "acutecomb", "Aacute"] {
            if font.glyph(name).is_none() {
                font.add_glyph(name, Vec::new(), 500.0)?;
            }
            font.glyph_mut(name)?.layers = drawn.layers.clone();
        }
        font.glyph_mut("Aacute")?.layers[2].shapes.clear();
        Ok(())
    })
    .unwrap();
    s.execute("path.insertNode", &json!({"glyph": "Aacute", "layer": "m02", "segment": [0, 1]})).unwrap();
    let steps = json!([{"command": "glyph.createComposite", "params": {"glyphs": ["Aacute"], "layer": "m01"}}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
    let named: Vec<&str> = reply["replaced"].as_array().unwrap().iter().filter_map(|entry| entry["layer"].as_str()).collect();
    assert_eq!(named, ["m02"], "{reply}");
    let glyph = Arc::clone(s.font().unwrap().glyph("Aacute").unwrap());
    assert!(glyph.layers.iter().all(|layer| layer.shapes.len() == 2), "a composite in every master");
}

/// Repeat Last Filter goes where the filter goes that it repeats.
#[test]
fn repeating_a_filter_that_builds_goes_to_all_masters() {
    let mut s = font(3);
    s.execute("filter.roundCorners", &json!({"glyph": "n", "layer": "m01", "radius": 10})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    let (changed, skipped, _) = every(&mut s, "filter.repeatLastFilter", json!({"glyph": "n", "layer": "m01"}));
    assert_eq!((changed.len(), skipped.len()), (3, 0));

    // Kept to one master, it is repeated on one.
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("filter.roundCorners", &json!({"glyph": "n", "layer": "m01", "radius": 10, "matchLayers": false})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(every(&mut s, "filter.repeatLastFilter", json!({"glyph": "n", "layer": "m01"})).0, ["m01"]);

    // After a batch for chosen masters it goes to one when that was for one.
    let chosen: [(&[&str], usize); 2] = [(&["m01"], 1), (&["m01", "m02", "m03"], 3)];
    for (layers, count) in chosen {
        s.execute("edit.undo", &json!({})).unwrap();
        let steps = json!([{"command": "filter.roundCorners", "params": {"glyphs": ["n"], "layers": layers, "radius": 10}}]);
        s.execute("command.batch", &json!({"steps": steps, "everyMaster": false})).unwrap();
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(every(&mut s, "filter.repeatLastFilter", json!({"glyph": "n", "layer": "m01"})).0.len(), count, "{layers:?}");
    }
}

/// Component from Selection takes nothing by its place in the list from a master that is built differently.
#[test]
fn a_component_from_selection_is_made_where_the_masters_match() {
    let mut s = font(3);
    for layer in ["m01", "m03", "m02"] {
        s.execute("path.addRectangle", &json!({"glyph": "n", "layer": layer, "x": 300, "y": 0, "width": 50, "height": 50})).unwrap();
    }
    // Both of its paths are paths, as in the others, but one has a node more.
    s.execute("path.insertNode", &json!({"glyph": "n", "layer": "m02", "segment": [0, 1]})).unwrap();
    for (masters, changes, skips) in [("matching", vec!["m01", "m03"], 1), ("own", vec!["m01"], 0)] {
        let before = n(&s);
        let params = json!({"glyph": "n", "layer": "m01", "shapes": [1], "name": "_part.serif", "masters": masters});
        let reply = s.execute("glyph.componentFromSelection", &params).unwrap();
        let after = n(&s);
        let changed: Vec<&str> = before.layers.iter().zip(&after.layers).filter(|(a, b)| a != b).map(|(a, _)| &*a.id).collect();
        assert_eq!(changed, changes, "{masters}");
        let named: Vec<&str> = reply["skipped"].as_array().unwrap().iter().filter_map(|entry| entry["name"].as_str()).collect();
        assert_eq!(named, vec!["Master 2"; skips], "{reply}");
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(s.font().unwrap().glyph("_part.serif").is_none(), "one undo");
    }
}

/// Glyphs that go to the same layers go together: a large selection takes a few steps, not one for each glyph.
#[test]
fn many_glyphs_go_together() {
    let mut s = font(3);
    let names: Vec<String> = (0..20_000).map(|n| format!("g{n}")).collect();
    let drawn = n(&s);
    s.edit("many", |font| {
        for name in &names {
            font.add_glyph(name, Vec::new(), 500.0)?;
            font.glyph_mut(name)?.layers = drawn.layers.clone();
        }
        Ok(())
    })
    .unwrap();
    let steps = json!([{"command": "transform.mirrorHorizontal", "params": {"glyphs": names, "layer": "m01"}}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
    assert_eq!(reply["matched"].as_array().unwrap().len(), 2 * names.len());
    assert_eq!(reply["skipped"], json!([]));
}
