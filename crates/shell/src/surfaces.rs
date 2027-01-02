//! Windows and dialogs. A window is a window of the system that can stay open beside the work; a dialog asks something and
//! has its buttons at the foot.

use std::cell::RefCell;

use craft::behavior::edit_history::Step;
use craft::ui::contract::{BodyCx, ShowContainer as _};
use craft::ui::layout_components::Stack;
use craft::ui::runtime::commands::{CommandScope, Commands as _};
use craft::ui::runtime::env::WindowKey;
use craft::ui::runtime::memory::SaveKey;
use craft::ui::runtime::overlay::{Backdrop, CloseReason};
use craft::ui::runtime::windows::WindowHost;
use craft::ui::shell::WindowDialogs;
use craft::ui::shell::{ViewportWindow, ViewportWindowKind};
use egui::{Id, Key, Modifiers, ScrollArea, Sense, Ui, UiBuilder, vec2};
use glyphcraft_kit::controls::list_row;
use glyphcraft_kit::dialog::{Button, Dialog, Role};
use glyphcraft_kit::list::{self, Entry, Kind, MenuRow, Surface};
use glyphcraft_kit::{Ask, Cx, Look, Room, Way, controls, gap, handbook, ours, scrub, size, skeleton as skeletons, t};

use crate::apart;
use crate::app::{App, Drawing, Split};
use crate::closing::Then;
use crate::dialog;
use crate::finishing;
use crate::fit;
use crate::rows::{REDO, UNDO};
use crate::windows::SETTINGS;

/// Settings, Scripts and Extensions: the same for every font.
const OF_THE_APP: [&str; 3] = ["22.2.2", "22.2.11", "22.2.12"];
/// Contextual Alternates (22.2.18): the list of the rules beside their columns. Its size is kept, and it reaches to its edges.
const ALTERNATES: &str = "22.2.18";
const WINDOW_ALTERNATES: egui::Vec2 = vec2(1180.0, 660.0);
const WINDOW_ALTERNATES_LEAST: egui::Vec2 = vec2(640.0, 460.0);
/// Trace Pages (22.2.19): the lines of a page between the list of pages and its settings.
const TRACE_PAGES: &str = "22.2.19";
const WINDOW_TRACE_PAGES: egui::Vec2 = vec2(1180.0, 740.0);
const WINDOW_TRACE_PAGES_LEAST: egui::Vec2 = vec2(760.0, 540.0);
/// The size a window opens with.
const WINDOW: egui::Vec2 = vec2(860.0, 600.0);
const WINDOW_LEAST: egui::Vec2 = vec2(480.0, 320.0);
/// Font Info has a menu of pages beside its content.
const WINDOW_INFO: egui::Vec2 = vec2(980.0, 600.0);
/// The window Kerning Groups has a list and a grid side by side, and opens larger.
const WINDOW_GROUPS: egui::Vec2 = vec2(980.0, 640.0);
/// The window Checks has the list of its problems beside their pictures, two in a row at least.
const WINDOW_CHECKS: egui::Vec2 = vec2(980.0, 600.0);
const WINDOW_CHECKS_LEAST: egui::Vec2 = vec2(640.0, 420.0);
/// The window Compare has its list beside two letters or more.
const WINDOW_COMPARE: egui::Vec2 = vec2(980.0, 580.0);
const WINDOW_COMPARE_LEAST: egui::Vec2 = vec2(640.0, 420.0);
/// The window Proof has the sheets and their switches beside the pages.
const WINDOW_PROOF: egui::Vec2 = vec2(980.0, 690.0);
const WINDOW_PROOF_LEAST: egui::Vec2 = vec2(640.0, 480.0);
/// The window Tables has the list of the tables beside the chosen one.
const WINDOW_TABLES: egui::Vec2 = vec2(980.0, 560.0);
const WINDOW_TABLES_LEAST: egui::Vec2 = vec2(640.0, 420.0);
/// The window Links has the files beside the glyphs that use the chosen one.
const LINKS: &str = "22.2.20";
const WINDOW_LINKS: egui::Vec2 = vec2(932.0, 590.0);
const WINDOW_LINKS_LEAST: egui::Vec2 = vec2(640.0, 420.0);
/// The preview in a window of its own (22.2.17): the letters go to its edges, and its place is kept.
pub const PREVIEW: &str = "22.2.17";
const WINDOW_PREVIEW: egui::Vec2 = vec2(860.0, 420.0);
const WINDOW_PREVIEW_LEAST: egui::Vec2 = vec2(320.0, 160.0);
/// The windows that take the height of their page and scroll it themselves: craft keeps the height it measured first, and would
/// scroll a page that got lower.
const FITTED: [&str; 8] = ["22.2.1", "22.2.3", "22.2.4", "22.2.6", "22.2.7", LINKS, ALTERNATES, TRACE_PAGES];
const PAGES: f32 = 130.0;

/// The rows that open a part with another name than theirs.
const OPENED: &[(&str, &str)] = &[
    ("file.what-is-missing", "23.5.5"),
    ("file.new-export-project", "22.2.13"),
    ("file.import.metrics", "23.5.11"),
    ("file.import.trace-pages", TRACE_PAGES),
    ("font.check", "22.2.3"),
    ("glyph.create-component-from-selection", "23.2.8"),
    ("glyph.add-glyphs", "23.2.1"),
    ("path.transformations", "20.1.9"),
];
/// The menu of the filters: its rows with … open the filter window.
const FILTERS: (&str, &str) = ("filter.", "23.1.1");

/// The panel, window or dialog a menu row opens: the one with its name. Only a row with … and one of the Window menu does.
pub fn opened_by(row: &MenuRow) -> Option<&'static Surface> {
    if let Some((_, id)) = OPENED.iter().find(|(id, _)| *id == row.id) {
        return list::surface(id);
    }
    let name = row.label.trim_end_matches('…');
    if row.id.starts_with("window.") {
        return list::surfaces().iter().find(|surface| !surface.kind.asks() && surface.name == name);
    }
    if name == row.label {
        return None;
    }
    if row.id.starts_with(FILTERS.0) {
        // A filter planned for later has nothing in the window: its row is gray, with the hint of such rows.
        return (!row.later).then(|| list::surface(FILTERS.1)).flatten();
    }
    list::surfaces().iter().find(|surface| surface.kind != Kind::Panel && surface.name == name)
}

/// What a part of the list shows until the app has it.
pub fn skeleton(ui: &mut Ui, id: &str) {
    let entries: Vec<&'static Entry> = match list::surface(id) {
        Some(surface) => surface.entries.clone(),
        None => list::entry(id).into_iter().collect(),
    };
    let several = entries.len() > 1 && list::surface(id).is_some_and(|surface| surface.kind == Kind::Window);
    if !several {
        if let Some(entry) = entries.first() {
            scrolled(ui, entry);
        }
        return;
    }
    // A window with pages has them at its left.
    let key = Id::unique(("page", id));
    let mut now: usize = ui.data(|data| data.get_temp(key)).unwrap_or(0);
    ui.horizontal_top(|ui| {
        let height = ui.available_height();
        ui.allocate_ui(vec2(PAGES, height), |ui| {
            ui.set_width(PAGES);
            ui.vertical(|ui| {
                for (at, entry) in entries.iter().enumerate() {
                    let (rect, response) = list_row(ui, at, at == now, size::control());
                    controls::words(ui, rect, ours(&entry.name), Look::of(ui).text);
                    if response.clicked() {
                        now = at;
                    }
                }
            });
        });
        let (line, _) = ui.allocate_exact_size(vec2(1.0, height), Sense::hover());
        ui.painter().vline(line.center().x, line.y_range(), Look::of(ui).rule());
        ui.vertical(|ui| {
            if let Some(entry) = entries.get(now) {
                scrolled(ui, entry);
            }
        });
    });
    ui.data_mut(|data| data.insert_temp(key, now));
}

fn scrolled(ui: &mut Ui, entry: &'static Entry) {
    ScrollArea::vertical().id_salt(&entry.id).auto_shrink([false, true]).show(ui, |ui| skeletons::show(ui));
}

/// Shows every window and dialog that is open.
pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    // An open dialog would keep the app from ending.
    if app.gone {
        return;
    }
    for id in app.window.open.clone() {
        let Some(surface) = list::surface(id) else { continue };
        // It is drawn in the window that asked it.
        if app.window.asker(id).is_some() {
            continue;
        }
        let shown = match surface.kind {
            Kind::Window => window(ui, surface, app),
            Kind::Dialog | Kind::Question | Kind::Panel => vec![at_work(app, surface, |part| dialog(ui, surface, part, false))],
        };
        // Only now: what a part asks for can draw, too.
        for Shown { id, drawn, closed } in shown {
            app.window.at_work = Some(id);
            app.after_draw(drawn);
            app.window.at_work = None;
            if closed && surface.kind == Kind::Window {
                app.close_part(id);
            } else if closed {
                app.close_asked_by(id);
                app.window.close(id);
            }
        }
    }
}

/// A window or dialog as it was drawn, what it asked for, and whether it was closed.
struct Shown {
    id: &'static str,
    drawn: Drawing,
    closed: bool,
}

fn at_work(app: &mut App, surface: &'static Surface, draw: impl FnOnce(Split<'_>) -> bool) -> Shown {
    let mut closed = false;
    app.window.at_work = Some(surface.id);
    let drawn = app.only_draw(|part| closed = draw(part));
    app.window.at_work = None;
    Shown { id: surface.id, drawn, closed }
}

impl App {
    /// Closes a panel, window or dialog that is told so first.
    pub(crate) fn close_part(&mut self, id: &'static str) {
        if self.finish_first(crate::finishing::After::ClosePart(id)) {
            return;
        }
        if self.asks_to_close(id) {
            return;
        }
        let then = self.after_losing(id);
        self.close_asked_by(id);
        let at_work = self.window.at_work.replace(id);
        self.draw(|Split { window, cx, .. }| {
            if let Some(part) = window.parts.made(id).filter(|_| window.open.contains(&id)) {
                part.closed(&cx);
            }
        });
        self.window.at_work = at_work;
        self.window.close(id);
        if let Some(then) = then {
            self.leave(then);
        }
    }

    /// Closes the questions that hang in the window `id`.
    fn close_asked_by(&mut self, id: &str) {
        let asked: Vec<&'static str> = self.window.open.iter().copied().filter(|part| self.window.asker(part) == Some(id)).collect();
        for question in asked {
            self.close_part(question);
        }
    }

    /// Takes back a change that is shown but not confirmed in a font that `then` closes or reverts: its dialog closes, a
    /// drag ends. A save can't end before that.
    pub(crate) fn take_back(&mut self, then: Then) {
        let here = self.window.id;
        let windows: Vec<u64> = match then {
            Then::Quit => self.windows.order.clone(),
            Then::Close(id) => vec![id],
            Then::Revert(font) => self.all().filter(|window| window.font == Some(font)).map(|window| window.id).collect(),
        };
        for id in windows {
            if self.changing().is_some() && self.turn_to(id) && self.changing() == self.window.font {
                let dialog = |id: &&'static str| list::surface(id).is_some_and(|surface| surface.kind.asks());
                for part in self.window.open.clone().into_iter().filter(dialog) {
                    self.close_part(part);
                }
            }
        }
        self.turn_to(here);
        let Some(font) = self.changing() else { return };
        let goes = match then {
            Then::Quit => true,
            Then::Close(id) => self.window_mut(id).is_some_and(|window| window.font == Some(font)) && !self.shown_beside(font, id),
            Then::Revert(reverted) => reverted == font,
        };
        if goes && let Err(e) = self.session.cancel() {
            log::warn!("a change that was not confirmed: {e}");
        }
    }

    /// The font in which a change is shown that is not confirmed yet.
    pub(crate) fn changing(&self) -> Option<u64> {
        self.session.active().filter(|_| !self.session.can_end_save()).map(|doc| doc.id)
    }
}

/// Whether the window being drawn was pressed or typed in.
pub fn pressed(ui: &Ui) -> bool {
    ui.input(|input| input.pointer.any_pressed() || input.events.iter().any(|event| matches!(event, egui::Event::Key { .. })))
}

/// Whether the window being drawn got a click or a key in this frame: the press alone, not the release that follows it.
pub fn clicked_or_typed(ui: &Ui) -> bool {
    ui.input(|input| input.pointer.any_pressed() || input.events.iter().any(|event| matches!(event, egui::Event::Key { pressed: true, .. })))
}

/// Undo and Redo of the font, where craft gives a window the keys: after a text field that has a step of its own.
/// While a change is being shown (`live`) the keys do nothing: Cancel takes it back. `true` when craft gave a step.
fn undo(ui: &Ui, body: &mut BodyCx<'_>, cx: &Cx<'_>, (back, forth): (bool, bool), live: bool) -> bool {
    let mut given = false;
    while let Some(step) = body.take_step(back, forth) {
        given = true;
        // A plain field has taken its own step back already.
        if live || apart::plain_field(ui.ctx()) {
            continue;
        }
        cx.row(if step == Step::Undo { UNDO } else { REDO });
    }
    given
}

/// The same where no text field has the cursor: craft gives Undo only to a control that has the keys and knows this window.
fn undo_unfocused(ui: &Ui, cx: &Cx<'_>) {
    if !controls::fresh(ui) || WindowHost::of(ui.ctx()).typing() {
        return;
    }
    let taken = |modifiers| ui.input_mut(|input| input.consume_key(modifiers, Key::Z));
    // The one with more keys first: the other would take it too.
    if taken(Modifiers::COMMAND | Modifiers::SHIFT) {
        cx.row(REDO);
    } else if taken(Modifiers::COMMAND) {
        cx.row(UNDO);
    }
}

/// The **?** at the lower start of a window, over what is there: nothing moves for it.
fn help_corner(ui: &mut Ui, page: &str) {
    // What is seen of it: a window that scrolls has no lower edge of its own.
    let area = ui.max_rect().intersect(ui.clip_rect());
    let at = egui::Rect::from_min_size(
        egui::pos2(area.left() + gap::m(), area.bottom() - gap::m() - size::control()),
        vec2(size::control(), size::control()),
    );
    let at = Way::of(area).rect(at);
    let mut corner = ui.new_child(UiBuilder::new().max_rect(at).id_salt("help"));
    if controls::help_button(&mut corner)
        && let Err(e) = handbook::open(page)
    {
        log::warn!("{e}");
    }
}

/// Draws a window, and in it the questions it asked.
fn window(ui: &mut Ui, surface: &'static Surface, app: &mut App) -> Vec<Shown> {
    let asked: Vec<&'static Surface> =
        app.window.open.iter().filter(|id| app.window.asker(id) == Some(surface.id)).filter_map(|id| list::surface(id)).collect();
    let fits = FITTED.contains(&surface.id);
    let size = match surface.id {
        "22.1" => WINDOW_INFO,
        "22.2.14" => WINDOW_GROUPS,
        "22.2.3" => WINDOW_CHECKS,
        "22.2.4" => WINDOW_COMPARE,
        "22.2.6" => WINDOW_PROOF,
        "22.2.7" => WINDOW_TABLES,
        LINKS => WINDOW_LINKS,
        PREVIEW => WINDOW_PREVIEW,
        ALTERNATES => WINDOW_ALTERNATES,
        TRACE_PAGES => WINDOW_TRACE_PAGES,
        _ => WINDOW,
    };
    // The preview is a drawing area: it needs no more room.
    let size = if surface.id == PREVIEW { size } else { vec2(size.x, size::opening(size.y)) };
    let least = match surface.id {
        "22.2.3" => WINDOW_CHECKS_LEAST,
        "22.2.4" => WINDOW_COMPARE_LEAST,
        "22.2.6" => WINDOW_PROOF_LEAST,
        "22.2.7" => WINDOW_TABLES_LEAST,
        LINKS => WINDOW_LINKS_LEAST,
        PREVIEW => WINDOW_PREVIEW_LEAST,
        ALTERNATES => WINDOW_ALTERNATES_LEAST,
        TRACE_PAGES => WINDOW_TRACE_PAGES_LEAST,
        _ => WINDOW_LEAST,
    };
    let bare = [PREVIEW, ALTERNATES, TRACE_PAGES].contains(&surface.id);
    // A window that shows one font names it.
    let font = app.window.font;
    let title = match app.session.documents().iter().find(|doc| Some(doc.id) == font) {
        Some(doc) if !OF_THE_APP.contains(&surface.id) => format!("{}: {}", t(surface.name), doc.shown_name()),
        _ => t(surface.name).to_owned(),
    };
    let mut shown = ViewportWindow::new(title)
        .kind(ViewportWindowKind::App)
        .overlay(move |overlay| overlay.size(size).min_size(least).body_scroll(!fits && !bare));
    if bare {
        let key = match surface.id {
            PREVIEW => "glyphcraft.window_preview",
            TRACE_PAGES => "glyphcraft.window_trace_pages",
            _ => "glyphcraft.window_alternates",
        };
        shown = shown.remember(SaveKey::named(key));
    }
    // A dialog, such as that of a filter, keeps every other window still. Settings changes no font and lies over it.
    let over_dialog = surface.id == SETTINGS && app.window.over_dialog(SETTINGS);
    if over_dialog {
        shown = shown.app_modal(Backdrop::None);
    }
    let anew = if surface.id == SETTINGS { app.window.settings_anew } else { 0 };
    let mut all = Vec::new();
    // By its number: the title changes with the font's name.
    let waits = app.finishing.is_some();
    let losing = app.is_losing(surface.id);
    let mut lost = false;
    let mut within = |ui: &mut Ui| {
        finishing::let_go(ui.ctx(), waits);
        all.push(at_work(app, surface, |Split { window, registry, cx, live, .. }| {
            window.viewports.insert(surface.id, ui.ctx().viewport_id());
            fit::on_screen(ui.ctx());
            if pressed(ui) {
                window.part_in_front = Some(surface.id);
            }
            if clicked_or_typed(ui) {
                cx.ask(Ask::Heard);
            }
            // The scope makes the window one that can take Undo.
            let _ = Stack::new().fill().command_scope(CommandScope::APP).show(ui, |ui, body| {
                apart::hand_over(ui, &mut window.clips);
                // A question keeps the window behind it still.
                if asked.is_empty() && !losing {
                    let own = |back| window.parts.held(surface.id).is_some_and(|part| part.has_step(back, &cx));
                    let steps = (own(true) || window.steps.next(UNDO).is_some(), own(false) || window.steps.next(REDO).is_some());
                    // craft leaves a key it gave in `ui.input`: one press is one step.
                    if !undo(ui, body, &cx, steps, live) && !live {
                        undo_unfocused(ui, &cx);
                    }
                }
                egui::Frame::new().fill(Look::of(ui).pane).inner_margin(if bare { 0.0 } else { gap::m() }).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    let ground = finishing::ground(ui);
                    fit::hints(&ui.ctx().clone(), || window.parts.show(ui, surface.id, registry, &cx));
                    finishing::beside(ui.ctx(), ground);
                });
                apart::keep(ui, &mut window.clips);
                apart::note_field(ui, &mut window.fields);
                finishing::note(ui.ctx(), None, &mut window.typing);
            });
            false
        }));
        // In a child of its own: what it would take under the content, which fills the window, had craft lay out every frame twice.
        let mut over = ui.new_child(UiBuilder::new().max_rect(ui.max_rect()).id_salt("questions"));
        if asked.is_empty()
            && let Some(page) = handbook::of(surface.id)
        {
            help_corner(&mut over, page);
        }
        for question in &asked {
            all.push(at_work(app, question, |part| dialog(&mut over, question, part, true)));
        }
        lost |= app.ask_to_lose(&mut over, surface.id);
        // craft's own questions and messages, such as those about a theme file, are about what is done in Settings.
        if surface.id == SETTINGS {
            WindowDialogs::of(over.ctx(), &WindowKey::main()).with(|host| host.run(&mut over));
        }
    };
    let shown = ui.push_id((surface.id, anew), |ui| shown.show(ui, |ui, _| glyphcraft_kit::apart(|| within(ui)))).inner;
    // craft closes a window that lies over a dialog on Esc; Settings stays, as it does with no dialog under it.
    let closes = shown.close_requested.is_some_and(|why| !(over_dialog && matches!(why, CloseReason::Escape)));
    if (lost || closes)
        && let Some(window) = all.first_mut()
    {
        window.closed = true;
    }
    all
}

/// Draws a dialog or a question; `inside` for one that hangs in a window that isn't the font's. `true` when it was closed.
fn dialog(ui: &mut Ui, surface: &'static Surface, part: Split<'_>, inside: bool) -> bool {
    let Split { window, registry, cx, live, .. } = part;
    let entry = surface.entries.first();
    let loses = entry.and_then(|entry| entry.loses.as_deref());
    // The label of each button in the list, and the button.
    let mut buttons = Vec::new();
    for (label, strong) in entry.map(|entry| list::buttons(entry)).unwrap_or_default() {
        let role = match label {
            _ if loses == Some(label) => Role::Loses,
            _ if strong => Role::Action,
            "Cancel" => Role::Cancel,
            _ => Role::Other,
        };
        let part = window.parts.of(surface.id, registry);
        let (words, ready) = part.map_or((None, true), |part| (part.label(label, &cx), part.ready(label, &cx)));
        let words = words.unwrap_or_else(|| label.into());
        if !words.is_empty() {
            buttons.push((label, Button::new(words, role).ready(ready)));
        }
    }
    let (labels, buttons): (Vec<_>, Vec<_>) = buttons.into_iter().unzip();
    let part = window.parts.of(surface.id, registry);
    let aside = part.as_ref().is_some_and(|part| part.stands_aside());
    let part = window.parts.of(surface.id, registry);
    let (room, title) = part.map_or((Room::Size([440.0, 300.0]), None), |part| {
        // What it is about can decide how wide it is.
        let title = part.title(&cx);
        (part.room(), title)
    });
    let asked = Dialog {
        key: surface.id,
        title: title.unwrap_or_else(|| surface.name.into()),
        question: surface.kind == Kind::Question,
        aside,
        room,
        buttons,
    };
    let shared = RefCell::new(&mut *window);
    let mut options = |ui: &mut Ui| {
        if let Ok(mut window) = shared.try_borrow_mut()
            && let Some(part) = window.parts.of(surface.id, registry)
        {
            part.options(ui, &cx);
        }
    };
    let own = ui.ctx().viewport_id();
    let mut content = |ui: &mut Ui, body: Option<&mut BodyCx<'_>>| {
        let Ok(mut window) = shared.try_borrow_mut() else { return };
        let window = &mut **window;
        let Some(body) = body else { return window.parts.show(ui, surface.id, registry, &cx) };
        // The window it hangs in has the keys and closes, not the question.
        if !inside {
            window.viewports.insert(surface.id, ui.ctx().viewport_id());
            if pressed(ui) {
                window.part_in_front = Some(surface.id);
            }
        }
        if clicked_or_typed(ui) {
            cx.ask(Ask::Heard);
        }
        apart::hand_over(ui, &mut window.clips);
        undo(ui, body, &cx, (window.steps.next(UNDO).is_some(), window.steps.next(REDO).is_some()), live);
        window.parts.show(ui, surface.id, registry, &cx);
        apart::keep(ui, &mut window.clips);
        apart::note_field(ui, &mut window.fields);
    };
    // A question is a layer in its window, and its fields are fields of that.
    let shown = dialog::show(ui, &asked, &mut options, &mut |ui, body| {
        if ui.ctx().viewport_id() == own { content(ui, body) } else { glyphcraft_kit::apart(|| content(ui, body)) }
    });
    if let Some(label) = shown.picked.and_then(|at| labels.get(at)) {
        // What it would do can't be done now, and it keeps what was set in it.
        if cx.stand.busy && surface.kind.asks() && *label != "Cancel" {
            return false;
        }
        return window.parts.of(surface.id, registry).is_none_or(|part| part.press(label, &cx));
    }
    let escaped = matches!(shown.closed, Some(CloseReason::Escape));
    // An Esc in a drag on a number is for the drag alone.
    if escaped && scrub::keep_escape(ui.ctx()) {
        return false;
    }
    if escaped && window.parts.made(surface.id).is_some_and(|part| part.escape()) {
        ui.ctx().request_repaint();
        return false;
    }
    let closed = shown.closed.is_some();
    if closed && let Some(part) = window.parts.made(surface.id) {
        part.closed(&cx);
    }
    closed
}
