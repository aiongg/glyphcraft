//! The filters of a source's ufo2ft filter list. Cases and expected values follow ufo2ft's
//! `tests/filters/{transformations,dottedCircle,sortContours,filters}_test.py` at commit 541fd0e
//! (MIT License, see `NOTICE`), on fonts built in code; the last test reads two of its UFOs from
//! `corpus/ufo2ft`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::plist::openstep::parse_value;
use glyphcraft_model::{Axis, Component, Glyph, Hint, Hoi, HoiAxis, Instance, Master, PerAxis, SourceFormat, StyleClass, UserData};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::raw::tables::gpos::PositionSubtables;
use skrifa::raw::types::{GlyphId, GlyphId16};
use skrifa::{FontRef, MetadataProvider};

use super::*;
use crate::var::{VarFlavour, VariableOptions, compile_variable};
use crate::{Compiled, Flavour, Options, compile, compile_ttf, plan};

fn line(points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(true, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

fn rect(l: f64, b: f64, r: f64, t: f64) -> Shape {
    Shape::Path(Path::rect(l, b, r, t))
}

fn component(base: &str, matrix: [f64; 6]) -> Shape {
    Shape::Component(Component { transform: Transform::Matrix(matrix), ..Component::new(base, 0.0, 0.0) })
}

fn draw(f: &mut Font, name: &str, width: f64, shapes: Vec<Shape>, anchors: &[(&str, f64, f64)]) {
    if f.glyph(name).is_none() {
        f.add_glyph(name, Vec::new(), width).unwrap();
    }
    let mut g = f.glyph_mut(name).unwrap();
    let l = &mut g.layers[0];
    (l.width, l.shapes) = (width, shapes);
    l.anchors = anchors.iter().map(|&(name, x, y)| Anchor::new(name, x, y)).collect();
}

/// Puts the filter list `text` (property-list text) in the font's user data, where a designspace's lib is kept.
fn with_filters(mut f: Font, text: &str) -> Font {
    let mut d = Dict::new();
    d.insert(FILTERS_KEY, parse_value(text).unwrap());
    Arc::make_mut(&mut f.info).user_data = UserData(d);
    f
}

/// A UFO with the glyphs of ufo2ft's test: `a` a square, `b` with components of `a` and `c`, `d` a
/// flipped `b`.
fn letters() -> Font {
    let mut f = Font::new("Filter Sans");
    f.source.format = SourceFormat::Ufo;
    let square = line(&[(0.0, 0.0), (300.0, 0.0), (300.0, 300.0), (0.0, 300.0)]);
    draw(&mut f, "a", 350.0, vec![square], &[("top", 100.0, 200.0), ("bottom", 100.0, -200.0)]);
    let place = |base: &str, x: f64, y: f64| component(base, [1.0, 0.0, 0.0, 1.0, x, y]);
    draw(&mut f, "b", 450.0, vec![place("a", 0.0, 0.0), place("c", 0.0, 0.0), place("a", 10.0, -10.0)], &[]);
    draw(&mut f, "c", 0.0, vec![line(&[(0.0, 0.0), (300.0, 0.0), (150.0, 300.0)])], &[]);
    draw(&mut f, "d", 0.0, vec![component("b", [1.0, 0.0, 0.0, -1.0, 0.0, 0.0])], &[]);
    f
}

fn filtered(f: &Font) -> (Font, Vec<String>) {
    let mut warnings = Vec::new();
    let out = apply(f, &mut warnings).unwrap().into_owned();
    (out, warnings)
}

fn layer<'f>(f: &'f Font, name: &str) -> &'f Layer {
    &f.glyph(name).unwrap().layers[0]
}

fn node(f: &Font, name: &str, i: usize) -> (f64, f64) {
    let Shape::Path(p) = &layer(f, name).shapes[0] else { panic!("{name} starts with a path") };
    (p.nodes[i].x, p.nodes[i].y)
}

fn matrices(f: &Font, name: &str) -> Vec<[f64; 6]> {
    layer(f, name).shapes.iter().filter_map(|s| if let Shape::Component(c) = s { Some(c.affine().as_coeffs()) } else { None }).collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn transformations_move_outlines_anchors_and_advances() {
    let run = |options: &str| filtered(&with_filters(letters(), &format!("({{name = transformations; kwargs = {{{options}}};}})"))).0;
    for (options, first, bottom) in [
        ("OffsetX = \"-10\";", (-10.0, 0.0), (90.0, -200.0)),
        ("OffsetY = 51;", (0.0, 51.0), (100.0, -149.0)),
        ("OffsetX = \"-10\"; OffsetY = 51;", (-10.0, 51.0), (90.0, -149.0)),
    ] {
        let f = run(options);
        let anchor = &layer(&f, "a").anchors[1];
        assert_eq!((node(&f, "a", 0), (anchor.x, anchor.y)), (first, bottom), "{options}");
        assert_eq!(matrices(&f, "b")[0], [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], "the base glyph has moved already");
        assert_eq!(layer(&f, "a").width, 350.0);
    }
    // The origin's height stays in place: cap height, half of it, x-height, half of it, baseline.
    for (origin, height) in [(0, 700.0), (1, 350.0), (2, 500.0), (3, 250.0), (4, 0.0)] {
        let f = run(&format!("ScaleX = 50; ScaleY = 50; OffsetX = \"-100\"; Origin = {origin};"));
        let (low, high) = (height * 0.5, height * 0.5 + 150.0);
        assert_eq!((node(&f, "a", 0), node(&f, "a", 2)), ((-100.0, low), (50.0, high)), "origin {origin}");
        assert_eq!(layer(&f, "a").width, 175.0, "an offset does not change the advance");
        let f = run(&format!("Slant = 45; Origin = {origin};"));
        let (x, y) = node(&f, "a", 0);
        assert!(close(x, -height) && close(y, 0.0), "origin {origin}: {x} {y}");
    }
}

#[test]
fn a_component_takes_back_what_its_base_glyph_was_given() {
    let list = "({name = Transformations; exclude = (c); kwargs = {OffsetX = \"-10\"; OffsetY = 51; ScaleX = 50; ScaleY = 50;};})";
    let (f, warnings) = filtered(&with_filters(letters(), list));
    let same = |a: [f64; 6], b: [f64; 6]| a.iter().zip(b).all(|(x, y)| close(*x, y));
    let b = matrices(&f, "b");
    assert_eq!(b[0], [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    assert!(same(b[1], [0.5, 0.0, 0.0, 0.5, -10.0, 51.0]), "`c` was left out, so its component is transformed: {:?}", b[1]);
    assert_eq!(b[2], [1.0, 0.0, 0.0, 1.0, 5.0, -5.0]);
    assert!(same(matrices(&f, "d")[0], [1.0, 0.0, 0.0, -1.0, 0.0, 102.0]), "{:?}", matrices(&f, "d"));
    assert_eq!(node(&f, "c", 1), (300.0, 0.0));
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// Each contour of `name` as drawn, control points included.
#[derive(Default)]
struct Contours(Vec<Vec<(f32, f32)>>);

impl Contours {
    fn add(&mut self, points: &[(f32, f32)]) {
        self.0.last_mut().unwrap().extend(points);
    }
}

impl OutlinePen for Contours {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(vec![(x, y)]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add(&[(x, y)]);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.add(&[(a, b), (x, y)]);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.add(&[(a, b), (c, d), (x, y)]);
    }
    fn close(&mut self) {}
}

fn contours_at(out: &Compiled, name: &str, wght: Option<f32>) -> Vec<Vec<(f32, f32)>> {
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = GlyphId::new(out.glyph_order.iter().position(|n| n == name).unwrap() as u32);
    let location = font.axes().location(wght.map(|w| ("wght", w)));
    let mut pen = Contours::default();
    font.outline_glyphs().get(gid).unwrap().draw(DrawSettings::unhinted(Size::unscaled(), &location), &mut pen).unwrap();
    pen.0
}

/// The lower left corner of each contour, in the order written.
fn corners(contours: &[Vec<(f32, f32)>]) -> Vec<(f32, f32)> {
    contours.iter().map(|c| c.iter().fold((f32::MAX, f32::MAX), |(l, b), p| (l.min(p.0), b.min(p.1)))).collect()
}

fn area(points: &[(f32, f32)]) -> f32 {
    let next = points.iter().cycle().skip(1);
    points.iter().zip(next).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>() / 2.0
}

fn advance(out: &Compiled, name: &str) -> Option<u16> {
    let gid = GlyphId::new(out.glyph_order.iter().position(|n| n == name).unwrap() as u32);
    FontRef::new(&out.bytes).unwrap().hmtx().unwrap().advance(gid)
}

fn both(f: &Font, options: &Options) -> [Compiled; 2] {
    let target = f.default_target().unwrap();
    [Flavour::TrueType, Flavour::Cff].map(|flavour| compile(f, &target, flavour, options).unwrap())
}

fn kept_overlaps() -> Options {
    Options { remove_overlap: false, ..Options::default() }
}

#[test]
fn both_outline_formats_are_built_from_the_transformed_glyphs() {
    let list = "({name = transformations; kwargs = {ScaleX = 50; ScaleY = 50; OffsetY = 20;};})";
    for out in both(&with_filters(letters(), list), &kept_overlaps()) {
        assert_eq!((advance(&out, "a"), advance(&out, "b")), (Some(175), Some(225)));
        // Every glyph is transformed once, the composites through their components too.
        assert_eq!(corners(&contours_at(&out, "b", None)), [(0.0, 20.0), (0.0, 20.0), (5.0, 15.0)]);
    }
}

/// A glyph's name, code point, and the width and shapes of its two layers.
type TwoLayers<'a> = (&'a str, u32, [(f64, Vec<Shape>); 2]);

/// Thin (`wght` 100) and Black (900), each glyph given by its two layers' widths and shapes.
fn two_masters(glyphs: Vec<TwoLayers<'_>>) -> Font {
    let mut f = Font::new("Two Masters");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, wght: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![wght]), ..Master::default() };
    f.masters = Arc::new(vec![master("thin", 100.0), master("black", 900.0)]);
    let glyphs = glyphs.into_iter().map(|(name, code, layers)| {
        let mut g = Glyph::new(name);
        g.unicodes = vec![code];
        g.layers = ["thin", "black"].iter().zip(layers).map(|(id, (width, shapes))| Layer { shapes, ..Layer::new(*id, width) }).collect();
        Arc::new(g)
    });
    f.glyphs = GlyphTable::from_glyphs(glyphs.collect());
    // Without its class the instance is 400, which would put wght 400 at 500.
    let class = Some(StyleClass::Number(500.0));
    f.instances =
        Arc::new(vec![Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), weight_class: class, ..Instance::default() }]);
    f
}

#[test]
fn an_instance_and_a_variable_font_are_transformed_once() {
    let square = |w: f64| (w + 100.0, vec![rect(0.0, 0.0, w, 700.0)]);
    let f = two_masters(vec![("a", 0x61, [square(100.0), square(300.0)])]);
    let f = with_filters(f, "({name = transformations; kwargs = {ScaleX = 50; OffsetX = 10;};})");
    let widest = |contours: Vec<Vec<(f32, f32)>>| contours[0].iter().fold(0.0_f32, |w, p| w.max(p.0));
    let medium = compile(&f, &Target::Instance(0), Flavour::TrueType, &Options::default()).unwrap();
    assert_eq!((widest(contours_at(&medium, "a", None)), advance(&medium, "a")), (110.0, Some(150)));
    let built = compile_variable(&f, None, &Options::default(), &VariableOptions::default()).unwrap().compiled;
    assert_eq!([100.0, 500.0, 900.0].map(|w| widest(contours_at(&built, "a", Some(w)))), [60.0, 110.0, 160.0]);
}

#[test]
fn the_filters_run_once_and_the_others_stay_listed() {
    let list = "({name = flattenComponents;}, {name = transformations; kwargs = {OffsetX = 10;};}, {name = dottedCircle; pre = 1;})";
    let (once, _) = filtered(&with_filters(letters(), list));
    let left = once.info.user_data.get(FILTERS_KEY).unwrap().as_array().unwrap();
    let names: Vec<&str> = left.items.iter().map(|e| e.as_dict().unwrap().get("name").unwrap().as_str().unwrap()).collect();
    assert_eq!(names, ["flattenComponents"]);
    assert!(matches!(apply(&once, &mut Vec::new()).unwrap(), Cow::Borrowed(_)));
    let nothing = with_filters(letters(), "({name = transformations;})");
    assert_eq!(filtered(&nothing).0.glyphs, nothing.glyphs, "options that change nothing");
}

#[test]
fn filters_with_unusable_options_are_reported_and_change_nothing() {
    for (entry, why) in [
        ("name = transformations; kwargs = {Origin = 5;};", "Origin is 5"),
        ("name = transformations; kwargs = {Skew = 5;};", "no option `Skew`"),
        ("name = transformations; kwargs = {ScaleX = wide;};", "ScaleX is not a number"),
        ("name = transformations; kwargs = {ScaleX = 0;};", "out of range"),
        ("name = transformations; kwargs = {OffsetX = 1e300;};", "out of range"),
        ("name = transformations; kwargs = (1);", "not a dictionary"),
        ("name = transformations; args = (10);", "by name"),
        ("name = transformations; include = (a); exclude = (b);", "both an include and an exclude"),
        ("name = sortContours; include = a;", "not a list"),
        ("name = dottedCircle; kwargs = {dots = 0;};", "dots is 0"),
        ("name = dottedCircle; kwargs = {dots = 2.5;};", "dots is 2.5"),
        ("name = dottedCircle; kwargs = {margin = 250;};", "no room"),
        ("name = removeOverlaps;", "removeOverlaps"),
        ("name = cubicToQuadratic;", "cubicToQuadratic"),
        ("name = explodeColorLayerGlyphs;", "explodeColorLayerGlyphs"),
        ("name = explicitClosingLine;", "explicitClosingLine"),
        ("name = MyFilter;", "MyFilter"),
        ("name = sortContours; namespace = my.filters;", "only the built-in filters"),
    ] {
        let before = letters();
        let (after, warnings) = filtered(&with_filters(before.clone(), &format!("({{{entry}}})")));
        assert_eq!(warnings.len(), 1, "{entry}: {warnings:?}");
        assert!(warnings[0].contains(why), "{entry}: {warnings:?}");
        assert_eq!(after.glyphs, before.glyphs, "{entry}");
    }
    let known = "({name = eraseOpenCorners; namespace = glyphsLib.filters;}, {name = cornerComponents; namespace = glyphsLib.filters;}, \
                 {name = propagateAnchors;}, {name = \"Decompose Components\";}, {name = reverseContourDirection;})";
    assert!(filtered(&with_filters(letters(), known)).1.is_empty());
    // Points moved out of the range a font can hold are an error, not a broken font.
    let far = with_filters(letters(), "({name = transformations; kwargs = {OffsetX = 999999;};})");
    assert!(apply(&far, &mut Vec::new()).is_err());
}

#[test]
<<<<<<< HEAD
fn a_stem_hint_stored_as_a_position_goes_with_the_transformation() {
    let mut f = letters();
    let hint = |text: &str| Hint::new(Family::Glyphs, parse_value(text).unwrap());
    f.glyph_mut("a").unwrap().layers[0].info.hints =
        vec![hint("{place = (0, 300); type = Stem;}"), hint("{origin = (0, 0); target = (0, 1); type = Stem;}")];
    let (f, _) = filtered(&with_filters(f, "({name = transformations; kwargs = {OffsetX = 10;};})"));
    assert_eq!(layer(&f, "a").info.hints.len(), 1, "a hint attached to nodes follows them");
||||||| merged common ancestors
fn a_stem_hint_stored_as_a_position_goes_with_the_transformation() {
    let mut f = letters();
    let hint = |text: &str| Hint { family: Family::Glyphs, value: parse_value(text).unwrap() };
    f.glyph_mut("a").unwrap().layers[0].info.hints =
        vec![hint("{place = (0, 300); type = Stem;}"), hint("{origin = (0, 0); target = (0, 1); type = Stem;}")];
    let (f, _) = filtered(&with_filters(f, "({name = transformations; kwargs = {OffsetX = 10;};})"));
    assert_eq!(layer(&f, "a").info.hints.len(), 1, "a hint attached to nodes follows them");
=======
fn what_a_drawing_keeps_as_positions_goes_with_the_transformation() {
    let hint = |text: &str| Hint { family: Family::Glyphs, value: parse_value(text).unwrap() };
    let run = |options: &str| {
        let mut f = letters();
        {
            let mut a = f.glyph_mut("a").unwrap();
            a.layers[0].info.hints = vec![hint("{place = (0, 300); type = Stem;}"), hint("{origin = (0, 0); target = (0, 1); type = Stem;}")];
            let Shape::Path(p) = &mut a.layers[0].shapes[0] else { panic!("not a path") };
            p.nodes[0].info.hoi = Hoi(vec![HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 40.0, y: 60.0 } }]);
        }
        let (f, _) = filtered(&with_filters(f, &format!("({{name = transformations; kwargs = {{{options}}};}})")));
        let a = layer(&f, "a");
        let Shape::Path(p) = &a.shapes[0] else { panic!("not a path") };
        (a.info.hints.clone(), p.nodes[0].info.hoi.get("wght").cloned())
    };
    let (hints, curve) = run("OffsetX = 10; ScaleX = 50;");
    assert_eq!((hints.len(), hint_place::get(&hints[0])), (2, Some((10.0, 150.0))));
    assert_eq!(curve, Some(HoiCurve::Point { x: 30.0, y: 60.0 }));
    // The stem no longer stands upright; a hint attached to nodes follows them.
    let (hints, _) = run("Slant = 10;");
    assert_eq!(hints, [hint("{origin = (0, 0); target = (0, 1); type = Stem;}")]);
>>>>>>> e40686b
}

/// `a` and `c` with the outline widths and anchors of ufo2ft's `DottedCircleTest.ufo`, and its two marks.
fn marked() -> Font {
    let mut f = Font::new("Circle Sans");
    f.source.format = SourceFormat::Ufo;
    draw(&mut f, "a", 600.0, vec![rect(80.0, -14.0, 503.0, 529.0)], &[("top", 346.0, 546.0), ("bottom", 289.0, -11.0)]);
    draw(&mut f, "c", 487.0, vec![rect(51.0, -14.0, 462.0, 529.0)], &[("bottom", 273.0, -24.0), ("ogonek", 300.0, 0.0)]);
    draw(&mut f, "acutecomb", 0.0, vec![rect(-90.0, 586.0, 95.0, 751.0)], &[("_top", 0.0, 503.0)]);
    draw(&mut f, "dotbelowcomb", 0.0, vec![rect(-52.0, -175.0, 52.0, -71.0)], &[("_bottom", 0.0, 0.0)]);
    f.glyph_mut("acutecomb").unwrap().unicodes = vec![0x301];
    f.glyph_mut("dotbelowcomb").unwrap().unicodes = vec![0x323];
    f
}

const DOTTED: &str = "({name = dottedCircle; pre = 1;})";

fn anchors(f: &Font, name: &str) -> Vec<(String, f64, f64)> {
    layer(f, name).anchors.iter().map(|a| (a.name.clone(), a.x, a.y)).collect()
}

#[test]
fn a_dotted_circle_is_drawn_with_an_anchor_for_every_mark() {
    let (f, warnings) = filtered(&with_filters(marked(), DOTTED));
    assert!(warnings.is_empty(), "{warnings:?}");
    let circle = f.glyph("uni25CC").unwrap();
    assert_eq!((circle.unicodes.as_slice(), circle.layers[0].shapes.len()), (&[0x25CC][..], 12));
    assert_eq!(circle.layers[0].width.floor(), 688.0);
    // No mark attaches to `ogonek`.
    assert_eq!(anchors(&f, "uni25CC"), [("top".to_string(), 563.0, 546.0), ("bottom".to_string(), 464.0, -17.0)]);
    // An empty font gets one as well, under the older name of the filter too.
    for name in ["dottedCircle", "DottedCircleFilter"] {
        let (f, _) = filtered(&with_filters(Font::new("Empty"), &format!("({{name = {name}; pre = 1;}})")));
        assert_eq!(layer(&f, "uni25CC").shapes.len(), 12, "{name}");
    }
}

/// The glyphs of the mark-to-base lookups' base coverages.
fn mark_bases(out: &Compiled) -> Vec<String> {
    let font = FontRef::new(&out.bytes).unwrap();
    let list = font.gpos().unwrap().lookup_list().unwrap();
    let mut bases = Vec::new();
    for lookup in list.lookups().iter() {
        if let PositionSubtables::MarkToBase(subtables) = lookup.unwrap().subtables().unwrap() {
            for t in subtables.iter() {
                bases.extend(t.unwrap().base_coverage().unwrap().iter().map(|g| out.glyph_order[usize::from(g.to_u16())].clone()));
            }
        }
    }
    bases.sort();
    bases.dedup();
    bases
}

#[test]
fn marks_attach_to_the_dotted_circle_of_a_ufo_that_states_glyph_classes() {
    let mut f = marked();
    for (name, class) in [("a", "base"), ("c", "base"), ("acutecomb", "mark"), ("dotbelowcomb", "mark")] {
        f.glyph_mut(name).unwrap().info.opentype_category = Some(class.into());
    }
    let f = with_filters(f, DOTTED);
    let out = compile_ttf(&f, &Options::default()).unwrap();
    assert_eq!(mark_bases(&out), ["a", "c", "uni25CC"]);
    let font = FontRef::new(&out.bytes).unwrap();
    let gid = font.charmap().map(CIRCLE).unwrap();
    let classes = font.gdef().unwrap().glyph_class_def().unwrap().unwrap();
    assert_eq!(classes.get(GlyphId16::new(gid.to_u32() as u16)), 1);
    let planned = plan::plan(&f, &f.default_target().unwrap(), Flavour::TrueType, &Options::default()).unwrap();
    assert_eq!(planned.glyph_order, out.glyph_order);
}

#[test]
fn a_dotted_circle_of_the_font_keeps_its_drawing_and_its_anchors() {
    let mut f = marked();
    draw(&mut f, "circle", 500.0, vec![rect(0.0, 0.0, 100.0, 100.0)], &[("top", 250.0, 600.0)]);
    f.glyph_mut("circle").unwrap().unicodes = vec![CIRCLE];
    let (out, _) = filtered(&with_filters(f.clone(), DOTTED));
    assert!(out.glyph("uni25CC").is_none());
    assert_eq!(layer(&out, "circle").shapes, layer(&f, "circle").shapes);
    let found = anchors(&out, "circle");
    assert_eq!((found[0].clone(), found[1].0.as_str(), found.len()), (("top".to_string(), 250.0, 600.0), "bottom", 2));

    f.glyph_mut("circle").unwrap().export = false;
    let (out, _) = filtered(&with_filters(f.clone(), DOTTED));
    assert_eq!(out.glyphs, f.glyphs, "one that does not export is left alone");

    let mut taken = marked();
    draw(&mut taken, "uni25CC", 500.0, Vec::new(), &[]);
    let (out, warnings) = filtered(&with_filters(taken.clone(), DOTTED));
    assert_eq!(out.glyphs, taken.glyphs);
    assert!(warnings.iter().any(|w| w.contains("without the code point")), "{warnings:?}");
}

/// `x`: three squares out of order. `y`: a square to the right and `x` as a component.
fn unsorted() -> Font {
    let mut f = Font::new("Order Sans");
    f.source.format = SourceFormat::Ufo;
    let square = |x: f64, y: f64| rect(x, y, x + 50.0, y + 50.0);
    draw(&mut f, "x", 600.0, vec![square(200.0, 0.0), square(100.0, 300.0), square(100.0, 0.0)], &[]);
    let x = component("x", [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    draw(&mut f, "y", 600.0, vec![square(400.0, 100.0), square(300.0, 100.0), x], &[]);
    f
}

#[test]
fn contours_are_sorted_by_their_boxes() {
    let sorted = [(100.0, 0.0), (100.0, 300.0), (200.0, 0.0)];
    let all = [(100.0, 0.0), (100.0, 300.0), (200.0, 0.0), (300.0, 100.0), (400.0, 100.0)];
    let last = with_filters(unsorted(), "({name = sortContours; include = (y);})");
    for options in [kept_overlaps(), Options::default()] {
        for out in both(&last, &options) {
            assert_eq!(corners(&contours_at(&out, "y", None)), all, "sorted after `x` is drawn in");
            assert!(!out.warnings.iter().any(|w| w.contains("sortContours")), "{:?}", out.warnings);
        }
    }
    for out in both(&last, &kept_overlaps()) {
        assert_eq!(corners(&contours_at(&out, "x", None)), [(200.0, 0.0), (100.0, 300.0), (100.0, 0.0)], "not in the list");
    }
    // Before components are drawn in, only a glyph's own contours are sorted.
    for out in both(&with_filters(unsorted(), "({name = sortContours; pre = 1;})"), &kept_overlaps()) {
        assert_eq!(corners(&contours_at(&out, "x", None)), sorted);
        assert_eq!(corners(&contours_at(&out, "y", None)), [(300.0, 100.0), (400.0, 100.0), (100.0, 0.0), (100.0, 300.0), (200.0, 0.0)]);
        assert_eq!(out.warnings.iter().filter(|w| w.contains("`y` has components, which the sortContours filter")).count(), 1);
    }
}

#[test]
fn every_master_of_a_variable_font_is_sorted_as_the_default_one() {
    // In Black the two squares have changed sides.
    let shapes = |first: f64, second: f64| (600.0, vec![rect(first, 0.0, first + 50.0, 50.0), rect(second, 0.0, second + 80.0, 80.0)]);
    let f = two_masters(vec![("x", 0x78, [shapes(300.0, 100.0), shapes(100.0, 400.0)])]);
    for pre in ["", "pre = 1;"] {
        let f = with_filters(f.clone(), &format!("({{name = sortContours; {pre}}})"));
        for flavour in [VarFlavour::TrueType, VarFlavour::Cff2] {
            let options = VariableOptions { flavour, ..VariableOptions::default() };
            let built = compile_variable(&f, None, &Options::default(), &options).unwrap().compiled;
            let at = |w: f32| corners(&contours_at(&built, "x", Some(w)));
            assert_eq!((at(100.0), at(900.0)), (vec![(100.0, 0.0), (300.0, 0.0)], vec![(400.0, 0.0), (100.0, 0.0)]), "{pre} {flavour:?}");
        }
    }
}

#[test]
fn the_reverse_filter_turns_contours_round() {
    let areas = |out: &Compiled, name: &str| -> Vec<bool> { contours_at(out, name, None).iter().map(|c| area(c) > 0.0).collect() };
    let plain = both(&unsorted(), &kept_overlaps());
    // Last: the final contours of `y`, `x`'s among them, and not `x`. First: `y`'s own contours only.
    for (list, turned) in [
        ("({name = reverseContourDirection; include = (y);})", [true, true, true, true, true]),
        ("({name = reverseContourDirection; include = (y); pre = 1;})", [true, true, false, false, false]),
    ] {
        for (out, plain) in both(&with_filters(unsorted(), list), &kept_overlaps()).iter().zip(&plain) {
            assert_eq!(areas(out, "x"), areas(plain, "x"), "{list}");
            let changed: Vec<bool> = areas(out, "y").iter().zip(areas(plain, "y")).map(|(a, b)| *a != b).collect();
            assert_eq!(changed, turned, "{list}");
        }
    }
}

/// The UFO `name` of ufo2ft's test data; `None` when the corpus is not fetched.
fn reference_ufo(name: &str) -> Option<Font> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/ufo2ft/tests/data").join(name);
    if !root.is_dir() {
        eprintln!("skipped: corpus not fetched");
        return None;
    }
    let mut files = glyphcraft_io_ufo::Files::new();
    let mut folders = vec![root.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.insert(path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read(&path).unwrap());
            }
        }
    }
    Some(glyphcraft_io_ufo::ufo::read(&files).unwrap())
}

#[test]
fn the_reference_ufos_give_the_values_of_their_tests() {
    if let Some(f) = reference_ufo("DottedCircleTest.ufo") {
        let (f, _) = filtered(&with_filters(f, DOTTED));
        assert_eq!((layer(&f, "uni25CC").shapes.len(), layer(&f, "uni25CC").width.floor()), (12, 688.0));
        let mut found = anchors(&f, "uni25CC");
        found.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(found, [("bottom".to_string(), 464.0, -17.0), ("top".to_string(), 563.0, 546.0)]);
    }
    if let Some(f) = reference_ufo("ContourOrderTest.ufo") {
        let out = compile_ttf(&f, &kept_overlaps()).unwrap();
        let first = [(41.0, -187.0), (41.0, 19.0), (41.0, 210.0), (41.0, 402.0), (41.0, 593.0), (166.0, 160.0), (228.0, 211.0), (248.0, -187.0)];
        assert_eq!(corners(&contours_at(&out, "uniFFFC", None))[..first.len()], first);
    }
}
