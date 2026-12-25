//! What the window says of the pairs that go with a group.
#![allow(clippy::unwrap_used)]

use egui::PointerButton;
use serde_json::{Value, json};

use crate::places::testing::{drag, font, go, key, press, rect, said, steps};
use crate::testing::TestApp;

/// n and h share their right side, and H has a group of its own; both groups are kerned with o.
fn grouped() -> TestApp {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = font();
    t.frames(2);
    for (glyphs, group, value) in [(vec!["n", "h"], "n", -30), (vec!["H"], "H", -70)] {
        for (command, params) in [
            ("kerning.setRightGroup", json!({"glyphs": glyphs, "group": group})),
            ("kerning.setPair", json!({"left": format!("@{group}"), "right": "o", "value": value})),
        ] {
            t.ok("engine.execute", json!({"command": command, "params": params}));
        }
    }
    t.frames(3);
    t
}

fn kerning(t: &TestApp) -> Value {
    serde_json::to_value(&t.app.session.font().unwrap().kerning).unwrap()
}

fn group_of_h(t: &TestApp) -> Option<String> {
    t.app.session.font().unwrap().glyph("H").unwrap().kern_groups.right.clone()
}

/// By a drag in the panel Kerning and by a name typed in the table of Glyphs: the last glyph of a group goes into another
/// one, the window says that the pairs went, and its Undo brings group and pairs back.
#[test]
fn the_window_says_that_the_pairs_of_a_group_went_and_brings_them_back() {
    let by_hand = |t: &mut TestApp| {
        go(t, json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
        key(t, "G", json!({}));
        press(t, "Right side");
        let edge = rect(t, "Delete Group").right() + 12.0;
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let at = |name: &str, last: bool| {
            let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap() as f32;
            let mut named: Vec<egui::Pos2> = all["elements"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["visible"] == true && e["label"] == name && side(e, 2) <= edge)
                .map(|e| egui::pos2((side(e, 0) + side(e, 2)) / 2.0, (side(e, 1) + side(e, 3)) / 2.0))
                .collect();
            named.sort_by(|a, b| a.y.total_cmp(&b.y));
            if last { *named.last().unwrap() } else { *named.first().unwrap() }
        };
        // The glyph stands under the list, the row of n and h names the other glyph.
        drag(t, PointerButton::Primary, at("H", true), at("h", false));
    };
    let by_name = |t: &mut TestApp| {
        go(t, json!({"place": "glyphs", "show": {"title": "Some", "names": ["H", "h", "n", "o"]}}));
        press(t, "Table");
        press(t, "H Right group: H");
        press(t, "H Right group: H");
        t.ok("ui.text", json!({"text": "n"}));
        key(t, "Return", json!({}));
        t.frames(3);
    };
    type Way<'a> = &'a dyn Fn(&mut TestApp);
    let ways: [(&str, Way); 2] = [("by hand", &by_hand), ("by name", &by_name)];
    for (way, moves) in ways {
        let mut t = grouped();
        let (was, before) = (kerning(&t), steps(&t));
        moves(&mut t);
        assert_eq!((group_of_h(&t).as_deref(), steps(&t)), (Some("n"), before + 1), "{way}");
        assert!(!kerning(&t).to_string().contains("@MMK_L_H"), "{way}: no pair names a group without glyphs");
        assert_eq!(said(&mut t), json!("Group H is gone, with its 1 pair. Undo brings them back."), "{way}");
        t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
        t.frames(3);
        assert_eq!((group_of_h(&t).as_deref(), kerning(&t), steps(&t)), (Some("H"), was, before), "{way}");
    }
}
