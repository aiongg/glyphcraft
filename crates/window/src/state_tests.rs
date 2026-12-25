//! Where the two sides of a window stand and which letter they show, as one of them goes somewhere or another screen takes a place.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::sync::Arc;

use glyphcraft_textlayout::Text as Typed;

use crate::edit::{EditAct, Waits};
use crate::tabs::TabAct;
use crate::testing::{DOC, Window, alone, at, font, letters, with_glyphs};
use crate::texts::{Offer, Spot, Text, TextId};
use crate::{Action, Change, Layout, Shown};

/// A window in which Edit has a line `A` at 100 and a line `B` at 900, and the first is in use.
fn window(layout: Layout) -> Window {
    let font = Arc::new(with_glyphs(&font(&["wght"], &[&[100.0], &[900.0]]), &[("A", &[]), ("B", &[]), ("C", &[])]));
    let mut window = Window::new(&font);
    window.layout = layout;
    window.texts(vec![Text::new(letters("A"), at(&[100.0]), 80.0), Text::new(letters("B"), at(&[900.0]), 80.0)]);
    window
}

fn beside(first: Shown, second: Shown, linked: bool) -> Layout {
    Layout { first, second: Some(second), linked }
}

/// Where each side stands and what it shows.
fn read(window: &Window) -> [(f64, String); 2] {
    [false, true].map(|second| (window.desk(second).at().values()[0], window.desk(second).glyph().to_string()))
}

fn sides(first: (f64, &str), second: (f64, &str)) -> [(f64, String); 2] {
    [first, second].map(|(at, glyph)| (at, glyph.to_string()))
}

#[test]
fn a_linked_screen_goes_with_the_line_in_use_and_its_letter() {
    use Shown::{Edit, Screen};
    for (linked, then) in [(true, sides((900.0, "B"), (900.0, "B"))), (false, sides((900.0, "B"), (100.0, "A")))] {
        let mut window = window(beside(Edit, Screen, linked));
        let spot = Spot { text: window.text(1), item: 0, nth: 0 };
        window.edit(EditAct::Hold { spot, letter: Some("B".into()) });
        assert_eq!(read(&window), then, "linked: {linked}");
        assert_eq!(window.desk(true).visit() == window.desk(false).visit(), linked);
        // The letter a linked screen picks waits in Edit until the texts are shaped, and moves nothing before.
        window.act(&Action::Glyph { doc: DOC, second: true, glyph: "C".into(), one: true, passes: true });
        assert_eq!(window.canvas().waits(), linked.then(|| Waits::Letter("C".into())).as_ref());
        assert_eq!((&**window.desk(false).glyph(), &**window.desk(true).glyph()), ("B", "C"));
    }
}

/// A list shows another letter because the one before it is gone: nobody picked it, and the other side stays.
#[test]
fn a_letter_that_is_not_passed_on_is_of_one_side() {
    let mut window = window(beside(Shown::Screen, Shown::Screen, true));
    window.act(&Action::Glyph { doc: DOC, second: false, glyph: "C".into(), one: true, passes: true });
    window.act(&Action::Glyph { doc: DOC, second: false, glyph: "B".into(), one: false, passes: false });
    let shown = [false, true].map(|second| (window.desk(second).glyph().to_string(), window.desk(second).picked()));
    assert_eq!(shown, [("B".to_string(), false), ("C".to_string(), true)]);
}

/// What is picked at a place counts for one going there. So going to where one stands is a going as well, with the number that
/// was asked for, or a higher one where that is given by now.
#[test]
fn each_going_to_a_place_has_a_number_of_its_own() {
    use Shown::{Edit, Screen};
    let mut window = window(beside(Edit, Screen, false));
    let (text, to) = (window.text(0), at(&[100.0]));
    let line = |window: &Window, visit| EditAct::Move { text, row: window.row(text, 0), to: at(&[100.0]), visit };
    for second in [true, false] {
        let mut go = |visit| {
            let act = if second {
                Action::Go { doc: DOC, second, to: to.clone(), visit }
            } else {
                Action::Edit { doc: DOC, second, act: line(&window, visit) }
            };
            window.act(&act);
            window.desk(second).visit()
        };
        let one = go(None);
        assert_eq!(go(Some(one + 5)), one + 5);
        assert!(go(Some(one + 5)) > one + 5, "given already");
        assert!(go(None) > one + 6);
    }
}

/// Whatever takes the place of Edit stands and shows the letter as the line in use did, and Edit comes back with its own.
#[test]
fn a_screen_begins_where_the_one_before_it_was() {
    use Shown::{Edit, Screen};
    let mut window = window(alone(Edit));
    let spot = Spot { text: window.text(1), item: 0, nth: 0 };
    window.edit(EditAct::Hold { spot, letter: Some("B".into()) });
    let arrange = |window: &mut Window, layout, second_is_new, links| {
        window.layout = layout;
        window.act(&Action::Arranged { second_is_new, links, refused: Vec::new() });
    };
    arrange(&mut window, alone(Screen), false, false);
    window.act(&Action::Go { doc: DOC, second: false, to: at(&[400.0]), visit: None });
    window.act(&Action::Glyph { doc: DOC, second: false, glyph: "C".into(), one: true, passes: true });
    arrange(&mut window, beside(Screen, Screen, false), true, false);
    assert_eq!(read(&window), sides((400.0, "C"), (400.0, "C")), "a new side is as the first one");
    arrange(&mut window, beside(Edit, Screen, false), false, false);
    assert_eq!(read(&window), sides((900.0, "B"), (400.0, "C")));
    assert!(window.desk(true).picked() && !window.desk(false).picked(), "what Edit holds is no pick");
    arrange(&mut window, beside(Edit, Screen, true), false, true);
    assert_eq!(read(&window), sides((900.0, "B"), (900.0, "B")), "linked from now on");
}

/// The first side takes over the Edit of the second one, with its texts. One it has itself goes with the second side, whose texts the font
/// gets before. In a font where the second side has none the first one keeps its own.
#[test]
fn edit_goes_over_to_the_first_side() {
    use Shown::{Edit, Screen};
    let mut window = window(alone(Edit));
    let own = window.text(0);
    window.layout = beside(Edit, Edit, false);
    window.act(&Action::Arranged { second_is_new: true, links: false, refused: Vec::new() });
    window.act(&Action::Texts { doc: DOC, second: true, texts: vec![Text::new(letters("C"), at(&[400.0]), 80.0)], own: None, given: false });
    window.act(&Action::EditGoesOver);
    assert_eq!((&**window.desk(false).glyph(), window.desk(true).edit().unwrap().texts().mine()[0].id), ("C", own));
    window.layout = alone(Edit);
    window.act(&Action::Arranged { second_is_new: false, links: false, refused: Vec::new() });
    assert_eq!((read(&window)[0].clone(), window.desk(true).edit().is_some()), ((400.0, "C".to_string()), false));
    let own = window.text(0);
    assert!(!window.act(&Action::EditGoesOver), "the second side has none");
    assert_eq!(window.text(0), own);

    // The same window, whose first side never showed Edit.
    let mut window = self::window(alone(Screen));
    window.act(&Action::Closed { doc: DOC });
    window.act(&Action::Opened { doc: DOC, first: "A".into() });
    window.layout = beside(Screen, Edit, false);
    window.act(&Action::Texts { doc: DOC, second: true, texts: vec![Text::new(letters("C"), at(&[400.0]), 80.0)], own: None, given: false });
    window.layout = alone(Edit);
    window.act(&Action::EditGoesOver);
    assert_eq!((read(&window)[0].clone(), window.desk(true).edit().is_some()), ((400.0, "C".to_string()), false));
}

/// A second side that goes takes its Edit along, but in a font that refused its texts they wait for the next second side.
#[test]
fn the_texts_of_a_second_side_go_with_it_unless_the_font_refused_them() {
    use Shown::{Edit, Screen};
    for refused in [vec![], vec![DOC]] {
        let mut window = window(beside(Edit, Edit, false));
        window.act(&Action::Texts { doc: DOC, second: true, texts: vec![Text::new(letters("C"), at(&[400.0]), 80.0)], own: None, given: false });
        let texts = |window: &Window| window.desk(true).edit().map(|edit| edit.texts().mine()[0].id);
        let there = texts(&window).filter(|_| !refused.is_empty());
        window.layout = alone(Edit);
        window.act(&Action::Arranged { second_is_new: false, links: false, refused: refused.clone() });
        assert_eq!(texts(&window), there, "{refused:?}");
        for second in [Screen, Edit] {
            window.layout = beside(Edit, second, false);
            window.act(&Action::Arranged { second_is_new: second == Screen, links: false, refused: Vec::new() });
            assert_eq!(texts(&window), there, "{refused:?}, a second side again");
        }
        assert_eq!(read(&window)[1], if there.is_some() { (400.0, "C".to_string()) } else { (100.0, "A".to_string()) });
    }
}

fn hold(text: TextId, letter: &str) -> EditAct {
    EditAct::Hold { spot: Spot { text, item: 0, nth: 0 }, letter: Some(letter.into()) }
}

/// Of two sides that are linked, one that shows a letter leads the other. A letter that is picked again counts, and one that came
/// from the other side does not go back there.
#[test]
fn a_letter_goes_over_to_the_linked_side_and_not_back() {
    use Shown::{Edit, Screen};
    let mut window = window(beside(Edit, Screen, true));
    let (one, other) = (window.text(0), window.text(1));
    let pick = |window: &mut Window| window.act(&Action::Glyph { doc: DOC, second: true, glyph: "C".into(), one: true, passes: true });
    let screen = |window: &Window| (window.desk(true).glyph().to_string(), window.desk(true).picked());
    window.edit(hold(other, "B"));
    pick(&mut window);
    window.edit(hold(other, "B"));
    assert_eq!(screen(&window), ("B".into(), false), "picked again in Edit");
    pick(&mut window);
    window.edit(EditAct::Hold { spot: Spot { text: other, item: 9, nth: 0 }, letter: Some("B".into()) });
    assert_eq!(screen(&window), ("C".into(), true), "nothing is there to hold");
    pick(&mut window);
    window.edit(EditAct::LaidOut { held: None, letter: Some("A".into()) });
    assert_eq!((&**window.desk(false).glyph(), screen(&window)), ("A", ("C".into(), true)), "corrected while a letter waits");
    window.edit(hold(one, "C"));
    assert_eq!(screen(&window), ("C".into(), true), "Edit answers");
    assert_eq!((&**window.desk(false).glyph(), window.canvas().waits()), ("C", None));

    // Two that show Edit: as they are linked the first one leads.
    window.layout = beside(Edit, Edit, true);
    window.act(&Action::Texts { doc: DOC, second: true, texts: vec![Text::new(letters("A"), at(&[400.0]), 80.0)], own: None, given: false });
    window.act(&Action::Arranged { second_is_new: false, links: true, refused: Vec::new() });
    assert_eq!(window.desk(true).edit().unwrap().waits(), Some(&Waits::Letter("C".into())));
}

/// The font loses the letter that Edit holds: the side shows the one that is named for it, as long as its line names none, and the
/// linked side never one the font lacks.
#[test]
fn an_edit_whose_letter_is_gone_shows_another() {
    use Shown::{Edit, Screen};
    let mut window = window(beside(Edit, Screen, true));
    let text = window.text(0);
    let shown = |window: &Window| [false, true].map(|second| window.desk(second).glyph().to_string());
    let first = |glyph: &str| Action::Glyph { doc: DOC, second: false, glyph: glyph.into(), one: true, passes: false };
    window.act(&first("C"));
    assert_eq!(shown(&window), ["A", "A"], "the line names one");
    let before = Arc::clone(&window.font);
    let after = Arc::new(with_glyphs(&before, &[("B", &[]), ("C", &[])]));
    window.font = Arc::clone(&after);
    let change = Change { before, after, renames: Vec::new(), open: false, first: "".into() };
    window.act(&Action::Changed { doc: DOC, change });
    assert_eq!((shown(&window), window.canvas().letter()), (["", ""].map(String::from), None));
    window.act(&Action::Glyph { doc: DOC, second: true, glyph: "B".into(), one: false, passes: false });
    let gone = EditAct::Hold { spot: Spot { text, item: 0, nth: 0 }, letter: None };
    window.edit(gone.clone());
    assert_eq!(shown(&window), ["", "B"], "no name is passed on");
    window.act(&first("C"));
    assert!(!window.desk(false).picked(), "what Edit shows is no pick");
    window.edit(gone);
    assert_eq!(shown(&window), ["C", "C"]);
}

/// What waits for the texts is set aside while the window does something by itself. Where that is the letter of the linked side,
/// nothing that Edit holds meanwhile goes over there; a word that waits holds nobody back.
#[test]
fn what_happens_while_the_letter_of_the_linked_side_is_set_aside_leads_nobody() {
    use Shown::{Edit, Screen};
    let word = Waits::Word { glyph: "C".into(), word: "C".into(), item: 0, features: Vec::new(), at: None };
    for (waits, then) in [(Waits::Letter("C".into()), "C"), (word, "B")] {
        let mut window = window(beside(Edit, Screen, true));
        let other = window.text(1);
        window.act(&Action::Glyph { doc: DOC, second: true, glyph: "C".into(), one: true, passes: false });
        window.edit(EditAct::Wait(waits.clone()));
        window.edit(EditAct::SetAside);
        assert_eq!(window.canvas().waits(), None);
        window.edit(hold(other, "B"));
        window.edit(EditAct::WaitAgain);
        assert_eq!(window.canvas().waits(), Some(&waits));
        assert_eq!((&**window.desk(false).glyph(), &**window.desk(true).glyph()), ("B", then));
        // Once it ended, Edit leads again.
        window.edit(EditAct::StopWaiting);
        window.edit(hold(window.text(0), "A"));
        assert_eq!(&**window.desk(true).glyph(), "A");
    }
}

/// Until Edit has its texts it stands where one goes and shows what one picks, as any screen does.
#[test]
fn an_edit_without_texts_has_a_place_and_a_letter() {
    use Shown::{Edit, Screen};
    let mut window = window(alone(Screen));
    window.act(&Action::Closed { doc: DOC });
    window.act(&Action::Opened { doc: DOC, first: "A".into() });
    window.layout = beside(Screen, Edit, true);
    window.act(&Action::Go { doc: DOC, second: true, to: at(&[400.0]), visit: None });
    window.act(&Action::Glyph { doc: DOC, second: true, glyph: "B".into(), one: false, passes: true });
    assert_eq!(read(&window), sides((400.0, "B"), (400.0, "B")));
    window.layout = alone(Screen);
    window.act(&Action::Arranged { second_is_new: false, links: false, refused: Vec::new() });
    assert_eq!(read(&window)[0], (400.0, "B".to_string()), "the first side stays where it was led");
}

/// What the window does in every pass ends neither a drag nor a wait, and a text that is offered for a letter is that whatever else is
/// done meanwhile.
#[test]
fn a_pass_in_which_nothing_happens_ends_nothing() {
    let mut window = window(alone(Shown::Edit));
    let text = window.text(0);
    let offer = Offer { by: "letter", name: "C".into(), text: Text::new(letters("C"), at(&[100.0]), 80.0), hold: Some(0) };
    window.edit(EditAct::Offer(offer));
    window.edit(EditAct::ForLetter("C".into()));
    window.edit(EditAct::Drag { text, row: window.row(text, 0), to: at(&[400.0]), visit: None });
    window.edit(EditAct::Wait(Waits::Letter("B".into())));
    for act in [
        EditAct::Sweep,
        EditAct::Types(true),
        EditAct::Types(false),
        EditAct::Rest,
        EditAct::LaidOut { held: None, letter: None },
        EditAct::Fit { from: 1.0, to: 2.0 },
    ] {
        window.edit(act.clone());
        assert!(window.stack().dragged().is_some() && window.canvas().waits().is_some(), "{act:?}");
    }
    // A word that another place opens comes with another tool.
    window.edit(EditAct::Types(true));
    window.edit(EditAct::Wait(Waits::Word { glyph: "B".into(), word: "AB".into(), item: 1, features: Vec::new(), at: None }));
    window.edit(EditAct::Types(false));
    assert!(matches!(window.canvas().waits(), Some(Waits::Word { .. })));
    window.edit(EditAct::EndDrag);
    window.edit(EditAct::Wait(Waits::Letter("B".into())));
    window.edit(EditAct::EndDrag);
    assert!(window.stack().dragged().is_none() && window.canvas().waits().is_some(), "there is no drag to end");
    window.edit(EditAct::LetGo);
    assert_eq!((window.canvas().waits(), window.canvas().offered_for().map(|(_, glyph)| &**glyph)), (None, Some("C")));
    window.edit(EditAct::ForLetterShaped { plain: true });
    assert!(window.stack().strip().unwrap().text.plain && window.canvas().offered_for().is_none());
}

/// There is a text to write in whatever is taken back: here a step from when the only text was an offered one.
#[test]
fn undo_leaves_a_text_to_write_in() {
    let mut window = window(alone(Shown::Edit));
    window.edit(EditAct::Offer(Offer { by: "letter", name: "C".into(), text: Text::new(letters("C"), at(&[100.0]), 80.0), hold: None }));
    for nth in [0, 0] {
        window.edit(EditAct::Remove(window.text(nth)));
    }
    let there = |window: &Window| {
        let texts = window.stack().texts().map(|text| text.items.items().to_vec()).collect::<Vec<_>>();
        (window.stack().mine().len(), texts)
    };
    assert_eq!(there(&window), (0, vec![letters("C")]));
    window.edit(EditAct::Keep);
    for (redo, mine) in [(false, 0), (true, 1), (false, 0)] {
        window.edit(EditAct::Step { redo, alone: false });
        assert_eq!(there(&window), (mine, vec![letters("C")]), "redo: {redo}");
        assert!(window.canvas().line_in_use().is_some(), "redo: {redo}");
    }
}

/// The selected rows of the Layers panel are layers of the edited item: they go when that shows another layer of its own.
#[test]
fn the_rows_of_layers_go_with_the_edited_item() {
    let mut window = window(alone(Shown::Edit));
    let mut typed = Typed::new();
    typed.replace(0..0, letters("AB")).unwrap();
    typed.set_layer(0, Some("m1"));
    let caret = |at| {
        let mut text = typed.clone();
        text.set_cursor(at);
        text
    };
    window.tab(TabAct::New { text: caret(0), shows: true });
    let rows = |window: &Window| window.state.doc(DOC).unwrap().tabs().live().rows.len();
    window.tab(TabAct::Rows(vec!["m1".into()]));
    window.tab(TabAct::Side(glyphcraft_model::LayerSide::Background));
    assert_eq!(rows(&window), 1);
    window.tab(TabAct::Text { text: caret(1), goes: true });
    assert_eq!(rows(&window), 0);
    window.tab(TabAct::New { text: caret(0), shows: false });
    let tabs = window.state.doc(DOC).unwrap().tabs();
    assert_eq!((tabs.tabs().len(), tabs.active()), (2, Some(tabs.tabs()[0].id())), "a tab that is opened beside it");
}

/// The edited item's own layer counts only while the text shows: a glyph shown alone is in the layer picked for it, and the item keeps its
/// own for later, whatever master is picked meanwhile.
#[test]
fn a_glyph_shown_alone_is_not_in_the_layer_of_an_item() {
    let mut window = window(alone(Shown::Edit));
    let mut text = Typed::new();
    text.replace(0..0, letters("AB")).unwrap();
    text.set_layer(0, Some("m1"));
    text.set_cursor(0);
    window.tab(TabAct::New { text, shows: true });
    let shown = |window: &Window| {
        let tab = window.state.doc(DOC).unwrap().tabs().live();
        let layer = |name: &str| tab.shown_layer(&window.font, window.font.glyph(name).unwrap()).unwrap().id.clone();
        (tab.shows_text(&window.font), layer("A"), layer("B"))
    };
    assert_eq!(shown(&window), (true, "m1".into(), "m0".into()));
    window.tab(TabAct::Glyph("B".into()));
    assert_eq!(shown(&window), (false, "m0".into(), "m0".into()));
    window.tab(TabAct::Master("m1".into()));
    window.tab(TabAct::Master("m0".into()));
    window.tab(TabAct::Glyph("A".into()));
    assert_eq!(shown(&window), (true, "m1".into(), "m0".into()));
}
