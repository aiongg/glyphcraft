//! 23.1.4 Reorder Shapes: the shapes of a letter in a column for each master, to drag into the same order.

use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Cx, Front, Label, Look, Part, Room, RowDef, RowState, Ui, Value, gap, icons, json, ours, plain, size, told, way};
use glyphcraft_tools::Selection;
use glyphcraft_widgets::acting;
use glyphcraft_widgets::asked::Asked;
use glyphcraft_widgets::blocks::{ShapeColumn, ShapeColumns, ShapesSaid};
use glyphcraft_widgets::form::room_for;

use super::letters;

/// The least and the most width of the content.
const NARROW: f32 = 400.0;
const WIDE: f32 = 600.0;
/// How far the middle of a shape lies elsewhere, as a part of its letter, when it is another shape.
const ELSEWHERE: f64 = 0.15;

pub const ROWS: [RowDef; 1] =
    [RowDef::new("glyph.reorder-shapes", |cx| cx.open("23.1.4")).when(state).needs("Open a letter with two or more shapes first")];

fn state(cx: &Cx<'_>) -> RowState {
    let several =
        |name: &String| cx.font().and_then(|font| font.glyph(name)).is_some_and(|glyph| glyph.layers.iter().any(|layer| layer.shapes.len() > 1));
    let one = acting::chosen(cx).len() < 2;
    if one && !cx.in_background() && matches!(&*letters(cx), [one] if several(one)) { RowState::ON } else { RowState::OFF }
}

/// What a shape is called by.
#[derive(PartialEq)]
enum Words {
    Nodes(usize),
    /// The name of its glyph.
    Component(String),
    /// The engine's word for another kind of shape.
    Kind(String),
}

impl Words {
    /// In the language of the window.
    fn shown(&self) -> String {
        match self {
            Words::Nodes(nodes) => glyphcraft_kit::count!(*nodes, "{n} node", "{n} nodes").shown().to_owned(),
            Words::Component(name) => name.clone(),
            Words::Kind(kind) => ours(kind).shown().to_owned(),
        }
    }
}

/// What a shape is known by in another master: its nodes or its component, which way it runs, and where its middle is.
struct Sign {
    words: Words,
    turns: i8,
    middle: [f64; 2],
}

impl Sign {
    fn is(&self, other: &Sign) -> bool {
        let near = |at: usize| (self.middle.get(at).unwrap_or(&0.0) - other.middle.get(at).unwrap_or(&0.0)).abs() < ELSEWHERE;
        self.words == other.words && self.turns == other.turns && near(0) && near(1)
    }
}

/// The shapes of one master.
struct Column {
    layer: String,
    title: String,
    /// The drawings with the words for them, which [`Column::say`] writes.
    shapes: Vec<(BezPath, String)>,
    signs: Vec<Sign>,
    bounds: [f64; 4],
    /// The places of the shapes in the font, in the order they have here.
    order: Vec<usize>,
    /// The rows in which another shape stands than in most columns.
    odd: Vec<bool>,
}

impl Column {
    fn read(value: &Value) -> Option<Column> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let total = value.get("total").and_then(Value::as_u64).and_then(|total| usize::try_from(total).ok())?;
        let numbers = value.get("bounds").and_then(Value::as_array);
        let bounds: [f64; 4] = numbers
            .and_then(|all| all.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>())
            .and_then(|all| all.try_into().ok())
            .unwrap_or([0.0, 0.0, 1.0, 1.0]);
        let (shapes, signs) = value.get("shapes").and_then(Value::as_array)?.iter().map(|shape| read_shape(shape, bounds)).unzip();
        let layer = text("layer")?;
        Some(Column { layer, title: text("title")?, shapes, signs, bounds, order: (0..total).collect(), odd: Vec::new() })
    }

    /// Writes the words of the shapes in the language of the window, for this frame.
    fn say(&mut self) {
        for ((_, words), sign) in self.shapes.iter_mut().zip(&self.signs) {
            *words = sign.words.shown();
        }
    }

    fn moved(&self) -> bool {
        self.order.iter().enumerate().any(|(at, shape)| at != *shape)
    }

    fn sign(&self, row: usize) -> Option<&Sign> {
        self.order.get(row).and_then(|shape| self.signs.get(*shape))
    }

    /// Whether this column has in `row` what `other` has there.
    fn agrees(&self, other: &Column, row: usize) -> bool {
        match (self.sign(row), other.sign(row)) {
            (Some(own), Some(other)) => own.is(other),
            (None, None) => true,
            // Shapes beyond those the engine drew can't be told apart.
            _ => false,
        }
    }
}

fn read_shape(value: &Value, [left, bottom, right, top]: [f64; 4]) -> ((BezPath, String), Sign) {
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    let words = match value.get("nodes").and_then(Value::as_u64).and_then(|nodes| usize::try_from(nodes).ok()) {
        Some(nodes) => Words::Nodes(nodes),
        None => match text("component") {
            Some(name) => Words::Component(name.to_owned()),
            None => Words::Kind(text("kind").unwrap_or_default().to_owned()),
        },
    };
    let mut path = BezPath::new();
    let mut area = 0.0;
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for contour in value.get("contours").and_then(Value::as_array).into_iter().flatten() {
        let point = |point: &Value| Some((point.get(0)?.as_f64()?, point.get(1)?.as_f64()?));
        let points: Vec<(f64, f64)> = contour.get("points").and_then(Value::as_array).into_iter().flatten().filter_map(point).collect();
        let Some((first, rest)) = points.split_first() else { continue };
        path.move_to(*first);
        rest.iter().for_each(|point| path.line_to(*point));
        if contour.get("closed").and_then(Value::as_bool) == Some(true) {
            path.close_path();
        }
        let mut before = points.last().copied().unwrap_or(*first);
        for &(x, y) in &points {
            area += before.0 * y - x * before.1;
            before = (x, y);
            low = [low[0].min(x), low[1].min(y)];
            high = [high[0].max(x), high[1].max(y)];
        }
    }
    let part = |low: f64, high: f64, from: f64, to: f64| if low.is_finite() { ((low + high) / 2.0 - from) / (to - from).max(1.0) } else { 0.0 };
    let middle = [part(low[0], high[0], left, right), part(low[1], high[1], bottom, top)];
    let turns = if area > 0.0 {
        1
    } else if area < 0.0 {
        -1
    } else {
        0
    };
    ((path, String::new()), Sign { words, turns, middle })
}

/// Marks in each column the rows that differ from the column most others agree with.
fn compare(columns: &mut [Column]) {
    let rows = columns.iter().map(|column| column.order.len()).max().unwrap_or(0);
    let like = |column: &Column, other: &Column| (0..rows).all(|row| column.agrees(other, row));
    let friends = |at: usize| columns.get(at).map_or(0, |own| columns.iter().filter(|other| like(own, other)).count());
    // The first of those with the most.
    let usual = (0..columns.len()).rev().max_by_key(|at| friends(*at)).unwrap_or(0);
    let odd: Vec<Vec<bool>> = columns
        .iter()
        .map(|column| columns.get(usual).map_or_else(Vec::new, |usual| (0..rows).map(|row| !column.agrees(usual, row)).collect()))
        .collect();
    columns.iter_mut().zip(odd).for_each(|(column, odd)| column.odd = odd);
}

#[derive(Default)]
pub struct Reorder {
    letter: String,
    asked: Asked,
    columns: Vec<Column>,
    chosen: Option<(usize, usize)>,
    /// A column to scroll to.
    reveal: Option<usize>,
    /// The differing column the line at the lower left went to last.
    visited: Option<usize>,
    wide: f32,
}

impl Reorder {
    fn differing(&self) -> Vec<usize> {
        self.columns.iter().enumerate().filter(|(_, column)| column.odd.contains(&true)).map(|(at, _)| at).collect()
    }

    fn take(&mut self, said: ShapesSaid) {
        match said {
            ShapesSaid::Chose(column, row) => self.chosen = Some((column, row)),
            ShapesSaid::Moved(at, from, to) => {
                let Some(column) = self.columns.get_mut(at).filter(|column| from < column.order.len()) else { return };
                let shape = column.order.remove(from);
                let to = to.min(column.order.len());
                column.order.insert(to, shape);
                self.chosen = Some((at, to));
                compare(&mut self.columns);
            }
        }
    }
}

impl Part for Reorder {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        // How many columns there will be decides how wide the dialog is.
        if self.wide == 0.0 {
            let glyph = letters(cx).into_iter().next();
            let columns = cx.font().map_or(1, |font| {
                let layers = glyph.and_then(|name| font.glyph(&name).map(|glyph| glyph.layers.len()));
                font.masters.len().max(layers.unwrap_or(0).min(font.masters.len().saturating_mul(2)))
            });
            self.wide = ShapeColumns::width(columns).clamp(NARROW, WIDE);
        }
        None
    }

    fn room(&self) -> Room {
        Room::Size([self.wide.max(NARROW), 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if self.letter.is_empty() {
            self.letter = letters(cx).into_iter().next().unwrap_or_default();
        }
        if self.columns.is_empty() {
            let answer = self.asked.get(ui, cx, "glyph.shapeOrderView", &json!({"glyph": self.letter}));
            if let Some(layers) = answer.as_deref().and_then(|answer| answer.get("layers")).and_then(Value::as_array) {
                self.columns = layers.iter().filter_map(Column::read).collect();
                compare(&mut self.columns);
                // The buttons and the line beside them follow what was read.
                ui.ctx().request_repaint();
            }
            if let Some(why) = self.asked.refused() {
                ui.label(egui::RichText::new(told(&why)).color(Look::of(ui).text));
            }
        }
        self.columns.iter_mut().for_each(Column::say);
        let columns: Vec<ShapeColumn<'_>> = self
            .columns
            .iter()
            .map(|column| ShapeColumn { title: &column.title, shapes: &column.shapes, bounds: column.bounds, order: &column.order, odd: &column.odd })
            .collect();
        let rows = columns.iter().map(|column| column.order.len()).max().unwrap_or(0);
        let height = room_for(ui, 40.0 + rows as f32 * 78.0);
        let said = ShapeColumns { columns: &columns, chosen: self.chosen, reveal: self.reveal.take() }.show(ui, height);
        if let Some(said) = said {
            self.take(said);
            ui.ctx().request_repaint();
        }
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        let differing = self.differing();
        if differing.is_empty() {
            return;
        }
        let words = glyphcraft_kit::count!(differing.len(), "{n} master differs", "{n} masters differ");
        let look = Look::of(ui);
        let clicked = ui
            .allocate_ui_with_layout(egui::vec2(180.0, size::control()), way::from_start(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = gap::s();
                let (sign, _) = ui.allocate_exact_size(egui::vec2(size::ICON, size::control()), egui::Sense::hover());
                icons::paint(ui.painter(), sign.center(), "warning", size::ICON, look.warn);
                ui.add(egui::Label::new(egui::RichText::new(words.shown()).color(look.warn)).sense(egui::Sense::click()).selectable(false)).clicked()
            })
            .inner;
        if clicked {
            let next = differing.iter().copied().find(|at| Some(*at) > self.visited).or_else(|| differing.first().copied());
            (self.visited, self.reveal) = (next, next);
            ui.ctx().request_repaint();
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Reorder" || !self.columns.is_empty()
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let step = |column: &Column| json!({"command": "glyph.setShapeOrder", "params": {"glyph": self.letter, "layer": column.layer, "order": column.order}});
        let steps: Vec<Value> = self.columns.iter().filter(|column| column.moved()).map(step).collect();
        if button != "Reorder" || steps.is_empty() {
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
