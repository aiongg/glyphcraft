//! `file_access::told` of `glyphcraft_engine_base`, with the commands installed.

use glyphcraft_engine_base::file_access::{AutomationRoots, confine, told::told};
use serde_json::json;

/// A command that answers with the font's own code gives it as it is, also to a confined request.
#[test]
fn the_fonts_own_code_is_told_as_it_is() {
    let _ = glyphcraft_engine::Session::new();
    let folder = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    let roots = AutomationRoots::new(Some(&folder), None).unwrap();
    let answer = json!({"code": "include(/home/ann/x.fea);", "path": "/home/ann/Mine.glyphs"});
    let code = confine(roots.as_ref(), || told("font.features.get", answer));
    assert_eq!(code, json!({"code": "include(/home/ann/x.fea);", "path": null}));
}
