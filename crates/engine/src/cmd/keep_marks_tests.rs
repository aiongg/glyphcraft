#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_model::NodeKind;

use super::*;

/// Three curves in a row, open: the node 3 between the first two is marked and off balance.
fn path() -> Path {
    let points = [
        (-300.0, 300.0),
        (-300.0, 120.0),
        (-100.0, 0.0),
        (0.0, 0.0),
        (250.0, 0.0),
        (400.0, 150.0),
        (400.0, 400.0),
        (400.0, 500.0),
        (300.0, 600.0),
        (100.0, 600.0),
    ];
    let mut nodes: Vec<Node> = points
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            let mut node = Node::new(x, y, if i % 3 == 0 { NodeKind::Curve } else { NodeKind::OffCurve });
            node.smooth = i % 3 == 0;
            node
        })
        .collect();
    nodes[0].kind = NodeKind::Line;
    nodes[3].set_super_smooth(true);
    Path::new(false, nodes)
}

/// What an edit does to a path.
type Edit = fn(&mut Path);

#[test]
fn a_mark_stays_where_it_still_means_the_same() {
    let drawn = path();
    let place = drawn.effective_place(3).unwrap();
    let on_grid = round_point(place, 1.0);
    assert!(on_grid != place);
    // The edit of the settled path, and where the marked node is after it; `None`: it is ordinary, on the grid where the outline was.
    let table: [(&str, Edit, Option<Point>); 7] = [
        ("nothing", |_| {}, Some(Point::ZERO)),
        ("another node", |p| p.nodes[9].x += 10.0, Some(Point::ZERO)),
        ("turned round", |p| p.reverse(), Some(Point::ZERO)),
        ("a handle beside it", |p| p.nodes[4].x -= 50.0, Some(place)),
        ("a corner", |p| p.nodes[3].smooth = false, None),
        ("an end", |p| drop(p.nodes.drain(..3)), None),
        ("moved far from its place", |p| p.nodes[3].x += 30.0, None),
    ];
    for (what, edit, wanted) in table {
        let mut made = drawn.settled().into_owned();
        edit(&mut made);
        // A corner has handles of its own.
        if what == "a corner" {
            made.nodes[2].y = 40.0;
        }
        Marks::of([&drawn]).put(&mut made, 1.0);
        let marked: Vec<Point> = made.nodes.iter().filter(|n| n.is_super_smooth()).map(Node::point).collect();
        assert_eq!(marked, wanted.into_iter().collect::<Vec<_>>(), "{what}");
        if wanted.is_none() && what != "moved far from its place" {
            assert!(made.nodes.iter().any(|n| n.point() == on_grid), "{what}");
        }
    }
}

#[test]
fn a_waiting_mark_is_not_woken() {
    // The first curve is a line: the mark waits.
    let mut line = path();
    line.nodes.drain(1..3);
    line.nodes[1].kind = NodeKind::Line;
    let same = |p: &Path| (p.clone(), ());
    let (kept, ()) = keeping_look(&line, 1.0, |p| Ok::<_, ()>(same(p))).unwrap();
    assert_eq!(kept, line);
    let curved = |p: &Path| {
        let mut out = path();
        out.nodes[3] = p.nodes[1].clone();
        out.nodes[3].kind = NodeKind::Curve;
        out
    };
    let (made, ()) = keeping_look(&line, 1.0, |p| Ok::<_, ()>((curved(p), ()))).unwrap();
    assert!(!made.has_super_smooth());
    let mut made = curved(&line);
    clear_woken(&line, &mut made);
    assert!(!made.has_super_smooth());
}

#[test]
fn an_outline_that_did_not_change_is_drawn_again() {
    let mut drawn = path();
    drawn.closed = true;
    drawn.nodes[0].kind = NodeKind::Line;
    let read = drawn.resolved().into_owned();
    for (what, turn) in [("the same", 0), ("another start", 3)] {
        let mut made = read.clone();
        made.nodes.rotate_left(turn);
        assert!(as_drawn(&mut made, &read, &drawn), "{what}");
        made.nodes.rotate_right(turn);
        assert_eq!(made, drawn, "{what}");
    }
    let mut back = read.clone();
    back.nodes.reverse();
    assert!(as_drawn(&mut back, &read, &drawn));
    back.nodes.reverse();
    assert_eq!(back, drawn);
    let mut other = read.clone();
    other.nodes[7].x += 1.0;
    assert!(!as_drawn(&mut other, &read, &drawn) && !other.has_super_smooth());
}

#[test]
fn a_drawn_node_goes_as_far_as_its_place() {
    let mut node = Node::new(10.0, 0.0, NodeKind::Curve);
    follow(&mut node, Point::new(12.3, 0.0), Point::new(22.0, 5.0), 1.0);
    assert_eq!(node.point(), Point::new(20.0, 5.0));
    follow(&mut node, Point::new(12.3, 0.0), Point::new(12.3, 0.0), 1.0);
    assert_eq!(node.point(), Point::new(20.0, 5.0), "a place that stays moves nothing");
    follow(&mut node, Point::new(20.0, 5.0), Point::new(30.25, 5.0), 1.0);
    assert_eq!(node.point(), Point::new(30.25, 5.0), "an ordinary node goes where it is put");
}
