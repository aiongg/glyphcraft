//! The print preset of `font.proof` and `font.proofStyles`, on the document a session holds.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_model::{Instance, Layer, PerAxis};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

#[test]
fn styles_list_the_masters_and_static_instances_with_hash_labels_for_unnamed_ones() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let list = Arc::make_mut(&mut font.instances);
        list.push(Instance { name: "Regular".into(), ..Instance::default() });
        list.push(Instance::default());
        Ok(())
    })
    .unwrap();
    let styles = run(&mut s, "font.proofStyles", json!({}))["styles"].as_array().unwrap().clone();
    let masters = styles.iter().filter(|v| v["kind"] == "master").count();
    assert!(masters >= 1);
    assert_eq!(styles.iter().filter(|v| v["default"] == true).count(), 1, "one default style");
    let labels: Vec<&str> = styles.iter().filter(|v| v["kind"] == "instance").map(|v| v["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Regular", "#1"]);
}

#[test]
fn the_print_preset_makes_pdf_pages_and_refuses_what_the_dialog_refuses() {
    let mut s = Session::with_document();
    let r = run(&mut s, "font.proof", json!({"preset": "print", "paper": "a4", "landscape": true, "layout": "glyphWaterfall", "selected": ["A"]}));
    assert_eq!(r["proofs"][0]["format"], "pdf");
    assert!(r["proofs"][0]["pages"].as_u64().unwrap() >= 1);
    for bad in [
        json!({"preset": "print", "pointSize": 2}),
        json!({"preset": "print", "master": "m01", "instance": "Regular"}),
        json!({"preset": "print", "glyphs": "selected"}),
    ] {
        assert!(s.execute("font.proof", &bad).is_err(), "{bad}");
    }
}

#[test]
fn a_waterfall_of_glyphs_without_characters_is_refused_rather_than_showing_the_whole_font() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "A.alt"}));
    let e = s.execute("font.proof", &json!({"preset": "print", "layout": "glyphWaterfall", "glyphs": ["A.alt"]})).unwrap_err().to_string();
    assert!(e.contains("give `text`"), "{e}");
    let r = run(&mut s, "font.proof", json!({"preset": "print", "layout": "glyphWaterfall", "glyphs": ["A.alt"], "text": "A"}));
    assert!(r.get("warnings").is_none(), "{r}");
    // Beside a glyph that has a character, the reply names the one left out.
    let r = run(&mut s, "font.proof", json!({"preset": "print", "layout": "glyphWaterfall", "glyphs": ["A", "A.alt"]}));
    assert!(r["warnings"][0].as_str().unwrap().contains("A.alt"), "{r}");
}

/// The page of `text` that the print preset makes, as pixels: how many are about `[r, g, b]`, and how many are painted.
fn painted(s: &mut Session, text: &str, extra: Value, color: [u8; 3]) -> (usize, usize) {
    let mut p = json!({"preset": "print", "layout": "sampleText", "text": text, "pointSize": 300, "header": false});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    paint(&run(s, "font.proof", p), color)
}

/// How many pixels of the first page of the proof `r` are about `[r, g, b]`, and how many are painted.
fn paint(r: &Value, color: [u8; 3]) -> (usize, usize) {
    let pdf = base64::engine::general_purpose::STANDARD.decode(r["proofs"][0]["dataBase64"].as_str().unwrap()).unwrap();
    let page = glyphcraft_io_pdf::render_pdf_page(&pdf, 0, 0.5, 1 << 22).unwrap().image;
    let solid: Vec<&[u8; 4]> = page.pixels.as_chunks::<4>().0.iter().filter(|p| p[3] > 250).collect();
    let near = |p: &&&[u8; 4]| color.iter().zip(p.iter()).all(|(want, got)| want.abs_diff(*got) < 4);
    (solid.iter().filter(near).count(), solid.len())
}

const GREEN: [u8; 3] = [0x00, 0xAA, 0x55];
const BLACK: [u8; 3] = [0; 3];

/// A document whose A is green and has no black drawing, and whose B has a gradient beside a black one.
fn colored() -> Session {
    let mut s = Session::with_document();
    let square = json!([{"x": 0, "y": 0}, {"x": 500, "y": 0}, {"x": 500, "y": 700}, {"x": 0, "y": 700}]);
    s.edit("setup", |font| {
        for glyph in ["A", "B"] {
            let mut layer = Layer::new("m01", 600.0);
            layer.id = "color".into();
            layer.info.attrs.full_color = true;
            font.glyph_mut(glyph)?.layers.push(layer);
        }
        Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), ..Instance::default() });
        Ok(())
    })
    .unwrap();
    for (glyph, layer) in [("A", "color"), ("B", "m01"), ("B", "color")] {
        run(&mut s, "path.addPath", json!({"glyph": glyph, "layer": layer, "nodes": square}));
    }
    run(&mut s, "attributes.setFillColor", json!({"glyph": "A", "layer": "color", "shapes": [0], "color": "#00AA55"}));
    let stops = json!([{"offset": 0, "color": "#FF0000"}, {"offset": 1, "color": "#0000FF"}]);
    run(&mut s, "attributes.addGradient", json!({"glyph": "B", "layer": "color", "shapes": [0], "stops": stops}));
    s
}

#[test]
fn a_print_in_color_shows_plain_colors_and_gradients_and_a_black_one_neither() {
    let mut s = colored();
    for style in [json!({"color": true}), json!({"color": true, "instance": "Regular"})] {
        let (green, all) = painted(&mut s, "A", style.clone(), GREEN);
        assert!(all > 1000 && green * 10 > all * 9, "{style}: {green} of {all}");
        let (black, all) = painted(&mut s, "B", style.clone(), BLACK);
        assert!(all > 1000 && black == 0, "{style}: {black} of {all}");
    }
    let (black, all) = painted(&mut s, "B", json!({}), BLACK);
    assert!(all > 1000 && black == all, "{black} of {all}");
    assert_eq!(painted(&mut s, "A", json!({"color": false}), GREEN), (0, 0));

    for bad in [
        json!({"document": true, "layout": "palette", "color": true, "black": true}),
        json!({"document": true, "layout": "palette", "format": "html", "color": true}),
        json!({"fonts": ["a.ttf"], "layout": "palette", "color": true}),
    ] {
        assert!(s.execute("font.proof", &bad).unwrap_err().to_string().contains("color"), "{bad}");
    }
}

/// Scale to UPM gives the compiled font other units, and the colored letters stay as large as the black ones.
#[test]
fn a_print_in_color_of_a_scaled_instance_keeps_the_size_of_its_letters() {
    use glyphcraft_engine::model::Param;
    use glyphcraft_engine::model::plist::{Number, Value as PValue};
    let (mut plain, mut scaled) = (colored(), colored());
    scaled
        .edit("scale", |font| {
            let instance = &mut Arc::make_mut(&mut font.instances)[0];
            instance.params.0.push(Param::new("Scale to UPM", PValue::Number(Number::int(2000))));
            Ok(())
        })
        .unwrap();
    // A is filled outlines, B a picture of its gradient.
    for letter in ["A", "B"] {
        let style = || json!({"color": true, "instance": "Regular"});
        let (_, before) = painted(&mut plain, letter, style(), GREEN);
        let (_, after) = painted(&mut scaled, letter, style(), GREEN);
        assert!(before > 1000 && before.abs_diff(after) * 50 < before, "{letter}: {before} pixels, {after} from the scaled font");
    }
}

/// Placed letters have their colors in each style they stand in, and are black without `color`.
#[test]
fn placed_pages_in_color_show_the_colors_of_every_style() {
    let mut s = colored();
    let master = s.font().unwrap().masters[0].id.clone();
    let mut page = |styles: usize, glyph: &str, color: bool, ink: [u8; 3]| {
        // The letter in each style beside the one before, and small once more.
        let line = |nth: usize, size: u32, y: u32| json!({"style": nth, "size": size, "at": [20 + 150 * nth, y], "glyphs": [glyph], "offsets": [0]});
        let lines: Vec<Value> = (0..styles).flat_map(|nth| [line(nth, 200, 200), line(nth, 20, 300)]).collect();
        let placed = json!({"styles": vec![json!({"master": master}); styles], "sheets": [{"lines": lines}]});
        let r = run(&mut s, "font.proof", json!({"document": true, "layout": "placed", "pageSize": [400, 400], "color": color, "placed": placed}));
        paint(&r, ink)
    };
    let (green, all) = page(1, "A", true, GREEN);
    assert!(all > 1000 && green * 10 > all * 9, "{green} of {all}");
    let (both, _) = page(2, "A", true, GREEN);
    assert!(both * 10 > green * 19, "{both} in two styles, {green} in one");
    let (black, all) = page(2, "B", true, BLACK);
    assert!(all > 1000 && black == 0, "{black} of {all}");
    let (black, all) = page(2, "B", false, BLACK);
    assert!(all > 1000 && black * 10 > all * 9, "{black} of {all}");
}

/// A glyph with another form for a range of weights prints with it at a master in that range.
#[test]
fn placed_pages_at_a_master_have_the_form_for_a_range_of_weights() {
    use glyphcraft_model::{Axis, AxisRule, Font, Glyph, GlyphTable, Master, Path, Shape};
    let mut font = Font::new("Ranges");
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    font.masters = Arc::new(vec![master("thin", 100.0), master("black", 900.0)]);
    let mut e = Glyph::new("e");
    for (id, master, x, from) in
        [("thin", "thin", 111.0, None), ("black", "black", 222.0, None), ("r1", "thin", 333.0, Some(600.0)), ("r2", "black", 444.0, Some(600.0))]
    {
        let mut layer = Layer::new(master, 600.0);
        layer.id = id.into();
        layer.shapes.push(Shape::Path(Path::rect(x, 0.0, 50.0, 100.0)));
        layer.info.attrs.axis_rules = font.axes.at(from.map(|min| AxisRule { min: Some(min), max: None }));
        e.layers.push(layer);
    }
    font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e)]);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let mut left = |master: &str| {
        let line = json!({"size": 1000, "at": [0, 1000], "glyphs": ["e"], "offsets": [0]});
        let placed = json!({"styles": [{"master": master}], "sheets": [{"lines": [line]}]});
        let r = run(&mut s, "font.proof", json!({"document": true, "layout": "placed", "pageSize": [1000, 1000], "color": true, "placed": placed}));
        let data = base64::engine::general_purpose::STANDARD.decode(r["proofs"][0]["dataBase64"].as_str().unwrap()).unwrap();
        let pdf = String::from_utf8_lossy(&data).into_owned();
        ["111 0 ", "222 0 ", "333 0 ", "444 0 "].into_iter().filter(|x| pdf.contains(*x)).collect::<Vec<_>>()
    };
    assert_eq!(left("thin"), ["111 0 "]);
    assert_eq!(left("black"), ["444 0 "]);
}

/// A drawing that is left out of the interpolation is not printed at its master, nor in a glyph made of it: what the other
/// drawings give there is, as in an exported style.
#[test]
fn placed_pages_do_not_have_a_drawing_that_is_left_out() {
    use glyphcraft_model::{Axis, Component, Font, Glyph, GlyphTable, Master, Path, Shape};
    let mut font = Font::new("Left out");
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    font.masters = Arc::new(vec![master("thin", 100.0), master("mid", 500.0), master("black", 900.0)]);
    let (mut e, mut accented) = (Glyph::new("e"), Glyph::new("eacute"));
    for (id, x) in [("thin", 111.0), ("mid", 222.0), ("black", 777.0)] {
        let mut layer = Layer::new(id, 600.0);
        layer.shapes.push(Shape::Path(Path::rect(x, 0.0, 50.0, 100.0)));
        e.layers.push(layer);
        let mut layer = Layer::new(id, 600.0);
        layer.shapes.push(Shape::Component(Component::new("e", 0.0, 0.0)));
        accented.layers.push(layer);
    }
    font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(e), Arc::new(accented)]);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let left = |s: &mut Session, glyph: &str| {
        let line = json!({"size": 1000, "at": [0, 1000], "glyphs": [glyph], "offsets": [0]});
        let placed = json!({"styles": [{"master": "black"}], "sheets": [{"lines": [line]}]});
        let r = run(s, "font.proof", json!({"document": true, "layout": "placed", "pageSize": [1000, 1000], "placed": placed}));
        let data = base64::engine::general_purpose::STANDARD.decode(r["proofs"][0]["dataBase64"].as_str().unwrap()).unwrap();
        let pdf = String::from_utf8_lossy(&data).into_owned();
        ["333 0 ", "777 0 "].into_iter().filter(|x| pdf.contains(*x)).collect::<Vec<_>>()
    };
    assert_eq!((left(&mut s, "e"), left(&mut s, "eacute")), (vec!["777 0 "], vec!["777 0 "]));
    run(&mut s, "glyph.setSourceActive", json!({"glyph": "e", "source": "black", "active": false}));
    assert_eq!((left(&mut s, "e"), left(&mut s, "eacute")), (vec!["333 0 "], vec!["333 0 "]));
}

/// Pages that were set elsewhere print with every line where it was given, a glyph without a drawing as
/// a frame; what is not a page is refused.
#[test]
fn placed_pages_keep_their_lines_and_refuse_what_they_cannot_hold() {
    let mut s = Session::with_document();
    let square = json!([{"x": 60, "y": 0}, {"x": 540, "y": 0}, {"x": 540, "y": 700}, {"x": 60, "y": 700}]);
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": square}));
    s.edit("no drawing", |font| {
        font.glyph_mut("B")?.layers.clear();
        Ok(())
    })
    .unwrap();
    let master = s.font().unwrap().masters[0].id.clone();
    let line = json!({"size": 20, "at": [50, 60], "glyphs": ["A", "A", "B"], "offsets": [0, 500, 1000], "raised": [0, 100, 0]});
    let label = json!({"text": "Bold", "size": 7, "at": [50, 30]});
    let ask = |line: &Value, more: Value| {
        let sheets = json!([{"lines": [line], "labels": [label], "boxes": [[40, 40, 30, 20]]}, {}]);
        let placed = json!({"styles": [{"master": master}], "sheets": sheets});
        let mut p = json!({"document": true, "layout": "placed", "pageSize": [200, 200], "placed": placed});
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let r = run(&mut s, "font.proof", ask(&line, json!({})));
    assert_eq!(r["proofs"][0]["pages"], 2);
    let data = r["proofs"][0]["dataBase64"].as_str().unwrap();
    let pdf = String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(data).unwrap()).into_owned();
    // The second A stands 500 units to the right and 100 up. B leaves a frame.
    for there in ["0.02 0 0 0.02 50 140 cm", "0.02 0 0 0.02 60 142 cm", "(Bold)", "40 140 30 20 re", "71 140 "] {
        assert!(pdf.contains(there), "{there}");
    }

    let with = |key: &str, value: Value| {
        let mut line = line.clone();
        line[key] = value;
        line
    };
    for (bad, more) in [
        (with("glyphs", json!(["A", "A", "nobody"])), json!({})),
        (with("offsets", json!([0, 500])), json!({})),
        (with("raised", json!([0])), json!({})),
        (with("size", json!(0.5)), json!({})),
        (with("size", json!(1e9)), json!({})),
        (with("at", json!([50, 1e9])), json!({})),
        (with("at", json!([50])), json!({})),
        (with("style", json!(1)), json!({})),
        (with("style", json!(-1)), json!({})),
        (with("weight", json!(1)), json!({})),
        (line.clone(), json!({"text": "A"})),
        (line.clone(), json!({"document": false})),
        (line.clone(), json!({"format": "svg"})),
        (line.clone(), json!({"pageSize": [200, -1]})),
        (line.clone(), json!({"placed": null})),
        (line.clone(), json!({"placed": {"styles": [], "sheets": []}})),
        (line.clone(), json!({"placed": {"styles": [], "sheets": vec![json!({}); 501]}})),
        (line.clone(), json!({"placed": {"styles": vec![json!({"master": master}); 65], "sheets": [{}]}})),
        (line.clone(), json!({"placed": {"styles": [{"location": [1, 2, 3]}], "sheets": [{}]}})),
        (line.clone(), json!({"placed": {"sheets": [{"boxes": vec![json!([0, 0, 1, 1]); 250_001]}]}})),
    ] {
        let refused = s.execute("font.proof", &ask(&bad, more));
        assert!(refused.is_err(), "{bad}");
    }
}
