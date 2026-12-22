//! The parts of the abstract-font dump the corpus files reach only in combination: the joining of
//! quadratic curves and the default values of blended Private DICT entries.
#![allow(clippy::unwrap_used)]

use super::*;

fn path(points: &[(f64, f64, bool)]) -> Vec<String> {
    let mut ops = Vec::new();
    tt_contour(points, &mut ops);
    ops
}

#[test]
fn two_quadratic_curves_become_one_cubic_only_across_a_smooth_slanted_join() {
    let count = |points: &[(f64, f64, bool)]| path(points).iter().filter(|op| op.ends_with(" curve")).count();
    let quarter = |off1: (f64, f64), off2: (f64, f64), end: (f64, f64)| {
        [(0.0, 0.0, true), (off1.0, off1.1, false), (off2.0, off2.1, false), (end.0, end.1, true), (0.0, 300.0, true)]
    };
    // A quarter turn in two curves that join on a slant.
    assert_eq!(path(&quarter((0.0, 60.0), (40.0, 100.0), (100.0, 100.0))), ["0 0 move", "0 80 20 100 100 100 curve", "0 300 line"]);
    // The join runs level; the curves bend in opposite ways; one is far longer than the other.
    assert_eq!(count(&quarter((20.0, 60.0), (80.0, 60.0), (100.0, 0.0))), 2);
    assert_eq!(count(&quarter((0.0, 60.0), (40.0, 100.0), (40.0, 200.0))), 2);
    assert_eq!(count(&quarter((0.0, 10.0), (200.0, 210.0), (900.0, 210.0))), 2);
    // An on-curve point joins like an implied one, unless the curves meet at a corner there.
    let through =
        |x: f64, y: f64| [(0.0, 0.0, true), (0.0, 60.0, false), (x, y, true), (40.0, 100.0, false), (100.0, 100.0, true), (0.0, 300.0, true)];
    assert_eq!((count(&through(20.0, 80.0)), count(&through(30.0, 70.0))), (1, 2));
}

#[test]
fn contours_without_on_curve_points_close_on_the_implied_start_and_one_point_draws_nothing() {
    let square = [(0.0, 0.0, false), (100.0, 0.0, false), (100.0, 100.0, false), (0.0, 100.0, false)];
    let ops = path(&square);
    assert_eq!(ops.first().map(String::as_str), Some("0 50 move"));
    assert!(ops.last().unwrap().ends_with(" 0 50 curve"), "{ops:?}");
    assert_eq!((path(&[(5.0, 5.0, true)]), path(&[])), (Vec::<String>::new(), Vec::<String>::new()));
}

#[test]
fn blended_private_values_print_their_defaults() {
    /// The numbers, then the operator.
    fn entry(numbers: &[i16], operator: &[u8]) -> Vec<u8> {
        numbers.iter().map(|n| (n + 139) as u8).chain(operator.iter().copied()).collect()
    }
    // Two regions in variation data 0, one in 1. BlueValues -10 10 with deltas, then StdHW 50 of data 1.
    let private = [
        entry(&[-10, 10, 1, 2, 3, 4, 2], &[23, 6]),
        entry(&[1], &[22]),
        entry(&[50, 7, 1], &[23, 10]),
        entry(&[80], &[11]),
        // More values than the stack holds.
        entry(&[1, 9], &[23, 12, 10]),
    ]
    .concat();
    let entries = parse_private_at_default(&private, &[2, 1]);
    let got: Vec<(u16, Vec<f64>)> = entries.into_iter().map(|(op, v)| (op, v.iter().map(|o| o.0).collect())).collect();
    assert_eq!(got, [(6, vec![-10.0, 10.0]), (22, vec![1.0]), (10, vec![50.0]), (11, vec![80.0]), (1210, vec![])]);
}
