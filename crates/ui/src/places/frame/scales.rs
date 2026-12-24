//! An axis of the strip at the bottom ([`super::weights_row`]): its head and its track. Every axis has the same.
//!
//! A dot stands at every stop, filled where something is drawn. A press or a drag near one goes there, else to the place
//! between; a double click goes back to where the font starts from. The arrow keys go from stop to stop.

use egui::{Align, Align2, CursorIcon, EventFilter, Id, Key, Layout, Modifiers, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_model::{Font, axes};

use super::FrameWords;
use super::blend::Bad;
use crate::places::kit::text::{lay_line, number};
use crate::places::kit::{self, Icon, controls, icon, icon_button, part, press, say};
use crate::places::shared::doc::Doc;
use crate::places::shared::weights::{self, APART, Scale};
use crate::places::tokens::{Look, bold, font, gap, size};

/// How near to a dot the pointer is at it, in points.
const NEAR: f32 = 5.0;
/// The number field of a head, in a wide axis and in a narrow one.
const FIELD: [f32; 2] = [62.0, 46.0];

/// A place of an axis that has a dot, and a column while the axis is open.
pub struct Stop {
    pub v: f64,
    pub name: String,
    /// Its number, where the name has no room; empty in a font without axes.
    pub short: String,
    /// The place in the row of the weight it is; `None` on a further axis.
    pub weight: Option<usize>,
    pub drawn: bool,
    /// A drawing of the held letter there does not blend.
    pub bad: bool,
}

/// An axis as the strip shows it.
pub struct Axis {
    pub scale: Scale,
    pub name: String,
    pub stops: Vec<Stop>,
    /// Its places have numbers, and there are places between the stops: not in a font without axes.
    pub numbers: bool,
}

/// What follows a number on the axis `tag`.
fn unit(tag: &str) -> &'static str {
    match tag {
        "opsz" => " pt",
        "slnt" => "\u{b0}",
        _ => "",
    }
}

/// What the font calls the place on `axis` with the number `shown`, else that number.
fn called(axis: &glyphcraft_model::Axis, shown: f64) -> String {
    let label = axis.labels.iter().find(|label| (label.user_value - shown).abs() < 0.05 && !label.name.is_empty());
    label.map_or_else(|| format!("{}{}", number(shown), unit(&axis.tag)), |label| label.name.clone())
}

fn title(axis: &glyphcraft_model::Axis) -> String {
    if axis.name.is_empty() { axis.tag.clone() } else { axis.name.clone() }
}

/// The axes of the font while the weight `held` is held, the one of the row first. `plain` names the row of a font without
/// axes.
pub fn of(doc: &Doc, held: usize, bad: &[Bad], plain: &str) -> Vec<Axis> {
    let font: &Font = &doc.font;
    let mut out = Vec::new();
    if let Some(scale) = weights::run(font, &doc.weights, (doc.along, doc.passing), held, doc.start) {
        let named = doc.along.and_then(|along| font.axes.get(along));
        let row = doc.weights.iter().enumerate().filter(|(i, _)| Some(*i) != doc.passing);
        let stop = |((i, weight), v): ((usize, &weights::Weight), &f64)| Stop {
            v: *v,
            name: doc.names.get(i).unwrap_or(&weight.name).clone(),
            short: if named.is_some() { number(scale.shown(*v)) } else { String::new() },
            weight: Some(i),
            drawn: weight.drawn.is_some(),
            bad: bad.iter().any(|bad| weight.drawn.as_deref() == Some(bad.master.as_str())),
        };
        let stops = row.zip(&scale.stops).map(stop).collect();
        out.push(Axis { name: named.map_or_else(|| plain.to_string(), title), stops, numbers: named.is_some(), scale });
    }
    for scale in doc.scales.iter() {
        let Some(axis) = font.axes.get(scale.axis) else { continue };
        let at = |bad: &Bad| font.master(&bad.master).ok().map(|m| axes::design_value(&m.location, scale.axis));
        let warns: Vec<f64> = bad.iter().filter_map(at).collect();
        let stop = |v: &f64| Stop {
            v: *v,
            name: called(axis, scale.shown(*v)),
            short: number(scale.shown(*v)),
            weight: None,
            drawn: true,
            bad: warns.iter().any(|at| (at - v).abs() < APART),
        };
        out.push(Axis { name: title(axis), stops: scale.stops.iter().map(stop).collect(), numbers: true, scale: scale.clone() });
    }
    out
}

/// How an axis stands in the strip.
#[derive(Clone, Copy)]
pub struct Stands {
    pub open: bool,
    /// A press on the head changes which axes are open.
    pub can: bool,
    /// It is too narrow for the wide field and for a reset with nothing to do.
    pub small: bool,
}

/// What was done at a head.
#[derive(Default)]
pub struct Did {
    pub pressed: bool,
    pub to: Option<f64>,
}

/// The number typed in a field of an axis.
fn read(text: &str) -> Option<f64> {
    let number = text.trim().trim_end_matches("pt").trim_end_matches('\u{b0}').trim().replace(',', ".");
    number.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The head of an axis in `rect`: its name, its number and the way back to where the font starts from.
pub fn head(ui: &mut Ui, rect: Rect, id: Id, axis: &Axis, stands: Stands, words: &FrameWords) -> Did {
    let look = Look::of(ui);
    let scale = &axis.scale;
    let mut did = Did::default();
    let mut right = rect.right();
    if !stands.small || scale.away() {
        let at = Rect::from_min_max(pos2(right - size::icon_button(), rect.top()), pos2(right, rect.bottom()));
        let back = part(ui, at, (id, "reset"), Layout::left_to_right(Align::Center), |ui| {
            icon_button(ui, Icon::Reset, words.reset.as_str(), "", None, scale.away()).clicked()
        });
        if back {
            did.to = Some(scale.home);
        }
        right = at.left() - gap::XS;
    }
    if axis.numbers {
        let [wide, narrow] = FIELD;
        let at = Rect::from_min_max(pos2(right - size::line(if stands.small { narrow } else { wide }), rect.top()), pos2(right, rect.bottom()));
        let typed = kit::typed_number(ui, at, id.with("number"), &axis.name, &number(scale.shown(scale.at)), "", false);
        let unit = unit(&scale.tag).trim_start();
        if !stands.small && !typed.has_focus && !unit.is_empty() {
            say(ui, pos2(at.right() - gap::S, at.center().y), Align2::RIGHT_CENTER, unit, font(size::CAPTION), look.quiet);
        }
        if let Some(shown) = typed.entered.as_deref().and_then(read) {
            did.to = Some(scale.placed(shown));
        }
        right = at.left() - gap::XS;
    }
    let name = Rect::from_min_max(rect.min, pos2(right.max(rect.left()), rect.bottom()));
    let mut left = name.left();
    if stands.can {
        let response = press(ui, name, id.with("head"), &axis.name, true);
        let sign = Rect::from_min_size(pos2(left, name.top()), vec2(size::icon(), name.height()));
        let colour = if response.hovered() { look.hold } else { look.quiet };
        icon::paint(ui.painter(), sign, if stands.open { Icon::Down } else { Icon::Fold }, size::icon(), colour);
        controls::focus_ring(ui, &response, name, look);
        did.pressed = response.clicked();
        let _ = response.on_hover_text(if stands.open { axis.name.as_str() } else { words.open_axis.as_str() });
        left = sign.right() + gap::XS;
    }
    lay_line(ui, pos2(left, name.center().y), &axis.name, bold(size::SMALL), look.text, name.right() - left);
    did
}

/// A stop on a track: its place on the axis, and on the screen.
pub struct Dot {
    pub v: f64,
    pub x: f32,
    pub drawn: bool,
    pub bad: bool,
}

/// How a track is drawn.
#[derive(Clone, Copy, Default)]
pub struct Line {
    /// The part before the handle has the accent.
    pub filled: bool,
    /// It runs on to the left and to the right, where there are more stops.
    pub more: [bool; 2],
}

/// The value at `at` along `points`, which rise in their first number: in line between two of them, that of the nearest
/// beyond the ends.
pub fn along(points: impl IntoIterator<Item = (f64, f64)>, at: f64) -> f64 {
    let mut before: Option<(f64, f64)> = None;
    for (key, value) in points {
        if at <= key {
            return match before {
                Some((low, from)) if key > low => from + (value - from) * ((at - low) / (key - low)),
                _ => value,
            };
        }
        before = Some((key, value));
    }
    before.map_or(0.0, |(_, value)| value)
}

/// Where `x` on the track is on the axis: at a dot when it is near one, or when there is nothing between them.
fn value(axis: &Axis, dots: &[Dot], x: f32) -> Option<f64> {
    let dot = dots.iter().min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))?;
    if !axis.numbers || (dot.x - x).abs() <= NEAR {
        return Some(dot.v);
    }
    let v = axis.scale.round(along(dots.iter().map(|dot| (f64::from(dot.x), dot.v)), f64::from(x)));
    // Not beyond the stops that show.
    Some(v.max(dots.first()?.v).min(dots.last()?.v))
}

/// The track of an axis in `area`, with the handle where it stands. Returns where it was led to.
pub fn track(ui: &mut Ui, area: Rect, id: Id, axis: &Axis, dots: &[Dot], line: Line) -> (Option<Response>, Option<f64>) {
    let look = Look::of(ui);
    let scale = &axis.scale;
    let (Some(first), Some(last)) = (dots.first(), dots.last()) else { return (None, None) };
    let y = area.center().y;
    let room = Rect::from_x_y_ranges(first.x - 8.0..=last.x + 8.0, area.y_range());
    let response = ui.interact(room, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
    response.widget_info(|| {
        let mut info = WidgetInfo::slider(true, if axis.numbers { scale.shown(scale.at) } else { scale.at }, axis.name.as_str());
        info.role = Role::Slider;
        info
    });
    let at = along(dots.iter().map(|dot| (dot.v, f64::from(dot.x))), scale.at) as f32;
    let [before, after] = line.more;
    let ends = [pos2(if before { area.left() } else { first.x }, y), pos2(if after { area.right() } else { last.x }, y)];
    ui.painter().line_segment(ends, Stroke::new(2.0, look.track));
    if line.filled {
        ui.painter().line_segment([pos2(first.x, y), pos2(at, y)], Stroke::new(2.0, look.hold));
    }
    for dot in dots {
        let place = pos2(dot.x, y);
        if dot.bad {
            ui.painter().circle_filled(place, 3.0, look.warn);
        } else if dot.drawn {
            ui.painter().circle_filled(place, 3.0, look.dot_drawn);
        } else {
            ui.painter().circle(place, 2.5, look.pane, Stroke::new(1.5, look.between));
        }
    }
    ui.painter().circle(pos2(at, y), 5.5, look.paper, Stroke::new(2.0, look.hold));
    controls::focus_ring(ui, &response, room, look);

    let mut to = None;
    if response.has_focus() {
        let arrows = EventFilter { horizontal_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
        let pressed = |key: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if pressed(Key::ArrowLeft) {
            to = scale.stop(false);
        } else if pressed(Key::ArrowRight) {
            to = scale.stop(true);
        }
    }
    if response.double_clicked() {
        to = Some(scale.home);
    } else if let Some(pointer) = response.interact_pointer_pos()
        && (response.dragged() || response.clicked())
    {
        to = value(axis, dots, pointer.x);
    }
    (Some(response), to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_between_two_stops_lies_in_line_and_none_lies_beyond_the_ends() {
        let stops = [(100.0, 0.0), (400.0, 1.0), (900.0, 2.0)];
        let at = |v| along(stops, v);
        assert_eq!([at(0.0), at(100.0), at(250.0), at(400.0), at(650.0), at(2000.0)], [0.0, 0.0, 0.5, 1.0, 1.5, 2.0]);
        assert_eq!(along([(5.0, 7.0), (5.0, 8.0)], 5.0), 7.0, "two stops at one place");
        assert_eq!(along([], 1.0), 0.0);
    }

    #[test]
    fn a_number_is_read_with_its_unit_and_nothing_else_is() {
        assert_eq!([read(" 18 pt"), read("-6\u{b0}"), read("12,5"), read("bold"), read("")], [Some(18.0), Some(-6.0), Some(12.5), None, None]);
        assert_eq!(read("inf"), None);
    }
}
