//! Offset Curve on every master of a real serif family: letters whose nodes come out paired wrongly between two masters,
//! which the drawing halfway between them shows ("Commands on every master" in `docs/testing.md`).
//!
//! `GLYPHCRAFT_CORPUS` names the corpus folder (default: the repository's `corpus/`).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_engine::Session;
use serde_json::json;

fn corpus() -> PathBuf {
    std::env::var_os("GLYPHCRAFT_CORPUS").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"), PathBuf::from)
}

/// The masters whose weights towards the thinnest one would be dented keep their drawing and are named; all others change.
#[test]
fn letters_dented_between_two_masters_stay_as_they_were() {
    let path = corpus().join("newsreader/sources/NewsreaderVF-upright.designspace");
    if !path.exists() {
        eprintln!("corpus_every_master: {} is missing; run `cargo xtask corpus --fetch`", path.display());
        return;
    }
    let mut s = Session::new();
    s.execute("file.open", &json!({"path": path})).unwrap();
    let before = Arc::clone(&s.documents()[0].font);
    let own = "source0";
    // The letter, the offset, and the masters that stay.
    let cases: [(&str, i32, &[&str]); 6] = [
        ("c", 10, &["source1", "source6", "source7"]),
        ("c", -8, &["source3"]),
        ("Q", 10, &["source5"]),
        ("Q", -8, &[]),
        ("comma", 10, &[]),
        ("comma", -8, &["source2", "source4"]),
    ];
    for (name, by, stay) in cases {
        let step = json!({"command": "filter.offsetCurve", "params": {"glyph": name, "layer": own, "horizontal": by, "vertical": by}});
        let reply = s.execute("command.batch", &json!({"steps": [step], "everyMaster": true})).unwrap();
        let skipped: Vec<(&str, &str)> =
            reply["skipped"].as_array().unwrap().iter().map(|k| (k["layer"].as_str().unwrap(), k["why"].as_str().unwrap())).collect();
        let expected: Vec<(&str, &str)> = stay.iter().map(|&layer| (layer, "unsure")).collect();
        assert_eq!(skipped, expected, "{name} by {by}");
        let (old, new) = (before.glyph(name).unwrap(), s.font().unwrap().glyph(name).unwrap());
        for master in before.masters.iter() {
            let same = old.layer(&master.id).unwrap().shapes == new.layer(&master.id).unwrap().shapes;
            assert_eq!(same, stay.contains(&master.id.as_str()), "{name} by {by}, {}", master.id);
        }
        s.execute("edit.undo", &json!({})).unwrap();
    }
}
