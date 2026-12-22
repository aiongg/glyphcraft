//! Kerning groups that differ between the masters of a variable font, reconciled.
//!
//! Rows: `compile.kernGroupReconciliation`.
//!
//! Ported from fontc (https://github.com/googlefonts/fontc), Apache-2.0, at commit
//! 4504578c3f74c2739f7e55cae133bbfe773f6d8c: `fontbe/src/features/kern.rs` (`SideState`,
//! `refine_divergent_groups`, `synthesize_class_name`, the units of
//! `build_variable_kern_adjustments`).
//!
//! Every master's pairs are looked up with its own groups. The classes written are the common
//! refinement of the masters' groups: a group whose members all sit alike in every master stays
//! whole, and any other is split into the members that share a kerned group in each master.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::{IrSide, KernGroup};
use crate::{Budget, FeatureError};

/// The members of each group, by glyph name.
pub(super) type Groups = BTreeMap<KernGroup, BTreeSet<String>>;

/// One master's groups as its pairs are looked up: glyph → group, for each pair side.
pub(super) struct Source<'a> {
    pub(super) side1: HashMap<&'a str, &'a KernGroup>,
    pub(super) side2: HashMap<&'a str, &'a KernGroup>,
}

impl<'a> Source<'a> {
    pub(super) fn new(groups: &'a Groups) -> Self {
        let mut side1 = HashMap::new();
        let mut side2 = HashMap::new();
        for (group, members) in groups {
            let map = match group {
                KernGroup::Side1(_) => &mut side1,
                KernGroup::Side2(_) => &mut side2,
            };
            for member in members {
                map.insert(member.as_str(), group);
            }
        }
        Self { side1, side2 }
    }

    /// The map of the side `group` serves.
    fn map(&self, group: &KernGroup) -> &HashMap<&'a str, &'a KernGroup> {
        match group {
            KernGroup::Side1(_) => &self.side1,
            KernGroup::Side2(_) => &self.side2,
        }
    }
}

/// A part of a split group.
pub(super) struct Class {
    name: KernGroup,
    members: BTreeSet<String>,
    /// The kerned group of the members in each master; `None` where they are in none.
    signature: Vec<Option<KernGroup>>,
}

/// One side of a rule to write, and what it is looked up as in each master.
pub(super) enum Unit<'a> {
    /// A glyph, or a group that is not split: the same name in every master.
    Same(&'a IrSide),
    Part(&'a Class),
}

impl Unit<'_> {
    pub(super) fn emit(&self) -> IrSide {
        match self {
            Unit::Same(side) => (*side).clone(),
            Unit::Part(class) => IrSide::Group(class.name.clone()),
        }
    }

    pub(super) fn at(&self, master: usize) -> Option<IrSide> {
        match self {
            Unit::Same(side) => Some((*side).clone()),
            Unit::Part(class) => class.signature.get(master).cloned().flatten().map(IrSide::Group),
        }
    }
}

pub(super) struct Refined {
    /// Every group's members in any master.
    pub(super) members: Groups,
    /// The classes to write.
    pub(super) classes: Groups,
    parts: Vec<Class>,
    /// Each split group's parts, as indices into `parts`.
    split: BTreeMap<KernGroup, Vec<usize>>,
}

impl Refined {
    /// The units one side of a stored pair stands for.
    pub(super) fn units<'a>(&'a self, side: &'a IrSide) -> Vec<Unit<'a>> {
        if let IrSide::Group(group) = side
            && let Some(parts) = self.split.get(group)
        {
            return parts.iter().filter_map(|&i| self.parts.get(i)).map(Unit::Part).collect();
        }
        vec![Unit::Same(side)]
    }
}

/// A free name for a part of `group`: the group's name with the first free number.
fn part_name(group: &KernGroup, taken: &HashSet<KernGroup>) -> Option<KernGroup> {
    (1..=taken.len().saturating_add(1))
        .map(|n| match group {
            KernGroup::Side1(name) => KernGroup::Side1(format!("{name}_{n}")),
            KernGroup::Side2(name) => KernGroup::Side2(format!("{name}_{n}")),
        })
        .find(|name| !taken.contains(name))
}

/// `masters` are the groups of each master with kerning, the origin first; `kerned` the groups
/// each master's pairs name. A group is split when a member sits in another group, or none, in
/// some master; the parts follow the kerned groups only, so a difference that no pair sees
/// splits nothing.
pub(super) fn refine(masters: &[&Source], kerned: &[HashSet<KernGroup>], budget: &mut Budget) -> Result<Refined, FeatureError> {
    let mut members: Groups = BTreeMap::new();
    for source in masters {
        for (glyph, group) in source.side1.iter().chain(&source.side2) {
            budget.spend(1)?;
            members.entry((*group).clone()).or_default().insert((*glyph).to_string());
        }
    }
    let mut divergent: HashSet<(bool, &str)> = HashSet::new();
    for (group, glyphs) in &members {
        let first_side = matches!(group, KernGroup::Side1(_));
        for glyph in glyphs {
            budget.spend(masters.len())?;
            let mut found = masters.iter().map(|s| s.map(group).get(glyph.as_str()).copied());
            if let Some(first) = found.next()
                && found.any(|other| other != first)
            {
                divergent.insert((first_side, glyph.as_str()));
            }
        }
    }

    let mut parts: Vec<Class> = Vec::new();
    let mut split: BTreeMap<KernGroup, Vec<usize>> = BTreeMap::new();
    // Two groups that refine to the same members share the part.
    let mut known: HashMap<(bool, BTreeSet<String>), usize> = HashMap::new();
    let mut taken: HashSet<KernGroup> = members.keys().cloned().collect();
    for (group, glyphs) in &members {
        let first_side = matches!(group, KernGroup::Side1(_));
        if !glyphs.iter().any(|g| divergent.contains(&(first_side, g.as_str()))) {
            continue;
        }
        let mut partition: BTreeMap<Vec<Option<KernGroup>>, BTreeSet<String>> = BTreeMap::new();
        for glyph in glyphs {
            budget.spend(masters.len())?;
            let signature = masters
                .iter()
                .enumerate()
                .map(|(m, s)| s.map(group).get(glyph.as_str()).copied().filter(|g| kerned.get(m).is_some_and(|k| k.contains(*g))).cloned())
                .collect();
            partition.entry(signature).or_default().insert(glyph.clone());
        }
        let mut found: Vec<(BTreeSet<String>, Vec<Option<KernGroup>>)> = partition.into_iter().map(|(s, m)| (m, s)).collect();
        found.sort();
        // The part that sits in this group in every master keeps its name, else the first does.
        let loyal = |signature: &[Option<KernGroup>]| signature.iter().all(|g| g.as_ref() == Some(group));
        let mut name_free = !found.iter().any(|(_, s)| loyal(s));
        let mut indices = Vec::with_capacity(found.len());
        for (glyphs, signature) in found {
            let key = (first_side, glyphs);
            if let Some(&i) = known.get(&key) {
                indices.push(i);
                continue;
            }
            let name = if loyal(&signature) || name_free {
                name_free = false;
                group.clone()
            } else {
                let Some(name) = part_name(group, &taken) else { continue };
                name
            };
            taken.insert(name.clone());
            indices.push(parts.len());
            known.insert(key.clone(), parts.len());
            parts.push(Class { name, members: key.1, signature });
        }
        split.insert(group.clone(), indices);
    }

    let mut classes: Groups = members.iter().filter(|(g, _)| !split.contains_key(g)).map(|(g, m)| (g.clone(), m.clone())).collect();
    for part in &parts {
        classes.insert(part.name.clone(), part.members.clone());
    }
    Ok(Refined { members, classes, parts, split })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn groups(list: &[(bool, &str, &str)]) -> Groups {
        list.iter()
            .map(|(first, name, members)| {
                let group = if *first { KernGroup::Side1((*name).into()) } else { KernGroup::Side2((*name).into()) };
                (group, members.split(' ').map(str::to_string).collect())
            })
            .collect()
    }

    fn classes(masters: &[Groups], kerned: &[&[&str]]) -> Vec<(String, String)> {
        let sources: Vec<Source> = masters.iter().map(Source::new).collect();
        let kerned: Vec<HashSet<KernGroup>> = kerned.iter().map(|names| names.iter().map(|n| KernGroup::Side2((*n).into())).collect()).collect();
        let refined = refine(&sources.iter().collect::<Vec<_>>(), &kerned, &mut Budget::new(10_000)).unwrap();
        refined
            .classes
            .into_iter()
            .map(|(group, members)| {
                let (KernGroup::Side1(name) | KernGroup::Side2(name)) = group;
                (name, members.into_iter().collect::<Vec<_>>().join(" "))
            })
            .collect()
    }

    /// fontc's `regrouped_kern_groups_refine_by_kerned_signature`: a difference in groups that no
    /// pair names splits nothing.
    #[test]
    fn groups_split_by_the_kerned_group_of_each_master() {
        let regular = groups(&[(false, "in_both", "P Q U V W"), (false, "regular_only_g", "G")]);
        let bold =
            groups(&[(false, "bold_only_pq", "P Q"), (false, "bold_unkerned_u", "U"), (false, "bold_unkerned_v", "V"), (false, "in_both", "W")]);
        let got = classes(&[regular, bold], &[&["in_both", "regular_only_g"], &["bold_only_pq", "in_both"]]);
        let want = [
            ("bold_only_pq", "P Q"),
            ("bold_unkerned_u", "U"),
            ("bold_unkerned_v", "V"),
            ("in_both", "W"),
            ("in_both_1", "U V"),
            ("regular_only_g", "G"),
        ];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
    }

    #[test]
    fn groups_alike_in_every_master_stay_whole() {
        let same = groups(&[(true, "a", "C D"), (false, "b", "X")]);
        let got = classes(&[same.clone(), same], &[&[], &["b"]]);
        assert_eq!(got, [("a".to_string(), "C D".to_string()), ("b".to_string(), "X".to_string())]);
    }
}
