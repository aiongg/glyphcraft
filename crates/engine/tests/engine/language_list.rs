//! The list of languages: the user's own and their corrections stay apart from the built-in ones and leave room for
//! what a later version improves, a refused command changes nothing, and what a font covers in several scripts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;

use glyphcraft_engine::Session;
use glyphcraft_engine::language_list::{Changes, Correction, Entry, MAX_LETTER_CHARS, MAX_OWN_LANGUAGES, built_in, corrected};
use glyphcraft_engine::settings::{Reserved, UserSettings};
use glyphcraft_model::glyphdata::GlyphData;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn find(s: &Session, id: &str) -> Entry {
    s.languages().unwrap().iter().find(|l| l.id == id).unwrap_or_else(|| panic!("no language {id}")).clone()
}

fn has(entry: &Entry, letter: char) -> bool {
    entry.characters.contains(&u32::from(letter))
}

/// The settings as the next start of the app reads them.
fn restart(s: &mut Session) {
    let (kept, problems) = UserSettings::load(&s.settings().to_json());
    assert!(problems.is_empty(), "{problems:?}");
    *s.settings_mut() = kept;
}

#[test]
fn an_own_language_and_a_correction_survive_a_restart_and_show_in_the_query() {
    let mut s = Session::with_document();
    let own = run(
        &mut s,
        "settings.addLanguage",
        json!({"name": "Zömöri", "ownName": "zömöri", "letters": ["а", "б", "а\u{301}"], "marks": ["\u{25CC}\u{304}"]}),
    );
    assert_eq!(own["language"], json!("own-1"));
    let mut german: Vec<String> =
        built_in().iter().find(|l| l.id == "de").unwrap().characters.iter().filter_map(|c| char::from_u32(*c)).map(String::from).collect();
    german.retain(|l| l != "ß");
    german.push("ẞ".into());
    run(&mut s, "settings.setLanguage", json!({"language": "de", "letters": german}));
    restart(&mut s);

    let r = run(&mut s, "settings.listLanguages", json!({"find": "zomori", "letters": true, "font": true}));
    let [row] = r["languages"].as_array().unwrap().as_slice() else { panic!("one language: {r}") };
    assert_eq!((&row["name"], &row["ownName"], &row["script"]), (&json!("Zömöri"), &json!("zömöri"), &json!("cyrillic")));
    assert_eq!((&row["builtIn"], &row["changed"], &row["covered"]), (&json!(false), &json!(false), &json!(false)));
    let letters: Vec<&str> = row["letters"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(["а", "А", "б", "Б", "а\u{301}", "А\u{301}"].iter().all(|l| letters.contains(l)), "capitals are added: {letters:?}");
    assert_eq!(row["marks"], json!(["\u{301}", "\u{304}"]));
    assert_eq!(row["freeMarks"], json!(["\u{304}"]), "the acute belongs to its letter");

    let german = find(&s, "de");
    assert!(german.changed && german.built_in && has(&german, 'ẞ') && !has(&german, 'ß') && has(&german, 'ä'));
    let sets = s.language_sets().unwrap();
    assert!(sets.iter().any(|l| l.id == "own-1" && l.script == "cyrillic"), "the sidebar has it too");
    assert!(std::sync::Arc::ptr_eq(&sets, &s.language_sets().unwrap()), "the list is made once");

    run(&mut s, "settings.resetLanguages", json!({}));
    assert!(!find(&s, "de").changed && has(&find(&s, "de"), 'ß'));
    run(&mut s, "settings.removeLanguage", json!({"language": "own-1"}));
    assert_eq!(s.languages().unwrap().len(), built_in().len());
    assert!(s.settings().reserved::<Value>(Reserved::Languages).unwrap().is_none(), "nothing is kept without a change");
}

#[test]
fn a_correction_leaves_what_a_later_version_adds() {
    let data = GlyphData::new().unwrap();
    let mut s = Session::with_document();
    let mut later = built_in().iter().find(|l| l.id == "de").unwrap().clone();
    let mut letters: Vec<String> = later.characters.iter().filter_map(|c| char::from_u32(*c)).map(String::from).collect();
    letters.retain(|l| l != "ß");
    letters.push("ő".into());
    run(&mut s, "settings.setLanguage", json!({"language": "de", "letters": letters}));
    let kept: Changes = s.settings().reserved(Reserved::Languages).unwrap().unwrap();
    let german = |added: &[&str], taken_out: &[&str]| Correction {
        added: added.iter().map(ToString::to_string).collect(),
        taken_out: taken_out.iter().map(ToString::to_string).collect(),
        ..Correction::default()
    };
    assert_eq!(kept.corrected, BTreeMap::from([("de".to_string(), german(&["Ő", "ő"], &["ß"]))]), "only the difference is kept");

    later.characters.push(0x1E9E);
    let shown = corrected(&later, &kept.corrected["de"], &data);
    let shows = |c: char| shown.characters.contains(&u32::from(c));
    assert!(shows('ẞ') && shows('ő') && !shows('ß'), "{:?}", shown.characters);
}

#[test]
fn a_refused_change_changes_nothing_and_unreadable_settings_give_the_built_in_list() {
    let mut s = Session::with_document();
    run(&mut s, "settings.addLanguage", json!({}));
    let before = s.languages().unwrap();
    for (id, p) in [
        ("settings.setLanguage", json!({"language": "own-1"})),
        ("settings.setLanguage", json!({"language": "no-such", "letters": ["a"]})),
        ("settings.setLanguage", json!({"language": "own-1", "name": " "})),
        ("settings.setLanguage", json!({"language": "own-1", "letters": ["a", "b c"]})),
        ("settings.setLanguage", json!({"language": "own-1", "letters": ["a".repeat(MAX_LETTER_CHARS + 1)]})),
        ("settings.setLanguage", json!({"language": "de", "marks": ["a"]})),
        ("settings.setLanguage", json!({"language": "de", "script": "klingon"})),
        ("settings.addLanguage", json!({"letters": [""]})),
        ("settings.removeLanguage", json!({"language": "de"})),
        ("settings.resetLanguages", json!({"language": "own-1"})),
        ("settings.listLanguages", json!({"language": "no-such"})),
    ] {
        assert!(s.execute(id, &p).is_err(), "{id} {p}");
    }
    assert_eq!(s.languages().unwrap(), before);
    for _ in 1..MAX_OWN_LANGUAGES {
        run(&mut s, "settings.addLanguage", json!({}));
    }
    assert!(s.execute("settings.addLanguage", &json!({})).is_err(), "no room left");

    s.settings_mut().set_reserved(Reserved::Languages, &json!({"own": 7})).unwrap();
    assert_eq!(s.languages().unwrap().len(), built_in().len());
    let odd = json!({"own": [{"name": "No id"}, {"id": "own-4", "name": "Odd", "letters": ["a b", "c"]}], "corrected": {"gone": {"added": ["x"]}}});
    s.settings_mut().set_reserved(Reserved::Languages, &odd).unwrap();
    assert_eq!(find(&s, "own-4").characters, [u32::from('c')]);
    assert_eq!(s.languages().unwrap().len(), built_in().len() + 1);
}

/// Latin letters, Hebrew, which runs from right to left, and Hindi, which stacks marks.
#[test]
fn a_font_covers_languages_of_several_scripts_and_the_rest_name_what_is_missing() {
    let mut s = Session::with_document();
    let data = GlyphData::new().unwrap();
    for id in ["he", "hi"] {
        for cp in find(&s, id).characters.clone() {
            run(&mut s, "glyph.newGlyph", json!({"name": data.nice_name(cp), "unicodes": [cp]}));
        }
    }
    let r = run(&mut s, "settings.listLanguages", json!({"font": true}));
    let rows = r["languages"].as_array().unwrap();
    assert_eq!(rows.len(), built_in().len());
    let row = |id: &str| rows.iter().find(|l| l["id"] == id).unwrap();
    for id in ["en", "he", "hi"] {
        assert_eq!((&row(id)["covered"], &row(id)["missing"], &row(id)["lacks"]), (&json!(true), &json!(0), &json!([])), "{id}");
    }
    assert_eq!(row("de")["lacks"], json!(["Ä", "Ö", "Ü", "ß", "ä", "ö", "ü"]));
    let greek = row("el");
    assert!(greek["covered"] == json!(false) && greek["missing"] == greek["needs"], "{greek}");

    // The covered ones come first, by name whatever their script; then the others by the share the font has.
    let covered = rows.iter().take_while(|l| l["covered"] == json!(true)).count();
    assert!(rows[covered..].iter().all(|l| l["covered"] == json!(false)));
    let names: Vec<&str> = rows[..covered].iter().map(|l| l["name"].as_str().unwrap()).collect();
    assert!(names.is_sorted(), "{names:?}");
    let share = |l: &Value| 1.0 - l["missing"].as_f64().unwrap() / l["needs"].as_f64().unwrap();
    assert!(rows.windows(2).all(|pair| share(&pair[0]) >= share(&pair[1]) - 1e-9));
}
