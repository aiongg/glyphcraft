//! New Smart Set: a dialog in which one says by rules which glyphs a set of one's own has. A rule is a property, a
//! comparison and a value. The set fills itself: it has every glyph for which its rules hold.
//!
//! The rules are the engine's ([`RuleTree`]), so a set that a font brings along opens here too, groups within groups
//! included. Three rows have no property of the engine and are kept as a rule in its rule language: whether a glyph is
//! empty, since when it changed, and its width.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Rect, Ui, pos2, vec2};
use glyphcraft_engine::cmd::font_view::FONT_FILTERS;
use glyphcraft_glyphquery::{GroupKind, MAX_GROUP_DEPTH, MAX_RULES, Property, Rule, RuleNode, RuleOp, RuleTree, RuleValue};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use super::data::{self, OwnSet, Set};
use super::{Glyphs, GlyphsWords, dialog};
use crate::app::notices::counted;
use crate::app::sidebar::path_value;
use crate::app::tongue::Tongue;
use crate::dialogs::sidebar_filters::new_set_name;
use crate::places::kit::panel::{self, Button, Choice, DialogPress, IconButton, List, Segment, Text};
use crate::places::kit::{self, Icon, Way};
use crate::places::shared::labels::{COLORS, LABELS, LabelNames, READS};
use crate::places::shared::mine::{self, Shelf};
use crate::places::tokens::part;
use crate::places::{PlaceCx, put};

craft::ui::words! {
    /// The words of the rules.
    pub struct RuleWords {
        title: "glyphcraftSetRules.title" = "New Smart Set";
        change: "glyphcraftSetRules.change" = "Change Smart Set";
        set_name: "glyphcraftSetRules.setName" = "Name";
        matching: "glyphcraftSetRules.match" = "Match";
        all: "glyphcraftSetRules.all" = "All rules";
        any_rule: "glyphcraftSetRules.any" = "Any rule";
        no_rule: "glyphcraftSetRules.none" = "No rule";
        add: "glyphcraftSetRules.add" = "Add Rule";
        delete: "glyphcraftSetRules.remove" = "Delete Rule";
        group: "glyphcraftSetRules.group" = "Group of rules";
        save_in: "glyphcraftSetRules.saveIn" = "Save in";
        font: "glyphcraftSetRules.font" = "Font";
        computer: "glyphcraftSetRules.computer" = "Computer";
        cancel: "glyphcraftSetRules.cancel" = "Cancel";
        add_set: "glyphcraftSetRules.addSet" = "Add Set";
        save: "glyphcraftSetRules.save" = "Save";
        unread: "glyphcraftSetRules.unread" = "Invalid rule";
        // The parts of a rule.
        property: "glyphcraftSetRules.property" = "Property";
        find_property: "glyphcraftSetRules.findProperty" = "Find Property";
        comparison: "glyphcraftSetRules.comparison" = "Comparison";
        value: "glyphcraftSetRules.value" = "Value";
        yes: "glyphcraftSetRules.yes" = "Yes";
        no: "glyphcraftSetRules.no" = "No";
        any: "glyphcraftSetRules.anyValue" = "Any";
        nothing: "glyphcraftSetRules.noValue" = "None";
        is: "glyphcraftSetRules.is" = "is";
        is_not: "glyphcraftSetRules.isNot" = "is not";
        contains: "glyphcraftSetRules.contains" = "contains";
        lacks: "glyphcraftSetRules.lacks" = "does not contain";
        begins: "glyphcraftSetRules.begins" = "begins with";
        ends: "glyphcraftSetRules.ends" = "ends with";
        matches: "glyphcraftSetRules.matches" = "matches";
        less: "glyphcraftSetRules.less" = "is less than";
        at_most: "glyphcraftSetRules.atMost" = "is at most";
        greater: "glyphcraftSetRules.greater" = "is greater than";
        at_least: "glyphcraftSetRules.atLeast" = "is at least";
        // What a rule looks at.
        empty: "glyphcraftSetRules.empty" = "Empty";
        since: "glyphcraftSetRules.since" = "Changed since";
        width: "glyphcraftSetRules.width" = "Width";
        name: "glyphcraftSetRules.name" = "Glyph name";
        paths: "glyphcraftSetRules.paths" = "Path count";
        parts: "glyphcraftSetRules.parts" = "Component count";
        tag: "glyphcraftSetRules.tag" = "Tag";
        script: "glyphcraftSetRules.script" = "Script";
        kind: "glyphcraftSetRules.kind" = "Category";
        case: "glyphcraftSetRules.case" = "Case";
        in_files: "glyphcraftSetRules.inFiles" = "Export";
        code: "glyphcraftSetRules.code" = "Unicode";
        composed: "glyphcraftSetRules.composed" = "Components";
        hints: "glyphcraftSetRules.hints" = "Hints";
        ps_hints: "glyphcraftSetRules.psHints" = "PostScript hints";
        tt_hints: "glyphcraftSetRules.ttHints" = "TrueType hints";
        corners: "glyphcraftSetRules.corners" = "Corner components";
        anchors: "glyphcraftSetRules.anchors" = "Anchors";
        with_part: "glyphcraftSetRules.withPart" = "Component";
        own_data: "glyphcraftSetRules.ownData" = "Custom glyph data";
        notes: "glyphcraftSetRules.notes" = "Annotations";
        aligned: "glyphcraftSetRules.aligned" = "Aligned components";
        follows: "glyphcraftSetRules.follows" = "Linked sidebearings";
        stale: "glyphcraftSetRules.stale" = "Sidebearings out of date";
        lost: "glyphcraftSetRules.lost" = "Broken links";
        picture: "glyphcraftSetRules.picture" = "Background image";
        grouped: "glyphcraftSetRules.grouped" = "Kerning group";
        paired: "glyphcraftSetRules.paired" = "Kerning pairs";
        blends: "glyphcraftSetRules.blends" = "Masters match";
        special: "glyphcraftSetRules.special" = "Special layers";
        mark: "glyphcraftSetRules.mark" = "Label";
        layer_mark: "glyphcraftSetRules.layerMark" = "Master label";
        custom: "glyphcraftSetRules.custom" = "Expression";
        // The categories and the cases.
        letter: "glyphcraftSetRules.letter" = "Letter";
        upper: "glyphcraftSetRules.upper" = "Uppercase";
        lower: "glyphcraftSetRules.lower" = "Lowercase";
        small_caps: "glyphcraftSetRules.smallCaps" = "Small caps";
        minor: "glyphcraftSetRules.minor" = "Minor";
        figure: "glyphcraftSetRules.figure" = "Figure";
        punctuation: "glyphcraftSetRules.punctuation" = "Punctuation";
        symbol: "glyphcraftSetRules.symbol" = "Symbol";
        accent: "glyphcraftSetRules.accent" = "Mark";
        space: "glyphcraftSetRules.space" = "Space";
        other: "glyphcraftSetRules.other" = "Other";
    }
}

/// A glyph still to be drawn, since when one changed, and its width, in the engine's rule language. A space is meant to be
/// empty.
const EMPTY: &str = "countOfPaths == 0 AND countOfComponents == 0 AND NOT isBlank";
/// The same with the spaces: some kept sets have it.
const EMPTY_OR_SPACE: &str = "countOfPaths == 0 AND countOfComponents == 0";
const SINCE: &str = "lastChange >= \"";
const WIDTH: &str = "layer.width ";
/// The day a new rule begins with when no glyph of the font has one.
const LONG_AGO: &str = "2000-01-01";
/// The width of the dialog, of the property of a rule and of its comparison; the value has the rest.
const WIDE: f32 = 440.0;
const PROPERTY: f32 = 120.0;
const COMPARISON: f32 = 124.0;
/// How far the rules of a group stand in.
const INWARD: f32 = part::L;
/// What the list of properties begins with; the others follow.
const FIRST: [About; 10] = [
    About::Is(Property::HasUnicode),
    About::Is(Property::Category),
    About::Is(Property::ColorLabel),
    About::Is(Property::HasKerningGroups),
    About::Is(Property::HasKerningPairs),
    About::Width,
    About::Is(Property::Tags),
    About::Is(Property::ContainsComponent),
    About::Empty,
    About::Since,
];

/// What a rule looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum About {
    Is(Property),
    Empty,
    Since,
    Width,
}

/// What the row of a rule can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Rule(About),
    Group,
}

/// How many glyphs the rules find in a font.
struct Found {
    font: Arc<Font>,
    tree: RuleTree,
    count: usize,
}

/// The state of the dialog.
pub struct Smart {
    /// The set that is changed, and where it is kept; `None` for a new one.
    own: Option<(Vec<String>, Shelf)>,
    name: String,
    tree: RuleTree,
    shelf: Shelf,
    found: Option<Found>,
    /// Why the engine did not take the set.
    refused: Option<String>,
    /// The engine was asked and has not answered.
    waits: bool,
}

impl Smart {
    pub(super) fn waits(&self) -> bool {
        self.waits
    }

    pub(super) fn refused(&mut self, why: &str) {
        (self.refused, self.waits) = (Some(why.to_string()), false);
    }
}

fn custom(text: String) -> Rule {
    Rule { property: Property::Custom, op: RuleOp::Is, value: RuleValue::Text(text) }
}

fn width(op: RuleOp, units: f64) -> Rule {
    custom(format!("{WIDTH}{} {units}", op.as_str()))
}

fn rule(about: About, day: &str) -> Rule {
    match about {
        About::Empty => custom(EMPTY.to_string()),
        About::Since => custom(format!("{SINCE}{day}\"")),
        About::Width => width(RuleOp::Gt, 0.0),
        About::Is(property) => {
            let op = property.ops().first().copied().unwrap_or(RuleOp::Is);
            let value = match property.value_kind() {
                "bool" => RuleValue::Bool(true),
                "number" => RuleValue::Number(0.0),
                "color" => RuleValue::NotSet,
                "category" => RuleValue::Text("Letter/Uppercase".to_string()),
                "case" => RuleValue::Text("upper".to_string()),
                _ => RuleValue::Text(String::new()),
            };
            // A text is seldom known whole.
            let op = if property.value_kind() == "text" { RuleOp::Contains } else { op };
            Rule { property, op, value }
        }
    }
}

/// The day in a rule about since when a glyph changed.
fn day_in(text: &str) -> Option<&str> {
    text.strip_prefix(SINCE)?.strip_suffix('"').filter(|day| !day.contains('"'))
}

/// The comparison and the number in a rule about the width.
fn width_in(text: &str) -> Option<(RuleOp, f64)> {
    let (op, units) = text.strip_prefix(WIDTH)?.split_once(' ')?;
    let op = Property::CountOfPaths.ops().iter().copied().find(|one| one.as_str() == op)?;
    Some((op, units.parse::<f64>().ok().filter(|n| n.is_finite())?))
}

fn about(rule: &Rule) -> About {
    match (&rule.value, rule.property) {
        (RuleValue::Text(text), Property::Custom) if text == EMPTY || text == EMPTY_OR_SPACE => About::Empty,
        (RuleValue::Text(text), Property::Custom) if rule.op == RuleOp::Is && day_in(text).is_some() => About::Since,
        (RuleValue::Text(text), Property::Custom) if rule.op == RuleOp::Is && width_in(text).is_some() => About::Width,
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

/// Whether a property that holds or not is something a glyph has, and not something it is.
fn is_had(property: Property) -> bool {
    !matches!(property, Property::ExportGlyph | Property::IsAutoAligned | Property::MetricsKeysOutOfSync | Property::MasterCompatible)
}

impl RuleWords {
    fn about(&self, about: About) -> &str {
        let property = match about {
            About::Empty => return self.empty.as_str(),
            About::Since => return self.since.as_str(),
            About::Width => return self.width.as_str(),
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
            Property::HasKerningPairs => self.paired.as_str(),
            Property::MasterCompatible => self.blends.as_str(),
            Property::HasSpecialLayers => self.special.as_str(),
            Property::ColorLabel => self.mark.as_str(),
            Property::LayerColorLabel => self.layer_mark.as_str(),
            Property::Custom => self.custom.as_str(),
            other => other.label(),
        }
    }

    fn op(&self, op: RuleOp) -> &str {
        match op {
            RuleOp::Is | RuleOp::Eq => self.is.as_str(),
            RuleOp::IsNot | RuleOp::Ne => self.is_not.as_str(),
            RuleOp::Contains => self.contains.as_str(),
            RuleOp::DoesNotContain => self.lacks.as_str(),
            RuleOp::BeginsWith => self.begins.as_str(),
            RuleOp::EndsWith => self.ends.as_str(),
            RuleOp::Matches => self.matches.as_str(),
            RuleOp::Lt => self.less.as_str(),
            RuleOp::Le => self.at_most.as_str(),
            RuleOp::Gt => self.greater.as_str(),
            RuleOp::Ge => self.at_least.as_str(),
            RuleOp::InList => op.label(),
        }
    }
}

/// What a rule about labels looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sought {
    Nothing,
    /// A label, by its place.
    Label(usize),
    /// A color of the file by its number, which is not the one its label is given as.
    Color(u8),
}

/// Whether it looks at the glyph's label or at the master's, its comparison and what it looks for.
type Asks = (Property, RuleOp, Sought);

/// A rule about labels. A label that several colors read as is a group with a rule for each of them.
fn label_node(property: Property, op: RuleOp, sought: Sought) -> RuleNode {
    let one = |op: RuleOp, value: RuleValue| RuleNode::Rule(Rule { property, op, value });
    let number = |color: u8| RuleValue::Number(f64::from(color));
    let colors = match sought {
        Sought::Nothing => return one(op, RuleValue::NotSet),
        Sought::Color(color) => return one(op, number(color)),
        Sought::Label(nth) => READS.get(nth).copied().unwrap_or_default(),
    };
    if let [color] = colors {
        return one(op, number(*color));
    }
    let kind = if op == RuleOp::IsNot { GroupKind::None } else { GroupKind::Any };
    RuleNode::Group(RuleTree { kind, rules: colors.iter().map(|color| one(RuleOp::Is, number(*color))).collect() })
}

/// What a rule about labels, or a group [`label_node`] makes, looks for; `None` for every other node. A rule with one color
/// finds that color alone, also where it goes by the name of its label.
fn label_in(node: &RuleNode) -> Option<Asks> {
    let of_labels = |rule: &Rule| rule.property.value_kind() == "color";
    match node {
        RuleNode::Rule(rule) if of_labels(rule) => {
            let sought = if let RuleValue::Number(n) = rule.value {
                let color = n as u8;
                COLORS.iter().position(|(known, _)| *known == color).map_or(Sought::Color(color), Sought::Label)
            } else {
                Sought::Nothing
            };
            Some((rule.property, rule.op, sought))
        }
        RuleNode::Rule(_) => None,
        RuleNode::Group(group) => {
            let Some(RuleNode::Rule(Rule { property, .. })) =
                group.rules.first().filter(|first| matches!(first, RuleNode::Rule(rule) if of_labels(rule)))
            else {
                return None;
            };
            let mut all = [RuleOp::Is, RuleOp::IsNot].into_iter().flat_map(|op| (0..LABELS).map(move |nth| (*property, op, Sought::Label(nth))));
            all.find(|(property, op, sought)| label_node(*property, *op, *sought) == *node)
        }
    }
}

/// What the rows are drawn with.
struct Page<'a> {
    words: &'a RuleWords,
    labels: &'a LabelNames,
    /// The day a rule about changes begins with.
    day: &'a str,
    /// How many more rules the tree takes.
    room: usize,
}

/// The rooms of a rule: its property, its comparison, its value, and the trash can.
fn columns(ui: &mut Ui) -> [Rect; 4] {
    let rect = panel::one(ui);
    let trash = Rect::from_center_size(pos2(rect.right() - part::slot() / 2.0, rect.center().y), vec2(part::slot(), part::slot()));
    let right = trash.left() - part::S;
    // The rules of a group within groups have less room.
    let half = ((right - rect.left() - 2.0 * part::S) / 3.0).max(1.0);
    let property = Rect::from_min_size(rect.min, vec2(PROPERTY.min(half), rect.height()));
    let comparison = Rect::from_min_size(pos2(property.right() + part::S, rect.top()), vec2(COMPARISON.min(half), rect.height()));
    let value = Rect::from_min_max(pos2(comparison.right() + part::S, rect.top()), pos2(right, rect.bottom()));
    [property, comparison, value, trash].map(|at| Way::of(rect).rect(at))
}

impl Page<'_> {
    /// Which rules of a group must hold.
    fn matching(&self, ui: &mut Ui, rect: Rect, tree: &mut RuleTree) {
        let mut kinds = vec![Segment::words(GroupKind::All, self.words.all.as_str()), Segment::words(GroupKind::Any, self.words.any_rule.as_str())];
        // A set from elsewhere may have it.
        if tree.kind == GroupKind::None {
            kinds.push(Segment::words(GroupKind::None, self.words.no_rule.as_str()));
        }
        if let Some(kind) = panel::segments(ui, rect, Some(tree.kind), &kinds) {
            tree.kind = kind;
        }
    }

    /// The rows of a group and the button that adds one. The depth is capped by whoever read the tree, and by
    /// [`Page::what`].
    fn group(&self, ui: &mut Ui, tree: &mut RuleTree, depth: usize) {
        let mut gone = None;
        for (i, node) in tree.rules.iter_mut().enumerate() {
            if !ui.push_id(("rule", depth, i), |ui| self.row(ui, node, depth)).inner {
                gone = Some(i);
            }
        }
        if let Some(i) = gone {
            tree.rules.remove(i);
        }
        let button = Button::new(self.words.add.as_str()).icon(Icon::Plus).off(self.room == 0);
        let row = panel::one(ui);
        let rect = Way::of(row).rect(Rect::from_min_size(row.min, vec2(button.width(ui).min(row.width()), row.height())));
        if ui.push_id(("add", depth), |ui| button.show(ui, rect).clicked()).inner {
            tree.rules.push(RuleNode::Rule(rule(About::Is(Property::HasUnicode), self.day)));
        }
    }

    /// The row of a rule, or that of a group with its rules below it. `false` when it is to go.
    fn row(&self, ui: &mut Ui, node: &mut RuleNode, depth: usize) -> bool {
        let [property, comparison, value, trash] = columns(ui);
        let label = label_in(node);
        let now = match (label, &*node) {
            (Some((property, ..)), _) => What::Rule(About::Is(property)),
            (None, RuleNode::Rule(rule)) => What::Rule(about(rule)),
            (None, RuleNode::Group(_)) => What::Group,
        };
        let stays = !IconButton::new(Icon::Trash, self.words.delete.as_str()).quiet().show(ui, trash).clicked();
        match self.what(ui, property, now, depth) {
            Some(What::Rule(about)) => *node = RuleNode::Rule(rule(about, self.day)),
            Some(What::Group) => {
                // The rule becomes the first one of the group.
                let first = node.clone();
                *node = RuleNode::Group(RuleTree { kind: GroupKind::Any, rules: vec![first] });
            }
            None if let Some(label) = label => self.label(ui, (comparison, value), node, label, depth),
            None => match node {
                RuleNode::Rule(rule) => self.rule(ui, (comparison, value), rule),
                RuleNode::Group(group) => {
                    self.matching(ui, comparison.union(value), group);
                    if depth + 1 < MAX_GROUP_DEPTH {
                        let all = ui.available_rect_before_wrap();
                        let room = Way::of(all).rect(all.with_min_x(all.left() + INWARD));
                        ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| self.group(ui, group, depth + 1));
                    }
                }
            },
        }
        stays
    }

    /// The list of what a rule can look at.
    fn what(&self, ui: &mut Ui, rect: Rect, now: What, depth: usize) -> Option<What> {
        let mut others: Vec<About> = Property::ALL.iter().map(|p| About::Is(*p)).filter(|about| !FIRST.contains(about)).collect();
        others.sort_by_cached_key(|about| self.words.about(*about).to_lowercase());
        let every = FIRST.into_iter().chain(others);
        let mut choices: Vec<Choice<What>> = every.map(|about| Choice::new(What::Rule(about), self.words.about(about))).collect();
        if now == What::Group || depth + 2 < MAX_GROUP_DEPTH {
            choices.push(Choice::new(What::Group, self.words.group.as_str()).off(self.room == 0));
        }
        List::new(self.words.property.as_str(), Some(&now), &choices).find(self.words.find_property.as_str()).show(ui, rect)
    }

    fn ops(&self, ui: &mut Ui, rect: Rect, now: RuleOp, all: &[RuleOp]) -> Option<RuleOp> {
        let choices: Vec<Choice<RuleOp>> = all.iter().map(|op| Choice::new(*op, self.words.op(*op))).collect();
        List::new(self.words.comparison.as_str(), Some(&now), &choices).show(ui, rect)
    }

    /// The list of the two values of something that holds or not. What a glyph `has` is any or none, what it is yes or no.
    fn holds(&self, ui: &mut Ui, rect: Rect, now: bool, has: bool) -> Option<bool> {
        let (yes, no) = if has { (&self.words.any, &self.words.nothing) } else { (&self.words.yes, &self.words.no) };
        let choices = [Choice::new(true, yes.as_str()), Choice::new(false, no.as_str())];
        List::new(self.words.value.as_str(), Some(&now), &choices).show(ui, rect)
    }

    fn typed(&self, ui: &mut Ui, rect: Rect, text: &str, bad: bool) -> Option<String> {
        Text::new(self.words.value.as_str(), Some(text)).bad(bad).show(ui, rect)
    }

    /// The comparison and the value of a rule.
    fn rule(&self, ui: &mut Ui, (comparison, value): (Rect, Rect), now: &mut Rule) {
        let bad = now.compile().is_err();
        match about(now) {
            About::Empty => {
                let _ = self.ops(ui, comparison, RuleOp::Is, &[RuleOp::Is]);
                if let Some(yes) = self.holds(ui, value, now.op != RuleOp::IsNot, false) {
                    now.op = if yes { RuleOp::Is } else { RuleOp::IsNot };
                }
            }
            About::Since => {
                let _ = self.ops(ui, comparison, RuleOp::Is, &[RuleOp::Is]);
                let day = if let RuleValue::Text(text) = &now.value { day_in(text).unwrap_or_default().to_string() } else { String::new() };
                if let Some(day) = self.typed(ui, value, &day, bad) {
                    *now = rule(About::Since, day.trim().trim_matches('"'));
                }
            }
            About::Width => {
                let kept = if let RuleValue::Text(text) = &now.value { width_in(text) } else { None };
                let (op, units) = kept.unwrap_or((RuleOp::Gt, 0.0));
                if let Some(op) = self.ops(ui, comparison, op, Property::CountOfPaths.ops()) {
                    *now = width(op, units);
                }
                if let Some(units) = self.typed(ui, value, &kit::number(units), bad).and_then(|text| number_in(&text)) {
                    *now = width(op, units);
                }
            }
            About::Is(property) => {
                if let Some(op) = self.ops(ui, comparison, now.op, property.ops()) {
                    now.op = op;
                }
                self.value(ui, value, now, property, bad);
            }
        }
    }

    fn value(&self, ui: &mut Ui, rect: Rect, now: &mut Rule, property: Property, bad: bool) {
        let words = self.words;
        // A value kept by its text, with the words for each; one that is not among them stays as it is.
        let of_text: Vec<(&str, &str)> = match property.value_kind() {
            "bool" => {
                if let Some(yes) = self.holds(ui, rect, matches!(now.value, RuleValue::Bool(true)), is_had(property)) {
                    now.value = RuleValue::Bool(yes);
                }
                return;
            }
            "category" => vec![
                ("Letter", words.letter.as_str()),
                ("Letter/Uppercase", words.upper.as_str()),
                ("Letter/Lowercase", words.lower.as_str()),
                ("Letter/Smallcaps", words.small_caps.as_str()),
                ("Number", words.figure.as_str()),
                ("Punctuation", words.punctuation.as_str()),
                ("Symbol", words.symbol.as_str()),
                ("Mark", words.accent.as_str()),
                ("Separator", words.space.as_str()),
                ("Other", words.other.as_str()),
            ],
            "case" => vec![
                ("upper", words.upper.as_str()),
                ("lower", words.lower.as_str()),
                ("smallCaps", words.small_caps.as_str()),
                ("minor", words.minor.as_str()),
                ("other", words.other.as_str()),
                ("noCase", words.nothing.as_str()),
            ],
            _ => {
                let shown = match &now.value {
                    RuleValue::Text(text) => text.clone(),
                    RuleValue::Number(n) => kit::number(*n),
                    RuleValue::Bool(_) | RuleValue::NotSet => String::new(),
                };
                if let Some(text) = self.typed(ui, rect, &shown, bad) {
                    if property.value_kind() != "number" {
                        now.value = RuleValue::Text(text);
                    } else if let Some(number) = number_in(&text) {
                        now.value = RuleValue::Number(number);
                    }
                }
                return;
            }
        };
        let text = if let RuleValue::Text(text) = &now.value { text.clone() } else { String::new() };
        let mut choices: Vec<Choice<String>> = of_text.iter().map(|(value, words)| Choice::new((*value).to_string(), *words)).collect();
        if !of_text.iter().any(|(value, _)| *value == text) {
            choices.push(Choice::new(text.clone(), text.clone()));
        }
        if let Some(picked) = List::new(words.value.as_str(), Some(&text), &choices).show(ui, rect) {
            now.value = RuleValue::Text(picked);
        }
    }

    /// The comparison and the value of a rule about labels.
    fn label(&self, ui: &mut Ui, (comparison, value): (Rect, Rect), node: &mut RuleNode, (property, op, sought): Asks, depth: usize) {
        let mut op = op;
        if let Some(to) = self.ops(ui, comparison, op, property.ops()) {
            op = to;
            match node {
                RuleNode::Rule(rule) => rule.op = op,
                RuleNode::Group(_) => *node = label_node(property, op, sought),
            }
        }
        // A label of several colors is a group in the file.
        let no_room = |colors: &[u8]| colors.len() > 1 && (self.room < colors.len() || depth + 2 >= MAX_GROUP_DEPTH);
        let mut choices = vec![Choice::new(Sought::Nothing, self.words.nothing.as_str())];
        choices.extend(READS.iter().enumerate().map(|(nth, colors)| Choice::new(Sought::Label(nth), self.labels.label(nth)).off(no_room(colors))));
        if let Sought::Color(color) = sought {
            choices.push(Choice::new(sought, self.labels.color(color)));
        }
        if let Some(to) = List::new(self.words.value.as_str(), Some(&sought), &choices).show(ui, value) {
            *node = label_node(property, op, to);
        }
    }
}

fn number_in(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").replace('\u{2212}', "-").parse::<f64>().ok().filter(|n| n.is_finite())
}

impl Glyphs {
    /// Opens New Smart Set with one rule.
    pub(super) fn open_smart(&mut self, cx: &mut PlaceCx<'_>) {
        let first = RuleNode::Rule(rule(About::Is(Property::Category), LONG_AGO));
        let smart = Smart {
            own: None,
            name: new_set_name(&cx.old_window().session),
            tree: RuleTree { kind: GroupKind::All, rules: vec![first] },
            shelf: Shelf::default(),
            found: None,
            refused: None,
            waits: false,
        };
        self.open = Some(dialog::Open::Smart(Box::new(smart)));
    }

    /// Opens the rules of the own set at `path`.
    pub(super) fn open_rules(&mut self, path: &[String]) {
        let Some(own) = self.known.own.iter().find(|o| o.path == path) else { return };
        let Some(tree) = own.rules.clone() else { return };
        let shelf = data::shelf_of(path);
        let smart = Smart { own: Some((path.to_vec(), shelf)), name: own.name.clone(), tree, shelf, found: None, refused: None, waits: false };
        self.open = Some(dialog::Open::Smart(Box::new(smart)));
    }

    pub(super) fn smart_dialog(&mut self, ui: &mut Ui, mut smart: Box<Smart>, cx: &mut PlaceCx<'_>, glyphs: &GlyphsWords) -> Option<Box<Smart>> {
        let words = Env::of(ui).words::<RuleWords>();
        let labels = LabelNames::of(ui);
        let font = Arc::clone(&cx.view.doc.font);
        let read = smart.tree.compile().is_ok();
        if read && !smart.found.as_ref().is_some_and(|f| Arc::ptr_eq(&f.font, &font) && f.tree == smart.tree) {
            let count = data::found_by(cx, &smart.tree).map_or(0, |names| names.len());
            smart.found = Some(Found { font, tree: smart.tree.clone(), count });
        }
        let line = match &smart.found {
            Some(found) if read => counted(&Tongue::of(ui), &glyphs.letters, found.count),
            _ => String::new(),
        };
        let day = self.known.facts.day.clone().unwrap_or_else(|| LONG_AGO.to_string());
        let page = Page { words: &words, labels: &labels, day: &day, room: MAX_RULES.saturating_sub(count(&smart.tree)) };
        let now = &*smart;
        let (title, main) = if now.own.is_some() { (&words.change, &words.save) } else { (&words.title, &words.add_set) };
        let off = !read || now.waits || now.tree.rules.is_empty() || now.name.trim().is_empty();
        let (done, closed) = dialog::show(ui, "glyphs.smartSet", title.as_str(), WIDE, |ui| {
            let (mut name, mut tree, mut shelf) = (None, now.tree.clone(), None);
            panel::dialog(ui, "smart set", |ui| {
                let field = panel::row(ui, words.set_name.as_str());
                name = Text::new(words.set_name.as_str(), Some(&now.name)).bad(now.name.trim().is_empty()).show(ui, field);
                let field = panel::row(ui, words.matching.as_str());
                ui.push_id("match", |ui| page.matching(ui, field, &mut tree));
                ui.add_space(part::XS);
                page.group(ui, &mut tree, 0);
                ui.add_space(part::XS);
                let field = panel::row(ui, words.save_in.as_str());
                let shelves = [Segment::words(Shelf::Font, words.font.as_str()), Segment::words(Shelf::Computer, words.computer.as_str())];
                shelf = panel::segments(ui, field, Some(now.shelf), &shelves);
                if let Some(why) = now.refused.as_deref().or((!read).then_some(words.unread.as_str())) {
                    dialog::refusal(ui, why);
                }
            });
            let top = ui.cursor().top();
            let press = panel::dialog_foot(ui, None, Button::new(words.cancel.as_str()), Button::new(main.as_str()).off(off));
            dialog::beside_buttons(ui, top, &line);
            (name, tree, shelf, press)
        });
        let mut press = None;
        if let Some((name, tree, shelf, pressed)) = done {
            press = pressed;
            if name.is_some() || shelf.is_some() || tree != smart.tree {
                smart.refused = None;
                ui.ctx().request_repaint();
            }
            if let Some(name) = name {
                smart.name = name;
            }
            smart.shelf = shelf.unwrap_or(smart.shelf);
            smart.tree = tree;
        }
        if closed || press == Some(DialogPress::Cancel) {
            return None;
        }
        if press == Some(DialogPress::Main) && !off {
            return self.keep_smart(smart, cx);
        }
        Some(smart)
    }

    /// Makes the set, or changes it. The dialog waits for the answer; `None` where it need not.
    fn keep_smart(&mut self, mut smart: Box<Smart>, cx: &mut PlaceCx<'_>) -> Option<Box<Smart>> {
        let name = smart.name.trim().to_string();
        match &smart.own {
            None => {
                let mut params = json!({ "name": name, "rules": smart.tree.to_json() });
                if smart.shelf == Shelf::Font {
                    put(&mut params, "folder", json!(FONT_FILTERS));
                }
                cx.ask("dialog", "fontView.addSmartFilter", params);
            }
            Some((path, shelf)) if *shelf == smart.shelf => {
                let params = json!({ "filter": path_value(path), "name": name, "rules": smart.tree.to_json() });
                cx.ask("dialog", "fontView.editFilter", params);
            }
            Some((path, _)) => {
                let own = OwnSet { name, path: path.clone(), names: Vec::new(), rules: Some(smart.tree.clone()), folder: false };
                self.known.read_own(cx);
                let (steps, there) = self.known.moved_set(&own);
                self.moving = Some(there);
                cx.ask("moved", "command.batch", json!({ "label": mine::step(smart.shelf), "steps": steps }));
            }
        }
        smart.waits = true;
        Some(smart)
    }

    /// The set was made or changed: it shows.
    pub(super) fn smart_made(&mut self, reply: &Value, cx: &mut PlaceCx<'_>) {
        self.known.read_own(cx);
        let mut path: Vec<String> =
            reply.get("filter").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        // The engine names a set of this computer by its place among the sets alone.
        if data::shelf_of(&path) == Shelf::Computer {
            path.insert(0, "filters".to_string());
        }
        if self.known.own.iter().any(|own| own.path == path) {
            self.show_every();
            self.show.set = Set::Own(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every rule one picks can be read by the engine and shows as what was picked, also after it was kept.
    #[test]
    fn a_new_rule_is_read_and_keeps_what_it_looks_at() {
        let every = [About::Empty, About::Since, About::Width].into_iter().chain(Property::ALL.iter().map(|p| About::Is(*p)));
        for what in every.filter(|a| *a != About::Is(Property::Custom)) {
            let tree = RuleTree { kind: GroupKind::All, rules: vec![RuleNode::Rule(rule(what, "2026-12-24"))] };
            assert!(tree.compile().is_ok(), "{what:?}");
            let again = RuleTree::from_json(&tree.to_json()).unwrap();
            let Some(RuleNode::Rule(read)) = again.rules.first() else { panic!("{what:?}") };
            assert_eq!(about(read), what, "{what:?}");
        }
    }

    /// A label one picks finds every color that reads as it, stays one rule when it is kept, and "is not" finds the others. A
    /// rule with one color of a label finds that color alone.
    #[test]
    fn a_rule_about_a_label_finds_all_its_colors() {
        use glyphcraft_model::ColorLabel;
        let letters = 0x61..0x6E_u32;
        let mut s = crate::places::testing::font_of(&letters.clone().collect::<Vec<_>>(), &[]);
        let names: Vec<String> = letters.map(|code| format!("uni{code:04X}")).collect();
        // The first twelve have a color each, the last one has none.
        for (color, name) in (0..12).zip(&names) {
            s.execute("glyph.setColorLabel", &json!({"glyphs": [name], "color": color})).unwrap();
        }
        let color_of = |s: &glyphcraft_engine::Session, name: &str| s.font().unwrap().glyph(name).unwrap().info.color;
        let mut check = |op: RuleOp, node: RuleNode, finds: &[u8]| {
            let tree = RuleTree { kind: GroupKind::All, rules: vec![node.clone()] };
            assert_eq!(RuleTree::from_json(&tree.to_json()).unwrap().rules, [node]);
            let reply = s.execute("fontView.queryGlyphs", &json!({ "rules": tree.to_json() })).unwrap();
            let found: Vec<&str> = reply["glyphs"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
            for name in &names {
                let has = matches!(color_of(&s, name), Some(ColorLabel::Index(color)) if finds.contains(&color));
                assert_eq!(found.contains(&name.as_str()), has == (op == RuleOp::Is), "{op:?} {finds:?}: {name}");
            }
        };
        for op in [RuleOp::Is, RuleOp::IsNot] {
            for (nth, colors) in READS.iter().enumerate() {
                let node = label_node(Property::ColorLabel, op, Sought::Label(nth));
                assert_eq!(label_in(&node), Some((Property::ColorLabel, op, Sought::Label(nth))));
                check(op, node, colors);
            }
            let yellow = label_node(Property::ColorLabel, op, Sought::Color(3));
            assert_eq!(label_in(&yellow), Some((Property::ColorLabel, op, Sought::Color(3))));
            check(op, yellow, &[3]);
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
        assert_eq!(ask(rule(About::Empty, "")), ["uni0061", "uni0600", "uniE000"]);
        assert_eq!(ask(Rule { op: RuleOp::IsNot, ..rule(About::Empty, "") }), ["uni006E", "uni0020", "uni200D", "uni2800"]);
        let checks = crate::places::release::letters::empty(&s);
        assert_eq!(checks.iter().map(|n| &**n).collect::<Vec<_>>(), ["uni0061", "uni0600"]);
        let kept = Rule { value: RuleValue::Text(EMPTY_OR_SPACE.to_string()), ..rule(About::Empty, "") };
        assert_eq!(about(&kept), About::Empty);
    }
}
