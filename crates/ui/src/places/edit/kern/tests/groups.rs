//! The kerning groups: the tab of the panel Kerning (card K2) and the large view (cards K4 and K10).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use egui::{PointerButton, Rect, pos2};
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{Component, Param, Shape};
use glyphcraft_spacing::LINK_WITH_FIRST_MASTER;
use serde_json::json;

use super::{group_of, kern, run, started, turned};
use crate::places::testing::{chord, drag, enter, font, found, hover, key, pick_row, press, said, steps, type_into, written};
use crate::testing::TestApp;

/// n and h share their right side, and H has a group of its own; both groups are kerned with o. The tab shows the right
/// sides, with the group of H.
fn grouped() -> TestApp {
    let mut t = started(font(), "n", "o");
    for (glyphs, group, value) in [(vec!["n", "h"], "n", -30), (vec!["H"], "H", -70)] {
        run(&mut t, "kerning.setRightGroup", json!({"glyphs": glyphs, "group": group}));
        run(&mut t, "kerning.setPair", json!({"left": format!("@{group}"), "right": "o", "value": value}));
    }
    key(&mut t, "G", json!({}));
    press(&mut t, "Right side");
    t
}

/// Where the controls called exactly `name` stand, from the top down.
fn called(t: &mut TestApp, name: &str) -> Vec<Rect> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["visible"] == true && e["label"] == name);
    let at = |rect: &serde_json::Value, i: usize| rect[i].as_f64().unwrap() as f32;
    let rects = named.map(|e| &e["rect"]).map(|r| Rect::from_min_max(pos2(at(r, 0), at(r, 1)), pos2(at(r, 2), at(r, 3))));
    let mut rects: Vec<Rect> = rects.collect();
    rects.sort_by(|a, b| a.top().total_cmp(&b.top()));
    rects
}

/// [`called`] left of `before`.
fn left_of(t: &mut TestApp, before: f32, name: &str) -> Vec<Rect> {
    called(t, name).into_iter().filter(|rect| rect.right() <= before).collect()
}

/// Presses the middle of `rect`.
fn click(t: &mut TestApp, rect: Rect) {
    t.ok("ui.click", json!({"x": rect.center().x, "y": rect.center().y}));
    t.frames(4);
}

/// The large view of the group of n and h, with its part `part`. Gives the room under its bar.
pub(super) fn large(t: &mut TestApp, part: &str) -> Rect {
    let edge = edge(t);
    let row = left_of(t, edge, "h")[0];
    click(t, row);
    press(t, "Open Large View");
    let close = found(t, "Close Large View").unwrap();
    let bar = found(t, "Group name").unwrap();
    let segment = called(t, part).into_iter().find(|rect| rect.left() > edge && rect.top() < bar.bottom()).unwrap();
    click(t, segment);
    Rect::from_min_max(pos2(edge, bar.bottom()), pos2(close.right(), f32::INFINITY))
}

/// The right end of the panel Kerning.
fn edge(t: &mut TestApp) -> f32 {
    found(t, "Delete Group").unwrap().right() + 12.0
}

#[test]
fn a_glyph_dragged_onto_a_group_goes_into_it_and_the_group_it_leaves_empty_goes() {
    let mut t = grouped();
    let edge = edge(&mut t);
    // The row of the group of H, and under it the glyph.
    let of_h = left_of(&mut t, edge, "H");
    assert_eq!(of_h.len(), 2, "{of_h:?}");
    let to = left_of(&mut t, edge, "h")[0].center();
    let before = steps(&t);
    let row = left_of(&mut t, edge, "h")[0];
    assert_eq!(written(&t, row), ["2"], "its glyphs are drawn, not written in the font of the window");
    drag(&mut t, PointerButton::Primary, of_h[1].center(), to);
    assert_eq!((group_of(&t, "H").as_deref(), kern(&t, "H", "o", 0), steps(&t)), (Some("n"), Some(-30.0), before + 1));
    assert!(!serde_json::to_string(&t.app.session.font().unwrap().kerning).unwrap().contains("@H"), "its pairs went with it");
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!((group_of(&t, "H").as_deref(), kern(&t, "H", "o", 0)), (Some("H"), Some(-70.0)));
}

#[test]
fn a_glyph_dragged_onto_no_group_is_in_none_and_keeps_its_kerning() {
    let mut t = grouped();
    let edge = edge(&mut t);
    let glyph = left_of(&mut t, edge, "H")[1].center();
    let to = left_of(&mut t, edge, "No Group")[0].center();
    drag(&mut t, PointerButton::Primary, glyph, to);
    assert_eq!((group_of(&t, "H"), kern(&t, "H", "o", 0)), (None, Some(-70.0)));
}

#[test]
fn a_search_finds_a_group_by_any_of_its_glyphs() {
    let mut t = grouped();
    let edge = edge(&mut t);
    enter(&mut t, "Find group or glyph", "n");
    assert!(left_of(&mut t, edge, "No Group").is_empty());
    assert_eq!(left_of(&mut t, edge, "h").len(), 1, "the row of the group n names its other glyph");
}

/// The group n goes by its glyph n. Under a name that no glyph of it has it goes by the first, h, and the row shows that
/// name, cut to a third of the row, and the search finds it.
#[test]
fn a_row_shows_the_name_of_a_group_only_where_it_is_not_that_of_the_glyph_it_goes_by() {
    let mut t = grouped();
    let edge = edge(&mut t);
    let row = left_of(&mut t, edge, "h")[0];
    assert_eq!(written(&t, row), ["2"]);
    let name = "round_lc.with_a_name_that_no_row_has_room_for";
    for to in ["n.2", name] {
        let from = group_of(&t, "n").unwrap();
        run(&mut t, "kerning.renameGroup", json!({"side": "left", "from": from, "to": to, "scope": "font"}));
        let row = left_of(&mut t, edge, &format!("{to}  n"))[0];
        let said = t.frames.texts().iter().find(|run| row.contains(run.rect.center()) && run.text == to).unwrap();
        assert!(said.rect.width() <= row.width() / 3.0 + 0.5, "{to}: {:?} in {row:?}", said.rect);
        assert!(written(&t, row).contains(&"2".to_string()), "{to}");
    }
    enter(&mut t, "Find group or glyph", "round");
    assert_eq!((left_of(&mut t, edge, &format!("{name}  n")).len(), left_of(&mut t, edge, "H").len()), (1, 1), "H stands under the list only");
}

/// Esc closes the view, and the canvas is there again.
#[test]
fn the_large_view_renames_the_group_with_its_pairs_and_closes_with_escape() {
    let mut t = grouped();
    press(&mut t, "Open Large View");
    assert!(found(&mut t, "Accented forms with base").is_some());
    enter(&mut t, "Group name", "stem");
    assert_eq!((group_of(&t, "H").as_deref(), kern(&t, "H", "o", 0)), (Some("stem"), Some(-70.0)));
    press(&mut t, "Members");
    key(&mut t, "Escape", json!({}));
    assert!(found(&mut t, "Accented forms with base").is_none());
}

/// Of the group of n and h, h has an exception.
#[test]
fn the_pairs_of_a_group_change_in_place_and_an_exception_goes_back_to_it() {
    let mut t = grouped();
    run(&mut t, "kerning.setPair", json!({"left": "h", "right": "o", "value": -10}));
    let room = large(&mut t, "Pairs");
    press(&mut t, "Show Exceptions");
    let fields = |t: &mut TestApp| -> Vec<(String, Rect)> {
        let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": "Kerning"}));
        let at = |rect: &serde_json::Value, i: usize| rect[i].as_f64().unwrap() as f32;
        let one = |e: &serde_json::Value| {
            let r = &e["rect"];
            (e["id"].as_str().unwrap().to_string(), Rect::from_min_max(pos2(at(r, 0), at(r, 1)), pos2(at(r, 2), at(r, 3))))
        };
        let mut all: Vec<_> = all["elements"].as_array().unwrap().iter().filter(|e| e["rect"].is_array()).map(one).collect();
        all.retain(|(_, rect)| room.contains(rect.center()));
        all.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
        all
    };
    let [whole, own] = <[_; 2]>::try_from(fields(&mut t)).unwrap();
    let before = steps(&t);
    type_into(&mut t, &whole.0, "-50");
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0), steps(&t)), (Some(-50.0), Some(-10.0), before + 1));
    hover(&mut t, own.1.center());
    let trash = called(&mut t, "Delete Exception").into_iter().find(|rect| rect.y_range().contains(own.1.center().y)).unwrap();
    click(&mut t, trash);
    assert_eq!((kern(&t, "h", "o", 0), steps(&t)), (Some(-50.0), before + 2));
}

/// Presses the control of the dialog called exactly `name`: it comes after those of the panels.
fn answer(t: &mut TestApp, name: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let last = all["elements"].as_array().unwrap().iter().rfind(|e| e["label"] == name).unwrap_or_else(|| panic!("no `{name}` in {all}"));
    let id = last["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

fn reads(t: &TestApp, text: &str) -> bool {
    t.frames.texts().iter().any(|run| run.text == text)
}

/// The dialog counts the pairs before anything changes. The kerning stays as pairs of the glyphs, or goes.
#[test]
fn a_group_is_deleted_with_its_kerning_or_without() {
    for (way, left) in [("Keep Kerning", Some(-30.0)), ("Delete Kerning", None)] {
        let mut t = grouped();
        let edge = edge(&mut t);
        let row = left_of(&mut t, edge, "h")[0];
        click(&mut t, row);
        press(&mut t, "Delete Group…");
        t.frames(4);
        assert!(reads(&t, "2 glyph pairs"));
        let before = steps(&t);
        answer(&mut t, way);
        assert_eq!(steps(&t), before);
        answer(&mut t, "Delete Group");
        assert_eq!((group_of(&t, "n"), kern(&t, "n", "o", 0), kern(&t, "h", "o", 0), steps(&t)), (None, left, left, before + 1), "{way}");
        assert!(!called(&mut t, "Delete Group…").is_empty() && called(&mut t, "Cancel").is_empty(), "the dialog closes");
    }
}

/// The groups of H and n have other values with o. That of the second one is taken, and the glyph of the first keeps its own
/// as an exception.
#[test]
fn two_groups_are_joined_with_the_value_that_was_chosen() {
    let mut t = grouped();
    let edge = edge(&mut t);
    let row = left_of(&mut t, edge, "h")[0];
    t.ok("ui.click", json!({"x": row.center().x, "y": row.center().y, "mods": ["cmd"]}));
    t.frames(4);
    press(&mut t, "Join Groups…");
    t.frames(4);
    assert!(reads(&t, "Different values: 1"));
    let before = steps(&t);
    answer(&mut t, "\u{2212}30");
    answer(&mut t, "Join Groups");
    assert_eq!((group_of(&t, "n").as_deref(), group_of(&t, "h").as_deref()), (Some("H"), Some("H")));
    assert_eq!((kern(&t, "n", "o", 0), kern(&t, "h", "o", 0), kern(&t, "H", "o", 0)), (Some(-30.0), Some(-30.0), Some(-70.0)));
    let stored = serde_json::to_string(&t.app.session.font().unwrap().kerning).unwrap();
    assert!(!stored.contains("@n"), "{stored}");
    assert_eq!(steps(&t), before + 1);
}

/// All four glyphs are rectangles, so the lower case ones are alike on both sides. o is left out of the group on the left,
/// and none is made on the right. What is left out of one side stays so while the other one shows.
#[test]
fn of_the_groups_from_shapes_one_takes_a_part() {
    let mut t = started(font(), "n", "o");
    key(&mut t, "G", json!({}));
    press(&mut t, "Groups from Shapes…");
    t.frames(4);
    assert!(reads(&t, "3 glyphs"));
    let before = steps(&t);
    answer(&mut t, "o");
    answer(&mut t, "Right side");
    answer(&mut t, "Create Group");
    assert!(reads(&t, "2 glyphs"));
    answer(&mut t, "Create 1 Group");
    let left = |t: &TestApp, name: &str| t.app.session.font().unwrap().glyph(name).unwrap().kern_groups.left.clone();
    assert_eq!(["n", "h", "o", "H"].map(|name| left(&t, name).is_some()), [true, true, false, false]);
    assert_eq!((left(&t, "n"), steps(&t)), (left(&t, "h"), before + 1));
}

/// The Cyrillic о is the Latin one as a component. The groups of both sides are made at once, as one undo step.
#[test]
fn groups_from_shapes_take_a_copy_along_with_its_letter_on_both_sides() {
    let mut s = font();
    s.edit("a copy", |font| {
        font.add_glyph("o-cy", vec![0x43E], 490.0)?;
        for layer in &mut font.glyph_mut("o-cy")?.layers {
            layer.shapes = vec![Shape::Component(Component::new("o", 0.0, 0.0))];
        }
        Ok(())
    })
    .unwrap();
    let mut t = started(s, "n", "o");
    let before = steps(&t);
    key(&mut t, "G", json!({}));
    press(&mut t, "Groups from Shapes…");
    t.frames(4);
    assert!(reads(&t, "4 glyphs"));
    answer(&mut t, "Create 2 Groups");
    let groups = |name: &str| t.app.session.font().unwrap().glyph(name).unwrap().kern_groups.clone();
    let [letter, copy] = ["o", "o-cy"].map(groups);
    assert!(letter.left.is_some() && letter.right.is_some());
    assert_eq!((copy.left, copy.right), (letter.left, letter.right));
    assert_eq!(steps(&t), before + 1);
}

/// ø is made of o and a stroke. It is no accented form of o that goes along with it, and is compared as other letters are.
#[test]
fn groups_from_shapes_compare_a_letter_made_of_another_one_and_a_stroke() {
    let mut s = font();
    s.edit("a letter", |font| {
        font.add_glyph("oslash", vec![0xF8], 490.0)?;
        Ok(())
    })
    .unwrap();
    s.execute("path.addRectangle", &json!({"glyph": "oslash", "x": 30, "y": 225, "width": 440, "height": 50})).unwrap();
    s.edit("its o", |font| {
        let mut glyph = font.glyph_mut("oslash")?;
        let mut shapes = vec![Shape::Component(Component::new("o", 0.0, 0.0))];
        shapes.extend(glyph.layers.iter().flat_map(|layer| layer.shapes.clone()));
        for layer in &mut glyph.layers {
            layer.shapes = shapes.clone();
        }
        Ok(())
    })
    .unwrap();
    let mut t = started(s, "n", "o");
    key(&mut t, "G", json!({}));
    press(&mut t, "Groups from Shapes…");
    t.frames(4);
    assert!(reads(&t, "4 glyphs"));
    answer(&mut t, "Create 2 Groups");
    let groups = |name: &str| t.app.session.font().unwrap().glyph(name).unwrap().kern_groups.clone();
    let [letter, struck] = ["o", "oslash"].map(groups);
    assert!(letter.left.is_some() && letter.right.is_some());
    assert_eq!((struck.left, struck.right), (letter.left, letter.right));
}

/// All glyphs are boxes that begin at the same place, so each script has one group on the left. beh joins the next letter
/// there at the beginning of a word, so that form is in none; the forms that end a word are free there. On the right those
/// are joined, and have a group beside the one of the free letters.
#[test]
fn groups_from_shapes_offer_hebrew_and_arabic_with_the_forms_that_are_free_there() {
    let mut t = turned("n", "o");
    key(&mut t, "G", json!({}));
    press(&mut t, "Groups from Shapes…");
    t.frames(4);
    assert!(reads(&t, "12 glyphs"));
    answer(&mut t, "Create 7 Groups");
    let left = |name: &str| t.app.session.font().unwrap().glyph(name).unwrap().kern_groups.left.clone();
    let scripts =
        [vec!["n", "o"], vec!["alef-hb", "dalet-hb", "resh-hb"], vec!["alef-ar", "beh-ar", "reh-ar", "reh-ar.fina", "waw-ar", "waw-ar.fina"]];
    let groups = scripts.map(|names| {
        let group = left(names[0]).unwrap();
        assert!(names.iter().all(|name| left(name).as_ref() == Some(&group)), "{names:?}");
        group
    });
    assert!(groups[0] != groups[1] && groups[1] != groups[2] && groups[0] != groups[2], "{groups:?}");
    assert_eq!((left("beh-ar.init"), left("one")), (None, None));
}

/// The large view covers the canvas: a view of a glyph is refused with that reason, and Zoom In is for the large view.
#[test]
fn a_view_of_a_glyph_is_refused_under_the_large_view() {
    let mut t = grouped();
    large(&mut t, "Pairs");
    let why = t.error("engine.execute", json!({"command": "view.setZoom", "params": {"size": 500}}));
    assert!(why.contains("large view"), "{why}");
    run(&mut t, "view.zoomIn", json!({}));
}

/// h gets a foot at its right side, by which it differs from n. A press on it selects it for the bottom row.
#[test]
fn the_overlay_shows_first_what_differs_most() {
    let mut t = grouped();
    run(&mut t, "path.addRectangle", json!({"glyph": "h", "x": 440, "y": 0, "width": 60, "height": 100}));
    let room = large(&mut t, "Overlay");
    assert!(reads(&t, "Difference from n"));
    let of = |t: &mut TestApp, name: &str| called(t, name).into_iter().find(|rect| room.contains(rect.center())).unwrap();
    let (h, n) = (of(&mut t, "h"), of(&mut t, "n"));
    assert!(h.top() == n.top() && h.left() < n.left(), "{h:?} {n:?}");
    let number = |t: &TestApp, cell: Rect| -> f32 {
        let run = t.frames.texts().iter().find(|run| cell.contains(run.rect.center())).unwrap();
        run.text.parse().unwrap()
    };
    assert_eq!(number(&t, n), 0.0);
    // Four fifths of the height are 60 units further in.
    assert!((45.0..60.0).contains(&number(&t, h)));
    click(&mut t, h);
    assert!(reads(&t, "1 selected"));
    press(&mut t, "Remove Glyph from Group");
    assert_eq!((group_of(&t, "h"), group_of(&t, "n").as_deref()), (None, Some("n")));
}

#[test]
fn delete_takes_the_selected_glyph_out_of_the_group_and_leaves_the_pair_on_the_canvas() {
    let mut t = grouped();
    let edge = edge(&mut t);
    let row = left_of(&mut t, edge, "h")[0];
    click(&mut t, row);
    let member = left_of(&mut t, edge, "h").pop().unwrap();
    click(&mut t, member);
    key(&mut t, "Delete", json!({}));
    assert_eq!((group_of(&t, "h"), group_of(&t, "n")), (None, Some("n".to_string())));
    assert_eq!(kern(&t, "n", "o", 0), Some(-30.0));
}

/// n shares its group with h. The popover names that group, which shows in the list, and takes another glyph.
#[test]
fn new_group_opens_the_group_of_a_glyph_that_has_one_and_changes_nothing() {
    let mut t = grouped();
    let before = steps(&t);
    press(&mut t, "New Group");
    let mut take = |name: &str| {
        t.ok("ui.text", json!({ "text": name }));
        t.frames(2);
        key(&mut t, "Return", json!({}));
        t.frames(3);
        (["n", "h", "o"].map(|name| group_of(&t, name)), steps(&t) - before, reads(&t, "n, Group n"))
    };
    let n = Some("n".to_string());
    assert_eq!(take("n"), ([n.clone(), n.clone(), None], 0, true));
    assert_eq!(take("o"), ([n.clone(), n, Some("o".to_string())], 1, false));
}

/// Of the accented forms of o one is in no group and one in the group of H. A new group with o takes the first along, and the
/// window names the other one. It names none that is in the group o goes to.
#[test]
fn an_accented_form_in_another_group_stays_there_and_the_window_names_it() {
    for (to, form, message) in [("New Group", "o", Some("Still in other groups: odieresis")), ("Add Glyph to Group", "H", None)] {
        let mut s = font();
        s.edit("accented forms", |font| {
            for (name, code) in [("oacute", 0xF3), ("odieresis", 0xF6)] {
                font.add_glyph(name, vec![code], 490.0)?;
                for layer in &mut font.glyph_mut(name)?.layers {
                    layer.shapes = vec![Shape::Component(Component::new("o", 0.0, 0.0))];
                }
            }
            Ok(())
        })
        .unwrap();
        let mut t = started(s, "n", "o");
        run(&mut t, "kerning.setRightGroup", json!({"glyphs": ["H", "odieresis"], "group": "H"}));
        key(&mut t, "G", json!({}));
        press(&mut t, "Right side");
        let before = steps(&t);
        press(&mut t, to);
        t.ok("ui.text", json!({ "text": "o" }));
        t.frames(2);
        key(&mut t, "Return", json!({}));
        t.frames(3);
        let groups = ["o", "oacute", "odieresis"].map(|name| group_of(&t, name).unwrap_or_default());
        assert_eq!((groups, steps(&t)), ([form.to_string(), form.to_string(), "H".to_string()], before + 1), "{to}");
        let told = said(&mut t);
        assert_eq!(told.as_str().filter(|told| told.starts_with("Still in")), message, "{to}: {told}");
    }
}

#[test]
fn return_takes_a_glyph_in_the_list_of_new_group_which_stays_open_for_the_next() {
    let mut t = grouped();
    press(&mut t, "New Group");
    for name in ["o", "H"] {
        t.ok("ui.text", json!({ "text": name }));
        t.frames(2);
        key(&mut t, "Return", json!({}));
        t.frames(3);
    }
    assert_eq!((group_of(&t, "o"), group_of(&t, "H")), (Some("o".to_string()), Some("o".to_string())));
    assert!(found(&mut t, "Find glyph").is_some());
}

/// Copy Groups from Font says how many glyphs get other groups, and copies them in one step. The pairs stay.
#[test]
fn groups_are_copied_from_another_open_font_in_one_step() {
    let mut t = started(font(), "n", "o");
    run(&mut t, "kerning.setPair", json!({"left": "n", "right": "o", "value": -30}));
    let mut other = font().font().unwrap().clone();
    for name in ["n", "h"] {
        other.glyph_mut(name).unwrap().kern_groups.right = Some("n".into());
    }
    t.app.session.add_document(other, None).unwrap();
    run(&mut t, "document.activate", json!({"index": 0}));
    key(&mut t, "G", json!({}));
    let dots = called(&mut t, "Panel Menu").into_iter().min_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    click(&mut t, dots);
    press(&mut t, "Copy Groups from Font…");
    t.frames(4);
    assert!(reads(&t, "2 glyphs change"));
    let before = steps(&t);
    answer(&mut t, "Copy");
    let grouped = ["n", "h"].map(|name| group_of(&t, name));
    assert_eq!(grouped, [Some("n".to_string()), Some("n".to_string())]);
    assert_eq!((kern(&t, "n", "o", 0), steps(&t)), (Some(-30.0), before + 1));
}

/// While a weight shows that takes its kerning from another one, the groups are copied all the same, and the pairs that are
/// asked for go where it takes them from.
#[test]
fn groups_and_pairs_are_copied_while_a_linked_weight_shows() {
    let mut s = font();
    s.edit("link", |font| {
        let masters = Arc::make_mut(&mut font.masters);
        masters[1].params.0.push(Param::new(LINK_WITH_FIRST_MASTER, Plist::Bool(true)));
        Ok(())
    })
    .unwrap();
    let mut t = started(s, "n", "o");
    let mut other = font().font().unwrap().clone();
    other.glyph_mut("n").unwrap().kern_groups.right = Some("n".into());
    let regular = other.masters[0].id.clone();
    Arc::make_mut(&mut other.kerning).ltr.set(&regular, "n", "o", -50.0);
    t.app.session.add_document(other, None).unwrap();
    run(&mut t, "document.activate", json!({"index": 0}));
    chord(&mut t, "2");
    key(&mut t, "G", json!({}));
    let dots = called(&mut t, "Panel Menu").into_iter().min_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    click(&mut t, dots);
    press(&mut t, "Copy Groups from Font…");
    t.frames(4);
    press(&mut t, "Copy pairs too");
    answer(&mut t, "Copy");
    assert_eq!((group_of(&t, "n").as_deref(), kern(&t, "n", "o", 0)), (Some("n"), Some(-50.0)));
}

/// Two weights of the other font stand where this one does, and neither has its name: one is picked before the pairs come.
#[test]
fn a_master_is_picked_where_several_go_with_the_one_that_shows() {
    let mut t = started(font(), "n", "o");
    let mut other = font().font().unwrap().clone();
    let place = other.masters[0].location.clone();
    for (master, name) in Arc::make_mut(&mut other.masters).iter_mut().zip(["Low", "High"]) {
        (master.name, master.location) = (name.into(), place.clone());
    }
    let first = other.masters[0].id.clone();
    Arc::make_mut(&mut other.kerning).ltr.set(&first, "n", "o", -50.0);
    t.app.session.add_document(other, None).unwrap();
    run(&mut t, "document.activate", json!({"index": 0}));
    key(&mut t, "G", json!({}));
    let dots = called(&mut t, "Panel Menu").into_iter().min_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    click(&mut t, dots);
    press(&mut t, "Copy Groups from Font…");
    t.frames(4);
    assert!(!reads(&t, "Choose a master"), "the groups come from the whole font");
    press(&mut t, "Copy pairs too");
    assert!(reads(&t, "Choose a master"));
    answer(&mut t, "Master");
    pick_row(&mut t, "Low");
    assert!(!reads(&t, "Choose a master"));
    answer(&mut t, "Copy");
    assert_eq!(kern(&t, "n", "o", 0), Some(-50.0));
}
