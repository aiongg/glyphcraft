//! A letter with a number under it, small enough to stand in a row.

use egui::{Align2, Rect, Response, Ui, pos2, vec2};

use super::icon::{self, Icon};
use super::text::say;
use super::way::{self, Way};
use super::{press, press_on};
use crate::places::shared::cell::{self, Cell};
use crate::places::shared::ink::Ink;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, font, size};

/// A chip.
#[derive(Clone, Debug, Default)]
pub struct Chip {
    pub name: std::sync::Arc<str>,
    /// What stands under the letter.
    pub under: String,
    /// It is the letter one holds.
    pub held: bool,
    /// It stands on its own: an edge around it.
    pub loose: bool,
    /// What is under it needs a look.
    pub off: bool,
    /// It could follow others and has a value of its own: a broken link at its corner.
    pub broken: bool,
    /// It is about to leave: pale.
    pub gone: bool,
    pub tip: String,
    /// What the × at its corner does, which shows under the pointer; empty for a chip without one ([`chips_out`]).
    pub out: String,
}

/// How far an accent on a capital may stand over the chip, in points.
const OVER: f32 = 5.0;
/// The side of the sign at the corner of a chip.
const CORNER: f32 = 12.0;

/// Draws a chip with its letter `letter` points to the em.
pub fn chip(ui: &mut Ui, view: &View, ink: &Ink, chip: &Chip, letter: f32) -> Response {
    let look = Look::of(ui);
    // The mockup draws a letter of 34 on a body of 2280 units for an em of 2000.
    let scale = letter / (view.em() as f32 * 1.14);
    let wide = cell::width(ui.painter(), look, view, &chip.name, letter, scale);
    let cap = if chip.under.is_empty() { 0.0 } else { 15.0 };
    let under = super::lay(ui.painter(), &chip.under, font(size::CAPTION), look.quiet).size().x;
    let rect = ui.allocate_space(vec2((wide + 10.0).max(28.0).max(under + 6.0), letter + cap + 2.0)).1;
    let name = if chip.tip.is_empty() { chip.name.to_string() } else { chip.tip.clone() };
    let response = press_on(ui, rect, ui.scope_id().with(("chip", &chip.name)), &name, true, chip.held);
    if chip.held || response.hovered() {
        ui.painter().rect_filled(rect, look.radius_chip, if chip.held { look.soft } else { look.hover });
    }
    if chip.loose {
        let fill = if response.hovered() { look.hover } else { look.paper };
        ui.painter().rect(rect.shrink(0.5), look.radius_chip, fill, look.control_edge(false), egui::StrokeKind::Inside);
    }
    let colour = match (chip.gone, chip.broken) {
        (true, _) => look.pale,
        (false, true) => look.warn,
        (false, false) => look.ink,
    };
    let inside = ui.painter().with_clip_rect(ui.clip_rect().intersect(Rect::from_min_max(pos2(rect.min.x, rect.min.y - OVER), rect.max)));
    let room = Rect::from_min_size(rect.min, vec2(rect.width(), letter + 2.0)).shrink2(vec2(2.0, 0.0));
    cell::letter(&inside, look, view, ink, &chip.name, Cell { room, base: rect.top() + letter * 0.72, scale }, colour);
    if chip.broken {
        let at = Rect::from_center_size(pos2(rect.right() - 4.0, rect.top() + 5.0), egui::Vec2::splat(CORNER));
        icon::paint(ui.painter(), Way::of(rect).rect(at), Icon::Unchain, CORNER, look.warn);
    }
    if !chip.under.is_empty() {
        let (face, colour) = if chip.off { (bold(size::CAPTION), look.warn) } else { (font(size::CAPTION), look.quiet) };
        say(ui, pos2(rect.center().x, rect.bottom() - 3.0), Align2::CENTER_BOTTOM, &chip.under, face, colour);
    }
    response.on_hover_text(name)
}

/// Chips in rows, called `name`, as many as fit beside each other. Returns the letter that was pressed. `after` draws what follows the
/// last one.
pub fn chips(
    ui: &mut Ui,
    name: &str,
    view: &View,
    ink: &Ink,
    list: &[Chip],
    letter: f32,
    after: impl FnOnce(&mut Ui),
) -> Option<std::sync::Arc<str>> {
    chips_out(ui, name, view, ink, list, letter, after).filter(|(_, out)| !out).map(|(name, _)| name)
}

/// [`chips`] that one can take out: also returns whether the letter is to go, by its × or a right click ([`Chip::out`]).
pub fn chips_out(
    ui: &mut Ui,
    name: &str,
    view: &View,
    ink: &Ink,
    list: &[Chip],
    letter: f32,
    after: impl FnOnce(&mut Ui),
) -> Option<(std::sync::Arc<str>, bool)> {
    let mut picked = None;
    let left = ui.max_rect().left() - 5.0;
    let area = Rect::from_min_max(pos2(left, ui.cursor().top()), pos2(ui.max_rect().right() + 5.0, f32::INFINITY));
    let mut child =
        ui.new_child(egui::UiBuilder::new().max_rect(area).layout(way::from_start(egui::Align::Min).with_main_wrap(true)).id_salt(name));
    child.spacing_mut().item_spacing = vec2(2.0, 2.0);
    for one in list {
        let response = chip(&mut child, view, ink, one, letter);
        let goes = !one.out.is_empty();
        // The × covers the chip under the pointer, so the room counts and not what is on top there.
        let crossed = goes && child.rect_contains_pointer(response.rect) && cross(&child, &response, &one.out);
        if crossed || (goes && response.secondary_clicked()) {
            picked = Some((std::sync::Arc::clone(&one.name), true));
        } else if response.clicked() {
            picked = Some((std::sync::Arc::clone(&one.name), false));
        }
    }
    after(&mut child);
    let used = child.min_rect().height();
    ui.allocate_space(vec2(ui.available_width(), used));
    picked
}

/// The × at the corner of a chip; whether it was pressed.
fn cross(ui: &Ui, chip: &Response, name: &str) -> bool {
    let look = Look::of(ui);
    let at = Rect::from_min_max(pos2(chip.rect.right() - CORNER, chip.rect.top()), pos2(chip.rect.right(), chip.rect.top() + CORNER));
    let at = Way::of(chip.rect).rect(at);
    let response = press(ui, at, chip.id.with("out"), name, true);
    ui.painter().rect_filled(at, look.radius_chip, look.paper);
    icon::paint(ui.painter(), at, Icon::Close, CORNER, if response.hovered() { look.warn } else { look.icon });
    response.on_hover_text(name).clicked()
}
