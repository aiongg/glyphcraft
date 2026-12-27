//! 23.2.13 Smart Filter: rules that say which glyphs a filter has, and how many those are.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use egui::{Align, Layout, Rect, Sense, UiBuilder, pos2, vec2};
use glyphcraft_glyphquery::{Filter, GroupKind, Property, Rule, RuleOp, RuleTree, RuleValue};
use glyphcraft_kit::controls::{fresh, icon_button, pick, words};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::ColorLabel;
use glyphcraft_kit::engine::model::glyphdata::Category;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, Value, gap, json, size};
use glyphcraft_widgets::choose::{Row, choose};
use glyphcraft_widgets::fields::{self, Num};
use glyphcraft_widgets::glyph_cell::{COLORS, label_color};
use glyphcraft_widgets::{Asked, form};

use super::super::path;
use super::rules::{ABOUT, About, Line, Lines, Reads, What, about, number_in, number_ops, number_rule};
use super::{LETTER, Named, sentence, strip};

/// The height of a rule, and how far the rules of a group stand in from it.
const RULE: f32 = size::CONTROL + gap::XS;
const INDENT: f32 = 20.0;
/// How many levels are drawn further in; deeper ones stay below each other.
const LEVELS: usize = 8;
/// The width of what a rule asks for, of its comparison and of a group's join.
const ASKS: f32 = 190.0;
const COMPARES: f32 = 116.0;
const JOIN: f32 = 72.0;
/// The most letters of a value.
const MOST: usize = 1000;
/// What stands under the rules: the number of glyphs and their letters.
const FOOT: f32 = gap::S + size::CONTROL + gap::XS + LETTER + gap::S;

const JOINS: [GroupKind; 3] = [GroupKind::All, GroupKind::Any, GroupKind::None];
/// The cases as the engine names them.
const CASES: [(&str, &str); 6] =
    [("Uppercase", "upper"), ("Lowercase", "lower"), ("Small Caps", "smallCaps"), ("Minor", "minor"), ("No Case", "noCase"), ("Other", "other")];

#[derive(Default)]
pub struct Smart {
    named: Named,
    rules: Lines,
    choices: Rc<RefCell<Choices>>,
    /// The rules that were checked last, and what is wrong with them.
    checked: Option<(RuleTree, Problem)>,
    count: Asked,
    /// The line to scroll to, once.
    reveal: Option<usize>,
}

#[derive(Clone, Default, PartialEq)]
enum Problem {
    #[default]
    None,
    /// A typed condition still has no text.
    Waiting,
    Wrong(String),
}

/// A value of a rule and how it is shown.
#[derive(Clone)]
struct Choice {
    name: String,
    value: String,
}

/// What the font has to choose from.
#[derive(Default)]
struct Choices {
    categories: Vec<Choice>,
    scripts: Vec<Choice>,
    tags: Vec<Choice>,
}

impl Choices {
    fn read(session: &mut Session) -> Choices {
        let answer = session.query("fontView.queryGlyphs", &json!({ "sidebar": true, "knownCompatibility": true })).unwrap_or_default();
        let sections = || answer.get("sidebar").and_then(Value::as_array).into_iter().flatten();
        let under = |entry: &Value| entry.get("children").and_then(Value::as_array).cloned().unwrap_or_default();
        let named = |entry: &Value, section: &str| {
            let name = entry.get("label").and_then(Value::as_str)?.to_owned();
            let kind = entry.get("kind").and_then(Value::as_str)?;
            let value = path(entry).strip_prefix(section)?.to_owned();
            ["category", "subcategory", "case", "script"].contains(&kind).then_some(Choice { name, value })
        };
        let mut categories: Vec<Choice> = Vec::new();
        let mut scripts = Vec::new();
        for section in sections() {
            match path(section).as_str() {
                "categories" => {
                    for entry in under(section) {
                        let Some(own) = named(&entry, "categories/") else { continue };
                        let children = under(&entry).iter().filter_map(|child| named(child, "categories/")).collect::<Vec<_>>();
                        let children = children.into_iter().map(|child| Choice { name: format!("{} › {}", own.name, child.name), ..child });
                        categories.extend(std::iter::once(own.clone()).chain(children));
                    }
                }
                "languages" => scripts.extend(under(section).iter().filter_map(|entry| named(entry, "languages/"))),
                _ => {}
            }
        }
        for category in Category::ALL {
            if !categories.iter().any(|choice| choice.value == category.as_str()) {
                categories.push(Choice { name: category.as_str().to_owned(), value: category.as_str().to_owned() });
            }
        }
        let tags: BTreeSet<String> =
            session.font().map(|font| font.glyphs.iter().flat_map(|glyph| glyph.info.tags.iter().cloned()).collect()).unwrap_or_default();
        Choices { categories, scripts, tags: tags.into_iter().map(|tag| Choice { name: tag.clone(), value: tag }).collect() }
    }

    /// The values of a property that has some; empty for one that is typed.
    fn of(&self, property: Property) -> &[Choice] {
        match property {
            Property::Category => &self.categories,
            Property::Script => &self.scripts,
            Property::Tags => &self.tags,
            _ => &[],
        }
    }

    /// The rule one starts with when `reads` is chosen.
    fn first(&self, reads: Reads) -> Rule {
        let mut rule = reads.rule();
        if let (Some(first), RuleValue::Text(text)) = (self.of(rule.property).first(), &mut rule.value) {
            first.value.clone_into(text);
        }
        rule
    }
}

/// What a click in the list does to it.
enum Change {
    Rule(Option<usize>),
    Group(Option<usize>),
    Remove(usize),
}

impl Smart {
    fn problem(&self) -> &Problem {
        self.checked.as_ref().map_or(&Problem::Waiting, |(_, problem)| problem)
    }

    /// Checks the rules when they are others.
    fn check(&mut self) {
        let tree = self.rules.tree();
        if self.checked.as_ref().is_some_and(|(checked, _)| *checked == tree) {
            return;
        }
        let empty = |line: &Line| match &line.what {
            What::Rule(rule) => rule.property == Property::Custom && matches!(&rule.value, RuleValue::Text(text) if text.trim().is_empty()),
            What::Group(_) => false,
        };
        let problem = if self.rules.lines.iter().any(empty) {
            Problem::Waiting
        } else {
            RuleTree::from_json(&tree.to_json()).map_or_else(|e| Problem::Wrong(sentence(&e)), |_| Problem::None)
        };
        self.checked = Some((tree, problem));
    }

    /// The rules and groups, each with what adds to it or takes it away.
    fn list(&mut self, ui: &mut Ui) -> Option<Change> {
        let choices = self.choices.borrow();
        let count = self.rules.lines.len();
        let mut change = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let (mut list, height) = form::listing_above(ui, FOOT, RULE, count);
        let room = form::listing_room(ui, FOOT);
        // There is no room yet while craft measures the dialog.
        if let Some(line) = self.reveal.filter(|_| room > 0.0) {
            self.reveal = None;
            list = list.vertical_scroll_offset((line.saturating_add(2) as f32 * height - room).max(0.0));
        }
        let takes_rule = self.rules.takes_rule();
        list.show_rows(ui, height, count, |ui, shown| {
            for at in shown {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (goes, takes_group) = (self.rules.lets_go(at), self.rules.takes_group(Some(at)));
                let Some(line) = self.rules.lines.get_mut(at) else { continue };
                let level = line.depth.min(LEVELS);
                // A line at the left of the rules that are in a group.
                for level in 0..level {
                    let x = rect.left() + level as f32 * INDENT + INDENT / 2.0;
                    ui.painter().vline(x, rect.y_range(), egui::Stroke::new(1.0, Look::of(ui).line));
                }
                let own = Rect::from_min_max(pos2(rect.left() + level as f32 * INDENT, rect.top()), rect.max);
                let mut row = ui.new_child(UiBuilder::new().max_rect(own).layout(Layout::right_to_left(Align::Center)).id_salt(line.id));
                row.spacing_mut().item_spacing.x = gap::XS;
                match &mut line.what {
                    What::Rule(rule) => {
                        if icon_button(&mut row, "minus", "Remove Rule", goes) {
                            change = Some(Change::Remove(at));
                        }
                        let room = row.available_rect_before_wrap();
                        let mut row = row.new_child(UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Align::Center)));
                        row.spacing_mut().item_spacing.x = gap::XS;
                        rule_row(&mut row, rule, &choices);
                    }
                    What::Group(kind) => {
                        if icon_button(&mut row, "minus", "Remove Group, Keep Its Rules", goes) {
                            change = Some(Change::Remove(at));
                        }
                        if let Some(added) = adders(&mut row, Some(at), takes_rule, takes_group) {
                            change = Some(added);
                        }
                        let room = row.available_rect_before_wrap();
                        let mut row = row.new_child(UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Align::Center)));
                        join(&mut row, kind);
                    }
                }
            }
        });
        change
    }

    /// The number of glyphs the rules find, and the first of them.
    fn found(&self, ui: &mut Ui, cx: &Cx<'_>) {
        let look = Look::of(ui);
        let mut said = String::new();
        let mut first = Vec::new();
        let mut wrong = None;
        match (self.problem(), &self.checked) {
            (Problem::Wrong(problem), _) => wrong = Some(problem.clone()),
            (Problem::None, Some((tree, _))) => {
                // Whether masters are compatible is found out for every glyph only when a rule asks for it.
                let asks = |line: &Line| match &line.what {
                    What::Rule(Rule { property: Property::Custom, value: RuleValue::Text(text), .. }) => text.contains("Compatible"),
                    What::Rule(rule) => rule.property == Property::MasterCompatible,
                    What::Group(_) => false,
                };
                let known = !self.rules.lines.iter().any(asks);
                let params = json!({ "rules": tree.to_json(), "master": cx.master(), "knownCompatibility": known });
                if let Some(answer) = self.count.get(ui, cx, "fontView.queryGlyphs", &params) {
                    let number = |key: &str| answer.get(key).and_then(Value::as_u64).unwrap_or(0);
                    said = format!("{} of {}", number("count"), number("total"));
                    let names = answer.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
                    // No window is wider than so many letters.
                    first = names.take(200).map(str::to_owned).collect();
                } else {
                    wrong = self.count.refused();
                }
            }
            _ => {}
        }
        ui.add_space(gap::S);
        form::row(ui, "Number of glyphs", |ui| {
            let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
            match wrong {
                Some(problem) => {
                    words(ui, rect, &problem, look.warn);
                    response.on_hover_text(problem);
                }
                None => words(ui, rect, &said, look.text),
            }
        });
        ui.add_space(gap::XS);
        strip(ui, cx, &first);
    }
}

/// How the rules of a group are joined.
fn join(ui: &mut Ui, kind: &mut GroupKind) {
    ui.spacing_mut().item_spacing.x = gap::S;
    let now = JOINS.iter().position(|one| one == kind).unwrap_or(0);
    let names = ["All", "Any", "None"].map(str::to_owned);
    if let Some(join) = pick(ui, "Join", now, &names, JOIN).and_then(|at| JOINS.get(at)) {
        *kind = *join;
    }
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    words(ui, rect, "of these", Look::of(ui).quiet);
}

/// The buttons that add to the group at `at`, from the right.
fn adders(ui: &mut Ui, at: Option<usize>, rule: bool, group: bool) -> Option<Change> {
    let group = icon_button(ui, "folder", "Add Group", group).then_some(Change::Group(at));
    let rule = icon_button(ui, "plus", "Add Rule", rule).then_some(Change::Rule(at));
    group.or(rule)
}

fn rule_row(ui: &mut Ui, rule: &mut Rule, choices: &Choices) {
    let now = about(rule);
    let names: Vec<String> = ABOUT.iter().map(|about| about.name.to_owned()).collect();
    let picked = pick(ui, "Property", now, &names, ASKS.min(ui.available_width() * 0.45)).filter(|at| *at != now);
    if let Some(About { reads, .. }) = picked.and_then(|at| ABOUT.get(at)) {
        *rule = choices.first(*reads);
        return;
    }
    let Some(About { reads, .. }) = ABOUT.get(now) else { return };
    if let Some(answer) = reads.answer(rule) {
        let names = ["Yes", "No"].map(str::to_owned);
        if let Some(at) = pick(ui, "Value", usize::from(!answer), &names, COMPARES) {
            *rule = reads.answered(at == 0);
        }
        return;
    }
    if let Reads::Number(attribute) = reads {
        let Some((op, number)) = number_in(rule, attribute) else { return };
        let picked = compares(ui, op, number_ops());
        let entered = Num::new("Value", number).show(ui, ui.available_width());
        if picked.is_some() || entered.is_some() {
            *rule = number_rule(attribute, picked.unwrap_or(op), entered.unwrap_or(number));
        }
        return;
    }
    if rule.property == Property::Custom {
        if let RuleValue::Text(text) = &mut rule.value {
            let width = ui.available_width();
            fields::typing(ui, "Value", text, "name beginswith \"a\"", MOST, None, width);
        }
        return;
    }
    if let Some(op) = compares(ui, rule.op, rule.property.ops()) {
        rule.op = op;
    }
    value(ui, rule, choices);
}

/// The comparison of a rule; gives another one that was chosen.
fn compares(ui: &mut Ui, now: RuleOp, ops: &[RuleOp]) -> Option<RuleOp> {
    let names: Vec<String> = ops.iter().map(|op| op.label().to_owned()).collect();
    let at = ops.iter().position(|op| *op == now).unwrap_or(0);
    pick(ui, "Comparison", at, &names, COMPARES).and_then(|at| ops.get(at).copied())
}

fn value(ui: &mut Ui, rule: &mut Rule, choices: &Choices) {
    let width = ui.available_width();
    let kind = rule.property.value_kind();
    let whole = matches!(rule.op, RuleOp::Is | RuleOp::IsNot);
    let given = choices.of(rule.property);
    match &mut rule.value {
        RuleValue::Number(number) if kind == "number" => {
            if let Some(entered) = Num::new("Value", *number).show(ui, width) {
                *number = entered;
            }
        }
        RuleValue::Number(_) | RuleValue::NotSet => {
            let now = match rule.value {
                RuleValue::Number(index) => (index.max(0.0) as usize).saturating_add(1),
                _ => 0,
            };
            let row = |name: &str| Row { name: name.to_owned(), ..Row::default() };
            let rows: Vec<Row> = std::iter::once("No Color").chain(COLORS).map(row).collect();
            let paint = |painter: &egui::Painter, at: usize, rect: Rect| {
                if let Some(index) = at.checked_sub(1).and_then(|index| u8::try_from(index).ok()) {
                    painter.circle_filled(rect.center(), 5.0, label_color(ColorLabel::Index(index)));
                }
            };
            if let Some(at) = choose(ui, "Value", now, &rows, true, width, Some(&paint)) {
                rule.value = at.checked_sub(1).map_or(RuleValue::NotSet, |index| RuleValue::Number(index as f64));
            }
        }
        RuleValue::Text(text) if kind == "case" => {
            let cases: Vec<Choice> = CASES.iter().map(|(name, value)| Choice { name: (*name).to_owned(), value: (*value).to_owned() }).collect();
            one_of(ui, text, &cases, width);
        }
        RuleValue::Text(text) if kind == "category" || whole && !given.is_empty() => one_of(ui, text, given, width),
        RuleValue::Text(text) => {
            let gray = if kind == "glyph" { "Name of a glyph" } else { "" };
            fields::typing(ui, "Value", text, gray, MOST, None, width);
        }
        RuleValue::Bool(_) => {}
    }
}

/// A menu of the values the font has; one it hasn't stays in it while it counts.
fn one_of(ui: &mut Ui, value: &mut String, choices: &[Choice], width: f32) {
    let at = choices.iter().position(|choice| choice.value == *value);
    let own = at.is_none().then(|| value.clone());
    let names: Vec<String> = choices.iter().map(|choice| choice.name.clone()).chain(own).collect();
    if let Some(choice) = pick(ui, "Value", at.unwrap_or(choices.len()), &names, width).and_then(|at| choices.get(at)) {
        choice.value.clone_into(value);
    }
}

impl Part for Smart {
    fn room(&self) -> Room {
        Room::Size([600.0, 420.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Some(filter) = self.named.begin(ui, cx, "smart") {
            if let Some(Filter::Smart { rules, .. }) = filter {
                self.rules = Lines::of(&rules);
            }
            let choices = Rc::clone(&self.choices);
            cx.work(move |session, _, _| {
                *choices.borrow_mut() = Choices::read(session);
                None
            });
        }
        if !self.named.begun {
            return;
        }
        self.named.row(ui);
        ui.add_space(gap::S);
        let (takes_rule, takes_group) = (self.rules.takes_rule(), self.rules.takes_group(None));
        let mut change = form::row(ui, "Rules", |ui| {
            let room = ui.available_rect_before_wrap();
            let mut end = ui.new_child(UiBuilder::new().max_rect(room).layout(Layout::right_to_left(Align::Center)));
            end.spacing_mut().item_spacing.x = gap::XS;
            let added = adders(&mut end, None, takes_rule, takes_group);
            let rest = end.available_rect_before_wrap();
            join(&mut ui.new_child(UiBuilder::new().max_rect(rest).layout(Layout::left_to_right(Align::Center))), &mut self.rules.join);
            ui.advance_cursor_after_rect(room);
            added
        });
        ui.add_space(gap::XS);
        change = self.list(ui).or(change);
        self.check();
        self.found(ui, cx);
        if let Some(change) = change.filter(|_| fresh(ui)) {
            match change {
                Change::Rule(at) => self.reveal = Some(self.rules.add_rule(at)),
                Change::Group(at) => self.reveal = Some(self.rules.add_group(at)),
                Change::Remove(at) => self.rules.remove(at),
            }
            ui.ctx().request_repaint();
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Done" || self.named.ready() && *self.problem() == Problem::None
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if button != "Done" {
            return true;
        }
        self.check();
        if !self.ready(button, cx) {
            return false;
        }
        self.named.keep(cx, "fontView.addSmartFilter", "rules", self.rules.tree().to_json());
        true
    }
}
