//! Trace Image: the numbers of Trace Pages for the scan behind a letter. The outline is worked out on a thread and lies over the
//! scan while one types; the font changes with the button, in the background.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use glyphcraft_kit::cx::Slow;
use glyphcraft_kit::engine::guard::catch_panic_in;
use glyphcraft_kit::engine::model::{Font, Layer, Shape};
use glyphcraft_kit::engine::traced_letter::{self, AssetStore, Bench, Known, Shared as OnBench, Source};
use glyphcraft_kit::engine::{BaseSession, EngineError, work};
use glyphcraft_kit::state::TracedOver;
use glyphcraft_kit::{Cx, Label, Ui, Value, json, plain, sentence};
use glyphcraft_widgets::blocks::{Tabs, line, turning_in_row};
use glyphcraft_widgets::fields::Cursor;
use glyphcraft_widgets::form;
use glyphcraft_widgets::traced_numbers::{CORNERS, FIELD, LEVEL, Number, OFFSET, SMALLEST_DOT, Shared, Shows, THRESHOLD, TOLERANCE, UPRIGHT};

use super::kinds::{EXISTING, FROM, IMAGE, Kind, Values};
use super::steps::{self, Step};
use super::{About, LOOKED_AT, Outcome, reason};

/// What the step of Undo is called, and the work at the foot of the window.
const NAME: &str = "Trace Image";
/// After this long a ring says that the scan is being read.
const SAY: Duration = Duration::from_millis(400);
const LOST: &str = "The scan could not be traced.";

/// What came of tracing one letter.
struct Seen {
    /// The letter was made from the average of several prints.
    averaged: bool,
    tolerance: Option<f64>,
    corners: f64,
    offset: f64,
    upright: Shared,
    level: Shared,
    prints: Option<usize>,
    outline: Result<Arc<Layer>, String>,
}

/// What is traced, and from which font.
#[derive(Clone, PartialEq)]
struct Ask {
    glyph: String,
    layer: String,
    params: Value,
    revision: u64,
}

impl Ask {
    fn is_for_the_same_ink(&self, other: &Ask) -> bool {
        (&self.glyph, &self.layer, self.params.get(FROM)) == (&other.glyph, &other.layer, other.params.get(FROM))
    }
}

struct Running {
    ask: Ask,
    token: Arc<work::Token>,
    made: Receiver<Option<Seen>>,
    since: Instant,
}

/// The letter in view, traced with the numbers of the window.
#[derive(Default)]
pub struct Trial {
    /// The files of the font, and what was read and drawn of it.
    at_hand: Rc<RefCell<Option<(Arc<dyn AssetStore>, Arc<Bench>)>>>,
    /// One at a time; what was asked for meanwhile comes after it.
    running: Option<Running>,
    /// What `seen` is the answer to.
    answered: Option<Ask>,
    seen: Option<Seen>,
    /// What is known of the letter until the first answer.
    before: Option<Known>,
    /// How many prints the average is of, once it was worked out.
    prints: Option<usize>,
    /// What lies over the scan.
    over: Option<Arc<Layer>>,
}

/// The letter whose outline is shown: the open one, else the first with a picture.
fn letter<'a>(cx: &Cx<'_>, about: &'a About, font: &Font) -> Option<&'a String> {
    let open = cx.tab().and_then(|tab| tab.open_letter());
    let has = |name: &&String| {
        let Some(glyph) = font.glyph(name) else { return false };
        glyph.layer(&about.layer).is_some_and(|layer| traced_letter::picture_of(glyph, layer, about.picture.as_deref()).is_some())
    };
    let open = open.and_then(|open| about.letters.iter().find(|name| *name == open));
    open.or_else(|| about.letters.iter().take(LOOKED_AT).find(has)).or(about.letters.first())
}

/// Whether the outline meets paths, so that there is a choice what becomes of them.
fn has_paths(font: &Font, about: &About, all: bool) -> bool {
    let layers = if all { about.masters.as_slice() } else { std::slice::from_ref(&about.layer) };
    let drawn =
        |name: &String| font.glyph(name).is_some_and(|glyph| layers.iter().filter_map(|id| glyph.layer(id)).any(|layer| !layer.shapes.is_empty()));
    about.letters.iter().take(LOOKED_AT).any(drawn)
}

fn trace(font: &Font, store: &dyn AssetStore, bench: &Bench, ask: &Ask) -> Option<Seen> {
    let failed = |why: String| Seen {
        averaged: false,
        tolerance: None,
        corners: 0.0,
        offset: 0.0,
        upright: Shared::None,
        level: Shared::None,
        prints: None,
        outline: Err(why),
    };
    let answer = match traced_letter::beside(&Source { font, store, bench }, &ask.params, &ask.glyph) {
        Ok(answer) => answer,
        Err(EngineError::Cancelled) => return None,
        Err(e) => return Some(failed(reason(&plain(&e)))),
    };
    let numbers = answer.numbers;
    let stems = |upright: bool, set: Option<f64>| match (set, &answer.found) {
        (Some(width), _) => Shared::One(width),
        (None, Ok(found)) => found.stems.iter().filter(|stem| stem.upright == upright).map(|stem| stem.width.round()).collect(),
        (None, Err(_)) => Shared::None,
    };
    let (upright, level) = (stems(true, numbers.upright), stems(false, numbers.level));
    let (prints, outline) = match answer.found {
        Ok(found) => {
            let under = font.glyph(&ask.glyph).and_then(|glyph| glyph.layer(&ask.layer))?;
            let mut layer = Layer::new(under.master.clone(), under.width);
            layer.id.clone_from(&under.id);
            layer.shapes = found.paths.into_iter().map(Shape::Path).collect();
            (found.prints, Ok(Arc::new(layer)))
        }
        Err(why) => (None, Err(reason(&sentence(&why.message())))),
    };
    let (tolerance, corners, offset) = (numbers.tolerance, numbers.corners, numbers.offset);
    Some(Seen { averaged: answer.averaged, tolerance, corners, offset, upright, level, prints, outline })
}

/// Does work on a thread of its own; the browser has none.
fn beside(work: impl FnOnce() + Send + 'static) {
    if cfg!(target_arch = "wasm32") {
        work();
    } else if let Err(e) = glyphcraft_kit::aside::thread("trace image").spawn(work) {
        log::warn!("no thread to trace on: {e}");
    }
}

impl Trial {
    /// Traces the letter as `values` say, unless that was done. `font` is the one without what the window tries in it.
    pub fn follow(&mut self, ui: &Ui, cx: &Cx<'_>, about: &About, (font, revision): (&Arc<Font>, u64), values: &Values) {
        self.take();
        if let Some(running) = &self.running {
            ui.ctx().request_repaint_after(SAY.saturating_sub(running.since.elapsed()).max(Duration::from_millis(30)));
        }
        let Some(glyph) = letter(cx, about, font) else { return };
        let mut params = Kind::Trace.command(values).1;
        params.insert("layer".to_owned(), json!(about.layer));
        if let Some(picture) = &about.picture {
            params.insert("picture".to_owned(), json!(picture));
        }
        let ask = Ask { glyph: glyph.clone(), layer: about.layer.clone(), params: Value::Object(params), revision };
        if self.seen.is_none() {
            self.before = traced_letter::before(font, &ask.params, glyph);
        }
        if let Some(running) = &self.running {
            // Reading pages again takes long, and serves other numbers as well.
            if !running.ask.is_for_the_same_ink(&ask) {
                running.token.cancel();
            }
            return;
        }
        if self.answered.as_ref() == Some(&ask) {
            return;
        }
        let Some((store, bench)) = self.at_hand.borrow().clone() else {
            let at_hand = Rc::clone(&self.at_hand);
            cx.look(move |session, _, _| {
                let store = session.assets();
                let Ok(doc) = session.doc_mut() else { return None };
                let kept = doc.ext::<OnBench>().map(|kept| Arc::clone(&kept.0));
                let bench = kept.unwrap_or_else(|| {
                    let new = Arc::<Bench>::default();
                    doc.set_ext(OnBench(Arc::clone(&new)));
                    new
                });
                *at_hand.borrow_mut() = Some((store, bench));
                None
            });
            ui.ctx().request_repaint();
            return;
        };
        let (send, made) = channel();
        let token = work::Token::new();
        self.running = Some(Running { ask: ask.clone(), token: Arc::clone(&token), made, since: Instant::now() });
        let font = Arc::clone(font);
        let (ctx, viewport) = (ui.ctx().clone(), ui.ctx().viewport_id());
        beside(move || {
            let seen = catch_panic_in(NAME, || work::with(token, None, || trace(&font, store.as_ref(), &bench, &ask)));
            if let Ok(seen) = seen {
                // The window can be closed by now.
                let _ = send.send(seen);
            }
            drop(send);
            ctx.request_repaint_of(viewport);
        });
    }

    fn take(&mut self) {
        let Some(running) = &self.running else { return };
        let seen = match running.made.try_recv() {
            Ok(seen) => seen,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Some(Seen {
                averaged: self.seen.as_ref().is_some_and(|seen| seen.averaged),
                tolerance: None,
                corners: 0.0,
                offset: 0.0,
                upright: Shared::None,
                level: Shared::None,
                prints: None,
                outline: Err(LOST.to_owned()),
            }),
        };
        let Some(Running { ask, .. }) = self.running.take() else { return };
        // One that was stopped has no answer.
        if let Some(seen) = seen {
            self.prints = seen.prints.or(self.prints);
            (self.seen, self.answered) = (Some(seen), Some(ask));
        }
    }

    /// Nothing is being worked out: what was read and drawn is at hand.
    pub fn is_settled(&self) -> bool {
        self.running.is_none() && self.answered.is_some()
    }

    /// The window closes.
    pub fn rest(&self) {
        self.stop();
        if let Some((_, bench)) = self.at_hand.borrow().as_ref() {
            bench.rest();
        }
    }

    /// Why the letter in view gives no outline.
    pub fn refused(&self) -> Option<&String> {
        self.seen.as_ref()?.outline.as_ref().err()
    }

    /// Lays the outline over the scan of the open letter, or with `on` false takes it away.
    pub fn lay(&mut self, cx: &Cx<'_>, doc: u64, on: bool) {
        let over = self.seen.as_ref().filter(|_| on).and_then(|seen| seen.outline.as_ref().ok()).cloned();
        let same = match (&over, &self.over) {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (one, other) => one.is_none() && other.is_none(),
        };
        if same {
            return;
        }
        self.over.clone_from(&over);
        let glyph = self.answered.as_ref().map(|ask| ask.glyph.clone()).unwrap_or_default();
        cx.desk(move |_, stand| stand.traced = over.map(|layer| TracedOver { doc, glyph, layer }));
    }

    /// Stops what is being worked out.
    fn stop(&self) {
        if let Some(running) = &self.running {
            running.token.cancel();
        }
    }

    /// The ring while a scan or the pages are being read.
    pub fn ring(&self, ui: &mut Ui) {
        if self.running.as_ref().is_some_and(|running| running.since.elapsed() >= SAY) {
            turning_in_row(ui);
        }
    }

    /// The rows of the window.
    pub fn rows(&self, ui: &mut Ui, values: &mut Values, font: &Font, about: &About, all: bool, cursor: &Cursor) {
        let (seen, before) = (self.seen.as_ref(), self.before.as_ref().filter(|_| self.seen.is_none()));
        if (seen.is_some_and(|seen| seen.averaged) || before.is_some_and(|before| before.averaged)) && self.prints != Some(1) {
            let average = self.prints.map_or_else(|| Label::from("Average"), |prints| glyphcraft_kit::fill!("Average of {prints}", prints));
            let names = [average, Label::from("This Image")];
            let now = usize::from(values.contains_key(FROM));
            if let Some(at) = form::row(ui, "From", |ui| Tabs::new("From", &names, now).fitted().show(ui)) {
                // The average is what Trace Pages made, and needs no word.
                if at == 1 {
                    values.insert(FROM, json!(IMAGE))
                } else {
                    values.remove(FROM)
                };
            }
        }
        let of = self.answered.as_ref().map(|ask| ask.glyph.as_str()).unwrap_or_default();
        let mut row = |ui: &mut Ui, number: &'static Number, now: Shared, cursor: Option<Cursor>| {
            let now = values.get(number.key).and_then(Value::as_f64).map_or(now, Shared::One);
            let shows = Shows { enabled: true, live: true, of, width: FIELD, cursor };
            match form::row(ui, number.label, |ui| number.show(ui, now, &shows)) {
                Some(Some(value)) => drop(values.insert(number.key, json!(value))),
                Some(None) => drop(values.remove(number.key)),
                None => {}
            }
        };
        let first = |number: &Number| Shared::One(Kind::Trace.number(&Values::new(), number.key));
        row(ui, &THRESHOLD, first(&THRESHOLD), Some(cursor.clone()));
        row(ui, &SMALLEST_DOT, first(&SMALLEST_DOT), None);
        line(ui);
        let known = |of: fn(&Seen) -> Shared| seen.filter(|seen| seen.tolerance.is_some()).map(of);
        let usual = |of: fn(&Known) -> Shared| before.map(of);
        let tolerance = known(|seen| seen.tolerance.map_or(Shared::None, Shared::One));
        let tolerance = tolerance.or_else(|| usual(|known| known.numbers.tolerance.map_or(Shared::None, Shared::One)));
        let corners = known(|seen| Shared::One(seen.corners)).or_else(|| usual(|known| Shared::One(known.numbers.corners)));
        let offset = known(|seen| Shared::One(seen.offset)).or_else(|| usual(|known| Shared::One(known.numbers.offset)));
        row(ui, &TOLERANCE, tolerance.unwrap_or(Shared::None), None);
        row(ui, &CORNERS, corners.unwrap_or_else(|| first(&CORNERS)), None);
        row(ui, &OFFSET, offset.unwrap_or_else(|| first(&OFFSET)), None);
        row(ui, &UPRIGHT, known(|seen| seen.upright).unwrap_or(Shared::None), None);
        row(ui, &LEVEL, known(|seen| seen.level).unwrap_or(Shared::None), None);
        if has_paths(font, about, all) {
            line(ui);
            let now = Kind::Trace.word(values, EXISTING);
            let words = super::kinds::EXISTING_PATHS;
            let labels = words.map(|(_, label, _)| label);
            let now = words.iter().position(|(word, ..)| *word == now).unwrap_or(0);
            if let Some((word, ..)) =
                form::row(ui, "Existing paths", |ui| Tabs::new("Existing paths", &labels, now).fitted().show(ui)).and_then(|at| words.get(at))
            {
                values.insert(EXISTING, json!(word));
            }
        }
    }
}

/// Runs `change` beside the window, as one step of Undo. Of Trace Image alone each master is a command of its own, so that one
/// whose scan is missing is left out and the others are traced.
pub fn go(cx: &Cx<'_>, ran: Vec<Step>, change: Value, about: &About, before: Arc<Font>) {
    let batches: Vec<Value> = match change.get("steps").and_then(Value::as_array).filter(|_| ran.len() == 1) {
        Some(steps) => {
            steps.iter().map(|step| json!({"label": change.get("label"), "steps": [step], "everyMaster": change.get("everyMaster")})).collect()
        }
        None => vec![change],
    };
    let run = move |session: &mut BaseSession| {
        // Rerun opens no window that would have made one.
        let doc = session.doc_mut()?;
        if doc.ext::<OnBench>().is_none() {
            doc.set_ext(OnBench(Arc::default()));
        }
        let done = run(session, &batches);
        if let Some(bench) = session.doc()?.ext::<OnBench>() {
            bench.0.rest();
        }
        done
    };
    let (letters, layer) = (about.letters.clone(), about.layer.clone());
    let name = steps::name(&ran);
    let slow = Slow { several: true, run: Box::new(run), ..Slow::new(name, "glyph.autotraceImage", Value::Null) };
    cx.slow(slow.then_ask(move |done, _| {
        Box::new(move |cx: &Cx<'_>| match done {
            Err(e) => cx.say(reason(&plain(&e))),
            Ok(answer) => cx.work(move |session, _, _| {
                steps::ran(session, &ran);
                let outcome = Outcome::read(&answer, &before, session, (&letters, &letters), &layer).ok()?;
                let failed = answer.get("failed").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
                let words: Vec<String> = outcome.sentences().into_iter().chain(failed.map(str::to_owned)).collect();
                (!words.is_empty()).then(|| words.join("\n"))
            }),
        })
    }));
}

fn run(session: &mut BaseSession, batches: &[Value]) -> Result<Value, EngineError> {
    let (mut results, mut failed) = (Vec::new(), Vec::new());
    let mut first = None;
    for batch in batches {
        match session.execute("command.batch", batch) {
            Ok(mut answer) => match answer.get_mut("results").map(Value::take) {
                Some(Value::Array(more)) => results.extend(more),
                _ => results.push(Value::Null),
            },
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => {
                failed.push(reason(&plain(&e)));
                first = first.or(Some(e));
            }
        }
    }
    match first {
        Some(e) if results.is_empty() => Err(e),
        _ => Ok(json!({"results": results, "failed": failed})),
    }
}
