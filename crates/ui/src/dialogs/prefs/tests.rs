//! Settings in the window with places, against the app: every row, Reset, Cancel, odd stored values, the search and a
//! narrow window.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use craft::i18n::WordSet as _;
use craft::theme::Variants;
use glyphcraft_engine::settings::SCREEN;
use serde_json::{Value, json};

use super::model::Model;
use super::table::{Item, Page, State, color_chosen, reset_color, reset_page, same};
use super::words::PrefsWords;
use crate::app::Msg;
use crate::dialogs::settings_rows::set;
use crate::places::testing::{element, key, press, window};
use crate::testing::TestApp;

fn settings(t: &mut TestApp, params: Value) {
    t.ok("engine.execute", json!({"command": "app.settings", "params": params}));
    t.frames(4);
}

fn opened(page: Page) -> TestApp {
    let mut t = window();
    settings(&mut t, json!({"section": page.id()}));
    t
}

fn state(t: &TestApp) -> State {
    Model::of(&t.app).state
}

fn post(t: &mut TestApp, msgs: impl IntoIterator<Item = Msg>) {
    t.app.sent.extend(msgs);
    t.frames(3);
}

/// Whether the window paints exactly `words` somewhere.
fn painted(t: &TestApp, words: &str) -> bool {
    t.frames.texts().iter().any(|run| run.text == words)
}

/// Every row that writes a value, with one that is not its default. The order matters: the rows of the look that follow
/// "Applies to" write where it says.
fn changes(t: &TestApp) -> Vec<(Item, Value)> {
    let own = state(t).own_theme;
    let themes = t.app.suite.as_ref().expect("themes").all_themes();
    let other = |not: Variants| {
        let found = themes.iter().find(|def| def.id != own && def.variants != not).expect("a second theme");
        json!(found.id.as_str())
    };
    vec![
        (Item::Language, json!("en")),
        (Item::StartScreen, json!(false)),
        (Item::GlyphNames, json!(true)),
        (Item::Components, json!(true)),
        (Item::Versions, json!(true)),
        (Item::Compress, json!(10.0 * 1_048_576.0)),
        (Item::NewWindow, json!(false)),
        (Item::Mode, json!("dark")),
        (Item::Contrast, json!("high")),
        (Item::LightTheme, other(Variants::DarkOnly)),
        (Item::DarkTheme, other(Variants::LightOnly)),
        (Item::TextSize, json!("large")),
        (Item::ControlSpacing, json!("comfortable")),
        (Item::Motion, json!("reduced")),
        (Item::AppliesTo, json!(true)),
        (Item::NodeSize, json!("large")),
        (Item::Guides, json!(40)),
        (Item::Marks, json!(false)),
        (Item::Paper, json!(true)),
        (Item::SlowDrag, json!(9)),
        (Item::Suggest, json!("afterDelay")),
        (Item::LinkGlyph, json!(false)),
        (Item::LinkFont, json!(false)),
        (Item::LinkHeight, json!(false)),
        (Item::Method, json!("custom")),
        (Item::Sidebearings, json!(12)),
        (Item::Ttfautohint, json!("/opt/ttfautohint")),
        (Item::Install, json!(true)),
    ]
}

#[test]
fn every_row_writes_what_it_shows_and_reset_gives_the_default_back() {
    let mut t = opened(Page::General);
    for (item, value) in changes(&t) {
        let before = state(&t);
        let standard = item.value(&before);
        assert!(!item.differs(&before), "{item:?} starts at its default");
        post(&mut t, item.write(&value, &before));
        let now = state(&t);
        assert!(same(&item.value(&now), &value), "{item:?} shows {} after {value}", item.value(&now));
        if item == Item::NewWindow {
            // No Reset, and the window changes with OK only.
            assert!(!item.differs(&now) && t.app.places.is_some());
            post(&mut t, item.write(&standard, &now));
            continue;
        }
        assert!(item.differs(&now), "{item:?} offers Reset");
        post(&mut t, item.reset(&now));
        let back = state(&t);
        assert!(same(&item.value(&back), &standard), "{item:?} is back at {standard}, not {}", item.value(&back));
        assert!(!item.differs(&back), "{item:?} offers no Reset");
    }
}

#[test]
fn reset_section_gives_one_section_its_defaults_and_cancel_puts_all_back() {
    let mut t = opened(Page::General);
    // A value from before the window opened, which Cancel goes back to.
    settings(&mut t, json!({"open": false}));
    post(&mut t, [set("editing.leverRatio", json!(3))]);
    settings(&mut t, json!({"section": "userSettings"}));
    let stored = t.app.session.settings().stored().clone();
    let shown = state(&t).shown;

    let changes = changes(&t);
    for (item, value) in &changes {
        let now = state(&t);
        post(&mut t, item.write(value, &now));
    }
    let mut reset: Vec<Page> = Vec::new();
    for page in [Page::General, Page::Theme, Page::Appearance, Page::Canvas, Page::Editing, Page::Export] {
        let now = state(&t);
        post(&mut t, reset_page(page, &now));
        reset.push(page);
        let now = state(&t);
        for (item, _) in &changes {
            if *item == Item::NewWindow {
                assert_eq!(item.value(&now), json!(false), "Reset of {page:?} leaves the window design");
            } else if *item != Item::AppliesTo {
                // "Applies to" says where the look is kept, so Reset of the section leaves it.
                assert_eq!(item.differs(&now), !reset.contains(&item.page()), "{item:?} after Reset of {page:?}");
            }
        }
    }

    for (item, value) in &changes {
        let now = state(&t);
        post(&mut t, item.write(value, &now));
    }
    press(&mut t, "Cancel");
    assert!(!t.app.view.settings.open);
    assert_eq!(*t.app.session.settings().stored(), stored);
    settings(&mut t, json!({}));
    assert_eq!(state(&t).shown, shown, "the theme picked in the window is dropped");
}

#[test]
fn a_value_that_fits_no_choice_shows_as_it_is() {
    let mut t = opened(Page::General);
    post(&mut t, [set("files.compressNativeAbove", json!(5 * 1_048_576)), set("appearance.alwaysLightModeEditView", json!(true))]);
    let now = state(&t);
    let choices = Item::Compress.choices(&now, &PrefsWords::english());
    let value = Item::Compress.value(&now);
    let marked: Vec<&str> = choices.iter().filter(|(v, _)| same(v, &value)).map(|(_, name)| name.as_str()).collect();
    assert_eq!(marked, ["Over 5 MB"]);
    assert_eq!(choices.len(), 6, "Never, three sizes, Always and the stored one");
    assert_eq!(Item::Paper.value(&now), Value::Null, "the two views differ, so neither paper is marked");
    assert!(Item::Paper.differs(&now));

    // A colour nobody chose is the theme's, with no Reset.
    assert!(!color_chosen(&now, "cornerNodes") && !Item::Colors.differs(&now));
    post(&mut t, [set("appearance.color.cornerNodes.dark", json!("#FF000080"))]);
    assert!(color_chosen(&state(&t), "cornerNodes"));
    post(&mut t, reset_color("cornerNodes"));
    assert!(!color_chosen(&state(&t), "cornerNodes"));
}

/// A preference of the engine's table that does something has a row, or stands in a section that draws its own, or is one
/// the window no longer offers.
#[test]
fn every_preference_has_a_place_or_is_left_out_by_name() {
    let rows: Vec<&str> = Item::ALL.into_iter().filter_map(Item::setting).collect();
    let elsewhere = [
        // Written by "Paper in dark mode" beside the Edit View's.
        "appearance.alwaysLightModeFontView",
        // Device Preview and Extensions.
        "sharing.enableExternalPreview",
        "addons.useSystemConsoleForScriptOutput",
        "addons.alternatePluginRepos",
        // In the Path menu and in the display options of Glyphs.
        "editing.powerNudge",
        "appearance.displayUnicodeValue",
        // Left out: the old window's, one slider for all guides, and colours the window with places does not draw.
        "appearance.textViewWidth",
    ];
    let left_out = ["appearance.guideOpacity.", "appearance.color."];
    for def in SCREEN.iter().filter(|def| def.inert.is_none()) {
        let placed = rows.contains(&def.id) || elsewhere.contains(&def.id) || left_out.iter().any(|start| def.id.starts_with(start));
        assert!(placed, "{} has no place", def.id);
    }
}

#[test]
fn every_section_shows_its_rows_and_headings() {
    let w = PrefsWords::english();
    let mut t = opened(Page::General);
    for page in Page::ALL {
        settings(&mut t, json!({"section": page.id()}));
        assert_eq!(t.app.view.settings.section, page.id());
        let now = state(&t);
        // The window is as high as the screen of the tests, so rows far down a long section are not painted.
        if let Some(item) = Item::ALL.into_iter().find(|item| item.page() == page && item.shows(&now)) {
            assert!(painted(&t, item.group(&w)), "{page:?}: {}", item.group(&w));
        }
        assert!(painted(&t, page.title(&w)), "{page:?}");
    }
}

#[test]
fn search_finds_rows_and_sections_and_says_when_there_is_nothing() {
    let mut t = opened(Page::General);
    let find = |t: &mut TestApp, text: &str| {
        let field = element(t, "Find setting");
        t.ok("ui.click", json!({"element": field}));
        t.frames(3);
        key(t, "a", json!({"cmd": true}));
        t.ok("ui.text", json!({"text": text}));
        t.frames(4);
    };
    find(&mut t, "lever");
    assert!(painted(&t, "Slow drag") && !painted(&t, "Start screen at launch"), "one row, of another section");
    find(&mut t, "no such setting");
    assert!(painted(&t, "No setting found."));
    find(&mut t, "pangram");
    assert!(!painted(&t, "No setting found."));
    press(&mut t, "Sample Texts");
    assert_eq!(t.app.view.settings.section, Page::SampleTexts.id());
}

#[test]
fn a_narrow_window_picks_the_section_from_a_list() {
    let mut t = window();
    t.frames.screen(egui::vec2(480.0, 700.0));
    t.frames(3);
    settings(&mut t, json!({"section": "userSettings"}));
    assert!(painted(&t, "Start screen at launch"));
    element(&mut t, "Section");
    for page in Page::ALL {
        settings(&mut t, json!({"section": page.id()}));
        assert!(t.app.view.settings.open, "{page:?}");
    }
}

#[test]
fn ok_brings_back_the_window_with_panels() {
    let mut t = opened(Page::General);
    let now = state(&t);
    post(&mut t, Item::NewWindow.write(&json!(false), &now));
    assert!(t.app.places.is_some(), "not before OK");
    press(&mut t, "OK");
    assert!(t.app.places.is_none() && !t.app.view.settings.open);
}

#[test]
fn escape_cancels() {
    let mut t = opened(Page::Editing);
    let stored = t.app.session.settings().stored().clone();
    let now = state(&t);
    post(&mut t, Item::SlowDrag.write(&json!(9), &now));
    for _ in 0..3 {
        if t.app.view.settings.open {
            key(&mut t, "Escape", json!({}));
        }
    }
    assert!(!t.app.view.settings.open);
    assert_eq!(*t.app.session.settings().stored(), stored);
}
