//! The glyph and outline fixes of the audit (M12.62): the fix commands of their own and the layer
//! steps of `audit.fix` that call them. Fixtures are built in code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Glyph, Layer, Shape, Transform};
use glyphcraft_model::PerAxis;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn line(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y})
}

fn curve(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y, "type": "curve"})
}

fn off(x: f64, y: f64) -> Value {
    json!({"x": x, "y": y, "type": "offcurve"})
}

fn add(s: &mut Session, glyph: &str, nodes: Value) {
    run(s, "path.addPath", json!({"glyph": glyph, "nodes": nodes, "closed": true}));
}

fn count(doc: &Value, check: &str) -> usize {
    doc["results"].as_array().unwrap().iter().filter(|r| r["check"] == check).count()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// The on-curve and off-curve coordinates of the first path of `glyph`'s first layer.
fn coords(s: &Session, glyph: &str) -> Vec<(f64, f64)> {
    let font = s.font().unwrap();
    match font.glyph(glyph).unwrap().layers[0].shapes.first() {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| (n.x, n.y)).collect(),
        _ => panic!("{glyph} has no path"),
    }
}

/// Runs `check` alone on `glyph` (all glyphs when `None`), fixes it with `audit.fix` and returns
/// the fix's result after checking that the check is silent, that `command` made the first
/// change and that the whole fix is one undo step.
fn fix_one(s: &mut Session, check: &str, glyph: Option<&str>, command: &str) -> Value {
    let mut select = json!({"profile": "strict", "checks": [check]});
    if let Some(g) = glyph {
        select["glyphs"] = json!([g]);
    }
    let doc = run(s, "audit.run", select.clone());
    assert!(count(&doc, check) >= 1, "{check}: the fixture is reported: {doc}");
    let steps = undo_steps(s);
    let mut p = select.clone();
    p["safeOnly"] = json!(false);
    let r = run(s, "audit.fix", p);
    assert_eq!(r["applied"][0]["command"], json!(command), "{check}: {r}");
    assert_eq!(count(&r["remaining"], check), 0, "{check}: reported after the fix: {r}");
    assert_eq!(undo_steps(s), steps + 1, "{check}: one undo step");
    let again = run(s, "audit.run", select);
    assert_eq!(count(&again, check), 0, "{check}: silent on a new run: {again}");
    r
}

/// A square whose bottom edge runs 10 units past the right edge and turns back to it, leaving a
/// small loop outside the corner at (100, 0).
fn open_corner(s: &mut Session, glyph: &str) {
    add(s, glyph, json!([line(0.0, 0.0), line(110.0, 0.0), line(100.0, -10.0), line(100.0, 100.0), line(0.0, 100.0)]));
}

#[test]
fn path_erase_open_corners_trims_the_loop_to_one_corner_node() {
    let mut s = Session::with_document();
    open_corner(&mut s, "A");
    let r = run(&mut s, "path.eraseOpenCorners", json!({"glyph": "A", "points": [[0, 1]]}));
    assert_eq!(r["erased"], json!(1), "{r}");
    assert_eq!(coords(&s, "A"), vec![(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);

    // Without points every open corner goes; a node with none is skipped and nothing changes.
    open_corner(&mut s, "B");
    let r = run(&mut s, "path.eraseOpenCorners", json!({"glyph": "B"}));
    assert_eq!(r["erased"], json!(1), "{r}");
    let steps = undo_steps(&s);
    let r = run(&mut s, "path.eraseOpenCorners", json!({"glyph": "B", "points": [[0, 0]]}));
    assert_eq!((r["erased"].clone(), r["skipped"].clone()), (json!(0), json!([[0, 0]])), "{r}");
    assert_eq!(undo_steps(&s), steps, "a call that erases nothing makes no undo step");
    assert!(s.execute("path.eraseOpenCorners", &json!({"glyph": "B", "points": [[3, 0]]})).is_err(), "a point that does not resolve");

    open_corner(&mut s, "C");
    fix_one(&mut s, "check.outlines.openCorners", Some("C"), "path.eraseOpenCorners");
    assert_eq!(coords(&s, "C"), vec![(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
}

/// Flattening one component into two moves the shapes after it but no path: a stem hint on the
/// path after it stays on its nodes and a corner component on that path follows it to shape 2.
#[test]
fn component_flatten_keeps_hints_on_the_path_after_the_component() {
    use glyphcraft_engine::model::Path;
    use glyphcraft_engine::model::corner::{self, CornerHint, CornerTarget};
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    let mut s = Session::with_document();
    add(&mut s, "a", rect(0.0, 0.0, 100.0, 100.0));
    run(&mut s, "glyph.newGlyph", json!({"name": "_corner.one"}));
    s.edit("components", |font| {
        font.glyph_mut("b")?.layers[0].shapes =
            vec![Shape::Component(Component::new("a", 0.0, 0.0)), Shape::Component(Component::new("a", 200.0, 0.0))];
        let mut c = font.glyph_mut("c")?;
        let l = &mut c.layers[0];
        l.shapes = vec![Shape::Component(Component::new("b", 0.0, 0.0)), Shape::Path(Path::rect(400.0, 0.0, 500.0, 700.0))];
        let node = |n| Edge::Node(NodeRef::new(0, n));
        set_ps_hints(l, &[PsHint::stem(true, node(0), node(3))]).unwrap();
        l.info.hints.push(CornerHint::new("_corner.one", 1, 1).to_hint());
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "component.flatten", json!({"glyph": "c"}));
    assert_eq!(r["replaced"], json!(1), "{r}");
    let font = s.font().unwrap();
    let l = &font.glyph("c").unwrap().layers[0];
    assert_eq!(l.shapes.len(), 3, "{:?}", l.shapes);
    let ps = ps_hints(l).unwrap();
    assert_eq!(ps.len(), 1, "the stem is kept: {:?}", l.info.hints);
    assert_eq!(ps[0].1.edges(l).unwrap(), (0.0, 700.0));
    let corners: Vec<CornerTarget> = l.info.hints.iter().filter_map(|h| corner::corner_hint(h).unwrap()).map(|c| c.target).collect();
    assert_eq!(corners, [CornerTarget::Node { shape: 2, node: 1 }]);
}

/// Glyph c uses b, which is made of a component of a, and a itself.
fn nested_document() -> Session {
    let mut s = Session::with_document();
    add(&mut s, "a", rect(0.0, 0.0, 100.0, 100.0));
    s.edit("components", |font| {
        font.glyph_mut("b")?.layers[0].shapes.push(Shape::Component(Component::new("a", 10.0, 0.0)));
        let mut c = font.glyph_mut("c")?;
        c.layers[0].shapes.push(Shape::Component(Component::new("b", 5.0, 20.0)));
        c.layers[0].shapes.push(Shape::Component(Component::new("a", 300.0, 0.0)));
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn component_flatten_replaces_a_nested_component_by_innermost_components() {
    let check = |s: &Session| {
        let font = s.font().unwrap();
        let shapes = &font.glyph("c").unwrap().layers[0].shapes;
        assert_eq!(shapes.len(), 2);
        let Shape::Component(first) = &shapes[0] else { panic!("a component") };
        assert_eq!(first.glyph, "a", "the nested component now names the innermost glyph");
        assert_eq!(first.affine().as_coeffs(), [1.0, 0.0, 0.0, 1.0, 15.0, 20.0], "the transforms are combined");
    };

    // The command: a component that is not nested is skipped when named.
    let mut s = nested_document();
    let r = run(&mut s, "component.flatten", json!({"glyph": "c", "components": [0, 1]}));
    assert_eq!((r["replaced"].clone(), r["skipped"].clone()), (json!(1), json!([1])), "{r}");
    check(&s);
    assert!(s.execute("component.flatten", &json!({"glyph": "a", "components": [0]})).is_err(), "a path is not a component");

    // The audit fix, with safeOnly: the component steps run on layers with components.
    let mut s = nested_document();
    let doc = run(&mut s, "audit.run", json!({"profile": "strict", "checks": ["check.components.nested"], "glyphs": ["c"]}));
    assert_eq!(count(&doc, "check.components.nested"), 1, "{doc}");
    let r = run(&mut s, "audit.fix", json!({"profile": "strict", "checks": ["check.components.nested"], "glyphs": ["c"]}));
    assert_eq!(r["applied"][0]["command"], json!("component.flatten"), "{r}");
    assert_eq!(count(&r["remaining"], "check.components.nested"), 0, "{r}");
    check(&s);
}

fn locked(s: &Session, glyph: &str) -> Vec<bool> {
    let shapes = &s.font().unwrap().glyph(glyph).unwrap().layers[0].shapes;
    shapes.iter().filter_map(|x| if let Shape::Component(c) = x { Some(c.info.locked) } else { None }).collect()
}

/// `c` with two nested components, the second one locked.
fn half_locked() -> Session {
    let mut s = nested_document();
    s.edit("locked", |font| {
        let mut held = Component::new("b", 600.0, 0.0);
        held.info.locked = true;
        font.glyph_mut("c")?.layers[0].shapes.push(Shape::Component(held));
        // A lock inside the base glyph does not reach the glyphs that use it.
        if let Some(Shape::Component(inner)) = font.glyph_mut("b")?.layers[0].shapes.first_mut() {
            inner.info.locked = true;
        }
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn component_flatten_refuses_a_named_locked_component_and_leaves_it_otherwise() {
    let mut s = half_locked();
    let before = s.doc().unwrap().font.clone();
    let e = s.execute("component.flatten", &json!({"glyph": "c", "components": [0, 2]})).unwrap_err().to_string();
    assert!(e.contains("component 2 is locked"), "{e}");
    assert!(std::sync::Arc::ptr_eq(&s.doc().unwrap().font, &before));
    let r = run(&mut s, "component.flatten", json!({"glyph": "c"}));
    assert_eq!((&r["replaced"], &r["skipped"]), (&json!(1), &json!([2])), "{r}");
    assert_eq!(locked(&s, "c"), [false, false, true]);
}

/// The component fixes name what they repair by index; a locked one among them is left out of the call, so the others
/// are still repaired.
#[test]
fn audit_fix_repairs_the_free_components_beside_a_locked_one() {
    let mut s = half_locked();
    let select = json!({"profile": "strict", "checks": ["check.components.nested"], "glyphs": ["c"], "safeOnly": false});
    let r = run(&mut s, "audit.fix", select);
    assert_eq!(r["applied"][0]["params"]["components"], json!([0]), "{r}");
    assert!(r["skipped"].to_string().contains("component 2 is locked: unlock it to flatten it"), "{r}");
    assert_eq!(locked(&s, "c"), [false, false, true]);

    let mut s = Session::with_document();
    add(&mut s, "a", rect(0.0, 0.0, 100.0, 100.0));
    s.edit("scaled", |font| {
        let scaled = |x: f64, locked: bool| {
            let mut c = Component { transform: Transform::Matrix([0.5, 0.0, 0.0, 0.7, x, 0.0]), ..Component::new("a", 0.0, 0.0) };
            c.info.locked = locked;
            Shape::Component(c)
        };
        font.glyph_mut("b")?.layers[0].shapes = vec![scaled(0.0, true), scaled(300.0, false)];
        Ok(())
    })
    .unwrap();
    let select = json!({"profile": "strict", "checks": ["check.components.transformed"], "glyphs": ["b"], "safeOnly": false});
    let r = run(&mut s, "audit.fix", select);
    assert_eq!(r["applied"][0]["command"], json!("component.decompose"), "{r}");
    assert!(r["skipped"].to_string().contains("component 0 is locked: unlock it to decompose it"), "{r}");
    assert_eq!(locked(&s, "b"), [true]);
    assert_eq!(s.font().unwrap().glyph("b").unwrap().layers[0].shapes.len(), 2);
}

/// The two fixes that delete shapes leave a locked component where it is, list it, and delete the rest.
#[test]
fn audit_fix_deletes_no_locked_component() {
    let component = |locked: bool| {
        let mut c = Component::new("a", 0.0, 0.0);
        c.info.locked = locked;
        Shape::Component(c)
    };
    // Three copies at one place, of which the second is locked; and a space with ink.
    for (check, glyph, shapes) in [
        ("check.components.duplicate", "b", vec![component(false), component(true), component(false)]),
        ("check.glyphset.whitespaceInk", "space", vec![component(false), component(true)]),
    ] {
        let mut s = Session::with_document();
        add(&mut s, "a", rect(0.0, 0.0, 100.0, 100.0));
        s.edit("components", |font| {
            font.glyph_mut(glyph)?.layers[0].shapes = shapes;
            Ok(())
        })
        .unwrap();
        let select = json!({"profile": "strict", "checks": [check], "glyphs": [glyph], "safeOnly": false});
        let r = run(&mut s, "audit.fix", select);
        assert_eq!(r["applied"][0]["command"], json!("edit.delete"), "{check}: {r}");
        assert!(r["skipped"].to_string().contains("is locked: unlock it to remove it"), "{check}: {r}");
        let left = if glyph == "b" { vec![false, true] } else { vec![true] };
        assert_eq!(locked(&s, glyph), left, "{check}: {r}");
    }
}

#[test]
fn audit_fix_layer_steps_snap_align_and_clean_up() {
    let mut s = Session::with_document();
    // The bottom edge one unit above the baseline.
    add(&mut s, "H", json!([line(0.0, 1.0), line(100.0, 1.0), line(100.0, 100.0), line(0.0, 100.0)]));
    fix_one(&mut s, "check.outlines.alignmentMiss", Some("H"), "selection.move");
    assert!(coords(&s, "H").iter().take(2).all(|&(_, y)| y == 0.0), "{:?}", coords(&s, "H"));

    // A handle 1.4° off horizontal.
    add(&mut s, "O", json!([line(0.0, 0.0), off(40.0, 1.0), off(100.0, 60.0), curve(100.0, 100.0), line(0.0, 100.0)]));
    fix_one(&mut s, "check.outlines.almostOrthogonalHandle", Some("O"), "selection.setPosition");
    assert_eq!(coords(&s, "O")[1].1, 0.0, "the handle is horizontal");

    // A smooth node whose handles turn by 2.9°. The level one stays, so the node stays the top.
    run(
        &mut s,
        "path.addPath",
        json!({"glyph": "S", "closed": true, "nodes": [
            line(0.0, 0.0), off(0.0, 50.0), off(60.0, 98.0), {"x": 100.0, "y": 100.0, "type": "curve", "smooth": true},
            off(140.0, 100.0), off(200.0, 50.0), curve(200.0, 0.0)
        ]}),
    );
    fix_one(&mut s, "check.outlines.kinkedSmoothNode", Some("S"), "selection.setPosition");
    assert_eq!((coords(&s, "S")[2].1, coords(&s, "S")[4]), (100.0, (140.0, 100.0)));

    // Two anchors named top: the last is the one that counts, and stays where it was.
    s.edit("anchors", |font| {
        let mut g = font.glyph_mut("A")?;
        g.layers[0].anchors.push(Anchor::new("top", 100.0, 700.0));
        g.layers[0].anchors.push(Anchor::new("top", 120.0, 710.0));
        Ok(())
    })
    .unwrap();
    fix_one(&mut s, "check.anchors.duplicateName", Some("A"), "anchor.remove");
    let font = s.font().unwrap();
    let anchors: Vec<(String, f64, f64)> = font.glyph("A").unwrap().layers[0].anchors.iter().map(|a| (a.name.clone(), a.x, a.y)).collect();
    assert_eq!(anchors, vec![("top".to_string(), 120.0, 710.0)]);
}

#[test]
fn audit_fix_zeroes_a_mark_width_reported_by_a_compiled_instance() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb", "unicodes": [0x301], "width": 300}));
    // The export zeroes the advance of a glyph stored as a non-spacing mark, so only a combining
    // character stored with another subcategory keeps its width in the compiled font.
    run(&mut s, "glyph.setCategory", json!({"glyphs": ["acutecomb"], "category": "Mark", "subCategory": "Spacing Combining"}));
    let select = json!({"profile": "strict", "checks": ["check.metrics.markWidths"]});
    let doc = run(&mut s, "audit.run", select.clone());
    let result =
        doc["results"].as_array().unwrap().iter().find(|r| r["check"] == "check.metrics.markWidths" && r["location"]["glyph"] == "acutecomb");
    let id = result.unwrap_or_else(|| panic!("the mark's width is reported: {doc}"))["id"].clone();
    assert_eq!(result.unwrap()["fix"]["available"], json!(true), "{doc}");

    let r = run(&mut s, "audit.fix", json!({"results": [id]}));
    assert_eq!(r["applied"][0]["command"], json!("spacing.setWidth"), "{r}");
    let font = s.font().unwrap();
    let g = font.glyph("acutecomb").unwrap();
    assert!(g.layers.iter().filter(|l| l.is_master_layer()).all(|l| l.width == 0.0), "every master layer of the source glyph is fixed");
    let again = run(&mut s, "audit.run", select);
    assert_eq!(count(&again, "check.metrics.markWidths"), 0, "{again}");
}

#[test]
fn audit_fix_puts_the_shapes_of_a_master_in_the_proposed_contour_order() {
    use glyphcraft_engine::model::{Axis, Glyph, Layer, Master, Path};
    use std::sync::Arc;
    let mut s = Session::with_document();
    let small = || Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0));
    let big = |grow: f64| Shape::Path(Path::rect(200.0, 0.0, 500.0 + grow, 300.0 + grow));
    s.edit("setup", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters.truncate(1);
        masters[0].location = PerAxis::as_read(vec![400.0]);
        masters.push(Master { id: "m02".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Default::default() });
        let first = masters[0].id.clone();
        let mut g = Glyph::new("oo");
        let mut a = Layer::new(&first, 600.0);
        a.shapes = vec![small(), big(0.0)];
        let mut b = Layer::new("m02", 600.0);
        b.shapes = vec![big(20.0), small()];
        g.layers = vec![a, b];
        font.glyphs.push(g);
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().glyph("oo").unwrap().layers[0].clone();
    let r = fix_one(&mut s, "check.variations.contourOrder", Some("oo"), "glyph.setShapeOrder");
    assert_eq!(r["applied"][0]["params"]["order"], json!([1, 0]), "{r}");
    let font = s.font().unwrap();
    let g = font.glyph("oo").unwrap();
    let bold = g.layers.iter().find(|l| l.id == "m02").unwrap();
    assert_eq!(bold.shapes, vec![small(), big(20.0)], "the bold master follows the regular one");
    assert_eq!(g.layers[0], before, "the reference master is left as it was");
}

#[test]
fn audit_fix_first_stage_resets_a_code_point_from_the_glyph_name() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.setUnicodes", json!({"glyphs": ["A"], "unicodes": ["E000"]}));
    fix_one(&mut s, "check.glyphset.nameCodepointMismatch", Some("A"), "glyph.updateGlyphInfo");
    assert_eq!(s.font().unwrap().glyph("A").unwrap().unicodes, vec![0x41]);
}

#[test]
fn audit_fix_first_stage_unmaps_a_code_point_the_compiled_font_reports() {
    let mut s = Session::with_document();
    run(&mut s, "glyph.newGlyph", json!({"name": "softhyphen", "unicodes": [0xAD, 0xE001], "width": 300}));
    let r = fix_one(&mut s, "check.glyphset.softHyphen", None, "glyph.setUnicodes");
    assert_eq!(r["applied"][0]["params"], json!({"glyphs": ["softhyphen"], "unicodes": [0xE001]}), "{r}");
    let font = s.font().unwrap();
    assert_eq!(font.glyph("softhyphen").unwrap().unicodes, vec![0xE001], "the other code point stays");
}

#[test]
fn audit_fix_last_stage_deletes_obsolete_and_redundant_kerning() {
    use std::sync::Arc;
    let mut s = Session::with_document();
    let master = s.font().unwrap().masters[0].id.clone();
    s.edit("kerning", |font| {
        let k = Arc::make_mut(&mut font.kerning);
        k.ltr.set(&master, "A", "V", 0.0);
        k.ltr.set(&master, "A", "missing", -20.0);
        k.ltr.set(&master, "T", "O", -30.0);
        Ok(())
    })
    .unwrap();
    let checks = ["check.kerning.redundantPairs", "check.kerning.missingGlyphReference"];
    let select = json!({"profile": "strict", "checks": checks});
    let doc = run(&mut s, "audit.run", select.clone());
    assert!(checks.iter().all(|c| count(&doc, c) == 1), "{doc}");
    let steps = undo_steps(&s);
    let mut p = select.clone();
    p["safeOnly"] = json!(false);
    let r = run(&mut s, "audit.fix", p);
    let commands: Vec<&str> = r["applied"].as_array().unwrap().iter().map(|a| a["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["kerning.cleanUp", "kerning.removePair"], "{r}");
    assert!(checks.iter().all(|c| count(&r["remaining"], c) == 0), "{r}");
    assert_eq!(undo_steps(&s), steps + 1, "one undo step");
    let font = s.font().unwrap();
    assert_eq!(font.kerning.ltr.get(&master, "A", "V"), None);
    assert_eq!(font.kerning.ltr.get(&master, "A", "missing"), None);
    assert_eq!(font.kerning.ltr.get(&master, "T", "O"), Some(-30.0), "a pair no check reports stays");
}

#[test]
fn audit_fix_reverses_a_path_that_runs_the_other_way_in_a_master() {
    use glyphcraft_engine::model::{Axis, Glyph, Layer, Master, Node, NodeKind, Path};
    use std::sync::Arc;
    let mut s = Session::with_document();
    let poly = |points: &[(f64, f64)]| Shape::Path(Path::new(true, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()));
    let regular = [(0.0, 0.0), (300.0, 0.0), (400.0, 200.0), (150.0, 350.0), (-50.0, 150.0)];
    // The same outline 10% larger, drawn the other way round from another node.
    let bold = [(440.0, 220.0), (330.0, 0.0), (0.0, 0.0), (-55.0, 165.0), (165.0, 385.0)];
    s.edit("setup", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters.truncate(1);
        masters[0].location = PerAxis::as_read(vec![400.0]);
        masters.push(Master { id: "m02".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Default::default() });
        let first = masters[0].id.clone();
        let mut g = Glyph::new("pentagon");
        let mut a = Layer::new(&first, 600.0);
        a.shapes = vec![poly(&regular)];
        let mut b = Layer::new("m02", 600.0);
        b.shapes = vec![poly(&bold)];
        g.layers = vec![a, b];
        font.glyphs.push(g);
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().glyph("pentagon").unwrap().layers[0].clone();
    let r = fix_one(&mut s, "check.variations.wrongStartPoint", Some("pentagon"), "path.reverseContours");
    assert_eq!(r["applied"][1]["command"], "path.makeNodeFirst", "{r}");
    let font = s.font().unwrap();
    let g = font.glyph("pentagon").unwrap();
    let b = g.layers.iter().find(|l| l.id == "m02").unwrap();
    let Shape::Path(path) = &b.shapes[0] else { panic!("a path") };
    let at: Vec<(f64, f64)> = path.nodes.iter().map(|n| (n.x, n.y)).collect();
    assert_eq!(at, [(0.0, 0.0), (330.0, 0.0), (440.0, 220.0), (165.0, 385.0), (-55.0, 165.0)], "the bold path follows the regular one");
    assert_eq!(g.layers[0], before, "the reference master is left as it was");
}

/// A font with three weights and a glyph `xx` that has `shapes` in them, the default one first.
fn three_weights(shapes: [Vec<Shape>; 3]) -> Session {
    use glyphcraft_engine::model::{Axis, Master};
    use std::sync::Arc;
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters.truncate(1);
        masters[0].location = PerAxis::as_read(vec![400.0]);
        masters.push(Master { id: "m02".into(), name: "Medium".into(), location: PerAxis::as_read(vec![550.0]), ..Default::default() });
        masters.push(Master { id: "m03".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Default::default() });
        let ids: Vec<String> = masters.iter().map(|m| m.id.clone()).collect();
        let mut g = Glyph::new("xx");
        g.layers = ids.iter().zip(shapes).map(|(id, shapes)| Layer { shapes, ..Layer::new(id, 600.0) }).collect();
        font.glyphs.push(g);
        Ok(())
    })
    .unwrap();
    s
}

/// A square and a pentagon, a little larger with `grow`.
fn square_and_pentagon(grow: f64) -> [Shape; 2] {
    use glyphcraft_engine::model::{Node, NodeKind, Path};
    let corners = [(200.0, 0.0), (400.0 + grow, 0.0), (450.0 + grow, 200.0), (300.0, 350.0 + grow), (150.0, 200.0)];
    let pentagon = Path::new(true, corners.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
    [Shape::Path(Path::rect(0.0, 0.0, 100.0 + grow, 100.0 + grow)), Shape::Path(pentagon)]
}

fn shapes_of(s: &Session, glyph: &str) -> Vec<Vec<Shape>> {
    s.font().unwrap().glyph(glyph).unwrap().layers.iter().filter(|l| l.is_master_layer()).map(|l| l.shapes.clone()).collect()
}

fn matchable(s: &mut Session) -> Value {
    run(s, "interpolation.checkCompatibility", json!({"glyphs": ["xx"], "enforceAll": true}))["matchable"].clone()
}

/// The checks whose faults `glyph.matchMasters` repairs.
const UNMATCHED: [&str; 3] = ["check.variations.nodeCount", "check.variations.nodeTypeMismatch", "check.variations.componentMismatch"];

/// Only the first two weights differ, by the result. The third agrees with the second, so it has to come along.
#[test]
fn audit_fix_matches_every_weight_of_a_glyph_whose_shapes_stand_in_another_order() {
    let swapped = |grow: f64| {
        let [square, pentagon] = square_and_pentagon(grow);
        vec![pentagon, square]
    };
    let mut s = three_weights([square_and_pentagon(0.0).into(), swapped(10.0), swapped(20.0)]);
    let before = shapes_of(&s, "xx");
    assert_eq!(matchable(&mut s), json!(["xx"]));
    let r = fix_one(&mut s, "check.variations.nodeCount", Some("xx"), "glyph.matchMasters");
    assert_eq!(r["applied"].as_array().unwrap().len(), 2, "{r}");
    let good = [0.0, 10.0, 20.0].map(|grow| Vec::from(square_and_pentagon(grow)));
    assert_eq!(shapes_of(&s, "xx"), good.to_vec());
    assert_eq!(matchable(&mut s), json!([]), "nothing is left to repair");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(shapes_of(&s, "xx"), before);
}

#[test]
fn audit_fix_matches_parts_that_stand_elsewhere_among_the_paths() {
    let [square, _] = square_and_pentagon(0.0);
    let part = || Shape::Component(Component::new("A", 0.0, 0.0));
    let straight = || vec![square.clone(), part()];
    let mut s = three_weights([straight(), vec![part(), square.clone()], straight()]);
    assert_eq!(matchable(&mut s), json!(["xx"]));
    // The safe repairs take it too: nothing is drawn anew.
    let r = run(&mut s, "audit.fix", json!({"checks": UNMATCHED, "glyphs": ["xx"], "keepOriginal": "none"}));
    assert_eq!(r["applied"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(shapes_of(&s, "xx"), vec![straight(), straight(), straight()]);
}

/// No order makes them match, so no repair is offered and none is made.
#[test]
fn a_glyph_with_a_node_less_in_one_weight_has_no_fix() {
    let [square, pentagon] = square_and_pentagon(0.0);
    let mut short = pentagon.clone();
    let Shape::Path(path) = &mut short else { panic!("a path") };
    path.nodes.pop();
    let good = || vec![square.clone(), pentagon.clone()];
    let mut s = three_weights([good(), vec![square.clone(), short], vec![pentagon.clone(), square.clone()]]);
    let before = shapes_of(&s, "xx");
    assert_eq!(matchable(&mut s), json!([]));
    let select = json!({"checks": UNMATCHED, "glyphs": ["xx"]});
    let doc = run(&mut s, "audit.run", select.clone());
    let results = doc["results"].as_array().unwrap();
    assert!(!results.is_empty() && results.iter().all(|r| r["fix"]["available"] == json!(false)), "{doc}");
    let r = run(&mut s, "audit.fix", select);
    assert_eq!(r["applied"], json!([]), "{r}");
    assert_eq!(shapes_of(&s, "xx"), before);
}

/// A frame crossed by a bar, its counter, and two crossing strokes inside the counter: the strokes
/// stay, though the counter overlaps nothing and no result names it. A locked path is merged like the others.
#[test]
fn audit_fix_merges_overlaps_without_losing_what_stands_in_a_counter() {
    let mut s = Session::with_document();
    let frame = |x0: f64, y0: f64, x1: f64, y1: f64| json!([line(x0, y0), line(x1, y0), line(x1, y1), line(x0, y1)]);
    let counter = |x0: f64, y0: f64, x1: f64, y1: f64| json!([line(x0, y0), line(x0, y1), line(x1, y1), line(x1, y0)]);
    let paths = [
        frame(0.0, 0.0, 600.0, 600.0),
        counter(100.0, 100.0, 500.0, 500.0),
        frame(-50.0, 250.0, 50.0, 350.0),
        frame(200.0, 200.0, 400.0, 260.0),
        frame(220.0, 180.0, 260.0, 400.0),
        // A ring beside the frame, which nothing overlaps.
        frame(700.0, 0.0, 900.0, 200.0),
        counter(750.0, 50.0, 850.0, 150.0),
    ];
    for nodes in paths {
        add(&mut s, "A", nodes);
    }
    run(&mut s, "path.lockPath", json!({"glyph": "A", "shapes": [0]}));
    let drawn = |s: &Session| -> Vec<glyphcraft_geom::BezPath> {
        let layer = &s.font().unwrap().glyph("A").unwrap().layers[0];
        layer.shapes.iter().filter_map(|x| if let Shape::Path(p) = x { p.to_bez().ok() } else { None }).collect()
    };
    let before = drawn(&s);
    let r = fix_one(&mut s, "check.outlines.overlap", Some("A"), "path.removeOverlap");
    assert_eq!(r["applied"][0]["params"]["shapes"], json!([0, 1, 2, 3, 4]), "{r}");
    let after = drawn(&s);
    assert_eq!(after.len(), 5, "the frame with its bar, the counter, the strokes and the ring");
    let d = glyphcraft_pathops::coverage_difference(&before, &after).unwrap();
    assert!(d.within(0.01, 1e-4), "{} square units are drawn otherwise", d.total);
}

/// A path drawn as an 8 fills its two halves in opposite directions. The hole in the smaller half
/// runs the way the whole path does, and stays a hole.
#[test]
fn audit_fix_keeps_the_hole_in_each_half_of_a_path_that_crosses_itself() {
    let mut s = Session::with_document();
    let paths = [
        // Counter-clockwise on the left, 400 units high; clockwise on the right, 300 high.
        json!([
            line(0.0, 0.0),
            line(300.0, 0.0),
            line(300.0, 300.0),
            line(600.0, 300.0),
            line(600.0, 100.0),
            line(200.0, 100.0),
            line(200.0, 400.0),
            line(0.0, 400.0)
        ]),
        json!([line(50.0, 150.0), line(50.0, 250.0), line(150.0, 250.0), line(150.0, 150.0)]),
        json!([line(400.0, 150.0), line(500.0, 150.0), line(500.0, 250.0), line(400.0, 250.0)]),
    ];
    for nodes in paths {
        add(&mut s, "A", nodes);
    }
    let drawn = |s: &Session| -> Vec<glyphcraft_geom::BezPath> {
        let layer = &s.font().unwrap().glyph("A").unwrap().layers[0];
        layer.shapes.iter().filter_map(|x| if let Shape::Path(p) = x { p.to_bez().ok() } else { None }).collect()
    };
    let before = drawn(&s);
    let r = fix_one(&mut s, "check.outlines.overlap", Some("A"), "path.removeOverlap");
    assert_eq!(r["applied"][0]["params"]["shapes"], json!([0, 1, 2]), "{r}");
    let d = glyphcraft_pathops::coverage_difference(&before, &drawn(&s)).unwrap();
    assert!(d.within(0.01, 1e-4), "{} square units are drawn otherwise", d.total);
}

#[test]
fn audit_fix_last_stage_renames_a_mistyped_language_tag_in_the_feature_code() {
    let mut s = Session::with_document();
    let prefix = "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nlanguagesystem latn TUR;\n";
    run(&mut s, "font.features.addPrefix", json!({"name": "languagesystems", "code": prefix}));
    run(&mut s, "font.features.addFeature", json!({"tag": "locl", "code": "script latn;\nlanguage TUR; # Turkish\nsub i by j;\n"}));
    fix_one(&mut s, "check.layout.validLanguageTags", None, "font.features.setCode");
    let f = &s.font().unwrap().features;
    assert_eq!(f.prefixes[0].code, "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nlanguagesystem latn TRK;\n");
    assert_eq!(f.features[0].code, "script latn;\nlanguage TRK; # Turkish\nsub i by j;\n");
}

#[test]
fn audit_fix_last_stage_puts_the_default_languagesystem_first() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addPrefix", json!({"name": "languagesystems", "code": "languagesystem latn dflt;\nlanguagesystem DFLT dflt;\n"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by a;\n"}));
    fix_one(&mut s, "check.layout.defaultLanguagesystemStatement", None, "font.features.setCode");
    let f = &s.font().unwrap().features;
    assert_eq!(f.prefixes[0].code, "languagesystem DFLT dflt;\nlanguagesystem latn dflt;\n");
    assert_eq!(f.features[0].code, "sub f i by a;\n", "the features are left as they were");
}

/// A Hebrew letter and a point with the anchors that attach it, and `pair` as kerning between two letters.
fn hebrew(pair: bool) -> Session {
    let mut s = Session::with_document();
    s.edit("hebrew", |font| {
        let master = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        for (name, cp, width, anchor) in [
            ("alef-hb", 0x05D0, 600.0, Some(Anchor::new("bottom", 310.0, 0.0))),
            ("bet-hb", 0x05D1, 550.0, None),
            ("patah-hb", 0x05B7, 0.0, Some(Anchor::new("_bottom", 40.0, 10.0))),
        ] {
            font.add_glyph(name, vec![cp], width)?;
            if let Some(layer) = font.glyph_mut(name)?.layer_mut(&master) {
                layer.anchors.extend(anchor);
            }
        }
        if pair {
            std::sync::Arc::make_mut(&mut font.kerning).rtl.set(&master, "alef-hb", "bet-hb", -50.0);
        }
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn audit_fix_last_stage_gives_hebrew_its_language_system() {
    let check = "check.layout.scriptWithoutLanguageSystem";
    let select = json!({"profile": "strict", "checks": [check]});
    // A font without feature code whose person never ran Update.
    let mut s = hebrew(false);
    let found = run(&mut s, "audit.run", select.clone());
    assert_eq!(found["results"][0]["code"], "missing-script", "{found}");
    fix_one(&mut s, check, None, "font.features.addPrefix");
    let prefix = &s.font().unwrap().features.prefixes[0];
    assert!(prefix.automatic && prefix.code.contains("languagesystem hebr dflt;"), "{prefix:?}");
    // Kerning brings the script's record, with the marks in it.
    let found = run(&mut hebrew(true), "audit.run", select.clone());
    assert_eq!(count(&found, check), 0, "{found}");
    // Language systems written by hand, which Update leaves alone.
    let mut s = hebrew(false);
    let own = "languagesystem DFLT dflt;\nlanguagesystem latn dflt; # Latin\n";
    run(&mut s, "font.features.addPrefix", json!({"name": "Mine", "code": own}));
    run(&mut s, "font.features.update", json!({}));
    fix_one(&mut s, check, None, "font.features.setCode");
    assert_eq!(s.font().unwrap().features.prefixes[0].code, format!("{own}languagesystem hebr dflt;\n"));
    // Latin marks and kerning are not Hebrew text.
    let mut s = Session::with_document();
    s.edit("latin", |font| {
        let master = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        std::sync::Arc::make_mut(&mut font.kerning).ltr.set(&master, "A", "V", -80.0);
        Ok(())
    })
    .unwrap();
    assert_eq!(count(&run(&mut s, "audit.run", select), check), 0);
}

/// A Latin letter with an anchor for the acute, and `pair` as kerning between two letters.
fn latin_marks(pair: bool) -> Session {
    let mut s = Session::with_document();
    s.edit("latin", |font| {
        let master = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        font.add_glyph("acutecomb", vec![0x0301], 0.0)?;
        for (name, anchor) in [("A", Anchor::new("top", 300.0, 700.0)), ("acutecomb", Anchor::new("_top", 40.0, 500.0))] {
            if let Some(layer) = font.glyph_mut(name)?.layer_mut(&master) {
                layer.anchors.push(anchor);
            }
        }
        if pair {
            std::sync::Arc::make_mut(&mut font.kerning).ltr.set(&master, "A", "V", -80.0);
        }
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn audit_fix_last_stage_lists_a_script_whose_own_rules_left_its_marks_behind() {
    let check = "check.layout.scriptWithoutLanguageSystem";
    let own = "languagesystem DFLT dflt;\n";
    let prefixes = |s: &Session| s.font().unwrap().features.prefixes.iter().map(|p| (p.automatic, p.code.clone())).collect::<Vec<_>>();
    // The record the generated kerning brings has the marks, without feature code and with a list that Update leaves alone.
    let mut bare = latin_marks(true);
    let mut listed = latin_marks(true);
    run(&mut listed, "font.features.addPrefix", json!({"name": "Mine", "code": own}));
    run(&mut listed, "font.features.update", json!({}));
    assert_eq!(prefixes(&listed), [(false, own.to_string())]);
    for s in [&mut bare, &mut listed] {
        let found = run(s, "audit.run", json!({"profile": "strict", "checks": [check]}));
        assert_eq!(count(&found, check), 0, "{found}");
    }
    // Kerning rules written for the script. With a list written by hand the fix adds the statement to it.
    let rules = json!({"tag": "kern", "code": "script latn;\npos A V -80;\n"});
    let mut s = latin_marks(false);
    run(&mut s, "font.features.addPrefix", json!({"name": "Mine", "code": own}));
    run(&mut s, "font.features.addFeature", rules.clone());
    let found = run(&mut s, "audit.run", json!({"profile": "strict", "checks": [check]}));
    assert_eq!((&found["results"][0]["code"], count(&found, check)), (&json!("missing-features"), 1), "{found}");
    fix_one(&mut s, check, None, "font.features.setCode");
    assert_eq!(prefixes(&s), [(false, format!("{own}languagesystem latn dflt;\n"))]);
    // Update does not read those rules, so its prefix becomes hand-written.
    let mut s = latin_marks(false);
    run(&mut s, "font.features.addFeature", rules);
    run(&mut s, "font.features.update", json!({}));
    assert_eq!(prefixes(&s), [(true, own.to_string())]);
    fix_one(&mut s, check, None, "font.features.setAutomatic");
    assert_eq!(prefixes(&s), [(false, format!("{own}languagesystem latn dflt;\n"))]);
    // Without kerning Latin text is read by the default script, marks and all.
    let mut s = latin_marks(false);
    let found = run(&mut s, "audit.run", json!({"profile": "strict", "checks": [check]}));
    assert_eq!(count(&found, check), 0, "{found}");
}

#[test]
fn audit_fix_last_stage_moves_small_caps_before_ligatures() {
    let mut s = Session::with_document();
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub f i by a;\n"}));
    run(&mut s, "font.features.addFeature", json!({"tag": "smcp", "code": "sub a by b;\n"}));
    fix_one(&mut s, "check.layout.smallCapsBeforeLigatures", None, "font.features.reorder");
    let f = &s.font().unwrap().features;
    let names: Vec<&str> = f.features.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["smcp", "liga"]);
    assert_eq!(f.features[1].code, "sub f i by a;\n", "the code is left as it was");
}

#[test]
fn audit_fix_last_stage_removes_the_stored_pairs_behind_tabular_kerning() {
    use glyphcraft_engine::model::{Glyph, Layer};
    use std::sync::Arc;
    let mut s = Session::with_document();
    let master = s.font().unwrap().masters[0].id.clone();
    let figures = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    s.edit("setup", |font| {
        for (i, name) in figures.iter().enumerate() {
            let mut g = Glyph::new(*name);
            g.unicodes.push(0x30 + i as u32);
            g.layers.push(Layer::new(&master, 500.0));
            match *name {
                "two" | "three" => g.kern_groups.right = Some("figs".into()),
                "four" => g.kern_groups.left = Some("fourX".into()),
                _ => {}
            }
            font.glyphs.push(g);
        }
        for (name, group) in [("O", "O"), ("X", "fourX")] {
            font.glyphs.get_mut(name).unwrap().kern_groups.left = Some(group.into());
        }
        let k = Arc::make_mut(&mut font.kerning);
        k.ltr.set(&master, "one", "A", -50.0);
        k.ltr.set(&master, "@MMK_L_figs", "@MMK_R_O", -20.0);
        k.ltr.set(&master, "V", "@MMK_R_fourX", -30.0);
        k.ltr.set(&master, "T", "O", -40.0);
        Ok(())
    })
    .unwrap();
    let check = "check.kerning.tabularKerning";
    let select = json!({"profile": "strict", "checks": [check]});
    let doc = run(&mut s, "audit.run", select.clone());
    assert_eq!(count(&doc, check), 4, "{doc}");
    let steps = undo_steps(&s);
    let mut p = select.clone();
    p["safeOnly"] = json!(false);
    let r = run(&mut s, "audit.fix", p);
    let removed: Vec<(&str, &str)> =
        r["applied"].as_array().unwrap().iter().map(|a| (a["params"]["left"].as_str().unwrap(), a["params"]["right"].as_str().unwrap())).collect();
    assert_eq!(removed, [("@figs", "@O"), ("one", "A")], "{r}");
    assert!(r["skipped"].as_array().unwrap().iter().any(|x| x["reason"].as_str().unwrap().starts_with("V @fourX")), "{r}");
    assert_eq!(count(&r["remaining"], check), 1, "only V four is left: {r}");
    assert_eq!(undo_steps(&s), steps + 1, "one undo step");
    let font = s.font().unwrap();
    assert_eq!(font.kerning.ltr.get(&master, "V", "@MMK_R_fourX"), Some(-30.0), "the pair also kerns X");
    assert_eq!(font.kerning.ltr.get(&master, "T", "O"), Some(-40.0), "a pair without figures stays");
}

/// A mark without an attaching anchor and a letter without the anchor the mark attaches to are
/// reported, get the default anchors and are then silent; composites take over what they need,
/// and nothing is expected where no mark attaches.
#[test]
fn audit_fix_adds_the_anchors_marks_and_letters_lack() {
    let mut s = Session::with_document();
    add(&mut s, "A", rect(0.0, 0.0, 600.0, 700.0));
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb"}));
    add(&mut s, "acutecomb", rect(50.0, 550.0, 150.0, 700.0));
    let missing = "check.anchors.missing";
    let none = run(&mut s, "audit.run", json!({"profile": "outlines", "checks": [missing]}));
    assert_eq!(count(&none, missing), 0, "no mark attaches anywhere yet: {none}");

    fix_one(&mut s, "check.anchors.markWithoutAttachment", None, "glyph.setAnchors");
    let found = run(&mut s, "audit.run", json!({"profile": "outlines", "checks": [missing]}));
    assert_eq!(count(&found, missing), 1, "only A is drawn: {found}");
    assert_eq!(found["results"][0]["location"]["glyph"], json!("A"));
    assert_eq!(found["results"][0]["location"]["anchors"], json!(["top"]), "no mark attaches to bottom or ogonek");

    s.edit("composite", |font| {
        font.glyph_mut("B")?.layers[0].shapes =
            vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(Component::new("acutecomb", 0.0, 0.0))];
        Ok(())
    })
    .unwrap();
    fix_one(&mut s, missing, None, "glyph.setAnchors");
    let font = s.font().unwrap();
    assert!(font.glyph("B").unwrap().layers[0].anchors.is_empty(), "the composite inherits its anchors");
    assert!(font.glyph("A").unwrap().layers[0].anchors.iter().any(|a| a.name == "top"));
}

/// A mark moved off its anchors is reported whether its alignment is on or off, as is a width the
/// aligned components do not give; the fix puts both right, and a font that turns automatic
/// alignment off is left alone.
#[test]
fn audit_fix_realigns_misaligned_components() {
    use glyphcraft_engine::model::Alignment;
    let check = "check.components.misaligned";
    let place = |s: &mut Session, x: f64, alignment: Alignment, width: f64| {
        s.edit("misplace", |font| {
            let mut g = font.glyph_mut("C")?;
            let mut mark = Component::new("acutecomb", x, 200.0);
            mark.info.alignment = alignment;
            g.layers[0].shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0)), Shape::Component(mark)];
            g.layers[0].width = width;
            Ok(())
        })
        .unwrap();
    };
    let at = |s: &Session| match &s.font().unwrap().glyph("C").unwrap().layers[0].shapes[1] {
        Shape::Component(c) => (c.affine().as_coeffs()[4], c.affine().as_coeffs()[5]),
        _ => panic!("no component"),
    };
    let mut s = Session::with_document();
    add(&mut s, "A", rect(0.0, 0.0, 600.0, 700.0));
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb"}));
    add(&mut s, "acutecomb", rect(50.0, 550.0, 150.0, 700.0));
    s.edit("anchors", |font| {
        font.glyph_mut("A")?.layers[0].anchors.push(Anchor::new("top", 300.0, 700.0));
        font.glyph_mut("acutecomb")?.layers[0].anchors.push(Anchor::new("_top", 100.0, 500.0));
        Ok(())
    })
    .unwrap();
    let width = s.font().unwrap().glyph("A").unwrap().layers[0].width;
    let codes = |doc: &Value| -> Vec<String> {
        let mut v: Vec<String> = doc["results"].as_array().unwrap().iter().map(|r| r["code"].as_str().unwrap().to_string()).collect();
        v.sort();
        v
    };
    let select = json!({"profile": "strict", "checks": [check]});

    place(&mut s, 200.0, Alignment::Default, width);
    assert!(codes(&run(&mut s, "audit.run", select.clone())).is_empty(), "in its place");

    place(&mut s, 150.0, Alignment::Default, width + 40.0);
    let doc = run(&mut s, "audit.run", select.clone());
    assert_eq!(codes(&doc), ["misplaced", "width-differs"], "{doc}");
    let mark = doc["results"].as_array().unwrap().iter().find(|r| r["code"] == "misplaced").unwrap();
    assert_eq!((&mark["data"]["dx"], &mark["location"]["components"]), (&json!(-50.0), &json!([1])));
    fix_one(&mut s, check, Some("C"), "component.enableAutomaticAlignment");
    assert_eq!((at(&s), s.font().unwrap().glyph("C").unwrap().layers[0].width), ((200.0, 200.0), width));

    place(&mut s, 150.0, Alignment::Disabled, width);
    let kept = run(&mut s, "audit.fix", select.clone());
    assert_eq!((kept["applied"].clone(), at(&s)), (json!([]), (150.0, 200.0)), "a hand-placed mark moves only with safeOnly: false");
    fix_one(&mut s, check, Some("C"), "component.enableAutomaticAlignment");
    assert_eq!(at(&s), (200.0, 200.0));

    // A locked component stays where it is and is named; the run goes on without it.
    place(&mut s, 150.0, Alignment::Disabled, width);
    run(&mut s, "component.lock", json!({"glyph": "C", "components": [1]}));
    let r = run(&mut s, "audit.fix", json!({"profile": "strict", "checks": [check], "safeOnly": false}));
    assert_eq!((r["applied"].clone(), at(&s)), (json!([]), (150.0, 200.0)));
    assert!(r["skipped"].to_string().contains("component 1 is locked"), "{r}");

    place(&mut s, 150.0, Alignment::Disabled, width + 40.0);
    s.edit("off", |font| {
        std::sync::Arc::make_mut(&mut font.info).settings.disables_automatic_alignment = Some(true);
        Ok(())
    })
    .unwrap();
    assert!(codes(&run(&mut s, "audit.run", select)).is_empty(), "automatic alignment does not apply in this font");
}

/// `check.components.misaligned`: an aligned mark that finds no anchor on the base before it is
/// reported as `unattached-mark`, with no fix, and alignment leaves it where it is.
#[test]
fn audit_reports_a_mark_with_no_anchor_to_attach_to() {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let master = font.masters[0].id.clone();
        let mut mark = Glyph::new("acutecomb");
        let mut l = Layer::new(&master, 300.0);
        l.anchors.push(Anchor::new("_top", 150.0, 500.0));
        mark.layers.push(l);
        let mut bare = Glyph::new("bare");
        bare.layers.push(Layer::new(&master, 400.0));
        let mut g = Glyph::new("bareacute");
        let mut l = Layer::new(&master, 400.0);
        l.shapes.push(Shape::Component(Component::new("bare", 0.0, 0.0)));
        l.shapes.push(Shape::Component(Component::new("acutecomb", 50.0, 200.0)));
        g.layers.push(l);
        for g in [mark, bare, g] {
            font.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    let doc = run(&mut s, "audit.run", json!({"profile": "strict", "checks": ["check.components.misaligned"], "glyphs": ["bareacute"]}));
    let hits: Vec<&Value> = doc["results"].as_array().unwrap().iter().filter(|r| r["check"] == "check.components.misaligned").collect();
    assert_eq!(hits.len(), 1, "{doc}");
    assert_eq!(hits[0]["code"], "unattached-mark", "{doc}");
    assert_ne!(hits[0]["fix"]["available"], json!(true), "{doc}");
}

/// A check with more results than `maxResults` is still fixed on every glyph, also when it
/// compares masters rather than examining one layer.
#[test]
fn audit_fix_reaches_every_result_of_a_glyph_check_over_the_result_cap() {
    use glyphcraft_engine::model::{Axis, Master, Path};
    use std::sync::Arc;
    let mut s = Session::with_document();
    let small = || Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0));
    let big = |grow: f64| Shape::Path(Path::rect(200.0, 0.0, 500.0 + grow, 300.0 + grow));
    s.edit("setup", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
        let masters = Arc::make_mut(&mut font.masters);
        masters.truncate(1);
        masters[0].location = PerAxis::as_read(vec![400.0]);
        masters.push(Master { id: "m02".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Default::default() });
        let first = masters[0].id.clone();
        for name in ["oo", "ou"] {
            let mut g = Glyph::new(name);
            let mut a = Layer::new(&first, 600.0);
            a.shapes = vec![small(), big(0.0)];
            let mut b = Layer::new("m02", 600.0);
            b.shapes = vec![big(20.0), small()];
            g.layers = vec![a, b];
            font.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    let select = json!({"profile": "strict", "checks": ["check.variations.contourOrder"], "maxResults": 1, "safeOnly": false});
    let r = run(&mut s, "audit.fix", select);
    let fixed: Vec<&str> = r["applied"].as_array().unwrap().iter().filter_map(|a| a["glyph"].as_str()).collect();
    assert_eq!(fixed, ["oo", "ou"], "{r}");
    assert_eq!(count(&r["remaining"], "check.variations.contourOrder"), 0, "{r}");
}

/// Each font-wide step fixes the glyphs of its own results: a result without a glyph opens its
/// step to the whole font, not the others.
#[test]
fn audit_fix_by_id_limits_each_font_wide_step_to_its_own_results() {
    use std::sync::Arc;
    let mut s = Session::with_document();
    let master = s.font().unwrap().masters[0].id.clone();
    for (g, code) in [("A", "E000"), ("B", "E001")] {
        run(&mut s, "glyph.setUnicodes", json!({"glyphs": [g], "unicodes": [code]}));
    }
    s.edit("kerning", |font| {
        Arc::make_mut(&mut font.kerning).ltr.set(&master, "T", "V", 0.0);
        Ok(())
    })
    .unwrap();
    let checks = ["check.glyphset.nameCodepointMismatch", "check.kerning.redundantPairs"];
    // A result on the ignore list is fixed too when the call names it.
    run(&mut s, "audit.ignoreIssue", json!({"check": checks[0], "glyph": "A"}));
    let doc = run(&mut s, "audit.run", json!({"profile": "strict", "checks": checks, "includeIgnored": true}));
    let results = doc["results"].as_array().unwrap();
    let id = |keep: &dyn Fn(&Value) -> bool| results.iter().find(|r| keep(r)).unwrap_or_else(|| panic!("{doc}"))["id"].clone();
    let ids = [id(&|r| r["location"]["glyph"] == "A"), id(&|r| r["check"] == checks[1])];
    run(&mut s, "audit.fix", json!({"results": ids, "safeOnly": false}));
    let font = s.font().unwrap();
    assert_eq!(font.kerning.ltr.get(&master, "T", "V"), None);
    assert_eq!(font.glyph("A").unwrap().unicodes, vec![0x41]);
    assert_eq!(font.glyph("B").unwrap().unicodes, vec![0xE001], "no result of B was named");
}

/// Two copies of a square that overlap, as components: with `safeOnly: false` the composite is
/// decomposed and united, and the base glyph stays as it was.
#[test]
fn an_overlapping_composite_is_decomposed_and_united() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "a", "nodes": rect(0.0, 0.0, 300.0, 300.0)}));
    s.edit("components", |font| {
        font.glyph_mut("b")?.layers[0].shapes =
            vec![Shape::Component(Component::new("a", 0.0, 0.0)), Shape::Component(Component::new("a", 150.0, 150.0))];
        Ok(())
    })
    .unwrap();
    let base = coords(&s, "a");
    let select = json!({"profile": "strict", "checks": ["check.outlines.overlap"], "glyphs": ["b"]});
    run(&mut s, "audit.run", select.clone());
    let kept = run(&mut s, "audit.fix", select.clone());
    assert_eq!(kept["applied"], json!([]), "safeOnly leaves a composite alone: {kept}");
    let mut p = select.clone();
    p["safeOnly"] = json!(false);
    let mut dry = p.clone();
    dry["dryRun"] = json!(true);
    let planned = run(&mut s, "audit.fix", dry);
    assert_eq!(planned["planned"][0]["command"], json!("component.decompose"), "{planned}");
    let fixed = run(&mut s, "audit.fix", p);
    let commands: Vec<&str> = fixed["applied"].as_array().unwrap().iter().map(|a| a["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["component.decompose", "path.removeOverlap"], "{fixed}");
    assert_eq!(count(&fixed["remaining"], "check.outlines.overlap"), 0, "{fixed}");
    let shapes = &s.font().unwrap().glyph("b").unwrap().layers[0].shapes;
    assert!(matches!(shapes.as_slice(), [Shape::Path(_)]), "one united contour: {shapes:?}");
    assert_eq!(coords(&s, "a"), base);
}

/// The composite above with a locked component beside the two, whose base nests a locked component: the free ones are
/// decomposed level by level and united, the locked one stays and is listed, and the fix is not undone for it.
#[test]
fn an_overlapping_composite_keeps_its_locked_component() {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "a", "nodes": rect(0.0, 0.0, 300.0, 300.0)}));
    s.edit("components", |font| {
        let held = |x: f64| {
            let mut c = Component::new("a", x, 0.0);
            c.info.locked = true;
            Shape::Component(c)
        };
        font.glyph_mut("c")?.layers[0].shapes = vec![held(0.0)];
        font.glyph_mut("b")?.layers[0].shapes =
            vec![Shape::Component(Component::new("c", 0.0, 0.0)), Shape::Component(Component::new("a", 150.0, 150.0)), held(1000.0)];
        Ok(())
    })
    .unwrap();
    let fixed = run(&mut s, "audit.fix", json!({"profile": "strict", "checks": ["check.outlines.overlap"], "glyphs": ["b"], "safeOnly": false}));
    let commands: Vec<&str> = fixed["applied"].as_array().unwrap().iter().map(|a| a["command"].as_str().unwrap()).collect();
    assert_eq!(commands, ["component.decompose", "component.decompose", "path.removeOverlap"], "{fixed}");
    let shapes = &s.font().unwrap().glyph("b").unwrap().layers[0].shapes;
    // The index is the one on the layer as the fix left it, after the outlines were united.
    let at = shapes.iter().position(|x| matches!(x, Shape::Component(_))).unwrap();
    assert!(fixed["skipped"].to_string().contains(&format!("component {at} is locked")), "{fixed}");
    assert_eq!(shapes.iter().filter(|x| matches!(x, Shape::Path(_))).count(), 1, "one united contour: {shapes:?}");
    assert_eq!(locked(&s, "b"), [true]);
}

#[test]
fn fill_preview_trims_the_ears_of_a_mirrored_component() {
    let mut s = Session::with_document();
    open_corner(&mut s, "A");
    s.edit("Mirror", |font| {
        let transform = Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 300.0, 0.0]);
        let mirrored = Component { transform, ..Component::new("A", 0.0, 0.0) };
        font.glyph_mut("B").unwrap().layers[0].shapes = vec![Shape::Component(mirrored)];
        Ok(())
    })
    .unwrap();
    let shown = run(&mut s, "layer.display", json!({"glyph": "B"}));
    assert!(shown["fill"].is_string() && shown["fill"] != shown["outline"], "{shown}");
}

/// `remaining` lists a selected check that did not run after the fix as skipped, whichever checks did.
#[test]
fn audit_fix_reports_the_checks_it_did_not_run_again() {
    const NOT_RUN: &str = "check.files.fileSize";
    let mut s = Session::with_document();
    add(&mut s, "A", rect(0.0, 0.0, 100.0, 100.0));
    add(&mut s, "A", rect(50.0, 50.0, 150.0, 150.0));
    run(&mut s, "glyph.newGlyph", json!({"name": "acutecomb", "unicodes": [0x301], "width": 300}));
    run(&mut s, "glyph.setCategory", json!({"glyphs": ["acutecomb"], "category": "Mark", "subCategory": "Spacing Combining"}));
    // The first fix runs layer checks again, the second one also a check of the compiled font.
    for fixed in ["check.outlines.overlap", "check.metrics.markWidths"] {
        let r = run(&mut s, "audit.fix", json!({"profile": "strict", "checks": [fixed, NOT_RUN], "safeOnly": false}));
        assert!(!r["applied"].as_array().unwrap().is_empty(), "{fixed}: {r}");
        let summary = &r["remaining"]["summary"];
        assert_eq!((&summary["passed"], &summary["skipped"]), (&json!(1), &json!(1)), "{fixed}: {r}");
        let skipped = r["remaining"]["checks"].as_array().unwrap().iter().find(|c| c["id"] == NOT_RUN).unwrap();
        assert_eq!(skipped["status"], "skipped", "{fixed}: {r}");
        assert!(skipped["reason"].as_str().unwrap().contains("not run again"), "{skipped}");
    }
}
