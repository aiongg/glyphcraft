//! Smart glyph and smart component commands (M6.8): properties, layer poles, component values.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Alignment, Anchor, Component, Glyph, Layer, Path, Shape};
use glyphcraft_geom::Shape as _;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Runs a command that must be refused, and checks that it left the font as it was.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let err = s.execute(id, &p).err().unwrap_or_else(|| panic!("{id} {p} was accepted"));
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p} changed the font");
    err.to_string()
}

/// `_part.bar`: a master layer holding a 200 × 100 rectangle and a layer `Wide` (id `wide`)
/// holding a 600 × 100 one, no properties yet. `A` holds a component of `_part.bar` at (10, 0)
/// (shape 0) and a component of `B` (shape 1).
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut part = Glyph::new("_part.bar");
        for (id, name, width) in [("m01", None, 200.0), ("wide", Some("Wide"), 600.0)] {
            let mut l = Layer::new("m01", 600.0);
            l.id = id.into();
            if let Some(name) = name {
                l.info.name = Some(name.into());
            }
            l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
            part.layers.push(l);
        }
        font.glyphs.push(part);
        let mut a = font.glyph_mut("A")?;
        let l = a.layer_mut("m01").unwrap();
        l.shapes.push(Shape::Component(Component::new("_part.bar", 10.0, 0.0)));
        l.shapes.push(Shape::Component(Component::new("B", 0.0, 0.0)));
        Ok(())
    })
    .unwrap();
    s
}

/// `session()` with a Width property from 200 to 600: the master layer at its minimum, `Wide` at
/// its maximum.
fn width_session() -> Session {
    let mut s = session();
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Width", "min": 200, "max": 600}));
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "m01", "property": "Width", "pole": "min"}));
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "Wide", "property": "Width", "pole": "max"}));
    s
}

fn width_of_a(s: &Session) -> f64 {
    s.font().unwrap().outline("A", "m01").unwrap().bounding_box().width()
}

/// `smartGlyph.addProperty` and `smart.propertyRangeRules`: the default range is 0 to 100,
/// negatives are allowed, the minimum must be below the maximum, names are unique.
#[test]
fn smart_glyph_add_property_follows_the_range_rules() {
    let mut s = session();
    let r = run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Contrast"}));
    assert_eq!(r["property"], json!({"name": "Contrast", "min": 0.0, "max": 100.0, "toggle": false}));
    assert_eq!(r["index"], 0);
    let r = run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Depth", "min": -50, "max": -10}));
    assert_eq!((r["property"]["min"].as_f64(), r["property"]["max"].as_f64()), (Some(-50.0), Some(-10.0)));
    for bad in [
        json!({"glyph": "_part.bar", "name": "Equal", "min": 5, "max": 5}),
        json!({"glyph": "_part.bar", "name": "Reversed", "min": 10, "max": 0}),
        json!({"glyph": "_part.bar", "name": "Contrast"}),
        json!({"glyph": "_part.bar", "name": ""}),
        json!({"glyph": "_part.bar", "name": "Huge", "max": 2e6}),
        json!({"glyph": "nope", "name": "Width"}),
    ] {
        refused(&mut s, "smartGlyph.addProperty", bad);
    }
    let parts = &s.font().unwrap().glyph("_part.bar").unwrap().info.parts;
    assert_eq!(parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Contrast", "Depth"]);
}

/// `smartGlyph.setProperty`: a rename carries the poles and the components' values; the range
/// after the change must keep the minimum below the maximum.
#[test]
fn smart_glyph_set_property_renames_everywhere_and_keeps_min_below_max() {
    let mut s = width_session();
    run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Width", "value": 400}));
    let msg = refused(&mut s, "smartGlyph.setProperty", json!({"glyph": "_part.bar", "property": "Width", "min": 700}));
    assert!(msg.contains("below"), "{msg}");
    refused(&mut s, "smartGlyph.setProperty", json!({"glyph": "_part.bar", "property": "Width"}));
    refused(&mut s, "smartGlyph.setProperty", json!({"glyph": "_part.bar", "property": "Height", "min": 0}));

    let r = run(&mut s, "smartGlyph.setProperty", json!({"glyph": "_part.bar", "property": "Width", "name": "Breite", "max": 800}));
    assert_eq!(r["property"], json!({"name": "Breite", "min": 200.0, "max": 800.0, "toggle": false}));
    assert_eq!(r["renamedValues"], 1);
    let list = run(&mut s, "smartGlyph.listProperties", json!({"glyph": "_part.bar"}));
    assert_eq!(list["layers"][0]["poles"], json!([{"property": "Breite", "pole": "min"}]));
    assert_eq!(list["layers"][1]["poles"], json!([{"property": "Breite", "pole": "max"}]));
    let font = s.font().unwrap();
    let Shape::Component(c) = &font.glyph("A").unwrap().layer("m01").unwrap().shapes[0] else { panic!() };
    assert_eq!((c.info.smart_values[0].property.as_str(), c.info.smart_values[0].value), ("Breite", 400.0));
    // 400 on 200…800 is a third of the way from the 200-unit pole to the 600-unit one.
    assert!((width_of_a(&s) - (200.0 + 400.0 / 3.0)).abs() < 1e-6);

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.font().unwrap().glyph("_part.bar").unwrap().info.parts[0].name, "Width");
}

/// `smartGlyph.removeProperty`: the property, its poles, its handle anchors and the values stored
/// for it on components go in one undo step; re-adding the name does not revive the old value.
#[test]
fn smart_glyph_remove_property_strips_poles_anchors_and_values() {
    let mut s = width_session();
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Contrast"}));
    add_handle_anchors(&mut s, "Width");
    run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Width", "value": 300}));
    run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Contrast", "value": 20}));
    let r = run(&mut s, "smartGlyph.removeProperty", json!({"glyph": "_part.bar", "property": "Width"}));
    assert_eq!(r["removed"], "Width");
    assert_eq!((r["polesRemoved"].as_u64(), r["anchorsRemoved"].as_u64(), r["valuesRemoved"].as_u64()), (Some(2), Some(2), Some(1)));
    let list = run(&mut s, "smartGlyph.listProperties", json!({"glyph": "_part.bar"}));
    assert_eq!(list["properties"].as_array().unwrap().len(), 1);
    assert!(list["layers"].as_array().unwrap().iter().all(|l| l["poles"] == json!([])));
    let font = s.font().unwrap();
    assert!(font.glyph("_part.bar").unwrap().layers.iter().all(|l| l.anchors.iter().all(|a| a.name != "Width")));
    let Shape::Component(c) = &font.glyph("A").unwrap().layer("m01").unwrap().shapes[0] else { panic!() };
    assert_eq!(c.info.smart_values.iter().map(|v| v.property.as_str()).collect::<Vec<_>>(), ["Contrast"]);
    refused(&mut s, "smartGlyph.removeProperty", json!({"glyph": "_part.bar", "property": "Width"}));

    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Width", "min": 200, "max": 600}));
    let font = s.font().unwrap();
    let Shape::Component(c) = &font.glyph("A").unwrap().layer("m01").unwrap().shapes[0] else { panic!() };
    assert!(c.info.smart_values.iter().all(|v| v.property != "Width"));

    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    let font = s.font().unwrap();
    let part = font.glyph("_part.bar").unwrap();
    assert!(part.info.parts.iter().any(|p| p.name == "Width"));
    assert!(part.layers.iter().all(|l| l.anchors.iter().any(|a| a.name == "Width")));
    let Shape::Component(c) = &font.glyph("A").unwrap().layer("m01").unwrap().shapes[0] else { panic!() };
    assert!(c.info.smart_values.iter().any(|v| v.property == "Width" && v.value == 300.0));
}

/// Gives both layers of `_part.bar` a handle anchor for `property`, moving between them, and a
/// `top` anchor.
fn add_handle_anchors(s: &mut Session, property: &str) {
    s.edit("anchors", |font| {
        let mut part = font.glyph_mut("_part.bar")?;
        for (l, x) in part.layers.iter_mut().zip([200.0, 600.0]) {
            l.anchors.push(Anchor::new(property, x, 50.0));
            l.anchors.push(Anchor::new("top", x / 2.0, 100.0));
        }
        Ok(())
    })
    .unwrap();
}

/// `smart.handlesFromPropertyAnchors`: a rename moves the handle anchors to the new name and
/// leaves other anchors alone; an anchor already holding the new name refuses the rename.
#[test]
fn smart_glyph_rename_moves_the_handle_anchors() {
    let mut s = width_session();
    add_handle_anchors(&mut s, "Width");
    let msg = refused(&mut s, "smartGlyph.setProperty", json!({"glyph": "_part.bar", "property": "Width", "name": "top"}));
    assert!(msg.contains("anchor"), "{msg}");
    let r = run(&mut s, "smartGlyph.setProperty", json!({"glyph": "_part.bar", "property": "Width", "name": "Breite"}));
    assert_eq!(r["renamedAnchors"], 2);
    let font = s.font().unwrap();
    for l in &font.glyph("_part.bar").unwrap().layers {
        let names: Vec<&str> = l.anchors.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Breite", "top"]);
    }
}

/// `smartGlyph.setLayerPole` and `smartGlyph.listProperties`: layers by id or name, `none`
/// clears a pole, unknown properties and layers are refused; a 0 to 1 range is a toggle
/// (`smart.zeroOneRangeIsToggle`).
#[test]
fn smart_glyph_set_layer_pole_and_list_properties() {
    let mut s = width_session();
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "_part.bar", "name": "Serif", "min": 0, "max": 1}));
    let list = run(&mut s, "smartGlyph.listProperties", json!({"glyph": "_part.bar"}));
    assert_eq!(list["smart"], true);
    assert_eq!(list["properties"][1], json!({"name": "Serif", "min": 0.0, "max": 1.0, "toggle": true}));
    assert_eq!(list["layers"][0], json!({"id": "m01", "name": "Regular", "master": "m01", "poles": [{"property": "Width", "pole": "min"}]}));
    assert_eq!(list["layers"][1]["name"], "Wide");

    let r = run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "Regular", "property": "Serif", "pole": "max"}));
    assert_eq!((r["layer"].as_str(), r["pole"].as_str()), (Some("m01"), Some("max")));
    run(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "wide", "property": "Width", "pole": "none"}));
    let list = run(&mut s, "smartGlyph.listProperties", json!({"glyph": "_part.bar"}));
    assert_eq!(list["layers"][0]["poles"], json!([{"property": "Width", "pole": "min"}, {"property": "Serif", "pole": "max"}]));
    assert_eq!(list["layers"][1]["poles"], json!([]));

    refused(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "Narrow", "property": "Width", "pole": "min"}));
    refused(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "m01", "property": "Height", "pole": "min"}));
    refused(&mut s, "smartGlyph.setLayerPole", json!({"glyph": "_part.bar", "layer": "m01", "property": "Width", "pole": "top"}));
    assert_eq!(run(&mut s, "smartGlyph.listProperties", json!({"glyph": "B"}))["smart"], false);
}

/// `smartComponent.setValue` and `smart.valuesExtrapolate`: a value inside the range
/// interpolates, one beyond it is accepted and extrapolates; components of glyphs without the
/// property are refused.
#[test]
fn smart_component_set_value_interpolates_and_extrapolates() {
    let mut s = width_session();
    assert!((width_of_a(&s) - 200.0).abs() < 1e-6, "no value draws the master layer's pole");
    let r = run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Width", "value": 400}));
    assert_eq!((r["extrapolates"].as_bool(), r["layer"].as_str()), (Some(false), Some("m01")));
    assert!((width_of_a(&s) - 400.0).abs() < 1e-6);
    let r = run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Width", "value": 700}));
    assert_eq!(r["extrapolates"], true);
    assert!((width_of_a(&s) - 700.0).abs() < 1e-6);

    for (bad, says) in [
        (json!({"glyph": "A", "component": 1, "property": "Width", "value": 1}), "no smart properties"),
        (json!({"glyph": "A", "component": 0, "property": "Height", "value": 1}), "no property"),
        (json!({"glyph": "A", "component": 5, "property": "Width", "value": 1}), "does not resolve"),
        (json!({"glyph": "A", "component": 0, "property": "Width", "value": 2e6}), "within"),
        (json!({"glyph": "A", "component": 0, "property": "Width"}), "required"),
    ] {
        let msg = refused(&mut s, "smartComponent.setValue", bad);
        assert!(msg.contains(says), "{msg}");
    }
}

/// `smart.glyphDetection`: `canBeSmart` for glyphs without properties, by name, by code point and by the glyph data.
#[test]
fn radicals_jamo_and_named_parts_can_be_smart() {
    let mut s = session();
    // A name that says nothing, encoded as a radical, a Jamo of extended block A and a CJK ideograph.
    let encoded = [("water", 0x2F54), ("initial", 0xA960), ("one", 0x4E00)];
    let names = ["_smart.arm", "uni2E80", "uni2F00.alt", "kiyeokCho-ko", "hieuhsiosCho-ko.alt", "ga-ko", "kiyeokCompa-ko", "_corner.serif"];
    s.edit("more glyphs", |font| {
        for name in names {
            font.glyphs.push(Glyph::new(name));
        }
        for (name, cp) in encoded {
            let mut g = Glyph::new(name);
            g.unicodes.push(cp);
            font.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    for (name, can) in [
        ("_part.bar", true),
        ("_smart.arm", true),
        ("uni2E80", true),
        ("uni2F00.alt", true),
        ("kiyeokCho-ko", true),
        ("hieuhsiosCho-ko.alt", true),
        ("water", true),
        ("initial", true),
        ("one", false),
        ("ga-ko", false),
        ("kiyeokCompa-ko", false),
        ("_corner.serif", false),
        ("B", false),
    ] {
        let r = run(&mut s, "smartGlyph.listProperties", json!({"glyph": name}));
        assert_eq!((&r["canBeSmart"], &r["smart"]), (&json!(can), &json!(false)), "{name}");
    }
    // Any glyph with a property is a smart glyph.
    run(&mut s, "smartGlyph.addProperty", json!({"glyph": "B", "name": "Width"}));
    let r = run(&mut s, "smartGlyph.listProperties", json!({"glyph": "B"}));
    assert_eq!((&r["canBeSmart"], &r["smart"]), (&json!(true), &json!(true)));
}

/// `layers.useAsMaster` in a smart glyph: the master layer keeps the ends of the properties it draws, so a component
/// at a middle value draws the same after swapping in an identical backup.
#[test]
fn use_as_master_keeps_the_poles_of_a_smart_glyph() {
    let mut s = width_session();
    run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Width", "value": 300}));
    assert!((width_of_a(&s) - 300.0).abs() < 1e-6);
    let before = s.font().unwrap().glyph("_part.bar").unwrap().layer("m01").unwrap().info.attrs.clone();
    assert_eq!(before.smart_poles.len(), 1);
    let backup = run(&mut s, "layers.addBackupLayer", json!({"glyphs": ["_part.bar"]}))["layer"].clone();
    let r = run(&mut s, "layers.useAsMaster", json!({"glyphs": ["_part.bar"], "layer": backup}));
    let part = s.font().unwrap().glyph("_part.bar").unwrap();
    assert_eq!(part.layer("m01").unwrap().info.attrs, before);
    let kept = part.layers.iter().find(|l| r["backup"] == l.id.as_str()).unwrap();
    assert!(kept.info.attrs.is_empty(), "the new backup draws no end of the range");
    assert!((width_of_a(&s) - 300.0).abs() < 1e-6, "{}", width_of_a(&s));
}

/// The canvas draws and fills the layer one edits with its smart components at their values, also one inside a plain
/// component and a mirrored one, whose contours keep their direction.
#[test]
fn the_canvas_draws_and_fills_a_letter_by_the_values_of_its_smart_components() {
    let mut s = width_session();
    s.edit("setup", |font| {
        font.glyph_mut("B")?.layer_mut("m01").unwrap().shapes.clear();
        // The components stay where they are put: a command places aligned ones anew.
        let fixed = |shapes: &mut Vec<Shape>| {
            for shape in shapes {
                if let Shape::Component(c) = shape {
                    c.info.alignment = Alignment::Disabled;
                }
            }
        };
        let mut a = font.glyph_mut("A")?;
        let shapes = &mut a.layer_mut("m01").unwrap().shapes;
        fixed(shapes);
        // While it was aligned it stood at 0.
        let Some(Shape::Component(c)) = shapes.first_mut() else { panic!("no component") };
        c.transform = Component::new("_part.bar", 10.0, 0.0).transform;
        drop(a);
        let mut around = Glyph::new("around");
        let mut l = Layer::new("m01", 600.0);
        l.shapes.push(Shape::Component(Component::new("A", 5.0, 0.0)));
        fixed(&mut l.shapes);
        around.layers.push(l);
        font.glyphs.push(around);
        Ok(())
    })
    .unwrap();
    let drawn = |s: &Session, glyph: &str| {
        use glyphcraft_engine::cmd::{layer_display, stroke};
        let font = s.font().unwrap();
        let glyph = font.glyph(glyph).unwrap();
        let layer = glyph.layer("m01").unwrap();
        let shown = layer_display::display(font, None, glyph, layer, &font.masters[0], glyphcraft_engine::model::LayerSide::Foreground).1;
        let fill = stroke::OpenCorners::of(font).fill(font, &glyph.name, layer, &stroke::CornerCache::default()).unwrap();
        assert_eq!(fill.bounding_box(), shown.outline.bounding_box(), "the fill lies in the outline");
        assert_eq!(layer_display::canvas_outline(font, layer).bounding_box(), shown.outline.bounding_box());
        (shown.outline.bounding_box(), fill.area())
    };
    for value in [200.0, 400.0] {
        run(&mut s, "smartComponent.setValue", json!({"glyph": "A", "component": 0, "property": "Width", "value": value}));
        let (a, area) = drawn(&s, "A");
        assert_eq!((a.x0, a.x1), (10.0, 10.0 + value));
        assert_eq!(area.abs(), value * 100.0);
        let (c, inner) = drawn(&s, "around");
        assert_eq!((c.x0, c.x1, inner), (15.0, 15.0 + value, area), "inside a plain component");
    }
    let (_, upright) = drawn(&s, "A");
    s.edit("mirror", |font| {
        let mut a = font.glyph_mut("A")?;
        let Some(Shape::Component(c)) = a.layer_mut("m01").unwrap().shapes.first_mut() else { panic!("no component") };
        c.transform = glyphcraft_engine::model::Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        Ok(())
    })
    .unwrap();
    let (a, area) = drawn(&s, "A");
    assert_eq!((a.x0, a.x1, area), (-400.0, 0.0, upright), "mirrored, in the direction it had");
}

/// The canvas draws a component by the layer it is pinned to and at the location it has of its own, not as its glyph is in
/// the edited master, and a mirrored one keeps the direction of its contours.
#[test]
fn the_canvas_draws_a_pinned_component_from_its_layer_or_location() {
    use glyphcraft_engine::cmd::layer_display::canvas_outline;
    use glyphcraft_engine::model::{Axis, Font, GlyphTable, Master, Transform};
    let mut font = Font::new("Pinned");
    font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
    let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: PerAxis::as_read(vec![at]), ..Master::default() };
    font.masters = Arc::new(vec![master("thin", 100.0), master("black", 900.0)]);
    let mut part = Glyph::new("part");
    let mut whole = Glyph::new("whole");
    for (id, width) in [("thin", 100.0), ("black", 500.0)] {
        let mut l = Layer::new(id, 600.0);
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, width, 100.0)));
        part.layers.push(l);
        let mut l = Layer::new(id, 600.0);
        l.shapes.push(Shape::Component(Component::new("part", 10.0, 0.0)));
        whole.layers.push(l);
    }
    font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(part), Arc::new(whole)]);
    let drawn = |font: &Font| {
        let outline = canvas_outline(font, font.glyph("whole").unwrap().layer("thin").unwrap());
        (outline.bounding_box().x0, outline.bounding_box().x1, outline.area())
    };
    let set = |font: &mut Font, change: &dyn Fn(&mut Component)| {
        let mut whole = font.glyph_mut("whole").unwrap();
        let Some(Shape::Component(c)) = whole.layer_mut("thin").unwrap().shapes.first_mut() else { panic!("no component") };
        change(c);
    };
    let (x0, x1, area) = drawn(&font);
    assert_eq!((x0, x1), (10.0, 110.0));
    let mut pinned = font.clone();
    set(&mut pinned, &|c| c.info.master_id = Some("black".into()));
    assert_eq!(drawn(&pinned), (10.0, 510.0, area * 5.0), "pinned to a layer");
    set(&mut pinned, &|c| c.transform = Transform::Matrix([-1.0, 0.0, 0.0, 1.0, 10.0, 0.0]));
    assert_eq!(drawn(&pinned), (-490.0, 10.0, area * 5.0), "mirrored");
    set(&mut font, &|c| c.set_location(&[("wght".to_string(), 500.0)].into_iter().collect()));
    assert_eq!(drawn(&font), (10.0, 310.0, area * 3.0), "at a location of its own");
}
