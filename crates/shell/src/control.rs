//! The control channel (`--control <port>`): JSON lines on this computer, for screenshots, clicks and keys from outside
//! (`docs/window.md`). A client signs in with the token the app was started with.
//!
//! | Method | Does |
//! |---|---|
//! | `ui.click`, `ui.drag`, `ui.key`, `ui.type`, `ui.find` … | craft's own |
//! | `ui.screenshot {path, window?}` | a picture of the window in front, of the part `window` that is open in it, or of the window with the number `window` |
//! | `app.front {window}` | brings the window with this number to the front |
//! | `app.open {part}`, `app.close {part}` | opens or closes a panel, window or dialog by its number |
//! | `app.row {row}` | runs a menu row |
//! | `app.run {command, params}` | runs an engine command |
//! | `app.answer {path, save?}` | answers the next file window with this path, without showing it |
//! | `app.theme {dark}` | light or dark |
//! | `app.mac-key {key, how?}` | with `--bare-root`: a key such as `Cmd+V` as the menu bar of a Mac takes it; `how` is `key`, `held` or `click` |
//! | `app.mac-menus` | the menu bar a Mac would show, as text |
//! | `app.caption {title, text?, number?, of?}` | with `--watch`: the task, and in one line what comes next |
//! | `app.watch {speed?}` | with `--watch`: how fast the pointer goes and the letters come, 0.25 to 4; gives the speed |
//! | `app.menu-rows` | every row of the menu bar: `none` when nobody has built it, `gray` with its reason, or `on` |
//! | `app.drawing` | the open letter: width, nodes, components, anchors, guides and what is selected, for scripts that try the tools |
//! | `app.fault {part, how?}` | makes a part fail on purpose: when it is shown, or as `how` says (`nested`, `locked`, `title`, `press`, `closed`); `step` is the next step, `app` the window itself |
//! | `app.times` | how long each part of the window took since the last call: `[name, times it ran, ms by the clock, ms the thread computed]`, each as `[middle run, only 5 % longer, longest]` |
//! | `app.state` | the tab, the tool, what is open and what the app says |

use std::collections::HashSet;

use craft::automation::access::access_method;
use craft::automation::control::{ControlChannel, ControlRequest, Reply};
use craft::automation::screenshot::{Finished, ScreenshotParams, settle_ms};
use craft::automation::server::{Listening, listen};
use craft::automation::synthetic::input_method;
use craft::theme::ModeChoice;
use craft::ui::runtime::motion;
use craft::ui::runtime::windows::WindowHost;
use egui::{Context, ViewportId};
use glyphcraft_kit::engine::model;
use glyphcraft_kit::{Cx, Front, Value, json, list, times};

use crate::app::App;
use crate::watching::{Next, Watch, not_watched};

pub struct Control {
    channel: ControlChannel,
    /// Dropping it closes the port.
    _listening: Listening,
    shots: u64,
    /// The windows of the system in the last frame.
    windows: HashSet<ViewportId>,
    pub(crate) watch: Option<Watch>,
}

/// Where a request's answer comes from.
enum Answer {
    Now(Result<Value, String>),
    AfterInput,
    Shot(ScreenshotParams, ViewportId),
}

impl Control {
    pub fn listen(port: u16, token: String, ctx: &Context) -> Option<Control> {
        match listen(port, token, WindowHost::of(ctx)) {
            Ok((requests, listening)) => {
                let channel = ControlChannel::new(requests);
                Some(Control { channel, _listening: listening, shots: 0, windows: HashSet::new(), watch: Watch::of(ctx) })
            }
            Err(e) => {
                log::error!("the control channel on port {port}: {e}");
                None
            }
        }
    }

    /// Answers what came in since the last frame.
    pub fn answer(&mut self, app: &mut App, ctx: &Context) {
        let host = WindowHost::of(ctx);
        self.channel.captures.note_windows(&host, None);
        let finished = self.channel.captures.drain(motion::now(), None);
        self.finish(finished);
        match self.watch.take() {
            Some(mut watch) => {
                self.answer_watched(&mut watch, app, ctx, &host);
                self.watch = Some(watch);
            }
            None => {
                while let Some(request) = self.channel.next_request() {
                    self.answer_one(app, ctx, &host, request);
                }
            }
        }
        if self.channel.waiting() > 0 {
            ctx.request_repaint();
        }
    }

    fn answer_one(&mut self, app: &mut App, ctx: &Context, host: &WindowHost, request: ControlRequest) {
        let (reply, settle) = match answer(app, host, &request.method, &request.params) {
            Answer::Now(result) => (Reply::from_result(result), 0.0),
            Answer::AfterInput => (Reply::AfterInput, 0.0),
            Answer::Shot(params, window) => {
                self.shots = self.shots.wrapping_add(1);
                (Reply::screenshot(self.shots, params, window), settle_ms(ctx.global_style().animation_time))
            }
        };
        self.channel.settle(request, reply, None, settle);
    }

    /// One request after the other, each once the one before it is answered.
    fn answer_watched(&mut self, watch: &mut Watch, app: &mut App, ctx: &Context, host: &WindowHost) {
        watch.look_around(ctx, host);
        loop {
            if watch.is_free() {
                if self.channel.waiting() > 0 {
                    break;
                }
                let Some(request) = self.channel.next_request() else { break };
                watch.begin(request);
            }
            match watch.advance(app, host) {
                Next::Wait => break,
                Next::Answer(request) => self.answer_one(app, ctx, host, request),
                Next::Done(request, result) => self.channel.settle(request, Reply::from_result(result), None, 0.0),
                Next::AfterInput(request) => self.channel.settle(request, Reply::AfterInput, None, 0.0),
            }
        }
        watch.wake(ctx);
    }

    pub fn after_ui(&mut self, ctx: &Context) {
        let host = WindowHost::of(ctx);
        self.channel.captures.note_pass();
        let finished = self.channel.captures.issue(&host, motion::now(), None);
        self.finish(finished);
        // The rest of a key or click whose window it closed waits for a frame that never comes, and all later input behind it.
        let windows: HashSet<ViewportId> = ctx.input(|input| input.raw.viewports.keys().copied().collect());
        if self.windows.iter().any(|window| !windows.contains(window)) {
            host.cancel_injected();
        }
        self.windows = windows;
        if let Some(watch) = &mut self.watch {
            watch.note_withdrawn(&host);
        }
        self.channel.poll_input(&host);
        self.channel.poll_access_trees(ctx);
    }

    fn finish(&mut self, finished: Vec<Finished>) {
        let mut write = |path: &str, bytes: &[u8]| std::fs::write(path, bytes).map_err(|e| format!("{path}: {e}"));
        self.channel.finish_captures(finished, &mut write);
    }
}

/// The window a request means: a font's by its number, a part's by the number of the part, else the one in front. Takes the
/// name out of the parameters.
pub(crate) fn window_of(app: &mut App, params: &mut Value) -> Result<ViewportId, String> {
    let name = params.as_object_mut().and_then(|params| params.remove("window"));
    let Some(name) = name else { return Ok(app.window.viewport.unwrap_or(ViewportId::ROOT)) };
    if let Some(id) = name.as_u64() {
        let window = app.window_mut(id).ok_or_else(|| format!("there is no window {id}"))?;
        return window.viewport.ok_or_else(|| format!("the window {id} is not drawn yet"));
    }
    let id = name.as_str().ok_or("`window` must be the number of a window or a part")?;
    if !app.window.open.contains(&id) {
        return Err(format!("{id} is not open"));
    }
    app.window.viewports.get(id).copied().ok_or_else(|| format!("{id} is not drawn yet"))
}

fn answer(app: &mut App, host: &WindowHost, method: &str, params: &Value) -> Answer {
    let mut params = params.clone();
    if method.starts_with("ui.") {
        let window = match window_of(app, &mut params) {
            Ok(window) => window,
            Err(e) => return Answer::Now(Err(e)),
        };
        if method == "ui.screenshot" {
            return match ScreenshotParams::from_params(&params) {
                Ok(params) => Answer::Shot(params, window),
                Err(e) => Answer::Now(Err(e)),
            };
        }
        if let Some(found) = access_method(method, &params, host, window) {
            return Answer::Now(found);
        }
        return match input_method(method, &params, host, window, &|_, _| None) {
            Some(Ok(())) => Answer::AfterInput,
            Some(Err(e)) => Answer::Now(Err(e)),
            None => Answer::Now(Err(format!("no method {method}"))),
        };
    }
    Answer::Now(own(app, method, &params))
}

fn own(app: &mut App, method: &str, params: &Value) -> Result<Value, String> {
    let text = |name: &str| params.get(name).and_then(Value::as_str).ok_or_else(|| format!("`{name}` is missing"));
    let part = || text("part").and_then(|id| list::surface(id).ok_or_else(|| format!("the list has no part {id}")));
    match method {
        "app.open" => app.window.open(part()?.id),
        "app.close" => app.close_part(part()?.id),
        "app.row" => {
            let row = text("row")?;
            app.act(row, |app| app.choose_row(row));
        }
        "app.run" => {
            let empty = json!({});
            let given = params.get("params").unwrap_or(&empty);
            let command = text("command")?;
            let mut done = Ok(Value::Null);
            let first = app.session.next_step();
            app.act(command, |app| done = app.execute(command, given));
            app.session.mark_outside(first);
            return done;
        }
        "app.fault" => app.try_fault(text("part")?, text("how").unwrap_or("show"))?,
        "app.front" => {
            let id = params.get("window").and_then(Value::as_u64).ok_or("`window` is missing")?;
            if !app.turn_to(id) {
                return Err(format!("there is no window {id}"));
            }
            app.window.raise = true;
        }
        "app.answer" => {
            let saves = params.get("save").and_then(Value::as_bool).unwrap_or(false);
            let several = params.get("paths").and_then(Value::as_array);
            let several = several.map(|paths| paths.iter().filter_map(Value::as_str).map(Into::into).collect());
            app.files.answer(several.map_or_else(|| text("path").map(|path| vec![path.into()]), Ok)?, saves)?;
        }
        "app.mac-key" => {
            let bar = app.stand_in.as_ref().ok_or("start the app with --bare-root")?;
            bar.press(text("key")?, text("how").unwrap_or("key"))?;
            app.ctx.request_repaint();
        }
        "app.mac-menus" => return Ok(json!(crate::native::as_text(app, &app.ctx))),
        "app.caption" | "app.watch" => return not_watched(),
        "app.menu-rows" => return Ok(json!(crate::menus::as_list(app))),
        "app.theme" => {
            let dark = params.get("dark").and_then(Value::as_bool).ok_or("`dark` is missing")?;
            app.root.mode = if dark { ModeChoice::Dark } else { ModeChoice::Light };
        }
        "app.drawing" => return app.read(|cx| drawing(cx)).ok_or_else(|| "no letter is open".to_owned()),
        "app.times" => {
            let ms = |runs: &[std::time::Duration]| times::spread(runs).map(|took| (took.as_secs_f64() * 1e5).round() / 100.0);
            let row = |(name, runs): (&str, times::Runs)| json!([name, runs.clock.len(), ms(&runs.clock), ms(&runs.own)]);
            return Ok(times::take().into_iter().map(row).collect());
        }
        "app.state" => {
            let tab = match app.window.stand.front {
                Front::Glyphs => Value::Null,
                Front::Tab(id) => json!(id.number()),
            };
            return Ok(json!({
                "tab": tab,
                "tabs": app.desk_now().map_or(0, |desk| desk.tabs().len()),
                "workspace": app.workspaces.name(&app.window.workspace_id),
                "view": app.desk_now().and_then(|desk| desk.front(app.window.stand.front)).map(|tab| format!("{}, {} lines, {}", if tab.shown.large { "large" } else { "small" }, tab.lines().len(), tab.open_letter().unwrap_or("no letter"))),
                "camera": app.desk_now().and_then(|desk| desk.front(app.window.stand.front)?.camera).map(|camera| [camera.x, camera.y, camera.scale]),
                "tool": format!("{:?}", app.window.stand.tool),
                "text": app.desk_now().and_then(|desk| desk.front(app.window.stand.front)).map(|tab| tab.lines().iter().map(|line| line.letters.join(" ")).collect::<Vec<_>>()),
                "caret": app.desk_now().and_then(|desk| desk.front(app.window.stand.front)).map(|tab| [tab.caret().line, tab.caret().at]),
                "open": app.window.open,
                "asks": app.asked_about(),
                "question": !app.asking.is_empty() || app.services.has_question(),
                "say": app.window.say,
                "picked": app.window.stand.picked,
                "glyphs": app.doc().map_or(0, |doc| doc.font.glyphs.len()),
                "part": app.window.part_in_front,
                "file": app.doc().and_then(|doc| doc.path.clone()),
                "modified": app.doc().is_some_and(glyphcraft_kit::engine::DocState::modified),
                "undo": app.doc().map_or(0, |doc| doc.history.undo.len()),
                "window": app.window.id,
                "windows": app.windows.order,
                "font": app.doc().map(glyphcraft_kit::engine::DocState::shown_name),
                "fonts": app.session.documents().len(),
            }));
        }
        _ => return Err(format!("no method {method}")),
    }
    Ok(Value::Null)
}

/// The open letter in few words. A node is `x,y`, with `s` for smooth, `h` for a handle; a closed path starts with `o`.
fn drawing(cx: &Cx<'_>) -> Option<Value> {
    let (tab, font, id) = (cx.tab()?, cx.font()?, cx.layer()?);
    let glyph = font.glyph(tab.open_letter()?)?;
    let layer = glyph.layers.iter().find(|layer| layer.id == id)?;
    let number = |value: f64| ((value * 100.0).round() / 100.0).to_string();
    let node = |node: &model::Node| {
        let kind = if node.kind == model::NodeKind::OffCurve {
            "h"
        } else if node.smooth {
            "s"
        } else {
            ""
        };
        format!("{},{}{kind}", number(node.x), number(node.y))
    };
    let shape = |shape: &model::Shape| match shape {
        model::Shape::Path(path) => {
            format!("{} {}", if path.closed { "o" } else { "-" }, path.nodes.iter().map(node).collect::<Vec<_>>().join(" "))
        }
        model::Shape::Component(part) => format!("{} {}", part.glyph, json!(part.transform)),
        _ => "other".to_owned(),
    };
    Some(json!({
        "glyph": glyph.name.as_str(),
        "layer": layer.id,
        "width": layer.width,
        "shapes": layer.shapes.iter().map(shape).collect::<Vec<_>>(),
        "anchors": layer.anchors.iter().map(|anchor| format!("{} {},{}", anchor.name, number(anchor.x), number(anchor.y))).collect::<Vec<_>>(),
        "guides": layer.info.guides.iter().map(|guide| format!("{},{} {}", number(guide.x), number(guide.y), number(guide.angle))).collect::<Vec<_>>(),
        "selected": tab.selection,
    }))
}
