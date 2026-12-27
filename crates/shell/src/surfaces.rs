//! Windows and dialogs. A window is a window of the system that can stay open beside the work; a dialog asks something and
//! has its buttons at the foot.

use std::sync::Arc;

use craft::behavior::edit_history::Step;
use craft::ui::contract::{Bind, BodyCx, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::layout_components::Stack;
use craft::ui::runtime::commands::{CommandScope, Commands as _};
use craft::ui::runtime::measure;
use craft::ui::runtime::overlay::CloseReason;
use craft::ui::runtime::windows::WindowHost;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::shell::{ViewportWindow, ViewportWindowKind};
use egui::{Id, Key, Modifiers, Rect, ScrollArea, Sense, Ui, UiBuilder, vec2};
use glyphcraft_kit::controls::list_row;
use glyphcraft_kit::list::{self, Entry, Kind, MenuRow, Surface};
use glyphcraft_kit::{Cx, Look, Room, controls, gap, size, skeleton as skeletons};

use crate::apart;
use crate::app::{App, Split};
use crate::closing::Then;
use crate::rows::{REDO, UNDO};
use crate::undo::Steps;

/// The size a window opens with.
const WINDOW: egui::Vec2 = vec2(860.0, 600.0);
const WINDOW_LEAST: egui::Vec2 = vec2(480.0, 320.0);
const PAGES: f32 = 130.0;

/// The rows that open a part with another name than theirs.
const OPENED: &[(&str, &str)] = &[
    ("file.what-is-missing", "23.5.5"),
    ("file.new-export-project", "22.2.13"),
    ("file.import.metrics", "23.5.11"),
    ("font.check", "22.2.3"),
    ("glyph.create-component-from-selection", "23.2.8"),
    ("help.glyphcraft-help", "22.2.10"),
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
        return list::surfaces().iter().find(|surface| surface.kind != Kind::Dialog && surface.name == name);
    }
    if name == row.label {
        return None;
    }
    if row.id.starts_with(FILTERS.0) {
        return list::surface(FILTERS.1);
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
                    let (rect, response) = list_row(ui, at, at == now, size::CONTROL);
                    controls::words(ui, rect, &entry.name, Look::of(ui).text);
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
        let mut closed = false;
        app.window.at_work = Some(id);
        app.draw(|part| {
            closed = match surface.kind {
                Kind::Window => window(ui, surface, part),
                // By its number: craft counts dialogs, and one that follows another would get the window and the size of that one.
                Kind::Dialog | Kind::Panel => ui.push_id(surface.id, |ui| dialog(ui, surface, part)).inner,
            };
        });
        app.window.at_work = None;
        if closed {
            app.window.close(id);
        }
    }
}

impl App {
    /// Closes a panel, window or dialog that is told so first.
    pub(crate) fn close_part(&mut self, id: &'static str) {
        let at_work = self.window.at_work.replace(id);
        self.draw(|Split { window, cx, .. }| {
            if let Some(part) = window.parts.made(id).filter(|_| window.open.contains(&id)) {
                part.closed(&cx);
            }
        });
        self.window.at_work = at_work;
        self.window.close(id);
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
                let dialog = |id: &&'static str| list::surface(id).is_some_and(|surface| surface.kind == Kind::Dialog);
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

/// Undo and Redo of the font, where craft gives a window the keys: after a text field that has a step of its own.
/// While a change is being shown (`live`) the keys do nothing: Cancel takes it back.
fn undo(ui: &Ui, body: &mut BodyCx<'_>, cx: &Cx<'_>, steps: &Steps, live: bool) {
    let (back, forth) = (steps.next(UNDO).is_some(), steps.next(REDO).is_some());
    while let Some(step) = body.take_step(back, forth) {
        // A plain field has taken its own step back already.
        if live || apart::plain_field(ui.ctx()) {
            continue;
        }
        cx.row(if step == Step::Undo { UNDO } else { REDO });
    }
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

/// `true` when it was closed.
fn window(ui: &mut Ui, surface: &'static Surface, part: Split<'_>) -> bool {
    let Split { window, registry, cx, .. } = part;
    let shown = ViewportWindow::new(surface.name).kind(ViewportWindowKind::App).overlay(|overlay| overlay.size(WINDOW).min_size(WINDOW_LEAST)).show(
        ui,
        |ui, _| {
            window.viewports.insert(surface.id, ui.ctx().viewport_id());
            if pressed(ui) {
                window.part_in_front = Some(surface.id);
            }
            // The scope makes the window one that can take Undo.
            let _ = Stack::new().fill().command_scope(CommandScope::APP).show(ui, |ui, body| {
                apart::hand_over(ui, &mut window.clips);
                undo(ui, body, &cx, &window.steps, false);
                undo_unfocused(ui, &cx);
                egui::Frame::new().fill(Look::of(ui).pane).inner_margin(gap::M).show(ui, |ui| {
                    ui.set_min_size(ui.available_size());
                    window.parts.show(ui, surface.id, registry, &cx);
                });
                apart::keep(ui, &mut window.clips);
                apart::note_field(ui, &mut window.fields);
            });
        },
    );
    shown.close_requested.is_some()
}

/// Makes the window of a dialog higher when what it shows came after it had opened and `needs` more than the height it is
/// `given`. Asked once for each height in `grown`, because the system can refuse; a window never gets lower by itself.
fn grow(ui: &Ui, needs: f32, given: f32, grown: &mut f32) {
    if needs <= *grown + 1.0 {
        return;
    }
    *grown = needs;
    if needs > given + 1.0 {
        let window = ui.ctx().content_rect().size();
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(window.x, window.y + needs - given)));
    }
}

fn dialog(ui: &mut Ui, surface: &'static Surface, part: Split<'_>) -> bool {
    let Split { window, registry, cx, live, .. } = part;
    let buttons = surface.entries.first().map(|entry| list::buttons(entry)).unwrap_or_default();
    let role = |label: &str, strong: bool| match label {
        "Cancel" => DialogRole::Cancel,
        "Don’t Save" | "Skip" | "Not Now" | "No" | "Discard" => DialogRole::Alternate,
        _ if strong => DialogRole::Accept,
        _ => DialogRole::Other,
    };
    let mut ready = |label: &str| window.parts.of(surface.id, registry).is_none_or(|part| part.ready(label, &cx));
    let buttons: Vec<(&str, bool, bool)> = buttons.iter().map(|(label, strong)| (*label, *strong, ready(label))).collect();
    let mut shown_as =
        |label: &str| window.parts.of(surface.id, registry).and_then(|part| part.label(label, &cx)).unwrap_or_else(|| label.to_owned());
    let (buttons, words): (Vec<_>, Vec<String>) =
        buttons.into_iter().map(|button| (button, shown_as(button.0))).filter(|(_, words)| !words.is_empty()).unzip();
    let footer = buttons.iter().zip(words);
    let footer: Vec<FooterButton> =
        footer.map(|((label, strong, ready), words)| FooterButton::new(words, role(label, *strong)).enabled(*ready)).collect();
    // Without a state of its own the dialog would remember that it was closed, and not open a second time.
    let mut open = true;
    let room = window.parts.of(surface.id, registry).map_or(Room::Size([440.0, 300.0]), |part| part.room());
    let title = window.parts.of(surface.id, registry).and_then(|part| part.title(&cx)).unwrap_or_else(|| surface.name.to_owned());
    let shown = Dialog::new(title).opened(Bind::bound(&mut open)).viewport();
    let shown = match room {
        Room::Size(_) => shown.resizable(true),
        Room::Wide(_) => shown.resizable(false),
    };
    let opener = ui.ctx().viewport_id();
    // craft measures again only when it sees a change, which a list that fills its room doesn't show.
    let needs = window.grown.get(surface.id).map(|(_, style)| Arc::clone(style)).zip(match room {
        Room::Size(most) => Some(most),
        Room::Wide(_) => None,
    });
    let needs = needs.map(|(style, most)| {
        let ctx = ui.ctx().clone();
        measure::run(&ctx, || {
            let place = Rect::from_min_size(ui.max_rect().min, most.into());
            let mut inner = ui.new_child(UiBuilder::new().max_rect(place).sizing_pass().invisible().id_salt(("needs", surface.id)));
            inner.set_style(style);
            inner.set_width(place.width());
            window.parts.show(&mut inner, surface.id, registry, &cx);
            inner.min_rect().height()
        })
    });
    let shown = shown.buttons(footer).close_on_enter(buttons.iter().any(|(_, strong, ready)| *strong && *ready)).show(ui, |ui, body| {
        window.viewports.insert(surface.id, ui.ctx().viewport_id());
        if pressed(ui) {
            window.part_in_front = Some(surface.id);
        }
        apart::hand_over(ui, &mut window.clips);
        undo(ui, body, &cx, &window.steps, live);
        // The window opens as large as what this measures; from then on what stands in it fills the window.
        let measuring = measure::active(ui.ctx());
        // craft gives the body a height without an end; the window shows what lies in the clip.
        let given = ui.available_height().min(ui.clip_rect().bottom() - ui.cursor().top());
        match room {
            Room::Size([width, tallest]) if measuring => {
                ui.set_width(width);
                ui.set_max_height(tallest);
            }
            Room::Size(_) => {}
            Room::Wide(width) => ui.set_width(width),
        }
        window.parts.show(ui, surface.id, registry, &cx);
        if !measuring && ui.ctx().viewport_id() != opener {
            let grown = window.grown.entry(surface.id).or_insert_with(|| (0.0, Arc::clone(ui.style())));
            if let Some(needs) = needs {
                grow(ui, needs, given, &mut grown.0);
            }
        }
        apart::keep(ui, &mut window.clips);
        apart::note_field(ui, &mut window.fields);
    });
    if let Some((label, ..)) = shown.picked.and_then(|at| buttons.get(at)) {
        return window.parts.of(surface.id, registry).is_none_or(|part| part.press(label, &cx));
    }
    let escaped = matches!(shown.closed, Some(CloseReason::Escape));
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
