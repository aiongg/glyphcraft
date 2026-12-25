//! Cross-axis mappings and Interpolate Fonts: the mappings survive designspace and `.glyphs`,
//! refused requests change nothing, two fonts interpolate and extrapolate point by point, and
//! incompatible fonts are refused with the first difference.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::cross_axis::{CrossAxisMapping, CrossAxisMappings, avar_mappings, mappings};
use glyphcraft_model::{Anchor, Axis, Component, Font, Glyph, GlyphTable, Kerning, Layer, Path, PerAxis, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs a command that must fail and checks that the font is the same object as before.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let docs = s.documents().len();
    let e = s.execute(id, &p).expect_err(id).to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p}: a refused command changed the font");
    assert_eq!(s.documents().len(), docs, "{id} {p}: a refused command opened a document");
    e
}

/// Two masters on a weight and a width axis: Regular at (400, 100), Bold Condensed at (700, 75).
fn variable_font() -> Font {
    let mut f = Font::new("Cross Sans");
    f.axes = vec![
        Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() },
        Axis { name: "Width".into(), tag: "wdth".into(), ..Default::default() },
    ]
    .into();
    let mut masters = (*f.masters).clone();
    masters[0].location = PerAxis::as_read(vec![400.0, 100.0]);
    let mut bold = masters[0].clone();
    bold.id = "m02".into();
    bold.name = "Bold Condensed".into();
    bold.location = PerAxis::as_read(vec![700.0, 75.0]);
    masters.push(bold);
    f.masters = Arc::new(masters);
    let glyphs = f
        .glyphs
        .iter()
        .map(|g| {
            let mut g = Glyph::clone(g);
            let mut layer = g.layers[0].clone();
            layer.id = "m02".into();
            layer.master = "m02".into();
            g.layers.push(layer);
            Arc::new(g)
        })
        .collect();
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    f
}

fn expected() -> CrossAxisMappings {
    CrossAxisMappings {
        description: Some("Heavy weights narrow".into()),
        mappings: vec![
            CrossAxisMapping {
                description: Some("bold is condensed".into()),
                input: vec![("wght".into(), 700.0), ("wdth".into(), 100.0)],
                output: vec![("wdth".into(), 87.5)],
            },
            CrossAxisMapping { description: None, input: vec![("wght".into(), 550.0)], output: vec![("wght".into(), 520.0), ("wdth".into(), 90.0)] },
        ],
    }
}

fn with_mappings() -> Session {
    let mut s = Session::new();
    s.add_document(variable_font(), None).unwrap();
    let r = run(
        &mut s,
        "font.setCrossAxisMappings",
        json!({
            "description": "  Heavy weights narrow ",
            "mappings": [
                // Keys in any order come back in the font's axis order.
                {"input": {"wdth": 100, "wght": 700}, "output": {"wdth": 87.5}, "description": "bold is condensed"},
                {"input": {"wght": 550}, "output": {"wdth": 90, "wght": 520}},
            ],
        }),
    );
    assert_eq!(r, expected().to_json());
    s
}

#[test]
fn font_set_cross_axis_mappings_survive_designspace_and_glyphs() {
    let s = with_mappings();
    assert_eq!(mappings(s.font().unwrap()), expected());
    let avar = avar_mappings(s.font().unwrap());
    assert_eq!(avar.len(), 2);
    assert_eq!(avar[0].output, vec![(*b"wdth", 87.5)]);

    let dir = std::env::temp_dir().join(format!("glyphcraft-cross-axis-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, params) in [("Cross.designspace", json!({})), ("Cross.glyphs", json!({"version": 3}))] {
        let mut s = with_mappings();
        let path = dir.join(file);
        let mut p = params.clone();
        p["path"] = json!(path);
        run(&mut s, "file.saveAs", p);
        let mut back = Session::new();
        run(&mut back, "file.open", json!({"path": path}));
        assert_eq!(mappings(back.font().unwrap()), expected(), "{file}");
    }
    std::fs::remove_dir_all(&dir).unwrap();

    // An empty list without a description removes the key; doing it again changes nothing.
    let mut s = with_mappings();
    run(&mut s, "font.setCrossAxisMappings", json!({"mappings": []}));
    assert!(mappings(s.font().unwrap()).is_empty());
    assert!(s.font().unwrap().info.user_data.get(glyphcraft_model::fc_keys::CROSS_AXIS_MAPPINGS).is_none());
    let cleared = s.doc().unwrap().font.clone();
    run(&mut s, "font.setCrossAxisMappings", json!({"mappings": []}));
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &cleared));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(mappings(s.font().unwrap()), expected(), "setting the mappings is one undo step");
}

#[test]
fn font_set_cross_axis_mappings_refuses_bad_mappings_and_changes_nothing() {
    let mut s = with_mappings();
    let one = |input: Value, output: Value| json!({"mappings": [{"input": input, "output": output}]});
    let e = refused(&mut s, "font.setCrossAxisMappings", one(json!({"opsz": 12}), json!({"wght": 400})));
    assert!(e.contains("no axis `opsz`") && e.contains("wght, wdth"), "{e}");
    let e = refused(&mut s, "font.setCrossAxisMappings", one(json!({}), json!({"wght": 400})));
    assert!(e.contains("names no axis"), "{e}");
    let e = refused(&mut s, "font.setCrossAxisMappings", one(json!({"wght": 400}), json!({"wdth": "wide"})));
    assert!(e.contains("mappings[0].output.wdth"), "{e}");
    refused(&mut s, "font.setCrossAxisMappings", one(json!({"wght": 400}), json!({"wdth": 1e300})));
    refused(&mut s, "font.setCrossAxisMappings", json!({"mappings": [1]}));
    refused(&mut s, "font.setCrossAxisMappings", json!({"mappings": [], "description": "x".repeat(5000)}));
    refused(&mut s, "font.setCrossAxisMappings", json!({"mappings": [], "description": "bell\u{7}"}));
    let many: Vec<Value> = (0..1025).map(|i| json!({"input": {"wght": i}, "output": {"wdth": 100}})).collect();
    refused(&mut s, "font.setCrossAxisMappings", json!({"mappings": many}));

    // A font without axes has nothing to map.
    let mut plain = Session::with_document();
    let e = refused(&mut plain, "font.setCrossAxisMappings", one(json!({"wght": 400}), json!({"wght": 500})));
    assert!(e.contains("no axes"), "{e}");
}

/// A single-master font: `A` a rectangle with a `top` anchor, `B` a component of `A`, the
/// ascender, and the kerning pair A V. The scales the tests use are exact binary
/// fractions, so every expected number is exact.
fn simple_font(family: &str, scale: f64, ascender: f64, kern: f64) -> Font {
    let mut f = Font::new(family);
    {
        let mut a = f.glyph_mut("A").unwrap();
        a.layers[0].width = 600.0 * scale;
        a.layers[0].shapes.push(Shape::Path(Path::rect(50.0 * scale, 0.0, 550.0 * scale, 700.0)));
        a.layers[0].anchors.push(Anchor::new("top", 300.0 * scale, 700.0));
    }
    {
        let mut b = f.glyph_mut("B").unwrap();
        b.layers[0].shapes.push(Shape::Component(Component::new("A", 10.0 * scale, 0.0)));
    }
    Arc::make_mut(&mut f.masters)[0].metric_values.on_mut(f.metrics[0].id).unwrap().pos = ascender;
    Arc::make_mut(&mut f.kerning).ltr.set("m01", "A", "V", kern);
    f
}

/// A session with the two fonts open; their titles.
fn two_fonts(a: Font, b: Font) -> (Session, String, String) {
    let mut s = Session::new();
    s.add_document(a, None).unwrap();
    s.add_document(b, None).unwrap();
    let titles: Vec<String> = s.documents().iter().map(|d| d.title.clone()).collect();
    (s, titles[0].clone(), titles[1].clone())
}

#[test]
fn font_interpolate_fonts_at_50_and_150_percent() {
    let (mut s, a, b) = two_fonts(simple_font("Narrow", 1.0, 800.0, -50.0), simple_font("Wide", 1.25, 900.0, -100.0));
    let before: Vec<Arc<Font>> = s.documents().iter().map(|d| d.font.clone()).collect();
    for (amount, t) in [(50.0, 0.5), (150.0, 1.5)] {
        let r = run(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": amount}));
        let font = s.font().unwrap();
        assert_eq!(r["title"], json!(s.doc().unwrap().title), "the new font is the active document");
        assert_eq!(r["glyphs"], json!(font.glyphs.len()));
        assert_eq!(font.family_name, "Narrow");
        let at = |x: f64, y: f64| x + (y - x) * t;
        let layer = &font.glyph("A").unwrap().layers[0];
        assert_eq!(layer.width, at(600.0, 750.0));
        let Shape::Path(p) = &layer.shapes[0] else { panic!("A keeps its path") };
        let xs: Vec<f64> = p.nodes.iter().map(|n| n.x).collect();
        let expected: Vec<f64> = Path::rect(at(50.0, 62.5), 0.0, at(550.0, 687.5), 700.0).nodes.iter().map(|n| n.x).collect();
        assert_eq!(xs, expected);
        assert_eq!((layer.anchors[0].x, layer.anchors[0].y), (at(300.0, 375.0), 700.0));
        let Shape::Component(c) = &font.glyph("B").unwrap().layers[0].shapes[0] else { panic!("B keeps its component") };
        assert_eq!(c.affine().as_coeffs()[4], at(10.0, 12.5));
        assert_eq!(font.masters[0].metric_values.on(font.metrics[0].id).unwrap().pos, at(800.0, 900.0));
        assert_eq!(font.kerning.ltr.get("m01", "A", "V"), Some(at(-50.0, -100.0)));
    }
    assert_eq!(s.documents().len(), 4, "each call opens a new document");
    for (d, font) in s.documents().iter().zip(&before) {
        assert!(Arc::ptr_eq(&d.font, font), "the two fonts are unchanged");
    }

    // 0 and 100 give the two fonts' own numbers.
    run(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 100}));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().layers[0].width, 750.0);
    run(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 0}));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().layers[0].width, 600.0);
}

/// The new font has only what lies between two masters, so the reply names the layers that are not in it.
#[test]
fn font_interpolate_fonts_names_the_layers_it_leaves_out() {
    let mut narrow = simple_font("Narrow", 1.0, 800.0, 0.0);
    for (glyph, id, name) in [("A", "backup", Some("Before the crossbar")), ("A", "sketch", Some("Sketch")), ("B", "other", None)] {
        let mut layer = Layer::new("m01", 600.0);
        layer.id = id.into();
        layer.info.name = name.map(str::to_string);
        narrow.glyph_mut(glyph).unwrap().layers.push(layer);
    }
    let (mut s, a, b) = two_fonts(narrow, simple_font("Wide", 1.25, 800.0, 0.0));
    let r = run(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 50}));
    assert_eq!(s.font().unwrap().glyph("A").unwrap().layers.len(), 1);
    let warnings = r["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{r}");
    let text = warnings[0].as_str().unwrap();
    assert!(text.contains("3 layers") && text.contains("A (Before the crossbar, Sketch), B ("), "{text}");

    // The second font's layers are not in it either.
    let r = run(&mut s, "font.interpolateFonts", json!({"a": b, "b": a, "amount": 50}));
    assert!(r["warnings"][0].as_str().unwrap().contains("3 layers of the second font left out: A ("), "{r}");
    let r = run(&mut s, "font.interpolateFonts", json!({"a": a, "b": a, "amount": 50}));
    assert_eq!(r["warnings"].as_array().unwrap().len(), 1, "a font with itself is named once: {r}");
}

/// A and B share their right side in both fonts. Where only one font has an exception, the other counts with the value of
/// the group there; a pair of the group that only one font has does not take the exception of a member in the other.
#[test]
fn font_interpolate_fonts_blends_an_exception_with_the_group_and_a_group_with_its_own_value() {
    let font = |family: &str, group: f64, others: &[(&str, &str, f64)]| {
        let mut f = simple_font(family, 1.0, 800.0, 0.0);
        for name in ["A", "B"] {
            f.glyph_mut(name).unwrap().kern_groups.right = Some("A".into());
        }
        let mut kerning = Kerning::default();
        for (first, second, value) in [("@MMK_L_A", "T", group)].iter().chain(others) {
            kerning.ltr.set("m01", first, second, *value);
        }
        f.kerning = Arc::new(kerning);
        f
    };
    let narrow = font("Narrow", -20.0, &[("A", "T", -60.0), ("@MMK_L_A", "V", -40.0)]);
    let wide = font("Wide", -100.0, &[("A", "V", -80.0)]);
    let (mut s, a, b) = two_fonts(narrow, wide);
    for (amount, expected) in [(0, [-20.0, -60.0, -40.0, -40.0]), (50, [-60.0, -80.0, -20.0, -60.0]), (100, [-100.0, -100.0, 0.0, -80.0])] {
        run(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": amount}));
        let kerning = &s.font().unwrap().kerning.ltr;
        let pairs = [("@MMK_L_A", "T"), ("A", "T"), ("@MMK_L_A", "V"), ("A", "V")];
        assert_eq!(pairs.map(|(first, second)| kerning.get("m01", first, second)), expected.map(Some), "{amount}");
    }
}

#[test]
fn font_interpolate_fonts_refuses_incompatible_fonts_with_the_first_difference() {
    let mut extra_node = simple_font("Other", 1.0, 800.0, 0.0);
    {
        let mut a = extra_node.glyph_mut("A").unwrap();
        let Shape::Path(p) = &mut a.layers[0].shapes[0] else { panic!() };
        p.nodes.push(glyphcraft_model::Node::new(300.0, 750.0, glyphcraft_model::NodeKind::Line));
    }
    let (mut s, a, b) = two_fonts(simple_font("Base", 1.0, 800.0, 0.0), extra_node);
    let e = refused(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 50}));
    assert!(e.contains("glyph `A`") && e.contains("4 nodes in the first font and 5 in the second"), "{e}");

    let mut extra_glyph = simple_font("Other", 1.0, 800.0, 0.0);
    let mut alt = Glyph::new("A.alt");
    alt.layers.push(Layer::new("m01", 600.0));
    extra_glyph.glyphs.push(alt);
    let (mut s, a, b) = two_fonts(simple_font("Base", 1.0, 800.0, 0.0), extra_glyph);
    let e = refused(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 50}));
    assert!(e.contains("`A.alt` is in the second font only"), "{e}");

    let mut other_component = simple_font("Other", 1.0, 800.0, 0.0);
    {
        let mut g = other_component.glyph_mut("B").unwrap();
        g.layers[0].shapes[0] = Shape::Component(Component::new("C", 0.0, 0.0));
    }
    let (mut s, a, b) = two_fonts(simple_font("Base", 1.0, 800.0, 0.0), other_component);
    let e = refused(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 50}));
    assert!(e.contains("glyph `B`") && e.contains("of `A` in the first font and of `C` in the second"), "{e}");

    let (mut s, a, b) = two_fonts(simple_font("Base", 1.0, 800.0, 0.0), variable_font());
    let e = refused(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 50}));
    assert!(e.contains("2 masters"), "{e}");

    // Extrapolating past the coordinate limit is refused, and so is an amount out of range.
    let (mut s, a, b) = two_fonts(simple_font("Base", 1.0, 800.0, 0.0), simple_font("Wide", 3.0, 800.0, 0.0));
    let e = refused(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 99_000}));
    assert!(e.contains("beyond"), "{e}");
    refused(&mut s, "font.interpolateFonts", json!({"a": a, "b": b, "amount": 200_000}));
    refused(&mut s, "font.interpolateFonts", json!({"a": a, "b": "no such font", "amount": 50}));
}

/// Masters Regular (400, 100), Bold (700, 100) and Condensed (400, 75) on Weight and Width, the
/// Weight axis mapped from user 300…700 to design 400…700, so design and user values differ.
fn exportable_font() -> Font {
    let mut f = variable_font();
    let mut masters = (*f.masters).clone();
    masters[1].name = "Bold".into();
    masters[1].location = PerAxis::as_read(vec![700.0, 100.0]);
    let mut condensed = masters[0].clone();
    condensed.id = "m03".into();
    condensed.name = "Condensed".into();
    condensed.location = PerAxis::as_read(vec![400.0, 75.0]);
    masters.push(condensed);
    f.masters = Arc::new(masters);
    let glyphs = f
        .glyphs
        .iter()
        .map(|g| {
            let mut g = Glyph::clone(g);
            let mut layer = g.layers[0].clone();
            layer.id = "m03".into();
            layer.master = "m03".into();
            g.layers.push(layer);
            Arc::new(g)
        })
        .collect();
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    let info = Arc::make_mut(&mut f.info);
    info.params = glyphcraft_interp::params::set_axis_mappings(&info.params, "wght", &[(300.0, 400.0), (700.0, 700.0)]).unwrap();
    f
}

/// Exports `s`'s font as a variable TrueType font and returns its bytes.
fn export_variable(s: &mut Session, name: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("glyphcraft-cross-axis-export-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let r = run(s, "file.exportVariable", json!({"destination": dir, "timestamp": 0}));
    let path = r["fonts"][0]["files"][0]["path"].as_str().unwrap_or_else(|| panic!("{r}")).to_string();
    let bytes = std::fs::read(path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    bytes
}

#[test]
fn variable_export_writes_cross_axis_mappings_as_avar_version_2() {
    use glyphcraft_tables::variations::{Space, avar_version, map_coordinates};
    use skrifa::raw::TableProvider;

    // Without mappings the linear Weight map needs no avar table at all.
    let mut plain = Session::new();
    plain.add_document(exportable_font(), None).unwrap();
    let bytes = export_variable(&mut plain, "plain");
    assert_eq!(avar_version(&glyphcraft_tables::read(&bytes, 0).unwrap()).unwrap(), None);

    let mut s = Session::new();
    s.add_document(exportable_font(), None).unwrap();
    run(
        &mut s,
        "font.setCrossAxisMappings",
        json!({"mappings": [
            {"input": {"wght": 700, "wdth": 100}, "output": {"wdth": 87.5}},
            {"input": {"wght": 550}, "output": {"wght": 520, "wdth": 90}},
        ]}),
    );
    let bytes = export_variable(&mut s, "mapped");
    let sfnt = glyphcraft_tables::read(&bytes, 0).unwrap();
    assert_eq!(avar_version(&sfnt).unwrap(), Some(2));
    let avar = skrifa::FontRef::new(&bytes).unwrap().avar().unwrap();
    assert!(avar.var_store().is_some(), "the mappings are a variation store");

    // Locations in user coordinates: design Weight 700 is user 700, design 550 is user 500.
    let mapped = |wght: f64, wdth: f64| {
        let out = map_coordinates(&sfnt, &[vec![(*b"wght", wght), (*b"wdth", wdth)]], Space::User).unwrap();
        out[0].mapped.iter().map(|(_, v)| *v).collect::<Vec<f64>>()
    };
    let close = |got: Vec<f64>, want: [f64; 2]| {
        assert!(got.len() == 2 && got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-3), "{got:?} is not {want:?}");
    };
    // Heavy weights narrow: at the full weight the width moves halfway to its minimum.
    close(mapped(700.0, 100.0), [1.0, -0.5]);
    // At design 550 the weight becomes design 520 (normalized 0.4) and the width 90 (−0.4).
    close(mapped(500.0, 100.0), [0.4, -0.4]);
    // The default location stays put.
    close(mapped(300.0, 100.0), [0.0, 0.0]);
}

/// The measure of reading `avar` version 2: export, open, compile again, and both fonts map
/// every location alike.
#[test]
fn opening_an_exported_variable_font_reads_the_cross_axis_mappings_back() {
    use glyphcraft_engine::compile::{Options, var::VariableOptions, var::compile_variable};
    use glyphcraft_tables::variations::{Space, map_coordinates};

    // An outline that varies on both axes: an opened font has the masters its outlines vary at.
    let mut source = exportable_font();
    for (i, (right, width)) in [(500.0, 600.0), (560.0, 700.0), (400.0, 480.0)].into_iter().enumerate() {
        let mut g = source.glyph_mut("A").unwrap();
        g.layers[i].shapes = vec![Shape::Path(Path::rect(60.0, 0.0, right, 700.0))];
        g.layers[i].width = width;
    }
    let mut s = Session::new();
    s.add_document(source, None).unwrap();
    run(
        &mut s,
        "font.setCrossAxisMappings",
        json!({"mappings": [
            {"input": {"wght": 700}, "output": {"wdth": 87.5}},
            {"input": {"wght": 550}, "output": {"wght": 520, "wdth": 90}},
            {"input": {"wdth": 75}, "output": {"wght": 430}},
        ]}),
    );
    let bytes = export_variable(&mut s, "back");
    let path = std::env::temp_dir().join(format!("glyphcraft-cross-axis-back-{}.ttf", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();
    let mut opened = Session::new();
    run(&mut opened, "file.open", json!({"path": path}));
    std::fs::remove_file(&path).unwrap();
    let font = opened.font().unwrap();

    // An opened font's design coordinates are its user range (Weight 300 to 700), so design 550
    // of the source (halfway) is 500, 520 is 460 and 430 is 340.
    let mut got = mappings(font).mappings;
    got.sort_by(|a, b| a.input.partial_cmp(&b.input).unwrap());
    type Place<'a> = &'a [(&'a str, f64)];
    let want: [(Place<'_>, Place<'_>); 3] =
        [(&[("wdth", 75.0)], &[("wght", 340.0)]), (&[("wght", 500.0)], &[("wght", 460.0), ("wdth", 90.0)]), (&[("wght", 700.0)], &[("wdth", 87.5)])];
    let alike = |got: &[(String, f64)], want: &[(&str, f64)]| {
        got.len() == want.len() && got.iter().zip(want).all(|((t, v), (tag, w))| t == tag && (v - w).abs() < 0.05)
    };
    assert_eq!(got.len(), 3, "{got:?}");
    for (g, (input, output)) in got.iter().zip(want) {
        assert!(alike(&g.input, input) && alike(&g.output, output), "{got:?}");
    }

    let again = compile_variable(font, None, &Options::default(), &VariableOptions::default()).unwrap().compiled.bytes;
    let (first, second) = (glyphcraft_tables::read(&bytes, 0).unwrap(), glyphcraft_tables::read(&again, 0).unwrap());
    for wght in [300.0, 350.0, 500.0, 610.0, 700.0] {
        for wdth in [75.0, 82.0, 100.0] {
            let at = [vec![(*b"wght", wght), (*b"wdth", wdth)]];
            let one = map_coordinates(&first, &at, Space::User).unwrap().remove(0).mapped;
            let two = map_coordinates(&second, &at, Space::User).unwrap().remove(0).mapped;
            assert!(one.iter().zip(&two).all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() < 3.0 / 16384.0), "at {wght}, {wdth}: {one:?} and {two:?}");
        }
    }
}
