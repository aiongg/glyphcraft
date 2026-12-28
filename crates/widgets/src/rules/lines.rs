//! The rules as the lines of a list, and what a rule can ask for.
//!
//! What the engine has no property for but its typed conditions know is kept as a typed condition and read back from one
//! ([`Reads`]).

use glyphcraft_glyphquery::{GroupKind, MAX_GROUP_DEPTH, MAX_RULES, Property, QueryError, Rule, RuleNode, RuleOp, RuleTree, RuleValue};

/// What a rule asks for, in the words of the feature list.
pub struct About {
    pub name: &'static str,
    pub reads: Reads,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Reads {
    Is(Property),
    /// A property by the engine's name for it.
    Named(&'static str),
    /// Something a glyph has or not: the typed conditions that say yes and no.
    Holds(&'static str, &'static str),
}

const fn is(name: &'static str, property: Property) -> About {
    About { name, reads: Reads::Is(property) }
}

const fn named(name: &'static str, property: &'static str) -> About {
    About { name, reads: Reads::Named(property) }
}

const fn holds(name: &'static str, yes: &'static str, no: &'static str) -> About {
    About { name, reads: Reads::Holds(yes, no) }
}

/// What a smart filter can ask for, in the order of 10.2.4: the glyph, counts, what it has, the masters, spacing, hints, and a condition of one's own.
pub const EVERYTHING: &[About] = &[
    is("Name", Property::GlyphName),
    is("Tags", Property::Tags),
    is("Script", Property::Script),
    is("Category", Property::Category),
    is("Case", Property::Case),
    is("Has Unicode", Property::HasUnicode),
    is("Exported", Property::ExportGlyph),
    is("Color Label", Property::ColorLabel),
    named("To Review", "toReview"),
    named("Reviewed", "reviewed"),
    is("Differs from Glyph Data", Property::HasCustomGlyphInfo),
    is("Number of Paths", Property::CountOfPaths),
    is("Number of Components", Property::CountOfComponents),
    is("Has Components", Property::HasComponents),
    is("Contains Component", Property::ContainsComponent),
    is("Has Anchors", Property::HasAnchors),
    is("Has Corners", Property::HasCorners),
    is("Has Background Picture", Property::HasBackgroundImage),
    named("Has Note", "hasNote"),
    is("Has Annotations", Property::HasAnnotations),
    is("Has Special Layers", Property::HasSpecialLayers),
    is("Automatic Alignment", Property::IsAutoAligned),
    holds("Automatic Alignment, All Masters", "isAligned == true", "isAligned == false"),
    is("Masters Compatible", Property::MasterCompatible),
    is("Color of This Drawing", Property::LayerColorLabel),
    named("Left", "leftSideBearing"),
    named("Right", "rightSideBearing"),
    named("Width", "width"),
    named("Top", "top"),
    named("Bottom", "bottom"),
    named("Height", "height"),
    is("Has Links", Property::HasMetricsKeys),
    is("Links Out of Date", Property::MetricsKeysOutOfSync),
    is("Broken Links", Property::MetricsKeysInvalid),
    is("Has Kerning Groups", Property::HasKerningGroups),
    is("Has Kerning Pairs", Property::HasKerningPairs),
    is("Has Hints", Property::HasHints),
    is("Has PostScript Hints", Property::HasPostScriptHints),
    is("Has TrueType Hints", Property::HasTrueTypeHints),
    is("Typed Condition", Property::Custom),
];

/// What decides which letters show a guide or an extra metric line.
pub const SCOPE: &[About] = &[
    is("Category", Property::Category),
    is("Script", Property::Script),
    is("Case", Property::Case),
    is("Name", Property::GlyphName),
    is("Typed Condition", Property::Custom),
];

fn condition(text: String) -> Rule {
    Rule { property: Property::Custom, op: RuleOp::Is, value: RuleValue::Text(text) }
}

/// The text of a typed condition that is to hold.
fn text_of(rule: &Rule) -> Option<&str> {
    match &rule.value {
        RuleValue::Text(text) if rule.property == Property::Custom && rule.op == RuleOp::Is => Some(text),
        _ => None,
    }
}

impl Reads {
    /// Whether `rule` is one of these.
    fn has(self, rule: &Rule) -> bool {
        match self {
            Reads::Is(property) => rule.property == property,
            Reads::Named(name) => rule.property.as_str() == name,
            Reads::Holds(yes, no) => text_of(rule).is_some_and(|text| text == yes || text == no),
        }
    }

    /// The rule one starts with.
    pub fn rule(self) -> Rule {
        let property = match self {
            Reads::Is(property) => property,
            Reads::Named(name) => Property::parse(name).unwrap_or(Property::Custom),
            Reads::Holds(yes, _) => return condition(yes.to_owned()),
        };
        let first = property.ops().first().copied().unwrap_or(RuleOp::Is);
        let (op, value) = match property.value_kind() {
            // A name is seldom known whole.
            "text" if property == Property::GlyphName => (RuleOp::Contains, RuleValue::Text(String::new())),
            "category" => (first, RuleValue::Text("Letter".to_owned())),
            "case" => (first, RuleValue::Text("upper".to_owned())),
            "number" => (RuleOp::Gt, RuleValue::Number(0.0)),
            "bool" => (first, RuleValue::Bool(true)),
            "color" => (first, RuleValue::NotSet),
            _ => (first, RuleValue::Text(String::new())),
        };
        Rule { property, op, value }
    }

    /// The answer of a rule that is a yes or no; `None` for another.
    pub fn answer(self, rule: &Rule) -> Option<bool> {
        match (self, &rule.value) {
            (Reads::Holds(yes, _), _) => text_of(rule).map(|text| text == yes),
            (_, RuleValue::Bool(value)) => Some(*value == (rule.op != RuleOp::IsNot)),
            _ => None,
        }
    }

    /// The rule with this answer.
    pub fn answered(self, answer: bool) -> Rule {
        match self {
            Reads::Holds(yes, no) => condition(if answer { yes } else { no }.to_owned()),
            _ => Rule { value: RuleValue::Bool(answer), ..self.rule() },
        }
    }
}

/// The place in `offered` of what `rule` asks for. A typed condition comes last, after those that are read from one.
pub fn about(offered: &[About], rule: &Rule) -> usize {
    offered.iter().position(|about| about.reads.has(rule)).unwrap_or(offered.len().saturating_sub(1))
}

#[derive(Clone, PartialEq)]
pub enum What {
    Rule(Rule),
    /// The lines that follow and are deeper are in it.
    Group(GroupKind),
}

/// One line of the list.
#[derive(Clone, PartialEq)]
pub struct Line {
    /// Its own, so that its fields keep the cursor when lines before it go.
    pub id: u64,
    pub depth: usize,
    pub what: What,
}

/// The rules, line by line.
pub struct Lines {
    /// What a rule can ask for; a typed condition is the last of them.
    pub offered: &'static [About],
    /// Whether all of the rules can go.
    pub may_be_empty: bool,
    /// How the rules outside of any group are joined.
    pub join: GroupKind,
    pub lines: Vec<Line>,
    next: u64,
}

impl Default for Lines {
    fn default() -> Lines {
        let mut lines = Lines::none(EVERYTHING);
        lines.add_rule(None);
        lines
    }
}

impl Lines {
    fn none(offered: &'static [About]) -> Lines {
        Lines { offered, may_be_empty: false, join: GroupKind::All, lines: Vec::new(), next: 0 }
    }

    /// The rules of a smart filter.
    pub fn of(tree: &RuleTree) -> Lines {
        let mut lines = Lines { join: tree.kind, ..Lines::none(EVERYTHING) };
        lines.take(tree, 0);
        lines
    }

    /// The rules that say which letters show something, from the condition the font keeps; without one there are none.
    /// What [`SCOPE`] doesn't offer is a typed condition.
    pub fn of_scope(condition: &str) -> Lines {
        let condition = condition.trim();
        let mut lines = Lines { may_be_empty: true, ..Lines::none(SCOPE) };
        if !condition.is_empty() {
            let tree = super::read::tree(condition);
            lines.join = tree.kind;
            lines.take(&tree, 0);
        }
        lines
    }

    /// The condition the font keeps for these rules; empty without any.
    pub fn condition(&self) -> Result<String, QueryError> {
        if self.lines.is_empty() { Ok(String::new()) } else { self.tree().compile().map(|expr| expr.to_string()) }
    }

    /// Goes no deeper than a tree of the engine is.
    fn take(&mut self, tree: &RuleTree, depth: usize) {
        for node in &tree.rules {
            match node {
                RuleNode::Rule(rule) => {
                    let line = self.line(depth, What::Rule(plain_rule(rule)));
                    self.lines.push(line);
                }
                RuleNode::Group(group) => {
                    let line = self.line(depth, What::Group(group.kind));
                    self.lines.push(line);
                    self.take(group, depth.saturating_add(1));
                }
            }
        }
    }

    fn line(&mut self, depth: usize, what: What) -> Line {
        self.next = self.next.wrapping_add(1);
        Line { id: self.next, depth, what }
    }

    pub fn tree(&self) -> RuleTree {
        let mut lines = self.lines.iter().peekable();
        RuleTree { kind: self.join, rules: nodes(&mut lines, 0) }
    }

    /// Where the lines of the group at `at` end, and how deep they are; `None` is the list itself.
    fn inside(&self, at: Option<usize>) -> (usize, usize) {
        let Some((at, group)) = at.and_then(|at| Some((at, self.lines.get(at)?))) else { return (self.lines.len(), 0) };
        let first = at.saturating_add(1);
        let many = self.lines.iter().skip(first).take_while(|line| line.depth > group.depth).count();
        (first.saturating_add(many), group.depth.saturating_add(1))
    }

    /// Whether one more rule, or a group with one, has room in the group at `at`.
    pub fn takes_rule(&self) -> bool {
        self.lines.len() < MAX_RULES
    }

    pub fn takes_group(&self, at: Option<usize>) -> bool {
        // The list itself is the first group.
        self.lines.len().saturating_add(1) < MAX_RULES && self.inside(at).1.saturating_add(2) <= MAX_GROUP_DEPTH
    }

    /// A new rule at the end of the group at `at`. It asks for the same as the one before it. Gives its place.
    pub fn add_rule(&mut self, at: Option<usize>) -> usize {
        let (end, depth) = self.inside(at);
        let before = end.checked_sub(1).and_then(|last| self.lines.get(last)).and_then(|line| match &line.what {
            What::Rule(rule) => self.offered.get(about(self.offered, rule)),
            What::Group(_) => None,
        });
        let rule = before.or(self.offered.first()).map_or(Reads::Is(Property::GlyphName), |about| about.reads).rule();
        let line = self.line(depth, What::Rule(rule));
        let end = end.min(self.lines.len());
        self.lines.insert(end, line);
        end
    }

    /// A new group with one rule at the end of the group at `at`. Gives the place of the rule.
    /// A rule after the one at `at`, which asks for the same.
    pub fn add_after(&mut self, at: usize) -> usize {
        let Some(line) = self.lines.get(at) else { return self.add_rule(None) };
        let depth = line.depth;
        let reads = match &line.what {
            What::Rule(rule) => self.offered.get(about(self.offered, rule)),
            What::Group(_) => None,
        };
        let rule = reads.or(self.offered.first()).map_or(Reads::Is(Property::GlyphName), |about| about.reads).rule();
        let line = self.line(depth, What::Rule(rule));
        let end = at.saturating_add(1).min(self.lines.len());
        self.lines.insert(end, line);
        end
    }

    pub fn add_group(&mut self, at: Option<usize>) -> usize {
        let (end, depth) = self.inside(at);
        let end = end.min(self.lines.len());
        let group = self.line(depth, What::Group(GroupKind::Any));
        let rule =
            self.line(depth.saturating_add(1), What::Rule(self.offered.first().map_or(Reads::Is(Property::GlyphName), |about| about.reads).rule()));
        self.lines.splice(end..end, [group, rule]);
        end.saturating_add(1)
    }

    /// Whether the line can go: a filter keeps one rule.
    pub fn lets_go(&self, at: usize) -> bool {
        if self.may_be_empty {
            return at < self.lines.len();
        }
        match self.lines.get(at).map(|line| &line.what) {
            Some(What::Rule(_)) => self.lines.iter().filter(|line| matches!(line.what, What::Rule(_))).count() > 1,
            Some(What::Group(_)) => self.lines.len() > 1,
            None => false,
        }
    }

    /// Takes the line out. The rules of a group stay and move up a level; a group that has no rule left goes too.
    pub fn remove(&mut self, at: usize) {
        if at >= self.lines.len() {
            return;
        }
        let (end, _) = self.inside(Some(at));
        for line in self.lines.iter_mut().take(end).skip(at.saturating_add(1)) {
            line.depth = line.depth.saturating_sub(1);
        }
        let line = self.lines.remove(at);
        let above = at.checked_sub(1).filter(|above| {
            let deeper = self.lines.get(at).is_some_and(|next| next.depth >= line.depth && line.depth > 0);
            !deeper && self.lines.get(*above).is_some_and(|above| matches!(above.what, What::Group(_)) && above.depth < line.depth)
        });
        if let Some(above) = above {
            self.remove(above);
        }
    }
}

/// The nodes from here on that are at least `depth` deep. The depth of the lines is that of the engine's groups.
fn nodes<'a>(lines: &mut std::iter::Peekable<impl Iterator<Item = &'a Line>>, depth: usize) -> Vec<RuleNode> {
    let mut found = Vec::new();
    while let Some(line) = lines.next_if(|line| line.depth >= depth) {
        found.push(match &line.what {
            What::Rule(rule) => RuleNode::Rule(rule.clone()),
            What::Group(kind) => RuleNode::Group(RuleTree { kind: *kind, rules: nodes(&mut *lines, depth.saturating_add(1)) }),
        });
    }
    found
}

/// The same rule without a comparison the dialog has no field for: a condition that isn't to hold is one with NOT.
fn plain_rule(rule: &Rule) -> Rule {
    match &rule.value {
        RuleValue::Text(text) if rule.property == Property::Custom && rule.op == RuleOp::IsNot => condition(format!("NOT ({text})")),
        _ => rule.clone(),
    }
}
