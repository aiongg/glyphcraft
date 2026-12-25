//! Node-reference upkeep (M10.3): after an outline edit, PostScript hints and TrueType
//! instructions stay on the same nodes, in the command's own undo step.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::corner::{CornerHint, CornerTarget, corner_hint};
use glyphcraft_engine::model::guide_data::{self, Link};
use glyphcraft_engine::model::{Axis, Background, Component, Font, Guide, Layer, Node, NodeKind, Path, Shape};
use glyphcraft_hinting::{
    Direction, Edge, NodeOrder, NodeRef, PsHint, StemRef, TtInstruction, TtKind, TtPoint, ZoneRef, ps_hints, set_ps_hints, set_tt_instructions,
    tt_instructions,
};
use serde_json::{Value, json};

fn line(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::Line)
}

fn node(path: usize, node: usize) -> Edge {
    Edge::Node(NodeRef::new(path, node))
}

fn tt_node(path: usize, node: usize) -> TtPoint {
    TtPoint::Node(NodeRef::new(path, node))
}

/// Glyph `I` with `paths` on master `m01`, the PostScript hints `ps` and the instructions `tt`.
fn session(paths: Vec<Path>, ps: &[PsHint], tt: &[TtInstruction]) -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = paths.into_iter().map(Shape::Path).collect();
        set_ps_hints(layer, ps).unwrap();
        set_tt_instructions(layer, tt).unwrap();
        Ok(())
    })
    .unwrap();
    s
}

fn layer(s: &Session) -> Layer {
    s.font().unwrap().glyph("I").unwrap().layer("m01").unwrap().clone()
}

fn ps(s: &Session) -> Vec<PsHint> {
    ps_hints(&layer(s)).unwrap().into_iter().map(|(_, h)| h).collect()
}

fn tt(s: &Session) -> Vec<TtInstruction> {
    tt_instructions(&layer(s)).unwrap().into_iter().map(|(_, t)| t).collect()
}

/// Where a TrueType node point lies on the current outline.
fn tt_place(s: &Session, p: TtPoint) -> (f64, f64) {
    let TtPoint::Node(r) = p else { panic!("{p:?} is not a node") };
    let l = layer(s);
    let n = r.check(&l).unwrap();
    (n.x, n.y)
}

/// Runs `id`, checks that undo gives back the very font, runs it again and returns its result.
fn run_undoable(s: &mut Session, id: &str, p: Value) -> Value {
    let before = s.doc().unwrap().font.clone();
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"));
    assert!(!Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} changed nothing");
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id}: undo does not give back the very font");
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A stem from 100 to 200 by 0 to 700, nodes (100, 0), (200, 0), (200, 700), (100, 700); a
/// horizontal stem hint from node 0 to node 3, a Snap on node 2.
fn stem() -> Session {
    session(
        vec![Path::rect(100.0, 0.0, 200.0, 700.0)],
        &[PsHint::stem(true, node(0, 0), node(0, 3))],
        &[TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, tt_node(0, 2))],
    )
}

#[test]
fn inserting_a_node_before_a_linked_one_shifts_the_reference() {
    let mut s = stem();
    run_undoable(&mut s, "path.insertNode", json!({"glyph": "I", "segment": [0, 1]}));
    assert_eq!(layer(&s).shapes.len(), 1);
    let h = &ps(&s)[0];
    assert_eq!((h.origin, h.other), (node(0, 0), Some(node(0, 4))));
    assert_eq!(tt(&s)[0].target, tt_node(0, 3));
    assert_eq!(tt_place(&s, tt(&s)[0].target), (200.0, 700.0));
}

/// Stored values count a closed path's start node last, so a reference to it is stored anew when
/// the path gains a node, although it stays on the same node.
#[test]
fn a_reference_to_the_start_node_follows_the_node_count_of_its_closed_path() {
    let mut s = session(vec![Path::rect(100.0, 0.0, 200.0, 700.0)], &[PsHint::stem(false, node(0, 0), node(0, 1))], &[]);
    run_undoable(&mut s, "path.insertNode", json!({"glyph": "I", "segment": [0, 2]}));
    let h = &ps(&s)[0];
    assert_eq!((h.origin, h.other), (node(0, 0), Some(node(0, 1))));
    assert_eq!(h.edges(&layer(&s)).unwrap(), (100.0, 200.0));
    let stored = layer(&s).info.hints[0].value.as_dict().unwrap().get("origin").cloned().unwrap();
    assert_eq!(NodeRef::from_value(&stored, &NodeOrder::default()), Some(NodeRef::new(0, 4)), "the start node is stored last");
}

/// The background's stem hint, read from a stand-in layer holding the background's shapes and hints.
fn background_hint(l: &Layer) -> (PsHint, (f64, f64)) {
    let b = l.info.background.clone().unwrap();
    let mut stand_in = Layer::new("m01", 600.0);
    stand_in.shapes = b.shapes;
    stand_in.info.hints = b.hints;
    let h = ps_hints(&stand_in).unwrap().remove(0).1;
    let edges = h.edges(&stand_in).unwrap();
    (h, edges)
}

#[test]
fn background_hints_follow_the_nodes_of_the_background() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("I")?;
        let layer = g.layer_mut("m01").unwrap();
        layer.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 50.0, 50.0))];
        set_ps_hints(layer, &[PsHint::stem(true, node(0, 0), node(0, 3))]).unwrap();
        let mut back = Layer::new("m01", 600.0);
        back.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0))];
        set_ps_hints(&mut back, &[PsHint::stem(true, node(0, 0), node(0, 3))]).unwrap();
        layer.info.background = Some(Background { shapes: back.shapes.clone(), hints: back.info.hints.clone(), ..Default::default() });
        Ok(())
    })
    .unwrap();
    let front = layer(&s).info.hints.clone();
    run_undoable(&mut s, "path.insertNode", json!({"glyph": "I", "side": "background", "segment": [0, 1]}));
    let l = layer(&s);
    assert_eq!(l.info.hints, front, "the layer's own hints are left alone");
    let (h, edges) = background_hint(&l);
    assert_eq!((h.origin, h.other), (node(0, 0), Some(node(0, 4))));
    assert_eq!(edges, (0.0, 700.0));
    // Deleting a linked background node unlinks that end, as on the layer itself.
    let out = run_undoable(&mut s, "edit.delete", json!({"glyph": "I", "side": "background", "points": [[0, 4]]}));
    let (h, _) = background_hint(&layer(&s));
    assert_eq!((h.origin, h.other), (node(0, 0), Some(Edge::Value(700.0))));
    assert_eq!(out["hintUpkeep"]["unlinked"], json!(1), "{out}");
}

/// The corner hint of glyph `I`'s layer.
fn corner(s: &Session) -> Option<CornerHint> {
    layer(s).info.hints.iter().find_map(|h| corner_hint(h).ok().flatten())
}

#[test]
fn a_corner_component_follows_its_node_and_goes_with_it() {
    let mut s = session(vec![Path::rect(100.0, 0.0, 200.0, 700.0)], &[], &[]);
    // Model node 2, (200, 700), is node 1 in file order, where the start node comes last.
    s.edit("corner", |font| {
        let mut g = font.glyph_mut("I")?;
        g.layer_mut("m01").unwrap().info.hints.push(CornerHint::new("_corner.serif", 0, 1).to_hint());
        Ok(())
    })
    .unwrap();
    run_undoable(&mut s, "path.insertNode", json!({"glyph": "I", "segment": [0, 1]}));
    // Now model node 3 of five, so node 2 in file order.
    assert_eq!(corner(&s).unwrap().target, CornerTarget::Node { shape: 0, node: 2 });
    assert_eq!(tt_place(&s, tt_node(0, 3)), (200.0, 700.0));
    let out = run_undoable(&mut s, "edit.delete", json!({"glyph": "I", "points": [[0, 3]]}));
    assert_eq!(corner(&s), None, "the corner on the deleted node is removed");
    let removed = out["hintUpkeep"]["removed"].as_array().unwrap();
    assert!(removed.len() == 1 && removed[0].as_str().unwrap().contains("corner component `_corner.serif`"), "{out}");
}

/// A corner's origin counts shapes, components too: a shape added before its path moves it.
#[test]
fn a_corner_component_follows_its_path_when_a_shape_is_added_before_it() {
    let s = session(vec![Path::rect(100.0, 0.0, 200.0, 700.0)], &[], &[]);
    let before = {
        let mut f = Font::clone(s.font().unwrap());
        let mut g = f.glyphs.get_mut("I").unwrap();
        g.layer_mut("m01").unwrap().info.hints.push(CornerHint::new("_corner.serif", 0, 1).to_hint());
        drop(g);
        f
    };
    let after = {
        let mut f = before.clone();
        let mut g = f.glyphs.get_mut("I").unwrap();
        g.layer_mut("m01").unwrap().shapes.insert(0, Shape::Component(Component::new("A", 0.0, 0.0)));
        drop(g);
        f
    };
    let (out, report) = glyphcraft_hinting::remap_after_edit(&before, after, &glyphcraft_hinting::Renumbered::default()).unwrap();
    assert!(report.is_empty());
    let l = out.glyph("I").unwrap().layer("m01").unwrap();
    let c = l.info.hints.iter().find_map(|h| corner_hint(h).ok().flatten()).unwrap();
    assert_eq!(c.target, CornerTarget::Node { shape: 1, node: 1 });
}

#[test]
fn deleting_a_linked_node_unlinks_postscript_ends_and_removes_instructions() {
    let mut s = stem();
    let out = run_undoable(&mut s, "edit.delete", json!({"glyph": "I", "points": [[0, 0], [0, 2]]}));
    let h = &ps(&s)[0];
    assert_eq!((h.origin, h.other), (Edge::Value(0.0), Some(node(0, 1))), "the deleted end keeps its last y");
    assert!(tt(&s).is_empty(), "the Snap on the deleted node is removed");
    let upkeep = &out["hintUpkeep"];
    assert_eq!(upkeep["unlinked"], json!(1), "{out}");
    let removed = upkeep["removed"].as_array().unwrap();
    assert_eq!(removed.len(), 1, "{out}");
    assert!(removed[0].as_str().unwrap().contains("Snap"), "{out}");
}

/// A stored hint that cannot be read stays as it is and does not keep the layer's other hints from
/// following their nodes.
#[test]
fn an_unreadable_hint_leaves_the_others_following_their_nodes() {
    use glyphcraft_engine::model::plist::openstep;
    use glyphcraft_engine::model::{Family, Hint};
    let mut s = stem();
    let bad = |text: &str| Hint::new(Family::Glyphs, openstep::parse_value(text).unwrap());
    let (stem_hint, snap) = (bad("{horizontal = 1; place = (1); type = Stem;}"), bad("{horizontal = 1; origin = (0,1,2); type = TTSnap;}"));
    s.edit("unreadable hints", |font| {
        let mut g = font.glyph_mut("I")?;
        let hints = &mut g.layer_mut("m01").unwrap().info.hints;
        hints.insert(0, stem_hint.clone());
        hints.push(snap.clone());
        Ok(())
    })
    .unwrap();
    run_undoable(&mut s, "path.makeNodeFirst", json!({"glyph": "I", "point": [0, 2]}));
    let l = layer(&s);
    let hints = &l.info.hints;
    assert_eq!((hints.first(), hints.last()), (Some(&stem_hint), Some(&snap)));
    let order = NodeOrder::of(&l);
    let h = hints.iter().find_map(|h| PsHint::from_hint(0, h, &order)?.ok()).unwrap();
    assert_eq!((h.origin, h.other), (node(0, 2), Some(node(0, 1))));
    let t = hints.iter().find_map(|h| TtInstruction::from_hint(0, h, &order)?.ok()).unwrap();
    assert_eq!(t.target, tt_node(0, 0));
}

#[test]
fn reversing_a_contour_remaps_the_references() {
    let mut s = stem();
    run_undoable(&mut s, "path.reverseContours", json!({"glyph": "I", "shapes": [0]}));
    let h = &ps(&s)[0];
    let l = layer(&s);
    assert_eq!(h.edges(&l).unwrap(), (0.0, 700.0));
    assert_eq!(h.other, Some(node(0, 1)), "(100, 700) is the second node of the reversed path");
    assert_eq!(tt_place(&s, tt(&s)[0].target), (200.0, 700.0));
}

#[test]
fn changing_the_start_point_remaps_the_references() {
    let mut s = stem();
    run_undoable(&mut s, "path.makeNodeFirst", json!({"glyph": "I", "point": [0, 2]}));
    let h = &ps(&s)[0];
    assert_eq!((h.origin, h.other), (node(0, 2), Some(node(0, 1))));
    assert_eq!(tt(&s)[0].target, tt_node(0, 0));
}

#[test]
fn remove_overlap_remaps_by_place_and_moves_instructions_to_the_new_crossings() {
    // A stem and a bar from x 150 to 300 by y 300 to 400: the bar's left nodes lie inside the
    // stem and go; the crossings (200, 300) and (200, 400) are new nodes.
    let bar = Path::new(true, vec![line(150.0, 300.0), line(300.0, 300.0), line(300.0, 400.0), line(150.0, 400.0)]);
    let mut s = session(
        vec![Path::rect(100.0, 0.0, 200.0, 700.0), bar],
        &[PsHint::stem(true, node(0, 0), node(0, 3)), PsHint::stem(true, node(1, 1), node(1, 3))],
        &[
            TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, tt_node(1, 0)),
            TtInstruction::new(
                TtKind::Snap { zone: ZoneRef::Auto },
                Direction::Vertical,
                TtPoint::Intersection { a: NodeRef::new(0, 2), b: NodeRef::new(1, 1) },
            ),
            TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, tt_node(0, 2)),
        ],
    );
    let out = run_undoable(&mut s, "path.removeOverlap", json!({"glyph": "I"}));
    assert_eq!(layer(&s).shapes.len(), 1);
    let l = layer(&s);
    let hints = ps(&s);
    assert_eq!(hints[0].edges(&l).unwrap(), (0.0, 700.0), "linked ends follow their nodes into the merged path");
    assert!(matches!(hints[0].origin, Edge::Node(_)) && matches!(hints[0].other, Some(Edge::Node(_))));
    assert_eq!(hints[1].other, Some(Edge::Value(400.0)), "the removed node's end becomes its last y");
    assert_eq!(hints[1].edges(&l).unwrap(), (300.0, 400.0));
    let t = tt(&s);
    assert_eq!(t.len(), 3, "{out}");
    assert_eq!(tt_place(&s, t[0].target), (200.0, 300.0), "the removed node's instruction moves to the nearest crossing");
    assert_eq!(tt_place(&s, t[1].target), (200.0, 300.0), "the intersection becomes the crossing's node");
    assert_eq!(tt_place(&s, t[2].target), (200.0, 700.0));
    assert_eq!(out["hintUpkeep"]["moved"], json!(2), "{out}");
}

/// Where the TrueType instructions of glyph `I` on `layer` are; `None` for one that is not on a node.
fn tt_places(s: &Session, layer: &str) -> Vec<Option<(f64, f64)>> {
    let layer = s.font().unwrap().glyph("I").unwrap().layer(layer).unwrap().clone();
    let place = |t: TtInstruction| match t.target {
        TtPoint::Node(r) => r.check(&layer).ok().map(|n| (n.x, n.y)),
        _ => None,
    };
    tt_instructions(&layer).unwrap().into_iter().map(|(_, t)| place(t)).collect()
}

/// Glyph `I` with `paths` on master `m01`, and with `wider` and the same instructions on master `m02`.
fn two_masters(paths: Vec<Path>, wider: Vec<Path>, targets: &[TtPoint]) -> Session {
    let snap = |target: &TtPoint| TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, *target);
    let mut s = session(paths, &[], &targets.iter().map(snap).collect::<Vec<_>>());
    s.edit("second master", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let (light, bold) = (font.axes.at([0.0]), font.axes.at([100.0]));
        let mut second = font.default_master()?.clone();
        (second.id, second.name, second.location) = ("m02".into(), "Bold".into(), bold);
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = light;
        masters.push(second);
        let mut g = font.glyph_mut("I")?;
        let mut layer = g.layer_mut("m01").unwrap().clone();
        (layer.id, layer.master) = ("m02".into(), "m02".into());
        layer.shapes = wider.into_iter().map(Shape::Path).collect();
        g.layers.push(layer);
        Ok(())
    })
    .unwrap();
    s
}

/// A step that moves the hints stored as positions leaves the references to nodes to the upkeep.
#[test]
fn a_batch_that_moves_stored_hints_and_merges_paths_keeps_the_references() {
    let bar = Path::new(true, vec![line(150.0, 300.0), line(300.0, 300.0), line(300.0, 400.0), line(150.0, 400.0)]);
    let snap = |target| TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, target);
    let mut s = session(
        vec![Path::rect(100.0, 0.0, 200.0, 700.0), bar],
        &[PsHint::stem(false, Edge::Value(100.0), Edge::Value(200.0))],
        &[snap(tt_node(0, 2)), snap(tt_node(1, 1))],
    );
    let steps = json!([
        {"command": "path.removeOverlap", "params": {"glyph": "I"}},
        {"command": "spacing.setLeftSidebearing", "params": {"glyphs": ["I"], "value": 110}},
    ]);
    let out = run_undoable(&mut s, "command.batch", json!({"steps": steps}));
    assert_eq!(layer(&s).shapes.len(), 1);
    assert_eq!(ps(&s)[0].edges(&layer(&s)).unwrap(), (110.0, 210.0), "the stored stem");
    assert_eq!(tt_places(&s, "m01"), [Some((210.0, 700.0)), Some((310.0, 300.0))], "{out}");
}

/// The references follow each step of a batch or a macro by itself: one step adds nodes and another moves the outline, so that
/// no node is where it was, with a hint stored as a position (which the move changes) and without one.
#[test]
fn references_follow_each_step_of_a_batch() {
    let step = |id: &str, params: Value| json!({"command": id, "params": params});
    // The first adds (150, 700) before the node at (100, 700), the second (150, 0) before the one at (200, 0).
    let top = || step("path.insertNode", json!({"glyph": "I", "segment": [0, 3]}));
    let foot = || step("path.insertNode", json!({"glyph": "I", "segment": [0, 1]}));
    let shift = || step("spacing.setLeftSidebearing", json!({"glyphs": ["I"], "value": 110}));
    let batch = |steps: Vec<Value>| json!({"steps": steps});
    let table = [
        ("nodes, then the move", batch(vec![top(), shift()])),
        ("the move, then nodes", batch(vec![shift(), top()])),
        ("nodes on both sides of the move", batch(vec![top(), shift(), foot()])),
        ("a batch in a batch", batch(vec![step("command.batch", batch(vec![top(), shift()])), foot()])),
        ("for all masters", json!({"steps": [top(), shift(), foot()], "everyMaster": true})),
    ];
    let places = [Some((210.0, 0.0)), Some((110.0, 700.0))];
    for stored in [false, true] {
        let ps_hint = PsHint::stem(false, Edge::Value(100.0), Edge::Value(200.0));
        let snap = |n: usize| TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, tt_node(0, n));
        let start =
            || session(vec![Path::rect(100.0, 0.0, 200.0, 700.0)], if stored { std::slice::from_ref(&ps_hint) } else { &[] }, &[snap(1), snap(3)]);
        for (what, steps) in &table {
            let mut s = start();
            let out = run_undoable(&mut s, "command.batch", steps.clone());
            assert_eq!(tt_places(&s, "m01"), places, "{what}, stored {stored}: {out}");
            assert!(out.get("hintUpkeep").is_none(), "{what}, stored {stored}: {out}");
            if stored {
                assert_eq!(ps(&s)[0].edges(&layer(&s)).unwrap(), (110.0, 210.0), "{what}: the stored stem");
            }
        }
        let mut s = start();
        let steps = [top(), shift()];
        let macro_of = json!({"format": "glyphcraft.macro", "version": 1, "title": "Both", "description": "", "steps": steps});
        let out = run_undoable(&mut s, "script.run", json!({"macro": macro_of}));
        assert_eq!(tt_places(&s, "m01"), places, "a macro, stored {stored}: {out}");
    }
}

/// What a step removed is reported, whatever the steps after it do.
#[test]
fn a_batch_reports_what_each_step_removed() {
    let mut s = stem();
    // The same outline again: at the end every node is back where it was.
    let nodes = json!([{"x": 100, "y": 0}, {"x": 200, "y": 0}, {"x": 200, "y": 700}, {"x": 100, "y": 700}]);
    let steps = json!([
        {"command": "edit.delete", "params": {"glyph": "I", "shapes": [0]}},
        {"command": "path.addPath", "params": {"glyph": "I", "nodes": nodes, "closed": true}},
    ]);
    let out = run_undoable(&mut s, "command.batch", json!({"steps": steps}));
    assert_eq!(layer(&s).shapes.len(), 1);
    assert_eq!(out["hintUpkeep"]["removed"].as_array().map(Vec::len), Some(1), "{out}");
    assert!(tt(&s).is_empty(), "{out}");
}

/// The commands Add Variation runs on the copy are followed one by one too, although the font before it has no such layer.
#[test]
fn references_follow_the_commands_of_a_new_variation() {
    let snap = TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, tt_node(0, 3));
    let mut s = session(vec![Path::rect(100.0, 0.0, 200.0, 700.0)], &[], &[snap]);
    let commands = json!([
        {"command": "path.insertNode", "params": {"glyph": "I", "layer": "$master", "segment": [0, 3]}},
        {"command": "path.insertNode", "params": {"glyph": "I", "layer": "$master", "segment": [0, 1]}},
    ]);
    let out = run_undoable(&mut s, "font.addVariation", json!({"axis": {"tag": "wdth", "name": "Width"}, "location": 75, "commands": commands}));
    let id = out["master"]["id"].as_str().unwrap().to_string();
    let Shape::Path(path) = s.font().unwrap().glyph("I").unwrap().layer(&id).unwrap().shapes[0].clone() else { panic!("no path") };
    assert_eq!(path.nodes.len(), 6);
    assert_eq!(tt_places(&s, &id), [Some((100.0, 700.0))], "{out}");
    assert_eq!(tt_places(&s, "m01"), [Some((100.0, 700.0))], "{out}");
}

/// A drawing that is put in place of another brings its own hints and guides, which stay on its nodes although those of both
/// read the same: nothing is followed from the drawing that went.
#[test]
fn a_drawing_put_back_keeps_its_own_references() {
    let snap = TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, tt_node(0, 1));
    let other = Path::new(true, [(110.0, 0.0), (210.0, 0.0), (210.0, 700.0), (160.0, 700.0), (110.0, 700.0)].map(|(x, y)| line(x, y)).to_vec());
    let mut guide = Guide { x: 100.0, angle: 90.0, ..Guide::default() };
    guide_data::set_links(&mut guide, &[Link::local(0, 1)]).unwrap();
    let start = || {
        let mut s = session(vec![Path::rect(100.0, 0.0, 200.0, 700.0)], &[], std::slice::from_ref(&snap));
        s.edit("the other drawing", |font| {
            let mut g = font.glyph_mut("I")?;
            g.layer_mut("m01").unwrap().info.guides = vec![guide.clone()];
            let mut backup = g.layer_mut("m01").unwrap().clone();
            (backup.id, backup.shapes) = ("kept".into(), vec![Shape::Path(other.clone())]);
            let (shapes, info) = (backup.shapes.clone(), backup.info.clone());
            let background = Background { shapes: shapes.clone(), hints: info.hints.clone(), guides: info.guides.clone(), ..Default::default() };
            g.layer_mut("m01").unwrap().info.background = Some(background);
            g.layers.push(backup);
            drop(g);
            let mut copied = font.glyph_mut("l")?;
            let layer = copied.layer_mut("m01").unwrap();
            (layer.shapes, layer.info) = (shapes, info);
            Ok(())
        })
        .unwrap();
        s
    };
    let links = |s: &Session| guide_data::links(&layer(s).info.guides[0]);
    let add = json!({"command": "path.insertNode", "params": {"glyph": "I", "segment": [0, 3]}});
    let copied = start().execute("edit.copy", &json!({"glyphs": ["l"]})).unwrap()["json"].clone();
    for (id, params) in [
        ("path.swapWithBackground", json!({"glyph": "I", "layer": "m01"})),
        ("layers.useAsMaster", json!({"glyphs": ["I"], "layer": "kept"})),
        ("edit.pasteSpecial", json!({"mode": "selected", "targets": ["I"], "json": copied})),
    ] {
        let mut s = start();
        let out = run_undoable(&mut s, id, params.clone());
        assert_eq!(tt_places(&s, "m01"), [Some((210.0, 0.0))], "{id}: {out}");
        assert_eq!(links(&s), [Link::local(0, 1)], "{id}: {out}");
        assert!(out.get("hintUpkeep").is_none(), "{id}: {out}");
        let mut s = start();
        let out = run_undoable(&mut s, "command.batch", json!({"steps": [add, {"command": id, "params": params}]}));
        assert_eq!(tt_places(&s, "m01"), [Some((210.0, 0.0))], "{id} after another step: {out}");
    }

    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-hints-put-back-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = session(vec![Path::rect(100.0, 0.0, 200.0, 700.0)], &[], &[snap]);
    s.execute("file.saveAs", &json!({"path": dir.join("font.glyphcraft").to_string_lossy()})).unwrap();
    for (id, params) in [
        ("file.revertToSaved", json!({})),
        ("file.revertGlyph", json!({"glyphs": ["I"]})),
        ("file.revertGlyph", json!({"glyphs": ["I"], "layers": ["m01"]})),
    ] {
        s.execute("path.insertNode", &json!({"glyph": "I", "segment": [0, 3]})).unwrap();
        s.execute("spacing.setLeftSidebearing", &json!({"glyphs": ["I"], "value": 110})).unwrap();
        let out = run_undoable(&mut s, id, params.clone());
        assert_eq!(tt_places(&s, "m01"), [Some((200.0, 0.0))], "{id} {params}: {out}");
        assert!(out.get("hintUpkeep").is_none(), "{id} {params}: {out}");
    }
    // The deletion's report goes with the deletion.
    for back in [json!({"command": "file.revertToSaved"}), json!({"command": "file.revertGlyph", "params": {"glyphs": ["I"]}})] {
        let steps = json!([{"command": "edit.delete", "params": {"glyph": "I", "points": [[0, 1]]}}, back, add]);
        let out = s.execute("command.batch", &json!({"steps": steps})).unwrap();
        assert_eq!(tt_places(&s, "m01"), [Some((200.0, 0.0))], "{back}: {out}");
        assert!(out.get("hintUpkeep").is_none(), "{back}: {out}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every layer a move matches takes the hints stored as positions along, when all its paths move.
#[test]
fn a_matched_move_takes_the_stored_hints_of_each_layer_along() {
    let edges = |s: &Session, id: &str| {
        let l = s.font().unwrap().glyph("I").unwrap().layer(id).unwrap().clone();
        ps_hints(&l).unwrap()[0].1.edges(&l).unwrap()
    };
    let off = |x: f64, y: f64| Node::new(x, y, NodeKind::OffCurve);
    let dot = || Path::new(true, vec![off(0.0, 800.0), off(50.0, 850.0), off(0.0, 900.0), off(-50.0, 850.0)]);
    // The dot reaches from x -37.5 to 37.5.
    let whole = json!({"shapes": [0, 1]});
    let stem_only = json!({"points": [[0, 0], [0, 1], [0, 2], [0, 3]]});
    let table = [
        ("selection.move", json!({"dx": 10, "dy": 0}), &whole, 10.0),
        ("selection.setPosition", json!({"x": -27.5}), &whole, 10.0),
        // The dot has no node on the curve, and stays.
        ("selection.move", json!({"dx": 10, "dy": 0}), &stem_only, 0.0),
    ];
    for (id, by, what, moved) in table {
        let mut s = two_masters(vec![Path::rect(100.0, 0.0, 200.0, 700.0), dot()], vec![Path::rect(100.0, 0.0, 220.0, 700.0), dot()], &[]);
        s.edit("stored hints", |font| {
            let mut g = font.glyph_mut("I")?;
            for (id, right) in [("m01", 200.0), ("m02", 220.0)] {
                set_ps_hints(g.layer_mut(id).unwrap(), &[PsHint::stem(false, Edge::Value(100.0), Edge::Value(right))]).unwrap();
            }
            Ok(())
        })
        .unwrap();
        let mut params = json!({"glyph": "I", "layer": "m01", "matchLayers": true});
        for more in [&by, what] {
            params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        }
        s.execute(id, &params).unwrap();
        assert_eq!(edges(&s, "m01"), (100.0 + moved, 200.0 + moved), "{params}");
        assert_eq!(edges(&s, "m02"), (100.0 + moved, 220.0 + moved), "{params}");
    }
}

/// Every command that combines paths moves the instructions as Remove Overlap does, run by itself and as a step for all masters.
#[test]
fn instructions_move_to_the_crossings_whatever_combined_the_paths() {
    let bar = |right: f64| Path::new(true, vec![line(150.0, 300.0), line(right, 300.0), line(right, 400.0), line(150.0, 400.0)]);
    let crossed = |stem: f64, right: f64| vec![Path::rect(100.0, 0.0, stem, 700.0), bar(right)];
    // The edge that ends at (100, 0) goes on to (110, 0), and the one up from (100, -10) crosses it.
    let open = |x: f64| vec![Path::new(true, vec![line(0.0, 0.0), line(x + 10.0, 0.0), line(x, -10.0), line(x, 100.0), line(0.0, 100.0)])];
    let crossing = TtPoint::Intersection { a: NodeRef::new(0, 2), b: NodeRef::new(1, 1) };
    // The command, what is instructed, and where that is afterwards on both masters. The bar's nodes 0 and 1 are its left and
    // right end: the stem covers the one, and the other goes with the bar.
    let (thin, bold) = ((200.0, 300.0), (220.0, 300.0));
    let both = |target: TtPoint| (crossed(200.0, 300.0), crossed(220.0, 320.0), vec![target, crossing], vec![thin, thin], vec![bold, bold]);
    let corner = (open(100.0), open(120.0), vec![tt_node(0, 1), tt_node(0, 2)], vec![(100.0, 0.0); 2], vec![(120.0, 0.0); 2]);
    let table = [
        ("path.removeOverlap", both(tt_node(1, 0))),
        ("path.removeOverlapForAllMasters", both(tt_node(1, 0))),
        ("transform.booleanUnion", both(tt_node(1, 0))),
        ("transform.booleanSubtract", both(tt_node(1, 1))),
        ("transform.booleanIntersect", both(tt_node(1, 1))),
        ("transform.booleanExclude", both(crossing)),
        ("path.eraseOpenCorners", corner),
    ];
    for (id, (paths, wider, targets, on_first, on_second)) in table {
        let on = |places: &[(f64, f64)]| places.iter().copied().map(Some).collect::<Vec<_>>();
        let mut s = two_masters(paths, wider, &targets);
        let before = s.doc().unwrap().font.clone();
        let params = if id.ends_with("Masters") { json!({"glyph": "I"}) } else { json!({"glyph": "I", "layer": "m01"}) };
        let out = run_undoable(&mut s, id, params.clone());
        assert_eq!(tt_places(&s, "m01"), on(&on_first), "{id}: {out}");
        assert_eq!(out["hintUpkeep"], json!({"removed": [], "unlinked": 0, "moved": if id.ends_with("Masters") { 4 } else { 2 }}), "{id}");

        s.execute("edit.undo", &json!({})).unwrap();
        assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id}: undone");
        let step = json!({"steps": [{"command": id, "params": params}], "everyMaster": true});
        let out = run_undoable(&mut s, "command.batch", step);
        assert_eq!(tt_places(&s, "m01"), on(&on_first), "{id} as a step: {out}");
        assert_eq!(tt_places(&s, "m02"), on(&on_second), "{id} as a step, second master: {out}");
    }
}

/// Where only crossings make up a contour, as a counter between bars, it is none of the paths before, and nothing goes to its nodes.
#[test]
fn a_contour_made_of_crossings_takes_no_hint_of_a_path_that_is_gone() {
    let bar = |x: f64| Path::rect(x, 12.0, x + 100.0, 688.0);
    let grid = vec![bar(12.0), bar(212.0), bar(412.0), Path::rect(0.0, 0.0, 524.0, 24.0), Path::rect(0.0, 677.0, 524.0, 700.0)];
    let mut s = session(grid, &[PsHint::stem(true, node(0, 0), node(0, 3)), PsHint::stem(true, node(3, 0), node(3, 3))], &[]);
    let out = run_undoable(&mut s, "path.removeOverlap", json!({"glyph": "I"}));
    let l = layer(&s);
    assert_eq!(l.shapes.len(), 3, "an outline and two counters");
    let hints = ps(&s);
    assert_eq!((hints[0].origin, hints[0].other), (Edge::Value(12.0), Some(Edge::Value(688.0))), "{out}");
    assert!(matches!((hints[1].origin, hints[1].other), (Edge::Node(_), Some(Edge::Node(_)))), "the crossbar's nodes are in the outline");
    assert_eq!(hints[1].edges(&l).unwrap(), (0.0, 24.0));

    let cross = vec![Path::rect(100.0, 0.0, 200.0, 700.0), Path::rect(0.0, 300.0, 500.0, 400.0)];
    let mut s = session(cross, &[PsHint::stem(true, node(0, 0), node(0, 3))], &[]);
    let out = run_undoable(&mut s, "transform.booleanIntersect", json!({"glyph": "I"}));
    let hint = &ps(&s)[0];
    assert_eq!((hint.origin, hint.other), (Edge::Value(0.0), Some(Edge::Value(700.0))), "{out}");
}

/// An instruction moves to a crossing only when the edit says that it combined paths.
#[test]
fn only_paths_that_were_combined_move_their_instructions() {
    let s = two_masters(
        vec![Path::rect(100.0, 0.0, 200.0, 700.0), Path::rect(150.0, 300.0, 300.0, 400.0)],
        vec![Path::rect(100.0, 0.0, 220.0, 700.0), Path::rect(150.0, 300.0, 320.0, 400.0)],
        &[tt_node(1, 0)],
    );
    let before = s.font().unwrap().clone();
    let mut after = before.clone();
    {
        let mut g = after.glyph_mut("I").unwrap();
        for (layer, stem, right) in [("m01", 200.0, 300.0), ("m02", 220.0, 320.0)] {
            let outline = [(100.0, 0.0), (stem, 0.0), (stem, 300.0), (right, 300.0), (right, 400.0), (stem, 400.0), (stem, 700.0), (100.0, 700.0)];
            g.layer_mut(layer).unwrap().shapes = vec![Shape::Path(Path::new(true, outline.map(|(x, y)| line(x, y)).to_vec()))];
        }
    }
    let moved = |says: &glyphcraft_hinting::Renumbered| {
        let (_, report) = glyphcraft_hinting::remap_after_edit(&before, after.clone(), says).unwrap();
        (report.moved, report.removed.len())
    };
    let mut says = glyphcraft_hinting::Renumbered::default();
    assert_eq!(moved(&says), (0, 2));
    says.overlap = true;
    assert_eq!(moved(&says), (2, 0));
}

#[test]
fn expand_outline_unlinks_the_stroked_path_and_keeps_the_others() {
    // Path 0 is an open stroked line; path 1 a stem whose hints must follow it.
    let stroke = Path::new(false, vec![line(400.0, 100.0), line(400.0, 600.0)]);
    let mut s = session(
        vec![stroke, Path::rect(100.0, 0.0, 200.0, 700.0)],
        &[PsHint::stem(false, node(0, 0), node(1, 1)), PsHint::stem(true, node(1, 0), node(1, 3))],
        &[TtInstruction {
            origin: Some(tt_node(1, 0)),
            ..TtInstruction::new(TtKind::Stem { stem: StemRef::Auto, triple: None }, Direction::Horizontal, tt_node(0, 1))
        }],
    );
    s.execute("path.setStroke", &json!({"glyph": "I", "shapes": [0], "width": 40})).unwrap();
    let out = run_undoable(&mut s, "path.expandOutline", json!({"glyph": "I"}));
    let l = layer(&s);
    let hints = ps(&s);
    assert_eq!(hints[0].origin, Edge::Value(400.0), "the stroked line's node is gone: its x stays");
    assert_eq!(hints[0].edges(&l).unwrap(), (200.0, 400.0));
    assert_eq!(hints[1].edges(&l).unwrap(), (0.0, 700.0));
    assert!(tt(&s).is_empty(), "{out}");
    assert_eq!(out["hintUpkeep"]["removed"].as_array().map(Vec::len), Some(1), "{out}");
}

#[test]
fn moving_nodes_keeps_the_references_as_they_are() {
    // (200, 700) moves onto no other node's place; the structure is unchanged.
    let mut s = stem();
    let before = layer(&s).info.hints.clone();
    s.execute("selection.move", &json!({"glyph": "I", "points": [[0, 2], [0, 3]], "dx": 0, "dy": 50})).unwrap();
    assert_eq!(layer(&s).info.hints, before);
    assert_eq!(ps(&s)[0].edges(&layer(&s)).unwrap(), (0.0, 750.0));
}

/// Moving the stem up by its own height puts its new bottom nodes on the old top places; the
/// links stay on the nodes that moved.
#[test]
fn moving_a_contour_by_the_gap_between_its_nodes_keeps_every_link_on_its_node() {
    let mut s = stem();
    let before = layer(&s).info.hints.clone();
    s.execute("selection.move", &json!({"glyph": "I", "points": [[0, 0], [0, 1], [0, 2], [0, 3]], "dx": 0, "dy": 700})).unwrap();
    assert_eq!(layer(&s).info.hints, before);
    assert_eq!(ps(&s)[0].edges(&layer(&s)).unwrap(), (700.0, 1400.0));
    assert_eq!(tt_place(&s, tt(&s)[0].target), (200.0, 1400.0));
}

/// "=": two identical bars, moved up by the gap between them; the lower bar lands on the upper
/// bar's old places, and each bar keeps its own hint.
#[test]
fn identical_contours_moved_onto_each_others_places_keep_their_own_links() {
    let mut s = session(
        vec![Path::rect(100.0, 0.0, 200.0, 100.0), Path::rect(100.0, 300.0, 200.0, 400.0)],
        &[PsHint::stem(true, node(0, 0), node(0, 3)), PsHint::stem(true, node(1, 0), node(1, 3))],
        &[],
    );
    let before = layer(&s).info.hints.clone();
    let all: Vec<[usize; 2]> = (0..2).flat_map(|p| (0..4).map(move |n| [p, n])).collect();
    s.execute("selection.move", &json!({"glyph": "I", "points": all, "dx": 0, "dy": 300})).unwrap();
    assert_eq!(layer(&s).info.hints, before);
    let edges: Vec<(f64, f64)> = ps(&s).iter().map(|h| h.edges(&layer(&s)).unwrap()).collect();
    assert_eq!(edges, vec![(300.0, 400.0), (600.0, 700.0)]);
}

/// A drag previews each step from the interaction's snapshot; the upkeep runs on every preview
/// and the commit leaves one undo step with the links of the last preview.
#[test]
fn an_interaction_keeps_the_links_of_its_last_preview_in_one_undo_step() {
    let mut s = stem();
    let (undo, before) = (s.doc().unwrap().history.undo.len(), layer(&s).info.hints.clone());
    s.begin("Drag").unwrap();
    s.preview("selection.move", &json!({"glyph": "I", "points": [[0, 0], [0, 1], [0, 2], [0, 3]], "dx": 0, "dy": 700})).unwrap();
    assert_eq!(ps(&s)[0].edges(&layer(&s)).unwrap(), (700.0, 1400.0));
    let out = s.preview("path.insertNode", &json!({"glyph": "I", "segment": [0, 1]})).unwrap();
    assert!(out.get("hintUpkeep").is_none(), "nothing was unlinked or removed: {out}");
    assert!(s.commit().unwrap());
    let h = &ps(&s)[0];
    assert_eq!((h.origin, h.other), (node(0, 0), Some(node(0, 4))));
    assert_eq!(h.edges(&layer(&s)).unwrap(), (0.0, 700.0), "the move was replaced by the insertion");
    assert_eq!(tt_place(&s, tt(&s)[0].target), (200.0, 700.0));
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(layer(&s).info.hints, before);
    assert_eq!(layer(&s).shapes.len(), 1);
}

fn read_tree(dir: &std::path::Path, root: &std::path::Path, out: &mut glyphcraft_io_glyphs::Files) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            read_tree(&p, root, out);
        } else {
            out.insert(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&p).unwrap());
        }
    }
}

/// The cost of the upkeep step after a node is inserted in one glyph of Inter Roman, with and
/// without hints on that glyph.
/// `cargo test --release -p glyphcraft-engine --test engine hint_upkeep:: -- --ignored --nocapture`.
#[test]
#[ignore = "speed measure"]
fn upkeep_per_edit_on_inter() {
    use glyphcraft_engine::model::Font;
    use glyphcraft_hinting::remap_after_edit;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/inter/src/Inter-Roman.glyphspackage");
    if !dir.is_dir() {
        return;
    }
    let mut files = glyphcraft_io_glyphs::Files::new();
    read_tree(&dir, &dir, &mut files);
    let plain = glyphcraft_io_glyphs::read_package(&files).unwrap();
    let edit = |font: &Font| {
        let mut f = font.clone();
        let mut g = f.glyphs.get_mut("n").unwrap();
        let p = g.layers[0]
            .shapes
            .iter_mut()
            .find_map(|s| match s {
                Shape::Path(p) => Some(p),
                _ => None,
            })
            .unwrap();
        let n = p.nodes[0].clone();
        p.nodes.insert(0, Node { x: n.x + 1.0, ..n });
        drop(g);
        f
    };
    let hinted = {
        let mut f = plain.clone();
        let mut g = f.glyphs.get_mut("n").unwrap();
        let layer = &mut g.layers[0];
        set_ps_hints(layer, &[PsHint::stem(true, node(0, 2), node(0, 5))]).unwrap();
        set_tt_instructions(layer, &[TtInstruction::new(TtKind::Snap { zone: ZoneRef::Auto }, Direction::Vertical, tt_node(0, 3))]).unwrap();
        drop(g);
        f
    };
    const EDITS: u32 = 200;
    for (what, before) in [("no hints", plain), ("hints", hinted)] {
        let after = edit(&before);
        let mut total = std::time::Duration::ZERO;
        let mut changed = false;
        for _ in 0..EDITS {
            let next = after.clone();
            let t = std::time::Instant::now();
            let (out, _) = remap_after_edit(&before, next, &Default::default()).unwrap();
            total += t.elapsed();
            changed = !out.glyph("n").is_some_and(|g| Arc::ptr_eq(g, after.glyph("n").unwrap()));
        }
        assert_eq!(changed, what == "hints");
        println!("{} glyphs, {what}: upkeep {:?}/edit", before.glyphs.len(), total / EDITS);
    }
}
