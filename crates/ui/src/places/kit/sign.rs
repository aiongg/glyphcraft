//! Signs: an icon with a number instead of a sentence. The same icon says the same everywhere: [`Icon::Chain`] with how
//! many letters move together, [`Icon::Unchain`] for one on its own that could follow, [`Icon::Lock`] for what cannot be
//! changed here, [`Icon::Warning`] for what is missing. What a sign means stands in its tooltip, which screen readers
//! read too.

use craft::ui::runtime::env::Env;
use egui::{Align2, Color32, Id, Pos2, Rect, Response, Role, Sense, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};

use super::controls::focus_ring;
use super::icon::{self, Icon};
use super::text::{lay, say};
use super::way::Way;
use super::{KitWords, key, named, press};
use crate::places::tokens::{Look, font, gap, size};

/// The room between an icon and its number.
const BETWEEN: f32 = 3.0;

/// How wide [`mark`] is.
pub fn mark_width(ui: &Ui, text: &str) -> f32 {
    if text.is_empty() {
        return size::icon();
    }
    size::icon() + BETWEEN + lay(ui.painter(), text, font(size::SMALL), Look::of(ui).text).size().x
}

/// Draws `icon` and `text` in the room [`mark_width`] wide from `at`, the middle of its left end; returns where they stand. The
/// icon comes first as one reads.
pub fn mark(ui: &Ui, at: Pos2, icon: Icon, text: &str, colour: Color32) -> Rect {
    let side = size::icon();
    let square = Rect::from_min_size(pos2(at.x, at.y - side / 2.0), Vec2::splat(side));
    let way = Way::of(Rect::from_min_size(square.min, vec2(mark_width(ui, text), side)));
    let (words, square) = (way.pos(pos2(square.right() + BETWEEN, at.y)), way.rect(square));
    icon::paint(ui.painter(), square, icon, side, colour);
    if text.is_empty() {
        return square;
    }
    square.union(say(ui, words, way.anchor(Align2::LEFT_CENTER), text, font(size::SMALL), colour))
}

/// [`mark`] in a row, called `name`.
pub fn sign(ui: &mut Ui, icon: Icon, text: &str, name: &str, colour: Color32) -> Response {
    let wide = mark_width(ui, text) + gap::S;
    let rect = ui.allocate_space(vec2(wide, size::line(20.0))).1;
    let response = ui.interact(rect, ui.scope_id().with(("sign", key(ui, name))), Sense::hover());
    let label = if text.is_empty() { name.to_string() } else { named(ui, name, text) };
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
    let drawn = Rect::from_min_size(rect.min, vec2(wide - gap::S, rect.height()));
    mark(ui, Way::of(rect).rect(drawn).left_center(), icon, text, colour);
    response.on_hover_text(name)
}

/// The size of a [`badge`].
pub fn badge_size(ui: &Ui, text: &str) -> Vec2 {
    vec2(mark_width(ui, text) + 2.0 * (gap::XS + 2.0), size::control() - 4.0)
}

/// A sign under a letter that one presses to change what it says. `own` is for a letter on its own. `name` says what a
/// press does, `keys` is the key that does the same. The text may be that name itself.
#[allow(clippy::too_many_arguments)]
pub fn badge(ui: &mut Ui, centre: Pos2, id: Id, own: bool, text: &str, name: &str, keys: &str, enabled: bool) -> Response {
    let look = &Look::of(ui);
    let rect = Rect::from_center_size(centre, badge_size(ui, text));
    let label = if text == name { name.to_string() } else { Env::of(ui).words::<KitWords>().told.fill(&[("name", name), ("value", text)]) };
    let response = press(ui, rect, id, &label, enabled);
    ui.painter().rect_filled(rect, look.radius, if own { look.hover } else { look.soft });
    if enabled && response.hovered() {
        ui.painter().rect_stroke(rect, look.radius, look.control_edge(true), StrokeKind::Inside);
    }
    focus_ring(ui, &response, rect, look);
    let (icon, colour) = if own { (Icon::Unchain, look.warn) } else { (Icon::Chain, look.hold) };
    mark(ui, pos2(rect.left() + gap::XS + 2.0, rect.center().y), icon, text, colour);
    if keys.is_empty() { response.on_hover_text(name) } else { response.on_hover_text(format!("{name}  ({keys})")) }
}
