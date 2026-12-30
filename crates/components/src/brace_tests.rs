//! Composites on intermediate layers read their bases at the same design location
//! (`components.braceLayersReadBaseAtLocation`): the base's intermediate layer there, else the
//! base interpolated there, for anchor propagation and alignment alike.

use std::sync::Arc;

use glyphcraft_model::{Anchor, Axis, Component, Font, Glyph, GlyphTable, KernWrite, Layer, Master, Path, PerAxis, Shape};

use crate::align::align_layer;
use crate::metrics::{derived_metrics, realign, realign_glyphs};
use crate::propagate::{effective_anchors, effective_anchors_of_layers};

fn built_in() -> glyphcraft_glyphdata::GlyphData {
    glyphcraft_glyphdata::GlyphData::new().unwrap()
}

fn layer(master: &str, width: f64, rect: Option<(f64, f64)>, anchors: &[(&str, f64, f64)]) -> Layer {
    let mut l = Layer::new(master, width);
    if let Some((x0, x1)) = rect {
        l.shapes.push(Shape::Path(Path::rect(x0, 0.0, x1, 700.0)));
    }
    l.anchors = anchors.iter().map(|(n, x, y)| Anchor::new(*n, *x, *y)).collect();
    l
}

fn brace(mut l: Layer, id: &str, wght: f64) -> Layer {
    l.id = id.into();
    l.info.attrs.coordinates = PerAxis::as_read(vec![Some(wght)]);
    l
}

fn glyph(name: &str, category: &str, layers: Vec<Layer>) -> Glyph {
    let mut g = Glyph::new(name);
    g.info.category = Some(category.into());
    g.info.sub_category = Some(if category == "Mark" { "Nonspacing" } else { "Uppercase" }.into());
    g.layers = layers;
    g
}

fn comps(master: &str, parts: &[&str]) -> Layer {
    let mut l = Layer::new(master, 1.0);
    l.shapes = parts.iter().map(|p| Shape::Component(Component::new(*p, 0.0, 0.0))).collect();
    l
}

/// Light (wght 400) and Bold (900). `A` has an intermediate layer at 500 that is not on the line
/// between its masters; `acutecomb` has none.
fn font() -> Font {
    let mut f = Font::new("Brace");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "light".into(), name: "Light".into(), location: PerAxis::as_read(vec![400.0]), ..Master::default() },
        Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let a = glyph(
        "A",
        "Letter",
        vec![
            layer("light", 400.0, Some((20.0, 380.0)), &[("top", 200.0, 700.0)]),
            brace(layer("light", 500.0, Some((25.0, 475.0)), &[("top", 260.0, 720.0)]), "A-500", 500.0),
            layer("bold", 600.0, Some((30.0, 570.0)), &[("top", 300.0, 700.0)]),
        ],
    );
    let acute = glyph(
        "acutecomb",
        "Mark",
        vec![
            layer("light", 0.0, None, &[("_top", 50.0, 700.0), ("top", 50.0, 900.0)]),
            layer("bold", 0.0, None, &[("_top", 150.0, 700.0), ("top", 150.0, 900.0)]),
        ],
    );
    let aacute = glyph(
        "Aacute",
        "Letter",
        vec![
            comps("light", &["A", "acutecomb"]),
            brace(comps("light", &["A", "acutecomb"]), "Aacute-500", 500.0),
            comps("bold", &["A", "acutecomb"]),
        ],
    );
    // Its intermediate layers sit under the other master than `A`'s, and at 650, where `A` has none.
    let aalt = glyph(
        "Aalt",
        "Letter",
        vec![
            comps("light", &["A"]),
            brace(comps("bold", &["A"]), "Aalt-500", 500.0),
            brace(comps("light", &["A"]), "Aalt-650", 650.0),
            comps("bold", &["A"]),
        ],
    );
    let acute_alt = glyph(
        "acutealt",
        "Mark",
        vec![comps("light", &["acutecomb"]), brace(comps("light", &["acutecomb"]), "acutealt-650", 650.0), comps("bold", &["acutecomb"])],
    );
    f.glyphs = GlyphTable::from_glyphs([a, acute, aacute, aalt, acute_alt].into_iter().map(Arc::new).collect());
    f
}

#[track_caller]
fn assert_anchors(font: &Font, glyph: &str, layer: &str, want: &[(&str, f64, f64)]) {
    let got: Vec<(String, f64, f64)> = effective_anchors(font, glyph, layer).unwrap().into_iter().map(|a| (a.name, a.x, a.y)).collect();
    let same = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.0 == w.0 && (g.1 - w.1).abs() < 1e-6 && (g.2 - w.2).abs() < 1e-6);
    assert!(same, "{glyph} {layer}: got {got:?}, want {want:?}");
}

#[track_caller]
fn translation(layer: &Layer, shape: usize) -> (f64, f64) {
    let Some(Shape::Component(c)) = layer.shapes.get(shape) else { panic!("shape {shape} is not a component") };
    let [.., x, y] = c.affine().as_coeffs();
    (x, y)
}

#[test]
fn intermediate_layer_reads_the_base_layer_at_the_same_location_under_any_master() {
    let f = font();
    assert_anchors(&f, "Aalt", "Aalt-500", &[("top", 260.0, 720.0)]);
    // The master layers read the master layers.
    assert_anchors(&f, "Aalt", "bold", &[("top", 300.0, 700.0)]);
}

#[test]
fn intermediate_layer_without_a_base_layer_there_reads_the_base_interpolated() {
    let f = font();
    // 650 lies 3/8 of the way from A's layer at 500 to its Bold master.
    assert_anchors(&f, "Aalt", "Aalt-650", &[("top", 275.0, 712.5)]);
    // Halfway between the masters of a glyph with no intermediate layer.
    assert_anchors(&f, "acutealt", "acutealt-650", &[("_top", 100.0, 700.0), ("top", 100.0, 900.0)]);
}

/// A base with more layers than are read has another drawing at the location than its master layer: nothing is taken
/// from it, and the failure is reported.
#[test]
fn an_intermediate_layer_does_not_take_the_master_layer_of_a_base_with_too_many_layers() {
    let mut f = font();
    let mut add = |count: usize| {
        let mut g = f.glyph_mut("A").unwrap();
        for i in 0..count {
            let at = 501.0 + g.layers.len() as f64;
            g.layers.push(brace(layer("light", 500.0, Some((25.0, 475.0)), &[("top", 260.0, 720.0)]), &format!("more {at} {i}"), at));
        }
        drop(g);
        f.clone()
    };
    let width = |f: &Font, id: &str| f.glyph("Aalt").unwrap().layers.iter().find(|l| l.id == id).unwrap().width;
    // The two masters, the layer at 500 and these are the most that are read.
    let most = add(61);
    assert!(effective_anchors(&most, "Aalt", "Aalt-650").is_ok());
    assert!(width(&realign_glyphs(most, &built_in(), &["A".into()]).unwrap(), "Aalt-650") > 400.0);

    let past = add(1);
    let limit = |e: crate::ComponentsError| matches!(e, crate::ComponentsError::LimitExceeded { limit: 64, .. });
    assert!(limit(effective_anchors(&past, "Aalt", "Aalt-650").unwrap_err()));
    assert!(limit(align_layer(&past, &built_in(), "Aalt", "Aalt-650").unwrap_err()));
    let found = effective_anchors_of_layers(&past, None, &[("Aalt", "Aalt-650")]);
    assert!(found.anchors[0].is_empty() && found.failed.len() == 1, "{:?}", found.failed);
    // A layer of the base at the very location needs no others, and the master layers follow as before.
    assert_anchors(&past, "Aalt", "Aalt-500", &[("top", 260.0, 720.0)]);
    let realigned = realign_glyphs(past, &built_in(), &["A".into()]).unwrap();
    assert_eq!([width(&realigned, "Aalt-650"), width(&realigned, "light")], [1.0, 400.0]);
}

#[test]
fn aligned_intermediate_layer_takes_the_base_width_and_anchors_at_its_location() {
    let f = font();
    let out = align_layer(&f, &built_in(), "Aacute", "Aacute-500").unwrap().unwrap();
    assert_eq!(out.width, 500.0);
    // A's `top` at 500 is (260, 720); acutecomb's `_top` there is (70, 700).
    assert_eq!(translation(&out, 1), (190.0, 20.0));
    let m = derived_metrics(&f, &built_in(), "Aacute", "Aacute-500").unwrap().unwrap();
    assert_eq!((m.width, m.lsb, m.rsb), (500.0, Some(25.0), Some(25.0)));

    // Between A's layer at 500 and Bold: width, and the outline interpolated for the sidebearings.
    let m = derived_metrics(&f, &built_in(), "Aalt", "Aalt-650").unwrap().unwrap();
    assert!((m.width - 537.5).abs() < 1e-9, "{m:?}");
    assert!(m.lsb.is_some_and(|l| (l - 26.875).abs() < 1e-9), "{m:?}");
}

/// Editing the base on one master moves the composites' intermediate layers that read the base
/// at their location, under whichever master they are; layers reading only the other master stay.
#[test]
fn an_edit_of_the_base_on_one_master_moves_intermediate_layers_under_another() {
    let f = font();
    let all: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    let mut f = realign_glyphs(f, &built_in(), &all).unwrap();
    f.glyphs.get_mut("Aalt").unwrap().layers[0].width = 999.0;
    let mut new = f.clone();
    new.glyphs.get_mut("A").unwrap().layers[2].width = 700.0;
    let out = realign(&f, new, &built_in()).unwrap();
    let width = |id: &str| out.glyph("Aalt").unwrap().layers.iter().find(|l| l.id == id).unwrap().width;
    // Three eighths of the way from A's layer at 500 (500 wide) to its Bold master.
    assert!((width("Aalt-650") - 575.0).abs() < 1e-9, "{}", width("Aalt-650"));
    assert_eq!(width("bold"), 700.0);
    assert_eq!(width("light"), 999.0, "a layer that reads only Light keeps its stale width");

    // The base's intermediate layer is on Light; the composite's layer reading it is on Bold.
    let mut new = f.clone();
    new.glyphs.get_mut("A").unwrap().layers[1].width = 520.0;
    let out = realign(&f, new, &built_in()).unwrap();
    assert_eq!(out.glyph("Aalt").unwrap().layers[1].width, 520.0);
}

/// The sidebearings an aligned intermediate layer takes from its base's intermediate layer count
/// the corner components on that layer.
#[test]
fn derived_sidebearings_count_corners_on_an_intermediate_base_layer() {
    use glyphcraft_model::corner::CornerHint;
    use glyphcraft_model::{Node, NodeKind};
    let mut f = font();
    let serif = |master: &str| {
        let nodes = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
        let mut l = Layer::new(master, 0.0);
        l.shapes.push(Shape::Path(Path::new(false, nodes.to_vec())));
        l
    };
    f.glyphs.push(glyph("_corner.serif", "Corner", vec![serif("light"), serif("bold")]));
    let lsb = |f: &Font| derived_metrics(f, &built_in(), "Aalt", "Aalt-500").unwrap().unwrap().lsb;
    assert_eq!(lsb(&f), Some(25.0));
    // On the bottom left node: a hint counts a closed path's nodes with the start node last.
    f.glyphs.get_mut("A").unwrap().layers[1].info.hints.push(CornerHint::new("_corner.serif", 0, 3).to_hint());
    assert!(lsb(&f).is_some_and(|l| l < 0.0), "the serif sticks out to the left: {:?}", lsb(&f));
}

/// Moving a master moves the parts of the layers between the masters, and no others.
#[test]
fn a_moved_master_moves_only_intermediate_layers() {
    let f = font();
    let all: Vec<String> = f.glyphs.iter().map(|g| g.name.clone()).collect();
    let mut f = realign_glyphs(f, &built_in(), &all).unwrap();
    f.glyphs.get_mut("Aalt").unwrap().layers[0].width = 999.0;
    let mut new = f.clone();
    Arc::make_mut(&mut new.masters)[1].location = PerAxis::as_read(vec![800.0]);
    let out = realign(&f, new, &built_in()).unwrap();
    let width = |id: &str| out.glyph("Aalt").unwrap().layers.iter().find(|l| l.id == id).unwrap().width;
    // Halfway now from A's layer at 500 (500 wide) to its Bold master (600).
    assert!((width("Aalt-650") - 550.0).abs() < 1e-9, "{}", width("Aalt-650"));
    assert_eq!((width("light"), width("bold")), (999.0, 600.0));
}

/// A composite with an accent placed by hand, on an intermediate layer: a forced letter gives the width it has there, one
/// that follows the usual rules leaves the width alone.
#[test]
fn an_accent_placed_by_hand_on_an_intermediate_layer_leaves_the_width_to_the_letter() {
    use glyphcraft_model::Alignment;
    let mut f = font();
    let place = |f: &mut Font, alignments: [Alignment; 2]| {
        for l in &mut f.glyphs.get_mut("Aacute").unwrap().layers {
            for (shape, alignment) in l.shapes.iter_mut().zip(alignments) {
                let Shape::Component(c) = shape else { continue };
                c.info.alignment = alignment;
            }
        }
    };
    place(&mut f, [Alignment::Forced, Alignment::Disabled]);
    let out = align_layer(&f, &built_in(), "Aacute", "Aacute-500").unwrap().unwrap();
    assert_eq!((out.width, translation(&out, 1)), (500.0, (0.0, 0.0)));
    place(&mut f, [Alignment::Default, Alignment::Disabled]);
    assert_eq!(align_layer(&f, &built_in(), "Aacute", "Aacute-500").unwrap(), None);
}

/// The kerning of a row on a layer between the masters is interpolated there, whether the base is drawn or interpolated.
#[test]
fn a_row_on_an_intermediate_layer_has_the_interpolated_kerning() {
    let row = |master: &str, second: f64, width: f64| {
        let mut l = comps(master, &["A", "A"]);
        l.shapes[1] = Shape::Component(Component::new("A", second, 0.0));
        l.width = width;
        l
    };
    let mut old = font();
    // `A` is 400, 500, 550 and 600 wide; the kerning is -40, -32, -16 and none.
    Arc::make_mut(&mut old.kerning).ltr.apply([KernWrite { master: "light", first: "A", second: "A", value: Some(-40.0) }]);
    let layers = vec![
        row("light", 360.0, 760.0),
        brace(row("light", 468.0, 968.0), "AA-500", 500.0),
        brace(row("light", 534.0, 1084.0), "AA-700", 700.0),
        row("bold", 600.0, 1200.0),
    ];
    old.glyphs.push(glyph("AA", "Letter", layers));
    let mut new = old.clone();
    new.glyph_mut("A").unwrap().layers[1].width = 520.0;
    let new = realign(&old, new, &built_in()).unwrap();
    let got: Vec<(f64, f64)> = new.glyph("AA").unwrap().layers.iter().map(|l| (translation(l, 1).0.round(), l.width.round())).collect();
    assert_eq!(got, [(360.0, 760.0), (488.0, 1008.0), (544.0, 1104.0), (600.0, 1200.0)]);
}
