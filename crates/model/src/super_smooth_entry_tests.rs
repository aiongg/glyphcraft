use super::*;
use crate::{Hoi, HoiAxis, HoiCurve, MAX_COORDINATE, Node, NodeKind};

/// Two curves that meet at the super-smooth node 3, which was drawn at (0, 0). With `far` = 0 the
/// second curve is straight at the node, which then has no effective place.
fn bowl(far: f64) -> Path {
    let points = [(-300.0, 300.0), (-300.0, 120.0), (-100.0, 0.0), (0.0, 0.0), (250.0, 0.0), (400.0, far), (400.0, 400.0)];
    let kind = |i: usize| {
        if i == 0 {
            NodeKind::Line
        } else if i.is_multiple_of(3) {
            NodeKind::Curve
        } else {
            NodeKind::OffCurve
        }
    };
    let mut nodes: Vec<Node> = points.iter().enumerate().map(|(i, &(x, y))| Node::new(x, y, kind(i))).collect();
    nodes[3].smooth = true;
    nodes[3].set_super_smooth(true);
    Path::new(false, nodes)
}

fn list(v: &[f64]) -> Value {
    Value::Array(Array { items: v.iter().map(|v| Value::Number(Number::float(*v).unwrap())).collect(), ..Default::default() })
}

fn entry(drawn: Value, place: Value) -> Dict {
    let mut d = Dict::new();
    d.insert("drawn", drawn);
    d.insert("place", place);
    d
}

#[test]
fn a_node_comes_back_from_the_path_as_the_file_has_it() {
    let mut corner = bowl(150.0);
    corner.nodes[3].smooth = false;
    let mut unsolvable_corner = bowl(0.0);
    unsolvable_corner.nodes[3].smooth = false;
    let mut curved = bowl(150.0);
    curved.nodes[3].info.hoi = Hoi(vec![HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 12.3, y: -7.0 } }]);
    let table = [
        ("a bowl", bowl(150.0), true),
        ("a corner", corner, true),
        ("a node without an effective place", bowl(0.0), false),
        ("a corner without one", unsolvable_corner, false),
        ("a node with an interpolation curve", curved, true),
    ];
    for (what, drawn, moves) in table {
        let entry = Entry::of(&drawn, 3).unwrap();
        let mut file = drawn.resolved().into_owned();
        assert_eq!(file.nodes[3].point(), entry.place, "{what}");
        assert_eq!(entry.place != entry.drawn, moves, "{what}");
        let read = Entry::from_value(&entry.to_value().unwrap()).unwrap();
        assert_eq!(read, entry, "{what}");
        assert!(read.restore(&mut file, 3), "{what}");
        assert_eq!(file, drawn, "{what}");
    }
    let mut ordinary = bowl(150.0);
    ordinary.nodes[3].set_super_smooth(false);
    assert_eq!(Entry::of(&ordinary, 3), None);
}

/// What another program did to the file, and whether the node is still the one that was written.
#[test]
fn a_node_comes_back_while_the_file_agrees_with_its_entry() {
    fn round(p: &mut Path) {
        for n in &mut p.nodes {
            (n.x, n.y) = ((n.x * 1e3).round() / 1e3, (n.y * 1e3).round() / 1e3);
        }
    }
    type Edit = fn(&mut Path);
    let table: [(&str, f64, Edit, bool); 12] = [
        ("three decimals", 150.0, round, true),
        ("three decimals, no effective place", 0.0, round, true),
        ("the node 0.015 away", 150.0, |p| p.nodes[3].x += 0.015, true),
        ("the node 0.03 away", 150.0, |p| p.nodes[3].x += 0.03, false),
        ("a near handle moved", 150.0, |p| p.nodes[4].x += 20.0, false),
        ("a far handle moved", 150.0, |p| p.nodes[5].y += 20.0, false),
        ("the far node moved, which the place does not depend on", 150.0, |p| p.nodes[6].y += 20.0, true),
        ("the whole path moved", 150.0, |p| p.nodes.iter_mut().for_each(|n| n.y += 10.0), false),
        ("a curve made a line", 150.0, |p| drop(p.nodes.drain(4..6)), false),
        ("a handle moved so that there is an effective place", 0.0, |p| p.nodes[5].y = 150.0, false),
        ("a node without an effective place moved", 0.0, |p| p.nodes[3].x += 5.0, false),
        ("the node made a corner", 150.0, |p| p.nodes[3].smooth = false, true),
    ];
    for (what, far, edit, comes_back) in table {
        let drawn = bowl(far);
        let entry = Entry::of(&drawn, 3).unwrap();
        let mut file = drawn.resolved().into_owned();
        edit(&mut file);
        let left = file.clone();
        assert_eq!(entry.restore(&mut file, 3), comes_back, "{what}");
        if comes_back {
            assert!(file.nodes[3].is_super_smooth(), "{what}");
            assert_eq!(file.nodes[3].point(), Point::ZERO, "{what}");
            assert_eq!(file.nodes[3].smooth, left.nodes[3].smooth, "{what}");
        } else {
            assert_eq!(file, left, "{what}");
        }
        assert!(!entry.restore(&mut file, 99), "a node the path does not have");
    }
}

#[test]
fn a_value_that_is_not_an_entry_is_refused() {
    let good = || entry(list(&[0.0, 0.0]), list(&[65.25, 0.0]));
    let with = |key: &str, v: Value| {
        let mut d = good();
        d.insert(key, v);
        Value::Dict(d)
    };
    let text = |t: &str| Value::String(glyphcraft_plist::Str::new(t));
    let mut half = Dict::new();
    half.insert("drawn", list(&[0.0, 0.0]));
    let refused = [
        ("text", text("0 0 65.25 0")),
        ("a list", list(&[0.0, 0.0, 65.25, 0.0])),
        ("no place", Value::Dict(half)),
        ("a place that is text", with("place", text("65.25 0"))),
        ("one number", with("drawn", list(&[1.0]))),
        ("three numbers", with("drawn", list(&[1.0, 2.0, 3.0]))),
        ("a number that is text", with("drawn", Value::Array(Array { items: vec![text("nan"), text("0")], ..Default::default() }))),
        ("a coordinate past the limit", with("drawn", list(&[MAX_COORDINATE + 1.0, 0.0]))),
        ("a place past the limit", with("place", list(&[0.0, -1e300]))),
        ("smooth that is text", with("smooth", text("no"))),
        ("smooth that is 2", with("smooth", Value::Number(Number::int(2)))),
    ];
    for (what, v) in refused {
        assert_eq!(Entry::from_value(&v), None, "{what}");
    }
    let corner = |v: Value| Entry::from_value(&v).unwrap().corner;
    assert!(!corner(Value::Dict(good())));
    assert!(corner(with("smooth", Value::Number(Number::int(0)))) && corner(with("smooth", Value::Bool(false))));
    assert!(!corner(with("smooth", Value::Number(Number::int(1)))));
    assert!(!corner(with("later", text("a key of a later version"))));
    // A property list has no such numbers, so none is written.
    for bad in [f64::NAN, f64::INFINITY] {
        assert_eq!(Entry { drawn: Point::new(bad, 0.0), place: Point::ZERO, corner: false }.to_value(), None);
    }
}
