//! Designspaces whose masters have different feature files (`compile.featureCompilation`), on the
//! compiler test sources of the fontc corpus (`cargo xtask corpus --fetch`).
//!
//! The cases are those of fontc's `merged_fea_matches_variable_syntax_fea`,
//! `merged_fea_with_point_axis` and `masters_with_unmergeable_fea_are_rejected`
//! (`fontc/src/lib.rs`, Apache-2.0, see `NOTICE`). Where fontc refuses a designspace, the variable
//! font here keeps the default source's code with a warning.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::Path;

use glyphcraft_compile::Options;
use glyphcraft_compile::var::{VariableFont, VariableOptions, compile_variable};
use glyphcraft_engine::Session;
use serde_json::json;
use skrifa::FontRef;
use skrifa::raw::types::Tag;

fn build(name: &str) -> Option<VariableFont> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/fontc/resources/testdata/variable_fea").join(name);
    if !path.exists() {
        eprintln!("skipped: {} is not in the corpus", path.display());
        return None;
    }
    let mut s = Session::new();
    s.execute("file.open", &json!({ "path": path })).unwrap_or_else(|e| panic!("{name}: {e}"));
    let font = s.doc().unwrap().font.clone();
    Some(compile_variable(&font, None, &Options::default(), &VariableOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}")))
}

fn table(v: &VariableFont, tag: &[u8; 4]) -> Option<Vec<u8>> {
    FontRef::new(&v.compiled.bytes).unwrap().table_data(Tag::new(tag)).map(|d| d.as_bytes().to_vec())
}

fn refusals(v: &VariableFont) -> Vec<&String> {
    v.compiled.warnings.iter().filter(|w| w.contains("default source's code")).collect()
}

#[test]
fn merged_feature_files_give_what_variable_syntax_gives() {
    let Some(merged) = build("VarFea.designspace") else { return };
    let Some(one_shot) = build("VarFeaOneShot.designspace") else { return };
    assert!(refusals(&merged).is_empty(), "{:?}", merged.compiled.warnings);
    assert!(table(&merged, b"GPOS").is_some());
    for tag in [b"GPOS", b"GDEF"] {
        assert_eq!(table(&merged, tag), table(&one_shot, tag));
    }
}

#[test]
fn feature_files_merge_beside_a_point_axis() {
    let Some(v) = build("VarFeaPointAxis.designspace") else { return };
    assert!(refusals(&v).is_empty(), "{:?}", v.compiled.warnings);
    assert!(table(&v, b"GPOS").is_some());
}

#[test]
fn feature_files_with_other_substitutions_keep_the_default_code() {
    let Some(v) = build("VarFeaGsubMismatch.designspace") else { return };
    assert_eq!(refusals(&v).len(), 1, "{:?}", v.compiled.warnings);
    assert_eq!(table(&v, b"GSUB"), None);
}
