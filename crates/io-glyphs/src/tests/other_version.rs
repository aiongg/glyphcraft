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

/// `text`, read as version `from`, after `edit` and a save in version `to`, with the lines of [`convert`].
fn saved_as(text: &str, from: u32, to: u32, edit: impl Fn(&mut Font)) -> (String, Vec<String>) {
    let mut font = read(text).unwrap();
    assert_eq!(font.source.glyphs_version, Some(from));
    edit(&mut font);
    font.source.glyphs_version = Some(to);
    let lines = convert(&mut font, from);
    (write(&font).unwrap(), lines)
}

/// `V2` with one instance.
fn v2_instance(body: &str) -> String {
    replaced(V2, "unitsPerEm = 1000;", &format!("instances = (\n{{\n{body}\n}}\n);\nunitsPerEm = 1000;"))
}

#[test]
fn an_instance_is_on_or_off_in_every_version_as_it_was_set() {
    let v4 = |text: String| replaced(&replaced(&text, ".formatVersion = 3;", ".formatVersion = 4;"), "familyName = \"Test Sans\";\n", "");
    let cases = [
        (2, v2_instance("name = Bold;"), true),
        (2, v2_instance("active = 0;\nname = Bold;"), false),
        (2, v2_instance("exports = 0;\nname = Bold;"), false),
        (2, v2_instance("active = 0;\nexports = 0;\nname = Bold;"), false),
        (2, v2_instance("active = 1;\nexports = 0;\nname = Bold;"), false),
        (3, v3_instance("name = Bold;"), true),
        (3, v3_instance("exports = 0;\nname = Bold;"), false),
        (4, v4(v3_instance("exports = 0;\nname = Bold;")), false),
    ];
    for (from, text, on) in cases {
        for to in [2, 3, 4] {
            for set in [None, Some(true), Some(false)] {
                let (out, lines) = saved_as(&text, from, to, |f| {
                    assert_eq!(f.instances[0].exports, on, "{text}");
                    if let Some(set) = set {
                        Arc::make_mut(&mut f.instances)[0].exports = set;
                    }
                });
                assert!(lines.is_empty(), "{lines:?}");
                assert_eq!(read(&out).unwrap().instances[0].exports, set.unwrap_or(on), "{on} set to {set:?}, {from} to {to}: {out}");
                assert!(to == 2 || !out.contains("active = "), "{out}");
            }
        }
    }
}

#[test]
fn a_version_2_spelling_kept_beside_a_field_is_not_written_in_a_later_version() {
    // Each spelled as the writer would not, and read.
    let text = replaced(V2, "unicode = 0041;", "unicode = 41;");
    let text = replaced(&text, "unicode = 00C1;", "unicode = \"00c1\";");
    let text = replaced(&text, "position = \"{400, 810}\";", "position = \"{400,810}\";");
    let text = replaced(&text, "transform = \"{1, 0, 0, 1, 285, 232}\";", "transform = \"{1,0,0,1,285,232}\";");
    let text = replaced(&text, "weightValue = 180;", "weightValue = 100;");
    let text = replaced(&text, "unitsPerEm = 1000;", "instances = (\n{\ninterpolationWeight = 100;\nname = Bold;\n}\n);\nunitsPerEm = 1000;");
    for edited in [false, true] {
        for to in [3, 4] {
            let (out, lines) = saved_as(&text, 2, to, |f| {
                if edited {
                    f.glyph_mut("A").unwrap().unicodes.clear();
                    f.glyph_mut("Aacute").unwrap().unicodes.clear();
                }
            });
            assert!(lines.is_empty(), "{lines:?}");
            for key in ["position", "transform", "weightValue", "interpolationWeight", "00c1", "unicode = 41"] {
                assert!(!out.contains(key), "{key} to {to}: {out}");
            }
            let back = read(&out).unwrap();
            assert_eq!(back.glyph("A").unwrap().unicodes, if edited { vec![] } else { vec![0x41] });
            let a = &back.glyph("A").unwrap().layers[0].anchors[0];
            assert_eq!((a.x, a.y), (400.0, 810.0));
            assert_eq!(back.masters[0].location, [100.0]);
        }
    }
    // And a decimal spelling is not read as hexadecimal.
    let (out, _) = saved_as(&replaced(V3, "unicode = 65;", "unicode = 0065;"), 3, 2, |f| f.glyph_mut("A").unwrap().unicodes.clear());
    assert!(read(&out).unwrap().glyph("A").unwrap().unicodes.is_empty(), "{out}");
}

#[test]
fn a_metric_without_a_value_has_none_in_every_version() {
    use glyphcraft_model::metric::ASCENDER;
    const NONE: &str = "9223372036854775808";
    // The second master states no ascender; the first one does, and the baseline has a zone.
    let v2 = replaced(V2, "xHeight = 578;\n}\n);", &format!("xHeight = 578;\n}},\n{{\nascender = {NONE};\ndescender = -200;\nid = m02;\n}}\n);"));
    let v3 = |body: &str| {
        replaced(
            V3,
            "name = Regular;\n}\n);",
            &format!(
                "name = Regular;\n}},\n{{\naxesValues = (\n700\n);\nid = m02;\nmetricValues = (\n{{\n{body}}},\n{{\nover = -9;\n}}\n);\nname = Bold;\n}}\n);"
            ),
        )
    };
    let cases = [(2, v2), (3, v3(&format!("pos = {NONE};\n"))), (3, v3(&format!("over = 12;\npos = {NONE};\n")))];
    for (from, text) in &cases {
        for to in [2, 3] {
            let set = |f: &mut Font, pos: f64| f.set_metric_pos("m02", ASCENDER, pos).unwrap();
            let (out, lines) = saved_as(text, *from, to, |_| {});
            let overshoot = text.contains("over = 12;") && to == 2;
            assert_eq!(lines.len(), usize::from(overshoot), "{lines:?}");
            assert!(
                lines.iter().all(|l| l.contains("master `Bold`: the overshoot of the metric `ascender`")) && !(overshoot && out.contains("12}")),
                "{lines:?}: {out}"
            );
            assert_eq!(out.matches(NONE).count(), 1, "{from} to {to}: {out}");
            let key = if to == 2 { "ascender" } else { "pos" };
            assert!(out.contains(&format!("{key} = {NONE};")), "{from} to {to}: {out}");
            // And back.
            let (back, _) = saved_as(&out, to, *from, |_| {});
            assert_eq!(back.matches(NONE).count(), 1, "{from} to {to} and back: {back}");
            // A value set since is the metric's value.
            let (out, _) = saved_as(text, *from, to, |f| set(f, 700.0));
            assert!(!out.contains(NONE), "{from} to {to}: {out}");
            let back = read(&out).unwrap();
            assert_eq!(back.metric(&back.masters[1], ASCENDER).unwrap().pos, 700.0);
        }
    }
}

#[test]
fn a_class_name_other_sources_use_is_the_number_it_stands_for() {
    let cases = [
        ("weightClass", "DemiBold", 600.0),
        ("weightClass", "Heavy", 900.0),
        ("weightClass", "Normal", 400.0),
        ("weightClass", "UltraLight", 200.0),
        ("weightClass", "\"semi bold\"", 600.0),
        ("weightClass", "\"650 \"", 650.0),
        ("widthClass", "SemiExpanded", 6.0),
        ("widthClass", "\"Medium (normal)\"", 5.0),
        ("widthClass", "Normal", 5.0),
    ];
    for (key, name, number) in cases {
        for to in [3, 4] {
            let (out, lines) = saved_as(&v2_instance(&format!("name = Odd;\n{key} = {name};")), 2, to, |_| {});
            assert!(lines.is_empty() && out.contains(&format!("{key} = {number};")), "{name} to {to}: {lines:?} {out}");
        }
    }
    // A name nobody knows is written as it is, and named.
    let (out, lines) = saved_as(&v2_instance("name = Odd;\nweightClass = Grade;"), 2, 3, |_| {});
    assert!(out.contains("weightClass = Grade;"), "{out}");
    assert_eq!(lines, ["instance `Odd`: weight class `Grade`, which has no number in version 3 (written as the name)"]);
}
