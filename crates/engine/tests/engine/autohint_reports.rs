//! The autohinter's read-only reports (M10.13): `autohint.ps.reportStems`,
//! `autohint.ps.reportZones` and `autohint.ps.listFdDicts`.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{Str, Value as Plist};
use glyphcraft_engine::model::{Glyph, Layer, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

/// `l`: a stem 80 units wide from 0 to 700; `a.sc` and `b.sc` (added): the same, for override
/// sets; `open` (added): an open path only (nothing to analyse).
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let stem = |closed: bool| Shape::Path(Path::new(closed, vec![n(100.0, 0.0), n(180.0, 0.0), n(180.0, 700.0), n(100.0, 700.0)]));
        font.glyph_mut("l")?.layer_mut("m01").unwrap().shapes.push(stem(true));
        for (name, closed) in [("a.sc", true), ("b.sc", true), ("open", false)] {
            let mut g = Glyph::new(name);
            let mut layer = Layer::new("m01", 300.0);
            layer.shapes.push(stem(closed));
            g.layers.push(layer);
            font.glyphs.push(g);
        }
        Ok(())
    })
    .unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn row<'a>(rows: &'a Value, key: &str, value: f64) -> Option<&'a Value> {
    rows.as_array()?.iter().find(|r| r[key].as_f64() == Some(value))
}

#[test]
fn autohint_ps_report_stems_finds_the_stem_width_without_hinting() {
    let mut s = session();
    let before = s.font().unwrap().clone();
    let r = run(&mut s, "autohint.ps.reportStems", json!({"glyphs": ["l", "open"]}));
    assert_eq!(r["master"], "m01");
    let v = row(&r["vertical"], "width", 80.0).unwrap_or_else(|| panic!("{r}"));
    assert_eq!((&v["count"], &v["glyphs"]), (&json!(1), &json!(["l"])));
    assert!(r["text"].as_str().unwrap().contains("Vertical Stem List"));
    assert_eq!(*s.font().unwrap(), before, "a report changes nothing");

    let r = run(&mut s, "autohint.ps.reportStems", json!({"glyphs": ["l"], "excludeGlyphs": ["l"]}));
    assert_eq!((&r["horizontal"], &r["vertical"]), (&json!([]), &json!([])));
    for bad in [json!({"master": "nope"}), json!({"glyphs": ["nope"]}), json!({"includeCurved": 3})] {
        assert!(s.execute("autohint.ps.reportStems", &bad).is_err(), "{bad}");
    }
}

#[test]
fn autohint_ps_report_zones_lists_the_glyph_extent() {
    let mut s = session();
    let r = run(&mut s, "autohint.ps.reportZones", json!({"glyphs": ["l"]}));
    let top = row(&r["top"], "height", 700.0).unwrap_or_else(|| panic!("{r}"));
    assert!(top["glyphs"].as_array().unwrap().contains(&json!("l")));
    assert!(row(&r["bottom"], "height", 0.0).is_some(), "{r}");
}

#[test]
fn the_reports_measure_overlapping_glyphs_without_their_overlaps_on_request() {
    let mut s = session();
    // `n`: strokes from 100 to 180 and 140 to 220, one stem of 120 once merged. `t`: a bar whose
    // lower edge, at 300, lies inside a box from 0 to 400, and whose top is at 350.
    s.edit("overlap", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| Shape::Path(Path::new(true, vec![n(x0, y0), n(x1, y0), n(x1, y1), n(x0, y1)]));
        font.glyph_mut("n")?.layer_mut("m01").unwrap().shapes = vec![rect(100.0, 0.0, 180.0, 700.0), rect(140.0, 0.0, 220.0, 700.0)];
        font.glyph_mut("t")?.layer_mut("m01").unwrap().shapes = vec![rect(0.0, 0.0, 400.0, 400.0), rect(100.0, 300.0, 300.0, 350.0)];
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().clone();
    let stems = |s: &mut Session, options: Value| {
        let mut p = json!({"glyphs": ["n", "l"]});
        p.as_object_mut().unwrap().extend(options.as_object().unwrap().clone());
        let r = run(s, "autohint.ps.reportStems", p);
        assert_eq!(r["warnings"], json!([]), "{r}");
        r["vertical"].clone()
    };
    let as_drawn = stems(&mut s, json!({}));
    let merged = json!([{"width": 120.0, "count": 1, "glyphs": ["n"]}, {"width": 80.0, "count": 1, "glyphs": ["l"]}]);
    for options in [json!({"overlap": "all"}), json!({"overlapGlyphs": ["n"]}), json!({"overlap": "all", "looseOverlapMapping": true})] {
        assert_eq!(stems(&mut s, options.clone()), merged, "{options}");
    }
    // A report measures one master, so by default, as with "none", no overlap is removed.
    assert_ne!(as_drawn, merged);
    for options in [json!({"overlap": "auto"}), json!({"overlap": "none", "overlapGlyphs": ["n"]}), json!({"looseOverlapMapping": true})] {
        assert_eq!(stems(&mut s, options.clone()), as_drawn, "{options}");
    }

    // The bar inside the box has no edge of its own once the two are merged.
    let r = run(&mut s, "autohint.ps.reportZones", json!({"glyphs": ["t"]}));
    assert!(row(&r["top"], "height", 350.0).is_some(), "{r}");
    let r = run(&mut s, "autohint.ps.reportZones", json!({"glyphs": ["t"], "overlap": "all"}));
    assert!(row(&r["top"], "height", 350.0).is_none() && row(&r["top"], "height", 400.0).is_some(), "{r}");

    for id in ["autohint.ps.reportStems", "autohint.ps.reportZones"] {
        for bad in [json!({"overlap": "some"}), json!({"overlapGlyphs": 3}), json!({"looseOverlapMapping": 1})] {
            assert!(s.execute(id, &bad).is_err(), "{id} {bad}");
        }
    }
    assert_eq!(*s.font().unwrap(), before, "a report changes nothing");
}

#[test]
fn a_gasp_parameter_that_cannot_be_read_does_not_stop_the_reports() {
    let mut s = session();
    s.edit("gasp", |font| {
        Arc::make_mut(&mut font.info).params.set("gasp Table", Plist::String(Str::from("not a table".to_string())));
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "autohint.ps.reportZones", json!({"glyphs": ["l"]}));
    assert!(row(&r["top"], "height", 700.0).is_some(), "{r}");
    run(&mut s, "autohint.ps.reportStems", json!({"glyphs": ["l"]}));
    run(&mut s, "autohint.ps.listFdDicts", json!({}));
}

#[test]
fn autohint_ps_list_fd_dicts_assigns_glyphs_to_override_sets() {
    let mut s = session();
    let r = run(&mut s, "autohint.ps.listFdDicts", json!({}));
    let dicts = r["dicts"].as_array().unwrap();
    assert_eq!(dicts.len(), 1, "without override sets there is the font's set only");
    assert!(dicts[0]["glyphs"].as_array().unwrap().contains(&json!("a.sc")));

    let text = "begin FDDict SC\n BaselineYCoord 0\n BaselineOvershoot -10\n CapHeight 600\n CapOvershoot 10\n DominantH [60]\n DominantV [70]\nend FDDict SC\nbegin GlyphSet SC\n \\.sc$\nend GlyphSet SC\n";
    let r = run(&mut s, "autohint.ps.listFdDicts", json!({"fontinfo": text}));
    let dicts = r["dicts"].as_array().unwrap();
    assert_eq!(dicts.len(), 2);
    assert_eq!(dicts[0]["name"], "No Alignment Zones");
    assert!(!dicts[0]["glyphs"].as_array().unwrap().contains(&json!("a.sc")));
    assert_eq!(dicts[1]["name"], "SC");
    assert_eq!(dicts[1]["glyphs"], json!(["a.sc", "b.sc"]));
    assert_eq!(dicts[1]["glyphCount"], 2);
    assert_eq!(dicts[1]["blueValues"], json!([[-10.0, 0.0], [600.0, 610.0]]));
    assert_eq!((&dicts[1]["dominantH"], &dicts[1]["dominantV"]), (&json!([60.0]), &json!([70.0])));
    assert!(r.get("final").is_none());

    let err = s.execute("autohint.ps.listFdDicts", &json!({"fontinfo": "begin FDDict SC\n Colour 5\nend FDDict SC\n"})).unwrap_err();
    assert!(err.to_string().contains("line 2"), "{err}");
}

/// With `allInstances` every exporting static instance follows the masters, with the zones and stems it
/// interpolates to.
#[test]
fn autohint_ps_list_fd_dicts_lists_the_instances_between_masters() {
    use glyphcraft_engine::model::{AlignmentZone, Axis, Instance, StemDef};
    let mut s = session();
    s.edit("masters", |font| {
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        font.stems = vec![StemDef { name: "v".into(), horizontal: false, ..StemDef::default() }].into();
        let mut light = font.default_master()?.clone();
        light.location = PerAxis::as_read(vec![100.0]);
        // The only zones: a new master's metrics have overshoots, which would overlap these.
        light.metric_values.values_mut().for_each(|v| v.over = 0.0);
        light.zones = vec![AlignmentZone { pos: 700.0, size: 10.0 }, AlignmentZone { pos: 0.0, size: -10.0 }];
        light.stem_values = glyphcraft_model::Keyed::as_read(vec![40.0]);
        let mut bold = light.clone();
        bold.id = "m02".into();
        bold.location = PerAxis::as_read(vec![200.0]);
        bold.zones = vec![AlignmentZone { pos: 740.0, size: 20.0 }, AlignmentZone { pos: 0.0, size: -20.0 }];
        bold.stem_values = glyphcraft_model::Keyed::as_read(vec![120.0]);
        font.masters = Arc::new(vec![light, bold]);
        let at = |name: &str, wght: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![wght]), ..Instance::default() };
        let hidden = Instance { exports: false, ..at("Hidden", 125.0) };
        let variable = Instance { kind: Some("variable".into()), ..at("VF", 100.0) };
        font.instances = Arc::new(vec![hidden, at("Medium", 150.0), variable]);
        Ok(())
    })
    .unwrap();
    let before = s.font().unwrap().clone();
    let r = run(&mut s, "autohint.ps.listFdDicts", json!({"allInstances": true}));
    let dicts = r["dicts"].as_array().unwrap();
    let places: Vec<(&Value, &Value)> = dicts.iter().map(|d| (&d["master"], &d["instance"])).collect();
    assert_eq!(places, [(&json!("m01"), &Value::Null), (&json!("m02"), &Value::Null), (&Value::Null, &json!("Medium"))], "{r}");
    let medium = dicts.last().unwrap();
    assert_eq!((&medium["instanceIndex"], &medium["fontName"]), (&json!(1), &json!("Medium")));
    assert_eq!(medium["blueValues"], json!([[-15.0, 0.0], [720.0, 735.0]]));
    assert_eq!(medium["dominantV"], json!([80.0]));
    assert_eq!(medium["glyphs"], dicts.first().unwrap()["glyphs"]);
    assert_eq!(*s.font().unwrap(), before, "a report changes nothing");
    let r = run(&mut s, "autohint.ps.listFdDicts", json!({}));
    assert_eq!(r["dicts"].as_array().map(Vec::len), Some(1), "the default master alone");

    // An instance no master setup gives is named in a warning; the others are still listed.
    s.edit("bad", |font| {
        Arc::make_mut(&mut font.instances)
            .insert(0, Instance { name: "Nowhere".into(), location: PerAxis::as_read(vec![1e12]), ..Instance::default() });
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "autohint.ps.listFdDicts", json!({"allInstances": true}));
    assert!(r["dicts"].as_array().unwrap().iter().any(|d| d["instance"] == "Medium"), "{r}");
    assert!(r["dicts"].as_array().unwrap().iter().all(|d| d["instance"] != "Nowhere"), "{r}");
    assert!(r["warnings"].as_array().unwrap().iter().any(|w| w.as_str().unwrap().contains("Nowhere")), "{r}");
}

/// More standard stems than a CFF font keeps are cut to the first 12, and the reports say so.
#[test]
fn autohint_ps_list_fd_dicts_warns_when_the_stems_are_cut() {
    use glyphcraft_engine::model::StemDef;
    let mut s = session();
    let r = run(&mut s, "autohint.ps.listFdDicts", json!({}));
    assert_eq!(r["warnings"], json!([]), "{r}");
    s.edit("stems", |font| {
        font.stems = (0..13).map(|i| StemDef { name: format!("v{i}"), horizontal: false, ..StemDef::default() }).collect();
        Arc::make_mut(&mut font.masters).first_mut().unwrap().stem_values =
            glyphcraft_model::Keyed::as_read((0..13).map(|i| 50.0 + f64::from(i)).collect());
        Ok(())
    })
    .unwrap();
    let r = run(&mut s, "autohint.ps.listFdDicts", json!({}));
    let warnings = r["warnings"].as_array().unwrap();
    assert!(warnings.len() == 1 && warnings.first().and_then(Value::as_str).unwrap().contains("13 vertical stems"), "{r}");
    let r = run(&mut s, "autohint.ps.reportStems", json!({"glyphs": ["l"]}));
    assert_eq!(r["warnings"].as_array().map(Vec::len), Some(1), "{r}");
}
