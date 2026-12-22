//! The implicit features in the compiler's neutral form (M8.7): the generated kerning
//! ([`crate::kern_lookups`]) and mark attachment ([`crate::marks::generate_marks`]'s
//! [`GeneratedMarks`]) turned into [`glyphcraft_fea::GeneratedLookups`] for fea-rs to place at
//! `# Automatic Code` or after the code.
//!
//! Rows: `compile.featureWriterModes`, `compile.skipFeatures`, `fontInfo.features.implicit`,
//! `fontInfo.features.automaticCodePlaceholder`, `implicit.markerMissing`.
//!
//! The kern writer reads the code's language systems and the scripts its substitutions reach
//! ([`crate::KernRequest::language_systems`], [`crate::KernRequest::gsub`]), ported from fontc's
//! `properties.rs`; the mark writer registers its features for the code's language systems.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_fea::{Anchor, GeneratedLookup, GeneratedLookups, GeneratedRules, GlyphClass, LookupFlags, Metric};
use write_fonts::tables::gdef::GlyphClassDef;
use write_fonts::types::{GlyphId16, Tag};

use crate::marks::{GeneratedMarks, MarkRequest, MarkRules, Point16};
use crate::var_layout::VarLayout;
use crate::{FeatureError, KernRequest};

/// What the implicit features are generated from. `None` leaves that writer out (its tags are
/// off, or the source has no data for it).
pub struct ImplicitRequest<'a> {
    pub kern: Option<&'a KernRequest<'a>>,
    pub marks: Option<&'a MarkRequest<'a>>,
    /// A variable font: its masters, and the mark request of each master after the origin, in
    /// the layout's order (`marks` is the origin's). The mark positions vary with the masters.
    pub master_marks: Option<(&'a VarLayout, &'a [MarkRequest<'a>])>,
}

/// The implicit features of one master, with the warnings of the writers.
#[derive(Debug, Default)]
pub struct Implicit {
    pub lookups: GeneratedLookups,
    pub warnings: Vec<String>,
}

/// Runs the kern and mark writers and returns their lookups in neutral form, kerning lookups
/// after the cursive ones and before the other mark lookups, as the reference compilers order
/// them. A writer that fails (a cap reached) is left out with a warning; the other's lookups
/// stay.
pub fn generated(req: &ImplicitRequest) -> Implicit {
    let mut warnings = Vec::new();
    let kern = match req.kern.map(crate::kern_lookups) {
        Some(Ok((lookups, notes))) => {
            warnings.extend(notes);
            lookups
        }
        Some(Err(e)) => {
            warnings.push(format!("the kerning was not written to the font: {e}"));
            GeneratedLookups::default()
        }
        None => GeneratedLookups::default(),
    };
    let marks = match req.marks.map(|m| crate::marks::generate_marks(m, &mut warnings)) {
        Some(Ok(marks)) => match req.master_marks {
            Some((layout, others)) => match from_master_marks(layout, &marks, others, &mut warnings) {
                Ok(lookups) => lookups,
                Err(e) => {
                    warnings.push(format!("the mark positions do not vary in the variable font, they are the origin's: {e}"));
                    from_marks(&marks)
                }
            },
            None => from_marks(&marks),
        },
        Some(Err(e)) => {
            warnings.push(format!("mark attachment and the GDEF table were not written to the font: {e}"));
            GeneratedLookups::default()
        }
        None => GeneratedLookups::default(),
    };
    Implicit { lookups: merge(kern, marks), warnings }
}

/// The mark writer's output in neutral form: one lookup per mark lookup, registered for each of
/// its language systems under its feature; positions as fixed [`glyphcraft_fea::Metric`]s; the
/// `GDEF` classes and carets carried over.
pub fn from_marks(marks: &GeneratedMarks) -> GeneratedLookups {
    let mut out = GeneratedLookups::default();
    for (index, lookup) in marks.lookups.iter().enumerate() {
        out.lookups.push(GeneratedLookup {
            class: lookup.class.clone(),
            flags: LookupFlags(lookup.flags.to_bits() & !LookupFlags::USE_MARK_FILTERING_SET),
            filter_set: lookup.filter_set.clone(),
            rules: rules(&lookup.rules),
        });
        for (script, language) in &marks.language_systems {
            let key = glyphcraft_fea::FeatureKey { feature: lookup.feature, script: *script, language: *language };
            out.features.entry(key).or_default().push(index);
        }
    }
    out.glyph_classes = marks.classes.iter().filter_map(|(g, c)| Some((*g, glyph_class(*c)?))).collect();
    out.carets = marks.carets.iter().map(|(g, carets)| (*g, carets.iter().map(|c| Metric::fixed(*c)).collect())).collect();
    out
}

/// The origin's mark lookups (`origin`) with every position varying over the masters: the writer
/// runs for each other master (`others`, in `layout`'s order), and each position's values become
/// the origin's plus deltas. An anchor some masters do not have varies over the masters that have
/// it, as in fontc; one the origin does not have is left out. Both give a warning.
pub fn from_master_marks(
    layout: &VarLayout,
    origin: &GeneratedMarks,
    others: &[MarkRequest],
    warnings: &mut Vec<String>,
) -> Result<GeneratedLookups, FeatureError> {
    let mut out = from_marks(origin);
    if out.lookups.is_empty() && out.carets.is_empty() {
        return Ok(out);
    }
    let mut masters: Vec<GeneratedMarks> = Vec::with_capacity(others.len());
    for req in others {
        masters.push(crate::marks::generate_marks(req, &mut Vec::new())?);
    }
    let ours = placed(origin);
    let theirs: Vec<HashMap<Place, Point16>> = masters.iter().map(|m| placed(m).into_iter().collect()).collect();

    // The anchors by the masters that have them: each group varies with a model of its own.
    let mut groups: BTreeMap<Vec<usize>, Vec<usize>> = BTreeMap::new();
    for (i, (place, _)) in ours.iter().enumerate() {
        let having = std::iter::once(0).chain(theirs.iter().enumerate().filter(|(_, m)| m.contains_key(place)).map(|(m, _)| m.saturating_add(1)));
        groups.entry(having.collect()).or_default().push(i);
    }
    if groups.len() > MAX_MASTER_SETS {
        return Err(FeatureError::TooMany { what: "sets of masters that share anchors", limit: MAX_MASTER_SETS });
    }
    let count = others.len().saturating_add(1);
    let sparse: usize = groups.iter().filter(|(having, _)| having.len() < count).map(|(_, list)| list.len()).sum();
    if sparse > 0 {
        warnings
            .push(format!("{sparse} anchor positions of the mark lookups are missing in some masters, where they are interpolated from the others"));
    }
    let known: HashSet<Place> = ours.iter().map(|(place, _)| *place).collect();
    let extra: HashSet<Place> = theirs.iter().flat_map(|m| m.keys().copied()).filter(|place| !known.contains(place)).collect();
    if !extra.is_empty() {
        warnings.push(format!(
            "{} anchor positions of the mark lookups are missing in the origin master, so they were left out of the variable font",
            extra.len()
        ));
    }

    let mut slots = metrics(&mut out);
    if slots.len() != ours.len() {
        return Err(FeatureError::Unsupported("the mark lookups do not list their anchors in one order".into()));
    }
    for (having, list) in &groups {
        let part;
        let layout = if having.len() == count {
            layout
        } else {
            part = layout.subset(having)?;
            &part
        };
        let mut values: Vec<Vec<f64>> = Vec::with_capacity(having.len());
        for master in having {
            let there = master.checked_sub(1).and_then(|m| theirs.get(m));
            let points = list.iter().filter_map(|i| ours.get(*i)).map(|(place, own)| there.and_then(|m| m.get(place)).unwrap_or(own));
            values.push(points.flat_map(|(x, y)| [f64::from(*x), f64::from(*y)]).collect());
        }
        let resolved = layout.resolve(&values)?;
        for (i, value) in list.iter().zip(resolved.chunks_exact(2)) {
            if let (Some(slot), [x, y]) = (slots.get_mut(*i), value) {
                slot.x = layout.metric(x);
                slot.y = layout.metric(y);
            }
        }
    }
    let others_carets: Vec<(String, CaretMap)> = others.iter().zip(&masters).map(|(req, m)| (req.master.to_string(), from_marks(m).carets)).collect();
    vary_carets(layout, &mut out, &others_carets, warnings)?;
    Ok(out)
}

/// Most distinct sets of masters the anchors of a variable font may be spread over.
pub const MAX_MASTER_SETS: usize = 1_000;

/// Where an anchor sits, the same for every master: the feature, the anchor name and the kind of
/// its lookup, the glyph, the anchor's part in the rule and its ligature component.
type Place<'a> = (Tag, &'a str, u8, u16, u8, usize);

type CaretMap = BTreeMap<GlyphId16, Vec<Metric>>;

/// Gives the ligature carets of `out` (the origin's) deltas from the other masters' carets. A
/// glyph whose caret count differs between masters has no carets in the font.
fn vary_carets(
    layout: &VarLayout,
    out: &mut GeneratedLookups,
    others: &[(String, CaretMap)],
    warnings: &mut Vec<String>,
) -> Result<(), FeatureError> {
    let mut kept = Vec::new();
    for (gid, carets) in &out.carets {
        let mismatch = others.iter().find(|(_, c)| c.get(gid).map(Vec::len) != Some(carets.len()));
        match mismatch {
            Some((master, _)) => warnings.push(format!(
                "glyph {} has a different number of ligature carets in master `{master}` than in the origin, so its carets were left out of the font",
                gid.to_u16()
            )),
            None => kept.push(*gid),
        }
    }
    // `kept` is in glyph order, as the map is.
    out.carets.retain(|g, _| kept.binary_search(g).is_ok());
    if kept.is_empty() || others.is_empty() {
        return Ok(());
    }
    let flat =
        |carets: &CaretMap| -> Vec<f64> { kept.iter().flat_map(|g| carets.get(g).into_iter().flatten().map(|m| f64::from(m.default))).collect() };
    let mut values = vec![flat(&out.carets)];
    values.extend(others.iter().map(|(_, c)| flat(c)));
    let resolved = layout.resolve(&values)?;
    let mut next = resolved.iter();
    for gid in &kept {
        if let Some(list) = out.carets.get_mut(gid) {
            for m in list {
                if let Some(v) = next.next() {
                    *m = layout.metric(v);
                }
            }
        }
    }
    Ok(())
}

/// Every anchor of `marks` with its place, in the order of [`metrics`].
fn placed(marks: &GeneratedMarks) -> Vec<(Place<'_>, Point16)> {
    let mut out = Vec::new();
    for lookup in &marks.lookups {
        let (feature, class) = (lookup.feature, lookup.class.as_str());
        let mut push = |kind: u8, gid: GlyphId16, part: u8, component: usize, point: Point16| {
            out.push(((feature, class, kind, gid.to_u16(), part, component), point));
        };
        match &lookup.rules {
            MarkRules::MarkToBase { marks, bases } => {
                marks.iter().for_each(|(g, p)| push(0, *g, 0, 0, *p));
                bases.iter().for_each(|(g, p)| push(0, *g, 1, 0, *p));
            }
            MarkRules::MarkToMark { marks, bases } => {
                marks.iter().for_each(|(g, p)| push(1, *g, 0, 0, *p));
                bases.iter().for_each(|(g, p)| push(1, *g, 1, 0, *p));
            }
            MarkRules::MarkToLigature { marks, ligatures } => {
                marks.iter().for_each(|(g, p)| push(2, *g, 0, 0, *p));
                for (g, components) in ligatures {
                    for (n, point) in components.iter().enumerate() {
                        if let Some(p) = point {
                            push(2, *g, 1, n, *p);
                        }
                    }
                }
            }
            MarkRules::Cursive { glyphs } => {
                for (g, entry, exit) in glyphs {
                    if let Some(p) = entry {
                        push(3, *g, 0, 0, *p);
                    }
                    if let Some(p) = exit {
                        push(3, *g, 1, 0, *p);
                    }
                }
            }
        }
    }
    out
}

/// Every anchor of `lookups`, in the order of [`placed`].
fn metrics(lookups: &mut GeneratedLookups) -> Vec<&mut Anchor> {
    let mut out: Vec<&mut Anchor> = Vec::new();
    for lookup in lookups.lookups.iter_mut() {
        match &mut lookup.rules {
            GeneratedRules::MarkToBase { marks, bases } | GeneratedRules::MarkToMark { marks, bases } => {
                out.extend(marks.iter_mut().chain(bases.iter_mut()).map(|(_, a)| a));
            }
            GeneratedRules::MarkToLigature { marks, ligatures } => {
                out.extend(marks.iter_mut().map(|(_, a)| a));
                out.extend(ligatures.iter_mut().flat_map(|(_, components)| components.iter_mut().flatten()));
            }
            GeneratedRules::Cursive { glyphs } => {
                out.extend(glyphs.iter_mut().flat_map(|(_, entry, exit)| entry.iter_mut().chain(exit.iter_mut())));
            }
            GeneratedRules::Pair { .. } => {}
        }
    }
    out
}

fn glyph_class(class: GlyphClassDef) -> Option<GlyphClass> {
    match class {
        GlyphClassDef::Base => Some(GlyphClass::Base),
        GlyphClassDef::Ligature => Some(GlyphClass::Ligature),
        GlyphClassDef::Mark => Some(GlyphClass::Mark),
        GlyphClassDef::Component => Some(GlyphClass::Component),
        _ => None,
    }
}

fn anchor((x, y): Point16) -> Anchor {
    Anchor { x: Metric::fixed(x), y: Metric::fixed(y) }
}

fn anchors(list: &[(glyphcraft_fea::GlyphId16, Point16)]) -> Vec<(glyphcraft_fea::GlyphId16, Anchor)> {
    list.iter().map(|(g, p)| (*g, anchor(*p))).collect()
}

fn rules(rules: &MarkRules) -> GeneratedRules {
    match rules {
        MarkRules::MarkToBase { marks, bases } => GeneratedRules::MarkToBase { marks: anchors(marks), bases: anchors(bases) },
        MarkRules::MarkToMark { marks, bases } => GeneratedRules::MarkToMark { marks: anchors(marks), bases: anchors(bases) },
        MarkRules::MarkToLigature { marks, ligatures } => GeneratedRules::MarkToLigature {
            marks: anchors(marks),
            ligatures: ligatures.iter().map(|(g, slots)| (*g, slots.iter().map(|p| p.map(anchor)).collect())).collect(),
        },
        MarkRules::Cursive { glyphs } => {
            GeneratedRules::Cursive { glyphs: glyphs.iter().map(|(g, entry, exit)| (*g, entry.map(anchor), exit.map(anchor))).collect() }
        }
    }
}

/// The kerning's and the mark writer's lookups in one list: the mark writer's leading cursive
/// lookups, the kerning, then the other mark lookups; feature indices moved to match.
fn merge(kern: GeneratedLookups, marks: GeneratedLookups) -> GeneratedLookups {
    if kern.lookups.is_empty() {
        return GeneratedLookups { glyph_classes: marks.glyph_classes, carets: marks.carets, ..marks };
    }
    let curs = marks.lookups.iter().take_while(|l| matches!(l.rules, GeneratedRules::Cursive { .. })).count();
    let kern_count = kern.lookups.len();
    let mut out = GeneratedLookups { glyph_classes: marks.glyph_classes, carets: marks.carets, ..GeneratedLookups::default() };
    let mut mark_lookups = marks.lookups;
    let rest = mark_lookups.split_off(curs.min(mark_lookups.len()));
    out.lookups = mark_lookups;
    out.lookups.extend(kern.lookups);
    out.lookups.extend(rest);
    for (key, indices) in kern.features {
        out.features.insert(key, indices.into_iter().map(|i| i.saturating_add(curs)).collect());
    }
    for (key, indices) in marks.features {
        let moved = indices.into_iter().map(|i| if i < curs { i } else { i.saturating_add(kern_count) });
        out.features.entry(key).or_default().extend(moved);
    }
    out.append = kern.append;
    out.append.extend(marks.append);
    out
}

#[cfg(test)]
#[path = "implicit_tests.rs"]
mod tests;
