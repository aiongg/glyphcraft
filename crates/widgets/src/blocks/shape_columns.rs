//! The shapes of a letter in a column for each master and a row for each place in their order. A picture is dragged up or down
//! in its own column; the numbers at the left and the names at the top stay while the rest scrolls. With the keys: the arrows
//! choose a picture, and with ⌥ they move it. The columns go from the left in every language, as the masters on their map.

use egui::{
    Align, Align2, CursorIcon, FontId, Key, Rect, Role, ScrollArea, Sense, Shadow, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use glyphcraft_kit::controls::{fresh, words_in};
use glyphcraft_kit::letters::{BezPath, fill, flatten};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Look, own, size, way};
use kurbo::{Affine, PathEl};

use super::stop;

const CELL: [f32; 2] = [96.0, 72.0];
const BETWEEN: f32 = 6.0;
const NUMBERS: f32 = 22.0;
const HEAD: f32 = 24.0;
/// The room of the drawing around it in its cell.
const AROUND: f32 = 8.0;
/// A letter with more shapes shows each of them alone, without the others behind it.
const TOGETHER: usize = 24;

pub struct ShapeColumn<'a> {
    /// The name of the master or layer.
    pub title: &'a str,
    /// The drawing of each shape, in font units, and the words for it, which show as they are.
    pub shapes: &'a [(BezPath, String)],
    /// `[left, bottom, right, top]` of all of them.
    pub bounds: [f64; 4],
    /// Which shape stands in each row.
    pub order: &'a [usize],
    /// The rows in which another shape stands than in the other columns.
    pub odd: &'a [bool],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapesSaid {
    Chose(usize, usize),
    /// In this column the shape in the first row goes to the second one.
    Moved(usize, usize, usize),
}

pub struct ShapeColumns<'a> {
    pub columns: &'a [ShapeColumn<'a>],
    /// The column and row in hand.
    pub chosen: Option<(usize, usize)>,
    /// A column to scroll to.
    pub reveal: Option<usize>,
}

impl ShapeColumns<'_> {
    /// How wide `columns` are with the numbers at their left.
    pub fn width(columns: usize) -> f32 {
        NUMBERS + columns as f32 * (CELL[0] + BETWEEN) - BETWEEN
    }

    /// At most `height` high.
    pub fn show(self, ui: &mut Ui, height: f32) -> Option<ShapesSaid> {
        // Nothing to draw yet: a size from no columns would be negative.
        if self.columns.iter().all(|column| column.order.is_empty()) {
            return None;
        }
        let look = Look::of(ui);
        let [wide, high] = CELL;
        let step = vec2(wide + BETWEEN, high + BETWEEN);
        let rows = self.columns.iter().map(|column| column.order.len()).max().unwrap_or(0);
        let all = vec2(self.columns.len() as f32 * step.x - BETWEEN, rows as f32 * step.y - BETWEEN);
        let room = ui.available_width() - NUMBERS;
        // The bar for the columns that don't fit needs room of its own.
        let bar = if all.x > room { ui.spacing().scroll.bar_width + BETWEEN } else { 0.0 };
        let cells = (all.y + bar).min((height - size::row(HEAD)).max(high + bar));
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(HEAD) + cells), Sense::hover());
        let keys = stop(ui, ui.scope_id().with("shape columns"), whole);
        let mut said = keys.has.then(|| self.keys(ui)).flatten();
        let place = Rect::from_min_max(whole.min + vec2(NUMBERS, size::row(HEAD)), whole.max);
        // The layout of the window is turned back where it turns.
        let mut inner = ui.new_child(UiBuilder::new().max_rect(place).layout(way::layout(*ui.layout())).id_salt("shapes"));
        let mut area = ScrollArea::both().id_salt("shapes").auto_shrink(false).min_scrolled_height(0.0);
        area = area.max_height(cells);
        let mut origin = place.min;
        let out = area.show(&mut inner, |ui| {
            let (all, _) = ui.allocate_exact_size(all, Sense::hover());
            // Where the first cell lies, scrolled or not: the names and numbers follow it.
            origin = all.min;
            let cell = |column: usize, row: usize| Rect::from_min_size(all.min + vec2(step.x * column as f32, step.y * row as f32), vec2(wide, high));
            if let Some((column, row)) = self.chosen.filter(|_| said.is_some()) {
                ui.scroll_to_rect(cell(column, row), None);
            }
            if let Some(column) = self.reveal {
                ui.scroll_to_rect(cell(column, 0), Some(Align::Center));
            }
            for (at, column) in self.columns.iter().enumerate() {
                if !ui.is_rect_visible(Rect::from_x_y_ranges(cell(at, 0).x_range(), ui.clip_rect().y_range())) {
                    continue;
                }
                // The shape that is dragged, its row, and the row it would go to.
                let mut dragged: Option<(usize, usize, usize, f32)> = None;
                for (row, shape) in column.order.iter().enumerate() {
                    let response = ui.interact(cell(at, row), ui.scope_id().with((at, *shape)), Sense::click_and_drag());
                    let words = column.shapes.get(*shape).map_or("", |shape| shape.1.as_str());
                    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{} {}: {words}", column.title, row + 1)));
                    let response = response.on_hover_cursor(CursorIcon::Grab).on_hover_text(words);
                    if (response.clicked() || response.drag_started()) && fresh(ui) {
                        keys.take(ui, false);
                        said = Some(ShapesSaid::Chose(at, row));
                    }
                    if (response.dragged() || response.drag_stopped())
                        && let Some(pointer) = response.interact_pointer_pos().or_else(|| ui.input(|input| input.pointer.latest_pos()))
                    {
                        let to = (((pointer.y - all.top()) / step.y).floor().max(0.0) as usize).min(column.order.len().saturating_sub(1));
                        let top = (pointer.y - high / 2.0).clamp(all.top(), cell(at, column.order.len().saturating_sub(1)).top());
                        if response.drag_stopped() {
                            if to != row && fresh(ui) {
                                said = Some(ShapesSaid::Moved(at, row, to));
                            }
                        } else {
                            dragged = Some((*shape, row, to, top));
                        }
                    }
                }
                if dragged.is_some() && row_drag_given_up(ui) {
                    dragged = None;
                }
                for (row, shape) in column.order.iter().enumerate() {
                    // The others make room for the dragged one.
                    let drawn_at = match dragged {
                        Some((held, ..)) if held == *shape => continue,
                        Some((_, from, to, _)) if from < row && row <= to => row - 1,
                        Some((_, from, to, _)) if to <= row && row < from => row + 1,
                        _ => row,
                    };
                    let rect = cell(at, drawn_at);
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let odd = column.odd.get(row).copied().unwrap_or(false);
                    let chosen = keys.has && self.chosen == Some((at, row));
                    let edge = if chosen { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, if odd { look.warn } else { look.edge }) };
                    ui.painter().rect(rect, size::RADIUS, look.paper, edge, StrokeKind::Inside);
                    picture(ui, rect, column, *shape);
                }
                if let Some((shape, row, _, top)) = dragged {
                    let rect = Rect::from_min_size(pos2(cell(at, 0).left(), top), vec2(wide, high));
                    let shadow = Shadow { offset: [0, 4], blur: 12, spread: 0, color: egui::Color32::from_black_alpha(60) };
                    ui.painter().add(shadow.as_shape(rect, size::RADIUS));
                    let odd = column.odd.get(row).copied().unwrap_or(false);
                    let edge = Stroke::new(1.0, if odd { look.warn } else { look.hold });
                    ui.painter().rect(rect, size::RADIUS, look.paper, edge, StrokeKind::Inside);
                    picture(ui, rect, column, shape);
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                }
            }
        });
        let offset = place.min - origin;
        let small = FontId::proportional(size::SMALL);
        let heads = ui
            .painter()
            .with_clip_rect(ui.clip_rect().intersect(Rect::from_min_max(pos2(place.left(), whole.top()), pos2(whole.right(), place.top()))));
        for (at, column) in self.columns.iter().enumerate() {
            let left = place.left() + at as f32 * step.x - offset.x;
            let head = Rect::from_min_size(pos2(left, whole.top()), vec2(wide, size::row(HEAD) - BETWEEN));
            let ink = if column.odd.contains(&true) { look.warn } else { look.quiet };
            let room = heads.layout_no_wrap(column.title.to_owned(), small.clone(), ink);
            let at_left = head.center().x - room.size().x.min(wide) / 2.0;
            heads.with_clip_rect(heads.clip_rect().intersect(head)).galley(pos2(at_left, head.center().y - room.size().y / 2.0), room, ink);
        }
        let numbers = ui.painter().with_clip_rect(
            ui.clip_rect().intersect(Rect::from_min_max(pos2(whole.left(), place.top()), pos2(place.left(), out.inner_rect.bottom()))),
        );
        for row in 0..rows {
            let top = place.top() + row as f32 * step.y - offset.y;
            let number = Rect::from_min_size(pos2(whole.left(), top), vec2(NUMBERS - BETWEEN, high));
            if numbers.clip_rect().intersects(number) {
                let (room, number) = (number.intersect(numbers.clip_rect()), own((row + 1).to_string()));
                way::as_it_is(|| words_in(ui, room, number, small.clone(), look.quiet, Align2::LEFT_CENTER));
            }
        }
        said
    }

    fn keys(&self, ui: &Ui) -> Option<ShapesSaid> {
        if !fresh(ui) {
            return None;
        }
        let (across, down, moving) = ui.input(|input| {
            let pressed = |key: Key| input.num_presses(key) as isize;
            let across = pressed(Key::ArrowRight) - pressed(Key::ArrowLeft);
            (across, pressed(Key::ArrowDown) - pressed(Key::ArrowUp), input.modifiers.alt)
        });
        if across == 0 && down == 0 {
            return None;
        }
        let Some((column, row)) = self.chosen else { return Some(ShapesSaid::Chose(0, 0)) };
        let long = |column: usize| self.columns.get(column).map_or(0, |column| column.order.len());
        let to = |from: usize, by: isize, count: usize| from.saturating_add_signed(by).min(count.saturating_sub(1));
        if moving {
            let next = to(row, down, long(column));
            return (next != row).then_some(ShapesSaid::Moved(column, row, next));
        }
        let column = to(column, across, self.columns.len());
        Some(ShapesSaid::Chose(column, to(row, down, long(column))))
    }
}

/// The shape `which` in black, the others pale behind it.
fn picture(ui: &Ui, cell: Rect, column: &ShapeColumn<'_>, which: usize) {
    let look = Look::of(ui);
    let [left, bottom, right, top] = column.bounds;
    let (wide, high) = ((right - left).max(1.0), (top - bottom).max(1.0));
    let room = cell.shrink(AROUND);
    let scale = (f64::from(room.width()) / wide).min(f64::from(room.height()) / high) as f32;
    if !scale.is_finite() {
        return;
    }
    let middle = room.center();
    let at = pos2(middle.x - (left + right) as f32 / 2.0 * scale, middle.y + (bottom + top) as f32 / 2.0 * scale);
    let draw = |path: &BezPath, ink: egui::Color32| {
        fill(ui.painter(), path, at, scale, ink);
        // A shape that isn't closed has no inside: its line shows it.
        if !path.elements().iter().any(|element| matches!(element, PathEl::ClosePath)) {
            for run in flatten(path, Affine::new([f64::from(scale), 0.0, 0.0, -f64::from(scale), f64::from(at.x), f64::from(at.y)])) {
                ui.painter().add(egui::Shape::line(run, Stroke::new(1.0, ink)));
            }
        }
    };
    if column.shapes.len() <= TOGETHER {
        let mut others = BezPath::new();
        for (_, (path, _)) in column.shapes.iter().enumerate().filter(|(at, _)| *at != which) {
            others.extend(path.elements().iter().copied());
        }
        draw(&others, look.edge);
    }
    if let Some((path, _)) = column.shapes.get(which) {
        draw(path, look.ink);
    }
}
