//! The global metrics a source states in its parameters.

use std::sync::Arc;

use glyphcraft_model::plist::Number;
use glyphcraft_model::{Font, Param};

use super::*;

/// Scale to UPM on a grid finer than a unit leaves fractions in the parameters it scales.
#[test]
fn metric_parameters_with_a_fraction_are_rounded_not_ignored() {
    let mut f = Font::new("Fractions");
    let stated = [
        ("typoAscender", 750.5),
        ("typoDescender", -249.75),
        ("typoLineGap", 99.6),
        ("winAscent", 901.5),
        ("winDescent", 300.25),
        ("hheaAscender", 902.5),
        ("subscriptYOffset", 80.5),
        ("strikeoutPosition", 310.5),
        ("vheaVertAscender", 512.5),
        ("vheaVertDescender", -512.25),
        ("vheaVertLineGap", 0.5),
    ];
    let params = &mut Arc::make_mut(&mut f.masters)[0].params.0;
    params.extend(stated.iter().map(|(name, v)| Param::new(*name, Value::Number(Number::float(*v).unwrap()))));
    let info = derive(&f.resolve(&f.default_target().unwrap()).unwrap(), "", &mut Vec::new());
    let m = &info.metrics;
    assert_eq!((m.typo_ascender, m.typo_descender, m.typo_line_gap), (751.0, -250.0, 100.0));
    assert_eq!((m.win_ascent, m.win_descent, m.hhea_ascender), (902.0, 300.0, 903.0));
    assert_eq!((m.subscript_y_offset, m.strikeout_position), (81.0, 311.0));
    assert_eq!((m.vhea_ascender, m.vhea_descender, m.vhea_line_gap), (513.0, -512.0, 1.0));
    assert!(info.vertical, "all three `vhea` values are stated");
}
