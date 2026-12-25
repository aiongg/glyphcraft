#![allow(clippy::unwrap_used)]

use super::*;

fn path(closed: bool, points: &[(f64, f64)]) -> Path {
    Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect())
}

/// The nodes chosen on a closed path of six, round its start too, and what is no single run.
#[test]
fn a_run_is_found_round_the_start() {
    let closed = path(true, &[(0.0, 0.0), (10.0, 0.0), (20.0, 5.0), (20.0, 40.0), (5.0, 40.0), (0.0, 30.0)]);
    let open = Path { closed: false, ..closed.clone() };
    let run = |path: &Path, chosen: &[usize]| Run::of(path, 0, &chosen.iter().copied().collect()).ok().map(|r| (r.first, r.count));
    let cases: [(&[usize], Option<(usize, usize)>, Option<(usize, usize)>); 7] = [
        (&[1, 2], Some((1, 2)), Some((1, 2))),
        (&[5, 0, 1], Some((5, 3)), None),
        (&[0, 1], Some((0, 2)), None),
        (&[4, 5], Some((4, 2)), None),
        (&[1, 3], None, None),
        (&[2], None, None),
        (&[0, 1, 2, 3, 4, 5], None, None),
    ];
    for (chosen, in_closed, in_open) in cases {
        assert_eq!(run(&closed, chosen), in_closed, "{chosen:?}");
        assert_eq!(run(&open, chosen), in_open, "{chosen:?} of an open path");
    }
}

/// How far two drawings are apart: by the farthest point of either, and not by where their nodes are.
#[test]
fn two_drawings_are_compared_by_what_they_draw() {
    let square = path(true, &[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let split = path(true, &[(100.0, 0.0), (100.0, 100.0), (30.0, 100.0), (0.0, 100.0), (0.0, 0.0)]);
    let bumped = path(true, &[(0.0, 0.0), (50.0, -7.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let more = vec![Shape::Path(square.clone()), Shape::Path(path(false, &[(0.0, 0.0), (0.0, 130.0)]))];
    let off = |a: &[Shape], b: &[Shape]| distance(a, b, &mut 100_000_000);
    let one = |p: &Path| vec![Shape::Path(p.clone())];
    assert_eq!(off(&one(&square), &one(&split)), Some(0.0));
    for (a, b) in [(&square, &bumped), (&bumped, &square)] {
        let d = off(&one(a), &one(b)).unwrap();
        assert!((d - 7.0).abs() < 1e-6, "{d}");
    }
    let d = off(&one(&square), &more).unwrap();
    assert!((d - 30.0).abs() < 1.5, "{d}");
    assert_eq!(off(&one(&square), &[]), Some(f64::INFINITY));
    let mut little = 10;
    assert_eq!((distance(&one(&square), &one(&bumped), &mut little), little), (None, 0));
}
