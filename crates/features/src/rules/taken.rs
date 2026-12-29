//! Which glyphs of a rule an earlier rule of its feature already takes, and whether nothing is left of it
//! (`font.features.rules` with `columns`).
//!
//! **What is compared.** Rules that change one glyph, with at most one place on each side ([`Taken`] of any other rule
//! says [`Unsure::Shape`]). A glyph of such a rule is taken when one earlier rule fits wherever this one does with that
//! glyph: it takes the glyph and every glyph of the two other columns. Nothing is left of the rule when that holds for
//! every glyph of one column. What several rules take only together, each a corner of it, is not found.
//!
//! **What is certain.** In one lookup the first rule that fits a place wins, so an earlier exception takes letters too.
//! Of an earlier lookup only a rule counts that surely puts another glyph there, for the same language, condition and
//! build, with lookup flags that see the same neighbors, and only while no lookup in between can bring the glyph or its
//! neighbors back. When a rule that might take everything fails one of these, the answer is [`Unsure::Order`] and never
//! "nothing is left". Other features are not looked at: a user can turn them off.
//!
//! **The work.** Every glyph of a column has a bit for each rule that names it, so a rule costs its glyphs times the
//! words of a bit row, and no two glyphs are ever compared.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_model::{Features, Snippet};

use super::holds::{chained, together};
use super::sets::Sets;
use super::words::{END, INSIDE, LETTERS, START};
use super::{Build, EntryRules, Item, Pattern, Rule, RuleKind};
use crate::source_map::{EntryKind, EntryRef};

/// Most patterns of one feature that are compared.
const MAX_CASES: usize = 4_000;
/// Most words of bit rows one look reads.
const MAX_WORK: usize = 400_000_000;

const SKIP_MARKS: &str = "IgnoreMarks";
const MARKS: &str = "$[category == \"Mark\"]";

/// Why it can't be told whether something is left of a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsure {
    /// It changes several glyphs, looks further than one glyph, moves glyphs or is not understood.
    Shape,
    /// Not all of its glyphs could be read.
    Glyphs,
    /// An earlier rule may take all of them: it is for another language or condition, runs lookups, has other lookup
    /// flags, or another lookup can bring the glyphs back.
    Order,
    /// The feature has too many rules.
    Limit,
}

/// The glyphs of a rule that `rule` takes, by column. [`START`] and [`END`] stand for the start and end of a word.
#[derive(Clone, Debug)]
pub struct By<'r> {
    pub rule: &'r Rule,
    pub before: Vec<String>,
    pub input: Vec<String>,
    pub after: Vec<String>,
}

/// What earlier rules take of a rule.
#[derive(Clone, Debug, Default)]
pub struct Taken<'r> {
    /// Nothing is left of it. Only said when it is certain.
    pub never: bool,
    pub why: Option<Unsure>,
    /// What is certain, each glyph with the first rule that takes it.
    pub by: Vec<By<'r>>,
}

type Bits = Vec<u64>;

fn set(bits: &mut Bits, at: usize) {
    if let Some(word) = bits.get_mut(at / 64) {
        *word |= 1 << (at % 64);
    }
}

fn word(bits: &[u64], at: usize) -> u64 {
    bits.get(at).copied().unwrap_or(0)
}

/// The bits of word `at` that count from `from` on.
fn from_on(at: usize, from: usize) -> u64 {
    let start = at.saturating_mul(64);
    match from.checked_sub(start) {
        None | Some(0) => u64::MAX,
        Some(n) if n < 64 => u64::MAX << n,
        Some(_) => 0,
    }
}

/// One place of a rule: a glyph, anything at all, or the start or end of a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Any,
    Edge,
    Glyph(u32),
}

/// Which cases take what in one column.
#[derive(Default)]
struct Column {
    /// Whatever stands there.
    free: Bits,
    /// The start or end of a word.
    edge: Bits,
    of: HashMap<u32, Bits>,
}

/// The cases that take one place of a rule.
#[derive(Clone, Copy, Default)]
struct Row<'l> {
    free: &'l [u64],
    named: &'l [u64],
    edge: &'l [u64],
    /// The cases that find the start and end of a word where the rule does.
    edge_flags: Option<&'l Bits>,
    /// The first case that surely saw what stands there now.
    since: usize,
}

impl Row<'_> {
    /// Word `w` of the cases that surely take it, and of those that perhaps do.
    fn at(&self, w: usize) -> (u64, u64) {
        let (free, named, edge) = (word(self.free, w), word(self.named, w), word(self.edge, w));
        let same = self.edge_flags.map_or(u64::MAX, |flags| word(flags, w));
        (free | ((named | (edge & same)) & from_on(w, self.since)), free | named | edge)
    }
}

/// The names of glyphs as numbers.
#[derive(Default)]
struct Names {
    ids: HashMap<String, u32>,
    names: Vec<String>,
}

impl Names {
    fn id(&mut self, name: &str) -> u32 {
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        let id = u32::try_from(self.names.len()).unwrap_or(u32::MAX);
        self.names.push(name.to_string());
        self.ids.insert(name.to_string(), id);
        id
    }

    fn name(&self, id: u32) -> String {
        self.names.get(id as usize).cloned().unwrap_or_default()
    }
}

fn entry_of(features: &Features, entry: EntryRef) -> Option<&Snippet> {
    let group = match entry.kind {
        EntryKind::Prefix => &features.prefixes,
        EntryKind::Class => &features.classes,
        EntryKind::Feature => &features.features,
    };
    group.get(entry.index)
}

/// The glyphs of some items, and whether all could be read.
fn glyphs_of<'i>(sets: &mut Sets<'_>, names: &mut Names, rule: &Rule, code: &str, items: impl Iterator<Item = &'i Item>) -> (Vec<u32>, bool) {
    let mut out = Vec::new();
    let mut complete = true;
    for item in items {
        let set = sets.item(rule.entry, code, item);
        complete &= set.complete;
        out.extend(set.names.iter().map(|name| names.id(name)));
    }
    (out, complete)
}

/// What holds for the glyphs a rule can stand beside: what a word is made of, and the marks.
struct Kinds {
    letters: HashSet<u32>,
    inside: HashSet<u32>,
    marks: Option<HashSet<u32>>,
}

impl Kinds {
    /// Whether a word surely starts or ends at the glyph, marks passed over or not.
    fn ends_word(&self, glyph: u32) -> bool {
        !self.letters.is_empty()
            && !self.letters.contains(&glyph)
            && !self.inside.contains(&glyph)
            && self.marks.as_ref().is_some_and(|m| !m.contains(&glyph))
    }
}

/// Which builds, languages and conditions a rule is for, and in which lookup.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Group {
    entry: EntryRef,
    section: usize,
    lookup: Option<String>,
    script: Option<String>,
    languages: Vec<String>,
    condition: Option<String>,
    build: u8,
}

impl Group {
    fn of(rule: &Rule) -> Group {
        let place = &rule.place;
        let build = match place.build {
            Build::Every => 0,
            Build::Variable => 1,
            Build::Static => 2,
        };
        Group {
            entry: rule.entry,
            section: rule.section,
            lookup: place.lookup.clone(),
            script: place.script.clone(),
            languages: place.languages.clone(),
            condition: place.condition.clone(),
            build,
        }
    }

    /// Whether a rule for `self` can hold everywhere one for `other` does.
    fn reaches(&self, other: &Group) -> bool {
        (self.script.is_none() || self.script == other.script)
            && (self.languages.is_empty() || self.languages == other.languages)
            && (self.condition.is_none() || self.condition == other.condition)
            && (self.build == 0 || self.build == other.build)
    }
}

/// The lookup flags the rule is applied with.
fn flags_of(rule: &Rule) -> &str {
    if rule.edges.skips_marks { SKIP_MARKS } else { rule.place.flags.as_str() }
}

/// What the rule makes of its letters: plain or beside others.
fn makes(rule: &Rule) -> Option<RuleKind> {
    match rule.kind {
        RuleKind::Contextual => rule.change,
        RuleKind::Exception | RuleKind::Position | RuleKind::Lookup | RuleKind::Text => None,
        kind => Some(kind),
    }
}

fn runs_lookups(rule: &Rule) -> bool {
    rule.pattern.input.iter().any(|i| !i.lookups.is_empty())
}

/// Where a rule stands among those of its feature.
struct Stand<'r> {
    rule: &'r Rule,
    /// Its case, when it is a rule this can be said of.
    case: Option<usize>,
    /// Its case is missing because of glyphs that could not be read.
    unread: bool,
    /// The number of its lookup. Plain rules have one each.
    step: usize,
    /// The first case of the plain rules that may share its lookup.
    alike: usize,
    group: usize,
}

/// The rules of one feature.
struct Look<'r> {
    kinds: Kinds,
    words: usize,
    cases: Vec<&'r Rule>,
    columns: [Column; 3],
    /// Cases that can be compared, those that surely change what they take, those that look at no neighbor, and those that
    /// leave the letter as it is.
    judged: Bits,
    changes: Bits,
    bare: Bits,
    keeps: Bits,
    flags: HashMap<String, Bits>,
    groups: Vec<(Group, Bits)>,
    /// The first case of each step.
    starts: Vec<usize>,
    /// The steps that give a glyph, that can give or do anything, that bring other glyphs side by side, and that give
    /// something that is no letter; each list goes up.
    gives: HashMap<u32, Vec<usize>>,
    anything: Vec<usize>,
    closes_up: Vec<usize>,
    no_letter: Vec<usize>,
    /// It runs lookups that stand somewhere else.
    calls: bool,
}

/// What `rules` of the prefixes and features takes of those `wanted` names, by id. Rules that are off have no answer.
pub fn taken<'r>(
    features: &Features,
    read: &'r [(EntryRef, EntryRules)],
    sets: &mut Sets<'_>,
    wanted: &dyn Fn(&Rule) -> bool,
) -> HashMap<&'r str, Taken<'r>> {
    let mut out: HashMap<&'r str, Taken<'r>> = HashMap::new();
    let mut places: BTreeMap<(Option<EntryRef>, String), Vec<&'r Rule>> = BTreeMap::new();
    let mut called: HashSet<&str> = HashSet::new();
    // Code that was not read, outside of every feature: it can hold rules of any.
    let mut open = read.iter().any(|(_, rules)| rules.truncated);
    for (entry, rules) in read {
        let disabled = entry_of(features, *entry).is_none_or(|e| e.disabled);
        for rule in rules.rules.iter().filter(|r| !r.is_off()) {
            let letters = std::iter::once(&rule.pattern).chain(&rule.also).flat_map(|p| p.before.iter().chain(&p.input).chain(&p.after));
            called.extend(letters.flat_map(|i| &i.lookups).chain(&rule.runs).map(String::as_str));
            let name = match (&rule.place.feature, &rule.place.lookup) {
                (Some(tag), _) => tag.clone(),
                (None, Some(lookup)) => format!("lookup {lookup}"),
                (None, None) => {
                    open |= !disabled && rule.kind == RuleKind::Text;
                    continue;
                }
            };
            // The rules of an entry that is off are compared with each other.
            places.entry((disabled.then_some(*entry), name)).or_default().push(rule);
        }
    }
    let mut left = MAX_WORK;
    for ((_, name), rules) in places {
        let asked: Vec<usize> = rules.iter().enumerate().filter(|(_, r)| wanted(r)).map(|(at, _)| at).collect();
        if asked.is_empty() {
            continue;
        }
        let unsure = |why: Unsure| Taken { why: Some(why), ..Taken::default() };
        let cases: usize = rules.iter().map(|r| r.also.len().saturating_add(1)).fold(0, usize::saturating_add);
        if cases > MAX_CASES || name == "aalt" {
            let why = if name == "aalt" { Unsure::Shape } else { Unsure::Limit };
            out.extend(asked.iter().filter_map(|at| rules.get(*at)).map(|r| (r.id.as_str(), unsure(why))));
            continue;
        }
        let mut names = Names::default();
        let (look, stands) = Look::new(features, &rules, sets, &mut names, cases);
        for at in asked {
            let Some(stand) = stands.get(at) else { continue };
            let taken = match stand.case {
                None => unsure(if stand.unread { Unsure::Glyphs } else { Unsure::Shape }),
                Some(case) => look.judge(stand, case, &called, open, &names, &mut left).unwrap_or_else(|| unsure(Unsure::Limit)),
            };
            out.insert(stand.rule.id.as_str(), taken);
        }
    }
    out
}

/// The last of `steps` before `step`, as the first step that comes behind it.
fn behind(steps: Option<&Vec<usize>>, step: usize) -> usize {
    let Some(steps) = steps else { return 0 };
    let count = steps.partition_point(|s| *s < step);
    count.checked_sub(1).and_then(|i| steps.get(i)).map_or(0, |s| s.saturating_add(1))
}

fn note(steps: &mut Vec<usize>, step: usize) {
    if steps.last() != Some(&step) {
        steps.push(step);
    }
}

impl<'r> Look<'r> {
    fn new(features: &Features, rules: &[&'r Rule], sets: &mut Sets<'_>, names: &mut Names, room: usize) -> (Look<'r>, Vec<Stand<'r>>) {
        let words = room.div_ceil(64);
        let row = || vec![0u64; words];
        let column = || Column { free: row(), edge: row(), of: HashMap::new() };
        let of_class = |sets: &mut Sets<'_>, names: &mut Names, class: &str| -> (HashSet<u32>, bool) {
            let set = sets.named(class);
            (set.names.iter().map(|n| names.id(n)).collect(), set.complete)
        };
        let ((letters, all_letters), (inside, all_inside)) = (of_class(sets, names, LETTERS), of_class(sets, names, INSIDE));
        let known = all_letters && all_inside;
        let marks = sets.of_token(MARKS).map(|m| m.iter().map(|n| names.id(n)).collect());
        let kinds = Kinds { letters: if known { letters } else { HashSet::new() }, inside, marks };
        let mut look = Look {
            kinds,
            words,
            cases: Vec::new(),
            columns: [column(), column(), column()],
            judged: row(),
            changes: row(),
            bare: row(),
            keeps: row(),
            flags: HashMap::new(),
            groups: Vec::new(),
            starts: Vec::new(),
            gives: HashMap::new(),
            anything: Vec::new(),
            closes_up: Vec::new(),
            no_letter: Vec::new(),
            calls: false,
        };
        let mut stands: Vec<Stand<'r>> = Vec::with_capacity(rules.len());
        let mut groups: HashMap<Group, usize> = HashMap::new();
        // The letters that an exception or the like may have kept from the rules behind it in this lookup.
        let mut kept: HashSet<u32> = HashSet::new();
        let mut all_kept = false;
        let mut before: Option<&'r Rule> = None;
        for rule in rules.iter().copied() {
            let near = before.filter(|b| b.entry == rule.entry && together(b, rule));
            let same_step = near.is_some_and(|b| chained(b) == Some(false) && chained(rule) == Some(false));
            if !same_step {
                look.starts.push(look.cases.len());
                kept.clear();
                all_kept = false;
            }
            let step = look.starts.len().saturating_sub(1);
            let plain = |r: &Rule| chained(r).is_none() && !r.edges.any() && r.position.is_none();
            let alike = match stands.last() {
                Some(last) if near.is_some_and(plain) && plain(rule) => last.alike,
                _ => look.cases.len(),
            };
            before = Some(rule);
            let place = Group::of(rule);
            let group = *groups.entry(place.clone()).or_insert_with(|| {
                look.groups.push((place, row()));
                look.groups.len().saturating_sub(1)
            });
            let mut stand = Stand { rule, case: None, unread: false, step, alike, group };
            let code = entry_of(features, rule.entry).map_or("", |e| e.code.as_str());
            look.outcome(rule, code, step, sets, names);
            if rule.position.is_some() || rule.kind == RuleKind::Lookup {
                stands.push(stand);
                continue;
            }
            let leaves = matches!(makes(rule), None | Some(RuleKind::Alternates));
            let first = look.cases.len();
            for pattern in std::iter::once(&rule.pattern).chain(&rule.also) {
                let (letters, read) = glyphs_of(sets, names, rule, code, pattern.input.iter());
                let clean = !all_kept && letters.iter().all(|g| !kept.contains(g));
                let judged = look.case(rule, code, pattern, (&letters, read), group, sets, names);
                if let (Some(case), true) = (judged, clean && !leaves && rule.place.lookup.is_none()) {
                    set(&mut look.changes, case);
                }
                stand.unread |=
                    !read || (judged.is_none() && !rule.reverse && pattern.before.len() <= 1 && pattern.after.len() <= 1 && pattern.input.len() == 1);
                if rule.also.is_empty() && judged.is_some() {
                    stand.case = Some(first);
                }
                if leaves {
                    kept.extend(letters);
                    all_kept |= !read;
                }
            }
            stands.push(stand);
        }
        (look, stands)
    }

    /// Notes what `rule` leaves in the text for the lookups behind its own.
    fn outcome(&mut self, rule: &Rule, code: &str, step: usize, sets: &mut Sets<'_>, names: &mut Names) {
        self.calls |= rule.kind == RuleKind::Lookup;
        if rule.kind == RuleKind::Text || runs_lookups(rule) {
            note(&mut self.anything, step);
        }
        if rule.position.is_some() {
            return;
        }
        if matches!(makes(rule), Some(RuleKind::Delete | RuleKind::Ligature)) {
            note(&mut self.closes_up, step);
        }
        let (given, read) = glyphs_of(sets, names, rule, code, rule.results.iter());
        if !read {
            note(&mut self.anything, step);
        }
        if given.iter().any(|g| !self.kinds.letters.contains(g)) {
            note(&mut self.no_letter, step);
        }
        for glyph in given {
            note(self.gives.entry(glyph).or_default(), step);
        }
    }

    /// Adds what `rule` takes with `pattern`; its case when it can be compared.
    #[allow(clippy::too_many_arguments)]
    fn case(
        &mut self,
        rule: &'r Rule,
        code: &str,
        pattern: &Pattern,
        (letters, read): (&[u32], bool),
        group: usize,
        sets: &mut Sets<'_>,
        names: &mut Names,
    ) -> Option<usize> {
        // One that looks further takes only a part of what a rule with one place on each side does.
        if pattern.before.len() > 1 || pattern.after.len() > 1 {
            return None;
        }
        let at = self.cases.len();
        self.cases.push(rule);
        let words = self.words;
        let skips = flags_of(rule) == SKIP_MARKS;
        let mut judged = read && pattern.input.len() == 1 && !rule.reverse && rule.kind != RuleKind::Text && (!skips || self.kinds.marks.is_some());
        let marks = self.kinds.marks.as_ref().filter(|_| skips);
        let sides = [(0, &pattern.before, rule.edges.start), (2, &pattern.after, rule.edges.end)];
        let mut looks = false;
        for (n, items, edge) in sides {
            let Some(column) = self.columns.get_mut(n) else { continue };
            let (side, whole) = glyphs_of(sets, names, rule, code, items.iter());
            judged &= whole;
            looks |= edge || !items.is_empty();
            if edge {
                set(&mut column.edge, at);
            }
            // What can't be read may be anything, and so may what stands beside several letters that change.
            if (items.is_empty() && !edge) || !whole || pattern.input.len() > 1 {
                set(&mut column.free, at);
            }
            for glyph in side.into_iter().filter(|g| marks.is_none_or(|m| !m.contains(g))) {
                set(column.of.entry(glyph).or_insert_with(|| vec![0; words]), at);
            }
        }
        if let Some(column) = self.columns.get_mut(1) {
            if !read || rule.kind == RuleKind::Text {
                set(&mut column.free, at);
            }
            for glyph in letters.iter().filter(|g| marks.is_none_or(|m| !m.contains(*g))) {
                set(column.of.entry(*glyph).or_insert_with(|| vec![0; words]), at);
            }
        }
        if !looks {
            set(&mut self.bare, at);
        }
        if rule.kind == RuleKind::Exception || (makes(rule).is_none() && rule.kind == RuleKind::Contextual && !runs_lookups(rule)) {
            set(&mut self.keeps, at);
        }
        set(self.flags.entry(flags_of(rule).to_string()).or_insert_with(|| vec![0; words]), at);
        if let Some((_, row)) = self.groups.get_mut(group) {
            set(row, at);
        }
        if judged {
            set(&mut self.judged, at);
        }
        judged.then_some(at)
    }

    /// The first case behind the steps up to `step`.
    fn start(&self, step: usize) -> usize {
        self.starts.get(step).copied().unwrap_or(self.cases.len())
    }

    /// The places of the case in each column; none where the rule passes over all it names.
    fn spots(&self, case: usize) -> [Vec<Spot>; 3] {
        let has = |bits: &Bits| (word(bits, case / 64) >> (case % 64)) & 1 == 1;
        self.columns.each_ref().map(|column| {
            let mut out: Vec<Spot> = column.of.iter().filter(|(_, bits)| has(bits)).map(|(glyph, _)| Spot::Glyph(*glyph)).collect();
            out.sort_unstable_by_key(|spot| if let Spot::Glyph(id) = spot { *id } else { 0 });
            if has(&column.edge) {
                out.push(Spot::Edge);
            }
            if out.is_empty() && has(&column.free) {
                out.push(Spot::Any);
            }
            out
        })
    }

    /// What earlier rules take of `case`; `None` when `left`, the words there is time for, runs out.
    fn judge(&self, stand: &Stand<'r>, case: usize, called: &HashSet<&str>, open: bool, names: &Names, left: &mut usize) -> Option<Taken<'r>> {
        let (rule, step) = (stand.rule, stand.step);
        let words = self.words;
        let spots = self.spots(case);
        if spots.iter().any(Vec::is_empty) {
            return Some(Taken { why: Some(Unsure::Shape), ..Taken::default() });
        }
        let count: usize = spots.iter().map(Vec::len).sum();
        *left = left.checked_sub(count.saturating_mul(words).saturating_mul(4).saturating_add(self.groups.len().saturating_mul(words)))?;

        let empty: Bits = Vec::new();
        let flags = |name: &str| self.flags.get(name).unwrap_or(&empty);
        let own_flags = flags_of(rule);
        let (own, plain, skipping) = (flags(own_flags), flags(""), if own_flags.is_empty() { flags(SKIP_MARKS) } else { &empty });
        // A lookup that others run too can meet letters the earlier ones of the feature never saw.
        let alone = rule.place.lookup.is_none() && rule.own_lookup.as_deref().is_none_or(|l| !called.contains(l));
        let here = self.start(step);
        let any = if alone { self.start(behind(Some(&self.anything), step)) } else { here };
        let near = any.max(if alone { self.start(behind(Some(&self.closes_up), step)) } else { here });
        let edge_from = self.start(behind(Some(&self.no_letter), step));
        let group = self.groups.get(stand.group).map_or(&empty, |(_, bits)| bits);
        // Two plain rules for one letter in one lookup: which of them counts is the compiler's to say.
        let to = stand.alike.min(case);
        let mut sure: Bits = Vec::with_capacity(words);
        let mut maybe: Bits = vec![0; words];
        let own_group = self.groups.get(stand.group).map(|(g, _)| g);
        for (other, bits) in &self.groups {
            if own_group.is_some_and(|g| other.reaches(g)) {
                maybe.iter_mut().zip(bits).for_each(|(m, b)| *m |= b);
            }
        }
        for w in 0..words {
            let bare = word(&self.bare, w);
            let sees = word(own, w) | (bare & word(plain, w)) | word(skipping, w);
            let earlier = word(&self.changes, w) & ((bare & from_on(w, any)) | from_on(w, near));
            sure.push(!from_on(w, to) & word(&self.judged, w) & word(group, w) & sees & (from_on(w, here) | earlier));
            if let Some(m) = maybe.get_mut(w) {
                *m &= !from_on(w, case) & (from_on(w, here) | !word(&self.keeps, w));
            }
        }

        // Which cases take a spot of a column.
        let row = |n: usize, spot: Spot| -> Option<Row<'_>> {
            let column = self.columns.get(n)?;
            let (free, edge) = (column.free.as_slice(), column.edge.as_slice());
            Some(match spot {
                Spot::Any => Row { free, ..Row::default() },
                Spot::Edge => Row { free, edge, edge_flags: Some(own), since: edge_from, ..Row::default() },
                Spot::Glyph(glyph) => Row {
                    free,
                    named: column.of.get(&glyph).map_or(&[], Vec::as_slice),
                    edge: if self.kinds.ends_word(glyph) { edge } else { &[] },
                    edge_flags: None,
                    since: self.start(behind(self.gives.get(&glyph), step)),
                },
            })
        };
        let rows: Vec<Vec<Row<'_>>> = spots.iter().enumerate().map(|(n, spots)| spots.iter().filter_map(|spot| row(n, *spot)).collect()).collect();
        // The cases that take every spot of a column.
        let whole: Vec<(Bits, Bits)> = rows
            .iter()
            .map(|rows| (0..words).map(|w| rows.iter().map(|row| row.at(w)).fold((u64::MAX, u64::MAX), |(a, b), (c, d)| (a & c, b & d))).unzip())
            .collect();
        let others = |n: usize, w: usize| {
            let rest = whole.iter().enumerate().filter(|(m, _)| *m != n);
            rest.fold((word(&sure, w), word(&maybe, w)), |(a, b), (_, (c, d))| (a & word(c, w), b & word(d, w)))
        };
        let mut never = false;
        let mut perhaps = self.calls || open;
        let mut by: Vec<By<'r>> = Vec::new();
        for (n, (spots, rows)) in spots.iter().zip(&rows).enumerate() {
            let rest: Vec<(u64, u64)> = (0..words).map(|w| others(n, w)).collect();
            let (mut all, mut all_perhaps) = (true, true);
            for (spot, row) in spots.iter().zip(rows) {
                let mut first: Option<usize> = None;
                let mut some = false;
                for (w, (sure, maybe)) in rest.iter().enumerate() {
                    let (a, b) = row.at(w);
                    some |= b & maybe != 0;
                    let found = a & sure;
                    if first.is_none() && found != 0 {
                        first = Some(w.saturating_mul(64).saturating_add(found.trailing_zeros() as usize));
                    }
                }
                all &= first.is_some();
                all_perhaps &= some;
                let Some(taker) = first.and_then(|at| self.cases.get(at)) else { continue };
                let name = match spot {
                    Spot::Any => continue,
                    Spot::Edge => if n == 0 { START } else { END }.to_string(),
                    Spot::Glyph(glyph) => names.name(*glyph),
                };
                let known = by.iter().position(|b| std::ptr::eq(b.rule, *taker));
                let at = known.unwrap_or_else(|| {
                    by.push(By { rule: taker, before: Vec::new(), input: Vec::new(), after: Vec::new() });
                    by.len().saturating_sub(1)
                });
                if let Some(one) = by.get_mut(at) {
                    match n {
                        0 => one.before.push(name),
                        1 => one.input.push(name),
                        _ => one.after.push(name),
                    }
                }
            }
            never |= all;
            perhaps |= all_perhaps;
        }
        Some(Taken { never, why: (!never && perhaps).then_some(Unsure::Order), by })
    }
}
