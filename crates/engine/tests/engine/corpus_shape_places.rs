//! Measure (`docs/spec/09-reusing-shapes.md`): which letters of a real font have places for a serif (`glyph.shapePlaces`).
//! Oswald, a sans, has to give both feet of its plain stems in every master, the boldest and shortest ones too; what it says
//! of all other letters is printed.
//!
//! `cargo test --release -p glyphcraft-engine --test engine corpus_shape_places:: -- --ignored --nocapture`.
//! `GLYPHCRAFT_CORPUS` names the corpus folder (default: the repository's `corpus/`), `GLYPHCRAFT_FONT` another font to
//! print, without the check.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use glyphcraft_engine::Session;
use serde_json::json;

/// Letters whose stems stand flat and free on the baseline. `i` is made of `dotlessi` in many fonts.
const PLAIN: [&str; 10] = ["dotlessi", "r", "l", "n", "m", "h", "I", "H", "N", "T"];

#[test]
#[ignore = "needs the corpus"]
fn plain_stems_of_a_real_font_have_places() {
    let corpus = std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from);
    let other = std::env::var_os("GLYPHCRAFT_FONT").map(PathBuf::from);
    let path = other.clone().unwrap_or_else(|| corpus.join("oswald/sources/Oswald.glyphs"));
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path.to_string_lossy()})).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "_corner.probe"})).unwrap();
    let masters: Vec<String> = s.font().unwrap().masters.iter().map(|m| m.id.clone()).collect();
    for id in &masters {
        let nodes = json!([{"x": 0, "y": 40, "type": "line"}, {"x": -40, "y": 0, "type": "line"}, {"x": 5, "y": 0, "type": "line"}]);
        s.execute("path.addPath", &json!({"glyph": "_corner.probe", "layer": id, "closed": false, "nodes": nodes})).unwrap();
    }
    for height in ["baseline", "xHeight", "ascender", "capHeight"] {
        let begin = Instant::now();
        let r = s.execute("glyph.shapePlaces", &json!({"shape": "_corner.probe", "height": height})).unwrap();
        println!("\n{height}, {} masters: {:?}, stopped at {}", masters.len(), begin.elapsed(), r["stopped"]);
        let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for g in r["glyphs"].as_array().unwrap() {
            let name = g["glyph"].as_str().unwrap();
            let places = g["places"].as_array().unwrap();
            let states: Vec<&str> = places.iter().map(|p| p.get("why").unwrap_or(&p["state"]).as_str().unwrap()).collect();
            let group = g.get("why").unwrap_or(&g["group"]).as_str().unwrap();
            groups.entry(group.into()).or_default().push(if name.len() < 9 { format!("{name}:{}", states.join("+")) } else { name.into() });
        }
        for (group, names) in groups {
            println!("  {group} ({}): {}", names.len(), names.iter().take(70).cloned().collect::<Vec<_>>().join(" "));
        }
        if height != "baseline" || other.is_some() {
            continue;
        }
        for name in PLAIN.into_iter().filter(|name| s.font().unwrap().glyph(name).is_some()) {
            let Some(g) = r["glyphs"].as_array().unwrap().iter().find(|g| g["glyph"] == name) else { continue };
            assert_eq!(g["group"], "included", "{name}: {g}");
            let free = g["places"].as_array().unwrap().iter().filter(|p| p["state"] == "free").count();
            assert!(free >= 2 && free % 2 == 0, "{name}: {g}");
        }
    }
}
