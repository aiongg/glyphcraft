//! Saving on a thread of its own while the font is being changed.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::recovery::Copies;
use glyphcraft_engine::save_beside::SaveRun;
use glyphcraft_engine::{EngineError, Session, folder_save, work};
use serde_json::json;

/// What is changed during a save stays, is unsaved, and an undo back to the saved font leaves nothing unsaved.
#[test]
fn a_font_changed_while_it_is_saved_keeps_the_change_as_unsaved() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-save-beside-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = Session::with_document();
    let add = |s: &mut Session, name: &str| s.execute("glyph.newGlyph", &json!({ "name": name })).unwrap();
    for file in ["a.glyphcraft", "a.ufo"] {
        let path = dir.join(file);
        s.execute("file.saveAs", &json!({ "path": path })).unwrap();
        add(&mut s, "before");
        let job = s.begin_save("file.save", &json!({})).unwrap();
        add(&mut s, "during");
        let SaveRun::Ended(ended) = std::thread::spawn(move || job.run()).join().unwrap() else { panic!("nothing is asked") };
        s.end_save(*ended).unwrap();

        let has = |s: &Session, name: &str| s.active().unwrap().font.glyph(name).is_some();
        assert!(has(&s, "during") && s.active().unwrap().modified(), "{file}");
        let mut again = Session::new();
        again.execute("file.open", &json!({ "path": path })).unwrap();
        assert!(has(&again, "before") && !has(&again, "during"), "{file}: the file has the font as the save began");
        s.execute("edit.undo", &json!({})).unwrap();
        assert!(has(&s, "before") && !s.active().unwrap().modified(), "{file}: back at the saved font");
        // The next save finds its own file, not one another program changed.
        s.execute("edit.redo", &json!({})).unwrap();
        s.execute("file.save", &json!({})).unwrap();
        s.execute("edit.undo", &json!({ "steps": 2 })).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The files below `dir` with what they hold.
fn tree(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let (mut out, mut open) = (BTreeMap::new(), vec![dir.to_path_buf()]);
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(&folder).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.insert(path, bytes);
            }
        }
    }
    out
}

/// A font saved as `file` in the new folder `dir`, with a glyph added, one changed and one removed since.
fn changed_since_saved(dir: &Path, file: &str, format: &str) -> Session {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut s = Session::with_document();
    if format == "designspace" {
        s.execute("font.master.add", &json!({"name": "Bold"})).unwrap();
    }
    for name in ["kept", "changed", "gone"] {
        s.execute("glyph.newGlyph", &json!({ "name": name })).unwrap();
    }
    s.execute("file.saveAs", &json!({ "path": dir.join(file), "format": format })).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "added"})).unwrap();
    s.execute("glyph.removeGlyph", &json!({"glyphs": ["gone"]})).unwrap();
    s.execute("glyph.rename", &json!({"glyph": "changed", "newName": "changed.alt", "updateInfo": false})).unwrap();
    s
}

const FORMATS: [(&str, &str); 6] = [
    ("a.glyphcraft", "glyphcraftfolder"),
    ("b.glyphcraft", "glyphcraft"),
    ("c.glyphs", "glyphs"),
    ("d.glyphspackage", "glyphspackage"),
    ("e.ufo", "ufo"),
    ("f.designspace", "designspace"),
];

/// A save that is cancelled, at whatever place, leaves every file as it was and the font unsaved, or comes too late and
/// saves all of it: too late is as soon as the first file is replaced, but not in a batch, which puts all back.
#[test]
fn a_cancelled_save_leaves_the_old_files_whole() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-save-cancelled-{}", std::process::id()));
    let commands = [("file.save", json!({})), ("command.batch", json!({"steps": [{"command": "file.save", "params": {}}]}))];
    for ((file, format), (command, params)) in FORMATS.into_iter().flat_map(|format| commands.iter().map(move |command| (format, command))) {
        let batch = *command == "command.batch";
        let mut s = changed_since_saved(&dir, file, format);
        let old = Rc::new(tree(&dir));
        let mut stopped = 0;
        for at in 0.. {
            assert!(at < 50, "{file}: no save came to its end");
            let token = work::Token::new();
            let (cancel, told, before) = (Arc::clone(&token), Rc::new(Cell::new(0)), Rc::clone(&old));
            let report: work::Report = Rc::new(move |_, _, _: &str| {
                told.set(told.get() + 1);
                if told.get() == at {
                    let replaced = before.iter().any(|(path, bytes)| std::fs::read(path).ok().as_ref() != Some(bytes));
                    assert!(!(cancel.cancel() && replaced && !batch), "a file is replaced already");
                }
            });
            if at == 0 {
                token.cancel();
            }
            match work::with(Arc::clone(&token), Some(report), || s.execute(command, params)) {
                Err(e) if token.is_cancelled() => {
                    assert!(batch || matches!(e, EngineError::Cancelled), "{file}: {e}");
                    assert!(tree(&dir) == *old, "{file}, {command}, cancelled at report {at}");
                    assert!(s.active().unwrap().modified(), "{file}, cancelled at report {at}");
                    stopped += 1;
                }
                saved => {
                    saved.unwrap();
                    break;
                }
            }
        }
        assert!(stopped > 1, "{file}: {stopped}");
        assert!(!s.active().unwrap().modified(), "{file}");
        let mut again = Session::new();
        again.execute("file.open", &json!({ "path": dir.join(file) })).unwrap();
        let font = &again.active().unwrap().font;
        assert!(font.glyph("added").is_some() && font.glyph("gone").is_none() && font.glyph("changed.alt").is_some(), "{file}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A save that fails halfway, at whatever step, puts back what it changed.
#[test]
fn a_save_cut_off_halfway_leaves_the_old_files_whole() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-save-cut-off-{}", std::process::id()));
    for (file, format) in FORMATS.into_iter().filter(|(_, format)| !matches!(*format, "glyphcraft" | "glyphs")) {
        let mut s = changed_since_saved(&dir, file, format);
        let old = tree(&dir);
        let mut cut = 0;
        loop {
            let left = Cell::new(cut);
            folder_save::watch(Some(Box::new(move || {
                if left.get() == 0 {
                    panic!("cut off");
                }
                left.set(left.get() - 1);
            })));
            let saved = s.execute("file.save", &json!({}));
            folder_save::watch(None);
            if saved.is_ok() {
                break;
            }
            assert!(tree(&dir) == old, "{file}, cut off at step {cut}");
            assert!(s.active().unwrap().modified(), "{file}, cut off at step {cut}");
            cut += 1;
        }
        assert!(cut > 4, "{file}: {cut}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What is saved is the same, byte for byte, on one thread and on many.
#[test]
fn the_files_of_a_save_do_not_depend_on_the_threads() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-save-threads-{}", std::process::id()));
    for (file, format) in FORMATS {
        let mut s = changed_since_saved(&dir, file, format);
        if matches!(format, "glyphcraftfolder" | "ufo") {
            // More files than are written in one go.
            let names: Vec<String> = (0..1_100).map(|at| format!("lot.{at}")).collect();
            s.execute("glyph.addGlyphs", &json!({"text": names.join(" "), "keepNames": true})).unwrap();
        }
        // Names whose files differ only by a number: who comes first gets the plain one.
        s.execute("glyph.addGlyphs", &json!({"text": "Con con CON a_ A", "keepNames": true})).unwrap();
        let [one, many] = [1, 8].map(|threads| {
            let to = dir.join(threads.to_string());
            std::fs::create_dir_all(&to).unwrap();
            let save = || s.execute("file.saveAs", &json!({"path": to.join(file), "format": format}));
            glyphcraft_geom::parallel::with(threads, save).unwrap();
            tree(&to).into_iter().map(|(path, bytes)| (path.strip_prefix(&to).unwrap().to_path_buf(), bytes)).collect::<Vec<_>>()
        });
        assert!(one == many, "{file}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A save on a thread of its own has the session's safety copy beside it from before the first file changes until it ends,
/// also when the font is back at its saved state meanwhile: a process killed during the save leaves old and new files.
#[test]
fn a_safety_copy_stays_while_a_font_is_saved_beside_the_session() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-save-copy-{}", std::process::id()));
    let mut s = changed_since_saved(&dir, "a.ufo", "ufo");
    let kept = dir.join("Recovery");
    s.recovery_start(Some(Box::new(Copies::at(&kept).unwrap())));
    let copies = move || std::fs::read_dir(&kept).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "glyphcraft")).count();
    let job = s.begin_save("file.save", &json!({})).unwrap();
    let (changing, changes) = std::sync::mpsc::channel();
    let (go, gone) = std::sync::mpsc::channel::<()>();
    let count = copies.clone();
    let saver = std::thread::spawn(move || {
        let mut first = true;
        folder_save::watch(Some(Box::new(move || {
            if std::mem::take(&mut first) {
                changing.send(()).unwrap();
                gone.recv().unwrap();
            }
            assert_eq!(count(), 1, "a file is about to change");
        })));
        job.run()
    });
    changes.recv().unwrap();
    s.execute("edit.undo", &json!({"steps": 3})).unwrap();
    assert!(!s.active().unwrap().modified());
    s.recovery_tick(1e6, false);
    std::thread::sleep(std::time::Duration::from_millis(100));
    go.send(()).unwrap();
    let SaveRun::Ended(ended) = saver.join().unwrap() else { panic!("nothing is asked") };
    s.end_save(*ended).unwrap();
    s.execute("file.save", &json!({"force": true})).unwrap();
    s.recovery_tick(2e6, false);
    s.recovery_finish();
    assert_eq!(copies(), 0, "a saved font needs none");
    std::fs::remove_dir_all(&dir).unwrap();
}
