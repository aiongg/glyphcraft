//! Paste in every window. egui and craft ask for the clipboard with `ViewportCommand::RequestPaste`: craft for ⌘V and Edit ›
//! Paste of a Mac's menu bar and for the row Paste of a field's own menu. eframe answers that only in a window it draws by
//! itself. The windows of the fonts, the pulled-out panels and the dialogs are drawn within the frame of the root window, and
//! there the request would wait for ever. This plugin takes it out of the frame's output and puts the clipboard into the next
//! input of the window that asked, as eframe does for the root window. From there on it is the same as ⌘V of a keyboard.

use egui::{Context, Event, FullOutput, Key, Plugin, RawInput, ViewportCommand, ViewportId};
use glyphcraft_kit::clip::{keep_awaited, not_for_fields};

/// Answers the paste requests of the windows that are drawn within another one's frame.
struct Pastes {
    /// The clipboard as an event; `None` when it holds nothing that can be pasted.
    read: fn() -> Option<Event>,
    asked: Vec<ViewportId>,
    /// The windows in which a text field had the keys at the end of their last frame.
    fields: Vec<ViewportId>,
    /// Pastes that no field takes, held until their field has let the keys go.
    held: Vec<(ViewportId, Event)>,
}

/// Before craft's own plugins: they take the keys and the pastes out of the input.
pub fn install(ctx: &Context) {
    install_with(ctx, || crate::apart::clipboard().or_else(crate::drawing_clip::pdf).map(Event::Paste));
}

fn install_with(ctx: &Context, read: fn() -> Option<Event>) {
    ctx.add_plugin(Pastes { read, asked: Vec::new(), fields: Vec::new(), held: Vec::new() });
}

impl Plugin for Pastes {
    fn debug_name(&self) -> &'static str {
        "glyphcraft pastes"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let here = input.viewport_id;
        if self.asked.contains(&here) {
            self.asked.retain(|at| *at != here);
            input.events.extend((self.read)());
        }
        // eframe sends nothing for ⌘V with no text on the clipboard; another app's drawing may be there as a PDF. The press is
        // gone, so this is read as the key is let go. (A Mac's ⌘V is its menu bar's.)
        if !cfg!(target_os = "macos")
            && input.events.iter().any(|event| matches!(event, Event::Key { key: Key::V, pressed: false, modifiers, .. } if modifiers.command))
            && crate::apart::clipboard().is_none()
        {
            input.events.extend(crate::drawing_clip::pdf().map(Event::Paste));
        }
        // A field takes words and numbers only. With anything the app copied, a field that has the keys (also after Return or
        // Tab) gives them back, and the paste comes in the next frame, where it goes to what it fits.
        let in_field = self.fields.contains(&here);
        for (_, event) in self.held.extract_if(.., |(at, _)| *at == here) {
            if !in_field {
                input.events.push(event);
            }
        }
        if in_field {
            let taken = input.events.extract_if(.., |event| matches!(event, Event::Paste(text) if not_for_fields(text)));
            self.held.extend(taken.map(|event| (here, event)));
        }
        keep_awaited(ctx, here, &mut input.events);
        if here == ViewportId::ROOT {
            // A window that closed has no more input to put it into.
            self.asked.retain(|at| input.viewports.contains_key(at));
        }
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        if self.held.iter().any(|(at, _)| *at == ctx.viewport_id())
            && let Some(field) = ctx.memory(|memory| memory.focused())
        {
            ctx.memory_mut(|memory| memory.surrender_focus(field));
            ctx.request_repaint();
        }
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let here = ctx.viewport_id();
        self.fields.retain(|at| *at != here);
        if ctx.memory(|memory| memory.focused()).is_some_and(|field| egui::TextEdit::load_state(ctx, field).is_some()) {
            self.fields.push(here);
        }
    }

    fn output_hook(&mut self, ctx: &Context, output: &mut FullOutput) {
        for (at, window) in &mut output.viewport_output {
            // eframe draws a window by itself, and answers it, when it has a callback of its own. (The class says `Root` here
            // for windows drawn within the root's frame as well.)
            if *at == ViewportId::ROOT || window.viewport_ui_cb.is_some() {
                continue;
            }
            let before = window.commands.len();
            window.commands.retain(|command| *command != ViewportCommand::RequestPaste);
            if window.commands.len() < before && !self.asked.contains(at) {
                self.asked.push(*at);
                ctx.request_repaint_of(ViewportId::ROOT);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use craft::menu::NativeMenu;
    use egui::{ViewportBuilder, ViewportInfo};

    use super::*;
    use crate::native::StandIn;

    fn input(at: ViewportId, window: ViewportId) -> RawInput {
        let mut input = RawInput { viewport_id: at, ..RawInput::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { focused: Some(false), ..ViewportInfo::default() });
        input.viewports.insert(window, ViewportInfo { parent: Some(ViewportId::ROOT), focused: Some(true), ..ViewportInfo::default() });
        input
    }

    /// ⌘V and Edit › Paste of a Mac's menu bar reach the window of a font, which is not the root window, once for each press.
    /// eframe leaves the request of such a window unanswered.
    #[test]
    fn a_paste_from_the_menu_bar_reaches_a_window_that_is_not_the_root() {
        let ctx = Context::default();
        ctx.set_embed_viewports(false);
        install_with(&ctx, || Some(Event::Paste("words".to_owned())));
        let window = ViewportId::from_hash_of("a font");
        Context::set_immediate_viewport_renderer(move |ctx, mut shown| {
            let mut output = ctx.run_ui(input(shown.ids.this, window), |ui| (shown.viewport_ui_cb)(ui));
            output.textures_delta.clear();
        });
        let bar = StandIn::default();
        let mut native = NativeMenu::new(Box::new(bar.clone()));
        let pasted = Rc::new(RefCell::new(Vec::new()));
        let mut frame = || {
            native.poll(&ctx);
            let mut output = ctx.run_ui(input(ViewportId::ROOT, window), |ui| {
                let _ = native.take_clicks(ui.ctx());
                ui.ctx().show_viewport_immediate(window, ViewportBuilder::default(), |ui, _| {
                    let words = ui.input(|input| input.events.iter().filter(|event| matches!(event, Event::Paste(_))).count());
                    pasted.borrow_mut().push(words);
                });
            });
            output.textures_delta.clear();
            let left = |commands: &Vec<ViewportCommand>| commands.contains(&ViewportCommand::RequestPaste);
            assert!(!output.viewport_output.values().any(|out| left(&out.commands)), "eframe gets a request it doesn't answer");
        };
        frame();
        for (how, presses) in [("key", 1), ("click", 2)] {
            bar.press("Cmd+V", how).unwrap();
            for _ in 0..3 {
                frame();
            }
            assert_eq!(pasted.borrow().iter().sum::<usize>(), presses, "{how}");
        }
    }
}
