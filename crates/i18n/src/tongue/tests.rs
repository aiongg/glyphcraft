use std::sync::Arc;

use craft::host::{AppInfo, Host};
use craft::i18n::{Digits, I18n, Lang, Region};

use super::{Extra, Tongue, chosen, languages, only};
use crate::plain_text;

const APP: AppInfo = AppInfo { id: "glyphcraft", name: "GlyphCraft", version: "0" };

/// A German catalog with every kind of row, one of them broken and one without its value.
const GERMAN: &str = "@id\tlanguage.name\tDeutsch\n\
    \tMake Arc\tBogen bilden\n\
    \tExport Font\tSchrift exportieren\n\
    \tnode\tPunkt\n\
    \tBold\tFett\n\
    @msg\tBold\tFett\n\
    \tundo\trückgängig\n\
    \tBegin again\tVon vorn\n\
    @id\tpath.reverseContours\tRichtung umkehren\n\
    @msg\tPaste: the clipboard holds no text\tIn der Ablage ist kein Text\n\
    @msg\tnothing to {list}\tnichts {list} zu machen\n\
    @msg\t{title}: the font has no axes\t{title}: Schrift ohne Achsen\n\
    @msg\t{title}: done\t{title}: fertig\n\
    @msg\tAdd {name}\t{name} hinzufügen\n\
    \tNew Set…\tNeuer Satz…\n\
    @msg\t{label}: copied\t{label}: kopiert\n\
    @msg\tnot kept ({list})\tnicht behalten ({list})\n\
    \t“{name}”\t„{name}“\n\
    \t{command}: {why}\t{command} – {why}\n\
    @msg\tskipped {list}\t{list} ausgelassen\n\
    @msg\t{label}: select a glyph first\t{label}: zuerst eine Glyphe wählen\n\
    @msg\t{label}: wrote {n} files\t{label}: {n} Dateien geschrieben\n\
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
    @msg\tglyph not in font\tGlyphe nicht vorhanden\n\
    @msg\t{glyph} in {name}\t{glyph} von {name}\n\
    @msg\t{letter} follows {names}.\t{letter} folgt {names}.\n\
    @msg\tlayer at {at}: {n}\tEbene bei {at}: {n}\n\
    @msgplural\tthe file has {n} error; nothing was written|the file has {n} errors; nothing was written\tdie Datei hat {n} Fehler; nichts geschrieben|die Datei hat {n} Fehler; es wurde nichts geschrieben\n";

fn i18n(code: &str, text: &str) -> Arc<I18n> {
    let i18n = only(vec![Extra { code: code.into(), text: text.into() }]);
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
    assert_eq!(only(Vec::new()).trn(Lang::EN, 1234, "{n} thing", "{n} things"), "1234 things");
    super::write_numbers(&i18n, i18n.from_code("de").expect("German"));
    assert_eq!(i18n.format().integer(1234_u64), craft::i18n::Format::new(&Region::system(), Digits::Locale).integer(1234_u64));
}

/// Every shape a message comes in, from the engine to the window: exact, with names of the font (which stay, also where
/// one reads like a word of the app), with numbers, reasons in reasons, the command in front, lists and lines.
#[test]
fn messages_of_every_shape_are_translated() {
    let t = tongue("de", GERMAN);
    let cases = [
        ("select a glyph first", "Wählen Sie zuerst eine Glyphe"),
        ("path.makeArc: select a glyph first", "Bogen bilden – wählen Sie zuerst eine Glyphe"),
        ("path.makeArc: path.makeArc: select a glyph first", "Bogen bilden – wählen Sie zuerst eine Glyphe"),
        ("glyph `node` is locked: unlock it to change it", "Die Glyphe „node“ ist gesperrt"),
        ("node is locked", "Node ist gesperrt"),
        ("more than 12000 node", "Mehr als 12.000 Punkt"),
        ("more than 12000 somethings", "Mehr als 12.000 somethings"),
        ("cannot open fonts: no such file", "fonts lässt sich nicht öffnen: die Datei fehlt"),
        ("cannot open a.ttf: no such file", "a.ttf lässt sich nicht öffnen: die Datei fehlt"),
        ("a.ttf: no such file", "a.ttf – die Datei fehlt"),
        ("the file has 1 error; nothing was written", "Die Datei hat 1 Fehler; nichts geschrieben"),
        ("the file has 2 errors; nothing was written", "Die Datei hat 2 Fehler; es wurde nichts geschrieben"),
        ("select a glyph first; no such file", "Wählen Sie zuerst eine Glyphe; die Datei fehlt"),
        ("run `path.makeArc` first", "Zuerst „Bogen bilden“ ausführen"),
        ("Make Arc: select a glyph first", "Bogen bilden: zuerst eine Glyphe wählen"),
        ("Make Arc: the font has no axes", "Bogen bilden: Schrift ohne Achsen"),
        ("Make Arc: done", "Bogen bilden: fertig"),
        ("not kept (liga: a value, too large; kern: no such file)", "Nicht behalten (liga: a value, too large; kern – die Datei fehlt)"),
        ("Make Arc: wrote 1200 files", "Bogen bilden: 1.200 Dateien geschrieben"),
        ("Make Arc: no such file", "Bogen bilden – die Datei fehlt"),
        ("Add Bold: command.batch: step 0 (`path.makeArc`) failed: path.makeArc: no such file", "Bold hinzufügen – die Datei fehlt"),
        ("path.reverseContours: no such file", "Richtung umkehren – die Datei fehlt"),
        ("Paste: the clipboard holds no text", "In der Ablage ist kein Text"),
        ("Begin again: command.batch: step 0 (`path.makeArc`) failed: path.makeArc: no such file", "Von vorn – die Datei fehlt"),
        ("nothing to undo", "Nichts rückgängig zu machen"),
        ("something nobody translated: at all", "Something nobody translated: at all"),
        ("broken row", "Broken row"),
        ("the value 7 is too large", "The value 7 is too large"),
    ];
    for (english, german) in cases {
        assert_eq!(plain_text::said(&t, english, None), german, "{english}");
    }
    assert_eq!(plain_text::refusal(&t, "path.makeArc: node is locked", None), "Node ist gesperrt");
}

/// A name out of a font that reads like a word of the app stays, wherever it stands in a message: in front of a colon or
/// after one, in a list, among several sentences, as a value; also with another font open or none, and where the catalog
/// has a row for a message that is this one word.
#[test]
fn names_of_the_font_stay_where_they_read_like_ours() {
    let t = tongue("de", GERMAN);
    let s = crate::font_with_bold();
    let font = s.font().expect("a font");
    assert!(font.masters.iter().any(|m| font.master_name(m) == "Bold"), "the name of the cases");
    for (english, german) in [
        ("Bold: no such file", "Bold – die Datei fehlt"),
        ("Bold: 1 shape kept", "Bold: 1 shape kept"),
        ("Bold: wrote 1200 files", "Bold: 1.200 Dateien geschrieben"),
        ("no such file; Bold", "die Datei fehlt; Bold"),
        ("no such file: Bold", "die Datei fehlt – Bold"),
        ("skipped Bold, node", "Bold, node ausgelassen"),
        ("Bold\nno such file", "Bold\ndie Datei fehlt"),
        ("node: no such file", "node – die Datei fehlt"),
        ("nothing to Bold", "nichts Bold zu machen"),
        ("Bold: the font has no axes", "Bold: Schrift ohne Achsen"),
        ("glyph not in font: Bold", "Glyphe nicht vorhanden – Bold"),
        ("glyph not in font: a.sc, Bold", "Glyphe nicht vorhanden – a.sc, Bold"),
        ("Bold: glyph not in font", "Bold – Glyphe nicht vorhanden"),
        ("layer at 3: Bold", "Ebene bei 3: Bold"),
        ("no such file\nBold follows node, Bold.", "die Datei fehlt\nBold folgt node, Bold."),
        ("no such file\nAdd Bold", "die Datei fehlt\nAdd Bold"),
    ] {
        assert_eq!(t.message(english), german, "{english}");
        let line = german.strip_prefix("die ").map(|rest| format!("Die {rest}"));
        let line = line.or_else(|| german.strip_prefix("nichts ").map(|rest| format!("Nichts {rest}"))).unwrap_or_else(|| german.to_owned());
        for font in [Some(font), None] {
            assert_eq!(plain_text::said(&t, english, font), line, "{english}");
        }
    }
    assert_eq!(t.message("Make Arc: the font has no axes"), "Bogen bilden: Schrift ohne Achsen", "a title that is ours");
    assert_eq!(plain_text::said(&t, "path.makeArc: Bold", Some(font)), "Bogen bilden – Bold");
    assert_eq!(t.message("Make Arc: select a glyph first"), "Bogen bilden: zuerst eine Glyphe wählen", "a label that is ours");
    assert_eq!(plain_text::said(&t, "glyph `Bold` is locked: unlock it to change it", Some(font)), "Die Glyphe „Bold“ ist gesperrt");
    assert_eq!(t.name("Bold"), "Fett", "the word of the app");
}

/// A message of very many parts shows as it is, whole.
#[test]
fn a_message_of_too_many_parts_stays_english() {
    let t = tongue("de", GERMAN);
    let few = vec!["no such file"; 20].join("; ");
    assert_eq!(t.message(&few), vec!["die Datei fehlt"; 20].join("; "));
    let many = vec!["no such file"; 2 * super::PIECES].join("; ");
    assert_eq!(t.message(&many), many);
}

/// The English of a translation is never the id of its row.
#[test]
fn backwards_from_a_row_for_one_command() {
    let t = tongue("de", GERMAN);
    let label = plain_text::label_of("path.reverseContours").expect("a command");
    assert_eq!(t.english_of("Richtung umkehren"), [label]);
    assert!(t.english_of("Deutsch").is_empty(), "language.name");
}

/// The `Id` of a control is made of its English name, so it is the same in every language: also where a region shows the word
/// of its language, where a value stands in the name, and in the test language, which has no catalog.
#[test]
fn a_control_is_known_by_its_english_name_in_every_language() {
    let names = ["Quince row", "Medlar row", "Stem of n", "Stem of Kvittenrad", "Not in a catalog", "a – b"];
    let both = [
        ("sv", "\tQuince row\tKvittenrad\n\tMedlar row\tMispelrad\n\tStem of {letter}\tStam i {letter}\n\t{command}: {why}\t{command} – {why}\n"),
        ("sv-fi", "\tMedlar row\tMispelraden\n"),
    ];
    let i18n = Arc::new(only(both.map(|(code, text)| Extra { code: code.into(), text: text.into() }).into()));
    for (code, shown) in [("sv", "Mispelrad"), ("sv-fi", "Mispelraden"), ("pseudo", "⟦Medlar row⟧")] {
        let lang = i18n.from_code(code).expect("the catalog is offered");
        let host = Host::builder(APP).i18n(Arc::clone(&i18n)).lang(lang).build();
        let t = Tongue::new(&host);
        assert_eq!(t.name("Medlar row"), shown);
        for name in names {
            let drawn = match name.strip_prefix("Stem of ") {
                Some(letter) => craft::i18n::fmt(&t.name("Stem of {letter}"), &[("letter", letter)]),
                None => t.name(name).into_owned(),
            };
            assert_eq!(t.key_of(&drawn), name, "{code}: {drawn}");
        }
    }
    // The word of the language that the region has another one for is a name out of the font there.
    let lang = i18n.from_code("sv-fi").expect("the catalog is offered");
    assert!(Tongue::new(&Host::builder(APP).i18n(i18n).lang(lang).build()).english_of("Mispelrad").is_empty());
}

/// In English the window says what the control channel says.
#[test]
fn english_is_the_text_itself() {
    let t = Tongue::default();
    let unpasted = "edit.paste: Nothing pasted. The copied glyph has no drawing in Regular.";
    for text in ["path.makeArc: select a glyph first", "Saved: a.glyphs", "run `path.makeArc` first", "a.nope: unknown command", unpasted, ""] {
        assert_eq!(plain_text::said(&t, text, None), plain_text::status(text, None));
    }
    // It says itself what was not done, so no command stands in front of it.
    let t = tongue("de", "@msg\tNothing pasted. The copied glyph has no drawing in {master}.\tNichts eingesetzt. Die Glyphe ist in {master} leer.\n");
    assert_eq!(plain_text::said(&t, unpasted, None), "Nichts eingesetzt. Die Glyphe ist in Regular leer.");
}

#[test]
fn one_row_serves_a_name_with_and_without_an_ellipsis() {
    let t = tongue("de", GERMAN);
    assert_eq!((t.name("Export Font"), t.name("Export Font…")), ("Schrift exportieren".into(), "Schrift exportieren…".into()));
    assert_eq!(t.name("Export Fonts…"), "Export Fonts…");
    assert_eq!((t.name("New Set"), t.name("New Set…")), ("Neuer Satz".into(), "Neuer Satz…".into()));
    assert_eq!(t.english_of("Neuer Satz"), ["New Set"]);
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
    let names: Vec<String> = languages(&i18n).into_iter().map(|(_, name)| name).collect();
    assert_eq!(names, ["English", "正體中文"]);
}

/// A template with hardly a word of its own fits by chance: a file, a style or a macro keeps its name in front of a colon, and
/// lines that have rows of their own are looked up.
#[test]
fn a_template_that_fits_by_chance_changes_no_name() {
    let t = tongue(
        "de",
        "\t“{name}”\t„{name}“\n\
         @msg\t{a} and {b}\t{a} und {b}\n\
         @msg\t{glyph} in {name}\t{glyph} von {name}\n\
         @msg\t{value} {unit}\t{value} {unit}\n\
         @msg\t{sentence}.\t{sentence}.\n\
         @msg\tAdd {name}\t{name} hinzufügen\n\
         @msg\t{name} is locked\t{name} ist gesperrt\n\
         @msg\tselect a glyph first\tzuerst eine Glyphe wählen\n\
         @msg\tstep {step}: {why}\tSchritt {step}: {why}\n\
         @msg\tlayer at {at}: {n}\tEbene bei {at}: {n}\n\
         @msg\tClean Up {count}\t{count} aufräumen\n\
         @msg\t{count} of guide {k} removed\t{count} von Linie {k} entfernt\n\
         @msg\t{n} of glyph `{name}`\t{n} der Glyphe `{name}`\n\
         @msg\tno such file\tdie Datei fehlt\n\
         @msg\tglyph not in font\tGlyphe nicht vorhanden\n",
    );
    for (text, shown) in [
        ("glyph not in font: a.sc", "Glyphe nicht vorhanden: a.sc"),
        ("a.json: step 2: no such file", "a.json: Schritt 2: die Datei fehlt"),
        ("a.json: step Black: no such file", "a.json: step Black: die Datei fehlt"),
        ("a.json: layer at 3: no such file", "a.json: Ebene bei 3: die Datei fehlt"),
        ("Clean Up Italics: no such file", "Clean Up Italics: die Datei fehlt"),
        ("Clean Up 3 Stems: no such file", "Clean Up 3 Stems: die Datei fehlt"),
        ("Clean Up 3", "3 aufräumen"),
        ("Add 2: no such file", "Add 2: die Datei fehlt"),
        ("a.ufo: 2 links of guide 0 removed", "a.ufo: 2 links von Linie 0 entfernt"),
        ("a.ufo: `a` › `b` of glyph `n`", "a.ufo: „a“ › „b“ der Glyphe „n“"),
        ("/x/Black and White.json: no such file", "/x/Black and White.json: die Datei fehlt"),
        ("Light in Dark: no such file", "Light in Dark: die Datei fehlt"),
        ("Add on.json: no such file", "Add on.json: die Datei fehlt"),
        ("a.ttf: n is locked", "a.ttf: n ist gesperrt"),
        ("select a glyph first\nno such file", "Zuerst eine Glyphe wählen\ndie Datei fehlt"),
        ("Add SemiBold", "SemiBold hinzufügen"),
        ("select a glyph first\nAdd SemiBold", "Zuerst eine Glyphe wählen\nAdd SemiBold"),
    ] {
        assert_eq!(plain_text::said(&t, text, None), shown, "{text}");
    }
    let own = ["{a} and {b}", "{value} {unit}", "In {glyph}: {cause}", "Add {name}", "{name} is locked", "`{{` in {name} is open"];
    assert_eq!(own.map(super::own_words), [0, 0, 0, 1, 2, 2]);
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

/// A translation with another value than its English would show `{name}` in the window, or leave the name out.
#[test]
fn every_translation_has_the_values_of_its_english() {
    let values = |text: &str| -> std::collections::BTreeSet<String> {
        text.split('{').skip(1).filter_map(|rest| rest.split_once('}')).map(|(name, _)| name.to_owned()).collect()
    };
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../i18n/locales");
    for language in std::fs::read_dir(&folder).unwrap().flatten().filter(|entry| entry.path().is_dir()) {
        let code = language.file_name().into_string().unwrap();
        let text = std::fs::read_to_string(language.path().join("glyphcraft.tsv")).unwrap();
        for row in craft::i18n::catalog::parse(&text, craft::i18n::plural_forms(&code)).0 {
            assert_eq!(values(&row.translation), values(&row.source), "{code}: {}", row.source);
        }
    }
}
