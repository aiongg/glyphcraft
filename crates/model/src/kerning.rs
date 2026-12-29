//! Kerning: pair values per master, in three directions, and version 4's contextual kerning.
//!
//! Sides are kept as the source spells them: a glyph name, or a group with the source's prefix
//! (`@MMK_L_A`, `@MMK_R_V` in the reference's format, where the right-to-left table swaps the two
//! prefixes). [`side_group`] reads a side either way. Tables keep the order they were read in at
//! every level, because the reference's files keep kerning in the order it was made, not sorted.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kerning {
    #[serde(default, skip_serializing_if = "KernTable::is_empty")]
    pub ltr: KernTable,
    #[serde(default, skip_serializing_if = "KernTable::is_empty")]
    pub rtl: KernTable,
    #[serde(default, skip_serializing_if = "KernTable::is_empty")]
    pub vertical: KernTable,
    /// Contextual kerning (`.glyphs` version 4 `kerningContext`), in file order. The app reads and
    /// writes the form [`KernPattern`] parses; a context in any other form is kept as stored and
    /// not applied.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context: Vec<KernContext>,
}

impl Kerning {
    pub fn is_empty(&self) -> bool {
        self.ltr.is_empty() && self.rtl.is_empty() && self.vertical.is_empty() && self.context.is_empty()
    }

    /// The contexts that are applied, in the text line and in exported fonts alike: those in the form [`KernPattern`]
    /// parses, the first [`MAX_KERN_CONTEXTS`] of them.
    pub fn applied_contexts(&self) -> impl Iterator<Item = (&KernContext, KernPattern<'_>)> {
        self.readable_contexts().take(MAX_KERN_CONTEXTS)
    }

    /// The contexts [`Self::applied_contexts`] leaves out because the font has too many.
    pub fn contexts_past_the_limit(&self) -> impl Iterator<Item = &KernContext> {
        self.readable_contexts().skip(MAX_KERN_CONTEXTS).map(|(c, _)| c)
    }

    /// Adds the contextual kerning that `from` has in its master `master`, as that of the master `to`.
    pub fn add_contexts(&mut self, from: &Kerning, master: &str, to: &str) {
        if from.context.is_empty() {
            return;
        }
        let mut at: HashMap<String, usize> = HashMap::new();
        for (i, c) in self.context.iter().enumerate() {
            at.entry(c.context.clone()).or_insert(i);
        }
        for c in &from.context {
            let Some(value) = c.value(master).map(|v| (to.to_string(), v)) else { continue };
            match at.get(&c.context).and_then(|i| self.context.get_mut(*i)) {
                Some(known) if known.value(to).is_some() => {}
                Some(known) => known.values.push(value),
                None => {
                    at.insert(c.context.clone(), self.context.len());
                    self.context.push(KernContext { context: c.context.clone(), values: vec![value] });
                }
            }
        }
    }

    /// Takes the masters that `gone` picks out of the contextual kerning, and the contexts that only they had.
    pub fn drop_context_masters(&mut self, gone: impl Fn(&str) -> bool) {
        self.context.retain_mut(|c| {
            let had = c.values.len();
            c.values.retain(|(master, _)| !gone(master));
            had == c.values.len() || !c.values.is_empty()
        });
    }

    fn readable_contexts(&self) -> impl Iterator<Item = (&KernContext, KernPattern<'_>)> {
        self.context.iter().filter_map(|c| Some((c, KernPattern::parse(&c.context)?)))
    }
}

/// Most contexts of a font that are applied, and that commands let a font have.
pub const MAX_KERN_CONTEXTS: usize = 2_000;

/// One kerning context and its value in each master that has one, in file order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KernContext {
    /// The context as the file spells it.
    pub context: String,
    /// Master id → value.
    pub values: Vec<(String, f64)>,
}

impl KernContext {
    pub fn value(&self, master: &str) -> Option<f64> {
        self.values.iter().find(|(m, _)| m == master).map(|(_, v)| *v)
    }
}

/// Stands before a [`KernPattern`] of right-to-left text.
const RIGHT_TO_LEFT: char = '<';
/// Most glyphs before the pair, and most after it, in a [`KernPattern`].
pub const MAX_CONTEXT_LETTERS: usize = 64;

/// A kerning context as the app writes it: glyph names separated by spaces, with `|` around the
/// pair. `A V | T` is the pair A V where T follows, `x | A V | T` the same where x also stands
/// before it, and `x | A V |` the pair after x. A side of the pair can be a kerning group as
/// left-to-right pairs store it (`@MMK_L_A @MMK_R_V`). `<` in front (`< alef lamed | he`) says that the text reads from
/// right to left; its groups are those of right-to-left pairs (`@MMK_R_alef @MMK_L_lamed`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KernPattern<'a> {
    pub right_to_left: bool,
    /// The glyphs before the pair, in reading order.
    pub before: Vec<&'a str>,
    pub first: &'a str,
    pub second: &'a str,
    /// The glyphs after the pair, in reading order.
    pub after: Vec<&'a str>,
}

impl<'a> KernPattern<'a> {
    /// `None` for a context in another form, one without a glyph beside the pair, and one with
    /// more than [`MAX_CONTEXT_LETTERS`] on a side.
    pub fn parse(context: &'a str) -> Option<Self> {
        let (right_to_left, context) = match context.trim_start().strip_prefix(RIGHT_TO_LEFT).filter(|rest| rest.starts_with(char::is_whitespace)) {
            Some(rest) => (true, rest),
            None => (false, context),
        };
        let mut parts = context.split('|');
        let (one, two, three) = (parts.next()?, parts.next()?, parts.next());
        if parts.next().is_some() {
            return None;
        }
        let (before, pair, after) = match three {
            Some(after) => (one, two, after),
            None => ("", one, two),
        };
        let mut sides = pair.split_whitespace();
        let (first, second) = (sides.next()?, sides.next()?);
        let is_side = |side: &str, groups: [&str; 2]| {
            let is_glyph = !side.starts_with('@') && side_group(side).is_none();
            is_glyph || groups.iter().any(|g| side.strip_prefix(g).is_some_and(|name| !name.is_empty()))
        };
        let (right, left) = (["@MMK_L_", "public.kern1."], ["@MMK_R_", "public.kern2."]);
        let [of_first, of_second] = if right_to_left { [left, right] } else { [right, left] };
        if sides.next().is_some() || !is_side(first, of_first) || !is_side(second, of_second) {
            return None;
        }
        let letters = |text: &'a str| -> Option<Vec<&'a str>> {
            let names: Vec<&str> = text.split_whitespace().take(MAX_CONTEXT_LETTERS + 1).collect();
            (names.len() <= MAX_CONTEXT_LETTERS && !names.iter().any(|n| n.starts_with('@'))).then_some(names)
        };
        let (before, after) = (letters(before)?, letters(after)?);
        // A bar without letters behind it is only there for the letters before the pair.
        if before.is_empty() && (after.is_empty() || three.is_some()) {
            return None;
        }
        Some(Self { right_to_left, before, first, second, after })
    }

    /// The context with other glyph names, `new` giving those that change. `None` when one of them cannot stand in a
    /// context (it holds a space or a `|`, or starts like a group).
    pub fn renamed<'n>(&self, new: &dyn Fn(&str) -> Option<&'n str>) -> Option<String>
    where
        'a: 'n,
    {
        let name = |old: &&'a str| -> &'n str { if side_group(old).is_some() { *old } else { new(old).unwrap_or(*old) } };
        let list = |names: &[&'a str]| names.iter().map(name).collect::<Vec<&'n str>>();
        let out = KernPattern {
            right_to_left: self.right_to_left,
            before: list(&self.before),
            first: name(&self.first),
            second: name(&self.second),
            after: list(&self.after),
        };
        let text = out.to_string();
        (KernPattern::parse(&text).as_ref() == Some(&out)).then_some(text)
    }

    /// The glyphs the context names besides the pair.
    pub fn letters(&self) -> usize {
        self.before.len().saturating_add(self.after.len())
    }

    /// Whether `other`'s letters stand wherever this context's do, so that a longer context of a pair applies in place
    /// of a shorter one. The pair is not compared.
    pub fn holds_letters_of(&self, other: &KernPattern<'_>) -> bool {
        self.right_to_left == other.right_to_left && self.before.ends_with(&other.before) && self.after.starts_with(&other.after)
    }

    /// Every glyph name of the context, those of the pair without its groups.
    pub fn glyphs(&self) -> impl Iterator<Item = &'a str> + '_ {
        let sides = [self.first, self.second].into_iter().filter(|s| side_group(s).is_none());
        self.before.iter().copied().chain(sides).chain(self.after.iter().copied())
    }
}

impl std::fmt::Display for KernPattern<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.right_to_left {
            write!(f, "{RIGHT_TO_LEFT} ")?;
        }
        if !self.before.is_empty() {
            write!(f, "{} | ", self.before.join(" "))?;
        }
        write!(f, "{} {} |", self.first, self.second)?;
        if !self.after.is_empty() {
            write!(f, " {}", self.after.join(" "))?;
        }
        Ok(())
    }
}

/// One direction's pairs, per master, in source order. A table holds at most one entry per
/// master: files can repeat a master, so every loader builds its table with [`KernTable::new`],
/// and deserializing merges the same way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "RawKernTable")]
pub struct KernTable(pub Vec<MasterKerning>);

/// [`KernTable`]'s stored form, before its entries are merged.
#[derive(Deserialize)]
struct RawKernTable(Vec<MasterKerning>);

impl From<RawKernTable> for KernTable {
    fn from(raw: RawKernTable) -> Self {
        KernTable::new(raw.0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MasterKerning {
    pub master: String,
    pub firsts: Vec<KernFirst>,
}

/// The pairs that start with one side.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KernFirst {
    pub first: String,
    pub seconds: Vec<(String, f64)>,
}

/// One change for [`KernTable::apply`]: the pair in stored spelling, and its new value, or `None` to
/// remove it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KernWrite<'a> {
    pub master: &'a str,
    pub first: &'a str,
    pub second: &'a str,
    pub value: Option<f64>,
}

/// The place of each name in a list; of a name listed twice, the first.
fn places<'a>(names: impl Iterator<Item = &'a str>) -> HashMap<String, usize> {
    let mut at = HashMap::new();
    for (i, name) in names.enumerate() {
        at.entry(name.to_string()).or_insert(i);
    }
    at
}

impl KernTable {
    /// A table from entries as a file stores them, with each master's later entries merged into
    /// its first: first sides keep the order they first appear in, and a first side met again
    /// appends its pairs to the earlier one's. A pair stored twice keeps its first copy, the one
    /// a lookup found before the merge.
    pub fn new(entries: Vec<MasterKerning>) -> Self {
        let mut out: Vec<MasterKerning> = Vec::with_capacity(entries.len());
        let mut masters: HashMap<String, usize> = HashMap::new();
        // Per master: first side → its index and the second sides it holds.
        let mut firsts: Vec<HashMap<String, (usize, HashSet<String>)>> = Vec::with_capacity(entries.len());
        for m in entries {
            let mi = match masters.get(&m.master) {
                Some(i) => *i,
                None => {
                    masters.insert(m.master.clone(), out.len());
                    out.push(MasterKerning { master: m.master, firsts: Vec::new() });
                    firsts.push(HashMap::new());
                    out.len() - 1
                }
            };
            let (Some(target), Some(at)) = (out.get_mut(mi), firsts.get_mut(mi)) else { continue };
            for f in m.firsts {
                let (index, seen) = at.entry(f.first.clone()).or_insert_with(|| {
                    target.firsts.push(KernFirst { first: f.first.clone(), seconds: Vec::new() });
                    (target.firsts.len() - 1, HashSet::new())
                });
                let Some(kept) = target.firsts.get_mut(*index) else { continue };
                kept.seconds.extend(f.seconds.into_iter().filter(|(second, _)| seen.insert(second.clone())));
            }
        }
        KernTable(out)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Number of pairs over all masters.
    pub fn pair_count(&self) -> usize {
        self.0.iter().flat_map(|m| &m.firsts).map(|f| f.seconds.len()).sum()
    }

    pub fn get(&self, master: &str, first: &str, second: &str) -> Option<f64> {
        let m = self.0.iter().find(|m| m.master == master)?;
        let f = m.firsts.iter().find(|f| f.first == first)?;
        f.seconds.iter().find(|(s, _)| s == second).map(|(_, v)| *v)
    }

    /// Sets a pair, appending the master, first side or pair where they are new.
    pub fn set(&mut self, master: &str, first: &str, second: &str, value: f64) {
        let mi = match self.0.iter().position(|m| m.master == master) {
            Some(i) => i,
            None => {
                self.0.push(MasterKerning { master: master.to_string(), firsts: Vec::new() });
                self.0.len() - 1
            }
        };
        let Some(m) = self.0.get_mut(mi) else { return };
        let fi = match m.firsts.iter().position(|f| f.first == first) {
            Some(i) => i,
            None => {
                m.firsts.push(KernFirst { first: first.to_string(), seconds: Vec::new() });
                m.firsts.len() - 1
            }
        };
        let Some(f) = m.firsts.get_mut(fi) else { return };
        match f.seconds.iter_mut().find(|(s, _)| s == second) {
            Some(slot) => slot.1 = value,
            None => f.seconds.push((second.to_string(), value)),
        }
    }

    /// Removes a pair; empty first sides and masters are removed with it.
    pub fn remove(&mut self, master: &str, first: &str, second: &str) -> Option<f64> {
        let mi = self.0.iter().position(|m| m.master == master)?;
        let m = self.0.get_mut(mi)?;
        let fi = m.firsts.iter().position(|f| f.first == first)?;
        let f = m.firsts.get_mut(fi)?;
        let si = f.seconds.iter().position(|(s, _)| s == second)?;
        let (_, value) = f.seconds.remove(si);
        if f.seconds.is_empty() {
            m.firsts.remove(fi);
        }
        if m.firsts.is_empty() {
            self.0.remove(mi);
        }
        Some(value)
    }

    /// Makes many changes at once, with the result [`KernTable::set`] and [`KernTable::remove`]
    /// give when called for each in turn. Those two search the table for every pair; this reads the
    /// parts the changes touch once, so its time grows with the table plus the changes.
    pub fn apply<'a>(&mut self, writes: impl IntoIterator<Item = KernWrite<'a>>) {
        let mut masters = places(self.0.iter().map(|m| m.master.as_str()));
        // Per master touched, its first sides; per first side touched, its second sides.
        let mut firsts: HashMap<usize, HashMap<String, usize>> = HashMap::new();
        let mut seconds: HashMap<(usize, usize), HashMap<String, usize>> = HashMap::new();
        // Removed pairs keep their place until the end, so that the places above stay right.
        let mut gone: HashMap<usize, HashMap<usize, HashSet<usize>>> = HashMap::new();
        for w in writes {
            let mi = match masters.get(w.master) {
                Some(i) => *i,
                None if w.value.is_none() => continue,
                None => {
                    masters.insert(w.master.to_string(), self.0.len());
                    self.0.push(MasterKerning { master: w.master.to_string(), firsts: Vec::new() });
                    self.0.len() - 1
                }
            };
            let Some(m) = self.0.get_mut(mi) else { continue };
            let first_at = firsts.entry(mi).or_insert_with(|| places(m.firsts.iter().map(|f| f.first.as_str())));
            let fi = match first_at.get(w.first) {
                Some(i) => *i,
                None if w.value.is_none() => continue,
                None => {
                    first_at.insert(w.first.to_string(), m.firsts.len());
                    m.firsts.push(KernFirst { first: w.first.to_string(), seconds: Vec::new() });
                    m.firsts.len() - 1
                }
            };
            let Some(f) = m.firsts.get_mut(fi) else { continue };
            let second_at = seconds.entry((mi, fi)).or_insert_with(|| places(f.seconds.iter().map(|(s, _)| s.as_str())));
            match (w.value, second_at.get(w.second).copied()) {
                (Some(value), Some(si)) => {
                    if let Some(slot) = f.seconds.get_mut(si) {
                        slot.1 = value;
                    }
                }
                (Some(value), None) => {
                    second_at.insert(w.second.to_string(), f.seconds.len());
                    f.seconds.push((w.second.to_string(), value));
                }
                (None, Some(si)) => {
                    second_at.remove(w.second);
                    gone.entry(mi).or_default().entry(fi).or_default().insert(si);
                    // An emptied side or master is gone too: a later pair of it starts a new one at the end.
                    if second_at.is_empty() {
                        first_at.remove(w.first);
                        if first_at.is_empty() {
                            masters.remove(w.master);
                        }
                    }
                }
                (None, None) => {}
            }
        }
        if gone.is_empty() {
            return;
        }
        let mut emptied: HashSet<usize> = HashSet::new();
        for (mi, sides) in &gone {
            let Some(m) = self.0.get_mut(*mi) else { continue };
            for (fi, pairs) in sides {
                let Some(f) = m.firsts.get_mut(*fi) else { continue };
                let mut at = 0usize..;
                f.seconds.retain(|_| at.next().is_none_or(|i| !pairs.contains(&i)));
            }
            let mut at = 0usize..;
            m.firsts.retain(|f| at.next().is_none_or(|i| !(f.seconds.is_empty() && sides.contains_key(&i))));
            if m.firsts.is_empty() {
                emptied.insert(*mi);
            }
        }
        let mut at = 0usize..;
        self.0.retain(|_| at.next().is_none_or(|i| !emptied.contains(&i)));
    }
}

/// The group a kerning side names, if it is a group: the reference writes `@MMK_L_` before the
/// group name of a left side and `@MMK_R_` before a right side's (top and bottom: `@MMK_T_`,
/// `@MMK_B_`); a UFO writes `public.kern1.` before a first side's group and `public.kern2.` before
/// a second side's.
pub fn side_group(side: &str) -> Option<&str> {
    ["@MMK_L_", "@MMK_R_", "@MMK_T_", "@MMK_B_", "public.kern1.", "public.kern2."].iter().find_map(|p| side.strip_prefix(p))
}

/// A kerning side as the reference's format spells it: a UFO group (`public.kern1.A`,
/// `public.kern2.O`) becomes `@MMK_L_A`, `@MMK_R_O`; anything else is kept.
pub fn glyphs_side(side: &str) -> std::borrow::Cow<'_, str> {
    if let Some(g) = side.strip_prefix("public.kern1.") {
        format!("@MMK_L_{g}").into()
    } else if let Some(g) = side.strip_prefix("public.kern2.") {
        format!("@MMK_R_{g}").into()
    } else {
        side.into()
    }
}

/// A kerning side as a UFO spells it: `@MMK_L_A` becomes `public.kern1.A` and `@MMK_R_O`
/// `public.kern2.O`; anything else is kept.
pub fn ufo_side(side: &str) -> std::borrow::Cow<'_, str> {
    if let Some(g) = side.strip_prefix("@MMK_L_") {
        format!("public.kern1.{g}").into()
    } else if let Some(g) = side.strip_prefix("@MMK_R_") {
        format!("public.kern2.{g}").into()
    } else {
        side.into()
    }
}

/// A glyph's kerning groups: the group it belongs to on each side.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KernGroups {
    /// The group for pairs where this glyph is on the right (its left side faces the pair).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<String>,
    /// The group for pairs where this glyph is on the left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<String>,
}

impl KernGroups {
    pub fn is_empty(&self) -> bool {
        self.left.is_none() && self.right.is_none() && self.top.is_none() && self.bottom.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_are_set_found_and_removed_in_order() {
        let mut t = KernTable::default();
        t.set("m01", "@MMK_L_A", "@MMK_R_V", -50.0);
        t.set("m01", "@MMK_L_A", "T", -30.0);
        t.set("m01", "@MMK_L_A", "@MMK_R_V", -60.0);
        t.set("m02", "F", "a", -10.0);
        assert_eq!(t.get("m01", "@MMK_L_A", "@MMK_R_V"), Some(-60.0));
        assert_eq!(t.pair_count(), 3);
        let seconds: Vec<&str> = t.0[0].firsts[0].seconds.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(seconds, ["@MMK_R_V", "T"], "insertion order is kept");
        assert_eq!(t.remove("m02", "F", "a"), Some(-10.0));
        assert_eq!(t.0.len(), 1, "an emptied master is removed");
        assert_eq!(t.remove("m02", "F", "a"), None);
    }

    #[test]
    fn many_changes_at_once_do_what_they_do_one_by_one() {
        let mut start = KernTable::default();
        for (m, a, b, v) in [("m01", "A", "V", -50.0), ("m01", "A", "W", -40.0), ("m01", "T", "o", -70.0), ("m02", "A", "V", -10.0)] {
            start.set(m, a, b, v);
        }
        // A fixed sequence over few names: values change, pairs, sides and masters empty and come back.
        let mut seed = 7u32;
        let mut pick = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) as usize % n
        };
        let (masters, sides) = (["m01", "m02", "m03"], ["A", "T", "@MMK_L_A", "V"]);
        for round in 0..200 {
            let writes: Vec<KernWrite<'_>> = (0..round % 40)
                .map(|i| KernWrite {
                    master: masters[pick(3)],
                    first: sides[pick(4)],
                    second: sides[pick(4)],
                    value: (pick(5) < 2).then_some(-f64::from(i) - 1.0),
                })
                .collect();
            let (mut one_by_one, mut at_once) = (start.clone(), start.clone());
            for w in &writes {
                match w.value {
                    Some(v) => one_by_one.set(w.master, w.first, w.second, v),
                    None => {
                        one_by_one.remove(w.master, w.first, w.second);
                    }
                }
            }
            at_once.apply(writes.iter().copied());
            assert_eq!(at_once, one_by_one, "round {round}: {writes:?}");
        }
    }

    /// Pair by pair, each half would compare tens of billions of names.
    #[test]
    fn many_changes_do_not_search_the_table_for_each() {
        const N: usize = 200_000;
        let names: Vec<String> = (0..N).map(|i| format!("glyph{i:06}")).collect();
        let write = |first, second, value| KernWrite { master: "m01", first, second, value };
        let mut t = KernTable::default();
        t.apply(names.iter().map(|n| write("A", n.as_str(), Some(-10.0))).chain(names.iter().map(|n| write(n.as_str(), "V", Some(-20.0)))));
        assert_eq!(t.pair_count(), 2 * N);
        // From the last to the first, so that a search from the start is at its longest.
        t.apply(names.iter().rev().flat_map(|n| [write("A", n.as_str(), None), write(n.as_str(), "V", None)]));
        assert!(t.is_empty());
    }

    #[test]
    fn a_master_stored_twice_becomes_one_entry_in_stored_order() {
        let first = |name: &str, seconds: &[(&str, f64)]| KernFirst {
            first: name.into(),
            seconds: seconds.iter().map(|(s, v)| (s.to_string(), *v)).collect(),
        };
        let entries = vec![
            MasterKerning { master: "m01".into(), firsts: vec![first("A", &[("V", -50.0)]), first("T", &[("o", -70.0)])] },
            MasterKerning { master: "m02".into(), firsts: vec![first("A", &[("V", -10.0)])] },
            MasterKerning { master: "m01".into(), firsts: vec![first("F", &[("a", -20.0)]), first("A", &[("V", -99.0), ("W", -40.0)])] },
        ];
        let json = serde_json::to_string(&KernTable(entries.clone())).unwrap();
        let mut t = KernTable::new(entries);
        assert_eq!(serde_json::from_str::<KernTable>(&json).unwrap(), t, "deserializing merges too");
        let masters: Vec<&str> = t.0.iter().map(|m| m.master.as_str()).collect();
        assert_eq!(masters, ["m01", "m02"]);
        let m01: Vec<(&str, &str, f64)> =
            t.0[0].firsts.iter().flat_map(|f| f.seconds.iter().map(|(s, v)| (f.first.as_str(), s.as_str(), *v))).collect();
        assert_eq!(m01, [("A", "V", -50.0), ("A", "W", -40.0), ("T", "o", -70.0), ("F", "a", -20.0)], "a pair stored twice keeps its first copy");
        assert_eq!(t.get("m01", "A", "V"), Some(-50.0));
        assert_eq!(t.get("m01", "A", "W"), Some(-40.0));
        assert_eq!(t.get("m01", "F", "a"), Some(-20.0));
        t.set("m01", "F", "a", -25.0);
        assert_eq!(t.0.len(), 2, "setting a pair of the later entry adds no entry");
        assert_eq!(t.remove("m01", "F", "a"), Some(-25.0));
        assert_eq!(t.get("m01", "F", "a"), None);
    }

    #[test]
    fn sides_are_spelled_per_format() {
        assert_eq!(ufo_side("@MMK_L_A"), "public.kern1.A");
        assert_eq!(ufo_side("@MMK_R_O"), "public.kern2.O");
        assert_eq!(glyphs_side("public.kern1.A"), "@MMK_L_A");
        assert_eq!(glyphs_side(&ufo_side("@MMK_R_O")), "@MMK_R_O");
        assert_eq!(ufo_side("T"), "T");
    }

    #[test]
    fn group_sides_are_recognised() {
        assert_eq!(side_group("@MMK_L_A"), Some("A"));
        assert_eq!(side_group("@MMK_R_round"), Some("round"));
        assert_eq!(side_group("public.kern2.O"), Some("O"));
        assert_eq!(side_group("A"), None);
    }
}
