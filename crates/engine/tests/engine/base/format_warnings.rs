//! `cmd::format_warnings` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine::Session;
use glyphcraft_engine_base::cmd::format_warnings::*;
use glyphcraft_model::Family;
use glyphcraft_model::Font;
use glyphcraft_model::GlyphTable;
use glyphcraft_model::PerAxis;
use glyphcraft_model::Shape;
use glyphcraft_model::SourceFormat;
use glyphcraft_model::plist::{Str, Value as Plist};
use std::sync::Arc;

/// Puts the key `key` of another format on an anchor of `glyph`, where a UFO has no place for it.
fn add_key(font: &mut Font, glyph: &str, key: &str) {
    let mut g = font.glyph_mut(glyph).unwrap();
    let l = g.layer_mut("m01").unwrap();
    if l.anchors.is_empty() {
        l.anchors.push(glyphcraft_model::Anchor::new("top", 250.0, 700.0));
    }
    l.anchors[0].extra.push(Family::Glyphs, key, Plist::String(Str::new("=H")));
}

/// A key read from another format that a UFO has no place for is named once: when the edit
/// adds it, not again after.
#[test]
fn a_new_loss_is_named_once() {
    let mut before = Font::new("Losses");
    before.source.format = SourceFormat::Ufo;
    let mut after = before.clone();
    add_key(&mut after, "A", "one");
    let w = new_losses(&before, &after);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].starts_with("the next save as ufo leaves out keys read from that format"), "{w:?}");
    assert!(new_losses(&after, &after).is_empty());
}

/// A UFO font with 2,000 glyphs more than the default ones, each with a key a UFO has no
/// place for; `I` uses `A` as a component.
fn large() -> Font {
    let mut font = Font::new("Large");
    font.source.format = SourceFormat::Ufo;
    for i in 0..2000 {
        let name = format!("g{i:04}");
        font.add_glyph(&name, Vec::new(), 500.0).unwrap();
        add_key(&mut font, &name, "one");
    }
    font.glyph_mut("I").unwrap().layer_mut("m01").unwrap().shapes.push(Shape::Component(glyphcraft_model::Component::new("A", 0.0, 0.0)));
    font
}

fn names(font: &Font) -> Vec<String> {
    font.glyphs.iter().map(|g| g.name.clone()).collect()
}

/// In a 2,000-glyph UFO, an edit of one glyph is compared on that glyph alone, plus the
/// glyphs a component ties to it; a new loss is worded as the whole-font comparison words it.
#[test]
fn an_edit_in_a_large_ufo_compares_only_the_glyphs_it_touches() {
    let before = large();
    let mut moved = before.clone();
    moved.glyph_mut("g0500").unwrap().layer_mut("m01").unwrap().width = 520.0;
    let (old, new) = scoped(&before, &moved).unwrap();
    assert_eq!((names(&old), names(&new)), (vec!["g0500".to_string()], vec!["g0500".to_string()]));
    assert!(edit_warnings(&before, &moved).is_empty());

    let mut base = before.clone();
    base.glyph_mut("A").unwrap().layer_mut("m01").unwrap().width = 620.0;
    let (_, new) = scoped(&before, &base).unwrap();
    assert_eq!(names(&new), ["A", "I"], "the glyph using the edited one is compared too");

    let mut lossy = before.clone();
    add_key(&mut lossy, "g0500", "two");
    let w = edit_warnings(&before, &lossy);
    let mut whole = new_features(&before, &lossy);
    whole.extend(new_losses(&before, &lossy));
    assert_eq!(w, whole);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].ends_with("(1 more)"), "{w:?}");
}

/// [`large`] as a designspace of two masters, the second a layer of the first one's UFO, whose
/// vertical kerning no file holds. `g0001` and `g0002` have notes XML has no place for.
fn designspace() -> Font {
    let mut font = large();
    font.source.format = SourceFormat::Designspace;
    let mut second = glyphcraft_model::Master { id: "m02".into(), name: "Middle".into(), ..Default::default() };
    second.extra.insert(Family::Designspace, "layer", Plist::String(Str::new("middle")));
    Arc::make_mut(&mut font.masters).push(second);
    for name in ["g0001", "g0002"] {
        font.glyph_mut(name).unwrap().info.note = "a\u{1}b".into();
    }
    font
}

/// Runs `id` in `s` and returns the warnings of the reply, the ones comparing the whole fonts
/// gives, and how many whole loss reports the command built.
fn run(s: &mut glyphcraft_engine::Session, id: &str, params: &Value) -> (Vec<String>, Vec<String>, usize) {
    let before = s.active().unwrap().font.clone();
    let built = || glyphcraft_engine_base::io::WHOLE_REPORTS.with(std::cell::Cell::get);
    let start = built();
    let reply = s.execute(id, params).unwrap_or_else(|e| panic!("{id} {params}: {e}"));
    let count = built() - start;
    let after = s.active().unwrap().font.clone();
    let mut whole = new_features(&before, &after);
    whole.extend(new_losses(&before, &after));
    let got = reply.get("warnings").and_then(Value::as_array).cloned().unwrap_or_default();
    (got.iter().filter_map(Value::as_str).map(str::to_string).collect(), whole, count)
}

/// Every edit warns as comparing the whole fonts does, and one that changes nothing the reports
/// read builds no whole report.
#[test]
fn edits_warn_as_the_whole_comparison_does_and_build_it_only_for_a_difference() {
    use serde_json::json;
    let note = |glyph: &str, note: &str| ("glyph.setNote", json!({"glyphs": [glyph], "note": note}));
    let kern = |master: &str, direction: &str| {
        ("kerning.setPair", json!({"left": "A", "right": "I", "value": -30, "master": master, "direction": direction}))
    };
    let step = |(id, params): (&str, Value)| json!({"command": id, "params": params});
    let batch = |steps: Vec<Value>| ("command.batch", json!({"label": "Several", "steps": steps}));
    let many: Vec<String> = (600..600 + MAX_SCOPED + 1).map(|i| format!("g{i:04}")).collect();
    // The edit, a part of its warning (`None`: no warning), and whether the reports differ.
    let edits = [
        (("spacing.setWidth", json!({"glyphs": ["g0500"], "value": 520})), None, false),
        (("spacing.setWidth", json!({"glyphs": ["A"], "value": 610})), None, false),
        (kern("m01", "ltr"), None, false),
        (kern("m01", "vertical"), None, false),
        (kern("m02", "vertical"), Some("masters that are layers of another UFO (1)"), true),
        (note("g0500", "plain"), None, false),
        (note("g0500", "a\u{1}b"), Some("control characters in notes, which XML has no place for (3)"), true),
        // One of three is repaired: the line with the new count is new.
        (note("g0500", ""), Some("control characters in notes, which XML has no place for (2)"), true),
        (("spacing.setWidth", json!({"glyphs": many, "value": 530})), None, false),
        (batch(vec![step(note("g0001", "")), step(note("g0002", ""))]), None, true),
        (batch(vec![step(note("g0003", "plain")), step(kern("m01", "rtl"))]), None, false),
        (batch(vec![step(note("g0003", "\u{1}")), step(kern("m02", "rtl"))]), Some("control characters in notes"), true),
    ];
    let mut s = glyphcraft_engine::Session::new();
    s.add_document(designspace(), None).unwrap();
    for ((id, params), part, differs) in &edits {
        let (got, whole, built) = run(&mut s, id, params);
        assert_eq!(got, whole, "{id} {params}");
        assert_eq!(part.is_some(), !got.is_empty(), "{id} {params}: {got:?}");
        assert!(part.is_none_or(|part| got.iter().any(|w| w.contains(part))), "{id} {params}: {got:?}");
        assert_eq!(built, if *differs { 2 } else { 0 }, "whole reports built for {id} {params}");
    }
    for id in ["edit.undo", "edit.undo", "edit.redo", "edit.redo"] {
        let (got, _, built) = run(&mut s, id, &json!({}));
        assert_eq!((got, built), (Vec::new(), 0), "{id} puts back what was there");
    }
    // A batch that fails changes nothing, and the edit it held warns when it is made after all.
    let font = s.active().unwrap().font.clone();
    let (id, params) = batch(vec![step(note("g0700", "\u{1}")), step(note("missing", ""))]);
    assert!(s.execute(id, &params).is_err());
    assert!(Arc::ptr_eq(&font, &s.active().unwrap().font));
    let (id, params) = note("g0700", "\u{1}");
    let (got, whole, _) = run(&mut s, id, &params);
    assert_eq!(got, whole);
    assert_eq!(got.len(), 1, "{got:?}");
}

/// Checks that the edit from `before` to `after` warns as comparing the whole fonts does, of `part`.
fn warns_of(before: &Font, after: &Font, part: &str) {
    let mut whole = new_features(before, after);
    whole.extend(new_losses(before, after));
    assert!(whole.iter().any(|w| w.contains(part)), "{whole:?}");
    assert_eq!(edit_warnings(before, after), whole);
}

/// A glyph order of its own that a source loses is one of all glyphs: a glyph that only moves while
/// another one goes is no changed glyph.
#[test]
fn a_glyph_order_lost_while_the_glyph_count_changes_is_named() {
    let mut before = large();
    before.source.format = SourceFormat::Designspace;
    Arc::make_mut(&mut before.masters).push(glyphcraft_model::Master { id: "m02".into(), name: "Bold".into(), ..Default::default() });
    let mut order = names(&before);
    for m in Arc::make_mut(&mut before.masters) {
        let items = order.iter().map(|n| Plist::String(Str::new(n))).collect();
        let mut lib = glyphcraft_model::plist::Dict::new();
        lib.insert("public.glyphOrder", Plist::Array(glyphcraft_model::plist::Array { items, ..Default::default() }));
        m.extra.insert(Family::Ufo, "metainfo.plist", Plist::Dict(Default::default()));
        m.extra.insert(Family::Ufo, "lib.plist", Plist::Dict(lib));
        // The second source has an order of its own.
        order.swap(700, 701);
    }
    let mut after = before.clone();
    let mut glyphs = before.glyphs.as_arcs().to_vec();
    let moved = glyphs.remove(500);
    glyphs.insert(0, moved);
    glyphs.remove(100);
    after.glyphs = GlyphTable::from_glyphs(glyphs);
    warns_of(&before, &after, "glyph order of a master");
}

/// A glyph with the name a bracket glyph needs undoes the alternate layers of the whole font, so their
/// losses come back when it goes.
#[test]
fn alternate_layers_lost_when_a_bracket_glyphs_name_becomes_free_are_named() {
    let mut after = large();
    after.source.format = SourceFormat::Designspace;
    let range = glyphcraft_model::AxisRange { minimum: 400.0, default: 400.0, maximum: 700.0 };
    after.axes = vec![glyphcraft_model::Axis { name: "Weight".into(), tag: "wght".into(), range: Some(range), ..Default::default() }].into();
    Arc::make_mut(&mut after.masters)[0].location = PerAxis::as_read(vec![400.0]);
    let bold = glyphcraft_model::Master { id: "m02".into(), name: "Bold".into(), location: PerAxis::as_read(vec![700.0]), ..Default::default() };
    Arc::make_mut(&mut after.masters).push(bold);
    let mut alternate = glyphcraft_model::Layer::new("m01", 500.0);
    alternate.id = "alternate".into();
    alternate.info.name = Some("Regular [500]".into());
    alternate.info.attrs.axis_rules = PerAxis::as_read(vec![glyphcraft_model::AxisRule { min: Some(500.0), max: None }]);
    let mut g = after.glyph_mut("g0500").unwrap();
    g.export = false;
    g.layers.push(alternate);
    drop(g);
    let mut before = after.clone();
    before.add_glyph("g0500.BRACKET.varAlt01", Vec::new(), 500.0).unwrap();
    warns_of(&before, &after, "alternate layers of glyphs that are not exported");
}

/// An edit is compared on what uses the edited glyph, at any depth, and what those use, not on the
/// other glyphs that use the same parts.
#[test]
fn glyphs_that_only_share_a_part_with_the_edited_one_are_left_out() {
    let mut before = large();
    for (glyph, parts) in [("g0001", ["A", "g0009"]), ("g0002", ["g0001", "g0008"]), ("g0003", ["g0009", "g0007"])] {
        let shapes = parts.map(|part| Shape::Component(glyphcraft_model::Component::new(part, 0.0, 0.0)));
        before.glyph_mut(glyph).unwrap().layer_mut("m01").unwrap().shapes.extend(shapes);
    }
    let mut after = before.clone();
    after.glyph_mut("A").unwrap().layer_mut("m01").unwrap().width = 620.0;
    let (old, new) = scoped(&before, &after).unwrap();
    assert_eq!(names(&new), ["A", "I", "g0001", "g0002", "g0008", "g0009"]);
    assert_eq!(names(&old), names(&new));
}

/// An edit of font-level data is compared on the whole fonts.
#[test]
fn a_font_level_edit_compares_the_whole_fonts() {
    let before = large();
    let mut after = before.clone();
    Arc::make_mut(&mut after.masters).push(glyphcraft_model::Master { id: "m02".into(), name: "Bold".into(), ..Default::default() });
    assert!(scoped(&before, &after).is_none());
}
