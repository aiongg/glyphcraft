//! The page Files: every style with what is wrong with the names of its file, and those names, to type over.

use std::rc::Rc;

use craft::ui::runtime::env::{Env, Label};
use egui::Ui;
use serde_json::json;

use super::fields::{self, Fields};
use super::names::{self, Named, NamesWords};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::panel::{self, Row, RowTurn, Section, Text};
use crate::places::kit::{self, Icon};
use crate::places::tokens::{Look, font, part};

craft::ui::words! {
    /// The words of the page Files.
    pub struct FilesPageWords {
        files: "glyphcraftInfoFiles.files" = "Files";
        off: "glyphcraftInfoFiles.off" = "Not exported";
        names: "glyphcraftInfoFiles.names" = "Names in the file";
        full: "glyphcraftInfoFiles.full" = "Full name";
        postscript: "glyphcraftInfoFiles.postscript" = "PostScript name";
        version: "glyphcraftInfoFiles.version" = "Version text";
        unique: "glyphcraftInfoFiles.unique" = "Unique name";
        menu: "glyphcraftInfoFiles.menu" = "In menus";
        office: "glyphcraftInfoFiles.office" = "In menus with four styles";
    }
}

/// The styles that show without scrolling in the list.
const ROWS: f32 = 10.0;

/// What the page remembers.
#[derive(Default)]
pub struct Files {
    /// The style whose names in the file show.
    open: usize,
}

impl Files {
    pub fn page(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, fields: &mut Fields, names: Option<&[Named]>) {
        let env = Env::of(ui);
        let (words, called) = (env.words::<FilesPageWords>(), env.words::<NamesWords>());
        let t = Tongue::of(ui);
        let doc = Rc::clone(&cx.view.doc);
        let styles = &doc.font.instances;
        self.open = self.open.min(styles.len().saturating_sub(1));
        let named = |index: usize| names.unwrap_or_default().iter().find(|named| named.index == index);
        Section::new("info.files", words.files.as_str()).count(styles.len()).show(ui, cx, |ui, _| {
            if styles.is_empty() {
                panel::empty(ui, called.no_styles.as_str());
            }
            panel::long_list(ui, "info.files", ROWS * part::row(), styles.len(), |ui, index| {
                let Some(style) = styles.get(index) else { return };
                let fault = named(index).filter(|_| style.exports).and_then(|named| names::fault(&t, named, &called));
                let mut row = Row::new(index, &style.name).on(index == self.open).quiet(if style.exports { "" } else { words.off.as_str() });
                if let Some(fault) = &fault {
                    row = row.sign(Icon::Warning, Look::of(ui).warn, fault);
                }
                if let Some(RowTurn::Press(_) | RowTurn::Open) = row.show(ui).1 {
                    self.open = index;
                }
            });
        });
        let index = self.open;
        let Some(style) = styles.get(index) else { return };
        Section::new("info.fileNames", words.names.as_str()).show(ui, cx, |ui, cx| {
            let named = named(index);
            let empty = Named::default();
            let file = named.unwrap_or(&empty);
            let rows: [(&Label, &str, &str); 4] = [
                (&words.full, "postscriptFullNames", file.full.as_str()),
                (&words.postscript, "postscriptFontName", file.postscript.as_str()),
                (&words.version, "versionString", file.version.as_str()),
                (&words.unique, "uniqueID", file.unique.as_str()),
            ];
            for (name, key, computed) in rows {
                // Empty while the style states none: then the name in the file is worked out.
                let own = style.properties.value(key).unwrap_or_default();
                let field = Text::new(name.as_str(), Some(own)).placeholder(computed);
                let at = format!("{key} {index}");
                if let Some(entered) = ui.push_id(index, |ui| fields.text_row(ui, &at, name.as_str(), field)).inner {
                    let entered = entered.trim();
                    if entered.is_empty() {
                        let params = json!({ "scope": "instance", "targets": [index], "keys": [key] });
                        fields.run(cx, &at, "font.info.removeField", params);
                    } else {
                        let params = json!({ "scope": "instance", "targets": [index], "values": { key: entered } });
                        fields.run(cx, &at, "font.info.set", params);
                    }
                }
            }
            told(ui, words.menu.as_str(), &file.menu);
            if file.office != file.menu && !file.whole {
                told(ui, words.office.as_str(), &file.office);
            }
            if let Some(fault) = named.filter(|_| style.exports).and_then(|named| names::fault(&t, named, &called)) {
                fields::lines(ui, &fault, Look::of(ui).bad);
            }
        });
    }
}

/// A row with the family and the style that a menu shows, which one only reads.
fn told(ui: &mut Ui, words: &str, (family, style): &(String, String)) {
    let rect = panel::row(ui, words);
    let shown = format!("{family}, {style}");
    let shown = shown.trim_matches([',', ' ']);
    kit::lay_line(ui, rect.left_center(), shown, font(part::TEXT), Look::of(ui).quiet, rect.width());
}
