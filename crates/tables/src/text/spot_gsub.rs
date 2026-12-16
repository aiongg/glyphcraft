//! The `GSUB=raw` and `GSUB=names` listings (spot `-t GSUB=3` and `=4`): the stored structure of
//! the table, field by field, with glyph indices (`raw`) or with glyph indices and names
//! (`names`). Ported from AFDKO `c/spot/GSUB.c` (`GSUBDump`, `dumpSubtable` and the `dump*`
//! function of each lookup type; Apache-2.0, Copyright 2014 Adobe Systems Incorporated). The
//! shared structures are in [`super::spot_tto`].
//!
//! Level 3 is the lowest level that prints every field: level 2 leaves out the glyphs of
//! coverage tables and the values of class definitions. A subtable of an unknown lookup type or
//! format prints nothing, not even its header, as spot reads it as absent.

use super::Out;
use super::spot::{Names, header};
use super::spot_tto::Tto;
use crate::{Result, TablesError};

const W: &str = "GSUB";

/// Most Extension subtables one subtable may pass through. spot follows them without a limit.
const MAX_EXTENSION_DEPTH: usize = 8;

/// `GSUB=3` (`names` is `None`) or `GSUB=4`.
pub(super) fn gsub(d: &[u8], offset: u32, names: Option<&Names>, out: &mut Out) -> Result<()> {
    let mut t = Tto { d, what: W, names, out };
    let version = t.u32(0)?;
    let scripts = t.u16(4)?;
    let features = t.u16(6)?;
    let lookups = t.u16(8)?;
    let empty = scripts == 0 || features == 0;
    if !empty {
        t.feature_list_warnings(features)?;
    }
    t.line(&header("GSUB", offset))?;
    t.line(&format!("Version    ={}.{} ({version:08x})", version >> 16, (version >> 12) & 0xf))?;
    t.line(&format!("ScriptList ={scripts:04x}"))?;
    t.line(&format!("FeatureList={features:04x}"))?;
    t.line(&format!("LookupList ={lookups:04x}"))?;
    if empty {
        // spot reads no lists from such a table and prints them empty.
        t.line(&format!("--- ScriptList ({scripts:04x})"))?;
        t.line("ScriptCount=0")?;
        t.line("--- ScriptRecord[index]={ScriptTag,Script}")?;
        t.line("")?;
        t.line("")?;
        t.line(&format!("--- FeatureList ({features:04x})"))?;
        t.line("FeatureCount=0")?;
        t.line("--- FeatureRecord[index]={FeatureTag,Feature}")?;
        t.line("")?;
        t.line(&format!("--- LookupList ({lookups:04x})"))?;
        t.line("LookupCount=0")?;
        t.line("--- Lookup[index]=offset")?;
        return t.line("");
    }
    t.script_list(scripts)?;
    t.feature_list(features)?;
    let mut prev_offset = 0u32;
    t.lookup_list(lookups, &mut |t, s| subtable(t, s.lookup_type, s.index, u32::from(s.offset), s.at, &mut prev_offset, 0))
}

/// Whether spot reads the subtable at `at` as present: a known lookup type and format.
fn present(t: &Tto, lookup_type: u16, at: usize) -> Result<bool> {
    let format = t.u16(at)?;
    Ok(match lookup_type {
        1 => format == 1 || format == 2,
        2 | 3 | 4 | 7 | 8 => format == 1,
        5 | 6 => (1..=3).contains(&format),
        _ => false,
    })
}

/// One subtable: spot's `dumpSubtable`. `prev_offset` is spot's offset of the outermost
/// subtable, which it adds to an Extension's target offset for the header of the target.
fn subtable(t: &mut Tto, lookup_type: u16, index: usize, offset: u32, at: usize, prev_offset: &mut u32, depth: usize) -> Result<()> {
    if depth > MAX_EXTENSION_DEPTH {
        return Err(TablesError::TooLarge { what: "the Extension subtables one 'GSUB' subtable passes through", limit: MAX_EXTENSION_DEPTH });
    }
    if !present(t, lookup_type, at)? {
        return Ok(());
    }
    let shown = if *prev_offset != 0 {
        offset.wrapping_add(*prev_offset)
    } else {
        *prev_offset = offset;
        offset
    };
    t.line(&format!("--- Subtable [{index}] ({shown:08x})"))?;
    let format = t.u16(at)?;
    match lookup_type {
        1 => single(t, at, format)?,
        2 => sequences(t, at, "MultipleSubst", ["SequenceCount=", "Sequence", "Substitute"])?,
        3 => sequences(t, at, "AlternateSubst", ["AlternateSetCount=", "AlternateSet", "Alternate"])?,
        4 => ligature(t, at)?,
        5 => context(t, at, format)?,
        6 => chain(t, at, format)?,
        7 => {
            t.line("--- ExtensionSubst")?;
            let inner_type = t.u16(at + 2)?;
            let inner = t.u32(at + 4)?;
            t.line("SubstFormat = 1")?;
            t.line(&format!("LookupType  = {inner_type}"))?;
            t.line(&format!("Offset      = {inner:08x}"))?;
            let inner_at = at.checked_add(inner as usize).ok_or_else(|| super::spot::cut(W))?;
            subtable(t, inner_type, index, inner, inner_at, prev_offset, depth + 1)?;
        }
        _ => reverse(t, at)?,
    }
    t.line(" ")?;
    *prev_offset = 0;
    Ok(())
}

/// The glyph list header: `--- {what}[index]=glyphId`, with ` glyphName/CID` at level 4.
fn glyph_header(t: &mut Tto, what: &str) -> Result<()> {
    if t.names.is_some() { t.line(&format!("--- {what}[index]=glyphId glyphName/CID")) } else { t.line(&format!("--- {what}[index]=glyphId")) }
}

fn single(t: &mut Tto, at: usize, format: u16) -> Result<()> {
    t.line("--- SingleSubst")?;
    let coverage = t.u16(at + 2)?;
    if format == 1 {
        t.line("SubstFormat =1")?;
        t.line(&format!("Coverage    ={coverage:04x}"))?;
        t.line(&format!("DeltaGlyphId={}", t.u16(at + 4)? as i16))?;
        return t.coverage(at, coverage);
    }
    let count = t.u16(at + 4)?;
    t.line("SubstFormat=2")?;
    t.line(&format!("Coverage   ={coverage:04x}"))?;
    t.line(&format!("GlyphCount ={}", count as i16))?;
    glyph_header(t, "Substitute")?;
    for i in 0..usize::from(count) {
        let gid = t.u16(at + 6 + 2 * i)?;
        t.glyph_item(i, gid)?;
    }
    t.line("")?;
    t.coverage(at, coverage)
}

/// Multiple and Alternate substitution, which share their layout: a coverage table and one
/// glyph list per covered glyph. `labels`: the count label, the list name and the glyph name.
fn sequences(t: &mut Tto, at: usize, title: &str, labels: [&str; 3]) -> Result<()> {
    let [count_label, list, item] = labels;
    t.line(&format!("--- {title}"))?;
    let coverage = t.u16(at + 2)?;
    let count = usize::from(t.u16(at + 4)?);
    t.line("SubstFormat  =1")?;
    t.line(&format!("Coverage     ={coverage:04x}"))?;
    t.line(&format!("{count_label}{count}"))?;
    t.line(&format!("--- {list}[index]=offset"))?;
    t.offsets(at + 6, count)?;
    for i in 0..count {
        let set = t.u16(at + 6 + 2 * i)?;
        let p = at + usize::from(set);
        t.line(&format!("--- {list} ({set:04x})"))?;
        let glyphs = usize::from(t.u16(p)?);
        t.line(&format!("GlyphCount={glyphs}"))?;
        glyph_header(t, item)?;
        for j in 0..glyphs {
            let gid = t.u16(p + 2 + 2 * j)?;
            t.glyph_item(j, gid)?;
        }
        t.line("")?;
    }
    t.coverage(at, coverage)
}

fn ligature(t: &mut Tto, at: usize) -> Result<()> {
    t.line("--- LigatureSubst")?;
    let coverage = t.u16(at + 2)?;
    let count = usize::from(t.u16(at + 4)?);
    t.line("SubstFormat=1")?;
    t.line(&format!("Coverage   ={coverage:04x}"))?;
    t.line(&format!("LigSetCount={count}"))?;
    t.line("--- LigatureSet[index]=offset")?;
    t.offsets(at + 6, count)?;
    for i in 0..count {
        let set_offset = t.u16(at + 6 + 2 * i)?;
        let set = at + usize::from(set_offset);
        t.line(&format!("--- LigatureSet ({set_offset:04x})"))?;
        let ligatures = usize::from(t.u16(set)?);
        t.line(&format!("LigatureCount={ligatures}"))?;
        t.line("--- Ligature[index]=offset")?;
        t.offsets(set + 2, ligatures)?;
        for j in 0..ligatures {
            let lig_offset = t.u16(set + 2 + 2 * j)?;
            let lig = set + usize::from(lig_offset);
            t.line(&format!("--- Ligature ({lig_offset:04x})"))?;
            let glyph = t.u16(lig)?;
            let components = t.u16(lig + 2)?;
            if t.names.is_some() {
                let name = t.glyph_name(u32::from(glyph));
                t.line(&format!("LigGlyphId ={glyph} ({name})"))?;
            } else {
                t.line(&format!("LigGlyphId ={glyph}"))?;
            }
            t.line(&format!("CompCount={components}"))?;
            glyph_header(t, "Component")?;
            for k in 0..usize::from(components.saturating_sub(1)) {
                let gid = t.u16(lig + 4 + 2 * k)?;
                t.glyph_item(k, gid)?;
            }
            t.line("")?;
        }
    }
    t.coverage(at, coverage)
}

/// The input glyphs or classes of a rule: entries 1 to `count - 1`, read from `at`.
fn inputs(t: &mut Tto, at: usize, count: u16, glyphs: bool) -> Result<()> {
    for j in 1..usize::from(count) {
        let v = t.u16(at + 2 * (j - 1))?;
        if glyphs {
            t.glyph_item(j, v)?;
        } else {
            t.push(&format!("[{j}]={v} "))?;
        }
    }
    t.line("")
}

fn context(t: &mut Tto, at: usize, format: u16) -> Result<()> {
    t.line("--- ContextSubst")?;
    match format {
        1 => {
            let coverage = t.u16(at + 2)?;
            let count = usize::from(t.u16(at + 4)?);
            t.line("SubstFormat    =1")?;
            t.line(&format!("Coverage       ={coverage:04x}"))?;
            t.line(&format!("SubRuleSetCount={count}"))?;
            t.line("--- SubRuleSet[index]=offset")?;
            t.offsets(at + 6, count)?;
            for i in 0..count {
                // spot prints every set, a null offset too (it then reads the subtable itself).
                let set_offset = t.u16(at + 6 + 2 * i)?;
                t.line(&format!("--- SubRuleSet ({set_offset:04x})"))?;
                rule_set(t, at + usize::from(set_offset), false)?;
            }
            t.coverage(at, coverage)
        }
        2 => {
            let coverage = t.u16(at + 2)?;
            let class_def = t.u16(at + 4)?;
            let count = usize::from(t.u16(at + 6)?);
            t.line("SubstFormat   =2")?;
            t.line(&format!("Coverage      ={coverage:04x}"))?;
            t.line(&format!("ClassDef      ={class_def:04x}"))?;
            t.line(&format!("SubClassSetCnt={count}"))?;
            t.line("--- SubClassSet[index]=offset")?;
            t.offsets(at + 8, count)?;
            for i in 0..count {
                let set_offset = t.u16(at + 8 + 2 * i)?;
                if set_offset != 0 {
                    t.line(&format!("--- SubClassSet ({set_offset:04x})"))?;
                    rule_set(t, at + usize::from(set_offset), true)?;
                }
            }
            t.coverage(at, coverage)?;
            t.class_def(at, class_def)
        }
        _ => {
            let glyphs = usize::from(t.u16(at + 2)?);
            let records = usize::from(t.u16(at + 4)?);
            t.line("SubstFormat   =3")?;
            t.line(&format!("GlyphCount ={glyphs}"))?;
            t.line("--- CoverageArray[index]=offset")?;
            t.offsets(at + 6, glyphs)?;
            for i in 0..glyphs {
                let coverage = t.u16(at + 6 + 2 * i)?;
                t.coverage(at, coverage)?;
            }
            t.line(&format!("SubstCount ={records}"))?;
            t.line("--- SubstLookupRecord[index]=(SequenceIndex,LookupListIndex)")?;
            t.lookup_records(at + 6 + 2 * glyphs, records)
        }
    }
}

/// A rule set of a Context subtable: format 1 (glyph rules) or format 2 (`classes`).
fn rule_set(t: &mut Tto, set: usize, classes: bool) -> Result<()> {
    let (count_label, list, sequence) =
        if classes { ("SubClassRuleCnt=", "SubClassRule", "GlyphSequenceIndex") } else { ("SubRuleCount=", "SubRule", "SequenceIndex") };
    let count = usize::from(t.u16(set)?);
    t.line(&format!("{count_label}{count}"))?;
    t.line(&format!("--- {list}[index]=offset"))?;
    t.offsets(set + 2, count)?;
    for i in 0..count {
        let rule_offset = t.u16(set + 2 + 2 * i)?;
        let rule = set + usize::from(rule_offset);
        t.line(&format!("--- {list} ({rule_offset:04x})"))?;
        let glyphs = t.u16(rule)?;
        let records = usize::from(t.u16(rule + 2)?);
        t.line(&format!("GlyphCount={glyphs}"))?;
        t.line(if classes { "--- Input[index]=classId" } else { "--- Input[index]=glyphId" })?;
        inputs(t, rule + 4, glyphs, !classes)?;
        t.line(&format!("SubstCount={records}"))?;
        t.line(&format!("--- SubstLookupRecord[index]=({sequence},LookupListIndex)"))?;
        let records_at = rule + 4 + 2 * usize::from(glyphs.saturating_sub(1));
        t.lookup_records(records_at, records)?;
    }
    Ok(())
}

fn chain(t: &mut Tto, at: usize, format: u16) -> Result<()> {
    t.line("--- ChainingContextSubst")?;
    match format {
        1 => {
            let coverage = t.u16(at + 2)?;
            let count = usize::from(t.u16(at + 4)?);
            t.line("SubstFormat    =1")?;
            t.line(&format!("Coverage       ={coverage:04x}"))?;
            t.line(&format!("ChainSubRuleSetCount={count}"))?;
            t.line("--- ChainSubRuleSet[index]=offset")?;
            t.offsets(at + 6, count)?;
            for i in 0..count {
                let set_offset = t.u16(at + 6 + 2 * i)?;
                t.line(&format!("--- ChainSubRuleSet ({set_offset:04x})"))?;
                chain_rule_set(t, at + usize::from(set_offset), false)?;
            }
            t.coverage(at, coverage)
        }
        2 => {
            let coverage = t.u16(at + 2)?;
            let backtrack = t.u16(at + 4)?;
            let input = t.u16(at + 6)?;
            let lookahead = t.u16(at + 8)?;
            let count = usize::from(t.u16(at + 10)?);
            t.line("SubstFormat   =2")?;
            t.line(&format!("Coverage      ={coverage:04x}"))?;
            t.line(&format!("BackTrackClassDef      ={backtrack:04x}"))?;
            t.line(&format!("InputClassDef      ={input:04x}"))?;
            t.line(&format!("LookAheadClassDef      ={lookahead:04x}"))?;
            t.line(&format!("ChainSubClassSetCnt={count}"))?;
            t.line("--- ChainSubClassSet[index]=offset")?;
            t.offsets(at + 12, count)?;
            for i in 0..count {
                let set_offset = t.u16(at + 12 + 2 * i)?;
                if set_offset != 0 {
                    t.line(&format!("--- ChainSubClassSet ({set_offset:04x})"))?;
                    chain_rule_set(t, at + usize::from(set_offset), true)?;
                }
            }
            t.coverage(at, coverage)?;
            if backtrack != 0 {
                t.class_def(at, backtrack)?;
            }
            t.class_def(at, input)?;
            if lookahead != 0 {
                t.class_def(at, lookahead)?;
            }
            Ok(())
        }
        _ => {
            t.line("SubstFormat   =3")?;
            let mut p = at + 2;
            for (label, list) in [("Backtrack", "BacktrackCoverageArray"), ("Input", "InputCoverageArray"), ("Lookahead", "LookaheadCoverageArray")] {
                p = coverage_array(t, at, p, label, list)?;
            }
            let records = usize::from(t.u16(p)?);
            t.line(&format!("SubstCount ={records}"))?;
            t.line("--- SubstLookupRecord[index]=(SequenceIndex,LookupListIndex)")?;
            t.lookup_records(p + 2, records)
        }
    }
}

/// A counted array of coverage offsets at `p` (from `base`): the count, the offsets and each
/// coverage table. Returns where the data after the array starts.
fn coverage_array(t: &mut Tto, base: usize, p: usize, label: &str, list: &str) -> Result<usize> {
    let count = usize::from(t.u16(p)?);
    t.line(&format!("{label}GlyphCount ={count}"))?;
    t.line(&format!("--- {list}[index]=offset"))?;
    t.offsets(p + 2, count)?;
    for i in 0..count {
        let coverage = t.u16(p + 2 + 2 * i)?;
        t.coverage(base, coverage)?;
    }
    Ok(p + 2 + 2 * count)
}

/// A rule set of a Chaining Context subtable: format 1 (glyph rules) or format 2 (`classes`).
fn chain_rule_set(t: &mut Tto, set: usize, classes: bool) -> Result<()> {
    let (count_label, list, sequence) = if classes {
        ("ChainSubClassRuleCnt=", "ChainSubClassRule", "GlyphSequenceIndex")
    } else {
        ("ChainSubRuleCount=", "ChainSubRule", "SequenceIndex")
    };
    let id = if classes { "classId" } else { "glyphId" };
    let count = usize::from(t.u16(set)?);
    t.line(&format!("{count_label}{count}"))?;
    t.line(&format!("--- {list}[index]=offset"))?;
    t.offsets(set + 2, count)?;
    for i in 0..count {
        let rule_offset = t.u16(set + 2 + 2 * i)?;
        let mut p = set + usize::from(rule_offset);
        t.line(&format!("--- {list} ({rule_offset:04x})"))?;
        let backtrack = usize::from(t.u16(p)?);
        t.line(&format!("BacktrackGlyphCount={backtrack}"))?;
        // spot prints no list header for the backtrack glyphs of a glyph rule.
        if classes {
            t.line(&format!("--- Backtrack[index]={id}"))?;
        }
        for j in 0..backtrack {
            let v = t.u16(p + 2 + 2 * j)?;
            item(t, j, v, !classes)?;
        }
        t.line("")?;
        p += 2 + 2 * backtrack;
        let input = t.u16(p)?;
        t.line(&format!("InputGlyphCount={input}"))?;
        t.line(&format!("--- Input[index]={id}"))?;
        inputs(t, p + 2, input, !classes)?;
        p += 2 + 2 * usize::from(input.saturating_sub(1));
        let lookahead = usize::from(t.u16(p)?);
        t.line(&format!("LookaheadGlyphCount={lookahead}"))?;
        t.line(&format!("--- Lookahead[index]={id}"))?;
        for j in 0..lookahead {
            let v = t.u16(p + 2 + 2 * j)?;
            item(t, j, v, !classes)?;
        }
        t.line("")?;
        p += 2 + 2 * lookahead;
        let records = usize::from(t.u16(p)?);
        t.line(&format!("SubstCount={records}"))?;
        t.line(&format!("--- SubstLookupRecord[index]=({sequence},LookupListIndex)"))?;
        t.lookup_records(p + 2, records)?;
    }
    Ok(())
}

/// A glyph (with its name at level 4) or a class value.
fn item(t: &mut Tto, j: usize, v: u16, glyph: bool) -> Result<()> {
    if glyph { t.glyph_item(j, v) } else { t.push(&format!("[{j}]={v} ")) }
}

fn reverse(t: &mut Tto, at: usize) -> Result<()> {
    let coverage = t.u16(at + 2)?;
    t.line("SubstFormat   =1")?;
    t.line(&format!("Coverage       ={coverage:04x}"))?;
    t.coverage(at, coverage)?;
    let mut p = at + 4;
    for (label, list) in [("Backtrack", "BacktrackCoverageArray"), ("Lookahead", "LookaheadCoverageArray")] {
        p = coverage_array(t, at, p, label, list)?;
    }
    t.line("")?;
    let glyphs = usize::from(t.u16(p)?);
    t.line(&format!("GlyphCount ={glyphs}"))?;
    t.line("--- Substitutions")?;
    for i in 0..glyphs {
        let gid = t.u16(p + 2 + 2 * i)?;
        t.glyph_item(i, gid)?;
    }
    t.line("")
}
