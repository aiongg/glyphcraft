//! What the canvas promises its tools, without a window.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use craft::behavior::CanvasView;
use craft::behavior::kurbo::Point;
use egui::{Event, Key, Modifiers, Rect, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_engine::model::{Font, Shape};
use glyphcraft_textlayout::Item;
use glyphcraft_window::edit::EditAct;
use glyphcraft_window::shared::Shared;
use serde_json::{Value, json};

use super::eye::Eye;
use super::outline::clear_of;
use super::texts::{Ids, Look, Offer, Own, RECORD, Stack, Text, With, follow, followed, joined, read_texts, reader};
use crate::places::shared::doc::Doc;
use crate::places::shared::scripts::is_drawn;
use crate::places::shared::stand::Stand;
use crate::places::testing::{
    chord, drag, drag_with_space, enter, font, found, go, kept, key, masters, numbers, pinch, press, rect, show, sides, steps, swipe, type_into,
    window,
};
use crate::places::tokens::LIGHT;
use crate::testing::TestApp;

fn items(text: &str) -> Vec<Item> {
    text.chars().map(|c| if c == '\n' { Item::LineBreak } else { Item::Missing(c) }).collect()
}

/// What the texts of a canvas are changed with where no window has them.
struct Maker {
    font: Font,
    ids: Ids,
    /// The number of the font's newest undo step.
    font_step: u64,
}

impl Maker {
    fn new(font: &Font) -> Maker {
        Maker { font: font.clone(), ids: Ids::default(), font_step: 0 }
    }

    fn with(&mut self) -> With<'_> {
        With { ids: &mut self.ids, font: &self.font, font_step: self.font_step }
    }
}

/// The texts that `value` holds, as a canvas has them that read them from the font of `doc`. `given`: they are words nobody asked for.
fn read_by(value: &Value, doc: &Doc, given: bool) -> Stack {
    Stack::opened(&mut Maker::new(&doc.font).with(), &read_texts(value, &reader(doc)), Some(value), given)
}

fn words(stack: &Stack) -> Vec<String> {
    stack.mine().iter().map(|text| words_of(text)).collect()
}

fn words_of(text: &Text) -> String {
    super::texts::spell(text.items.items())
}

/// The open letter stands on a whole pixel, and a pan slower than half a pixel a pass still moves it.
#[test]
fn a_slow_pan_moves_a_letter_that_stands_on_whole_pixels() {
    for pixels in [1.0, 1.5, 2.0] {
        let mut view = CanvasView::new(Rect::from_min_size(pos2(3.0, 7.0), vec2(801.0, 603.0)), Point::new(11.0, 100.3), 0.37);
        let base = |view: &CanvasView| f64::from(view.rect.center().y) + (800.0 - view.center.y) * view.zoom;
        let start = base(&view);
        for _ in 0..20 {
            let off = Eye::to_pixels(&mut view, 800.0, pixels);
            let at = base(&view) * f64::from(pixels);
            assert!((at - at.round()).abs() < 1e-6, "{at}");
            view.center.y += off - 0.2 / view.zoom;
        }
        assert!((base(&view) - start - 4.0).abs() < 1e-6, "{pixels}");
    }
}

/// Undo goes back through the texts and the font in the order things happened.
#[test]
fn a_step_of_the_texts_keeps_its_place_among_those_of_the_font() {
    let (mut stack, mut by) = (Stack::default(), Maker::new(&Doc::none().font));
    by.font_step = 3;
    let id = stack.add(&mut by.with(), &Text::new(items("a"), Stand::default(), 100.0), None).unwrap();
    for (len, c) in [(1, "b"), (2, "c")] {
        assert!(stack.write(&mut by.with(), id, len..len, items(c)));
    }
    stack.look(&mut by.with(), id, &Look::Size(50.0, 1.0));
    by.font_step = 4;
    assert!(!stack.undo(&mut by.with()), "the font was changed after the typing");
    by.font_step = 3;
    assert!(stack.undo(&mut by.with()));
    assert_eq!((words(&stack), stack.mine()[0].size), (vec!["a".to_string()], 50.0), "typing is one step, the size none");
    assert!(stack.undo(&mut by.with()) && !stack.undo(&mut by.with()));
    assert_eq!(words(&stack), [""], "there is always a line to write in");
    by.font_step = 2;
    assert!(!stack.redo(&mut by.with()));
    by.font_step = 3;
    assert!(stack.redo(&mut by.with()) && stack.redo(&mut by.with()));
    assert_eq!(words(&stack), ["abc"]);
}

#[test]
fn what_a_line_has_of_its_own_stays_with_it() {
    let bold = Stand::new(Vec::new(), Some("bold".into()));
    let mut text = Text::new(items("one\ntwo\nthree"), Stand::default(), 100.0).with_own([Own::default(), Own::new(Some(bold.clone()), None)]);
    let own = |text: &Text| text.places().enumerate().filter(|(_, at)| **at == bold).map(|(row, _)| row).collect::<Vec<_>>();
    assert!(text.replace(0..0, items("x\n")));
    assert_eq!(own(&text), [2]);
    assert!(text.replace(8..8, items("\n")));
    assert_eq!(own(&text), [2, 3], "a line broken in two");
    assert!(text.replace(0..6, Vec::new()));
    assert_eq!(own(&text), [1], "a joined line looks as the one it joined");
}

#[test]
fn a_zoom_keeps_the_point_under_the_pointer() {
    let mut eye = Eye { paper: Rect::from_min_size(pos2(40.0, 60.0), vec2(800.0, 600.0)), at: Point::new(-20.0, 10.0), zoom: 1.0 };
    let at = pos2(300.0, 200.0);
    let before = eye.to_canvas(at);
    eye.grow(3.0, at);
    let after = eye.to_canvas(at);
    assert!((before - after).hypot() < 1e-6 && eye.to_screen(after).distance(at) < 1e-3);
}

/// Edit over the test font, at n.
fn edit() -> TestApp {
    edit_of(font())
}

/// Edit over a font that has the letters of [`font`], at n, with the view the texts begin with.
fn edit_of(session: Session) -> TestApp {
    opened(session, json!({"place": "edit", "glyph": "n", "fit": false}))
}

fn opened(session: Session, at: serde_json::Value) -> TestApp {
    let mut t = TestApp::with(session);
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
    t.frames(2);
    go(&mut t, at);
    t.frames(4);
    t
}

/// How many texts have a label on the canvas, the offered one among them.
pub(super) fn labels(t: &mut TestApp) -> usize {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().filter(|e| e["label"].as_str().is_some_and(|name| name.starts_with("Move Line"))).count()
}

/// What stands in the person's texts now, without the offered one.
fn written(t: &TestApp) -> Vec<String> {
    let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
    let texts = state["texts"]["texts"].clone();
    texts.as_array().unwrap().iter().map(|text| text["text"].as_str().unwrap().to_string()).collect()
}

/// The font of [`font`] with a text it keeps.
fn with_text(text: &str, size: f32) -> Session {
    noted(font(), text, size)
}

/// A font that keeps a text.
fn noted(mut s: Session, text: &str, size: f32) -> Session {
    s.execute("font.record.note", &json!({"name": RECORD, "value": {"texts": [{"text": text, "size": size}]}})).unwrap();
    s
}

/// Whether the held letter is open for drawing: chosen whole, an arrow moves it by a unit.
fn draws(t: &mut TestApp) -> bool {
    let held = held(t);
    let before = sides(t, &held, 0).0;
    chord(t, "a");
    key(t, "ArrowRight", json!({}));
    let after = sides(t, &held, 0).0;
    assert!(after == before || after == before + 1.0, "{before} {after}");
    after != before
}

fn held(t: &TestApp) -> String {
    t.app.places.as_ref().unwrap().glyph_of(&t.app.view.state, false).to_string()
}

/// A menu that opens in another place points the old window at the letter held there. Edit, which showed h last, opens at h
/// all the same and does not go to that letter.
#[test]
fn edit_opens_at_the_letter_it_showed_last_after_work_on_another() {
    let mut t = edit();
    go(&mut t, json!({"place": "edit", "glyph": "h", "fit": false}));
    t.frames(4);
    go(&mut t, json!({"place": "weights", "glyph": "n"}));
    let mut places = t.app.places.take().unwrap();
    places.menus_open(&mut t.app);
    t.app.places = Some(places);
    assert_eq!(t.app.view.tab().glyph.as_deref(), Some("n"));
    go(&mut t, json!({"place": "edit", "glyph": "h", "fit": false}));
    t.frames(4);
    assert_eq!((held(&t).as_str(), t.app.view.tab().glyph.as_deref()), ("h", Some("h")));
}

#[test]
fn a_letter_keeps_its_place_through_a_change_before_it() {
    let (old, new) = (items("one\ntwo"), items("onetwo"));
    assert_eq!([0, 2, 4, 6].map(|at| followed(&old, &new, at)), [0, 2, 3, 5]);
    assert_eq!([0, 3, 5].map(|at| followed(&new, &old, at)), [0, 4, 6]);
    assert_eq!(followed(&items("hoho"), &items("ho"), 3), 1, "the letter is gone: the one before it");
    assert_eq!(followed(&items("ho"), &[], 1), 0);
}

/// The other form one asked for is what one wants to draw: Edit holds it, and one undo takes it back.
#[test]
fn edit_goes_to_the_alternate_one_makes() {
    let mut t = edit();
    let before = steps(&t);
    t.ok("ui.menu.invoke", json!({"command": "glyph.makeAlternate"}));
    t.frames(4);
    assert_eq!((held(&t).as_str(), steps(&t)), ("n.ss01", before + 1), "{}", t.app.status);
    assert!(t.app.status.contains("(ss01): n.ss01"), "{}", t.app.status);
    chord(&mut t, "z");
    t.frames(3);
    assert!(t.app.session.font().unwrap().glyph("n.ss01").is_none());
}

/// The words of the person's texts as a save writes them into the font.
fn saved(t: &mut TestApp, name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-edit-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    t.ok("engine.execute", json!({"command": "file.saveAs", "params": {"path": dir.join("Texts.glyphcraft")}}));
    t.frames(3);
    let out = kept(t, RECORD).to_string();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

/// Another app keeps the texts of its tabs in the file. A save leaves them as they are, whatever letter shows.
#[test]
fn the_texts_another_app_keeps_in_the_file_stay() {
    for texts in [vec![], vec!["HO/a".to_string(), "VA".to_string()]] {
        let mut session = font();
        session
            .edit("texts", |f| {
                f.display_strings = std::sync::Arc::new(texts.clone());
                Ok(())
            })
            .unwrap();
        let mut t = edit_of(session);
        saved(&mut t, "texts-of-tabs");
        assert_eq!(*t.app.session.font().unwrap().display_strings, texts);
    }
}

#[test]
fn typed_letters_stand_in_the_text_and_undo_takes_them_back() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "hoho"}));
    t.frames(3);
    assert!(saved(&mut t, "typed").contains("hoho"));
    chord(&mut t, "z");
    assert!(!saved(&mut t, "undone").contains("hoho"));
}

/// A text whose words are `name`.
fn named(name: &str) -> Value {
    json!({ "text": name })
}

fn named_all(names: &str) -> Value {
    json!({ "texts": names.split_whitespace().map(named).collect::<Vec<_>>() })
}

/// Two canvases with one font: `font` is what it held when both read it, then what the left and the right one have before
/// each time they note. Whoever comes first, the font holds the same texts, and asking again adds none.
#[test]
fn two_canvases_join_their_texts_in_the_font() {
    type Row = (&'static str, &'static str, &'static [(&'static str, &'static str)], &'static str);
    let rows: &[Row] = &[
        ("nothing anywhere", "", &[("", "")], ""),
        ("left alone", "a b", &[("a b", "a b")], "a b"),
        ("new on both", "a", &[("a b", "a c")], "a b c"),
        ("the same new on both", "", &[("a", "a")], "a"),
        ("changed on one", "a b", &[("a1 b", "a b")], "a1 b"),
        ("changed on both", "a b", &[("a1 b", "a2 b")], "a1 a2 b"),
        ("changed to the same on both", "a", &[("a1", "a1")], "a1"),
        ("taken out on one", "a b", &[("b", "a b")], "b"),
        ("taken out on both", "a", &[("", "")], ""),
        ("taken out on one, changed on the other", "a b", &[("b", "a2 b")], "a2 b"),
        ("noted, then taken out", "a", &[("a b", "a c"), ("a", "a c")], "a c"),
        ("noted, then changed again", "a", &[("a b", "a"), ("a b2", "a")], "a b2"),
        ("taken out and brought back", "a b", &[("b", "a b"), ("a b", "a b")], "a b"),
        ("a copy on one", "a", &[("a a", "a")], "a a"),
        ("a copy on one, then the other changes", "a", &[("a a", "a"), ("a a", "a1")], "a a1"),
        ("a copy on both", "a", &[("a a", "a a")], "a a"),
        ("one of two taken out", "a a", &[("a", "a a")], "a"),
        ("one of two taken out on both", "a a", &[("a", "a")], "a"),
        ("one of two taken out, then the other", "a a b", &[("a b", "a a b"), ("b", "a a b")], "b"),
        ("one of two changed", "a a", &[("a a1", "a a")], "a a1"),
        ("taken out, then the other changes something else", "a b", &[("b", "a b"), ("b", "a b1")], "b1"),
    ];
    for (what, font, steps, expected) in rows {
        for left_first in [true, false] {
            let mut held = named_all(font);
            let doc = Doc::none();
            // The words of a font without letters are read as they are written; how they look gets its default.
            let read = read_by(&held, &doc, false);
            let look = |name: &str| read_by(&named_all(name), &doc, false).mine()[0].clone();
            let mut known = [read.known.to_vec(), read.known.to_vec()];
            for step in *steps {
                let mine = [step.0, step.1].map(|names| {
                    let names: Vec<&str> = names.split_whitespace().collect();
                    let texts = names.iter().enumerate().map(|(at, name)| {
                        // A line keeps its number from step to step.
                        let nth = names.iter().take(at).filter(|other| *other == name).count();
                        let own = read.mine().iter().filter(|text| words_of(text) == *name).nth(nth).map(|text| text.id);
                        let typed = name.bytes().fold(nth as u64 + 1, |id, byte| (id << 8) | u64::from(byte));
                        let mut text = Text::clone(&look(name));
                        text.id = own.unwrap_or(typed);
                        Shared::new(text)
                    });
                    texts.collect::<Vec<_>>()
                });
                let order: [usize; 4] = if left_first { [0, 1, 0, 1] } else { [1, 0, 1, 0] };
                for side in order {
                    let note = joined(&doc.font, &known[side], &mine[side], &held);
                    for (known, mine) in known.iter_mut().zip(&mine) {
                        follow(&doc.font, known, mine, &note);
                    }
                    held = note.now;
                }
            }
            let mut words: Vec<&str> = held["texts"].as_array().unwrap().iter().map(|text| text["text"].as_str().unwrap()).collect();
            words.sort_unstable();
            assert_eq!(words.join(" "), *expected, "{what}, the left one first: {left_first}");
        }
    }
}

/// A font that takes the place of the open one, as an earlier version does, takes no text off the canvas: only another
/// canvas does that.
#[test]
fn a_text_the_font_lost_by_itself_is_noted_again() {
    let doc = Doc::none();
    let stack = read_by(&named_all("a b"), &doc, false);
    let texts = stack.joined(&doc.font, &named_all("c")).now;
    let words: Vec<&str> = texts["texts"].as_array().unwrap().iter().map(|text| text["text"].as_str().unwrap()).collect();
    assert_eq!(words, ["a", "b", "c"]);
}

#[test]
fn a_word_nobody_wrote_goes_when_the_other_canvas_has_a_text() {
    let doc = Doc::none();
    let alone = json!({"texts": [{"text": "Thursday", "given": true}]});
    let stack = read_by(&alone, &doc, false);
    assert_eq!(stack.joined(&doc.font, &named_all("a")).now, named_all("a"));
    assert_eq!(stack.joined(&doc.font, &Value::Null).now, alone);
}

/// The window with Edit on one side and Weights on the other, over [`font`] in a file in `dir`, and with
/// `two` a second font beside it. `hoho` is typed on the first or the `second` side.
fn typed_in(dir: &std::path::Path, two: bool, second: bool) -> TestApp {
    let mut t = window();
    run(&mut t, "file.saveAs", json!({"path": dir.join("First.glyphcraft"), "strict": false}));
    if two {
        open_another(&mut t);
        run(&mut t, "document.activate", json!({"index": 0}));
    }
    let (first, other) = if second { ("weights", "edit") } else { ("edit", "weights") };
    go(&mut t, json!({"place": first, "glyph": "n"}));
    go(&mut t, json!({"place": other, "glyph": "n", "second": true}));
    t.frames(4);
    type_on(&mut t, second, "hoho");
    t
}

fn run(t: &mut TestApp, command: &str, params: Value) {
    t.ok("engine.execute", json!({"command": command, "params": params}));
    t.frames(4);
}

fn open_another(t: &mut TestApp) {
    let other = glyphcraft_model::Font::clone(font().font().unwrap());
    t.app.session.add_document(other, None).unwrap();
    t.frames(4);
}

/// Types `text` in Edit on a side of the window. The second side has the keys once one pressed there.
fn type_on(t: &mut TestApp, second: bool, text: &str) {
    if second {
        // On its empty paper, over the axes.
        let all = t.ok("ui.elements", json!({"prefix": "Paper"}));
        let side = |e: &Value, i: usize| e["rect"][i].as_f64().unwrap();
        let papers = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Paper");
        let paper = papers.max_by(|a, b| side(a, 0).total_cmp(&side(b, 0))).unwrap();
        t.ok("ui.click", json!({"x": (side(paper, 0) + side(paper, 2)) / 2.0, "y": side(paper, 3) - 30.0}));
        t.frames(3);
        assert!(t.app.places.as_ref().unwrap().on_second);
        key(t, "Escape", json!({}));
    }
    key(t, "t", json!({}));
    t.ok("ui.text", json!({ "text": text }));
    t.frames(3);
}

/// The words of the texts in the record of each open font; `None` for one that has no record of them.
fn noted_in(t: &TestApp) -> Vec<Option<Vec<String>>> {
    let words = |texts: Value| texts["texts"].as_array().unwrap().iter().map(|text| text["text"].as_str().unwrap().to_string()).collect();
    let texts = |doc: &glyphcraft_engine::DocState| glyphcraft_engine::font_record::get(&doc.font, RECORD).map(|(_, texts)| words(texts));
    t.app.session.documents().iter().map(texts).collect()
}

/// Whatever shows when Edit, its side or the window goes and when a font is written, the typed text is in the font it was
/// typed in and in no other.
#[test]
fn a_typed_text_reaches_its_font_by_every_way_out() {
    typed_and_left(false, "one");
}

#[test]
fn a_typed_text_reaches_its_font_by_every_way_out_with_another_font_open() {
    typed_and_left(true, "two");
}

fn typed_and_left(two: bool, tag: &str) {
    use craft::ui::shell::app::ShellApp as _;

    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-edit-ways-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    type Way = fn(&mut TestApp, second: bool, dir: &std::path::Path);
    let save: Way = |t, _, _| run(t, "file.save", json!({"strict": false}));
    let ways: &[(&str, Way)] = &[
        ("Save", save),
        ("Save As", |t, _, dir| run(t, "file.saveAs", json!({"path": dir.join("Second.glyphcraft"), "strict": false}))),
        ("a batch that saves", |t, _, _| {
            run(t, "command.batch", json!({"label": "Save", "steps": [{"command": "file.save", "params": {"strict": false}}]}));
        }),
        ("another font shows in Edit, then another place, and it is saved", |t, second, _| {
            if t.app.session.documents().len() < 2 {
                open_another(t);
                go(t, json!({"place": "edit", "second": second}));
            } else {
                run(t, "document.activate", json!({"index": 1}));
            }
            go(t, json!({"place": "marks", "second": second}));
            run(t, "document.activate", json!({"index": 0}));
            run(t, "file.save", json!({"strict": false}));
        }),
        ("another place shows, and it is saved", |t, second, _| {
            go(t, json!({"place": "glyphs", "second": second}));
            run(t, "file.save", json!({"strict": false}));
        }),
        ("the second side goes", |t, _, _| {
            t.beside(None);
            t.frames(2);
        }),
        ("another arrangement", |t, _, _| run(t, "places.arrange", json!({"window": {}}))),
        ("Reset Window", |t, _, _| run(t, "view.resetWindow", json!({}))),
        ("the window with panels", |t, _, _| run(t, "window.newWindow", json!({"on": false}))),
        ("Save in the question on quitting", |t, _, _| {
            run(t, "spacing.setWidth", json!({"glyphs": ["o"], "value": 777}));
            if t.app.session.documents().len() > 1 {
                run(t, "document.activate", json!({"index": 1}));
            }
            let _ = t.app.close_requested();
            t.ok("engine.execute", json!({"command": "window.closePrompt", "params": {"answer": "save"}}));
            assert!(!t.app.session.documents()[0].modified());
        }),
    ];
    for (way, leave) in ways {
        for second in [false, true] {
            let mut t = typed_in(&dir, two, second);
            let steps = t.app.session.documents()[0].history.undo.len();
            leave(&mut t, second, &dir);
            let noted = noted_in(&t);
            let texts = noted[0].as_ref().unwrap_or_else(|| panic!("{way}: nothing in the font (two fonts: {two}, second side: {second})"));
            assert!(texts.len() == 1 && texts[0].contains("hoho"), "{way}: {texts:?} (two fonts: {two}, second side: {second})");
            assert!(noted.iter().skip(1).all(Option::is_none), "{way}: {noted:?} (second side: {second})");
            assert!(t.app.session.documents()[0].history.undo.len() <= steps + 1, "{way}: a note is no step");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Both sides show the font in Edit: a save has the texts of both, and the next one has them once.
#[test]
fn texts_typed_on_both_sides_are_saved_together() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-edit-both-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = typed_in(&dir, false, false);
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false, "second": true}));
    t.frames(4);
    type_on(&mut t, true, "nono");
    for _ in 0..2 {
        run(&mut t, "file.save", json!({"strict": false}));
        let texts = noted_in(&t).remove(0).unwrap();
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(["hoho", "nono"].iter().all(|words| texts.iter().any(|text| text.contains(words))), "{texts:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A text the font came with and one writes in is changed there, not added beside the old one.
#[test]
fn a_text_of_the_font_is_changed_in_its_place() {
    let mut t = edit_of(with_text("noh", 200.0));
    type_on(&mut t, false, "nono");
    run(&mut t, "places.arrange", json!({"window": {}}));
    let texts = noted_in(&t).remove(0).unwrap();
    assert!(texts.len() == 1 && texts[0].contains("nono"), "{texts:?}");
}

/// A font that does not take the texts is saved all the same, and the window says what is not in it.
#[test]
fn texts_a_font_refuses_are_said() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-edit-refused-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = edit();
    // The name is taken by a value of another kind.
    run(&mut t, "font.record.set", json!({"name": RECORD, "value": 1}));
    type_on(&mut t, false, "hoho");
    let path = dir.join("Refused.glyphcraft");
    for (command, params) in [("file.saveAs", json!({"path": path, "strict": false})), ("places.arrange", json!({"window": {}}))] {
        t.app.status.clear();
        run(&mut t, command, params);
        assert!(t.app.status.contains("cannot be kept in"), "{command}: {}", t.app.status);
    }
    assert!(path.exists() && !t.app.session.active().unwrap().modified());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The font refuses the texts of a second side that goes: that is said, and they show in the next second side. Once the font takes them
/// it has them.
#[test]
fn texts_that_are_refused_as_their_side_goes_are_not_lost() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-edit-kept-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = typed_in(&dir, false, false);
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false, "second": true}));
    t.frames(4);
    type_on(&mut t, true, "nono");
    let has = |t: &TestApp| words(t.edit(true).texts()).iter().any(|text| text.contains("nono"));
    let there = |t: &TestApp| {
        let doc = t.app.session.active().unwrap().id;
        t.app.view.state.doc(doc).unwrap().desk(true).edit().is_some()
    };
    run(&mut t, "font.record.set", json!({"name": RECORD, "value": 1}));
    t.app.status.clear();
    t.beside(None);
    assert!(t.app.status.contains("cannot be kept in"), "{}", t.app.status);
    t.frames(3);
    t.beside(Some(("edit", crate::places::frame::arrange::Beside::Right)));
    t.frames(4);
    assert!(has(&t), "{:?}", words(t.edit(true).texts()));

    t.beside(None);
    t.frames(3);
    assert!(there(&t), "still refused");
    run(&mut t, "font.record.remove", json!({"name": RECORD}));
    run(&mut t, "file.save", json!({"strict": false}));
    let texts = noted_in(&t).remove(0).unwrap();
    assert!(["hoho", "nono"].iter().all(|words| texts.iter().any(|text| text.contains(words))), "{texts:?}");
    go(&mut t, json!({"place": "glyphs"}));
    assert!(!there(&t), "the font has them");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_font_nobody_typed_in_is_saved_without_texts() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-edit-untyped-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut t = window();
    go(&mut t, json!({"place": "edit", "glyph": "n", "fit": false}));
    go(&mut t, json!({"place": "edit", "glyph": "o", "fit": false, "second": true}));
    t.frames(4);
    t.beside(None);
    t.frames(2);
    run(&mut t, "places.arrange", json!({"window": {}}));
    run(&mut t, "file.saveAs", json!({"path": dir.join("Untyped.glyphcraft"), "strict": false}));
    assert_eq!(noted_in(&t), [None]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The keys `names` pressed and let go within one pass, as a slow computer hands them over, with what each writes.
fn at_once(t: &mut TestApp, names: &str) {
    let mut events = Vec::new();
    for c in names.chars() {
        let key = if c == '!' { Key::Escape } else { Key::from_name(&c.to_uppercase().to_string()).unwrap() };
        let press = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        events.push(press(true));
        if c != '!' {
            events.push(Event::Text(c.to_string()));
        }
        events.push(press(false));
    }
    t.frame_with(events);
    t.frames(3);
}

/// Escape (`!`) ends the typing at the place where it was pressed, however fast the keys come one after the other.
#[test]
fn escape_ends_the_typing_for_every_key_after_it() {
    for (keys, text, tool) in [
        (&["t", "ho", "!", "s"][..], "ho", "space"),
        (&["t", "ho", "!s"], "ho", "space"),
        (&["t", "ho!s"], "ho", "space"),
        (&["tho!s"], "ho", "space"),
        (&["t", "ho!tn"], "hon", "text"),
    ] {
        let mut t = edit();
        for pressed in keys {
            at_once(&mut t, pressed);
        }
        let on = t.app.places.as_ref().unwrap().first.made["edit"].held_tool();
        assert_eq!((written(&t), on), (vec![text.to_string()], tool), "{keys:?}");
    }
}

#[test]
fn the_held_letter_is_drawn_inside_its_text() {
    let mut t = edit();
    let before = sides(&t, "n", 0);
    chord(&mut t, "a");
    key(&mut t, "ArrowRight", json!({}));
    assert_eq!(sides(&t, "n", 0).0, before.0 + 1.0);
}

/// Undo moves the letters under the held place of the text: the same letter stays held, and opens.
#[test]
fn a_letter_stays_open_after_an_undone_line_break() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    key(&mut t, "Enter", json!({}));
    let before = held(&t);
    chord(&mut t, "z");
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!(held(&t), before);
    for tool in ["p", "n", "o", "r", "v"] {
        key(&mut t, tool, json!({}));
        assert_eq!(held(&t), before, "{tool}");
    }
    assert!(draws(&mut t));
}

/// Undo takes the font's change back before the older one of the text, also when the history is full and drops a step for
/// each new one.
#[test]
fn undo_keeps_its_order_when_the_history_is_trimmed() {
    let mut t = edit();
    t.app.session.set_undo_budget_for_tests(0);
    let bar = |t: &mut TestApp, x: f64| {
        let master = masters(&t.app.session)[0].clone();
        let bar = json!({"glyph": "n", "layer": master, "x": x, "y": 600, "width": 50, "height": 50});
        t.ok("engine.execute", json!({"command": "path.addRectangle", "params": bar}));
        t.frames(3);
    };
    let shapes = |t: &TestApp| {
        let font = t.app.session.font().unwrap();
        font.glyph("n").unwrap().layer(&font.masters[0].id).unwrap().shapes.len()
    };
    bar(&mut t, 0.0);
    key(&mut t, "t", json!({}));
    key(&mut t, "Enter", json!({}));
    let before = shapes(&t);
    bar(&mut t, 100.0);
    assert_eq!((steps(&t), shapes(&t)), (1, before + 1));
    chord(&mut t, "z");
    t.frames(4);
    assert_eq!(shapes(&t), before);
}

/// An empty line has no letter to hold: with a drawing tool the nearest one of the text opens.
#[test]
fn a_letter_opens_after_the_caret_stood_on_an_empty_line() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    key(&mut t, "End", json!({}));
    key(&mut t, "Enter", json!({}));
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert!(draws(&mut t));
}

/// What can be drawn hangs on the size on the screen, not on the units per em.
#[test]
fn a_letter_opens_for_drawing_whatever_the_units_per_em() {
    for units in [1_000, 2_000, 16_384] {
        for (size, opens) in [(60.0, false), (160.0, true), (1_600.0, true)] {
            let mut s = with_text("hno", size);
            s.edit("units", |font| {
                font.units_per_em = units;
                Ok(())
            })
            .unwrap();
            assert_eq!(draws(&mut edit_of(s)), opens, "{units} units, {size} points");
        }
    }
}

/// A letter too small to aim at stays filled: a click selects it where it is and a drag moves nothing. A press of a tool that
/// draws comes near to it, and it opens.
#[test]
fn a_small_letter_is_selected_and_not_drawn_until_a_drawing_tool_comes_near() {
    for size in [30.0, 110.0] {
        let mut t = edit_of(with_text("no", size));
        let em = stands(&t).0;
        let second = on_screen(&t, 520.0, 250.0);
        click(&mut t, second);
        assert_eq!((held(&t).as_str(), stands(&t).0), ("o", em), "{size}");
        let before = shapes_of(&t, "o");
        let from = on_screen(&t, 250.0, 250.0);
        drag(&mut t, egui::PointerButton::Primary, from, from + vec2(20.0, 5.0));
        assert_eq!(shapes_of(&t, "o"), before, "{size}");
        assert!(!draws(&mut t), "{size}");
        key(&mut t, "p", json!({}));
        let on = on_screen(&t, 250.0, 250.0);
        click(&mut t, on);
        assert!(stands(&t).0 > em, "{size}");
        key(&mut t, "v", json!({}));
        assert!(draws(&mut t), "{size}");
    }
    assert!(draws(&mut edit_of(with_text("n", 130.0))));
}

/// A letter too small to aim at comes near and opens with a double click, and when a part of it is chosen in a panel: the
/// arrows then move that part.
#[test]
fn a_small_letter_opens_with_a_double_click_and_with_a_part_chosen_in_a_panel() {
    let twice = |t: &mut TestApp, on: egui::Pos2| drop(t.ok("ui.click", json!({"x": on.x, "y": on.y, "count": 2})));
    let picked = |t: &mut TestApp, _: egui::Pos2| press(t, "Path 1");
    type Way<'a> = &'a dyn Fn(&mut TestApp, egui::Pos2);
    let ways: [(&str, Way); 2] = [("a double click", &twice), ("a row of Layers", &picked)];
    for (way, open) in ways {
        let mut t = edit_of(with_text("no", 200.0));
        // Under the pointer the letter stays where it is while it gets small.
        let on = on_screen(&t, 250.0, 250.0);
        pinch(&mut t, on, 0.5);
        let em = stands(&t).0;
        assert!((em - 100.0).abs() < 2.0, "{way}: {em}");
        open(&mut t, on);
        t.frames(4);
        assert!(stands(&t).0 > 300.0, "{way}: {} at {on:?}, {} is held", stands(&t).0, held(&t));
        if way == "a double click" {
            assert!(draws(&mut t), "{way}");
            continue;
        }
        let before = sides(&t, "n", 0).0;
        key(&mut t, "ArrowRight", json!({}));
        assert_eq!(sides(&t, "n", 0).0, before + 1.0, "{way}");
    }
}

/// An edit that gives the chosen part of a small letter another number chooses nothing: the letter stays as small as it is.
#[test]
fn a_small_letter_does_not_come_near_when_its_chosen_part_gets_another_number() {
    let mut t = edit_of(with_text("no", 200.0));
    run(&mut t, "path.addRectangle", json!({"glyph": "n", "x": 0, "y": 600, "width": 50, "height": 20}));
    press(&mut t, "Path 1");
    let on = on_screen(&t, 250.0, 250.0);
    let by = 100.0 / stands(&t).0;
    pinch(&mut t, on, by as f32);
    let (em, chosen) = (stands(&t).0, t.app.view.selected().selection.clone());
    assert!((em - 100.0).abs() < 2.0 && !chosen.is_empty(), "{em} {chosen:?}");
    run(&mut t, "glyph.setShapeOrder", json!({"glyph": "n", "order": [1, 0]}));
    let now = &t.app.view.selected().selection;
    assert!(!now.is_empty() && *now != chosen, "{chosen:?} {now:?}");
    assert!((stands(&t).0 - em).abs() < 1.0, "{em} {}", stands(&t).0);
}

/// A glyph the exported font lacks or no character reaches stands in its line as itself: a click holds it, and the letter after
/// it stands behind its width.
#[test]
fn glyphs_that_are_not_exported_stand_in_a_line_as_themselves() {
    for (name, text) in [("_corner.x", "n/_corner.x o"), (".notdef", "n/.notdef o"), ("h", "nho")] {
        let mut s = noted(font(), text, 200.0);
        s.edit("a glyph to put in", |font| {
            if font.glyph(name).is_none() {
                font.add_glyph(name, Vec::new(), 700.0)?;
            }
            let layers = font.glyph("n").map(|n| n.layers.clone()).unwrap_or_default();
            let mut glyph = font.glyph_mut(name)?;
            glyph.layers = layers;
            glyph.layers.iter_mut().for_each(|layer| layer.width = 700.0);
            glyph.export = name == ".notdef";
            Ok(())
        })
        .unwrap();
        let mut t = edit_of(s);
        let width = |t: &TestApp| t.app.session.font().unwrap().glyph(&held(t)).unwrap().layers[0].width;
        for next in [name, "o"] {
            let on = on_screen(&t, width(&t) + 250.0, 250.0);
            click(&mut t, on);
            t.frames(4);
            assert_eq!(held(&t), next, "{text}");
        }
    }
}

/// What a letter is drawn with in its first master.
fn shapes_of(t: &TestApp, name: &str) -> Vec<Shape> {
    t.app.session.font().unwrap().glyph(name).unwrap().layers[0].shapes.clone()
}

/// The size of the held letter in points per em, and where it begins and ends on the paper: 0 and 1 are its edges.
fn stands(t: &TestApp) -> (f64, f64, f64) {
    let view = &t.app.view.canvas;
    let font = t.app.session.font().unwrap();
    let width = font.glyph(&held(t)).unwrap().layers[0].width;
    let left = f64::from(view.rect.center().x) - view.center.x * view.zoom;
    let part = |x: f64| (x - f64::from(view.rect.left())) / f64::from(view.rect.width());
    (view.zoom * f64::from(font.units_per_em), part(left), part(left + width * view.zoom))
}

/// The words a new font is shown with are large and stand inside the paper, also those read from right to left. Nobody
/// wrote them: a save leaves no trace of them.
#[test]
fn a_font_is_shown_with_a_word_that_fits_the_paper() {
    let font_of = |text: &str| crate::places::testing::font_of(&text.chars().map(u32::from).collect::<Vec<u32>>(), &[]);
    for text in ["o", "hamburgefonstiv", "ابتثجحخد", "กขคงจฉชซ"] {
        let mut t = TestApp::with(font_of(text));
        t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": true}}));
        t.frames(2);
        go(&mut t, json!({"place": "edit"}));
        t.frames(6);
        let (size, left, right) = stands(&t);
        assert!(size > 60.0 && size < f64::from(t.app.view.canvas.rect.height()), "{text}: {size}");
        assert!(left > 0.0 && right < 1.0, "{text}: {left} to {right}");
        assert_eq!(saved(&mut t, "nobody"), "null", "{text}");
    }
}

/// The first view goes with the size of the window as long as the person leaves it alone: the words fit the paper again,
/// and a text somebody made stays where it is with its size.
#[test]
fn the_first_view_goes_with_the_window_until_somebody_moves_it() {
    let sizes = [vec2(1180.0, 800.0), vec2(1440.0, 900.0), vec2(1180.0, 800.0)];
    let resized = |t: &mut TestApp, size: egui::Vec2| {
        t.frames.window(size);
        t.frames(8);
        stands(t)
    };
    // A word the height of the paper limits, and one its width does. The first letter is held: of "o" the whole word.
    for text in ["o", "hamburgefonstiv"] {
        let codes: Vec<u32> = text.chars().map(u32::from).collect();
        let mut t = opened(crate::places::testing::font_of(&codes, &[]), json!({"place": "edit"}));
        let [small, large, again] = sizes.map(|size| resized(&mut t, size));
        for (size, left, right) in [small, large, again] {
            assert!(left > 0.0 && right < 1.0, "{text}, {size}: {left} to {right}");
        }
        assert!(large.0 > small.0 && (again.0 - small.0).abs() < 0.01, "{text}: {small:?}, {large:?}, {again:?}");
        assert_eq!(saved(&mut t, "resized"), "null", "{text}");
    }

    let mut t = edit_of(with_text("hno", 60.0));
    for size in sizes {
        let points = resized(&mut t, size).0;
        assert!((points - 60.0).abs() < 0.01, "{points}");
        at_the_upper_left(&mut t);
    }

    // A view the person zoomed keeps its zoom, also once it is back at the size it was zoomed at.
    let mut t = edit();
    let _ = resized(&mut t, sizes[0]);
    t.ok("engine.execute", json!({"command": "view.zoomIn", "params": {}}));
    t.frames(3);
    let zoomed = stands(&t).0;
    for size in sizes {
        assert!((resized(&mut t, size).0 - zoomed).abs() < 0.01, "{size:?}");
    }
}

/// The text "hno" of 60 points begins 44 from the left edge of the paper, and its label 26 under the upper one.
fn at_the_upper_left(t: &mut TestApp) {
    let paper = t.app.view.canvas.rect;
    let before = t.app.session.font().unwrap().glyph("h").unwrap().layers[0].width * 0.06;
    let n = stands(t).1 * f64::from(paper.width());
    assert!((n - 44.0 - before).abs() < 1.0, "the n after the h: {n}");
    let grip = rect(t, "Move Line").center().y - paper.top();
    assert!((grip - 26.0 - 15.0).abs() < 1.0, "{grip}");
}

/// A text somebody made keeps its size, and begins at the upper left.
#[test]
fn a_kept_text_keeps_its_size() {
    let mut t = edit_of(with_text("hno", 60.0));
    let size = stands(&t).0;
    assert!((size - 60.0).abs() < 0.01, "{size}");
    at_the_upper_left(&mut t);
}

/// Keys choose by letter, line and the whole text, and what is typed takes the place of the choice. Alt with an arrow leaves
/// the caret where it is.
#[test]
fn keys_select_what_typing_replaces() {
    let after = |keys: &[(&str, serde_json::Value)]| {
        let mut t = edit_of(with_text("hno hnh", 100.0));
        key(&mut t, "t", json!({}));
        key(&mut t, "End", json!({}));
        for (name, mods) in keys {
            key(&mut t, name, mods.clone());
        }
        t.ok("ui.text", json!({"text": "o"}));
        t.frames(3);
        written(&t).join("|")
    };
    let shift = json!({"shift": true});
    assert_eq!(after(&[("Home", shift.clone())]), "o");
    assert_eq!(after(&[("a", json!({"cmd": true}))]), "o");
    assert_eq!(after(&[("ArrowLeft", shift.clone()), ("ArrowLeft", shift.clone())]), "hno ho");
    assert_eq!(after(&[("ArrowLeft", json!({"alt": true}))]), "hno hnho");
    assert_eq!(after(&[("ArrowLeft", json!({"alt": true, "shift": true}))]), "hno hnho");
    assert_eq!(after(&[("Home", json!({"cmd": true}))]), "ohno hnh");
    assert_eq!(after(&[("Home", json!({"cmd": true})), ("End", json!({"cmd": true, "shift": true}))]), "o");
}

/// In a line read from right to left the left arrow goes on in the text.
#[test]
fn the_left_arrow_selects_onwards_in_a_line_from_right_to_left() {
    let font = crate::places::testing::font_of(&[0x5D0, 0x5D1, 0x5D2], &[]);
    let mut t = opened(noted(font, "אבג", 100.0), json!({"place": "edit"}));
    key(&mut t, "t", json!({}));
    key(&mut t, "Home", json!({}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    t.ok("ui.text", json!({"text": "ג"}));
    t.frames(3);
    assert_eq!(written(&t), ["גבג"]);
}

/// A chosen place of a mark shows one mark, the one that stands there in the text; all of them are a switch of the eye.
#[test]
fn a_mark_place_shows_one_mark_until_all_are_asked_for() {
    let cloud = |text: &str| {
        let mut s = font();
        for (name, code, width) in [("gravecomb", "0300", 40), ("acutecomb", "0301", 60)] {
            s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
            s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
            for master in masters(&s) {
                s.execute("path.addRectangle", &json!({"glyph": name, "layer": master, "x": 0, "y": 600, "width": width, "height": 20})).unwrap();
                s.execute("anchor.add", &json!({"glyph": name, "layer": master, "name": "_top", "x": 0, "y": 600})).unwrap();
            }
        }
        for master in masters(&s) {
            s.execute("anchor.add", &json!({"glyph": "n", "layer": master, "name": "top", "x": 250, "y": 600})).unwrap();
        }
        let mut t = edit_of(noted(s, text, 200.0));
        t.app.edit_selected(|selected| {
            selected.selection.anchors.insert("top".into());
        });
        t.frames(4);
        t
    };
    let widths = |t: &TestApp| -> Vec<f64> {
        let parts = &t.app.tools.view.cloud.parts;
        parts.iter().map(|part| craft::behavior::kurbo::Shape::bounding_box(&part.shape.outline).width()).collect()
    };
    let mut t = cloud("n");
    assert_eq!(widths(&t), [40.0], "the common one");
    assert!(t.app.tools.view.cloud.thin);
    press(&mut t, "Show on Canvas");
    press(&mut t, "Mark cloud");
    assert_eq!(widths(&t), [60.0]);
    assert!(!t.app.tools.view.cloud.thin);
    assert_eq!(widths(&cloud("n\u{301}")), [60.0], "the one of the text");
}

/// Zooming by key goes to the held letter. Ctrl 0 fits it to the paper and once more goes back to the view before, and
/// another key shows all lines.
#[test]
fn zooming_by_key_goes_to_the_held_letter() {
    let mut t = edit_of(with_text("hnhnhnhnhnhnhno", 60.0));
    go(&mut t, json!({"place": "edit", "glyph": "o", "fit": false}));
    let zoom = |t: &mut TestApp, id: &str| {
        t.ok("engine.execute", json!({"command": id, "params": {}}));
        t.frames(3);
        stands(t)
    };
    let mut near = 0.0;
    for _ in 0..8 {
        let (size, left, right) = zoom(&mut t, "view.zoomIn");
        assert!(left < 1.0 && right > 0.0, "{left} to {right}");
        near = size;
    }
    let (size, left, right) = zoom(&mut t, "view.zoomToActiveLayer");
    assert!(size > 240.0 && left > 0.0 && right < 1.0 && (left + right - 1.0).abs() < 0.1, "{size}, {left} to {right}");
    assert!((zoom(&mut t, "view.zoomToActiveLayer").0 - near).abs() < 0.01, "back to the view before");
    let (all, _, right) = zoom(&mut t, "view.fitAllLines");
    assert!(all < 60.01 && right > 0.0 && right < 1.0, "{all}, to {right}");
    assert_eq!(held(&t), "o");
}

/// A letter that is opened is large and wholly in sight, from ascender to descender, at every size of the text and every zoom.
/// Zoomed in, the label of its line stands as far over the letter everywhere.
#[test]
fn a_letter_that_is_opened_is_large_and_wholly_in_sight() {
    let mut gaps = Vec::new();
    for size in [24.0_f32, 60.0, 300.0] {
        for steps in [0, 3, 6] {
            let mut t = edit_of(with_text("no", size));
            for _ in 0..steps {
                t.ok("engine.execute", json!({"command": "view.zoomIn", "params": {}}));
                t.frames(2);
            }
            go(&mut t, json!({"place": "glyphs"}));
            go(&mut t, json!({"place": "edit", "glyph": "p"}));
            t.frames(6);
            let what = format!("{size}, {steps} steps");
            assert_eq!(held(&t), "p", "{what}");
            let (now, left, right) = stands(&t);
            let glyph = t.app.models.canvas.glyph.as_ref().unwrap();
            let (ascender, descender, paper) = (glyph.ascender, glyph.descender, t.app.view.canvas.rect);
            let (top, bottom) = (on_screen(&t, 0.0, ascender).y, on_screen(&t, 0.0, descender).y);
            assert!(left > 0.0 && right < 1.0 && top > paper.top() && bottom < paper.bottom(), "{what}: {left} to {right}, {top} to {bottom}");
            assert!(now > 239.9, "{what}: {now}");
            if now > f64::from(size) * 1.01
                && let Some(label) = found(&mut t, "Delete Line")
            {
                gaps.push(top - label.center().y);
            }
        }
    }
    assert!(gaps.len() >= 3 && gaps.iter().all(|gap| (gap - gaps[0]).abs() < 1.5), "{gaps:?}");
}

/// Types another size at the label of the line in use.
fn resize(t: &mut TestApp, size: &str) {
    press(t, "Size");
    t.ok("ui.text", json!({"text": size}));
    key(t, "Enter", json!({}));
}

/// What one has in hand stays where it is on the screen when the text gets another size or weight. That is the held letter,
/// also after the view was brought near it, while the line has room on the paper. With the caret or nothing, another size keeps the beginning of the line, and
/// another weight the middle of the text.
#[test]
fn a_change_of_the_look_leaves_what_one_has_in_hand_in_place() {
    // The middle of the held n, on the baseline.
    let foot = |t: &TestApp| on_screen(t, 0.5 * t.app.models.canvas.glyph.as_ref().unwrap().width, 0.0);
    // Where the o before it begins, and the label.
    let start = |t: &mut TestApp| {
        let o = t.app.session.font().unwrap().glyph("o").unwrap().layers[0].width;
        pos2(on_screen(t, -o, 0.0).x, rect(t, "Move Line").center().y)
    };
    for (hand, near) in [("letter", false), ("letter", true), ("caret", false), ("nothing", false)] {
        for change in ["larger", "smaller", "weight"] {
            // While one types, the weight is that of the line all the same.
            let begins = hand != "letter" && change != "weight";
            if (hand, change) == ("caret", "weight") {
                continue;
            }
            let mut t = edit_of(with_text("ono", 100.0));
            if near {
                t.ok("engine.execute", json!({"command": "view.zoomToActiveLayer", "params": {}}));
                t.frames(3);
            } else if hand == "letter" {
                // Room for a larger line: the view follows one that grows out of the paper.
                let at = foot(&t);
                swipe(&mut t, at, vec2(0.0, 80.0));
            }
            let (before, size) = (if begins { start(&mut t) } else { foot(&t) }, stands(&t).0);
            match hand {
                "caret" => key(&mut t, "t", json!({})),
                "nothing" => key(&mut t, "Escape", json!({})),
                _ => {}
            }
            if hand == "nothing" && begins {
                // The label of a line that is not in use has its fields too.
                assert!(found(&mut t, "Size").is_some());
            }
            match change {
                "larger" => resize(&mut t, "160"),
                "smaller" => resize(&mut t, "60"),
                _ => chord(&mut t, "2"),
            }
            t.frames(6);
            match hand {
                "caret" => key(&mut t, "Escape", json!({})),
                "nothing" => key(&mut t, "Enter", json!({})),
                _ => {}
            }
            t.frames(4);
            let after = if begins { start(&mut t) } else { foot(&t) };
            assert_eq!(held(&t), "n", "{hand}, {near}, {change}");
            assert!(before.distance(after) < 1.5, "{hand}, {near}, {change}: {before:?} {after:?}");
            let now = stands(&t).0;
            assert!(change == "weight" || (now > size) == (change == "larger"), "{hand}, {near}, {change}: {size} {now}");
        }
    }
}

/// A press in Glyphs follows one rule: the held letter is replaced and the view stays, the caret takes the letter, and with
/// nothing selected it begins a new line.
#[test]
fn a_letter_pressed_in_glyphs_goes_where_the_selection_is() {
    let mut t = edit_of(with_text("non", 200.0));
    let foot = on_screen(&t, 0.0, 0.0);
    press(&mut t, "h");
    t.frames(3);
    assert_eq!((written(&t), held(&t)), (vec!["hon".to_string()], "h".to_string()));
    assert!(foot.distance(on_screen(&t, 0.0, 0.0)) < 1.0, "the view stays");
    chord(&mut t, "z");
    assert_eq!(written(&t), ["non"], "one step");

    key(&mut t, "t", json!({}));
    key(&mut t, "End", json!({}));
    press(&mut t, "h");
    press(&mut t, "o");
    assert_eq!(written(&t), ["nonho"]);

    let paper = t.app.view.canvas.rect;
    click(&mut t, pos2(paper.right() - 40.0, paper.bottom() - 40.0));
    press(&mut t, "h");
    assert_eq!(written(&t), ["nonho", "h"]);
}

/// A click on the empty paper deselects everything: the points, the letter and the line, none of which has the label in use any
/// more. A letter opens again with a click.
#[test]
fn a_click_on_the_empty_paper_deselects() {
    let mut t = edit_of(with_text("n", 200.0));
    let paper = t.app.view.canvas.rect;
    chord(&mut t, "a");
    assert!(!t.app.view.selected().selection.is_empty());
    click(&mut t, pos2(paper.right() - 40.0, paper.bottom() - 40.0));
    assert!(t.app.view.selected().selection.is_empty() && found(&mut t, "Delete Line").is_none());
    press(&mut t, "o");
    assert_eq!(written(&t), ["n", "o"]);
    assert_eq!(held(&t), "o");
}

/// Properties of a line calls the known axes by the names the window has for them, as the strip under the canvas does.
#[test]
fn a_line_has_the_known_axes_by_their_names() {
    let mut t = opened(crate::places::testing::two_axes(), json!({"place": "edit", "tool": "text"}));
    press(&mut t, "Add Line");
    let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": "Width"}));
    assert!(all["elements"].as_array().unwrap().len() >= 2, "the strip and the line: {all}");
    assert!(found(&mut t, "Breadth").is_none(), "what the font calls it");
}

/// Lines are added, copied, moved and deleted where they stand. An empty one goes when one leaves it, and with Backspace.
#[test]
fn lines_are_added_copied_moved_and_deleted_at_their_labels() {
    let mut t = edit_of(with_text("no", 60.0));
    press(&mut t, "Add Line");
    assert_eq!(written(&t), ["no", ""]);
    key(&mut t, "Escape", json!({}));
    t.frames(3);
    assert_eq!(written(&t), ["no"], "an empty line goes when one leaves it");
    press(&mut t, "Add Line");
    key(&mut t, "Backspace", json!({}));
    t.frames(3);
    assert_eq!(written(&t), ["no"], "Backspace deletes it");
    press(&mut t, "Add Line");
    t.ok("ui.text", json!({"text": "h"}));
    t.frames(3);
    press(&mut t, "Duplicate Line");
    assert_eq!(written(&t), ["no", "h", "h"]);
    press(&mut t, "Delete Line");
    assert_eq!(written(&t), ["no", "h"]);
    // The grips stand one under the other; the first goes under the second line.
    let from = rect(&mut t, "Move Line").center();
    drag(&mut t, egui::PointerButton::Primary, from, pos2(from.x, from.y + 260.0));
    assert_eq!(written(&t), ["h", "no"]);
    chord(&mut t, "z");
    assert_eq!(written(&t), ["no", "h"]);
}

/// Enter makes a line with a label of its own, the arrows go from line to line, and Backspace joins the two again.
#[test]
fn enter_breaks_a_line_in_two_and_backspace_joins_them() {
    let mut t = edit_of(with_text("hno", 60.0));
    key(&mut t, "t", json!({}));
    key(&mut t, "Home", json!({}));
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "Enter", json!({}));
    assert_eq!(written(&t), ["h", "no"]);
    key(&mut t, "ArrowUp", json!({}));
    key(&mut t, "End", json!({}));
    t.ok("ui.text", json!({"text": "o"}));
    t.frames(3);
    assert_eq!(written(&t), ["ho", "no"]);
    key(&mut t, "ArrowRight", json!({}));
    key(&mut t, "Backspace", json!({}));
    assert_eq!(written(&t), ["hono"]);
    chord(&mut t, "z");
    assert_eq!(written(&t), ["ho", "no"], "one step");
}

/// A click beside the letters selects the line: Ctrl D copies it, Backspace deletes it, and once only.
#[test]
fn a_line_is_selected_as_a_whole_beside_its_letters() {
    let mut t = edit_of(with_text("no", 60.0));
    let (foot, paper) = (on_screen(&t, 0.0, 100.0), t.app.view.canvas.rect);
    key(&mut t, "Backspace", json!({}));
    assert_eq!(written(&t), ["no"], "a held letter is no line");
    // The same key turns a drawing again, once something was turned.
    t.ok("engine.execute", json!({"command": "transform.mirrorHorizontal", "params": {"glyph": "n"}}));
    t.frames(3);
    click(&mut t, pos2(paper.right() - 40.0, foot.y));
    chord(&mut t, "d");
    assert_eq!(written(&t), ["no", "no"]);
    let turns = t.app.session.journal().iter().filter(|(id, _)| id.starts_with("transform.")).count();
    assert_eq!(turns, 1, "the line is copied and nothing is turned");
    click(&mut t, pos2(paper.right() - 40.0, foot.y));
    key(&mut t, "Backspace", json!({}));
    assert_eq!(written(&t), ["no"]);
    key(&mut t, "Backspace", json!({}));
    assert_eq!(written(&t), ["no"], "the next line is in use and not selected");
}

/// The step that made a line takes it away again, and the line over it is in use, as one always is.
#[test]
fn a_line_is_in_use_after_the_one_that_was_copied_goes_with_undo() {
    let mut t = edit_of(with_text("no", 130.0));
    press(&mut t, "Duplicate Line");
    assert_eq!(written(&t), ["no", "no"]);
    chord(&mut t, "z");
    t.frames(3);
    assert_eq!(written(&t), ["no"]);
    // Typing goes on in it.
    key(&mut t, "t", json!({}));
    key(&mut t, "End", json!({}));
    t.ok("ui.text", json!({"text": "h"}));
    t.frames(3);
    assert_eq!(written(&t), ["noh"]);
}

/// What is broken in two looks the same on both sides, the lower one keeps what its first line had of its own, and a size is
/// a step that leaves the words alone.
#[test]
fn a_text_is_broken_joined_and_measured_in_steps() {
    let (mut stack, mut by) = (Stack::default(), Maker::new(font().font().unwrap()));
    let bold = Stand::at_master(&by.font, "m02").unwrap();
    let rows = [Own::default(), Own::new(Some(bold.clone()), Some(vec!["ss01".into()]))];
    let id = stack.add(&mut by.with(), &Text::new(items("one\ntwo"), Stand::default(), 80.0).with_own(rows), None).unwrap();
    stack.look(&mut by.with(), id, &Look::Size(80.0, 1.5));
    stack.caret(&mut by.with(), id, 5, 5);
    let under = stack.split(&mut by.with(), id).unwrap();
    assert_eq!(words(&stack), ["one\nt", "wo"]);
    let lower = stack.get(under).unwrap();
    assert_eq!((lower.size, lower.lead, lower.at_of(0), lower.features_of(0)), (80.0, 1.5, &bold, ["ss01".to_string()].as_slice()));
    for size in [90.0, 100.0] {
        stack.measure(&mut by.with(), under, size, 1.5);
    }
    assert_eq!(stack.join(&mut by.with(), under), Some((id, 5)));
    assert_eq!(words(&stack), ["one\ntwo"]);
    assert!(stack.undo(&mut by.with()) && words(&stack).len() == 2);
    assert!(stack.undo(&mut by.with()) && stack.get(under).unwrap().size == 80.0, "a drag is one step");
    assert!(stack.redo(&mut by.with()) && stack.get(under).unwrap().size == 100.0);
    stack.caret(&mut by.with(), id, 0, 0);
    let empty = stack.split(&mut by.with(), id).unwrap();
    assert_eq!(words(&stack), ["", "one\nt", "wo"], "at the beginning an empty one comes over it");
    assert_eq!(stack.beside(id, -1).map(|text| text.id), Some(empty));
}

/// What is meant for a line finds that one or none: a name is given once, on whatever canvas, and a line keeps its own when
/// texts are broken and joined, and with a step that is taken back.
#[test]
fn a_line_keeps_its_name_and_no_other_one_gets_it() {
    let (mut stack, mut other, mut by) = (Stack::default(), Stack::default(), Maker::new(&Doc::none().font));
    let new = || Text::new(items("one\ntwo\nthree"), Stand::default(), 80.0);
    let (id, there) = (stack.add(&mut by.with(), &new(), None).unwrap(), other.add(&mut by.with(), &new(), None).unwrap());
    let rows = |stack: &Stack, id: u64| {
        let text = stack.get(id).unwrap();
        (0..text.rows().len()).map(|row| text.row_id(row).unwrap()).collect::<Vec<u64>>()
    };
    let all = rows(&stack, id);
    assert!(id != there && rows(&other, there).iter().all(|row| !all.contains(row)));
    // Broken inside the second line.
    stack.caret(&mut by.with(), id, 5, 5);
    let under = stack.split(&mut by.with(), id).unwrap();
    let below = rows(&stack, under);
    assert_eq!((rows(&stack, id), below[1]), (all[..2].to_vec(), all[2]));
    assert!(!all.contains(&below[0]));
    assert_eq!(stack.join(&mut by.with(), under), Some((id, 5)));
    assert_eq!(rows(&stack, id), all);
    assert!(stack.undo(&mut by.with()));
    assert_eq!((rows(&stack, id), rows(&stack, under)), (all[..2].to_vec(), below.clone()));
    assert!(stack.redo(&mut by.with()) && rows(&stack, id) == all);
    // Written in: the line in which it was broken stays, and the one that came goes with the step.
    assert!(stack.write(&mut by.with(), id, 1..1, items("\n")));
    let text = stack.get(id).unwrap();
    assert_eq!([all[0], all[1], all[2]].map(|row| text.row_with(row)), [Some(0), Some(2), Some(3)]);
    let came = text.row_id(1).unwrap();
    assert!(stack.undo(&mut by.with()) && rows(&stack, id) == all);
    assert_eq!(stack.get(id).unwrap().row_with(came), None);
    // Rows that become lines of their own, and a copy.
    let copy = stack.twice(&mut by.with(), id).unwrap();
    assert!(rows(&stack, copy).iter().all(|row| !all.contains(row)));
    stack.part(&mut by.with(), id, 0..13);
    let parted: Vec<u64> = stack.mine().iter().filter(|text| text.id != copy).flat_map(|text| rows(&stack, text.id)).collect();
    assert_eq!(parted, all);
    // Broken over a selection of several rows: what is chosen goes with its rows, and each end keeps its own.
    let long = stack.add(&mut by.with(), &Text::new(items("ab\ncd\nef"), Stand::default(), 80.0), None).unwrap();
    let of = rows(&stack, long);
    stack.caret(&mut by.with(), long, 1, 7);
    let lower = stack.split(&mut by.with(), long).unwrap();
    assert_eq!((rows(&stack, long), rows(&stack, lower)), (vec![of[0]], vec![of[2]]));
    // At the beginning an empty line comes over it, and an offered one becomes a person's with its rows.
    stack.caret(&mut by.with(), long, 0, 0);
    let over = stack.split(&mut by.with(), long).unwrap();
    assert!(rows(&stack, long) == [of[0]] && rows(&stack, over) != [of[0]]);
    let again = Offer { by: "letter", name: String::new(), text: stack.get(long).unwrap().clone(), hold: None };
    stack.offer(&mut by.with(), &again);
    let offered = stack.strip().unwrap().text.id;
    let named = rows(&stack, offered);
    assert!(named != [of[0]] && stack.keep(&mut by.with()) == Some(offered) && rows(&stack, offered) == named);
    let mut names: Vec<u64> = stack.mine().iter().flat_map(|text| rows(&stack, text.id).into_iter().chain([text.id])).collect();
    let many = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), many);
}

/// While the caret stands in a line, Copy, Cut, Delete and Paste are about its text and leave the drawing alone.
#[test]
fn the_edit_menu_acts_on_the_text_with_the_caret() {
    let mut t = edit_of(with_text("hno", 130.0));
    let drawn = ["h", "n", "o"].map(|name| shapes_of(&t, name));
    key(&mut t, "t", json!({}));
    key(&mut t, "Home", json!({}));
    key(&mut t, "ArrowRight", json!({"shift": true}));
    t.ok("ui.menu.invoke", json!({"command": "edit.copy"}));
    assert_eq!(t.app.clipboard.out.as_deref(), Some("h"));
    t.frames(2);
    assert_eq!(written(&t), ["hno"]);
    t.ok("ui.menu.invoke", json!({"command": "edit.cut"}));
    assert_eq!(t.app.clipboard.out.as_deref(), Some("h"));
    t.frames(2);
    assert_eq!(written(&t), ["no"]);
    t.app.clipboard_reader = Some(|| Ok(Some("h".to_string())));
    key(&mut t, "End", json!({}));
    t.ok("ui.menu.invoke", json!({"command": "edit.paste"}));
    t.frames(4);
    assert_eq!(written(&t), ["noh"]);
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    key(&mut t, "Delete", json!({}));
    t.frames(2);
    assert_eq!(written(&t), ["no"]);
    assert_eq!(["h", "n", "o"].map(|name| shapes_of(&t, name)), drawn);
}

/// The menu of the panel Glyphs is about its glyphs, also while the caret stands in a line.
#[test]
fn the_menu_of_glyphs_copies_and_pastes_glyphs_beside_a_caret() {
    let mut t = edit_of(with_text("hno", 130.0));
    key(&mut t, "t", json!({}));
    key(&mut t, "Home", json!({}));
    key(&mut t, "ArrowRight", json!({"shift": true}));
    t.ok("ui.menu.invoke", json!({"command": "edit.copy", "params": {"glyphs": ["o"]}}));
    let copied = t.app.clipboard.out.clone().unwrap();
    t.frames(2);
    assert!(copied.len() > 1 && copied.contains("\"o\""), "the glyph and not the selected text: {copied}");
    let before = t.app.session.font().unwrap().glyphs.len();
    t.app.clipboard_reader = Some(|| Ok(Some("n".to_string())));
    t.ok("ui.menu.invoke", json!({"command": "edit.paste", "params": {"glyphs": ["o"]}}));
    t.frames(4);
    assert_eq!((written(&t), t.app.session.font().unwrap().glyphs.len()), (vec!["hno".to_string()], before), "a text is no glyph");
}

/// Each row of a pasted text is a line of its own, all in one step. What the canvas has no room for stays in the last one.
#[test]
fn a_pasted_text_makes_a_line_of_each_row() {
    let mut t = edit_of(with_text("hn", 60.0));
    key(&mut t, "t", json!({}));
    key(&mut t, "Home", json!({}));
    key(&mut t, "ArrowRight", json!({}));
    t.app.clipboard_reader = Some(|| Ok(Some("o\r\n\r\nno\noo".to_string())));
    t.ok("ui.menu.invoke", json!({"command": "edit.paste"}));
    t.frames(4);
    assert_eq!(written(&t), ["ho", "no", "oon"]);
    t.ok("ui.text", json!({"text": "h"}));
    t.frames(3);
    assert_eq!(written(&t), ["ho", "no", "oohn"], "the caret stands behind what was pasted");
    chord(&mut t, "z");
    chord(&mut t, "z");
    assert_eq!(written(&t), ["hn"], "one step");

    let (mut stack, mut by) = (Stack::default(), Maker::new(&Doc::none().font));
    let many = vec!["a"; 60].join("\n");
    let id = stack.add(&mut by.with(), &Text::new(items(&many), Stand::default(), 80.0), None).unwrap();
    stack.part(&mut by.with(), id, 0..many.len());
    let lines = words(&stack);
    assert_eq!((lines.len(), lines.join("\n")), (super::texts::MAX_TEXTS, many));
}

/// Types into the number field `name`, of several into the one that stands highest.
fn type_number(t: &mut TestApp, name: &str, text: &str) {
    // A field one has typed in is still open for typing after Enter.
    let all = t.ok("ui.elements", json!({ "prefix": name }));
    let is = |e: &&Value| e["label"] == name && (e["role"] == "spinButton" || e["role"] == "textInput");
    let all = all["elements"].as_array().unwrap().iter().filter(is);
    let field = all.min_by(|a, b| a["rect"][1].as_f64().unwrap().total_cmp(&b["rect"][1].as_f64().unwrap())).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": field}));
    t.frames(3);
    chord(t, "a");
    t.ok("ui.text", json!({"text": text}));
    key(t, "Enter", json!({}));
    t.frames(4);
}

/// Another place on an axis, given at a label, is that of this line and of the strip while the line is in use, and of no other
/// line. An axis no one knows is called what the font calls it.
#[test]
fn an_axis_changed_at_one_label_changes_at_no_other() {
    let mut s = crate::places::testing::two_axes();
    s.edit("an axis of its own", |font| {
        font.axes.edit()[1].tag = "BRED".into();
        Ok(())
    })
    .unwrap();
    let texts = json!({"texts": [{"text": "n", "size": 60.0}, {"text": "nn", "size": 60.0}]});
    s.execute("font.record.note", &json!({"name": RECORD, "value": texts})).unwrap();
    let mut t = opened(s, json!({"place": "edit", "glyph": "n", "fit": false}));
    // From the top: the labels, then the strip.
    let numbers = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"role": "spinButton", "prefix": "Breadth"}));
        let top = |e: &&Value| e["rect"][1].as_f64().unwrap() as i64;
        let mut all: Vec<&Value> = all["elements"].as_array().unwrap().iter().collect();
        all.sort_by_key(top);
        all.iter().map(|e| e["value"].to_string()).collect::<Vec<_>>()
    };
    let before = numbers(&mut t);
    assert!(before.len() >= 3 && before.iter().all(|n| *n == before[0]), "two labels and the strip: {before:?}");
    type_number(&mut t, "Breadth", "90");
    let after = numbers(&mut t);
    assert!(after[0] != before[0] && after.last() == after.first(), "{before:?} {after:?}");
    assert_eq!(after.iter().filter(|n| **n == before[0]).count(), 1, "the other line: {after:?}");
}

/// The zoom is typed at the lower left, and Fit Glyph brings the held letter to the size of the paper.
#[test]
fn the_zoom_is_typed_and_a_glyph_fitted() {
    let mut t = edit_of(with_text("no", 60.0));
    type_number(&mut t, "Zoom", "100");
    let one = t.app.view.canvas.zoom;
    type_number(&mut t, "Zoom", "200%");
    assert!((t.app.view.canvas.zoom / one - 2.0).abs() < 0.01);
    press(&mut t, "Fit Glyph");
    let (_, left, right) = stands(&t);
    assert!(left > 0.0 && right < 1.0 && t.app.view.canvas.zoom > 2.0 * one, "{left} {right}");
}

/// The size is typed at the label.
#[test]
fn the_size_of_a_line_is_typed_at_its_label() {
    let mut t = edit_of(with_text("no", 60.0));
    let before = stands(&t).0;
    press(&mut t, "Size");
    t.ok("ui.text", json!({"text": "120"}));
    key(&mut t, "Enter", json!({}));
    t.frames(4);
    assert!((stands(&t).0 / before - 2.0).abs() < 0.05, "{before} {}", stands(&t).0);
    chord(&mut t, "z");
    t.frames(4);
    assert!((stands(&t).0 / before - 1.0).abs() < 0.05, "Undo takes it back");
}

/// An empty text goes without a step of its own, and the step that made it with it.
#[test]
fn an_empty_text_leaves_no_step_behind() {
    let (mut stack, mut by) = (Stack::default(), Maker::new(&Doc::none().font));
    let line = |text: &str| Text::new(items(text), Stand::default(), 100.0);
    stack.add(&mut by.with(), &line("a"), None).unwrap();
    let empty = stack.add(&mut by.with(), &line(""), None).unwrap();
    stack.sweep(&mut by.with(), Some(empty));
    assert_eq!(words(&stack), ["a", ""], "the one with the caret stays");
    stack.sweep(&mut by.with(), None);
    assert_eq!(words(&stack), ["a"]);
    assert!(stack.undo(&mut by.with()));
    assert_eq!(words(&stack), [""], "the next step back is the one before");
    let mut stack = Stack::default();
    let only = stack.add(&mut by.with(), &line("o"), None).unwrap();
    stack.remove(&mut by.with(), only);
    stack.sweep(&mut by.with(), None);
    assert_eq!(words(&stack), [""], "there is always a line to write in");
}

/// The canvas shows the sign of a letter that has no drawing yet, and draws nothing into it.
#[test]
fn a_letter_without_a_drawing_shows_its_sign() {
    let mut s = font();
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["q"], "unicodes": ["0071"]})).unwrap();
    let mut t = edit_of(noted(s, "nq", 200.0));
    go(&mut t, json!({"place": "edit", "glyph": "q", "fit": false}));
    t.frames(4);
    assert_eq!(held(&t), "q");
    let on_paper = crate::places::testing::written(&t, t.app.view.canvas.rect);
    assert!(on_paper.iter().any(|run| run == "q"), "{on_paper:?}");
    assert!(t.app.session.font().unwrap().glyph("q").unwrap().layers.iter().all(|layer| layer.shapes.is_empty()));
}

/// The sign of a letter that is not drawn stands on the baseline, as high as the heights of the font say, at every zoom.
#[test]
fn signs_stand_on_the_baseline_at_the_heights_of_the_font() {
    let mut s = font();
    let master = masters(&s)[0].clone();
    s.edit("heights", |font| {
        font.set_metric_pos(&master, glyphcraft_model::metric::X_HEIGHT, 430.0)?;
        font.set_metric_pos(&master, glyphcraft_model::metric::CAP_HEIGHT, 810.0)?;
        Ok(())
    })
    .unwrap();
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["q"], "unicodes": ["0071"]})).unwrap();
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["Q"], "unicodes": ["0051"]})).unwrap();
    // The font has no Ж.
    let mut t = edit_of(noted(s, "qnQ\u{416}", 100.0));
    for step in 0..5 {
        let (zoom, base) = (t.app.view.canvas.zoom as f32, on_screen(&t, 0.0, 0.0).y);
        // The heights of the small letters and of the capitals of Inter, of its em.
        for (sign, high) in [("q", 430.0 / 0.546), ("Q", 810.0 / 0.7275), ("\u{416}", 810.0 / 0.7275)] {
            let paper = t.app.view.canvas.rect;
            let Some(at) = t.frames.texts().iter().find(|run| run.text == sign && paper.contains(run.rect.center())).map(|run| run.rect) else {
                assert!(step > 1, "{sign} shows");
                continue;
            };
            // A line of Inter is 1.21 em high, of which 0.97 are over the baseline.
            let em = high * zoom;
            assert!((at.height() / (1.21 * em) - 1.0).abs() < 0.04, "{sign} at {zoom}: {at:?}");
            assert!((at.top() + 0.969 * em - base).abs() < 0.03 * em + 1.0, "{sign} at {zoom}: {at:?} on {base}");
        }
        t.ok("engine.execute", json!({"command": "view.zoomIn", "params": {}}));
        t.frames(3);
    }
}

/// A letter whose masters don't match shows pale at the weights between them, as the nearest master has it, whatever tool is
/// on: never a gap, and no sign in its place.
#[test]
fn a_letter_whose_masters_do_not_match_shows_as_the_nearest_has_it() {
    let mut s = with_text("non", 200.0);
    s.edit("a point less", |font| {
        if let Some(Shape::Path(path)) = font.glyph_mut("o")?.layers.get_mut(1).and_then(|layer| layer.shapes.first_mut()) {
            path.nodes.pop();
        }
        Ok(())
    })
    .unwrap();
    let mut t = edit_of(s);
    for tool in ["select", "text", "space", "kern"] {
        go(&mut t, json!({"place": "edit", "tool": tool, "weight": 1}));
        t.frames(6);
        let paper = t.app.view.canvas.rect;
        let shapes: Vec<Rect> = t.frames.shape_bounds().iter().copied().filter(|r| paper.contains(r.center())).collect();
        // A letter of the font is 100 high at this size, the sign 120.
        let letters: Vec<f32> = shapes.iter().filter(|r| (r.height() - 100.0).abs() < 3.0 && r.width() > 60.0).map(|r| r.center().x).collect();
        let apart = |x: &f32| letters.iter().filter(|other| (*other - x).abs() > 20.0).count();
        assert!(letters.iter().any(|x| apart(x) >= 2), "{tool}: three letters stand there: {letters:?}");
        assert!(!shapes.iter().any(|r| (r.height() - 120.0).abs() < 1.5 && r.width() > 30.0), "{tool}: no sign");
    }
}

/// At a weight between two drawings every letter of a text is there from the beginning, also those no list has shown yet,
/// in a line that is shaped and in one that is not.
#[test]
fn every_letter_of_a_text_shows_at_a_weight_between_the_drawings() {
    // The letters are 510, 520 and 500 wide at Medium.
    for blends in [true, false] {
        let mut s = with_text("noh", 200.0);
        if !blends {
            s.edit("a point less", |font| {
                if let Some(Shape::Path(path)) = font.glyph_mut("o")?.layers.get_mut(1).and_then(|layer| layer.shapes.first_mut()) {
                    path.nodes.pop();
                }
                Ok(())
            })
            .unwrap();
        }
        let mut t = edit_of(s);
        let h = on_screen(&t, 510.0 + 520.0 + 250.0, 250.0);
        go(&mut t, json!({"place": "edit", "tool": "select", "weight": 1}));
        t.frames(6);
        click(&mut t, h);
        assert_eq!(held(&t), "h", "o blends: {blends}");
    }
}

/// Another open font and back: the text stands where one left it.
#[test]
fn a_font_shows_as_it_was_left() {
    let mut t = edit();
    t.ok("engine.execute", json!({"command": "view.zoomIn", "params": {}}));
    t.frames(3);
    let before = stands(&t);
    let other = glyphcraft_model::Font::clone(with_text("oo", 60.0).font().unwrap());
    t.app.session.add_document(other, None).unwrap();
    t.frames(6);
    assert!((stands(&t).0 - 60.0).abs() < 0.01);
    t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
    t.frames(6);
    let after = stands(&t);
    assert_eq!(held(&t), "n", "not the letter held in the other font");
    assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01, "{before:?} {after:?}");

    // A letter one asks for goes before the one held last.
    t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 1}}));
    t.frames(6);
    go(&mut t, json!({"place": "glyphs"}));
    t.ok("engine.execute", json!({"command": "document.activate", "params": {"index": 0}}));
    t.frames(4);
    go(&mut t, json!({"place": "edit", "glyph": "h", "fit": false}));
    t.frames(6);
    assert_eq!(held(&t), "h");
}

/// Letters of another script do not follow into a font that lacks them.
#[test]
fn texts_of_another_script_give_way_to_words_of_the_font() {
    let drawn = |text: &str, empty: &str| {
        let codes = |text: &str| text.chars().map(u32::from).collect::<Vec<u32>>();
        let mut s = crate::places::testing::font_of(&codes(text), &codes(empty));
        Doc::read(&mut s, None).unwrap()
    };
    for (doc, foreign) in [(drawn("Told", "hursay"), true), (drawn("", "Thursday"), false), (drawn("hursday", "T"), false)] {
        let stack = read_by(&named_all("Thursday"), &doc, false);
        assert_eq!(stack.foreign(&doc.font, is_drawn), foreign, "letters without a drawing are lacking once some have one");
    }
    let doc = Doc::none();
    let stack = read_by(&named_all("hamburg"), &doc, false);
    assert!(stack.foreign(&doc.font, is_drawn) && stack.made());
    let (mut stack, mut by) = (read_by(&named_all("hamburg"), &doc, true), Maker::new(&doc.font));
    assert!(!stack.made());
    let id = stack.mine()[0].id;
    stack.fit(&mut by.with(), 120.0, 200.0);
    assert_eq!(stack.mine()[0].size, 200.0);
    assert!(!stack.made() && stack.noted(&doc.font).is_none(), "a size that fits is no change of the person's");
    stack.look(&mut by.with(), id, &Look::Size(90.0, 1.0));
    assert!(stack.made());
}

/// The word a font is shown with is not among the texts a save writes, unless somebody wrote in it or it stands alone.
#[test]
fn a_word_nobody_wrote_is_not_kept_beside_a_text() {
    let doc = Doc::none();
    let kept = |stack: &Stack| {
        let texts = stack.noted(&doc.font).unwrap()["texts"].clone();
        texts.as_array().unwrap().iter().map(|text| text["text"].as_str().unwrap().to_string()).collect::<Vec<String>>()
    };
    let mut by = Maker::new(&doc.font);
    let mut stack = Stack::opened(&mut by.with(), &read_texts(&named_all("Thursday"), &reader(&doc)), None, true);
    let id = stack.mine()[0].id;
    stack.look(&mut by.with(), id, &Look::Size(90.0, 1.0));
    assert_eq!(kept(&stack), ["Thursday"]);
    stack.add(&mut by.with(), &Text::new(items("Told"), Stand::default(), 120.0), None).unwrap();
    assert_eq!(kept(&stack), ["Told"]);
    assert_eq!((stack.mine().len(), stack.mine()[0].given), (2, true), "it still shows");
    assert!(stack.write(&mut by.with(), id, 0..0, items("a")));
    assert_eq!(kept(&stack), ["aThursday", "Told"]);
    assert!(stack.undo(&mut by.with()));
    assert_eq!(kept(&stack), ["Told"]);
    // Nobody wrote an offered text either, until somebody writes in it.
    let offered = Offer { by: "letter", name: "n".into(), text: Text::new(items("nno"), Stand::default(), 120.0), hold: None };
    stack.offer(&mut by.with(), &offered);
    assert_eq!(kept(&stack), ["Told"]);
    let offered = stack.strip().unwrap().text.id;
    assert!(stack.write(&mut by.with(), offered, 0..0, items("h")));
    assert_eq!(kept(&stack), ["Told", "hnno"]);
}

/// While another font shows, a font keeps which of its texts nobody wrote, and the one that is offered.
#[test]
fn a_given_word_and_an_offered_text_wait_behind_another_font() {
    let mut t = edit();
    let offered = Offer { by: "letter", name: "h".into(), text: Text::new(items("hoh"), Stand::default(), 120.0), hold: None };
    t.act_edit(false, EditAct::Offer(offered));
    t.frames(4);
    let state = |t: &TestApp| {
        let texts = t.edit(false).texts();
        let mine: Vec<_> = texts.mine().iter().map(|text| (text.id, text.given)).collect();
        let strip = texts.strip().map(|offer| (offer.text.id, offer.name.clone()));
        ((mine, words(texts)), strip, texts.made(), texts.noted(t.app.session.font().unwrap()))
    };
    let before = state(&t);
    assert!(before.0.0.iter().all(|(_, given)| *given) && before.1.is_some() && !before.2, "{before:?}");
    open_another(&mut t);
    assert_ne!(state(&t).0.0, before.0.0, "the other font has its own");
    run(&mut t, "document.activate", json!({"index": 0}));
    assert_eq!(state(&t), before);
}

#[test]
fn choosing_tools_changes_neither_the_texts_nor_the_font() {
    let mut t = edit();
    let before = (sides(&t, "n", 0), t.app.session.active().unwrap().history.undo.len());
    for tool in ["t", "Escape", "p", "n", "o", "o", "r", "s", "k", "h", "v"] {
        key(&mut t, tool, json!({}));
    }
    assert_eq!((sides(&t, "n", 0), t.app.session.active().unwrap().history.undo.len()), before);
    assert_eq!(t.ok("ui.inspect", json!({}))["places"]["first"]["place"], "edit");
}

/// A weight between two drawings shows with a drawing tool as with the others. Who draws on a letter there is offered a
/// drawing of it, which opens; a second time it is the same one.
#[test]
fn a_weight_between_two_drawings_shows_and_offers_a_drawing() {
    let drawn =
        |t: &TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers.iter().filter(|l| !l.info.attrs.coordinates.is_empty()).count();
    let weight = |t: &TestApp| t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight;
    for tool in ["v", "p", "o"] {
        let mut t = edit_of(with_text("n", 400.0));
        let middle = on_screen(&t, 250.0, 250.0);
        key(&mut t, tool, json!({}));
        for _ in 0..2 {
            go(&mut t, json!({"place": "edit", "weight": 1}));
            t.frames(6);
            assert_eq!(weight(&t), 1, "{tool}");
            assert!(found(&mut t, "Draw Medium here").is_none(), "{tool}: only when one tries to draw");
            click(&mut t, middle);
            press(&mut t, "Draw Medium here");
            t.frames(8);
            assert_eq!(drawn(&t), 1, "{tool}");
            assert_ne!(weight(&t), 1, "{tool}: it shows with the weight it belongs to");
        }
        assert!(draws_between(&t), "{tool}: the new drawing is the one on the canvas");
    }
}

/// The offer to draw stands beside Add Line under the last line, and over the label of the next line, not on them.
#[test]
fn the_offer_to_draw_covers_nothing_one_can_press() {
    let mut t = edit_of(with_text("n", 143.0));
    let middle = on_screen(&t, 250.0, 250.0);
    go(&mut t, json!({"place": "edit", "weight": 1, "fit": false}));
    t.frames(6);
    click(&mut t, middle);
    t.frames(2);
    let (offer, add) = (rect(&mut t, "Draw Medium here"), rect(&mut t, "Add Line"));
    assert!(!offer.intersects(add), "{offer:?} lies over {add:?}");

    let desk = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 300.0));
    let offer = Rect::from_min_max(pos2(10.0, 100.0), pos2(150.0, 130.0));
    let add = Rect::from_min_max(pos2(4.0, 100.0), pos2(28.0, 126.0));
    let label = Rect::from_min_max(pos2(0.0, 110.0), pos2(400.0, 134.0));
    for (taken, moves) in [(vec![], (false, false)), (vec![add], (true, false)), (vec![label], (false, true)), (vec![add, label], (true, true))] {
        let at = clear_of(offer, &taken, desk);
        assert!(taken.iter().all(|other| !other.intersects(at)) && desk.contains_rect(at), "{at:?} on {taken:?}");
        assert_eq!((at.left() > offer.left(), at.top() < offer.top()), moves, "{taken:?}");
        assert_eq!(at.size(), offer.size());
    }
}

/// While a drawing between two weights is on the canvas, the label and the strip tell its place. A weight one chooses then, on
/// the strip or by its key, shows its own drawing, also the weight that is held already.
#[test]
fn a_drawing_between_two_weights_says_so_and_a_chosen_weight_shows_its_own() {
    let mut t = edit_of(with_text("n", 400.0));
    let middle = on_screen(&t, 250.0, 250.0);
    let own = |t: &mut TestApp, way: &str| {
        assert!(!draws_between(t), "{way}");
        assert!(!shows(t, "layer at 500"), "{way}");
    };
    for way in ["strip", "key", "from between"] {
        go(&mut t, json!({"place": "edit", "weight": 1}));
        t.frames(6);
        click(&mut t, middle);
        press(&mut t, "Draw Medium here");
        t.frames(8);
        assert!(draws_between(&t) && shows(&mut t, "layer at 500"), "{way}");
        let weight = t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight;
        let (name, nth) = if weight == 0 { ("Regular", "1") } else { ("Bold", "2") };
        match way {
            "key" => chord(&mut t, nth),
            "strip" => stop(&mut t, name),
            _ => {
                stop(&mut t, "Medium");
                assert!(draws_between(&t), "the drawing of the place that is chosen stays");
                go(&mut t, json!({"place": "edit", "weight": 1}));
                t.frames(4);
                stop(&mut t, name);
            }
        }
        t.frames(6);
        own(&mut t, way);
        assert_eq!(t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight, weight, "{way}");
    }
}

/// Whether something in the window has `words` in its value: a field says them.
fn shows(t: &mut TestApp, words: &str) -> bool {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    all["elements"].as_array().unwrap().iter().any(|e| e["value"].as_str().is_some_and(|value| value.contains(words)))
}

/// Presses the weight `name` on the strip, the lowest thing of that name.
fn stop(t: &mut TestApp, name: &str) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let named = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == name);
    let low = |e: &&Value| e["rect"][1].as_f64().unwrap_or_default();
    let id = named.max_by(|a, b| low(a).total_cmp(&low(b))).unwrap_or_else(|| panic!("no `{name}`"))["id"].clone();
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// Whether today's canvas shows a drawing between two weights.
fn draws_between(t: &TestApp) -> bool {
    let font = t.app.session.font().unwrap();
    let shown = crate::shell::masters::shown_layer(font, t.app.view.tab(), font.glyph("n").unwrap());
    shown.is_some_and(|layer| !layer.info.attrs.coordinates.is_empty())
}

/// Space with a drag moves the view while a drawing tool is on, and nothing of the letter.
#[test]
fn space_moves_the_view_under_a_drawing_tool() {
    for tool in ["v", "p", "o", "r"] {
        let mut t = edit_of(with_text("hno", 300.0));
        key(&mut t, tool, json!({}));
        let (before, done) = (on_screen(&t, 50.0, 500.0), t.app.session.active().unwrap().history.undo.len());
        for i in 1..=2 {
            let from = on_screen(&t, 50.0, 500.0);
            drag_with_space(&mut t, from, from + egui::vec2(40.0, 30.0));
            let by = on_screen(&t, 50.0, 500.0) - before;
            assert!((by - i as f32 * egui::vec2(40.0, 30.0)).length() < 1.0, "{tool}: {by:?}");
        }
        assert_eq!(t.app.session.active().unwrap().history.undo.len(), done, "{tool}");
        assert_eq!(held(&t), "n");
    }
}

#[test]
fn a_weight_of_the_row_goes_to_the_text_one_works_in() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "o"}));
    key(&mut t, "Escape", json!({}));
    chord(&mut t, "2");
    t.frames(4);
    assert!(saved(&mut t, "weight").contains("Bold"));
}

/// The line in use goes along to every number between two weights, also from one such number to the next.
#[test]
fn the_line_in_use_follows_an_axis_between_two_weights() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "o"}));
    key(&mut t, "Escape", json!({}));
    let ends = {
        let doc = std::rc::Rc::clone(t.app.places.as_ref().unwrap().doc.as_ref().unwrap());
        let along = doc.along.unwrap();
        [doc.weights[0].location[along], doc.weights[1].location[along]]
    };
    for part in [0.3, 0.6] {
        let at = (ends[0] + (ends[1] - ends[0]) * part).round();
        let mut places = t.app.places.take().unwrap();
        let to = places.stand_of(&t.app.view.state, false).unwrap().with(places.doc.as_ref().unwrap().along.unwrap(), at);
        places.move_to(&mut t.app, false, to);
        t.app.places = Some(places);
        t.frames(5);
        let state = crate::places::frame::work::whole("edit", t.app.places.as_ref().unwrap().first.made["edit"].as_ref());
        let held = &state["texts"]["texts"][0]["weight"]["at"];
        assert!(held.as_array().unwrap().iter().any(|v| v.as_f64() == Some(at)), "{at}: {held}");
    }
}

/// The first text of a font may lack the letter Edit is opened at.
#[test]
fn edit_opens_at_the_letter_asked_for() {
    let mut t = window();
    go(&mut t, json!({"place": "edit", "tool": "space", "glyph": "H", "fit": false}));
    assert!(found(&mut t, "Left of H").is_some());
}

#[test]
fn a_letter_no_text_has_is_offered_in_a_line_of_its_own() {
    // Small enough for both lines to have their label on the paper.
    let mut t = edit_of(with_text("nn", 100.0));
    go(&mut t, json!({"place": "edit", "glyph": "H", "fit": false}));
    t.frames(4);
    assert_eq!((written(&t), labels(&mut t), held(&t)), (vec!["nn".to_string()], 2, "H".to_string()));
    go(&mut t, json!({"place": "edit", "glyph": "p", "fit": false}));
    t.frames(4);
    assert_eq!((written(&t), labels(&mut t), held(&t)), (vec!["nn".to_string()], 2, "p".to_string()), "the next one takes its place");
    assert!(!saved(&mut t, "offer").contains('p'), "nobody wrote it");
}

/// The word another place shows comes along, also where a text here has the letter; a text that has the word is used.
#[test]
fn a_letter_opened_from_a_word_stands_in_that_word() {
    // Small enough for both lines to have their label on the paper.
    let mut t = edit_of(with_text("nn", 100.0));
    let at = json!({"place": "edit", "glyph": "n", "fit": false, "word": "hon", "item": 2, "weight": 2});
    go(&mut t, at.clone());
    t.frames(6);
    let held = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        (places.glyph_of(&t.app.view.state, false), places.view_of(&t.app.view.state, false).unwrap().weight)
    };
    assert_eq!(held(&t), ("n".into(), 2));
    assert_eq!((written(&t), labels(&mut t)), (vec!["nn".to_string()], 2));
    go(&mut t, at);
    t.frames(6);
    assert_eq!(&*held(&t).0, "n");
    assert_eq!(labels(&mut t), 2, "nothing is offered twice");
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "H"}));
    t.frames(4);
    let texts = written(&t);
    assert!(texts.len() == 2 && texts[0] == "nn" && texts[1].replace('H', "") == "hon", "it is the person's once it is written in: {texts:?}");
}

fn tool(t: &TestApp) -> &'static str {
    t.app.view.tool
}

/// Every tool that draws has its key, also where another button stands for it.
#[test]
fn every_drawing_tool_is_chosen_by_its_key() {
    let mut t = edit();
    for (name, shift, takes) in [
        ("l", false, "lasso"),
        ("s", true, "scale"),
        ("r", true, "rotate"),
        ("c", true, "convert"),
        ("p", false, "draw"),
        ("p", true, "rapid"),
        ("n", false, "pencil"),
        ("n", true, "thickness"),
        ("o", false, "rectangle"),
        ("o", false, "rectangle"),
        ("o", true, "ellipse"),
        ("e", false, "knife"),
        ("e", true, "erase"),
        ("a", false, "annotationText"),
        ("i", false, glyphcraft_tools::hint::ID),
        ("i", true, "higherOrderInterpolation"),
        ("r", false, "measurement"),
        ("v", false, "select"),
    ] {
        key(&mut t, name, json!({"shift": shift}));
        assert_eq!(tool(&t), takes, "{name}, Shift {shift}");
    }
}

/// A click with Zoom comes nearer to the place under the pointer, one with Alt goes away from it.
#[test]
fn a_click_with_zoom_comes_nearer_and_alt_goes_away() {
    let mut t = edit_of(with_text("n", 400.0));
    key(&mut t, "z", json!({}));
    let (a, b) = (on_screen(&t, 100.0, 100.0), on_screen(&t, 300.0, 100.0));
    let wide = |t: &TestApp| on_screen(t, 300.0, 100.0).x - on_screen(t, 100.0, 100.0).x;
    t.ok("ui.click", json!({"x": a.x, "y": a.y}));
    t.frames(4);
    assert!((wide(&t) / (b.x - a.x) - 1.4).abs() < 0.02 && (on_screen(&t, 100.0, 100.0) - a).length() < 1.5, "{}", wide(&t));
    t.ok("ui.click", json!({"x": a.x, "y": a.y, "mods": ["alt"]}));
    t.frames(4);
    assert!((wide(&t) / (b.x - a.x) - 0.98).abs() < 0.02, "{}", wide(&t));
    // On the empty paper too, and n stays selected.
    let (before, paper) = (wide(&t), t.app.view.canvas.rect);
    click(&mut t, paper.right_bottom() - vec2(40.0, 40.0));
    assert!((wide(&t) / before - 1.4).abs() < 0.02, "{}", wide(&t));
    key(&mut t, "v", json!({}));
    assert!(draws(&mut t));
}

/// A letter pressed while something is dragged belongs to the drag: G leaves a measuring guide where the ruler lies, and no
/// letter leads to another tool or place before the pointer is let go.
#[test]
fn a_letter_pressed_during_a_drag_changes_neither_tool_nor_place() {
    for (tools, letter, shift, guides) in
        [("r", Key::G, false, 1), ("r", Key::G, true, 1), ("r", Key::P, false, 0), ("v", Key::G, false, 0), ("v", Key::Num2, false, 0)]
    {
        let mut t = edit_of(with_text("n", 400.0));
        key(&mut t, tools, json!({}));
        let (was, weight) = (tool(&t), t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight);
        // Across the letter, from beside it to beside it.
        let (from, to) = (on_screen(&t, -40.0, 250.0), on_screen(&t, 520.0, 250.0));
        let modifiers = Modifiers { shift, ..Modifiers::NONE };
        let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
        t.frame_with(vec![Event::PointerMoved(from)]);
        t.frame_with(vec![button(from, true)]);
        for part in 1..=4u8 {
            t.frame_with(vec![Event::PointerMoved(from + (to - from) * (f32::from(part) / 4.0))]);
        }
        t.frame_with(vec![Event::Key { key: letter, physical_key: None, pressed: true, repeat: false, modifiers }]);
        t.frames(2);
        t.frame_with(vec![button(to, false)]);
        t.frames(3);
        let places = t.app.places.as_ref().unwrap();
        assert_eq!(
            (places.first.place, tool(&t), places.view_of(&t.app.view.state, false).unwrap().weight),
            ("edit", was, weight),
            "{tools}, {letter:?}"
        );
        let font = t.app.session.font().unwrap();
        let layers = &font.glyph("n").unwrap().layers;
        let there: Vec<_> = layers.iter().flat_map(|l| &l.info.guides).collect();
        assert!(there.len() == guides && there.iter().all(|guide| guide.show_measurement), "{tools}, {letter:?}, Shift {shift}: {there:?}");
    }
}

/// Kern has E for itself, and keeps it; what it leaves alone chooses a tool from there too.
#[test]
fn a_tool_keeps_the_keys_it_shares_with_the_rail() {
    let mut t = edit();
    key(&mut t, "k", json!({}));
    key(&mut t, "e", json!({}));
    assert_eq!(t.app.places.as_ref().unwrap().first.made["edit"].held_tool(), "kern");
    key(&mut t, "s", json!({"shift": true}));
    assert_eq!(tool(&t), "scale");
}

/// A right click on a button opens its other tools; the button shows the one that was chosen until another one is.
#[test]
fn a_button_opens_its_other_tools_and_keeps_the_last_one() {
    let mut t = edit();
    let at = rect(&mut t, "Rectangle").center();
    assert!(found(&mut t, "Ellipse").is_none());
    t.ok("ui.click", json!({"x": at.x, "y": at.y, "button": "right"}));
    t.frames(4);
    press(&mut t, "Ellipse");
    assert_eq!(tool(&t), "ellipse");
    key(&mut t, "v", json!({}));
    assert!(found(&mut t, "Rectangle").is_none(), "the button shows the other one");
    press(&mut t, "Ellipse");
    assert_eq!(tool(&t), "ellipse");
}

/// Tools that are used seldom have a button of their own, and are in the search like all others.
#[test]
fn seldom_used_tools_are_on_the_rail_and_in_the_search() {
    let mut t = edit();
    press(&mut t, "Curve Interpolation");
    assert_eq!(tool(&t), "higherOrderInterpolation");
    key(&mut t, "K", json!({"cmd": true}));
    t.ok("ui.text", json!({"text": "spiro"}));
    t.frames(3);
    key(&mut t, "Enter", json!({}));
    t.frames(3);
    assert_eq!(tool(&t), "spiro");
}

/// An anchor that is not selected must not look as if it were: only a selected one has the color of what one holds.
/// The letter is large, for with little room the others have no name.
#[test]
fn only_a_selected_anchor_has_the_color_of_the_selection() {
    let mut s = with_text("n", 300.0);
    let glyph = s.font().unwrap().glyph("n").unwrap().clone();
    for (name, x) in [("bottom", 100.0), ("top", 300.0)] {
        for layer in glyph.layers.iter().filter(|l| !l.anchors.iter().any(|a| a.name == name)) {
            s.execute("anchor.add", &json!({"glyph": "n", "layer": layer.id, "name": name, "x": x, "y": 450})).unwrap();
        }
    }
    let mut t = edit_of(s);
    assert!(draws(&mut t));
    // `draws` selected everything, the anchors too.
    let mut top = glyphcraft_tools::Selection::default();
    top.anchors.insert("top".into());
    t.app.select(top);
    t.frames(2);
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    paint.textures_delta.clear();
    let has = |name: &str, color: egui::Color32| {
        paint.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(run) if run.galley.text() == name && run.fallback_color == color))
    };
    let look = &LIGHT;
    let painted = || -> Vec<(String, egui::Color32)> {
        let runs = paint.shapes.iter().filter_map(|s| if let egui::Shape::Text(run) = &s.shape { Some(run) } else { None });
        runs.map(|run| (run.galley.text().to_string(), run.fallback_color)).collect()
    };
    let selected = &t.app.view.selected().selection.anchors;
    assert!(has("top", look.hold), "the selected one: {selected:?} at zoom {}, {:?} is not in {:?}", t.app.view.canvas.zoom, look.hold, painted());
    assert!(has("bottom", look.quiet) && !has("bottom", look.hold), "the other one");
}

/// The bar of Rapid Pen has the kind of the next node: chosen it stays, and a held key shows its own as long as it is down.
#[test]
fn the_bar_shows_the_node_the_next_click_adds() {
    let mut t = edit();
    go(&mut t, json!({"place": "edit", "tool": "rapid"}));
    let on = |t: &mut TestApp| -> Vec<String> {
        let all = t.ok("ui.elements", json!({"limit": 1000}));
        let names = ["Curve", "Corner", "Line then curve"];
        let shown = all["elements"].as_array().unwrap().iter().filter(|e| e["toggled"] == true || e["selected"] == true);
        shown.filter_map(|e| e["label"].as_str()).filter(|name| names.contains(name)).map(str::to_string).collect()
    };
    assert_eq!(on(&mut t), ["Curve"]);
    press(&mut t, "Corner");
    assert_eq!(on(&mut t), ["Corner"]);
    go(&mut t, json!({"place": "edit", "tool": "pen"}));
    go(&mut t, json!({"place": "edit", "tool": "rapid"}));
    assert_eq!(on(&mut t), ["Corner"], "it stays");
    assert_eq!(t.app.tools.options.rapid.held(glyphcraft_tools::Modifiers::CMD.with_alt()), glyphcraft_tools::rapid::RapidMode::Tangent);
}

/// Smoothing in the bar of the Pencil changes the line that was drawn, from the way of the hand, until its nodes are touched;
/// the thickness there and with the pens is that of the selected line.
#[test]
fn the_bar_of_the_pencil_changes_the_line_just_drawn() {
    use glyphcraft_engine::model::Path;
    let mut t = edit_of(with_text("n", 400.0));
    key(&mut t, "n", json!({}));
    assert_eq!(tool(&t), "pencil");
    let had = shapes_of(&t, "n").len();
    let line = |t: &TestApp| -> Path {
        let all = shapes_of(t, "n");
        assert_eq!(all.len(), had + 1);
        let Some(Shape::Path(path)) = all.last() else { panic!("{all:?}") };
        path.clone()
    };
    let count = |path: &Path| path.nodes.iter().filter(|n| n.on_curve()).count();
    let way: Vec<egui::Pos2> = (0..=60u8)
        .map(|i| {
            let x = f64::from(i) * 8.0;
            on_screen(&t, x, 300.0 + 90.0 * (x / 60.0).sin() + f64::from(i % 3) * 3.0)
        })
        .collect();
    let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let last = way[way.len() - 1];
    t.frame_with(vec![Event::PointerMoved(way[0])]);
    t.frame_with(vec![button(way[0], true)]);
    for at in &way[1..] {
        t.frame_with(vec![Event::PointerMoved(*at)]);
    }
    t.frame_with(vec![button(last, false)]);
    t.frames(4);

    let set = |t: &mut TestApp, name: &str, to: &str| {
        let id = numbers(t, name).remove(0);
        type_into(t, &id, to);
    };
    let before = steps(&t);
    set(&mut t, "Smoothing", "0");
    let close = line(&t);
    set(&mut t, "Smoothing", "90");
    let calm = line(&t);
    assert!(count(&calm) < count(&close), "{} and {} nodes", count(&calm), count(&close));
    assert_eq!((steps(&t), calm.nodes[0].point()), (before + 2, close.nodes[0].point()));
    set(&mut t, "Smoothing", "0");
    assert_eq!(line(&t).nodes, close.nodes, "from the way of the hand, not from the calm line");

    // The line has no stroke: the number is for the next one.
    let width = |t: &TestApp| line(t).info.attrs.stroke_width.clone();
    set(&mut t, "Stroke thickness", "24");
    assert_eq!((width(&t), t.app.tools.options.pencil_stroke), (None, 24.0));

    // With a stroke, the number is that of the line and of the next one.
    let layer = t.app.session.font().unwrap().glyph("n").unwrap().layers[0].id.clone();
    let give = json!({"glyph": "n", "layer": layer, "shapes": [had], "width": 30});
    t.ok("engine.execute", json!({"command": "path.setStroke", "params": give}));
    t.frames(4);
    assert_eq!(t.app.tools.options.pencil_stroke, 30.0);
    set(&mut t, "Stroke thickness", "36");
    assert_eq!(width(&t), Some(glyphcraft_engine::model::Dimension::Number(36.0)));
    assert_eq!((line(&t).nodes, t.app.tools.options.pencil_stroke), (close.nodes.clone(), 36.0));

    // The bar of a pen has the same field.
    key(&mut t, "p", json!({}));
    assert_eq!(tool(&t), "draw");
    set(&mut t, "Stroke thickness", "50");
    assert_eq!((width(&t), t.app.tools.options.stroke), (Some(glyphcraft_engine::model::Dimension::Number(50.0)), 50.0));
    key(&mut t, "n", json!({}));

    // A node that was moved ends it: the smoothing is for the next line again.
    let move_one = json!({"glyph": "n", "layer": layer, "points": [[had, 0]], "dx": 5, "dy": 0});
    t.ok("engine.execute", json!({"command": "selection.move", "params": move_one}));
    t.frames(4);
    let moved = line(&t);
    set(&mut t, "Smoothing", "90");
    assert_eq!((line(&t).nodes, t.app.tools.options.smoothing), (moved.nodes, 90.0));

    // The next line has a stroke from the start, and it is the one that is selected then.
    let next: Vec<egui::Pos2> = (0..=20u8).map(|i| on_screen(&t, f64::from(i) * 20.0, 100.0 + f64::from(i % 4) * 9.0)).collect();
    t.frame_with(vec![Event::PointerMoved(next[0])]);
    t.frame_with(vec![button(next[0], true)]);
    for at in &next[1..] {
        t.frame_with(vec![Event::PointerMoved(*at)]);
    }
    t.frame_with(vec![button(next[next.len() - 1], false)]);
    t.frames(4);
    set(&mut t, "Stroke thickness", "70");
    let widths: Vec<_> =
        shapes_of(&t, "n")[had..].iter().map(|s| if let Shape::Path(p) = s { p.info.attrs.stroke_width.clone() } else { None }).collect();
    let wide = |w: f64| Some(glyphcraft_engine::model::Dimension::Number(w));
    assert_eq!(widths, [wide(50.0), wide(70.0)]);
}

/// The canvas that draws the held letter covers the paper: the others are painted on it, once.
#[test]
fn the_other_letters_show_while_one_is_drawn() {
    let mut t = edit_of(with_text("hnh", 200.0));
    assert!(draws(&mut t));
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    // Nobody draws this frame; egui wants to be told that its textures are not needed.
    paint.textures_delta.clear();
    let paper = t.app.view.canvas.rect.shrink(20.0);
    let covers = |s: &egui::Shape| matches!(s, egui::Shape::Rect(r) if r.fill.is_opaque() && r.rect.contains_rect(paper));
    let shapes: Vec<_> = paint.shapes.iter().map(|s| &s.shape).collect();
    let ground = shapes.iter().rposition(|s| covers(s)).unwrap();
    let origin = {
        let top = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
        crate::canvas::camera::Camera::new(t.app.view.canvas, top).to_screen(Point::new(0.0, 0.0))
    };
    let letters = |shapes: &[&egui::Shape]| -> Vec<Rect> {
        let meshes = shapes.iter().filter(|s| matches!(s, egui::Shape::Mesh(_))).map(|s| s.visual_bounding_rect());
        meshes.filter(|r| paper.contains_rect(*r) && r.height() > 20.0).collect()
    };
    let shown = letters(&shapes[ground..]);
    assert!(shown.iter().any(|r| r.right() < origin.x + 5.0), "the h before it: {shown:?} {origin:?}");
    assert!(shown.iter().any(|r| r.left() > origin.x + 5.0), "the h after it: {shown:?} {origin:?}");
    assert!(letters(&shapes[..ground]).is_empty(), "nothing is painted under the canvas");
}

/// The hints one sets show on the letter while the tool is on, and no longer than that; Escape goes back to Select.
#[test]
fn postscript_hints_show_while_one_sets_them() {
    let mut t = edit();
    assert!(!t.app.view.display.hints);
    key(&mut t, "i", json!({}));
    press(&mut t, "Vertical stem");
    assert_eq!(t.app.tools.options.hint, glyphcraft_tools::options::Hint::Vertical);
    t.ok("engine.execute", json!({"command": "hint.ps.addHorizontalHint", "params": {"glyph": "n", "origin": 0, "size": 80}}));
    t.frames(3);
    assert!(t.app.view.display.hints);
    assert_eq!(t.app.models.hint_canvas.ps.hints.len(), 1);
    key(&mut t, "Escape", json!({}));
    let slot = &t.app.places.as_ref().unwrap().first;
    assert_eq!((slot.place, slot.made["edit"].held_tool()), ("edit", "select"));
    assert!(!t.app.view.display.hints);
}

/// TrueType instructions go to the selected points, and stay the choice of the tool.
#[test]
fn truetype_instructions_go_to_the_selected_points() {
    let mut t = edit();
    key(&mut t, "i", json!({}));
    press(&mut t, "TrueType");
    assert_eq!(tool(&t), "trueTypeInstructor");
    let rendering = rect(&mut t, "Rendering");
    assert!(rendering.right() <= 1280.0, "inside the panel: {rendering:?}");
    t.app.select(glyphcraft_tools::Selection::from_items([glyphcraft_tools::Item::Point(0, 0)]));
    t.frames(2);
    press(&mut t, "Snap");
    let font = t.app.session.font().unwrap();
    assert_eq!(glyphcraft_engine::hinting::tt_instructions(&font.glyph("n").unwrap().layers[0]).unwrap().len(), 1);
    key(&mut t, "Escape", json!({}));
    assert_eq!(tool(&t), "select");
    key(&mut t, "i", json!({}));
    assert_eq!(tool(&t), "trueTypeInstructor");
}

/// Note comes back with the kind of note that was made last.
#[test]
fn a_note_is_chosen_in_the_options_row() {
    let mut t = edit();
    key(&mut t, "a", json!({}));
    assert_eq!(tool(&t), "annotationText");
    press(&mut t, "Arrow");
    key(&mut t, "v", json!({}));
    key(&mut t, "a", json!({}));
    assert_eq!(tool(&t), "annotationArrow");
}

#[test]
fn the_size_of_a_pixel_is_typed_beside_its_tool() {
    let mut t = edit();
    // It has no key of its own.
    go(&mut t, json!({"place": "edit", "tool": "pixel"}));
    enter(&mut t, "Pixel size", "50");
    assert_eq!(t.app.session.font().unwrap().info.settings.grid_length, Some(50.0));
}

/// The eye stays open while one turns several things on.
#[test]
fn the_eye_turns_things_on_the_canvas_on_and_off() {
    let mut t = edit();
    press(&mut t, "Show on Canvas");
    press(&mut t, "Curvature");
    assert!(t.app.session.view_switches().curvature);
    press(&mut t, "Curvature");
    assert!(!t.app.session.view_switches().curvature);
    assert!(steps(&t) == steps(&edit()), "what shows is no change of the font");

    let open = |t: &mut TestApp| found(t, "Tension lines").is_some();
    assert!(open(&mut t));
    key(&mut t, "Escape", json!({}));
    let place = t.app.places.as_ref().unwrap().first.place;
    assert!(!open(&mut t) && place == "edit", "Escape closes the list and does nothing else");
    press(&mut t, "Show on Canvas");
    assert!(open(&mut t));
}

/// The buttons at the right end are those of every tool.
#[test]
fn the_bar_ends_with_the_same_buttons_for_every_tool() {
    let mut t = edit();
    let at = rect(&mut t, "Snap to Outlines");
    press(&mut t, "Snap to Outlines");
    assert!(!t.app.tools.options.snap);
    for tool in ["pen", "eraser", "text", "space", "hand"] {
        go(&mut t, json!({"place": "edit", "tool": tool}));
        t.frames(3);
        assert_eq!(rect(&mut t, "Snap to Outlines"), at, "{tool}");
    }
}

/// Off, Snap to Grid leaves what one draws where the pointer is; the grid of the font stays as it was, and so does its Undo.
/// The rectangle has the corners the bar says.
#[test]
fn snap_to_grid_is_a_setting_of_the_window() {
    let mut t = edit_of(with_text("n", 400.0));
    t.ok("engine.execute", json!({"command": "font.settings.set", "params": {"gridSpacing": 50}}));
    go(&mut t, json!({"place": "edit", "tool": "rectangle"}));
    enter(&mut t, "Corner radius", "50");
    press(&mut t, "Snap to Outlines");
    let drawn = |t: &mut TestApp| {
        let (from, to) = (on_screen(t, 33.0, 720.0), on_screen(t, 377.0, 963.0));
        drag(t, egui::PointerButton::Primary, from, to);
        let font = t.app.session.font().unwrap();
        let Some(Shape::Path(path)) = font.glyph("n").unwrap().layers[0].shapes.last() else { panic!("no path") };
        assert!(path.nodes.len() > 4, "round corners");
        path.nodes.iter().filter(|n| n.on_curve()).all(|n| n.x % 50.0 == 0.0 && n.y % 50.0 == 0.0)
    };
    assert!(drawn(&mut t), "on the grid");
    let before = steps(&t);
    press(&mut t, "Snap to Grid");
    assert!(steps(&t) == before && !drawn(&mut t), "where the pointer is");
    assert_eq!(t.app.session.font().unwrap().info.settings.grid_length, Some(50.0));
    press(&mut t, "Snap to Grid");
    assert!(drawn(&mut t), "on the grid again");
}

/// The button that turns the up and down keys along the italic angle is there only in a master that has one.
#[test]
fn a_slanted_master_has_a_button_for_moving_along_its_slant() {
    let mut t = edit();
    assert!(found(&mut t, "Move Along Slant").is_none());
    let master = t.app.session.font().unwrap().masters[0].id.clone();
    t.app.session.edit("lean", |font| Ok(font.set_metric_pos(&master, glyphcraft_model::metric::ITALIC_ANGLE, 12.0)?)).unwrap();
    t.frames(3);
    let on = |t: &TestApp| t.app.session.settings().get_bool("editing.moveAlongSlant");
    press(&mut t, "Move Along Slant");
    assert_eq!(on(&t), Some(true));
    press(&mut t, "Move Along Slant");
    assert_eq!(on(&t), Some(false));
}

/// The menu calls a switch what the eye calls it, and has no rows for tabs, which this window lacks.
#[test]
fn the_view_menu_says_what_the_eye_says() {
    let mut t = edit();
    let bar = |t: &mut TestApp| t.ok("ui.menu.list", json!({})).to_string();
    let shown = bar(&mut t);
    assert!(shown.contains("\"Anchors\"") && !shown.contains("\"Show Anchors\""));
    for id in super::shows::IDLE_ROWS {
        assert!(!shown.contains(&format!("\"{id}\"")), "{id}");
    }
    t.ok("engine.execute", json!({"command": "window.newWindow", "params": {"on": false}}));
    t.frames(3);
    let old = bar(&mut t);
    assert!(old.contains("\"Show Anchors\"") && old.contains("\"view.newTab\""));
}

/// Typing goes on in view, however long the line gets, also after a click at its end; the view stays while one scrolls.
#[test]
fn the_view_goes_with_the_caret() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    key(&mut t, "End", json!({}));
    t.ok("ui.text", json!({"text": "honohonohonohonohonohono"}));
    t.frames(6);
    // The held letter is the one before the caret; Select opens it where it stands.
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    let (_, left, right) = stands(&t);
    assert!(left > 0.0 && right < 1.0, "{left} to {right}");
}

/// Also from line to line, when one line is higher than the paper.
#[test]
fn the_view_goes_with_the_caret_to_the_next_line_of_large_letters() {
    let mut t = edit_of(with_text("n", 1500.0));
    key(&mut t, "t", json!({}));
    key(&mut t, "End", json!({}));
    for _ in 0..2 {
        key(&mut t, "Enter", json!({}));
        t.ok("ui.text", json!({"text": "o"}));
    }
    t.frames(6);
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!(held(&t), "o");
    let top = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
    let view = t.app.view.canvas;
    let baseline = crate::canvas::camera::Camera::new(view, top).to_screen(Point::ZERO).y;
    assert!(view.rect.y_range().contains(baseline), "{baseline} in {:?}", view.rect);
}

/// A letter that the features of the font take apart or give another form opens as itself.
#[test]
fn a_letter_asked_for_opens_also_when_the_font_makes_another_of_it() {
    let mut s = font();
    s.execute("glyph.newGlyph", &json!({"name": "H.alt"})).unwrap();
    s.execute("font.features.addFeature", &json!({"tag": "ccmp", "automatic": false, "code": "sub H by H.alt;"})).unwrap();
    let mut t = edit_of(s);
    go(&mut t, json!({"place": "edit", "glyph": "H", "fit": false}));
    t.frames(8);
    assert_eq!(held(&t), "H");
}

/// The numbers at the strokes stand side by side where the strokes are close together, and leave a small letter alone.
#[test]
fn the_numbers_of_two_stems_never_cover_each_other_or_a_small_letter() {
    let stems = |size: f32| {
        let mut s = with_text("nin", size);
        for master in masters(&s) {
            for x in [100, 180] {
                let stem = json!({"glyph": "i", "layer": master, "x": x, "y": 0, "width": 40, "height": 500});
                s.execute("path.addRectangle", &stem).unwrap();
            }
        }
        s.execute("glyph.setUnicodes", &json!({"glyphs": ["i"], "unicodes": ["0069"]})).unwrap();
        let mut t = edit_of(s);
        go(&mut t, json!({"place": "edit", "glyph": "i", "fit": false}));
        press(&mut t, "Show Stems");
        t.frames(6);
        assert_eq!(held(&t), "i");
        [found(&mut t, "First stem"), found(&mut t, "Last stem")]
    };
    assert_eq!(stems(150.0), [None, None]);
    let [Some(first), Some(last)] = stems(400.0) else { panic!("both have a number") };
    assert!(first.right() < last.left(), "{first:?} {last:?}");
}

/// The numbers under a letter take the click under a tool that draws, too: the width is typed and no shape begins.
#[test]
fn a_number_under_the_letter_is_typed_whatever_tool_is_on() {
    for name in ["v", "o", "p"] {
        let mut t = edit_of(with_text("n", 200.0));
        show(&mut t, "view.showInfo");
        key(&mut t, name, json!({}));
        let before = steps(&t);
        // It is called by its value too. Properties and the options bar have a width of their own.
        let (foot, paper) = (on_screen(&t, 0.0, 0.0).y, t.app.view.canvas.rect);
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let at = |e: &Value| {
            let [left, top, right, bottom] = [0, 1, 2, 3].map(|i| e["rect"][i].as_f64().unwrap() as f32);
            pos2((left + right) / 2.0, (top + bottom) / 2.0)
        };
        let mut under = all["elements"].as_array().unwrap().iter().filter(|e| e["label"].as_str().is_some_and(|n| n.starts_with("Width "))).map(at);
        let number = under.find(|at| paper.contains(*at) && at.y > foot).unwrap_or_else(|| panic!("it stands under the letter"));
        click(&mut t, number);
        chord(&mut t, "a");
        t.ok("ui.text", json!({"text": "600"}));
        key(&mut t, "Return", json!({}));
        t.frames(3);
        assert_eq!((sides(&t, "n", 0), steps(&t)), ((50.0, 600.0), before + 1), "{name}");
    }
}

/// Tab writes the number under the letter that is typed and goes to the next one, with Shift to the one before, around the
/// three; Escape alone drops what was typed.
#[test]
fn tab_writes_a_number_under_the_letter_and_goes_to_the_next() {
    let mut t = edit_of(with_text("n", 400.0));
    show(&mut t, "view.showInfo");
    let before = steps(&t);
    let number = rect(&mut t, "Left side").center();
    click(&mut t, number);
    for (text, end, shift, then) in [
        ("70", "Tab", false, (70.0, 500.0)),
        ("600", "Tab", false, (70.0, 600.0)),
        ("44", "Tab", false, (70.0, 514.0)),
        ("60", "Tab", true, (60.0, 504.0)),
        ("54", "Tab", true, (60.0, 514.0)),
        ("99", "Escape", false, (60.0, 514.0)),
    ] {
        t.ok("ui.text", json!({"text": text}));
        key(&mut t, end, json!({"shift": shift}));
        t.frames(4);
        assert_eq!(sides(&t, "n", 0), then, "{text} {end}");
    }
    assert_eq!(steps(&t), before + 5);
}

/// The numbers under a letter made of parts are taken as those of any other.
#[test]
fn a_number_under_a_letter_made_of_parts_is_taken() {
    let mut s = font();
    s.execute("glyph.newGlyph", &json!({"name": "nmod"})).unwrap();
    s.execute("glyph.addComponentAllMasters", &json!({"glyph": "nmod", "component": "n"})).unwrap();
    let mut t = opened(s, json!({"place": "edit", "glyph": "nmod", "fit": false}));
    show(&mut t, "view.showInfo");
    for (field, text, then) in [("Left side", "55", (55.0, 485.0)), ("Right side", "40", (55.0, 495.0)), ("Width", "500", (55.0, 500.0))] {
        let number = rect(&mut t, field).center();
        click(&mut t, number);
        t.ok("ui.text", json!({"text": text}));
        key(&mut t, "Return", json!({}));
        t.frames(4);
        assert_eq!(sides(&t, "nmod", 0), then, "{field}");
    }
}

/// A click with the pen on an outline adds a point there, in every weight, and begins no path.
#[test]
fn a_pen_click_on_the_outline_adds_a_point_in_every_weight() {
    let mut t = edit_of(with_text("n", 400.0));
    let nodes = |t: &TestApp| -> Vec<Vec<usize>> {
        let glyph = t.app.session.font().unwrap().glyph("n").unwrap();
        let count = |shape: &Shape| if let Shape::Path(path) = shape { Some(path.nodes.len()) } else { None };
        glyph.layers.iter().map(|layer| layer.shapes.iter().filter_map(count).collect()).collect()
    };
    assert_eq!(nodes(&t), [vec![4], vec![4]]);
    let before = steps(&t);
    key(&mut t, "p", json!({}));
    let at = on_screen(&t, 250.0, 500.0);
    click(&mut t, at);
    assert_eq!((nodes(&t), steps(&t)), (vec![vec![5], vec![5]], before + 1));
    chord(&mut t, "z");
    assert_eq!(nodes(&t), [vec![4], vec![4]]);
}

/// Each way to add to the held letter by hand, with "Change every weight" on and off: on, the shape stands in every weight
/// that had the same shapes, also in a letter that is empty, and the bottom line names the weight that had others; off, in
/// the held weight. Each is one undo, and so is each point of the pen.
#[test]
fn what_one_adds_goes_to_every_weight_while_the_switch_is_on() {
    type Shapes = Vec<Vec<(f64, f64)>>;
    let shapes = |t: &TestApp, glyph: &str| -> [Shapes; 2] {
        let glyph = t.app.session.font().unwrap().glyph(glyph).unwrap();
        let points = |shape: &Shape| if let Shape::Path(path) = shape { path.nodes.iter().map(|n| (n.x, n.y)).collect() } else { Vec::new() };
        ["m01", "m02"].map(|w| glyph.layers.iter().find(|l| l.id == w).unwrap().shapes.iter().map(points).collect())
    };
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0H50V50H0Z"/></svg>"#;
    for on in [true, false] {
        for (glyph, matches) in [("q", true), ("n", true), ("o", false)] {
            let mut s = font();
            s.execute("glyph.setUnicodes", &json!({"glyphs": ["q"], "unicodes": ["0071"]})).unwrap();
            assert_eq!(masters(&s), ["m01", "m02"]);
            // n is wider in Bold, and o has a point more there.
            s.execute("selection.move", &json!({"glyph": "n", "layer": "m02", "points": [[0, 1], [0, 2]], "dx": 40, "dy": 0})).unwrap();
            s.execute("path.insertNode", &json!({"glyph": "o", "layer": "m02", "segment": [0, 1]})).unwrap();
            let mut t = opened(noted(s, "nqo", 300.0), json!({"place": "edit", "glyph": glyph, "fit": false}));
            t.ok("engine.execute", json!({"command": "edit.toggleMatchWhenEditing", "params": {"on": on}}));
            t.frames(2);
            assert_eq!(held(&t), glyph);
            for way in ["rectangle", "ellipse", "pencil", "paste", "pen"] {
                let (start, before) = (steps(&t), shapes(&t, glyph));
                let (from, to) = (on_screen(&t, 150.0, 100.0), on_screen(&t, 300.0, 300.0));
                match way {
                    "rectangle" | "ellipse" | "pencil" => {
                        let (name, shift) = if way == "pencil" { ("n", false) } else { ("o", way == "ellipse") };
                        if way == "rectangle" {
                            key(&mut t, "v", json!({}));
                        }
                        key(&mut t, name, json!({"shift": shift}));
                        assert_eq!(tool(&t), way);
                        drag(&mut t, egui::PointerButton::Primary, from, to);
                    }
                    "paste" => {
                        crate::app::clipboard::paste(&mut t.app, svg, crate::app::clipboard::PasteKind::Paste);
                        t.frames(3);
                    }
                    _ => {
                        key(&mut t, "p", json!({}));
                        click(&mut t, from);
                        let first = shapes(&t, glyph);
                        assert_eq!(first[1].len() > before[1].len(), on && matches, "the first point, in {glyph}, the switch {on}");
                        click(&mut t, to);
                    }
                }
                let (after, case) = (shapes(&t, glyph), format!("{way} in {glyph}, the switch {on}: {}", t.app.status));
                assert_eq!(after[0].len(), before[0].len() + 1, "{case}");
                if on && matches {
                    let (stood, added) = after[1].split_at(before[1].len());
                    assert_eq!((stood, added), (before[1].as_slice(), &after[0][before[0].len()..]), "{case}");
                } else {
                    assert_eq!(after[1], before[1], "{case}");
                }
                assert_eq!(t.app.status.starts_with("Not changed: Bold"), on && !matches, "{case}");
                let count = if way == "pen" { 2 } else { 1 };
                assert_eq!(steps(&t), start + count, "{case}");
                for _ in 0..count {
                    chord(&mut t, "z");
                }
                assert_eq!(shapes(&t, glyph), before, "{case}");
                t.app.status.clear();
            }
        }
    }
}

/// Show All Masters leaves the word as it is: the weights of the held letter stand over it, each with its name, and the
/// one that is held is drawn in its own weight.
#[test]
fn all_masters_stand_over_the_word_which_stays() {
    let mut t = edit_of(with_text("noh", 200.0));
    show(&mut t, "view.showInfo");
    go(&mut t, json!({"place": "edit", "glyph": "o", "fit": false}));
    t.frames(4);
    let paper = |t: &TestApp| t.app.view.canvas.rect;
    let named = |t: &TestApp| {
        let texts = t.frames.texts();
        ["Regular", "Bold"].map(|name| texts.iter().filter(|run| run.text == name && paper(t).contains(run.rect.center())).count())
    };
    let before = steps(&t);
    assert_eq!(named(&t), [1, 0], "the label of the word");
    t.ok("engine.execute", json!({"command": "edit.showAllMasters", "params": {}}));
    t.frames(8);
    assert_eq!((written(&t), held(&t), steps(&t)), (vec!["noh".to_string()], "o".to_string(), before));
    let weight = t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight;
    // The two lines fill the paper, and their label has no name for two weights.
    assert_eq!(named(&t), [1, 1], "each line has its name");
    assert_eq!((held(&t).as_str(), weight), ("o", 0));

    // The numbers of the held letter end above the line of the next weight.
    let numbers = rect(&mut t, "Width 490");
    let paper = paper(&t);
    let bold = t.frames.texts().iter().find(|run| run.text == "Bold" && paper.contains(run.rect.center())).unwrap().rect;
    let up = |t: &TestApp, y: f64| on_screen(t, 0.0, 0.0).y - on_screen(t, 0.0, y).y;
    let ascender = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
    // The name of a weight stands a quarter of the em over its baseline.
    let next = bold.center().y + up(&t, 250.0) - up(&t, ascender);
    assert!(numbers.bottom() <= next, "{numbers:?} {next}");
    press(&mut t, "Delete Line");
    assert_eq!((written(&t), held(&t), labels(&mut t)), (vec!["noh".to_string()], "o".to_string(), 1));
    let bad = json!({"command": "edit.showAllMasters", "params": {"glyph": "nothing"}});
    assert!(t.error("engine.execute", bad).contains("nothing"), "a letter the font lacks");
}

/// A part of a letter opens as itself, also where the text joins it with the letter before it.
#[test]
fn an_accent_opens_from_the_letter_that_has_it() {
    let mut t = opened(crate::places::testing::font_of(&[0x6E, 0x301, 0x144], &[]), json!({"place": "edit", "glyph": "uni0144"}));
    t.frames(4);
    assert_eq!(held(&t), "uni0144");
    t.ok("engine.execute", json!({"command": "component.editBaseGlyph", "params": {"glyph": "uni0301"}}));
    t.frames(8);
    assert_eq!(held(&t), "uni0301");
}

/// The letter held in Glyphs opens, though the font's text begins here with letters of its own.
#[test]
fn the_letter_held_in_glyphs_opens_in_a_font_that_is_new_here() {
    let mut t = window();
    go(&mut t, json!({"place": "glyphs", "glyph": "H"}));
    go(&mut t, json!({"place": "edit"}));
    t.frames(6);
    assert_eq!(held(&t), "H");
}

/// Undo and Redo bring the drawing they change; one that shows stays where it is, and so does the held letter.
#[test]
fn undo_shows_what_it_changes() {
    let mut t = edit_of(with_text("no", 200.0));
    let bar = |glyph: &str, layer: &str| json!({"command": "path.addRectangle", "params": {"glyph": glyph, "layer": layer, "x": 0, "y": 600, "width": 50, "height": 50}});
    let master = |t: &TestApp| {
        let places = t.app.places.as_ref().unwrap();
        places.view_of(&t.app.view.state, false).unwrap().weight().unwrap().drawn.clone()
    };
    let light = masters(&t.app.session)[0].clone();
    t.ok("engine.execute", bar("o", &light));
    t.frames(3);
    chord(&mut t, "z");
    t.frames(6);
    assert_eq!(held(&t), "n", "o stands beside it");

    t.ok("engine.execute", bar("H", "m02"));
    t.frames(3);
    chord(&mut t, "z");
    t.frames(6);
    assert_eq!((held(&t), master(&t)), ("H".to_string(), Some("m02".to_string())));
}

/// Where a point of the held letter stands on the screen.
fn on_screen(t: &TestApp, x: f64, y: f64) -> egui::Pos2 {
    let top = t.app.models.canvas.glyph.as_ref().unwrap().ascender;
    crate::canvas::camera::Camera::new(t.app.view.canvas, top).to_screen(Point::new(x, y))
}

fn click(t: &mut TestApp, at: egui::Pos2) {
    t.ok("ui.click", json!({"x": at.x, "y": at.y}));
    t.frames(4);
}

/// Escape lets go of the points, then of the letter, and stays in Edit; a press on a letter opens it.
#[test]
fn escape_lets_go_and_stays() {
    let mut t = edit_of(with_text("n", 400.0));
    let middle = on_screen(&t, 250.0, 250.0);
    chord(&mut t, "a");
    assert!(!t.app.view.selected().selection.is_empty());
    key(&mut t, "Escape", json!({}));
    assert!(t.app.view.selected().selection.is_empty());
    assert!(draws(&mut t), "the letter is still open");
    for _ in 0..4 {
        key(&mut t, "Escape", json!({}));
    }
    t.frames(3);
    assert_eq!(t.app.places.as_ref().unwrap().first.place, "edit");
    // Layers offers the glyph one let go of. Select All would select it again.
    assert!(found(&mut t, "Edit n").is_some());
    click(&mut t, middle);
    assert!(found(&mut t, "Edit n").is_none() && draws(&mut t));
}

/// With Select, Escape lets go of the letter and takes no line away.
#[test]
fn escape_takes_no_line_away() {
    let mut t = edit_of(with_text("no", 100.0));
    go(&mut t, json!({"place": "edit", "glyph": "H", "fit": false}));
    t.frames(4);
    assert_eq!(labels(&mut t), 2);
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!((written(&t), labels(&mut t)), (vec!["no".to_string()], 2));
}

/// The numbers under the held letter go out of sight with it, above and below.
#[test]
fn the_numbers_go_with_a_letter_that_is_out_of_sight() {
    // The view stops where half the paper is empty: more lines on the side the letter goes away from.
    for (text, by) in [(format!("n{}", "\nh".repeat(20)), -3000.0), (format!("{}n", "h\n".repeat(20)), 3000.0)] {
        let mut t = edit_of(with_text(&text, 200.0));
        show(&mut t, "view.showInfo");
        assert!(found(&mut t, "Width 480").is_some());
        let at = on_screen(&t, 250.0, 250.0);
        swipe(&mut t, at, vec2(0.0, by));
        t.frames(3);
        assert!(found(&mut t, "Width 480").is_none(), "scrolled by {by}");
    }
}

/// While a tool draws, one scrolls along a line as far as with any other tool, and not only to the end of the held letter.
#[test]
fn one_scrolls_on_past_the_held_letter_while_a_tool_draws() {
    for hand in [false, true] {
        let mut t = edit_of(with_text(&"n".repeat(20), 200.0));
        show(&mut t, "view.showInfo");
        assert!(found(&mut t, "Width 480").is_some());
        let paper = t.app.view.canvas.rect;
        let by = vec2(60.0 - paper.width(), 0.0);
        let from = pos2(paper.right() - 20.0, paper.bottom() - 40.0);
        let (first, second) = (on_screen(&t, 250.0, 250.0), on_screen(&t, 730.0, 250.0));
        if hand {
            drag_with_space(&mut t, from, from + by);
        } else {
            swipe(&mut t, from, by);
        }
        t.frames(3);
        assert!(found(&mut t, "Width 480").is_none(), "by hand: {hand}");
        if !hand {
            // The letter that stands in the middle now opens where it stands.
            let step = second.x - first.x;
            let nth = ((paper.center().x - by.x - first.x) / step).round();
            let at = pos2(first.x + nth * step + by.x, first.y);
            click(&mut t, at);
            assert!((on_screen(&t, 250.0, 250.0) - at).length() < 3.0);
        }
    }
}

/// While a letter is open, a click in the room of another one opens that, on its black or in its white, with points selected
/// or without. In the room of the open one, and on what belongs to it, it stays.
#[test]
fn a_click_in_the_room_of_another_letter_opens_it() {
    // n is 480 wide with its black from 50 to 450; the black of o goes from 40 to 460 in its room.
    for (what, x, y, points, then) in [
        ("the white of o before its black", 500.0, 250.0, false, "o"),
        ("the white of o over its black", 700.0, 600.0, false, "o"),
        ("the same with points selected", 700.0, 600.0, true, "o"),
        ("the black of o", 700.0, 250.0, true, "o"),
        ("the white of n", 470.0, 250.0, true, "n"),
        ("the black of n", 250.0, 250.0, false, "n"),
    ] {
        let mut t = edit_of(with_text("no", 400.0));
        if points {
            chord(&mut t, "a");
            assert!(!t.app.view.selected().selection.is_empty(), "{what}");
        }
        let at = on_screen(&t, x, y);
        click(&mut t, at);
        assert_eq!(held(&t), then, "{what}");
    }
}

/// What belongs to the open letter keeps a click and a double click also in the room of another one: a node, a side, a guide.
#[test]
fn what_belongs_to_the_open_letter_goes_before_the_room_of_another() {
    // n is 300 wide and its black goes to 450, into the room of o, whose black goes from 340 to 760.
    for (what, x, y, then) in [
        ("a node of n", 450.0, 500.0, "n"),
        ("a side of n", 450.0, 250.0, "n"),
        ("a guide of n", 600.0, 650.0, "n"),
        ("the white beside them", 600.0, 575.0, "o"),
        ("the black of o", 700.0, 250.0, "o"),
    ] {
        for count in [1, 2] {
            let mut s = with_text("no", 400.0);
            s.execute("spacing.setWidth", &json!({"glyphs": ["n"], "value": 300})).unwrap();
            s.execute("guide.add", &json!({"glyph": "n", "x": 0, "y": 650, "angle": 0})).unwrap();
            let mut t = edit_of(s);
            let at = on_screen(&t, x, y);
            t.ok("ui.click", json!({"x": at.x, "y": at.y, "count": count}));
            t.frames(4);
            assert_eq!(held(&t), then, "{what}, clicks: {count}");
        }
    }
}

/// Only a plain click of Select opens the letter whose white it is on: not a drag, however short, not one with Shift or Cmd,
/// and not one of Lasso. A double click does.
#[test]
fn a_drag_and_a_click_with_a_key_in_the_white_of_another_letter_leave_it() {
    let away = |by: f32| move |t: &mut TestApp, at: egui::Pos2| drag(t, egui::PointerButton::Primary, at, at + vec2(by, 0.0));
    let with = |params: Value| {
        move |t: &mut TestApp, at: egui::Pos2| {
            let mut params = params.clone();
            (params["x"], params["y"]) = (json!(at.x), json!(at.y));
            t.ok("ui.click", params);
            t.frames(4);
        }
    };
    let lasso = |t: &mut TestApp, at: egui::Pos2| {
        key(t, "l", json!({}));
        click(t, at);
    };
    type Way<'a> = &'a dyn Fn(&mut TestApp, egui::Pos2);
    let ways: [(&str, Way, &str); 8] = [
        ("a hand that shakes", &away(1.0), "o"),
        ("a drag of 4 points", &away(4.0), "n"),
        ("a drag of 5 points", &away(5.0), "n"),
        ("a long drag", &away(60.0), "n"),
        ("Shift", &with(json!({"mods": ["shift"]})), "n"),
        ("Cmd", &with(json!({"mods": ["cmd"]})), "n"),
        ("Lasso", &lasso, "n"),
        ("a double click", &with(json!({"count": 2})), "o"),
    ];
    for (what, does, then) in ways {
        let mut t = edit_of(with_text("no", 400.0));
        let at = on_screen(&t, 700.0, 600.0);
        does(&mut t, at);
        t.frames(4);
        assert_eq!(held(&t), then, "{what}");
    }
}

/// A press on the black of a letter opens it also when the hand moves before it lets go, up to where the window sees a drag.
#[test]
fn a_shaky_click_opens_the_letter_whose_black_it_is_on() {
    // The black of o begins at 520, and 5 units are 2 points.
    for (what, x, by, then) in
        [("in the black", 730.0, 4.0, "o"), ("from the black into the white", 525.0, -4.0, "o"), ("from the white into the black", 515.0, 4.0, "n")]
    {
        let mut t = edit_of(with_text("no", 400.0));
        let at = on_screen(&t, x, 250.0);
        drag(&mut t, egui::PointerButton::Primary, at, at + vec2(by, 0.0));
        t.frames(4);
        assert_eq!(held(&t), then, "{what}");
    }
}

/// The room of a letter opens it wherever the letter stands: a second time in the line, in another line, or with nothing drawn.
#[test]
fn the_white_opens_the_same_letter_again_one_of_another_line_and_a_space() {
    let mut t = edit_of(with_text("nn", 400.0));
    let (at, second) = (on_screen(&t, 720.0, 600.0), on_screen(&t, 480.0, 0.0));
    click(&mut t, at);
    assert_eq!(held(&t), "n");
    assert!((on_screen(&t, 0.0, 0.0) - second).length() < 3.0, "the second n is open");

    // The lines are at least an em apart; the black of o begins at 40.
    let mut t = edit_of(with_text("n\no", 200.0));
    let at = on_screen(&t, 20.0, -750.0);
    click(&mut t, at);
    assert_eq!(held(&t), "o", "a line below");

    let mut s = with_text("n o", 400.0);
    s.edit("a space", |font| {
        let mut layers = font.glyph("n").map(|n| n.layers.clone()).unwrap_or_default();
        for layer in &mut layers {
            (layer.shapes, layer.width) = (Vec::new(), 300.0);
        }
        font.glyph_mut("space")?.layers = layers;
        Ok(())
    })
    .unwrap();
    s.execute("glyph.setUnicodes", &json!({"glyphs": ["space"], "unicodes": ["0020"]})).unwrap();
    let mut t = edit_of(s);
    let at = on_screen(&t, 630.0, 250.0);
    click(&mut t, at);
    assert_eq!(held(&t), "space");
}

/// A number typed and not entered is kept when the click that opens another letter ends the typing.
#[test]
fn a_number_typed_before_the_click_on_another_letter_is_kept() {
    let mut t = edit_of(with_text("no", 400.0));
    show(&mut t, "view.showInfo");
    let at = on_screen(&t, 700.0, 600.0);
    let number = rect(&mut t, "Width").center();
    click(&mut t, number);
    t.ok("ui.text", json!({"text": "500"}));
    click(&mut t, at);
    assert_eq!((held(&t).as_str(), sides(&t, "n", 0).1), ("o", 500.0));
}

/// The lines of the heights that a frame paints over the whole paper in `color`.
fn height_lines(t: &mut TestApp, color: egui::Color32) -> usize {
    t.frames.record_paint();
    t.frame();
    let mut paint = t.frames.take_paint().unwrap();
    // Nobody draws this frame; egui wants to be told that its textures are not needed.
    paint.textures_delta.clear();
    let wide = t.app.view.canvas.rect.width() * 0.9;
    let is = |s: &egui::Shape| matches!(s, egui::Shape::LineSegment { points: [a, b], stroke } if a.y == b.y && (a.x - b.x).abs() > wide && stroke.color == color);
    paint.shapes.iter().filter(|s| is(&s.shape)).count()
}

/// Edit draws the heights in the color of the theme, or in the one the person chose for this appearance.
#[test]
fn the_height_lines_have_the_chosen_color() {
    let mut t = edit_of(with_text("no", 200.0));
    let set = |t: &mut TestApp, id: &str, to: Value| {
        t.ok("engine.execute", json!({"command": "settings.set", "params": {"id": id, "value": to}}));
        t.frames(3);
    };
    let red = egui::Color32::from_rgb(0xff, 0, 0);
    let all = height_lines(&mut t, LIGHT.level);
    assert!(all >= 4, "{all}");
    set(&mut t, "appearance.color.metricLines.dark", json!("#ff0000"));
    assert_eq!((height_lines(&mut t, LIGHT.level), height_lines(&mut t, red)), (all, 0), "that is for a dark window");
    set(&mut t, "appearance.color.metricLines.light", json!("#ff0000"));
    assert_eq!((height_lines(&mut t, LIGHT.level), height_lines(&mut t, red)), (0, all));
    set(&mut t, "appearance.guideOpacity", json!(50));
    assert_eq!(height_lines(&mut t, red), all, "Guide Opacity leaves them");
    set(&mut t, "appearance.guideOpacity.metricLines", json!(50));
    assert_eq!(height_lines(&mut t, red.gamma_multiply(0.5)), all);
    t.ok("engine.execute", json!({"command": "settings.resetColors", "params": {}}));
    t.frames(3);
    assert_eq!(height_lines(&mut t, LIGHT.level.gamma_multiply(0.5)), all);
}

/// While no letter is held there are no points to let go of: one click in the room of a letter opens it, black or not.
#[test]
fn with_no_letter_held_a_click_anywhere_in_one_opens_it() {
    let mut t = edit_of(with_text("no", 600.0));
    // In the room of o, before its black.
    let beside = on_screen(&t, 500.0, 250.0);
    key(&mut t, "Escape", json!({}));
    click(&mut t, beside);
    assert_eq!(held(&t), "o");
    assert!(draws(&mut t));
}

/// Every press of an arrow counts, also when several come in one pass.
#[test]
fn arrows_pressed_in_one_pass_all_count() {
    let mut t = edit();
    let before = sides(&t, "n", 0).0;
    chord(&mut t, "a");
    let arrow =
        |pressed| egui::Event::Key { key: egui::Key::ArrowRight, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
    t.frame_with([true, false, true, false, true, false].map(arrow).to_vec());
    t.frames(3);
    assert_eq!(sides(&t, "n", 0).0, before + 3.0);
}

/// Nothing is typed into the words a font is shown with: they go. An offered line is written in like any other, and after a
/// click on the empty paper a new one begins.
#[test]
fn typing_begins_a_text_of_ones_own() {
    let mut t = edit();
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "hoho"}));
    t.frames(3);
    assert_eq!(written(&t), ["hoho"]);

    let mut t = edit_of(with_text("nn", 100.0));
    go(&mut t, json!({"place": "edit", "glyph": "H", "fit": false}));
    key(&mut t, "t", json!({}));
    t.ok("ui.text", json!({"text": "oo"}));
    t.frames(3);
    let texts = written(&t);
    assert!(texts.len() == 2 && texts[0] == "nn" && texts[1].contains("Hoo"), "{texts:?}");

    let mut t = edit_of(with_text("nn", 100.0));
    let paper = t.app.view.canvas.rect;
    key(&mut t, "t", json!({}));
    click(&mut t, egui::pos2(paper.center().x, paper.bottom() - 30.0));
    t.ok("ui.text", json!({"text": "o"}));
    t.frames(3);
    assert_eq!(written(&t), ["nn", "o"]);
}

/// With Select, Ctrl and an arrow move what is chosen by the step the font sets.
#[test]
fn the_arrows_move_by_the_steps_the_font_sets() {
    let mut t = edit();
    t.ok("engine.execute", json!({"command": "font.settings.set", "params": {"keyboardIncrementShift": 25, "keyboardIncrementCmd": 250}}));
    t.frames(3);
    let before = sides(&t, "n", 0).0;
    chord(&mut t, "a");
    key(&mut t, "ArrowRight", json!({"cmd": true}));
    key(&mut t, "ArrowLeft", json!({"shift": true}));
    assert_eq!(sides(&t, "n", 0).0, before + 225.0);
}

/// A character the font lacks has a button under it, and one in Properties while it is held, and a line that lacks several
/// one for all.
/// A press adds the letters in one step, with the marks they are built from, and the text shows them; nothing is added
/// before.
#[test]
fn letters_the_font_lacks_are_added_from_the_text() {
    // On the paper, or in Properties, which begins right of 1,100 points in a window of 1,440.
    let button = |t: &mut TestApp, name: &str, pane: bool| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let here = |e: &&serde_json::Value| e["label"] == name && (e["rect"][0].as_f64().unwrap() > 1100.0) == pane;
        all["elements"].as_array().unwrap().iter().find(here).map(|e| e["id"].clone())
    };
    // A new font has A to Z and a to z, empty. The window's font has no picture of the accent, which goes by its number.
    // What is written, whether the font has the accent, what is pressed and whether in Properties, and what comes in.
    for (text, accent, name, pane, added) in [
        ("n\u{f3}h", true, "Add \u{f3}", false, &["oacute"][..]),
        ("n\u{f3}h", true, "Add Glyph", true, &["oacute"]),
        ("n\u{f3}h", false, "Add Glyph", true, &["acutecomb", "oacute"]),
        ("n\u{f3}h", false, "Add \u{f3}", false, &["acutecomb", "oacute"]),
        ("n\u{fe}h", false, "Add Glyph", true, &["thorn"]),
        ("no\u{301}h", false, "Add U+0301", false, &["acutecomb"]),
        ("n\u{fe}o\u{fe}", false, "Add \u{fe}", false, &["thorn"]),
        ("n\u{fe}\u{14b}h", false, "Add \u{fe}", false, &["thorn"]),
        ("n\u{fe}\u{14b}h", false, "Add All 2 Glyphs", false, &["eng", "thorn"]),
    ] {
        let mut s = font();
        if accent {
            s.execute("glyph.addGlyphs", &json!({"text": "acutecomb"})).unwrap();
        }
        let mut t = edit_of(noted(s, text, 100.0));
        t.frames.screen(vec2(1440.0, 900.0));
        t.frames(6);
        let names = |t: &TestApp| t.app.session.font().unwrap().glyphs.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
        if pane {
            // n is 480 wide, and what the font lacks stands behind it.
            let sign = on_screen(&t, 680.0, 200.0);
            click(&mut t, sign);
        }
        let (before, made) = (names(&t), steps(&t));
        let id = button(&mut t, name, pane).unwrap_or_else(|| panic!("no `{name}` for {text}, in Properties: {pane}"));
        assert_eq!((names(&t).len(), steps(&t)), (before.len(), made), "{text}: nothing without a press");
        t.ok("ui.click", json!({"element": id}));
        t.frames(20);
        let mut new: Vec<String> = names(&t).into_iter().filter(|name| !before.contains(name)).collect();
        new.sort();
        assert_eq!((new, steps(&t)), (added.iter().map(|name| name.to_string()).collect(), made + 1), "{text}, {name}");
        assert!([false, true].into_iter().all(|pane| button(&mut t, name, pane).is_none()), "{text}: {name} is done");
        assert_eq!(written(&t), [text], "the text is as it was typed");
    }
}

/// Every letter of a text that is there and not drawn is told of: by its sign, by the number of a character the window's
/// font does not have, or by its name when it has no character. A space stays empty.
#[test]
fn a_letter_that_is_not_drawn_is_told_of_in_the_text() {
    // The glyph, its character, how it is written in the text, and what stands there.
    for (name, code, text, told) in [
        ("p", Some("0070"), "p", Some("p")),
        ("acutecomb", Some("0301"), "\u{301}", Some("U+0301")),
        ("dotaboverightcomb", Some("0358"), "\u{358}", Some("U+0358")),
        ("n.alt", None, "/n.alt ", Some("n.alt")),
        ("space", Some("0020"), " ", None),
    ] {
        let mut s = font();
        if s.font().unwrap().glyph(name).is_none() {
            s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
        }
        if let Some(code) = code {
            s.execute("glyph.setUnicodes", &json!({"glyphs": [name], "unicodes": [code]})).unwrap();
        }
        let mut t = edit_of(noted(s, &format!("n{text}h"), 100.0));
        t.frames.screen(vec2(1440.0, 900.0));
        t.frames(6);
        let paper = Rect::from_min_max(pos2(290.0, 110.0), pos2(1180.0, 740.0));
        let there = crate::places::testing::written(&t, paper);
        let wanted = told.unwrap_or("U+0020");
        assert_eq!(there.iter().any(|run| run == wanted), told.is_some(), "{name}: {there:?}");
    }
}

/// While something stands on the canvas that Escape ends, Escape does that before it puts the tool down.
#[test]
fn escape_ends_what_is_open_before_it_puts_the_tool_down() {
    for tool in ["pen", "rapid", "spiro", "measure"] {
        let mut t = edit_of(with_text("n", 200.0));
        go(&mut t, json!({"place": "edit", "tool": tool}));
        t.frames(4);
        let (from, to) = (on_screen(&t, 650.0, 100.0), on_screen(&t, 900.0, 400.0));
        if tool == "measure" {
            drag(&mut t, egui::PointerButton::Primary, from, to);
        } else {
            click(&mut t, from);
            click(&mut t, to);
        }
        let on = |t: &TestApp| t.app.places.as_ref().unwrap().first.made["edit"].held_tool();
        assert_eq!((on(&t), t.app.tools.toolbox.open()), (tool, true), "{tool}");
        key(&mut t, "Escape", json!({}));
        t.frames(2);
        assert_eq!((on(&t), t.app.tools.toolbox.open()), (tool, false), "{tool}");
        key(&mut t, "Escape", json!({}));
        t.frames(2);
        assert_eq!(on(&t), "select", "{tool}");
    }
}

/// Escape puts down every tool of the rail before it lets go of the letter, also with something chosen and at a weight
/// between two drawings, where nothing can be drawn.
#[test]
fn escape_puts_down_every_tool() {
    let mut t = edit_of(with_text("n", 200.0));
    let mut wrong = Vec::new();
    for button in super::tool::TOOLS.iter().flat_map(|tool| tool.buttons).filter(|button| button.id != "select") {
        for weight in [0, 1] {
            let case = format!("{} at weight {weight}", button.id);
            go(&mut t, json!({"place": "edit", "tool": "select", "glyph": "n", "fit": false, "weight": 0}));
            t.frames(4);
            chord(&mut t, "a");
            go(&mut t, json!({"place": "edit", "tool": button.id, "weight": weight}));
            t.frames(4);
            key(&mut t, "Escape", json!({}));
            t.frames(4);
            let on = t.app.places.as_ref().unwrap().first.made["edit"].held_tool();
            // The letter is still held.
            let holds = held(&t);
            if on != "select" || holds != "n" {
                wrong.push(format!("{case}: {on} is on and {holds:?} is held"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Holds Space or lets go of it.
fn space(t: &mut TestApp, pressed: bool) {
    let press = egui::Event::Key { key: egui::Key::Space, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
    t.frame_with(vec![press]);
    t.frames(2);
}

/// While Space is held only the letters show, also with the drawing tools: no nodes and no anchors.
#[test]
fn space_shows_only_the_letters() {
    for tool in ["v", "p"] {
        let mut s = with_text("n", 400.0);
        for master in masters(&s) {
            s.execute("anchor.add", &json!({"glyph": "n", "layer": master, "name": "top", "x": 250, "y": 600})).unwrap();
        }
        let mut t = edit_of(s);
        key(&mut t, tool, json!({}));
        t.frames(3);
        let places = [on_screen(&t, 50.0, 0.0), on_screen(&t, 450.0, 500.0), on_screen(&t, 250.0, 600.0)];
        let marks = |t: &TestApp| {
            let small = |r: &&Rect| r.width() < 24.0 && r.height() < 24.0;
            let bounds = t.frames.shape_bounds();
            places.map(|at| bounds.iter().filter(small).any(|r| r.center().distance(at) < 3.0))
        };
        assert_eq!(marks(&t), [true; 3], "{tool}");
        space(&mut t, true);
        assert_eq!(marks(&t), [false; 3], "{tool}, Space held");
        space(&mut t, false);
        assert_eq!(marks(&t), [true; 3], "{tool}, Space up again");
    }
}

fn command(t: &mut TestApp, id: &str, params: Value) {
    t.ok("engine.execute", json!({"command": id, "params": params}));
}

/// Every view command has its effect in the view of Edit, whether or not today's canvas draws, and it stays.
#[test]
fn every_view_command_is_there_two_passes_later() {
    for tool in ["v", "z"] {
        let mut t = edit_of(with_text("n", 400.0));
        key(&mut t, tool, json!({}));
        let paper = t.app.view.canvas.rect;
        let zoom = |t: &TestApp| t.app.view.canvas.zoom;
        let near = |t: &TestApp, (x, y): (f64, f64), at: egui::Pos2, what: &str| {
            let there = on_screen(t, x, y);
            assert!((there - at).length() < 1.5, "{tool}, {what}: {there:?}, not {at:?}");
        };
        let run = |t: &mut TestApp, id: &str, params: Value| {
            command(t, id, params);
            t.frames(2);
            let view = (zoom(t), on_screen(t, 0.0, 0.0));
            t.frames(4);
            assert!((zoom(t) - view.0).abs() < 1e-6 && (on_screen(t, 0.0, 0.0) - view.1).length() < 0.01, "{tool}: {id} stays");
        };
        run(&mut t, "view.setZoom", json!({"size": 700, "center": [250, 300]}));
        near(&t, (250.0, 300.0), paper.center(), "the point in the middle");
        assert!((zoom(&t) - 0.7).abs() < 1e-6, "{tool}: {}", zoom(&t));
        run(&mut t, "view.setZoom", json!({"size": 500}));
        assert!((zoom(&t) - 0.5).abs() < 1e-6, "{tool}: {}", zoom(&t));
        run(&mut t, "view.zoomToRect", json!({"rect": [100, 400, 200, 100]}));
        near(&t, (200.0, 450.0), paper.center(), "the rectangle");
        let fits = (f64::from(paper.width()) / 200.0).min(f64::from(paper.height()) / 100.0) * 0.84;
        assert!((zoom(&t) - fits).abs() < 1e-3, "{tool}: {}, not {fits}", zoom(&t));
        run(&mut t, "view.scrollTo", json!({"x": 50, "y": 100, "dx": 30, "dy": -20}));
        near(&t, (50.0, 100.0), paper.center() + vec2(30.0, -20.0), "the place");
        run(&mut t, "view.scrollTo", json!({"dx": -10, "dy": 5}));
        near(&t, (50.0, 100.0), paper.center() + vec2(20.0, -15.0), "the distance");
        run(&mut t, "view.zoomToActualSize", json!({}));
        assert!((zoom(&t) - 1.0).abs() < 1e-6, "{tool}: {}", zoom(&t));
        run(&mut t, "view.zoomOut", json!({}));
        assert!((zoom(&t) - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-3, "{tool}: {}", zoom(&t));
        run(&mut t, "view.zoomIn", json!({}));
        assert!((zoom(&t) - 1.0).abs() < 1e-3, "{tool}: {}", zoom(&t));
        run(&mut t, "view.fitAllLines", json!({}));
        assert!(paper.contains(on_screen(&t, 0.0, 0.0)) && paper.contains(on_screen(&t, 450.0, 500.0)), "{tool}: the line shows");
        command(&mut t, "view.setZoom", json!({"size": 100}));
        run(&mut t, "view.zoomToActiveLayer", json!({}));
        let (_, left, right) = stands(&t);
        assert!(zoom(&t) > 0.3 && left > 0.0 && right < 1.0, "{tool}: {left} to {right}");
    }
}

/// Of several commands in one pass each goes on from the one before, and a pan, the wheel and a zoom of the hand go on from there.
#[test]
fn view_commands_and_the_hand_go_on_from_each_other() {
    for tool in ["v", "p"] {
        let mut t = edit_of(with_text("hno", 300.0));
        key(&mut t, tool, json!({}));
        let middle = t.app.view.canvas.rect.center();
        for (id, params) in [
            ("view.setZoom", json!({"size": 600, "center": [250, 250]})),
            ("view.scrollTo", json!({"dx": 10})),
            ("view.scrollTo", json!({"dx": 10, "dy": 4})),
        ] {
            t.app.sent.push(crate::app::Msg::Shell(craft::ui::runtime::commands::CommandRef::with_params(id, params)));
        }
        t.frames(3);
        let mut there = middle + vec2(20.0, 4.0);
        let stands = |t: &TestApp, there: egui::Pos2, what: &str| {
            let at = on_screen(t, 250.0, 250.0);
            assert!((at - there).length() < 1.5, "{tool}, {what}: {at:?}, not {there:?}");
        };
        stands(&t, there, "three commands");
        drag_with_space(&mut t, middle, middle + vec2(40.0, 30.0));
        there += vec2(40.0, 30.0);
        stands(&t, there, "Space");
        swipe(&mut t, middle, vec2(20.0, -30.0));
        there += vec2(20.0, -30.0);
        stands(&t, there, "the wheel");
        command(&mut t, "view.scrollTo", json!({"dx": -15}));
        t.frames(2);
        there.x -= 15.0;
        stands(&t, there, "a command after them");
        drag_with_space(&mut t, middle, middle - vec2(25.0, 10.0));
        stands(&t, there - vec2(25.0, 10.0), "Space again");
        assert!((t.app.view.canvas.zoom - 0.6).abs() < 1e-6 && held(&t) == "n");
    }
}

/// Posts commands that run in one go, before the next pass.
fn post(t: &mut TestApp, commands: &[(&str, Value)]) {
    for (id, params) in commands {
        let command = craft::ui::runtime::commands::CommandRef::with_params(*id, params.clone());
        t.app.sent.push(crate::app::GlyphCraftApp::route(command));
    }
}

/// Whether a point of the held letter stands in the middle of the paper, `aside` it.
fn in_the_middle(t: &TestApp, (x, y): (f64, f64), aside: egui::Vec2) -> bool {
    (on_screen(t, x, y) - t.app.view.canvas.rect.center() - aside).length() < 1.5
}

/// A view asked for after a letter is that letter's, wherever it comes from and whatever tool is on, in one go or one by one: the
/// letter gets its own view first.
#[test]
fn a_view_asked_for_waits_for_the_letter_opened_before_it() {
    for (tool, text, name) in ["v", "z", "t"].into_iter().flat_map(|tool| [(tool, "no", "o"), (tool, "n", "h")]) {
        for at_once in [true, false] {
            let mut t = edit_of(with_text(text, 200.0));
            key(&mut t, tool, json!({}));
            let commands = [
                ("view.editSelectedGlyphs", json!({"glyphs": [name]})),
                ("view.zoomToRect", json!({"rect": [0, 400, 100, 100]})),
                ("view.scrollTo", json!({"dx": 12})),
            ];
            if at_once {
                post(&mut t, &commands);
            } else {
                commands.into_iter().for_each(|(id, params)| command(&mut t, id, params));
            }
            t.frames(10);
            assert_eq!(held(&t), name, "{tool}, at once: {at_once}");
            assert!(in_the_middle(&t, (50.0, 450.0), vec2(12.0, 0.0)), "{tool}, {name}, at once: {at_once}");
            if tool == "t" {
                // The view stands far above the line; the caret has the line in it.
                let baseline = |t: &TestApp| t.app.view.canvas.rect.y_range().contains(on_screen(t, 0.0, 0.0).y);
                assert!(!baseline(&t), "{name}, at once: {at_once}");
                key(&mut t, "ArrowLeft", json!({}));
                t.frames(2);
                // Today's canvas, which tells where the letter stands, goes to the letter at the caret for a command alone.
                crate::places::frame::outside_command(&mut t.app);
                t.frames(3);
                assert!(baseline(&t), "{name}, at once: {at_once}: the view goes with the caret again");
            }
        }
    }
}

/// What a command does between a view that waits and the pass leaves the view, but for one that goes to another letter.
#[test]
fn a_view_that_waits_is_dropped_by_another_letter_alone() {
    let rect = json!({"rect": [0, 400, 100, 100]});
    for (id, params) in [
        ("view.selectMaster", json!({"master": "m02"})),
        ("tool.draw", json!({})),
        ("tool.text", json!({})),
        ("spacing.setWidth", json!({"glyphs": ["n"], "value": 900})),
        ("path.addRectangle", json!({"glyph": "h", "x": 0, "y": 600, "width": 50, "height": 50})),
        ("view.scrollTo", json!({"dx": 0})),
    ] {
        for text in ["nh", "n"] {
            let mut t = edit_of(with_text(text, 200.0));
            post(&mut t, &[("view.editSelectedGlyphs", json!({"glyphs": ["h"]})), ("view.zoomToRect", rect.clone()), (id, params.clone())]);
            t.frames(10);
            assert_eq!(held(&t), "h", "{id}");
            assert!(in_the_middle(&t, (50.0, 450.0), vec2(0.0, 0.0)), "{id} in {text}: {:?}", on_screen(&t, 50.0, 450.0));
        }
    }
    for (id, params) in [
        ("view.editSelectedGlyphs", json!({"glyphs": ["o"]})),
        ("places.go", json!({"place": "edit", "glyph": "o"})),
        ("places.go", json!({"place": "edit", "glyph": "h"})),
    ] {
        let mut t = edit_of(with_text("nho", 200.0));
        post(&mut t, &[("view.editSelectedGlyphs", json!({"glyphs": ["h"]})), ("view.zoomToRect", rect.clone()), (id, params)]);
        t.frames(10);
        let (_, left, right) = stands(&t);
        assert!(left > 0.0 && right < 1.0, "{id}: the letter has its own view, {left} to {right}");
    }
}

/// More view commands than can wait are refused, and the message says so.
#[test]
fn a_view_command_that_finds_no_room_to_wait_says_so() {
    let mut t = edit_of(with_text("n", 200.0));
    let mut commands = vec![("view.editSelectedGlyphs", json!({"glyphs": ["h"]}))];
    commands.extend((0..=super::MAX_TURNS).map(|_| ("view.scrollTo", json!({"dx": 1}))));
    post(&mut t, &commands);
    t.app.drain();
    assert!(t.app.status.contains("wait already"), "{}", t.app.status);
    t.frames(10);
    assert_eq!(held(&t), "h");
}

/// A font whose h has an open path in both masters, and what Font Audit found in it, open in Edit at n.
fn audited() -> TestApp {
    let mut s = with_text("n", 200.0);
    for master in masters(&s) {
        let nodes = json!([{"x": 400, "y": 600}, {"x": 500, "y": 600}]);
        s.execute("path.addPath", &json!({"glyph": "h", "layer": master, "closed": false, "nodes": nodes})).unwrap();
    }
    let mut t = edit_of(s);
    command(&mut t, "audit.panel.run", json!({"profile": "outlines"}));
    t
}

/// The id of a fault of h, and the middle of it.
fn fault(t: &TestApp) -> (String, (f64, f64)) {
    let run = t.app.view.font_audit.run.clone().unwrap();
    let fault = run.items.iter().find(|i| i.check == "check.outlines.openPath" && i.glyph.as_deref() == Some("h")).unwrap();
    let [x0, y0, x1, y1] = fault.bounds().unwrap();
    (fault.id.clone(), ((x0 + x1) / 2.0, (y0 + y1) / 2.0))
}

/// A result of Font Audit opens its glyph with the fault in the middle: with every tool, from every place, also when another
/// font is in front, and again after one went to another glyph by hand.
#[test]
fn a_fault_of_font_audit_is_brought_to_the_middle() {
    for from in ["v", "z", "s", "k", "t", "glyphs", "weights", "proof", "font"] {
        let mut t = audited();
        let (id, middle) = fault(&t);
        for turn in 0..2 {
            match from {
                "font" => {
                    let other = glyphcraft_model::Font::clone(with_text("o", 100.0).font().unwrap());
                    t.app.session.add_document(other, None).unwrap();
                    t.frames(6);
                }
                "glyphs" | "weights" | "proof" => go(&mut t, json!({"place": from})),
                tool => {
                    go(&mut t, json!({"place": "edit", "glyph": "n"}));
                    // With the Text tool on, T is a letter.
                    if turn == 0 || tool != "t" {
                        key(&mut t, tool, json!({}));
                    }
                }
            }
            command(&mut t, "audit.revealIssue", json!({"result": id}));
            t.frames(10);
            assert_eq!((held(&t).as_str(), t.app.places.as_ref().unwrap().first.place), ("h", "edit"), "{from}, {turn}");
            assert!(in_the_middle(&t, middle, vec2(0.0, 0.0)), "{from}, {turn}: {:?}", on_screen(&t, middle.0, middle.1));
            assert_eq!(t.app.view.font_audit.current.as_ref(), Some(&id), "{from}, {turn}");
        }
    }
}

/// Next goes from one result to the next also where Edit does not show.
#[test]
fn the_next_fault_counts_on_from_every_place() {
    let mut t = audited();
    let mut seen = Vec::new();
    for _ in 0..2 {
        go(&mut t, json!({"place": "glyphs"}));
        command(&mut t, "audit.nextIssue", json!({}));
        t.frames(6);
        seen.push(t.app.view.font_audit.current.clone().unwrap());
        assert_eq!(t.app.view.font_audit.selected, seen[seen.len() - 1..]);
    }
    assert_ne!(seen[0], seen[1]);
}

/// Numbers that make no sense, no glyph and another place are refused and change nothing; numbers past every range stop at its end.
#[test]
fn a_view_that_cannot_be_is_refused() {
    let mut t = edit_of(with_text("n", 400.0));
    let refused = |t: &mut TestApp, id: &str, params: Value| t.error("engine.execute", json!({"command": id, "params": params}));
    let view = |t: &TestApp| (t.app.view.canvas.zoom, t.app.view.canvas.center);
    let before = view(&t);
    for (id, params) in [
        ("view.setZoom", json!({})),
        ("view.setZoom", json!({"size": 0})),
        ("view.setZoom", json!({"size": "large"})),
        ("view.setZoom", json!({"size": 500, "center": [1]})),
        ("view.zoomToRect", json!({})),
        ("view.zoomToRect", json!({"rect": [0, 0, 0, 100]})),
        ("view.zoomToRect", json!({"rect": [0, 0, null, 100]})),
        ("view.scrollTo", json!({"x": null})),
    ] {
        refused(&mut t, id, params);
        t.frames(2);
        assert_eq!(view(&t), before, "{id}");
    }
    for (id, params) in [
        ("view.setZoom", json!({"size": 1e308})),
        ("view.setZoom", json!({"size": 1e-300, "center": [1e308, -1e308]})),
        ("view.scrollTo", json!({"dx": 1e308, "dy": -1e308})),
        ("view.zoomToRect", json!({"rect": [-1e308, 1e308, 1e308, 1e308]})),
    ] {
        command(&mut t, id, params);
        t.frames(2);
        let (zoom, center) = view(&t);
        assert!(zoom.is_finite() && zoom > 0.0 && center.x.is_finite() && center.y.is_finite(), "{id}: {zoom}, {center:?}");
    }
    command(&mut t, "view.setZoom", json!({"size": 500, "center": [250, 250]}));
    t.frames(2);
    assert!((on_screen(&t, 250.0, 250.0) - t.app.view.canvas.rect.center()).length() < 1.5, "back from there");

    // Without a glyph the zoom is that of the line, and there is no place to go to.
    key(&mut t, "Escape", json!({}));
    t.frames(2);
    command(&mut t, "view.setZoom", json!({"size": 800}));
    command(&mut t, "view.scrollTo", json!({"dx": 5}));
    assert!(refused(&mut t, "view.scrollTo", json!({"x": 0, "y": 0})).contains("no glyph is open"));
    assert!(refused(&mut t, "view.zoomToRect", json!({"rect": [0, 0, 100, 100]})).contains("no glyph is open"));

    for place in ["glyphs", "weights", "proof"] {
        go(&mut t, json!({"place": place}));
        for (id, params) in
            [("view.setZoom", json!({"size": 500})), ("view.zoomToRect", json!({"rect": [0, 0, 100, 100]})), ("view.scrollTo", json!({"dx": 5}))]
        {
            assert!(refused(&mut t, id, params).contains("Edit does not show"), "{place}: {id}");
        }
        command(&mut t, "view.zoomIn", json!({}));
    }
}

/// The caret stays in view while one types, and a line the paper is wide enough for again begins at its usual place.
#[test]
fn a_long_line_goes_along_and_a_short_one_begins_at_the_left() {
    let mut t = edit_of(with_text("n", 100.0));
    let ends = |t: &mut TestApp| {
        key(t, "Escape", json!({}));
        t.frames(4);
        let (_, left, right) = stands(t);
        let wide = f64::from(t.app.view.canvas.rect.width());
        key(t, "t", json!({}));
        key(t, "End", json!({}));
        (left * wide, (1.0 - right) * wide)
    };
    key(&mut t, "t", json!({}));
    key(&mut t, "End", json!({}));
    for _ in 0..6 {
        t.ok("ui.text", json!({"text": "nnnnnnnnnn"}));
        t.frames(3);
        let (left, right) = ends(&mut t);
        assert!(left > 0.0 && right > 79.0, "{left}, {right} are free");
    }
    for _ in 0..60 {
        key(&mut t, "Backspace", json!({}));
    }
    t.frames(4);
    let (left, _) = ends(&mut t);
    assert!((left - 44.0).abs() < 1.0, "{left}");
}

/// The view moved by hand stops while something of the lines is there to come back to.
#[test]
fn the_view_moved_by_hand_never_loses_the_lines() {
    for by in [vec2(9000.0, 0.0), vec2(-9000.0, 0.0), vec2(0.0, 9000.0), vec2(0.0, -9000.0)] {
        let mut t = edit_of(with_text("n", 100.0));
        let middle = t.app.view.canvas.rect.center();
        swipe(&mut t, middle, by);
        let at = on_screen(&t, 250.0, 250.0);
        assert!(t.app.view.canvas.rect.contains(at), "{by:?}: {at:?}");
    }
}

/// A drag from the free part of a label draws the selection box, and no drag there changes a number.
#[test]
fn a_drag_on_a_label_selects_and_changes_nothing() {
    let mut t = edit_of(with_text("n", 300.0));
    let size = stands(&t).0;
    let label = pos2(rect(&mut t, "Duplicate Line").left() - 60.0, rect(&mut t, "Size").center().y);
    let below = on_screen(&t, -20.0, -40.0);
    drag(&mut t, egui::PointerButton::Primary, label, below);
    assert_eq!(t.app.view.selected().selection.points.len(), 4);
    let field = rect(&mut t, "Size").center();
    drag(&mut t, egui::PointerButton::Primary, field, field + vec2(60.0, 0.0));
    assert!((stands(&t).0 - size).abs() < 0.01, "{size} {}", stands(&t).0);
}

/// Enter, a drawing tool and the button in Layers each bring back the glyph one let go of, where it was.
#[test]
fn a_glyph_one_let_go_of_comes_back() {
    let offers = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        all["elements"].as_array().unwrap().iter().any(|e| e["label"] == "Edit h")
    };
    for way in ["Enter", "p", "Layers"] {
        let mut t = edit_of(with_text("nh", 300.0));
        go(&mut t, json!({"place": "edit", "glyph": "h", "fit": false}));
        assert!(!offers(&mut t), "{way}: the glyph is selected");
        key(&mut t, "Escape", json!({}));
        t.frames(2);
        assert!(offers(&mut t), "{way}");
        match way {
            "Layers" => press(&mut t, "Edit h"),
            name => key(&mut t, name, json!({})),
        }
        t.frames(3);
        assert!(!offers(&mut t), "{way}");
        assert_eq!((held(&t), written(&t)), ("h".to_string(), vec!["nh".to_string()]), "{way}");
        key(&mut t, "v", json!({}));
        assert!(draws(&mut t), "{way}");
    }
}

/// Another place can open a glyph in a line of its own: selected, and large.
#[test]
fn a_glyph_opens_in_a_new_line() {
    let mut t = edit_of(with_text("no", 60.0));
    go(&mut t, json!({"place": "edit", "glyph": "o", "line": super::NEW_LINE}));
    t.frames(6);
    assert_eq!((written(&t), held(&t)), (vec!["no".to_string(), "o".to_string()], "o".to_string()));
    let (size, left, right) = stands(&t);
    assert!(size > 239.9 && left > 0.0 && right < 1.0, "{size}, {left} to {right}");
}

/// A digit alone changes nothing, whatever tool is on; with Ctrl it holds a master, in other places too.
#[test]
fn a_digit_holds_a_master_only_with_ctrl() {
    let weight = |t: &TestApp| t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight;
    for at in [
        json!({"place": "edit", "tool": "select"}),
        json!({"place": "edit", "tool": "space"}),
        json!({"place": "edit", "tool": "kern"}),
        json!({"place": "glyphs"}),
    ] {
        let mut t = edit_of(with_text("no", 200.0));
        go(&mut t, at.clone());
        let done = steps(&t);
        for digit in ["3", "2", "0"] {
            key(&mut t, digit, json!({}));
        }
        assert_eq!((weight(&t), steps(&t)), (0, done), "{at}");
        chord(&mut t, "2");
        t.frames(3);
        // Medium stands between the two masters.
        assert_eq!(weight(&t), 2, "{at}");
    }
}

/// A member of a group pressed in Properties takes the place of the letter it is a member for: the one beside it stays.
#[test]
fn a_group_member_takes_the_place_of_the_held_letter() {
    let mut s = font();
    s.execute("kerning.setLeftGroup", &json!({"glyphs": ["n", "h"], "group": "n"})).unwrap();
    let mut t = opened(noted(s, "no", 200.0), json!({"place": "edit", "glyph": "n", "fit": false}));
    press_in_properties(&mut t, "h");
    assert_eq!((written(&t), held(&t)), (vec!["ho".to_string()], "h".to_string()));
}

/// Joining forms are typed as their letter, so one form cannot stand for another in the text: pressed in Properties it
/// is opened itself.
#[test]
fn another_form_of_the_held_letter_is_opened() {
    let mut s = font();
    for name in ["beh-ar", "beh-ar.init", "beh-ar.medi"] {
        s.execute("glyph.newGlyph", &json!({"name": name})).unwrap();
    }
    s.execute("kerning.setLeftGroup", &json!({"glyphs": ["beh-ar.init", "beh-ar.medi"], "group": "beh"})).unwrap();
    let mut t = opened(s, json!({"place": "edit", "glyph": "beh-ar.init", "fit": false}));
    press_in_properties(&mut t, "beh-ar.medi");
    assert_eq!(held(&t), "beh-ar.medi");
}

/// Presses `name` in Properties, which begins right of 1,100 points in a window of 1,440: the panel Glyphs has a letter
/// of the same name.
fn press_in_properties(t: &mut TestApp, name: &str) {
    t.frames.screen(vec2(1440.0, 900.0));
    t.frames(6);
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let here = |e: &&serde_json::Value| e["label"] == name && e["rect"][0].as_f64().unwrap() > 1100.0;
    let id =
        all["elements"].as_array().unwrap().iter().find(here).map(|e| e["id"].clone()).unwrap_or_else(|| panic!("no `{name}` in Properties: {all}"));
    crate::places::testing::reveal(t, &id);
    t.ok("ui.click", json!({"element": id}));
    t.frames(4);
}

/// A step back over what was typed into an offered text offers it again. A full canvas refuses without a step.
#[test]
fn what_typing_took_over_is_offered_again_and_a_full_canvas_takes_no_step() {
    let (mut stack, mut by) = (Stack::default(), Maker::new(&Doc::none().font));
    let line = |text: &str| Text::new(items(text), Stand::default(), 120.0);
    stack.offer(&mut by.with(), &Offer { by: "letter", name: "n".into(), text: line("nno"), hold: None });
    let offered = stack.strip().unwrap().text.id;
    assert!(stack.write(&mut by.with(), offered, 0..0, items("h")));
    assert!(stack.undo(&mut by.with()));
    assert_eq!((stack.strip().map(|offer| offer.text.id), stack.mine().len()), (Some(offered), 0));
    assert!(stack.redo(&mut by.with()));
    assert_eq!((stack.strip().is_none(), stack.mine().len()), (true, 1));
    // A removal done again is no offer.
    assert!(stack.remove(&mut by.with(), offered).is_some());
    assert!(stack.undo(&mut by.with()));
    assert!(stack.redo(&mut by.with()));
    assert!(stack.strip().is_none() && stack.get(offered).is_none());
    assert!(stack.undo(&mut by.with()));

    let room = super::texts::MAX_LETTERS - 4;
    stack.add(&mut by.with(), &line(&"n".repeat(room - 1)), None).unwrap();
    let blank = stack.add(&mut by.with(), &line(""), None).unwrap();
    assert!(!stack.write(&mut by.with(), blank, 0..0, items("nn")));
    assert!(stack.undo(&mut by.with()));
    assert!(stack.get(blank).is_none(), "the step back is the one that added the line");
}

/// With Transform Copy on, a button of Rotate turns a duplicate and the drawing stays.
#[test]
fn rotate_with_copy_leaves_the_original() {
    let mut t = edit();
    let shapes = |t: &TestApp| t.app.session.font().unwrap().glyph("n").unwrap().layers[0].shapes.clone();
    let before = shapes(&t);
    key(&mut t, "r", json!({"shift": true}));
    press(&mut t, "Transform Copy");
    press(&mut t, "Rotate Clockwise");
    let now = shapes(&t);
    assert_eq!((now.len(), &now[..1]), (2, &before[..]));
}

/// The menu of Properties folds all its sections and opens them again, those that begin folded too.
#[test]
fn properties_folds_and_opens_all_its_sections() {
    let mut t = edit();
    // What the window keeps of a section is that it is not as it began.
    let turned = |t: &TestApp| ["glyph.spacing", "glyph.advanced"].map(|id| t.app.places.as_ref().unwrap().window.is_folded("edit", id));
    for (row, then) in [("Collapse All Sections", [true, false]), ("Expand All Sections", [false, true])] {
        press_in_properties(&mut t, "Panel Menu");
        press(&mut t, row);
        assert_eq!(turned(&t), then, "{row}");
    }
}

/// Cmd+G gives the letter a level guide, or one through the two nodes that are selected, and selects it.
#[test]
fn cmd_g_adds_a_guide() {
    use glyphcraft_tools::{Item, Selection};
    let mut t = edit();
    let guides = |t: &TestApp| {
        let font = t.app.session.font().unwrap();
        font.glyph("n").unwrap().layer(&font.masters[0].id).unwrap().info.guides.clone()
    };
    let before = steps(&t);
    chord(&mut t, "g");
    let level = guides(&t);
    assert_eq!((level.len(), steps(&t)), (1, before + 1), "{}", t.app.status);
    assert_eq!(level[0].angle, 0.0);
    assert_eq!(t.app.view.selected().selection.guides.len(), 1);
    // Two corners across the n from each other: a slanted guide.
    t.app.select(Selection::from_items([Item::Point(0, 0), Item::Point(0, 2)]));
    t.frames(4);
    chord(&mut t, "g");
    let both = guides(&t);
    assert_eq!(both.len(), 2, "{}", t.app.status);
    assert!(both[1].angle % 90.0 != 0.0, "{}", both[1].angle);
}
