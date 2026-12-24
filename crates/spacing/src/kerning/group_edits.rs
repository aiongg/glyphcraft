//! One master's pairs of one direction after a kerning group was deleted, joined with another, made
//! from other glyphs or given more of them.
//!
//! The glyphs' groups have changed already; each function takes them as they were and as they are
//! ([`Regrouping`]) and gives the pairs that fit. What a pair of its own gave a glyph, 0 too, it still has
//! afterwards; where it had none it takes the value of its group.
//!
//! The four lookup steps do not treat both sides alike: a first glyph's pair with a group counts
//! before the pair of its group with the second glyph, while a second glyph's pair with a group
//! counts after it. So a glyph that keeps a value may need pairs with single glyphs beside the one
//! with their group ([`Rows::settled`]).
//!
//! An instance has the pairs of all its masters together, so what fits each master alone may need more
//! pairs beside it ([`between_masters`]).

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use glyphcraft_model::{KernTable, KernWrite, MasterKerning, side_group};

use super::regroup::{Key, MAX_REGROUPED_PAIRS, SideGroups, key, regrouped};
use super::sides::Side;
use super::{Direction, Position};

/// Most pairs of a glyph and a side one change of a table looks at; [`between_masters`] counts each once for every
/// master it compares.
const MAX_COMPARED: usize = 50_000_000;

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
        match self.position {
            Position::First => &self.after.second,
            Position::Second => &self.after.first,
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
pub struct Copied {
    pub kerning: MasterKerning,
    /// The pairs of the new group.
    pub pairs: usize,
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
    /// The pairs their group gives the same, by the glyph and the other side.
    gone: HashSet<(String, Side)>,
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
    /// pairs `old` and has `new`. With `keep` every value stays. Without it the glyph has the values of the group, and
    /// what its own pairs gave stays.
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
            let wanted = if keep || mine { was } else { new.applied(partner.0, partner.1.as_ref()) };
            if self.applied(left, &added, new, partner).0 != wanted {
                out.push((partner.0.clone(), wanted));
            }
        }
        out
    }

    /// The glyphs now in `target`.
    fn members(&self, target: &str) -> Vec<&'a str> {
        let after = self.change.changed(self.change.after);
        self.change.glyphs.iter().copied().filter(|g| after.get(g).copied() == Some(target)).collect()
    }

    /// What changes in the pairs of `glyphs` themselves, which are in a group with the pairs `new` now
    /// ([`Rows::settled`]). `compared` counts the pairs that were looked at. `None` when they are too many.
    fn exceptions(&self, glyphs: &[&str], new: &Row, keeping: Keeping<'_>, compared: &mut usize) -> Option<Own> {
        let before = self.change.changed(self.change.before);
        let mut at: HashMap<Option<&str>, usize> = HashMap::new();
        let mut by_group: Vec<(Option<&str>, Vec<(&str, &Row)>)> = Vec::new();
        for glyph in glyphs.iter().copied() {
            let group = before.get(glyph).copied();
            let own = self.row(&Side::Glyph(glyph.to_string()));
            // A glyph without a pair of its own has the values of the group.
            if own.order.is_empty() && !(keeping.all)(glyph, group) {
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
                    return None;
                }
                let needed = keeping.drops_same.then(|| self.needed(own, new));
                let left = needed.as_ref().unwrap_or(own);
                let gone = own.order.iter().filter(|p| left.get(p).is_none());
                out.gone.extend(gone.map(|partner| (glyph.to_string(), partner.clone())));
                let added = self.settled((own, left), old, new, &partners, (keeping.all)(glyph, group));
                out.added.extend(added.into_iter().map(|(partner, value)| (glyph.to_string(), partner, value)));
                if out.added.len() > MAX_REGROUPED_PAIRS {
                    return None;
                }
            }
        }
        Some(out)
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
    /// `gone` left out, and the pairs of single glyphs changed by `exceptions`. A new group is spelled as `like` is.
    fn written(&self, target: &str, like: Option<&str>, row: &Row, gone: &dyn Fn(&str) -> bool, exceptions: &Own) -> MasterKerning {
        let Regrouping { direction, position, .. } = self.change;
        let mut writes: Vec<(String, String, Option<f64>)> = Vec::new();
        let mut placed: HashSet<&Side> = HashSet::new();
        let (mut stored, mut similar): (Option<String>, Option<String>) = (None, None);
        for f in &self.entry.firsts {
            for (second, _) in &f.seconds {
                let (own, other) = self.change.sides(&f.first, second);
                let Some(group) = side_group(own) else {
                    if !exceptions.gone.is_empty() && exceptions.gone.contains(&(own.to_string(), Side::from_stored(other))) {
                        writes.push((f.first.clone(), second.clone(), None));
                    }
                    continue;
                };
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
        for (glyph, partner, value) in &exceptions.added {
            let (first, second) = self.pair(glyph, partner);
            writes.push((first, second, Some(*value)));
        }
        let master = self.entry.master.as_str();
        let mut table = KernTable(vec![self.entry.clone()]);
        table.apply(writes.iter().map(|(first, second, value)| KernWrite { master, first, second, value: *value }));
        table.0.pop().unwrap_or_else(|| MasterKerning { master: master.to_string(), firsts: Vec::new() })
    }
}

/// The pairs after the glyphs of `join.from` moved to `join.into`. Where the groups differ, the
/// one `join.takes_from` picks gives the value. `None` when it takes more than
/// [`MAX_REGROUPED_PAIRS`] exceptions.
pub fn joined(entry: &MasterKerning, change: Regrouping<'_>, join: &Join<'_>) -> Option<Joined> {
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
    let mut kerning = rows.written(join.into, Some(join.from), &row, &gone, &exceptions);
    // A master without a pair counts as one without kerning, which takes the values of the others
    // in a variable font.
    if kerning.firsts.is_empty() && !zeros.is_empty() {
        for partner in zeros {
            row.add(partner, 0.0);
        }
        exceptions = rows.exceptions(&members, &row, keeping, &mut compared)?;
        kerning = rows.written(join.into, Some(join.from), &row, &gone, &exceptions);
    }
    Some(Joined { kerning, values, exceptions: exceptions.added.len() })
}

/// The pairs after glyphs moved to the new group `to`, which gets a copy of the pairs of the side `of`: a group, or one of
/// the glyphs, whose own pairs become those of the group. In that case the glyphs also lose the pairs of their own that the
/// group gives the same. The glyphs `stay` were in the group `of`, or are the glyph, and keep their values also in a master
/// that groups them in another way. The pairs of a group that lost its last glyph go. `None` when it takes more than
/// [`MAX_REGROUPED_PAIRS`] exceptions.
pub fn copied(entry: &MasterKerning, change: Regrouping<'_>, to: &str, of: Option<&Side>, stay: &HashSet<&str>) -> Option<Copied> {
    let rows = Rows::read(entry, change);
    let row = of.map(|side| rows.row(side).clone()).unwrap_or_default();
    let of_group = of.filter(|side| side.is_group()).map(Side::name);
    let keep = |glyph: &str, group: Option<&str>| stay.contains(glyph) && group != of_group;
    let keeping = Keeping { all: &keep, drops_same: of.is_some_and(|side| !side.is_group()) };
    let exceptions = rows.exceptions(&rows.members(to), &row, keeping, &mut 0)?;
    let left: HashSet<&str> = change.changed(change.after).values().copied().collect();
    let had: HashSet<&str> = change.changed(change.before).values().copied().collect();
    let gone = |group: &str| had.contains(group) && !left.contains(group);
    let kerning = rows.written(to, of_group, &row, &gone, &exceptions);
    Some(Copied { kerning, pairs: row.order.len(), exceptions: exceptions.added.len() })
}

/// The pairs after `glyphs` came into the groups they are in, whose pairs stay as they are. A glyph gets a pair with a
/// single glyph where a pair of its group would now come before the one of its own that applied. `None` when it goes
/// through too many pairs.
pub fn entered(entry: &MasterKerning, change: Regrouping<'_>, glyphs: &HashSet<&str>) -> Option<MasterKerning> {
    let rows = Rows::read(entry, change);
    let after = change.changed(change.after);
    let mut at: HashMap<&str, usize> = HashMap::new();
    let mut by_group: Vec<(&str, Vec<&str>)> = Vec::new();
    for glyph in change.glyphs.iter().copied().filter(|g| glyphs.contains(g)) {
        let Some(group) = after.get(glyph).copied() else { continue };
        let i = *at.entry(group).or_insert_with(|| {
            by_group.push((group, Vec::new()));
            by_group.len() - 1
        });
        if let Some((_, members)) = by_group.get_mut(i) {
            members.push(glyph);
        }
    }
    let keeping = Keeping { all: &|_, _| false, drops_same: false };
    let mut compared = 0;
    let mut writes: Vec<(String, String, f64)> = Vec::new();
    for (group, members) in by_group {
        let own = rows.exceptions(&members, rows.group_row(Some(group)), keeping, &mut compared)?;
        writes.extend(own.added.iter().map(|(glyph, partner, value)| {
            let (first, second) = rows.pair(glyph, partner);
            (first, second, *value)
        }));
        if writes.len() > MAX_REGROUPED_PAIRS {
            return None;
        }
    }
    let master = entry.master.as_str();
    let mut table = KernTable(vec![entry.clone()]);
    table.apply(writes.iter().map(|(first, second, value)| KernWrite { master, first, second, value: Some(*value) }));
    Some(table.0.pop().unwrap_or_else(|| entry.clone()))
}

/// The pairs after the glyphs of `group` left it. With `keep` each two glyphs keep the value that
/// applied to them; without it the pairs of the group go. `None` when it goes through more than
/// [`MAX_REGROUPED_PAIRS`] pairs.
pub fn deleted(entry: &MasterKerning, change: Regrouping<'_>, group: &str, keep: bool) -> Option<Deleted> {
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
    let mut kerning = if keep { regrouped(entry, change.before, change.after, change.glyphs)?.kerning } else { entry.clone() };
    if !keep || !change.holds(change.after, group) {
        for f in &mut kerning.firsts {
            let first = f.first.clone();
            f.seconds.retain(|(second, _)| !matches!(own(&first, second), Side::Group(g) if g == group));
        }
        kerning.firsts.retain(|f| !f.seconds.is_empty());
    }
    let written = (count(&kerning) + pairs).saturating_sub(count(entry));
    Some(Deleted { kerning, pairs, written, exceptions })
}

/// One master's pairs by their sides, whatever the spelling, and the groups it reads them with.
struct Lookup<'a> {
    pairs: HashMap<(Key<'a>, Key<'a>), f64>,
    groups: &'a SideGroups<'a>,
    /// Whether the groups are not those of the glyphs.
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

    fn pair(&self, first: Key<'a>, second: Key<'a>) -> Option<f64> {
        self.pairs.get(&(first, second)).copied()
    }

    /// The value between the glyph `first` and a glyph or group, by the four lookup steps.
    fn applied(&self, first: &'a str, second: Key<'a>) -> f64 {
        let glyph = (false, first);
        let first_group = self.groups.first.get(first).map(|g| (true, *g));
        let second_group = if second.0 { None } else { self.groups.second.get(second.1).map(|g| (true, *g)) };
        self.pair(glyph, second)
            .or_else(|| self.pair(glyph, second_group?))
            .or_else(|| self.pair(first_group?, second))
            .or_else(|| self.pair(first_group?, second_group?))
            .unwrap_or(0.0)
    }
}

/// Adds the pairs that keep the kerning of the glyphs `touched` right between the masters of `table`, and gives how
/// many each master got, in the order of the table. `shared` are the groups of the glyphs, `own` those of a master
/// that groups them in its own way. `touched` is asked with a group at `position` and, for a pair of one of its glyphs,
/// that glyph. `None` when it takes more than [`MAX_REGROUPED_PAIRS`] pairs or goes through too many.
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
) -> Option<Vec<usize>> {
    let mut counts = vec![0usize; table.0.len()];
    let mut added: Vec<(String, String, String, f64)> = Vec::new();
    {
        let masters: Vec<Lookup<'_>> =
            table.0.iter().enumerate().map(|(i, entry)| Lookup::read(entry, own.get(i).and_then(Option::as_ref), shared)).collect();
        // Each `a @Y` of some master as a, its group and Y, and the glyphs b of each `@X b` by X and the group of b.
        let mut wide: Vec<(&str, &str, &str)> = Vec::new();
        let mut narrow: HashMap<(&str, &str), Vec<&str>> = HashMap::new();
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
                    wide.push((first, groups.0, groups.1));
                } else {
                    narrow.entry(groups).or_default().push(second);
                }
            }
        }
        let mut compared = 0usize;
        for (first, first_group, second_group) in wide {
            let Some(seconds) = narrow.get(&(first_group, second_group)) else { continue };
            let with_group = ((false, first), (true, second_group));
            // Where `a @Y` is a master's own pair, it gives the value there too.
            let others: Vec<&Lookup<'_>> = masters.iter().filter(|m| m.own || m.pair(with_group.0, with_group.1).is_none()).collect();
            compared = compared.saturating_add(others.len().saturating_mul(seconds.len()));
            if compared > MAX_COMPARED {
                return None;
            }
            for second in seconds.iter().copied() {
                let glyph = (false, second);
                let lost = |m: &&Lookup<'_>| m.pair(with_group.0, glyph).is_none() && m.applied(first, glyph) != m.applied(first, with_group.1);
                if !others.iter().any(lost) {
                    continue;
                }
                for ((master, entry), count) in masters.iter().zip(&table.0).zip(&mut counts) {
                    if master.pair(with_group.0, with_group.1).is_some() && master.pair(with_group.0, glyph).is_none() {
                        added.push((entry.master.clone(), first.to_string(), second.to_string(), master.applied(first, glyph)));
                        *count += 1;
                    }
                }
                if added.len() > MAX_REGROUPED_PAIRS {
                    return None;
                }
            }
        }
    }
    table.apply(added.iter().map(|(master, first, second, value)| KernWrite { master, first, second, value: Some(*value) }));
    Some(counts)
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
        edit: impl Fn(&MasterKerning, Regrouping<'_>) -> Option<(MasterKerning, T)>,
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
                let (out, pairs) = changed(&f, position, members, |entry, change| {
                    copied(entry, change, "N", Some(&Side::Group("A".into())), &stay).map(|c| (c.kerning, c.pairs))
                });
                assert_eq!((pairs, values(&out, position)), (3, values(&f, position)), "{position:?}");
                let old = Side::Group("A".into()).stored(Direction::Ltr, position);
                let named = out.kerning.ltr.0[0].firsts.iter().any(|f| f.first == old || f.seconds.iter().any(|(s, _)| *s == old));
                assert_eq!(named, i == 0, "the pairs of a group without glyphs go");
            }
            // A glyph from elsewhere takes the values and keeps its own pairs.
            let (out, ()) = changed(&f, position, &[("A", "A"), ("Aacute", "A"), ("T", "N"), ("B", "B"), ("Bdot", "B")], |entry, change| {
                copied(entry, change, "N", Some(&Side::Group("A".into())), &HashSet::new()).map(|c| (c.kerning, ()))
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
