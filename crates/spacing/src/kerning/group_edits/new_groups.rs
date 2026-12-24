//! New kerning groups made one after the other in the pairs of one master and direction.
//!
//! The table is read once and written once: a group costs what the pairs of its glyphs, and of the groups they come from,
//! cost.

use super::*;

/// A new group in one table.
#[derive(Clone, Copy)]
pub struct NewGroup<'s> {
    pub to: &'s str,
    /// The side it gets a copy of the pairs of: a group, or one of the glyphs, whose own pairs become those of the group. In
    /// that case the glyphs also lose the pairs of their own that the group gives the same.
    pub of: Option<&'s Side>,
    /// The glyphs that were in the group `of`, or are the glyph. They keep their values also in a master that groups them in
    /// another way.
    pub stay: &'s HashSet<&'s str>,
    /// The glyphs that move, each with the group this master has it in from now on.
    pub glyphs: &'s [(&'s str, Option<&'s str>)],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Made {
    /// The pairs of the new group.
    pub pairs: usize,
    /// The pairs added for single glyphs, so that they keep a value.
    pub exceptions: usize,
}

/// The pairs of one table, and the groups its master has the glyphs in, after the new groups made so far.
pub struct NewGroups<'a> {
    rows: Rows<'a>,
    /// Whether the master may group the glyphs in its own way.
    own_groups: bool,
    groups: HashMap<String, String>,
    sizes: HashMap<String, usize>,
    /// What stands before the name of each group on the changed side.
    prefixes: HashMap<String, &'a str>,
    /// The sides whose pairs may differ from those of the table, in the order they changed. The groups among them are new or gone.
    changed: Vec<Side>,
    seen: HashSet<Side>,
    compared: usize,
    added: usize,
}

impl<'a> NewGroups<'a> {
    /// `change` has the groups before the first new one, as both of its groups.
    pub fn read(entry: &'a MasterKerning, change: Regrouping<'a>, own_groups: bool) -> Self {
        let mut prefixes = HashMap::new();
        for f in &entry.firsts {
            for (second, _) in &f.seconds {
                let (own, _) = change.sides(&f.first, second);
                if let Some(group) = side_group(own)
                    && !prefixes.contains_key(group)
                {
                    prefixes.insert(group.to_string(), own.strip_suffix(group).unwrap_or_default());
                }
            }
        }
        let mut groups = HashMap::new();
        let mut sizes: HashMap<String, usize> = HashMap::new();
        for (glyph, group) in change.changed(change.before) {
            groups.insert((*glyph).to_string(), (*group).to_string());
            *sizes.entry((*group).to_string()).or_default() += 1;
        }
        let rows = Rows::read(entry, change);
        NewGroups { rows, own_groups, groups, sizes, prefixes, changed: Vec::new(), seen: HashSet::new(), compared: 0, added: 0 }
    }

    /// Whether no pair is left.
    pub fn is_empty(&self) -> bool {
        self.rows.rows.is_empty()
    }

    /// Whether a pair names `group` on the changed side.
    pub fn names(&self, group: &str) -> bool {
        self.rows.rows.contains_key(&Side::Group(group.to_string()))
    }

    fn touch(&mut self, side: &Side) {
        if self.seen.insert(side.clone()) {
            self.changed.push(side.clone());
        }
    }

    fn put(&mut self, side: Side, row: Row) {
        self.touch(&side);
        if row.order.is_empty() {
            self.rows.rows.remove(&side);
        } else {
            self.rows.rows.insert(side, row);
        }
    }

    fn add(&mut self, glyph: String, partner: Side, value: f64) {
        let side = Side::Glyph(glyph);
        self.touch(&side);
        self.rows.rows.entry(side).or_default().add(partner, value);
        self.added += 1;
    }

    /// Moves the glyphs of `set` to their new group. The pairs of a group that loses its last glyph go.
    pub fn enter(&mut self, set: &NewGroup<'_>) -> Result<Made, TooMany> {
        let row = set.of.map(|side| self.rows.row(side).clone()).unwrap_or_default();
        let of_group = set.of.filter(|side| side.is_group()).map(Side::name);
        let prefix = of_group.and_then(|group| self.prefixes.get(group).copied());
        // A master with its own groups can have a group of the new name already.
        let mut members: Vec<(String, Option<String>)> = Vec::new();
        if self.sizes.contains_key(set.to) {
            let there = self.groups.iter().filter(|(_, group)| *group == set.to);
            members.extend(there.map(|(glyph, group)| (glyph.clone(), Some(group.clone()))));
        }
        let mut left: Vec<String> = Vec::new();
        for (glyph, group) in set.glyphs.iter().copied() {
            let was = self.groups.get(glyph).cloned();
            if was.as_deref() == group {
                continue;
            }
            if let Some(size) = was.as_ref().and_then(|was| self.sizes.get_mut(was)) {
                *size = size.saturating_sub(1);
            }
            left.extend(was.clone());
            match group {
                Some(group) => {
                    self.groups.insert(glyph.to_string(), group.to_string());
                    *self.sizes.entry(group.to_string()).or_default() += 1;
                }
                None => {
                    self.groups.remove(glyph);
                }
            }
            if group == Some(set.to) {
                members.push((glyph.to_string(), was));
            }
        }
        let members: Vec<(&str, Option<&str>)> = members.iter().map(|(glyph, was)| (glyph.as_str(), was.as_deref())).collect();
        let keep = |glyph: &str, group: Option<&str>| set.stay.contains(glyph) && group != of_group;
        let keeping = Keeping { all: &keep, drops_same: set.of.is_some_and(|side| !side.is_group()) };
        let own = self.rows.exceptions(&members, &row, keeping, &mut self.compared)?;

        for group in left {
            if self.sizes.get(&group) == Some(&0) {
                self.sizes.remove(&group);
                if self.names(&group) {
                    self.put(Side::Group(group), Row::default());
                }
            }
        }
        let made = Made { pairs: row.order.len(), exceptions: own.added.len() };
        self.added = self.added.saturating_add(made.pairs);
        match prefix {
            Some(prefix) => self.prefixes.insert(set.to.to_string(), prefix),
            None => self.prefixes.remove(set.to),
        };
        self.put(Side::Group(set.to.to_string()), row);
        for (glyph, row) in own.left {
            self.put(Side::Glyph(glyph), row);
        }
        for (glyph, partner, value) in own.added {
            self.add(glyph, partner, value);
        }
        if self.added > MAX_REGROUPED_PAIRS { Err(TooMany::Pairs) } else { Ok(made) }
    }

    /// The table with the pairs as they are now. `names` gives another name to some of the new groups.
    pub fn finish(&self, names: &HashMap<String, String>) -> MasterKerning {
        let Regrouping { direction, position, .. } = self.rows.change;
        let mut writes: Vec<(String, String, Option<f64>)> = Vec::new();
        let mut placed: HashSet<(Side, Side)> = HashSet::new();
        for f in self.rows.entry.firsts.iter().filter(|_| !self.changed.is_empty()) {
            for (second, value) in &f.seconds {
                let (own, other) = self.rows.change.sides(&f.first, second);
                let own = Side::from_stored(own);
                if !self.seen.contains(&own) {
                    continue;
                }
                let partner = Side::from_stored(other);
                // A new group can have the name of one that went, so its pairs are all written anew.
                let now = if own.is_group() { None } else { self.rows.row(&own).get(&partner) };
                let now = now.filter(|_| placed.insert((own, partner)));
                if now != Some(*value) {
                    writes.push((f.first.clone(), second.clone(), now));
                }
            }
        }
        for own in &self.changed {
            let stored = match own {
                Side::Glyph(glyph) => glyph.clone(),
                Side::Group(group) => {
                    let name = names.get(group).unwrap_or(group);
                    let spelled = self.prefixes.get(group).map(|prefix| format!("{prefix}{name}"));
                    spelled.unwrap_or_else(|| Side::Group(name.clone()).stored(direction, position))
                }
            };
            let row = self.rows.row(own);
            for partner in row.order.iter().filter(|p| !placed.contains(&(own.clone(), (*p).clone()))) {
                let (first, second) = self.rows.pair(&stored, partner);
                writes.push((first, second, row.get(partner)));
            }
        }
        with_writes(self.rows.entry, &writes)
    }
}

impl Pairs for NewGroups<'_> {
    fn own_groups(&self) -> bool {
        self.own_groups
    }

    fn pair(&self, first: Key<'_>, second: Key<'_>) -> Option<f64> {
        let side = |(is_group, name): Key<'_>| if is_group { Side::Group(name.to_string()) } else { Side::Glyph(name.to_string()) };
        let (own, partner) = match self.rows.change.position {
            Position::First => (first, second),
            Position::Second => (second, first),
        };
        self.rows.row(&side(own)).get(&side(partner))
    }

    fn first_group(&self, glyph: &str) -> Option<&str> {
        match self.rows.change.position {
            Position::First => self.groups.get(glyph).map(String::as_str),
            Position::Second => self.rows.change.partners().get(glyph).copied(),
        }
    }

    fn second_group(&self, glyph: &str) -> Option<&str> {
        match self.rows.change.position {
            Position::First => self.rows.change.partners().get(glyph).copied(),
            Position::Second => self.groups.get(glyph).map(String::as_str),
        }
    }
}

/// Adds what [`between_masters`] adds for the new group `group` of the glyphs `members`, in the tables of every master
/// in one direction, and gives how many each got. `others` are the groups that the glyphs on the other side of the pair
/// share in all masters.
pub fn between_new(tables: &mut [NewGroups<'_>], others: &HashMap<&str, &str>, group: &str, members: &[&str]) -> Result<Vec<usize>, TooMany> {
    let mut counts = vec![0usize; tables.len()];
    let Some(position) = tables.first().map(|t| t.rows.change.position) else { return Ok(counts) };
    // A master without pairs has no part in an instance.
    let filled: Vec<usize> = tables.iter().enumerate().filter(|(_, t)| !t.is_empty()).map(|(i, _)| i).collect();
    let added = {
        let masters: Vec<&NewGroups<'_>> = tables.iter().filter(|t| !t.is_empty()).collect();
        let of_group = Side::Group(group.to_string());
        let of_members: Vec<(&str, Side)> = members.iter().map(|glyph| (*glyph, Side::Glyph((*glyph).to_string()))).collect();
        let mut crossing = Crossing::default();
        let mut seen: HashSet<(&str, &str)> = HashSet::new();
        for table in &masters {
            // The pairs of the group with single glyphs, and those of its glyphs with groups.
            let singles = table.rows.row(&of_group).order.iter().filter(|p| !p.is_group());
            for partner in singles.map(Side::name).filter(|p| seen.insert((group, *p))) {
                let Some(other) = others.get(partner).copied() else { continue };
                match position {
                    Position::First => crossing.narrow.entry((group, other)).or_default().push(partner),
                    Position::Second => crossing.wide.push((partner, other, group)),
                }
            }
        }
        let mut seen: HashSet<(&str, &str)> = HashSet::new();
        for table in &masters {
            for (glyph, side) in &of_members {
                for other in table.rows.row(side).order.iter().filter(|p| p.is_group()).map(Side::name) {
                    if !seen.insert((*glyph, other)) {
                        continue;
                    }
                    match position {
                        Position::First => crossing.wide.push((*glyph, group, other)),
                        Position::Second => crossing.narrow.entry((other, group)).or_default().push(*glyph),
                    }
                }
            }
        }
        crossing.bridges(&masters, &|_, _| false)?
    };
    for (nth, first, second, value) in added {
        let Some(i) = filled.get(nth).copied() else { continue };
        let (Some(table), Some(count)) = (tables.get_mut(i), counts.get_mut(i)) else { continue };
        let (own, partner) = if position == Position::First { (first, second) } else { (second, first) };
        table.add(own, Side::Glyph(partner), value);
        *count += 1;
    }
    Ok(counts)
}
