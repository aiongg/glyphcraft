//! 23.2.16 Create Composite: how far the work is when it builds many glyphs. It goes on beside the window, on a copy of the
//! font; the font gets what was built in one step at the end.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use egui::{Label, RichText, Sense, vec2};
use glyphcraft_kit::dialog::QUESTION;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::engine::work::{self, Token};
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::look::size;
use glyphcraft_kit::state::Question;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, plain};
use glyphcraft_widgets::blocks::grouped;
use glyphcraft_widgets::composite::{COMMAND, PROGRESS, built};

/// How long until the window looks again how far the work is.
const LOOK: Duration = Duration::from_millis(60);
/// The name of the step, that of the command for all masters.
const STEP: &str = "Create Composite (all masters)";

/// The share of the bar for the glyphs as they are counted. The rest is the step that takes them into the font, which isn't
/// counted and takes about a quarter longer.
const COUNTED: f64 = 0.45;
const AFTER: f64 = 1.25;

/// The font with the glyphs built, and the answer of the command.
type Worked = Result<(Arc<Font>, Value), EngineError>;

/// The glyphs built so far, and how many there are.
#[derive(Default)]
struct Far {
    done: AtomicU64,
    of: AtomicU64,
}

/// The work under way. It ends when this is dropped.
struct Running {
    /// The font, and the state of it that is worked on.
    id: u64,
    was: Arc<Font>,
    token: Arc<Token>,
    far: Arc<Far>,
    result: Receiver<Worked>,
    /// When it began, and when the last glyph was counted, in seconds of the window.
    since: Option<f64>,
    counted: Option<f64>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.token.cancel();
    }
}

impl Running {
    fn begin(session: &Session, question: Question) -> Result<Running, String> {
        let doc = session.active().ok_or_else(|| plain(&EngineError::NoDocument))?;
        let (id, was) = (doc.id, Arc::clone(&doc.font));
        let away = session.detached().map_err(|e| plain(&e))?;
        let (token, far) = (Token::new(), Arc::new(Far::default()));
        let (send, result) = channel();
        let (cancel, tell) = (Arc::clone(&token), Arc::clone(&far));
        let work = move || {
            let mut copy = Session::from(away.session());
            let report: work::Report = Rc::new(move |done, of, _| {
                tell.done.store(done, Ordering::Relaxed);
                tell.of.store(of, Ordering::Relaxed);
            });
            let answer = work::with(cancel, Some(report), || copy.execute(question.command, &question.params));
            let made = copy.active().map(|doc| Arc::clone(&doc.font)).ok_or(EngineError::NoDocument);
            // Nobody waits for it once the dialog is closed.
            let _ = send.send(answer.and_then(|answer| Ok((made?, answer))));
        };
        std::thread::Builder::new().name("create composite".to_owned()).spawn(work).map_err(|e| e.to_string())?;
        Ok(Running { id, was, token, far, result, since: None, counted: None })
    }
}

#[derive(Default)]
pub struct Progress {
    begun: bool,
    running: Rc<RefCell<Option<Running>>>,
}

impl Progress {
    /// How far the whole work is, from 0 to 1: after the last glyph by the time the glyphs took.
    fn share(&self, now: f64, done: u64, of: u64) -> f64 {
        let glyphs = (done as f64 / of as f64).clamp(0.0, 1.0);
        let mut running = self.running.borrow_mut();
        let Some(running) = running.as_mut() else { return 1.0 };
        let since = *running.since.get_or_insert(now);
        // The last report comes before the last glyph.
        if done.saturating_add(1) < of {
            return glyphs * COUNTED;
        }
        let counted = *running.counted.get_or_insert(now);
        let after = (now - counted) / ((counted - since).max(0.5) * AFTER);
        COUNTED + (1.0 - COUNTED) * after.clamp(0.0, 0.97)
    }

    /// Gives the font what was built, when the work has ended.
    fn end(&self, cx: &Cx<'_>) {
        let mut running = self.running.borrow_mut();
        let ended = match running.as_ref().map(|running| running.result.try_recv()) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(worked)) => worked.map_err(|e| plain(&e)),
            Some(Err(TryRecvError::Disconnected)) => Err("The glyphs could not be built.".to_owned()),
        };
        let Some(done) = running.take() else { return };
        cx.work(move |session, desk, stand| {
            let (made, answer) = match ended {
                Ok(ended) => ended,
                Err(why) => return Some(why),
            };
            match session.take_over(done.id, STEP, &done.was, &made) {
                Ok(()) => built(&answer, desk, stand),
                Err(e) => Some(plain(&e)),
            }
        });
        cx.close(PROGRESS);
    }
}

impl Part for Progress {
    fn title(&mut self, _: &Cx<'_>) -> Option<String> {
        Some("Create Composite".to_owned())
    }

    fn room(&self) -> Room {
        Room::Wide(QUESTION)
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if !self.begun {
            self.begun = true;
            let running = Rc::clone(&self.running);
            cx.work_then(
                move |session, _, stand| {
                    let question = stand.question.take().filter(|question| question.command == COMMAND);
                    let begun = question.ok_or_else(String::new).and_then(|question| Running::begin(session, question));
                    begun.map(|begun| *running.borrow_mut() = Some(begun))
                },
                |cx, begun| {
                    if let Err(why) = begun {
                        cx.say(why);
                        cx.close(PROGRESS);
                    }
                },
            );
        }
        self.end(cx);
        let far = self.running.borrow().as_ref().map(|running| Arc::clone(&running.far)).unwrap_or_default();
        let (done, of) = (far.done.load(Ordering::Relaxed), far.of.load(Ordering::Relaxed));
        let look = Look::of(ui);
        let words = if of == 0 { String::new() } else { format!("{} / {}", grouped(done), grouped(of)) };
        ui.add(Label::new(RichText::new(words).size(size::WORDS).color(look.text)));
        let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
        ui.painter().rect_filled(all, 3.0, look.track);
        if done > 0 && of > 0 {
            let share = self.share(ui.input(|input| input.time), done, of) as f32;
            let part = all.with_max_x(all.min.x + (all.width() * share).max(6.0));
            ui.painter().rect_filled(part, 3.0, look.fill);
        }
        ui.ctx().request_repaint_after(LOOK);
    }

    fn press(&mut self, _: &str, _: &Cx<'_>) -> bool {
        self.running.borrow_mut().take();
        true
    }

    fn closed(&mut self, _: &Cx<'_>) {
        self.running.borrow_mut().take();
    }
}
