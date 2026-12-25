#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::cell::RefCell;
use std::rc::Rc;

use craft::behavior::Mixed;
use craft::ui::testing::Fixture;
use egui::{Key, Modifiers, Rect, pos2, vec2};

use super::*;
use crate::places::kit::Icon;

/// A window that shows `show`, and what it gave in each pass.
fn shown<T: 'static>(mut show: impl FnMut(&mut Ui) -> Option<T> + 'static) -> (Fixture, Rc<RefCell<Vec<T>>>) {
    let given = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&given);
    let mut fixture = Fixture::new(move |ui| {
        ui.set_width(232.0);
        let out = show(ui);
        seen.borrow_mut().extend(out);
    });
    fixture.settle();
    (fixture, given)
}

fn has_text(fixture: &Fixture, text: &str) -> bool {
    fixture.texts().iter().any(|painted| painted.text == text)
}

/// Whether each run of `text` is cut, in the order they are painted. The fixture knows only the cuts craft makes itself.
fn cuts(fixture: &mut Fixture, text: &str) -> Vec<bool> {
    let cut = |shape: &egui::Shape| match shape {
        egui::Shape::Text(run) if run.galley.job.text == text => Some(run.galley.elided),
        _ => None,
    };
    fixture.frame_shapes().iter().filter_map(cut).collect()
}

#[test]
fn a_dragged_number_is_one_step_that_begins_and_ends_and_a_typed_one_is_entered_at_once() {
    let (mut fixture, given) = shown(|ui| {
        let rect = one(ui);
        Number::new("Width", Some(100.0)).letter("W").show(ui, rect)
    });
    let field = fixture.by_label("Width").unwrap();
    fixture.drag(&field, vec2(20.0, 0.0)).settle();
    let turns: Vec<Turn<f64>> = given.borrow_mut().drain(..).collect();
    assert_eq!(turns.first(), Some(&Turn::Begin));
    assert_eq!(turns.last(), Some(&Turn::Done(120.0)));
    assert_eq!(turns.iter().filter(|turn| matches!(turn, Turn::Begin | Turn::Done(_))).count(), 2);

    fixture.click(&field).settle();
    fixture.type_text("250").key(Key::Enter, Modifiers::NONE).settle();
    assert_eq!(*given.borrow(), [Turn::Put(250.0)]);
}

#[test]
fn a_number_in_a_narrow_field_is_not_cut_and_its_sign_gives_way() {
    for (value, words) in [(26.0, "26"), (1032.0, "1032"), (-1032.0, "\u{2212}1032")] {
        let (mut fixture, _) = shown(move |ui| {
            let mut pane = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(ui.max_rect().min, vec2(208.0, 100.0))));
            let [rect, ..] = three(&mut pane);
            assert_eq!(rect.width(), 64.0);
            Number::new("Width", Some(value)).letter("W").show(&mut pane, rect)
        });
        assert_eq!(cuts(&mut fixture, words), [false], "{words}");
        assert_eq!(has_text(&fixture, "W"), value > 0.0, "{words}");
    }
}

#[test]
fn a_button_that_opens_a_list_shows_its_value_where_a_list_does() {
    let (fixture, _) = shown(|ui| {
        let rect = one(ui);
        List::new("Kind", Some(&1), &[Choice::new(1, "Base")]).show(ui, rect);
        let rect = one(ui);
        Button::new("No Group").list(0.0).show(ui, rect).clicked().then_some(())
    });
    let left = |text: &str| fixture.texts().iter().find(|painted| painted.text == text).unwrap().rect.left();
    assert!((left("Base") - left("No Group")).abs() < 0.5);
}

#[test]
fn a_typed_text_begins_where_the_value_of_a_list_does_and_a_press_on_its_sign_opens_it() {
    let (mut fixture, given) = shown(|ui| {
        let rect = one(ui);
        List::new("Kind", Some(&1), &[Choice::new(1, "Base")]).show(ui, rect);
        let rect = one(ui);
        Text::new("Suffix", Some("alt")).show(ui, rect);
        let rect = one(ui);
        Text::new("Folder", Some("")).icon(Icon::Type).show(ui, rect)
    });
    let painted = |text: &str| fixture.texts().iter().find(|painted| painted.text == text).unwrap().rect;
    let (list, typed) = (painted("Base"), painted("alt"));
    assert!((list.left() - typed.left()).abs() < 0.5 && (list.height() - typed.height()).abs() < 1.5, "{list:?} {typed:?}");
    let folder = fixture.by_label("Folder").unwrap().rect;
    fixture.click_at(pos2(folder.left() - 8.0, folder.center().y)).settle();
    fixture.type_text("out").key(Key::Enter, Modifiers::NONE).settle();
    assert_eq!(*given.borrow(), ["out"]);
}

#[test]
fn the_unit_of_a_number_gives_way_to_its_arrows() {
    let (mut fixture, _) = shown(|ui| {
        let ([rect, _], _) = pair(ui);
        Number::new("Size", Some(28.0)).icon(Icon::Type).unit("pt").common(&[12.0, 28.0]).show(ui, rect)
    });
    assert!(has_text(&fixture, "pt"));
    let field = fixture.by_label("Size").unwrap();
    fixture.frame(vec![egui::Event::PointerMoved(field.center())]).settle();
    assert!(has_text(&fixture, "28") && !has_text(&fixture, "pt"));
}

/// Two names that begin alike are told apart at the pointer; one that is whole says nothing twice.
#[test]
fn a_name_that_is_cut_stands_whole_at_the_pointer() {
    let long = "uni066E.fina.connected-to-the-following-letter";
    for (name, painted) in [(long, &[true, false][..]), ("alef", &[false][..])] {
        let (mut fixture, _) = shown(move |ui| {
            let rect = one(ui);
            super::super::lay_line(ui, rect.left_center(), name, crate::places::tokens::font(part::TEXT), Look::of(ui).text, 80.0);
            Some(rect)
        });
        let at = fixture.texts()[0].rect.center();
        fixture.frame(vec![egui::Event::PointerMoved(at)]);
        for _ in 0..120 {
            fixture.frame(Vec::new());
        }
        assert_eq!(cuts(&mut fixture, name), painted, "{name}");
    }
}

#[test]
fn an_id_of_its_own_moves_nothing_under_a_control() {
    let (fixture, _) = shown(|ui| {
        let mut rows = [one(ui); 2];
        salted(ui, "first", |ui| Button::new("First").show(ui, rows[0]));
        rows[1] = one(ui);
        assert!((rows[1].top() - rows[0].bottom() - ui.spacing().item_spacing.y).abs() < 0.5, "{rows:?}");
        None::<()>
    });
    assert!(fixture.by_label("First").is_some());
}

/// craft measures the body of a popover or a dialog in the pass that shows it, at another place: egui would paint a warning
/// over a list that has one id at both. Two measuring runs in a pass are apart too.
#[test]
fn a_list_that_is_measured_elsewhere_in_the_pass_uses_no_id_twice() {
    let (fixture, _) = shown(|ui| {
        ui.ctx().options_mut(|options| options.warn_on_id_clash = true);
        for (top, measures) in [(200.0, true), (120.0, true), (0.0, false)] {
            let at = Rect::from_min_size(ui.max_rect().min + vec2(0.0, top), vec2(200.0, 60.0));
            // Each stands in the same scope, as the body of a popover does in every run.
            let builder = UiBuilder::new().max_rect(at).id_salt("tests.body");
            let mut body = ui.new_child(if measures { builder.sizing_pass().invisible() } else { builder });
            long_list(&mut body, "tests.rows", 60.0, 9, |ui, nth| {
                let rect = one(ui);
                ui.painter().text(rect.min, egui::Align2::LEFT_TOP, format!("Row {nth}"), egui::FontId::default(), egui::Color32::BLACK);
            });
        }
        None::<()>
    });
    assert!(has_text(&fixture, "Row 0"), "the list shows");
    let clashes: Vec<&str> = fixture.texts().iter().map(|painted| painted.text.as_str()).filter(|text| text.contains(" use of ")).collect();
    assert!(clashes.is_empty(), "{clashes:?}");
}

#[test]
fn what_an_empty_list_says_has_a_name() {
    let (fixture, _) = shown(|ui| {
        empty(ui, "No problems");
        None::<()>
    });
    // The words of a label are its value, and `by_label` looks for names alone.
    let tree = fixture.tree();
    assert!(tree.keys().into_iter().any(|key| tree.value_of(key) == Some("No problems")));
}

/// A check over things that differ is heard as mixed, not as off.
#[test]
fn a_check_says_whether_it_is_on_off_or_between() {
    for (on, heard) in [(Some(true), Mixed::Same(true)), (Some(false), Mixed::Same(false)), (None, Mixed::Mixed)] {
        let (fixture, _) = shown(move |ui| check(ui, "Symbols", on, false));
        let row = fixture.by_label("Symbols").unwrap();
        assert_eq!(fixture.tree().toggled_of(row.node), Some(heard), "{on:?}");
    }
}

#[test]
fn things_that_differ_show_a_dash() {
    let (fixture, _) = shown(|ui| {
        let rect = one(ui);
        Number::new("Width", None).show(ui, rect)
    });
    assert!(has_text(&fixture, MIXED));
    let (fixture, _) = shown(|ui| {
        let rect = one(ui);
        List::new("Kind", None, &[Choice::new(1, "Base"), Choice::new(2, "Mark")]).show(ui, rect)
    });
    assert!(has_text(&fixture, MIXED));
}

#[test]
fn a_list_gives_another_value_and_a_segment_that_is_on_gives_nothing() {
    let (mut fixture, given) = shown(|ui| {
        let rect = one(ui);
        List::new("Kind", Some(&1), &[Choice::new(1, "Base"), Choice::new(2, "Mark")]).show(ui, rect)
    });
    let list = fixture.by_label("Kind").unwrap();
    fixture.click(&list).settle();
    let mark = fixture.by_label("Mark").unwrap();
    fixture.click(&mark).settle();
    assert_eq!(*given.borrow(), [2]);

    let (mut fixture, given) = shown(|ui| {
        let rect = one(ui);
        segments(ui, rect, Some(1), &[Segment::words(1, "This glyph"), Segment::words(2, "All glyphs")])
    });
    for words in ["This glyph", "All glyphs"] {
        let segment = fixture.by_label(words).unwrap();
        fixture.click(&segment).settle();
    }
    assert_eq!(*given.borrow(), [2]);
}

#[test]
fn a_pick_in_a_list_with_search_closes_it() {
    let (mut fixture, given) = shown(|ui| {
        let rect = one(ui);
        let opener = Button::new("Group").show(ui, rect);
        let rows = |ui: &mut Ui, find: &str| {
            let mut picked = None;
            for name in ["round", "stem"].into_iter().filter(|name| name.contains(find)) {
                if Row::new(name, name).plain().show(ui).1.is_some() {
                    picked = Some(name);
                }
            }
            picked
        };
        find_list(ui, &opener, "Groups", "Find Group", rows, Some("New Group"))
    });
    assert!(fixture.by_label("stem").is_none());
    let opener = fixture.by_label("Group").unwrap();
    fixture.click(&opener).settle();
    let find = fixture.by_label("Find Group").unwrap().rect;
    assert!((find.width() - part::POPOVER).abs() < 1.0 && (find.height() - part::field()).abs() < 1.0, "it fills its row: {find:?}");
    fixture.type_text("st").settle();
    assert!(fixture.by_label("round").is_none());
    let stem = fixture.by_label("stem").unwrap();
    fixture.click(&stem).settle();
    assert_eq!(*given.borrow(), [FindPick::Row("stem")]);
    assert!(fixture.by_label("stem").is_none());
}

#[test]
fn a_layer_goes_into_a_group_only_at_its_middle() {
    let row = Rect::from_min_size(pos2(0.0, 100.0), vec2(200.0, 30.0));
    assert_eq!([102.0, 115.0, 128.0].map(|y| Edge::at(row, y, true)), [Edge::Above, Edge::Into, Edge::Below]);
    assert_eq!([102.0, 114.0, 116.0].map(|y| Edge::at(row, y, false)), [Edge::Above, Edge::Above, Edge::Below]);
}

#[test]
fn the_icon_of_a_layer_shows_under_the_pointer_and_does_not_press_the_row() {
    let (mut fixture, given) = shown(|ui| {
        let row = LayerRow::new("part", "acutecomb").value("top").lock(false, "Lock Layer");
        row.icons(vec![HeadIcon::new("users", Icon::Grid, "Show Glyphs Using acutecomb")]).show(ui).1
    });
    assert!(fixture.by_label("Show Glyphs Using acutecomb").is_none());
    let row = fixture.by_label("acutecomb").unwrap();
    fixture.frame(vec![egui::Event::PointerMoved(row.center())]).settle();
    let users = fixture.by_label("Show Glyphs Using acutecomb").unwrap();
    fixture.click(&users).settle();
    assert_eq!(*given.borrow(), [LayerTurn::Icon("users")]);
}

#[test]
fn a_row_keeps_the_margins_in_a_section_and_outside_of_one() {
    let (fixture, _) = shown(|ui| {
        let room = Rect::from_min_size(ui.max_rect().min, vec2(232.0, 200.0));
        let mut pane = ui.new_child(UiBuilder::new().max_rect(room));
        pane.set_clip_rect(room);
        over_list(&mut pane, "Above", "");
        Row::new("free", "Outside").show(&mut pane);
        Section::bare(&mut pane, "tests.rows", |ui| Row::new("held", "Inside").show(ui));
        None::<()>
    });
    let left = |text: &str| fixture.texts().iter().find(|painted| painted.text == text).unwrap().rect.left();
    let from = left("Inside");
    assert!((left("Outside") - from).abs() < 0.5 && (left("Above") - from).abs() < 0.5, "{from}");
    assert!(from >= part::SIDE, "{from}");
}

#[test]
fn a_live_text_takes_the_keyboard_and_gives_what_is_typed_before_enter() {
    let (mut text, mut held) = ("old".to_string(), false);
    let (mut fixture, given) = shown(move |ui| {
        let rect = one(ui);
        let typed = Text::new("Sample", None).placeholder("Sample").icon(Icon::Type).take(!held).live(ui, rect, &mut text);
        held |= typed.has_focus;
        typed.entered
    });
    fixture.type_text("ab").settle();
    assert_eq!(given.borrow().last().map(String::as_str), Some("ab"), "it takes the place of what stood there");
    fixture.key(Key::Escape, Modifiers::NONE).settle();
    assert_eq!(given.borrow().last().map(String::as_str), Some("old"));
}

#[test]
fn enter_breaks_the_line_of_a_long_text_and_leaving_it_enters_all() {
    let (mut fixture, given) = shown(|ui| {
        let rect = long(ui, 3);
        let license = Text::new("License", Some("")).lines(3).show(ui, rect);
        let rect = one(ui);
        Text::new("Link", Some("")).show(ui, rect);
        license
    });
    let field = fixture.by_label("License").unwrap();
    assert!(field.rect.height() > 2.0 * part::field(), "{:?}", field.rect);
    fixture.click(&field).settle();
    fixture.type_text("one").key(Key::Enter, Modifiers::NONE).type_text("two").settle();
    assert!(given.borrow().is_empty(), "Enter does not enter it");
    let other = fixture.by_label("Link").unwrap();
    fixture.click(&other).settle();
    assert_eq!(*given.borrow(), ["one\ntwo"]);
}

/// Escape leaves a long text as typed and enters it once; what is typed in a short one goes.
#[test]
fn escape_enters_a_long_text_and_puts_a_short_one_back() {
    let (mut fixture, given) = shown(|ui| {
        let rect = long(ui, 3);
        let license = Text::new("License", Some("old")).lines(3).show(ui, rect);
        let rect = one(ui);
        let link = Text::new("Link", Some("old")).show(ui, rect);
        license.or(link)
    });
    let [license, link] = ["License", "Link"].map(|name| fixture.by_label(name).unwrap());
    fixture.click(&license).key(Key::Escape, Modifiers::NONE).settle();
    assert!(given.borrow().is_empty(), "nothing was typed");
    fixture.click(&license).key(Key::A, Modifiers::COMMAND).type_text("one").key(Key::Enter, Modifiers::NONE).type_text("two").settle();
    fixture.key(Key::Escape, Modifiers::NONE).settle();
    assert_eq!(*given.borrow(), ["one\ntwo"]);
    fixture.click(&link).type_text("new").settle();
    fixture.key(Key::Escape, Modifiers::NONE).settle();
    assert_eq!(*given.borrow(), ["one\ntwo"]);
}

#[test]
fn a_list_with_a_search_opens_at_its_value_and_enter_takes_the_first_one_found() {
    let (mut fixture, given) = shown(|ui| {
        let choices: Vec<Choice<usize>> = (0..150).map(|nth| Choice::new(nth, format!("Language {nth}")).note(format!("L{nth:03}"))).collect();
        let rect = one(ui);
        List::new("Script", Some(&120), &choices).find("Find Language").show(ui, rect)
    });
    let list = fixture.by_label("Script").unwrap();
    fixture.click(&list).settle();
    assert!(fixture.by_label("Language 120").is_some() && fixture.by_label("Language 3").is_none());
    fixture.type_text("l007").settle();
    fixture.key(Key::Enter, Modifiers::NONE).settle();
    assert_eq!(*given.borrow(), [7]);
    assert!(fixture.by_label("Find Language").is_none(), "it closed");
}

#[test]
fn a_relative_field_takes_a_change_and_a_part() {
    for (now, low, text, to) in [
        (400.0, 0.1, "+10", 410.0),
        (400.0, 0.1, "-10", 390.0),
        (400.0, 0.1, "+5%", 420.0),
        (400.0, 0.1, "105%", 420.0),
        (400.0, 0.1, "250", 250.0),
        (400.0, f64::NEG_INFINITY, "-10", -10.0),
        (400.0, f64::NEG_INFINITY, "+-10", 390.0),
        (400.0, 0.1, "+-5%", 380.0),
    ] {
        let (mut fixture, given) = shown(move |ui| {
            let rect = one(ui);
            Number::new("Width", Some(now)).relative("").range(low..=f64::INFINITY).show(ui, rect)
        });
        let field = fixture.by_label("Width").unwrap();
        fixture.click(&field).settle();
        fixture.type_text(text).key(Key::Enter, Modifiers::NONE).settle();
        assert_eq!(*given.borrow(), [Turn::Put(to)], "{text}");
    }
}
