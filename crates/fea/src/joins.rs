//! Which rules share a lookup, and which kerned classes share a subtable, as fea-rs 1.0.0 puts them
//! together: what `left_out.rs` needs to know so that the rules it leaves act as they did.
//!
//! - A rule goes on with the lookup before it when that is of its type and has its flags. A single
//!   substitution also goes on with a one-to-many or a ligature lookup, and such a rule turns the lookup
//!   of the single substitutions before it into one of its own type (`compile_ctx.rs`).
//! - A lookup ends at a `script` or `language` statement, at `# Automatic Code`, and where a lookup block
//!   begins and ends.
//! - A pair with a class in it goes into the last subtable for classes when each of its two classes is
//!   there already or shares no glyph with those there, else into a new one. The pairs of glyphs come before
//!   these subtables, up to the next `subtable;` (write-fonts' `PairPosBuilder`).
//! - Of the subtables for classes the first that has a first glyph settles it for every second glyph.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// The type of a rule, or of a lookup, which is never a [`RuleKind::Delete`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleKind {
    Single,
    /// `sub a by NULL;`, which only one-to-many lookups hold.
    Delete,
    Multiple,
    Ligature,
    Alternate,
    Context,
    Reverse,
    PosSingle,
    PosPair,
    Cursive,
    MarkToBase,
    MarkToLigature,
    MarkToMark,
    PosContext,
}

impl RuleKind {
    /// The type of the lookup a rule of this type begins.
    fn begins(self) -> Self {
        if self == Self::Delete { Self::Multiple } else { self }
    }

    /// The type a lookup of this type has with a rule of type `next` added; `None` when the rule begins
    /// another. With `apart` substitutions of different types never share one.
    fn joined(self, next: Self, apart: bool) -> Option<Self> {
        match (self, next) {
            _ if self == next.begins() => Some(self),
            (Self::Single, Self::Multiple | Self::Ligature) if !apart => Some(next),
            (Self::Multiple | Self::Ligature, Self::Single) if !apart => Some(self),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
struct Lookup {
    kind: RuleKind,
    flags: usize,
    group: usize,
}

/// The lookups of the full font, numbered as their rules are read.
#[derive(Default)]
pub(crate) struct Grouping {
    current: Option<Lookup>,
    groups: usize,
}

impl Grouping {
    /// The number of the lookup the next rule is in, and whether it begins it.
    pub(crate) fn rule(&mut self, kind: RuleKind, flags: usize, apart: bool) -> (usize, bool) {
        if let Some(lookup) = self.current.as_mut().filter(|l| l.flags == flags)
            && let Some(kind) = lookup.kind.joined(kind, apart)
        {
            lookup.kind = kind;
            return (lookup.group, false);
        }
        self.groups = self.groups.saturating_add(1);
        self.current = Some(Lookup { kind: kind.begins(), flags, group: self.groups });
        (self.groups, true)
    }

    pub(crate) fn end(&mut self) {
        self.current = None;
    }
}

/// Something of the code that makes or parts lookups, at a place in a file.
pub(crate) struct Step {
    pub(crate) file: usize,
    pub(crate) at: usize,
    pub(crate) what: What,
}

pub(crate) enum What {
    /// A feature, or a lookup block outside one, by its number.
    Root(usize),
    /// A lookup block in a feature begins or ends.
    Open(usize),
    Close(usize),
    /// A statement that ends the lookup before it and stays.
    Ends,
    Rule {
        kind: RuleKind,
        kept: bool,
        /// Its lookup in the full font.
        group: usize,
        /// The number of its lookup flags in the smaller font.
        flags: usize,
        /// Whether substitutions of different types stay apart here.
        apart: bool,
        /// In a lookup block, where no other block can stand.
        inside: bool,
    },
}

/// What to write so that the rules left are in lookups as they were.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Insert {
    /// The end of a lookup, in a feature.
    End,
    /// The same in a lookup block: a rule of another type that does nothing.
    Ignore { positioning: bool },
    /// The begin of a one-to-many lookup.
    OneToMany,
}

/// What to write, and at which place of which file. `gone` tells the blocks that go.
pub(crate) fn inserts(steps: &mut [Step], gone: impl Fn(usize) -> bool) -> Vec<((usize, usize), Insert)> {
    // What is left of a block that goes, an `ignore` rule, goes with it.
    let (mut root, mut nested) = (false, false);
    for step in steps.iter_mut() {
        match &mut step.what {
            What::Root(block) => (root, nested) = (gone(*block), false),
            What::Open(block) => nested = gone(*block),
            What::Close(_) => nested = false,
            What::Rule { kept, .. } => *kept &= !(root || nested),
            What::Ends => {}
        }
    }
    let one_to_many = split_up(steps);

    let mut out = Vec::new();
    let mut current: Option<Lookup> = None;
    // Where the full font leaves the current lookup.
    let mut left: Option<(usize, usize)> = None;
    for step in steps.iter() {
        let here = (step.file, step.at);
        match step.what {
            What::Open(block) if gone(block) => {
                if current.is_some() {
                    left.get_or_insert(here);
                }
            }
            What::Close(block) if gone(block) => {}
            What::Root(_) | What::Open(_) | What::Close(_) | What::Ends => (current, left) = (None, None),
            What::Rule { kept: false, group, .. } => {
                if current.is_some_and(|l| l.group != group) {
                    left.get_or_insert(here);
                }
            }
            What::Rule { kind, group, flags, apart, inside, .. } => {
                let goes_on = current.filter(|l| l.group == group).and_then(|l| l.kind.joined(kind, apart));
                let kind = goes_on.unwrap_or_else(|| {
                    let opened = one_to_many.contains(&group);
                    let first = if opened { RuleKind::Delete } else { kind };
                    if let Some(before) = current
                        && before.flags == flags
                        && before.kind.joined(first, apart).is_some()
                    {
                        let end = if inside { Insert::Ignore { positioning: before.kind == RuleKind::Context } } else { Insert::End };
                        out.push((left.unwrap_or(here), end));
                    }
                    if opened {
                        out.push((here, Insert::OneToMany));
                    }
                    first.begins()
                });
                current = Some(Lookup { kind, flags, group });
                left = None;
            }
        }
    }
    out
}

/// The lookups whose rules left would no longer be in one: a single substitution and a deletion are in
/// one lookup only behind a one-to-many substitution.
fn split_up(steps: &[Step]) -> HashSet<usize> {
    let mut kinds: HashMap<usize, RuleKind> = HashMap::new();
    let mut out = HashSet::new();
    for step in steps {
        let What::Rule { kind, kept: true, group, apart, .. } = step.what else { continue };
        let known = kinds.entry(group).or_insert(kind.begins());
        match known.joined(kind, apart) {
            Some(joined) => *known = joined,
            None => {
                out.insert(group);
            }
        }
    }
    out
}

// ── Pairs ──

/// The glyphs of a class by number, each with whether the font is made without it.
pub(crate) type Keys = Vec<(u32, bool)>;

/// The glyphs of `keys` in order, each once: those the font has, with `all` the others too.
pub(crate) fn sorted(keys: &[(u32, bool)], all: bool) -> Vec<u32> {
    let mut out: Vec<u32> = keys.iter().filter(|(_, gone)| all || !gone).map(|(key, _)| *key).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The classes on one side of a subtable: the number of each glyph's, and the size of each.
#[derive(Clone, Default)]
struct Classes {
    of: HashMap<u32, usize>,
    sizes: Vec<usize>,
}

impl Classes {
    /// Whether `class` is one of them or shares no glyph with them.
    fn takes(&self, class: &[u32]) -> bool {
        match class.first().and_then(|glyph| self.of.get(glyph)) {
            Some(known) => self.sizes.get(*known) == Some(&class.len()) && class.iter().all(|glyph| self.of.get(glyph) == Some(known)),
            None => !class.iter().any(|glyph| self.of.contains_key(glyph)),
        }
    }

    /// Adds a class that [`Self::takes`] allows.
    fn add(&mut self, class: &[u32]) {
        if class.first().is_some_and(|glyph| !self.of.contains_key(glyph)) {
            let number = self.sizes.len();
            self.sizes.push(class.len());
            self.of.extend(class.iter().map(|glyph| (*glyph, number)));
        }
    }

    fn merge(&mut self, other: Classes) {
        let known = self.sizes.len();
        self.sizes.extend(other.sizes);
        for (glyph, number) in other.of {
            self.of.entry(glyph).or_insert(number.saturating_add(known));
        }
    }
}

/// A subtable for classes.
#[derive(Clone, Default)]
struct Subtable {
    first: Classes,
    second: Classes,
}

impl Subtable {
    fn takes(&self, first: &[u32], second: &[u32]) -> bool {
        self.first.takes(first) && self.second.takes(second)
    }

    fn add(&mut self, first: &[u32], second: &[u32]) {
        self.first.add(first);
        self.second.add(second);
    }

    fn merge(&mut self, other: Subtable) {
        self.first.merge(other.first);
        self.second.merge(other.second);
    }
}

/// A rule as the first of its subtable: its place, and the first glyphs it is left with.
pub(crate) struct Start {
    pub(crate) file: usize,
    pub(crate) at: usize,
    pub(crate) first: Vec<Rc<str>>,
}

/// What a pair rule still does.
#[derive(Default)]
pub(crate) struct Reached {
    /// The members of its first class that it kerns; `None` for as before.
    pub(crate) rows: Option<Vec<usize>>,
    /// The first rule left of its subtable, which the smaller font would begin in the subtable before
    /// and go on with in another: a pair of its first class and this rule's second one, of no value,
    /// has to stand before it.
    pub(crate) split: Option<Start>,
}

/// The subtables of a pair lookup, in the full font and in the smaller one.
#[derive(Default)]
pub(crate) struct Pairs {
    /// The last subtable for classes in the full font.
    full: Subtable,
    /// The first glyphs of the subtables for classes before the last `subtable;`, and of those since then
    /// but the last.
    sealed: HashSet<u32>,
    covered: HashSet<u32>,
    /// A rule so far has lost a glyph; until then both fonts have the same subtables.
    lost: bool,
    /// The last subtable of the smaller font: what is there of earlier ones of the full font, and of
    /// the last one.
    before: Subtable,
    own: Subtable,
    /// The first rule in `own`.
    start: Option<Start>,
    /// A class could not be read, so nothing is known from here on.
    pub(crate) unread: bool,
}

impl Pairs {
    /// `subtable;`
    pub(crate) fn subtable(&mut self) {
        self.sealed.extend(self.covered.drain());
        self.sealed.extend(self.full.first.of.keys().copied());
        (self.full, self.before, self.own, self.start) = (Subtable::default(), Subtable::default(), Subtable::default(), None);
    }

    /// A rule for `first` and `second`; `classes` when it is one for classes, not for pairs of glyphs.
    /// `start` gives its place with the members of `first` it is left with.
    pub(crate) fn rule(&mut self, first: &[(u32, bool)], second: &[(u32, bool)], classes: bool, start: impl FnOnce(&[usize]) -> Start) -> Reached {
        if !self.lost && first.iter().chain(second).any(|(_, gone)| *gone) {
            self.lost = true;
            self.own = self.full.clone();
        }
        if classes {
            let (first, second) = (sorted(first, true), sorted(second, true));
            if !self.full.takes(&first, &second) {
                self.covered.extend(self.full.first.of.keys().copied());
                self.full = Subtable::default();
                self.before.merge(std::mem::take(&mut self.own));
                self.start = None;
            }
            self.full.add(&first, &second);
        }
        if !self.lost {
            return Reached::default();
        }
        let hidden = |glyph: &u32| self.sealed.contains(glyph) || classes && self.covered.contains(glyph);
        let rows: Vec<usize> = first.iter().enumerate().filter(|(_, (glyph, gone))| !gone && !hidden(glyph)).map(|(row, _)| row).collect();
        let mut split = None;
        let second = sorted(second, false);
        if classes && !rows.is_empty() && !second.is_empty() {
            let left: Vec<(u32, bool)> = rows.iter().filter_map(|row| first.get(*row)).copied().collect();
            let left = sorted(&left, false);
            if !self.before.takes(&left, &second) {
                split = self.start.take();
                self.before = Subtable::default();
            }
            self.start.get_or_insert_with(|| start(&rows));
            self.own.add(&left, &second);
        }
        Reached { rows: Some(rows), split }
    }
}
