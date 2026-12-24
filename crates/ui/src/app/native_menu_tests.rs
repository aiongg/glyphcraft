//! The Mac's menu bar over a stand-in for AppKit: what it is given, and what an item or a key of it does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use craft::keymap::{Chord, Mods};
use craft::menu::{Backend, CommandRef, Dispatch, Event, ItemKind, Menu, MenuBar, MenuRole, NativeMenu, Node};
use serde_json::json;

use crate::testing::TestApp;

/// What AppKit would show, and what the person does with it.
#[derive(Clone, Default)]
struct Mac {
    shown: Rc<RefCell<MenuBar>>,
    events: Rc<RefCell<Vec<Event>>>,
    dispatch: Rc<RefCell<Dispatch>>,
    open: Rc<Cell<bool>>,
}

impl Backend for Mac {
    fn sync(&mut self, bar: &MenuBar) {
        *self.shown.borrow_mut() = bar.clone();
    }
    fn drain(&mut self) -> Vec<Event> {
        self.events.borrow_mut().drain(..).collect()
    }
    fn tracking(&self) -> bool {
        self.open.get()
    }
    fn update_while_open(&self) -> bool {
        true
    }
    fn attach(&mut self, dispatch: Dispatch) {
        *self.dispatch.borrow_mut() = dispatch;
    }
}

impl Mac {
    /// Chooses the item of `id`, with the pointer or with its key.
    fn choose(&self, id: &str, by_key: bool) {
        let bar = self.shown.borrow().clone();
        let item = bar.items().into_iter().find(|i| i.command.id == id).unwrap().clone();
        assert!(item.enabled, "{id} is greyed");
        let held = if by_key { item.shortcut.unwrap().mods } else { Mods::NONE };
        let event = self.dispatch.borrow().chosen(&item.command, item.shortcut.as_ref(), item.layout_shortcut, by_key, held, item.alternate.as_ref());
        self.events.borrow_mut().push(event);
    }

    /// Opens or closes a menu.
    fn open(&self, open: bool) {
        self.open.set(open);
        if open {
            self.events.borrow_mut().push(Event::Opened);
        }
    }

    fn enabled(&self, id: &str) -> bool {
        self.shown.borrow().items().into_iter().any(|i| i.command.id == id && i.enabled)
    }

    fn checked(&self, id: &str) -> bool {
        self.shown.borrow().items().into_iter().any(|i| i.command.id == id && i.kind == ItemKind::Check(true))
    }
}

/// The app with the Mac's bar up.
fn on_a_mac(t: &mut TestApp) -> Mac {
    let mac = Mac::default();
    t.app.native_menu = Some(NativeMenu::new(Box::new(mac.clone())));
    frames(t);
    mac
}

/// Frames as the window runs them, the bar read before each.
fn frames(t: &mut TestApp) {
    for _ in 0..3 {
        super::poll(&mut t.app);
        t.frame();
    }
}

fn rows(nodes: &[Node], path: &str, out: &mut Vec<String>) {
    for node in nodes {
        match node {
            Node::Item(item) => out.push(format!("{path} › {} ({})", item.label, item.command.key())),
            Node::Submenu { label, children, .. } => rows(children, &format!("{path} › {label}"), out),
            _ => {}
        }
    }
}

fn listed(menus: &[Menu]) -> Vec<String> {
    let mut out = Vec::new();
    for menu in menus {
        rows(&menu.children, &menu.title, &mut out);
    }
    out
}

/// Every row of the drawn menus is in the Mac's bar at the same place, but About, Settings and Quit, which stand in the
/// app's own menu; and each row shows the shortcut the drawn one shows.
#[test]
fn the_bar_holds_every_row_of_the_drawn_menus() {
    let mut t = TestApp::new();
    let mac = on_a_mac(&mut t);
    let bar = mac.shown.borrow().clone();
    let native = listed(&bar.menus);
    let moved = ["(app.about)", "(app.settings)", "(app.quit)"];
    let drawn = listed(&t.app.catalog.menu.menus);
    assert!(drawn.len() > 200, "the tree is there: {}", drawn.len());
    let missing: Vec<_> = drawn.into_iter().filter(|r| !moved.iter().any(|id| r.ends_with(id)) && !native.contains(r)).collect();
    assert!(missing.is_empty(), "{missing:?}");
    let app = bar.menu(MenuRole::App).unwrap();
    let own = listed(std::slice::from_ref(app));
    assert_eq!(app.title, "GlyphCraft");
    for wanted in ["About GlyphCraft (app.about)", "Settings… (app.settings)", "Quit GlyphCraft (app.quit)"] {
        assert!(own.iter().any(|r| r.ends_with(wanted)), "{wanted} in {own:?}");
    }
    let titles: Vec<&str> = bar.menus.iter().skip(1).map(|m| m.title.as_str()).collect();
    assert_eq!(titles, t.app.catalog.menu.menus.iter().map(|m| m.title.as_str()).collect::<Vec<_>>());

    let keys = |id: &str| bar.items().into_iter().find(|i| i.command.id == id).and_then(|i| i.shortcut);
    assert_eq!(keys("app.settings"), Chord::parse("Cmd+Comma").ok());
    assert_eq!(keys("file.save"), Chord::parse("Cmd+S").ok());
    assert_eq!(keys("edit.undo"), Chord::parse("Cmd+Z").ok());
    for item in bar.items() {
        let drawn = craft::ui::runtime::commands::chord(&t.frames.ctx, &item.command);
        assert!(drawn.is_none() || item.shortcut == drawn, "{}: {:?} is not {drawn:?}", item.command.id, item.shortcut);
    }
}

/// An item chosen with the pointer runs its command once, one chosen with its key runs it once, in both windows.
#[test]
fn an_item_and_its_key_run_the_command() {
    for places in [false, true] {
        let mut t = TestApp::new();
        t.ok("engine.execute", json!({"command": "path.addRectangle", "params": {"glyph": "A", "x": 0, "y": 0, "width": 10, "height": 10}}));
        if places {
            t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
        }
        let mac = on_a_mac(&mut t);
        let steps = |t: &TestApp| t.app.session.active().unwrap().history.undo.len();
        let made = steps(&t);
        mac.choose("edit.undo", false);
        frames(&mut t);
        assert_eq!(steps(&t), made - 1, "a click undoes one step (places: {places})");
        mac.choose("edit.redo", true);
        frames(&mut t);
        assert_eq!(steps(&t), made, "the key redoes it (places: {places})");
        mac.choose("app.settings", true);
        frames(&mut t);
        assert!(t.app.view.settings.open, "Settings opens (places: {places})");
    }
}

/// As a menu opens its rows say what is so now: a switch that is on is checked, a command that cannot run is greyed.
#[test]
fn an_open_menu_shows_checks_and_greyed_rows() {
    let mut t = TestApp::new();
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    let mac = on_a_mac(&mut t);
    assert!(mac.enabled("edit.undo"), "closed, the key of a greyed row still reaches the window");
    let on = mac.checked("view.showGuides");
    t.ok("engine.execute", json!({"command": "view.showGuides", "params": {}}));
    mac.open(true);
    frames(&mut t);
    assert!(!mac.enabled("edit.undo"), "there is nothing to undo");
    assert_eq!(mac.checked("view.showGuides"), !on, "the switch was turned");
    mac.open(false);
    frames(&mut t);
    assert!(mac.enabled("edit.undo"));
}

/// With a text field typing, the editing keys go to the field and not to the font; a dialog greys the bar.
#[test]
fn a_text_field_keeps_its_keys_and_a_dialog_greys_the_bar() {
    let mut t = TestApp::new();
    let mac = on_a_mac(&mut t);
    t.app.native_menu.as_mut().unwrap().set_gate(craft::menu::Gate::default().text_editing(true));
    let chosen = |command: &str, keys: &str, by_key: bool| {
        let keys = Chord::parse(keys).unwrap();
        mac.dispatch.borrow().chosen(&CommandRef::new(command), Some(&keys), false, by_key, keys.mods, None)
    };
    assert!(matches!(chosen("edit.copy", "Cmd+C", true), Event::Key(_)));
    assert!(matches!(chosen("edit.copy", "Cmd+C", false), Event::Tap(_)), "Edit › Copy copies the field's text");
    assert!(matches!(chosen("glyph.removeGlyph", "Cmd+Delete", true), Event::Key(_)), "the field deletes, the glyph stays");
    assert!(matches!(chosen("file.save", "Cmd+S", true), Event::Click(_)), "Save works while typing");

    t.ok("engine.execute", json!({"command": "app.settings", "params": {}}));
    frames(&mut t);
    assert!(!mac.enabled("file.save") && mac.enabled("edit.copy"), "a dialog greys the app's items and leaves its fields their keys");
}
