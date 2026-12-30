//! PostScript autohinting (M10.15): `autohint.ps.run`, `hint.ps.autohintGlyph` and the
//! `autohint` option of `file.exportStatic` for CFF outlines.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_model::PerAxis;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::openstep::parse_value;
use glyphcraft_engine::model::{
    Alignment, AlignmentZone, Axis, AxisRule, Component, Layer, Node, NodeKind, Param, Path, Shape, SourceFormat, Transform,
};
use serde_json::{Value, json};
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::ps::cs::CommandSink;
use skrifa::raw::types::{Fixed, Tag};
use skrifa::{FontRef, MetadataProvider as _};

/// `l`: a stem from x 100 to 180, 0 to 700 high, on master `m01`, which has zones at the
/// baseline and at 700 and standard stems of 80.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let n = |x, y| Node::new(x, y, NodeKind::Line);
        let stem = Shape::Path(Path::new(true, vec![n(100.0, 0.0), n(180.0, 0.0), n(180.0, 700.0), n(100.0, 700.0)]));
        font.glyph_mut("l")?.layer_mut("m01").unwrap().shapes = vec![stem];
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        // A new master has overshoots at its metrics, which are zones of their own.
        master.metric_values.values_mut().for_each(|v| v.over = 0.0);
        master.zones = vec![AlignmentZone { pos: 0.0, size: -10.0 }, AlignmentZone { pos: 700.0, size: 10.0 }];
        for key in ["postscriptStemSnapH", "postscriptStemSnapV"] {
            master.params.0.push(Param::new(key, parse_value("(80)").unwrap()));
        }
        Ok(())
    })
    .unwrap();
    s
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn hint_count(s: &Session, glyph: &str) -> usize {
    s.font().unwrap().glyph(glyph).unwrap().layer("m01").unwrap().info.hints.len()
}

#[derive(Default)]
struct Stems(Vec<(i32, i32)>);

impl CommandSink for Stems {
    fn move_to(&mut self, _: Fixed, _: Fixed) {}
    fn line_to(&mut self, _: Fixed, _: Fixed) {}
    fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed) {}
    fn close(&mut self) {}
    fn vstem(&mut self, x: Fixed, dx: Fixed) {
        self.0.push((x.to_i32(), dx.to_i32()));
    }
}

/// The vertical stems of `l` in a CFF export of the session's font.
fn exported_vstems(s: &mut Session, autohint: bool) -> Vec<(i32, i32)> {
    vstems_of(s, 'l', autohint)
}

/// The vertical stems of the glyph of `character` in a CFF export of the session's font.
fn vstems_of(s: &mut Session, character: char, autohint: bool) -> Vec<(i32, i32)> {
    let r = run(s, "file.exportStatic", json!({"outlines": "cff", "autohint": autohint, "timestamp": 0}));
    let bytes = base64::engine::general_purpose::STANDARD.decode(r["fonts"][0]["files"][0]["dataBase64"].as_str().unwrap()).unwrap();
    let font = FontRef::new(&bytes).unwrap();
    let gid = font.charmap().map(character).unwrap();
    let table = font.table_data(Tag::new(b"CFF ")).unwrap();
    let cff = CffFontRef::new_cff(table.as_bytes(), 0, None).unwrap();
    let subfont = cff.subfont(0, &[]).unwrap();
    let mut sink = Stems::default();
    cff.evaluate_charstring(&subfont, gid, &[], &mut sink).unwrap();
    sink.0
}

#[test]
fn export_static_autohints_cff_glyphs_without_manual_hints() {
    let mut s = session();
    assert_eq!(exported_vstems(&mut s, true), vec![(100, 180)]);
    assert!(exported_vstems(&mut s, false).is_empty());
}

/// An accented letter looks like its base: it takes the hand hints of its components where they stand, with or without
/// autohinting, unless it has its own. A mirrored component gives none.
#[test]
fn a_composite_takes_the_hand_hints_of_its_components() {
    let mut s = session();
    run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": "l", "origin": 110, "size": 50}));
    s.edit("composites", |font| {
        for (name, scale) in [("m", 1.0), ("w", -1.0)] {
            let mut part = Component::new("l", 40.0, 0.0);
            part.transform = Transform::Decomposed { pos: (40.0, 0.0), scale: (scale, 1.0), angle: 0.0, slant: (0.0, 0.0) };
            part.info.alignment = Alignment::Disabled;
            font.glyph_mut(name)?.layer_mut("m01").unwrap().shapes = vec![Shape::Component(part)];
        }
        Ok(())
    })
    .unwrap();
    for autohint in [false, true] {
        assert_eq!(vstems_of(&mut s, 'm', autohint), vec![(150, 200)], "autohint {autohint}");
    }
    assert!(vstems_of(&mut s, 'w', false).is_empty());
    run(&mut s, "hint.ps.addVerticalHint", json!({"glyph": "m", "origin": 140, "size": 80}));
    assert_eq!(vstems_of(&mut s, 'm', false), vec![(140, 220)]);
}

#[test]
fn hint_ps_autohint_glyph_stores_the_stems_in_one_undo_step() {
    let mut s = session();
    let before = s.font().unwrap().clone();
    for bad in [json!({}), json!({"glyphs": ["nope"]}), json!({"glyphs": ["l"], "layer": "nope"})] {
        assert!(s.execute("hint.ps.autohintGlyph", &bad).is_err(), "{bad}");
    }
    assert_eq!(*s.font().unwrap(), before, "a refusal changes nothing");

    let r = run(&mut s, "hint.ps.autohintGlyph", json!({"glyphs": ["l"]}));
    assert_eq!((&r["hinted"][0]["glyph"], &r["hinted"][0]["vertical"]), (&json!("l"), &json!(1)), "{r}");
    let stored = hint_count(&s, "l");
    assert!(stored >= 1);
    // Stored hints are manual hints: the export writes them with autohinting off.
    assert_eq!(exported_vstems(&mut s, false), vec![(100, 180)]);
    // Linked to the nodes: moving the stem moves the hint.
    s.edit("move", |font| {
        let mut g = font.glyph_mut("l")?;
        let Shape::Path(p) = &mut g.layer_mut("m01").unwrap().shapes[0] else { panic!() };
        p.nodes.iter_mut().for_each(|n| n.x += 10.0);
        Ok(())
    })
    .unwrap();
    assert_eq!(exported_vstems(&mut s, false), vec![(110, 190)]);
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(hint_count(&s, "l"), 0, "one undo step");
}

#[test]
fn autohint_ps_run_leaves_hinted_layers_unless_hint_all() {
    let mut s = session();
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": ["l"]}));
    assert_eq!(r["hinted"].as_array().unwrap().len(), 1, "{r}");
    let after = s.font().unwrap().clone();
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": ["l"]}));
    assert_eq!((r["hinted"].as_array().unwrap().len(), &r["skipped"][0]["glyph"]), (0, &json!("l")));
    assert_eq!(*s.font().unwrap(), after);
    let r = run(&mut s, "autohint.ps.run", json!({"glyphs": ["l"], "hintAll": true, "flex": false}));
    assert_eq!(r["hinted"].as_array().unwrap().len(), 1);
    for bad in [json!({"masters": ["nope"]}), json!({"maxSegments": 0}), json!({"flex": 2})] {
        assert!(s.execute("autohint.ps.run", &bad).is_err(), "{bad}");
    }
}

/// `session()` with a weight axis (thin `m01` at 100, bold `m02` at 900, whose top zone is at 800)
/// and three more layers of `l`, each a stem 120 wide and 750 high: a brace layer at weight 500, a
/// bracket layer of `m01` and a backup layer of `m01`.
fn special_session() -> Session {
    let mut s = session();
    s.edit("special layers", |font| {
        font.axes.edit().push(Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() });
        let masters = Arc::make_mut(&mut font.masters);
        masters[0].location = PerAxis::as_read(vec![100.0]);
        let mut bold = masters[0].clone();
        bold.id = "m02".into();
        bold.name = "Bold".into();
        bold.location = PerAxis::as_read(vec![900.0]);
        bold.zones[1].pos = 800.0;
        masters.push(bold);
        let mut g = font.glyph_mut("l")?;
        let layer = |master: &str, id: &str, top: f64| {
            let mut l = Layer::new(master, 300.0);
            l.id = id.into();
            l.shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 220.0, top))];
            l
        };
        let mut brace = layer("m01", "brace", 750.0);
        brace.info.attrs.coordinates = PerAxis::as_read(vec![Some(500.0)]);
        let mut bracket = layer("m01", "bracket", 750.0);
        bracket.info.attrs.axis_rules = PerAxis::as_read(vec![AxisRule { min: Some(0.0), max: Some(300.0) }]);
        g.layers.push(layer("m02", "m02", 800.0));
        g.layers.push(brace);
        g.layers.push(bracket);
        g.layers.push(layer("m01", "backup", 750.0));
        Ok(())
    })
    .unwrap();
    s
}

/// Turns every layer of `l` clockwise and makes the font one read from a TrueType file.
fn as_opened_truetype(s: &mut Session) {
    s.edit("clockwise", |font| {
        for layer in &mut font.glyph_mut("l")?.layers {
            for shape in &mut layer.shapes {
                let Shape::Path(p) = shape else { panic!() };
                p.nodes.reverse();
            }
        }
        font.source.format = SourceFormat::Binary;
        Ok(())
    })
    .unwrap();
}

#[test]
fn autohint_ps_run_finds_the_stems_of_an_opened_truetype_font() {
    // Two masters hinted together, then a special layer hinted alone.
    let rows = |s: &mut Session| {
        let run = run(s, "autohint.ps.run", json!({"glyphs": ["l"]}))["hinted"].clone();
        (run, s.execute("hint.ps.autohintGlyph", &json!({"glyphs": ["l"], "layer": "brace"})).unwrap()["hinted"].clone())
    };
    let mut drawn = special_session();
    let expected = rows(&mut drawn);
    assert_eq!((&expected.0[0]["vertical"], &expected.1[0]["vertical"]), (&json!(1), &json!(1)), "{expected:?}");

    let mut opened = special_session();
    as_opened_truetype(&mut opened);
    let shapes = |s: &Session| s.font().unwrap().glyph("l").unwrap().layers.iter().map(|l| l.shapes.clone()).collect::<Vec<_>>();
    let before = shapes(&opened);
    assert_eq!(rows(&mut opened), expected, "the stems the counter-clockwise outline has");
    assert_eq!(shapes(&opened), before, "the outlines keep their direction");
}

fn layer_hints(s: &Session, id: &str) -> usize {
    s.font().unwrap().glyph("l").unwrap().layers.iter().find(|l| l.id == id).unwrap().info.hints.len()
}

#[test]
fn hint_ps_autohint_glyph_hints_a_special_layer_with_the_zones_of_its_place() {
    let mut s = special_session();
    let before = s.font().unwrap().clone();
    assert!(s.execute("hint.ps.autohintGlyph", &json!({"glyphs": ["l"], "layer": "nope"})).is_err());
    assert_eq!(*s.font().unwrap(), before, "a refusal changes nothing");

    // The brace layer's top edge at 750 lies in the top zone halfway between the masters' (700
    // and 800), so it is hinted with a top ghost; the bracket layer, hinted with its master's
    // zones alone, has none.
    let brace = run(&mut s, "hint.ps.autohintGlyph", json!({"glyphs": ["l"], "layer": "brace"}));
    assert_eq!((&brace["hinted"][0]["layer"], &brace["hinted"][0]["master"]), (&json!("brace"), &json!("m01")), "{brace}");
    let bracket = run(&mut s, "hint.ps.autohintGlyph", json!({"glyphs": ["l"], "layer": "bracket"}));
    let horizontal = |r: &Value| r["hinted"][0]["horizontal"].as_u64().unwrap();
    assert_eq!(horizontal(&brace), horizontal(&bracket) + 1, "{brace} {bracket}");
    assert_eq!(brace["hinted"][0]["vertical"], json!(1));
    // A kept version refuses.
    assert!(s.execute("hint.ps.autohintGlyph", &json!({"glyphs": ["l"], "layer": "backup"})).is_err());
    assert_eq!(layer_hints(&s, "backup"), 0);

    for id in ["brace", "bracket"] {
        assert!(layer_hints(&s, id) >= 1, "{id}");
    }
    for id in ["m01", "m02"] {
        assert_eq!(layer_hints(&s, id), 0, "the master layer {id} is unchanged");
    }
    // One undo step each.
    for id in ["bracket", "brace"] {
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(layer_hints(&s, id), 0, "{id}");
    }
}
