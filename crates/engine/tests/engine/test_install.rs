//! Test Install (P12.files.16): `testInstall` on the exports and `file.removeTestInstalls`.
//! Every test installs into its own temporary folder, never the system's.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use glyphcraft_engine::cmd::file_io::write_together;
use glyphcraft_engine::cmd::test_install::{RECORD, UserFontFolder};
use glyphcraft_engine::{EngineError, Session, work};
use serde_json::{Value, json};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-test-install-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn session(fonts: &Path) -> Session {
    let mut s = Session::with_document();
    s.slot_mut::<UserFontFolder>().0 = Some(fonts.to_path_buf());
    s
}

/// The names of the files in `folder` but the record, sorted.
fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n != RECORD).collect();
    names.sort();
    names
}

fn install(s: &mut Session, extra: Value) -> Value {
    let mut p = json!({"testInstall": true, "timestamp": 0});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    run(s, "file.exportStatic", p)
}

#[test]
fn installs_replaces_and_removes_only_its_own_files() {
    let fonts = temp("own");
    std::fs::write(fonts.join("Other.ttf"), b"someone else's").unwrap();
    let mut s = session(&fonts);

    let result = install(&mut s, json!({}));
    assert_eq!(result["installed"].as_array().unwrap().len(), 1, "{result}");
    assert!(!result.to_string().contains("dataBase64"), "{result}");
    let first = files(&fonts);
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(first[0].starts_with("GlyphCraftTest-") && first[0].ends_with(".ttf"), "{first:?}");

    // The next install of the document takes the place of the copy, under another format too.
    install(&mut s, json!({"outlines": "cff"}));
    let second = files(&fonts);
    assert_eq!(second.len(), 2, "{second:?}");
    assert!(second[0].ends_with(".otf"), "{second:?}");

    let removed = run(&mut s, "file.removeTestInstalls", json!({}));
    assert_eq!(removed["removed"].as_array().unwrap().len(), 1, "{removed}");
    assert_eq!(files(&fonts), ["Other.ttf"]);
    assert_eq!(std::fs::read(fonts.join("Other.ttf")).unwrap(), b"someone else's");
}

#[test]
fn a_file_changed_since_the_install_is_neither_replaced_nor_removed() {
    let fonts = temp("changed");
    let mut s = session(&fonts);
    install(&mut s, json!({}));
    let name = files(&fonts).remove(0);
    std::fs::write(fonts.join(&name), b"changed by hand").unwrap();

    let e = s.execute("file.exportStatic", &json!({"testInstall": true})).unwrap_err().to_string();
    assert!(e.contains("not replaced"), "{e}");
    // With a destination the export stands and the reply says why nothing was installed.
    let out = temp("changed-out");
    let result = install(&mut s, json!({"destination": out}));
    assert!(result["warnings"].to_string().contains("Test Install did not happen"), "{result}");
    assert_eq!(files(&out).len(), 1);

    let removed = run(&mut s, "file.removeTestInstalls", json!({}));
    assert_eq!(removed["kept"].as_array().unwrap().len(), 1, "{removed}");
    assert_eq!(std::fs::read(fonts.join(&name)).unwrap(), b"changed by hand");
}

#[test]
fn a_failed_export_leaves_the_old_copy() {
    let fonts = temp("failed");
    let mut s = session(&fonts);
    install(&mut s, json!({}));
    let name = files(&fonts).remove(0);
    let before = std::fs::read(fonts.join(&name)).unwrap();
    assert!(s.execute("file.exportStatic", &json!({"testInstall": true, "instances": ["nothere"]})).is_err());
    assert_eq!(files(&fonts), std::slice::from_ref(&name));
    assert_eq!(std::fs::read(fonts.join(&name)).unwrap(), before);
}

#[test]
fn a_destination_gets_its_files_beside_the_installed_copy() {
    let fonts = temp("both");
    let out = temp("both-out");
    let mut s = session(&fonts);
    let result = install(&mut s, json!({"destination": out}));
    assert_eq!(files(&out).len(), 1, "{result}");
    assert_eq!(std::fs::read(fonts.join(&files(&fonts)[0])).unwrap(), std::fs::read(out.join(&files(&out)[0])).unwrap());
}

#[test]
fn web_containers_alone_and_an_unreadable_record_are_refused() {
    let fonts = temp("refused");
    let mut s = session(&fonts);
    let e = s.execute("file.exportStatic", &json!({"testInstall": true, "containers": ["woff2"]})).unwrap_err().to_string();
    assert!(e.contains("plain"), "{e}");
    std::fs::write(fonts.join(RECORD), b"{\"files\": [{\"name\": \"../x\", \"document\": \"a\", \"sha256\": \"0\"}]}").unwrap();
    for id in ["file.exportStatic", "file.removeTestInstalls"] {
        let p = if id == "file.exportStatic" { json!({"testInstall": true}) } else { json!({}) };
        assert!(s.execute(id, &p).is_err(), "{id}");
    }
    assert!(files(&fonts).is_empty());
}

#[test]
fn an_install_that_fails_halfway_leaves_no_temporary_files() {
    let fonts = temp("halfway");
    let mut s = session(&fonts);
    install(&mut s, json!({}));
    let name = files(&fonts).remove(0);
    let before = std::fs::read(fonts.join(&name)).unwrap();
    // A folder where the new record is written first: the fonts are staged by then.
    let blocked = format!("{RECORD}.{}.tmp", std::process::id());
    std::fs::create_dir(fonts.join(&blocked)).unwrap();
    assert!(s.execute("file.exportStatic", &json!({"testInstall": true, "timestamp": 1})).is_err());
    assert_eq!(files(&fonts), [blocked.clone(), name.clone()]);
    assert_eq!(std::fs::read(fonts.join(&name)).unwrap(), before);

    std::fs::remove_dir(fonts.join(&blocked)).unwrap();
    install(&mut s, json!({}));
    assert_eq!(files(&fonts), [name]);
}

#[test]
fn a_stopped_install_leaves_the_folder_as_it_was() {
    let fonts = temp("stopped");
    let all = || {
        let mut all: Vec<(String, Vec<u8>)> = std::fs::read_dir(&fonts)
            .unwrap()
            .map(|e| e.unwrap())
            .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
            .collect();
        all.sort();
        all
    };
    let mut s = session(&fonts);
    // The stop comes when everything is in place: first without an earlier copy, then over one under another name.
    for (earlier, outlines) in [(false, "truetype"), (true, "cff"), (true, "truetype")] {
        if earlier {
            install(&mut s, json!({}));
        }
        let before = all();
        let stopped: Result<(), _> = write_together(|| {
            install(&mut s, json!({"outlines": outlines, "timestamp": 1}));
            assert_ne!(all(), before);
            Err(EngineError::Cancelled)
        });
        assert!(matches!(stopped, Err(EngineError::Cancelled)), "{stopped:?}");
        assert_eq!(all(), before, "{outlines}");
    }
}

#[test]
fn a_command_that_says_it_was_stopped_installed_nothing() {
    let fonts = temp("stopped-alone");
    let mut s = session(&fonts);
    let token = work::Token::new();
    // The stop comes with the progress of the font, before it is in its place.
    let stops = Arc::clone(&token);
    let report: work::Report = Rc::new(move |_, _, _| {
        stops.cancel();
    });
    let params = json!({"testInstall": true, "timestamp": 0});
    let done = work::with(Arc::clone(&token), Some(report), || s.execute("file.exportStatic", &params));
    assert!(matches!(done, Err(EngineError::Cancelled)), "{done:?}");
    assert!(files(&fonts).is_empty() && !fonts.join(RECORD).exists());

    // Once one is in its place, it is too late for a stop.
    let token = work::Token::new();
    work::with(Arc::clone(&token), None, || s.execute("file.exportStatic", &params)).unwrap();
    assert!(!token.cancel());
    assert_eq!(files(&fonts).len(), 1);
}

#[test]
fn a_file_that_cannot_be_read_stays_on_record() {
    let fonts = temp("unread");
    let mut s = session(&fonts);
    install(&mut s, json!({}));
    let path = fonts.join(files(&fonts).remove(0));
    let font = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let kept = run(&mut s, "file.removeTestInstalls", json!({}));
    assert_eq!(kept["kept"].as_array().unwrap().len(), 1, "{kept}");

    // Readable again, it is known as an installed font.
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, font).unwrap();
    let removed = run(&mut s, "file.removeTestInstalls", json!({}));
    assert_eq!(removed["removed"].as_array().unwrap().len(), 1, "{removed}");
    assert!(files(&fonts).is_empty());
}
