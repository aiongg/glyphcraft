//! `ToolBridge`: the canvas's active tool. It turns what craft's `ToolHost` hands it into `glyphcraft_tools` events in
//! the edited glyph's font units and posts them as `Msg::Tool`; the toolbox runs in `drain` (`super::apply`).
//!
//! The press, drags and release of the primary button are the toolbox's `down`, `drag` and `up`; a second press in a
//! click run adds a `doubleclick` after its `up`. Hover is `move`. Modifier changes while the pointer stands still,
//! arrows, Enter, Escape, the deletes, the tool letters and Space reach the toolbox as its keys.
//!
//! While something else on the canvas has the pointer (a guide on its way out of a ruler), the tools hear nothing: an
//! input of theirs would end the change that is being made. Escape is handed on to it (`take_escape`).

use craft::behavior::{CancelReason, Cursor, CursorIcon, PointerButton};
use craft::keymap::{Chord, Key as CKey, Mods};
use craft::ui::canvas::{CanvasTool, ToolAction, ToolClaims, ToolContext, ToolKey, ToolPath, ToolPointer};
use craft::ui::primitives::Draw;
use glyphcraft_tools::{Key, KeyEvent, Modifiers, PointerEvent, PointerKind};

use super::ToolInput;
use crate::app::Msg;
use crate::canvas::ActiveTool;
use crate::canvas::camera::Camera;

const ALT_SHIFT: Mods = Mods { shift: true, ..Mods::ALT };

/// The chords the tools take from the app's shortcuts beside the plain deletes: the tool letters (Shift steps through
/// a shared letter), `G` (a guide along the measurement ruler), Space and Cmd+Space (the Hand and the Zoom tool while
/// held), Tab and Shift+Tab (select the next or previous object), and Delete with Shift, Alt or both.
const KEYS: &[Chord] = &[
    Chord::new(Mods::NONE, CKey::V),
    Chord::new(Mods::SHIFT, CKey::V),
    Chord::new(Mods::NONE, CKey::P),
    Chord::new(Mods::NONE, CKey::B),
    Chord::new(Mods::SHIFT, CKey::B),
    Chord::new(Mods::NONE, CKey::X),
    Chord::new(Mods::SHIFT, CKey::X),
    Chord::new(Mods::NONE, CKey::F),
    Chord::new(Mods::SHIFT, CKey::F),
    Chord::new(Mods::NONE, CKey::T),
    Chord::new(Mods::NONE, CKey::H),
    Chord::new(Mods::NONE, CKey::Z),
    Chord::new(Mods::NONE, CKey::E),
    Chord::new(Mods::NONE, CKey::R),
    Chord::new(Mods::NONE, CKey::S),
    Chord::new(Mods::NONE, CKey::L),
    Chord::new(Mods::NONE, CKey::I),
    Chord::new(Mods::NONE, CKey::A),
    Chord::new(Mods::SHIFT, CKey::A),
    Chord::new(Mods::NONE, CKey::G),
    Chord::new(Mods::NONE, CKey::Space),
    Chord::new(Mods::CMD, CKey::Space),
    Chord::new(Mods::NONE, CKey::Tab),
    Chord::new(Mods::SHIFT, CKey::Tab),
    Chord::new(Mods::SHIFT, CKey::Delete),
    Chord::new(Mods::SHIFT, CKey::Backspace),
    Chord::new(Mods::ALT, CKey::Delete),
    Chord::new(Mods::ALT, CKey::Backspace),
    Chord::new(ALT_SHIFT, CKey::Delete),
    Chord::new(ALT_SHIFT, CKey::Backspace),
];

/// The chords the tools take where a place reads the letters: those of [`KEYS`] that are no letter.
const PLACE_KEYS: &[Chord] = &[
    Chord::new(Mods::NONE, CKey::Space),
    Chord::new(Mods::CMD, CKey::Space),
    Chord::new(Mods::NONE, CKey::Tab),
    Chord::new(Mods::SHIFT, CKey::Tab),
    Chord::new(Mods::SHIFT, CKey::Delete),
    Chord::new(Mods::SHIFT, CKey::Backspace),
    Chord::new(Mods::ALT, CKey::Delete),
    Chord::new(Mods::ALT, CKey::Backspace),
    Chord::new(ALT_SHIFT, CKey::Delete),
    Chord::new(ALT_SHIFT, CKey::Backspace),
];

/// [`PLACE_KEYS`], and the letters that belong to the drag under way: `G`, also with the Shift that keeps the ruler level.
const PLACE_DRAG_KEYS: &[Chord] = &[
    Chord::new(Mods::NONE, CKey::G),
    Chord::new(Mods::SHIFT, CKey::G),
    Chord::new(Mods::NONE, CKey::Space),
    Chord::new(Mods::CMD, CKey::Space),
    Chord::new(Mods::NONE, CKey::Tab),
    Chord::new(Mods::SHIFT, CKey::Tab),
    Chord::new(Mods::SHIFT, CKey::Delete),
    Chord::new(Mods::SHIFT, CKey::Backspace),
    Chord::new(Mods::ALT, CKey::Delete),
    Chord::new(Mods::ALT, CKey::Backspace),
    Chord::new(ALT_SHIFT, CKey::Delete),
    Chord::new(ALT_SHIFT, CKey::Backspace),
];

/// The chords the TrueType Instructor takes: every plain letter (its instruction keys, and no letter switches tools
/// while it is active), the pixel-size keys, and from [`KEYS`] Space, Cmd+Space, Tab and Shift+Tab.
const INSTRUCTOR_KEYS: &[Chord] = &[
    Chord::new(Mods::NONE, CKey::A),
    Chord::new(Mods::NONE, CKey::B),
    Chord::new(Mods::NONE, CKey::C),
    Chord::new(Mods::NONE, CKey::D),
    Chord::new(Mods::NONE, CKey::E),
    Chord::new(Mods::NONE, CKey::F),
    Chord::new(Mods::NONE, CKey::G),
    Chord::new(Mods::NONE, CKey::H),
    Chord::new(Mods::NONE, CKey::I),
    Chord::new(Mods::NONE, CKey::J),
    Chord::new(Mods::NONE, CKey::K),
    Chord::new(Mods::NONE, CKey::L),
    Chord::new(Mods::NONE, CKey::M),
    Chord::new(Mods::NONE, CKey::N),
    Chord::new(Mods::NONE, CKey::O),
    Chord::new(Mods::NONE, CKey::P),
    Chord::new(Mods::NONE, CKey::Q),
    Chord::new(Mods::NONE, CKey::R),
    Chord::new(Mods::NONE, CKey::S),
    Chord::new(Mods::NONE, CKey::T),
    Chord::new(Mods::NONE, CKey::U),
    Chord::new(Mods::NONE, CKey::V),
    Chord::new(Mods::NONE, CKey::W),
    Chord::new(Mods::NONE, CKey::X),
    Chord::new(Mods::NONE, CKey::Y),
    Chord::new(Mods::NONE, CKey::Z),
    Chord::new(Mods::NONE, CKey::Period),
    Chord::new(Mods::NONE, CKey::Comma),
    Chord::new(Mods::NONE, CKey::Minus),
    Chord::new(Mods::NONE, CKey::Plus),
    Chord::new(Mods::NONE, CKey::Equals),
    Chord::new(Mods::NONE, CKey::Space),
    Chord::new(Mods::CMD, CKey::Space),
    Chord::new(Mods::NONE, CKey::Tab),
    Chord::new(Mods::SHIFT, CKey::Tab),
];

/// The canvas's active tool over the toolbox.
#[derive(Debug, Default)]
pub struct ToolBridge {
    /// The camera of this pass.
    camera: Option<Camera>,
    /// What the tool posted since the last `take_sent`.
    sent: Vec<Msg>,
    /// The modifiers last posted.
    mods: Option<Modifiers>,
    /// Space went down and its release has not been posted.
    space: bool,
    /// The TrueType Instructor is the chosen tool: it takes [`INSTRUCTOR_KEYS`].
    instructor: bool,
    /// The canvas stands in a place: the tools take [`PLACE_KEYS`], and [`PLACE_DRAG_KEYS`] during a drag.
    in_place: bool,
    /// Delete is for another part of the window: the tools hear none, and [`ActiveTool::take_delete`] says that it came.
    aside: bool,
    deleted: bool,
    /// Delete or Backspace came in this pass.
    heard: bool,
    /// Something is open over the window, whose Escape it is.
    covered: bool,
    /// The pointer's shape over the canvas.
    cursor: CursorIcon,
    /// A button of the pointer is down, or came up in this pass.
    button_down: bool,
    /// The press under way is the tool's.
    pressed: bool,
    /// Escape came while something else had the pointer.
    escaped: bool,
    /// A frame of Crop Picture stands on the canvas.
    cropping: bool,
    /// Enter (`true`) or Escape came for it.
    crop_end: Option<bool>,
    /// The keys pressed in this pass that [`presses`] gives.
    presses: Vec<(Key, Modifiers)>,
}

/// An arrow, Delete or Backspace as the tools know it, with its modifiers as [`key_mods`] gives them.
pub fn tool_key(key: egui::Key, m: egui::Modifiers) -> Option<(Key, Modifiers)> {
    let key = match key {
        egui::Key::ArrowLeft => Key::Left,
        egui::Key::ArrowRight => Key::Right,
        egui::Key::ArrowUp => Key::Up,
        egui::Key::ArrowDown => Key::Down,
        egui::Key::Delete => Key::Delete,
        egui::Key::Backspace => Key::Backspace,
        _ => return None,
    };
    Some((key, event_mods(m)))
}

/// The modifiers of a key event as [`key_mods`] gives them.
fn event_mods(m: egui::Modifiers) -> Modifiers {
    Modifiers { shift: m.shift, alt: m.alt, cmd: m.command, ctrl: cfg!(target_os = "macos") && m.ctrl }
}

/// The presses of arrows, Delete, Backspace, Enter and Escape among `events`, each with the modifiers it came with.
pub fn presses(events: &[egui::Event]) -> Vec<(Key, Modifiers)> {
    let press = |event: &egui::Event| {
        let egui::Event::Key { key, pressed: true, modifiers, .. } = event else { return None };
        match key {
            egui::Key::Enter => Some((Key::Return, event_mods(*modifiers))),
            egui::Key::Escape => Some((Key::Escape, event_mods(*modifiers))),
            _ => tool_key(*key, *modifiers),
        }
    };
    events.iter().filter_map(press).collect()
}

fn is_arrow(key: Key) -> bool {
    matches!(key, Key::Left | Key::Right | Key::Up | Key::Down)
}

/// Modifiers of a pointer event. Off the Mac, Control is the command key and also counts as `ctrl`, which suspends
/// snapping; the toolbox's keyboard knows which keys hold a tool.
pub fn pointer_mods(m: Mods) -> Modifiers {
    let ctrl = if cfg!(target_os = "macos") { m.ctrl } else { m.ctrl || m.cmd };
    Modifiers { shift: m.shift, alt: m.alt, cmd: m.cmd, ctrl }
}

/// Modifiers of a key. Off the Mac, Control is the command key only: `Ctrl+Right` steps by the largest increment.
pub fn key_mods(m: Mods) -> Modifiers {
    Modifiers { shift: m.shift, alt: m.alt, cmd: m.cmd, ctrl: m.ctrl }
}

impl ToolBridge {
    /// Something else has the pointer.
    fn elsewhere(&self) -> bool {
        self.button_down && !self.pressed
    }

    fn post(&mut self, input: ToolInput) {
        if self.sent.len() < super::apply::MAX_POINTER_EVENTS {
            self.sent.push(Msg::Tool(input));
        }
    }

    fn pointer(&mut self, kind: PointerKind, pointer: &ToolPointer) {
        let Some(camera) = self.camera else { return };
        let pos = camera.to_font(pointer.pos);
        if !(pos.x.is_finite() && pos.y.is_finite()) {
            return;
        }
        let mods = pointer_mods(pointer.mods);
        self.mods = Some(mods);
        self.post(ToolInput::Pointer(PointerEvent { kind, pos, mods }));
    }

    /// The modifiers `key` was pressed with in this pass. craft tells those at the end of the pass, when a quick press
    /// has let go of them already; `now` counts only where the press is not known.
    fn pressed_with(&self, key: Key, now: Mods) -> Modifiers {
        self.presses.iter().rev().find(|(pressed, _)| *pressed == key).map_or_else(|| key_mods(now), |(_, mods)| *mods)
    }

    /// The modifiers of a `ToolKey::Delete` for `key`. craft gives such a key once a pass for the presses without a modifier,
    /// then, where a tool has the whole keyboard, once for those with Alt. A press with other modifiers comes as a chord
    /// of its own, also in the same pass.
    fn deleted_with(&mut self, key: Key, now: Mods) -> Modifiers {
        let with = |alt| Modifiers { alt, ..Modifiers::NONE };
        let pressed = [with(false), with(true)].into_iter().find(|mods| self.presses.contains(&(key, *mods)));
        let Some(mods) = pressed else { return with(now.alt) };
        self.presses.retain(|press| *press != (key, mods));
        mods
    }

    fn key(&mut self, key: Key, mods: Modifiers, pressed: bool) {
        self.post(ToolInput::Key(KeyEvent { key, mods, pressed }));
    }
}

impl CanvasTool for ToolBridge {
    fn each_pass(&mut self, cx: &mut ToolContext<'_>) {
        if self.elsewhere() {
            // What changed meanwhile is told once the pointer is free.
            return;
        }
        if self.space && !cx.held(CKey::Space) {
            self.space = false;
            self.key(Key::Space, key_mods(cx.mods), false);
        }
        let mods = pointer_mods(cx.mods);
        if self.mods != Some(mods) {
            self.mods = Some(mods);
            self.post(ToolInput::Modifiers(mods));
        }
    }

    fn press(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) -> ToolAction {
        self.pressed = true;
        self.pointer(PointerKind::Down, pointer);
        ToolAction::Claimed
    }

    fn drag(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) {
        self.pointer(PointerKind::Drag, pointer);
    }

    fn release(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) {
        self.pressed = false;
        self.pointer(PointerKind::Up, pointer);
        if pointer.clicks == 2 {
            self.pointer(PointerKind::DoubleClick, pointer);
        }
    }

    fn hover(&mut self, pointer: &ToolPointer, _cx: &mut ToolContext<'_>) {
        if !self.elsewhere() {
            self.pointer(PointerKind::Move, pointer);
        }
    }

    fn cancel(&mut self, _reason: CancelReason, cx: &mut ToolContext<'_>) {
        self.pressed = false;
        // The toolbox ends a gesture on Escape.
        self.key(Key::Escape, key_mods(cx.mods), true);
    }

    fn claims(&self) -> ToolClaims {
        ToolClaims::NONE.deletes().keys(match (self.instructor, self.in_place) {
            (true, _) => INSTRUCTOR_KEYS,
            (false, true) if self.pressed => PLACE_DRAG_KEYS,
            (false, true) => PLACE_KEYS,
            (false, false) => KEYS,
        })
    }

    fn key(&mut self, key: &ToolKey, cx: &mut ToolContext<'_>) -> bool {
        let deletes = match key {
            ToolKey::Delete { .. } => true,
            ToolKey::Kept(chord) => matches!(chord.key, CKey::Delete | CKey::Backspace),
            _ => false,
        };
        self.heard |= deletes;
        if self.cropping && !self.covered && matches!(key, ToolKey::Submit | ToolKey::Cancel) {
            self.crop_end = Some(matches!(key, ToolKey::Submit));
            return true;
        }
        if self.elsewhere() {
            self.escaped |= matches!(key, ToolKey::Cancel);
            return true;
        }
        // The canvas hears a key before what is drawn after it: Escape closes a popover and leaves the glyph open.
        if self.covered && matches!(key, ToolKey::Cancel) {
            return false;
        }
        let mods = match key {
            ToolKey::Delete { forward, .. } => self.deleted_with(if *forward { Key::Delete } else { Key::Backspace }, cx.mods),
            ToolKey::Submit => self.pressed_with(Key::Return, cx.mods),
            ToolKey::Cancel => self.pressed_with(Key::Escape, cx.mods),
            ToolKey::Kept(chord) => key_mods(chord.mods),
            _ => key_mods(cx.mods),
        };
        if deletes && self.aside {
            self.deleted |= !(mods.shift || mods.alt || mods.cmd || mods.ctrl);
            return true;
        }
        match key {
            ToolKey::Nudge { direction, mods, .. } => {
                let arrow = if direction.x < 0.0 {
                    Key::Left
                } else if direction.x > 0.0 {
                    Key::Right
                } else if direction.y < 0.0 {
                    Key::Up
                } else {
                    Key::Down
                };
                let (pressed, others): (Vec<_>, Vec<_>) = self.presses.drain(..).partition(|(key, _)| is_arrow(*key));
                self.presses = others;
                if pressed.is_empty() {
                    self.key(arrow, key_mods(*mods), true);
                }
                for (arrow, mods) in pressed {
                    self.key(arrow, mods, true);
                }
            }
            ToolKey::Delete { forward, .. } => self.key(if *forward { Key::Delete } else { Key::Backspace }, mods, true),
            ToolKey::Submit => self.key(Key::Return, mods, true),
            ToolKey::Cancel => self.key(Key::Escape, mods, true),
            ToolKey::Kept(chord) => {
                let Some(k) = Key::parse(chord.key.name()) else { return false };
                if k == Key::Space {
                    self.space = true;
                }
                self.key(k, mods, true);
            }
            _ => return false,
        }
        true
    }

    fn paint(&self, _draw: &Draw<'_>, _cx: &ToolContext<'_>) {
        // The selection and the toolbox's overlays are canvas layers (`super::overlays`).
    }

    fn cursor(&self, _cx: &ToolContext<'_>) -> Cursor {
        Cursor::System(self.cursor)
    }

    fn takes(&self, button: PointerButton, _mods: Mods) -> bool {
        button == PointerButton::Primary
    }

    fn takes_every_move(&self) -> bool {
        // The toolbox decides its own clicks with its drag threshold.
        true
    }

    fn command_form(&self) -> ToolPath {
        ToolPath::Command("the Edit menu's selection commands and the Path menu")
    }
}

impl ActiveTool for ToolBridge {
    fn take_sent(&mut self) -> Vec<Msg> {
        std::mem::take(&mut self.sent)
    }

    fn set_camera(&mut self, camera: Camera) {
        self.camera = Some(camera);
    }

    fn set_tool(&mut self, tool: &'static str) {
        self.instructor = tool == glyphcraft_tools::tt_instructor::ID;
    }

    fn set_in_place(&mut self, on: bool) {
        self.in_place = on;
    }

    fn set_aside(&mut self, on: bool) {
        // It is said as each pass begins.
        (self.aside, self.heard) = (on, false);
    }

    fn heard_delete(&self) -> bool {
        self.heard
    }

    fn take_delete(&mut self) -> bool {
        std::mem::take(&mut self.deleted)
    }

    fn set_covered(&mut self, on: bool) {
        self.covered = on;
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        self.cursor = cursor;
    }

    fn set_button_down(&mut self, down: bool) {
        self.button_down = down;
        self.pressed &= down;
    }

    fn set_presses(&mut self, presses: Vec<(Key, Modifiers)>) {
        self.presses = presses;
    }

    fn take_escape(&mut self) -> bool {
        std::mem::take(&mut self.escaped)
    }

    fn set_cropping(&mut self, cropping: bool) {
        self.cropping = cropping;
    }

    fn take_crop_end(&mut self) -> Option<bool> {
        self.crop_end.take()
    }
}
