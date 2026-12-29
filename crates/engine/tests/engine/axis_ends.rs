//! An axis ends at its last master: deleting a master, an end somebody types, a master drawn further out later.
//! The styles beyond stay in the list and are switched off for export.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableOptions, compile_variable};
use glyphcraft_engine::{EngineError, Session};
use glyphcraft_interp::reach::reached_again;
use glyphcraft_model::{Axis, AxisRange, Font, Glyph, GlyphTable, Instance, Layer, Path, PerAxis, Shape, StyleClass, axes};
use serde_json::{Value, json};
use skrifa::instance::Size;
use skrifa::{FontRef, MetadataProvider};

/// Name, user value and design coordinate of each style.
const STYLES: [(&str, f64, f64); 6] = [
    ("ExtraLight", 200.0, 20.0),
    ("Light", 300.0, 50.0),
    ("Regular", 400.0, 80.0),
    ("Medium", 500.0, 120.0),
    ("SemiBold", 600.0, 155.0),
    ("Bold", 700.0, 190.0),
];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn refused(s: &mut Session, id: &str, p: Value, needle: &str) {
    let before = Arc::clone(&s.doc().unwrap().font);
    match s.execute(id, &p) {
        Err(EngineError::BadParams { message, .. }) => assert!(message.contains(needle), "{id} {p}: {message}"),
        other => panic!("{id} {p}: expected a refusal naming `{needle}`, got {other:?}"),
    }
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "{id} {p}: a refused command changed the font");
}

/// ExtraLight, Regular and Bold are drawn, with a stem as wide as the design coordinate; every style of [`STYLES`]
/// is exported.
fn family() -> Font {
    let mut f = Font::new("Reach");
    f.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() }].into();
    let template = f.masters[0].clone();
    let drawn = [("light", "ExtraLight", 20.0), ("regular", "Regular", 80.0), ("bold", "Bold", 190.0)];
    f.masters = Arc::new(
        drawn
            .iter()
            .map(|(id, name, at)| {
                let mut m = template.clone();
                (m.id, m.name, m.location) = ((*id).into(), (*name).into(), PerAxis::as_read(vec![*at]));
                m
            })
            .collect(),
    );
    f.instances = Arc::new(
        STYLES
            .iter()
            .map(|(name, _, at)| Instance {
                name: (*name).into(),
                location: PerAxis::as_read(vec![*at]),
                weight_class: Some(StyleClass::Name((*name).into())),
                ..Instance::default()
            })
            .collect(),
    );
    let mut i = Glyph::new("I");
    i.unicodes.push(0x49);
    for (id, _, at) in drawn {
        let mut l = Layer::new(id, 300.0);
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, at, 700.0)));
        i.layers.push(l);
    }
    f.glyphs = GlyphTable::from_glyphs(vec![Arc::new(i)]);
    // The font names Regular as the master it starts from; without that the first one is.
    Arc::make_mut(&mut f.info).params.set(axes::ORIGIN, glyphcraft_model::plist::Value::String("regular".into()));
    f
}

fn open(font: Font) -> Session {
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

/// [`family`] with the Axis Mappings a source like Oswald states.
fn mapped() -> Session {
    let mut s = open(family());
    write_map(&mut s, &STYLES.map(|(_, user, design)| (user, design)));
    s
}

fn write_map(s: &mut Session, points: &[(f64, f64)]) {
    s.edit("map", |font| {
        let params = glyphcraft_interp::params::set_axis_mappings(&font.info.params, "wght", points).unwrap();
        Arc::make_mut(&mut font.info).params = params;
        Ok(())
    })
    .unwrap();
}

fn map(s: &Session) -> Vec<(f64, f64)> {
    axes::mapping_parameter(s.font().unwrap(), "wght").unwrap_or_default()
}

fn exported(s: &Session) -> Vec<String> {
    s.font().unwrap().instances.iter().filter(|i| i.exports).map(|i| i.name.clone()).collect()
}

fn ends(s: &Session, axis: usize) -> (f64, f64, f64) {
    let AxisRange { minimum, default, maximum } = axes::range(s.font().unwrap(), axis);
    (minimum, default, maximum)
}

/// How wide the stem of `I` is in the variable font at `wght`.
fn stem(s: &Session, wght: f32) -> f32 {
    let options = Options { remove_overlap: false, ..Options::default() };
    let bytes = compile_variable(s.font().unwrap(), None, &options, &VariableOptions::default()).unwrap().compiled.bytes;
    let font = FontRef::new(&bytes).unwrap();
    let gid = font.charmap().map('I').unwrap();
    let location = font.axes().location([("wght", wght)]);
    font.glyph_metrics(Size::unscaled(), &location).bounds(gid).unwrap().x_max
}

#[test]
fn an_axis_ends_at_the_last_master_left_and_the_styles_beyond_are_not_exported() {
    let mut s = mapped();
    let undos = s.doc().unwrap().history.undo.len();
    let r = run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    assert_eq!(map(&s), [(200.0, 20.0), (300.0, 50.0), (400.0, 80.0)]);
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular"]);
    assert_eq!(s.font().unwrap().instances.len(), 6, "no style is deleted");
    assert_eq!(r["axes"], json!([{"axis": "wght", "maximum": 400.0}]));
    assert_eq!(r["off"], json!([{"index": 3, "name": "Medium"}, {"index": 4, "name": "SemiBold"}, {"index": 5, "name": "Bold"}]));
    assert_eq!(r["warnings"], json!(["Weight now ends at 400.", "Off for export: Medium, SemiBold, Bold."]));
    assert_eq!([stem(&s, 200.0), stem(&s, 400.0), stem(&s, 700.0)], [20.0, 80.0, 80.0], "Bold is no ExtraLight");

    assert_eq!(s.doc().unwrap().history.undo.len(), undos + 1);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!((map(&s).len(), exported(&s).len(), s.font().unwrap().masters.len()), (6, 6, 3), "one step brings all of it back");
}

#[test]
fn an_axis_begins_at_the_first_master_left() {
    let mut s = mapped();
    let r = run(&mut s, "font.master.remove", json!({"masters": ["light"]}));
    assert_eq!(ends(&s, 0), (400.0, 400.0, 700.0));
    assert_eq!(exported(&s), ["Regular", "Medium", "SemiBold", "Bold"]);
    assert_eq!(r["warnings"][0], "Weight now begins at 400.");
}

#[test]
fn an_end_between_two_points_gets_the_value_the_map_gave_it() {
    let mut s = open(family());
    write_map(&mut s, &[(200.0, 20.0), (700.0, 190.0)]);
    run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    // 60 of 170 units on the way from 200 to 700.
    assert_eq!(map(&s), [(200.0, 20.0), (376.470_588, 80.0)]);
}

#[test]
fn the_master_the_font_starts_from_can_go_too() {
    let mut s = mapped();
    assert_eq!(ends(&s, 0).1, 400.0, "Regular");
    let r = run(&mut s, "font.master.remove", json!({"masters": ["regular"]}));
    assert_eq!(ends(&s, 0), (200.0, 200.0, 700.0));
    let gone = "the font's parameter `Variable Font Origin` names the deleted master `Regular`";
    assert_eq!((&r["start"], &r["warnings"]), (&json!("light"), &json!([gone, "The font now starts from ExtraLight."])));
    assert_eq!(exported(&s).len(), 6);
}

#[test]
fn an_axis_with_one_master_left_has_one_place() {
    let mut s = mapped();
    let r = run(&mut s, "font.master.remove", json!({"masters": ["light", "bold"]}));
    assert_eq!((ends(&s, 0), exported(&s)), ((400.0, 400.0, 400.0), vec!["Regular".to_string()]));
    assert_eq!(r["axes"], json!([{"axis": "wght", "minimum": 400.0, "maximum": 400.0}]));
    assert_eq!(r["warnings"][0], "Weight now has one place, 400.");
    refused(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 700}), "one place");
}

/// The width is stated nowhere and follows from the masters.
#[test]
fn every_axis_ends_where_its_own_masters_do() {
    let mut font = family();
    font.axes.edit().push(Axis { name: "Width".into(), tag: "wdth".into(), ..Default::default() });
    let axis = font.axes[1].id;
    for (m, width) in Arc::make_mut(&mut font.masters).iter_mut().zip([100.0, 100.0, 80.0]) {
        m.location.set(axis, width);
    }
    for i in Arc::make_mut(&mut font.instances) {
        i.location.set(axis, if i.name == "Bold" { 80.0 } else { 100.0 });
    }
    let mut s = open(font);
    write_map(&mut s, &STYLES.map(|(_, user, design)| (user, design)));
    let r = run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    let tags: Vec<&str> = r["axes"].as_array().unwrap().iter().map(|a| a["axis"].as_str().unwrap()).collect();
    assert_eq!(tags, ["wght", "wdth"], "{r}");
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular"]);
}

/// Without Axis Mappings the exported styles give the map: those that stay keep their values.
#[test]
fn a_map_from_the_styles_keeps_the_values_that_stay() {
    let mut font = family();
    // The place of Regular has no style of its own any more.
    Arc::make_mut(&mut font.instances).remove(2);
    let mut s = open(font);
    let was = axes::mapping(s.font().unwrap(), 0).to_user(80.0);
    run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    assert!((ends(&s, 0).2 - was).abs() < 0.001, "{:?} {was}", ends(&s, 0));
    assert_eq!(exported(&s), ["ExtraLight", "Light"]);
}

#[test]
fn a_stated_range_gets_smaller_and_a_falling_map_ends_on_its_own_side() {
    let mut font = family();
    font.axes.edit()[0].range = Some(AxisRange { minimum: 200.0, default: 400.0, maximum: 700.0 });
    let mut s = open(font.clone());
    write_map(&mut s, &STYLES.map(|(_, user, design)| (user, design)));
    run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    assert_eq!(ends(&s, 0), (200.0, 400.0, 400.0));

    // The heaviest drawing stands at the lowest number.
    font.axes.edit()[0].range = None;
    let mut s = open(font);
    write_map(&mut s, &[(-190.0, 190.0), (-80.0, 80.0), (-20.0, 20.0)]);
    let r = run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    assert_eq!(map(&s), [(-80.0, 80.0), (-20.0, 20.0)]);
    assert_eq!(r["warnings"][0], "Weight now begins at -80.");
}

/// A source may extrapolate on purpose.
#[test]
fn a_style_that_lay_beyond_the_masters_before_stays_as_it_was() {
    let mut font = family();
    Arc::make_mut(&mut font.instances).push(Instance { name: "Hairline".into(), location: PerAxis::as_read(vec![5.0]), ..Instance::default() });
    let mut s = open(font);
    write_map(&mut s, &STYLES.map(|(_, user, design)| (user, design)));
    run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular", "Hairline"]);
}

/// Where a virtual master stands, special layers are drawn.
#[test]
fn an_axis_goes_on_to_a_virtual_master() {
    let mut s = mapped();
    s.edit("virtual master", |font| {
        let entry = glyphcraft_interp::params::VirtualMasterEntry { coordinates: vec![("Weight".into(), 190.0)] };
        let params = glyphcraft_interp::params::set_virtual_masters(&font.info.params, &[entry]).unwrap();
        Arc::make_mut(&mut font.info).params = params;
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    assert_eq!(map(&s).len(), 6);
}

#[test]
fn an_end_typed_inside_the_axis_cuts_it_there() {
    let mut s = mapped();
    let r = run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 550}));
    assert_eq!(map(&s).last(), Some(&(550.0, 137.5)), "on the line it had");
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular", "Medium"]);
    assert_eq!(r["warnings"], json!(["Weight now ends at 550.", "Off for export: SemiBold, Bold."]));
    assert_eq!(r["range"], json!({"minimum": 200.0, "default": 400.0, "maximum": 550.0}));

    // At a point the axis ends there.
    let mut s = mapped();
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "minimum": 300, "maximum": 400}));
    assert_eq!(map(&s), [(300.0, 50.0), (400.0, 80.0)]);
    assert_eq!(exported(&s), ["Light", "Regular"]);

    // Up to the point beside it the end keeps its place and only gets the new number.
    let mut s = mapped();
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 900}));
    assert_eq!((map(&s).last(), exported(&s).len()), (Some(&(900.0, 190.0)), 6));

    refused(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 350}), "starts from Regular at 400");
    refused(&mut s, "font.axes.setEnds", json!({"axis": "wght", "minimum": 900}), "less than");
    refused(&mut s, "font.axes.setEnds", json!({"axis": "wght"}), "both");
    let undos = s.doc().unwrap().history.undo.len();
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 900}));
    assert_eq!(s.doc().unwrap().history.undo.len(), undos, "the end it has is no change");
}

/// Bold is drawn past the end in each of these, and Hairline lay past the other end before.
#[test]
fn an_end_typed_switches_off_what_it_leaves_out_whatever_the_map_is() {
    let mut font = family();
    Arc::make_mut(&mut font.instances).push(Instance { name: "Hairline".into(), location: PerAxis::as_read(vec![5.0]), ..Instance::default() });

    // Falling: the heaviest drawing stands at the lowest number.
    let mut s = open(font);
    write_map(&mut s, &[(-190.0, 190.0), (-80.0, 80.0), (-20.0, 20.0)]);
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "minimum": -80}));
    assert_eq!(map(&s), [(-80.0, 80.0), (-20.0, 20.0)]);
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular", "Hairline"]);

    // From the styles: the map has no parameter before.
    let mut s = open(family());
    let regular = ends(&s, 0).1;
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": regular}));
    assert_eq!(map(&s).last(), Some(&(regular, 80.0)));
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular"]);
}

/// As a font that was opened so has it: nobody deleted a master.
#[test]
fn an_end_past_the_last_master_is_brought_back_to_it() {
    let mut font = family();
    // It names no master to start from.
    Arc::make_mut(&mut font.info).params.remove(axes::ORIGIN);
    Arc::make_mut(&mut font.masters).pop();
    let mut i = (**font.glyphs.as_arcs().first().unwrap()).clone();
    i.layers.pop();
    font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(i)]);
    let mut s = open(font);
    write_map(&mut s, &[(200.0, 20.0), (400.0, 80.0), (700.0, 190.0)]);
    let faults = glyphcraft_interp::designspace::axis_faults(s.font().unwrap());
    assert_eq!(faults.iter().map(|f| (f.axis, f.from, f.to)).collect::<Vec<_>>(), [(0, 400.0, 700.0)]);
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": faults[0].from}));
    assert_eq!(map(&s), [(200.0, 20.0), (400.0, 80.0)]);
    assert!(glyphcraft_interp::axes_that_turn_back(s.font().unwrap()).is_empty());
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular"], "the others were inside the axis");
    run(&mut s, "edit.undo", json!({}));

    // Between the last master and the end the axis is cut on its line, too.
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 550}));
    assert_eq!(map(&s).last(), Some(&(550.0, 135.0)));
}

/// The stated range goes on past Bold: Black was inside it, Ultra was not.
#[test]
fn an_end_typed_leaves_out_a_style_no_master_reached() {
    let mut font = family();
    font.axes.edit()[0].range = Some(AxisRange { minimum: 20.0, default: 80.0, maximum: 250.0 });
    let more = [("Black", 220.0), ("Ultra", 300.0)];
    Arc::make_mut(&mut font.instances).extend(more.map(|(name, at)| Instance {
        name: name.into(),
        location: PerAxis::as_read(vec![at]),
        ..Instance::default()
    }));
    let mut s = open(font);
    let r = run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 150}));
    assert_eq!(ends(&s, 0), (20.0, 80.0, 150.0));
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular", "Medium", "Ultra"]);
    assert_eq!(r["warnings"][1], "Off for export: SemiBold, Bold, Black.");
}

#[test]
fn a_stated_range_is_typed_in_the_same_way() {
    let mut font = family();
    font.axes.edit()[0].range = Some(AxisRange { minimum: 20.0, default: 80.0, maximum: 190.0 });
    let mut s = open(font);
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 100}));
    assert_eq!((ends(&s, 0), map(&s)), ((20.0, 80.0, 100.0), Vec::new()), "in design coordinates it needs no map");
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular"]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "font.axes.setEnds", json!({"axis": "wght", "maximum": 700}));
    assert_eq!((ends(&s, 0), map(&s)), ((20.0, 80.0, 700.0), vec![(20.0, 20.0), (80.0, 80.0), (700.0, 190.0)]));
}

#[test]
fn an_axis_goes_on_to_a_master_drawn_further_out_later() {
    let mut s = mapped();
    run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    let before = Arc::clone(&s.doc().unwrap().font);
    run(&mut s, "font.instance.toMaster", json!({"instance": {"index": 5}}));
    assert_eq!(map(&s), STYLES.map(|(_, user, design)| (user, design)), "by the values the styles state");
    assert_eq!(exported(&s), ["ExtraLight", "Light", "Regular"], "nobody asked for the others");
    assert_eq!(reached_again(s.font().unwrap(), &before), [3, 4, 5]);

    // Where no style says a number the end is on the line of the last two points.
    let mut s = mapped();
    run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    run(&mut s, "font.instance.remove", json!({"instances": [{"index": 3}, {"index": 4}, {"index": 5}]}));
    run(&mut s, "font.master.add", json!({"name": "Far", "axes": {"wght": 110}}));
    assert_eq!(map(&s).last(), Some(&(500.0, 110.0)));
}

/// Checks and Compatibility name a style beyond the masters, also in a font that was opened so.
#[test]
fn a_style_beyond_the_masters_is_a_problem_while_it_is_exported() {
    let mut s = mapped();
    run(&mut s, "font.master.remove", json!({"masters": ["bold"]}));
    let beyond = |s: &Session| {
        let found = glyphcraft_interp::problems::problems(s.font().unwrap());
        found.into_iter().filter(|p| p.code == glyphcraft_interp::problems::INSTANCE_EXTRAPOLATED).count()
    };
    assert_eq!(beyond(&s), 0);
    run(&mut s, "font.instance.set", json!({"instances": [{"index": 5}], "active": true}));
    assert_eq!(beyond(&s), 1);
}
