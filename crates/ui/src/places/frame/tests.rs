//! The window around the places.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use glyphcraft_model::PerAxis;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::testing::input::key_press;
use egui::{Key, Modifiers, PointerButton, pos2};
use serde_json::{Value, json};

use super::Places;
use super::arrange::Beside;
use crate::places::testing::{choose, drag, element, enter, go, hover, key, masters, press, rect, said, started, steps, window};
use crate::places::{Place, PlaceCx};
use crate::testing::TestApp;

#[test]
fn every_place_has_its_own_id_and_key() {
    for (i, a) in crate::places::PLACES.iter().enumerate() {
        for b in crate::places::PLACES.iter().skip(i + 1) {
            assert_ne!(a.id, b.id);
            assert!(a.key.is_none() || a.key != b.key, "{} and {}", a.id, b.id);
        }
        assert!(crate::places::def(a.id).is_some());
    }
}

/// Whose place the strip shows and moves, by what the sides show. `true` is the second side.
#[test]
fn a_linked_side_stands_where_edit_does_and_else_where_the_first_one_does() {
    let cases = [
        (("edit", None, true), (false, false)),
        (("glyphs", None, true), (false, false)),
        (("glyphs", Some("weights"), true), (false, false)),
        (("edit", Some("glyphs"), true), (false, false)),
        (("weights", Some("edit"), true), (true, true)),
        (("edit", Some("edit"), true), (false, true)),
        (("glyphs", Some("edit"), false), (false, true)),
        (("edit", Some("glyphs"), false), (false, true)),
        (("glyphs", Some("proof"), false), (false, true)),
    ];
    let mut places = Places::default();
    for ((first, second, linked), owners) in cases {
        places.first.place = first;
        places.beside_there(second.map(|id| (id, Beside::Right)));
        if let Some(setup) = &mut places.window.second {
            setup.linked = linked;
        }
        assert_eq!((places.owner(false), places.owner(true)), owners, "{first} and {second:?}, linked: {linked}");
    }
}

#[test]
fn an_open_change_shows_in_both_places_and_is_one_step() {
    let mut t = window();
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "n", "second": true}));
    // As after a press there.
    t.app.places.as_mut().unwrap().on_second = true;
    t.frames(2);
    let before = steps(&t);
    assert_eq!(&*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, true), "n");
    key(&mut t, "ArrowRight", json!({}));
    let shown = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        let doc = std::rc::Rc::clone(places.doc.as_ref().unwrap());
        crate::places::shared::store::View { doc, weight: 0, store: std::rc::Rc::clone(&places.store) }.get("n").left()
    };
    assert_eq!(shown(&t), 51.0, "the open change is what every place draws");
    key(&mut t, "Tab", json!({}));
    assert_eq!((shown(&t), steps(&t)), (51.0, before + 1));
}

#[test]
fn a_font_with_one_drawing_can_get_a_second_one_in_weights() {
    let ids = |t: &TestApp| t.app.places.as_ref().unwrap().shown().map(|d| d.id).collect::<Vec<_>>();
    assert!(ids(&window()).contains(&"weights"));
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    assert!(ids(&t).contains(&"weights"));
}

/// The places stand in the bar for every font: one with letters, one with figures only, one with nothing.
#[test]
fn the_bar_has_the_same_places_for_every_font() {
    let ids = |t: &TestApp| t.app.places.as_ref().unwrap().shown().map(|d| d.id).collect::<Vec<_>>();
    let mut t = window();
    let all = ids(&t);
    for id in ["edit", "marks", "weights"] {
        assert!(all.contains(&id), "{id}: {all:?}");
    }
    for keep in [&["zero", "one", "two", "three"][..], &[]] {
        t.app
            .session
            .edit("fewer glyphs", |font| {
                font.glyphs.retain(|g| keep.contains(&&*g.name));
                Ok(())
            })
            .unwrap();
        t.frames(3);
        assert_eq!(ids(&t), all, "{keep:?}");
        for id in all.iter().filter(|id| **id != "start") {
            go(&mut t, json!({"place": id}));
            t.frames(2);
        }
    }
}

#[test]
fn an_arrangement_is_kept_under_a_name_and_comes_back() {
    let mut t = window();
    go(&mut t, json!({"place": "edit", "second": true}));
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"saveAs": "Two"}}));
    // Masters opens with its lists, whichever view was left.
    let window = |t: &mut TestApp| {
        let mut window = t.ok("ui.inspect", json!({}))["places"]["window"].clone();
        for slot in ["first", "second"] {
            if let Some(masters) = window.pointer_mut(&format!("/{slot}/states/weights")).and_then(Value::as_object_mut) {
                masters.remove("view");
            }
        }
        window
    };
    let two = window(&mut t);
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": {}}}));
    t.frames(2);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["second"], Value::Null);
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"name": "Two"}}));
    t.frames(2);
    assert_eq!(window(&mut t), two);
}

/// Escape goes back to the place one came from, but not in an arrangement that came meanwhile: there one works in Edit as if one
/// went there by the bar, and Escape lets go and stays.
#[test]
fn escape_leads_back_only_in_the_slot_one_came_from() {
    for (arranged, presses, leads) in [(false, 1, "marks"), (true, 3, "edit")] {
        let mut t = window();
        t.ok("engine.execute", json!({"command": "glyph.addGlyphs", "params": {"text": "acutecomb"}}));
        for (glyph, anchor) in [("acutecomb", "_top"), ("n", "top")] {
            for layer in masters(&t.app.session) {
                let params = json!({"glyph": glyph, "layer": layer, "name": anchor, "x": 100, "y": 500});
                t.ok("engine.execute", json!({"command": "anchor.add", "params": params}));
            }
        }
        // The command selects the anchor it adds, and Escape lets go of what is selected before it leads back.
        t.app.select(glyphcraft_tools::Selection::new());
        go(&mut t, json!({"place": "marks", "glyph": "n", "spot": "top"}));
        t.frames(2);
        key(&mut t, "Return", json!({}));
        t.frames(2);
        let shown = |t: &mut TestApp| t.ok("ui.inspect", json!({}))["places"]["first"]["place"].clone();
        assert_eq!(shown(&mut t), json!("edit"));
        if arranged {
            let window = t.ok("ui.inspect", json!({}))["places"]["window"].clone();
            t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": window}}));
            t.frames(2);
        }
        // The first ones may only turn to Select and let go of the letter.
        for _ in 0..presses {
            key(&mut t, "Escape", json!({}));
            t.frames(2);
            assert_eq!(shown(&mut t), json!(leads), "arranged: {arranged}");
        }
    }
}

#[test]
fn a_call_that_fails_removes_no_workspace() {
    let mut t = window();
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"saveAs": "Two"}}));
    for params in [json!({"remove": "Two", "name": "Typo"}), json!({"remove": "Two", "saveAs": " "})] {
        t.error("engine.execute", json!({"command": "places.arrange", "params": params.clone()}));
        assert!(t.app.places.as_ref().is_some_and(|places| places.setups.find("Two").is_some()), "{params}");
    }
}

#[test]
fn a_call_that_cannot_keep_the_window_leaves_it_as_it_is() {
    let mut t = window();
    go(&mut t, json!({"place": "edit", "second": true}));
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"saveAs": "Two"}}));
    let other = json!({"first": {"place": "marks"}});
    let shown = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        (places.arrangement(), places.first.id, places.setups.named.clone())
    };
    t.frames(4);
    let before = shown(&t);
    for params in [json!({"window": other, "saveAs": " "}), json!({"name": "Two", "saveAs": " "})] {
        t.error("engine.execute", json!({"command": "places.arrange", "params": params.clone()}));
        assert_eq!(shown(&t), before, "{params}");
    }
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": other, "saveAs": "Marks"}}));
    let (now, _, named) = shown(&t);
    assert_eq!((now.first.place.as_str(), now.second.is_none(), named.len()), ("marks", true, 2));
}

#[test]
fn a_menu_command_acts_on_the_letter_and_the_weight_one_holds() {
    let mut t = started();
    go(&mut t, json!({"place": "weights", "glyph": "o", "weight": 2}));
    t.ok("ui.menu.invoke", json!({"command": "glyph.updateMetrics"}));
    let view = &t.app.view;
    let bold = masters(&t.app.session)[1].clone();
    assert_eq!((view.tab().glyph.as_deref(), view.tab().master.as_ref()), (Some("o"), Some(&bold)));
    go(&mut t, json!({"place": "weights", "glyph": "h", "weight": 0}));
    t.ok("ui.menu.invoke", json!({"command": "glyph.updateMetrics"}));
    assert_eq!(t.app.view.tab().glyph.as_deref(), Some("h"));
}

/// A refusal goes by itself; a file that was not saved is said until somebody closes it. Neither shows the id of a
/// command, and both stand above the row of weights.
#[test]
fn a_refusal_goes_by_itself_and_a_lost_file_waits() {
    let mut t = started();
    t.app.sent.push(crate::app::Msg::run("glyph.removeGlyph", json!({"glyphs": ["nowhere"]})));
    t.frames(3);
    let words = said(&mut t).to_string();
    assert!(words.contains("nowhere") && !words.contains("glyph.removeGlyph"), "{words}");
    t.frames(600);
    assert_eq!(said(&mut t), Value::Null);

    t.app.sent.push(crate::app::Msg::run("file.saveAs", json!({"path": "/nowhere/at/all.glyphs"})));
    t.frames(3);
    assert_ne!(said(&mut t), Value::Null);
    t.frames(600);
    let cross = rect(&mut t, "Close this message");
    let row = t.app.places.as_ref().unwrap().weights_row.unwrap();
    assert!(cross.bottom() <= row.top(), "{cross} over {row}");
    press(&mut t, "Close this message");
    assert_eq!(said(&mut t), Value::Null);
}

/// What is said of one font does not stand over another. A file that was not saved is said again when its font shows.
#[test]
fn what_is_said_of_a_font_stays_with_it() {
    let mut t = started();
    let first = t.app.session.doc().unwrap().id;
    let about_the_first = |t: &mut TestApp| said(t).to_string().contains("nowhere");
    for (command, params, waits) in
        [("glyph.removeGlyph", json!({"glyphs": ["nowhere"]}), false), ("file.saveAs", json!({"path": "/nowhere/at/all.glyphs"}), true)]
    {
        t.app.sent.push(crate::app::Msg::run(command, params));
        // "Saving…" stands before a save is done.
        t.frames(4);
        assert!(about_the_first(&mut t), "{command}");
        t.app.sent.push(crate::app::Msg::run("file.new", json!({})));
        t.frames(2);
        assert_ne!(t.app.session.doc().unwrap().id, first);
        assert!(!about_the_first(&mut t), "{command}: said over the new font");
        t.app.session.execute("document.activate", &json!({"index": 0})).unwrap();
        assert_eq!(t.app.session.doc().unwrap().id, first);
        t.frames(2);
        assert_eq!(about_the_first(&mut t), waits, "{command}: back in its font");
    }
}

/// Saving a large font holds the window still, so the words stand before it starts. What was done after it waits its
/// turn, and closing the window does the save first.
#[test]
fn saving_is_said_before_the_window_stands_still() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-saving-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("saving.glyphs").to_string_lossy().into_owned();
    let mut t = started();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": path, "strict": false}}));
    let words = |t: &TestApp| t.app.places.as_ref().unwrap().said.as_ref().map(|said| said.words.clone());
    let letters = |t: &TestApp| t.app.session.font().unwrap().glyphs.len();
    let modified = |t: &TestApp| t.app.session.active().unwrap().modified();
    let add = |name: &str| crate::app::Msg::run("glyph.newGlyph", json!({"name": name}));
    let save = || crate::app::Msg::run("file.save", json!({"strict": false}));

    let before = letters(&t);
    t.app.sent.extend([add("first"), save(), add("second")]);
    t.frame();
    assert_eq!((words(&t).as_deref(), letters(&t), modified(&t)), (Some("Saving…"), before + 1, true));
    t.frames(4);
    assert_ne!(words(&t).as_deref(), Some("Saving…"));
    assert_eq!((letters(&t), modified(&t)), (before + 2, true));
    let mut kept = glyphcraft_engine::Session::new();
    kept.execute("file.open", &json!({"path": path})).unwrap();
    let kept = kept.font().unwrap();
    assert!(kept.glyph("first").is_some() && kept.glyph("second").is_none(), "saved in its turn");

    t.app.sent.push(save());
    t.frame();
    assert!(modified(&t));
    assert_eq!(crate::app::close::close_requested(&mut t.app), craft::ui::shell::embed::CloseDecision::Close);
    assert!(!modified(&t));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The menu under the font's name gives its button the keyboard back. Escape, or the next letter, brings it to the place,
/// so that Enter opens the letter one holds and not the menu once more.
#[test]
fn after_the_font_menu_enter_opens_the_letter_and_no_menu() {
    for keys in [&[Key::Escape, Key::O, Key::Enter][..], &[Key::Escape, Key::Enter]] {
        let mut t = window();
        open_another(&mut t);
        go(&mut t, json!({"place": "glyphs", "glyph": "o"}));
        press(&mut t, "Open fonts");
        assert!(t.app.places.as_ref().unwrap().font_menu);
        for name in keys {
            t.frame_with(vec![key_press(*name, Modifiers::NONE)]);
            t.frame_with(vec![egui::Event::Key { key: *name, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
            t.frames(3);
        }
        assert!(!t.app.places.as_ref().unwrap().font_menu);
        let first = t.ok("ui.inspect", json!({}))["places"]["first"].clone();
        assert_eq!((first["place"].clone(), first["glyph"].clone()), (json!("edit"), json!("o")), "{keys:?}");
    }
}

/// While the dialog that adds glyphs lies over the font, Close does nothing, as with every dialog in the main window; once the
/// dialog is closed it is the font's.
#[test]
fn close_leaves_the_font_behind_a_dialog_alone() {
    let mut t = window();
    go(&mut t, json!({"place": "glyphs"}));
    let close = |t: &mut TestApp| {
        t.ok("ui.key", json!({"key": "W", "cmd": true}));
        t.frames(3);
        t.app.session.documents().len()
    };
    let fonts = t.app.session.documents().len();
    t.frame_with(vec![key_press(Key::Insert, Modifiers::NONE)]);
    t.frames(3);
    let shows = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        all["elements"].as_array().unwrap().iter().any(|e| e["label"] == "Characters, /names or A–Z")
    };
    assert!(shows(&mut t));
    assert_eq!(close(&mut t), fonts);
    assert!(shows(&mut t) && !t.app.closing.is_open());
    press(&mut t, "Cancel");
    t.frames(3);
    assert!(!shows(&mut t));
    assert!(close(&mut t) < fonts || t.app.closing.is_open());
}

/// Signs typed in Glyphs look for their letter: `&`, whose keys craft gives to the opacity of a brush, and one on a key
/// without a name.
#[test]
fn a_sign_typed_in_glyphs_looks_for_it() {
    let mut t = window();
    go(&mut t, json!({"place": "glyphs"}));
    let sign = |text: &str| egui::Event::Text(text.into());
    t.frames.hold(Modifiers::SHIFT);
    t.frame_with(vec![key_press(Key::Num7, Modifiers::SHIFT), sign("&")]);
    t.frames.hold(Modifiers::NONE);
    t.frames(3);
    assert_eq!(said(&mut t), Value::Null);
    assert!(holds(&mut t, "&"));
    key(&mut t, "Escape", json!({}));
    t.frame_with(vec![sign("ß")]);
    t.frames(3);
    assert!(holds(&mut t, "ß"));
}

/// Whether a field holds `text`.
fn holds(t: &mut TestApp, text: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["role"] == "textInput" && e["value"] == text)
}

#[test]
fn the_held_weight_stays_held_when_the_row_changes() {
    let mut t = started();
    go(&mut t, json!({"place": "weights", "glyph": "n", "weight": 2}));
    t.app
        .session
        .edit("a lighter style", |font| {
            Arc::make_mut(&mut font.instances).push(glyphcraft_model::Instance {
                name: "Book".into(),
                location: PerAxis::as_read(vec![300.0]),
                ..Default::default()
            });
            Ok(())
        })
        .unwrap();
    t.frames(2);
    let held = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        places.view_of(&t.app.view.state, false).unwrap().weight().unwrap().name.clone()
    };
    assert_eq!((held(&t).as_str(), t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight), ("Bold", 3));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(2);
    assert_eq!((held(&t).as_str(), t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight), ("Bold", 2));
}

/// Of more weights than the row has room for, a drag along the axis reaches the last one that shows and no further, and
/// the row goes to it when the button comes up.
#[test]
fn a_drag_along_the_axis_of_many_weights_stays_under_the_pointer() {
    let mut t = started();
    t.app
        .session
        .edit("many styles", |font| {
            let style = |i: u32| glyphcraft_model::Instance {
                name: format!("Style {i}"),
                location: PerAxis::as_read(vec![f64::from(i) * 25.0]),
                ..Default::default()
            };
            Arc::make_mut(&mut font.instances).extend((5..35).map(style));
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "marks", "glyph": "n", "weight": 0}));
    let held = |t: &TestApp| t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight;
    let track = of_axis(&mut t, "slider", "Weight").1;
    let (left, right, y) = (track.left(), track.right(), track.center().y);
    drag(&mut t, PointerButton::Primary, pos2(left + 8.0, y), pos2(right - 8.0, y));
    let count = t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().doc.weights.len();
    let reached = held(&t);
    assert!(reached > 2 && reached < count - 1, "{reached} of {count}");
    // The held one stands in the middle now, so the same drag goes on from there.
    drag(&mut t, PointerButton::Primary, pos2((left + right) / 2.0, y), pos2(right - 8.0, y));
    assert!(held(&t) > reached);
}

#[test]
fn a_place_asks_the_engine_and_gets_its_answer() {
    /// Keeps what it is told.
    struct Asking(Rc<RefCell<Vec<(&'static str, bool)>>>);
    impl Place for Asking {
        fn middle(&mut self, _: &mut egui::Ui, _: &egui::Response, _: &mut PlaceCx<'_>) {}
        fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, _: &mut PlaceCx<'_>) {
            self.0.borrow_mut().push((tag, out.is_ok()));
        }
    }
    let mut t = started();
    let heard = Rc::default();
    let mut places = t.app.places.take().unwrap();
    places.first.made.insert("weights", Box::new(Asking(Rc::clone(&heard))));
    places.with(&mut t.app, false, |_, cx| {
        assert_eq!(cx.query("spacing.getMetrics", &json!({"glyph": "n"})).unwrap()["left"], 50.0);
        assert!(cx.query("edit.undo", &json!({})).is_err(), "a query changes nothing");
        cx.ask("made", "glyph.newGlyph", json!({"name": "fresh"}));
        cx.ask("refused", "glyph.removeGlyph", json!({"glyphs": ["nowhere"]}));
    });
    t.app.places = Some(places);
    t.frames(3);
    assert_eq!(*heard.borrow(), [("made", true), ("refused", false)]);
}

/// Whether a row called `name` shows.
pub(super) fn row_shows(t: &mut TestApp, name: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["label"].as_str().is_some_and(|label| label.starts_with(name)))
}

/// A menu bar at the top of the screen that nobody touches.
struct Quiet;
impl craft::menu::Backend for Quiet {
    fn sync(&mut self, _: &craft::menu::MenuBar) {}
    fn drain(&mut self) -> Vec<craft::menu::Event> {
        Vec::new()
    }
    fn tracking(&self) -> bool {
        false
    }
    fn update_while_open(&self) -> bool {
        true
    }
    fn attach(&mut self, _: craft::menu::Dispatch) {}
}

/// Gives the window a menu bar at the top of the screen, as on the Mac.
pub(super) fn on_a_mac(t: &mut TestApp) {
    t.app.native_menu = Some(craft::menu::NativeMenu::new(Box::new(Quiet)));
    t.frames(2);
}

/// Opens a second font, called Untitled 2, and shows the first again.
pub(super) fn open_another(t: &mut TestApp) {
    t.app.session.add_document(glyphcraft_model::Font::new("Another"), None).unwrap();
    t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
    t.frames(3);
}

/// With one font open its name is plain words. With two it is a button, on every system: a click opens the list of the
/// open fonts, which stays until a second click or Escape, and a row goes to its font. The menus of the app are not in it.
#[test]
fn the_font_name_goes_between_the_open_fonts() {
    for native in [false, true] {
        let mut t = started();
        if native {
            on_a_mac(&mut t);
        }
        assert!(!row_shows(&mut t, "Open fonts"), "native: {native}, one font: the name is no button");
        open_another(&mut t);
        let click = |t: &mut TestApp| {
            let name = element(t, "Open fonts");
            t.ok("ui.click", json!({"element": name}));
            t.frames(8);
        };
        assert!(!row_shows(&mut t, "Untitled 2"), "native: {native}, before the click");
        click(&mut t);
        assert!(row_shows(&mut t, "Untitled 2"), "native: {native}, open and still there");
        assert!(!row_shows(&mut t, "Save As"), "native: {native}, no menu of the app");
        click(&mut t);
        assert!(!row_shows(&mut t, "Untitled 2"), "native: {native}, a second click closes it");
        click(&mut t);
        key(&mut t, "Escape", json!({}));
        t.frames(6);
        assert!(!row_shows(&mut t, "Untitled 2"), "native: {native}, Escape closes it");
        click(&mut t);
        let other = element(&mut t, "Untitled 2");
        t.ok("ui.click", json!({"element": other}));
        t.frames(8);
        assert_eq!(t.app.session.active().unwrap().title, "Untitled 2", "native: {native}");
    }
}

/// View › Left Pane and Right Pane: the check mark says what shows, and each does what it says in every state.
#[test]
fn the_pane_rows_show_and_hide_one_pane() {
    let mut t = started();
    let panes = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        (places.pane_shows(true), places.pane_shows(false))
    };
    // What the row says: whether it can be chosen, and its check mark.
    let row = |t: &mut TestApp, id: &str| {
        let bar = t.ok("ui.menu.list", json!({}));
        let rows: Vec<Value> = bar.as_array().unwrap().iter().flat_map(|menu| menu["items"].as_array().unwrap().clone()).collect();
        let row = rows.into_iter().find(|r| r["command"] == id).unwrap_or_else(|| panic!("no row {id}"));
        (row["enabled"].clone(), row["checked"].clone())
    };
    let choose = |t: &mut TestApp, id: &str| {
        t.ok("ui.menu.invoke", json!({"command": id}));
        t.frames(3);
    };
    assert_eq!((panes(&t), row(&mut t, "view.leftPane")), ((true, true), (json!(true), json!(true))));
    choose(&mut t, "view.leftPane");
    assert_eq!((panes(&t), row(&mut t, "view.leftPane")), ((false, true), (json!(true), json!(false))));

    // All hidden, then one asked for: it comes back alone, and the button then hides it.
    key(&mut t, "Backslash", json!({}));
    assert_eq!(panes(&t), (false, false));
    choose(&mut t, "view.leftPane");
    assert_eq!(panes(&t), (true, false));
    key(&mut t, "Backslash", json!({}));
    assert_eq!(panes(&t), (false, false));
    key(&mut t, "Backslash", json!({}));
    assert_eq!(panes(&t), (true, false), "they come back as they were");

    // Both turned off one by one: the button brings them back.
    choose(&mut t, "view.leftPane");
    assert_eq!(panes(&t), (false, false));
    key(&mut t, "Backslash", json!({}));
    assert_eq!(panes(&t), (true, true));

    // Proof has nothing at the left.
    go(&mut t, json!({"place": "proof"}));
    assert_eq!(row(&mut t, "view.leftPane"), (json!(false), json!(false)));
    assert_eq!(row(&mut t, "view.rightPane"), (json!(true), json!(true)));
}

/// The row in View and Search put a second place beside the one that shows and take it away; it comes back while all panes
/// are hidden, and one that is named stands in it.
#[test]
fn a_second_place_opens_from_the_menu_and_from_search() {
    let mut t = window();
    go(&mut t, json!({"place": "edit"}));
    let two = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        (places.first.place, places.second.as_ref().filter(|_| places.is_split()).map(|slot| slot.place))
    };
    let choose = |t: &mut TestApp| {
        t.ok("ui.menu.invoke", json!({"command": "view.splitWindow"}));
        t.frames(3);
    };
    choose(&mut t);
    assert_eq!(two(&t), ("edit", Some("glyphs")));
    t.ok("engine.execute", json!({"command": "view.splitWindow", "params": {"place": "weights"}}));
    t.frames(3);
    assert_eq!(two(&t), ("edit", Some("weights")));

    key(&mut t, "Backslash", json!({}));
    assert_eq!(two(&t), ("edit", None), "hidden with all panes");
    choose(&mut t);
    assert_eq!(two(&t), ("edit", Some("weights")), "what stood there comes back");
    choose(&mut t);
    assert!(t.app.places.as_ref().unwrap().second.is_none());

    let names = answers(&mut t, "side by side");
    assert!(names.iter().any(|name| name.starts_with("Split Window")), "{names:?}");
    key(&mut t, "Escape", json!({}));
    go(&mut t, json!({"place": "glyphs", "glyph": "o"}));
    choose(&mut t);
    assert_eq!(two(&t), ("glyphs", Some("edit")));
    assert_eq!(&*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, true), "o", "the glyph that was picked, not the one Edit was left at");
}

/// The words of a place about its command stand in the place of the notice; those about a failure do not.
#[test]
fn what_a_place_says_of_its_command_stands_for_the_notice() {
    struct Telling;
    impl Place for Telling {
        fn middle(&mut self, _: &mut egui::Ui, _: &egui::Response, _: &mut PlaceCx<'_>) {}
        fn answer(&mut self, _: &'static str, _: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
            cx.say("its own words");
        }
    }
    for (command, params, own) in
        [("glyph.addGlyphs", json!({"text": "ampersand"}), true), ("glyph.removeGlyph", json!({"glyphs": ["nowhere"]}), false)]
    {
        let mut t = started();
        let mut places = t.app.places.take().unwrap();
        places.first.made.insert("weights", Box::new(Telling));
        places.with(&mut t.app, false, |_, cx| cx.ask("asked", command, params));
        t.app.places = Some(places);
        t.frames(3);
        let words = said(&mut t);
        assert_eq!(words == "its own words", own, "{command}: {words}");
        assert_ne!(words, Value::Null, "{command}");
    }
}

/// The names of what Search answers to `text`, typed after it opens.
fn answers(t: &mut TestApp, text: &str) -> Vec<String> {
    key(t, "K", json!({"cmd": true}));
    t.ok("ui.text", json!({"text": text}));
    t.frames(3);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().filter_map(|e| e["label"].as_str().map(str::to_string)).collect()
}

/// The spacing and the kerning commands stand with the tool their keys work in, Spacing and Text. A kerning command whose key
/// is no arrow works in none and shows no key.
#[test]
fn search_shows_only_keys_that_work() {
    let mut t = started();
    let shown = |t: &TestApp, text: &str| t.frames.texts().iter().any(|run| run.text == text);
    let key_of = |shortcut: &str| glyphcraft_engine::shortcuts::display(shortcut, glyphcraft_engine::shortcuts::Platform::here());
    t.ok("engine.execute", json!({"command": "settings.setShortcut", "params": {"command": "kerning.decreaseLeft", "shortcut": "Cmd+Alt+Shift+E"}}));
    t.frames(2);
    for (name, shortcut, works) in [
        ("Increase Left Sidebearing", "Ctrl+Left", true),
        ("Increase Kerning on Left Side", "Ctrl+Alt+Left", true),
        ("Decrease Kerning on Left Side", "Cmd+Alt+Shift+E", false),
    ] {
        assert!(answers(&mut t, name).iter().any(|n| n == name), "{name}");
        assert_eq!(shown(&t, &key_of(shortcut)), works, "{name}");
        key(&mut t, "Escape", json!({}));
        t.frames(3);
    }
}

/// Each step of Fit Curve has a row with its key. What acts on the chosen row of a panel has none: Search has no such row.
#[test]
fn search_lists_no_command_that_waits_for_a_parameter() {
    let mut t = started();
    let mac = cfg!(target_os = "macos");
    let key_of = |step: u64| {
        let shortcut = if mac { format!("Ctrl+Alt+{step}") } else { format!("Cmd+Alt+Shift+{step}") };
        glyphcraft_engine::shortcuts::display(&shortcut, glyphcraft_engine::shortcuts::Platform::here())
    };
    for step in [1, 5, 8] {
        let name = format!("Fit Curve {step}");
        assert!(answers(&mut t, &name).iter().any(|n| n.starts_with(&name)), "{name}");
        assert!(t.frames.texts().iter().any(|run| run.text == key_of(step)), "{name}");
        key(&mut t, "Escape", json!({}));
        t.frames(3);
    }
    for name in ["Rename Filter", "Remove Field"] {
        assert!(!answers(&mut t, name).iter().any(|n| n.starts_with(name)), "{name}");
        key(&mut t, "Escape", json!({}));
        t.frames(3);
    }
}

/// The arrow of a kerning key does not tell whether the pair gets wider or closer. The tooltip does.
#[test]
fn the_tooltip_of_a_kerning_command_says_wider_or_closer() {
    let mut t = started();
    for (name, says) in [("Increase Kerning on Left Side", "Text: wider"), ("Decrease Kerning on Left Side", "Text: closer")] {
        answers(&mut t, name);
        let row = rect(&mut t, name).center();
        hover(&mut t, row);
        t.frames.advance(2.0);
        t.frames(3);
        assert!(t.frames.texts().iter().any(|run| run.text == says), "{says}");
        key(&mut t, "Escape", json!({}));
        t.frames(3);
    }
}

/// What can't run now says why, as things are when Search opens, and Return does nothing with it. One Escape closes it,
/// whatever was typed.
#[test]
fn search_says_why_a_row_cannot_be_chosen_now() {
    let mut t = started();
    for (place, why) in [("weights", None), ("proof", Some("Left Pane: Nothing stands at the left here")), ("weights", None)] {
        go(&mut t, json!({"place": place}));
        let names = answers(&mut t, "left pane");
        let found = names.iter().find(|n| n.starts_with("Left Pane")).unwrap_or_else(|| panic!("{place}: {names:?}"));
        assert_eq!(found, why.unwrap_or("Left Pane"));
        if why.is_some() {
            key(&mut t, "Return", json!({}));
            assert!(t.app.places.as_ref().unwrap().search.open);
        }
        key(&mut t, "Escape", json!({}));
        t.frames(3);
        assert!(!t.app.places.as_ref().unwrap().search.open);
    }
}

/// Export Results stands in the Window menu and in Search: off, with why, until an export has reported something.
#[test]
fn export_results_can_be_chosen_after_an_export() {
    let mut t = started();
    let row = |t: &mut TestApp| {
        let bar = t.ok("ui.menu.list", json!({}));
        let window = bar.as_array().unwrap().iter().find(|menu| menu["title"] == "Window").unwrap();
        window["items"].as_array().unwrap().iter().find(|r| r["command"] == "file.exportResults").unwrap()["enabled"].clone()
    };
    let found = |t: &mut TestApp| {
        let names = answers(t, "export results");
        key(t, "Escape", json!({}));
        t.frames(3);
        names.into_iter().find(|n| n.starts_with("Export Results"))
    };
    assert_eq!(row(&mut t), false);
    assert_eq!(found(&mut t).as_deref(), Some("Export Results: Export a font from the File menu first"));
    let reply = json!({"fonts": [{"instance": "Bold", "files": [{"path": "/x/Bold.ttf"}]}]});
    crate::app::export_results::after_run(&mut t.app, "file.exportStatic", &reply);
    t.frames(3);
    assert_eq!(row(&mut t), true);
    assert_eq!(found(&mut t).as_deref(), Some("Export Results"));
    t.ok("ui.menu.invoke", json!({"command": "file.exportResults"}));
    assert!(t.app.view.export_results.open);
}

/// A command by another app's word and by what it does, a panel, a tool, a field of Font Info by its technical name, a
/// setting, a page of a place.
#[test]
fn search_finds_everything_by_the_words_people_use() {
    let mut t = started();
    for (typed, name) in [
        ("unite", "Remove Overlap"),
        ("metrics window", "Spacing"),
        ("undo history", "History"),
        ("ellipse", "Ellipse"),
        ("square", "Rectangle"),
        ("fstype", "Embedding"),
        ("vendor url", "Website"),
        ("openTypeOS2TypoAscender", "typoAscender"),
        ("dark mode", "Theme"),
        ("line spacing", "Line spacing"),
    ] {
        let names = answers(&mut t, typed);
        assert!(names.iter().any(|n| n.starts_with(name)), "{typed}: {names:?}");
        key(&mut t, "Escape", json!({}));
        t.frames(3);
    }
}

/// Search leads to each setting in the section of Settings that has it now, by the name it has there and by the one it had in
/// the window with panels, and to none the window no longer has.
#[test]
fn search_leads_to_a_setting_where_it_stands_now() {
    use super::finds::{Typed, all};
    use super::search::Goal;
    let mut t = started();
    let mut things = Vec::new();
    let app = &t.app;
    let places = app.places.as_ref().unwrap();
    t.frames.frame(Vec::new(), |ui| things = all(ui, places, app));
    let section = |typed: &str| {
        let typed = Typed::new(typed);
        let settings = things.iter().filter_map(|thing| match &thing.goal {
            Goal::Command(command) if command.id.as_str() == "app.settings" => Some((thing.rank(&typed)?, thing, command.params["section"].clone())),
            _ => None,
        });
        settings.min_by_key(|(rank, ..)| *rank).map(|(_, thing, section)| (thing.name.clone(), section.as_str().unwrap_or_default().to_string()))
    };
    for (typed, name, id) in [
        ("theme", "Theme", "theme"),
        ("canvas", "Canvas", "canvas"),
        ("mode", "Mode", "theme"),
        ("node size", "Node size", "canvas"),
        ("handle size", "Node size", "canvas"),
        ("height lines", "Height lines", "canvas"),
        ("metric lines", "Height lines", "canvas"),
        ("smooth nodes", "Smooth nodes", "canvas"),
        ("lever ratio", "Slow drag", "editing"),
        ("sample strings", "Sample Texts", "sampleStrings"),
        ("enable external preview", "Enable External Preview", "sharing"),
        ("new window design", "New window design", "userSettings"),
    ] {
        assert_eq!(section(typed), Some((name.to_string(), id.to_string())), "{typed}");
    }
    for gone in ["power nudge", "text view width", "display unicode value", "kerning group names"] {
        assert_eq!(section(gone), None, "{gone}");
    }
}

/// A command for all masters is found once by its name, and once more for the master in use.
#[test]
fn search_names_the_master_a_command_is_kept_to() {
    let mut t = started();
    crate::places::testing::go(&mut t, json!({"place": "edit", "glyph": "n"}));
    let names = answers(&mut t, "decompose glyph");
    let first = names.iter().find(|name| name.starts_with("Decompose Glyph")).unwrap();
    assert!(!first.contains("Only"), "{names:?}");
    assert_eq!(names.iter().filter(|name| name.starts_with("Decompose Glyph in ") && name.contains(" Only")).count(), 1, "{names:?}");
    assert!(names.iter().all(|name| !name.contains("All Masters")), "{names:?}");
}

/// Words of other font editors that mean one thing here lead to it first, and a command is found by plain words too.
#[test]
fn search_puts_first_what_a_word_means() {
    let mut t = started();
    for (typed, name) in [
        ("space center", "Spacing"),
        ("sidebearing", "Spacing"),
        ("x-height", "Heights"),
        ("brace layer", "One glyph"),
        ("master", "Masters"),
        ("weights", "Masters"),
        ("release", "Export"),
        ("change", "Batch Edit"),
        ("compare", "Compare"),
        ("alternate", "Make Alternate"),
        ("svg", "Outlines"),
        ("Illustrator", "Outlines"),
        ("add component", "Add Component"),
        ("add part", "Add Component"),
        ("mark places", "Marks"),
        ("accent place", "Marks"),
        ("letters", "Glyphs"),
        ("merge overlaps", "Remove Overlap"),
        ("new backup layer", "Layers"),
        ("keep version", "Layers"),
    ] {
        let names = answers(&mut t, typed);
        // The first answer is the chosen one.
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let chosen = all["elements"].as_array().unwrap().iter().rfind(|e| e["role"] == "button" && e["toggled"] == true).map(|e| e["label"].clone());
        assert!(chosen.is_some_and(|n| n.as_str().is_some_and(|n| n.starts_with(name))), "{typed}: {names:?}");
        key(&mut t, "Escape", json!({}));
        t.frames(3);
    }
}

/// The button under the lines of Edit is found by its name, and Return begins a line, from any place.
#[test]
fn search_adds_a_line_of_text() {
    let mut t = started();
    let names = answers(&mut t, "add line");
    assert!(names.iter().any(|n| n == "Add Line"), "{names:?}");
    key(&mut t, "Return", json!({}));
    t.frames(4);
    let first = &t.app.places.as_ref().unwrap().first;
    assert_eq!((first.place, first.made["edit"].held_tool()), ("edit", "text"));
}

/// Return on a panel shows it in Edit.
#[test]
fn search_opens_a_panel() {
    let mut t = started();
    answers(&mut t, "undo list");
    key(&mut t, "Return", json!({}));
    t.frames(3);
    assert!(t.app.places.as_ref().unwrap().dock.is_open(crate::shell::dock::PanelId::Own("edit.history")));
}

/// A row that leads to a panel does so from Search too, and changes nothing in the font.
#[test]
fn search_opens_the_panel_a_row_leads_to() {
    use crate::shell::dock::PanelId;
    for (row, panel) in [("Auto Space", "edit.batch"), ("Transformations", "edit.transform")] {
        let mut t = started();
        go(&mut t, json!({"place": "glyphs", "glyph": "n"}));
        let before = crate::places::testing::steps(&t);
        answers(&mut t, row);
        key(&mut t, "Return", json!({}));
        t.frames(6);
        let places = t.app.places.as_ref().unwrap();
        assert_eq!((places.first.place, places.dock.is_open(PanelId::Own(panel))), ("edit", true), "{row}");
        assert_eq!(crate::places::testing::steps(&t), before, "{row}");
    }
}

#[test]
fn reset_window_puts_the_panes_back_and_stays_in_the_place() {
    let mut t = started();
    go(&mut t, json!({"place": "weights"}));
    go(&mut t, json!({"place": "edit", "second": true}));
    t.ok("engine.execute", json!({"command": "view.rightPane", "params": {"on": false}}));
    t.ok("engine.execute", json!({"command": "window.palette", "params": {"on": false}}));
    t.frames(2);
    t.ok("ui.menu.invoke", json!({"command": "view.resetWindow"}));
    t.frames(3);
    let places = t.app.places.as_ref().unwrap();
    assert_eq!((places.first.place, places.second.is_none()), ("weights", true));
    assert!(places.pane_shows(true) && places.pane_shows(false));
}

/// Each window has its own rows for the panes and for going back to the start.
#[test]
fn the_view_menu_has_the_rows_of_the_window_that_shows() {
    let mut t = window();
    let has = |t: &mut TestApp, id: &str| t.ok("ui.menu.list", json!({})).to_string().contains(&format!("\"{id}\""));
    assert!(has(&mut t, "view.leftPane") && has(&mut t, "view.resetWindow") && !has(&mut t, "window.resetLayout"));
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": false}}));
    t.frames(3);
    assert!(!has(&mut t, "view.leftPane") && !has(&mut t, "view.resetWindow") && has(&mut t, "window.resetLayout"));
}

/// On a Mac the close, minimise and zoom buttons stand over the start of the bar.
#[test]
fn the_font_name_leaves_room_for_the_window_buttons_of_a_mac() {
    use craft::host::target::{Os, ShellInfo};
    use craft::ui::runtime::InstallSpec;
    use craft::ui::testing::Frames;
    use craft::ui::testing::windows::NoWindows;
    use craft::window::policy::{Decision, Desktop, DesktopKind, Frame, MacInset};

    let desktop = Desktop { kind: DesktopKind::Other, ssd: None, gtk_theme: None, icon_theme: None };
    let decision = Decision { frame: Frame::Inset(MacInset::default()), overridden: None, desktop };
    let ctx = egui::Context::default();
    assert!(craft::ui::install(&ctx, InstallSpec::new(ShellInfo::default().os(Os::Mac), Arc::new(NoWindows)).frame(decision)).is_ok());
    let mut app = crate::app::GlyphCraftApp::open(&ctx, crate::app::tongue::only(Vec::new()));
    app.session = crate::places::testing::font();
    app.native_menu = Some(craft::menu::NativeMenu::new(Box::new(Quiet)));
    crate::places::commands::switch(&mut app, true);
    let mut t = TestApp::over(Frames::over(ctx), app);
    open_another(&mut t);
    let id = element(&mut t, "Open fonts");
    let all = t.ok("ui.elements", json!({"limit": 1000}));
    let menu = all["elements"].as_array().unwrap().iter().find(|e| e["id"] == json!(id)).unwrap();
    assert!(menu["rect"][0].as_f64().unwrap() >= f64::from(MacInset::default().leading), "{menu}");
}

#[test]
fn a_font_opens_at_the_first_drawn_letter_of_its_main_script() {
    let mut t = started();
    for (drawn, name) in [("ABCกขคง", "uni0E01"), ("1жзБ", "uni0411")] {
        t.app.session = crate::places::testing::font_of(&drawn.chars().map(u32::from).collect::<Vec<u32>>(), &[]);
        t.frames(3);
        assert_eq!(t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false).as_ref(), name);
    }
}

#[test]
fn the_languages_chosen_for_a_font_outlive_the_window() {
    let mut places = super::Places::default();
    places.languages.show(1, Some("/a".into()));
    places.languages.choose(vec!["thai/th".into()]);
    let setups = super::Setups::read(&places.stored_value());
    places.arrange_there(super::Arrangement::default());
    assert_eq!(places.languages.now().map(<[String]>::len), Some(1), "another arrangement leaves them");
    let mut again = super::Places::of(super::Arrangement::default(), setups);
    again.languages.show(7, Some("/a".into()));
    assert_eq!(again.languages.now(), places.languages.now());
}

/// Work that is too large to keep is said once, with the place it is of and what it is.
#[test]
fn work_that_does_not_fit_is_said_once() {
    let mut t = window();
    go(&mut t, json!({"place": "edit"}));
    let texts = |n: usize| (0..n).map(|i| json!(format!("{i}{}", "n".repeat(10_000)))).collect::<Value>();
    let mut keep = |own: Value| {
        t.app.places.as_mut().unwrap().first.made.get_mut("edit").unwrap().take_work("edit.own", &own);
        let kept = t.app.places.as_ref().unwrap().stored_value()["work"]["edit.own"].as_array().unwrap().len();
        t.frames(2);
        let said = t.ok("ui.inspect", json!({}))["places"]["said"]
            .as_str()
            .is_some_and(|said| said.contains("(your sample texts) has more texts and settings than"));
        t.app.places.as_mut().unwrap().said = None;
        (kept, said)
    };
    assert_eq!(keep(texts(2)), (2, false));
    assert_eq!(keep(texts(9)), (6, true));
    assert_eq!(keep(texts(10)), (6, false), "it was said");
    assert_eq!(keep(texts(3)), (3, false));
    assert_eq!(keep(texts(9)), (6, true), "after all of it fitted it is new");
}

#[test]
fn enter_in_a_field_ends_the_typing_and_the_next_one_is_the_places() {
    let mut t = started();
    let place = |t: &mut TestApp| t.ok("ui.inspect", json!({}))["places"]["first"]["place"].clone();
    go(&mut t, json!({"place": "weights", "glyph": "n"}));
    enter(&mut t, "Width Bold", "520");
    assert_eq!(place(&mut t), json!("weights"));
    key(&mut t, "D", json!({}));
    t.frames(3);
    assert_eq!(place(&mut t), json!("edit"));
}

/// What one does in a place to have its letter drawn.
enum Asks {
    Key(&'static str),
}

/// Proof, Compare and Release, which take a text or files, have a test of this of their own.
#[test]
fn every_place_that_leads_to_drawing_opens_the_letter_in_edit_and_escape_leads_back() {
    let mut t = window();
    let run = |t: &mut TestApp, command: &str, params: Value| t.ok("engine.execute", json!({"command": command, "params": params}));
    run(&mut t, "glyph.addGlyphs", json!({"text": "acutecomb"}));
    for layer in masters(&t.app.session) {
        let mark = json!({"glyph": "acutecomb", "layer": layer, "x": 60, "y": 540, "width": 80, "height": 80});
        run(&mut t, "path.addRectangle", mark);
        for (glyph, name, x) in [("acutecomb", "_top", 100), ("n", "top", 250)] {
            run(&mut t, "anchor.add", json!({"glyph": glyph, "layer": layer, "name": name, "x": x, "y": 500}));
        }
    }
    t.frames(3);
    let now = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        (places.first.place, places.glyph_of(&t.app.view.state, false).to_string(), places.view_of(&t.app.view.state, false).unwrap().weight)
    };
    let cases = [
        ("weights", json!({"glyph": "o", "view": "letter"}), Asks::Key("D"), "o"),
        ("weights", json!({"glyph": "h", "view": "word"}), Asks::Key("D"), "h"),
        ("weights", json!({"glyph": "o", "view": "styles"}), Asks::Key("D"), "o"),
        ("marks", json!({"glyph": "acutecomb", "page": "marks"}), Asks::Key("Enter"), "acutecomb"),
        // The anchor of a base glyph: the glyph under the marks.
        ("marks", json!({"glyph": "n", "spot": "top"}), Asks::Key("Enter"), "n"),
    ];
    for (place, mut at, asks, letter) in cases {
        let held = at["glyph"].as_str().unwrap().to_string();
        at["place"] = json!(place);
        at["weight"] = json!(2);
        go(&mut t, at);
        t.frames(3);
        assert_eq!(now(&t), (place, held, 2));
        let Asks::Key(name) = asks;
        key(&mut t, name, json!({}));
        t.frames(6);
        assert_eq!(now(&t), ("edit", letter.to_string(), 2), "from {place}");
        key(&mut t, "Escape", json!({}));
        t.frames(3);
        assert_eq!(now(&t).0, place);
    }
}

/// Who goes to Edit by the bar works there: Escape does not throw them out.
#[test]
fn escape_stays_in_edit_when_one_went_there_by_the_bar() {
    let mut t = window();
    go(&mut t, json!({"place": "weights", "glyph": "o"}));
    key(&mut t, "E", json!({}));
    for _ in 0..3 {
        key(&mut t, "Escape", json!({}));
        t.frames(3);
        assert_eq!(t.app.places.as_ref().unwrap().first.place, "edit");
    }
}

/// The keys that edit a text do nothing to the letters while one types.
#[test]
fn backspace_and_the_arrows_in_a_field_leave_the_letters_alone() {
    let mut t = started();
    go(&mut t, json!({"place": "glyphs", "glyph": "o"}));
    let before = steps(&t);
    let id = element(&mut t, "Find glyph");
    t.ok("ui.click", json!({"element": id}));
    t.frames(3);
    t.ok("ui.text", json!({"text": "o"}));
    for name in ["Backspace", "Delete", "ArrowLeft"] {
        key(&mut t, name, json!({}));
    }
    t.frames(3);
    assert!(t.app.dialogs.open.is_none(), "no question whether to take the letter out");
    assert_eq!((steps(&t), &*t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false)), (before, "o"));
}

/// Search finds a language by its own name and a set by its name, and Glyphs shows its letters.
#[test]
fn search_leads_to_the_letters_of_a_set_and_of_a_language() {
    // Greek has none of the letters held before it; Czech has them.
    for (typed, before, name) in [("Ελληνικά", ["n", "h"], "Greek"), ("Greek Core", ["n", "h"], "Greek Core"), ("Čeština", ["z", "y"], "Czech")]
    {
        let mut t = started();
        // The second time Glyphs shows that list already, and the window holds a letter chosen elsewhere.
        for held in before {
            go(&mut t, json!({"place": "weights", "glyph": held}));
            key(&mut t, "K", json!({"cmd": true}));
            t.ok("ui.text", json!({"text": typed}));
            t.frames(3);
            key(&mut t, "Return", json!({}));
            t.frames(4);
            assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["place"], json!("glyphs"), "{typed}");
            element(&mut t, &format!("Remove Filter: {name}"));
        }
    }
}

/// Light and Bold are drawn at two widths. The track of the second axis leads to the narrow ones and to places between them; the letter stays in its weight, in the row and in the texts, and is drawn where there is a drawing.
#[test]
fn the_scale_of_a_second_axis_leads_to_its_drawings_and_between_them() {
    let mut t = started();
    t.app.session = crate::places::testing::two_axes();
    t.frames(3);
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 2}));
    let held = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        let view = places.view_of(&t.app.view.state, false).unwrap();
        let weight = view.weight().unwrap();
        (weight.drawn.clone(), weight.location.clone(), view.doc.names[view.weight].clone(), view.doc.weights.len())
    };
    assert_eq!((held(&t).0.as_deref(), held(&t).2.as_str()), (Some("m02"), "Bold"));
    let ends = |t: &mut TestApp| {
        let track = of_axis(t, "slider", "Width").1;
        (track.left() + 8.0, track.center().x, track.right() - 8.0, track.center().y)
    };
    let (left, _, right, y) = ends(&mut t);
    drag(&mut t, PointerButton::Primary, pos2(right, y), pos2(left, y));
    t.frames(3);
    assert_eq!(held(&t), (Some("m04".into()), vec![900.0, 75.0], "Bold".into(), 2));
    assert_eq!(t.app.view.tab().master.as_deref(), Some("m04"), "one draws there");
    let (left, middle, _, y) = ends(&mut t);
    drag(&mut t, PointerButton::Primary, pos2(left, y), pos2(middle, y));
    t.frames(3);
    let (drawn, at, name, count) = held(&t);
    assert_eq!((drawn, name.as_str(), count), (None, "Bold", 3), "calculated, with every master of the usual width");
    assert!(at[0] == 900.0 && at[1] > 80.0 && at[1] < 95.0, "{at:?}");
    go(&mut t, json!({"place": "edit", "axes": {"wdth": 100}}));
    assert_eq!(held(&t).0.as_deref(), Some("m02"), "and back");
}

/// The control of the axis `name` that has `role`: its id and where it is.
fn of_axis(t: &mut TestApp, role: &str, name: &str) -> (String, egui::Rect) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["role"] == role && e["label"] == name);
    // The strip lies under everything else.
    let one = named.max_by_key(|e| e["rect"][1].as_f64().map(|top| top as i64)).unwrap_or_else(|| panic!("no {role} `{name}` in {all}"));
    let at = |i: usize| one["rect"][i].as_f64().unwrap() as f32;
    (one["id"].as_str().unwrap().to_string(), egui::Rect::from_min_max(pos2(at(0), at(1)), pos2(at(2), at(3))))
}

/// The place on the axes one looks at, and how many weights the row has.
fn stands(t: &TestApp) -> (Vec<f64>, usize) {
    let places = t.app.places.as_ref().unwrap();
    let view = places.view_of(&t.app.view.state, false).unwrap();
    (view.weight().unwrap().location.clone(), view.doc.weights.len())
}

/// Types `text` into the number of the axis `name`.
fn type_axis(t: &mut TestApp, name: &str, text: &str) {
    let field = of_axis(t, "spinButton", name).0;
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    t.ok("ui.text", json!({"text": text}));
    t.ok("ui.key", json!({"key": "Return"}));
    t.frames(4);
}

/// A number leads to any place on an axis, one between the weights among them, which is a weight as long as it is held.
/// Reset leads back on its own axis. None of it is a step of the font.
#[test]
fn a_number_typed_leads_an_axis_there_and_reset_leads_back() {
    let mut t = started();
    t.app.session = crate::places::testing::two_axes();
    t.frames(3);
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 0}));
    let before = steps(&t);
    type_axis(&mut t, "Weight", "450");
    assert_eq!(stands(&t), (vec![450.0, 100.0], 4));
    type_axis(&mut t, "Width", "90");
    assert_eq!(stands(&t), (vec![450.0, 90.0], 4), "the weight stays as heavy");
    type_axis(&mut t, "Width", "4000");
    assert_eq!(stands(&t).0, [450.0, 100.0], "not beyond the drawings");
    type_axis(&mut t, "Weight", "heavy");
    assert_eq!(stands(&t).0, [450.0, 100.0], "no number");
    type_axis(&mut t, "Width", "90");
    let field = of_axis(&mut t, "spinButton", "Weight").1;
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let beside = |e: &&Value| {
        let (left, top) = (e["rect"][0].as_f64().unwrap_or(-1.0) as f32, e["rect"][1].as_f64().unwrap_or(-1.0) as f32);
        e["label"] == "Reset" && left >= field.right() - 1.0 && left < field.right() + 20.0 && (top - field.top()).abs() < 10.0
    };
    let reset = all["elements"].as_array().unwrap().iter().find(beside).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": reset}));
    t.frames(4);
    assert_eq!(stands(&t), (vec![100.0, 90.0], 3), "the weight in passing went");
    assert_eq!(steps(&t), before);
}

/// Of five axes some stand closed. A press on the head of one opens it, and one that stood open closes.
#[test]
fn a_press_on_a_closed_head_opens_the_axis() {
    let mut t = started();
    let mut s = crate::places::testing::two_axes();
    let more = ["Size", "Lean", "Grade"];
    s.edit("three axes more", |font| {
        for (n, name) in more.iter().enumerate() {
            let axis = glyphcraft_model::Axis { name: (*name).into(), tag: name.to_uppercase(), ..Default::default() };
            font.axes.edit().push(axis);
            let axis = font.axes[n + 2].id;
            let masters = Arc::make_mut(&mut font.masters);
            masters.iter_mut().for_each(|master| master.location.set(axis, 0.0));
            let mut far = masters[0].clone();
            far.id = format!("far{n}");
            far.name = format!("Far {name}");
            far.location.set(axis, 50.0);
            masters.push(far);
            let instances = Arc::make_mut(&mut font.instances);
            instances.iter_mut().for_each(|instance| instance.location.set(axis, 0.0));
            let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
            for name in names {
                let mut g = font.glyph_mut(&name)?;
                let mut layer = g.layers[0].clone();
                layer.id = format!("far{n}");
                layer.master = layer.id.clone();
                g.layers.push(layer);
            }
        }
        Ok(())
    })
    .unwrap();
    t.app.session = s;
    t.frames(3);
    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 0}));
    // Only an open axis has its stops to press.
    let open = |t: &mut TestApp| more.map(|name| crate::places::testing::found(t, &format!("{name} 50")).is_some());
    let before = open(&mut t);
    let closed = before.iter().rposition(|open| !open).expect("not all fit");
    let head = of_axis(&mut t, "button", more[closed]).0;
    t.ok("ui.click", json!({"element": head}));
    t.frames(4);
    let after = open(&mut t);
    assert!(after[closed], "{before:?} {after:?}");
    press(&mut t, &format!("{} 50", more[closed]));
    assert_eq!(stands(&t).0[closed + 2], 50.0);
}

/// A drawing whose name says nothing of its weight is not called by the weight of the usual width.
#[test]
fn a_condensed_drawing_is_named_as_itself_in_the_row() {
    let mut t = started();
    t.app.session = crate::places::testing::two_axes();
    t.app.session.execute("font.master.set", &json!({"masters": [{"id": "m03"}], "name": "Condensed"})).unwrap();
    t.frames(3);
    go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wdth": 75}}));
    assert_eq!(*t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().doc.names, ["Condensed", "Bold"]);
}

/// Bold has a shape more than Regular: in every place but Edit a sign stands at it. A press holds Bold and shows on the
/// canvas of Edit which point goes with which. There the row over the weights says what is wrong in place of the sign, and leads to
/// the place that repairs it.
#[test]
fn a_sign_at_a_weight_that_does_not_blend_shows_the_points_and_leads_to_the_repair() {
    let held = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        let drawn = places.view_of(&t.app.view.state, false).unwrap().weight().unwrap().drawn.clone();
        (places.first.place, drawn)
    };
    let found = crate::places::testing::found;
    let mut t = started();
    go(&mut t, json!({"place": "glyphs", "glyph": "n", "weight": 0}));
    let sign = "Doesn’t match";
    assert!(found(&mut t, sign).is_none());
    t.app.session.execute("path.addRectangle", &json!({"glyph": "n", "layer": "m02", "x": 600, "y": 0, "width": 40, "height": 90})).unwrap();
    t.frames(3);
    press(&mut t, sign);
    assert!(t.app.view.display.master_compatibility);
    assert_eq!(held(&t), ("edit", Some("m02".to_string())));
    t.frames(4);
    assert!(found(&mut t, "Medium is unavailable. Bold has 2 shapes (paths), Regular 1").is_some());
    assert!(found(&mut t, sign).is_none(), "the row says it");

    go(&mut t, json!({"place": "edit", "glyph": "n", "weight": 0}));
    let buttons = t.ok("ui.elements", json!({"role": "button", "prefix": "Show", "limit": 2000}));
    let show = buttons["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Show").unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": show}));
    t.frames(4);
    assert_eq!(held(&t), ("weights", Some("m02".to_string())));
}

/// The narrow Bold one holds is drawn for another width from now on: the row goes there with it, and nowhere else.
#[test]
fn the_row_goes_along_when_the_held_drawing_moves_to_another_width() {
    let mut t = started();
    t.app.session = crate::places::testing::two_axes();
    t.frames(3);
    go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wdth": 75}, "weight": 1}));
    t.ok("engine.execute", json!({"command": "font.master.set", "params": {"masters": [{"id": "m04"}], "axes": {"wdth": 60}}}));
    t.frames(3);
    let places = t.app.places.as_ref().unwrap();
    let view = places.view_of(&t.app.view.state, false).unwrap();
    let held = view.weight().unwrap();
    assert_eq!((held.drawn.as_deref(), held.location.as_slice()), (Some("m04"), [900.0, 60.0].as_slice()));
}

/// The word people type leads to the panel that adds color layers, also in a letter that has none.
#[test]
fn search_leads_from_color_to_the_color_layers() {
    let mut t = started();
    let names = answers(&mut t, "color");
    assert!(names.iter().any(|n| n.starts_with("Color layers")), "{names:?}");
    key(&mut t, "Return", json!({}));
    t.frames(6);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "edit");
    let before = steps(&t);
    choose(&mut t, "Add Color Layer", "Add Color Layer");
    assert_eq!(steps(&t), before + 1);
}
