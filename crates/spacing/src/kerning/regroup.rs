//! One master's pairs taken to a font whose glyphs have other kerning groups.
//!
//! A pair names its groups, and the glyphs say which groups they are in, so pairs copied into a
//! font that groups its glyphs differently would apply to other glyphs, or to none. A group that
//! holds the same glyphs in both fonts takes the name it has in the other font. The pairs of every
//! other group become pairs of its glyphs, each with the value that applied to it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_model::{Glyph, KernFirst, KernTable, MasterKerning, side_group};

use super::sides::facing;
use super::{Direction, Position};

/// Most pairs [`regrouped`] goes through; an instance interpolates at most as many.
pub const MAX_REGROUPED_PAIRS: usize = 1_000_000;

/// The groups that the two sides of one direction's pairs name: glyph → group.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SideGroups<'a> {
    pub first: HashMap<&'a str, &'a str>,
    pub second: HashMap<&'a str, &'a str>,
}

impl<'a> SideGroups<'a> {
    /// The groups `glyphs` have on the sides that face a pair of `direction`.
    pub fn of(glyphs: &'a [Arc<Glyph>], direction: Direction) -> Self {
        let mut out = SideGroups::default();
        for g in glyphs {
            if let Some(group) = facing(direction, Position::First).of(&g.kern_groups) {
                out.first.insert(&g.name, group);
            }
            if let Some(group) = facing(direction, Position::Second).of(&g.kern_groups) {
                out.second.insert(&g.name, group);
            }
        }
        out
    }
}

/// What [`regrouped`] made.
#[derive(Clone, Debug, PartialEq)]
pub struct Regrouped {
    pub kerning: MasterKerning,
    /// Whether pairs of a group became pairs of its glyphs.
    pub flattened: bool,
}

/// What a group is in the other font.
enum Place<'a> {
    /// The group of the same glyphs.
    Group(&'a str),
    /// No group has the same glyphs; these are its own.
    Glyphs(Vec<&'a str>),
}

/// One side of a pair in the other font.
enum Sides<'a> {
    One(String),
    Glyphs(&'a [&'a str]),
}

/// The groups of one side: what each is in the other font, and the other font's groups that hold
/// one of the glyphs.
struct Places<'a> {
    places: HashMap<&'a str, Place<'a>>,
    taken: HashSet<&'a str>,
}

impl<'a> Places<'a> {
    fn new(from: &HashMap<&'a str, &'a str>, to: &HashMap<&'a str, &'a str>, glyphs: &[&'a str]) -> Self {
        let mut members: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
        let mut counts: HashMap<&'a str, usize> = HashMap::new();
        for glyph in glyphs {
            if let Some(group) = from.get(glyph) {
                members.entry(*group).or_default().push(*glyph);
            }
            if let Some(group) = to.get(glyph) {
                *counts.entry(*group).or_default() += 1;
            }
        }
        let places = members
            .into_iter()
            .map(|(group, members)| {
                let there = members.first().and_then(|g| to.get(g)).copied();
                let same = there.filter(|t| counts.get(t) == Some(&members.len()) && members.iter().all(|g| to.get(g) == Some(t)));
                (group, same.map_or(Place::Glyphs(members), Place::Group))
            })
            .collect();
        Places { places, taken: counts.into_keys().collect() }
    }

    fn side(&self, stored: &str) -> Sides<'_> {
        let Some(group) = side_group(stored) else { return Sides::One(stored.to_string()) };
        match self.places.get(group) {
            Some(Place::Group(name)) => Sides::One(format!("{}{name}", stored.strip_suffix(group).unwrap_or_default())),
            Some(Place::Glyphs(glyphs)) => Sides::Glyphs(glyphs),
            // A group none of the glyphs is in, under the name of one that some are in.
            None if self.taken.contains(group) => Sides::Glyphs(&[]),
            None => Sides::One(stored.to_string()),
        }
    }
}

/// A stored side whatever the spelling of its group: whether it is a group, and its name.
pub(super) type Key<'a> = (bool, &'a str);

pub(super) fn key(stored: &str) -> Key<'_> {
    side_group(stored).map_or((false, stored), |g| (true, g))
}

/// `kerning`, whose pairs name the groups `from`, for a font whose glyphs are in the groups `to`:
/// each two of `glyphs`, the glyphs both fonts have, keep the value that applies to them. `None`
/// when that goes through more than [`MAX_REGROUPED_PAIRS`] pairs.
pub fn regrouped(kerning: &MasterKerning, from: &SideGroups<'_>, to: &SideGroups<'_>, glyphs: &[&str]) -> Option<Regrouped> {
    let firsts = Places::new(&from.first, &to.first, glyphs);
    let seconds = Places::new(&from.second, &to.second, glyphs);
    let stored: HashSet<(Key<'_>, Key<'_>)> =
        kerning.firsts.iter().flat_map(|f| f.seconds.iter().map(move |(second, _)| (key(&f.first), key(second)))).collect();
    let mut out: Vec<KernFirst> = Vec::with_capacity(kerning.firsts.len());
    let (mut flattened, mut seen) = (false, 0usize);
    for f in &kerning.firsts {
        let first = firsts.side(&f.first);
        let (names, split_first): (Vec<&str>, bool) = match &first {
            Sides::One(name) => (vec![name.as_str()], false),
            Sides::Glyphs(glyphs) => (glyphs.to_vec(), true),
        };
        flattened |= split_first && !f.seconds.is_empty();
        let sides: Vec<Sides<'_>> = f.seconds.iter().map(|(second, _)| seconds.side(second)).collect();
        for a in names {
            let mut pairs: Vec<(String, f64)> = Vec::with_capacity(f.seconds.len());
            for ((second, value), side) in f.seconds.iter().zip(&sides) {
                match side {
                    Sides::One(b) => {
                        seen = seen.saturating_add(1);
                        // What the glyph itself has with this side, or with the second glyph's
                        // group, applies before its group's pair.
                        let own = split_first && {
                            let group = side_group(second).is_none().then(|| from.second.get(second.as_str())).flatten();
                            stored.contains(&((false, a), key(second))) || group.is_some_and(|g| stored.contains(&((false, a), (true, *g))))
                        };
                        if !own {
                            pairs.push((b.clone(), *value));
                        }
                    }
                    Sides::Glyphs(members) => {
                        flattened = true;
                        seen = seen.saturating_add(members.len());
                        if seen > MAX_REGROUPED_PAIRS {
                            return None;
                        }
                        if split_first && stored.contains(&((false, a), key(second))) {
                            continue;
                        }
                        for b in members.iter().copied() {
                            let own = stored.contains(&(key(&f.first), (false, b))) || (split_first && stored.contains(&((false, a), (false, b))));
                            if !own {
                                pairs.push((b.to_string(), *value));
                            }
                        }
                    }
                }
            }
            if seen > MAX_REGROUPED_PAIRS {
                return None;
            }
            if !pairs.is_empty() {
                out.push(KernFirst { first: a.to_string(), seconds: pairs });
            }
        }
    }
    let entry = MasterKerning { master: kerning.master.clone(), firsts: out };
    let kerning = KernTable::new(vec![entry]).0.pop()?;
    Some(Regrouped { kerning, flattened })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_model::Font;

    use super::super::KernIndex;
    use super::*;

    const GLYPHS: [&str; 7] = ["A", "Aacute", "Adieresis", "V", "W", "Y", "T"];

    /// A font of [`GLYPHS`] with the groups each side of a left-to-right pair names, and pairs.
    fn font(first: &[(&str, &str)], second: &[(&str, &str)], pairs: &[(&str, &str, f64)]) -> Font {
        let mut f = Font::new("Groups");
        for name in GLYPHS {
            if f.glyph(name).is_none() {
                f.add_glyph(name, vec![], 500.0).unwrap();
            }
            let mut g = f.glyph_mut(name).unwrap();
            g.kern_groups.right = first.iter().find(|(g, _)| *g == name).map(|(_, group)| group.to_string());
            g.kern_groups.left = second.iter().find(|(g, _)| *g == name).map(|(_, group)| group.to_string());
        }
        for (a, b, value) in pairs {
            Arc::make_mut(&mut f.kerning).ltr.set("m01", a, b, *value);
        }
        f
    }

    fn values(f: &Font) -> Vec<(&'static str, &'static str, f64)> {
        let index = KernIndex::new(f);
        let value = |a: &str, b: &str| index.lookup(Direction::Ltr, "m01", a, b).unwrap().map_or(0.0, |p| p.value);
        GLYPHS.into_iter().flat_map(|a| GLYPHS.map(|b| (a, b, value(a, b)))).collect()
    }

    /// `from`'s pairs read with the groups of `to`.
    fn taken(from: &Font, to: &Font) -> (Font, bool) {
        let (own, theirs) = (SideGroups::of(from.glyphs.as_arcs(), Direction::Ltr), SideGroups::of(to.glyphs.as_arcs(), Direction::Ltr));
        let made = regrouped(&from.kerning.ltr.0[0], &own, &theirs, &GLYPHS).unwrap();
        let mut out = to.clone();
        Arc::make_mut(&mut out.kerning).ltr = KernTable(vec![made.kerning]);
        (out, made.flattened)
    }

    /// Pairs of every step of the lookup, so that each kind of exception meets each kind of group.
    fn kerned(first: &[(&str, &str)], second: &[(&str, &str)]) -> Font {
        let pairs = [
            ("@MMK_L_A", "@MMK_R_V", -50.0),
            ("@MMK_L_A", "W", -41.0),
            ("Aacute", "@MMK_R_V", -32.0),
            ("Adieresis", "V", -23.0),
            ("T", "@MMK_R_V", 14.0),
            ("@MMK_L_A", "T", -5.0),
            ("T", "Y", 0.0),
        ];
        font(first, second, &pairs)
    }

    #[test]
    fn every_two_glyphs_keep_their_value_whatever_the_groups_of_the_other_font() {
        let from = kerned(&[("A", "A"), ("Aacute", "A"), ("Adieresis", "A")], &[("V", "V"), ("W", "V"), ("Y", "V")]);
        let firsts: [&[(&str, &str)]; 6] = [
            &[("A", "A"), ("Aacute", "A"), ("Adieresis", "A")],
            &[("A", "round"), ("Aacute", "round"), ("Adieresis", "round")],
            &[("A", "A"), ("Aacute", "A")],
            &[("A", "A"), ("Aacute", "A"), ("Adieresis", "A"), ("T", "A")],
            &[("T", "A")],
            &[],
        ];
        let seconds: [&[(&str, &str)]; 5] =
            [&[("V", "V"), ("W", "V"), ("Y", "V")], &[("V", "A"), ("W", "A"), ("Y", "A")], &[("V", "V"), ("W", "W"), ("Y", "V")], &[("T", "V")], &[]];
        for (i, first) in firsts.iter().enumerate() {
            for (j, second) in seconds.iter().enumerate() {
                let (out, flattened) = taken(&from, &font(first, second, &[]));
                assert_eq!(values(&out), values(&from), "first {first:?}, second {second:?}");
                assert_eq!(flattened, i > 1 || j > 1, "first {first:?}, second {second:?}");
            }
        }
    }

    #[test]
    fn a_group_of_the_same_glyphs_takes_the_other_fonts_name() {
        let from = font(&[("A", "A"), ("Aacute", "A")], &[("V", "V")], &[("@MMK_L_A", "public.kern2.V", -50.0), ("@MMK_L_gone", "V", 3.0)]);
        let to = font(&[("A", "AA"), ("Aacute", "AA")], &[("V", "VV")], &[]);
        let (out, flattened) = taken(&from, &to);
        assert!(!flattened);
        assert_eq!(out.kerning.ltr.get("m01", "@MMK_L_AA", "public.kern2.VV"), Some(-50.0));
        assert_eq!(out.kerning.ltr.get("m01", "@MMK_L_gone", "V"), Some(3.0), "a group without glyphs stays as it is");
        // It may not come to apply to the glyphs of a group that has its name.
        let (out, _) = taken(&from, &font(&[("T", "gone")], &[("V", "V")], &[]));
        assert_eq!(values(&out), values(&from));
    }

    #[test]
    fn too_many_pairs_are_refused() {
        let names: Vec<String> = (0..1_100).map(|n| format!("g{n}")).collect();
        let glyphs: Vec<&str> = names.iter().map(String::as_str).collect();
        let all: HashMap<&str, &str> = glyphs.iter().map(|g| (*g, "all")).collect();
        let from = SideGroups { first: all.clone(), second: all };
        let kerning = MasterKerning {
            master: "m01".into(),
            firsts: vec![KernFirst { first: "@MMK_L_all".into(), seconds: vec![("@MMK_R_all".into(), -10.0)] }],
        };
        assert!(regrouped(&kerning, &from, &SideGroups::default(), &glyphs).is_none());
        assert!(regrouped(&kerning, &from, &from, &glyphs).is_some_and(|r| !r.flattened && r.kerning == kerning));
    }
}
