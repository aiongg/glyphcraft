//! Measures the check of `every_master_between` (SYNC.2).
#![allow(clippy::all, clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::io::Write as _;
use std::sync::Arc;
use std::time::Instant;

use glyphcraft_model::{Font, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

use super::between::{Pair, Step, far, halfway, made_halfway, outlines};
use super::made_up::{self, Rng};
use super::order::{Guide, spots};
use super::*;
use crate::Session;

fn commands(layer: &Layer) -> Vec<(&'static str, Value)> {
    let paths: Vec<usize> = (0..layer.shapes.len()).filter(|at| matches!(layer.shapes[*at], Shape::Path(_))).collect();
    let last = paths.last().copied().unwrap_or(0);
    let mut out = vec![
        ("filter.offsetCurve", json!({"horizontal": 10, "vertical": 10})),
        ("filter.offsetCurve", json!({"horizontal": -8, "vertical": -8})),
        ("path.removeOverlap", json!({})),
        ("filter.roundCorners", json!({"radius": 15})),
        ("path.eraseOpenCorners", json!({})),
        ("filter.extrude", json!({"offset": 30, "angle": 30})),
        ("filter.hatchOutline", json!({"stepWidth": 40, "strokeWidth": 10})),
    ];
    if paths.len() > 1 {
        out.push(("transform.booleanSubtract", json!({"shapes": [last]})));
        out.push(("transform.booleanIntersect", json!({"shapes": [last]})));
    }
    out
}

struct Out(Vec<Value>);

fn svg(layer: &Layer) -> String {
    [true, false].into_iter().flat_map(|closed| outlines(layer, closed).unwrap_or_default()).map(|p| p.to_svg()).collect::<Vec<_>>().join(" ")
}

/// How far a node is from where it belongs by the outline before the step, at most.
fn off(own: &Layer, other: &Layer, guide: &Guide) -> f64 {
    let mut far = 0.0f64;
    for pair in own.shapes.iter().zip(&other.shapes) {
        let (Shape::Path(a), Shape::Path(b)) = pair else { continue };
        for (a, b) in spots(a).into_iter().zip(spots(b)) {
            far = far.max(guide.at(a).distance(b));
        }
    }
    far
}

fn nodes(layer: &Layer) -> Vec<usize> {
    layer.shapes.iter().map(|s| if let Shape::Path(p) = s { p.nodes.len() } else { 0 }).collect()
}

fn one(s: &mut Session, font: &Arc<Font>, set: &str, name: &str, own_id: &str, rng: &mut Rng, out: &mut Out) {
    let glyph = font.glyph(name).unwrap().clone();
    let own = layer_of(&glyph, own_id).unwrap().clone();
    if glyph.info.locked || !own.shapes.iter().any(|s| matches!(s, Shape::Path(_))) {
        return;
    }
    for (nth, (id, params)) in commands(&own).into_iter().enumerate() {
        let mut params = params;
        params["glyph"] = json!(name);
        params["layer"] = json!(own_id);
        let batch = json!({"steps": [{"command": id, "params": params}], "everyMaster": true});
        let mut run = |trust: bool| {
            put_font(s, font).unwrap();
            marks::TRUST.set(trust);
            let from = Instant::now();
            let reply = s.execute("command.batch", &batch);
            marks::TRUST.set(false);
            (reply, from.elapsed().as_secs_f64() * 1e3, s.font().unwrap().glyph(name).unwrap().clone())
        };
        let (Ok(reply), took, _) = run(false) else { continue };
        let (Ok(_), _, after) = run(true) else { continue };
        let own_after = layer_of(&after, own_id).unwrap().clone();
        if own_after.shapes == own.shapes {
            continue;
        }
        let said = |id: &str| -> String {
            for key in ["skipped", "apart"] {
                if let Some(e) = reply[key].as_array().into_iter().flatten().find(|e| e["layer"] == json!(id)) {
                    return e["why"].as_str().unwrap_or("?").to_string();
                }
            }
            "ok".into()
        };
        let others: Vec<Layer> = blends_with(&glyph, &own).filter(|o| differs(o, &own, false).is_none()).cloned().collect();
        for other in others {
            let Some(other_after) = layer_of(&after, &other.id) else { continue };
            let said = said(&other.id);
            let mut line = json!({"set": set, "glyph": name, "own": own_id, "other": other.id, "command": format!("{id} {nth}"), "said": said, "batch_ms": took});
            if differs(other_after, &own_after, false).is_some() {
                line["match"] = json!(false);
                out.0.push(line);
                continue;
            }
            let pair = Pair { glyph: name.to_string(), own: own_id.to_string(), other: other.id.clone() };
            let step = Step { id: id.to_string(), params: params.as_object().unwrap().clone() };
            let with = |layer: &Layer| {
                let mut now = Font::clone(font);
                {
                    let mut to = now.glyph_mut(name).unwrap();
                    *to.layers.iter_mut().find(|l| l.id == own_id).unwrap() = own_after.clone();
                    *to.layers.iter_mut().find(|l| l.id == other.id).unwrap() = layer.clone();
                }
                Arc::new(now)
            };
            // The number with one run, and with the second one that is made for what is further than half a unit.
            put_font(s, &with(other_after)).unwrap();
            let from = Instant::now();
            let once = far_at(f64::INFINITY, s, font, &step, &pair);
            line["ms"] = json!(from.elapsed().as_secs_f64() * 1e3);
            let found = if once.is_some_and(|far| far > 0.5) { far_at(0.5, s, font, &step, &pair) } else { once };
            let ran_layer = made_halfway(s, font, &step, own_id, &[&pair]).unwrap().remove(0);
            let guide = Guide::new(&own, &other);
            line["match"] = json!(true);
            line["once"] = json!(once);
            line["found"] = json!(found);
            line["off"] = json!(off(&own_after, other_after, &guide));
            line["nodes"] = json!([nodes(&own_after), ran_layer.as_ref().map(nodes)]);
            let dump = |b: &Layer| {
                json!([
                    svg(&own_after),
                    svg(b),
                    svg(&halfway(&own_after, b)),
                    ran_layer.as_ref().map(svg).unwrap_or_default(),
                    svg(&own),
                    svg(&other)
                ])
            };
            line["svg"] = dump(other_after);
            out.0.push(line.clone());
            // The same, spoilt: a list that begins at another node, or two paths that change places.
            if said != "ok" || found.is_none_or(|far| far > 0.7) {
                continue;
            }
            let mut spoilt: Vec<(String, Layer)> = Vec::new();
            for (at, shape) in other_after.shapes.iter().enumerate() {
                let Shape::Path(path) = shape else { continue };
                if path.closed {
                    let turns: Vec<usize> = (1..path.nodes.len())
                        .filter(|by| {
                            let mut turned = path.clone();
                            turned.nodes.rotate_left(*by);
                            path.same_structure(&turned) && path.nodes[path.start()].on_curve() && {
                                let first = path.from_start().next().unwrap().point();
                                turned.from_start().next().unwrap().point() != first
                            }
                        })
                        .collect();
                    if let Some(by) = rng.pick(&turns) {
                        let mut layer = other_after.clone();
                        if let Shape::Path(path) = &mut layer.shapes[at] {
                            path.nodes.rotate_left(by);
                        }
                        spoilt.push((format!("turn {at} by {by}"), layer));
                    }
                }
                let like = (at + 1..other_after.shapes.len()).find(|b| matches!(&other_after.shapes[*b], Shape::Path(b) if b.same_structure(path)));
                if let Some(b) = like {
                    let mut layer = other_after.clone();
                    layer.shapes.swap(at, b);
                    spoilt.push((format!("swap {at} {b}"), layer));
                }
            }
            for _ in 0..2 {
                if spoilt.is_empty() {
                    break;
                }
                let (how, layer) = spoilt.remove(rng.below(spoilt.len()));
                put_font(s, &with(&layer)).unwrap();
                let found = far_at(0.5, s, font, &step, &pair);
                let mut line = line.clone();
                line["said"] = json!("spoilt");
                line["how"] = json!(how);
                line["found"] = json!(found);
                line["off"] = json!(off(&own_after, &layer, &guide));
                line["svg"] = dump(&layer);
                out.0.push(line);
            }
        }
    }
}

/// Letters of overlapping parts, each part given for a light and a bold drawing.
fn letters(rng: &mut Rng) -> [Vec<Shape>; 2] {
    let (h, w) = (700.0, 240.0 + 20.0 * rng.below(16) as f64);
    let stems = [60.0 + 4.0 * rng.below(10) as f64, 110.0 + 10.0 * rng.below(11) as f64];
    let thins = [30.0 + 4.0 * rng.below(10) as f64, 45.0 + 10.0 * rng.below(8) as f64];
    let widths = [w, w + 10.0 * rng.below(15) as f64];
    let kind = rng.below(12);
    let ser = 20.0 + 10.0 * rng.below(5) as f64;
    let mix = rng.below(1000);
    let draw = |at: usize| -> Vec<Shape> {
        let (s, t, w) = (stems[at], thins[at], widths[at]);
        let bar = |x: f64, y: f64, w: f64, h: f64| vec![(x + w, y), (x + w, y + h), (x, y + h), (x, y)];
        let slant = |x0: f64, y0: f64, x1: f64, y1: f64, w: f64| vec![(x0 + w, y0), (x1 + w, y1), (x1, y1), (x0, y0)];
        let left = 60.0;
        let right = left + w - s;
        let mid = left + (w - s) / 2.0;
        let mut out = match kind {
            // I with serifs, and with ends on them.
            0 => vec![
                bar(mid, 0.0, s, h),
                bar(left, 0.0, w, t),
                bar(left, h - t, w, t),
                bar(left, 0.0, t * 0.6, t + 40.0),
                bar(left + w - t * 0.6, 0.0, t * 0.6, t + 40.0),
            ],
            1 => vec![bar(mid, 0.0, s, h), bar(left, 0.0, w, t), bar(left, h - t, w, t)],
            // E, F
            2 => vec![bar(left, 0.0, s, h), bar(left, 0.0, w, t), bar(left, h - t, w, t), bar(left, h / 2.0 - t / 2.0, w * 0.8, t)],
            3 => vec![bar(left, 0.0, s, h), bar(left, h - t, w, t), bar(left, h / 2.0 - t / 2.0, w * 0.8, t)],
            // H, with serifs
            4 => vec![bar(left, 0.0, s, h), bar(right, 0.0, s, h), bar(left, h / 2.0 - t / 2.0, w, t)],
            5 => vec![
                bar(left, 0.0, s, h),
                bar(right, 0.0, s, h),
                bar(left + s / 2.0, h / 2.0 - t / 2.0, w - s, t),
                bar(left - ser, 0.0, s + 2.0 * ser, t),
                bar(right - ser, 0.0, s + 2.0 * ser, t),
                bar(left - ser, h - t, s + 2.0 * ser, t),
                bar(right - ser, h - t, s + 2.0 * ser, t),
            ],
            // T, L, #, X, A, N
            6 => vec![bar(mid, 0.0, s, h), bar(left, h - t, w, t), bar(left, h - t - 60.0, t * 0.7, t + 60.0)],
            7 => vec![bar(left, 0.0, s, h), bar(left, 0.0, w, t), bar(left + w - t, 0.0, t, t + 70.0)],
            8 => vec![
                slant(left + 0.15 * w, 0.0, left + 0.3 * w, h, s * 0.6),
                slant(left + 0.55 * w, 0.0, left + 0.7 * w, h, s * 0.6),
                bar(left, 0.3 * h, w, t),
                bar(left, 0.6 * h, w, t),
            ],
            9 => vec![slant(left, 0.0, right, h, s), slant(right, 0.0, left, h, s)],
            10 => vec![slant(left, 0.0, mid, h, s), slant(right, 0.0, mid, h, s), bar(left + w * 0.2, 0.25 * h, w * 0.6, t)],
            _ => vec![bar(left, 0.0, s, h), bar(right, 0.0, s, h), slant(right, 0.0, left, h, s)],
        };
        // Drawn in any order, and begun at any corner.
        let some = out.len();
        out.rotate_left(mix % some);
        let turn = mix / 10 % 4;
        out.into_iter()
            .map(|mut points| {
                points.rotate_left(turn);
                Shape::Path(Path::new(true, points.into_iter().map(|(x, y)| Node::new(x.round(), y.round(), NodeKind::Line)).collect()))
            })
            .collect()
    };
    [draw(0), draw(1)]
}

fn pool() -> Vec<(String, Arc<Font>, Vec<String>, String)> {
    let mut out = Vec::new();
    let env = |key: &str| std::env::var(key).ok();
    for part in env("BETWEEN_FONTS").unwrap_or_default().split(',').filter(|p| !p.is_empty()) {
        let (set, path) = part.split_once('=').unwrap();
        let mut s = Session::new();
        if let Err(e) = s.execute("file.open", &json!({"path": path})) {
            panic!("{path}: {e}");
        }
        let font = Arc::clone(&s.doc().unwrap().font);
        let own = font.default_master().unwrap().id.clone();
        let count: usize = env("BETWEEN_COUNT").and_then(|v| v.parse().ok()).unwrap_or(100);
        let fits = |g: &&Arc<glyphcraft_model::Glyph>| {
            layer_of(g, &own)
                .is_some_and(|l| l.shapes.iter().any(|s| matches!(s, Shape::Path(_))) && blends_with(g, l).any(|o| differs(o, l, false).is_none()))
        };
        let all: Vec<String> = font.glyphs.iter().filter(fits).map(|g| g.name.clone()).collect();
        let step = (all.len() as f64 / count as f64).max(1.0);
        let names: Vec<String> = (0..count.min(all.len())).filter_map(|n| all.get((n as f64 * step) as usize).cloned()).collect();
        out.push((set.to_string(), font, names, own));
    }
    out
}

#[test]
#[ignore = "a measure"]
fn measure_between() {
    let env = |key: &str| std::env::var(key).ok();
    let cases: u64 = env("BETWEEN_CASES").and_then(|v| v.parse().ok()).unwrap_or(150);
    let mut work: Vec<(String, Arc<Font>, String, String, u64)> = Vec::new();
    for (set, font, names, own) in pool() {
        work.extend(names.into_iter().enumerate().map(|(n, name)| (set.clone(), Arc::clone(&font), name, own.clone(), n as u64)));
    }
    let blanks = [made_up::blank(2), made_up::blank(3)];
    for seed in 0..cases {
        let mut rng = Rng(seed + 7000);
        let (font, names) = made_up::font(&mut rng, &blanks[(seed % 2) as usize]);
        work.push(("made up".into(), Arc::new(font), names[0].clone(), "m01".into(), seed));
        let mut font = Font::clone(&blanks[0]);
        if font.glyph("I").is_none() {
            font.add_glyph("I", Vec::new(), 600.0).unwrap();
        }
        for (layer, shapes) in font.glyph_mut("I").unwrap().layers.iter_mut().zip(letters(&mut rng)) {
            layer.shapes = shapes;
        }
        work.push(("bars".into(), Arc::new(font), "I".into(), "m01".into(), seed));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let all = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let mut s = Session::with_document();
                loop {
                    let Some((set, font, name, own, seed)) = work.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) else { break };
                    if layer_of(font.glyph(name).unwrap(), own).is_none() {
                        continue;
                    }
                    let mut out = Out(Vec::new());
                    one(&mut s, font, set, name, own, &mut Rng(*seed), &mut out);
                    out.0.iter_mut().for_each(|line| line["seed"] = json!(seed));
                    all.lock().unwrap().append(&mut out.0);
                }
            });
        }
    });
    let mut file = std::fs::File::create(env("BETWEEN_OUT").unwrap()).unwrap();
    for line in all.lock().unwrap().iter() {
        writeln!(file, "{line}").unwrap();
    }
}

/// [`far`] for one pair, with a limit of its own.
fn far_at(limit: f64, s: &mut Session, before: &Arc<Font>, step: &Step, pair: &Pair) -> Option<f64> {
    let usual = super::between::LIMIT.replace(Some(limit));
    let found = far(s, before, step, std::slice::from_ref(pair)).unwrap()[0];
    super::between::LIMIT.set(usual);
    found
}

/// What the check adds to a filter on every letter of a large font at once.
#[test]
#[ignore = "a measure"]
fn cost_of_between() {
    for (set, font, _, own) in pool() {
        let names: Vec<&String> = font.glyphs.iter().filter(|g| layer_of(g, &own).is_some()).map(|g| &g.name).collect();
        let step = json!({"command": "filter.offsetCurve", "params": {"glyphs": names, "layer": own, "horizontal": 10, "vertical": 10}});
        let usual = super::between::LIMIT.get();
        for limit in [None, usual] {
            let mut s = Session::with_document();
            put_font(&mut s, &font).unwrap();
            super::between::LIMIT.set(limit);
            let from = Instant::now();
            let reply = s.execute("command.batch", &json!({"steps": [step], "everyMaster": true}));
            super::between::LIMIT.set(usual);
            let skipped = reply.as_ref().map(|r| r["skipped"].as_array().map_or(0, Vec::len));
            println!("COST {set} {} glyphs, limit {limit:?}: {:.1} s, {skipped:?} skipped", names.len(), from.elapsed().as_secs_f64());
        }
    }
}
