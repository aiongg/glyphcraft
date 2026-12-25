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
    /// The first node and how many there are.
    type Found = Option<(usize, usize)>;
    let cases: [(&[usize], Found, Found); 7] = [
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
    let off = |a: &[Shape], b: &[Shape]| {
        let mut work = 100_000_000;
        Compared::of(a, b, &mut work)?.off(&mut work)
    };
    let one = |p: &Path| vec![Shape::Path(p.clone())];
    for (a, b, wanted) in
        [(one(&square), one(&split), 0.0), (one(&square), one(&bumped), 7.0), (one(&square), more, 30.0), (one(&square), one(&square), 0.0)]
    {
        for (a, b) in [(&a, &b), (&b, &a)] {
            let d = off(a, b).unwrap();
            assert!((d - wanted).abs() < 1e-3, "{d}, not {wanted}");
        }
    }
    assert_eq!(off(&one(&square), &[]), Some(f64::INFINITY));
    for bad in [f64::NAN, f64::INFINITY] {
        let mut broken = square.clone();
        broken.nodes.get_mut(2).unwrap().x = bad;
        assert_eq!((off(&one(&square), &one(&broken)), off(&one(&broken), &one(&square))), (None, None), "{bad}");
    }
    let mut little = 10;
    let compared = Compared::of(&one(&square), &one(&bumped), &mut little).unwrap();
    assert_eq!((compared.off(&mut little), little), (None, 0));
    assert!(Compared::of(&one(&square), &one(&bumped), &mut little).is_none());
}

/// A curve that becomes one of another kind, or lines, is told apart though it is drawn in the same place; one that is only
/// divided is not.
#[test]
fn a_curve_of_another_kind_is_another_outline() {
    let with = |points: &[(f64, f64, NodeKind)]| {
        let corner = [(0.0, 0.0, NodeKind::Line), (100.0, 0.0, NodeKind::Line)];
        vec![Shape::Path(Path::new(true, corner.iter().chain(points).map(|&(x, y, kind)| Node::new(x, y, kind)).collect()))]
    };
    let (o, c, q, l) = (NodeKind::OffCurve, NodeKind::Curve, NodeKind::QCurve, NodeKind::Line);
    let quadratic = with(&[(100.0, 60.0, o), (40.0, 60.0, q)]);
    let divided = with(&[(100.0, 30.0, o), (85.0, 45.0, q), (70.0, 60.0, o), (40.0, 60.0, q)]);
    let cubic = with(&[(100.0, 40.0, o), (80.0, 60.0, o), (40.0, 60.0, c)]);
    let flat = |kind: NodeKind| with(&[(100.0, 0.5, o), (99.5, 1.0, kind)]);
    let lines = with(&[(99.5, 1.0, l)]);
    let cases = [
        (&quadratic, &quadratic, true),
        (&quadratic, &divided, true),
        (&quadratic, &cubic, false),
        (&flat(q), &lines, false),
        (&cubic, &cubic, true),
    ];
    for (a, b, wanted) in cases {
        for (a, b) in [(a, b), (b, a)] {
            let mut work = 100_000_000;
            let compared = Compared::of(a, b, &mut work).unwrap();
            assert!(compared.off(&mut work).unwrap() < 1.0);
            assert_eq!(compared.same_curves(1.0, &mut work), Some(wanted), "{a:?} {b:?}");
        }
    }
}

/// Coordinates that are no numbers cannot come out of a file, but out of a calculation.
#[test]
fn a_drawing_with_a_coordinate_that_is_no_number_is_refused() {
    let foot = [(60.0, 0.0), (180.0, 0.0), (180.0, 700.0), (100.0, 700.0), (100.0, 60.0), (60.0, 60.0)];
    let run = Run { shape: 0, first: 4, count: 3, leaves: true };
    let plain = |x: f64| {
        let mut path = path(true, &foot);
        path.nodes.get_mut(5).unwrap().x = x;
        Drawn::of(&path).plain(&run, Kind::Corner)
    };
    assert!(matches!(plain(60.0).unwrap().as_slice(), [host] if host.distance(Point::new(100.0, 0.0)) < 1e-9));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(plain(bad), Err("a coordinate is not a number"));
    }
}
