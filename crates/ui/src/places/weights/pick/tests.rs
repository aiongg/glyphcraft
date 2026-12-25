//! After every step what the window marks, what Properties writes to, what D opens and what Trash deletes are one thing. The
//! steps go the way the app goes: the screen stands in its slot of the window, so that each reading of the font reaches it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::WordSet as _;
use egui::{Response, Ui};
use glyphcraft_model::{Font, Instance};
use serde_json::{Value, json};

use super::super::lists::{Pick, Tab, Turn};
use super::super::{Mode, Show, Weights, WeightsWords};
use crate::app::Msg;
use crate::places::frame::arrange::Beside;
use crate::places::properties::Thing;
use crate::places::shared::doc::Doc;
use crate::places::shared::pan::Move;
use crate::places::shared::stand::{Stand, same};
use crate::places::testing::{go, key, optical};
use crate::places::{Parts, Place, PlaceCx, Press};
use crate::testing::TestApp;

/// Masters as it stands in the window, with a second hold on it for the test.
struct Shown(Rc<RefCell<Weights>>);

impl Place for Shown {
    fn parts(&self, cx: &PlaceCx<'_>) -> Parts {
        self.0.borrow().parts(cx)
    }
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().options(ui, cx);
    }
    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().left(ui, cx);
    }
    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().middle(ui, canvas, cx);
    }
    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().right(ui, cx);
    }
    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        self.0.borrow_mut().key(ui, press, cx)
    }
    fn carry(&mut self, doc: &Rc<Doc>, open: bool) {
        self.0.borrow_mut().carry(doc, open);
    }
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().open(at, cx);
    }
    fn view(&mut self, what: Move, cx: &mut PlaceCx<'_>) -> bool {
        self.0.borrow_mut().view(what, cx)
    }
    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        self.0.borrow_mut().undo(redo, cx)
    }
    fn undoes(&self) -> bool {
        self.0.borrow().undoes()
    }
    fn settle(&mut self) {
        self.0.borrow_mut().settle();
    }
    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().answer(tag, out, cx);
    }
    fn returns(&self) -> bool {
        true
    }
}

/// The screen on the second side of the window.
pub(in crate::places::weights) type View = Rc<RefCell<Weights>>;

/// Puts `view` on the second side of the window, which shows Masters.
pub(in crate::places::weights) fn put(t: &mut TestApp, view: Weights) -> View {
    let view = Rc::new(RefCell::new(view));
    let places = t.app.places.as_mut().unwrap();
    places.second.as_mut().unwrap().made.insert("weights", Box::new(Shown(Rc::clone(&view))));
    t.frames(2);
    view
}

/// What a pass of the window does before the second side shows, and then `f` with what that side is handed.
pub(in crate::places::weights) fn pass<R>(t: &mut TestApp, f: impl FnOnce(&mut PlaceCx<'_>) -> R) -> R {
    let mut places = t.app.places.take().unwrap();
    places.read(&mut t.app);
    let out = places.with(&mut t.app, true, |_, cx| f(cx)).unwrap();
    t.app.places = Some(places);
    out
}

/// The styles Light, Medium and Bold at 18, and the masters of [`optical`]. Edit stands at the left at Light 18, and Masters
/// beside it.
fn window(linked: bool) -> (TestApp, View) {
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = optical();
    t.app
        .session
        .edit("styles", |font| {
            let one = font.instances.first().unwrap().clone();
            let styles = [("Light", 100.0), ("Medium", 500.0), ("Bold", 900.0)];
            font.instances = Arc::new(styles.map(|(name, at)| Instance { name: name.into(), location: vec![at, 18.0], ..one.clone() }).to_vec());
            Ok(())
        })
        .unwrap();
    t.frames(2);
    go(&mut t, json!({"place": "edit", "glyph": "n", "axes": {"wght": 100, "opsz": 18}}));
    t.app.places.as_mut().unwrap().beside(Some(("weights", Beside::Right)));
    t.app.places.as_mut().unwrap().link(linked);
    t.frames(3);
    let view = put(&mut t, Weights { mode: Mode::Masters, show: Show::Every, ..Weights::default() });
    view.borrow_mut().lists.tab = Tab::Styles;
    t.frames(2);
    (t, view)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// A row is pressed.
    Style(&'static str),
    Master(&'static str),
    /// A picture in Compatibility is pressed: beside a linked Edit nobody goes there.
    Picture(&'static str),
    /// A column of the glyph, or a row of the word, is pressed.
    Column(f64),
    /// The strip leads this side elsewhere.
    Go(f64, f64),
    /// The line in use in Edit goes elsewhere.
    Line(f64, f64),
    Front(Tab),
    Mode(Mode),
    /// Another screen takes the place of this one, and this one comes back.
    Hide,
    Back,
    /// A style, called Thin, comes before all others.
    Add,
    Drop(&'static str),
    DropMaster(&'static str),
    Move(&'static str, f64),
    /// Every style goes a unit further.
    MoveAll,
    /// A row of the styles is dragged, by its place in the list.
    Drag(usize, usize),
    Trash,
    Undo,
    Redo,
    OtherFont,
    FirstFont,
}

fn styles(t: &mut TestApp, change: impl FnOnce(&mut Vec<Instance>)) {
    t.app
        .session
        .edit("styles", |font: &mut Font| {
            change(Arc::make_mut(&mut font.instances));
            Ok(())
        })
        .unwrap();
}

fn press(t: &mut TestApp, view: &View, row: &Pick) {
    pass(t, |cx| {
        let mut view = view.borrow_mut();
        let listing = view.read_lists(cx);
        view.turn(cx, Turn::Pick(row.clone(), false), &listing);
    });
}

/// Does `step`. What the font lacks by then, or the window does not show, is not pressed: then it is `false`.
fn act(t: &mut TestApp, view: &View, step: Step) -> bool {
    let font = t.app.session.font().unwrap();
    let there = match step {
        Step::Style(name) => font.instances.iter().any(|style| style.name == name),
        Step::Master(id) | Step::Picture(id) => font.master(id).is_ok(),
        _ => true,
    };
    let presses = matches!(
        step,
        Step::Style(_) | Step::Master(_) | Step::Picture(_) | Step::Column(_) | Step::Drag(..) | Step::Trash | Step::Front(_) | Step::Mode(_)
    );
    let shows = t.app.places.as_ref().unwrap().second.as_ref().unwrap().place == "weights";
    if !there || (presses && !shows) {
        return false;
    }
    let run = |t: &mut TestApp, command: &str, params: Value| {
        t.call("engine.execute", json!({"command": command, "params": params}));
    };
    let stand = |a: f64, b: f64| Stand::new(vec![a, b], None);
    match step {
        Step::Style(name) => {
            let i = font.instances.iter().position(|style| style.name == name).unwrap();
            press(t, view, &Pick::Style(i));
        }
        Step::Master(id) => press(t, view, &Pick::Master(id.into())),
        Step::Picture(id) => pass(t, |cx| view.borrow_mut().select_master(id, cx)),
        Step::Column(at) => pass(t, |cx| {
            let mut view = view.borrow_mut();
            let there = |column: &&super::super::columns::Column| column.weight.location.first() == Some(&at);
            if let Some(column) = view.columns(cx).iter().find(there) {
                view.select_column(column, cx);
            }
        }),
        Step::Go(a, b) => {
            let mut places = t.app.places.take().unwrap();
            places.move_to(&mut t.app, true, stand(a, b));
            t.app.places = Some(places);
        }
        Step::Line(a, b) => {
            let mut places = t.app.places.take().unwrap();
            places.move_to(&mut t.app, false, stand(a, b));
            t.app.places = Some(places);
        }
        Step::Front(tab) => view.borrow_mut().lists.tab = tab,
        Step::Mode(mode) => view.borrow_mut().mode = mode,
        Step::Hide => go(t, json!({"place": "proof", "second": true})),
        Step::Back => go(t, json!({"place": "weights", "second": true})),
        Step::Add => styles(t, |styles| {
            let one = Instance { name: "Thin".into(), location: vec![300.0, 18.0], ..styles.first().cloned().unwrap_or_default() };
            styles.insert(0, one);
        }),
        Step::Drop(name) => styles(t, |styles| styles.retain(|style| style.name != name)),
        Step::DropMaster(id) => run(t, "font.master.remove", json!({"masters": [{"id": id}]})),
        Step::Move(name, at) => styles(t, |styles| {
            for style in styles.iter_mut().filter(|style| style.name == name) {
                style.location[0] = at;
            }
        }),
        Step::MoveAll => styles(t, |styles| styles.iter_mut().for_each(|style| style.location[0] += 1.0)),
        Step::Drag(from, to) => pass(t, |cx| {
            let mut view = view.borrow_mut();
            let listing = view.read_lists(cx);
            view.turn(cx, Turn::Order(from, to), &listing);
        }),
        Step::Trash => pass(t, |cx| {
            let mut view = view.borrow_mut();
            let listing = view.read_lists(cx);
            view.act(cx, "delete", &listing, &WeightsWords::english());
        }),
        Step::Undo => run(t, "edit.undo", json!({})),
        Step::Redo => run(t, "edit.redo", json!({})),
        Step::OtherFont => {
            if t.app.session.documents().len() < 2 {
                let font = t.app.session.font().unwrap().clone();
                t.app.session.add_document(font, None).unwrap();
            } else {
                run(t, "document.activate", json!({"index": 1}));
            }
        }
        Step::FirstFont => run(t, "document.activate", json!({"index": 0})),
    }
    t.frames(2);
    true
}

/// What Trash would delete now: its commands are taken out before they run.
fn trash(view: &mut Weights, cx: &mut PlaceCx<'_>) -> Option<Pick> {
    let listing = view.read_lists(cx);
    let before = cx.app.sent.len();
    view.act(cx, "delete", &listing, &WeightsWords::english());
    let sent = cx.app.sent.split_off(before);
    let steps = sent.iter().find_map(|msg| match msg {
        Msg::Run(command) | Msg::Shell(command) => command.params.get("steps").cloned(),
        _ => None,
    })?;
    let params = &steps[0]["params"];
    match steps[0]["command"].as_str().unwrap() {
        "font.master.remove" => Some(Pick::Master(params["masters"][0]["id"].as_str().unwrap().into())),
        "font.instance.remove" => Some(Pick::Style(params["instances"][0]["index"].as_u64().unwrap() as usize)),
        other => panic!("{other}"),
    }
}

fn drawn(cx: &PlaceCx<'_>) -> Option<Pick> {
    cx.view.weight().and_then(|weight| weight.drawn.clone()).map(Pick::Master)
}

/// What is selected, once everything that acts on it agreed: the id of a master or of a drawing, or the name of a style, and
/// where it lies. `None` for the name where nothing is marked, and while another screen shows.
fn agreed(t: &mut TestApp, view: &View, note: &str) -> (Option<String>, Vec<f64>) {
    pass(t, |cx| {
        if cx.place != "weights" {
            return (None, Vec::new());
        }
        let view = &mut *view.borrow_mut();
        let stands = cx.stand();
        if view.mode != Mode::Masters {
            let list = view.columns(cx);
            let Some(held) = view.held_column(cx) else { return (None, Vec::new()) };
            assert_eq!(list[view.column_at(&list, cx).unwrap()], held, "{note}: what is marked");
            let there = held.weight.location.clone();
            assert!(same(&Weights::view_at(&held, cx).weight().unwrap().location, &there), "{note}: what is measured");
            assert_eq!(view.row_at(cx), held.row.unwrap_or(cx.view.weight), "{note}: the row");
            let seen = view.as_seen(cx);
            assert!(same(seen.place.unwrap_or(stands).values(), &there), "{note}: what D opens");
            return (held.layer().map(str::to_string), there);
        }
        let listing = view.read_lists(cx);
        let marked = view.marked(cx, &listing);
        let lies = marked.as_ref().map_or_else(|| stands.values().to_vec(), |row| listing.of(row).unwrap().weight.location.clone());
        let writes = match view.shown(cx, &listing) {
            Some((Thing::Master, Some(at))) => cx.seeing(&at, |cx| drawn(cx)),
            Some((Thing::Master, None)) => drawn(cx),
            Some((Thing::Style(i), _)) => Some(Pick::Style(i)),
            _ => None,
        };
        assert_eq!(writes, marked, "{note}: what Properties writes to");
        let opens = view.as_seen(cx).place.unwrap_or(stands);
        assert!(same(opens.values(), &lies), "{note}: D opens {opens:?}, and {marked:?} is marked");
        if let Some(Pick::Master(id)) = &marked {
            assert_eq!(opens.settled(&cx.view.doc.font).master(), Some(id.as_str()), "{note}: the master D opens");
        }
        // The list of the axes has no such row. The master the font starts from stays.
        if view.lists.tab != Tab::Axes {
            let goes = trash(view, cx);
            let stays = marked == Some(Pick::Master("m01".into())) && goes.is_none();
            assert!(goes == marked || stays, "{note}: Trash deletes {goes:?}, and {marked:?} is marked");
        }
        let name = marked.map(|row| match row {
            Pick::Master(id) => id,
            Pick::Style(i) => cx.view.doc.font.instances[i].name.clone(),
        });
        (name, lies)
    })
}

/// What is marked after a step. `ANY`: only that all agree.
const ANY: &str = "?";
const NONE: &str = "";

#[test]
fn what_is_marked_written_opened_and_deleted_is_one_thing_after_every_step() {
    use Step::*;
    // Both in a window whose sides are linked and in one where they are not.
    let both: &[&[(Step, &str)]] = &[
        // Others come and go before the picked one.
        &[(Style("Bold"), "Bold"), (Add, "Bold"), (Undo, "Bold"), (Redo, "Bold"), (Drop("Light"), "Bold"), (Undo, "Bold"), (Redo, "Bold")],
        &[(Style("Light"), "Light"), (Trash, NONE), (Style("Bold"), "Bold"), (Undo, "Bold"), (Redo, "Bold")],
        // It changes itself, alone and with all others.
        &[(Style("Medium"), "Medium"), (Move("Medium", 600.0), "Medium"), (Undo, "Medium"), (MoveAll, "Medium"), (Undo, "Medium")],
        &[(Style("Medium"), "Medium"), (Drag(1, 0), "Medium"), (Drag(2, 0), "Bold"), (Undo, "Bold"), (Drag(0, 2), "Medium")],
        // One that is gone is no pick when it is back: Bold is marked by where one stands.
        &[(Style("Bold"), "Bold"), (Trash, NONE), (Go(100.0, 18.0), "Light"), (Undo, "Light")],
        // Elsewhere and back.
        &[(Style("Medium"), "Medium"), (Go(900.0, 18.0), "Bold"), (Go(500.0, 18.0), "Medium"), (Go(300.0, 18.0), NONE)],
        &[(Picture("m06"), "m06"), (Go(900.0, 18.0), "m02"), (Go(100.0, 18.0), "m01"), (Go(500.0, 18.0), NONE), (Front(Tab::Styles), "Medium")],
        &[(Picture("m06"), "m06"), (Go(100.0, 18.0), "m01")],
        // A pick in one list takes the other one along.
        &[(Style("Bold"), "Bold"), (Front(Tab::Masters), "m02"), (Master("m01"), "m01"), (Front(Tab::Styles), "Light"), (Front(Tab::Axes), ANY)],
        // While another screen shows.
        &[(Picture("m06"), "m06"), (Hide, NONE), (Back, "m06")],
        &[(Picture("m06"), "m06"), (Hide, NONE), (Go(900.0, 18.0), NONE), (Go(100.0, 18.0), NONE), (Back, "m01")],
        &[(Style("Bold"), "Bold"), (Hide, NONE), (Add, NONE), (Drop("Light"), NONE), (Back, "Bold"), (Undo, "Bold")],
        &[(Style("Bold"), "Bold"), (Hide, NONE), (Drop("Bold"), NONE), (Go(100.0, 18.0), NONE), (Undo, NONE), (Back, "Light")],
        // While another list is in front.
        &[(Style("Bold"), "Bold"), (Front(Tab::Axes), ANY), (Add, ANY), (Front(Tab::Styles), "Bold")],
        // Another font with the same masters and styles.
        &[(Go(100.0, 18.0), "Light"), (Picture("m06"), "m06"), (OtherFont, "m01"), (Picture("m06"), "m06"), (FirstFont, ANY), (OtherFont, ANY)],
        // A master that goes and comes back.
        &[(Picture("m06"), "m06"), (DropMaster("m06"), ANY), (Undo, ANY), (Go(100.0, 18.0), "m01")],
        &[(Picture("m06"), "m06"), (DropMaster("m05"), "m06"), (Undo, "m06"), (DropMaster("m03"), "m06")],
        // The picked master itself is taken out: one stands between masters then, or at the last one that is left.
        &[(Master("m02"), "m02"), (Trash, NONE), (Undo, "m02"), (Redo, NONE), (Master("m01"), "m01")],
        &[(DropMaster("m04"), ANY), (DropMaster("m06"), ANY), (Master("m02"), "m02"), (Trash, "m01"), (Undo, ANY)],
        // The views of a glyph and of a word.
        &[
            (Mode(super::super::Mode::Letter), "m01"),
            (Column(900.0), "m02"),
            (Add, "m02"),
            (Go(900.0, 18.0), "m02"),
            (Go(100.0, 18.0), "m01"),
            (Column(900.0), "m02"),
            (Hide, NONE),
            (Go(500.0, 18.0), NONE),
            (Go(100.0, 18.0), NONE),
            (Back, "m01"),
        ],
        &[(Mode(super::super::Mode::Word), "m01"), (Column(900.0), "m02"), (Go(900.0, 18.0), "m02"), (Go(100.0, 18.0), "m01")],
        &[(Mode(super::super::Mode::Letter), "m01"), (Picture("m06"), "m06"), (Mode(super::super::Mode::Masters), ANY)],
        &[(Picture("m06"), "m06"), (Mode(super::super::Mode::Letter), "m06"), (Mode(super::super::Mode::Masters), "m06")],
    ];
    // Edit moves its line under a screen that is linked to it.
    let led: &[&[(Step, &str)]] = &[
        &[(Picture("m06"), "m06"), (Line(900.0, 18.0), "m02"), (Line(100.0, 18.0), "m01")],
        &[(Picture("m06"), "m06"), (Trash, "m01"), (Undo, "m01")],
        &[(Style("Medium"), "Medium"), (Line(900.0, 18.0), "Bold"), (Line(500.0, 18.0), "Medium"), (Line(300.0, 18.0), NONE)],
        &[(Mode(super::super::Mode::Letter), "m01"), (Column(900.0), "m02"), (Line(900.0, 18.0), "m02"), (Line(100.0, 18.0), "m01")],
        &[(Mode(super::super::Mode::Word), "m01"), (Column(900.0), "m02"), (Line(900.0, 18.0), "m02"), (Line(100.0, 18.0), "m01")],
        &[(Picture("m06"), "m06"), (Hide, NONE), (Line(900.0, 18.0), NONE), (Line(100.0, 18.0), NONE), (Back, "m01")],
    ];
    // A screen with a place of its own keeps it, and what was picked there.
    let own: &[&[(Step, &str)]] = &[
        &[(Picture("m06"), "m06"), (Line(900.0, 18.0), "m06"), (Line(500.0, 18.0), "m06")],
        // It went to the picture's place, where nothing is drawn then.
        &[(Picture("m06"), "m06"), (Trash, NONE), (Undo, "m06")],
    ];
    for (linked, tables) in [(true, [both, led]), (false, [both, own])] {
        for steps in tables.into_iter().flatten() {
            let (mut t, view) = window(linked);
            agreed(&mut t, &view, "at the beginning");
            let mut now = (None, Vec::new());
            for (nth, (step, marks)) in steps.iter().enumerate() {
                let note = format!("linked: {linked}, {steps:?}, step {nth}");
                assert!(act(&mut t, &view, *step), "{note}: there is nothing to press");
                now = agreed(&mut t, &view, &note);
                assert!(*marks == ANY || now.0.as_deref().unwrap_or_default() == *marks, "{note}: {:?} is marked", now.0);
            }
            // The key itself, once for each of them.
            t.app.places.as_mut().unwrap().on_second = true;
            key(&mut t, "D", json!({}));
            t.frames(3);
            let there = t.app.places.as_ref().unwrap().stand_of(false).unwrap();
            assert!(same(there.values(), &now.1), "linked: {linked}, {steps:?}: D opened {there:?}, not {now:?}");
        }
    }
}

/// Steps in an order nobody thought of. What is marked is always what was picked last or what lies where one stands.
#[test]
fn any_order_of_steps_leaves_one_thing_selected() {
    use Step::*;
    let steps = [
        Style("Light"),
        Style("Medium"),
        Style("Bold"),
        Master("m02"),
        Picture("m06"),
        Picture("m05"),
        Go(100.0, 18.0),
        Go(900.0, 18.0),
        Go(500.0, 18.0),
        Go(300.0, 40.0),
        Line(900.0, 18.0),
        Line(100.0, 18.0),
        Front(Tab::Masters),
        Front(Tab::Styles),
        Mode(super::super::Mode::Letter),
        Mode(super::super::Mode::Word),
        Mode(super::super::Mode::Masters),
        Column(900.0),
        Column(100.0),
        Hide,
        Back,
        Back,
        Add,
        Drop("Light"),
        Drop("Thin"),
        DropMaster("m02"),
        Trash,
        MoveAll,
        Undo,
        Undo,
        Undo,
        Redo,
        OtherFont,
        FirstFont,
    ];
    for linked in [true, false] {
        let (mut t, view) = window(linked);
        let mut dice = 7_u64;
        let (mut last, mut done) = (None, Vec::new());
        for _ in 0..120 {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let step = steps[(dice >> 33) as usize % steps.len()];
            if !act(&mut t, &view, step) {
                continue;
            }
            done.push(step);
            let note = format!("linked: {linked}, {done:?}");
            if let Style(name) | Master(name) | Picture(name) = step {
                last = Some(name.to_string());
            }
            let (name, lies) = agreed(&mut t, &view, &note);
            let (stands, lists) = (pass(&mut t, |cx| cx.stand()), view.borrow().mode == super::super::Mode::Masters);
            if lists && name.is_some() && !same(&lies, stands.values()) {
                assert_eq!(name, last, "{note}: marked, though one stands at {stands:?}");
            }
        }
    }
}
