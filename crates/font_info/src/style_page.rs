//! The page of a style: its name, the fonts it goes into, its place on the axes and what font menus say of it.

use egui::{Align, Align2, FontId, Layout, Rect, Sense, Ui, vec2};
use glyphcraft_kit::controls::{button, check, icon_button, longer, pick, words, words_in};
use glyphcraft_kit::engine::fontinfo::warnings::family_of;
use glyphcraft_kit::engine::model::{Font, Instance, axes};
use glyphcraft_kit::{Cx, Label, Look, Now, Value, fill, gap, json, own, size, t, told_as, way};
use glyphcraft_widgets::Answer;
use glyphcraft_widgets::blocks::{FamilyPlace, PositionLine, Spread, drawn_word, drawn_word_width, four_places, four_places_wide, warning};
use glyphcraft_widgets::fields::{Combo, Num, SEVERAL};
use glyphcraft_widgets::form::warn;

use crate::exports::{
    Exports, STYLE_NAMES, WEIGHTS, WIDTHS, at_start, class_of, external, external_off, is_static, pale_letter, place_of, places_of, rule,
    set_external, set_into, weight_of, weight_words,
};
use crate::masters::{FIELD, LOCATION, rounded};
use crate::page;
use crate::sheet::{Hand, Row, batch, tell};

/// The column of the names of the fields, and how wide the menus are.
const NAME: f32 = 118.0;
const MENU: f32 = 190.0;

/// The base of the small family a style belongs to: the style it is linked to, or itself.
fn base(one: &Instance) -> &str {
    if one.is_bold || one.is_italic { one.link_style.as_deref().filter(|base| !base.is_empty()).unwrap_or("Regular") } else { &one.name }
}

fn name_column<'l>(ui: &mut Ui, name: impl Into<Label<'l>>) {
    let (place, _) = ui.allocate_exact_size(vec2(NAME, size::control()), Sense::hover());
    words(ui, place, name, Look::of(ui).text);
}

fn line(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), size::control()), way::from_start(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::s();
        add(ui);
    });
}

impl Exports {
    #[expect(clippy::too_many_arguments, reason = "what a page is given")]
    pub fn style_page(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, font: &Font, chosen: &[&Instance]) {
        let at = places_of(of);
        let Some((&first_at, &first)) = at.first().zip(chosen.first()) else { return };
        let styles = chosen.iter().all(|one| is_static(one));
        let shapes = self.letters.get(ui, cx, font);
        let name = Row::find(answer, "general", "name");
        let shown = name.filter(|name| !name.is("mixed")).map_or(t(SEVERAL), |_| first.name.as_str());
        let mut speak = false;
        let more = Row::find(answer, "general", STYLE_NAMES);
        line(ui, |ui| {
            let width = (ui.available_width() - size::control() - gap::s()).max(1.0);
            let draw = |ui: &Ui, place: Rect| {
                let shapes = shapes.borrow();
                let word = shapes.word(font, first_at, shown);
                if at.len() > 1 || word.is_empty() {
                    words_in(ui, place, own(shown), FontId::proportional(24.0), Look::of(ui).text, Align2::LEFT_CENTER);
                } else {
                    let wide = drawn_word_width(place.height(), font.units_per_em, &word);
                    drawn_word(ui.painter(), at_start(place, wide), font.units_per_em, &word, Look::of(ui).text);
                }
            };
            if let Some(typed) = self.name_box(ui, of, "Style Name", shown, width, &draw)
                && let Some(name) = name
            {
                self.sheet.edit(cx, hand, &answer.asked, name, &json!({"kind": "value", "value": typed}));
            }
            let row = ui.max_rect();
            if more.is_some() && page::in_hand(ui, row) {
                speak = icon_button(ui, "language", "Add a language", true);
            }
        });
        if let Some(more) = more {
            if speak {
                let taken = more.languages().iter().map(|(tag, _)| (*tag).to_owned()).collect();
                self.sheet.add_language(ui, &answer.asked, more.key(), taken, first.name.clone());
            }
            self.sheet.language_rows(ui, cx, hand, &answer.asked, more);
        }
        if let Some(twice) = crate::exports::same_name(font, &at) {
            warn(ui, &format!("Another export is called {twice}, too."));
        }
        if !styles {
            return;
        }
        ui.add_space(gap::s());
        line(ui, |ui| {
            let fixed = chosen.iter().all(|one| one.makes_static_font());
            if let Some(on) = check(ui, "In the static fonts", fixed) {
                set_into(cx, hand, at.clone(), Some(on), None);
            }
            if !font.axes.is_empty() {
                ui.add_space(gap::m());
                let variable = chosen.iter().all(|one| one.is_named_in_variable_fonts());
                if let Some(on) = check(ui, "In the variable font", variable) {
                    set_into(cx, hand, at.clone(), None, Some(on));
                }
            }
        });
        if !font.axes.is_empty() {
            self.position(ui, cx, hand, answer, of, font, chosen);
        }
        self.menus(ui, cx, hand, answer, of, font, chosen);
    }

    #[expect(clippy::too_many_arguments, reason = "what a page is given")]
    fn position(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, font: &Font, chosen: &[&Instance]) {
        let at = places_of(of);
        let shapes = self.letters.get(ui, cx, font);
        rule(ui);
        page::heading(ui, "Position", |_| {});
        let off: Vec<Option<String>> = (0..font.axes.len())
            .map(|axis| {
                let (stated, mapped) = at.iter().find_map(|at| external_off(font, axis, *at))?;
                Some(format!("External is {}, the axis gives {} here.", rounded(stated), rounded(mapped)))
            })
            .collect();
        let sign = if off.iter().any(Option::is_some) { size::ICON + gap::s() } else { 0.0 };
        // The heads stand over the fields.
        let field = FIELD + longer(ui, &["Internal".into(), "External".into()]);
        let fields = 2.0 * (field + gap::s()) + sign;
        line(ui, |ui| {
            let room = (ui.available_width() - fields).max(0.0);
            ui.allocate_exact_size(vec2(room, size::control()), Sense::hover());
            for head in ["Internal", "External"] {
                let (place, _) = ui.allocate_exact_size(vec2(field, size::control()), Sense::hover());
                words(ui, place, head, Look::of(ui).quiet);
            }
        });
        for (axis, row) in Row::all(answer, "axes").into_iter().enumerate() {
            let Some(tag) = font.axes.get(axis).map(|axis| axis.tag.as_str()) else { continue };
            let place = |one: &Instance| one.location.design(&font.axes, axis);
            let now = row.now("value");
            let ends = match now {
                Now::One(one) => [one, None],
                Now::Several(several) => [Some(several.least), Some(several.most)],
            };
            let mut dots: Vec<f64> = font.masters.iter().map(|master| master.location.design(&font.axes, axis)).collect();
            dots.retain(|value| value.is_finite());
            dots.sort_by(f64::total_cmp);
            dots.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
            let ticks: Vec<f64> = font
                .instances
                .iter()
                .enumerate()
                .filter(|(other, one)| is_static(one) && !at.contains(other))
                .map(|(_, one)| place(one))
                .filter(|value| value.is_finite() && !dots.iter().any(|dot| (dot - value).abs() < 1e-6))
                .collect();
            let all = dots.iter().chain(&ticks).copied().chain(ends.into_iter().flatten());
            let (low, high) = all.fold((f64::MAX, f64::MIN), |(low, high), value| (low.min(value), high.max(value)));
            let ink = Look::of(ui).text;
            let letter = |painter: &egui::Painter, place: Rect| {
                let shapes = shapes.borrow();
                let Some(letter) = at.first().and_then(|at| shapes.letter(*at)) else { return };
                let wide = drawn_word_width(place.height(), font.units_per_em, &[letter]);
                let room = Rect::from_center_size(place.center(), vec2(wide.min(place.width()), place.height()));
                drawn_word(painter, room, font.units_per_em, &[letter], ink);
            };
            // Optical sizes are spaced by the ratio of the numbers users see, as on the page Axes.
            let mapping = axes::mapping(font, axis);
            let to = |value: f64| mapping.to_user(value).ln();
            let back = |value: f64| mapping.to_design(value.exp());
            let by_ratio = tag == "opsz" && mapping.to_user(low) > 0.0;
            ui.push_id(tag, |ui| {
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 56.0), way::from_start(Align::Max), |ui| {
                    ui.spacing_mut().item_spacing.x = gap::s();
                    name_column(ui, own(row.text("name")));
                    let width = (ui.available_width() - fields).max(40.0);
                    let line = PositionLine {
                        name: row.text("name"),
                        low,
                        high,
                        dots: &dots,
                        ticks: &ticks,
                        now,
                        letter: &letter,
                        spread: by_ratio.then_some(Spread { to: &to, back: &back }),
                    };
                    let dragged = line.show(ui, width);
                    let typed = Num::now("Internal", now).show(ui, field);
                    if let Some(value) = dragged.or(typed) {
                        hand.run(cx, "font.instance.setAxisLocation", json!({"instances": of, "location": {tag: value}}));
                    }
                    let seen = chosen.iter().filter(|one| is_static(one)).map(|one| Some(rounded(external(font, axis, one))));
                    let stated = chosen.iter().any(|one| one.params.get(LOCATION).is_some());
                    if let Some(number) = Num::now("External", Now::of(seen)).follows(!stated).entered(ui, field) {
                        set_external(cx, hand, of, axis, number);
                    }
                    if let Some(said) = off.get(axis).and_then(Option::as_ref) {
                        warning(ui, told_as(said));
                    }
                });
                // Every chosen instance whose own number is not what its place gives moves to that number.
                let moves: Vec<(usize, f64, f64)> = at
                    .iter()
                    .filter_map(|at| external_off(font, axis, *at).map(|(stated, _)| (*at, stated, place_of(font, axis, *at, stated))))
                    .collect();
                if let Some(&(_, first, _)) = moves.first() {
                    let shared = moves.iter().all(|one| rounded(one.1) == rounded(first));
                    let words = if shared { fill!("Move to {number}", number = rounded(first)) } else { "Move to External".into() };
                    line(ui, |ui| {
                        let room = (ui.available_width() - fields).max(0.0);
                        ui.allocate_exact_size(vec2(room, size::control()), Sense::hover());
                        if button(ui, &words) {
                            let tag = tag.to_owned();
                            let moves = moves.clone();
                            hand.work(cx, move |session| {
                                let step = |(at, _, to): (usize, f64, f64)| {
                                    ("font.instance.setAxisLocation", json!({"instances": [at], "location": {tag.clone(): to}}))
                                };
                                batch(session, "Edit Font Info", moves.into_iter().map(step).collect())
                            });
                        }
                    });
                }
            });
        }
        let placed = self.placed.get(ui, cx, "font.instance.placement", &json!({"instances": of}));
        let all = placed.as_ref().and_then(|placed| placed.get("instances")?.as_array()).map(Vec::as_slice).unwrap_or_default();
        let outside = all.iter().filter(|place| place.get("outside").and_then(Value::as_array).is_some_and(|axes| !axes.is_empty()));
        let index = |place: &Value| place.get("index")?.as_u64().and_then(|at| usize::try_from(at).ok());
        for style in outside.filter_map(|place| font.instances.get(index(place)?)).take(3) {
            warn(ui, &format!("{} lies outside the masters. Its shapes are calculated beyond them.", style.name));
        }
    }

    #[expect(clippy::too_many_arguments, reason = "what a page is given")]
    fn menus(&mut self, ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, font: &Font, chosen: &[&Instance]) {
        rule(ui);
        page::heading(ui, "In Font Menus", |ui| {
            if button(ui, "Link by Names") {
                hand.run(cx, "font.instance.syncStyleLinking", json!({}));
            }
        });
        let beside = ui.available_width() >= NAME + MENU + four_places_wide() + 2.0 * gap::m();
        if beside {
            ui.with_layout(way::from_start(Align::Min), |ui| {
                let left = (ui.available_width() - four_places_wide() - gap::m()).max(1.0);
                ui.allocate_ui_with_layout(vec2(left, 0.0), way::layout(Layout::top_down(Align::Min)), |ui| {
                    ui.set_width(left);
                    classes(ui, cx, hand, answer, of, font);
                });
                self.family(ui, cx, font, chosen);
            });
        } else {
            classes(ui, cx, hand, answer, of, font);
            self.family(ui, cx, font, chosen);
        }
    }

    /// The four places of the small family of the first chosen style.
    fn family(&mut self, ui: &mut Ui, cx: &Cx<'_>, font: &Font, chosen: &[&Instance]) {
        let Some(&first) = chosen.first() else { return };
        let shapes = self.letters.get(ui, cx, font);
        let (family, base) = (family_of(font, first), base(first));
        let member = |bold: bool, italic: bool| {
            font.instances.iter().position(|one| {
                let linked = if bold || italic { self::base(one) == base } else { one.name == base };
                is_static(one) && one.is_bold == bold && one.is_italic == italic && linked && family_of(font, one) == family
            })
        };
        let members = [member(false, false), member(true, false), member(false, true), member(true, true)];
        let places = members.map(|member| FamilyPlace {
            filled: member.is_some(),
            chosen: member.and_then(|at| font.instances.get(at)).is_some_and(|one| one.style_id == first.style_id),
        });
        let pale = Look::of(ui).pale;
        let letter = |painter: &egui::Painter, place: usize, room: Rect, ink: egui::Color32| {
            let shapes = shapes.borrow();
            let Some(at) = members.get(place).copied().flatten() else { return };
            let Some(letter) = shapes.letter(at).filter(|(path, _)| !path.elements().is_empty()) else {
                pale_letter(painter, room, pale);
                return;
            };
            let wide = drawn_word_width(room.height(), font.units_per_em, &[letter]);
            let room = Rect::from_center_size(room.center(), vec2(wide.min(room.width()), room.height()));
            drawn_word(painter, room, font.units_per_em, &[letter], ink);
        };
        if let Some(at) = four_places(ui, places, &letter).and_then(|place| members.get(place).copied().flatten()) {
            self.choose(font, at);
        }
    }
}

/// Weight and width class, and the links.
fn classes(ui: &mut Ui, cx: &Cx<'_>, hand: &Hand, answer: &Answer, of: &Value, font: &Font) {
    let field = |key: &str| Row::find(answer, "general", key);
    let on = |key: &str| field(key).and_then(Row::value).and_then(Value::as_bool).unwrap_or(false);
    let set = |key: &str, value: Value| hand.run(cx, "font.instance.set", json!({"instances": of, key: value}));
    if let Some(weight) = field("weightClass") {
        line(ui, |ui| {
            name_column(ui, "Weight Class");
            let now = if weight.is("mixed") { None } else { Some(weight.value().and_then(class_of).map_or_else(String::new, weight_words)) };
            let usual: Vec<String> = WEIGHTS.iter().map(|(class, _)| weight_words(u64::from(*class))).collect();
            if let Some(typed) =
                Combo::new("Weight Class", now.as_deref(), &usual).gray(own(weight_words(400))).several(weight.now("value").several()).show(ui, MENU)
            {
                match weight_of(&typed) {
                    Some(class) => set("weightClass", json!(class)),
                    None => hand.say("The Weight Class is a number from 1 to 1000, or a name such as Bold."),
                }
            }
            let said = weight.sentences().collect::<Vec<_>>().join("\n");
            if !said.is_empty() {
                warning(ui, told_as(&said));
            }
        });
    }
    if let Some(width) = field("widthClass") {
        line(ui, |ui| {
            name_column(ui, "Width Class");
            let mut names: Vec<Label<'static>> =
                WIDTHS.iter().zip(1..).map(|((name, _), class)| own(format!("{class} {}", t(if class == 5 { "Normal" } else { name })))).collect();
            let normal = if width.is("mixed") { None } else { Some(5) };
            let class = width.value().and_then(class_of).and_then(|class| usize::try_from(class).ok()).or(normal);
            let at = class.and_then(|class| class.checked_sub(1)).filter(|at| *at < WIDTHS.len()).unwrap_or_else(|| {
                names.push(SEVERAL.into());
                WIDTHS.len()
            });
            if let Some(at) = pick(ui, "Width Class", at, &names, MENU).filter(|at| *at < WIDTHS.len()) {
                set("widthClass", json!(at.saturating_add(1)));
            }
        });
    }
    if let Some(link) = field("linkStyle") {
        line(ui, |ui| {
            name_column(ui, "Linked As");
            for (key, label) in [("isBold", "Bold"), ("isItalic", "Italic")] {
                if let Some(now) = check(ui, label, on(key)) {
                    set(key, json!(now));
                }
            }
        });
        line(ui, |ui| {
            name_column(ui, "Of");
            let chosen = places_of(of);
            let others = font.instances.iter().enumerate().filter(|(at, other)| is_static(other) && !chosen.contains(at));
            let styles: Vec<String> = others.map(|(_, other)| other.name.clone()).collect();
            let now = if link.is("mixed") { None } else { Some(link.value().and_then(Value::as_str).unwrap_or_default()) };
            if let Some(style) = Combo::new("Linked style", now, &styles).gray(own("Regular")).show(ui, MENU) {
                set("linkStyle", json!(style.trim()));
            }
        });
        tell(ui, link.sentences());
    }
}
