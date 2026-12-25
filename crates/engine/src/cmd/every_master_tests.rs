//! `everyMaster` of `command.batch` over the states a glyph can be in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_model::{Axis, Glyph};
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
            let glyphcraft_model::Shape::Path(path) = &mut layer.shapes[0] else { panic!("no path") };
            let mut handle = path.nodes[1].clone();
            handle.kind = glyphcraft_model::NodeKind::OffCurve;
            let other = handle.clone();
            path.nodes[2].kind = glyphcraft_model::NodeKind::Curve;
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
        assert_eq!(reply["skipped"].as_array().unwrap().len(), skips, "{reply}");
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
