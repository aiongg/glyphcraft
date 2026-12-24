//! The label over each line of the canvas. Its parts are fields that change where they stand: size, weight, the place on
//! every other axis, line spacing. At its left is the grip that moves the line, at its right what copies and deletes it. The
//! lower edge of the line in use is dragged for its line spacing, and under the last line stands Add Line.
//!
//! What one changes about a line brings it into use. A click on its label beside the fields selects the line as a whole.
//! Size and line spacing are undo steps, a whole drag one.

use std::rc::Rc;

use craft::ui::contract::{Entry, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Color32, CursorIcon, Id, Layout, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};

use super::lay::Block;
use super::texts::{At, TextId};
use super::{Edit, EditWords, typing};
use crate::places::PlaceCx;
use crate::places::kit::text::{beside, lay_in};
use crate::places::kit::{self, Icon, icon, number};
use crate::places::shared::weights::Scale;
use crate::places::tokens::{Look, font, gap, size};

/// The sizes and line spacings to choose from.
const COMMON_SIZES: [f64; 10] = [12.0, 18.0, 24.0, 36.0, 48.0, 72.0, 96.0, 128.0, 200.0, 400.0];
const COMMON_LEADS: [f64; 6] = [100.0, 110.0, 120.0, 130.0, 150.0, 200.0];
/// The height of a field, and the rooms of its parts.
const HEIGHT: f32 = 24.0;
const ARROW: f32 = 16.0;
const SIGN: f32 = 18.0;
/// The widest name of a weight.
const WEIGHT: f32 = 130.0;
/// The room a number has at least while it is typed.
const TYPING: f32 = 58.0;
/// The lower edge of a line: how near the pointer takes it, and the bar that shows it.
const NEAR: f32 = 4.0;
const BAR: Vec2 = vec2(28.0, 3.0);
/// A drag this long goes along a whole axis.
const ALONG: f64 = 200.0;
/// A font with more axes than this shows those in the label that stand away from where the font starts from.
const MOST_AXES: usize = 3;
/// The lower edge of a line goes by so many percent of line spacing.
const LEAD_STEP: f64 = 5.0;

/// A number of the label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Size,
    Lead,
    /// The place on an axis, by its place among the scales.
    Axis(usize),
}

/// What the labels keep from one pass to the next.
#[derive(Default)]
pub struct Labels {
    /// The number that is typed, and whether it still waits for the keyboard.
    open: Option<(TextId, Part, bool)>,
}

/// What was done at a label.
enum Act {
    Number(TextId, Part, f64),
    Weight(TextId, usize),
    Double(TextId),
    Delete(TextId),
    /// Moves a line this many places down.
    Move(TextId, isize),
    /// Selects the line as a whole.
    Choose(TextId),
    Add,
}

/// How a number shows.
struct Number<'a> {
    name: &'a str,
    value: f64,
    unit: &'a str,
    sign: Option<Icon>,
    common: &'a [f64],
    /// How far it goes for each point of a drag.
    step: f64,
}

/// Where a field stands and how it looks.
struct Stand {
    /// Its left end, at the middle of its height.
    at: Pos2,
    id: Id,
    color: Color32,
    /// The arrow of the choices shows.
    arrow: bool,
}

/// The ground of a field the pointer is on.
fn ground(ui: &Ui, rect: Rect, look: &Look) {
    ui.painter().rect(rect, look.radius, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
}

fn told(response: &Response, role: Role, name: &str, value: &str) {
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(role, true, name);
        info.current_text_value = Some(value.to_string());
        info
    });
}

/// What was typed into a number, with or without its unit.
fn read(text: &str, unit: &str) -> Option<f64> {
    let text = text.trim();
    let text = text.strip_suffix(unit).unwrap_or(text).trim().replace(',', ".");
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A number: a drag on it changes it, a click types it, the arrow has the common ones. Returns its right end, and the number
/// it was given; `Err` for something typed that is none.
fn number_field(ui: &mut Ui, open: &mut Option<bool>, now: &Number<'_>, stand: &Stand) -> (f32, Option<Result<f64, ()>>) {
    let look = Look::of(ui);
    let shown = number(now.value);
    let digits = kit::lay(ui.painter(), &shown, font(size::TEXT), stand.color);
    let unit = kit::lay(ui.painter(), now.unit, font(size::TEXT), look.quiet);
    let sign = if now.sign.is_some() { SIGN } else { 0.0 };
    let words = gap::XS + sign + digits.size().x + gap::XS + unit.size().x + gap::XS;
    let height = size::line(HEIGHT);
    let min = pos2(stand.at.x, stand.at.y - height / 2.0);
    if let Some(take) = *open {
        let rect = Rect::from_min_size(min, vec2(words.max(size::line(TYPING)), height));
        let typed = kit::typed_number(ui, rect, stand.id.with("typed"), now.name, &shown, "", take);
        let entered = typed.entered.as_deref().map(|text| read(text, now.unit).ok_or(()));
        *open = if typed.has_focus && (entered.is_none() || typed.stepped) {
            Some(false)
        } else {
            // Until the keyboard is there it is asked for.
            Some(true).filter(|_| take && entered.is_none())
        };
        return (rect.right() + ARROW, entered);
    }
    let rect = Rect::from_min_size(min, vec2(words, height));
    let response = ui.interact(rect, stand.id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
    told(&response, Role::Button, now.name, &format!("{shown} {}", now.unit));
    let arrow = Rect::from_min_size(pos2(rect.right(), min.y), vec2(ARROW, height));
    let choices = ui.interact(arrow, stand.id.with("arrow"), Sense::click());
    let over = response.hovered() || response.dragged() || choices.hovered();
    if over {
        ground(ui, rect.union(arrow), look);
    }
    let mut x = rect.left() + gap::XS;
    if let Some(sign) = now.sign {
        let room = Rect::from_center_size(pos2(x + SIGN / 2.0 - 1.0, stand.at.y), Vec2::splat(SIGN));
        icon::paint(ui.painter(), room, sign, size::icon(), look.icon);
        x += SIGN;
    }
    let after = x + digits.size().x + gap::XS;
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(x, stand.at.y), digits.size()).min, digits, stand.color);
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(after, stand.at.y), unit.size()).min, unit, look.quiet);
    if over || stand.arrow {
        icon::paint(ui.painter(), arrow, Icon::Down, size::icon(), look.quiet);
    }
    let mut to = None;
    if response.drag_started() {
        ui.data_mut(|d| d.insert_temp(stand.id, now.value));
    }
    if response.dragged()
        && let Some(from) = ui.data(|d| d.get_temp::<f64>(stand.id))
        && let Some(by) = response.total_drag_delta()
    {
        let fast = if ui.input(|i| i.modifiers.shift) { 10.0 } else { 1.0 };
        let new = (from + f64::from(by.x) * now.step * fast).round();
        to = Some(new).filter(|new| *new != now.value);
    }
    if response.clicked() {
        *open = Some(true);
        ui.ctx().request_repaint();
    }
    let entries: Vec<Entry<usize>> = now.common.iter().enumerate().map(|(i, v)| Entry::new(i, format!("{} {}", number(*v), now.unit))).collect();
    let picked = Menu::new(now.name.to_string()).opened_by(&choices, Trigger::Click).pick(ui, &entries).picked;
    to = kit::picked(picked, ui).and_then(|i| now.common.get(i).copied()).or(to);
    response.on_hover_text(now.name);
    (arrow.right(), to.map(Ok))
}

/// The weight: a list. `now` is `None` where the rows of the line have different ones.
fn weight_field(ui: &mut Ui, name: &str, now: Option<usize>, names: &[String], stand: &Stand) -> (f32, Option<usize>) {
    let look = Look::of(ui);
    let words = now.and_then(|at| names.get(at)).map_or("–", String::as_str);
    let laid = lay_in(ui.painter(), words, font(size::TEXT), stand.color, size::line(WEIGHT));
    let height = size::line(HEIGHT);
    let rect = Rect::from_min_size(pos2(stand.at.x, stand.at.y - height / 2.0), vec2(gap::XS + laid.size().x + gap::XS + ARROW, height));
    let response = ui.interact(rect, stand.id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    told(&response, Role::ComboBox, name, words);
    if response.hovered() {
        ground(ui, rect, look);
    }
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + gap::XS, stand.at.y), laid.size()).min, laid, stand.color);
    if response.hovered() || stand.arrow {
        let arrow = Rect::from_min_max(pos2(rect.right() - ARROW, rect.top()), rect.max);
        icon::paint(ui.painter(), arrow, Icon::Down, size::icon(), look.quiet);
    }
    let entries: Vec<Entry<usize>> = names.iter().enumerate().map(|(i, name)| Entry::new(i, name.clone())).collect();
    let picked = Menu::new(name.to_string()).opened_by(&response, Trigger::Click).pick(ui, &entries).picked;
    response.on_hover_text(name);
    (rect.right(), kit::picked(picked, ui))
}

impl Edit {
    /// The labels of the lines that show, and Add Line.
    pub(super) fn labels(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let laid = Rc::clone(&self.canvas.laid);
        let mut act = None;
        if !ui.input(|i| i.pointer.any_down()) {
            self.canvas.stack.measured();
        }
        self.canvas.labelled.clear();
        for (at, block) in laid.blocks.iter().enumerate() {
            if let Some(y) = self.canvas.head_of(block) {
                act = self.label(ui, block, y, cx).or(act);
                act = self.grip(ui, (at, block), y, &laid.blocks, cx).or(act);
            }
            act = self.lower_edge(ui, block, cx).or(act);
        }
        act = self.add_line(ui, laid.blocks.last(), cx).or(act);
        if let Some(act) = act {
            self.act(ui, act, cx);
            ui.ctx().request_repaint();
        }
    }

    /// The fields of a line and its two buttons, with their middle at the height `y`.
    fn label(&mut self, ui: &mut Ui, block: &Block, y: f32, cx: &mut PlaceCx<'_>) -> Option<Act> {
        let id = block.text;
        let look = Look::of(ui);
        let desk = self.canvas.desk();
        let height = size::line(HEIGHT);
        let row = Rect::from_x_y_ranges(desk.x_range(), y - height / 2.0..=y + height / 2.0);
        self.canvas.labelled.push(row);
        let words = Env::of(ui).words::<EditWords>();
        // Where it stands over the letters of its line, on a view that is zoomed in, a press between the fields is theirs.
        let first = self.canvas.laid.lines.get(block.lines.start).map(|line| self.canvas.eye.to_screen((0.0, line.top).into()).y);
        let mut act = None;
        if first.is_some_and(|first| row.bottom() <= first + 1.0) {
            let response = ui.interact(row, cx.slot.with(("label row", id)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, words.line.as_str()));
            act = response.clicked().then_some(Act::Choose(id));
        }
        let used = self.canvas.in_use() == Some(id);
        let screen = |y: f64| self.canvas.eye.to_screen((0.0, y).into()).y;
        let (top, bottom) = (screen(self.canvas.top_of(block)), screen(block.bottom));
        let pointed = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| desk.contains(at) && at.y >= top && at.y < bottom);
        let color = if used { look.hold } else { look.quiet };
        let arrow = used || pointed;

        let doc = Rc::clone(&cx.view.doc);
        let text = self.canvas.stack.get(id)?;
        let own = text.own.values().any(|own| own.at.is_some());
        let weight = text.at.find(&doc.weights).filter(|_| !own);
        let (points, lead) = (f64::from(text.size.round()), f64::from((text.lead * 100.0).round()));
        let mut numbers: Vec<(Part, Number<'_>)> = Vec::with_capacity(doc.scales.len() + 2);
        numbers.push((Part::Size, Number { name: words.size.as_str(), value: points, unit: "pt", sign: None, common: &COMMON_SIZES, step: 1.0 }));
        let stops: Vec<Vec<f64>> = doc.scales.iter().map(|scale| scale.stops.iter().map(|v| scale.shown(*v).round()).collect()).collect();
        for (i, (scale, stops)) in doc.scales.iter().zip(&stops).enumerate() {
            let (low, high) = scale.ends();
            let step = ((scale.shown(high) - scale.shown(low)).abs() / ALONG).clamp(0.05, 10.0);
            let unit = if scale.tag == "opsz" { "pt" } else { "" };
            let value = scale.shown(scale.at).round();
            numbers.push((Part::Axis(i), Number { name: scale.name.as_str(), value, unit, sign: None, common: stops, step }));
        }
        // The weight is an axis too.
        if doc.scales.len() + 1 > MOST_AXES {
            numbers.retain(|(part, _)| match part {
                Part::Axis(i) => doc.scales.get(*i).is_some_and(Scale::away),
                _ => true,
            });
        }
        let sign = Some(Icon::LineSpacing);
        numbers.push((Part::Lead, Number { name: words.line_spacing.as_str(), value: lead, unit: "%", sign, common: &COMMON_LEADS, step: 1.0 }));

        let slot = cx.slot.with(("label", id));
        // Panels that stand over the canvas cover its left.
        let first = Rect::from_min_size(row.min + vec2(gap::XS, 0.0), vec2(size::icon_button(), height));
        let mut x = beside(ui.ctx(), cx.slot, first).right() + gap::XS;
        let end = desk.right() - 2.0 * size::icon_button() - gap::M;
        for (at, (part, now)) in numbers.iter().enumerate() {
            if x + TYPING > end {
                break;
            }
            let was = self.label.open.filter(|(text, what, _)| (*text, *what) == (id, *part)).map(|(_, _, take)| take);
            let mut open = was;
            let stand = Stand { at: pos2(x, y), id: slot.with(*part), color, arrow };
            let (right, new) = number_field(ui, &mut open, now, &stand);
            if open != was {
                self.label.open = open.map(|take| (id, *part, take));
            }
            match new {
                Some(Ok(value)) => act = Some(Act::Number(id, *part, value)),
                Some(Err(())) => cx.say(words.no_number.as_str()),
                None => {}
            }
            x = right + gap::S;
            if at == 0 && doc.weights.len() > 1 && x + TYPING <= end {
                let stand = Stand { at: pos2(x, y), id: slot.with("weight"), color, arrow };
                let (right, new) = weight_field(ui, words.weight.as_str(), weight, &doc.names, &stand);
                act = new.map(|weight| Act::Weight(id, weight)).or(act);
                x = right + gap::S;
            }
        }
        if arrow {
            let buttons = Rect::from_min_max(pos2(end, row.top()), pos2(desk.right() - gap::S, row.bottom()));
            kit::part(ui, buttons, ("line buttons", id), Layout::left_to_right(Align::Center), |ui| {
                if kit::icon_button(ui, Icon::Copy, words.duplicate_line.as_str(), "", None, true).clicked() {
                    act = Some(Act::Double(id));
                }
                if kit::icon_button(ui, Icon::Trash, words.delete_line.as_str(), "", None, true).clicked() {
                    act = Some(Act::Delete(id));
                }
            });
        }
        act
    }

    /// The grip at the left of a label: a drag moves the line among the others, and a bar shows where it goes.
    fn grip(&self, ui: &Ui, (at, block): (usize, &Block), y: f32, blocks: &[Block], cx: &PlaceCx<'_>) -> Option<Act> {
        let look = Look::of(ui);
        let desk = self.canvas.desk();
        let words = Env::of(ui).words::<EditWords>();
        let height = size::line(HEIGHT);
        let room = Rect::from_min_size(pos2(desk.left() + gap::XS, y - height / 2.0), vec2(size::icon_button(), height));
        let room = beside(ui.ctx(), cx.slot, room);
        let response = ui.interact(room, cx.slot.with(("grip", block.text)), Sense::drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, words.move_line.as_str()));
        let strong = response.hovered() || response.dragged() || self.canvas.in_use() == Some(block.text);
        icon::paint(ui.painter(), room, Icon::Grip, size::icon(), if strong { look.icon } else { look.icon.gamma_multiply(0.35) });
        let (dragged, dropped, pointer) = (response.dragged(), response.drag_stopped(), response.interact_pointer_pos());
        let response = response.on_hover_cursor(if dragged { CursorIcon::Grabbing } else { CursorIcon::Grab });
        if !(dragged || dropped) {
            response.on_hover_text(words.move_line.as_str());
            return None;
        }
        let height = self.canvas.eye.to_canvas(pointer?).y;
        // It goes before the first line whose middle is under the pointer.
        let to = blocks.iter().position(|other| height < (other.top + other.bottom) / 2.0).unwrap_or(blocks.len());
        if dropped {
            let to = if to > at { to - 1 } else { to };
            let by = isize::try_from(to).ok()? - isize::try_from(at).ok()?;
            return Some(Act::Move(block.text, by)).filter(|_| by != 0);
        }
        let edge = blocks.get(to).map(|other| other.top).or_else(|| blocks.last().map(|last| last.bottom))?;
        ui.painter().hline(desk.x_range(), self.canvas.eye.to_screen((0.0, edge).into()).y, Stroke::new(2.0, look.hold));
        None
    }

    /// The lower edge of the line in use, which is dragged for its line spacing.
    fn lower_edge(&mut self, ui: &Ui, block: &Block, cx: &PlaceCx<'_>) -> Option<Act> {
        let (id, desk) = (block.text, self.canvas.desk());
        let y = self.canvas.eye.to_screen((0.0, block.bottom).into()).y;
        if self.canvas.in_use() != Some(id) || y < desk.top() || y > desk.bottom() {
            return None;
        }
        let words = Env::of(ui).words::<EditWords>();
        let look = Look::of(ui);
        let lead = f64::from(self.canvas.stack.get(id)?.lead);
        // How far the edge goes on the screen for the line spacing of the font once more.
        let lines = self.canvas.laid.lines.get(block.lines.clone())?;
        let whole = lines.iter().map(|line| line.bottom - line.top).sum::<f64>() * self.canvas.eye.zoom / lead.max(0.01);
        let rect = Rect::from_center_size(pos2(desk.center().x, y), vec2(3.0 * BAR.x, 2.0 * NEAR));
        self.canvas.labelled.push(rect);
        let key = cx.slot.with(("lower edge", id));
        let response = ui.interact(rect, key, Sense::drag()).on_hover_cursor(CursorIcon::ResizeVertical);
        told(&response, Role::Slider, words.line_spacing.as_str(), &format!("{}%", number((lead * 100.0).round())));
        let color = if response.hovered() || response.dragged() { look.hold } else { look.edge };
        ui.painter().rect_filled(Rect::from_center_size(rect.center(), BAR), BAR.y / 2.0, color);
        if response.drag_started() {
            ui.data_mut(|d| d.insert_temp(key, lead));
        }
        if !response.dragged() || whole <= 0.0 {
            return None;
        }
        let from = ui.data(|d| d.get_temp::<f64>(key))?;
        let new = ((from + f64::from(response.total_drag_delta()?.y) / whole) * 100.0 / LEAD_STEP).round() * LEAD_STEP;
        // A press alone leaves a line spacing between two steps as it is.
        let moved = response.total_drag_delta()?.y != 0.0;
        Some(Act::Number(id, Part::Lead, new)).filter(|_| moved && new.is_finite())
    }

    /// Add Line, under the last line.
    fn add_line(&mut self, ui: &mut Ui, last: Option<&Block>, cx: &PlaceCx<'_>) -> Option<Act> {
        let desk = self.canvas.desk();
        let y = self.canvas.eye.to_screen((0.0, last.map_or(0.0, |last| last.bottom)).into()).y;
        let rect = Rect::from_min_size(pos2(desk.left() + gap::XS, y + gap::S), vec2(size::icon_button(), size::control()));
        if rect.top() < desk.top() || rect.bottom() > desk.bottom() {
            return None;
        }
        let rect = beside(ui.ctx(), cx.slot, rect);
        self.canvas.labelled.push(rect);
        let words = Env::of(ui).words::<EditWords>();
        let pressed = kit::part(ui, rect, "add line", Layout::left_to_right(Align::Center), |ui| {
            kit::icon_button(ui, Icon::LineAdd, words.add_line.as_str(), "", None, true).clicked()
        });
        pressed.then_some(Act::Add)
    }

    fn act(&mut self, ui: &Ui, act: Act, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<EditWords>();
        match act {
            Act::Number(id, Part::Size, value) => {
                let Some(lead) = self.canvas.stack.get(id).map(|text| text.lead) else { return };
                self.canvas.measure(id, value as f32, lead, cx);
            }
            Act::Number(id, Part::Lead, value) => {
                let Some(size) = self.canvas.stack.get(id).map(|text| text.size) else { return };
                self.canvas.measure(id, size, value as f32 / 100.0, cx);
            }
            Act::Number(id, Part::Axis(scale), value) => {
                self.canvas.adopt(id, cx);
                let Some(mut location) = cx.view.weight().map(|weight| weight.location.clone()) else { return };
                let place = cx.view.doc.scales.get(scale).map(|scale| (scale.axis, scale.placed(value)));
                if let Some((axis, to)) = place
                    && let Some(slot) = location.get_mut(axis)
                    && *slot != to
                {
                    *slot = to;
                    cx.hold_at(&location);
                }
            }
            Act::Weight(id, weight) => {
                let Some(at) = cx.view.doc.weights.get(weight).map(At::of) else { return };
                self.canvas.adopt(id, cx);
                self.canvas.look(id, |text| {
                    text.at = at;
                    text.own.values_mut().for_each(|own| own.at = None);
                });
                cx.hold_weight(weight);
                self.canvas.tell(cx);
            }
            Act::Double(id) => {
                if self.canvas.double_text(id, cx).is_none() {
                    cx.say(words.full.as_str());
                }
            }
            Act::Delete(id) => self.canvas.remove_text(id, cx),
            Act::Move(id, by) => {
                self.canvas.adopt(id, cx);
                self.canvas.shift_text(id, by, cx);
            }
            Act::Choose(id) => self.canvas.choose_line(id, cx),
            Act::Add => {
                self.choose("text", cx);
                if !typing::start(&mut self.canvas, cx) {
                    cx.say(words.full.as_str());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn a_number_is_read_with_and_without_its_unit() {
        let all = [
            ("48", "pt", Some(48.0)),
            (" 48 pt", "pt", Some(48.0)),
            ("120%", "%", Some(120.0)),
            ("12,5", "", Some(12.5)),
            ("n", "pt", None),
            ("inf", "", None),
        ];
        for (text, unit, value) in all {
            assert_eq!(read(text, unit), value, "{text}");
        }
    }
}
