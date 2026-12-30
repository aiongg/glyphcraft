use std::sync::Arc;

use glyphcraft_model::{Axis, ColorStop, Extend, GradientKind, Node, NodeKind, Path, PerAxis, Transform};
use glyphcraft_plist::Num;

use super::*;
use crate::Files;
use crate::colorkeys::{COLOR_PALETTES, close};

fn plist(body: &str) -> Vec<u8> {
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n{body}\n</plist>\n"
    )
    .into_bytes()
}

fn value(body: &str) -> Value {
    glyphcraft_plist::xmlplist::parse(&String::from_utf8(plist(body)).unwrap()).unwrap().root
}

/// A glyph with one rectangle from (`x0`, `y0`) to (`x1`, `y1`).
fn glif(name: &str, [x0, y0, x1, y1]: [i32; 4]) -> Vec<u8> {
    format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<glyph name=\"{name}\" format=\"2\">\n  <advance width=\"600\"/>\n  <outline>\n    <contour>\n      <point x=\"{x0}\" y=\"{y0}\" type=\"line\"/>\n      <point x=\"{x1}\" y=\"{y0}\" type=\"line\"/>\n      <point x=\"{x1}\" y=\"{y1}\" type=\"line\"/>\n      <point x=\"{x0}\" y=\"{y1}\" type=\"line\"/>\n    </contour>\n  </outline>\n</glyph>\n"
    )
    .into_bytes()
}

/// A UFO with glyphs `A`, `B` (both 100 to 500 across, 0 to 700 up) and `C` (0 to 200 square),
/// in that order, with `lib` as the rest of its lib.
fn ufo(lib: &str) -> Files {
    let mut files = Files::new();
    files.insert(
        "metainfo.plist".into(),
        plist("<dict>\n<key>creator</key>\n<string>org.example</string>\n<key>formatVersion</key>\n<integer>3</integer>\n</dict>"),
    );
    files.insert(
        "fontinfo.plist".into(),
        plist("<dict>\n<key>familyName</key>\n<string>Painted</string>\n<key>unitsPerEm</key>\n<integer>1000</integer>\n</dict>"),
    );
    files.insert(
        "layercontents.plist".into(),
        plist("<array>\n<array>\n<string>public.default</string>\n<string>glyphs</string>\n</array>\n</array>"),
    );
    files.insert(
        "glyphs/contents.plist".into(),
        plist(
            "<dict>\n<key>A</key>\n<string>A_.glif</string>\n<key>B</key>\n<string>B_.glif</string>\n<key>C</key>\n<string>C_.glif</string>\n</dict>",
        ),
    );
    files.insert("glyphs/A_.glif".into(), glif("A", [100, 0, 500, 700]));
    files.insert("glyphs/B_.glif".into(), glif("B", [100, 0, 500, 700]));
    files.insert("glyphs/C_.glif".into(), glif("C", [0, 0, 200, 200]));
    files.insert(
        "lib.plist".into(),
        plist(&format!(
            "<dict>\n{lib}<key>public.glyphOrder</key>\n<array>\n<string>A</string>\n<string>B</string>\n<string>C</string>\n</array>\n</dict>"
        )),
    );
    files
}

const PALETTES: &str = concat!(
    "<key>com.github.googlei18n.ufo2ft.colorPalettes</key><array><array>",
    "<array><real>0.0</real><real>1.0</real><real>0.0</real><real>1.0</real></array>",
    "<array><real>1.0</real><real>1.0</real><real>1.0</real><real>1.0</real></array>",
    "</array></array>\n"
);

fn rect(x0: f64, y0: f64, x1: f64, y1: f64, attrs: ShapeAttrs) -> Shape {
    let mut p = Path::rect(x0, y0, x1, y1);
    p.info.attrs = attrs;
    Shape::Path(p)
}

fn fill(color: Color) -> ShapeAttrs {
    ShapeAttrs { fill_color: Some(color), ..Default::default() }
}

fn gradient(kind: GradientKind, from: Color, to: Color) -> ShapeAttrs {
    let stops = vec![ColorStop { offset: 0.0, color: from }, ColorStop { offset: 1.0, color: to }];
    ShapeAttrs { gradient: Some(Gradient { kind, stops, extend: Extend::Pad }), ..Default::default() }
}

fn full_color(master: &str, id: &str, shapes: Vec<Shape>) -> Layer {
    let mut l = Layer::new(master, 600.0);
    l.id = id.to_string();
    l.info.name = Some(FULL_COLOR_NAME.to_string());
    l.info.attrs.full_color = true;
    l.shapes = shapes;
    l
}

fn lib_value(files: &Files, key: &str) -> Value {
    let lib = glyphcraft_plist::xmlplist::parse(std::str::from_utf8(&files["lib.plist"]).unwrap()).unwrap().root;
    lib.as_dict().and_then(|d| d.get(key)).cloned().unwrap_or(Value::Bool(false))
}

/// The colour layers of `glyph` without their ids, which the reader numbers itself.
fn painted(font: &Font, glyph: &str) -> Vec<Layer> {
    let g = font.glyph(glyph).unwrap();
    g.layers
        .iter()
        .filter(|l| l.info.attrs.full_color)
        .map(|l| {
            let mut l = l.clone();
            l.id = String::new();
            l.extra = Default::default();
            l
        })
        .collect()
}

/// glyphsLib's `to_ufos(minimal=True)` of a Glyphs 3 source with the same three glyphs: `A`'s
/// full-colour layer has a red rectangle and a red-to-blue linear gradient one, `B`'s master layer
/// is full colour with a green-to-red radial gradient, and `C`'s full-colour layer has a red
/// square and a component of `B` moved 300 across. Generated once with glyphsLib 6.
const GLYPHSLIB_LAYERS: &str = concat!(
    "<dict><key>A</key><dict><key>Format</key><integer>1</integer><key>Layers</key><array>",
    "<dict><key>Format</key><integer>10</integer><key>Glyph</key><string>A.color0</string><key>Paint</key><dict><key>Alpha</key><real>1.0</real><key>Format</key><integer>2</integer><key>PaletteIndex</key><integer>2</integer></dict></dict>",
    "<dict><key>Format</key><integer>10</integer><key>Glyph</key><string>A.color1</string><key>Paint</key><dict><key>ColorLine</key><dict><key>ColorStop</key><array>",
    "<dict><key>Alpha</key><real>1.0</real><key>PaletteIndex</key><integer>2</integer><key>StopOffset</key><integer>0</integer></dict>",
    "<dict><key>Alpha</key><real>1.0</real><key>PaletteIndex</key><integer>3</integer><key>StopOffset</key><integer>1</integer></dict>",
    "</array><key>Extend</key><string>pad</string></dict><key>Format</key><integer>4</integer><key>x0</key><integer>300</integer><key>x1</key><integer>500</integer><key>x2</key><integer>1000</integer><key>y0</key><integer>0</integer><key>y1</key><integer>700</integer><key>y2</key><integer>-200</integer></dict></dict>",
    "</array></dict>",
    "<key>B</key><dict><key>Format</key><integer>1</integer><key>Layers</key><array>",
    "<dict><key>Format</key><integer>10</integer><key>Glyph</key><string>B</string><key>Paint</key><dict><key>ColorLine</key><dict><key>ColorStop</key><array>",
    "<dict><key>Alpha</key><real>1.0</real><key>PaletteIndex</key><integer>4</integer><key>StopOffset</key><integer>0</integer></dict>",
    "<dict><key>Alpha</key><real>1.0</real><key>PaletteIndex</key><integer>2</integer><key>StopOffset</key><integer>1</integer></dict>",
    "</array><key>Extend</key><string>pad</string></dict><key>Format</key><integer>6</integer><key>r0</key><integer>0</integer><key>r1</key><real>531.5072906367325</real><key>x0</key><integer>100</integer><key>x1</key><integer>100</integer><key>y0</key><real>350.0</real><key>y1</key><real>350.0</real></dict></dict>",
    "</array></dict>",
    "<key>C</key><dict><key>Format</key><integer>1</integer><key>Layers</key><array>",
    "<dict><key>Format</key><integer>10</integer><key>Glyph</key><string>C.color0</string><key>Paint</key><dict><key>Alpha</key><real>1.0</real><key>Format</key><integer>2</integer><key>PaletteIndex</key><integer>2</integer></dict></dict>",
    "<dict><key>Format</key><integer>14</integer><key>Paint</key><dict><key>Format</key><integer>11</integer><key>Glyph</key><string>B</string></dict><key>dx</key><integer>300</integer><key>dy</key><integer>0</integer></dict>",
    "</array></dict></dict>"
);

const GLYPHSLIB_PALETTES: &str = concat!(
    "<array><array>",
    "<array><real>0.0</real><real>1.0</real><real>0.0</real><real>1.0</real></array>",
    "<array><real>1.0</real><real>1.0</real><real>1.0</real><real>1.0</real></array>",
    "<array><real>1.0</real><real>0.0</real><real>0.0</real><real>1.0</real></array>",
    "<array><real>0.0</real><real>0.0</real><real>1.0</real><real>1.0</real></array>",
    "<array><real>0.0</real><real>1.0</real><real>0.0</real><real>1.0</real></array>",
    "</array></array>"
);

#[test]
fn full_colour_layers_of_paths_are_written_as_glyphslib_writes_them() {
    let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
    let m = font.masters[0].id.clone();
    let (red, green, blue) = (Color::Rgba([1.0, 0.0, 0.0, 1.0]), Color::Rgba([0.0, 1.0, 0.0, 1.0]), Color::Rgba([0.0, 0.0, 1.0, 1.0]));
    let linear = GradientKind::Linear { start: (0.0, 0.0).into(), end: (1.0, 1.0).into() };
    let a = full_color(&m, "L1", vec![rect(100.0, 0.0, 300.0, 700.0, fill(red)), rect(300.0, 0.0, 500.0, 700.0, gradient(linear, red, blue))]);
    font.glyph_mut("A").unwrap().layers.push(a);
    {
        let mut b = font.glyph_mut("B").unwrap();
        let master = b.layer_mut(&m).unwrap();
        master.info.attrs.full_color = true;
        let radial =
            GradientKind::Radial { start: (0.0, 0.5).into(), end: (1.0, 0.5).into(), start_radius: 0.0, end_radius: 0.0, angle: 0.0, circle: false };
        master.shapes = vec![rect(100.0, 0.0, 500.0, 700.0, gradient(radial, green, red))];
    }
    let c = full_color(&m, "L2", vec![rect(0.0, 0.0, 200.0, 200.0, fill(red)), Shape::Component(Component::new("B", 300.0, 0.0))]);
    font.glyph_mut("C").unwrap().layers.push(c);
    assert_eq!(crate::ufo::layers_left_out(&font, false), 0);

    let out = crate::ufo::write(&font).unwrap();
    let layers = lib_value(&out, COLOR_LAYERS);
    assert!(close(&layers, &value(GLYPHSLIB_LAYERS)), "{}", glyphcraft_plist::xmlplist::write_fragment(&layers));
    assert!(close(&lib_value(&out, COLOR_PALETTES), &value(GLYPHSLIB_PALETTES)));
    for (name, x) in [("A.color0", "300"), ("A.color1", "500"), ("C.color0", "200")] {
        let file = out.iter().find(|(k, v)| k.starts_with("glyphs/") && String::from_utf8_lossy(v).contains(&format!("name=\"{name}\""))).unwrap();
        let text = String::from_utf8_lossy(file.1);
        assert!(text.contains(&format!("x=\"{x}\"")) && !text.contains("<unicode"), "{name}: {text}");
    }
    let order = lib_value(&out, "public.glyphOrder");
    assert!(!glyphcraft_plist::xmlplist::write_fragment(&order).contains(".color"), "the layer glyphs stay out of the glyph order");
    assert!(!out.keys().any(|k| k.starts_with("glyphs.")), "no UFO layer for the color layers: {:?}", out.keys());
    assert!(!crate::ufo::info_losses(&font).iter().any(|l| l.contains("paint attributes")), "{:?}", crate::ufo::info_losses(&font));
}

#[test]
fn layer_glyphs_fold_back_into_their_colour_layers() {
    let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
    let m = font.masters[0].id.clone();
    let p = |index: u16| Color::Palette { index, alpha: 1.0 };
    let linear = GradientKind::Linear { start: (0.0, 0.25).into(), end: (1.0, 0.75).into() };
    let one = full_color(&m, "L1", vec![rect(100.0, 0.0, 300.0, 700.0, fill(p(0)))]);
    // Two shapes with one gradient make one layer glyph.
    let two = full_color(
        &m,
        "L2",
        vec![rect(300.0, 0.0, 500.0, 700.0, gradient(linear, p(0), p(1))), rect(320.0, 20.0, 340.0, 40.0, gradient(linear, p(0), p(1)))],
    );
    font.glyph_mut("A").unwrap().layers.extend([one, two]);
    {
        let mut b = font.glyph_mut("B").unwrap();
        let master = b.layer_mut(&m).unwrap();
        master.info.attrs.full_color = true;
        let path = Path::new(
            true,
            vec![Node::new(100.0, 0.0, NodeKind::Line), Node::new(500.0, 0.0, NodeKind::Line), Node::new(300.0, 700.0, NodeKind::Line)],
        );
        let mut path = path;
        path.info.attrs = fill(Color::Palette { index: 1, alpha: 0.5 });
        master.shapes = vec![Shape::Path(path)];
    }
    // A component of a colour glyph paints that glyph's colour layers.
    let colr = full_color(&m, "L3", vec![Shape::Component(Component::new("B", 300.0, 0.0))]);
    font.glyph_mut("C").unwrap().layers.push(colr);

    let out = crate::ufo::write(&font).unwrap();
    assert!(out.values().any(|v| String::from_utf8_lossy(v).contains("name=\"A.color1\"")));
    let back = crate::ufo::read(&out).unwrap();
    for name in ["A.color0", "A.color1"] {
        assert!(back.glyph(name).is_none(), "{name} is folded into its layer");
    }
    for glyph in ["A", "B", "C"] {
        assert_eq!(painted(&back, glyph), painted(&font, glyph), "{glyph}: model → UFO → model");
    }
    assert!(back.masters[0].user_data.get(COLOR_LAYERS).is_none());
    assert_eq!(crate::ufo::write(&back).unwrap(), out, "written again the same");

    // A layer glyph that carries more than the writer gives it stays a glyph of its own.
    let mut files = out.clone();
    let (key, glif) = files.iter().find(|(k, v)| k.starts_with("glyphs/") && String::from_utf8_lossy(v).contains("name=\"A.color0\"")).unwrap();
    let (key, glif) = (key.clone(), String::from_utf8_lossy(glif).replace("  <outline>", "  <unicode hex=\"E000\"/>\n  <outline>"));
    files.insert(key, glif.into_bytes());
    let kept = crate::ufo::read(&files).unwrap();
    assert!(kept.glyph("A.color0").is_some());
    assert!(kept.glyph("A.color1").is_none());
    assert_eq!(crate::ufo::write(&kept).unwrap(), files, "written back as read");
}

#[test]
fn variable_paints_turned_gradients_and_colour_glyph_paints_read_and_write_back() {
    // `C` is painted by a variable linear gradient (its stops variable too) inside a variable
    // translation, a radial gradient turned 30 degrees about a point, and `A`'s colour layers.
    let stop = |offset: i64, index: i64, var: Option<i64>| {
        let var = var.map(|v| format!("<key>VarIndexBase</key><integer>{v}</integer>")).unwrap_or_default();
        format!(
            "<dict><key>Alpha</key><real>1.0</real><key>PaletteIndex</key><integer>{index}</integer><key>StopOffset</key><integer>{offset}</integer>{var}</dict>"
        )
    };
    let line = |var: bool| {
        let (a, b) = if var { (Some(3), Some(4)) } else { (None, None) };
        format!(
            "<key>ColorLine</key><dict><key>ColorStop</key><array>{}{}</array><key>Extend</key><string>pad</string></dict>",
            stop(0, 0, a),
            stop(1, 1, b)
        )
    };
    let lib = format!(
        concat!(
            "{palettes}<key>com.github.googlei18n.ufo2ft.colorLayers</key><dict>",
            "<key>A</key><array><dict><key>Format</key><integer>10</integer><key>Glyph</key><string>A</string><key>Paint</key>",
            "<dict><key>Alpha</key><real>1.0</real><key>Format</key><integer>2</integer><key>PaletteIndex</key><integer>0</integer></dict></dict></array>",
            "<key>C</key><dict><key>Format</key><integer>1</integer><key>Layers</key><array>",
            "<dict><key>Format</key><integer>15</integer><key>Paint</key><dict><key>Format</key><integer>10</integer><key>Glyph</key><string>B</string>",
            "<key>Paint</key><dict>{var_line}<key>Format</key><integer>5</integer><key>VarIndexBase</key><integer>0</integer>",
            "<key>x0</key><integer>100</integer><key>x1</key><integer>500</integer><key>x2</key><integer>100</integer>",
            "<key>y0</key><integer>0</integer><key>y1</key><integer>0</integer><key>y2</key><integer>-400</integer></dict></dict>",
            "<key>VarIndexBase</key><integer>5</integer><key>dx</key><integer>10</integer><key>dy</key><integer>0</integer></dict>",
            "<dict><key>Format</key><integer>26</integer><key>Paint</key><dict><key>Format</key><integer>10</integer><key>Glyph</key><string>B</string>",
            "<key>Paint</key><dict>{line}<key>Format</key><integer>6</integer><key>r0</key><integer>0</integer><key>r1</key><integer>200</integer>",
            "<key>x0</key><integer>300</integer><key>x1</key><integer>300</integer><key>y0</key><integer>350</integer><key>y1</key><integer>350</integer></dict></dict>",
            "<key>angle</key><integer>30</integer><key>centerX</key><integer>300</integer><key>centerY</key><integer>350</integer></dict>",
            "<dict><key>Format</key><integer>11</integer><key>Glyph</key><string>A</string></dict>",
            "</array></dict></dict>\n"
        ),
        palettes = PALETTES,
        var_line = line(true),
        line = line(false),
    );
    let files = ufo(&lib);
    let font = crate::ufo::read(&files).unwrap();
    assert!(font.masters[0].user_data.get(COLOR_LAYERS).is_none(), "every entry is typed: {:?}", font.masters[0].user_data.get(COLOR_LAYERS));
    let a = font.glyph("A").unwrap().layer(&font.masters[0].id).unwrap();
    assert!(a.info.attrs.full_color, "`A` paints its own master layer");
    let c = painted(&font, "C");
    let components: Vec<&Component> = c
        .iter()
        .filter_map(|l| match l.shapes.as_slice() {
            [Shape::Component(c)] => Some(c),
            _ => None,
        })
        .collect();
    assert_eq!(components.len(), 3);
    let [var, turned, colr] = components.as_slice() else { panic!() };
    let record = var.extra.get(Family::Ufo, "paintVar").and_then(Value::as_dict).unwrap();
    assert_eq!(record.get("VarIndexBase").and_then(Value::as_num), Some(Num::Int(0)));
    assert!(matches!(turned.transform, Transform::Matrix(_)), "{:?}", turned.transform);
    assert!(matches!(turned.info.attrs.gradient.as_ref().map(|g| &g.kind), Some(GradientKind::Radial { .. })));
    assert_eq!((colr.glyph.as_str(), colr.info.attrs.is_empty()), ("A", true));

    let out = crate::ufo::write(&font).unwrap();
    let written = lib_value(&out, COLOR_LAYERS);
    let read = lib_value(&files, COLOR_LAYERS);
    assert!(close(&written, &read), "{}", glyphcraft_plist::xmlplist::write_fragment(&written));
    assert_eq!(crate::ufo::read(&out).map(|f| painted(&f, "C")).unwrap(), c);

    // A radial gradient under a skew is an ellipse: it stays user data.
    let skewed = lib
        .replace("<integer>26</integer>", "<integer>30</integer>")
        .replace("<key>angle</key>", "<key>xSkewAngle</key><integer>20</integer><key>ySkewAngle</key>");
    let font = crate::ufo::read(&ufo(&skewed)).unwrap();
    let kept = font.masters[0].user_data.get(COLOR_LAYERS).and_then(Value::as_dict).unwrap();
    assert_eq!(kept.entries.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["C"]);
}

#[test]
fn a_layer_glyph_that_feature_code_names_stays_in_the_font() {
    let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
    let m = font.masters[0].id.clone();
    let p = |index: u16| fill(Color::Palette { index, alpha: 1.0 });
    let shapes = vec![rect(100.0, 0.0, 300.0, 700.0, p(0)), rect(300.0, 0.0, 500.0, 700.0, p(1))];
    font.glyph_mut("A").unwrap().layers.push(full_color(&m, "L1", shapes));
    let files = crate::ufo::write(&font).unwrap();
    for (code, kept) in [
        ("feature ss01 {\n    sub A by A.color0;\n} ss01;\n", [true, false]),
        ("@parts = [A.color0 - A.color1];\n", [true, true]),
        ("feature ss01 {\n    sub A by B;\n} ss01;\n", [false, false]),
    ] {
        let mut files = files.clone();
        files.insert("features.fea".into(), code.as_bytes().to_vec());
        let font = crate::ufo::read(&files).unwrap();
        assert_eq!(["A.color0", "A.color1"].map(|n| font.glyph(n).is_some()), kept, "{code}");
    }
}

#[test]
fn feature_code_names_glyphs_and_ranges() {
    let mut named = Named::default();
    named.add("sub a.sc' lookup x b-dash; [f.color0-f.color9] [g.color00 - g.color12] # h.color1");
    for name in ["a.sc", "b-dash", "f.color0", "f.color5", "f.color9", "g.color07", "h.color1"] {
        assert!(named.has(name), "{name}");
    }
    for name in ["a", "f.color100", "h.color2.alt", "color0"] {
        assert!(!named.has(name), "{name}");
    }
}

#[test]
fn folding_many_layer_glyphs_looks_at_each_glyph_a_bounded_number_of_times() {
    const BASES: usize = 1000;
    let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
    let m = font.masters[0].id.clone();
    let p = |index: u16| Color::Palette { index, alpha: 1.0 };
    for i in 0..BASES {
        let name = format!("g{i}");
        font.add_glyph(&name, vec![], 600.0).unwrap();
        let layers = [
            full_color(&m, &format!("{name}.a"), vec![rect(100.0, 0.0, 300.0, 700.0, fill(p(0)))]),
            full_color(&m, &format!("{name}.b"), vec![rect(300.0, 0.0, 500.0, 700.0, fill(p(1)))]),
        ];
        font.glyph_mut(&name).unwrap().layers.extend(layers);
    }
    let out = crate::ufo::write(&font).unwrap();
    let written = 3 + 3 * BASES;
    COUNTED.with(|c| c.set(0));
    let back = crate::ufo::read(&out).unwrap();
    let counted = COUNTED.with(|c| c.get());
    assert!(back.glyph("g0.color0").is_none() && back.glyph(&format!("g{}.color1", BASES - 1)).is_none());
    assert_eq!(back.glyphs.len(), font.glyphs.len());
    assert_eq!(painted(&back, "g7"), painted(&font, "g7"));
    // Each glyph once when the fold starts, then each base twice and each layer glyph once as it
    // folds: linear in the font, however many layer glyphs there are.
    assert!(counted <= 3 * written, "{counted} glyphs looked at for {written} written");
}

#[test]
fn elliptical_gradients_of_shapes_and_of_a_painted_master_layer_come_back() {
    let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
    let m = font.masters[0].id.clone();
    let p = |index: u16| Color::Palette { index, alpha: 1.0 };
    let oval = |angle: f64, end_radius: f64| {
        let centre = (0.5, 0.5).into();
        gradient(GradientKind::Radial { start: centre, end: centre, start_radius: 0.0, end_radius, angle, circle: false }, p(0), p(1))
    };
    let two = vec![rect(100.0, 0.0, 200.0, 700.0, oval(0.0, 0.5)), rect(400.0, 0.0, 500.0, 700.0, oval(30.0, 0.75))];
    font.glyph_mut("A").unwrap().layers.push(full_color(&m, "L1", two));
    {
        let mut b = font.glyph_mut("B").unwrap();
        let master = b.layer_mut(&m).unwrap();
        master.info.attrs.full_color = true;
        master.shapes = vec![rect(100.0, 0.0, 500.0, 700.0, oval(15.0, 0.25))];
    }
    let gradients = |font: &Font| -> Vec<Option<Gradient>> {
        ["A", "B"]
            .iter()
            .flat_map(|g| painted(font, g))
            .flat_map(|l| l.shapes)
            .map(|s| match s {
                Shape::Path(p) => p.info.attrs.gradient.clone(),
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let out = crate::ufo::write(&font).unwrap();
    let back = crate::ufo::read(&out).unwrap();
    assert_eq!(back.glyphs.len(), 3, "the layer glyphs are folded");
    assert_eq!(gradients(&back), gradients(&font));
    assert_eq!(gradients(&back).len(), 3);
    assert_eq!(crate::ufo::write(&back).unwrap(), out);
}

/// The start of the save report's line for master layers that open as separate layers.
const MASTER_LOSS: &str = "the full color of master layers";
/// The start of its line for other full-colour layers that open as several.
const SPLIT_LOSS: &str = "full-color layers of several fills";
const RECORD_DROPPED: &str = "no longer fits the color layer list or the outlines";
const LAYERS_DROPPED: &str = "record of the full-color layers with several fills no longer fits";

fn palette_fill(index: u16) -> ShapeAttrs {
    fill(Color::Palette { index, alpha: 1.0 })
}

/// Rectangles side by side, from `x` on, one for each palette index.
fn row(x: f64, fills: &[u16]) -> Vec<Shape> {
    let mut left = x;
    let mut out = Vec::new();
    for index in fills {
        out.push(rect(left, 0.0, left + 80.0, 700.0, palette_fill(*index)));
        left += 100.0;
    }
    out
}

/// Shapes to compare: a path as it is, a component by its glyph, its place and its paint, because a
/// GLIF gives it a matrix.
fn comparable(shapes: &[Shape]) -> Vec<(Option<Shape>, String, [f64; 6], ShapeAttrs)> {
    shapes
        .iter()
        .map(|s| match s {
            Shape::Component(c) => (None, c.glyph.clone(), c.affine().as_coeffs(), c.info.attrs.clone()),
            other => (Some(other.clone()), String::new(), [0.0; 6], ShapeAttrs::default()),
        })
        .collect()
}

fn paint_master(font: &mut Font, glyph: &str, master: &str, shapes: Vec<Shape>) {
    let mut g = font.glyph_mut(glyph).unwrap();
    let l = g.layer_mut(master).unwrap();
    l.info.attrs.full_color = true;
    l.shapes = shapes;
}

/// The path of the GLIF of `glyph` in the default layer.
fn glif_of(files: &Files, glyph: &str) -> String {
    let name = format!("name=\"{glyph}\"");
    files.iter().find(|(k, v)| k.starts_with("glyphs/") && String::from_utf8_lossy(v).contains(&name)).map(|(k, _)| k.clone()).unwrap()
}

/// Replaces the first `from` after `after` in the file at `path`.
fn edit(files: &mut Files, path: &str, after: &str, from: &str, to: &str) {
    let text = String::from_utf8(files[path].clone()).unwrap();
    let (before, rest) = text.split_once(after).unwrap_or_else(|| panic!("{after} in {text}"));
    assert!(rest.contains(from), "{from} in {rest}");
    let text = format!("{before}{after}{}", rest.replacen(from, to, 1));
    files.insert(path.to_string(), text.into_bytes());
}

#[test]
fn a_master_layer_of_several_fills_comes_back() {
    let moved = |glyph: &str, x: f64, attrs: ShapeAttrs| {
        let mut c = Component::new(glyph, x, 0.0);
        c.info.attrs = attrs;
        Shape::Component(c)
    };
    // `B`'s master layer is full colour, so a component of it without a fill paints its colours.
    let colour_glyph = || moved("B", 300.0, ShapeAttrs::default());
    let first = || rect(100.0, 0.0, 180.0, 700.0, palette_fill(0));
    let cases: [(&str, Vec<Shape>, Vec<usize>); 5] = [
        ("two fills", row(100.0, &[0, 0, 1]), vec![2, 1]),
        ("a fill that comes twice", row(100.0, &[0, 1, 1, 0]), vec![1, 2, 1]),
        ("a component with a fill", vec![moved("C", 20.0, palette_fill(1)), first()], vec![1, 1]),
        ("a component of a colour glyph", vec![first(), colour_glyph()], vec![1, 1]),
        ("that component alone", vec![colour_glyph()], vec![1]),
    ];
    for (what, shapes, runs) in cases {
        for more in [false, true] {
            let what = format!("{what}, another full-color layer: {more}");
            let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
            let m = font.masters[0].id.clone();
            paint_master(&mut font, "B", &m, row(120.0, &[1]));
            paint_master(&mut font, "A", &m, shapes.clone());
            if more {
                font.glyph_mut("A").unwrap().layers.push(full_color(&m, "L1", row(140.0, &[1, 0])));
            }
            let losses = crate::ufo::info_losses(&font);
            assert!(!losses.iter().any(|l| l.contains(MASTER_LOSS)), "{what}: {losses:?}");
            assert!(!losses.iter().any(|l| l.starts_with(SPLIT_LOSS)), "{what}: {losses:?}");

            let mut files = crate::ufo::write(&font).unwrap();
            let plain = crate::ufo::read_plain(&files).unwrap().0;
            assert_eq!(full_color_runs(&plain.glyph("A").unwrap().layers[0]), Some(runs.clone()), "{what}");
            assert_eq!(full_color_runs(&plain.glyph("B").unwrap().layers[0]), None, "{what}: one fill needs no record");

            // Another tool's file names for the made glyphs stay.
            let made: Vec<String> = files
                .iter()
                .filter(|(k, v)| k.starts_with("glyphs/") && String::from_utf8_lossy(v).contains(".color"))
                .map(|(k, _)| k.clone())
                .collect();
            for path in made.iter().filter(|p| p.ends_with(".glif")) {
                let old = path.strip_prefix("glyphs/").unwrap();
                edit(&mut files, "glyphs/contents.plist", "", &format!("<string>{old}</string>"), &format!("<string>own_{old}</string>"));
                let v = files.remove(path).unwrap();
                files.insert(format!("glyphs/own_{old}"), v);
            }

            let (back, warnings) = crate::ufo::read_reporting(&files).unwrap();
            assert_eq!(warnings, Vec::<String>::new(), "{what}");
            assert_eq!(back.glyphs.len(), 3, "{what}: the made glyphs are gone");
            let mut want = vec![comparable(&shapes)];
            if more {
                want.push(comparable(&row(140.0, &[1, 0])));
            }
            assert_eq!(painted(&back, "A").iter().map(|l| comparable(&l.shapes)).collect::<Vec<_>>(), want, "{what}");
            assert!(back.glyph("A").unwrap().layers[0].info.attrs.full_color, "{what}");
            assert_eq!(crate::ufo::write(&back).unwrap(), files, "{what}: written again the same");
        }
    }
}

/// The save report counts the full-colour layers other than master layers that open as several, and no
/// colour for a component that paints a colour glyph.
#[test]
fn full_colour_layers_that_open_as_several_are_reported() {
    let component = |glyph: &str, attrs: ShapeAttrs| {
        let mut c = Component::new(glyph, 30.0, 0.0);
        c.info.attrs = attrs;
        Shape::Component(c)
    };
    let plain = ShapeAttrs::default;
    let orange = || fill(Color::Rgba([1.0, 0.5, 0.0, 1.0]));
    // The layers of `A` and their width, how many of them open as several, and how many have a colour the
    // palettes lack. `A` is 600 wide, `B` is a colour glyph and `C` is not.
    let cases: [(&str, Vec<Vec<Shape>>, f64, usize, usize); 8] = [
        ("one fill of several shapes", vec![row(100.0, &[1, 1])], 600.0, 0, 0),
        ("two fills and three", vec![row(100.0, &[0, 1]), row(120.0, &[1]), row(140.0, &[0, 1, 0])], 600.0, 0, 0),
        ("two fills in a width of their own", vec![row(100.0, &[0, 1])], 500.0, 1, 0),
        ("a colour glyph alone", vec![vec![component("B", plain())]], 600.0, 0, 0),
        ("a fill and a colour glyph", vec![vec![rect(100.0, 0.0, 180.0, 700.0, palette_fill(0)), component("B", plain())]], 600.0, 0, 0),
        ("two color glyphs", vec![vec![component("B", plain()), component("B", plain())]], 600.0, 0, 0),
        ("a glyph without colours, in the default grey", vec![vec![component("C", plain())]], 600.0, 0, 1),
        ("a colour glyph with a fill of its own", vec![vec![component("B", orange())]], 600.0, 0, 1),
    ];
    for (what, layers, width, split, added) in cases {
        let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
        let m = font.masters[0].id.clone();
        paint_master(&mut font, "B", &m, row(120.0, &[1]));
        let count = layers.len();
        let layers = layers.into_iter().enumerate().map(|(k, shapes)| Layer { width, ..full_color(&m, &format!("L{k}"), shapes) });
        font.glyph_mut("A").unwrap().layers.extend(layers);
        let losses = crate::ufo::info_losses(&font);
        let number = |start: &str| {
            let line = losses.iter().find(|l| l.starts_with(start))?;
            line.rsplit_once('(')?.1.strip_suffix(')')?.parse::<usize>().ok()
        };
        assert_eq!(number(SPLIT_LOSS).unwrap_or(0), split, "{what}: {losses:?}");
        assert_eq!(number("the colors of full-color layers in the color layer list").unwrap_or(0), added, "{what}: {losses:?}");

        // The report is what happens: more layers only where it says so, more colours only where it says so.
        let files = crate::ufo::write(&font).unwrap();
        let back = crate::ufo::read(&files).unwrap();
        assert_eq!(painted(&back, "A").len() > count, split > 0, "{what}");
        let colours = lib_value(&files, COLOR_PALETTES).as_array().and_then(|p| p.items.first()?.as_array().map(|p| p.items.len()));
        assert_eq!(colours, Some(2 + added), "{what}");
    }
}

/// Each source of a designspace has a list of its own, so a glyph may be painted in place in one and
/// in runs in another.
#[test]
fn layers_with_fills_of_their_own_come_back_from_a_designspace() {
    let cases: [(&[u16], &[u16], bool); 4] =
        [(&[0, 0, 1], &[0, 1, 0], true), (&[0, 0], &[1, 0], true), (&[1, 0], &[0], true), (&[0], &[0, 1], false)];
    for (light, dark, dark_master) in cases {
        let what = format!("{light:?} and {dark:?}, the second on its master layer: {dark_master}");
        let mut font = Font::new("Painted");
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![400.0]);
        let mut bold = font.masters[0].clone();
        (bold.id, bold.name, bold.location) = ("m02".into(), "Bold".into(), PerAxis::as_read(vec![700.0]));
        Arc::make_mut(&mut font.masters).push(bold);
        for name in font.glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>() {
            let mut g = font.glyph_mut(&name).unwrap();
            let mut l = g.layers[0].clone();
            (l.id, l.master) = ("m02".into(), "m02".into());
            g.layers.push(l);
        }
        paint_master(&mut font, "A", "m01", row(100.0, light));
        if dark_master {
            paint_master(&mut font, "A", "m02", row(110.0, dark));
        } else {
            let mut a = font.glyph_mut("A").unwrap();
            a.layer_mut("m02").unwrap().shapes = vec![rect(50.0, 0.0, 550.0, 700.0, ShapeAttrs::default())];
            a.layers.push(full_color("m02", "L1", row(110.0, dark)));
        }
        let losses = crate::designspace::info_losses(&font);
        assert!(!losses.iter().any(|l| l.contains(MASTER_LOSS) || l.starts_with(SPLIT_LOSS)), "{what}: {losses:?}");

        let out = crate::designspace::write(&font).unwrap();
        let (back, warnings) = crate::designspace::read_reporting(&out.document, &out.ufos).unwrap();
        assert!(!warnings.iter().any(|w| w.contains(RECORD_DROPPED) || w.contains(LAYERS_DROPPED)), "{what}: {warnings:?}");
        assert_eq!(back.glyphs.len(), font.glyphs.len(), "{what}: the made glyphs are gone");
        let layers = |font: &Font| -> Vec<(String, bool, Vec<Shape>)> {
            let mut out: Vec<_> = font
                .glyph("A")
                .unwrap()
                .layers
                .iter()
                .map(|l| (format!("{} {}", l.master, l.is_master_layer()), l.info.attrs.full_color, l.shapes.clone()))
                .collect();
            out.sort_by(|a, b| a.0.cmp(&b.0));
            out
        };
        assert_eq!(layers(&back), layers(&font), "{what}");
    }
}

/// Whether the files of `font` give the master layer of `A` its two fills back without a warning, and
/// are written again the same.
fn two_fills_come_back(what: &str, font: &Font) -> Files {
    let losses = crate::ufo::info_losses(font);
    assert!(!losses.iter().any(|l| l.contains(MASTER_LOSS)), "{what}: {losses:?}");
    let files = crate::ufo::write(font).unwrap();
    two_fills_read(what, &files);
    files
}

fn two_fills_read(what: &str, files: &Files) {
    let (back, warnings) = crate::ufo::read_reporting(files).unwrap();
    assert_eq!(warnings, Vec::<String>::new(), "{what}");
    let fills = |s: &Shape| look(s).map(|(_, a)| a.clone());
    let layers: Vec<Vec<_>> = painted(&back, "A").iter().map(|l| l.shapes.iter().map(fills).collect()).collect();
    assert_eq!(layers, [[Some(palette_fill(0)), Some(palette_fill(1))]], "{what}");
    assert!(back.glyph("A").unwrap().layers[0].info.attrs.full_color, "{what}");
    assert_eq!(crate::ufo::write(&back).unwrap(), *files, "{what}: written again the same");
}

/// Each GLIF has identifiers and a usual spelling of numbers of its own, so the file of a made glyph
/// may not say of a shape what the file of the master layer says.
#[test]
fn copied_identifiers_and_mixed_spellings_keep_the_fills_of_a_master_layer() {
    // A copied contour has the identifiers of the first, which one GLIF holds once.
    let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
    let m = font.masters[0].id.clone();
    let mut shapes = row(100.0, &[0, 1]);
    for s in &mut shapes {
        let Shape::Path(p) = s else { continue };
        p.info.identifier = Some("contour1".into());
        p.nodes[0].info.identifier = Some("point1".into());
    }
    paint_master(&mut font, "A", &m, shapes);
    let files = two_fills_come_back("copied identifiers", &font);
    assert!(String::from_utf8_lossy(&files[&glif_of(&files, "A")]).contains("contour1"));

    // The second contour has the decimal points that the rest of the file does not have.
    let mut files = ufo(PALETTES);
    let square = |x: &str, y: &str| format!("<point x=\"{x}\" y=\"{y}\" type=\"line\"/>");
    let second = [("300.0", "0.0"), ("380.0", "0.0"), ("380.0", "700.0"), ("300.0", "700.0")].map(|(x, y)| square(x, y)).join("\n      ");
    edit(&mut files, "glyphs/A_.glif", "", "    </contour>\n", &format!("    </contour>\n    <contour>\n      {second}\n    </contour>\n"));
    let mut font = crate::ufo::read(&files).unwrap();
    let shapes = font.glyph("A").unwrap().layers[0].shapes.iter().zip([0, 1]).map(|(s, i)| with_paint(s.clone(), &palette_fill(i))).collect();
    paint_master(&mut font, "A", &m, shapes);
    let mut files = two_fills_come_back("mixed spellings", &font);
    assert!(String::from_utf8_lossy(&files[&glif_of(&files, "A")]).contains("x=\"300.0\""), "the file keeps its spelling");

    // A tool that spells the tags of every file its own way.
    for glyph in ["A", "A.color0", "A.color1"] {
        let path = glif_of(&files, glyph);
        let text = String::from_utf8(files[&path].clone()).unwrap().replace(".0\"", "\"").replace("\"/>", "\" />");
        files.insert(path, text.into_bytes());
    }
    two_fills_read("another tool's spelling", &files);
}

type Edit<'a> = &'a dyn Fn(&mut Files);

/// The record of the runs holds only while the list and the outlines are those it was written with.
#[test]
fn a_record_of_fills_that_does_not_fit_leaves_every_drawing_in_a_layer() {
    let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
    let m = font.masters[0].id.clone();
    paint_master(&mut font, "A", &m, row(100.0, &[0, 0, 1]));
    let files = crate::ufo::write(&font).unwrap();
    let (a, run) = (glif_of(&files, "A"), glif_of(&files, "A.color1"));
    let swap = |files: &mut Files| {
        for (from, to) in [("A.color0", "A.swap"), ("A.color1", "A.color0"), ("A.swap", "A.color1")] {
            edit(files, "lib.plist", COLOR_LAYERS, &format!("<string>{from}</string>"), &format!("<string>{to}</string>"));
        }
    };
    let cases: [(&str, usize, Edit<'_>); 6] = [
        ("the outline changed", 2, &|f| edit(f, &a, "", "x=\"100\"", "x=\"90\"")),
        ("the paints in another order", 2, &swap),
        ("a made glyph changed", 2, &|f| edit(f, &run, "", "x=\"300\"", "x=\"290\"")),
        ("a made glyph in use", 2, &|f| {
            f.insert("features.fea".into(), b"feature ss01 {\n    sub A by A.color1;\n} ss01;\n".to_vec());
        }),
        ("a number that does not add up", 2, &|f| edit(f, &a, "fullColorRuns", "<integer>2</integer>", "<integer>3</integer>")),
        ("no list", 0, &|f| edit(f, "lib.plist", "", COLOR_LAYERS, "org.example.colorLayers")),
    ];
    for (what, layers, change) in cases {
        let mut files = files.clone();
        change(&mut files);
        let (back, warnings) = crate::ufo::read_reporting(&files).unwrap();
        assert!(matches!(warnings.as_slice(), [w] if w.contains(RECORD_DROPPED) && w.ends_with(": A")), "{what}: {warnings:?}");
        let master = &back.glyph("A").unwrap().layers[0];
        assert_eq!((master.info.attrs.full_color, master.shapes.len()), (false, 3), "{what}");
        assert_eq!(painted(&back, "A").len(), layers, "{what}");
        let again = crate::ufo::read_reporting(&crate::ufo::write(&back).unwrap()).unwrap().1;
        assert_eq!(again, Vec::<String>::new(), "{what}: the record is gone");
    }

    // A damaged record stays in the file.
    let mut damaged = files.clone();
    edit(&mut damaged, &a, "fullColorRuns", "<integer>2</integer>", "<integer>0</integer>");
    let (back, warnings) = crate::ufo::read_reporting(&damaged).unwrap();
    assert!(matches!(warnings.as_slice(), [w] if w.contains("`fullColorRuns`")), "{warnings:?}");
    assert_eq!((back.glyph("A").unwrap().layers[0].info.attrs.full_color, painted(&back, "A").len()), (false, 2));
    assert!(String::from_utf8_lossy(&crate::ufo::write(&back).unwrap()[&a]).contains("fullColorRuns"));

    // Another tool's fills are the list's to say.
    paint_master(&mut font, "A", &m, row(100.0, &[1, 1, 0]));
    let mut filled = files.clone();
    filled.insert("lib.plist".into(), crate::ufo::write(&font).unwrap()["lib.plist"].clone());
    let (back, warnings) = crate::ufo::read_reporting(&filled).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(painted(&back, "A").iter().map(|l| l.shapes.clone()).collect::<Vec<_>>(), [row(100.0, &[1, 1, 0])]);

    // One fill paints the master layer in place, whatever an older record says.
    paint_master(&mut font, "A", &m, row(100.0, &[1, 1, 1]));
    filled.insert("lib.plist".into(), crate::ufo::write(&font).unwrap()["lib.plist"].clone());
    let (back, warnings) = crate::ufo::read_reporting(&filled).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(painted(&back, "A").iter().map(|l| l.shapes.clone()).collect::<Vec<_>>(), [row(100.0, &[1, 1, 1])]);
    paint_master(&mut font, "A", &m, row(100.0, &[1, 1, 0]));

    // Without a record the paints may be layers that were drawn apart from the master layer.
    let (back, warnings) = crate::ufo::read_reporting(&crate::ufo::write_plain(&font).unwrap()).unwrap();
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!((back.glyph("A").unwrap().layers[0].info.attrs.full_color, painted(&back, "A").len()), (false, 2));
}

/// The list has a paint for each fill, and the record beside it says which paints are one layer. Where
/// another tool changed the paints, each opens as a layer, and no drawing is lost.
#[test]
fn full_colour_layers_of_several_fills_come_back_while_their_record_fits() {
    let mut font = crate::ufo::read(&ufo(PALETTES)).unwrap();
    let m = font.masters[0].id.clone();
    paint_master(&mut font, "B", &m, row(120.0, &[1]));
    let mut mixed = row(140.0, &[1, 0]);
    mixed.insert(1, Shape::Component(Component::new("B", 300.0, 0.0)));
    let layers = [row(100.0, &[0, 0, 1]), row(120.0, &[1]), mixed];
    font.glyph_mut("A").unwrap().layers.extend(layers.iter().enumerate().map(|(k, shapes)| full_color(&m, &format!("L{k}"), shapes.clone())));

    let files = crate::ufo::write(&font).unwrap();
    let plain = crate::ufo::read_plain(&files).unwrap().0;
    assert_eq!(full_color_entry(&plain.glyph("A").unwrap().layers[0]), Some(vec![2, 1, 3]));
    let (back, warnings) = crate::ufo::read_reporting(&files).unwrap();
    assert_eq!((warnings, back.glyphs.len()), (Vec::new(), 3));
    let shapes = |font: &Font| painted(font, "A").iter().map(|l| comparable(&l.shapes)).collect::<Vec<_>>();
    assert_eq!(shapes(&back), layers.iter().map(|l| comparable(l)).collect::<Vec<_>>());
    assert_eq!(crate::ufo::write(&back).unwrap(), files, "written again the same");

    let (a, run) = (glif_of(&files, "A"), glif_of(&files, "A.color1"));
    let swap = |files: &mut Files| {
        for (from, to) in [("A.color0", "A.swap"), ("A.color1", "A.color0"), ("A.swap", "A.color1")] {
            edit(files, "lib.plist", COLOR_LAYERS, &format!("<string>{from}</string>"), &format!("<string>{to}</string>"));
        }
    };
    let cases: [(&str, usize, bool, Edit<'_>); 6] = [
        ("an outline changed", 3, true, &|f| edit(f, &run, "", "x=\"300\"", "x=\"290\"")),
        ("the paints in another order", 4, false, &swap),
        ("two paints with one fill", 4, false, &|f| {
            // Its alpha, which comes first, is 1 too.
            edit(f, "lib.plist", "<string>A.color1</string>", "PaletteIndex", "SwappedIndex");
            edit(f, "lib.plist", "SwappedIndex", "<integer>1</integer>", "<integer>0</integer>");
            edit(f, "lib.plist", "<string>A.color1</string>", "SwappedIndex", "PaletteIndex");
        }),
        ("a made glyph in use", 4, false, &|f| {
            f.insert("features.fea".into(), b"feature ss01 {\n    sub A by A.color1;\n} ss01;\n".to_vec());
        }),
        ("numbers that do not add up", 6, false, &|f| edit(f, &a, "fullColorLayers", "<integer>2</integer>", "<integer>3</integer>")),
        ("numbers past every count", 6, false, &|f| edit(f, &a, "fullColorLayers", "<integer>2</integer>", "<integer>999999999</integer>")),
    ];
    for (what, count, fits, change) in cases {
        let mut files = files.clone();
        change(&mut files);
        let (back, warnings) = crate::ufo::read_reporting(&files).unwrap();
        if fits {
            assert_eq!(warnings, Vec::<String>::new(), "{what}");
        } else {
            assert!(matches!(warnings.as_slice(), [w] if w.contains(LAYERS_DROPPED) && w.ends_with(": A")), "{what}: {warnings:?}");
        }
        let layers = painted(&back, "A");
        assert_eq!(layers.len(), count, "{what}");
        // A made glyph that stays in the font has the shapes its layer names.
        let drawn = |s: &Shape| match s {
            Shape::Component(c) if c.glyph != "B" => back.glyph(&c.glyph).unwrap().layers[0].shapes.len(),
            _ => 1,
        };
        assert_eq!(layers.iter().flat_map(|l| &l.shapes).map(drawn).sum::<usize>(), 7, "{what}");
        let again = crate::ufo::read_reporting(&crate::ufo::write(&back).unwrap()).unwrap().1;
        assert_eq!(again, Vec::<String>::new(), "{what}: written again, the record fits");
    }
}
