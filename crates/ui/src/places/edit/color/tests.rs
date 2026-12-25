//! Colors in Edit, driven the way a person does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::path::PathBuf;
use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use egui::{Color32, Event, Modifiers, PointerButton, vec2};
use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind};
use glyphcraft_engine::color::palette;
use glyphcraft_model::plist::openstep::parse_value;
use glyphcraft_model::{Font, GradientKind, Layer, PaletteEntry, Shape, ShapeAttrs};
use serde_json::json;

use super::paint::{Art, Setting};
use super::{gaps, rows_of};
use crate::app::APP;
use crate::canvas::color::swatch::of_shape;
use crate::places::shared::weights;
use crate::places::testing::{choose, chord, element, enter, found, go, key, press, rect, reveal, started, steps};
use crate::testing::TestApp;

fn at(glyph: &str) -> TestApp {
    let mut t = started();
    go(&mut t, json!({"place": "edit", "glyph": glyph}));
    t
}

/// As [`at`], in a window high enough for the whole of Properties.
fn at_tall(glyph: &str) -> TestApp {
    let mut t = at(glyph);
    t.frames.screen(vec2(1440.0, 2400.0));
    t.frames(6);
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
    let id = t.app.view.tab().layers.get(glyph)?;
    let glyph = font(t).glyph(glyph)?;
    glyph.layers.iter().find(|l| l.id == *id).filter(|l| !l.is_master_layer()).map(|l| l.id.clone())
}

/// Adds a color layer with the row `what` of the menu at the bottom of Layers.
fn add(t: &mut TestApp, what: &str) {
    choose(t, "Add Color Layer", what);
}

/// Selects the row of Layers that is called `name`, or presses the control with just that name.
fn on(t: &mut TestApp, name: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let id = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name).unwrap_or_else(|| panic!("no `{name}` in {all}"))["id"].clone();
    reveal(t, &id);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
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
    add(&mut t, "Add Color Layer");
    assert_eq!(steps(&t), done + 1);
    let colors = palettes(&t);
    assert_eq!((colors.len(), colors[0].len()), (1, 1));
    assert!(colors[0][0] != "#000000FF" && colors[0][0].ends_with("FF"), "{colors:?}");
    for weight in layers(&t, "n") {
        assert_eq!(weight.iter().map(|(_, k)| *k).collect::<Vec<_>>(), [ColorLayerKind::Palette(PaletteEntry::Index(0))]);
    }
    // The next one can be told from it.
    add(&mut t, "Add Color Layer");
    assert_eq!(layers(&t, "n")[1][1].1, ColorLayerKind::Palette(PaletteEntry::Index(1)));
    assert_ne!(palettes(&t)[0][0], palettes(&t)[0][1]);
    chord(&mut t, "z");
    chord(&mut t, "z");
    assert_eq!((palettes(&t).len(), layers(&t, "n")[0].len(), layers(&t, "n")[1].len()), (0, 0, 0));
}

#[test]
fn a_color_changes_everywhere_until_a_layer_gets_its_own() {
    let mut t = at("n");
    add(&mut t, "Add Color Layer");
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    add(&mut t, "Add Color Layer");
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
    assert!(found(&mut t, "Hex color").is_none(), "Enter closes the colors");
    press(&mut t, "Layer color");
    press(&mut t, "Own color, 2");
    assert_eq!(palettes(&t)[0], ["#00AA55FF", "#00AA55FF"]);
    let rows = |glyph: &str| layers(&t, glyph).map(|l| rows_of(l[0].0));
    assert_eq!((rows("o"), rows("n")), ([vec![1], vec![1]], [vec![0], vec![0]]));
}

#[test]
fn one_draws_on_the_color_layer_and_the_next_letter_ends_it() {
    let mut t = at("n");
    add(&mut t, "Add Color Layer");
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
    add(&mut t, "Add Color Layer");
    let bold = layers(&t, "n")[1][0].0.id.clone();
    t.ok("engine.execute", json!({"command": "layers.delete", "params": {"glyphs": ["n"], "layers": [bold]}}));
    t.frames(2);
    let missing = |t: &TestApp| gaps(font(t), font(t).glyph("n").unwrap()).iter().map(|g| (g.weight.clone(), g.missing)).collect::<Vec<_>>();
    assert_eq!(missing(&t), [("Bold".to_string(), 1)]);
    on(&mut t, "Color 1");
    press(&mut t, "Bold: +1");
    assert_eq!((missing(&t).len(), layers(&t, "n")[1].len()), (0, 1));
}

/// Opens the menu of the panel Palettes, whose dots stand over its trash can, and picks `what`.
fn palettes_menu(t: &mut TestApp, what: &str) {
    let trash = rect(t, "Delete Color").center();
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let away = |e: &serde_json::Value| (e["rect"][0].as_f64().unwrap() - f64::from(trash.x)).abs();
    let dots = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Panel Menu");
    let dots = dots.min_by(|a, b| away(a).total_cmp(&away(b))).unwrap();
    t.ok("ui.click", json!({"element": dots["id"]}));
    t.frames(4);
    press(t, what);
}

/// What the font says about its palettes: name, light, dark.
fn stated(t: &TestApp) -> Vec<(Option<String>, bool, bool)> {
    let stored = palette::stored(font(t), None).unwrap().unwrap();
    palette::palette_info(stored).into_iter().map(|p| (p.name, p.light, p.dark)).collect()
}

/// The panel Palettes makes, names and changes palettes of the font, whether or not the held letter has a color.
#[test]
fn the_panel_palettes_adds_colors_and_a_dark_palette_with_colors_of_its_own() {
    let mut t = at("n");
    t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.palettes"}}));
    t.frames(4);
    // Without a palette there is nothing to choose, only the way to the first one.
    assert!(found(&mut t, "Any").is_none() && found(&mut t, "Edit Color").is_none());
    press(&mut t, "New Palette");
    assert!(found(&mut t, "New Palette").is_none() && found(&mut t, "Any").is_some());
    on(&mut t, "Add Color");
    let light = palettes(&t)[0].clone();
    assert!(palettes(&t).len() == 1 && light.len() == 2 && light[0] != light[1], "{light:?}");

    // The copy shows at once: what follows goes into it.
    press(&mut t, "Duplicate Palette");
    assert_eq!(palettes(&t), [light.clone(), light.clone()]);
    press(&mut t, "Dark");
    assert_eq!(stated(&t), [(None, false, false), (None, false, true)]);
    let done = steps(&t);
    press(&mut t, "Edit Color");
    enter(&mut t, "Hex color", "00aa55");
    assert_eq!((palettes(&t), steps(&t)), (vec![light.clone(), vec!["#00AA55FF".into(), light[1].clone()]], done + 1));

    palettes_menu(&mut t, "Rename Palette");
    // The field has the keyboard.
    chord(&mut t, "a");
    t.ok("ui.text", json!({"text": "Night"}));
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    assert_eq!(stated(&t)[1], (Some("Night".into()), false, true));

    // The swatch selected its row.
    press(&mut t, "Delete Color");
    assert_eq!(palettes(&t), [[light[1].clone()], [light[1].clone()]]);
    palettes_menu(&mut t, "Delete Palette");
    assert_eq!(palettes(&t), [[light[1].clone()]]);
    palettes_menu(&mut t, "Generate Dark Palette");
    assert_eq!(stated(&t)[1], (Some("Dark".into()), false, true));
}

#[test]
fn a_new_color_has_a_place_in_every_palette() {
    let mut t = at("n");
    add(&mut t, "Add Color Layer");
    t.ok("engine.execute", json!({"command": "color.generateDarkPalette", "params": {}}));
    t.frames(2);
    press(&mut t, "Layer color");
    press(&mut t, "New color");
    assert!(palettes(&t).len() == 2 && palettes(&t).iter().all(|p| p.len() == 2));
}

#[test]
fn a_shape_of_a_full_color_layer_gets_a_gradient_in_every_weight_and_a_color_back() {
    let mut t = at_tall("n");
    add(&mut t, "Add Full-Color Layer");
    assert!(layers(&t, "n").iter().all(|l| l.iter().map(|(_, k)| *k).eq([ColorLayerKind::FullColor])));
    chord(&mut t, "a");
    t.frames(2);
    let done = steps(&t);
    choose(&mut t, "Kind of fill", "Linear");
    assert_eq!(steps(&t), done + 1);
    for attrs in attrs(&t, "n") {
        let gradient = attrs.gradient.unwrap();
        assert!(matches!(gradient.kind, GradientKind::Linear { .. }));
        let colors: Vec<_> = gradient.stops.iter().map(|s| of_shape(&s.color, |_| None).unwrap()).collect();
        assert!(matches!(colors[..], [a, b] if a != b && a.a == 255 && b.a == 255), "both ends show: {colors:?}");
    }
    choose(&mut t, "Kind of fill", "Radial");
    assert!(attrs(&t, "n")[1].gradient.as_ref().is_some_and(|g| matches!(g.kind, GradientKind::Radial { .. })));
    choose(&mut t, "Kind of fill", "Solid");
    for attrs in attrs(&t, "n") {
        assert!(attrs.gradient.is_none() && attrs.fill_color.is_some());
    }
}

/// The file windows that open from now on are answered with `answers`.
fn answering(t: &mut TestApp, answers: Vec<Picked>) {
    t.app.host = Arc::new(Host::builder(APP).files(Arc::new(ScriptedFiles::answering(answers))).build());
}

#[test]
fn a_file_layer_comes_with_its_file_and_other_layers_stay_alike_without_it() {
    let mut t = at("n");
    add(&mut t, "Add Color Layer");
    let file = PathBuf::from("/glyphcraft-test/n.svg");
    answering(&mut t, vec![Picked::Cancelled, Picked::Paths(vec![file.clone()])]);
    let done = steps(&t);
    add(&mut t, "Add SVG Layer…");
    assert_eq!((steps(&t), layers(&t, "n")[0].len()), (done, 1), "a closed file window adds nothing");
    add(&mut t, "Add SVG Layer…");
    t.frames(4);
    assert_eq!(steps(&t), done + 1);
    for weight in layers(&t, "n") {
        assert_eq!(weight.iter().map(|(_, k)| *k).collect::<Vec<_>>(), [ColorLayerKind::Palette(PaletteEntry::Index(0)), ColorLayerKind::Svg]);
        assert_eq!(weight[1].0.info.image.as_ref().unwrap().path.as_deref(), file.to_str());
    }
    assert_eq!(drawn_on(&t, "n"), Some(layers(&t, "n")[0][1].0.id.clone()));
    // A weight without the file still has its drawn layers in step.
    let bold = layers(&t, "n")[1][1].0.id.clone();
    t.ok("engine.execute", json!({"command": "layers.delete", "params": {"glyphs": ["n"], "layers": [bold]}}));
    t.frames(2);
    choose(&mut t, "Drawing on", "Color 1");
    on(&mut t, "Color 1");
    press(&mut t, "Delete Layer");
    assert_eq!(layers(&t, "n").map(|l| l.iter().map(|(_, k)| *k).collect::<Vec<_>>()), [vec![ColorLayerKind::Svg], vec![]]);
}

/// The file of a color layer goes into the font it was chosen for, also from behind another one, and not into another font
/// once that one was closed.
#[test]
fn a_file_layer_goes_into_the_font_that_asked() {
    for closed in [false, true] {
        let mut t = at("n");
        let files = Arc::new(ScriptedFiles::held());
        t.app.host = Arc::new(Host::builder(APP).files(files.clone()).build());
        add(&mut t, "Add SVG Layer…");
        assert_eq!(files.open(), 1);
        let asked = t.app.session.active().unwrap().id;
        t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
        if closed {
            t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
            t.ok("engine.execute", json!({"command": "file.close", "params": {"discard": true}}));
        }
        t.frames(3);
        files.answer(Picked::Paths(vec![PathBuf::from("/glyphcraft-test/n.svg")])).unwrap();
        t.frames(4);
        if closed {
            assert_eq!(steps(&t), 0);
            assert!(t.app.status.contains("was closed meanwhile"), "{}", t.app.status);
        } else {
            assert_eq!(t.app.session.active().unwrap().id, asked);
            assert!(layers(&t, "n").iter().all(|weight| matches!(weight[..], [(_, ColorLayerKind::Svg)])));
        }
    }
}

/// Artwork from a drawing program shows in the window Import Outlines as a part of the letter that is open in Edit, whatever
/// its file is called, and goes on the weight shown. In Proof no letter is open, and the file becomes a glyph of its own.
#[test]
fn artwork_goes_into_the_open_letter() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-artwork-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let art = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 500 700"><rect x="0" y="0" width="90" height="700"/></svg>"#;
    let files = ["K-logo.svg", "o.svg"].map(|name| dir.join(name));
    for file in &files {
        std::fs::write(file, art).unwrap();
    }
    let shapes = |t: &TestApp, glyph: &str| {
        let font = font(t);
        [0, 1].map(|m| font.glyph(glyph).unwrap().layers.iter().find(|l| l.id == font.masters[m].id).unwrap().shapes.len())
    };
    let mut t = at("n");
    let before = [shapes(&t, "n"), shapes(&t, "o")];
    for file in &files {
        answering(&mut t, vec![Picked::Paths(vec![file.clone()])]);
        t.ok("ui.menu.invoke", json!({"command": "file.importOutlines"}));
        t.frames(4);
        assert_eq!([shapes(&t, "n")[1], shapes(&t, "o")[0]], [before[0][1], before[1][0]], "nothing is added yet");
        if *file == files[0] {
            press(&mut t, "Import into n");
            t.frames(4);
            go(&mut t, json!({"place": "proof"}));
        } else {
            press(&mut t, "Import 1 Glyph");
            t.frames(4);
        }
    }
    let [n, o] = before;
    assert_eq!([shapes(&t, "n"), shapes(&t, "o")], [[n[0] + 1, n[1]], o]);
    let font = font(&t);
    assert!(font.glyph("o.1").is_some(), "{}", t.app.status);
    let drawn = font.glyph("n").unwrap().layers.iter().find(|l| l.id == font.masters[0].id).unwrap();
    let Some(Shape::Path(path)) = drawn.shapes.last() else { panic!("no path") };
    let ys = path.nodes.iter().map(|n| n.y);
    assert_eq!((ys.clone().fold(f64::MAX, f64::min), ys.fold(f64::MIN, f64::max)), (-200.0, 800.0), "from the descender to the ascender");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_picture_gets_its_size_in_every_weight() {
    let mut t = at_tall("n");
    answering(&mut t, vec![Picked::Paths(vec![PathBuf::from("/glyphcraft-test/n.png")])]);
    add(&mut t, "Add Bitmap Layer…");
    t.frames(4);
    let (_, kind) = layers(&t, "n")[0][0];
    let ColorLayerKind::IColor(size) = kind else { panic!("{kind:?}") };
    on(&mut t, &format!("Picture {size}"));
    enter(&mut t, "Picture size", "64");
    assert!(layers(&t, "n").iter().all(|l| l.iter().map(|(_, k)| *k).eq([ColorLayerKind::IColor(64)])));
}

#[test]
fn a_dragged_stop_changes_the_letter_before_it_is_let_go_and_is_one_step() {
    let mut t = at_tall("n");
    add(&mut t, "Add Full-Color Layer");
    chord(&mut t, "a");
    t.frames(2);
    choose(&mut t, "Kind of fill", "Linear");
    let last = |t: &TestApp| attrs(t, "n").map(|a| a.gradient.unwrap().stops.iter().map(|s| s.offset).fold(0.0, f64::max));
    let (before, done) = (last(&t), steps(&t));
    let from = rect(&mut t, "Color stop 2").center();
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(from)]);
    t.frame_with(vec![button(from, true)]);
    for part in 1..=6u8 {
        t.frame_with(vec![Event::PointerMoved(from - vec2(8.0 * f32::from(part), 0.0))]);
    }
    t.frames(2);
    let during = last(&t);
    assert!(during.iter().zip(before).all(|(now, before)| *now < before), "{during:?} {before:?}");
    t.frame_with(vec![button(from - vec2(48.0, 0.0), false)]);
    t.frames(3);
    assert_eq!((last(&t), steps(&t)), (during, done + 1));
    chord(&mut t, "z");
    assert_eq!(last(&t), before);
}

#[test]
fn a_letter_between_two_drawings_has_its_colors_and_one_without_colors_none() {
    let mut t = at("n");
    add(&mut t, "Add Color Layer");
    let font = Arc::clone(&t.app.session.doc().unwrap().font);
    let row = weights::of(&font, None, &weights::Beside::default(), None);
    let medium = weights::Weight { location: vec![500.0], drawn: None, ..row.weights[0].clone() };
    let names: Vec<Arc<str>> = vec!["n".into(), "h".into()];
    let assets = t.app.session.assets();
    let mut art = Art::default();
    let mut find = |t: &mut TestApp, font: &Arc<Font>| {
        art.begin(1, font, 0, Setting { palette: Some(0), ink: Color32::BLACK, dark: false });
        art.between(&names, &medium.location, &mut t.app.session, assets.as_ref());
        let letters = art.at(&medium).unwrap();
        (letters.art("n").map(|a| a.key), letters.art("h").map(|a| a.key))
    };
    let first = find(&mut t, &font);
    assert!(first.0.is_some() && first.1.is_none(), "{first:?}");
    t.ok("engine.execute", json!({"command": "colorPalette.setColor", "params": {"palette": 0, "index": 0, "color": "#00AA55FF"}}));
    let font = Arc::clone(&t.app.session.doc().unwrap().font);
    let second = find(&mut t, &font);
    assert!(second.0.is_some() && second.0 != first.0, "a new color is seen there too");
}

/// Proof asks for no palette by number: a weight with palettes of its own may have them in another order than the font.
#[test]
fn on_dark_paper_each_weight_shows_the_dark_one_of_its_own_palettes() {
    let mut t = at("n");
    add(&mut t, "Add Color Layer");
    let day = "{colors = ((1,0,0,1)); backgroundStyle = (light);}";
    let night = "{colors = ((0,1,0,1)); backgroundStyle = (dark);}";
    let palettes = |first: &str, second: &str| parse_value(&format!("{{palettes = ({first},{second});}}")).unwrap();
    let edit = |font: &mut Font| {
        Arc::make_mut(&mut font.info).params.set(palette::COLOR_PALETTES_PARAM, palettes(day, night));
        Arc::make_mut(&mut font.masters)[1].params.set(palette::COLOR_PALETTES_PARAM, palettes(night, day));
        Ok(())
    };
    t.app.session.edit("palettes", edit).unwrap();
    let font = Arc::clone(&t.app.session.doc().unwrap().font);
    let assets = t.app.session.assets();
    let row = weights::of(&font, None, &weights::Beside::default(), None);
    let mut art = Art::default();
    let mut keys = |palette: Option<usize>, dark: bool| {
        art.begin(1, &font, 0, Setting { palette, ink: Color32::BLACK, dark });
        [0, 1].map(|m| {
            let master = &font.masters[m].id;
            art.letter(&"n".into(), master, assets.as_ref());
            let weight = row.weights.iter().find(|w| w.drawn.as_ref() == Some(master)).unwrap();
            art.at(weight).unwrap().art("n").unwrap().key
        })
    };
    let (first, second) = (keys(Some(0), true), keys(Some(1), true));
    assert!(first[0] != second[0] && first[1] != second[1], "the two palettes can be told apart");
    assert_eq!(keys(None, true), [second[0], first[1]], "the dark palette is the second of the font and the first of the bold weight");
}

/// The right click of a shape has it, also in a letter without any color: one step, and the colors are open.
#[test]
fn a_right_click_on_a_shape_colors_it_in_every_weight() {
    let mut t = at("n");
    let done = steps(&t);
    // The left side of the rectangle.
    let menu = t.ok("ui.contextMenu.list", json!({"x": 50, "y": 250}));
    let items = menu["sections"].as_array().unwrap().iter().flat_map(|s| s["items"].as_array().unwrap());
    assert!(items.filter(|i| i["enabled"] == true).any(|i| i["label"] == "Color Shape"), "{menu}");
    t.ok("ui.contextMenu.invoke", json!({"command": "places.colorShape"}));
    t.frames(6);
    assert_eq!(steps(&t), done + 1);
    let on = layers(&t, "n").map(|l| l.iter().map(|(l, k)| (l.id.clone(), *k)).collect::<Vec<_>>());
    assert!(on.iter().all(|l| l.iter().map(|(_, k)| *k).eq([ColorLayerKind::FullColor])), "{on:?}");
    assert_eq!(drawn_on(&t, "n"), Some(on[0][0].0.clone()));
    enter(&mut t, "Hex color", "00aa55");
    let green = |a: &ShapeAttrs| a.fill_color.as_ref().and_then(|c| of_shape(c, |_| None)).map(|c| c.hex());
    assert_eq!(attrs(&t, "n").map(|a| green(&a)), [Some("#00AA55FF".to_string()), Some("#00AA55FF".to_string())]);
}

#[test]
fn properties_leads_from_the_black_fill_to_the_color_layer_the_letter_has() {
    let mut t = at_tall("n");
    add(&mut t, "Add Color Layer");
    choose(&mut t, "Drawing on", "Black drawing");
    chord(&mut t, "a");
    t.frames(2);
    let done = steps(&t);
    press(&mut t, "Color shape");
    t.frames(4);
    assert_eq!((steps(&t), drawn_on(&t, "n")), (done, Some(layers(&t, "n")[0][0].0.id.clone())), "no second layer");
    assert!(!t.app.view.selected().selection.is_empty(), "the shape stays selected");
}

/// Typing a whole color code does not close the window: Enter does.
#[test]
fn the_colors_of_a_stop_stay_open_until_enter() {
    let mut t = at_tall("n");
    add(&mut t, "Add Full-Color Layer");
    chord(&mut t, "a");
    t.frames(2);
    choose(&mut t, "Kind of fill", "Linear");
    let stop = element(&mut t, "Color stop 2");
    t.ok("ui.click", json!({"element": stop, "count": 2}));
    t.frames(4);
    let field = element(&mut t, "Hex color");
    t.ok("ui.click", json!({"element": field}));
    t.frames(2);
    chord(&mut t, "a");
    let nodes = |t: &TestApp| {
        layers(t, "n").map(|l| match &l[0].0.shapes[0] {
            Shape::Path(p) => p.nodes.clone(),
            _ => Vec::new(),
        })
    };
    let before = nodes(&t);
    for sign in ["0", "0", "e", "e", "5", "5"] {
        t.ok("ui.text", json!({"text": sign}));
        t.frames(3);
        assert!(found(&mut t, "Hex color").is_some(), "open after `{sign}`");
    }
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    assert!(found(&mut t, "Hex color").is_none());
    for attrs in attrs(&t, "n") {
        assert_eq!(of_shape(&attrs.gradient.unwrap().stops[1].color, |_| None).unwrap().hex(), "#00EE55FF");
    }
    assert_eq!(nodes(&t), before, "the points stay as they were");
}

/// A color layer that is selected in Layers has its colors in Properties.
#[test]
fn the_color_of_a_selected_layer_is_changed_in_properties() {
    let mut t = at("n");
    add(&mut t, "Add Color Layer");
    assert!(found(&mut t, "Hex color").is_none());
    on(&mut t, "Color 1");
    on(&mut t, "Add Color");
    enter(&mut t, "Hex color", "00aa55");
    assert_eq!(palettes(&t), [["#00AA55FF"]]);
}

/// Layers that were added to two letters have the same id.
#[test]
fn a_row_shows_the_layer_of_its_own_letter() {
    let mut t = at("n");
    add(&mut t, "Add Full-Color Layer");
    go(&mut t, json!({"place": "edit", "glyph": "o"}));
    add(&mut t, "Add Full-Color Layer");
    let font = Arc::clone(&t.app.session.doc().unwrap().font);
    let assets = t.app.session.assets();
    let mut art = Art::default();
    art.begin(1, &font, 0, Setting { palette: Some(0), ink: Color32::BLACK, dark: false });
    let [n, o] = ["n", "o"].map(|name| {
        let layer = layers(&t, name)[0][0].0.clone();
        let glyph = Arc::clone(font.glyph(name).unwrap());
        (layer.id.clone(), art.alone(&glyph, &layer.master, &layer, assets.as_ref()).unwrap().key)
    });
    assert_eq!(n.0, o.0);
    assert_ne!(n.1, o.1);
}

#[test]
fn a_path_of_a_color_layer_gets_a_color_and_a_gradient_in_properties_and_the_font_has_them() {
    let mut t = at_tall("n");
    add(&mut t, "Add Full-Color Layer");
    on(&mut t, "Full color");
    chord(&mut t, "a");
    t.frames(4);
    assert!(found(&mut t, "Closed").is_some(), "the form of a path, not of the layer");

    let done = steps(&t);
    press(&mut t, "Fill color");
    enter(&mut t, "Hex color", "00aa55");
    t.frames(4);
    let green = |a: &ShapeAttrs| a.fill_color.as_ref().and_then(|c| of_shape(c, |_| None)).map(|c| c.hex());
    assert_eq!(attrs(&t, "n").map(|a| green(&a)), [Some("#00AA55FF".to_string()), Some("#00AA55FF".to_string())]);
    assert_eq!(steps(&t), done + 1);
    choose(&mut t, "Kind of fill", "Linear");
    assert!(attrs(&t, "n").iter().all(|a| a.gradient.is_some()));
    assert_eq!(steps(&t), done + 2);

    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-color-path-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("color.ttf");
    t.ok("engine.execute", json!({"command": "file.exportStatic", "params": {"destination": file.to_str().unwrap(), "timestamp": 0}}));
    let bytes = std::fs::read(&file).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bytes.windows(4).any(|tag| tag == b"COLR"));
    // The palette of the font holds the color as blue, green, red, alpha.
    assert!(bytes.windows(4).any(|color| color == [0x55, 0xaa, 0x00, 0xff]));
}
