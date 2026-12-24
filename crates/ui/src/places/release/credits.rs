//! Credits and rights: who made the font, what others may do with it, its version; and what the font fills in by
//! itself, in gray.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use serde_json::{Value, json};

use super::names::Named;
use super::parts::{self, Field, Stand};
use crate::places::PlaceCx;
use crate::places::kit;
use crate::places::tokens::gap;

craft::ui::words! {
    /// The words of the page Credits and rights.
    pub struct CreditsWords {
        title: "glyphcraftReleaseCredits.title" = "Credits and rights";
        version: "glyphcraftReleaseCredits.version" = "Version";
        version_about: "glyphcraftReleaseCredits.versionAbout" = "Raise it for every release, so that people and programs can tell the files apart.";
        next: "glyphcraftReleaseCredits.next" = "Next version";
        version_wrong: "glyphcraftReleaseCredits.versionWrong" = "A version is a number such as 1.005.";
        designer: "glyphcraftReleaseCredits.designer" = "Designer";
        designer_about: "glyphcraftReleaseCredits.designerAbout" = "Who drew it. Several names are fine.";
        designer_page: "glyphcraftReleaseCredits.designerPage" = "Web page of the designer";
        maker: "glyphcraftReleaseCredits.maker" = "Published by";
        maker_about: "glyphcraftReleaseCredits.makerAbout" = "The foundry or company, if there is one.";
        maker_page: "glyphcraftReleaseCredits.makerPage" = "Web page of the publisher";
        copyright: "glyphcraftReleaseCredits.copyright" = "Copyright";
        copyright_about: "glyphcraftReleaseCredits.copyrightAbout" = "The year and who owns the rights.";
        copyright_like: "glyphcraftReleaseCredits.copyrightLike" = "Copyright 2026 Your Name";
        license: "glyphcraftReleaseCredits.license" = "License";
        license_about: "glyphcraftReleaseCredits.licenseAbout" = "What others may do with the font, in a few sentences.";
        license_page: "glyphcraftReleaseCredits.licensePage" = "Web page of the license";
        license_page_about: "glyphcraftReleaseCredits.licensePageAbout" = "Where the whole license can be read.";
        open_license: "glyphcraftReleaseCredits.openLicense" = "Use the SIL Open Font License";
        trademark: "glyphcraftReleaseCredits.trademark" = "Trademark";
        trademark_about: "glyphcraftReleaseCredits.trademarkAbout" = "Only if the name is registered.";
        description: "glyphcraftReleaseCredits.description" = "About the font";
        description_about: "glyphcraftReleaseCredits.descriptionAbout" = "A few sentences that font shops and font managers show.";
        web: "glyphcraftReleaseCredits.web" = "https://";
        by_itself: "glyphcraftReleaseCredits.byItself" = "Filled in for you";
        full: "glyphcraftReleaseCredits.full" = "Full name";
        inside: "glyphcraftReleaseCredits.inside" = "Name inside the file";
        from_names: "glyphcraftReleaseCredits.fromNames" = "from the family and the style";
        version_text: "glyphcraftReleaseCredits.versionText" = "Version text";
        from_version: "glyphcraftReleaseCredits.fromVersion" = "from the version";
        unique: "glyphcraftReleaseCredits.unique" = "Unique name";
        from_all: "glyphcraftReleaseCredits.fromAll" = "from the version, the maker's code and the name";
        more: "glyphcraftReleaseCredits.more" = "All fields…";
        state_open: "glyphcraftReleaseCredits.stateOpen" = "Missing: {what}";
        state_done: "glyphcraftReleaseCredits.stateDone" = "Version {version}";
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
        (words.state_done.fill(&[("version", version(cx).as_str())]).to_string(), Stand::Done)
    } else {
        (words.state_open.fill(&[("what", missing.join(", ").as_str())]).to_string(), Stand::Open)
    }
}

/// Writes a field, or takes it away once it is empty.
fn set(cx: &mut PlaceCx<'_>, key: &str, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        cx.run("font.info.removeField", json!({ "scope": "font", "keys": [key] }));
    } else {
        let mut values = serde_json::Map::new();
        values.insert(key.to_string(), json!(text));
        cx.run("font.info.set", json!({ "values": values }));
    }
}

pub fn page(ui: &mut Ui, cx: &mut PlaceCx<'_>, names: Option<&[Named]>) {
    let words = Env::of(ui).words::<CreditsWords>();
    parts::page(ui, words.title.as_str(), |ui| {
        version_field(ui, cx, &words);
        let one = |ui: &mut Ui, cx: &mut PlaceCx<'_>, key: &'static str, title: &str, about: &str, placeholder: &str, rows: usize| {
            let now = value(cx, key);
            let shown = Field { key, title, about, text: &now, placeholder };
            // A text with breaks keeps them only in a field over several lines.
            let rows = if now.contains('\n') { rows.max(3) } else { rows };
            let entered = if rows > 1 { parts::long_field(ui, cx.slot, &shown, rows) } else { parts::field(ui, cx.slot, &shown) };
            if let Some(text) = entered {
                set(cx, key, &text);
            }
        };
        let web = words.web.as_str();
        one(ui, cx, "designers", words.designer.as_str(), words.designer_about.as_str(), "", 1);
        one(ui, cx, "designerURL", words.designer_page.as_str(), "", web, 1);
        one(ui, cx, "copyrights", words.copyright.as_str(), words.copyright_about.as_str(), words.copyright_like.as_str(), 1);
        one(ui, cx, "licenses", words.license.as_str(), words.license_about.as_str(), "", 3);
        ui.add_space(gap::S);
        if kit::button(ui, words.open_license.as_str(), false, value(cx, "licenses") != OPEN_LICENSE).clicked() {
            cx.run("font.info.set", json!({ "values": { "licenses": OPEN_LICENSE, "licenseURL": OPEN_LICENSE_PAGE } }));
        }
        one(ui, cx, "licenseURL", words.license_page.as_str(), words.license_page_about.as_str(), web, 1);
        one(ui, cx, "manufacturers", words.maker.as_str(), words.maker_about.as_str(), "", 1);
        one(ui, cx, "manufacturerURL", words.maker_page.as_str(), "", web, 1);
        one(ui, cx, "trademarks", words.trademark.as_str(), words.trademark_about.as_str(), "", 1);
        one(ui, cx, "descriptions", words.description.as_str(), words.description_about.as_str(), "", 3);
        if let Some(first) = names.and_then(|n| n.iter().find(|n| n.error.is_none())) {
            parts::head(ui, words.by_itself.as_str());
            parts::computed(ui, words.full.as_str(), &first.full, words.from_names.as_str());
            parts::computed(ui, words.inside.as_str(), &first.postscript, words.from_names.as_str());
            parts::computed(ui, words.version_text.as_str(), &first.version, words.from_version.as_str());
            parts::computed(ui, words.unique.as_str(), &first.unique, words.from_all.as_str());
        }
        ui.add_space(gap::L);
        if kit::button(ui, words.more.as_str(), false, true).clicked() {
            cx.fire(CommandRef::with_params("font.info", json!({ "tab": "font" })));
        }
    });
}

fn version_field(ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &CreditsWords) {
    let now = version(cx);
    let shown = Field { key: "version", title: words.version.as_str(), about: words.version_about.as_str(), text: &now, placeholder: "1.000" };
    if let Some(text) = parts::field(ui, cx.slot, &shown) {
        match parse_version(&text) {
            Some((major, minor)) => cx.run("font.info.set", json!({ "values": { "versionMajor": major, "versionMinor": minor } })),
            None => cx.say(words.version_wrong.as_str()),
        }
    }
    ui.add_space(gap::S);
    if kit::button(ui, words.next.as_str(), false, cx.view.doc.font.version_minor < 999).clicked() {
        cx.run("font.info.stepVersion", Value::Object(serde_json::Map::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::parse_version;

    #[test]
    fn a_version_reads_as_a_number_with_three_places() {
        let of = ["1.005", "1.5", " v2 ", "0,75", "1.0005", "1.2.3", "", "x", "40000", "1.-5"].map(parse_version);
        assert_eq!(of, [Some((1, 5)), Some((1, 500)), Some((2, 0)), Some((0, 750)), None, None, None, None, None, None]);
    }
}
