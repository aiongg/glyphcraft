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
//! `glyphcraft_fea` completes the records the kerning brings for other scripts.

use std::collections::HashSet;

use glyphcraft_fea::{Anchor, GeneratedLookup, GeneratedLookups, GeneratedRules, GlyphClass, GlyphId16, LookupFlags, Metric};
use write_fonts::tables::gdef::GlyphClassDef;

use crate::marks::sources::{AnchorRef, MarkSources};
use crate::marks::{AnchorKind, GeneratedMarks, MarkRequest, MarkRules, Point16};
use crate::var_layout::VarLayout;
use crate::{FeatureError, KernRequest};

/// What the implicit features are generated from. `None` leaves that writer out (its tags are
/// off, or the source has no data for it).
pub struct ImplicitRequest<'a> {
    pub kern: Option<&'a KernRequest<'a>>,
    pub marks: Option<&'a MarkRequest<'a>>,
    /// A variable font's layout, with `marks` the origin's request: the mark positions vary.
    pub variable: Option<&'a VarLayout>,
}

/// The implicit features of one master, with the warnings of the writers.
#[derive(Debug, Default)]
pub struct Implicit {
    pub lookups: GeneratedLookups,
    /// How the kerning was split, its lookups counted in `lookups`.
    pub kern_scripts: Option<crate::KernScripts>,
    pub warnings: Vec<String>,
}

/// Runs the kern and mark writers and returns their lookups in neutral form, kerning lookups
/// after the cursive ones and before the other mark lookups, as the reference compilers order
/// them. A writer that fails (a cap reached) is left out with a warning; the other's lookups
/// stay.
pub fn generated(req: &ImplicitRequest) -> Implicit {
    let mut warnings = Vec::new();
    let mut kern_scripts = None;
    let kern = || req.kern.map(crate::kern_lookups_by_script);
    let (marks, kern) = match req.kern.is_some() && req.marks.is_some() {
        true => glyphcraft_fea::beside(|| mark_lookups(req), kern),
        false => (mark_lookups(req), kern()),
    };
    let kern = match kern {
        Some(Ok((lookups, notes, scripts))) => {
            warnings.extend(notes);
            kern_scripts = scripts;
            lookups
        }
        Some(Err(e)) => {
            warnings.push(format!("the kerning was not written to the font: {e}"));
            GeneratedLookups::default()
        }
        None => GeneratedLookups::default(),
    };
    let (marks, notes) = marks;
    warnings.extend(notes);
    if let Some(scripts) = &mut kern_scripts {
        scripts.shift(leading_cursive(&marks));
    }
    Implicit { lookups: merge(kern, marks), kern_scripts, warnings }
}

/// The lookups of the mark writer, with its warnings.
fn mark_lookups(req: &ImplicitRequest) -> (GeneratedLookups, Vec<String>) {
    let mut warnings = Vec::new();
    let marks = match req.marks.map(|m| crate::marks::generate_marks(m, &mut warnings)) {
        Some(Ok(marks)) => match req.variable.zip(req.marks) {
            Some((layout, request)) => match variable_marks(layout, &marks, request, &mut warnings) {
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
    (marks, warnings)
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
            joined: lookup.joined,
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

/// The origin's mark lookups (`origin`, written from `req`) with every position varying over the
/// sources of its own glyph (`mark_sources.rs`), the ligature carets included. The lookups,
/// their glyphs and the classes are the origin's.
pub fn variable_marks(
    layout: &VarLayout,
    origin: &GeneratedMarks,
    req: &MarkRequest,
    warnings: &mut Vec<String>,
) -> Result<GeneratedLookups, FeatureError> {
    let mut out = from_marks(origin);
    if out.lookups.is_empty() && out.carets.is_empty() {
        return Ok(out);
    }
    let sources = MarkSources::new(req, layout)?;
    let mut wanted: Vec<AnchorRef> = Vec::new();
    let mut slots: Vec<(Option<&mut Metric>, Option<&mut Metric>)> = Vec::new();
    let mut groups: HashSet<String> = HashSet::new();
    let mut cursive = false;
    for (gid, kind, anchor) in anchor_slots(&mut out.lookups) {
        match &kind {
            AnchorKind::Base(g) | AnchorKind::Mark(g) | AnchorKind::Ligature { group: g, .. } => {
                if !groups.contains(g) {
                    groups.insert(g.clone());
                }
            }
            _ => cursive = true,
        }
        if let Some(found) = sources.find(gid, &kind) {
            wanted.push(found);
            slots.push((Some(&mut anchor.x), Some(&mut anchor.y)));
        }
    }
    for (gid, carets) in &mut out.carets {
        for (metric, (anchor, vertical)) in carets.iter_mut().zip(sources.carets(*gid)) {
            wanted.push(anchor);
            slots.push(if vertical { (None, Some(metric)) } else { (Some(metric), None) });
        }
    }
    for ((x, y), value) in slots.into_iter().zip(sources.resolve(&wanted)?) {
        let Some((vx, vy)) = value else { continue };
        if let Some(x) = x {
            *x = layout.metric(&vx);
        }
        if let Some(y) = y {
            *y = layout.metric(&vy);
        }
    }
    sources.report(&wanted, &groups, cursive, req.tags.gdef, warnings);
    Ok(out)
}

/// Every anchor of the mark lookups, with its glyph and what the anchor is on it.
fn anchor_slots(lookups: &mut [GeneratedLookup]) -> Vec<(GlyphId16, AnchorKind, &mut Anchor)> {
    let mut out = Vec::new();
    for lookup in lookups {
        let class = &lookup.class;
        match &mut lookup.rules {
            GeneratedRules::MarkToBase { marks, bases } | GeneratedRules::MarkToMark { marks, bases } => {
                out.extend(marks.iter_mut().map(|(g, a)| (*g, AnchorKind::Mark(class.clone()), a)));
                out.extend(bases.iter_mut().map(|(g, a)| (*g, AnchorKind::Base(class.clone()), a)));
            }
            GeneratedRules::MarkToLigature { marks, ligatures } => {
                out.extend(marks.iter_mut().map(|(g, a)| (*g, AnchorKind::Mark(class.clone()), a)));
                for (g, components) in ligatures {
                    for (i, a) in components.iter_mut().enumerate() {
                        if let Some(a) = a {
                            out.push((*g, AnchorKind::Ligature { group: class.clone(), index: i + 1 }, a));
                        }
                    }
                }
            }
            GeneratedRules::Cursive { glyphs } => {
                for (g, entry, exit) in glyphs {
                    out.extend(entry.as_mut().map(|a| (*g, AnchorKind::CursiveEntry(class.clone()), a)));
                    out.extend(exit.as_mut().map(|a| (*g, AnchorKind::CursiveExit(class.clone()), a)));
                }
            }
            GeneratedRules::Pair { .. } | GeneratedRules::Context { .. } => {}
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

fn anchors(list: &[(GlyphId16, Point16)]) -> Vec<(GlyphId16, Anchor)> {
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

/// How many cursive lookups the mark writer's list starts with; the kerning goes after them.
fn leading_cursive(marks: &GeneratedLookups) -> usize {
    marks.lookups.iter().take_while(|l| matches!(l.rules, GeneratedRules::Cursive { .. })).count()
}

/// The mark and cursive rules of `whole` (a font's lookups from [`generated`]) among a few of its glyphs,
/// at the places their anchors have in `req`: `req`'s glyphs are those glyphs, `ids` their glyph ids, in
/// rising order. Each comes with the index of its lookup. `None` when a glyph lacks an anchor a rule of
/// the font names, so the font has to be written again.
pub fn marks_among(whole: &GeneratedLookups, ids: &[GlyphId16], req: &MarkRequest) -> Result<Option<Vec<(usize, GeneratedRules)>>, FeatureError> {
    let points = crate::marks::points(req)?;
    let mut out = Vec::new();
    for (index, lookup) in whole.lookups.iter().enumerate() {
        let Some(rules) = rules_among(&lookup.rules, ids) else { continue };
        let part = GeneratedLookup { class: lookup.class.clone(), flags: lookup.flags, filter_set: None, rules, joined: false };
        let mut one = [part];
        for (gid, kind, place) in anchor_slots(&mut one) {
            let point = ids.binary_search(&gid).ok().and_then(|i| points.get(i)).and_then(|list| list.iter().find(|(k, _)| *k == kind));
            let Some((_, point)) = point else { return Ok(None) };
            *place = anchor(*point);
        }
        out.extend(one.map(|l| (index, l.rules)));
    }
    Ok(Some(out))
}

/// The entries of `rules`, in glyph order, whose glyphs are in `ids`; `None` for kerning.
fn rules_among(rules: &GeneratedRules, ids: &[GlyphId16]) -> Option<GeneratedRules> {
    fn pick<T: Clone>(list: &[T], ids: &[GlyphId16], gid: impl Fn(&T) -> GlyphId16) -> Vec<T> {
        ids.iter().filter_map(|id| list.binary_search_by_key(id, &gid).ok().and_then(|at| list.get(at)).cloned()).collect()
    }
    Some(match rules {
        GeneratedRules::Pair { .. } | GeneratedRules::Context { .. } => return None,
        GeneratedRules::MarkToBase { marks, bases } => {
            GeneratedRules::MarkToBase { marks: pick(marks, ids, |m| m.0), bases: pick(bases, ids, |b| b.0) }
        }
        GeneratedRules::MarkToMark { marks, bases } => {
            GeneratedRules::MarkToMark { marks: pick(marks, ids, |m| m.0), bases: pick(bases, ids, |b| b.0) }
        }
        GeneratedRules::MarkToLigature { marks, ligatures } => {
            GeneratedRules::MarkToLigature { marks: pick(marks, ids, |m| m.0), ligatures: pick(ligatures, ids, |l| l.0) }
        }
        GeneratedRules::Cursive { glyphs } => GeneratedRules::Cursive { glyphs: pick(glyphs, ids, |g| g.0) },
    })
}

/// The kerning's and the mark writer's lookups in one list: the mark writer's leading cursive
/// lookups, the kerning, then the other mark lookups; feature indices moved to match.
fn merge(kern: GeneratedLookups, marks: GeneratedLookups) -> GeneratedLookups {
    if kern.lookups.is_empty() {
        return GeneratedLookups { glyph_classes: marks.glyph_classes, carets: marks.carets, ..marks };
    }
    let curs = leading_cursive(&marks);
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
