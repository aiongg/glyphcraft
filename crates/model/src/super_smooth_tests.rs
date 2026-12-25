use glyphcraft_geom::ParamCurve as _;
use glyphcraft_geom::joint::Joint;

use super::*;
use crate::{Font, Transform};

fn on(x: f64, y: f64) -> Node {
    let mut n = Node::new(x, y, NodeKind::Curve);
    n.smooth = true;
    n
}

fn off(x: f64, y: f64) -> Node {
    Node::new(x, y, NodeKind::OffCurve)
}

/// An open path of two curves that meet at the node 3.
fn two(p: [(f64, f64); 7]) -> Path {
    let mut nodes: Vec<Node> = p.iter().enumerate().map(|(i, &(x, y))| if i % 3 == 0 { on(x, y) } else { off(x, y) }).collect();
    nodes[0].kind = NodeKind::Line;
    nodes[3].set_super_smooth(true);
    Path::new(false, nodes)
}

fn bowl() -> Path {
    two([(-300.0, 300.0), (-300.0, 120.0), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, 150.0), (400.0, 400.0)])
}

fn curvatures(p: &Path, at: usize) -> (f64, f64) {
    let j: Joint = p.joint(at).unwrap();
    let (a, b) = j.curvatures().unwrap();
    (a.curvature, b.curvature)
}

#[test]
fn a_joint_is_drawn_where_both_curvatures_are_equal() {
    // What the joint is and its points.
    let table = [
        ("a bowl", [(-300.0, 300.0), (-300.0, 120.0), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, 150.0), (400.0, 400.0)]),
        ("very unequal handles", [(-300.0, 300.0), (-300.0, 290.0), (-1.0, 0.0), (0.0, 0.0), (399.0, 0.0), (400.0, 8.0), (400.0, 400.0)]),
        ("a slanted tangent", [(-300.0, 0.0), (-250.0, 90.0), (-60.0, -45.0), (0.0, 0.0), (80.0, 60.0), (90.0, 300.0), (0.0, 400.0)]),
        (
            "a node off the line of its handles",
            [(-300.0, 300.0), (-300.0, 120.0), (-100.0, 0.0), (0.0, -20.0), (250.0, 0.0), (400.0, 150.0), (400.0, 400.0)],
            true,
        ),
    ];
    for (what, points) in table {
        let path = two(points);
        let before = path.clone();
        let (a, b) = curvatures(&path, 3);
        assert!((a.abs() - b.abs()).abs() > 1e-3 * a.abs(), "{what}: the fixture starts unbalanced");
        let out = path.resolved();
        let (a, b) = curvatures(&out, 3);
        assert!((a - b).abs() <= 1e-9 * a.abs(), "{what}: {a} {b}");
        assert_eq!(path, before, "{what}: the drawn place stays");
        for i in [0, 1, 2, 4, 5, 6] {
            assert_eq!(out.nodes[i], path.nodes[i], "{what}: node {i}");
        }
        assert!(!out.has_super_smooth() && out.nodes[3].smooth, "{what}");
        assert_eq!(out.resolved(), out, "{what}: resolving again changes nothing");
        assert_eq!(path.to_bez().unwrap(), out.to_bez().unwrap(), "{what}");
        assert_ne!(path.to_bez().unwrap(), path.to_drawn_bez().unwrap(), "{what}");
    }
}

#[test]
fn a_joint_without_a_solution_is_drawn_as_it_is() {
    let straight = two([(-300.0, 0.0), (-200.0, 0.0), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, 150.0), (400.0, 400.0)]);
    let no_handle = two([(-300.0, 300.0), (-300.0, 120.0), (0.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, 150.0), (400.0, 400.0)]);
    let nearly_straight = two([(-300.0, 0.5), (-200.0, 0.5), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, 150.0), (400.0, 400.0)]);
    let inflection = two([(-300.0, -300.0), (-300.0, -120.0), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, 150.0), (400.0, 400.0)]);
    let off_a_straight_line = two([(-300.0, 0.0), (-200.0, 0.0), (-100.0, 0.0), (0.0, 30.0), (250.0, 0.0), (300.0, 0.0), (400.0, 0.0)]);
    let mut line = bowl();
    line.nodes.drain(1..3);
    line.nodes[1].kind = NodeKind::Line;
    let mut end = bowl();
    end.nodes[3].set_super_smooth(false);
    end.nodes[6].set_super_smooth(true);
    let mut quadratic = bowl();
    quadratic.nodes[6].kind = NodeKind::QCurve;
    let table = [
        ("a curve straight at the node", straight, 3, NoPlace::NoSolution),
        ("a curve nearly straight at the node", nearly_straight, 3, NoPlace::NoSolution),
        ("curves that bend to opposite sides", inflection, 3, NoPlace::Inflection),
        ("a corner whose handles are all on one line", off_a_straight_line, 3, NoPlace::NoSolution),
        ("a handle without a length", no_handle, 3, NoPlace::NoHandle),
        ("a line beside it", line, 1, NoPlace::NotBetweenCurves),
        ("the end of an open path", end, 6, NoPlace::NotBetweenCurves),
        ("a quadratic curve beside it", quadratic, 3, NoPlace::NotBetweenCurves),
    ];
    for (what, path, at, why) in table {
        assert!(path.nodes[at].is_super_smooth(), "{what}");
        assert_eq!(path.effective_place(at), Err(why), "{what}");
        assert_eq!(path.to_bez(), path.to_drawn_bez(), "{what}");
        assert!(!path.resolved().has_super_smooth(), "{what}");
    }
}

/// Splitting a curve beside a settled node leaves the outline where it was.
#[test]
fn a_settled_node_stays_when_a_curve_beside_it_is_split() {
    let path = bowl();
    let settled = path.settled().into_owned();
    assert!(settled.nodes[3].is_super_smooth());
    assert_eq!(settled.nodes[3].point(), path.effective_place(3).unwrap());
    let j = settled.joint(3).unwrap();
    for t in [0.1, 0.5, 0.9] {
        let near = j.after.subsegment(0.0..t);
        let mut split = settled.clone();
        for (i, p) in [(4, near.p1), (5, near.p2), (6, near.p3)] {
            (split.nodes[i].x, split.nodes[i].y) = (p.x, p.y);
        }
        let place = split.effective_place(3).unwrap();
        assert!((place - settled.nodes[3].point()).hypot() < 1e-6, "split at {t}: {place:?}");
    }
}

/// A closed path all of whose nodes are super-smooth, its list starting at each of its places in
/// turn: the start of the list and the neighbours' states change nothing.
#[test]
fn the_start_of_a_closed_path_and_its_neighbours_do_not_matter() {
    let mut nodes = vec![
        on(200.0, 0.0),
        off(330.0, 0.0),
        off(400.0, 90.0),
        on(400.0, 200.0),
        off(400.0, 260.0),
        off(310.0, 380.0),
        on(200.0, 380.0),
        off(60.0, 380.0),
        off(0.0, 300.0),
        on(0.0, 200.0),
        off(0.0, 120.0),
        off(90.0, 0.0),
    ];
    let alone: Vec<Point> = [0, 3, 6, 9].iter().map(|&i| Path::new(true, nodes.clone()).effective_place(i).unwrap()).collect();
    for n in nodes.iter_mut().filter(|n| n.on_curve()) {
        n.set_super_smooth(true);
    }
    for by in 0..nodes.len() {
        let mut turned = nodes.clone();
        turned.rotate_left(by);
        let out = Path::new(true, turned).resolved().into_owned();
        for (k, place) in alone.iter().enumerate() {
            let at = (3 * k + nodes.len() - by) % nodes.len();
            assert_eq!(out.nodes[at].point(), *place, "node {k}, list turned by {by}");
        }
    }
}

#[test]
fn a_component_is_drawn_with_its_effective_places() {
    let mut font = Font::new("Test");
    font.glyph_mut("A").unwrap().layers[0].shapes.push(Shape::Path(bowl()));
    let mut c = crate::Component::new("A", 0.0, 0.0);
    c.transform = Transform::Matrix([2.0, 0.5, -0.3, 1.5, 40.0, -7.0]);
    let mut outside = bowl();
    for n in &mut outside.nodes {
        n.map(c.affine());
    }
    // Transformed and then resolved, against resolved and then transformed.
    let a = outside.to_bez().unwrap();
    let b = font.component_outline(&c, "m01").unwrap();
    for (a, b) in a.elements().iter().zip(b.elements()) {
        let (a, b) = (a.end_point().unwrap(), b.end_point().unwrap());
        assert!((a - b).hypot() < 1e-9, "{a:?} {b:?}");
    }
}
