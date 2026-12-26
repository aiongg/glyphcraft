//! The page Credits (card I3): who made the font and its version, what others may do with it, and the rest that a file says
//! of its origin.

use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::fontinfo::value::number;
use glyphcraft_model::Font;
use glyphcraft_model::plist::Value as Plist;
use serde_json::json;

use super::fields::Fields;
use crate::places::PlaceCx;
use crate::places::kit::panel::{Choice, List, Section, Text};

craft::ui::words! {
    /// The words of the page Credits.
    pub struct CreditsWords {
        credits: "glyphcraftInfoCredits.credits" = "Credits";
        designer: "glyphcraftInfoCredits.designer" = "Designer";
        maker: "glyphcraftInfoCredits.maker" = "Manufacturer";
        maker_page: "glyphcraftInfoCredits.makerPage" = "Website";
        version: "glyphcraftInfoCredits.version" = "Version";
        version_wrong: "glyphcraftInfoCredits.versionWrong" = "A number such as 1.005";
        code: "glyphcraftInfoCredits.code" = "Vendor ID";
        code_wrong: "glyphcraftInfoCredits.codeWrong" = "Up to 4 letters or digits";
        rights: "glyphcraftInfoCredits.rights" = "License";
        license: "glyphcraftInfoCredits.license" = "License";
        no_license: "glyphcraftInfoCredits.noLicense" = "None";
        open_license: "glyphcraftInfoCredits.openLicense" = "SIL Open Font License";
        commercial_license: "glyphcraftInfoCredits.commercialLicense" = "Commercial";
        own_license: "glyphcraftInfoCredits.ownLicense" = "Custom";
        copyright: "glyphcraftInfoCredits.copyright" = "Copyright";
        copyright_like: "glyphcraftInfoCredits.copyrightLike" = "Copyright 2026 Your Name";
        trademark: "glyphcraftInfoCredits.trademark" = "Trademark";
        embedding: "glyphcraftInfoCredits.embedding" = "Embedding";
        installable: "glyphcraftInfoCredits.installable" = "Installable";
        editable: "glyphcraftInfoCredits.editable" = "Editable";
        print: "glyphcraftInfoCredits.print" = "Preview and Print";
        restricted: "glyphcraftInfoCredits.restricted" = "Not Allowed";
        details: "glyphcraftInfoCredits.details" = "Details";
        license_text: "glyphcraftInfoCredits.licenseText" = "License text";
        license_page: "glyphcraftInfoCredits.licensePage" = "License website";
        designer_page: "glyphcraftInfoCredits.designerPage" = "Designer website";
        date: "glyphcraftInfoCredits.date" = "Date";
        description: "glyphcraftInfoCredits.description" = "Description";
        web: "glyphcraftInfoCredits.web" = "https://";
        missing: template "glyphcraftInfoCredits.missing" = "Missing: {what}";
    }
}

/// The Open Font License as fonts state it: our sentence with the license's name and address.
const OPEN_LICENSE: &str = "This font is licensed under the SIL Open Font License, Version 1.1. The license and answers to common questions are at https://openfontlicense.org";
const OPEN_LICENSE_PAGE: &str = "https://openfontlicense.org";

/// What a font that is sold states, and the sentence it is known by. What a maker adds after it leaves it commercial.
const COMMERCIAL_LICENSE: &str = "This is a commercial font. Its use requires a license from its maker.";
const COMMERCIAL: &str = "This is a commercial font.";
/// The Open Font License by its name, as fonts of every maker state it.
const OPEN: &str = "SIL Open Font License";

fn value(cx: &PlaceCx<'_>, key: &str) -> String {
    cx.view.doc.font.info.properties.value(key).unwrap_or_default().to_string()
}

/// The version as people write it.
fn version(cx: &PlaceCx<'_>) -> String {
    format!("{}.{:03}", cx.view.doc.font.version_major, cx.view.doc.font.version_minor)
}

/// The two numbers of a typed version: `1.5` is 1.500, as programs read it.
fn parse_version(text: &str) -> Option<(u16, u16)> {
    let text = text.trim().trim_start_matches(['v', 'V']).trim();
    let (major, minor) = text.split_once(['.', ',']).unwrap_or((text, ""));
    let figures = |s: &str| s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit());
    if major.is_empty() || !figures(major) || !figures(minor) || minor.len() > 3 {
        return None;
    }
    let major: u16 = major.parse().ok().filter(|m| *m <= 32_767)?;
    Some((major, format!("{minor:0<3}").parse().ok()?))
}

/// What is missing for a release, in a few words.
pub fn open(cx: &PlaceCx<'_>, words: &CreditsWords) -> Option<String> {
    let missing: Vec<&str> = [("designers", &words.designer), ("copyrights", &words.copyright), ("licenses", &words.license)]
        .into_iter()
        .filter(|(key, _)| value(cx, key).trim().is_empty())
        .map(|(_, name)| name.as_str())
        .collect();
    (!missing.is_empty()).then(|| words.missing.fill(&[("what", missing.join(", ").as_str())]))
}

/// Writes a field, or takes it away once it is empty.
fn set(fields: &mut Fields, cx: &mut PlaceCx<'_>, key: &str, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        fields.run(cx, key, "font.info.removeField", json!({ "scope": "font", "keys": [key] }));
    } else {
        fields.run(cx, key, "font.info.set", json!({ "values": { key: text } }));
    }
}

/// A maker's code as the format holds it: up to four characters of ASCII.
fn is_code(text: &str) -> bool {
    text.len() <= 4 && text.bytes().all(|b| (0x20..0x7F).contains(&b))
}

/// What a font may be embedded for: the bit of `fsType` that says so. Without one it may be installed.
const INSTALLABLE: i64 = 0;
const RESTRICTED: i64 = 1;
const PRINT: i64 = 2;
const EDITABLE: i64 = 3;

/// The parameter that holds it.
const EMBEDDING: &str = "fsType";

/// The bits the font states; `None` when it states none, which exports it as editable.
fn bits(font: &Font) -> Option<Vec<i64>> {
    let value = font.info.params.get(EMBEDDING)?;
    Some(match value {
        Plist::Array(all) => all.items.iter().filter_map(number).map(|n| n as i64).collect(),
        other => number(other).map(|n| n as i64).into_iter().collect(),
    })
}

/// The choice `bits` stand for. Of several the one that allows most counts.
fn embedding(bits: Option<&[i64]>) -> i64 {
    bits.map_or(EDITABLE, |bits| [EDITABLE, PRINT, RESTRICTED].into_iter().find(|b| bits.contains(b)).unwrap_or(INSTALLABLE))
}

/// The bits for `choice`, with those of `bits` that say something else: no subsetting, only bitmaps.
fn with_embedding(bits: Option<&[i64]>, choice: i64) -> Vec<i64> {
    let kept = bits.unwrap_or_default().iter().copied().filter(|b| *b > EDITABLE);
    Some(choice).filter(|c| *c != INSTALLABLE).into_iter().chain(kept).collect()
}

/// The fields of each section.
const CREDITS: [&str; 5] = ["designers", "manufacturers", "manufacturerURL", VERSION, "vendorID"];
const RIGHTS: [&str; 4] = [LICENSE, "copyrights", "trademarks", EMBEDDING];
const DETAILS: [&str; 5] = ["licenses", "licenseURL", "designerURL", DATE, "descriptions"];
const VERSION: &str = "versionMajor";
const DATE: &str = "date";
/// The list over the text of the license.
const LICENSE: &str = "license";

/// A row for the text `key` of the font. With more than one of `rows` it goes over several lines.
fn text(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, key: &str, (name, placeholder): (&str, &str), rows: usize) -> Option<String> {
    let now = value(cx, key);
    // A text with breaks keeps them only in a field over several lines.
    let rows = if now.contains('\n') { rows.max(3) } else { rows };
    let field = Text::new(name, Some(&now)).placeholder(placeholder);
    if rows > 1 { fields.long_row(ui, key, name, field, rows) } else { fields.text_row(ui, key, name, field) }
}

/// [`text`], and the change when another one is entered.
fn text_field(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, key: &str, words: (&str, &str), rows: usize) {
    if let Some(entered) = text(ui, cx, fields, key, words, rows) {
        set(fields, cx, key, &entered);
    }
}

pub fn page(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields) {
    let words = Env::of(ui).words::<CreditsWords>();
    let web = words.web.as_str();
    fields.unfold(cx, "info.credits", &CREDITS);
    Section::new("info.credits", words.credits.as_str()).show(ui, cx, |ui, cx| {
        text_field(ui, cx, fields, "designers", (words.designer.as_str(), ""), 1);
        text_field(ui, cx, fields, "manufacturers", (words.maker.as_str(), ""), 1);
        text_field(ui, cx, fields, "manufacturerURL", (words.maker_page.as_str(), web), 1);
        version_field(ui, cx, fields, &words);
        match text(ui, cx, fields, "vendorID", (words.code.as_str(), ""), 1) {
            Some(entered) if !is_code(entered.trim()) => fields.refuse("vendorID", words.code_wrong.as_str()),
            Some(entered) => set(fields, cx, "vendorID", &entered),
            None => {}
        }
    });
    fields.unfold(cx, "info.rights", &RIGHTS);
    Section::new("info.rights", words.rights.as_str()).show(ui, cx, |ui, cx| {
        license(ui, cx, fields, &words);
        text_field(ui, cx, fields, "copyrights", (words.copyright.as_str(), words.copyright_like.as_str()), 1);
        text_field(ui, cx, fields, "trademarks", (words.trademark.as_str(), ""), 1);
        embedding_field(ui, cx, fields, &words);
    });
    fields.unfold(cx, "info.details", &DETAILS);
    Section::new("info.details", words.details.as_str()).show(ui, cx, |ui, cx| {
        text_field(ui, cx, fields, "licenses", (words.license_text.as_str(), ""), 3);
        text_field(ui, cx, fields, "licenseURL", (words.license_page.as_str(), web), 1);
        text_field(ui, cx, fields, "designerURL", (words.designer_page.as_str(), web), 1);
        date(ui, cx, fields, &words);
        text_field(ui, cx, fields, "descriptions", (words.description.as_str(), ""), 3);
    });
}

fn version_field(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &CreditsWords) {
    let (now, name) = (version(cx), words.version.as_str());
    if let Some(text) = fields.text_row(ui, VERSION, name, Text::new(name, Some(&now)).placeholder("1.000")) {
        match parse_version(&text) {
            Some((major, minor)) => fields.run(cx, VERSION, "font.info.set", json!({ "values": { "versionMajor": major, "versionMinor": minor } })),
            None => fields.refuse(VERSION, words.version_wrong.as_str()),
        }
    }
}

/// The day the font states it was made.
fn date(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &CreditsWords) {
    // The time of the day goes unseen and stays until another day is typed.
    let now = cx.view.doc.font.info.date.as_deref().and_then(|d| d.get(..10)).unwrap_or_default().to_string();
    let name = words.date.as_str();
    if let Some(text) = fields.text_row(ui, DATE, name, Text::new(name, Some(&now)).placeholder("2026-12-24")) {
        fields.run(cx, DATE, "font.info.updateDate", json!({ "date": text.trim() }));
    }
}

/// What the text of the license says it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum License {
    None,
    Open,
    Commercial,
    Custom,
}

impl License {
    fn of(text: &str) -> License {
        match text {
            text if text.trim().is_empty() => License::None,
            text if text.contains(OPEN) => License::Open,
            text if text.contains(COMMERCIAL) => License::Commercial,
            _ => License::Custom,
        }
    }
}

/// The list of licenses. One of one's own is typed in the text of the license, where Custom leads.
fn license(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &CreditsWords) {
    let choices = [
        Choice::new(License::None, words.no_license.as_str()),
        Choice::new(License::Open, words.open_license.as_str()),
        Choice::new(License::Commercial, words.commercial_license.as_str()),
        Choice::new(License::Custom, words.own_license.as_str()),
    ];
    let now = License::of(&value(cx, "licenses"));
    let name = words.license.as_str();
    match fields.list_row(ui, LICENSE, name, List::new(name, Some(&now), &choices)) {
        Some(License::None) => {
            let keys: Vec<&str> = ["licenses", "licenseURL"].into_iter().filter(|key| !value(cx, key).is_empty()).collect();
            fields.run(cx, LICENSE, "font.info.removeField", json!({ "scope": "font", "keys": keys }));
        }
        Some(License::Open) => {
            fields.run(cx, LICENSE, "font.info.set", json!({ "values": { "licenses": OPEN_LICENSE, "licenseURL": OPEN_LICENSE_PAGE } }));
        }
        Some(License::Commercial) => {
            let mut steps = vec![json!({ "command": "font.info.set", "params": { "values": { "licenses": COMMERCIAL_LICENSE } } })];
            // The address of a font under the Open Font License is that license's, however a maker spells it, and says
            // nothing of a font that is sold. Under another license or none, a maker's own page stays.
            let page = value(cx, "licenseURL");
            if page == OPEN_LICENSE_PAGE || (now == License::Open && !page.is_empty()) {
                steps.push(json!({ "command": "font.info.removeField", "params": { "scope": "font", "keys": ["licenseURL"] } }));
            }
            fields.run(cx, LICENSE, "command.batch", json!({ "label": "Set Font Info", "steps": steps }));
        }
        Some(License::Custom) => fields.seek("licenses"),
        None => {}
    }
}

fn embedding_field(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &CreditsWords) {
    let bits = bits(&cx.view.doc.font);
    let choices = [
        Choice::new(INSTALLABLE, words.installable.as_str()),
        Choice::new(EDITABLE, words.editable.as_str()),
        Choice::new(PRINT, words.print.as_str()),
        Choice::new(RESTRICTED, words.restricted.as_str()),
    ];
    let now = embedding(bits.as_deref());
    let name = words.embedding.as_str();
    if let Some(choice) = fields.list_row(ui, EMBEDDING, name, List::new(name, Some(&now), &choices)) {
        let value = with_embedding(bits.as_deref(), choice);
        let params = json!({ "scope": "font", "name": EMBEDDING, "value": value, "enabled": true, "addMissing": true });
        fields.run(cx, EMBEDDING, "font.customParameters.set", params);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        COMMERCIAL_LICENSE, EDITABLE, INSTALLABLE, License, OPEN_LICENSE, PRINT, RESTRICTED, embedding, is_code, parse_version, with_embedding,
    };

    #[test]
    fn a_version_reads_as_a_number_with_three_places() {
        let of = ["1.005", "1.5", " v2 ", "0,75", "1.0005", "1.2.3", "", "x", "40000", "1.-5"].map(parse_version);
        assert_eq!(of, [Some((1, 5)), Some((1, 500)), Some((2, 0)), Some((0, 750)), None, None, None, None, None, None]);
    }

    /// The choice leaves the bits alone that say something else.
    #[test]
    fn embedding_reads_and_writes_its_own_bits() {
        assert_eq!([None, Some(&[][..]), Some(&[1, 8][..]), Some(&[2][..])].map(embedding), [EDITABLE, INSTALLABLE, RESTRICTED, PRINT]);
        assert_eq!(with_embedding(Some(&[1, 8]), PRINT), [2, 8]);
        assert_eq!(with_embedding(Some(&[3, 9]), INSTALLABLE), [9]);
    }

    #[test]
    fn a_makers_code_has_up_to_four_characters() {
        assert_eq!(["ABCD", "A B", "ABCDE", "é"].map(is_code), [true, true, false, false]);
    }

    #[test]
    fn a_license_is_known_by_its_name() {
        let ours = "This Font Software is licensed under the SIL Open Font License, Version 1.1.";
        assert_eq!(
            ["", " ", OPEN_LICENSE, ours, COMMERCIAL_LICENSE, "Ask us"].map(License::of),
            [License::None, License::None, License::Open, License::Open, License::Commercial, License::Custom]
        );
    }
}
