//! `contextMenu.items`: the canvas context menu as a query: the sections a click shows, the items in them, what hides,
//! greys out or checks an item, and the parameters an item runs with.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Node, NodeKind, Path, Shape};
use serde_json::{Value, json};

fn lines(closed: bool, points: &[(f64, f64)]) -> Shape {
    Shape::Path(Path::new(closed, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect()))
}

/// Glyph `T`: path 0 a closed rectangle (nodes 0 to 3), path 1 an open line of three nodes.
fn session() -> Session {
    let mut font = Font::new("Menu");
    {
        let mut g = font.glyph_mut("T").unwrap();
        let l = g.layer_mut("m01").unwrap();
        l.shapes = vec![
            lines(true, &[(0.0, 0.0), (200.0, 0.0), (200.0, 700.0), (0.0, 700.0)]),
            lines(false, &[(300.0, 0.0), (300.0, 100.0), (400.0, 100.0)]),
        ];
    }
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    s
}

fn menu(s: &mut Session, extra: Value) -> Value {
    let mut p = json!({"glyph": "T"});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.query("contextMenu.items", &p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn sections(out: &Value) -> Vec<&str> {
    out["sections"].as_array().unwrap().iter().map(|s| s["context"].as_str().unwrap()).collect()
}

fn item<'a>(out: &'a Value, command: &str) -> Option<&'a Value> {
    out["sections"].as_array().unwrap().iter().flat_map(|s| s["items"].as_array().unwrap()).find(|i| i["command"] == command)
}

#[test]
fn lock_path_and_unlock_path_are_never_both_offered() {
    let mut s = session();
    let out = menu(&mut s, json!({"selection": {"points": [[0, 0]]}}));
    assert!(item(&out, "path.lockPath").is_some() && item(&out, "path.unlockPath").is_none(), "{out}");
    // Run the item as the menu hands it over: its params carry the selection's targets.
    let params = item(&out, "path.lockPath").unwrap()["params"].clone();
    s.execute("path.lockPath", &params).unwrap();
    let out = menu(&mut s, json!({"selection": {"points": [[0, 0]]}}));
    assert!(item(&out, "path.lockPath").is_none() && item(&out, "path.unlockPath").is_some(), "{out}");
}

#[test]
fn open_corner_is_offered_for_a_closed_corner_node_only() {
    let mut s = session();
    let closed = menu(&mut s, json!({"selection": {"points": [[0, 1]]}}));
    assert!(item(&closed, "path.openCorner").is_some(), "{closed}");
    // An open path's end is no corner to open.
    let end = menu(&mut s, json!({"selection": {"points": [[1, 0]]}}));
    assert!(item(&end, "path.openCorner").is_none(), "{end}");
}

#[test]
fn reverse_contours_is_labelled_by_what_it_acts_on() {
    let mut s = session();
    let whole = menu(&mut s, json!({"selection": {"shapes": [0]}}));
    assert_eq!(item(&whole, "path.reverseContours").unwrap()["label"], "Reverse Selected Contours");
    let none = menu(&mut s, json!({}));
    assert_eq!(item(&none, "path.reverseContours").unwrap()["label"], "Reverse All Contours");
    assert_eq!(sections(&none), ["canvas"]);
}

#[test]
fn connect_nodes_needs_two_open_ends() {
    let mut s = session();
    let one = menu(&mut s, json!({"selection": {"points": [[1, 0]]}}));
    let it = item(&one, "path.connectNodes").unwrap();
    assert_eq!((it["enabled"].clone(), it["reason"].clone()), (json!(false), json!("select two open ends of paths")));
    let two = menu(&mut s, json!({"selection": {"points": [[1, 0], [1, 2]]}}));
    assert_eq!(item(&two, "path.connectNodes").unwrap()["enabled"], true, "{two}");
    // The middle node of the open path is no end.
    let middle = menu(&mut s, json!({"selection": {"points": [[1, 0], [1, 1]]}}));
    assert_eq!(item(&middle, "path.connectNodes").unwrap()["enabled"], false);
}

#[test]
fn a_refused_item_carries_the_refusal() {
    let mut s = session();
    let out = menu(&mut s, json!({"selection": {"points": [[0, 0]]}}));
    let it = item(&out, "path.closeOpenPaths").unwrap();
    assert_eq!(it["enabled"], false);
    assert_eq!(it["reason"], "none of the selected paths is open");
}

#[test]
fn the_glyph_section_checks_locked_on_a_locked_glyph() {
    let mut s = session();
    let before = menu(&mut s, json!({}));
    assert_eq!(item(&before, "glyph.toggleLocked").unwrap()["checked"], false);
    s.execute("glyph.toggleLocked", &json!({"glyphs": ["T"]})).unwrap();
    let after = menu(&mut s, json!({}));
    assert_eq!(item(&after, "glyph.toggleLocked").unwrap()["checked"], true);
    assert_eq!(item(&after, "glyph.setExport").unwrap()["params"]["export"], false);
}

#[test]
fn the_clicked_object_picks_the_section_and_becomes_the_selection() {
    let mut s = session();
    // A node of an unselected path: the node section, and the node is selected.
    let node = menu(&mut s, json!({"object": {"kind": "node", "shape": 0, "node": 2}}));
    assert_eq!(sections(&node)[0], "canvas.node");
    assert_eq!(node["selection"]["points"], json!([[0, 2]]));
    // A segment: the segment section, both end nodes selected, Insert Node near the click.
    let seg = menu(&mut s, json!({"object": {"kind": "segment", "shape": 0, "node": 2}, "at": [200.0, 350.0]}));
    assert_eq!(sections(&seg)[0], "canvas.segment");
    assert_eq!(seg["selection"]["points"], json!([[0, 1], [0, 2]]));
    assert_eq!(item(&seg, "path.insertNode").unwrap()["params"]["near"], json!([200.0, 350.0]));
    // A node of a path whose nodes are all selected: the path section.
    let all = json!({"points": [[0, 0], [0, 1], [0, 2], [0, 3]]});
    let path = menu(&mut s, json!({"selection": all, "object": {"kind": "node", "shape": 0, "node": 1}}));
    assert_eq!(sections(&path), ["canvas.path", "canvas"]);
    assert!(item(&path, "path.expandOutline").is_some());
}

#[test]
fn bad_addresses_are_refused_with_a_message() {
    let mut s = session();
    for (params, wanted) in [
        (json!({"glyph": "nope"}), "no glyph"),
        (json!({"glyph": "T", "object": {"kind": "wand"}}), "unknown `object.kind`"),
        (json!({"glyph": "T", "object": {"kind": "segment", "shape": 0, "node": 99}}), "no segment"),
        (json!({"glyph": "T", "at": [null, 1]}), "two finite numbers"),
        (json!({"glyph": "T", "side": "middle"}), "foreground"),
    ] {
        let e = s.query("contextMenu.items", &params).unwrap_err().to_string();
        assert!(e.contains(wanted), "{params}: {e}");
    }
}
