//! `everyMaster` of `command.batch` over the states a glyph can be in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use glyphcraft_model::corner::{CornerHint, CornerTarget, corner_hint};
use glyphcraft_model::{Alignment, Anchor, Axis, Component, Glyph, Layer, Node, NodeKind, Path, PerAxis, Shape};
use serde_json::{Value, json};

use super::unlike;
use glyphcraft_engine_base::Session;

/// A font with `count` masters m01, m02… on a weight axis, and n with a rectangle in each, wider from master to master.
fn font(count: usize) -> Session {
    let mut s = Session::with_document();
    s.execute("path.addRectangle", &json!({"glyph": "n", "x": 50, "y": 0, "width": 100, "height": 500})).unwrap();
    s.edit("masters", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let first = font.default_master()?.clone();
        let masters = Arc::make_mut(&mut font.masters);
        for nth in 1..=count {
            let mut master = first.clone();
            (master.id, master.name, master.location) = (format!("m{nth:02}"), format!("Master {nth}"), PerAxis::as_read(vec![100.0 * nth as f64]));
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
    let empty = |s: &mut Session| {
        s.edit("empty", |f| {
            f.glyph_mut("n")?.layers[1].shapes.clear();
            Ok(())
        })
        .unwrap()
    };
    let more = |s: &mut Session| _ = s.execute("path.insertNode", &json!({"glyph": "n", "layer": "m02", "segment": [0, 1]})).unwrap();
    type Change = fn(&mut Session);
    /// Masters, the change, the layers that change and those that are skipped with the reason.
    type Case<'a> = (usize, Change, &'a [&'a str], &'a [(&'a str, &'a str)]);
    let cases: [Case; 4] = [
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
            let mut handle = path.nodes[3].clone();
            handle.kind = NodeKind::OffCurve;
            path.nodes[0].kind = NodeKind::Curve;
            path.nodes.extend([handle.clone(), handle]);
            if nth == 1 {
                path.nodes.rotate_right(2);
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
    assert_eq!(skipped, [("m02".to_string(), "refused".to_string())], "nothing overlaps there");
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

/// Whether each path of each layer of n runs counter-clockwise.
fn directions(s: &Session) -> Vec<Vec<bool>> {
    let turns = |path: &Path| {
        let next = path.nodes.iter().cycle().skip(1);
        path.nodes.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>() > 0.0
    };
    let paths = |layer: &Layer| layer.shapes.iter().filter_map(|s| if let Shape::Path(path) = s { Some(turns(path)) } else { None }).collect();
    n(s).layers.iter().map(paths).collect()
}

/// Correct Path Direction turns a path in the masters that need it, whether the one in hand does or not, and in one that is
/// built differently as well. The masters that matched still do, and a second run changes nothing.
#[test]
fn directions_are_put_right_in_every_master_by_its_own_need() {
    let wrong: [&[&str]; 6] = [&[], &["m01"], &["m02"], &["m01", "m02"], &["m02", "m03"], &["m01", "m02", "m03"]];
    for curves in [false, true] {
        for wrong in wrong {
            for other in [false, true] {
                let case = format!("curves {curves}, wrong {wrong:?}, one built differently {other}");
                let mut s = font(3);
                s.execute("path.correctPathDirectionForAllMasters", &json!({"glyph": "n"})).unwrap();
                if curves {
                    each(&mut s, |nth, layer| layer.shapes = vec![curved(10.0 * nth as f64, false)]);
                    s.execute("path.correctPathDirectionForAllMasters", &json!({"glyph": "n"})).unwrap();
                }
                if other {
                    s.execute("path.addRectangle", &json!({"glyph": "n", "layer": "m02", "x": 900, "y": 0, "width": 50, "height": 50})).unwrap();
                    s.execute("path.correctPathDirection", &json!({"glyph": "n", "layer": "m02"})).unwrap();
                }
                let right = directions(&s);
                assert!(right.iter().flatten().all(|ccw| *ccw), "{case}: to begin with");
                for layer in wrong {
                    s.execute("path.reverseContours", &reverse(layer)).unwrap();
                }
                let before = n(&s);
                let (changed, skipped, reply) = every(&mut s, "path.correctPathDirection", json!({"glyph": "n", "layer": "m01"}));
                assert_eq!(changed, wrong, "{case}: {reply}");
                assert_eq!((skipped.len(), directions(&s)), (0, right), "{case}: {reply}");
                assert_eq!(reply["matched"].as_array().unwrap().len(), wrong.iter().filter(|id| **id != "m01").count(), "{case}: {reply}");
                assert_eq!(reply["apart"], json!([]), "{case}");
                let steps = undo_steps(&s);
                assert!(every(&mut s, "path.correctPathDirection", json!({"glyph": "n", "layer": "m01"})).0.is_empty(), "{case}: again");
                assert_eq!(undo_steps(&s), steps, "{case}");
                if !wrong.is_empty() {
                    s.execute("edit.undo", &json!({})).unwrap();
                    assert!(*n(&s) == *before, "{case}: one undo");
                }
            }
        }
    }
}

/// `n` with one path in each master, by its nodes from the first on.
fn with_paths(paths: &[Path]) -> Session {
    let mut s = font(paths.len());
    each(&mut s, |nth, layer| layer.shapes = vec![Shape::Path(paths[nth].clone())]);
    s
}

fn points(layer: &Layer) -> Vec<(f64, f64)> {
    let Shape::Path(path) = &layer.shapes[0] else { panic!("no path") };
    path.nodes.iter().map(|node| (node.x, node.y)).collect()
}

/// A path that is turned in one master and not in the other has the same nodes at the same places in both afterwards, also where
/// another node is the lowest in one of them, and where the path begins at another node than the lowest.
#[test]
fn a_path_that_is_turned_in_one_master_begins_where_the_others_do() {
    let lines = |points: &[(f64, f64)]| Path::new(true, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
    let regular = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
    // The node at the right is the lowest.
    let bold = [(0.0, 10.0), (120.0, 0.0), (120.0, 100.0), (0.0, 100.0)];
    for from in 0..4 {
        for wrong in [[false, false], [false, true], [true, false], [true, true]] {
            let case = format!("from node {from}, wrong {wrong:?}");
            let path = |points: &[(f64, f64)], wrong: bool| {
                let mut path = lines(points);
                path.nodes.rotate_left(from);
                if wrong {
                    path.reverse();
                }
                path
            };
            let mut s = with_paths(&[path(&regular, wrong[0]), path(&bold, wrong[1])]);
            let (_, _, reply) = every(&mut s, "path.correctPathDirection", json!({"glyph": "n", "layer": "m01"}));
            let glyph = n(&s);
            let pairs: Vec<_> = points(&glyph.layers[0]).into_iter().zip(points(&glyph.layers[1])).collect();
            for (at, there) in pairs {
                let nth = regular.iter().position(|point| *point == at).unwrap();
                assert_eq!(there, bold[nth], "{case}: {reply}");
            }
            assert_eq!(directions(&s), [[true], [true]], "{case}");
        }
    }
}

/// A master that differs from the one in hand only by the direction of a path with curves takes part and matches afterwards.
#[test]
fn a_master_that_differs_by_direction_alone_matches_after_correct_path_direction() {
    let curves = |more: f64, wrong: bool| {
        let Shape::Path(mut path) = curved(more, false) else { panic!("no path") };
        path.nodes[3].y -= more;
        if wrong {
            path.reverse();
        }
        path
    };
    for wrong in [[false, true], [true, false]] {
        let mut s = with_paths(&[curves(0.0, wrong[0]), curves(10.0, wrong[1])]);
        let font = s.font().unwrap();
        assert_eq!(unlike(font, "n", "m01").len(), 1, "they don't match to begin with");
        let (_, skipped, reply) = every(&mut s, "path.correctPathDirection", json!({"glyph": "n", "layer": "m01"}));
        assert!(skipped.is_empty() && unlike(s.font().unwrap(), "n", "m01").is_empty(), "{wrong:?}: {reply}");
        assert_eq!(directions(&s), [[true], [true]], "{wrong:?}");
        let glyph = n(&s);
        for (a, b) in points(&glyph.layers[0]).into_iter().zip(points(&glyph.layers[1])) {
            assert!((a.0 - b.0).abs() <= 10.0 && (a.1 - b.1).abs() <= 10.0, "{wrong:?}: {a:?} and {b:?} are the same node");
        }
    }
}

/// Batch Edit names all masters: one that runs the other way is put right there too.
#[test]
fn listed_layers_get_their_directions_right() {
    let mut s = font(3);
    s.execute("path.correctPathDirectionForAllMasters", &json!({"glyph": "n"})).unwrap();
    let right = n(&s);
    s.execute("path.reverseContours", &reverse("m03")).unwrap();
    let steps = json!([{"command": "path.correctPathDirection", "params": {"glyphs": ["n"], "layers": ["m01", "m02", "m03"]}}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": "listed"})).unwrap();
    assert!(n(&s).layers == right.layers, "{reply}");
    assert_eq!(reply["matched"], json!([{"glyph": "n", "layer": "m03"}]));
}

/// A glyph that lacks one of the named layers, and a kept version among them, take nothing from the masters that match.
#[test]
fn listed_layers_are_made_together_where_one_is_missing_or_stands_alone() {
    let mut s = font(3);
    for (layer, size) in [("m01", 60), ("m02", 9000), ("m03", 600)] {
        s.execute("path.addEllipse", &json!({"glyph": "n", "layer": layer, "x": 0, "y": 0, "width": size, "height": size})).unwrap();
    }
    s.edit("layers", |font| {
        let mut glyph = font.glyph_mut("n")?;
        let mut kept = glyph.layers[2].clone();
        kept.id = "kept".into();
        glyph.layers.push(kept);
        let mut less = glyph.layers.clone();
        less.remove(0);
        drop(glyph);
        font.glyph_mut("o")?.layers = less;
        Ok(())
    })
    .unwrap();
    let steps =
        json!([{"command": "path.convertToQuadratic", "params": {"glyphs": ["n", "o"], "layers": ["m01", "m02", "m03", "kept"], "tolerance": 0.5}}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": "listed"})).unwrap();
    assert_eq!(reply["apart"], json!([]), "{reply}");
    let font = s.font().unwrap();
    for layer in ["n", "o"].iter().flat_map(|name| &font.glyph(name).unwrap().layers) {
        let quadratic = |shape: &Shape| matches!(shape, Shape::Path(path) if path.nodes.iter().all(|node| node.kind != NodeKind::Curve));
        assert!(layer.shapes.iter().all(quadratic), "{}: {reply}", layer.id);
    }
}

/// Each node of a path is paired with the one that stands where it does in the box of the path, whatever its list begins with, whichever
/// way it runs, and however wide the master is; one whose nodes pair up as they are listed keeps them.
#[test]
fn the_nodes_of_every_master_pair_up_after_correct_path_direction() {
    type Points = [(f64, f64); 4];
    let square: Points = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
    let wide: Points = [(500.0, 0.0), (900.0, 0.0), (900.0, 110.0), (500.0, 110.0)];
    let lean: Points = [(0.0, 0.0), (200.0, 0.0), (20.0, 400.0), (180.0, 400.0)];
    let crossed: Points = [(0.0, 0.0), (200.0, 0.0), (-20.0, 400.0), (220.0, 400.0)];
    let rhombus: Points = [(50.0, 0.0), (100.0, 50.0), (50.0, 100.0), (0.0, 50.0)];
    let path = |points: &Points| Path::new(true, points.map(|(x, y)| Node::new(x, y, NodeKind::Line)).into());
    for (own, other) in [(square, wide), (wide, square), (lean, crossed), (crossed, lean), (rhombus, rhombus)] {
        for back in [false, true] {
            for from in 0..4 {
                let mut second = path(&other);
                if back {
                    second.reverse();
                }
                second.nodes.rotate_left(from);
                let mut s = with_paths(&[path(&own), second]);
                let (_, _, reply) = every(&mut s, "path.correctPathDirection", json!({"glyph": "n", "layer": "m01"}));
                let glyph = n(&s);
                let place = |points: &Points, at: (f64, f64)| points.iter().position(|point| *point == at).unwrap();
                let order = |nth: usize, of: &Points| points(&glyph.layers[nth]).into_iter().map(|at| place(of, at)).collect::<Vec<_>>();
                assert_eq!(order(0, &own), order(1, &other), "{own:?} {other:?}, back {back}, from {from}: {reply}");
            }
        }
    }
}

/// Where two paths meet, a corner belongs to the one or the other by how far each reaches in that master: no other nodes.
#[test]
fn corners_that_come_from_another_path_in_one_master_are_no_twist() {
    let bar = |[x, y, w, h]: [f64; 4]| {
        Path::new(true, [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| Node::new(x, y, NodeKind::Line)).into())
    };
    // The stem of a T that lies over the bar or only touches it, and that of an F whose top is even with the bar or lies inside it.
    let t = ([0.0, 400.0, 300.0, 100.0], [100.0, 0.0, 100.0, 450.0], [100.0, 0.0, 100.0, 400.0], [8, 8]);
    let f = ([0.0, 400.0, 300.0, 100.0], [0.0, 0.0, 100.0, 500.0], [0.0, 0.0, 100.0, 480.0], [7, 6]);
    for (across, first, second, count) in [t, f] {
        for (stems, back) in [([first, second], false), ([second, first], false), ([first, second], true)] {
            let mut s = font(2);
            each(&mut s, |nth, layer| {
                layer.shapes = vec![Shape::Path(bar(across)), Shape::Path(bar(stems[nth]))];
                if back {
                    layer.shapes.reverse();
                }
            });
            let (_, _, reply) = every(&mut s, "path.removeOverlap", json!({"glyph": "n", "layer": "m01"}));
            let glyph = n(&s);
            assert_eq!((glyph.layers[0].shapes.len(), points(&glyph.layers[0]).len()), (1, count[usize::from(back)]), "{reply}");
            assert_eq!(points(&glyph.layers[0]), points(&glyph.layers[1]), "{stems:?}, back {back}: {reply}");
            assert_eq!(reply["apart"], json!([]), "{stems:?}, back {back}: {reply}");
        }
    }
}

/// Of a path with many nodes too, a list that is off by one node is put right, also of one without nodes on the curve.
#[test]
fn a_list_that_is_off_by_one_node_is_put_right() {
    let round = |count: usize, kind: NodeKind| {
        let at = |nth: usize| std::f64::consts::TAU * nth as f64 / count as f64;
        Path::new(true, (0..count).map(|nth| Node::new((300.0 * at(nth).cos()).round(), (290.0 * at(nth).sin()).round(), kind)).collect())
    };
    let dent = |mut path: Path| {
        path.nodes[1].x += 40.0;
        path
    };
    for own in [round(8, NodeKind::Line), round(64, NodeKind::Line), round(200, NodeKind::Line), dent(round(6, NodeKind::OffCurve))] {
        for back in [false, true] {
            for from in [1, own.nodes.len() / 2, own.nodes.len() - 1] {
                let mut other = own.clone();
                if back {
                    other.reverse();
                }
                other.nodes.rotate_left(from);
                let mut s = with_paths(&[own.clone(), other]);
                let (_, _, reply) = every(&mut s, "path.correctPathDirection", json!({"glyph": "n", "layer": "m01"}));
                let glyph = n(&s);
                assert_eq!(points(&glyph.layers[0]), points(&glyph.layers[1]), "{} nodes, back {back}, from {from}: {reply}", own.nodes.len());
            }
        }
    }
}

/// What is made of crossings alone, meets itself, or begins at a node that is left over in one master only: the shapes and nodes are
/// listed as they stand in the layer in hand. A stem hint on a layer stays on its nodes.
#[test]
fn shapes_and_nodes_are_listed_by_where_they_stand() {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    let lines = |points: &[(f64, f64)]| Path::new(true, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
    let bar = |x: f64, y: f64, w: f64, h: f64| lines(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]);
    let ring = |end: f64| {
        let outside = [(300.0, 0.0), (300.0, 300.0), (0.0, 300.0), (0.0, end), (80.0, end)];
        vec![lines(&[&outside[..], &[(80.0, 220.0), (220.0, 220.0), (220.0, 80.0), (0.0, 80.0), (0.0, 0.0)]].concat())]
    };
    let cases = [
        (
            "the counter of a #",
            vec![
                bar(150.0, 0.0, 50.0, 700.0),
                bar(400.0, 0.0, 50.0, 700.0),
                lines(&[(50.0, 200.0), (600.0, 204.0), (600.0, 254.0), (50.0, 250.0)]),
                bar(50.0, 450.0, 550.0, 50.0),
            ],
            vec![
                bar(120.0, 0.0, 110.0, 700.0),
                bar(370.0, 0.0, 110.0, 700.0),
                lines(&[(50.0, 174.0), (600.0, 170.0), (600.0, 280.0), (50.0, 284.0)]),
                bar(50.0, 420.0, 550.0, 110.0),
            ],
        ),
        (
            "two counters",
            vec![
                bar(100.0, 0.0, 50.0, 700.0),
                bar(300.0, 0.0, 50.0, 700.0),
                bar(500.0, 0.0, 50.0, 700.0),
                bar(50.0, 200.0, 600.0, 50.0),
                lines(&[(50.0, 450.0), (650.0, 456.0), (650.0, 506.0), (50.0, 500.0)]),
            ],
            vec![
                bar(70.0, 0.0, 110.0, 700.0),
                bar(270.0, 0.0, 110.0, 700.0),
                bar(470.0, 0.0, 110.0, 700.0),
                bar(50.0, 170.0, 600.0, 110.0),
                lines(&[(50.0, 424.0), (650.0, 418.0), (650.0, 528.0), (50.0, 534.0)]),
            ],
        ),
        ("a band that meets itself", ring(0.0), ring(20.0)),
        (
            "tall counters side by side",
            vec![
                bar(88.0, 12.0, 24.0, 676.0),
                bar(198.0, 12.0, 24.0, 676.0),
                bar(308.0, 12.0, 24.0, 676.0),
                bar(68.0, 0.0, 284.0, 24.0),
                lines(&[(68.0, 676.0), (352.0, 680.0), (352.0, 704.0), (68.0, 700.0)]),
            ],
            vec![
                bar(75.0, 25.0, 50.0, 650.0),
                bar(185.0, 25.0, 50.0, 650.0),
                bar(295.0, 25.0, 50.0, 650.0),
                bar(55.0, 0.0, 310.0, 50.0),
                lines(&[(55.0, 650.0), (365.0, 646.0), (365.0, 696.0), (55.0, 700.0)]),
            ],
        ),
    ];
    for (what, regular, bold) in cases {
        // The hint is on the first two nodes of a path at the foot, which the step leaves in their places.
        let foot = regular.iter().position(|path: &Path| path.nodes[0].y == 0.0).unwrap();
        let stem = PsHint::stem(true, Edge::Node(NodeRef::new(foot, 0)), Edge::Node(NodeRef::new(foot, 1)));
        for (hand, hinted) in [(0, false), (1, false), (0, true), (1, true)] {
            let case = format!("{what}, hand {hand}, hinted {hinted}");
            let mut s = font(2);
            each(&mut s, |nth, layer| {
                layer.shapes = [&regular, &bold][nth].iter().cloned().map(Shape::Path).collect();
                if hinted {
                    set_ps_hints(layer, std::slice::from_ref(&stem)).unwrap();
                }
            });
            let (_, _, reply) = every(&mut s, "path.removeOverlap", json!({"glyph": "n", "layer": format!("m{:02}", hand + 1)}));
            assert_eq!(reply["apart"], json!([]), "{case}");
            let glyph = n(&s);
            let nodes = |nth: usize| {
                let paths = glyph.layers[nth].shapes.iter().map(|shape| if let Shape::Path(path) = shape { path } else { panic!("no path") });
                paths.flat_map(|path| path.from_start().map(Node::point).collect::<Vec<_>>()).collect::<Vec<_>>()
            };
            let far = nodes(0).iter().zip(nodes(1)).filter(|(a, b)| a.distance(*b) > 90.0).count();
            assert_eq!(far, 0, "{case}: {:?} {:?}", nodes(0), nodes(1));
            for (layer, was) in glyph.layers.iter().zip([&regular, &bold]) {
                let hints = ps_hints(layer).unwrap();
                assert_eq!(hints.len(), usize::from(hinted), "{case}");
                for (end, node) in hints.iter().flat_map(|(_, hint)| [Some(hint.origin), hint.other]).zip([0, 1]) {
                    let Some(Edge::Node(on)) = end else { panic!("{case}: {end:?}") };
                    let Shape::Path(path) = &layer.shapes[on.path] else { panic!("{case}: {on:?}") };
                    assert_eq!(path.nodes[on.node].point(), was[foot].nodes[node].point(), "{case}");
                }
            }
        }
    }
}

/// While it is there, the nodes alone decide whether masters pair up, as for a command without a check halfway.
struct NodesAlone;

impl Drop for NodesAlone {
    fn drop(&mut self) {
        super::between::NODES_ALONE.set(false);
    }
}

fn by_nodes_alone() -> NodesAlone {
    super::between::NODES_ALONE.set(true);
    NodesAlone
}

/// Where as many nodes come out in both masters, but one more here and one less there, and the nodes alone decide, the other master
/// is put back as it was and named.
#[test]
fn a_master_whose_nodes_may_not_pair_up_stays_as_it_was() {
    let _alone = by_nodes_alone();
    let lines = |points: &[(f64, f64)]| Path::new(true, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
    let bars =
        |bars: &[[f64; 4]]| -> Vec<Path> { bars.iter().map(|&[x, y, w, h]| lines(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])).collect() };
    // Each path of the frame begins at its corner at the top right.
    let late =
        |bars: &[[f64; 4]]| -> Vec<Path> { bars.iter().map(|&[x, y, w, h]| lines(&[(x + w, y + h), (x, y + h), (x, y), (x + w, y)])).collect() };
    let overlap = ("path.removeOverlap", json!({"glyph": "n", "layer": "m01"}));
    let offset = ("filter.offsetCurve", json!({"glyph": "n", "layer": "m01", "horizontal": 10, "vertical": 10}));
    let cases = [
        (
            "a frame",
            &overlap,
            late(&[[0.0, 0.0, 60.0, 700.0], [440.0, 0.0, 60.0, 700.0], [10.0, 0.0, 480.0, 60.0], [10.0, 640.0, 480.0, 60.0]]),
            late(&[[0.0, 10.0, 110.0, 680.0], [390.0, 10.0, 110.0, 680.0], [0.0, 0.0, 500.0, 110.0], [0.0, 590.0, 500.0, 110.0]]),
        ),
        (
            "a box twice as wide",
            &overlap,
            bars(&[[60.0, 620.0, 480.0, 80.0], [60.0, 0.0, 480.0, 80.0], [460.0, 0.0, 80.0, 700.0], [60.0, 0.0, 80.0, 700.0]]),
            bars(&[[130.0, 530.0, 1060.0, 170.0], [130.0, 0.0, 1060.0, 170.0], [910.0, 0.0, 370.0, 700.0], [30.0, 0.0, 370.0, 700.0]]),
        ),
        (
            "two posts and a bar",
            &offset,
            bars(&[[250.0, 100.0, 60.0, 500.0], [100.0, 200.0, 200.0, 60.0], [100.0, 150.0, 60.0, 700.0]]),
            bars(&[[190.0, 80.0, 140.0, 580.0], [50.0, 160.0, 280.0, 140.0], [90.0, 120.0, 80.0, 720.0]]),
        ),
    ];
    for (what, (id, params), regular, bold) in cases {
        let mut s = font(2);
        each(&mut s, |nth, layer| layer.shapes = [&regular, &bold][nth].iter().cloned().map(Shape::Path).collect());
        let before = n(&s);
        let (changed, skipped, reply) = every(&mut s, id, params.clone());
        assert_eq!((changed, skipped), (vec!["m01".to_string()], vec![("m02".to_string(), "unsure".to_string())]), "{what}: {reply}");
        assert_eq!(reply["matched"], json!([]), "{what}: {reply}");
        assert!(n(&s).layers[1] == before.layers[1], "{what}");
        assert!(!json!(n(&s).layers).to_string().contains(super::marks::KEY), "{what}");
        let after = n(&s);
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(n(&s) == before, "{what}");
        s.execute("edit.redo", &json!({})).unwrap();
        assert!(n(&s) == after, "{what}");
    }
}

/// A font with n as an I with serifs, of its first `count` bars, light and bold. The bold top bar of the five stands out over the
/// stem, which has Offset Curve begin at another corner there. That of fewer ends with the stem, as in the light master: otherwise the
/// two outlines would have different numbers of nodes.
fn serifs(count: usize) -> Session {
    let bars = |bars: &[[f64; 4]]| -> Vec<Shape> {
        let bar = |&[x, y, w, h]: &[f64; 4]| [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
        bars.iter().map(|at| Shape::Path(Path::new(true, bar(at).to_vec()))).collect()
    };
    let regular =
        [[260.0, 0.0, 80.0, 700.0], [150.0, 0.0, 300.0, 80.0], [150.0, 620.0, 300.0, 80.0], [150.0, 0.0, 32.0, 120.0], [418.0, 0.0, 32.0, 120.0]];
    let top = if count == 5 { 604.0 } else { 600.0 };
    let bold =
        [[250.0, 0.0, 100.0, 700.0], [150.0, 0.0, 300.0, 100.0], [150.0, top, 300.0, 100.0], [150.0, 0.0, 40.0, 140.0], [410.0, 0.0, 40.0, 140.0]];
    let mut s = font(2);
    each(&mut s, |nth, layer| layer.shapes = bars(&[&regular, &bold][nth][..count]));
    s
}

/// Offset Curve begins the outline of the I of five bars at another corner in the bold master, with as many nodes: the weight halfway
/// tells. The same without the two ends of the serif stays paired.
#[test]
fn a_master_that_is_drawn_wrong_halfway_stays_as_it_was() {
    for (count, wrong) in [(5, true), (3, false)] {
        let mut s = serifs(count);
        let before = n(&s);
        let (_, skipped, reply) = every(&mut s, "filter.offsetCurve", json!({"glyph": "n", "layer": "m01", "horizontal": 10, "vertical": 10}));
        let unsure = if wrong { vec![("m02".to_string(), "unsure".to_string())] } else { Vec::new() };
        assert_eq!(skipped, unsure, "{count} bars: {reply}");
        assert!(wrong || reply["apart"] == json!([]), "{count} bars: {reply}");
        assert!(n(&s).layers[0] != before.layers[0], "{count} bars");
        assert_eq!(n(&s).layers[1] == before.layers[1], wrong, "{count} bars");
    }
}

/// A preview leaves the check halfway out, and the commit makes it, in the same undo step, whichever preview was the last.
#[test]
fn the_check_halfway_is_made_by_the_commit() {
    let offset = |by: i32| {
        let params = json!({"glyph": "n", "layer": "m01", "horizontal": by, "vertical": by});
        json!({"steps": [{"command": "filter.offsetCurve", "params": params}], "everyMaster": true})
    };
    for (count, wrong) in [(5, true), (3, false)] {
        let mut s = serifs(count);
        let before = Arc::clone(&s.doc().unwrap().font);
        let steps = s.doc().unwrap().history.undo.len();
        let layers = n(&s);
        s.begin("Offset Curve").unwrap();
        for by in [4, 7, 10] {
            let reply = s.preview("command.batch", &offset(by)).unwrap();
            assert_eq!((&reply["skipped"], &reply["apart"]), (&json!([]), &json!([])), "{count} bars by {by}");
            assert!(n(&s).layers[1] != layers.layers[1], "{count} bars by {by}");
        }
        // One that fails leaves the last one, with what it left out.
        assert!(s.preview("filter.offsetCurve", &json!({"glyph": "none"})).is_err());
        assert!(s.committed().is_none());
        assert!(s.commit().unwrap(), "{count} bars");
        let why = s.committed().unwrap()["skipped"][0]["why"].clone();
        assert_eq!(why, if wrong { json!("unsure") } else { json!(null) }, "{count} bars");
        assert!(n(&s).layers[0] != layers.layers[0]);
        assert_eq!(n(&s).layers[1] == layers.layers[1], wrong, "{count} bars");
        assert!(s.commit().is_err(), "nothing runs any more");
        assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before));

        s.begin("Offset Curve").unwrap();
        s.preview("command.batch", &offset(10)).unwrap();
        s.cancel().unwrap();
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before) && s.committed().is_none(), "cancelled");

        // Nothing was left out of the last preview, so its command runs no second time.
        s.begin("Reverse").unwrap();
        s.preview("command.batch", &offset(10)).unwrap();
        s.preview("path.reverseContours", &json!({"glyph": "n", "layer": "m01"})).unwrap();
        assert!(s.commit().unwrap() && s.committed().is_none());
    }
}

/// A session that leaves out the checks says whether it did.
#[test]
fn a_session_without_the_checks_says_that_it_left_one_out() {
    let run = |id: &str, more: Value, quick: bool| {
        let mut s = serifs(5);
        if quick {
            s.leave_out_checks();
        }
        let mut params = more;
        (params["glyph"], params["layer"]) = (json!("n"), json!("m01"));
        let (_, skipped, _) = every(&mut s, id, params);
        (skipped.len(), s.left_out_checks())
    };
    let offset = json!({"horizontal": 10, "vertical": 10});
    assert_eq!(run("filter.offsetCurve", offset.clone(), true), (0, true));
    assert_eq!(run("filter.offsetCurve", offset, false), (1, false));
    assert_eq!(run("path.reverseContours", json!({}), true), (0, false));
}

/// The result of each command is near what it draws halfway, and far from it once the nodes of a path begin elsewhere in one master.
#[test]
fn a_result_whose_nodes_begin_elsewhere_is_far_from_the_drawing_halfway() {
    use super::between::{Pair, Step, far, too_far};
    let bar = |x: f64, y: f64, w: f64, h: f64| {
        let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        Shape::Path(Path::new(true, corners.map(|(x, y)| Node::new(x, y, NodeKind::Line)).to_vec()))
    };
    let drawn = [[bar(200.0, 0.0, 80.0, 700.0), bar(60.0, 300.0, 360.0, 60.0)], [bar(180.0, 0.0, 140.0, 700.0), bar(40.0, 280.0, 420.0, 110.0)]];
    let pair = [Pair { glyph: "n".into(), own: "m01".into(), other: "m02".into() }];
    for (id, more) in [
        ("filter.offsetCurve", json!({"horizontal": 10, "vertical": 10})),
        ("filter.roundCorners", json!({"radius": 15})),
        ("filter.extrude", json!({"offset": 30, "angle": 30})),
        ("path.removeOverlap", json!({})),
        ("transform.booleanSubtract", json!({"shapes": [1]})),
        ("transform.booleanIntersect", json!({"shapes": [1]})),
    ] {
        let mut s = font(2);
        each(&mut s, |nth, layer| layer.shapes = drawn[nth].to_vec());
        let before = Arc::clone(&s.doc().unwrap().font);
        let mut params = more;
        (params["glyph"], params["layer"]) = (json!("n"), json!("m01"));
        let (changed, skipped, reply) = every(&mut s, id, params.clone());
        assert_eq!((changed.len(), skipped.len()), (2, 0), "{id}: {reply}");
        let step = Step { id: id.into(), params: params.as_object().unwrap().clone() };
        let right = far(&mut s, &before, &step, &pair).unwrap()[0].unwrap();
        assert!(!too_far(right), "{id}: {right}");
        let result = Arc::clone(&s.doc().unwrap().font);
        let mut furthest = 0.0f64;
        for at in 0..n(&s).layers[1].shapes.len() {
            super::put_font(&mut s, &result).unwrap();
            each(&mut s, |nth, layer| {
                let Shape::Path(path) = &mut layer.shapes[at] else { panic!("no path") };
                let turned = |by: usize| {
                    let mut turned = path.clone();
                    turned.nodes.rotate_left(by);
                    turned
                };
                if nth == 1
                    && let Some(turned) = (1..path.nodes.len()).map(turned).find(|turned| turned.same_structure(path))
                {
                    *path = turned;
                }
            });
            furthest = furthest.max(far(&mut s, &before, &step, &pair).unwrap()[0].unwrap());
        }
        assert!(too_far(furthest), "{id}: {furthest}");
    }
}

/// The line that opens the stem in both masters misses the wider drawing halfway, where the step then does nothing: that says nothing
/// of the pairing, and the stem is open in both.
#[test]
fn a_step_that_misses_the_drawing_halfway_is_not_judged_by_it() {
    use super::between::{Pair, Step, far};
    let mut s = font(2);
    each(&mut s, |nth, layer| {
        let right = [150.0, 250.0][nth];
        let corners = [(100.0, 0.0), (right, 0.0), (right, 500.0), (100.0, 500.0)];
        layer.shapes = vec![Shape::Path(Path::new(true, corners.map(|(x, y)| Node::new(x, y, NodeKind::Line)).to_vec()))];
    });
    let before = Arc::clone(&s.doc().unwrap().font);
    let params = json!({"glyph": "n", "layer": "m01", "from": [140, 250], "to": [160, 250]});
    let (changed, skipped, reply) = every(&mut s, "path.openAtLine", params.clone());
    assert_eq!((changed.len(), skipped.len()), (2, 0), "{reply}");
    for layer in &n(&s).layers {
        assert!(matches!(&layer.shapes[..], [Shape::Path(path)] if !path.closed), "{}: {reply}", layer.id);
    }
    let step = Step { id: "path.openAtLine".into(), params: params.as_object().unwrap().clone() };
    let pair = [Pair { glyph: "n".into(), own: "m01".into(), other: "m02".into() }];
    assert_eq!(far(&mut s, &before, &step, &pair).unwrap(), [None]);
}

/// Two masters that don't pair up before a step have less ink halfway already, which is not the step's doing.
#[test]
fn ink_is_lost_halfway_only_where_the_nodes_do_not_pair_up() {
    use super::between::lost_halfway;
    let s = serifs(3);
    let (regular, bold) = (n(&s).layers[0].clone(), n(&s).layers[1].clone());
    assert_eq!(lost_halfway(&regular, &bold), Some(0.0));
    let mut turned = bold;
    let Shape::Path(stem) = &mut turned.shapes[0] else { panic!("no path") };
    stem.nodes.rotate_left(2);
    assert!(lost_halfway(&regular, &turned).unwrap() > 5.0);
}

/// What an earlier step of the batch did to a master that is put back stays.
#[test]
fn only_what_the_step_did_is_put_back() {
    let _alone = by_nodes_alone();
    let bars = |bars: &[[f64; 4]]| -> Vec<Shape> {
        let bar = |&[x, y, w, h]: &[f64; 4]| [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
        bars.iter().map(|at| Shape::Path(Path::new(true, bar(at).to_vec()))).collect()
    };
    let mut s = font(2);
    let regular = bars(&[[60.0, 620.0, 480.0, 80.0], [60.0, 0.0, 480.0, 80.0], [460.0, 0.0, 80.0, 700.0], [60.0, 0.0, 80.0, 700.0]]);
    let bold = bars(&[[130.0, 530.0, 1060.0, 170.0], [130.0, 0.0, 1060.0, 170.0], [910.0, 0.0, 370.0, 700.0], [30.0, 0.0, 370.0, 700.0]]);
    each(&mut s, |nth, layer| layer.shapes = [&regular, &bold][nth].clone());
    let own = json!({"glyph": "n", "layer": "m01"});
    let steps = json!([{"command": "path.reverseContours", "params": own}, {"command": "path.removeOverlap", "params": own}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
    let now = n(&s);
    assert_eq!((&reply["skipped"][0]["layer"], &reply["skipped"][0]["why"]), (&json!("m02"), &json!("unsure")), "{reply}");
    assert_eq!(reply["matched"], json!([{"glyph": "n", "layer": "m02"}]), "{reply}");
    assert!(now.layers[1].shapes.len() == 4 && now.layers[1].shapes != bold, "{:?}", now.layers[1].shapes);
}

/// A master that is put back keeps a stem hint and a link on the nodes they are on, though the step had taken those away.
#[test]
fn a_master_that_is_put_back_keeps_what_names_its_nodes() {
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    use glyphcraft_model::guide_data::{Link, links, set_links};
    let _alone = by_nodes_alone();
    let bars = |bars: &[[f64; 4]]| -> Vec<Shape> {
        let bar = |&[x, y, w, h]: &[f64; 4]| [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
        bars.iter().map(|at| Shape::Path(Path::new(true, bar(at).to_vec()))).collect()
    };
    let mut s = font(2);
    let regular = bars(&[[60.0, 620.0, 480.0, 80.0], [60.0, 0.0, 480.0, 80.0], [460.0, 0.0, 80.0, 700.0], [60.0, 0.0, 80.0, 700.0]]);
    let bold = bars(&[[130.0, 530.0, 1060.0, 170.0], [130.0, 0.0, 1060.0, 170.0], [910.0, 0.0, 370.0, 700.0], [30.0, 0.0, 370.0, 700.0]]);
    // The inner corners of the first bar, which lie within the others.
    let ends = [NodeRef::new(0, 0), NodeRef::new(0, 1)];
    each(&mut s, |nth, layer| {
        layer.shapes = [&regular, &bold][nth].clone();
        set_ps_hints(layer, &[PsHint::stem(true, Edge::Node(ends[0]), Edge::Node(ends[1]))]).unwrap();
    });
    s.edit("guide", |font| {
        let mut guide = glyphcraft_model::Guide { x: 130.0, y: 530.0, ..Default::default() };
        set_links(&mut guide, &[Link::global("n", 0, 0)]).unwrap();
        Arc::make_mut(&mut font.masters)[1].guides.push(guide);
        Ok(())
    })
    .unwrap();
    let on = |s: &Session| -> Vec<(f64, f64)> {
        let (glyph, font) = (n(s), s.font().unwrap());
        let at = |shape: usize, node: usize| match &glyph.layers[1].shapes[shape] {
            Shape::Path(path) => (path.nodes[node].x, path.nodes[node].y),
            other => panic!("{other:?}"),
        };
        let hints = ps_hints(&glyph.layers[1]).unwrap();
        let edges = hints.iter().flat_map(|(_, hint)| [Some(hint.origin), hint.other]).flatten();
        let mut out: Vec<(f64, f64)> = edges.map(|edge| if let Edge::Node(r) = edge { at(r.path, r.node) } else { panic!("{edge:?}") }).collect();
        out.extend(font.masters[1].guides.iter().flat_map(links).map(|link| at(link.shape, link.node)));
        out
    };
    let before = on(&s);
    assert_eq!(before, [(130.0, 530.0), (1190.0, 530.0), (130.0, 530.0)]);
    let own = json!({"glyph": "n", "layer": "m01"});
    let steps = json!([{"command": "path.reverseContours", "params": own}, {"command": "path.removeOverlap", "params": own}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
    assert_eq!(reply["skipped"][0]["why"], "unsure", "{reply}");
    assert_eq!(n(&s).layers[1].shapes.len(), 4);
    assert_eq!(on(&s), before);
}

/// Nodes that no longer pair up are not spoken of when a later step of the same batch took the paths away.
#[test]
fn a_twist_that_a_later_step_takes_away_is_not_named() {
    let bar = |w: f64, h: f64| Path::new(true, [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Node::new(x, y, NodeKind::Line)).into());
    let of = json!({"glyph": "Aacute", "layer": "m01", "segmentLength": 50, "horizontal": 5, "vertical": 5, "seed": 1});
    let rough = json!({"command": "filter.roughen", "params": of});
    let compose = json!({"command": "glyph.createComposite", "params": {"glyphs": ["Aacute"], "layer": "m01"}});
    for (steps, named) in [(json!([rough]), 1), (json!([rough, compose]), 0)] {
        let mut s = with_paths(&[bar(120.0, 240.0), bar(240.0, 120.0)]);
        let drawn = n(&s);
        s.edit("parts", |font| {
            for name in ["A", "acutecomb", "Aacute"] {
                if font.glyph(name).is_none() {
                    font.add_glyph(name, Vec::new(), 500.0)?;
                }
                font.glyph_mut(name)?.layers = drawn.layers.clone();
            }
            Ok(())
        })
        .unwrap();
        let reply = s.execute("command.batch", &json!({"label": "Test", "steps": steps, "everyMaster": true})).unwrap();
        let twisted = reply["apart"].as_array().unwrap().iter().filter(|entry| entry["why"] == "twisted").count();
        assert_eq!(twisted, named, "{reply}");
    }
}

/// Two masters that come out with as many nodes by chance, but not with the same ones, are named, and no mark stays in the font.
#[test]
fn masters_with_other_nodes_at_the_same_places_are_named() {
    let bar = |w: f64, h: f64| Path::new(true, [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| Node::new(x, y, NodeKind::Line)).into());
    for (height, twisted) in [(120.0, true), (236.0, false)] {
        let mut s = with_paths(&[bar(120.0, 240.0), bar(if twisted { 240.0 } else { 118.0 }, height)]);
        let rough = json!({"glyph": "n", "layer": "m01", "segmentLength": 50, "horizontal": 5, "vertical": 5, "seed": 1});
        let (changed, _, reply) = every(&mut s, "filter.roughen", rough);
        assert_eq!(changed, ["m01", "m02"], "{reply}");
        let count = |layer: &Layer| points(layer).len();
        assert_eq!(count(&n(&s).layers[0]), count(&n(&s).layers[1]), "{reply}");
        let named = if twisted { json!([{"glyph": "n", "layer": "m02", "name": "Master 2", "why": "twisted"}]) } else { json!([]) };
        assert_eq!(reply["apart"], named);
        assert!(!json!(n(&s).layers).to_string().contains(super::marks::KEY));
    }
}

/// A counter that reaches over the edge in one master only runs the same way in both afterwards: the one in hand decides.
#[test]
fn a_counter_that_crosses_the_edge_in_one_master_still_matches() {
    let bar = |x: f64, w: f64| Path::new(true, [(x, x), (x + w, x), (x + w, x + w), (x, x + w)].map(|(x, y)| Node::new(x, y, NodeKind::Line)).into());
    for hand in ["m01", "m02"] {
        let mut s = font(2);
        each(&mut s, |nth, layer| {
            let mut counter = bar([50.0, 250.0][nth], 100.0);
            counter.reverse();
            layer.shapes = vec![Shape::Path(bar(0.0, 300.0)), Shape::Path(counter)];
        });
        let (_, _, reply) = every(&mut s, "path.correctPathDirection", json!({"glyph": "n", "layer": hand}));
        let ways = directions(&s);
        assert_eq!(ways[0], ways[1], "{hand}: {reply}");
        assert_eq!(ways[0].iter().filter(|way| **way).count(), if hand == "m01" { 1 } else { 2 }, "{hand}: {reply}");
        let nodes = |nth: usize| -> Vec<Vec<bool>> {
            // Each side by whether it runs to the right.
            let glyph = n(&s);
            let paths = glyph.layers[nth].shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None });
            paths.map(|path| path.nodes.iter().zip(path.nodes.iter().cycle().skip(1)).map(|(a, b)| b.x > a.x).collect()).collect()
        };
        assert_eq!(nodes(0), nodes(1), "{hand}: {reply}");
    }
}

/// Anchors alone make no drawing: a master the glyph has none for gets no empty one.
#[test]
fn anchors_are_not_set_where_nothing_is_drawn() {
    let mut s = font(3);
    s.edit("no Master 3", |f| {
        f.glyph_mut("n")?.layers.truncate(2);
        Ok(())
    })
    .unwrap();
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
        // The new font has an o.
        let mut o = font.glyph_mut("o")?;
        o.layers = drawn.layers.clone();
        o.info.locked = true;
        Ok(())
    })
    .unwrap();
    let steps = json!([{"command": "filter.roundCorners", "params": {"glyphs": ["n", "o"], "layer": "m01", "radius": 10}}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
    assert_eq!(reply["matched"], json!([{"glyph": "n", "layer": "m02"}]), "{reply}");
}

/// What a drawing of [`locks_font`] has: the rectangle and two components, of a glyph that is drawn or of one that has a
/// component itself, or three paths.
#[derive(Clone, Copy, PartialEq)]
enum Parts {
    Components,
    Nested,
    Paths,
}

/// A path with a curve at its right side and a node in the middle of it. Simplify takes that node away, unless the side is
/// drawn `inward`.
fn curved(x: f64, inward: bool) -> Shape {
    let middle = if inward { 60.0 } else { 145.0 };
    let line = |dx: f64, y: f64| Node::new(x + dx, y, NodeKind::Line);
    let off = |dx: f64, y: f64| Node::new(x + dx, y, NodeKind::OffCurve);
    let curve = |dx: f64, y: f64| Node::new(x + dx, y, NodeKind::Curve);
    let mut nodes = vec![line(0.0, 0.0), line(100.0, 0.0), off(130.0, 10.0), off(middle, 30.0), curve(middle, 50.0)];
    nodes[4].smooth = true;
    nodes.extend([off(middle, 70.0), off(130.0, 90.0), curve(100.0, 100.0), line(0.0, 100.0)]);
    Shape::Path(Path::new(true, nodes))
}

/// A clock that is a second later each time it is asked, as the app's clock is between two edits.
pub(super) fn running(s: &mut Session) {
    let now = AtomicI64::new(1_000);
    s.set_clock(Some(Arc::new(move || Some(now.fetch_add(1, Ordering::Relaxed)))));
}

/// Three masters that match, drawn a little apart. `locked` are the masters and the places in the list that are locked there.
fn locks_font(parts: Parts, locked: &[(usize, usize)]) -> Session {
    let mut s = font(3);
    let drawn = n(&s);
    s.edit("bases", |font| {
        for name in ["part", "nested"] {
            font.add_glyph(name, Vec::new(), 500.0)?;
            font.glyph_mut(name)?.layers = drawn.layers.clone();
        }
        for layer in &mut font.glyph_mut("nested")?.layers {
            layer.shapes = vec![Shape::Component(Component::new("part", 5.0, 0.0))];
        }
        if parts == Parts::Paths {
            // One of the paths by itself, for Detect Component.
            font.glyph_mut("part")?.layers.iter_mut().for_each(|layer| layer.shapes = vec![curved(0.0, false)]);
        }
        Ok(())
    })
    .unwrap();
    each(&mut s, |nth, layer| {
        let more = 10.0 * nth as f64;
        let component = |name: &str, x: f64| {
            let mut component = Component::new(name, x + more, 0.0);
            component.info.alignment = Alignment::Disabled;
            Shape::Component(component)
        };
        match parts {
            Parts::Components => layer.shapes.extend([component("part", 300.0), component("part", 600.0)]),
            Parts::Nested => layer.shapes.extend([component("nested", 300.0), component("nested", 600.0)]),
            Parts::Paths => layer.shapes = [0.0, 250.0, 500.0].map(|x| curved(x + more, false)).to_vec(),
        }
        for (at, shape) in layer.shapes.iter_mut().enumerate() {
            let on = locked.contains(&(nth, at));
            match shape {
                Shape::Path(path) => path.info.locked = on,
                Shape::Component(component) => component.info.locked = on,
                _ => {}
            }
        }
    });
    s
}

fn is_locked(shape: &Shape) -> bool {
    match shape {
        Shape::Path(path) => path.info.locked,
        Shape::Component(component) => component.info.locked,
        _ => false,
    }
}

/// How a command treats what is locked.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Treats {
    /// Works on the whole glyph and leaves a locked part alone.
    Whole,
    /// Names the first of the parts and refuses a locked one.
    Named,
    /// Changes it like any other.
    Ignores,
}

/// The table of `Locks`: a part that is locked in one master, in any of them, is left alone in all by a command that respects locks,
/// and by the others in none. The rest changes in every master, all of them still match, no lock is lost or left behind, one undo
/// brings everything back, and a master is in `matched` exactly when it changed.
#[test]
fn what_is_locked_in_one_master_is_locked_in_all() {
    use Parts::{Components, Nested, Paths};
    let commands: Vec<(&str, Value, Parts, Treats)> = vec![
        ("component.decompose", json!({"glyph": "n"}), Components, Treats::Whole),
        ("component.decompose", json!({"glyph": "n", "components": [1]}), Components, Treats::Named),
        ("component.flatten", json!({"glyph": "n"}), Nested, Treats::Whole),
        ("glyph.decomposeGlyph", json!({"glyphs": ["n"]}), Components, Treats::Whole),
        ("transform.mirrorHorizontal", json!({"glyph": "n"}), Components, Treats::Whole),
        ("transform.mirrorHorizontal", json!({"glyph": "n", "shapes": [1]}), Components, Treats::Named),
        ("transform.mirrorVertical", json!({"glyphs": ["n"]}), Components, Treats::Whole),
        ("transform.rotateClockwise", json!({"glyph": "n", "angle": 90}), Components, Treats::Whole),
        ("transform.scale", json!({"glyph": "n", "x": -100, "y": 100}), Components, Treats::Whole),
        ("glyph.addComponent", json!({"glyph": "n", "component": "part"}), Components, Treats::Ignores),
        ("glyph.swapShapes", json!({"glyph": "n", "a": 0, "b": 2}), Components, Treats::Ignores),
        ("edit.delete", json!({"glyph": "n", "points": [[0, 1]]}), Components, Treats::Ignores),
        ("path.simplify", json!({"glyph": "n"}), Paths, Treats::Whole),
        ("path.erase", json!({"glyph": "n", "way": [[-50, 50], [800, 50]], "size": 20}), Paths, Treats::Whole),
        ("path.detectComponent", json!({"glyph": "n", "shapes": [1]}), Paths, Treats::Named),
        (
            "path.setNodes",
            json!({"glyph": "n", "shapes": [1], "nodes": [{"x": 250, "y": 0}, {"x": 400, "y": 0}, {"x": 300, "y": 90}]}),
            Paths,
            Treats::Named,
        ),
        ("path.reverseContours", json!({"glyph": "n", "shapes": [1]}), Paths, Treats::Ignores),
        ("edit.delete", json!({"glyph": "n", "shapes": [1]}), Paths, Treats::Ignores),
        ("filter.roundCorners", json!({"glyphs": ["n"], "radius": 10}), Paths, Treats::Ignores),
    ];
    // The masters and the parts that are locked there: none, one in the master in use, one in another, a different one in two, all
    // in the one in use, all in another, all in each.
    let locked: [&[(usize, usize)]; 7] =
        [&[], &[(0, 1)], &[(1, 1)], &[(0, 1), (1, 2)], &[(0, 1), (0, 2)], &[(1, 1), (1, 2)], &[(0, 1), (0, 2), (1, 1), (1, 2), (2, 1), (2, 2)]];
    for (id, params, parts, treats) in commands {
        for locked in locked {
            let mut s = locks_font(parts, locked);
            running(&mut s);
            s.execute("glyph.setNote", &json!({"glyphs": ["n"], "note": "stamped"})).unwrap();
            let (before, start, was) = (n(&s), undo_steps(&s), Arc::clone(&s.doc().unwrap().font));
            let mut params = params.clone();
            params["layer"] = json!("m01");
            let case = format!("{id} {params}, locked {locked:?}");
            let steps = json!({"steps": [{"command": id, "params": params}], "everyMaster": true});
            let result = s.execute("command.batch", &steps);
            if treats == Treats::Named && locked.contains(&(0, 1)) {
                assert!(result.is_err(), "{case}: refused as with one master");
                assert!(*n(&s) == *before, "{case}");
                continue;
            }
            let reply = result.unwrap_or_else(|e| panic!("{case}: {e}"));
            let after = n(&s);
            let changed: Vec<bool> = before.layers.iter().zip(&after.layers).map(|(a, b)| a != b).collect();
            assert!(changed.iter().all(|one| *one == changed[0]), "{case}: {changed:?} {reply}");
            assert_eq!(reply["matched"].as_array().unwrap().len(), if changed[0] { 2 } else { 0 }, "{case}: {reply}");
            assert_eq!((&reply["skipped"], &reply["apart"]), (&json!([]), &json!([])), "{case}");
            if treats == Treats::Named && locked.iter().any(|(_, at)| *at == 1) {
                assert!(!changed[0], "{case}: it is locked in another master");
            } else {
                // A command for components has nothing left when both are locked; the others have the first path.
                let only_components = matches!(id, "component.decompose" | "component.flatten" | "glyph.decomposeGlyph");
                let free = (1..3).any(|at| !locked.iter().any(|(_, other)| *other == at));
                assert_eq!(changed[0], free || !only_components, "{case}: {reply}");
            }
            for (nth, (was, now)) in before.layers.iter().zip(&after.layers).enumerate() {
                let count = |layer: &Layer| layer.shapes.iter().filter(|shape| is_locked(shape)).count();
                if treats != Treats::Ignores {
                    assert_eq!(count(now), count(was), "{case}: the locks of master {nth}");
                    // Every part that is locked anywhere is there as it was, the locked and the free one alike.
                    for (_, at) in locked {
                        assert!(now.shapes.contains(&was.shapes[*at]), "{case}: part {at} of master {nth}");
                    }
                }
            }
            assert_eq!(undo_steps(&s), start + usize::from(changed[0]), "{case}: no step for nothing");
            if !changed[0] {
                assert!(*after == *before, "{case}: nor another time of the last change");
                assert!(Arc::ptr_eq(&s.doc().unwrap().font, &was), "{case}: nor a font that counts as modified");
            }
            if changed[0] {
                s.execute("edit.undo", &json!({})).unwrap();
                assert!(*n(&s) == *before, "{case}: one undo");
            }
        }
    }
}

/// A lock counts for the masters that match: in one that is built differently it holds nothing back in the others.
#[test]
fn a_lock_in_a_master_that_does_not_match_counts_only_there() {
    let mut s = locks_font(Parts::Components, &[(1, 1)]);
    s.execute("path.insertNode", &json!({"glyph": "n", "layer": "m02", "segment": [0, 1]})).unwrap();
    let (changed, skipped, reply) = every(&mut s, "glyph.decomposeGlyph", json!({"glyphs": ["n"], "layer": "m01"}));
    assert_eq!((changed, skipped), (vec!["m01".into(), "m03".into()], vec![("m02".into(), "shapes".into())]), "{reply}");
    let whole = |layer: &Layer| layer.shapes.iter().all(|shape| matches!(shape, Shape::Path(_)));
    assert_eq!(n(&s).layers.iter().map(whole).collect::<Vec<_>>(), [true, false, true]);
}

/// Decomposing a base glyph with a locked path gives the same lock in every master, and lent locks don't come with it.
#[test]
fn a_lock_that_the_step_makes_stays_in_every_master() {
    for locked in [&[][..], &[(1, 2)]] {
        let mut s = locks_font(Parts::Components, locked);
        s.edit("a locked path", |font| {
            for layer in &mut font.glyph_mut("part")?.layers {
                let Some(Shape::Path(path)) = layer.shapes.first_mut() else { panic!("no path") };
                path.info.locked = true;
            }
            Ok(())
        })
        .unwrap();
        every(&mut s, "glyph.decomposeGlyph", json!({"glyphs": ["n"], "layer": "m01"}));
        let locks = |layer: &Layer| {
            let of = |path: bool| layer.shapes.iter().filter(|shape| is_locked(shape) && matches!(shape, Shape::Path(_)) == path).count();
            (of(true), of(false))
        };
        let found: Vec<(usize, usize)> = n(&s).layers.iter().map(locks).collect();
        assert!(found[0].0 > 0 && found.iter().all(|(paths, _)| *paths == found[0].0), "{locked:?}: {found:?}");
        assert_eq!(found.iter().map(|(_, parts)| *parts).collect::<Vec<_>>(), if locked.is_empty() { [0, 0, 0] } else { [0, 1, 0] });
    }
}

/// The others get only what the step did to the master in hand: where that has nothing to do, one that has keeps it. The other way
/// round it is named.
#[test]
fn a_master_in_hand_that_stays_as_it_is_leaves_the_others_alone() {
    // The masters in which Simplify finds a node to take away.
    let font = |spare: &'static [usize]| {
        let mut s = locks_font(Parts::Paths, &[]);
        each(&mut s, |nth, layer| layer.shapes = [0.0, 250.0].map(|x| curved(x, !spare.contains(&nth))).to_vec());
        s
    };
    let simplify = || json!({"glyph": "n", "layer": "m01"});
    let mut s = font(&[1]);
    running(&mut s);
    let before = n(&s);
    let steps = undo_steps(&s);
    let (changed, skipped, reply) = every(&mut s, "path.simplify", simplify());
    assert_eq!((changed.len(), skipped.len(), &reply["matched"]), (0, 0, &json!([])), "{reply}");
    assert!(*n(&s) == *before && undo_steps(&s) == steps, "no undo step for nothing");

    let mut s = font(&[0, 2]);
    let (changed, skipped, reply) = every(&mut s, "path.simplify", simplify());
    assert_eq!(changed, ["m01", "m03"], "{reply}");
    assert_eq!(skipped, [("m02".to_string(), "refused".to_string())]);
    assert_eq!(reply["apart"][0]["layer"], "m02", "{reply}");
}

pub(super) fn undo_steps(s: &Session) -> usize {
    s.active().unwrap().history.undo.len()
}

/// Of two shapes that are alike, one locked in the master in hand and the other in the next, each keeps its own lock.
#[test]
fn two_shapes_that_are_alike_keep_each_its_lock() {
    let mut s = locks_font(Parts::Components, &[(0, 2), (1, 1)]);
    each(&mut s, |nth, layer| {
        let locked = |at: usize| (nth, at) == (0, 2) || (nth, at) == (1, 1);
        let one = layer.shapes[1].clone();
        for at in [1, 2] {
            layer.shapes[at] = one.clone();
            let Shape::Component(component) = &mut layer.shapes[at] else { panic!("no component") };
            component.info.locked = locked(at);
        }
    });
    let locks = |s: &Session| -> Vec<Vec<bool>> { n(s).layers.iter().map(|layer| layer.shapes.iter().map(is_locked).collect()).collect() };
    let before = locks(&s);
    let (changed, _, reply) = every(&mut s, "transform.mirrorHorizontal", json!({"glyph": "n", "layer": "m01"}));
    assert_eq!((changed.len(), locks(&s)), (3, before), "{reply}");
}

/// A path that is locked in one master gets no node where another one crosses it, in any master, and the other one gets them in all.
#[test]
fn intersections_leave_a_path_alone_that_is_locked_in_another_master() {
    let mut s = font(3);
    each(&mut s, |nth, layer| {
        let square = |at: f64| {
            let corner = |x: f64, y: f64| Node::new(at + x, at + y, NodeKind::Line);
            Path::new(true, vec![corner(0.0, 0.0), corner(100.0, 0.0), corner(100.0, 100.0), corner(0.0, 100.0)])
        };
        let mut second = square(50.0);
        second.info.locked = nth == 1;
        layer.shapes = vec![Shape::Path(square(0.0)), Shape::Path(second)];
    });
    running(&mut s);
    let (changed, skipped, reply) = every(&mut s, "path.findIntersections", json!({"glyph": "n", "layer": "m01"}));
    assert_eq!((changed.len(), skipped.len()), (3, 0), "{reply}");
    for (nth, layer) in n(&s).layers.iter().enumerate() {
        let count = |at: usize| if let Shape::Path(path) = &layer.shapes[at] { path.nodes.len() } else { 0 };
        assert_eq!((count(0), count(1), is_locked(&layer.shapes[1])), (6, 4, nth == 1), "master {nth}: {reply}");
    }
}

/// Only a lock that kept the command from something is given as the reason that nothing changed.
#[test]
fn the_reply_blames_a_lock_only_when_it_was_in_the_way() {
    let cases = [
        ("component.decompose", json!({"components": [1]}), Parts::Components, true),
        ("component.flatten", json!({"components": [1]}), Parts::Nested, true),
        ("component.flatten", json!({"components": [1]}), Parts::Components, false),
        ("glyph.setComponents", json!({"components": ["part"]}), Parts::Components, true),
        ("glyph.setComponents", json!({"components": ["part", "part"]}), Parts::Components, false),
    ];
    for (id, params, parts, locked) in cases {
        let mut s = locks_font(parts, &[(1, 1), (1, 2)]);
        let mut params = params;
        (params["glyph"], params["layer"]) = (json!("n"), json!("m01"));
        let (changed, _, reply) = every(&mut s, id, params.clone());
        assert!(changed.is_empty(), "{id} {params}: {reply}");
        assert_eq!(reply["results"][0]["locked"] == true, locked, "{id} {params}: {reply}");
    }
}

/// An anchor that is added to an empty glyph is one in the masters that had no layer as well, and they are named as changed.
#[test]
fn a_layer_that_gets_only_an_anchor_has_changed() {
    let mut s = font(3);
    s.edit("empty", |font| {
        let mut glyph = font.glyph_mut("n")?;
        glyph.layers.truncate(1);
        glyph.layers[0].shapes.clear();
        Ok(())
    })
    .unwrap();
    let (.., reply) = every(&mut s, "anchor.add", json!({"glyph": "n", "layer": "m01", "name": "top", "x": 0, "y": 700}));
    assert_eq!(reply["matched"], json!([{"glyph": "n", "layer": "m02"}, {"glyph": "n", "layer": "m03"}]), "{reply}");
}

/// Each glyph goes by its own locks: one that is all locked in another master stays in all, one with a locked part changes around it.
#[test]
fn several_glyphs_go_each_by_its_own_locks() {
    let mut s = locks_font(Parts::Components, &[(1, 1), (1, 2)]);
    let drawn = n(&s);
    s.edit("two more", |font| {
        for (name, locked) in [("o", &[1][..]), ("p", &[])] {
            if font.glyph(name).is_none() {
                font.add_glyph(name, Vec::new(), 500.0)?;
            }
            let mut glyph = font.glyph_mut(name)?;
            glyph.layers = drawn.layers.clone();
            for (nth, layer) in glyph.layers.iter_mut().enumerate() {
                for (at, shape) in layer.shapes.iter_mut().enumerate() {
                    let Shape::Component(component) = shape else { continue };
                    component.info.locked = nth == 1 && locked.contains(&at);
                }
            }
        }
        Ok(())
    })
    .unwrap();
    let steps = json!([{"command": "glyph.decomposeGlyph", "params": {"glyphs": ["n", "o", "p"], "layer": "m01"}}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
    for (name, components) in [("n", 2), ("o", 1), ("p", 0)] {
        let glyph = Arc::clone(s.font().unwrap().glyph(name).unwrap());
        for layer in &glyph.layers {
            let count = layer.shapes.iter().filter(|shape| matches!(shape, Shape::Component(_))).count();
            assert_eq!(count, components, "{name} {}: {reply}", layer.id);
        }
    }
    assert_eq!((reply["matched"].as_array().unwrap().len(), &reply["apart"]), (4, &json!([])), "{reply}");
}

/// Steps that name their layers stay on these. Those that match go by the same rules; without `listed` each goes by itself.
#[test]
fn listed_layers_that_match_stay_alike() {
    let layers = json!(["m01", "m02", "m03"]);
    for (every, components) in [(json!("listed"), [1, 1, 1]), (json!(false), [0, 1, 0])] {
        let mut s = locks_font(Parts::Components, &[(1, 1)]);
        let steps = json!([{"command": "glyph.decomposeGlyph", "params": {"glyphs": ["n"], "layers": layers}}]);
        let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": every})).unwrap();
        let count = |layer: &Layer| layer.shapes.iter().filter(|shape| matches!(shape, Shape::Component(_))).count();
        assert_eq!(n(&s).layers.iter().map(count).collect::<Vec<_>>(), components, "{every}: {reply}");
    }
    let mut s = locks_font(Parts::Components, &[]);
    let before = n(&s);
    let steps = json!([{"command": "glyph.decomposeGlyph", "params": {"glyphs": ["n"], "layers": ["m01", "m03"]}}]);
    s.execute("command.batch", &json!({"steps": steps, "everyMaster": "listed"})).unwrap();
    assert!(n(&s).layers[1] == before.layers[1], "it goes to no layer that is not named");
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

    // After a batch for chosen masters it goes to all when that was for all, else to one.
    let chosen: [(&[&str], usize); 3] = [(&["m01"], 1), (&["m01", "m02"], 1), (&["m01", "m02", "m03"], 3)];
    for (layers, count) in chosen {
        s.execute("edit.undo", &json!({})).unwrap();
        let steps = json!([{"command": "filter.roundCorners", "params": {"glyphs": ["n"], "layers": layers, "radius": 10}}]);
        s.execute("command.batch", &json!({"steps": steps, "everyMaster": false})).unwrap();
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(every(&mut s, "filter.repeatLastFilter", json!({"glyph": "n", "layer": "m01"})).0.len(), count, "{layers:?}");

        // Another step for the other masters makes no difference to where the filter went.
        s.execute("edit.undo", &json!({})).unwrap();
        let steps = json!([
            {"command": "path.reverseContours", "params": {"glyphs": ["n"], "layers": ["m01", "m02", "m03"]}},
            {"command": "filter.roundCorners", "params": {"glyphs": ["n"], "layers": layers, "radius": 10}},
        ]);
        s.execute("command.batch", &json!({"steps": steps, "everyMaster": "listed"})).unwrap();
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(every(&mut s, "filter.repeatLastFilter", json!({"glyph": "n", "layer": "m01"})).0.len(), count, "listed {layers:?}");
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
            let mut glyph = Glyph::clone(&drawn);
            glyph.name.clone_from(name);
            glyph.unicodes.clear();
            // Appended as they are: a new index for each would take minutes.
            font.glyphs.push(glyph);
        }
        Ok(())
    })
    .unwrap();
    let steps = json!([{"command": "transform.mirrorHorizontal", "params": {"glyphs": names, "layer": "m01"}}]);
    let reply = s.execute("command.batch", &json!({"steps": steps, "everyMaster": true})).unwrap();
    assert_eq!(reply["matched"].as_array().unwrap().len(), 2 * names.len());
    assert_eq!(reply["skipped"], json!([]));
}
