//! Dialogs and panels in windows of the operating system, over the stand-in for the window system.

use egui::{Event, Key, Modifiers, PointerButton, Rect, Vec2, ViewportId, WindowLevel, pos2, vec2};
use serde_json::{Value, json};

use super::onto;
use crate::app::export_results::{Group, Row};
use crate::testing::native::NativeApp;

const COMMAND: Modifiers =
    Modifiers { alt: false, ctrl: !cfg!(target_os = "macos"), shift: false, mac_cmd: cfg!(target_os = "macos"), command: true };

/// Runs `command`, a form's as its menu row does, and returns the one window it opened.
fn opened(t: &mut NativeApp, command: &str, params: Value) -> ViewportId {
    let before = t.windows();
    let method = if command.starts_with("glyph.") { "ui.menu.invoke" } else { "engine.execute" };
    t.ok(method, json!({"command": command, "params": params}));
    t.frames(4);
    let new: Vec<ViewportId> = t.windows().into_iter().filter(|id| !before.contains(id)).collect();
    assert_eq!(new.len(), 1, "{command} opens one window");
    new[0]
}

fn names(t: &NativeApp, id: ViewportId, name: &str) -> bool {
    t.window(id, |window| window.tree.as_ref().is_some_and(|tree| tree.keys().into_iter().any(|key| tree.name_of(key) == Some(name))))
}

fn fonts(t: &NativeApp) -> usize {
    t.app.session.documents().len()
}

/// Settings opens in a window of its own; Keyboard Shortcuts opens inside it and not under it; Close closes Settings and
/// not the font.
#[test]
fn settings_is_a_window_and_holds_keyboard_shortcuts() {
    let mut t = NativeApp::places();
    let settings = opened(&mut t, "app.settings", json!({}));
    assert!(t.app.dialogs.modal, "the font waits, though the dialog is in another window");
    t.ok("engine.execute", json!({"command": "settings.editShortcuts", "params": {}}));
    t.frames(4);
    assert_eq!(t.windows(), vec![settings]);
    assert!(names(&t, settings, "Keyboard Shortcuts"));
    t.ok("engine.execute", json!({"command": "settings.editShortcuts", "params": {"open": false}}));
    t.frames(4);
    assert!(!t.app.view.settings.shortcuts.open);
    assert_eq!(t.windows(), vec![settings], "Settings stays");
    t.press(settings, Key::W, COMMAND);
    assert!(t.windows().is_empty() && !t.app.view.settings.open);
    assert!(!t.app.dialogs.modal);
    assert_eq!(fonts(&t), 1);
}

/// A form has a window in both windows of the app; Escape and Close leave it, the font stays open, and the next form
/// shows.
#[test]
fn a_form_is_a_window_that_escape_and_close_leave() {
    let windows: [fn() -> NativeApp; 2] = [NativeApp::new, NativeApp::places];
    for window in windows {
        let mut t = window();
        for (key, modifiers) in [(Key::Escape, Modifiers::NONE), (Key::W, COMMAND), (Key::Escape, Modifiers::NONE)] {
            let form = opened(&mut t, "glyph.addGlyphs", json!({}));
            assert!(t.app.dialogs.modal);
            t.press(form, key, modifiers);
            assert!(t.windows().is_empty(), "{key:?}");
            assert_eq!(t.ok("ui.dialog.inspect", json!({}))["open"], false);
            assert_eq!(fonts(&t), 1);
        }
    }
}

/// Close pressed in the main window while a form waits in its own does not close the font behind it.
#[test]
fn close_leaves_the_font_open_while_a_form_waits() {
    let mut t = NativeApp::new();
    opened(&mut t, "glyph.addGlyphs", json!({}));
    t.focus(ViewportId::ROOT);
    t.ok("ui.key", json!({"key": "W", "cmd": true}));
    t.frames(4);
    assert_eq!((t.windows().len(), fonts(&t)), (1, 1));
}

/// A panel of the window with places is a window above the main one; the font is worked on beside it. Undo in it is the
/// font's, Escape and Close are its own.
#[test]
fn a_panel_is_a_window_beside_the_font() {
    let mut t = NativeApp::places();
    let glyphs = |t: &NativeApp| t.app.session.font().unwrap().glyphs.len();
    let before = glyphs(&t);
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "A.alt"}}));
    let panel = opened(&mut t, "window.glyphInfo", json!({}));
    assert_eq!(t.window(panel, |w| w.level), Some(WindowLevel::AlwaysOnTop));
    assert!(!t.app.dialogs.modal, "nothing waits for it");
    assert_eq!(glyphs(&t), before + 1);
    t.press(panel, Key::Z, COMMAND);
    assert_eq!(glyphs(&t), before, "Undo reaches the font");
    t.press(panel, Key::Escape, Modifiers::NONE);
    assert!(t.windows().is_empty(), "Escape closes it");
    let panel = opened(&mut t, "window.glyphInfo", json!({}));
    t.press(panel, Key::W, COMMAND);
    assert!(t.windows().is_empty(), "Close closes it");
    assert_eq!(fonts(&t), 1);
}

/// Escape leaves the search of Font Info, and the next one closes its window.
#[test]
fn escape_leaves_an_empty_search_and_then_closes_the_window() {
    let mut t = NativeApp::places();
    let info = opened(&mut t, "font.info", json!({}));
    let pos = t.window(info, |window| {
        let tree = window.tree.as_ref().unwrap();
        let field = tree.keys().into_iter().find(|key| tree.name_of(*key) == Some("Search all fields")).unwrap();
        tree.bounds_of(field).unwrap().center()
    });
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.window_frame(info, vec![Event::PointerMoved(pos), button(true)]);
    t.window_frame(info, vec![button(false)]);
    t.frames(2);
    t.press(info, Key::Escape, Modifiers::NONE);
    assert_eq!(t.windows(), vec![info], "the first one leaves the field");
    t.press(info, Key::Escape, Modifiers::NONE);
    assert!(t.windows().is_empty(), "the second one closes the window");
}

/// A window opens wholly on its screen: one too far out moves in, one larger than the screen gets its size.
#[test]
fn a_window_goes_onto_its_screen() {
    let screen = Rect::from_min_size(pos2(1440.0, 25.0), vec2(1440.0, 875.0));
    let at = |x: f32, y: f32, wide: f32, high: f32| Rect::from_min_size(pos2(x, y), vec2(wide, high));
    assert_eq!(onto(at(1786.0, 144.0, 1405.0, 500.0), screen), Some(at(1475.0, 144.0, 1405.0, 500.0)));
    assert_eq!(onto(at(1400.0, 0.0, 2000.0, 1000.0), screen), Some(screen));
    assert_eq!(onto(at(1500.0, 30.0, 400.0, 300.0), screen), None);
}

/// A wide window one works beside comes wholly onto a small screen and stays there, though craft sends such a window back
/// to its kept place in every frame.
#[test]
fn a_wide_window_stays_on_a_small_screen() {
    let mut t = NativeApp::on_a_screen();
    let text = "a drawing that does not go with the others ".repeat(4);
    let results = &mut t.app.view.export_results;
    results.rows = vec![Row { group: Group::Error, subject: "n".into(), text, target: None }];
    results.serial += 1;
    let window = opened(&mut t, "file.exportResults", json!({}));
    t.frames(20);
    let (place, screen) = (t.place(window), t.ctx.content_rect());
    assert!(place.width() > screen.width() * (1.0 - super::TOOL_CORNER.x), "too narrow to reach over the edge: {place}");
    assert!(screen.expand(1.0).contains_rect(place), "{place}");
}

/// A panel comes back where it was left and as large as it was; a form where it was left, as large as its content is.
#[test]
fn windows_come_back_where_they_were_left() {
    let mut t = NativeApp::places();
    for (command, keeps_size) in [("window.glyphInfo", true), ("glyph.addGlyphs", false)] {
        let window = opened(&mut t, command, json!({}));
        let first = t.place(window);
        assert!(first.min.x > 0.0 && first.min.y > 0.0, "{command} opens over the main window: {first}");
        let moved = egui::Rect::from_min_size(first.min + Vec2::splat(30.0), first.size() + vec2(120.0, 90.0));
        t.put(window, moved);
        t.press(window, Key::Escape, Modifiers::NONE);
        assert!(t.windows().is_empty());
        let window = opened(&mut t, command, json!({}));
        let again = t.place(window);
        let size = if keeps_size { moved.size() } else { first.size() };
        assert!(again.min.distance(moved.min) < 1.0 && (again.size() - size).length() < 2.0, "{command}: {again} after {moved}");
        t.press(window, Key::Escape, Modifiers::NONE);
    }
}
