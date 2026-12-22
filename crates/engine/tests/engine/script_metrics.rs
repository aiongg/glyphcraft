//! Per-script metrics in the editor: the italic angle a glyph is measured at and the shoulder
//! height that takes the x-height line's place.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::plist::{Str, Value as Plist};
use glyphcraft_engine::model::{Node, NodeKind, Path, Shape, metric};
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// `A` (Latin), `B` (Cyrillic) and `C` (Arabic): the same rectangle from x 100 to 500, y 0 to
/// 600, in a 600-unit advance, with x-height 500. The font says `cyrillic: 9` and the master
/// `arabic: 430` for the shoulder height.
fn session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        font.set_metric_pos("m01", metric::X_HEIGHT, 500.0)?;
        std::sync::Arc::make_mut(&mut font.info).params.set("italicAngle", Plist::String(Str::new("cyrillic: 9")));
        std::sync::Arc::make_mut(&mut font.masters)[0].params.set("shoulderHeight", Plist::String(Str::new("arabic: 430")));
        for (name, script) in [("A", "latin"), ("B", "cyrillic"), ("C", "arabic")] {
            let mut g = font.glyph_mut(name)?;
            g.info.script = Some(script.into());
            let l = g.layer_mut("m01").unwrap();
            let n = |x, y| Node::new(x, y, NodeKind::Line);
            l.shapes.push(Shape::Path(Path::new(true, vec![n(100.0, 0.0), n(500.0, 0.0), n(500.0, 600.0), n(100.0, 600.0)])));
        }
        Ok(())
    })
    .unwrap();
    s
}

#[test]
fn a_scripts_italic_angle_changes_its_glyphs_sidebearings_only() {
    let s = session();
    let font = s.font().unwrap();
    let sides = |name: &str| {
        let layer = &font.glyph(name).unwrap().layers[0];
        let side = |field| glyphcraft_spacing::metric(font, layer, field).unwrap().unwrap();
        (side(glyphcraft_spacing::Field::Left), side(glyphcraft_spacing::Field::Right))
    };
    assert_eq!(sides("A"), (100.0, 100.0));
    // Slanted back around half the x-height, y 250.
    let tan = 9f64.to_radians().tan();
    let (left, right) = sides("B");
    assert!((left - (100.0 - 350.0 * tan)).abs() < 1e-6, "{left}");
    assert!((right - (100.0 - 250.0 * tan)).abs() < 1e-6, "{right}");
}

#[test]
fn queries_report_the_italic_angle_and_the_shoulder_line_of_the_glyphs_script() {
    let mut s = session();
    for (glyph, angle) in [("A", 0.0), ("B", 9.0)] {
        assert_eq!(run(&mut s, "guide.displayLines", json!({"glyph": glyph}))["italicAngle"].as_f64(), Some(angle));
        assert_eq!(run(&mut s, "measure.coordinates", json!({"glyph": glyph}))["italicAngle"].as_f64(), Some(angle));
    }
    let lines = |s: &mut Session, glyph: &str| run(s, "guide.displayLines", json!({"glyph": glyph}))["metrics"].as_array().unwrap().clone();
    let of = |lines: &[Value], kind: &str| lines.iter().filter(|l| l["kind"] == kind).map(|l| l["y"].as_f64().unwrap()).collect::<Vec<_>>();
    let arabic = lines(&mut s, "C");
    assert_eq!(of(&arabic, "shoulder height"), [430.0]);
    assert_eq!(of(&arabic, "x-height"), Vec::<f64>::new());
    let latin = lines(&mut s, "A");
    assert_eq!(of(&latin, "shoulder height"), Vec::<f64>::new());
    assert_eq!(of(&latin, "x-height"), [500.0]);
}
