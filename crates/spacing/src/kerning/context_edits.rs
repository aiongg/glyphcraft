//! The contextual kerning after a kerning group was deleted or joined with another.
//!
//! The glyphs' groups and the ordinary pairs have changed already. The contexts of the group become those of its
//! glyphs, or of the other group. That alone can change which of several contexts goes first, so what is asked to
//! stay is then compared, glyph by glyph, beside all letters that can make a difference, and a value that changed
//! gets a context of its own ([`settle`]).

use std::collections::{BTreeSet, HashMap, HashSet};

use glyphcraft_model::{Font, KernContext, KernPattern};

use super::contexts::{MAX_CONTEXTS, direction_of};
use super::groups::members;
use super::lookup::{KernIndex, Table};
use super::sides::{GroupSide, Side, facing, position_in};
use super::{Direction, Position};

/// Most contexts one change looks at, counted again for each glyph, master and set of letters.
const MAX_STEPS: usize = 20_000_000;

/// Why a change is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TooManyContexts {
    #[error("the glyphs of the group would need more kerning contexts of their own than the {MAX_CONTEXTS} a font may have")]
    Contexts,
    #[error("the change compares more than {MAX_STEPS} kerning contexts")]
    Compared,
}

/// What became of the contexts of a deleted group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeletedContexts {
    /// How many named the group.
    pub named: usize,
    /// How many contexts of its glyphs are new.
    pub written: usize,
}

/// How two groups are joined.
pub struct JoinContexts<'a> {
    pub into: &'a str,
    pub from: &'a str,
    /// Whether the value of the group that goes counts beside this partner where the two differ.
    pub takes_from: &'a dyn Fn(&Side) -> bool,
    /// The glyphs whose group's value does not count keep it.
    pub keep_others: bool,
}

/// A value of a context that the two groups did not share.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextDifference {
    /// The context as stored for the group that stays.
    pub context: String,
    pub master: String,
    pub into: Option<f64>,
    pub from: Option<f64>,
    /// The one that counts for the group; `None` where it has no such context.
    pub value: Option<f64>,
}

/// What became of the contexts of two joined groups.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JoinedContexts {
    pub differences: Vec<ContextDifference>,
    /// The other sides of the pairs in the contexts of the two groups.
    pub partners: Vec<Side>,
    /// How many contexts of single glyphs are new.
    pub written: usize,
}

/// A context without its values, however the font spells its groups.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    direction: Direction,
    before: Vec<String>,
    after: Vec<String>,
    first: Side,
    second: Side,
}

impl Key {
    fn of(p: &KernPattern<'_>) -> Self {
        let names = |list: &[&str]| list.iter().map(|n| (*n).to_string()).collect();
        Self {
            direction: direction_of(p),
            before: names(&p.before),
            after: names(&p.after),
            first: Side::from_stored(p.first),
            second: Side::from_stored(p.second),
        }
    }

    /// The side at `position`.
    fn at(&self, position: Position) -> &Side {
        if position == Position::First { &self.first } else { &self.second }
    }

    fn partner(&self, position: Position) -> &Side {
        if position == Position::First { &self.second } else { &self.first }
    }

    fn with(&self, position: Position, side: Side) -> Self {
        let mut out = self.clone();
        *(if position == Position::First { &mut out.first } else { &mut out.second }) = side;
        out
    }

    /// As the app stores it; `None` with a name that cannot stand in a context.
    fn text(&self) -> Option<String> {
        let (first, second) = (self.first.stored(self.direction, Position::First), self.second.stored(self.direction, Position::Second));
        fn names(list: &[String]) -> Vec<&str> {
            list.iter().map(String::as_str).collect()
        }
        let pattern = KernPattern {
            right_to_left: self.direction == Direction::Rtl,
            before: names(&self.before),
            first: &first,
            second: &second,
            after: names(&self.after),
        };
        let text = pattern.to_string();
        (KernPattern::parse(&text).as_ref() == Some(&pattern)).then_some(text)
    }
}

/// Letters beside a pair, in reading order on both sides.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Letters {
    direction: Direction,
    before: Vec<String>,
    after: Vec<String>,
}

impl Letters {
    fn len(&self) -> usize {
        self.before.len().saturating_add(self.after.len())
    }

    /// Whether the letters of `key` stand here.
    fn hold(&self, key: &Key) -> bool {
        self.direction == key.direction && self.before.ends_with(&key.before) && self.after.starts_with(&key.after)
    }
}

/// The contexts of a font, found by their pair.
struct List {
    contexts: Vec<KernContext>,
    /// By place in `contexts`; `None` for one in another form.
    keys: Vec<Option<Key>>,
    by_pair: HashMap<(Side, Side), Vec<usize>>,
    read: usize,
    written: usize,
}

impl List {
    fn new(contexts: impl Iterator<Item = KernContext>) -> Self {
        let mut out = Self { contexts: Vec::new(), keys: Vec::new(), by_pair: HashMap::new(), read: 0, written: 0 };
        for c in contexts {
            let key = KernPattern::parse(&c.context).map(|p| Key::of(&p));
            out.push(c, key);
        }
        out
    }

    fn push(&mut self, c: KernContext, key: Option<Key>) {
        if let Some(key) = &key {
            self.by_pair.entry((key.first.clone(), key.second.clone())).or_default().push(self.contexts.len());
            self.read = self.read.saturating_add(1);
        }
        self.contexts.push(c);
        self.keys.push(key);
    }

    /// The places of the contexts `key`, which a font can have more than once.
    fn places(&self, key: &Key) -> Vec<usize> {
        let of_pair = self.by_pair.get(&(key.first.clone(), key.second.clone())).into_iter().flatten().copied();
        of_pair.filter(|i| self.keys.get(*i).and_then(Option::as_ref) == Some(key)).collect()
    }

    fn value(&self, key: &Key, master: &str) -> Option<f64> {
        self.places(key).into_iter().find_map(|i| self.contexts.get(i)?.value(master))
    }

    /// Gives the context `key` a value, or none. The value of a name that cannot stand in a context is left out.
    fn set(&mut self, key: &Key, master: &str, value: Option<f64>) -> Result<(), TooManyContexts> {
        if value.is_some() && self.value(key, master) == value {
            return Ok(());
        }
        let places = self.places(key);
        for &i in &places {
            if let Some(c) = self.contexts.get_mut(i) {
                c.values.retain(|(m, _)| m != master);
            }
        }
        let Some(value) = value else { return Ok(()) };
        let value = (master.to_string(), value);
        if let Some(c) = places.first().and_then(|i| self.contexts.get_mut(*i)) {
            c.values.push(value);
        } else if let Some(context) = key.text() {
            if self.read >= MAX_CONTEXTS {
                return Err(TooManyContexts::Contexts);
            }
            self.push(KernContext { context, values: vec![value] }, Some(key.clone()));
            self.written = self.written.saturating_add(1);
        }
        Ok(())
    }

    /// The value of the context that applies in `master` between two glyphs with `letters` beside them. `sides` are the
    /// sides of each glyph's pairs: the glyph, then its group.
    fn shown(&self, sides: [&[Side]; 2], letters: &Letters, master: &str, steps: &mut usize) -> Option<f64> {
        let mut best: Option<(usize, f64)> = None;
        let [firsts, seconds] = sides;
        for first in firsts {
            for second in seconds {
                for &i in self.by_pair.get(&(first.clone(), second.clone())).into_iter().flatten() {
                    *steps = steps.saturating_add(1);
                    let (Some(Some(key)), Some(c)) = (self.keys.get(i), self.contexts.get(i)) else { continue };
                    let count = key.before.len().saturating_add(key.after.len());
                    if best.is_none_or(|(most, _)| count > most)
                        && letters.hold(key)
                        && let Some(value) = c.value(master)
                    {
                        best = Some((count, value));
                    }
                }
            }
        }
        best.map(|(_, value)| value)
    }

    /// The contexts, without those that have lost their last value.
    fn finish(self, font: &mut Font) {
        let kept = self.contexts.into_iter().zip(self.keys).filter(|(c, key)| key.is_none() || !c.values.is_empty());
        std::sync::Arc::make_mut(&mut font.kerning).context = kept.map(|(c, _)| c).collect();
    }
}

/// The directions of the text that contexts are for.
const DIRECTIONS: [Direction; 2] = [Direction::Ltr, Direction::Rtl];

/// Takes the group `group` on `side`, whose glyphs have left it, out of the contexts of `font`. With `keep` each glyph it
/// had in `before` gets contexts of its own, so that every two glyphs keep their kerning.
pub fn deleted(font: &mut Font, before: &Font, side: GroupSide, group: &str, keep: bool) -> Result<DeletedContexts, TooManyContexts> {
    let mut out = DeletedContexts::default();
    for direction in DIRECTIONS {
        let DeletedContexts { named, written } = deleted_in(font, before, direction, side, group, keep)?;
        out = DeletedContexts { named: out.named.saturating_add(named), written: out.written.saturating_add(written) };
    }
    Ok(out)
}

fn deleted_in(
    font: &mut Font,
    before: &Font,
    direction: Direction,
    side: GroupSide,
    group: &str,
    keep: bool,
) -> Result<DeletedContexts, TooManyContexts> {
    let Some(position) = position_in(direction, side) else { return Ok(DeletedContexts::default()) };
    let gone = Side::Group(group.to_string());
    let names = |c: &KernContext| {
        let key = KernPattern::parse(&c.context).map(|p| Key::of(&p))?;
        (key.direction == direction && *key.at(position) == gone).then_some(key)
    };
    let named: Vec<(&KernContext, Key)> = before.kerning.context.iter().filter_map(|c| Some((c, names(c)?))).collect();
    if named.is_empty() {
        return Ok(DeletedContexts::default());
    }
    let mut list = List::new(font.kerning.context.iter().filter(|c| names(c).is_none()).cloned());
    if keep {
        let glyphs = members(before, side, group);
        for (c, key) in &named {
            // A context of a glyph with the group of the second one goes before one of its group with the second glyph.
            let partner_group = match (position, &key.second) {
                (Position::First, Side::Glyph(name)) => before.glyph(name).and_then(|g| facing(direction, Position::Second).of(&g.kern_groups)),
                _ => None,
            };
            let first_going = partner_group.map(|group| key.with(Position::Second, Side::Group(group.to_string())));
            for glyph in &glyphs {
                let own = |key: &Key| key.with(position, Side::Glyph((*glyph).to_string()));
                for (master, value) in &c.values {
                    let is_hidden = first_going.as_ref().is_some_and(|key| list.value(&own(key), master).is_some());
                    if !is_hidden && list.value(&own(key), master).is_none() {
                        list.set(&own(key), master, Some(*value))?;
                    }
                }
            }
        }
        settle(&mut list, font, before, direction, position, &glyphs)?;
    }
    let out = DeletedContexts { named: named.len(), written: list.written };
    list.finish(font);
    Ok(out)
}

/// Puts the contexts of the group `join.from` on `side`, whose glyphs are in `join.into` now, under the name of that one.
/// Where the two groups had different values, or only one of them a context, the one `join.takes_from` picks counts for the
/// group. A group without glyphs has no say.
pub fn joined(font: &mut Font, before: &Font, side: GroupSide, join: &JoinContexts<'_>) -> Result<JoinedContexts, TooManyContexts> {
    let mut out = JoinedContexts::default();
    for direction in DIRECTIONS {
        let one = joined_in(font, before, direction, side, join)?;
        out.differences.extend(one.differences);
        out.partners.extend(one.partners);
        out.written = out.written.saturating_add(one.written);
    }
    Ok(out)
}

fn joined_in(
    font: &mut Font,
    before: &Font,
    direction: Direction,
    side: GroupSide,
    join: &JoinContexts<'_>,
) -> Result<JoinedContexts, TooManyContexts> {
    let mut out = JoinedContexts::default();
    let Some(position) = position_in(direction, side) else { return Ok(out) };
    let (into, from) = (Side::Group(join.into.to_string()), Side::Group(join.from.to_string()));
    let of = |c: &KernContext, group: &Side| {
        let key = KernPattern::parse(&c.context).map(|p| Key::of(&p))?;
        (key.direction == direction && key.at(position) == group).then_some(key)
    };
    let old = List::new(before.kerning.context.iter().cloned());
    let mut seen: HashSet<Key> = HashSet::new();
    let both = before.kerning.context.iter().filter_map(|c| of(c, &into).or_else(|| of(c, &from)));
    let keys: Vec<Key> = both.map(|key| key.with(position, into.clone())).filter(|key| seen.insert(key.clone())).collect();
    if keys.is_empty() {
        return Ok(out);
    }
    let (stay, go) = (members(before, side, join.into), members(before, side, join.from));
    let mut list = List::new(font.kerning.context.iter().filter(|c| of(c, &from).is_none()).cloned());
    for key in &keys {
        let partner = key.partner(position);
        if !out.partners.contains(partner) {
            out.partners.push(partner.clone());
        }
        let of_from = key.with(position, from.clone());
        let places = old.places(key).into_iter().chain(old.places(&of_from));
        let masters: BTreeSet<&str> = places.filter_map(|i| old.contexts.get(i)).flat_map(|c| &c.values).map(|(m, _)| m.as_str()).collect();
        for master in masters {
            let (a, b) = (old.value(key, master), old.value(&of_from, master));
            let value = if stay.is_empty() || (a != b && !go.is_empty() && (join.takes_from)(partner)) { b } else { a };
            list.set(key, master, value)?;
            if a != b
                && let Some(context) = key.text()
            {
                out.differences.push(ContextDifference { context, master: master.to_string(), into: a, from: b, value });
            }
        }
    }
    let moved = list.written;
    if join.keep_others {
        let glyphs: Vec<&str> = stay.into_iter().chain(go).collect();
        settle(&mut list, font, before, direction, position, &glyphs)?;
    }
    out.written = list.written.saturating_sub(moved);
    list.finish(font);
    Ok(out)
}

/// The sides of the pairs of `direction` a glyph is in at `position`: the glyph, then its group.
fn sides_of(font: &Font, direction: Direction, glyph: &str, position: Position) -> Vec<Side> {
    let group = font.glyph(glyph).and_then(|g| facing(direction, position).of(&g.kern_groups));
    std::iter::once(Side::Glyph(glyph.to_string())).chain(group.map(|group| Side::Group(group.to_string()))).collect()
}

/// The two sides of a pair in reading order.
fn in_order<T>(position: Position, own: T, partner: T) -> [T; 2] {
    if position == Position::First { [own, partner] } else { [partner, own] }
}

/// What a font shows between two glyphs in a master.
struct Shown<'a> {
    font: &'a Font,
    direction: Direction,
    index: KernIndex,
}

impl<'a> Shown<'a> {
    fn new(font: &'a Font, direction: Direction) -> Self {
        Self { font, direction, index: KernIndex::new(font) }
    }

    fn table(&self, master: &str) -> Option<Table<'_>> {
        self.index.table(self.direction, master).ok()
    }

    /// The contextual value that `list` gives, else the ordinary one, and whether it is contextual.
    fn value(&self, list: &List, pair: [&str; 2], letters: &Letters, master: &str, steps: &mut usize) -> (f64, bool) {
        let [first, second] = pair;
        let sides = [sides_of(self.font, self.direction, first, Position::First), sides_of(self.font, self.direction, second, Position::Second)];
        let [firsts, seconds] = &sides;
        if let Some(value) = list.shown([firsts, seconds], letters, master, steps) {
            return (value, true);
        }
        let ids = self.index.glyph_id(first).zip(self.index.glyph_id(second));
        let ordinary = ids.and_then(|(first, second)| self.table(master)?.lookup(first, second)).map_or(0.0, |applied| applied.value);
        (ordinary, false)
    }
}

/// Gives each of `glyphs`, whose group at `position` changed, contexts of its own wherever `list` would show another value
/// than `before` did, in every text and in every master with kerning of its own.
///
/// Which contexts apply in a text follows from the longest letters before the pair that one of them names and that stand
/// there, and the longest after it. So it is enough to compare beside each combination of the two, the shorter ones
/// first, as a context counts wherever a longer one does not.
fn settle(list: &mut List, font: &Font, before: &Font, direction: Direction, position: Position, glyphs: &[&str]) -> Result<(), TooManyContexts> {
    let (was, now) = (Shown::new(before, direction), Shown::new(font, direction));
    let old = List::new(before.kerning.applied_contexts().map(|(c, _)| c.clone()));
    let is_own = |id: &str| was.table(id).is_some_and(|t| t.master() == id);
    let masters: Vec<&str> = before.masters.iter().map(|m| m.id.as_str()).filter(|id| is_own(id)).collect();
    let partner_side = facing(direction, if position == Position::First { Position::Second } else { Position::First });
    let mut in_group: HashMap<Side, Vec<&str>> = HashMap::new();
    for g in font.glyphs.iter() {
        if let Some(group) = partner_side.of(&g.kern_groups) {
            in_group.entry(Side::Group(group.to_string())).or_default().push(&g.name);
        }
    }
    let mut by_side: HashMap<Side, Vec<Key>> = HashMap::new();
    for key in old.keys.iter().chain(&list.keys).flatten() {
        if key.direction == direction && key.before.iter().chain(&key.after).all(|name| font.glyph(name).is_some()) {
            by_side.entry(key.at(position).clone()).or_default().push(key.clone());
        }
    }
    let mut steps = 0usize;
    for &glyph in glyphs {
        let sides: HashSet<Side> =
            sides_of(before, direction, glyph, position).into_iter().chain(sides_of(font, direction, glyph, position)).collect();
        // The letters that each partner's contexts name.
        let mut partners: HashMap<&str, [BTreeSet<Vec<String>>; 2]> = HashMap::new();
        for key in sides.iter().filter_map(|side| by_side.get(side)).flatten() {
            let single;
            let names: &[&str] = match key.partner(position) {
                side @ Side::Group(_) => in_group.get(side).map(Vec::as_slice).unwrap_or_default(),
                Side::Glyph(name) => {
                    single = font.glyph(name).map(|g| g.name.as_str());
                    single.as_slice()
                }
            };
            steps = steps.saturating_add(names.len());
            if steps > MAX_STEPS {
                return Err(TooManyContexts::Compared);
            }
            for name in names {
                let [before, after] = partners.entry(*name).or_insert_with(|| [BTreeSet::from([Vec::new()]), BTreeSet::from([Vec::new()])]);
                before.insert(key.before.clone());
                after.insert(key.after.clone());
            }
        }
        let mut places: Vec<(usize, &str, Letters)> = Vec::new();
        for (partner, [before, after]) in &partners {
            steps = steps.saturating_add(before.len().saturating_mul(after.len()));
            if steps > MAX_STEPS {
                return Err(TooManyContexts::Compared);
            }
            for before in before {
                for after in after {
                    let letters = Letters { direction, before: before.clone(), after: after.clone() };
                    if letters.len() > 0 {
                        places.push((letters.len(), *partner, letters));
                    }
                }
            }
        }
        places.sort_by(|a, b| (a.0, a.1, &a.2.before, &a.2.after).cmp(&(b.0, b.1, &b.2.before, &b.2.after)));
        for (_, partner, letters) in &places {
            for master in &masters {
                let pair = in_order(position, glyph, *partner);
                let (wanted, had_context) = was.value(&old, pair, letters, master, &mut steps);
                let differs = |list: &List, steps: &mut usize| {
                    let (value, has_context) = now.value(list, pair, letters, master, steps);
                    (had_context || has_context) && value != wanted
                };
                if !differs(list, &mut steps) {
                    continue;
                }
                let give = |list: &mut List, side: Side| {
                    let [first, second] = in_order(position, Side::Glyph(glyph.to_string()), side);
                    let key = Key { direction, before: letters.before.clone(), after: letters.after.clone(), first, second };
                    list.set(&key, master, Some(wanted))
                };
                // One context for the partner's whole group where all its glyphs had this value, and are compared
                // beside these letters too.
                let group = font.glyph(partner).and_then(|g| partner_side.of(&g.kern_groups)).map(|group| Side::Group(group.to_string()));
                if let Some(group) = group {
                    let mut alike = true;
                    for other in in_group.get(&group).into_iter().flatten() {
                        let is_compared =
                            partners.get(other).is_some_and(|[before, after]| before.contains(&letters.before) && after.contains(&letters.after));
                        alike = alike && is_compared && was.value(&old, in_order(position, glyph, *other), letters, master, &mut steps).0 == wanted;
                    }
                    if alike {
                        give(list, group)?;
                    }
                }
                if differs(list, &mut steps) {
                    give(list, Side::Glyph((*partner).to_string()))?;
                }
                if steps > MAX_STEPS {
                    return Err(TooManyContexts::Compared);
                }
            }
            if steps > MAX_STEPS {
                return Err(TooManyContexts::Compared);
            }
        }
    }
    Ok(())
}
