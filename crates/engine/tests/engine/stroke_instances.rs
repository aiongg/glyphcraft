//! Strokes in static instances (P12.compile.1): what is exported, and colour layers.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::stroke::layer_outline;
use glyphcraft_engine::compile::color::variable::interpolate_color_layers;
use glyphcraft_engine::interp::instance::{InterpOptions, instance_font};
use glyphcraft_engine::model::{Dimension, Font, PaletteEntry, Shape};
use glyphcraft_geom::Shape as _;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Masters at 100 and 300 with a line in `A` stroked 20 and 80 wide, and an instance `Mid` at 200.
fn session() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": [100]}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": [300]}));
    run(&mut s, "font.instance.add", json!({"styleName": "Mid", "axes": {"wght": 200}}));
    let ids: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for (id, width) in ids.iter().zip([20, 80]) {
        run(&mut s, "path.addPath", json!({"glyph": "A", "layer": id, "closed": false, "nodes": [{"x": 0, "y": 0}, {"x": 100, "y": 0}]}));
        run(&mut s, "path.setStroke", json!({"glyph": "A", "layer": id, "shapes": [0], "width": width}));
    }
    s
}

fn mid(font: &Font) -> usize {
    font.instances.iter().position(|i| i.name == "Mid").unwrap()
}

fn stroke_width(shapes: &[Shape]) -> Option<Dimension> {
    let Some(Shape::Path(p)) = shapes.first() else { panic!("no path") };
    p.info.attrs.stroke_width.clone()
}

#[test]
fn the_instances_outline_is_as_wide_as_the_interpolated_stroke() {
    let s = session();
    let font = s.font().unwrap();
    let out = instance_font(font, mid(font), &InterpOptions::default()).unwrap();
    let layer = &out.glyph("A").unwrap().layers[0];
    assert_eq!(stroke_width(&layer.shapes), Some(Dimension::Number(50.0)));
    let outline = layer_outline(&out, layer).unwrap();
    let bounds = outline.iter().map(|p| p.bounding_box()).reduce(|a, b| a.union(b)).unwrap();
    assert!((bounds.y0 + 25.0).abs() < 1e-6 && (bounds.y1 - 25.0).abs() < 1e-6, "{bounds:?}");
}

#[test]
fn colour_layers_interpolate_their_stroke_widths() {
    let mut s = session();
    s.edit("color layers", |font| {
        let mut glyph = font.glyph_mut("A")?;
        let masters: Vec<_> = glyph.layers.clone();
        for (k, master) in masters.into_iter().enumerate() {
            let mut colour = master;
            colour.id = format!("color{k}");
            colour.info.attrs.color_palette = Some(PaletteEntry::Index(0));
            glyph.layers.push(colour);
        }
        Ok(())
    })
    .unwrap();
    let font = s.font().unwrap();
    let (index, options) = (mid(font), InterpOptions::default());
    let mut out = instance_font(font, index, &options).unwrap();
    let mut warnings = Vec::new();
    interpolate_color_layers(font, index, &options, &mut out, &mut warnings).unwrap();
    let glyph = out.glyph("A").unwrap();
    let colour = glyph.layers.iter().find(|l| l.info.attrs.color_palette.is_some()).unwrap();
    assert_eq!(stroke_width(&colour.shapes), Some(Dimension::Number(50.0)), "{warnings:?}");
}

/// An SVG layer cannot be interpolated: a style at a master has that master's, one between the masters the first master's.
#[test]
fn an_instance_at_a_master_takes_the_svg_layer_of_that_master() {
    let mut s = session();
    run(&mut s, "font.instance.add", json!({"styleName": "Heavy", "axes": {"wght": 300}}));
    s.edit("svg layers", |font| {
        let mut glyph = font.glyph_mut("A")?;
        for (k, mut layer) in glyph.layers.clone().into_iter().enumerate() {
            layer.id = format!("svg{k}");
            layer.info.attrs.svg = true;
            glyph.layers.push(layer);
        }
        Ok(())
    })
    .unwrap();
    let font = s.font().unwrap();
    let options = InterpOptions::default();
    for (style, expected) in [("Mid", "svg0"), ("Heavy", "svg1")] {
        let index = font.instances.iter().position(|i| i.name == style).unwrap();
        let mut out = instance_font(font, index, &options).unwrap();
        interpolate_color_layers(font, index, &options, &mut out, &mut Vec::new()).unwrap();
        let found: Vec<&str> = out.glyph("A").unwrap().layers.iter().filter(|l| l.info.attrs.svg).map(|l| l.id.as_str()).collect();
        assert_eq!(found, [expected], "{style}");
    }
}
