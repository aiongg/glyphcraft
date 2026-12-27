//! 23.1.4 Reorder Shapes: the shapes of a letter in a column for each master, to drag into the same order.

use egui::{Align2, CursorIcon, FontId, Pos2, Rect, ScrollArea, Sense, Shape as Mark, Stroke, StrokeKind, Vec2, pos2, vec2};
use glyphcraft_kit::controls::{fresh, words_in};
use glyphcraft_kit::{Cx, Front, Look, Part, Room, RowDef, RowState, Ui, Value, gap, json, plain, size};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::acting;
use glyphcraft_widgets::asked::Asked;
use glyphcraft_widgets::form::room_for;

use super::letters;

/// A cell with the picture of a shape and a line of words under it, and the room for the numbers of the rows.
const CELL: [f32; 2] = [88.0, 84.0];
const WORDS: f32 = 16.0;
const NUMBERS: f32 = 22.0;
/// A letter with more shapes shows each of them alone, without the others behind it.
const TOGETHER: usize = 24;
/// Points of an outline closer than this, in points of the screen, are one.
const NEAR: f32 = 0.3;

pub const ROWS: [RowDef; 1] =
    [RowDef::new("glyph.reorder-shapes", |cx| cx.open("23.1.4")).when(state).needs("Open a letter with two or more shapes first")];

fn state(cx: &Cx<'_>) -> RowState {
    let several =
        |name: &String| cx.font().and_then(|font| font.glyph(name)).is_some_and(|glyph| glyph.layers.iter().any(|layer| layer.shapes.len() > 1));
    let one = acting::chosen(cx).len() < 2;
    if one && matches!(&*letters(cx), [one] if several(one)) { RowState::ON } else { RowState::OFF }
}

struct Shape {
    /// The number of nodes, or the name of the component.
    words: String,
    outline: Vec<(Vec<[f64; 2]>, bool)>,
}

/// The shapes of one master.
struct Column {
    layer: String,
    title: String,
    shapes: Vec<Shape>,
    bounds: Option<[f64; 4]>,
    /// The places of the shapes in the font, in the order they have here.
    order: Vec<usize>,
}

impl Column {
    fn read(value: &Value) -> Option<Column> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let total = value.get("total").and_then(Value::as_u64).and_then(|total| usize::try_from(total).ok())?;
        let numbers = value.get("bounds").and_then(Value::as_array);
        let bounds = numbers.and_then(|all| all.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>()).and_then(|all| all.try_into().ok());
        let shapes = value.get("shapes").and_then(Value::as_array)?.iter().map(Shape::read).collect();
        Some(Column { layer: text("layer")?, title: text("title")?, shapes, bounds, order: (0..total).collect() })
    }

    fn moved(&self) -> bool {
        self.order.iter().enumerate().any(|(at, shape)| at != *shape)
    }

    fn words(&self, row: usize) -> Option<&str> {
        self.order.get(row).and_then(|shape| self.shapes.get(*shape)).map(|shape| shape.words.as_str())
    }

    /// Draws the shape `which` into `room`, the others pale behind it.
    fn picture(&self, ui: &Ui, room: Rect, which: usize) {
        let look = Look::of(ui);
        let Some([left, bottom, right, top]) = self.bounds else { return };
        let (wide, high) = ((right - left).max(1.0), (top - bottom).max(1.0));
        let scale = (f64::from(room.width()) / wide).min(f64::from(room.height()) / high);
        let middle = room.center();
        let place =
            |[x, y]: [f64; 2]| pos2(middle.x + ((x - (left + right) / 2.0) * scale) as f32, middle.y - ((y - (bottom + top) / 2.0) * scale) as f32);
        let draw = |shape: &Shape, stroke: Stroke| {
            for (points, closed) in &shape.outline {
                for run in runs(points.iter().copied().map(place), *closed) {
                    ui.painter().add(Mark::line(run, stroke));
                }
            }
        };
        if self.shapes.len() <= TOGETHER {
            for shape in self.shapes.iter().enumerate().filter(|(at, _)| *at != which).map(|(_, shape)| shape) {
                draw(shape, Stroke::new(1.0, look.edge));
            }
        }
        if let Some(shape) = self.shapes.get(which) {
            draw(shape, Stroke::new(1.5, look.ink));
        }
    }
}

/// The line through `points` in pieces that end at its sharp corners, where one line would get a long spike.
fn runs(points: impl Iterator<Item = Pos2>, closed: bool) -> Vec<Vec<Pos2>> {
    let mut points: Vec<Pos2> = points.collect();
    points.extend(points.first().copied().filter(|_| closed));
    let mut runs = Vec::new();
    let mut run: Vec<Pos2> = Vec::new();
    for point in points {
        if let Some(last) = run.last().copied() {
            if last.distance(point) < NEAR {
                continue;
            }
            let before = run.len().checked_sub(2).and_then(|at| run.get(at)).copied();
            if before.is_some_and(|before| (last - before).dot(point - last) < 0.0) {
                runs.push(std::mem::replace(&mut run, vec![last]));
            }
        }
        run.push(point);
    }
    runs.push(run);
    runs
}

impl Shape {
    fn read(value: &Value) -> Shape {
        let words = match value.get("nodes").and_then(Value::as_u64) {
            Some(1) => "1 node".to_owned(),
            Some(nodes) => format!("{nodes} nodes"),
            None => value.get("component").or_else(|| value.get("kind")).and_then(Value::as_str).unwrap_or_default().to_owned(),
        };
        let point = |point: &Value| Some([point.get(0)?.as_f64()?, point.get(1)?.as_f64()?]);
        let line = |contour: &Value| {
            let points = contour.get("points").and_then(Value::as_array)?.iter().filter_map(point).collect();
            Some((points, contour.get("closed").and_then(Value::as_bool).unwrap_or(false)))
        };
        Shape { words, outline: value.get("contours").and_then(Value::as_array).into_iter().flatten().filter_map(line).collect() }
    }
}

#[derive(Default)]
pub struct Reorder {
    letter: String,
    asked: Asked,
    columns: Vec<Column>,
}

impl Reorder {
    fn rows(&self) -> usize {
        self.columns.iter().map(|column| column.order.len()).max().unwrap_or(0)
    }

    /// The room the table takes with all its rows and columns.
    fn room_of_all(&self) -> Vec2 {
        let [wide, high] = CELL;
        vec2(NUMBERS + (wide + gap::S) * self.columns.len() as f32, size::CONTROL + (high + gap::S) * self.rows() as f32)
    }

    fn table(&mut self, ui: &mut Ui) {
        let look = Look::of(ui);
        let [wide, high] = CELL;
        let (rows, room) = (self.rows(), self.room_of_all());
        let step = vec2(wide + gap::S, high + gap::S);
        let (all, _) = ui.allocate_exact_size(room, Sense::hover());
        let cell = |column: usize, row: usize| {
            let corner = all.min + vec2(NUMBERS + step.x * column as f32, size::CONTROL + step.y * row as f32);
            Rect::from_min_size(corner, vec2(wide, high))
        };
        let small = FontId::proportional(size::SMALL);
        for row in 0..rows {
            let place = Rect::from_min_size(pos2(all.left(), cell(0, row).top()), vec2(NUMBERS - gap::S, high));
            words_in(ui, place, &(row + 1).to_string(), small.clone(), look.quiet, Align2::RIGHT_CENTER);
        }
        let mut drop = None;
        for (at, column) in self.columns.iter().enumerate() {
            let head = Rect::from_min_size(pos2(cell(at, 0).left(), all.top()), vec2(wide, size::CONTROL));
            words_in(ui, head, &column.title, small.clone(), look.text, Align2::CENTER_CENTER);
            ui.interact(head, ui.scope_id().with((at, "title")), Sense::hover()).on_hover_text(&column.title);
            for (row, shape) in column.order.iter().enumerate() {
                let rect = cell(at, row);
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let response = ui.interact(rect, ui.scope_id().with((at, *shape)), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
                let words = column.words(row).unwrap_or_default();
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{} {}: {words}", column.title, row + 1)));
                let edge = if response.dragged() || response.hovered() { look.hold } else { look.edge };
                ui.painter().rect(rect, size::RADIUS, look.paper, Stroke::new(1.0, edge), StrokeKind::Inside);
                let (picture, line) = rect.split_top_bottom_at_y(rect.bottom() - WORDS);
                column.picture(ui, picture.shrink(gap::S), *shape);
                let same = self.columns.first().is_none_or(|first| first.words(row) == Some(words));
                let line = line.shrink2(vec2(gap::XS, 0.0));
                words_in(ui, line, words, small.clone(), if same { look.quiet } else { look.bad }, Align2::CENTER_CENTER);
                if !response.dragged() && !response.drag_stopped() {
                    continue;
                }
                let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else { continue };
                let to = (0..column.order.len()).filter(|row| cell(at, *row).center().y < pointer.y).count();
                if to == row || to == row + 1 {
                    continue;
                }
                if response.drag_stopped() {
                    drop = Some((at, row, to));
                } else {
                    let line = Stroke::new(2.0, look.hold);
                    ui.painter().hline(rect.x_range(), cell(at, to).top() - gap::S / 2.0, line);
                }
            }
        }
        if let Some((column, from, to)) = drop.filter(|_| fresh(ui))
            && let Some(column) = self.columns.get_mut(column)
            && from < column.order.len()
        {
            let shape = column.order.remove(from);
            let to = if to > from { to - 1 } else { to };
            column.order.insert(to.min(column.order.len()), shape);
        }
    }
}

impl Part for Reorder {
    fn room(&self) -> Room {
        Room::Size([640.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.letter.is_empty() {
            self.letter = letters(cx).into_iter().next().unwrap_or_default();
        }
        if self.columns.is_empty() {
            let answer = self.asked.get(ui, cx, "glyph.shapeOrderView", &json!({"glyph": self.letter}));
            if let Some(layers) = answer.as_deref().and_then(|answer| answer.get("layers")).and_then(Value::as_array) {
                self.columns = layers.iter().filter_map(Column::read).collect();
            }
            if let Some(why) = self.asked.refused() {
                ui.label(why);
            }
        }
        // The bar for the columns that don't fit lies over the last row unless it has room of its own.
        let height = self.room_of_all().y + ui.spacing().scroll.bar_width + gap::S;
        ScrollArea::both().auto_shrink(false).max_height(room_for(ui, height)).show(ui, |ui| self.table(ui));
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Done" || !self.columns.is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let step = |column: &Column| json!({"command": "glyph.setShapeOrder", "params": {"glyph": self.letter, "layer": column.layer, "order": column.order}});
        let steps: Vec<Value> = self.columns.iter().filter(|column| column.moved()).map(step).collect();
        if button != "Done" || steps.is_empty() {
            return true;
        }
        let (change, letter) = (json!({"label": "Reorder Shapes", "steps": steps}), self.letter.clone());
        cx.work(move |session, desk, stand| {
            if let Err(e) = session.execute("command.batch", &change) {
                return Some(plain(&e));
            }
            // The places of what is selected are others now.
            if let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id).filter(|tab| tab.open_letter() == Some(letter.as_str()))
            {
                tab.selection = Selection::new();
            }
            None
        });
        true
    }
}
