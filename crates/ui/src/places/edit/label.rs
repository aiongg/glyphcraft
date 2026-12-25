//! The label over each line of the canvas. Its parts are fields that change where they stand: size, weight, the place on
//! every other axis, line spacing. All of them are the line's own. At its left is the grip that moves the line, at its right what copies and deletes it. The
//! handle at the lower edge of the line in use is dragged for its line spacing, and under the last line stands Add Line.
//!
//! What one changes about a line brings it into use. A click on its label beside the fields selects the line as a whole; a drag there is
//! that of the canvas under it. Where the held letter reaches into the label, as with an accent, the pointer is on the letter.
//! While a part is open in a letter, its bar stands at the top of the canvas (`part/bar.rs`), and a control that it would cover does
//! not show.
//! Size and line spacing are undo steps, a whole drag one.

use std::rc::Rc;

use craft::ui::contract::{Entry, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::windows::WindowHost;
use egui::{Align, Align2, Color32, CursorIcon, Id, Layout, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_model::axes;

use super::drawing::touches;
use super::lay::Block;
use super::texts::{LEADS, SIZES, TextId};
use super::{EDGE, Edit, EditWords, Waits, typing};
use crate::app::appearance::in_window;
use crate::places::kit::panel::Number;
use crate::places::kit::text::{beside, lay_in};
use crate::places::kit::{self, Icon, icon, number};
use crate::places::shared::stand::Stand as Place;
use crate::places::shared::weights::APART;
use crate::places::shared::{axis_names, turned};
use crate::places::tokens::{Look, font, gap, part, size};
use crate::places::{Place as _, PlaceCx};

/// The sizes and line spacings to choose from.
const COMMON_SIZES: [f64; 10] = [12.0, 18.0, 24.0, 36.0, 48.0, 72.0, 96.0, 128.0, 200.0, 400.0];
const COMMON_LEADS: [f64; 6] = [100.0, 110.0, 120.0, 130.0, 150.0, 200.0];
/// The height of a field.
const HEIGHT: f32 = 24.0;
/// How far the ground of a label goes over and under its fields.
const AROUND: f32 = 3.0;
/// The widest name of a weight.
const WEIGHT: f32 = 130.0;
/// The room a number needs at least.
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
    /// The place on an axis, by the place of the axis in the font.
    Axis(usize),
}

/// What was done at a label.
enum Act {
    /// Brings a line into use.
    Use(TextId),
    /// A number as it shows, but on an axis the place in design units.
    Number(TextId, Part, f64),
    /// The place of a weight of the row where the line stands.
    Weight(TextId, Place),
    Double(TextId),
    Delete(TextId),
    /// Moves a line this many places down.
    Move(TextId, isize),
    /// Selects the line as a whole.
    Choose(TextId),
    Add,
}

/// Where a field stands and how it looks.
struct Stand {
    /// Its left end, at the middle of its height.
    at: Pos2,
    id: Id,
    color: Color32,
    /// The arrow of the choices shows.
    arrow: bool,
    /// How far to the right it may reach.
    end: f32,
    /// The pointer is there on the held letter, which has it before the field.
    ink: Option<Pos2>,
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

/// The weight: a list. `now` is `None` where the rows of the line have different ones; `called` goes before its name. Gives its right
/// end and what was picked, or `None` where it has no room.
fn weight_field(
    ui: &mut Ui,
    name: &str,
    (now, called): (Option<usize>, Option<&str>),
    names: &[String],
    stand: &Stand,
) -> Option<(f32, Option<usize>)> {
    let look = Look::of(ui);
    let words = called.or(now.and_then(|at| names.get(at)).map(String::as_str)).unwrap_or("–");
    let laid = lay_in(ui.painter(), words, font(part::TEXT), stand.color, size::line(WEIGHT));
    let height = size::line(HEIGHT);
    let rect = Rect::from_min_size(pos2(stand.at.x, stand.at.y - height / 2.0), vec2(part::INSET + laid.size().x + part::CHEVRON_ROOM, height));
    if rect.right() > stand.end {
        return None;
    }
    let passed = stand.ink.is_some_and(|at| rect.contains(at));
    let response = ui.interact(rect, stand.id, if passed { Sense::hover() } else { Sense::click() });
    let response = if passed { response } else { response.on_hover_cursor(CursorIcon::PointingHand) };
    told(&response, Role::ComboBox, name, words);
    if response.hovered() && !passed {
        ground(ui, rect, look);
    }
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + part::INSET, stand.at.y), laid.size()).min, laid, stand.color);
    if response.hovered() || stand.arrow {
        let arrow = Rect::from_min_max(pos2(rect.right() - part::CHEVRON_ROOM, rect.top()), rect.max);
        icon::paint(ui.painter(), arrow, Icon::Down, part::CHEVRON, stand.color);
    }
    let entries: Vec<Entry<usize>> = names.iter().enumerate().map(|(i, name)| Entry::new(i, name.clone())).collect();
    let menu = Menu::new(name.to_string()).opened_by(&response, Trigger::Click);
    let picked = in_window(ui, response.id.with("menu"), |ui| menu.pick(ui, &entries).picked);
    if !passed {
        response.on_hover_text(name);
    }
    Some((rect.right(), kit::picked(picked, ui)))
}

impl Edit {
    /// The labels of the lines that show, and Add Line.
    pub(super) fn labels(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let laid = Rc::clone(&self.canvas.laid);
        // What was typed in the label of a line is entered in the pass of the press that ended the typing, whatever that press
        // does at another line.
        let (mut typed, mut act) = (None, None);
        if !ui.input(|i| i.pointer.any_down()) {
            self.canvas.measured(cx);
        }
        self.find_ink(ui, cx);
        self.canvas.labelled.clear();
        self.canvas.heads.clear();
        for (at, block) in laid.blocks.iter().enumerate() {
            if let Some(y) = self.canvas.head_of(block) {
                act = self.label(ui, block, y, &mut typed, cx).or(act);
                act = self.grip(ui, (at, block), y, &laid.blocks, cx).or(act);
            }
            act = self.lower_edge(ui, block, cx).or(act);
        }
        act = self.add_line(ui, laid.blocks.last(), cx).or(act);
        if let Some(typed) = typed {
            self.act(ui, typed, cx);
            ui.ctx().request_repaint();
        }
        if let Some(act) = act {
            match act {
                Act::Use(id) if WindowHost::of(ui.ctx()).typing() => self.waits.push(Waits::Line(id)),
                act => self.act(ui, act, cx),
            }
            ui.ctx().request_repaint();
        }
    }

    /// Finds out whether the pointer is on the held letter where that reaches into a label, for a tool that draws. A press keeps to
    /// what it began on.
    fn find_ink(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let (at, goes_on) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.any_released() || (i.pointer.any_down() && !i.pointer.any_pressed())));
        if goes_on {
            return;
        }
        let draws = self.draws_letters() && !WindowHost::of(ui.ctx()).typing();
        let heads = &self.canvas.heads;
        let at = at.filter(|at| draws && heads.iter().any(|head| head.contains(*at)) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id()));
        let app = cx.old_window();
        self.canvas.on_ink = at.filter(|at| app.models.canvas.glyph.as_ref().is_some_and(|glyph| touches(glyph, app, *at)));
    }

    /// The fields of a line and its two buttons, with their middle at the height `y`. `typed` gets the number that a field
    /// was given.
    fn label(&mut self, ui: &mut Ui, block: &Block, y: f32, typed: &mut Option<Act>, cx: &mut PlaceCx<'_>) -> Option<Act> {
        let id = block.text;
        let look = Look::of(ui);
        let desk = self.canvas.desk();
        let height = size::line(HEIGHT);
        let row = Rect::from_x_y_ranges(desk.x_range(), y - height / 2.0..=y + height / 2.0);
        let words = Env::of(ui).words::<EditWords>();
        let mut act = None;
        // It takes no press, only a click: a drag that begins between the fields draws the selection box of the canvas.
        self.canvas.labelled.push(row);
        let response = ui.interact(row, cx.slot.with(("label row", id)), Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, words.line.as_str()));
        let used = self.canvas.in_use() == Some(id);
        // Where the line begins above the paper, its label has left its place to stay in sight and lies over the letters. In its
        // place it leaves in view what reaches into it, as an accent of its line or the foot of a letter over it.
        let moved = used && y > self.canvas.head_place(block) + 0.5;
        if !moved {
            self.canvas.heads.push(row);
        }
        let ink = self.canvas.on_ink.filter(|at| !moved && row.contains(*at));
        let on_ink = |rect: Rect| ink.is_some_and(|at| rect.contains(at));
        if moved {
            let ground = Rect::from_min_max(pos2(desk.left() + EDGE, row.top() - AROUND), pos2(desk.right(), row.bottom() + AROUND));
            ui.painter().rect_filled(ground, 0.0, look.pane);
        }
        let screen = |y: f64| self.canvas.eye.to_screen((0.0, y).into()).y;
        let (top, bottom) = (screen(self.canvas.top_of(block)), screen(block.bottom));
        let pointed = ui.input(|i| i.pointer.hover_pos()).is_some_and(|at| desk.contains(at) && at.y >= top && at.y < bottom);
        let color = if used { look.hold } else { look.quiet };
        let arrow = used || pointed;

        let text = self.canvas.texts().get(id)?;
        let shown = self.canvas.stand_in(id)?.clone();
        // The font where this line stands: the window may stand elsewhere on every axis.
        let view = cx.view_at(&shown);
        let doc = Rc::clone(&view.doc);
        // Rows at different weights have no one name.
        let along = |at: &Place| doc.along.and_then(|axis| at.values().get(axis)).copied();
        let one = text.places().all(|at| match (along(at), along(&shown)) {
            (Some(a), Some(b)) => (a - b).abs() < APART,
            _ => at.meets(&shown),
        });
        let weight = one.then_some(view.weight);
        // While a drawing between the weights is open in this line, its name says so.
        let holds = self.canvas.held_spot().is_some_and(|spot| spot.text == id);
        let between = if holds { self.drawn_at(cx) } else { None };
        let between = between.and_then(|at| {
            let (weight, name) = (cx.view.weight()?, cx.view.doc.names.get(cx.view.weight)?);
            let away = at.iter().zip(&weight.location).enumerate().filter(|(_, (a, b))| (*a - *b).abs() >= APART);
            let place: Vec<String> = away.map(|(axis, (v, _))| number(axes::mapping(&doc.font, axis).to_user(*v))).collect();
            Some(words.layer_at.fill(&[("weight", name.as_str()), ("place", place.join(" \u{00B7} ").as_str())]))
        });
        let (points, lead) = (f64::from(text.size), f64::from(text.lead) * 100.0);
        let mut numbers: Vec<(Part, f64, Number<'_>)> = Vec::with_capacity(doc.scales.len() + 2);
        let sizes = f64::from(*SIZES.start())..=f64::from(*SIZES.end());
        numbers.push((Part::Size, points, Number::new(words.size.as_str(), Some(points)).unit("pt").common(&COMMON_SIZES).range(sizes)));
        let stops: Vec<Vec<f64>> = doc.scales.iter().map(|scale| scale.stops.iter().map(|v| scale.shown(*v)).collect()).collect();
        let names: Vec<String> = doc.scales.iter().map(|scale| axis_names::called(ui, &scale.tag, &scale.name)).collect();
        // Of many axes those show that stand away from where the font starts from. The weight is an axis too.
        let many = doc.scales.len() + 1 > MOST_AXES;
        for ((scale, stops), name) in doc.scales.iter().zip(&stops).zip(&names).filter(|((scale, _), _)| !many || scale.away()) {
            let value = scale.shown(scale.at);
            numbers.push((Part::Axis(scale.axis), value, scale.field(name, ALONG).common(stops)));
        }
        let leads = f64::from(*LEADS.start()) * 100.0..=f64::from(*LEADS.end()) * 100.0;
        let spacing = Number::new(words.line_spacing.as_str(), Some(lead)).icon(Icon::LineSpacing).unit("%").decimals(0);
        numbers.push((Part::Lead, lead, spacing.common(&COMMON_LEADS).range(leads)));

        let slot = cx.slot.with(("label", id));
        // Panels that stand over the canvas cover its left.
        let first = Rect::from_min_size(row.min + vec2(gap::XS, 0.0), vec2(size::icon_button(), height));
        let mut x = beside(ui.ctx(), cx.slot, first).right() + gap::XS;
        let end = desk.right() - 2.0 * size::icon_button() - gap::M;
        // The bar over an open part leaves room for the fields before it, and for the buttons if it ends before them. A field in which
        // somebody types stays even without room (`full`), else what was typed would be lost.
        let bar = self.canvas.bar_place().filter(|bar| bar.intersects(row));
        let last = bar.map_or(f32::INFINITY, |bar| bar.left() - gap::S);
        let mut full = false;
        for (at, (part, now, number)) in numbers.into_iter().enumerate() {
            if x + TYPING > end {
                break;
            }
            let number = number.quiet(color).still();
            // The room of the chevron stays where it does not show, so that nothing moves under the pointer.
            let rect = Rect::from_min_size(pos2(x, y - height / 2.0), vec2(number.width(ui), height));
            full |= rect.right() > last;
            let number = if arrow { number } else { number.common(&[]) };
            let number = number.passed_over(on_ink(rect));
            let show = |ui: &mut Ui| (!full || number.types(ui)).then(|| number.show_text(ui, rect));
            let shown = kit::part(ui, rect, ("line number", id, part), Layout::left_to_right(Align::Center), show);
            let Some((turn, other)) = shown else { continue };
            if let Some(value) = turn.and_then(|turn| turned::value(ui, slot.with(part), now, turn)) {
                let scale = doc.scales.iter().find(|scale| part == Part::Axis(scale.axis));
                *typed = Some(Act::Number(id, part, scale.map_or(value, |scale| scale.placed(value))));
            }
            if other.is_some() {
                cx.say(words.no_number.as_str());
            }
            x = rect.right() + gap::S;
            if at == 0 && doc.weights.len() > 1 && x + TYPING <= end && !full {
                let stand = Stand { at: pos2(x, y), id: slot.with("weight"), color, arrow, end: last, ink };
                let field = weight_field(ui, words.weight.as_str(), (weight, between.as_deref()), &doc.names, &stand);
                let Some((right, new)) = field else {
                    full = true;
                    continue;
                };
                act = new.and_then(|weight| doc.weights.get(weight)).map(|weight| Act::Weight(id, Place::of(weight))).or(act);
                x = right + gap::S;
            }
        }
        // A press on a field brings its line into use, so that a list opened there stays while the pointer is on another line.
        let fields = Rect::from_min_max(pos2(first.right(), row.top()), pos2(x, row.bottom()));
        // The bar over an open part stands between the fields and the buttons: a press there is the bar's. One on the held letter,
        // where that reaches into the label, is the letter's.
        let free_of_bar = |at: Pos2| bar.is_none_or(|bar| !bar.contains(at));
        let on_label = |at: Pos2| ink.is_none() && ui.ctx().layer_id_at(at) == Some(ui.layer_id()) && free_of_bar(at);
        let on_field = |at: &Pos2| fields.contains(*at) && on_label(*at);
        if !used && ui.input(|i| i.pointer.press_origin().filter(|_| i.pointer.primary_pressed())).as_ref().is_some_and(on_field) {
            act = act.or(Some(Act::Use(id)));
        }
        let clicked = ui.input(|i| {
            let from = i.pointer.press_origin().filter(|_| i.pointer.primary_clicked() && i.modifiers.is_none());
            from.or_else(|| i.pointer.interact_pos().filter(|_| i.pointer.primary_clicked() && i.modifiers.is_none()))
        });
        let free = Rect::from_min_max(pos2(x, row.top()), pos2(end, row.bottom()));
        if clicked.is_some_and(|at| free.contains(at) && on_label(at)) {
            act = act.or(Some(Act::Choose(id)));
        }
        let buttons = Rect::from_min_max(pos2(end, row.top()), pos2(desk.right() - gap::S, row.bottom()));
        if arrow && !self.canvas.is_under_bar(buttons) {
            let free = !on_ink(buttons);
            kit::part(ui, buttons, ("line buttons", id), Layout::left_to_right(Align::Center), |ui| {
                if kit::icon_button(ui, Icon::Copy, words.duplicate_line.as_str(), "", None, free).clicked() {
                    act = Some(Act::Double(id));
                }
                if kit::icon_button(ui, Icon::Trash, words.delete_line.as_str(), "", None, free).clicked() {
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
        let key = cx.slot.with(("grip", block.text));
        // A drag that goes on under the bar ends where the button is let go, and moves the line then.
        let in_hand = ui.ctx().is_being_dragged(key) || ui.ctx().drag_stopped_id() == Some(key);
        if self.canvas.is_under_bar(room) && !in_hand {
            return None;
        }
        let response = ui.interact(room, key, Sense::drag());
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
            return (by != 0).then_some(Act::Move(block.text, by));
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
        let lead = f64::from(self.canvas.texts().get(id)?.lead);
        // How far the edge goes on the screen for the line spacing of the font once more.
        let lines = self.canvas.laid.lines.get(block.lines.clone())?;
        let whole = lines.iter().map(|line| line.bottom - line.top).sum::<f64>() * self.canvas.eye.zoom / lead.max(0.01);
        let rect = Rect::from_center_size(pos2(desk.center().x, y), vec2(BAR.x, 2.0 * NEAR));
        let key = cx.slot.with(("lower edge", id));
        // A drag that goes on under the bar ends where the button is let go.
        if self.canvas.is_under_bar(rect) && !ui.ctx().is_being_dragged(key) {
            return None;
        }
        self.canvas.labelled.push(rect);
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
        (moved && new.is_finite()).then_some(Act::Number(id, Part::Lead, new))
    }

    /// Add Line, under the last line.
    fn add_line(&mut self, ui: &mut Ui, last: Option<&Block>, cx: &PlaceCx<'_>) -> Option<Act> {
        let desk = self.canvas.desk();
        let y = self.canvas.eye.to_screen((0.0, last.map_or(0.0, |last| last.bottom)).into()).y;
        let rect = Rect::from_min_size(pos2(desk.left() + gap::XS, y + gap::S), vec2(size::icon_button(), size::control()));
        if rect.top() < desk.top() || rect.bottom() > desk.bottom() {
            return None;
        }
        let top = self.canvas.uncovered(rect.top(), rect.height() + gap::XS);
        let rect = beside(ui.ctx(), cx.slot, rect.translate(vec2(0.0, top - rect.top())));
        if self.canvas.is_under_bar(rect) {
            return None;
        }
        self.canvas.labelled.push(rect);
        let words = Env::of(ui).words::<EditWords>();
        let pressed = kit::part(ui, rect, "add line", Layout::left_to_right(Align::Center), |ui| {
            kit::icon_button(ui, Icon::LineAdd, words.add_line.as_str(), "", None, true).clicked()
        });
        pressed.then_some(Act::Add)
    }

    /// Begins a new line of text under the others; `false` when there is no room for one.
    pub(super) fn start_line(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        self.choose("text", cx);
        typing::start(&mut self.canvas, cx)
    }

    fn act(&mut self, ui: &Ui, act: Act, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<EditWords>();
        match act {
            Act::Use(id) => {
                self.canvas.adopt(id, cx);
            }
            Act::Number(id, Part::Size, value) => {
                let Some(lead) = self.canvas.texts().get(id).map(|text| text.lead) else { return };
                self.canvas.measure(id, value as f32, lead, cx);
            }
            Act::Number(id, Part::Lead, value) => {
                let Some(size) = self.canvas.texts().get(id).map(|text| text.size) else { return };
                self.canvas.measure(id, size, value as f32 / 100.0, cx);
            }
            Act::Number(id, Part::Axis(axis), to) => {
                if let Some(to) = self.canvas.stand_in(id).map(|at| at.with(axis, to)) {
                    self.canvas.lead_line(id, to, false, cx);
                }
            }
            Act::Weight(id, to) => self.canvas.lead_line(id, to, false, cx),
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
                if !self.start_line(cx) {
                    cx.say(words.full.as_str());
                }
            }
        }
    }
}
