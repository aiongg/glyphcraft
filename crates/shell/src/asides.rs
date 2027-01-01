//! Work beside the windows that changes no font ([`glyphcraft_kit::aside`]), such as an export. Only one runs at a time. Fonts can be
//! changed, saved and closed like any others, but the window it was asked for in and the app stay open until it ends.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::Duration;

use glyphcraft_kit::aside::{Aside, Ended, Then as Told, Watch};
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::times::timed;

use crate::app::App;
use crate::files::Whose;
use crate::working::{HERE, Shown, Wake};

/// The longest wait for stopped work when the app ends.
const STOPS: Duration = Duration::from_secs(30);

pub(crate) struct Running {
    whose: Whose,
    pub watch: Arc<Watch>,
    ended: Receiver<(Session, Ended)>,
    then: Told,
}

impl Running {
    /// What the foot of a window of `font` shows of it.
    pub fn shown(&self, font: u64) -> Option<Result<Shown, Duration>> {
        if self.whose.font != Some(font) || self.watch.is_in_part() {
            return None;
        }
        let shown = || Shown { name: self.watch.words(), share: self.watch.share(), stops: self.watch.stops() };
        Some(self.watch.due().map(|()| shown()))
    }

    pub fn is_of(&self, font: u64) -> bool {
        self.whose.font == Some(font)
    }
}

impl App {
    pub(crate) fn begin_aside(&mut self, aside: Aside) {
        let whose = self.whose();
        let (watch, (run, then)) = (Arc::clone(&aside.watch), aside.split());
        // What was dragged until now is a step of its own.
        if self.held.is_some() {
            self.end_held(false);
        }
        // The browser has no threads.
        if cfg!(target_arch = "wasm32") {
            let ended = run.run(&mut self.session);
            watch.end();
            return self.with_cx(|cx| then.tell(cx, ended));
        }
        let copy = match &self.aside {
            Some(_) => Err(EngineError::Interaction("Another export is running. Try again when it is done.".to_owned())),
            // The copy would have the font as it was before the command.
            None if self.is_busy(whose.font) => {
                Err(EngineError::Interaction("A command is running on this font. Try again when it is done.".to_owned()))
            }
            None => timed("work aside: the copy", || self.session.for_export()),
        };
        let mut copy = match copy {
            Ok(copy) => copy,
            Err(e) => {
                watch.end();
                return self.with_cx(|cx| then.tell(cx, Ended::failed(e)));
            }
        };
        let (send, ended) = channel();
        let wake = Wake(self.ctx.clone());
        let run = move || {
            let _wake = wake;
            let ended = run.run(&mut copy);
            // Nobody waits for it once the app ends.
            let _ = send.send((copy, ended));
        };
        let began = std::thread::Builder::new().name("glyphcraft.aside".to_owned()).spawn(run);
        let running = Running { whose, watch, ended, then };
        if let Err(e) = began {
            return self.end_aside(running, None, Some(EngineError::Io(format!("it could not be started: {e}"))));
        }
        match running.ended.recv_timeout(HERE) {
            Ok(ended) => self.end_aside(running, Some(ended), None),
            Err(RecvTimeoutError::Disconnected) => self.end_aside(running, None, None),
            Err(RecvTimeoutError::Timeout) => {
                // What was said before is not about it.
                self.window.say.clear();
                self.aside = Some(running);
                self.ctx.request_repaint_after(glyphcraft_kit::aside::SAY);
            }
        }
    }

    /// Takes over the work that has ended, and tells its part.
    pub(crate) fn end_asides(&mut self) {
        if !self.session.can_end_beside() {
            return;
        }
        let ended = match self.aside.as_ref().map(|running| running.ended.try_recv()) {
            Some(Ok(ended)) => Some(ended),
            Some(Err(TryRecvError::Disconnected)) => None,
            Some(Err(TryRecvError::Empty)) | None => return,
        };
        if let Some(running) = self.aside.take() {
            self.end_aside(running, ended, None);
        }
    }

    /// The app ends, which people can't make happen while the work runs, but an agent that closes the font can: it is stopped, and
    /// its files are as they were before or all written.
    pub(crate) fn stop_aside(&mut self) {
        if let Some(running) = self.aside.take() {
            running.watch.stop();
            if running.ended.recv_timeout(STOPS).is_err_and(|e| e == RecvTimeoutError::Timeout) {
                log::warn!("the app ended while files were being written");
            }
        }
    }

    fn end_aside(&mut self, running: Running, ended: Option<(Session, Ended)>, why: Option<EngineError>) {
        let Running { whose, watch, then, .. } = running;
        let (ended, warning) = match ended {
            Some((copy, ended)) => {
                let warning = self.session.end_export(copy, ended.is_done());
                (ended, warning)
            }
            None => (Ended::failed(why.unwrap_or_else(|| EngineError::Internal("the work ended without a result".to_owned()))), None),
        };
        let here = self.window.id;
        // Without a window of its font, as an agent closed that, it is told in this one.
        let turned = self.window_for(whose).is_some_and(|window| self.turn_to(window));
        self.with_cx(|cx| then.tell(cx, ended));
        if let Some(warning) = warning.filter(|_| self.window.say.is_empty()) {
            self.window.say = warning;
        }
        if turned {
            self.turn_to(here);
        }
        watch.end();
        self.ctx.request_repaint();
    }
}
