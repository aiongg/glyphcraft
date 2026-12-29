//! Contextual kerning for the font: each context ([`KernPattern`]) as rules that bring the pair's
//! compiled value to the context's.
//!
//! In the text of a variable font a glyph can stand as one made of its alternate layers. A context that names
//! the glyph has a place for each of them where it stands ([`KernRequest::alternates`]).
//!
//! The ordinary kerning is applied first. A context's rule then adds the context's value less the
//! ordinary one of the very glyphs, exceptions included, so a context of groups becomes one rule for
//! each set of glyphs that needs the same difference. The rules of all contexts are one lookup, in
//! which the first rule that fits a glyph is the only one applied: they are in the order the app
//! picks a context in (`glyphcraft_spacing::kerning::contexts`), and a difference of zero keeps its rule.
//!
//! In a variable font a rule has the context's value at every master less the ordinary one. A master
//! without the context has what its text line shows between the glyphs beside these letters: the value of
//! its context the app picks among those that fit there and whose sides hold the two glyphs, else its
//! ordinary kerning. So the glyphs of a rule also agree on those values.
//!
//! Lookups that skip marks cannot see one in a context: contexts that name a mark are left out,
//! with a warning, as are those past the limits below and those the text line does not apply either
//! ([`glyphcraft_model::Kerning::applied_contexts`]). The ordinary kerning is written whatever becomes of them.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_fea::{ContextRule, Metric, Region, Value};
use glyphcraft_model::{KernContext, KernPattern, noun, side_group};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, context_step, direction_of, facing};
use read_fonts::collections::IntSet;
use write_fonts::tables::gpos::builders::ValueRecordBuilder;
use write_fonts::types::{GlyphId16, Tag};

use crate::kern::neutral_value;
use crate::resolve::{KernPair, KernSide};
use crate::{Budget, FeatureError, KernRequest};

/// Most contextual rules of a font. Each is a subtable and can need a lookup of its own; the list of
/// lookups addresses them with 16 bits.
pub(crate) const MAX_CONTEXT_RULES: usize = 2_000;
/// Most glyphs the places of all contextual rules may name together.
pub(crate) const MAX_CONTEXT_GLYPHS: usize = 200_000;
/// Most steps (pairs read, glyph pairs of contexts looked up, contexts compared) the contexts may take. They are not
/// counted with the ordinary kerning's, which is written when this limit is reached too.
const MAX_CONTEXT_WORK: usize = 20_000_000;
/// Most contexts a warning names, and most characters of each.
const MAX_NAMED: usize = 10;
const MAX_NAMED_CHARS: usize = 80;

/// The contextual kerning of a font in text of one direction.
#[derive(Debug, Default)]
pub(crate) struct Contexts {
    pub(crate) rules: Vec<ContextRule>,
    /// The pairs of the contexts, whose scripts get the rules. Their value is not the kerning.
    pub(crate) pairs: Vec<KernPair>,
}

/// Whether the master `source` (one that has its own kerning) has a value in a context the app reads.
pub(crate) fn has_contexts(req: &KernRequest, source: &str) -> bool {
    req.font.kerning.applied_contexts().any(|(c, _)| c.value(source).is_some())
}

struct Read<'a> {
    stored: &'a KernContext,
    pattern: KernPattern<'a>,
    /// The groups or glyphs of the pair by their places in [`Sides::members`].
    sides: [usize; 2],
}

/// The groups and glyphs the contexts name at one place of the pair.
#[derive(Default)]
struct Sides<'a> {
    /// By whether it is a group and its name, whatever prefix the file gives groups.
    ids: HashMap<(bool, &'a str), usize>,
    /// The glyphs of each, with whether the kerning skips them.
    members: Vec<Vec<(GlyphId16, bool)>>,
    /// The sides that hold a glyph.
    of_glyph: HashMap<GlyphId16, Vec<usize>>,
}

impl<'a> Sides<'a> {
    /// The place of the side `stored`, whose glyphs `members` gives when it is new.
    fn id(&mut self, stored: &'a str, members: impl FnOnce((bool, &'a str)) -> Vec<(GlyphId16, bool)>) -> usize {
        let key = side_group(stored).map_or((false, stored), |group| (true, group));
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        let (id, glyphs) = (self.members.len(), members(key));
        for (glyph, _) in &glyphs {
            self.of_glyph.entry(*glyph).or_default().push(id);
        }
        self.ids.insert(key, id);
        self.members.push(glyphs);
        id
    }

    /// The glyphs of a side, without those the kerning skips; `None` for a side without a glyph.
    fn bases(&self, id: usize) -> Option<Vec<GlyphId16>> {
        let glyphs = self.members.get(id).filter(|glyphs| !glyphs.is_empty())?;
        Some(glyphs.iter().filter(|(_, mark)| !mark).map(|(glyph, _)| *glyph).collect())
    }

    /// Which of the sides `named` hold `glyph`.
    fn holding(&self, glyph: GlyphId16, named: &HashSet<usize>) -> Vec<usize> {
        self.of_glyph.get(&glyph).into_iter().flatten().copied().filter(|id| named.contains(id)).collect()
    }
}

/// What the masters' contexts say between the glyphs of a context, every answer once.
#[derive(Default)]
struct Given {
    /// By the sides that hold the two glyphs.
    known: HashMap<(Vec<usize>, Vec<usize>), usize>,
    ids: HashMap<Vec<Option<u64>>, usize>,
    /// Per master, the value of the context that counts there; `None` where the ordinary kerning does.
    values: Vec<Vec<Option<f64>>>,
}

impl Given {
    /// The place in `values` of what `sources` say between two glyphs that the sides `first` and `second` hold.
    /// `fitting` are the contexts that apply beside the letters, the one that goes first first.
    fn id(&mut self, sources: &[String], fitting: &[&Read<'_>], first: &[usize], second: &[usize]) -> usize {
        let key = (first.to_vec(), second.to_vec());
        if let Some(id) = self.known.get(&key) {
            return *id;
        }
        let holds = |r: &&&Read| r.sides.iter().zip([first, second]).all(|(side, holding)| holding.contains(side));
        let list: Vec<&&Read> = fitting.iter().filter(holds).collect();
        let values: Vec<Option<f64>> = sources.iter().map(|m| list.iter().find_map(|r| r.stored.value(m).filter(|v| v.is_finite()))).collect();
        let bits = values.iter().map(|v| v.map(f64::to_bits)).collect();
        let id = *self.ids.entry(bits).or_insert_with(|| {
            self.values.push(values);
            self.values.len().saturating_sub(1)
        });
        self.known.insert(key, id);
        id
    }
}

/// The values the ordinary pairs give, by glyph.
struct Ordinary<'a> {
    glyphs: HashMap<(GlyphId16, GlyphId16), usize>,
    classes: [HashMap<GlyphId16, usize>; 2],
    cells: HashMap<(usize, usize), usize>,
    /// Every value once.
    values: Vec<&'a ValueRecordBuilder>,
}

impl<'a> Ordinary<'a> {
    fn new(pairs: &'a [KernPair], budget: &mut Budget) -> Result<Self, FeatureError> {
        let mut ids: BTreeMap<&'a ValueRecordBuilder, usize> = BTreeMap::new();
        let mut sets: [HashMap<&'a IntSet<GlyphId16>, usize>; 2] = Default::default();
        let mut out = Self { glyphs: HashMap::new(), classes: Default::default(), cells: HashMap::new(), values: Vec::new() };
        for pair in pairs {
            budget.spend_glyphs(pair.side1.len().saturating_add(pair.side2.len()))?;
            let value = *ids.entry(&pair.value).or_insert_with(|| {
                out.values.push(&pair.value);
                out.values.len().saturating_sub(1)
            });
            if let (KernSide::Group(first), KernSide::Group(second)) = (&pair.side1, &pair.side2) {
                let mut at = [0; 2];
                for (((set, known), glyphs), at) in [first, second].into_iter().zip(&mut sets).zip(&mut out.classes).zip(&mut at) {
                    let next = known.len();
                    *at = *known.entry(set).or_insert_with(|| {
                        for glyph in set.iter() {
                            glyphs.entry(glyph).or_insert(next);
                        }
                        next
                    });
                }
                let [first, second] = at;
                out.cells.entry((first, second)).or_insert(value);
                continue;
            }
            for first in pair.side1.iter() {
                for second in pair.side2.iter() {
                    out.glyphs.entry((first, second)).or_insert(value);
                }
            }
        }
        Ok(out)
    }

    /// The place in `values` of the value between two glyphs; `None` where the font kerns nothing.
    fn get(&self, first: GlyphId16, second: GlyphId16) -> Option<usize> {
        self.glyphs.get(&(first, second)).copied().or_else(|| {
            let [firsts, seconds] = &self.classes;
            self.cells.get(&(*firsts.get(&first)?, *seconds.get(&second)?)).copied()
        })
    }
}

/// The rules of the contexts of `req`'s masters, over the compiled ordinary `pairs`: those of left-to-right text and those
/// of right-to-left text. Contexts past a limit are left out
/// with a warning.
pub(crate) fn contexts(req: &KernRequest, pairs: &[KernPair], warnings: &mut Vec<String>) -> Result<[Contexts; 2], FeatureError> {
    Ok([contexts_of(req, Direction::Ltr, pairs, warnings)?, contexts_of(req, Direction::Rtl, pairs, warnings)?])
}

fn contexts_of(req: &KernRequest, direction: Direction, pairs: &[KernPair], warnings: &mut Vec<String>) -> Result<Contexts, FeatureError> {
    let mut out = Contexts::default();
    if !(req.tags.kern || req.tags.dist) || req.font.kerning.context.is_empty() {
        return Ok(out);
    }
    // The master whose kerning each master shows.
    let source = |id: &str| req.index.table(Direction::Ltr, id).map(|t| t.master().to_string()).map_err(|e| FeatureError::Kerning(e.to_string()));
    let sources: Vec<String> = match req.variable {
        Some(v) => v.masters().iter().map(|m| source(&m.id)).collect::<Result<_, _>>()?,
        None => vec![source(req.master)?],
    };
    let is_of = |c: &KernContext| KernPattern::parse(&c.context).is_some_and(|pattern| direction_of(&pattern) == direction);
    let is_kerned = |c: &KernContext| c.values.iter().any(|(m, v)| v.is_finite() && sources.contains(m));
    let gids: HashMap<&str, (GlyphId16, bool)> = req
        .glyphs
        .iter()
        .zip(0u16..=u16::MAX)
        .rev()
        .map(|(g, id)| (g.name, (GlyphId16::new(id), g.mark.is_some() && req.tags.ignore_marks)))
        .collect();
    // The glyphs a name stands for in the font's text; none where the font does not hold it.
    let standing = |name: &str| -> Vec<(GlyphId16, bool)> {
        let alternates = req.alternates.and_then(|a| a.get(name)).into_iter().flatten().map(String::as_str);
        std::iter::once(name).chain(alternates).filter_map(|n| gids.get(n).copied()).collect()
    };
    let members = |(is_group, name): (bool, &str), side: GroupSide| -> Vec<(GlyphId16, bool)> {
        match is_group {
            // Alternates are in the groups of their glyph.
            true => req.index.members(side, name).filter_map(|n| gids.get(n).copied()).collect(),
            false => standing(name),
        }
    };
    let (mut firsts, mut seconds) = (Sides::default(), Sides::default());
    let mut read: Vec<Read> = req
        .font
        .kerning
        .applied_contexts()
        .filter(|(stored, pattern)| direction_of(pattern) == direction && is_kerned(stored))
        .map(|(stored, pattern)| {
            let first = firsts.id(pattern.first, |side| members(side, facing(direction, Position::First)));
            let second = seconds.id(pattern.second, |side| members(side, facing(direction, Position::Second)));
            Read { sides: [first, second], stored, pattern }
        })
        .collect();
    let mut over: Vec<&str> = req.font.kerning.contexts_past_the_limit().filter(|c| is_kerned(c) && is_of(c)).map(|c| c.context.as_str()).collect();
    if read.is_empty() && over.is_empty() {
        return Ok(out);
    }
    read.sort_by_key(|r| (Reverse(r.pattern.letters()), context_step(&r.pattern) as u8));
    let mut work = Budget::new(MAX_CONTEXT_WORK.min(req.limits.work));
    let Ok(ordinary) = Ordinary::new(pairs, &mut work) else {
        over.extend(read.iter().map(|r| r.stored.context.as_str()));
        warn(&[], &over, warnings);
        return Ok(out);
    };
    let axes: &[Tag] = req.variable.map(|v| v.axes()).unwrap_or_default();
    let mut marks: Vec<&str> = Vec::new();
    let mut glyphs_named = 0usize;
    for (at, r) in read.iter().enumerate() {
        let text = r.stored.context.as_str();
        // A glyph the font does not hold never stands beside the pair.
        let letters = |names: &[&str]| names.iter().map(|n| Some(standing(n)).filter(|g| !g.is_empty())).collect::<Option<Vec<_>>>();
        let (Some(before), Some(after)) = (letters(&r.pattern.before), letters(&r.pattern.after)) else { continue };
        let [first, second] = r.sides;
        let (Some(first), Some(second)) = (firsts.bases(first), seconds.bases(second)) else { continue };
        if first.is_empty() || second.is_empty() || before.iter().chain(&after).flatten().any(|(_, mark)| *mark) {
            marks.push(text);
            continue;
        }
        // The contexts that apply beside these letters. Those before this one have rules that go first, so they say
        // nothing about the glyphs left for this one.
        let fitting: Vec<&Read> = read.iter().skip(at).filter(|other| r.pattern.holds_letters_of(&other.pattern)).collect();
        let named = |place: fn(&[usize; 2]) -> usize| fitting.iter().map(|r| place(&r.sides)).collect::<HashSet<usize>>();
        let (named_first, named_second) = (named(|[first, _]| *first), named(|[_, second]| *second));
        let first: Vec<(GlyphId16, Vec<usize>)> = first.into_iter().map(|g| (g, firsts.holding(g, &named_first))).collect();
        let second: Vec<(GlyphId16, Vec<usize>)> = second.into_iter().map(|g| (g, seconds.holding(g, &named_second))).collect();
        // Each answer of the contexts is looked for once.
        let distinct = |list: &[(GlyphId16, Vec<usize>)]| list.iter().map(|(_, sides)| sides).collect::<HashSet<_>>().len();
        let answers = distinct(&first).saturating_mul(distinct(&second)).saturating_mul(fitting.len());
        if work.spend(first.len().saturating_mul(second.len()).saturating_add(answers).saturating_add(read.len())).is_err() {
            over.push(text);
            continue;
        }
        // The glyphs with the same values before every second glyph are one set.
        let mut given = Given::default();
        let mut rows: BTreeMap<Vec<(Option<usize>, usize)>, Vec<GlyphId16>> = BTreeMap::new();
        for (glyph, holding) in &first {
            let row = second.iter().map(|(other, beside)| (ordinary.get(*glyph, *other), given.id(&sources, &fitting, holding, beside)));
            rows.entry(row.collect()).or_default().push(*glyph);
        }
        let mut made: Vec<ContextRule> = Vec::new();
        let mut values: HashMap<(Option<usize>, usize), Option<Value>> = HashMap::new();
        let place = |list: &[Vec<(GlyphId16, bool)>]| list.iter().map(|glyphs| glyphs.iter().map(|(gid, _)| *gid).collect()).collect::<Vec<Vec<_>>>();
        for (row, glyphs) in rows {
            let mut by_value: BTreeMap<(Option<usize>, usize), Vec<GlyphId16>> = BTreeMap::new();
            for (value, (other, _)) in row.into_iter().zip(&second) {
                by_value.entry(value).or_default().push(*other);
            }
            for (value, others) in by_value {
                let value = match values.get(&value) {
                    Some(known) => known.clone(),
                    None => {
                        let (kerned, contextual) = value;
                        let given = given.values.get(contextual).map(Vec::as_slice).unwrap_or_default();
                        let ordinary = kerned.and_then(|v| ordinary.values.get(v)).and_then(|v| neutral_value(v, axes).x_advance).unwrap_or_default();
                        let mut difference = difference(req, given, &ordinary)?;
                        // Right-to-left text goes from the right end of a glyph, so its origin moves with the advance.
                        if direction == Direction::Rtl
                            && let Some(value) = &mut difference
                        {
                            value.x_placement.clone_from(&value.x_advance);
                        }
                        values.insert(value, difference.clone());
                        difference
                    }
                };
                let after = std::iter::once(others).chain(place(&after)).collect();
                made.push(ContextRule { before: place(&before), glyphs: glyphs.clone(), after, value });
            }
        }
        let size = made.iter().fold(0usize, |n, rule| {
            let around = rule.before.iter().chain(&rule.after).map(Vec::len).sum::<usize>();
            n.saturating_add(around).saturating_add(rule.glyphs.len())
        });
        let too_many = out.rules.len().saturating_add(made.len()) > MAX_CONTEXT_RULES || glyphs_named.saturating_add(size) > MAX_CONTEXT_GLYPHS;
        let too_varied = made.iter().filter_map(|m| m.value.as_ref()?.x_advance.as_ref()).any(|m| m.deltas.len() > glyphcraft_fea::MAX_DELTAS);
        if too_many || too_varied {
            over.push(text);
            continue;
        }
        glyphs_named = glyphs_named.saturating_add(size);
        out.rules.append(&mut made);
        let side = |glyphs: Vec<(GlyphId16, Vec<usize>)>| KernSide::Group(glyphs.into_iter().map(|(glyph, _)| glyph).collect());
        out.pairs.push(KernPair { side1: side(first), side2: side(second), value: ValueRecordBuilder::new().with_x_advance(1) });
    }
    warn(&marks, &over, warnings);
    Ok(out)
}

/// Warns of the contexts left out because of the `marks` they name, and of those `over` a limit.
fn warn(marks: &[&str], over: &[&str], warnings: &mut Vec<String>) {
    for (list, why) in [(marks, "the font's kerning skips marks, and a mark stands in the context"), (over, "the font has too many of them")] {
        if !list.is_empty() {
            let left_out = noun(list.len(), "context was", "contexts were");
            warnings.push(format!("{} kerning {left_out} left out of the font, as {why}: {}", list.len(), named(list)));
        }
    }
}

/// What has to be added to the compiled `ordinary` value to get, at every master, what is `given` there; `None` for
/// nothing. A master without a given value keeps the ordinary one.
fn difference(req: &KernRequest, given: &[Option<f64>], ordinary: &Metric) -> Result<Option<Value>, FeatureError> {
    let step = f64::from(req.tags.quantization);
    let stated = |v: f64| if req.tags.quantization > 1 { step * (v / step + 0.5).floor() } else { v };
    let wanted = match req.variable {
        None => Metric::fixed(i16_of(given.first().copied().flatten().map_or(f64::from(ordinary.default), stated))),
        Some(v) => {
            let at = |location: &[f64]| {
                let location: Vec<(Tag, f64)> = v.axes().iter().copied().zip(location.iter().copied()).collect();
                f64::from(ordinary.at(&location))
            };
            let columns: Vec<Vec<f64>> =
                v.masters().iter().zip(given).map(|(m, value)| vec![value.map_or_else(|| at(&m.location), stated)]).collect();
            v.resolve(&columns)?.first().map(|value| v.metric(value)).unwrap_or_default()
        }
    };
    let less = |a: i16, b: i16| i16_of(f64::from(a) - f64::from(b));
    let mut out = Metric { default: less(wanted.default, ordinary.default), deltas: wanted.deltas };
    for (region, delta) in &ordinary.deltas {
        match out.deltas.iter_mut().find(|(r, _)| same_region(r, region)) {
            Some((_, d)) => *d = less(*d, *delta),
            None => out.deltas.push((region.clone(), less(0, *delta))),
        }
    }
    out.deltas.retain(|(_, d)| *d != 0);
    let nothing = out.default == 0 && out.deltas.is_empty();
    Ok((!nothing).then(|| Value { x_advance: Some(out), ..Value::default() }))
}

/// Whether the font holds `a` and `b` as one region: the regions of compiled values are rounded to its steps of 1/16384.
fn same_region(a: &Region, b: &Region) -> bool {
    let same = |a: f64, b: f64| (a - b).abs() < 1.0 / 16384.0;
    a.0.len() == b.0.len()
        && a.0.iter().zip(&b.0).all(|(a, b)| a.axis == b.axis && same(a.start, b.start) && same(a.peak, b.peak) && same(a.end, b.end))
}

/// `v` rounded half up, within what the font can hold.
fn i16_of(v: f64) -> i16 {
    if v.is_finite() { (v + 0.5).floor().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16 } else { 0 }
}

/// The first of `contexts` for a warning, each on one line and cut to a readable length.
pub fn named(contexts: &[&str]) -> String {
    let mut list: Vec<String> = Vec::new();
    for context in contexts.iter().take(MAX_NAMED) {
        let mut chars = context.chars().map(|c| if c.is_control() { ' ' } else { c });
        let text: String = chars.by_ref().take(MAX_NAMED_CHARS).collect();
        list.push(format!("`{text}{}`", if chars.next().is_some() { "…" } else { "" }));
    }
    let more = contexts.len().saturating_sub(MAX_NAMED);
    let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
    format!("{}{rest}", list.join(", "))
}
