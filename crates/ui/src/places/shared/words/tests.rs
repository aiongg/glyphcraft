//! Which words a letter is shown in, over fonts with few or many letters.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::rc::Rc;

use glyphcraft_engine::Session;
use serde_json::json;

use super::{AUTOMATIC, Words, around, capitalised, capitals};
use crate::places::shared::doc::Doc;
use glyphcraft_engine::word_lists::WordList;

/// A font with these letters: characters, and ranges as `a:z`.
fn font(letters: &str) -> (Session, Rc<Doc>) {
    let mut s = Session::with_document();
    s.execute("glyph.addGlyphs", &json!({ "text": letters })).unwrap();
    let doc = Doc::read(&mut s, None).unwrap();
    (s, doc)
}

fn look(words: &mut Words, s: &Session, doc: &Doc, letters: &str) -> Vec<String> {
    words.look(s.settings(), doc, letters).to_vec()
}

const LATIN: &str = "a:z A:Z ą ć ę ł ń ó ś ź ż Ż å ä ö ü ß";

#[test]
fn automatic_takes_english_and_for_a_letter_it_lacks_a_language_that_has_it() {
    let (s, doc) = font(LATIN);
    let mut words = Words::default();
    let n = look(&mut words, &s, &doc, "n");
    let english = &glyphcraft_engine::word_lists::built_in()[0].words;
    assert!(n.len() > 10 && n.iter().all(|w| w.contains('n') && english.contains(w)), "{n:?}");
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
    assert!(z.contains(&"Zebra".to_string()) && z.contains(&"DOZEN".to_string()), "{z:?}");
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
    let (s, doc) = font("n o H");
    let mut words = Words::default();
    assert_eq!(look(&mut words, &s, &doc, "n"), ["nnn", "ono", "nonnnon"]);
    let (s, doc) = font("α:ω ά έ ή ί ό ύ ώ");
    let greek = look(&mut words, &s, &doc, "ώ");
    assert!(greek.contains(&"ώρα".to_string()), "a font without Latin letters has the words of its own language: {greek:?}");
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
