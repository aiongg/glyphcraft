//! Which rules share a lookup, and which kerned classes share a subtable, as fea-rs 1.0.0 puts them
//! together: what `left_out.rs` needs to know so that the rules it leaves act as they did.
//!
//! - A rule goes on with the lookup before it when that is of its type and has its flags. A single
//!   substitution also goes on with a one-to-many or a ligature lookup, and such a rule turns the lookup
//!   of the single substitutions before it into one of its own type (`compile_ctx.rs`).
//! - A lookup ends at a `script` or `language` statement, at `# Automatic Code`, and where a lookup block
//!   begins and ends.
//! - The name of a lookup block stands for the last lookup in it.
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
    /// Of a lookup only: the last one of an included file that is not read.
    Unread,
}

impl RuleKind {
    /// Whether a rule of this type positions glyphs.
    pub(crate) fn positions(self) -> bool {
        use RuleKind::*;
        matches!(self, PosSingle | PosPair | Cursive | MarkToBase | MarkToLigature | MarkToMark | PosContext)
    }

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

    /// Whether the lookup before may go on.
    pub(crate) fn is_open(&self) -> bool {
        self.current.is_some()
    }

    pub(crate) fn end(&mut self) {
        self.current = None;
    }

    /// The number for the lookups of a file that is not read, or for the call of a lookup.
    pub(crate) fn other(&mut self) -> usize {
        self.groups = self.groups.saturating_add(1);
        self.groups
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
    /// A lookup block in a feature begins.
    Open(usize),
    /// Any lookup block ends.
    Close(usize),
    /// A statement that ends the lookup before it and stays.
    Ends,
    /// An include statement whose file is not read: the lookup before it may go on there, and the last one there
    /// behind it.
    Included { group: usize, inside: bool },
    /// `lookup NAME;` in a lookup block where no lookup is open. The name of the block stands for none
    /// when no rule is behind it.
    Calls { group: usize, kept: bool },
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
    /// A lookup that does nothing, in a lookup block: an `ignore` rule for positions or for substitutions.
    /// With `parted` one of the other kind stands before it, so that it does not join a lookup in context.
    Ignore { positioning: bool, parted: bool },
    /// The begin of a one-to-many lookup.
    OneToMany,
}

/// A place: a file's number and the offset in it.
pub(crate) type Place = (usize, usize);

/// What the name of a lookup block stands for.
#[derive(Default)]
struct Named {
    /// In the full font: the lookup, or the call instead of one, and what takes its place when it goes.
    last: Option<(usize, Place, Insert)>,
    /// The number of the same in the smaller font.
    kept: Option<usize>,
}

impl Named {
    /// The next one, at `here`, behind `before` in the smaller font.
    fn goes_on(&mut self, group: usize, kept: bool, positioning: bool, here: Place, before: Option<Lookup>) {
        if self.last.is_none_or(|(last, ..)| last != group) {
            let context = if positioning { RuleKind::PosContext } else { RuleKind::Context };
            let parted = before.is_some_and(|l| l.kind == context || l.kind == RuleKind::Unread);
            self.last = Some((group, here, Insert::Ignore { positioning, parted }));
        }
        if kept {
            self.kept = Some(group);
        }
    }
}

/// What to write, and at which place. `gone` tells the blocks that go.
pub(crate) fn inserts(steps: &mut [Step], gone: impl Fn(usize) -> bool) -> Vec<(Place, Insert)> {
    // What is left of a block that goes, an `ignore` rule, goes with it.
    let (mut root, mut nested) = (false, false);
    for step in steps.iter_mut() {
        match &mut step.what {
            What::Root(block) => (root, nested) = (gone(*block), false),
            What::Open(block) => nested = gone(*block),
            What::Close(_) => nested = false,
            What::Rule { kept, .. } | What::Calls { kept, .. } => *kept &= !(root || nested),
            What::Ends | What::Included { .. } => {}
        }
    }
    let one_to_many = split_up(steps);

    let mut out = Vec::new();
    let mut root = false;
    let mut named = Named::default();
    let mut current: Option<Lookup> = None;
    // Where the full font leaves the current lookup, and the number of the lookup there.
    let mut left: Option<(Place, usize)> = None;
    for step in steps.iter() {
        let here = (step.file, step.at);
        match step.what {
            What::Root(block) => {
                root = gone(block);
                (current, left, named) = (None, None, Named::default());
            }
            What::Open(block) if gone(block) => {
                if current.is_some() {
                    left.get_or_insert((here, 0));
                }
            }
            What::Open(_) => (current, left, named) = (None, None, Named::default()),
            What::Close(block) if gone(block) => {}
            What::Close(_) => {
                if let Some((last, at, insert)) = named.last
                    && !root
                    && named.kept != Some(last)
                {
                    out.push((at, insert));
                }
                (current, left, named) = (None, None, Named::default());
            }
            What::Ends => (current, left) = (None, None),
            What::Included { group, inside } => {
                if let Some((at, _)) = left {
                    out.push((at, if inside { Insert::Ignore { positioning: true, parted: true } } else { Insert::End }));
                }
                named.goes_on(group, true, false, here, current);
                current = Some(Lookup { kind: RuleKind::Unread, flags: 0, group });
                left = None;
            }
            What::Calls { group, kept } => named.goes_on(group, kept, false, here, current),
            What::Rule { kind, kept, group, flags, apart, inside } => {
                named.goes_on(group, kept, kind.positions(), here, current);
                if !kept {
                    if current.is_some_and(|l| l.group != group) {
                        left.get_or_insert((here, group));
                    }
                    continue;
                }
                let goes_on = current.filter(|l| l.group == group).and_then(|l| l.kind.joined(kind, apart));
                let kind = goes_on.unwrap_or_else(|| {
                    let opened = one_to_many.contains(&group);
                    let first = if opened { RuleKind::Delete } else { kind };
                    if let Some(before) = current {
                        let unread = before.kind == RuleKind::Unread;
                        // Behind an unread file the lookup is another one when a lookup between them went.
                        let joins = match left {
                            Some((_, between)) if unread => between != group,
                            _ => before.flags == flags && before.kind.joined(first, apart).is_some(),
                        };
                        let positioning = if unread { kind != RuleKind::PosContext } else { before.kind == RuleKind::Context };
                        let end = if inside { Insert::Ignore { positioning, parted: unread } } else { Insert::End };
                        if joins {
                            out.push((left.map_or(here, |(at, _)| at), end));
                        }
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
