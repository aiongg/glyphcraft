//! Commands that run beside the window on a copy of the font ([`Cx::slow`]), and how far they and the saves are. Meanwhile the
//! font can be looked at. What would change it is refused without words, and the message at the foot of the window says why:
//! it comes at once then, and otherwise after a second. What is typed in a field waits for the command, and so do Save,
//! closing the font and quitting.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError, channel};
use std::time::{Duration, Instant};

use craft::host::Picked;
use glyphcraft_kit::cx::SlowThen;
use glyphcraft_kit::engine::beside::{About, BesideEnded};
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::{self, EngineError, work};
use glyphcraft_kit::part::Live;
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Ask, Front, Slow, Value, list, plain};

use crate::app::App;
use crate::closing::Then;
use crate::files::{For, Whose};

/// So long the window waits for a command before it goes on without it. A short one then ends before the next click.
pub(crate) const HERE: Duration = Duration::from_millis(80);
/// After this long the foot of the window says what runs.
const SAY: Duration = Duration::from_secs(1);
/// How long until the window looks again how far the work is.
const LOOK: Duration = Duration::from_millis(60);
/// Why a font can't be changed for the moment.
pub(crate) const ANOTHER: &str = "Another font is being changed.";
/// How long until a window that waits to close looks again whether it can.
const LEAVES: Duration = Duration::from_millis(200);
/// So many glyphs are named of those for which what was typed was left out.
const NAMED: usize = 3;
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
    /// Whose step of Undo a change was.
    work: AtWork,
}

/// The letter a change is made in, and those one came to it through ([`App::work_in_letter`]).
pub(crate) type AtWork = (Option<String>, Vec<String>);

/// What becomes of something asked for while a command works on the font.
enum Way {
    /// It is done now. The engine refuses it if it changes the font.
    Now(Ask),
    /// It was typed, and only the engine knows whether it changes the font: what it refuses is done after the command.
    Tries(Ask),
    /// It is done after the command.
    Waits,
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
    /// What was typed. With what it is about, and the one of that the command changed. `unknown`: nobody could tell yet what it
    /// is about ([`App::look_at_unknown`]).
    Typed {
        whose: Whose,
        place: Place,
        about: About,
        lost: Option<String>,
        unknown: bool,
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

    fn about(&self) -> Option<&About> {
        if let Later::Typed { about, .. } = self { Some(about) } else { None }
    }

    /// Notes whether a command that ended changed what was typed for.
    fn note_changes(&mut self, before: &Font, after: &Font) {
        if let Later::Typed { about, lost: lost @ None, .. } = self {
            *lost = about.changed(before, after);
        }
    }

    /// When its turn is. What was typed goes by the names one saw then: those it gives come after the rest. A save has all of it.
    fn turn(&self) -> u8 {
        match self {
            Later::Save { .. } => 2,
            Later::Typed { about, .. } if about.comes_last() => 1,
            _ => 0,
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
    /// Whose step a change is that waited, while it is done.
    pub(crate) at_work: Option<AtWork>,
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

    /// `then` is done after what it waits for, one after the other.
    pub(crate) fn leave_after(&mut self, then: Then) {
        if !self.leaving.contains(&then) {
            self.leaving.push(then);
        }
    }

    fn on(&mut self, font: u64) -> Option<&mut Working> {
        self.running.iter_mut().find(|work| work.font == font)
    }
}

/// Wakes the window when the thread ends, also by a panic.
pub(crate) struct Wake(pub egui::Context);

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
            window.stand.comes_again = false;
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
        let Some(spec) = on_many(command, params) else { return false };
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
            ANOTHER.clone_into(&mut self.window.say);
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
        if let Err(e) = glyphcraft_kit::aside::thread("glyphcraft.command").spawn(run) {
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
        let names = before.zip(self.doc_of(font).map(|doc| Arc::clone(&doc.font))).filter(|(before, after)| !Arc::ptr_eq(before, after));
        if let Some((before, after)) = &names {
            for later in self.works.later.iter_mut().filter(|later| later.font() == Some(font)) {
                later.note_changes(before, after);
            }
        }
        if let Some((before, after)) = &names {
            let ctx = self.ctx.clone();
            for window in std::iter::once(&mut self.window).chain(&mut self.beside).filter(|window| window.font == Some(font)) {
                window.typing.follow(&ctx, &window.stand.picked, before, after);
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
            self.works.later.insert(0, Later::Done { whose, place, name, then, done });
        } else {
            self.finish_work(whose, &place, &name, then, done);
        }
    }

    /// Tells of the texts that were lost in fields since the last call, as a command changed what they were for.
    fn tell_of_lost(&mut self) {
        let lost = |window: &mut crate::window::Window| window.typing.take_lost().into_iter().map(|names| (window.id, names)).collect::<Vec<_>>();
        let lost: Vec<(u64, Vec<String>)> = std::iter::once(&mut self.window).chain(&mut self.beside).flat_map(lost).collect();
        for (window, names) in lost {
            self.say_left_out(window, &names);
        }
    }

    /// Says that what was typed for these glyphs was left out, after what the window says already.
    fn say_left_out(&mut self, window: u64, names: &[String]) {
        let words = left_out(names);
        let before = self.window_mut(window).map(|window| std::mem::take(&mut window.say)).filter(|say| !say.is_empty());
        self.say(window, before.map_or(words.clone(), |before| format!("{before} {words}")));
    }

    fn finish_work(&mut self, whose: Whose, place: &Place, name: &str, then: Done, done: Result<Value, EngineError>) {
        let here = self.window.id;
        if self.window_for(whose).is_some_and(|window| self.turn_to(window)) {
            self.at_place(place, false, |app| app.act(name, |app| then(app, done)));
            self.turn_to(here);
        }
    }

    /// The window something was asked for in, or another one of the font when that was closed.
    pub(crate) fn window_for(&mut self, whose: Whose) -> Option<u64> {
        let there = self.window_mut(whose.window).is_some_and(|window| window.font == whose.font);
        if there { Some(whose.window) } else { self.window_of(whose.font?) }
    }

    fn place(&self) -> Place {
        let front = self.window.stand.front;
        let letter = self.desk_now().and_then(|desk| desk.front(front)).and_then(|tab| tab.open_letter()).map(str::to_owned);
        Place { front, letter, work: self.at_work() }
    }

    /// `place` with the name its letter has now: a command can rename the one that is open.
    fn renamed(&self, place: &Place) -> Place {
        let mut place = place.clone();
        let gone = |name: &String| self.doc().is_some_and(|doc| doc.font.glyph(name).is_none());
        if let Some(old) = place.letter.take_if(|name| gone(name)) {
            place.letter = self.desk_now().and_then(|desk| desk.front(place.front)).and_then(|tab| tab.open_letter()).map(str::to_owned);
            if place.work.0.as_ref() == Some(&old) {
                place.work.0.clone_from(&place.letter);
            }
        }
        place
    }

    /// Does `act` as if the window in hand still showed `place`, and goes back to what it shows. The selection `act` leaves in
    /// a tab is about the letter that was open there: another letter keeps its own. `stays`: a person who went on to another tab
    /// stays there, whatever `act` shows.
    fn at_place(&mut self, place: &Place, stays: bool, act: impl FnOnce(&mut App)) {
        let (now, place) = (self.place(), &self.renamed(place));
        let act = |app: &mut App| {
            app.works.at_work = Some(place.work.clone());
            act(app);
            app.works.at_work = None;
        };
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
        let is_there = |front: Front| match front {
            Front::Tab(id) => self.desk_now().is_some_and(|desk| desk.tab(id).is_some()),
            Front::Glyphs => true,
        };
        // A tab that `act` closed left its neighbour in front.
        let left = self.window.stand.front == there || !is_there(there) || (stays && now.front != there);
        if left && is_there(now.front) {
            self.window.stand.front = now.front;
        }
    }

    /// Takes over the commands that have ended, then does what waited for them.
    pub(crate) fn end_works(&mut self) {
        for window in std::iter::once(&mut self.window).chain(&mut self.beside) {
            window.typing.lately = window.typing.lately.saturating_sub(1);
        }
        self.look_at_unknown();
        // What the command changed is compared with what the work of the font is about: that has to be known.
        let unknown = |later: &Later| if let Later::Typed { unknown: true, whose, .. } = later { whose.font } else { None };
        let unknown: Vec<u64> = self.works.later.iter().filter_map(unknown).collect();
        while self.session.can_end_beside() {
            let running = self.works.running.iter().enumerate().filter(|(_, work)| !unknown.contains(&work.font));
            let ended = running.into_iter().find_map(|(at, work)| match work.ended.try_recv() {
                Ok(ended) => Some((at, Some(ended))),
                Err(TryRecvError::Disconnected) => Some((at, None)),
                Err(TryRecvError::Empty) => None,
            });
            let Some((at, ended)) = ended else { break };
            let work = self.works.running.remove(at);
            self.end_work(work, ended);
        }
        self.do_later();
        self.tell_of_lost();
        self.let_fields_go();
        self.mark_busy();
        // A question about a save that waited is answered first.
        let windows = self.windows.order.clone();
        self.works.leaving.retain(|then| !matches!(then, Then::Close(id) if !windows.contains(id)));
        let free = self.asking.is_empty() && !self.files.is_open() && !self.asks_to_leave() && self.finishing.is_none() && !self.saves.has_waiting();
        if let Some(at) = self.works.leaving.iter().position(|then| free && !self.waits_for_work(*then)) {
            let then = self.works.leaving.remove(at);
            self.leave(then);
        }
        if !unknown.is_empty() || !self.works.leaving.is_empty() || (self.works.running.is_empty() && !self.works.later.is_empty()) {
            self.ctx.request_repaint_after(LEAVES);
        }
    }

    /// Whether what was typed has to wait for a drag or a preview: one in any font keeps the engine, and a drag that changes the
    /// font step by step would take what comes in between into its own step of Undo.
    pub(crate) fn is_dragging(&self) -> bool {
        self.session.interaction().is_some() || self.held.is_some()
    }

    /// Whether a field of the font holds a text that is not entered yet, or may still give it. Such a text goes by the names one
    /// sees, and a field whose thing gets another name or goes away loses it.
    fn is_typed_in(&self, font: u64) -> bool {
        self.all().any(|window| window.font == Some(font) && (window.typing.lately > 0 || window.typing.has_draft(&self.ctx)))
    }

    /// What one wants to close or quit for doesn't wait for a field to be left: the fields let their texts go.
    fn let_fields_go(&mut self) {
        let waits = |app: &App, font: Option<u64>| font.is_some_and(|font| app.is_typed_in(font));
        if self.works.leaving.is_empty() || self.finishing.is_some() {
            return;
        }
        if self.works.later.iter().any(|later| later.turn() == 1 && !self.is_busy(later.font()) && waits(self, later.font())) {
            self.finish_first(crate::finishing::After::Nothing);
        }
    }

    /// Finds out what work is about that could not even be tried when it was asked for, as another font was being changed: the
    /// engine refuses it here as it does while a command works on the font, and says what it refused. What it refused keeps its
    /// place and is done at its turn; what changes no font is done here.
    fn look_at_unknown(&mut self) {
        while self.session.can_end_beside() && !self.is_dragging() {
            let Some(at) = self.works.later.iter().position(|later| matches!(later, Later::Typed { unknown: true, .. })) else { break };
            let Later::Typed { whose, place, ask, .. } = self.works.later.remove(at) else { break };
            let Ask::Work(work) = ask else { continue };
            let (here, kept) = (self.window.id, work.again());
            let Some(font) = whose.font.filter(|_| self.window_for(whose).is_some_and(|window| self.turn_to(window))) else { continue };
            let (before, free) = (self.works.later.len(), !self.is_busy(whose.font));
            if free {
                self.session.keep_away(font);
            }
            self.at_place(&place, true, |app| app.act("what was typed", |app| app.try_typed(Ask::Work(work), &mut false)));
            if free {
                self.session.forget_beside(font);
            }
            self.turn_to(here);
            // What wasn't refused is done.
            let Some(refused) = self.works.later.drain(before..).next() else { continue };
            let about = refused.about().cloned().unwrap_or_default();
            self.works.later.insert(at, Later::Typed { whose, place, about, lost: None, unknown: false, ask: Ask::Work(kept) });
        }
    }

    /// Does what waited for a font, each at its turn, once no command works on that any more. What gives a new name waits for a
    /// field that is typed in as well.
    ///
    /// A message stays that was there before, as it is about the command, unless what waited has something to say itself; and
    /// what was left out is said last, as nothing else tells of it.
    fn do_later(&mut self) {
        let mut lost: Vec<(u64, Vec<String>)> = Vec::new();
        while self.session.can_end_beside() && !self.is_dragging() {
            let typed_in = |later: &Later| later.turn() == 1 && later.font().is_some_and(|font| self.is_typed_in(font));
            let free = self.works.later.iter().enumerate().filter(|(_, later)| !self.is_busy(later.font()) && !typed_in(later));
            let Some(at) = free.min_by_key(|(_, later)| later.turn()).map(|(at, _)| at) else { break };
            let said: Vec<(u64, String)> = self.all().map(|window| (window.id, window.say.clone())).filter(|(_, say)| !say.is_empty()).collect();
            match self.works.later.remove(at) {
                Later::Save { whose, command, params } => self.file_command(whose, command, params),
                Later::Done { whose, place, name, then, done } => self.finish_work(whose, &place, &name, then, done),
                Later::Picked { whose, picked, then } => {
                    let window = self.window_for(whose).unwrap_or(whose.window);
                    self.use_picked(Whose { window, ..whose }, picked, then);
                }
                Later::Typed { whose, lost: Some(name), .. } => {
                    let Some(window) = self.window_for(whose) else { continue };
                    match lost.iter_mut().find(|(at, _)| *at == window) {
                        Some((_, names)) if names.contains(&name) => {}
                        Some((_, names)) => names.push(name),
                        None => lost.push((window, vec![name])),
                    }
                }
                Later::Typed { whose, place, ask, .. } => self.take_typed(whose, &place, ask),
            }
            for (window, words) in said {
                if let Some(window) = self.window_mut(window).filter(|window| window.say.is_empty()) {
                    window.say = words;
                }
            }
        }
        for (window, names) in lost {
            self.say_left_out(window, &names);
        }
    }

    /// Gives the font what was typed while a command worked on it.
    fn take_typed(&mut self, whose: Whose, place: &Place, ask: Ask) {
        let here = self.window.id;
        if self.window_for(whose).is_some_and(|window| self.turn_to(window)) {
            self.at_place(place, true, |app| app.act("what was typed", |app| app.carry_out_one(ask)));
            self.turn_to(here);
        }
    }

    /// Keeps the files chosen for a part until the font can be changed.
    pub(crate) fn wait_with_file(&mut self, whose: Whose, picked: Picked, then: For) {
        self.works.later.push(Later::Picked { whose, picked, then });
        self.show_work(whose.font);
    }

    /// Carries out what the parts of the window in hand asked for, in order.
    ///
    /// While a command works on the font, three things decide about each ask. Was it typed? [`Ask::Typed`] says so; of a command
    /// and of work it is known by the keys of the last frames. What was not typed is for the font as it is now. Would it change the
    /// font? The engine says it when it refuses it: then it waits for the command. What is it about? The glyphs and the pairs
    /// that its commands name, and those a typed ask says itself: when the command changed one of them, what was typed is left out.
    ///
    /// A drag and a preview hold up what was typed in the same way, and nothing else.
    pub(crate) fn carry_out(&mut self, asks: Vec<Ask>) {
        let (mut waited, free) = (false, !self.is_busy(self.window.font));
        for ask in asks {
            let (ask, tries) = match self.way(ask, &mut waited, free) {
                Way::Now(ask) => (ask, false),
                Way::Tries(ask) => (ask, true),
                Way::Waits => continue,
            };
            let name = match &ask {
                Ask::Run(command, _) | Ask::Enter(_, command, _) => (*command).to_owned(),
                Ask::Live(Live::Preview(command, _)) => command.clone(),
                Ask::Row(row) => row.clone(),
                _ => "a step of the window".to_owned(),
            };
            self.act(&name, |app| if tries { app.try_typed(ask, &mut waited) } else { app.carry_out_one(ask) });
        }
        // Hiding a shape is no change of the font: nothing else tells the window's copy, or asks for the next frame.
        if self.desk_now().is_some_and(|desk| desk.hidden != self.session.hidden_shapes) {
            self.desk();
            self.ctx.request_repaint();
        }
    }

    /// Whether what is asked for in this frame may be what was typed in a field of the window in hand.
    pub(crate) fn types(&self) -> bool {
        self.window.typing.lately > 0 || crate::finishing::types_now(&self.ctx, &self.window.typing.at)
    }

    /// What becomes of `ask`, which is kept here when it waits. `waited`: one before it waits, and what it does to the window may
    /// come from that. `behind`: it was asked for together with the command that runs, to be done after it.
    fn way(&mut self, ask: Ask, waited: &mut bool, behind: bool) -> Way {
        let (says, busy) = (matches!(ask, Ask::Typed(..)), self.is_busy(self.window.font));
        let (behind, follows) = (behind && busy, *waited && matches!(ask, Ask::Desk(_)));
        let changes = match &ask {
            Ask::Run(command, _) | Ask::Enter(_, command, _) => edits(command),
            Ask::Work(_) | Ask::WorkThen(_) | Ask::Typed(..) => true,
            _ => false,
        };
        if !busy && changes && (says || self.types()) && (self.is_dragging() || !self.work_here()) {
            return Way::Tries(ask);
        }
        if !(busy || follows) || (busy && !(behind || says || self.types())) {
            return Way::Now(ask);
        }
        if changes && !behind {
            return Way::Tries(ask);
        }
        if !changes && !matches!(ask, Ask::Slow(_)) && !follows {
            return Way::Now(ask);
        }
        *waited = true;
        // What follows a command is about what that made, and comes at its turn.
        let before = self.works.later.last().filter(|_| !behind && matches!(ask, Ask::Desk(_)));
        let about = before.and_then(Later::about).map(About::following).unwrap_or_default();
        self.wait_with_typed(about, ask);
        if !behind {
            self.show_work(self.window.font);
        }
        Way::Waits
    }

    fn wait_with_typed(&mut self, about: About, ask: Ask) {
        let (whose, place) = (self.whose(), self.place());
        self.works.later.push(Later::Typed { whose, place, about, lost: None, unknown: false, ask });
    }

    /// Does what was typed. When the engine refuses a part of it, the window is as before and all of it waits.
    fn try_typed(&mut self, ask: Ask, waited: &mut bool) {
        let (mut about, mut large) = (About::default(), false);
        let again = match &ask {
            Ask::Run(command, params) => {
                (about, large) = (About::of(command, params), on_many(command, params).is_some());
                Ask::Run(command, params.clone())
            }
            Ask::Enter(field, command, params) => {
                about = About::of(command, params);
                Ask::Enter(field.clone(), command, params.clone())
            }
            Ask::Work(work) => Ask::Work(work.again()),
            Ask::WorkThen(work) => Ask::WorkThen(work.again()),
            Ask::Typed(of, work) => {
                about = of.clone();
                Ask::Typed(of.clone(), work.again())
            }
            _ => return self.carry_out_one(ask),
        };
        // It can't even be tried while another font is being changed, and would run beside the window itself when it is large. What
        // says that it was typed always changes the font, and may begin an interaction of its own, which no count tells of.
        let there = self.work_here();
        if !there || large || (self.is_dragging() && matches!(again, Ask::Typed(..))) {
            *waited = true;
            self.show_work(self.window.font);
            let says_nothing = !there && matches!(again, Ask::Work(_));
            self.wait_with_typed(about, again);
            if let Some(Later::Typed { unknown, .. }) = self.works.later.last_mut() {
                *unknown = says_nothing;
            }
            return;
        }
        let refusals = |app: &App| (app.session.refused_away(), app.session.refused_held());
        let (font, refused) = (self.window.font.unwrap_or(0), refusals(self));
        let (desk, stand) = (self.desks.get(&font).cloned(), self.window.stand.clone());
        self.session.take_refused_about();
        self.window.stand.comes_again = true;
        let tried = match ask {
            // What follows it waits for itself.
            Ask::WorkThen(work) => self.work_then(work) && refusals(self) == refused,
            ask => {
                self.carry_out_one(ask);
                refusals(self) == refused
            }
        };
        self.window.stand.comes_again = false;
        if tried {
            return;
        }
        self.window.stand = stand;
        // The engine's words for it are about what it does now, and it is done later.
        self.window.say.clear();
        if let Some(desk) = desk {
            self.desks.insert(font, desk);
        }
        *waited = true;
        about.append(self.session.take_refused_about());
        self.wait_with_typed(about, again);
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
            Then::Quit => !self.works.is_empty() || self.aside.is_some(),
            Then::Revert(font) => self.is_busy(Some(font)),
            Then::Close(id) => {
                let font = self.all().find(|window| window.id == id).and_then(|window| window.font);
                font.is_some_and(|font| {
                    !self.shown_beside(font, id)
                        && (self.is_busy(Some(font))
                            || self.aside.as_ref().is_some_and(|aside| aside.is_of(font))
                            || self.works.later.iter().any(|later| later.font() == Some(font)))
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
        let mut runs = false;
        for work in self.works.running.iter_mut().filter(|work| of.is_none_or(|font| work.font == font)) {
            work.ring.show_now();
            runs = true;
        }
        if let Some(aside) = self.aside.as_ref().filter(|aside| of.is_none_or(|font| aside.is_of(font))) {
            aside.watch.show_now();
            runs = true;
        }
        // A font isn't taken back from under a command, nor after it: that would take its work, too.
        if !matches!(then, Then::Revert(_)) {
            self.works.leave_after(then);
        }
        // What waits for its font does so for a change that is shown in another one.
        if !runs && self.session.interaction().is_some() {
            ANOTHER.clone_into(&mut self.window.say);
        }
        self.ctx.request_repaint();
        true
    }

    /// What the foot of a window of `font` shows: the command that runs on it, or else its save, or else its export.
    pub(crate) fn under_way(&mut self, font: Option<u64>) -> Option<Shown> {
        let font = font?;
        let (ring, name, token) = match self.works.running.iter_mut().find(|work| work.font == font) {
            Some(work) => (&mut work.ring, work.name.clone(), &work.token),
            None => {
                let name = self.session.documents().iter().find(|doc| doc.id == font).map(engine::DocState::shown_name)?;
                let Some((ring, token)) = self.saves.ring(font) else {
                    let shown = self.aside.as_ref().and_then(|aside| aside.shown(font))?;
                    self.ctx.request_repaint_after(shown.as_ref().map_or_else(|left| *left, |_| LOOK));
                    return shown.ok();
                };
                let said = format!("Saving {name}");
                (ring, said, token)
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
                if self.saves.fonts().contains(&font) {
                    if self.saves.cancel(font, window) {
                        self.stay_after_save();
                    }
                } else if let Some(aside) = self.aside.as_ref().filter(|aside| aside.is_of(font)) {
                    aside.watch.stop();
                }
            }
        }
        self.ctx.request_repaint();
    }

    /// Closing a window or the app that only waited for saves is given up, as one of them was stopped or failed.
    pub(crate) fn stay_after_save(&mut self) {
        let mut leaving = std::mem::take(&mut self.works.leaving);
        leaving.retain(|then| self.waits_for_work(*then));
        self.works.leaving = leaving;
    }
}

/// Whether a command changes the font.
pub(crate) fn edits(command: &str) -> bool {
    engine::find_command(command).is_some_and(|spec| spec.journal) && !engine::view_state::is_view_command(command)
}

/// The command `command` when it is to run beside the window, as `params` name so many glyphs that it can take long.
fn on_many(command: &str, params: &Value) -> Option<&'static engine::CommandSpec> {
    let many = params.get("glyphs").and_then(Value::as_array).is_some_and(|glyphs| glyphs.len() > MANY);
    engine::find_command(command).filter(|spec| many && ON_MANY.contains(&spec.id))
}

/// That what was typed for these glyphs was left out; for none when it was about something else.
fn left_out(names: &[String]) -> String {
    if names.is_empty() {
        return "What you typed was left out: what it was for was changed meanwhile.".to_owned();
    }
    let (shown, more) = names.split_at_checked(NAMED).unwrap_or((names, &[]));
    let shown = shown.iter().map(|name| format!("“{name}”")).collect::<Vec<_>>().join(", ");
    match (names.len(), more.len()) {
        (1, _) => format!("{shown} was changed meanwhile: what you typed was left out."),
        (_, 0) => format!("{shown} were changed meanwhile: what you typed was left out."),
        (_, more) => format!("{shown} and {more} more were changed meanwhile: what you typed was left out."),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_kit::{Cx, json, scrub};

    use super::*;

    /// A new font in a window, and a command on it that runs until the sender goes or is used.
    fn busy() -> (App, Whose, std::sync::mpsc::Sender<()>) {
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        let window = app.window_of(font).unwrap();
        assert!(app.turn_to(window));
        app.session.execute("glyph.addGlyphs", &json!({"text": "before typed.one typed.two", "keepNames": true})).unwrap();
        app.follow_changes();
        let (go, wait) = channel::<()>();
        let slow = Slow::new("Slow", "glyph.newGlyph", Value::Null);
        let run = move |session: &mut engine::BaseSession| {
            let _ = wait.recv();
            session.execute("glyph.setNote", &json!({"glyphs": ["typed.two"], "note": "made"}))?;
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

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Out {
        Done,
        Waits,
        Refused,
    }

    fn typed(name: &str) -> Value {
        json!({"glyphs": [name], "note": "typed"})
    }

    /// Everything a part can ask for, and what becomes of it while a command works on the font: after typing, and after a click.
    const ASKS: [(&str, fn(&Cx<'_>), Out, Out); 12] = [
        ("a command", |cx| cx.run("glyph.setNote", typed("typed.one")), Out::Waits, Out::Refused),
        ("a field", |cx| cx.enter("note", "glyph.setNote", typed("typed.one")), Out::Waits, Out::Refused),
        ("work", |cx| cx.work(|s, _, _| s.execute("glyph.setNote", &typed("typed.one")).err().map(|e| plain(&e))), Out::Waits, Out::Refused),
        (
            "work of several commands",
            |cx| {
                cx.work(|s, _, stand| {
                    stand.picked.clear();
                    let both = |s: &mut engine::BaseSession| {
                        ["typed.one", "before"].iter().try_for_each(|name| s.execute("glyph.setNote", &typed(name)).map(|_| ()))
                    };
                    s.one_step("Both", both).err().map(|e| plain(&e))
                });
            },
            Out::Waits,
            Out::Refused,
        ),
        (
            "work with something after it",
            |cx| cx.work_then(|s, _, _| s.execute("glyph.setNote", &typed("typed.one")).is_ok(), |cx, done| cx.say(format!("done: {done}"))),
            Out::Waits,
            Out::Refused,
        ),
        (
            "what a field gives after a pause",
            |cx| cx.typed(About::glyphs(["typed.one"]), |s, _, _| s.begin("Typed").err().map(|e| plain(&e))),
            Out::Waits,
            Out::Waits,
        ),
        (
            "a setting",
            |cx| cx.work(|s, _, _| s.execute("settings.set", &json!({"id": "appearance.mode", "value": "dark"})).err().map(|e| plain(&e))),
            Out::Done,
            Out::Done,
        ),
        ("a question", |cx| cx.work(|s, _, _| s.font().is_err().then(String::new)), Out::Done, Out::Done),
        ("a look", |cx| cx.look(|s, _, _| s.font().is_err().then(String::new)), Out::Done, Out::Done),
        ("the pointer", |cx| cx.hand(|s, _, _| s.execute("glyph.setNote", &typed("typed.one")).err().map(|e| plain(&e))), Out::Refused, Out::Refused),
        ("a tab", |cx| cx.desk(|_, stand| stand.picked.clear()), Out::Done, Out::Done),
        ("a second slow command", |cx| cx.slow(Slow::new("Two", "glyph.setNote", typed("typed.one"))), Out::Waits, Out::Done),
    ];

    /// Each of them alone, and then each after each other one: what waits comes in its order, and nothing waits that the engine
    /// doesn't refuse.
    #[test]
    fn what_waits_for_a_command_is_what_was_typed_and_changes_the_font() {
        let (mut app, whose, go) = busy();
        let out = |app: &mut App, ask: fn(&Cx<'_>), types: bool| {
            app.window.typing.lately = if types { crate::finishing::TYPED } else { 0 };
            app.window.stand.picked = ["typed.one".to_owned()].into_iter().collect();
            let (refused, picked) = (app.session.refused_away(), app.window.stand.picked.clone());
            app.with_cx(ask);
            match app.works.later.pop() {
                Some(Later::Typed { about, .. }) => {
                    assert!(app.window.stand.picked == picked, "the window went on without the change");
                    (Out::Waits, Some(about))
                }
                Some(_) => panic!("something else waits"),
                None if app.session.refused_away() != refused => (Out::Refused, None),
                None => (Out::Done, None),
            }
        };
        app.with_cx(|cx| cx.run("settings.set", json!({"id": "appearance.mode", "value": "light"})));
        assert!(app.works.later.is_empty(), "a setting is no change of the font");
        for (name, ask, after_typing, after_click) in ASKS {
            let (typed, clicked) = (out(&mut app, ask, true), out(&mut app, ask, false));
            assert_eq!((typed.0, clicked.0), (after_typing, after_click), "{name}");
            let about = if name == "a second slow command" { About::default() } else { About::glyphs(["typed.one"]) };
            assert!([typed.1, clicked.1].into_iter().flatten().all(|one| one == about), "{name}");
            assert!(!app.window.say.starts_with("done") && !app.window.say.contains("running"), "{name}: {}", app.window.say);
        }
        for (first, one, out_one, _) in ASKS {
            for (second, two, out_two, _) in ASKS {
                app.window.typing.lately = crate::finishing::TYPED;
                app.with_cx(|cx| {
                    one(cx);
                    two(cx);
                });
                // What the first does to the window comes with it, and so does a change of the window after it.
                let follows = out_two == Out::Waits || (second == "a tab" && out_one == Out::Waits);
                let waits = usize::from(out_one == Out::Waits) + usize::from(follows);
                assert_eq!(app.works.later.len(), waits, "{first}, then {second}");
                app.works.later.clear();
            }
        }
        assert_eq!((note(&app, "typed.one"), app.window.id), (String::new(), whose.window));
        go.send(()).unwrap();
        finish(&mut app);
        assert_eq!(note(&app, "typed.one"), "");
    }

    /// What was typed is entered by the press that begins a drag on a number, in a frame of that drag. The numbers of the drag
    /// itself are refused.
    #[test]
    fn what_was_typed_before_a_drag_waits_and_the_drag_does_not() {
        let (mut app, _, go) = busy();
        app.window.typing.lately = crate::finishing::TYPED;
        for (name, ask, _, after_click) in ASKS.iter().take(6) {
            for (gave, waits) in [(false, 1), (true, usize::from(*after_click == Out::Waits))] {
                let asks = std::cell::RefCell::default();
                let none = glyphcraft_kit::Desk::default();
                ask(&Cx::new(app.doc(), &none, &app.window.stand, &app.letters, &asks, crate::dialog::given));
                app.carry_out_drag(scrub::Step { back: false, over: false, gave }, asks.into_inner());
                assert_eq!(app.works.later.len(), waits, "{name}, a number of the drag: {gave}");
                assert!(app.held.is_none() && app.session.interaction().is_none(), "{name}");
                app.works.later.clear();
            }
        }
        go.send(()).unwrap();
        finish(&mut app);
        assert_eq!(note(&app, "typed.one"), "");
    }

    /// What is typed while a command runs is in the font after it, in its order, and is left out with a message where the command
    /// changed the same glyph. What is done after that, a save too, leaves the message.
    #[test]
    fn what_is_typed_during_a_command_is_in_the_font_after_it() {
        let (mut app, whose, go) = busy();
        let path = std::env::temp_dir().join(format!("glyphcraft-typed-{}.glyphcraft", std::process::id()));
        app.window.typing.lately = crate::finishing::TYPED;
        app.with_cx(|cx| {
            cx.run("glyph.setNote", json!({"glyphs": ["typed.one"], "note": "first"}));
            cx.work(|s, _, _| s.execute("glyph.setNote", &typed("typed.two")).err().map(|e| plain(&e)));
            cx.run("command.batch", json!({"steps": [{"command": "glyph.setNote", "params": typed("typed.two")}]}));
            cx.work(|s, _, _| s.execute("glyph.setNote", &typed("typed.one")).err().map(|e| plain(&e)));
            cx.run("glyph.setUnicodes", json!({"glyphs": ["typed.one"], "unicodes": ["E000"]}));
        });
        app.file_command(whose, "file.saveAs", json!({"path": path.to_string_lossy()}));
        assert_eq!(app.works.later.len(), 6);
        go.send(()).unwrap();
        finish(&mut app);
        assert_eq!((note(&app, "typed.one"), note(&app, "typed.two")), ("typed".to_owned(), "made".to_owned()));
        assert_eq!(app.session.font().unwrap().glyph("typed.one").unwrap().unicodes.len(), 1);
        assert!(app.window.say.contains("“typed.two” was changed"), "{}", app.window.say);
        assert!(path.exists());
        std::fs::remove_file(path).unwrap();
    }

    /// The window shows the old name until the command ends: what is typed for that name after a new one was given still arrives.
    #[test]
    fn a_new_name_comes_after_what_was_typed_for_the_old_one() {
        let (mut app, _, go) = busy();
        app.window.typing.lately = crate::finishing::TYPED;
        app.with_cx(|cx| {
            cx.work(|s, _, _| s.execute("glyph.rename", &json!({"glyph": "typed.one", "newName": "renamed"})).err().map(|e| plain(&e)));
            cx.run("glyph.setNote", typed("typed.one"));
        });
        assert_eq!(app.works.later.len(), 2);
        go.send(()).unwrap();
        finish(&mut app);
        assert!(app.session.font().unwrap().glyph("typed.one").is_none());
        assert_eq!((note(&app, "renamed"), app.window.say.as_str()), ("typed".to_owned(), ""));
    }

    /// A text that stands in a field when the command ends goes by the old name: the new one waits until the field is left, and a
    /// save doesn't. Who wants to quit isn't kept waiting.
    #[test]
    fn a_new_name_waits_for_the_field_that_is_typed_in() {
        for quits in [false, true] {
            let (mut app, whose, go) = busy();
            app.window.typing.lately = crate::finishing::TYPED;
            app.with_cx(|cx| cx.run("glyph.rename", json!({"glyph": "typed.one", "newName": "renamed"})));
            app.window.typing.drafts = crate::finishing::draft_for_test("typed.one");
            go.send(()).unwrap();
            let began = Instant::now();
            while !app.works.running.is_empty() && began.elapsed() < Duration::from_secs(20) {
                app.end_works();
            }
            (0..10).for_each(|_| app.end_works());
            let there = |app: &App, name: &str| app.session.font().unwrap().glyph(name).is_some();
            assert!(there(&app, "typed.one") && there(&app, "made") && !app.is_busy(whose.font));
            if quits {
                app.window.typing.at.push(egui::ViewportId::ROOT);
                app.works.leave_after(Then::Quit);
                app.end_works();
                assert!(app.finishing.is_some(), "the field keeps its text");
            }
            app.with_cx(|cx| cx.run("glyph.setNote", typed("typed.one")));
            app.window.typing.drafts.clear();
            finish(&mut app);
            assert_eq!((there(&app, "typed.one"), note(&app, "renamed").as_str()), (false, "typed"));
        }
    }

    /// A command takes the name of a glyph away while a text for it stands in a field: the field loses it, and the window says so.
    #[test]
    fn a_command_that_takes_a_name_away_tells_of_the_text_in_a_field() {
        for types in [false, true] {
            let (mut app, whose, go) = busy();
            go.send(()).unwrap();
            finish(&mut app);
            let run = |session: &mut engine::BaseSession| {
                std::thread::sleep(HERE * 2);
                session.execute("glyph.rename", &json!({"glyph": "typed.one", "newName": "renamed"}))
            };
            app.begin_slow(Slow { run: Box::new(run), ..Slow::new("Slow", "glyph.rename", Value::Null) });
            assert!(app.is_busy(whose.font));
            app.window.typing.drafts = if types { crate::finishing::draft_for_test("typed.one") } else { Vec::new() };
            finish(&mut app);
            app.window.typing.no_fields_for_test();
            app.end_works();
            assert!(app.session.font().unwrap().glyph("renamed").is_some());
            assert_eq!(app.window.say.contains("“typed.one” was changed"), types, "{}", app.window.say);
        }
    }

    /// Two fonts, a change shown in one: a new name given in the other one still comes after what was typed for the old one.
    #[test]
    fn what_waits_for_another_font_keeps_its_turn() {
        let (mut app, whose, go) = busy();
        go.send(()).unwrap();
        finish(&mut app);
        app.session.execute("file.new", &json!({})).unwrap();
        app.settle();
        app.session.begin("Preview").unwrap();
        assert!(app.turn_to(whose.window));
        app.window.typing.lately = crate::finishing::TYPED;
        app.with_cx(|cx| {
            cx.work(|s, _, _| s.execute("glyph.rename", &json!({"glyph": "typed.one", "newName": "renamed"})).err().map(|e| plain(&e)));
            cx.run("glyph.setNote", typed("typed.one"));
        });
        assert_eq!(app.works.later.len(), 2);
        app.session.cancel().unwrap();
        finish(&mut app);
        assert!(app.turn_to(whose.window) && app.work_here());
        assert_eq!((app.session.font().unwrap().glyph("typed.one").is_none(), note(&app, "renamed").as_str()), (true, "typed"));
    }

    /// No command runs: what is typed while something is dragged or previewed in the same font is in the font after that, as a step
    /// of its own, also when the drag is given up.
    #[test]
    fn what_is_typed_during_a_drag_is_in_the_font_after_it() {
        for folds in [false, true] {
            let (mut app, whose, go) = busy();
            go.send(()).unwrap();
            finish(&mut app);
            let steps = app.session.undo_len();
            if folds {
                app.held = whose.font.map(|font| (font, steps));
            } else {
                app.session.begin("Drag").unwrap();
                app.session.preview("glyph.setNote", &json!({"glyphs": ["before"], "note": "dragged"})).unwrap();
            }
            app.with_cx(|cx| {
                cx.typed(About::glyphs(["typed.one"]), |s, _, _| s.execute("glyph.setNote", &typed("typed.one")).err().map(|e| plain(&e)))
            });
            app.end_works();
            assert_eq!((app.works.later.len(), note(&app, "typed.one").as_str(), app.window.say.as_str()), (1, "", ""));
            if folds {
                app.end_held(true);
            } else {
                app.window.typing.lately = crate::finishing::TYPED;
                app.with_cx(|cx| cx.run("glyph.setUnicodes", json!({"glyphs": ["typed.one"], "unicodes": ["E000"]})));
                assert_eq!((app.works.later.len(), app.window.say.as_str()), (2, ""));
                app.session.cancel().unwrap();
            }
            app.end_works();
            assert!(app.works.later.is_empty());
            assert_eq!((note(&app, "typed.one").as_str(), note(&app, "before").as_str()), ("typed", ""));
            assert_eq!(app.session.undo_len(), steps + if folds { 1 } else { 2 });
        }
    }

    /// The press on another number enters what was typed, a frame before the first number of the drag: both stay.
    #[test]
    fn what_was_typed_before_a_drag_is_a_step_of_its_own() {
        let (mut app, _, go) = busy();
        go.send(()).unwrap();
        finish(&mut app);
        let steps = app.session.undo_len();
        let mut frame = |gave: bool, over: bool, name: &'static str, text: &str| {
            let (asks, none) = (std::cell::RefCell::default(), glyphcraft_kit::Desk::default());
            Cx::new(app.doc(), &none, &app.window.stand, &app.letters, &asks, crate::dialog::given)
                .run("glyph.setNote", json!({"glyphs": [name], "note": text}));
            app.carry_out_drag(scrub::Step { back: !gave, over, gave }, asks.into_inner());
        };
        frame(false, false, "typed.one", "typed");
        frame(true, false, "before", "1");
        frame(true, true, "before", "2");
        assert_eq!((note(&app, "typed.one"), note(&app, "before")), ("typed".to_owned(), "2".to_owned()));
        assert_eq!(app.session.undo_len(), steps + 2);
    }

    /// Two windows that wait to close both close, though a field has the keys in each of them: also when the second is asked to while
    /// the first still waits for its field.
    #[test]
    fn windows_that_wait_to_close_all_close() {
        for at_once in [false, true] {
            let mut app = App::for_test();
            let mut windows = Vec::new();
            for _ in 0..2 {
                app.session.execute("file.new", &json!({})).unwrap();
                app.settle();
                let window = app.window_of(app.session.active().unwrap().id).unwrap();
                assert!(app.turn_to(window));
                app.window.typing.at.push(egui::ViewportId::ROOT);
                windows.push(window);
            }
            for window in &windows {
                assert!(app.turn_to(*window));
                if at_once { app.leave(Then::Close(*window)) } else { app.works.leave_after(Then::Close(*window)) }
            }
            for _ in 0..20 {
                app.end_works();
                app.finish_fields();
                app.settle();
            }
            assert!(app.works.leaving.is_empty());
            let open = app.windows.order.iter().filter(|window| windows.contains(window)).count();
            assert!(open == 0 || (app.gone && open == 1), "{open} stayed open, at once: {at_once}");
        }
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
