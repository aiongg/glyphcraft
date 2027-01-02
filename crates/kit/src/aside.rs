//! Work that changes no font, such as an export: it runs on a copy of everything that is open, on a thread of its own, and one goes
//! on working meanwhile ([`Cx::aside`](crate::Cx::aside)). It writes all of its files or none. Its part shows how far it is; without that
//! part the foot of the window does.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use glyphcraft_engine::{EngineError, Session, work};

use crate::cx::Cx;
use crate::tongue::t;

/// After this long it is shown how far the work is.
pub const SAY: Duration = Duration::from_secs(1);
/// How long until a window looks again how far it is.
pub const LOOK: Duration = Duration::from_millis(60);

/// A thread for what otherwise runs on the main thread: with a stack like there, as what is nested in a file is read as deep.
pub fn thread(name: &str) -> std::thread::Builder {
    std::thread::Builder::new().name(name.to_owned()).stack_size(8 << 20)
}

/// How far the work is, and what stops it.
pub struct Watch {
    name: &'static str,
    token: Arc<work::Token>,
    done: AtomicU64,
    /// How many files there will be; 0 while nobody knows.
    of: AtomicU64,
    began: Instant,
    /// A part shows it, so that the foot of the window doesn't.
    in_part: AtomicBool,
    /// Somebody waits for it: it shows before its time.
    asked_for: AtomicBool,
    ended: AtomicBool,
}

impl Watch {
    /// `name`: what it does, as "Exporting".
    pub fn new(name: &'static str, of: usize) -> Arc<Watch> {
        Arc::new(Watch {
            name,
            token: work::Token::new(),
            done: AtomicU64::new(0),
            of: AtomicU64::new(of as u64),
            began: Instant::now(),
            in_part: AtomicBool::new(false),
            asked_for: AtomicBool::new(false),
            ended: AtomicBool::new(false),
        })
    }

    pub fn set_of(&self, of: usize) {
        self.of.store(of as u64, Ordering::Relaxed);
    }

    fn now(&self) -> (u64, u64) {
        let done = self.done.load(Ordering::Relaxed);
        (done, self.of.load(Ordering::Relaxed).max(done))
    }

    /// "Exporting 4 / 11", as it shows; a single file is not counted.
    pub fn words(&self) -> String {
        match self.now() {
            (_, 0 | 1) => t(self.name).to_owned(),
            (done, of) => format!("{} {done} / {of}", t(self.name)),
        }
    }

    /// From 0 to 1; `None` while the ring turns, until the first file is made.
    pub fn share(&self) -> Option<f32> {
        let (done, of) = self.now();
        (done > 0 && of > 1).then(|| (done as f32 / of as f32).min(0.97))
    }

    /// Whether it is shown, or how long until then.
    pub fn due(&self) -> Result<(), Duration> {
        match SAY.saturating_sub(self.began.elapsed()) {
            left if left.is_zero() || self.asked_for.load(Ordering::Relaxed) => Ok(()),
            left => Err(left),
        }
    }

    pub fn show_now(&self) {
        self.asked_for.store(true, Ordering::Relaxed);
    }

    /// Stops it; the files are as they were then. `false` when it is too late.
    pub fn stop(&self) -> bool {
        self.token.cancel()
    }

    /// Whether it can still be stopped.
    pub fn stops(&self) -> bool {
        !self.token.is_sealed() && !self.token.is_cancelled()
    }

    pub fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Relaxed)
    }

    pub fn is_in_part(&self) -> bool {
        self.in_part.load(Ordering::Relaxed)
    }
}

/// A part that shows work of its own. When the part is closed or goes, the foot of the window shows it.
pub struct InPart(Arc<Watch>);

impl InPart {
    pub fn new(watch: &Arc<Watch>) -> InPart {
        watch.in_part.store(true, Ordering::Relaxed);
        InPart(Arc::clone(watch))
    }

    /// The part is shown, or closed.
    pub fn show(&self, shown: bool) {
        self.0.in_part.store(shown, Ordering::Relaxed);
    }
}

impl std::ops::Deref for InPart {
    type Target = Watch;

    fn deref(&self) -> &Watch {
        &self.0
    }
}

impl Drop for InPart {
    fn drop(&mut self) {
        self.show(false);
    }
}

type Made = Box<dyn Any + Send>;

/// The work as the shell gets it.
pub struct Aside {
    pub watch: Arc<Watch>,
    run: Box<dyn FnOnce(&mut Session) -> Result<Made, EngineError> + Send>,
    then: Box<dyn FnOnce(&Cx<'_>, Result<Made, EngineError>)>,
}

/// What is done with the result, in the window the work was asked for in.
pub struct Then(Box<dyn FnOnce(&Cx<'_>, Result<Made, EngineError>)>);

/// The work for its thread.
pub struct Run {
    watch: Arc<Watch>,
    run: Box<dyn FnOnce(&mut Session) -> Result<Made, EngineError> + Send>,
}

/// What the work came to.
pub struct Ended(Result<Made, EngineError>);

impl Aside {
    pub fn new<R: Send + 'static>(
        watch: Arc<Watch>,
        run: impl FnOnce(&mut Session) -> Result<R, EngineError> + Send + 'static,
        then: impl FnOnce(&Cx<'_>, Result<R, EngineError>) + 'static,
    ) -> Aside {
        Aside {
            watch,
            run: Box::new(move |session| run(session).map(|made| Box::new(made) as Made)),
            then: Box::new(move |cx, done| then(cx, Ended(done).take())),
        }
    }

    pub fn split(self) -> (Run, Then) {
        (Run { watch: self.watch, run: self.run }, Then(self.then))
    }
}

impl Run {
    /// Does the work in `session`. Its files are all written at the end, or on the disk everything is as before.
    pub fn run(self, session: &mut Session) -> Ended {
        let Run { watch, run } = self;
        let far = Arc::clone(&watch);
        let report: work::Report = Rc::new(move |done, _, _| far.done.store(done, Ordering::Relaxed));
        let whole = || {
            let several = work::several();
            let made = work::or_cancelled(run(session))?;
            drop(several);
            // Before this a stop takes the files back; after it, it is too late.
            work::seal()?;
            Ok(made)
        };
        let done = work::with(Arc::clone(&watch.token), Some(report), || {
            glyphcraft_engine::guard::catch_panic_in(watch.name, || glyphcraft_engine::cmd::file_io::write_together(whole))
                .unwrap_or_else(|panic| Err(EngineError::Internal(format!("{} failed unexpectedly: {panic}", watch.name))))
        });
        Ended(done)
    }
}

impl Ended {
    pub fn failed(why: EngineError) -> Ended {
        Ended(Err(why))
    }

    pub fn is_done(&self) -> bool {
        self.0.is_ok()
    }

    /// What `run` of [`Aside::new`] gave.
    pub fn take<R: 'static>(self) -> Result<R, EngineError> {
        let lost = |_| EngineError::Internal("the result of the work was lost".to_owned());
        self.0.and_then(|made| made.downcast::<R>().map(|made| *made).map_err(lost))
    }
}

impl Then {
    pub fn tell(self, cx: &Cx<'_>, ended: Ended) {
        (self.0)(cx, ended.0);
    }
}

impl Watch {
    /// The shell has taken it over, and its result is told next.
    pub fn end(&self) {
        self.ended.store(true, Ordering::Relaxed);
    }
}
