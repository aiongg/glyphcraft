//! Finish the field first. A field gives the font its text when it loses the keys, and a field that goes away while it has
//! them gives nothing. So whatever takes one away (closing a window, closing a font, quitting) lets the fields go, has
//! them drawn, and only then does what was asked.

use craft::ui::runtime::focus;
use egui::{Context, Event, Key, Modifiers, Response, Sense, Ui, ViewportId};

use crate::app::App;
use crate::closing::Then;

/// Passes that are drawn with the keys let go before the deed: a plain field learns of it one pass after craft's.
const PASSES: u8 = 2;

#[derive(Clone, Copy)]
pub(crate) enum After {
    /// ⌘W, or the row Close.
    CloseFront,
    ClosePart(&'static str),
    Leave(Then),
}

pub(crate) struct Finishing {
    after: After,
    /// The window it was asked in.
    window: u64,
    left: u8,
}

/// For so many frames after a key in a field, and after the field let the keys go, what is asked for may be what was typed.
pub(crate) const TYPED: u8 = 3;

/// Notes whether something is typed in this window of the system, after its content is drawn. `lately` is how long what is
/// asked for may be that; a field that only has the keys says nothing, as a click on a button can leave them to it.
pub(crate) fn note(ctx: &Context, typing: &mut Vec<ViewportId>, lately: &mut u8) {
    if types_now(ctx, typing) {
        *lately = TYPED;
    }
    let here = ctx.viewport_id();
    typing.retain(|at| *at != here);
    if has_field(ctx) {
        typing.push(here);
    }
}

fn has_field(ctx: &Context) -> bool {
    ctx.text_edit_focused() || crate::apart::text_field(ctx)
}

/// Whether a field of this window of the system got a key in this frame, or let the keys go since the last [`note`].
pub(crate) fn types_now(ctx: &Context, typing: &[ViewportId]) -> bool {
    let (before, now) = (typing.contains(&ctx.viewport_id()), has_field(ctx));
    let key = |event: &Event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_) | Event::Key { pressed: true, .. });
    (before && !now) || ((before || now) && ctx.input(|input| input.events.iter().any(key)))
}

/// Lets the field of this window of the system go, before its content is drawn.
pub(crate) fn let_go(ctx: &Context, waits: bool) {
    if waits {
        focus::release_keyboard(ctx);
    }
}

/// Keeps the key that closes a window from the fields, for which it also means "delete the word before". Call it after
/// the commands had the key and before the content is drawn.
pub(crate) fn keep_close_key(ui: &Ui) {
    if ui.ctx().text_edit_focused() || crate::apart::text_field(ui.ctx()) {
        ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::W));
    }
}

/// The highest field Return leaves: a higher one holds lines.
const ONE_LINE: f32 = 44.0;

/// The ground of a window and whether Return leaves its field, read before the content is drawn. Give it to [`beside`]
/// after it.
pub(crate) struct Ground {
    ground: Response,
    returns: bool,
}

pub(crate) fn ground(ui: &Ui) -> Ground {
    keep_close_key(ui);
    let ctx = ui.ctx();
    let entered = ui.input(|input| input.key_pressed(Key::Enter) && input.modifiers.is_none());
    let one_line = || ctx.memory(|memory| memory.focused()).and_then(|at| ctx.read_response(at)).is_some_and(|at| at.rect.height() <= ONE_LINE);
    let returns = entered && (ctx.text_edit_focused() || crate::apart::text_field(ctx)) && one_line();
    // Under all the content, so that a click on any control is that control's.
    Ground { ground: ui.interact(ui.max_rect(), ui.id().with("ground"), Sense::click()), returns }
}

/// A click beside the fields and Return finish the one that has the keys.
pub(crate) fn beside(ctx: &Context, Ground { ground, returns }: Ground) {
    let keeps = glyphcraft_kit::controls::take_keeps_return(ctx);
    if ground.clicked() || (returns && !keeps) {
        focus::release_keyboard(ctx);
    }
}

impl App {
    /// Whether `after` has to wait for the fields. It is then done once they are drawn.
    pub(crate) fn finish_first(&mut self, after: After) -> bool {
        // The one that waited is being done.
        if self.finished {
            return false;
        }
        let typed = |window: &crate::window::Window| {
            !window.parts.held_texts().is_empty()
                || match after {
                    After::ClosePart(part) => window.viewports.get(part).is_some_and(|at| window.typing.contains(at)),
                    _ => window.typing.iter().any(|at| crate::windows::is_there(&self.ctx, *at) || *at == ViewportId::ROOT),
                }
        };
        let needed = match after {
            After::Leave(_) => self.all().any(typed),
            After::CloseFront | After::ClosePart(_) => typed(&self.window),
        };
        if needed {
            self.finishing = Some(Finishing { after, window: self.window.id, left: PASSES });
            self.ctx.request_repaint_of(ViewportId::ROOT);
        }
        needed
    }

    /// After each frame: does what waited for the fields.
    pub(crate) fn finish_fields(&mut self) {
        let Some(finishing) = &mut self.finishing else { return };
        if finishing.left > 0 {
            finishing.left = finishing.left.saturating_sub(1);
            self.ctx.request_repaint_of(ViewportId::ROOT);
            return;
        }
        let Some(Finishing { after, window, .. }) = self.finishing.take() else { return };
        if !self.turn_to(window) {
            return;
        }
        self.finished = true;
        match after {
            After::CloseFront => crate::rows::close_front(self),
            After::ClosePart(part) => self.close_part(part),
            After::Leave(then) => self.leave(then),
        }
        self.finished = false;
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use glyphcraft_kit::json;

    use super::*;

    /// A window with a field that is typed in is not closed, and the app not quit, before the field was drawn without the
    /// keys: the text would be lost.
    #[test]
    fn closing_and_quitting_wait_for_a_typed_field() {
        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        let window = app.window_of(font).unwrap();
        assert!(app.turn_to(window));
        app.window.open.push("22.1");
        app.window.viewports.insert("22.1", ViewportId::ROOT);
        app.window.typing.push(ViewportId::ROOT);

        app.close_part("22.1");
        assert!(app.window.open.contains(&"22.1"), "closed over the field");
        for _ in 0..=PASSES {
            app.finish_fields();
        }
        assert!(!app.window.open.contains(&"22.1"));

        app.window.typing = vec![ViewportId::ROOT];
        app.leave(Then::Quit);
        assert!(!app.gone && app.closing.is_none(), "left over the field");
        for _ in 0..=PASSES {
            app.finish_fields();
        }
        assert!(app.gone || app.closing.is_some());
    }
}
