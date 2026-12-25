//! Axis commands (M9.15): list, add, edit, remove and reorder axes, the predefined axis names,
//! and the axis locations of masters and instances, on a two-axis, three-master font built in
//! code with an intermediate layer, an alternate layer and every axis parameter; and what follows
//! an axis edit elsewhere: Local Interpolation, the STAT parameters, cross-axis mappings,
//! interpolation curves, component locations, ignored audit results and a designspace's rules.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_engine::{EngineError, Session};
use glyphcraft_interp::instance::{InterpOptions, instance_font};
use glyphcraft_interp::params::{
    AXIS_MAPPINGS, AxisLocationEntry, VIRTUAL_MASTER, VirtualMasterEntry, axis_location, axis_mappings, set_axis_location, set_axis_mappings,
    set_virtual_masters, virtual_masters,
};
use glyphcraft_interp::{Designspace, GlyphSources};
use glyphcraft_model::plist::{Array, Dict, Num, Str, Value as Plist};
use glyphcraft_model::{
    Axis, AxisRule, Component, Family, Font, Hoi, HoiAxis, HoiCurve, Instance, Layer, Master, Param, Path, PerAxis, Shape, Snippet, fc_keys,
};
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

fn tags(s: &Session) -> Vec<String> {
    font(s).axes.iter().map(|a| a.tag.clone()).collect()
}

fn locations(s: &Session) -> Vec<Vec<f64>> {
    font(s).masters.iter().map(|m| m.location.in_order(&font(s).axes).into_owned()).collect()
}

fn layer<'f>(font: &'f Font, glyph: &str, id: &str) -> &'f Layer {
    font.glyph(glyph).unwrap().layers.iter().find(|l| l.id == id).unwrap()
}

fn warnings(out: &Value) -> Vec<String> {
    out["warnings"].as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect()
}

/// Axes Weight (`wght`) and Width (`wdth`). Masters Regular (`m01`, 400/100), Bold (`m02`,
/// 700/100) and Narrow (`m03`, 400/75); instance Medium at 550/100. Glyph `a` has an
/// intermediate layer `brace` under Bold at 550/90 and an alternate layer `alt` under Regular for
/// wght ≥ 600 and wdth ≤ 90. Regular has an Axis Location for both axes; the font has Axis
/// Mappings for both axes and a Virtual Master at 700/75.
fn two_axes() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        *font.axes.edit() = vec![
            Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() },
            Axis { name: "Width".into(), tag: "wdth".into(), ..Default::default() },
        ];
        let masters = Arc::make_mut(&mut font.masters);
        let regular = masters.get_mut(0).unwrap();
        regular.location = PerAxis::as_read(vec![400.0, 100.0]);
        let entries = [AxisLocationEntry { axis: "Weight".into(), location: 400.0 }, AxisLocationEntry { axis: "Width".into(), location: 100.0 }];
        regular.params = set_axis_location(&regular.params, &entries).unwrap();
        let metric_values = regular.metric_values.clone();
        for (id, name, location) in [("m02", "Bold", [700.0, 100.0]), ("m03", "Narrow", [400.0, 75.0])] {
            masters.push(Master {
                id: id.into(),
                name: name.into(),
                location: PerAxis::as_read(location.to_vec()),
                metric_values: metric_values.clone(),
                ..Default::default()
            });
        }
        Arc::make_mut(&mut font.instances).push(Instance {
            name: "Medium".into(),
            location: PerAxis::as_read(vec![550.0, 100.0]),
            ..Default::default()
        });
        let info = Arc::make_mut(&mut font.info);
        info.params = set_axis_mappings(&info.params, "wght", &[(300.0, 400.0), (700.0, 700.0)]).unwrap();
        info.params = set_axis_mappings(&info.params, "wdth", &[(75.0, 75.0), (100.0, 100.0)]).unwrap();
        let virtual_master = VirtualMasterEntry { coordinates: vec![("Weight".into(), 700.0), ("Width".into(), 75.0)] };
        info.params = set_virtual_masters(&info.params, &[virtual_master]).unwrap();
        for i in 0..font.glyphs.len() {
            let mut g = font.glyphs.get_mut_at(i).unwrap();
            let width = g.layers[0].width;
            g.layers.push(Layer::new("m02", width));
            g.layers.push(Layer::new("m03", width));
            if g.name == "a" {
                let mut brace = Layer::new("m02", width);
                brace.id = "brace".into();
                brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(550.0), Some(90.0)]);
                g.layers.push(brace);
                let mut alt = Layer::new("m01", width);
                alt.id = "alt".into();
                alt.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(600.0), max: None }, AxisRule { min: None, max: Some(90.0) }]);
                g.layers.push(alt);
            }
        }
        Ok(())
    })
    .unwrap();
    s
}

/// Where every source of glyph `a` sits, by layer id, each location by axis tag, as the
/// interpolation reads it.
fn source_locations(s: &Session) -> BTreeMap<String, BTreeMap<String, f64>> {
    let font = font(s);
    let ds = Designspace::new(font).unwrap();
    let sources = GlyphSources::of(font, &ds, "a").unwrap();
    let tags: Vec<String> = ds.axes().iter().map(|a| a.tag.trim_end().to_string()).collect();
    sources
        .main
        .iter()
        .chain(sources.alternates.iter().flat_map(|a| a.sources.iter()))
        .map(|src| (src.layer_id.clone(), tags.iter().cloned().zip(src.location.0.iter().copied()).collect()))
        .collect()
}

#[test]
fn font_axes_list_and_list_predefined() {
    let mut s = two_axes();
    let out = run(&mut s, "font.axes.list", json!({}));
    assert_eq!(
        out["axes"],
        json!([
            {"index": 0, "name": "Weight", "tag": "wght", "hidden": false, "warnings": []},
            {"index": 1, "name": "Width", "tag": "wdth", "hidden": false, "warnings": []}
        ])
    );
    let out = run(&mut s, "font.axes.listPredefined", json!({}));
    let axes = out["axes"].as_array().unwrap();
    for (name, tag) in [("Weight", "wght"), ("Width", "wdth"), ("Italic", "ital"), ("Slant", "slnt"), ("Optical Size", "opsz")] {
        assert!(axes.contains(&json!({"name": name, "tag": tag, "registered": true})), "{name} is predefined as a registered axis");
    }
    assert!(axes.iter().any(|a| a["registered"] == json!(false)), "the proposed axes follow the registered ones");
}

#[test]
fn font_axes_add_names_tags_and_new_coordinates() {
    let mut s = Session::with_document();
    s.edit("instance", |font| {
        Arc::make_mut(&mut font.instances).push(Instance { name: "Regular".into(), ..Default::default() });
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "font.axes.add", json!({}));
    assert_eq!(out["axis"], json!({"index": 0, "name": "Weight", "tag": "wght", "hidden": false}), "the first axis is Weight");
    assert_eq!(locations(&s), [vec![0.0]], "the master gets 0 on the new axis");
    assert_eq!(*font(&s).instances[0].location.in_order(&font(&s).axes), [0.0]);

    let out = run(&mut s, "font.axes.add", json!({}));
    assert_eq!(out["axis"]["name"], "Axis 2");
    assert_eq!(out["axis"]["tag"], "AXSA", "a private tag of four capitals");
    assert!(warnings(&out).is_empty(), "{out}");

    let out = run(&mut s, "font.axes.add", json!({"name": "Width", "hidden": true}));
    assert_eq!(out["axis"], json!({"index": 2, "name": "Width", "tag": "wdth", "hidden": true}), "a predefined name sets its tag");
    let out = run(&mut s, "font.axes.add", json!({"tag": "opsz"}));
    assert_eq!(out["axis"]["name"], "Optical Size", "a predefined tag names the axis");
    let out = run(&mut s, "font.axes.add", json!({"name": "Swash", "tag": "swl"}));
    assert_eq!(warnings(&out).len(), 2, "a short, lowercase private tag: {out}");
    assert_eq!(locations(&s), [vec![0.0; 5]]);

    refused(&mut s, "font.axes.add", json!({"tag": "wght"}), "tag `wght`");
    refused(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "WGHT"}), "named `Weight`");
    refused(&mut s, "font.axes.add", json!({"tag": "swl "}), "tag `swl `");
    refused(&mut s, "font.axes.add", json!({"tag": "toolong"}), "four printable");
    refused(&mut s, "font.axes.add", json!({"name": ""}), "empty");
}

#[test]
fn font_axes_add_gives_virtual_masters_a_coordinate_and_keeps_special_layers() {
    let mut s = two_axes();
    let before = (layer(font(&s), "a", "brace").clone(), layer(font(&s), "a", "alt").clone());
    run(&mut s, "font.axes.add", json!({"name": "Grade"}));
    assert_eq!(tags(&s), ["wght", "wdth", "GRAD"]);
    assert_eq!(locations(&s), [vec![400.0, 100.0, 0.0], vec![700.0, 100.0, 0.0], vec![400.0, 75.0, 0.0]]);
    assert_eq!(*font(&s).instances[0].location.in_order(&font(&s).axes), [550.0, 100.0, 0.0]);
    let vm = virtual_masters(font(&s)).unwrap();
    assert_eq!(vm[0].coordinates, [("Weight".to_string(), 700.0), ("Width".to_string(), 75.0), ("Grade".to_string(), 0.0)]);
    assert_eq!((layer(font(&s), "a", "brace"), layer(font(&s), "a", "alt")), (&before.0, &before.1), "special layers inherit or stay open");
}

#[test]
fn font_axes_set_predefined_name_sets_tag_and_parameters_follow() {
    let mut s = two_axes();
    let out = run(&mut s, "font.axes.set", json!({"axis": "wdth", "name": "Optical Size"}));
    assert_eq!(out["axis"], json!({"index": 1, "name": "Optical Size", "tag": "opsz", "hidden": false}));
    assert_eq!(tags(&s), ["wght", "opsz"]);
    let mappings: Vec<String> = axis_mappings(font(&s)).unwrap().into_iter().map(|(t, _)| t).collect();
    assert_eq!(mappings, ["wght", "opsz"], "the mapping follows the tag");
    let entries = axis_location(&font(&s).masters[0].params).unwrap().unwrap();
    assert_eq!(entries[1], AxisLocationEntry { axis: "Optical Size".into(), location: 100.0 }, "the Axis Location follows the name");
    assert_eq!(virtual_masters(font(&s)).unwrap()[0].coordinates[1].0, "Optical Size");

    run(&mut s, "font.axes.set", json!({"axis": 0, "hidden": true}));
    assert!(font(&s).axes[0].hidden);
    let out = run(&mut s, "font.axes.set", json!({"axis": "Optical Size", "name": "Serif"}));
    assert_eq!(out["axis"]["tag"], "opsz", "a free-form name leaves the tag");
    let out = run(&mut s, "font.axes.set", json!({"axis": 1, "tag": "SERF"}));
    assert!(warnings(&out).is_empty(), "{out}");

    refused(&mut s, "font.axes.set", json!({"axis": "wght", "tag": "SERF"}), "tag `SERF`");
    refused(&mut s, "font.axes.set", json!({"axis": "wght", "name": "Serif"}), "named `Serif`");
    refused(&mut s, "font.axes.set", json!({"axis": 2, "hidden": true}), "axis");
    refused(&mut s, "font.axes.set", json!({"axis": "slnt", "hidden": true}), "no axis `slnt`");
    refused(&mut s, "font.axes.set", json!({"axis": "wght"}), "at least one");
}

#[test]
fn font_axes_remove_drops_the_coordinate_everywhere() {
    let mut s = two_axes();
    let out = run(&mut s, "font.axes.remove", json!({"axis": "wdth"}));
    assert_eq!(out["removed"]["tag"], "wdth");
    assert_eq!(tags(&s), ["wght"]);
    assert_eq!(locations(&s), [vec![400.0], vec![700.0], vec![400.0]]);
    assert_eq!(*font(&s).instances[0].location.in_order(&font(&s).axes), [550.0]);
    assert_eq!(*layer(font(&s), "a", "brace").info.attrs.coordinates.in_order(&font(&s).axes), [Some(550.0)]);
    assert_eq!(*layer(font(&s), "a", "alt").info.attrs.axis_rules.in_order(&font(&s).axes), [AxisRule { min: Some(600.0), max: None }]);
    let mappings: Vec<String> = axis_mappings(font(&s)).unwrap().into_iter().map(|(t, _)| t).collect();
    assert_eq!(mappings, ["wght"]);
    assert_eq!(axis_location(&font(&s).masters[0].params).unwrap().unwrap(), [AxisLocationEntry { axis: "Weight".into(), location: 400.0 }]);
    assert_eq!(virtual_masters(font(&s)).unwrap()[0].coordinates, [("Weight".to_string(), 700.0)]);
    assert!(warnings(&out).iter().any(|w| w.contains("`Regular`, `Narrow`")), "Regular and Narrow now coincide: {out}");

    let out = run(&mut s, "font.axes.remove", json!({"axis": 0}));
    assert!(font(&s).axes.is_empty());
    assert_eq!(*layer(font(&s), "a", "alt").info.attrs.axis_rules.in_order(&font(&s).axes), [AxisRule::default()], "the alternate layer stays `[]`");
    assert_eq!(*layer(font(&s), "a", "brace").info.attrs.coordinates.in_order(&font(&s).axes), [None], "the intermediate layer stays one");
    assert!(warnings(&out).iter().any(|w| w.contains("`a`")), "the brace layer sits at its master: {out}");
    let params = &font(&s).info.params;
    assert!(params.get(AXIS_MAPPINGS).is_none() && params.get(VIRTUAL_MASTER).is_none(), "emptied parameters are removed");
    assert_eq!(axis_location(&font(&s).masters[0].params).unwrap(), None);

    refused(&mut s, "font.axes.remove", json!({"axis": 0}), "no axes");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(tags(&s), ["wght"], "one undo step brings the axis back");
    assert_eq!(*layer(font(&s), "a", "brace").info.attrs.coordinates.in_order(&font(&s).axes), [Some(550.0)]);
}

#[test]
fn font_axes_reorder_permutes_every_list() {
    let mut s = two_axes();
    let out = run(&mut s, "font.axes.reorder", json!({"order": ["wdth", "wght"]}));
    assert_eq!(out["axes"], json!(["wdth", "wght"]));
    assert_eq!(tags(&s), ["wdth", "wght"]);
    assert_eq!(locations(&s), [vec![100.0, 400.0], vec![100.0, 700.0], vec![75.0, 400.0]]);
    assert_eq!(*font(&s).instances[0].location.in_order(&font(&s).axes), [100.0, 550.0]);
    assert_eq!(*layer(font(&s), "a", "brace").info.attrs.coordinates.in_order(&font(&s).axes), [Some(90.0), Some(550.0)]);
    assert_eq!(
        *layer(font(&s), "a", "alt").info.attrs.axis_rules.in_order(&font(&s).axes),
        [AxisRule { min: None, max: Some(90.0) }, AxisRule { min: Some(600.0), max: None }]
    );
    let mappings: Vec<String> = axis_mappings(font(&s)).unwrap().into_iter().map(|(t, _)| t).collect();
    assert_eq!(mappings, ["wdth", "wght"]);
    let entries: Vec<String> = axis_location(&font(&s).masters[0].params).unwrap().unwrap().into_iter().map(|e| e.axis).collect();
    assert_eq!(entries, ["Width", "Weight"]);

    // Indexes name the same axes as tags.
    let mut by_index = two_axes();
    run(&mut by_index, "font.axes.reorder", json!({"order": [1, 0]}));
    assert_eq!(font(&by_index), font(&s), "an index permutation reorders as the tags do");
    refused(&mut s, "font.axes.reorder", json!({"order": [0, 0]}), "twice");
    refused(&mut s, "font.axes.reorder", json!({"order": [0, 2]}), "not an axis index");

    refused(&mut s, "font.axes.reorder", json!({"order": ["wght"]}), "one entry for each axis of the font: it has 1 for 2");
    refused(&mut s, "font.axes.reorder", json!({"order": ["wght", "wght"]}), "twice");
    refused(&mut s, "font.axes.reorder", json!({"order": ["wght", "slnt"]}), "no axis `slnt`");
    let before = Arc::clone(&s.doc().unwrap().font);
    run(&mut s, "font.axes.reorder", json!({"order": ["wdth", "wght"]}));
    assert!(Arc::ptr_eq(&before, &s.doc().unwrap().font), "the current order changes nothing");
}

#[test]
fn axis_edits_keep_every_source_location() {
    let mut s = two_axes();
    let before = source_locations(&s);
    assert!(before.contains_key("brace") && before.contains_key("alt"), "{before:?}");

    run(&mut s, "font.axes.reorder", json!({"order": ["wdth", "wght"]}));
    assert_eq!(source_locations(&s), before, "reordering moves no source");

    let out = run(&mut s, "font.axes.add", json!({}));
    assert_eq!(out["axis"]["tag"], "AXSA");
    let mut widened = before.clone();
    for location in widened.values_mut() {
        location.insert("AXSA".into(), 0.0);
    }
    assert_eq!(source_locations(&s), widened, "every source, the intermediate layer included, sits at 0 on the new axis");

    run(&mut s, "font.axes.remove", json!({"axis": "AXSA"}));
    assert_eq!(source_locations(&s), before, "removing the new axis restores every location");
}

#[test]
fn font_master_set_axis_location_keeps_the_other_axes() {
    let mut s = two_axes();
    let out = run(&mut s, "font.master.setAxisLocation", json!({"masters": ["Bold"], "location": {"wdth": 80}}));
    assert_eq!(out["masters"], json!(["m02"]));
    assert_eq!(*font(&s).masters[1].location.in_order(&font(&s).axes), [700.0, 80.0]);
    let out = run(&mut s, "font.master.setAxisLocation", json!({"masters": ["m03"], "location": {"wdth": 100}}));
    assert!(warnings(&out).iter().any(|w| w.contains("`Regular`, `Narrow`")), "{out}");

    s.edit("short location", |font| {
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::default();
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": {"wdth": 90}}));
    assert_eq!(*font(&s).masters[0].location.in_order(&font(&s).axes), [100.0, 90.0], "a short location is read with the defaults");

    refused(&mut s, "font.master.setAxisLocation", json!({"masters": ["Bold"], "location": {"slnt": 1}}), "no axis `slnt`");
    refused(&mut s, "font.master.setAxisLocation", json!({"masters": ["Bold"], "location": {}}), "names no axis");
    refused(&mut s, "font.master.setAxisLocation", json!({"masters": ["Bold"], "location": {"wght": "heavy"}}), "finite");
    refused(&mut s, "font.master.setAxisLocation", json!({"masters": ["Bold"], "location": {"wght": 1e9}}), "finite");
    refused(&mut s, "font.master.setAxisLocation", json!({"masters": ["Black"], "location": {"wght": 900}}), "Black");
}

#[test]
fn font_instance_set_axis_location_names_extrapolated_instances() {
    let mut s = two_axes();
    let out = run(&mut s, "font.instance.setAxisLocation", json!({"instances": ["Medium"], "location": {"wght": 500}}));
    assert_eq!(out, json!({"instances": [0], "warnings": []}));
    assert_eq!(*font(&s).instances[0].location.in_order(&font(&s).axes), [500.0, 100.0]);
    let out = run(&mut s, "font.instance.setAxisLocation", json!({"instances": [0], "location": {"wght": 1000, "wdth": 100}}));
    assert_eq!(*font(&s).instances[0].location.in_order(&font(&s).axes), [1000.0, 100.0]);
    let w = warnings(&out);
    assert!(w.len() == 1 && w[0].contains("wght") && w[0].contains("extrapolated"), "{out}");

    refused(&mut s, "font.instance.setAxisLocation", json!({"instances": ["Nope"], "location": {"wght": 400}}), "Nope");
    refused(&mut s, "font.instance.setAxisLocation", json!({"instances": [0]}), "`location` is required");
}

#[test]
fn font_instance_placement_names_the_axes_an_export_extrapolates_on() {
    let mut s = two_axes();
    let out = run(&mut s, "font.instance.placement", json!({}));
    assert_eq!(out, json!({"instances": [{"index": 0, "outside": []}]}));
    let set = run(&mut s, "font.instance.setAxisLocation", json!({"instances": [0], "location": [1000, 50]}));
    assert_eq!(*font(&s).instances[0].location.in_order(&font(&s).axes), [1000.0, 50.0], "the list form sets the axes in order");
    let out = run(&mut s, "font.instance.placement", json!({"instances": ["Medium"]}));
    assert_eq!(out["instances"][0]["outside"], json!(["wght", "wdth"]));
    assert_eq!(out["instances"][0]["warning"], set["warnings"][0], "the query and the command give one warning");

    // A setting is never extrapolated; warnings past ten are counted.
    s.edit("more instances", |font| {
        let list = Arc::make_mut(&mut font.instances);
        list.push(Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() });
        for k in 0..12 {
            list.push(Instance { name: format!("Far {k}"), location: PerAxis::as_read(vec![400.0, 100.0]), ..Default::default() });
        }
        Ok(())
    })
    .unwrap();
    let out = run(&mut s, "font.instance.placement", json!({"instances": [1]}));
    assert_eq!(out, json!({"instances": [{"index": 1, "outside": []}]}));
    let all: Vec<Value> = (2..14).map(|i| json!(i)).collect();
    let out = run(&mut s, "font.instance.setAxisLocation", json!({"instances": all, "location": {"wght": 2000}}));
    let w = warnings(&out);
    assert_eq!(w.len(), 11, "{out}");
    assert!(w[10].starts_with("and 2 more"), "{out}");
    refused(&mut s, "font.instance.setAxisLocation", json!({"instances": [0], "location": [1, 2, 3]}), "3 against 2");
    refused(&mut s, "font.instance.setAxisLocation", json!({"instances": [0], "location": [null]}), "names no axis");
    refused(&mut s, "font.instance.setAxisLocation", json!({"instances": [0], "location": "wght"}), "object of tags or a list");
}

/// Ignore out of bounds instances: an instance beyond the masters (Ultra, 1000 on wght) is left
/// out of the static export with a reason; one inside (Medium) is built, and a named one is built.
#[test]
fn ignore_out_of_bounds_instances_leaves_extrapolated_instances_out_of_the_export() {
    let mut s = two_axes();
    s.edit("ultra", |font| {
        Arc::make_mut(&mut font.instances).push(Instance {
            name: "Ultra".into(),
            location: PerAxis::as_read(vec![1000.0, 100.0]),
            ..Default::default()
        });
        Ok(())
    })
    .unwrap();
    let plan = |s: &mut Session, request: Value| -> (Vec<String>, Vec<Value>) {
        let out = run(s, "font.compilePlan", request);
        let built = out["outputs"].as_array().unwrap().iter().map(|o| o["instance"].as_str().unwrap().to_string()).collect();
        (built, out["skipped"].as_array().unwrap().clone())
    };
    let every = json!({"formats": ["ttf"], "sections": ["outputs"]});
    let (built, skipped) = plan(&mut s, every.clone());
    assert_eq!(built, ["Medium", "Ultra"], "off: Ultra is extrapolated and built");
    assert!(skipped.is_empty(), "{skipped:?}");

    s.edit("ignore", |font| {
        Arc::make_mut(&mut font.info).params.set(glyphcraft_interp::params::IGNORE_OUT_OF_BOUNDS, glyphcraft_model::plist::Value::Bool(true));
        Ok(())
    })
    .unwrap();
    let (built, skipped) = plan(&mut s, every);
    assert_eq!(built, ["Medium"]);
    assert_eq!(skipped.len(), 1, "{skipped:?}");
    assert_eq!(skipped[0]["instance"], "Ultra");
    let reason = skipped[0]["reason"].as_str().unwrap();
    assert!(reason.contains("wght") && reason.contains("Ignore out of bounds instances"), "{reason}");
    let (built, _) = plan(&mut s, json!({"formats": ["ttf"], "sections": ["outputs"], "instances": ["Ultra"]}));
    assert_eq!(built, ["Ultra"], "a named instance is built");

    let out = run(&mut s, "file.generateInstances", json!({}));
    let made: Vec<&str> = out["documents"].as_array().unwrap().iter().map(|d| d["instance"].as_str().unwrap()).collect();
    assert_eq!(made, ["Medium"]);
    let w = warnings(&out);
    assert!(w.len() == 1 && w[0].contains("`Ultra`"), "{out}");
}

/// Export All lists the instances Ignore out of bounds instances leaves out under the document's
/// skipped, and when it leaves out every instance it builds nothing and says why.
#[test]
fn export_all_lists_the_instances_ignore_out_of_bounds_leaves_out() {
    let mut s = two_axes();
    s.edit("ultra and ignore", |font| {
        Arc::make_mut(&mut font.instances).push(Instance {
            name: "Ultra".into(),
            location: PerAxis::as_read(vec![1000.0, 100.0]),
            ..Default::default()
        });
        Arc::make_mut(&mut font.info).params.set(glyphcraft_interp::params::IGNORE_OUT_OF_BOUNDS, glyphcraft_model::plist::Value::Bool(true));
        Ok(())
    })
    .unwrap();
    let dir = std::env::temp_dir().join(format!("glyphcraft-axes-oob-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let out = run(&mut s, "file.exportAll", json!({"destination": dir.join("all"), "timestamp": 0}));
    let doc = &out["documents"][0];
    let built: Vec<&str> = doc["fonts"].as_array().unwrap().iter().map(|f| f["instance"].as_str().unwrap()).collect();
    assert_eq!(built, ["Medium"], "{out}");
    let skipped = doc["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{out}");
    assert_eq!(skipped[0]["instance"], "Ultra");
    let check = run(&mut s, "file.exportCheck", json!({}));
    assert_eq!((&check["skipped"], &check["files"]), (&doc["skipped"], &json!(1)), "the check says the same: {check}");

    s.edit("only ultra", |font| {
        Arc::make_mut(&mut font.instances).retain(|i| i.name == "Ultra");
        Ok(())
    })
    .unwrap();
    let e = s.execute("file.exportAll", &json!({"destination": dir.join("none"), "timestamp": 0})).unwrap_err().to_string();
    assert!(e.contains("nothing could be built") && e.contains("Ultra") && e.contains("Ignore out of bounds instances"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two axes with one tag, as a file can hold them: Weight and Weight Too, both `wght`; masters
/// at 400/10 and 700/90, an instance at 550/50.
fn shared_tag() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        *font.axes.edit() = vec![
            Axis { name: "Weight".into(), tag: "wght".into(), ..Default::default() },
            Axis { name: "Weight Too".into(), tag: "wght".into(), ..Default::default() },
        ];
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![400.0, 10.0]);
        let metric_values = masters[0].metric_values.clone();
        masters.push(Master {
            id: "m02".into(),
            name: "Bold".into(),
            location: PerAxis::as_read(vec![700.0, 90.0]),
            metric_values,
            ..Default::default()
        });
        Arc::make_mut(&mut font.instances).push(Instance {
            name: "Medium".into(),
            location: PerAxis::as_read(vec![550.0, 50.0]),
            ..Default::default()
        });
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn two_axes_with_one_tag_are_edited_by_index_and_a_shared_tag_is_refused() {
    let mut s = shared_tag();
    let out = run(&mut s, "font.axes.list", json!({}));
    for axis in out["axes"].as_array().unwrap() {
        assert!(axis["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("another axis has the tag")), "{out}");
    }

    run(&mut s, "font.master.setAxisLocation", json!({"masters": ["Bold"], "location": [null, 80]}));
    assert_eq!(*font(&s).masters[1].location.in_order(&font(&s).axes), [700.0, 80.0], "the second axis changes, the first keeps its value");
    refused(&mut s, "font.master.setAxisLocation", json!({"masters": ["Bold"], "location": {"wght": 600}}), "more than one axis");
    refused(&mut s, "font.axes.set", json!({"axis": "wght", "hidden": true}), "more than one axis");

    run(&mut s, "font.axes.set", json!({"axis": 1, "hidden": true}));
    run(&mut s, "font.axes.set", json!({"axis": 1, "name": "Weight Again"}));
    assert_eq!(font(&s).axes[1].name, "Weight Again");
    assert!(font(&s).axes[1].hidden && !font(&s).axes[0].hidden);
    refused(&mut s, "font.axes.set", json!({"axis": 1, "name": "Weight"}), "already has an axis named");

    run(&mut s, "font.axes.reorder", json!({"order": [1, 0]}));
    let names: Vec<&str> = font(&s).axes.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Weight Again", "Weight"]);
    assert_eq!(*font(&s).masters[1].location.in_order(&font(&s).axes), [80.0, 700.0], "locations move with their axes");
    refused(&mut s, "font.axes.reorder", json!({"order": ["wght", "wght"]}), "more than one axis");

    // The designspace refuses the shared tag; the placement still compares with the masters.
    run(&mut s, "font.instance.setAxisLocation", json!({"instances": [0], "location": [95, 1000]}));
    let out = run(&mut s, "font.instance.placement", json!({}));
    assert_eq!(out["instances"][0]["outside"], json!(["wght", "wght"]), "{out}");
}

// ── What else names an axis ─────────────────────────────────────────────────────────────────────

fn text(s: &str) -> Plist {
    Plist::String(Str::new(s))
}

/// `two_axes` with `e` and `n` drawn as a box whose width follows the weight and whose height
/// follows the width, and a second instance, Medium Narrow, at 550/80.
fn drawn() -> Session {
    let mut s = two_axes();
    s.edit("draw", |font| {
        for name in ["e", "n"] {
            let mut g = font.glyph_mut(name)?;
            for l in &mut g.layers {
                let (w, h) = match l.id.as_str() {
                    "m01" => (100.0, 500.0),
                    "m02" => (400.0, 500.0),
                    _ => (100.0, 250.0),
                };
                l.shapes = vec![Shape::Path(Path::rect(0.0, 0.0, w, h))];
            }
        }
        Arc::make_mut(&mut font.instances).push(Instance {
            name: "Medium Narrow".into(),
            location: PerAxis::as_read(vec![550.0, 80.0]),
            ..Default::default()
        });
        Ok(())
    })
    .unwrap();
    s
}

/// The nodes of `e` and `n` in the static export of each instance, in thousandths of a unit.
fn exported(s: &Session) -> Vec<[Vec<(i64, i64)>; 2]> {
    let font = font(s);
    (0..font.instances.len())
        .map(|i| {
            let out = instance_font(font, i, &InterpOptions::default()).unwrap();
            ["e", "n"].map(|g| {
                let Shape::Path(p) = &out.glyph(g).unwrap().layers[0].shapes[0] else { panic!("not a path") };
                p.nodes.iter().map(|n| ((n.x * 1000.0).round() as i64, (n.y * 1000.0).round() as i64)).collect()
            })
        })
        .collect()
}

fn local(params: &glyphcraft_model::Params) -> Option<&str> {
    params.get("Local Interpolation").and_then(Plist::as_str)
}

fn set_local(s: &mut Session, instance: Option<usize>, value: &str) {
    s.edit("local", |font| {
        let prm = Param::new("Local Interpolation", text(value));
        match instance {
            Some(i) => Arc::make_mut(&mut font.instances)[i].params.0.push(prm),
            None => Arc::make_mut(&mut font.info).params.0.push(prm),
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn reordering_moves_local_interpolation_and_exports_the_same_instances() {
    // Values for both axes trade places.
    let mut s = drawn();
    set_local(&mut s, Some(0), "650; 80; include: e");
    let before = exported(&s);
    assert_ne!(before[0][0], before[0][1], "the parameter moves e away from n");
    let out = run(&mut s, "font.axes.reorder", json!({"order": ["wdth", "wght"]}));
    assert_eq!(out["warnings"], json!([]));
    assert_eq!(local(&font(&s).instances[0].params), Some("80; 650; include: e"));
    assert_eq!(exported(&s), before);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(local(&font(&s).instances[0].params), Some("650; 80; include: e"), "one undo step");

    // A missing width before the weight takes the instance's own.
    let mut s = drawn();
    set_local(&mut s, Some(1), "650; include: e");
    let before = exported(&s);
    run(&mut s, "font.axes.reorder", json!({"order": ["wdth", "wght"]}));
    assert_eq!(local(&font(&s).instances[1].params), Some("80; 650; include: e"));
    assert_eq!(exported(&s), before);

    // The instances differ on the missing axis, so each gets the font's value with its own width.
    let mut s = drawn();
    set_local(&mut s, None, "650; include: e");
    let before = exported(&s);
    let out = run(&mut s, "font.axes.reorder", json!({"order": ["wdth", "wght"]}));
    assert!(warnings(&out)[0].contains("Local Interpolation"), "{out}");
    let f = font(&s);
    assert_eq!(local(&f.info.params), None);
    assert_eq!([0, 1].map(|i| local(&f.instances[i].params)), [Some("100; 650; include: e"), Some("80; 650; include: e")]);
    assert_eq!(exported(&s), before);

    // A value the interpolation refuses stays as it is.
    let mut s = drawn();
    set_local(&mut s, Some(0), "1; 2; 3; include: e");
    set_local(&mut s, Some(1), "bold; include: e");
    run(&mut s, "font.axes.reorder", json!({"order": ["wdth", "wght"]}));
    assert_eq!([0, 1].map(|i| local(&font(&s).instances[i].params)), [Some("1; 2; 3; include: e"), Some("bold; include: e")]);
}

#[test]
fn removing_an_axis_takes_its_local_interpolation_value() {
    let mut s = drawn();
    set_local(&mut s, Some(0), "650; 80; include: e");
    set_local(&mut s, Some(1), "650; include: e");
    run(&mut s, "font.axes.remove", json!({"axis": "wght"}));
    let f = font(&s);
    assert_eq!(local(&f.instances[0].params), Some("80; include: e"));
    assert_eq!(local(&f.instances[1].params), None, "no value is left");

    // With a value of the font's, the emptied one still keeps it from the instance.
    let mut s = drawn();
    set_local(&mut s, None, "600; 90; include: n");
    set_local(&mut s, Some(1), "650; include: e");
    run(&mut s, "font.axes.remove", json!({"axis": "wght"}));
    let f = font(&s);
    assert_eq!((local(&f.info.params), local(&f.instances[1].params)), (Some("90; include: n"), Some("include: e")));
}

fn location(entries: &[(&str, f64)]) -> Plist {
    let mut d = Dict::new();
    for (tag, v) in entries {
        d.insert(*tag, glyphcraft_model::axes::number_value(*v).unwrap());
    }
    Plist::Dict(d)
}

fn mapping(input: &[(&str, f64)], output: &[(&str, f64)]) -> Plist {
    let mut d = Dict::new();
    d.insert("input", location(input));
    d.insert("output", location(output));
    Plist::Dict(d)
}

/// The stored mappings as (input, output), each (tag, value) in the stored order.
type Sides = Vec<[Vec<(String, f64)>; 2]>;

fn mappings(s: &Session) -> Sides {
    let Some(root) = font(s).info.user_data.get(fc_keys::CROSS_AXIS_MAPPINGS) else { return Vec::new() };
    let side = |m: &Plist, key: &str| -> Vec<(String, f64)> {
        let d = m.as_dict().unwrap().get(key).unwrap().as_dict().unwrap();
        d.entries.iter().map(|(k, v)| (k.as_str().to_string(), v.as_num().map(Num::as_f64).unwrap())).collect()
    };
    let list = root.as_dict().unwrap().get("mappings").unwrap().as_array().unwrap();
    list.items.iter().map(|m| [side(m, "input"), side(m, "output")]).collect()
}

fn pairs(entries: &[(&str, f64)]) -> Vec<(String, f64)> {
    entries.iter().map(|(t, v)| (t.to_string(), *v)).collect()
}

const DOCUMENT: &str = r#"<?xml version='1.0' encoding='UTF-8'?>
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="400" maximum="700" default="400"/>
    <axis tag="wdth" name="Width" minimum="75" maximum="100" default="100"/>
  </axes>
  <rules>
    <rule name="narrow">
      <conditionset>
        <condition name="Width" maximum="90"/>
      </conditionset>
      <conditionset>
        <condition name="Weight" minimum="600"/>
        <condition name="Width" maximum="95"/>
      </conditionset>
      <sub name="e" with="n"/>
    </rule>
  </rules>
</designspace>
"#;

/// `two_axes` with everything else that names an axis, on both of them: curves on `a`'s first
/// node (one more on a background), a component in `b` with a location, the STAT parameters of
/// the instance, three cross-axis mappings, two ignored audit results, a kept designspace
/// document and feature code.
fn references() -> Session {
    let mut s = two_axes();
    s.edit("references", |font| {
        let curved = || {
            let mut path = Path::rect(0.0, 0.0, 100.0, 100.0);
            let curve = |axis: &str, x: f64| HoiAxis { axis: axis.into(), curve: HoiCurve::Point { x, y: 5.0 } };
            path.nodes[0].info.hoi = Hoi(vec![curve("wght", 10.0), curve("wdth", 20.0)]);
            Shape::Path(path)
        };
        {
            let mut g = font.glyph_mut("a")?;
            g.layers[0].shapes = vec![curved()];
            g.layers[0].info.background = Some(glyphcraft_model::Background { shapes: vec![curved()], ..Default::default() });
        }
        {
            let mut g = font.glyph_mut("b")?;
            let mut both = Component::new("a", 0.0, 0.0);
            both.set_location(&BTreeMap::from([("wght".to_string(), 500.0), ("wdth".to_string(), 90.0)]));
            let mut width = Component::new("a", 200.0, 0.0);
            width.set_location(&BTreeMap::from([("wdth".to_string(), 80.0)]));
            g.layers[0].shapes = vec![Shape::Component(both), Shape::Component(width)];
        }
        let params = &mut Arc::make_mut(&mut font.instances)[0].params.0;
        for (name, tag) in
            [("Elidable STAT Axis Value Name", "wght"), ("Elidable STAT Axis Value Name", "wdth"), ("Style Name as STAT entry", "wdth")]
        {
            params.push(Param::new(name, text(tag)));
        }
        params.push(Param::new("Replace Feature", text("rvrn; condition 90 < wdth;\nsub a by b;")));

        let items = vec![
            mapping(&[("wght", 700.0), ("wdth", 100.0)], &[("wght", 650.0)]),
            mapping(&[("wght", 700.0), ("wdth", 75.0)], &[("wght", 600.0), ("wdth", 80.0)]),
            mapping(&[("wght", 550.0)], &[("wdth", 90.0)]),
        ];
        let mut cross = Dict::new();
        cross.insert("mappings", Plist::Array(Array { items, ..Default::default() }));
        let ignored = |axis: &str| {
            let mut place = Dict::new();
            place.insert("axis", text(axis));
            let mut entry = Dict::new();
            entry.insert("check", text("check.fvar.range"));
            entry.insert("location", Plist::Dict(place));
            Plist::Dict(entry)
        };
        let mut audit = Dict::new();
        audit.insert("ignored", Plist::Array(Array { items: vec![ignored("wdth"), ignored("wght")], ..Default::default() }));
        let data = &mut Arc::make_mut(&mut font.info).user_data.0;
        data.insert(fc_keys::CROSS_AXIS_MAPPINGS, Plist::Dict(cross));
        data.insert(fc_keys::AUDIT, Plist::Dict(audit));

        Arc::make_mut(&mut font.extra).insert(Family::Designspace, "document", text(DOCUMENT));
        let features = &mut Arc::make_mut(&mut font.features).features;
        features.push(Snippet { name: "kern".into(), code: "pos a b (wdth=75:10 wdth=100:20);".into(), ..Default::default() });
        features.push(Snippet { name: "liga".into(), code: "# wdth\nsub wdth by a;".into(), ..Default::default() });
        Ok(())
    })
    .unwrap();
    s
}

fn curves(s: &Session, background: bool) -> Vec<(String, f64)> {
    let l = &font(s).glyph("a").unwrap().layers[0];
    let shapes = if background { &l.info.background.as_ref().unwrap().shapes } else { &l.shapes };
    let Shape::Path(p) = &shapes[0] else { panic!("not a path") };
    let x = |c: &HoiCurve| if let HoiCurve::Point { x, .. } = c { *x } else { panic!("not a point") };
    p.nodes[0].info.hoi.0.iter().map(|e| (e.axis.clone(), x(&e.curve))).collect()
}

fn component_locations(s: &Session) -> Vec<Option<BTreeMap<String, f64>>> {
    let l = &font(s).glyph("b").unwrap().layers[0];
    l.shapes.iter().map(|sh| if let Shape::Component(c) = sh { c.location() } else { panic!("not a component") }).collect()
}

fn instance_tags(s: &Session, name: &str) -> Vec<String> {
    font(s).instances[0].params.all(name).filter_map(Plist::as_str).map(str::to_string).collect()
}

fn ignored_axes(s: &Session) -> Vec<String> {
    let audit = font(s).info.user_data.get(fc_keys::AUDIT).unwrap().as_dict().unwrap();
    let axis = |e: &Plist| e.as_dict()?.get("location")?.as_dict()?.get("axis")?.as_str().map(str::to_string);
    audit.get("ignored").unwrap().as_array().unwrap().items.iter().filter_map(axis).collect()
}

/// What the kept designspace's rules hold, one list of ranges per condition set.
fn rule_sets(s: &Session) -> Vec<Vec<AxisRule>> {
    glyphcraft_interp::doc_rules::document_rules(font(s)).unwrap().rules[0].sets.clone()
}

fn range(min: Option<f64>, max: Option<f64>) -> AxisRule {
    AxisRule { min, max }
}

#[test]
fn a_new_tag_or_name_is_followed_everywhere_in_one_step() {
    let mut s = references();
    let before = Arc::clone(&s.doc().unwrap().font);
    let sets = rule_sets(&s);
    assert_eq!(sets, [vec![range(None, None), range(None, Some(90.0))], vec![range(Some(600.0), None), range(None, Some(95.0))]]);

    let out = run(&mut s, "font.axes.set", json!({"axis": "wdth", "name": "Reach", "tag": "RECH"}));
    assert_eq!(curves(&s, false), pairs(&[("wght", 10.0), ("RECH", 20.0)]));
    assert_eq!(curves(&s, true), pairs(&[("wght", 10.0), ("RECH", 20.0)]), "backgrounds too");
    let at = component_locations(&s);
    assert_eq!(at[0], Some(BTreeMap::from([("wght".to_string(), 500.0), ("RECH".to_string(), 90.0)])));
    assert_eq!(at[1], Some(BTreeMap::from([("RECH".to_string(), 80.0)])));
    assert_eq!(instance_tags(&s, "Elidable STAT Axis Value Name"), ["wght", "RECH"]);
    assert_eq!(instance_tags(&s, "Style Name as STAT entry"), ["RECH"]);
    assert_eq!(
        mappings(&s),
        [
            [pairs(&[("wght", 700.0), ("RECH", 100.0)]), pairs(&[("wght", 650.0)])],
            [pairs(&[("wght", 700.0), ("RECH", 75.0)]), pairs(&[("wght", 600.0), ("RECH", 80.0)])],
            [pairs(&[("wght", 550.0)]), pairs(&[("RECH", 90.0)])],
        ]
    );
    assert_eq!(ignored_axes(&s), ["RECH", "wght"]);
    assert_eq!(rule_sets(&s), sets, "the rules hold where they held");

    let warning = warnings(&out).into_iter().find(|w| w.contains("feature code")).unwrap();
    assert!(warning.contains("`wdth`") && warning.contains("feature `kern`") && warning.contains("`Replace Feature`"), "{warning}");
    assert!(!warning.contains("liga"), "a comment and a glyph name are not the axis: {warning}");
    assert!(font(&s).features.features.iter().any(|f| f.code.contains("wdth=75")), "feature code is not changed");

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), &*before, "one undo step");
}

#[test]
fn a_new_tag_replaces_what_another_axis_left_under_it() {
    let mut s = references();
    s.edit("left over", |font| {
        let mut g = font.glyph_mut("a")?;
        let Shape::Path(p) = &mut g.layers[0].shapes[0] else { panic!("not a path") };
        p.nodes[0].info.hoi.0.push(HoiAxis { axis: "RECH".into(), curve: HoiCurve::Point { x: 99.0, y: 0.0 } });
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.axes.set", json!({"axis": "wdth", "tag": "RECH"}));
    assert_eq!(curves(&s, false), pairs(&[("wght", 10.0), ("RECH", 20.0)]), "one curve per axis");
}

#[test]
fn a_tag_two_axes_share_stays_with_the_other_axis() {
    let mut s = references();
    s.edit("share", |font| {
        font.axes.edit()[1].tag = "wght".into();
        Ok(())
    })
    .unwrap();
    let before = curves(&s, false);
    let out = run(&mut s, "font.axes.set", json!({"axis": 1, "tag": "RECH"}));
    assert_eq!(curves(&s, false), before);
    assert_eq!(axis_mappings(font(&s)).unwrap()[0].0, "wght");
    assert_eq!(tags(&s), ["wght", "RECH"], "{out}");
}

#[test]
fn a_removed_axis_leaves_nothing_behind() {
    let mut s = references();
    let before = Arc::clone(&s.doc().unwrap().font);
    let out = run(&mut s, "font.axes.remove", json!({"axis": "wdth"}));
    assert_eq!(curves(&s, false), pairs(&[("wght", 10.0)]));
    assert_eq!(curves(&s, true), pairs(&[("wght", 10.0)]));
    assert_eq!(component_locations(&s), [Some(BTreeMap::from([("wght".to_string(), 500.0)])), None]);
    assert_eq!(instance_tags(&s, "Elidable STAT Axis Value Name"), ["wght"]);
    assert!(instance_tags(&s, "Style Name as STAT entry").is_empty());
    assert_eq!(
        mappings(&s),
        [[pairs(&[("wght", 700.0)]), pairs(&[("wght", 650.0)])]],
        "the mapping at the default width stays; the one at 75 and the one that moved only the width go"
    );
    assert_eq!(ignored_axes(&s), ["wght"]);
    assert_eq!(rule_sets(&s), [vec![range(Some(600.0), None)]], "the set about the width alone goes");
    let w = warnings(&out);
    assert!(w.iter().any(|w| w.starts_with("2 cross-axis mappings")), "{w:?}");
    assert!(w.iter().any(|w| w.contains("feature `kern`")), "{w:?}");

    run(&mut s, "font.axes.remove", json!({"axis": "wght"}));
    let data = &font(&s).info.user_data;
    assert!(data.get(fc_keys::CROSS_AXIS_MAPPINGS).is_none() && data.get(fc_keys::AUDIT).is_none(), "emptied data is removed");
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(font(&s), &*before, "one undo step each");
}

/// Cross-axis mappings name axes by tag: they follow a new tag, and lose a removed axis. A mapping away
/// from the default on that axis goes with it.
#[test]
fn cross_axis_mappings_follow_a_new_tag_and_lose_a_removed_axis() {
    use glyphcraft_engine::cmd::cross_axis::mappings;
    let mut s = two_axes();
    run(
        &mut s,
        "font.setCrossAxisMappings",
        json!({"mappings": [
            {"input": {"wght": 700, "wdth": 100}, "output": {"wght": 650}, "description": "at the default width"},
            {"input": {"wght": 700, "wdth": 75}, "output": {"wght": 680}, "description": "narrow"},
            {"input": {"wght": 550}, "output": {"wdth": 90}},
        ]}),
    );
    run(&mut s, "font.axes.set", json!({"axis": "wdth", "tag": "WIDE"}));
    assert_eq!(
        mappings(font(&s)).to_json()["mappings"],
        json!([
            {"description": "at the default width", "input": {"wght": 700.0, "WIDE": 100.0}, "output": {"wght": 650.0}},
            {"description": "narrow", "input": {"wght": 700.0, "WIDE": 75.0}, "output": {"wght": 680.0}},
            {"input": {"wght": 550.0}, "output": {"WIDE": 90.0}},
        ])
    );
    run(&mut s, "font.axes.remove", json!({"axis": "WIDE"}));
    // An axis that takes the tag later does not bring the old entries back.
    run(&mut s, "font.axes.add", json!({"name": "Wide", "tag": "WIDE"}));
    let left = json!([{"description": "at the default width", "input": {"wght": 700.0}, "output": {"wght": 650.0}}]);
    assert_eq!(mappings(font(&s)).to_json()["mappings"], left);
    run(&mut s, "font.axes.remove", json!({"axis": "wght"}));
    assert!(font(&s).info.user_data.get(glyphcraft_model::fc_keys::CROSS_AXIS_MAPPINGS).is_none(), "no mapping is left");
}
