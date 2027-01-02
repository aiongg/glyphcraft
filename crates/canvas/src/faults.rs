//! What is wrong with the open letter: the marks of *Show Mistakes*, each with a sentence under the pointer, and the red bar
//! over a letter whose masters don't match, with the reason below it.

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::engine::interp::labels::{layer_title, special_label};
use glyphcraft_kit::engine::model::{Layer, LayerSide, Path, Shape as Part, width_points};
use glyphcraft_kit::menu::{context_menu, menu_row, menu_row_why, menu_under};
use glyphcraft_kit::{Look, Tool, Value, gap, json, size, told};
use glyphcraft_tools::{Item, Selection};
use glyphcraft_widgets::Asked;

use crate::hand::Held;
use crate::open::Open;
use crate::{MISTAKES, Page, drags};

/// The most marks drawn.
const MOST: usize = 100;
/// How far a mark stands from its spot, so that it never covers a node.
const BESIDE: f32 = 13.0;
const MARK: f32 = 5.0;
const OPEN_PATH: &str = "check.outlines.openPath";
const DIRECTION: &str = "check.outlines.pathDirection";
const BAR: f32 = 3.0;
/// The room over the highest point or anchor, for its mark and its name.
const ANCHOR_ROOM: f32 = 16.0;
/// Marked only where the shapes don't cross in every master: there it is meant.
const CROSSING: &str = "check.outlines.overlap";
/// What *Check Font* finds and nobody wants marked while drawing: what is usual in a font with several masters (a node on a
/// straight line, a flat curve, decimals) and what is a matter of taste. Crossing shapes are asked for on their own.
const USUAL: [&str; 12] = [
    CROSSING,
    "check.outlines.flatCurve",
    "check.outlines.almostStraightCurve",
    "check.outlines.collinearLines",
    "check.outlines.nodesOffGrid",
    "check.outlines.missingExtremes",
    "check.outlines.almostOrthogonalHandle",
    "check.outlines.nearAlignmentZone",
    "check.outlines.jaggySegments",
    "check.outlines.shortSegments",
    "check.anchors.missing",
    "check.variations.*",
];
/// From this height of the em on the reason stands beside the bar.
const ROOMY: f64 = 260.0;

/// The mistakes of the drawing, asked again after each change but not during a drag.
#[derive(Default)]
pub(crate) struct Faults {
    mistakes: Asked,
    crossings: Asked,
    masters: Asked,
    unlike: Option<Unlike>,
}

/// The glyph whose masters don't match, and why.
struct Unlike {
    glyph: String,
    words: String,
    /// What a click on the words offers where masters are empty.
    empty: Option<Empty>,
    /// Nothing can be calculated between the masters. Else the shapes only change places on the way.
    stops: bool,
}

/// The masters of a glyph that have nothing drawn.
struct Empty {
    masters: Vec<String>,
    /// The next one after the open master, in the order of the font.
    next: Option<String>,
    /// The master whose drawing the empty ones can get: the open one, or the only one that has a drawing.
    from: Option<String>,
    /// One master is drawn: the letter was begun, and nothing is wrong yet.
    begun: bool,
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
        let drags = held.borrow().busy || drags(ui);
        if open.doc.font.masters.len() > 1 {
            if !drags {
                self.compare(ui, &open);
            }
            if let Some(unlike) = self.unlike.as_ref().filter(|unlike| *unlike.glyph == *open.glyph.name) {
                let begun = unlike.empty.as_ref().is_some_and(|empty| empty.begun);
                let (bad, look) = (if unlike.stops { page.look.bad } else { page.look.unsaved }, &page.look);
                bar(ui, &open, unlike, if begun { (look.pale, look.quiet) } else { (bad, look.bad) });
            }
        }
        // The check reads the front only.
        if page.cx.is_on(MISTAKES) && !drags && open.side == LayerSide::Foreground {
            self.mistakes(ui, &open);
        }
    }

    fn mistakes(&mut self, ui: &mut Ui, open: &Open<'_>) {
        let (cx, look) = (open.page.cx, &open.page.look);
        let question =
            json!({ "profile": "outlines", "glyphs": [open.glyph.name], "layers": [open.layer.id], "minSeverity": "warn", "exclude": USUAL });
        let Some(answer) = self.mistakes.get(ui, cx, "audit.run", &question) else { return };
        // The marks of another letter, for the one frame until the answer is there.
        if answer.asked.get("glyphs") != question.get("glyphs") || answer.asked.get("layers") != question.get("layers") {
            return;
        }
        let crossings = self.crossings(ui, open);
        let mut taken: Vec<Pos2> = Vec::new();
        for (index, found) in answer.get("results").and_then(Value::as_array).into_iter().flatten().chain(&crossings).take(MOST).enumerate() {
            let Some(place) = found.get("location").filter(|place| place.get("layer").and_then(Value::as_str) == Some(open.layer.id.as_str())) else {
                continue;
            };
            // Two shapes side by side, as the halves of a cut, are no mistake while drawing.
            if found.pointer("/data/sideBySide").is_some() {
                continue;
            }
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
            // With any tool but Select the click is the tool's: the Pen sets its node where the mark is.
            let sense = if cx.tool() == Tool::Select { Sense::click_and_drag() } else { Sense::hover() };
            let response = ui.interact(Rect::from_center_size(mark, vec2(14.0, 14.0)), ui.scope_id().with(("mistake", index)), sense);
            let message = told(found.get("message").and_then(Value::as_str).unwrap_or_default());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &message));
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
            if cx.tool() == Tool::Select && found.get("check").and_then(Value::as_str) == Some(DIRECTION) {
                context_menu(ui, &response, "Mistake", |ui| {
                    if menu_row(ui, "Correct Path Direction", true) {
                        cx.run("path.correctPathDirection", json!({ "glyph": open.glyph.name, "layer": open.layer.id }));
                    }
                });
            }
            response.on_hover_text(message);
        }
    }

    /// Shapes of the open drawing that cross here but not in every master; in a font with one master, all that cross.
    fn crossings(&mut self, ui: &Ui, open: &Open<'_>) -> Vec<Value> {
        let own = open.layer.id.as_str();
        let masters = &open.doc.font.masters;
        let others: Vec<&str> =
            if masters.len() > 1 { masters.iter().map(|master| master.id.as_str()).filter(|id| *id != own).collect() } else { Vec::new() };
        let layers: Vec<&str> = std::iter::once(own).chain(others.iter().copied()).collect();
        let question = json!({ "profile": "outlines", "glyphs": [open.glyph.name], "layers": layers, "checks": [CROSSING] });
        let Some(answer) = self.crossings.get(ui, open.page.cx, "audit.run", &question) else { return Vec::new() };
        if answer.asked.get("glyphs") != question.get("glyphs") || answer.asked.get("layers") != question.get("layers") {
            return Vec::new();
        }
        let place = |found: &Value, key: &str| found.get("location").and_then(|place| place.get(key)).cloned();
        let on = |found: &Value, layer: &str| place(found, "layer").as_ref().and_then(Value::as_str) == Some(layer);
        let results: Vec<&Value> = answer.get("results").and_then(Value::as_array).into_iter().flatten().take(MOST * layers.len()).collect();
        let meant = |found: &Value| {
            let shapes = place(found, "shapes");
            !others.is_empty() && others.iter().all(|layer| results.iter().any(|other| on(other, layer) && place(other, "shapes") == shapes))
        };
        // The strokes of a Chinese character cross on purpose.
        let strokes = glyphcraft_widgets::character_square::script(open.glyph).is_some();
        let two = |found: &Value| place(found, "shapes").as_ref().and_then(Value::as_array).is_some_and(|shapes| shapes.len() > 1);
        results.iter().filter(|found| on(found, own) && !meant(found) && !(strokes && two(found))).map(|found| (*found).clone()).collect()
    }

    fn compare(&mut self, ui: &Ui, open: &Open<'_>) {
        let question = json!({ "glyphs": [open.glyph.name], "startPoints": true });
        let Some(answer) = self.masters.get(ui, open.page.cx, "interpolation.checkCompatibility", &question) else { return };
        if answer.asked.get("glyphs") != question.get("glyphs") {
            return;
        }
        let causes = answer.get("glyphs").and_then(|glyphs| glyphs.get(0)).and_then(|report| report.get("causes")).and_then(Value::as_array);
        let causes = || causes.into_iter().flatten();
        let said = |cause: &Value| {
            let empty = cause.get("cause").and_then(Value::as_str) == Some("empty");
            empty.then(|| empty_masters(open)).flatten().unwrap_or_else(|| (sentence(open, cause), None))
        };
        let stops = causes().find(|cause| cause.get("stops").and_then(Value::as_bool) == Some(true)).map(|cause| (said(cause), true));
        let widths = || uneven_widths(open).map(|words| ((words, None), true));
        let order = || causes().find(|cause| cause.get("cause").and_then(Value::as_str) == Some("order")).map(|cause| (said(cause), false));
        let unlike = stops.or_else(widths).or_else(order);
        self.unlike = unlike.map(|((words, empty), stops)| Unlike { glyph: open.glyph.name.to_string(), words, empty, stops });
    }
}

/// How many masters have nothing drawn, and what can be done about them. `None` when every master has its drawing: the empty
/// one is another drawing then.
fn empty_masters(open: &Open<'_>) -> Option<(String, Option<Empty>)> {
    let masters = &open.doc.font.masters;
    let drawn = |id: &str| open.glyph.layers.iter().any(|layer| layer.id == id && !layer.shapes.is_empty());
    let empty: Vec<_> = masters.iter().filter(|master| !drawn(&master.id)).collect();
    let words = match empty.as_slice() {
        [] => return None,
        [one] => format!("{} is empty", one.name),
        several => format!("{} masters are empty", several.len()),
    };
    let here = masters.iter().position(|master| master.id == open.master.id).unwrap_or(0);
    let around = masters.iter().skip(here.saturating_add(1)).chain(masters.iter().take(here));
    let next = around.map(|master| &master.id).find(|id| !drawn(id)).cloned();
    let begun = masters.len() - empty.len() == 1;
    let from = Some(&open.master.id).filter(|id| drawn(id)).or_else(|| masters.iter().map(|master| &master.id).find(|id| begun && drawn(id)));
    let masters = empty.iter().map(|master| master.id.clone()).collect();
    Some((words, Some(Empty { masters, next, from: from.cloned(), begun })))
}

impl Empty {
    fn menu(&self, ui: &mut Ui, open: &Open<'_>) {
        let cx = open.page.cx;
        let why = if open.glyph.info.locked { "The letter is locked" } else { "Open a master that has a drawing first" };
        let from = self.from.as_ref().filter(|_| !open.glyph.info.locked);
        if menu_row_why(ui, "Copy to Empty Masters", from.is_some(), why)
            && let Some(from) = from
        {
            let copy = |to: &String| {
                let params = json!({ "glyphs": [open.glyph.name], "from": from, "to": to, "whole": true });
                json!({ "command": "edit.copyLayerToLayer", "params": params })
            };
            let steps: Vec<Value> = self.masters.iter().map(copy).collect();
            cx.run("command.batch", json!({ "label": "Copy to Empty Masters", "steps": steps }));
        }
        if menu_row_why(ui, "Go to Next Empty Master", self.next.is_some(), "No other master is empty")
            && let Some(master) = self.next.clone()
        {
            cx.desk(move |desk, stand| desk.show_letter_master(stand, &master));
        }
    }
}

/// A stroke with another number of width points on a segment than in another master. One without any there is no mistake: it
/// keeps its own width.
fn uneven_widths(open: &Open<'_>) -> Option<String> {
    fn path(layer: &Layer, shape: usize) -> Option<&Path> {
        if let Some(Part::Path(path)) = layer.shapes.get(shape) { Some(path) } else { None }
    }
    for shape in 0..open.layer.shapes.len() {
        let Some(own) = path(&open.layer, shape).filter(|own| own.nodes.iter().any(width_points::stated)) else { continue };
        for master in open.doc.font.masters.iter() {
            let Some(other) = open.glyph.layers.iter().find(|layer| layer.id == master.id).and_then(|layer| path(layer, shape)) else { continue };
            if let Err(unlike) = width_points::matched(&[own, other])
                && let [here, there] = unlike.counts.as_slice()
            {
                let points = if *here == 1 { "width point" } else { "width points" };
                return Some(format!("{here} {points} here, {there} in {} on the same segment", master.name));
            }
        }
    }
    None
}

/// The bar over the letter, red where nothing can be calculated between the masters and gray while only one is drawn, with the reason above it where the
/// letter is large, else under the pointer. Both stand above everything that is drawn and stay inside the page.
fn bar(ui: &mut Ui, open: &Open<'_>, unlike: &Unlike, (color, ink): (Color32, Color32)) {
    let (look, room) = (&open.page.look, open.page.room);
    let (left, right) = crate::behind::sides(open);
    let (left, right) = (open.at(left, 0.0).x, open.at(right, 0.0).x);
    let words = told(&unlike.words);
    let galley = ui.painter().layout_no_wrap(words.clone(), FontId::proportional(size::SMALL), ink);
    let said = open.page.em(open.row) >= ROOMY && galley.size().x + 2.0 * gap::s() < room.width();
    // The highest of the letter's heights, its drawing and its anchors.
    let drawn = open.outline().map_or(f64::MIN, |path| kurbo::Shape::bounding_box(&*path).y1);
    let anchors = open.layer.anchors.iter().map(|anchor| anchor.y).fold(f64::MIN, f64::max);
    let highest = crate::behind::top(open).max(drawn).max(anchors);
    let above = if drawn.max(anchors) >= crate::behind::top(open) { ANCHOR_ROOM } else { 0.0 };
    let least = room.top() + BAR + if said { galley.size().y + 2.0 * gap::xs() } else { 0.0 };
    let top = (open.at(0.0, highest).y - above).clamp(least, (room.bottom() - gap::s()).max(least));
    let painter = ui.painter();
    let bar = Rect::from_x_y_ranges(left.min(right)..=left.max(right), top - BAR..=top);
    painter.rect_filled(bar, 0.0, color);
    if said {
        let place = Align2::CENTER_BOTTOM.anchor_size(pos2(bar.center().x, bar.top() - gap::xs()), galley.size());
        // Whole inside the page, however far the letter is moved to a side.
        let aside = (room.left() + gap::s() - place.left()).max(0.0) - (place.right() - room.right() + gap::s()).max(0.0);
        let place = place.translate(vec2(aside, 0.0));
        painter.rect_filled(place.expand(2.0), 2.0, look.paper);
        painter.galley(place.min, galley, ink);
        let Some(empty) = &unlike.empty else { return };
        // With drags: else the press would also begin one on the canvas below.
        let response = ui.interact(place.expand(2.0), ui.scope_id().with("unlike.go"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &words));
        if response.hovered() {
            ui.painter().hline(place.x_range(), place.bottom(), Stroke::new(1.0, ink));
        }
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        menu_under(ui, &response, "Empty Masters", |ui| empty.menu(ui, open));
        return;
    }
    let near = Rect::from_x_y_ranges(bar.x_range(), bar.top() - BAR..=bar.bottom() + BAR).intersect(room);
    if ui.rect_contains_pointer(near) && !ui.input(|input| input.pointer.any_down()) {
        egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), ui.scope_id().with("unlike"), near).show(|ui| ui.label(words));
    }
}

/// Of the masters drawn like `other`, the first: the one the Layers panel names.
fn first_alike<'a>(open: &'a Open<'_>, other: &'a str) -> &'a str {
    let drawing = |id: &str| {
        let layer = open.glyph.layers.iter().find(|layer| layer.id == id)?;
        let shapes = layer.shapes.iter().filter_map(|shape| match shape {
            Part::Path(path) => Some(path.nodes.len()),
            Part::Component(_) => Some(0),
            _ => None,
        });
        Some((shapes.collect::<Vec<_>>(), layer.anchors.len()))
    };
    let masters = &open.doc.font.masters;
    let Some(like) = drawing(other).filter(|_| masters.iter().any(|master| master.id == other)) else { return other };
    let first = masters.iter().find(|master| master.id != open.layer.id && drawing(&master.id).as_ref() == Some(&like));
    first.map_or(other, |master| &master.id)
}

/// Why the masters don't match, such as "21 nodes here, 24 in 16pt Regular".
fn sentence(open: &Open<'_>, cause: &Value) -> String {
    let id = |key: &str| cause.get(key).and_then(Value::as_str).unwrap_or_default();
    let number = |key: &str| cause.get(key).and_then(Value::as_u64);
    // The drawing one sees is "here", whichever of the two it is.
    let turned = id("against") == open.layer.id;
    let ids = if turned { (id("against"), id("layer")) } else { (id("layer"), id("against")) };
    let (own, other) = ids;
    // A drawing is named as its row in Layers is.
    let name = |id: &str| {
        let font = &open.doc.font;
        if let Some(master) = font.masters.iter().find(|master| master.id == id) {
            return master.name.clone();
        }
        let layer = open.glyph.layers.iter().find(|layer| layer.id == id);
        layer
            .and_then(|layer| special_label(font, layer).or_else(|| layer.info.name.clone()).or_else(|| Some(layer_title(font, layer))))
            .unwrap_or_else(|| "another drawing".to_owned())
    };
    let own = if own == open.layer.id { "here".to_owned() } else { format!("in {}", name(own)) };
    let other = name(first_alike(open, other));
    let counts = number("count").zip(number("others")).map(|(count, others)| if turned { (others, count) } else { (count, others) });
    let shape = number("shape").filter(|_| open.layer.shapes.len() > 1).map(|shape| shape.saturating_add(1));
    let said = match id("cause") {
        "empty" => Some(format!("Empty {own} or in {other}, but not in both")),
        "paths" => counts.map(|(count, others)| format!("{count} shape{} {own}, {others} in {other}", if count == 1 { "" } else { "s" })),
        "components" if number("count") != number("others") => {
            counts.map(|(count, others)| format!("{count} component{} {own}, {others} in {other}", if count == 1 { "" } else { "s" }))
        }
        "components" => {
            let parts = |id: &str| -> Vec<&str> {
                let layer = open.glyph.layers.iter().find(|layer| layer.id == id);
                let shapes = layer.into_iter().flat_map(|layer| &layer.shapes);
                shapes.filter_map(|shape| if let Part::Component(part) = shape { Some(&*part.glyph) } else { None }).collect()
            };
            let (here, there) = (parts(ids.0), parts(ids.1));
            // The first that only one of them has.
            let only = |some: &[&str], others: &[&str]| some.iter().find(|name| !others.contains(name)).map(|name| (*name).to_owned());
            Some(match only(&here, &there).zip(only(&there, &here)) {
                Some((one, two)) => format!("{one} {own}, {two} in {other}"),
                None => format!("Other components {own} than in {other}"),
            })
        }
        "nodes" => counts.map(|(count, others)| match shape {
            Some(shape) => format!("{count} node{} {own}, {others} in {other}, shape {shape}", if count == 1 { "" } else { "s" }),
            None => format!("{count} node{} {own}, {others} in {other}", if count == 1 { "" } else { "s" }),
        }),
        "kinds" => Some(format!("Component {own} or in {other}, drawn shape in the other")),
        "types" => Some(match shape {
            Some(shape) => format!("Lines and curves {own} differ from {other}, shape {shape}"),
            None => format!("Lines and curves {own} differ from {other}"),
        }),
        "order" => Some(format!("Other order of shapes {own} than in {other}")),
        "anchors" => Some(format!("Other anchors {own} than in {other}")),
        _ => None,
    };
    said.unwrap_or_else(|| format!("The drawing {own} doesn\u{2019}t match {other}"))
}
