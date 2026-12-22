//! A document written in another format version than it was read in.

use super::*;
use crate::tests::as_read::{replaced, v3_instance};

#[test]
fn version_2_reports_the_design_data_it_has_no_key_for() {
    let text = replaced(&v3_design(), "{\ntype = baseline;\n}", "{\ntype = baseline;\n},\n{\nfilter = \"case == 3\";\ntype = \"x-height\";\n}");
    let mut font = read(&text).unwrap();
    assert!(info_losses(&font).is_empty());
    font.source.glyphs_version = Some(2);
    let lost = info_losses(&font);
    for expected in
        ["metric `x-height` (for `case == 3`) (no key in format version 2)", "the stems' names and filters (2 stems)", "the font's numbers (1)"]
    {
        assert!(lost.iter().any(|l| l == expected), "{expected} in {lost:?}");
    }
}

#[test]
fn weight_and_width_classes_take_the_versions_form() {
    let mut font = read(&v3_instance("name = Bold;\nweightClass = 700;\nwidthClass = 3;")).unwrap();
    font.source.glyphs_version = Some(2);
    assert!(convert(&mut font, 3).is_empty());
    let v2 = write(&font).unwrap();
    assert!(v2.contains("weightClass = Bold;") && v2.contains("widthClass = Condensed;"), "{v2}");
    let mut font = read(&v2).unwrap();
    font.source.glyphs_version = Some(3);
    assert!(convert(&mut font, 2).is_empty());
    let v3 = write(&font).unwrap();
    assert!(v3.contains("weightClass = 700;") && v3.contains("widthClass = 3;"), "{v3}");
    let mut font = read(&v3_instance("name = Odd;\nweightClass = 350;")).unwrap();
    font.source.glyphs_version = Some(2);
    assert_eq!(convert(&mut font, 3), ["instance `Odd`: weight class 350, which version 2 has no name for (written as the number)"]);
}

#[test]
fn converted_hints_keep_side_bearings_and_settings() {
    let hint = "hints = (\n{\norigin = lsb;\nsettings = {\nk = 1;\n};\ntarget = (0,1);\ntype = TTStem;\n}\n);\nlayerId = m01;\nshapes";
    let mut font = read(&replaced(V3, "layerId = m01;\nshapes", hint)).unwrap();
    font.source.glyphs_version = Some(2);
    assert!(convert(&mut font, 3).is_empty());
    let v2 = write(&font).unwrap();
    assert!(v2.contains("origin = \"{lsb}\";\nsettings = {\nk = 1;\n};\ntarget = \"{0, 1}\";"), "{v2}");
    let mut font = read(&v2).unwrap();
    font.source.glyphs_version = Some(3);
    assert!(convert(&mut font, 2).is_empty());
    assert!(write(&font).unwrap().contains("origin = lsb;"));
}

#[test]
fn a_component_whose_only_attribute_version_3_lacks_is_still_written() {
    use glyphcraft_geom::Point;
    use glyphcraft_model::{Color, ColorStop, Extend, Gradient, GradientKind};
    let mut font = read(V3).unwrap();
    let mut g = font.glyph_mut("A").unwrap();
    let Shape::Component(c) = &mut g.layers[0].shapes[1] else { panic!() };
    c.info.attrs.gradient = Some(Gradient {
        kind: GradientKind::Conic { center: Point::new(0.5, 0.5), start_angle: 0.0, angle: 360.0, control_radius: 0.0 },
        stops: vec![ColorStop { color: Color::Rgba([1.0, 0.0, 0.0, 1.0]), offset: 0.0 }],
        extend: Extend::Pad,
    });
    drop(g);
    assert_eq!(write(&font).unwrap(), V3);
    assert!(info_losses(&font).iter().any(|l| l.starts_with("the components' conic gradients")), "{:?}", info_losses(&font));
    // A gray colour removed again leaves nothing to write either.
    let text = replaced(V3, "closed = 1;", "attr = {\nfillColor = (128,255);\n};\nclosed = 1;");
    let mut font = read(&text).unwrap();
    let mut g = font.glyph_mut("A").unwrap();
    let Shape::Path(p) = &mut g.layers[0].shapes[0] else { panic!() };
    p.info.attrs.fill_color = None;
    drop(g);
    assert_eq!(write(&font).unwrap(), V3);
}
