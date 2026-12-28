//! The page of a variable font: its file name, the default and the masters that are left out, and the styles it names.

use egui::{Align, Align2, FontId, Layout, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{check, check_box, pick, words, words_in};
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Look, Value, gap, json, size};
use glyphcraft_widgets::Answer;
use glyphcraft_widgets::blocks::{MapMaster, drawn_word, master_map, range_line};

use crate::exports::{Exports, is_static, places_of, rule, set_into, setting_of};
use crate::page::{self, Word};
use crate::sheet::{Hand, Row, batch};

const NAME: f32 = 118.0;
const MENU: f32 = 190.0;
const STYLE: f32 = 30.0;

/// The column and row of each master in the map: by the places on the first two axes, else as they come.
fn cells(font: &Font) -> Vec<(usize, usize)> {
    let values = |axis: usize| {
        let mut all: Vec<f64> = font.masters.iter().map(|master| master.location.design(&font.axes, axis)).collect();
        all.sort_by(f64::total_cmp);
        all.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
        all
    };
    if font.axes.len() >= 2 {
        let (across, down) = (values(0), values(1));
        let place = |all: &[f64], value: f64| all.iter().position(|one| (one - value).abs() < 1e-6).unwrap_or(0);
        let cells: Vec<(usize, usize)> = font
            .masters
            .iter()
            .map(|master| (place(&across, master.location.design(&font.axes, 0)), place(&down, master.location.design(&font.axes, 1))))
            .collect();
        let mut seen = cells.clone();
        seen.sort_unstable();
        seen.dedup();
        if seen.len() == cells.len() && across.len() <= 5 {
            return cells;
        }
    }
    let mut order: Vec<usize> = (0..font.masters.len()).collect();
    let place = |at: usize| font.masters.get(at).map_or(0.0, |master| master.location.design(&font.axes, 0));
    order.sort_by(|a, b| place(*a).total_cmp(&place(*b)));
    let columns = if font.masters.len() <= 5 { font.masters.len().max(1) } else { 4 };
    let mut cells = vec![(0, 0); font.masters.len()];
    for (seat, at) in order.into_iter().enumerate() {
        if let Some(cell) = cells.get_mut(at) {
            *cell = (seat % columns, seat / columns);
        }
    }
    cells
}

impl Exports {
    pub fn variable_page(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, font: &Font) {
        let (Some(doc), Some(origin)) = (cx.doc(), axes::origin(font)) else { return };
        let at = places_of(of);
        let Some((&first, one)) = at.first().and_then(|first| Some((first, font.instances.get(*first)?))) else { return };
        let settings = self.settings.get(ui, cx, "font.instance.variableFontSettings", &json!({}));
        let setting = setting_of(settings.as_deref(), first);
        let stem = setting.and_then(|setting| setting.get("stem")?.as_str()).unwrap_or(&one.name);
        let draw = |ui: &Ui, place: Rect| {
            let word = Word::set(font, &origin.id, stem);
            let em = f32::from(font.units_per_em.max(1));
            let scale = (place.height() / (em * 1.25)).min(place.width() / word.width.max(1.0) as f32);
            let drawn = stem.chars().filter_map(|letter| font.encoded_glyph(u32::from(letter)));
            if drawn.into_iter().any(|glyph| cx.letters.outline(doc, &glyph.name, &origin.id).is_some_and(|path| !path.elements().is_empty())) {
                word.paint(ui.painter(), cx, doc, &origin.id, pos2(place.left(), place.top() + place.height() * 0.75), scale, Look::of(ui).text);
            } else {
                words_in(ui, place, stem, FontId::proportional(24.0), Look::of(ui).text, Align2::LEFT_CENTER);
            }
        };
        let width = ui.available_width();
        if let Some(name) = self.name_box(ui, of, "File Name", stem, width, &draw) {
            hand.run(cx, "font.instance.editVariableFontSetting", json!({"instance": first, "fileName": name}));
        }
        let on = Row::find(answer, "general", "exports").and_then(Row::value).and_then(Value::as_bool).unwrap_or(false);
        ui.add_space(gap::S);
        if let Some(on) = check(ui, "Export This Font", on) {
            hand.run(cx, "font.instance.set", json!({"instances": of, "active": on}));
        }

        let listed = setting.and_then(|setting| setting.get("masters")?.as_array()).map(Vec::as_slice).unwrap_or_default();
        let is_on = |id: &str| {
            let named = listed.iter().find(|master| master.get("id").and_then(Value::as_str) == Some(id));
            named.and_then(|master| master.get("on")?.as_bool()).unwrap_or(true)
        };
        let used: Vec<bool> = font.masters.iter().map(|master| is_on(&master.id) || master.id == origin.id).collect();
        let count = used.iter().filter(|used| **used).count();
        rule(ui);
        page::heading(ui, "Masters", |ui| {
            let (place, _) = ui.allocate_exact_size(vec2(32.0, size::CONTROL), Sense::hover());
            words_in(ui, place, &count.to_string(), FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::RIGHT_CENTER);
        });
        let cells = cells(font);
        let columns = cells.iter().map(|cell| cell.0).max().map_or(1, |most| most.saturating_add(1));
        let map_wide = 46.0 * columns as f32 + 2.0 * gap::S;
        let beside = ui.available_width() >= NAME + MENU + map_wide + gap::M;
        let ranges = |ui: &mut Ui| {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), size::CONTROL), Layout::left_to_right(Align::Center), |ui| {
                let (place, _) = ui.allocate_exact_size(vec2(NAME, size::CONTROL), Sense::hover());
                words(ui, place, "Default", Look::of(ui).text);
                let names: Vec<String> = font.masters.iter().map(|master| font.master_name(master).to_owned()).collect();
                let now = font.masters.iter().position(|master| master.id == origin.id).unwrap_or(0);
                if let Some(master) = pick(ui, "Default", now, &names, MENU).filter(|to| *to != now).and_then(|to| font.masters.get(to)) {
                    let set = json!({"scope": "font", "name": axes::ORIGIN, "value": master.id, "addMissing": true});
                    let mut steps = vec![("font.customParameters.set", set)];
                    // The default takes part in every variable font.
                    if !is_on(&master.id) {
                        let ids: Vec<&str> = font.masters.iter().filter(|m| is_on(&m.id) || m.id == master.id).map(|m| m.id.as_str()).collect();
                        steps.push(("font.instance.editVariableFontSetting", json!({"instance": first, "masters": ids})));
                    }
                    hand.work(cx, move |session| batch(session, "Default Master", steps));
                }
            });
            ui.add_space(gap::S);
            for (axis, described) in font.axes.iter().enumerate() {
                let mapping = axes::mapping(font, axis);
                let value = |master: &glyphcraft_kit::engine::model::Master| mapping.to_user(master.location.design(&font.axes, axis));
                let kept = font.masters.iter().zip(&used).filter(|(_, used)| **used).map(|(master, _)| value(master));
                let (low, high) = kept.filter(|value| value.is_finite()).fold((f64::MAX, f64::MIN), |(low, high), v| (low.min(v), high.max(v)));
                if low > high {
                    continue;
                }
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::left_to_right(Align::Min), |ui| {
                    let (place, _) = ui.allocate_exact_size(vec2(NAME, 22.0), Sense::hover());
                    words(ui, place, &described.name, Look::of(ui).text);
                    let width = (ui.available_width() - gap::S).max(40.0);
                    range_line(ui, &described.name, width, low, value(origin), high);
                });
            }
        };
        let map = |ui: &mut Ui| {
            let shown: Vec<MapMaster<'_>> = font
                .masters
                .iter()
                .zip(&cells)
                .zip(&used)
                .map(|((master, &(column, row)), used)| MapMaster {
                    name: font.master_name(master),
                    column,
                    row,
                    default: master.id == origin.id,
                    left_out: !used,
                })
                .collect();
            let letter = |painter: &egui::Painter, at: usize, place: Rect, ink: egui::Color32| {
                let Some(master) = font.masters.get(at) else { return };
                if let Some(glyph) = page::letter_for(cx, doc, &master.id, "n") {
                    cx.letters.paint_in(painter, doc, glyph, &master.id, place, ink);
                }
            };
            if let Some(clicked) = master_map(ui, &shown, &letter) {
                let ids: Vec<&str> = font
                    .masters
                    .iter()
                    .zip(&used)
                    .enumerate()
                    .filter(|(at, (_, used))| (*at == clicked) != **used)
                    .map(|(_, (master, _))| master.id.as_str())
                    .collect();
                let steps: Vec<(&str, Value)> =
                    at.iter().map(|at| ("font.instance.editVariableFontSetting", json!({"instance": at, "masters": ids}))).collect();
                hand.work(cx, move |session| batch(session, "Masters of the Variable Font", steps));
            }
        };
        if beside {
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                let left = (ui.available_width() - map_wide - gap::M).max(1.0);
                ui.allocate_ui_with_layout(vec2(left, 0.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(left);
                    ranges(ui);
                });
                map(ui);
            });
        } else {
            ranges(ui);
            map(ui);
        }
        self.styles(ui, cx, hand, font);
    }

    /// A box for each style: whether the variable fonts name it.
    fn styles(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, font: &Font) {
        let shapes = self.letters.get(ui, cx, font);
        let styles: Vec<usize> = (0..font.instances.len()).filter(|at| font.instances.get(*at).is_some_and(is_static)).collect();
        if styles.is_empty() {
            return;
        }
        let named = styles.iter().filter(|at| font.instances.get(**at).is_some_and(|one| one.is_named_in_variable_fonts())).count();
        rule(ui);
        page::heading(ui, "Styles", |ui| {
            let (place, _) = ui.allocate_exact_size(vec2(32.0, size::CONTROL), Sense::hover());
            words_in(ui, place, &named.to_string(), FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::RIGHT_CENTER);
        });
        let columns = if ui.available_width() >= 420.0 { 3 } else { 2 };
        let wide = (ui.available_width() / columns as f32).floor();
        for row in styles.chunks(columns) {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), STYLE), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for &at in row {
                    let Some(one) = font.instances.get(at) else { continue };
                    ui.allocate_ui_with_layout(vec2(wide, STYLE), Layout::left_to_right(Align::Center), |ui| {
                        ui.set_width(wide);
                        ui.spacing_mut().item_spacing.x = gap::S;
                        if let Some(on) = check_box(ui, &one.name, one.is_named_in_variable_fonts()) {
                            set_into(cx, hand, vec![at], None, Some(on));
                        }
                        let (place, _) = ui.allocate_exact_size(vec2((wide - 36.0).max(1.0), STYLE), Sense::hover());
                        let shapes = shapes.borrow();
                        let word = shapes.word(font, at, &one.name);
                        if word.is_empty() {
                            words(ui, place, &one.name, Look::of(ui).text);
                        } else {
                            drawn_word(ui.painter(), place, font.units_per_em, &word, Look::of(ui).text);
                        }
                    });
                }
            });
        }
    }
}
