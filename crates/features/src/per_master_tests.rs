#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use glyphcraft_model::feature_text::UFO_FEATURES;
use glyphcraft_model::{Family, Font, Master};
use glyphcraft_plist::{Array, Value};
use write_fonts::types::Tag;

use super::*;
use crate::var_layout::{VarLayout, VarMaster};

fn text(t: Option<&str>) -> Value {
    t.map_or(Value::Bool(false), |t| Value::String(t.into()))
}

/// Light, the default, with `default`, and one master per further file; `None` is a master whose
/// file is the default's. The masters lie at 0, 1 and -1.
fn font(default: &str, others: &[Option<Option<&str>>]) -> (Font, VarLayout) {
    let mut f = Font::new("Per Master");
    f.features = Arc::new(features_of(default));
    let mut masters = vec![Master { id: "m0".into(), name: "Light".into(), ..Master::default() }];
    for (i, own) in others.iter().enumerate() {
        let mut m = Master { id: format!("m{}", i + 1), name: format!("M{}", i + 1), ..Master::default() };
        if let Some(own) = own {
            let pair = vec![text(Some(default)), text(*own)];
            m.extra.push(Family::Ufo, UFO_FEATURES, Value::Array(Array { items: pair, ..Default::default() }));
        }
        masters.push(m);
    }
    let layout = VarLayout::new(
        vec![Tag::new(b"wght")],
        masters.iter().zip([0.0, 1.0, -1.0]).map(|(m, at)| VarMaster { id: m.id.clone(), location: vec![at] }).collect(),
    )
    .unwrap();
    f.masters = Arc::new(masters);
    (f, layout)
}

fn merged(default: &str, others: &[Option<Option<&str>>]) -> Merged {
    let (f, layout) = font(default, others);
    merge(&f, &layout)
}

fn one(default: &str, other: &str) -> Merged {
    merged(default, &[Some(Some(other))])
}

#[test]
fn numbers_of_value_records_anchors_and_carets_become_variable_values() {
    let code = |pair: i32, x: i32, y: i32, caret: i32| {
        format!(
            "markClass acute <anchor 10 {y}> @TOP;\nfeature kern {{ pos A V {pair}; enum pos [A B] V <0 0 {pair} 0>; }} kern;\n\
             feature mark {{ pos base A <anchor {x} 700 contourpoint 3> mark @TOP; }} mark;\n\
             table GDEF {{ LigatureCaretByPos f_i {caret} 500; }} GDEF;\n"
        )
    };
    let got = one(&code(-40, 250, 600, 200), &code(-80, 300, 650, 220));
    assert_eq!(got.warnings, Vec::<String>::new());
    let v = |a: i32, b: i32| format!("(wght=0n:{a} wght=1n:{b})");
    let want = format!(
        "markClass acute <anchor 10 {y}> @TOP;\nfeature kern {{ pos A V {pair}; enum pos [A B] V <0 0 {pair} 0>; }} kern;\n\
         feature mark {{ pos base A <anchor {x} 700 contourpoint 3> mark @TOP; }} mark;\n\
         table GDEF {{ LigatureCaretByPos f_i {caret} 500; }} GDEF;\n",
        pair = v(-40, -80),
        x = v(250, 300),
        y = v(600, 650),
        caret = v(200, 220),
    );
    assert_eq!(got.code, Some(want));
}

#[test]
fn comments_and_spacing_change_nothing() {
    let got = one("feature kern { pos A V -40; } kern;\n", "# Bold\nfeature kern {\n  pos A V -40 ; # the same\n} kern;\n");
    assert_eq!(got, Merged::default());
}

#[test]
fn a_master_with_the_defaults_file_takes_its_numbers() {
    let default = "feature kern { pos A V -40; } kern;";
    let got = merged(default, &[Some(Some("feature kern { pos A V -80; } kern;")), None]);
    assert_eq!(got.code.as_deref(), Some("feature kern { pos A V (wght=0n:-40 wght=1n:-80 wght=-1n:-40); } kern;"));
}

#[test]
fn includes_in_both_files_merge() {
    let got = one("include(classes.fea);\nfeature kern { pos A V -40; } kern;", "include( classes.fea );\nfeature kern { pos A V -80; } kern;");
    assert_eq!(got.code.as_deref(), Some("include(classes.fea);\nfeature kern { pos A V (wght=0n:-40 wght=1n:-80); } kern;"));
}

#[test]
fn any_other_difference_keeps_the_default_code_and_names_the_master_and_line() {
    let default = "feature kern {\n  pos A V -40;\n} kern;\n";
    for (other, line) in [
        ("feature kern {\n  pos A W -40;\n} kern;\n", 2),
        ("feature kern {\n  pos A V -80;\n  pos V A -10;\n} kern;\n", 3),
        ("feature kern {\n  pos A V -40.5;\n} kern;\n", 2),
        ("feature kern {\n  pos A V -80;\n} kern;\nfeature liga { sub f i by f_i; } liga;\n", 4),
    ] {
        let got = one(default, other);
        assert_eq!(got.code, None, "{other}");
        assert_eq!(got.warnings.len(), 1, "{other}");
        assert!(got.warnings[0].contains("master `M1`") && got.warnings[0].contains(&format!("at line {line} ")), "{:?}", got.warnings);
    }
}

#[test]
fn numbers_outside_value_records_anchors_and_carets_do_not_vary() {
    for (a, b) in [
        ("table OS/2 { WeightClass 400; } OS/2;", "table OS/2 { WeightClass 700; } OS/2;"),
        ("pos a <anchor 1 2 contourpoint 3>;", "pos a <anchor 1 2 contourpoint 4>;"),
        (
            "pos a <0 0 0 0 <device 11 -1> <device NULL> <device NULL> <device NULL>>;",
            "pos a <0 0 0 0 <device 11 -2> <device NULL> <device NULL> <device NULL>>;",
        ),
        ("feature size { parameters 10 0; } size;", "feature size { parameters 12 0; } size;"),
        ("pos a (wght=400:1 wght=700:2);", "pos a (wght=400:1 wght=700:3);"),
    ] {
        let got = one(a, b);
        assert_eq!((got.code, got.warnings.len()), (None, 1), "{a}");
    }
}

#[test]
fn a_master_without_a_file_warns() {
    let got = merged("feature kern { pos A V -40; } kern;", &[Some(None)]);
    assert_eq!((got.code, got.warnings.len()), (None, 1));
}

#[test]
fn edited_feature_code_leaves_the_masters_files_out() {
    let (mut f, layout) = font("pos A V -40;", &[Some(Some("pos A V -80;"))]);
    assert_eq!(master_code(&f, &f.masters[1]), MasterCode::Own("pos A V -80;"));
    f.features = Arc::new(features_of("pos A V -50;"));
    assert_eq!(master_code(&f, &f.masters[1]), MasterCode::Outdated);
    let got = merge(&f, &layout);
    assert_eq!(got.code, None);
    assert_eq!(got.warnings, [outdated_warning(&f, &f.masters[1])]);
}

#[test]
fn a_master_made_of_a_layer_takes_no_part() {
    let (mut f, layout) = font("pos A V -40;", &[Some(Some("pos A V -80;")), None]);
    Arc::make_mut(&mut f.masters)[2].extra.push(Family::Designspace, "layer", Value::String("{500}".into()));
    assert_eq!(merge(&f, &layout).code.as_deref(), Some("pos A V (wght=0n:-40 wght=1n:-80);"));
}

/// The masters of a discrete axis's other value: the origin has a file of its own, which is the one
/// the others are compared with, not the font's.
#[test]
fn an_origin_with_its_own_file_is_the_base() {
    let upright = "feature kern { pos A V -40; } kern;\n";
    let italic = |v: i32| format!("feature kern {{ lookup it {{ pos A V {v}; }} it; }} kern;\n");
    let layout_of = |ids: &[&str]| {
        let places = ids.iter().zip([0.0, 1.0]).map(|(id, at)| VarMaster { id: (*id).into(), location: vec![at] }).collect();
        VarLayout::new(vec![Tag::new(b"wght")], places).unwrap()
    };
    let (f, _) = font(upright, &[Some(Some(italic(-50).as_str())), Some(Some(italic(-50).as_str()))]);
    let same = merge(&f, &layout_of(&["m1", "m2"]));
    assert_eq!((same.code, same.warnings), (Some(italic(-50)), Vec::new()));

    let (f, _) = font(upright, &[Some(Some(italic(-50).as_str())), Some(Some(italic(-90).as_str()))]);
    let varying = merge(&f, &layout_of(&["m1", "m2"]));
    assert_eq!(varying.code, Some("feature kern { lookup it { pos A V (wght=0n:-50 wght=1n:-90); } it; } kern;\n".to_string()));

    // A master that shares the font's file differs from this origin, whose code stays.
    let (f, _) = font(upright, &[Some(Some(italic(-50).as_str())), None]);
    let kept = merge(&f, &layout_of(&["m1", "m2"]));
    assert_eq!(kept.code, Some(italic(-50)));
    assert!(kept.warnings.len() == 1 && kept.warnings[0].contains("`M2`"), "{:?}", kept.warnings);
}
