//! Saving a large font on a thread of its own: the window goes on, and what is changed meanwhile stays unsaved. While a font
//! gets another file, or closing waits for the save, a dialog keeps people from changing it.

use std::sync::{Arc, Mutex};

use egui::Ui;
use glyphcraft_kit::dialog::{Dialog, QUESTION};
use glyphcraft_kit::engine::save_beside::SaveRun;
use glyphcraft_kit::engine::{EngineError, work};
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Value, json, plain};

use crate::app::App;
use crate::closing::Then;
use crate::dialog::given;
use crate::files::Whose;
use crate::working::{Far, Ring};

/// A font with more drawings than this, glyphs times masters, is saved beside the window. A smaller one takes no time a
/// person notices.
const LARGE: usize = 1000;
/// Why a font can't be saved again at once.
pub const BEING_SAVED: &str = "The font is being saved. Try again when that is done.";

pub struct Saving {
    whose: Whose,
    command: &'static str,
    params: Value,
    landing: Arc<Mutex<Option<SaveRun>>>,
    token: Arc<work::Token>,
    ring: Ring,
    /// The window in which it was stopped.
    stopped: Option<u64>,
    /// The font can't be changed until it ends.
    alone: bool,
    /// Save was chosen again meanwhile.
    again: bool,
}

/// The saves under way, one for a font at most.
#[derive(Default)]
pub struct Saves {
    running: Vec<Saving>,
    /// What waits for them: closing a window, or the app.
    then: Option<Then>,
}

impl Saves {
    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }

    /// The fonts being saved.
    pub fn fonts(&self) -> Vec<u64> {
        self.running.iter().filter_map(|save| save.whose.font).collect()
    }

    /// How far the save of `font` is, and what stops it.
    pub(crate) fn ring(&mut self, font: u64) -> Option<(&mut Ring, &Arc<work::Token>)> {
        let save = self.running.iter_mut().find(|save| save.whose.font == Some(font))?;
        Some((&mut save.ring, &save.token))
    }

    /// Stops the save of `font`, which then leaves the files as they were. False when it is too late. What waited for the
    /// save is given up; what is asked for after this is done. The window `window` says so.
    pub fn cancel(&mut self, font: u64, window: u64) -> bool {
        let Some(save) = self.running.iter_mut().find(|save| save.whose.font == Some(font)) else { return false };
        let stopped = save.token.cancel();
        if stopped {
            save.again = false;
            save.stopped = Some(window);
            self.then = None;
        }
        stopped
    }

    /// Whether a font is being saved that must not be changed.
    pub fn keep_still(&self) -> bool {
        self.running.iter().any(|save| save.alone || self.then.is_some())
    }

    /// `then` is done once nothing is being saved any more. Gives it back when another one waits already.
    #[must_use]
    pub fn wait_with(&mut self, then: Then) -> Option<Then> {
        self.running.iter_mut().for_each(|save| save.ring.show_now());
        if self.then.is_some_and(|first| first != then) {
            return Some(then);
        }
        self.then = Some(then);
        None
    }

    /// Whether closing a window or the app waits for the saves.
    pub fn has_waiting(&self) -> bool {
        self.then.is_some()
    }

    /// Nothing waits for the saves any more. Whether something did.
    pub fn stay(&mut self) -> bool {
        self.then.take().is_some()
    }
}

/// Where a save leaves its result. When its thread ends, also by a panic, the window looks for it.
struct Landing {
    place: Option<Arc<Mutex<Option<SaveRun>>>>,
    ctx: egui::Context,
}

impl Drop for Landing {
    fn drop(&mut self) {
        self.place = None;
        self.ctx.request_repaint();
    }
}

impl App {
    /// Starts to save the font in front beside the window. `false` when it is to be saved at once.
    pub(crate) fn save_beside(&mut self, whose: Whose, command: &'static str, params: &Value) -> bool {
        let plain = command == "file.save" && params.as_object().is_none_or(|params| params.is_empty());
        if let Some(save) = self.saves.running.iter_mut().find(|save| save.whose.font == whose.font) {
            if plain {
                save.again = true;
            } else {
                self.say(whose.window, BEING_SAVED.to_owned());
                self.save_given_up();
            }
            return true;
        }
        let large = self.session.active().is_some_and(|doc| doc.font.glyphs.iter().map(|glyph| glyph.layers.len()).sum::<usize>() > LARGE);
        if !large || !matches!(command, "file.save" | "file.saveAs") {
            return false;
        }
        let Some(job) = timed("a save beside: the copy", || self.session.begin_save(command, params)) else { return false };
        let landing = Arc::new(Mutex::new(None));
        let land = Landing { place: Some(Arc::clone(&landing)), ctx: self.ctx.clone() };
        let (token, far) = (work::Token::new(), Arc::new(Far::default()));
        let (cancel, report) = (Arc::clone(&token), Arc::clone(&far));
        let run = move || {
            let land = land;
            let done = work::with(cancel, Some(report.report()), || job.run());
            if let Some(mut place) = land.place.as_ref().and_then(|place| place.lock().ok()) {
                *place = Some(done);
            }
        };
        if let Err(e) = glyphcraft_kit::aside::thread("glyphcraft.save").spawn(run) {
            log::warn!("a save beside the window: {e}");
            return false;
        }
        let alone = !plain || self.closing.is_some();
        self.saves.running.push(Saving {
            whose,
            command,
            params: params.clone(),
            landing,
            token,
            ring: Ring::new(far, 1.0),
            stopped: None,
            alone,
            again: false,
        });
        // What was said before is not about the save.
        if self.window.id == whose.window {
            self.window.say.clear();
        }
        self.ctx.request_repaint();
        true
    }

    /// Takes over the saves that have ended, when nothing is being changed at the moment.
    pub(crate) fn end_saves(&mut self) {
        while self.session.can_end_save() {
            // Before a save gives the font what it made of it, a command that works on a copy of the font does.
            let free = self.saves.running.iter().enumerate().filter(|(_, save)| !self.is_busy(save.whose.font));
            let ended = free.into_iter().find_map(|(at, save)| {
                // Read before the result: a thread that is gone leaves nothing any more.
                let gone = Arc::strong_count(&save.landing) == 1;
                let run = save.landing.lock().ok().and_then(|mut landing| landing.take());
                (run.is_some() || gone).then_some((at, run))
            });
            let Some((at, run)) = ended else { break };
            let save = self.saves.running.remove(at);
            self.end_one(save, run);
        }
        // A question about a save, or its file window, is answered first.
        if self.saves.is_empty()
            && self.asking.is_empty()
            && !self.files.is_open()
            && let Some(then) = self.saves.then.take()
        {
            self.leave(then);
        }
    }

    fn end_one(&mut self, save: Saving, run: Option<SaveRun>) {
        let Saving { whose, command, params, again, token, stopped, .. } = save;
        if let (Some(window), true) = (stopped, token.is_cancelled()) {
            let name = whose.font.and_then(|font| self.doc_of(font)).map(|doc| doc.shown_name()).unwrap_or_default();
            self.say(window, format!("Saving {name} stopped. Nothing was written."));
        }
        let done = match run {
            Some(SaveRun::Asks(_)) if token.is_cancelled() => return self.save_cancelled(whose, again),
            Some(SaveRun::Asks(questions)) => return self.ask_about(whose, command, questions),
            Some(SaveRun::Ended(ended)) => match timed("a save beside: taking it over", || self.session.end_save(*ended)) {
                Err(EngineError::Cancelled) => return self.save_cancelled(whose, again),
                done => done.map(|_| ()).map_err(|e| plain(&e)),
            },
            None => Err("The font could not be saved.".to_owned()),
        };
        if done.is_ok() && again && whose.font.and_then(|font| self.doc_of(font)).is_some_and(|doc| doc.modified()) {
            return self.file_command(whose, command, params);
        }
        if done.is_err() {
            self.save_failed(whose.font);
        }
        self.after_save(whose.window, done);
    }

    /// Nothing was saved, and the person knows. Only what was asked for after the cancel goes on: `again` is a plain Save.
    fn save_cancelled(&mut self, whose: Whose, again: bool) {
        self.save_failed(whose.font);
        if again {
            return self.file_command(whose, "file.save", json!({}));
        }
        self.save_given_up();
    }
}

/// Keeps people from changing a font until its save has ended. A window where a change waits to be confirmed or taken back
/// stays free: the save can't end before that.
pub fn show(ui: &mut Ui, app: &App) {
    let waits = |save: &Saving| app.saves.then.is_some() || (save.alone && save.whose.window == app.window.id);
    if !app.saves.running.iter().any(waits) || app.changing().is_some_and(|font| app.window.font == Some(font)) {
        return;
    }
    let names: Vec<String> = app.saves.fonts().into_iter().filter_map(|font| app.doc_of(font).map(|doc| doc.shown_name())).collect();
    let words = glyphcraft_kit::fill!("“{name}” is being saved…", name = names.join("”, “"));
    given(ui, &Dialog::question("saving", words, QUESTION, Vec::new()), &mut |_| {});
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_kit::{Ask, scrub};

    use std::time::{Duration, Instant};

    use super::*;

    /// Quitting while a large font is saved and a filter shows its preview: the app takes the preview back and ends once the
    /// font is saved. It hung when the save waited for the preview and the dialog of the wait covered the filter.
    #[test]
    fn quitting_during_a_save_with_a_preview_open_ends_the_app() {
        let folder = std::env::temp_dir().join(format!("glyphcraft-saving-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        let window = app.window_of(font).unwrap();
        assert!(app.turn_to(window));
        let path = folder.join("large.glyphcraft");
        app.session.execute("file.saveAs", &json!({"path": path.to_string_lossy()})).unwrap();
        let names: Vec<String> = (0..=LARGE).map(|at| format!("large.{at}")).collect();
        app.session.execute("glyph.addGlyphs", &json!({"text": names.join(" "), "keepNames": true})).unwrap();

        app.file_command(Whose { window, font: Some(font) }, "file.save", json!({}));
        assert_eq!(app.saves.fonts(), [font]);
        app.session.begin("Filter").unwrap();
        app.leave(Then::Quit);
        let began = Instant::now();
        while !app.saves.is_empty() && began.elapsed() < Duration::from_secs(60) {
            app.end_saves();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.saves.is_empty(), "the save never ended");
        assert!(app.gone, "the app stayed");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// A drag on the icon of a number field shows each number at once, and is one step of Undo; back at its start it is none.
    #[test]
    fn a_drag_on_a_number_is_one_step_of_undo() {
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        let window = app.window_of(font).unwrap();
        assert!(app.turn_to(window));
        app.session.execute("glyph.addGlyphs", &json!({"text": "drag.me"})).unwrap();
        let layer = app.session.font().unwrap().masters.first().unwrap().id.clone();
        let width = |app: &App| app.session.font().unwrap().glyph("drag.me").unwrap().layers.first().unwrap().width;
        let to = |width: f64| vec![Ask::Run("spacing.setWidth", json!({"glyphs": ["drag.me"], "layer": layer, "value": width}))];
        let (steps, before) = (app.session.undo_len(), width(&app));

        app.carry_out_drag(scrub::Step { back: false, over: false, gave: true }, to(before + 1.0));
        app.carry_out_drag(scrub::Step { back: false, over: false, gave: true }, to(before + 40.0));
        assert_eq!(width(&app), before + 40.0);
        app.carry_out_drag(scrub::Step { back: false, over: true, gave: false }, Vec::new());
        assert_eq!((width(&app), app.session.undo_len()), (before + 40.0, steps + 1));

        app.carry_out_drag(scrub::Step { back: false, over: false, gave: true }, to(before));
        app.carry_out_drag(scrub::Step { back: true, over: true, gave: true }, to(before + 40.0));
        assert_eq!((width(&app), app.session.undo_len()), (before + 40.0, steps + 1));
    }
}
