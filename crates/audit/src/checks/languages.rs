//! `check.layout.languageShaping`: rules drawn from the built-in language data (the main letters
//! of `glyphdata::sets`), run on every language the font nearly covers:
//!
//! - an exemplar character the font does not map;
//! - an exemplar sequence with a combining mark that shapes to .notdef;
//! - a non-spacing mark of such a sequence that stays in its default place, in a font with a
//!   `mark` feature;
//! - a letter of a joining script whose glyph in context is that of the letter alone;
//! - for a language that writes İ, a small-cap i that is the same as in English, although the
//!   glyph data names a localised one (`i.loclTRK`).
//!
//! Languages with the same fault, letter for letter, share one result: hundreds of languages are
//! written with nearly the same letters.

use std::collections::{BTreeMap, HashMap, HashSet};

use glyphcraft_model::glyphdata::sets::{self, Language};
use glyphcraft_model::glyphdata::{GeneralCategory, GlyphData};
use read_fonts::TableProvider;
use read_fonts::tables::gpos::{MarkBasePosFormat1, MarkLigPosFormat1, MarkMarkPosFormat1, PositionSubtables};
use read_fonts::types::{GlyphId, Tag};

use super::components::Names;
use super::kerning::{cmap_mappings, glyph_label};
use super::layout::{Budget, attaches_to};
use crate::data::joining::{Joining, joining};
use crate::services::{ShapeRequest, ShapedGlyph};
use crate::{BinaryCtx, Hit, Location, Params, Sink, Threshold};

/// `minCoverage`: the share of a language's exemplar characters the font must map for the
/// language to be examined.
pub(crate) const MIN_COVERAGE: Threshold = Threshold {
    name: "minCoverage",
    default: 0.9,
    min: 0.5,
    max: 1.0,
    doc: "Share of a language's exemplar characters the font must map for the language to be examined.",
};

/// Characters, sequences or letters one message lists before it counts the rest.
const MAX_LISTED: usize = 20;
/// Languages one message names before it counts the rest.
const MAX_NAMED: usize = 20;
/// Longest shaped sequence examined for unattached marks.
const MAX_MARKED_GLYPHS: usize = 32;
/// Most mark attachment subtables read from one `GPOS`.
const MAX_ATTACHMENTS: usize = 4096;
const ZWJ: char = '\u{200D}';

/// One mark attachment subtable.
enum Attachment<'a> {
    Base(MarkBasePosFormat1<'a>),
    Mark(MarkMarkPosFormat1<'a>),
    Ligature(MarkLigPosFormat1<'a>),
}

impl Attachment<'_> {
    /// Whether the subtable gives `mark` an anchor to attach to on `other`.
    fn pairs(&self, other: u32, mark: u32) -> bool {
        let covered = GlyphId::new(mark);
        match self {
            Self::Base(sub) => sub.mark_coverage().ok().and_then(|c| c.get(covered)).is_some_and(|i| attaches_to(sub, other)(usize::from(i))),
            Self::Mark(sub) => {
                let class = sub
                    .mark1_coverage()
                    .ok()
                    .and_then(|c| c.get(covered))
                    .and_then(|i| sub.mark1_array().ok()?.mark_records().get(usize::from(i)).map(|r| usize::from(r.mark_class())));
                let under = sub.mark2_coverage().ok().and_then(|c| c.get(GlyphId::new(other)));
                let (Some(class), Some(under)) = (class, under) else { return false };
                let Some(record) = sub.mark2_array().ok().and_then(|a| a.mark2_records().get(usize::from(under)).ok()) else { return false };
                record.mark2_anchor_offsets().get(class).is_some_and(|o| !o.get().is_null())
            }
            Self::Ligature(sub) => {
                let class = sub
                    .mark_coverage()
                    .ok()
                    .and_then(|c| c.get(covered))
                    .and_then(|i| sub.mark_array().ok()?.mark_records().get(usize::from(i)).map(|r| usize::from(r.mark_class())));
                let under = sub.ligature_coverage().ok().and_then(|c| c.get(GlyphId::new(other)));
                let (Some(class), Some(under)) = (class, under) else { return false };
                let Some(ligature) = sub.ligature_array().ok().and_then(|a| a.ligature_attaches().get(usize::from(under)).ok()) else {
                    return false;
                };
                ligature
                    .component_records()
                    .iter()
                    .filter_map(Result::ok)
                    .any(|c| c.ligature_anchor_offsets().get(class).is_some_and(|o| !o.get().is_null()))
            }
        }
    }
}

/// The mark attachment subtables, when `GPOS` has a `mark` feature; `Err` when the lookup list
/// is too large to read.
fn attachments<'a>(ctx: &BinaryCtx<'a>) -> Result<Option<Vec<Attachment<'a>>>, String> {
    let Ok(gpos) = ctx.font.gpos() else { return Ok(None) };
    let mark = Tag::new(b"mark");
    if !gpos.feature_list().is_ok_and(|f| f.feature_records().iter().any(|r| r.feature_tag() == mark)) {
        return Ok(None);
    }
    let mut out = Vec::new();
    let Ok(lookups) = gpos.lookup_list() else { return Ok(Some(out)) };
    let mut budget = Budget::new();
    for lookup in lookups.lookups().iter().filter_map(Result::ok) {
        if !budget.take_gpos_lookup(&lookup) {
            return Err(Budget::reason());
        }
        let room = MAX_ATTACHMENTS.saturating_sub(out.len());
        match lookup.subtables() {
            Ok(PositionSubtables::MarkToBase(subs)) => out.extend(subs.iter().take(room).filter_map(Result::ok).map(Attachment::Base)),
            Ok(PositionSubtables::MarkToMark(subs)) => out.extend(subs.iter().take(room).filter_map(Result::ok).map(Attachment::Mark)),
            Ok(PositionSubtables::MarkToLig(subs)) => out.extend(subs.iter().take(room).filter_map(Result::ok).map(Attachment::Ligature)),
            _ => {}
        }
        if out.len() >= MAX_ATTACHMENTS {
            return Err(format!("GPOS holds more than {MAX_ATTACHMENTS} mark attachment subtables"));
        }
    }
    Ok(Some(out))
}

/// A letter, the request that shapes it alone, and those that shape it in each context.
type LetterRequests = (char, usize, Vec<(&'static str, usize)>);

/// What the requests of one language test.
struct Tests<'s> {
    language: &'s Language,
    /// A sequence, its non-spacing mark glyphs, and its request.
    sequences: Vec<(&'s str, Vec<u32>, usize)>,
    letters: Vec<LetterRequests>,
    /// The requests shaping a small-cap i in this language and in English.
    small_i: Option<(usize, usize)>,
}

struct Plan<'a> {
    cmap: BTreeMap<u32, u32>,
    data: &'a GlyphData,
    smcp: bool,
    requests: Vec<ShapeRequest>,
}

impl Plan<'_> {
    fn request(&mut self, text: String, language: &str, features: &[(&str, u32)]) -> usize {
        self.requests.push(ShapeRequest {
            text,
            language: Some(language.to_string()),
            direction: Some("auto".into()),
            features: features.iter().map(|(t, v)| (t.to_string(), *v)).collect(),
            ..ShapeRequest::default()
        });
        self.requests.len().saturating_sub(1)
    }

    fn tests<'s>(&mut self, language: &'s Language) -> Tests<'s> {
        use GeneralCategory as G;
        let mut tests = Tests { language, sequences: Vec::new(), letters: Vec::new(), small_i: None };
        for sequence in &language.sequences {
            let is_mark = |c: char| matches!(self.data.general_category(u32::from(c)), G::Mn | G::Mc | G::Me);
            if !sequence.chars().any(is_mark) {
                continue;
            }
            // Overlays (combining class 1) lie where they are drawn.
            let marks = sequence
                .chars()
                .map(u32::from)
                .filter(|c| self.data.general_category(*c) == G::Mn && self.data.canonical_combining_class(*c) != 1)
                .filter_map(|c| self.cmap.get(&c).copied())
                .collect();
            let at = self.request(sequence.clone(), &language.id, &[]);
            tests.sequences.push((sequence, marks, at));
        }
        for &cp in &language.characters {
            let Some(joins) = joining(cp) else { continue };
            let Some(letter) = char::from_u32(cp) else { continue };
            if !self.cmap.contains_key(&cp) || !matches!(self.data.general_category(cp), G::Lu | G::Ll | G::Lo) {
                continue;
            }
            let contexts: &[(&str, bool, bool)] = match joins {
                // Alef maksura ends a word, except in the Turkic languages that write it for a vowel.
                Joining::Dual if cp == 0x0649 && !["ug", "kk", "ky"].iter().any(|l| language.id.starts_with(l)) => &[("fina", true, false)],
                Joining::Dual => &[("init", false, true), ("medi", true, true), ("fina", true, false)],
                Joining::Right => &[("fina", true, false)],
                Joining::Left => &[("init", false, true)],
            };
            let alone = self.request(letter.to_string(), &language.id, &[]);
            let in_context = contexts
                .iter()
                .map(|&(form, before, after)| {
                    let mut text = String::new();
                    if before {
                        text.push(ZWJ);
                    }
                    text.push(letter);
                    if after {
                        text.push(ZWJ);
                    }
                    (form, self.request(text, &language.id, &[]))
                })
                .collect();
            tests.letters.push((letter, alone, in_context));
        }
        let writes = |c: char| language.characters.binary_search(&u32::from(c)).is_ok();
        if self.smcp && writes('\u{130}') && writes('i') && self.cmap.contains_key(&u32::from('i')) {
            let own = self.request("i".into(), &language.id, &[("smcp", 1)]);
            let english = self.request("i".into(), "en", &[("smcp", 1)]);
            tests.small_i = Some((own, english));
        }
        tests
    }
}

pub(crate) fn language_shaping(ctx: &BinaryCtx<'_>, params: &Params<'_>, sink: &mut Sink) {
    let sets = match sets::builtin() {
        Ok(sets) => sets,
        Err(e) => return sink.skip(format!("the built-in language data cannot be read: {e}")),
    };
    let data = match GlyphData::new() {
        Ok(data) => data,
        Err(e) => return sink.skip(format!("the glyph database cannot be read: {e}")),
    };
    let smcp_tag = Tag::new(b"smcp");
    let smcp =
        ctx.font.gsub().ok().and_then(|g| g.feature_list().ok()).is_some_and(|f| f.feature_records().iter().any(|r| r.feature_tag() == smcp_tag));
    let mut plan = Plan { cmap: cmap_mappings(&ctx.font, true).into_iter().collect(), data: &data, smcp, requests: Vec::new() };
    let min = params.get(&MIN_COVERAGE);
    let mut planned = Vec::new();
    let mut lacking = Findings::default();
    for language in &sets.languages {
        let missing: Vec<u32> = language.characters.iter().copied().filter(|c| !plan.cmap.contains_key(c)).collect();
        let total = language.characters.len();
        let mapped = total.saturating_sub(missing.len());
        if total == 0 || (mapped as f64) < min * total as f64 {
            continue;
        }
        if !missing.is_empty() {
            let list: Vec<String> = missing.iter().map(|&c| character(c)).collect();
            lacking.add(&MISSING, language, list);
        }
        planned.push(plan.tests(language));
    }
    lacking.report(sink);
    if plan.requests.is_empty() {
        return;
    }
    let shaped = match ctx.services.shape_all(ctx.shaper_bytes(), &plan.requests) {
        Ok(shaped) => shaped,
        Err(e) => return sink.skip(e.reason),
    };
    let attach = match attachments(ctx) {
        Ok(found) => found,
        Err(reason) => {
            sink.skip(reason);
            None
        }
    };

    let names = Names::new(&ctx.font);
    let classes = ctx.font.gdef().ok().and_then(|g| g.glyph_class_def()).and_then(Result::ok);
    let is_mark_class = |g: u32| classes.as_ref().is_some_and(|c| c.get(GlyphId::new(g)) == 3);
    let ignorable: HashSet<u32> = [ZWJ, ' '].iter().filter_map(|&c| plan.cmap.get(&u32::from(c)).copied()).collect();
    let output = |at: usize| shaped.get(at).map(Vec::as_slice).unwrap_or_default();
    let visible = |at: usize| output(at).iter().map(|g| g.glyph_id).filter(|g| !ignorable.contains(g)).collect::<Vec<u32>>();

    let mut findings = Findings::default();
    for tests in &planned {
        let language = tests.language;
        let mut notdef = Vec::new();
        let mut unattached = Vec::new();
        for (sequence, marks, at) in &tests.sequences {
            let glyphs = output(*at);
            if glyphs.iter().any(|g| g.glyph_id == 0) {
                notdef.push(spelled(sequence));
                continue;
            }
            let Some(attach) = &attach else { continue };
            if glyphs.len() > MAX_MARKED_GLYPHS {
                continue;
            }
            let stays = |(i, g): (usize, &ShapedGlyph)| {
                let mark = marks.contains(&g.glyph_id) || (is_mark_class(g.glyph_id) && g.x_advance == 0);
                // An offset of nothing can also be what the anchors give.
                mark && g.x_offset == 0
                    && g.y_offset == 0
                    && !glyphs.iter().enumerate().any(|(j, other)| i != j && attach.iter().any(|a| a.pairs(other.glyph_id, g.glyph_id)))
            };
            if glyphs.len() > 1
                && let Some((_, g)) = glyphs.iter().enumerate().find(|&p| stays(p))
            {
                unattached.push(format!("{} ({})", spelled(sequence), glyph_label(ctx, &names, g.glyph_id)));
            }
        }
        let mut unjoined = Vec::new();
        for (letter, alone, contexts) in &tests.letters {
            let isolated = visible(*alone);
            let forms: Vec<&str> = contexts.iter().filter(|(_, at)| visible(*at) == isolated).map(|(form, _)| *form).collect();
            if !forms.is_empty() {
                unjoined.push(format!("{} ({})", character(u32::from(*letter)), forms.join(", ")));
            }
        }
        findings.add(&NOTDEF, language, notdef);
        findings.add(&UNATTACHED, language, unattached);
        findings.add(&UNJOINED, language, unjoined);
        if let Some((own, english)) = tests.small_i {
            let plain: Vec<u32> = plan.cmap.get(&u32::from('i')).into_iter().copied().collect();
            // Where small caps leave i alone, there is no small-cap i to localise.
            if visible(english) != plain && visible(own) == visible(english) {
                findings.add(&UNLOCALISED, language, vec![character(u32::from('i'))]);
            }
        }
    }
    findings.report(sink);
}

fn character(cp: u32) -> String {
    match char::from_u32(cp) {
        Some(c) => format!("{c} U+{cp:04X}"),
        None => format!("U+{cp:04X}"),
    }
}

/// A sequence with its code points, which tell look-alikes apart.
fn spelled(sequence: &str) -> String {
    let points: Vec<String> = sequence.chars().map(|c| format!("U+{:04X}", u32::from(c))).collect();
    format!("{sequence} {}", points.join(" "))
}

/// A rule: the code of its results, the table at fault, and what its message says of the letters.
struct Rule {
    code: &'static str,
    table: &'static str,
    what: &'static str,
}

const MISSING: Rule = Rule { code: "missing-exemplars", table: "cmap", what: "the font does not map" };
const NOTDEF: Rule = Rule { code: "sequence-notdef", table: "cmap", what: "these sequences shape to .notdef" };
const UNATTACHED: Rule = Rule { code: "unattached-mark", table: "GPOS", what: "these marks are not attached" };
const UNJOINED: Rule = Rule { code: "unjoined-letter", table: "GSUB", what: "these letters keep their isolated form in context" };
const UNLOCALISED: Rule = Rule { code: "missing-localised-form", table: "GSUB", what: "small caps give the English form, without its dot, of" };

/// What the rules found: the letters at fault, with the languages it is the same for.
#[derive(Default)]
struct Findings<'s> {
    /// In the order they were found.
    found: Vec<(&'static Rule, Vec<String>, Vec<&'s Language>)>,
    /// The place in `found` by the rule's code and the letters.
    places: HashMap<(&'static str, Vec<String>), usize>,
}

impl<'s> Findings<'s> {
    fn add(&mut self, rule: &'static Rule, language: &'s Language, items: Vec<String>) {
        if items.is_empty() {
            return;
        }
        let at = *self.places.entry((rule.code, items.clone())).or_insert(self.found.len());
        match self.found.get_mut(at) {
            Some((_, _, languages)) => languages.push(language),
            None => self.found.push((rule, items, vec![language])),
        }
    }

    fn report(self, sink: &mut Sink) {
        for (rule, items, languages) in self.found {
            let named: Vec<String> = languages.iter().take(MAX_NAMED).map(|l| format!("{} ({})", l.name, l.id)).collect();
            let mut names = named.join(", ");
            let more = languages.len().saturating_sub(MAX_NAMED);
            if more > 0 {
                names = format!("{names} and {more} more {}", if more == 1 { "language" } else { "languages" });
            }
            let shown: Vec<&str> = items.iter().take(MAX_LISTED).map(String::as_str).collect();
            let mut list = shown.join(", ");
            let more = items.len().saturating_sub(MAX_LISTED);
            if more > 0 {
                list = format!("{list} and {more} more");
            }
            let place = Location { table: Some(rule.table.to_string()), ..Location::default() };
            let hit = Hit::new(rule.code, format!("{names}: {}: {list}.", rule.what)).place(place);
            sink.push(hit.data("count", items.len() as f64).data("languages", languages.len() as f64));
        }
    }
}
