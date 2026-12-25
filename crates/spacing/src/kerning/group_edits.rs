//! One master's pairs of one direction after a kerning group was deleted, joined with another, made
//! from other glyphs or given more of them.
//!
//! The glyphs' groups have changed already; each function takes them as they were and as they are
//! ([`Regrouping`]) and gives the pairs that fit. What a pair of its own gave a glyph, 0 too, it still has
//! afterwards; where it had none it takes the value of its group, or of a pair of its own that a pair of its old group
//! came before.
//!
//! The four lookup steps do not treat both sides alike: a first glyph's pair with a group counts
//! before the pair of its group with the second glyph, while a second glyph's pair with a group
//! counts after it. So a glyph that keeps a value may need pairs with single glyphs beside the one
//! with their group ([`Rows::settled`]).
//!
//! An instance has the pairs of all its masters together, so what fits each master alone may need more
//! pairs beside it ([`between_masters`]).
//!
//! New groups are made one after the other in tables that are read once ([`NewGroups`]).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use glyphcraft_model::{KernTable, KernWrite, MasterKerning, side_group};

use super::regroup::{Key, MAX_REGROUPED_PAIRS, SideGroups, key, regrouped};
use super::sides::Side;
use super::{Direction, Position};

mod new_groups;

pub use new_groups::{Made, NewGroup, NewGroups, between_new};

/// Most pairs of a glyph and a side one change of a table looks at; [`between_masters`] counts each once for every
/// master it compares.
pub const MAX_COMPARED: usize = 50_000_000;

/// Why a change is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TooMany {
    #[error("the change goes through more than {MAX_REGROUPED_PAIRS} pairs of one master")]
    Pairs,
    #[error("the change looks up more than {MAX_COMPARED} values")]
    Compared,
}

/// The groups the glyphs were in and are in now, as one master reads its pairs of `direction`.
#[derive(Clone, Copy, Debug)]
pub struct Regrouping<'a> {
    pub direction: Direction,
    /// The place in a pair that the changed glyph side faces.
    pub position: Position,
    pub before: &'a SideGroups<'a>,
    pub after: &'a SideGroups<'a>,
    /// Every glyph of the font, in glyph order.
    pub glyphs: &'a [&'a str],
}

impl<'a> Regrouping<'a> {
    fn changed(&self, groups: &'a SideGroups<'a>) -> &'a HashMap<&'a str, &'a str> {
        match self.position {
            Position::First => &groups.first,
            Position::Second => &groups.second,
        }
    }

    /// The groups of the glyphs on the other side of the pair.
    fn partners(&self) -> &'a HashMap<&'a str, &'a str> {
        self.partners_in(self.after)
    }

    fn partners_in(&self, groups: &'a SideGroups<'a>) -> &'a HashMap<&'a str, &'a str> {
        match self.position {
            Position::First => &groups.second,
            Position::Second => &groups.first,
        }
    }

    /// The side at `position`, then the other one.
    fn sides<'s>(&self, first: &'s str, second: &'s str) -> (&'s str, &'s str) {
        match self.position {
            Position::First => (first, second),
            Position::Second => (second, first),
        }
    }

    fn holds(&self, groups: &'a SideGroups<'a>, group: &str) -> bool {
        self.changed(groups).values().any(|g| *g == group)
    }
}

/// How two groups are joined.
#[derive(Clone, Copy)]
pub struct Join<'a> {
    /// The group that stays, with the glyphs of both.
    pub into: &'a str,
    pub from: &'a str,
    /// Whether the value of `from` counts with a side where the two groups differ.
    pub takes_from: &'a dyn Fn(&Side) -> bool,
    /// Whether the glyphs of the group whose value does not count keep it as exceptions.
    pub keep_others: bool,
}

/// What two joined groups had with one side, and what they have now. No pair is 0.
#[derive(Clone, Debug, PartialEq)]
pub struct JoinedValue {
    pub partner: Side,
    pub into: f64,
    pub from: f64,
    pub value: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Joined {
    pub kerning: MasterKerning,
    /// Every side one of the two groups had a pair with that some glyph of the font is or is in.
    pub values: Vec<JoinedValue>,
    /// The pairs added for single glyphs, so that they keep a value.
    pub exceptions: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Deleted {
    pub kerning: MasterKerning,
    /// The pairs that named the group.
    pub pairs: usize,
    /// The pairs of glyphs that took their place.
    pub written: usize,
    /// The pairs that its glyphs had by themselves; they stay.
    pub exceptions: usize,
}

/// The values one side has, by the other side; of pairs in several spellings the first.
#[derive(Clone, Debug, Default)]
struct Row {
    order: Vec<Side>,
    values: HashMap<Side, f64>,
}

impl Row {
    fn add(&mut self, partner: Side, value: f64) {
        if let Entry::Vacant(slot) = self.values.entry(partner.clone()) {
            slot.insert(value);
            self.order.push(partner);
        }
    }

    fn get(&self, partner: &Side) -> Option<f64> {
        self.values.get(partner).copied()
    }

    /// What a group with these pairs has with `partner`, whose group is `group`.
    fn applied(&self, partner: &Side, group: Option<&Side>) -> f64 {
        self.get(partner).or_else(|| self.get(group?)).unwrap_or(0.0)
    }
}

/// A pair for a single glyph: the glyph, the other side and the value.
type Exception = (String, Side, f64);

/// What changes in the pairs of single glyphs that come into a group.
#[derive(Default)]
struct Own {
    added: Vec<Exception>,
    /// The glyphs that lose pairs because their group gives them the same, with the pairs they are left with.
    left: Vec<(String, Row)>,
}

/// Which values glyphs that come into a group have there.
#[derive(Clone, Copy)]
struct Keeping<'a> {
    /// Whether a glyph keeps every value it had, asked with the glyph and the group it was in. Else it keeps what its
    /// own pairs gave.
    all: &'a dyn Fn(&str, Option<&str>) -> bool,
    /// Whether a glyph loses the pairs of its own that its group gives the same.
    drops_same: bool,
}

/// The pairs of a table by their side at the changed position.
struct Rows<'a> {
    change: Regrouping<'a>,
    entry: &'a MasterKerning,
    rows: HashMap<Side, Row>,
    empty: Row,
    /// The first stored spelling of every other side.
    spelled: HashMap<Side, &'a str>,
    glyphs: HashSet<&'a str>,
    /// The groups of the other side that have glyphs.
    groups: HashSet<&'a str>,
}

impl<'a> Rows<'a> {
    fn read(entry: &'a MasterKerning, change: Regrouping<'a>) -> Self {
        let mut rows: HashMap<Side, Row> = HashMap::new();
        let mut spelled: HashMap<Side, &'a str> = HashMap::new();
        for f in &entry.firsts {
            for (second, value) in f.seconds.iter().filter(|(_, v)| v.is_finite()) {
                let (own, other) = change.sides(&f.first, second);
                let partner = Side::from_stored(other);
                spelled.entry(partner.clone()).or_insert(other);
                rows.entry(Side::from_stored(own)).or_default().add(partner, *value);
            }
        }
        let glyphs = change.glyphs.iter().copied().collect();
        let groups = change.partners().values().copied().collect();
        Rows { change, entry, rows, empty: Row::default(), spelled, glyphs, groups }
    }

    fn row(&self, side: &Side) -> &Row {
        self.rows.get(side).unwrap_or(&self.empty)
    }

    fn group_row(&self, group: Option<&str>) -> &Row {
        group.map_or(&self.empty, |g| self.row(&Side::Group(g.to_string())))
    }

    /// The group of a glyph on the other side.
    fn group_of(&self, partner: &Side) -> Option<Side> {
        match partner {
            Side::Glyph(g) => self.change.partners().get(g.as_str()).map(|p| Side::Group((*p).to_string())),
            Side::Group(_) => None,
        }
    }

    /// Whether some glyph of the font is `partner` or in it.
    fn live(&self, partner: &Side) -> bool {
        match partner {
            Side::Glyph(g) => self.glyphs.contains(g.as_str()),
            Side::Group(g) => self.groups.contains(g.as_str()),
        }
    }

    /// The value between a glyph with the pairs `own` and `added` in a group with the pairs
    /// `group`, and the glyph `partner`, given with its group; and whether a pair of the glyph
    /// itself gives it.
    fn applied(&self, own: &Row, added: &HashMap<Side, f64>, group: &Row, partner: &(&Side, Option<Side>)) -> (f64, bool) {
        let (side, side_group) = (partner.0, partner.1.as_ref());
        let mine = |side: &Side| (own.get(side).or_else(|| added.get(side).copied()), true);
        let theirs = |side: &Side| (group.get(side), false);
        let with_group = |f: &dyn Fn(&Side) -> (Option<f64>, bool)| side_group.map_or((None, false), f);
        let steps = match self.change.position {
            Position::First => [mine(side), with_group(&mine), theirs(side), with_group(&theirs)],
            Position::Second => [mine(side), theirs(side), with_group(&mine), with_group(&theirs)],
        };
        steps.into_iter().find_map(|(value, mine)| value.map(|v| (v, mine))).unwrap_or((0.0, false))
    }

    /// The pairs of `own` that a glyph needs beside the pairs `new` of its group, which gives it the others.
    fn needed(&self, own: &Row, new: &Row) -> Row {
        let mut out = Row::default();
        let none = HashMap::new();
        for partner in own.order.iter().filter(|p| p.is_group()) {
            let Some(value) = own.get(partner) else { continue };
            if new.get(partner) != Some(value) {
                out.add(partner.clone(), value);
            }
        }
        for partner in own.order.iter().filter(|p| !p.is_group()) {
            let Some(value) = own.get(partner) else { continue };
            let group = self.group_of(partner);
            let given = new.get(partner).or_else(|| new.get(group.as_ref()?)).is_some();
            if !given || self.applied(&out, &none, new, &(partner, group)) != (value, false) {
                out.add(partner.clone(), value);
            }
        }
        out
    }

    /// The pairs to add for a glyph that had the pairs `own` and has those of them in `left`, when its group had the
    /// pairs `old` and has `new`. With `keep` every value stays. Without it only what its own pairs gave stays: for the
    /// rest the lookup finds the pair of the new group, else one the glyph has.
    fn settled(&self, (own, left): (&Row, &Row), old: &Row, new: &Row, partners: &[(&Side, Option<Side>)], keep: bool) -> Vec<(Side, f64)> {
        let mut added: HashMap<Side, f64> = HashMap::new();
        let mut out = Vec::new();
        if keep {
            for (group, _) in partners.iter().filter(|(p, _)| p.is_group()) {
                let was = old.applied(group, None);
                if own.get(group).is_none() && was != new.applied(group, None) {
                    added.insert((*group).clone(), was);
                    out.push(((*group).clone(), was));
                }
            }
        }
        let none = HashMap::new();
        for partner in partners.iter().filter(|(p, _)| !p.is_group()) {
            let (was, mine) = self.applied(own, &none, old, partner);
            if (keep || mine) && self.applied(left, &added, new, partner).0 != was {
                out.push((partner.0.clone(), was));
            }
        }
        out
    }

    /// The glyphs now in `target`, each with the group it was in.
    fn members(&self, target: &str) -> Vec<(&'a str, Option<&'a str>)> {
        let (before, after) = (self.change.changed(self.change.before), self.change.changed(self.change.after));
        let now = self.change.glyphs.iter().copied().filter(|g| after.get(g).copied() == Some(target));
        now.map(|glyph| (glyph, before.get(glyph).copied())).collect()
    }

    /// What changes in the pairs of `glyphs` themselves, given with the groups they were in; they are in a group with the
    /// pairs `new` now ([`Rows::settled`]). `compared` counts the pairs that were looked at.
    fn exceptions(&self, glyphs: &[(&str, Option<&str>)], new: &Row, keeping: Keeping<'_>, compared: &mut usize) -> Result<Own, TooMany> {
        // The own pairs of a first glyph come before those of any group, so it has their values as long as it has them.
        let always = self.change.position == Position::First && !keeping.drops_same;
        let mut at: HashMap<Option<&str>, usize> = HashMap::new();
        type Members<'g, 'r> = (Option<&'g str>, Vec<(&'g str, &'r Row)>);
        let mut by_group: Vec<Members> = Vec::new();
        for (glyph, group) in glyphs.iter().copied() {
            let own = self.row(&Side::Glyph(glyph.to_string()));
            // A glyph without a pair of its own has the values of the group.
            if (always || own.order.is_empty()) && !(keeping.all)(glyph, group) {
                continue;
            }
            let i = *at.entry(group).or_insert_with(|| {
                by_group.push((group, Vec::new()));
                by_group.len() - 1
            });
            if let Some((_, members)) = by_group.get_mut(i) {
                members.push((glyph, own));
            }
        }
        let mut out = Own::default();
        for (group, members) in by_group {
            let old = self.group_row(group);
            let sides = old.order.iter().chain(new.order.iter().filter(|p| old.get(p).is_none()));
            let partners: Vec<(&Side, Option<Side>)> = sides.filter(|p| self.live(p)).map(|p| (p, self.group_of(p))).collect();
            for (glyph, own) in members {
                *compared = compared.saturating_add(partners.len()).saturating_add(own.order.len());
                if *compared > MAX_COMPARED {
                    return Err(TooMany::Compared);
                }
                let needed = keeping.drops_same.then(|| self.needed(own, new));
                let added = self.settled((own, needed.as_ref().unwrap_or(own)), old, new, &partners, (keeping.all)(glyph, group));
                out.added.extend(added.into_iter().map(|(partner, value)| (glyph.to_string(), partner, value)));
                if out.added.len() > MAX_REGROUPED_PAIRS {
                    return Err(TooMany::Pairs);
                }
                out.left.extend(needed.filter(|left| left.order.len() < own.order.len()).map(|left| (glyph.to_string(), left)));
            }
        }
        Ok(out)
    }

    /// The stored pair of the side `own` with `partner`.
    fn pair(&self, own: &str, partner: &Side) -> (String, String) {
        let Regrouping { direction, position, .. } = self.change;
        let place = match position {
            Position::First => Position::Second,
            Position::Second => Position::First,
        };
        let other = self.spelled.get(partner).map_or_else(|| partner.stored(direction, place), |s| (*s).to_string());
        match position {
            Position::First => (own.to_string(), other),
            Position::Second => (other, own.to_string()),
        }
    }

    /// The table with `row` as the pairs of the group `target`, the pairs of the groups that are
    /// `gone` left out, and `exceptions` added. A new group is spelled as `like` is.
    fn written(&self, target: &str, like: Option<&str>, row: &Row, gone: &dyn Fn(&str) -> bool, exceptions: &[Exception]) -> MasterKerning {
        let Regrouping { direction, position, .. } = self.change;
        let mut writes: Vec<(String, String, Option<f64>)> = Vec::new();
        let mut placed: HashSet<&Side> = HashSet::new();
        let (mut stored, mut similar): (Option<String>, Option<String>) = (None, None);
        for f in &self.entry.firsts {
            for (second, _) in &f.seconds {
                let (own, other) = self.change.sides(&f.first, second);
                let Some(group) = side_group(own) else { continue };
                if group == target {
                    stored.get_or_insert_with(|| own.to_string());
                    let value = row.values.get_key_value(&Side::from_stored(other)).filter(|(p, _)| placed.insert(*p)).map(|(_, v)| *v);
                    writes.push((f.first.clone(), second.clone(), value));
                    continue;
                }
                if like == Some(group) {
                    similar.get_or_insert_with(|| format!("{}{target}", own.strip_suffix(group).unwrap_or_default()));
                }
                if gone(group) {
                    writes.push((f.first.clone(), second.clone(), None));
                }
            }
        }
        let own = stored.or(similar).unwrap_or_else(|| Side::Group(target.to_string()).stored(direction, position));
        for partner in row.order.iter().filter(|p| !placed.contains(p)) {
            let (first, second) = self.pair(&own, partner);
            writes.push((first, second, row.get(partner)));
        }
        for (glyph, partner, value) in exceptions {
            let (first, second) = self.pair(glyph, partner);
            writes.push((first, second, Some(*value)));
        }
        with_writes(self.entry, &writes)
    }
}

/// `entry` with pairs set, or removed where a write has no value.
fn with_writes(entry: &MasterKerning, writes: &[(String, String, Option<f64>)]) -> MasterKerning {
    let master = entry.master.as_str();
    let mut table = KernTable(vec![entry.clone()]);
    table.apply(writes.iter().map(|(first, second, value)| KernWrite { master, first, second, value: *value }));
    table.0.pop().unwrap_or_else(|| MasterKerning { master: master.to_string(), firsts: Vec::new() })
}

/// The pairs after the glyphs of `join.from` moved to `join.into`. Where the groups differ, the
/// one `join.takes_from` picks gives the value.
pub fn joined(entry: &MasterKerning, change: Regrouping<'_>, join: &Join<'_>) -> Result<Joined, TooMany> {
    let rows = Rows::read(entry, change);
    let (a, b) = (rows.group_row(Some(join.into)), rows.group_row(Some(join.from)));
    let mut row = Row::default();
    let mut values = Vec::new();
    let mut zeros = Vec::new();
    // Groups first: a glyph needs a pair of its own only where it differs from its group.
    let sides = || a.order.iter().chain(b.order.iter().filter(move |p| a.get(p).is_none()));
    for partner in sides().filter(|p| p.is_group()).chain(sides().filter(|p| !p.is_group())) {
        let group = rows.group_of(partner);
        let (into, from) = (a.applied(partner, group.as_ref()), b.applied(partner, group.as_ref()));
        let differs = into != from;
        let takes_from = differs && (join.takes_from)(partner);
        let value = if takes_from { from } else { into };
        let stored = (!takes_from && a.get(partner).is_some()) || ((takes_from || !differs) && b.get(partner).is_some());
        let without = group.and_then(|g| row.get(&g)).unwrap_or(0.0);
        if stored || value != without {
            row.add(partner.clone(), value);
        } else if differs {
            zeros.push(partner.clone());
        }
        if rows.live(partner) {
            values.push(JoinedValue { partner: partner.clone(), into, from, value });
        }
    }
    let keep = |_: &str, group: Option<&str>| join.keep_others || !group.is_some_and(|g| g == join.into || g == join.from);
    let keeping = Keeping { all: &keep, drops_same: false };
    let (members, mut compared) = (rows.members(join.into), 0);
    let stays = change.holds(change.after, join.from);
    let gone = |group: &str| group == join.from && !stays;
    let mut exceptions = rows.exceptions(&members, &row, keeping, &mut compared)?;
    let mut kerning = rows.written(join.into, Some(join.from), &row, &gone, &exceptions.added);
    // A master without a pair counts as one without kerning, which takes the values of the others
    // in a variable font.
    if kerning.firsts.is_empty() && !zeros.is_empty() {
        for partner in zeros {
            row.add(partner, 0.0);
        }
        exceptions = rows.exceptions(&members, &row, keeping, &mut compared)?;
        kerning = rows.written(join.into, Some(join.from), &row, &gone, &exceptions.added);
    }
    Ok(Joined { kerning, values, exceptions: exceptions.added.len() })
}

/// The pairs after `glyphs` came into the groups they are in, whose pairs stay as they are. `was` are the pairs before the
/// step that moved them, which can have written pairs too.
///
/// A second glyph gets a pair with a single glyph where a pair of its group would now come before the one of its own that
/// gave the value ([`Rows::applied`]). Pairs the step wrote were meant for the new groups, so none of them is kept that
/// way, nor is the value of a pair with a group that its other glyph left or came into. The own pairs of a first glyph come
/// before those of its group anyway. `settled` is asked with the first and the second glyph and says which values are right
/// as the step left them.
pub fn entered(
    was: &MasterKerning,
    entry: &MasterKerning,
    change: Regrouping<'_>,
    glyphs: &HashSet<&str>,
    settled: &dyn Fn(&str, &str) -> bool,
) -> Result<MasterKerning, TooMany> {
    if change.position == Position::First {
        return Ok(entry.clone());
    }
    let rows = Rows::read(entry, change);
    let earlier = (was != entry).then(|| Rows::read(was, change));
    let earlier = earlier.as_ref().unwrap_or(&rows);
    let (before, after) = (change.changed(change.before), change.changed(change.after));
    let (others_before, others) = (change.partners_in(change.before), change.partners());
    // The single glyphs each group has a pair with, whose own group was the same before, with that group and the value.
    let mut hiding: HashMap<&str, Vec<(&Side, Side, f64)>> = HashMap::new();
    let mut compared = 0usize;
    let mut writes: Vec<(String, String, Option<f64>)> = Vec::new();
    for glyph in change.glyphs.iter().copied().filter(|g| glyphs.contains(g)) {
        let Some(group) = after.get(glyph).copied().filter(|group| before.get(glyph) != Some(group)) else { continue };
        let side = Side::Glyph(glyph.to_string());
        let (own, own_before) = (rows.row(&side), earlier.row(&side));
        if own.order.is_empty() {
            continue;
        }
        let hiding = hiding.entry(group).or_insert_with(|| {
            let row = rows.group_row(Some(group));
            let singles = row.order.iter().filter(|p| !p.is_group() && rows.live(p));
            let stayed = singles.filter(|p| others_before.get(p.name()) == others.get(p.name()));
            stayed.filter_map(|p| Some((p, rows.group_of(p)?, row.get(p)?))).collect()
        });
        let old = earlier.group_row(before.get(glyph).copied());
        compared = compared.saturating_add(hiding.len());
        if compared > MAX_COMPARED {
            return Err(TooMany::Compared);
        }
        for (partner, partner_group, given) in hiding.iter() {
            let Some(value) = own_before.get(partner_group).filter(|v| own.get(partner_group) == Some(*v)) else { continue };
            let by_group = own_before.get(partner).is_none() && old.get(partner).is_none();
            if by_group && own.get(partner).is_none() && value != *given && !settled(partner.name(), glyph) {
                let (first, second) = rows.pair(glyph, partner);
                writes.push((first, second, Some(value)));
            }
        }
        if writes.len() > MAX_REGROUPED_PAIRS {
            return Err(TooMany::Pairs);
        }
    }
    Ok(with_writes(entry, &writes))
}

/// The pairs without those of the groups that lost their last glyph.
pub fn without_emptied(entry: &MasterKerning, change: Regrouping<'_>) -> MasterKerning {
    let left: HashSet<&str> = change.changed(change.after).values().copied().collect();
    let gone: HashSet<&str> = change.changed(change.before).values().copied().filter(|group| !left.contains(group)).collect();
    let mut kerning = entry.clone();
    for f in &mut kerning.firsts {
        let first = f.first.clone();
        f.seconds.retain(|(second, _)| side_group(change.sides(&first, second).0).is_none_or(|group| !gone.contains(group)));
    }
    kerning.firsts.retain(|f| !f.seconds.is_empty());
    kerning
}

/// The pairs after the glyphs of `group` left it. With `keep` each two glyphs keep the value that
/// applied to them; without it the pairs of the group go.
pub fn deleted(entry: &MasterKerning, change: Regrouping<'_>, group: &str, keep: bool) -> Result<Deleted, TooMany> {
    let count = |kerning: &MasterKerning| kerning.firsts.iter().map(|f| f.seconds.len()).sum::<usize>();
    let own = |first: &str, second: &str| Side::from_stored(change.sides(first, second).0);
    let members = change.changed(change.before);
    let (mut pairs, mut exceptions) = (0usize, 0usize);
    for (first, second) in entry.firsts.iter().flat_map(|f| f.seconds.iter().map(move |(second, _)| (&f.first, second))) {
        match own(first, second) {
            Side::Group(g) if g == group => pairs += 1,
            Side::Glyph(g) if members.get(g.as_str()).copied() == Some(group) => exceptions += 1,
            _ => {}
        }
    }
    let kept = || regrouped(entry, change.before, change.after, change.glyphs).map(|r| r.kerning).ok_or(TooMany::Pairs);
    let mut kerning = if keep { kept()? } else { entry.clone() };
    if !keep || !change.holds(change.after, group) {
        for f in &mut kerning.firsts {
            let first = f.first.clone();
            f.seconds.retain(|(second, _)| !matches!(own(&first, second), Side::Group(g) if g == group));
        }
        kerning.firsts.retain(|f| !f.seconds.is_empty());
    }
    let written = (count(&kerning) + pairs).saturating_sub(count(entry));
    Ok(Deleted { kerning, pairs, written, exceptions })
}

/// One master's pairs, as the four lookup steps go through them.
trait Pairs {
    /// Whether the groups may not be those of the glyphs.
    fn own_groups(&self) -> bool;
    fn pair(&self, first: Key<'_>, second: Key<'_>) -> Option<f64>;
    fn first_group(&self, glyph: &str) -> Option<&str>;
    fn second_group(&self, glyph: &str) -> Option<&str>;

    /// The value between the glyph `first` and a glyph or group, by the four lookup steps.
    fn applied(&self, first: &str, second: Key<'_>) -> f64 {
        let glyph = (false, first);
        let first_group = self.first_group(first).map(|g| (true, g));
        let second_group = if second.0 { None } else { self.second_group(second.1).map(|g| (true, g)) };
        self.pair(glyph, second)
            .or_else(|| self.pair(glyph, second_group?))
            .or_else(|| self.pair(first_group?, second))
            .or_else(|| self.pair(first_group?, second_group?))
            .unwrap_or(0.0)
    }
}

/// One master's pairs by their sides, whatever the spelling, and the groups it reads them with.
struct Lookup<'a> {
    pairs: HashMap<(Key<'a>, Key<'a>), f64>,
    groups: &'a SideGroups<'a>,
    own: bool,
}

impl<'a> Lookup<'a> {
    fn read(entry: &'a MasterKerning, own: Option<&'a SideGroups<'a>>, shared: &'a SideGroups<'a>) -> Self {
        let mut pairs = HashMap::new();
        for f in &entry.firsts {
            for (second, value) in f.seconds.iter().filter(|(_, v)| v.is_finite()) {
                pairs.entry((key(&f.first), key(second))).or_insert(*value);
            }
        }
        Lookup { pairs, groups: own.unwrap_or(shared), own: own.is_some() }
    }
}

impl Pairs for Lookup<'_> {
    fn own_groups(&self) -> bool {
        self.own
    }

    fn pair(&self, first: Key<'_>, second: Key<'_>) -> Option<f64> {
        let pairs: &HashMap<(Key<'_>, Key<'_>), f64> = &self.pairs;
        pairs.get(&(first, second)).copied()
    }

    fn first_group(&self, glyph: &str) -> Option<&str> {
        self.groups.first.get(glyph).copied()
    }

    fn second_group(&self, glyph: &str) -> Option<&str> {
        self.groups.second.get(glyph).copied()
    }
}

/// Pairs that could hide each other in an instance, by the groups the glyphs share in all masters: each `a @Y` as a, its
/// group X and Y, and the glyphs b of each `@X b` by X and the group of b.
#[derive(Default)]
struct Crossing<'a> {
    wide: Vec<(&'a str, &'a str, &'a str)>,
    narrow: HashMap<(&'a str, &'a str), Vec<&'a str>>,
}

impl Crossing<'_> {
    /// The pairs of single glyphs that [`between_masters`] adds, each with the place of its master in `masters`.
    fn bridges<M: Pairs>(&self, masters: &[&M], settled: &dyn Fn(&str, &str) -> bool) -> Result<Vec<(usize, String, String, f64)>, TooMany> {
        let mut added = Vec::new();
        let mut compared = 0usize;
        for (first, first_group, second_group) in self.wide.iter().copied() {
            let Some(seconds) = self.narrow.get(&(first_group, second_group)) else { continue };
            let with_group = ((false, first), (true, second_group));
            // Where `a @Y` is a master's own pair, it gives the value there too.
            let others: Vec<&M> = masters.iter().copied().filter(|m| m.own_groups() || m.pair(with_group.0, with_group.1).is_none()).collect();
            compared = compared.saturating_add(others.len().saturating_mul(seconds.len()));
            if compared > MAX_COMPARED {
                return Err(TooMany::Compared);
            }
            for second in seconds.iter().copied() {
                let glyph = (false, second);
                let lost = |m: &&M| m.pair(with_group.0, glyph).is_none() && m.applied(first, glyph) != m.applied(first, with_group.1);
                if !others.iter().any(lost) || settled(first, second) {
                    continue;
                }
                for (i, master) in masters.iter().enumerate() {
                    if master.pair(with_group.0, with_group.1).is_some() && master.pair(with_group.0, glyph).is_none() {
                        added.push((i, first.to_string(), second.to_string(), master.applied(first, glyph)));
                    }
                }
                if added.len() > MAX_REGROUPED_PAIRS {
                    return Err(TooMany::Pairs);
                }
            }
        }
        Ok(added)
    }
}

/// Adds the pairs that keep the kerning of the glyphs `touched` right between the masters of `table`, and gives how
/// many each master got, in the order of the table. `shared` are the groups of the glyphs, `own` those of a master
/// that groups them in its own way. `touched` is asked with a group at `position` and, for a pair of one of its glyphs,
/// that glyph. Two glyphs that `settled` picks get no pair.
///
/// An instance has the pairs of all its masters. With `a @Y` from one master and `@X b` from another (a in X, b in Y) it
/// finds `a @Y` first for a and b, which leaves out what `@X b` gives them in the other master. The pair `a b` with the
/// value it has anyway, in every master with `a @Y`, brings both values in, whichever of the masters an instance is
/// between.
pub fn between_masters(
    table: &mut KernTable,
    own: &[Option<SideGroups<'_>>],
    shared: &SideGroups<'_>,
    position: Position,
    touched: &dyn Fn(&str, Option<&str>) -> bool,
    settled: &dyn Fn(&str, &str) -> bool,
) -> Result<Vec<usize>, TooMany> {
    let mut counts = vec![0usize; table.0.len()];
    let added = {
        let masters: Vec<Lookup<'_>> =
            table.0.iter().enumerate().map(|(i, entry)| Lookup::read(entry, own.get(i).and_then(Option::as_ref), shared)).collect();
        let mut crossing = Crossing::default();
        let mut seen: HashSet<(Key<'_>, Key<'_>)> = HashSet::new();
        for f in table.0.iter().flat_map(|m| &m.firsts) {
            for (second, _) in &f.seconds {
                let pair = (key(&f.first), key(second));
                let ((first_is_group, first), (second_is_group, second)) = pair;
                let groups = match (first_is_group, second_is_group) {
                    (false, true) => shared.first.get(first).map(|g| (*g, second)),
                    (true, false) => shared.second.get(second).map(|g| (first, *g)),
                    _ => None,
                };
                let Some(groups) = groups else { continue };
                let (group, glyph) = match position {
                    Position::First => (groups.0, second_is_group.then_some(first)),
                    Position::Second => (groups.1, first_is_group.then_some(second)),
                };
                if !touched(group, glyph) || !seen.insert(pair) {
                    continue;
                }
                if second_is_group {
                    crossing.wide.push((first, groups.0, groups.1));
                } else {
                    crossing.narrow.entry(groups).or_default().push(second);
                }
            }
        }
        let all: Vec<&Lookup<'_>> = masters.iter().collect();
        crossing.bridges(&all, settled)?
    };
    let names: Vec<String> = table.0.iter().map(|m| m.master.clone()).collect();
    let mut writes = Vec::with_capacity(added.len());
    for (i, first, second, value) in &added {
        let (Some(master), Some(count)) = (names.get(*i), counts.get_mut(*i)) else { continue };
        *count += 1;
        writes.push(KernWrite { master, first, second, value: Some(*value) });
    }
    table.apply(writes);
    Ok(counts)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use std::sync::Arc;

    use glyphcraft_model::Font;

    use super::super::KernIndex;
    use super::*;

    const GLYPHS: [&str; 8] = ["A", "Aacute", "B", "Bdot", "T", "V", "W", "Y"];
    type Groups = [(&'static str, &'static str)];

    /// A and B are groups of two glyphs; V holds V and W.
    const MEMBERS: [(&str, &str); 4] = [("A", "A"), ("Aacute", "A"), ("B", "B"), ("Bdot", "B")];
    const PARTNERS: [(&str, &str); 2] = [("V", "V"), ("W", "V")];

    /// The pairs of the changed side with the other one, of every lookup step.
    const PAIRS: [(&str, &str, f64); 12] = [
        ("@A", "@V", -50.0),
        ("@A", "W", -41.0),
        ("@A", "Y", -7.0),
        ("Aacute", "@V", -32.0),
        ("@B", "@V", -20.0),
        ("@B", "V", -24.0),
        ("@B", "T", 9.0),
        ("Bdot", "@V", -11.0),
        ("Bdot", "W", -3.0),
        ("Bdot", "Y", 0.0),
        ("T", "@V", 14.0),
        ("B", "Aacute", 5.0),
    ];

    /// A font whose glyphs are in `members` at `position` and in [`PARTNERS`] at the other place.
    fn font(position: Position, members: &Groups) -> Font {
        let mut f = Font::new("Groups");
        for name in GLYPHS {
            if f.glyph(name).is_none() {
                f.add_glyph(name, vec![], 500.0).unwrap();
            }
            let find = |groups: &Groups| groups.iter().find(|(g, _)| *g == name).map(|(_, group)| group.to_string());
            let mut g = f.glyph_mut(name).unwrap();
            let (changed, other) = (find(members), find(&PARTNERS));
            (g.kern_groups.right, g.kern_groups.left) = if position == Position::First { (changed, other) } else { (other, changed) };
        }
        f
    }

    fn kerned(position: Position) -> Font {
        let mut f = font(position, &MEMBERS);
        for (own, other, value) in PAIRS {
            let side = |text: &str, at: Position| Side::parse(text).unwrap().stored(Direction::Ltr, at);
            let (first, second) = if position == Position::First { (own, other) } else { (other, own) };
            Arc::make_mut(&mut f.kerning).ltr.set("m01", &side(first, Position::First), &side(second, Position::Second), value);
        }
        f
    }

    /// `f`'s pairs changed by `edit` for the groups `members`.
    fn changed<T>(
        f: &Font,
        position: Position,
        members: &Groups,
        edit: impl Fn(&MasterKerning, Regrouping<'_>) -> Result<(MasterKerning, T), TooMany>,
    ) -> (Font, T) {
        let mut out = font(position, members);
        let (kerning, report) = {
            let (before, after) = (SideGroups::of(f.glyphs.as_arcs(), Direction::Ltr), SideGroups::of(out.glyphs.as_arcs(), Direction::Ltr));
            let glyphs: Vec<&str> = f.glyphs.iter().map(|g| g.name.as_str()).collect();
            let change = Regrouping { direction: Direction::Ltr, position, before: &before, after: &after, glyphs: &glyphs };
            edit(&f.kerning.ltr.0[0], change).unwrap()
        };
        Arc::make_mut(&mut out.kerning).ltr = KernTable(vec![kerning]);
        (out, report)
    }

    /// The pairs after the glyphs that are in `to` came into it as a new group, and how many pairs it has.
    fn copied(entry: &MasterKerning, change: Regrouping<'_>, to: &str, of: &Side, stay: &HashSet<&str>) -> Result<(MasterKerning, usize), TooMany> {
        let after = change.changed(change.after);
        let glyphs: Vec<(&str, Option<&str>)> =
            change.glyphs.iter().copied().filter(|g| after.get(g).copied() == Some(to)).map(|g| (g, Some(to))).collect();
        let mut table = NewGroups::read(entry, Regrouping { after: change.before, ..change }, false);
        let made = table.enter(&NewGroup { to, of: Some(of), stay, glyphs: &glyphs })?;
        Ok((table.finish(&HashMap::new()), made.pairs))
    }

    /// The value of every changed-side glyph with every other glyph.
    fn values(f: &Font, position: Position) -> Vec<(&'static str, &'static str, f64)> {
        let index = KernIndex::new(f);
        let value = |own: &str, other: &str| {
            let (first, second) = if position == Position::First { (own, other) } else { (other, own) };
            index.lookup(Direction::Ltr, "m01", first, second).unwrap().map_or(0.0, |p| p.value)
        };
        GLYPHS.into_iter().flat_map(|a| GLYPHS.map(|b| (a, b, value(a, b)))).collect()
    }

    fn value(f: &Font, position: Position, own: &str, other: &str) -> f64 {
        values(f, position).into_iter().find(|(a, b, _)| (*a, *b) == (own, other)).unwrap().2
    }

    const JOINED: [(&str, &str); 4] = [("A", "A"), ("Aacute", "A"), ("B", "A"), ("Bdot", "A")];

    #[test]
    fn joined_groups_keep_every_value_whichever_of_the_two_counts() {
        for position in [Position::First, Position::Second] {
            let f = kerned(position);
            for picks in 0..16u32 {
                let at = |p: &Side| ["@V", "W", "Y", "T"].iter().position(|n| *n == p.command()).unwrap_or(0);
                let takes_from = |p: &Side| picks & (1 << at(p)) != 0;
                let join = Join { into: "A", from: "B", takes_from: &takes_from, keep_others: true };
                let (out, _) = changed(&f, position, &JOINED, |entry, change| joined(entry, change, &join).map(|j| (j.kerning, ())));
                assert_eq!(values(&out, position), values(&f, position), "{position:?}, picks {picks:04b}");
            }
        }
    }

    #[test]
    fn joined_groups_take_the_chosen_value_and_leave_a_glyphs_own_one() {
        for position in [Position::First, Position::Second] {
            let f = kerned(position);
            let takes_from = |p: &Side| p.command() == "Y";
            let join = Join { into: "A", from: "B", takes_from: &takes_from, keep_others: false };
            let (out, all) = changed(&f, position, &JOINED, |entry, change| joined(entry, change, &join).map(|j| (j.kerning, j.values)));
            let differ: Vec<(String, f64, f64, f64)> =
                all.into_iter().filter(|v| v.into != v.from).map(|v| (v.partner.command(), v.into, v.from, v.value)).collect();
            let row = |p: &str, into: f64, from: f64, value: f64| (p.to_string(), into, from, value);
            let expected = [
                row("@V", -50.0, -20.0, -50.0),
                row("W", -41.0, -20.0, -41.0),
                row("Y", -7.0, 0.0, 0.0),
                row("V", -50.0, -24.0, -50.0),
                row("T", 0.0, 9.0, 0.0),
            ];
            assert_eq!(differ.len(), expected.len(), "{differ:?}");
            assert!(expected.iter().all(|e| differ.contains(e)), "{differ:?}");
            let of = |own: &str, other: &str| value(&out, position, own, other);
            for own in ["A", "B"] {
                assert_eq!([of(own, "V"), of(own, "W"), of(own, "Y"), of(own, "T")], [-50.0, -41.0, 0.0, 0.0], "{own}, {position:?}");
            }
            assert_eq!([of("Bdot", "W"), of("Bdot", "Y")], [-3.0, 0.0], "{position:?}");
            assert_eq!(of("B", "Aacute"), 5.0);
            // What the glyph's pair with the group V gave before, it gives after.
            let was = |own: &str, other: &str| value(&f, position, own, other);
            for (own, other) in [("Aacute", "V"), ("Aacute", "W")] {
                assert_eq!(of(own, other), was(own, other), "{own} {other}, {position:?}");
            }
        }
    }

    #[test]
    fn a_new_group_has_the_pairs_of_the_group_its_glyphs_come_from() {
        for position in [Position::First, Position::Second] {
            let f = kerned(position);
            // One glyph of the group moves, then both, which leaves the old group without glyphs.
            let parts: [&Groups; 2] =
                [&[("A", "A"), ("Aacute", "N"), ("B", "B"), ("Bdot", "B")], &[("A", "N"), ("Aacute", "N"), ("B", "B"), ("Bdot", "B")]];
            for (i, members) in parts.into_iter().enumerate() {
                let stay: HashSet<&str> = members.iter().filter(|(_, g)| *g == "N").map(|(n, _)| *n).collect();
                let (out, pairs) = changed(&f, position, members, |entry, change| copied(entry, change, "N", &Side::Group("A".into()), &stay));
                assert_eq!((pairs, values(&out, position)), (3, values(&f, position)), "{position:?}");
                let old = Side::Group("A".into()).stored(Direction::Ltr, position);
                let named = out.kerning.ltr.0[0].firsts.iter().any(|f| f.first == old || f.seconds.iter().any(|(s, _)| *s == old));
                assert_eq!(named, i == 0, "the pairs of a group without glyphs go");
            }
            // A glyph from elsewhere takes the values and keeps its own pairs.
            let (out, _) = changed(&f, position, &[("A", "A"), ("Aacute", "A"), ("T", "N"), ("B", "B"), ("Bdot", "B")], |entry, change| {
                copied(entry, change, "N", &Side::Group("A".into()), &HashSet::new())
            });
            assert_eq!([value(&out, position, "T", "Y"), value(&out, position, "T", "V")], [-7.0, 14.0], "{position:?}");
        }
    }

    #[test]
    fn a_deleted_group_leaves_its_kerning_or_takes_it_along() {
        for position in [Position::First, Position::Second] {
            let f = kerned(position);
            let left: &Groups = &[("B", "B"), ("Bdot", "B")];
            let run = |keep: bool| {
                changed(&f, position, left, |entry, change| {
                    deleted(entry, change, "A", keep).map(|d| (d.kerning, (d.pairs, d.written, d.exceptions)))
                })
            };
            let (out, (pairs, _, exceptions)) = run(true);
            assert_eq!((pairs, exceptions), (3, 1));
            assert_eq!(values(&out, position), values(&f, position), "{position:?}");
            let (out, counts) = run(false);
            assert_eq!(counts, (3, 0, 1));
            assert_eq!([value(&out, position, "A", "V"), value(&out, position, "Aacute", "V")], [0.0, -32.0], "{position:?}");
            assert_eq!(value(&out, position, "B", "V"), value(&f, position, "B", "V"));
        }
    }

    #[test]
    fn a_master_whose_last_pairs_become_0_keeps_a_pair() {
        let mut f = font(Position::First, &MEMBERS);
        Arc::make_mut(&mut f.kerning).ltr.set("m01", "public.kern1.B", "T", 9.0);
        let join = Join { into: "A", from: "B", takes_from: &|_| false, keep_others: false };
        let (out, ()) = changed(&f, Position::First, &JOINED, |entry, change| joined(entry, change, &join).map(|j| (j.kerning, ())));
        assert_eq!(out.kerning.ltr.get("m01", "public.kern1.A", "T"), Some(0.0), "{:?}", out.kerning.ltr);
    }
}
