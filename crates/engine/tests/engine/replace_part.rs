//! `component.replaceInGlyphs`: which glyphs take the new part and which stay as they are, on a font whose two masters
//! differ.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Background, Component, Font, Layer, Shape};
use glyphcraft_testkit::{rect, snapshot, temp_dir};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn run_err(s: &mut Session, id: &str, p: Value) -> String {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} succeeded")).to_string();
    assert_eq!(snapshot(s), before, "{id} {p} failed but changed the session");
    e
}

/// The components of a glyph's layer of master `id`: name, offset, hand-placed.
fn parts(s: &Session, glyph: &str, id: &str) -> Vec<(String, f64, f64)> {
    let l = s.font().unwrap().glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap();
    l.shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Component(c) => {
                let t = c.affine().as_coeffs();
                Some((c.glyph.clone(), t[4], t[5]))
            }
            _ => None,
        })
        .collect()
}

fn add(f: &mut Font, name: &str, anchors: &[[(&str, f64, f64); 2]]) {
    f.add_glyph(name, Vec::new(), 500.0).unwrap();
    for (i, layer) in f.glyph_mut(name).unwrap().layers.iter_mut().enumerate() {
        for both in anchors {
            let (anchor, x, y) = both[i];
            layer.anchors.push(Anchor::new(anchor, x, y));
        }
    }
}

/// Two masters. The letter `base` and its form `base.alt` have `top`, `base.bare` has none. The marks `acute` and
/// `acute.alt` attach by `_top`, `dot` by nothing. `aligned` and `held` are `base` with `acute`, `held` with the accent
/// moved by hand in the second master only, `locked` is locked.
fn session() -> (Session, [String; 2]) {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({}));
    run(&mut s, "font.master.add", json!({"name": "Bold"}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    s.edit("fixture", |f| {
        let top = [("top", 250.0, 500.0), ("top", 260.0, 520.0)];
        let under = [("_top", 0.0, 500.0), ("_top", 0.0, 520.0)];
        add(f, "base", &[top]);
        add(f, "base.alt", &[[("top", 270.0, 500.0), ("top", 290.0, 520.0)]]);
        add(f, "base.bare", &[]);
        add(f, "acute", &[under]);
        add(f, "acute.alt", &[[("_top", 10.0, 500.0), ("_top", 20.0, 520.0)]]);
        add(f, "dot", &[]);
        for name in ["aligned", "held", "locked"] {
            add(f, name, &[]);
            for layer in f.glyph_mut(name).unwrap().layers.iter_mut() {
                layer.shapes.push(Shape::Component(Component::new("base", 0.0, 0.0)));
                layer.shapes.push(Shape::Component(Component::new("acute", 0.0, 0.0)));
            }
        }
        Ok(())
    })
    .unwrap();
    for (name, stem) in [("base", 200.0), ("base.alt", 210.0), ("base.bare", 190.0), ("acute", 20.0), ("acute.alt", 25.0), ("dot", 30.0)] {
        for (id, wider) in ids.iter().zip([0.0, 30.0]) {
            run(&mut s, "path.addPath", json!({"glyph": name, "layer": id, "nodes": rect(0.0, 0.0, stem + wider, 100.0)}));
        }
    }
    run(&mut s, "component.disableAutomaticAlignment", json!({"glyph": "held", "layer": ids[1], "components": [1]}));
    run(&mut s, "component.move", json!({"glyph": "held", "layer": ids[1], "components": [1], "dx": 33, "dy": 7}));
    run(&mut s, "glyph.toggleLocked", json!({"glyphs": ["locked"], "locked": true}));
    (s, [ids[0].clone(), ids[1].clone()])
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|v| v.get("glyph").unwrap_or(v).as_str().unwrap()).collect()
}

#[test]
fn every_user_takes_the_new_part_or_stays_whole() {
    // (from, to, changed, left as they are)
    let table: [(&str, &str, &[&str], &[&str]); 5] = [
        ("acute", "acute.alt", &["aligned", "held"], &["locked"]),
        // No `_top`: the aligned accent would fall off, the one moved by hand in Bold is still aligned in Regular.
        ("acute", "dot", &[], &["aligned", "held", "locked"]),
        ("base", "base.alt", &["aligned", "held"], &["locked"]),
        // No `top` for the accent to stand on.
        ("base", "base.bare", &[], &["aligned", "held", "locked"]),
        // A glyph would contain itself.
        ("base", "aligned", &[], &["aligned", "held", "locked"]),
    ];
    for (from, to, changed, left) in table {
        let (mut s, ids) = session();
        let before: Vec<_> = ["aligned", "held", "locked"].map(|g| ids.clone().map(|id| parts(&s, g, &id))).to_vec();
        let out = run(&mut s, "component.replaceInGlyphs", json!({"from": from, "to": to}));
        let mut taken = names(&out["glyphs"]);
        let mut skipped = names(&out["skipped"]);
        taken.sort_unstable();
        skipped.sort_unstable();
        // `aligned` into `aligned` is its own case: `held` can hold it.
        if to == "aligned" {
            assert!(skipped.contains(&"aligned"), "{out}");
            continue;
        }
        assert_eq!((taken.as_slice(), skipped.as_slice()), (changed, left), "{from} to {to}: {out}");
        for (name, was) in ["aligned", "held", "locked"].iter().zip(before) {
            for (id, was) in ids.iter().zip(was) {
                let now = parts(&s, name, id);
                if left.contains(name) {
                    assert_eq!(now, was, "{name} {from} to {to}");
                } else {
                    assert!(now.iter().all(|(n, ..)| n != from) && now.iter().any(|(n, ..)| n == to), "{name} {now:?}");
                }
            }
        }
    }
}

#[test]
fn a_part_placed_by_hand_keeps_its_place_and_an_aligned_one_is_placed_again() {
    let (mut s, ids) = session();
    let by_hand = parts(&s, "held", &ids[1])[1].clone();
    let aligned = parts(&s, "aligned", &ids[0])[1].clone();
    run(&mut s, "component.replaceInGlyphs", json!({"from": "acute", "to": "acute.alt"}));
    assert_eq!(parts(&s, "held", &ids[1])[1], ("acute.alt".to_string(), by_hand.1, by_hand.2));
    assert_eq!(parts(&s, "aligned", &ids[0])[1], ("acute.alt".to_string(), aligned.1 - 10.0, aligned.2));
}

#[test]
fn replace_is_one_step_and_survives_saving() {
    let (mut s, ids) = session();
    let before = s.font().unwrap().clone();
    let steps = s.doc().unwrap().history.undo.len();
    run(&mut s, "component.replaceInGlyphs", json!({"from": "acute", "to": "acute.alt", "glyphs": ["aligned"]}));
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
    assert_eq!(parts(&s, "held", &ids[0])[1].0, "acute", "only the listed glyphs");
    let after = ids.clone().map(|id| parts(&s, "aligned", &id));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap(), &before);
    run(&mut s, "edit.redo", json!({}));
    let path = temp_dir("replace-part").join("f.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let mut opened = Session::new();
    run(&mut opened, "file.open", json!({"path": path}));
    assert_eq!(ids.map(|id| parts(&opened, "aligned", &id)), after);
}

#[test]
fn a_corner_is_replaced_only_by_a_corner_that_sits_the_same_way() {
    let (mut s, ids) = session();
    s.edit("corners", |f| {
        let origin = [("origin", 0.0, 0.0), ("origin", 0.0, 0.0)];
        add(f, "_corner.one", &[origin]);
        add(f, "_corner.two", &[origin]);
        add(f, "_corner.loose", &[]);
        add(f, "stem", &[]);
        Ok(())
    })
    .unwrap();
    for id in &ids {
        for name in ["_corner.one", "_corner.two", "_corner.loose"] {
            let nodes = json!([{"x": 0, "y": 50}, {"x": -50, "y": 50}, {"x": -50, "y": 0}, {"x": 25, "y": 0}]);
            run(&mut s, "path.addPath", json!({"glyph": name, "layer": id, "nodes": nodes, "closed": false}));
        }
        run(&mut s, "path.addPath", json!({"glyph": "stem", "layer": id, "nodes": rect(100.0, 0.0, 400.0, 500.0)}));
        run(&mut s, "cornerComponent.add", json!({"glyph": "stem", "layer": id, "points": [[0, 0]], "corner": "_corner.one"}));
    }
    let used = |s: &Session| -> Vec<Value> {
        let layers = &s.font().unwrap().glyph("stem").unwrap().layers;
        layers.iter().flat_map(|l| &l.info.hints).map(|h| serde_json::to_value(h).unwrap()).collect()
    };
    for to in ["_corner.loose", "base"] {
        let before = used(&s);
        let out = run(&mut s, "component.replaceInGlyphs", json!({"from": "_corner.one", "to": to}));
        assert_eq!(names(&out["skipped"]), ["stem"], "{to}: {out}");
        assert_eq!(used(&s), before);
    }
    // An old version of the new corner has the old one, and would become a corner of itself.
    s.edit("kept", |f| {
        let hints = f.glyph("stem").unwrap().layers[0].info.hints.clone();
        let mut kept = Layer::new(ids[0].as_str(), 500.0);
        (kept.id, kept.info.hints) = ("kept".to_string(), hints);
        f.glyph_mut("_corner.two").unwrap().layers.push(kept);
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "component.replaceInGlyphs", json!({"from": "_corner.one", "to": "_corner.two"}));
    assert_eq!((names(&out["glyphs"]), names(&out["skipped"])), (vec!["stem"], vec!["_corner.two"]), "{out}");
    assert!(used(&s).iter().all(|h| h.to_string().contains("_corner.two")), "{:?}", used(&s));
}

#[test]
fn replace_refuses_what_names_nothing() {
    let (mut s, _) = session();
    for call in [
        json!({"from": "acute", "to": "nosuch"}),
        json!({"from": "acute", "to": "acute"}),
        json!({"from": "nosuch", "to": "acute"}),
        json!({"from": "acute", "to": "dot", "glyphs": ["nosuch"]}),
    ] {
        run_err(&mut s, "component.replaceInGlyphs", call);
    }
    let none = run_err(&mut s, "component.replaceInGlyphs", json!({"from": "acute", "to": "dot", "glyphs": []}));
    assert!(none.contains("`glyphs` is empty"), "{none}");
}

/// `nest` is `base` alone and `over` is `nest` with an accent on the `top` that `nest` has from `base`.
#[test]
fn a_part_stays_where_a_glyph_built_with_its_user_would_lose_its_anchor() {
    for (to, taken) in [("base.alt", true), ("base.bare", false)] {
        let (mut s, ids) = session();
        s.edit("nested", |f| {
            for (name, parts) in [("nest", &["base"][..]), ("over", &["nest", "acute"][..])] {
                add(f, name, &[]);
                for layer in f.glyph_mut(name).unwrap().layers.iter_mut() {
                    layer.shapes = parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
                }
            }
            Ok(())
        })
        .unwrap();
        let out = run(&mut s, "component.replaceInGlyphs", json!({"from": "base", "to": to, "glyphs": ["nest"]}));
        assert_eq!(parts(&s, "nest", &ids[1])[0].0, if taken { to } else { "base" }, "{out}");
        if taken {
            assert_eq!(parts(&s, "over", &ids[1])[1], ("acute".to_string(), 290.0, 0.0), "the accent follows");
        } else {
            let reason = out["skipped"][0]["reason"].as_str().unwrap();
            assert!(reason.contains("`acute` in `over`") && reason.contains("`top`"), "{reason}");
        }
    }
}

#[test]
fn layers_nobody_draws_from_change_unchecked_and_a_pinned_layer_has_to_be_there() {
    let (mut s, ids) = session();
    s.edit("layers", |f| {
        let part = || Shape::Component(Component::new("acute", 0.0, 0.0));
        let kept = |shapes: Vec<Shape>| {
            let mut layer = Layer::new(ids[1].as_str(), 500.0);
            (layer.id, layer.shapes) = ("kept".to_string(), shapes);
            layer
        };
        for name in ["old", "behind", "pinned"] {
            add(f, name, &[]);
        }
        f.glyph_mut("old").unwrap().layers.push(kept(vec![Shape::Component(Component::new("base", 0.0, 0.0)), part()]));
        f.glyph_mut("behind").unwrap().layers[1].info.background = Some(Background { shapes: vec![part()], ..Background::default() });
        f.glyph_mut("acute").unwrap().layers.push(kept(Vec::new()));
        let mut pinned = Component::new("acute", 0.0, 0.0);
        pinned.info.master_id = Some("kept".to_string());
        f.glyph_mut("pinned").unwrap().layers[1].shapes = vec![Shape::Component(pinned)];
        Ok(())
    })
    .unwrap();
    // `dot` has no anchor for the accent to stand by, which counts only where the font draws from.
    let out = run(&mut s, "component.replaceInGlyphs", json!({"from": "acute", "to": "dot"}));
    assert_eq!(names(&out["glyphs"]), ["old", "behind"], "{out}");
    let font = s.font().unwrap();
    let part = |shape: &Shape| if let Shape::Component(c) = shape { c.glyph.clone() } else { String::new() };
    assert_eq!(font.glyph("old").unwrap().layers[2].shapes.iter().map(part).collect::<Vec<_>>(), ["base", "dot"]);
    assert_eq!(part(&font.glyph("behind").unwrap().layers[1].info.background.as_ref().unwrap().shapes[0]), "dot");
    let reason = |out: &Value| {
        let skipped = out["skipped"].as_array().unwrap().iter().find(|l| l["glyph"] == "pinned").cloned();
        skipped.unwrap()["reason"].as_str().unwrap().to_string()
    };
    assert!(reason(&out).contains("is drawn from"), "{out}");
}

/// The accent stands on the `top` of `hat`, in `stack` and through `inner` in `outer`. `base` below has one too, on which it
/// would drop.
#[test]
fn a_part_that_no_longer_offers_the_anchor_is_refused_though_another_one_has_it() {
    for (host, user) in [("stack", "stack"), ("inner", "outer")] {
        for (to, taken) in [("hat.bare", false), ("hat.high", true)] {
            let (mut s, ids) = session();
            s.edit("stacked", |f| {
                let under = [("_top", 0.0, 500.0), ("_top", 0.0, 520.0)];
                add(f, "hat", &[under, [("top", 0.0, 600.0), ("top", 0.0, 620.0)]]);
                add(f, "hat.bare", &[under]);
                add(f, "hat.high", &[under, [("top", 0.0, 650.0), ("top", 0.0, 680.0)]]);
                let glyphs = [("stack", &["base", "hat", "acute"][..]), ("inner", &["base", "hat"][..]), ("outer", &["inner", "acute"][..])];
                for (name, parts) in glyphs {
                    add(f, name, &[]);
                    for layer in f.glyph_mut(name).unwrap().layers.iter_mut() {
                        layer.shapes = parts.iter().map(|part| Shape::Component(Component::new(*part, 0.0, 0.0))).collect();
                    }
                }
                Ok(())
            })
            .unwrap();
            for name in ["hat", "hat.bare", "hat.high"] {
                for id in &ids {
                    run(&mut s, "path.addPath", json!({"glyph": name, "layer": id, "nodes": rect(0.0, 510.0, 40.0, 590.0)}));
                }
            }
            let height = |s: &Session| ids.clone().map(|id| parts(s, user, &id).last().unwrap().2);
            assert_eq!(height(&s), [100.0, 100.0], "{user}");
            let out = run(&mut s, "component.replaceInGlyphs", json!({"from": "hat", "to": to, "glyphs": [host]}));
            assert_eq!(names(&out["skipped"]).is_empty(), taken, "{host} {to}: {out}");
            assert_eq!(height(&s), if taken { [150.0, 160.0] } else { [100.0, 100.0] }, "{host} {to}");
            if !taken {
                let reason = out["skipped"][0]["reason"].as_str().unwrap();
                assert!(reason.contains("`acute`") && reason.contains("on `top` of `base` instead"), "{reason}");
            }
        }
    }
}
