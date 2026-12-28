//! The blocks a dialog, a window or a panel is put together from (docs/window.md › Blocks). A block knows no dialog and no
//! command of the engine: it gets what it shows and says what a person did. What differs between its users is an option whose
//! default leaves the others as they are, or a place that the user fills.

pub mod glyph_state;
pub mod glyph_strip;
pub mod pick_list;
pub mod tabs;

pub use glyph_state::GlyphState;
pub use glyph_strip::{GlyphStrip, Sign};
pub use pick_list::{Count, Entry, Fill, PickList, Rows};
pub use tabs::Tabs;

use egui::{EventFilter, FocusDirection, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui};
use glyphcraft_kit::dialog::pass_on;
use glyphcraft_kit::{Look, size};

/// A number as it is read: `2,179`.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// One stop for Tab that goes through its own content with the arrows.
struct Stop {
    id: Id,
    /// It has the keys.
    has: bool,
    /// It got them by a key, not by a click: it shows that it has them.
    ring: bool,
}

/// The keys such a stop takes itself; Tab goes on to the next one.
const OWN: EventFilter = EventFilter { tab: false, vertical_arrows: true, horizontal_arrows: true, escape: true };

/// Makes `rect` such a stop. While it has the keys, the arrows are its own, and Return and Esc are the dialog's.
fn stop(ui: &Ui, id: Id, rect: Rect) -> Stop {
    ui.interact(rect, id, Sense::focusable_noninteractive());
    // As craft does for its controls: `Response::has_focus` would also ask whether the system has the window in front.
    let has = ui.memory(|memory| memory.has_focus(id));
    let shown = id.with("ring");
    if !has {
        ui.data_mut(|data| data.remove_temp::<bool>(shown));
        return Stop { id, has, ring: false };
    }
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, OWN));
    pass_on(ui);
    Stop { id, has, ring: ui.data_mut(|data| *data.get_temp_mut_or(shown, true)) }
}

impl Stop {
    /// Takes the keys, `by_key` or by a click.
    fn take(&self, ui: &Ui, by_key: bool) {
        ui.data_mut(|data| data.insert_temp(self.id.with("ring"), by_key));
        ui.memory_mut(|memory| {
            memory.request_focus_with_filter(self.id, OWN);
            // The arrow that led here would take egui on to the next widget in its direction.
            memory.move_focus(FocusDirection::None);
        });
        ui.ctx().request_repaint();
    }
}

/// The edge of what lies on paper: the thin line of a control, or the ring of what has the keys.
fn edge(ui: &Ui, rect: Rect, ring: bool) {
    let look = Look::of(ui);
    let stroke = if ring { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.edge) };
    ui.painter().rect_stroke(rect, size::RADIUS, stroke, StrokeKind::Inside);
}

/// Whether the app has letters for `text`. When it has none, a font of the system is asked for: craft looks for one for what was
/// drawn and could not be shown, so it is drawn once more without a color.
fn shows(ui: &Ui, rect: Rect, text: &str) -> bool {
    let font = FontId::proportional(size::WORDS);
    let has = ui.fonts_mut(|fonts| fonts.has_glyphs(&font, text));
    if !has {
        ui.painter().text(rect.left_top(), egui::Align2::LEFT_TOP, text, font, egui::Color32::TRANSPARENT);
    }
    has
}
