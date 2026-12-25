//! The Text tool: the canvas's active tool in text mode.
//!
//! It posts the press, drags, release and double-click as the tool bridge does (`Msg::Tool`, in the edited glyph's
//! font units), and takes the canvas's whole plain keyboard: letters type instead of choosing tools, the deletes,
//! arrows, Home and End edit the text. Keys with Cmd or Ctrl stay the app's shortcuts. `drain` hands the events to
//! [`super::input`]. Home and End with Cmd or Alt are claimed too: off macOS they are spacing and kerning keys, which
//! act at the text cursor.

use craft::behavior::{CancelReason, Cursor, CursorIcon, PointerButton};
use craft::keymap::{Chord, Key, Mods};
use craft::ui::canvas::{CanvasTool, ToolAction, ToolClaims, ToolContext, ToolKey, ToolPath, ToolPointer};
use craft::ui::primitives::Draw;

use crate::app::Msg;
use crate::canvas::ActiveTool;
use crate::canvas::camera::Camera;
use crate::canvas::tools::bridge::ToolBridge;

const CMD_SHIFT: Mods = Mods { shift: true, ..Mods::CMD };
const CMD_ALT: Mods = Mods { alt: true, ..Mods::CMD };
const CMD_ALT_SHIFT: Mods = Mods { alt: true, shift: true, ..Mods::CMD };
const ALT_SHIFT: Mods = Mods { shift: true, ..Mods::ALT };

/// The chords beside the plain keyboard that the Text tool takes from the app's shortcuts.
const SIDE_KEYS: &[Chord] = &[
    Chord::new(Mods::CMD, Key::Home),
    Chord::new(Mods::CMD, Key::End),
    Chord::new(CMD_SHIFT, Key::Home),
    Chord::new(CMD_SHIFT, Key::End),
    Chord::new(CMD_ALT, Key::Home),
    Chord::new(CMD_ALT, Key::End),
    Chord::new(CMD_ALT_SHIFT, Key::Home),
    Chord::new(CMD_ALT_SHIFT, Key::End),
    Chord::new(Mods::ALT, Key::Home),
    Chord::new(Mods::ALT, Key::End),
    Chord::new(ALT_SHIFT, Key::Home),
    Chord::new(ALT_SHIFT, Key::End),
];

/// The Text tool over the bridge's event translation.
#[derive(Debug, Default)]
pub struct TextTool {
    bridge: ToolBridge,
}

impl CanvasTool for TextTool {
    fn each_pass(&mut self, cx: &mut ToolContext<'_>) {
        self.bridge.each_pass(cx);
    }

    fn press(&mut self, pointer: &ToolPointer, cx: &mut ToolContext<'_>) -> ToolAction {
        self.bridge.press(pointer, cx)
    }

    fn drag(&mut self, pointer: &ToolPointer, cx: &mut ToolContext<'_>) {
        self.bridge.drag(pointer, cx);
    }

    fn release(&mut self, pointer: &ToolPointer, cx: &mut ToolContext<'_>) {
        self.bridge.release(pointer, cx);
    }

    fn cancel(&mut self, reason: CancelReason, cx: &mut ToolContext<'_>) {
        self.bridge.cancel(reason, cx);
    }

    fn claims(&self) -> ToolClaims {
        ToolClaims::NONE.keyboard().deletes().keys(SIDE_KEYS)
    }

    fn key(&mut self, key: &ToolKey, cx: &mut ToolContext<'_>) -> bool {
        self.bridge.key(key, cx)
    }

    fn paint(&self, _draw: &Draw<'_>, _cx: &ToolContext<'_>) {
        // The cursor and the selection are canvas layers (`super::paint`).
    }

    fn cursor(&self, cx: &ToolContext<'_>) -> Cursor {
        self.bridge.cursor(cx)
    }

    fn takes(&self, button: PointerButton, _mods: Mods) -> bool {
        button == PointerButton::Primary
    }

    fn command_form(&self) -> ToolPath {
        ToolPath::Command("the edit view's text commands (editView.setCursor, editView.insertText)")
    }
}

impl ActiveTool for TextTool {
    fn take_sent(&mut self) -> Vec<Msg> {
        self.bridge.take_sent()
    }

    fn set_camera(&mut self, camera: Camera) {
        self.bridge.set_camera(camera);
    }

    fn set_cursor(&mut self, cursor: CursorIcon) {
        self.bridge.set_cursor(cursor);
    }

    fn set_button_down(&mut self, down: bool) {
        self.bridge.set_button_down(down);
    }

    fn set_presses(&mut self, presses: Vec<(glyphcraft_tools::Key, glyphcraft_tools::Modifiers)>) {
        self.bridge.set_presses(presses);
    }
}
