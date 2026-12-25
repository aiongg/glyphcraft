use glyphcraft_model::{Anchor, AxisRule, Component, Dimension, Path, PerAxis, ShapeAttrs};

use super::*;
use crate::colorkeys::COLOR_LAYERS;

fn palette_layer(master: &str, index: u16, shape: Shape, listed: bool) -> Layer {
    let mut l = Layer::new(master, 600.0);
    l.info.attrs.color_palette = Some(PaletteEntry::Index(index));
    l.shapes = vec![shape];
    if listed {
        l.extra.insert(Family::Ufo, MARK, Value::Bool(true));
    }
    l
}

fn full_layer(master: &str, shape: Shape) -> Layer {
    let mut l = Layer::new(master, 600.0);
    l.info.name = Some("Color".into());
    l.info.attrs.full_color = true;
    l.shapes = vec![shape];
    l
}

fn component(glyph: &str) -> Shape {
    Shape::Component(Component::new(glyph, 0.0, 0.0))
}

fn rect(attrs: ShapeAttrs) -> Shape {
    let mut p = Path::rect(0.0, 0.0, 100.0, 100.0);
    p.info.attrs = attrs;
    Shape::Path(p)
}

/// A font whose glyphs have these layers beside their master layers.
fn font_with(layers: impl Fn(&str) -> Vec<(&'static str, Layer)>) -> Font {
    let mut font = Font::new("Settled");
    let master = font.masters[0].id.clone();
    for (n, (glyph, mut l)) in layers(&master).into_iter().enumerate() {
        l.id = format!("L{n}");
        font.glyph_mut(glyph).unwrap().layers.push(l);
    }
    font
}

fn reopened(font: &Font) -> Font {
    crate::ufo::read(&crate::ufo::write(font).unwrap()).unwrap()
}

/// [`reopened`] without our own keys, as another tool sees the files.
fn files_alone(font: &Font) -> Font {
    crate::ufo::read_plain(&crate::ufo::write(font).unwrap()).unwrap().0
}

fn other_layers<'a>(font: &'a Font, glyph: &str) -> Vec<&'a Layer> {
    font.glyph(glyph).unwrap().layers.iter().filter(|l| !l.is_master_layer()).collect()
}

fn list(font: &Font) -> Option<&Value> {
    font.masters[0].user_data.get(COLOR_LAYERS)
}

fn has_loss(font: &Font, part: &str) -> bool {
    crate::ufo::info_losses(font).iter().any(|l| l.contains(part))
}

/// An alternate palette layer is drawn in its range only, so the mapping, which has no ranges, does
/// not name it.
#[test]
fn an_alternate_palette_layer_is_not_in_the_layer_mapping_of_a_ufo() {
    let rules = PerAxis::as_read(vec![AxisRule { min: Some(500.0), max: None }]);
    let font = font_with(|m| {
        let mut alternate = palette_layer(m, 1, rect(ShapeAttrs::default()), false);
        alternate.info.attrs.axis_rules = rules.clone();
        vec![("A", palette_layer(m, 0, rect(ShapeAttrs::default()), false)), ("A", alternate)]
    });
    let plain = files_alone(&font);
    let mapped: Vec<_> = other_layers(&plain, "A").iter().filter_map(|l| l.info.attrs.color_palette).collect();
    assert_eq!((mapped, other_layers(&plain, "A").len()), (vec![PaletteEntry::Index(0)], 2));
    let back = reopened(&font);
    let layers = other_layers(&back, "A");
    let alternate = layers.iter().find(|l| l.info.attrs.color_palette == Some(PaletteEntry::Index(1))).unwrap();
    assert_eq!((layers.len(), &alternate.info.name, &alternate.info.attrs.axis_rules), (2, &None, &rules));
}

#[test]
fn drawing_over_one_layer_of_a_colour_list_keeps_every_palette_layer() {
    // Two layers of one colour, as many lists have them.
    let font = font_with(|m| {
        [("B", 0), ("C", 1), ("D", 1)].map(|(name, index)| ("A", palette_layer(m, index, component(name), true))).into_iter().collect()
    });
    let mut font = reopened(&font);
    assert_eq!(other_layers(&font, "A").len(), 3);
    assert!(list(&font).is_none() && !has_loss(&font, "colour palette layers"), "{:?}", crate::ufo::info_losses(&font));
    font.glyph_mut("A").unwrap().layers.last_mut().unwrap().shapes = vec![rect(ShapeAttrs::default())];
    assert!(has_loss(&font, "written as UFO layers, because the list cannot hold every palette layer of their glyph (3)"));

    let back = reopened(&font);
    let layers = other_layers(&back, "A");
    let entries: Vec<_> = layers.iter().map(|l| l.info.attrs.color_palette).collect();
    assert_eq!(entries, [0, 1, 1].map(|i| Some(PaletteEntry::Index(i))));
    assert!(matches!(layers[0].shapes.as_slice(), [Shape::Component(c)] if c.glyph == "B"));
    assert!(matches!(layers[2].shapes.as_slice(), [Shape::Path(_)]));
    assert!(list(&back).is_none());
}

#[test]
fn palette_layers_beside_a_full_colour_layer_come_back_from_the_list() {
    let blue = Color::Palette { index: 0, alpha: 0.5 };
    let painted = ShapeAttrs { fill_color: Some(blue), ..Default::default() };
    let font = font_with(|m| vec![("A", palette_layer(m, 1, rect(ShapeAttrs::default()), false)), ("A", full_layer(m, rect(painted.clone())))]);
    let back = reopened(&font);
    assert!(list(&back).is_none(), "{:?}", list(&back));
    let fills: Vec<_> = other_layers(&back, "A")
        .iter()
        .map(|l| match l.shapes.as_slice() {
            [Shape::Path(p)] if l.info.attrs.full_color => p.info.attrs.fill_color,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(fills, [Some(Color::Palette { index: 1, alpha: 1.0 }), Some(blue)]);
}

#[test]
fn a_palette_layer_the_list_cannot_hold_leaves_the_full_colour_layers_in_it() {
    let font = font_with(|m| {
        let mut anchored = palette_layer(m, 1, component("B"), false);
        anchored.anchors.push(Anchor::new("top", 10.0, 20.0));
        vec![("A", anchored), ("A", full_layer(m, component("C")))]
    });
    assert!(!has_loss(&font, "colour palette layers"), "{:?}", crate::ufo::info_losses(&font));
    // The files alone: the entry can be read, and the palette layer is a plain one.
    let plain = files_alone(&font);
    assert!(list(&plain).is_none());
    let layers = other_layers(&plain, "A");
    assert_eq!(layers.iter().filter(|l| l.info.attrs.full_color).count(), 1);
    let layer = layers.iter().find(|l| l.info.name.as_deref() == Some("color.1")).unwrap();
    assert_eq!((layer.info.attrs.color_palette, layer.anchors.len()), (None, 1));
    // Our layer key has its palette entry.
    let back = reopened(&font);
    let layers = other_layers(&back, "A");
    assert_eq!(layers.iter().filter(|l| l.info.attrs.full_color).count(), 1);
    let layer = layers.iter().find(|l| l.info.attrs.color_palette == Some(PaletteEntry::Index(1))).unwrap();
    assert_eq!((layer.info.name.as_deref(), layer.anchors.len()), (None, 1));
    assert_eq!(crate::ufo::write(&back).unwrap(), crate::ufo::write(&font).unwrap());
}

#[test]
fn a_colour_glyph_paint_names_only_glyphs_in_the_list() {
    // `B`'s colour layer has a stroke, which the list cannot hold; `C` and `D` use each other;
    // `E` paints `F`, which the list holds.
    let font = font_with(|m| {
        let stroke = ShapeAttrs { stroke_width: Some(Dimension::Number(10.0)), ..Default::default() };
        let filled = ShapeAttrs { fill_color: Some(Color::Palette { index: 0, alpha: 1.0 }), ..Default::default() };
        vec![
            ("A", full_layer(m, component("B"))),
            ("B", full_layer(m, rect(stroke))),
            ("C", full_layer(m, component("D"))),
            ("D", full_layer(m, component("C"))),
            ("E", full_layer(m, component("F"))),
            ("F", full_layer(m, rect(filled))),
        ]
    });
    assert!(!has_loss(&font, "glyphs that use each other"), "{:?}", crate::ufo::info_losses(&font));
    let coloured = |f: &Font, g: &str| other_layers(f, g).iter().filter(|l| l.info.attrs.full_color).count();
    let plain = files_alone(&font);
    assert!(list(&plain).is_none(), "every entry can be read back: {:?}", list(&plain));
    assert_eq!(["A", "B", "C", "D", "E", "F"].map(|g| coloured(&plain, g)), [0, 0, 0, 0, 1, 1]);
    assert_eq!(["A", "C", "D"].map(|g| other_layers(&plain, g).len()), [1, 1, 1], "the layers stay");
    // Our layer keys say which of them are full-colour layers.
    let back = reopened(&font);
    assert!(list(&back).is_none(), "{:?}", list(&back));
    assert_eq!(["A", "B", "C", "D", "E", "F"].map(|g| coloured(&back, g)), [1; 6]);
    assert_eq!(crate::ufo::write(&back).unwrap(), crate::ufo::write(&font).unwrap());
}

#[test]
fn a_master_layer_the_list_cannot_hold_keeps_its_full_colour() {
    // `A` paints a glyph the list cannot hold, `D`'s master layer has a stroke, `E`'s no shapes.
    let mut font = font_with(|m| vec![("B", full_layer(m, component("C"))), ("C", full_layer(m, component("B")))]);
    {
        let mut a = font.glyph_mut("A").unwrap();
        a.layers[0].shapes = vec![component("B")];
        a.layers[0].info.attrs.full_color = true;
    }
    let stroke = ShapeAttrs { stroke_width: Some(Dimension::Number(10.0)), ..Default::default() };
    for (name, shapes) in [("D", vec![rect(stroke)]), ("E", Vec::new())] {
        let mut g = font.glyph_mut(name).unwrap();
        g.layers[0].shapes = shapes;
        g.layers[0].info.attrs.full_color = true;
    }
    assert!(!has_loss(&font, "full colour") && !has_loss(&font, "drawing attributes"), "{:?}", crate::ufo::info_losses(&font));
    let back = reopened(&font);
    for (name, shapes) in [("A", 1), ("D", 1), ("E", 0)] {
        let layers = &back.glyph(name).unwrap().layers;
        assert_eq!((layers.len(), layers[0].info.attrs.full_color, layers[0].shapes.len()), (1, true, shapes), "{name}");
    }
    assert!(matches!(&back.glyph("D").unwrap().layers[0].shapes[0], Shape::Path(p) if p.info.attrs.stroke_width == Some(Dimension::Number(10.0))));
    assert_eq!(crate::ufo::write(&back).unwrap(), crate::ufo::write(&font).unwrap());
}

#[test]
fn a_master_layer_of_several_fills_comes_back_unless_a_glyph_has_the_name_of_a_run() {
    let mut font = font_with(|_| Vec::new());
    let fill = |index: u16| ShapeAttrs { fill_color: Some(Color::Palette { index, alpha: 1.0 }), ..Default::default() };
    let paint = |font: &mut Font, shapes: Vec<Shape>| {
        let mut a = font.glyph_mut("A").unwrap();
        a.layers[0].shapes = shapes;
        a.layers[0].info.attrs.full_color = true;
    };
    paint(&mut font, vec![rect(fill(0))]);
    assert!(!has_loss(&font, "the full colour of master layers"), "{:?}", crate::ufo::info_losses(&font));
    assert!(reopened(&font).glyph("A").unwrap().layers[0].info.attrs.full_color);
    paint(&mut font, vec![rect(fill(0)), rect(fill(1))]);
    assert!(!has_loss(&font, "the full colour of master layers"), "{:?}", crate::ufo::info_losses(&font));
    let back = reopened(&font);
    let a = back.glyph("A").unwrap();
    assert_eq!((a.layers.len(), a.layers[0].info.attrs.full_color), (1, true));
    assert_eq!(a.layers[0].shapes, font.glyph("A").unwrap().layers[0].shapes);

    // The run then gets another name, which the reader does not take for a run's.
    font.add_glyph("A.color0", Vec::new(), 600.0).unwrap();
    assert!(has_loss(&font, "the full colour of master layers"), "{:?}", crate::ufo::info_losses(&font));
    let back = reopened(&font);
    assert!(!back.glyph("A").unwrap().layers[0].info.attrs.full_color);
    assert_eq!(other_layers(&back, "A").iter().filter(|l| l.info.attrs.full_color).count(), 2);
}
