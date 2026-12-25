//! Dialogs and panels in windows of the operating system, over the stand-in for the window system.

use std::time::{Duration, Instant};

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::overlay;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2, ViewportId, WindowLevel, pos2, vec2};
use glyphcraft_host::agents::Saved;
use serde_json::{Value, json};

use super::onto;
use crate::app::export_results::{Group, Row};
use crate::control::agents::Agents;
use crate::control::agents_tests::Folder;
use crate::dialogs::prefs::table::Page;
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

/// Settings opens in a window of its own; Keyboard Shortcuts is a section of it, not a window or a dialog beside it; Close
/// closes Settings and not the font.
#[test]
fn settings_is_a_window_and_holds_keyboard_shortcuts() {
    let mut t = NativeApp::places();
    let settings = opened(&mut t, "app.settings", json!({}));
    assert!(t.app.dialogs.modal, "the font waits, though the dialog is in another window");
    // The list of sections names them all; this button stands only in the section.
    assert!(!names(&t, settings, "Import…"));
    t.ok("engine.execute", json!({"command": "settings.editShortcuts", "params": {"command": "edit.undo"}}));
    t.frames(4);
    assert_eq!(t.windows(), vec![settings]);
    assert_eq!(t.app.view.settings.section, "shortcuts");
    assert!(names(&t, settings, "Import…"));
    assert!(!t.app.view.settings.shortcuts.open, "no dialog of its own");
    t.ok("engine.execute", json!({"command": "settings.editShortcuts", "params": {"open": false}}));
    t.frames(4);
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

/// craft measures the rows of this dialog too low before they show. Its window gets what it lacks, and its last row is whole.
#[test]
fn a_window_that_opened_too_low_gets_the_height_it_lacks() {
    let mut t = NativeApp::on_a_screen();
    let window = opened(&mut t, "dialog.open", json!({"dialog": "dialog.statusDefinitions"}));
    t.frames(30);
    let (last, ok) = (bounds(&t, window, "Add Status"), bounds(&t, window, "OK"));
    assert!(last.bottom() + 4.0 <= ok.top(), "{last} over {ok}");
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

/// Where the control `name` is in the OS window `id`.
fn bounds(t: &NativeApp, id: ViewportId, name: &str) -> Rect {
    t.window(id, |window| {
        let tree = window.tree.as_ref().unwrap();
        let key = tree.keys().into_iter().find(|key| tree.name_of(*key) == Some(name)).unwrap_or_else(|| panic!("no `{name}`"));
        tree.bounds_of(key).unwrap()
    })
}

fn middle(t: &NativeApp, id: ViewportId, name: &str) -> Pos2 {
    bounds(t, id, name).center()
}

fn click(t: &mut NativeApp, id: ViewportId, pos: Pos2) {
    let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.window_frame(id, vec![Event::PointerMoved(pos), button(true)]);
    t.window_frame(id, vec![button(false)]);
    t.frames(2);
}

/// Cancel and OK stand inside the window of Settings on every section, at the size it opens at and at the least one;
/// OK keeps a change and Cancel takes it back.
#[test]
fn settings_keeps_its_buttons_inside_the_window() {
    let mut t = NativeApp::places();
    let start = |t: &NativeApp| t.app.session.settings().get("start.showAtLaunch").unwrap().as_bool().unwrap();
    for least in [false, true] {
        for (button, keeps) in [("OK", true), ("Cancel", false)] {
            let window = opened(&mut t, "app.settings", json!({}));
            if least {
                t.put(window, Rect::from_min_size(Pos2::ZERO, vec2(360.0, 280.0)));
            }
            let seen = Rect::from_min_size(Pos2::ZERO, t.place(window).size());
            for page in Page::ALL {
                t.ok("engine.execute", json!({"command": "app.settings", "params": {"section": page.id()}}));
                for name in ["Cancel", "OK"] {
                    let at = bounds(&t, window, name);
                    assert!(seen.contains_rect(at), "{page:?}: {name} at {at:?} is outside {seen:?}");
                }
            }
            let before = start(&t);
            t.ok("engine.execute", json!({"command": "settings.set", "params": {"id": "start.showAtLaunch", "value": !before}}));
            let at = middle(&t, window, button);
            click(&mut t, window, at);
            t.frames(4);
            assert!(t.windows().is_empty(), "{button} closes the window");
            assert_eq!(start(&t), before != keeps, "{button}");
        }
    }
}

/// Windows one works beside, each with a field: Escape leaves the field and the next one closes the window. The key of
/// the search opens it from the field, and the window waits until it closes.
#[test]
fn escape_and_the_key_of_the_search_in_a_field_of_a_window_beside_the_font() {
    for (command, field) in [("font.info", "Find field"), ("dialog.actions", "Search Actions")] {
        let mut t = NativeApp::places();
        let window = opened(&mut t, command, json!({}));
        let at = middle(&t, window, field);
        click(&mut t, window, at);
        t.press(window, Key::K, COMMAND);
        let searches = |t: &mut NativeApp, on: bool| std::mem::replace(&mut t.app.places.as_mut().unwrap().search.open, on);
        assert!(searches(&mut t, true), "{command}: the search opens");
        assert!(t.windows().is_empty(), "{command}: nothing lies over it");
        searches(&mut t, false);
        t.frames(4);
        assert_eq!(t.windows().len(), 1, "{command}: the window is back");

        let window = t.windows()[0];
        let at = middle(&t, window, field);
        click(&mut t, window, at);
        t.press(window, Key::Escape, Modifiers::NONE);
        assert_eq!(t.windows().len(), 1, "{command}: the first Escape leaves the field");
        t.press(window, Key::Escape, Modifiers::NONE);
        assert!(t.windows().is_empty(), "{command}: the second one closes the window");
    }
}

/// The middle of the control `name`. Its label beside it has the same name and is not as wide.
fn control(t: &NativeApp, id: ViewportId, name: &str) -> Pos2 {
    t.window(id, |window| {
        let tree = window.tree.as_ref().unwrap();
        let named = tree.keys().into_iter().filter(|key| tree.name_of(*key) == Some(name)).filter_map(|key| tree.bounds_of(key));
        named.max_by(|a, b| a.width().total_cmp(&b.width())).unwrap_or_else(|| panic!("no `{name}`")).center()
    })
}

/// Save and Quit are the font's also while Font Info has the keyboard, and take with them what is typed there and not entered.
/// While a dialog waits for an answer Save does nothing.
#[test]
fn save_and_quit_in_font_info_take_what_is_typed() {
    let file = std::env::temp_dir().join(format!("glyphcraft-ui-save-beside-{}.glyphcraft", std::process::id()));
    let mut t = NativeApp::places();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": file, "strict": false}}));
    t.frames(4);
    let state = |t: &NativeApp| (t.app.session.font().unwrap().family_name.clone(), t.app.session.active().unwrap().modified());
    let before = state(&t).0;
    assert_eq!(state(&t), (before.clone(), false));

    let window = opened(&mut t, "font.info", json!({"page": "names"}));
    let write = |t: &mut NativeApp, text: &str| {
        let at = control(t, window, "Family name");
        click(t, window, at);
        t.press(window, Key::A, COMMAND);
        t.window_frame(window, vec![Event::Text(text.into())]);
        t.frames(2);
    };
    write(&mut t, "Harbor");
    assert_eq!(state(&t), (before, false), "nothing is entered yet");
    t.press(window, Key::S, COMMAND);
    t.frames(4);
    assert_eq!(state(&t), ("Harbor".into(), false), "entered, then saved");
    let mut saved = glyphcraft_engine::Session::new();
    saved.execute("file.open", &json!({"path": file})).unwrap();
    assert_eq!(saved.font().unwrap().family_name, "Harbor");

    write(&mut t, "Haven");
    t.press(window, Key::Q, COMMAND);
    t.frames(2);
    assert!(t.app.closing.is_open(), "Quit asks about the name");
    assert_eq!(state(&t), ("Haven".into(), true));
    t.ok("engine.execute", json!({"command": "window.closePrompt", "params": {"answer": "cancel"}}));
    let back = |t: &NativeApp| t.windows() == [window] && t.focused() == window;
    for _ in 0..90 {
        if back(&t) && !t.app.closing.is_open() {
            break;
        }
        t.frame();
    }
    t.frames(20);
    assert!(back(&t), "the window has the keyboard again: {:?}, {:?}", t.windows(), t.focused());
    for pressed in [true, false] {
        t.window_frame(window, vec![Event::Key { key: Key::W, physical_key: Some(Key::W), pressed, repeat: false, modifiers: COMMAND }]);
    }
    t.frames(3);
    assert!(t.windows().is_empty(), "Close is for the window");
    assert_eq!(fonts(&t), 1);

    let settings = opened(&mut t, "app.settings", json!({}));
    t.press(settings, Key::S, COMMAND);
    t.frames(4);
    assert_eq!(state(&t), ("Haven".into(), true), "Settings waits, so nothing is saved");
    std::fs::remove_file(&file).unwrap();
}

/// Who goes to the main window right after a question stays there, though Font Info had the keyboard before it.
#[test]
fn a_press_in_the_main_window_after_a_question_keeps_the_keyboard_there() {
    let mut t = NativeApp::places();
    t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "A.alt"}}));
    let window = opened(&mut t, "font.info", json!({"page": "names"}));
    t.focus(window);
    t.press(window, Key::Q, COMMAND);
    t.frames(2);
    assert!(t.app.closing.is_open());
    t.ok("engine.execute", json!({"command": "window.closePrompt", "params": {"answer": "cancel"}}));
    for _ in 0..90 {
        if t.focused() == window {
            break;
        }
        t.frame();
    }
    assert_eq!(t.focused(), window, "the window has the keyboard again");
    t.focus(ViewportId::ROOT);
    click(&mut t, ViewportId::ROOT, pos2(640.0, 760.0));
    t.frames(60);
    assert_eq!(t.focused(), ViewportId::ROOT);
}

/// Cut and Cmd+Delete in the window of an opened panel act on its selected rows and not on the glyphs chosen in the main
/// window.
#[test]
fn cut_and_delete_in_a_window_reach_its_rows() {
    let mut t = NativeApp::places();
    let run = |t: &mut NativeApp, command: &str, params: Value| t.ok("engine.execute", json!({"command": command, "params": params}));
    run(&mut t, "font.instance.add", json!({}));
    let at = t.app.session.font().unwrap().instances.len() - 1;
    let keys = ["fileName", "Filter"];
    for (name, value) in keys.into_iter().zip(["Sample", "RemoveOverlap"]) {
        run(&mut t, "font.customParameters.add", json!({"scope": "instance", "targets": [at], "name": name, "value": value}));
    }
    run(&mut t, "glyph.newGlyph", json!({"name": "A.alt"}));
    let held = |t: &NativeApp| {
        let font = t.app.session.font().unwrap();
        (font.instances[at].params.0.len(), font.glyphs.len())
    };
    let (rows, glyphs) = held(&t);
    let panel = opened(&mut t, "font.info", json!({"tab": "exports"}));
    run(&mut t, "font.info.exports.select", json!({"instances": [at]}));
    for (nth, key) in keys.into_iter().enumerate() {
        t.app.view.font_view.selected = vec!["A.alt".into()];
        run(&mut t, "font.info.rows.select", json!({"scope": "instance", "rows": [{"kind": "param", "key": key}]}));
        t.focus(panel);
        if nth == 0 {
            // The system gives Cut as an event of its own and not as a key.
            t.window_frame(panel, vec![Event::Cut]);
            t.frames(3);
        } else {
            t.press(panel, Key::Delete, COMMAND);
        }
        assert_eq!(held(&t), (rows - nth - 1, glyphs), "{key}");
        assert_eq!(t.windows(), vec![panel], "{key}: nothing is asked about glyphs");
    }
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

/// Puts `rows` into Export Results, as an export that reported them does.
fn report(t: &mut NativeApp, rows: Vec<Row>) {
    let results = &mut t.app.view.export_results;
    results.rows = rows;
    results.serial += 1;
}

fn problem(subject: &str, text: &str) -> Row {
    Row { group: Group::Error, subject: subject.into(), text: text.into(), target: None }
}

/// A wide window one works beside comes wholly onto a small screen and stays there, though craft sends such a window back
/// to its kept place in every frame.
#[test]
fn a_wide_window_stays_on_a_small_screen() {
    let mut t = NativeApp::on_a_screen();
    report(&mut t, vec![problem("n", "a drawing that does not go with the others")]);
    let window = opened(&mut t, "file.exportResults", json!({}));
    let (first, screen) = (t.place(window), t.ctx.content_rect());
    // Pushed over the edge by the person, and closed there.
    t.put(window, Rect::from_min_size(first.min, vec2(screen.width() * 0.95, first.height())));
    t.press(window, Key::Escape, Modifiers::NONE);
    assert!(t.windows().is_empty());
    let window = opened(&mut t, "file.exportResults", json!({}));
    t.frames(20);
    let place = t.place(window);
    assert!(place.width() > screen.width() * (1.0 - super::TOOL_CORNER.x), "too narrow to reach over the edge: {place}");
    assert!(screen.expand(1.0).contains_rect(place), "{place}");
}

/// Texts of any length wrap in Export Results: the window keeps the size it opens at, and its buttons stay in view.
#[test]
fn long_texts_wrap_in_export_results() {
    let path = format!("/{}.ufo", "a-folder-with-a-long-name/".repeat(12));
    let words = "the letters do not go together ".repeat(10).trim_end().to_string();
    let letters = "Aringacute".repeat(12);
    for (subject, text) in [("n", path.as_str()), ("n", words.as_str()), (letters.as_str(), "differs"), (letters.as_str(), path.as_str())] {
        let mut t = NativeApp::on_a_screen();
        report(&mut t, vec![problem(subject, text)]);
        let window = opened(&mut t, "file.exportResults", json!({}));
        t.frames(20);
        let size = t.place(window).size();
        assert!((size - vec2(640.0, 360.0)).length() < 2.0, "{size} for {subject}: {text}");
        let inside = Rect::from_min_size(Pos2::ZERO, size);
        for name in [subject, text] {
            let cell = bounds(&t, window, name);
            assert!(cell.left() >= 0.0 && cell.right() <= size.x, "{cell} in {size}: {name}");
            assert!(name.len() < 100 || cell.height() > 40.0, "more than one line: {cell}: {name}");
        }
        for button in ["Show", "Copy All"] {
            assert!(inside.contains_rect(bounds(&t, window, button)), "{button} is in view for {subject}: {text}");
        }
    }
}

/// The window of Simplify Path is as small as its one slider asks.
#[test]
fn simplify_path_opens_small() {
    let mut t = NativeApp::on_a_screen();
    let nodes = json!([{"x": 0, "y": 0}, {"x": 100, "y": 0}, {"x": 50, "y": 90}]);
    t.app.session.execute("glyph.newGlyph", &json!({"name": "n"})).ok();
    t.app.session.execute("path.addPath", &json!({"glyph": "n", "nodes": nodes})).unwrap();
    let window = opened(&mut t, "dialog.open", json!({"dialog": "dialog.simplifyPath", "params": {"glyph": "n"}}));
    t.frames(20);
    let size = t.place(window).size();
    assert!(size.x < 400.0 && size.y < 200.0, "{size}");
}

/// The labels of a row of fields stand beside them, also the longest one.
#[test]
fn fields_in_a_row_stand_on_one_line() {
    let rows: [(&str, Value, &[&str]); 3] = [
        ("smartGlyph.showSettings", json!({"glyph": "A"}), &["Minimum", "Maximum"]),
        ("dialog.autoKern", json!({}), &["Target Gap", "Smallest Value", "Round To"]),
        ("dialog.removeKerningPairs", json!({}), &["Smaller Than", "Exceptions Within"]),
    ];
    for (command, params, labels) in rows {
        let mut t = NativeApp::on_a_screen();
        t.ok("engine.execute", json!({"command": "smartGlyph.addProperty", "params": {"glyph": "A", "name": "Width"}}));
        let before = t.windows();
        t.ok("engine.execute", json!({"command": command, "params": params}));
        t.frames(10);
        let window = t.windows().into_iter().find(|id| !before.contains(id)).unwrap_or_else(|| panic!("{command} opens a window"));
        let heights: Vec<f32> = labels.iter().map(|label| middle(&t, window, label).y).collect();
        assert!(heights.iter().all(|y| (y - heights[0]).abs() < 3.0), "{command}: {labels:?} at {heights:?}");
    }
}

/// A window at the size of its content grows with it, once, and stays on its screen; what the person made larger stays.
#[test]
fn a_window_grows_with_its_content() {
    let mut t = NativeApp::on_a_screen();
    let add = |t: &mut NativeApp, name: &str| {
        t.ok("engine.execute", json!({"command": "smartGlyph.addProperty", "params": {"glyph": "A", "name": name}}));
        t.frames(10);
    };
    add(&mut t, "Width");
    let window = opened(&mut t, "smartGlyph.showSettings", json!({"glyph": "A"}));
    t.frames(10);
    let first = t.place(window);
    for name in ["Height", "Slant", "Depth"] {
        add(&mut t, name);
    }
    let (grown, screen) = (t.place(window), t.ctx.content_rect());
    assert!(grown.height() > first.height() + 60.0, "{first} to {grown}");
    assert!(screen.expand(1.0).contains_rect(grown), "{grown}");
    let inside = Rect::from_min_size(Pos2::ZERO, grown.size());
    for button in ["+", "Close"] {
        assert!(inside.contains_rect(bounds(&t, window, button)), "{button} is in view");
    }
    t.put(window, Rect::from_min_size(grown.min, grown.size() + vec2(40.0, 90.0)));
    let larger = t.place(window);
    add(&mut t, "Bend");
    assert_eq!(t.place(window).size(), larger.size(), "there is room left");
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

/// The keys of `text`, each with what it types.
fn typed(text: &str) -> Vec<Event> {
    let one = |c: char| {
        let key = Key::from_name(&c.to_ascii_uppercase().to_string()).unwrap();
        let event = |pressed| Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE };
        [event(true), Event::Text(c.into()), event(false)]
    };
    text.chars().flat_map(one).collect()
}

/// What is typed from the command that opens a window until the window has the keyboard is its field's, and nothing behind
/// it takes a letter for a key. Font Info opens without the keyboard in a field: there it is dropped.
#[test]
fn what_is_typed_while_a_window_opens_goes_into_its_field() {
    let mut wrong = Vec::new();
    for (command, holds) in
        [("dialog.actions", Some("pen")), ("glyph.addGlyphs", Some("pen")), ("glyph.addComponent", Some("pen")), ("font.info", None)]
    {
        for waits in [1, 40] {
            let mut t = NativeApp::gated();
            t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit", "glyph": "A"}}));
            t.frames(4);
            let steps = |t: &NativeApp| t.app.session.active().unwrap().history.undo.len();
            let state = |t: &NativeApp| (steps(t), t.app.view.tool, t.app.places.as_ref().unwrap().first.place);
            let before = state(&t);
            let window = opened(&mut t, command, json!({}));
            t.window_frame(ViewportId::ROOT, typed("pe"));
            t.frames(waits);
            t.window_frame(ViewportId::ROOT, typed("n"));
            if state(&t) != before {
                wrong.push(format!("{command}, {waits}: {before:?} became {:?}", state(&t)));
            }
            t.focus(window);
            t.frames(20);
            if state(&t) != before {
                wrong.push(format!("{command}, {waits}, in the window: {before:?} became {:?}", state(&t)));
            }
            let field = t.window(window, |w| w.tree.as_ref().and_then(|tree| tree.value_of(tree.focused_key()).map(str::to_string)));
            if holds.is_some() && field.as_deref() != holds {
                wrong.push(format!("{command}, {waits}: the field holds {field:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A name typed in New Folder replaces the one it offers, typed while its window opens or once the window has the keyboard.
#[test]
fn a_name_typed_in_the_window_of_new_folder_replaces_the_one_it_offers() {
    for early in [true, false] {
        let mut t = NativeApp::gated();
        let window = opened(&mut t, "dialog.open", json!({"command": "fontView.addFilterFolder"}));
        assert_eq!(value(&t, window, "Name").as_deref(), Some("New Folder"));
        if early {
            t.window_frame(ViewportId::ROOT, typed("pen"));
        }
        t.focus(window);
        t.frames(20);
        if !early {
            t.window_frame(window, typed("pen"));
            t.frames(4);
        }
        assert_eq!(value(&t, window, "Name").as_deref(), Some("pen"), "early: {early}");
    }
}

/// The middle of the control `name` of the main window whose role begins with `role`.
fn in_main(t: &mut NativeApp, name: &str, role: &str) -> Pos2 {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let is = |e: &&Value| e["label"] == name && e["role"].as_str().is_some_and(|r| r.starts_with(role)) && e["rect"].is_array();
    let found = all["elements"].as_array().unwrap().iter().find(is).unwrap_or_else(|| panic!("no `{name}`"));
    let at: Vec<f32> = found["rect"].as_array().unwrap().iter().map(|n| n.as_f64().unwrap() as f32).collect();
    Rect::from_min_max(pos2(at[0], at[1]), pos2(at[2], at[3])).center()
}

/// A window chosen from a menu opens once the menu has faded: craft would lift the fading menu over it and then give the
/// keyboard to the main window.
#[test]
fn a_window_chosen_from_a_menu_opens_after_the_menu_has_faded() {
    let mut t = NativeApp::places();
    let file = in_main(&mut t, "File", "menuItem");
    click(&mut t, ViewportId::ROOT, file);
    t.frames(20);
    let row = in_main(&mut t, "Font Info", "menuItem");
    let menu: Vec<egui::Id> = overlay::open_popups(&t.ctx).into_iter().map(|(id, ..)| id).collect();
    assert!(!menu.is_empty(), "the menu is open");
    t.take_commands();
    let button = |pressed| Event::PointerButton { pos: row, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.window_frame(ViewportId::ROOT, vec![Event::PointerMoved(row), button(true)]);
    t.window_frame(ViewportId::ROOT, vec![button(false)]);
    let mut faded = 0;
    for _ in 0..60 {
        if menu.iter().any(|id| overlay::entry(&t.ctx, *id).is_some_and(|entry| entry.exiting)) {
            faded += 1;
            assert!(t.windows().is_empty(), "nothing opens over the menu that fades");
        }
        t.frame();
    }
    assert!(faded > 0, "the menu fades");
    assert_eq!(t.windows().len(), 1, "the window opens");
    let taken = t.take_commands().iter().any(|(id, command)| *id == ViewportId::ROOT && matches!(command, egui::ViewportCommand::Focus));
    assert!(!taken, "the main window does not take the keyboard back");
}

/// What the control `name` of the window `id` holds.
fn value(t: &NativeApp, id: ViewportId, name: &str) -> Option<String> {
    t.window(id, |window| {
        let tree = window.tree.as_ref()?;
        tree.keys().into_iter().filter(|key| tree.name_of(*key) == Some(name)).find_map(|key| tree.value_of(key).map(str::to_string))
    })
}

/// The list of rules opens with a search, which finds the rules that have no room in the small window.
#[test]
fn the_search_in_the_list_of_rules_finds_one() {
    let mut t = NativeApp::on_a_screen();
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "glyphs"}}));
    t.frames(4);
    let new = in_main(&mut t, "New Smart Set…", "");
    click(&mut t, ViewportId::ROOT, new);
    t.frames(20);
    let window = *t.windows().first().expect("New Smart Set opens in a window");
    t.focus(window);
    let at = middle(&t, window, "Property");
    click(&mut t, window, at);
    t.frames(20);
    assert!(names(&t, window, "Find Property"));
    t.window_frame(window, typed("pairs"));
    t.frames(4);
    t.press(window, Key::Enter, Modifiers::NONE);
    assert_eq!(value(&t, window, "Property").as_deref(), Some("Kerning pairs"));
}

/// The list of layers stays inside the window of Smart Glyph Settings, which is high enough for several of them.
#[test]
fn several_layers_show_in_smart_glyph_settings() {
    const LAYERS: usize = 12;
    let mut t = NativeApp::on_a_screen();
    for nth in 0..LAYERS {
        let params = json!({"glyphs": ["A"], "name": format!("Version {nth}")});
        t.ok("engine.execute", json!({"command": "layers.addBackupLayer", "params": params}));
    }
    let window = opened(&mut t, "smartGlyph.showSettings", json!({"glyph": "A", "tab": "layers"}));
    t.frames(30);
    let at = middle(&t, window, "Layer");
    click(&mut t, window, at);
    t.frames(20);
    let inside = Rect::from_min_size(Pos2::ZERO, t.place(window).size());
    let whole = |name: &str| names(&t, window, name) && inside.contains_rect(bounds(&t, window, name));
    let shown = (0..LAYERS).filter(|nth| whole(&format!("Version {nth}"))).count();
    assert!(shown >= 5, "{shown} of {LAYERS} layers show");
}

/// The middle of the list `name` that stands at `value`. The caption over the list has the same name, and its own words as its
/// value.
fn list_at(t: &NativeApp, id: ViewportId, name: &str, value: &str) -> Pos2 {
    t.window(id, |window| {
        let tree = window.tree.as_ref().unwrap();
        let is = |key: &_| tree.name_of(*key) == Some(name) && tree.value_of(*key) == Some(value);
        let key = tree.keys().into_iter().find(is).unwrap_or_else(|| panic!("no list `{name}` at `{value}`"));
        tree.bounds_of(key).unwrap().center()
    })
}

/// The list Source of Assign Background shows every source inside the low window of that dialog.
#[test]
fn every_source_shows_in_assign_background() {
    let mut t = NativeApp::on_a_screen();
    let window = opened(&mut t, "dialog.open", json!({"command": "path.assignBackground", "params": {"glyphs": ["A"]}}));
    t.frames(20);
    let list = list_at(&t, window, "Source", "This Font");
    click(&mut t, window, list);
    t.frames(20);
    assert!(names(&t, window, "Find"), "the list opens");
    let inside = Rect::from_min_size(Pos2::ZERO, t.place(window).size());
    for source in ["This Font", "The File Below"] {
        let at = bounds(&t, window, source);
        assert!(inside.contains_rect(at), "{source}: {at} in {inside}");
    }
    let file = middle(&t, window, "The File Below");
    click(&mut t, window, file);
    t.frames(8);
    assert_eq!(t.ok("ui.dialog.inspect", json!({}))["fields"][0]["value"], "file");
}

/// The list Pixels of Bitmap Strikes shows all it offers inside the low window of that dialog, over its field.
#[test]
fn every_depth_shows_in_bitmap_strikes() {
    let mut t = NativeApp::on_a_screen();
    let window = opened(&mut t, "dialog.open", json!({"command": "bitmap.setStrikes", "params": {}}));
    t.frames(20);
    let list = list_at(&t, window, "Pixels", "Black and White");
    click(&mut t, window, list);
    t.frames(20);
    let inside = Rect::from_min_size(Pos2::ZERO, t.place(window).size());
    for depth in ["Black and White", "4 Grays", "16 Grays", "256 Grays"] {
        let at = bounds(&t, window, depth);
        assert!(inside.contains_rect(at), "{depth}: {at} in {inside}");
    }
    let last = middle(&t, window, "256 Grays");
    click(&mut t, window, last);
    t.frames(8);
    let fields = t.ok("ui.dialog.inspect", json!({}))["fields"].clone();
    let depth = fields.as_array().unwrap().iter().find(|field| field["id"] == "depth").cloned();
    assert_eq!(depth.unwrap()["value"], "8");
}

/// No list of a dialog, with a search or without one, meets an id twice as it opens, while it is open and as its rows get
/// fewer: egui would paint a warning over them.
#[test]
fn no_list_of_a_dialog_uses_an_id_twice() {
    for (command, params, name, stands_at, other) in [
        ("path.assignBackground", json!({"glyphs": ["A"]}), "Source", "This Font", "The File Below"),
        ("bitmap.setStrikes", json!({}), "Pixels", "Black and White", "4 Grays"),
    ] {
        let mut t = NativeApp::on_a_screen();
        t.ctx.options_mut(|options| options.warn_on_id_clash = true);
        let window = opened(&mut t, "dialog.open", json!({"command": command, "params": params}));
        t.focus(window);
        t.frames(20);
        let list = list_at(&t, window, name, stands_at);
        click(&mut t, window, list);
        t.frames(20);
        assert!(names(&t, window, other), "{command}: the list opens");
        if names(&t, window, "Find") {
            t.window_frame(window, typed("file"));
            t.frames(8);
            assert!(names(&t, window, other) && !names(&t, window, stands_at), "{command}: the search finds one row");
        }
        let clashes = t.window(window, |window| window.clashes.clone());
        assert!(clashes.is_empty(), "{command}: {clashes:?}");
    }
}

/// The Layers tab opens at the layer the glyph shows and not at its first one.
#[test]
fn smart_glyph_settings_open_at_the_layer_that_shows() {
    let mut t = NativeApp::places();
    t.ok("engine.execute", json!({"command": "layers.addBackupLayer", "params": {"glyphs": ["A"]}}));
    let layer = t.app.session.font().unwrap().glyph("A").unwrap().layers.last().unwrap().id.clone();
    t.app.view.layers.layers.insert("A".into(), layer.clone());
    t.app.view.layers.item = None;
    let open = CommandRef::with_params("smartGlyph.showSettings", json!({"glyph": "A"}));
    crate::shell::commands::run(&mut t.app, &open).unwrap();
    assert_eq!(t.app.view.components.smart_glyph.as_ref().and_then(|view| view.layer.clone()), Some(layer));
}

/// Under X11 a tooltip in a window beside the font would take the keyboard, close, and open again without end.
#[cfg(target_os = "linux")]
#[test]
fn tooltips_are_off_over_a_window_beside_the_font() {
    let mut t = NativeApp::places();
    let window = opened(&mut t, "dialog.actions", json!({"command": "filter.roundCorners"}));
    t.ok("engine.execute", json!({"command": "dialog.actions", "params": {"add": true}}));
    t.frames(4);
    // Asked for by a request, the trees of the windows are no sign of a screen reader, for which hints stay on.
    t.ok("ui.elements", json!({}));
    let step = middle(&t, window, "1. Round Corners");
    for frame in 0..90 {
        t.window_frame(window, vec![Event::PointerMoved(step + vec2((frame % 2) as f32, 0.0))]);
        assert!(!t.app.tooltips.show, "after {frame} frames");
    }
}

/// The person goes on in the main window while Settings hold what an agent typed there, by its title or by a click right into
/// it: the agent's text is not entered, then or later.
#[test]
fn what_an_agent_typed_in_settings_is_not_entered_from_another_window() {
    const SAVE_TO: &str = "Folder agents can save to";
    for title in [true, false] {
        let folder = Folder::new(if title { "by-title" } else { "by-click" });
        let dir = folder.at("settings");
        let mut t = NativeApp::gated();
        t.app.control.agents = Some(Agents::new(Some(dir.clone()), None, &t.ctx).with_default_folder(folder.at("agents")));
        let settings = opened(&mut t, "app.settings", json!({"section": "agents"}));
        t.focus(settings);
        t.frames(8);
        let switch = middle(&t, settings, "Let AI agents use this window");
        click(&mut t, settings, switch);
        let end = Instant::now() + Duration::from_secs(20);
        while t.app.control.roots.is_none() {
            assert!(Instant::now() < end, "the server starts");
            t.frame();
            std::thread::sleep(Duration::from_millis(2));
        }
        let before = Saved::read(&dir);
        assert!(before.consent);

        let field = |t: &mut NativeApp| {
            let all = t.ok("ui.elements", json!({"limit": 2000}));
            all["elements"].as_array().unwrap().iter().find(|e| e["label"] == SAVE_TO).unwrap_or_else(|| panic!("{all}")).clone()
        };
        let id = field(&mut t)["id"].clone();
        t.ok("ui.click", json!({"element": id}));
        t.frames(8);
        t.ok("ui.text", json!({"text": "/"}));
        t.frames(8);
        assert_eq!(field(&mut t)["value"], "/", "it stands there");

        if title {
            t.focus(ViewportId::ROOT);
        }
        click(&mut t, ViewportId::ROOT, pos2(640.0, 400.0));
        t.frames(8);
        assert_eq!(Saved::read(&dir), before, "by title: {title}");
        t.focus(settings);
        let other = middle(&t, settings, "Control Port");
        click(&mut t, settings, other);
        t.frames(8);
        assert_eq!(Saved::read(&dir), before, "by title: {title}, later");
    }
}
