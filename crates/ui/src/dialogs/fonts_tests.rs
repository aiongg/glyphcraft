//! Every dialog that stays with its font, against what can happen to the fonts while it is open. The two fonts are alike
//! down to their title, their glyph names and their layer ids, so what goes to the wrong one would succeed there.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use glyphcraft_window::tabs::TabAct;
use serde_json::{Value, json};

use super::ROWS;
use super::closing_tests::{SETTLE, app, buttons, folder, leaving, modules, press, send, shows};
use super::fonts::Whose;
use crate::app::Msg;
use crate::testing::TestApp;

/// Rows of [`modules`] that open their dialog by the app's state, not by its command.
const BY_STATE: [&str; 4] = ["PreviewAddressDialog", "PasteConflict", "SmartGlyphDialog", "SmartComponentDialog"];

fn run(t: &mut TestApp, id: &str, params: Value) {
    t.ok("engine.execute", json!({"command": id, "params": params}));
}

/// The window over two fonts alike, the first in front.
fn twins() -> TestApp {
    let twin = |s: &mut Session| {
        let font = Font::clone(s.font().unwrap());
        s.add_document(font, None).unwrap();
        s.execute("document.activate", &json!({"index": 0})).unwrap();
    };
    app(Some(twin), false)
}

fn ids(t: &TestApp) -> Vec<u64> {
    t.app.session.documents().iter().map(|d| d.id).collect()
}

fn front(t: &TestApp) -> Option<u64> {
    t.app.session.active().map(|d| d.id)
}

fn font(t: &TestApp, id: u64) -> Arc<Font> {
    Arc::clone(&t.app.session.documents().iter().find(|d| d.id == id).unwrap().font)
}

/// The rows whose dialog is open for a font, with the font.
fn open(t: &TestApp) -> Vec<(&'static str, Option<u64>)> {
    ROWS.iter().filter_map(|row| Some((row.name, t.app.dialog_fonts.about(row.name)?.font()))).collect()
}

/// A dialog stays with its font when another one comes to the front, also after an undo there; its buttons change nothing in
/// the other font; a script may change its font under it; it closes with its font; and asked for again it is for the font
/// in front.
#[test]
fn a_dialog_stays_with_its_font() {
    let dir = folder("fonts");
    let (tried, wrong) = std::thread::scope(|scope| {
        let cases = ["another font", "a script", "closed", "asked again"].map(|case| {
            scope.spawn({
                let dir = &dir;
                move || faults(dir, case)
            })
        });
        let (mut tried, mut wrong) = (BTreeSet::new(), Vec::new());
        for case in cases {
            let (names, faults) = case.join().unwrap();
            tried.extend(names);
            wrong.extend(faults);
        }
        (tried, wrong)
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(wrong.is_empty(), "{wrong:#?}");
    let kept: BTreeSet<&str> = ROWS.iter().filter(|row| matches!(row.whose, Whose::Kept(_))).map(|row| row.name).collect();
    assert_eq!(tried, kept, "each dialog that stays with its font has a row in `modules`");
}

/// The dialogs that opened for a font, and what goes wrong with them in `case`.
fn faults(dir: &Path, case: &str) -> (BTreeSet<&'static str>, Vec<String>) {
    let (mut tried, mut wrong) = (BTreeSet::new(), Vec::new());
    for row in modules(dir) {
        let mut t = twins();
        let [own, other] = ids(&t)[..] else { panic!("two fonts") };
        (row.open)(&mut t);
        t.frames(SETTLE);
        let kept = open(&t);
        let Some((name, _)) = kept.first().copied().filter(|_| shows(&t)) else { continue };
        tried.insert(name);
        let mut check = |holds: bool, what: &str| {
            if !holds {
                wrong.push(format!("{} ({name}), {case}: {what}", row.dialog));
            }
        };
        check(kept == [(name, Some(own))], "opens for the font in front");
        let before = font(&t, other);
        match case {
            "another font" => {
                run(&mut t, "document.activate", json!({"index": 1}));
                run(&mut t, "spacing.setWidth", json!({"glyphs": ["C"], "value": 321}));
                run(&mut t, "edit.undo", json!({}));
                t.frames(SETTLE);
                check(shows(&t) && open(&t) == [(name, Some(own))], "it stays with its font");
                check(front(&t) == Some(other), "the other font stays in front");
                let before = font(&t, other);
                let leaves = leaving(&t);
                if let Some(does) = buttons(&mut t).into_iter().map(|b| b.label).find(|label| !leaves.contains(&label.as_str())) {
                    press(&mut t, &does);
                    check(Arc::ptr_eq(&before, &font(&t, other)), &format!("{does} changes the other font"));
                }
            }
            "a script" => {
                run(&mut t, "spacing.setWidth", json!({"glyphs": ["C"], "value": 321}));
                t.frames(SETTLE);
                check(shows(&t) && open(&t) == [(name, Some(own))], "it stays open");
                check(Arc::ptr_eq(&before, &font(&t, other)), "the other font changes");
            }
            "closed" => {
                run(&mut t, "file.close", json!({"discard": true}));
                t.frames(SETTLE);
                check(!shows(&t) && open(&t).is_empty(), "it closes with its font");
                check(front(&t) == Some(other) && Arc::ptr_eq(&before, &font(&t, other)), "the other font is left as it was");
            }
            _ => {
                if BY_STATE.contains(&row.dialog) {
                    continue;
                }
                run(&mut t, "document.activate", json!({"index": 1}));
                // It comes with Font View and nothing selected there, and some dialogs are about the selected glyph.
                t.app.tab(TabAct::Cells { selected: vec!["A".into()], anchor: None });
                (row.open)(&mut t);
                t.frames(2 * SETTLE);
                check(shows(&t) && open(&t) == [(name, Some(other))], "it is for the font in front now");
            }
        }
    }
    (tried, wrong)
}

/// What is picked goes into the dialog's font, from behind the two others, and brings it to the front.
#[test]
fn a_pick_goes_into_the_font_the_dialog_was_opened_for() {
    let mut t = twins();
    run(&mut t, "file.new", json!({}));
    run(&mut t, "document.activate", json!({"index": 0}));
    let all = ids(&t);
    send(&mut t, Msg::Shell(CommandRef::with_params(super::glyph_picker::COMMAND, json!({"glyph": "B", "query": "A"}))));
    t.frames(SETTLE);
    run(&mut t, "document.activate", json!({"index": 1}));
    t.frames(SETTLE);
    let others = [font(&t, all[1]), font(&t, all[2])];
    let parts = |t: &TestApp, id: u64| font(t, id).glyph("B").unwrap().layers[0].shapes.len();
    let had = parts(&t, all[0]);
    press(&mut t, "Choose");
    assert_eq!(parts(&t, all[0]), had + 1, "{}", t.app.status);
    assert!(Arc::ptr_eq(&others[0], &font(&t, all[1])) && Arc::ptr_eq(&others[1], &font(&t, all[2])));
    assert_eq!(front(&t), Some(all[0]));
}
