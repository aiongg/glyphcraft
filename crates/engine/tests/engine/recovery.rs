//! Copies of unsaved work (H.chrome.2): which documents are copied and when, the folder, leftovers of an unclean end,
//! and `app.recoverDocuments`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use glyphcraft_engine::Session;
use glyphcraft_engine::recovery::{self, Copies, INTERVAL, Leftover, MAX_AGE, Problem, RecoveryHost, Snapshot};
use serde_json::{Value, json};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-engine-recovery-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn edited(glyph: &str) -> Session {
    let mut s = Session::with_document();
    s.execute("glyph.newGlyph", &json!({"name": glyph})).unwrap();
    s
}

fn pending(s: &mut Session) -> Vec<Value> {
    s.execute("app.recoverDocuments", &json!({})).unwrap()["pending"].as_array().unwrap().clone()
}

/// Writes the copy of the session's document through `host` as the first tick after the interval does.
fn copy_now(s: &mut Session) {
    s.recovery_tick(0.0, false);
    s.recovery_tick(INTERVAL.as_secs_f64() + 1.0, false);
}

/// A run that ends without closing its documents leaves the copy; the next run is offered it and opens it equal; two
/// runs at once see nothing of each other; saving or closing takes the copy away.
#[test]
fn a_copy_outlives_its_run_and_comes_back_equal() {
    let dir = folder("kill");
    let mut first = edited("recoveredGlyph");
    first.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    copy_now(&mut first);
    let original = Arc::clone(&first.active().unwrap().font);

    // The first run is still open: its copies are its own.
    let mut beside = Session::new();
    beside.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    assert!(pending(&mut beside).is_empty());
    drop(beside);
    // The end without closing: nothing removes the copy.
    drop(first);

    let mut next = Session::new();
    next.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    let found = pending(&mut next);
    assert_eq!((found.len(), found[0]["title"].as_str()), (1, Some("Untitled")));
    let reply = next.execute("app.recoverDocuments", &json!({"answer": "recover"})).unwrap();
    assert_eq!(reply["pending"].as_array().unwrap().len(), 0);
    let doc = next.active().unwrap();
    assert!(doc.modified() && doc.path.is_none());
    assert_eq!(*doc.font, *original);
    assert_eq!(reply["recovered"]["document"].as_u64(), Some(doc.id));

    // Written again under the copy's key, then closed: no copy stays.
    next.recovery_tick(0.0, false);
    next.execute("file.close", &json!({"discard": true})).unwrap();
    next.recovery_tick(1.0, false);
    next.recovery_finish();
    drop(next);
    let mut last = Session::new();
    last.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    assert!(pending(&mut last).is_empty());
    drop(last);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A folder something else wrote into lists nothing that opens as a font; answering discard removes it, and a key that
/// names no listed copy is refused.
#[test]
fn a_hostile_copy_is_listed_refused_and_removed() {
    let dir = folder("hostile");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("doc-x-1.glyphcraft"), b"\x1f\x8bnot a font").unwrap();
    std::fs::write(dir.join("doc-x-1.json"), b"{\"name\": \"../../etc\", \"original\": null, \"extension\": \"glyphcraft\", \"revision\": 1}")
        .unwrap();
    std::fs::write(dir.join("doc-x-2.glyphcraft"), b"{\"format\": \"nothing of ours\"}").unwrap();
    std::fs::write(dir.join("doc-x-2.json"), b"{\"name\": \"B\", \"original\": null, \"extension\": \"glyphcraft\", \"revision\": 1}").unwrap();
    let mut s = Session::new();
    s.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    assert_eq!(pending(&mut s).len(), 2);
    let documents = s.documents().len();
    assert!(s.execute("app.recoverDocuments", &json!({"key": "doc-x-1", "answer": "recover"})).is_err());
    assert!(s.execute("app.recoverDocuments", &json!({"key": "../../etc", "answer": "discard"})).is_err());
    assert!(s.execute("app.recoverDocuments", &json!({"answer": "burn"})).is_err());
    assert_eq!(s.documents().len(), documents, "nothing opens");
    assert_eq!(pending(&mut s).len(), 1, "the copy that failed is not asked about again in this run");
    s.execute("app.recoverDocuments", &json!({"answer": "discard"})).unwrap();
    s.recovery_finish();
    assert!(dir.join("doc-x-1.glyphcraft").exists(), "a copy that could not be opened stays on disk");
    assert!(!dir.join("doc-x-2.glyphcraft").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The files `Font.<extension>` of the source formats, by the name `file.open` gives each.
const FORMATS: [&str; 6] = ["glyphs", "glyphspackage", "ufo", "ufoz", "designspace", "glyphcraft"];

fn remove(path: &Path) {
    let removed = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
    removed.unwrap();
}

/// Opens a font of one format, saves it as another and undoes past that save, so the font's own format is the first
/// again; then recovers the work and forces a save, which has to write the second format.
fn recover_after_undo(dir: &Path, from: &str, to: &str, original: &str, recorded: bool) {
    let what = format!("{from} saved as {to}, {original}, record {recorded}");
    let dir = dir.join(format!("{from}-{to}-{original}-{recorded}"));
    let (source, copies) = (dir.join("source"), dir.join("copies"));
    std::fs::create_dir_all(&source).unwrap();
    let (first, second) = (source.join(format!("First.{from}")), dir.join(format!("Second.{to}")));
    let run = |s: &mut Session, id: &str, p: Value| s.execute(id, &p).unwrap_or_else(|e| panic!("{what}: {id} {p}: {e}"));
    run(&mut Session::with_document(), "file.saveAs", json!({"path": first}));

    let mut s = Session::new();
    s.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    run(&mut s, "file.open", json!({"path": first}));
    run(&mut s, "glyph.newGlyph", json!({"name": "mine"}));
    run(&mut s, "file.saveAs", json!({"path": second}));
    run(&mut s, "edit.undo", json!({}));
    copy_now(&mut s);
    drop(s);
    let sidecars: Vec<PathBuf> =
        std::fs::read_dir(&copies).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).collect();
    assert_eq!(sidecars.len(), 1, "{what}");
    let mut sidecar: Value = serde_json::from_slice(&std::fs::read(&sidecars[0]).unwrap()).unwrap();
    let record = sidecar.as_object_mut().unwrap().remove("format");
    assert!(record.is_some(), "{what}: {sidecar}");
    if !recorded {
        std::fs::write(&sidecars[0], sidecar.to_string()).unwrap();
    }
    match original {
        "gone" => remove(&second),
        "changed" => std::fs::write(&second, "something else").unwrap(),
        _ => {}
    }

    let mut s = Session::new();
    s.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    run(&mut s, "app.recoverDocuments", json!({"answer": "recover"}));
    let doc = s.doc().unwrap();
    assert!(doc.modified() && !doc.view_only() && doc.path.as_deref() == Some(second.as_path()), "{what}");
    if original == "kept" {
        let review = run(&mut s, "file.reviewExternalChanges", json!({}));
        assert_eq!((&review["changed"], &review["saveNeedsForce"]), (&json!(false), &json!(true)), "{what}: {review}");
    }
    if original != "gone" {
        assert!(s.execute("file.save", &json!({})).is_err(), "{what}");
    }
    let saved = run(&mut s, "file.save", json!({"force": true}));
    assert_eq!(saved["format"], to, "{what}");
    let mut s = Session::new();
    let opened = run(&mut s, "file.open", json!({"path": second}));
    assert_eq!(opened["format"], to, "{what}");
    assert!(s.font().unwrap().glyph("mine").is_none() && s.font().unwrap().glyph("A").is_some(), "{what}: the recovered work, not the old file");
}

/// With its .designspace gone, nothing says which UFOs a recovered copy has: the original's are not among them.
#[test]
fn a_recovered_copy_without_its_file_is_not_saved_into_the_original() {
    let dir = folder("copy-gone");
    std::fs::create_dir_all(&dir).unwrap();
    let copies = dir.join("copies");
    let (original, copy) = (dir.join("Duo.designspace"), dir.join("Copy.designspace"));
    let mut s = Session::with_document();
    let bold = json!({"name": "Bold", "axes": {"wght": 700}});
    s.execute("font.axes.add", &json!({"name": "Weight", "value": 0})).unwrap();
    let id = s.execute("font.master.add", &bold).unwrap()["master"]["id"].clone();
    s.execute("file.saveAs", &json!({"path": original})).unwrap();
    let ufos: Vec<PathBuf> =
        std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "ufo")).collect();
    let state = || -> Vec<Vec<u8>> { ufos.iter().map(|ufo| std::fs::read(ufo.join("glyphs/A_.glif")).unwrap()).collect() };
    let before = state();
    assert_eq!(before.len(), 2);

    s.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    s.execute("file.saveAs", &json!({"path": copy})).unwrap();
    s.execute("font.master.remove", &json!({"masters": [id]})).unwrap();
    let id = s.execute("font.master.add", &bold).unwrap()["master"]["id"].clone();
    s.execute("spacing.setWidth", &json!({"glyphs": ["A"], "value": 557, "layer": id})).unwrap();
    copy_now(&mut s);
    drop(s);
    std::fs::remove_file(&copy).unwrap();

    let mut s = Session::new();
    s.recovery_start(Some(Box::new(Copies::at(&copies).unwrap())));
    s.execute("app.recoverDocuments", &json!({"answer": "recover"})).unwrap();
    s.execute("file.save", &json!({"force": true})).unwrap();
    assert!(copy.is_file() && state() == before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Recovered work is saved in the format its file has, also when the font is older than the last Save As.
#[test]
fn recovered_work_is_saved_in_the_format_of_its_file() {
    let dir = folder("formats");
    for from in FORMATS {
        for to in FORMATS.into_iter().filter(|to| *to != from) {
            recover_after_undo(&dir, from, to, "kept", true);
        }
    }
    // A copy that does not say goes by the file's name.
    for to in FORMATS {
        let from = if to == "glyphs" { "ufo" } else { "glyphs" };
        recover_after_undo(&dir, from, to, "kept", false);
        for recorded in [true, false] {
            recover_after_undo(&dir, from, to, "gone", recorded);
            if !matches!(to, "ufo" | "glyphspackage") {
                recover_after_undo(&dir, from, to, "changed", recorded);
            }
        }
    }
    let copy = dir.join("glyphs-ufo-kept-true/Second.ufo");
    assert!(Session::new().execute("file.openRecovered", &json!({"path": copy, "format": "docx"})).unwrap_err().to_string().contains("docx"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A record of the format or the format module that makes no sense is left out; the rest of what the sidecar says stays.
#[test]
fn a_bad_format_or_module_record_keeps_the_original_and_the_title() {
    let dir = folder("module-record");
    std::fs::create_dir_all(&dir).unwrap();
    let through = [json!(5), json!({"params": {"on": 1}}), json!({"module": "org.test.toy", "params": 3}), json!({"module": "org.test.toy"})];
    let formats = [json!(5), json!("docx"), Value::Null, json!("designspace")];
    for (i, (through, format)) in through.iter().zip(&formats).enumerate() {
        std::fs::write(dir.join(format!("doc-x-{i}.glyphcraft")), b"{}").unwrap();
        let sidecar =
            json!({"name": "Work", "original": "/x/Font.toy", "extension": "glyphcraft", "revision": 1, "through": through, "format": format});
        std::fs::write(dir.join(format!("doc-x-{i}.json")), sidecar.to_string()).unwrap();
    }
    let mut found = Copies::at(&dir).unwrap().leftovers();
    found.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(found.len(), through.len());
    assert!(found.iter().all(|l| l.title == "Work" && l.original.as_deref() == Some(Path::new("/x/Font.toy"))), "{found:?}");
    let modules: Vec<_> = found.iter().map(|l| l.through.as_ref().map(|t| t.module.as_str())).collect();
    assert_eq!(modules, [None, None, None, Some("org.test.toy")]);
    let formats: Vec<_> = found.iter().map(|l| l.format).collect();
    assert_eq!(formats, [None, None, None, Some(glyphcraft_model::SourceFormat::Designspace)]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Nothing the app did not write is listed or removed, and a copy is removed for its age only once it was asked about.
#[test]
fn only_copies_of_ours_that_were_asked_about_grow_old() {
    let dir = folder("age");
    std::fs::create_dir_all(&dir).unwrap();
    let old = std::time::SystemTime::now() - 3 * MAX_AGE;
    let touch = |path: &Path, at: std::time::SystemTime| std::fs::File::options().write(true).open(path).unwrap().set_modified(at).unwrap();
    let bytes = recovery::encode(&edited("leftoverGlyph").active().unwrap().font).unwrap();
    for name in ["MyFont.glyphcraft", "MyFont.glyphs", "doc-x-2.glyphs", "doc-x-1.glyphcraft"] {
        std::fs::write(dir.join(name), &bytes).unwrap();
        touch(&dir.join(name), old);
    }
    std::fs::write(dir.join("doc-x-1.json"), b"{\"name\": \"Work\", \"original\": null, \"extension\": \"glyphcraft\", \"revision\": 1}").unwrap();
    touch(&dir.join("doc-x-1.json"), old);
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.join("MyFont.glyphcraft"), dir.join("doc-x-3.glyphcraft")).unwrap();

    let keys = |copies: &mut Copies| copies.leftovers().into_iter().map(|l| l.key).collect::<Vec<_>>();
    let mut copies = Copies::at(&dir).unwrap();
    assert_eq!(keys(&mut copies), ["doc-x-1"], "never asked about: kept, whatever its age");
    copies.offered("doc-x-1");
    copies.finish();
    drop(copies);
    let mut copies = Copies::at(&dir).unwrap();
    assert_eq!(keys(&mut copies), ["doc-x-1"], "asked about just now");
    drop(copies);
    touch(&dir.join("doc-x-1.offered"), old + MAX_AGE);
    let mut copies = Copies::at(&dir).unwrap();
    assert!(keys(&mut copies).is_empty());
    copies.finish();
    assert!(!dir.join("doc-x-1.glyphcraft").exists());
    for name in ["MyFont.glyphcraft", "MyFont.glyphs", "doc-x-2.glyphs"] {
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), bytes, "{name}");
    }
    drop(copies);
    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Default)]
struct Log {
    calls: Vec<String>,
    problem: Option<Problem>,
    trouble: Option<String>,
    busy: bool,
    /// The copy ends right after the next question whether one is written.
    ends: bool,
    written: Vec<(u64, Duration)>,
}

struct Fake(Arc<Mutex<Log>>);

impl Fake {
    fn call(&self, text: String) {
        self.0.lock().unwrap().calls.push(text);
    }
}

impl RecoveryHost for Fake {
    fn leftovers(&mut self) -> Vec<Leftover> {
        Vec::new()
    }
    fn offered(&mut self, key: &str) {
        self.call(format!("offered {key}"));
    }
    fn write(&mut self, snapshot: Snapshot) {
        self.call(format!("write {}", snapshot.document));
    }
    fn discard(&mut self, document: u64) {
        self.call(format!("discard {document}"));
    }
    fn adopt(&mut self, document: u64, key: &str) {
        self.call(format!("adopt {document} {key}"));
    }
    fn remove(&mut self, key: &str) {
        self.call(format!("remove {key}"));
    }
    fn problem(&mut self) -> Option<Problem> {
        self.0.lock().unwrap().problem.take()
    }
    fn busy(&mut self) -> bool {
        let mut log = self.0.lock().unwrap();
        let busy = log.busy;
        log.busy &= !std::mem::take(&mut log.ends);
        busy
    }
    fn trouble(&mut self) -> Option<String> {
        self.0.lock().unwrap().trouble.take()
    }
    fn written(&mut self) -> Vec<(u64, Duration)> {
        std::mem::take(&mut self.0.lock().unwrap().written)
    }
    fn finish(&mut self) {
        self.call("finish".into());
    }
}

fn calls(log: &Arc<Mutex<Log>>) -> Vec<String> {
    std::mem::take(&mut log.lock().unwrap().calls)
}

/// A changed document is copied after the interval, at once when the window loses the focus, and not again until it
/// changes; undoing to the saved state or the end of the run takes the copy away.
#[test]
fn changed_documents_are_copied_on_the_interval_and_saved_ones_are_not() {
    let mut s = Session::with_document();
    let log = Arc::new(Mutex::new(Log::default()));
    s.recovery_start(Some(Box::new(Fake(Arc::clone(&log)))));
    let id = s.active().unwrap().id;
    assert_eq!(s.recovery_tick(0.0, false).next, None, "nothing changed");
    s.execute("glyph.newGlyph", &json!({"name": "recoverA"})).unwrap();
    assert_eq!(s.recovery_tick(100.0, false).next, Some(INTERVAL));
    assert!(calls(&log).is_empty());
    assert_eq!(s.recovery_tick(120.0, false).next, Some(Duration::from_secs(10)));
    s.recovery_tick(131.0, false);
    assert_eq!(calls(&log), [format!("write {id}")]);
    s.recovery_tick(140.0, false);
    assert!(calls(&log).is_empty(), "no change, no copy");

    s.execute("glyph.newGlyph", &json!({"name": "recoverB"})).unwrap();
    // The interval counts from the last copy, at 131.
    s.recovery_tick(145.0, false);
    assert!(calls(&log).is_empty(), "within the interval");
    s.recovery_tick(146.0, true);
    assert_eq!(calls(&log), [format!("write {id}")], "the window lost the focus");

    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    assert!(!s.active().unwrap().modified());
    s.recovery_tick(300.0, false);
    assert_eq!(calls(&log), [format!("discard {id}")], "an unchanged document has no copy");

    s.execute("glyph.newGlyph", &json!({"name": "recoverC"})).unwrap();
    s.recovery_tick(1000.0, false);
    s.recovery_tick(1001.0, true);
    calls(&log);
    s.recovery_finish();
    assert_eq!(calls(&log), [format!("discard {id}"), "finish".into()]);
    assert_eq!(s.recovery_tick(2000.0, true).next, None);
    assert!(calls(&log).is_empty(), "nothing is copied once the run ends");
}

/// A failed copy is told once until one works again, and is tried again after longer and longer; losing the focus does
/// not hurry it.
#[test]
fn a_failed_copy_is_reported_once_and_written_again() {
    let mut s = edited("recoverA");
    let log = Arc::new(Mutex::new(Log::default()));
    s.recovery_start(Some(Box::new(Fake(Arc::clone(&log)))));
    let id = s.active().unwrap().id;
    let write = [format!("write {id}")];
    let mut now = 1000.0;
    s.recovery_tick(now, false);
    now += 31.0;
    s.recovery_tick(now, false);
    assert_eq!(calls(&log), write);
    let fail =
        |log: &Arc<Mutex<Log>>| log.lock().unwrap().problem = Some(Problem { documents: vec![(id, "the disk is full".into())], lasting: vec![] });
    for (told, wait) in [(true, 30.0), (false, 60.0), (false, 120.0), (false, 240.0), (false, 480.0), (false, 600.0), (false, 600.0)] {
        fail(&log);
        let tick = s.recovery_tick(now, true);
        assert_eq!((tick.failure.is_some(), tick.next), (told, Some(Duration::from_secs_f64(wait))), "{now}");
        assert!(calls(&log).is_empty(), "the window lost the focus");
        now += wait + 1.0;
        s.recovery_tick(now, false);
        assert_eq!(calls(&log), write, "the unsaved work has no copy yet");
    }
    log.lock().unwrap().written = vec![(id, Duration::from_millis(5))];
    let tick = s.recovery_tick(now, false);
    assert_eq!((tick.next, tick.works_again), (None, true), "nothing changed since");
    s.execute("glyph.newGlyph", &json!({"name": "recoverB"})).unwrap();
    s.recovery_tick(now + 31.0, false);
    assert_eq!(calls(&log), write);
    fail(&log);
    assert!(s.recovery_tick(now + 32.0, false).failure.is_some(), "told again after one that worked");
}

/// While a copy is written no other begins and the window looks for its end, also when it is at rest; one that took long
/// is followed by a longer pause.
#[test]
fn copies_that_take_long_are_made_one_at_a_time_and_less_often() {
    let mut s = edited("recoverA");
    let log = Arc::new(Mutex::new(Log::default()));
    s.recovery_start(Some(Box::new(Fake(Arc::clone(&log)))));
    let id = s.active().unwrap().id;
    let write = [format!("write {id}")];
    s.recovery_tick(0.0, false);
    s.recovery_tick(31.0, false);
    assert_eq!(calls(&log), write);
    log.lock().unwrap().busy = true;
    s.execute("glyph.newGlyph", &json!({"name": "recoverB"})).unwrap();
    assert_eq!(s.recovery_tick(70.0, false).next, Some(Duration::from_secs(1)));
    s.recovery_tick(71.0, true);
    assert!(calls(&log).is_empty(), "one is being written");
    {
        let mut log = log.lock().unwrap();
        (log.busy, log.written) = (false, vec![(id, Duration::from_secs(20))]);
    }
    s.recovery_tick(72.0, false);
    assert_eq!(calls(&log), write, "the focus was lost while it was written, 40 seconds after the last began");
    s.execute("glyph.newGlyph", &json!({"name": "recoverC"})).unwrap();
    assert_eq!(s.recovery_tick(112.0, false).next, Some(Duration::from_secs(160)), "ten times what the last took");
    s.recovery_tick(272.0, false);
    assert_eq!(calls(&log), write);
}

/// The window is at rest and looks again only when it is told to: also when a copy ends while the tick runs, or was asked
/// for in it.
#[test]
fn the_end_of_a_copy_is_always_asked_for() {
    let mut s = edited("recoverA");
    let log = Arc::new(Mutex::new(Log::default()));
    s.recovery_start(Some(Box::new(Fake(Arc::clone(&log)))));
    s.recovery_tick(0.0, false);
    // It fails at once: the host is not busy by the end of the tick.
    assert_eq!(s.recovery_tick(31.0, false).next, Some(Duration::from_secs(1)));
    assert_eq!(s.recovery_tick(32.0, false).next, None);
    s.execute("glyph.newGlyph", &json!({"name": "recoverB"})).unwrap();
    {
        let mut log = log.lock().unwrap();
        (log.busy, log.ends) = (true, true);
    }
    assert_eq!(s.recovery_tick(70.0, false).next, Some(Duration::from_secs(1)), "it ended after the first question");
}

/// The shorter pause of a lost focus holds until the copy is made, and one that can only fail again waits for a change.
/// What is no copy of unsaved work is told apart from it.
#[test]
fn a_lost_focus_a_lasting_failure_and_other_trouble_are_kept_apart() {
    let mut s = edited("recoverA");
    let log = Arc::new(Mutex::new(Log::default()));
    s.recovery_start(Some(Box::new(Fake(Arc::clone(&log)))));
    let id = s.active().unwrap().id;
    s.recovery_tick(0.0, true);
    log.lock().unwrap().written = vec![(id, Duration::from_secs(20))];
    s.execute("glyph.newGlyph", &json!({"name": "recoverB"})).unwrap();
    assert_eq!(s.recovery_tick(10.0, true).next, Some(Duration::from_secs(30)));
    assert_eq!(s.recovery_tick(20.0, false).next, Some(Duration::from_secs(20)), "the focus was lost before");
    calls(&log);
    s.recovery_tick(40.0, false);
    assert_eq!(calls(&log), [format!("write {id}")]);

    log.lock().unwrap().problem = Some(Problem { documents: vec![(id, "too large".into())], lasting: vec![id] });
    let tick = s.recovery_tick(41.0, false);
    assert_eq!((tick.failure.is_some(), tick.next), (true, None));
    s.recovery_tick(9000.0, true);
    assert!(calls(&log).is_empty(), "the same font fails again");
    s.execute("glyph.newGlyph", &json!({"name": "recoverC"})).unwrap();
    s.recovery_tick(9001.0, false);
    assert_eq!(calls(&log), [format!("write {id}")]);

    log.lock().unwrap().trouble = Some("a copy is in use".into());
    let tick = s.recovery_tick(9002.0, false);
    assert_eq!((tick.trouble.is_some(), tick.failure), (true, None));
}

/// A document whose copies fail keeps no other one hurried: after a lost focus each gets one copy sooner, not all that follow.
#[test]
fn a_lost_focus_hurries_one_copy_of_each_document() {
    let mut s = edited("a0");
    let log = Arc::new(Mutex::new(Log::default()));
    s.recovery_start(Some(Box::new(Fake(Arc::clone(&log)))));
    let bad = s.active().unwrap().id;
    s.recovery_tick(0.0, true);
    log.lock().unwrap().problem = Some(Problem { documents: vec![(bad, "the disk is nearly full".into())], lasting: vec![] });
    s.recovery_tick(1.0, false);
    s.execute("file.new", &json!({})).unwrap();
    s.execute("glyph.newGlyph", &json!({"name": "b0"})).unwrap();
    let good = s.active().unwrap().id;
    assert_ne!(bad, good);
    calls(&log);
    s.recovery_tick(2.0, true);
    assert_eq!(calls(&log), [format!("write {good}")]);
    log.lock().unwrap().written = vec![(good, Duration::from_millis(10))];
    for n in 1..25 {
        s.execute("glyph.newGlyph", &json!({"name": format!("b{n}")})).unwrap();
        s.recovery_tick(2.0 + f64::from(n), false);
        assert!(!calls(&log).contains(&format!("write {good}")), "{n} seconds after its last copy");
    }
    s.recovery_tick(33.0, false);
    assert!(calls(&log).contains(&format!("write {good}")));
}

/// What the thread of a [`Worker`] does, in order.
enum Work {
    Copy { document: u64, revision: u64, stopped: bool },
    Discard(u64),
}

/// A host whose thread works when the test says so, with an end drawn for each copy.
#[derive(Default)]
struct Worker {
    dice: u64,
    /// Every copy works.
    calm: bool,
    work: VecDeque<Work>,
    /// The revision each document's copy on disk holds.
    kept: BTreeMap<u64, u64>,
    /// The revisions whose copies can only fail again.
    lasting: BTreeSet<(u64, u64)>,
    written: Vec<(u64, Duration)>,
    problem: Option<Problem>,
    /// The next question whether a copy is written is followed by the end of one.
    ends: bool,
    /// What the session was answered and what it asked for since the test looked.
    busy: bool,
    told_written: Vec<u64>,
    told_failed: Vec<u64>,
    asked: Vec<(u64, u64)>,
    discarded: Vec<u64>,
}

impl Worker {
    /// A number below `n`; the same ones on every run (xorshift64).
    fn roll(&mut self, n: u64) -> u64 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 7;
        self.dice ^= self.dice << 17;
        (self.dice >> 20) % n
    }

    fn step(&mut self) {
        match self.work.pop_front() {
            None => {}
            Some(Work::Discard(document)) => {
                self.kept.remove(&document);
            }
            Some(Work::Copy { document, revision, stopped }) => match if self.calm { 0 } else { self.roll(8) } {
                0..4 => {
                    self.kept.insert(document, revision);
                    let took = Duration::from_secs(self.roll(60));
                    self.written.push((document, took));
                }
                4..6 if stopped => {}
                end => {
                    let problem = self.problem.get_or_insert_with(|| Problem { documents: vec![], lasting: vec![] });
                    problem.documents.push((document, format!("no room for {document}")));
                    if end == 7 {
                        problem.lasting.push(document);
                        self.lasting.insert((document, revision));
                    }
                }
            },
        }
    }
}

struct Working(Arc<Mutex<Worker>>);

impl RecoveryHost for Working {
    fn leftovers(&mut self) -> Vec<Leftover> {
        Vec::new()
    }
    fn offered(&mut self, _: &str) {}
    fn write(&mut self, snapshot: Snapshot) {
        let (document, revision) = (snapshot.document, snapshot.revision);
        let mut w = self.0.lock().unwrap();
        w.asked.push((document, revision));
        w.work.push_back(Work::Copy { document, revision, stopped: false });
    }
    fn discard(&mut self, id: u64) {
        let mut w = self.0.lock().unwrap();
        for work in &mut w.work {
            if let Work::Copy { document, stopped, .. } = work {
                *stopped |= *document == id;
            }
        }
        w.discarded.push(id);
        w.work.push_back(Work::Discard(id));
    }
    fn adopt(&mut self, _: u64, _: &str) {}
    fn remove(&mut self, _: &str) {}
    fn problem(&mut self) -> Option<Problem> {
        let mut w = self.0.lock().unwrap();
        let problem = w.problem.take();
        w.told_failed = problem.iter().flat_map(|p| p.documents.iter().map(|(id, _)| *id)).collect();
        problem
    }
    fn busy(&mut self) -> bool {
        let mut w = self.0.lock().unwrap();
        w.busy = w.work.iter().any(|w| matches!(w, Work::Copy { .. }));
        if std::mem::take(&mut w.ends) {
            w.step();
        }
        w.busy
    }
    fn written(&mut self) -> Vec<(u64, Duration)> {
        let mut w = self.0.lock().unwrap();
        let written = std::mem::take(&mut w.written);
        w.told_written = written.iter().map(|(id, _)| *id).collect();
        written
    }
    fn finish(&mut self) {}
}

/// The rules of the copies over drawn sequences of edits, undos, saves, closes, lost focuses and ends of copies, with up
/// to four documents:
/// - a copy is asked for only while none is written, for unsaved work, and not again for a state that has one or can have none;
/// - only a saved or closed document's copy is taken away;
/// - a failure is told when unsaved work loses its copy to it and none was told since its last whole one, and its end is told;
/// - once copies work, all unsaved work gets one, no other stays, and the session comes to rest.
#[test]
fn copies_keep_their_rules_in_any_order_of_events() {
    let dir = folder("order");
    std::fs::create_dir_all(&dir).unwrap();
    let (mut names, mut told) = (0, 0);
    for run in 1..=150u64 {
        let worker = Arc::new(Mutex::new(Worker { dice: run.wrapping_mul(0x9E37_79B9_7F4A_7C15), ..Worker::default() }));
        let mut s = Session::with_document();
        s.recovery_start(Some(Box::new(Working(Arc::clone(&worker)))));
        let roll = |n: u64| worker.lock().unwrap().roll(n);
        let (mut now, mut known, mut failing) = (0.0, BTreeSet::new(), BTreeSet::new());
        for step in 0..100 {
            let calm = step >= 60;
            let mut lost = false;
            if calm {
                let mut w = worker.lock().unwrap();
                w.calm = true;
                w.step();
                w.step();
            } else {
                match roll(12) {
                    0..4 => {
                        names += 1;
                        let _ = s.execute("glyph.newGlyph", &json!({"name": format!("g{names}")}));
                    }
                    4 => drop(s.execute("edit.undo", &json!({}))),
                    5 => {
                        let id = s.active().map(|d| d.id);
                        if let Some(id) = id {
                            s.execute("file.saveAs", &json!({"path": dir.join(format!("{id}.glyphcraft")), "force": true})).unwrap();
                        }
                    }
                    6 => drop(s.execute("file.close", &json!({"discard": true}))),
                    7 if s.documents().len() < 4 => drop(s.execute("file.new", &json!({})).unwrap()),
                    8 => lost = true,
                    9 => worker.lock().unwrap().ends = true,
                    10 => drop(s.execute("document.showNext", &json!({}))),
                    _ => worker.lock().unwrap().step(),
                }
                // Some events fall between the same two ticks.
                if roll(4) == 0 {
                    continue;
                }
            }
            now += if calm { 700.0 } else { [0.0, 1.0, 20.0, 300.0][roll(4) as usize] };
            let kept = worker.lock().unwrap().kept.clone();
            let tick = s.recovery_tick(now, lost);
            let unsaved: BTreeMap<u64, u64> = s.documents().iter().filter(|d| d.font_modified()).map(|d| (d.id, d.revision)).collect();
            let mut w = worker.lock().unwrap();
            let at = format!("run {run}, step {step}");

            let failed_before = !failing.is_empty();
            failing.retain(|id| !w.told_written.contains(id));
            let mut untold = None;
            for id in std::mem::take(&mut w.told_failed) {
                if unsaved.contains_key(&id) && known.contains(&id) && failing.insert(id) {
                    untold.get_or_insert(format!("no room for {id}"));
                }
            }
            failing.retain(|id| unsaved.contains_key(id));
            known.retain(|id| unsaved.contains_key(id));
            told += u32::from(untold.is_some());
            assert_eq!(tick.failure, untold, "{at}: a failure");
            assert_eq!(tick.works_again, failed_before && failing.is_empty(), "{at}: the end of the failures");

            for id in std::mem::take(&mut w.discarded) {
                assert!(!unsaved.contains_key(&id), "{at}: the copy of unsaved work goes");
            }
            for (id, revision) in std::mem::take(&mut w.asked) {
                assert!(!w.busy, "{at}: two at a time");
                assert_eq!(unsaved.get(&id), Some(&revision), "{at}");
                assert!(kept.get(&id) != Some(&revision) && !w.lasting.contains(&(id, revision)), "{at}: once more for nothing");
                known.insert(id);
            }
            if step == 99 {
                let wanted: BTreeMap<u64, u64> = unsaved.into_iter().filter(|(id, revision)| !w.lasting.contains(&(*id, *revision))).collect();
                let kept: BTreeMap<u64, u64> = w.kept.iter().map(|(id, r)| (*id, *r)).filter(|(id, _)| wanted.contains_key(id)).collect();
                assert_eq!(kept, wanted, "{at}: work without a copy");
                let stray = w.kept.keys().find(|id| !s.documents().iter().any(|d| d.id == **id && d.font_modified()));
                assert_eq!((stray, tick.next), (None, None), "{at}: a copy nobody needs, or no rest");
            }
        }
    }
    assert!(told > 50, "{told} failures were told");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An edit while the copy is written goes into the next one: a copy holds the font as it was when it was asked for.
#[test]
fn a_copy_holds_one_state_of_the_font() {
    let dir = folder("state");
    let mut s = edited("before");
    s.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    copy_now(&mut s);
    let asked = Arc::clone(&s.active().unwrap().font);
    s.execute("glyph.newGlyph", &json!({"name": "after"})).unwrap();
    drop(s);
    let copy = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == recovery::EXTENSION));
    let read = glyphcraft_format::load(&std::fs::read(copy.unwrap()).unwrap()).unwrap();
    assert_eq!(read, *asked);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A recovered document is copied at once under the key it came from, and its Save asks before it replaces the file it
/// came from.
#[test]
fn a_recovered_document_adopts_its_copy_and_keeps_its_file_safe() {
    let dir = folder("original");
    std::fs::create_dir_all(&dir).unwrap();
    let original = dir.join("Original.glyphcraft");
    std::fs::write(&original, recovery::encode(&Session::with_document().active().unwrap().font).unwrap()).unwrap();
    let before = std::fs::read(&original).unwrap();
    let copy = dir.join("doc-x-1.glyphcraft");
    let work = edited("recoveredGlyph");
    std::fs::write(&copy, recovery::encode(&work.active().unwrap().font).unwrap()).unwrap();
    std::fs::write(
        dir.join("doc-x-1.json"),
        serde_json::to_vec(&json!({"name": "Work", "original": original, "extension": "glyphcraft", "revision": 1})).unwrap(),
    )
    .unwrap();

    let mut s = Session::new();
    s.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    let found = pending(&mut s);
    assert_eq!((found[0]["key"].as_str(), found[0]["title"].as_str()), (Some("doc-x-1"), Some("Work")));
    let reply = s.execute("app.recoverDocuments", &json!({"key": "doc-x-1", "answer": "recover"})).unwrap();
    let doc = s.active().unwrap();
    assert_eq!((doc.title.as_str(), doc.path.as_deref()), ("Work", Some(original.as_path())));
    assert!(doc.modified() && *doc.font == *work.active().unwrap().font, "{reply}");
    let error = s.execute("file.save", &json!({})).unwrap_err().to_string();
    assert!(error.contains("changed on disk"), "{error}");
    assert_eq!(std::fs::read(&original).unwrap(), before, "the user's file is untouched");
    // Written again at once under the key it came from, so no other run offers the old copy.
    s.recovery_tick(0.0, false);
    s.recovery_finish();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two runs that list the same copy: the first opens it and has it from then on. The other opens a copy of its own or
/// discards what it was asked about, and neither touches the work of the first.
#[test]
fn a_copy_two_runs_were_offered_stays_with_the_one_that_took_it() {
    let start = |dir: &Path| {
        let mut s = Session::new();
        s.recovery_start(Some(Box::new(Copies::at(dir).unwrap())));
        s
    };
    let work = |s: &Session| Arc::clone(&s.active().unwrap().font);
    for answer in ["recover", "discard"] {
        let dir = folder(&format!("two-runs-{answer}"));
        let mut gone = edited("leftGlyph");
        gone.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
        copy_now(&mut gone);
        drop(gone);

        let (mut one, mut other) = (start(&dir), start(&dir));
        let key = pending(&mut one)[0]["key"].clone();
        assert_eq!(pending(&mut other)[0]["key"], key, "both are offered the copy");
        one.execute("app.recoverDocuments", &json!({"key": key, "answer": "recover"})).unwrap();
        one.execute("glyph.newGlyph", &json!({"name": "byOne"})).unwrap();
        other.execute("app.recoverDocuments", &json!({"key": key, "answer": answer})).unwrap();
        let mut kept = vec![work(&one)];
        if answer == "recover" {
            other.execute("glyph.newGlyph", &json!({"name": "byOther"})).unwrap();
            kept.push(work(&other));
        }
        copy_now(&mut one);
        copy_now(&mut other);
        drop(one);
        drop(other);

        let mut next = start(&dir);
        let left = pending(&mut next);
        assert_eq!(left.len(), kept.len(), "{answer}: {left:?}");
        let found: Vec<Arc<_>> = left
            .iter()
            .map(|copy| {
                next.execute("app.recoverDocuments", &json!({"key": copy["key"], "answer": "recover"})).unwrap();
                work(&next)
            })
            .collect();
        for font in &kept {
            assert!(found.iter().any(|f| **f == **font), "{answer}: the work of a run is lost");
        }
        drop(next);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// While automation roots are in force the copies are neither listed nor answered for, alone or in a batch, and the
/// refusal names no path. The copies stay, and without roots they are offered as before.
#[test]
fn copies_are_refused_to_a_confined_agent() {
    use glyphcraft_engine::file_access::{AutomationRoots, confine};

    let dir = folder("confined");
    let inside = std::env::temp_dir().join(format!("glyphcraft-engine-recovery-roots-{}", std::process::id()));
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("doc-x-1.glyphcraft");
    std::fs::write(&copy, recovery::encode(&edited("recoveredGlyph").active().unwrap().font).unwrap()).unwrap();
    let original = dir.join("Secret.glyphcraft");
    std::fs::write(
        dir.join("doc-x-1.json"),
        serde_json::to_vec(&json!({"name": "Work", "original": original, "extension": "glyphcraft", "revision": 1})).unwrap(),
    )
    .unwrap();
    let mut s = Session::new();
    s.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    let roots = AutomationRoots::new(Some(&inside), Some(&inside)).unwrap().unwrap();
    let documents = s.documents().len();
    confine(Some(&roots), || {
        for params in [json!({}), json!({"answer": "recover"}), json!({"key": "doc-x-1", "answer": "discard"}), json!({"answer": "later"})] {
            let batch = json!({"steps": [{"command": "app.recoverDocuments", "params": params}]});
            for refused in [s.execute("app.recoverDocuments", &params), s.execute("command.batch", &batch)] {
                let e = refused.unwrap_err().to_string();
                assert!(e.contains("confined"), "{e}");
                assert!(!e.contains("Secret") && !e.contains("Work") && !e.contains(&*dir.to_string_lossy()), "{e}");
            }
        }
    });
    assert_eq!(s.documents().len(), documents, "nothing opened");
    assert!(copy.exists(), "nothing was removed");
    assert_eq!(pending(&mut s)[0]["original"].as_str(), original.to_str());
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&inside);
}

/// A project with unsaved changes is copied like a font; the next run is offered it and opens it equal, carrying the
/// file it came from, and saving or closing takes the copy away.
#[test]
fn a_project_copy_comes_back_equal() {
    let dir = folder("project");
    let out = dir.join("out");
    let file = dir.join("web.glyphcraftproject");
    let mut first = Session::new();
    first.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    first.execute("file.newProject", &json!({})).unwrap();
    first.execute("project.save", &json!({"path": file.to_string_lossy()})).unwrap();
    first.execute("project.setExportDestination", &json!({"folder": out.to_string_lossy()})).unwrap();
    let data = Arc::clone(&first.projects()[0].data);
    assert!(first.projects()[0].modified());
    copy_now(&mut first);
    drop(first);

    let mut next = Session::new();
    next.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    let found = pending(&mut next);
    assert_eq!((found.len(), found[0]["title"].as_str()), (1, Some("web")));
    assert_eq!(found[0]["original"].as_str(), file.to_str());
    let reply = next.execute("app.recoverDocuments", &json!({"answer": "recover"})).unwrap();
    assert_eq!(reply["pending"].as_array().unwrap().len(), 0);
    let project = &next.projects()[0];
    assert!(project.modified(), "the file holds the project without the destination");
    assert_eq!(project.path.as_deref(), Some(file.as_path()));
    assert_eq!(*project.data, *data);
    assert_eq!(reply["recovered"]["project"]["id"].as_u64(), Some(project.id));

    // Saved: the copy goes.
    next.execute("project.save", &json!({})).unwrap();
    next.recovery_tick(0.0, false);
    next.recovery_finish();
    drop(next);
    let mut last = Session::new();
    last.recovery_start(Some(Box::new(Copies::at(&dir).unwrap())));
    assert!(pending(&mut last).is_empty());
    drop(last);
    let _ = std::fs::remove_dir_all(&dir);
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() { copy_tree(&entry.path(), &to) } else { std::fs::copy(entry.path(), to).map(|_| ()).unwrap() }
    }
}

/// A process can be killed at any step of a save that writes many files. The next start then offers the whole font, and
/// saving it to the same place works, also where the save was the first one there, brought a new UFO or went over another
/// font. What was half-written is no part of the font that is there.
#[test]
fn a_save_of_a_folder_that_is_killed_anywhere_leaves_the_whole_font_to_recover() {
    use std::cell::RefCell;
    use std::rc::Rc;
    for name in ["Font.ufo", "Font.glyphspackage", "Font.designspace", "Font.glyphcraft"] {
        let base = folder(&format!("killed-save-{name}"));
        let (world, kills) = (base.join("world"), base.join("kills"));
        std::fs::create_dir_all(world.join("fonts")).unwrap();
        let format = if name.ends_with("glyphcraft") { "glyphcraftfolder" } else { name.split_once('.').unwrap().1 };
        let path = world.join("fonts").join(name);
        // The first save, one of a font that is there, and a font with a file of its own saved over another.
        for case in ["first", "again", "over another"] {
            let _ = std::fs::remove_dir_all(world.join("copies"));
            let _ = std::fs::remove_dir_all(&kills);
            let mut s = Session::with_document();
            s.recovery_start(Some(Box::new(Copies::at(&world.join("copies")).unwrap())));
            s.execute("glyph.newGlyph", &json!({"name": "gone"})).unwrap();
            std::fs::remove_dir_all(world.join("fonts")).unwrap();
            std::fs::create_dir_all(world.join("fonts")).unwrap();
            if case != "first" {
                s.execute("file.saveAs", &json!({"path": path, "format": format})).unwrap();
                s.recovery_tick(0.0, false);
                if case == "over another" {
                    let own = world.join("fonts").join(format!("Own{name}"));
                    s.execute("file.saveAs", &json!({"path": own, "format": format})).unwrap();
                }
                s.execute("glyph.removeGlyph", &json!({"glyphs": ["gone"]})).unwrap();
                if name.ends_with("designspace") {
                    s.execute("font.master.add", &json!({"name": "Bold"})).unwrap();
                }
            }
            for glyph in ["one", "two"] {
                s.execute("glyph.newGlyph", &json!({"name": glyph})).unwrap();
            }
            let steps = Rc::new(RefCell::new(0));
            let (count, from, to) = (Rc::clone(&steps), world.clone(), kills.clone());
            glyphcraft_engine::folder_save::watch(Some(Box::new(move || {
                copy_tree(&from, &to.join(count.borrow().to_string()));
                *count.borrow_mut() += 1;
            })));
            let whole = Arc::clone(&s.active().unwrap().font);
            let saved = if case == "again" {
                s.execute("file.save", &json!({"path": path}))
            } else {
                s.execute("file.saveAs", &json!({"path": path, "format": format, "force": true}))
            };
            glyphcraft_engine::folder_save::watch(None);
            saved.unwrap();
            drop(s);
            let steps = *steps.borrow();
            assert!(steps > 6, "{name}: {steps}");
            for step in 0..steps {
                std::fs::remove_dir_all(&world).unwrap();
                copy_tree(&kills.join(step.to_string()), &world);
                let mut next = Session::new();
                next.recovery_start(Some(Box::new(Copies::at(&world.join("copies")).unwrap())));
                assert_eq!(pending(&mut next).len(), 1, "{name}, {case}, step {step}");
                next.execute("app.recoverDocuments", &json!({"answer": "recover"})).unwrap();
                assert_eq!(next.active().unwrap().path.as_ref(), Some(&path), "{name}, {case}, step {step}");
                let names = |s: &Session| s.active().unwrap().font.glyphs.iter().map(|g| g.name.to_string()).collect::<BTreeSet<_>>();
                let glyphs = whole.glyphs.iter().map(|g| g.name.to_string()).collect::<BTreeSet<_>>();
                assert_eq!(names(&next), glyphs, "{name}, step {step}");
                let again = next.execute("file.save", &json!({"path": path, "force": true}));
                assert!(again.is_ok(), "{name}, {case}, step {step}: {again:?}");
                let mut read = Session::new();
                read.execute("file.open", &json!({"path": path})).unwrap();
                assert_eq!(names(&read), glyphs, "{name}, {case}, step {step}");
                let files = &read.active().unwrap().font.files.0;
                assert!(!files.keys().any(|file| file.ends_with(".craft_tmp")), "{name}, {case}, step {step}");
                assert_eq!(read.active().unwrap().font.masters.len(), whole.masters.len(), "{name}, step {step}");
            }
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
