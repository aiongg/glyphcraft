//! Instance and master commands: Add Instance for Each Master, Instance as Master (the
//! handbook's Thin–Regular–Bold example), Add Variable Font Setting, Add Other Font (several fonts
//! combined as masters) and Generate Instances, on fonts built in code.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_engine::interp::Designspace;
use glyphcraft_engine::interp::designspace::Location;
use glyphcraft_engine::interp::instance::{InterpOptions, instance_font, master_weights};
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_model::plist::{Number, Str, Value as Plist};
use glyphcraft_model::{Axis, Component, Font, Glyph, Instance, Layer, Master, Param, Path, PerAxis, Shape, SourceFormat, StyleClass};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs a command that must be refused, with a message holding `needle`, and leave the font as it
/// was: the very same pointer.
fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = Arc::clone(&s.doc().unwrap().font);
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{id} {p}: {message}"),
        other => panic!("{id} {p}: expected a refusal naming `{needle}`, got {other:?}"),
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p}: a refused command changed the font");
}

fn font(s: &Session) -> &Font {
    s.font().unwrap()
}

fn x_height(font: &Font, master: usize) -> f64 {
    let i = font.metrics.iter().position(|d| d.kind == "x-height").unwrap();
    font.masters[master].metric_values.on(font.metrics[i].id).unwrap().pos
}

/// The right edge of the first path of `glyph`'s layer `layer`.
fn right_edge(font: &Font, glyph: &str, layer: &str) -> f64 {
    let l = font.glyph(glyph).unwrap().layers.iter().find(|l| l.id == layer).unwrap();
    match l.shapes.first() {
        Some(Shape::Path(p)) => p.nodes.iter().map(|n| n.x).fold(f64::NEG_INFINITY, f64::max),
        other => panic!("{glyph}/{layer}: expected a path, got {other:?}"),
    }
}

/// The handbook's example: masters Thin (`m01`, wght 100) and Bold (`m02`, wght 700); instances
/// Thin, Light (250), Regular (400), Semibold (550) and Bold. `a` is a box whose right edge runs
/// from 150 to 350; `b` has an intermediate layer under Bold at wght 400 with its right edge at
/// 300, off the straight line. x-height 500 and 540; T–o −40 and −100.
fn thin_bold() -> Session {
    let mut f = Font::new("Test");
    f.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
    {
        let masters = Arc::make_mut(&mut f.masters);
        let thin = &mut masters[0];
        thin.name = "Thin".into();
        thin.location = PerAxis::as_read(vec![100.0]);
        let bold = Master {
            id: "m02".into(),
            name: "Bold".into(),
            location: PerAxis::as_read(vec![700.0]),
            metric_values: thin.metric_values.clone(),
            ..Default::default()
        };
        masters.push(bold);
    }
    f.set_metric_pos("m01", "x-height", 500.0).unwrap();
    f.set_metric_pos("m02", "x-height", 540.0).unwrap();
    for i in 0..f.glyphs.len() {
        let mut g = f.glyphs.get_mut_at(i).unwrap();
        let width = g.layers[0].width;
        let mut bold = Layer::new("m02", width);
        match g.name.as_str() {
            "a" => {
                g.layers[0].width = 200.0;
                g.layers[0].shapes.push(Shape::Path(Path::rect(50.0, 0.0, 150.0, 500.0)));
                bold.width = 400.0;
                bold.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 350.0, 500.0)));
            }
            "b" => {
                g.layers[0].width = 200.0;
                g.layers[0].shapes.push(Shape::Path(Path::rect(50.0, 0.0, 150.0, 500.0)));
                bold.width = 400.0;
                bold.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 350.0, 500.0)));
                let mut brace = Layer::new("m02", 300.0);
                brace.id = "brace-b".into();
                brace.info.name = Some("{400}".into());
                brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(400.0)]);
                brace.shapes.push(Shape::Path(Path::rect(50.0, 0.0, 300.0, 500.0)));
                g.layers.push(bold);
                g.layers.push(brace);
                continue;
            }
            _ => {}
        }
        g.layers.push(bold);
    }
    let k = Arc::make_mut(&mut f.kerning);
    k.ltr.set("m01", "T", "o", -40.0);
    k.ltr.set("m02", "T", "o", -100.0);
    let instances = Arc::make_mut(&mut f.instances);
    for (name, w) in [("Thin", 100.0), ("Light", 250.0), ("Regular", 400.0), ("Semibold", 550.0), ("Bold", 700.0)] {
        instances.push(Instance { name: name.into(), location: PerAxis::as_read(vec![w]), ..Instance::default() });
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();
    s
}

fn instance_index(font: &Font, name: &str) -> usize {
    font.instances.iter().position(|i| i.name == name).unwrap()
}

#[test]
fn add_instance_for_each_master_places_one_instance_on_every_master() {
    let mut s = thin_bold();
    run(&mut s, "font.instance.remove", json!({"instances": ["Thin", "Bold"]}));
    let before = font(&s).instances.len();
    let out = run(&mut s, "font.instance.addForEachMaster", json!({}));
    let made = out["instances"].as_array().unwrap();
    assert_eq!(made.len(), 2);
    assert_eq!(made[0]["name"], "Thin");
    assert_eq!(made[1]["master"], "m02");
    let f = font(&s);
    assert_eq!(f.instances.len(), before + 2);
    let bold = &f.instances[instance_index(f, "Bold")];
    assert_eq!((&*bold.location.in_order(&f.axes), bold.kind.as_deref()), (&[700.0][..], None));

    let out = run(&mut s, "font.instance.addForEachMaster", json!({}));
    assert_eq!(out["instances"], json!([]), "each place has its instance already");
    assert_eq!(out["present"], json!([{"name": "Thin", "master": "m01"}, {"name": "Bold", "master": "m02"}]));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s).instances.len(), before, "one undo step removes every instance it added, and the second call made none");
    let out = run(&mut s, "font.instance.addForEachMaster", json!({"masters": ["Bold"]}));
    assert_eq!(out["instances"].as_array().unwrap().len(), 1);
    refused(&mut s, "font.instance.addForEachMaster", json!({"masters": ["Black"]}), "Black");
}

#[test]
fn an_instance_for_a_master_has_the_classes_of_its_place() {
    let mut f = font(&thin_bold()).clone();
    f.axes.edit().push(Axis { name: "Width".into(), tag: "wdth".into(), ..Default::default() });
    let ends = [("Thin", [20.0, 60.0], 100.0, 3.0), ("Bold", [200.0, 90.0], 800.0, 5.0)];
    for (master, (_, place, ..)) in Arc::make_mut(&mut f.masters).iter_mut().zip(ends) {
        master.location = PerAxis::as_read(place.to_vec());
    }
    let class = |number| Some(StyleClass::Number(number));
    let stated = ends.map(|(name, place, weight, width)| Instance {
        name: name.into(),
        location: PerAxis::as_read(place.to_vec()),
        weight_class: class(weight),
        width_class: class(width),
        ..Instance::default()
    });
    *Arc::make_mut(&mut f.instances) = stated.into();
    let classes = |f: &Font| -> Vec<_> { f.instances.iter().map(|i| (i.name.clone(), i.weight_class.clone(), i.width_class.clone())).collect() };
    let stated = classes(&f);
    // The two instances left state the same classes at the other two corners.
    for (inst, width) in Arc::make_mut(&mut f.instances).iter_mut().zip([(90.0, 5.0), (60.0, 3.0)]) {
        inst.name = format!("{} other", inst.name);
        let weight = *inst.location.in_order(&f.axes).first().unwrap();
        inst.location = PerAxis::as_read(vec![weight, width.0]);
        inst.width_class = class(width.1);
    }
    let mut s = Session::new();
    s.add_document(f, None).unwrap();

    run(&mut s, "font.instance.addForEachMaster", json!({}));
    let made: Vec<_> = classes(font(&s)).into_iter().filter(|(name, ..)| !name.ends_with("other")).collect();
    // Each stands by weight among those of its width, so the two can come in either order.
    assert_eq!(made.len(), stated.len());
    assert!(stated.iter().all(|one| made.contains(one)), "{made:?}");
}

#[test]
fn instance_as_master_matches_the_handbook_thin_regular_bold_example() {
    let mut s = thin_bold();
    let opts = InterpOptions::default();
    let before = Arc::clone(&s.doc().unwrap().font);
    let light_before = instance_font(&before, instance_index(&before, "Light"), &opts).unwrap();
    let semibold_before = instance_font(&before, instance_index(&before, "Semibold"), &opts).unwrap();

    let out = run(&mut s, "font.instance.toMaster", json!({"instance": "Regular"}));
    assert_eq!(out["master"]["name"], "Regular");
    let id = out["master"]["id"].as_str().unwrap().to_string();
    let f = Arc::clone(&s.doc().unwrap().font);
    assert_eq!(f.masters.len(), 3);
    let regular = f.masters.iter().position(|m| m.id == id).unwrap();
    assert_eq!(*f.masters[regular].location.in_order(&f.axes), [400.0]);
    // Halfway between Thin and Bold: outlines, width, metrics and kerning.
    assert!((right_edge(&f, "a", &id) - 250.0).abs() < 1e-9);
    assert!((f.glyph("a").unwrap().layers.iter().find(|l| l.id == id).unwrap().width - 300.0).abs() < 1e-9);
    assert!((x_height(&f, regular) - 520.0).abs() < 1e-9);
    assert!((f.kerning.ltr.get(&id, "T", "o").unwrap() + 70.0).abs() < 1e-9);

    // Light now interpolates Thin and Regular, Regular uses its master alone, Semibold
    // interpolates Regular and Bold.
    let ds = Designspace::new(&f).unwrap();
    let weights = |w: f64| -> Vec<(String, f64)> {
        master_weights(&ds, &Location(vec![w]), &opts).unwrap().into_iter().filter(|(_, x)| x.abs() > 1e-12).collect()
    };
    let names = |w: f64| -> Vec<String> {
        let mut n: Vec<String> = weights(w).into_iter().map(|(id, _)| f.masters.iter().find(|m| m.id == id).unwrap().name.clone()).collect();
        n.sort();
        n
    };
    assert_eq!(names(250.0), ["Regular", "Thin"]);
    assert_eq!(names(400.0), ["Regular"]);
    assert_eq!(names(550.0), ["Bold", "Regular"]);

    // The neighbouring instances export as they did: the new master lies on the line between the
    // old ones.
    let light_after = instance_font(&f, instance_index(&f, "Light"), &opts).unwrap();
    let semibold_after = instance_font(&f, instance_index(&f, "Semibold"), &opts).unwrap();
    let edge = |font: &Font| right_edge(font, "a", &font.masters[0].id);
    assert!((edge(&light_before) - edge(&light_after)).abs() < 1e-9);
    assert!((edge(&semibold_before) - edge(&semibold_after)).abs() < 1e-9);
    assert!((edge(&light_after) - 200.0).abs() < 1e-9);

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s).masters.len(), 2, "Instance as Master is one undo step");
}

#[test]
fn instance_as_master_takes_the_place_of_an_intermediate_layer_at_its_location() {
    let mut s = thin_bold();
    let out = run(&mut s, "font.instance.toMaster", json!({"instance": "Regular"}));
    let id = out["master"]["id"].as_str().unwrap().to_string();
    assert_eq!(out["removedLayers"], json!([{"glyph": "b", "layer": "brace-b"}]));
    let f = font(&s);
    let b = f.glyph("b").unwrap();
    assert!(b.layers.iter().all(|l| l.id != "brace-b"));
    // The intermediate layer's design, not the straight line's 250.
    assert!((right_edge(f, "b", &id) - 300.0).abs() < 1e-9);
}

/// The right side of `c` follows `a`. Bold has it out of step; the masters made from it do not take that over.
#[test]
fn a_new_master_has_the_sides_that_follow_another_letter_in_line() {
    let mut s = thin_bold();
    s.edit("a follower", |f| {
        let mut c = f.glyph_mut("c")?;
        c.info.metrics_keys.right = Some("=a".into());
        for (layer, width, right) in [("m01", 200.0, 150.0), ("m02", 340.0, 350.0)] {
            let layer = c.layer_mut(layer).unwrap();
            layer.width = width;
            layer.shapes.push(Shape::Path(Path::rect(50.0, 0.0, right, 500.0)));
        }
        Ok(())
    })
    .unwrap();
    let before = Arc::clone(&s.doc().unwrap().font);
    let right =
        |s: &mut Session, glyph: &str, layer: &str| run(s, "spacing.getMetrics", json!({"glyph": glyph, "layer": layer}))["right"].as_f64().unwrap();
    assert_eq!((right(&mut s, "a", "m02"), right(&mut s, "c", "m02")), (50.0, -10.0));

    let black = json!({"axis": "wght", "from": {"id": "m02"}, "location": 900, "name": "Black"});
    for (command, params) in [("font.instance.toMaster", json!({"instance": "Regular"})), ("font.addVariation", black)] {
        let out = run(&mut s, command, params);
        let id = out["master"]["id"].as_str().unwrap().to_string();
        assert!(!out["warnings"].to_string().contains("metrics keys"), "{command}: {out}");
        assert_eq!((right(&mut s, "a", &id), right(&mut s, "c", &id)), (50.0, 50.0), "{command}");
        assert_eq!(right(&mut s, "c", "m02"), -10.0, "{command} leaves the drawing it starts from alone");
        run(&mut s, "edit.undo", json!({}));
        assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{command} is one undo step");
    }
}

#[test]
fn instance_as_master_refuses_variable_settings() {
    let mut s = thin_bold();
    run(&mut s, "font.instance.addVariableFontSetting", json!({"name": "Variable"}));
    refused(&mut s, "font.instance.toMaster", json!({"instance": "Variable"}), "variable font setting");
}

#[test]
fn add_variable_font_setting_adds_a_variable_entry_and_warns_on_a_taken_name() {
    let mut s = thin_bold();
    let out = run(&mut s, "font.instance.addVariableFontSetting", json!({}));
    assert_eq!(out["name"], "Regular");
    let index = out["index"].as_u64().unwrap() as usize;
    let setting = &font(&s).instances[index];
    assert_eq!(setting.kind.as_deref(), Some("variable"));
    assert!(out["warnings"].as_array().unwrap().is_empty(), "a static instance called Regular does not clash with a setting");
    let again = run(&mut s, "font.instance.addVariableFontSetting", json!({"name": "Regular"}));
    assert_eq!(again["warnings"].as_array().unwrap().len(), 1);
    refused(&mut s, "font.instance.addVariableFontSetting", json!({"name": "  "}), "empty");
}

/// "Sans" (active, Regular at wght 400) and "Sans Black" (Black at wght 900: `A` drawn, no `b`,
/// an extra glyph, x-height 530, T–o −80).
fn two_fonts() -> Session {
    let mut sans = Font::new("Sans");
    sans.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
    Arc::make_mut(&mut sans.masters)[0].location = PerAxis::as_read(vec![400.0]);
    let mut black = Font::new("Sans Black");
    black.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
    {
        let m = &mut Arc::make_mut(&mut black.masters)[0];
        m.name = "Black".into();
        m.location = PerAxis::as_read(vec![900.0]);
    }
    black.glyph_mut("A").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(20.0, 0.0, 680.0, 700.0)));
    black.glyphs.remove("b");
    let mut extra = Glyph::new("extra");
    extra.layers.push(Layer::new("m01", 500.0));
    black.glyphs.push(extra);
    black.set_metric_pos("m01", "x-height", 530.0).unwrap();
    Arc::make_mut(&mut black.kerning).ltr.set("m01", "T", "o", -80.0);
    let mut s = Session::new();
    s.add_document(sans, None).unwrap();
    s.add_document(black, None).unwrap();
    run(&mut s, "document.activate", json!({"index": 0}));
    s
}

#[test]
fn a_master_from_a_font_with_other_units_per_em_is_scaled() {
    let mut s = two_fonts();
    run(&mut s, "font.info.set", json!({"values": {"unitsPerEm": 2000}}));
    let out = run(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": "Black"}]}));
    let id = out["masters"][0]["id"].as_str().unwrap().to_string();
    let f = font(&s);
    let m = f.masters.iter().position(|m| m.id == id).unwrap();
    assert!((x_height(f, m) - 1060.0).abs() < 1e-9);
    assert_eq!(f.kerning.ltr.get(&id, "T", "o"), Some(-160.0));
    assert!(out["warnings"].to_string().contains("scaled to the 2000"), "{}", out["warnings"]);
    assert_eq!(s.documents()[1].font.units_per_em, 1000);
}

#[test]
fn fonts_open_as_masters_through_add_other_font() {
    let mut s = two_fonts();
    let out = run(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": "Black"}]}));
    let made = &out["masters"][0];
    assert_eq!(made["name"], "Black");
    assert_eq!(made["from"], json!({"document": 1, "master": "m01"}));
    let id = made["id"].as_str().unwrap().to_string();
    let f = font(&s);
    assert_eq!(f.family_name, "Sans");
    assert_eq!(f.masters.len(), 2);
    let m = f.masters.iter().position(|m| m.id == id).unwrap();
    assert_eq!(*f.masters[m].location.in_order(&f.axes), [900.0]);
    assert!((x_height(f, m) - 530.0).abs() < 1e-9);
    assert_eq!(f.glyph("A").unwrap().layers.iter().find(|l| l.id == id).unwrap().shapes.len(), 1);
    // A glyph the other font lacks gets an empty layer; one only it has is not added.
    assert!(f.glyph("b").unwrap().layers.iter().find(|l| l.id == id).unwrap().shapes.is_empty());
    assert!(f.glyph("extra").is_none());
    assert_eq!(f.kerning.ltr.get(&id, "T", "o"), Some(-80.0));
    assert_eq!(out["warnings"].as_array().unwrap().len(), 2);
    // The other document is untouched.
    assert_eq!(s.documents()[1].font.masters.len(), 1);

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s).masters.len(), 1, "Add Other Font is one undo step");
    refused(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 7, "master": "Black"}]}), "no open document");
    refused(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": "Light"}]}), "Light");
    refused(&mut s, "font.master.addFromOtherFont", json!({"sources": []}), "empty");
}

/// The named glyph comes with what its component needs, drawn in the new master and empty in the old one.
#[test]
fn glyphs_of_the_other_font_come_along_when_they_are_named() {
    let mut s = two_fonts();
    run(&mut s, "document.activate", json!({"index": 1}));
    s.edit("an accented letter", |font| {
        font.glyph_mut("extra")?.layer_mut("m01").unwrap().shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        let mut accented = Glyph::new("extra.accent");
        let mut layer = Layer::new("m01", 510.0);
        layer.shapes.push(Shape::Component(Component::new("extra", 0.0, 0.0)));
        accented.layers.push(layer);
        accented.kern_groups.right = Some("extra".into());
        font.glyphs.push(accented);
        Ok(())
    })
    .unwrap();
    run(&mut s, "document.activate", json!({"index": 0}));
    let source = json!([{"font": 1, "master": "Black"}]);
    refused(&mut s, "font.master.addFromOtherFont", json!({"sources": source, "addGlyphs": ["nowhere"]}), "nowhere");
    let out = run(&mut s, "font.master.addFromOtherFont", json!({"sources": source, "addGlyphs": ["extra.accent"]}));
    let id = out["masters"][0]["id"].as_str().unwrap();
    let f = font(&s);
    for name in ["extra", "extra.accent"] {
        let shapes: Vec<(bool, usize)> = f.glyph(name).unwrap().layers.iter().map(|l| (l.id == id, l.shapes.len())).collect();
        assert_eq!(shapes, [(false, 0), (true, 1)], "{name}");
    }
    assert_eq!(f.glyph("extra.accent").unwrap().kern_groups.right.as_deref(), Some("extra"));
    run(&mut s, "edit.undo", json!({}));
    assert!(font(&s).glyph("extra").is_none());
}

/// [`two_fonts`] with Black at `at` of its own axis, and the points of the axis maps of both, `(user, design)`; none leaves a
/// font without one.
fn mapped_fonts(sans: &[(f64, f64)], black: &[(f64, f64)], at: f64) -> Session {
    let mut s = two_fonts();
    for (index, points) in [(1, black), (0, sans)] {
        run(&mut s, "document.activate", json!({"index": index}));
        s.edit("a map", |font| {
            if index == 1 {
                Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![at]);
            }
            if !points.is_empty() {
                let params = glyphcraft_engine::interp::params::set_axis_mappings(&font.info.params, "wght", points).unwrap();
                Arc::make_mut(&mut font.info).params = params;
            }
            Ok(())
        })
        .unwrap();
    }
    s
}

/// Where the added master lies on the weight axis, and which weight people see there.
fn black_added(s: &mut Session) -> (f64, f64) {
    let out = run(s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": "Black"}]}));
    assert!(!out["warnings"].to_string().contains("axis mapping"), "{out}");
    let at = font(s).masters[1].location.design(&font(s).axes, 0);
    (at, glyphcraft_model::axes::mapping(font(s), 0).to_user(at))
}

/// Black is 700 at 170 of its own axis. Its place in Sans is that of 700 there, not 170.
#[test]
fn a_master_from_another_font_stands_at_the_weight_people_see() {
    let black = [(400.0, 90.0), (700.0, 170.0)];
    let mut s = mapped_fonts(&[(400.0, 400.0), (700.0, 710.0)], &black, 170.0);
    assert_eq!(black_added(&mut s), (710.0, 700.0));
    // Without a map the numbers of the axis are what people see.
    assert_eq!(black_added(&mut mapped_fonts(&[], &black, 170.0)), (700.0, 700.0));
    // Both have the same one.
    assert_eq!(black_added(&mut mapped_fonts(&black, &black, 133.7)).0, 133.7);
}

/// The map of Sans ends at 600: it goes on as its last part does, and as far as the new master.
#[test]
fn the_axis_map_reaches_a_master_that_was_added_beyond_it() {
    let mut s = mapped_fonts(&[(400.0, 400.0), (600.0, 644.0)], &[(400.0, 90.0), (700.0, 170.0)], 170.0);
    assert_eq!(black_added(&mut s), (766.0, 700.0));
    let points = glyphcraft_model::axes::mapping_parameter(font(&s), "wght").unwrap();
    assert_eq!(points, [(400.0, 400.0), (600.0, 644.0), (700.0, 766.0)]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(glyphcraft_model::axes::mapping_parameter(font(&s), "wght").unwrap().len(), 2, "one undo step");
}

/// Sans has no map of its own: its styles say that 700 is at 170, though its only master is at 90.
#[test]
fn the_styles_of_a_font_say_where_an_added_master_stands() {
    let mut s = mapped_fonts(&[], &[], 700.0);
    s.edit("one master", |font| {
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![90.0]);
        Arc::make_mut(&mut font.instances).clear();
        Ok(())
    })
    .unwrap();
    for (name, class, at) in [("Light", 300, 40), ("Regular", 400, 90), ("Bold", 700, 170)] {
        run(&mut s, "font.instance.add", json!({"styleName": name, "axes": {"wght": at}, "weightClass": class}));
    }
    assert_eq!(black_added(&mut s), (170.0, 700.0));
}

/// A font with the masters ExtraLight, Regular and Bold on a weight axis, whose map `points` holds as `(user, design)`, in front
/// of a font without axes and with one master, Regular, that `change` makes ready.
fn weights_and_a_loose_font(points: [(f64, f64); 3], change: impl FnOnce(&mut Font)) -> Session {
    let mut sans = Font::new("Sans");
    sans.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() });
    Arc::make_mut(&mut sans.info).params = glyphcraft_engine::interp::params::set_axis_mappings(&sans.info.params, "wght", &points).unwrap();
    let first = &mut Arc::make_mut(&mut sans.masters)[0];
    (first.name, first.location) = ("ExtraLight".into(), PerAxis::as_read(vec![points[0].1]));
    let mut loose = Font::new("Loose");
    loose.glyphs.remove("b");
    change(&mut loose);
    let mut s = Session::new();
    s.add_document(sans, None).unwrap();
    for (name, (_, at)) in [("Regular", points[1]), ("Bold", points[2])] {
        run(&mut s, "font.master.add", json!({"name": name, "axes": {"wght": at}}));
    }
    s.add_document(loose, None).unwrap();
    run(&mut s, "document.activate", json!({"index": 0}));
    s
}

/// A font without axes says by its weight class where its master stands; one that says nothing puts it where the default master
/// is. Never at 0, which would widen the axis, and never under a name that is taken.
#[test]
fn a_master_of_a_font_without_axes_stands_at_its_weight_class() {
    let same = [(200.0, 200.0), (400.0, 400.0), (700.0, 700.0)];
    let mapped = [(200.0, 40.0), (400.0, 90.0), (700.0, 180.0)];
    fn class(font: &mut Font, class: i64) {
        Arc::make_mut(&mut font.info).params.set("weightClass", Plist::Number(Number::int(class)));
    }
    fn style(font: &mut Font, class: Option<f64>) {
        let style = Instance { name: "Only".into(), weight_class: class.map(StyleClass::Number), ..Default::default() };
        Arc::make_mut(&mut font.instances).push(style);
    }
    let unstated = "master `Regular copy` stands where master `ExtraLight` does, since its font gives no place on `Weight`";
    let taken = "master `Regular copy` stands where master `Regular` does: move one";
    #[allow(clippy::type_complexity)]
    let cases: [(&str, [(f64, f64); 3], fn(&mut Font), f64, Option<&str>); 7] = [
        ("nothing", same, |_| {}, 200.0, Some(unstated)),
        ("nothing, with a map", mapped, |_| {}, 40.0, Some(unstated)),
        ("the class of the font", same, |f| class(f, 600), 600.0, None),
        ("the class of the font, with a map", mapped, |f| class(f, 550), 135.0, None),
        ("the class of its style", same, |f| style(f, Some(300.0)), 300.0, None),
        ("a style without a class is Regular", same, |f| style(f, None), 400.0, Some(taken)),
        ("a compiled font of class 400", same, |f| f.source.format = SourceFormat::Binary, 400.0, Some(taken)),
    ];
    for (case, points, change, at, notice) in cases {
        let mut s = weights_and_a_loose_font(points, change);
        let before = Font::clone(font(&s));
        let out = run(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": 0}]}));
        let f = font(&s);
        let added = f.masters.last().unwrap();
        assert_eq!((added.name.as_str(), added.location.design(&f.axes, 0)), ("Regular copy", at), "{case}: {out}");
        assert_eq!(out["masters"][0]["name"], "Regular copy", "{case}");
        // The window shows the first warning; the glyph `b` that is missing has one too.
        match notice {
            Some(notice) => assert!(out["warnings"][0].as_str().unwrap().starts_with(notice), "{case}: {out}"),
            None => assert!(!out["warnings"].to_string().contains("stands where"), "{case}: {out}"),
        }
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(*font(&s), before, "{case}: undone");
    }
}

/// Light at 40 and Bold at 180 of the axis are 300 and 700 by their Axis Locations alone.
fn located_fonts() -> Session {
    let mut s = weights_and_a_loose_font([(300.0, 40.0), (400.0, 75.0), (700.0, 180.0)], |f| {
        Arc::make_mut(&mut f.info).params.set("weightClass", Plist::Number(Number::int(500)));
    });
    run(&mut s, "font.master.remove", json!({"masters": ["Regular"]}));
    s.edit("Axis Locations", |font| {
        Arc::make_mut(&mut font.info).params.remove("Axis Mappings");
        for (m, user) in Arc::make_mut(&mut font.masters).iter_mut().zip([300.0, 700.0]) {
            let at = [glyphcraft_engine::interp::params::AxisLocationEntry { axis: "Weight".into(), location: user }];
            m.params = glyphcraft_engine::interp::params::set_axis_location(&m.params, &at).unwrap();
        }
        Ok(())
    })
    .unwrap();
    s
}

/// The map that the masters' Axis Locations make needs one on every master. A master that comes without gets the value of its
/// place, so the weights of the others stay.
#[test]
fn a_new_master_keeps_the_map_of_the_axis_locations() {
    let map = |s: &Session| glyphcraft_model::axes::mapping(font(s), 0).pairs().to_vec();
    let (light, bold) = ((300.0, 40.0), (700.0, 180.0));
    assert_eq!(map(&located_fonts()), [light, bold]);
    let from_font = json!({"sources": [{"font": 1, "master": 0}]});
    let cases = [
        ("font.master.addFromOtherFont", from_font.clone(), vec![light, (500.0, 110.0), bold]),
        ("font.master.add", json!({"name": "Middle", "axes": {"wght": 110}}), vec![light, (500.0, 110.0), bold]),
        ("font.master.add", json!({"name": "Beside Light"}), vec![light, bold]),
        ("font.master.duplicate", json!({"masters": ["Bold"], "axes": {"wght": 250}}), vec![light, bold, (900.0, 250.0)]),
        ("font.master.duplicate", json!({"masters": ["Bold"]}), vec![light, bold]),
    ];
    for (id, params, expected) in cases {
        let mut s = located_fonts();
        let out = run(&mut s, id, params.clone());
        assert_eq!(font(&s).masters.len(), 3);
        assert_eq!(map(&s), expected, "{id} {params}: {out}");
        assert!(!out["warnings"].to_string().contains("far from"), "{id}: {out}");
    }
    // An Axis Location the other font gives for an axis of its own says nothing here.
    let mut s = located_fonts();
    run(&mut s, "document.activate", json!({"index": 1}));
    s.edit("another axis", |font| {
        let at = [glyphcraft_engine::interp::params::AxisLocationEntry { axis: "Grade".into(), location: 7.0 }];
        let m = &mut Arc::make_mut(&mut font.masters)[0];
        m.params = glyphcraft_engine::interp::params::set_axis_location(&m.params, &at).unwrap();
        Ok(())
    })
    .unwrap();
    run(&mut s, "document.activate", json!({"index": 0}));
    run(&mut s, "font.master.addFromOtherFont", from_font);
    assert_eq!(map(&s), [light, (500.0, 110.0), bold]);
}

/// On an axis without a map the class is taken for the place. Far from the other masters the axis has numbers of another kind,
/// unless those are classes too.
#[test]
fn a_class_far_from_the_masters_of_an_axis_without_a_map_is_reported() {
    let cases: [(&str, &[f64], f64, Option<&str>); 9] = [
        ("wght", &[40.0, 180.0], 500.0, Some("masters at 40 to 180")),
        ("wght", &[100.0, 200.0], 400.0, Some("masters at 100 to 200")),
        ("wght", &[90.0], 700.0, Some("master at 90")),
        ("wght", &[400.0, 500.0], 700.0, None),
        ("wght", &[400.0], 900.0, None),
        ("wdth", &[500.0], 75.0, Some("master at 500")),
        ("wdth", &[100.0], 200.0, None),
        ("slnt", &[0.0], -10.0, None),
        ("ital", &[0.0], 1.0, None),
    ];
    for (tag, places, at, others) in cases {
        let mut sans = Font::new("Sans");
        sans.axes.edit().push(Axis { name: "The Axis".into(), tag: tag.into(), ..Default::default() });
        Arc::make_mut(&mut sans.masters)[0].location = PerAxis::as_read(vec![places[0]]);
        let mut loose = Font::new("Loose");
        let m = &mut Arc::make_mut(&mut loose.masters)[0];
        let stated = [glyphcraft_engine::interp::params::AxisLocationEntry { axis: "The Axis".into(), location: at }];
        m.name = "Loose".into();
        m.params = glyphcraft_engine::interp::params::set_axis_location(&m.params, &stated).unwrap();
        let mut s = Session::new();
        s.add_document(sans, None).unwrap();
        for place in &places[1..] {
            run(&mut s, "font.master.add", json!({"name": "Second", "axes": {tag: place}}));
        }
        s.add_document(loose, None).unwrap();
        run(&mut s, "document.activate", json!({"index": 0}));
        let out = run(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": 0}]}));
        assert_eq!(font(&s).masters.last().unwrap().location.design(&font(&s).axes, 0), at, "{tag} {places:?}");
        let expected = others.map(|others| {
            format!("master `Loose` stands at {at} on `The Axis`, far from the {others}, and the axis has no map: check its place in Masters")
        });
        let told = out["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).find(|w| w.contains("far from"));
        assert_eq!(told, expected.as_deref(), "{tag} {places:?} and {at}");
    }
}

/// With the axis in both fonts its place there counts; a name that is taken is numbered like other copies.
#[test]
fn an_added_master_gets_a_name_of_its_own() {
    let mut s = two_fonts();
    run(&mut s, "document.activate", json!({"index": 1}));
    run(&mut s, "font.master.set", json!({"masters": [0], "name": "Regular"}));
    run(&mut s, "document.activate", json!({"index": 0}));
    let twice = json!({"sources": [{"font": 1, "master": 0}, {"font": 1, "master": 0}]});
    let out = run(&mut s, "font.master.addFromOtherFont", twice);
    let f = font(&s);
    let all: Vec<(&str, f64)> = f.masters.iter().map(|m| (m.name.as_str(), m.location.design(&f.axes, 0))).collect();
    assert_eq!(all, [("Regular", 400.0), ("Regular copy", 900.0), ("Regular copy 2", 900.0)]);
    let told: Vec<&str> = out["warnings"].as_array().unwrap().iter().filter_map(Value::as_str).filter(|w| w.contains("stands where")).collect();
    assert_eq!(told, ["master `Regular copy 2` stands where master `Regular copy` does: move one of them in Masters"]);
}

#[test]
fn a_master_from_a_font_with_other_kerning_groups_keeps_its_values() {
    let mut s = two_fonts();
    let group = |s: &mut Session, document: usize, groups: [(&str, &str); 3]| {
        run(s, "document.activate", json!({"index": document}));
        s.edit("groups", |f| {
            for (glyph, group) in groups {
                f.glyph_mut(glyph)?.kern_groups.right = Some(group.into());
            }
            Ok(())
        })
        .unwrap();
    };
    group(&mut s, 0, [("T", "T"), ("A", "A"), ("V", "V")]);
    group(&mut s, 1, [("T", "Top"), ("A", "Top"), ("V", "Vee")]);
    s.edit("kerning", |f| {
        let ltr = &mut Arc::make_mut(&mut f.kerning).ltr;
        ltr.set("m01", "@MMK_L_Top", "o", -60.0);
        ltr.set("m01", "@MMK_L_Vee", "o", -40.0);
        Ok(())
    })
    .unwrap();
    run(&mut s, "document.activate", json!({"index": 0}));
    let out = run(&mut s, "font.master.addFromOtherFont", json!({"sources": [{"font": 1, "master": "Black"}]}));
    let id = out["masters"][0]["id"].as_str().unwrap();
    let value = |first: &str| font(&s).kerning.ltr.get(id, first, "o");
    assert_eq!([value("T"), value("A")], [Some(-80.0), Some(-60.0)], "T has a pair of its own");
    assert_eq!([value("@MMK_L_V"), value("@MMK_L_Vee"), value("@MMK_L_Top")], [Some(-40.0), None, None]);
    assert!(out["warnings"].to_string().contains("other kerning groups"), "{out}");
}

#[test]
fn generate_instances_opens_a_one_master_document_per_instance() {
    let mut s = thin_bold();
    s.edit("parameters", |f| {
        let light = Arc::make_mut(&mut f.instances).iter_mut().find(|i| i.name == "Light").unwrap();
        light.params.0.push(Param::new("Rename Glyphs", Plist::String(Str::new("a=b"))));
        light.params.0.push(Param::new("InterpolationWeightY", Plist::String(Str::new("250"))));
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "file.generateInstances", json!({"instances": ["Light", "Regular"]}));
    let docs = out["documents"].as_array().unwrap();
    assert_eq!(docs.len(), 2);
    assert_eq!(s.documents().len(), 3);
    assert_eq!(s.documents()[0].font.masters.len(), 2, "the source document is untouched");

    let light = &s.documents()[docs[0]["index"].as_u64().unwrap() as usize].font;
    assert_eq!(light.masters.len(), 1);
    assert_eq!(light.masters[0].name, "Light");
    assert_eq!(light.family_name, "Test");
    assert!((right_edge(light, "a", &light.masters[0].id) - 200.0).abs() < 1e-9);
    assert!(light.glyph("b").unwrap().layers.len() == 1, "no special layers");
    assert_eq!(light.instances.len(), 1);
    // The export parameters stay; the interpolation ones were applied and are gone.
    let names: Vec<&str> = light.instances[0].params.0.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Rename Glyphs"]);
    assert_eq!(light.instances[0].location, light.masters[0].location);

    let regular = &s.documents()[docs[1]["index"].as_u64().unwrap() as usize].font;
    assert!((right_edge(regular, "b", &regular.masters[0].id) - 300.0).abs() < 1e-9, "the intermediate layer counts");
    assert!((regular.kerning.ltr.get(&regular.masters[0].id, "T", "o").unwrap() + 70.0).abs() < 1e-9);
}

#[test]
fn generate_instances_saves_into_a_folder_without_opening() {
    let mut s = thin_bold();
    let dir = glyphcraft_testkit::temp_dir("generate-instances");
    let out = run(&mut s, "file.generateInstances", json!({"open": false, "destination": dir.to_string_lossy()}));
    let docs = out["documents"].as_array().unwrap();
    assert_eq!(docs.len(), 5, "every active static instance");
    assert_eq!(s.documents().len(), 1);
    let path = std::path::PathBuf::from(docs[2]["path"].as_str().unwrap());
    assert_eq!(path.file_name().unwrap().to_string_lossy(), "Test-Regular.glyphcraft");
    assert!(path.exists());

    // A file an open document uses is never replaced.
    let own = dir.join("Test-Light.glyphcraft");
    run(&mut s, "file.saveAs", json!({"path": own.to_string_lossy()}));
    let before = std::fs::read(&own).unwrap();
    refused(&mut s, "file.generateInstances", json!({"open": false, "destination": dir.to_string_lossy()}), "would replace");
    assert_eq!(std::fs::read(&own).unwrap(), before);

    refused(&mut s, "file.generateInstances", json!({"open": false}), "destination");
    run(&mut s, "font.instance.addVariableFontSetting", json!({"name": "Variable"}));
    refused(&mut s, "file.generateInstances", json!({"instances": ["Variable"]}), "variable font setting");
}
