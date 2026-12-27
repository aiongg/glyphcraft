//! Warnings the feature file specification asks for that fea-rs does not give, read from its
//! parse tree: a `languagesystem` statement after a feature, the old `excludeDFLT` and
//! `includeDFLT` spellings, a `FontRevision` without three decimals (in place of fea-rs's warning,
//! which does not say how it is read), class pairs an earlier subtable shadows, and a class without glyphs
//! that a rule uses. [`unreachable`]
//! adds rules that can never match. Nothing here changes a table.
//!
//! Both only speak when sure: a rule with a glyph set that cannot be read from the code (a
//! predicate, an undefined class) is left alone.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use fea_rs::{Kind, Node, NodeOrToken};

/// Most glyph names looked at, and pairs of rules compared, in one walk. Past it the walk stops
/// noting shadowed pairs and unreachable rules.
const MAX_WORK: usize = 8_000_000;
/// Deepest tree the walk descends.
const MAX_DEPTH: usize = 64;
/// Most bytes of an earlier rule quoted in a message.
const QUOTE_BYTES: usize = 80;

/// A message about the statement at this range of the tree.
pub(crate) type Found = (Range<usize>, String);

/// The glyphs a place in a rule matches; `None` when the code does not say.
type Set = Option<Rc<BTreeSet<String>>>;

/// The classes on one side of a subtable's class pairs, and all their glyphs.
type Side = (BTreeSet<Rc<BTreeSet<String>>>, HashSet<String>);

/// The specification's warnings, at most `max`.
pub(crate) fn warnings(root: &Node, max: usize) -> Vec<Found> {
    let mut walk = Walk::new(Want::Warnings, max);
    walk.spellings(root);
    walk.block(root, 0);
    walk.empty_classes(root);
    walk.found
}

/// The rules that can never match because an earlier rule of their lookup matches wherever they
/// would, at most `max`. Only contextual and `ignore` rules are compared: the order of other
/// rules of one lookup does not decide which applies.
pub(crate) fn unreachable(root: &Node, max: usize) -> Vec<Found> {
    let mut walk = Walk::new(Want::Unreachable, max);
    walk.block(root, 0);
    walk.found
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Want {
    Warnings,
    Unreachable,
}

/// One contextual rule as what it matches.
struct Context {
    /// The glyphs before the input, nearest first.
    before: Vec<Set>,
    /// The input and what follows it.
    from: Vec<Set>,
    text: String,
}

/// The consecutive rules of one kind that go into one lookup.
#[derive(Default)]
struct Run {
    /// Contextual rules so far, and whether they position (`GPOS`) rather than substitute.
    contexts: Vec<Context>,
    positions: bool,
    /// The class pairs of the subtable being filled: its two sides' classes and their glyphs.
    classes: [Side; 2],
    /// The first glyphs of the lookup's earlier class subtables.
    earlier: HashSet<String>,
    /// A pair rule of this lookup could not be read, so its subtables are not known.
    lost: bool,
}

impl Run {
    fn subtable_break(&mut self) {
        let [(first, glyphs), (second, others)] = &mut self.classes;
        self.earlier.extend(glyphs.drain());
        first.clear();
        second.clear();
        others.clear();
    }
}

struct Walk {
    want: Want,
    classes: HashMap<String, Set>,
    found: Vec<Found>,
    max: usize,
    work: usize,
    /// Whether a feature block has been passed.
    after_feature: bool,
    /// The names of the classes defined without a glyph.
    empty: HashSet<String>,
    /// Where classes are defined, in the order of the text.
    definitions: Vec<Range<usize>>,
}

impl Walk {
    fn new(want: Want, max: usize) -> Self {
        Self {
            want,
            classes: HashMap::new(),
            found: Vec::new(),
            max,
            work: MAX_WORK,
            after_feature: false,
            empty: HashSet::new(),
            definitions: Vec::new(),
        }
    }

    fn say(&mut self, range: Range<usize>, message: String) {
        if self.found.len() < self.max {
            self.found.push((range, message));
        }
    }

    /// Takes `cost` from the work left; false once it is used up.
    fn spend(&mut self, cost: usize) -> bool {
        match self.work.checked_sub(cost.max(1)) {
            Some(left) => {
                self.work = left;
                true
            }
            None => {
                self.work = 0;
                false
            }
        }
    }

    /// The deprecated spellings, wherever they are.
    fn spellings(&mut self, root: &Node) {
        let mut at = 0usize;
        for token in root.iter_tokens() {
            let text = token.as_str();
            let new = match text {
                "excludeDFLT" => Some("exclude_dflt"),
                "includeDFLT" => Some("include_dflt"),
                _ => None,
            };
            if let Some(new) = new.filter(|_| matches!(token.kind, Kind::ExcludeDfltKw | Kind::IncludeDfltKw)) {
                self.say(at..at.saturating_add(text.len()), format!("`{text}` is deprecated: write `{new}`"));
            }
            at = at.saturating_add(text.len());
        }
    }

    /// Each class without glyphs, at the first place that uses it and is no definition of a class.
    fn empty_classes(&mut self, root: &Node) {
        if self.empty.is_empty() {
            return;
        }
        let definitions = std::mem::take(&mut self.definitions);
        let mut at = 0usize;
        for token in root.iter_tokens() {
            let text = token.as_str();
            let range = at..at.saturating_add(text.len());
            at = range.end;
            if token.kind != Kind::NamedGlyphClass || !self.empty.contains(text) {
                continue;
            }
            let after = definitions.partition_point(|d| d.end <= range.start);
            if definitions.get(after).is_some_and(|d| d.start <= range.start) {
                continue;
            }
            self.empty.remove(text);
            self.say(range, format!("the class `{text}` is empty, so nothing matches it"));
        }
    }

    /// The statements of the file or of one block, in order. Each block starts lookups anew.
    fn block(&mut self, block: &Node, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let mut run = Run::default();
        for node in block.iter_children().filter_map(NodeOrToken::as_node) {
            match node.kind() {
                Kind::GlyphClassDefNode => self.class_def(node),
                Kind::MarkClassNode => self.mark_class(node),
                Kind::SubtableNode => run.subtable_break(),
                Kind::GposType2 => {
                    run.contexts.clear();
                    self.pair(node, &mut run);
                }
                Kind::GsubType6 | Kind::GposType8 | Kind::GsubIgnore | Kind::GposIgnore => {
                    let positions = matches!(node.kind(), Kind::GposType8 | Kind::GposIgnore);
                    // A contextual rule ends the lookup of the class pairs before it.
                    let contexts = if positions == run.positions { std::mem::take(&mut run.contexts) } else { Vec::new() };
                    run = Run { positions, contexts, ..Run::default() };
                    self.contextual(node, &mut run);
                }
                other => {
                    match other {
                        Kind::LanguageSystemNode if self.after_feature && self.want == Want::Warnings => self.say(
                            node.range(),
                            "`languagesystem` after a feature block: write every languagesystem statement before the first feature".into(),
                        ),
                        Kind::FeatureNode | Kind::AaltFeatureNode => self.after_feature = true,
                        Kind::HeadFontRevisionNode => self.font_revision(node),
                        _ => {}
                    }
                    // Any other statement ends the lookup, and may hold blocks of its own.
                    run = Run::default();
                    self.block(node, depth + 1);
                }
            }
        }
    }

    fn font_revision(&mut self, node: &Node) {
        if self.want != Want::Warnings {
            return;
        }
        let Some(token) = node.iter_children().filter_map(NodeOrToken::as_token).find(|t| t.kind == Kind::Float) else { return };
        let text = token.text.as_str();
        let decimals = text.split_once('.').map_or(0, |(_, d)| d.len());
        if decimals > 3 {
            self.say(node.range(), format!("FontRevision {text} has {decimals} decimals: write three decimal places"));
        } else if decimals < 3
            && let Ok(value) = text.parse::<f64>()
        {
            self.say(node.range(), format!("FontRevision {text} is read as {value:.3}: write three decimal places"));
        }
    }

    fn class_def(&mut self, node: &Node) {
        let mut children = node.iter_children().filter(|c| !matches!(c.kind(), Kind::Whitespace | Kind::Comment));
        let Some(name) = children.next().and_then(NodeOrToken::token_text) else { return };
        let name = name.to_string();
        let set = match children.find(|c| is_item(c.kind())) {
            Some(item) => self.set(item),
            None => None,
        };
        if set.as_ref().is_some_and(|s| s.is_empty()) {
            self.empty.insert(name.clone());
        } else {
            self.empty.remove(&name);
        }
        self.definitions.push(node.range());
        self.classes.insert(name, set);
    }

    fn mark_class(&mut self, node: &Node) {
        let items: Vec<&NodeOrToken> = node.iter_children().filter(|c| is_item(c.kind())).collect();
        let [glyphs, .., name] = items.as_slice() else { return };
        let Some(name) = name.token_text().map(str::to_string) else { return };
        let added = self.set(glyphs);
        let set = match (self.classes.remove(&name), added) {
            (None, added) => added,
            (Some(Some(mut old)), Some(added)) => {
                if self.spend(added.len()) {
                    Rc::make_mut(&mut old).extend(added.iter().cloned());
                    Some(old)
                } else {
                    None
                }
            }
            _ => None,
        };
        self.classes.insert(name, set);
    }

    /// The glyphs of one glyph, class, range or class name.
    fn set(&mut self, item: &NodeOrToken) -> Set {
        match item {
            NodeOrToken::Token(t) => match t.kind {
                Kind::GlyphName | Kind::Cid => Some(Rc::new(BTreeSet::from([t.text.trim_start_matches('\\').to_string()]))),
                Kind::NamedGlyphClass => self.classes.get(t.text.as_str()).cloned().flatten(),
                _ => None,
            },
            NodeOrToken::Node(n) => match n.kind() {
                Kind::GlyphClass => {
                    // `[@name]` alone shares the named class.
                    let mut parts = Vec::new();
                    for child in n.iter_children() {
                        match child.kind() {
                            Kind::Whitespace | Kind::Comment | Kind::LSquare | Kind::RSquare => {}
                            _ => parts.push(self.set(child)?),
                        }
                    }
                    if let [one] = parts.as_slice() {
                        return Some(one.clone());
                    }
                    let mut all = BTreeSet::new();
                    for part in parts {
                        if !self.spend(part.len()) {
                            return None;
                        }
                        all.extend(part.iter().cloned());
                    }
                    Some(Rc::new(all))
                }
                Kind::GlyphRange => {
                    let mut ends = n.iter_children().filter_map(NodeOrToken::as_token).filter(|t| t.kind == Kind::GlyphName);
                    let (from, to) = (ends.next()?, ends.next()?);
                    let names = crate::lift::expand(from.text.trim_start_matches('\\'), to.text.trim_start_matches('\\'))?.names;
                    self.spend(names.len()).then(|| Rc::new(names.into_iter().collect()))
                }
                _ => None,
            },
        }
    }

    /// A pair positioning rule. fea-rs (write-fonts' `ClassPairPosBuilder`) starts a subtable
    /// when a class is neither one of the current subtable's nor disjoint from them all, and a
    /// first glyph an earlier subtable covers never reaches a later one.
    fn pair(&mut self, node: &Node, run: &mut Run) {
        if self.want != Want::Warnings || run.lost {
            return;
        }
        if node.iter_children().any(|c| c.kind() == Kind::EnumKw) {
            return;
        }
        let items: Vec<&NodeOrToken> = node.iter_children().filter(|c| is_item(c.kind())).take(2).collect();
        let [first, second] = items.as_slice() else { return };
        if items.iter().all(|i| matches!(i.kind(), Kind::GlyphName | Kind::Cid)) {
            return;
        }
        let (Some(first), Some(second)) = (self.set(first), self.set(second)) else {
            run.lost = true;
            return;
        };
        if !self.spend(first.len().saturating_add(second.len()).saturating_mul(2)) {
            run.lost = true;
            return;
        }
        let sides = [first.clone(), second];
        let fits = run.classes.iter().zip(&sides).all(|((classes, glyphs), set)| classes.contains(set) || set.iter().all(|g| !glyphs.contains(g)));
        if !fits {
            run.subtable_break();
        }
        if let Some(glyph) = first.iter().find(|g| run.earlier.contains(*g)) {
            self.say(
                node.range(),
                format!("this class pair may never apply: `{glyph}` of its first class is in an earlier subtable of the lookup, which is read first"),
            );
        }
        for ((classes, glyphs), set) in run.classes.iter_mut().zip(sides) {
            if !classes.contains(&set) {
                glyphs.extend(set.iter().cloned());
                classes.insert(set);
            }
        }
    }

    fn contextual(&mut self, node: &Node, run: &mut Run) {
        if self.want != Want::Unreachable {
            return;
        }
        if matches!(node.kind(), Kind::GsubIgnore | Kind::GposIgnore) {
            for statement in node.iter_children().filter_map(NodeOrToken::as_node) {
                if statement.kind() == Kind::IgnoreRuleStatementNode {
                    self.rule(statement, node, run);
                }
            }
        } else {
            self.rule(node, node, run);
        }
    }

    /// Compares the rule whose sequences are under `node`, written in `statement`, with the
    /// lookup's earlier rules.
    fn rule(&mut self, node: &Node, statement: &Node, run: &mut Run) {
        // Attachment rules carry glyphs outside the sequences read here.
        if node.iter_tokens().any(|t| matches!(t.kind, Kind::MarkKw | Kind::BaseKw | Kind::LigatureKw | Kind::CursiveKw)) {
            return;
        }
        let mut before = Vec::new();
        let mut from = Vec::new();
        for part in node.iter_children().filter_map(NodeOrToken::as_node) {
            match part.kind() {
                Kind::BacktrackSequence => {
                    for item in part.iter_children().filter(|c| is_item(c.kind())) {
                        before.push(self.set(item));
                    }
                    before.reverse();
                }
                Kind::ContextSequence => {
                    for glyph in part.iter_children().filter_map(NodeOrToken::as_node) {
                        if let Some(item) = glyph.iter_children().find(|c| is_item(c.kind())) {
                            from.push(self.set(item));
                        }
                    }
                }
                Kind::LookaheadSequence => {
                    for item in part.iter_children().filter(|c| is_item(c.kind())) {
                        from.push(self.set(item));
                    }
                }
                _ => {}
            }
        }
        // A rule with an unread or empty place is neither reported nor able to cover another.
        if from.is_empty() || before.iter().chain(&from).any(|s| s.as_ref().is_none_or(|s| s.is_empty())) {
            return;
        }
        let rule = Context { before, from, text: quote(statement) };
        let mut covering = None;
        for earlier in &run.contexts {
            if self.covers(earlier, &rule) {
                covering = Some(earlier.text.clone());
                break;
            }
            if self.work == 0 {
                return;
            }
        }
        match covering {
            Some(text) => {
                self.say(statement.range(), format!("this rule never matches: the earlier rule `{text}` of its lookup matches wherever it would"))
            }
            None => run.contexts.push(rule),
        }
    }

    /// Whether `earlier` matches at every place `later` does.
    fn covers(&mut self, earlier: &Context, later: &Context) -> bool {
        if !self.spend(1) || earlier.before.len() > later.before.len() || earlier.from.len() > later.from.len() {
            return false;
        }
        for (wide, narrow) in earlier.before.iter().zip(&later.before).chain(earlier.from.iter().zip(&later.from)) {
            let (Some(wide), Some(narrow)) = (wide, narrow) else { return false };
            if narrow.len() > wide.len() || !self.spend(narrow.len()) || !narrow.is_subset(wide) {
                return false;
            }
        }
        true
    }
}

fn is_item(kind: Kind) -> bool {
    matches!(kind, Kind::GlyphName | Kind::Cid | Kind::NamedGlyphClass | Kind::GlyphClass | Kind::GlyphRange | Kind::GlyphsPredicateNode)
}

/// The statement on one line, cut to [`QUOTE_BYTES`].
fn quote(node: &Node) -> String {
    let mut out = String::new();
    for token in node.iter_tokens() {
        if token.kind == Kind::Comment {
            continue;
        }
        let text = if token.kind == Kind::Whitespace { " " } else { token.text.as_str() };
        if out.len().saturating_add(text.len()) > QUOTE_BYTES {
            out.push('…');
            break;
        }
        out.push_str(text);
    }
    out.trim().to_string()
}
