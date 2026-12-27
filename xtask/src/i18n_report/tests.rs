use std::sync::Arc;

use craft::host::Host;
use craft::i18n::{Digits, Region};
use glyphcraft_ui::app::tongue::{Extra, OF_COMMAND, Tongue, catalogs};
use glyphcraft_ui::app::{APP, names, plain_text};

use super::*;

/// The names of the crates of the engine: the one with that name and those of its parts.
fn engine() -> Vec<String> {
    let names = std::fs::read_dir(crate::root().join("crates")).expect("the crates are there");
    let mut names: Vec<String> = names.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.retain(|name| name == "engine" || name.starts_with("engine-"));
    names.sort();
    names
}

fn crates(names: &[String]) -> Vec<(String, std::path::PathBuf)> {
    names.iter().map(|name| (format!("glyphcraft-{name}"), crate::root().join("crates").join(name))).collect()
}

/// The texts of the crates the messages below come from.
fn list() -> List {
    let root = crate::root();
    let mut names: Vec<String> = ["audit", "color", "container", "fontinfo", "glyphquery", "interp", "model"].map(String::from).to_vec();
    names.extend(engine());
    List::read(&root, &crates(&names))
}

fn tongue(list: &List, code: &str) -> Tongue {
    let i18n = catalogs(vec![Extra { code: code.into(), text: test_language::catalog(&list.entries, code) }]);
    i18n.set_region(&Region::from_tag("en-US"), Digits::Latin);
    let lang = i18n.from_code(code).expect("the catalog is offered");
    Tongue::new(&Host::builder(APP).i18n(Arc::new(i18n)).lang(lang).build())
}

/// `template` with `values` in its placeholders, in order, and its `{{` and `}}` as the signs they stand for.
fn filled(template: &str, values: &[&str]) -> String {
    let (mut out, mut rest, mut values) = (String::new(), template, values.iter());
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(&before.replace("}}", "}"));
        if let Some(after) = after.strip_prefix('{') {
            out.push('{');
            rest = after;
            continue;
        }
        let (Some(value), Some((_, after))) = (values.next(), after.split_once('}')) else { panic!("{template} has other placeholders") };
        out.push_str(value);
        rest = after;
    }
    out + &rest.replace("}}", "}")
}

#[test]
fn a_template_is_filled_around_its_own_braces() {
    assert_eq!(filled("give {{x, y}} or }}, got {kind} in {name}", &["{a}", "b"]), "give {x, y} or }, got {a} in b");
}

/// `text` with what stands in backticks in the quotation marks of the test language.
fn quoted(text: &str) -> String {
    let marks = test_language::marked(plain_text::QUOTED, false, None);
    text.split('`').enumerate().map(|(at, part)| if at % 2 == 1 { filled(&marks, &[part]) } else { part.to_owned() }).collect()
}

/// Messages as the engine says them, with their values: each has a row, and shows in the test language with its values
/// as they are, by itself and behind the name of its command.
#[test]
fn messages_of_the_engine_show_in_the_test_language() {
    let list = list();
    let cases: &[(&str, &[&str])] = &[
        ("the feature code has 1 error; nothing was written", &["1"]),
        ("the feature code has 3 errors; nothing was written", &["3"]),
        ("The layer has paths and 1 component; the export decomposes it.", &["1"]),
        ("The layer has paths and 2 components; the export decomposes it.", &["2"]),
        ("1 shape kept at the old size because its stored data could not be read (the first in A)", &["1", "A"]),
        ("5 shapes kept at the old size because their stored data could not be read (the first in A)", &["5", "A"]),
        ("the replacement refers to group \\4, but the regular expression has 1 group", &["4", "1"]),
        ("glyph `a.alt` is locked: unlock it to change it", &["a.alt"]),
        ("no document open", &[]),
        ("the background image on glyph `A` is locked: unlock it first", &["A"]),
        ("the font has no glyph `B`", &["B"]),
        ("glyph `A` has no layer `m01`", &["A", "m01"]),
        ("give only one of `file` and `font`", &[]),
        ("`amount` must be between -100 and 100, got 300", &["100", "100", "300"]),
        ("`text` has 900 bytes, more than the 500 one entry may hold", &["900", "500"]),
        ("the transform reached its work limit; nothing was changed: run it on fewer glyphs or with a larger tolerance", &[]),
        ("the guide would hold 40 markers; at most 32 are allowed", &["40", "32"]),
        ("the copied text holds glyph tags: they go to `glyphs`, so leave out `text`", &["text"]),
        ("there is no palette 4", &["4"]),
        ("the collection has no font number 2", &["2"]),
        ("component 3 is locked: unlock it first", &["3"]),
        ("a double quote is not closed", &[]),
        ("a.ufo changed on disk while it was fixed, so nothing was written", &["a.ufo"]),
        ("the glyph data could not be read: xyz", &["xyz"]),
        ("`layer` needs exactly one glyph", &[]),
        ("not supported yet: xyz", &["xyz"]),
    ];
    // Of the rows, each sentence with the number of its form.
    let rows: Vec<(&str, Option<usize>)> = list
        .entries
        .iter()
        .flat_map(|entry| match (&entry.context, entry.source.split_once('|')) {
            (Context::MessagePlural, Some((one, many))) => vec![(one, Some(0)), (many, Some(1))],
            (Context::Plural, _) => Vec::new(),
            _ => vec![(entry.source.as_str(), None)],
        })
        .collect();
    let two_forms = tongue(&list, "de");
    let six_forms = tongue(&list, "ar");
    let command = test_language::marked("Make Arc", false, None);
    let mut wrong = Vec::new();
    for (message, values) in cases {
        let Some((template, form)) = rows.iter().find(|(source, _)| placeholders(source).len() == values.len() && filled(source, values) == *message)
        else {
            wrong.push(format!("no row: {message}"));
            continue;
        };
        let shown = quoted(&filled(&test_language::marked(template, false, *form), values));
        let behind = filled(&test_language::marked(OF_COMMAND, false, None), &[&command, &shown]);
        for (text, expected) in [((*message).to_owned(), shown), (format!("path.makeArc: {message}"), behind)] {
            let said = plain_text::said(&two_forms, &text, None, names::step);
            if said != expected {
                wrong.push(format!("{text}\n  shows     {said}\n  should be {expected}"));
            }
        }
        let said = craft::i18n::strip_isolates(&plain_text::said(&six_forms, message, None, names::step)).to_string();
        if !(said.starts_with("[نص ") && said.ends_with(']') && values.iter().all(|value| said.contains(value))) {
            wrong.push(format!("from the right: {message}\n  shows     {said}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The missing rows of a language are not those that show through its parent.
#[test]
fn a_region_has_the_rows_of_its_language() {
    let parents =
        [("pt-br", Some("pt")), ("es-419", Some("es")), ("zh-hant-hk", Some("zh-hant")), ("zh-hant", None), ("sr-latn", None), ("de", None)];
    for (code, of) in parents {
        assert_eq!(parent(code), of, "{code}");
    }
}

/// What a person asks the list: is a text of each table in it, is a kept one not, does a row hold only what craft reads.
#[test]
fn the_list_has_the_tables_and_no_kept_text() {
    let mut rows = Rows::default();
    for name in tables::read() {
        rows.add(Kind::Name, Context::Plain(String::new()), name.text, name.place, name.old);
    }
    rows.add(Kind::Message, Context::Message, "{a}{b} is not there".into(), "a.rs:1".into(), false);
    rows.add(Kind::Message, Context::Message, "{name} is locked".into(), "a.rs:2".into(), false);
    rows.add(Kind::Message, Context::Message, "{glyph} is locked".into(), "a.rs:3".into(), true);
    rows.add(Kind::Error, Context::Message, "{glyph} is locked".into(), "a.rs:4".into(), true);
    rows.add(Kind::Message, Context::Message, "Select".into(), "a.rs:5".into(), false);
    let list = rows.finish();
    let by_source = by_source(&list);
    for (text, old) in [
        ("Select", false),
        ("File", false),
        ("Fix Problems", false),
        ("Language", false),
        ("Vendor ID", false),
        ("Standard Ligatures", false),
        ("Hausa", false),
        ("Small letters", false),
        ("flat", false),
        (OF_COMMAND, false),
    ] {
        assert_eq!(by_source.get(text).map(|entry| (entry.old, entry.is_message())), Some((old, false)), "{text}");
    }
    let locked = by_source.get("{glyph} is locked").expect("the name most places have");
    assert_eq!((locked.kind, locked.old, locked.places.len()), (Kind::Error, false, 3));
    assert!(!list.entries.iter().any(|entry| entry.source.ends_with('…') || tongue::kept(&entry.source)));
    assert_eq!(list.without.len(), 1, "a text craft cannot tell apart is listed by itself");
    let text = list.catalog();
    assert!(text.lines().filter(|line| !line.starts_with('#') && !line.is_empty()).all(|line| line.split('\t').count() == 3));
}

/// An exception is found by its template: one that is no row any more has no effect.
#[test]
fn every_exception_is_a_row() {
    let root = crate::root();
    let list = List::read(&root, &crates(&[vec!["ui".to_owned()], engine()].concat()));
    let rows: std::collections::HashSet<&str> = list.entries.iter().flat_map(|entry| entry.source.split('|')).collect();
    let gone: Vec<&str> = tongue::EXCEPTIONS.iter().map(|(template, ..)| *template).filter(|template| !rows.contains(template)).collect();
    assert!(gone.is_empty(), "{gone:?}");
}

/// The words behind `{n}` in `text`, up to the first that begins with a sign; values are passed over.
fn behind_the_number(text: &str) -> Vec<&str> {
    let Some((_, rest)) = text.split_once("{n} ") else { return Vec::new() };
    let words = rest.split_whitespace().filter(|word| !word.starts_with('{'));
    words.take_while(|word| word.starts_with(char::is_alphabetic)).map(|word| word.trim_end_matches(|c: char| !c.is_alphabetic())).collect()
}

/// Whether the one text of a count word is written for several things: with one it would read "1 glyphs" or "1 keep".
fn is_for_many(text: &str) -> bool {
    behind_the_number(text).iter().any(|word| word.ends_with('s') || ["are", "were", "have", "keep", "exist"].contains(word))
}

/// "1 glyph", not "1 glyphs". Both sentences of a count word are alike only where no word goes with the number.
#[test]
fn every_count_word_has_a_singular() {
    for (text, many) in [
        ("{n} glyphs", true),
        ("Add {n} Glyphs", true),
        ("{n} of {total} glyphs are listed.", true),
        ("Path ({n} nodes)", true),
        ("{n} keep their value", true),
        ("(+{n} more warnings)", true),
        ("{n} added", false),
        ("{names} and {n} more", false),
        ("{n} already in the font", false),
        ("{n} (pairs of {glyph})", false),
        ("Add all {n}", false),
    ] {
        assert_eq!(is_for_many(text), many, "{text}");
    }
    let root = crate::root();
    let list = List::read(&root, &["ui", "craft-ext"].map(|name| (format!("glyphcraft-{name}"), root.join("crates").join(name))));
    let counts: Vec<(&str, &str)> =
        list.entries.iter().filter(|entry| matches!(entry.context, Context::Plural)).filter_map(|entry| entry.source.split_once('|')).collect();
    assert!(counts.contains(&("{n} node", "{n} nodes")), "the tables were read");
    let wrong: Vec<&str> = counts.iter().filter(|(one, many)| one == many && is_for_many(many)).map(|(one, _)| *one).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}
