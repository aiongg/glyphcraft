//! Export: the font files, as the panel at the right says, and what stops them. Its id is `release`.
//!
//! | Module | Holds |
//! |---|---|
//! | [`files`] | the panel Export, the files that will be written, writing them, what came of it |
//! | [`letters`] | the languages the font can write, and the letters a few more need |
//! | [`lines`] | the room of a line, and where letters are cut off |
//! | [`names`] | the family, its styles, what menus show |
//! | [`credits`] | the version, who made it, what others may do with it |
//! | [`parts`] | what the pages are made of |
//! | [`work`] | exports and checks on threads of their own |
//!
//! Font Info shows the names, the credits and the lines ([`Pages`]). The number of errors is that of the panel Checks of
//! Edit (`edit::checks`), with the faults of the files that would be written.

use std::path::PathBuf;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Key, Response, Ui};
use serde_json::{Value, json};

use super::edit::checks::{Checks, State};
use super::kit::Hint;
use super::{Parts, Place, PlaceCx, PlaceDef, Press};
use names::Named;
use parts::{Fields, Stand};
use work::Checked;

pub mod credits;
pub mod files;
pub mod letters;
pub mod lines;
pub mod names;
pub mod parts;
pub mod work;

craft::ui::words! {
    /// The words of the place.
    pub struct ReleaseWords {
        /// Its name in the bar and over its panel.
        title: "glyphcraftRelease.title" = "Export";
        key_export: "glyphcraftRelease.keyExport" = "export the files";
    }
}

/// The least width of the panel.
const WIDTH: f32 = 360.0;

pub const DEF: PlaceDef = PlaceDef { id: "release", title, key: None, shows: true, make: || Box::new(Release::default()) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<ReleaseWords>().title.as_str().to_string()
}

/// Names, Credits and Lines with what they remember of a font: pages of Font Info.
#[derive(Default)]
pub struct Pages {
    pub fields: Fields,
    names: names::Shown,
    named: Checked<(u64, u64), Result<Vec<Named>, String>>,
    lines: lines::Measured,
}

impl Pages {
    /// Has the names every style writes worked out, for [`Pages::named`]. Call it in every pass that shows them.
    pub fn keep(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let now = (cx.view.doc.id, cx.view.doc.revision);
        self.named.keep(cx, ui.ctx(), &now, "release names", names::read);
    }

    /// The names every style writes, as far as they are known.
    pub fn named(&self) -> Option<&[Named]> {
        known(&self.named)
    }

    pub fn names(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        names::page(ui, cx, &mut self.names, &mut self.fields, known(&self.named));
    }

    pub fn credits(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        credits::page(ui, cx, &mut self.fields);
    }

    pub fn lines(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        lines::page(ui, cx, &mut self.lines, &mut self.fields);
    }

    pub fn names_stand(&self, ui: &Ui, cx: &PlaceCx<'_>) -> (String, Stand) {
        names::stand(cx, self.named(), &Env::of(ui).words::<names::NamesWords>())
    }

    pub fn credits_stand(&self, ui: &Ui, cx: &PlaceCx<'_>) -> (String, Stand) {
        credits::stand(cx, &Env::of(ui).words::<credits::CreditsWords>())
    }

    pub fn lines_stand(&self, ui: &Ui, cx: &PlaceCx<'_>) -> (String, Stand) {
        lines::stand(cx, self.lines.last(), &Env::of(ui).words::<lines::LinesWords>())
    }
}

fn known(named: &Checked<(u64, u64), Result<Vec<Named>, String>>) -> Option<&[Named]> {
    named.last().and_then(|names| names.as_ref().ok()).map(Vec::as_slice)
}

#[derive(Default)]
pub struct Release {
    /// The font the files are of.
    doc: Option<u64>,
    files: files::Files,
    /// The checks of the font and its files.
    checks: Checks,
    /// How many faults the checks found last, in which font. It stays while they run again.
    faults: Option<(u64, usize)>,
}

impl Release {
    /// Starts afresh when another font came.
    fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        let id = cx.view.doc.id;
        if self.doc != Some(id) {
            self.doc = Some(id);
            self.files.enter(cx);
        }
    }

    /// How many errors there are: what the checks found, and at least what stops the files.
    fn errors(&mut self, cx: &PlaceCx<'_>) -> usize {
        let id = cx.view.doc.id;
        match self.checks.state(cx) {
            State::Faults(count) => self.faults = Some((id, count)),
            State::Failed => self.faults = None,
            State::Waiting | State::Looking => {}
        }
        let found = self.faults.filter(|(of, _)| *of == id).map_or(0, |(_, count)| count);
        found.max(self.files.stopped_by())
    }
}

impl Place for Release {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { options: false, left: false, right: true, weights: false }
    }

    fn right_panel(&self) -> Option<f32> {
        Some(WIDTH)
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        self.files.poll(ui, cx);
        self.checks.keep(ui.ctx(), cx, true);
        self.files.page(ui, cx);
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let errors = self.errors(cx);
        self.files.right(ui, cx, &title(ui), errors);
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        vec![Hint::new("Enter", Env::of(ui).words::<ReleaseWords>().key_export.as_str())]
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.key != Key::Enter || !press.mods.is_none() || press.repeat {
            return false;
        }
        self.files.write(ui, cx);
        true
    }

    /// Files that are being written go on.
    fn hidden(&mut self) {
        self.checks.stop();
    }

    /// `folder` is where the files go. With `write` they are written there, as with the button of the panel. A `page` other
    /// than `files` leads to where it stands: Font Info, the panel Checks, the glyph sets in Glyphs.
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        match at.get("page").and_then(Value::as_str) {
            Some(page @ ("names" | "credits" | "lines")) => cx.fire(CommandRef::with_params("font.info", json!({ "page": page }))),
            Some("checks") => files::show_errors(cx),
            Some("letters") => cx.go(super::glyphs::DEF.id, json!({})),
            _ => {}
        }
        if let Some(folder) = at.get("folder").and_then(Value::as_str).map(PathBuf::from).filter(|f| f.is_absolute()) {
            self.files.set_folder(folder);
            self.files.set_due(at.get("write").and_then(Value::as_bool) == Some(true));
        }
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, _: &mut PlaceCx<'_>) {
        self.files.answer(tag, out);
    }

    /// The formats are what one makes of the font: another workspace does not change them.
    fn work(&self) -> Vec<(&'static str, Value)> {
        let mut files = self.files.save();
        let part = |(name, key): (&'static str, &str)| Some((name, files.get_mut(key)?.take()));
        [("release.formats", "formats"), ("release.folders", "folders")].into_iter().filter_map(part).collect()
    }

    fn returns(&self) -> bool {
        true
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if let Some(key) = part.strip_prefix("release.") {
            self.files.restore(&json!({ key: value }));
        }
    }
}

#[cfg(test)]
mod tests;
