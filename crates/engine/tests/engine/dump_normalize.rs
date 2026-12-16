//! The normalised dump (`font.dumpTables {normalize}`) compares equal for two builds of one font
//! that differ only in glyph order and in CFF subroutinization, kerning in GPOS included.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use glyphcraft_engine::Session;
use glyphcraft_engine::model::GlyphTable;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-dump-normalize-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn square(x: f64, y: f64, size: f64) -> Value {
    json!([{"x": x, "y": y}, {"x": x + size, "y": y}, {"x": x + size, "y": y + size}, {"x": x, "y": y + size}])
}

/// Outlines in A, B, O, V and two glyphs whose names are not standard Mac names (so a TrueType
/// `post` lists them in `extraNames`), with class and glyph kerning.
fn font() -> Session {
    let mut s = Session::with_document();
    for name in ["A.alt", "B.alt"] {
        run(&mut s, "glyph.newGlyph", json!({ "name": name }));
    }
    for (i, glyph) in ["A", "B", "O", "V", "A.alt", "B.alt"].into_iter().enumerate() {
        // The same large square everywhere gives the subroutinizer something to share.
        run(&mut s, "path.addPath", json!({ "glyph": glyph, "nodes": square(50.0, 0.0, 400.0), "closed": true }));
        run(&mut s, "path.addPath", json!({ "glyph": glyph, "nodes": square(100.0 + 20.0 * i as f64, 500.0, 50.0), "closed": true }));
    }
    run(&mut s, "kerning.setRightGroup", json!({ "glyphs": ["A", "A.alt"], "group": "A" }));
    run(&mut s, "kerning.setLeftGroup", json!({ "glyphs": ["O", "V"], "group": "V" }));
    run(&mut s, "kerning.setPair", json!({ "left": "@A", "right": "@V", "value": -80 }));
    run(&mut s, "kerning.setPair", json!({ "left": "B", "right": "O", "value": -20 }));
    s
}

/// Reverses the glyph order, `.notdef` staying first.
fn reverse_glyph_order(s: &mut Session) {
    s.edit("Reverse glyph order", |f| {
        let mut glyphs = f.glyphs.as_arcs().to_vec();
        glyphs.reverse();
        if let Some(i) = glyphs.iter().position(|g| g.name == ".notdef") {
            let notdef = glyphs.remove(i);
            glyphs.insert(0, notdef);
        }
        f.glyphs = GlyphTable::from_glyphs(glyphs);
        Ok(())
    })
    .unwrap();
}

fn build(s: &mut Session, out: &Path, format: &str, subroutinize: Option<bool>) -> Vec<u8> {
    let mut p = json!({ "formats": [format], "destination": out, "timestamp": 0 });
    if let Some(on) = subroutinize {
        p["subroutinize"] = json!(on);
    }
    run(s, "font.compile", p);
    std::fs::read(out).unwrap()
}

fn normalised(s: &mut Session, path: &Path) -> String {
    let r = run(s, "font.dumpTables", json!({ "font": path, "normalize": true }));
    r["text"].as_str().unwrap().to_string()
}

/// The first line where two texts differ, for a readable failure.
fn first_difference(a: &str, b: &str) -> Option<String> {
    let (mut la, mut lb) = (a.lines(), b.lines());
    for n in 1.. {
        match (la.next(), lb.next()) {
            (None, None) => return None,
            (x, y) if x == y => continue,
            (x, y) => return Some(format!("line {n}: {x:?} / {y:?}")),
        }
    }
    None
}

#[test]
fn glyph_order_and_subroutines_do_not_show_in_the_normalised_dump() {
    let dir = temp("order");
    let mut s = font();
    let builds = [("ttf", "ttf", None, None), ("otf", "otf", Some(true), Some(false)), ("cff2.otf", "otf-cff2", Some(true), Some(false))];
    let mut first = Vec::new();
    for (ext, format, sub, _) in builds {
        first.push(build(&mut s, &dir.join(format!("a.{ext}")), format, sub));
    }
    reverse_glyph_order(&mut s);
    for ((ext, format, _, sub), earlier) in builds.into_iter().zip(&first) {
        let later = build(&mut s, &dir.join(format!("b.{ext}")), format, sub);
        assert_ne!(&later, earlier, "{format}: the two builds differ in their bytes");
        let a = normalised(&mut s, &dir.join(format!("a.{ext}")));
        let b = normalised(&mut s, &dir.join(format!("b.{ext}")));
        assert!(first_difference(&a, &b).is_none(), "{format}: {}", first_difference(&a, &b).unwrap_or_default());
        assert!(a.contains("    <FontOutlines>") && a.contains("<GPOS>") && a.contains("-80;"), "{format}: {a}");
        assert!(!a.contains("<CharStrings") && !a.contains("<Subrs") && !a.contains("<GlobalSubrs"), "{format}: outlines as paths: {a}");
    }
    let ttf = normalised(&mut s, &dir.join("a.ttf"));
    assert!(ttf.contains("<extraNames>") && ttf.contains("<psName name=\"A.alt\"/>"), "{ttf}");
    let cff2 = normalised(&mut s, &dir.join("a.cff2.otf"));
    assert!(cff2.contains("  <CFF2>\n    <FontTopDict>"), "{cff2}");
    std::fs::remove_dir_all(&dir).unwrap();
}
