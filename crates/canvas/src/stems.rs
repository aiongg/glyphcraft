//! *Show Stems* and *Show Counters*: the thickness on each stem of the open letter, and the white between two. A click on a
//! stem's number changes it.

use egui::{Align2, Color32, CursorIcon, FontId, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2, vec2};
use glyphcraft_kit::controls::{field_escape, fresh};
use glyphcraft_kit::engine::model::Shape;
use glyphcraft_kit::{Tool, Value, fill, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;

use crate::open::Open;
use crate::{COUNTERS, Page, STEMS, drags, has_keys, holds_for, sided};

/// The most numbers of one kind.
const MOST: usize = 200;
/// From this height of the em on there is room for numbers.
const ROOMY: f64 = 150.0;
/// The free room around a node that no number covers.
const NODE: f32 = 6.0;
/// The steps a number moves along its stem to get out of the way.
const STEPS: [f32; 9] = [0.0, 16.0, -16.0, 32.0, -32.0, 48.0, -48.0, 64.0, -64.0];
/// The narrowest and the widest stem that is measured, in units for an em of 1000.
const WIDTHS: (f64, f64) = (10.0, 300.0);

#[derive(Default)]
pub(crate) struct Stems {
    asked: Asked,
    typed: Option<Typed>,
}

/// A thickness that is being typed.
struct Typed {
    /// The letter, its drawing and side, and the limits its number is counted with.
    of: Value,
    stem: usize,
    /// Where the stem was: another one can get its index when the outline changes.
    edges: Value,
    was: String,
    text: String,
    begins: bool,
    marked: bool,
}

fn edges(stem: &Value) -> Value {
    json!([stem.get("first"), stem.get("second")])
}

fn pair(value: Option<&Value>) -> Option<(f64, f64)> {
    let value = value?;
    Some((value.get(0)?.as_f64()?, value.get(1)?.as_f64()?))
}

/// The two ends of an edge on the screen.
fn edge(open: &Open<'_>, value: Option<&Value>) -> Option<(Pos2, Pos2)> {
    let value = value?;
    let (a, b) = (pair(value.get(0))?, pair(value.get(1))?);
    let ends = (open.at(a.0, a.1), open.at(b.0, b.1));
    (ends.0.x.abs() < 1e6 && ends.0.y.abs() < 1e6 && ends.1.x.abs() < 1e6 && ends.1.y.abs() < 1e6).then_some(ends)
}

impl Stems {
    /// `true` while a number is being typed.
    pub fn show(&mut self, ui: &mut Ui, page: &Page<'_>) -> bool {
        let cx = page.cx;
        let (stems, counters) = (cx.is_on(STEMS), cx.is_on(COUNTERS));
        let open = Open::of(page).filter(|open| (stems || counters) && cx.tool() != Tool::Text && page.em(open.row) > ROOMY);
        let Some(open) = open else {
            self.typed = None;
            return false;
        };
        let typing = self.typed.is_some();
        // The numbers would run behind the drag; they come back with its end.
        if drags(ui) && !typing {
            return false;
        }
        let em = f64::from(open.doc.font.units_per_em) / 1000.0;
        let of = json!({ "glyph": open.glyph.name, "layer": open.layer.id, "minWidth": WIDTHS.0 * em, "maxWidth": (WIDTHS.1 * em).min(2000.0) });
        let of = sided(of, open.side);
        let mut question = of.clone();
        if let Some(map) = question.as_object_mut() {
            map.extend([("stems".to_owned(), json!(stems)), ("counters".to_owned(), json!(counters)), ("corners".to_owned(), json!(false))]);
        }
        let Some(answer) = self.asked.get(ui, cx, "autometer.measure", &question).filter(|answer| *answer.asked == question) else { return typing };
        let mut taken: Vec<Rect> = nodes(&open);
        let list = |key: &str| answer.get(key).and_then(Value::as_array).into_iter().flatten().take(MOST);
        let mut place = None;
        for stem in list("stems") {
            let (Some(first), Some(second), Some(width)) =
                (edge(&open, stem.get("first")), edge(&open, stem.get("second")), stem.get("width").and_then(Value::as_f64))
            else {
                continue;
            };
            let words = trimmed(width, 1);
            let middle = first.0.lerp(first.1, 0.5).lerp(second.0.lerp(second.1, 0.5), 0.5);
            let index = stem.get("index").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
            let free = free(ui, &words, middle, (first.1 - first.0).normalized(), &mut taken);
            if let Some(typed) = self.typed.as_ref().filter(|typed| Some(typed.stem) == index && typed.of == of && typed.edges == edges(stem)) {
                // What is typed stays, also where a smaller drawing leaves no room for the number.
                place = Some((free.unwrap_or_else(|| Rect::from_center_size(middle, Vec2::ZERO)), typed.stem));
                continue;
            }
            let Some(rect) = free else { continue };
            let color = match stem.get("class").and_then(Value::as_str) {
                Some("common") => page.look.good,
                Some("uncommon") => page.look.unsaved,
                _ => page.look.text,
            };
            let editable = stem.get("editable").and_then(Value::as_bool) == Some(true) && !open.glyph.info.locked;
            let Some(index) = index.filter(|_| editable) else {
                number(ui, page, rect, &words, color, false);
                continue;
            };
            let response = ui.interact(rect, ui.scope_id().with(("stem", index)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Text);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, fill!("Stem {width}", width = words).shown()));
            number(ui, page, rect, &words, color, response.hovered());
            if response.clicked() {
                self.typed = Some(Typed {
                    of: of.clone(),
                    stem: index,
                    edges: edges(stem),
                    was: words.clone(),
                    text: words.clone(),
                    begins: true,
                    marked: false,
                });
                place = Some((rect, index));
                ui.ctx().request_repaint();
            }
            if let Some(near) = stem.get("nearest").and_then(Value::as_f64) {
                response.on_hover_text(fill!("Font Info has a stem of {width}", width = trimmed(near, 1)).shown());
            }
        }
        for counter in list("counters") {
            let (Some(from), Some(to), Some(width)) =
                (pair(counter.get("from")), pair(counter.get("to")), counter.get("width").and_then(Value::as_f64))
            else {
                continue;
            };
            let (from, to) = (open.at(from.0, from.1), open.at(to.0, to.1));
            let words = trimmed(width, 1);
            let Some(rect) = free(ui, &words, from.lerp(to, 0.5), (to - from).normalized().rot90(), &mut taken) else { continue };
            // The line runs where its number stands.
            let moved = rect.center() - from.lerp(to, 0.5);
            ui.painter().line_segment([from + moved, to + moved], Stroke::new(1.0, page.look.dot));
            number(ui, page, rect, &words, page.look.quiet, false);
        }
        match (place, self.typed.take()) {
            (Some((rect, _)), Some(typed)) => self.write(ui, page, rect, typed),
            // The outline was changed: the number was for a stem that isn't there any more.
            (None, Some(typed)) if typed.of == of && typed.text.trim() != typed.was => {
                glyphcraft_kit::give();
                cx.say(format!("“{}” was changed meanwhile: what you typed was left out.", open.glyph.name));
                false
            }
            // Another letter is open.
            _ => false,
        }
    }

    /// The field in the place of the number: ↑ and ↓ change it, Return or a click elsewhere enters it, Esc leaves it.
    fn write(&mut self, ui: &mut Ui, page: &Page<'_>, rect: Rect, mut typed: Typed) -> bool {
        let look = &page.look;
        let escape = fresh(ui) && field_escape(ui);
        let enter = fresh(ui) && ui.input(|input| input.key_pressed(Key::Enter));
        let rect = Rect::from_center_size(rect.center(), vec2(52.0, size::control()));
        let field = egui::TextEdit::singleline(&mut typed.text)
            .id(egui::Id::unique("canvas.stem"))
            .font(FontId::proportional(size::WORDS))
            .background_color(look.paper)
            .text_color(look.text)
            .align(Align2::CENTER_CENTER)
            .char_limit(8);
        let field = ui.put(rect, field);
        holds_for(&field, typed.of.get("glyph").and_then(Value::as_str).unwrap_or_default());
        if !fresh(ui) {
            self.typed = Some(typed);
            return true;
        }
        if typed.begins && !escape && !enter {
            typed.begins = !has_keys(&field);
            if typed.begins {
                field.request_focus();
                if !std::mem::replace(&mut typed.marked, true) {
                    crate::naming::mark(ui, field.id, 0, typed.text.chars().count());
                }
                ui.ctx().request_repaint();
            }
            self.typed = Some(typed);
            return true;
        }
        let (up, down, large, pressed, at) = ui.input(|input| {
            let key = |key| input.key_pressed(key);
            (key(Key::ArrowUp), key(Key::ArrowDown), input.modifiers.shift, input.pointer.any_pressed(), input.pointer.interact_pos())
        });
        let now = typed.text.trim().parse::<f64>().ok().filter(|now| now.is_finite() && *now >= 1.0);
        if let Some(now) = now.filter(|_| up != down) {
            let by = if large { 10.0 } else { 1.0 };
            typed.text = trimmed((if up { now + by } else { now - by }).max(1.0), 1);
        }
        let elsewhere = pressed && at.is_none_or(|at| !rect.contains(at));
        if !(escape || enter || elsewhere || field.lost_focus()) {
            self.typed = Some(typed);
            return true;
        }
        field.surrender_focus();
        glyphcraft_kit::give();
        if let Some(width) = now.filter(|_| !escape && typed.text.trim() != typed.was) {
            let mut params = typed.of;
            if let Some(map) = params.as_object_mut() {
                map.extend([("stem".to_owned(), json!(typed.stem)), ("width".to_owned(), json!(width))]);
            }
            page.cx.run("autometer.setStemWidth", params);
        }
        true
    }
}

/// The room of every node, which no number may cover.
fn nodes(open: &Open<'_>) -> Vec<Rect> {
    let paths = open.layer.shapes.iter().filter_map(|shape| if let Shape::Path(path) = shape { Some(path) } else { None });
    let points = paths.flat_map(|path| path.nodes.iter().map(|node| open.at(node.x, node.y)));
    points.map(|at| Rect::from_center_size(at, Vec2::splat(2.0 * NODE))).collect()
}

/// A free place for a number at `at`, or a little further `along` its stem.
fn free(ui: &Ui, words: &str, at: Pos2, along: Vec2, taken: &mut Vec<Rect>) -> Option<Rect> {
    let wide = ui.painter().layout_no_wrap(words.to_owned(), FontId::proportional(size::SMALL), Color32::BLACK).size();
    let along = if along.is_finite() { along } else { Vec2::Y };
    let rect = STEPS
        .iter()
        .map(|step| Rect::from_center_size(at + along * *step, wide + vec2(8.0, 2.0)))
        .find(|rect| !taken.iter().any(|other| other.intersects(*rect)))?;
    taken.push(rect);
    Some(rect)
}

fn number(ui: &Ui, page: &Page<'_>, rect: Rect, words: &str, color: Color32, over: bool) {
    let rim = if over { page.look.hold } else { page.look.line };
    ui.painter().rect(rect, 3.0, page.look.paper, Stroke::new(1.0, rim), egui::StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, words, FontId::proportional(size::SMALL), color);
}
