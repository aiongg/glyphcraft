use std::collections::BTreeSet;

use glyphcraft_model::{Component, Node, NodeKind, Path, Shape};

use super::certain_nodes;

type Places = &'static [(f64, f64)];

const A: Places = &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
const B: Places = &[(300.0, 0.0), (400.0, 0.0), (400.0, 100.0), (300.0, 100.0)];
/// Touches `A` at its second node.
const C: Places = &[(100.0, 0.0), (200.0, 0.0), (150.0, -80.0)];

fn path(places: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(true, places.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

fn without(places: &[(f64, f64)], node: usize) -> Vec<(f64, f64)> {
    places.iter().enumerate().filter(|(i, _)| *i != node).map(|(_, at)| *at).collect()
}

/// Each node that is found is the one that was meant; where that can't be told, none is.
#[test]
fn a_node_is_found_again_only_when_no_other_can_be_meant() {
    let moved: Vec<(f64, f64)> = A.iter().map(|(x, y)| (x + 7.0, *y)).collect();
    let reversed: Vec<(f64, f64)> = A.iter().rev().copied().collect();
    let turned = [A[2], A[3], A[0], A[1]];
    let double = [(0.0, 0.0), (100.0, 0.0), (100.0, 0.0), (0.0, 100.0)];
    let component = || Shape::Component(Component::new("dot", 0.0, 0.0));
    type Case = (&'static str, Vec<Shape>, Vec<Shape>, (usize, usize), Option<(usize, usize)>);
    let cases: Vec<Case> = vec![
        ("nothing changed", vec![path(A)], vec![path(A)], (0, 2), Some((0, 2))),
        ("an earlier node went", vec![path(A)], vec![path(&without(A, 0))], (0, 2), Some((0, 1))),
        ("the node itself went", vec![path(A)], vec![path(&without(A, 2))], (0, 2), None),
        ("a later node went", vec![path(A)], vec![path(&without(A, 3))], (0, 2), Some((0, 2))),
        ("a node of another path stands there", vec![path(A), path(C)], vec![path(&without(A, 0)), path(C)], (0, 1), Some((0, 0))),
        ("it went, another path's stands there", vec![path(A), path(C)], vec![path(&without(A, 1)), path(C)], (0, 1), None),
        ("the first of two at one place went", vec![path(&double)], vec![path(&without(&double, 1))], (0, 1), None),
        ("the path moved", vec![path(A), path(B)], vec![path(&moved), path(B)], (0, 2), Some((0, 2))),
        ("the path was reversed", vec![path(A)], vec![path(&reversed)], (0, 0), Some((0, 3))),
        ("the path starts elsewhere", vec![path(A)], vec![path(&turned)], (0, 0), Some((0, 2))),
        ("an earlier path went", vec![path(A), path(B)], vec![path(B)], (1, 2), Some((0, 2))),
        ("the path went, the next took its number", vec![path(A), path(B)], vec![path(B)], (0, 2), None),
        ("the paths changed places", vec![path(A), path(B)], vec![path(B), path(A)], (0, 2), Some((1, 2))),
        ("one of two paths alike went", vec![path(A), path(A)], vec![path(A)], (0, 2), None),
        ("one of two paths alike is left alone", vec![path(A), path(A)], vec![path(A), path(&moved)], (0, 2), Some((0, 2))),
        ("a path came before it", vec![path(A)], vec![path(B), path(A)], (0, 2), Some((1, 2))),
        ("a component before it went", vec![component(), path(A)], vec![path(A)], (1, 2), Some((0, 2))),
        ("the layer is empty", vec![path(A)], vec![], (0, 2), None),
        ("the node was not there", vec![path(A)], vec![path(A)], (0, 9), None),
    ];
    for (name, old, new, wanted, expected) in cases {
        let found = certain_nodes(&old, &new, &BTreeSet::from([wanted]));
        assert_eq!(found.get(&wanted).copied(), expected, "{name}");
    }
}
