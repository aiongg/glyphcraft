//! `editView.allMastersItems`: the items Edit › Show All Masters inserts (H8.q.1).
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// Masters first, then the intermediate and alternate layers; the backup layer is left out.
#[test]
fn masters_come_first_then_intermediate_and_alternate_layers() {
    let mut s = Session::with_document();
    run(&mut s, "font.axes.add", json!({"name": "Weight", "tag": "wght", "value": 0}));
    run(&mut s, "font.master.add", json!({}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [0], "location": [30]}));
    run(&mut s, "font.master.setAxisLocation", json!({"masters": [1], "location": [120]}));
    let font = s.font().unwrap();
    let ids: Vec<String> = font.masters.iter().map(|m| m.id.clone()).collect();
    let names: Vec<String> = font.masters.iter().map(|m| m.name.clone()).collect();
    for id in &ids {
        run(&mut s, "path.addRectangle", json!({"glyph": "n", "layer": id, "x": 50, "y": 0, "width": 100, "height": 500}));
    }
    // An intermediate layer on the first master, a backup and an alternate layer on the second.
    let (first, second) = (ids[0].clone(), ids[1].clone());
    s.edit("setup", |font| {
        let mut glyph = font.glyph_mut("n")?;
        let base = |id: &str| glyph.layers.iter().find(|l| l.id == id).unwrap().clone();
        let mut mid = base(&first);
        mid.id = "mid".into();
        let mut bk = base(&second);
        bk.id = "bk".into();
        let mut alt = base(&second);
        alt.id = "alt".into();
        glyph.layers.extend([mid, bk, alt]);
        Ok(())
    })
    .unwrap();
    run(&mut s, "layers.setIntermediate", json!({"glyph": "n", "layer": "mid", "coordinates": {"wght": 70}}));
    run(&mut s, "layers.setAlternate", json!({"glyph": "n", "layer": "alt", "ranges": {"wght": {"min": 100}}}));

    let r = run(&mut s, "editView.allMastersItems", json!({"glyph": "n"}));
    assert_eq!(r["glyph"], "n");
    let items = r["items"].as_array().unwrap();
    let layers: Vec<&str> = items.iter().map(|i| i["layer"].as_str().unwrap()).collect();
    assert_eq!(layers, [ids[0].as_str(), ids[1].as_str(), "mid", "alt"]);
    let kinds: Vec<&str> = items.iter().map(|i| i["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["master", "master", "intermediate", "alternate"]);
    assert!(items.iter().all(|i| i["glyph"] == "n"));
    assert_eq!(items[0]["label"], names[0].as_str());
    assert_eq!(items[1]["label"], names[1].as_str());
    assert_eq!(items[2]["master"], ids[0].as_str());
    assert_eq!(items[3]["master"], ids[1].as_str());
    let label = |i: usize| items[i]["label"].as_str().unwrap().to_string();
    assert!(label(2).starts_with(&names[0]) && label(2).contains('{'), "{}", label(2));
    assert!(label(3).starts_with(&names[1]) && label(3).contains('['), "{}", label(3));

    // An unknown glyph is refused.
    assert!(s.execute("editView.allMastersItems", &json!({"glyph": "nope"})).is_err());
}
