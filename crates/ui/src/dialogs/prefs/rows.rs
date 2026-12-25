//! How a row of the window stands: the label, the control under one line with all others, and the slot for Reset.

use egui::{Align2, CursorIcon, Pos2, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_engine::settings::MAX_NAME_CHARS;
use serde_json::{Value, json};

use super::Asked;
use super::table::{Item, Kind, State, same};
use super::words::PrefsWords;
use crate::app::Msg;
use crate::places::kit::panel::{self, Choice, List, Number, Segment, Slider, Text, Turn};
use crate::places::kit::{self, Icon, Way};
use crate::places::tokens::{Look, bold, font, part};

/// The width of the label and the most of the control; the slot for Reset follows.
pub const LABEL: f32 = 184.0;
pub const CONTROL: f32 = 300.0;
pub const SLOT: f32 = 24.0;
/// The height of a row and of a heading.
pub const ROW: f32 = 32.0;

/// Where the parts of a row stand.
#[derive(Clone, Copy, Debug)]
pub struct Cells {
    pub row: Rect,
    pub label: Rect,
    pub control: Rect,
    pub slot: Rect,
}

/// Brings into view the control that got the keyboard, when it is one of the scroll area around `ui`: the toolkit leaves
/// it where it is, out of sight. Call it after the last control of the area.
pub fn follow_focus(ui: &Ui) {
    let Some(id) = ui.memory(egui::Memory::focused) else { return };
    let memo = ui.scope_id().with("prefs.followed");
    if ui.data(|d| d.get_temp::<egui::Id>(memo)) == Some(id) {
        return;
    }
    let Some(control) = ui.ctx().read_response(id) else { return };
    ui.data_mut(|d| d.insert_temp(memo, id));
    // What is pressed is under the pointer, and would slide away from it.
    if ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
        return;
    }
    let (seen, at) = (ui.clip_rect(), control.rect);
    // Drawn in this area: among its contents, and cut at its edge where it does not show.
    let cut_here = !control.interact_rect.is_positive() || seen.expand(1.0).contains_rect(control.interact_rect);
    if control.layer_id == ui.layer_id() && cut_here && ui.min_rect().expand(part::XS).contains_rect(at) && !seen.contains_rect(at) {
        ui.scroll_to_rect_animation(at.expand(part::XS), None, egui::style::ScrollAnimation::none());
    }
}

/// The next row, `high` points high.
pub fn cells(ui: &mut Ui, high: f32) -> Cells {
    let row = ui.allocate_space(vec2(ui.available_width(), high)).1;
    let way = Way::of(row);
    let label_wide = LABEL.min(row.width() * 0.4);
    let control_left = row.left() + label_wide + part::L;
    let control_wide = (row.right() - SLOT - part::S - control_left).clamp(0.0, CONTROL);
    let line = Rect::from_min_size(row.min, vec2(row.width(), ROW.min(high)));
    let field = |left: f32, wide: f32| Rect::from_center_size(pos2(left + wide / 2.0, line.center().y), vec2(wide, part::field()));
    Cells {
        row,
        label: way.rect(Rect::from_min_size(row.min, vec2(label_wide, line.height()))),
        control: way.rect(field(control_left, control_wide)),
        slot: way.rect(Rect::from_center_size(pos2(control_left + control_wide + part::S + SLOT / 2.0, line.center().y), vec2(SLOT, SLOT))),
    }
}

/// The label of a row, with the "i" that explains it.
pub fn label(ui: &mut Ui, at: Rect, words: &str, help: Option<&str>) {
    let look = Look::of(ui);
    let way = Way::of(at);
    let icon = if help.is_some() { 18.0 } else { 0.0 };
    let painter = ui.painter();
    let laid = kit::lay(painter, words, font(part::TEXT), look.quiet);
    let wide = laid.size().x.min((at.width() - icon).max(0.0));
    let start = if way.turns() { at.right() - wide } else { at.left() };
    kit::lay_line(ui, pos2(start, at.center().y), words, font(part::TEXT), look.quiet, wide);
    if let Some(help) = help {
        let x = if way.turns() { start - 10.0 } else { start + wide + 10.0 };
        info(ui, pos2(x, at.center().y), words, help);
    }
}

/// The "i" at `at` that explains the row called `words`.
fn info(ui: &mut Ui, at: Pos2, words: &str, help: &str) {
    let at = Rect::from_center_size(at, vec2(16.0, 16.0));
    let response = ui.interact(at, ui.scope_id().with(("prefs.info", kit::key(ui, words))), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, help));
    kit::icon::paint(ui.painter(), at, Icon::Info, 16.0, Look::of(ui).quiet);
    response.on_hover_text(help);
}

/// The next row, with a label that takes as many lines as it needs. The control stands beside the first one.
pub fn labeled(ui: &mut Ui, words: &str, help: Option<&str>) -> Cells {
    let look = Look::of(ui);
    let icon = if help.is_some() { 18.0 } else { 0.0 };
    let room = (LABEL.min(ui.available_width() * 0.4) - icon).max(1.0);
    let laid = kit::lay_lines(ui.painter(), words, font(part::TEXT), look.quiet, room);
    let size = laid.size();
    let line = size.y / laid.rows.len().max(1) as f32;
    let cells = cells(ui, ROW + (size.y - line).max(0.0));
    let way = Way::of(cells.row);
    let at = way.rect(Rect::from_min_size(pos2(cells.row.left(), cells.row.top() + (ROW - line) / 2.0), size));
    ui.painter().galley(at.min, laid, look.quiet);
    if let Some(help) = help {
        let middle = pos2(cells.row.left() + size.x + 10.0, cells.row.top() + ROW / 2.0);
        info(ui, way.pos(middle), words, help);
    }
    cells
}

/// The room of the button behind a path.
const PATH_BUTTON: f32 = 28.0;

/// Where in `at` the field of [`path`] stands.
pub fn path_field(at: Rect) -> Rect {
    let way = Way::of(at);
    let logical = way.rect(at);
    let right = (logical.right() - PATH_BUTTON - part::XS).max(logical.left());
    way.rect(Rect::from_min_max(logical.min, pos2(right, logical.bottom())))
}

/// A path to type, with the button `choose` behind it. Gives the path that was entered, and whether the button was pressed.
pub fn path(ui: &mut Ui, at: Rect, id: egui::Id, name: &str, text: &str, placeholder: &str, choose: &str) -> (Option<String>, bool) {
    let way = Way::of(at);
    let logical = way.rect(at);
    let sign = Rect::from_min_size(pos2(logical.right() - PATH_BUTTON, logical.top()), vec2(PATH_BUTTON, logical.height()));
    let entered = panel::salted(ui, id, |ui| Text::new(name, Some(text)).placeholder(placeholder).show(ui, path_field(at)));
    let pressed = panel::salted(ui, (id, "choose"), |ui| panel::IconButton::new(Icon::Folder, choose).show(ui, way.rect(sign)));
    (entered, pressed.clicked())
}

/// A line that says something about the row above, under its control.
pub fn note(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let wide = ui.available_width();
    let left = LABEL.min(wide * 0.4) + part::L;
    let room = (wide - left).max(1.0);
    let laid = kit::lay_lines(ui.painter(), words, font(part::TEXT), look.quiet, room);
    let row = ui.allocate_space(vec2(wide, laid.size().y + part::S)).1;
    let at = Way::of(row).rect(Rect::from_min_size(pos2(row.left() + left, row.top()), laid.size()));
    ui.painter().galley(at.min, laid, look.quiet);
}

/// The heading of a group, with a line above it: the line stands 28 points under the middle of the row before, and the
/// words 16 under the line.
pub fn heading(ui: &mut Ui, words: &str) {
    // The first one stands right under the title of the section, so close to it.
    let line = if ui.min_rect().height() < 1.0 { 2.0 } else { 12.0 };
    headed(ui, words, Some(line), line + 16.0);
}

/// The heading of what a search found in a section; the first one has the line under the window's title above it.
pub fn found_heading(ui: &mut Ui, words: &str) {
    if ui.min_rect().height() < 1.0 {
        headed(ui, words, None, ROW / 2.0);
    } else {
        heading(ui, words);
    }
}

/// `words` with their middle `middle` points down, and a line `line` points down.
fn headed(ui: &mut Ui, words: &str, line: Option<f32>, middle: f32) {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), middle + ROW / 2.0)).1;
    if let Some(line) = line {
        ui.painter().hline(rect.x_range(), rect.top() + line + 0.5, Stroke::new(1.0, look.line));
    }
    let way = Way::of(rect);
    let at = way.pos(pos2(rect.left(), rect.top() + middle));
    let shown = kit::say(ui, at, way.anchor(Align2::LEFT_CENTER), words, bold(part::TEXT), look.text);
    let response = ui.interact(shown, ui.scope_id().with(("prefs.heading", kit::key(ui, words))), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, words));
}

/// The button that gives a row its default, where the value differs from it.
pub fn reset_button(ui: &mut Ui, at: Rect, name: &str) -> bool {
    let id = kit::key(ui, name);
    panel::salted(ui, ("prefs.reset", id), |ui| panel::IconButton::new(Icon::Reset, name).show(ui, at)).clicked()
}

/// A switch at the start of `at`.
pub fn switch(ui: &mut Ui, at: Rect, id: egui::Id, name: &str, on: bool) -> bool {
    let look = Look::of(ui);
    let way = Way::of(at);
    let [wide, high] = part::SWITCH;
    let left = if way.turns() { at.right() - wide } else { at.left() };
    let track = Rect::from_min_size(pos2(left, at.center().y - high / 2.0), vec2(wide, high));
    let response = ui.interact(track, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), on, name));
    ui.painter().rect_filled(track, high / 2.0, if on { look.hold } else { look.track });
    if response.has_focus() {
        ui.painter().rect_stroke(track.expand(2.0), high / 2.0, Stroke::new(1.0, look.hold), egui::StrokeKind::Outside);
    }
    let knob = if on != way.turns() { track.right() - high / 2.0 } else { track.left() + high / 2.0 };
    ui.painter().circle_filled(pos2(knob, track.center().y), part::KNOB, if on { look.on_hold } else { crate::places::tokens::AS_IT_IS });
    response.clicked()
}

/// A drag of the number of a row, from the press until the button comes up.
#[derive(Clone, Debug)]
pub struct Drag {
    item: Item,
    /// What puts back the settings the row writes as they were stored before the drag.
    before: Vec<Msg>,
    /// Escape gave it up: what the control still says until the button comes up counts for nothing.
    over: bool,
    /// The value it wrote last: what the window shows may be a pass behind.
    wrote: Option<f64>,
}

/// Whether a drag goes on that Escape gives up.
pub fn drags(drag: Option<&Drag>) -> bool {
    drag.is_some_and(|drag| !drag.over)
}

/// Gives up the drag that goes on, if one does: the settings are as they were stored before it.
pub fn give_up(drag: &mut Option<Drag>, sent: &mut Vec<Msg>) {
    if let Some(drag) = drag.as_mut().filter(|drag| !drag.over) {
        drag.over = true;
        sent.append(&mut drag.before);
    }
}

/// The value to write to the row `item`, which shows `now`, after `turn`; `None` where there is nothing to write.
pub(super) fn follow(turn: Turn<f64>, item: Item, now: Option<f64>, state: &State, drag: &mut Option<Drag>, sent: &mut Vec<Msg>) -> Option<f64> {
    let begun = || Drag { item, before: item.keep(state), over: false, wrote: None };
    match turn {
        Turn::Begin => *drag = Some(begun()),
        Turn::To(v) => {
            if drag.as_ref().is_none_or(|drag| drag.item != item) {
                *drag = Some(begun());
            }
            if let Some(drag) = drag.as_mut().filter(|drag| !drag.over)
                && Some(v) != drag.wrote.or(now)
            {
                drag.wrote = Some(v);
                return Some(v);
            }
        }
        Turn::Done(v) => {
            let own = drag.take().filter(|drag| drag.item == item);
            let (over, wrote) = own.map_or((false, None), |drag| (drag.over, drag.wrote));
            return Some(v).filter(|v| !over && Some(*v) != wrote.or(now));
        }
        Turn::Put(v) => return Some(v).filter(|v| Some(*v) != now),
        Turn::Back => give_up(drag, sent),
    }
    None
}

/// The number of decimals `value` has: it shows as it is stored.
fn decimals(value: Option<f64>) -> usize {
    let value = value.unwrap_or_default();
    let whole = |places: &i32| {
        let scaled = value * 10_f64.powi(*places);
        (scaled - scaled.round()).abs() < 1e-9
    };
    (0..4).find(whole).and_then(|places| usize::try_from(places).ok()).unwrap_or(4)
}

/// One row of the table: its label, its control and Reset. Gives the commands for what the hand did.
pub fn row(ui: &mut Ui, item: Item, state: &State, w: &PrefsWords, drag: &mut Option<Drag>, sent: &mut Vec<Msg>, asked: &mut Vec<Asked>) {
    if !item.shows(state) {
        return;
    }
    let cells = cells(ui, ROW);
    let name = item.title(w);
    label(ui, cells.label, name, item.help(w));
    let value = item.value(state);
    let mut picked: Option<Value> = None;
    let id = ui.scope_id().with(("prefs.row", item));
    match item.kind() {
        Kind::Switch => {
            let on = value.as_bool() == Some(true);
            if switch(ui, cells.control, id, name, on) {
                picked = Some(json!(!on));
            }
        }
        Kind::Segments => {
            let choices = item.choices(state, w);
            let now = choices.iter().position(|(v, _)| same(v, &value));
            let segments: Vec<Segment<'_, usize>> = choices.iter().enumerate().map(|(nth, (_, words))| Segment::words(nth, words)).collect();
            let chosen = panel::salted(ui, id, |ui| panel::segments(ui, cells.control, now, &segments));
            picked = chosen.filter(|nth| Some(*nth) != now).and_then(|nth| choices.get(nth)).map(|(v, _)| v.clone());
        }
        Kind::List => {
            let choices = item.choices(state, w);
            let now = choices.iter().position(|(v, _)| same(v, &value));
            let entries: Vec<Choice<usize>> = choices.iter().enumerate().map(|(nth, (_, words))| Choice::new(nth, words.clone())).collect();
            let chosen = panel::salted(ui, id, |ui| List::new(name, now.as_ref(), &entries).show(ui, cells.control));
            picked = chosen.filter(|nth| Some(*nth) != now).and_then(|nth| choices.get(nth)).map(|(v, _)| v.clone());
        }
        Kind::Number => {
            let now = value.as_f64();
            let (range, unit) = match item {
                Item::SlowDrag => (1.0..=100.0, if now == Some(1.0) { w.off.as_str() } else { w.times.as_str() }),
                _ => (-100.0..=100.0, w.percent_em.as_str()),
            };
            let common: &[f64] = if item == Item::SlowDrag { &[2.0, 4.0, 6.0, 10.0] } else { &[] };
            let at = Rect::from_min_size(cells.control.min, vec2(cells.control.width().min(160.0), cells.control.height()));
            let field = Number::new(name, now).range(range).unit(unit).common(common).decimals(decimals(now));
            let turn = panel::salted(ui, id, |ui| field.show(ui, at));
            picked = turn.and_then(|turn| follow(turn, item, now, state, drag, sent)).map(number);
        }
        Kind::Slider => {
            let now = value.as_f64();
            let field = Number::new(name, now).range(0.0..=100.0).unit(w.percent.as_str()).decimals(decimals(now));
            let turn = panel::salted(ui, id, |ui| Slider::new(field).show_in(ui, cells.control));
            picked = turn.and_then(|turn| follow(turn, item, now, state, drag, sent)).map(number);
        }
        Kind::Path => {
            let text = value.as_str().unwrap_or_default();
            let (entered, open) = path(ui, cells.control, id, name, text, w.no_program.as_str(), w.choose_program.as_str());
            picked = entered.map(|text| json!(text));
            if open {
                asked.push(Asked::ChooseProgram);
            }
        }
        Kind::Text => {
            let text = value.as_str().unwrap_or_default();
            let way = Way::of(cells.control);
            let mut field = way.rect(cells.control);
            if let Item::LabelName(nth) = item
                && let Some(color) = Look::of(ui).labels().get(nth).copied()
            {
                let at = pos2(field.left() + part::LABEL_DOT, field.center().y);
                ui.painter().circle_filled(way.pos(at), part::LABEL_DOT, color);
                field.min.x += 2.0 * part::LABEL_DOT + part::M;
            }
            let field = way.rect(field);
            let entered = panel::salted(ui, id, |ui| Text::new(name, Some(text)).placeholder(name).limit(MAX_NAME_CHARS).show(ui, field));
            // Nothing, or the name the label has anyway: it goes on following the language.
            picked = entered.map(|text| text.split_whitespace().collect::<Vec<_>>().join(" ")).map(|text| match text.as_str() {
                "" => Value::Null,
                own if own == name => Value::Null,
                own => json!(own),
            });
        }
        Kind::Own => {}
    }
    if let Some(value) = picked {
        sent.extend(item.write(&value, state));
    }
    if item.differs(state) && reset_button(ui, cells.slot, &format!("{}: {}", w.reset.as_str(), name)) {
        sent.extend(item.reset(state));
    }
}

fn number(v: f64) -> Value {
    let whole = v.round();
    #[allow(clippy::cast_possible_truncation)]
    if (v - whole).abs() < 1e-9 && whole.abs() < 1e15 { json!(whole as i64) } else { json!(v) }
}
