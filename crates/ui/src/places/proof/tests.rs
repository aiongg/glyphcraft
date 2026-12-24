//! Proof, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use serde_json::json;

use crate::dialogs::print::Style;
use crate::places::testing::{chord, element, found, go, keep, kept, key, masters, pinch, press, rect, started, steps, swipe, typed_at_the_start};
use crate::testing::TestApp;

/// The place that shows, and its letter.
fn shown(t: &TestApp) -> (&'static str, String) {
    let first = &t.app.places.as_ref().unwrap().first;
    (first.place, first.focus.glyph.to_string())
}

/// Types `text` over the text of the page.
fn write(t: &mut TestApp, text: &str) {
    let field = element(t, "Text of the page");
    t.ok("ui.set", json!({"element": field, "value": text}));
    t.frames(4);
}

/// The lines of the page that read `text`.
fn lines(t: &mut TestApp, text: &str) -> Vec<String> {
    let all = t.ok("ui.elements", json!({"role": "label", "limit": 2000}));
    let found = all["elements"].as_array().unwrap().iter().filter(|e| e["value"].as_str().is_some_and(|v| v.trim_end() == text));
    found.map(|e| e["id"].as_str().unwrap().to_string()).collect()
}

/// The first press in the text puts the caret where it is, not after the text.
#[test]
fn the_first_press_in_the_text_puts_the_caret_there() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    let text = typed_at_the_start(&mut t, "Text of the page");
    assert!(text.chars().count() > 5 && text.starts_with('~'), "{text}");
}

/// Job 160: read, see a letter that sticks out, change it, read on. The page leads to Edit, at the weight one pressed, or to
/// its Space tool, and stands where it did after Escape.
#[test]
fn a_press_on_a_letter_opens_it_in_edit_and_escape_comes_back_to_the_text() {
    let mut t = started();
    go(&mut t, json!({"place": "proof", "weight": 2}));
    write(&mut t, "ooo\n\nhon");
    for (choice, tool) in [("edit", "select"), ("space", "space")] {
        let first = &mut t.app.places.as_mut().unwrap().first;
        first.made.get_mut("proof").unwrap().restore(&json!({"leadsTo": choice}));
        t.frames(3);
        // The line's middle is its middle letter.
        let line = lines(&mut t, "ooo").remove(0);
        t.ok("ui.click", json!({"element": line}));
        t.frames(6);
        let first = &t.app.places.as_ref().unwrap().first;
        assert_eq!((shown(&t), first.focus.weight, first.made["edit"].held_tool()), (("edit", "o".to_string()), 2, tool));
        key(&mut t, "Escape", json!({}));
        t.frames(3);
        assert_eq!(shown(&t).0, "proof");
        assert_eq!((lines(&mut t, "ooo").len(), lines(&mut t, "hon").len()), (1, 1));
    }
}

#[test]
fn a_letter_goes_along_with_the_word_around_it() {
    use super::page::word_around;
    let text = "no  and/or, yes";
    assert_eq!(word_around(text, 8), Some(("and/ or,".to_string(), 4)));
    assert_eq!((word_around(text, 0), word_around(text, 2), word_around(text, 99)), (Some(("no".to_string(), 0)), None, None));
    assert_eq!(word_around(&"o".repeat(200), 100).map(|(word, at)| word.chars().nth(at)), Some(Some('o')));
}

/// Job 161: the page on paper.
#[test]
fn print_opens_the_dialog_with_the_page_at_the_held_weight() {
    let mut t = started();
    go(&mut t, json!({"place": "proof", "weight": 2}));
    write(&mut t, "noh\n\nhon");
    // The middle of the paper lies below the two paragraphs.
    let paper = element(&mut t, "Paper");
    t.ok("ui.click", json!({"element": paper}));
    t.frames(2);
    chord(&mut t, "p");
    t.frames(3);
    let print = &t.app.printing;
    assert!(print.open);
    // Small empty lines make the gaps between paragraphs.
    let texts: Vec<(&str, f64)> = print.setup.runs.iter().map(|r| (r.text.as_str(), r.size)).filter(|(text, _)| !text.trim().is_empty()).collect();
    assert_eq!(texts, [("noh\n", 44.0), ("hon\n", 11.5)]);
    let bold = masters(&t.app.session)[1].clone();
    assert_eq!(t.app.printing.setup.style, Style::Master(bold));
}

#[test]
fn every_weight_stands_below_the_other_under_its_name() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "noh");
    let button = element(&mut t, "Every weight");
    t.ok("ui.click", json!({"element": button}));
    t.frames(4);
    assert_eq!(lines(&mut t, "noh").len(), 3, "Light, Medium and Bold");
}

/// A font drawn at two widths has the styles of both on the page. A press on a letter of the narrow Bold opens it there, and
/// the page is the same after Escape.
#[test]
fn every_style_has_the_other_widths_and_a_press_leads_to_them() {
    let mut t = started();
    t.app.session = crate::places::testing::two_axes();
    t.frames(3);
    go(&mut t, json!({"place": "proof", "weight": 1}));
    write(&mut t, "noh");
    assert!(found(&mut t, "Every weight").is_none());
    press(&mut t, "Every style");
    // Small enough for all of them to show.
    t.app.places.as_mut().unwrap().first.made.get_mut("proof").unwrap().restore(&json!({"size": 0.5}));
    t.frames(4);
    let all = lines(&mut t, "noh");
    assert_eq!(all.len(), 5, "Light, Medium and Bold, Narrow Light and Narrow Bold");
    t.ok("ui.click", json!({"element": all[4]}));
    t.frames(6);
    let places = t.app.places.as_ref().unwrap();
    let held = &places.doc.as_ref().unwrap().weights[places.first.focus.weight];
    assert_eq!((places.first.place, &*places.first.focus.glyph, held.drawn.as_deref()), ("edit", "o", Some("m04")));
    key(&mut t, "Escape", json!({}));
    t.frames(4);
    assert_eq!((shown(&t).0, lines(&mut t, "noh").len()), ("proof", 5));
}

/// A letter whose drawings do not blend has a sign at the weights between them, and the page names it; so has one that is
/// made of it. One without a drawing at a drawn weight is told apart.
#[test]
fn letters_without_a_picture_are_named_over_the_page() {
    use glyphcraft_model::{Component, Shape};
    let mut t = started();
    t.app
        .session
        .edit("faults", |font| {
            if let Some(Shape::Path(path)) = font.glyph_mut("o")?.layers.get_mut(1).and_then(|layer| layer.shapes.first_mut()) {
                path.nodes.pop();
            }
            for layer in &mut font.glyph_mut("h")?.layers {
                layer.shapes.push(Shape::Component(Component::new("o", 0.0, 0.0)));
            }
            font.glyph_mut("H")?.layers.retain(|layer| layer.id != "m02");
            Ok(())
        })
        .unwrap();
    t.frames(3);
    go(&mut t, json!({"place": "proof"}));
    let (blend, drawing) = ("No picture where the sign stands: the drawings of", "No picture where the sign stands: there is no drawing of");
    // The weights are Light, Medium between the drawings, and Bold.
    for (weight, text, says) in [
        (0, "nohH", [None, None]),
        (1, "nn", [None, None]),
        (1, "non", [Some("o (Medium)"), None]),
        (1, "nhn", [Some("o (Medium)"), None]),
        (1, "noh", [Some("o (Medium)"), None]),
        (2, "noh", [None, None]),
        (2, "nH", [None, Some("H (Bold)")]),
    ] {
        go(&mut t, json!({"place": "proof", "weight": weight}));
        write(&mut t, text);
        t.frames(4);
        for (start, letters) in [blend, drawing].into_iter().zip(says) {
            assert_eq!(found(&mut t, start).is_some(), letters.is_some(), "{text} at {weight}: {start}");
            if let Some(letters) = letters {
                assert!(found(&mut t, &format!("{start} {letters}")).is_some(), "{text} at {weight}: {letters}");
            }
        }
    }
}

/// A feature has the name it was given in the font; one without has the registered one.
#[test]
fn a_feature_has_the_name_it_was_given() {
    let mut t = started();
    for (tag, code) in [("ss01", "sub n by o;"), ("ss02", "sub o by n;")] {
        t.app.session.execute("font.features.addFeature", &json!({"tag": tag, "code": code})).unwrap();
    }
    t.app
        .session
        .edit("a name", |font| {
            let label = serde_json::from_value(json!({"language": "dflt", "value": "Dotted O"})).unwrap();
            std::sync::Arc::make_mut(&mut font.features).features[0].labels = vec![label];
            Ok(())
        })
        .unwrap();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "noh");
    // The features show when the preview font is built.
    let mut there = false;
    for _ in 0..200 {
        t.frames(1);
        there = found(&mut t, "Dotted O ss01").is_some();
        if there {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(there && found(&mut t, "Stylistic Set 2 ss02").is_some());
}

/// Without A and a the row of weights shows the first capital and the first small letter that are drawn.
#[test]
fn the_row_of_weights_shows_letters_the_font_has() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    t.frames(3);
    let mut places = t.app.places.take().unwrap();
    let letters = places.with(&mut t.app, false, |made, cx| made.weight_letters(cx)).unwrap();
    assert_eq!(letters.iter().map(|name| &**name).collect::<Vec<_>>(), ["H", "h"]);
    t.app.places = Some(places);
}

#[test]
fn a_page_is_kept_in_the_font_until_it_is_as_at_first() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    let before = steps(&t);
    write(&mut t, "noh\n\nhon");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!(null), before));
    keep(&mut t, "Kept in this font");
    write(&mut t, "ooo");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!({"story": "ooo"}), before + 2));
    press(&mut t, "As it was at first");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!(null), before + 3));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(lines(&mut t, "ooo").len(), 1);
}

#[test]
fn the_page_scrolls_with_two_fingers_and_page_down_and_a_pinch_sets_its_size() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, &format!("ooo\n\n{}", "hon\n\n".repeat(80)));
    let paper = rect(&mut t, "Paper");
    t.frame_with(vec![egui::Event::PointerMoved(paper.center())]);
    let first = rect(&mut t, "ooo");
    swipe(&mut t, paper.center(), egui::vec2(0.0, -40.0));
    let now = rect(&mut t, "ooo");
    assert!((now.min.y - first.min.y + 40.0).abs() < 1.0, "{first:?} {now:?}");
    swipe(&mut t, paper.center(), egui::vec2(0.0, 40.0));
    pinch(&mut t, paper.center(), 1.25);
    let large = rect(&mut t, "ooo");
    assert!((large.height() / first.height() - 1.25).abs() < 0.02, "{first:?} {large:?}");
    chord(&mut t, "0");
    assert!((rect(&mut t, "ooo").height() - first.height()).abs() < 0.5);
    // Outside the text field the key is the page's. A click beside the lines leaves the field and opens no letter.
    t.ok("ui.click", json!({"x": paper.left() + 12.0, "y": paper.center().y}));
    t.frames(3);
    key(&mut t, "PageDown", json!({}));
    t.frames(30);
    let down = found(&mut t, "ooo");
    assert!(down.is_none_or(|r| r.min.y < first.min.y - 300.0), "{first:?} {down:?}");
}

/// A letter with color layers has its colors on the page, until the page is set in black.
#[test]
fn a_letter_in_color_shows_its_colors_and_the_page_can_be_black() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "noh");
    assert!(found(&mut t, "Black").is_none(), "a font without color has nothing to choose");
    for master in masters(&t.app.session) {
        let params = json!({"glyph": "n", "layer": master, "index": 0, "add": true});
        t.ok("engine.execute", json!({"command": "layer.convertToColorPalette", "params": params}));
    }
    t.ok("engine.execute", json!({"command": "colorPalette.addColor", "params": {"colors": ["#00AA55FF"]}}));
    t.frames(4);
    let pictures = |t: &mut TestApp| {
        t.frames.record_paint();
        t.frame();
        let mut paint = t.frames.take_paint().unwrap();
        // Nobody draws this frame; egui wants to be told that its textures are not needed.
        paint.textures_delta.clear();
        paint.shapes.iter().filter(|s| matches!(&s.shape, egui::Shape::Mesh(m) if m.texture_id != egui::TextureId::default())).count()
    };
    let colored = pictures(&mut t);
    press(&mut t, "Black");
    let black = pictures(&mut t);
    assert_eq!(colored, black + 1, "the letter n is a picture in its colors");
    // The print is black too.
    let paper = element(&mut t, "Paper");
    t.ok("ui.click", json!({"element": paper}));
    t.frames(2);
    chord(&mut t, "p");
    t.frames(3);
    assert!(t.app.printing.open && !t.app.printing.setup.color);
}
