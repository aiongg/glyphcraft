//! Which words a letter is shown in, over fonts with few or many letters.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::rc::Rc;

use glyphcraft_engine::Session;
use serde_json::json;

use super::{AUTOMATIC, Words, around, capitalised, capitals, made_up};
use crate::places::shared::doc::Doc;
use crate::places::testing::font_of;
use glyphcraft_engine::word_lists::WordList;

/// A font with these letters: characters, and ranges as `a:z`.
fn font(letters: &str) -> (Session, Rc<Doc>) {
    let mut s = Session::with_document();
    s.execute("glyph.addGlyphs", &json!({ "text": letters })).unwrap();
    let doc = Doc::read(&mut s, None).unwrap();
    (s, doc)
}

fn look(words: &mut Words, s: &Session, doc: &Doc, letters: &str) -> Vec<String> {
    words.look(s.settings(), doc, None, letters).to_vec()
}

/// A font with these characters and no others.
fn only(letters: &str) -> (Session, Rc<Doc>) {
    let mut s = font_of(&letters.chars().map(u32::from).collect::<Vec<u32>>(), &[]);
    let doc = Doc::read(&mut s, None).unwrap();
    (s, doc)
}

/// The languages whose built-in list has `word`, small or large.
fn languages_of(word: &str) -> Vec<&'static str> {
    let small = word.to_lowercase();
    let lists = glyphcraft_engine::word_lists::built_in().iter();
    lists.filter(|l| l.words.iter().any(|w| w.to_lowercase() == small)).map(|l| l.id.as_str()).collect()
}

const GREEK: &str = "αβγδεζηθικλμνξοπρστυφχψωςάέήίόύώΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡΣΤΥΦΧΨΩ";
const RUSSIAN: &str = "абвгдеёжзийклмнопрстуфхцчшщъыьэюяАБВГДЕЁЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯ";
const LATIN: &str = "a:z A:Z ą ć ę ł ń ó ś ź ż Ż å ä ö ü ß";

#[test]
fn automatic_shows_a_letter_in_words_of_several_languages_that_use_it() {
    let (s, doc) = font(LATIN);
    let mut words = Words::default();
    let n = look(&mut words, &s, &doc, "n");
    assert!(n.len() > 10 && n.iter().all(|w| w.contains('n')), "{n:?}");
    let first: Vec<_> = n.iter().take(4).map(|w| languages_of(w)).collect();
    assert!(!first[0].iter().any(|l| first[1..].iter().all(|more| more.contains(l))), "one language does not fill the start: {n:?}");
    for (letter, word) in [("ż", "żaba"), ("ß", "süß"), ("Ż", "Żywiec")] {
        let found = look(&mut words, &s, &doc, letter);
        assert!(found.iter().any(|w| w == word) && found.iter().all(|w| w.contains(letter)), "{found:?}");
    }
    let found = look(&mut words, &s, &doc, "å");
    assert!(found.len() > 3 && found.iter().all(|w| w.contains('å')), "{found:?}");
    // The first words show the letter at different places, and are short.
    let places: Vec<_> = n.iter().take(4).flat_map(|w| around(w, "n")).map(|(at, _, _)| at).collect();
    assert!(places.iter().any(|p| *p != places[0]), "{n:?}");
    assert!(n.iter().take(3).all(|w| w.chars().count() <= 7), "{n:?}");
}

#[test]
fn capitals_pairs_and_figures_stand_in_words_as_they_are_written() {
    let (s, doc) = font(&format!("{LATIN} zero one two three four five six seven eight nine"));
    let mut words = Words::default();
    let z = look(&mut words, &s, &doc, "Z");
    assert!(z.iter().all(|w| w.contains('Z')) && z.iter().any(|w| w.starts_with('Z')) && z.iter().any(|w| !w.starts_with('Z')), "{z:?}");
    for pair in ["To", "AV", "ry"] {
        let found = look(&mut words, &s, &doc, pair);
        assert!(!found.is_empty() && found.iter().all(|w| w.contains(pair)), "{pair}: {found:?}");
    }
    assert!(look(&mut words, &s, &doc, "7").iter().all(|w| w.contains('7') && w.chars().all(char::is_numeric)));
    assert_eq!(look(&mut words, &s, &doc, "xq"), ["nxqn", "oxqo", "nonxqnon"], "no word holds it");
}

#[test]
fn a_chosen_list_gives_only_its_words_and_one_that_is_gone_counts_as_automatic() {
    let (mut s, doc) = font(LATIN);
    let mut words = Words::default();
    words.choose("de");
    let german = look(&mut words, &s, &doc, "ß");
    assert!(german.contains(&"süß".to_string()), "{german:?}");
    assert_eq!(look(&mut words, &s, &doc, "ż"), ["nżn", "ożo", "nonżnon"]);

    // A change in the settings shows at once.
    s.execute("settings.setWordList", &json!({"list": "de", "words": ["Maß"]})).unwrap();
    assert_eq!(look(&mut words, &s, &doc, "ß"), ["Maß"]);
    s.execute("settings.removeWordList", &json!({"list": "de"})).unwrap();
    assert!(look(&mut words, &s, &doc, "ż").contains(&"żaba".to_string()));
    words.choose(AUTOMATIC);
    assert_eq!(words.choice(), AUTOMATIC);
}

#[test]
fn words_the_font_cannot_set_are_left_out() {
    let (s, doc) = only("noH");
    let mut words = Words::default();
    assert_eq!(look(&mut words, &s, &doc, "n"), ["nnn", "ono", "nonnnon"]);
    let (s, doc) = only(GREEK);
    let greek = look(&mut words, &s, &doc, "ώ");
    assert!(greek.contains(&"ώρα".to_string()), "a font without Latin letters has the words of its own language: {greek:?}");
}

#[test]
fn every_script_has_its_own_words_and_plain_letters() {
    let (s, doc) = only(&format!("{GREEK}{RUSSIAN}קחסר"));
    let mut words = Words::default();
    for (letters, from) in [("ω", &["el"][..]), ("ж", &["ru", "bg", "sr", "uk"][..])] {
        let found = look(&mut words, &s, &doc, letters);
        let own = |w: &String| w.contains(letters) && languages_of(w).iter().any(|l| from.contains(l));
        assert!(found.len() > 3 && found.iter().all(own), "{letters}: {found:?}");
        assert!(!made_up(&found, letters));
    }
    for (letters, plain) in [("ק", ["חקח", "סקס", "חסחקחסח"]), ("ωψω", ["ηωψωη", "οωψωο", "ηοηωψωηοη"]), ("ЪЪ", ["НЪЪН", "ОЪЪО", "НОНЪЪНОН"])]
    {
        let found = look(&mut words, &s, &doc, letters);
        assert_eq!(found, plain);
        assert!(made_up(&found, letters), "{letters}");
    }
    let text = words.text_of(s.settings(), &doc, None);
    let greek = text.iter().take(20).filter(|w| w.chars().any(|c| GREEK.contains(c))).count();
    // A word two languages share stands once, which shifts the turns a little.
    assert!((8..=12).contains(&greek), "the scripts take turns: {text:?}");
}

#[test]
fn the_languages_chosen_for_the_font_give_the_words() {
    let (s, doc) = only(&format!("{GREEK}{RUSSIAN}"));
    let mut words = Words::default();
    let chosen = ["greek/el".to_string(), "thai/th".to_string()];
    let text = words.text_of(s.settings(), &doc, Some(&chosen));
    assert!(!text.is_empty() && text.iter().all(|w| languages_of(w).contains(&"el")), "{text:?}");
    let found = words.look(s.settings(), &doc, Some(&chosen), "ж");
    assert!(!found.is_empty() && !made_up(&found, "ж"), "a letter they lack stands in words of the others: {found:?}");
    let without = ["thai/th".to_string()];
    let text = words.text_of(s.settings(), &doc, Some(&without));
    assert!(text.iter().any(|w| languages_of(w).contains(&"ru")), "a language without a list leaves the choice to the font");
}

#[test]
fn capitals_follow_the_language() {
    let list = |id: &str| WordList { id: id.into(), ..WordList::default() };
    assert_eq!(capitals("ilık", &list("tr")), "İLIK");
    assert_eq!(capitals("ταΐζω", &list("el")), "ΤΑΪΖΩ");
    assert_eq!(capitals("süß", &list("de")), "SÜSS");
    assert_eq!(capitalised("ijzer", &list("nl")), "IJzer");
    assert_eq!(capitalised("", &list("en")), "");
}

/// The first text of a font, over the languages chosen for it.
fn begins(words: &mut Words, s: &Session, doc: &Doc, languages: Option<&[String]>) -> String {
    words.first_of(s.settings(), doc, languages, false)
}

#[test]
fn the_first_text_is_a_varied_word_of_the_main_script_or_its_drawn_letters() {
    let varied = |word: &str| word.to_lowercase().chars().collect::<std::collections::HashSet<char>>().len();
    // The Latin letters beside the other alphabet are fewer.
    for (letters, from) in [(format!("{GREEK}abcdenors"), "el"), (format!("{RUSSIAN}abcdenors"), "ru"), (('a'..='z').collect(), "en")] {
        let (s, doc) = only(&letters);
        let text = begins(&mut Words::default(), &s, &doc, None);
        assert!(varied(&text) >= 7 && text.chars().all(|c| letters.contains(c)), "{from}: {text}");
        assert!(!languages_of(&text).is_empty() && (from == "en" || !text.is_ascii()), "{from}: {text}");
    }
    for (letters, text) in [
        ("HnohO", "hno"),
        ("BAC", "ABC"),
        ("กขคงabc", "กขคง"),
        ("קחסר", "קחסר"),
        ("\u{5F0}\u{5F1}קחסר\u{FB21}", "קחסר"),
        ("אבגדהולםמש", "הגשם"),
        // No story is in this script: the one word there is.
        ("აილრთუქ", "ქართული"),
        ("Tdlob", "bdlo"),
        ("", ""),
    ] {
        let (s, doc) = only(letters);
        assert_eq!(begins(&mut Words::default(), &s, &doc, None), text, "{letters}");
    }
    let (s, doc) = only(RUSSIAN);
    let text = begins(&mut Words::default(), &s, &doc, Some(&["cyrillic/bg".to_string()]));
    assert!(languages_of(&text).contains(&"bg"), "the languages chosen for the font give the word: {text}");
}

#[test]
fn letters_that_are_not_drawn_are_in_the_first_text_only_while_none_is() {
    let codes = |text: &str| text.chars().map(u32::from).collect::<Vec<u32>>();
    let small: String = ('a'..='z').collect();
    let begin = |drawn: &str, empty: &str| {
        let mut s = font_of(&codes(drawn), &codes(empty));
        let doc = Doc::read(&mut s, None).unwrap();
        begins(&mut Words::default(), &s, &doc, None)
    };
    assert_eq!(begin("no", &small.replace(['n', 'o'], "")), "no");
    assert!(begin("", &small).chars().count() >= 7);
}

/// A font with a few drawn letters is looked at in words of them, and in rows of them where they make few words.
#[test]
fn what_is_shown_of_a_font_is_drawn() {
    let codes = |text: &str| text.chars().map(u32::from).collect::<Vec<u32>>();
    let small: String = ('a'..='z').collect();
    let look = |drawn: &str, empty: &str| {
        let mut s = font_of(&codes(drawn), &codes(empty));
        let doc = Doc::read(&mut s, None).unwrap();
        Words::default().to_look_at(s.settings(), &doc, None)
    };
    for drawn in ["on", "aehno", "adehilnorst"] {
        let seen = look(drawn, &small.replace(|c: char| drawn.contains(c), ""));
        assert!(!seen.words.is_empty() && seen.words.iter().flat_map(|w| w.chars()).all(|c| drawn.contains(c)), "{drawn}: {:?}", seen.words);
    }
    assert!(look("adehilnorst", "").words.iter().take(12).all(|w| !languages_of(w).is_empty()), "words where there are enough");
    assert_eq!(look("", "no").letters.len(), 2, "while nothing is drawn every letter counts");
    assert!(look("1!", "").words.is_empty());
}

#[test]
fn the_first_word_stays_while_its_letters_are_drawn() {
    let codes = |text: &str| text.chars().map(u32::from).collect::<Vec<u32>>();
    let mut s = font_of(&codes("abcdefghijklm"), &codes("nopqrstuvwxyz"));
    let doc = Doc::read(&mut s, None).unwrap();
    let mut words = Words::default();
    let text = begins(&mut words, &s, &doc, None);
    let draw = |s: &mut Session, names: Vec<String>, full: bool| {
        s.edit("draw", |font| {
            let shapes = if full { font.glyph("uni0061").unwrap().layers[0].shapes.clone() } else { Default::default() };
            for name in &names {
                font.glyph_mut(name)?.layers[0].shapes = shapes.clone();
            }
            Ok(())
        })
        .unwrap();
    };
    let names = |text: &str| text.chars().map(|c| format!("uni{:04X}", u32::from(c))).collect::<Vec<String>>();
    draw(&mut s, names("nopqrstuvwxyz"), true);
    let doc = Doc::read(&mut s, Some(&doc)).unwrap();
    assert_eq!(begins(&mut words, &s, &doc, None), text, "more letters change nothing");
    let gone = text.chars().next().unwrap();
    draw(&mut s, names(&gone.to_string()), false);
    let doc = Doc::read(&mut s, Some(&doc)).unwrap();
    assert_eq!(words.first_of(s.settings(), &doc, None, true), text, "nothing changes under an open change");
    let next = begins(&mut words, &s, &doc, None);
    assert!(next != text && !next.contains(gone), "{text}, then {next}");
}

#[test]
fn words_to_read_beside_a_letter_are_in_its_script_or_rows_of_its_letters() {
    let (s, doc) = only(&format!("{GREEK}{RUSSIAN}ابتثجحخ"));
    let mut words = Words::default();
    let mut read = |letters: &str| words.text_beside(s.settings(), &doc, None, letters);
    for (letter, own) in [("ω", GREEK), ("Ж", RUSSIAN), ("ج", "ابتثجحخ")] {
        let text = read(letter);
        assert!(text.len() > 5 && text.iter().all(|w| w.chars().all(|c| own.contains(c))), "{letter}: {text:?}");
    }
    let signs = read("!");
    assert!(signs.iter().any(|w| GREEK.contains(w.chars().next().unwrap())) && signs.iter().any(|w| RUSSIAN.contains(w.chars().next().unwrap())));
}

/// Arabic has no list of words: those of our story in it stand for one.
#[test]
fn a_script_without_a_list_has_the_words_of_the_story_in_it() {
    let story = crate::places::proof::texts::story_in("Arabic").unwrap();
    let letters: std::collections::HashSet<char> = story.chars().filter(|c| c.is_alphabetic()).collect();
    let (s, doc) = only(&letters.into_iter().collect::<String>());
    let mut words = Words::default();
    let first = begins(&mut words, &s, &doc, None);
    let read = words.text_beside(s.settings(), &doc, None, "ج");
    let held = look(&mut words, &s, &doc, "ج");
    assert!(read.len() > 40 && held.len() > 2 && held.iter().all(|word| word.contains('ج')) && !made_up(&held, "ج"), "{held:?} {read:?}");
    assert!(read.iter().chain(&held).chain([&first]).all(|word| word.chars().count() > 1 && story.contains(word.as_str())), "{first} {read:?}");
}

/// What is kept with the order of the letters is made from which of them are drawn and from the family name too.
#[test]
fn the_order_is_another_once_letters_get_drawn_or_the_family_another_name() {
    let mut s = font_of(&[0x61, 0x62], &[0x63]);
    let mut doc = Doc::read(&mut s, None).unwrap();
    type Edit = fn(&mut glyphcraft_model::Font);
    let cases: [(&str, bool, Edit); 4] = [
        ("an outline moves", false, |font| font.glyph_mut("uni0061").unwrap().layers[0].width += 10.0),
        ("an empty letter is drawn", true, |font| {
            let shapes = font.glyph("uni0061").unwrap().layers[0].shapes.clone();
            font.glyph_mut("uni0063").unwrap().layers[0].shapes = shapes;
        }),
        ("a letter is emptied", true, |font| font.glyph_mut("uni0062").unwrap().layers[0].shapes = Default::default()),
        ("the family is renamed", true, |font| font.family_name = "Hebrew".into()),
    ];
    for (what, another, edit) in cases {
        s.edit(what, |font| {
            edit(font);
            Ok(())
        })
        .unwrap();
        let now = Doc::read(&mut s, Some(&doc)).unwrap();
        assert_eq!(!Rc::ptr_eq(&now.order, &doc.order), another, "{what}");
        doc = now;
    }
}
