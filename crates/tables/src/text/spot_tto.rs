//! The structures GSUB and GPOS share, as spot's text dumps print them (spot `-t GSUB=3`, `=4`):
//! the script list, the feature list with its feature parameters, the lookup list, coverage
//! tables and class definitions. Ported from AFDKO `c/spot/tto.c` (`ttoDumpScriptList`,
//! `ttoDumpFeatureList`, `dumpFeatureParams`, `ttoDumpLookupList`, `ttoDumpCoverage`,
//! `ttoDumpClass`; Apache-2.0, Copyright 2014 Adobe Systems Incorporated).
//!
//! spot reads the whole table into memory first and prints it afterwards; this module reads each
//! field as it prints it. A field past the end of the table is an error, where spot would read
//! whatever follows the table in the file. Every loop prints at least one item per step, so the
//! work is bounded by the size cap of [`Out`].

use super::Out;
use super::spot::{Names, tag_at, u16_at, u32_at};
use crate::Result;

/// The structure dump of one table.
pub(super) struct Tto<'a> {
    /// The table.
    pub(super) d: &'a [u8],
    /// The table's tag, for error messages.
    pub(super) what: &'static str,
    /// The glyph names at spot level 4; `None` prints glyph indices only (level 3).
    pub(super) names: Option<&'a Names>,
    pub(super) out: &'a mut Out,
}

/// A subtable of a lookup, handed to the table's own subtable dump.
pub(super) struct SubtableRef {
    pub(super) lookup_type: u16,
    pub(super) index: usize,
    /// The subtable's offset from the start of its lookup, as stored.
    pub(super) offset: u16,
    /// Where the subtable starts in the table.
    pub(super) at: usize,
}

/// The feature parameters spot printed last, so that a repeat is reported instead of printed.
struct SeenParams {
    tag: [u8; 4],
    /// `None` for parameters spot prints from freed memory, which match nothing.
    values: Option<Vec<u16>>,
    offset: u16,
}

impl Tto<'_> {
    pub(super) fn u16(&self, at: usize) -> Result<u16> {
        u16_at(self.d, at, self.what)
    }

    pub(super) fn u32(&self, at: usize) -> Result<u32> {
        u32_at(self.d, at, self.what)
    }

    pub(super) fn line(&mut self, s: &str) -> Result<()> {
        self.out.line(s)
    }

    pub(super) fn push(&mut self, s: &str) -> Result<()> {
        self.out.push(s)
    }

    pub(super) fn glyph_name(&self, gid: u32) -> String {
        self.names.map_or_else(|| gid.to_string(), |n| n.get(gid))
    }

    /// `[i]=gid ` at level 3, `[i]=gid (name) ` at level 4.
    pub(super) fn glyph_item(&mut self, i: usize, gid: u16) -> Result<()> {
        let s = match self.names {
            Some(n) => format!("[{i}]={gid} ({}) ", n.get(u32::from(gid))),
            None => format!("[{i}]={gid} "),
        };
        self.push(&s)
    }

    /// `[i]=hhhh ` for each of `count` stored offsets at `at`, then a newline.
    pub(super) fn offsets(&mut self, at: usize, count: usize) -> Result<()> {
        for i in 0..count {
            let v = self.u16(at + 2 * i)?;
            self.push(&format!("[{i}]={v:04x} "))?;
        }
        self.line("")
    }

    /// `[i]=(sequence,lookup) ` for each of `count` lookup records at `at`, then a newline.
    pub(super) fn lookup_records(&mut self, at: usize, count: usize) -> Result<()> {
        for i in 0..count {
            let r = at + 4 * i;
            let (seq, lookup) = (self.u16(r)?, self.u16(r + 2)?);
            self.push(&format!("[{i}]=({seq},{lookup}) "))?;
        }
        self.line("")
    }

    // ── Script list ──────────────────────────────────────────────────────────────────────────

    pub(super) fn script_list(&mut self, offset: u16) -> Result<()> {
        let list = usize::from(offset);
        self.line(&format!("--- ScriptList ({offset:04x})"))?;
        let count = usize::from(self.u16(list)?);
        self.line(&format!("ScriptCount={count}"))?;
        self.line("--- ScriptRecord[index]={ScriptTag,Script}")?;
        for i in 0..count {
            let rec = list + 2 + 6 * i;
            let tag = tag_at(self.d, rec, self.what)?;
            let script = self.u16(rec + 4)?;
            self.push(&format!("[{i}]={{{tag},{script:04x}}} "))?;
        }
        self.line("")?;
        for i in 0..count {
            let script = self.u16(list + 2 + 6 * i + 4)?;
            self.script(i, script, list + usize::from(script))?;
        }
        self.line("")
    }

    fn script(&mut self, which: usize, offset: u16, at: usize) -> Result<()> {
        self.line(&format!("--- Script [{which}] ({offset:04x})"))?;
        let default = self.u16(at)?;
        let count = usize::from(self.u16(at + 2)?);
        self.line(&format!("DefaultLangSys={default:04x}"))?;
        self.line(&format!("LangSysCount  ={count}"))?;
        if count > 0 {
            self.line("--- LangSysRecord[index]={LangSysTag,LangSys}")?;
        }
        for i in 0..count {
            let rec = at + 4 + 6 * i;
            let tag = tag_at(self.d, rec, self.what)?;
            let lang = self.u16(rec + 4)?;
            self.push(&format!("[{i}]={{{tag},{lang:04x}}} "))?;
        }
        self.line("")?;
        if default != 0 {
            self.lang_sys("-1", default, at + usize::from(default))?;
        }
        for i in 0..count {
            let lang = self.u16(at + 4 + 6 * i + 4)?;
            self.lang_sys(&i.to_string(), lang, at + usize::from(lang))?;
        }
        Ok(())
    }

    fn lang_sys(&mut self, which: &str, offset: u16, at: usize) -> Result<()> {
        self.line(&format!("--- LangSys [{which}] ({offset:04x})"))?;
        self.line(&format!("LookupOrder    ={:04x}", self.u16(at)?))?;
        self.line(&format!("ReqFeatureIndex={}", self.u16(at + 2)?))?;
        let count = usize::from(self.u16(at + 4)?);
        self.line(&format!("FeatureCount   ={count}"))?;
        self.line("--- FeatureIndex[index]=value")?;
        for i in 0..count {
            let v = self.u16(at + 6 + 2 * i)?;
            self.push(&format!("[{i}]={v} "))?;
        }
        self.line("")
    }

    // ── Feature list ─────────────────────────────────────────────────────────────────────────

    /// The lines spot prints while it reads the feature list, before the table header: one for
    /// each feature with parameters whose tag is not `size`, `cv..` or `ss..`.
    pub(super) fn feature_list_warnings(&mut self, offset: u16) -> Result<()> {
        let list = usize::from(offset);
        let count = usize::from(self.u16(list)?);
        for i in 0..count {
            let rec = list + 2 + 6 * i;
            let tag = self.tag(rec)?;
            let feature = list + usize::from(self.u16(rec + 4)?);
            if self.u16(feature)? != 0 && param_kind(tag).is_none() {
                self.line("Unknown tag with FeatureParam")?;
            }
        }
        Ok(())
    }

    pub(super) fn feature_list(&mut self, offset: u16) -> Result<()> {
        let list = usize::from(offset);
        self.line(&format!("--- FeatureList ({offset:04x})"))?;
        let count = usize::from(self.u16(list)?);
        self.line(&format!("FeatureCount={count}"))?;
        self.line("--- FeatureRecord[index]={FeatureTag,Feature}")?;
        for i in 0..count {
            let rec = list + 2 + 6 * i;
            let tag = tag_at(self.d, rec, self.what)?;
            let feature = self.u16(rec + 4)?;
            self.push(&format!("[{i}]={{'{tag}',{feature:04x}}} "))?;
            if i % 4 == 3 {
                self.line("")?;
            }
        }
        self.line("")?;
        let mut seen: Option<SeenParams> = None;
        for i in 0..count {
            let rec = list + 2 + 6 * i;
            let tag = self.tag(rec)?;
            let feature_offset = self.u16(rec + 4)?;
            let feature = list + usize::from(feature_offset);
            self.line(&format!("--- FeatureTable ({feature_offset:04x})"))?;
            let param = self.u16(feature)?;
            self.line(&format!("FeatureParam={param:04x}"))?;
            if param != 0 {
                self.feature_params(tag, list, feature_offset, param, &mut seen)?;
            }
            let lookups = usize::from(self.u16(feature + 2)?);
            self.line(&format!("LookupCount ={lookups}"))?;
            if lookups > 0 {
                self.line("--- LookupListIndex[index]=value")?;
                for j in 0..lookups {
                    let v = self.u16(feature + 4 + 2 * j)?;
                    self.push(&format!("[{j}]={v} "))?;
                }
                self.line("")?;
            }
        }
        Ok(())
    }

    fn tag(&self, at: usize) -> Result<[u8; 4]> {
        let b = self.d.get(at..at.saturating_add(4)).ok_or_else(|| super::spot::cut(self.what))?;
        <[u8; 4]>::try_from(b).map_err(|_| super::spot::cut(self.what))
    }

    fn words(&self, at: usize, n: usize) -> Result<Vec<u16>> {
        (0..n).map(|k| self.u16(at + 2 * k)).collect()
    }

    /// The parameters of a `size`, `ss..` or `cv..` feature, or the line saying they repeat
    /// those printed just before.
    fn feature_params(&mut self, tag: [u8; 4], list: usize, feature: u16, param: u16, seen: &mut Option<SeenParams>) -> Result<()> {
        let Some(kind) = param_kind(tag) else {
            // spot dereferences parameters it never read here and crashes; print nothing.
            return Ok(());
        };
        let at = list + usize::from(feature) + usize::from(param);
        // `size` parameters whose values look wrong are looked for where an old makeotf put
        // them, from the start of the feature list (flag 2), else kept as they are (flag 1).
        let compared = match kind {
            ParamKind::Size => 5,
            ParamKind::Stylistic => 2,
            ParamKind::CharVariant => 7,
        };
        let (values, size_flag) = match kind {
            ParamKind::Size => {
                let v = self.words(at, 5)?;
                if plausible_size(&v) {
                    (v, 0)
                } else {
                    let old = self.words(list + usize::from(param), 5)?;
                    let ok = plausible_size(&old);
                    (old, if ok { 2 } else { 1 })
                }
            }
            ParamKind::Stylistic => (self.words(at, 2)?, 0),
            ParamKind::CharVariant => (self.words(at, 7)?, 0),
        };
        // spot reads the characters of a `cv..` feature into a new block but keeps pointing at
        // the block it freed, so it prints whatever that memory holds; with glibc its first
        // word is never zero, and spot says the parameters are of no known kind.
        let freed = kind == ParamKind::CharVariant && values.get(6).is_some_and(|c| *c > 0);
        let kept = if freed { None } else { values.get(..compared).map(<[u16]>::to_vec) };
        if let Some(last) = seen.as_ref() {
            let same_kind = match kind {
                ParamKind::Size => last.tag == tag,
                _ => param_kind(last.tag) == Some(kind),
            };
            if same_kind && kept.is_some() && last.values == kept {
                let what = match kind {
                    ParamKind::Size => "optical size",
                    ParamKind::Stylistic => "stylistic alternate",
                    ParamKind::CharVariant => "character variant",
                };
                self.line("")?;
                return self.line(&format!(
                    "# Skipping {what} parameter block in feature '{}' offset {feature:04x}. It was previously reported for feature '{}' offset {:04x}.",
                    tag_text(tag),
                    tag_text(last.tag),
                    last.offset
                ));
            }
            *seen = None;
        }
        if seen.is_none() {
            *seen = Some(SeenParams { tag, values: kept, offset: feature });
        }
        let v = |k: usize| values.get(k).copied().unwrap_or(0);
        match kind {
            ParamKind::Size => {
                if size_flag == 1 {
                    self.line("Data at size feature offset does not look right.")?;
                } else if size_flag == 2 {
                    self.line("Using old incorrect FDK 1.6 rule for size feature FeatureParam offset.")?;
                }
                if size_flag != 1 {
                    self.line(&format!("   Offset: {param:04x}"))?;
                    self.line(&format!("   Design Size: {}", v(0)))?;
                    self.line(&format!("   Subfamily Identifier: {}", v(1)))?;
                    self.line(&format!("   name table name ID for common Subfamily name for size group: {}", v(2)))?;
                    self.line(&format!("   Range Start: {}", v(3)))?;
                    self.line(&format!("   Range End: {}", v(4)))?;
                }
            }
            _ if freed || v(0) != 0 => self.line("FeatureParam is not zero but is neither size nor stylistic alternate name")?,
            ParamKind::Stylistic => {
                self.line(&format!("   Stylistic Alternate name parameter version: {}", v(0)))?;
                self.line(&format!("   Stylistic Alternate name parameter name table name ID: {}", v(1)))?;
            }
            ParamKind::CharVariant => {
                self.line(&format!("   Character Variant Format: {}", v(0)))?;
                self.line(&format!("   Character Variant FeatUILabelNameID: {}", v(1)))?;
                self.line(&format!("   Character Variant FeatUITooltipTextNameID: {}", v(2)))?;
                self.line(&format!("   Character Variant SampleTextNameID: {}", v(3)))?;
                self.line(&format!("   Character Variant NumNamedParameters: {}", v(4)))?;
                self.line(&format!("   Character Variant FirstParamUILabelNameID: {}", v(5)))?;
                let chars = usize::from(v(6));
                self.line(&format!("   Character Variant CharCount: {chars}"))?;
                for c in 0..chars {
                    let p = at + 14 + 3 * c;
                    let uv = (u32::from(super::spot::u8_at(self.d, p, self.what)?) << 16) | u32::from(self.u16(p + 1)?);
                    self.line(&format!("   Character Variant index: {c}. Character: 0x{uv:04x}"))?;
                }
            }
        }
        Ok(())
    }

    // ── Lookup list ──────────────────────────────────────────────────────────────────────────

    /// The lookup list; `subtable` prints each subtable.
    pub(super) fn lookup_list(&mut self, offset: u16, subtable: &mut dyn FnMut(&mut Tto, &SubtableRef) -> Result<()>) -> Result<()> {
        let list = usize::from(offset);
        self.line(&format!("--- LookupList ({offset:04x})"))?;
        let count = usize::from(self.u16(list)?);
        self.line(&format!("LookupCount={count}"))?;
        self.line("--- Lookup[index]=offset")?;
        self.offsets(list + 2, count)?;
        for i in 0..count {
            let lookup = self.u16(list + 2 + 2 * i)?;
            self.lookup(i, lookup, list + usize::from(lookup), subtable)?;
        }
        Ok(())
    }

    fn lookup(&mut self, index: usize, offset: u16, at: usize, subtable: &mut dyn FnMut(&mut Tto, &SubtableRef) -> Result<()>) -> Result<()> {
        self.line(&format!("--- Lookup [{index}] ({offset:04x})"))?;
        let lookup_type = self.u16(at)?;
        let flag = self.u16(at + 2)?;
        let count = usize::from(self.u16(at + 4)?);
        self.line(&format!("LookupType   ={lookup_type:04x}"))?;
        self.line(&format!("LookupFlag   ={flag:04x}"))?;
        if flag & 0x0010 != 0 {
            self.line(&format!("UseMarkFilteringSet @GDEF_MarkGlyphSet_{}", self.u16(at + 6 + 2 * count)?))?;
        }
        self.line(&format!("SubTableCount={count}"))?;
        self.line("--- SubTable[index]=offset")?;
        self.offsets(at + 6, count)?;
        for i in 0..count {
            let sub = self.u16(at + 6 + 2 * i)?;
            subtable(self, &SubtableRef { lookup_type, index: i, offset: sub, at: at + usize::from(sub) })?;
        }
        Ok(())
    }

    // ── Coverage and class definitions ───────────────────────────────────────────────────────

    /// The coverage table at `offset` from `base`. An unknown format prints nothing, as spot
    /// reads such a table as absent.
    pub(super) fn coverage(&mut self, base: usize, offset: u16) -> Result<()> {
        self.coverage_at(base + usize::from(offset), offset)
    }

    /// The coverage table at `at` in the table, printed as at offset `shown`: spot keeps the
    /// offsets of a GDEF mark glyph set's coverages in 16 bits when it prints them.
    pub(super) fn coverage_at(&mut self, at: usize, shown: u16) -> Result<()> {
        let offset = shown;
        let format = self.u16(at)?;
        if format != 1 && format != 2 {
            return Ok(());
        }
        self.line(&format!("--- Coverage ({offset:04x})"))?;
        let count = usize::from(self.u16(at + 2)?);
        if format == 1 {
            self.line("CoverageFormat=1")?;
            self.line(&format!("GlyphCount    ={count}"))?;
            if self.names.is_some() {
                self.line("--- GlyphArray[index]=glyphId glyphName/CID")?;
            } else {
                self.line("--- GlyphArray[index]=glyphId")?;
            }
            for i in 0..count {
                let gid = self.u16(at + 4 + 2 * i)?;
                self.glyph_item(i, gid)?;
            }
            return self.line("");
        }
        self.line("CoverageFormat=2")?;
        self.line(&format!("RangeCount    ={count}"))?;
        if self.names.is_some() {
            self.line("--- RangeRecord[index]={glyphId glyphName/CID, ....}")?;
            let mut last_end: i32 = -1;
            for i in 0..count {
                let r = at + 4 + 6 * i;
                let (start, end, first) = (self.u16(r)?, self.u16(r + 2)?, self.u16(r + 4)?);
                self.line(&format!("StartCoverageIndex= {first}"))?;
                self.push(&format!("[{i}]={{ "))?;
                for g in start..=end {
                    let name = self.glyph_name(u32::from(g));
                    self.push(&format!("{g} ({name})  "))?;
                }
                self.line("}")?;
                if last_end >= i32::from(start) {
                    self.push(&format!("End of previous range ({last_end}) is >=  range start ({start}). range index: '{i}'."))?;
                }
                last_end = i32::from(end);
            }
        } else {
            self.line("--- RangeRecord[index]={Start,End,StartCoverageIndex}")?;
            for i in 0..count {
                let r = at + 4 + 6 * i;
                let (start, end, first) = (self.u16(r)?, self.u16(r + 2)?, self.u16(r + 4)?);
                self.push(&format!("[{i}]={{{start},{end},{first}}} "))?;
            }
        }
        self.line("")
    }

    /// The glyphs of the coverage table at `at`, in coverage order; none for an unknown format.
    pub(super) fn coverage_glyphs(&self, at: usize) -> Result<Vec<u16>> {
        let format = self.u16(at)?;
        let count = usize::from(self.u16(at + 2)?);
        let mut glyphs = Vec::new();
        match format {
            1 => {
                for i in 0..count {
                    glyphs.push(self.u16(at + 4 + 2 * i)?);
                }
            }
            2 => {
                for i in 0..count {
                    let r = at + 4 + 6 * i;
                    let (start, end) = (self.u16(r)?, self.u16(r + 2)?);
                    for g in start..=end {
                        if glyphs.len() >= crate::limits::MAX_GLYPHS {
                            return Err(crate::TablesError::TooLarge { what: "the glyphs of a coverage table", limit: crate::limits::MAX_GLYPHS });
                        }
                        glyphs.push(g);
                    }
                }
            }
            _ => {}
        }
        Ok(glyphs)
    }

    /// The class definition at `offset` from `base`. An unknown format prints nothing.
    pub(super) fn class_def(&mut self, base: usize, offset: u16) -> Result<()> {
        let at = base + usize::from(offset);
        let format = self.u16(at)?;
        if format != 1 && format != 2 {
            return Ok(());
        }
        self.line(&format!("--- Class ({offset:04x})"))?;
        if format == 1 {
            let start = self.u16(at + 2)?;
            let count = usize::from(self.u16(at + 4)?);
            self.line("ClassFormat=1")?;
            self.line(&format!("StartGlyph ={start}"))?;
            self.line(&format!("GlyphCount ={count}"))?;
            if self.names.is_some() {
                self.line("--- ClassValueArray[index]=glyphId glyphName/CID classValue")?;
            } else {
                self.line("--- ClassValueArray[index]=value")?;
            }
            for i in 0..count {
                let class = self.u16(at + 6 + 2 * i)?;
                let s = if self.names.is_some() {
                    // spot adds the index to the first glyph as an int.
                    let gid = u32::from(start) + i as u32;
                    format!("[{i}]={gid} ({}) {class}  ", self.glyph_name(gid))
                } else {
                    format!("[{i}]={class} ")
                };
                self.push(&s)?;
            }
            return self.line("");
        }
        let count = usize::from(self.u16(at + 2)?);
        self.line("ClassFormat    =2")?;
        self.line(&format!("ClassRangeCount={count}"))?;
        if self.names.is_some() {
            self.line("--- ClassRangeRecord[index]={glyphId glyphName/CID=classValue, ...}")?;
        } else {
            self.line("--- ClassRangeRecord[index]={Start,End,Class}")?;
        }
        for i in 0..count {
            let r = at + 4 + 6 * i;
            let (start, end, class) = (self.u16(r)?, self.u16(r + 2)?, self.u16(r + 4)?);
            if self.names.is_some() {
                self.push(&format!("[{i}]={{  "))?;
                for g in start..=end {
                    let name = self.glyph_name(u32::from(g));
                    self.push(&format!("{g} ({name})={class}  "))?;
                }
                self.line("}")?;
            } else {
                self.push(&format!("[{i}]={{{start},{end},{class}}} "))?;
            }
        }
        self.line("")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParamKind {
    Size,
    Stylistic,
    CharVariant,
}

/// Which feature parameters spot reads for a tag: `size`, any `ss..`, any `cv..`.
fn param_kind(tag: [u8; 4]) -> Option<ParamKind> {
    match tag {
        [b's', b'i', b'z', b'e'] => Some(ParamKind::Size),
        [b's', b's', _, _] => Some(ParamKind::Stylistic),
        [b'c', b'v', _, _] => Some(ParamKind::CharVariant),
        _ => None,
    }
}

/// spot's test of `size` parameters: design size, subfamily, name ID, range start and end.
fn plausible_size(v: &[u16]) -> bool {
    let [design, subfamily, name, min, max] = [0, 1, 2, 3, 4].map(|k| v.get(k).copied().unwrap_or(0));
    if design == 0 {
        false
    } else if subfamily == 0 && name == 0 && min == 0 && max == 0 {
        true
    } else {
        !(design < min || max < design || !(256..=32767).contains(&name))
    }
}

fn tag_text(tag: [u8; 4]) -> String {
    tag.iter().map(|c| char::from(*c)).collect()
}
