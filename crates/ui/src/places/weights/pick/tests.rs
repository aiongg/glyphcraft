//! After every step what the window marks, what Properties writes to, what D opens and what Trash deletes are one thing. The
//! steps go the way the app goes: the screen stands in its slot of the window, so that each reading of the font reaches it.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::WordSet as _;
use egui::{Response, Ui};
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_model::{Font, Instance, Master, PerAxis};
use serde_json::{Value, json};

use super::super::lists::{Pick, Tab, Turn};
use super::super::{Mode, Show, Weights, WeightsWords};
use super::same_place;
use crate::app::Msg;
use crate::places::follow::{Made, Then};
use crate::places::frame::arrange::Beside;
use crate::places::properties::Thing;
use crate::places::shared::pan::{Move, Off};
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
    fn carry(&mut self, change: &FontChange) {
        self.0.borrow_mut().carry(change);
    }
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().open(at, cx);
    }
    fn view(&mut self, what: Move, cx: &mut PlaceCx<'_>) -> Result<(), Off> {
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
    fn follow(&mut self, then: Then, made: &Made, reply: &Value, cx: &mut PlaceCx<'_>) {
        self.0.borrow_mut().follow(then, made, reply, cx);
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
            font.instances =
                Arc::new(styles.map(|(name, at)| Instance { name: name.into(), location: PerAxis::as_read(vec![at, 18.0]), ..one.clone() }).to_vec());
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
    /// A style with this name comes before all others, at this weight; and one gets another name.
    AddStyle(&'static str, f64),
    NameStyle(&'static str, &'static str),
    /// Every style goes a unit further.
    MoveAll,
    /// A row of the styles is dragged, by its place in the list.
    Drag(usize, usize),
    /// The row of the axis with this tag is pressed.
    Axis(&'static str),
    /// An axis is added with the button under the list.
    AddAxis(&'static str),
    /// A row of the axes is dragged, by its place in the list.
    OrderAxes(usize, usize),
    /// From elsewhere: an axis goes, the last two change places, or one gets another name or tag.
    DropAxis(&'static str),
    SwapAxes,
    NameAxis(&'static str, &'static str),
    TagAxis(&'static str, &'static str),
    /// The last axis once more, on which nothing differs.
    TwinAxis,
    /// A master, m07, heavier than all others.
    NewMaster,
    Trash,
    Undo,
    /// Two steps at once, as a row of the panel History takes them back: the window never shows the font between them.
    UndoTwo,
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

fn add_style(t: &mut TestApp, name: &str, weight: f64) {
    let font = t.app.session.font().unwrap();
    let location = font.axes.at(at(font, weight, 18.0));
    styles(t, |styles| {
        let one = Instance { name: name.into(), location, ..styles.first().cloned().unwrap_or_default() };
        styles.insert(0, one);
    });
}

/// The place of the axis with this tag.
fn axis(font: &Font, tag: &str) -> Option<usize> {
    font.axes.iter().position(|axis| axis.tag == tag)
}

/// A place by its weight and its optical size, whatever axes the font has by now and in whatever order.
fn at(font: &Font, weight: f64, size: f64) -> Vec<f64> {
    let on = |tag: &str| match tag {
        "wght" => weight,
        "opsz" => size,
        "wdth" => 100.0,
        _ => 0.0,
    };
    font.axes.iter().map(|axis| on(&axis.tag)).collect()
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
        Step::Axis(tag) => axis(font, tag).is_some() && view.borrow().mode == Mode::Masters,
        // The button has no row for an axis the font has.
        Step::AddAxis(tag) => axis(font, tag).is_none() && view.borrow().mode == Mode::Masters,
        Step::OrderAxes(from, to) => {
            let view = view.borrow();
            from.max(to) < font.axes.len() && view.mode == Mode::Masters && view.lists.tab == Tab::Axes
        }
        Step::DropAxis(tag) | Step::NameAxis(tag, _) | Step::TagAxis(tag, _) => axis(font, tag).is_some(),
        Step::SwapAxes => font.axes.len() > 1,
        _ => true,
    };
    let on_list = matches!(step, Step::Style(_) | Step::Master(_) | Step::Axis(_) | Step::AddAxis(_) | Step::Drag(..) | Step::OrderAxes(..));
    let presses = on_list || matches!(step, Step::Picture(_) | Step::Column(_) | Step::Trash | Step::Front(_) | Step::Mode(_));
    let shows = t.app.places.as_ref().unwrap().second.as_ref().unwrap().place == "weights";
    if !there || (presses && !shows) {
        return false;
    }
    let run = |t: &mut TestApp, command: &str, params: Value| {
        t.call("engine.execute", json!({"command": command, "params": params}));
    };
    match step {
        Step::Style(name) => {
            let i = font.instances.iter().position(|style| style.name == name).unwrap();
            press(t, view, &Pick::Style(i));
        }
        Step::Master(id) => press(t, view, &Pick::Master(id.into())),
        Step::Picture(id) => pass(t, |cx| view.borrow_mut().select_master(id, cx)),
        Step::Column(at) => pass(t, |cx| {
            let mut view = view.borrow_mut();
            let along = axis(&cx.view.doc.font, "wght");
            let there = |column: &&super::super::columns::Column| along.is_some_and(|i| column.weight.location.get(i) == Some(&at));
            if let Some(column) = view.columns(cx).iter().find(there) {
                view.select_column(column, cx);
            }
        }),
        Step::Go(a, b) => {
            let to = Stand::new(at(font, a, b), None);
            let mut places = t.app.places.take().unwrap();
            places.move_to(&mut t.app, true, to);
            t.app.places = Some(places);
        }
        Step::Line(a, b) => {
            let to = Stand::new(at(font, a, b), None);
            let mut places = t.app.places.take().unwrap();
            places.move_to(&mut t.app, false, to);
            t.app.places = Some(places);
        }
        Step::Front(tab) => view.borrow_mut().lists.tab = tab,
        Step::Mode(mode) => view.borrow_mut().mode = mode,
        Step::Hide => go(t, json!({"place": "proof", "second": true})),
        Step::Back => go(t, json!({"place": "weights", "second": true})),
        Step::Add => add_style(t, "Thin", 300.0),
        Step::AddStyle(name, weight) => add_style(t, name, weight),
        Step::NameStyle(name, to) => styles(t, |styles| {
            for style in styles.iter_mut().filter(|style| style.name == name) {
                style.name = to.into();
            }
        }),
        Step::Drop(name) => styles(t, |styles| styles.retain(|style| style.name != name)),
        Step::DropMaster(id) => run(t, "font.master.remove", json!({"masters": [{"id": id}]})),
        Step::Move(name, at) => {
            let first = font.axes[0].id;
            styles(t, |styles| {
                for style in styles.iter_mut().filter(|style| style.name == name) {
                    style.location.set(first, at);
                }
            });
        }
        Step::MoveAll => {
            let first = font.axes[0].id;
            styles(t, |styles| {
                for style in styles.iter_mut() {
                    if let Some(at) = style.location.on(first).copied() {
                        style.location.set(first, at + 1.0);
                    }
                }
            });
        }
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
        Step::Axis(tag) => {
            let i = axis(font, tag).unwrap();
            press(t, view, &Pick::Axis(i));
        }
        Step::AddAxis(tag) => pass(t, |cx| {
            let mut view = view.borrow_mut();
            let listing = view.read_lists(cx);
            view.act(cx, tag, &listing, &WeightsWords::english());
        }),
        Step::OrderAxes(from, to) => pass(t, |cx| {
            let mut view = view.borrow_mut();
            let listing = view.read_lists(cx);
            view.turn(cx, Turn::Order(from, to), &listing);
        }),
        Step::DropAxis(tag) => run(t, "font.axes.remove", json!({"axis": tag})),
        Step::SwapAxes => {
            let mut order: Vec<usize> = (0..font.axes.len()).collect();
            order.rotate_left(font.axes.len() - 2);
            order[..2].reverse();
            order.rotate_right(font.axes.len() - 2);
            t.ok("engine.execute", json!({"command": "font.axes.reorder", "params": {"order": order}}));
        }
        Step::NameAxis(tag, name) => run(t, "font.axes.set", json!({"axis": tag, "name": name})),
        Step::TagAxis(tag, to) => run(t, "font.axes.set", json!({"axis": tag, "tag": to})),
        Step::TwinAxis => t
            .app
            .session
            .edit("twin", |font: &mut Font| {
                let one = font.axes.last().cloned().unwrap();
                font.axes.edit().push(one);
                let axis = font.axes.last().unwrap().id;
                Arc::make_mut(&mut font.masters).iter_mut().for_each(|master| master.location.set(axis, 0.0));
                Arc::make_mut(&mut font.instances).iter_mut().for_each(|style| style.location.set(axis, 0.0));
                Ok(())
            })
            .unwrap(),
        Step::NewMaster => {
            let location = font.axes.at(at(font, 1000.0, 18.0));
            t.app
                .session
                .edit("master", |font: &mut Font| {
                    let one = Master { id: "m07".into(), name: "Black".into(), location, ..font.master("m02").unwrap().clone() };
                    Arc::make_mut(&mut font.masters).push(one);
                    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
                    for name in names {
                        let mut g = font.glyph_mut(&name)?;
                        let Some(mut layer) = g.layer("m02").cloned() else { continue };
                        layer.id = "m07".into();
                        layer.master = "m07".into();
                        g.layers.push(layer);
                    }
                    Ok(())
                })
                .unwrap();
        }
        Step::Undo => run(t, "edit.undo", json!({})),
        Step::UndoTwo => run(t, "edit.undo", json!({"steps": 2})),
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
    // The styles and masters that lie away from where the font starts go before an axis does.
    let last = steps.as_array().unwrap().last().unwrap();
    let params = &last["params"];
    match last["command"].as_str().unwrap() {
        "font.master.remove" => Some(Pick::Master(params["masters"][0]["id"].as_str().unwrap().into())),
        "font.instance.remove" => Some(Pick::Style(params["instances"][0]["index"].as_u64().unwrap() as usize)),
        "font.axes.remove" => Some(Pick::Axis(params["axis"].as_u64().unwrap() as usize)),
        other => panic!("{other}"),
    }
}

fn drawn(cx: &PlaceCx<'_>) -> Option<Pick> {
    cx.view.weight().and_then(|weight| weight.drawn.clone()).map(Pick::Master)
}

/// What is selected, once everything that acts on it agreed: the id of a master or of a drawing, the name of a style or the tag
/// of an axis, and where it lies; an axis lies nowhere, so that is where one stands. `None` for the name where nothing is marked,
/// and while another screen shows.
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
        let lies = match &marked {
            None | Some(Pick::Axis(_)) => stands.values().to_vec(),
            Some(row) => listing.of(row).unwrap().weight.location.clone(),
        };
        let writes = match view.shown(cx, &listing) {
            Some((Thing::Master, Some(at))) => cx.seeing(&at, |cx| drawn(cx)),
            Some((Thing::Master, None)) => drawn(cx),
            Some((Thing::Style(i), _)) => Some(Pick::Style(i)),
            Some((Thing::Axis(i), _)) => Some(Pick::Axis(i)),
            _ => None,
        };
        assert_eq!(writes, marked, "{note}: what Properties writes to");
        let opens = view.as_seen(cx).place.unwrap_or(stands);
        assert!(same(opens.values(), &lies), "{note}: D opens {opens:?}, and {marked:?} is marked");
        if let Some(Pick::Master(id)) = &marked {
            assert_eq!(opens.settled(&cx.view.doc.font).master(), Some(id.as_str()), "{note}: the master D opens");
        }
        // The master the font starts from stays.
        let goes = trash(view, cx);
        let stays = marked == Some(Pick::Master("m01".into())) && goes.is_none();
        assert!(goes == marked || stays, "{note}: Trash deletes {goes:?}, and {marked:?} is marked");
        let name = marked.map(|row| match row {
            Pick::Master(id) => id,
            Pick::Style(i) => cx.view.doc.font.instances[i].name.clone(),
            Pick::Axis(i) => cx.view.doc.font.axes[i].tag.clone(),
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
        &[(Style("Medium"), "Medium"), (NameStyle("Medium", "Middle"), "Middle"), (Undo, "Medium"), (Redo, "Middle")],
        // Another one comes to its place in the list, as two steps are taken back at once: nothing is picked.
        &[
            (Add, "Light"),
            (Drop("Thin"), "Light"),
            (AddStyle("Semi", 600.0), "Light"),
            (Style("Semi"), "Semi"),
            (UndoTwo, NONE),
            (Go(300.0, 18.0), "Thin"),
        ],
        &[(AddAxis("slnt"), "slnt"), (DropAxis("slnt"), NONE), (AddAxis("wdth"), "wdth"), (UndoTwo, NONE), (Axis("slnt"), "slnt")],
        // One that is gone is no pick when it is back: Bold is marked by where one stands.
        &[(Style("Bold"), "Bold"), (Trash, NONE), (Go(100.0, 18.0), "Light"), (Undo, "Light")],
        // Elsewhere and back.
        &[(Style("Medium"), "Medium"), (Go(900.0, 18.0), "Bold"), (Go(500.0, 18.0), "Medium"), (Go(300.0, 18.0), NONE)],
        &[(Picture("m06"), "m06"), (Go(900.0, 18.0), "m02"), (Go(100.0, 18.0), "m01"), (Go(500.0, 18.0), NONE), (Front(Tab::Styles), "Medium")],
        &[(Picture("m06"), "m06"), (Go(100.0, 18.0), "m01")],
        // A pick in one list takes the other one along.
        &[(Style("Bold"), "Bold"), (Front(Tab::Masters), "m02"), (Master("m01"), "m01"), (Front(Tab::Styles), "Light"), (Front(Tab::Axes), NONE)],
        // While another screen shows.
        &[(Picture("m06"), "m06"), (Hide, NONE), (Back, "m06")],
        &[(Picture("m06"), "m06"), (Hide, NONE), (Go(900.0, 18.0), NONE), (Go(100.0, 18.0), NONE), (Back, "m01")],
        &[(Style("Bold"), "Bold"), (Hide, NONE), (Add, NONE), (Drop("Light"), NONE), (Back, "Bold"), (Undo, "Bold")],
        &[(Style("Bold"), "Bold"), (Hide, NONE), (Drop("Bold"), NONE), (Go(100.0, 18.0), NONE), (Undo, NONE), (Back, "Light")],
        // While another list is in front.
        &[(Style("Bold"), "Bold"), (Front(Tab::Axes), NONE), (Add, NONE), (Front(Tab::Styles), "Bold")],
        // Another font with the same masters and styles.
        &[(Go(100.0, 18.0), "Light"), (Picture("m06"), "m06"), (OtherFont, "m01"), (Picture("m06"), "m06"), (FirstFont, ANY), (OtherFont, ANY)],
        // A master that goes and comes back.
        &[(Picture("m06"), "m06"), (DropMaster("m06"), ANY), (Undo, ANY), (Go(100.0, 18.0), "m01")],
        &[(Picture("m06"), "m06"), (DropMaster("m05"), "m06"), (Undo, "m06"), (DropMaster("m03"), "m06")],
        // The picked master itself is taken out: one stands between masters then, or at the last one that is left.
        &[(Master("m02"), "m02"), (Trash, NONE), (Undo, "m02"), (Redo, NONE), (Master("m01"), "m01")],
        &[(DropMaster("m04"), ANY), (DropMaster("m06"), ANY), (Master("m02"), "m02"), (Trash, "m01"), (Undo, ANY)],
        // An axis: none is marked until one is picked, and then the button takes none out.
        &[(Front(Tab::Axes), NONE), (Trash, NONE), (SwapAxes, NONE), (Axis("opsz"), "opsz"), (Axis("wght"), "wght")],
        // It is dragged, or another one is, or both change places from elsewhere.
        &[(Axis("opsz"), "opsz"), (OrderAxes(1, 0), "opsz"), (Undo, "opsz"), (Redo, "opsz")],
        &[(Axis("wght"), "wght"), (OrderAxes(1, 0), "opsz"), (Undo, "opsz"), (Redo, "opsz")],
        &[(Axis("opsz"), "opsz"), (SwapAxes, "opsz"), (Undo, "opsz"), (Redo, "opsz")],
        &[(Axis("wght"), "wght"), (SwapAxes, "wght"), (Undo, "wght"), (Redo, "wght")],
        // One is added: it is picked, and gone for good with Undo.
        &[(Axis("opsz"), "opsz"), (AddAxis("wdth"), "wdth"), (Undo, NONE), (Redo, NONE), (Axis("wdth"), "wdth"), (SwapAxes, "wdth")],
        &[(Style("Bold"), "Bold"), (AddAxis("wdth"), "wdth"), (Undo, NONE), (Front(Tab::Styles), "Bold")],
        // It is taken out: its neighbour is not marked, so a second press takes nothing.
        &[(Axis("opsz"), "opsz"), (Trash, NONE), (Trash, NONE), (Undo, NONE), (Axis("opsz"), "opsz")],
        &[(Axis("wght"), "wght"), (Trash, NONE), (Trash, NONE), (Undo, NONE), (Axis("wght"), "wght")],
        &[(Axis("opsz"), "opsz"), (DropAxis("wght"), "opsz"), (Undo, "opsz"), (Redo, "opsz")],
        &[(Axis("opsz"), "opsz"), (DropAxis("opsz"), NONE), (Undo, NONE), (Redo, NONE)],
        // It changes itself, or masters and styles do.
        &[(Axis("opsz"), "opsz"), (NameAxis("opsz", "Design"), "opsz"), (SwapAxes, "opsz"), (Undo, "opsz"), (Undo, "opsz"), (Redo, "opsz")],
        &[(Axis("opsz"), "opsz"), (TagAxis("opsz", "SIZE"), "SIZE"), (Undo, "opsz"), (Redo, "SIZE")],
        &[(Axis("opsz"), "opsz"), (DropMaster("m06"), "opsz"), (Undo, "opsz"), (Add, "opsz"), (MoveAll, "opsz"), (Undo, "opsz")],
        // Elsewhere, behind another list, and while another screen shows.
        &[(Axis("opsz"), "opsz"), (Go(900.0, 18.0), "opsz"), (Go(100.0, 18.0), "opsz"), (Front(Tab::Styles), "Light"), (Front(Tab::Axes), "opsz")],
        &[(Axis("opsz"), "opsz"), (Front(Tab::Masters), "m01"), (SwapAxes, "m01"), (Front(Tab::Axes), "opsz"), (Undo, "opsz")],
        &[(Axis("opsz"), "opsz"), (Hide, NONE), (SwapAxes, NONE), (Back, "opsz"), (Undo, "opsz")],
        &[(Axis("opsz"), "opsz"), (Hide, NONE), (DropAxis("opsz"), NONE), (Undo, NONE), (Back, NONE)],
        // Another row, and another font with the same axes.
        &[(Axis("opsz"), "opsz"), (Master("m02"), "m02"), (Front(Tab::Axes), NONE)],
        &[(Axis("opsz"), "opsz"), (OtherFont, NONE), (Axis("wght"), "wght"), (FirstFont, NONE), (OtherFont, NONE)],
        // Of two that are equal it is the one that was pressed, wherever it goes.
        &[(TwinAxis, "Light"), (Axis("opsz"), "opsz"), (SwapAxes, "opsz"), (Undo, "opsz"), (Axis("wght"), "wght"), (SwapAxes, "wght")],
        // The other kinds, as the axes change under them.
        &[(Style("Bold"), "Bold"), (SwapAxes, "Bold"), (Undo, "Bold"), (Redo, "Bold")],
        &[(Style("Medium"), "Medium"), (SwapAxes, "Medium"), (Undo, "Medium"), (Redo, "Medium")],
        &[(Picture("m06"), "m06"), (SwapAxes, "m06"), (Undo, "m06"), (DropAxis("opsz"), "m06"), (Undo, "m06")],
        &[(Mode(super::super::Mode::Letter), "m01"), (Picture("m06"), "m06"), (SwapAxes, "m06"), (Undo, "m06"), (Redo, "m06")],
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
        // A drawing is gone with its master, though another one is drawn at the nearest place there still is, and that of the line
        // counts. So it is with a master that Undo takes away.
        &[(Mode(super::super::Mode::Letter), "m01"), (DropMaster("m05"), "m01"), (Picture("m06"), "m06"), (DropMaster("m06"), "m01"), (Undo, "m01")],
        &[(Mode(super::super::Mode::Letter), "m01"), (NewMaster, "m01"), (Picture("m07"), "m07"), (Undo, "m01"), (Redo, "m01")],
        &[(Mode(super::super::Mode::Word), "m01"), (NewMaster, "m01"), (Column(1000.0), "m07"), (Undo, "m01"), (Redo, "m01")],
    ];
    // A screen with a place of its own keeps it, and what was picked there.
    let own: &[&[(Step, &str)]] = &[
        &[(Picture("m06"), "m06"), (Line(900.0, 18.0), "m06"), (Line(500.0, 18.0), "m06")],
        // It went to the picture's place, where nothing is drawn then.
        &[(Picture("m06"), "m06"), (Trash, NONE), (Undo, "m06")],
        &[(Mode(super::super::Mode::Letter), "m01"), (NewMaster, "m01"), (Picture("m07"), "m07"), (Undo, ANY), (Go(100.0, 18.0), "m01")],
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
        Front(Tab::Axes),
        Axis("wght"),
        Axis("opsz"),
        AddAxis("wdth"),
        AddAxis("slnt"),
        UndoTwo,
        OrderAxes(1, 0),
        OrderAxes(0, 1),
        SwapAxes,
    ];
    for linked in [true, false] {
        let (mut t, view) = window(linked);
        let mut dice = 7_u64;
        let (mut last, mut done) = (None, Vec::new());
        for _ in 0..150 {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let step = steps[(dice >> 33) as usize % steps.len()];
            let dragged = match step {
                OrderAxes(from, _) => t.app.session.font().unwrap().axes.get(from).map(|axis| axis.tag.clone()),
                _ => None,
            };
            if !act(&mut t, &view, step) {
                continue;
            }
            done.push(step);
            let note = format!("linked: {linked}, {done:?}");
            if let Style(name) | Master(name) | Picture(name) | Axis(name) | AddAxis(name) = step {
                last = Some(name.to_string());
            }
            last = dragged.or(last);
            let (name, lies) = agreed(&mut t, &view, &note);
            let (stands, lists) = (pass(&mut t, |cx| cx.stand()), view.borrow().mode == super::super::Mode::Masters);
            let axes = view.borrow().lists.tab == Tab::Axes;
            if lists && name.is_some() && (axes || !same(&lies, stands.values())) {
                assert_eq!(name, last, "{note}: marked, though one stands at {stands:?}");
            }
        }
    }
}

/// The place of a drawing after a change of the masters or the axes, by itself: the nearest one the font still has is that of
/// another drawing.
#[test]
fn a_drawing_goes_along_with_its_place_and_is_gone_with_it() {
    fn without(font: &mut Font, gone: &[&str]) {
        Arc::make_mut(&mut font.masters).retain(|master| !gone.contains(&master.id.as_str()));
    }
    fn swap(font: &mut Font) {
        font.axes.edit().reverse();
    }
    fn one_axis(font: &mut Font) {
        without(font, &["m03", "m04", "m05", "m06"]);
        let gone = font.axes.edit().pop().unwrap().id;
        font.forget_axis(gone);
    }
    let at = |values: &[f64], master: Option<&str>| Stand::new(values.to_vec(), master.map(str::to_string));
    let (bold, medium) = (at(&[900.0, 18.0], Some("m02")), at(&[500.0, 18.0], None));
    type Change = fn(&mut Font);
    let cases: [(&str, Change, &Stand, Option<Stand>); 10] = [
        ("its master goes", |font| without(font, &["m02"]), &bold, None),
        ("another master goes", |font| without(font, &["m05"]), &bold, Some(bold.clone())),
        (
            "its master moves",
            |font| Arc::make_mut(&mut font.masters)[1].location.set(font.axes[0].id, 800.0),
            &bold,
            Some(at(&[800.0, 18.0], Some("m02"))),
        ),
        ("the axes change places", swap, &bold, Some(at(&[18.0, 900.0], Some("m02")))),
        ("the other axis goes", one_axis, &bold, Some(at(&[900.0], Some("m02")))),
        ("between masters, one of them goes", |font| without(font, &["m02"]), &medium, Some(medium.clone())),
        ("between masters, all on one side go", |font| without(font, &["m02", "m04", "m06"]), &medium, None),
        ("between masters, the axes change places", swap, &medium, Some(at(&[18.0, 500.0], None))),
        ("between masters, the other axis goes", one_axis, &medium, Some(at(&[500.0], None))),
        ("between masters, the axis it is away from home on goes", one_axis, &at(&[500.0, 40.0], None), None),
    ];
    let session = optical();
    let before = session.font().unwrap();
    for (what, change, place, there) in cases {
        let mut now = before.clone();
        change(&mut now);
        assert_eq!(same_place(place, before, &now), there, "{what}");
    }
}
