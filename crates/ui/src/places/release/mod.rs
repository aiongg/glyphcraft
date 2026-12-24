//! Release: finishing the font and getting files that install and work.
//!
//! At the left the parts of a release, each with a mark for how it stands; the middle shows the one that is chosen.
//!
//! | Module | Holds |
//! |---|---|
//! | [`files`] | what will be written, what stops it, writing it, what came of it |
//! | [`letters`] | the languages the font can write, and the letters a few more need |
//! | [`lines`] | the room of a line, and where letters are cut off |
//! | [`names`] | the family, its styles, what menus show |
//! | [`credits`] | the version, who made it, what others may do with it |
//! | [`parts`] | what the pages are made of |
//! | [`work`] | exports and checks on threads of their own |
//!
//! Checks shows the list of the panel Checks of Edit ([`checks`]), with the faults of the files that would be written.

use std::path::PathBuf;

use craft::ui::runtime::env::Env;
use egui::{Key, Layout, Response, Ui};
use serde_json::{Value, json};

use super::edit::checks::{self, Checks, State};
use super::kit::{self, Hint};
use super::tokens::gap;
use super::{Parts, Place, PlaceCx, PlaceDef, Press, inset};
use names::Named;
use parts::{FIELD, Fields, Stand};
use work::Checked;

pub mod credits;
pub mod files;
pub mod letters;
pub mod lines;
pub mod names;
pub mod parts;
pub mod work;

craft::ui::words! {
    /// The words of Release.
    pub struct ReleaseWords {
        /// The place's name in the bar.
        title: "glyphcraftRelease.title" = "Release";
        checks: "glyphcraftRelease.checks" = "Checks";
        /// How the checks stand; a number follows.
        faults: "glyphcraftRelease.faults" = "Faults:";
        no_faults: "glyphcraftRelease.noFaults" = "No faults";
        looking: "glyphcraftRelease.looking" = "Checking…";
        /// A large font is checked when one asks.
        not_yet: "glyphcraftRelease.notYet" = "Not checked yet";
        not_checked: "glyphcraftRelease.notChecked" = "Could not be checked";
        key_part: "glyphcraftRelease.keyPart" = "go through the parts";
        key_write: "glyphcraftRelease.keyWrite" = "write the files";
        compare: "glyphcraftRelease.compare" = "What changed…";
    }
}

pub const DEF: PlaceDef = PlaceDef { id: "release", title, key: None, group: None, shows: true, make: || Box::new(Release::default()) };

fn title(ui: &Ui) -> String {
    Env::of(ui).words::<ReleaseWords>().title.as_str().to_string()
}

/// The parts of a release, in the order one does them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Letters,
    Checks,
    Lines,
    Names,
    Credits,
    Files,
}

impl Page {
    const ALL: [Page; 6] = [Page::Letters, Page::Checks, Page::Lines, Page::Names, Page::Credits, Page::Files];

    /// Its name on the control channel.
    fn id(self) -> &'static str {
        match self {
            Page::Letters => "letters",
            Page::Checks => "checks",
            Page::Lines => "lines",
            Page::Names => "names",
            Page::Credits => "credits",
            Page::Files => "files",
        }
    }

    fn of(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.id() == id)
    }

    /// Its name in the list.
    fn name(self, ui: &Ui) -> String {
        let env = Env::of(ui);
        let name = match self {
            Page::Letters => env.words::<letters::LettersWords>().title.clone(),
            Page::Checks => env.words::<ReleaseWords>().checks.clone(),
            Page::Lines => env.words::<lines::LinesWords>().title.clone(),
            Page::Names => env.words::<names::NamesWords>().title.clone(),
            Page::Credits => env.words::<credits::CreditsWords>().title.clone(),
            Page::Files => env.words::<files::FilesWords>().title.clone(),
        };
        name.as_str().to_string()
    }

    /// The part `by` further down the list.
    fn next(self, by: isize) -> Page {
        let at = Page::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Page::ALL.get(at.saturating_add_signed(by)).copied().unwrap_or(self)
    }
}

/// The parts by what `places.go` calls them, and their names: for Search.
pub fn pages(ui: &Ui) -> Vec<(&'static str, String)> {
    Page::ALL.into_iter().map(|page| (page.id(), page.name(ui))).collect()
}

/// Names, Credits and Lines with what they remember of a font. Release and Font Info show the same pages.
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
    page: Page,
    /// The font the pages were last about.
    doc: Option<u64>,
    files: files::Files,
    letters: letters::Letters,
    pages: Pages,
    /// The list of the panel Checks of Edit, with the faults of the files.
    checks: Checks,
}

impl Release {
    /// Starts afresh, on the first page, when another font came.
    fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        let id = cx.view.doc.id;
        if self.doc != Some(id) {
            self.doc = Some(id);
            self.page = Page::default();
            self.pages = Pages::default();
            self.letters = letters::Letters::default();
            self.files.enter(cx);
        }
    }

    /// The name of a page, how it stands, and that in words.
    fn stand(&self, ui: &Ui, cx: &PlaceCx<'_>, page: Page) -> (String, String, Stand) {
        let env = Env::of(ui);
        let (name, (state, stand)) = match page {
            Page::Letters => {
                let words = env.words::<letters::LettersWords>();
                (words.title.as_str().to_string(), self.letters.stand(&words))
            }
            Page::Lines => {
                let words = env.words::<lines::LinesWords>();
                (words.title.as_str().to_string(), self.pages.lines_stand(ui, cx))
            }
            Page::Checks => {
                let words = env.words::<ReleaseWords>();
                let stand = match self.checks.state(cx) {
                    State::Faults(0) => (words.no_faults.as_str().to_string(), Stand::Done),
                    State::Faults(count) => (format!("{} {count}", words.faults.as_str()), Stand::Open),
                    State::Failed => (words.not_checked.as_str().to_string(), Stand::Open),
                    State::Waiting => (words.not_yet.as_str().to_string(), Stand::Unknown),
                    State::Looking => (words.looking.as_str().to_string(), Stand::Unknown),
                };
                (words.checks.as_str().to_string(), stand)
            }
            Page::Names => {
                let words = env.words::<names::NamesWords>();
                (words.title.as_str().to_string(), self.pages.names_stand(ui, cx))
            }
            Page::Credits => {
                let words = env.words::<credits::CreditsWords>();
                (words.title.as_str().to_string(), self.pages.credits_stand(ui, cx))
            }
            Page::Files => {
                let words = env.words::<files::FilesWords>();
                (words.title.as_str().to_string(), self.files.stand(cx, &words))
            }
        };
        (name, state, stand)
    }
}

impl Place for Release {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { options: false, left: true, right: self.page == Page::Files, weights: false }
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        ui.add_space(gap::S);
        inset(ui, gap::S, |ui| {
            for page in Page::ALL {
                let (name, state, stand) = self.stand(ui, cx, page);
                if parts::part_row(ui, &name, &state, stand, self.page == page).clicked() {
                    self.page = page;
                    self.checks.close_report();
                }
            }
            ui.add_space(gap::M);
            let words = Env::of(ui).words::<ReleaseWords>();
            if kit::row(ui, Some(kit::Icon::Beside), words.compare.as_str(), "", false).clicked() {
                cx.go(super::compare::DEF.id, json!({}));
            }
        });
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        if self.page != Page::Files {
            self.files.set_due(false);
        }
        self.files.poll(ui, cx);
        self.pages.keep(ui, cx);
        if self.page != Page::Checks {
            self.checks.keep(ui.ctx(), cx, true);
        }
        match self.page {
            Page::Letters => self.letters.page(ui, cx),
            Page::Lines => self.pages.lines(ui, cx),
            Page::Checks if self.checks.reports() => {
                kit::part(ui, ui.max_rect(), "release.report", Layout::top_down(egui::Align::Min), |ui| self.checks.report(ui, cx));
            }
            Page::Checks => {
                let room = ui.max_rect();
                let wide = room.width().min(parts::WIDTH);
                let room = egui::Rect::from_min_size(room.min, egui::vec2(wide, room.height()));
                kit::part(ui, room, "release.checks", Layout::top_down(egui::Align::Min), |ui| self.checks.show(ui, cx, true));
            }
            Page::Names => self.pages.names(ui, cx),
            Page::Credits => self.pages.credits(ui, cx),
            Page::Files => self.files.page(ui, cx),
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.files.right(ui, cx);
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<ReleaseWords>();
        let mut keys = vec![Hint::new("↑ ↓", words.key_part.as_str())];
        if self.page == Page::Files {
            keys.push(Hint::new("Enter", words.key_write.as_str()));
        }
        keys
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if !press.mods.is_none() {
            return false;
        }
        match press.key {
            Key::ArrowDown => self.page = self.page.next(1),
            Key::ArrowUp => self.page = self.page.next(-1),
            Key::Enter if self.page == Page::Files && !press.repeat => self.files.write(ui, cx),
            _ => return false,
        }
        true
    }

    /// Files that are being written go on.
    fn hidden(&mut self) {
        self.checks.stop();
    }

    /// `page` is one of the parts of a release, `folder` where the files go. With `write` they are written there, as with
    /// the button of the page.
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        if let Some(page) = at.get("page").and_then(Value::as_str).and_then(Page::of) {
            self.page = page;
        }
        if let Some(folder) = at.get("folder").and_then(Value::as_str).map(PathBuf::from).filter(|f| f.is_absolute()) {
            self.files.set_folder(folder);
            self.files.set_due(at.get("write").and_then(Value::as_bool) == Some(true));
        }
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if tag == checks::FIXED {
            self.checks.answer(out, cx);
            return;
        }
        if tag == FIELD {
            self.pages.fields.answer(out);
            return;
        }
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
