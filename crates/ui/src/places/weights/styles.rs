//! Every style of the font as a list with a word in each: naming, moving, linking and removing them, drawing a
//! calculated one, the axes, and adding a weight.

use std::rc::Rc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use egui::{Align, Align2, Id, Layout, Rect, ScrollArea, Ui, Vec2, pos2, vec2};
use glyphcraft_model::{Font, axes};
use serde_json::json;

use super::add::{self, Sides, Which};
use super::family::{self, Family, Style};
use super::word::between;
use super::{Mode, Weights, WeightsWords, fill};
use crate::places::edit::space::links::{self, Entered};
use crate::places::kit::icon::Icon;
use crate::places::kit::{self, number, press_on, say};
use crate::places::shared::line::{Line, Side, Stage};
use crate::places::shared::pan;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::{PlaceCx, inset};

/// What the question that adds a weight is called.
pub(super) const ADDED: &str = "added";
const ROW: f32 = 62.0;
const HEAD: f32 = 34.0;
/// The room of the names, and of the number after them.
const NAMES: f32 = 150.0;
const NUMBER: f32 = 48.0;
/// The room at the end of a row for what the Bold button gives, and the width below which it is left out.
const LINK: f32 = 130.0;
const LINK_FROM: f32 = 620.0;
/// The size of the word.
const WORD: f32 = 34.0;
pub(super) const FIELD: f32 = 76.0;
const PICK: f32 = 124.0;
/// Stands for no style in the choice of the Bold button.
const NOTHING: usize = usize::MAX;

/// The style one chose, and the weight that was held then.
#[derive(Clone, Debug)]
pub(super) struct Chosen {
    location: Vec<f64>,
    name: String,
    weight: usize,
}

/// A label with a field for a number after it. Returns what was typed.
fn field(ui: &mut Ui, id: Id, label: &str, value: &str) -> Option<String> {
    let rect = line(ui, label);
    let at = Rect::from_min_max(pos2(rect.right() - FIELD, rect.top()), rect.max);
    kit::typed(ui, at, id, label, value, "", false).entered
}

/// A line of the pane with `label` at its left.
fn line(ui: &mut Ui, label: &str) -> Rect {
    ui.add_space(gap::XS);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    say(ui, rect.left_center(), Align2::LEFT_CENTER, label, font(size::TEXT), Look::of(ui).text);
    rect
}

pub fn typed_number(text: &str) -> Option<f64> {
    match links::read(text, Side::Left, |_| None) {
        Some(Entered::Value(v)) if v.is_finite() => Some(v),
        _ => None,
    }
}

/// Where a line of styles lies on the axes it does not run along.
pub fn beside(font: &Font, family: &Family, style: &Style) -> String {
    let others = font.axes.iter().enumerate().filter(|(i, _)| Some(*i) != family.along);
    let at = |i: usize| axes::mapping(font, i).to_user(axes::design_value(&style.weight.location, i));
    others.map(|(i, axis)| format!("{} {}", axis.name, number(at(i).round()))).collect::<Vec<_>>().join(", ")
}

impl Weights {
    pub(super) fn family(&mut self, cx: &PlaceCx<'_>) -> Rc<Family> {
        self.family.of(&cx.view.doc)
    }

    /// The button that makes a style of the calculated weight one holds, where the row has one without: beside the only
    /// drawing of another width.
    pub(super) fn style_here(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let held = cx.focus.weight;
        if cx.view.doc.font.axes.is_empty() || cx.view.doc.weights.get(held).is_none_or(|w| w.drawn.is_some()) {
            return;
        }
        let family = self.family(cx);
        let Some((name, command)) = add::here(&cx.view.doc, &family, held, words) else { return };
        let tip = fill(words.add_step.as_str(), "name", &name);
        if kit::button(ui, words.make_style.as_str(), false, true).on_hover_text(tip).clicked() {
            self.finish(cx);
            cx.edit(command);
        }
    }

    /// The place in the list of the style one works on: the chosen one, while no other weight is held since.
    pub(super) fn chosen(&self, cx: &PlaceCx<'_>, family: &Family) -> Option<usize> {
        let held = cx.focus.weight;
        let find = |is: &dyn Fn(&Style) -> bool| family.styles.iter().position(is);
        let chosen = self.chosen.as_ref().and_then(|c| {
            let here = |s: &Style| family::same(&s.weight.location, &c.location);
            let called = |s: &Style| s.weight.name == c.name;
            let at = find(&|s| here(s) && called(s)).or_else(|| find(&|s| !c.location.is_empty() && here(s))).or_else(|| find(&called))?;
            (c.weight == held || family.styles.get(at)?.row == Some(held)).then_some(at)
        });
        chosen.or_else(|| find(&|s| s.row == Some(held))).or_else(|| (!family.styles.is_empty()).then_some(0))
    }

    fn choose(&mut self, cx: &mut PlaceCx<'_>, style: &Style) {
        self.finish(cx);
        match style.row {
            Some(row) => cx.hold_weight(row),
            None if !style.weight.location.is_empty() => cx.hold_at(&style.weight.location),
            None => {}
        }
        self.chosen = Some(Chosen { location: style.weight.location.clone(), name: style.weight.name.clone(), weight: cx.focus.weight });
    }

    /// The style `by` places down in the list.
    pub(super) fn step_style(&mut self, cx: &mut PlaceCx<'_>, by: isize) {
        let family = self.family(cx);
        let now = self.chosen(cx, &family).unwrap_or(0);
        if let Some(style) = now.checked_add_signed(by).and_then(|i| family.styles.get(i)) {
            self.choose(cx, style);
            self.follow = true;
        }
    }

    /// The button that adds a weight, with what one can add.
    pub(super) fn add_button(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let choices = add::choices(&cx.view.doc, cx.focus.weight, words);
        let choices: Vec<Choice<(Which, Sides)>> = choices.into_iter().map(|(which, text)| Choice::new(which, text)).collect();
        if choices.is_empty() {
            return;
        }
        let button = kit::button(ui, words.add_weight.as_str(), false, true);
        let picked = kit::picked(Menu::new(words.add_weight.as_str().to_string()).opened_by(&button, Trigger::Click).pick(ui, &choices).picked, ui);
        if let Some(which) = picked {
            self.add(cx, which, words);
        }
    }

    fn add(&mut self, cx: &mut PlaceCx<'_>, which: (Which, Sides), words: &WeightsWords) {
        let (plan, command) = match add::ready(&cx.view, which, cx.focus.weight, &self.stems, words) {
            Some(Ok(ready)) => ready,
            Some(Err(why)) => return cx.say(why),
            None => return,
        };
        self.finish(cx);
        self.chosen = None;
        self.hold_next = Some(plan.at);
        cx.ask(ADDED, "command.batch", command.params);
    }

    pub(super) fn styles(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let paper = ui.max_rect();
        let look = Look::of(ui);
        if cx.view.doc.font.glyph(&cx.focus.glyph).is_none() {
            say(ui, paper.center(), Align2::CENTER_CENTER, words.no_letters.as_str(), font(size::TEXT), look.quiet);
            return;
        }
        self.check_proposal(cx);
        let family = self.family(cx);
        let names = self.word(cx);
        let chosen = self.chosen(cx, &family);
        let follow = std::mem::take(&mut self.follow);
        let doc = Rc::clone(&cx.view.doc);
        let lines = family.styles.first().is_some_and(|first| family.styles.iter().any(|s| !family.in_line(first, s)));
        let mut picked: Option<(usize, bool)> = None;
        let mut adds: Option<Which> = None;
        let mut sides = self.sides;
        let styled = add::has_styles(&doc.font);
        kit::part(ui, paper, "styles", Layout::top_down(Align::Min), |ui| {
            ScrollArea::vertical().id_salt("styles").auto_shrink([false, false]).show(ui, |ui| {
                pan::pages(ui, cx);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.add_space(gap::S);
                let mut before: Option<&Style> = None;
                for (i, style) in family.styles.iter().enumerate() {
                    if lines && before.is_none_or(|b| !family.in_line(b, style)) {
                        let rect = ui.allocate_space(vec2(ui.available_width(), size::row(HEAD))).1;
                        let at = pos2(rect.left() + gap::XL, rect.bottom() - gap::M);
                        say(ui, at, Align2::LEFT_CENTER, &beside(&doc.font, &family, style), bold(size::SMALL), look.quiet);
                    }
                    before = Some(style);
                    let rect = ui.allocate_space(vec2(ui.available_width(), ROW)).1;
                    let on = chosen == Some(i);
                    if on && follow {
                        ui.scroll_to_rect(rect, None);
                    }
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let name = fill(words.style_row.as_str(), "name", &style.weight.name);
                    let response = press_on(ui, rect, ui.scope_id().with(("style", i)), &name, true, on);
                    if on || response.hovered() {
                        ui.painter().rect_filled(rect, 0.0, if on { look.soft.gamma_multiply(0.45) } else { look.hover.gamma_multiply(0.5) });
                    }
                    let left = rect.left() + gap::XL;
                    let y = rect.center().y;
                    let (face, colour) = if on { (bold(size::TEXT), look.hold) } else { (font(size::TEXT), look.text) };
                    kit::text::lay_line(ui, pos2(left, y - 8.0), &style.weight.name, face, colour, NAMES - gap::S);
                    let drawn = style.weight.drawn.is_some();
                    let proposed = self.proposed(&family, style);
                    let (note, colour) = match proposed {
                        Some(to) => {
                            let now = self.stem_at(cx, &style.weight).map_or_else(|| "–".to_string(), |v| number(v.round()));
                            (fill(&fill(words.stem_goes.as_str(), "now", &now), "then", &number(to.stem.round())), look.hold)
                        }
                        None => {
                            let note = match (drawn, style.instance) {
                                (true, None) if styled => &words.drawn_only,
                                (true, _) => &words.drawn,
                                (false, _) => &words.calculated,
                            };
                            (note.as_str().to_string(), look.quiet)
                        }
                    };
                    kit::text::lay_line(ui, pos2(left, y + 9.0), &note, font(size::SMALL), colour, NAMES - gap::S);
                    let end = left + NAMES + NUMBER;
                    say(ui, pos2(end - gap::L, y), Align2::RIGHT_CENTER, &number(style.class.round()), font(size::TEXT), look.quiet);
                    let gives = style.instance.and_then(|i| family::bold_of(&doc.font, i)).and_then(|i| doc.font.instances.get(i));
                    let wide = rect.width() > LINK_FROM;
                    if let Some(gives) = gives.filter(|_| wide) {
                        let text = fill(words.bold_gives.as_str(), "name", family::name_of(gives));
                        say(ui, pos2(rect.right() - gap::L, y), Align2::RIGHT_CENTER, &text, font(size::SMALL), look.quiet);
                    }
                    let sample = match (proposed, style.row) {
                        (Some(to), _) => between(cx, &Self::moved(cx, &family, style, to.to), &names),
                        (None, Some(row)) => Line::of(&cx.view.at(row), &names),
                        (None, None) => between(cx, &style.weight, &names),
                    };
                    let room = Rect::from_min_max(pos2(end, rect.top()), pos2(rect.right() - if wide { LINK } else { gap::S }, rect.bottom()));
                    let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
                    let stage = Stage { origin: pos2(end, y + WORD * 0.26), scale: WORD / cx.view.em() as f32 };
                    stage.draw(&clip, cx.ink, &sample, |_| if drawn || on { look.ink } else { look.between });
                    if response.clicked() || response.double_clicked() {
                        picked = Some((i, response.double_clicked()));
                    }
                }
                // A font with one drawing is asked for a second one here.
                if doc.font.masters.len() == 1 {
                    ui.add_space(gap::XL);
                    inset(ui, gap::XL, |ui| {
                        let rect = ui.allocate_space(vec2(ui.available_width(), size::line(24.0))).1;
                        kit::text::lay_line(ui, rect.left_center(), words.one_weight.as_str(), font(size::TEXT), look.text, rect.width());
                        ui.add_space(gap::S);
                        let ways = [
                            (Sides::Give, words.sides_give.as_str(), words.sides_give_tip.as_str()),
                            (Sides::Stay, words.sides_stay.as_str(), words.sides_stay_tip.as_str()),
                        ];
                        sides = kit::segments(ui, sides, &ways).unwrap_or(sides);
                        ui.add_space(gap::S);
                        ui.horizontal(|ui| {
                            for (which, text) in [(Which::Heavier, &words.heavier), (Which::Lighter, &words.lighter)] {
                                let Some(plan) = add::plan(&doc, which, cx.focus.weight) else { continue };
                                if kit::button(ui, &fill(text.as_str(), "name", &plan.name), false, true).clicked() {
                                    adds = Some(which);
                                }
                                ui.add_space(gap::S);
                            }
                        });
                    });
                }
                ui.add_space(gap::XL);
            });
        });
        self.sides = sides;
        if let Some(which) = adds {
            self.add(cx, (which, sides), words);
        }
        let Some((style, twice)) = picked.and_then(|(i, twice)| Some((family.styles.get(i)?, twice))) else { return };
        self.choose(cx, style);
        if twice {
            let seen = self.as_seen(cx);
            cx.open_in_edit(seen);
        }
    }

    /// The right pane: the chosen style, and the axes.
    pub(super) fn styles_pane(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let family = self.family(cx);
        let Some(style) = self.chosen(cx, &family).and_then(|i| family.styles.get(i)) else { return };
        let doc = Rc::clone(&cx.view.doc);
        let mut todo: Option<CommandRef> = None;
        let mut said: Option<String> = None;
        let id = cx.slot.with(("style", style.instance, style.weight.drawn.clone()));
        let label = fill(words.style_step.as_str(), "name", &style.weight.name);
        ui.add_space(gap::M + 2.0);
        inset(ui, gap::L, |ui| {
            let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            let typed = kit::typed(ui, rect, id.with("name"), words.style_name.as_str(), &style.weight.name, "", false);
            if let Some(name) = typed.entered.as_deref().map(str::trim).filter(|n| !n.is_empty() && *n != style.weight.name) {
                todo = Some(family::rename(&doc.font, style, name, &label));
            }
            ui.add_space(gap::S);
            if family.along.is_some() {
                let drawn = style.weight.drawn.is_some();
                let choices = [
                    (false, words.calculated_choice.as_str(), words.calculated_tip.as_str()),
                    (true, words.drawn_choice.as_str(), words.drawn_tip.as_str()),
                ];
                if let Some(to) = kit::segments(ui, drawn, &choices).filter(|to| *to != drawn) {
                    match family::set_drawn(&doc, &family, style, to, &label) {
                        Ok(command) => todo = command,
                        Err(stays) => said = Some(stays.text(words)),
                    }
                }
            }
            if let Some(index) = style.instance
                && let Some(text) = field(ui, id.with("number"), words.style_number.as_str(), &number(style.class))
            {
                match typed_number(&text).map(f64::round).filter(|v| (1.0..=1000.0).contains(v)) {
                    Some(v) => {
                        let params = json!({ "instances": [{ "index": index }], "weightClass": v });
                        todo = Some(CommandRef::with_params("font.instance.setWeightClass", params));
                    }
                    None => said = Some(words.number_range.as_str().to_string()),
                }
            }
            if let Some(axis) = family.along.and_then(|i| Some((i, doc.font.axes.get(i)?.tag.as_str())))
                && let Some(text) = field(ui, id.with("place"), words.style_place.as_str(), &number(family.value(style)))
            {
                match typed_number(&text).map(|v| family::place(&doc, &family, style, axis, v, &label)) {
                    Some(Ok(command)) => todo = Some(command),
                    Some(Err(stays)) => said = Some(stays.text(words)),
                    None => said = Some(words.no_number.as_str().to_string()),
                }
            }
            self.stem_controls(ui, cx, &family, style, words);
            ui.add_space(gap::S);
            if let Some(button) = family::bold_button(&doc.font, &family, style) {
                let mut choices = vec![Choice::new(NOTHING, words.bold_nothing.as_str().to_string())];
                choices.extend(button.offers.into_iter().map(|(i, name)| Choice::new(i, name)));
                let rect = line(ui, words.bold_button.as_str());
                let at = Rect::from_min_max(pos2(rect.right() - PICK, rect.top()), rect.max);
                let picked = kit::part(ui, at, "bold button", Layout::left_to_right(Align::Center), |ui| {
                    kit::pick(ui, words.bold_button.as_str(), &button.now.unwrap_or(NOTHING), &choices, PICK)
                });
                if let Some(to) = picked {
                    todo = family::set_bold(&doc.font, button.index, Some(to).filter(|i| *i != NOTHING), &label);
                }
            }
            ui.add_space(gap::S);
            // A drawing without a style, in a font where only the styles become files.
            if style.weight.drawn.is_some()
                && add::has_styles(&doc.font)
                && let Some((_, command)) = style.row.and_then(|row| add::here(&doc, &family, row, words))
                && kit::row(ui, None, words.make_style.as_str(), "", false).clicked()
            {
                todo = Some(command);
            }
            if kit::row(ui, None, &fill(words.take_out.as_str(), "name", &style.weight.name), "", false).clicked() {
                match family::take_out(&doc, &family, style, &label) {
                    Ok(command) => todo = Some(command),
                    Err(stays) => said = Some(stays.text(words)),
                }
            }
        });
        let mut fires: Option<CommandRef> = None;
        let mut details = false;
        cx.section(ui, "axes", words.axes.as_str(), None, false, |ui, cx| {
            for (i, axis) in doc.font.axes.iter().enumerate() {
                let rect = ui.allocate_space(vec2(ui.available_width(), size::control() + gap::XS)).1;
                let cross = Rect::from_min_max(pos2(rect.right() - size::icon_button(), rect.top()), rect.max);
                let ends = say(
                    ui,
                    pos2(cross.left() - gap::XS, rect.top() + size::control() / 2.0),
                    Align2::RIGHT_CENTER,
                    &family::ends_of(&doc.font, i),
                    font(size::SMALL),
                    Look::of(ui).quiet,
                );
                let name = Rect::from_min_max(rect.min, pos2((ends.left() - gap::S).max(rect.left() + 40.0), rect.top() + size::control()));
                let typed = kit::typed(ui, name, cx.slot.with(("axis name", i)), words.axis_name.as_str(), &axis.name, "", false);
                if let Some(name) = typed.entered.as_deref().map(str::trim).filter(|n| !n.is_empty() && *n != axis.name) {
                    todo = Some(CommandRef::with_params("font.axes.set", json!({ "axis": i, "name": name })));
                }
                let away = fill(words.axis_out.as_str(), "axis", &axis.name);
                let pressed = kit::part(ui, cross, ("axis out", i), Layout::left_to_right(Align::Min), |ui| {
                    kit::icon_button(ui, Icon::Close, &away, "", None, true).clicked()
                });
                if pressed {
                    todo = family::take_axis_out(&doc, i, &away);
                    if todo.is_none() {
                        said = Some(words.start_stays.as_str().to_string());
                    }
                }
            }
            if kit::row(ui, None, words.add_axis.as_str(), "", false).clicked() {
                fires = Some(CommandRef::new("font.addVariation"));
            }
            if !doc.font.axes.is_empty() && kit::row(ui, None, words.axis_points.as_str(), "", false).clicked() {
                fires = Some(CommandRef::new("axisMappings.showDialog"));
            }
            details = kit::row(ui, None, words.all_details.as_str(), "", false).clicked();
        });
        if let Some(command) = todo {
            self.finish(cx);
            family::edit(cx, command, words);
        }
        if let Some(text) = said {
            cx.say(text);
        }
        if let Some(command) = fires {
            self.finish(cx);
            cx.fire(command);
        }
        if details {
            self.finish(cx);
            cx.go(crate::places::edit::DEF.id, json!({ "styles": "list" }));
        }
    }

    pub(super) fn shows_styles(&self) -> bool {
        self.mode == Mode::Styles
    }
}
