//! The `raw` text view of the rarer tables AFDKO spot reads, as it prints them at its default
//! level 4: `EBLC` (and `bloc`, which spot lists with the same code and the `EBLC` header),
//! `META`, `SING`, `feat`, `fdsc`, and the obsolete Adobe tables `TYP1`, `CID ` and `MMVR`.
//! Ported from AFDKO `c/spot` (`EBLC.c`, `META.c`, `SING.c`, `feat.c`, `fdsc.c`, `TYP1.c`,
//! `CID_.c`, `MMVR.c`; Apache-2.0, Copyright 2014 Adobe Systems Incorporated).
//!
//! spot lists only the bitmap size tables of `EBLC`, and has no listing of `EBDT`. Where spot
//! reads past the end of a table, the listing fails with the table's cut-short error. Counts are
//! bounded by the data (every item read takes bytes of the table) and the text by the cap of
//! [`Out`].

use super::Out;
use super::spot::{header, u8_at, u16_at, u32_at};
use super::spot_fields::{c_str, ch, fixed, ver};
use crate::sfnt::{SfntFont, Tag};
use crate::{Result, TablesError};

/// The raw listing of `tag`; `None` for tags this module does not cover.
pub(super) fn raw(font: &SfntFont, tag: Tag, offsets: &[(Tag, u32)]) -> Result<Option<String>> {
    if !matches!(&tag, b"EBLC" | b"bloc" | b"META" | b"SING" | b"feat" | b"fdsc" | b"TYP1" | b"CID " | b"MMVR") {
        return Ok(None);
    }
    let d = font.get(tag).ok_or_else(|| TablesError::MissingTable(crate::sfnt::tag_str(tag)))?;
    let offset = offsets.iter().find(|(t, _)| *t == tag).map_or(0, |(_, o)| *o);
    let mut out = Out::new();
    match &tag {
        b"EBLC" | b"bloc" => eblc(d, offset, &mut out)?,
        b"META" => meta(d, offset, &mut out)?,
        b"SING" => sing(d, offset, &mut out)?,
        b"feat" => feat(d, offset, &mut out)?,
        b"fdsc" => fdsc(d, offset, &mut out)?,
        b"TYP1" => typ1(d, offset, &mut out)?,
        b"CID " => cid(d, offset, &mut out)?,
        _ => mmvr(d, offset, &mut out)?,
    }
    Ok(Some(out.text))
}

fn i8_at(d: &[u8], at: usize, what: &str) -> Result<i8> {
    Ok(u8_at(d, at, what)? as i8)
}

// ── EBLC ─────────────────────────────────────────────────────────────────────────────────────────

/// Size of one bitmap size table.
const BITMAP_SIZE_TABLE: usize = 48;

/// `EBLC`: the header and each bitmap size table (spot's `EBLCDump`).
pub(super) fn eblc(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const W: &str = "EBLC";
    out.line(&header(W, offset))?;
    out.line(&format!("Version     ={}", ver(u32_at(d, 0, W)?)))?;
    let sizes = u32_at(d, 4, W)?;
    out.line(&format!("numSizes     ={sizes}"))?;
    for i in 0..sizes as usize {
        let at = i.checked_mul(BITMAP_SIZE_TABLE).and_then(|v| v.checked_add(8)).ok_or_else(|| super::spot::cut(W))?;
        out.line(&format!("--- bitmapSizeTable[{i}]"))?;
        out.line(&format!("indexSubTableArrayOffset ({:08x})", u32_at(d, at, W)?))?;
        out.line(&format!("indexSubTableArraySize ={}", u32_at(d, at + 4, W)?))?;
        out.line(&format!("numberofIndexSubTables ={}", u32_at(d, at + 8, W)?))?;
        out.line(&format!("colorRef ={}", u32_at(d, at + 12, W)?))?;
        out.line("  HorizontalLineMetrics:")?;
        line_metrics(d, at + 16, out)?;
        out.line("  VerticalLineMetrics:")?;
        line_metrics(d, at + 28, out)?;
        out.line(&format!("startGlyphIndex ={}", u16_at(d, at + 40, W)?))?;
        out.line(&format!("endGlyphIndex   ={}", u16_at(d, at + 42, W)?))?;
        out.line(&format!("ppemX           ={}", u8_at(d, at + 44, W)?))?;
        out.line(&format!("ppemY           ={}", u8_at(d, at + 45, W)?))?;
        out.line(&format!("bitDepth        ={}", u8_at(d, at + 46, W)?))?;
        let flags = u8_at(d, at + 47, W)?;
        if flags & 1 != 0 {
            out.line("flags           =HORIZONTAL")?;
        } else if flags & 2 != 0 {
            out.line("flags           =VERTICAL")?;
        }
    }
    Ok(())
}

/// One `sbitLineMetrics` record without its padding.
fn line_metrics(d: &[u8], at: usize, out: &mut Out) -> Result<()> {
    const W: &str = "EBLC";
    out.line(&format!("\tascender     ={}", i8_at(d, at, W)?))?;
    out.line(&format!("\tdescender    ={}", i8_at(d, at + 1, W)?))?;
    out.line(&format!("\twidthMax     ={}", u8_at(d, at + 2, W)?))?;
    let labels = ["caretNumer  ", "caretDenom  ", "caretOffset ", "minOriginSB ", "minAdvanceSB", "maxBeforeBL ", "minAfterBL  "];
    for (k, label) in labels.iter().enumerate() {
        out.line(&format!("\t{label} ={}", i8_at(d, at + 3 + k, W)?))?;
    }
    Ok(())
}

// ── META ─────────────────────────────────────────────────────────────────────────────────────────

/// `META`: the header, then each record and its strings (spot's `METADump` below level 5).
pub(super) fn meta(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const W: &str = "META";
    out.line(&header(W, offset))?;
    out.line(&format!("tableVersionMajor      ={}", u16_at(d, 0, W)?))?;
    out.line(&format!("tableVersionMinor      ={}", u16_at(d, 2, W)?))?;
    out.line(&format!("metaEntriesVersionMajor={}", u16_at(d, 4, W)?))?;
    out.line(&format!("metaEntriesVersionMinor={}", u16_at(d, 6, W)?))?;
    let uv = u32_at(d, 8, W)?;
    out.line(&format!("unicodeVersion         ={}.{}.{} ({}) (0x{uv:08x})", uv / 10000, (uv / 100) % 100, uv % 100, uv as i32))?;
    let flags = u16_at(d, 12, W)?;
    out.line(&format!("metaFlags              ={flags:04x}"))?;
    let records = u16_at(d, 14, W)?;
    out.line(&format!("nMetaRecs              ={}", records as i16))?;
    let long = flags & 1 != 0;
    let (rec_size, entry_size) = if long { (8, 8) } else { (6, 6) };
    let off_at = |at: usize| -> Result<usize> { Ok(if long { u32_at(d, at, W)? as usize } else { usize::from(u16_at(d, at, W)?) }) };
    for i in 0..usize::from(records) {
        let at = 16 + i * rec_size;
        let glyph = u16_at(d, at, W)?;
        let entries = u16_at(d, at + 2, W)?;
        let entries_at = off_at(at + 4)?;
        out.line(&format!("--- Record ({i})"))?;
        out.line(&format!("glyphID    ={glyph}"))?;
        out.line(&format!("nMetaEntry ={}", entries as i16))?;
        out.line(&format!("hdrOffset  ={entries_at}"))?;
        for j in 0..usize::from(entries) {
            let e = entries_at.saturating_add(j * entry_size);
            let label = u16_at(d, e, W)?;
            let len = u16_at(d, e.saturating_add(2), W)?;
            let string_at = off_at(e.saturating_add(4))?;
            out.push(&format!("String #{j:03} <{}>\tID={label:3} Len={len:3} \t<", meta_keyword(label)))?;
            let bytes = d.get(string_at..string_at.saturating_add(usize::from(len))).ok_or_else(|| super::spot::cut(W))?;
            let mut text = String::with_capacity(bytes.len());
            for &b in bytes {
                if (0x20..0x7F).contains(&b) {
                    text.push(char::from(b));
                } else {
                    text.push_str(&format!("\\{b:02x}"));
                }
            }
            out.push(&text)?;
            out.line(">")?;
        }
    }
    Ok(())
}

/// spot's name of a META label: the vendor range, else a binary search of its list as C's
/// `bsearch` runs it (the list is not sorted at its end, so some labels in it are not found).
fn meta_keyword(label: u16) -> &'static str {
    if (20000..=32767).contains(&label) {
        return "VendorSpecific";
    }
    let (mut lo, mut hi) = (0usize, META_KEYWORDS.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let Some(&(key, name)) = META_KEYWORDS.get(mid) else { break };
        match label.cmp(&key) {
            std::cmp::Ordering::Less => hi = mid,
            std::cmp::Ordering::Greater => lo = mid + 1,
            std::cmp::Ordering::Equal => return name,
        }
    }
    "Unknown"
}

/// spot's META label names in its own order (`METAKeywordsbyIndex`), searched as C's `bsearch` does.
const META_KEYWORDS: [(u16, &str); 116] = [
    (0, "MojikumiX4051"),
    (1, "UNIUnifiedBaseChars"),
    (2, "BaseFontName"),
    (3, "Language"),
    (4, "CreationDate"),
    (5, "FoundryName"),
    (6, "FoundryCopyright"),
    (7, "OwnerURI"),
    (8, "WritingScript"),
    (10, "StrokeCount"),
    (11, "IndexingRadical"),
    (12, "RemStrokeCount"),
    (13, "ContentComponents"),
    (14, "UNIIdeoDescString"),
    (15, "DesignCategory"),
    (16, "DesignWeight"),
    (17, "DesignWidth"),
    (18, "DesignAngle"),
    (20, "CIDBaseChars"),
    (21, "IsUpdatedGlyph"),
    (22, "VendorGlyphURI"),
    (23, "ReplacementFor"),
    (24, "LocalizedInfo"),
    (25, "LocalizedBaseFontName"),
    (26, "UNICompositionEquivalent"),
    (100, "ReadingString_GlyphName"),
    (101, "ReadingString_JapaneseYomi"),
    (102, "ReadingString_JapaneseTranslit"),
    (103, "ReadingString_ChineseZhuyin"),
    (104, "ReadingString_MandarinPinyinTranslit"),
    (105, "ReadingString_CantonesePinyinTranslit"),
    (106, "ReadingString_ChineseWadeGilesTranslit"),
    (107, "ReadingString_ChineseYaleTranslit"),
    (108, "ReadingString_ChineseGwoyeuTranslit"),
    (109, "ReadingString_KoreanJamo"),
    (110, "ReadingString_KoreanISOTranslit"),
    (111, "ReadingString_VietnameseQuocNgu"),
    (112, "ReadingString_VietnameseVIQRTranslit"),
    (113, "ReadingString_IPA"),
    (114, "ReadingString_EnglishTrans"),
    (200, "AltIndexingRadical_KangXi"),
    (201, "AltIndexingRadical_GB2312"),
    (202, "AltIndexingRadical_JIS0213"),
    (250, "AltLookup_HanYuDa"),
    (251, "AltLookup_Zhonghua"),
    (252, "AltLookup_KangXi"),
    (253, "AltLookup_DaiKanwa"),
    (254, "AltLookup_Chungwen"),
    (255, "AltLookup_Mathews"),
    (256, "AltLookup_Nelson"),
    (257, "AltLookup_DaeJaweon"),
    (500, "UNICODEproperty_GeneralCategory"),
    (501, "UNICODEproperty_BidiCategory"),
    (502, "UNICODEproperty_CombiningClass"),
    (503, "UNICODEproperty_Math"),
    (504, "UNICODEproperty_Mirrored"),
    (505, "UNICODEproperty_JamoShortname"),
    (506, "UNICODEproperty_Directionality"),
    (507, "UNICODEproperty_Nonbreak"),
    (508, "UNICODEproperty_Delimiter"),
    (509, "UNICODEproperty_ZeroWidth"),
    (510, "UNICODEproperty_Space"),
    (511, "UNICODEproperty_WhiteSpace"),
    (512, "UNICODEproperty_ISOControl"),
    (513, "UNICODEproperty_IgnorableControl"),
    (514, "UNICODEproperty_BidiControl"),
    (515, "UNICODEproperty_JoinControl"),
    (516, "UNICODEproperty_FormatControl"),
    (517, "UNICODEproperty_Alphabetic"),
    (518, "UNICODEproperty_Ideographic"),
    (519, "UNICODEproperty_Composite"),
    (520, "UNICODEproperty_Numeric"),
    (521, "UNICODEproperty_DecimalDigit"),
    (522, "UNICODEproperty_Extender"),
    (523, "UNICODEproperty_HexDigit"),
    (524, "UNICODEproperty_PairedPunct"),
    (525, "UNICODEproperty_LeftofPair"),
    (525, "UNICODEproperty_Dash"),
    (527, "UNICODEproperty_Hyphen"),
    (528, "UNICODEproperty_Punctuation"),
    (529, "UNICODEproperty_QuotMark"),
    (530, "UNICODEproperty_TermPunct"),
    (531, "UNICODEproperty_CurrencySymbol"),
    (532, "UNICODEproperty_Diacritic"),
    (533, "UNICODEproperty_IdentifierPart"),
    (534, "UNICODEproperty_Nonspacing"),
    (535, "UNICODEproperty_Uppercase"),
    (536, "UNICODEproperty_Lowercase"),
    (537, "UNICODEproperty_Titlecase"),
    (538, "UNICODEproperty_LineSep"),
    (539, "UNICODEproperty_ParagraphSep"),
    (600, "Layout_VerticalMode"),
    (601, "Layout_FitFlush"),
    (602, "UNIDerivedByOpenType"),
    (603, "UNIOpenTypeYields"),
    (604, "CIDDerivedByOpenType"),
    (605, "CIDOpenTypeYields"),
    (20000, "VendorSpecific"),
    (32767, "VendorSpecific"),
    (65000, "UniqueName"),
    (65001, "GlyphletVersion"),
    (65002, "MainGID"),
    (65003, "EmbeddingInfo"),
    (65004, "UnitsPerEm"),
    (65005, "VertAdvance"),
    (65006, "VertOrigin"),
    (65007, "UnicodeVersion"),
    (65008, "nMetaRecs"),
    (65509, "BaseFontNamePrefix"),
    (65510, "CIDBaseCharRegistryOrdering"),
    (65511, "UNIDerivedByOTFeature"),
    (65512, "UNIOTYieldsFeature"),
    (65513, "CIDDerivedByOTFeature"),
    (65514, "CIDOTYieldsFeature"),
    (65009, "RepositoryFilename"),
    (65010, "RepositoryFilesize"),
];

// ── SING ─────────────────────────────────────────────────────────────────────────────────────────

/// Bytes of the SING unique name and of the META MD5 signature.
const SING_UNIQUE_NAME: usize = 28;
const SING_MD5: usize = 16;

/// `SING`: the glyphlet header fields (spot's `SINGDump`).
pub(super) fn sing(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const W: &str = "SING";
    out.line(&header(W, offset))?;
    let labels = ["tableVersionMajor ", "tableVersionMinor ", "glyphletVersion   ", "permissions       ", "mainGID           ", "unitsPerEm        "];
    for (k, label) in labels.iter().enumerate() {
        out.line(&format!("{label}={}", u16_at(d, 2 * k, W)?))?;
    }
    out.line(&format!("vertAdvance       ={}", u16_at(d, 12, W)? as i16))?;
    out.line(&format!("vertOrigin        ={}", u16_at(d, 14, W)? as i16))?;
    let name = d.get(16..16 + SING_UNIQUE_NAME).ok_or_else(|| super::spot::cut(W))?;
    out.line(&format!("uniqueName        =<{}>", c_str(name)))?;
    let md5 = d.get(16 + SING_UNIQUE_NAME..16 + SING_UNIQUE_NAME + SING_MD5).ok_or_else(|| super::spot::cut(W))?;
    let md5: Vec<String> = md5.iter().map(|b| format!("{b:02X}")).collect();
    out.line(&format!("MD5 signature of META table = {{{}}}", md5.join(",")))?;
    let len_at = 16 + SING_UNIQUE_NAME + SING_MD5;
    let len = usize::from(u8_at(d, len_at, W)?);
    out.line(&format!("nameLength        ={len}"))?;
    let base = d.get(len_at + 1..len_at + 1 + len).ok_or_else(|| super::spot::cut(W))?;
    out.line(&format!("baseGlyphName     =<{}>", c_str(base)))
}

// ── feat, fdsc ───────────────────────────────────────────────────────────────────────────────────

/// `feat`: the header, the feature names and their settings (spot's `featDump`). spot reads the
/// settings one after another from the end of the feature name array, not at each feature's
/// setting offset; so does this listing.
pub(super) fn feat(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const W: &str = "feat";
    out.line(&header(W, offset))?;
    out.line(&format!("version  ={}", ver(u32_at(d, 0, W)?)))?;
    let names = usize::from(u16_at(d, 4, W)?);
    out.line(&format!("nNames   ={names}"))?;
    out.line(&format!("nSets    ={}", u16_at(d, 6, W)?))?;
    out.line(&format!("setOffset={:08x}", u32_at(d, 8, W)?))?;
    out.line("--- featureNames[index]={feature,nSettings,settingOffset,featureFlags,nameId}")?;
    let mut settings = Vec::with_capacity(names);
    for i in 0..names {
        let at = 12 + 12 * i;
        let feature = u16_at(d, at, W)?;
        let n = u16_at(d, at + 2, W)?;
        let setting_offset = u32_at(d, at + 4, W)?;
        let flags = u16_at(d, at + 8, W)?;
        let name_id = u16_at(d, at + 10, W)?;
        out.line(&format!("[{i:2}]={{{feature:2},{n:2},{setting_offset:08x},{flags:04x},{name_id}}}"))?;
        settings.push(usize::from(n));
    }
    out.line("--- setting[feature+setting]={setting,nameId}")?;
    let mut at = 12 + 12 * names;
    for (i, n) in settings.into_iter().enumerate() {
        for j in 0..n {
            let setting = u16_at(d, at, W)?;
            let name_id = u16_at(d, at + 2, W)?;
            out.push(&format!("[{i}+{j}]={{{setting},{name_id}}} "))?;
            at += 4;
        }
        out.line("")?;
    }
    Ok(())
}

/// `fdsc`: the font descriptors (spot's `fdscDump`).
pub(super) fn fdsc(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const W: &str = "fdsc";
    out.line(&header(W, offset))?;
    out.line(&format!("version     ={}", ver(u32_at(d, 0, W)?)))?;
    let n = u32_at(d, 4, W)?;
    out.line(&format!("nDescriptors={n}"))?;
    out.line("--- descriptor[index]={tag,value}")?;
    for i in 0..n as usize {
        let at = i.checked_mul(8).and_then(|v| v.checked_add(8)).ok_or_else(|| super::spot::cut(W))?;
        let tag = d.get(at..at.saturating_add(4)).ok_or_else(|| super::spot::cut(W))?;
        let tag: String = tag.iter().map(|&b| ch(b)).collect();
        out.line(&format!("[{i}]={{{tag},{}}}", fixed(u32_at(d, at + 4, W)? as i32)))?;
    }
    Ok(())
}

// ── TYP1, CID, MMVR ──────────────────────────────────────────────────────────────────────────────

/// `TYP1` and `CID `: the header of an embedded Type 1 or CID font (spot's `TYP1Dump` and
/// `CID_Dump`).
fn wrapper(d: &[u8], offset: u32, w: &str, labels: [&str; 7], out: &mut Out) -> Result<()> {
    let [version, flags, count, total, ascii, binary, last] = labels;
    out.line(&header(w, offset))?;
    out.line(&format!("{version}={}", ver(u32_at(d, 0, w)?)))?;
    out.line(&format!("{flags}={:04x}", u16_at(d, 4, w)?))?;
    out.line(&format!("{count}={}", u16_at(d, 6, w)?))?;
    out.line(&format!("{total}={:08x}", u32_at(d, 8, w)?))?;
    out.line(&format!("{ascii}={:08x}", u32_at(d, 12, w)?))?;
    out.line(&format!("{binary}={:08x}", u32_at(d, 16, w)?))?;
    if w == "TYP1" { out.line(&format!("{last}={:08x}", u32_at(d, 20, w)?)) } else { out.line(&format!("{last}={}", u16_at(d, 20, w)?)) }
}

pub(super) fn typ1(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let labels = ["Version      ", "Flags        ", "GlyphCount   ", "TotalLength  ", "AsciiLength  ", "BinaryLength ", "SubrMaxLength"];
    wrapper(d, offset, "TYP1", labels, out)
}

pub(super) fn cid(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    let labels = ["Version     ", "Flags       ", "CIDCount    ", "TotalLength ", "AsciiLength ", "BinaryLength", "FDCount     "];
    wrapper(d, offset, "CID ", labels, out)
}

/// `MMVR`: the axes of an old multiple-master font (spot's `MMVRDump`).
pub(super) fn mmvr(d: &[u8], offset: u32, out: &mut Out) -> Result<()> {
    const W: &str = "MMVR";
    out.line(&header(W, offset))?;
    out.line(&format!("Version  ={}", ver(u32_at(d, 0, W)?)))?;
    out.line(&format!("Flags    ={:04x}", u16_at(d, 4, W)?))?;
    let axes = usize::from(u16_at(d, 6, W)?);
    out.line(&format!("AxisCount={axes}"))?;
    for i in 0..axes {
        let at = 8 + 8 * i;
        let tag = d.get(at..at + 4).ok_or_else(|| super::spot::cut(W))?;
        out.line(&format!("--- axis[{i}]"))?;
        out.line(&format!("Tag    ={}", tag.iter().map(|&b| ch(b)).collect::<String>()))?;
        out.line(&format!("Default={}", u16_at(d, at + 4, W)?))?;
        out.line(&format!("Scale  ={}", u16_at(d, at + 6, W)?))?;
    }
    Ok(())
}
