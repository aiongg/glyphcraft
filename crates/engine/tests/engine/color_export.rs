//! `color.describeExport`: the colour tables an export writes, per instance, from the same plan
//! the compiler reads.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::plist::Value as PlistValue;
use glyphcraft_model::{Glyph, Instance, Layer, PaletteEntry, Path, Shape};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Two palettes of two colours; `heart` has palette layers on rows 1 and 0, `plain` none; the
/// instance `Regular` exports, `NoColr` has Export COLR Table off.
fn color_font() -> Session {
    let mut s = Session::with_document();
    for c in ["#FF0000", "#00FF00"] {
        run(&mut s, "colorPalette.addColor", json!({"color": c}));
    }
    run(&mut s, "colorPalette.addPalette", json!({}));
    s.edit("glyphs", |font| {
        let master = font.masters[0].id.clone();
        let mut heart = Glyph::new("heart");
        heart.layers.push(Layer::new(master.as_str(), 500.0));
        for (id, row) in [("back", 1), ("front", 0)] {
            let mut l = Layer::new(master.as_str(), 500.0);
            l.id = id.into();
            l.info.attrs.color_palette = Some(PaletteEntry::Index(row));
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 400.0, 400.0)));
            heart.layers.push(l);
        }
        font.glyphs.push(heart);
        let mut plain = Glyph::new("plain");
        let mut l = Layer::new(master.as_str(), 500.0);
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 300.0, 300.0)));
        plain.layers.push(l);
        font.glyphs.push(plain);
        let instances = Arc::make_mut(&mut font.instances);
        instances.push(Instance { name: "Regular".into(), exports: true, ..Instance::default() });
        let mut off = Instance { name: "NoColr".into(), exports: true, ..Instance::default() };
        off.params.set("Export COLR Table", PlistValue::Bool(false));
        instances.push(off);
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn color_describe_export_reports_the_tables_layers_and_switches_of_each_instance() {
    let mut s = color_font();
    let out = run(&mut s, "color.describeExport", json!({}));
    let exports = out["exports"].as_array().unwrap();
    assert_eq!(exports.len(), 2, "{out}");

    let regular = &exports[0];
    assert_eq!(regular["instance"], json!("Regular"));
    assert_eq!(regular["tables"], json!(["COLR", "CPAL"]));
    assert_eq!(regular["colr"]["version"], json!(0));
    // Only the glyph with colour layers, its layers bottom first.
    assert_eq!(regular["colr"]["glyphs"], json!([{"glyph": "heart", "layers": ["back", "front"]}]));
    assert_eq!(
        regular["cpal"],
        json!({"palettes": 2, "colors": 2, "version": 0, "types": [0, 0], "labels": [null, null], "colorLabels": 0}),
        "list-form palettes: CPAL version 0"
    );
    assert_eq!(regular["switches"]["exportColrTable"], json!(true));
    assert_eq!(regular["sbix"], Value::Null);
    assert_eq!(regular["refused"], json!(false));

    // The instance's own parameter switches the table off.
    let off = &exports[1];
    assert_eq!(off["instance"], json!("NoColr"));
    assert_eq!(off["tables"], json!([]));
    assert_eq!(off["switches"]["exportColrTable"], json!(false));

    // One instance by name or index, a master, and the CBDT option.
    let one = run(&mut s, "color.describeExport", json!({"instance": 1}));
    assert_eq!(one["exports"].as_array().unwrap().len(), 1);
    assert_eq!(one["exports"][0]["instance"], json!("NoColr"));
    let master_id = s.font().unwrap().masters[0].id.clone();
    let m = run(&mut s, "color.describeExport", json!({"master": master_id, "cbdt": true}));
    assert_eq!(m["exports"][0]["master"], json!(master_id));
    assert_eq!(m["exports"][0]["instance"], Value::Null);
    assert_eq!(m["exports"][0]["switches"]["cbdt"], json!(true));

    // Unknown targets are refused; the query changes nothing either way.
    assert!(s.execute("color.describeExport", &json!({"instance": "Bold"})).is_err());
    assert!(s.execute("color.describeExport", &json!({"instance": 0, "master": master_id})).is_err());
}

/// `A` with an iColor 64 layer whose image is `A 64.png`; nothing reads the image before a build.
fn icolor_font() -> Session {
    let mut s = Session::with_document();
    s.edit("icolor layer", |font| {
        let mut a = font.glyph_mut("A")?;
        let mut l = Layer::new("m01", 600.0);
        l.id = "x1".into();
        a.layers.push(l);
        Ok(())
    })
    .unwrap();
    run(&mut s, "layer.convertToIColor", json!({"glyph": "A", "layer": "x1", "size": 64}));
    run(&mut s, "layer.setIColorImage", json!({"glyph": "A", "layer": "x1", "path": "A 64.png"}));
    s
}

/// Text Preview's font is built anew once an image it embeds changed on disk, without an edit of the document.
#[test]
fn a_drawn_font_follows_the_image_files_it_embeds() {
    use glyphcraft_engine::imagery::{Rgba8, to_png};
    use glyphcraft_engine::preview_font::drawn_font;
    use glyphcraft_engine::preview_shapers::PreviewPlace;

    let dir = glyphcraft_testkit::temp_dir("drawn-font-images");
    let image = |pixel: fn(usize) -> [u8; 4]| to_png(&Rgba8 { width: 64, height: 64, pixels: (0..64 * 64).flat_map(pixel).collect() }).unwrap();
    std::fs::write(dir.join("A 64.png"), image(|_| [255, 0, 0, 255])).unwrap();
    let mut s = icolor_font();
    // A document never saved takes a relative path from the working directory.
    run(&mut s, "layer.setIColorImage", json!({"glyph": "A", "layer": "x1", "path": dir.join("A 64.png")}));
    run(&mut s, "file.saveAs", json!({"path": dir.join("Icon.glyphcraft")}));
    let place = PreviewPlace::Master("m01".into());
    let red = drawn_font(&mut s, &place).unwrap().unwrap();
    let again = drawn_font(&mut s, &place).unwrap().unwrap();
    assert!(Arc::ptr_eq(&red, &again), "built once while nothing changes");
    let revision = s.active().unwrap().revision;
    std::fs::write(dir.join("A 64.png"), image(|i| [(i % 251) as u8, (i % 13) as u8, 0, 255])).unwrap();
    let changed = drawn_font(&mut s, &place).unwrap().unwrap();
    assert_eq!(s.active().unwrap().revision, revision);
    assert_ne!(red.bytes, changed.bytes);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `color.export.cbdtNotInReference`: the export option `cbdt` adds CBDT and CBLC to what
/// `font.compile` builds, and only when it is given.
#[test]
fn font_compile_plan_writes_cbdt_and_cblc_only_with_the_cbdt_option() {
    let mut s = icolor_font();
    let tables = |s: &mut Session, p: Value| -> Vec<String> {
        let out = run(s, "font.compilePlan", p);
        out["outputs"][0]["tables"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()).collect()
    };
    let plain = tables(&mut s, json!({"sections": ["outputs", "tables"]}));
    assert!(!plain.iter().any(|t| t == "CBDT" || t == "CBLC"), "{plain:?}");
    let with = tables(&mut s, json!({"sections": ["outputs", "tables"], "cbdt": true}));
    assert!(with.iter().any(|t| t == "CBDT") && with.iter().any(|t| t == "CBLC"), "{with:?}");
    assert!(s.execute("font.compilePlan", &json!({"cbdt": "yes"})).is_err(), "cbdt is true or false");
}

/// The report covers what a plain export builds: nothing when every static instance is switched off, and a static
/// instance is found by its name beside a variable font setting of that name.
#[test]
fn color_describe_export_covers_the_instances_an_export_builds() {
    let mut s = color_font();
    s.edit("setting", |font| {
        let setting = Instance { name: "Regular".into(), kind: Some("variable".into()), ..Instance::default() };
        Arc::make_mut(&mut font.instances).insert(0, setting);
        Ok(())
    })
    .unwrap();
    let named = run(&mut s, "color.describeExport", json!({"instance": "Regular"}));
    assert_eq!(named["exports"][0]["tables"], json!(["COLR", "CPAL"]), "{named}");

    s.edit("off", |font| {
        for instance in Arc::make_mut(&mut font.instances).iter_mut() {
            instance.exports = false;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(run(&mut s, "color.describeExport", json!({}))["exports"], json!([]));
    let e = s.execute("font.compile", &json!({"formats": ["ttf"]})).unwrap_err().to_string();
    assert!(e.contains("no instance of the font exports"), "{e}");
}

/// A Filter parameter changes the color layers as it changes the letter itself, each color on its own.
#[test]
fn a_filter_parameter_reaches_the_color_layers_of_the_exported_font() {
    use skrifa::raw::TableProvider;
    let mut s = color_font();
    s.edit("full", |font| {
        let master = font.masters[0].id.clone();
        let mut heart = font.glyph_mut("heart")?;
        heart.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 400.0, 400.0)));
        let mut red = heart.layers[0].clone();
        red.id = "full".into();
        red.info.attrs.full_color = true;
        let mut other = Path::rect(100.0, 0.0, 300.0, 400.0);
        other.info.attrs.fill_color = Some(glyphcraft_model::Color::Rgba([0.0, 0.0, 1.0, 1.0]));
        red.shapes.push(Shape::Path(other));
        drop(heart);
        let mut full = Glyph::new("full");
        full.layers = vec![Layer::new(master.as_str(), 500.0), red];
        font.glyphs.push(full);
        Ok(())
    })
    .unwrap();
    // The left edges of full.color0, full.color1, heart, heart.color0 and heart.color1. A target for the left side counts for
    // the colored drawing as a whole.
    for (filter, wanted) in [
        ("Transformations;OffsetX:200;", [200, 300, 200, 200, 200]),
        ("Transformations;LSB:50;", [50, 150, 50, 50, 50]),
        ("OffsetCurve;20;20;0;0.5;", [-20, 80, -20, -20, -20]),
    ] {
        s.edit("filter", |font| {
            Arc::make_mut(&mut font.instances)[0].params.set("Filter", PlistValue::String(filter.into()));
            Ok(())
        })
        .unwrap();
        let out = run(&mut s, "file.exportStatic", json!({"instances": ["Regular"], "format": "ttf"}));
        let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap();
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).unwrap();
        let font = skrifa::raw::FontRef::new(&bytes).unwrap();
        let (loca, glyf, post) = (font.loca(None).unwrap(), font.glyf().unwrap(), font.post().unwrap());
        let mut drawn = Vec::new();
        for gid in 0..font.maxp().unwrap().num_glyphs() {
            let name = post.glyph_name(gid.into()).unwrap_or_default().to_string();
            if (name.starts_with("heart") || name.starts_with("full"))
                && let Some(g) = loca.get_glyf(u32::from(gid).into(), &glyf).unwrap()
            {
                drawn.push((name, g.x_min()));
            }
        }
        drawn.sort();
        let names = ["full.color0", "full.color1", "heart", "heart.color0", "heart.color1"].map(String::from);
        assert_eq!(drawn, names.into_iter().zip(wanted).collect::<Vec<_>>(), "{filter} {out}");
        // The blue shape is still blue, not in the color of the text.
        let layers = font.colr().unwrap().layer_records().unwrap().unwrap();
        let blue = layers.iter().find(|l| post.glyph_name(l.glyph_id()) == Some("full.color1")).unwrap();
        assert_ne!(blue.palette_index(), 0xFFFF, "{filter}");
    }
}

/// A component on a color drawing has a color of its own, which every file format keeps and the font shows: an accented
/// letter is a letter in one color with an accent in another.
#[test]
fn the_color_of_a_component_is_saved_and_exported() {
    use glyphcraft_model::{Color, Component};
    use skrifa::raw::TableProvider;

    let mut s = Session::with_document();
    s.edit("glyphs", |font| {
        let master = font.masters[0].id.clone();
        let glyph = |name: &str, shapes: Vec<Shape>| {
            let mut glyph = Glyph::new(name);
            let mut layer = Layer::new(master.as_str(), 500.0);
            layer.shapes = shapes;
            glyph.layers.push(layer);
            glyph
        };
        let part = |name: &str| Shape::Component(Component::new(name, 0.0, 0.0));
        font.glyphs.push(glyph("body", vec![Shape::Path(Path::rect(0.0, 0.0, 400.0, 400.0))]));
        font.glyphs.push(glyph("dot", vec![Shape::Path(Path::rect(100.0, 500.0, 200.0, 600.0))]));
        let mut both = glyph("both", vec![part("body"), part("dot")]);
        let mut color = both.layers[0].clone();
        color.id = "color".into();
        color.info.attrs.full_color = true;
        both.layers.push(color);
        font.glyphs.push(both);
        Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), exports: true, ..Instance::default() });
        Ok(())
    })
    .unwrap();
    for (at, color) in ["#FF0000", "#0000FF"].into_iter().enumerate() {
        run(&mut s, "colorPalette.addColor", json!({"color": color}));
        run(&mut s, "attributes.setFillColor", json!({"glyph": "both", "layer": "color", "shapes": [at], "color": {"palette": at}}));
    }
    let wanted = [0, 1].map(|index| Color::Palette { index, alpha: 1.0 });
    let dir = glyphcraft_testkit::temp_dir("color-of-a-component");
    for file in ["Color.glyphcraft", "Color.glyphs", "Color.ufo"] {
        let path = dir.join(file);
        run(&mut s, "file.saveAs", json!({"path": path}));
        let mut back = Session::new();
        run(&mut back, "file.open", json!({"path": path}));
        let glyph = back.font().unwrap().glyph("both").unwrap().clone();
        // A UFO has one color drawing for each color.
        let drawings = glyph.layers.iter().filter(|l| l.info.attrs.full_color);
        let colors = drawings.flat_map(|l| &l.shapes).map(|shape| match shape {
            Shape::Component(c) => c.info.attrs.fill_color,
            Shape::Path(p) => p.info.attrs.fill_color,
            _ => None,
        });
        assert_eq!(colors.collect::<Vec<_>>(), wanted.map(Some), "{file}");
    }
    std::fs::remove_dir_all(&dir).unwrap();

    let out = run(&mut s, "file.exportStatic", json!({"instances": ["Regular"], "format": "ttf"}));
    let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap();
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).unwrap();
    let font = skrifa::raw::FontRef::new(&bytes).unwrap();
    let layers = font.colr().unwrap().layer_records().unwrap().unwrap();
    let palette = font.cpal().unwrap().color_records_array().unwrap().unwrap();
    let shown = layers.iter().map(|l| palette[usize::from(l.palette_index())]).map(|c| (c.red(), c.green(), c.blue()));
    assert_eq!(shown.collect::<Vec<_>>(), [(255, 0, 0), (0, 0, 255)], "{out}");
}

/// `A` with a color drawing in red, `accent` without one, and `Aacute` built of the two, its `A` moved and scaled.
/// Nothing is stored in `Aacute`.
fn composite_font() -> Session {
    use glyphcraft_model::{Component, Transform};

    let mut s = Session::with_document();
    run(&mut s, "colorPalette.addColor", json!({"color": "#FF0000"}));
    run(&mut s, "colorPalette.addColor", json!({"color": "#0000FF"}));
    s.edit("glyphs", |font| {
        let master = font.masters[0].id.clone();
        let glyph = |name: &str, shapes: Vec<Shape>| {
            let mut glyph = Glyph::new(name);
            let mut layer = Layer::new(master.as_str(), 500.0);
            layer.shapes = shapes;
            glyph.layers.push(layer);
            glyph
        };
        let mut a = glyph("body", vec![Shape::Path(Path::rect(0.0, 0.0, 400.0, 400.0))]);
        let mut red = a.layers[0].clone();
        red.id = "red".into();
        red.info.attrs.color_palette = Some(PaletteEntry::Index(0));
        a.layers.push(red);
        font.glyphs.push(a);
        font.glyphs.push(glyph("accent", vec![Shape::Path(Path::rect(100.0, 500.0, 200.0, 600.0))]));
        let mut body = Component::new("body", 0.0, 0.0);
        body.transform = Transform::Matrix([0.5, 0.0, 0.0, 0.5, 30.0, 20.0]);
        font.glyphs.push(glyph("both", vec![Shape::Component(body), Shape::Component(Component::new("accent", 0.0, 0.0))]));
        Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), exports: true, ..Instance::default() });
        Ok(())
    })
    .unwrap();
    s
}

fn exported(s: &mut Session) -> Vec<u8> {
    let out = run(s, "file.exportStatic", json!({"instances": ["Regular"], "format": "ttf"}));
    let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap();
    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).unwrap()
}

/// A composite without a color drawing shows its component's colors in the font: by the layers of version 0 while every
/// drawing is flat color, and by a reference to the component's glyph once the font is version 1.
#[test]
fn a_composite_is_exported_in_the_colors_of_its_components() {
    use skrifa::raw::TableProvider;

    let mut s = composite_font();
    let bytes = exported(&mut s);
    let font = skrifa::raw::FontRef::new(&bytes).unwrap();
    let colr = font.colr().unwrap();
    assert_eq!(colr.version(), 0);
    // `body` and `both`, each with its red part; `both` also with its accent in the text color.
    let shown: Vec<u16> = colr.layer_records().unwrap().unwrap().iter().map(|l| l.palette_index()).collect();
    assert_eq!(shown, [0, 0, 0xFFFF]);

    // A gradient anywhere makes the font version 1.
    let master = s.font().unwrap().masters[0].id.clone();
    run(&mut s, "layer.convertToColor", json!({"glyph": "accent", "layer": master, "add": true}));
    let layer = s.font().unwrap().glyph("accent").unwrap().layers[1].id.clone();
    run(&mut s, "attributes.addGradient", json!({"glyph": "accent", "layer": layer}));
    let bytes = exported(&mut s);
    let font = skrifa::raw::FontRef::new(&bytes).unwrap();
    let colr = font.colr().unwrap();
    assert_eq!(colr.version(), 1);
    assert_eq!(colr.base_glyph_list().unwrap().unwrap().num_base_glyph_paint_records(), 3);
}

/// A color of its own in the composite changes the composite and nothing else.
#[test]
fn an_own_color_in_a_composite_changes_only_the_composite() {
    use glyphcraft_model::Color;

    let mut s = composite_font();
    let before = s.font().unwrap().glyph("body").unwrap().clone();
    let master = s.font().unwrap().masters[0].id.clone();
    run(&mut s, "layer.convertToColor", json!({"glyph": "both", "layer": master, "add": true}));
    let layer = s.font().unwrap().glyph("both").unwrap().layers[1].id.clone();
    run(&mut s, "attributes.setFillColor", json!({"glyph": "both", "layer": layer, "shapes": [0], "color": {"palette": 1}}));
    let font = s.font().unwrap();
    assert_eq!(*font.glyph("body").unwrap(), before);
    let fills: Vec<_> = font.glyph("both").unwrap().layers[1]
        .shapes
        .iter()
        .map(|shape| match shape {
            Shape::Component(c) => c.info.attrs.fill_color,
            _ => None,
        })
        .collect();
    // The accent, which shows no color of its own glyph, starts in the text color.
    assert_eq!(fills, [1, 0xFFFF].map(|index| Some(Color::Palette { index, alpha: 1.0 })));
}

/// The colors of a composite are worked out, so saving and opening writes nothing into it.
#[test]
fn saving_and_opening_adds_nothing_to_a_composite() {
    let mut s = composite_font();
    let dir = glyphcraft_testkit::temp_dir("composite-adds-nothing");
    for file in ["Color.glyphs", "Color.ufo"] {
        let path = dir.join(file);
        run(&mut s, "file.saveAs", json!({"path": path}));
        let mut back = Session::new();
        run(&mut back, "file.open", json!({"path": path}));
        let layers = &back.font().unwrap().glyph("both").unwrap().layers;
        assert_eq!(layers.len(), 1, "{file}");
        assert!(!layers[0].info.attrs.full_color, "{file}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A gradient on a component, and the flat color under it, come back from a designspace. A drawing of two colors can
/// come back as two layers, so the component is found by its gradient.
#[test]
fn a_gradient_on_a_component_is_kept_in_a_designspace() {
    let mut s = composite_font();
    // The letter's colors as *Layers › + › Color* makes them.
    s.edit("no palette layer", |font| {
        font.glyphs.get_mut("body").unwrap().layers.truncate(1);
        Ok(())
    })
    .unwrap();
    let master = s.font().unwrap().masters[0].id.clone();
    run(&mut s, "layer.convertToColor", json!({"glyph": "body", "layer": master, "add": true}));
    let layer = s.font().unwrap().glyph("body").unwrap().layers[1].id.clone();
    run(&mut s, "attributes.setFillColor", json!({"glyph": "body", "layer": layer, "color": {"palette": 0}}));
    let master = s.font().unwrap().masters[0].id.clone();
    run(&mut s, "layer.convertToColor", json!({"glyph": "both", "layer": master, "add": true}));
    let layer = s.font().unwrap().glyph("both").unwrap().layers[1].id.clone();
    run(&mut s, "attributes.setFillColor", json!({"glyph": "both", "layer": layer, "shapes": [1], "color": {"palette": 1}}));
    run(&mut s, "attributes.addGradient", json!({"glyph": "both", "layer": layer, "shapes": [1]}));
    let accent = |s: &Session| {
        let glyph = s.font().unwrap().glyph("both").unwrap();
        let drawn = glyph.layers.iter().filter(|l| l.info.attrs.full_color).flat_map(|l| &l.shapes);
        drawn
            .filter_map(|shape| match shape {
                Shape::Component(c) if c.info.attrs.gradient.is_some() => Some((c.info.attrs.fill_color, c.info.attrs.gradient.clone())),
                _ => None,
            })
            .next()
            .unwrap()
    };
    let dir = glyphcraft_testkit::temp_dir("gradient-on-a-component");
    let path = dir.join("Color.designspace");
    run(&mut s, "file.saveAs", json!({"path": path}));
    let mut back = Session::new();
    run(&mut back, "file.open", json!({"path": path}));
    assert_eq!(accent(&back), accent(&s));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn each_color_format_writes_its_tables() {
    use skrifa::raw::{FontRef, TableProvider as _, types::Tag};
    let mut s = color_font();
    let tables = |s: &mut Session, params: Value| {
        let out = run(s, "file.exportStatic", params);
        let data = out["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap();
        let data = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).unwrap();
        let font = FontRef::new(&data).unwrap();
        [b"COLR", b"SVG ", b"CPAL"].map(|tag| font.data_for_tag(Tag::new(tag)).is_some())
    };
    for (format, expected) in
        [("auto", [true, false, true]), ("colr", [true, false, true]), ("svg", [false, true, false]), ("both", [true, true, true])]
    {
        assert_eq!(tables(&mut s, json!({"instances": ["Regular"], "colorFormat": format, "svgPalette": 1})), expected, "{format}");
    }
    assert_eq!(tables(&mut s, json!({"instances": ["Regular"], "color": false, "colorFormat": "both"})), [false, false, false]);
}
