//! What the search behind the **+** offers: the names a font can have, then the rare entries of the engine's catalog.

use glyphcraft_kit::{Value, json, ours, t};
use glyphcraft_widgets::finder::Choice;

/// The name rows of the page Font, in their order. A row is there as soon as the font has it.
pub const NAMES: &[&str] = &[
    "designers",
    "designerURL",
    "manufacturers",
    "manufacturerURL",
    "copyrights",
    "licenses",
    "licenseURL",
    "trademarks",
    "descriptions",
    "sampleTexts",
    "vendorID",
];

/// Where the other languages of the family name are.
pub const FAMILY_NAMES: &str = "familyNames";

/// What a name is for, by its key.
const WHAT: &[(&str, &str)] = &[
    ("designers", "Who drew the letters."),
    ("designerURL", "The web address of the designer. It starts with https://."),
    ("manufacturers", "Who makes and sells the font."),
    ("manufacturerURL", "The web address of the manufacturer. It starts with https://."),
    ("copyrights", "The copyright line, such as “Copyright 2026 Your Name”."),
    ("versionString", "The version as a text of your own. %d.%03d stands for the version number."),
    ("vendorID", "Four characters that stand for the manufacturer in the font file."),
    ("uniqueID", "A text no other font has. Without it, one is made from the version and the name."),
    ("licenses", "What a buyer may do with the font."),
    ("licenseURL", "Where the whole license can be read. It starts with https://."),
    ("trademarks", "The trademark line, such as “… is a trademark of …”."),
    ("descriptions", "A few sentences on the font. Some apps show them in their font list."),
    ("sampleTexts", "The words an app shows as a preview of the font."),
    ("postscriptFontName", "The name printers and PDF files use: letters, figures and one hyphen, no spaces."),
    ("postscriptFullNames", "The whole name with its style, as some apps show it."),
    ("compatibleFullNames", "A whole name for old Mac apps, when theirs has to be another."),
    ("WWSFamilyName", "The family name for apps that only know weight, width and slope."),
    ("WWSSubfamilyName", "The style name for apps that only know weight, width and slope."),
    ("variationsPostScriptNamePrefix", "What the names of a variable font’s instances begin with in PDF files."),
    ("styleNames", "The style name in several languages."),
    ("styleMapFamilyNames", "The family name for apps that only know Regular, Bold, Italic and Bold Italic."),
    ("styleMapStyleNames", "The style name for apps that only know Regular, Bold, Italic and Bold Italic."),
    ("preferredFamilyNames", "The family name for apps that show all instances in one family."),
    ("preferredSubfamilyNames", "The style name for apps that show all instances in one family."),
    ("variableStyleNames", "The style name of this instance inside the variable font."),
    ("familyNames", "The family name of this instance, when it differs from the font’s."),
];

const SQUARE_GRID: &str = "CJK Grid";
/// The character list of a CID-keyed font.
pub const CHARACTER_LIST: &str = "ROS";

/// The name an entry has in the window, where that is another than the engine's.
pub fn label(key: &str) -> Option<&'static str> {
    match key {
        SQUARE_GRID => Some("Square Grid"),
        CHARACTER_LIST => Some("Character List"),
        _ => None,
    }
}

/// What an entry begins with, where the engine's empty value shows nothing.
pub fn first_value(key: &str) -> Option<Value> {
    match key {
        SQUARE_GRID => Some(json!(8)),
        "Square Guide" => Some(json!("80")),
        CHARACTER_LIST => Some(json!("Adobe-Identity-0")), // brand-ok: the name in the font file
        "TTFStems" | "TTFZones" => Some(json!([])),
        _ => None,
    }
}

/// The names that aren’t there yet, those of the page first.
pub fn fields(offered: Option<&Value>) -> Vec<Choice> {
    let list = offered.and_then(|all| all.get("fields")).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let mut choices: Vec<(usize, Choice)> = Vec::new();
    for field in list {
        let text = |key: &str| field.get(key).and_then(Value::as_str).unwrap_or_default();
        let key = text("key");
        if field.get("present").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }
        let what = WHAT.iter().find(|(known, _)| *known == key).map_or("", |(_, what)| what);
        let at = NAMES.iter().position(|name| *name == key).unwrap_or(NAMES.len());
        let label = text("label");
        let choice =
            Choice { key: format!("field:{key}"), name: ours(label).shown().to_owned(), also: format!("{key} {label}"), what: t(what).to_owned() };
        choices.push((at, choice));
    }
    choices.sort_by_key(|(at, _)| *at);
    choices.into_iter().map(|(_, choice)| choice).collect()
}

/// An older spelling of a parameter that the catalog has as an entry of its own. Fonts that have it are read, and the
/// search finds the parameter by it.
const OLDER: (&str, &str) = ("Variation Font Origin", "Variable Font Origin");

/// The entries of the catalog that aren’t names.
pub fn entries(described: Option<&Value>) -> Vec<Choice> {
    let list = described.and_then(|all| all.get("parameters")).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let is_name = |entry: &&Value| entry.get("property").and_then(Value::as_bool).unwrap_or(false);
    let choice = |entry: &Value| {
        let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let also: Vec<&str> = entry.get("aliases").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        let (name, mut also) = (text("name"), also.join(" "));
        if name == OLDER.1 {
            also = format!("{also} {}", OLDER.0);
        }
        let key = format!("entry:{name}");
        match label(&name) {
            Some(label) => {
                let (more, what) = match name.as_str() {
                    CHARACTER_LIST => (
                        "CID CMap Identity Japan1 GB1 CNS1 Korea1 KR Manga1",
                        "The numbers of the characters in an OTF for Chinese, Japanese or Korean.",
                    ),
                    _ => ("", "A grid behind the drawing of Han, kana, Hangul and Bopomofo characters. The number counts its rows and its columns."),
                };
                Choice { key, name: t(label).to_owned(), also: format!("{name} {label} {also} {more}"), what: t(what).to_owned() }
            }
            None => {
                let what = ours(text("summary")).shown().to_owned();
                Choice { key, name: ours(&name).shown().to_owned(), also: format!("{name} {also}"), what }
            }
        }
    };
    let offered = |entry: &&Value| !is_name(entry) && entry.get("name").and_then(Value::as_str) != Some(OLDER.0);
    list.iter().filter(offered).map(choice).collect()
}
