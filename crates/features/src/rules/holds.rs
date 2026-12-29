//! Whether an exception holds, and the code that makes it hold (`featureRules.exceptionsHold`).
//!
//! `ignore sub t' a;` keeps a letter from the rules behind it **in its own lookup** only, and the compiler puts rules
//! into one lookup as long as they are of one kind and have the same flags. An exception is a contextual rule, so
//! `sub t by t.fina;` behind it begins another lookup and changes every `t`. Written `sub t' by t.fina;` it is
//! contextual too, stands in the lookup of the exception, and leaves the letter alone where the exception matches.
//!
//! **The rule** ([`Exceptions::settle`]). A replacement joins the lookup of an exception before it when the first letter
//! it takes may be one the exception keeps, and both hold for the same feature, named lookup, language, flags and
//! condition. In one lookup the first rule that fits a place in the text wins, and no rule sees what another one made.
//! So a replacement that stands before a joined one and takes or makes the same letters joins with it, in the order they
//! have; and one that would lose letters another rule makes for it, or would have to pass a rule by hand that has to do
//! with its letters, stays where it is. The caller tells the user of what is left ([`Exceptions::unheld`]). A marked
//! replacement without an exception loses its marks again, so the code says no more than it must.
//!
//! Only rules between the marks of the app are written anew, and rules by hand that the caller names because the user
//! asked for it. A replacement by hand is never touched otherwise: an exception without effect is found by
//! [`Exceptions::idle`].

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use super::edit::{self, Beside, Body, put_beside};
use super::sets::Sets;
use super::{Build, EntryRules, Item, MAX_RULES, Position, Rule, RuleKind, read};
use crate::source_map::EntryRef;
use glyphcraft_model::Snippet;

/// Most rules one look goes through, counted each time, and most places whose rules are settled.
const MAX_WORK: usize = 4_000_000;
const MAX_PLACES: usize = 1_000;

/// Whether two sets have a glyph in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Meet {
    No,
    /// Part of a set could not be read.
    Perhaps,
    Yes,
}

#[derive(Debug, Default)]
struct Glyphs {
    names: HashSet<String>,
    /// Part of it could not be read.
    open: bool,
}

impl Glyphs {
    fn meet(&self, other: &Glyphs) -> Meet {
        let (few, many) = if self.names.len() <= other.names.len() { (self, other) } else { (other, self) };
        let some = |g: &Glyphs| g.open || !g.names.is_empty();
        if few.names.iter().any(|n| many.names.contains(n)) {
            Meet::Yes
        } else if (self.open && some(other)) || (other.open && some(self)) {
            Meet::Perhaps
        } else {
            Meet::No
        }
    }
}

/// The glyphs of a rule: those of the first letter it takes, those of the others, and what it gives.
#[derive(Debug, Default)]
struct Letters {
    first: Glyphs,
    rest: Glyphs,
    out: Glyphs,
}

/// An exception that keeps no letter from any rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Idle {
    /// Replacements for the same language, lookup and flags change its letters: marked and brought behind it they would
    /// keep to it.
    pub repair: bool,
}

/// Code with one step done towards exceptions that hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    pub code: String,
    /// The rule that went from one index to another, further up.
    moved: Option<(usize, usize)>,
}

impl Settled {
    /// The index now of the rule that was at `at`.
    pub fn index(&self, at: usize) -> usize {
        match self.moved {
            Some((from, to)) if at == from => to,
            Some((from, to)) if (to..from).contains(&at) => at.saturating_add(1),
            _ => at,
        }
    }
}

/// The rules of an entry, looked at for what their exceptions do.
pub struct Exceptions<'r, 's, 'a> {
    entry: EntryRef,
    code: &'r str,
    rules: &'r EntryRules,
    sets: &'s mut Sets<'a>,
    letters: HashMap<usize, Rc<Letters>>,
    left: usize,
}

/// A stretch of rules of one lookup that begins with an exception, as the indexes of its first and last rule.
#[derive(Clone, Copy, Debug)]
struct Run {
    first: usize,
    last: usize,
}

/// Whether the rule stands in a contextual lookup, and whether in one that moves letters.
pub(super) fn chained(rule: &Rule) -> Option<bool> {
    let moves = rule.position.is_some();
    let is = rule.position == Some(Position::Contextual) || (!moves && matches!(rule.kind, RuleKind::Exception | RuleKind::Contextual));
    // One for the start or end of a word is alone in its lookup.
    (is && !rule.reverse && !rule.edges.any()).then_some(moves)
}

/// Whether the rule is an exception to substitutions.
fn keeps(rule: &Rule) -> bool {
    rule.kind == RuleKind::Exception && !rule.is_off() && chained(rule) == Some(false)
}

/// What a replacement does that is marked and looks at no neighbor: `sub t' by t.fina;`.
pub(super) fn marked(rule: &Rule) -> Option<RuleKind> {
    let bare = rule.kind == RuleKind::Contextual && rule.pattern.before.is_empty() && rule.pattern.after.is_empty();
    let runs = rule.pattern.input.iter().any(|i| !i.lookups.is_empty());
    rule.change.filter(|_| bare && !runs && !rule.reverse && !rule.edges.any() && rule.position.is_none())
}

fn is_replacement(kind: RuleKind) -> bool {
    matches!(kind, RuleKind::Single | RuleKind::Ligature | RuleKind::Multiple | RuleKind::Alternates | RuleKind::Delete)
}

/// Whether both hold for the same feature, lookup, language, flags and condition.
pub(super) fn together(a: &Rule, b: &Rule) -> bool {
    let (p, q) = (&a.place, &b.place);
    a.section == b.section
        && (Arc::ptr_eq(p, q)
            || (p.feature == q.feature
                && p.lookup == q.lookup
                && p.script == q.script
                && p.languages == q.languages
                && p.flags == q.flags
                && p.condition == q.condition))
}

/// Whether no build has both.
fn apart(a: &Rule, b: &Rule) -> bool {
    a.is_off() || b.is_off() || matches!((a.place.build, b.place.build), (Build::Variable, Build::Static) | (Build::Static, Build::Variable))
}

/// Whether the compiler puts plain rules of the two kinds into one lookup when they stand side by side.
pub(super) fn one_lookup(a: RuleKind, b: RuleKind) -> bool {
    use RuleKind::{Delete, Ligature, Multiple, Single};
    a == b
        || matches!((a, b), (Single, Ligature | Multiple | Delete) | (Ligature | Multiple | Delete, Single) | (Multiple, Delete) | (Delete, Multiple))
}

impl<'r, 's, 'a> Exceptions<'r, 's, 'a> {
    /// `code` is the code of `entry` that [`read`] read as `rules`, and `sets` holds what the font's entries were read as.
    pub fn new(entry: EntryRef, code: &'r str, rules: &'r EntryRules, sets: &'s mut Sets<'a>) -> Self {
        Self { entry, code, rules, sets, letters: HashMap::new(), left: MAX_WORK }
    }

    fn rule(&self, at: usize) -> Option<&'r Rule> {
        self.rules.rules.get(at)
    }

    /// Counts a rule that is looked at; whether there is room for more.
    fn goes_on(&mut self) -> bool {
        self.left = self.left.saturating_sub(1);
        self.left > 0
    }

    fn glyphs(&mut self, items: impl Iterator<Item = &'r Item>) -> Glyphs {
        let mut out = Glyphs::default();
        for item in items {
            let set = self.sets.item(self.entry, self.code, item);
            out.open |= !set.complete;
            out.names.extend(set.names.iter().cloned());
        }
        out
    }

    fn letters(&mut self, at: usize) -> Rc<Letters> {
        if let Some(known) = self.letters.get(&at) {
            return Rc::clone(known);
        }
        let mut out = Letters::default();
        if let Some(rule) = self.rule(at) {
            let patterns = || std::iter::once(&rule.pattern).chain(&rule.also);
            out.first = self.glyphs(patterns().filter_map(|p| p.input.first()));
            out.rest = self.glyphs(patterns().flat_map(|p| p.input.iter().skip(1)));
            out.out = self.glyphs(rule.results.iter());
        }
        let out = Rc::new(out);
        self.letters.insert(at, Rc::clone(&out));
        out
    }

    fn meet(&mut self, a: &Glyphs, b: &Glyphs) -> Meet {
        if self.goes_on() { a.meet(b) } else { Meet::Perhaps }
    }

    /// Whether what `a` gives is taken by `b`.
    fn feeds(&mut self, a: usize, b: usize) -> Meet {
        let (a, b) = (self.letters(a), self.letters(b));
        self.meet(&a.out, &b.first).max(self.meet(&a.out, &b.rest))
    }

    /// Whether the two take the same letters.
    fn compete(&mut self, a: usize, b: usize) -> Meet {
        let (a, b) = (self.letters(a), self.letters(b));
        let first = self.meet(&a.first, &b.first).max(self.meet(&a.first, &b.rest));
        first.max(self.meet(&a.rest, &b.first)).max(self.meet(&a.rest, &b.rest))
    }

    /// Whether it matters which of the two comes first.
    fn bears_on(&mut self, a: usize, b: usize) -> Meet {
        self.compete(a, b).max(self.feeds(a, b)).max(self.feeds(b, a))
    }

    /// The last rule of the lookup that the rule at `from` stands in.
    fn run_end(&mut self, from: usize) -> usize {
        let mut last = from;
        let Some(head) = self.rule(from) else { return last };
        for (at, rule) in self.rules.rules.iter().enumerate().skip(from.saturating_add(1)) {
            if !self.goes_on() {
                break;
            }
            if apart(head, rule) {
                continue;
            }
            if !together(head, rule) || chained(rule) != chained(head) {
                break;
            }
            last = at;
        }
        last
    }

    /// Whether the rule is a replacement that looks at no neighbor and can be marked: `delete a;` has no such form.
    fn is_plain(&self, rule: &Rule) -> bool {
        let word = self.code.get(rule.span.clone()).unwrap_or_default();
        is_replacement(rule.kind) && !rule.reverse && !word.starts_with("del")
    }

    /// Whether the exception at `at` keeps no letter from any rule; `None` when it does, when that can't be told, and for
    /// a rule that is no exception.
    pub fn idle(&mut self, at: usize) -> Option<Idle> {
        let head = self.rule(at).filter(|r| r.kind == RuleKind::Exception && !r.is_off())?;
        let kind = chained(head)?;
        let mine = self.letters(at);
        for (other, rule) in self.rules.rules.iter().enumerate().skip(at.saturating_add(1)) {
            if !self.goes_on() {
                return None;
            }
            if apart(head, rule) {
                continue;
            }
            if !together(head, rule) || chained(rule) != Some(kind) {
                // Code that was not understood can hold more rules of the lookup.
                if rule.kind == RuleKind::Text {
                    return None;
                }
                break;
            }
            if rule.kind != RuleKind::Exception {
                let its = self.letters(other);
                if self.meet(&mine.first, &its.first) != Meet::No {
                    return None;
                }
            }
        }
        Some(Idle { repair: !self.could_keep(at).is_empty() })
    }

    /// The replacements for the same place as the exception at `at` whose first letter it keeps.
    pub fn could_keep(&mut self, at: usize) -> Vec<usize> {
        let Some(head) = self.rule(at).filter(|r| keeps(r)) else { return Vec::new() };
        let mine = self.letters(at);
        let mut out = Vec::new();
        for (other, rule) in self.rules.rules.iter().enumerate() {
            if !self.goes_on() {
                break;
            }
            if self.is_plain(rule) && together(head, rule) && !apart(head, rule) {
                let its = self.letters(other);
                if self.meet(&mine.first, &its.first) == Meet::Yes {
                    out.push(other);
                }
            }
        }
        out
    }

    /// The rules that the exception at `at` should keep letters from and does not, or the exceptions that do not hold for
    /// the replacement at `at`.
    pub fn unheld(&mut self, at: usize) -> Vec<usize> {
        let Some(head) = self.rule(at) else { return Vec::new() };
        let changes =
            |r: &Rule| r.position.is_none() && !r.reverse && (is_replacement(r.kind) || (r.kind == RuleKind::Contextual && r.change.is_some()));
        let mut out = Vec::new();
        for (other, rule) in self.rules.rules.iter().enumerate() {
            let (exception, replacement) = match (keeps(head), keeps(rule)) {
                (true, false) if changes(rule) => (at, other),
                (false, true) if changes(head) => (other, at),
                _ => continue,
            };
            if !self.goes_on() {
                break;
            }
            if !together(head, rule) || apart(head, rule) {
                continue;
            }
            let (kept, taken) = (self.letters(exception), self.letters(replacement));
            let first = self.meet(&kept.first, &taken.first) == Meet::Yes;
            let rest = self.meet(&kept.first, &taken.rest) == Meet::Yes;
            let one = exception < replacement && replacement <= self.run_end(exception);
            if rest || (first && !one) {
                out.push(other);
            }
        }
        out
    }

    /// The next step towards code whose exceptions hold; `None` when there is nothing left to do. `by_hand` says which
    /// rules by hand may be written anew.
    pub fn settle(&mut self, by_hand: &dyn Fn(&Rule) -> bool) -> Option<Settled> {
        let rules = &self.rules.rules;
        if !rules.iter().any(|r| keeps(r) || marked(r).is_some()) {
            return None;
        }
        // The rules of each place that has a replacement one may write anew.
        let mut places: Vec<Vec<usize>> = Vec::new();
        for (at, rule) in rules.iter().enumerate() {
            let of = |place: &Vec<usize>| place.first().and_then(|i| rules.get(*i)).is_some_and(|head| together(head, rule));
            let room = places.len() < MAX_PLACES;
            match places.iter_mut().rev().find(|place| of(place)) {
                Some(place) => place.push(at),
                None if room => places.push(vec![at]),
                None => return None,
            }
        }
        places.iter().find_map(|place| self.settle_place(place, by_hand))
    }

    fn settle_place(&mut self, place: &[usize], by_hand: &dyn Fn(&Rule) -> bool) -> Option<Settled> {
        let free: Vec<usize> = place
            .iter()
            .copied()
            .filter(|at| {
                self.rule(*at).is_some_and(|r| !r.is_off() && (r.maker.is_some() || by_hand(r)) && (self.is_plain(r) || marked(r).is_some()))
            })
            .collect();
        if free.is_empty() {
            return None;
        }
        let kept: Vec<usize> = place.iter().copied().filter(|at| self.rule(*at).is_some_and(keeps)).collect();
        let mut runs: Vec<Run> = Vec::new();
        for first in &kept {
            if runs.last().is_none_or(|run| *first > run.last) {
                let last = self.run_end(*first);
                runs.push(Run { first: *first, last });
            }
        }
        // Each replacement keeps to the last lookup with an exception for it that stands before it.
        let mut goals: HashMap<usize, usize> = HashMap::new();
        for at in &free {
            let its = self.letters(*at);
            for (n, run) in runs.iter().enumerate().rev() {
                let mut holds = false;
                for exception in kept.iter().filter(|e| (run.first..=run.last).contains(*e) && *e < at) {
                    let mine = self.letters(*exception);
                    holds = holds || self.meet(&mine.first, &its.first) == Meet::Yes;
                }
                if holds {
                    goals.insert(*at, n);
                    break;
                }
            }
        }
        let mut all: BTreeSet<usize> = BTreeSet::new();
        for (n, run) in runs.iter().enumerate() {
            let joined = self.joined(*run, n, &free, &goals);
            // What was not looked at to the end decides nothing.
            if self.left == 0 {
                return None;
            }
            if let Some(step) = self.join(*run, &joined) {
                return Some(step);
            }
            all.extend(joined);
        }
        self.unmark(&free, &all)
    }

    /// The replacements that belong into the lookup `run`: those its exceptions are for, and those before them that have
    /// to do with the same letters.
    fn joined(&mut self, run: Run, n: usize, free: &[usize], goals: &HashMap<usize, usize>) -> BTreeSet<usize> {
        let mut left_out: BTreeSet<usize> = BTreeSet::new();
        loop {
            let mut out: BTreeSet<usize> = goals.iter().filter(|(at, goal)| **goal == n && !left_out.contains(*at)).map(|(at, _)| *at).collect();
            for at in free.iter().rev().copied().filter(|at| *at > run.first && !left_out.contains(at) && !goals.contains_key(at)) {
                let behind: Vec<usize> = out.range(at.saturating_add(1)..).copied().collect();
                if behind.into_iter().any(|other| self.bears_on(at, other) == Meet::Yes) {
                    out.insert(at);
                }
            }
            let stays = |at: &usize| *at <= run.last;
            let held_up = out.iter().copied().filter(|at| !stays(at)).collect::<Vec<_>>().into_iter().find(|at| self.held_up(*at, run, &out));
            match held_up {
                Some(at) if self.left > 0 => {
                    left_out.insert(at);
                }
                Some(_) => return BTreeSet::new(),
                None => return out,
            }
        }
    }

    /// Whether the replacement at `at` can't join the lookup `run` together with `joined` without changing what other
    /// rules do.
    fn held_up(&mut self, at: usize, run: Run, joined: &BTreeSet<usize>) -> bool {
        let Some(head) = self.rule(run.first) else { return true };
        let kind = |r: &Rule| marked(r).unwrap_or(r.kind);
        let mine = self.rule(at).map(kind);
        for (other, rule) in self.rules.rules.iter().enumerate().take(at).skip(run.first) {
            if apart(head, rule) || rule.kind == RuleKind::Exception && together(head, rule) {
                continue;
            }
            let stops = if joined.contains(&other) {
                // It gave letters to this one from the lookup before.
                mine.is_none_or(|mine| !one_lookup(kind(rule), mine)) && self.feeds(other, at) == Meet::Yes
            } else if other <= run.last {
                // A ligature is found at its first letter, before a rule for one of its other letters gets its turn.
                let (its, own) = (self.letters(other), self.letters(at));
                let taken = self.meet(&its.first, &own.rest).max(self.meet(&its.rest, &own.rest));
                taken == Meet::Yes || self.feeds(other, at) == Meet::Yes
            } else if matches!(rule.kind, RuleKind::Text | RuleKind::Lookup) {
                true
            } else {
                rule.position.is_none() && self.bears_on(other, at) != Meet::No
            };
            if stops {
                return true;
            }
        }
        false
    }

    /// Marks the replacements that stand right behind `run`, or brings the next one of the others there.
    fn join(&mut self, run: Run, joined: &BTreeSet<usize>) -> Option<Settled> {
        let head = self.rule(run.first)?;
        let mut last = run.last;
        let mut marks = Vec::new();
        for (at, rule) in self.rules.rules.iter().enumerate().skip(run.last.saturating_add(1)) {
            if apart(head, rule) {
                continue;
            }
            if joined.contains(&at) {
                if marked(rule).is_none() {
                    marks.extend(rule.pattern.input.iter().map(|i| (i.span.end..i.span.end, "'")));
                }
            } else if !together(head, rule) || chained(rule) != Some(false) {
                break;
            }
            last = at;
        }
        if !marks.is_empty() {
            return Some(Settled { code: replaced(self.code, &marks)?, moved: None });
        }
        let from = joined.range(last.saturating_add(1)..).next().copied()?;
        let rule = self.rule(from)?;
        let statement = self.code.get(rule.span.clone())?;
        let statement = if marked(rule).is_some() {
            statement.to_string()
        } else {
            let at = |byte: usize| byte.saturating_sub(rule.span.start);
            let marks: Vec<_> = rule.pattern.input.iter().map(|i| (at(i.span.end)..at(i.span.end), "'")).collect();
            replaced(statement, &marks)?
        };
        let code = edit::remove(self.code, self.rules, &BTreeSet::from([from])).ok()?;
        let left = read(self.entry, &Snippet { code: code.clone(), ..Snippet::default() }, "", MAX_RULES);
        // Between the marks around the rule above it, so that no other rule comes between the two.
        let maker = left.made.iter().find(|m| m.rules.contains(&last)).map(|m| m.maker.as_str()).or(rule.maker.as_deref());
        let body = Body { statement, name: rule.name.as_ref().map(|n| n.text.clone()) };
        let done = put_beside(&code, &left, Beside::Below(last), &body, maker).ok()?;
        Some(Settled { code: done.code, moved: Some((from, last.saturating_add(1))) })
    }

    /// Takes the marks off the app's replacements that no exception needs. One with a contextual rule behind it in its
    /// lookup keeps them, since that rule would lose the exceptions before it.
    fn unmark(&mut self, free: &[usize], needed: &BTreeSet<usize>) -> Option<Settled> {
        let mut cuts = Vec::new();
        let mut off: BTreeSet<usize> = BTreeSet::new();
        for at in free.iter().rev() {
            let Some(rule) = self.rule(*at).filter(|r| marked(r).is_some() && r.maker.is_some() && !needed.contains(at)) else { continue };
            let next = self.rules.rules.iter().enumerate().skip(at.saturating_add(1)).find(|(_, r)| !apart(rule, r));
            if next.is_none_or(|(n, r)| off.contains(&n) || !together(rule, r) || chained(r) != Some(false)) {
                off.insert(*at);
                cuts.extend(rule.pattern.input.iter().map(|i| (i.span.end..i.end, "")));
            }
        }
        cuts.sort_by_key(|(range, _)| range.start);
        (!cuts.is_empty()).then(|| replaced(self.code, &cuts)).flatten().map(|code| Settled { code, moved: None })
    }
}

/// `text` with each range, in their order, replaced by the text beside it.
fn replaced(text: &str, edits: &[(std::ops::Range<usize>, &str)]) -> Option<String> {
    let mut out = String::with_capacity(text.len().saturating_add(edits.len()));
    let mut copied = 0usize;
    for (range, with) in edits {
        out.push_str(text.get(copied..range.start)?);
        out.push_str(with);
        copied = range.end;
    }
    out.push_str(text.get(copied..)?);
    Some(out)
}
