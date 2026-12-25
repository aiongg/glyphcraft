//! A chord with the command key is a command's and not a text field's.
//!
//! craft leaves the press that fired a command among egui's events, and egui's text field edits its text with four chords of
//! Control as a shell does: H and W take away what is before the caret, K and U the line after and before it. Where Control is
//! the command key, a command on one of them, such as Close on Ctrl+W, would find in the field what is left of the text and
//! not what was typed. [`install`] keeps the four from the text there. On a Mac Control is no command key, and they edit the
//! text as in every other app.
//!
//! Meant for craft-ui-contract, `src/primitives/text_adapter.rs`: there the text part would show without the presses that are a
//! shortcut's.

use egui::os::OperatingSystem;
use egui::{Context, Event, Key, Plugin, Ui};

/// The keys with which egui's text field edits its text while Control is held.
const EDITS: [Key; 4] = [Key::H, Key::K, Key::U, Key::W];

/// Runs in the pass of every window, after craft's key stage.
struct CommandChords;

impl Plugin for CommandChords {
    fn debug_name(&self) -> &'static str {
        "craft_ext command chords"
    }

    fn on_begin_pass(&mut self, ui: &mut Ui) {
        if ui.ctx().os() != OperatingSystem::Mac {
            ui.input_mut(|input| input.events.iter_mut().for_each(keep_from_text));
        }
    }
}

/// Takes Control from a press of one of [`EDITS`]. The command key stays, which is all that craft and egui's shortcuts read of
/// it off the Mac.
fn keep_from_text(event: &mut Event) {
    if let Event::Key { key, modifiers, .. } = event
        && modifiers.command
        && EDITS.contains(key)
    {
        modifiers.ctrl = false;
    }
}

/// Keeps the chords of commands from the text fields of every window of `ctx`, from the next pass on. Call it once craft's
/// runtime is installed, as often as is handy.
pub fn install(ctx: &Context) {
    if ctx.plugin_opt::<CommandChords>().is_none() {
        ctx.add_plugin(CommandChords);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::ui::contract::{Bind, Show as _};
    use craft::ui::testing::Fixture;
    use craft::ui::text::TextField;
    use egui::Modifiers;

    use super::*;

    /// No chord of the command key takes anything from what is typed, on either side of the caret.
    #[test]
    fn a_chord_of_the_command_key_leaves_the_text() {
        let text = Rc::new(RefCell::new(String::new()));
        let typed = Rc::clone(&text);
        let mut fixture = Fixture::new(move |ui| {
            install(ui.ctx());
            let mut text = typed.borrow_mut();
            let _ = TextField::new("Name", Bind::bound(&mut *text)).show(ui);
        });
        fixture.settle();
        let field = fixture.by_label("Name").expect("the field");
        fixture.click(&field).settle();
        fixture.type_text("ab cd").settle();
        fixture.key(Key::ArrowLeft, Modifiers::NONE).settle();
        let mac = cfg!(target_os = "macos");
        let command = Modifiers { ctrl: !mac, mac_cmd: mac, command: true, ..Modifiers::NONE };
        for key in EDITS {
            fixture.key(key, command).settle();
            assert_eq!(*text.borrow(), "ab cd", "{key:?}");
        }
    }
}
