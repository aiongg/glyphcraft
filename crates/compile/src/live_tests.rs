// Tests may index and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use super::*;

fn kerning(pairs: &[(&str, &str, &str, f64)]) -> Kerning {
    let mut out = Kerning::default();
    for (master, first, second, value) in pairs {
        out.ltr.set(master, first, second, *value);
    }
    out
}

/// A changed value is no new pair, a pair may be added anywhere, and a pair that goes takes a build; between two
/// groups 0 is no pair, for a glyph it is an exception.
#[test]
fn new_pairs_are_told_from_changed_and_removed_ones() {
    let base = [("m", "A", "V", -10.0), ("m", "@MMK_L_A", "@MMK_R_V", -20.0), ("n", "T", "o", -5.0)];
    type Case<'a> = (&'a [(&'a str, &'a str, &'a str, f64)], Option<&'a [(&'a str, &'a str, &'a str)]>);
    let cases: [Case; 8] = [
        (&base, Some(&[])),
        (&[("m", "A", "V", 0.0), base[1], base[2]], Some(&[])),
        (&[base[0], base[1], ("m", "A", "W", 1.0), base[2]], Some(&[("m", "A", "W")])),
        (&[base[0], base[1], base[2], ("m", "L", "T", 1.0)], Some(&[("m", "L", "T")])),
        (&[("k", "L", "T", 1.0), base[0], base[1], base[2]], Some(&[("k", "L", "T")])),
        (&[base[1], base[0], base[2]], Some(&[])),
        (&[base[0], ("m", "@MMK_L_A", "@MMK_R_V", 0.0), base[2]], None),
        (&[base[0], base[1]], None),
    ];
    for (i, (now, expected)) in cases.iter().enumerate() {
        let pair = |(master, first, second): &(&str, &str, &str)| NewPair {
            master: master.to_string(),
            first: first.to_string(),
            second: second.to_string(),
        };
        let expected = expected.map(|list| list.iter().map(pair).collect::<Vec<_>>());
        assert_eq!(new_pairs(&kerning(&base), &kerning(now)), expected, "case {i}");
    }
    let zero = kerning(&[("m", "@MMK_L_A", "@MMK_R_V", 0.0)]);
    assert_eq!(new_pairs(&zero, &kerning(&base[1..2])).map(|l| l.len()), Some(1), "a group pair that was 0 is a new one");
}
