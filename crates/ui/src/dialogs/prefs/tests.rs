//! Settings in the window with places, against the app: every row, Reset, Cancel, odd stored values, the search and a
//! narrow window.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::cell::RefCell;
use std::rc::Rc;

use craft::i18n::WordSet as _;
use craft::theme::Variants;
use craft::ui::testing::Fixture;
use craft::ui::testing::input::key_press;
use egui::{Color32, Event, Key, Layout, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use glyphcraft_engine::cmd::sharing::trusted_devices;
use glyphcraft_engine::settings::{POWER_GUIDE_KINDS, SCREEN};
use serde_json::{Value, json};

use super::model::Model;
use super::rows::follow;
use super::table::{COLOR_ITEMS, Item, Page, State, color_chosen, reset_color, reset_page, same, write_color};
use super::words::PrefsWords;
use super::{Local, body, pick};
use crate::app::Msg;
use crate::app::models::color::Rgba8;
use crate::canvas::tokens::{HEIGHT_OPACITY, Tokens, color_id};
use crate::dialogs::settings_rows::set;
use crate::places::kit;
use crate::places::kit::panel::Turn;
use crate::places::testing::{element, go, key, press, rect, started, type_into, window, written};
use crate::places::tokens::{DARK, LIGHT, Look, part};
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

/// The section at the right of the list, between the search field and the buttons.
fn page_area(t: &mut TestApp) -> Rect {
    let (row, find, cancel) = (rect(t, "Device Preview"), rect(t, "Find setting"), rect(t, "Cancel"));
    Rect::from_min_max(pos2(row.right() + 1.0, find.top()), pos2(row.left() + super::SIZE.x, cancel.top()))
}

/// The controls called `name` whose middle lies in `area`.
fn controls(t: &mut TestApp, name: &str, area: Rect) -> Vec<Pos2> {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let middle = |e: &Value| {
        let at = |i: usize| e["rect"][i].as_f64().map(|v| v as f32);
        Some(Rect::from_min_max(pos2(at(0)?, at(1)?), pos2(at(2)?, at(3)?)).center())
    };
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name);
    named.filter_map(middle).filter(|at| area.contains(*at)).collect()
}

fn find(t: &mut TestApp, text: &str) {
    let field = element(t, "Find setting");
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    key(t, "a", json!({"cmd": true}));
    t.ok("ui.text", json!({"text": text}));
    t.frames(4);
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
        (Item::LabelName(0), json!("To do")),
        (Item::LabelName(4), json!("Ask Anna")),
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
        "editing.moveAlongSlant",
        "appearance.displayUnicodeValue",
        // In the menu of a panel with chips of features, and in the right click of a chip.
        "appearance.featureCodes",
        // Left out: the old window's, one slider for all guides, and colours the window with places does not draw.
        "appearance.textViewWidth",
    ];
    let left_out = ["appearance.guideOpacity.", "appearance.color.", "updates."];
    for def in SCREEN.iter().filter(|def| def.inert.is_none()) {
        let placed = rows.contains(&def.id) || elsewhere.contains(&def.id) || left_out.iter().any(|start| def.id.starts_with(start));
        assert!(placed, "{} has no place", def.id);
    }
}

/// At the right of the list each section has its title, the heading over its first rows and those rows; one that holds a list
/// has something only it has.
#[test]
fn every_section_shows_its_rows_and_headings() {
    let w = PrefsWords::english();
    let mut t = opened(Page::General);
    for page in Page::ALL {
        settings(&mut t, json!({"section": page.id()}));
        assert_eq!(t.app.view.settings.section, page.id());
        let now = state(&t);
        let area = page_area(&mut t);
        let shown = written(&t, area);
        assert!(shown.iter().any(|text| text == page.title(&w)), "{page:?}: {shown:?}");
        let rows: Vec<Item> = Item::ALL.into_iter().filter(|item| item.page() == page && item.shows(&now)).collect();
        // The rest of a long section stands below what shows of it.
        let first: Vec<&Item> = rows.iter().filter(|item| item.group(&w) == rows[0].group(&w)).collect();
        for item in first {
            assert!(shown.iter().any(|text| text == item.group(&w)), "{item:?}: {shown:?}");
            // The themes are pictures under the heading, and the colours fields.
            if !matches!(item, Item::LightTheme | Item::DarkTheme | Item::Colors) {
                assert!(shown.iter().any(|text| text == item.title(&w)), "{item:?}: {shown:?}");
            }
        }
        let own = match page {
            Page::Keys => Some("Import…"),
            Page::Extensions => Some("Read Sources Again"),
            _ => None,
        };
        if let Some(name) = own {
            assert!(!controls(&mut t, name, Rect::EVERYTHING).is_empty(), "{page:?}: {name}");
        }
        assert_eq!(rows.is_empty(), !page.keywords().is_empty(), "{page:?}: a section without rows is found by its keywords");
    }
}

/// A search shows the rows it finds, those of a section it names too. A section that holds a list is a row that opens it.
#[test]
fn search_finds_rows_and_sections_and_says_when_there_is_nothing() {
    let mut t = opened(Page::General);
    find(&mut t, "lever");
    assert!(painted(&t, "Slow drag") && !painted(&t, "Start screen at launch"), "one row, of another section");
    find(&mut t, "general");
    assert!(painted(&t, "Start screen at launch") && !painted(&t, "Slow drag"), "every row of the section");
    find(&mut t, "no such setting");
    assert!(painted(&t, "No matching settings"));
    find(&mut t, "pangram");
    assert!(!painted(&t, "No matching settings"));
    let area = page_area(&mut t);
    let found = controls(&mut t, "Sample Texts", area);
    assert_eq!(found.len(), 1, "beside the one in the list of sections");
    t.ok("ui.click", json!({"x": found[0].x, "y": found[0].y}));
    t.frames(4);
    assert_eq!(t.app.view.settings.section, Page::SampleTexts.id());
}

/// The inside of the window, `wide` points wide, at `page`, and what it posts.
fn laid(t: &TestApp, page: Page, wide: f32) -> (Fixture, Rc<RefCell<Vec<Msg>>>) {
    let mut model = Model::of(&t.app);
    model.page = page;
    let sent = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&sent);
    let (w, mut local) = (PrefsWords::english(), Local::default());
    let mut fixture = Fixture::new(move |ui| {
        let at = Rect::from_min_size(ui.max_rect().min, vec2(wide, 620.0));
        let mut out = Vec::new();
        let _ =
            kit::part(ui, at, "tests.prefs", Layout::top_down(egui::Align::Min), |ui| body(ui, &model, &mut local, &w, &mut out, &mut Vec::new()));
        seen.borrow_mut().extend(out);
    });
    fixture.room(vec2(900.0, 700.0)).settle();
    (fixture, sent)
}

/// Below 640 points the list of sections is a field one picks from, and every control still stands inside the window.
#[test]
fn a_narrow_window_picks_the_section_from_a_list() {
    let t = opened(Page::General);
    let (wide, _) = laid(&t, Page::Canvas, 760.0);
    assert!(wide.by_label("Device Preview").is_some() && wide.by_label("Section").is_none(), "the list");

    let (mut narrow, sent) = laid(&t, Page::Canvas, 480.0);
    assert!(narrow.by_label("Device Preview").is_none(), "no list");
    let field = narrow.by_label("Section").expect("the field").rect;
    for name in ["Find setting", "Marks at selected anchor", "Cancel", "OK"] {
        let at = narrow.by_label(name).expect(name).rect;
        assert!(at.left() >= field.left() - part::M && at.right() <= field.right() + part::M, "{name}: {at:?} in {field:?}");
    }
    let section = narrow.by_label("Section").unwrap();
    narrow.click(&section).settle();
    let editing = narrow.by_label("Editing").expect("a row of the open list");
    narrow.click(&editing).settle();
    assert_eq!(*sent.borrow(), [pick(Page::Editing)]);
}

/// A drag is compared with what it wrote last, not with what the window showed a pass earlier.
#[test]
fn a_drag_back_to_where_it_began_writes_that_value() {
    let t = opened(Page::Editing);
    let state = State::of(&t.app);
    let (mut drag, mut sent) = (None, Vec::new());
    let mut turn = |turn| follow(turn, Item::SlowDrag, Some(6.0), &state, &mut drag, &mut sent);
    assert_eq!(turn(Turn::Begin), None);
    assert_eq!(turn(Turn::To(6.0)), None, "nothing moved");
    assert_eq!(turn(Turn::To(7.0)), Some(7.0));
    // The window still shows 6: it has not heard of the 7.
    assert_eq!(turn(Turn::Done(6.0)), Some(6.0));
}

/// Each colour as Edit draws it, light and dark: the theme's, for nodes the accent, until one chooses; then the chosen one.
/// A chosen canvas colour is drawn also where it is the one the code falls back to.
#[test]
fn a_color_shows_as_edit_draws_it() {
    let rgba = |c: Color32| c.to_srgba_unmultiplied();
    // What nobody chose, and the colour the test chooses.
    let table = |look: &Look| -> [(&'static str, Rgba8, &'static str); 7] {
        let plain = Tokens::from_settings(&Default::default(), look.dark);
        [
            ("canvas", rgba(look.paper), "#102030FF"),
            ("foregroundStroke", rgba(look.ink), "#203040FF"),
            ("cornerNodes", rgba(look.hold), "#AA3344FF"),
            ("smoothNodes", rgba(look.hold), "#44AA33FF"),
            ("metricLines", rgba(look.level), "#405060FF"),
            ("backgroundStroke", rgba(plain.background_outline), "#506070FF"),
            ("otherLayersStroke", rgba(plain.visible_layer_outline), "#607080FF"),
        ]
    };
    let mut t = opened(Page::Canvas);
    for (dark, look) in [(false, LIGHT), (true, DARK)] {
        for (item, unset, chosen) in table(&look) {
            let shown = |t: &TestApp, dark: bool| Model::of(&t.app).colors.get(item, dark);
            let other = shown(&t, !dark);
            assert_eq!(shown(&t, dark), Some(unset), "{item}, dark: {dark}");
            post(&mut t, [set(&color_id(item, dark), json!(chosen))]);
            assert_eq!(shown(&t, dark), crate::app::models::color::parse_hex(chosen), "{item}, dark: {dark}, chosen");
            assert_eq!(shown(&t, !dark), other, "{item}: the other set stays");
            post(&mut t, reset_color(item));
        }
    }
    assert!(COLOR_ITEMS.iter().zip(table(&LIGHT)).all(|(item, row)| *item == row.0), "every colour is in the table");
    post(&mut t, [set(&color_id("canvas", false), json!("#f4f4f4"))]);
    assert_eq!(Model::of(&t.app).colors.get("canvas", false), crate::app::models::color::parse_hex("#f4f4f4"));
}

/// The height lines have an opacity of their own beside their colour: it shows, Reset is offered for it and takes it away,
/// and a colour picked then is drawn as it was picked while the other set stays.
#[test]
fn the_opacity_of_the_height_lines_belongs_to_their_color() {
    let mut t = opened(Page::Canvas);
    let drawn = |t: &TestApp| [false, true].map(|dark| Model::of(&t.app).colors.get("metricLines", dark).unwrap());
    let plain = drawn(&t);
    post(&mut t, [set(HEIGHT_OPACITY, json!(50))]);
    let faded = drawn(&t);
    assert!(faded.iter().zip(plain).all(|(now, before)| (i32::from(now[3]) - i32::from(before[3]) / 2).abs() <= 1), "{faded:?}");
    let now = state(&t);
    assert!(color_chosen(&now, "metricLines") && Item::Colors.differs(&now));

    let red = [255, 0, 0, 255];
    post(&mut t, write_color(&now, "metricLines", false, red, Some(faded[1])));
    let after = drawn(&t);
    assert_eq!(after[0], red);
    assert!(after[1].iter().zip(faded[1]).all(|(a, b)| a.abs_diff(b) <= 2), "{after:?}, before {faded:?}");

    for resets in [reset_color("metricLines"), reset_page(Page::Canvas, &state(&t))] {
        post(&mut t, [set(HEIGHT_OPACITY, json!(50)), set("appearance.color.metricLines.dark", json!("#FF0000FF"))]);
        post(&mut t, resets);
        assert_eq!(drawn(&t), plain);
        assert!(!color_chosen(&state(&t), "metricLines"));
    }
}

/// Escape while a slider or a number is dragged puts back what was stored before the drag, to the letter: a setting nobody
/// set is unset again. The window stays open, and what the hand still does until the button comes up changes nothing.
#[test]
fn escape_gives_up_a_drag_and_not_the_window() {
    let custom = ("spacing.autoSpaceMethod", json!("custom"));
    let some = [
        ("appearance.guideOpacity", json!(60)),
        ("appearance.guideOpacity.globalGuides", json!(30)),
        ("editing.leverRatio", json!(2.5)),
        ("spacing.autoSpacePercent", json!(-7)),
    ];
    for stored in [Vec::new(), some.to_vec()] {
        for (page, role, name) in [
            (Page::Canvas, "slider", "Guides and hints"),
            (Page::Canvas, "spinButton", "Guides and hints"),
            (Page::Editing, "spinButton", "Slow drag"),
            (Page::Editing, "spinButton", "Sidebearings"),
        ] {
            let mut t = opened(page);
            post(&mut t, stored.iter().chain([&custom]).map(|(id, value)| set(id, value.clone())));
            let before = t.app.session.settings().stored().clone();
            let all = t.ok("ui.elements", json!({"role": role, "prefix": name}));
            let place = |i: usize| all["elements"][0]["rect"][i].as_f64().unwrap() as f32;
            // Not on the arrows at the end of a number.
            let from = pos2(place(0) + (place(2) - place(0)) * 0.3, (place(1) + place(3)) / 2.0);
            let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            t.frame_with(vec![Event::PointerMoved(from)]);
            t.frame_with(vec![press(from, true)]);
            for step in 1..=6u8 {
                t.frame_with(vec![Event::PointerMoved(from - vec2(4.0 * f32::from(step), 0.0))]);
            }
            t.frames(2);
            assert_ne!(*t.app.session.settings().stored(), before, "{name}, {role}: the drag acts at once");
            // A second Escape while the button is still down is the drag's too.
            for _ in 0..2 {
                t.frame_with(vec![key_press(Key::Escape, Modifiers::NONE)]);
                t.frames(1);
            }
            let to = from - vec2(40.0, 0.0);
            t.frame_with(vec![Event::PointerMoved(to)]);
            t.frame_with(vec![press(to, false)]);
            t.frames(3);
            assert_eq!(*t.app.session.settings().stored(), before, "{name}, {role}");
            assert!(t.app.view.settings.open, "{name}, {role}: the window stays");
        }
    }
}

/// Escape while one types leaves the field; the window waits for the next one.
#[test]
fn escape_in_a_field_leaves_the_field_first() {
    let mut t = opened(Page::Editing);
    find(&mut t, "lever");
    key(&mut t, "Escape", json!({}));
    assert!(t.app.view.settings.open, "the search");
    settings(&mut t, json!({"section": Page::Editing.id()}));

    let stored = t.app.session.settings().stored().clone();
    let field = element(&mut t, "Slow drag");
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "9"}));
    t.frames(2);
    key(&mut t, "Escape", json!({}));
    assert!(t.app.view.settings.open, "a number");
    assert_eq!(*t.app.session.settings().stored(), stored, "what was typed goes");
}

/// A name typed for a label is the program's and shows wherever the window names the label, at once; an empty one, and Cancel,
/// bring the usual name back. Two labels can have one name.
#[test]
fn a_label_has_the_name_one_gives_it() {
    let mut t = opened(Page::Appearance);
    let entered = |t: &mut TestApp, field: &str, text: &str| {
        let area = page_area(t);
        let at = controls(t, field, area).pop().unwrap();
        t.ok("ui.click", json!({"x": at.x, "y": at.y}));
        t.frames(3);
        key(t, "a", json!({"cmd": true}));
        key(t, "Backspace", json!({}));
        if !text.is_empty() {
            t.ok("ui.text", json!({"text": text}));
        }
        key(t, "Return", json!({}));
        t.frames(4);
    };
    let called = |t: &TestApp| [0, 1, 4].map(|nth| t.app.labels.label(nth).to_string());
    entered(&mut t, "To check", " To do ");
    entered(&mut t, "Purple", "To do");
    assert_eq!(called(&t), ["To do", "To redraw", "To do"]);
    entered(&mut t, "Purple", "");
    assert_eq!(called(&t), ["To do", "To redraw", "Purple"]);
    assert_eq!(state(&t).settings.stored().get("appearance.labelName.purple"), None);

    press(&mut t, "OK");
    go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
    let named = |t: &mut TestApp, name: &str| controls(t, name, Rect::EVERYTHING).len();
    assert!(named(&mut t, "To do") > 0 && named(&mut t, "To check") == 0, "the list at the left of Glyphs");
    settings(&mut t, json!({"section": "appearance"}));
    entered(&mut t, "To check", "Later");
    press(&mut t, "Cancel");
    assert_eq!(called(&t)[0], "To do");
}

/// A value shows as it is stored: a size in the unit that fits it, a number with its decimals, and the lines nodes can be
/// linked to in whatever case they were written, as the engine reads them.
#[test]
fn a_stored_value_shows_as_it_is() {
    let w = PrefsWords::english();
    let mut t = opened(Page::Editing);
    for (bytes, name) in [(500, "Over 500 bytes"), (2048, "Over 2 KB"), (20_000, "Over 19.53 KB"), (1_572_864, "Over 1.5 MB")] {
        post(&mut t, [set("files.compressNativeAbove", json!(bytes))]);
        let now = state(&t);
        let choices = Item::Compress.choices(&now, &w);
        let value = Item::Compress.value(&now);
        assert_eq!(choices.iter().find(|(v, _)| same(v, &value)).map(|(_, name)| name.as_str()), Some(name));
    }
    post(&mut t, [set("editing.leverRatio", json!(2.5))]);
    let area = page_area(&mut t);
    assert!(written(&t, area).iter().any(|text| text == "2.5"), "{:?}", written(&t, area));
    let field = element(&mut t, "Slow drag");
    type_into(&mut t, &field, "4");
    assert_eq!(state(&t).settings.get("editing.leverRatio").unwrap(), json!(4));

    post(&mut t, [set(POWER_GUIDE_KINDS, json!("Local, METRIC,zone"))]);
    let now = state(&t);
    assert_eq!([Item::LinkGlyph, Item::LinkFont, Item::LinkHeight].map(|item| item.value(&now)), [json!(true), json!(false), json!(true)]);
}

/// Each allowed device has a button of its own, which forgets that device alone.
#[test]
fn one_allowed_device_is_removed() {
    let mut t = opened(Page::Devices);
    for device in ["192.0.2.7", "192.0.2.8"] {
        assert!(t.app.session.sharing_mut().ask(device, &[]));
        post(&mut t, [Msg::run("sharing.answerDevice", json!({ "device": device, "trust": true }))]);
    }
    let area = page_area(&mut t);
    assert_eq!(controls(&mut t, "Remove Device", area).len(), 2);
    press(&mut t, "Remove Device");
    assert_eq!(trusted_devices(t.app.session.settings()), ["192.0.2.8"]);
    assert_eq!(controls(&mut t, "Remove Device", area).len(), 1);
}

/// The Keyboard Shortcuts command leads to the section while the window is open, at the command it names.
#[test]
fn the_shortcuts_open_as_a_section() {
    let mut t = opened(Page::General);
    find(&mut t, "lever");
    t.ok("engine.execute", json!({"command": "settings.editShortcuts", "params": {"command": "edit.undo"}}));
    t.frames(4);
    assert_eq!(t.app.view.settings.section, Page::Keys.id());
    assert!(!t.app.view.settings.shortcuts.open);
    assert!(!controls(&mut t, "Import…", Rect::EVERYTHING).is_empty(), "the section shows, and not what was searched");
    press(&mut t, "Cancel");
    assert!(!t.app.view.settings.open, "no second dialog stands over it");
}

/// Started with the window with places for once, the row shows that window, OK alone stores nothing, and turning it off
/// brings back the one with panels.
#[test]
fn a_window_opened_for_one_start_shows_as_it_is() {
    for leave in [false, true] {
        let mut t = started();
        let id = crate::places::commands::SETTING;
        assert!(!t.app.session.settings().stored().contains_key(id));
        settings(&mut t, json!({"section": Page::General.id()}));
        let now = state(&t);
        assert_eq!(Item::NewWindow.value(&now), json!(true));
        if leave {
            post(&mut t, Item::NewWindow.write(&json!(false), &now));
            assert_eq!(Item::NewWindow.value(&state(&t)), json!(false));
        }
        press(&mut t, "OK");
        assert_eq!(t.app.places.is_none(), leave);
        assert_eq!(t.app.session.settings().stored().get(id), leave.then_some(json!(false)).as_ref());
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

#[test]
fn a_reset_that_takes_a_shortcut_back_names_who_lost_it() {
    let mut t = opened(Page::Keys);
    post(&mut t, [Msg::run("settings.setShortcut", json!({"command": "edit.redo", "shortcut": "Cmd+Z", "replace": true}))]);
    assert!(t.app.view.settings.lost_shortcut.iter().any(|lost| lost.contains("Undo")), "also a shortcut that is assigned");
    post(&mut t, [Msg::run("settings.resetShortcut", json!({"command": "edit.undo", "replace": true}))]);
    assert!(t.app.view.settings.lost_shortcut.iter().any(|lost| lost.contains("Redo")));
    post(&mut t, [Msg::run("settings.removeShortcut", json!({"command": "edit.undo"}))]);
    assert!(t.app.view.settings.lost_shortcut.is_empty());
}

#[test]
fn the_signs_under_a_list_add_to_it_and_bring_it_back() {
    let mut t = opened(Page::SampleTexts);
    let groups = |t: &TestApp| Model::of(&t.app).groups.len();
    let before = groups(&t);
    press(&mut t, "Add Group");
    assert_eq!(groups(&t), before + 1);
    press(&mut t, "Default");
    assert_eq!(groups(&t), before);
}

/// Presses the field under the caption `name`: of what is called so in the section, the lowest.
fn press_field(t: &mut TestApp, name: &str) {
    let area = page_area(t);
    let at = controls(t, name, area).into_iter().max_by(|a, b| a.y.total_cmp(&b.y)).expect("the field");
    t.ok("ui.click", json!({"x": at.x, "y": at.y}));
    t.frames(4);
}

/// Types `text` over the strings of the shown group and keeps the keyboard in the field.
fn retype(t: &mut TestApp, text: &str) {
    press_field(t, "One text per line");
    key(t, "a", json!({"cmd": true}));
    t.ok("ui.text", json!({"text": text}));
    t.frames(4);
}

#[test]
fn typed_strings_stay_with_their_group_when_the_group_above_goes() {
    let mut t = opened(Page::SampleTexts);
    settings(&mut t, json!({"group": 1}));
    let before = Model::of(&t.app).groups;
    retype(&mut t, "HOH");
    post(&mut t, [Msg::run("settings.removeSampleStringGroup", json!({"group": 0}))]);
    press(&mut t, "Find setting");
    let now = Model::of(&t.app).groups;
    assert_eq!((now[0].name.as_str(), &now[0].strings), (before[1].name.as_str(), &vec!["HOH".to_string()]));
    assert_eq!(now[1], before[2]);
}

#[test]
fn a_typed_name_goes_to_its_group_however_the_field_is_left() {
    for exit in ["Find setting", "Add Group", "Remove Group"] {
        let mut t = opened(Page::SampleTexts);
        // Two empty groups read alike but for their names.
        post(&mut t, [0, 1].map(|group| Msg::run("settings.setSampleStrings", json!({"group": group, "strings": []}))));
        settings(&mut t, json!({"group": 1}));
        let before = Model::of(&t.app).groups;
        press_field(&mut t, "Name");
        key(&mut t, "a", json!({"cmd": true}));
        t.ok("ui.text", json!({"text": " Mine "}));
        t.frames(4);
        press(&mut t, exit);
        let now = Model::of(&t.app).groups;
        let names: Vec<&str> = now.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(now[0], before[0], "{exit}: {names:?}");
        if exit == "Remove Group" {
            assert_eq!((now.len(), &now[1]), (before.len() - 1, &before[2]), "{exit}: {names:?}");
            assert!(!names.contains(&"Mine"), "{exit}: {names:?}");
        } else {
            assert_eq!((names[1], &now[2]), ("Mine", &before[2]), "{exit}: {names:?}");
        }
    }
}

#[test]
fn a_group_added_while_one_types_is_chosen_and_the_typing_stays_with_the_old_one() {
    for caption in ["Name", "One text per line"] {
        let mut t = opened(Page::SampleTexts);
        settings(&mut t, json!({"group": 1}));
        let count = Model::of(&t.app).groups.len();
        press_field(&mut t, caption);
        key(&mut t, "a", json!({"cmd": true}));
        t.ok("ui.text", json!({"text": "Mine"}));
        t.frames(4);
        press(&mut t, "Add Group");
        let now = Model::of(&t.app);
        assert_eq!((now.groups.len(), now.group), (count + 1, count), "{caption}");
        if caption == "Name" {
            assert_eq!(now.groups[1].name, "Mine");
        } else {
            assert_eq!(now.groups[1].strings, ["Mine"]);
        }
        // The keyboard has left the field: what is typed next goes into no group.
        t.ok("ui.text", json!({"text": "abc"}));
        t.frames(4);
        press(&mut t, "Find setting");
        assert_eq!(Model::of(&t.app).groups, now.groups, "{caption}");
    }
}

#[test]
fn renaming_one_of_two_like_groups_stays_with_it() {
    let mut t = opened(Page::SampleTexts);
    post(&mut t, [0, 1].map(|_| Msg::run("settings.addSampleStringGroup", json!({}))));
    let before = Model::of(&t.app).groups;
    let last = before.len() - 1;
    settings(&mut t, json!({"group": last}));
    press_field(&mut t, "Name");
    key(&mut t, "a", json!({"cmd": true}));
    t.ok("ui.text", json!({"text": "Mine"}));
    t.frames(4);
    // On to the strings by the keyboard, so that one of the two fields has it all the time.
    key(&mut t, "Tab", json!({}));
    t.frames(4);
    t.ok("ui.text", json!({"text": "HOH"}));
    t.frames(4);
    press(&mut t, "Find setting");
    let now = Model::of(&t.app);
    assert_eq!(now.group, last);
    assert_eq!(now.groups[last - 1], before[last - 1]);
    assert_eq!((now.groups[last].name.as_str(), &now.groups[last].strings), ("Mine", &vec!["HOH".to_string()]));
}

#[test]
fn undo_after_a_group_is_removed_leaves_its_neighbor_alone() {
    let mut t = opened(Page::SampleTexts);
    settings(&mut t, json!({"group": 1}));
    let before = Model::of(&t.app).groups;
    retype(&mut t, "HOH");
    press(&mut t, "Remove Group");
    press_field(&mut t, "One text per line");
    key(&mut t, "z", json!({"cmd": true}));
    press(&mut t, "Find setting");
    assert_eq!(Model::of(&t.app).groups[1], before[2]);
}

#[test]
fn tab_brings_each_control_into_view() {
    let mut t = opened(Page::General);
    let mut at_last = false;
    for stop in 0..60 {
        key(&mut t, "Tab", json!({}));
        t.frames(2);
        let ctx = t.frames.ctx.clone();
        let Some(control) = ctx.memory(egui::Memory::focused).and_then(|id| ctx.read_response(id)) else { continue };
        let (at, seen) = (control.rect, control.interact_rect);
        // A text field is a little taller than the room that clips it.
        assert!(seen.is_positive() && seen.height() >= at.height() - 8.0, "stop {stop}: {at:?} shows as {seen:?}");
        let page = page_area(&mut t);
        at_last |= controls(&mut t, "New window design", page).iter().any(|switch| at.contains(*switch));
    }
    assert!(at_last, "the last switch of the section had the keyboard");
}

#[test]
fn escape_empties_the_search_field_and_cancels_in_an_empty_one() {
    let mut t = opened(Page::General);
    key(&mut t, "Escape", json!({}));
    assert!(!t.app.view.settings.open, "one Escape right after opening");

    let mut t = opened(Page::General);
    find(&mut t, "grid");
    press_field(&mut t, "Light");
    find(&mut t, "qqq");
    key(&mut t, "Escape", json!({}));
    t.frames(3);
    assert!(t.app.view.settings.open);
    assert!(!painted(&t, "qqq") && !painted(&t, "grid"), "no earlier word comes back");
    key(&mut t, "Escape", json!({}));
    assert!(!t.app.view.settings.open);
}

#[test]
fn down_and_enter_go_from_the_search_field_to_what_was_found() {
    for way in ["ArrowDown", "Enter"] {
        let mut t = opened(Page::General);
        // A switch is what this word finds first: Space on a choice that is already chosen changes nothing.
        find(&mut t, "launch");
        let before = t.app.session.settings().stored().clone();
        key(&mut t, way, json!({}));
        t.frames(3);
        key(&mut t, "Space", json!({}));
        t.frames(3);
        assert_ne!(*t.app.session.settings().stored(), before, "{way}, then Space, turns the switch that was found");
    }
}
