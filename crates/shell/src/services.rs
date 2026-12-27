//! What runs beside the work: the settings folder and the copies of unsaved work (`glyphcraft_host`), and the watch over files
//! that another program changes. Two questions come from it: 23.7.1 Recover work at the start, 23.5.12 File changed outside.

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use craft::ui::runtime::env::{AgeStyle, Env};
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{Context, Ui};
use glyphcraft_host::services::{Host, Notice, Options};
use glyphcraft_kit::controls::check;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Value, json, plain};

use crate::app::App;
use crate::asking::{Given, dialog, list, paragraph, text};
use crate::watch::{EVERY, Watch};

/// Most letters named in a question.
const NAMED: usize = 8;

pub struct Services {
    /// `None` once the run is over.
    host: Option<Host>,
    watch: Watch,
    started: Instant,
    /// The copies of unsaved work of an earlier run that wait for an answer.
    recover: Vec<Unsaved>,
    /// Whether to ask about the report of a crash.
    pub crashed: bool,
    /// The report was copied, which the dialog says.
    pub copied: bool,
    /// What changed in the file of a font, while that is asked about.
    changed: Option<Changed>,
}

struct Unsaved {
    key: String,
    title: String,
    /// How old the copy was at the start, in seconds.
    age: u64,
    /// Whether the buttons are about it.
    ticked: bool,
}

struct Changed {
    font: u64,
    /// What changed, in words.
    what: String,
    /// The font has none of it changed itself, so both can be kept.
    both: bool,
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
        let recover =
            recover.map(|copy| Unsaved { key: copy.key.clone(), title: copy.title.clone(), age: copy.age.as_secs(), ticked: true }).collect();
        let crashed = !session.crash_pending().is_empty();
        let services =
            Services { host: Some(host), watch: Watch::default(), started: Instant::now(), recover, crashed, copied: false, changed: None };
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
        self.services.watch.tick(&self.session, &self.ctx, now, focused, &self.saves.fonts());
        self.look_at_changed();
        let watch = (focused && self.window.font.is_some()).then(|| Duration::from_secs_f64(EVERY));
        let next = tick.next.into_iter().chain(watch).min().and_then(|wait| Instant::now().checked_add(wait));
        next.into_iter().chain(self.keep()).min()
    }

    /// Ends the services: every question about unsaved work is answered, so no copy is needed any more.
    pub(crate) fn end_services(&mut self) {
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
            || self.session.interaction().is_some()
        {
            return;
        }
        let Some(font) = self.services.watch.changed() else { return };
        match self.review(font, None) {
            Ok(report) if report.get("changed").and_then(Value::as_bool) == Some(true) => {
                let all = ["glyphs", "parts"].iter().flat_map(|part| list(&report, part));
                let both = all.clone().all(|item| item.get("conflict").and_then(Value::as_bool) != Some(true));
                self.services.changed = Some(Changed { font, what: named(&report), both });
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
        if alone && self.doc_of(font).is_some_and(|doc| doc.font_modified()) {
            self.execute_on(Some(font), "file.revertToSaved", &json!({}))?;
        }
        self.review(font, Some("all")).map(|_| ())
    }
}

/// What changed, with the names of the first letters.
fn named(report: &Value) -> String {
    let glyphs = list(report, "glyphs");
    let names: Vec<&str> = glyphs.iter().map(|glyph| text(glyph, "glyph")).take(NAMED).collect();
    let mut what = Vec::new();
    if !names.is_empty() {
        let more = if glyphs.len() > names.len() { format!(" and {} more", glyphs.len() - names.len()) } else { String::new() };
        let count = if glyphs.len() == 1 { "1 glyph".to_owned() } else { format!("{} glyphs", glyphs.len()) };
        what.push(format!("{count}: {}{more}", names.join(", ")));
    }
    let parts = list(report, "parts").iter().map(|part| match text(part, "part") {
        "info" => "font info",
        "glyphOrder" => "order of the glyphs",
        "bitmapStrikes" => "bitmaps",
        part => part,
    });
    let parts: Vec<&str> = parts.collect();
    if !parts.is_empty() {
        what.push(parts.join(", "));
    }
    what.join("; ")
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
    let ready = copies.iter().any(|copy| copy.ticked);
    let buttons =
        vec![FooterButton::new("Discard", DialogRole::Other).enabled(ready), FooterButton::new("Recover", DialogRole::Accept).enabled(ready)];
    let several = copies.len() > 1;
    let given = dialog(ui, "Recover Work", buttons, |ui| {
        paragraph(ui, "The app ended before these changes were saved:");
        for copy in copies.iter_mut() {
            let words = format!("{}  ·  {}", copy.title, env.relative_age(copy.age, AgeStyle::Long));
            if several {
                let ticked = ui.push_id(&copy.key, |ui| check(ui, &words, copy.ticked)).inner;
                copy.ticked = ticked.unwrap_or(copy.ticked);
            } else {
                paragraph(ui, &words);
            }
        }
    });
    let (answer, answered) = match given {
        Given::Nothing => return,
        Given::Closed => ("later", std::mem::take(copies)),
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
    let Some(changed) = &app.services.changed else { return };
    let (font, both, what) = (changed.font, changed.both, changed.what.clone());
    let Some((name, modified)) = app.doc_of(font).map(|doc| (doc.shown_name(), doc.modified())) else { return };
    let mut buttons = vec![FooterButton::new("Reload", DialogRole::Other), FooterButton::new("Keep Mine", DialogRole::Accept)];
    let both = both && modified;
    if both {
        buttons.push(FooterButton::new("Take Both", DialogRole::Other));
    }
    let given = dialog(ui, "File Changed Outside", buttons, |ui| {
        paragraph(ui, &format!("Another app changed the file of “{name}”:"));
        paragraph(ui, &what);
        if modified {
            paragraph(ui, "Reloading loses your unsaved changes.");
        }
    });
    let done = match given {
        Given::Nothing => return,
        Given::Button(0) => app.take_changed(font, true),
        Given::Button(2) => app.take_changed(font, false),
        Given::Button(_) | Given::Closed => Ok(()),
    };
    app.services.watch.answered(font);
    app.services.changed = None;
    if let Err(e) = done {
        app.window.say = e;
    }
}
