//! 22.2.1 Export: which files are made, where, and what is still wrong; afterwards what was written.

mod after;
mod carry;
mod choices;
mod fit;
mod fonts;
mod listed;
mod others;
mod place;
mod problems;
mod styles;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use craft::ui::sections::{DialogRole, FooterBar, FooterButton};
use egui::Ui;
use glyphcraft_kit::controls::or_return;
use glyphcraft_kit::dialog::{Button, Dialog, Given, QUESTION, Role};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Cx, Part, Value, gap, json};
use glyphcraft_widgets::blocks::from_to;
use glyphcraft_widgets::page_tabs::page_tabs;
use glyphcraft_widgets::{Asked, Beside, ChangedGlyphs};

use crate::opened::Opened;
use after::Left;
use carry::{Done, Fonts, Job, What, carry_out};
use choices::Choices;
use fit::Fit;
use listed::Listed;
use place::There;
use problems::Checked;
use styles::{Style, Variable, Words, key_of_variable};

pub(crate) const ID: &str = "22.2.1";
const PAGES: [&str; 3] = ["Fonts", "Images", "Metrics"];
const FONTS: usize = 0;
const IMAGES: usize = 1;

/// What an export came to.
#[derive(Default)]
struct Outcome {
    /// What the last export wrote, or why it wrote nothing; shown instead of the choices.
    after: Option<Result<Done, String>>,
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
    words: Words,
    there: There,
    fit: Fit,
    outcome: Rc<RefCell<Outcome>>,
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
            let same = |(name, mark): &(&String, &String)| choices::stamp(font, name, &self.choices) == **mark;
            self.without = self.choices.without.iter().filter(same).map(|(name, _)| name.clone()).collect();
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
        let all = answer.get("settings").and_then(Value::as_array);
        let word = |one: &Value, key: &str| one.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
        let named = |one: &Value| if one.get("instance").is_some_and(Value::is_number) { word(one, "name") } else { String::new() };
        all.into_iter()
            .flatten()
            .filter(|one| one.get("active").and_then(Value::as_bool) != Some(false))
            .map(|one| {
                let stem = word(one, "stem");
                Variable { key: key_of_variable(&stem), name: named(one), stem }
            })
            .collect()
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

    /// What the button starts; `None` while something is missing.
    fn job(&self, cx: &Cx<'_>, styles: &[Style], variable: &[Variable]) -> Option<Job> {
        let folder = self.choices.folder.clone();
        let into_folder = |mut params: Value, key: &str| {
            set(&mut params, key, json!(folder));
            params
        };
        let what = match self.page {
            FONTS if self.install => What::Install(self.fonts(styles, variable)?),
            FONTS => {
                self.fonts(styles, variable)?;
                let fixed = self.static_runs(styles, variable);
                let font = cx.font()?;
                let name = |one: &glyphcraft_kit::engine::model::Instance| format!("{} {}", font.family_name, one.name);
                What::Fonts(Fonts {
                    variable: self.variable_run(variable),
                    collection: self.collects(styles, variable),
                    web: [self.choices.web_page, self.choices.variable_web_page],
                    name_list: self.choices.name_list && !fixed.is_empty(),
                    family: font.family_name.clone(),
                    names: font.instances.iter().map(name).collect(),
                    fixed,
                })
            }
            IMAGES => What::Files("glyph.exportArtwork", into_folder(self.pictures(cx)?, "directory")),
            _ => What::Files("file.exportMetrics", into_folder(self.metrics(cx), "destination")),
        };
        let mut choices = self.choices.clone();
        if let Some(font) = cx.font().filter(|_| self.page == FONTS) {
            choices.without = self.without.iter().map(|name| (name.clone(), choices::stamp(font, name, &self.choices))).collect();
        }
        Some(Job { what, folder, choices, empty: Vec::new() })
    }

    /// Carries the export out once the window is drawn.
    fn start(&self, cx: &Cx<'_>, job: Job) {
        let (outcome, installs) = (Rc::clone(&self.outcome), Rc::clone(&self.installs));
        let install = matches!(job.what, What::Install(_));
        let without = if self.page == FONTS { self.without.clone() } else { BTreeSet::new() };
        // The files of the folder are others after this.
        self.drawn.forget();
        cx.work_then(
            move |session, _, _| carry_out(session, job).map(|done| done.without(&without)),
            move |_, result| {
                installs.forget();
                // Installed fonts are counted in the row Test Install.
                if !install || result.is_err() {
                    outcome.borrow_mut().after = Some(result);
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
        cx.work(move |session, _, _| {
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
            let title = format!("{} is already installed", font.family_name);
            let from = installed.clone().unwrap_or_else(|| "?".to_owned());
            let to = format!("{} Test", version(font.version_major, font.version_minor));
            let more = elsewhere.len().saturating_sub(1);
            let told = if more > 0 { format!("{first} +{more}") } else { first.clone() };
            answer = match cx.dialog(ui, &Dialog::question("testInstalled", title, QUESTION, buttons), |ui| from_to(ui, &from, &to, &told)) {
                Given::Button(at) => Some(at == 0),
                Given::Closed => Some(false),
                Given::Nothing => None,
            };
        }
        let Some(install) = answer else { return };
        if let Some(waiting) = self.outcome.borrow_mut().install.take().filter(|_| install) {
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
                checked = self.check(ui, cx, self.fonts(styles, variable).filter(|_| self.filled).as_ref());
                count = self.count(&checked, styles, variable);
                self.fonts_page(ui, cx, &checked, styles, variable);
                self.problems(ui, cx, &checked);
                ui.add_space(gap::l());
                self.place(ui, cx, true);
            }
            IMAGES => {
                let counted = self.pictures(cx).and_then(|params| self.picture_count(ui, cx, &params));
                count = counted.map(|counted| counted.0);
                self.images_page(ui, cx, counted);
            }
            _ => {
                count = Some(1);
                self.metrics_page(ui, cx);
            }
        }
        ui.add_space(gap::l() + gap::xs());
        let install = self.page == FONTS && self.install;
        let folder = self.choices.folder.clone();
        let there = install || (!folder.is_empty() && self.there.is(ui, &folder));
        let job = self
            .job(cx, styles, variable)
            .filter(|_| there && (self.page != FONTS || checked.known) && !checked.stops && count.is_some_and(|count| count > 0));
        let s = if count == Some(1) { "" } else { "s" };
        let label = match count.filter(|count| *count > 0) {
            Some(count) if install => format!("Install {count} Font{s}"),
            Some(count) => format!("Export {count} File{s}"),
            None if install => "Install".to_owned(),
            None => "Export".to_owned(),
        };
        let buttons = [FooterButton::new("Cancel", DialogRole::Cancel), FooterButton::new(label, DialogRole::Accept).enabled(job.is_some())];
        let fonts = self.page == FONTS;
        let picked = fit::foot(ui, |ui| {
            let footer = FooterBar::buttons(buttons.clone()).show_footer_leading(ui, |ui, _| {
                if fonts {
                    self.sign(ui, cx, &checked);
                }
            });
            footer.0.picked
        });
        match or_return(ui, picked, job.is_some().then_some(1)) {
            Some(0) => cx.close(ID),
            Some(_) => {
                if let Some(job) = job {
                    self.begin(cx, job, &checked);
                }
            }
            None => {}
        }
        self.installed_elsewhere(ui, cx);
    }
}

impl Part for Export {
    fn closed(&mut self, _cx: &Cx<'_>) {
        self.outcome.borrow_mut().after = None;
        *self.listed.borrow_mut() = None;
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        if self.of != Some(doc.id) {
            *self = Export { of: Some(doc.id), page: self.page, fit: self.fit, ..Export::default() };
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
