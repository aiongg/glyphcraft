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
    let text = words.to_read(s.settings(), &doc, None);
    let greek = text.iter().take(20).filter(|w| w.chars().any(|c| GREEK.contains(c))).count();
    // A word two languages share stands once, which shifts the turns a little.
    assert!((8..=12).contains(&greek), "the scripts take turns: {text:?}");
}

#[test]
fn the_languages_chosen_for_the_font_give_the_words() {
    let (s, doc) = only(&format!("{GREEK}{RUSSIAN}"));
    let mut words = Words::default();
    let chosen = ["greek/el".to_string(), "thai/th".to_string()];
    let text = words.to_read(s.settings(), &doc, Some(&chosen));
    assert!(!text.is_empty() && text.iter().all(|w| languages_of(w).contains(&"el")), "{text:?}");
    let found = words.look(s.settings(), &doc, Some(&chosen), "ж");
    assert!(!found.is_empty() && !made_up(&found, "ж"), "a letter they lack stands in words of the others: {found:?}");
    let without = ["thai/th".to_string()];
    let text = words.to_read(s.settings(), &doc, Some(&without));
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
