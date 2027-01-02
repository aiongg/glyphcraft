//! The values of styles in the window Checks: each style by its name, a word set in it, and its value.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use egui::{FontId, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{Typed, field_in_place, words, words_in};
use glyphcraft_kit::engine::model::{Font, Instance};
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Cx, Look, Value, gap, json, size, unsorted};
use glyphcraft_widgets::blocks::Sample;
use glyphcraft_widgets::{Asked, sample_word};

use super::Deed;
use super::found::{Kind, Shows, StyleValue};

pub const ROW: f32 = 60.0;
const WORD: &str = "Hamburgefonts";
/// The em of the word, and the room of the name and of the value.
const EM: f32 = 33.0;
const NAME: f32 = 120.0;
const FIELD: f32 = 74.0;

/// One row.
pub struct Row<'a> {
    pub value: &'a StyleValue,
    /// The unit it is, for a value that is wrong.
    pub unit: Option<usize>,
    /// Which of the fields it is, where the check compares several.
    pub field: Option<&'a str>,
}

/// The rows of a kind: the styles in the order of the font, one field after the other.
pub fn rows<'a>(kind: &'a Kind, units: &[usize]) -> Vec<Row<'a>> {
    let wrong = units.iter().filter_map(|at| match &kind.units.get(*at)?.shows {
        Shows::Style(value) => Some(Row { value, unit: Some(*at), field: None }),
        _ => None,
    });
    let mut rows: Vec<Row<'a>> = wrong.collect();
    if rows.is_empty() {
        return rows;
    }
    rows.extend(kind.right.iter().map(|value| Row { value, unit: None, field: None }));
    let mut fields: Vec<&str> = Vec::new();
    for row in &rows {
        if !fields.contains(&row.value.field.as_str()) {
            fields.push(&row.value.field);
        }
    }
    rows.sort_by_key(|row| (fields.iter().position(|field| *field == row.value.field), row.value.instance.unwrap_or(usize::MAX)));
    if fields.len() > 1 {
        for row in &mut rows {
            row.field = Some(&row.value.field);
        }
    }
    rows
}

#[derive(Default)]
struct Word {
    asked: Asked,
    from: Option<Rc<Value>>,
    word: Option<Sample>,
}

#[derive(Default)]
pub struct Values {
    /// The state of the font the glyphs of the word were looked up in.
    of: Option<u64>,
    glyphs: Vec<String>,
    /// The word in each instance, by its place.
    words: HashMap<usize, Word>,
    /// The field that is typed in, and what stands in it.
    typing: Option<(String, String)>,
}

fn location(font: &Font, instance: &Instance) -> BTreeMap<String, f64> {
    font.axes.iter().map(|axis| axis.tag.to_string()).zip(instance.location.in_order(&font.axes).iter().copied()).collect()
}

/// The value the font has for a style now, where it is one of its parameters.
fn own(font: &Font, value: &StyleValue) -> Option<f64> {
    let own = font.instances.get(value.instance?)?.params.get_spelled(value.param.as_deref()?)?;
    own.as_num().map(|number| number.as_f64()).or_else(|| own.as_str()?.trim().parse().ok()).filter(|value| value.is_finite())
}

impl Values {
    fn look_up(&mut self, font: &Font, revision: u64) {
        if self.of == Some(revision) {
            return;
        }
        self.of = Some(revision);
        let all: Option<Vec<String>> = WORD.chars().map(|letter| Some(font.encoded_glyph(u32::from(letter))?.name.to_string())).collect();
        self.glyphs = all.unwrap_or_else(|| sample_word::names(font));
    }

    fn word(&mut self, ui: &Ui, cx: &Cx<'_>, font: &Font, at: usize) -> Option<&Sample> {
        let instance = font.instances.get(at)?;
        let own = self.words.entry(at).or_default();
        let asked = json!({ "glyphs": self.glyphs, "location": location(font, instance) });
        if let Some(answer) = own.asked.get(ui, cx, "font.glyphOutlines", &asked)
            && !own.from.as_ref().is_some_and(|from| Rc::ptr_eq(from, &answer.value))
        {
            own.word = Some(sample_word::read(&self.glyphs, font.units_per_em, &answer)).filter(|word| !word.letters.is_empty());
            own.from = Some(answer.value);
        }
        own.word.as_ref()
    }

    /// One row in `rect`; `pale` for one that is ignored.
    pub fn row(&mut self, ui: &mut Ui, cx: &Cx<'_>, rect: Rect, kind: &Kind, row: &Row<'_>, pale: bool, deeds: &mut Vec<Deed>) {
        let (Some(doc), look) = (cx.doc(), Look::of(ui)) else { return };
        let font = &*doc.font;
        self.look_up(font, doc.revision);
        let one = row.value;
        let faint = |color: egui::Color32| if pale { color.gamma_multiply(super::places::PALE) } else { color };
        let written = |color: egui::Color32| if pale { look.quiet } else { color };
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());

        let now = own(font, one).unwrap_or(one.value);
        // A style held against others is right with their value, any other one is wrong until its value is another.
        let bad = row.unit.is_some() && if kind.right.is_empty() { now == one.value } else { now != one.expected };

        let name = rect.with_max_x(rect.left() + NAME);
        match row.field {
            Some(field) => {
                let (top, low) = name.split_top_bottom_at_fraction(0.5);
                words_in(
                    ui,
                    top.with_max_y(top.bottom() - 1.0),
                    unsorted(&one.style),
                    FontId::proportional(size::WORDS),
                    written(look.text),
                    egui::Align2::LEFT_BOTTOM,
                );
                words_in(ui, low.with_min_y(low.top() + 1.0), unsorted(field), FontId::proportional(size::SMALL), look.quiet, egui::Align2::LEFT_TOP);
            }
            None => words(ui, name, unsorted(&one.style), written(look.text)),
        }

        let field = Rect::from_center_size(pos2(rect.right() - FIELD / 2.0, rect.center().y), vec2(FIELD, size::control()));
        let room = Rect::from_min_max(pos2(name.right(), rect.top()), pos2(field.left() - gap::m(), rect.bottom()));
        if let Some(word) = one.instance.and_then(|at| self.word(ui, cx, font, at)) {
            let scale = (f64::from(EM) / word.em).min(f64::from(room.width() - 6.0) / word.width.max(1.0)).max(0.0) as f32;
            let foot = room.center().y + EM * 0.2;
            for (x, path) in &word.letters {
                fill(ui.painter(), path, pos2(room.left() + 3.0 + *x as f32 * scale, foot), scale, faint(look.ink));
            }
            let across = egui::Rangef::new(room.left(), room.left() + 6.0 + word.width as f32 * scale);
            // The line itself, as thick or as low as the style has it.
            match one.field.as_str() {
                "underlineThickness" => {
                    let thick = (now as f32 * scale).clamp(0.5, 12.0);
                    ui.painter().hline(across, foot + 11.0 + thick / 2.0, Stroke::new(thick, faint(look.ink)));
                }
                "underlinePosition" => {
                    let low = (-now as f32 * scale).clamp(0.0, rect.bottom() - foot - 2.0);
                    ui.painter().hline(across, foot + low, Stroke::new(1.5, faint(look.ink)));
                }
                _ => {}
            }
        }

        let key = format!("{} {} {}", kind.check, one.field, one.style);
        let shown = now.to_string();
        let ink = written(if bad { look.bad } else { look.text });
        let Some((instance, param)) = one.instance.zip(one.param.clone()) else {
            let response = ui.interact(rect, ui.scope_id().with(&key), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{} {shown}", one.style)));
            if response.has_focus() {
                super::left::ring(ui, rect);
            }
            words(ui, field.shrink2(vec2(9.0, 0.0)), unsorted(&shown), ink);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                deeds.push(Deed::Exports);
            }
            return;
        };
        if let Some((_, typed)) = self.typing.as_mut().filter(|typing| typing.0 == key) {
            let Some(ended) = field_in_place(ui, field, unsorted(&one.style), typed) else { return };
            let value = typed.trim().replace(',', ".").parse::<f64>().ok().filter(|value| value.is_finite() && *value != now);
            self.typing = None;
            if let Some(value) = value.filter(|_| ended != Typed::Left) {
                deeds.push(Deed::Value { instance, param, value });
            }
            return;
        }
        let response = ui.interact(field, ui.scope_id().with(&key), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, format!("{} {shown}", one.style)));
        ui.painter().rect(field, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        words(ui, field.shrink2(vec2(9.0, 0.0)), unsorted(&shown), ink);
        // Tab goes from field to field, and each takes what is typed at once.
        if response.clicked() || response.gained_focus() {
            self.typing = Some((key, shown));
            ui.ctx().request_repaint();
        }
        response.on_hover_cursor(egui::CursorIcon::Text);
    }
}
