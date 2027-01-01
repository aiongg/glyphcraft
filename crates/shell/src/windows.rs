//! The windows of the fonts: each open font has one of its own, and more when a person asks for them (22.2.8). One window
//! is in hand at a time, [`App::window`]: the one being drawn, else the one in front. The others wait in `beside`.
//! Commands go to the font of the window in hand, whichever font the engine worked on last.
//!
//! Windows are drawn as documents of the system, the root window having none. X11 can't do that: there the first window
//! stands in the root.

use craft::ui::contract::Props as _;
use craft::ui::contract::ShowContainer as _;
use craft::ui::runtime::env::WindowKey;
use craft::ui::runtime::memory::SaveKey;
use craft::ui::runtime::windows::{WindowAction, WindowHost};
use craft::ui::shell::DocumentWindow;
use craft::ui::shell::WindowDialogs;
use egui::{Context, Rect, Ui, Vec2, ViewportCommand, ViewportId};
use glyphcraft_kit::engine::{DocState, EngineError};
use glyphcraft_kit::{Desk, Value, is_code_name, json, plain};
use glyphcraft_state::Front;

use crate::app::App;
use crate::closing::Then;
use crate::files::{Whose, is_finished};
use crate::finishing;
use crate::saving::BEING_SAVED;
use crate::window::{self, Window};
use crate::{apart, surfaces};

/// Settings in the list.
pub(crate) const SETTINGS: &str = "22.2.2";

/// The windows and which of them stands where.
#[derive(Default)]
pub struct Windows {
    /// Every window, in the order they were opened.
    pub order: Vec<u64>,
    next: u64,
    /// The app has no root window to draw in.
    pub rootless: bool,
    /// How large a new window is.
    pub(crate) size: Vec2,
    /// Windows to close once nothing is drawn.
    leaving: Vec<u64>,
    /// The font a command brought to the front.
    pub called: Option<u64>,
    /// A font that was just opened and didn't come in whole.
    lacks: Option<u64>,
    /// The window that comes to the front once nothing is drawn.
    pub(crate) to_front: Option<u64>,
    /// The window of the system that had the keys in the last frame.
    keys: Option<ViewportId>,
    /// The title the root window has.
    title: String,
    /// The window that was in front when the windows were last drawn: the one pressed last.
    pub(crate) front: u64,
}

impl Windows {
    pub fn new(rootless: bool, size: Vec2) -> Windows {
        Windows { rootless, size, ..Windows::default() }
    }

    pub fn number(&mut self) -> u64 {
        self.next = self.next.saturating_add(1);
        self.next
    }

    /// Whether the window stands in the root.
    fn in_root(&self, id: u64) -> bool {
        !self.rootless && self.order.first() == Some(&id)
    }
}

/// Why the file at `path` did not open, with its name and without the words of the reader.
fn unopened(path: &str, why: &str) -> String {
    let path = std::path::Path::new(path);
    let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
    let not_one = ["not a font source", "neither a designspace nor"].iter().any(|told| why.contains(told));
    let why = match path.extension().map(|ending| ending.to_string_lossy().to_lowercase()) {
        Some(ending) if not_one => format!("it isn’t a {ending} file."),
        _ => why.replace(&path.display().to_string(), &name),
    };
    format!("“{name}” can’t be opened: {why}")
}

impl App {
    /// The font of the window in hand.
    pub(crate) fn doc(&self) -> Option<&DocState> {
        self.doc_of(self.window.font?)
    }

    pub(crate) fn doc_of(&self, font: u64) -> Option<&DocState> {
        self.session.documents().iter().find(|doc| doc.id == font)
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Window> {
        std::iter::once(&self.window).chain(&self.beside).filter(|window| self.windows.order.contains(&window.id))
    }

    /// A window by its number, in hand or not.
    pub(crate) fn window_mut(&mut self, id: u64) -> Option<&mut Window> {
        std::iter::once(&mut self.window).chain(&mut self.beside).find(|window| window.id == id)
    }

    /// The window of a font: the one in hand if it shows it.
    pub(crate) fn window_of(&self, font: u64) -> Option<u64> {
        self.all().find(|window| window.font == Some(font)).map(|window| window.id)
    }

    /// Whether another window than `id` shows the font too.
    pub(crate) fn shown_beside(&self, font: u64, id: u64) -> bool {
        self.all().any(|window| window.id != id && window.font == Some(font))
    }

    /// Says something at the foot of the window `id`, or of the one in hand when that is gone.
    pub(crate) fn say(&mut self, id: u64, words: String) {
        match self.window_mut(id) {
            Some(window) => window.say = words,
            None => self.window.say = words,
        }
    }

    /// Takes the window `id` in hand.
    pub(crate) fn turn_to(&mut self, id: u64) -> bool {
        if self.window.id == id {
            return true;
        }
        let Some(at) = self.beside.iter().position(|window| window.id == id) else { return false };
        self.look_away();
        if let Some(other) = self.beside.get_mut(at) {
            std::mem::swap(&mut self.window, other);
        }
        self.look_again();
        self.work_in_letter();
        true
    }

    /// The tabs of a font are shared by its windows, the place and zoom in them are not: each window takes its own along.
    fn look_away(&mut self) {
        let (window, desks) = (&mut self.window, &self.desks);
        let desk = window.font.and_then(|font| desks.get(&font));
        window.cameras = desk.map(cameras).unwrap_or_default();
    }

    fn look_again(&mut self) {
        let (window, desks) = (&self.window, &mut self.desks);
        let Some(desk) = window.font.and_then(|font| desks.get_mut(&font)) else { return };
        for (id, camera) in &window.cameras {
            if let Some(tab) = desk.tab_mut(*id) {
                tab.camera = *camera;
            }
        }
    }

    /// Makes the engine work on the font of the window in hand. `false` while a drag runs in the window of another font.
    pub(crate) fn work_here(&mut self) -> bool {
        self.window.font.is_none_or(|font| self.in_front(font))
    }

    /// Makes the engine work on the font `id`. `false` when it isn't open or a drag runs in another one.
    pub(crate) fn in_front(&mut self, id: u64) -> bool {
        if self.session.active().is_some_and(|doc| doc.id == id) {
            return true;
        }
        let Some(at) = self.session.position_of(id) else { return false };
        self.session.execute("document.activate", &json!({ "index": at })).is_ok()
    }

    /// Runs an engine command on the font `font`. A font the command opens gets a window.
    pub(crate) fn execute_on(&mut self, font: Option<u64>, command: &str, params: &Value) -> Result<Value, String> {
        if font.is_some_and(|font| !self.in_front(font)) {
            return Err("Another font is being changed.".to_owned());
        }
        if matches!(command, "file.save" | "file.saveAs") && font.is_some_and(|font| self.saves.fonts().contains(&font)) {
            return Err(BEING_SAVED.to_owned());
        }
        if command.starts_with("file.") {
            self.hand_tabs();
        }
        let done = self.session.execute(command, params).map_err(|e| plain(&e));
        self.note_opened(font);
        done
    }

    /// Runs an engine command on the font of the window in hand.
    pub(crate) fn execute(&mut self, command: &str, params: &Value) -> Result<Value, String> {
        self.execute_on(self.window.font, command, params)
    }

    /// Remembers the font a command went on to, so that its window comes to the front.
    pub(crate) fn note_opened(&mut self, before: Option<u64>) {
        let now = self.session.active().map(|doc| doc.id);
        // A font that was closed leaves the engine at another one, which nobody asked for.
        if now != before && before.is_none_or(|font| self.doc_of(font).is_some()) {
            self.windows.called = now;
        }
    }

    /// Whether something of its file is known not to have come into the font. A finished font whose glyphs have code names had
    /// others in its source.
    fn lacks(&mut self, font: u64) -> bool {
        let report = self.session.query("document.openReport", &json!({ "document": font })).unwrap_or_default();
        let warned = report.get("warnings").and_then(Value::as_array).is_some_and(|warnings| !warnings.is_empty());
        let finished = report.get("viewOnly").and_then(Value::as_bool) == Some(true);
        let mut documents = self.session.documents().iter();
        warned || finished && documents.any(|doc| doc.id == font && doc.font.glyphs.iter().any(|glyph| is_code_name(&glyph.name)))
    }

    /// Opens a font with an engine command, in a window of its own.
    pub(crate) fn open_with(&mut self, command: &str, params: &Value) {
        let before = self.session.active().map(|doc| doc.id);
        let open: Vec<u64> = self.session.documents().iter().map(|doc| doc.id).collect();
        match self.session.execute(command, params) {
            // One that is open already only comes to the front.
            Ok(_) => {
                let now = self.session.active().map(|doc| doc.id);
                self.windows.called = now.or(before);
                if let Some(new) = now.filter(|now| command == "file.open" && !open.contains(now)) {
                    self.font_is_there(new);
                }
            }
            Err(e) => self.cant_open(self.window.id, params, &e),
        }
        self.ctx.request_repaint();
    }

    /// Opens a font: beside the windows, as it can take long, or in place.
    pub(crate) fn open_font(&mut self, whose: Whose, params: &Value) {
        let mut params = params.clone();
        // A finished font keeps its names; What Is Missing offers the usual ones.
        if let Some(params) = params.as_object_mut()
            && params.get("path").and_then(Value::as_str).is_some_and(is_finished)
        {
            params.entry("keepGlyphNames").or_insert(Value::Bool(true));
        }
        if !self.open_beside(whose, &params) {
            self.open_with("file.open", &params);
        }
    }

    /// The font `new` was opened from a file: What Is Missing opens when not all of it came.
    pub(crate) fn font_is_there(&mut self, new: u64) {
        self.windows.lacks = Some(new).filter(|new| self.lacks(*new));
    }

    pub(crate) fn cant_open(&mut self, window: u64, params: &Value, why: &EngineError) {
        let words = params.get("path").and_then(Value::as_str).map_or_else(|| plain(why), |path| unopened(path, &plain(why)));
        self.notice(window, None, words);
    }

    /// The same font in one more window: the same tabs, the panels as here.
    pub(crate) fn new_window(&mut self) {
        self.note_workspaces();
        let id = self.windows.number();
        let mut window = self.window_like_this(id);
        // A tab of a pulled-out window stays in that window alone.
        if self.window.own.is_some() {
            window.stand.front = Front::Glyphs;
        }
        self.add(window);
        self.windows.to_front = Some(id);
        self.ctx.request_repaint();
    }

    /// One more window of the font in hand, with the panels and the tools as here.
    pub(crate) fn window_like_this(&mut self, id: u64) -> Window {
        let mut window = Window::new(id, self.window.font, &self.registry, &self.workspaces);
        window.stand = self.window.stand.clone();
        window.workspace = std::sync::Arc::clone(&self.window.workspace);
        window.folded.clone_from(&self.window.folded);
        window.workspace_id.clone_from(&self.window.workspace_id);
        window.noted.clone_from(&self.window.noted);
        window.leave_pulled_out();
        window.cameras = self.window.font.and_then(|font| self.desks.get(&font)).map(cameras).unwrap_or_default();
        window
    }

    pub(crate) fn add(&mut self, window: Window) {
        self.windows.order.push(window.id);
        self.beside.push(window);
    }

    /// Closes the window `id` before the next frame.
    pub(crate) fn drop_window(&mut self, id: u64) {
        self.windows.leaving.push(id);
        self.ctx.request_repaint();
    }

    pub(crate) fn bring(&mut self, id: u64) {
        self.windows.to_front = Some(id);
        self.ctx.request_repaint();
    }

    /// Whether `id` is the only window.
    pub(crate) fn is_last(&self, id: u64) -> bool {
        self.windows.order.iter().all(|other| *other == id)
    }

    /// Brings the windows in step with the open fonts, while nothing is drawn: closes those that are left or whose font is
    /// gone, gives every other font one, and brings the one asked for to the front.
    pub(crate) fn settle(&mut self) {
        self.answer_pastes();
        let mut leaving = std::mem::take(&mut self.windows.leaving);
        leaving.extend(self.all().filter(|window| window.font.is_some_and(|font| self.doc_of(font).is_none())).map(|window| window.id));
        for id in leaving {
            self.remove(id);
        }
        let fonts: Vec<u64> = self.session.documents().iter().map(|doc| doc.id).collect();
        for font in fonts {
            if self.window_of(font).is_some() {
                continue;
            }
            self.note_workspaces();
            // The start screen gives its place to the font.
            let start = self.all().find(|window| window.font.is_none()).map(|window| window.id);
            if let Some(start) = start.and_then(|id| self.window_mut(id)) {
                (start.font, start.say) = (Some(font), String::new());
            } else {
                let id = self.windows.number();
                let mut window = Window::new(id, Some(font), &self.registry, &self.workspaces);
                window.after = self.window.outer;
                window.leave_pulled_out();
                self.add(window);
            }
            self.give_desk(font);
        }
        // A Mac app without a window has no other place to say why a file didn't open.
        if self.windows.order.is_empty() && !self.window.say.is_empty() {
            self.windows.order.push(self.window.id);
        }
        if let Some(font) = self.windows.lacks.take()
            && let Some(window) = self.window_of(font).and_then(|id| self.window_mut(id))
        {
            // A dialog that opens before its window was drawn stands without it, and the window doesn't react.
            if window.viewport.is_some() {
                window.open("23.5.5");
            } else {
                self.windows.lacks = Some(font);
                self.ctx.request_repaint();
            }
        }
        if let Some(id) = self.windows.called.take().and_then(|font| self.window_of(font)) {
            self.windows.to_front = Some(id);
        }
        if let Some(id) = self.windows.to_front.take()
            && self.turn_to(id)
        {
            self.window.raise = true;
        }
    }

    fn remove(&mut self, id: u64) {
        if !self.windows.order.contains(&id) {
            return;
        }
        self.note_workspaces();
        if let Some(font) = self.window_mut(id).and_then(|window| window.font) {
            self.keep_font(font);
        }
        self.windows.order.retain(|other| *other != id);
        if self.window.id == id {
            let beside = self.windows.order.last().copied();
            if beside.is_none_or(|beside| !self.turn_to(beside)) {
                // The last window of a font leaves the start screen; that one leaves nothing, on a Mac.
                let start = Window::new(self.windows.number(), None, &self.registry, &self.workspaces);
                let gone = std::mem::replace(&mut self.window, start);
                if gone.font.is_some() {
                    self.windows.order.push(self.window.id);
                }
                self.beside.push(gone);
            }
            self.window.raise = true;
        }
        let Some(at) = self.beside.iter().position(|window| window.id == id) else { return };
        let gone = self.beside.remove(at);
        let Some(font) = gone.font.filter(|font| self.window_of(*font).is_none()) else { return };
        if self.in_front(font)
            && let Err(e) = self.session.execute("file.close", &json!({ "discard": [font] }))
        {
            log::warn!("the font of a closed window stays open: {e}");
        }
        self.desks.remove(&font);
        self.letters.forget(font);
    }

    /// Draws every window, then takes the one in front in hand.
    pub(crate) fn show_windows(&mut self, ui: &mut Ui) {
        let mut front = self.window.id;
        self.windows.front = front;
        for id in self.windows.order.clone() {
            if !self.turn_to(id) {
                continue;
            }
            let pressed = if self.windows.in_root(id) { self.show_in_root(ui) } else { self.show_beside(ui) };
            if pressed {
                front = id;
            }
        }
        let host = WindowHost::of(ui.ctx());
        let keys = host.key_window();
        // Only a change counts: without a window manager nothing ever tells that a window has the keys.
        if self.windows.keys.replace(keys) != Some(keys)
            && let Some(id) = self.owner(ui.ctx(), keys)
        {
            front = id;
            self.turn_to(id);
            let window = &mut self.window;
            window.part_in_front = window.viewports.iter().find(|(part, at)| **at == keys && window.open.contains(part)).map(|(part, _)| *part);
        }
        self.turn_to(front);
        // The command of a key arrives with the next frame of the root. A key pressed in another window doesn't ask for one.
        if keys != ViewportId::ROOT && is_there(ui.ctx(), keys) && ui.ctx().input_for(keys, |input| !input.raw.events.is_empty()) {
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    }

    fn show_in_root(&mut self, ui: &mut Ui) -> bool {
        if std::mem::take(&mut self.window.raise) {
            WindowHost::of(ui.ctx()).act(ViewportId::ROOT, WindowAction::Focus);
        }
        let title = self.title();
        if self.windows.title != title {
            ui.ctx().send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Title(title.clone()));
            self.windows.title = title;
        }
        self.window_body(ui)
    }

    fn show_beside(&mut self, ui: &mut Ui) -> bool {
        const LEAST: Vec2 = egui::vec2(800.0, 520.0);
        let id = self.window.id;
        let size = self.windows.size;
        // A window pulled out of the row stands where the tab was let go.
        let key = self.place_key(id).filter(|_| self.window.own.is_none());
        let had_place = key.as_ref().is_some_and(|key| self.kept.has_place(key));
        // A font that had a window before gets its place back; any other opens a step beside the last one.
        if let Some(previous) = self.window.after.take().filter(|_| !had_place) {
            self.window.place = Some(DocumentWindow::cascaded(ui, previous, size, self.window.cascade));
        }
        let mut shown = DocumentWindow::new(self.title()).id_salt(("font", id)).overlay(|overlay| overlay.size(size).min_size(LEAST));
        if let Some(key) = key {
            shown = shown.remember(SaveKey::named(key));
        }
        if std::mem::take(&mut self.window.raise) {
            shown = shown.raise();
        }
        if let Some(place) = self.window.place {
            shown = shown.first_placed(place);
        }
        let mut pressed = false;
        let shown = shown.show(ui, |ui, _| pressed = self.window_body(ui));
        self.window.cascade = shown.cascade;
        if shown.placed.is_some() {
            self.window.place = shown.placed;
        }
        if shown.close_requested.is_some() {
            self.leave(Then::Close(id));
        }
        pressed
    }

    /// craft's own questions and messages, such as those about a theme file, over the first window. While Settings is
    /// open its dialog draws them.
    fn show_craft_questions(&mut self, ui: &mut Ui) {
        let settings = |window: &Window| window.open.contains(&SETTINGS);
        let first = self.windows.order.first() == Some(&self.window.id);
        if first && !settings(&self.window) && !self.beside.iter().any(settings) {
            WindowDialogs::of(ui.ctx(), &WindowKey::main()).with(|host| host.run(ui));
        }
    }

    /// Draws the window in hand. `true` when it was pressed or typed in.
    fn window_body(&mut self, ui: &mut Ui) -> bool {
        let viewport = ui.ctx().viewport_id();
        self.window.viewport = Some(viewport);
        crate::fit::font_window(ui.ctx());
        let facts = WindowHost::of(ui.ctx()).facts(viewport);
        // Some systems don't tell where a window stands.
        self.window.inner = facts.as_ref().filter(|facts| facts.outer.is_some()).map(|facts| facts.inner);
        self.window.outer = facts.map(|facts| Rect::from_min_size(facts.outer.unwrap_or(facts.inner).min, facts.inner.size()));
        self.sort_tabs();
        let pressed = surfaces::pressed(ui);
        if pressed {
            self.window.part_in_front = None;
        }
        // Before the window is drawn: what this very click or key makes the font refuse stays.
        if surfaces::clicked_or_typed(ui) {
            self.window.stand.refused = None;
        }
        apart::hand_over(ui, &mut self.window.clips);
        finishing::let_go(ui.ctx(), self.finishing.is_some());
        finishing::keep_close_key(ui);
        self.keep_row_keys(ui.ctx());
        window::show(ui, self);
        self.show_craft_questions(ui);
        self.drop_tab();
        let ctx = ui.ctx();
        // Only a list keeps the arrow keys for itself; a field does too, but takes its own words from the clipboard.
        let list = ctx.memory(|memory| memory.focused().is_some() && memory.focus_lock_filter().is_some_and(|filter| filter.vertical_arrows));
        self.window.list_has_keys = list && !ctx.text_edit_focused();
        apart::note_field(ui, &mut self.window.fields);
        finishing::note(ctx, None, &mut self.window.typing);
        pressed
    }

    /// The window a viewport belongs to: its own, or the one that opened it.
    pub(crate) fn owner(&self, ctx: &Context, viewport: ViewportId) -> Option<u64> {
        // A panel can be pulled out of a window that was opened by another; more than a few steps are a circle.
        const STEPS: usize = 8;
        let mut at = viewport;
        for _ in 0..STEPS {
            if let Some(window) = self.all().find(|window| window.viewport == Some(at)) {
                return Some(window.id);
            }
            at = ctx.input(|input| input.raw.viewports.get(&at).and_then(|info| info.parent))?;
        }
        None
    }

    fn title(&self) -> String {
        self.doc().map_or_else(|| "GlyphCraft".to_owned(), DocState::shown_name)
    }
}

/// Whether the window `at` of the system is still drawn. A part's window can close in any frame, and egui makes an empty one
/// that nobody closes for whoever asks it about one that is gone (`input_for`, `viewport_for`), sends it something
/// (`send_viewport_cmd_to`) or wants it drawn (`request_repaint_of`). So ask this before, or name [`ViewportId::ROOT`]: with
/// it every window is drawn.
pub(crate) fn is_there(ctx: &Context, at: ViewportId) -> bool {
    at == ViewportId::ROOT || ctx.cumulative_pass_nr_for(at) > 0
}

fn cameras(desk: &Desk) -> window::Cameras {
    desk.tabs().iter().map(|tab| (tab.id, tab.camera)).collect()
}

/// Whether the app can run without a root window: everywhere but on X11.
pub fn rootless(backend: craft::host::target::Backend) -> bool {
    cfg!(any(target_os = "macos", windows)) || backend == craft::host::target::Backend::Wayland
}
