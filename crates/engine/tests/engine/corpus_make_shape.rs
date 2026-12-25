//! Measure: the drawn serifs and stroke ends of a real font, each made into a shared shape (`cornerComponent.fromSelection`,
//! `capComponent.fromSelection`) and compared with the drawing in every layer. The places are those that `glyph.shapePlaces`
//! calls a drawing of its own. The comparison is this file's own and not that of the command.
//!
//! `GLYPHCRAFT_FONT=<a font with drawn serifs> cargo test --release -p glyphcraft-engine --test engine corpus_make_shape:: --
//! --ignored --nocapture`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::time::Instant;

use glyphcraft_engine::Session;
use glyphcraft_geom::Piece;
use glyphcraft_model::attach::fit_layer;
use glyphcraft_model::{Font, Shape};
use serde_json::{Value, json};

/// Places looked at along each piece of an outline. The command looks at others, so a little more than its 1 unit can be found.
const SAMPLES: usize = 33;
const MOST: f64 = 1.05;

/// What each layer of a glyph draws, its shapes fitted in.
fn drawn(font: &Font, glyph: &str) -> Vec<(String, Vec<Piece>)> {
    let pieces = |shapes: &[Shape]| -> Vec<Piece> {
        let paths = shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None });
        paths.flat_map(|p| p.segments()).flat_map(|s| s.pieces).collect()
    };
    let layers = font.glyph(glyph).unwrap().layers.iter();
    layers.map(|l| (l.id.clone(), fit_layer(font, l).unwrap().map_or_else(|| pieces(&l.shapes), |fit| pieces(&fit.shapes)))).collect()
}

/// The largest distance from a point of `from` to `to`.
fn off(from: &[Piece], to: &[Piece]) -> f64 {
    let own = from.iter().filter(|p| !to.contains(p));
    let points = own.flat_map(|p| (0..=SAMPLES).map(move |i| p.eval(i as f64 / SAMPLES as f64)));
    points.map(|p| to.iter().filter_map(|piece| piece.nearest(p)).map(|n| n.0).fold(f64::INFINITY, f64::min)).fold(0.0, f64::max)
}

/// The on-curve nodes from the first to the last one of the drawings of a place.
fn selection(font: &Font, glyph: &str, layer: &str, drawings: &[Value]) -> Vec<Value> {
    let node = |v: &Value| v[1].as_u64().unwrap() as usize;
    let shape = drawings[0]["first"][0].as_u64().unwrap() as usize;
    let (first, last) = (node(&drawings[0]["first"]), node(&drawings.last().unwrap()["last"]));
    let Shape::Path(path) = &font.glyph(glyph).unwrap().layer(layer).unwrap().shapes[shape] else { panic!("no path") };
    let len = path.nodes.len();
    let count = (last + len - first) % len + 1;
    (0..count).map(|k| (first + k) % len).filter(|n| path.nodes[*n].on_curve()).map(|n| json!([shape, n])).collect()
}

#[test]
#[ignore = "needs a font with drawn serifs"]
fn the_drawn_serifs_of_a_real_font_become_shapes_and_look_the_same() {
    let path = std::env::var("GLYPHCRAFT_FONT").expect("GLYPHCRAFT_FONT names the font");
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path})).unwrap();
    let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    let probes = [
        ("cornerComponent.fromSelection", "_corner.probe", 1, vec![(0, 40), (-40, 0), (5, 0)]),
        ("capComponent.fromSelection", "_cap.probe", 2, vec![(0, 0), (0, -5), (100, -5), (100, 0)]),
    ];
    for (id, probe, corners, nodes) in probes {
        s.execute("glyph.newGlyph", &json!({"name": probe})).unwrap();
        let nodes: Vec<Value> = nodes.iter().map(|(x, y)| json!({"x": x, "y": y, "type": "line"})).collect();
        for master in &masters {
            s.execute("path.addPath", &json!({"glyph": probe, "layer": master, "closed": false, "nodes": nodes})).unwrap();
        }
        let begin = Instant::now();
        let (mut made, mut linked, mut worst) = (Vec::new(), 0, (0.0f64, String::new()));
        let mut refused: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for height in ["baseline", "xHeight", "ascender", "capHeight"] {
            let r = s.execute("glyph.shapePlaces", &json!({"shape": probe, "height": height})).unwrap();
            for g in r["glyphs"].as_array().unwrap() {
                let glyph = g["glyph"].as_str().unwrap();
                for place in g["places"].as_array().unwrap() {
                    // A cap needs a drawing at both corners to be all that is drawn at the end.
                    let Some(drawings) = place.get("drawings").and_then(Value::as_array).filter(|d| d.len() == corners) else { continue };
                    let layer = place["layers"][0]["layer"].as_str().unwrap();
                    let points = selection(s.font().unwrap(), glyph, layer, drawings);
                    let before = drawn(s.font().unwrap(), glyph);
                    let what = format!("{glyph} {height} {}", place["side"].as_str().unwrap());
                    match s.execute(id, &json!({"glyph": glyph, "layer": layer, "points": points})) {
                        Err(e) => refused.entry(e.to_string()).or_default().push(what),
                        Ok(r) => {
                            for ((layer, was), (_, now)) in before.iter().zip(&drawn(s.font().unwrap(), glyph)) {
                                let d = off(was, now).max(off(now, was));
                                assert!(d <= MOST, "{what}, layer {layer}: {d} units different");
                                if d > worst.0 {
                                    worst = (d, format!("{what}, layer {layer}"));
                                }
                            }
                            linked += r["linked"].as_u64().unwrap();
                            made.push(what);
                            s.execute("edit.undo", &json!({})).unwrap();
                        }
                    }
                }
            }
        }
        println!(
            "\n{id}, {} masters, {:?}: {} made, {linked} more linked, at most {} units off ({})",
            masters.len(),
            begin.elapsed(),
            made.len(),
            worst.0,
            worst.1
        );
        println!("  made: {}", made.iter().take(60).cloned().collect::<Vec<_>>().join(", "));
        for (why, places) in refused {
            println!("  {why} ({}): {}", places.len(), places.iter().take(20).cloned().collect::<Vec<_>>().join(", "));
        }
        assert!(corners > 1 || !made.is_empty(), "no serif of the font became a shape");
    }
}
