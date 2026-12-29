//! `everyMaster` of `command.batch` on fonts that are made up from a number ([`super::made_up`]): each command that changes how a
//! glyph is built is run on many of them, and rules that hold for every drawing are checked.
//!
//! A failure names its number. `GLYPHCRAFT_SYNC_SEED=<number>` runs that one alone, `GLYPHCRAFT_SYNC_CASES=<count>` more of them for
//! each command, and `GLYPHCRAFT_SYNC_FIRST=<number>` others.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Map, Value, json};

use super::made_up::{self, Rng};
use super::marks::{self, BY_DRAWING};
use super::tests::{running, undo_steps};
use super::*;
use crate::Session;

/// How many fonts each command is run on.
const CASES: u64 = 40;

/// The commands of [`goes`] that are in none of the lists. `glyph.createComposite`, which draws anew whatever was there, has tests
/// of its own.
const OTHERS: &[&str] = &[
    "edit.delete",
    "path.expandOutline",
    "path.transformations",
    "transform.each",
    "transform.reverseScale",
    "transform.rotateClockwise",
    "transform.rotateCounterclockwise",
    "transform.scale",
];

/// The commands that take several glyphs, and with `layers` several layers of them.
const MANY: &[&str] = &[
    "filter.roundCorners",
    "glyph.decomposeGlyph",
    "glyph.setAnchors",
    "path.addExtremes",
    "path.convertToQuadratic",
    "path.correctPathDirection",
    "path.removeOverlap",
    "path.tidyUpPaths",
    "transform.booleanUnion",
];

/// One step for all masters.
#[derive(Clone)]
struct Case {
    font: Arc<Font>,
    glyphs: Vec<String>,
    /// The layer in hand.
    hand: String,
    steps: Vec<(String, Map<String, Value>)>,
    listed: bool,
}

fn ids() -> Vec<&'static str> {
    let settled = SETTLED.iter().map(|(id, _)| id);
    settled.chain(REPEATED).chain(AT_ONCE).chain(EACH_WAY).chain(FREE).chain(OTHERS).copied().collect()
}

fn path_at(layer: &Layer, at: usize) -> Option<&Path> {
    if let Shape::Path(path) = layer.shapes.get(at)? { Some(path) } else { None }
}

/// The steps that run the command `id` on the layer `hand`, the last of them by it; `None` when there is nothing there for it.
fn steps(rng: &mut Rng, id: &str, hand: &Layer) -> Option<Vec<(String, Value)>> {
    let places = |want: fn(&Shape) -> bool| -> Vec<usize> { (0..hand.shapes.len()).filter(|at| want(&hand.shapes[*at])).collect() };
    let paths = places(|shape| matches!(shape, Shape::Path(_)));
    let components = places(|shape| matches!(shape, Shape::Component(_)));
    let open = places(|shape| matches!(shape, Shape::Path(path) if !path.closed));
    let at = rng.pick(&paths);
    let on = |at: usize| -> Vec<usize> {
        path_at(hand, at).map_or(Vec::new(), |path| (0..path.nodes.len()).filter(|n| path.nodes[*n].on_curve()).collect())
    };
    // A node that has one before it and one after it, by its place among those on the curve.
    let inner = at.map(|at| (at, 1 + rng.below(on(at).len().saturating_sub(2))));
    let node = |by: usize| inner.and_then(|(at, nth)| Some(json!([at, on(at).get(nth + by)?])));
    let kind = |want: fn(NodeKind) -> bool| -> Vec<Value> {
        let all = paths.iter().flat_map(|at| on(*at).into_iter().skip(1).map(move |n| (*at, n)));
        all.filter(|(at, n)| path_at(hand, *at).is_some_and(|path| want(path.nodes[*n].kind))).map(|(at, n)| json!([at, n])).collect()
    };
    // Across one of the paths, from side to side.
    let middle = at.and_then(|at| {
        let ys: Vec<f64> = on(at).iter().map(|n| path_at(hand, at).unwrap().nodes[*n].y).collect();
        Some((ys.iter().copied().reduce(f64::min)? + ys.iter().copied().reduce(f64::max)?) / 2.0)
    });
    let line = || Some(json!({"from": [-500.0, middle?], "to": [3000.0, middle? + 10.0]}));
    let whole = |rng: &mut Rng| if rng.one_in(3) { at.map_or(json!({}), |at| json!({"shapes": [at]})) } else { json!({}) };
    let params = match id {
        "anchor.add" => json!({"name": "new", "x": 100, "y": 200}),
        "anchor.remove" => json!({"anchors": [rng.pick(&hand.anchors)?.name]}),
        "anchor.rename" => json!({"anchor": rng.pick(&hand.anchors)?.name, "name": "new"}),
        "brush.setGlyph" => return with(rng, "brush.add", hand, (id, json!({"brushes": [hand.info.hints.len()], "brush": "_brush.two"}))),
        "brush.add" => json!({"segments": [node(0)?], "brush": "_brush.one"}),
        "brush.decompose" => return with(rng, "brush.add", hand, (id, json!({}))),
        "capComponent.setGlyph" => return with(rng, "capComponent.add", hand, (id, json!({"caps": [hand.info.hints.len()], "cap": "_cap.two"}))),
        "capComponent.add" => json!({"points": [node(0)?, node(1)?], "cap": "_cap.one"}),
        "capComponent.decompose" => return with(rng, "capComponent.add", hand, (id, json!({}))),
        "component.decompose" | "component.flatten" if rng.one_in(3) => json!({"components": [rng.pick(&components)?]}),
        "component.decompose" | "component.flatten" | "glyph.decomposeGlyph" => rng.pick(&components).map(|_| json!({}))?,
        "component.setBaseGlyph" => json!({"component": rng.pick(&components)?, "base": rng.pick(&["part", "nested"])?}),
        "cornerComponent.setGlyph" => return with(rng, "cornerComponent.add", hand, (id, json!({"corners": [0], "corner": "_corner.two"}))),
        "cornerComponent.add" => json!({"points": [node(0)?], "corner": "_corner.one"}),
        "cornerComponent.decompose" => return with(rng, "cornerComponent.add", hand, (id, json!({}))),
        "edit.delete" => match rng.below(4) {
            0 => json!({"shapes": [rng.below(hand.shapes.len())]}),
            1 => json!({"anchors": [rng.pick(&hand.anchors)?.name]}),
            2 => json!({"points": [node(0)?, node(1)?]}),
            _ => json!({"points": [node(0)?]}),
        },
        "filter.extrude" => json!({"offset": 30, "angle": 30}),
        "filter.hatchOutline" => json!({"stepWidth": 40, "strokeWidth": 10}),
        "filter.offsetCurve" => json!({"horizontal": 8, "vertical": 8}),
        "filter.roughen" => json!({"segmentLength": 60, "horizontal": 5, "vertical": 5, "seed": 1}),
        "filter.roundCorners" => json!({"radius": 10}),
        "filter.roundedFont" => json!({"stem": 100}),
        "glyph.resetAnchors" | "glyph.setAnchors" => json!({}),
        "filter.shapeOrder" | "glyph.setShapeOrder" => json!({"order": (0..hand.shapes.len()).rev().collect::<Vec<_>>()}),
        "glyph.addComponent" => json!({"component": rng.pick(&["part", "nested"])?}),
        "glyph.setComponents" => json!({"components": ["part", "nested"]}),
        "glyph.swapShapes" => json!({"a": 0, "b": hand.shapes.len() - 1}),
        "path.addNodesAtLine" | "path.cutWithLine" | "path.openAtLine" => line()?,
        "path.closeOpenPaths" => json!({"shapes": [rng.pick(&open)?]}),
        "path.collapsePoints" => json!({"points": [node(0)?, node(1)?]}),
        "path.connectNodes" => {
            let at = rng.pick(&open)?;
            json!({"points": [[at, 0], [at, path_at(hand, at)?.nodes.len() - 1]]})
        }
        "path.convertNodes" => json!({"points": [node(0)?], "to": rng.pick(&["smooth", "corner"])?}),
        "path.convertSegmentToCurve" => json!({"segments": [rng.pick(&kind(|kind| kind == NodeKind::Line))?]}),
        "path.convertToCubic" => return with(rng, "path.convertToQuadratic", hand, (id, json!({}))),
        "path.convertToQuadratic" => json!({"tolerance": 1.0}),
        "path.deleteAndBreak" if rng.one_in(2) => json!({"segments": [node(0)?]}),
        "path.deleteAndBreak" => json!({"points": [node(0)?]}),
        "path.detectComponent" => {
            // The paths of a component take its place.
            let part = |at: &usize| matches!(&hand.shapes[*at], Shape::Component(component) if component.glyph == "part");
            let at = rng.pick(&components.iter().copied().filter(part).collect::<Vec<_>>())?;
            return Some(vec![("component.decompose".into(), json!({"components": [at]})), (id.into(), json!({"shapes": [at]}))]);
        }
        "path.erase" => json!({"way": [[-500.0, middle?], [3000.0, middle?]], "size": 20}),
        "path.eraseOpenCorners" => return with(rng, "path.openCorner", hand, (id, json!({}))),
        "path.insertNode" => json!({"segment": node(0)?, "t": 0.4}),
        "path.insertNodeAt" => {
            let (at, nth) = inner?;
            let (list, path) = (on(at), path_at(hand, at)?);
            json!({"segment": [at, list[nth]], "y": (path.nodes[list[nth - 1]].y + path.nodes[list[nth]].y) / 2.0})
        }
        "path.loopCorner" => json!({"points": [node(0)?], "size": 10}),
        "path.makeArc" => json!({"segments": [rng.pick(&kind(|_| true))?]}),
        "path.makeInkTrap" => json!({"points": [node(0)?], "width": 8}),
        "path.makeNodeFirst" => json!({"point": node(0)?}),
        "path.openCorner" => json!({"points": [node(0)?]}),
        "path.reconnectNodes" => json!({"points": [node(0)?, node(1)?]}),
        "path.replaceWithCorner" => json!({"segments": [node(0)?]}),
        "path.reverseContours" => whole(rng),
        "path.setCorner" => json!({"points": [node(0)?], "kind": rng.pick(&["round", "inkTrap", "open", "loop"])?, "size": 8}),
        "path.selectionToBackground" | "path.addSelectionToBackground" | "path.swapWithBackground" => json!({}),
        "path.clearBackground" => json!({}),
        "path.setNodes" => {
            json!({"shapes": [at?], "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 100, "y": 100}, {"x": 20, "y": 90}]})
        }
        "path.simplify" => json!({"smoothing": 30}),
        "path.transformations" => json!({"scale": {"x": -100, "y": 100}}),
        "segmentComponent.setGlyph" => {
            return with(
                rng,
                "segmentComponent.add",
                hand,
                (id, json!({"segmentComponents": [hand.info.hints.len()], "segmentGlyph": "_segment.two"})),
            );
        }
        "segmentComponent.add" => json!({"segments": [node(0)?], "segmentGlyph": "_segment.one"}),
        "segmentComponent.decompose" => return with(rng, "segmentComponent.add", hand, (id, json!({}))),
        "transform.each" => json!({"scaleX": -100, "scaleY": 100}),
        "transform.reverseScale" | "transform.scale" => json!({"x": -100, "y": 100}),
        "transform.rotateClockwise" | "transform.rotateCounterclockwise" => json!({"angle": 90}),
        "transform.booleanExclude" | "transform.booleanIntersect" | "transform.booleanSubtract" => json!({"shapes": [at?]}),
        "transform.booleanUnion" | "transform.mirrorHorizontal" | "transform.mirrorVertical" => whole(rng),
        "path.addExtremes" | "path.addInflections" | "path.correctPathDirection" | "path.expandOutline" => json!({}),
        "path.findIntersections" | "path.forceExtremes" | "path.removeOverlap" | "path.tidyUpPaths" => json!({}),
        _ => panic!("{id} changes how a glyph is built and is not searched: give it parameters here"),
    };
    Some(vec![(id.to_string(), params)])
}

/// `last` after a step by `first` that makes what it needs.
fn with(rng: &mut Rng, first: &str, hand: &Layer, last: (&str, Value)) -> Option<Vec<(String, Value)>> {
    let mut out = steps(rng, first, hand)?;
    out.push((last.0.to_string(), last.1));
    Some(out)
}

fn case(id: &str, seed: u64, blanks: &[Arc<Font>]) -> Option<Case> {
    let mut rng = Rng(seed);
    let blank = rng.pick(blanks)?;
    let (mut font, mut glyphs) = made_up::font(&mut rng, &blank);
    // There is a background to clear.
    if id == "path.clearBackground" {
        for name in &glyphs {
            for layer in &mut font.glyph_mut(name).unwrap().layers {
                let shapes = layer.shapes.clone();
                layer.info.background.get_or_insert_with(Default::default).shapes = shapes;
            }
        }
    }
    let glyph = font.glyph(&glyphs[0]).unwrap();
    let hands: Vec<&Layer> = glyph.layers.iter().filter(|layer| layer.is_source_layer() && !layer.shapes.is_empty()).collect();
    let hand = rng.pick(&hands)?;
    let mut steps: Vec<(String, Value)> = steps(&mut rng, id, hand)?;
    let mut hand = hand.id.clone();
    let all = MANY.contains(&id) && steps.iter().all(|(_, params)| params == &json!({}) || !names_parts(params.as_object().unwrap()));
    if !all {
        glyphs.truncate(1);
    }
    let listed = all && !hand.starts_with("other") && rng.one_in(4);
    // Sometimes a kept version, which is no source, is among them.
    let versions = rng.one_in(2);
    let layers: Vec<&String> = glyph.layers.iter().filter(|layer| versions || layer.is_source_layer()).map(|layer| &layer.id).collect();
    if listed {
        hand = layers[0].clone();
    }
    for (_, params) in &mut steps {
        if all {
            params["glyphs"] = json!(glyphs);
        } else {
            params["glyph"] = json!(glyphs[0]);
        }
        if listed {
            params["layers"] = json!(layers);
        } else {
            params["layer"] = json!(hand);
        }
    }
    let steps = steps.into_iter().map(|(id, params)| (id, params.as_object().unwrap().clone())).collect();
    Some(Case { font: Arc::new(font), glyphs, hand, steps, listed })
}

/// The names of the nodes of a path that are on the curve, from the start node on, or what a component is; `None` for a node
/// without a name, one that was made. The handles go with the nodes.
fn names(shape: &Shape) -> Vec<Option<&str>> {
    match shape {
        Shape::Path(path) => path.from_start().filter(|node| node.on_curve()).map(|node| node.info.name.as_deref()).collect(),
        Shape::Component(component) => vec![Some(&component.glyph), component.info.identifier.as_deref()],
        _ => Vec::new(),
    }
}

/// Whether the same nodes stand at the same places in two drawings. With `turned`, also where a closed path runs the other way in one or
/// begins at another node.
fn paired(a: &Layer, b: &Layer, turned: bool) -> bool {
    let same = |a: &Shape, b: &Shape| {
        let round = |shape: &Shape| {
            let mut shape = shape.clone();
            if let Shape::Path(path) = &mut shape {
                // Nothing turns an open path.
                if path.closed {
                    path.reverse();
                }
            }
            shape
        };
        let closed = matches!((a, b), (Shape::Path(a), Shape::Path(b)) if a.closed && b.closed);
        let begun = |a: &Shape| {
            let (a, b) = (names(a), names(b));
            a.len() == b.len() && (0..a.len()).any(|at| a[at..].iter().chain(&a[..at]).eq(&b))
        };
        names(a) == names(b) || (turned && closed && (begun(a) || begun(&round(a))))
    };
    a.shapes.len() == b.shapes.len() && a.shapes.iter().zip(&b.shapes).all(|(a, b)| same(a, b))
}

/// How far the nodes at the same places of two drawings are from each other, at most. With `drawn`, only those that a step has not
/// made: a command may put a new one elsewhere on the same curve in each drawing.
fn distance(a: &Layer, b: &Layer, drawn: bool) -> f64 {
    let pairs = (0..a.shapes.len()).filter_map(|at| Some((path_at(a, at)?, path_at(b, at)?)));
    let far = pairs.map(|(a, b)| {
        a.from_start()
            .zip(b.from_start())
            .filter(|(a, _)| !drawn || (a.on_curve() && a.info.name.is_some()))
            .map(|(a, b)| a.point().distance(b.point()))
            .fold(0.0, f64::max)
    });
    far.fold(0.0, f64::max)
}

fn layer<'f>(font: &'f Font, glyph: &str, id: &str) -> Option<&'f Layer> {
    layer_of(font.glyph(glyph)?, id)
}

fn locked(shape: &Shape) -> bool {
    Lock::Path.on(shape) || Lock::Component.on(shape)
}

/// Runs `case` and checks what holds for each. Whether it changed something, or what is wrong, a word for it first.
fn check(s: &mut Session, case: &Case) -> std::result::Result<bool, String> {
    put_font(s, &case.font).unwrap();
    let before = Arc::clone(&s.doc().unwrap().font);
    let undo = undo_steps(s);
    let steps: Vec<Value> = case.steps.iter().map(|(id, params)| json!({"command": id, "params": params})).collect();
    let every = if case.listed { json!("listed") } else { json!(true) };
    let reply = s.execute("command.batch", &json!({"label": "Search", "steps": steps, "everyMaster": every}));
    let after = Arc::clone(&s.doc().unwrap().font);

    let changed: BTreeSet<(String, String)> = after
        .glyphs
        .iter()
        .flat_map(|glyph| glyph.layers.iter().map(|layer| (glyph.name.clone(), layer.id.clone())))
        .filter(|(glyph, id)| super::changed(&before, &after, glyph, id))
        .collect();
    let Ok(reply) = reply else {
        return if Arc::ptr_eq(&before, &after) && undo_steps(s) == undo { Ok(false) } else { Err("error: it failed and changed the font".into()) };
    };
    if changed.is_empty() {
        let added = after.glyphs.iter().any(|glyph| before.glyph(&glyph.name).is_none_or(|was| was.layers.len() != glyph.layers.len()));
        if !added && (!Arc::ptr_eq(&before, &after) || undo_steps(s) != undo) {
            return Err(format!("nothing: no layer changed, and the font counts as changed (equal {}): {reply}", after.same_as(&before)));
        }
    } else {
        s.execute("edit.undo", &json!({})).unwrap();
        if !s.font().unwrap().same_as(&before) {
            return Err("undo: one undo does not bring everything back".into());
        }
        s.execute("edit.redo", &json!({})).unwrap();
        if !s.font().unwrap().same_as(&after) {
            return Err("redo: it does not bring everything back".into());
        }
    }

    if [&before, &after].iter().any(|font| has_marks(font)) {
        return Err("marks: a mark is left in the font".into());
    }

    let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().to_string();
    let list = |key: &str, want: &dyn Fn(&&Value) -> bool| -> BTreeSet<(String, String)> {
        let entries = reply[key].as_array().into_iter().flatten().filter(want);
        entries.map(|entry| (text(entry, "glyph"), text(entry, "layer"))).collect()
    };
    let (matched, skipped) = (list("matched", &|_| true), list("skipped", &|_| true));
    let twisted = list("apart", &|entry| entry["why"] == "twisted");
    let unsure = list("skipped", &|entry| entry["why"] == "unsure");
    let apart = list("apart", &|entry| entry["why"] == "shapes");
    let others: BTreeSet<(String, String)> = changed.iter().filter(|(_, id)| *id != case.hand).cloned().collect();
    if case.listed && !matched.is_subset(&changed) || !case.listed && matched != others {
        return Err(format!("matched: {matched:?} are listed, {changed:?} changed"));
    }
    let id = case.steps.last().unwrap().0.as_str();
    let each_way = EACH_WAY.contains(&id);
    for name in &case.glyphs {
        let named: Vec<&str> = case.steps[0].1.get("layers").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        // Which layers stay alike: those that blend with the one in hand, or of the named ones each set that matches.
        let sets: Vec<(String, Option<Vec<String>>)> = match case.listed {
            true => Part::listed(&before, name, &named, false, each_way).into_iter().map(|part| (part.own, Some(part.take))).collect(),
            false => vec![(case.hand.clone(), None)],
        };
        for (hand, take) in &sets {
            rules_for_one(case, (name, hand, take.as_deref()), id, each_way, (&before, &after), [&skipped, &apart, &twisted, &unsure])?;
        }
    }
    if case.steps.len() == 1 && !case.listed {
        locks_hold(case, (&before, &after))?;
        alone(s, case, id, (&before, &after), &skipped)?;
    }
    Ok(!changed.is_empty())
}

/// What the layers of the glyph `name` are to each other afterwards.
fn rules_for_one(
    case: &Case,
    (name, hand, take): (&str, &str, Option<&[String]>),
    id: &str,
    each_way: bool,
    (before, after): (&Font, &Font),
    [skipped, apart, twisted, unsure]: [&BTreeSet<(String, String)>; 4],
) -> std::result::Result<(), String> {
    let (Some(was), Some(now)) = (layer(before, name, hand), layer(after, name, hand)) else { return Ok(()) };
    // Deleting all there is leaves the others alone.
    if id == "edit.delete" && now.shapes.is_empty() {
        return Ok(());
    }
    let glyph = before.glyph(name).unwrap();
    for other_was in blends_with(glyph, was) {
        let at = (name.to_string(), other_was.id.clone());
        let Some(other) = layer(after, name, &other_was.id) else { return Err(format!("lost: {at:?} is gone")) };
        let matched = differs(other_was, was, false).is_none();
        let match_now = differs(other, now, false).is_none();
        let known = skipped.contains(&at) || apart.contains(&at) || twisted.contains(&at);
        // Nodes that a step made have no names to tell them by.
        let named = now.shapes.iter().all(|shape| names(shape).iter().all(Option::is_some));
        if twisted.contains(&at) && paired(was, other_was, false) && (!match_now || (named && paired(now, other, false))) {
            return Err(format!("pairs: {at:?} is listed as twisted, matches now: {match_now}, and has the same nodes"));
        }
        if matched && !match_now && !known {
            return Err(format!("apart: {at:?} matched, does not now, and the reply does not say so"));
        }
        if take.is_some_and(|take| !take.contains(&at.1)) {
            continue;
        }
        if !case.listed && apart.contains(&at) && (match_now || !matched) {
            return Err(format!("apart: {at:?} is listed, matched before: {matched}, matches now: {match_now}"));
        }
        // Whether two nodes are a corner that was made before is seen on each drawing: the short side of a path that crosses itself
        // can look like a loop in one master only.
        let by_look = BY_DRAWING.contains(&id) || id == "path.setCorner";
        if apart.contains(&at) && !skipped.contains(&at) && !by_look && case.steps.len() == 1 {
            return Err(format!("apart: {at:?} took part and does not match, for a command that keeps masters alike"));
        }
        // Built differently, and left out.
        let left_out = !matched && !FREE.contains(&id) && !each_way && changed_layer(was, now) && *other_was == *other;
        if left_out && !case.listed && !skipped.contains(&at) {
            return Err(format!("skipped: {at:?} is built differently and stays as it is, and the reply does not say so"));
        }
        if unsure.contains(&at) && case.steps.len() == 1 && other != other_was {
            return Err(format!("unsure: {at:?} is listed as put back and is not as it was"));
        }
        let paired_before = paired(was, other_was, each_way) && (matched || each_way);
        // One that runs the other way because a locked path keeps the glyph as it is.
        let locked_path = || {
            blends_with(glyph, was)
                .filter(|other| paired(was, other, true))
                .chain([was])
                .flat_map(|layer| &layer.shapes)
                .any(|shape| Lock::Path.on(shape))
        };
        let held = each_way && was.shapes == now.shapes && other_was.shapes == other.shapes && locked_path();
        if !paired_before || known || held || glyph.info.locked {
            continue;
        }
        if !match_now {
            return Err(format!("differs: {at:?} has the same nodes and does not match, and the reply does not say so"));
        }
        // A corner can be a node that was there in one master and one that was made in the other, or be of the one or the other of
        // two paths that meet there. How far the two are apart is looked at below.
        let path_of = |name: &str| name.split('n').next().map(str::to_string);
        let fit = |a: &Option<&str>, b: &Option<&str>| a.zip(*b).is_none_or(|(a, b)| a == b || path_of(a) != path_of(b));
        let all_fit = |a: &Shape, b: &Shape| names(a).iter().zip(&names(b)).all(|(a, b)| fit(a, b));
        let by_drawing = BY_DRAWING.contains(&id) && now.shapes.iter().zip(&other.shapes).all(|(a, b)| all_fit(a, b));
        if !paired(now, other, false) && !by_drawing {
            return Err(format!("twisted: {at:?} has other nodes at the same places than the layer in hand"));
        }
        if let Some(shape) = listed_elsewhere(now, other).filter(|_| BY_DRAWING.contains(&id) && id != "path.eraseOpenCorners") {
            return Err(format!("listed: shape {shape} of {at:?} is another one, or begins elsewhere, by where it stands"));
        }
        let (far, limit) =
            (distance(now, other, BY_DRAWING.contains(&id)), 2.0 * (distance_of(was, other_was, each_way) + set_apart(was, other_was)) + 200.0);
        // Where two sides that are nearly parallel meet, or an arc between them, is far away in one and near in the other.
        // Of a path that crosses itself the one loop can be the open corner in one master and the other in the next.
        if far > limit && !["path.eraseOpenCorners", "path.makeArc", "path.replaceWithCorner"].contains(&id) {
            let (own, other) = (json!(now.shapes), json!(other.shapes));
            return Err(format!(
                "far: nodes at the same places of {at:?} and the layer in hand are {far:.0} units apart, more than {limit:.0}: {own} {other}"
            ));
        }
    }
    Ok(())
}

fn changed_layer(was: &Layer, now: &Layer) -> bool {
    was != now
}

/// A path of `own` whose fellow in `other` is another one, or begins elsewhere, by where it stands: the path at another place, or a
/// list that begins at another node, is much nearer. Both are looked at in the box round their layer.
fn listed_elsewhere(own: &Layer, other: &Layer) -> Option<usize> {
    let spots = |layer: &Layer| -> Vec<(usize, Vec<(f64, f64)>)> {
        let paths: Vec<(usize, &Path)> = (0..layer.shapes.len()).filter_map(|at| Some((at, path_at(layer, at)?))).collect();
        let all = || paths.iter().flat_map(|(_, path)| &path.nodes);
        let (low_x, high_x) = all().fold((f64::MAX, f64::MIN), |(low, high), n| (low.min(n.x), high.max(n.x)));
        let (low_y, high_y) = all().fold((f64::MAX, f64::MIN), |(low, high), n| (low.min(n.y), high.max(n.y)));
        let place = |n: &Node| ((n.x - low_x) / (high_x - low_x).max(1.0), (n.y - low_y) / (high_y - low_y).max(1.0));
        paths.iter().map(|(at, path)| (*at, path.from_start().filter(|n| n.on_curve()).map(place).collect())).collect()
    };
    let far = |a: &[(f64, f64)], b: &[(f64, f64)], by: usize| {
        a.iter().zip(b.iter().cycle().skip(by)).map(|(a, b)| (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sum::<f64>() / a.len() as f64
    };
    let (own_spots, other_spots) = (spots(own), spots(other));
    own_spots.iter().zip(&other_spots).find_map(|((at, a), (_, b))| {
        let listed = far(a, b, 0);
        let alike = |place: usize| path_at(own, *at).zip(path_at(other, place)).is_some_and(|(a, b)| a.closed && a.same_structure(b));
        let others = other_spots.iter().filter(|(place, _)| alike(*place));
        let best = others.flat_map(|(_, b)| (0..b.len()).map(|by| far(a, b, by)).collect::<Vec<_>>()).fold(f64::MAX, f64::min);
        (listed > 0.01 && best < listed * 0.1).then_some(*at)
    })
}

/// How far the components at the same places of two drawings are set from each other, at most.
fn set_apart(a: &Layer, b: &Layer) -> f64 {
    let offset = |shape: &Shape| if let Shape::Component(c) = shape { Some(c.affine().translation()) } else { None };
    a.shapes.iter().zip(&b.shapes).filter_map(|(a, b)| Some((offset(a)? - offset(b)?).hypot())).fold(0.0, f64::max)
}

/// [`distance`], of paths that run the other way round in one of the two as if they did not.
fn distance_of(a: &Layer, b: &Layer, turned: bool) -> f64 {
    let mut b = b.clone();
    for (own, shape) in a.shapes.iter().zip(&mut b.shapes) {
        if turned
            && names(own) != names(shape)
            && let Shape::Path(path) = shape
        {
            path.reverse();
        }
    }
    distance(a, &b, false)
}

/// A shape that is locked in one of the layers that take part is as it was in all of them, and no lock comes or goes.
fn locks_hold(case: &Case, (before, after): (&Font, &Font)) -> std::result::Result<(), String> {
    let (id, params) = case.steps.last().unwrap();
    let Some(lock) = shared_lock(id, params) else { return Ok(()) };
    for name in &case.glyphs {
        let part = Part::of(before, name, &case.hand, Some(matches!(goes(id, params), Some(Goes::Settled(_))) || names_parts(params)), false);
        let ids: Vec<&String> = std::iter::once(&part.own).chain(&part.take).collect();
        let there: Vec<(&Layer, &Layer)> = ids.iter().filter_map(|id| Some((layer(before, name, id)?, layer(after, name, id)?))).collect();
        let places: BTreeSet<usize> =
            there.iter().flat_map(|(was, _)| (0..was.shapes.len()).filter(|at| lock.on(&was.shapes[*at])).collect::<Vec<_>>()).collect();
        for (was, now) in there {
            if let Some(at) = places.iter().find(|at| was.shapes.get(**at).is_some_and(|shape| !now.shapes.contains(shape))) {
                let (had, has) = (json!(was.shapes.get(*at)), json!(now.shapes.get(*at)));
                return Err(format!("lock: shape {at} of {name}, {} is locked in one of the layers and has changed: {had} {has}", was.id));
            }
            let count = |layer: &Layer| layer.shapes.iter().filter(|shape| locked(shape)).count();
            if count(was) != count(now) {
                return Err(format!("lock: {name}, {} had {} locks and has {}", was.id, count(was), count(now)));
            }
        }
    }
    Ok(())
}

/// Whether each path of `layer` runs counter-clockwise, by its nodes.
fn ways(layer: &Layer) -> BTreeMap<BTreeSet<&str>, bool> {
    let area = |path: &Path| {
        let next = path.nodes.iter().cycle().skip(1);
        path.nodes.iter().zip(next).map(|(a, b)| a.x * b.y - b.x * a.y).sum::<f64>()
    };
    let paths = layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None });
    paths.filter(|path| path.closed).map(|path| (path.nodes.iter().filter_map(|n| n.info.name.as_deref()).collect(), area(path) > 0.0)).collect()
}

fn has_marks(font: &Font) -> bool {
    let marked = |shape: &Shape| matches!(shape, Shape::Path(path) if path.nodes.iter().any(|node| node.info.user_data.0.get(marks::KEY).is_some()));
    font.glyphs.iter().flat_map(|glyph| &glyph.layers).any(|layer| {
        let behind = layer.info.background.as_ref().map_or(&[][..], |back| &back.shapes);
        layer.shapes.iter().chain(behind).any(marked)
    })
}

/// The shapes of `layer` in no order, each closed path begun at a node that depends on its nodes alone.
fn in_no_order(layer: &Layer) -> Vec<String> {
    let text = |shape: &Shape| {
        let Shape::Path(path) = shape else { return json!(shape).to_string() };
        // Without the sign of a zero.
        let node = |node: &Node| json!(Node { x: node.x + 0.0, y: node.y + 0.0, ..node.clone() }).to_string();
        let from = |at: usize| path.nodes[at..].iter().chain(&path.nodes[..at]).map(node).collect::<String>();
        let ends = if path.closed { path.nodes.len() } else { 1 };
        format!("{} {}", path.closed, (0..ends).map(from).min().unwrap_or_default())
    };
    let mut out: Vec<String> = layer.shapes.iter().map(text).collect();
    out.sort_unstable();
    out
}

/// Each master is as the command makes it when it is run there alone, but for the order of its shapes and nodes when that is
/// worked out on each drawing; the directions are, for a command that puts these right, or are those of the layer in hand. A second run of that changes nothing.
fn alone(
    s: &mut Session,
    case: &Case,
    id: &str,
    (before, after): (&Font, &Font),
    skipped: &BTreeSet<(String, String)>,
) -> std::result::Result<(), String> {
    let params = &case.steps[0].1;
    let each_way = EACH_WAY.contains(&id);
    let glyphs = case.glyphs.iter().filter_map(|name| before.glyph(name));
    let plain = |glyph: &Glyph| glyph.layers.iter().all(|l| l.info.hints.is_empty() && !l.shapes.iter().any(locked)) && !glyph.info.locked;
    if !(each_way || REPEATED.contains(&id)) || !glyphs.clone().all(|glyph| plain(glyph)) {
        return Ok(());
    }
    for glyph in glyphs {
        let name = glyph.name.as_str();
        let Some(own) = layer_of(glyph, &case.hand) else { continue };
        if !each_way && layer(after, name, &case.hand) == Some(own) {
            continue;
        }
        for was in blends_with(glyph, own).filter(|other| each_way || differs(other, own, names_parts(params)).is_none()) {
            if skipped.contains(&(name.to_string(), was.id.clone())) {
                continue;
            }
            put_font(s, &Arc::new(before.clone())).unwrap();
            let mut params = params.clone();
            params.insert("layer".into(), json!(was.id));
            let ran = s.execute(id, &Value::Object(params)).is_ok();
            let Some(now) = layer(after, name, &was.id) else { continue };
            let want = layer(s.font().unwrap(), name, &was.id).unwrap();
            // Masters that match run alike.
            let hand = layer(after, name, &case.hand).map(ways).unwrap_or_default();
            // The two halves of a path that crosses itself run opposite ways, and which one is larger can differ.
            let as_hand = each_way && layer(after, name, &case.hand).is_some_and(|hand| paired(hand, now, false));
            let same = match id {
                _ if as_hand => true,
                _ if each_way => ways(now).iter().all(|(path, way)| ways(want).get(path) == Some(way) || hand.get(path) == Some(way)),
                _ if BY_DRAWING.contains(&id) => in_no_order(want) == in_no_order(now) && want.anchors == now.anchors,
                _ => want.shapes == now.shapes && want.anchors == now.anchors,
            };
            if ran && !same {
                let (want, now) = (json!(want.shapes), json!(now.shapes));
                return Err(format!("alone: {name}, {} is not as the command makes it when it is run there alone: {now} {want}", was.id));
            }
        }
    }
    if each_way {
        put_font(s, &Arc::new(after.clone())).unwrap();
        let first = Arc::clone(&s.doc().unwrap().font);
        s.execute("command.batch", &json!({"steps": [{"command": id, "params": params}], "everyMaster": true})).unwrap();
        if !s.font().unwrap().same_as(&first) {
            return Err("again: a second run changes something".into());
        }
    }
    Ok(())
}

/// The word that a message of [`check`] begins with.
fn word(message: &str) -> &str {
    message.split(':').next().unwrap_or_default()
}

/// `case` without what is not needed for it to fail with the word `why`.
fn smaller(s: &mut Session, mut case: Case, why: &str) -> Case {
    let mut attempt = |case: &mut Case, change: &dyn Fn(&mut Font, &mut Vec<String>)| {
        let mut less = case.clone();
        let mut font = Font::clone(&less.font);
        change(&mut font, &mut less.glyphs);
        less.font = Arc::new(font);
        for (_, params) in &mut less.steps {
            if params.contains_key("glyphs") {
                params.insert("glyphs".into(), json!(less.glyphs));
            }
        }
        if !less.glyphs.is_empty() && check(s, &less).is_err_and(|message| word(&message) == why) {
            *case = less;
        }
    };
    for name in case.glyphs.clone() {
        attempt(&mut case, &|_, glyphs| glyphs.retain(|other| *other != name));
    }
    for name in case.glyphs.clone() {
        let layers: Vec<String> = case.font.glyph(&name).unwrap().layers.iter().map(|layer| layer.id.clone()).collect();
        let hand = case.hand.clone();
        for id in layers.iter().filter(|id| **id != hand) {
            attempt(&mut case, &|font, _| font.glyph_mut(&name).unwrap().layers.retain(|layer| layer.id != *id));
        }
        for id in &layers {
            let of = |font: &mut Font, change: &dyn Fn(&mut Layer)| {
                font.glyph_mut(&name).unwrap().layers.iter_mut().filter(|layer| layer.id == *id).for_each(change);
            };
            attempt(&mut case, &|font, _| of(font, &|layer| layer.shapes.iter_mut().for_each(|shape| set_lock(shape, false))));
            attempt(&mut case, &|font, _| of(font, &|layer| layer.info.hints.clear()));
            attempt(&mut case, &|font, _| of(font, &|layer| layer.anchors.clear()));
        }
        for _ in 0..6 {
            attempt(&mut case, &|font, _| font.glyph_mut(&name).unwrap().layers.iter_mut().for_each(|layer| _ = layer.shapes.pop()));
        }
    }
    case
}

/// The glyphs of `case`, to build a test of.
fn shown(case: &Case) -> String {
    let mut out = format!("hand {}, listed {}, steps {}\n", case.hand, case.listed, json!(case.steps));
    for glyph in case.glyphs.iter().filter_map(|name| case.font.glyph(name)) {
        for layer in &glyph.layers {
            out += &format!("  {} {} {:?}\n", glyph.name, layer.id, layer.anchors.iter().map(|a| &a.name).collect::<Vec<_>>());
            for shape in &layer.shapes {
                match shape {
                    Shape::Path(path) => {
                        let node = |n: &glyphcraft_model::Node| format!("{}:{:?}({},{})", n.info.name.as_deref().unwrap_or("-"), n.kind, n.x, n.y);
                        let nodes: Vec<String> = path.nodes.iter().map(node).collect();
                        out += &format!("    closed {} locked {} {}\n", path.closed, path.info.locked, nodes.join(" "));
                    }
                    other => out += &format!("    {}\n", json!(other)),
                }
            }
        }
    }
    out
}

fn number(key: &str) -> Option<u64> {
    std::env::var(key).ok()?.parse().ok()
}

/// Searches with the commands whose place in the list, by fours, is `nth`.
fn search(nth: usize) {
    let blanks = [made_up::blank(2), made_up::blank(3), made_up::blank(3)];
    let (only, first, count) =
        (number("GLYPHCRAFT_SYNC_SEED"), number("GLYPHCRAFT_SYNC_FIRST").unwrap_or(1), number("GLYPHCRAFT_SYNC_CASES").unwrap_or(CASES));
    let seeds = only.map_or(first..first + count, |seed| seed..seed + 1);
    let mut found: BTreeMap<(&str, String), (u64, usize, String)> = BTreeMap::new();
    let mut idle = Vec::new();
    for id in ids().into_iter().skip(nth).step_by(4) {
        let mut worked = 0;
        for some in seeds.clone().collect::<Vec<_>>().chunks(20) {
            let mut s = Session::with_document();
            running(&mut s);
            for seed in some {
                let Some(case) = case(id, *seed, &blanks) else { continue };
                match check(&mut s, &case) {
                    Ok(changed) => worked += usize::from(changed),
                    Err(message) => {
                        let why = word(&message).to_string();
                        let entry = found.entry((id, why.clone())).or_insert_with(|| {
                            let less = smaller(&mut s, case, &why);
                            let message = check(&mut s, &less).err().unwrap_or(message);
                            (*seed, 0, format!("{message}\n{}", shown(&less)))
                        });
                        entry.1 += 1;
                    }
                }
            }
        }
        if worked == 0 && only.is_none() {
            idle.push(id);
        }
    }
    let list: Vec<String> = found.iter().map(|((id, _), (seed, times, text))| format!("== {id}, seed {seed}, {times} times: {text}")).collect();
    assert!(list.is_empty() && idle.is_empty(), "{}\nnever changed anything: {idle:?}", list.join("\n"));
}

#[test]
fn made_up_fonts_stay_in_step_1() {
    search(0);
}

#[test]
fn made_up_fonts_stay_in_step_2() {
    search(1);
}

#[test]
fn made_up_fonts_stay_in_step_3() {
    search(2);
}

#[test]
fn made_up_fonts_stay_in_step_4() {
    search(3);
}

/// The nodes and components of a layer, whatever their order and the node a closed path begins with, and its anchors.
fn drawing(layer: &Layer) -> Vec<String> {
    let mut out: Vec<String> = layer.anchors.iter().map(|a| format!("{} {} {}", a.name, a.x, a.y)).collect();
    out.extend(layer.shapes.iter().map(|shape| match shape {
        Shape::Path(path) => {
            let nodes: Vec<String> = path.nodes.iter().map(|n| format!("{} {} {:?}", n.x, n.y, n.kind)).collect();
            let from = |at: usize| nodes[at..].iter().chain(&nodes[..at]).map(String::as_str).collect::<Vec<_>>().join(", ");
            (0..if path.closed { nodes.len() } else { 1 }).map(from).min().unwrap_or_default()
        }
        Shape::Component(c) => format!("{} {:?}", c.glyph, c.transform),
        other => json!(other).to_string(),
    }));
    out.sort_unstable();
    out
}

/// What was cut from every master and is pasted in any one of them is in each as it was.
#[test]
fn made_up_fonts_get_back_what_was_cut() {
    let blanks = [made_up::blank(2), made_up::blank(3), made_up::blank(3)];
    let first = number("GLYPHCRAFT_SYNC_SEED").or(number("GLYPHCRAFT_SYNC_FIRST")).unwrap_or(1);
    let count = number("GLYPHCRAFT_SYNC_SEED").map_or(number("GLYPHCRAFT_SYNC_CASES").unwrap_or(CASES) * 4, |_| 1);
    let mut worked = 0;
    for seed in first..first + count {
        let mut rng = Rng(seed);
        let blank = rng.pick(&blanks).unwrap();
        let (font, glyphs) = made_up::font(&mut rng, &blank);
        let name = &glyphs[0];
        let before = font.glyph(name).unwrap().clone();
        let plain = |layer: &Layer| layer.info.hints.is_empty() && !layer.shapes.iter().any(locked);
        let hands: Vec<&Layer> = before.layers.iter().filter(|layer| layer.is_source_layer() && !layer.shapes.is_empty()).collect();
        let Some(hand) = rng.pick(&hands).filter(|_| !before.info.locked && before.layers.iter().all(plain)) else { continue };
        let shapes: Vec<usize> = (0..hand.shapes.len()).filter(|_| rng.one_in(2)).collect();
        if shapes.is_empty() {
            continue;
        }
        let mut s = Session::with_document();
        put_font(&mut s, &Arc::new(font.clone())).unwrap();
        let mut run = |id: &str, params: Value| {
            s.execute("command.batch", &json!({"steps": [{"command": id, "params": params}], "everyMaster": true})).map(|reply| {
                let now = s.font().unwrap().glyph(name).unwrap().clone();
                (reply, now)
            })
        };
        let (cut, less) = run("edit.cut", json!({"glyph": name, "layer": hand.id, "shapes": shapes})).unwrap();
        let mut places = vec![json!(hand.id)];
        places.extend(cut["matched"].as_array().unwrap().iter().map(|entry| entry["layer"].clone()));
        let place = rng.pick(&places).unwrap();
        let (paste, after) = run("edit.paste", json!({"glyph": name, "layer": place, "json": cut["results"][0]["json"]})).unwrap();
        for ((was, less), now) in before.layers.iter().zip(&less.layers).zip(&after.layers) {
            let said = format!("seed {seed}, {name}, {shapes:?} of {}, pasted in {place}: {}\n{cut}\n{paste}", hand.id, was.id);
            assert_eq!(less.shapes.len() < was.shapes.len(), places.contains(&json!(was.id)), "{said}");
            assert_eq!(drawing(now), drawing(was), "{said}");
        }
        worked += 1;
    }
    assert!(worked > 0);
}
