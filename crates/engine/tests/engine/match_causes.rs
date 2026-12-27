//! `causes` of `interpolation.checkCompatibility`: why the masters of a glyph don't match, which one is at fault, and a
//! repair that settles it.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Axis, Component, Glyph, Layer, Master, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

/// A corner, a straight side and a round one: every start node and every direction reads differently.
fn drop_shape(grow: f64) -> Path {
    let line = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
    let off = |x: f64, y: f64| Node::new(x, y, NodeKind::OffCurve);
    let curve = |x: f64, y: f64| Node::new(x, y, NodeKind::Curve);
    Path::new(true, vec![line(300.0, 0.0), line(420.0 + grow, 0.0), off(500.0 + grow, 90.0), off(430.0 + grow, 300.0), curve(320.0, 340.0 + grow)])
}

fn shapes(grow: f64) -> [Path; 2] {
    [Path::rect(0.0, 0.0, 100.0 + grow, 160.0 + grow), drop_shape(grow)]
}

/// A font whose glyph `xx` has these drawings, light to bold; `box` is a square.
fn session(drawings: Vec<Vec<Shape>>) -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        // The glyphs of a new font have layers of its first master, which goes.
        font.glyphs.retain(|_| false);
        let masters = Arc::make_mut(&mut font.masters);
        masters.clear();
        for i in 0..drawings.len() {
            masters.push(Master {
                id: format!("m{i}"),
                name: format!("Weight {i}"),
                location: PerAxis::as_read(vec![300.0 + 100.0 * i as f64]),
                ..Default::default()
            });
        }
        let glyph = |name: &str, drawings: Vec<Vec<Shape>>| {
            let mut g = Glyph::new(name);
            let layer = |(i, shapes): (usize, Vec<Shape>)| Layer { shapes, ..Layer::new(format!("m{i}"), 600.0) };
            g.layers = drawings.into_iter().enumerate().map(layer).collect();
            g
        };
        let square = |i: usize| vec![Shape::Path(Path::rect(0.0, 0.0, 100.0 + 10.0 * i as f64, 160.0 + 10.0 * i as f64))];
        font.glyphs.push(glyph("box", (0..drawings.len()).map(square).collect()));
        font.glyphs.push(glyph("xx", drawings));
        Ok(())
    })
    .unwrap();
    s
}

fn causes(s: &mut Session) -> Vec<Value> {
    let asked = json!({"glyphs": ["xx"], "startPoints": true, "enforceAll": true});
    let reply = s.execute("interpolation.checkCompatibility", &asked).unwrap();
    reply.pointer("/glyphs/0/causes").and_then(Value::as_array).cloned().unwrap_or_default()
}

fn repair(s: &mut Session, steps: &Value) {
    for step in steps.as_array().unwrap() {
        assert_eq!(step["params"]["matchLayers"], json!(false), "{step}");
        s.execute(step["command"].as_str().unwrap(), &step["params"]).unwrap_or_else(|e| panic!("{step}: {e}"));
    }
}

/// What is done to one drawing, the cause that has to be said, and whether the engine repairs it.
type Case = (&'static str, bool, fn([Path; 2]) -> Vec<Shape>);

const CASES: [Case; 9] = [
    ("empty", true, |_| Vec::new()),
    ("kinds", true, |[_, _]| vec![Shape::Component(Component::new("box", 0.0, 0.0)), Shape::Component(Component::new("drop", 0.0, 0.0))]),
    ("components", false, |[a, b]| vec![Shape::Path(a), Shape::Path(b), Shape::Component(Component::new("box", 0.0, 0.0))]),
    ("paths", false, |[a, _]| vec![Shape::Path(a)]),
    ("order", true, |[a, b]| vec![Shape::Path(b), Shape::Path(a)]),
    ("nodes", false, |[a, mut b]| {
        b.nodes.insert(1, Node::new(360.0, 0.0, NodeKind::Line));
        vec![Shape::Path(a), Shape::Path(b)]
    }),
    ("types", false, |[a, _]| {
        let corners = [(300.0, 0.0), (420.0, 0.0), (500.0, 90.0), (430.0, 300.0), (320.0, 340.0)];
        let flat = Path::new(true, corners.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
        vec![Shape::Path(a), Shape::Path(flat)]
    }),
    ("direction", true, |[a, mut b]| {
        b.reverse();
        vec![Shape::Path(a), Shape::Path(b)]
    }),
    ("start", true, |[a, mut b]| {
        b.nodes.rotate_left(1);
        vec![Shape::Path(a), Shape::Path(b)]
    }),
];

fn good(i: usize) -> [Path; 2] {
    shapes(12.0 * i as f64)
}

/// The faulty drawing among `count`, at `at`.
fn with_fault(count: usize, at: usize, fault: fn([Path; 2]) -> Vec<Shape>) -> Session {
    let one = |i: usize| if i == at { fault(good(i)) } else { good(i).map(Shape::Path).into() };
    let mut s = session((0..count).map(one).collect());
    s.edit("setup", |font| {
        let mut g = Glyph::new("drop");
        g.layers = (0..count).map(|i| Layer { shapes: vec![Shape::Path(good(i)[1].clone())], ..Layer::new(format!("m{i}"), 600.0) }).collect();
        font.glyphs.push(g);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn every_cause_names_the_master_that_differs_from_the_others_and_its_repair_settles_it() {
    let matching = |count: usize| session((0..count).map(|i| good(i).map(Shape::Path).into()).collect());
    assert_eq!((causes(&mut matching(3)), causes(&mut matching(2))), (Vec::new(), Vec::new()), "drawings that match have none");
    for (cause, repairs, fault) in CASES {
        for at in 0..3 {
            let mut s = with_fault(3, at, fault);
            let found = causes(&mut s);
            let first = found.first().unwrap_or_else(|| panic!("{cause} in {at}: nothing"));
            assert_eq!((first["cause"].as_str(), first["layer"].as_str()), (Some(cause), Some(&*format!("m{at}"))), "{cause} in {at}: {found:?}");
            // A path that runs the other way may still have the same nodes one after the other.
            let stops = cause != "direction";
            assert_eq!((found.len(), &first["majority"], &first["stops"]), (1, &json!(true), &json!(stops)), "{cause} in {at}: {found:?}");
            assert_eq!(first.get("repair").is_some(), repairs, "{cause} in {at}: {first}");
            if repairs {
                repair(&mut s, &first["repair"]);
                assert_eq!(causes(&mut s), Vec::<Value>::new(), "{cause} in {at} is repaired");
            }
        }
    }
}

/// A path that begins elsewhere comes with the node at which the others begin it, in each of two masters where either may
/// be the wrong one.
#[test]
fn a_start_elsewhere_names_the_node_where_the_others_begin() {
    let fault = CASES.into_iter().find(|(cause, ..)| *cause == "start").unwrap().2;
    let start = |path: &Path| path.nodes[path.start()].point();
    for count in [2, 3] {
        let mut s = with_fault(count, 1, fault);
        let told = causes(&mut s).remove(0);
        let shape = told["shape"].as_u64().unwrap() as usize;
        for (layer, node, wrong) in [("layer", "begin", true), ("against", "beginAgainst", false)] {
            if count == 3 && !wrong {
                assert!(told.get(node).is_none(), "{told}");
                continue;
            }
            let id = told[layer].as_str().unwrap();
            let at: usize = id.get(1..).unwrap().parse().unwrap();
            let glyph = s.font().unwrap().glyph("xx").unwrap().clone();
            let Shape::Path(path) = &glyph.layers.iter().find(|l| l.id == id).unwrap().shapes[shape] else { panic!("a path") };
            let there = path.nodes[told[node].as_u64().unwrap() as usize].point();
            // The faulty drawing is asked for the right start; the right one for where the faulty one begins.
            let Shape::Path(faulty) = &fault(good(at))[shape] else { panic!("a path") };
            let expected = if at == 1 { start(&good(at)[shape]) } else { start(faulty) };
            assert_eq!(there, expected, "{count} masters, {node}: {told}");
        }
    }
}

/// Of two masters neither is the wrong one: both are named, and either can follow the other.
#[test]
fn of_two_masters_either_can_be_repaired() {
    for (cause, _, fault) in CASES.into_iter().filter(|(cause, repairs, _)| *repairs && *cause != "empty") {
        for side in ["repair", "repairAgainst"] {
            let mut s = with_fault(2, 1, fault);
            let found = causes(&mut s);
            assert_eq!((found.len(), &found[0]["cause"], &found[0]["majority"]), (1, &json!(cause), &json!(false)), "{found:?}");
            repair(&mut s, &found[0][side]);
            assert_eq!(causes(&mut s), Vec::<Value>::new(), "{cause}, {side}");
        }
    }
}

/// The nodes of a path that begins elsewhere may lie nearer to the others' when it is read backwards; its area says that it
/// runs the right way.
#[test]
fn a_path_that_only_begins_elsewhere_is_never_turned_round() {
    let line = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
    let off = |x: f64, y: f64| Node::new(x, y, NodeKind::OffCurve);
    let leaf = |by: usize| {
        let curve = Node::new(0.0, 700.0, NodeKind::Curve);
        let mut path = Path::new(true, vec![line(0.0, 0.0), off(60.0, 120.0), off(60.0, 500.0), curve, line(-100.0, 700.0), line(-100.0, 0.0)]);
        path.nodes.rotate_left(by);
        vec![Shape::Path(path)]
    };
    let mut s = session(vec![leaf(0), leaf(3)]);
    let reply = s.execute("interpolation.checkCompatibility", &json!({"glyphs": ["xx"], "startPoints": true, "enforceAll": true})).unwrap();
    let starts = reply.pointer("/glyphs/0/starts").and_then(Value::as_array).unwrap();
    assert!(starts.iter().all(|start| start["reverse"] == json!(false)), "{starts:?}");
    let found = causes(&mut s);
    assert_eq!((found.len(), &found[0]["cause"]), (1, &json!("start")), "{found:?}");
    repair(&mut s, &found[0]["repair"]);
    assert_eq!(causes(&mut s), Vec::<Value>::new());
}

/// A round dot in every master. In the one at fault it begins halfway round: the masters match, and between them the dot
/// folds to a speck. That master alone is named, wherever it stands, with the styles that break and the repair.
#[test]
fn a_dot_that_begins_elsewhere_names_the_styles_it_breaks_and_only_the_master_at_fault() {
    let dot = |radius: f64, by: usize| {
        let mut nodes: Vec<Node> = Vec::new();
        for (x, y) in [(1.0f64, 0.0f64), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
            let at = |along: f64| (300.0 + radius * (x - y * along), 300.0 + radius * (y + x * along));
            let ((x0, y0), (x1, y1)) = (at(-0.55), at(0.55));
            nodes.extend([
                Node::new(x0, y0, NodeKind::OffCurve),
                Node::new(300.0 + radius * x, 300.0 + radius * y, NodeKind::Curve),
                Node::new(x1, y1, NodeKind::OffCurve),
            ]);
        }
        nodes.rotate_left(1 + by);
        vec![Shape::Path(Path::new(true, nodes))]
    };
    for at in 0..3 {
        let mut s = session((0..3).map(|i| dot(60.0 + 20.0 * i as f64, if i == at { 6 } else { 0 })).collect());
        for (name, wght) in [("First", 300), ("Lower", 350), ("Upper", 450)] {
            s.execute("font.instance.add", &json!({"styleName": name, "axes": {"wght": wght}})).unwrap();
        }
        let found = causes(&mut s);
        assert_eq!(found.len(), 1, "{at}: {found:?}");
        assert_eq!(
            (&found[0]["cause"], &found[0]["layer"], &found[0]["stops"]),
            (&json!("start"), &json!(format!("m{at}")), &json!(false)),
            "{found:?}"
        );
        let names: Vec<&str> = found[0]["breaks"].as_array().unwrap().iter().map(|b| b["name"].as_str().unwrap()).collect();
        let expected: &[&str] = [&["Lower"][..], &["Lower", "Upper"], &["Upper"]][at];
        assert_eq!(names, expected, "{found:?}");
        repair(&mut s, &found[0]["repair"]);
        assert_eq!(causes(&mut s), Vec::<Value>::new(), "{at}");
    }
}

/// The masters match node by node, and one of them is torn: that is no "No problems".
#[test]
fn a_master_that_crosses_itself_or_has_a_handle_that_points_back_is_named() {
    let line = |x: f64, y: f64| Node::new(x, y, NodeKind::Line);
    let off = |x: f64, y: f64| Node::new(x, y, NodeKind::OffCurve);
    let shape = |foot: f64, side: f64, handle: f64| {
        let round = Node::new(100.0, 500.0, NodeKind::Curve);
        let nodes = vec![line(0.0, 0.0), line(foot, 0.0), line(side, 350.0), off(side, handle), off(160.0, 500.0), round, line(0.0, 500.0)];
        vec![Shape::Path(Path::new(true, nodes))]
    };
    for (torn, how) in [(shape(-150.0, 200.0, 420.0), "crosses"), (shape(200.0, 200.0, 300.0), "handle")] {
        for at in [0, 2] {
            let mut drawings = vec![shape(180.0, 180.0, 420.0), shape(200.0, 200.0, 420.0)];
            drawings.insert(at, torn.clone());
            let found = causes(&mut session(drawings));
            assert_eq!(found.len(), 1, "{how}: {found:?}");
            let layer = json!(format!("m{at}"));
            assert_eq!((&found[0]["cause"], &found[0]["layer"], &found[0]["how"]), (&json!("broken"), &layer, &json!(how)), "{found:?}");
            assert_eq!((&found[0]["stops"], found[0].get("repair")), (&json!(false), None), "{found:?}");
        }
    }
}

/// A bow without a node at its top has handles above both of its ends. That is a way to draw it, in whichever master.
#[test]
fn a_bow_that_rises_over_its_ends_in_one_master_is_no_fault() {
    use NodeKind::{Curve, Line, OffCurve};
    let bow = |points: [(f64, f64); 8]| {
        let kinds = [Line, OffCurve, OffCurve, Curve, OffCurve, OffCurve, Curve, Line];
        let nodes = points.iter().zip(kinds).map(|(&(x, y), kind)| Node::new(x, y, kind)).collect();
        vec![Shape::Path(Path::new(true, nodes))]
    };
    let level = [(0.0, 100.0), (0.0, 220.0), (130.0, 300.0), (200.0, 300.0), (250.0, 300.0), (400.0, 220.0), (400.0, 100.0), (200.0, 0.0)];
    let risen = [(100.0, 100.0), (110.0, 200.0), (162.0, 268.0), (200.0, 300.0), (253.0, 345.0), (340.0, 380.0), (420.0, 250.0), (200.0, 0.0)];
    for drawings in [vec![level, risen], vec![risen, level], vec![level, risen, level]] {
        assert_eq!(causes(&mut session(drawings.iter().copied().map(bow).collect())), Vec::<Value>::new(), "{drawings:?}");
    }
}

#[test]
fn a_smart_part_without_drawings_for_its_properties_names_the_masters() {
    let part = || vec![Shape::Component(Component::new("_part.bar", 0.0, 0.0))];
    let mut s = session((0..3).map(|_| part()).collect());
    s.edit("setup", |font| {
        let mut bar = Glyph::new("_part.bar");
        let drawing = |i: usize| Layer { shapes: vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 700.0))], ..Layer::new(format!("m{i}"), 600.0) };
        bar.layers = (0..3).map(drawing).collect();
        // Only the first master has a second drawing, for the other end of the property.
        let mut narrow = drawing(0);
        narrow.id = "narrow".into();
        narrow.info.attrs.smart_poles = vec![glyphcraft_engine::model::SmartPole { property: "Width".into(), top: false }];
        bar.layers.push(narrow);
        bar.info.parts = vec![glyphcraft_engine::model::PartProperty {
            name: "Width".into(),
            bottom_value: 0.0,
            top_value: 100.0,
            bottom_name: None,
            top_name: None,
            extra: Default::default(),
        }];
        font.glyphs.push(bar);
        Ok(())
    })
    .unwrap();
    let said: Vec<(Value, Value)> = causes(&mut s).iter().map(|c| (c["cause"].clone(), c["layer"].clone())).collect();
    assert_eq!(said, [(json!("smart"), json!("m1")), (json!("smart"), json!("m2"))]);
}

#[test]
fn an_outline_and_a_counter_that_changed_places_are_said_to_stand_in_another_order() {
    let ring = || {
        let mut counter = Path::rect(20.0, 20.0, 60.0, 120.0);
        counter.reverse();
        vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 160.0)), Shape::Path(counter)]
    };
    let mut swapped = ring();
    swapped.reverse();
    let mut s = session(vec![ring(), ring(), swapped]);
    let found = causes(&mut s);
    assert_eq!(found[0]["cause"], "order", "{found:?}");
    repair(&mut s, &found[0]["repair"]);
    assert_eq!(causes(&mut s), Vec::<Value>::new());
}
