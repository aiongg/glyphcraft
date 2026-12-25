//! The window from right to left, as in Arabic and Hebrew (docs/decisions/0011-interface-languages.md, "From the right").
//! Each test acts in the window from the left too: what one does there is the same, seen in a mirror, or not mirrored where
//! the left is that of a letter.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::BTreeMap;

use egui::{PointerButton, Pos2, Rect, pos2, vec2};
use serde_json::{Value, json};

use super::testing::{drag, found, go, key, pinch, press, rect, sides, started, written};
use crate::testing::{SCREEN, TestApp};

/// `t` as it reads from the right, or as it is.
fn reads(mut t: TestApp, from_right: bool) -> TestApp {
    t.right_to_left = from_right;
    t.frames(6);
    t
}

fn held(t: &TestApp) -> String {
    t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false).to_string()
}

fn click(t: &mut TestApp, at: Pos2) {
    t.ok("ui.click", json!({"x": at.x, "y": at.y}));
    t.frames(4);
}

/// The place `id` with four letters in its grid when it is Glyphs, with a feature that has a rule when it is Features, and with
/// its findings counted when it is Export.
fn place(id: &str, from_right: bool) -> TestApp {
    let mut t = started();
    if id == "features" {
        t.ok("engine.execute", json!({"command": "font.features.addFeature", "params": {"tag": "ss01", "code": "sub n by o;"}}));
    }
    let show = json!({"title": "Some", "names": ["H", "h", "n", "o"]});
    go(&mut t, if id == "glyphs" { json!({"place": id, "glyph": "n", "show": show}) } else { json!({"place": id, "glyph": "n"}) });
    if id == "features" {
        wait_for(&mut t, "n → o");
    }
    if id == "release" {
        wait_for(&mut t, "Show Checks");
    }
    reads(t, from_right)
}

/// Runs frames until an element whose name starts with `name` shows: the code of a feature is read, and a font checked, on
/// another thread.
fn wait_for(t: &mut TestApp, name: &str) {
    for _ in 0..1000 {
        t.frame();
        if has(t, name) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no `{name}`");
}

fn has(t: &mut TestApp, name: &str) -> bool {
    !t.ok("ui.elements", json!({"prefix": name, "limit": 1}))["elements"].as_array().unwrap().is_empty()
}

/// The left pane is the first one: from the right it stands at the right. Its edge follows the pointer.
#[test]
fn the_panes_change_sides_and_their_edges_go_with_the_pointer() {
    for from_right in [false, true] {
        let mut t = reads(started(), from_right);
        for (left, name) in [(true, "Width of the left pane"), (false, "Width of the right pane")] {
            let width = |t: &TestApp| {
                let first = &t.app.places.as_ref().unwrap().window.first;
                if left { first.left.width } else { first.right.width }
            };
            let (edge, before) = (rect(&mut t, name).center(), width(&t));
            let at_the_left = left != from_right;
            assert_eq!(edge.x < SCREEN[0] / 2.0, at_the_left, "{name}, from the right: {from_right}");
            let inwards = if at_the_left { 40.0 } else { -40.0 };
            drag(&mut t, PointerButton::Primary, edge, edge + vec2(inwards, 0.0));
            assert!((width(&t) - before - 40.0).abs() <= 2.0, "{name}, from the right: {from_right}: {before} to {}", width(&t));
            let stands = rect(&mut t, name).center();
            assert!((stands.x - edge.x - inwards).abs() <= 2.0, "{name}, from the right: {from_right}: {edge} to {stands}");
        }
    }
}

/// The second place stands after the first one, and the line between them follows the pointer.
#[test]
fn the_second_place_stands_after_the_first_one() {
    for from_right in [false, true] {
        let mut t = started();
        go(&mut t, json!({"place": "edit", "second": true}));
        let mut t = reads(t, from_right);
        let name = "Divider";
        let share = |t: &TestApp| t.app.places.as_ref().unwrap().window.share;
        let (line, before) = (rect(&mut t, name).center(), share(&t));
        let to = if from_right { 60.0 } else { -60.0 };
        drag(&mut t, PointerButton::Primary, line, line + vec2(to, 0.0));
        assert!(share(&t) > before, "from the right: {from_right}: the second place gets the room");
        let stands = rect(&mut t, name).center();
        assert!((stands.x - line.x - to).abs() <= 2.0, "from the right: {from_right}: {line} to {stands}");
    }
}

/// A press at the words one sees does what they say: a set at the side, a letter of the grid under its name.
#[test]
fn a_press_takes_what_is_drawn_there() {
    for from_right in [false, true] {
        let mut t = place("glyphs", from_right);
        let cell = rect(&mut t, "o");
        assert!(written(&t, cell).iter().any(|text| text == "o"), "the name stands in the cell");
        click(&mut t, cell.center());
        assert_eq!(held(&t), "o", "from the right: {from_right}");
        let set = t.frames.texts().iter().find(|run| run.text == "Lowercase").unwrap().rect;
        assert_eq!(set.center().x > SCREEN[0] / 2.0, from_right);
        click(&mut t, set.center());
        assert!(found(&mut t, "Remove Filter: Lowercase").is_some(), "from the right: {from_right}");
    }
}

/// The letters of the grid stand in the order one reads. An arrow leads to the letter on its side, and a drag selects what
/// lies under it.
#[test]
fn the_grid_is_read_and_walked_as_it_stands() {
    for from_right in [false, true] {
        let mut t = place("glyphs", from_right);
        let cells = ["H", "h", "n", "o"].map(|name| rect(&mut t, name));
        for next in cells.windows(2) {
            assert_eq!(next[1].center().x < next[0].center().x, from_right, "{cells:?}");
        }
        click(&mut t, cells[1].center());
        assert_eq!(held(&t), "h");
        key(&mut t, "ArrowLeft", json!({}));
        assert_eq!(held(&t), if from_right { "n" } else { "H" });
        key(&mut t, "ArrowRight", json!({}));
        assert_eq!(held(&t), "h");

        // From under the second letter up into the third one.
        let from = pos2(cells[1].center().x, cells[1].bottom() + 40.0);
        drag(&mut t, PointerButton::Primary, from, cells[2].center());
        let mut selected = t.app.view.font_view.selected.clone();
        selected.sort();
        assert_eq!(selected, ["h", "n"], "from the right: {from_right}");
    }
}

/// The columns of the table turn, but the left side of a letter stays at the left of its right one, and so do its groups.
#[test]
fn the_table_keeps_the_sides_of_a_letter() {
    for from_right in [false, true] {
        let mut t = place("glyphs", from_right);
        press(&mut t, "Table");
        let mut head = |name: &str| rect(&mut t, &format!("Sort by {name}")).center().x;
        assert_eq!(head("Unicode") < head("Name"), from_right);
        assert_eq!(head("Left") < head("Width"), from_right);
        assert!(head("Left") < head("Right"), "from the right: {from_right}");
        press(&mut t, "n Left: 50");
        press(&mut t, "n Left: 50");
        t.ok("ui.text", json!({"text": "70"}));
        key(&mut t, "Return", json!({}));
        t.frames(3);
        assert_eq!(sides(&t, "n", 0).0, 70.0, "from the right: {from_right}");
    }
}

/// On the canvas nothing turns: the left side of a letter is at its left, an arrow gives it room to the right, and so does a
/// drag there.
#[test]
fn the_left_side_of_a_letter_stays_at_its_left() {
    for from_right in [false, true] {
        let mut t = started();
        go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "n", "side": "left"}));
        let mut t = reads(t, from_right);
        let (left, right) = (rect(&mut t, "Left of n"), rect(&mut t, "Right of n"));
        assert!(left.center().x < right.center().x, "from the right: {from_right}: {left} {right}");
        let before = sides(&t, "n", 0);
        key(&mut t, "ArrowRight", json!({}));
        assert_eq!(sides(&t, "n", 0), (before.0 + 1.0, before.1 + 1.0), "from the right: {from_right}");
        // The run of arrow presses is over, and the letter large.
        t.frames(60);
        pinch(&mut t, left.center(), 4.0);
        let (left, right) = (rect(&mut t, "Left of n"), rect(&mut t, "Right of n"));
        let from = pos2(left.left() + 0.25 * (right.right() - left.left()), left.top() - 40.0);
        drag(&mut t, PointerButton::Primary, from, from + vec2(30.0, 0.0));
        let after = sides(&t, "n", 0);
        assert!(after.0 > before.0 + 1.0 && after.1 > before.1 + 1.0, "from the right: {from_right}: {before:?} {after:?}");
    }
}

/// What one can press, by its id: its name and where it stands.
fn controls(t: &mut TestApp) -> BTreeMap<String, (String, Rect)> {
    const ROLES: [&str; 12] = [
        "button",
        "checkBox",
        "comboBox",
        "link",
        "multilineTextInput",
        "radioButton",
        "searchInput",
        "slider",
        "spinButton",
        "switch",
        "tab",
        "textInput",
    ];
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let one = |e: &Value| {
        let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(e["rect"].clone()).ok()?;
        let shows = e["visible"] == true && e["window"] == "main" && ROLES.contains(&e["role"].as_str()?);
        let name = format!("{} `{}`", e["role"].as_str()?, e["label"].as_str()?);
        shows.then(|| (e["id"].as_str().unwrap().to_string(), (name, Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)))))
    };
    all["elements"].as_array().unwrap().iter().filter_map(one).collect()
}

/// [`controls`] once they are the same for some frames: a place fills in what it works out on other threads.
fn at_rest(t: &mut TestApp) -> BTreeMap<String, (String, Rect)> {
    let (mut now, mut same) = (controls(t), 0);
    for _ in 0..100 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        t.frames(2);
        let next = controls(t);
        same = if next == now { same + 1 } else { 0 };
        now = next;
        if same == 5 {
            break;
        }
    }
    now
}

/// A place as the test below opens it: its name, its id and the controls to press in it.
type View = (&'static str, &'static str, &'static [&'static str]);

const VIEWS: [View; 10] = [
    ("Start", "start", &[]),
    ("Glyphs, the grid", "glyphs", &[]),
    ("Glyphs, the table", "glyphs", &["Table"]),
    ("Edit", "edit", &[]),
    ("Marks", "marks", &[]),
    ("Features", "features", &[]),
    ("Features, a rule", "features", &["Add Rule"]),
    ("Masters", "weights", &[]),
    ("Proof", "proof", &[]),
    ("Export", "release", &[]),
];

/// What names a side, by a part of its name, with the view it is in: the two change places in the mirror, so that the first one
/// is at the left of the second in every language.
const SIDES: &[(&str, &str, &str)] = &[
    ("Glyphs, the grid", "`Left sidebearing", "`Right sidebearing"),
    ("Glyphs, the table", "`Left sidebearing", "`Right sidebearing"),
    ("Glyphs, the table", "`Sort by Left", "`Sort by Right"),
    ("Glyphs, the table", " Left:", " Right:"),
    ("Glyphs, the table", " Left group:", " Right group:"),
    ("Edit", "`Left sidebearing", "`Right sidebearing"),
    ("Edit", "`Flip Horizontal", "`Flip Vertical"),
];

/// What does not turn, by the start of its name, with the view it is in: it moves along with the room between the panes. The
/// canvas and the row of weights are left out by where they stand.
const STAYS: &[(&str, &str)] = &[
    // The numbers under the letter at each master, from light to bold.
    ("Masters", "button `Left "),
    ("Masters", "button `Width "),
    ("Masters", "button `Right "),
];

/// The name in front of its value, as in "n Left: 50".
fn head(name: &str) -> &str {
    name.split_inclusive(':').next().unwrap_or(name)
}

/// The head of the name of the control on the other side of `name` in `view`.
fn other_side(view: &str, name: &str) -> Option<String> {
    let head = head(name);
    let of_view = SIDES.iter().filter(|(of, ..)| *of == view);
    of_view
        .flat_map(|(_, one, other)| [(one, other), (other, one)])
        .find(|(one, _)| head.contains(**one))
        .map(|(one, other)| head.replace(*one, other))
}

/// What does not turn whatever stands there: the row of weights, and in Edit the canvas.
fn still(t: &TestApp, id: &str) -> [Option<Rect>; 2] {
    let weights_row = t.app.places.as_ref().unwrap().weights_row;
    [weights_row, (id == "edit").then_some(t.app.view.canvas.rect)]
}

/// Where the grip of a pane stands from the left edge of the window. One that is not there is a fault of the view `at`.
fn grip(t: &mut TestApp, name: &str, at: &str, faults: &mut Vec<String>) -> Option<f32> {
    if !has(t, name) {
        faults.push(format!("{at}: no `{name}`"));
        return None;
    }
    Some(rect(t, name).center().x)
}

/// Every control stands where it stands from the left, seen in a mirror, and none on another one that it leaves free there.
#[test]
fn every_place_from_the_right_is_the_one_from_the_left_in_a_mirror() {
    let mut faults = Vec::new();
    for (width, height) in [(1440.0, 900.0), (1180.0, 760.0)] {
        for (view, id, presses) in VIEWS {
            let at = format!("{view}, {width} wide");
            let mut t = place(id, false);
            t.frames.screen(vec2(width, height));
            t.frames(4);
            // A control that is not there is a fault of this view and hides none of the others.
            for name in presses {
                if has(&mut t, name) {
                    press(&mut t, name);
                } else {
                    faults.push(format!("{at}: no `{name}` to press"));
                }
            }
            // One window turns around: a line of Edit has an id that no other window gives.
            let from_left = at_rest(&mut t);
            let stays = STAYS.iter().any(|(of, _)| *of == view);
            // The left end of the room between the panes, which change places.
            let begins = if stays { grip(&mut t, "Width of the left pane", &at, &mut faults) } else { None };
            let still_left = still(&t, id);
            let mut t = reads(t, true);
            let from_right = at_rest(&mut t);
            let ends = if stays { grip(&mut t, "Width of the right pane", &at, &mut faults) } else { None };
            let moves = begins.zip(ends).map(|(begins, ends)| vec2(ends - begins, 0.0));
            let still_right = still(&t, id);
            if from_left.len() != from_right.len() {
                faults.push(format!("{at}: {} controls from the left and {} from the right", from_left.len(), from_right.len()));
            }
            let mut both = Vec::new();
            for (key, (name, right)) in &from_right {
                let left = match from_left.get(key) {
                    Some((_, left)) => left,
                    None => {
                        let Some((_, left)) = from_left.values().find(|(other, _)| other == name) else {
                            faults.push(format!("{at}: {name} is not there from the left"));
                            continue;
                        };
                        faults.push(format!("{at}: {name} has another id from the left"));
                        left
                    }
                };
                let in_room = |(from_left, from_right): (Rect, Rect)| from_left.contains(left.center()) && from_right.contains(right.center());
                if still_left.into_iter().zip(still_right).filter_map(|(left, right)| left.zip(right)).any(in_room) {
                    both.push((name, *left, *right));
                    continue;
                }
                if let Some(room) = moves.filter(|_| STAYS.iter().any(|(of, start)| *of == view && name.starts_with(start))) {
                    both.push((name, *left, *right));
                    let by = right.min - left.min;
                    if (by - room).abs().max_elem() > 2.0 {
                        faults.push(format!("{at}: {name} moves by {by:?} and its room by {room:?}"));
                    }
                    continue;
                }
                // The control whose place it has in the mirror: itself, or the one of the other side in the same line.
                let left = match other_side(view, name) {
                    None => left,
                    Some(other) => {
                        let beside = |(name, at): &&(String, Rect)| head(name) == other && (at.top() - left.top()).abs() <= 2.0;
                        let Some((_, left)) = from_left.values().find(beside) else {
                            faults.push(format!("{at}: {name} has no `{other}` beside it from the left"));
                            continue;
                        };
                        left
                    }
                };
                both.push((name, *left, *right));
                let mirrored = Rect::from_min_max(pos2(width - left.right(), left.top()), pos2(width - left.left(), left.bottom()));
                let off = (right.min - mirrored.min).abs().max((right.max - mirrored.max).abs());
                if off.max_elem() > 2.0 {
                    faults.push(format!("{at}: {name} stands at {right} and not at {mirrored}"));
                }
            }
            for (i, (name, left, right)) in both.iter().enumerate() {
                for (other, other_left, other_right) in &both[i + 1..] {
                    if right.shrink(1.0).intersects(other_right.shrink(1.0)) && !left.shrink(1.0).intersects(other_left.shrink(1.0)) {
                        faults.push(format!("{at}: {name} at {right} lies on {other} at {other_right}"));
                    }
                }
            }
        }
    }
    assert!(faults.is_empty(), "{} faults:\n{}", faults.len(), faults.join("\n"));
}

/// A popover opens at its button, and inside the window.
#[test]
fn a_menu_opens_at_its_button() {
    for from_right in [false, true] {
        let mut t = place("glyphs", from_right);
        let (screen, button, before) = (Rect::from_min_size(Pos2::ZERO, SCREEN.into()), rect(&mut t, "Display"), controls(&mut t));
        press(&mut t, "Display");
        assert!(has(&mut t, "Show missing glyphs"), "from the right: {from_right}: nothing opened");
        for (name, at) in controls(&mut t).into_iter().filter(|(id, _)| !before.contains_key(id)).map(|(_, control)| control) {
            assert!(screen.contains_rect(at) && at.top() >= button.top(), "from the right: {from_right}: {name} at {at}");
            assert!((at.center().x - button.center().x).abs() < 320.0, "from the right: {from_right}: {name} at {at}, {button}");
        }
    }
}
