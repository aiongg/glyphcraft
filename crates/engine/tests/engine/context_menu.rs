//! `contextMenu.items`: the canvas context menu as a query: the sections a click shows, the items in them, what hides,
//! greys out or checks an item, and the parameters an item runs with.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Anchor, Component, Font, Glyph, Image, Layer, LayerSide, Node, NodeKind, Path, Shape};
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
fn open_corner_is_offered_for_a_handle_whose_segment_ends_at_a_corner() {
    let mut s = session();
    let arch = json!([
        {"x": 500, "y": 0},
        {"x": 500, "y": 80, "type": "offcurve"}, {"x": 600, "y": 80, "type": "offcurve"}, {"x": 600, "y": 0, "type": "curve"},
    ]);
    for closed in [true, false] {
        s.execute("path.addPath", &json!({"glyph": "T", "nodes": arch, "closed": closed})).unwrap();
    }
    let on_handle = |s: &mut Session, shape: usize| {
        menu(s, json!({"object": {"kind": "handle", "shape": shape, "node": 1}, "at": [500, 80], "selection": {"points": [[shape, 1]]}}))
    };
    let out = on_handle(&mut s, 2);
    let params = item(&out, "path.openCorner").unwrap_or_else(|| panic!("{out}"))["params"].clone();
    // Both corners of the open path are its ends.
    let open = on_handle(&mut s, 3);
    assert!(item(&open, "path.openCorner").is_none(), "{open}");
    s.execute("path.openCorner", &params).unwrap();
    let Shape::Path(p) = &s.font().unwrap().glyph("T").unwrap().layers[0].shapes[2] else { panic!("no path") };
    assert_eq!(p.nodes.len(), 6, "both ends of the handle's segment opened");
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
    // A segment: the segment section, both end nodes selected, Add Node near the click.
    let seg = menu(&mut s, json!({"object": {"kind": "segment", "shape": 0, "node": 2}, "at": [200.0, 350.0]}));
    assert_eq!(sections(&seg)[0], "canvas.segment");
    assert_eq!(seg["selection"]["points"], json!([[0, 1], [0, 2]]));
    assert_eq!(item(&seg, "path.insertNode").unwrap()["label"], "Add Node");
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
        (json!({"glyph": "T", "object": {"kind": "component", "shape": 99}}), "does not have"),
        (json!({"glyph": "T", "at": [null, 1]}), "two finite numbers"),
        (json!({"glyph": "T", "side": "middle"}), "foreground"),
    ] {
        let e = s.query("contextMenu.items", &params).unwrap_err().to_string();
        assert!(e.contains(wanted), "{params}: {e}");
    }
}

fn guide_item_names(out: &Value) -> Vec<String> {
    out["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["items"].as_array().unwrap())
        .map(|i| i["command"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_global_guide_offers_make_local_and_a_local_one_make_global() {
    let mut s = session();
    s.execute("guide.addGlobal", &json!({"x": 100.0, "y": 200.0})).unwrap();
    let click = json!({"object": {"kind": "guide", "guide": {"scope": "global", "index": 0}}});
    let out = menu(&mut s, click);
    assert_eq!(sections(&out)[0], "canvas.guide");
    let names = guide_item_names(&out);
    assert!(names.contains(&"guide.makeLocal".to_string()) && !names.contains(&"guide.makeGlobal".to_string()), "{names:?}");
    // On a guide the menu offers the guide's commands, not Add Guide.
    assert!(!names.contains(&"guide.add".to_string()), "{names:?}");
    assert_eq!(item(&out, "guide.toggleMeasurement").unwrap()["params"]["guide"], json!({"scope": "global", "index": 0}));
}

#[test]
fn an_aligned_component_offers_disable_automatic_alignment_only() {
    let mut font = Font::new("Menu");
    {
        let mut a = font.glyph_mut("A").unwrap();
        let l = &mut a.layers[0];
        l.shapes = vec![Shape::Path(Path::rect(20.0, 0.0, 580.0, 700.0))];
        l.width = 600.0;
        l.anchors.push(Anchor::new("top", 300.0, 700.0));
    }
    let master = font.masters[0].id.clone();
    let mut acute = Glyph::new("acutecomb");
    let mut l = Layer::new(&master, 0.0);
    l.shapes.push(Shape::Path(Path::rect(-400.0, 720.0, 400.0, 800.0)));
    l.anchors.push(Anchor::new("_top", 0.0, 500.0));
    acute.layers.push(l);
    font.glyphs.push(acute);
    let mut aacute = Glyph::new("Aacute");
    let mut l = Layer::new(&master, 600.0);
    l.shapes.push(Shape::Component(Component::new("A", 0.0, 0.0)));
    l.shapes.push(Shape::Component(Component::new("acutecomb", 300.0, 200.0)));
    aacute.layers.push(l);
    font.glyphs.push(aacute);
    let mut s = Session::new();
    s.add_document(font, None).unwrap();
    let out = menu(&mut s, json!({"glyph": "Aacute", "selection": {"components": [1]}}));
    assert_eq!(sections(&out)[0], "canvas.component", "{out}");
    let names = guide_item_names(&out);
    assert!(names.contains(&"component.disableAutomaticAlignment".to_string()), "{names:?}");
    assert!(!names.contains(&"component.enableAutomaticAlignment".to_string()), "{names:?}");
    // The item acts on the components whose state it changes.
    assert_eq!(item(&out, "component.disableAutomaticAlignment").unwrap()["params"]["components"], json!([1]));
    // The one selected component opens its glyph.
    assert_eq!(item(&out, "component.editBaseGlyph").unwrap()["params"], json!({"component": 1}));
}

#[test]
fn an_image_section_offers_unlock_on_a_locked_image_and_the_crop_items_on_an_unlocked_one() {
    let mut s = session();
    let set_locked = |s: &mut Session, locked: bool| {
        s.edit("image", |f| {
            let mut g = f.glyph_mut("T")?;
            g.layer_mut("m01").unwrap().info.image = Some(Image { path: Some("a.png".into()), locked, ..Image::default() });
            Ok(())
        })
        .unwrap();
    };
    set_locked(&mut s, true);
    let out = menu(&mut s, json!({"object": {"kind": "image"}}));
    assert_eq!(sections(&out), ["canvas.image", "canvas"]);
    assert_eq!(guide_item_names(&out).iter().filter(|n| n.starts_with("image.")).collect::<Vec<_>>(), ["image.unlock"]);
    set_locked(&mut s, false);
    let out = menu(&mut s, json!({"object": {"kind": "image"}}));
    let names = guide_item_names(&out);
    assert!(names.contains(&"image.resetCrop".to_string()) && !names.contains(&"image.unlock".to_string()), "{names:?}");
}

fn tt_session() -> Session {
    let mut s = Session::with_document();
    s.edit("setup", |font| {
        let mut g = font.glyph_mut("I")?;
        g.layer_mut("m01").unwrap().shapes = vec![Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0))];
        Ok(())
    })
    .unwrap();
    for (name, orientation) in [("bar", "y"), ("stem", "x")] {
        s.execute("hint.tt.addStemDefinition", &json!({"master": "m01", "name": name, "orientation": orientation, "size": 50})).unwrap();
    }
    s.execute("hint.tt.addStemHint", &json!({"glyph": "I", "nodes": [[0, 0], [0, 1]]})).unwrap();
    s
}

fn tt_menu(s: &mut Session, extra: Value) -> Value {
    let mut p = json!({"glyph": "I", "tool": "trueTypeInstructor", "instructor": {"selected": [0]}, "object": {"kind": "instruction", "index": 0}});
    p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.query("contextMenu.items", &p).unwrap_or_else(|e| panic!("{p}: {e}"))
}

#[test]
fn a_stem_instruction_lists_auto_no_stem_and_its_directions_stems_with_the_current_one_checked() {
    let mut s = tt_session();
    let out = tt_menu(&mut s, json!({}));
    assert_eq!(sections(&out), ["canvas.ttInstruction", "canvas", "canvas.ttInstructor"], "{out}");
    let it = item(&out, "hint.tt.setStemReference").unwrap();
    let choices: Vec<(&str, bool)> =
        it["choices"].as_array().unwrap().iter().map(|c| (c["value"].as_str().unwrap(), c["checked"].as_bool().unwrap())).collect();
    // A vertical Stem instruction measures a horizontal stem: only "bar" suits it.
    assert_eq!(choices, [("auto", true), ("none", false), ("bar", false)]);
    // A choice's params run the command; the next menu checks that choice.
    let pick = it["choices"][2]["params"].clone();
    s.execute("hint.tt.setStemReference", &pick).unwrap();
    let out = tt_menu(&mut s, json!({}));
    let checked: Vec<&str> = item(&out, "hint.tt.setStemReference").unwrap()["choices"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["checked"] == true)
        .map(|c| c["value"].as_str().unwrap())
        .collect();
    assert_eq!(checked, ["bar"]);
}

#[test]
fn instruction_items_are_refused_without_the_instructions_they_need_and_the_view_items_are_checked() {
    let mut s = tt_session();
    let out = tt_menu(&mut s, json!({"instructor": {"selected": [0], "pixelPreview": true, "previewScale": 2}}));
    // One Stem instruction is no triple hint.
    let triple = item(&out, "hint.tt.makeTripleHint").unwrap();
    assert_eq!(triple["enabled"], false);
    assert_eq!(triple["reason"], "select three vertical Stem instructions that belong to no triple hint");
    let view = out["sections"].as_array().unwrap().last().unwrap();
    let checked: Vec<&str> =
        view["items"].as_array().unwrap().iter().filter(|i| i["checked"] == true).map(|i| i["command"].as_str().unwrap()).collect();
    assert_eq!(checked, ["hint.tt.showPixelPreview", "contextMenu.hintingPreviewScale2x"]);
    // Other tools' menus leave the Instructor's section out.
    let plain = menu(&mut s, json!({"glyph": "I"}));
    assert!(!sections(&plain).contains(&"canvas.ttInstructor"));
}

#[test]
fn the_hint_items_join_the_menu_while_hints_show_and_a_clicked_hint_opens_its_section() {
    let mut s = tt_session();
    let off = menu(&mut s, json!({"glyph": "I", "selection": {"points": [[0, 0]]}}));
    assert!(item(&off, "hint.ps.addHorizontalHint").is_none());
    let on = menu(&mut s, json!({"glyph": "I", "hintsShown": true, "selection": {"points": [[0, 0]]}}));
    let it = item(&on, "hint.ps.addHorizontalHint").unwrap();
    assert_eq!(it["params"]["nodes"], json!([[0, 0]]));
    s.execute("hint.ps.addHorizontalHint", &it["params"]).unwrap();
    let clicked = menu(&mut s, json!({"glyph": "I", "hintsShown": true, "object": {"kind": "hint", "index": 0}}));
    assert_eq!(sections(&clicked)[0], "canvas.hint");
    assert_eq!(clicked["selection"]["hints"], json!([0]));
    assert_eq!(item(&clicked, "hint.ps.deleteHints").unwrap()["enabled"], true);
}

#[test]
fn the_knobs_section_checks_the_kind_the_picked_knobs_share() {
    let mut s = session();
    let picks = |kinds: [&str; 2]| {
        json!({"object": {"kind": "knob"}, "hoi": {"axis": "wght", "picks": [
            {"shape": 0, "node": 0, "toward": "up", "kind": kinds[0]},
            {"shape": 0, "node": 1, "toward": "up", "kind": kinds[1]},
        ]}})
    };
    let out = menu(&mut s, picks(["handles", "handles"]));
    assert_eq!(sections(&out), ["canvas.hoi", "canvas"]);
    let it = item(&out, "hoi.setInterpolationType").unwrap();
    let on: Vec<&str> = it["choices"].as_array().unwrap().iter().filter(|c| c["checked"] == true).map(|c| c["value"].as_str().unwrap()).collect();
    assert_eq!(on, ["handles"]);
    assert_eq!(it["choices"][2]["params"][0]["points"], json!([[0, 0], [0, 1]]));
    let mixed = menu(&mut s, picks(["handles", "linear"]));
    assert!(item(&mixed, "hoi.setInterpolationType").unwrap()["choices"].as_array().unwrap().iter().all(|c| c["checked"] == false));
}

/// The ids the window's own canvas menu (`crates/ui/src/app/context_menu`) shows for a click on node 2 of the rectangle,
/// and in its glyph section: the query lists each of them.
const WINDOW_NODE_ITEMS: &[&str] = &[
    "path.toggleNodeType",
    "path.toggleNodeTypeInAllMasters",
    "path.openCorner",
    "path.openCornerInAllMasters",
    "path.makeNodeFirst",
    "path.makeNodeFirstInAllMasters",
    "path.lockPath",
    "guide.add",
];
const WINDOW_GLYPH_ITEMS: &[&str] = &["glyph.setExport", "glyph.toggleLocked", "contextMenu.showGlyphInFontView", "glyph.copyGlyphNames"];

#[test]
fn every_item_the_window_menu_shows_on_a_node_is_listed() {
    let mut s = session();
    let out = menu(&mut s, json!({"object": {"kind": "node", "shape": 0, "node": 2}, "at": [200, 700]}));
    assert_eq!(sections(&out), ["canvas.node", "canvas"], "{out}");
    for id in WINDOW_NODE_ITEMS {
        let found = out["sections"][0]["items"].as_array().unwrap().iter().any(|i| i["command"] == *id);
        assert!(found, "{id} is in the node section: {out}");
    }
    for id in WINDOW_GLYPH_ITEMS {
        let found = out["sections"][1]["items"].as_array().unwrap().iter().any(|i| i["command"] == *id);
        assert!(found, "{id} is in the glyph section: {out}");
    }
    // Every item, or each choice of a submenu, says what choosing it runs; a plain engine item runs its own command
    // with its params.
    for section in out["sections"].as_array().unwrap() {
        for i in section["items"].as_array().unwrap() {
            assert!(i["steps"].as_array().is_some_and(|s| !s.is_empty()) || i["choices"].is_array(), "{i}");
        }
    }
    let toggle = item(&out, "path.toggleNodeType").unwrap();
    assert_eq!(toggle["steps"], json!([{"command": "path.toggleNodeType", "params": toggle["params"]}]));
}

#[test]
fn a_guide_item_runs_the_command_then_selects_the_new_guide() {
    let mut s = session();
    let out = menu(&mut s, json!({"at": [50, 300]}));
    let add = item(&out, "guide.add").unwrap();
    let steps = add["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{add}");
    assert_eq!((steps[0]["command"].as_str(), &steps[0]["params"]), (Some("guide.add"), &add["params"]));
    assert_eq!(steps[1], json!({"command": "selection.set", "params": {"guides": [{"scope": "local", "index": 0}]}, "shell": true}));
    s.execute("guide.add", &steps[0]["params"]).unwrap();
    // The new guide sits at the index the second step selects.
    let again = menu(&mut s, json!({"at": [50, 300]}));
    assert_eq!(item(&again, "guide.add").unwrap()["steps"][1]["params"]["guides"][0]["index"], 1);
}

#[test]
fn show_in_font_view_and_the_swatches_carry_their_steps_and_text_mode_acts_on_the_text_glyphs() {
    let mut s = session();
    let out = menu(&mut s, json!({}));
    let show = item(&out, "contextMenu.showGlyphInFontView").unwrap();
    assert_eq!(
        show["steps"],
        json!([
            {"command": "fontView.setSelection", "params": {"glyphs": ["T"], "reveal": true}, "shell": true},
            {"command": "fontView.show", "params": {}},
        ])
    );
    let glyph = out["sections"].as_array().unwrap().iter().find(|s| s["context"] == "canvas").unwrap();
    let colors = glyph["colors"].as_array().unwrap();
    assert_eq!(colors.len(), 13, "twelve label colors and No Color");
    assert_eq!(colors[0]["steps"], json!([{"command": "glyph.setColorLabel", "params": {"glyphs": ["T"], "color": 0}}]));
    assert_eq!(colors[12]["value"], Value::Null);
    s.execute("glyph.setColorLabel", &colors[3]["steps"][0]["params"]).unwrap();
    let out = menu(&mut s, json!({}));
    let glyph = out["sections"].as_array().unwrap().iter().find(|s| s["context"] == "canvas").unwrap();
    assert_eq!(glyph["colors"][3]["checked"], true);
    // A color of the glyph's own is none of the swatches, and not No Color either.
    s.edit("own color", |font| {
        font.glyph_mut("T")?.info.color = Some(glyphcraft_model::ColorLabel::Rgba([1.0, 0.0, 0.0, 1.0]));
        Ok(())
    })
    .unwrap();
    let out = menu(&mut s, json!({}));
    let glyph = out["sections"].as_array().unwrap().iter().find(|s| s["context"] == "canvas").unwrap();
    assert!(glyph["colors"].as_array().unwrap().iter().all(|c| c["checked"] == false), "{glyph}");

    // Text mode: only the glyph section, with the items that act on whole glyphs, on the text's glyphs.
    let text = menu(&mut s, json!({"selection": {"points": [[0, 0]]}, "textGlyphs": ["A", "B", "nosuch"]}));
    assert_eq!(sections(&text), ["canvas"], "{text}");
    assert!(item(&text, "guide.add").is_none(), "{text}");
    assert_eq!(item(&text, "glyph.setExport").unwrap()["params"]["glyphs"], json!(["A", "B"]));
    assert_eq!(item(&text, "contextMenu.showGlyphInFontView").unwrap()["steps"][0]["params"]["glyphs"], json!(["A", "B"]));
}

#[test]
fn delete_instructions_clears_the_instruction_selection_after_it_and_is_destructive() {
    let mut s = tt_session();
    let out = tt_menu(&mut s, json!({"object": {"kind": "instruction", "index": 0}}));
    let delete = item(&out, "hint.tt.deleteInstructions").unwrap();
    assert_eq!(delete["destructive"], true, "{delete}");
    let steps = delete["steps"].as_array().unwrap();
    assert_eq!(steps[0]["command"], "hint.tt.deleteInstructions");
    assert_eq!(steps[1], json!({"command": "hint.tt.selectInstructions", "params": {"instructions": [], "mode": "replace"}}));
}

#[test]
fn a_locked_glyph_greys_out_what_would_change_it_with_the_commands_own_refusal() {
    let mut s = session();
    s.execute("glyph.toggleLocked", &json!({"glyphs": ["T"]})).unwrap();
    let out = menu(&mut s, json!({"selection": {"points": [[0, 0]]}}));
    let toggle = item(&out, "path.toggleNodeType").unwrap();
    let refusal = s.execute("path.toggleNodeType", &toggle["params"]).unwrap_err().to_string();
    assert_eq!((&toggle["enabled"], &toggle["reason"]), (&json!(false), &json!(refusal)));
    assert_eq!(item(&out, "glyph.addComponent").unwrap()["enabled"], false);
    for id in ["glyph.toggleLocked", "glyph.setExport", "guide.addGlobal"] {
        assert_eq!(item(&out, id).unwrap()["enabled"], true, "{id} changes no drawing: {out}");
    }
}

/// The commands run on the text selection leave locked glyphs out, so one unlocked glyph keeps the items usable.
#[test]
fn items_on_several_glyphs_are_greyed_out_only_when_every_one_is_locked() {
    let mut s = session();
    s.execute("glyph.toggleLocked", &json!({"glyphs": ["A"], "locked": true})).unwrap();
    let text = json!({"textGlyphs": ["A", "T"]});
    let out = menu(&mut s, text.clone());
    let reverse = item(&out, "path.reverseContours").unwrap();
    assert_eq!(reverse["enabled"], true, "{reverse}");
    s.execute("path.reverseContours", &reverse["params"]).unwrap();
    s.execute("glyph.toggleLocked", &json!({"glyphs": ["T"], "locked": true})).unwrap();
    let out = menu(&mut s, text);
    let reverse = item(&out, "path.reverseContours").unwrap();
    assert_eq!(reverse["enabled"], false, "{reverse}");
    assert!(reverse["reason"].as_str().unwrap().contains("locked"), "{reverse}");
}

/// Shape indices of the background mean other shapes on the foreground, which these commands edit.
#[test]
fn on_the_background_items_that_edit_the_foreground_are_greyed_out() {
    let mut s = session();
    s.edit("background", |f| {
        let mut g = f.glyph_mut("T")?;
        let l = g.layer_mut("m01").unwrap();
        l.parts_mut(LayerSide::Background).shapes.push(lines(true, &[(10.0, 10.0), (90.0, 10.0), (50.0, 80.0)]));
        Ok(())
    })
    .unwrap();
    let out = menu(&mut s, json!({"side": "background", "selection": {"points": [[0, 1]]}}));
    let corner = item(&out, "cornerComponent.add").unwrap();
    assert_eq!(corner["enabled"], false, "{corner}");
    assert!(corner["reason"].as_str().unwrap().contains("foreground"), "{corner}");
    let toggle = item(&out, "path.toggleNodeType").unwrap();
    assert_eq!((&toggle["enabled"], &toggle["params"]["side"]), (&json!(true), &json!("background")));
}

#[test]
fn guide_items_name_only_the_guides_their_command_takes() {
    let mut s = session();
    s.execute("guide.add", &json!({"glyph": "T", "x": 10, "y": 20})).unwrap();
    s.execute("guide.addGlobal", &json!({"x": 100, "y": 200})).unwrap();
    let both = json!({"selection": {"guides": [{"scope": "local", "index": 0}, {"scope": "global", "index": 0}]}});
    let out = menu(&mut s, both.clone());
    let global = item(&out, "guide.makeGlobal").unwrap();
    assert_eq!(global["params"]["guides"], json!([{"scope": "local", "index": 0}]));
    assert_eq!(item(&out, "guide.makeLocal").unwrap()["params"]["guides"], json!([{"scope": "global", "index": 0}]));
    // These need a number or colour, which the menu cannot give.
    assert!(item(&out, "guide.setThickness").is_none() && item(&out, "guide.setAppearance").is_none(), "{out}");
    // One locked guide among those selected refuses their removal.
    s.execute("guide.lock", &json!({"glyph": "T", "guides": [{"scope": "global", "index": 0}]})).unwrap();
    let out = menu(&mut s, both);
    let remove = item(&out, "guide.remove").unwrap();
    assert_eq!(remove["enabled"], false, "{remove}");
    assert!(remove["reason"].as_str().unwrap().contains("global guide 0 is locked"), "{remove}");
    assert_eq!(item(&out, "guide.makeGlobal").unwrap()["enabled"], true, "the local guide is free: {out}");
}

#[test]
fn a_locked_component_is_not_offered_automatic_alignment() {
    let mut s = session();
    s.edit("component", |f| {
        let mut g = f.glyph_mut("T")?;
        g.layer_mut("m01").unwrap().shapes.push(Shape::Component(Component::new("A", 10.0, 20.0)));
        Ok(())
    })
    .unwrap();
    let selected = json!({"selection": {"components": [2]}});
    let out = menu(&mut s, selected.clone());
    assert!(item(&out, "component.enableAutomaticAlignment").is_some(), "{out}");
    s.execute("component.lock", &json!({"glyph": "T", "components": [2]})).unwrap();
    let out = menu(&mut s, selected);
    assert!(item(&out, "component.enableAutomaticAlignment").is_none(), "{out}");
}

#[test]
fn decompose_is_greyed_out_with_its_refusal_while_a_selected_component_is_locked() {
    let mut s = session();
    s.edit("components", |f| {
        let mut g = f.glyph_mut("T")?;
        for x in [10.0, 300.0] {
            g.layer_mut("m01").unwrap().shapes.push(Shape::Component(Component::new("A", x, 20.0)));
        }
        Ok(())
    })
    .unwrap();
    s.execute("component.lock", &json!({"glyph": "T", "components": [3]})).unwrap();
    let mut decompose = |components: Value| {
        let out = menu(&mut s, json!({"selection": {"components": components}}));
        item(&out, "component.decompose").unwrap_or_else(|| panic!("{out}")).clone()
    };
    assert_eq!(decompose(json!([2]))["enabled"], true);
    let refused = decompose(json!([2, 3]));
    assert_eq!(refused["enabled"], false, "{refused}");
    let command = s.execute("component.decompose", &refused["params"]).unwrap_err().to_string();
    let reason = refused["reason"].as_str().unwrap();
    assert!(reason.contains("component 3 is locked") && command.contains(reason), "{reason} / {command}");
}

/// Flatten Components takes the selected components of glyphs made of components only, unless they are locked.
#[test]
fn flatten_is_offered_for_unlocked_nested_components_only() {
    let mut s = session();
    s.edit("components", |f| {
        f.glyph_mut("B")?.layer_mut("m01").unwrap().shapes = vec![Shape::Component(Component::new("A", 0.0, 0.0))];
        let mut g = f.glyph_mut("T")?;
        for base in ["A", "B"] {
            g.layer_mut("m01").unwrap().shapes.push(Shape::Component(Component::new(base, 10.0, 20.0)));
        }
        Ok(())
    })
    .unwrap();
    let flatten = |s: &mut Session, components: Value| {
        let out = menu(s, json!({"selection": {"components": components}}));
        item(&out, "component.flatten").cloned()
    };
    assert!(flatten(&mut s, json!([2])).is_none());
    let nested = flatten(&mut s, json!([2, 3])).expect("the item");
    assert_eq!((&nested["enabled"], &nested["params"]["components"]), (&json!(true), &json!([3])), "{nested}");
    s.execute("component.lock", &json!({"glyph": "T", "components": [3]})).unwrap();
    assert!(flatten(&mut s, json!([2, 3])).is_none());
}

/// A selection kept past an edit may name shapes that are gone, and in text mode it names shapes of one glyph: neither
/// reaches an item's parameters.
#[test]
fn stale_entries_and_the_selection_in_text_mode_reach_no_item() {
    let mut s = session();
    let stale = menu(&mut s, json!({"selection": {"shapes": [0, 99]}}));
    assert_eq!(stale["selection"]["shapes"], json!([0]));
    assert_eq!(item(&stale, "path.reverseContours").unwrap()["params"]["shapes"], json!([0]));
    let text = menu(&mut s, json!({"selection": {"shapes": [0]}, "textGlyphs": ["T", "A"]}));
    let reverse = item(&text, "path.reverseContours").unwrap();
    assert_eq!((&reverse["params"]["glyphs"], reverse["params"].get("shapes")), (&json!(["T", "A"]), None));
    s.execute("path.reverseContours", &reverse["params"]).unwrap();
}
