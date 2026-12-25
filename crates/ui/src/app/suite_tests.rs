//! The choice of the theme over a real folder, as the app opens it: craft's store in memory takes changes the one on disk
//! refuses.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::type_complexity)]

use std::path::{Path, PathBuf};

use craft::theme_store::{Scope, Store, StoreOptions, SuiteDir};
use craft::ui::contract::ShowContainer as _;
use craft::ui::layout_components::Stack;
use craft::ui::testing::Frames;

use super::*;
use crate::places::tokens::{DARK, LIGHT};
use crate::testing::TestApp;

const OURS: &str = theme::ID;
/// A built-in theme with a light and a dark look, and one with a dark look only.
const BOTH: &str = "craft.gruvbox";
const DARK_ONLY: &str = "craft.nord";

/// A folder for the family's themes, of one test.
fn folder(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-suite-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The app started over `dir` with `settings`.
fn start(dir: &Path, settings: UserSettings) -> TestApp {
    let mut t = TestApp::new();
    *t.app.session.settings_mut() = settings;
    t.app.suite = Suite::at(dir);
    t.frames(4);
    t
}

/// The app closed and started again.
fn restart(t: &TestApp, dir: &Path) -> TestApp {
    start(dir, t.app.session.settings().clone())
}

fn run(t: &mut TestApp, id: &str, params: Value) {
    t.ok("engine.execute", json!({"command": id, "params": params}));
    t.frames(4);
}

fn choose(t: &mut TestApp, params: Value) {
    run(t, "app.appearance", params);
}

/// The themes that show, light and dark. No notice may stand, and the window must draw the one of its mode.
fn shown(t: &TestApp) -> (String, String) {
    let suite = t.app.suite.as_ref().unwrap();
    assert!(suite.failure().is_none(), "{:?}", suite.failure());
    assert!(!suite.conflict());
    let selection = suite.selection();
    let mode = t.app.root.resolved(&t.frames.ctx).mode;
    assert_eq!(t.app.root.theme_id(), selection.theme.slot(mode));
    (selection.theme.light.to_string(), selection.theme.dark.to_string())
}

fn pair(light: &str, dark: &str) -> (String, String) {
    (light.to_string(), dark.to_string())
}

/// Every file under `dir` as text.
fn texts(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(texts(&path));
        } else {
            out.push(String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned());
        }
    }
    out
}

fn never_told(dir: &Path) {
    assert!(texts(dir).iter().all(|text| !text.contains(OURS)), "the family's folder knows our theme");
}

/// Our theme with each mode is kept, the mode with it, and is there after a restart.
#[test]
fn our_theme_is_kept_with_every_mode() {
    for mode in ["dark", "light", "system"] {
        let dir = folder(mode);
        let mut t = start(&dir, UserSettings::new());
        choose(&mut t, json!({"theme": "GlyphCraft", "mode": mode}));
        for _ in 0..2 {
            assert_eq!(shown(&t), pair(OURS, OURS), "{mode}");
            assert_eq!(t.app.suite.as_ref().unwrap().inspect()["mode"], json!(mode));
            t = restart(&t, &dir);
        }
        assert!(texts(&dir).iter().any(|text| text.contains("\"mode\"")), "the mode reached the family's file");
        never_told(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What shows after choices in a row, then again after a restart, and what the family's file says for all apps.
#[test]
fn the_last_choice_of_each_mode_shows() {
    let gruvbox = json!({"theme": BOTH});
    let ours = json!({"theme": OURS});
    let for_all = |theme: &str| json!({"theme": theme, "allApps": true});
    let same = json!({"sameAsAllApps": true});
    let cases: Vec<(&str, Vec<Value>, (String, String), Option<&str>)> = vec![
        ("nothing chosen", vec![], pair(OURS, OURS), None),
        ("another theme", vec![ours.clone(), gruvbox.clone()], pair(BOTH, BOTH), None),
        ("another and back", vec![gruvbox.clone(), ours.clone()], pair(OURS, OURS), None),
        ("a dark theme takes dark only", vec![ours.clone(), json!({"theme": DARK_ONLY})], pair(OURS, DARK_ONLY), None),
        ("the family's", vec![for_all(BOTH)], pair(BOTH, BOTH), Some(BOTH)),
        ("ours over the family's", vec![for_all(BOTH), ours.clone()], pair(OURS, OURS), Some(BOTH)),
        ("ours over a dark one", vec![for_all(DARK_ONLY), ours.clone()], pair(OURS, OURS), Some(DARK_ONLY)),
        ("ours for all apps", vec![for_all(BOTH), json!({"theme": OURS, "allApps": true, "mode": "dark"})], pair(OURS, OURS), Some(BOTH)),
        ("for all apps after ours", vec![ours.clone(), for_all(BOTH)], pair(BOTH, BOTH), Some(BOTH)),
        ("same as all apps", vec![for_all(BOTH), ours.clone(), same.clone()], pair(BOTH, BOTH), Some(BOTH)),
        ("same as all apps, nothing chosen there", vec![ours.clone(), same.clone()], pair(OURS, OURS), None),
        ("another over the family's, then ours", vec![for_all(DARK_ONLY), gruvbox.clone(), ours.clone()], pair(OURS, OURS), Some(DARK_ONLY)),
    ];
    for (name, choices, expected, family) in cases {
        let dir = folder("choices");
        let mut t = start(&dir, UserSettings::new());
        for choice in choices {
            choose(&mut t, choice);
        }
        for _ in 0..2 {
            assert_eq!(shown(&t), expected, "{name}");
            let suite = t.app.suite.as_ref().unwrap();
            let all = suite.follow.client().accepted().suite.theme_dark.clone();
            assert_eq!(all.as_ref().map(ThemeId::as_str), family, "{name}: for all apps");
            t = restart(&t, &dir);
        }
        never_told(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// In Settings our theme is tried out at once; Cancel leaves no trace, OK keeps it, and the list marks it.
#[test]
fn our_theme_is_tried_out_and_kept_with_ok() {
    let dir = folder("dialog");
    let mut t = start(&dir, UserSettings::new());
    choose(&mut t, json!({"theme": BOTH, "allApps": true}));
    for keep in [false, true] {
        run(&mut t, "app.settings", json!({"section": "appearance"}));
        choose(&mut t, json!({"theme": "GlyphCraft", "mode": "dark"}));
        assert_eq!(shown(&t), pair(OURS, OURS), "tried out");
        assert_eq!(*t.app.suite.as_ref().unwrap().ours(), Ours::default(), "not kept yet");
        run(&mut t, "app.settings", if keep { json!({"open": false}) } else { json!({"cancel": true}) });
        let expected = if keep { pair(OURS, OURS) } else { pair(BOTH, BOTH) };
        assert_eq!(shown(&t), expected, "keep: {keep}");
        t = restart(&t, &dir);
        assert_eq!(shown(&t), expected, "keep: {keep}, after a restart");
    }
    let view = t.app.suite.as_mut().unwrap().view();
    assert_eq!(view.own.theme_dark.as_ref().map(ThemeId::as_str), Some(OURS), "the group says GlyphCraft has a theme of its own");
    assert_eq!(view.suite.theme_dark.as_ref().map(ThemeId::as_str), Some(BOTH));
    assert!(view.snapshot.app_themes().iter().any(|def| def.id.as_str() == OURS), "it is listed");
    never_told(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A theme chosen later past this window shows: for all apps in another app while GlyphCraft was closed, and in craft's
/// question after a theme file was dropped.
#[test]
fn a_theme_chosen_later_elsewhere_replaces_ours() {
    let dir = folder("later");
    let mut t = start(&dir, UserSettings::new());
    choose(&mut t, json!({"theme": OURS, "mode": "dark"}));
    let mut other = Store::open(&SuiteDir::at(&dir), StoreOptions::new("another app"));
    other.load_selection().unwrap();
    let base = other.accepted().clone();
    let id = |id: &str| ThemeId::parse(id).unwrap();
    other.update(&base, Scope::Suite, SelectionChange::theme_dark(id(DARK_ONLY))).unwrap();
    t = restart(&t, &dir);
    assert_eq!(shown(&t), pair(OURS, DARK_ONLY));
    assert!(Ours::stored(t.app.session.settings()).dark.is_none(), "the settings follow");

    let draft = AppearanceDraft { change: SelectionChange::theme_light(id(BOTH)), ..AppearanceDraft::default() };
    let suite = t.app.suite.as_mut().unwrap();
    suite.follow.client_mut().commit(&app_id().unwrap(), draft);
    t.frames(4);
    assert_eq!(shown(&t), pair(BOTH, DARK_ONLY));
    assert_eq!(Ours::stored(t.app.session.settings()), Ours::default());
    never_told(&dir);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Only what the other apps can't have is said to stay here, and the list keeps its pictures for the same state.
#[test]
fn ours_stays_here() {
    let mut suite = Suite::memory().unwrap();
    let draft = |name: &str, target| AppearanceDraft {
        target,
        change: SelectionChange::pick_theme(&suite.find(name).unwrap()),
        ..AppearanceDraft::default()
    };
    assert!(Suite::stays_here(&draft("GlyphCraft", Target::AllApps)));
    assert!(!Suite::stays_here(&draft("GlyphCraft", Target::ThisApp)));
    assert!(!Suite::stays_here(&draft("Nord", Target::AllApps)));
    let view = suite.view();
    assert_eq!(view.shown.theme_dark.as_ref().map(ThemeId::as_str), Some(OURS), "marked while nobody chose");
    assert!(Arc::ptr_eq(&view.snapshot, &suite.view().snapshot));
}

/// What is drawn light has the theme chosen for light and what is drawn dark the one chosen for dark, whatever mode the
/// window is in. Where the theme for light has no light side, the window is drawn dark by it, and a paper kept light has
/// GlyphCraft's own light look. The canvas's colours and the look the places draw with there are always the same.
#[test]
fn each_mode_draws_with_its_own_theme() {
    let dir = folder("slots");
    let mut t = start(&dir, UserSettings::new());
    let alone = |t: &mut TestApp, theme: &str, dark: bool| {
        choose(t, json!({"themeLight": theme, "themeDark": theme, "mode": if dark { "dark" } else { "light" }}));
        *t.app.view.look(dark)
    };
    let (light, dark, both_dark) = (alone(&mut t, BOTH, false), alone(&mut t, DARK_ONLY, true), alone(&mut t, BOTH, true));
    assert!(!light.dark && dark.dark && light.paper != LIGHT.paper && dark.paper != DARK.paper);
    run(&mut t, "settings.set", json!({"id": crate::app::appearance::EDIT_VIEW_LIGHT, "value": true}));

    // The themes for light and for dark, the mode, whether the window is then dark, and the look of a paper kept light.
    for (slots, mode, is_dark, looks) in [
        ((BOTH, DARK_ONLY), "light", false, [light, dark]),
        ((BOTH, DARK_ONLY), "dark", true, [light, dark]),
        ((DARK_ONLY, OURS), "light", true, [LIGHT, dark]),
        ((DARK_ONLY, OURS), "dark", true, [LIGHT, DARK]),
        ((OURS, BOTH), "dark", true, [LIGHT, both_dark]),
    ] {
        choose(&mut t, json!({"themeLight": slots.0, "themeDark": slots.1, "mode": mode}));
        let case = format!("{slots:?} in {mode}");
        let shown = |look: &Look| (look.dark, look.paper, look.ink, look.hold);
        assert_eq!(t.app.view.looks.each_ref().map(shown), looks.each_ref().map(shown), "{case}");
        assert_eq!(t.app.view.system_dark, is_dark, "{case}");
        let paper = t.app.models.canvas_tokens.canvas;
        assert_eq!(paper, looks[0].paper, "{case}: Edit is kept light");
        let scope = t.app.models.appearance.edit_view_scope();
        assert_eq!(scope.is_some(), is_dark, "{case}");
        if let Some(scope) = scope {
            let mut frames = Frames::new();
            frames.root(t.app.root.clone());
            let mut seen = None;
            frames.frame(Vec::new(), |ui| {
                let _ = Stack::new().fill().theme(scope.clone()).show(ui, |ui, _| seen = Some(shown(&Look::of(ui))));
            });
            assert_eq!(seen, Some(shown(&looks[0])), "{case}: what the places draw with");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
