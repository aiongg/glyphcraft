//! A compiled `GPOS` with some of its lookups replaced, without compiling or packing the others again
//! ([`crate::live`]).
//!
//! The new table keeps the old one whole behind a lookup list of its own. Every lookup becomes an extension lookup,
//! whose 32-bit offsets reach a subtable anywhere in the table: a kept lookup's in the old table, a replaced one's
//! after it. The script and feature lists stay the old table's, so the lookups keep their numbers.

use std::collections::{HashMap, HashSet};

use glyphcraft_fea::{Anchor, GeneratedRules, GlyphId16, Metric, Value};
use read_fonts::collections::IntSet;
use write_fonts::tables::gpos::builders::{
    AnchorBuilder, CursivePosBuilder, MarkToBaseBuilder, MarkToLigBuilder, MarkToMarkBuilder, PairPosBuilder, ValueRecordBuilder,
};
use write_fonts::tables::layout::builders::Builder;
use write_fonts::tables::variations::ivs_builder::VariationStoreBuilder;
use write_fonts::validate::Validate;
use write_fonts::{FontWrite, dump_table};

/// Most lookups of a table that is taken apart.
const MAX_LOOKUPS: usize = 8_192;
/// Most subtables of all its lookups.
const MAX_SUBTABLES: usize = 32_768;
const EXTENSION: u16 = 9;
const USE_MARK_FILTERING_SET: u16 = 0x10;

/// One lookup of a table: its type, flags and mark filtering set, and where its subtables start.
#[derive(Clone, Debug)]
struct Kept {
    kind: u16,
    flag: u16,
    set: Option<u16>,
    subtables: Vec<usize>,
}

/// A compiled `GPOS` taken apart.
#[derive(Clone, Debug)]
pub(crate) struct Gpos {
    bytes: Vec<u8>,
    scripts: usize,
    features: usize,
    /// Zero when the table has no feature variations.
    variations: usize,
    lookups: Vec<Kept>,
}

/// The subtables of a replaced lookup, all of one type.
pub(crate) struct Subtables {
    kind: u16,
    tables: Vec<Vec<u8>>,
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    let pair = bytes.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes(pair.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_be_bytes(four.try_into().ok()?)).ok()
}

impl Gpos {
    /// `None` for a table this cannot read.
    pub fn new(bytes: &[u8]) -> Option<Gpos> {
        let at = |i: usize| short(bytes, i);
        let (scripts, features, list) = (usize::from(at(4)?), usize::from(at(6)?), usize::from(at(8)?));
        let variations = if at(2)? >= 1 { long(bytes, 10)? } else { 0 };
        let count = usize::from(at(list)?);
        if count > MAX_LOOKUPS {
            return None;
        }
        let mut lookups = Vec::with_capacity(count);
        let mut total = 0usize;
        for i in 0..count {
            let start = list + usize::from(at(list + 2 + 2 * i)?);
            let (mut kind, flag, tables) = (at(start)?, at(start + 2)?, usize::from(at(start + 4)?));
            total = total.saturating_add(tables);
            if total > MAX_SUBTABLES {
                return None;
            }
            let extension = kind == EXTENSION;
            let mut subtables = Vec::with_capacity(tables);
            for k in 0..tables {
                let mut place = start + usize::from(at(start + 6 + 2 * k)?);
                if extension {
                    kind = at(place + 2)?;
                    place = place.checked_add(long(bytes, place + 4)?)?;
                }
                subtables.push(place);
            }
            let set = if flag & USE_MARK_FILTERING_SET != 0 { Some(at(start + 6 + 2 * tables)?) } else { None };
            lookups.push(Kept { kind, flag, set, subtables });
        }
        Some(Gpos { bytes: bytes.to_vec(), scripts, features, variations, lookups })
    }

    /// The type of lookup `index`.
    pub fn kind(&self, index: usize) -> Option<u16> {
        self.lookups.get(index).map(|l| l.kind)
    }

    pub fn lookup_count(&self) -> usize {
        self.lookups.len()
    }

    /// The table with the lookups `slots` names holding only the rules in `made`. `None` when the lists do not fit
    /// their 16-bit offsets, or the made rules are of another type than their lookup.
    pub fn with(&self, slots: &HashSet<usize>, made: &HashMap<usize, Subtables>) -> Option<Vec<u8>> {
        let header = if self.variations > 0 { 14 } else { 10 };
        let list_len = 2 + 2 * self.lookups.len();
        let count_of = |i: usize, l: &Kept| if slots.contains(&i) { made.get(&i).map_or(0, |m| m.tables.len()) } else { l.subtables.len() };
        // Each lookup with its extension subtables behind it.
        let size_of = |count: usize, l: &Kept| (6 + 2 * count + if l.set.is_some() { 2 } else { 0 }, 8 * count);
        let mut starts = Vec::with_capacity(self.lookups.len());
        let mut end = list_len;
        for (i, l) in self.lookups.iter().enumerate() {
            starts.push(end);
            let (table, extensions) = size_of(count_of(i, l), l);
            end = end.checked_add(table)?.checked_add(extensions)?;
        }
        let old = (header + end).next_multiple_of(4);
        let mut out = Vec::with_capacity(old + self.bytes.len() + 4_096);
        let push = |out: &mut Vec<u8>, v: usize| -> Option<()> {
            out.extend_from_slice(&u16::try_from(v).ok()?.to_be_bytes());
            Some(())
        };
        let push_long = |out: &mut Vec<u8>, v: usize| -> Option<()> {
            out.extend_from_slice(&u32::try_from(v).ok()?.to_be_bytes());
            Some(())
        };
        push(&mut out, 1)?;
        push(&mut out, usize::from(self.variations > 0))?;
        push(&mut out, old.checked_add(self.scripts)?)?;
        push(&mut out, old.checked_add(self.features)?)?;
        push(&mut out, header)?;
        if self.variations > 0 {
            push_long(&mut out, old.checked_add(self.variations)?)?;
        }
        push(&mut out, self.lookups.len())?;
        for start in &starts {
            push(&mut out, *start)?;
        }
        // The made subtables go behind the old table.
        let mut tail: Vec<u8> = Vec::new();
        let tail_at = (old + self.bytes.len()).next_multiple_of(4);
        for (i, l) in self.lookups.iter().enumerate() {
            let mut places = Vec::new();
            if slots.contains(&i) {
                if let Some(m) = made.get(&i) {
                    if m.kind != l.kind {
                        return None;
                    }
                    for table in &m.tables {
                        places.push(tail_at.checked_add(tail.len())?);
                        tail.extend_from_slice(table);
                        while !tail.len().is_multiple_of(4) {
                            tail.push(0);
                        }
                    }
                }
            } else {
                for s in &l.subtables {
                    places.push(old.checked_add(*s)?);
                }
            }
            let (table, _) = size_of(places.len(), l);
            push(&mut out, usize::from(EXTENSION))?;
            push(&mut out, usize::from(l.flag))?;
            push(&mut out, places.len())?;
            for k in 0..places.len() {
                push(&mut out, table + 8 * k)?;
            }
            if let Some(set) = l.set {
                push(&mut out, usize::from(set))?;
            }
            for place in places {
                let here = out.len();
                push(&mut out, 1)?;
                push(&mut out, usize::from(l.kind))?;
                push_long(&mut out, place.checked_sub(here)?)?;
            }
        }
        out.resize(old, 0);
        out.extend_from_slice(&self.bytes);
        out.resize(tail_at, 0);
        out.extend_from_slice(&tail);
        Some(out)
    }
}

/// The lookup type `rules` make.
pub(crate) fn kind_of(rules: &GeneratedRules) -> u16 {
    match rules {
        GeneratedRules::Pair { .. } => 2,
        GeneratedRules::Cursive { .. } => 3,
        GeneratedRules::MarkToBase { .. } => 4,
        GeneratedRules::MarkToLigature { .. } => 5,
        GeneratedRules::MarkToMark { .. } => 6,
        GeneratedRules::Context { .. } => 8,
    }
}

fn value(v: &Value) -> ValueRecordBuilder {
    let mut out = ValueRecordBuilder::new();
    let get = |m: &Option<Metric>| m.as_ref().map(|m| m.default);
    if let Some(v) = get(&v.x_placement) {
        out = out.with_x_placement(v);
    }
    if let Some(v) = get(&v.y_placement) {
        out = out.with_y_placement(v);
    }
    if let Some(v) = get(&v.x_advance) {
        out = out.with_x_advance(v);
    }
    if let Some(v) = get(&v.y_advance) {
        out = out.with_y_advance(v);
    }
    out
}

fn anchor(a: &Anchor) -> AnchorBuilder {
    AnchorBuilder::new(a.x.default, a.y.default)
}

fn id(g: GlyphId16) -> write_fonts::types::GlyphId16 {
    write_fonts::types::GlyphId16::new(g.to_u16())
}

fn written<B, T>(builder: B) -> Option<Vec<Vec<u8>>>
where
    B: Builder<Output = Vec<T>>,
    T: FontWrite + Validate,
{
    builder.build(&mut VariationStoreBuilder::new(0)).iter().map(|t| dump_table(t).ok()).collect()
}

/// The subtables of one lookup from the lists of rules it holds, each with its anchor name. `None` when they are of
/// several types or cannot be written.
pub(crate) fn subtables(parts: &[(&str, GeneratedRules)]) -> Option<Subtables> {
    let kind = kind_of(&parts.first()?.1);
    if parts.iter().any(|(_, r)| kind_of(r) != kind) {
        return None;
    }
    let tables = match kind {
        2 => {
            let mut b = PairPosBuilder::default();
            let mut any = false;
            for (_, rules) in parts {
                let GeneratedRules::Pair { glyph_pairs, class_pairs } = rules else { continue };
                for p in glyph_pairs {
                    any = true;
                    b.insert_pair(id(p.left), value(&p.value), id(p.right), ValueRecordBuilder::default());
                }
                for p in class_pairs.iter().filter(|p| !p.left.is_empty() && !p.right.is_empty()) {
                    any = true;
                    let set = |list: &[GlyphId16]| list.iter().map(|g| id(*g)).collect::<IntSet<_>>();
                    b.insert_classes(set(&p.left), value(&p.value), set(&p.right), ValueRecordBuilder::default());
                }
            }
            if any { written(b)? } else { Vec::new() }
        }
        3 => {
            let mut b = CursivePosBuilder::default();
            for (_, rules) in parts {
                let GeneratedRules::Cursive { glyphs } = rules else { continue };
                for (gid, entry, exit) in glyphs {
                    b.insert(id(*gid), entry.as_ref().map(anchor), exit.as_ref().map(anchor));
                }
            }
            if b.is_empty() { Vec::new() } else { written(b)? }
        }
        4 => {
            let mut b = MarkToBaseBuilder::default();
            let mut classes = HashSet::new();
            for (class, rules) in parts {
                let GeneratedRules::MarkToBase { marks, .. } = rules else { continue };
                for (gid, a) in marks {
                    classes.insert(*class);
                    // A mark already in the lookup keeps its first anchor, as in the full build.
                    let _ = b.insert_mark(id(*gid), class, anchor(a));
                }
            }
            let mut any = false;
            for (class, rules) in parts.iter().filter(|(class, _)| classes.contains(class)) {
                let GeneratedRules::MarkToBase { bases, .. } = rules else { continue };
                for (gid, a) in bases {
                    any = true;
                    b.insert_base(id(*gid), class, anchor(a));
                }
            }
            if any { written(b)? } else { Vec::new() }
        }
        5 => {
            let mut b = MarkToLigBuilder::default();
            let mut classes = HashSet::new();
            for (class, rules) in parts {
                let GeneratedRules::MarkToLigature { marks, .. } = rules else { continue };
                for (gid, a) in marks {
                    classes.insert(*class);
                    // A mark already in the lookup keeps its first anchor, as in the full build.
                    let _ = b.insert_mark(id(*gid), class, anchor(a));
                }
            }
            let mut any = false;
            for (class, rules) in parts.iter().filter(|(class, _)| classes.contains(class)) {
                let GeneratedRules::MarkToLigature { ligatures, .. } = rules else { continue };
                for (gid, slots) in ligatures {
                    any = true;
                    b.insert_ligature(id(*gid), class, slots.iter().map(|a| a.as_ref().map(anchor)).collect());
                }
            }
            if any { written(b)? } else { Vec::new() }
        }
        _ => {
            let mut b = MarkToMarkBuilder::default();
            let mut classes = HashSet::new();
            for (class, rules) in parts {
                let GeneratedRules::MarkToMark { marks, .. } = rules else { continue };
                for (gid, a) in marks {
                    classes.insert(*class);
                    let _ = b.insert_mark1(id(*gid), class, anchor(a));
                }
            }
            let mut any = false;
            for (class, rules) in parts.iter().filter(|(class, _)| classes.contains(class)) {
                let GeneratedRules::MarkToMark { bases, .. } = rules else { continue };
                for (gid, a) in bases {
                    any = true;
                    b.insert_mark2(id(*gid), class, anchor(a));
                }
            }
            if any { written(b)? } else { Vec::new() }
        }
    };
    Some(Subtables { kind, tables })
}

#[cfg(test)]
mod tests {
    // Tests may index and panic, unlike shipped code (AGENTS.md › Never crash).
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use glyphcraft_fea::GlyphPair;

    use super::*;

    fn pairs(right: u16, amount: i16) -> GeneratedRules {
        let value = Value { x_advance: Some(Metric::fixed(amount)), ..Value::default() };
        GeneratedRules::Pair {
            glyph_pairs: vec![GlyphPair { left: GlyphId16::new(1), right: GlyphId16::new(right), value }],
            class_pairs: Vec::new(),
        }
    }

    /// A table without scripts and features whose lookups hold `rules`.
    fn table(rules: &[GeneratedRules]) -> Vec<u8> {
        use write_fonts::tables::layout::{FeatureList, ScriptList};
        let empty = write_fonts::tables::gpos::Gpos::new(
            ScriptList::default(),
            FeatureList::default(),
            write_fonts::tables::gpos::PositionLookupList::new(Vec::new()),
        );
        let mut bare = Gpos::new(&dump_table(&empty).unwrap()).unwrap();
        bare.lookups = rules.iter().map(|r| Kept { kind: kind_of(r), flag: 8, set: None, subtables: Vec::new() }).collect();
        let made = rules.iter().enumerate().map(|(i, r)| (i, subtables(&[("", r.clone())]).unwrap())).collect();
        bare.with(&(0..rules.len()).collect(), &made).unwrap()
    }

    /// Replacing the second of three lookups leaves the others' rules and flags as they were, a second time too.
    #[test]
    fn a_replaced_lookup_leaves_the_others_as_they_were() {
        let old = table(&[pairs(2, -10), pairs(3, -20), pairs(4, -30)]);
        let gpos = Gpos::new(&old).unwrap();
        let made = HashMap::from([(1, subtables(&[("", pairs(3, -99))]).unwrap())]);
        let new = Gpos::new(&gpos.with(&HashSet::from([1]), &made).unwrap()).unwrap();
        let again = Gpos::new(&new.with(&HashSet::from([1]), &HashMap::new()).unwrap()).unwrap();
        // The 24 bytes of a subtable with one pair: its head, the coverage, and the pair with its value.
        let bytes_of = |g: &Gpos, i: usize| g.lookups[i].subtables.iter().map(|s| g.bytes[*s..*s + 24].to_vec()).collect::<Vec<_>>();
        for i in [0, 2] {
            assert_eq!(bytes_of(&new, i), bytes_of(&gpos, i));
            assert_eq!(bytes_of(&again, i), bytes_of(&gpos, i));
        }
        assert_ne!(bytes_of(&new, 1), bytes_of(&gpos, 1));
        assert!(again.lookups[1].subtables.is_empty());
        assert!(new.lookups.iter().all(|l| l.kind == 2 && l.flag == 8));
        read_fonts::tables::gpos::Gpos::read(read_fonts::FontData::new(&gpos.with(&HashSet::from([1]), &made).unwrap())).unwrap();
    }

    use read_fonts::FontRead as _;
}
