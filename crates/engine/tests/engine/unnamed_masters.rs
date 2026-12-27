//! Fonts without a family or style name. A source of a designspace whose UFO has no style name gives a master without a
//! name, and what the app says of it calls it by its id (`Font::master_label`), never by nothing.
// Integration tests may unwrap and panic, unlike shipped code (AGENTS.md › Never crash).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
use glyphcraft_engine::model::plist::Value as Plist;
use glyphcraft_io_ufo::{Files, designspace as ds, ufo};
use glyphcraft_testkit::temp_dir;
use serde_json::{Value, json};

/// Writes a designspace of two sources, `source.thin` and `source.bold`, whose UFOs state no style name.
fn designspace() -> PathBuf {
    let dir = temp_dir("unnamed-masters");
    let plist = |body: &str| format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n{body}\n</plist>\n");
    let glif = |name: &str| {
        let points: String = [(50, 0), (450, 0), (450, 700), (50, 700)].map(|(x, y)| format!("<point x=\"{x}\" y=\"{y}\" type=\"line\"/>")).concat();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<glyph name=\"{name}\" format=\"2\"><advance width=\"500\"/>\
<outline><contour>{points}</contour></outline></glyph>\n"
        )
    };
    let mut sources = String::new();
    for (name, at) in [("thin", 300), ("bold", 700)] {
        let ufo = dir.join(format!("{name}.ufo"));
        std::fs::create_dir_all(ufo.join("glyphs")).unwrap();
        for (file, text) in [
            ("metainfo.plist", plist("<dict><key>creator</key><string>test</string><key>formatVersion</key><integer>3</integer></dict>")),
            ("fontinfo.plist", plist("<dict><key>familyName</key><string>Unnamed</string><key>unitsPerEm</key><integer>1000</integer></dict>")),
            ("layercontents.plist", plist("<array><array><string>public.default</string><string>glyphs</string></array></array>")),
            ("glyphs/contents.plist", plist("<dict><key>A</key><string>A_.glif</string><key>B</key><string>B_.glif</string></dict>")),
            ("glyphs/A_.glif", glif("A")),
            ("glyphs/B_.glif", glif("B")),
        ] {
            std::fs::write(ufo.join(file), text).unwrap();
        }
        sources.push_str(&format!(
            "<source filename=\"{name}.ufo\" name=\"source.{name}\"><location><dimension name=\"Weight\" xvalue=\"{at}\"/></location></source>"
        ));
    }
    let path = dir.join("Unnamed.designspace");
    let axes = "<axes><axis tag=\"wght\" name=\"Weight\" minimum=\"300\" maximum=\"700\" default=\"300\"/></axes>";
    let text = format!("<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">{axes}<sources>{sources}</sources></designspace>\n");
    std::fs::write(&path, text).unwrap();
    path
}

/// That `message` calls the master `id` and leaves no gap where a name belongs.
fn names(message: &str, id: &str) {
    assert!(message.contains(id), "{message}");
    for gap in ["``", "()", "aster  ", "asters  "] {
        assert!(!message.contains(gap), "`{gap}` in: {message}");
    }
}

const FAMILY: &str = "FAMILYNAME";
const STYLE: &str = "STYLENAME";

/// What becomes of the two names of a file, a font of one master: those the font holds, what a save without an edit writes,
/// and what it writes once both names are given.
struct Case {
    held: [String; 2],
    was: String,
    saved: String,
    named: String,
}

impl Case {
    fn of(was: String, read: impl Fn(&str) -> Font, write: impl Fn(&Font) -> String) -> Case {
        let mut font = read(&was);
        let held = [font.family_name.clone(), font.masters[0].name.clone()];
        let saved = write(&font);
        font.family_name = "Harbor".into();
        Arc::make_mut(&mut font.masters)[0].name = "Book".into();
        Case { held, saved, named: write(&font), was }
    }
}

/// `text` with both names written as `spell` gives them, or, for a file that states none, without the lines `drop` picks.
fn restated(text: &str, stated: Option<&str>, spell: impl Fn(&str) -> [(String, String); 2], drop: impl Fn(&str) -> bool) -> String {
    match stated {
        Some(name) => spell(name).iter().fold(text.to_string(), |text, (from, to)| {
            assert!(text.contains(from), "no {from} in {text}");
            text.replace(from, to)
        }),
        None => text.split_inclusive('\n').filter(|line| !drop(line)).collect(),
    }
}

fn blank_font() -> Font {
    let mut font = Font::new(FAMILY);
    Arc::make_mut(&mut font.masters)[0].name = STYLE.into();
    font
}

fn glyphs_case(stated: Option<&str>) -> Case {
    let text = glyphcraft_io_glyphs::write(&blank_font()).unwrap();
    let spell = |name: &str| [FAMILY, STYLE].map(|n| (format!("= {n};"), format!("= \"{name}\";")));
    let was = restated(&text, stated, spell, |line| line.contains(FAMILY) || line.contains(STYLE));
    Case::of(was, |text| glyphcraft_io_glyphs::read(text).unwrap(), |font| glyphcraft_io_glyphs::write(font).unwrap())
}

const INFO: &str = "fontinfo.plist";

fn info_of(files: &Files) -> String {
    String::from_utf8(files[INFO].clone()).unwrap()
}

/// The font information of a UFO with the names as `stated`.
fn info(files: &Files, stated: Option<&str>) -> String {
    let spell = |name: &str| [FAMILY, STYLE].map(|n| (format!("<string>{n}</string>"), format!("<string>{name}</string>")));
    let names = [FAMILY, STYLE, "<key>familyName</key>", "<key>styleName</key>"];
    restated(&info_of(files), stated, spell, |line| names.iter().any(|n| line.contains(n)))
}

fn ufo_case(stated: Option<&str>) -> Case {
    let files = ufo::write(&blank_font()).unwrap();
    let read = |text: &str| {
        let mut files = files.clone();
        files.insert(INFO.into(), text.as_bytes().to_vec());
        ufo::read(&files).unwrap()
    };
    Case::of(info(&files, stated), read, |font| info_of(&ufo::write(font).unwrap()))
}

/// The document and its UFO's font information, one after the other.
fn designspace_case(stated: Option<&str>) -> Case {
    let files = ufo::write(&blank_font()).unwrap();
    let names = stated.map(|n| format!(" familyname=\"{n}\" stylename=\"{n}\"")).unwrap_or_default();
    let document = format!(
        "<?xml version='1.0' encoding='UTF-8'?>\n<designspace format=\"5.0\">\n  <axes>\n    <axis tag=\"wght\" name=\"Weight\" \
minimum=\"300\" maximum=\"700\" default=\"300\"/>\n  </axes>\n  <sources>\n    <source filename=\"One.ufo\" name=\"one\"{names}>\n      \
<location>\n        <dimension name=\"Weight\" xvalue=\"300\"/>\n      </location>\n    </source>\n  </sources>\n</designspace>\n"
    );
    let read = |text: &str| {
        let (document, info) = text.split_at(document.len());
        let mut files = files.clone();
        files.insert(INFO.into(), info.as_bytes().to_vec());
        ds::read(document, &BTreeMap::from([("One.ufo".to_string(), files)])).unwrap()
    };
    let write = |font: &Font| {
        let out = ds::write(font).unwrap();
        format!("{}{}", out.document, info_of(&out.ufos["One.ufo"]))
    };
    Case::of(format!("{document}{}", info(&files, stated)), read, write)
}

/// A name of blanks alone is none, in every format, and a save leaves it in the file until the font gets another.
#[test]
fn a_blank_name_is_no_name_and_stays_in_the_file() {
    for (stated, held) in [(None, ""), (Some(""), ""), (Some("  "), ""), (Some(" Bold "), " Bold "), (Some("Bold"), "Bold")] {
        for (format, case) in [("glyphs", glyphs_case(stated)), ("ufo", ufo_case(stated)), ("designspace", designspace_case(stated))] {
            assert_eq!(case.held, [held, held], "{format}: {stated:?}");
            // The .glyphs writer quotes a name only where it has to.
            if (format, stated) != ("glyphs", Some("Bold")) {
                assert_eq!(case.saved, case.was, "{format}: {stated:?}");
            }
            assert!(case.named.contains("Harbor") && case.named.contains("Book"), "{format}: {stated:?}: {}", case.named);
        }
    }
}
