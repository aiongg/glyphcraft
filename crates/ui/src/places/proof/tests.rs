//! Proof, driven the way a person or an agent does.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use std::sync::Arc;

use craft::host::{Host, Picked, ScriptedFiles};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use egui::{Event, Modifiers, PointerButton};
use glyphcraft_engine::file_access::AutomationRoots;
use glyphcraft_engine::interp::InterpOptions;
use glyphcraft_engine::interp::instance::instance_font;
use serde_json::json;

use crate::app::APP;
use crate::dialogs::print::{PageLayout, Paper, Style};
use crate::places::proof::set::Shapers;
use crate::places::shared::store::View;
use crate::places::testing::{
    choose, chord, element, found, go, keep, kept, key, masters, parts, pick_row, pinch, press, rect, said, sides, started, started_with, steps,
    swipe, typed_at_the_start,
};
use crate::testing::TestApp;

/// The place that shows, and its letter.
fn shown(t: &TestApp) -> (&'static str, String) {
    let places = t.app.places.as_ref().unwrap();
    (places.first.place, places.glyph_of(&t.app.view.state, false).to_string())
}

/// Has Proof take `state`, as a workspace does.
fn restore(t: &mut TestApp, state: serde_json::Value) {
    t.app.places.as_mut().unwrap().first.made.get_mut("proof").unwrap().restore(&state);
    t.frames(4);
}

/// Types `text` over the text of the page, which is one's own.
fn write(t: &mut TestApp, text: &str) {
    restore(t, json!({"text": "own"}));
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
    restore(&mut t, json!({"text": "own"}));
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
        restore(&mut t, json!({"leadsTo": choice}));
        // The line's middle is its middle letter.
        let line = lines(&mut t, "ooo").remove(0);
        t.ok("ui.click", json!({"element": line}));
        t.frames(6);
        let places = t.app.places.as_ref().unwrap();
        assert_eq!(
            (shown(&t), places.view_of(&t.app.view.state, false).unwrap().weight, places.first.made["edit"].held_tool()),
            (("edit", "o".to_string()), 2, tool)
        );
        key(&mut t, "Escape", json!({}));
        t.frames(3);
        assert_eq!(shown(&t).0, "proof");
        assert_eq!((lines(&mut t, "ooo").len(), lines(&mut t, "hon").len()), (1, 1));
    }
}

/// Only a letter leads to Edit: a press between two words leaves the page as it is.
#[test]
fn a_press_on_a_space_stays_on_the_page() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "ooo ooo");
    let line = lines(&mut t, "ooo ooo").remove(0);
    t.ok("ui.click", json!({"element": line}));
    t.frames(6);
    assert_eq!(shown(&t).0, "proof");
}

/// A size is the same on every page. Pairs stand whole between their letters: where they have no room in a column there are
/// fewer columns.
#[test]
fn pairs_stand_whole_in_the_size_one_set() {
    let mut t = started();
    t.app.session.execute("kerning.setPair", &json!({"left": "n", "right": "o", "value": -40})).unwrap();
    t.frames(3);
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "hon\n\nnoh");
    restore(&mut t, json!({"points": 40}));
    let text = rect(&mut t, "noh");
    restore(&mut t, json!({"page": "kerning"}));
    for columns in [12, 1] {
        restore(&mut t, json!({"points": 40, "columns": columns}));
        assert_eq!(lines(&mut t, "nnnonn").len(), 1, "{columns}");
        assert!((rect(&mut t, "nnnonn").height() - text.height()).abs() < 0.5);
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
    restore(&mut t, json!({"format": "a3", "points": 10}));
    // The middle of the paper lies below the two paragraphs.
    let paper = element(&mut t, "Paper");
    t.ok("ui.click", json!({"element": paper}));
    t.frames(2);
    chord(&mut t, "p");
    t.frames(3);
    let print = &t.app.printing;
    assert!(print.open);
    let placed = print.setup.placed.as_deref().unwrap();
    let line = |line: &serde_json::Value| {
        let names: Vec<&str> = line["glyphs"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect();
        (names.concat(), line["size"].as_f64().unwrap().round())
    };
    let lines: Vec<(String, f64)> = placed["sheets"][0]["lines"].as_array().unwrap().iter().map(line).collect();
    assert_eq!(lines, [("noh".to_string(), 24.0), ("hon".to_string(), 10.0)], "in the points of the paper");
    let bold = masters(&t.app.session)[1].clone();
    assert_eq!(placed["styles"], json!([{ "master": bold }]));
    assert_eq!((&print.setup.style, print.setup.paper), (&Style::Master(bold), Paper::A3));
}

/// A line of glyphs: its text without spaces, and its left end and baseline.
type Standing = (String, f64, f64);

/// Puts lines in the order of columns.
fn by_columns(mut lines: Vec<Standing>) -> Vec<Standing> {
    lines.sort_by(|a, b| (a.1.round(), a.2).partial_cmp(&(b.1.round(), b.2)).unwrap());
    lines
}

/// The lines on the screen, in points of the window.
fn on_screen(t: &mut TestApp) -> Vec<Standing> {
    let all = t.ok("ui.elements", json!({"role": "label", "limit": 2000}));
    let mut lines = Vec::new();
    for e in all["elements"].as_array().unwrap() {
        let text = e["value"].as_str().unwrap_or_default();
        if !text.trim().is_empty() && text.chars().all(|c| "noh ".contains(c)) {
            // The box of a line ends a part of its height under the baseline, whatever its size.
            let [left, top, _, bottom]: [f64; 4] = serde_json::from_value(e["rect"].clone()).unwrap();
            lines.push((text.replace(' ', ""), left, bottom - (bottom - top) * 0.3 / 1.15));
        }
    }
    by_columns(lines)
}

/// The lines of a print of one sheet as they stand in the file, in points from the top left.
fn on_paper(pdf: &[u8], high: f64) -> Vec<Standing> {
    let text = String::from_utf8_lossy(pdf);
    assert!(text.contains("/Count 1"), "one sheet");
    let words: Vec<&str> = text.split_whitespace().collect();
    let (mut lines, mut name, mut last): (Vec<Standing>, Option<&str>, f64) = (Vec::new(), None, 0.0);
    for (i, word) in words.iter().enumerate() {
        match *word {
            "/Name" => name = Some(words[i + 1].trim_matches(['(', ')'])),
            "EMC" => name = None,
            // A glyph without an outline, such as the space, places nothing.
            "cm" => {
                let Some(name) = name else { continue };
                let (x, y): (f64, f64) = (words[i - 2].parse().unwrap(), high - words[i - 1].parse::<f64>().unwrap());
                match lines.last_mut() {
                    Some(line) if (line.2 - y).abs() < 0.01 && x > last => line.0.push_str(name),
                    _ => lines.push((name.to_string(), x, y)),
                }
                last = x;
            }
            _ => {}
        }
    }
    by_columns(lines)
}

/// Prints the page and gives the file.
fn print(t: &mut TestApp) -> Vec<u8> {
    press(t, "Print…");
    for _ in 0..500 {
        t.frames(1);
        let print = &t.app.printing;
        assert_eq!((print.open, &print.error), (true, &None));
        if let Some(pages) = &print.pages {
            return pages.pdf.to_vec();
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("no pages");
}

/// The print has the lines and columns of the page, with its line spacing, at a weight between the drawings and with
/// every style below the other.
#[test]
fn the_print_has_the_lines_and_columns_of_the_page() {
    let mut t = started();
    go(&mut t, json!({"place": "proof", "weight": 1}));
    write(&mut t, &format!("noh\n\n{}", "hon ".repeat(400)));
    // The whole sheet shows.
    let set = json!({"format": "a4", "points": 9, "lead": 300, "columns": 3, "zoom": 0.25});
    for (page, columns, least) in [("text", 2, 20), ("styles", 1, 3)] {
        restore(&mut t, json!({"page": page}));
        restore(&mut t, set.clone());
        let mut same = None;
        // The lines are set again when the preview fonts of the drawings are there.
        for _ in 0..50 {
            let before = on_screen(&mut t);
            let pdf = print(&mut t);
            t.ok("engine.execute", json!({"command": "file.print", "params": {"close": true}}));
            t.frames(3);
            if on_screen(&mut t) == before {
                same = Some((before, on_paper(&pdf, 841.89)));
                break;
            }
        }
        let (screen, paper) = same.unwrap();
        let texts = |lines: &[Standing]| lines.iter().map(|line| line.0.clone()).collect::<Vec<String>>();
        assert_eq!(texts(&screen), texts(&paper), "{page}");
        assert!(screen.len() >= least, "{page}: {}", screen.len());
        let mut lefts: Vec<i64> = paper.iter().map(|line| line.1.round() as i64).collect();
        lefts.dedup();
        assert!(lefts.len() >= columns, "{page}: {lefts:?}");
        // How large a point of the paper shows, from the two lines that are furthest apart in the order.
        let (first, last) = (0, screen.len() - 1);
        let far = |lines: &[Standing]| (lines[last].1 - lines[first].1).hypot(lines[last].2 - lines[first].2);
        let point = far(&screen) / far(&paper);
        for (shown, printed) in screen.iter().zip(&paper) {
            let off = |of: fn(&Standing) -> f64| (of(shown) - of(&screen[first])) - point * (of(printed) - of(&paper[first]));
            assert!(off(|line| line.1).abs() < 0.3 && off(|line| line.2).abs() < 0.3, "{page}: {shown:?} {printed:?} at {point}");
        }
    }
}

/// A drawing that is left out of the interpolation is not in what is exported, so Proof has neither its outline nor its width,
/// at its own weight and at those beside it. Edit has the drawing.
#[test]
fn a_drawing_that_is_left_out_is_not_in_proof() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    // The two drawings of the test font are alike but for their width.
    t.ok("engine.execute", json!({"command": "spacing.setLeftSidebearing", "params": {"glyphs": ["n"], "layer": bold, "value": 90}}));
    let leave = json!({"glyph": "n", "source": bold, "active": false});
    t.ok("engine.execute", json!({"command": "glyph.setSourceActive", "params": leave}));
    // Light alone is left, so the style between has its width as well.
    let light = width_of_n(&t, 0);
    let made = instance_font(t.app.session.font().unwrap(), 0, &InterpOptions::default()).unwrap();
    assert_eq!(made.glyph("n").unwrap().layers[0].width, light);
    assert_ne!(width_of_n(&t, 1), light);
    for weight in [2, 1] {
        go(&mut t, json!({"place": "proof", "weight": weight}));
        write(&mut t, "no");
        assert_eq!(second_stands(&mut t, light), Some(light), "{weight}");
    }
    let view = t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap();
    let bold = view.at(2);
    assert_eq!((bold.get("n").width, bold.finished().get("n").width), (width_of_n(&t, 1), light));
    let right = |view: &View| view.get("n").bounds.unwrap().x1;
    assert_ne!(right(&bold), right(&view.at(0)));
    assert_eq!(right(&bold.finished()), right(&view.at(0)));
}

/// A mark over a letter whose drawing is left out sits where the letter that shows has its anchor, not where the drawing has it.
#[test]
fn a_mark_sits_on_the_letter_that_proof_shows() {
    let mut t = started_with(parts());
    let bold = masters(&t.app.session)[1].clone();
    let anchor = |t: &TestApp, master: usize| {
        let font = t.app.session.font().unwrap();
        font.glyph("a").unwrap().layer(&font.masters[master].id).unwrap().anchors[0].x
    };
    let (light, drawn) = (anchor(&t, 0), anchor(&t, 1));
    assert_ne!(light, drawn);
    go(&mut t, json!({"place": "proof", "weight": 2}));
    write(&mut t, "a\u{301}");
    assert_eq!(second_stands(&mut t, drawn), Some(drawn), "Bold is drawn");
    t.ok("engine.execute", json!({"command": "glyph.setSourceActive", "params": {"glyph": "a", "source": bold, "active": false}}));
    assert_eq!(second_stands(&mut t, light), Some(light));
}

/// A drawing that is left out while the first preview fonts are built has those of the finished font: builds nobody waits for
/// any more keep no place.
#[test]
fn a_drawing_left_out_during_the_first_builds_has_its_preview_fonts() {
    let mut t = started();
    let bold = masters(&t.app.session)[1].clone();
    let mut shapers = Shapers::default();
    let mut whole = |t: &mut TestApp| {
        let mut places = t.app.places.take().unwrap();
        places.read(&mut t.app);
        // Medium is made of both drawings.
        let setting = places.with(&mut t.app, false, |_, cx| cx.finished(|cx| shapers.of(cx, 1)));
        t.app.places = Some(places);
        setting.unwrap().whole
    };
    whole(&mut t);
    t.app.session.execute("glyph.setSourceActive", &json!({"glyph": "n", "source": bold, "active": false})).unwrap();
    let there = (0..500).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        whole(&mut t)
    });
    assert!(there);
}

/// Where the second glyph of the first line stands on the printed page, once that is `there`: the preview fonts of the drawings
/// come one after the other.
fn second_stands(t: &mut TestApp, there: f64) -> Option<f64> {
    let mut second = None;
    for _ in 0..200 {
        press(t, "Print…");
        second = t.app.printing.setup.placed.as_deref().unwrap()["sheets"][0]["lines"][0]["offsets"][1].as_f64();
        t.ok("engine.execute", json!({"command": "file.print", "params": {"close": true}}));
        t.frames(3);
        if second == Some(there) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    second
}

/// The width of n in the drawing of a master.
fn width_of_n(t: &TestApp, master: usize) -> f64 {
    let font = t.app.session.font().unwrap();
    font.glyph("n").unwrap().layer(&font.masters[master].id).unwrap().width
}

/// Card Q1: a press on a page shows it. The glyph table has every glyph, and prints with the cells it has.
#[test]
fn the_pages_of_the_pane_show_and_the_glyph_table_prints_with_its_cells() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "noh");
    press(&mut t, "Waterfall");
    assert!(lines(&mut t, "noh").len() >= 7, "the line in the sizes that fit the window");
    press(&mut t, "Glyph table");
    assert_eq!((lines(&mut t, "noh").len(), lines(&mut t, "o").len()), (0, 1));
    // The keys of the pages are named in the menu of the panel, and do the same.
    key(&mut t, "ArrowUp", json!({}));
    assert!(lines(&mut t, "noh").len() >= 7);
    press(&mut t, "Panel Menu");
    press(&mut t, "Next Page");
    assert_eq!(lines(&mut t, "noh").len(), 0);
    let glyphs = t.app.session.font().unwrap().glyphs.len();
    press(&mut t, "Print…");
    assert!(t.app.printing.open);
    let setup = &t.app.printing.setup;
    assert_eq!((setup.layout, setup.paper), (PageLayout::Placed, Paper::A4));
    let sheet = &setup.placed.as_deref().unwrap()["sheets"][0];
    let count = |key: &str| sheet[key].as_array().unwrap().len();
    assert_eq!((count("lines"), count("boxes")), (glyphs, glyphs));
    assert_eq!(sheet["lines"][0]["middle"], true);
}

/// The sample fills the columns of the first sheet; one's own text comes once.
#[test]
fn a_sample_fills_the_page_and_the_settings_of_the_paper_set_it_again() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    let labels = |t: &mut TestApp| {
        let all = t.ok("ui.elements", json!({"role": "label", "limit": 2000}));
        all["elements"].as_array().unwrap().len()
    };
    let sample = labels(&mut t);
    write(&mut t, "noh\n\nhon");
    assert!(sample > labels(&mut t) + 5, "{sample}");
    // Beside a second column the line of a paragraph is shorter.
    write(&mut t, &format!("noh\n\n{}", "hon ".repeat(60)));
    let two = rect(&mut t, "hon hon");
    restore(&mut t, json!({"columns": 1}));
    let one = rect(&mut t, "hon hon");
    assert!(one.width() > 1.7 * two.width(), "{one:?} {two:?}");
}

#[test]
fn every_weight_stands_below_the_other_under_its_name() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    write(&mut t, "noh");
    press(&mut t, "All Instances");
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
    press(&mut t, "All Instances");
    let all = lines(&mut t, "noh");
    assert_eq!(all.len(), 5, "Light, Medium and Bold, Narrow Light and Narrow Bold");
    t.ok("ui.click", json!({"element": all[4]}));
    t.frames(6);
    let places = t.app.places.as_ref().unwrap();
    let view = places.view_of(&t.app.view.state, false).unwrap();
    let held = view.weight().unwrap();
    assert_eq!((places.first.place, &*places.glyph_of(&t.app.view.state, false), held.drawn.as_deref()), ("edit", "o", Some("m04")));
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
    let (blend, drawing) = ("Masters don’t match:", "No drawing:");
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
    // The section is folded at first. The bar has a place of this name too, at the left.
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let heads = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Features");
    let head = heads.max_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap())).unwrap()["id"].clone();
    t.ok("ui.click", json!({"element": head}));
    // The features show when the preview font is built.
    let mut there = false;
    for _ in 0..200 {
        t.frames(1);
        there = found(&mut t, "Dotted O").is_some();
        if there {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(there && found(&mut t, "Stylistic Set 2").is_some());
}

#[test]
fn a_text_is_kept_in_the_font_until_it_is_removed() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    let before = steps(&t);
    write(&mut t, "noh\n\nhon");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!(null), before));
    keep(&mut t, "Saved in this font");
    write(&mut t, "ooo");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!({"own": "ooo"}), before + 2));
    press(&mut t, "Delete Text");
    assert_eq!((kept(&t, "proof.texts"), steps(&t)), (json!(null), before + 3));
    t.ok("ui.menu.invoke", json!({"command": "edit.undo"}));
    t.frames(3);
    assert_eq!(lines(&mut t, "ooo").len(), 1);
}

/// Remove Text takes the text that shows, from the font and this computer when both have it. Another one this computer has
/// in its place stays, and shows. Undo brings back all that went.
#[test]
fn remove_text_takes_what_shows_and_undo_brings_it_back() {
    let texts = |text: Option<&str>| text.map_or(json!({}), |text| json!({"own": text}));
    let kept_now = |t: &TestApp| (kept(t, "proof.texts"), t.app.places.as_ref().unwrap().first.made["proof"].work().remove(0).1);
    for (font, own) in [(Some("ooo"), Some("hon")), (Some("ooo"), Some("ooo")), (Some("ooo"), None), (None, Some("hon"))] {
        let mut t = started();
        if font.is_some() {
            let set = json!({"name": "proof.texts", "value": texts(font)});
            t.ok("engine.execute", json!({"command": "font.record.set", "params": set}));
        }
        go(&mut t, json!({"place": "proof"}));
        t.app.places.as_mut().unwrap().first.made.get_mut("proof").unwrap().take_work("proof.texts", &texts(own));
        restore(&mut t, json!({"text": "own"}));
        let (shown, before) = (font.or(own).unwrap(), kept_now(&t));
        assert_eq!(lines(&mut t, shown).len(), 1, "{font:?} {own:?}");

        press(&mut t, "Delete Text");
        let stays = own.filter(|_| font.is_some() && own != font);
        assert_eq!(kept_now(&t), (json!(null), texts(stays)), "{font:?} {own:?}");
        assert_eq!(lines(&mut t, shown).len(), 0, "{font:?} {own:?}");
        if let Some(stays) = stays {
            assert_eq!(lines(&mut t, stays).len(), 1);
        }

        chord(&mut t, "z");
        t.frames(4);
        assert_eq!(kept_now(&t), before, "{font:?} {own:?}");
        assert_eq!(lines(&mut t, shown).len(), 1, "{font:?} {own:?}");
    }
}

/// What went with Remove Text comes back with Undo and goes again with Redo, in turn with the steps of the font, whatever is
/// typed or done in between.
#[test]
fn a_removed_text_follows_undo_and_redo() {
    // What is done, then the text of the font, the one of this computer, and whether the width of n is another one.
    type Then = (&'static str, Option<&'static str>, Option<&'static str>, bool);
    let (ooo, hon, noh) = (Some("ooo"), Some("hon"), Some("noh"));
    let cases: [(Option<&str>, Option<&str>, &[Then]); 8] = [
        (ooo, ooo, &[("Delete Text", None, None, false), ("Undo", ooo, ooo, false), ("Redo", None, None, false), ("Undo", ooo, ooo, false)]),
        (ooo, hon, &[("Delete Text", None, hon, false), ("Undo", ooo, hon, false), ("Redo", None, hon, false)]),
        (None, hon, &[("Delete Text", None, None, false), ("Undo", None, hon, false), ("Redo", None, None, false), ("Undo", None, hon, false)]),
        (None, hon, &[("Delete Text", None, None, false), ("type", None, noh, false), ("Undo", None, hon, false), ("Redo", None, noh, false)]),
        (ooo, ooo, &[("Delete Text", None, None, false), ("type", None, noh, false), ("Undo", ooo, ooo, false), ("Redo", None, noh, false)]),
        (
            None,
            hon,
            &[
                ("Delete Text", None, None, false),
                ("widen", None, None, true),
                ("Undo", None, None, false),
                ("Undo", None, hon, false),
                ("Redo", None, None, false),
                ("Redo", None, None, true),
            ],
        ),
        // A step older than the text goes elsewhere, and another one is made.
        (
            None,
            hon,
            &[
                ("Delete Text", None, None, false),
                ("undo elsewhere", None, None, false),
                ("widen", None, None, true),
                ("Undo", None, None, false),
                ("Undo", None, hon, false),
            ],
        ),
        // The history keeps the last step only, so it is as long after another one.
        (
            None,
            hon,
            &[
                ("trim", None, None, false),
                ("Delete Text", None, None, false),
                ("widen", None, None, true),
                ("Undo", None, None, false),
                ("Undo", None, hon, false),
            ],
        ),
    ];
    let texts = |text: Option<&str>| text.map_or(json!({}), |text| json!({"own": text}));
    for (font, own, acts) in cases {
        let mut t = started();
        if font.is_some() {
            t.ok("engine.execute", json!({"command": "font.record.set", "params": {"name": "proof.texts", "value": texts(font)}}));
        }
        go(&mut t, json!({"place": "proof"}));
        t.app.places.as_mut().unwrap().first.made.get_mut("proof").unwrap().take_work("proof.texts", &texts(own));
        restore(&mut t, json!({"text": "own"}));
        let width = sides(&t, "n", 0).1;
        let widen = |t: &mut TestApp, to: f64| {
            t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["n"], "value": to}}));
            t.frames(4);
        };
        let mut done = Vec::new();
        for (act, in_font, on_computer, wider) in acts {
            done.push(*act);
            match *act {
                "type" => write(&mut t, "noh"),
                "widen" => widen(&mut t, width + 100.0),
                "undo elsewhere" => {
                    t.ok("engine.execute", json!({"command": "edit.undo"}));
                    t.frames(4);
                }
                "trim" => {
                    t.app.session.set_undo_budget_for_tests(0);
                    t.ok("engine.execute", json!({"command": "spacing.setWidth", "params": {"glyphs": ["o"], "value": 700}}));
                    t.frames(4);
                    assert_eq!(steps(&t), 1);
                    continue;
                }
                button => press(&mut t, button),
            }
            let work = t.app.places.as_ref().unwrap().first.made["proof"].work().remove(0).1;
            let now = (kept(&t, "proof.texts"), work, sides(&t, "n", 0).1 != width);
            let font_has = in_font.map_or(json!(null), |text| texts(Some(text)));
            assert_eq!(now, (font_has, texts(*on_computer), *wider), "{font:?} {own:?} {done:?}");
            if let Some(shown) = in_font.or(*on_computer) {
                assert_eq!(lines(&mut t, shown).len(), 1, "{font:?} {own:?} {done:?}");
            }
        }
    }
}

/// What went with Remove Text follows the removal's own step, not one made after it; a removal that was turned away has
/// none, and follows no later step of the same name.
#[test]
fn a_removed_text_keeps_to_the_step_of_its_removal() {
    let ooo = json!({"own": "ooo"});
    for refused in [false, true] {
        let mut t = started();
        t.ok("engine.execute", json!({"command": "font.record.set", "params": {"name": "proof.texts", "value": ooo}}));
        go(&mut t, json!({"place": "proof"}));
        t.app.places.as_mut().unwrap().first.made.get_mut("proof").unwrap().take_work("proof.texts", &ooo);
        restore(&mut t, json!({"text": "own"}));
        let computer = |t: &TestApp| t.app.places.as_ref().unwrap().first.made["proof"].work().remove(0).1;
        let at = rect(&mut t, "Delete Text").center();
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        t.frame_with(vec![Event::PointerMoved(at), button(true)]);
        t.frames(2);
        t.frame_with(vec![button(false)]);
        assert!(!t.app.sent.is_empty(), "the removal is on its way");

        // Before the next frame of the window, the removal is turned away, or runs and another step comes after it.
        let width = json!({"glyphs": ["o"], "value": 700});
        if refused {
            t.app.sent.clear();
            t.frames(4);
            let later = json!({"label": "Delete Text", "steps": [{"command": "spacing.setWidth", "params": width}]});
            t.app.session.execute("command.batch", &later).unwrap();
        } else {
            t.app.drain();
            t.app.session.execute("spacing.setWidth", &width).unwrap();
        }
        t.frames(4);
        t.ok("engine.execute", json!({"command": "edit.undo"}));
        t.frames(4);
        assert_eq!(computer(&t), json!({}), "the later step was taken back, refused: {refused}");
        if !refused {
            t.ok("engine.execute", json!({"command": "edit.undo"}));
            t.frames(4);
            assert_eq!((kept(&t, "proof.texts"), computer(&t)), (ooo.clone(), ooo.clone()));
        }
    }
}

/// Undo of Remove Text says that it set aside what was typed since, and how long Redo has it: not after a new text.
#[test]
fn undo_says_that_it_set_a_text_aside() {
    for typed in [false, true] {
        let mut t = started();
        go(&mut t, json!({"place": "proof"}));
        write(&mut t, "hon");
        press(&mut t, "Delete Text");
        if typed {
            write(&mut t, "noh");
        }
        press(&mut t, "Undo");
        let says = said(&mut t).as_str().is_some_and(|said| said.starts_with("The text you typed since is set aside"));
        assert_eq!((says, lines(&mut t, "hon").len()), (typed, 1));
        if typed {
            write(&mut t, "ooo");
            t.app.fire(CommandRef::new("edit.redo"));
            t.frames(3);
            assert_eq!((lines(&mut t, "ooo").len(), lines(&mut t, "noh").len()), (1, 0));
        }
    }
}

/// The rows of the list `name`, which it closes again.
fn rows(t: &mut TestApp, name: &str) -> Vec<String> {
    let names = |t: &mut TestApp| -> Vec<String> {
        let all = t.ok("ui.elements", json!({"limit": 2000}));
        let all = all["elements"].as_array().unwrap().iter().filter(|e| e["role"].as_str().is_some_and(|r| r.starts_with("menuItem")));
        all.map(|e| e["label"].as_str().unwrap_or_default().to_string()).collect()
    };
    let before = names(t);
    press(t, name);
    let shown = names(t).into_iter().filter(|name| !before.contains(name)).collect();
    key(t, "Escape", json!({}));
    t.frames(4);
    shown
}

/// Opens the menu of the pane, which stands furthest to the right.
fn open_menu(t: &mut TestApp) {
    let all = t.ok("ui.elements", json!({"limit": 2000}));
    let menus = all["elements"].as_array().unwrap().iter().filter(|e| e["label"] == "Panel Menu");
    let dots = menus.max_by(|a, b| a["rect"][0].as_f64().unwrap().total_cmp(&b["rect"][0].as_f64().unwrap())).unwrap();
    t.ok("ui.click", json!({"element": dots["id"]}));
    t.frames(4);
}

/// Save as Template… asks for a name; the menu then takes the settings back, also in a font without the instance, replaces and
/// deletes them. What the template was saved without is as at first again.
#[test]
fn a_template_brings_the_settings_back_in_another_font() {
    let mut t = started();
    go(&mut t, json!({"place": "proof", "weight": 2}));
    let set = json!({"page": "text", "text": "capitals", "columns": {"text": 3}, "paper": "cream", "lead": 120, "features": {"onum": true}});
    restore(&mut t, set.clone());
    open_menu(&mut t);
    pick_row(&mut t, "Save as Template…");
    t.ok("ui.dialog.set", json!({"field": "saveAs", "value": "Mine"}));
    t.ok("ui.dialog.confirm", json!({}));
    t.frames(3);
    let state = |t: &TestApp| t.app.places.as_ref().unwrap().first.made["proof"].save();
    let weight = |t: &TestApp| t.app.places.as_ref().unwrap().view_of(&t.app.view.state, false).unwrap().weight;
    let saved = state(&t);
    let change = |t: &mut TestApp| {
        restore(t, json!({"page": "kerning", "text": "sample", "columns": {"text": 1}, "points": {"text": 30}, "paper": "black", "features": {}}));
        go(t, json!({"place": "proof", "weight": 0}));
    };
    let menu = |t: &mut TestApp, row: &str| {
        open_menu(t);
        pick_row(t, row);
        pick_row(t, "Mine");
        t.frames(4);
    };
    change(&mut t);
    menu(&mut t, "Apply Template");
    assert_eq!((state(&t), weight(&t)), (saved.clone(), 2));

    // A font of one master has no such instance: the held one stays.
    t.ok("engine.execute", json!({"command": "file.new", "params": {}}));
    t.frames(3);
    go(&mut t, json!({"place": "proof"}));
    change(&mut t);
    menu(&mut t, "Apply Template");
    assert_eq!((state(&t), weight(&t)), (saved, 0));

    restore(&mut t, json!({"paper": "white"}));
    menu(&mut t, "Replace Template");
    let kept = |t: &TestApp| t.app.places.as_ref().unwrap().stored_value()["work"]["proof.templates"].clone();
    assert_eq!((&kept(&t)["Mine"]["paper"], &kept(&t)["Mine"]["features"]), (&json!("white"), &set["features"]));
    let none = json!({"command": "places.proofTemplate", "params": {"name": "Other"}});
    assert!(t.error("engine.execute", none).contains("no template"));
    menu(&mut t, "Delete Template");
    assert_eq!(kept(&t), json!(null));
}

/// The list of the texts, whose value is the one that shows.
fn text_list(t: &mut TestApp) -> serde_json::Value {
    let all = t.ok("ui.elements", json!({"role": "comboBox", "limit": 2000}));
    all["elements"].as_array().unwrap().iter().find(|e| e["label"] == "Text").unwrap().clone()
}

/// Picks `what` in the list of the texts. A row of the pages begins with the same word.
fn take_text(t: &mut TestApp, what: &str) {
    let list = text_list(t);
    t.ok("ui.click", json!({"element": list["id"]}));
    t.frames(4);
    pick_row(t, what);
}

/// Runs frames until `done` holds: a file is read on another thread.
fn until(t: &mut TestApp, mut done: impl FnMut(&mut TestApp) -> bool) {
    for _ in 0..600 {
        if done(t) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        t.frames(2);
    }
    panic!("it did not come");
}

/// What the Proof of `side` keeps: which text it shows, and its file.
fn shows_file(t: &TestApp, side: &str) -> serde_json::Value {
    let state = t.app.places.as_ref().unwrap().stored_value()["last"][side]["states"]["proof"].clone();
    json!([state["text"], state["file"]])
}

/// From File… asks for a file, the page shows its text, and the list names it. It is read again when one comes back to it.
/// One that is no text changes nothing, and one that is gone leaves the sample text.
#[test]
fn the_text_of_a_file_shows_and_the_list_names_it() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-proof-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Story.txt");
    std::fs::write(&file, "\u{feff}ooo\r\n\r\nhon\r\n").unwrap();
    let mut t = started();
    let chooser = Arc::new(ScriptedFiles::held());
    t.app.host = Arc::new(Host::builder(APP).files(chooser.clone()).build());
    go(&mut t, json!({"place": "proof"}));
    take_text(&mut t, "From File…");
    chooser.answer(Picked::Paths(vec![file.clone()])).unwrap();
    until(&mut t, |t| lines(t, "ooo").len() == 1);
    assert_eq!((lines(&mut t, "ooo").len(), lines(&mut t, "hon").len()), (1, 1));
    assert_eq!(text_list(&mut t)["value"], "Story.txt");

    std::fs::write(&file, "nono").unwrap();
    take_text(&mut t, "Uppercase and figures");
    take_text(&mut t, "Story.txt");
    until(&mut t, |t| lines(t, "nono").len() == 1);
    assert_eq!(lines(&mut t, "ooo").len(), 0);

    let picture = dir.join("Picture.png");
    std::fs::write(&picture, [0x89, b'P', b'N', b'G', 0, 0]).unwrap();
    go(&mut t, json!({"place": "proof", "path": picture}));
    until(&mut t, |t| said(t).to_string().contains("Text not read"));
    assert_eq!(lines(&mut t, "nono").len(), 1);
    assert_eq!(shows_file(&t, "first"), json!(["file", file]));
    std::fs::remove_dir_all(&dir).unwrap();
    take_text(&mut t, "Uppercase and figures");
    take_text(&mut t, "Story.txt");
    until(&mut t, |t| said(t) == json!("Can’t read Story.txt: the sample text shows instead"));
    assert_eq!(shows_file(&t, "first"), json!(["sample", file]));
}

/// The window with Proof on both sides, each with a file of its own in the folder `out` of `dir`, and the workspace `Both` and
/// the template `Far` kept with them. Then requests are confined to the folder `in`.
fn two_files(dir: &std::path::Path) -> (TestApp, [std::path::PathBuf; 2]) {
    let _ = std::fs::remove_dir_all(dir);
    for folder in ["in", "out"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let files = ["One.txt", "Two.txt"].map(|name| dir.join("out").join(name));
    std::fs::write(&files[0], "ooo").unwrap();
    std::fs::write(&files[1], "nono").unwrap();
    let mut t = started();
    go(&mut t, json!({"place": "proof", "path": files[0]}));
    go(&mut t, json!({"place": "proof", "second": true, "path": files[1]}));
    until(&mut t, |t| (lines(t, "ooo").len(), lines(t, "nono").len()) == (1, 1));
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"saveAs": "Both"}}));
    t.ok("engine.execute", json!({"command": "places.proofTemplate", "params": {"saveAs": "Far", "second": false}}));
    t.confine(AutomationRoots::new(Some(&dir.join("in")), Some(&dir.join("in"))).unwrap());
    (t, files)
}

/// Each side keeps the file it shows. A request confined to folders that brings files of the person's back does not read them,
/// and they are not lost: the page has their text once the person did something.
#[test]
fn both_sides_keep_their_files_and_those_of_the_person_wait_for_the_person() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-proof-sides-{}", std::process::id()));
    let (mut t, files) = two_files(&dir);
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"name": "Both"}}));
    t.frames(6);
    let sides = |t: &TestApp| [shows_file(t, "first"), shows_file(t, "second")];
    let both = [json!(["file", files[0]]), json!(["file", files[1]])];
    assert_eq!((sides(&t), lines(&mut t, "ooo").len()), (both.clone(), 0));
    assert!(!said(&mut t).to_string().contains("One.txt"));
    t.by_person();
    until(&mut t, |t| (lines(t, "ooo").len(), lines(t, "nono").len()) == (1, 1));
    assert_eq!(sides(&t), both);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A request that hands back the window as it read it, in which it was not told the files of the person's, takes none away.
#[test]
fn the_files_of_the_person_stay_when_a_request_hands_the_window_back() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-proof-back-{}", std::process::id()));
    let (mut t, files) = two_files(&dir);
    let told = |t: &mut TestApp| t.ok("ui.inspect", json!({}))["places"]["window"].clone();
    let window = told(&mut t);
    assert!(!window.to_string().contains("One.txt"), "{window}");
    t.ok("engine.execute", json!({"command": "places.arrange", "params": {"window": window}}));
    t.frames(6);
    assert_eq!([shows_file(&t, "first"), shows_file(&t, "second")], [json!(["file", files[0]]), json!(["file", files[1]])]);
    let window = told(&mut t);
    assert!(!window.to_string().contains("One.txt"), "{window}");
    t.by_person();
    until(&mut t, |t| (lines(t, "ooo").len(), lines(t, "nono").len()) == (1, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file that takes long to read does not take the place of a text or a template one chose since.
#[test]
fn a_slow_file_gives_way_to_what_was_chosen_after_it() {
    use super::text_file::Contents;
    use super::{Proof, ProofWords, Wording};
    use crate::places::PlaceCx;

    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    let mut places = t.app.places.take().unwrap();
    type Step = fn(&mut Proof, &mut PlaceCx<'_>);
    let since: [(Step, Wording); 4] = [
        (|_, _| {}, Wording::File),
        (|proof, _| proof.take(Wording::Capitals), Wording::Capitals),
        (|proof, _| proof.take(Wording::Own), Wording::Own),
        (|proof, cx| proof.apply(&json!({"text": "capitals"}), cx), Wording::Capitals),
    ];
    for (choose, shows) in since {
        let mut proof = Proof::default();
        let land = proof.file.choose_slowly("/Slow.txt");
        let done = places.with(&mut t.app, false, |_, cx| {
            proof.follow_file(cx, &ProofWords::english());
            choose(&mut proof, cx);
            land(Ok(Contents { text: "ooo".into(), whole: true }));
            proof.follow_file(cx, &ProofWords::english());
        });
        assert!(done.is_some());
        assert_eq!((proof.wording, proof.file.name().is_some()), (shows, shows == Wording::File));
    }
    t.app.places = Some(places);
}

/// A template with a file outside the folders of a request is refused, and nothing changes.
#[test]
fn a_request_applies_no_template_with_a_file_from_elsewhere() {
    let dir = std::env::temp_dir().join(format!("glyphcraft-ui-proof-far-{}", std::process::id()));
    let (mut t, _) = two_files(&dir);
    restore(&mut t, json!({"text": "capitals", "paper": "black"}));
    let state = |t: &TestApp| t.app.places.as_ref().unwrap().first.made["proof"].save();
    let before = state(&t);
    let error = t.error("engine.execute", json!({"command": "places.proofTemplate", "params": {"name": "Far", "second": false}}));
    assert!(error.contains("outside the folders"), "{error}");
    t.frames(4);
    assert_eq!(state(&t), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Texts of the pages that once had one each stand under My texts, each once, beside the one that was there. They stay
/// apart, and what a computer keeps is the same after any number of starts.
#[test]
fn texts_of_former_pages_stand_under_my_texts() {
    let mut t = started();
    go(&mut t, json!({"place": "proof"}));
    let work = |t: &TestApp| t.app.places.as_ref().unwrap().first.made["proof"].work().remove(0).1;
    let take = |t: &mut TestApp, work: &serde_json::Value| {
        t.app.places.as_mut().unwrap().first.made.get_mut("proof").unwrap().take_work("proof.texts", work);
        t.frames(4);
    };
    let mut kept = json!({"own": "noh", "story": "hon", "languages": "hon", "capitals": "ooo", "sizes": " "});
    for _ in 0..2 {
        take(&mut t, &kept);
        restore(&mut t, json!({"text": "own"}));
        assert_eq!(rows(&mut t, "My texts"), ["noh", "hon", "ooo"]);
        kept = work(&t);
    }
    assert_eq!(kept, json!({"own": "noh", "story": "hon", "languages": "hon", "capitals": "ooo", "sizes": " "}));
    assert_eq!(lines(&mut t, "noh").len(), 1);
    choose(&mut t, "My texts", "ooo");
    assert_eq!((lines(&mut t, "noh").len(), lines(&mut t, "ooo").len()), (0, 1));
    // An emptied text still is the one that is typed in.
    for (text, now) in [("", ""), ("non", "non")] {
        write(&mut t, text);
        kept["capitals"] = json!(now);
        assert_eq!(work(&t), kept);
    }
    press(&mut t, "Delete Text");
    kept.as_object_mut().unwrap().remove("capitals");
    assert_eq!((work(&t), lines(&mut t, "noh").len()), (kept, 1));
}

/// Without a text of one's own the first one of a former page shows, also one the font keeps, and is typed over where it is.
#[test]
fn a_text_of_a_former_page_in_the_font_shows_and_changes_there() {
    let mut t = started();
    let set = json!({"name": "proof.texts", "value": {"sizes": "ooo"}});
    t.ok("engine.execute", json!({"command": "font.record.set", "params": set}));
    go(&mut t, json!({"place": "proof"}));
    let before = steps(&t);
    restore(&mut t, json!({"text": "own"}));
    assert_eq!((lines(&mut t, "ooo").len(), steps(&t)), (1, before), "to show it changes nothing");
    write(&mut t, "hon");
    assert_eq!(kept(&t, "proof.texts"), json!({"sizes": "hon"}));
    choose(&mut t, "My texts", "New Text");
    write(&mut t, "noh");
    let own = t.app.places.as_ref().unwrap().first.made["proof"].work().remove(0).1;
    assert_eq!((kept(&t, "proof.texts"), own), (json!({"sizes": "hon"}), json!({"own": "noh"})));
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
    assert!(found(&mut t, "Color").is_none(), "a font without color has nothing to choose");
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
    press(&mut t, "Color");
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
