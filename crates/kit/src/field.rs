//! What every field of one line does beyond craft. A field says after it is shown what it holds ([`kept`]):
//!
//! - After Return the whole text is selected, so what is typed next replaces it.
//! - A double-click on a number selects all of it, the sign too.
//! - Tab and Shift+Tab go to the next and the previous field, past the buttons between them. The frame of the window takes
//!   the key before anything else reads it ([`tab`]). In dialogs craft's own order holds, which stops at boxes and buttons.
//! - Esc in a search field empties it and gives the keys back to the page.

use craft::ui::runtime::focus::{self, FocusTarget};
use craft_ext::ui::text::text_focused;
use egui::text::{CCursor, CCursorRange};
use egui::{Context, Event, Id, Key, Modifiers, Order, PointerButton, RawInput, Response, Ui, ViewportId};

/// From the edge of craft's field to its text.
pub const INSET: f32 = 6.0;

/// What a field holds.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    Number,
    Words,
    Search,
}

/// Past the end of any text of one line; egui holds the cursor to the end.
const END: usize = 100_000;

/// The fields of one window.
#[derive(Clone, Default)]
struct Walk {
    pass: u64,
    /// The fields shown so far in this frame, in their order, and those of the frame before.
    now: Vec<Id>,
    last: Vec<Id>,
    /// The field with the cursor.
    focused: Option<Id>,
    /// The field Tab goes to, and the frames left to get there.
    to: Option<(Id, u8)>,
    /// The field whose text is selected once more, after it has shown what was entered.
    again: Option<Id>,
}

fn walk_id(viewport: ViewportId) -> Id {
    Id::unique(("glyphcraft.fields", viewport))
}

fn whole(ctx: &Context) {
    let Some(text) = ctx.memory(|memory| memory.focused()) else { return };
    if let Some(mut state) = egui::TextEdit::load_state(ctx, text) {
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(END))));
        state.store(ctx, text);
        ctx.request_repaint();
    }
}

/// Called for a field of one line that can be used, after it is shown.
pub fn kept(ui: &Ui, field: &Response, holds: Holds) {
    let ctx = ui.ctx();
    let key = walk_id(ctx.viewport_id());
    let mut walk = ctx.data(|data| data.get_temp::<Walk>(key)).unwrap_or_default();
    let pass = ctx.cumulative_frame_nr();
    if walk.pass != pass {
        walk.pass = pass;
        walk.last = std::mem::take(&mut walk.now);
        walk.focused = None;
    }
    let id = field.id;
    if ui.layer_id().order == Order::Background && !walk.now.contains(&id) {
        walk.now.push(id);
    }
    if let Some((to, left)) = walk.to.filter(|(to, _)| *to == id) {
        if text_focused(ctx, id) {
            whole(ctx);
            walk.to = None;
        } else {
            let _ = focus::request(ctx, FocusTarget::Id(id));
            walk.to = left.checked_sub(1).map(|left| (to, left));
            ctx.request_repaint();
        }
    }
    if text_focused(ctx, id) {
        walk.focused = Some(id);
        // craft takes the key from the input of a search field, to empty it, and says so here.
        let taken = !craft::ui::runtime::keys::escape_places(ctx).is_empty();
        let (enter, escape, double) = ui.input(|input| {
            let double =
                input.pointer.button_double_clicked(PointerButton::Primary) && input.pointer.interact_pos().is_some_and(|at| field.rect.contains(at));
            (input.key_pressed(Key::Enter) && input.modifiers.is_none(), taken || input.key_pressed(Key::Escape), double)
        });
        if walk.again.take() == Some(id) {
            whole(ctx);
        }
        if enter {
            whole(ctx);
            walk.again = Some(id);
        }
        if double && holds == Holds::Number {
            whole(ctx);
        }
        if escape && holds == Holds::Search && ui.layer_id().order == Order::Background {
            ctx.memory_mut(|memory| {
                if let Some(focused) = memory.focused() {
                    memory.surrender_focus(focused);
                }
            });
        }
    }
    ctx.data_mut(|data| data.insert_temp(key, walk));
}

fn page_id(viewport: ViewportId) -> Id {
    Id::unique(("glyphcraft.page-takes-tab", viewport))
}

fn tabs_id(viewport: ViewportId) -> Id {
    Id::unique(("glyphcraft.tabs-for-the-page", viewport))
}

fn is_tab(event: &Event) -> Option<Modifiers> {
    match event {
        Event::Key { key: Key::Tab, pressed: true, modifiers, .. } if !(modifiers.alt || modifiers.ctrl || modifiers.command) => Some(*modifiers),
        _ => None,
    }
}

/// Called in each frame in which the page reads the keys: Tab is then the page's, which goes from node to node with it.
pub fn page_reads_keys(ctx: &Context) {
    // Both are read before the data is locked: each read locks the context too.
    let (key, pass) = (page_id(ctx.viewport_id()), ctx.cumulative_frame_nr());
    ctx.data_mut(|data| data.insert_temp(key, pass));
}

/// The Tabs kept for the page since the last call, with the keys held with them.
pub fn page_tabs(ctx: &Context) -> Vec<Modifiers> {
    let key = tabs_id(ctx.viewport_id());
    ctx.data_mut(|data| data.remove_temp(key)).unwrap_or_default()
}

/// Tab and Shift+Tab, before anything else reads them. While the page reads the keys and nothing has them, the key is kept
/// for the page ([`page_tabs`]). While a field has the cursor it notes the field to go to.
pub fn tab(ctx: &Context, raw: &mut RawInput) {
    let tabs: Vec<Modifiers> = raw.events.iter().filter_map(is_tab).collect();
    if tabs.is_empty() {
        return;
    }
    let read = ctx.data(|data| data.get_temp::<u64>(page_id(raw.viewport_id)));
    if read.is_some_and(|pass| pass.saturating_add(1) >= ctx.cumulative_frame_nr()) && ctx.memory(|memory| memory.focused()).is_none() {
        raw.events.retain(|event| !matches!(event, Event::Key { key: Key::Tab, .. }));
        ctx.data_mut(|data| data.insert_temp(tabs_id(raw.viewport_id), tabs));
        ctx.request_repaint();
        return;
    }
    let key = walk_id(raw.viewport_id);
    let Some(mut walk) = ctx.data(|data| data.get_temp::<Walk>(key)) else { return };
    let Some(back) = tabs.first().map(|modifiers| modifiers.shift) else { return };
    // The fields of the last frame that was drawn whole.
    let order = if walk.now.len() >= walk.last.len() { &walk.now } else { &walk.last };
    let Some(at) = walk.focused.and_then(|focused| order.iter().position(|id| *id == focused)) else { return };
    let step = if back { order.len().saturating_sub(1) } else { 1 };
    let Some(to) = at.saturating_add(step).checked_rem(order.len()).and_then(|next| order.get(next)) else { return };
    walk.to = Some((*to, 3));
    raw.events.retain(|event| !matches!(event, Event::Key { key: Key::Tab, .. }));
    ctx.data_mut(|data| data.insert_temp(key, walk));
    ctx.request_repaint();
}
