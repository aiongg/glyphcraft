//! The page of a variable font: its file name, the default and the masters that are left out, and the styles it names.

use egui::{Align, Align2, FontId, Layout, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{check, check_box, pick, words, words_in};
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Look, Value, all_own, gap, json, own, size, way};
use glyphcraft_widgets::Answer;
use glyphcraft_widgets::blocks::{DefaultMaster, default_map, drawn_word, drawn_word_width, range_line};

use crate::exports::{Exports, at_start, is_static, places_of, rule, set_into, setting_of};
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

/// What a page of a variable font is about.
#[derive(Clone, Copy)]
pub enum Source<'a> {
    /// Entries of the font.
    Entry { answer: &'a Answer, of: &'a Value },
    /// The variable font the export makes by itself, by its place in the settings. The first change that concerns it
    /// makes the entry.
    Implied(usize),
}

/// The command that changes a variable font: of an entry, or of the export's own one.
const EDIT: &str = "font.instance.editVariableFontSetting";

impl Exports {
    pub fn variable_page(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, source: Source<'_>, font: &Font) {
        let (Some(doc), Some(origin)) = (cx.doc(), axes::origin(font)) else { return };
        let (at, key) = match &source {
            Source::Entry { of, .. } => (places_of(of), (*of).clone()),
            Source::Implied(setting) => (Vec::new(), json!({"implied": setting})),
        };
        let first = at.first().copied();
        let one = first.and_then(|first| font.instances.get(first));
        let settings = self.settings.get(ui, cx, "font.instance.variableFontSettings", &json!({}));
        let setting = match source {
            Source::Entry { .. } => first.and_then(|first| setting_of(settings.as_deref(), first)),
            Source::Implied(setting) => settings.as_deref().and_then(|all| all.get("settings")?.get(setting)),
        };
        // The parameters that say which variable font an edit is for.
        let target = |mut params: Value| {
            let (name, value) = match source {
                Source::Entry { .. } => ("instance", json!(first)),
                Source::Implied(setting) => ("setting", json!(setting)),
            };
            if let Some(params) = params.as_object_mut() {
                params.insert(name.to_owned(), value);
            }
            params
        };
        let stem = setting.and_then(|setting| setting.get("stem")?.as_str()).or(one.map(|one| one.name.as_str())).unwrap_or_default();
        let draw = |ui: &Ui, place: Rect| {
            let word = Word::set(font, &origin.id, stem);
            let em = f32::from(font.units_per_em.max(1));
            let scale = (place.height() / (em * 1.25)).min(place.width() / word.width.max(1.0) as f32);
            let drawn = stem.chars().filter_map(|letter| font.encoded_glyph(u32::from(letter)));
            if drawn.into_iter().any(|glyph| cx.letters.outline(doc, &glyph.name, &origin.id).is_some_and(|path| !path.elements().is_empty())) {
                let left = at_start(place, word.width as f32 * scale).left();
                word.paint(ui.painter(), cx, doc, &origin.id, pos2(left, place.top() + place.height() * 0.75), scale, Look::of(ui).text);
            } else {
                words_in(ui, place, own(stem), FontId::proportional(24.0), Look::of(ui).text, Align2::LEFT_CENTER);
            }
        };
        let width = ui.available_width();
        if let Some(name) = self.name_box(ui, &key, "File Name", stem, width, &draw) {
            match source {
                Source::Entry { .. } => hand.run(cx, EDIT, target(json!({"fileName": name}))),
                Source::Implied(_) => self.add(cx, hand, EDIT, target(json!({"fileName": name}))),
            }
        }
        if let Source::Entry { answer, of } = source {
            let on = Row::find(answer, "general", "exports").and_then(Row::value).and_then(Value::as_bool).unwrap_or(false);
            ui.add_space(gap::s());
            if let Some(on) = check(ui, "Export This Font", on) {
                hand.run(cx, "font.instance.set", json!({"instances": of, "active": on}));
            }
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
            let (place, _) = ui.allocate_exact_size(vec2(32.0, size::control()), Sense::hover());
            words_in(ui, place, own(count.to_string()), FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::RIGHT_CENTER);
        });
        let cells = cells(font);
        let columns = cells.iter().map(|cell| cell.0).max().map_or(1, |most| most.saturating_add(1));
        let map_wide = 46.0 * columns as f32 + 2.0 * gap::s();
        let beside = ui.available_width() >= NAME + MENU + map_wide + gap::m();
        let ranges = |ui: &mut Ui| {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), way::from_start(Align::Center), |ui| {
                let (place, _) = ui.allocate_exact_size(vec2(NAME, size::control()), Sense::hover());
                words(ui, place, "Default", Look::of(ui).text);
                let names: Vec<String> = font.masters.iter().map(|master| font.master_name(master).to_owned()).collect();
                let now = font.masters.iter().position(|master| master.id == origin.id).unwrap_or(0);
                if let Some(master) = pick(ui, "Default", now, &all_own(&names), MENU).filter(|to| *to != now).and_then(|to| font.masters.get(to)) {
                    let set = json!({"scope": "font", "name": axes::ORIGIN, "value": master.id, "addMissing": true});
                    let mut steps = vec![("font.customParameters.set", set)];
                    // The default takes part in every variable font.
                    if !is_on(&master.id) {
                        let ids: Vec<&str> = font.masters.iter().filter(|m| is_on(&m.id) || m.id == master.id).map(|m| m.id.as_str()).collect();
                        steps.push((EDIT, target(json!({"masters": ids}))));
                    }
                    hand.work(cx, move |session| batch(session, "Default Master", steps));
                }
            });
            ui.add_space(gap::s());
            for (axis, described) in font.axes.iter().enumerate() {
                let mapping = axes::mapping(font, axis);
                let value = |master: &glyphcraft_kit::engine::model::Master| mapping.to_user(master.location.design(&font.axes, axis));
                let kept = font.masters.iter().zip(&used).filter(|(_, used)| **used).map(|(master, _)| value(master));
                let (low, high) = kept.filter(|value| value.is_finite()).fold((f64::MAX, f64::MIN), |(low, high), v| (low.min(v), high.max(v)));
                if low > high {
                    continue;
                }
                ui.allocate_ui_with_layout(vec2(ui.available_width(), size::row(34.0)), way::from_start(Align::Min), |ui| {
                    let (place, _) = ui.allocate_exact_size(vec2(NAME, 22.0), Sense::hover());
                    words(ui, place, own(&described.name), Look::of(ui).text);
                    let width = (ui.available_width() - gap::s()).max(40.0);
                    range_line(ui, &described.name, width, low, value(origin), high, described.tag == "opsz");
                });
            }
        };
        let map = |ui: &mut Ui| {
            let shown: Vec<DefaultMaster<'_>> = font
                .masters
                .iter()
                .zip(&cells)
                .zip(&used)
                .map(|((master, &(column, row)), used)| DefaultMaster {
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
            if let Some(clicked) = default_map(ui, &shown, &letter) {
                let ids: Vec<&str> = font
                    .masters
                    .iter()
                    .zip(&used)
                    .enumerate()
                    .filter(|(at, (_, used))| (*at == clicked) != **used)
                    .map(|(_, (master, _))| master.id.as_str())
                    .collect();
                if let Source::Implied(_) = source {
                    self.add(cx, hand, EDIT, target(json!({"masters": ids})));
                } else {
                    let steps: Vec<(&str, Value)> = at.iter().map(|at| (EDIT, json!({"instance": at, "masters": ids}))).collect();
                    hand.work(cx, move |session| batch(session, "Masters of the Variable Font", steps));
                }
            }
        };
        if beside {
            ui.with_layout(way::from_start(Align::Min), |ui| {
                let left = (ui.available_width() - map_wide - gap::m()).max(1.0);
                ui.allocate_ui_with_layout(vec2(left, 0.0), way::layout(Layout::top_down(Align::Min)), |ui| {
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
        page::heading(ui, "Instances", |ui| {
            let (place, _) = ui.allocate_exact_size(vec2(32.0, size::control()), Sense::hover());
            words_in(ui, place, own(named.to_string()), FontId::proportional(size::WORDS), Look::of(ui).quiet, Align2::RIGHT_CENTER);
        });
        let columns = if ui.available_width() >= 420.0 { 3 } else { 2 };
        let wide = (ui.available_width() / columns as f32).floor();
        for row in styles.chunks(columns) {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), STYLE), way::from_start(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for &at in row {
                    let Some(one) = font.instances.get(at) else { continue };
                    ui.allocate_ui_with_layout(vec2(wide, STYLE), way::from_start(Align::Center), |ui| {
                        ui.set_width(wide);
                        ui.spacing_mut().item_spacing.x = gap::s();
                        if let Some(on) = check_box(ui, own(&one.name), one.is_named_in_variable_fonts()) {
                            set_into(cx, hand, vec![at], None, Some(on));
                        }
                        let (place, _) = ui.allocate_exact_size(vec2((wide - 36.0).max(1.0), STYLE), Sense::hover());
                        let shapes = shapes.borrow();
                        let word = shapes.word(font, at, &one.name);
                        if word.is_empty() {
                            words(ui, place, own(&one.name), Look::of(ui).text);
                        } else {
                            let wide = drawn_word_width(place.height(), font.units_per_em, &word);
                            drawn_word(ui.painter(), at_start(place, wide), font.units_per_em, &word, Look::of(ui).text);
                        }
                    });
                }
            });
        }
    }
}
