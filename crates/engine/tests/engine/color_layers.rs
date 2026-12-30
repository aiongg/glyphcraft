//! Colour layer commands (M11.3): converting a layer to each colour kind, palette index, iColor
//! size and image, svg image, the list query, and colour layers following the master's width.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Layer, Node, NodeKind, PaletteEntry, Path, Shape, Transform};
use glyphcraft_testkit::snapshot;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn fails(s: &mut Session, id: &str, p: Value, mentions: &str) {
    let before = snapshot(s);
    let e = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} should fail"));
    assert!(e.to_string().contains(mentions), "{id} {p}: `{e}` should mention `{mentions}`");
    assert_eq!(snapshot(s), before, "{id} {p}: a refused command changes nothing");
}

/// The active font, for comparing before and after an undo.
fn font(s: &Session) -> Value {
    serde_json::to_value(s.font().unwrap()).unwrap()
}

/// The path an unsaved document stores for `relative`: absolute, taken from the working directory.
fn absolute(relative: &str) -> String {
    std::path::absolute(relative).unwrap().to_str().unwrap().to_string()
}

fn layer(s: &Session, glyph: &str, id: &str) -> Layer {
    s.font().unwrap().glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap().clone()
}

/// `A` and `E` (600 wide in master `m01`) each get a plain extra layer `x1` and `x2`, 480 wide.
/// `E`'s master layer holds two one-node paths at (50, -100) and (550, 700), the corners of the
/// box an iColor image is placed in.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        for name in ["A", "E"] {
            let mut g = font.glyph_mut(name)?;
            for id in ["x1", "x2"] {
                let mut l = Layer::new("m01", 480.0);
                l.id = id.to_string();
                g.layers.push(l);
            }
        }
        let mut e = font.glyph_mut("E")?;
        let master = e.layer_mut("m01").unwrap();
        master.shapes.push(Shape::Path(Path::new(false, vec![Node::new(50.0, -100.0, NodeKind::Line)])));
        master.shapes.push(Shape::Path(Path::new(false, vec![Node::new(550.0, 700.0, NodeKind::Line)])));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn layer_convert_commands_set_one_kind_and_take_the_master_width() {
    let mut s = session();
    let r = run(&mut s, "layer.convertToColorPalette", json!({"glyph": "A", "layer": "x1"}));
    assert_eq!((r["kind"].as_str(), r["index"].as_u64()), (Some("palette"), Some(0)));
    let l = layer(&s, "A", "x1");
    assert_eq!(l.info.attrs.color_palette, Some(PaletteEntry::Index(0)));
    assert_eq!(l.width, 600.0, "a color layer takes its master layer's width");

    // Each conversion replaces the kind before it: one colour attribute at a time.
    let r = run(&mut s, "layer.convertToColor", json!({"glyph": "A", "layer": "x1"}));
    assert_eq!(r["kind"].as_str(), Some("fullColor"));
    let a = layer(&s, "A", "x1").info.attrs.clone();
    assert!(a.full_color && a.color_palette.is_none() && a.sbix_size.is_none() && !a.svg);

    let r = run(&mut s, "layer.convertToIColor", json!({"glyph": "A", "layer": "x1"}));
    assert_eq!(r["size"].as_u64(), Some(128), "a new iColor layer is 128 pixels per em");
    let a = layer(&s, "A", "x1").info.attrs.clone();
    assert!(!a.full_color && a.sbix_size == Some(128));

    let r = run(&mut s, "layer.convertToSvg", json!({"glyph": "A", "layer": "x1"}));
    assert_eq!(r["kind"].as_str(), Some("svg"));
    let a = layer(&s, "A", "x1").info.attrs.clone();
    assert!(a.svg && a.sbix_size.is_none());

    run(&mut s, "layer.convertToColorPalette", json!({"glyph": "A", "layer": "x1", "index": "*"}));
    let a = layer(&s, "A", "x1").info.attrs.clone();
    assert!(!a.svg && a.color_palette == Some(PaletteEntry::Foreground));

    // Converting to the same kind without a parameter keeps the layer as it is.
    run(&mut s, "layer.convertToIColor", json!({"glyph": "A", "layer": "x2", "size": 64}));
    let r = run(&mut s, "layer.convertToIColor", json!({"glyph": "A", "layer": "x2"}));
    assert_eq!(r["size"].as_u64(), Some(64));

    // Undo takes back one conversion at a time.
    let before = font(&s);
    run(&mut s, "layer.convertToColor", json!({"glyph": "E", "layer": "x1"}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before);
}

#[test]
fn layer_set_color_palette_index_takes_a_row_or_the_text_colour_on_palette_layers_only() {
    let mut s = session();
    run(&mut s, "layer.convertToColorPalette", json!({"glyph": "A", "layer": "x1", "index": 1}));
    let r = run(&mut s, "layer.setColorPaletteIndex", json!({"glyph": "A", "layer": "x1", "index": 3}));
    assert_eq!((r["label"].as_str(), r["index"].as_u64()), (Some("Color 3"), Some(3)));
    run(&mut s, "layer.setColorPaletteIndex", json!({"glyph": "A", "layer": "x1", "index": "*"}));
    assert_eq!(layer(&s, "A", "x1").info.attrs.color_palette, Some(PaletteEntry::Foreground));

    fails(&mut s, "layer.setColorPaletteIndex", json!({"glyph": "A", "layer": "x1", "index": -1}), "index");
    fails(&mut s, "layer.setColorPaletteIndex", json!({"glyph": "A", "layer": "x1", "index": 65534}), "index");
    fails(&mut s, "layer.setColorPaletteIndex", json!({"glyph": "A", "layer": "x1", "index": "red"}), "index");
    fails(&mut s, "layer.setColorPaletteIndex", json!({"glyph": "A", "layer": "x1"}), "index");
    fails(&mut s, "layer.setColorPaletteIndex", json!({"glyph": "A", "layer": "x2", "index": 0}), "Color Palette layer");
}

#[test]
fn layer_set_icolor_image_places_the_bitmap_at_the_master_bounds_and_layer_set_icolor_size_rescales_it() {
    let mut s = session();
    run(&mut s, "layer.convertToIColor", json!({"glyph": "E", "layer": "x1", "size": 64}));
    let r = run(&mut s, "layer.setIColorImage", json!({"glyph": "E", "layer": "x1", "path": "Images/E 64.png"}));
    // The document is unsaved: a relative path is stored absolute, as Add Image stores it.
    let stored = absolute("Images/E 64.png");
    assert_eq!(r["image"].as_str(), Some(stored.as_str()));
    let image = layer(&s, "E", "x1").info.image.clone().unwrap();
    assert_eq!(image.path.as_deref(), Some(stored.as_str()));
    // Bottom left of the master's path bounds, 1000 / 64 units per pixel.
    assert_eq!(image.transform, Transform::Decomposed { pos: (50.0, -100.0), scale: (15.625, 15.625), angle: 0.0, slant: (0.0, 0.0) });

    let r = run(&mut s, "layer.setIColorSize", json!({"glyph": "E", "layer": "x1", "size": 128}));
    assert_eq!(r["label"].as_str(), Some("iColor 128"));
    let image = layer(&s, "E", "x1").info.image.clone().unwrap();
    assert_eq!(
        image.transform,
        Transform::Decomposed { pos: (50.0, -100.0), scale: (7.8125, 7.8125), angle: 0.0, slant: (0.0, 0.0) },
        "twice the pixels per em draws the image half as large"
    );

    // A master layer without paths places the image at the origin.
    run(&mut s, "layer.convertToIColor", json!({"glyph": "A", "layer": "x1", "size": 100}));
    run(&mut s, "layer.setIColorImage", json!({"glyph": "A", "layer": "x1", "path": "a.JPG"}));
    let image = layer(&s, "A", "x1").info.image.clone().unwrap();
    assert_eq!(image.transform, Transform::Decomposed { pos: (0.0, 0.0), scale: (10.0, 10.0), angle: 0.0, slant: (0.0, 0.0) });

    fails(&mut s, "layer.setIColorImage", json!({"glyph": "E", "layer": "x1", "path": "E.svg"}), "path");
    fails(&mut s, "layer.setIColorImage", json!({"glyph": "E", "layer": "x1", "path": ""}), "path");
    fails(&mut s, "layer.setIColorImage", json!({"glyph": "E", "layer": "x1", "path": "a\u{7}.png"}), "path");
    fails(&mut s, "layer.setIColorImage", json!({"glyph": "E", "layer": "x2", "path": "E.png"}), "iColor layer");
    fails(&mut s, "layer.setIColorSize", json!({"glyph": "E", "layer": "x2", "size": 32}), "iColor layer");
    fails(&mut s, "layer.setIColorSize", json!({"glyph": "E", "layer": "x1", "size": 5000}), "size");
}

#[test]
fn layer_set_icolor_size_refuses_to_scale_the_image_beyond_the_coordinate_limit() {
    let mut s = session();
    run(&mut s, "layer.convertToIColor", json!({"glyph": "E", "layer": "x1", "size": 4096}));
    run(&mut s, "layer.setIColorImage", json!({"glyph": "E", "layer": "x1", "path": "E.png"}));
    s.edit("huge", |font| {
        let mut g = font.glyph_mut("E")?;
        let l = g.layers.iter_mut().find(|l| l.id == "x1").unwrap();
        l.info.image.as_mut().unwrap().transform =
            Transform::Decomposed { pos: (0.0, 0.0), scale: (500_000.0, 500_000.0), angle: 0.0, slant: (0.0, 0.0) };
        Ok(())
    })
    .unwrap();
    // From 4096 to 1 pixel per em multiplies the scale by 4096.
    fails(&mut s, "layer.setIColorSize", json!({"glyph": "E", "layer": "x1", "size": 1}), "beyond");
    // Twice the scale reaches the limit and is taken.
    run(&mut s, "layer.setIColorSize", json!({"glyph": "E", "layer": "x1", "size": 2048}));
    let image = layer(&s, "E", "x1").info.image.clone().unwrap();
    assert_eq!(image.transform, Transform::Decomposed { pos: (0.0, 0.0), scale: (1_000_000.0, 1_000_000.0), angle: 0.0, slant: (0.0, 0.0) });
}

#[test]
fn layer_set_svg_image_references_the_file_at_the_origin() {
    let mut s = session();
    run(&mut s, "layer.convertToSvg", json!({"glyph": "A", "layer": "x1"}));
    let r = run(&mut s, "layer.setSvgImage", json!({"glyph": "A", "layer": "x1", "path": "Images/F.svg"}));
    let stored = absolute("Images/F.svg");
    assert_eq!((r["kind"].as_str(), r["image"].as_str()), (Some("svg"), Some(stored.as_str())));
    let image = layer(&s, "A", "x1").info.image.clone().unwrap();
    assert_eq!(image.path.as_deref(), Some(stored.as_str()));
    assert!(image.transform.is_identity());
    fails(&mut s, "layer.setSvgImage", json!({"glyph": "A", "layer": "x1", "path": "F.png"}), "path");
    fails(&mut s, "layer.setSvgImage", json!({"glyph": "A", "layer": "x2", "path": "F.svg"}), "svg layer");
}

#[test]
fn color_layers_follow_the_master_width_in_the_same_undo_step() {
    let mut s = session();
    run(&mut s, "layer.convertToIColor", json!({"glyph": "A", "layer": "x1"}));
    run(&mut s, "layer.convertToColorPalette", json!({"glyph": "A", "layer": "x2"}));
    run(&mut s, "layer.convertToSvg", json!({"glyph": "E", "layer": "x1"}));
    let before = font(&s);

    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A", "E"], "value": 720}));
    assert_eq!((layer(&s, "A", "x1").width, layer(&s, "A", "x2").width), (720.0, 720.0));
    assert_eq!(layer(&s, "E", "x1").width, 720.0);
    assert_eq!(layer(&s, "E", "x2").width, 480.0, "a layer that is not a color layer keeps its own width");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before, "one undo step takes back the master and its color layers");
}

fn left_edge(s: &Session, glyph: &str, id: &str) -> f64 {
    let Shape::Path(p) = &layer(s, glyph, id).shapes[0] else { panic!("a path") };
    p.nodes.iter().map(|n| n.x).fold(f64::INFINITY, f64::min)
}

/// `A` with one path at x = 50 in its master layer and its color layer `x1`, which is `width` wide.
fn drawn_in_color(width: f64) -> Session {
    let mut s = session();
    run(&mut s, "layer.convertToColorPalette", json!({"glyph": "A", "layer": "x1"}));
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("A")?;
        for (id, to) in [("m01", 600.0), ("x1", width)] {
            let l = g.layers.iter_mut().find(|l| l.id == id).unwrap();
            l.width = to;
            l.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 550.0, 500.0)));
        }
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn spacing_changed_with_a_color_layer_active_is_the_masters() {
    let mut s = drawn_in_color(600.0);
    let before = font(&s);
    let both = |s: &Session| [("m01"), ("x1")].map(|id| (layer(s, "A", id).width, left_edge(s, "A", id)));

    run(&mut s, "spacing.setWidth", json!({"glyphs": ["A"], "layer": "x1", "value": 700}));
    assert_eq!(both(&s), [(700.0, 50.0); 2]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before);

    run(&mut s, "spacing.setLeftSidebearing", json!({"glyphs": ["A"], "layer": "x1", "value": 70}));
    assert_eq!(both(&s), [(620.0, 70.0); 2]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before);

    run(&mut s, "spacing.shiftOutlineRight", json!({"glyphs": ["A"], "layer": "x1", "amount": 5}));
    assert_eq!(both(&s), [(600.0, 55.0); 2]);
}

#[test]
fn a_color_layer_of_another_width_keeps_it_through_saving_and_opening() {
    let mut s = drawn_in_color(500.0);
    let dir = std::env::temp_dir().join(format!("glyphcraft-color-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Color.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": path.to_str().unwrap()}));
    let mut back = Session::new();
    run(&mut back, "file.open", json!({"path": path.to_str().unwrap()}));
    assert_eq!((layer(&back, "A", "m01").width, layer(&back, "A", "x1").width), (600.0, 500.0));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn converting_an_icolor_layer_to_another_size_rescales_its_image() {
    let mut s = session();
    run(&mut s, "layer.convertToIColor", json!({"glyph": "E", "layer": "x1", "size": 64}));
    run(&mut s, "layer.setIColorImage", json!({"glyph": "E", "layer": "x1", "path": "Images/E 64.png"}));
    let scale = |s: &Session| layer(s, "E", "x1").info.image.clone().unwrap().transform;
    let at = |k: f64| Transform::Decomposed { pos: (50.0, -100.0), scale: (k, k), angle: 0.0, slant: (0.0, 0.0) };
    assert_eq!(scale(&s), at(15.625));
    run(&mut s, "layer.convertToIColor", json!({"glyph": "E", "layer": "x1", "size": 128}));
    assert_eq!(scale(&s), at(7.8125), "1000 / 128 units per pixel, as layer.setIColorSize gives");
    run(&mut s, "layer.convertToIColor", json!({"glyph": "E", "layer": "x1"}));
    assert_eq!(scale(&s), at(7.8125), "the size is kept without `size`");
}

#[test]
fn a_full_color_layer_is_added_as_a_copy_and_leaves_the_layer_it_copies() {
    let mut s = session();
    let before = font(&s);
    let r = run(&mut s, "layer.convertToColor", json!({"glyph": "E", "layer": "m01", "add": true}));
    let new = layer(&s, "E", r["layer"].as_str().unwrap());
    assert_eq!((r["kind"].as_str(), new.info.attrs.full_color, new.master.as_str(), new.width), (Some("fullColor"), true, "m01", 600.0));
    assert_eq!(new.shapes.len(), 2);
    assert!(layer(&s, "E", "m01").info.attrs.is_empty());
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before);
    fails(&mut s, "layer.convertToColor", json!({"glyph": "E", "layer": "m01"}), "master layer");
}

#[test]
fn a_picture_layer_is_added_with_its_file_and_without_outlines() {
    let mut s = session();
    let before = font(&s);
    for (command, file, more) in
        [("layer.convertToIColor", "Images/E 64.png", json!({"size": 64})), ("layer.convertToSvg", "Images/E.svg", json!({}))]
    {
        let mut params = json!({"glyph": "E", "layer": "m01", "add": true, "path": file});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let r = run(&mut s, command, params);
        assert_eq!(r["image"], absolute(file).as_str());
        let new = layer(&s, "E", r["layer"].as_str().unwrap());
        assert_eq!((new.master.as_str(), new.width, new.shapes.len()), ("m01", 600.0, 0));
        // Placed as the command that sets the file of a layer places it.
        run(&mut s, command, json!({"glyph": "E", "layer": "x1"}));
        if command == "layer.convertToIColor" {
            run(&mut s, "layer.setIColorSize", json!({"glyph": "E", "layer": "x1", "size": 64}));
            run(&mut s, "layer.setIColorImage", json!({"glyph": "E", "layer": "x1", "path": file}));
        } else {
            run(&mut s, "layer.setSvgImage", json!({"glyph": "E", "layer": "x1", "path": file}));
        }
        assert_eq!(new.info.image, layer(&s, "E", "x1").info.image);
        while font(&s) != before {
            run(&mut s, "edit.undo", json!({}));
        }
    }
    fails(&mut s, "layer.convertToSvg", json!({"glyph": "E", "layer": "m01", "add": true, "path": "E.png"}), ".svg");
}

/// With `fit` a file reaches from the baseline to the ascender: an SVG file by its scale, a picture by its pixels to the em.
#[test]
fn a_fitted_file_is_as_high_as_the_ascender() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-fit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (svg, png) = (dir.join("a.svg"), dir.join("a.png"));
    std::fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20"><rect width="10" height="20"/></svg>"#).unwrap();
    let pixels = glyphcraft_imagery::Rgba8 { width: 32, height: 64, pixels: vec![255; 32 * 64 * 4] };
    std::fs::write(&png, glyphcraft_imagery::to_png(&pixels).unwrap()).unwrap();

    let mut s = session();
    let top = s.font().unwrap().metric_pos(&s.font().unwrap().masters[0], "ascender", 800.0);
    let near = |a: f64, b: f64, by: f64| assert!((a - b).abs() <= by, "{a} against {b}");
    let info = |s: &mut Session, id: &str| run(s, "image.getInfo", json!({"glyph": "E", "layer": id}))["image"].clone();
    let add = |s: &mut Session, command: &str, file: &std::path::Path| {
        let r = run(s, command, json!({"glyph": "E", "layer": "m01", "add": true, "path": file.to_string_lossy(), "fit": true}));
        r["layer"].as_str().unwrap().to_string()
    };
    let drawing = add(&mut s, "layer.convertToSvg", &svg);
    let image = info(&mut s, &drawing);
    assert_eq!((image["x"].as_f64(), image["y"].as_f64()), (Some(0.0), Some(0.0)));
    near(image["height"].as_f64().unwrap(), top, 0.001);
    near(image["width"].as_f64().unwrap(), top / 2.0, 0.001);
    run(&mut s, "image.setTransform", json!({"glyph": "E", "layer": drawing, "width": 100, "height": 200}));
    near(info(&mut s, &drawing)["height"].as_f64().unwrap(), 200.0, 0.001);

    let picture = add(&mut s, "layer.convertToIColor", &png);
    let size = (1000.0 * 64.0 / top).round() as u16;
    assert_eq!(layer(&s, "E", &picture).info.attrs.sbix_size.map(f64::from), Some(f64::from(size)));
    let image = info(&mut s, &picture);
    assert_eq!((image["x"].as_f64(), image["y"].as_f64()), (Some(0.0), Some(0.0)));
    // The size is a whole number of pixels to the em.
    near(image["height"].as_f64().unwrap(), top, top / f64::from(size));
    let _ = std::fs::remove_dir_all(dir);
}

/// Colors Only gives the letter one color and its marks the other. A component of a letter with marks in it comes apart in the
/// color drawing, where it stands, and stays whole in the normal drawing.
#[test]
fn colors_only_paints_the_letter_and_its_marks_apart() {
    use glyphcraft_engine::model::{Color, Component, Glyph};

    let mut s = session();
    let part = |name: &str, x: f64, y: f64| Shape::Component(Component::new(name, x, y));
    let path = |x: f64, y: f64| Shape::Path(Path::rect(x, y, x + 100.0, y + 100.0));
    s.edit("glyphs", |font| {
        let built = [
            ("e", vec![path(0.0, 0.0)]),
            ("u", vec![path(10.0, 0.0)]),
            ("n", vec![path(20.0, 0.0), path(200.0, 0.0)]),
            ("idotless", vec![path(30.0, 0.0)]),
            ("acutecomb", vec![path(0.0, 600.0)]),
            ("circumflexcomb", vec![path(0.0, 500.0)]),
            ("dieresiscomb", vec![path(0.0, 600.0), path(150.0, 600.0)]),
            ("dotaccentcomb", vec![path(0.0, 550.0)]),
            ("acute", vec![path(0.0, 610.0)]),
            ("eacute", vec![part("e", 0.0, 0.0), part("acutecomb", 7.0, 0.0)]),
            ("udieresis", vec![part("u", 0.0, 0.0), part("dieresiscomb", 8.0, 0.0)]),
            ("ecircumflex", vec![part("e", 0.0, 0.0), part("circumflexcomb", 9.0, 5.0)]),
            ("ecircumflexacute", vec![part("ecircumflex", 3.0, 0.0), part("acutecomb", 11.0, 90.0)]),
            ("i", vec![part("idotless", 0.0, 0.0), part("dotaccentcomb", 12.0, 0.0)]),
            ("eacute.old", vec![part("e", 0.0, 0.0), part("acute", 13.0, 0.0)]),
            ("udieresis.plain", vec![path(0.0, 0.0), path(0.0, 600.0)]),
        ];
        font.glyphs.retain(|glyph| !built.iter().any(|(name, _)| glyph.name == *name));
        for (name, shapes) in built {
            let mut glyph = Glyph::new(name);
            let mut layer = Layer::new("m01", 500.0);
            layer.shapes = shapes;
            glyph.layers.push(layer);
            font.glyphs.push(glyph);
        }
        Ok(())
    })
    .unwrap();
    for color in ["#FF0000", "#0000FF", "#00FF00"] {
        run(&mut s, "colorPalette.addColor", json!({"color": color}));
    }
    let drawing = run(&mut s, "layer.convertToColor", json!({"glyph": "eacute", "layer": "m01", "add": true}))["layer"].clone();
    let [half, copied] = [0, 1].map(|at| {
        run(&mut s, "attributes.setFillColor", json!({"glyph": "eacute", "layer": drawing, "shapes": [at], "color": {"palette": at}}));
        run(&mut s, "edit.copy", json!({"glyph": "eacute", "layer": drawing}))["json"].clone()
    });

    let targets = ["udieresis", "n", "ecircumflexacute", "i", "eacute.old", "udieresis.plain", "dieresiscomb"];
    let before = font(&s);
    run(&mut s, "edit.pasteColorDrawing", json!({"json": copied, "glyphs": targets, "colorsOnly": true}));
    // Of each shape: the glyph of a component and its place, and the palette row.
    let shown = |s: &Session, glyph: &str| -> Vec<(String, f64, f64, u16)> {
        let glyph = s.font().unwrap().glyph(glyph).unwrap();
        let layer = glyph.layers.iter().find(|l| l.info.attrs.full_color).unwrap();
        let row = |color: Option<Color>| if let Some(Color::Palette { index, .. }) = color { index } else { panic!("{}: {color:?}", glyph.name) };
        let shapes = layer.shapes.iter().map(|shape| match shape {
            Shape::Component(c) => (c.glyph.clone(), c.affine().as_coeffs()[4], c.affine().as_coeffs()[5], row(c.info.attrs.fill_color)),
            Shape::Path(p) => (String::new(), p.nodes[0].x, p.nodes[0].y, row(p.info.attrs.fill_color)),
            other => panic!("{other:?}"),
        });
        shapes.collect()
    };
    let at = |name: &str, x: f64, y: f64, row: u16| (name.to_owned(), x, y, row);
    let rows = |s: &Session, glyph: &str| shown(s, glyph).into_iter().map(|shape| shape.3).collect::<Vec<_>>();
    // Where the normal drawing has a component.
    let stands = |glyph: &str, shape: usize| match &layer(&s, glyph, "m01").shapes[shape] {
        Shape::Component(c) => (c.affine().as_coeffs()[4], c.affine().as_coeffs()[5]),
        other => panic!("{other:?}"),
    };
    let ((ux, uy), (dx, dy)) = (stands("udieresis", 0), stands("udieresis", 1));
    assert_eq!(shown(&s, "udieresis"), [at("u", ux, uy, 0), at("dieresiscomb", dx, dy, 1)]);
    let ((x, y), (ex, ey), (cx, cy)) = (stands("ecircumflexacute", 0), stands("ecircumflex", 0), stands("ecircumflex", 1));
    let (ax, ay) = stands("ecircumflexacute", 1);
    let stacked = [at("e", x + ex, y + ey, 0), at("circumflexcomb", x + cx, y + cy, 1), at("acutecomb", ax, ay, 1)];
    assert_eq!(shown(&s, "ecircumflexacute"), stacked);
    assert_eq!(layer(&s, "ecircumflexacute", "m01").shapes.len(), 2, "the normal drawing");
    for (glyph, wanted) in [("n", [0, 0]), ("i", [0, 1]), ("eacute.old", [0, 1]), ("udieresis.plain", [0, 0]), ("dieresiscomb", [1, 1])] {
        assert_eq!(rows(&s, glyph), wanted, "{glyph}");
    }
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), before, "one step");

    // An unpainted accent leaves the accents of the others alone.
    run(&mut s, "edit.pasteColorDrawing", json!({"json": half, "glyphs": ["udieresis"], "colorsOnly": true}));
    let glyph = s.font().unwrap().glyph("udieresis").unwrap();
    let drawn = glyph.layers.iter().find(|l| l.info.attrs.full_color).unwrap();
    let painted = drawn.shapes.iter().map(|shape| matches!(shape, Shape::Component(c) if c.info.attrs.fill_color.is_some()));
    assert_eq!(painted.collect::<Vec<_>>(), [true, false]);
    run(&mut s, "edit.undo", json!({}));

    // Two colors in the letter itself.
    let drawing = run(&mut s, "layer.convertToColor", json!({"glyph": "n", "layer": "m01", "add": true}))["layer"].clone();
    for (at, color) in [(0, 0), (1, 2)] {
        run(&mut s, "attributes.setFillColor", json!({"glyph": "n", "layer": drawing, "shapes": [at], "color": {"palette": color}}));
    }
    let copied = run(&mut s, "edit.copy", json!({"glyph": "n", "layer": drawing}))["json"].clone();
    let params = json!({"json": copied, "glyphs": ["udieresis"], "colorsOnly": true});
    fails(&mut s, "edit.pasteColorDrawing", params, "several colors");
}
