#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
//! Static instances between the masters of a font with an incompatible glyph (`left_out`).

use std::sync::Arc;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::plist::{Array, Value};
use glyphcraft_model::{Axis, Component, Features, Glyph, GlyphTable, Instance, Layer, Master, Param, Path, PerAxis, Snippet};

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
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    f.masters = Arc::new(vec![
        Master { id: "thin".into(), name: "Thin".into(), location: PerAxis::as_read(vec![100.0]), ..Master::default() },
        Master { id: "black".into(), name: "Black".into(), location: PerAxis::as_read(vec![900.0]), ..Master::default() },
    ]);
    f.instances = Arc::new(vec![Instance { name: "Medium".into(), location: PerAxis::as_read(vec![500.0]), ..Instance::default() }]);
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
fn feature_code_that_reads_a_glyph_left_out_stops_the_instance() {
    let coded = |code: &str| {
        let mut f = with(list("Remove Glyphs", &["o", "c", "d"]));
        f.features =
            Arc::new(Features { features: vec![Snippet { name: "ss01".into(), code: code.into(), ..Snippet::default() }], ..Features::default() });
        f
    };
    assert_made(&coded("pos a ${a:width};"), "a token of another glyph");
    assert_refused(&coded("pos a ${o:width};"), &Options::default(), "a token of the glyph");
    assert_made(&coded("sub a by o;"), "a rule that names the glyph goes with it");
}

/// [`font`] with the export flag of `o` off and `params` added.
fn hidden(params: &[Param]) -> Font {
    let mut f = font();
    f.glyph_mut("o").unwrap().export = false;
    Arc::make_mut(&mut f.info).params.0.extend(params.iter().cloned());
    f
}

/// The static instance, the variable font and both of their checks agree about a glyph whose own
/// export flag is off: it stops them when it reaches the output, and only then.
#[test]
fn an_incompatible_glyph_that_does_not_export_stops_what_it_reaches() {
    let export = |items: &[&str]| list("Export Glyphs", items);
    let keep = |items: &[&str]| list("Keep Glyphs", items);
    let remove = |items: &[&str]| list("Remove Glyphs", items);
    let variable = |f: &Font| crate::var::compile_variable(f, None, &Options::default(), &crate::var::VariableOptions::default());
    let listed = |f: &Font| crate::var::incompatible_glyphs(f, None).unwrap().into_iter().map(|(g, _)| g).collect::<Vec<_>>();

    for (case, params) in [
        ("nothing uses it", vec![remove(&["c", "d"])]),
        ("Keep Glyphs exports nothing by itself", vec![keep(&["a", "o"])]),
        ("added, then not kept", vec![export(&["o"]), keep(&["a"])]),
        ("added, then removed", vec![export(&["o"]), remove(&["o", "c", "d"])]),
        ("its components are dropped", vec![remove(&["export=0"])]),
    ] {
        let f = hidden(&params);
        assert_made(&f, case);
        assert!(listed(&f).is_empty(), "{case}");
        variable(&f).unwrap_or_else(|e| panic!("{case}: {e}"));
    }
    // One that is only drawn in others is named with a glyph that is built from it.
    let drawn = "o (left out, but c is built from it)";
    for (case, params, named) in [
        ("added by Export Glyphs", vec![export(&["o"]), remove(&["c", "d"])], "o"),
        ("added by a query about the masters", vec![export(&["mastersCompatible=0"]), remove(&["c", "d"])], "o"),
        ("added and kept", vec![export(&["o"]), keep(&["a", "o"])], "o"),
        ("a component", vec![remove(&["d"])], drawn),
        ("a component of a component", vec![remove(&["c"])], drawn),
    ] {
        let f = hidden(&params);
        assert_refused(&f, &Options::default(), case);
        assert_eq!(listed(&f), ["o"], "{case}");
        let e = variable(&f).err().unwrap_or_else(|| panic!("{case}: the variable font was built"));
        assert!(matches!(&e, CompileError::Incompatible(names) if names == named), "{case}: {e}");
    }
}

#[test]
fn a_token_that_reads_an_incompatible_glyph_that_does_not_export_stops_the_instance() {
    let mut coded = hidden(&[list("Remove Glyphs", &["c", "d"])]);
    coded.features = Arc::new(Features {
        features: vec![Snippet { name: "ss01".into(), code: "pos a ${o:width};".into(), ..Snippet::default() }],
        ..Features::default()
    });
    assert_refused(&coded, &Options::default(), "feature code");
    let named = hidden(&[list("Remove Glyphs", &["c", "d"]), Param::new("description", Value::String("{{{o:width}}} wide".into()))]);
    assert_refused(&named, &Options::default(), "a name");
}

/// A component pinned to one master draws the same in every master, so its glyph is not interpolated.
#[test]
fn a_pinned_component_does_not_need_its_glyph_interpolated() {
    let mut f = hidden(&[]);
    for layer in &mut f.glyph_mut("c").unwrap().layers {
        let Shape::Component(c) = &mut layer.shapes[0] else { panic!("no component") };
        c.info.master_id = Some("thin".into());
    }
    assert_made(&f, "pinned");
    assert!(crate::var::incompatible_glyphs(&f, None).unwrap().is_empty());
}

#[test]
fn an_instance_on_a_master_takes_the_masters_drawing() {
    let mut f = hidden(&[list("Export Glyphs", &["o"])]);
    Arc::make_mut(&mut f.instances)[0].location = PerAxis::as_read(vec![100.0]);
    let order = made(&f, &Options::default()).unwrap();
    assert!(["o", "c", "d"].iter().all(|name| order.iter().any(|g| g == name)), "{order:?}");
    assert!(incompatible_at(&f, &Target::Instance(0), &Options::default()).unwrap().is_empty());
}

/// The document of Generate Instances holds every glyph, so a glyph that does not export takes its
/// nearest layer there, with a note.
#[test]
fn an_instance_document_keeps_an_incompatible_glyph_that_does_not_export() {
    let options = glyphcraft_interp::InterpOptions::default();
    let (out, notes) = crate::hinted_instance_font(&hidden(&[]), None, 0, &options).unwrap();
    assert!(out.glyph("o").is_some() && notes.iter().any(|n| n.contains("`o`")), "{notes:?}");
    assert!(crate::hinted_instance_font(&font(), None, 0, &options).is_err(), "an exporting one is refused");
}

/// The glyph data of the document say what alignment places: beside a mark without anchors it places nothing, so the width stays
/// as stored, where a letter follows its left-out neighbour.
#[test]
fn an_instance_document_goes_by_the_glyph_data_of_its_font() {
    let mut f = hidden(&[]);
    let after = |x: f64| Shape::Component(Component::new("zorb", x, 0.0));
    f.glyphs.push(Glyph::clone(&glyph("zorb", 0xE100, [(200.0, vec![rect(160.0)]), (200.0, vec![rect(160.0)])])));
    f.glyphs.push(Glyph::clone(&glyph("azorb", 0xE101, [(500.0, vec![uses("a"), after(300.0)]), (700.0, vec![uses("a"), after(500.0)])])));
    glyphcraft_interp::sources::set_inactive(&mut f.glyph_mut("a").unwrap().layers[1], true);
    let xml: &[u8] = br#"<glyphData><glyph unicode="E100" name="zorb" category="Mark" subCategory="Nonspacing" description="Z"/></glyphData>"#;
    let marks = Arc::new(GlyphData::with_custom_files(&[xml]).unwrap());
    let width = |data: Option<&Arc<GlyphData>>| {
        let (out, _) = crate::hinted_instance_font(&f, data, 0, &glyphcraft_interp::InterpOptions::default()).unwrap();
        out.glyph("azorb").unwrap().layers[0].width
    };
    assert_eq!((width(None), width(Some(&marks))), (500.0, 600.0));
}

/// The glyphs with a path that goes astray on the way to the instance, as its export draws them, and in the variable font.
fn astray(f: &Font) -> [Vec<String>; 2] {
    let prepared = crate::prepare_source(f, &mut Vec::new());
    let found = astray_at(f, &prepared, &Target::Instance(0), &Options::default()).unwrap();
    let variable = crate::var::astray_paths(f, None).unwrap();
    [found, variable].map(|list| list.into_iter().map(|path| path.glyph).collect())
}

/// [`font`] with an `o` that joins and runs the other way round in Black, exported or not.
fn turned(exports: bool) -> Font {
    let mut f = font();
    let mut back = Path::rect(0.0, 0.0, 300.0, 700.0);
    back.reverse();
    {
        let mut o = f.glyph_mut("o").unwrap();
        o.export = exports;
        o.layers[0].shapes = vec![rect(200.0)];
        o.layers[1].shapes = vec![Shape::Path(back)];
    }
    f
}

/// A path counts in the glyphs an export draws, as it draws them: not that of a glyph nothing uses, nor where a component
/// is pinned to one master, whose drawing then is the same in all.
#[test]
fn a_path_goes_astray_where_an_export_draws_it() {
    assert_eq!(astray(&turned(true)), [["o"], ["o"]]);
    let mut f = turned(false);
    assert_eq!(astray(&f), [["o"], ["o"]], "drawn in c");
    let pin = |f: &mut Font, layer: usize, to: &str| {
        let mut glyph = f.glyph_mut("c").unwrap();
        let Shape::Component(c) = &mut glyph.layers[layer].shapes[0] else { panic!("no component") };
        c.info.master_id = Some(to.into());
    };
    pin(&mut f, 0, "thin");
    pin(&mut f, 1, "thin");
    assert_eq!(astray(&f), [[""; 0]; 2], "pinned");
    pin(&mut f, 0, "black");
    assert_eq!(astray(&f), [["c"], ["c"]], "pinned to the other master in one of them");
}

/// A designspace rule swaps the drawings of two glyphs in an instance: what counts is the glyph the drawing ends up in.
#[test]
fn a_path_goes_astray_under_the_name_a_rule_gives_it() {
    let mut f = turned(false);
    f.source.format = glyphcraft_model::SourceFormat::Designspace;
    let rule = r#"<designspace format="5.0"><rules><rule name="s"><conditionset/><sub name="a" with="o"/></rule></rules></designspace>"#;
    let family = glyphcraft_model::Family::Designspace;
    f.glyphs = GlyphTable::from_glyphs(f.glyphs.iter().filter(|g| g.name.len() == 1 && "ao".contains(g.name.as_str())).cloned().collect());
    assert_eq!(astray(&f)[0], [""; 0], "nothing draws o");
    Arc::make_mut(&mut f.extra).push(family, "document", Value::String(rule.into()));
    assert_eq!(astray(&f)[0], ["o"], "a has the drawing of o");
    for (name, exports) in [("a", false), ("o", true)] {
        f.glyph_mut(name).unwrap().export = exports;
    }
    assert_eq!(astray(&f)[0], [""; 0], "o has the drawing of a");
}
