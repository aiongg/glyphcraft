#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
//! Mark positions of variable fonts whose glyphs have intermediate layers, read back from `GPOS`.

use std::sync::Arc;

use glyphcraft_model::{Anchor, Axis, Component, Font, Glyph, GlyphTable, Layer, Master, Path, PerAxis, Shape};
use skrifa::raw::tables::gpos::{AnchorTable, PositionSubtables};
use skrifa::raw::tables::layout::DeviceOrVariationIndex;
use skrifa::raw::tables::variations::DeltaSetIndex;
use skrifa::raw::types::GlyphId16;
use skrifa::raw::{ReadError, TableProvider};
use skrifa::{FontRef, MetadataProvider};

use crate::Options;
use crate::var::{VariableFont, VariableOptions, compile_variable};

type Anchors<'a> = &'a [(&'a str, f64, f64)];

fn layer(master: &str, shapes: Vec<Shape>, anchors: Anchors) -> Layer {
    let mut l = Layer::new(master, 500.0);
    l.id = master.into();
    l.shapes = shapes;
    l.anchors = anchors.iter().map(|(n, x, y)| Anchor::new(*n, *x, *y)).collect();
    l
}

fn brace(shapes: Vec<Shape>, anchors: Anchors) -> Layer {
    let mut l = layer("light", shapes, anchors);
    l.id = "brace".into();
    l.info.attrs.coordinates = PerAxis::as_read(vec![Some(650.0)]);
    l
}

fn glyph(name: &str, unicode: Option<u32>, layers: Vec<Layer>) -> Glyph {
    let mut g = Glyph::new(name);
    g.unicodes = unicode.into_iter().collect();
    g.layers = layers;
    g
}

fn rect() -> Vec<Shape> {
    vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0))]
}

fn comp(base: &str, x: f64, y: f64) -> Shape {
    Shape::Component(Component::new(base, x, y))
}

/// Light (wght 400) and Bold (900):
/// - `e` has a layer at 650 whose `top` is off the line between the masters and which has no
///   `bottom`; `o` has the masters only;
/// - `eogonek` takes `top` from `e`, moved right by 0 and 10, and has a `bottom` of its own;
/// - `eogonek.alt` takes both from `eogonek`, moved up by 10 and 30.
fn font() -> Font {
    let mut f = Font::new("Brace Marks");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "light".into(), name: "Light".into(), location: PerAxis::as_read(vec![400.0]), ..Master::default() },
        Master { id: "bold".into(), name: "Bold".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    let glyphs = vec![
        glyph(
            "e",
            Some(0x65),
            vec![
                layer("light", rect(), &[("top", 200.0, 500.0), ("bottom", 200.0, 0.0)]),
                brace(rect(), &[("top", 260.0, 560.0)]),
                layer("bold", rect(), &[("top", 300.0, 540.0), ("bottom", 240.0, -20.0)]),
            ],
        ),
        glyph("o", Some(0x6F), vec![layer("light", rect(), &[("top", 210.0, 500.0)]), layer("bold", rect(), &[("top", 290.0, 560.0)])]),
        glyph("acutecomb", Some(0x301), vec![layer("light", rect(), &[("_top", 50.0, 500.0)]), layer("bold", rect(), &[("_top", 80.0, 500.0)])]),
        glyph("dotbelowcomb", Some(0x323), vec![layer("light", rect(), &[("_bottom", 40.0, 0.0)]), layer("bold", rect(), &[("_bottom", 60.0, 0.0)])]),
        glyph(
            "eogonek",
            Some(0x119),
            vec![
                layer("light", vec![comp("e", 0.0, 0.0)], &[("bottom", 205.0, -5.0)]),
                layer("bold", vec![comp("e", 10.0, 0.0)], &[("bottom", 245.0, -25.0)]),
            ],
        ),
        glyph("eogonek.alt", None, vec![layer("light", vec![comp("eogonek", 0.0, 10.0)], &[]), layer("bold", vec![comp("eogonek", 0.0, 30.0)], &[])]),
    ];
    f.glyphs = GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect());
    f
}

fn build(font: &Font) -> VariableFont {
    compile_variable(font, None, &Options::default(), &VariableOptions::default()).unwrap()
}

/// Where `base` offers its anchor to `mark` at `wght`, its deltas applied.
fn anchor_at(v: &VariableFont, base: &str, mark: &str, wght: f32) -> (f64, f64) {
    let font = FontRef::new(&v.compiled.bytes).unwrap();
    let gid = |name: &str| GlyphId16::new(v.compiled.glyph_order.iter().position(|n| n == name).unwrap() as u16);
    let location = font.axes().location([("wght", wght)]);
    let gdef = font.gdef().unwrap();
    let delta = |device: Option<Result<DeviceOrVariationIndex, ReadError>>| -> f64 {
        let Some(device) = device else { return 0.0 };
        let DeviceOrVariationIndex::VariationIndex(i) = device.unwrap() else { panic!("not a variation index") };
        let index = DeltaSetIndex { outer: i.delta_set_outer_index(), inner: i.delta_set_inner_index() };
        gdef.item_var_store().unwrap().unwrap().compute_delta(index, location.coords()).unwrap().to_f64()
    };
    for lookup in font.gpos().unwrap().lookup_list().unwrap().lookups().iter() {
        let PositionSubtables::MarkToBase(subtables) = lookup.unwrap().subtables().unwrap() else { continue };
        for sub in subtables.iter() {
            let sub = sub.unwrap();
            let Some(index) = sub.base_coverage().unwrap().get(gid(base)) else { continue };
            if sub.mark_coverage().unwrap().get(gid(mark)).is_none() {
                continue;
            }
            let array = sub.base_array().unwrap();
            let record = array.base_records().get(usize::from(index)).unwrap();
            let anchor = record.base_anchors(array.offset_data()).iter().flatten().next().unwrap().unwrap();
            return match anchor {
                AnchorTable::Format3(a) => (f64::from(a.x_coordinate()) + delta(a.x_device()), f64::from(a.y_coordinate()) + delta(a.y_device())),
                AnchorTable::Format1(a) => (f64::from(a.x_coordinate()), f64::from(a.y_coordinate())),
                AnchorTable::Format2(a) => (f64::from(a.x_coordinate()), f64::from(a.y_coordinate())),
            };
        }
    }
    panic!("`{base}` has no anchor for `{mark}`");
}

fn along(v: &VariableFont, base: &str, mark: &str) -> [(f64, f64); 3] {
    [400.0, 650.0, 900.0].map(|wght| anchor_at(v, base, mark, wght))
}

fn edit(f: &mut Font, name: &str, change: impl FnOnce(&mut Glyph)) {
    let mut g = f.glyph_mut(name).unwrap();
    change(&mut g);
}

#[test]
fn an_anchor_follows_the_intermediate_layer_of_its_own_glyph() {
    let v = build(&font());
    assert_eq!(along(&v, "e", "acutecomb"), [(200.0, 500.0), (260.0, 560.0), (300.0, 540.0)]);
    // The layer has no `bottom`, and `o` has no layer there: both are halfway.
    assert_eq!(along(&v, "e", "dotbelowcomb"), [(200.0, 0.0), (220.0, -10.0), (240.0, -20.0)]);
    assert_eq!(along(&v, "o", "acutecomb"), [(210.0, 500.0), (250.0, 530.0), (290.0, 560.0)]);
    assert!(!v.compiled.warnings.iter().any(|w| w.contains("anchor")), "{:?}", v.compiled.warnings);
}

#[test]
fn of_two_anchors_of_one_name_the_last_counts_at_every_place_and_the_warning_names_each_glyph_once() {
    let mut f = font();
    for name in ["e", "o"] {
        edit(&mut f, name, |g| g.layers.iter_mut().for_each(|l| l.anchors.insert(0, Anchor::new("top", 7.0, 7.0))));
    }
    let v = build(&f);
    assert_eq!(along(&v, "e", "acutecomb"), [(200.0, 500.0), (260.0, 560.0), (300.0, 540.0)]);
    assert_eq!(along(&v, "eogonek", "acutecomb"), [(200.0, 500.0), (265.0, 560.0), (310.0, 540.0)]);
    let said: Vec<_> = v.compiled.warnings.iter().filter(|w| w.contains("more than once in one drawing")).collect();
    let [said] = said.as_slice() else { panic!("{:?}", v.compiled.warnings) };
    assert!(said.ends_with(": `top` of `e` in Light, an intermediate layer, Bold; `top` of `o` in Light, Bold"), "{said}");
}

#[test]
fn a_composite_passes_on_the_anchors_of_its_bases_intermediate_layer() {
    let v = build(&font());
    // `e`'s layer, moved by half of what the composite moves it: (260 + 5, 560).
    assert_eq!(along(&v, "eogonek", "acutecomb"), [(200.0, 500.0), (265.0, 560.0), (310.0, 540.0)]);
    // Its own anchor has its own sources only.
    assert_eq!(along(&v, "eogonek", "dotbelowcomb"), [(205.0, -5.0), (225.0, -15.0), (245.0, -25.0)]);
    // A composite of the composite, 20 higher there.
    assert_eq!(along(&v, "eogonek.alt", "acutecomb"), [(200.0, 510.0), (265.0, 580.0), (310.0, 570.0)]);
}

#[test]
fn an_anchor_one_master_lacks_does_not_freeze_the_others() {
    let mut f = font();
    edit(&mut f, "o", |g| {
        g.layers[1].anchors.clear();
        g.layers[1].anchors.push(Anchor::new("bottom", 250.0, 0.0));
    });
    let v = build(&f);
    assert_eq!(along(&v, "o", "acutecomb"), [(210.0, 500.0); 3]);
    assert_eq!(along(&v, "e", "acutecomb"), [(200.0, 500.0), (260.0, 560.0), (300.0, 540.0)]);
    let warned = |parts: [&str; 2]| v.compiled.warnings.iter().any(|w| parts.iter().all(|p| w.contains(p)));
    assert!(warned(["not in every master", "`top` of `o` (not in master `bold`)"]), "{:?}", v.compiled.warnings);
    assert!(warned(["not in the default master", "`bottom` of `o` (in master `bold`)"]), "{:?}", v.compiled.warnings);
}

#[test]
fn an_intermediate_layer_without_anchors_leaves_the_layout_tables_as_they_are() {
    let mut bare = font();
    edit(&mut bare, "e", |g| g.layers[1].anchors.clear());
    let mut masters_only = font();
    edit(&mut masters_only, "e", |g| {
        g.layers.remove(1);
    });
    let tables = |f: &Font| {
        let v = build(f);
        let font = FontRef::new(&v.compiled.bytes).unwrap();
        [b"GPOS", b"GDEF"].map(|t| font.table_data(skrifa::raw::types::Tag::new(t)).unwrap().as_bytes().to_vec())
    };
    assert_eq!(tables(&bare), tables(&masters_only));
    assert_ne!(tables(&font()), tables(&masters_only));
}

/// The composite is drawn at the master all the same, with the component where the default master has it. The `e` in it changes
/// with the weight, so the mark goes where the `e` has its anchor.
#[test]
fn a_composite_without_a_layer_for_a_master_goes_with_its_component() {
    let mut f = font();
    edit(&mut f, "eogonek", |g| {
        g.layers.truncate(1);
    });
    edit(&mut f, "eogonek.alt", |g| {
        g.layers.truncate(1);
    });
    let v = build(&f);
    assert_eq!(along(&v, "eogonek", "acutecomb"), [(200.0, 500.0), (260.0, 560.0), (300.0, 540.0)]);
    assert_eq!(along(&v, "eogonek.alt", "acutecomb"), [(200.0, 510.0), (260.0, 570.0), (300.0, 550.0)]);
    // Its own anchor has the one place it is drawn with.
    assert_eq!(along(&v, "eogonek", "dotbelowcomb"), [(205.0, -5.0); 3]);
}
