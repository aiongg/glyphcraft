//! The scales at the left of the row of weights: one for every further axis the font has drawings along (width, slant,
//! size …). A scale says where the row stands on its axis and leads elsewhere: the row, the texts and every place follow.
//!
//! The dots are where something is drawn. A press or a drag near one goes there, else to the place between; a double
//! click goes back to where the font starts from. The arrow keys go from dot to dot.

use egui::{Align2, CursorIcon, EventFilter, Id, Key, Layout, Modifiers, Rect, Role, ScrollArea, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};

use glyphcraft_model::axes;

use super::Places;
use super::blend::Bad;
use crate::app::GlyphCraftApp;
use crate::places::kit::text::{lay_line, number};
use crate::places::kit::{controls, part, say};
use crate::places::shared::weights::Scale;
use crate::places::tokens::{Look, font, gap, size};

/// The part of the row the scales take, and how wide they are at least and at most.
const PART: f32 = 0.24;
const WIDTH: std::ops::RangeInclusive<f32> = 92.0..=150.0;
/// The height of a scale: its name with the number, and the track.
const HEIGHT: f32 = 35.0;
const TRACK: f32 = 18.0;
/// How near to a dot the pointer is at it, in points.
const NEAR: f32 = 5.0;

/// The part of `row` for the scales, and the rest for the weights. A font without further axes gives all to the weights.
pub fn split(row: Rect, places: &Places) -> (Option<Rect>, Rect) {
    if places.doc.as_ref().is_none_or(|doc| doc.scales.is_empty()) {
        return (None, row);
    }
    let width = (row.width() * PART).clamp(*WIDTH.start(), *WIDTH.end());
    let at = row.left() + width.min(row.width() / 2.0);
    (Some(Rect::from_min_max(row.min, pos2(at, row.bottom()))), Rect::from_min_max(pos2(at, row.top()), row.max))
}

/// Where `x` on the track is on the axis: at a dot when it is near one.
fn value(scale: &Scale, x: f32, (left, right): (f32, f32)) -> f64 {
    let (low, high) = scale.ends();
    let at = |v: f64| left + (right - left) * ((v - low) / (high - low)) as f32;
    let dot = scale.stops.iter().copied().min_by(|a, b| (at(*a) - x).abs().total_cmp(&(at(*b) - x).abs()));
    if let Some(dot) = dot.filter(|v| (at(*v) - x).abs() <= NEAR) {
        return dot;
    }
    let part = f64::from(((x - left) / (right - left).max(1.0)).clamp(0.0, 1.0));
    scale.round(low + (high - low) * part)
}

/// A scale. At the places `bad` stands a drawing of the held letter that does not blend. Returns where it was led to.
fn one(ui: &mut Ui, id: Id, scale: &Scale, bad: &[f64]) -> Option<f64> {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::line(HEIGHT))).1.shrink2(vec2(gap::M, 0.0));
    let shown = number(scale.shown(scale.at).round());
    let y = rect.top() + (rect.height() - TRACK) / 2.0 + 1.0;
    let end = say(ui, pos2(rect.right(), y), Align2::RIGHT_CENTER, &shown, font(size::SMALL), if scale.away() { look.hold } else { look.text });
    lay_line(ui, pos2(rect.left(), y), &scale.name, font(size::SMALL), look.quiet, end.left() - gap::XS - rect.left());

    let area = Rect::from_min_max(pos2(rect.left(), rect.bottom() - TRACK), rect.max);
    let response = ui.interact(area, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
    response.widget_info(|| {
        let mut info = WidgetInfo::slider(true, scale.shown(scale.at), scale.name.as_str());
        info.role = Role::Slider;
        info
    });
    let y = area.center().y;
    let ends = (area.left() + 7.0, area.right() - 7.0);
    let (low, high) = scale.ends();
    let at = |v: f64| ends.0 + (ends.1 - ends.0) * ((v - low) / (high - low)) as f32;
    ui.painter().line_segment([pos2(ends.0, y), pos2(ends.1, y)], Stroke::new(3.0, look.track));
    for stop in &scale.stops {
        let warns = bad.iter().any(|v| (v - stop).abs() < 1e-6);
        ui.painter().circle_filled(pos2(at(*stop), y), 4.0, if warns { look.warn } else { look.dot_drawn });
    }
    ui.painter().circle(pos2(at(scale.at), y), 6.0, look.paper, Stroke::new(2.0, look.hold));
    controls::focus_ring(ui, &response, area, look);

    if response.has_focus() {
        let arrows = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
        let pressed = |key: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if pressed(Key::ArrowLeft) {
            return scale.stop(false);
        }
        if pressed(Key::ArrowRight) {
            return scale.stop(true);
        }
    }
    if response.double_clicked() {
        return Some(scale.home);
    }
    let pointer = response.interact_pointer_pos().filter(|_| response.dragged() || response.clicked())?;
    Some(value(scale, pointer.x, ends))
}

/// The scales in `rect`, from top to bottom; more than it has room for scroll.
pub fn show(ui: &mut Ui, rect: Rect, bad: &[Bad], places: &mut Places, app: &mut GlyphCraftApp, second: bool) {
    let look = Look::of(ui);
    let slot = if second { places.second.as_ref().map(|s| s.id) } else { Some(places.first.id) };
    let held = places.with(app, second, |_, cx| cx.view.weight().map(|w| w.location.clone())).flatten();
    let (Some(slot), Some(doc), Some(mut location)) = (slot, places.doc.clone(), held) else { return };
    let mut to = None;
    part(ui, rect, (slot, "scales"), Layout::top_down(egui::Align::Min), |ui| {
        ScrollArea::vertical().id_salt("scales").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.add_space(gap::XS);
            for scale in doc.scales.iter() {
                let master = |bad: &Bad| doc.font.master(&bad.master).ok().map(|m| axes::design_value(&m.location, scale.axis));
                let bad: Vec<f64> = bad.iter().filter_map(master).collect();
                to = one(ui, slot.with(("scale", &scale.tag)), scale, &bad).map(|v| (scale.axis, v)).or(to);
            }
        });
    });
    ui.painter().vline(rect.right() - 0.5, rect.shrink2(vec2(0.0, gap::S)).y_range(), look.rule());
    if let Some((axis, v)) = to
        && let Some(slot) = location.get_mut(axis)
        && *slot != v
    {
        *slot = v;
        places.stand(app, second, &location);
        ui.ctx().request_repaint();
    }
}
