//! Export: the font files, as the panel at the right says, and what stops them. Its id is `release`.
//!
//! | Module | Holds |
//! |---|---|
//! | [`files`] | the panel Export, the files that will be written, writing them, what came of it |
//! | [`letters`] | the glyphs of the files that have no drawing |
//! | [`parts`] | words, buttons and bars of the middle |
//! | [`work`] | exports and checks on threads of their own |
//!
//! Names, credits and line spacing stand in Font Info (`info`). What stops the files is the engine's; everything else that
//! the panel Checks of Edit (`edit::checks`) finds in the font and its files is counted beside it.

use std::path::PathBuf;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Key, Response, Ui};
use serde_json::{Value, json};

use super::edit::checks::{Checks, State};
use super::{Parts, Place, PlaceCx, PlaceDef, Press};

pub mod files;
pub mod letters;
pub mod parts;
pub mod work;

craft::ui::words! {
    /// The words of the place.
    pub struct ReleaseWords {
        /// Its name in the bar and over its panel.
        title: "glyphcraftRelease.title" = "Export";
    }
}

/// What the panel says of the findings that stop no file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Others {
    /// They are being looked for.
    Looking,
    /// Nobody looked: a large font, or one that cannot be checked.
    Unknown,
    /// So many of the panel Checks, for the font and for its files.
    Found { font: usize, files: usize },
}

/// The least width of the panel.
const WIDTH: f32 = 360.0;

pub const DEF: PlaceDef = PlaceDef { id: "release", title, key: None, shows: true, make: || Box::new(Release::default()) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<ReleaseWords>().title.as_str().to_string()
}

#[derive(Default)]
pub struct Release {
    /// The font the files are of.
    doc: Option<u64>,
    files: files::Files,
    /// The checks of the font and its files.
    checks: Checks,
    /// What the checks found last, in which font. It stays while they run again, not while nothing makes it anew.
    found: Option<(u64, Others)>,
}

impl Release {
    /// Starts afresh when another font came, and follows the one there is when it is saved.
    fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        let id = cx.view.doc.id;
        if self.doc != Some(id) {
            self.doc = Some(id);
            self.files.enter(cx);
        } else {
            self.files.follow(cx);
        }
    }

    /// What the panel Checks finds beside what stops the files.
    fn others(&mut self, cx: &PlaceCx<'_>) -> Others {
        let id = cx.view.doc.id;
        let state = self.checks.state(cx);
        if matches!(state, State::Known | State::Failed) {
            let files = &self.files;
            let found = self.checks.faults_but(cx, |check, letter| files.stopped_by(check, letter));
            // Files that could not be made, though nothing here says why: nobody knows what is wrong in them.
            let found = found.filter(|_| state == State::Known || files.stopped());
            self.found = found.map(|(font, files)| (id, Others::Found { font, files }));
        }
        let known = self.found.filter(|(of, _)| *of == id && state != State::Waiting).map(|(_, found)| found);
        known.unwrap_or(if state == State::Looking { Others::Looking } else { Others::Unknown })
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
        let others = self.others(cx);
        self.files.right(ui, cx, &title(ui), others);
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.key != Key::Enter || !press.mods.is_none() || press.repeat {
            return false;
        }
        self.files.write(ui, cx);
        true
    }

    /// Files that are being written go on. A press that still waits for the check is forgotten: nothing is written after
    /// somebody has gone elsewhere to change the font.
    fn hidden(&mut self) {
        self.checks.stop();
        self.files.set_due(false);
    }

    /// `folder` is where the files go. With `write` they are written there, as with the button of the panel. A `page` other
    /// than `files` leads to where it stands: Font Info, the panel Checks, the glyph sets in Glyphs.
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        match at.get("page").and_then(Value::as_str) {
            Some(page @ ("names" | "credits" | "lines")) => cx.fire(CommandRef::with_params("font.info", json!({ "page": page }))),
            Some("checks") => files::show_checks(cx),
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
