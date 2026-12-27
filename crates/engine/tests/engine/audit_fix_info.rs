//! The Font Info fixes of the audit (M12.63): each command clears, in the source, the check that
//! calls for it, as one undo step. Fixtures are built in code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_model::plist::{Array, Number, Str, Value as Plist};
use glyphcraft_model::{Axis, Instance, PerAxis};
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn int(n: i64) -> Plist {
    Plist::Number(Number::int(n))
}

fn ints(v: &[i64]) -> Plist {
    Plist::Array(Array { items: v.iter().map(|n| int(*n)).collect(), ..Default::default() })
}

/// How many results `check` gives when `audit.run` runs it alone with `extra` parameters.
fn found(s: &mut Session, check: &str, extra: Value) -> usize {
    let mut p = json!({"checks": [check]});
    if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) {
        o.extend(e.clone());
    }
    let r = run(s, "audit.run", p);
    r["results"].as_array().unwrap().iter().filter(|x| x["check"] == check).count()
}

/// A document with one glyph reaching from -120 to 900.
fn document() -> Session {
    let mut s = Session::with_document();
    run(&mut s, "path.addPath", json!({"glyph": "A", "nodes": rect(60.0, -120.0, 560.0, 900.0)}));
    s
}

fn instance(name: &str) -> Instance {
    Instance { name: name.into(), ..Instance::default() }
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-audit-fix-info-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn font_info_sync_vertical_metrics_clears_the_three_metric_checks() {
    let mut s = document();
    s.edit("setup", |font| {
        let m = &mut Arc::make_mut(&mut font.masters)[0];
        m.params.set("winAscent", int(100));
        m.params.set("hheaLineGap", int(90));
        Arc::make_mut(&mut font.instances).push(instance("Regular"));
        Arc::make_mut(&mut font.instances)[0].params.set("typoAscender", int(950));
        Ok(())
    })
    .unwrap();
    let checks = ["check.metrics.hheaMatchesTypo", "check.metrics.winAscentDescent", "check.metrics.lineGaps"];
    for c in checks {
        assert!(found(&mut s, c, json!({})) > 0, "{c} fires before the fix");
    }
    let before = s.font().unwrap().clone();
    let dry = run(&mut s, "font.info.syncVerticalMetrics", json!({"dryRun": true}));
    assert!(!dry["changed"].as_array().unwrap().is_empty());
    assert!(s.font().unwrap().same_as(&before), "a dry run changes nothing");

    let r = run(&mut s, "font.info.syncVerticalMetrics", json!({}));
    assert_eq!(r["changed"], dry["changed"], "the dry run lists the same edits");
    let font = s.font().unwrap();
    let master = &font.masters[0].params;
    let get = |k: &str| master.get(k).and_then(|v| v.as_num()).map(|n| n.as_f64());
    // The default master compiles to hhea 1000 / -200 with a line gap of 90 on top.
    assert_eq!(get("typoAscender"), Some(1090.0));
    assert_eq!(get("hheaAscender"), Some(1090.0));
    assert_eq!((get("typoDescender"), get("hheaDescender")), (Some(-200.0), Some(-200.0)));
    assert_eq!((get("typoLineGap"), get("hheaLineGap")), (Some(0.0), Some(0.0)));
    assert_eq!((get("winAscent"), get("winDescent")), (Some(900.0), Some(120.0)));
    assert!(font.instances[0].params.get("typoAscender").is_none(), "the instance no longer overrides the master");
    assert!(font.info.params.get("Use Typo Metrics").is_some());
    for c in checks {
        assert_eq!(found(&mut s, c, json!({})), 0, "{c} passes after the fix");
    }
    run(&mut s, "edit.undo", json!({}));
    assert!(s.font().unwrap().same_as(&before), "one undo step takes the whole fix back");
    assert!(s.execute("font.info.syncVerticalMetrics", &json!({"masters": ["nope"]})).is_err());
}

/// The compiled file has whole units: a letter that goes to -120.4 is -120 there, and its last part would be cut off.
#[test]
fn font_info_sync_vertical_metrics_rounds_outward() {
    let mut s = document();
    s.edit("a part of a unit", |font| {
        Arc::make_mut(&mut font.instances).push(instance("Regular"));
        for layer in &mut font.glyph_mut("A")?.layers {
            for shape in &mut layer.shapes {
                if let glyphcraft_engine::model::Shape::Path(path) = shape {
                    path.nodes.iter_mut().for_each(|n| n.y += if n.y < 0.0 { -0.4 } else { 0.4 });
                }
            }
        }
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.info.syncVerticalMetrics", json!({}));
    let params = &s.font().unwrap().masters[0].params;
    let get = |k: &str| params.get(k).and_then(|v| v.as_num()).map(|n| n.as_f64());
    assert_eq!((get("winAscent"), get("winDescent")), (Some(901.0), Some(121.0)));
    assert_eq!(found(&mut s, "check.metrics.winAscentDescent", json!({})), 0);
}

/// A no-break space with a width of its own would be the next fault.
#[test]
fn a_space_that_is_added_has_the_width_of_the_other_one() {
    let mut s = document();
    s.edit("setup", |font| {
        Arc::make_mut(&mut font.instances).push(instance("Regular"));
        Ok(())
    })
    .unwrap();
    run(&mut s, "glyph.addGlyphs", json!({"text": "space"}));
    run(&mut s, "spacing.setWidth", json!({"glyphs": ["space"], "value": 231}));
    assert!(found(&mut s, "check.glyphset.whitespaceGlyphs", json!({})) > 0);
    run(&mut s, "audit.fix", json!({"checks": ["check.glyphset.whitespaceGlyphs"], "safeOnly": false}));
    for check in ["check.glyphset.whitespaceGlyphs", "check.metrics.whitespaceWidths"] {
        assert_eq!(found(&mut s, check, json!({})), 0, "{check}");
    }
    let font = s.font().unwrap();
    assert_eq!(font.glyphs.iter().find(|g| g.unicodes.contains(&0xA0)).unwrap().layers[0].width, 231.0);
}

#[test]
fn font_info_sync_version_writes_the_revision_into_the_version_string() {
    let mut s = document();
    s.edit("setup", |font| {
        (font.version_major, font.version_minor) = (1, 2);
        Arc::make_mut(&mut font.info).properties.set("versionString", "Version 0.5; build 7", false);
        Ok(())
    })
    .unwrap();
    assert!(found(&mut s, "check.names.versionString", json!({})) > 0);
    let r = run(&mut s, "font.info.syncVersion", json!({}));
    assert_eq!(r["changed"][0]["new"], "Version 1.002; build 7");
    assert_eq!(s.font().unwrap().info.properties.value("versionString"), Some("Version 1.002; build 7"));
    assert_eq!(found(&mut s, "check.names.versionString", json!({})), 0);
    let again = run(&mut s, "font.info.syncVersion", json!({}));
    assert!(again["changed"].as_array().unwrap().is_empty(), "a second run has nothing to do");
}

#[test]
fn font_instance_sync_style_linking_follows_the_recommended_scheme() {
    let mut s = document();
    s.edit("setup", |font| {
        let list = Arc::make_mut(&mut font.instances);
        for name in ["Regular", "Bold", "Italic", "Bold Italic", "Medium", "Medium Italic"] {
            list.push(instance(name));
        }
        list[0].is_bold = true;
        Ok(())
    })
    .unwrap();
    run(&mut s, "font.instance.syncStyleLinking", json!({}));
    let font = s.font().unwrap();
    let got: Vec<(&str, bool, bool, Option<&str>)> =
        font.instances.iter().map(|i| (i.name.as_str(), i.is_bold, i.is_italic, i.link_style.as_deref())).collect();
    assert_eq!(
        got,
        [
            ("Regular", false, false, None),
            ("Bold", true, false, Some("Regular")),
            ("Italic", false, true, Some("Regular")),
            ("Bold Italic", true, true, Some("Regular")),
            ("Medium", false, false, None),
            ("Medium Italic", false, true, Some("Medium")),
        ]
    );
    for c in ["check.names.subfamilyMatchesStyleBits", "check.tables.fsSelection"] {
        assert_eq!(found(&mut s, c, json!({})), 0, "{c}");
    }
}

#[test]
fn font_info_sync_family_values_makes_every_font_agree() {
    let mut s = document();
    s.edit("setup", |font| {
        let list = Arc::make_mut(&mut font.instances);
        list.push(instance("Regular"));
        let mut bold = instance("Bold");
        bold.params.set("underlinePosition", int(-150));
        bold.params.set("typoAscender", int(900));
        list.push(bold);
        Ok(())
    })
    .unwrap();
    let checks = ["check.family.underlineConsistency", "check.family.verticalMetrics"];
    for c in checks {
        assert!(found(&mut s, c, json!({})) > 0, "{c} fires before the fix");
    }
    assert!(s.execute("font.info.syncFamilyValues", &json!({"values": ["kerning"]})).is_err());
    run(&mut s, "font.info.syncFamilyValues", json!({}));
    let font = s.font().unwrap();
    assert!(font.instances.iter().all(|i| i.params.is_empty()), "the instances' own values are gone");
    assert_eq!(font.info.params.get("underlinePosition").and_then(|v| v.as_num()).map(|n| n.as_f64()), Some(-100.0));
    for c in checks {
        assert_eq!(found(&mut s, c, json!({})), 0, "{c} passes after the fix");
    }
}

#[test]
fn font_info_clean_names_removes_stray_white_space() {
    let mut s = document();
    s.edit("setup", |font| {
        font.family_name = "My  Family ".into();
        let info = Arc::make_mut(&mut font.info);
        info.properties.set("designers", "  Jane   Doe \n", true);
        info.properties.set("trademarks", "   ", true);
        Ok(())
    })
    .unwrap();
    assert!(found(&mut s, "check.names.whitespace", json!({})) > 0);
    run(&mut s, "font.info.cleanNames", json!({}));
    let font = s.font().unwrap();
    assert_eq!(font.family_name, "My Family");
    assert_eq!(font.info.properties.value("designers"), Some("Jane   Doe"), "only menu names lose inner spaces");
    assert!(font.info.properties.get("trademarks").is_none(), "an empty name is deleted");
    for c in ["check.names.whitespace", "check.names.emptyRecords", "check.names.lineBreaks"] {
        assert_eq!(found(&mut s, c, json!({"profile": "strict"})), 0, "{c}");
    }
}

#[test]
fn font_instance_clean_up_sorts_by_weight_and_drops_repeats() {
    let mut s = document();
    s.edit("setup", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![400.0]);
        let list = Arc::make_mut(&mut font.instances);
        for (name, w) in [("Bold", 700.0), ("Regular", 400.0), ("Light", 300.0), ("Regular", 400.0)] {
            list.push(Instance { location: PerAxis::as_read(vec![w]), ..instance(name) });
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.instance.cleanUp", json!({}));
    let names: Vec<&str> = s.font().unwrap().instances.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["Light", "Regular", "Bold"]);
    let fields: Vec<&str> = r["changed"].as_array().unwrap().iter().filter_map(|c| c["field"].as_str()).collect();
    assert_eq!(fields, ["removed", "order"]);
}

/// The fix goes by the order a new instance is put in: each width by itself, on an axis whose design values fall too.
#[test]
fn font_instance_clean_up_orders_the_weights_of_each_width_where_they_stand() {
    type Style<'a> = (&'a str, f64, f64, f64);
    let rising: [Style; 5] = [
        ("Bold", 700.0, 100.0, 700.0),
        ("Narrow Bold", 700.0, 75.0, 700.0),
        ("Regular", 400.0, 100.0, 400.0),
        ("Narrow", 400.0, 75.0, 400.0),
        ("Wide", 300.0, 125.0, 300.0),
    ];
    let in_turn: [Style; 4] =
        [("Regular", 400.0, 100.0, 400.0), ("Bold", 700.0, 100.0, 700.0), ("Narrow", 400.0, 75.0, 400.0), ("Narrow Bold", 700.0, 75.0, 700.0)];
    let falling: [Style; 3] = [("Bold", 100.0, 100.0, 700.0), ("Regular", 900.0, 100.0, 400.0), ("Medium", 500.0, 100.0, 500.0)];
    for (what, ends, styles, expected) in [
        ("two widths out of order", [300.0, 900.0], &rising[..], vec!["Regular", "Narrow", "Bold", "Narrow Bold", "Wide"]),
        ("one width after the other", [300.0, 900.0], &in_turn[..], vec!["Regular", "Bold", "Narrow", "Narrow Bold"]),
        ("a falling axis", [900.0, 100.0], &falling[..], vec!["Regular", "Medium", "Bold"]),
    ] {
        let mut s = document();
        s.edit("setup", |font| {
            let axis = |tag: &str| Axis { name: tag.into(), tag: tag.into(), ..Axis::default() };
            font.axes = vec![axis("wght"), axis("wdth")].into();
            let masters = Arc::make_mut(&mut font.masters);
            let mut second = masters[0].clone();
            second.id = "second".into();
            masters.push(second);
            for (master, at) in masters.iter_mut().zip(ends) {
                master.location = PerAxis::as_read(vec![at, 100.0]);
            }
            let class = |c: f64| Some(glyphcraft_engine::model::StyleClass::Number(c));
            let one = |(name, wght, wdth, number): &Style| Instance {
                location: PerAxis::as_read(vec![*wght, *wdth]),
                weight_class: class(*number),
                ..instance(name)
            };
            font.instances = Arc::new(styles.iter().map(one).collect());
            Ok(())
        })
        .unwrap();
        run(&mut s, "font.instance.cleanUp", json!({}));
        let names: Vec<&str> = s.font().unwrap().instances.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, expected, "{what}");
        let again = run(&mut s, "font.instance.cleanUp", json!({}));
        assert_eq!(again["changed"], json!([]), "{what}");
    }
}

#[test]
fn font_info_sort_zones_orders_each_pair_and_clears_the_cff_check() {
    let dir = scratch("zones");
    let mut s = document();
    s.edit("setup", |font| {
        Arc::make_mut(&mut font.masters)[0].params.set("postscriptBlueValues", ints(&[-15, 0, 715, 700]));
        Ok(())
    })
    .unwrap();
    let export = |s: &mut Session, name: &str| {
        let path = dir.join(name);
        run(s, "file.exportStatic", json!({"destination": path, "outlines": "cff", "timestamp": 0}));
        path
    };
    let before = export(&mut s, "before.otf");
    assert!(found(&mut s, "check.hinting.blueValuesOrder", json!({"target": before})) > 0);
    run(&mut s, "font.info.sortZones", json!({}));
    assert_eq!(s.font().unwrap().masters[0].params.get("postscriptBlueValues"), Some(&ints(&[-15, 0, 700, 715])));
    let after = export(&mut s, "after.otf");
    assert_eq!(found(&mut s, "check.hinting.blueValuesOrder", json!({"target": after})), 0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn font_info_clear_generated_fields_clears_the_source_check() {
    let mut s = document();
    s.edit("setup", |font| {
        let info = Arc::make_mut(&mut font.info);
        info.params.set("year", int(2026));
        info.properties.set("versionString", "Version 1.0", false);
        Arc::make_mut(&mut font.masters)[0].params.set("postscriptUniqueID", int(4_000_000));
        Ok(())
    })
    .unwrap();
    assert_eq!(found(&mut s, "check.sources.unnecessaryInfoFields", json!({})), 2);
    let r = run(&mut s, "font.info.clearGeneratedFields", json!({}));
    assert_eq!(r["changed"].as_array().unwrap().len(), 3);
    assert_eq!(found(&mut s, "check.sources.unnecessaryInfoFields", json!({})), 0);
}

#[test]
fn audit_fix_runs_a_font_info_fix_once_as_one_undo_step() {
    let mut s = document();
    s.edit("setup", |font| {
        let info = Arc::make_mut(&mut font.info);
        info.params.set("year", int(2026));
        info.properties.set("versionString", "Version 1.0", false);
        // One result for the font info, one for the master.
        Arc::make_mut(&mut font.masters)[0].params.set("postscriptUniqueID", int(4_000_000));
        Ok(())
    })
    .unwrap();
    let check = "check.sources.unnecessaryInfoFields";
    assert_eq!(found(&mut s, check, json!({})), 2);
    let font_json = |s: &Session| serde_json::to_value(s.font().unwrap()).unwrap();
    let before = font_json(&s);

    // The fix changes the design: safeOnly keeps it from running.
    let safe = run(&mut s, "audit.fix", json!({"checks": [check]}));
    assert_eq!(safe["applied"], json!([]));
    let skipped = safe["skipped"].as_array().unwrap();
    assert!(skipped.iter().any(|x| x["fix"] == "clearInfoFields" && x["reason"].as_str().unwrap().contains("safeOnly")), "{safe}");

    // A dry run lists the edits and changes nothing.
    let dry = run(&mut s, "audit.fix", json!({"checks": [check], "safeOnly": false, "dryRun": true}));
    assert_eq!(dry["planned"][0]["command"], "font.info.clearGeneratedFields", "{dry}");
    assert_eq!(dry["planned"][0]["changed"].as_array().unwrap().len(), 3);
    assert_eq!(font_json(&s), before);

    // Both results of the kept run make one call, as one undo step.
    let doc = run(&mut s, "audit.run", json!({"checks": [check]}));
    let ids: Vec<Value> = doc["results"].as_array().unwrap().iter().map(|r| r["id"].clone()).collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(doc["results"][0]["fix"]["available"], true);
    assert_eq!(doc["results"][0]["fix"]["via"], "font.info.clearGeneratedFields");
    let steps = s.doc().unwrap().history.undo.len();
    let r = run(&mut s, "audit.fix", json!({"results": ids, "safeOnly": false}));
    let applied = r["applied"].as_array().unwrap();
    assert_eq!(applied.len(), 1, "{r}");
    assert_eq!(applied[0]["fix"], "clearInfoFields");
    assert_eq!(s.doc().unwrap().history.undo.len(), steps + 1);
    assert!(r["remaining"]["results"].as_array().unwrap().iter().all(|x| x["check"] != check), "{r}");
    assert_eq!(found(&mut s, check, json!({})), 0);

    run(&mut s, "edit.undo", json!({}));
    assert_eq!(found(&mut s, check, json!({})), 2, "one undo restores every field");
}

#[test]
fn font_info_sync_version_rewrites_the_masters_version_strings() {
    let mut s = document();
    s.edit("setup", |font| {
        (font.version_major, font.version_minor) = (1, 2);
        Arc::make_mut(&mut font.masters)[0].properties.set("versionString", "Version 0.5", false);
        Ok(())
    })
    .unwrap();
    assert!(found(&mut s, "check.names.versionString", json!({})) > 0);
    let r = run(&mut s, "font.info.syncVersion", json!({}));
    assert_eq!((r["changed"][0]["scope"].clone(), r["changed"][0]["new"].clone()), (json!("master"), json!("Version 1.002")), "{r}");
    assert_eq!(found(&mut s, "check.names.versionString", json!({})), 0);
}

#[test]
fn font_instance_sync_style_linking_keeps_a_link_to_a_style_the_font_lacks() {
    let mut s = document();
    s.edit("setup", |font| {
        let list = Arc::make_mut(&mut font.instances);
        // An italic source: its upright is in another file. A bold linked by hand to a Book.
        list.push(Instance { link_style: Some("Regular".into()), ..instance("Italic") });
        list.push(Instance { is_bold: true, link_style: Some("Book".into()), ..instance("Bold") });
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.instance.syncStyleLinking", json!({}));
    let fields: Vec<&str> = r["changed"].as_array().unwrap().iter().filter_map(|c| c["field"].as_str()).collect();
    assert_eq!(fields, ["isItalic"], "{r}");
    let links: Vec<Option<&str>> = s.font().unwrap().instances.iter().map(|i| i.link_style.as_deref()).collect();
    assert_eq!(links, [Some("Regular"), Some("Book")]);
}

#[test]
fn font_info_clean_names_reaches_every_name_parameter_and_the_linked_style() {
    let mut s = document();
    s.edit("setup", |font| {
        let info = Arc::make_mut(&mut font.info);
        info.params.set("compatibleFullName", Plist::String(Str::new("My  Font ")));
        info.params.set("designer", Plist::String(Str::new("")));
        let list = Arc::make_mut(&mut font.instances);
        list.push(instance("Semi  Bold"));
        list.push(Instance { is_italic: true, link_style: Some("Semi  Bold".into()), ..instance("Semi Bold Italic") });
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.info.cleanNames", json!({}));
    let fields: Vec<&str> = r["changed"].as_array().unwrap().iter().filter_map(|c| c["field"].as_str()).collect();
    assert_eq!(fields, ["compatibleFullName", "designer", "name", "linkStyle"], "{r}");
    let font = s.font().unwrap();
    assert_eq!(font.info.params.get("compatibleFullName"), Some(&Plist::String(Str::new("My Font"))));
    assert!(font.info.params.get("designer").is_none(), "an empty value is deleted");
    assert_eq!(font.instances[0].name, "Semi Bold");
    assert_eq!(font.instances[1].link_style.as_deref(), Some("Semi Bold"), "the link still names the base style");
}

#[test]
fn font_instance_clean_up_sorts_instances_that_share_a_name() {
    let mut s = document();
    s.edit("setup", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        Arc::make_mut(&mut font.masters)[0].location = PerAxis::as_read(vec![400.0]);
        let list = Arc::make_mut(&mut font.instances);
        for w in [700.0, 400.0] {
            list.push(Instance { location: PerAxis::as_read(vec![w]), ..instance("Regular") });
        }
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "font.instance.cleanUp", json!({}));
    assert_eq!(r["changed"][0]["field"], "order", "{r}");
    let at: Vec<f64> = s.font().unwrap().instances.iter().map(|i| i.location.in_order(&s.font().unwrap().axes)[0]).collect();
    assert_eq!(at, [400.0, 700.0]);
}
