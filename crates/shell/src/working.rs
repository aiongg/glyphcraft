//! Commands that run beside the window on a copy of the font ([`Cx::slow`]), and how far they and the saves are. Meanwhile the
//! font can be looked at. What would change it is refused without words, and the message at the foot of the window says why:
//! it comes at once then, and otherwise after a second. What is typed in a field waits for the command, and so do Save,
//! closing the font and quitting.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::{Duration, Instant};

use craft::host::Picked;
use glyphcraft_kit::cx::SlowThen;
use glyphcraft_kit::engine::beside::BesideEnded;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::{self, EngineError, work};
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Ask, Front, Slow, Value, list, plain};

use crate::app::App;
use crate::closing::Then;
use crate::files::{For, Whose};

/// So long the window waits for a command before it goes on without it. A short one then ends before the next click.
const HERE: Duration = Duration::from_millis(80);
/// After this long the foot of the window says what runs.
const SAY: Duration = Duration::from_secs(1);
/// How long until the window looks again how far the work is.
const LOOK: Duration = Duration::from_millis(60);
/// With more glyphs than this a command of [`ON_MANY`] runs beside the window.
const MANY: usize = 50;
/// Commands that change nothing but the glyphs they are given and what is made of those, in the font alone. One that keeps
/// something for the app, as Copy does, or opens a font would lose that on a copy.
const ON_MANY: [&str; 36] = [
    "glyph.addSmallCaps",
    "glyph.addSubSuperscripts",
    "glyph.decomposeGlyph",
    "glyph.duplicateGlyph",
    "glyph.removeGlyph",
    "glyph.resetAnchors",
    "glyph.resetAnchorsForAllMasters",
    "glyph.setAnchors",
    "glyph.setAnchorsForAllMasters",
    "glyph.updateGlyphInfo",
    "glyph.updateMetrics",
    "glyph.updateMetricsForAllMasters",
    "path.addExtremes",
    "path.addInflections",
    "path.addSelectionToBackground",
    "path.clearBackground",
    "path.clearLayer",
    "path.clearLayerForAllMasters",
    "path.convertToCubic",
    "path.convertToQuadratic",
    "path.correctPathDirection",
    "path.correctPathDirectionForAllMasters",
    "path.expandOutline",
    "path.expandOutlineForAllMasters",
    "path.forceExtremes",
    "path.removeOverlap",
    "path.removeOverlapForAllMasters",
    "path.reverseContours",
    "path.reverseContoursForAllMasters",
    "path.roundCoordinates",
    "path.roundCoordinatesForAllMasters",
    "path.selectionToBackground",
    "path.simplify",
    "path.swapWithBackground",
    "path.tidyUpPaths",
    "path.tidyUpPathsForAllMasters",
];
/// How much longer than the part that is counted the rest of a command takes, for the same share of the ring.
const AFTER: f64 = 1.25;

/// How far work on another thread is: units done, and those known of so far.
#[derive(Default)]
pub(crate) struct Far {
    done: AtomicU64,
    of: AtomicU64,
}

impl Far {
    pub fn report(self: &Arc<Far>) -> work::Report {
        let far = Arc::clone(self);
        Rc::new(move |done, of, _| {
            far.done.store(done, Ordering::Relaxed);
            far.of.store(of, Ordering::Relaxed);
        })
    }

    pub fn now(&self) -> (u64, u64) {
        (self.done.load(Ordering::Relaxed), self.of.load(Ordering::Relaxed))
    }
}

/// What the ring shows of it. It never goes back, also when more work turns up.
pub(crate) struct Ring {
    far: Arc<Far>,
    began: Instant,
    /// The share of the work that is counted, and when all of that was done.
    counted: f64,
    all: Option<Instant>,
    /// It was seen with a part of the units done. Work that counts all of them at once says nothing about its length.
    partly: bool,
    shown: f64,
    /// Somebody tried to change the font, or to leave: it shows before its time.
    asked_for: bool,
}

impl Ring {
    pub fn new(far: Arc<Far>, counted: f64) -> Ring {
        Ring { far, began: Instant::now(), counted: counted.clamp(0.0, 1.0), all: None, partly: false, shown: 0.0, asked_for: false }
    }

    /// Whether the foot of the window shows it, or how long until then.
    pub fn due(&self) -> Result<(), Duration> {
        match SAY.saturating_sub(self.began.elapsed()) {
            left if left.is_zero() || self.asked_for => Ok(()),
            left => Err(left),
        }
    }

    pub fn show_now(&mut self) {
        self.asked_for = true;
    }

    /// From 0 to 1; `None` while nobody knows.
    pub fn share(&mut self) -> Option<f32> {
        let (done, of) = self.far.now();
        self.partly |= done > 0 && done < of;
        if !self.partly {
            return None;
        }
        let part = (done as f64 / of as f64).clamp(0.0, 1.0);
        // The last report comes before the last unit is done.
        let share = if done.saturating_add(1) < of || self.counted >= 1.0 {
            part * self.counted
        } else {
            let all = *self.all.get_or_insert_with(Instant::now);
            let took = all.duration_since(self.began).as_secs_f64().max(0.5);
            self.counted + (1.0 - self.counted) * (all.elapsed().as_secs_f64() / (took * AFTER)).min(1.0)
        };
        self.shown = self.shown.max(share.min(0.97));
        Some(self.shown as f32)
    }
}

/// What the foot of a window shows of work under way.
pub(crate) struct Shown {
    pub name: String,
    pub share: Option<f32>,
    /// It can still be stopped.
    pub stops: bool,
}

/// What the app does with the answer of a command in the window in hand. Not called after a stop.
type Done = Box<dyn FnOnce(&mut App, Result<Value, EngineError>)>;

/// What is to run beside the window, as in [`Slow`].
struct Job {
    name: String,
    command: &'static str,
    several: bool,
    counted: f64,
    run: Box<dyn FnOnce(&mut engine::BaseSession) -> Result<Value, EngineError> + Send>,
}

/// Where a window was when something was asked for that is done later: what it selects belongs there.
#[derive(Clone)]
struct Place {
    front: Front,
    /// The letter open in that tab.
    letter: Option<String>,
}

struct Working {
    whose: Whose,
    place: Place,
    font: u64,
    name: String,
    ended: Receiver<BesideEnded>,
    token: Arc<work::Token>,
    ring: Ring,
    then: Done,
    /// The window in which it was stopped.
    stopped: Option<u64>,
}

/// What waits until the font can be changed again.
enum Later {
    /// What is left of a command that ended while something was dragged.
    Done {
        whose: Whose,
        place: Place,
        name: String,
        then: Done,
        done: Result<Value, EngineError>,
    },
    /// What was typed. With the letters it may be about, and the one of them the command changed.
    Typed {
        whose: Whose,
        place: Place,
        about: BTreeSet<String>,
        lost: Option<String>,
        ask: Ask,
    },
    /// A file that was chosen for a part.
    Picked {
        whose: Whose,
        picked: Picked,
        then: For,
    },
    Save {
        whose: Whose,
        command: &'static str,
        params: Value,
    },
}

impl Later {
    fn font(&self) -> Option<u64> {
        match self {
            Later::Done { whose, .. } | Later::Typed { whose, .. } | Later::Picked { whose, .. } | Later::Save { whose, .. } => whose.font,
        }
    }

    /// Notes whether a command that ended changed what was typed for.
    fn note_changes(&mut self, before: &Font, after: &Font) {
        if let Later::Typed { about, lost: lost @ None, .. } = self {
            let same = |name: &&String| match (before.glyph(name), after.glyph(name)) {
                (Some(old), Some(new)) => Arc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            };
            *lost = about.iter().find(|name| !same(name)).cloned();
        }
    }
}

/// The commands that run beside the windows, one for a font at most.
#[derive(Default)]
pub struct Works {
    running: Vec<Working>,
    later: Vec<Later>,
    /// Closing windows or the app, which waits for them, in order.
    leaving: Vec<Then>,
}

impl Works {
    /// The fonts a command works on.
    pub fn fonts(&self) -> Vec<u64> {
        self.running.iter().map(|work| work.font).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.running.is_empty() && self.later.is_empty()
    }

    /// How many commands run.
    pub fn count(&self) -> usize {
        self.running.len()
    }

    fn on(&mut self, font: u64) -> Option<&mut Working> {
        self.running.iter_mut().find(|work| work.font == font)
    }
}

/// Wakes the window when the thread ends, also by a panic.
struct Wake(egui::Context);

impl Drop for Wake {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

impl App {
    /// Whether a command works on a copy of the font `font`.
    pub(crate) fn is_busy(&self, font: Option<u64>) -> bool {
        font.is_some_and(|font| self.session.is_away(font))
    }

    /// Whether the part `id` stays closed: a dialog is about to change the font, and a command works on that.
    pub(crate) fn keeps_shut(&self, id: &str) -> bool {
        self.is_busy(self.window.font) && list::surface(id).is_some_and(|surface| surface.kind.asks())
    }

    /// Something was asked of a font a command works on: its message shows now.
    pub(crate) fn show_work(&mut self, font: Option<u64>) {
        if let Some(work) = font.and_then(|font| self.works.on(font)) {
            work.ring.show_now();
            self.ctx.request_repaint();
        }
    }

    /// Tells the parts of every window whether its font can be changed.
    fn mark_busy(&mut self) {
        let session = &self.session;
        for window in std::iter::once(&mut self.window).chain(&mut self.beside) {
            window.stand.busy = window.font.is_some_and(|font| session.is_away(font));
        }
    }

    /// Runs a command beside the window, on the font of the window in hand.
    pub(crate) fn begin_slow(&mut self, slow: Slow) {
        let Slow { name, command, several, counted, run, then } = slow;
        self.begin_work(Job { name, command, several, counted, run }, Box::new(|app, done| app.say_done(then, done)));
    }

    /// Runs the command `command` of the engine beside the window when `params` name so many glyphs that it can take long, and
    /// gives `then` the answer. `false` when it is to run as any other.
    pub(crate) fn begin_many(&mut self, command: &str, params: &Value, then: impl FnOnce(&mut App, Result<Value, EngineError>) + 'static) -> bool {
        let many = params.get("glyphs").and_then(Value::as_array).is_some_and(|glyphs| glyphs.len() > MANY);
        let Some(spec) = engine::find_command(command).filter(|spec| many && ON_MANY.contains(&spec.id)) else { return false };
        let (command, params) = (spec.id, params.clone());
        let run = Box::new(move |session: &mut engine::BaseSession| session.execute(command, &params));
        self.begin_work(Job { name: spec.label.to_owned(), command, several: false, counted: 1.0, run }, Box::new(then));
        true
    }

    fn begin_work(&mut self, job: Job, then: Done) {
        let (whose, place) = (self.whose(), self.place());
        let Some(font) = whose.font else { return };
        if self.is_busy(whose.font) {
            return self.show_work(whose.font);
        }
        if !self.work_here() {
            "Another font is being changed.".clone_into(&mut self.window.say);
            return;
        }
        // What was dragged until now is a step of its own.
        if self.held.is_some_and(|(held, _)| held == font) {
            self.end_held(false);
        }
        let Job { name, command, several, counted, run } = job;
        // The browser has no threads.
        if cfg!(target_arch = "wasm32") {
            let done = if several { self.session.one_step(&name, run) } else { run(&mut self.session) };
            return then(self, done);
        }
        let job = match timed("a command beside: the copy", || self.session.begin_beside(command)) {
            Ok(job) => job,
            Err(e) => {
                self.window.say = plain(&e);
                return;
            }
        };
        let (send, ended) = channel();
        let (token, far) = (work::Token::new(), Arc::new(Far::default()));
        let (cancel, told, wake) = (Arc::clone(&token), Arc::clone(&far), Wake(self.ctx.clone()));
        let step = name.clone();
        let run = move || {
            let _wake = wake;
            let done = work::with(cancel, Some(told.report()), || {
                job.run(several, |session| if several { session.one_step(&step, run) } else { run(session) })
            });
            // Nobody waits for it once the app ends.
            let _ = send.send(done);
        };
        if let Err(e) = std::thread::Builder::new().name("glyphcraft.command".to_owned()).spawn(run) {
            self.session.forget_beside(font);
            self.window.say = format!("{name} could not be started: {e}");
            return;
        }
        let work = Working { whose, place, font, name, ended, token, ring: Ring::new(far, counted), then, stopped: None };
        match work.ended.recv_timeout(HERE) {
            Ok(ended) => self.end_work(work, Some(ended)),
            Err(RecvTimeoutError::Disconnected) => self.end_work(work, None),
            Err(RecvTimeoutError::Timeout) => {
                self.works.running.push(work);
                self.mark_busy();
                self.ctx.request_repaint_after(SAY);
            }
        }
    }

    /// Does what is left of a command in the window in hand.
    fn say_done(&mut self, then: SlowThen, done: Result<Value, EngineError>) {
        match then {
            SlowThen::Say(then) => {
                let desk = self.desks.entry(self.window.font.unwrap_or(0)).or_default();
                if let Some(words) = then(done, desk, &mut self.window.stand) {
                    self.window.say = words;
                }
            }
            SlowThen::Ask(then) => {
                let then = then(done, &mut self.window.stand);
                self.with_cx(then);
            }
        }
    }

    /// Takes over what a command made. `None`: its thread left nothing.
    fn end_work(&mut self, work: Working, ended: Option<BesideEnded>) {
        let Working { whose, place, font, name, then, stopped, .. } = work;
        let before = self.doc_of(font).map(|doc| Arc::clone(&doc.font));
        let done = match ended {
            Some(ended) => timed("a command beside: taking it over", || self.session.end_beside(ended)),
            None => {
                self.session.forget_beside(font);
                Err(EngineError::Internal(format!("{name} failed")))
            }
        };
        if let (Some(before), Some(after)) = (before, self.doc_of(font).map(|doc| Arc::clone(&doc.font)))
            && !Arc::ptr_eq(&before, &after)
        {
            for later in self.works.later.iter_mut().filter(|later| later.font() == Some(font)) {
                later.note_changes(&before, &after);
            }
        }
        self.mark_busy();
        self.follow_changes();
        self.note_steps();
        if matches!(done, Err(EngineError::Cancelled)) {
            return self.say(stopped.unwrap_or(whose.window), format!("{name} stopped. Nothing changed."));
        }
        // It may go on to change the font, which a drag in another one would refuse.
        if self.session.interaction().is_some() {
            return self.works.later.insert(0, Later::Done { whose, place, name, then, done });
        }
        self.finish_work(whose, &place, &name, then, done);
    }

    fn finish_work(&mut self, whose: Whose, place: &Place, name: &str, then: Done, done: Result<Value, EngineError>) {
        let here = self.window.id;
        if self.window_for(whose).is_some_and(|window| self.turn_to(window)) {
            self.at_place(place, |app| app.act(name, |app| then(app, done)));
            self.turn_to(here);
        }
    }

    /// The window something was asked for in, or another one of the font when that was closed.
    fn window_for(&mut self, whose: Whose) -> Option<u64> {
        let there = self.window_mut(whose.window).is_some_and(|window| window.font == whose.font);
        if there { Some(whose.window) } else { self.window_of(whose.font?) }
    }

    fn place(&self) -> Place {
        let front = self.window.stand.front;
        Place { front, letter: self.desk_now().and_then(|desk| desk.front(front)).and_then(|tab| tab.open_letter()).map(str::to_owned) }
    }

    /// Does `act` as if the window in hand still showed `place`, and goes back to what it shows. The selection `act` leaves in
    /// a tab is about the letter that was open there: another letter keeps its own.
    fn at_place(&mut self, place: &Place, act: impl FnOnce(&mut App)) {
        let now = self.place();
        if now.front == place.front && now.letter == place.letter {
            return act(self);
        }
        let there = match place.front {
            Front::Tab(id) if self.desk_now().is_none_or(|desk| desk.tab(id).is_none()) => Front::Glyphs,
            front => front,
        };
        self.window.stand.front = there;
        let moved = self.place().letter != place.letter;
        let kept = match there {
            Front::Tab(id) if moved => self.desk_now().and_then(|desk| desk.tab(id)).map(|tab| (id, tab.selection.clone())),
            _ => None,
        };
        act(self);
        if let Some((id, selection)) = kept
            && let Some(tab) = self.desk().tab_mut(id)
        {
            tab.selection = selection;
        }
        if self.window.stand.front == there {
            self.window.stand.front = now.front;
        }
    }

    /// Takes over the commands that have ended, then does what waited for them.
    pub(crate) fn end_works(&mut self) {
        for window in std::iter::once(&mut self.window).chain(&mut self.beside) {
            window.typed_lately = window.typed_lately.saturating_sub(1);
        }
        while self.session.can_end_beside() {
            let ended = self.works.running.iter().enumerate().find_map(|(at, work)| match work.ended.try_recv() {
                Ok(ended) => Some((at, Some(ended))),
                Err(TryRecvError::Disconnected) => Some((at, None)),
                Err(TryRecvError::Empty) => None,
            });
            let Some((at, ended)) = ended else { break };
            let work = self.works.running.remove(at);
            self.end_work(work, ended);
        }
        self.do_later();
        self.mark_busy();
        // A question about a save that waited is answered first.
        let windows = self.windows.order.clone();
        self.works.leaving.retain(|then| !matches!(then, Then::Close(id) if !windows.contains(id)));
        let free = self.asking.is_empty() && !self.files.is_open() && !self.asks_to_leave();
        if let Some(at) = self.works.leaving.iter().position(|then| free && !self.waits_for_work(*then)) {
            let then = self.works.leaving.remove(at);
            self.leave(then);
        }
    }

    /// Does what waited for a font, in its order, once no command works on that any more.
    fn do_later(&mut self) {
        while self.session.can_end_beside() && self.session.interaction().is_none() {
            let Some(at) = self.works.later.iter().position(|later| !self.is_busy(later.font())) else { break };
            match self.works.later.remove(at) {
                Later::Save { whose, command, params } => self.file_command(whose, command, params),
                Later::Done { whose, place, name, then, done } => self.finish_work(whose, &place, &name, then, done),
                Later::Picked { whose, picked, then } => self.use_picked(whose, picked, then),
                Later::Typed { whose, place, lost, ask, .. } => self.take_typed(whose, &place, lost, ask),
            }
        }
    }

    /// Gives the font what was typed while a command worked on it, unless the command changed what it was typed for.
    fn take_typed(&mut self, whose: Whose, place: &Place, lost: Option<String>, ask: Ask) {
        let here = self.window.id;
        let Some(window) = self.window_for(whose) else { return };
        if let Some(name) = lost {
            return self.say(window, format!("“{name}” was changed meanwhile: what you typed was left out."));
        }
        if self.turn_to(window) {
            self.at_place(place, |app| app.act("what was typed", |app| app.carry_out_one(ask)));
            self.turn_to(here);
        }
    }

    /// Keeps the files chosen for a part until the font can be changed.
    pub(crate) fn wait_with_file(&mut self, whose: Whose, picked: Picked, then: For) {
        self.works.later.push(Later::Picked { whose, picked, then });
        self.show_work(whose.font);
    }

    /// Keeps `ask` for later when it may be what was typed in a field while a command works on the font; gives it back when it
    /// isn't. `waited`: one before it waits, so that it has to as well. `behind`: it was asked for together with the command
    /// that runs, to be done after it.
    pub(crate) fn wait_typed(&mut self, ask: Ask, waited: &mut bool, behind: bool) -> Option<Ask> {
        let typed = || self.window.typed_lately > 0 || crate::finishing::types_now(&self.ctx, &self.window.typing);
        if !self.is_busy(self.window.font) || (!behind && !typed()) {
            return Some(ask);
        }
        let edits = |command: &str| engine::find_command(command).is_some_and(|spec| spec.journal) && !engine::view_state::is_view_command(command);
        let waits = match &ask {
            Ask::Run(command, _) | Ask::Enter(_, command, _) => edits(command),
            Ask::Work(_) | Ask::WorkThen(_) | Ask::Slow(_) => true,
            Ask::Desk(_) => *waited,
            _ => false,
        };
        if !waits {
            return Some(ask);
        }
        *waited = true;
        let about = match &ask {
            _ if behind => BTreeSet::new(),
            Ask::Run(_, params) | Ask::Enter(_, _, params) => named(params),
            // What it is about can't be read: the letter one works in, or the glyphs that are selected.
            _ => self.read(|cx| match cx.tab().and_then(|tab| tab.open_letter()) {
                Some(letter) => BTreeSet::from([letter.to_owned()]),
                None => cx.stand.picked.iter().cloned().collect(),
            }),
        };
        let (whose, place) = (self.whose(), self.place());
        self.works.later.push(Later::Typed { whose, place, about, lost: None, ask });
        self.show_work(whose.font);
        None
    }

    /// Keeps a save for later while a command works on its font.
    pub(crate) fn wait_to_save(&mut self, whose: Whose, command: &'static str, params: &Value) -> bool {
        if !self.is_busy(whose.font) {
            return false;
        }
        let same = |later: &Later| matches!(later, Later::Save { whose: one, command: other, params: with } if one.font == whose.font && *other == command && with == params);
        if !self.works.later.iter().any(same) {
            self.works.later.push(Later::Save { whose, command, params: params.clone() });
        }
        self.show_work(whose.font);
        true
    }

    /// Whether `then` has to wait for a command.
    fn waits_for_work(&self, then: Then) -> bool {
        match then {
            Then::Quit => !self.works.is_empty(),
            Then::Revert(font) => self.is_busy(Some(font)),
            Then::Close(id) => {
                let font = self.all().find(|window| window.id == id).and_then(|window| window.font);
                font.is_some_and(|font| {
                    !self.shown_beside(font, id) && (self.is_busy(Some(font)) || self.works.later.iter().any(|later| later.font() == Some(font)))
                })
            }
        }
    }

    /// Lets `then` wait for the commands on the fonts it closes, whose messages show at once. `false` when there are none.
    pub(crate) fn leave_later(&mut self, then: Then) -> bool {
        if !self.waits_for_work(then) {
            return false;
        }
        let of = match then {
            Then::Quit => None,
            Then::Revert(font) => Some(font),
            Then::Close(id) => self.window_mut(id).and_then(|window| window.font),
        };
        for work in self.works.running.iter_mut().filter(|work| of.is_none_or(|font| work.font == font)) {
            work.ring.show_now();
        }
        // A font isn't taken back from under a command, nor after it: that would take its work, too.
        if !matches!(then, Then::Revert(_)) && !self.works.leaving.contains(&then) {
            self.works.leaving.push(then);
        }
        self.ctx.request_repaint();
        true
    }

    /// What the foot of a window of `font` shows: the command that runs on it, or else its save.
    pub(crate) fn under_way(&mut self, font: Option<u64>) -> Option<Shown> {
        let font = font?;
        let (ring, name, token) = match self.works.running.iter_mut().find(|work| work.font == font) {
            Some(work) => (&mut work.ring, work.name.clone(), &work.token),
            None => {
                let name = self.session.documents().iter().find(|doc| doc.id == font).map(engine::DocState::shown_name)?;
                let (ring, token) = self.saves.ring(font)?;
                (ring, format!("Saving {name}"), token)
            }
        };
        match ring.due() {
            Ok(()) => self.ctx.request_repaint_after(LOOK),
            Err(left) => {
                self.ctx.request_repaint_after(left);
                return None;
            }
        }
        Some(Shown { name, share: ring.share(), stops: !token.is_sealed() && !token.is_cancelled() })
    }

    /// Stops what runs on the font of the window in hand, as its foot shows it.
    pub(crate) fn stop_work(&mut self) {
        let window = self.window.id;
        let Some(font) = self.window.font else { return };
        match self.works.on(font) {
            Some(work) => {
                if work.token.cancel() {
                    work.stopped = Some(window);
                }
            }
            None => {
                self.saves.cancel(font, window);
            }
        }
        self.ctx.request_repaint();
    }
}

/// The glyphs the parameters of a command name.
fn named(params: &Value) -> BTreeSet<String> {
    let one = ["glyph", "name"].iter().filter_map(|key| params.get(key)?.as_str());
    let many = params.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
    one.chain(many).map(str::to_owned).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_kit::json;

    use super::*;

    /// A new font in a window, and a command on it that runs until the sender goes or is used.
    fn busy() -> (App, Whose, std::sync::mpsc::Sender<()>) {
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        let window = app.window_of(font).unwrap();
        assert!(app.turn_to(window));
        app.session.execute("glyph.addGlyphs", &json!({"text": "typed.one typed.two", "keepNames": true})).unwrap();
        app.follow_changes();
        let (go, wait) = channel::<()>();
        let slow = Slow::new("Slow", "glyph.newGlyph", Value::Null);
        let run = move |session: &mut engine::BaseSession| {
            let _ = wait.recv();
            session.execute("glyph.setNote", &json!({"glyph": "typed.two", "note": "made"}))?;
            session.execute("glyph.newGlyph", &json!({"name": "made"}))
        };
        app.begin_slow(Slow { several: true, run: Box::new(run), ..slow });
        assert!(app.is_busy(Some(font)));
        (app, Whose { window, font: Some(font) }, go)
    }

    fn finish(app: &mut App) {
        let began = Instant::now();
        while !app.works.is_empty() && began.elapsed() < Duration::from_secs(20) {
            app.end_works();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.works.is_empty(), "the command never ended");
    }

    fn note(app: &App, name: &str) -> String {
        app.session.font().unwrap().glyph(name).unwrap().info.note.clone()
    }

    /// What is typed while a command runs is in the font after it, and dropped with a message where the command changed the
    /// same glyph. A click is refused: nothing of it comes later.
    #[test]
    fn what_is_typed_during_a_command_waits_for_it() {
        let (mut app, _, go) = busy();
        let typed = |name: &str| Ask::Run("glyph.setNote", json!({"glyph": name, "note": "typed"}));
        let mut waited = false;
        let click = app.wait_typed(typed("typed.one"), &mut waited, false);
        app.act("a click", |app| app.carry_out_one(click.unwrap()));
        assert_eq!((note(&app, "typed.one"), app.works.later.len()), (String::new(), 0));

        app.window.typed_lately = crate::finishing::TYPED;
        let unicodes = Ask::Run("glyph.setUnicodes", json!({"glyphs": ["typed.one"], "unicodes": ["E000"]}));
        for ask in [typed("typed.one"), unicodes, typed("typed.two")] {
            assert!(app.wait_typed(ask, &mut waited, false).is_none());
        }
        go.send(()).unwrap();
        finish(&mut app);
        assert_eq!(note(&app, "typed.one"), "typed");
        assert_eq!(app.session.font().unwrap().glyph("typed.one").unwrap().unicodes.len(), 1, "the second of two for one glyph");
        assert_eq!(note(&app, "typed.two"), "made");
        assert!(app.window.say.contains("typed.two"), "{}", app.window.say);
    }

    /// Save and Quit wait for a command, also for one that is stopped: then the file has the font without it, and the app ends.
    #[test]
    fn save_and_quit_wait_for_a_command() {
        for stopped in [false, true] {
            let (mut app, whose, go) = busy();
            let path = std::env::temp_dir().join(format!("glyphcraft-working-{}-{stopped}.glyphcraft", std::process::id()));
            app.file_command(whose, "file.saveAs", json!({"path": path.to_string_lossy()}));
            app.leave(Then::Quit);
            assert!(!app.gone && !path.exists());
            if stopped {
                app.stop_work();
            }
            go.send(()).unwrap();
            let began = Instant::now();
            while !app.gone && began.elapsed() < Duration::from_secs(20) {
                app.end_works();
                app.end_saves();
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(app.gone, "the app stayed");
            let mut again = engine::Session::new();
            again.execute("file.open", &json!({"path": path})).unwrap();
            assert_eq!(again.font().unwrap().glyph("made").is_none(), stopped);
            std::fs::remove_file(path).unwrap();
        }
    }
}
