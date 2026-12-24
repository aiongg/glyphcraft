//! Credits and rights: who made the font, what others may do with it, its version and its maker's code.

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::fontinfo::value::number;
use glyphcraft_model::Font;
use glyphcraft_model::plist::Value as Plist;
use serde_json::json;

use super::parts::{self, Field, Fields, Stand};
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::tokens::gap;

craft::ui::words! {
    /// The words of the page Credits and rights.
    pub struct CreditsWords {
        title: "glyphcraftReleaseCredits.title" = "Credits and rights";
        version: "glyphcraftReleaseCredits.version" = "Version";
        next: "glyphcraftReleaseCredits.next" = "Next version";
        version_wrong: "glyphcraftReleaseCredits.versionWrong" = "A number such as 1.005";
        date: "glyphcraftReleaseCredits.date" = "Date";
        now: "glyphcraftReleaseCredits.now" = "Now";
        designer: "glyphcraftReleaseCredits.designer" = "Designer";
        designer_page: "glyphcraftReleaseCredits.designerPage" = "Designer's web page";
        maker: "glyphcraftReleaseCredits.maker" = "Published by";
        maker_page: "glyphcraftReleaseCredits.makerPage" = "Publisher's web page";
        code: "glyphcraftReleaseCredits.code" = "Maker's code";
        code_wrong: "glyphcraftReleaseCredits.codeWrong" = "Up to 4 letters or figures";
        copyright: "glyphcraftReleaseCredits.copyright" = "Copyright";
        copyright_like: "glyphcraftReleaseCredits.copyrightLike" = "Copyright 2026 Your Name";
        license: "glyphcraftReleaseCredits.license" = "License";
        license_page: "glyphcraftReleaseCredits.licensePage" = "License web page";
        open_license: "glyphcraftReleaseCredits.openLicense" = "Use the SIL Open Font License";
        embedding: "glyphcraftReleaseCredits.embedding" = "Embedding";
        installable: "glyphcraftReleaseCredits.installable" = "Installable";
        editable: "glyphcraftReleaseCredits.editable" = "Editable";
        print: "glyphcraftReleaseCredits.print" = "Preview and print";
        restricted: "glyphcraftReleaseCredits.restricted" = "Restricted";
        trademark: "glyphcraftReleaseCredits.trademark" = "Trademark";
        description: "glyphcraftReleaseCredits.description" = "About the font";
        web: "glyphcraftReleaseCredits.web" = "https://";
        more: "glyphcraftReleaseCredits.more" = "All fields…";
        state_open: template "glyphcraftReleaseCredits.stateOpen" = "Missing: {what}";
        state_done: template "glyphcraftReleaseCredits.stateDone" = "Version {version}";
    }
}

/// The Open Font License as fonts state it: our sentence with the license's name and address.
const OPEN_LICENSE: &str = "This font is licensed under the SIL Open Font License, Version 1.1. The license and answers to common questions are at https://openfontlicense.org";
const OPEN_LICENSE_PAGE: &str = "https://openfontlicense.org";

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

/// What is missing for a release, and the words for it.
pub fn stand(cx: &PlaceCx<'_>, words: &CreditsWords) -> (String, Stand) {
    let missing: Vec<&str> = [("designers", &words.designer), ("copyrights", &words.copyright), ("licenses", &words.license)]
        .into_iter()
        .filter(|(key, _)| value(cx, key).trim().is_empty())
        .map(|(_, name)| name.as_str())
        .collect();
    if missing.is_empty() {
        (words.state_done.fill(&[("version", version(cx).as_str())]), Stand::Done)
    } else {
        (words.state_open.fill(&[("what", missing.join(", ").as_str())]), Stand::Open)
    }
}

/// Writes a field, or takes it away once it is empty.
fn set(fields: &mut Fields, cx: &mut PlaceCx<'_>, key: &str, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        fields.run(cx, key, "font.info.removeField", json!({ "scope": "font", "keys": [key] }));
    } else {
        let mut values = serde_json::Map::new();
        values.insert(key.to_string(), json!(text));
        fields.run(cx, key, "font.info.set", json!({ "values": values }));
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

pub fn page(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields) {
    let words = Env::of(ui).words::<CreditsWords>();
    parts::page(ui, words.title.as_str(), |ui| {
        ui.add_space(gap::S);
        version_field(ui, cx, fields, &words);
        date(ui, cx, fields, &words);
        let one = |ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, key: &'static str, title: &str, placeholder: &str, rows: usize| {
            let now = value(cx, key);
            let shown = Field { key, title, text: &now, placeholder };
            // A text with breaks keeps them only in a field over several lines.
            let rows = if now.contains('\n') { rows.max(3) } else { rows };
            if rows > 1 { parts::long_field(ui, cx, fields, &shown, rows) } else { parts::field(ui, cx, fields, &shown) }
        };
        let web = words.web.as_str();
        let first = [
            ("designers", &words.designer, "", 1),
            ("designerURL", &words.designer_page, web, 1),
            ("copyrights", &words.copyright, words.copyright_like.as_str(), 1),
            ("licenses", &words.license, "", 3),
            ("licenseURL", &words.license_page, web, 1),
        ];
        let then = [
            ("manufacturers", &words.maker, "", 1),
            ("manufacturerURL", &words.maker_page, web, 1),
            ("vendorID", &words.code, "", 1),
            ("trademarks", &words.trademark, "", 1),
            ("descriptions", &words.description, "", 3),
        ];
        for (key, title, placeholder, rows) in first {
            if let Some(text) = one(ui, cx, fields, key, title.as_str(), placeholder, rows) {
                set(fields, cx, key, &text);
            }
        }
        ui.add_space(gap::S);
        if kit::button(ui, words.open_license.as_str(), false, value(cx, "licenses") != OPEN_LICENSE).clicked() {
            fields.run(cx, "licenses", "font.info.set", json!({ "values": { "licenses": OPEN_LICENSE, "licenseURL": OPEN_LICENSE_PAGE } }));
        }
        embedding_field(ui, cx, fields, &words);
        for (key, title, placeholder, rows) in then {
            match one(ui, cx, fields, key, title.as_str(), placeholder, rows) {
                Some(text) if key == "vendorID" && !is_code(text.trim()) => fields.refuse(key, words.code_wrong.as_str()),
                Some(text) => set(fields, cx, key, &text),
                None => {}
            }
        }
        ui.add_space(gap::L);
        if kit::button(ui, words.more.as_str(), false, true).clicked() {
            cx.fire(CommandRef::with_params("font.info", json!({ "page": "more", "scope": "font" })));
        }
    });
}

fn version_field(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &CreditsWords) {
    const KEY: &str = "versionMajor";
    let now = version(cx);
    let shown = Field { key: KEY, title: words.version.as_str(), text: &now, placeholder: "1.000" };
    if let Some(text) = parts::field(ui, cx, fields, &shown) {
        match parse_version(&text) {
            Some((major, minor)) => fields.run(cx, KEY, "font.info.set", json!({ "values": { "versionMajor": major, "versionMinor": minor } })),
            None => fields.refuse(KEY, words.version_wrong.as_str()),
        }
    }
    ui.add_space(gap::S);
    if kit::button(ui, words.next.as_str(), false, cx.view.doc.font.version_minor < 999).clicked() {
        fields.run(cx, KEY, "font.info.stepVersion", json!({}));
    }
}

/// The day the font states it was made.
fn date(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &CreditsWords) {
    const KEY: &str = "date";
    // The time of the day goes unseen and stays until another day is typed.
    let now = cx.view.doc.font.info.date.as_deref().and_then(|d| d.get(..10)).unwrap_or_default().to_string();
    let shown = Field { key: KEY, title: words.date.as_str(), text: &now, placeholder: "2026-12-24" };
    if let Some(text) = parts::field(ui, cx, fields, &shown) {
        fields.run(cx, KEY, "font.info.updateDate", json!({ "date": text.trim() }));
    }
    ui.add_space(gap::S);
    if kit::button(ui, words.now.as_str(), false, true).clicked() {
        fields.run(cx, KEY, "font.info.updateDate", json!({}));
    }
}

fn embedding_field(ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, words: &CreditsWords) {
    let bits = bits(&cx.view.doc.font);
    let choices = [
        Entry::new(INSTALLABLE, words.installable.clone()),
        Entry::new(EDITABLE, words.editable.clone()),
        Entry::new(PRINT, words.print.clone()),
        Entry::new(RESTRICTED, words.restricted.clone()),
    ];
    let now = embedding(bits.as_deref());
    if let Some(choice) = parts::choice(ui, fields, (EMBEDDING, words.embedding.as_str()), &now, &choices) {
        let value = with_embedding(bits.as_deref(), choice);
        let params = json!({ "scope": "font", "name": EMBEDDING, "value": value, "enabled": true, "addMissing": true });
        fields.run(cx, EMBEDDING, "font.customParameters.set", params);
    }
}

#[cfg(test)]
mod tests {
    use super::{EDITABLE, INSTALLABLE, PRINT, RESTRICTED, embedding, is_code, parse_version, with_embedding};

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
}
