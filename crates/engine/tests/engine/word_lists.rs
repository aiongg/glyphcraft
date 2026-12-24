//! The word lists: each holds every letter of its language and no other, changes to them stay apart from the built-in
//! ones, and a refused command changes nothing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeSet;

use glyphcraft_engine::Session;
use glyphcraft_engine::settings::{Reserved, UserSettings};
use glyphcraft_engine::word_lists::{MAX_OWN_LISTS, MAX_WORD_CHARS, MAX_WORDS, WordList, all, built_in, lists};
use glyphcraft_model::glyphdata::sets;
use serde_json::{Value, json};

/// What the language data names and no list has: Portuguese `ò`, which no word of today is written with, and the accent
/// the data gives Dutch for a stressed `ij`. Taiwanese has tones and letters only some speakers use, letters for foreign names, and marks that its words have
/// within a character.
const NOT_IN_WORDS: [(&str, &str); 3] =
    [("pt", "ò"), ("nl", "\u{301}"), ("nan-Latn-pehoeji", "dfqrvwxyzăĕĭŏŭǎěǐǒǔňṳöüȫǖǘǚǜᴺ\u{300}\u{301}\u{306}\u{30C}\u{324}")];

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn find(s: &Session, id: &str) -> WordList {
    all(s.settings()).into_iter().find(|l| l.id == id).unwrap_or_else(|| panic!("no list {id}"))
}

#[test]
fn every_list_holds_the_letters_of_its_language_and_no_others() {
    let languages = &sets::builtin().unwrap().languages;
    assert_eq!(built_in().len(), 31, "a file that cannot be read is missing");
    assert!(built_in().is_sorted_by(|a, b| a.name < b.name), "no language stands before the others");
    for list in built_in() {
        assert!((60..=120).contains(&list.words.len()), "{}: {} words", list.name, list.words.len());
        assert_eq!(list.words.iter().collect::<BTreeSet<_>>().len(), list.words.len(), "{}: a word stands twice", list.name);
        let language = languages.iter().find(|l| l.id == list.id);
        let language = language.unwrap_or_else(|| panic!("{}: the language data has no {} (xtask/languages.toml)", list.name, list.id));
        let letters: BTreeSet<char> = language.characters.iter().filter_map(|c| char::from_u32(*c)).collect();
        for word in &list.words {
            let foreign: String = word.chars().filter(|c| !letters.contains(c) && !['-', '\u{2019}'].contains(c)).collect();
            assert!(foreign.is_empty(), "{}: `{word}` has {foreign}", list.name);
        }
        let used: BTreeSet<char> = list.words.iter().flat_map(|w| w.chars().flat_map(char::to_lowercase)).collect();
        let lower = letters.iter().filter(|c| c.to_lowercase().eq([**c]));
        let missing: String =
            lower.filter(|c| !used.contains(*c) && !NOT_IN_WORDS.iter().any(|(id, letters)| *id == list.id && letters.contains(**c))).collect();
        assert!(missing.is_empty(), "{}: no word has {missing}", list.name);
    }
}

#[test]
fn changes_survive_a_restart_and_leave_the_other_built_in_lists_alone() {
    let mut s = Session::with_document();
    run(&mut s, "settings.setWordList", json!({"list": "de", "words": ["Zug", "Zug", "Öl"]}));
    run(&mut s, "settings.removeWordList", json!({"list": "fr"}));
    let own = run(&mut s, "settings.addWordList", json!({"name": "Mine", "words": ["AVATAR"]}))["list"].clone();
    assert_eq!(own, json!("own-1"));

    let (kept, problems) = UserSettings::load(&s.settings().to_json());
    assert!(problems.is_empty(), "{problems:?}");
    *s.settings_mut() = kept;
    let german = find(&s, "de");
    assert_eq!((german.words, german.changed), (vec!["Zug".to_string(), "Öl".to_string()], true), "a word given twice is kept once");
    assert!(find(&s, "fr").removed);
    assert_eq!(find(&s, "own-1").name, "Mine");
    // The settings name only what was changed, so a list a later version brings shows like these.
    let stored = s.settings().reserved::<Value>(Reserved::WordLists).unwrap().unwrap().to_string();
    assert!(!stored.contains("\"es\"") && !stored.contains("anvil"), "{stored}");
    assert_eq!(lists(s.settings()).len(), built_in().len(), "one taken away, one added");

    run(&mut s, "settings.resetWordLists", json!({"list": "de"}));
    assert!(!find(&s, "de").changed && find(&s, "fr").removed);
    run(&mut s, "settings.resetWordLists", json!({}));
    assert!(!find(&s, "fr").removed);
    assert_eq!(run(&mut s, "settings.removeWordList", json!({"list": "own-1"}))["list"], json!("vi"));
    assert_eq!(all(s.settings()), built_in());
    assert!(s.settings().reserved::<Value>(Reserved::WordLists).unwrap().is_none(), "nothing is kept without a change");
}

#[test]
fn a_refused_change_changes_nothing_and_unreadable_settings_give_the_built_in_lists() {
    let mut s = Session::with_document();
    run(&mut s, "settings.addWordList", json!({}));
    let before = all(s.settings());
    let many: Vec<String> = (0..=MAX_WORDS).map(|i| format!("w{i}")).collect();
    for (id, p) in [
        ("settings.setWordList", json!({"list": "own-1"})),
        ("settings.setWordList", json!({"list": "xx", "words": ["a"]})),
        ("settings.setWordList", json!({"list": "de", "name": "Deutsch"})),
        ("settings.setWordList", json!({"list": "de", "words": ["two words"]})),
        ("settings.setWordList", json!({"list": "de", "words": [""]})),
        ("settings.setWordList", json!({"list": "de", "words": ["a".repeat(MAX_WORD_CHARS + 1)]})),
        ("settings.setWordList", json!({"list": "de", "words": many})),
        ("settings.addWordList", json!({"name": " "})),
        ("settings.removeWordList", json!({"list": "own-2"})),
        ("settings.resetWordLists", json!({"list": "own-1"})),
    ] {
        assert!(s.execute(id, &p).is_err(), "{id}");
    }
    assert_eq!(all(s.settings()), before);

    for _ in 1..MAX_OWN_LISTS {
        run(&mut s, "settings.addWordList", json!({}));
    }
    assert!(s.execute("settings.addWordList", &json!({})).is_err(), "no list left");

    s.settings_mut().set_reserved(Reserved::WordLists, &json!({"words": 7})).unwrap();
    assert_eq!(all(s.settings()), built_in());
    s.settings_mut()
        .set_reserved(Reserved::WordLists, &json!({"own": [{"name": "No id"}, {"id": "own-4", "name": "Odd", "words": ["a b", "c"]}]}))
        .unwrap();
    assert_eq!(find(&s, "own-4").words, ["c"]);
    assert_eq!(all(s.settings()).len(), built_in().len() + 1);
}
