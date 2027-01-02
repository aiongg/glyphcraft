//! What runs beside the work: the settings folder and the copies of unsaved work (`glyphcraft_host`), and the watch over files
//! that another program changes. Two questions come from it: 23.7.1 Recover work at the start, 23.5.12 File changed outside.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use craft::ui::runtime::env::{AgeStyle, Env};
use egui::{Context, Ui};
use glyphcraft_host::services::{Host, Notice, Options};
use glyphcraft_kit::dialog::{Button, Dialog, Given, Role};
use glyphcraft_kit::engine::{self, Session};
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Asked, Value, json, plain};
use glyphcraft_widgets::blocks::{SavedRow, saved_rows};

use crate::app::App;
use crate::asking::{WIDTH, dialog, list};
use crate::watch::{EVERY, Watch};

pub struct Services {
    /// `None` once the run is over.
    host: Option<Host>,
    watch: Watch,
    started: Instant,
    /// The copies of unsaved work of an earlier run that wait for an answer.
    recover: Vec<Unsaved>,
    /// Whether to ask about the report of a crash.
    pub crashed: bool,
    /// What changed in the file of a font, while that is asked about.
    changed: Option<Changed>,
}

impl Services {
    /// Whether one of its questions waits for an answer: what to recover, the report of a crash, a file changed outside.
    pub(crate) fn has_question(&self) -> bool {
        !self.recover.is_empty() || self.crashed || self.changed.is_some()
    }
}

struct Unsaved {
    key: String,
    title: String,
    /// How old the copy was at the start, in seconds.
    age: u64,
    /// Whether the buttons are about it.
    ticked: bool,
    /// The copy, and a letter of its font once it was read.
    path: PathBuf,
    letter: Option<Option<Letter>>,
}

/// An outline, its width and the units per em.
type Letter = (BezPath, f64, u16);

/// The height of the list of copies.
const LIST: f32 = 350.0;

/// A letter of the font of a copy; `None` for a copy that can't be read as a font.
fn letter_of(path: &Path) -> Option<Letter> {
    let read = || {
        let (font, _) = engine::io::open(path, None).ok()?;
        let (outline, width) = crate::recent::letter(&font)?;
        Some((outline, width, font.units_per_em))
    };
    engine::guard::catch_panic(read).ok().flatten()
}

struct Changed {
    font: u64,
    /// Nothing was changed both here and in the file, so both can be kept.
    both: bool,
    /// What the engine found, and what stands in the question.
    report: Value,
    body: Option<Box<dyn Asked>>,
}

/// Whether one of the app's windows has the keys.
fn focused(ctx: &Context) -> bool {
    ctx.input(|input| input.raw.viewports.values().any(|viewport| viewport.focused.unwrap_or(true)))
}

impl Services {
    pub fn open(session: &mut Session, folder: Option<&Path>, ctx: &Context) -> (Services, String) {
        let options = Options { settings_dir: Some(folder.map(OsString::from).unwrap_or_default()), recovery: true, ..Options::default() };
        let ctx = ctx.clone();
        let (host, notices) = Host::open(session, &options, Arc::new(move || ctx.request_repaint()));
        let recover = session.recovery_pending().iter();
        let recover = recover
            .map(|copy| Unsaved {
                key: copy.key.clone(),
                title: copy.title.clone(),
                age: copy.age.as_secs(),
                ticked: true,
                path: copy.path.clone(),
                letter: None,
            })
            .collect();
        let crashed = !session.crash_pending().is_empty();
        let services = Services { host: Some(host), watch: Watch::default(), started: Instant::now(), recover, crashed, changed: None };
        (services, notices.into_iter().filter_map(words).last().unwrap_or_default())
    }
}

fn words(notice: Notice) -> Option<String> {
    match notice {
        Notice::Settings(problem) | Notice::Recovery(problem) | Notice::Copies(problem) | Notice::Extensions(problem) => Some(problem),
        _ => None,
    }
}

impl App {
    /// Runs the services; when they need the next frame.
    pub(crate) fn serve(&mut self) -> Option<Instant> {
        self.recent.follow(&mut self.session);
        let host = self.services.host.as_mut()?;
        let (now, focused) = (self.services.started.elapsed().as_secs_f64(), focused(&self.ctx));
        let tick = host.tick(&mut self.session, now, focused);
        for notice in tick.notices {
            log::warn!("{notice:?}");
            if let Some(words) = words(notice) {
                self.window.say = words;
            }
        }
        self.services.watch.tick(&self.session, &self.ctx, now, focused, &[self.saves.fonts(), self.works.fonts()].concat());
        self.look_at_changed();
        let watch = (focused && self.window.font.is_some()).then(|| Duration::from_secs_f64(EVERY));
        let next = tick.next.into_iter().chain(watch).min().and_then(|wait| Instant::now().checked_add(wait));
        next.into_iter().chain(self.keep()).min()
    }

    /// Ends the services: every question about unsaved work is answered, so no copy is needed any more.
    pub(crate) fn end_services(&mut self) {
        self.stop_aside();
        if self.services.host.is_some() {
            self.keep_at_end();
        }
        if let Some(problem) = self.services.host.take().and_then(|host| host.finish(&mut self.session)) {
            log::warn!("{problem:?}");
        }
    }

    pub(crate) fn save_failed(&mut self, font: Option<u64>) {
        if let Some(font) = font {
            self.services.watch.save_failed(font);
        }
    }

    /// Whether a question or a file window waits for an answer.
    pub(crate) fn waits(&self) -> bool {
        self.asks()
            || !self.services.recover.is_empty()
            || self.services.crashed
            || self.services.changed.is_some()
            || self.session.interaction().is_some()
    }

    /// Whether something else is asked at the moment.
    fn asks(&self) -> bool {
        self.gone || self.saves.keep_still() || self.workspaces.asks() || self.closing.is_some() || !self.asking.is_empty() || self.files.is_open()
    }

    /// Reads what another program changed in a file, once nothing is in the way of asking about it.
    fn look_at_changed(&mut self) {
        let gone = self.services.changed.as_ref().is_some_and(|changed| self.doc_of(changed.font).is_none());
        if gone {
            self.services.changed = None;
        }
        if self.services.changed.is_some()
            || !self.services.recover.is_empty()
            || self.services.crashed
            || self.asks()
            || !self.works.is_empty()
            || self.session.interaction().is_some()
        {
            return;
        }
        let Some(font) = self.services.watch.changed() else { return };
        match self.review(font, None) {
            Ok(report) if report.get("changed").and_then(Value::as_bool) == Some(true) => {
                let all = ["glyphs", "parts"].iter().flat_map(|part| list(&report, part));
                let both = all.clone().all(|item| item.get("conflict").and_then(Value::as_bool) != Some(true));
                self.services.changed = Some(Changed { font, both, report, body: None });
            }
            // Only touched: the font is as before.
            Ok(_) => self.services.watch.answered(font),
            Err(e) => {
                self.services.watch.answered(font);
                if let Some(window) = self.window_of(font) {
                    self.say(window, format!("Another app changed the file, and it can’t be read: {e}"));
                }
            }
        }
        self.ctx.request_repaint();
    }

    fn review(&mut self, font: u64, accept: Option<&str>) -> Result<Value, String> {
        let at = self.session.position_of(font).ok_or_else(|| "The font is not open.".to_owned())?;
        let params = match accept {
            Some(accept) => json!({ "font": at, "accept": accept }),
            None => json!({ "font": at }),
        };
        self.session.execute("file.reviewExternalChanges", &params).map_err(|e| plain(&e))
    }

    /// Takes the file as it is now, in place of the font or beside its own changes. Undo brings back what was there.
    fn take_changed(&mut self, font: u64, alone: bool) -> Result<(), String> {
        self.session.work_in(None);
        if !alone || !self.doc_of(font).is_some_and(|doc| doc.font_modified()) {
            return self.review(font, Some("all")).map(|_| ());
        }
        let at = self.session.position_of(font).ok_or_else(|| "The font is not open.".to_owned())?;
        self.hand_tabs();
        let steps =
            json!([{ "command": "file.revertToSaved" }, { "command": "file.reviewExternalChanges", "params": { "font": at, "accept": "all" } }]);
        self.execute_on(Some(font), "command.batch", &json!({ "label": "Reload", "steps": steps })).map(|_| ())
    }
}

/// Shows the questions, in the window they belong to.
pub fn show(ui: &mut Ui, app: &mut App) {
    if app.asks() {
        return;
    }
    // They keep every window from clicks and keys, so they stand in the one that opened last, which is in front: Recover opens one.
    let newest = app.windows.order.last() == Some(&app.window.id);
    if !app.services.recover.is_empty() {
        if newest {
            recover(ui, app);
        }
    } else if app.services.crashed {
        if newest {
            crate::crash::show(ui, app);
        }
    } else if app.services.changed.as_ref().is_some_and(|changed| app.window_of(changed.font) == Some(app.window.id)) {
        changed(ui, app);
    }
}

/// Each copy with its time. The buttons are about the ticked ones; the others are asked about again, until none is left.
fn recover(ui: &mut Ui, app: &mut App) {
    let env = Env::of(ui);
    let copies = &mut app.services.recover;
    // One font in a frame, so that the window is there at once.
    if let Some(copy) = copies.iter_mut().find(|copy| copy.letter.is_none()) {
        copy.letter = Some(letter_of(&copy.path));
        ui.ctx().request_repaint();
    }
    let ticked = copies.iter().filter(|copy| copy.ticked).count();
    let buttons = vec![
        Button::new("Discard", Role::Loses).ready(ticked > 0),
        Button::new("Later", Role::Cancel),
        Button::action(glyphcraft_kit::fill!("Recover {ticked}", ticked)).ready(ticked > 0),
    ];
    let given = dialog(ui, &Dialog::new("recover", "Recover Work", WIDTH, buttons), |ui| {
        let ages: Vec<String> = copies.iter().map(|copy| env.relative_age(copy.age, AgeStyle::Long)).collect();
        let rows: Vec<SavedRow<'_>> = copies
            .iter()
            .zip(&ages)
            .map(|(copy, age)| {
                let letter = copy.letter.as_ref().and_then(Option::as_ref).map(|(path, width, em)| (path, *width, *em));
                SavedRow { key: &copy.key, name: &copy.title, under: age, letter, ticked: copy.ticked }
            })
            .collect();
        let turned = saved_rows(ui, &rows, LIST);
        if let Some(copy) = turned.and_then(|at| copies.get_mut(at)) {
            copy.ticked = !copy.ticked;
        }
    });
    let (answer, answered) = match given {
        Given::Nothing => return,
        Given::Closed | Given::Button(1) => ("later", std::mem::take(copies)),
        Given::Button(at) => {
            let (answered, mut left): (Vec<_>, Vec<_>) = std::mem::take(copies).into_iter().partition(|copy| copy.ticked);
            left.iter_mut().for_each(|copy| copy.ticked = true);
            *copies = left;
            (if at == 0 { "discard" } else { "recover" }, answered)
        }
    };
    for copy in answered {
        app.open_with("app.recoverDocuments", &json!({ "key": copy.key, "answer": answer }));
    }
}

fn changed(ui: &mut Ui, app: &mut App) {
    let Some(mut changed) = app.services.changed.take() else { return };
    let font = changed.font;
    let Some((name, modified, path)) = app.doc_of(font).map(|doc| (doc.shown_name(), doc.modified(), doc.path.clone())) else {
        app.services.changed = Some(changed);
        return;
    };
    if changed.body.is_none() {
        let about = json!({ "kind": "changed", "report": changed.report, "modified": modified, "path": path });
        changed.body = app.registry.asked.map(|make| make(&about));
    }
    // Keeping one side is the choice while there is no way to keep both.
    let both = changed.both && modified;
    let keep = if both { Button::new("Keep Yours", Role::Cancel) } else { Button::action("Keep Yours") };
    let mut buttons = vec![Button::new("Reload", Role::Loses), keep];
    if both {
        buttons.push(Button::action("Take Both"));
    }
    let asked = Dialog::question("changedOutside", glyphcraft_kit::fill!("{name} has changed on disk", name), WIDTH, buttons);
    let body = &mut changed.body;
    let given = dialog(ui, &asked, |ui| {
        if let Some(body) = body {
            app.with_cx(|cx| body.show(ui, cx));
        }
    });
    let done = match given {
        Given::Nothing => {
            app.services.changed = Some(changed);
            return;
        }
        // The font can't take the file now: the question stays.
        Given::Button(0 | 2) if app.is_busy(Some(font)) => {
            app.services.changed = Some(changed);
            return app.show_work(Some(font));
        }
        Given::Button(0) => app.take_changed(font, true),
        Given::Button(2) => app.take_changed(font, false),
        Given::Button(_) | Given::Closed => Ok(()),
    };
    app.services.watch.answered(font);
    if let Err(e) = done {
        app.window.say = e;
    }
}
