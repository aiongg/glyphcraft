//! The contextual kerning of an instance ([`KernPattern`]).
//!
//! A context has the masters' values interpolated. A master without it counts with what its text line shows
//! between the pair beside the context's letters: the value of its context that the app picks among those that
//! fit there and whose sides hold the pair (the most letters, then the order of the pair lookup, then the
//! stored order), else its ordinary kerning, else zero.
//!
//! In such a master single glyphs of the context's groups can have values of their own, by a context or a pair
//! that names them. Where that gives them another value in the instance, the instance has a context with the
//! same letters for the glyph beside that of its group.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};

use glyphcraft_model::{Font, KernContext, KernPattern, MAX_KERN_CONTEXTS, glyphs_side, side_group};

use super::{Groups, PairDirection, side_groups, weighted};

/// Most steps (pairs and glyph pairs looked at) in search of glyphs with values of their own. Past it glyphs have
/// the value of their group.
const MAX_STEPS: usize = 20_000_000;

struct Read<'a> {
    stored: &'a KernContext,
    pattern: KernPattern<'a>,
    /// The pair in the reference's spelling.
    first: String,
    second: String,
}

/// A weighted master's kerning of one direction.
struct Shown<'a> {
    id: &'a str,
    groups: Groups,
    /// First side → second side → value.
    pairs: HashMap<String, HashMap<String, f64>>,
}

impl<'a> Shown<'a> {
    fn new(font: &Font, id: &'a str, direction: PairDirection) -> Self {
        let groups = side_groups(font, font.masters.iter().find(|m| m.id == id), direction);
        let mut pairs: HashMap<String, HashMap<String, f64>> = HashMap::new();
        let table = if direction == PairDirection::RightToLeft { &font.kerning.rtl } else { &font.kerning.ltr };
        for f in table.0.iter().filter(|m| m.master == id).flat_map(|m| &m.firsts) {
            let seconds = pairs.entry(glyphs_side(&f.first).into_owned()).or_default();
            seconds.extend(f.seconds.iter().map(|(second, v)| (glyphs_side(second).into_owned(), *v)));
        }
        Self { id, groups, pairs }
    }

    /// What the master shows between two sides, a glyph or a whole group each, beside the letters where the contexts
    /// `fitting` apply, the one that goes first first.
    fn value(&self, fitting: &[&Read<'_>], first: &str, second: &str) -> f64 {
        let (its_first, its_second) = (self.groups.first.get(first).map(String::as_str), self.groups.second.get(second).map(String::as_str));
        let holds = |side: &str, name: &str, group: Option<&str>| side == name || Some(side) == group;
        let mut context = fitting.iter().filter(|r| holds(&r.first, first, its_first) && holds(&r.second, second, its_second));
        let pair = |a: Option<&str>, b: Option<&str>| self.pairs.get(a?)?.get(b?).copied();
        context
            .find_map(|r| r.stored.value(self.id))
            .or_else(|| pair(Some(first), Some(second)))
            .or_else(|| pair(Some(first), its_second))
            .or_else(|| pair(its_first, Some(second)))
            .or_else(|| pair(its_first, its_second))
            .unwrap_or(0.0)
    }
}

/// First sides' group → its glyphs.
type Members<'a> = HashMap<&'a str, Vec<&'a str>>;

/// The contexts of `font` in an instance of the masters `sources` with their weights, stored for `target` as `stored`
/// writes a value. `masters` are those with a weight. A context in a form the app does not read, or past the ones it
/// applies, counts as zero in a master without it.
pub(super) fn interpolated(
    font: &Font,
    sources: &[(String, f64)],
    masters: &[(&str, f64)],
    target: &str,
    stored: &dyn Fn(f64) -> f64,
) -> Vec<KernContext> {
    let contexts = &font.kerning.context;
    let is_in_instance = |c: &KernContext| masters.iter().any(|(id, _)| c.value(id).is_some());
    let made = |text: String, value: f64| KernContext { context: text, values: vec![(target.to_string(), stored(value))] };
    let mut values: HashMap<&str, Option<f64>> = HashMap::new();
    let mut own: Vec<KernContext> = Vec::new();
    let mut named: HashSet<String> = HashSet::new();
    let mut steps = 0usize;
    let readable = font.kerning.applied_contexts().filter(|(c, _)| is_in_instance(c)).count();
    for (right_to_left, direction) in [(false, PairDirection::LeftToRight), (true, PairDirection::RightToLeft)] {
        let mut read: Vec<Read> = font
            .kerning
            .applied_contexts()
            .filter(|(c, p)| p.right_to_left == right_to_left && is_in_instance(c))
            .map(|(stored, pattern)| Read {
                first: glyphs_side(pattern.first).into_owned(),
                second: glyphs_side(pattern.second).into_owned(),
                stored,
                pattern,
            })
            .collect();
        read.sort_by_key(|r| (Reverse(r.pattern.letters()), side_group(&r.first).is_some(), side_group(&r.second).is_some()));
        let mut shown: HashMap<&str, Shown> = HashMap::new();
        if read.is_empty() {
            continue;
        }
        for (id, _) in masters {
            shown.entry(*id).or_insert_with(|| Shown::new(font, id, direction));
        }
        let groups = side_groups(font, None, direction);
        let mut members: Members = HashMap::new();
        for (glyph, group) in &groups.first {
            members.entry(group).or_default().push(glyph);
        }

        for r in &read {
            let fitting: Vec<&Read> = read.iter().filter(|other| r.pattern.holds_letters_of(&other.pattern)).collect();
            let value = |first: &str, second: &str| {
                weighted(sources, |id| Some(shown.get(id)?.value(&fitting, first, second))).map(|v| if v == 0.0 { 0.0 } else { v })
            };
            let whole = value(&r.first, &r.second);
            values.insert(r.stored.context.as_str(), whole);
            let Some(whole) = whole else { continue };
            let lacking: Vec<&Shown> = masters.iter().filter_map(|(id, _)| shown.get(id)).filter(|m| r.stored.value(m.id).is_none()).collect();
            if lacking.is_empty() || steps > MAX_STEPS {
                continue;
            }
            let special = Special::find(r, &fitting, &lacking, &groups, &members, &mut steps);
            steps = steps.saturating_add(
                special.first.len().saturating_add(1).saturating_mul(special.second.len().saturating_add(1)).saturating_mul(fitting.len()),
            );
            if steps > MAX_STEPS {
                continue;
            }
            // The contexts of the font with these very letters have the instance's value for their pair themselves.
            let is_stored = |first: &str, second: &str| {
                fitting.iter().any(|o| o.pattern.letters() == r.pattern.letters() && o.first == first && o.second == second)
            };
            let mut add = |first: &str, second: &str, v: f64| {
                let pattern = KernPattern {
                    right_to_left,
                    before: r.pattern.before.clone(),
                    first: if first == r.first { r.pattern.first } else { first },
                    second: if second == r.second { r.pattern.second } else { second },
                    after: r.pattern.after.clone(),
                };
                let text = pattern.to_string();
                let is_read = KernPattern::parse(&text).as_ref() == Some(&pattern);
                if is_read && !named.contains(&text) && readable.saturating_add(own.len()) < MAX_KERN_CONTEXTS {
                    named.insert(text.clone());
                    own.push(made(text, v));
                }
            };
            let differs = |v: f64, from: f64| stored(v) != stored(from);
            // The value of each glyph beside the whole other side, where it is not the group's.
            let mut by_second: HashMap<&str, f64> = HashMap::new();
            for second in &special.second {
                if !is_stored(&r.first, second)
                    && let Some(v) = value(&r.first, second).filter(|v| differs(*v, whole))
                {
                    add(&r.first, second, v);
                    by_second.insert(second, v);
                }
            }
            // A single first glyph can also be held by a stored context of its own group's pair with a second group.
            let beside_group = |first: &str, second: &str| groups.second.get(second).is_some_and(|group| is_stored(first, group));
            for first in &special.first {
                // A context of the font for this glyph goes before this one, and has its own turn.
                if is_stored(first, &r.second) || beside_group(first, &r.second) {
                    continue;
                }
                let v = value(first, &r.second).filter(|v| differs(*v, whole));
                if let Some(v) = v {
                    add(first, &r.second, v);
                }
                for second in special.second.iter().filter(|second| !is_stored(first, second)) {
                    // With a context of its own the glyph no longer takes a stored one of its group with the second glyph.
                    if v.is_none() && is_stored(&r.first, second) {
                        continue;
                    }
                    let now = v.or_else(|| by_second.get(second).copied()).unwrap_or(whole);
                    if let Some(v) = value(first, second).filter(|v| differs(*v, now)) {
                        add(first, second, v);
                    }
                }
            }
        }
    }
    let kept = contexts.iter().filter(|c| is_in_instance(c)).filter_map(|c| {
        let value = match values.get(c.context.as_str()) {
            Some(v) => (*v)?,
            None => weighted(sources, |id| Some(c.value(id).unwrap_or(0.0)))?,
        };
        Some(made(c.context.clone(), value))
    });
    let mut out: Vec<KernContext> = kept.collect();
    out.append(&mut own);
    out
}

/// The single glyphs of a context's groups that a master without the context can give a value of their own.
struct Special<'a> {
    first: BTreeSet<&'a str>,
    second: BTreeSet<&'a str>,
}

impl<'a> Special<'a> {
    fn find(r: &Read<'_>, fitting: &[&'a Read<'_>], lacking: &[&'a Shown<'_>], groups: &'a Groups, members: &Members<'a>, steps: &mut usize) -> Self {
        let mut out = Self { first: BTreeSet::new(), second: BTreeSet::new() };
        // Whether the side `name` holds a glyph of the context's side, and whether it is a single glyph of its group.
        let reaches = |own: &str, name: &str, map: &HashMap<String, String>| -> (bool, bool) {
            let of = |glyph: &str, group: &str| map.get(glyph).is_some_and(|g| g == group);
            let single = side_group(own).is_some() && of(name, own);
            (name == own || single || of(own, name), single)
        };
        let mut look = |first: &'a str, second: &'a str| {
            let ((is_first, one_first), (is_second, one_second)) =
                (reaches(&r.first, first, &groups.first), reaches(&r.second, second, &groups.second));
            if is_first && is_second {
                if one_first {
                    out.first.insert(first);
                }
                if one_second {
                    out.second.insert(second);
                }
            }
        };
        for other in fitting {
            look(&other.first, &other.second);
        }
        let mut firsts: Vec<&str> = members.get(r.first.as_str()).cloned().unwrap_or_default();
        firsts.extend(groups.first.get(&r.first).map(String::as_str));
        firsts.push(&r.first);
        for master in lacking {
            for (first, seconds) in firsts.iter().filter_map(|f| master.pairs.get_key_value(*f)) {
                *steps = steps.saturating_add(seconds.len()).saturating_add(1);
                if *steps > MAX_STEPS {
                    return out;
                }
                for second in seconds.keys() {
                    look(first, second);
                }
            }
        }
        out
    }
}
