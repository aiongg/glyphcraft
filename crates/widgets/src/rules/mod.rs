//! Rules that say which glyphs something is for: those of a smart filter, of a guide, of an extra metric line. A row with
//! the join of all of them and a **+**, and below it the rules and groups as a list.

mod lines;
mod read;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use egui::{Align, Rect, Sense, UiBuilder, pos2, vec2};
use glyphcraft_glyphquery::{GroupKind, Property, QueryError, Rule, RuleOp, RuleTree, RuleValue};
use glyphcraft_kit::controls::{fresh, icon_button, words};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::engine::model::ColorLabel;
use glyphcraft_kit::engine::model::glyphdata::Category;
use glyphcraft_kit::labels;
use glyphcraft_kit::tongue::{Label, ours, own, t};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Cx, Look, Ui, Value, gap, json, size};

use crate::acting::path;
use crate::blocks::Tabs;
use crate::choose::{Row, choose_label, menu};
use crate::fields::{self, Num};
use crate::form;
use crate::glyph_cell::label_color;

use lines::{About, Reads, about};
pub use lines::{Line, Lines, What};

/// The height of a rule, and how far the rules of a group stand in from it.
fn rule_high() -> f32 {
    size::control() + gap::xs()
}
/// A dialog has room for as many rules, so that the menus of the first one have room too.
const LEAST: usize = 4;
const INDENT: f32 = 20.0;
/// How many levels are drawn further in; deeper ones stay below each other.
const LEVELS: usize = 8;
/// The width of what a rule asks for, of its comparison and of a group's join.
const ASKS: f32 = 190.0;
const COMPARES: f32 = 116.0;
const JOIN: f32 = 72.0;
/// The most letters of a value.
const MOST: usize = 1000;

/// The widths of a rule where the join stands first.
const ASKS_MATCHING: f32 = 150.0;
const COMPARES_MATCHING: f32 = 104.0;
/// The same in a narrow dialog.
const ASKS_FITTED: f32 = 112.0;
const COMPARES_FITTED: f32 = 104.0;

const JOINS: [GroupKind; 3] = [GroupKind::All, GroupKind::Any, GroupKind::None];
/// The cases as the engine names them.
const CASES: [(&str, &str); 6] =
    [("Uppercase", "upper"), ("Lowercase", "lower"), ("Small Caps", "smallCaps"), ("Minor", "minor"), ("No Case", "noCase"), ("Other", "other")];

/// The rules while they are edited. Until [`Rules::begin`] they are those of a new smart filter.
#[derive(Default)]
pub struct Rules {
    lines: Lines,
    choices: Rc<RefCell<Choices>>,
    /// The rules that were checked last, and what is wrong with them.
    checked: Option<(RuleTree, Problem)>,
    /// The line to scroll to, once.
    reveal: Option<usize>,
    /// The join stands first, as buttons side by side, and each rule has a **+** of its own.
    matching: bool,
    /// The list is as high as its rules, and what stands under it gets the rest of the room.
    fitted: bool,
}

/// Why the engine refuses a name, a text or a rule, in English.
pub fn sentence(error: &QueryError) -> String {
    let words = error.to_string();
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

#[derive(Clone, Default, PartialEq)]
pub enum Problem {
    #[default]
    None,
    /// A typed condition or a list still has no text.
    Waiting,
    /// Why the engine refuses them, in English.
    Wrong(String),
}

/// A value of a rule and what it is called.
#[derive(Clone)]
struct Choice {
    /// A tag as the font has it, else a word of the app in English.
    name: String,
    /// The category that holds it, if any.
    within: Option<String>,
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
            ["category", "subcategory", "case", "script"].contains(&kind).then_some(Choice { name, within: None, value })
        };
        let mut categories: Vec<Choice> = Vec::new();
        let mut scripts = Vec::new();
        for section in sections() {
            match path(section).as_str() {
                "categories" => {
                    for entry in under(section) {
                        let Some(own) = named(&entry, "categories/") else { continue };
                        let children = under(&entry).iter().filter_map(|child| named(child, "categories/")).collect::<Vec<_>>();
                        let children = children.into_iter().map(|child| Choice { within: Some(own.name.clone()), ..child });
                        categories.extend(std::iter::once(own.clone()).chain(children));
                    }
                }
                "languages" => scripts.extend(under(section).iter().filter_map(|entry| named(entry, "languages/"))),
                _ => {}
            }
        }
        for category in Category::ALL {
            if !categories.iter().any(|choice| choice.value == category.as_str()) {
                categories.push(Choice { name: category.as_str().to_owned(), within: None, value: category.as_str().to_owned() });
            }
        }
        let tags: BTreeSet<String> =
            session.font().map(|font| font.glyphs.iter().flat_map(|glyph| glyph.info.tags.iter().cloned()).collect()).unwrap_or_default();
        Choices { categories, scripts, tags: tags.into_iter().map(|tag| Choice { name: tag.clone(), within: None, value: tag }).collect() }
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
    After(usize),
    Remove(usize),
}

impl Rules {
    /// Rules of a dialog of their own: *Match All, Any or None* first, and every rule with what adds one after it.
    pub fn matching() -> Rules {
        Rules { matching: true, ..Rules::default() }
    }

    /// The list as high as its rules, where the room of the dialog belongs to what stands under it.
    pub fn fitted(self) -> Rules {
        Rules { fitted: true, ..self }
    }

    /// Starts with `lines`, or with those there are, and reads what the font has to choose from.
    pub fn begin(&mut self, cx: &Cx<'_>, lines: Option<Lines>) {
        if let Some(lines) = lines {
            self.lines = lines;
        }
        let choices = Rc::clone(&self.choices);
        cx.work(move |session, _, _| {
            *choices.borrow_mut() = Choices::read(session);
            None
        });
    }

    pub fn lines(&self) -> &Lines {
        &self.lines
    }

    /// The rules of a smart filter as the engine takes them.
    pub fn tree(&self) -> RuleTree {
        self.lines.tree()
    }

    /// The row Rules and the list, which leaves room for something `foot` high under it.
    pub fn show(&mut self, ui: &mut Ui, foot: f32) {
        let (takes_rule, takes_group) = (self.lines.takes_rule(), self.lines.takes_group(None));
        let matching = self.matching;
        let mut change = form::row(ui, if matching { "Match" } else { "Rules" }, |ui| {
            let room = ui.available_rect_before_wrap();
            let mut end = ui.new_child(UiBuilder::new().max_rect(room).layout(way::from_end(Align::Center)));
            end.spacing_mut().item_spacing.x = gap::xs();
            let added = adders(&mut end, None, takes_rule, takes_group);
            let rest = end.available_rect_before_wrap();
            if self.lines.lines.is_empty() {
                words(ui, rest, "Every letter", Look::of(ui).quiet);
            } else {
                let mut row = ui.new_child(UiBuilder::new().max_rect(rest).layout(way::from_start(Align::Center)));
                if matching {
                    let now = JOINS.iter().position(|one| *one == self.lines.join);
                    if let Some(join) = Tabs::new("Match", &["All", "Any", "None"], now).fitted().show(&mut row).and_then(|at| JOINS.get(at)) {
                        self.lines.join = *join;
                    }
                } else {
                    join(&mut row, &mut self.lines.join);
                }
            }
            ui.advance_cursor_after_rect(room);
            added
        });
        ui.add_space(gap::xs());
        change = self.list(ui, foot).or(change);
        self.check();
        if let Some(change) = change.filter(|_| fresh(ui)) {
            match change {
                Change::Rule(at) => self.reveal = Some(self.lines.add_rule(at)),
                Change::Group(at) => self.reveal = Some(self.lines.add_group(at)),
                Change::Remove(at) => self.lines.remove(at),
                Change::After(at) => self.reveal = Some(self.lines.add_after(at)),
            }
            ui.ctx().request_repaint();
        }
    }

    pub fn problem(&self) -> &Problem {
        self.checked.as_ref().map_or(&Problem::Waiting, |(_, problem)| problem)
    }

    /// Checks the rules when they are others.
    pub fn check(&mut self) {
        let tree = self.lines.tree();
        if self.checked.as_ref().is_some_and(|(checked, _)| *checked == tree) {
            return;
        }
        let empty = |line: &Line| match &line.what {
            What::Rule(rule) => {
                (rule.property == Property::Custom || takes_list(rule)) && matches!(&rule.value, RuleValue::Text(text) if text.trim().is_empty())
            }
            What::Group(_) => false,
        };
        let problem = if self.lines.lines.iter().any(empty) {
            Problem::Waiting
        } else {
            RuleTree::from_json(&tree.to_json()).map_or_else(|e| Problem::Wrong(sentence(&e)), |_| Problem::None)
        };
        self.checked = Some((tree, problem));
    }

    /// The rules and groups, each with what adds to it or takes it away.
    fn list(&mut self, ui: &mut Ui, foot: f32) -> Option<Change> {
        let choices = self.choices.borrow();
        let count = self.lines.lines.len();
        let mut change = None;
        ui.spacing_mut().item_spacing.y = 0.0;
        let (mut list, height, room) = if self.fitted {
            let room = form::room_above(ui, foot, count as f32 * rule_high());
            (egui::ScrollArea::vertical().auto_shrink(false).max_height(room).min_scrolled_height(0.0), rule_high(), room)
        } else {
            let (list, height) = form::listing_above(ui, foot, rule_high(), count.max(LEAST));
            (list, height, form::listing_room(ui, foot))
        };
        // There is no room yet while craft measures the dialog.
        if let Some(line) = self.reveal.filter(|_| room > 0.0) {
            self.reveal = None;
            list = list.vertical_scroll_offset((line.saturating_add(2) as f32 * height - room).max(0.0));
        }
        let (takes_rule, offered, matching) = (self.lines.takes_rule(), self.lines.offered, self.matching);
        let widths = match (self.fitted, matching) {
            (true, _) => (ASKS_FITTED, COMPARES_FITTED),
            (_, true) => (ASKS_MATCHING, COMPARES_MATCHING),
            _ => (ASKS, COMPARES),
        };
        list.show_rows(ui, height, count, |ui, shown| {
            for at in shown {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (goes, takes_group) = (self.lines.lets_go(at), self.lines.takes_group(Some(at)));
                let Some(line) = self.lines.lines.get_mut(at) else { continue };
                let level = line.depth.min(LEVELS);
                let way = Way::of(rect);
                // A line at the start of the rules that are in a group.
                for level in 0..level {
                    let x = rect.left() + level as f32 * INDENT + INDENT / 2.0;
                    ui.painter().vline(way.x(x), rect.y_range(), egui::Stroke::new(1.0, Look::of(ui).line));
                }
                let own = Rect::from_min_max(pos2(rect.left() + level as f32 * INDENT, rect.top()), rect.max);
                let mut row = ui.new_child(UiBuilder::new().max_rect(way.rect(own)).layout(way::from_end(Align::Center)).id_salt(line.id));
                row.spacing_mut().item_spacing.x = gap::xs();
                match &mut line.what {
                    What::Rule(rule) => {
                        if matching && icon_button(&mut row, "plus", "Add Rule", takes_rule) {
                            change = Some(Change::After(at));
                        }
                        if icon_button(&mut row, "minus", "Remove Rule", goes) {
                            change = Some(Change::Remove(at));
                        }
                        let room = row.available_rect_before_wrap();
                        let mut row = row.new_child(UiBuilder::new().max_rect(room).layout(way::from_start(Align::Center)));
                        row.spacing_mut().item_spacing.x = gap::xs();
                        rule_row(&mut row, offered, rule, &choices, widths);
                    }
                    What::Group(kind) => {
                        if icon_button(&mut row, "minus", "Remove Group, Keep Its Rules", goes) {
                            change = Some(Change::Remove(at));
                        }
                        if let Some(added) = adders(&mut row, Some(at), takes_rule, takes_group) {
                            change = Some(added);
                        }
                        let room = row.available_rect_before_wrap();
                        let mut row = row.new_child(UiBuilder::new().max_rect(room).layout(way::from_start(Align::Center)));
                        join(&mut row, kind);
                    }
                }
            }
        });
        change
    }
}

/// How the rules of a group are joined.
fn join(ui: &mut Ui, kind: &mut GroupKind) {
    ui.spacing_mut().item_spacing.x = gap::s();
    let now = JOINS.iter().position(|one| one == kind).unwrap_or(0);
    if let Some(join) = menu(ui, "Join", now, &["All", "Any", "None"], JOIN).and_then(|at| JOINS.get(at)) {
        *kind = *join;
    }
    let (rect, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    words(ui, rect, "of these", Look::of(ui).quiet);
}

/// The buttons that add to the group at `at`, from the end.
fn adders(ui: &mut Ui, at: Option<usize>, rule: bool, group: bool) -> Option<Change> {
    let group = icon_button(ui, "folder", "Add Group", group).then_some(Change::Group(at));
    let rule = icon_button(ui, "plus", "Add Rule", rule).then_some(Change::Rule(at));
    group.or(rule)
}

fn rule_row(ui: &mut Ui, offered: &[About], rule: &mut Rule, choices: &Choices, (asks, compare): (f32, f32)) {
    let now = about(offered, rule);
    let names: Vec<&'static str> = offered.iter().map(|about| about.name).collect();
    let picked = menu(ui, "Property", now, &names, asks.min(ui.available_width() * 0.45)).filter(|at| *at != now);
    if let Some(About { reads, .. }) = picked.and_then(|at| offered.get(at)) {
        *rule = choices.first(*reads);
        return;
    }
    let Some(About { reads, .. }) = offered.get(now) else { return };
    if let Some(answer) = reads.answer(rule) {
        if let Some(at) = menu(ui, "Value", usize::from(!answer), &["Yes", "No"], compare) {
            *rule = reads.answered(at == 0);
        }
        return;
    }
    if rule.property == Property::Custom {
        if let RuleValue::Text(text) = &mut rule.value {
            let width = ui.available_width();
            fields::typing(ui, "Value", text, own("name beginswith \"a\""), MOST, None, width);
        }
        return;
    }
    if let Some(op) = compares(ui, rule.op, rule.property.ops(), compare) {
        rule.op = op;
    }
    value(ui, rule, choices);
}

/// The comparison of a rule; gives another one that was chosen.
fn compares(ui: &mut Ui, now: RuleOp, ops: &[RuleOp], width: f32) -> Option<RuleOp> {
    let names: Vec<&'static str> = ops.iter().map(|op| op.label()).collect();
    let at = ops.iter().position(|op| *op == now).unwrap_or(0);
    menu(ui, "Comparison", at, &names, width).and_then(|at| ops.get(at).copied())
}

/// Whether the value of the rule is a list of words.
fn takes_list(rule: &Rule) -> bool {
    rule.op.as_str() == "inList"
}

fn value(ui: &mut Ui, rule: &mut Rule, choices: &Choices) {
    let width = ui.available_width();
    let kind = rule.property.value_kind();
    let whole = matches!(rule.op, RuleOp::Is | RuleOp::IsNot);
    let list = takes_list(rule);
    let property = rule.property;
    let given = choices.of(property);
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
            let names = labels::names(ui.ctx());
            let names = names.iter().map(|name| labels::shown(name).shown().to_owned());
            let rows: Vec<Row> = std::iter::once(t("No Color").to_owned()).chain(names).map(|name| Row { name, ..Row::default() }).collect();
            let paint = |painter: &egui::Painter, at: usize, rect: Rect| {
                if let Some(index) = at.checked_sub(1).and_then(|index| u8::try_from(index).ok()) {
                    labels::paint(painter, rect.center(), label_color(ColorLabel::Index(index)));
                }
            };
            if let Some(at) = choose_label(ui, "Value", now, &rows, width, &paint) {
                rule.value = at.checked_sub(1).map_or(RuleValue::NotSet, |index| RuleValue::Number(index as f64));
            }
        }
        RuleValue::Text(text) if kind == "case" => {
            let case = |(name, value): &(&str, &str)| Choice { name: (*name).to_owned(), within: None, value: (*value).to_owned() };
            let cases: Vec<Choice> = CASES.iter().map(case).collect();
            one_of(ui, text, &cases, false, width);
        }
        RuleValue::Text(text) if kind == "category" || whole && !given.is_empty() => one_of(ui, text, given, property == Property::Tags, width),
        RuleValue::Text(text) => {
            let gray = match kind {
                "glyph" => "Name of a glyph",
                _ if list => "Separate with spaces",
                _ => "",
            };
            fields::typing(ui, "Value", text, gray, MOST, None, width);
        }
        RuleValue::Bool(_) => {}
    }
}

/// A menu of the values the font has; one it hasn't stays in it while it counts. `tags`: they are names out of the font.
fn one_of(ui: &mut Ui, value: &mut String, choices: &[Choice], tags: bool, width: f32) {
    let at = choices.iter().position(|choice| choice.value == *value);
    let other = at.is_none().then(|| own(value.clone()));
    let named = |choice: &Choice| match &choice.within {
        _ if tags => own(choice.name.clone()),
        Some(within) => own(format!("{} › {}", ours(within), ours(&choice.name))),
        None => ours(choice.name.clone()),
    };
    let names: Vec<Label<'_>> = choices.iter().map(named).chain(other).collect();
    if let Some(choice) = menu(ui, "Value", at.unwrap_or(choices.len()), &names, width).and_then(|at| choices.get(at)) {
        choice.value.clone_into(value);
    }
}
