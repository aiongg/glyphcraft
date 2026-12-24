//! Font Info: what is true of the font and its files, on pages. This module holds the pages and the list of their fields,
//! which Search reads. A field leads to the tab of the Font Info panel that has it.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::Ui;
use glyphcraft_engine::fontinfo::{Scope, catalog, fields};
use serde_json::json;

use super::frame::{self, Places};
use crate::app::GlyphCraftApp;

craft::ui::words! {
    /// The words of Font Info.
    pub struct InfoWords {
        names: "glyphcraftInfo.names" = "Names";
        credits: "glyphcraftInfo.credits" = "Credits";
        lines: "glyphcraftInfo.lines" = "Lines";
        files: "glyphcraftInfo.files" = "Files";
        font: "glyphcraftInfo.font" = "Font";
        notes: "glyphcraftInfo.notes" = "Notes";
        more: "glyphcraftInfo.more" = "More";
    }
}

/// The pages, in the order of the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Names,
    Credits,
    Lines,
    Files,
    Font,
    Notes,
    More,
}

impl Page {
    pub const ALL: [Page; 7] = [Page::Names, Page::Credits, Page::Lines, Page::Files, Page::Font, Page::Notes, Page::More];

    pub fn name(self, ui: &Ui) -> String {
        let words = Env::of(ui).words::<InfoWords>();
        let name = match self {
            Page::Names => &words.names,
            Page::Credits => &words.credits,
            Page::Lines => &words.lines,
            Page::Files => &words.files,
            Page::Font => &words.font,
            Page::Notes => &words.notes,
            Page::More => &words.more,
        };
        name.as_str().to_string()
    }
}

/// A page, and the field on it to go to.
#[derive(Clone, Debug, PartialEq)]
pub struct Where {
    pub page: Page,
    pub scope: Scope,
    /// The field or parameter, as the engine calls it; empty for the page itself.
    pub key: &'static str,
}

/// A field of Font Info, for Search.
pub struct Entry {
    pub name: String,
    pub others: Vec<String>,
    pub about: String,
    pub page: Page,
    pub at: Where,
}

/// The fields with a place of their own on a page: the key, the name, what others call it.
const OWN: &[(Page, &str, &str, &str)] = &[
    (Page::Names, "familyName", "Family name", "font name, typeface name, menu name"),
    (Page::Credits, "versionMajor", "Version", "version number, revision"),
    (Page::Credits, "date", "Date", "creation date, created"),
    (Page::Credits, "designers", "Designer", "author, creator, made by"),
    (Page::Credits, "designerURL", "Web page of the designer", "designer url, website"),
    (Page::Credits, "manufacturers", "Published by", "manufacturer, foundry, vendor, publisher, company"),
    (Page::Credits, "manufacturerURL", "Web page of the publisher", "vendor url, manufacturer url, foundry url"),
    (Page::Credits, "copyrights", "Copyright", "rights, owner"),
    (Page::Credits, "licenses", "License", "licence, eula, ofl, open font license, terms"),
    (Page::Credits, "licenseURL", "Web page of the license", "license url, licence url"),
    (Page::Credits, "trademarks", "Trademark", "registered name"),
    (Page::Credits, "descriptions", "About the font", "description"),
    (Page::Credits, "vendorID", "Maker's code", "vendor id, vendor code, achvendid, foundry code"),
    (Page::Credits, "fsType", "Embedding", "embedding, fstype, embed in pdf, installable, editable, restricted, rights"),
    (Page::Lines, "hheaAscender", "Line spacing", "line height, leading, vertical metrics, ascent, descent, line gap, typo, hhea, clipping, cut off"),
    (Page::Font, "unitsPerEm", "Units", "units per em, upm, em size, scale font, 1000, 2048"),
    (Page::Font, "gridSpacing", "Grid", "grid spacing, rounding, subdivision, decimals, snap"),
    (Page::Font, "keyboardIncrementShift", "Arrow steps", "nudge, keyboard increment, shift arrow, step size"),
    (Page::Font, "useCustomNaming", "Own glyph names", "custom naming, keep glyph names, nice names"),
    (Page::Font, "disableAutomaticAlignment", "Parts placed by hand", "automatic alignment, auto alignment, component alignment"),
    (Page::Font, "fileFormatVersion", "File format", "format version, source version, save for older version"),
    (Page::Notes, "note", "Note", "comment, remarks, todo"),
];

/// Every page and every field, a field of a page by its place there and the others under More.
pub fn entries(ui: &Ui) -> Vec<Entry> {
    let mut out: Vec<Entry> = Page::ALL
        .into_iter()
        .map(|page| Entry { name: page.name(ui), others: Vec::new(), about: String::new(), page, at: Where { page, scope: Scope::Font, key: "" } })
        .collect();
    let about = |key: &str| catalog::lookup(key).map(|spec| spec.summary.to_string()).unwrap_or_default();
    out.extend(OWN.iter().map(|(page, key, name, others)| Entry {
        name: (*name).to_string(),
        others: others.split(", ").map(str::to_string).chain([(*key).to_string()]).collect(),
        about: about(key),
        page: *page,
        at: Where { page: *page, scope: Scope::Font, key },
    }));
    let own = |key: &str| OWN.iter().any(|(_, own, ..)| *own == key);
    let mut listed: Vec<&str> = Vec::new();
    for scope in [Scope::Font, Scope::Instance] {
        for field in fields::fields(scope).iter().filter(|f| !f.built_in && !own(f.key)) {
            if listed.contains(&field.key) {
                continue;
            }
            listed.push(field.key);
            out.push(Entry {
                name: field.label.to_string(),
                others: vec![field.key.to_string()],
                about: about(field.key),
                page: Page::More,
                at: Where { page: Page::More, scope, key: field.key },
            });
        }
    }
    for spec in catalog::all().iter().filter(|spec| !own(spec.name) && !listed.contains(&spec.name)) {
        // Where it is set most: for the font where it may be, else for a style, else for a weight.
        let scope = [Scope::Font, Scope::Instance, Scope::Master].into_iter().find(|s| spec.scopes.allows(*s)).unwrap_or(Scope::Font);
        out.push(Entry {
            name: spec.name.to_string(),
            others: spec.aliases.iter().map(|alias| (*alias).to_string()).collect(),
            about: spec.summary.to_string(),
            page: Page::More,
            at: Where { page: Page::More, scope, key: spec.name },
        });
    }
    out
}

/// Goes to a field.
pub fn open(places: &mut Places, app: &mut GlyphCraftApp, at: &Where) {
    let tab = match (at.page, at.scope) {
        (Page::Font, _) if at.key != "unitsPerEm" => "other",
        (Page::Notes, _) => "notes",
        (Page::Files, _) | (Page::More, Scope::Instance) => "exports",
        (Page::More, Scope::Master) => "masters",
        _ => "font",
    };
    frame::fire(places, app, CommandRef::with_params("font.info", json!({ "tab": tab })));
}

#[cfg(test)]
mod tests {
    use glyphcraft_engine::fontinfo::catalog;

    use super::OWN;

    #[test]
    fn a_field_stands_on_one_page_and_parameters_keep_their_names() {
        for (at, (_, key, ..)) in OWN.iter().enumerate() {
            assert!(OWN.iter().skip(at + 1).all(|(_, other, ..)| other != key), "{key}");
        }
        assert!(catalog::lookup("fsType").is_some_and(|spec| !spec.summary.is_empty()));
    }
}
