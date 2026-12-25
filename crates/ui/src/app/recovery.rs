//! Recovery of unsaved work, in the window.
//!
//! The engine decides what is copied and when, and answers for the copies an earlier run left
//! (`glyphcraft_engine::recovery`, command `app.recoverDocuments`). The window supplies the host that keeps the copies
//! ([`RecoveryHost`]), ticks the engine each frame with the input time and the focus, says once when work has no copy
//! and why, and asks about each leftover in the Recover dialog: Recover opens the copy as a document with unsaved
//! changes, Discard removes it, Escape keeps it for the next start.
//!
//! Rows: `app.recoverDocuments`, `app.crashReportOnNextLaunch`.

use std::time::Duration;

use craft::ui::dialog::{DialogHost, DialogResult, RecoveredDocument, RecoveryAnswer, RecoveryChoice, RecoveryDialog};
pub use glyphcraft_engine::recovery::{INTERVAL, Leftover, MAX_DOCUMENTS, Problem, RecoveryHost, Snapshot};
use serde_json::{Map, Value, json};

use super::GlyphCraftApp;

/// The command that reports and answers.
pub const RECOVER: &str = "app.recoverDocuments";

/// How the line about work without a copy begins. The window keeps the line until the person has seen it.
pub const NOT_COPIED: &str = "Your unsaved work has no safety copy. You can go on and save it. The reason:";

/// What the window keeps of the recovery.
#[derive(Default)]
pub struct Recovery {
    focused: bool,
    /// The copy the open dialog asks about: its answer is for that one, whatever was answered meanwhile.
    asked: Option<String>,
    /// That the folder of copies is in disorder was shown once; the log has the first case of each tick.
    trouble_shown: bool,
}

/// Lists what an earlier run left, when the window opens.
pub fn start(app: &mut GlyphCraftApp, host: Option<Box<dyn RecoveryHost>>) {
    app.session.recovery_start(host);
}

/// Hands the host what changed. Returns how long until it has more to write.
pub fn tick(app: &mut GlyphCraftApp, ctx: &egui::Context) -> Option<Duration> {
    let (now, focused) = ctx.input(|i| (i.time, i.focused));
    tick_at(app, now, focused)
}

fn tick_at(app: &mut GlyphCraftApp, now: f64, focused: bool) -> Option<Duration> {
    let lost_focus = std::mem::replace(&mut app.recovery.focused, focused) && !focused;
    let tick = app.session.recovery_tick(now, lost_focus);
    if let Some(text) = &tick.trouble {
        log::warn!("recovery copies: {text}");
    }
    if let Some(why) = tick.failure {
        log::warn!("recovery copies: {why}");
        app.status = format!("{NOT_COPIED} {why}");
        app.status_failed = true;
    } else if tick.works_again && app.status.starts_with(NOT_COPIED) {
        app.status.clear();
    } else if let Some(why) = tick.trouble.filter(|_| !std::mem::replace(&mut app.recovery.trouble_shown, true)) {
        app.status = format!("The folder of safety copies could not be put in order. The reason: {why}");
    }
    tick.next
}

/// The window closes and every document was saved or left unsaved on purpose: no copy of this run stays.
pub fn finish(app: &mut GlyphCraftApp) {
    app.session.recovery_finish();
}

/// `ui.inspect`'s `recovery`, with the copies this thread may know of.
pub fn inspect(app: &GlyphCraftApp, out: &mut Map<String, Value>) {
    let original = |l: &Leftover| l.original.as_ref().map(|p| p.to_string_lossy().into_owned());
    let pending: Vec<Value> = app
        .session
        .recovery_pending()
        .iter()
        .filter(|l| l.told())
        .map(|l| json!({"key": l.key, "title": l.title, "original": original(l), "ageSeconds": l.age.as_secs()}))
        .collect();
    out.insert("recovery".into(), json!({ "pending": pending }));
}

/// Asks about the first copy left; the next one once it is answered.
pub fn run_dialog(host: &mut DialogHost, app: &mut GlyphCraftApp) {
    if let Some(result) = host.take::<RecoveryDialog>() {
        let answer = match result {
            DialogResult::Ok(RecoveryChoice { answer: RecoveryAnswer::Recover, .. }) => "recover",
            DialogResult::Ok(RecoveryChoice { answer: RecoveryAnswer::Discard, .. }) => "discard",
            _ => "later",
        };
        // A copy the control channel answered for meanwhile is no longer pending.
        let key = app.recovery.asked.take().filter(|key| app.session.recovery_pending().iter().any(|l| l.key == *key));
        if let Some(key) = key {
            match app.run_command(RECOVER, json!({ "key": key, "answer": answer })) {
                Ok(reply) => {
                    if let Some(title) = reply.pointer("/recovered/title").and_then(Value::as_str) {
                        app.status = format!("Recovered `{title}`: it is not saved yet");
                        app.view.start.open = false;
                    }
                }
                Err(e) => app.status = e,
            }
        }
        return;
    }
    if host.is_open::<RecoveryDialog>() {
        return;
    }
    let first = app.session.recovery_pending().first().map(|l| (l.key.clone(), l.title.clone(), l.age));
    if let Some((key, title, age)) = first {
        app.recovery.asked = Some(key.clone());
        app.session.recovery_offered(&key);
        host.open(RecoveryDialog::new(RecoveredDocument::new(key, title, age)));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use glyphcraft_engine::file_access;
    use glyphcraft_engine::model::Font;

    use super::*;
    use crate::testing::TestApp;

    #[derive(Default)]
    struct Log {
        calls: Vec<String>,
        leftovers: Vec<Leftover>,
        problem: Option<Problem>,
        written: Vec<(u64, Duration)>,
        trouble: Option<String>,
    }

    struct Fake(Arc<Mutex<Log>>);

    impl Fake {
        fn call(&self, text: String) {
            self.0.lock().unwrap().calls.push(text);
        }
    }

    impl RecoveryHost for Fake {
        fn leftovers(&mut self) -> Vec<Leftover> {
            self.0.lock().unwrap().leftovers.clone()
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
        fn written(&mut self) -> Vec<(u64, Duration)> {
            std::mem::take(&mut self.0.lock().unwrap().written)
        }
        fn trouble(&mut self) -> Option<String> {
            self.0.lock().unwrap().trouble.take()
        }
        fn finish(&mut self) {
            self.call("finish".into());
        }
    }

    fn calls(log: &Arc<Mutex<Log>>) -> Vec<String> {
        std::mem::take(&mut log.lock().unwrap().calls)
    }

    /// That unsaved work has no copy is said until it has one again; a copy nobody needs that stays is no such failure.
    #[test]
    fn work_without_a_copy_is_told_until_it_has_one() {
        let log = Arc::new(Mutex::new(Log::default()));
        let mut t = TestApp::new();
        start(&mut t.app, Some(Box::new(Fake(Arc::clone(&log)))));
        t.ok("engine.execute", json!({"command": "glyph.newGlyph", "params": {"name": "recoverA"}}));
        let id = t.app.session.active().unwrap().id;
        tick_at(&mut t.app, 1000.0, true);
        tick_at(&mut t.app, 1001.0, false);
        log.lock().unwrap().problem = Some(Problem { documents: vec![(id, "the disk is full".into())], lasting: vec![] });
        tick_at(&mut t.app, 1002.0, false);
        assert!(t.app.status.starts_with(NOT_COPIED) && t.app.status.ends_with("the disk is full") && t.app.status_failed);
        tick_at(&mut t.app, 1100.0, false);
        log.lock().unwrap().written = vec![(id, Duration::from_secs(1))];
        tick_at(&mut t.app, 1101.0, false);
        assert_eq!(t.app.status, "");
        log.lock().unwrap().trouble = Some("in use".into());
        t.app.status_failed = false;
        tick_at(&mut t.app, 1102.0, false);
        assert!(!t.app.status.contains(NOT_COPIED) && t.app.status.ends_with("in use") && !t.app.status_failed);
        t.app.status.clear();
        log.lock().unwrap().trouble = Some("in use".into());
        tick_at(&mut t.app, 1103.0, false);
        assert_eq!(t.app.status, "", "shown once");
    }

    /// The copy of an earlier run opens as a document with unsaved changes; saving over its file asks first. A hostile
    /// copy is refused with a message, and another is discarded.
    #[test]
    fn leftovers_are_recovered_or_discarded() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-ui-recovery-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let font = Font::new("Recovered");
        let original = dir.join("Original.glyphcraft");
        std::fs::write(&original, glyphcraft_engine::recovery::encode(&Font::new("Original")).unwrap()).unwrap();
        let before = std::fs::read(&original).unwrap();
        let copy = dir.join("copy.glyphcraft");
        std::fs::write(&copy, glyphcraft_engine::recovery::encode(&font).unwrap()).unwrap();
        let hostile = dir.join("hostile.glyphcraft");
        std::fs::write(&hostile, "{\"format\": \"nothing of ours\"}").unwrap();
        let leftover = |key: &str, path: &PathBuf, original: Option<PathBuf>| Leftover {
            key: key.into(),
            title: "Work".into(),
            original,
            format: None,
            through: None,
            path: path.clone(),
            age: Duration::from_secs(90),
        };
        let log = Arc::new(Mutex::new(Log {
            leftovers: vec![leftover("a", &copy, Some(original.clone())), leftover("b", &hostile, None), leftover("c", &copy, None)],
            ..Log::default()
        }));
        let mut t = TestApp::new();
        start(&mut t.app, Some(Box::new(Fake(Arc::clone(&log)))));
        t.frames(2);
        assert!(calls(&log).contains(&"offered a".to_string()));
        // An agent confined to a folder answers for nothing and learns no path outside it.
        let inside = dir.join("in");
        std::fs::create_dir_all(&inside).unwrap();
        let shown = |t: &mut TestApp| {
            let pending = t.ok("ui.inspect", json!({}))["recovery"]["pending"].clone();
            pending.as_array().unwrap().iter().map(|copy| (copy["key"].clone(), copy["original"].clone())).collect::<Vec<_>>()
        };
        let never_saved = [(json!("b"), Value::Null), (json!("c"), Value::Null)];
        let mut all = vec![(json!("a"), json!(original.to_string_lossy()))];
        all.extend(never_saved.clone());
        assert_eq!(shown(&mut t), all);
        t.app.control.roots = file_access::AutomationRoots::new(Some(&inside), Some(&inside)).unwrap();
        assert_eq!(shown(&mut t), never_saved, "the work of a file outside is not named");
        for params in [json!({}), json!({"answer": "recover"}), json!({"answer": "discard"})] {
            let error = t.error("engine.execute", json!({"command": RECOVER, "params": params}));
            assert!(error.contains("confined") && !error.contains("Original"), "{error}");
        }
        assert_eq!(t.app.session.recovery_pending().len(), 3, "nothing was answered for");
        t.app.control.roots = None;
        t.ok("engine.execute", json!({"command": RECOVER, "params": {"answer": "recover"}}));
        t.frame();
        let doc = t.app.session.active().unwrap();
        assert!(doc.modified(), "unsaved");
        assert_eq!((doc.title.as_str(), doc.path.as_deref(), doc.font.family_name.as_str()), ("Work", Some(original.as_path()), "Recovered"));
        let id = doc.id;
        let done = calls(&log);
        let at = |call: String| done.iter().position(|c| *c == call).unwrap_or_else(|| panic!("{call}: {done:?}"));
        assert!(at(format!("adopt {id} a")) < at(format!("write {id}")), "the copy is this run's at once");
        // The file is as it was when the work was recovered, so its old state is not told as a change.
        assert!(glyphcraft_engine::cmd::external_changes::changed_on_disk(&t.app.session).is_empty());
        let looks = glyphcraft_engine::cmd::external_changes::looks(&t.app.session);
        assert!(looks.iter().all(|look| look.look(Duration::ZERO) == glyphcraft_engine::cmd::external_changes::Seen::Same));
        let review = t.ok("engine.execute", json!({"command": "file.reviewExternalChanges", "params": {}}));
        assert_eq!((review["changed"].as_bool(), review["saveNeedsForce"].as_bool()), (Some(false), Some(true)), "{review}");
        assert_eq!(t.app.session.font().unwrap().family_name, "Recovered");
        let error = t.error("engine.execute", json!({"command": "file.save", "params": {}}));
        assert!(error.contains("changed on disk"), "{error}");
        assert_eq!(std::fs::read(&original).unwrap(), before, "the user's file is untouched");

        let documents = t.app.session.documents().len();
        assert!(!t.error("engine.execute", json!({"command": RECOVER, "params": {"key": "b", "answer": "recover"}})).is_empty());
        assert_eq!(t.app.session.documents().len(), documents, "nothing opens");
        t.ok("engine.execute", json!({"command": RECOVER, "params": {"answer": "discard"}}));
        assert!(calls(&log).contains(&"remove c".to_string()));
        assert!(t.app.session.recovery_pending().is_empty());
        assert!(!t.error("engine.execute", json!({"command": RECOVER, "params": {"answer": "recover"}})).is_empty());

        t.ok("engine.execute", json!({"command": "file.save", "params": {"force": true}}));
        t.frame();
        assert!(calls(&log).contains(&format!("discard {id}")), "a save takes the copy away");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
