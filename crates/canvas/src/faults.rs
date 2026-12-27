//! What is wrong with the open letter: the marks of *Show Mistakes*, each with a sentence under the pointer, and the red bar
//! over a letter whose masters don't match, with the reason below it.

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::{Look, Tool, Value, gap, json, size};
use glyphcraft_tools::{Item, Selection};
use glyphcraft_widgets::Asked;

use crate::hand::Held;
use crate::open::Open;
use crate::{MISTAKES, Page};

/// The most marks drawn.
const MOST: usize = 100;
/// How far a mark stands from its spot, so that it never covers a node.
const BESIDE: f32 = 13.0;
const MARK: f32 = 5.0;
const OPEN_PATH: &str = "check.outlines.openPath";
const BAR: f32 = 3.0;
/// The room of a height's number at the left edge of the box.
const NUMBERS: f32 = 34.0;

/// The mistakes of the drawing, asked again after each change but not during a drag.
#[derive(Default)]
pub(crate) struct Faults {
    mistakes: Asked,
    masters: Asked,
    /// The glyph whose masters don't match, and why.
    unlike: Option<(String, String)>,
}

fn pairs(place: &Value, key: &str) -> Vec<(usize, usize)> {
    let index = |value: Option<&Value>| value.and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
    let list = place.get(key).and_then(Value::as_array).into_iter().flatten();
    list.filter_map(|pair| Some((index(pair.get(0))?, index(pair.get(1))?))).collect()
}

fn spot(open: &Open<'_>, place: &Value) -> Option<Pos2> {
    let numbers = |key: &str| -> Option<Vec<f64>> { place.get(key)?.as_array()?.iter().map(Value::as_f64).collect() };
    let at = if let Some([x, y]) = numbers("point").as_deref() {
        open.at(*x, *y)
    } else if let Some([x0, y0, x1, y1]) = numbers("bounds").as_deref() {
        open.at((x0 + x1) / 2.0, (y0 + y1) / 2.0)
    } else {
        return None;
    };
    (at.x.abs() < 1e6 && at.y.abs() < 1e6).then_some(at)
}

fn color(look: &Look, severity: &str) -> Color32 {
    if severity == "fail" { look.bad } else { look.unsaved }
}

impl Faults {
    pub fn show(&mut self, ui: &mut Ui, page: &Page<'_>, held: &Held) {
        let Some(open) = Open::of(page).filter(|_| page.cx.tool() != Tool::Text) else { return };
        let drags = held.borrow().busy || ui.input(|input| input.pointer.any_down());
        if open.doc.font.masters.len() > 1 {
            if !drags {
                self.compare(ui, &open);
            }
            if let Some((_, words)) = self.unlike.as_ref().filter(|(glyph, _)| *glyph == *open.glyph.name) {
                bar(ui, &open, words);
            }
        }
        // The check reads the front only.
        if page.cx.is_on(MISTAKES) && !drags && open.side == LayerSide::Foreground {
            self.mistakes(ui, &open);
        }
    }

    fn mistakes(&mut self, ui: &mut Ui, open: &Open<'_>) {
        let (cx, look) = (open.page.cx, &open.page.look);
        let question = json!({ "profile": "outlines", "glyphs": [open.glyph.name], "layers": [open.layer.id], "minSeverity": "warn" });
        let Some(answer) = self.mistakes.get(ui, cx, "audit.run", &question) else { return };
        // The marks of another letter, for the one frame until the answer is there.
        if answer.asked.get("glyphs") != question.get("glyphs") || answer.asked.get("layers") != question.get("layers") {
            return;
        }
        let mut taken: Vec<Pos2> = Vec::new();
        for (index, found) in answer.get("results").and_then(Value::as_array).into_iter().flatten().take(MOST).enumerate() {
            let Some(place) = found.get("location").filter(|place| place.get("layer").and_then(Value::as_str) == Some(open.layer.id.as_str())) else {
                continue;
            };
            // A path that is being drawn is open until it is closed.
            if cx.tool() == Tool::Pen && found.get("check").and_then(Value::as_str) == Some(OPEN_PATH) {
                continue;
            }
            let Some(at) = spot(open, place).filter(|at| open.page.room.contains(*at)) else { continue };
            // Up and to the right; further on when a mark is there already.
            let mut mark = at + vec2(BESIDE, -BESIDE);
            while taken.iter().any(|other| other.distance(mark) < 2.0 * MARK + 1.0) && taken.len() < MOST {
                mark.x += 2.0 * MARK + 2.0;
            }
            taken.push(mark);
            let color = color(look, found.get("severity").and_then(Value::as_str).unwrap_or_default());
            let response = ui.interact(Rect::from_center_size(mark, vec2(14.0, 14.0)), ui.scope_id().with(("mistake", index)), Sense::click());
            let message = found.get("message").and_then(Value::as_str).unwrap_or_default();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, message));
            let painter = ui.painter();
            painter.line_segment([at, mark], Stroke::new(1.0, color.gamma_multiply(0.6)));
            painter.circle(mark, if response.hovered() { MARK + 1.5 } else { MARK }, color, Stroke::new(1.0, look.paper));
            if response.clicked() {
                let mut items: Vec<Item> = pairs(place, "points").into_iter().map(|(shape, node)| Item::Point(shape, node)).collect();
                items.extend(pairs(place, "segments").into_iter().map(|(shape, node)| Item::Point(shape, node)));
                if items.is_empty() {
                    let shapes = place.get("shapes").and_then(Value::as_array).into_iter().flatten();
                    items.extend(shapes.filter_map(|shape| usize::try_from(shape.as_u64()?).ok()).map(Item::Shape));
                }
                cx.change_tab(move |tab| tab.selection = Selection::from_items(items));
            }
            response.on_hover_text(message);
        }
    }

    fn compare(&mut self, ui: &Ui, open: &Open<'_>) {
        let question = json!({ "glyphs": [open.glyph.name], "startPoints": true });
        let Some(answer) = self.masters.get(ui, open.page.cx, "interpolation.checkCompatibility", &question) else { return };
        if answer.asked.get("glyphs") != question.get("glyphs") {
            return;
        }
        let causes = answer.get("glyphs").and_then(|glyphs| glyphs.get(0)).and_then(|report| report.get("causes")).and_then(Value::as_array);
        let cause = causes.into_iter().flatten().find(|cause| cause.get("stops").and_then(Value::as_bool) == Some(true));
        self.unlike = cause.map(|cause| (open.glyph.name.to_string(), sentence(open, cause)));
    }
}

/// The red bar over the letter, with the reason.
fn bar(ui: &Ui, open: &Open<'_>, words: &str) {
    let look = &open.page.look;
    let (left, right) = (open.origin.x, open.at(open.layer.width, 0.0).x);
    let top = open.at(0.0, crate::behind::top(open)).y.max(open.page.room.top() + 2.0 * BAR);
    let painter = ui.painter();
    painter.rect_filled(Rect::from_x_y_ranges(left.min(right)..=left.max(right), top - BAR..=top), 0.0, look.bad);
    let galley = painter.layout_no_wrap(words.to_owned(), FontId::proportional(size::SMALL), look.bad);
    let mut place = Align2::CENTER_TOP.anchor_size(pos2((left + right) / 2.0, top + gap::XS), galley.size());
    // The numbers of the heights stand at the left edge of the box.
    let beside = left.min(right) + NUMBERS;
    if place.min.x < beside {
        place = place.translate(vec2(beside - place.min.x, 0.0));
    }
    painter.rect_filled(place.expand(2.0), 2.0, look.paper);
    painter.galley(place.min, galley, look.bad);
}

/// Why the masters don't match, such as "Extra Light has 2 shapes, Regular 1".
fn sentence(open: &Open<'_>, cause: &Value) -> String {
    let text = |key: &str| cause.get(key).and_then(Value::as_str).unwrap_or_default();
    let name = |key: &str| {
        let id = text(key);
        let master = open.doc.font.masters.iter().find(|master| master.id == id).map(|master| master.name.clone());
        master
            .or_else(|| open.glyph.layers.iter().find(|layer| layer.id == id).and_then(|layer| layer.info.name.clone()))
            .unwrap_or_else(|| id.to_owned())
    };
    let (own, other) = (name("layer"), name("against"));
    let counted = |what: &str| {
        let number = |key: &str| cause.get(key).and_then(Value::as_u64);
        number("count").zip(number("others")).map(|(own_count, others)| {
            let many = if own_count == 1 { "" } else { "s" };
            format!("{own} has {own_count} {what}{many}, {other} {others}")
        })
    };
    let shape = cause.get("shape").and_then(Value::as_u64).map_or(String::new(), |shape| format!(" in shape {}", shape.saturating_add(1)));
    let said = match text("cause") {
        "empty" => Some(format!("{own} is empty, {other} is not")),
        "paths" => counted("shape"),
        "components" => counted("component").or_else(|| Some(format!("{own} and {other} are built from different components"))),
        "nodes" => counted("node").map(|words| format!("{words}{shape}")),
        "kinds" => Some(format!("{own} has a component where {other} has a drawn shape, or the other way round")),
        "types" => Some(format!("{own} has a line where {other} has a curve{shape}")),
        "order" => Some(format!("The shapes of {own} stand in another order than those of {other}")),
        "anchors" => Some(format!("{own} and {other} have different anchors")),
        _ => None,
    };
    said.unwrap_or_else(|| format!("{own} doesn\u{2019}t match {other}"))
}
