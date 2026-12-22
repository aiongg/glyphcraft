//! Binary checks that read what the shaper and the contextual lookups do, on a source compiled in
//! memory.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_testkit::rect;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn glyph(s: &mut Session, name: &str, unicode: Option<u32>, width: u32) {
    let unicodes: Vec<u32> = unicode.into_iter().collect();
    run(s, "glyph.newGlyph", json!({"name": name, "unicodes": unicodes, "width": width}));
    run(s, "path.addPath", json!({"glyph": name, "nodes": rect(20.0, 0.0, 80.0, 500.0)}));
}

/// The results of `check`, as (code, message).
fn audit(s: &mut Session, check: &str) -> Vec<(String, String)> {
    let r = run(s, "audit.run", json!({"profile": "strict", "checks": [check]}));
    r["results"].as_array().unwrap().iter().map(|f| (f["code"].as_str().unwrap().to_string(), f["message"].as_str().unwrap().to_string())).collect()
}

#[test]
fn contextual_kerning_of_a_tabular_figure_is_found_by_shaping() {
    let mut s = Session::with_document();
    for (i, name) in ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"].iter().enumerate() {
        glyph(&mut s, name, Some(0x30 + i as u32), 500);
    }
    // A chaining rule: no pair lookup of the kern feature holds the pair.
    run(&mut s, "font.features.addFeature", json!({"tag": "kern", "code": "pos A one' -40 B;\n"}));
    let found = audit(&mut s, "check.kerning.tabularKerning");
    // Text of two characters never matches the three-glyph context.
    assert_eq!(found, [], "{found:?}");
    run(&mut s, "font.features.setCode", json!({"kind": "feature", "name": "kern", "code": "pos one' -40 A;\n"}));
    let found = audit(&mut s, "check.kerning.tabularKerning");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.contains("`one` `A` is kerned by -40"), "{found:?}");
}

#[test]
fn a_ligature_of_a_contextual_rule_is_measured() {
    let mut s = Session::with_document();
    glyph(&mut s, "f_i", None, 90);
    run(&mut s, "font.features.addFeature", json!({"tag": "liga", "code": "sub a f' i' by f_i;\n"}));
    let found = audit(&mut s, "check.metrics.ligatureWidths");
    assert!(found.iter().any(|f| f.1.contains("f_i")), "{found:?}");
}

#[test]
fn a_glyph_set_file_beside_the_source_is_read() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-glyphset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("set.txt"), "# wanted\nU+0041\nU+2603\nnot.drawn\n").unwrap();
    let mut s = Session::with_document();
    run(&mut s, "font.customParameters.add", json!({"scope": "font", "name": "Don't use Production Names", "value": true}));
    run(&mut s, "audit.config.set", json!({"values": {"glyphSet": "set.txt"}}));
    run(&mut s, "file.saveAs", json!({"path": dir.join("Font.glyphcraft")}));
    let found = audit(&mut s, "check.glyphset.minimumCoverage");
    let codes: Vec<&str> = found.iter().map(|f| f.0.as_str()).collect();
    assert!(codes.contains(&"missing-codepoints") && codes.contains(&"missing-glyphs"), "{found:?}");
    assert!(found.iter().any(|f| f.1.contains("U+2603") && !f.1.contains("U+0041")), "{found:?}");
    assert!(found.iter().any(|f| f.1.contains("not.drawn")), "{found:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A compiled font carries production names: a set file with the source's names still finds them.
#[test]
fn a_glyph_set_file_finds_glyphs_under_their_production_names() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-glyphset-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("set.txt"), "alef-ar.init\nbeh-ar.init\n").unwrap();
    let mut s = Session::with_document();
    glyph(&mut s, "alef-ar.init", None, 500);
    let ttf = dir.join("Font.ttf");
    run(&mut s, "file.exportStatic", json!({"destination": ttf, "timestamp": 0}));
    let check = "check.glyphset.minimumCoverage";
    let r = run(&mut s, "audit.run", json!({"target": ttf, "profile": "strict", "checks": [check], "values": {"glyphSet": dir.join("set.txt")}}));
    let found = r["results"].as_array().unwrap();
    assert_eq!(found.len(), 1, "{r}");
    let message = found[0]["message"].as_str().unwrap();
    assert!(message.contains("beh-ar.init") && !message.contains("alef-ar.init"), "{message}");
    std::fs::remove_dir_all(&dir).unwrap();
}
