#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_model::{Dimension, Node, NodeKind};

use super::*;

/// An open path of lines through `xs` at the height `y`, with a centred stroke of 20.
fn line(xs: &[f64], y: f64) -> Path {
    let mut path = Path::new(false, xs.iter().map(|&x| Node::new(x, y, NodeKind::Line)).collect());
    path.info.attrs.stroke_width = Some(Dimension::Number(20.0));
    path
}

fn with_point(mut path: Path, node: usize, at: f64, side: f64) -> Path {
    width_points::set(&mut path.nodes[node], &[WidthPoint::new(at, [side, side])]).unwrap();
    path
}

fn from(sources: &[usize]) -> MadeFrom {
    Some(sources.iter().copied().collect())
}

/// Two parallel strokes, the second with a width point whose stroke reaches the first.
#[test]
fn a_path_gets_no_width_points_of_another_one() {
    let (plain, wide) = (line(&[0.0, 200.0], 0.0), with_point(line(&[0.0, 200.0], 30.0), 1, 0.5, 20.0));
    let widths = Widths::of([&plain, &wide]);
    let cut = line(&[0.0, 60.0, 200.0], 0.0);

    // The other one stays, is cut as well, or is gone.
    let (mut a, mut b) = (cut.clone(), wide.clone());
    widths.put(&mut [(from(&[0]), &mut a), (from(&[1]), &mut b)], 1.0);
    assert_eq!((&a, &b), (&cut, &wide));
    let (mut a, mut b) = (cut.clone(), line(&[0.0, 60.0, 200.0], 30.0));
    widths.put(&mut [(from(&[0]), &mut a), (from(&[1]), &mut b)], 1.0);
    assert_eq!(a, cut);
    assert_eq!(width_points::get(&b.nodes[2]), [WidthPoint::new(0.285714, [20.0, 20.0])]);
    // The new node lies on the way to the point and draws what was there without widths of its own.
    assert_eq!(node_width::get(&b.nodes[1]), None);
    let mut a = cut.clone();
    widths.put(&mut [(from(&[0]), &mut a)], 1.0);
    assert_eq!(a, cut);

    // Where it isn't known what came from which, each point still goes to one path, the nearest.
    let (mut a, mut b) = (cut.clone(), line(&[0.0, 60.0, 200.0], 30.0));
    widths.put(&mut [(None, &mut a), (None, &mut b)], 1.0);
    assert_eq!(a, cut);
    assert_eq!(width_points::get(&b.nodes[2]).len(), 1);
}

/// A node that rounding moved goes on following the stroke's width, and so does a new one that draws what was there.
#[test]
fn a_node_that_moved_a_little_is_not_new() {
    let was = with_point(line(&[0.0, 50.4, 100.0], 0.0), 2, 0.5, 30.0);
    let mut made = line(&[0.0, 50.0, 90.0, 100.0], 0.0);
    Widths::of([&was]).put(&mut [(None, &mut made)], 1.0);
    let own: Vec<bool> = made.nodes.iter().map(|n| node_width::get(n).is_some()).collect();
    assert_eq!(own, [false, false, false, false]);

    // Also next to a node that is still there. In the place of one with widths of its own, a new node gets them.
    let mut made = line(&[0.0, 50.4, 51.0, 100.0], 0.0);
    Widths::of([&was]).put(&mut [(None, &mut made)], 1.0);
    assert_eq!(node_width::get(&made.nodes[2]), None);
    let mut was = was;
    node_width::set(&mut was.nodes[1], Some([40.0, 40.0])).unwrap();
    let mut made = line(&[0.0, 50.0, 100.0], 0.0);
    Widths::of([&was]).put(&mut [(None, &mut made)], 1.0);
    assert!(node_width::get(&made.nodes[1]).is_some_and(|[left, _]| left > 39.0));
}
