#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
//! Static instances between the masters of a font with an incompatible glyph (`left_out`).

use std::sync::Arc;

use glyphcraft_model::plist::{Array, Value};
use glyphcraft_model::{Axis, Component, Features, Glyph, GlyphTable, Instance, Layer, Master, Param, Path, Snippet};

use super::*;
use crate::{Flavour, compile, plan};

fn rect(w: f64) -> Shape {
    Shape::Path(Path::rect(0.0, 0.0, w, 700.0))
}

fn uses(base: &str) -> Shape {
    Shape::Component(Component::new(base, 0.0, 0.0))
}

fn glyph(name: &str, unicode: u32, [thin, black]: [(f64, Vec<Shape>); 2]) -> Arc<Glyph> {
    let layer = |master: &str, (width, shapes): (f64, Vec<Shape>)| {
        let mut l = Layer::new(master, width);
        l.shapes = shapes;
        l
    };
    let mut g = Glyph::new(name);
    g.unicodes = vec![unicode];
    g.layers = vec![layer("thin", thin), layer("black", black)];
    Arc::new(g)
}

/// Thin (100) and Black (900) with an instance in the middle: `a`, the incompatible `o`, `c` made of
/// `o`, and `d` made of `c`.
fn font() -> Font {
    let mut f = Font::new("Left Out");
    f.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: vec![100.0], ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: vec![900.0], ..Master::default() },
    ]);
    f.instances = Arc::new(vec![Instance { name: "Medium".into(), location: vec![500.0], ..Instance::default() }]);
    f.glyphs = GlyphTable::from_glyphs(vec![
        glyph("a", 0x61, [(300.0, vec![rect(100.0)]), (500.0, vec![rect(300.0)])]),
        glyph("o", 0x6F, [(300.0, vec![rect(200.0)]), (700.0, vec![rect(600.0), rect(10.0)])]),
        glyph("c", 0x63, [(300.0, vec![uses("o")]), (700.0, vec![uses("o")])]),
        glyph("d", 0x64, [(300.0, vec![uses("c")]), (700.0, vec![uses("c")])]),
    ]);
    f
}

fn list(name: &str, items: &[&str]) -> Param {
    Param::new(name, Value::Array(Array { items: items.iter().map(|s| Value::String((*s).into())).collect(), ..Default::default() }))
}

fn with(param: Param) -> Font {
    let mut f = font();
    Arc::make_mut(&mut f.info).params.0.push(param);
    f
}

/// What the compile gives at the instance: the glyph order, or the error. The plan (Check Export)
/// has to agree.
fn made(f: &Font, options: &Options) -> Result<Vec<String>, CompileError> {
    let target = Target::Instance(0);
    let planned = plan::plan(f, &target, Flavour::TrueType, options);
    let out = compile(f, &target, Flavour::TrueType, options);
    assert_eq!(planned.is_ok(), out.is_ok(), "{:?} {:?}", planned.err(), out.as_ref().err());
    out.map(|c| c.glyph_order)
}

fn assert_made(f: &Font, case: &str) {
    let order = made(f, &Options::default()).unwrap_or_else(|e| panic!("{case}: {e}"));
    assert!(order.iter().any(|g| g == "a") && !order.iter().any(|g| g == "o"), "{case}: {order:?}");
    assert!(incompatible_at(f, &Target::Instance(0), &Options::default()).unwrap().is_empty(), "{case}");
}

fn assert_refused(f: &Font, options: &Options, case: &str) {
    let e = made(f, options).expect_err(case);
    assert!(matches!(&e, CompileError::Interp(InterpError::Incompatible { glyph, .. }) if glyph == "o"), "{case}: {e}");
    let stopping: Vec<String> = incompatible_at(f, &Target::Instance(0), options).unwrap().into_iter().map(|(g, _)| g).collect();
    assert_eq!(stopping, ["o"], "{case}");
}

#[test]
fn an_incompatible_glyph_the_lists_leave_out_does_not_stop_the_instance() {
    assert_made(&with(list("Remove Glyphs", &["o", "c", "d"])), "removed");
    assert_made(&with(list("Keep Glyphs", &["a"])), "not kept");
    let mut own = font();
    Arc::make_mut(&mut own.instances)[0].params.0.push(list("Remove Glyphs", &["o", "c", "d"]));
    assert_made(&own, "removed by the instance");
    // The instance font has one layer of each glyph; the query is about the font's masters.
    assert_made(&with(list("Remove Glyphs", &["mastersCompatible=0", "c", "d"])), "removed by a query");
    // The compiler takes the stored widths, so a metrics key does not read the glyph.
    let mut keyed = with(list("Remove Glyphs", &["o", "c", "d"]));
    keyed.glyph_mut("a").unwrap().info.metrics_keys.left = Some("o".into());
    assert_made(&keyed, "named by a metrics key");
}

#[test]
fn an_incompatible_glyph_the_export_needs_stops_the_instance() {
    let options = Options::default();
    assert_refused(&font(), &options, "exported");
    assert_refused(&with(list("Remove Glyphs", &["o", "d"])), &options, "base of an exported glyph");
    assert_refused(&with(list("Remove Glyphs", &["o", "c"])), &options, "base of the base of an exported glyph");
    let removed = with(list("Remove Glyphs", &["o", "c", "d"]));
    assert_refused(&removed, &Options { subset: false, ..Options::default() }, "lists not applied");
}

#[test]
fn feature_code_that_reads_or_names_a_glyph_left_out_stops_the_instance() {
    let coded = |code: &str| {
        let mut f = with(list("Remove Glyphs", &["o", "c", "d"]));
        f.features =
            Arc::new(Features { features: vec![Snippet { name: "ss01".into(), code: code.into(), ..Snippet::default() }], ..Features::default() });
        f
    };
    assert_made(&coded("pos a ${a:width};"), "a token of another glyph");
    assert_refused(&coded("pos a ${o:width};"), &Options::default(), "a token of the glyph");
    let e = made(&coded("sub a by o;"), &Options::default()).unwrap_err();
    assert!(matches!(e, CompileError::Features(_)), "{e}");
}
