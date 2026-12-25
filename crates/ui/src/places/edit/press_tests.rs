//! A press on the canvas while a field has the keyboard: what was typed goes to the thing it was typed for.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use egui::{Event, Modifiers, PointerButton, Pos2, pos2, vec2};
use glyphcraft_spacing::kerning::{Direction, KernIndex};
use serde_json::{Value, json};

use super::texts::RECORD;
use crate::places::frame::work::whole;
use crate::places::testing::{choose, chord, drag, element, font, found, go, key, masters, numbers, rect, sides, steps};
use crate::testing::TestApp;
use crate::testing::native::NativeApp;

/// Edit over the test font with `texts`, at `at`, in a window high enough for the whole of Properties.
fn opened(texts: Value, at: Value) -> TestApp {
    let mut s = font();
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": texts}})).unwrap();
    let mut t = TestApp::window(crate::Options { new_window: true, ..crate::Options::default() });
    t.app.session = s;
    t.frames(2);
    t.frames.screen(vec2(1440.0, 1400.0));
    go(&mut t, at);
    t.frames(4);
    t
}

/// The fields for a number called `name`, the highest first: those of the panels at the right, or those on the canvas. The
/// options bar over it has some of the same names.
fn fields(t: &mut TestApp, name: &str, at_right: bool) -> Vec<Value> {
    let paper = f64::from(rect(t, "Paper").top());
    let all = t.ok("ui.elements", json!({"prefix": name}));
    let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap_or(f64::NAN);
    // The one that is open for typing is a text field.
    let number = |e: &Value| e["role"] == "spinButton" || e["role"] == "textInput";
    let fits = |e: &&Value| e["label"] == name && number(e) && side(e, 1) >= paper && (side(e, 0) > 1100.0) == at_right;
    let mut fields: Vec<Value> = all["elements"].as_array().unwrap().iter().filter(fits).cloned().collect();
    fields.sort_by(|a, b| side(a, 1).total_cmp(&side(b, 1)));
    assert!(!fields.is_empty(), "no `{name}` in {all}");
    fields
}

fn center(e: &Value) -> Pos2 {
    let side = |i: usize| e["rect"][i].as_f64().unwrap() as f32;
    pos2((side(0) + side(2)) / 2.0, (side(1) + side(3)) / 2.0)
}

fn in_properties(t: &mut TestApp, name: &str) -> String {
    fields(t, name, true)[0]["id"].as_str().unwrap().to_string()
}

fn space() -> TestApp {
    opened(json!([{"text": "no", "size": 200}]), json!({"place": "edit", "tool": "space", "glyph": "n", "side": "left"}))
}

fn lefts(t: &TestApp) -> [f64; 2] {
    ["n", "o"].map(|glyph| sides(t, glyph, 0).0)
}

/// Beside the left side of the o, which stands after the held n.
fn at_o(t: &mut TestApp) -> Pos2 {
    let (left, right) = (rect(t, "Left of n"), rect(t, "Right of n"));
    pos2(right.right() + 0.15 * (right.right() - left.left()), left.top() - 40.0)
}

/// n and o kerned by -30 and o and n by 20, at the first pair.
fn kern() -> TestApp {
    let mut t = opened(json!([{"text": "nonoh", "size": 200}]), json!({"place": "edit", "tool": "kern", "pair": ["n", "o"]}));
    for (left, right, value) in [("n", "o", -30), ("o", "n", 20)] {
        t.ok("engine.execute", json!({"command": "kerning.setPair", "params": {"left": left, "right": right, "value": value}}));
        t.frames(3);
    }
    t
}

fn kerns(t: &TestApp) -> [f64; 2] {
    let light = masters(&t.app.session)[0].clone();
    let index = KernIndex::new(t.app.session.font().unwrap());
    [("n", "o"), ("o", "n")].map(|(a, b)| index.lookup(Direction::Ltr, &light, a, b).unwrap().map_or(0.0, |found| found.value))
}

/// The value at the gap after the held one.
fn at_next_gap(t: &mut TestApp) -> Pos2 {
    let held = rect(t, "\u{2212}30 at the gap");
    let texts = t.frames.texts();
    let here = texts.iter().filter(|run| run.text == "+20" && held.y_range().contains(run.rect.center().y));
    here.map(|run| run.rect.center()).min_by(|a, b| a.x.total_cmp(&b.x)).unwrap()
}

fn lines() -> TestApp {
    opened(json!([{"text": "no", "size": 100}, {"text": "ho", "size": 80}]), json!({"place": "edit", "tool": "text", "glyph": "n"}))
}

fn text_sizes(t: &TestApp) -> [f64; 2] {
    let state = whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    [0, 1].map(|line| state["texts"]["texts"][line]["size"].as_f64().unwrap())
}

/// On the letters of the second line, under its label.
fn at_second_line(t: &mut TestApp) -> Pos2 {
    let label = center(&fields(t, "Size", false)[1]);
    pos2(label.x, label.y + 50.0)
}

/// Whether Properties shows the second line, by its size.
fn holds_second_line(t: &mut TestApp) -> bool {
    fields(t, "Size", true)[0]["value"].to_string().contains("80")
}

/// Goes into the field `id` and types, without Enter.
fn type_only(t: &mut TestApp, id: &str, text: &str) {
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
    t.ok("ui.text", json!({"text": text}));
}

/// Something typed for one thing and a press on another one.
struct Case {
    name: &'static str,
    open: fn() -> TestApp,
    /// The field of the first thing, which is held.
    field: fn(&mut TestApp) -> String,
    typed: &'static str,
    /// Where the other thing stands.
    other: fn(&mut TestApp) -> Pos2,
    /// What the field shows, of both.
    values: fn(&TestApp) -> [f64; 2],
    /// What the first one has then.
    then: f64,
    /// Whether the other one is held.
    held: fn(&mut TestApp) -> bool,
    /// Undo steps of the font.
    steps: usize,
}

const CASES: [Case; 6] = [
    Case {
        name: "a side in Properties",
        open: space,
        field: |t| in_properties(t, "Left sidebearing"),
        typed: "70",
        other: at_o,
        values: lefts,
        then: 70.0,
        held: |t| found(t, "Left of o").is_some(),
        steps: 1,
    },
    Case {
        name: "a formula for a side in Properties",
        open: space,
        field: |t| in_properties(t, "Left sidebearing"),
        typed: "= H + 10",
        other: at_o,
        values: lefts,
        then: 90.0,
        held: |t| found(t, "Left of o").is_some(),
        steps: 1,
    },
    Case {
        name: "a number under a letter",
        open: space,
        field: |t| element(t, "Left of n"),
        typed: "70",
        other: at_o,
        values: lefts,
        then: 70.0,
        held: |t| found(t, "Left of o").is_some(),
        steps: 1,
    },
    Case {
        name: "a pair in Properties",
        open: kern,
        field: |t| in_properties(t, "Kerning"),
        typed: "50",
        other: at_next_gap,
        values: kerns,
        then: 50.0,
        held: |t| found(t, "+20 at the gap").is_some(),
        steps: 1,
    },
    Case {
        name: "the value at a gap",
        open: kern,
        field: |t| element(t, "\u{2212}30 at the gap"),
        typed: "50",
        other: at_next_gap,
        values: kerns,
        then: 50.0,
        held: |t| found(t, "+20 at the gap").is_some(),
        steps: 1,
    },
    Case {
        name: "a line in Properties",
        open: lines,
        field: |t| in_properties(t, "Size"),
        // The second line moves only a little, so that the pointer stays on it.
        typed: "104",
        other: at_second_line,
        values: text_sizes,
        then: 104.0,
        held: holds_second_line,
        // The texts have steps of their own.
        steps: 0,
    },
];

/// The thing typed for has the value, the one pressed is as it was and held, and one undo takes it back.
#[test]
fn a_press_enters_what_was_typed_for_the_thing_held_before() {
    for case in CASES {
        let name = case.name;
        let mut t = (case.open)();
        let (before, done, at) = ((case.values)(&t), steps(&t), (case.other)(&mut t));
        let field = (case.field)(&mut t);
        type_only(&mut t, &field, case.typed);
        assert_eq!((case.values)(&t), before, "{name}: nothing is entered yet");
        drag(&mut t, PointerButton::Primary, at, at);
        assert_eq!((case.values)(&t), [case.then, before[1]], "{name}");
        assert!((case.held)(&mut t), "{name}: the press holds the other one");
        assert_eq!(steps(&t), done + case.steps, "{name}");
        chord(&mut t, "z");
        t.frames(3);
        assert_eq!(((case.values)(&t), steps(&t)), (before, done), "{name}: one step");
    }
}

/// The press that ends the typing goes on as a drag of the side it took.
#[test]
fn a_drag_right_after_typing_moves_the_side_it_begins_at() {
    let mut t = space();
    let (done, at, before) = (steps(&t), at_o(&mut t), lefts(&t));
    let field = in_properties(&mut t, "Left sidebearing");
    type_only(&mut t, &field, "70");
    drag(&mut t, PointerButton::Primary, at, pos2(at.x + 40.0, at.y));
    let after = lefts(&t);
    assert!(after[0] == 70.0 && after[1] > before[1], "{before:?} {after:?}");
    assert_eq!(steps(&t), done + 2);
}

/// A tap, whose press and release the system gives at once, holds what it is on.
#[test]
fn a_tap_after_typing_holds_the_other_letter() {
    let mut t = space();
    let (at, before) = (at_o(&mut t), lefts(&t));
    let field = in_properties(&mut t, "Left sidebearing");
    type_only(&mut t, &field, "70");
    let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    t.frame_with(vec![Event::PointerMoved(at)]);
    t.frame_with(vec![button(true), button(false)]);
    t.frames(3);
    assert_eq!(lefts(&t), [70.0, before[1]]);
    assert!(found(&mut t, "Left of o").is_some());
}

/// A press on a field over another line brings that line into use, after what was typed for the first one is entered.
#[test]
fn a_press_on_the_field_of_another_line_leaves_its_number() {
    let mut t = lines();
    let at = center(&fields(&mut t, "Size", false)[1]);
    let field = in_properties(&mut t, "Size");
    type_only(&mut t, &field, "120");
    drag(&mut t, PointerButton::Primary, at, at);
    assert_eq!(text_sizes(&t), [120.0, 80.0]);
}

/// The same with the number typed over one line and the press on a field over the other, below it and above it.
#[test]
fn a_number_typed_over_a_line_is_entered_by_a_press_over_another() {
    for (from, to, sizes) in [(0, 1, [120.0, 80.0]), (1, 0, [100.0, 120.0])] {
        let mut t = lines();
        let over = fields(&mut t, "Size", false);
        let field = over[from]["id"].as_str().unwrap().to_string();
        type_only(&mut t, &field, "120");
        drag(&mut t, PointerButton::Primary, center(&over[to]), center(&over[to]));
        assert_eq!(text_sizes(&t), sizes, "from {from} to {to}");
    }
}

/// How one leaves a field. The presses are on another row.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// The system gives down and up at once, as from a trackpad. The framework hands the release to the next frame.
    Tap,
    /// Down in one frame, up in a later one.
    Press,
    DoubleTap,
    RightClick,
    Tab,
    Enter,
    Escape,
}

impl Way {
    const ALL: [Way; 7] = [Way::Tap, Way::Press, Way::DoubleTap, Way::RightClick, Way::Tab, Way::Enter, Way::Escape];

    /// Leaves the field, by a row at `at`.
    fn go(self, t: &mut TestApp, at: Pos2) {
        let button = |button, pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        let main = |pressed| button(PointerButton::Primary, pressed);
        let passes = match self {
            Way::Tap => vec![vec![main(true), main(false)]],
            Way::Press => vec![vec![main(true)], vec![main(false)]],
            Way::DoubleTap => vec![vec![main(true), main(false), main(true), main(false)]],
            Way::RightClick => vec![vec![button(PointerButton::Secondary, true), button(PointerButton::Secondary, false)]],
            Way::Tab => return key(t, "Tab", json!({})),
            Way::Enter => return key(t, "Return", json!({})),
            Way::Escape => return key(t, "Escape", json!({})),
        };
        t.frame_with(vec![Event::PointerMoved(at)]);
        for events in passes {
            t.frame_with(events);
        }
        t.frames(6);
    }

    /// Whether it holds the thing of the row. A double tap may lead on from there.
    fn holds(self) -> bool {
        matches!(self, Way::Tap | Way::Press | Way::RightClick)
    }
}

/// A field of the first of two things, and the row of the other one.
struct Field {
    name: &'static str,
    open: fn() -> TestApp,
    field: fn(&mut TestApp) -> String,
    typed: &'static str,
    row: fn(&mut TestApp) -> Pos2,
    /// What the field shows, of both.
    values: fn(&TestApp) -> [Value; 2],
    /// What the first one has once it is entered; `None`: it cannot be entered.
    then: Option<Value>,
    /// The name of the thing that is held.
    held: fn(&mut TestApp) -> String,
}

/// n and o and o and n, both kerned by -30: a field that goes over from one to the other shows the same number, and so
/// keeps what is typed in it.
fn kerned_alike() -> TestApp {
    let mut t = kern();
    t.ok("engine.execute", json!({"command": "kerning.setPair", "params": {"left": "o", "right": "n", "value": -30}}));
    t.frames(3);
    choose(&mut t, "Which pairs", "All pairs");
    t
}

fn both_kerns(t: &TestApp) -> [Value; 2] {
    kerns(t).map(Value::from)
}

fn glyphs() -> TestApp {
    opened(json!([{"text": "no", "size": 100}]), json!({"place": "glyphs", "glyph": "n"}))
}

/// The names of the glyphs of n and o.
fn glyph_names(t: &TestApp) -> [Value; 2] {
    let font = t.app.session.font().unwrap();
    [0x6e, 0x6f].map(|code| font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&code)).map_or(Value::Null, |glyph| json!(glyph.name.as_str())))
}

/// The element with this role and exactly this name.
fn called(t: &mut TestApp, role: &str, name: &str) -> Value {
    let all = t.ok("ui.elements", json!({"role": role, "prefix": name}));
    let found = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == name && e["rect"].is_array());
    found.unwrap_or_else(|| panic!("no {role} `{name}` in {all}")).clone()
}

fn id(e: &Value) -> String {
    e["id"].as_str().unwrap().to_string()
}

fn value(t: &mut TestApp, name: &str) -> String {
    called(t, "textInput", name)["value"].as_str().unwrap_or_default().to_string()
}

/// Whatever way one leaves a field, what was typed is entered for the thing it was typed for, or given up: never for the row
/// one goes to.
#[test]
fn what_is_typed_is_never_entered_for_the_row_one_goes_to() {
    let pair = |name, field: fn(&mut TestApp) -> String, typed, then: Option<f64>| Field {
        name,
        open: kerned_alike,
        field,
        typed,
        row: |t| rect(t, "on ").left_center() + vec2(24.0, 0.0),
        values: both_kerns,
        then: then.map(Value::from),
        held: |t| value(t, "Pair"),
    };
    let table = [
        pair("a pair in Properties", |t| in_properties(t, "Kerning"), "50", Some(50.0)),
        pair("a pair in the options bar", |t| numbers(t, "Kerning").remove(0), "50", Some(50.0)),
        pair("the value at a gap", |t| element(t, "\u{2212}30 at the gap"), "50", Some(50.0)),
        pair("no number", |t| in_properties(t, "Kerning"), "?", None),
        Field {
            name: "the name of a glyph",
            open: glyphs,
            field: |t| id(&called(t, "textInput", "Name")),
            typed: "en",
            row: |t| center(&called(t, "button", "o")),
            values: glyph_names,
            then: Some(json!("en")),
            held: |t| value(t, "Name"),
        },
    ];
    for case in table {
        for way in Way::ALL {
            let what = format!("{}, {way:?}", case.name);
            let mut t = (case.open)();
            let (before, done, held, row) = ((case.values)(&t), steps(&t), (case.held)(&mut t), (case.row)(&mut t));
            let field = (case.field)(&mut t);
            type_only(&mut t, &field, case.typed);
            assert_eq!((case.values)(&t), before, "{what}: nothing is entered yet");
            way.go(&mut t, row);
            let entered = case.then.clone().filter(|_| way != Way::Escape);
            let [first, other] = before.clone();
            assert_eq!((case.values)(&t), [entered.clone().unwrap_or(first), other], "{what}");
            assert_eq!(steps(&t), done + usize::from(entered.is_some()), "{what}");
            if way.holds() {
                let now = (case.held)(&mut t);
                assert!(now != held && now != case.typed, "{what}: `{now}` is held");
            }
            if entered.is_some() {
                t.app.session.execute("edit.undo", &json!({})).unwrap();
                t.frames(3);
                assert_eq!((case.values)(&t), before, "{what}: one step");
            }
        }
    }
}

/// A row may stand in a panel in a window of its own. What was typed in the main window is entered as the keyboard goes there,
/// before a row is chosen, also by way of another app. The other app alone ends nothing.
#[test]
fn what_is_typed_is_entered_as_one_goes_to_another_window() {
    let kern = |t: &NativeApp| {
        let light = masters(&t.app.session)[0].clone();
        KernIndex::new(t.app.session.font().unwrap()).lookup(Direction::Ltr, &light, "n", "o").unwrap().map(|found| found.value)
    };
    for by_another_app in [false, true] {
        let mut t = NativeApp::places();
        t.app.session = font();
        t.frames(3);
        t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit", "tool": "kern", "pair": ["n", "o"]}}));
        t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.tables"}}));
        t.frames(4);
        let window = t.windows()[0];
        let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": "Kerning"}));
        let field = all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Kerning" && e["visible"] == true);
        let field = field.unwrap_or_else(|| panic!("no field in {all}"))["id"].clone();
        t.ok("ui.click", json!({"element": field}));
        t.frames(4);
        t.focus(egui::ViewportId::ROOT);
        t.ok("ui.text", json!({"text": "-40"}));
        assert_eq!(kern(&t), None, "nothing is entered yet");
        if by_another_app {
            t.leave();
            assert_eq!(kern(&t), None, "another app ends nothing");
        }
        t.focus(window);
        t.frames(2);
        assert_eq!(kern(&t), Some(-40.0), "by another app: {by_another_app}");
    }
}

/// The framework gives a release to the frame after its press, for every button and in every window, also when the system
/// gives both at once. So the field has entered its text before a list hears of a click.
#[test]
fn a_release_comes_a_frame_after_its_press() {
    for button in [PointerButton::Primary, PointerButton::Secondary] {
        let at = pos2(40.0, 60.0);
        let tap = || {
            let part = |pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
            vec![Event::PointerMoved(at), part(true), part(false)]
        };
        let mut t = space();
        t.frame_with(tap());
        assert!(t.frames.ctx.input(|i| i.pointer.button_down(button)), "{button:?} is still down");
        t.frame();
        assert!(!t.frames.ctx.input(|i| i.pointer.any_down()), "{button:?} came up");

        let mut t = NativeApp::places();
        t.ok("engine.execute", json!({"command": "places.go", "params": {"place": "edit"}}));
        t.ok("engine.execute", json!({"command": "window.togglePanel", "params": {"panel": "edit.tables"}}));
        t.frames(4);
        let window = t.windows()[0];
        for window in [window, egui::ViewportId::ROOT] {
            t.focus(window);
            t.window_frame(window, tap());
            assert!(t.ctx.input_for(window, |i| i.pointer.button_down(button)), "{button:?} is still down in {window:?}");
            t.frames(1);
            assert!(!t.ctx.input_for(window, |i| i.pointer.any_down()), "{button:?} came up in {window:?}");
        }
    }
}

/// The menu bar at the top of the Mac's screen, with what is chosen in it.
#[derive(Clone, Default)]
struct MenuBar(std::rc::Rc<std::cell::RefCell<Vec<craft::menu::Event>>>);

impl craft::menu::Backend for MenuBar {
    fn sync(&mut self, _: &craft::menu::MenuBar) {}
    fn drain(&mut self) -> Vec<craft::menu::Event> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
    fn update_while_open(&self) -> bool {
        true
    }
    fn attach(&mut self, _: craft::menu::Dispatch) {}
}

/// How a command is given.
#[derive(Clone, Copy, Debug)]
enum Give {
    /// Chosen in the Mac's menu bar, with the pointer or a key: the window sees neither a press nor the key.
    Menu(&'static str),
    /// A shortcut the window gets.
    Shortcut(&'static str),
}

/// Before a command runs, what is typed is entered for the thing it was typed for, and the command runs once, with that in the
/// font. A command about the text itself leaves it open.
#[test]
fn a_command_runs_after_what_is_typed_is_entered() {
    let left = |t: &TestApp, name: &str| sides(t, name, 0).0;
    let names = |t: &TestApp| -> Vec<String> { t.app.session.font().unwrap().glyphs.iter().map(|glyph| glyph.name.clone()).collect() };
    // The field of o, what is typed, and whether a glyph shows it.
    type Shows<'a> = &'a dyn Fn(&TestApp, &str) -> bool;
    let table: [(&str, &str, Shows<'_>); 3] = [
        ("Left sidebearing", "70", &|t, name| left(t, name) == 70.0),
        ("Left sidebearing", "?", &|_, _| false),
        ("Name", "en", &|_, name| name.starts_with("en")),
    ];
    // The command, how many glyphs it adds, and whether it is about the text.
    let commands = [
        (Give::Menu("glyph.duplicateGlyph"), 1, false),
        (Give::Shortcut("d"), 1, false),
        (Give::Shortcut("2"), 0, false),
        (Give::Menu("edit.copy"), 0, true),
    ];
    for (field, typed, shows) in table {
        for (give, adds, about_text) in commands {
            let what = format!("{field} {typed}, {give:?}");
            let mut t = opened(json!([{"text": "no", "size": 100}]), json!({"place": "glyphs", "glyph": "o"}));
            let bar = MenuBar::default();
            t.app.native_menu = Some(craft::menu::NativeMenu::new(Box::new(bar.clone())));
            t.frames(2);
            let count = |t: &TestApp| names(t).iter().filter(|name| shows(t, name)).count();
            let (all, bold) = (names(&t).len(), sides(&t, "o", 1).0);
            let id = if field == "Name" { id(&called(&mut t, "textInput", field)) } else { in_properties(&mut t, field) };
            type_only(&mut t, &id, typed);
            assert_eq!(count(&t), 0, "{what}: nothing is entered yet");
            match give {
                Give::Menu(id) => bar.0.borrow_mut().push(craft::menu::Event::Click(craft::menu::CommandRef::new(id))),
                Give::Shortcut(name) => chord(&mut t, name),
            }
            t.frames(5);
            let enters = usize::from(typed != "?");
            assert_eq!(names(&t).len(), all + adds, "{what}: it runs once");
            if about_text {
                assert_eq!(count(&t), 0, "{what}: the text stays open");
                key(&mut t, "Return", json!({}));
                assert_eq!(count(&t), enters, "{what}: and is entered later");
            } else {
                // A copy is made of the glyph with what was typed.
                assert_eq!(count(&t), enters * (1 + adds), "{what}");
            }
            if field != "Name" {
                assert_eq!(sides(&t, "o", 1).0, bold, "{what}: the other master is as it was");
            }
        }
    }
}

/// Closing a font and quitting ask about what is typed and not entered yet: the font has no other change. egui's text field
/// takes Ctrl+W for a word to take out, so the field must still hold the number as it is entered.
#[test]
fn close_asks_about_what_is_typed() {
    // Light is drawn, and Medium is between Light and Bold: there both drawings move.
    for (weight, lefts) in [(0, [70.0, 40.0]), (1, [70.0, 70.0])] {
        for place in ["glyphs", "edit"] {
            for name in ["w", "q"] {
                let what = format!("{place}, weight {weight}, Cmd {name}");
                let at = json!({"place": place, "glyph": "o", "weight": weight});
                let mut t = opened(json!([{"text": "no", "size": 100}]), at.clone());
                let mut clean = glyphcraft_engine::Session::new();
                clean.add_document(t.app.session.font().unwrap().clone(), None).unwrap();
                t.app.session = clean;
                t.frames(3);
                go(&mut t, at);
                let field = in_properties(&mut t, "Left sidebearing");
                type_only(&mut t, &field, "70");
                assert!(!t.app.session.active().unwrap().modified(), "{what}: nothing is entered yet");
                chord(&mut t, name);
                t.frames(3);
                assert!(t.app.closing.is_open(), "{what}: the window asks");
                assert_eq!([0, 1].map(|master| sides(&t, "o", master).0), lefts, "{what}");
            }
        }
    }
}
