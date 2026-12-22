//! Measure (`docs/plans/M8.md` § M8.25): `font.features.check` on Inter Roman's largest feature entry, its stored code
//! as the draft, under 250 ms in a release build. Skipped when the corpus is not fetched.
//!
//! `cargo test --release -p glyphcraft-engine --test engine corpus_feature_check:: -- --ignored --nocapture`.
//! `GLYPHCRAFT_CORPUS` names the corpus folder (default: the repository's `corpus/`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::time::Instant;

use glyphcraft_engine::Session;
use serde_json::json;

fn corpus() -> PathBuf {
    std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from)
}

#[test]
#[ignore = "measure on the corpus; run with --release --ignored"]
fn check_on_inters_largest_feature() {
    let path = corpus().join("inter/src/Inter-Roman.glyphspackage");
    if !path.exists() {
        eprintln!("skipped: {} is not fetched", path.display());
        return;
    }
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path})).unwrap();
    let font = s.font().unwrap().clone();
    let (index, largest) = font.features.features.iter().enumerate().max_by_key(|(_, e)| e.code.len()).expect("a feature");
    let params = json!({"kind": "feature", "name": largest.name, "index": index, "code": largest.code});
    let mut times = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let r = s.execute("font.features.check", &params).unwrap();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(r["errors"].as_u64().is_some(), "{r}");
    }
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    eprintln!(
        "check: feature {} ({} bytes of {} entries, {} glyphs): median {median:.1} ms, runs {times:?}",
        largest.name,
        largest.code.len(),
        font.features.features.len() + font.features.classes.len() + font.features.prefixes.len(),
        font.glyphs.as_arcs().len()
    );
    assert!(median < 250.0, "check took {median:.1} ms");
}

/// The code of a shipping font has no rule `features lint --warnings all` would call
/// unreachable.
#[test]
#[ignore = "needs the corpus"]
fn inters_feature_code_has_no_unreachable_rule() {
    use glyphcraft_engine::features::{MasterValues, Target, assemble};
    let path = corpus().join("inter/src/Inter-Roman.glyphspackage");
    if !path.exists() {
        eprintln!("skipped: {} is not fetched", path.display());
        return;
    }
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path})).unwrap();
    let font = s.font().unwrap().clone();
    let master = font.masters.first().unwrap().id.clone();
    let data = s.glyph_data().unwrap();
    let values = MasterValues::new(&font, &data, &master).unwrap();
    let assembly = assemble(&font, &font.features, &Target::Master(master.clone()), &values).unwrap();
    let mut names = vec![".notdef".to_string()];
    names.extend(font.glyphs.iter().filter(|g| g.export && g.name != ".notdef").map(|g| g.name.clone()));
    let order = glyphcraft_engine::fea::GlyphOrder::new(names).unwrap();
    let files = match glyphcraft_engine::io::feature_dir(&path) {
        Some(dir) => assembly.files.clone().with_include_dir(dir),
        None => assembly.files.clone(),
    };
    let request = glyphcraft_engine::fea::CompileRequest::new(&files, &order);
    let compiled = glyphcraft_engine::fea::compile(&request);
    assert!(compiled.is_ok(), "{:?}", compiled.err());
    let found = glyphcraft_engine::fea::unreachable_rules(&request);
    assert!(found.is_empty(), "{found:#?}");
}
