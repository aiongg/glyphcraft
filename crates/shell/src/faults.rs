//! A fault of the app must not cost the work. A part that panics is closed and says so, and the font and the other parts go
//! on; the same goes for a step a part asked for. A fault of the window itself ends the app, after copies of all unsaved work.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use egui::{Frame, Margin, RichText, Ui, ViewportId};
use glyphcraft_kit::engine::guard;
use glyphcraft_kit::list::{self, Kind};
use glyphcraft_kit::{Cx, Label, Look, Part, Room, controls, gap, size, told, way};

use crate::app::App;
use crate::crash;
use crate::window::Help;

/// The longest the app waits for copies of unsaved work before it ends.
const COPIES: Duration = Duration::from_secs(20);

type Make = fn() -> Box<dyn Part>;

/// A part of the window with a net under it.
pub struct Held {
    pub id: &'static str,
    make: Make,
    /// `None` after a fault.
    part: Option<Box<dyn Part>>,
    net: Net,
}

struct Net {
    /// What the part is called where the app says that it had a fault.
    name: &'static str,
    /// What went wrong, until the part is opened again.
    fault: RefCell<Option<String>>,
    /// The window was told of it.
    told: Cell<bool>,
    /// The call that fails on purpose (`app.fault`).
    trial: RefCell<Option<String>>,
}

impl Net {
    /// Runs a call of the part. `None` when it had a fault.
    fn run<R>(&self, call: &str, run: impl FnOnce() -> R) -> Option<R> {
        let trial = self.trial.borrow_mut().take_if(|trial| trial == call).is_some();
        let done = guard::catch_panic_in(self.name, || {
            if trial {
                fail();
            }
            run()
        });
        done.map_err(|message| {
            *self.fault.borrow_mut() = Some(message);
            self.told.set(false);
        })
        .ok()
    }
}

/// A fault on purpose, to try what the app does then.
pub fn fail() {
    std::panic::panic_any("a fault on purpose");
}

/// A fault while a window of the system is drawn inside the part, or while egui's memory is in use.
fn fail_inside(ui: &Ui, how: &str) {
    match how {
        "nested" => ui.ctx().show_viewport_immediate(ViewportId::from_hash_of("a fault on purpose"), egui::ViewportBuilder::default(), |_, _| fail()),
        "locked" => ui.data_mut(|_| fail()),
        _ => {}
    }
}

impl Held {
    pub fn new(id: &'static str, name: &'static str, make: Make) -> Held {
        let net = Net { name, fault: RefCell::new(None), told: Cell::new(true), trial: RefCell::new(None) };
        let mut held = Held { id, make, part: None, net };
        held.open();
        held
    }

    fn open(&mut self) {
        *self.net.fault.get_mut() = None;
        self.part = self.net.run("make", self.make);
    }

    /// [`Part::held_texts`].
    pub fn held_texts(&self) -> Vec<String> {
        self.part.as_ref().and_then(|part| self.net.run("held texts", || part.held_texts())).unwrap_or_default()
    }

    /// [`Part::asks_to_close`].
    pub fn asks_to_close(&self) -> Option<Label<'static>> {
        self.asked("asks to close", |part| part.asks_to_close()).flatten()
    }

    pub fn try_fault(&self, call: &str) {
        *self.net.trial.borrow_mut() = Some(call.to_owned());
    }

    /// Its name and what went wrong, once for each fault.
    pub fn new_fault(&self) -> Option<(&'static str, String)> {
        if self.net.told.replace(true) {
            return None;
        }
        self.net.fault.borrow().clone().map(|message| (self.net.name, message))
    }

    /// Draws the part, or says that it had a fault.
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let fault = self.net.fault.get_mut().clone();
        if let Some(message) = fault {
            self.let_go();
            if says_fault(ui, cx, self.net.name, &message) {
                self.open();
                ui.ctx().request_repaint();
            }
            return;
        }
        let Some(part) = &mut self.part else { return };
        let (ctx, here) = (ui.ctx().clone(), ui.ctx().viewport_id());
        let trial = self.net.trial.borrow_mut().take_if(|trial| matches!(&**trial, "nested" | "locked"));
        let done = self.net.run("show", || {
            if let Some(how) = trial {
                fail_inside(ui, &how);
            }
            part.show(ui, cx);
        });
        if done.is_none() {
            if ctx.viewport_id() != here {
                // The part was drawing a window of the system of its own, a list or a popover: craft can't end that one from
                // outside, and egui would draw all that follows into it. `App::whole` copies unsaved work and ends the app.
                let message = self.net.fault.get_mut().clone().unwrap_or_default();
                std::panic::resume_unwind(Box::new(message));
            }
            self.let_go();
            ctx.request_repaint();
        }
    }

    /// Lets go of a part that had a fault, which can be another one.
    fn let_go(&mut self) {
        if let Some(part) = self.part.take()
            && let Err(message) = guard::catch_panic_in(self.net.name, || drop(part))
        {
            log::warn!("{} had a fault again while it was closed: {message}", self.net.name);
        }
    }

    pub fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        self.told_to("title", |part| part.title(cx)).flatten()
    }

    pub fn options(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        self.told_to("options", |part| part.options(ui, cx));
    }

    pub fn room(&self) -> Room {
        self.asked("room", |part| part.room()).unwrap_or(Room::Size([440.0, 300.0]))
    }

    pub fn stands_aside(&self) -> bool {
        self.asked("stands aside", |part| part.stands_aside()).unwrap_or(false)
    }

    pub fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        self.asked("ready", |part| part.ready(button, cx)).unwrap_or(false)
    }

    pub fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        self.asked("label", |part| part.label(button, cx)).flatten()
    }

    pub fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        self.told_to("press", |part| part.press(button, cx)).unwrap_or(false)
    }

    pub fn escape(&mut self) -> bool {
        self.told_to("escape", |part| part.escape()).unwrap_or(false)
    }

    pub fn closed(&mut self, cx: &Cx<'_>) {
        self.told_to("closed", |part| part.closed(cx));
    }

    pub fn has_step(&self, back: bool, cx: &Cx<'_>) -> bool {
        self.asked("has step", |part| part.has_step(back, cx)).unwrap_or(false)
    }

    pub fn step(&mut self, back: bool, cx: &Cx<'_>) {
        self.told_to("step", |part| part.step(back, cx));
    }

    fn asked<R>(&self, call: &str, ask: impl FnOnce(&dyn Part) -> R) -> Option<R> {
        let part = self.part.as_deref().filter(|_| self.net.fault.borrow().is_none())?;
        self.net.run(call, || ask(part))
    }

    fn told_to<R>(&mut self, call: &str, tell: impl FnOnce(&mut dyn Part) -> R) -> Option<R> {
        let part = self.part.as_deref_mut().filter(|_| self.net.fault.borrow().is_none())?;
        self.net.run(call, || tell(part))
    }
}

fn sentence(name: &str) -> String {
    format!("{name} had a fault and was closed.")
}

/// What stands in the place of a part after a fault. `true` when it is to be opened again.
fn says_fault(ui: &mut Ui, cx: &Cx<'_>, name: &str, message: &str) -> bool {
    let row = ui.layout().is_horizontal();
    if row {
        return says(ui, cx, name, message, row);
    }
    // The page begins at its edge; a panel has a margin already.
    let (room, seen) = (ui.max_rect(), ui.clip_rect());
    let margin = match way::from_right() {
        false if room.left() <= seen.left() => Margin { left: gap::m() as i8, ..Margin::ZERO },
        true if room.right() >= seen.right() => Margin { right: gap::m() as i8, ..Margin::ZERO },
        _ => Margin::ZERO,
    };
    Frame::new().inner_margin(margin).show(ui, |ui| says(ui, cx, name, message, row)).inner
}

fn says(ui: &mut Ui, cx: &Cx<'_>, name: &str, message: &str, row: bool) -> bool {
    let words = RichText::new(told(&sentence(name))).size(size::WORDS).color(Look::of(ui).text);
    if row {
        ui.label(words);
        ui.add_space(gap::m());
    } else {
        ui.add_space(gap::m());
        ui.label(words);
        ui.add_space(gap::s());
    }
    let buttons = |ui: &mut Ui| {
        if controls::button(ui, "Copy Report") {
            crash::copy(ui.ctx(), name, message);
            cx.say(crash::COPIED);
        }
        ui.add_space(gap::s());
        controls::button(ui, "Open Again")
    };
    if row { buttons(ui) } else { ui.horizontal(buttons).inner }
}

impl App {
    /// After the parts were drawn: closes a window or dialog that had a fault, and takes back what it was showing.
    pub(crate) fn after_faults(&mut self) {
        for (id, name, message) in self.window.parts.new_faults() {
            let kind = list::surface(id).map(|surface| surface.kind);
            let asks = |id: &&str| list::surface(id).is_some_and(|surface| surface.kind.asks());
            // A change that is shown belongs to the dialog that is open, else to whatever is dragged.
            if kind.is_some_and(Kind::asks) || !self.window.open.iter().any(asks) {
                self.drop_change();
            }
            if kind.is_some_and(|kind| kind != Kind::Panel) {
                self.window.close(id);
                self.say_fault(sentence(name), name.to_owned(), message);
            }
        }
    }

    /// Takes back a change of the font in hand that is shown and not confirmed: nobody is left who could.
    fn drop_change(&mut self) {
        let here = self.session.active().is_some_and(|doc| Some(doc.id) == self.window.font);
        if here
            && self.session.interaction().is_some()
            && let Err(e) = self.session.cancel()
        {
            log::warn!("a change that was shown when a part had a fault: {e}");
        }
    }

    fn say_fault(&mut self, words: String, name: String, message: String) {
        let ctx = self.ctx.clone();
        let then = move |cx: &Cx<'_>| {
            crash::copy(&ctx, &name, &message);
            cx.say(crash::COPIED);
        };
        self.window.say.clone_from(&words);
        self.window.help = Some(Help { words, label: "Copy Report".to_owned(), then: Box::new(then) });
        self.ctx.request_repaint();
    }

    /// Does the step `name`. One that has a fault is said to have been stopped.
    pub(crate) fn step(&mut self, name: &str, step: impl FnOnce(&mut App)) {
        let trial = std::mem::take(&mut self.trials.step);
        let done = guard::catch_panic_in(name, || {
            if trial {
                fail();
            }
            step(self);
        });
        if let Err(message) = done {
            self.drop_change();
            self.say_fault("That step had a fault and was stopped.".to_owned(), name.to_owned(), message);
        }
    }

    /// Runs what the window itself does. After a fault in it the app can't go on: it ends once unsaved work is copied.
    pub(crate) fn whole<R>(&mut self, name: &str, run: impl FnOnce(&mut App) -> R) -> R {
        match guard::catch_panic_in(name, || run(self)) {
            Ok(done) => done,
            Err(message) => {
                let copied = guard::catch_panic(|| {
                    if self.session.interaction().is_some()
                        && let Err(e) = self.session.cancel()
                    {
                        log::warn!("a change that was shown when the app had a fault: {e}");
                    }
                    self.session.recovery_now(COPIES)
                });
                if copied != Ok(true) {
                    log::error!("not all unsaved work was copied before the app ended");
                }
                std::panic::resume_unwind(Box::new(message))
            }
        }
    }
}

/// Faults on purpose that wait for their place.
#[derive(Default)]
pub struct Trials {
    step: bool,
    whole: bool,
}

impl App {
    /// `app.fault`: the next call of a part fails, or the next step, or the window itself.
    pub(crate) fn try_fault(&mut self, part: &str, how: &str) -> Result<(), String> {
        const HOW: &[&str] = &["show", "nested", "locked", "title", "press", "closed"];
        match part {
            "step" => self.trials.step = true,
            "app" => self.trials.whole = true,
            _ if !HOW.contains(&how) => return Err(format!("`how` is one of {}", HOW.join(", "))),
            _ => self.window.parts.held(part).ok_or_else(|| format!("{part} is not shown"))?.try_fault(how),
        }
        self.ctx.request_repaint();
        Ok(())
    }

    pub(crate) fn fail_whole(&mut self) {
        if std::mem::take(&mut self.trials.whole) {
            fail();
        }
    }
}
