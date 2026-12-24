//! The menu bar at the top of the window with places.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::menu::Node;
use craft::ui::menu::bar;
use craft::ui::testing::input::key_press;
use egui::{Event, Key, Modifiers, vec2};
use serde_json::json;

use super::tests::{on_a_mac, row_shows};
use crate::places::testing::{element, go, rect, started, title};
use crate::testing::TestApp;

/// The titles of all menus, in order.
fn menus(t: &TestApp) -> Vec<String> {
    t.app.catalog.menu.menus.iter().map(|menu| menu.title.clone()).collect()
}

/// What the first row of the menu `at` says.
fn first_row(t: &TestApp, at: usize) -> String {
    let label = |node: &Node| match node {
        Node::Item(item) => Some(item.label.clone()),
        Node::Submenu { label, .. } => Some(label.clone()),
        _ => None,
    };
    t.app.catalog.menu.menus[at].children.iter().find_map(label).unwrap()
}

fn click(t: &mut TestApp, id: &str) {
    t.ok("ui.click", json!({"element": id}));
    t.frames(6);
}

/// Presses `key` and lets it go.
fn tap(t: &mut TestApp, key: Key, modifiers: Modifiers) {
    t.frame_with(vec![key_press(key, modifiers)]);
    t.frame_with(vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }]);
    t.frames(6);
}

/// The titles the bar shows, and what stands for the rest: `…`, or `Menu` for all of them.
fn shown(t: &mut TestApp) -> (Vec<String>, Option<String>) {
    let all = menus(t);
    let titles = all.iter().filter(|name| title(t, name).is_some()).cloned().collect();
    let elements = t.ok("ui.elements", json!({"limit": 1000}));
    let rest = elements["elements"].as_array().unwrap().iter().find(|e| e["label"] == "…" || e["label"] == "Menu");
    (titles, rest.map(|e| e["id"].as_str().unwrap().to_string()))
}

#[test]
fn every_menu_opens_from_its_title_and_a_row_runs() {
    let mut t = started();
    for (at, name) in menus(&t).into_iter().enumerate() {
        let id = title(&mut t, &name).unwrap_or_else(|| panic!("no title {name}"));
        click(&mut t, &id);
        let row = first_row(&t, at);
        assert!(bar::is_open(&t.frames.ctx) && row_shows(&mut t, &row), "{name}: {row}");
        tap(&mut t, Key::Escape, Modifiers::NONE);
        assert!(!bar::is_open(&t.frames.ctx), "{name}");
    }
    let left = |t: &TestApp| t.app.places.as_ref().unwrap().pane_shows(true);
    assert!(left(&t));
    let view = title(&mut t, "View").unwrap();
    click(&mut t, &view);
    let row = element(&mut t, "Left Pane");
    click(&mut t, &row);
    assert!(!left(&t) && !bar::is_open(&t.frames.ctx));
}

/// However a menu was opened, one Escape closes it and the place has the keyboard: a letter goes there and opens no
/// other menu.
#[test]
fn escape_in_a_menu_gives_the_keyboard_to_the_place() {
    for way in ["pointer", "F10"] {
        let mut t = started();
        go(&mut t, json!({"place": "glyphs"}));
        match way {
            "pointer" => {
                let file = title(&mut t, "File").unwrap();
                click(&mut t, &file);
            }
            _ => {
                tap(&mut t, Key::F10, Modifiers::NONE);
                assert!(bar::is_focused(&t.frames.ctx) && !bar::is_open(&t.frames.ctx));
                tap(&mut t, Key::ArrowDown, Modifiers::NONE);
            }
        }
        assert!(bar::is_open(&t.frames.ctx), "{way}");
        tap(&mut t, Key::Escape, Modifiers::NONE);
        assert!(!bar::is_open(&t.frames.ctx) && !bar::is_focused(&t.frames.ctx), "{way}");
        for key in [Key::O, Key::Enter] {
            tap(&mut t, key, Modifiers::NONE);
        }
        let first = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
        assert_eq!((first["place"].clone(), first["glyph"].clone()), (json!("edit"), json!("o")), "{way}");
    }
}

/// Alt held over the canvas and let go, or pressed with a letter, leaves the keyboard in the place: the next key is a
/// tool's.
#[test]
fn alt_leaves_the_keyboard_in_the_place() {
    for letter in [None, Some(Key::F)] {
        let mut t = started();
        go(&mut t, json!({"place": "edit", "glyph": "n"}));
        tap(&mut t, Key::V, Modifiers::NONE);
        assert_eq!(t.app.view.tool, "select");
        let at = t.frames.ctx.content_rect().center();
        t.frame_with(vec![Event::PointerMoved(at), Event::ModifiersChanged(Modifiers::ALT)]);
        t.frame_with(vec![Event::PointerMoved(at + vec2(12.0, 8.0))]);
        if let Some(key) = letter {
            tap(&mut t, key, Modifiers::ALT);
        }
        t.frame_with(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        t.frames(4);
        assert!(!bar::is_open(&t.frames.ctx) && !bar::is_focused(&t.frames.ctx), "{letter:?}");
        tap(&mut t, Key::P, Modifiers::NONE);
        assert!(!bar::is_open(&t.frames.ctx), "{letter:?}");
        assert_eq!(t.app.view.tool, "draw", "{letter:?}");
    }
}

/// The row stands over the places and takes its height from the window; on a Mac there is none.
#[test]
fn the_places_stand_under_the_menus_and_alone_on_a_mac() {
    let mut t = started();
    let file = |t: &mut TestApp| title(t, "File");
    assert!(file(&mut t).is_some());
    let under = rect(&mut t, "Marks").center().y;
    on_a_mac(&mut t);
    assert!(file(&mut t).is_none());
    let alone = rect(&mut t, "Marks").center().y;
    assert!(under - alone > 20.0, "{under} and {alone}");
    // egui's cursor starts at minus infinity in a line from the right; the row must not count from there.
    t.right_to_left = true;
    t.frames(3);
    assert!(rect(&mut t, "Marks").is_finite());
}

/// What does not fit is in "…", in either direction: every menu can be reached at every width.
#[test]
fn every_menu_can_be_reached_in_a_narrow_window() {
    let mut wrong = Vec::new();
    for (width, right_to_left) in [(640.0, false), (1180.0, false), (640.0, true), (1180.0, true)] {
        let mut t = started();
        t.right_to_left = right_to_left;
        t.frames.window(vec2(width, 760.0));
        t.frames(4);
        let case = format!("{width} wide, {}", if right_to_left { "right to left" } else { "left to right" });
        let all = menus(&t);
        let (titles, rest) = shown(&mut t);
        assert_eq!(titles[..], all[..titles.len()], "{case}");
        let ids: Vec<String> = titles.iter().map(|name| title(&mut t, name).unwrap()).collect();
        let elements = t.ok("ui.elements", json!({"limit": 1000}));
        let edges = |id: &String| {
            let e = elements["elements"].as_array().unwrap().iter().find(|e| e["id"] == id.as_str()).unwrap();
            (e["rect"][0].as_f64().unwrap(), e["rect"][2].as_f64().unwrap())
        };
        let edges: Vec<(f64, f64)> = ids.iter().map(edges).collect();
        // Half a point is no more than the rounding of a line that is measured from the right.
        if edges.iter().any(|(left, right)| *left < -0.5 || *right > f64::from(width) + 0.5) {
            wrong.push(format!("{case}: outside the window: {:?}", titles.iter().zip(&edges).collect::<Vec<_>>()));
        }
        if edges.windows(2).any(|pair| (pair[0].0 > pair[1].0) != right_to_left) {
            wrong.push(format!("{case}: not in order: {:?}", titles.iter().zip(&edges).collect::<Vec<_>>()));
        }
        if titles.len() == all.len() {
            assert!(rest.is_none(), "{case}: all fit, and there is one more title");
            continue;
        }
        click(&mut t, &rest.unwrap_or_else(|| panic!("{case}: nothing holds the rest of {all:?}")));
        for name in &all[titles.len()..] {
            if !row_shows(&mut t, name) {
                wrong.push(format!("{case}: no {name}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A control that runs twice in a pass acts twice at a click. egui tells of it in the window, in a test as in a build for
/// development.
#[test]
fn no_control_runs_twice_in_a_pass() {
    let mut twice = Vec::new();
    for (width, native) in [(640.0, false), (1180.0, false), (640.0, true), (1180.0, true)] {
        let mut t = started();
        if native {
            on_a_mac(&mut t);
        }
        t.frames.ctx.options_mut(|options| options.warn_on_id_clash = true);
        t.frames.window(vec2(width, 760.0));
        for place in crate::places::PLACES {
            go(&mut t, json!({"place": place.id}));
            for _ in 0..4 {
                t.frame();
                if let Some(run) = t.frames.texts().iter().find(|run| run.text.contains("use of widget ID")) {
                    twice.push(format!("{} at {width}, Mac: {native}: {} at {:?}", place.id, run.text, run.rect));
                    break;
                }
            }
        }
    }
    assert!(twice.is_empty(), "{twice:#?}");
}
