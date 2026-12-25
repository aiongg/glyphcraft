//! Work of Release on threads of its own: an export of a large font takes minutes, a check of one seconds, and the
//! window goes on meanwhile. Each job works on the font as it was when the job began ([`Session::detached`]).

use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_engine::file_access::{self, Scope};
use glyphcraft_engine::work::{self, Token};
use glyphcraft_engine::{Session, guard};
use serde_json::Value;

use crate::app::GlyphCraftApp;
use crate::places::PlaceCx;

/// How long the font stands still before a changed question is asked again, in seconds.
const PAUSE: f64 = 0.5;

/// How far a job is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// Commands that are done, of so many.
    pub step: usize,
    pub steps: usize,
    /// How far the command under way is, in its own count.
    pub done: u64,
    pub total: u64,
    /// What it did last.
    pub what: String,
}

impl Progress {
    /// The part that is done, from 0 to 1.
    pub fn part(&self) -> f32 {
        let within = if self.total == 0 { 0.0 } else { (self.done as f32 / self.total as f32).clamp(0.0, 1.0) };
        ((self.step as f32 + within) / self.steps.max(1) as f32).clamp(0.0, 1.0)
    }
}

struct Shared {
    progress: Progress,
    /// Stops the command under way.
    token: Arc<Token>,
    stopped: bool,
}

/// What a job and the window share while it runs.
#[derive(Clone)]
pub struct Desk {
    shared: Arc<Mutex<Shared>>,
    wake: Option<egui::Context>,
}

impl Desk {
    fn with<T>(&self, f: impl FnOnce(&mut Shared) -> T) -> T {
        f(&mut self.shared.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn wake(&self) {
        if let Some(ctx) = &self.wake {
            ctx.request_repaint();
        }
    }

    /// A desk no window looks at.
    pub fn alone() -> Desk {
        let shared = Shared { progress: Progress::default(), token: Token::new(), stopped: false };
        Desk { shared: Arc::new(Mutex::new(shared)), wake: None }
    }

    pub fn progress(&self) -> Progress {
        self.with(|s| s.progress.clone())
    }

    pub fn stopped(&self) -> bool {
        self.with(|s| s.stopped)
    }

    /// Stops the command under way where it can, and those that would follow.
    pub fn stop(&self) {
        self.with(|s| {
            s.stopped = true;
            s.token.cancel();
        });
    }

    /// Says that command `step` of `steps` begins.
    pub fn begin(&self, step: usize, steps: usize) {
        self.with(|s| s.progress = Progress { step, steps, ..Progress::default() });
        self.wake();
    }

    /// Runs a command that can be stopped and says how far it is.
    pub fn run(&self, session: &mut Session, id: &str, params: &Value) -> Result<Value, String> {
        let token = Token::new();
        let goes = self.with(|s| {
            s.token = Arc::clone(&token);
            !s.stopped
        });
        if !goes {
            return Err(String::new());
        }
        let desk = self.clone();
        let report: work::Report = Rc::new(move |done: u64, total: u64, what: &str| {
            desk.with(|s| {
                s.progress.done = done;
                s.progress.total = total;
                s.progress.what = what.chars().take(80).collect();
            });
            desk.wake();
        });
        work::with(token, Some(report), || session.execute(id, params)).map_err(|e| e.to_string())
    }
}

/// A job under way.
pub struct Running<R> {
    pub desk: Desk,
    landing: Arc<Mutex<Option<Result<R, String>>>>,
}

impl<R: Send + 'static> Running<R> {
    /// Starts `job` on the font as it is now. `None` without a font.
    pub fn start(cx: &mut PlaceCx<'_>, name: &str, job: impl FnOnce(&mut Session, &Desk) -> R + Send + 'static) -> Option<Running<R>> {
        let app = cx.old_window();
        let doc = app.session.active()?.id;
        Running::on(app, doc, name, job)
    }

    /// Starts `job` on the font of the open document `doc`, which need not be the one that shows. A job that a request
    /// asked for reads and writes inside the automation roots, as the request does, whoever acts while it runs.
    pub fn on(app: &GlyphCraftApp, doc: u64, name: &str, job: impl FnOnce(&mut Session, &Desk) -> R + Send + 'static) -> Option<Running<R>> {
        Running::under(app, doc, name, file_access::scope(), job)
    }

    fn under(
        app: &GlyphCraftApp,
        doc: u64,
        name: &str,
        scope: Scope,
        job: impl FnOnce(&mut Session, &Desk) -> R + Send + 'static,
    ) -> Option<Running<R>> {
        let away = app.session.detached_from(doc).ok()?;
        let shared = Shared { progress: Progress::default(), token: Token::new(), stopped: false };
        let desk = Desk { shared: Arc::new(Mutex::new(shared)), wake: app.window.clone() };
        let landing = Arc::new(Mutex::new(None));
        let (there, out) = (desk.clone(), Arc::clone(&landing));
        let run = move || {
            let made = guard::catch_panic(|| {
                let mut session = away.session();
                job(&mut session, &there)
            });
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(made);
            there.wake();
        };
        scope.run(|| crate::jobs::spawn(&app.host, name, run));
        Some(Running { desk, landing })
    }

    /// Work that is over and made `made`.
    pub fn over(made: R) -> Running<R> {
        Running { desk: Desk::alone(), landing: Arc::new(Mutex::new(Some(Ok(made)))) }
    }

    /// Work that ends once the second part is called with what it made.
    #[cfg(test)]
    pub fn held() -> (Running<R>, impl FnOnce(R)) {
        let landing = Arc::new(Mutex::new(None));
        let there = Arc::clone(&landing);
        let land = move |made: R| *there.lock().unwrap_or_else(PoisonError::into_inner) = Some(Ok(made));
        (Running { desk: Desk::alone(), landing }, land)
    }

    /// What it made, once it ended.
    pub fn take(&self) -> Option<Result<R, String>> {
        self.landing.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// An answer worked out on a thread of its own, and again whenever its question `K` changes. The work ends with it. While
/// the control channel has automation roots, it reads only inside them, for the person too.
pub struct Checked<K, R> {
    job: Option<(K, Running<R>)>,
    known: Option<(K, Result<R, String>)>,
    /// The question last asked for, and since when.
    seen: Option<(K, f64)>,
}

impl<K, R> Default for Checked<K, R> {
    fn default() -> Self {
        Checked { job: None, known: None, seen: None }
    }
}

impl<K, R> Drop for Checked<K, R> {
    fn drop(&mut self) {
        self.halt(|_| true);
    }
}

impl<K, R> Checked<K, R> {
    /// Stops the work on a question that is `over`. What it still makes is no answer.
    pub fn halt(&self, over: impl FnOnce(&K) -> bool) {
        if let Some((of, running)) = &self.job
            && over(of)
        {
            running.desk.stop();
        }
    }
}

impl<K: Clone + PartialEq, R: Send + 'static> Checked<K, R> {
    /// Takes the answer that came and asks again when `key` is another question. Call it in every pass that shows the
    /// answer.
    pub fn keep(
        &mut self,
        cx: &mut PlaceCx<'_>,
        ctx: &egui::Context,
        key: &K,
        name: &str,
        job: impl FnOnce(&mut Session, &Desk) -> R + Send + 'static,
    ) {
        self.keep_in(cx.old_window(), ctx, key, name, job);
    }

    /// [`Checked::keep`] outside a place.
    pub fn keep_in(
        &mut self,
        app: &GlyphCraftApp,
        ctx: &egui::Context,
        key: &K,
        name: &str,
        job: impl FnOnce(&mut Session, &Desk) -> R + Send + 'static,
    ) {
        if let Some((of, running)) = self.job.take() {
            if of != *key {
                running.desk.stop();
            }
            match running.take() {
                Some(out) if of == *key && !running.desk.stopped() => self.known = Some((of, out)),
                Some(_) => {}
                None => {
                    self.job = Some((of, running));
                    return;
                }
            }
        }
        if self.fresh(key) {
            return;
        }
        let now = app.window.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
        let since = match &self.seen {
            Some((seen, since)) if seen == key => *since,
            _ => {
                self.seen = Some((key.clone(), now));
                now
            }
        };
        // The first answer comes at once.
        let wait = if self.known.is_some() { PAUSE - (now - since) } else { 0.0 };
        if wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        // A request sees the answer in the window, whoever's input this pass carries: it is worked out inside the
        // automation roots.
        let scope = app.control.own_scope();
        let running = app.session.active().map(|doc| doc.id).and_then(|doc| Running::under(app, doc, name, scope, job));
        self.job = running.map(|running| (key.clone(), running));
    }

    /// Whether the answer is the one to `key`.
    pub fn fresh(&self, key: &K) -> bool {
        self.known.as_ref().is_some_and(|(of, _)| of == key)
    }

    /// How far the work on the next answer is, while there is any.
    pub fn progress(&self) -> Option<Progress> {
        self.job.as_ref().filter(|(_, running)| !running.desk.stopped()).map(|(_, running)| running.desk.progress())
    }

    /// The last answer, which may be the one to the question before.
    pub fn last(&self) -> Option<&R> {
        self.known().map(|(_, out)| out)
    }

    /// The last answer with its question.
    pub fn known(&self) -> Option<(&K, &R)> {
        self.known.as_ref().and_then(|(of, out)| Some((of, out.as_ref().ok()?)))
    }

    /// Why there is no answer.
    pub fn failure(&self) -> Option<&str> {
        self.known.as_ref().and_then(|(_, out)| out.as_ref().err()).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Work on `key` that nothing does.
    fn under_way(key: u8) -> Checked<u8, ()> {
        let running = Running { desk: Desk::alone(), landing: Arc::new(Mutex::new(None)) };
        Checked { job: Some((key, running)), known: None, seen: None }
    }

    #[test]
    fn only_work_on_a_question_that_is_over_stops_and_all_of_it_with_the_answer() {
        let work = under_way(1);
        let desk = work.job.as_ref().unwrap().1.desk.clone();
        work.halt(|key| *key != 1);
        assert!(!desk.stopped() && work.progress().is_some());
        work.halt(|key| *key != 2);
        assert!(desk.stopped() && work.progress().is_none());
        let work = under_way(1);
        let desk = work.job.as_ref().unwrap().1.desk.clone();
        drop(work);
        assert!(desk.stopped());
    }

    #[test]
    fn the_part_done_counts_commands_and_what_is_done_of_the_one_under_way() {
        let at = |step, steps, done, total| Progress { step, steps, done, total, what: String::new() }.part();
        assert_eq!([at(0, 0, 0, 0), at(1, 2, 0, 0), at(1, 2, 1, 2), at(2, 2, 9, 3)], [0.0, 0.5, 0.75, 1.0]);
    }
}
