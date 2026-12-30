//! `--watch`: a person watches what an agent does over the control channel. The requests run one after the other. The
//! pointer goes to the place of a request before its input is sent, a drag is sent step by step along the way it shows, and
//! text letter by letter; a request waits while the person holds it back (`scene`).

mod scene;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use craft::automation::access::{NodeTarget, node_rect};
use craft::automation::control::ControlRequest;
use craft::automation::synthetic::{At, Click, ClickTarget, Drag, Focus, KeyPress, Move, Release, TARGET_CHANGED, Wheel};
use craft::behavior::PointerButton;
use craft::keymap::{Chord, Mods};
use craft::ui::runtime::motion;
use craft::ui::runtime::windows::{Released, WindowHost};
use egui::{Context, Pos2, Ui, ViewportId};
use glyphcraft_kit::{Value, json, list};

use crate::app::App;
use crate::control::window_of;
use crate::windows::is_there;

use scene::{Caption, Shared, Watcher};

/// What a request is told after the person ended the run, and one that waited for them too long.
const STOPPED: &str = "stopped: the person who watches ended the run. Send nothing more";
const PAUSED: &str = "paused: the person who watches holds the run. Nothing was done: send the request again";
const NOT_WATCHED: &str = "the app was not started with --watch";
const ON_CAPTION: &str = "the caption at the foot of the window is for the person who watches";
/// How long a request waits for the person, and all of one may take: the channel itself gives up after 60 s, and couldn't say
/// whether anything was done.
const HELD: Duration = Duration::from_secs(45);
const LONGEST: Duration = Duration::from_secs(55);
/// How fast one can go, and how slow.
const SPEEDS: std::ops::RangeInclusive<f64> = 0.25..=4.0;
/// Seconds at the usual speed: a way of the pointer up to `NEAR` points, a very short one, and the longest; a drag at least;
/// how long a key or a menu row is shown before it works.
const WAY: f64 = 0.4;
const SHORT_WAY: f64 = 0.12;
const LONG_WAY: f64 = 1.0;
const NEAR: f64 = 400.0;
const DRAG: f64 = 0.6;
const BEFORE_KEY: f64 = 0.2;
const BEFORE_ROW: f64 = 0.6;
/// How long held keys are shown before a click, at least.
const BEFORE_HELD: f64 = 0.4;
/// Seconds between two letters, and for a whole text at most. A long text comes in this many pieces.
const LETTER: f64 = 0.07;
const TEXT: f64 = 3.0;
const PIECES: usize = 120;

/// Makes the app one that is watched. Before craft reads any input.
pub fn install(ctx: &Context) {
    ctx.add_plugin(Watcher(Shared::default()));
}

/// The request that is being shown and carried out.
struct Running {
    request: ControlRequest,
    since: Instant,
    step: Step,
}

enum Step {
    New,
    /// The pointer is on its way, or a key is shown and not pressed yet.
    Until(Instant),
    Drag(Dragged),
    Type {
        window: ViewportId,
        pieces: VecDeque<String>,
        every: f64,
        next: Instant,
    },
}

/// A way with the button down.
struct Dragged {
    window: ViewportId,
    from: Pos2,
    to: Pos2,
    mods: Mods,
    since: Instant,
    takes: f64,
    /// The button that is let go at the end; `None` while an earlier request holds one.
    lets_go: Option<PointerButton>,
}

/// What becomes of the request in hand.
pub enum Next {
    Wait,
    /// It is answered as in an app nobody watches.
    Answer(ControlRequest),
    Done(ControlRequest, Result<Value, String>),
    /// Its last input is on the way.
    AfterInput(ControlRequest),
}

pub struct Watch {
    scene: Shared,
    now: Option<Running>,
    /// craft took back the input of a drag or a text.
    broken: bool,
}

/// How long the pointer takes for a way.
fn way(from: Pos2, to: Pos2) -> f64 {
    let far = f64::from(from.distance(to));
    if far < 8.0 { SHORT_WAY } else { (WAY + (far - NEAR).max(0.0) / 1500.0).min(LONG_WAY) }
}

/// The place in the window a request points at; `None` when it points at none.
fn aim(host: &WindowHost, window: ViewportId, method: &str, params: &Value) -> Option<Result<Pos2, String>> {
    let place = |at: &At| place(host, window, at);
    // A node without a place, or one of several with the same name: the request itself says what is wrong.
    let node = |node: &NodeTarget| node_rect(host, window, node).ok().map(|rect| Ok(rect.center()));
    match method {
        "ui.click" => match Click::from_params(params).map(|click| click.target) {
            Ok(ClickTarget::At(at)) => Some(place(&at)),
            Ok(ClickTarget::Node(target)) => node(&target),
            Ok(_) => None,
            Err(e) => Some(Err(e)),
        },
        "ui.focus" => Focus::from_params(params).ok().and_then(|focus| node(&focus.target)),
        "ui.move" => Some(Move::from_params(params).and_then(|step| place(&step.at))),
        "ui.wheel" => Some(Wheel::from_params(params).and_then(|wheel| place(&wheel.at))),
        "ui.drag" => Some(Drag::from_params(params).and_then(|drag| place(&drag.to).and_then(|_| place(&drag.from)))),
        "ui.release" => match Release::from_params(params) {
            Ok(release) => release.at.as_ref().map(place),
            Err(e) => Some(Err(e)),
        },
        "ui.drop" => {
            // The point of a drop is one of a click.
            let mut point = params.as_object()?.clone();
            point.retain(|field, _| !matches!(field.as_str(), "paths" | "hover_only"));
            if point.is_empty() { None } else { aim(host, window, "ui.click", &Value::Object(point)) }
        }
        _ => None,
    }
}

fn place(host: &WindowHost, window: ViewportId, at: &At) -> Result<Pos2, String> {
    at.resolve_with_nodes(&|_, _| None, &|target| target.rect(host, window), &|node| node_rect(host, window, node))
}

/// The modifier keys a request holds while it moves, clicks or turns the wheel.
fn holds(method: &str, params: &Value) -> Option<Mods> {
    match method {
        "ui.click" => Click::from_params(params).ok().map(|click| click.mods),
        "ui.drag" => Drag::from_params(params).ok().map(|drag| drag.mods),
        "ui.move" => Move::from_params(params).ok().map(|step| step.mods),
        "ui.wheel" => Wheel::from_params(params).ok().map(|wheel| wheel.mods),
        _ => None,
    }
}

/// A row as one reads it in the menu bar: `File › Import › Outlines…`.
fn row_words(row: &str) -> String {
    let rows = list::rows();
    if !rows.contains_key(row) {
        return row.to_owned();
    }
    let menu: String =
        row.split('.').next().unwrap_or(row).chars().enumerate().map(|(k, c)| if k == 0 { c.to_ascii_uppercase() } else { c }).collect();
    let ends = row.match_indices('.').map(|(at, _)| at).skip(1).chain([row.len()]);
    let labels = ends.filter_map(|end| row.get(..end).and_then(|id| rows.get(id))).map(|row| row.label.to_owned());
    std::iter::once(menu).chain(labels).collect::<Vec<_>>().join(" › ")
}

/// A text in the pieces it is typed in: letters, or a few at once when it is long. A line break of two characters stays one.
fn pieces(text: &str) -> VecDeque<String> {
    let letters: Vec<char> = text.replace("\r\n", "\n").chars().collect();
    letters.chunks(letters.len().div_ceil(PIECES).max(1)).map(|piece| piece.iter().collect()).collect()
}

impl Watch {
    /// The one [`install`] made; `None` in an app nobody watches.
    pub fn of(ctx: &Context) -> Option<Watch> {
        let plugin = ctx.plugin_opt::<Watcher>()?;
        let scene = Arc::clone(&plugin.lock().0);
        Some(Watch { scene, now: None, broken: false })
    }

    /// Draws the foot of a window: the room the caption lies in.
    pub fn caption(&self, ui: &mut Ui) {
        self.scene.lock().keep_room(ui);
    }

    pub fn is_free(&self) -> bool {
        self.now.is_none()
    }

    pub fn begin(&mut self, request: ControlRequest) {
        self.broken = false;
        self.now = Some(Running { request, since: motion::now(), step: Step::New });
    }

    pub fn look_around(&mut self, ctx: &Context, host: &WindowHost) {
        self.scene.lock().look_around(host, |viewport| is_there(ctx, viewport));
    }

    /// Asks for the frame in which the request in hand goes on.
    pub fn wake(&self, ctx: &Context) {
        if self.now.is_none() {
            return;
        }
        if self.scene.lock().waits() {
            ctx.request_repaint_after(Duration::from_millis(100));
        } else {
            ctx.request_repaint();
        }
    }

    /// At the end of a pass, before the channel looks: whether craft took back a part of a drag or a text.
    pub fn note_withdrawn(&mut self, host: &WindowHost) {
        if self.now.as_ref().is_some_and(|now| matches!(now.step, Step::Drag(_) | Step::Type { .. })) {
            self.broken |= host.take_injected_withdrawn();
        }
    }

    /// Goes on with the request in hand.
    pub fn advance(&mut self, app: &mut App, host: &WindowHost) -> Next {
        let Some(mut running) = self.now.take() else { return Next::Wait };
        let (waits, stopped) = {
            let scene = self.scene.lock();
            (scene.waits(), scene.stopped)
        };
        match &mut running.step {
            Step::New | Step::Until(_) if stopped => Next::Done(running.request, Err(STOPPED.to_owned())),
            Step::New | Step::Until(_) if waits => {
                if motion::now() > running.since + HELD {
                    return Next::Done(running.request, Err(PAUSED.to_owned()));
                }
                self.now = Some(running);
                Next::Wait
            }
            Step::New => match self.show(app, host, &running.request) {
                Ok(Some(until)) => {
                    running.step = Step::Until(until);
                    self.now = Some(running);
                    Next::Wait
                }
                Ok(None) => self.carry_out(app, host, running),
                Err(e) => Next::Done(running.request, Err(e)),
            },
            Step::Until(until) if motion::now() < *until => {
                self.now = Some(running);
                Next::Wait
            }
            Step::Until(_) => self.carry_out(app, host, running),
            Step::Drag(Dragged { window, .. }) | Step::Type { window, .. }
                if self.broken || !is_there(&app.ctx, *window) || motion::now() > running.since + LONGEST =>
            {
                if is_there(&app.ctx, *window) {
                    host.inject_release(*window, None, Released::All);
                }
                let mut scene = self.scene.lock();
                scene.down = None;
                scene.let_go(&app.ctx, None);
                Next::Done(running.request, Err(format!("input cancelled: {TARGET_CHANGED}")))
            }
            Step::Drag(_) | Step::Type { .. } if !host.injected_idle() => {
                self.now = Some(running);
                Next::Wait
            }
            Step::Drag(drag) => {
                if self.drag_on(&app.ctx, host, drag) {
                    self.now = Some(running);
                    return Next::Wait;
                }
                // A button an earlier request holds stays down, and the request itself is the last move.
                if drag.lets_go.is_some() { Next::AfterInput(running.request) } else { Next::Answer(running.request) }
            }
            Step::Type { .. } if stopped => Next::Done(running.request, Err(STOPPED.to_owned())),
            Step::Type { window, pieces, every, next } => {
                if motion::now() >= *next {
                    if let Some(piece) = pieces.pop_front() {
                        self.scene.lock().add_typed(&piece);
                        host.inject_text(*window, &piece);
                    }
                    // No hand types evenly.
                    let uneven = 0.5 + self.scene.lock().uneven();
                    *next = motion::now() + Duration::from_secs_f64(*every * uneven);
                }
                if pieces.is_empty() {
                    return Next::AfterInput(running.request);
                }
                self.now = Some(running);
                Next::Wait
            }
        }
    }

    /// Shows what a request is about to do. Gives when it may do it; `None` for at once.
    fn show(&mut self, app: &mut App, host: &WindowHost, request: &ControlRequest) -> Result<Option<Instant>, String> {
        let after = |seconds: f64| motion::now() + Duration::from_secs_f64(seconds);
        let mut params = request.params.clone();
        let mut scene = self.scene.lock();
        let speed = scene.speed;
        if request.method == "app.row" {
            let row = params.get("row").and_then(Value::as_str).unwrap_or_default();
            let window = app.window.viewport.unwrap_or(ViewportId::ROOT);
            scene.say(host, window, None, row_words(row));
            return Ok(Some(after(BEFORE_ROW / speed)));
        }
        if !request.method.starts_with("ui.") {
            return Ok(None);
        }
        let window = window_of(app, &mut params)?;
        if request.method == "ui.key" {
            let press = KeyPress::from_params(&params)?;
            let words = Chord::new(press.mods, press.key).display(craft::keymap::egui::platform(&app.ctx));
            if press.hold {
                scene.hold(host, window, app.window.viewport, press.mods, Some(press.key));
            } else {
                scene.say(host, window, app.window.viewport, words);
            }
            return Ok(Some(after(BEFORE_KEY / speed)));
        }
        let Some(to) = aim(host, window, &request.method, &params).transpose()? else { return Ok(None) };
        if scene.on_caption(window, to) {
            return Err(ON_CAPTION.to_owned());
        }
        let mods = holds(&request.method, &params);
        if let Some(mods) = mods {
            scene.hold(host, window, app.window.viewport, mods, None);
        }
        // With the button down the way itself is input.
        if request.method == "ui.move" && scene.down.is_some() {
            return Ok(None);
        }
        let takes = scene.start_in(host, window).map_or(0.0, |from| way(from, to)) / speed;
        scene.go(host, window, to, takes);
        let held = mods.is_some_and(|mods| !mods.is_none());
        Ok(Some(after(if held { takes.max(BEFORE_HELD / speed) } else { takes })))
    }

    /// The pointer is there: the input goes out.
    fn carry_out(&mut self, app: &mut App, host: &WindowHost, mut running: Running) -> Next {
        let request = &running.request;
        match request.method.as_str() {
            "app.caption" => {
                let done = self.set_caption(&request.params);
                return Next::Done(running.request, done);
            }
            "app.watch" => {
                let done = self.set_speed(&request.params);
                return Next::Done(running.request, done);
            }
            method if !method.starts_with("ui.") => return Next::Answer(running.request),
            _ => {}
        }
        let mut params = request.params.clone();
        let window = match window_of(app, &mut params) {
            Ok(window) => window,
            Err(e) => return Next::Done(running.request, Err(e)),
        };
        let step = match request.method.as_str() {
            "ui.drag" => self.start_drag(host, window, &params).map(Some),
            "ui.move" => Ok(self.start_held_move(host, window, &params)),
            "ui.type" => Ok(self.start_text(app, host, window, &params)),
            "ui.click" => {
                self.show_click(&app.ctx, host, window, &params);
                Ok(None)
            }
            "ui.release" => {
                if let Ok(release) = Release::from_params(&params) {
                    let mut scene = self.scene.lock();
                    match release.released {
                        Released::Key(key) => scene.let_go(&app.ctx, Some(key)),
                        Released::All => {
                            scene.down = None;
                            scene.let_go(&app.ctx, None);
                        }
                        _ => scene.down = None,
                    }
                }
                Ok(None)
            }
            "ui.key" => {
                if KeyPress::from_params(&params).is_ok_and(|press| !press.hold) {
                    self.scene.lock().let_mods_go(&app.ctx);
                }
                Ok(None)
            }
            _ => Ok(None),
        };
        match step {
            Ok(Some(step)) => {
                running.step = step;
                self.now = Some(running);
                Next::Wait
            }
            Ok(None) => Next::Answer(running.request),
            Err(e) => Next::Done(running.request, Err(e)),
        }
    }

    fn show_click(&self, ctx: &Context, host: &WindowHost, window: ViewportId, params: &Value) {
        let (Ok(click), Some(Ok(at))) = (Click::from_params(params), aim(host, window, "ui.click", params)) else { return };
        let mut scene = self.scene.lock();
        // What was pointed at can have moved meanwhile.
        scene.go(host, window, at, 0.0);
        if click.count > 0 {
            scene.ring(window, at, click.button, click.count);
        }
        if click.hold {
            scene.down = Some(click.button);
        } else {
            scene.let_mods_go(ctx);
        }
    }

    fn start_drag(&self, host: &WindowHost, window: ViewportId, params: &Value) -> Result<Step, String> {
        let drag = Drag::from_params(params)?;
        let (from, to) = (place(host, window, &drag.from)?, place(host, window, &drag.to)?);
        let mut scene = self.scene.lock();
        if scene.on_caption(window, to) {
            return Err(ON_CAPTION.to_owned());
        }
        host.inject_click(window, from, drag.button, 1, drag.mods, true);
        scene.go(host, window, from, 0.0);
        scene.ring(window, from, drag.button, 1);
        scene.down = Some(drag.button);
        let takes = way(from, to).max(DRAG) * 1.3 / scene.speed;
        Ok(Step::Drag(Dragged { window, from, to, mods: drag.mods, since: motion::now(), takes, lets_go: Some(drag.button) }))
    }

    /// A move while an earlier request holds the button down.
    fn start_held_move(&self, host: &WindowHost, window: ViewportId, params: &Value) -> Option<Step> {
        let scene = self.scene.lock();
        scene.down?;
        let step = Move::from_params(params).ok()?;
        let to = place(host, window, &step.at).ok()?;
        let from = scene.start_in(host, window)?;
        let takes = way(from, to).max(DRAG) / scene.speed;
        Some(Step::Drag(Dragged { window, from, to, mods: step.mods, since: motion::now(), takes, lets_go: None }))
    }

    /// One more step of a drag. `false` when it is at its end.
    fn drag_on(&self, ctx: &Context, host: &WindowHost, drag: &Dragged) -> bool {
        let part = motion::now().saturating_duration_since(drag.since).as_secs_f64() / drag.takes.max(0.001);
        let at = if part >= 1.0 { drag.to } else { drag.from.lerp(drag.to, scene::eased(part)) };
        let mut scene = self.scene.lock();
        scene.go(host, drag.window, at, 0.0);
        host.inject_move(drag.window, at, drag.mods, 0.0);
        if part < 1.0 {
            return true;
        }
        if let Some(button) = drag.lets_go {
            host.inject_release(drag.window, Some(drag.to), Released::Button(button));
            // A click of no presses lets the modifiers go, as craft's own drag does.
            host.inject_click(drag.window, drag.to, button, 0, drag.mods, false);
            scene.down = None;
            scene.let_mods_go(ctx);
        }
        false
    }

    fn start_text(&self, app: &App, host: &WindowHost, window: ViewportId, params: &Value) -> Option<Step> {
        // Anything but a text alone is for craft to refuse.
        let fields = params.as_object().filter(|fields| fields.len() == 1)?;
        let pieces = pieces(fields.get("text")?.as_str().filter(|text| !text.is_empty())?);
        let mut scene = self.scene.lock();
        scene.say(host, window, app.window.viewport, String::new());
        let every = LETTER.min(TEXT / pieces.len().max(1) as f64) / scene.speed;
        Some(Step::Type { window, pieces, every, next: motion::now() })
    }

    fn set_caption(&self, params: &Value) -> Result<Value, String> {
        let words = |name: &str| match params.get(name) {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(words)) => Ok(words.clone()),
            Some(_) => Err(format!("`{name}` must be a text")),
        };
        let number = |name: &str| match params.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(number) => number.as_u64().map(Some).ok_or_else(|| format!("`{name}` must be a whole number")),
        };
        let title = words("title")?;
        if title.is_empty() {
            return Err("`title` is missing".to_owned());
        }
        self.scene.lock().caption = Caption { title, text: words("text")?, number: number("number")?, of: number("of")? };
        Ok(Value::Null)
    }

    fn set_speed(&self, params: &Value) -> Result<Value, String> {
        let mut scene = self.scene.lock();
        if let Some(speed) = params.get("speed") {
            let speed = speed.as_f64().filter(|speed| SPEEDS.contains(speed));
            scene.speed = speed.ok_or_else(|| format!("`speed` must be a number from {} to {}", SPEEDS.start(), SPEEDS.end()))?;
        }
        Ok(json!({ "speed": scene.speed }))
    }
}

/// The answer to `app.caption` and `app.watch` in an app nobody watches.
pub fn not_watched() -> Result<Value, String> {
    Err(NOT_WATCHED.to_owned())
}
