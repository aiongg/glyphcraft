//! What names are and what they become, side by side, before it happens.

use egui::{Align2, FontId, Rect, Role, Sense, Ui, WidgetInfo, pos2};
use glyphcraft_kit::controls::{Face, words, words_in};
use glyphcraft_kit::{Look, Way, gap, own, size, told};

use super::{rows, whole_rows, wide};
use crate::form::room_for;

/// How many rows a dialog opens with.
const SEEN: f32 = 4.0;
/// How much of a row the first name takes.
const FIRST: f32 = 0.4;

/// One name.
#[derive(Clone, Debug, Default)]
pub struct Change {
    pub from: String,
    /// `None` when it stays.
    pub to: Option<String>,
    /// Why it can't be, in a few words of the app, kept in English.
    pub wrong: Option<String>,
}

pub struct Changes<'a> {
    changes: &'a [Change],
}

impl<'a> Changes<'a> {
    pub fn new(changes: &'a [Change]) -> Changes<'a> {
        Changes { changes }
    }

    /// The names in all the room there is, those that can't be in red.
    pub fn show(self, ui: &mut Ui) {
        let height = whole_rows(room_for(ui, SEEN * size::control() + 2.0 * gap::xs()), gap::xs(), size::control());
        rows(ui, "changes", height, gap::xs(), size::control(), self.changes.len(), |ui, at, rect| {
            let Some(change) = self.changes.get(at) else { return };
            row(ui, at, rect.shrink2(egui::vec2(gap::s(), 0.0)), change);
        });
    }
}

/// Counted from the left of `rect`.
fn row(ui: &Ui, at: usize, rect: Rect, change: &Change) {
    let look = Look::of(ui);
    let way = Way::of(rect);
    let new = change.to.as_deref().unwrap_or_default();
    let why = change.wrong.as_deref().map(told).unwrap_or_default();
    let why = why.as_str();
    let split = if change.to.is_some() {
        rect.left() + (rect.width() * FIRST).round()
    } else if change.from.is_empty() {
        rect.left()
    } else {
        rect.right()
    };
    let first = rect.with_max_x(split - gap::s());
    words(ui, way.rect(first), own(&change.from), if change.to.is_some() || change.wrong.is_some() { look.text } else { look.quiet });
    let rest = Rect::from_min_max(pos2(split, rect.top()), rect.max);
    // The reason gets what it needs, up to half of the rest when a name stands before it.
    let most = if new.is_empty() { rest.width() } else { rest.width() * 0.5 };
    let room = if why.is_empty() { 0.0 } else { (wide(ui, why, Face::Plain, size::SMALL) + 1.0).min(most) };
    let name = rest.with_max_x(rest.right() - if room > 0.0 { room + gap::s() } else { 0.0 });
    words(ui, way.rect(name), own(new), if change.wrong.is_some() { look.bad } else { look.text });
    if room > 0.0 {
        let from = if new.is_empty() { rest.left() } else { rest.right() - room };
        words_in(ui, way.rect(rest.with_min_x(from)), own(why), FontId::proportional(size::SMALL), look.bad, Align2::LEFT_CENTER);
    }
    let response = ui.interact(rect, ui.scope_id().with(("change", at)), Sense::HOVER);
    response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, format!("{} {new} {why}", change.from)));
    let cut = |text: &str, place: Rect| wide(ui, text, Face::Plain, size::WORDS) > place.width();
    let why_cut = !why.is_empty() && wide(ui, why, Face::Plain, size::SMALL) > room;
    if cut(&change.from, first) || cut(new, name) || why_cut {
        let lines: Vec<&str> = [change.from.as_str(), new, why].into_iter().filter(|line| !line.is_empty()).collect();
        response.on_hover_text(lines.join("\n"));
    }
}
