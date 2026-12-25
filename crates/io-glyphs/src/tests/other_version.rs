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
pub(super) fn v2_instance(body: &str) -> String {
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
    let (out, lines) = saved_as(&replaced(V3, "unicode = 65;", "unicode = 0065;"), 3, 2, |f| f.glyph_mut("A").unwrap().unicodes.clear());
    assert!(lines.is_empty(), "{lines:?}");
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

/// What names a shape of glyph `A` by its place, as the kind of the shape named: `P` a path, `C` a
/// component, `-` none. In turn: a corner, a cap on a crossing, a guide of the layer, one of the
/// master, a metric line, a stored selection's node and component, and a corner of the background.
fn named_shapes(font: &Font) -> String {
    use glyphcraft_model::guide_data;
    let layer = &font.glyph("A").unwrap().layers[0];
    let bg = layer.info.background.as_ref().unwrap();
    let kind = |shapes: &[Shape], i: usize| match shapes.get(i) {
        Some(Shape::Path(_)) => 'P',
        Some(Shape::Component(_)) => 'C',
        _ => '-',
    };
    let point = |h: &glyphcraft_model::Hint, shape: usize| {
        let v = h.value.as_dict().unwrap().get("origin").unwrap().clone();
        let text = glyphcraft_plist::openstep::write(&glyphcraft_plist::openstep::Document::new(v), Dialect::Glyphs3);
        let numbers: Vec<usize> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
        numbers[shape]
    };
    let selection = |key: &str| {
        let list = layer_data(font).get(glyphcraft_model::fc_keys::STORED_SELECTIONS).unwrap().as_array().unwrap().items[0].clone();
        let first = list.as_dict().unwrap().get(key).unwrap().as_array().unwrap().items[0].clone();
        let shape = first.as_array().map_or(first.clone(), |pair| pair.items[0].clone());
        shape.as_num().unwrap().as_f64() as usize
    };
    let link = |g: &glyphcraft_model::Guide| guide_data::links(g)[0].shape;
    let master = &font.masters[0];
    let shapes = [
        point(&layer.info.hints[0], 0),
        point(&layer.info.hints[1], 0),
        point(&layer.info.hints[1], 2),
        link(&layer.info.guides[0]),
        link(&master.guides[0]),
        guide_data::line_links(master)[0].1.shape,
        selection("nodes"),
        selection("components"),
    ];
    let mut out: String = shapes.iter().map(|i| kind(&layer.shapes, *i)).collect();
    out.push(kind(&bg.shapes, point(&bg.hints[0], 0)));
    out
}

fn layer_data(font: &Font) -> &glyphcraft_model::UserData {
    &font.glyph("A").unwrap().info.user_data
}

/// `font` with the names [`named_shapes`] reads: paths at place `path`, a component at `component`.
fn name_shapes(font: &mut Font, path: usize, component: usize) {
    use glyphcraft_model::guide_data::{self, Link, MetricLine};
    use glyphcraft_model::{Background, Guide, Hint};
    let hint = |text: String| Hint { family: Family::Glyphs, value: glyphcraft_plist::openstep::parse(&text).unwrap().root };
    let corner = || hint(format!("{{name = _corner.a; origin = ({path},1); type = Corner;}}"));
    let guide = |link: Link| {
        let mut g = Guide { x: 10.0, ..Default::default() };
        guide_data::set_links(&mut g, &[link]).unwrap();
        g
    };
    let m = &mut Arc::make_mut(&mut font.masters)[0];
    m.guides.push(guide(Link::global("A", path, 1)));
    guide_data::set_line_links(m, &[(MetricLine { metric: 0, zone: false }, Link::global("A", path, 1))]).unwrap();
    let mut g = font.glyph_mut("A").unwrap();
    let stored = format!("({{components = ({component}); name = a; nodes = (({path},1));}})");
    g.info.user_data.0.insert(glyphcraft_model::fc_keys::STORED_SELECTIONS, glyphcraft_plist::openstep::parse(&stored).unwrap().root);
    let l = &mut g.layers[0];
    let shapes = l.shapes.clone();
    l.info.hints = vec![corner(), hint(format!("{{name = _cap.a; origin = ({path},0,{path},1); type = Cap;}}"))];
    l.info.guides.push(guide(Link::local(path, 1)));
    l.info.background = Some(Background { shapes, hints: vec![corner()], ..Default::default() });
}

#[test]
fn what_names_a_shape_by_its_place_names_it_in_every_version() {
    let raw =
        || Shape::Raw(glyphcraft_model::RawShape { family: Family::Glyphs, value: glyphcraft_plist::openstep::parse("{odd = 1;}").unwrap().root });
    let image = || Shape::Image(Box::new(glyphcraft_model::Image { path: Some("a.png".into()), ..Default::default() }));
    // (from, to, what stands before the component and the path)
    let cases: [(u32, u32, Option<Shape>); 9] = [
        (3, 2, None),
        (4, 2, None),
        (2, 2, None),
        (3, 4, None),
        (2, 3, Some(raw())),
        (3, 2, Some(raw())),
        (4, 3, Some(raw())),
        (4, 3, Some(image())),
        (4, 2, Some(image())),
    ];
    for (from, to, first) in cases {
        let what = format!("{from} to {to} after {first:?}");
        let mut font = read(V3).unwrap();
        let place = usize::from(first.is_some());
        {
            let mut g = font.glyph_mut("A").unwrap();
            g.layers[0].shapes.reverse();
            g.layers[0].shapes.splice(0..0, first);
        }
        name_shapes(&mut font, place + 1, place);
        assert_eq!(named_shapes(&font), "PPPPPPPCP", "{what}");
        font.source.glyphs_version = Some(to);
        convert(&mut font, from);
        if to < 4 {
            crate::images_to_layer_images(&mut font);
        }
        assert_eq!(named_shapes(&font), "PPPPPPPCP", "{what}, converted");
        let before = font.clone();
        let out = write(&font).unwrap();
        assert_eq!(font, before, "writing changes nothing");
        assert_eq!(named_shapes(&read(&out).unwrap()), "PPPPPPPCP", "{what}: {out}");
    }
}

#[test]
fn what_names_a_shape_that_is_left_out_goes_with_it_and_is_named() {
    let mut font = read(V3).unwrap();
    let raw = Shape::Raw(glyphcraft_model::RawShape { family: Family::Glyphs, value: glyphcraft_plist::openstep::parse("{odd = 1;}").unwrap().root });
    font.glyph_mut("A").unwrap().layers[0].shapes.push(raw);
    name_shapes(&mut font, 2, 2);
    font.source.glyphs_version = Some(2);
    let lines = convert(&mut font, 3);
    let expected = [
        "shapes kept as the version 3 file wrote them, which version 2 cannot read (2)",
        "corners, caps, segments and brushes on shapes that are left out (3)",
        "guide links and stored selections of shapes that are left out (5)",
    ];
    assert_eq!(lines, expected);
    let layer = &font.glyph("A").unwrap().layers[0];
    assert!(layer.info.hints.is_empty() && layer.info.background.as_ref().unwrap().hints.is_empty());
    // A place that never named a shape stays.
    let mut font = read(V3).unwrap();
    font.glyph_mut("A").unwrap().layers[0].shapes.reverse();
    name_shapes(&mut font, 7, 7);
    font.source.glyphs_version = Some(2);
    assert!(convert(&mut font, 3).is_empty());
    assert!(write(&font).unwrap().contains("origin = \"{7, 1}\";"));
}

#[test]
fn a_file_is_written_in_one_version_whoever_changed_it() {
    let text = replaced(V2, "unicode = 0041;", "unicode = 41;");
    let mut font = read(&text).unwrap();
    font.source.set_glyphs_version(3);
    // The native file keeps which version the kept values are in; one without the entry opens as before.
    let saved = serde_json::to_string(&font).unwrap();
    let font: Font = serde_json::from_str(&saved).unwrap();
    assert_eq!((font.source.glyphs_version, font.source.kept_version()), (Some(3), 2));
    let old: Font = serde_json::from_str(&replaced(&saved, "\"glyphsKeptVersion\":2,", "")).unwrap();
    assert_eq!(old.source.kept_version(), 3);
    let out = write(&font).unwrap();
    assert!(out.contains("unicode = 65;") && !out.contains("weightValue"), "{out}");
    let (converted, lines) = crate::in_written_version(&font);
    assert!(lines.is_empty(), "{lines:?}");
    assert_eq!((converted.source.kept_version(), write(&converted).unwrap()), (3, out));
    // Back in the version it was read in, the file is as it was.
    let mut font = font.clone();
    font.source.set_glyphs_version(2);
    assert_eq!((font.source.glyphs_kept_version, write(&font).unwrap()), (None, text));
}

#[test]
fn a_shape_named_in_text_is_followed_and_a_removed_name_stays_away() {
    // Readers of hints take the places as numbers, as text, and without the braces.
    for origin in ["(1,1)", "(\"1\",\"1\")", "\"{1, 1}\"", "\"1, 1\"", "\"{ 1 ,1 }\""] {
        let mut font = read(V3).unwrap();
        {
            let mut g = font.glyph_mut("A").unwrap();
            let l = &mut g.layers[0];
            l.shapes.reverse();
            let text = format!("{{name = _corner.a; origin = {origin}; type = Corner;}}");
            l.info.hints = vec![glyphcraft_model::Hint { family: Family::Glyphs, value: glyphcraft_plist::openstep::parse(&text).unwrap().root }];
        }
        font.source.glyphs_version = Some(2);
        let back = read(&write(&font).unwrap()).unwrap();
        let layer = &back.glyph("A").unwrap().layers[0];
        let hint = glyphcraft_model::corner::corner_hint(&layer.info.hints[0]).unwrap().unwrap();
        assert_eq!(hint.target, glyphcraft_model::corner::CornerTarget::Node { shape: 0, node: 1 }, "{origin}");
    }
    // The master's name as its name parts give it stays beside the field; the field was emptied.
    let named = replaced(V2, "id = \"3FB85DAF-C7EF\";", "id = \"3FB85DAF-C7EF\";\nname = Bold;\nweight = Bold;");
    let (out, lines) = saved_as(&named, 2, 3, |f| Arc::make_mut(&mut f.masters)[0].name.clear());
    assert!(lines.is_empty() && !out.contains("name = Bold;"), "{lines:?}: {out}");
}
