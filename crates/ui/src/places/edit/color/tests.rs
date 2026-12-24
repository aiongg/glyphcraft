//! Colors in Edit, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind};
use glyphcraft_engine::color::palette;
use glyphcraft_model::{Font, GradientKind, Layer, PaletteEntry, Shape, ShapeAttrs};
use serde_json::json;

use super::{gaps, rows_of};
use crate::places::testing::{chord, element, go, key, press, started, steps};
use crate::testing::TestApp;

fn at(glyph: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": glyph}));
    t
}

fn font(t: &TestApp) -> &Font {
    t.app.session.font().unwrap()
}

/// The color layers of a letter at both weights.
fn layers<'t>(t: &'t TestApp, glyph: &str) -> [Vec<(&'t Layer, ColorLayerKind)>; 2] {
    let font = font(t);
    [0, 1].map(|m| kinds::color_layers(font.glyph(glyph).unwrap(), &font.masters[m].id))
}

/// The palettes, each color as `#RRGGBBAA`.
fn palettes(t: &TestApp) -> Vec<Vec<String>> {
    palette::read(font(t), None).unwrap().palettes().iter().map(|p| p.iter().map(|c| c.hex()).collect()).collect()
}

/// The layer the canvas draws on, where it is not the black drawing.
fn drawn_on(t: &TestApp, glyph: &str) -> Option<String> {
    let id = t.app.view.layers.layers.get(glyph)?;
    let glyph = font(t).glyph(glyph)?;
    glyph.layers.iter().find(|l| l.id == *id).filter(|l| !l.is_master_layer()).map(|l| l.id.clone())
}

fn choose(t: &mut TestApp, from: &str, what: &str) {
    press(t, from);
    press(t, what);
}

/// The attributes of the first shape of the first color layer at both weights.
fn attrs(t: &TestApp, glyph: &str) -> [ShapeAttrs; 2] {
    layers(t, glyph).map(|l| match &l[0].0.shapes[0] {
        Shape::Path(p) => p.info.attrs.clone(),
        _ => ShapeAttrs::default(),
    })
}

#[test]
fn the_first_color_layer_has_a_color_in_every_weight_and_one_undo_takes_both_back() {
    let mut t = at("n");
    let done = steps(&t);
    press(&mut t, "Add color layer");
    assert_eq!(steps(&t), done + 1);
    let colors = palettes(&t);
    assert_eq!((colors.len(), colors[0].len()), (1, 1));
    assert!(colors[0][0] != "#000000FF" && colors[0][0].ends_with("FF"), "{colors:?}");
    for weight in layers(&t, "n") {
        assert_eq!(weight.iter().map(|(_, k)| *k).collect::<Vec<_>>(), [ColorLayerKind::Palette(PaletteEntry::Index(0))]);
    }
    // The next one can be told from it.
    press(&mut t, "Add color layer");
    assert_eq!(layers(&t, "n")[1][1].1, ColorLayerKind::Palette(PaletteEntry::Index(1)));
    assert_ne!(palettes(&t)[0][0], palettes(&t)[0][1]);
    chord(&mut t, "z");
    chord(&mut t, "z");
    assert_eq!((palettes(&t).len(), layers(&t, "n")[0].len(), layers(&t, "n")[1].len()), (0, 0, 0));
}

#[test]
fn a_color_changes_everywhere_until_a_layer_gets_its_own() {
    let mut t = at("n");
    press(&mut t, "Add color layer");
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    press(&mut t, "Add color layer");
    press(&mut t, "Layer color");
    let field = element(&mut t, "Hex color");
    t.ok("ui.click", json!({"element": field}));
    t.frames(2);
    chord(&mut t, "a");
    let done = steps(&t);
    t.ok("ui.text", json!({"text": "00aa55"}));
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    assert_eq!((palettes(&t), steps(&t)), (vec![vec!["#00AA55FF".to_string()]], done + 1));
    for glyph in ["n", "o"] {
        assert_eq!(rows_of(layers(&t, glyph)[0][0].0), [0], "both are painted in it");
    }
    press(&mut t, "Own color, 2");
    assert_eq!(palettes(&t)[0], ["#00AA55FF", "#00AA55FF"]);
    let rows = |glyph: &str| layers(&t, glyph).map(|l| rows_of(l[0].0));
    assert_eq!((rows("o"), rows("n")), ([vec![1], vec![1]], [vec![0], vec![0]]));
}

#[test]
fn one_draws_on_the_color_layer_and_the_next_letter_ends_it() {
    let mut t = at("n");
    press(&mut t, "Add color layer");
    let layer = layers(&t, "n")[0][0].0.id.clone();
    assert_eq!(drawn_on(&t, "n"), Some(layer.clone()), "one draws on it at once");
    let shapes = |t: &TestApp| {
        let glyph = font(t).glyph("n").unwrap();
        (glyph.layer(&font(t).masters[0].id).unwrap().shapes.clone(), glyph.layers.iter().find(|l| l.id == layer).unwrap().shapes.clone())
    };
    let before = shapes(&t);
    chord(&mut t, "a");
    key(&mut t, "ArrowUp", json!({}));
    t.frames(2);
    let after = shapes(&t);
    assert_eq!(after.0, before.0, "the black drawing stays");
    assert_ne!(after.1, before.1);
    choose(&mut t, "Drawing on", "Black drawing");
    assert_eq!(drawn_on(&t, "n"), None);
    choose(&mut t, "Drawing on", "Color 1");
    assert!(drawn_on(&t, "n").is_some());
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    assert_eq!((drawn_on(&t, "n"), drawn_on(&t, "o")), (None, None));
}

#[test]
fn a_weight_that_lacks_a_color_layer_is_named_and_gets_it() {
    let mut t = at("n");
    press(&mut t, "Add color layer");
    let bold = layers(&t, "n")[1][0].0.id.clone();
    t.ok("engine.execute", json!({"command": "layers.delete", "params": {"glyphs": ["n"], "layers": [bold]}}));
    t.frames(2);
    let missing = |t: &TestApp| gaps(font(t), font(t).glyph("n").unwrap()).iter().map(|g| (g.weight.clone(), g.missing)).collect::<Vec<_>>();
    assert_eq!(missing(&t), [("Bold".to_string(), 1)]);
    let steps = gaps(font(&t), font(&t).glyph("n").unwrap()).remove(0).steps;
    t.ok("engine.execute", json!({"command": "command.batch", "params": {"steps": steps}}));
    assert_eq!((missing(&t).len(), layers(&t, "n")[1].len()), (0, 1));
}

#[test]
fn a_dark_palette_is_added_and_shown_and_colors_go_into_it() {
    let mut t = at("n");
    press(&mut t, "Add color layer");
    let light = palettes(&t)[0][0].clone();
    press(&mut t, "Add dark palette");
    assert_eq!(palettes(&t).len(), 2);
    press(&mut t, "Layer color");
    press(&mut t, "New color");
    assert!(palettes(&t).iter().all(|p| p.len() == 2), "a color has a place in every palette");
    press(&mut t, "Remove palette");
    assert_eq!((palettes(&t).len(), palettes(&t)[0][0].clone()), (1, light));
}

#[test]
fn a_shape_of_a_full_color_layer_gets_a_gradient_in_every_weight_and_a_color_back() {
    let mut t = at("n");
    press(&mut t, "Add full color");
    assert!(layers(&t, "n").iter().all(|l| l.iter().map(|(_, k)| *k).eq([ColorLayerKind::FullColor])));
    chord(&mut t, "a");
    t.frames(2);
    let done = steps(&t);
    choose(&mut t, "Kind of fill", "Linear");
    assert_eq!(steps(&t), done + 1);
    for attrs in attrs(&t, "n") {
        assert!(attrs.gradient.is_some_and(|g| matches!(g.kind, GradientKind::Linear { .. }) && g.stops.len() == 2));
    }
    choose(&mut t, "Kind of fill", "Round");
    assert!(attrs(&t, "n")[1].gradient.as_ref().is_some_and(|g| matches!(g.kind, GradientKind::Radial { .. })));
    choose(&mut t, "Kind of fill", "Solid");
    for attrs in attrs(&t, "n") {
        assert!(attrs.gradient.is_none() && attrs.fill_color.is_some());
    }
}
