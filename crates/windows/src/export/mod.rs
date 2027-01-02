//! 22.2.1 Export: which files are made, where, and what is still wrong; afterwards what was written.

mod after;
mod all;
mod carry;
mod choices;
mod fit;
mod fonts;
mod listed;
mod others;
mod place;
mod problems;
mod split;
mod styles;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::sections::{DialogRole, FooterBar, FooterButton};
use egui::{FontId, Sense, Ui, vec2};
use glyphcraft_kit::aside::{InPart, LOOK, Watch};
use glyphcraft_kit::controls::{or_return, words};
use glyphcraft_kit::dialog::{Button, Dialog, Given, QUESTION, Role};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Cx, Label, Look, Part, Value, count, fill, gap, json, own, plain, size, t};
use glyphcraft_widgets::blocks::{from_to, ring_part, turning};
use glyphcraft_widgets::page_tabs::page_tabs;
use glyphcraft_widgets::{Asked, Beside, ChangedGlyphs};

use crate::opened::Opened;
use after::Left;
pub(crate) use all::all;
use carry::{Done, Fonts, Job, What, carry_out};
use choices::Choices;
use fit::Fit;
use fonts::Count;
use listed::Listed;
use place::There;
use problems::Checked;
use split::Files;
use styles::{Style, Variable, Words};

pub(crate) const ID: &str = "22.2.1";
const PAGES: [&str; 3] = ["Fonts", "Images", "Metrics"];
const FONTS: usize = 0;
const STOPPED: &str = "Export stopped. Nothing was written.";
const IMAGES: usize = 1;

/// What an export came to.
#[derive(Default)]
struct Outcome {
    /// What the last export wrote, or why it wrote nothing; shown instead of the choices.
    after: Option<Result<Done, String>>,
    /// What the foot says of the last export, which was stopped.
    stopped: Option<&'static str>,
    /// The folder chosen in the file window.
    folder: Option<String>,
    /// A test install that waits because the family is installed already.
    install: Option<Install>,
}

struct Install {
    job: Job,
    /// The fonts of the family installed from elsewhere, and the version of the first.
    elsewhere: Vec<String>,
    version: Option<String>,
}

#[derive(Default)]
pub struct Export {
    /// The font the fields were filled for.
    of: Option<u64>,
    filled: bool,
    page: usize,
    choices: Choices,
    /// The glyphs left out of this export.
    without: BTreeSet<String>,
    /// The fonts are installed for testing instead of written into the folder.
    install: bool,
    /// Whether the rarer options of each part are open.
    more: [bool; 2],
    kept: Asked,
    settings: Asked,
    installs: Rc<Asked>,
    changed: ChangedGlyphs,
    checked: Beside<Value>,
    /// The pictures the page Images would write.
    drawn: Beside<Value>,
    /// The files of a font that is split.
    files: Files,
    words: Words,
    there: There,
    fit: Fit,
    outcome: Rc<RefCell<Outcome>>,
    /// The export under way.
    running: RefCell<Option<InPart>>,
    /// The list a problem led to; shown instead of everything else.
    listed: RefCell<Option<Listed>>,
    opened: Opened,
}

fn set(params: &mut Value, key: &str, value: Value) {
    if let Some(map) = params.as_object_mut() {
        map.insert(key.to_owned(), value);
    }
}

/// A version of a font as it is written: `1.004`.
fn version(major: u16, minor: u16) -> String {
    format!("{major}.{minor:03}")
}

/// The version of the installed font at `path`; `None` when it can't be read.
fn version_of(session: &Session, path: &str) -> Option<String> {
    let mut copy = Session::from(session.without_documents());
    copy.execute("file.open", &json!({ "path": path })).ok()?;
    let font = &copy.documents().first()?.font;
    Some(version(font.version_major, font.version_minor))
}

impl Export {
    /// Takes what was chosen for this font last.
    fn fill(&mut self, ui: &Ui, cx: &Cx<'_>) {
        if self.filled {
            return;
        }
        let Some(kept) = self.kept.get(ui, cx, "file.exportSettings", &json!({})) else { return };
        self.filled = true;
        self.choices = Choices::read(&kept, cx.font());
        if let Some(font) = cx.font() {
            self.without = self.choices.still_without(font);
        }
        if self.choices.folder.is_empty() {
            let own = cx.doc().and_then(|doc| doc.path.as_deref()).and_then(|path| path.parent());
            self.choices.folder = own.map(|folder| folder.display().to_string()).unwrap_or_default();
        }
    }

    /// The variable fonts an export writes: none when the font has only one master, or when all are switched off in Font Info.
    fn variable(&self, ui: &Ui, cx: &Cx<'_>) -> Vec<Variable> {
        if cx.font().is_none_or(|font| font.masters.len() < 2) {
            return Vec::new();
        }
        let Some(answer) = self.settings.get(ui, cx, "font.instance.variableFontSettings", &json!({})) else { return Vec::new() };
        styles::variables(&answer)
    }

    /// The parameters of `file.exportFonts` as the page Fonts has them; `None` while nothing is ticked.
    fn fonts(&self, styles: &[Style], variable: &[Variable]) -> Option<Value> {
        let (fixed, variable) = (self.static_runs(styles, variable), self.variable_run(variable));
        if fixed.is_empty() && variable.is_none() {
            return None;
        }
        // The folder decides nothing about the fonts; whether it is there is looked up apart from this.
        let mut params = if self.install { json!({ "testInstall": true }) } else { json!({}) };
        if !fixed.is_empty() {
            set(&mut params, "static", json!(fixed));
        }
        if let Some(variable) = variable {
            set(&mut params, "variable", variable);
        }
        Some(params)
    }

    /// The fonts to be written and what is made besides; `None` while nothing is ticked.
    fn written_fonts(&self, font: &Font, styles: &[Style], variable: &[Variable]) -> Option<Fonts> {
        self.fonts(styles, variable)?;
        let fixed = self.static_runs(styles, variable);
        Some(Fonts {
            variable: self.variable_run(variable),
            collection: self.collects(styles, variable),
            together: self.packs_split(styles, variable),
            web: [self.choices.web_page, self.choices.variable_web_page],
            name_list: self.choices.name_list && !fixed.is_empty(),
            family: font.family_name.clone(),
            names: font.instances.iter().map(|one| format!("{} {}", font.family_name, one.name)).collect(),
            fixed,
        })
    }

    /// What the button starts; `None` while something is missing.
    fn job(&self, cx: &Cx<'_>, styles: &[Style], variable: &[Variable]) -> Option<Job> {
        let folder = self.choices.folder.clone();
        let into_folder = |mut params: Value, key: &str| {
            set(&mut params, key, json!(folder));
            params
        };
        let what = match self.page {
            FONTS if self.install => What::Install(self.fonts(styles, variable)?),
            FONTS => What::Fonts(self.written_fonts(cx.font()?, styles, variable)?),
            IMAGES => What::Files("glyph.exportArtwork", into_folder(self.pictures(cx)?, "directory")),
            _ => What::Files("file.exportMetrics", into_folder(self.metrics(cx), "destination")),
        };
        let mut choices = self.choices.clone();
        if let Some(font) = cx.font().filter(|_| self.page == FONTS) {
            choices.without = self.without.iter().map(|name| (name.clone(), choices::stamp(font, name, &self.choices))).collect();
        }
        Some(Job { what, folder, choices, empty: Vec::new(), made: 0 })
    }

    /// Carries the export out beside the window. One that ends while this window is closed is told of in that of the font.
    fn start(&self, cx: &Cx<'_>, job: Job) {
        let (outcome, installs) = (Rc::clone(&self.outcome), Rc::clone(&self.installs));
        let install = matches!(job.what, What::Install(_));
        let without = if self.page == FONTS { self.without.clone() } else { BTreeSet::new() };
        // The files of the folder are others after this.
        self.drawn.forget();
        let watch = Watch::new(if install { "Installing" } else { "Exporting" }, job.made);
        *self.running.borrow_mut() = Some(InPart::new(&watch));
        outcome.borrow_mut().stopped = None;
        let own = Arc::clone(&watch);
        cx.aside(
            &watch,
            move |session| carry_out(session, job).map(|done| done.without(&without)),
            move |cx, result| {
                installs.forget();
                let here = own.is_in_part();
                match result {
                    Err(EngineError::Cancelled) => {
                        let words = if install { "Installation stopped. Nothing was installed." } else { STOPPED };
                        if here { outcome.borrow_mut().stopped = Some(words) } else { cx.say(words) }
                    }
                    // Installed fonts are counted in the row Test Install.
                    Ok(_) if here && install => {}
                    result if here => outcome.borrow_mut().after = Some(result.map_err(|e| plain(&e))),
                    Ok(done) => after::tell(cx, &done, install),
                    Err(e) => cx.say(plain(&e)),
                }
            },
        );
    }

    /// Installs, or first reads the version of the font that is installed from elsewhere.
    fn begin(&self, cx: &Cx<'_>, mut job: Job, checked: &Checked) {
        job.empty.clone_from(&checked.empty);
        if !matches!(job.what, What::Install(_)) || checked.elsewhere.is_empty() {
            return self.start(cx, job);
        }
        let (outcome, elsewhere) = (Rc::clone(&self.outcome), checked.elsewhere.clone());
        cx.look(move |session, _, _| {
            let version = elsewhere.first().and_then(|path| version_of(session, path));
            outcome.borrow_mut().install = Some(Install { job, elsewhere, version });
            None
        });
    }

    /// Asks when another font of the family is installed: that one stays as it is.
    fn installed_elsewhere(&self, ui: &mut Ui, cx: &Cx<'_>) {
        let mut answer = None;
        if let Some(Install { elsewhere, version: installed, .. }) = &self.outcome.borrow().install
            && let Some((first, font)) = elsewhere.first().zip(cx.font())
        {
            let buttons = vec![Button::new("Install Anyway", Role::Aside), Button::action("Cancel")];
            let title = fill!("{family} is already installed", family = font.family_name);
            let from = installed.clone().unwrap_or_else(|| "?".to_owned());
            let to = fill!("{number} Test", number = version(font.version_major, font.version_minor));
            let more = elsewhere.len().saturating_sub(1);
            let told = if more > 0 { format!("{first} +{more}") } else { first.clone() };
            let asked = Dialog::question("testInstalled", title, QUESTION, buttons);
            answer = match cx.dialog(ui, &asked, |ui| from_to(ui, own(&from), &to, own(&told))) {
                Given::Button(at) => Some(at == 0),
                Given::Closed => Some(false),
                Given::Nothing => None,
            };
        }
        let Some(install) = answer else { return };
        let waiting = self.outcome.borrow_mut().install.take();
        if let Some(waiting) = waiting.filter(|_| install) {
            self.start(cx, waiting.job);
        }
    }

    fn page(&mut self, ui: &mut Ui, cx: &Cx<'_>, styles: &[Style], variable: &[Variable]) {
        if let Some(page) = page_tabs(ui, &PAGES, self.page) {
            self.page = page;
        }
        ui.add_space(gap::l());
        let mut checked = Checked::default();
        let count;
        match self.page {
            FONTS => {
                let split = self.ask_split(ui, cx);
                checked = self.check(ui, cx, self.fonts(styles, variable).filter(|_| self.filled).as_ref());
                count = self.count(&checked, styles, variable);
                self.fonts_page(ui, cx, &checked, styles, variable);
                if let Some((files, fresh)) = split {
                    let can_pack = self.can_pack_split(styles, variable);
                    self.split_part(ui, &files, fresh, can_pack);
                }
                self.problems(ui, cx, &checked);
                ui.add_space(gap::l());
                self.place(ui, cx, true);
            }
            IMAGES => {
                let counted = self.pictures(cx).and_then(|params| self.picture_count(ui, cx, &params));
                count = counted.map(|(files, _)| Count { files, made: files });
                self.images_page(ui, cx, counted);
            }
            _ => {
                count = Some(Count { files: 1, made: 1 });
                self.metrics_page(ui, cx);
            }
        }
        ui.add_space(gap::l() + gap::xs());
        let install = self.page == FONTS && self.install;
        let folder = self.choices.folder.clone();
        let there = install || (!folder.is_empty() && self.there.is(ui, &folder));
        let (count, made) = (count.map(|count| count.files), count.map_or(0, |count| count.made));
        let running = self.running.borrow().as_ref().is_some_and(|running| !running.has_ended());
        // Whether the family is installed from elsewhere is asked before, so an installation waits for the whole answer.
        let known = self.page != FONTS || (checked.known && !(install && checked.checking));
        let job = self.job(cx, styles, variable).filter(|_| !running && there && known && !checked.stops && count.is_some_and(|count| count > 0));
        let label = match count.filter(|count| *count > 0) {
            Some(count) if install => count!(count, "Install {n} Font", "Install {n} Fonts"),
            Some(count) => count!(count, "Export {n} File", "Export {n} Files"),
            None if install => Label::from("Install"),
            None => Label::from("Export"),
        };
        let stops = !running || self.running.borrow().as_ref().is_some_and(|running| running.stops());
        let buttons = [
            FooterButton::new(t("Cancel"), DialogRole::Cancel).enabled(stops),
            FooterButton::new(label.shown().to_owned(), DialogRole::Accept).enabled(job.is_some()),
        ];
        let fonts = self.page == FONTS;
        let picked = fit::foot(ui, |ui| {
            let footer = FooterBar::buttons(buttons.clone()).show_footer_leading(ui, |ui, _| {
                let stopped = self.outcome.borrow().stopped;
                if running {
                    self.exporting(ui);
                } else if let Some(words) = stopped {
                    say(ui, words);
                } else if fonts {
                    self.sign(ui, cx, &checked);
                }
            });
            footer.0.picked
        });
        match or_return(ui, picked, job.is_some().then_some(1)) {
            Some(0) if running => {
                if let Some(running) = self.running.borrow().as_ref() {
                    running.stop();
                }
            }
            Some(0) => cx.close(ID),
            Some(_) => {
                if let Some(job) = job.map(|job| Job { made, ..job }) {
                    self.begin(cx, job, &checked);
                }
            }
            None => {}
        }
        self.installed_elsewhere(ui, cx);
    }

    /// At the start of the row of the buttons: how far the export is, after a second.
    fn exporting(&self, ui: &mut Ui) {
        let running = self.running.borrow();
        let Some(running) = running.as_ref() else { return };
        match running.due() {
            Ok(()) => {
                under_way(ui, own(running.words()), running.share());
                ui.ctx().request_repaint_after(LOOK);
            }
            Err(left) => ui.ctx().request_repaint_after(left),
        }
    }
}

/// A ring, which turns while nobody knows how far the work is, and its words.
fn under_way<'l>(ui: &mut Ui, words: impl Into<Label<'l>>, share: Option<f32>) {
    let (place, _) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    match share {
        Some(share) => ring_part(ui, place.center(), 0.0, share),
        None => turning(ui, place.center()),
    }
    ui.add_space(gap::xs());
    say(ui, words);
}

fn say<'l>(ui: &mut Ui, text: impl Into<Label<'l>>) {
    let text = text.into();
    let ink = Look::of(ui).text;
    let wide = ui.painter().layout_no_wrap(text.shown().to_owned(), FontId::proportional(size::WORDS), ink).size().x.ceil() + 1.0;
    let (row, response) = ui.allocate_exact_size(vec2(wide.min(ui.available_width()), size::control()), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text.shown()));
    words(ui, row, &text, ink);
}

impl Part for Export {
    fn closed(&mut self, _cx: &Cx<'_>) {
        if let Some(running) = self.running.borrow().as_ref() {
            running.show(false);
        }
        *self.outcome.borrow_mut() = Outcome::default();
        *self.listed.borrow_mut() = None;
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Export { of: Some(doc.id), page: self.page, fit: self.fit, ..Export::default() };
        }
        if let Some(running) = self.running.borrow().as_ref() {
            running.show(true);
        }
        self.fill(ui, cx);
        if let Some(folder) = self.outcome.borrow_mut().folder.take() {
            self.choices.folder = folder;
        }
        let (styles, variable) = (styles::styles(&doc.font), self.variable(ui, cx));
        self.words.ask(ui, cx, &styles, &variable);
        let mut fit = self.fit;
        fit.show(ui, |ui| {
            // Fields of two fonts are never the same field.
            ui.push_id(doc.id, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let listed = self.listed.borrow_mut().take();
                if let Some(listed) = listed {
                    if self.list(ui, cx, &listed) {
                        *self.listed.borrow_mut() = Some(listed);
                    }
                    return;
                }
                let after = self.outcome.borrow_mut().after.take();
                let Some(after) = after else { return self.page(ui, cx, &styles, &variable) };
                let left = match &after {
                    Ok(done) => self.after(ui, cx, done),
                    Err(why) => self.failed(ui, cx, why),
                };
                if matches!(left, Left::Stays) {
                    self.outcome.borrow_mut().after = Some(after);
                }
            });
        });
        self.fit = fit;
    }
}
