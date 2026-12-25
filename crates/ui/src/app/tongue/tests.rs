use std::sync::Arc;

use craft::host::Host;
use craft::i18n::{Digits, I18n, Lang, Region};

use super::{CRAFT_FONTS, Extra, Tongue, catalogs, choices, chosen, drawable, has_faces};
use crate::app::{APP, plain_text};

/// A German catalog with every kind of row, one of them broken and one without its value.
const GERMAN: &str = "@id\tlanguage.name\tDeutsch\n\
    \tMake Arc\tBogen bilden\n\
    \tExport Font\tSchrift exportieren\n\
    \tnode\tPunkt\n\
    \t“{name}”\t„{name}“\n\
    @msg\t{command}: {why}\t{command} – {why}\n\
    @msg\tselect a glyph first\twählen Sie zuerst eine Glyphe\n\
    @msg\tglyph `{glyph}` has no layer `{layer}`\tdie Ebene `{layer}` fehlt der Glyphe `{glyph}`\n\
    @msg\tglyph `{name}` is locked: unlock it to change it\tdie Glyphe `{name}` ist gesperrt\n\
    @msg\t{name} is locked\t{name} ist gesperrt\n\
    @msg\tmore than {limit} {what}\tmehr als {limit} {what}\n\
    @msg\tcannot open {path}: {why}\t{path} lässt sich nicht öffnen: {why}\n\
    @msg\tno such file\tdie Datei fehlt\n\
    @msg\trun `{command}` first\tzuerst `{command}` ausführen\n\
    @msg\tthe value {value} is too large\tder Wert ist zu groß\n\
    @msg\tbroken row\n\
    @msgplural\tthe file has {n} error; nothing was written|the file has {n} errors; nothing was written\tdie Datei hat {n} Fehler; nichts geschrieben|die Datei hat {n} Fehler; es wurde nichts geschrieben\n";

fn i18n(code: &str, text: &str) -> Arc<I18n> {
    let i18n = catalogs(vec![Extra { code: code.into(), text: text.into() }]);
    i18n.set_region(&Region::from_tag("de-DE"), Digits::Latin);
    Arc::new(i18n)
}

fn tongue(code: &str, text: &str) -> Tongue {
    let i18n = i18n(code, text);
    let lang = i18n.from_code(code).expect("the catalog is offered");
    Tongue::new(&Host::builder(APP).i18n(i18n).lang(lang).build())
}

/// An English window writes 1234 on every computer; a German one as the region does.
#[test]
fn numbers_in_english_do_not_follow_the_region() {
    let i18n = i18n("de", GERMAN);
    let count = |lang| i18n.trn(lang, 1234, "{n} thing", "{n} things");
    assert_eq!(count(Lang::EN), "1.234 things", "without the rule");
    super::write_numbers(&i18n, Lang::EN);
    assert_eq!(count(Lang::EN), "1234 things");
    assert_eq!(catalogs(Vec::new()).trn(Lang::EN, 1234, "{n} thing", "{n} things"), "1234 things");
    super::write_numbers(&i18n, i18n.from_code("de").expect("German"));
    assert_eq!(i18n.format().integer(1234_u64), craft::i18n::Format::new(&Region::system(), Digits::Locale).integer(1234_u64));
}

/// Every shape a message comes in, from the engine to the window: exact, with names of the font (which stay, also where
/// one reads like a word of the app), with numbers, reasons in reasons, the command in front, lists and lines.
#[test]
fn messages_of_every_shape_are_translated() {
    let t = tongue("de", GERMAN);
    let cases = [
        ("select a glyph first", "wählen Sie zuerst eine Glyphe"),
        ("path.makeArc: select a glyph first", "Bogen bilden – wählen Sie zuerst eine Glyphe"),
        ("path.makeArc: path.makeArc: select a glyph first", "Bogen bilden – wählen Sie zuerst eine Glyphe"),
        ("glyph `node` is locked: unlock it to change it", "die Glyphe `node` ist gesperrt"),
        ("node is locked", "node ist gesperrt"),
        ("more than 12000 node", "mehr als 12.000 Punkt"),
        ("more than 12000 somethings", "mehr als 12.000 somethings"),
        ("cannot open a.ttf: no such file", "a.ttf lässt sich nicht öffnen: die Datei fehlt"),
        ("a.ttf: no such file", "a.ttf – die Datei fehlt"),
        ("the file has 1 error; nothing was written", "die Datei hat 1 Fehler; nichts geschrieben"),
        ("the file has 2 errors; nothing was written", "die Datei hat 2 Fehler; es wurde nichts geschrieben"),
        ("select a glyph first; no such file", "wählen Sie zuerst eine Glyphe; die Datei fehlt"),
        ("run `path.makeArc` first", "zuerst „Bogen bilden“ ausführen"),
        ("something nobody translated: at all", "something nobody translated: at all"),
        ("broken row", "broken row"),
        ("the value 7 is too large", "the value 7 is too large"),
    ];
    for (english, german) in cases {
        assert_eq!(plain_text::said(&t, english, None, |head| head.into()), german, "{english}");
    }
    assert_eq!(plain_text::refusal(&t, "path.makeArc: node is locked", None), "node ist gesperrt");
}

/// In English the window says what the control channel says.
#[test]
fn english_is_the_text_itself() {
    let t = Tongue::default();
    for text in ["path.makeArc: select a glyph first", "Saved: a.glyphs", "run `path.makeArc` first", "a.nope: unknown command", ""] {
        assert_eq!(plain_text::said(&t, text, None, |head| head.into()), plain_text::status(text));
        assert_eq!(plain_text::refusal(&t, text, None), plain_text::message(text));
    }
}

#[test]
fn one_row_serves_a_name_with_and_without_an_ellipsis() {
    let t = tongue("de", GERMAN);
    assert_eq!((t.name("Export Font"), t.name("Export Font…")), ("Schrift exportieren".into(), "Schrift exportieren…".into()));
    assert_eq!(t.name("Export Fonts…"), "Export Fonts…");
    assert_eq!(t.english_of("Schrift exportieren…"), ["Export Font…"]);
    let _ = t.message("node is locked");
    assert_eq!(t.english_of("node ist gesperrt"), ["node is locked"]);
}

/// A Latin name in an Arabic sentence keeps its own direction.
#[test]
fn values_keep_their_direction_from_the_right() {
    let t = tongue("ar", "@msg\t{name} is locked\t{name} مقفل\n@msg\tno glyph `{name}`\tلا `{name}`\n");
    assert_eq!(t.message("A.alt is locked"), "\u{2068}A.alt\u{2069} مقفل");
    assert_eq!(t.message("no glyph `A.alt`"), "لا `\u{2068}A.alt\u{2069}`");
}

#[test]
fn a_language_without_a_catalog_is_the_computers() {
    let i18n = i18n("zh-hant", "@id\tlanguage.name\t正體中文\n");
    let mut session = glyphcraft_engine::Session::new();
    let mut code = |value: &str| {
        session.execute("settings.set", &serde_json::json!({"id": super::SETTING, "value": value})).expect("a text");
        i18n.code(chosen(&i18n, session.settings())).to_owned()
    };
    let system = code("system");
    assert_eq!([code("ZH-Hant"), code("en"), code("xx"), code("")], ["zh-hant".to_owned(), "en".to_owned(), system.clone(), system]);
    let found = |tag: &str| i18n.match_tag(tag).map(|lang| i18n.code(lang).to_owned());
    assert_eq!([found("zh-TW"), found("zh-HK"), found("zh_TW.UTF-8")], [const { "zh-hant" }; 3].map(|code| Some(code.to_owned())));
    assert_eq!((found("zh-CN"), found("pt")), (None, None));
    let names: Vec<String> = choices(Some(&i18n), "Computer").into_iter().map(|(_, name)| name).collect();
    assert!(names.starts_with(&["Computer".into(), "English".into()]) && names.contains(&"正體中文".into()), "{names:?}");
}

/// Without a face of the system, as in a browser, Chinese and Japanese show only with a face that ships; without one their
/// rows in Settings are off.
#[test]
fn a_language_that_no_face_shows_is_told_from_one_that_shows() {
    for (code, script) in [("ja", "Jpan"), ("zh-hans", "Hans")] {
        assert_eq!(has_faces(code, false), CRAFT_FONTS.iter().any(|face| face.has_script(script)), "{code}");
    }
    assert!(has_faces("de", false));
    assert!([super::SYSTEM, "en", "de"].into_iter().all(drawable));
}

/// Each catalog of the repository (`i18n/README.md`) has only rows that craft can read, so that no translation is lost
/// without a word. What a catalog lacks is no fault.
#[test]
fn every_row_of_our_catalogs_can_be_read() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../i18n/locales");
    let languages = std::fs::read_dir(&folder).unwrap().flatten().filter(|entry| entry.path().is_dir());
    for language in languages {
        let code = language.file_name().into_string().unwrap();
        let text = std::fs::read_to_string(language.path().join("glyphcraft.tsv")).unwrap();
        let (_, problems) = craft::i18n::catalog::parse(&text, craft::i18n::plural_forms(&code));
        assert!(problems.is_empty(), "{code}: {problems:#?}");
    }
}
