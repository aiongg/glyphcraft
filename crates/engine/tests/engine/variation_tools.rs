//! Designspace helpers: Set Master Locations moves every source on an axis through one map,
//! Adjust by Variation interpolates and extrapolates master layers, Add Variation copies a
//! master onto a new axis in one undo step, and Merge Fonts to Masters builds a font whose
//! instances compile to the inputs.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_compile::{Flavour, Options, compile};
use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::variation_tools::merge_fonts;
use glyphcraft_interp::designspace::Designspace;
use glyphcraft_interp::doc_rules::document_rules;
use glyphcraft_interp::params::{AxisLocationEntry, set_axis_location, set_axis_mappings};
use glyphcraft_model::axes::{instance_class_value, master_user_value};
use glyphcraft_model::plist::{Number, Str, Value as Plist};
use glyphcraft_model::{
    Axis, AxisRule, Component, Family, Font, Glyph, GlyphTable, Instance, Layer, LocationLabel, Params, Path, PerAxis, Shape, Target,
};
use serde_json::{Value, json};
use skrifa::FontRef;
use skrifa::raw::TableProvider;
use skrifa::raw::types::Tag;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// Runs a command that must fail and checks that the font is the same object as before and no
/// document opened.
fn refused(s: &mut Session, id: &str, p: Value) -> String {
    let before = s.doc().unwrap().font.clone();
    let docs = s.documents().len();
    let e = s.execute(id, &p).expect_err(id).to_string();
    assert!(Arc::ptr_eq(&s.doc().unwrap().font, &before), "{id} {p}: a refused command changed the font");
    assert_eq!(s.documents().len(), docs, "{id} {p}: a refused command opened a document");
    e
}

fn session(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

/// The right edge of a layer's paths.
fn right(layer: &Layer) -> f64 {
    layer
        .shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Path(p) => Some(p),
            _ => None,
        })
        .flat_map(|p| p.nodes.iter().map(|n| n.x))
        .fold(f64::MIN, f64::max)
}

/// A master layer of `I`: a stem from x 100 to `stem_right`.
fn stem(master: &str, stem_right: f64, width: f64) -> Layer {
    let mut l = Layer::new(master, width);
    l.shapes.push(Shape::Path(Path::rect(100.0, 0.0, stem_right, 700.0)));
    l
}

/// A weight axis with Regular at `regular` and Bold at `bold`; one glyph `I` whose stem is 100
/// units wide in Regular and 200 in Bold.
pub(crate) fn two_masters(regular: f64, bold: f64) -> Font {
    let mut f = Font::new("Vary Sans");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let mut masters = (*f.masters).clone();
    masters[0].location = PerAxis::as_read(vec![regular]);
    let mut b = masters[0].clone();
    b.id = "m02".into();
    b.name = "Bold".into();
    b.location = PerAxis::as_read(vec![bold]);
    masters.push(b);
    f.masters = Arc::new(masters);
    let mut i = Glyph::new("I");
    i.unicodes.push(0x49);
    i.layers.push(stem("m01", 200.0, 300.0));
    i.layers.push(stem("m02", 300.0, 400.0));
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(i)]);
    f
}

#[test]
fn adjust_by_variation_interpolates_and_extrapolates_a_master_layer() {
    let mut s = session(two_masters(400.0, 700.0));
    let r = run(&mut s, "glyph.replaceWithInstance", json!({"glyphs": ["I"], "master": "Regular", "location": {"wght": 150}, "relative": true}));
    assert_eq!(r["glyphs"], json!(["I"]));
    assert_eq!(r["location"], json!({"wght": 550.0}));
    let f = s.font().unwrap();
    let i = f.glyph("I").unwrap();
    assert_eq!((right(i.layer("m01").unwrap()), i.layer("m01").unwrap().width), (250.0, 350.0), "halfway to Bold");
    assert_eq!(right(i.layer("m02").unwrap()), 300.0, "the other master stays");

    // Absolute, beyond the masters, every glyph with a layer for the master.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "glyph.replaceWithInstance", json!({"master": "m02", "location": {"wght": 850}}));
    let i = s.font().unwrap().glyph("I").unwrap().clone();
    assert_eq!((right(i.layer("m02").unwrap()), i.layer("m02").unwrap().width), (350.0, 450.0), "extrapolated past Bold");
    assert_eq!(right(i.layer("m01").unwrap()), 200.0);

    refused(&mut s, "glyph.replaceWithInstance", json!({"location": {"opsz": 12}}));
    refused(&mut s, "glyph.replaceWithInstance", json!({"location": {}}));

    // The window fills `glyphs` with the chosen glyphs, which the command declares as its targets.
    let spec = glyphcraft_engine::cmd::find_command("glyph.replaceWithInstance").unwrap();
    assert_eq!(spec.targets, [glyphcraft_engine::params::TargetKind::Glyphs]);
}

#[test]
fn set_master_locations_moves_every_source_on_the_axis_through_one_map() {
    let mut f = two_masters(40.0, 160.0);
    f.instances = Arc::new(vec![Instance { name: "Mid".into(), location: PerAxis::as_read(vec![100.0]), ..Default::default() }]);
    let mut glyph = Glyph::clone(f.glyph("I").unwrap());
    let mut brace = stem("m01", 250.0, 350.0);
    brace.id = "brace".into();
    brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(100.0)]);
    let mut bracket = stem("m02", 320.0, 400.0);
    bracket.id = "bracket".into();
    bracket.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(120.0), max: None }]);
    glyph.layers.extend([brace, bracket]);
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(glyph)]);
    let mut s = session(f);

    let r = run(&mut s, "font.setMasterLocations", json!({"axis": "wght", "map": [{"from": 160, "to": 900}, {"from": 40, "to": 100}]}));
    assert_eq!((r["masters"].clone(), r["layers"].clone()), (json!(["m01", "m02"]), json!(2)));
    let f = s.font().unwrap();
    let locations: Vec<f64> = f.masters.iter().map(|m| m.location.in_order(&f.axes)[0]).collect();
    assert_eq!(locations, [100.0, 900.0]);
    assert_eq!(*f.instances[0].location.in_order(&f.axes), [500.0], "halfway between the masters before and after");
    let layers = &f.glyph("I").unwrap().layers;
    let layer = |id: &str| layers.iter().find(|l| l.id == id).unwrap();
    assert_eq!(layer("brace").info.attrs.coordinates, PerAxis::as_read(vec![Some(500.0)]));
    let min = layer("bracket").info.attrs.axis_rules.in_order(&f.axes)[0].min.unwrap();
    assert!((min - 1900.0 / 3.0).abs() < 1e-9, "the range starts at {min}");

    // A list moves only what it names.
    run(&mut s, "font.setMasterLocations", json!({"axis": "Weight", "scale": 2, "masters": ["Bold"]}));
    let f = s.font().unwrap();
    let locations: Vec<f64> = f.masters.iter().map(|m| m.location.in_order(&f.axes)[0]).collect();
    assert_eq!(locations, [100.0, 1800.0]);
    assert_eq!(*f.instances[0].location.in_order(&f.axes), [500.0]);
    assert_eq!(f.glyph("I").unwrap().layers.iter().find(|l| l.id == "brace").unwrap().info.attrs.coordinates, PerAxis::as_read(vec![Some(500.0)]));

    let e = refused(
        &mut s,
        "font.setMasterLocations",
        json!({"axis": "wght", "map": [{"from": 100, "to": 100}, {"from": 500, "to": 50}, {"from": 1800, "to": 900}]}),
    );
    assert!(e.contains("order"), "{e}");
    refused(&mut s, "font.setMasterLocations", json!({"axis": "wght", "offset": 1_999_000}));
    refused(&mut s, "font.setMasterLocations", json!({"axis": "wght", "map": [{"from": 100, "to": 0}], "scale": 2}));
}

#[test]
fn set_master_locations_moves_every_other_design_coordinate_of_the_font() {
    let mut f = two_masters(40.0, 160.0);
    let mapping = |regular: f64, bold: f64| set_axis_mappings(&Params::default(), "wght", &[(400.0, regular), (700.0, bold)]).unwrap();
    let mut mid = Instance { name: "Mid".into(), location: PerAxis::as_read(vec![100.0]), ..Default::default() };
    mid.params.set("Local Interpolation", Plist::String(Str::new("120; include: I")));
    mid.params.set("InterpolationWeightY", Plist::Number(Number::int(160)));
    let setting =
        Instance { kind: Some("variable".into()), location: PerAxis::as_read(vec![40.0]), params: mapping(40.0, 160.0), ..Default::default() };
    f.instances = Arc::new(vec![mid, setting]);
    let mut pinned = Component::new("I", 0.0, 0.0);
    pinned.set_location(&BTreeMap::from([("wght".to_string(), 100.0)]));
    let mut j = Glyph::new("J");
    for master in ["m01", "m02"] {
        let mut l = Layer::new(master, 300.0);
        l.shapes.push(Shape::Component(pinned.clone()));
        j.layers.push(l);
    }
    f.glyphs = GlyphTable::from_glyphs(vec![f.glyph("I").unwrap().clone(), Arc::new(j)]);
    let mut s = session(f);
    run(&mut s, "font.setCrossAxisMappings", json!({"mappings": [{"input": {"wght": 160}, "output": {"wght": 100}}]}));
    let before = s.doc().unwrap().font.clone();

    let r = run(&mut s, "font.setMasterLocations", json!({"axis": "wght", "scale": 5}));
    assert_eq!(r["axisMappings"], true, "the setting's Axis Mappings moved");
    let f = s.font().unwrap();
    assert_eq!(f.instances[1].params.get("Axis Mappings"), mapping(200.0, 800.0).get("Axis Mappings"));
    assert_eq!(f.instances[0].params.get("Local Interpolation").unwrap().as_str(), Some("600; include: I"));
    assert_eq!(f.instances[0].params.get("InterpolationWeightY").unwrap().as_num().unwrap().as_f64(), 800.0);
    assert_eq!(glyphcraft_engine::cmd::cross_axis::mappings(f).to_json()["mappings"], json!([{"input": {"wght": 800.0}, "output": {"wght": 500.0}}]));
    for layer in &f.glyph("J").unwrap().layers {
        let Shape::Component(c) = &layer.shapes[0] else { panic!("a component") };
        assert_eq!(c.location().unwrap()["wght"], 500.0);
    }
    run(&mut s, "edit.undo", json!({}));
    assert!(*s.doc().unwrap().font == *before, "one undo step takes all of it back");

    // A list of masters leaves the rest where it is.
    run(&mut s, "font.setMasterLocations", json!({"axis": "wght", "offset": 10, "masters": ["Bold"]}));
    let f = s.font().unwrap();
    assert_eq!((&f.instances, &f.info), (&before.instances, &before.info));
}

#[test]
fn set_master_locations_moves_the_rules_of_a_designspace() {
    let mut f = two_masters(40.0, 160.0);
    let axis = f.axes[0].name.clone();
    let document = format!(
        "<designspace format=\"5.0\"><axes><axis tag=\"wght\" name=\"{axis}\" minimum=\"40\" maximum=\"160\" default=\"40\"/></axes>\
         <rules><rule name=\"heavy\"><conditionset><condition name=\"{axis}\" minimum=\"100\"/></conditionset><sub name=\"I\" with=\"J\"/></rule>\
         </rules></designspace>"
    );
    Arc::make_mut(&mut f.extra).insert(Family::Designspace, "document", Plist::String(Str::new(document)));
    let range = |s: &Session| {
        let rule = document_rules(s.font().unwrap()).unwrap().rules[0].sets[0][0];
        (rule.min, rule.max)
    };
    let mut s = session(f);

    run(&mut s, "font.setMasterLocations", json!({"axis": "wght", "offset": 10, "masters": ["Bold"]}));
    assert_eq!(range(&s), (Some(100.0), None), "a list of masters leaves the rules where they are");
    run(&mut s, "edit.undo", json!({}));

    run(&mut s, "font.setMasterLocations", json!({"axis": "wght", "map": [{"from": 40, "to": 100}, {"from": 160, "to": 900}]}));
    assert_eq!(range(&s), (Some(500.0), None), "still from halfway between the masters");
    run(&mut s, "font.setMasterLocations", json!({"axis": "wght", "scale": -1}));
    assert_eq!(range(&s), (None, Some(-500.0)), "the heavy side of an axis turned round");
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(range(&s), (Some(100.0), None));
}

#[test]
fn add_variation_copies_a_master_onto_a_new_axis_in_one_undo_step() {
    let mut s = Session::with_document();
    let before = s.doc().unwrap().font.clone();
    let r = run(
        &mut s,
        "font.addVariation",
        json!({
            "axis": {"tag": "wdth", "name": "Width"},
            "location": 75,
            "commands": [{"command": "font.master.set", "params": {"masters": ["$master"], "metrics": {"x-height": {"position": 450}}}}],
        }),
    );
    let id = r["master"]["id"].as_str().unwrap().to_string();
    assert_eq!(r["master"]["name"], "Regular Width 75");
    assert_eq!(r["axis"], json!({"tag": "wdth", "name": "Width", "added": true}));
    let f = s.font().unwrap();
    assert_eq!(f.axes.iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["wdth"]);
    let copy = f.master(&id).unwrap();
    assert_eq!((f.masters[0].location.in_order(&f.axes).into_owned(), copy.location.in_order(&f.axes).into_owned()), (vec![0.0], vec![75.0]));
    assert_eq!(f.metric_pos(copy, "x-height", 0.0), 450.0, "the command ran on the copy");
    assert_eq!(f.metric_pos(&f.masters[0], "x-height", 0.0), 500.0);
    assert!(f.glyphs.iter().all(|g| g.layer(&id).is_some()), "every glyph has a layer for the copy");

    run(&mut s, "edit.undo", json!({}));
    assert!(*s.doc().unwrap().font == *before, "one undo step takes all of it back");

    let e = refused(
        &mut s,
        "font.addVariation",
        json!({"axis": "wdth", "location": 75, "commands": [{"command": "font.master.set", "params": {"masters": ["no such master"]}}]}),
    );
    assert!(e.contains("commands[0]"), "{e}");
    refused(&mut s, "font.addVariation", json!({"axis": "wdth", "location": 0}));
}

/// The others go to the usual place of the axis, and the copy is a style like them.
#[test]
fn add_variation_places_the_other_masters_and_makes_the_copy_a_style() {
    let mut s = session(two_masters(40.0, 160.0));
    run(&mut s, "font.instance.add", json!({"styleName": "Regular", "axes": {"wght": 40}, "weightClass": 350}));
    let undo = s.doc().unwrap().history.undo.len();
    let wdth = json!({"axis": {"tag": "wdth", "name": "Width"}, "start": 100, "location": 75, "name": "Condensed", "style": true});
    run(&mut s, "font.addVariation", wdth.clone());
    let f = s.font().unwrap();
    assert_eq!(f.masters.iter().map(|m| m.location.in_order(&f.axes)[1]).collect::<Vec<_>>(), [100.0, 75.0, 100.0]);
    let styles: Vec<_> =
        f.instances.iter().map(|i| (i.name.as_str(), i.location.in_order(&f.axes).into_owned(), instance_class_value(i, "wght"))).collect();
    assert_eq!(styles, [("Regular", vec![40.0, 100.0], 350.0), ("Condensed", vec![40.0, 75.0], 350.0)]);
    assert_eq!(instance_class_value(&f.instances[1], "wdth"), 75.0);
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);

    // A font without styles writes every master: with one for the copy alone the others would be left out.
    let mut s = session(two_masters(40.0, 160.0));
    run(&mut s, "font.addVariation", wdth);
    assert_eq!(s.font().unwrap().instances.len(), 3);
}

/// A letter with two stems gets wider with them, and a side that follows another letter moves the width too.
#[test]
fn add_variation_keeps_every_advance_width_where_asked() {
    for amount in [58, -30] {
        let mut s = Session::with_document();
        for (glyph, x) in [("H", 40), ("H", 400), ("o", 30)] {
            run(&mut s, "path.addRectangle", json!({"glyph": glyph, "x": x, "y": 0, "width": 80, "height": 700}));
        }
        for (glyph, width) in [("H", 520), ("o", 140)] {
            run(&mut s, "spacing.setWidth", json!({"glyphs": [glyph], "value": width}));
        }
        s.edit("a key and a part", |f| {
            f.glyph_mut("o")?.info.metrics_keys.left = Some("=H".into());
            f.glyph_mut("x")?.layers[0].shapes.push(Shape::Component(Component::new("H", 0.0, 0.0)));
            f.glyph_mut("x")?.layers[0].width = 520.0;
            Ok(())
        })
        .unwrap();
        let undo = s.doc().unwrap().history.undo.len();
        let thicker = json!([{"command": "filter.changeWeight", "params": {"glyphs": ["H", "o"], "layer": "$master", "amount": amount}}]);
        let params = |keep: bool| json!({"axis": {"tag": "wght", "name": "Weight"}, "start": 400, "location": 700, "name": "Bold", "keepWidths": keep, "commands": thicker});
        let widths = |s: &Session, master: usize| -> Vec<(String, f64)> {
            let f = s.font().unwrap();
            f.glyphs.iter().map(|g| (g.name.clone(), g.layer(&f.masters[master].id).unwrap().width)).collect()
        };
        let left = |s: &Session, glyph: &str| -> f64 {
            let f = s.font().unwrap();
            let shapes = &f.glyph(glyph).unwrap().layer(&f.masters[1].id).unwrap().shapes;
            let paths = shapes.iter().filter_map(|shape| if let Shape::Path(p) = shape { Some(p) } else { None });
            paths.flat_map(|p| p.nodes.iter().map(|n| n.x)).fold(f64::MAX, f64::min)
        };

        run(&mut s, "font.addVariation", params(false));
        assert_ne!(widths(&s, 0), widths(&s, 1), "{amount}: H keeps its counter");
        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "font.addVariation", params(true));
        assert_eq!(widths(&s, 0), widths(&s, 1), "{amount}");
        // Change Weight keeps the sidebearings, and o takes the one of H by its key.
        assert_eq!((left(&s, "H"), left(&s, "o")), (40.0, 40.0), "{amount}: o follows H");
        assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);
    }
}

/// The external coordinates of the masters on the axis `i`, in master order.
fn externals(f: &Font, i: usize) -> Vec<f64> {
    f.masters.iter().map(|m| master_user_value(f, i, m)).collect()
}

#[test]
fn add_variation_gives_the_copy_its_own_external_coordinate() {
    // External 400 at design 40 and 700 at 160, and the same turned round.
    for (light, bold, between, beyond) in [(400.0, 700.0, 550.0, 800.0), (700.0, 400.0, 550.0, 300.0)] {
        let mut f = two_masters(40.0, 160.0);
        for (m, location) in Arc::make_mut(&mut f.masters).iter_mut().zip([light, bold]) {
            m.params = set_axis_location(&m.params, &[AxisLocationEntry { axis: "Weight".into(), location }]).unwrap();
        }
        let mut s = session(f);
        run(&mut s, "font.addVariation", json!({"axis": "wght", "location": 100, "from": "Regular"}));
        assert_eq!(externals(s.font().unwrap(), 0), [light, between, bold], "the copy follows its original");
        run(&mut s, "edit.undo", json!({}));
        run(&mut s, "font.addVariation", json!({"axis": "wght", "location": 200, "from": "Bold"}));
        assert_eq!(externals(s.font().unwrap(), 0), [light, bold, beyond], "past the last master");
        run(&mut s, "edit.undo", json!({}));

        // The width class of all of them stands for 100, which none of them is at.
        run(&mut s, "font.addVariation", json!({"axis": {"tag": "wdth", "name": "Width"}, "location": 75, "from": "Bold"}));
        let f = s.font().unwrap();
        assert_eq!(externals(f, 0), [light, bold, bold], "on Weight the copy is where Bold is");
        assert_eq!(externals(f, 1), [0.0, 0.0, 75.0]);
    }

    let mut s = session(two_masters(40.0, 160.0));
    run(&mut s, "font.addVariation", json!({"axis": "wght", "location": 100}));
    assert!(s.font().unwrap().masters.iter().all(|m| m.params.get("Axis Location").is_none()), "none is made up");
}

/// A static font of `I` with the weight class `weight` and a stem from 100 to `stem_right`.
fn static_font(name: &str, weight: i64, stem_right: f64, width: f64) -> Font {
    let mut f = Font::new("Merge Sans");
    let mut glyphs: Vec<Arc<Glyph>> = f.glyphs.iter().filter(|g| matches!(g.name.as_str(), ".notdef" | "space")).cloned().collect();
    let mut i = Glyph::new("I");
    i.unicodes.push(0x49);
    i.layers.push(stem("m01", stem_right, width));
    glyphs.push(Arc::new(i));
    f.glyphs = GlyphTable::from_glyphs(glyphs);
    Arc::make_mut(&mut f.info).params.set("weightClass", Plist::Number(Number::int(weight)));
    Arc::make_mut(&mut f.masters)[0].name = name.into();
    f
}

fn table(bytes: &[u8], tag: &[u8; 4]) -> Vec<u8> {
    FontRef::new(bytes).unwrap().table_data(Tag::new(tag)).unwrap().as_bytes().to_vec()
}

/// A new family name given to the merged font reaches the names the fonts state.
#[test]
fn the_names_of_merged_fonts_go_with_the_family_name_they_get() {
    let mut s = Session::new();
    for (style, weight, right, width) in [("Light", 300, 160.0, 260.0), ("Bold", 700, 320.0, 420.0)] {
        let mut f = static_font(style, weight, right, width);
        Arc::make_mut(&mut f.info).properties.set("postscriptFontName", "MergeSans-VF", false);
        s.add_document(f, None).unwrap();
    }
    run(&mut s, "font.mergeFontsToMasters", json!({"fonts": ["Untitled", "Untitled 2"], "family": "Lector Pro"}));
    assert_eq!(s.font().unwrap().info.properties.value("postscriptFontName"), Some("LectorPro-VF"));
}

#[test]
fn merged_fonts_compile_to_the_inputs_at_the_masters() {
    let inputs = [static_font("Light", 300, 160.0, 260.0), static_font("Bold", 700, 320.0, 420.0)];
    let mut s = Session::new();
    for f in &inputs {
        s.add_document(f.clone(), None).unwrap();
    }
    let r = run(&mut s, "font.mergeFontsToMasters", json!({"fonts": ["Untitled", "Untitled 2"]}));
    assert_eq!(r["axes"], json!(["wght"]), "the fonts differ in weight only");
    assert_eq!(r["masters"][0]["location"], json!({"wght": 300.0}));
    assert_eq!(r["masters"][1]["location"], json!({"wght": 700.0}));
    assert_eq!(r["title"], s.doc().unwrap().title.as_str());
    let merged = s.font().unwrap().clone();
    assert_eq!(merged.masters.len(), 2);
    assert_ne!(merged.masters[0].id, merged.masters[1].id);

    let options = Options { skip_features: true, remove_overlap: false, ..Options::default() };
    for (i, input) in inputs.iter().enumerate() {
        let want = compile(input, &Target::Master("m01".into()), Flavour::TrueType, &options).unwrap();
        let got = compile(&merged, &Target::Instance(i), Flavour::TrueType, &options).unwrap();
        assert_eq!(got.glyph_order, want.glyph_order);
        for tag in [b"glyf", b"loca", b"hmtx"] {
            assert_eq!(table(&got.bytes, tag), table(&want.bytes, tag), "instance {i}: {}", String::from_utf8_lossy(tag));
        }
        let weight = FontRef::new(&got.bytes).unwrap().os2().unwrap().us_weight_class();
        assert_eq!(weight, [300, 700][i]);
    }

    let e = refused(&mut s, "font.mergeFontsToMasters", json!({"fonts": ["Untitled", "Untitled"]}));
    assert!(e.contains("same weight class"), "{e}");
    refused(&mut s, "font.mergeFontsToMasters", json!({"fonts": ["Untitled"]}));
}

/// What the first font says of its own axes would bend the axes the merge makes.
#[test]
fn a_merged_font_leaves_out_what_the_first_font_says_of_its_old_axes() {
    let mut light = static_font("Light", 300, 160.0, 260.0);
    let info = Arc::make_mut(&mut light.info);
    info.params = set_axis_mappings(&info.params, "wght", &[(300.0, 80.0)]).unwrap();
    let mut own = Instance { name: "Light".into(), ..Default::default() };
    own.params.set("InterpolationWeightY", Plist::Number(Number::int(900)));
    light.instances = Arc::new(vec![own]);
    let merged = merge_fonts(&[("Light".into(), Arc::new(light)), ("Bold".into(), Arc::new(static_font("Bold", 700, 320.0, 420.0)))]).unwrap();
    assert!(merged.info.params.get("Axis Mappings").is_none());
    assert!(merged.instances[0].params.get("InterpolationWeightY").is_none(), "the instance still draws its input");
    let ds = Designspace::new(&merged).unwrap();
    let range = &ds.axes()[0].external;
    assert_eq!((range.minimum, range.maximum), (300.0, 700.0));
}

#[test]
fn special_layers_of_merged_fonts_follow_the_new_axes() {
    // Light has two axes in another order than the merged font, which has Weight only.
    let mut light = static_font("Light", 300, 160.0, 260.0);
    let axis = |name: &str, tag: &str| Axis { name: name.into(), tag: tag.into(), ..Default::default() };
    light.axes = vec![axis("Width", "wdth"), axis("Weight", "wght")].into();
    Arc::make_mut(&mut light.masters)[0].location = PerAxis::as_read(vec![100.0, 300.0]);
    let layer = |id: &str, coordinates: &[Option<f64>], rules: &[(Option<f64>, Option<f64>)]| {
        let mut l = stem("m01", 200.0, 300.0);
        l.id = id.into();
        l.info.attrs.coordinates = PerAxis::as_read(coordinates.to_vec());
        l.info.attrs.axis_rules = PerAxis::as_read(rules.iter().map(|&(min, max)| AxisRule { min, max }).collect());
        l
    };
    let mut drawn = layer("drawn", &[None, Some(600.0)], &[]);
    let mut part = Component::new(".notdef", 0.0, 0.0);
    part.set_location(&BTreeMap::from([("wdth".to_string(), 75.0), ("wght".to_string(), 600.0)]));
    drawn.shapes.push(Shape::Component(part));
    light.glyph_mut("I").unwrap().layers.extend([
        layer("weight", &[None, Some(500.0)], &[]),
        layer("both", &[Some(100.0), Some(400.0)], &[]),
        layer("width", &[Some(75.0), Some(500.0)], &[]),
        layer("heavy", &[], &[(None, None), (Some(600.0), None)]),
        layer("narrow", &[], &[(None, Some(80.0)), (Some(600.0), None)]),
        drawn,
    ]);
    let mut s = Session::new();
    s.add_document(light, None).unwrap();
    s.add_document(static_font("Bold", 700, 320.0, 420.0), None).unwrap();
    let r = run(&mut s, "font.mergeFontsToMasters", json!({"fonts": ["Untitled", "Untitled 2"]}));

    let f = s.font().unwrap();
    let i = f.glyph("I").unwrap();
    let attrs = |id: &str| {
        let a = &i.layers.iter().find(|l| l.id == id).unwrap().info.attrs;
        (a.coordinates.in_order(&f.axes).into_owned(), a.axis_rules.in_order(&f.axes).iter().map(|r| (r.min, r.max)).collect::<Vec<_>>())
    };
    assert_eq!(attrs("weight"), (vec![Some(500.0)], vec![]));
    assert_eq!(attrs("both"), (vec![Some(400.0)], vec![]), "at the master's own width");
    assert_eq!(attrs("heavy"), (vec![], vec![(Some(600.0), None)]));
    for id in ["width", "narrow"] {
        assert_eq!(attrs(id), (vec![], vec![]), "{id} is a backup layer");
    }
    let drawn = i.layers.iter().find(|l| l.id == "drawn").unwrap();
    let Some(Shape::Component(part)) = drawn.shapes.last() else { panic!("the component is gone") };
    assert_eq!(part.location(), Some(BTreeMap::from([("wght".to_string(), 600.0)])));
    let warnings = r["warnings"].to_string();
    assert!(warnings.contains("2 intermediate and alternate layers") && warnings.contains("components of 1 layer were"), "{warnings}");

    // On a Weight axis with other coordinates, 130 is no place on the new one.
    let mut other = static_font("Light", 300, 160.0, 260.0);
    other.axes = vec![axis("Weight", "wght")].into();
    Arc::make_mut(&mut other.masters)[0].location = PerAxis::as_read(vec![40.0]);
    other.glyph_mut("I").unwrap().layers.push(layer("weight", &[Some(130.0)], &[]));
    let merged = merge_fonts(&[("Light".into(), Arc::new(other)), ("Bold".into(), Arc::new(static_font("Bold", 700, 320.0, 420.0)))]).unwrap();
    assert!(merged.glyph("I").unwrap().layers.iter().find(|l| l.id == "weight").unwrap().info.attrs.coordinates.is_empty());

    // Both fonts draw 500, and Light draws 700, where Bold is: one drawing is used at a place, the others are backup layers.
    let with = |name: &str, weight: i64, own: &[(&str, f64)]| {
        let mut f = static_font(name, weight, 160.0, 260.0);
        f.axes = vec![axis("Weight", "wght")].into();
        Arc::make_mut(&mut f.masters)[0].location = PerAxis::as_read(vec![weight as f64]);
        f.glyph_mut("I").unwrap().layers.extend(own.iter().map(|(id, at)| layer(id, &[Some(*at)], &[])));
        (name.to_string(), Arc::new(f))
    };
    let merged = merge_fonts(&[with("Light", 300, &[("half", 500.0), ("full", 700.0)]), with("Bold", 700, &[("half-b", 500.0)])]).unwrap();
    let used = merged.glyph("I").unwrap().layers.iter().filter(|l| !l.info.attrs.coordinates.is_empty()).map(|l| l.id.as_str()).collect::<Vec<_>>();
    assert_eq!((used, merged.glyph("I").unwrap().layers.len()), (vec!["half"], 5));
}

#[test]
fn kerning_of_merged_fonts_with_other_groups_keeps_its_values() {
    let font = |name: &str, weight: i64, groups: [&str; 2]| {
        let mut f = static_font(name, weight, 160.0, 260.0);
        let mut j = Glyph::new("J");
        j.layers.push(stem("m01", 160.0, 260.0));
        f.glyphs.push(j);
        for (glyph, group) in ["I", "J"].into_iter().zip(groups) {
            f.glyph_mut(glyph).unwrap().kern_groups.right = Some(group.into());
        }
        f
    };
    let mut light = font("Light", 300, ["stem", "stem"]);
    Arc::make_mut(&mut light.kerning).ltr.set("m01", "@MMK_L_stem", "I", -30.0);
    // `stem` holds I alone here.
    let mut bold = font("Bold", 700, ["stem", "round"]);
    let kerning = Arc::make_mut(&mut bold.kerning);
    kerning.ltr.set("m01", "@MMK_L_stem", "I", -50.0);
    kerning.ltr.set("m01", "@MMK_L_round", "I", -20.0);
    // The same two glyphs under another name.
    let mut black = font("Black", 900, ["upright", "upright"]);
    Arc::make_mut(&mut black.kerning).ltr.set("m01", "@MMK_L_upright", "I", -70.0);

    let mut s = Session::new();
    for f in [light, bold, black] {
        s.add_document(f, None).unwrap();
    }
    let r = run(&mut s, "font.mergeFontsToMasters", json!({"fonts": ["Untitled", "Untitled 2", "Untitled 3"]}));
    let f = s.font().unwrap();
    let value = |master: usize, first: &str| f.kerning.ltr.get(&f.masters[master].id, first, "I");
    assert_eq!(value(0, "@MMK_L_stem"), Some(-30.0));
    assert_eq!([value(1, "I"), value(1, "J"), value(1, "@MMK_L_stem")], [Some(-50.0), Some(-20.0), None]);
    assert_eq!([value(2, "@MMK_L_stem"), value(2, "@MMK_L_upright")], [Some(-70.0), None]);
    let warnings = r["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].as_str().unwrap().contains("`Untitled 2`"), "{warnings:?}");
}

#[test]
fn a_merged_font_leaves_the_designspace_of_the_first_font_behind() {
    let mut light = static_font("Light", 300, 160.0, 260.0);
    light.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let document = "<designspace format=\"5.0\"><axes><axis tag=\"wght\" name=\"Weight\" minimum=\"1\" maximum=\"9\" default=\"1\"/></axes>\
         <rules><rule name=\"heavy\"><conditionset><condition name=\"Weight\" minimum=\"5\"/></conditionset><sub name=\"I\" with=\"space\"/></rule>\
         </rules></designspace>";
    Arc::make_mut(&mut light.extra).insert(Family::Designspace, "document", Plist::String(Str::new(document)));
    Arc::make_mut(&mut light.info).location_labels = vec![LocationLabel { name: "Text".into(), ..Default::default() }];
    let master = &mut Arc::make_mut(&mut light.masters)[0];
    master.extra.insert(Family::Designspace, "filename", Plist::String(Str::new("Light.ufo")));
    master.params = set_axis_location(&master.params, &[AxisLocationEntry { axis: "Weight".into(), location: 5.0 }]).unwrap();
    let mut s = Session::new();
    s.add_document(light, None).unwrap();
    s.add_document(static_font("Bold", 700, 320.0, 420.0), None).unwrap();
    let r = run(&mut s, "font.mergeFontsToMasters", json!({"fonts": ["Untitled", "Untitled 2"]}));
    assert!(r["warnings"].to_string().contains("rules of its designspace"), "{r}");
    let f = s.font().unwrap();
    assert!(document_rules(f).is_none(), "the rule would swap I on the new axis");
    assert!(f.extra.of(Family::Designspace).next().is_none() && f.info.location_labels.is_empty());
    assert!(f.masters[0].extra.get(Family::Designspace, "filename").is_none());
    assert!(f.masters[0].params.get("Axis Location").is_none());
}
