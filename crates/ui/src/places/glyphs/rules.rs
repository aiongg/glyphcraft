//! Rules that narrow the letters: rows under the field at the top of the left pane, each a property, a comparison and a
//! value. They narrow whatever set shows. The same rows make and change a set of one's own that fills itself.
//!
//! The rules are the engine's ([`RuleTree`]), so a set that a font brings along opens here too, groups within groups
//! included. Two rows have no property of the engine and are kept as a rule in its rule language: whether a letter is
//! empty, and since when it changed.

use std::rc::Rc;

use craft::ui::contract::{Entry as Choice, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::env::Env;
use egui::{Rect, Ui, vec2};
use glyphcraft_engine::cmd::font_view::FONT_FILTERS;
use glyphcraft_glyphquery::{GroupKind, MAX_GROUP_DEPTH, MAX_RULES, Property, Rule, RuleNode, RuleOp, RuleTree, RuleValue};
use serde_json::json;

use super::data::Set;
use super::{Glyphs, GlyphsWords};
use crate::app::sidebar::path_value;
use crate::dialogs::sidebar_filters::new_set_name;
use crate::places::kit::{self, Icon};
use crate::places::shared::letters::LetterWords;
use crate::places::shared::mine::Shelf;
use crate::places::tokens::{Look, bold, gap, size};
use crate::places::{PlaceCx, inset, put};

craft::ui::words! {
    /// The words of the rules.
    pub struct RuleWords {
        filter: "glyphcraftRules.filter" = "Filter";
        add: "glyphcraftRules.add" = "Add a rule";
        group: "glyphcraftRules.group" = "Group of rules";
        remove: "glyphcraftRules.remove" = "Remove";
        close: "glyphcraftRules.close" = "Close the filter";
        keep: "glyphcraftRules.keep" = "Keep as a set…";
        save: "glyphcraftRules.save" = "Save the set";
        unread: "glyphcraftRules.unread" = "This rule can't be read";
        // How many of the rules hold.
        matching: "glyphcraftRules.match" = "Match";
        all: "glyphcraftRules.all" = "All of them";
        any: "glyphcraftRules.any" = "Any of them";
        none: "glyphcraftRules.none" = "None of them";
        // The parts of a rule.
        property: "glyphcraftRules.property" = "Property";
        comparison: "glyphcraftRules.comparison" = "Comparison";
        value: "glyphcraftRules.value" = "Value";
        yes: "glyphcraftRules.yes" = "Yes";
        no: "glyphcraftRules.no" = "No";
        is: "glyphcraftRules.is" = "is";
        is_not: "glyphcraftRules.isNot" = "is not";
        contains: "glyphcraftRules.contains" = "contains";
        lacks: "glyphcraftRules.lacks" = "does not contain";
        begins: "glyphcraftRules.begins" = "begins with";
        ends: "glyphcraftRules.ends" = "ends with";
        matches: "glyphcraftRules.matches" = "matches";
        // What a rule looks at.
        empty: "glyphcraftRules.empty" = "Empty";
        since: "glyphcraftRules.since" = "Changed since";
        name: "glyphcraftRules.name" = "Name";
        paths: "glyphcraftRules.paths" = "Number of outlines";
        parts: "glyphcraftRules.parts" = "Number of components";
        tag: "glyphcraftRules.tag" = "Tag";
        script: "glyphcraftRules.script" = "Script";
        kind: "glyphcraftRules.kind" = "Kind";
        case: "glyphcraftRules.case" = "Case";
        in_files: "glyphcraftRules.inFiles" = "In the files";
        code: "glyphcraftRules.code" = "Has a code";
        composed: "glyphcraftRules.composed" = "Has components";
        hints: "glyphcraftRules.hints" = "Hints";
        ps_hints: "glyphcraftRules.psHints" = "PostScript hints";
        tt_hints: "glyphcraftRules.ttHints" = "TrueType hints";
        corners: "glyphcraftRules.corners" = "Corner components";
        anchors: "glyphcraftRules.anchors" = "Anchors";
        with_part: "glyphcraftRules.withPart" = "Component";
        own_data: "glyphcraftRules.ownData" = "Own glyph data";
        notes: "glyphcraftRules.notes" = "Notes on the drawing";
        aligned: "glyphcraftRules.aligned" = "Components aligned";
        follows: "glyphcraftRules.follows" = "A side follows";
        stale: "glyphcraftRules.stale" = "Out of step";
        lost: "glyphcraftRules.lost" = "Follows nothing";
        picture: "glyphcraftRules.picture" = "Picture behind";
        grouped: "glyphcraftRules.grouped" = "Kerning group";
        blends: "glyphcraftRules.blends" = "Blends";
        special: "glyphcraftRules.special" = "Extra layers";
        mark: "glyphcraftRules.mark" = "Mark";
        layer_mark: "glyphcraftRules.layerMark" = "Mark of the weight";
        custom: "glyphcraftRules.custom" = "Rule in code";
        upper: "glyphcraftRules.upper" = "Capital";
        lower: "glyphcraftRules.lower" = "Lowercase";
        small_caps: "glyphcraftRules.smallCaps" = "Small capital";
        minor: "glyphcraftRules.minor" = "Minor";
        other: "glyphcraftRules.other" = "Other";
        no_case: "glyphcraftRules.noCase" = "None";
        space: "glyphcraftRules.space" = "Space";
    }
}

/// A letter still to be drawn, and since when one changed, in the engine's rule language. A space is meant to be empty.
const EMPTY: &str = "countOfPaths == 0 AND countOfComponents == 0 AND NOT isBlank";
/// The same with the spaces: some kept sets have it.
const EMPTY_OR_SPACE: &str = "countOfPaths == 0 AND countOfComponents == 0";
const SINCE: &str = "lastChange >= \"";
/// The day a new rule begins with when no letter of the font has one.
const LONG_AGO: &str = "2000-01-01";
/// The height of a control.
const CONTROL: f32 = 28.0;

/// What a rule looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum About {
    Is(Property),
    Empty,
    Since,
}

/// What the button for a new rule offers first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum New {
    Rule(About, bool),
    Group,
}

/// The rules one stands before.
#[derive(Default)]
pub struct Rules {
    pub open: bool,
    tree: Option<RuleTree>,
    /// The set of one's own they belong to, and how they stand there.
    own: Option<(Vec<String>, RuleTree)>,
}

fn rule(about: About, on: bool, day: &str) -> Rule {
    let code = |text: String| Rule { property: Property::Custom, op: if on { RuleOp::Is } else { RuleOp::IsNot }, value: RuleValue::Text(text) };
    match about {
        About::Empty => code(EMPTY.to_string()),
        About::Since => code(format!("{SINCE}{day}\"")),
        About::Is(property) => {
            let op = property.ops().first().copied().unwrap_or(RuleOp::Is);
            let value = match property.value_kind() {
                "bool" => RuleValue::Bool(on),
                "number" => RuleValue::Number(0.0),
                "color" => RuleValue::NotSet,
                "category" => RuleValue::Text("Letter".to_string()),
                "case" => RuleValue::Text("upper".to_string()),
                _ => RuleValue::Text(String::new()),
            };
            // A text is seldom known whole.
            let op = if property.value_kind() == "text" { RuleOp::Contains } else { op };
            Rule { property, op, value }
        }
    }
}

/// The day in a rule about since when a letter changed.
fn day_in(text: &str) -> Option<&str> {
    text.strip_prefix(SINCE)?.strip_suffix('"').filter(|day| !day.contains('"'))
}

fn about(rule: &Rule) -> About {
    match (&rule.value, rule.property) {
        (RuleValue::Text(text), Property::Custom) if text == EMPTY || text == EMPTY_OR_SPACE => About::Empty,
        (RuleValue::Text(text), Property::Custom) if rule.op == RuleOp::Is && day_in(text).is_some() => About::Since,
        (_, property) => About::Is(property),
    }
}

fn count(tree: &RuleTree) -> usize {
    let below = |node: &RuleNode| match node {
        RuleNode::Rule(_) => 1,
        RuleNode::Group(group) => 1 + count(group),
    };
    tree.rules.iter().map(below).sum()
}

impl RuleWords {
    fn about(&self, about: About) -> &str {
        let property = match about {
            About::Empty => return self.empty.as_str(),
            About::Since => return self.since.as_str(),
            About::Is(property) => property,
        };
        match property {
            Property::GlyphName => self.name.as_str(),
            Property::CountOfPaths => self.paths.as_str(),
            Property::CountOfComponents => self.parts.as_str(),
            Property::Tags => self.tag.as_str(),
            Property::Script => self.script.as_str(),
            Property::Category => self.kind.as_str(),
            Property::Case => self.case.as_str(),
            Property::ExportGlyph => self.in_files.as_str(),
            Property::HasUnicode => self.code.as_str(),
            Property::HasComponents => self.composed.as_str(),
            Property::HasHints => self.hints.as_str(),
            Property::HasPostScriptHints => self.ps_hints.as_str(),
            Property::HasTrueTypeHints => self.tt_hints.as_str(),
            Property::HasCorners => self.corners.as_str(),
            Property::HasAnchors => self.anchors.as_str(),
            Property::ContainsComponent => self.with_part.as_str(),
            Property::HasCustomGlyphInfo => self.own_data.as_str(),
            Property::HasAnnotations => self.notes.as_str(),
            Property::IsAutoAligned => self.aligned.as_str(),
            Property::HasMetricsKeys => self.follows.as_str(),
            Property::MetricsKeysOutOfSync => self.stale.as_str(),
            Property::MetricsKeysInvalid => self.lost.as_str(),
            Property::HasBackgroundImage => self.picture.as_str(),
            Property::HasKerningGroups => self.grouped.as_str(),
            Property::MasterCompatible => self.blends.as_str(),
            Property::HasSpecialLayers => self.special.as_str(),
            Property::ColorLabel => self.mark.as_str(),
            Property::LayerColorLabel => self.layer_mark.as_str(),
            Property::Custom => self.custom.as_str(),
        }
    }

    fn op(&self, op: RuleOp) -> &str {
        match op {
            RuleOp::Is => self.is.as_str(),
            RuleOp::IsNot => self.is_not.as_str(),
            RuleOp::Contains => self.contains.as_str(),
            RuleOp::DoesNotContain => self.lacks.as_str(),
            RuleOp::BeginsWith => self.begins.as_str(),
            RuleOp::EndsWith => self.ends.as_str(),
            RuleOp::Matches => self.matches.as_str(),
            RuleOp::Eq | RuleOp::Ne | RuleOp::Lt | RuleOp::Le | RuleOp::Gt | RuleOp::Ge => op.label(),
        }
    }

    fn matching(&self, kind: GroupKind) -> &str {
        match kind {
            GroupKind::All => self.all.as_str(),
            GroupKind::Any => self.any.as_str(),
            GroupKind::None => self.none.as_str(),
        }
    }
}

/// The marks by the color each is kept as: orange, red and dark green, as `glyph.setColorLabel` numbers them.
const COLORS: [(u8, usize); 3] = [(1, 0), (0, 1), (5, 2)];

/// The color a rule about marks looks for.
fn mark_in(rule: &Rule) -> Option<u8> {
    if let RuleValue::Number(n) = rule.value { Some(n as u8) } else { None }
}

/// What the rows are drawn with.
struct Page<'a> {
    words: &'a RuleWords,
    glyphs: &'a GlyphsWords,
    kinds: &'a LetterWords,
    /// The day a rule about changes begins with.
    day: &'a str,
    slot: egui::Id,
    /// The tree takes more rules.
    room: bool,
}

/// A row of the pane with room for `parts` controls beside each other.
fn columns(ui: &mut Ui, parts: usize) -> Vec<Rect> {
    let rect = ui.allocate_space(vec2(ui.available_width(), size::row(CONTROL))).1;
    let count = parts.max(1) as f32;
    let wide = ((rect.width() - (count - 1.0) * gap::XS) / count).max(1.0);
    (0..parts).map(|i| Rect::from_min_size(rect.min + vec2(i as f32 * (wide + gap::XS), 0.0), vec2(wide, rect.height()))).collect()
}

fn pick_in<T: Clone + PartialEq + Send + Sync + 'static>(ui: &mut Ui, rect: Rect, name: &str, now: &T, choices: &[Choice<T>]) -> Option<T> {
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    kit::part(ui, rect, name, layout, |ui| kit::pick(ui, name, now, choices, rect.width())).filter(|picked| picked != now)
}

impl Page<'_> {
    /// The button that adds a rule, with what one asks for most at the top.
    fn add(&self, ui: &mut Ui, depth: usize) -> Option<New> {
        let entry = |about: About, on: bool| {
            let words = match (about, on) {
                (About::Is(property), false) => format!("{}: {}", self.words.about(About::Is(property)), self.words.no.as_str()),
                (about, _) => self.words.about(about).to_string(),
            };
            Choice::new(New::Rule(about, on), words)
        };
        let is = About::Is;
        let mut choices = vec![
            entry(About::Empty, true),
            entry(is(Property::HasUnicode), false),
            entry(is(Property::HasKerningGroups), false),
            entry(is(Property::HasComponents), true),
            entry(About::Since, true),
            entry(is(Property::MasterCompatible), false),
            Choice::separator(),
        ];
        let first = [Property::HasUnicode, Property::HasKerningGroups, Property::HasComponents, Property::MasterCompatible];
        choices.extend(Property::ALL.iter().filter(|p| !first.contains(p)).map(|p| entry(is(*p), true)));
        if depth + 1 < MAX_GROUP_DEPTH {
            choices.push(Choice::separator());
            choices.push(Choice::new(New::Group, self.words.group.as_str().to_string()));
        }
        let button = kit::button(ui, self.words.add.as_str(), true, self.room);
        kit::picked(Menu::new(self.words.add.as_str().to_string()).opened_by(&button, Trigger::Click).pick(ui, &choices).picked, ui)
    }

    /// The rows of a group. The depth is capped by whoever read the tree, and by [`Page::add`].
    fn group(&self, ui: &mut Ui, tree: &mut RuleTree, depth: usize) {
        if tree.rules.len() > 1 || tree.kind != GroupKind::All {
            for rect in columns(ui, 1) {
                let all = [GroupKind::All, GroupKind::Any, GroupKind::None];
                let choices: Vec<Choice<GroupKind>> = all.into_iter().map(|k| Choice::new(k, self.words.matching(k).to_string())).collect();
                if let Some(kind) = pick_in(ui, rect, self.words.matching.as_str(), &tree.kind, &choices) {
                    tree.kind = kind;
                }
            }
        }
        let mut gone = None;
        for (i, node) in tree.rules.iter_mut().enumerate() {
            let stays = ui.push_id(("rule", depth, i), |ui| match node {
                RuleNode::Rule(rule) => self.rule(ui, rule),
                RuleNode::Group(group) => {
                    let stays = self.title(ui, self.words.group.as_str());
                    if depth + 1 < MAX_GROUP_DEPTH {
                        ui.indent(("group", depth, i), |ui| self.group(ui, group, depth + 1));
                    }
                    stays
                }
            });
            if !stays.inner {
                gone = Some(i);
            }
        }
        if let Some(i) = gone {
            tree.rules.remove(i);
        }
        ui.add_space(gap::XS);
        match self.add(ui, depth) {
            Some(New::Rule(about, on)) => tree.rules.push(RuleNode::Rule(rule(about, on, self.day))),
            Some(New::Group) => {
                let first = RuleNode::Rule(rule(About::Empty, true, self.day));
                tree.rules.push(RuleNode::Group(RuleTree { kind: GroupKind::Any, rules: vec![first] }));
            }
            None => {}
        }
    }

    /// The button at the end of a row; `false` once it was pressed. Gives the room before it too.
    fn close(&self, ui: &mut Ui) -> (Rect, bool) {
        let rect = ui.allocate_space(vec2(ui.available_width(), size::row(CONTROL))).1;
        let side = size::icon_button();
        let button = Rect::from_min_max(egui::pos2(rect.right() - side, rect.top()), rect.max);
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let pressed =
            kit::part(ui, button, "remove", layout, |ui| kit::icon_button(ui, Icon::Close, self.words.remove.as_str(), "", None, true).clicked());
        (Rect::from_min_max(rect.min, egui::pos2(button.left(), rect.bottom())), !pressed)
    }

    fn title(&self, ui: &mut Ui, words: &str) -> bool {
        let (rect, stays) = self.close(ui);
        kit::lay_line(ui, rect.left_center() + vec2(gap::S, 0.0), words, bold(size::TEXT), Look::of(ui).text, rect.width() - gap::S);
        stays
    }

    /// A rule: what it looks at, and under it the comparison and the value. `false` when it is to go.
    fn rule(&self, ui: &mut Ui, now: &mut Rule) -> bool {
        let (rect, stays) = self.close(ui);
        let what = about(now);
        let every = [About::Empty, About::Since].into_iter().chain(Property::ALL.iter().map(|p| About::Is(*p)));
        let choices: Vec<Choice<About>> = every.map(|a| Choice::new(a, self.words.about(a).to_string())).collect();
        if let Some(to) = pick_in(ui, rect, self.words.property.as_str(), &what, &choices) {
            *now = rule(to, true, self.day);
            return stays;
        }
        match what {
            About::Empty => {
                if let Some(yes) = self.yes_no(ui, now.op != RuleOp::IsNot) {
                    *now = rule(About::Empty, yes, self.day);
                }
            }
            About::Since => {
                let day = match &now.value {
                    RuleValue::Text(text) => day_in(text).unwrap_or_default().to_string(),
                    _ => String::new(),
                };
                for rect in columns(ui, 1) {
                    if let Some(day) = self.typed(ui, rect, &day, LONG_AGO) {
                        *now = rule(About::Since, true, day.trim().trim_matches('"'));
                    }
                }
            }
            About::Is(property) if property.value_kind() == "bool" => {
                let holds = matches!(now.value, RuleValue::Bool(true)) == (now.op != RuleOp::IsNot);
                if let Some(yes) = self.yes_no(ui, holds) {
                    now.op = RuleOp::Is;
                    now.value = RuleValue::Bool(yes);
                }
            }
            About::Is(property) => self.compared(ui, now, property),
        }
        ui.add_space(gap::XS);
        stays
    }

    fn yes_no(&self, ui: &mut Ui, now: bool) -> Option<bool> {
        let choices = [Choice::new(true, self.words.yes.as_str().to_string()), Choice::new(false, self.words.no.as_str().to_string())];
        columns(ui, 1).into_iter().find_map(|rect| pick_in(ui, rect, self.words.value.as_str(), &now, &choices))
    }

    fn typed(&self, ui: &mut Ui, rect: Rect, text: &str, hint: &str) -> Option<String> {
        let id = self.slot.with(ui.scope_id()).with("rule value");
        kit::typed(ui, rect, id, self.words.value.as_str(), text, hint, false).entered
    }

    /// The comparison and the value of a rule, beside each other where the words of both have room, else in two rows.
    fn compared(&self, ui: &mut Ui, now: &mut Rule, property: Property) {
        // A value kept by its text, with the words for each; one that is not among them stays as it is.
        let words = self.words;
        let of_text: Vec<(&str, &str)> = match property.value_kind() {
            "category" => vec![
                ("Letter", self.glyphs.letter.as_str()),
                ("Letter/Uppercase", self.glyphs.capital.as_str()),
                ("Letter/Lowercase", self.glyphs.small.as_str()),
                ("Letter/Smallcaps", words.small_caps.as_str()),
                ("Number", self.glyphs.figure.as_str()),
                ("Punctuation", self.glyphs.punctuation.as_str()),
                ("Symbol", self.glyphs.symbol.as_str()),
                ("Mark", self.glyphs.accent.as_str()),
                ("Separator", words.space.as_str()),
                ("Other", words.other.as_str()),
            ],
            "case" => vec![
                ("upper", words.upper.as_str()),
                ("lower", words.lower.as_str()),
                ("smallCaps", words.small_caps.as_str()),
                ("minor", words.minor.as_str()),
                ("other", words.other.as_str()),
                ("noCase", words.no_case.as_str()),
            ],
            _ => Vec::new(),
        };
        let marks = property.value_kind() == "color";
        let picked = match &now.value {
            _ if marks => self.mark_words(mark_in(now)),
            RuleValue::Text(text) => of_text.iter().find(|(value, _)| value == text).map(|(_, words)| (*words).to_string()).unwrap_or_default(),
            _ => String::new(),
        };
        let half = (ui.available_width() - gap::XS) / 2.0;
        let whole = [words.op(now.op), &picked].iter().all(|words| kit::pick_width(ui, words) <= half);
        let rooms = if whole { columns(ui, 2) } else { [columns(ui, 1), columns(ui, 1)].concat() };
        let [compare, value] = rooms.as_slice() else { return };
        let ops: Vec<Choice<RuleOp>> = property.ops().iter().map(|op| Choice::new(*op, words.op(*op).to_string())).collect();
        if let Some(op) = pick_in(ui, *compare, words.comparison.as_str(), &now.op, &ops) {
            now.op = op;
        }
        if marks {
            self.mark(ui, *value, now);
            return;
        }
        if of_text.is_empty() {
            let shown = match &now.value {
                RuleValue::Text(text) => text.clone(),
                RuleValue::Number(n) => kit::number(*n),
                RuleValue::Bool(_) | RuleValue::NotSet => String::new(),
            };
            if let Some(text) = self.typed(ui, *value, &shown, "") {
                now.value = if property.value_kind() == "number" {
                    let number = text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
                    number.map_or_else(|| now.value.clone(), RuleValue::Number)
                } else {
                    RuleValue::Text(text)
                };
            }
            return;
        }
        let text = if let RuleValue::Text(text) = &now.value { text.clone() } else { String::new() };
        let mut choices: Vec<Choice<String>> = of_text.iter().map(|(value, words)| Choice::new((*value).to_string(), (*words).to_string())).collect();
        if !of_text.iter().any(|(value, _)| *value == text) {
            choices.push(Choice::new(text.clone(), text.clone()));
        }
        if let Some(picked) = pick_in(ui, *value, words.value.as_str(), &text, &choices) {
            now.value = RuleValue::Text(picked);
        }
    }

    /// What a mark kept as `color` is called; another color of the font by its number.
    fn mark_words(&self, color: Option<u8>) -> String {
        let Some(color) = color else { return self.kinds.no_mark.as_str().to_string() };
        COLORS.iter().find(|(known, _)| *known == color).map_or_else(|| color.to_string(), |(_, mark)| self.kinds.mark(*mark).to_string())
    }

    /// The marks by the color each is kept as; another color of the font stays among them by its number.
    fn mark(&self, ui: &mut Ui, rect: Rect, now: &mut Rule) {
        let color = mark_in(now);
        let other = color.filter(|c| COLORS.iter().all(|(known, _)| known != c));
        let all = std::iter::once(None).chain(COLORS.iter().map(|(color, _)| Some(*color))).chain(other.map(Some));
        let choices: Vec<Choice<Option<u8>>> = all.map(|color| Choice::new(color, self.mark_words(color))).collect();
        if let Some(picked) = pick_in(ui, rect, self.words.value.as_str(), &color, &choices) {
            now.value = picked.map_or(RuleValue::NotSet, |c| RuleValue::Number(f64::from(c)));
        }
    }
}

impl Glyphs {
    /// The button at the end of the field opens the rules, and closes them again.
    pub(super) fn turn_rules(&mut self, ui: &Ui) {
        if self.rules.open {
            self.close_rules();
        } else {
            let tree = RuleTree { kind: GroupKind::All, rules: Vec::new() };
            self.rules = Rules { open: true, tree: Some(tree), own: None };
        }
        ui.ctx().request_repaint();
    }

    pub(super) fn close_rules(&mut self) {
        self.rules = Rules::default();
        self.show.rules = None;
    }

    /// Opens the rules of the own set at `path`: all letters show, narrowed by them.
    pub(super) fn open_rules(&mut self, path: &[String], ui: &Ui) {
        let Some(tree) = self.known.own.iter().find(|o| o.path == path).and_then(|o| o.rules.clone()) else { return };
        self.show_set(Set::All, ui);
        self.show.rules = Some(Rc::new(tree.clone()));
        self.rules = Rules { open: true, tree: Some(tree.clone()), own: Some((path.to_vec(), tree)) };
    }

    /// The rows of rules, under the field of the left pane.
    pub(super) fn rule_rows(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, glyphs: &GlyphsWords, kinds: &LetterWords) {
        let Some(mut tree) = self.rules.tree.clone() else { return };
        let words = Env::of(ui).words::<RuleWords>();
        let day = self.known.facts.day.clone().unwrap_or_else(|| LONG_AGO.to_string());
        let room = count(&tree) < MAX_RULES;
        let page = Page { words: &words, glyphs, kinds, day: &day, slot: cx.slot, room };
        let before = tree.clone();
        let (mut keep, mut save, mut close) = (false, false, false);
        inset(ui, gap::M, |ui| {
            let title = self.rules.own.as_ref().and_then(|(path, _)| path.last()).map_or(words.filter.as_str(), String::as_str);
            close = !page.title(ui, title);
            page.group(ui, &mut tree, 0);
            if let Some(why) = self.known.unread.clone().filter(|_| self.show.rules.is_some()) {
                let look = Look::of(ui);
                kit::sign(ui, Icon::Warning, words.unread.as_str(), words.filter.as_str(), look.warn).on_hover_text(why);
            }
            if tree.rules.is_empty() {
                return;
            }
            ui.add_space(gap::XS);
            match &self.rules.own {
                Some((_, kept)) => save = kit::button(ui, words.save.as_str(), true, *kept != tree).clicked(),
                None => keep = kit::button(ui, words.keep.as_str(), true, true).clicked(),
            }
        });
        if tree != before {
            self.show.rules = (!tree.rules.is_empty()).then(|| Rc::new(tree.clone()));
            self.adding = None;
            self.rules.tree = Some(tree.clone());
            ui.ctx().request_repaint();
        }
        if close {
            self.close_rules();
            ui.ctx().request_repaint();
        } else if keep {
            // The dialog asks for the name.
            let mut params = json!({ "name": new_set_name(&cx.old_window().session), "rules": tree.to_json() });
            if self.sets_in == Shelf::Font {
                put(&mut params, "folder", json!(FONT_FILTERS));
            }
            cx.run("dialog.open", json!({ "command": "fontView.addSmartFilter", "params": params, "title": words.keep.as_str() }));
        } else if save && let Some((path, kept)) = &mut self.rules.own {
            *kept = tree.clone();
            let params = json!({ "filter": path_value(path), "rules": tree.to_json() });
            // The reply has the sets read again.
            cx.ask("own", "fontView.editFilter", params);
        }
        let rect = ui.allocate_space(vec2(ui.available_width(), gap::S)).1;
        ui.painter().hline(rect.x_range(), rect.center().y, Look::of(ui).rule());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every rule a press adds can be read by the engine and shows as what was picked, also after it was kept.
    #[test]
    fn a_new_rule_is_read_and_keeps_what_it_looks_at() {
        let every = [About::Empty, About::Since].into_iter().chain(Property::ALL.iter().map(|p| About::Is(*p)));
        for what in every.filter(|a| *a != About::Is(Property::Custom)) {
            for on in [true, false].into_iter().filter(|on| *on || what != About::Since) {
                let tree = RuleTree { kind: GroupKind::All, rules: vec![RuleNode::Rule(rule(what, on, "2026-12-24"))] };
                let again = RuleTree::from_json(&tree.to_json()).unwrap();
                let Some(RuleNode::Rule(read)) = again.rules.first() else { panic!("{what:?} {on}") };
                assert_eq!(about(read), what, "{what:?} {on}");
            }
        }
    }

    /// What is still to be drawn, as Checks counts it. Checks leaves out private use as well: it can't know what shows there.
    #[test]
    fn the_rule_empty_leaves_out_what_is_meant_to_be_empty() {
        let mut s = crate::places::testing::font_of(&[0x6E], &[0x20, 0x61, 0x200D, 0x2800, 0x600, 0xE000]);
        let mut ask = |rule: Rule| -> Vec<String> {
            let tree = RuleTree { kind: GroupKind::All, rules: vec![RuleNode::Rule(rule)] };
            let reply = s.execute("fontView.queryGlyphs", &json!({ "rules": tree.to_json() })).unwrap();
            reply["glyphs"].as_array().unwrap().iter().map(|n| n.as_str().unwrap().to_string()).collect()
        };
        assert_eq!(ask(rule(About::Empty, true, "")), ["uni0061", "uni0600", "uniE000"]);
        assert_eq!(ask(rule(About::Empty, false, "")), ["uni006E", "uni0020", "uni200D", "uni2800"]);
        let checks = crate::places::release::letters::empty(&s);
        assert_eq!(checks.iter().map(|n| &**n).collect::<Vec<_>>(), ["uni0061", "uni0600"]);
        let kept = Rule { value: RuleValue::Text(EMPTY_OR_SPACE.to_string()), ..rule(About::Empty, true, "") };
        assert_eq!(about(&kept), About::Empty);
    }
}
