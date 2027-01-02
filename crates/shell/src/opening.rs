//! Fonts that are opened beside the windows, as a large one takes long: read on a thread of their own, one at a time, and given a
//! window when they are there. Until then the foot of the window they were asked for in says so, with × to stop it. A stopped
//! reading goes on to its end and is dropped then, unless the same font is asked for again.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::{Duration, Instant};

use glyphcraft_kit::Value;
use glyphcraft_kit::aside::{LOOK, SAY};
use glyphcraft_kit::engine::{EngineError, Session};

use crate::app::App;
use crate::files::Whose;
use crate::working::{HERE, Shown, Wake};

/// What a thread gives back: its session with the font, or why there is none.
type Read = (Session, Result<Value, EngineError>);

struct Asked {
    whose: Whose,
    params: Value,
    began: Instant,
    /// It was asked for again, or something waits for it: it shows before its time.
    asked_again: bool,
    /// Somebody wants it in front, not only the last run's list.
    called: bool,
    /// The entry of the last run's list it was opened for.
    last_run: Option<PathBuf>,
}

impl Asked {
    fn name(&self) -> String {
        let path = self.params.get("path").and_then(Value::as_str).map(Path::new);
        path.and_then(Path::file_stem).map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

struct Reading {
    asked: Asked,
    stopped: bool,
    ended: Receiver<Read>,
}

/// The font that is being read and those that wait for it.
#[derive(Default)]
pub(crate) struct Openings {
    reading: Option<Reading>,
    waiting: VecDeque<Asked>,
    /// The entry of the last run's list that is opened now.
    pub for_last_run: Option<PathBuf>,
    /// What was said of the last one that was stopped: no fault, and the start screen says it where the × was.
    pub stopped: String,
    /// How long a test waits before the window goes on.
    #[cfg(test)]
    pub patience: Option<Duration>,
}

impl Openings {
    pub fn is_empty(&self) -> bool {
        self.reading.is_none() && self.waiting.is_empty()
    }

    /// Those that were asked for and not stopped, in their order.
    fn wanted(&self) -> impl Iterator<Item = &Asked> {
        self.reading.iter().filter(|reading| !reading.stopped).map(|reading| &reading.asked).chain(&self.waiting)
    }

    /// The entry of the last run's list whose font didn't open before the app ends.
    pub fn take_last_run(&mut self) -> Option<PathBuf> {
        self.reading.as_mut().filter(|reading| !reading.stopped)?.asked.last_run.take()
    }
}

impl App {
    /// Opens the font `params` names beside the windows. `false` when that is to be done in place.
    pub(crate) fn open_beside(&mut self, whose: Whose, params: &Value) -> bool {
        #[cfg(target_arch = "wasm32")]
        return false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.session.reads_a_font(params) {
                return false;
            }
            if let Some(reading) = self.openings.reading.as_mut().filter(|reading| reading.asked.params == *params) {
                reading.stopped = false;
                let asked = &mut reading.asked;
                (asked.whose, asked.asked_again, asked.called) = (whose, true, true);
            } else if let Some(asked) = self.openings.waiting.iter_mut().find(|asked| asked.params == *params) {
                (asked.whose, asked.asked_again) = (whose, true);
            } else {
                let last_run = self.openings.for_last_run.take();
                let called = last_run.is_none();
                self.openings.waiting.push_back(Asked { whose, params: params.clone(), began: Instant::now(), asked_again: false, called, last_run });
                self.read_next();
            }
            self.ctx.request_repaint();
            true
        }
    }

    /// Begins to read the next font that waits, when none is read.
    fn read_next(&mut self) {
        while self.openings.reading.is_none() {
            let Some(asked) = self.openings.waiting.pop_front() else { return };
            // It was opened some other way meanwhile, and only comes to the front.
            #[cfg(not(target_arch = "wasm32"))]
            if !self.session.reads_a_font(&asked.params) {
                self.open_with("file.open", &asked.params);
                continue;
            }
            let mut copy = self.session.for_opening();
            let (send, ended) = channel();
            let (wake, params) = (Wake(self.ctx.clone()), asked.params.clone());
            let read = move || {
                let _wake = wake;
                let read = copy.execute("file.open", &params);
                if read.is_ok()
                    && let Err(e) = copy.effective_props()
                {
                    log::warn!("the glyph properties of an opened font: {e}");
                }
                // Nobody waits for it once the app ends.
                let _ = send.send((copy, read));
            };
            if let Err(e) = glyphcraft_kit::aside::thread("glyphcraft.opening").spawn(read) {
                self.opened_beside(&asked, None, Some(EngineError::Io(format!("it could not be started: {e}"))));
                continue;
            }
            match ended.recv_timeout(self.patience()) {
                Ok(read) if self.can_take_font() => self.opened_beside(&asked, Some(read), None),
                Ok(read) => {
                    let (send, ended) = channel();
                    let _ = send.send(read);
                    self.openings.reading = Some(Reading { asked, stopped: false, ended });
                }
                Err(RecvTimeoutError::Disconnected) => self.opened_beside(&asked, None, None),
                Err(RecvTimeoutError::Timeout) => {
                    self.ctx.request_repaint_after(SAY);
                    self.openings.reading = Some(Reading { asked, stopped: false, ended });
                }
            }
        }
    }

    /// How long a window waits for a font in place: longer before it was drawn, so that no empty window shows for a moment.
    fn patience(&self) -> Duration {
        #[cfg(test)]
        return self.openings.patience.unwrap_or(Duration::from_secs(60));
        #[cfg(not(test))]
        if self.window.viewport.is_none() { SAY } else { HERE }
    }

    /// Not in the middle of a command, a drag or a dialog that shows its preview, nor over a question: its window comes to the front.
    fn can_take_font(&self) -> bool {
        self.session.can_end_beside() && !self.is_dragging() && !self.waits()
    }

    /// Takes over a font that has been read.
    pub(crate) fn end_openings(&mut self) {
        let Some(reading) = self.openings.reading.as_ref() else { return };
        if !reading.stopped && !self.can_take_font() {
            return;
        }
        let read = match reading.ended.try_recv() {
            Ok(read) => Some(read),
            Err(TryRecvError::Disconnected) => None,
            Err(TryRecvError::Empty) => return,
        };
        let Some(Reading { asked, stopped, .. }) = self.openings.reading.take() else { return };
        if stopped {
            // To free a large font takes a moment, too.
            if let Err(e) = std::thread::Builder::new().name("glyphcraft.dropping".to_owned()).spawn(move || drop(read)) {
                log::warn!("a stopped font was dropped in place: {e}");
            }
        } else {
            self.opened_beside(&asked, read, None);
        }
        self.read_next();
        self.ctx.request_repaint();
    }

    fn opened_beside(&mut self, asked: &Asked, read: Option<Read>, why: Option<EngineError>) {
        let lost = || EngineError::Internal("it ended without a result".to_owned());
        let (copy, read) = read.map_or_else(|| (None, Err(why.unwrap_or_else(lost))), |(copy, read)| (Some(copy), read));
        // An agent opened it meanwhile, or another name of the same file was asked for.
        #[cfg(not(target_arch = "wasm32"))]
        if read.is_ok() && !self.session.reads_a_font(&asked.params) {
            return self.open_with("file.open", &asked.params);
        }
        let new = copy.and_then(|copy| self.session.end_opening(copy));
        match (read, new) {
            (Ok(_), Some(new)) => {
                self.font_is_there(new);
                if asked.called {
                    self.windows.called = Some(new);
                    self.asked_for(new);
                } else {
                    self.reopened(new);
                }
            }
            (read, _) => {
                let window = Some(asked.whose.window).filter(|id| self.windows.order.contains(id)).unwrap_or(self.window.id);
                self.cant_open(window, &asked.params, &read.err().unwrap_or_else(lost));
            }
        }
        self.ctx.request_repaint();
    }

    /// Whether a font is still being opened when the font window `window` closes.
    pub(crate) fn leaves_an_opening(&self, window: u64) -> bool {
        self.openings.wanted().next().is_some() && self.all().any(|other| other.id == window && other.font.is_some())
    }

    /// The place in `wanted` of the font the window `window` tells of.
    fn opening_in(&self, window: u64) -> Option<&Asked> {
        let order = &self.windows.order;
        let asked = self.openings.wanted().next()?;
        let place = Some(asked.whose.window).filter(|id| order.contains(id)).or(order.first().copied());
        (place == Some(window)).then_some(asked)
    }

    /// What the foot of the window `window` shows of a font that is being opened.
    pub(crate) fn opening_shown(&self, window: u64) -> Option<Shown> {
        let asked = self.opening_in(window)?;
        match SAY.saturating_sub(asked.began.elapsed()) {
            left if left.is_zero() || asked.asked_again => {
                self.ctx.request_repaint_after(LOOK);
                let said = format!("Opening {}", asked.name());
                Some(Shown { name: said, share: None, stops: true })
            }
            left => {
                self.ctx.request_repaint_after(left);
                None
            }
        }
    }

    /// Stops the opening the window `window` shows.
    pub(crate) fn stop_opening(&mut self, window: u64) {
        let Some(name) = self.opening_in(window).map(Asked::name) else { return };
        match self.openings.reading.as_mut().filter(|reading| !reading.stopped) {
            Some(reading) => reading.stopped = true,
            None => drop(self.openings.waiting.pop_front()),
        }
        let said = format!("Opening {name} stopped.");
        self.openings.stopped = said;
        self.window.say.clone_from(&self.openings.stopped);
        self.ctx.request_repaint();
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_kit::json;

    use super::*;

    fn until(app: &mut App, done: impl Fn(&App) -> bool) {
        let began = Instant::now();
        while !done(app) {
            assert!(began.elapsed() < Duration::from_secs(60), "it takes too long");
            std::thread::sleep(Duration::from_millis(5));
            app.end_openings();
        }
    }

    /// Asked for twice, one font opens; one that was stopped doesn't, and opens when it is asked for again.
    #[test]
    fn a_font_opened_beside_the_window_comes_once_or_not_at_all() {
        let folder = std::env::temp_dir().join(format!("glyphcraft-opening-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let paths = ["One", "Two"].map(|name| folder.join(format!("{name}.glyphcraft")));
        for path in &paths {
            let mut made = Session::with_document();
            made.execute("file.saveAs", &json!({ "path": path })).unwrap();
        }
        let [one, two] = paths.map(|path| json!({ "path": path }));
        let mut app = App::for_test();
        app.openings.patience = Some(Duration::ZERO);
        let whose = app.whose();
        assert!(app.open_beside(whose, &one) && app.open_beside(whose, &one));
        until(&mut app, |app| app.openings.is_empty());
        assert_eq!(app.session.documents().len(), 1);
        assert!(!app.open_beside(whose, &one), "it is open");
        assert!(app.open_beside(whose, &two));
        if let Some(reading) = app.openings.reading.as_mut() {
            reading.stopped = true;
            until(&mut app, |app| app.openings.is_empty());
            assert_eq!(app.session.documents().len(), 1);
            assert!(app.open_beside(whose, &two));
        }
        until(&mut app, |app| app.openings.is_empty());
        let ids: std::collections::BTreeSet<u64> = app.session.documents().iter().map(|doc| doc.id).collect();
        assert_eq!(ids.len(), 2, "each has a number of its own");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
