//! The drawing tools: a [`ToolSession`] of `glyphcraft-editing` gets the pointer and the keys in units of the open letter,
//! and changes the font. A drag is one step of Undo. It works after the window is drawn (`Cx::work`), so what it asks to
//! draw is seen in the next frame.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Event, PointerButton, Pos2, Response, Ui};
use glyphcraft_editing::ToolSession;
use glyphcraft_editing::target::EditTarget;
use glyphcraft_geom::Point;
use glyphcraft_kit::controls::escape;
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::{Desk, Front, Stand, Tool, Value};
use glyphcraft_tools::{Key, KeyEvent, Modifiers, Overlay, PointerEvent, PointerKind, View};

use crate::{BACKGROUND, GUIDES, Page};

#[derive(Default)]
pub(crate) struct Hand {
    tools: ToolSession,
    /// The tool the session was last given.
    given: Option<&'static str>,
    /// What the tool asks to draw, in units of the open letter.
    pub overlays: Vec<Overlay>,
    /// The only shapes whose nodes show, while *Focus on Selected Paths* is on.
    pub focus: Option<Vec<usize>>,
    /// A drag or a contour is unfinished, or a measured line stands: Esc belongs to the tool then.
    pub busy: bool,
    /// The size of a shape that a click asks for: `{command, params}`.
    pub asks: Option<Value>,
}

pub(crate) type Held = Rc<RefCell<Hand>>;

/// One thing the person did.
enum Did {
    Pointer(PointerEvent),
    Key(Key, Modifiers),
}

/// The tool of the session behind a button; `None` for those that don't draw in the open letter.
fn id_of(tool: Tool) -> Option<&'static str> {
    Some(match tool {
        Tool::Select => "select",
        Tool::Lasso => "lasso",
        Tool::Pen => "draw",
        Tool::Pencil => "pencil",
        Tool::Rectangle => "rectangle",
        Tool::Ellipse => "ellipse",
        Tool::Knife => "knife",
        Tool::Rotate => "rotate",
        Tool::Scale => "scale",
        Tool::Measure => "measurement",
        Tool::Text | Tool::Note | Tool::Hand | Tool::Zoom => return None,
    })
}

/// Hands what was done on the canvas to the tool. `doubles` is `false` for a double click that
/// opens a letter; the tool still hears that the button is up.
pub(crate) fn take(ui: &Ui, response: &Response, page: &Page<'_>, held: &Held, doubles: bool) {
    let cx = page.cx;
    let (Some(tool), Some(tab)) = (id_of(cx.tool()), cx.tab()) else { return };
    let Some((row, letter)) = tab.open_place().and_then(|place| page.plan.letter(place)) else { return };
    let origin = page.screen(letter.x, letter.baseline);
    let view = View::new(row.scale * page.camera.scale, Point::new(f64::from(origin.x), f64::from(origin.y)));
    let mut did = Vec::new();
    pointer(ui, response, view, doubles, &mut did);
    if !ui.ctx().egui_wants_keyboard_input() {
        keys(ui, held.borrow().busy, &mut did);
    }
    let fresh = held.borrow().given != Some(tool);
    if did.is_empty() && !fresh {
        return;
    }
    let target =
        EditTarget { glyph: Some(letter.glyph.clone()), layer: Some(row.master.clone()), master: Some(row.master.clone()), ..EditTarget::default() };
    let size = (f64::from(page.room.width()), f64::from(page.room.height()));
    let small = page.little_room(row, letter);
    let held = Rc::clone(held);
    ui.ctx().request_repaint();
    cx.work(move |session, desk, stand| held.borrow_mut().work(session, desk, stand, tool, target, (view, size, small), did));
}

impl Hand {
    #[allow(clippy::too_many_arguments)]
    fn work(
        &mut self,
        session: &mut Session,
        desk: &mut Desk,
        stand: &mut Stand,
        tool: &'static str,
        target: EditTarget,
        (view, size, small): (View, (f64, f64), bool),
        did: Vec<Did>,
    ) -> Option<String> {
        let Front::Tab(id) = stand.front else { return None };
        let tab = desk.tab_mut(id)?;
        let mut said = None;
        // What isn't seen can't be touched; the box around the selection always is.
        for (key, on) in [("guides", stand.on.contains(GUIDES)), ("background", stand.on.contains(BACKGROUND)), ("boundingBox", true)] {
            session.set_view_switch(key, on);
        }
        self.tools.set_view(view, Some(size));
        self.tools.set_little_room(small);
        if self.tools.edit_target() != &target {
            self.tools.set_edit_target(target);
        }
        if self.given != Some(tool) {
            match self.tools.select_tool(session, tool) {
                Ok(_) => self.given = Some(tool),
                Err(e) => said = Some(e),
            }
        }
        if *self.tools.selection() != tab.selection {
            self.tools.set_selection(session, tab.selection.clone());
        }
        for did in did {
            let report = match did {
                Did::Pointer(event) => self.tools.pointer(session, &[event]),
                Did::Key(key, mods) => self.tools.key(session, KeyEvent::press(key, mods)).map(|(report, _)| {
                    let _ = self.tools.key(session, KeyEvent::release(key, mods));
                    report
                }),
            };
            match report {
                Ok(report) => {
                    self.asks = report.dialog.filter(|dialog| dialog.get("command").is_some()).or(self.asks.take());
                    said = report.status.or_else(|| report.errors.into_iter().next()).or(said);
                }
                Err(e) => said = Some(e),
            }
        }
        let report = self.tools.report(session, Vec::new());
        (self.overlays, self.focus, self.busy) = (report.overlays, report.focus, report.busy || self.tools.open());
        tab.selection = report.selection;
        said
    }
}

/// What the pointer did in this frame, in units of the letter.
fn pointer(ui: &Ui, response: &Response, view: View, doubles: bool, did: &mut Vec<Did>) {
    let place = |at: Pos2| view.to_font(Point::new(f64::from(at.x), f64::from(at.y)));
    let (mods, pressed, released, down, latest, moved) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            mods(input.modifiers),
            pointer.button_pressed(PointerButton::Primary).then(|| pointer.press_origin()).flatten(),
            pointer.button_released(PointerButton::Primary),
            pointer.button_down(PointerButton::Primary),
            pointer.latest_pos(),
            pointer.delta() != egui::Vec2::ZERO,
        )
    });
    let mut say = |kind, at: Pos2| did.push(Did::Pointer(PointerEvent { kind, pos: place(at), mods }));
    // The press belongs to the canvas when nothing over it took it.
    let own = response.is_pointer_button_down_on() || response.drag_stopped() || response.clicked();
    if let Some(at) = pressed.filter(|_| own) {
        say(PointerKind::Down, at);
    }
    let Some(at) = latest else { return };
    if own && moved && (down || released) {
        say(PointerKind::Drag, at);
    }
    if own && released {
        say(PointerKind::Up, at);
        if doubles && response.double_clicked() {
            say(PointerKind::DoubleClick, at);
        }
    }
    if !own && moved && response.hovered() {
        say(PointerKind::Move, at);
    }
}

/// The keys held with another one. Off a Mac ⌘ is Control: with Alt it is ⌃, alone it is ⌘.
fn held_keys(m: egui::Modifiers) -> Modifiers {
    if cfg!(target_os = "macos") {
        return mods(m);
    }
    Modifiers { shift: m.shift, alt: m.alt, cmd: m.ctrl && !m.alt, ctrl: m.ctrl && m.alt }
}

fn mods(m: egui::Modifiers) -> Modifiers {
    Modifiers { shift: m.shift, alt: m.alt, cmd: m.command, ctrl: m.ctrl }
}

/// The keys of the tools: arrows move, Delete takes out, Tab goes to the next node. Esc is the tool's while it draws.
fn keys(ui: &Ui, busy: bool, did: &mut Vec<Did>) {
    if busy && escape(ui) {
        did.push(Did::Key(Key::Escape, Modifiers::NONE));
    }
    ui.input(|input| {
        for event in &input.events {
            let Event::Key { key, pressed: true, modifiers, .. } = event else { continue };
            let key = match key {
                egui::Key::ArrowLeft => Key::Left,
                egui::Key::ArrowRight => Key::Right,
                egui::Key::ArrowUp => Key::Up,
                egui::Key::ArrowDown => Key::Down,
                egui::Key::Delete => Key::Delete,
                egui::Key::Backspace => Key::Backspace,
                egui::Key::Tab => Key::Tab,
                egui::Key::Enter => Key::Return,
                _ => continue,
            };
            did.push(Did::Key(key, held_keys(*modifiers)));
        }
    });
}
