//! The page Styles: every style of the font in a row with the check that says whether it becomes a file, its name, a
//! filled dot for a drawing or a hollow one for a calculated style, and its weight number. Below stand the values of the
//! held one. The styles and their commands are those of Weights (`places/weights/family.rs`, `add.rs`).

use std::rc::Rc;

use craft::ui::contract::{Entry as Choice, Props as _, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, EventFilter, Id, Key, Layout, Modifiers, Rect, ScrollArea, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_model::axes;
use serde_json::{Value, json};

use crate::places::kit::{self, number, say};
use crate::places::release::files::exports_check;
use crate::places::shared::doc::Doc;
use crate::places::tokens::{Look, bold, font, gap, size};
use crate::places::weights::add::{self, Sides, Which};
use crate::places::weights::family::{self, Family, Kept, Stays, Style};
use crate::places::weights::stem::Stems;
use crate::places::weights::styles::{beside, typed_number};
use crate::places::weights::{WeightsWords, fill, names};
use crate::places::{PlaceCx, inset};

craft::ui::words! {
    /// The words of the page Styles, beside those it shares with Weights.
    pub struct ListWords {
        add: "glyphcraftStylesList.add" = "Add a style";
        /// Adds a style at the held place, which has none.
        here: "glyphcraftStylesList.here" = "Here: {name}";
        from_font: "glyphcraftStylesList.fromFont" = "From a font…";
        rename: "glyphcraftStylesList.rename" = "Rename…";
        take_out: "glyphcraftStylesList.takeOut" = "Take out";
        /// The choice between drawn and calculated.
        made: "glyphcraftStylesList.made" = "Drawn or calculated";
        width: "glyphcraftStylesList.width" = "Width class";
        width_range: "glyphcraftStylesList.widthRange" = "The width class is from 1 to 9";
    }
}

/// The question that adds or moves a style; the reply holds it.
const PLACED: &str = "styles.added";
const ROW: f32 = 28.0;
const HEAD: f32 = 24.0;
/// Half the width of the dot of a style.
const DOT: f32 = 4.0;
/// The most of the panel's height the rows take before they scroll, and the fewest rows that show.
const PART: f32 = 0.5;
const FEWEST: f32 = 8.0;
/// Stands for no style in the choice of the Bold button.
const NOTHING: usize = usize::MAX;

/// What a person does with a row.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Hold,
    /// Holds the next row, or the one before.
    Step {
        down: bool,
    },
    Rename,
    Drawn(bool),
    TakeOut,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Add {
    Weight((Which, Sides)),
    Here,
    Font,
}

/// The style one pressed, for where several lie at one place or the row of weights has none there.
struct Chosen {
    location: Vec<f64>,
    name: String,
    /// The weight of the row that is held with it, and its place; known once the row stands there.
    held: Option<(usize, Vec<f64>)>,
}

/// What every part of the page reads.
#[derive(Clone, Copy)]
struct Page<'a> {
    doc: &'a Doc,
    family: &'a Family,
    words: &'a WeightsWords,
    own: &'a ListWords,
}

/// What the page keeps.
#[derive(Default)]
pub struct List {
    family: Kept,
    stems: Stems,
    chosen: Option<Chosen>,
    /// The row that was held in the last pass: another one scrolls into sight.
    seen: Option<usize>,
    /// The row that is to have the keyboard.
    follow: Option<usize>,
    /// The field for the name is to have the keyboard.
    rename: bool,
    /// The place to hold once the style is there.
    next: Option<Vec<f64>>,
    /// The font and its drawings when a person began to copy one from another font.
    copied: Option<(u64, Vec<String>)>,
}

impl List {
    pub fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        if doc.weights.is_empty() {
            return;
        }
        self.hold_copied(cx, &doc);
        let family = self.family.of(&doc);
        let words = Env::of(ui).words::<WeightsWords>();
        let own = Env::of(ui).words::<ListWords>();
        let page = Page { doc: &doc, family: &family, words: &words, own: &own };
        let held = self.held(cx, &family);
        let picked = self.rows(ui, cx, page, held);
        ui.add_space(gap::S);
        inset(ui, gap::S, |ui| self.add(ui, cx, page));
        match held.and_then(|i| family.styles.get(i)) {
            Some(style) => inset(ui, gap::S, |ui| self.fields(ui, cx, page, style)),
            None => self.rename = false,
        }
        if let Some((i, act)) = picked {
            self.act(cx, page, i, act);
        }
    }

    /// The reply to a question asked under a tag that begins with [`super::TAG`].
    pub fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if tag != PLACED {
            return;
        }
        if let Some(place) = self.next.take().filter(|_| out.is_ok()) {
            cx.hold_at(&place);
        }
    }

    /// Runs `command`, which puts a style at `place`, and holds it there.
    fn send(&mut self, cx: &mut PlaceCx<'_>, command: CommandRef, place: Vec<f64>) {
        self.chosen = None;
        self.next = Some(place);
        cx.ask(PLACED, &command.id, command.params);
    }

    /// Holds the drawing that came from another font.
    fn hold_copied(&mut self, cx: &mut PlaceCx<'_>, doc: &Doc) {
        let Some((id, before)) = &self.copied else { return };
        if *id != doc.id {
            self.copied = None;
            return;
        }
        let new = doc.font.masters.iter().find(|m| !before.contains(&m.id)).map(|m| m.id.clone());
        if let Some(new) = new {
            self.copied = None;
            self.chosen = None;
            cx.hold_drawing(&new);
        }
    }

    /// The place in the list of the held style: the one that was pressed, while no other weight is held since.
    fn held(&mut self, cx: &PlaceCx<'_>, family: &Family) -> Option<usize> {
        let row = cx.focus.weight;
        let at = cx.view.doc.weights.get(row).map(|w| w.location.clone()).unwrap_or_default();
        if let Some(chosen) = &mut self.chosen {
            let (weight, place) = chosen.held.get_or_insert_with(|| (row, at.clone()));
            let left = *weight != row || !family::same(place, &at);
            if left {
                self.chosen = None;
            }
        }
        let find = |is: &dyn Fn(&Style) -> bool| family.styles.iter().position(is);
        let chosen = self.chosen.as_ref().and_then(|c| {
            let here = |s: &Style| family::same(&s.weight.location, &c.location);
            find(&|s| here(s) && s.weight.name == c.name).or_else(|| find(&|s| !c.location.is_empty() && here(s)))
        });
        chosen.or_else(|| find(&|s| s.row == Some(row)))
    }

    fn choose(&mut self, cx: &mut PlaceCx<'_>, style: &Style) {
        match style.row {
            Some(row) => cx.hold_weight(row),
            None if !style.weight.location.is_empty() => cx.hold_at(&style.weight.location),
            None => {}
        }
        self.chosen = Some(Chosen { location: style.weight.location.clone(), name: style.weight.name.clone(), held: None });
    }

    fn act(&mut self, cx: &mut PlaceCx<'_>, page: Page<'_>, i: usize, act: Act) {
        let Some(style) = page.family.styles.get(i) else { return };
        let label = fill(page.words.style_step.as_str(), "name", &style.weight.name);
        let done = match act {
            Act::Hold => return self.choose(cx, style),
            Act::Rename => {
                self.choose(cx, style);
                self.rename = true;
                return;
            }
            Act::Step { down } => {
                let to = if down { i.checked_add(1) } else { i.checked_sub(1) };
                if let Some((to, next)) = to.and_then(|to| Some((to, page.family.styles.get(to)?))) {
                    self.choose(cx, next);
                    self.follow = Some(to);
                }
                return;
            }
            Act::Drawn(to) if to == style.weight.drawn.is_some() => return,
            Act::Drawn(to) => family::set_drawn(page.doc, page.family, style, to, &label),
            Act::TakeOut => family::take_out(page.doc, page.family, style, &label).map(Some),
        };
        run(cx, page, done);
    }

    /// The styles, with a head over those of each width and slant.
    fn rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, page: Page<'_>, held: Option<usize>) -> Option<(usize, Act)> {
        let look = Look::of(ui);
        let family = page.family;
        let lines = family.styles.first().is_some_and(|first| family.styles.iter().any(|s| !family.in_line(first, s)));
        let high = size::row(ROW);
        let most = (ui.clip_rect().height() * PART).max(high * FEWEST);
        let follow = self.follow.take();
        let shown = held.filter(|_| held != self.seen);
        self.seen = held;
        let mut picked = None;
        ScrollArea::vertical().id_salt("styles list").max_height(most).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut before: Option<&Style> = None;
            for (i, style) in family.styles.iter().enumerate() {
                if lines && before.is_none_or(|b| !family.in_line(b, style)) {
                    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(HEAD))).1;
                    if ui.is_rect_visible(rect) {
                        let text = beside(&page.doc.font, family, style);
                        let at = pos2(rect.left() + gap::S, rect.center().y);
                        kit::lay_line(ui, at, &text, bold(size::SMALL), look.quiet, rect.width() - 2.0 * gap::S);
                    }
                }
                before = Some(style);
                let rect = ui.allocate_space(vec2(ui.available_width(), high)).1;
                let id = ui.scope_id().with(("style", i));
                let asked = follow == Some(i);
                if asked || shown == Some(i) {
                    ui.scroll_to_rect(rect, None);
                }
                // The row with the keyboard is there out of sight too, so that it keeps it.
                if !ui.is_rect_visible(rect) && !asked && !ui.memory(|m| m.has_focus(id)) {
                    continue;
                }
                if let Some(act) = row(ui, cx, page, (i, style), (rect, id), (held == Some(i), asked)) {
                    picked = Some((i, act));
                }
            }
        });
        picked
    }

    /// The button that adds a style, with what one can add.
    fn add(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, page: Page<'_>) {
        let held = cx.focus.weight;
        let weights = add::choices(page.doc, held, page.words);
        let mut choices: Vec<Choice<Add>> = weights.into_iter().map(|(which, text)| Choice::new(Add::Weight(which), text)).collect();
        let here = add::here(page.doc, page.family, held, page.words);
        if let Some((name, _)) = &here {
            choices.push(Choice::new(Add::Here, fill(page.own.here.as_str(), "name", name)));
        }
        if !choices.is_empty() {
            choices.push(Choice::separator());
        }
        choices.push(Choice::new(Add::Font, page.own.from_font.as_str().to_string()));
        let name = page.own.add.as_str();
        let button = kit::button(ui, name, true, true);
        match kit::picked(Menu::new(name.to_string()).opened_by(&button, Trigger::Click).pick(ui, &choices).picked, ui) {
            Some(Add::Weight(which)) => match add::ready(&cx.view, which, held, &self.stems, page.words) {
                Some(Ok((plan, command))) => self.send(cx, command, add::place(page.doc, &plan)),
                Some(Err(why)) => cx.say(why),
                None => {}
            },
            Some(Add::Here) => {
                if let Some((_, command)) = here {
                    self.chosen = None;
                    cx.edit(command);
                }
            }
            Some(Add::Font) => {
                self.copied = Some((page.doc.id, page.doc.font.masters.iter().map(|m| m.id.clone()).collect()));
                cx.run("dialog.open", json!({ "dialog": "fontInfo.addOtherFont", "params": {} }));
            }
            None => {}
        }
    }

    /// The values of the held style.
    fn fields(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, page: Page<'_>, style: &Style) {
        let Page { doc, family, words, own } = page;
        let id = cx.slot.with(("styles list", style.instance, style.weight.drawn.clone()));
        let label = fill(words.style_step.as_str(), "name", &style.weight.name);
        let mut done: Result<Option<CommandRef>, Stays> = Ok(None);
        let mut moved: Option<(CommandRef, Vec<f64>)> = None;
        let mut said: Option<&str> = None;

        ui.add_space(gap::M);
        let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
        if self.rename {
            ui.scroll_to_rect(rect, None);
        }
        let typed = kit::typed(ui, rect, id.with("name"), words.style_name.as_str(), &style.weight.name, "", self.rename);
        if typed.has_focus {
            self.rename = false;
        }
        if let Some(name) = typed.entered.as_deref().map(str::trim).filter(|n| !n.is_empty() && *n != style.weight.name) {
            if let Some(chosen) = &mut self.chosen {
                chosen.name = name.to_string();
            }
            done = Ok(Some(family::rename(&doc.font, style, name, &label)));
        }

        if family.along.is_some() {
            ui.add_space(gap::S);
            let drawn = style.weight.drawn.is_some();
            if let Some(to) = drawn_choice(ui, drawn, words, own).filter(|to| *to != drawn) {
                done = family::set_drawn(doc, family, style, to, &label);
            }
        }

        ui.add_space(gap::XS);
        if let Some((index, instance)) = style.instance.and_then(|i| Some((i, doc.font.instances.get(i)?))) {
            let class = |text: &str, most: f64| typed_number(text).map(f64::round).filter(|v| (1.0..=most).contains(v));
            if let Some(text) = field(ui, id.with("number"), words.style_number.as_str(), &number(style.class)) {
                match class(&text, 1000.0) {
                    Some(v) => {
                        let params = json!({ "instances": [{ "index": index }], "weightClass": v });
                        done = Ok(Some(CommandRef::with_params("font.instance.setWeightClass", params)));
                    }
                    None => said = Some(words.number_range.as_str()),
                }
            }
            let now = names::width_class(axes::instance_class_value(instance, "wdth"));
            if let Some(text) = field(ui, id.with("width"), own.width.as_str(), &now.to_string()) {
                match class(&text, 9.0) {
                    Some(v) => {
                        let params = json!({ "instances": [{ "index": index }], "widthClass": v });
                        done = Ok(Some(CommandRef::with_params("font.instance.setWidthClass", params)));
                    }
                    None => said = Some(own.width_range.as_str()),
                }
            }
        }

        for (i, axis) in doc.font.axes.iter().enumerate() {
            let name = if axis.name.is_empty() { &axis.tag } else { &axis.name };
            let now = number(axes::design_value(&style.weight.location, i));
            let Some(text) = field(ui, id.with(("place", i)), name, &now) else { continue };
            match typed_number(&text) {
                Some(v) => match family::place(doc, family, style, (i, axis.tag.as_str()), v, &label) {
                    Ok(command) => moved = Some((command, family::moved(style, i, v))),
                    Err(stays) => done = Err(stays),
                },
                None => said = Some(words.no_number.as_str()),
            }
        }

        if let Some(button) = family::bold_button(&doc.font, family, style) {
            let mut choices = vec![Choice::new(NOTHING, words.bold_nothing.as_str().to_string())];
            choices.extend(button.offers.into_iter().map(|(i, name)| Choice::new(i, name)));
            let at = line(ui, words.bold_button.as_str(), 0.55);
            let picked = kit::part(ui, at, "bold button", Layout::left_to_right(Align::Center), |ui| {
                kit::pick(ui, words.bold_button.as_str(), &button.now.unwrap_or(NOTHING), &choices, at.width())
            });
            if let Some(to) = picked {
                done = Ok(family::set_bold(&doc.font, button.index, Some(to).filter(|i| *i != NOTHING), &label));
            }
        }

        ui.add_space(gap::S);
        if family::can_go(doc, family, style) && kit::row(ui, None, own.take_out.as_str(), "", false).clicked() {
            done = family::take_out(doc, family, style, &label).map(Some);
        }

        if let Some(text) = said {
            cx.say(text);
        }
        if let Some((command, place)) = moved {
            self.send(cx, command, place);
        }
        run(cx, page, done);
    }
}

/// Runs what a control gave, or says why the style stays as it is.
fn run(cx: &mut PlaceCx<'_>, page: Page<'_>, done: Result<Option<CommandRef>, Stays>) {
    match done {
        Ok(Some(command)) => family::edit(cx, command, page.words),
        Ok(None) => {}
        Err(stays) => cx.say(stays.text(page.words)),
    }
}

/// The row of a style; `on` when it is held, `asked` when it is to have the keyboard.
fn row(
    ui: &mut Ui,
    cx: &mut PlaceCx<'_>,
    page: Page<'_>,
    (i, style): (usize, &Style),
    (rect, id): (Rect, Id),
    (on, asked): (bool, bool),
) -> Option<Act> {
    let look = Look::of(ui);
    let words = page.words;
    let name = style.weight.name.as_str();
    let check = Rect::from_min_size(rect.min, vec2(size::icon_button(), rect.height()));
    let area = Rect::from_min_max(pos2(check.right(), rect.top()), rect.max);
    let response = kit::press_on(ui, area, id, &fill(words.style_row.as_str(), "name", name), true, on);
    if asked {
        response.request_focus();
    }
    if on || response.hovered() {
        ui.painter().rect_filled(rect, look.radius, if on { look.soft } else { look.hover });
    }
    kit::controls::focus_ring(ui, &response, area.shrink(2.0), look);
    // A drawing no style is made of becomes no file.
    if let Some(index) = style.instance {
        kit::part(ui, check, ("exports", i), Layout::left_to_right(Align::Center), |ui| {
            exports_check(ui, cx, index);
        });
    }

    let y = rect.center().y;
    let drawn = style.weight.drawn.is_some();
    let dot = pos2(area.left() + DOT, y);
    if drawn {
        ui.painter().circle_filled(dot, DOT, look.dot_drawn);
    } else {
        ui.painter().circle_stroke(dot, DOT - 0.5, Stroke::new(1.0, look.dot));
    }
    // Along another axis a drawing alone has no weight number.
    let axis = page.family.along.and_then(|i| page.doc.font.axes.get(i));
    let numbered = style.instance.is_some() || axis.is_none_or(|a| a.tag == "wght");
    let class = if numbered { number(style.class.round()) } else { String::new() };
    let class = say(ui, pos2(rect.right() - gap::S, y), Align2::RIGHT_CENTER, &class, font(size::SMALL), look.quiet);
    let left = dot.x + DOT + gap::S;
    let (face, colour) = if on { (bold(size::TEXT), look.hold) } else { (font(size::TEXT), look.text) };
    kit::lay_line(ui, pos2(left, y), if name.is_empty() { "–" } else { name }, face, colour, class.left() - gap::XS - left);

    let made = if drawn { &words.drawn_choice } else { &words.calculated_choice };
    let response = response.on_hover_text(format!("{name}  {}", made.as_str()));
    if response.has_focus() {
        let arrows = EventFilter { vertical_arrows: true, ..EventFilter::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
        let pressed = |key: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if pressed(Key::ArrowDown) {
            return Some(Act::Step { down: true });
        }
        if pressed(Key::ArrowUp) {
            return Some(Act::Step { down: false });
        }
    }
    let picked = Menu::context(name.to_string(), &response).id_salt(("style menu", i)).pick(ui, &menu(page, style)).picked;
    picked.or_else(|| response.clicked().then_some(Act::Hold))
}

/// What a right click on a style offers.
fn menu(page: Page<'_>, style: &Style) -> Vec<Choice<Act>> {
    let Page { doc, family, words, own } = page;
    let mut choices = vec![Choice::new(Act::Rename, own.rename.as_str().to_string()), Choice::separator()];
    if family.along.is_some() {
        let drawn = style.weight.drawn.is_some();
        choices.push(Choice::new(Act::Drawn(true), words.drawn_choice.as_str().to_string()).checked(drawn));
        choices.push(Choice::new(Act::Drawn(false), words.calculated_choice.as_str().to_string()).checked(!drawn));
        choices.push(Choice::separator());
    }
    choices.push(Choice::new(Act::TakeOut, own.take_out.as_str().to_string()).enabled(family::can_go(doc, family, style)));
    choices
}

/// Drawn or calculated: beside each other, or as a list where the panel is too narrow for the words.
fn drawn_choice(ui: &mut Ui, now: bool, words: &WeightsWords, own: &ListWords) -> Option<bool> {
    let choices = [(true, words.drawn_choice.as_str(), ""), (false, words.calculated_choice.as_str(), "")];
    let colour = Look::of(ui).text;
    let wide: f32 = choices.iter().map(|(_, text, _)| kit::lay(ui.painter(), text, font(size::TEXT), colour).size().x + 2.0 * gap::M).sum();
    if wide + 4.0 <= ui.available_width() {
        return kit::segments(ui, now, &choices);
    }
    let entries: Vec<Choice<bool>> = choices.iter().map(|(value, text, _)| Choice::new(*value, (*text).to_string())).collect();
    kit::pick(ui, own.made.as_str(), &now, &entries, ui.available_width())
}

/// A line with `label` at its left; returns the room at its right, `part` of the width.
fn line(ui: &mut Ui, label: &str, part: f32) -> Rect {
    ui.add_space(gap::XS);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
    let at = Rect::from_min_max(pos2(rect.right() - rect.width() * part, rect.top()), rect.max);
    kit::lay_line(ui, rect.left_center(), label, font(size::TEXT), Look::of(ui).text, at.left() - rect.left() - gap::XS);
    at
}

/// A label with a field for a number after it. Returns what was typed.
fn field(ui: &mut Ui, id: Id, label: &str, value: &str) -> Option<String> {
    let at = line(ui, label, 0.36);
    kit::typed_number(ui, at, id, label, value, "", false).entered
}
