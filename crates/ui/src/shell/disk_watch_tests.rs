//! The line about a file another program changed.

use std::path::{Path, PathBuf};

use craft::host::{Host, InlineJobs};
use craft::ui::testing::Frames;
use craft::ui::testing::input::key_press;
use glyphcraft_engine::color::AssetStore as _;
use serde_json::Value;

use super::*;
use crate::app::APP;
use crate::dialogs::closing_tests::shows;
use crate::places::testing::{font, press};
use crate::testing::TestApp;

const LINE: &str = "Font.glyphspackage was changed by another program";

/// The app over a font saved in a new folder, whose files are looked at in the frame that asks; `places`: in the window
/// with places.
fn app(name: &str, places: bool) -> (PathBuf, PathBuf, TestApp) {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-watch-{name}-{places}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Font.glyphspackage");
    let mut session = font();
    session.execute("file.saveAs", &json!({"path": path, "strict": false})).unwrap();
    let host = Host::builder(APP).jobs(Arc::new(InlineJobs)).build();
    let mut t = TestApp::over(Frames::new(), GlyphCraftApp::with_edit_tab(session, Arc::new(host)));
    if places {
        t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    }
    t.app.disk_watch = Some(Watch { settle: Duration::ZERO, ..Watch::default() });
    t.frames(4);
    (dir, path, t)
}

/// Another program opens the file, gives `glyph` the width `value` and saves. Within the same moment only another number
/// of digits tells the files apart. On a thread of its own: the app counts what its own thread writes.
fn change(path: &Path, glyph: &str, value: i32) {
    let work = || {
        let mut other = Session::new();
        other.execute("file.open", &json!({"path": path})).unwrap();
        other.execute("spacing.setWidth", &json!({"glyphs": [glyph], "value": value})).unwrap();
        other.execute("file.save", &json!({"strict": false})).unwrap();
    };
    std::thread::scope(|scope| scope.spawn(work).join().unwrap());
}

/// The number of the image and SVG files, one of which is `file` beside the font.
fn files_number(t: &TestApp, file: &str) -> u64 {
    let seen = t.app.session.files_seen();
    seen.exists(file);
    seen.number()
}

/// The window gets the focus back.
fn focus(t: &mut TestApp) {
    t.app.disk_watch.as_mut().unwrap().focused = false;
    t.frames(4);
}

fn told(t: &TestApp) -> bool {
    t.frames.texts().iter().any(|run| run.text.contains(LINE))
}

fn width(t: &TestApp, glyph: &str) -> f64 {
    t.app.session.font().unwrap().glyph(glyph).unwrap().layers[0].width
}

fn set_width(t: &mut TestApp, glyph: &str, value: i32) {
    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": [glyph], "value": value}}));
}

fn save(t: &mut TestApp) {
    t.app.status.clear();
    t.app.sent.push(Msg::run("file.save", json!({"strict": false})));
    t.frames(6);
}

/// In both windows: the change is told in a line, not in a dialog, once for each state of the file, and Take In takes it.
#[test]
fn a_change_from_outside_is_told_in_a_line_and_taken_in() {
    for places in [false, true] {
        let (dir, path, mut t) = app("take", places);
        assert!(!told(&t), "nothing changed yet");
        change(&path, "o", 1234);
        focus(&mut t);
        assert!(told(&t) && !shows(&t), "{places}");
        press(&mut t, "Load Changes");
        assert_eq!(width(&t, "o"), 1234.0, "{places}: {}", t.app.status);
        assert!(!told(&t) && !shows(&t), "{places}");
        focus(&mut t);
        assert!(!told(&t), "{places}: the document has it");

        change(&path, "o", 13000);
        focus(&mut t);
        assert!(told(&t), "{places}: the next change is news");
        press(&mut t, "Close this message");
        focus(&mut t);
        assert!(!told(&t), "{places}: the same state is told once");
        assert_eq!(width(&t, "o"), 1234.0, "{places}: nothing was taken");
        change(&path, "o", 14000);
        focus(&mut t);
        assert!(told(&t), "{places}: another state");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What changed the font's files may have changed those beside it: they are looked at too, while the window keeps the focus.
#[test]
fn the_files_beside_a_font_that_changed_are_looked_at() {
    let (dir, path, mut t) = app("beside", true);
    let number = |t: &TestApp| files_number(t, "mark.svg");
    let first = number(&t);
    std::fs::write(dir.join("mark.svg"), "<svg/>").unwrap();
    focus(&mut t);
    assert_eq!(number(&t), first, "the font is as it was");
    change(&path, "o", 1234);
    focus(&mut t);
    assert!(told(&t));
    assert_ne!(number(&t), first);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a request writes without a command counts for the next request, what the window writes so for the next frame.
#[test]
fn a_file_written_without_a_command_is_looked_at() {
    let (dir, _, mut t) = app("no-command", true);
    let picture = dir.join("mark.png");
    let number = |t: &TestApp| files_number(t, "mark.png");
    let first = number(&t);
    t.ok("ui.render", json!({"glyphs": ["o"], "size": 100, "path": picture}));
    let second = number(&t);
    assert!(picture.is_file() && second != first);
    glyphcraft_engine::extensions::write_file(&picture, b"another one").unwrap();
    assert_eq!(number(&t), second);
    t.frame();
    let third = number(&t);
    assert_ne!(third, second);
    t.frames(3);
    assert_eq!(number(&t), third);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Review… opens the list itself. Take In opens it too when unsaved work would be lost, and what the person left out is
/// not told again, though the next save asks.
#[test]
fn review_opens_the_list_and_so_does_take_in_over_own_work() {
    for button in ["Review…", "Load Changes"] {
        let (dir, path, mut t) = app(if button == "Load Changes" { "own" } else { "review" }, true);
        set_width(&mut t, "o", 777);
        change(&path, "o", 1234);
        focus(&mut t);
        press(&mut t, button);
        let external = &t.app.view.extensions.external;
        assert!(external.open && external.reviewing, "{button}: {}", t.app.status);
        assert!(!told(&t), "{button}: the list says it");
        assert_eq!(width(&t, "o"), 777.0, "{button}");
        t.frame_with(vec![key_press(egui::Key::Escape, egui::Modifiers::NONE)]);
        t.frames(4);
        assert!(told(&t) && !shows(&t), "{button}: Escape is no answer");
        press(&mut t, button);
        press(&mut t, "Reject All");
        focus(&mut t);
        assert!(!told(&t) && !shows(&t), "{button}");
        save(&mut t);
        assert!(shows(&t), "{button}: the save still asks");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Our own saves, one that failed halfway among them, and files that are gone say nothing.
#[test]
fn our_own_save_and_a_folder_that_is_gone_are_not_told() {
    let (dir, path, mut t) = app("quiet", true);
    set_width(&mut t, "o", 777);
    save(&mut t);
    assert!(!t.app.session.active().unwrap().modified(), "{}", t.app.status);
    focus(&mut t);
    assert!(!told(&t), "our own save");

    let away = dir.join("away");
    std::fs::rename(&path, &away).unwrap();
    focus(&mut t);
    assert!(!told(&t), "the folder is gone");
    std::fs::rename(&away, &path).unwrap();
    focus(&mut t);
    assert!(!told(&t), "and back as it was");

    after_error(&mut t.app, "file.save");
    change(&path, "o", 1234);
    focus(&mut t);
    assert!(!told(&t), "what a failed save left");
    change(&path, "o", 1300);
    focus(&mut t);
    assert!(told(&t), "the next change is another program's");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy put back with a new date holds the same: Save saves.
#[test]
fn a_file_only_touched_is_saved_without_a_question() {
    let (dir, path, mut t) = app("touched", true);
    set_width(&mut t, "o", 777);
    let file = std::fs::read_dir(&path).unwrap().flatten().map(|e| e.path()).find(|p| p.is_file()).unwrap();
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
    save(&mut t);
    assert!(!shows(&t) && !t.app.session.active().unwrap().modified(), "{}", t.app.status);
    let _ = std::fs::remove_dir_all(&dir);
}

/// One look at a time for a document, however long it takes, the next one after a rest; what a look saw before a save
/// here does not count.
#[test]
fn a_slow_drive_gets_one_look_at_a_time_and_an_old_answer_is_dropped() {
    let (dir, path, mut t) = app("slow", false);
    let mut watch = Watch { settle: Duration::ZERO, ..Watch::default() };
    let session = &mut t.app.session;
    let mut looks = watch.due(session, 0.0, true);
    assert_eq!(looks.len(), 1);
    for (now, gained) in [(10.0, false), (1000.0, true)] {
        watch.land(session, now);
        assert!(watch.due(session, now, gained).is_empty(), "the first one is still under way");
    }

    change(&path, "o", 1234);
    let (look, landing) = looks.pop().unwrap();
    let seen = look.look(Duration::ZERO);
    assert!(matches!(seen, Seen::Changed(_)));
    session.execute("file.save", &json!({"force": true, "strict": false})).unwrap();
    *landing.lock().unwrap() = Some((seen, 3.0));
    drop(landing);
    watch.land(session, 1000.0);
    assert!(watch.lines.is_empty(), "the file was saved here since");
    assert!(watch.due(session, 1029.0, false).is_empty(), "ten times as long as the look took");
    assert_eq!(watch.due(session, 1030.0, false).len(), 1);

    // Its thread went away without an answer: the document is looked at again, not in every frame.
    watch.land(session, 1031.0);
    assert!(watch.due(session, 1032.0, false).is_empty());
    assert_eq!(watch.due(session, 1031.0 + EVERY, false).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The active document's change is told before another one's, and a closed document's not at all.
#[test]
fn of_two_changed_fonts_the_active_one_is_told_first() {
    let (dir, path, mut t) = app("two", false);
    let second = dir.join("Second.glyphspackage");
    let mut other = font();
    other.execute("file.saveAs", &json!({"path": second, "strict": false})).unwrap();
    t.ok("engine.execute", json!({"command": "file.open", "params": {"path": second}}));
    change(&path, "o", 1234);
    change(&second, "o", 1234);
    focus(&mut t);
    let name = |t: &TestApp| t.app.disk_watch.as_ref().unwrap().shown(&t.app.session).map(|s| s.file.clone());
    assert_eq!(name(&t), Some(second));
    press(&mut t, "Load Changes");
    assert_eq!(name(&t), Some(path));
    assert!(told(&t));
    let documents: Value = t.ok("engine.execute", json!({"command": "file.changedOnDisk", "params": {}}));
    assert_eq!(documents["documents"].as_array().unwrap().len(), 1, "{documents}");
    let _ = std::fs::remove_dir_all(&dir);
}
