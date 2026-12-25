//! The External Changes dialog in the window: what of it is in view.

use egui::{Event, Modifiers, PointerButton, Rect, vec2};
use serde_json::json;

use crate::shell::external_changes::{Item, Line};
use crate::testing::TestApp;

fn item(n: usize) -> Line {
    let label = format!("changed{n:03}");
    Line::Item(Item { key: format!("l:m01:{label}"), accept: json!({ "glyph": label }), glyph: Some(label.clone()), label })
}

/// The labels in view that start with `start`, with their places.
fn in_view(t: &TestApp, start: &str) -> Vec<(String, Rect)> {
    let screen = t.frames.ctx.content_rect();
    let shown = |text: &str, rect: Rect| text.starts_with(start) && screen.contains_rect(rect);
    t.frames.texts().iter().filter(|run| shown(&run.text, run.rect)).map(|run| (run.text.clone(), run.rect)).collect()
}

/// Review… in the question gives a window with the list in it, whatever the number of changes, also in a small main
/// window and with a glyph's text below the list.
#[test]
fn the_review_opens_with_its_list_in_view() {
    for (count, rows) in [(1, 1), (200, 8)] {
        let mut t = TestApp::new();
        t.frames.screen(vec2(1000.0, 700.0));
        t.frames(2);
        let external = &mut t.app.view.extensions.external;
        external.lines = std::iter::once(Line::Header("Layer Regular".into())).chain((0..count).map(item)).collect();
        external.open = true;
        t.frames(4);
        assert!(in_view(&t, "changed0").is_empty(), "the question comes first");
        let external = &mut t.app.view.extensions.external;
        external.reviewing = true;
        external.revision += 1;
        t.frames(4);

        // The column of boxes has the button's words as its heading, so the button is the lowest of them.
        let foot = |t: &TestApp| in_view(t, "Accept Selected").iter().map(|(_, rect)| rect.top()).reduce(f32::max);
        let below = foot(&t).expect("the button is in view");
        let above = in_view(&t, "changed").iter().filter(|(_, rect)| rect.bottom() <= below).count();
        assert!(above >= rows, "{above} of {count} rows above the buttons");

        let external = &mut t.app.view.extensions.external;
        external.text = Some(("changed000".into(), (0..300).map(|n| ("+".into(), format!("line{n:03}"))).collect()));
        external.revision += 1;
        t.frames(4);
        let below = foot(&t).expect("the button stays in view");
        let lines = in_view(&t, "line").iter().filter(|(_, rect)| rect.bottom() <= below).count();
        assert!(lines >= 3, "{lines} lines of the glyph's text");
    }
}

/// Only a row's box says what is taken: a click on the row's words leaves the choice as it is.
#[test]
fn a_click_on_a_change_does_not_untick_the_others() {
    let mut t = TestApp::new();
    t.frames.screen(vec2(1000.0, 700.0));
    t.frames(2);
    let external = &mut t.app.view.extensions.external;
    external.lines = (0..3).map(item).collect();
    external.open = true;
    external.reviewing = true;
    t.frames(4);
    let at = in_view(&t, "changed001").first().expect("the row is in view").1.center();
    let press = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
        t.frame_with(events);
    }
    t.frames(4);
    assert!(t.app.view.extensions.external.unticked.is_empty());
}

/// A press on a row's box unticks it, and the next one ticks it again.
#[test]
fn a_box_is_unticked_and_ticked_again() {
    let mut t = TestApp::new();
    t.frames.screen(vec2(1000.0, 700.0));
    t.frames(2);
    let external = &mut t.app.view.extensions.external;
    external.lines = (0..3).map(item).collect();
    external.open = true;
    external.reviewing = true;
    t.frames(4);
    let second = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let boxes: Vec<_> = all["elements"].as_array().into_iter().flatten().filter(|e| e["role"] == "checkBox").cloned().collect();
        assert_eq!(boxes.len(), 3, "{all}");
        boxes.get(1).cloned().unwrap_or_default()
    };
    for unticked in [vec!["l:m01:changed001"], vec![]] {
        let id = second(&mut t)["id"].clone();
        t.ok("ui.click", json!({"element": id}));
        t.frames(4);
        assert_eq!(t.app.view.extensions.external.unticked.iter().collect::<Vec<_>>(), unticked);
        assert_eq!(second(&mut t)["toggled"] == true, unticked.is_empty());
    }
}
