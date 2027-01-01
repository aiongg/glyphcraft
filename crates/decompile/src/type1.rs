//! Type 1 fonts (PFA, PFB) read into a PostScript abstract font, and the abstract font read into
//! the model (formats `type1` and, through [`crate::bare_cff`], `cff`).
//!
//! A [`PsFont`] keeps what AFDKO `tx` keeps of a PostScript font: the top and private
//! dictionaries, and per glyph its width and a list of hint and path operations in charstring
//! order ([`PsOp`]), with hint replacement, counter groups, flex and `seac` kept as such.
//! [`PsFont::dump_dicts`] and [`PsFont::dump_glyphs`] write it in the form of `tx -dump -0` and
//! `tx -dump -6` (from the `## Top Dict` and `## glyph[tag]` lines on), which is how the reader is
//! compared with tx.
//!
//! [`to_font`] makes a one-master document: cubic outlines (flex as its two curves), advance
//! widths, code points from the glyph names (Adobe Glyph List), `seac` accents as two components,
//! each glyph's distinct stems as numeric layer hints, a CFF glyph's including those no hint mask
//! selects (hint replacement and counter hints are not kept), the Private dict as alignment zones,
//! stems (the standard one first), the blue parameters, family zones and ForceBold, and the
//! underline, fixed pitch and embedding bits as font parameters.
//!
//! A multiple-master font is read at its default instance, with a warning: the blends of its
//! charstrings (OtherSubrs 14 to 18) and the per-design zones and stem widths of its `Blend`
//! dictionary are summed with the weights of its `WeightVector`, and what a glyph draws after its
//! first blend is rounded to integers. Operands are in single precision and the current point is cut
//! to four decimals after each operation, which decides values near a half (after AFDKO `t1cstr.cpp`
//! and `t1read.cpp`, Apache License 2.0). The other values of the `Blend` dictionary are not read: the font states each of them for
//! the default instance too.
//!
//! The decrypted text form that AFDKO `detype1` writes is read too: after the commented-out
//! `%currentfile eexec` line the Private dictionary is plain text, and each subroutine and glyph
//! is `## RD { mnemonics } ND`, with `##` where the encrypted form has the byte length. The
//! mnemonics are assembled back into charstring bytes and run as in the other forms. The form is
//! follows the output of AFDKO 5.0.1 `detype1` (Apache License 2.0, Copyright Adobe) on fonts of
//! our own; see `NOTICE`.
//!
//! Input is untrusted: sizes, counts, subroutine nesting, the operand stack and the work spent
//! on one glyph are capped by the limits below, and a glyph whose charstring cannot be run is
//! kept empty with a warning. The operations and work of the whole font are capped too; a font
//! past them is refused.
#![allow(clippy::too_many_lines)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use glyphcraft_model::plist::{Array, Dict, Layout, Number, Str, Value};
use glyphcraft_model::{
    AlignmentZone, Component, Defs, Family, Font, FontInfo, Glyph, GlyphTable, Hint, Keyed, Layer, MAX_COORDINATE, MAX_GLYPHS, Master, MetricDef,
    MetricValue, Shape, Source, SourceFormat, StemDef, Transform, UPM_RANGE, metric,
};
use skrifa::outline::OutlinePen;
use skrifa::raw::ps::encoding::PredefinedEncoding;

use crate::cff_hints::{pairs, private_params, stem_widths, usable};
use crate::{CubicPen, DecompileError, Decompiled, MASTER, UniqueNames, clean_name};

/// Largest Type 1 or bare CFF file read, in bytes.
pub const MAX_PS_BYTES: usize = 64 << 20;
/// Most subroutines one font may have.
pub const MAX_SUBRS: usize = 65_536;
/// Deepest subroutine nesting (the Type 2 limit, used for Type 1 too).
pub const MAX_SUBR_DEPTH: usize = 10;
/// Most operands on the charstring stack (the Type 2 limit; Type 1 allows 24).
pub const MAX_STACK: usize = 48;
/// Most bytes, operators and operands one glyph's charstring may run, subroutines included.
pub const MAX_CHARSTRING_WORK: usize = 200_000;
/// Most hint and path operations kept for one glyph.
pub const MAX_GLYPH_OPS: usize = 50_000;
/// Most hint and path operations kept for a whole font, all glyphs together.
pub const MAX_FONT_OPS: usize = 20_000_000;
/// Most charstring work (see [`MAX_CHARSTRING_WORK`]) a whole font may spend, all glyphs together.
pub const MAX_FONT_WORK: usize = 500_000_000;
/// Most numbers in one dictionary array (BlueValues, StemSnapH…).
pub const MAX_DICT_ARRAY: usize = 64;
/// Most master designs of a multiple-master font (the format's limit).
pub const MAX_MASTERS: usize = 16;

/// Where a [`PsFont`] came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PsKind {
    #[default]
    Type1,
    Cff,
    CffCid,
}

/// The top dictionary (and FontInfo) values tx reports.
#[derive(Clone, Debug, PartialEq)]
pub struct TopDict {
    pub version: Option<String>,
    pub notice: Option<String>,
    pub copyright: Option<String>,
    pub full_name: Option<String>,
    pub family_name: Option<String>,
    pub weight: Option<String>,
    pub is_fixed_pitch: bool,
    pub italic_angle: f64,
    pub underline_position: f64,
    pub underline_thickness: f64,
    pub paint_type: i64,
    pub unique_id: Option<i64>,
    pub font_bbox: [f64; 4],
    pub stroke_width: f64,
    pub fs_type: Option<i64>,
    pub base_font_name: Option<String>,
    /// `None`: the default, 0.001 0 0 0.001 0 0.
    pub font_matrix: Option<[f64; 6]>,
}

impl Default for TopDict {
    fn default() -> Self {
        Self {
            version: None,
            notice: None,
            copyright: None,
            full_name: None,
            family_name: None,
            weight: None,
            is_fixed_pitch: false,
            italic_angle: 0.0,
            underline_position: -100.0,
            underline_thickness: 50.0,
            paint_type: 0,
            unique_id: None,
            font_bbox: [0.0; 4],
            stroke_width: 0.0,
            fs_type: None,
            base_font_name: None,
            font_matrix: None,
        }
    }
}

/// The private dictionary values tx reports; `None` and empty lists are absent entries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrivateDict {
    pub blue_values: Vec<f64>,
    pub other_blues: Vec<f64>,
    pub family_blues: Vec<f64>,
    pub family_other_blues: Vec<f64>,
    pub blue_scale: Option<f64>,
    pub blue_shift: Option<f64>,
    pub blue_fuzz: Option<f64>,
    pub std_hw: Option<f64>,
    pub std_vw: Option<f64>,
    pub stem_snap_h: Vec<f64>,
    pub stem_snap_v: Vec<f64>,
    pub force_bold: Option<bool>,
    pub language_group: Option<i64>,
    pub expansion_factor: Option<f64>,
}

const DEFAULT_BLUE_SCALE: f64 = 0.039625;
const DEFAULT_BLUE_SHIFT: f64 = 7.0;
const DEFAULT_BLUE_FUZZ: f64 = 1.0;
const DEFAULT_EXPANSION_FACTOR: f64 = 0.06;

/// What a stem hint is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StemKind {
    /// `hstem`, `vstem` (an edge hint when a horizontal stem's width is -20 or -21).
    Stem,
    /// Type 1 `hstem3`, `vstem3`.
    Stem3,
    /// A counter hint (Type 2 `cntrmask`).
    Counter,
}

/// One hint or path operation of a glyph, in absolute glyph coordinates.
#[derive(Clone, Debug, PartialEq)]
pub enum PsOp {
    /// A horizontal stem from `y` to `y + dy` (its edges in charstring order).
    HStem {
        y: f64,
        dy: f64,
        kind: StemKind,
    },
    /// A vertical stem from `x` to `x + dx`.
    VStem {
        x: f64,
        dx: f64,
        kind: StemKind,
    },
    /// The hints that follow replace the active ones.
    NewHints,
    /// The counter hints that follow form a new group.
    NewGroup,
    Move(f64, f64),
    Line(f64, f64),
    Curve([f64; 6]),
    /// Two curves (their six points) and the flex depth. Boxed so that the rare flex does not
    /// double the size of every other operation.
    Flex(Box<[f64; 12]>, f64),
    /// An accented glyph: the accent's offset from the base and the two standard codes.
    Seac {
        adx: f64,
        ady: f64,
        base: u8,
        accent: u8,
    },
}

impl PsOp {
    /// Whether every number of the operation is finite and within the model's coordinate range.
    /// Charstring arithmetic can build huge values whose sums overflow; such an operation is
    /// refused before it reaches the model.
    pub(crate) fn in_range(&self) -> bool {
        let ok = |v: &f64| v.abs() <= MAX_COORDINATE;
        match self {
            PsOp::HStem { y: a, dy: b, .. } | PsOp::VStem { x: a, dx: b, .. } | PsOp::Move(a, b) | PsOp::Line(a, b) => ok(a) && ok(b),
            PsOp::Seac { adx, ady, .. } => ok(adx) && ok(ady),
            PsOp::Curve(v) => v.iter().all(ok),
            PsOp::Flex(v, depth) => v.iter().all(ok) && depth.is_finite(),
            PsOp::NewHints | PsOp::NewGroup => true,
        }
    }
}

/// One glyph of a [`PsFont`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PsGlyph {
    pub name: String,
    /// The character codes that select the glyph (empty for a CFF font with a predefined encoding).
    pub codes: Vec<u8>,
    pub width: f64,
    pub ops: Vec<PsOp>,
    /// Every stem the charstring declares, in order, whether or not a hint mask selects it
    /// (CFF only: a Type 1 glyph's stems are all in `ops`).
    pub stems: Vec<PsOp>,
}

/// A PostScript font as tx's abstract font holds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PsFont {
    pub kind: PsKind,
    pub font_name: String,
    pub top: TopDict,
    pub private: PrivateDict,
    pub glyphs: Vec<PsGlyph>,
    /// The CID-keyed state of a CID-keyed CFF font.
    pub cid: Option<crate::cid::PsCid>,
}

// ---------------------------------------------------------------------------------------------
// Detection and entry points

/// Whether `bytes` start like a Type 1 font: a PFB segment marker or a PFA header.
pub fn is_type1(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x80, 0x01]) || bytes.starts_with(b"%!PS-AdobeFont") || bytes.starts_with(b"%!FontType1")
}

/// Reads a PFA or PFB font into the model.
pub fn decompile_type1(bytes: &[u8]) -> Result<Decompiled, DecompileError> {
    let mut warnings = Vec::new();
    let ps = read_type1(bytes, &mut warnings)?;
    to_font(&ps, warnings)
}

fn bad(msg: impl Into<String>) -> DecompileError {
    DecompileError::Unreadable(msg.into())
}

/// Reads a PFA or PFB font into a [`PsFont`]. Glyphs whose charstrings cannot be run are kept
/// empty and named in `warnings`.
pub fn read_type1(bytes: &[u8], warnings: &mut Vec<String>) -> Result<PsFont, DecompileError> {
    read_type1_within(bytes, warnings, MAX_FONT_OPS)
}

/// [`read_type1`] keeping at most `max_ops` hint and path operations for the whole font (never
/// more than [`MAX_FONT_OPS`]), for callers with a smaller memory budget.
pub fn read_type1_within(bytes: &[u8], warnings: &mut Vec<String>, max_ops: usize) -> Result<PsFont, DecompileError> {
    read_type1_with(bytes, warnings, max_ops, None)
}

/// [`read_type1_within`] with the charstring padding length `len_iv` (-1 to 64: -1 for charstrings
/// that are not encrypted) in place of the font's own `lenIV`, which is 4 when the font names none.
pub fn read_type1_with(bytes: &[u8], warnings: &mut Vec<String>, max_ops: usize, len_iv: Option<i64>) -> Result<PsFont, DecompileError> {
    if bytes.len() > MAX_PS_BYTES {
        return Err(bad(format!("the font is {} bytes; the limit is {MAX_PS_BYTES}", bytes.len())));
    }
    let (clear, encrypted, plain) = if bytes.starts_with(&[0x80, 0x01]) {
        match pfb_parts(bytes)? {
            (c, Some(e)) => (c, Some(e), false),
            // Every segment is text: the encrypted part is hexadecimal, as in a PFA file.
            (c, None) => pfa_parts(&c)?,
        }
    } else {
        pfa_parts(bytes)?
    };
    let private = match encrypted {
        Some(e) if plain => e,
        Some(e) => decrypt(&e, 55665, 4),
        None => Vec::new(),
    };
    let mut font = PsFont { kind: PsKind::Type1, ..Default::default() };
    let (encoding, weights) = parse_clear(&clear, &mut font);
    if !weights.is_empty() {
        warnings.push(format!("the multiple-master font was read at its default instance, the one its WeightVector gives ({})", fmt_list(&weights)));
    }
    // A font without an encrypted part keeps its private dictionary in the clear.
    let private_text: &[u8] = if private.is_empty() { &clear } else { &private };
    let (subrs, charstrings) = parse_private(private_text, &mut font, len_iv, &weights, warnings)?;
    if charstrings.is_empty() {
        return Err(bad("the Type 1 font has no CharStrings"));
    }

    // `.notdef` first, as tx and the compilers order a Type 1 font.
    let mut order: Vec<usize> = (0..charstrings.len()).collect();
    if let Some(i) = charstrings.iter().position(|(n, _)| n == ".notdef") {
        order.retain(|&j| j != i);
        order.insert(0, i);
    }
    let mut codes: HashMap<&str, Vec<u8>> = HashMap::new();
    for code in 0..=255u8 {
        let name = match &encoding {
            Encoding::Standard => PredefinedEncoding::Standard.name(code),
            Encoding::Custom(map) => map.get(&code).map_or(".notdef", String::as_str),
        };
        if name != ".notdef" {
            codes.entry(name).or_default().push(code);
        }
    }
    let mut failed = Vec::new();
    let mut uncountered = 0usize;
    let mut budget = FontBudget::with_limits(max_ops.min(MAX_FONT_OPS), MAX_FONT_WORK);
    for i in order {
        let Some((name, cs)) = charstrings.get(i) else { continue };
        let mut run = T1Run::new(&subrs, &weights);
        let result = run.run(cs, 0).map(|_| ());
        let finished = run.finish();
        if let Err(e) = result.and(finished) {
            failed.push(format!("{name} ({e})"));
        }
        budget.charge(op_cost(&run.ops), run.work)?;
        uncountered += usize::from(run.counters);
        font.glyphs.push(PsGlyph {
            name: name.clone(),
            codes: codes.get(name.as_str()).cloned().unwrap_or_default(),
            width: run.width,
            ops: run.ops,
            stems: Vec::new(),
        });
    }
    if !failed.is_empty() {
        warnings.push(format!(
            "{} {glyphs} could not be read in full: {}",
            failed.len(),
            list(&failed),
            glyphs = glyphcraft_model::noun(failed.len(), "glyph", "glyphs")
        ));
    }
    if uncountered > 0 {
        warnings.push(format!(
            "the counter hints of {uncountered} {glyphs} were not kept",
            glyphs = glyphcraft_model::noun(uncountered, "glyph", "glyphs")
        ));
    }
    Ok(font)
}

pub(crate) fn list(items: &[String]) -> String {
    const SHOWN: usize = 8;
    let mut out: Vec<&str> = items.iter().take(SHOWN).map(String::as_str).collect();
    let more = items.len().saturating_sub(SHOWN);
    let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
    out.dedup();
    format!("{}{tail}", out.join(", "))
}

/// The clear text and the encrypted part of a PFB file (segments of type 1 and 2, up to type 3).
fn pfb_parts(bytes: &[u8]) -> Result<(Vec<u8>, Option<Vec<u8>>), DecompileError> {
    let mut clear = Vec::new();
    let mut binary = Vec::new();
    let mut pos = 0usize;
    while let Some(&[0x80, kind]) = bytes.get(pos..pos + 2) {
        if kind == 3 {
            break;
        }
        let len = bytes
            .get(pos + 2..pos + 6)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map(u32::from_le_bytes)
            .ok_or_else(|| bad("a PFB segment header is cut short"))?;
        let start = pos + 6;
        let end = start.checked_add(len as usize).filter(|&e| e <= bytes.len()).ok_or_else(|| bad("a PFB segment runs past the end of the file"))?;
        let data = bytes.get(start..end).unwrap_or_default();
        match kind {
            1 if binary.is_empty() => clear.extend_from_slice(data),
            1 => {}
            2 => binary.extend_from_slice(data),
            _ => return Err(bad(format!("unknown PFB segment type {kind}"))),
        }
        pos = end;
    }
    if clear.is_empty() {
        return Err(bad("the PFB file has no text segment"));
    }
    Ok((clear, (!binary.is_empty()).then_some(binary)))
}

/// The clear text, the private part and whether that is plain text.
type PfaParts = (Vec<u8>, Option<Vec<u8>>, bool);

/// The clear text and the private part of a PFA file: hex after `eexec`, or binary, or (the
/// `true` of the third value) the plain text `detype1` writes, which needs no decryption.
fn pfa_parts(bytes: &[u8]) -> Result<PfaParts, DecompileError> {
    let Some(at) = find_eexec(bytes) else {
        return Ok((bytes.to_vec(), None, false));
    };
    let clear = bytes.get(..at + 5).unwrap_or_default().to_vec();
    let mut pos = at + 5;
    while bytes.get(pos).is_some_and(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')) {
        pos += 1;
    }
    let rest = bytes.get(pos..).unwrap_or_default();
    if is_plain_private(rest) {
        return Ok((clear, Some(rest.to_vec()), true));
    }
    let is_hex = rest.get(..4).is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit));
    if !is_hex {
        return Ok((clear, Some(rest.to_vec()), false));
    }
    let mut out = Vec::with_capacity(rest.len() / 2);
    let mut high: Option<u8> = None;
    for &b in rest {
        let v = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => break,
        };
        match high.take() {
            Some(h) => out.push(h << 4 | v),
            None => high = Some(v),
        }
    }
    Ok((clear, Some(out), false))
}

/// Whether the bytes after `eexec` are the Private dictionary as plain text: printable text from
/// the start, with `/Private` in the first lines. Encrypted data never passes.
fn is_plain_private(rest: &[u8]) -> bool {
    let head = rest.get(..rest.len().min(512)).unwrap_or_default();
    let text_end = head.iter().position(|&b| !(b.is_ascii_graphic() || is_space(b))).unwrap_or(head.len());
    text_end >= head.len().min(64) && find(head, b"/Private").is_some()
}

/// Where the `eexec` operator stands: after `currentfile`, or else the first `eexec`. The word can
/// come earlier, in a comment or a notice.
fn find_eexec(bytes: &[u8]) -> Option<usize> {
    let word = b"eexec";
    let mut first = None;
    for (at, _) in bytes.windows(word.len()).enumerate().filter(|(_, w)| *w == word.as_slice()) {
        let before = bytes.get(..at).unwrap_or_default().trim_ascii_end();
        if before.len() < at && before.ends_with(b"currentfile") {
            return Some(at);
        }
        first = first.or(Some(at));
    }
    first
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Type 1 decryption (eexec key 55665, charstring key 4330), dropping the first `skip` bytes.
pub(crate) fn decrypt(data: &[u8], key: u16, skip: usize) -> Vec<u8> {
    let mut r = key;
    let mut out = Vec::with_capacity(data.len());
    for &c in data {
        out.push(c ^ (r >> 8) as u8);
        r = (u16::from(c).wrapping_add(r)).wrapping_mul(52845).wrapping_add(22719);
    }
    out.into_iter().skip(skip).collect()
}

// ---------------------------------------------------------------------------------------------
// PostScript tokens

#[derive(Clone, Debug, PartialEq)]
enum Tok<'a> {
    Name(&'a [u8]),
    Word(&'a [u8]),
    Num(f64),
    Str(Vec<u8>),
    Open,
    Close,
}

struct Lexer<'a> {
    data: &'a [u8],
    pos: usize,
}

fn is_delim(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%') || is_space(b)
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0 | 0x0c)
}

impl<'a> Lexer<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn byte(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    fn regular(&mut self) -> &'a [u8] {
        let start = self.pos;
        while self.byte().is_some_and(|b| !is_delim(b)) {
            self.pos += 1;
        }
        self.data.get(start..self.pos).unwrap_or_default()
    }

    fn next(&mut self) -> Option<Tok<'a>> {
        loop {
            let b = self.byte()?;
            if is_space(b) {
                self.pos += 1;
            } else if b == b'%' {
                while self.byte().is_some_and(|b| b != b'\n' && b != b'\r') {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
        let b = self.byte()?;
        match b {
            b'/' => {
                self.pos += 1;
                Some(Tok::Name(self.regular()))
            }
            b'[' | b'{' => {
                self.pos += 1;
                Some(Tok::Open)
            }
            b']' | b'}' => {
                self.pos += 1;
                Some(Tok::Close)
            }
            b'(' => {
                self.pos += 1;
                Some(Tok::Str(self.string()))
            }
            b'<' | b'>' => {
                self.pos += 1;
                if b == b'<' && self.byte() != Some(b'<') {
                    // A hex string: kept as a word, its contents are never needed here.
                    while self.byte().is_some_and(|c| c != b'>') {
                        self.pos += 1;
                    }
                    self.pos += 1;
                    return Some(Tok::Word(b"<>"));
                }
                if self.byte() == Some(b) {
                    self.pos += 1;
                }
                Some(Tok::Word(if b == b'<' { b"<<" } else { b">>" }))
            }
            b')' => {
                self.pos += 1;
                Some(Tok::Word(b")"))
            }
            _ => {
                let text = self.regular();
                let number = std::str::from_utf8(text).ok().and_then(|t| t.parse::<f64>().ok()).filter(|v| v.is_finite());
                Some(match number {
                    Some(v) if text.first().is_some_and(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.')) => Tok::Num(v),
                    _ => Tok::Word(text),
                })
            }
        }
    }

    fn peek(&mut self) -> Option<Tok<'a>> {
        let at = self.pos;
        let t = self.next();
        self.pos = at;
        t
    }

    /// The rest of a `( … )` string, escapes resolved.
    fn string(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        while let Some(b) = self.byte() {
            self.pos += 1;
            match b {
                b'(' => {
                    depth += 1;
                    out.push(b);
                }
                b')' if depth == 0 => break,
                b')' => {
                    depth -= 1;
                    out.push(b);
                }
                b'\\' => {
                    let Some(e) = self.byte() else { break };
                    self.pos += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'0'..=b'7' => {
                            let mut v = u32::from(e - b'0');
                            for _ in 0..2 {
                                match self.byte() {
                                    Some(d @ b'0'..=b'7') => {
                                        v = v * 8 + u32::from(d - b'0');
                                        self.pos += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push((v & 0xFF) as u8);
                        }
                        b'\r' | b'\n' => {}
                        other => out.push(other),
                    }
                }
                _ => out.push(b),
            }
        }
        out
    }

    fn text(&mut self) -> Option<String> {
        match self.next()? {
            Tok::Str(s) => Some(latin1(&s)),
            Tok::Name(n) => Some(latin1(n)),
            _ => None,
        }
    }

    /// A number, or an array of one. Anything else keeps `now`, the value read before: the Blend
    /// dictionaries of a multiple-master font repeat the keys with a value for every design.
    fn number(&mut self, now: Option<f64>) -> Option<f64> {
        match self.next() {
            Some(Tok::Num(v)) => Some(v),
            Some(Tok::Open) => match self.array().as_slice() {
                [v] => Some(*v),
                more => now.or(more.first().copied()),
            },
            _ => now,
        }
    }

    /// `true` or `false`; anything else keeps `now`, as [`Self::number`] does.
    fn boolean(&mut self, now: Option<bool>) -> Option<bool> {
        match self.next() {
            Some(Tok::Word(b"true")) => Some(true),
            Some(Tok::Word(b"false")) => Some(false),
            _ => now,
        }
    }

    /// The numbers of an array whose opening bracket was just read, up to the closing one.
    fn array(&mut self) -> Vec<f64> {
        let mut out = Vec::new();
        while let Some(t) = self.next() {
            match t {
                Tok::Num(v) if out.len() < MAX_DICT_ARRAY => out.push(v),
                Tok::Num(_) => {}
                _ => break,
            }
        }
        out
    }

    /// [`Lexer::array_value`] of a multiple-master font: an array inside the array holds a value
    /// per master design and stands for their sum weighted by `weights`, added up in single
    /// precision as `tx` does. With an inner array of another length the result is empty.
    fn blended_value(&mut self, weights: &[f64]) -> Vec<f64> {
        if weights.is_empty() || self.peek() != Some(Tok::Open) {
            return self.array_value();
        }
        self.next();
        let mut out = Vec::new();
        while let Some(t) = self.next() {
            let v = match t {
                Tok::Num(v) => v,
                Tok::Open => {
                    let designs = self.array();
                    if designs.len() != weights.len() {
                        return Vec::new();
                    }
                    let sum = designs.iter().zip(weights).fold(0.0f32, |sum, (v, w)| sum + *v as f32 * *w as f32);
                    if sum.is_finite() { f64::from(sum) } else { 0.0 }
                }
                _ => break,
            };
            if out.len() < MAX_DICT_ARRAY {
                out.push(v);
            }
        }
        out
    }

    fn array_value(&mut self) -> Vec<f64> {
        match self.next() {
            Some(Tok::Open) => self.array(),
            Some(Tok::Num(v)) => vec![v],
            _ => Vec::new(),
        }
    }

    /// The numbers of an array, blended with `weights`, into `now`, which an array that cannot be
    /// read (one per design without the weights for it) leaves alone.
    fn list(&mut self, now: &mut Vec<f64>, weights: &[f64]) {
        let v = self.blended_value(weights);
        if !v.is_empty() {
            *now = v;
        }
    }

    /// A number or an array of one (`StdHW`), blended with `weights`; anything else keeps `now`, as
    /// [`Self::number`] does.
    fn blended_number(&mut self, now: Option<f64>, weights: &[f64]) -> Option<f64> {
        match self.blended_value(weights).as_slice() {
            [v] => Some(*v),
            more => now.or(more.first().copied()),
        }
    }

    /// The mnemonics of a `detype1` charstring, assembled into charstring bytes. The opening
    /// brace was not read yet. A token that is not a number or an operator makes the result a
    /// single undefined operator, so the glyph is reported as unreadable.
    fn text_charstring(&mut self) -> Option<Vec<u8>> {
        if self.next()? != Tok::Open {
            return None;
        }
        let mut out = Vec::new();
        let mut ok = true;
        loop {
            match self.next()? {
                Tok::Close => break,
                Tok::Num(v) => ok &= push_number(&mut out, v),
                Tok::Word(w) => match mnemonic(w) {
                    Some(bytes) => out.extend_from_slice(bytes),
                    None => ok = false,
                },
                _ => ok = false,
            }
        }
        Some(if ok { out } else { vec![0] })
    }

    /// `n` bytes after the single space that follows `RD`.
    fn binary(&mut self, n: usize) -> Option<&'a [u8]> {
        let start = self.pos + 1;
        let end = start.checked_add(n)?;
        let out = self.data.get(start..end)?;
        self.pos = end;
        Some(out)
    }
}

/// The charstring bytes of a Type 1 operator mnemonic. `callother` is `detype1`'s name for
/// `callothersubr`.
fn mnemonic(w: &[u8]) -> Option<&'static [u8]> {
    Some(match w {
        b"hstem" => &[1],
        b"vstem" => &[3],
        b"vmoveto" => &[4],
        b"rlineto" => &[5],
        b"hlineto" => &[6],
        b"vlineto" => &[7],
        b"rrcurveto" => &[8],
        b"closepath" => &[9],
        b"callsubr" => &[10],
        b"return" => &[11],
        b"hsbw" => &[13],
        b"endchar" => &[14],
        b"rmoveto" => &[21],
        b"hmoveto" => &[22],
        b"vhcurveto" => &[30],
        b"hvcurveto" => &[31],
        b"dotsection" => &[12, 0],
        b"vstem3" => &[12, 1],
        b"hstem3" => &[12, 2],
        b"seac" => &[12, 6],
        b"sbw" => &[12, 7],
        b"div" => &[12, 12],
        b"callothersubr" | b"callother" => &[12, 16],
        b"pop" => &[12, 17],
        b"setcurrentpoint" => &[12, 33],
        _ => return None,
    })
}

/// Appends a charstring integer; `false` for a number that is not a 32-bit integer.
fn push_number(out: &mut Vec<u8>, v: f64) -> bool {
    if v.fract() != 0.0 || !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&v) {
        return false;
    }
    let v = v as i32;
    match v {
        -107..=107 => out.push((v + 139) as u8),
        108..=1131 => {
            let w = v - 108;
            out.extend_from_slice(&[((w >> 8) + 247) as u8, (w & 0xFF) as u8]);
        }
        -1131..=-108 => {
            let w = -v - 108;
            out.extend_from_slice(&[((w >> 8) + 251) as u8, (w & 0xFF) as u8]);
        }
        _ => {
            out.push(255);
            out.extend_from_slice(&v.to_be_bytes());
        }
    }
    true
}

/// Text as Latin-1 (PostScript strings are bytes).
fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| char::from(c)).collect()
}

enum Encoding {
    Standard,
    Custom(BTreeMap<u8, String>),
}

/// Reads the clear text into `font`; returns the encoding and, of a multiple-master font, the
/// weight of each master design in the default instance (`WeightVector`).
fn parse_clear(text: &[u8], font: &mut PsFont) -> (Encoding, Vec<f64>) {
    let mut lx = Lexer::new(text);
    let mut weights = Vec::new();
    let mut encoding = Encoding::Standard;
    let top = &mut font.top;
    while let Some(t) = lx.next() {
        let Tok::Name(key) = t else { continue };
        match key {
            b"FontName" if font.font_name.is_empty() => font.font_name = lx.text().unwrap_or_default(),
            b"version" => top.version = lx.text(),
            b"Notice" => top.notice = lx.text(),
            b"Copyright" => top.copyright = lx.text(),
            b"FullName" => top.full_name = lx.text(),
            b"FamilyName" => top.family_name = lx.text(),
            b"Weight" if top.weight.is_none() => top.weight = lx.text(),
            b"isFixedPitch" => top.is_fixed_pitch = lx.boolean(Some(top.is_fixed_pitch)).unwrap_or(false),
            b"ItalicAngle" => top.italic_angle = lx.number(Some(top.italic_angle)).unwrap_or(0.0),
            b"UnderlinePosition" => top.underline_position = lx.number(Some(top.underline_position)).unwrap_or(-100.0),
            b"UnderlineThickness" => top.underline_thickness = lx.number(Some(top.underline_thickness)).unwrap_or(50.0),
            b"PaintType" => top.paint_type = lx.number(None).map_or(top.paint_type, |v| v as i64),
            b"UniqueID" => top.unique_id = lx.number(None).map(|v| v as i64).or(top.unique_id),
            b"StrokeWidth" => top.stroke_width = lx.number(Some(top.stroke_width)).unwrap_or(0.0),
            b"FSType" => top.fs_type = lx.number(None).map(|v| v as i64).or(top.fs_type),
            b"FontBBox" => {
                if let [a, b, c, d] = lx.array_value().as_slice() {
                    top.font_bbox = [*a, *b, *c, *d];
                }
            }
            b"FontMatrix" => {
                if let [a, b, c, d, e, f] = lx.array_value().as_slice() {
                    let m = [*a, *b, *c, *d, *e, *f];
                    top.font_matrix = (m != [0.001, 0.0, 0.0, 0.001, 0.0, 0.0]).then_some(m);
                }
            }
            b"Encoding" => encoding = parse_encoding(&mut lx),
            // The procedures of the font name the key too, without an array after it.
            b"WeightVector" if weights.is_empty() && lx.peek() == Some(Tok::Open) => {
                weights = lx.array_value();
                if !(2..=MAX_MASTERS).contains(&weights.len()) {
                    weights.clear();
                }
            }
            _ => {}
        }
    }
    (encoding, weights)
}

/// The value of `/Encoding`: a predefined encoding's name, a literal array of names, or an array
/// filled with `dup code /name put`, whose codes may be radix numbers.
fn parse_encoding(lx: &mut Lexer) -> Encoding {
    match lx.peek() {
        Some(Tok::Word(b"ISOLatin1Encoding")) => return Encoding::Custom(iso_latin1()),
        Some(Tok::Open) => {
            lx.next();
            let mut map = BTreeMap::new();
            let mut code = 0usize;
            while let Some(Tok::Name(name)) = lx.next() {
                let Ok(at) = u8::try_from(code) else { break };
                map.insert(at, latin1(name));
                code += 1;
            }
            return Encoding::Custom(map);
        }
        Some(Tok::Num(_)) => {}
        _ => return Encoding::Standard,
    }
    let mut map = BTreeMap::new();
    let mut last: [Option<Tok>; 3] = [None, None, None];
    while let Some(t) = lx.next() {
        if t == Tok::Word(b"def") {
            break;
        }
        if t == Tok::Word(b"put")
            && let [Some(Tok::Word(b"dup")), Some(code), Some(Tok::Name(name))] = &last
            && let Some(code) = character_code(code)
        {
            map.insert(code, latin1(name));
        }
        last = [last[1].take(), last[2].take(), Some(t)];
    }
    Encoding::Custom(map)
}

/// A code from 0 to 255, written as a number or in PostScript's radix form (`8#101`).
fn character_code(t: &Tok) -> Option<u8> {
    match t {
        Tok::Num(v) => (v.fract() == 0.0 && (0.0..=255.0).contains(v)).then_some(*v as u8),
        Tok::Word(w) => {
            let (base, digits) = std::str::from_utf8(w).ok()?.split_once('#')?;
            let base = base.parse::<u32>().ok().filter(|b| (2..=36).contains(b))?;
            u8::from_str_radix(digits, base).ok()
        }
        _ => None,
    }
}

/// PostScript's `ISOLatin1Encoding` (PostScript Language Reference, appendix E), the names of the
/// codes from 32 up in order; `.notdef` elsewhere.
const ISO_LATIN1: [(u8, &str); 3] = [
    (
        32,
        "space exclam quotedbl numbersign dollar percent ampersand quoteright parenleft parenright asterisk plus comma minus period slash \
         zero one two three four five six seven eight nine colon semicolon less equal greater question at \
         A B C D E F G H I J K L M N O P Q R S T U V W X Y Z bracketleft backslash bracketright asciicircum underscore quoteleft \
         a b c d e f g h i j k l m n o p q r s t u v w x y z braceleft bar braceright asciitilde",
    ),
    (144, "dotlessi grave acute circumflex tilde macron breve dotaccent dieresis .notdef ring cedilla .notdef hungarumlaut ogonek caron"),
    (
        160,
        "space exclamdown cent sterling currency yen brokenbar section dieresis copyright ordfeminine guillemotleft logicalnot hyphen registered macron \
         degree plusminus twosuperior threesuperior acute mu paragraph periodcentered cedilla onesuperior ordmasculine guillemotright onequarter onehalf threequarters questiondown \
         Agrave Aacute Acircumflex Atilde Adieresis Aring AE Ccedilla Egrave Eacute Ecircumflex Edieresis Igrave Iacute Icircumflex Idieresis \
         Eth Ntilde Ograve Oacute Ocircumflex Otilde Odieresis multiply Oslash Ugrave Uacute Ucircumflex Udieresis Yacute Thorn germandbls \
         agrave aacute acircumflex atilde adieresis aring ae ccedilla egrave eacute ecircumflex edieresis igrave iacute icircumflex idieresis \
         eth ntilde ograve oacute ocircumflex otilde odieresis divide oslash ugrave uacute ucircumflex udieresis yacute thorn ydieresis",
    ),
];

fn iso_latin1() -> BTreeMap<u8, String> {
    ISO_LATIN1.iter().flat_map(|&(first, names)| (first..=255).zip(names.split_whitespace().map(str::to_string))).collect()
}

type Charstrings = Vec<(String, Vec<u8>)>;

/// The Subrs array: one charstring per index, `None` where the font leaves a gap.
type Subrs = Vec<Option<Vec<u8>>>;

/// Reads the private part into `font`. In a multiple-master font (`weights` not empty) the `Blend`
/// dictionary repeats the zones and stem widths with a value per master design, which take the
/// place of the rounded ones before it, as `tx` reads them.
fn parse_private(
    text: &[u8],
    font: &mut PsFont,
    forced_len_iv: Option<i64>,
    weights: &[f64],
    warnings: &mut Vec<String>,
) -> Result<(Subrs, Charstrings), DecompileError> {
    let mut lx = Lexer::new(text);
    let mut len_iv: i64 = forced_len_iv.unwrap_or(4);
    let mut subrs = Vec::new();
    let mut charstrings = Vec::new();
    let p = &mut font.private;
    while let Some(t) = lx.next() {
        let Tok::Name(key) = t else { continue };
        match key {
            b"BlueValues" => lx.list(&mut p.blue_values, weights),
            b"OtherBlues" => lx.list(&mut p.other_blues, weights),
            b"FamilyBlues" => lx.list(&mut p.family_blues, weights),
            b"FamilyOtherBlues" => lx.list(&mut p.family_other_blues, weights),
            b"BlueScale" => p.blue_scale = lx.number(p.blue_scale),
            b"BlueShift" => p.blue_shift = lx.number(p.blue_shift),
            b"BlueFuzz" => p.blue_fuzz = lx.number(p.blue_fuzz),
            b"StdHW" => p.std_hw = lx.blended_number(p.std_hw, weights),
            b"StdVW" => p.std_vw = lx.blended_number(p.std_vw, weights),
            b"StemSnapH" => lx.list(&mut p.stem_snap_h, weights),
            b"StemSnapV" => lx.list(&mut p.stem_snap_v, weights),
            b"ForceBold" => p.force_bold = lx.boolean(p.force_bold),
            b"LanguageGroup" => p.language_group = lx.number(None).map(|v| v as i64).or(p.language_group),
            b"ExpansionFactor" => p.expansion_factor = lx.number(p.expansion_factor),
            b"lenIV" if forced_len_iv.is_none() => len_iv = lx.number(None).map_or(4, |v| v as i64).clamp(-1, 64),
            b"Subrs" if subrs.is_empty() => subrs = read_subrs(&mut lx, len_iv),
            b"CharStrings" => {
                let (read, whole) = read_charstrings(&mut lx, len_iv);
                // A synthetic font names /CharStrings before it defines the dictionary.
                if read.is_empty() {
                    continue;
                }
                charstrings = read;
                if !whole {
                    warnings.push(format!(
                        "the CharStrings dictionary breaks off after {} {glyphs}; the rest were not read",
                        charstrings.len(),
                        glyphs = glyphcraft_model::noun(charstrings.len(), "glyph", "glyphs")
                    ));
                }
                break;
            }
            _ => {}
        }
    }
    Ok((subrs, charstrings))
}

fn charstring(data: &[u8], len_iv: i64) -> Vec<u8> {
    if len_iv < 0 { data.to_vec() } else { decrypt(data, 4330, len_iv as usize) }
}

/// How a subroutine or glyph's charstring is stored after `RD`.
#[derive(Clone, Copy)]
enum CsLen {
    /// The encrypted form: this many bytes follow.
    Bytes(usize),
    /// The `detype1` form: `{ mnemonics }` follows, `##` stands where the length was.
    Text,
}

fn cs_len(t: Option<Tok>) -> Option<CsLen> {
    match t? {
        Tok::Num(n) if n >= 0.0 => Some(CsLen::Bytes(n as usize)),
        Tok::Word(b"##") => Some(CsLen::Text),
        _ => None,
    }
}

/// The charstring bytes (decrypted) that follow `RD`.
fn cs_body(lx: &mut Lexer, len: CsLen, len_iv: i64) -> Option<Vec<u8>> {
    match len {
        CsLen::Bytes(n) => lx.binary(n).map(|d| charstring(d, len_iv)),
        CsLen::Text => lx.text_charstring(),
    }
}

/// Whether `t` can be the procedure that reads the charstring. Fonts define it in their Private
/// dictionary, most as `RD` or `-|`, but the name is theirs to choose.
fn is_rd(t: &Tok) -> bool {
    matches!(t, Tok::Word(_))
}

/// Reads past the procedure that stores the charstring just read (`NP`, `|`, `ND`, `|-` or the
/// font's own name for it).
fn skip_store(lx: &mut Lexer) {
    if matches!(lx.peek(), Some(Tok::Word(w)) if !matches!(w, b"dup" | b"end")) {
        lx.next();
    }
}

fn is_trailer(t: &Tok) -> bool {
    matches!(t, Tok::Word(b"NP" | b"|" | b"ND" | b"|-" | b"noaccess" | b"put" | b"def" | b"readonly" | b"executeonly"))
}

fn read_subrs(lx: &mut Lexer, len_iv: i64) -> Vec<Option<Vec<u8>>> {
    let count = match lx.next() {
        Some(Tok::Num(n)) if n >= 0.0 => (n as usize).min(MAX_SUBRS),
        _ => return Vec::new(),
    };
    let mut subrs = vec![None; count];
    while let Some(t) = lx.peek() {
        if t == Tok::Word(b"array") || is_trailer(&t) {
            lx.next();
            continue;
        }
        if t != Tok::Word(b"dup") {
            break;
        }
        // `dup /CharStrings` can follow the last subroutine: that `dup` is left for the caller.
        let at = lx.pos;
        lx.next();
        let (Some(Tok::Num(index)), Some(len)) = (lx.next(), cs_len(lx.next())) else {
            lx.pos = at;
            break;
        };
        if !lx.next().is_some_and(|t| is_rd(&t)) {
            break;
        }
        let Some(data) = cs_body(lx, len, len_iv) else { break };
        skip_store(lx);
        if index >= 0.0
            && let Some(slot) = subrs.get_mut(index as usize)
        {
            *slot = Some(data);
        }
    }
    subrs
}

/// The glyphs of the CharStrings dictionary, and whether it was read to its end.
fn read_charstrings(lx: &mut Lexer, len_iv: i64) -> (Charstrings, bool) {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    while let Some(t) = lx.peek() {
        match t {
            Tok::Num(_) | Tok::Word(b"dict" | b"dup" | b"begin") => {
                lx.next();
            }
            t if is_trailer(&t) => {
                lx.next();
            }
            Tok::Name(name) => {
                lx.next();
                let Some(len) = cs_len(lx.next()) else { return (out, false) };
                if !lx.next().is_some_and(|t| is_rd(&t)) {
                    return (out, false);
                }
                let Some(data) = cs_body(lx, len, len_iv) else { return (out, false) };
                skip_store(lx);
                if out.len() >= MAX_GLYPHS {
                    return (out, false);
                }
                let name = latin1(name);
                if seen.insert(name.clone()) {
                    out.push((name, data));
                }
            }
            t => return (out, matches!(t, Tok::Word(_))),
        }
    }
    (out, false)
}

// ---------------------------------------------------------------------------------------------
// Charstrings: hint bookkeeping shared by Type 1 and Type 2

/// Collects a glyph's hints and writes them out in tx's order: the first set before the first
/// path operation, each replacement set after a [`PsOp::NewHints`].
#[derive(Default)]
pub(crate) struct Hints {
    pub emitted: bool,
    pub replacing: bool,
    pub pending: Vec<PsOp>,
}

impl Hints {
    pub fn stem(&mut self, op: PsOp) {
        if !op.in_range() {
            return;
        }
        if self.emitted {
            self.replacing = true;
        }
        if self.pending.len() < MAX_GLYPH_OPS {
            self.pending.push(op);
        }
    }

    /// A Type 1 hint replacement: the stems that follow are a set of their own. The set before it
    /// stays, also when nothing is drawn with it, as `tx` lists it.
    pub fn replace(&mut self) {
        if self.emitted {
            self.replacing = true;
        }
        if self.pending.len() < MAX_GLYPH_OPS && self.pending.last().is_some_and(|op| *op != PsOp::NewHints) {
            self.pending.push(PsOp::NewHints);
        }
    }

    /// Before a path operation. Fails, writing nothing, when the glyph would pass
    /// [`MAX_GLYPH_OPS`].
    pub fn flush(&mut self, ops: &mut Vec<PsOp>) -> Result<(), String> {
        if (!self.emitted || self.replacing) && ops.len().saturating_add(self.pending.len()).saturating_add(1) > MAX_GLYPH_OPS {
            return Err(TOO_MANY_OPS.into());
        }
        if !self.emitted {
            ops.append(&mut self.pending);
            self.emitted = true;
        } else if self.replacing {
            ops.push(PsOp::NewHints);
            ops.append(&mut self.pending);
        }
        self.replacing = false;
        Ok(())
    }
}

pub(crate) const TOO_MANY_OPS: &str = "too many operations";

/// What `ops` count towards [`MAX_FONT_OPS`]: a flex keeps its points in an allocation of its
/// own, about twice an operation's size.
pub(crate) fn op_cost(ops: &[PsOp]) -> usize {
    ops.len().saturating_add(2 * ops.iter().filter(|o| matches!(o, PsOp::Flex(..))).count())
}

/// What a whole font has spent so far, charged after each glyph: the font is refused once it
/// passes either limit.
pub(crate) struct FontBudget {
    ops: usize,
    work: usize,
    max_ops: usize,
    max_work: usize,
}

impl FontBudget {
    pub fn new() -> Self {
        Self::with_limits(MAX_FONT_OPS, MAX_FONT_WORK)
    }

    pub fn with_limits(max_ops: usize, max_work: usize) -> Self {
        Self { ops: 0, work: 0, max_ops, max_work }
    }

    pub fn charge(&mut self, ops: usize, work: usize) -> Result<(), DecompileError> {
        self.ops = self.ops.saturating_add(ops);
        self.work = self.work.saturating_add(work);
        if self.ops > self.max_ops {
            return Err(bad(format!("the glyphs hold more than {} hint and path operations, the limit for one font", self.max_ops)));
        }
        if self.work > self.max_work {
            return Err(bad(format!("the charstrings take more than {} steps to run, the limit for one font", self.max_work)));
        }
        Ok(())
    }
}

/// Reads a charstring number at `cs[i]` (first byte `b`, already consumed); Type 2 numbers 28
/// and 255 are handled by the caller.
pub(crate) fn short_number(b: u8, cs: &[u8], i: &mut usize) -> Option<f64> {
    match b {
        32..=246 => Some(f64::from(b) - 139.0),
        247..=250 => {
            let b1 = *cs.get(*i)?;
            *i += 1;
            Some(f64::from(u16::from(b - 247) * 256 + u16::from(b1)) + 108.0)
        }
        251..=254 => {
            let b1 = *cs.get(*i)?;
            *i += 1;
            Some(-f64::from(u16::from(b - 251) * 256 + u16::from(b1)) - 108.0)
        }
        _ => None,
    }
}

pub(crate) fn be_i32(cs: &[u8], i: &mut usize) -> Option<i32> {
    let b = cs.get(*i..*i + 4)?;
    *i += 4;
    Some(i32::from_be_bytes([*b.first()?, *b.get(1)?, *b.get(2)?, *b.get(3)?]))
}

/// Largest index of the array a charstring can store numbers in.
const MAX_BUILD_CHAR: f64 = 65_535.0;

enum Flow {
    Next,
    Return,
    End,
}

struct T1Run<'a> {
    subrs: &'a [Option<Vec<u8>>],
    /// The weights of the master designs of a multiple-master font, empty for any other.
    weights: &'a [f64],
    /// Whether a value was blended: from then on what is drawn is rounded, as `tx` rounds it.
    blended: bool,
    stack: Vec<f64>,
    /// The PostScript operand stack: what `callothersubr` leaves for `pop`.
    ps: Vec<f64>,
    /// The array other subroutines 19, 24 and 25 store numbers in.
    build_char: BTreeMap<i64, f64>,
    x: f64,
    y: f64,
    sbx: f64,
    sby: f64,
    width: f64,
    flex: Option<Vec<(f64, f64)>>,
    hints: Hints,
    ops: Vec<PsOp>,
    work: usize,
    /// Whether the glyph gave counter hints (other subroutines 12 and 13), which are not kept.
    counters: bool,
}

impl<'a> T1Run<'a> {
    fn new(subrs: &'a [Option<Vec<u8>>], weights: &'a [f64]) -> Self {
        Self {
            subrs,
            weights,
            blended: false,
            stack: Vec::new(),
            ps: Vec::new(),
            build_char: BTreeMap::new(),
            x: 0.0,
            y: 0.0,
            sbx: 0.0,
            sby: 0.0,
            width: 0.0,
            flex: None,
            hints: Hints::default(),
            ops: Vec::new(),
            work: 0,
            counters: false,
        }
    }

    fn finish(&mut self) -> Result<(), String> {
        if !self.hints.emitted {
            self.hints.flush(&mut self.ops)?;
        }
        Ok(())
    }

    fn push(&mut self, v: f64) -> Result<(), String> {
        if self.stack.len() >= MAX_STACK {
            return Err("operand stack overflow".into());
        }
        self.stack.push(self.single(v));
        Ok(())
    }

    /// `v` in single precision in a multiple-master font, whose operands `tx` keeps so: a blended
    /// coordinate near a half then rounds the same way.
    fn single(&self, v: f64) -> f64 {
        let single = v as f32;
        if self.weights.is_empty() || !single.is_finite() { v } else { f64::from(single) }
    }

    /// A coordinate of the current point: in a multiple-master font cut to four decimals after each
    /// operation, as `tx` does.
    fn cut(&self, v: f64) -> f64 {
        if self.weights.is_empty() { v } else { (v * 10_000.0).trunc() / 10_000.0 }
    }

    fn pop(&mut self) -> Result<f64, String> {
        self.stack.pop().ok_or_else(|| "operand stack underflow".to_string())
    }

    /// The last `n` operands; the stack is cleared.
    fn take<const N: usize>(&mut self) -> Result<[f64; N], String> {
        let len = self.stack.len();
        if len < N {
            return Err("too few operands".into());
        }
        let mut out = [0.0; N];
        for (o, v) in out.iter_mut().zip(self.stack.iter().skip(len - N)) {
            *o = *v;
        }
        self.stack.clear();
        Ok(out)
    }

    /// Collects a stem hint.
    fn stem(&mut self, op: PsOp) {
        let edges = |at: f64, width: f64| {
            let start = self.single(at);
            let end = self.single(start + width);
            ((start + 0.5).floor(), (end + 0.5).floor() - (start + 0.5).floor())
        };
        let op = match op {
            PsOp::HStem { y, dy, kind } if self.blended => {
                let (y, dy) = edges(y, dy);
                PsOp::HStem { y, dy, kind }
            }
            PsOp::VStem { x, dx, kind } if self.blended => {
                let (x, dx) = edges(x, dx);
                PsOp::VStem { x, dx, kind }
            }
            other => other,
        };
        self.hints.stem(op);
    }

    fn emit(&mut self, op: PsOp) -> Result<(), String> {
        let round = |v: f64| if self.blended { (v + 0.5).floor() } else { v };
        let op = match op {
            PsOp::Move(x, y) => PsOp::Move(round(x), round(y)),
            PsOp::Line(x, y) => PsOp::Line(round(x), round(y)),
            PsOp::Curve(c) => PsOp::Curve(c.map(round)),
            PsOp::Flex(c, depth) => PsOp::Flex(Box::new(c.map(round)), round(depth)),
            PsOp::Seac { adx, ady, base, accent } => PsOp::Seac { adx: round(adx), ady: round(ady), base, accent },
            other => other,
        };
        if self.ops.len() >= MAX_GLYPH_OPS {
            return Err(TOO_MANY_OPS.into());
        }
        if !op.in_range() {
            return Err(format!("a point lies outside the coordinate range of ±{MAX_COORDINATE}"));
        }
        self.hints.flush(&mut self.ops)?;
        self.ops.push(op);
        Ok(())
    }

    /// The advance width a glyph states as `width`.
    fn advance(&self, width: f64) -> f64 {
        if self.blended { (width + 0.5).floor() } else { width }
    }

    fn move_by(&mut self, dx: f64, dy: f64) -> Result<(), String> {
        (self.x, self.y) = (self.x + dx, self.y + dy);
        if let Some(points) = &mut self.flex {
            if points.len() < 16 {
                points.push((self.x, self.y));
            }
            return Ok(());
        }
        (self.x, self.y) = (self.cut(self.x), self.cut(self.y));
        self.emit(PsOp::Move(self.x, self.y))
    }

    fn line_by(&mut self, dx: f64, dy: f64) -> Result<(), String> {
        (self.x, self.y) = (self.cut(self.x + dx), self.cut(self.y + dy));
        self.emit(PsOp::Line(self.x, self.y))
    }

    fn curve_by(&mut self, d: [f64; 6]) -> Result<(), String> {
        let (x1, y1) = (self.x + d[0], self.y + d[1]);
        let (x2, y2) = (x1 + d[2], y1 + d[3]);
        let (x3, y3) = (self.cut(x2 + d[4]), self.cut(y2 + d[5]));
        self.x = x3;
        self.y = y3;
        self.emit(PsOp::Curve([x1, y1, x2, y2, x3, y3]))
    }

    fn run(&mut self, cs: &[u8], depth: usize) -> Result<Flow, String> {
        if depth > MAX_SUBR_DEPTH {
            return Err("subroutines nest too deeply".into());
        }
        let mut i = 0usize;
        while let Some(&b) = cs.get(i) {
            i += 1;
            self.work += 1;
            if self.work > MAX_CHARSTRING_WORK {
                return Err("the charstring does too much work".into());
            }
            let flow = match b {
                32..=254 => {
                    let v = short_number(b, cs, &mut i).ok_or("a number is cut short")?;
                    self.push(v)?;
                    Flow::Next
                }
                255 => {
                    let v = be_i32(cs, &mut i).ok_or("a number is cut short")?;
                    self.push(f64::from(v))?;
                    Flow::Next
                }
                12 => {
                    let b1 = *cs.get(i).ok_or("an operator is cut short")?;
                    i += 1;
                    self.escape(b1)?
                }
                10 => {
                    let index = self.pop()?;
                    let subrs = self.subrs;
                    let sub =
                        (index >= 0.0).then(|| subrs.get(index as usize)).flatten().and_then(|s| s.as_deref()).ok_or("a subroutine is missing")?;
                    match self.run(sub, depth + 1)? {
                        Flow::End => Flow::End,
                        _ => Flow::Next,
                    }
                }
                _ => self.op(b)?,
            };
            match flow {
                Flow::Next => {}
                Flow::Return => return Ok(Flow::Return),
                Flow::End => return Ok(Flow::End),
            }
        }
        Ok(Flow::Return)
    }

    fn op(&mut self, b: u8) -> Result<Flow, String> {
        match b {
            1 => {
                let [y, dy] = self.take()?;
                self.stem(PsOp::HStem { y: y + self.sby, dy, kind: StemKind::Stem });
            }
            3 => {
                let [x, dx] = self.take()?;
                self.stem(PsOp::VStem { x: x + self.sbx, dx, kind: StemKind::Stem });
            }
            4 => {
                let [dy] = self.take()?;
                self.move_by(0.0, dy)?;
            }
            5 => {
                let [dx, dy] = self.take()?;
                self.line_by(dx, dy)?;
            }
            6 => {
                let [dx] = self.take()?;
                self.line_by(dx, 0.0)?;
            }
            7 => {
                let [dy] = self.take()?;
                self.line_by(0.0, dy)?;
            }
            8 => {
                let d = self.take::<6>()?;
                self.curve_by(d)?;
            }
            9 => self.stack.clear(),
            11 => return Ok(Flow::Return),
            13 => {
                let [sbx, wx] = self.take()?;
                (self.sbx, self.sby, self.width) = (sbx, 0.0, self.advance(wx));
                (self.x, self.y) = (self.single(self.cut(sbx)), 0.0);
            }
            14 => {
                self.stack.clear();
                return Ok(Flow::End);
            }
            21 => {
                let [dx, dy] = self.take()?;
                self.move_by(dx, dy)?;
            }
            22 => {
                let [dx] = self.take()?;
                self.move_by(dx, 0.0)?;
            }
            30 => {
                let [dy1, dx2, dy2, dx3] = self.take()?;
                self.curve_by([0.0, dy1, dx2, dy2, dx3, 0.0])?;
            }
            31 => {
                let [dx1, dx2, dy2, dy3] = self.take()?;
                self.curve_by([dx1, 0.0, dx2, dy2, 0.0, dy3])?;
            }
            other => return Err(format!("unknown operator {other}")),
        }
        Ok(Flow::Next)
    }

    fn escape(&mut self, b: u8) -> Result<Flow, String> {
        match b {
            0 => self.stack.clear(),
            1 | 2 => {
                let v = self.take::<6>()?;
                for &[a, d] in v.as_chunks::<2>().0 {
                    let horizontal = b == 2;
                    self.stem(if horizontal {
                        PsOp::HStem { y: a + self.sby, dy: d, kind: StemKind::Stem3 }
                    } else {
                        PsOp::VStem { x: a + self.sbx, dx: d, kind: StemKind::Stem3 }
                    });
                }
            }
            6 => {
                let [asb, adx, ady, base, accent] = self.take()?;
                let code = |v: f64| v.clamp(0.0, 255.0) as u8;
                self.emit(PsOp::Seac { adx: adx + self.sbx - asb, ady, base: code(base), accent: code(accent) })?;
                return Ok(Flow::End);
            }
            7 => {
                let [sbx, sby, wx, _wy] = self.take()?;
                (self.sbx, self.sby, self.width) = (sbx, sby, self.advance(wx));
                (self.x, self.y) = (self.single(self.cut(sbx)), self.single(self.cut(sby)));
            }
            12 => {
                let b = self.pop()?;
                let a = self.pop()?;
                let v = if b == 0.0 { 0.0 } else { a / b };
                self.push(if v.is_finite() { v } else { 0.0 })?;
            }
            16 => {
                let other = self.pop()?;
                let n = self.pop()?;
                if !(0.0..=MAX_STACK as f64).contains(&n) {
                    return Err("bad othersubr argument count".into());
                }
                let n = n as usize;
                let start = self.stack.len().checked_sub(n).ok_or("too few othersubr arguments")?;
                let args = self.stack.split_off(start);
                self.othersubr(other, &args)?;
            }
            17 => {
                let v = self.ps.pop().unwrap_or(0.0);
                self.push(v)?;
            }
            33 => {
                let [x, y] = self.take()?;
                (self.x, self.y) = (self.cut(x), self.cut(y));
            }
            other => return Err(format!("unknown operator 12 {other}")),
        }
        Ok(Flow::Next)
    }

    /// The other subroutines of the Type 1 format (0 to 3) and of its multiple master supplement
    /// (Adobe TN 5015): 14 to 18 blend 1, 2, 3, 4 or 6 values, 19 to 25 and 27 compute and store.
    /// An unknown one hands its arguments back: `pop` returns the first of them first, since the
    /// interpreter moves them to the PostScript stack from the last to the first.
    fn othersubr(&mut self, other: f64, args: &[f64]) -> Result<(), String> {
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let slot = |v: f64| if (0.0..=MAX_BUILD_CHAR).contains(&v) { Ok(v as i64) } else { Err("a storage index is out of range") };
        match (other as i64, args) {
            (0, &[depth, ex, ey]) => {
                let points = self.flex.take().unwrap_or_default();
                if let [_, (x1, y1), (x2, y2), (x3, y3), (x4, y4), (x5, y5), (x6, y6)] = points.as_slice() {
                    let (x6, y6) = (self.cut(*x6), self.cut(*y6));
                    self.emit(PsOp::Flex(Box::new([*x1, *y1, *x2, *y2, *x3, *y3, *x4, *y4, *x5, *y5, x6, y6]), depth))?;
                } else {
                    self.emit(PsOp::Line(ex, ey))?;
                }
                (self.x, self.y) = (self.cut(ex), self.cut(ey));
                self.ps = vec![ey, ex];
            }
            (1, _) => {
                self.flex = Some(Vec::new());
                self.ps.clear();
            }
            (2, _) => self.ps.clear(),
            (12 | 13, _) => {
                self.counters = true;
                self.ps = args.iter().rev().copied().collect();
            }
            (3, &[subr]) => {
                self.hints.replace();
                self.ps = vec![subr];
            }
            (n @ 14..=18, _) => {
                // 1, 2, 3, 4 or 6 values: the first design's, then for each value what every other
                // design adds to it.
                let count = if n == 18 { 6 } else { (n - 13) as usize };
                let deltas = self.weights.len().saturating_sub(1);
                if deltas == 0 || args.len() != count * (deltas + 1) {
                    return Err("a blend that does not fit the font's master designs".into());
                }
                let (first, rest) = args.split_at(count);
                // Added up in single precision, from the first design on, as `tx` does.
                let blend = |(v, added): (&f64, &[f64])| {
                    let added = added.iter().zip(self.weights.iter().skip(1));
                    finite(f64::from(added.fold(*v as f32, |sum, (d, w)| sum + *d as f32 * *w as f32)))
                };
                // The first `pop` takes the first value.
                self.ps = first.iter().zip(rest.chunks_exact(deltas)).map(blend).rev().collect();
                self.blended = true;
            }
            (19, &[at]) => {
                self.ps.clear();
                self.build_char.extend((slot(at)?..).zip(self.weights.iter().copied()));
            }
            (n @ 20..=23, &[a, b]) => {
                self.ps = vec![finite(match n {
                    20 => a + b,
                    21 => a - b,
                    22 => a * b,
                    _ => a / b,
                })];
            }
            (24, &[v, at]) => {
                self.ps.clear();
                self.build_char.insert(slot(at)?, v);
            }
            (25, &[at]) => self.ps = vec![self.build_char.get(&slot(at)?).copied().unwrap_or(0.0)],
            (27, &[a, b, c, d]) => self.ps = vec![if c <= d { a } else { b }],
            _ => self.ps = args.iter().rev().copied().collect(),
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// The dump in tx's form

/// A number as tx prints it: `%g`, six significant digits.
pub fn fmt_num(v: f64) -> String {
    fmt_g(v, 6)
}

/// `v` in C's `%.{precision}g` form.
pub fn fmt_g(v: f64, precision: usize) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    if v == 0.0 {
        return "0".into();
    }
    let p = precision.clamp(1, 17);
    let sci = format!("{:.*e}", p - 1, v);
    let Some((mantissa, exp)) = sci.split_once('e') else { return sci };
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: String| if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if exp < -4 || exp >= p as i32 {
        let m = trim(mantissa.to_string());
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{m}e{sign}{:02}", exp.abs());
    }
    let decimals = (p as i32 - 1 - exp).max(0) as usize;
    trim(format!("{v:.decimals$}"))
}

fn fmt_list(v: &[f64]) -> String {
    format!("{{{}}}", v.iter().map(|x| fmt_num(*x)).collect::<Vec<_>>().join(","))
}

impl PsFont {
    /// The dictionaries as `tx -dump -0` prints them, from `## Top Dict` on.
    pub fn dump_dicts(&self) -> String {
        let mut out = String::new();
        let mut line = |key: &str, value: String| {
            let _ = writeln!(out, "{key:<20}{value}");
        };
        let t = &self.top;
        out_line_str(&mut line, "version", &t.version);
        out_line_str(&mut line, "Notice", &t.notice);
        out_line_str(&mut line, "Copyright", &t.copyright);
        out_line_str(&mut line, "FullName", &t.full_name);
        out_line_str(&mut line, "FamilyName", &t.family_name);
        out_line_str(&mut line, "Weight", &t.weight);
        if t.is_fixed_pitch {
            line("isFixedPitch", "true".into());
        }
        if t.italic_angle != 0.0 {
            line("ItalicAngle", fmt_num(t.italic_angle));
        }
        if t.underline_position != -100.0 {
            line("UnderlinePosition", fmt_num(t.underline_position));
        }
        if t.underline_thickness != 50.0 {
            line("UnderlineThickness", fmt_num(t.underline_thickness));
        }
        if t.paint_type != 0 {
            line("PaintType", t.paint_type.to_string());
        }
        if let Some(id) = t.unique_id {
            line("UniqueID", id.to_string());
        }
        line("FontBBox", fmt_list(&t.font_bbox));
        if t.stroke_width != 0.0 {
            line("StrokeWidth", fmt_num(t.stroke_width));
        }
        if let Some(fs) = t.fs_type {
            line("FSType", fs.to_string());
        }
        out_line_str(&mut line, "BaseFontName", &t.base_font_name);
        let kind = match self.kind {
            PsKind::Type1 => "Type 1 (name-keyed)",
            PsKind::Cff => "CFF (name-keyed)",
            PsKind::CffCid => "CFF (CID-keyed)",
        };
        line("sup.srcFontType", kind.into());
        let upem = self.units_per_em();
        if upem != 1000 {
            line("sup.UnitsPerEm", upem.to_string());
        }
        line("sup.nGlyphs", self.glyphs.len().to_string());
        let mut out = format!("## Top Dict\n{out}");
        let _ = writeln!(out, "## FontDict[0]");
        let _ = writeln!(out, "{:<20}\"{}\"", "FontName", self.font_name);
        if let Some(m) = &t.font_matrix {
            let _ = writeln!(out, "{:<20}{{{}}}", "FontMatrix", m.iter().map(|v| fmt_g(f64::from(*v as f32), 8)).collect::<Vec<_>>().join(","));
        }
        let _ = writeln!(out, "## Private");
        let p = &self.private;
        let mut line = |key: &str, value: String| {
            let _ = writeln!(out, "{key:<20}{value}");
        };
        for (key, v) in [
            ("BlueValues", &p.blue_values),
            ("OtherBlues", &p.other_blues),
            ("FamilyBlues", &p.family_blues),
            ("FamilyOtherBlues", &p.family_other_blues),
        ] {
            if !v.is_empty() {
                line(key, fmt_list(v));
            }
        }
        for (key, v, default) in [
            ("BlueScale", p.blue_scale, DEFAULT_BLUE_SCALE),
            ("BlueShift", p.blue_shift, DEFAULT_BLUE_SHIFT),
            ("BlueFuzz", p.blue_fuzz, DEFAULT_BLUE_FUZZ),
        ] {
            if let Some(v) = v.filter(|v| *v != default) {
                line(key, fmt_num(v));
            }
        }
        for (key, v) in [("StdHW", p.std_hw), ("StdVW", p.std_vw)] {
            if let Some(v) = v {
                line(key, fmt_num(v));
            }
        }
        for (key, v) in [("StemSnapH", &p.stem_snap_h), ("StemSnapV", &p.stem_snap_v)] {
            if !v.is_empty() {
                line(key, fmt_list(v));
            }
        }
        if p.force_bold == Some(true) {
            line("ForceBold", "true".into());
        }
        if let Some(g) = p.language_group.filter(|g| *g != 0) {
            line("LanguageGroup", g.to_string());
        }
        if let Some(e) = p.expansion_factor.filter(|e| *e != DEFAULT_EXPANSION_FACTOR) {
            line("ExpansionFactor", fmt_num(e));
        }
        out
    }

    /// The glyphs as `tx -dump -6` prints them, from `## glyph[tag]` on.
    pub fn dump_glyphs(&self) -> String {
        let mut out = String::from("## glyph[tag] {name,encoding,path}\n");
        for (i, g) in self.glyphs.iter().enumerate() {
            let enc = if g.codes.is_empty() { "-".to_string() } else { g.codes.iter().map(|c| format!("0x{c:02X}")).collect::<Vec<_>>().join("+") };
            let _ = writeln!(out, "glyph[{i}] {{{},{enc},", g.name);
            let _ = writeln!(out, "  {} width", fmt_num(g.width));
            for op in &g.ops {
                let n = fmt_num;
                let text = match op {
                    PsOp::HStem { y, dy, kind } => stem_text(*y, *dy, *kind, true),
                    PsOp::VStem { x, dx, kind } => stem_text(*x, *dx, *kind, false),
                    PsOp::NewHints => "newhints".into(),
                    PsOp::NewGroup => "newgroup".into(),
                    PsOp::Move(x, y) => format!("{} {} move", n(*x), n(*y)),
                    PsOp::Line(x, y) => format!("{} {} line", n(*x), n(*y)),
                    PsOp::Curve(c) => format!("{} curve", c.iter().map(|v| n(*v)).collect::<Vec<_>>().join(" ")),
                    PsOp::Flex(c, depth) => format!("{} {} flex", c.iter().map(|v| n(*v)).collect::<Vec<_>>().join(" "), n(*depth)),
                    PsOp::Seac { adx, ady, base, accent } => format!("{} {} {base} {accent} seac", n(*adx), n(*ady)),
                };
                let _ = writeln!(out, "  {text}");
            }
            let _ = writeln!(out, "  endchar}}");
        }
        out
    }

    /// Units per em from the font matrix (1000 when it is the default or not a plain scale).
    pub fn units_per_em(&self) -> u16 {
        let Some([a, b, c, d, _, _]) = self.top.font_matrix else { return 1000 };
        if b != 0.0 || c != 0.0 || a <= 0.0 || (a - d).abs() > 1e-9 {
            return 1000;
        }
        let upem = (1.0 / a).round();
        if upem >= f64::from(*UPM_RANGE.start()) && upem <= f64::from(*UPM_RANGE.end()) { upem as u16 } else { 1000 }
    }
}

fn out_line_str(line: &mut impl FnMut(&str, String), key: &str, v: &Option<String>) {
    if let Some(v) = v {
        line(key, format!("\"{v}\""));
    }
}

fn stem_text(pos: f64, delta: f64, kind: StemKind, horizontal: bool) -> String {
    let n = fmt_num;
    let axis = if horizontal { 'h' } else { 'v' };
    match kind {
        StemKind::Stem if horizontal && delta == -20.0 => format!("{} topedge", n(pos)),
        StemKind::Stem if horizontal && delta == -21.0 => format!("{} bottomedge", n(pos + delta)),
        StemKind::Stem => format!("{} {} {axis}stem", n(pos), n(pos + delta)),
        StemKind::Stem3 => format!("{} {} {axis}stem3", n(pos), n(pos + delta)),
        StemKind::Counter => format!("{} {} {axis}cntr", n(pos), n(pos + delta)),
    }
}

// ---------------------------------------------------------------------------------------------
// The model

fn number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        Value::Number(Number::int(v as i64))
    } else {
        Value::Number(Number::float(v).unwrap_or_else(|| Number::int(0)))
    }
}

/// A numeric layer hint: `place` is (position, width); ghost hints have width 0 at their edge.
fn hint(horizontal: bool, kind: &str, place: (f64, f64)) -> Hint {
    let mut d = Dict::new();
    if horizontal {
        d.insert("horizontal", Value::Number(Number::int(1)));
    }
    d.insert("place", Value::Array(Array { items: vec![number(place.0), number(place.1)], layout: Layout::Compact, ..Default::default() }));
    d.insert("type", Value::String(Str::new(kind)));
    Hint::new(Family::Glyphs, Value::Dict(d))
}

/// The distinct stems of a glyph as layer hints, in first-seen order; counter hints are left out.
/// `g.stems` come first, so a CFF glyph keeps the stems no hint mask selects.
pub(crate) fn layer_hints(g: &PsGlyph) -> Vec<Hint> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for op in g.stems.iter().chain(&g.ops) {
        let Some((horizontal, kind, place)) = stem_place(op) else { continue };
        if out.len() < glyphcraft_model::MAX_LAYER_HINTS && seen.insert((horizontal, kind, place.0.to_bits(), place.1.to_bits())) {
            out.push(hint(horizontal, kind, place));
        }
    }
    out
}

/// A stem operator's direction, hint type and (position, width); `None` for a counter hint and
/// any other operator.
fn stem_place(op: &PsOp) -> Option<(bool, &'static str, (f64, f64))> {
    let (horizontal, pos, delta, kind) = match op {
        PsOp::HStem { y, dy, kind } => (true, *y, *dy, *kind),
        PsOp::VStem { x, dx, kind } => (false, *x, *dx, *kind),
        _ => return None,
    };
    if kind == StemKind::Counter {
        return None;
    }
    let (kind, place) = if horizontal && delta == -20.0 {
        ("TopGhost", (pos, 0.0))
    } else if horizontal && delta == -21.0 {
        ("BottomGhost", (pos + delta, 0.0))
    } else if delta < 0.0 {
        ("Stem", (pos + delta, -delta))
    } else {
        ("Stem", (pos, delta))
    };
    Some((horizontal, kind, place))
}

/// Every stem of `stems` as a layer hint, repeats included.
pub(crate) fn stem_hints(stems: &[PsOp]) -> Vec<Hint> {
    stems.iter().filter_map(stem_place).map(|(horizontal, kind, place)| hint(horizontal, kind, place)).collect()
}

fn draw(ops: &[PsOp]) -> Vec<glyphcraft_model::Path> {
    let mut pen = CubicPen::default();
    let f = |v: f64| v as f32;
    for op in ops {
        match op {
            PsOp::Move(x, y) => pen.move_to(f(*x), f(*y)),
            PsOp::Line(x, y) => pen.line_to(f(*x), f(*y)),
            PsOp::Curve(c) => pen.curve_to(f(c[0]), f(c[1]), f(c[2]), f(c[3]), f(c[4]), f(c[5])),
            PsOp::Flex(c, _) => {
                let c: &[f64; 12] = c;
                pen.curve_to(f(c[0]), f(c[1]), f(c[2]), f(c[3]), f(c[4]), f(c[5]));
                pen.curve_to(f(c[6]), f(c[7]), f(c[8]), f(c[9]), f(c[10]), f(c[11]));
            }
            _ => {}
        }
    }
    pen.finish()
}

/// The style name in a full name: what follows the family name and a space or hyphen ("Bold
/// Italic" in "Foo Sans Bold Italic"). `None` when the full name does not start with the family
/// name as whole words, or says nothing more.
fn style_of_full_name(full: &str, family: &str) -> Option<String> {
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let (full, family) = (words(full), words(family));
    if family.is_empty() {
        return None;
    }
    let rest = full.strip_prefix(family.as_str())?;
    let style = rest.trim_start_matches([' ', '-']);
    (style.len() < rest.len() && !style.is_empty()).then(|| style.to_string())
}

/// Reads a [`PsFont`] into a one-master document (see the module notes).
pub fn to_font(ps: &PsFont, mut warnings: Vec<String>) -> Result<Decompiled, DecompileError> {
    // Names, made unique where the font repeats one.
    let mut unique = UniqueNames::default();
    let mut names = Vec::with_capacity(ps.glyphs.len());
    let mut by_ps_name: HashMap<&str, String> = HashMap::new();
    for (i, g) in ps.glyphs.iter().enumerate() {
        let base = Some(clean_name(&g.name)).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| format!("glyph{i:05}"));
        let name = unique.add(base);
        by_ps_name.entry(g.name.as_str()).or_insert_with(|| name.clone());
        names.push(name);
    }

    let data = glyphcraft_model::glyphdata::GlyphData::new().ok();
    if data.is_none() {
        warnings.push("the glyph database could not be loaded: no code points were assigned".into());
    }
    let mut used = HashSet::new();
    let mut seac_missing = 0usize;
    let mut glyphs = Vec::with_capacity(ps.glyphs.len());
    for (g, name) in ps.glyphs.iter().zip(&names) {
        let mut layer = Layer::new(MASTER, if g.width.abs() <= MAX_COORDINATE { g.width } else { 0.0 });
        layer.shapes.extend(draw(&g.ops).into_iter().map(Shape::Path));
        for op in &g.ops {
            if let PsOp::Seac { adx, ady, base, accent } = op {
                // A code the standard encoding leaves free selects no glyph.
                let part = |code: u8| Some(PredefinedEncoding::Standard.name(code)).filter(|n| *n != ".notdef").and_then(|n| by_ps_name.get(n));
                let (Some(base), Some(accent)) = (part(*base), part(*accent)) else {
                    seac_missing += 1;
                    continue;
                };
                for (glyph, dx, dy) in [(base, 0.0, 0.0), (accent, *adx, *ady)] {
                    layer.shapes.push(Shape::Component(Component {
                        id: Default::default(),
                        glyph: glyph.clone(),
                        transform: Transform::Matrix([1.0, 0.0, 0.0, 1.0, dx, dy]),
                        info: Default::default(),
                        extra: Default::default(),
                    }));
                }
            }
        }
        layer.shapes.retain(|s| !matches!(s, Shape::Path(p) if p.to_bez().is_err()));
        let hints = layer_hints(g);
        if !hints.is_empty() {
            layer.info.hints = hints;
        }
        let mut glyph = Glyph::new(name.clone());
        if let Some(data) = &data
            && !name.contains('.')
        {
            let text = data.name_to_text(name);
            let mut chars = text.chars();
            if let (Some(c), None) = (chars.next(), chars.next())
                && used.insert(u32::from(c))
            {
                glyph.unicodes = vec![u32::from(c)];
            }
        }
        glyph.layers.push(layer);
        glyphs.push(glyph);
    }
    if seac_missing > 0 {
        warnings.push(format!(
            "{seac_missing} accented {glyphs} left empty",
            glyphs = glyphcraft_model::noun(
                seac_missing,
                "glyph names a base or accent the font lacks; it was",
                "glyphs name a base or accent the font lacks; they were"
            )
        ));
    }

    let top = &ps.top;
    let units_per_em = ps.units_per_em();
    if let Some([a, b, c, d, e, f]) = top.font_matrix {
        if units_per_em == 1000 && ((a - 0.001).abs() > 1e-9 || b != 0.0 || c != 0.0 || (d - 0.001).abs() > 1e-9) {
            warnings.push("the font matrix is not a plain scale: outlines were read untransformed at 1000 units per em".into());
        }
        if e != 0.0 || f != 0.0 {
            warnings.push(format!("the font matrix moves every glyph by ({}, {}) em: outlines were read without the move", fmt_num(e), fmt_num(f)));
        }
    }
    let family_name = [&top.family_name, &top.full_name]
        .into_iter()
        .flatten()
        .find(|n| !clean_name(n).trim().is_empty())
        .cloned()
        .unwrap_or_else(|| ps.font_name.clone());
    let style = top
        .full_name
        .as_deref()
        .and_then(|full| style_of_full_name(full, &family_name))
        .or_else(|| top.weight.clone())
        .filter(|s| !clean_name(s).trim().is_empty())
        .unwrap_or_else(|| "Regular".into());

    let (defs, values, zones) = metrics(ps, &glyphs);
    let mut master = Master { id: MASTER.into(), name: clean_name(&style), metric_values: Keyed::as_read(values), zones, ..Default::default() };
    let p = &ps.private;
    let (mut stems, mut widths) = (Vec::new(), Vec::new());
    for (horizontal, snaps, std) in [(true, &p.stem_snap_h, p.std_hw), (false, &p.stem_snap_v, p.std_vw)] {
        for (i, w) in stem_widths(snaps, std).into_iter().enumerate() {
            stems.push(StemDef { name: format!("{}Stem{i}", if horizontal { 'h' } else { 'v' }), horizontal, ..Default::default() });
            widths.push(w);
        }
    }
    master.stem_values = Keyed::as_read(widths);
    for (key, v) in [("blueScale", p.blue_scale), ("blueShift", p.blue_shift), ("blueFuzz", p.blue_fuzz)] {
        if let Some(v) = v {
            master.params.set(key, number(v));
        }
    }

    let mut info = FontInfo::default();
    private_params(p, &mut info.params);
    // Under the names an opened OpenType font's values have; the export's defaults are not stated.
    for (key, v, default) in [("underlinePosition", top.underline_position, -100.0), ("underlineThickness", top.underline_thickness, 50.0)] {
        if v != default && usable(v) {
            info.params.set(key, number(v));
        }
    }
    // The PostScript value is the centre of the line; `post` states its top, which an export
    // takes from this key.
    let line_top = top.underline_position + top.underline_thickness / 2.0;
    if usable(line_top) {
        master.user_data.0.insert("public.openTypePostUnderlinePosition", number(line_top));
    }
    let advances: Vec<u16> =
        glyphs.iter().map(|g| g.layers.first().map_or(0.0, |l| l.width.round().clamp(0.0, f64::from(u16::MAX))) as u16).collect();
    let chars = glyphs.iter().enumerate().flat_map(|(i, g)| g.unicodes.iter().map(move |c| (*c, i)));
    let monospaced = glyphcraft_spacing::monospace::monospaced(&advances, chars, |_| false) == Some(true);
    if top.is_fixed_pitch != monospaced {
        info.params.set("postscriptIsFixedPitch", Value::Number(Number::int(i64::from(top.is_fixed_pitch))));
    }
    if let Some(fs) = top.fs_type.filter(|fs| *fs != 1 << 3) {
        let bits = (0..16i64).filter(|b| fs & (1 << b) != 0).map(|b| Value::Number(Number::int(b))).collect();
        info.params.set("fsType", Value::Array(Array { items: bits, ..Default::default() }));
    }
    if let Some(c) = top.copyright.as_ref().or(top.notice.as_ref()) {
        info.properties.set("copyrights", c, true);
    }
    if let (Some(_), Some(notice)) = (&top.copyright, &top.notice) {
        info.properties.set("trademarks", notice, true);
    }
    for (key, text) in [("postscriptFullName", &top.full_name), ("postscriptWeightName", &top.weight)] {
        if let Some(text) = text.as_ref().filter(|t| !t.trim().is_empty()) {
            info.params.set(key, Value::String(Str::new(text.as_str())));
        }
    }
    // As a compiled font's name ID 6: stated only when the export would make another.
    let family_for_name = clean_name(&family_name);
    if !ps.font_name.is_empty() && ps.font_name != crate::info::default_postscript_name(&family_for_name, &clean_name(&style)) {
        info.properties.set("postscriptFontName", &ps.font_name, false);
    }
    let version = top.version.as_deref().and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(1.0);
    // Whole thousandths, so 1.9996 is 2.000 and not 1.1000.
    let thousandths = (version * 1000.0).round();

    // The glyph order, as an opened binary records it.
    let mut extra = glyphcraft_model::Extra::new();
    let mut param = Dict::new();
    param.insert("name", Value::String("glyphOrder".into()));
    param.insert(
        "value",
        Value::Array(Array {
            items: names.iter().map(|n| Value::String(Str::new(n.as_str()))).collect(),
            layout: Layout::Multiline,
            ..Default::default()
        }),
    );
    extra.push(
        Family::Glyphs,
        "customParameters",
        Value::Array(Array { items: vec![Value::Dict(param)], layout: Layout::Multiline, ..Default::default() }),
    );

    let mut font = Font {
        source: Source { format: SourceFormat::Binary, ..Default::default() },
        family_name: clean_name(&family_name),
        units_per_em,
        version_major: (thousandths / 1000.0).floor().min(f64::from(u16::MAX)) as u16,
        version_minor: (thousandths % 1000.0) as u16,
        axes: Default::default(),
        metrics: defs.into(),
        stems: stems.into(),
        numbers: Defs::default(),
        masters: Arc::new(vec![master]),
        instances: Arc::default(),
        glyphs: GlyphTable::from_glyphs(glyphs.into_iter().map(Arc::new).collect()),
        info: Arc::new(info),
        kerning: Arc::default(),
        features: Arc::default(),
        groups: Arc::default(),
        display_strings: Arc::default(),
        note: String::new(),
        files: Arc::default(),
        bitmap_strikes: Arc::default(),
        scans: Arc::default(),
        extra: Arc::new(extra),
    };
    crate::cid::import(ps, &mut font, &mut warnings);
    font.check()?;
    Ok(Decompiled { font, warnings, assets: Default::default(), layout: None })
}

/// The highest or lowest on-curve or off-curve point of a glyph's paths.
fn extreme(glyphs: &[Glyph], names: &[&str], top: bool) -> Option<f64> {
    names.iter().find_map(|name| {
        let g = glyphs.iter().find(|g| g.name == *name)?;
        let ys = g
            .layers
            .first()?
            .shapes
            .iter()
            .filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None })
            .flat_map(|p| p.nodes.iter().map(|n| n.y));
        if top { ys.reduce(f64::max) } else { ys.reduce(f64::min) }
    })
}

/// Vertical metrics measured on the usual glyphs, with the Private dict's zones as overshoots
/// where a zone starts at a metric, and as extra zones otherwise.
fn metrics(ps: &PsFont, glyphs: &[Glyph]) -> (Vec<MetricDef>, Vec<MetricValue>, Vec<AlignmentZone>) {
    // A value the model cannot hold would make it refuse the whole font.
    let [_, ymin, _, ymax] = ps.top.font_bbox.map(|v| if usable(v) { v } else { 0.0 });
    let ascender = extreme(glyphs, &["d", "l", "h"], true).unwrap_or(ymax);
    let cap = extreme(glyphs, &["H", "I"], true).unwrap_or(0.0);
    let x_height = extreme(glyphs, &["x", "z"], true).unwrap_or(0.0);
    let descender = extreme(glyphs, &["p", "q"], false).unwrap_or(ymin);
    let mut defs = vec![
        MetricDef::new(metric::ASCENDER),
        MetricDef::new(metric::CAP_HEIGHT),
        MetricDef::new(metric::X_HEIGHT),
        MetricDef::new(metric::BASELINE),
        MetricDef::new(metric::DESCENDER),
    ];
    let mut values: Vec<MetricValue> = [ascender, cap, x_height, 0.0, descender].map(|pos| MetricValue { pos, over: 0.0 }).to_vec();
    let mut zones = Vec::new();
    let p = &ps.private;
    for (i, (lo, hi)) in pairs(&p.blue_values).into_iter().enumerate() {
        if i == 0 && lo <= 0.0 && hi >= 0.0 {
            if let Some(v) = values.get_mut(3) {
                v.over = lo;
            }
            continue;
        }
        let slot = values.iter_mut().take(3).find(|v| v.pos == lo && v.over == 0.0);
        match slot {
            Some(v) => v.over = hi - lo,
            None => zones.push(AlignmentZone { pos: lo, size: hi - lo }),
        }
    }
    for (lo, hi) in pairs(&p.other_blues) {
        match values.get_mut(4).filter(|v| v.pos == hi && v.over == 0.0) {
            Some(v) => v.over = lo - hi,
            None => zones.push(AlignmentZone { pos: hi, size: lo - hi }),
        }
    }
    if ps.top.italic_angle != 0.0 && usable(ps.top.italic_angle) {
        defs.push(MetricDef::new(metric::ITALIC_ANGLE));
        // PostScript counts counter-clockwise; the metric is positive for a slant to the right.
        values.push(MetricValue { pos: -ps.top.italic_angle, over: 0.0 });
    }
    (defs, values, zones)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_division_past_the_float_range_pushes_zero() {
        let max = [255, 0x7F, 0xFF, 0xFF, 0xFF];
        // 2147483647, then 1 divided by 2147483647 thirty-four times: a subnormal quotient.
        let mut cs = [max.as_slice(), &[140]].concat();
        for _ in 0..34 {
            cs.extend(max);
            cs.extend([12, 12]);
        }
        // 2147483647 / that is infinite; then `0 rmoveto` uses it as x.
        cs.extend([12, 12, 139, 21, 14]);
        let mut run = T1Run::new(&[], &[]);
        run.run(&cs, 0).unwrap();
        assert_eq!(run.ops, vec![PsOp::Move(0.0, 0.0)]);
    }

    #[test]
    fn encodings_written_in_other_forms_give_their_codes() {
        let codes = |text: &str, code: u8| match parse_encoding(&mut Lexer::new(text.as_bytes())) {
            Encoding::Custom(map) => map.get(&code).cloned(),
            Encoding::Standard => Some("standard".into()),
        };
        assert_eq!(codes("[/.notdef /B /A] readonly def", 2).as_deref(), Some("A"));
        assert_eq!(codes("256 array dup 8#101 /alpha put readonly def", 65).as_deref(), Some("alpha"));
        assert_eq!(codes("256 array dup 16#42 /beta put def", 66).as_deref(), Some("beta"));
        assert_eq!(codes("ISOLatin1Encoding def", 45).as_deref(), Some("minus"));
        assert_eq!(codes("ISOLatin1Encoding def", 122).as_deref(), Some("z"));
        assert_eq!(codes("ISOLatin1Encoding def", 158).as_deref(), Some("ogonek"));
        assert_eq!(codes("ISOLatin1Encoding def", 233).as_deref(), Some("eacute"));
        assert_eq!(codes("ISOLatin1Encoding def", 255).as_deref(), Some("ydieresis"));
        assert_eq!(codes("ISOLatin1Encoding def", 128), None);
        assert_eq!(codes("StandardEncoding def", 65).as_deref(), Some("standard"));
    }

    #[test]
    fn a_flex_does_not_grow_every_operation_and_counts_as_three() {
        assert!(std::mem::size_of::<PsOp>() <= 56, "{}", std::mem::size_of::<PsOp>());
        let flex = PsOp::Flex(Box::new([0.0; 12]), 50.0);
        assert_eq!(op_cost(&[flex, PsOp::Line(1.0, 1.0)]), 4);
    }

    #[test]
    fn counter_hints_and_a_moving_font_matrix_are_reported() {
        // `0 12 callothersubr`, then `endchar`.
        let mut run = T1Run::new(&[], &[]);
        run.run(&[139, 151, 12, 16, 14], 0).unwrap();
        assert!(run.counters);
        let font = PsFont {
            top: TopDict { font_matrix: Some([1.0 / 2048.0, 0.0, 0.0, 1.0 / 2048.0, 0.1, 0.0]), ..TopDict::default() },
            glyphs: vec![PsGlyph { name: ".notdef".into(), ..PsGlyph::default() }],
            ..PsFont::default()
        };
        let read = to_font(&font, Vec::new()).unwrap();
        assert!(read.warnings.iter().any(|w| w.contains("moves every glyph by (0.1, 0)")), "{:?}", read.warnings);
        assert!(!read.warnings.iter().any(|w| w.contains("not a plain scale")));
    }

    #[test]
    fn the_top_of_the_underline_is_kept_for_post() {
        let glyphs = vec![PsGlyph { name: ".notdef".into(), ..PsGlyph::default() }];
        for (position, thickness, top) in [(-100.0, 50.0, -75.0), (-133.0, 20.0, -123.0)] {
            let dict = TopDict { underline_position: position, underline_thickness: thickness, ..TopDict::default() };
            let read = to_font(&PsFont { top: dict, glyphs: glyphs.clone(), ..PsFont::default() }, Vec::new()).unwrap();
            let kept = read.font.masters[0].user_data.get("public.openTypePostUnderlinePosition").and_then(Value::as_num);
            assert_eq!(kept.map(|n| n.as_f64()), Some(top));
        }
    }

    #[test]
    fn repeated_long_names_stay_unique_and_within_the_name_limit() {
        let long = "a".repeat(glyphcraft_model::MAX_NAME_LEN);
        // Two long names that differ only in their last byte share one numbering.
        let other = format!("{}b", "a".repeat(glyphcraft_model::MAX_NAME_LEN - 1));
        let mut glyphs = Vec::new();
        for name in [long.as_str(), other.as_str(), "a"] {
            glyphs.extend((0..3_000).map(|_| PsGlyph { name: name.to_string(), ..Default::default() }));
        }
        let ps = PsFont { glyphs, ..Default::default() };
        let font = to_font(&ps, Vec::new()).unwrap().font;
        assert_eq!(font.glyphs.len(), 9_000);
        let names: HashSet<&str> = font.glyphs.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names.len(), 9_000);
        assert!(names.iter().all(|n| n.len() <= glyphcraft_model::MAX_NAME_LEN));
        assert!(names.contains("a.2999"));
    }

    /// A Type 1 font in `detype1`'s text form with these entries in its font dictionary, its Private
    /// dictionary and its CharStrings (each a name and its program).
    fn text_font(top: &str, private: &str, glyphs: &[(&str, &str)]) -> String {
        let glyphs: String = glyphs.iter().map(|(name, program)| format!("/{name} ## RD {{ {program} }} ND\n")).collect();
        format!(
            "%!PS-AdobeFont-1.0: Text 001.000\n11 dict begin\n/FontName /Text def\n{top}\ncurrentdict end\n%currentfile eexec\n\
             dup\n/Private 9 dict dup begin\n/RD {{string currentfile exch readstring pop}} executeonly def\n{private}\n\
             2 index /CharStrings 9 dict dup begin\n{glyphs}end\nend\nreadonly put\n"
        )
    }

    fn read_text(font: &str) -> (PsFont, Vec<String>) {
        let mut warnings = Vec::new();
        let ps = read_type1(font.as_bytes(), &mut warnings).unwrap();
        (ps, warnings)
    }

    #[test]
    fn a_multiple_master_font_reads_at_its_weight_vector() {
        // Two masters: width 500 and 600, first point (10, 20) and (14, 28), at a quarter and three
        // quarters.
        let a = "0 500 100 2 14 callothersubr pop hsbw 10 20 4 8 4 15 callothersubr pop pop rmoveto 100 0 rlineto endchar";
        let top = "/ItalicAngle -9 def\n/isFixedPitch true def\n/WeightVector [0.25 0.75 ] def\n\
                   /Blend 3 dict dup begin /ItalicAngle [0 -12] def /isFixedPitch [false true] def end def";
        let private = "/BlueValues [-13 0 700 713] def\n/StdHW [55] def\n/BlueScale 0.04 def\n/ForceBold true def\n\
                       3 index /Blend get /Private get begin\n/BlueValues [[-10 -14] [0 0] [700 700] [710 714]] def\n\
                       /StdHW [[40 60]] def\n/BlueScale [0.03 0.05] def\n/ForceBold [false true] def\nend";
        let (ps, warnings) = read_text(&text_font(top, private, &[(".notdef", "0 500 hsbw endchar"), ("A", a)]));
        assert!(matches!(warnings.as_slice(), [w] if w.contains("default instance")), "{warnings:?}");
        let g = &ps.glyphs[1];
        assert_eq!((g.width, g.ops.clone()), (575.0, vec![PsOp::Move(13.0, 26.0), PsOp::Line(113.0, 26.0)]));
        // The Blend dictionaries repeat the keys with a value for each master: zones and stem widths
        // are blended from them, any other value stays as the font states it.
        assert_eq!((ps.top.italic_angle, ps.top.is_fixed_pitch), (-9.0, true));
        assert_eq!(ps.private.blue_values, [-13.0, 0.0, 700.0, 713.0]);
        assert_eq!((ps.private.std_hw, ps.private.blue_scale, ps.private.force_bold), (Some(55.0), Some(0.04), Some(true)));

        // A blend in a font without masters is reported, not drawn wrong.
        let (_, warnings) = read_text(&text_font("", private, &[("A", a)]));
        assert!(warnings.iter().any(|w| w.contains("blend")), "{warnings:?}");
    }

    #[test]
    fn the_point_of_a_multiple_master_glyph_is_cut_to_four_decimals() {
        // 0.49995, then twice 0.50005 to the right: 0.4999, 0.9999 and 1.4999, where the sum is 1.50005.
        let step = |first: i32, added: i32, operator: &str| format!("{first} {added} 2 14 callothersubr pop 0 {operator}");
        let glyph = format!("0 500 hsbw {} {} {} endchar", step(0, 1, "rmoveto"), step(1, -1, "rlineto"), step(1, -1, "rlineto"));
        let (ps, _) = read_text(&text_font("/WeightVector [0.50005 0.49995] def", "", &[("A", glyph.as_str())]));
        assert_eq!(ps.glyphs[0].ops, [PsOp::Move(0.0, 0.0), PsOp::Line(1.0, 0.0), PsOp::Line(1.0, 0.0)]);
    }

    #[test]
    fn a_hint_set_replaced_before_anything_is_drawn_is_kept() {
        let ops = |program: &str| {
            let glyph = format!("0 500 hsbw {program} endchar");
            read_text(&text_font("", "", &[("A", glyph.as_str())])).0.glyphs[0].ops.clone()
        };
        let stem = |x: f64| PsOp::VStem { x, dx: 20.0, kind: StemKind::Stem };
        let replace = "4 1 3 callothersubr pop";
        let (first, second, start) = ("10 20 vstem", "30 20 vstem", "5 6 rmoveto");
        let both = [stem(10.0), PsOp::NewHints, stem(30.0)];
        assert_eq!(ops(&format!("{first} {replace} {second} {start}")), [&both[..], &[PsOp::Move(5.0, 6.0)]].concat());
        let later = [&[PsOp::Move(5.0, 6.0), PsOp::NewHints][..], &both[..], &[PsOp::Line(6.0, 6.0)]].concat();
        assert_eq!(ops(&format!("{start} {replace} {first} {replace} {second} 1 hlineto")), later);
        // A replacement with no stems before it opens no set.
        assert_eq!(ops(&format!("{replace} {second} {start}")), [stem(30.0), PsOp::Move(5.0, 6.0)]);
    }

    #[test]
    fn other_subroutines_compute_and_hand_back_their_arguments_in_order() {
        let moved = |program: &str| {
            let glyph = format!("0 500 hsbw {program} rmoveto endchar");
            let (ps, warnings) = read_text(&text_font("/WeightVector [0.5 0.5] def", "", &[("A", glyph.as_str())]));
            assert!(matches!(warnings.as_slice(), [w] if w.contains("default instance")), "{program}: {warnings:?}");
            ps.glyphs[0].ops.clone()
        };
        let to = |x: f64, y: f64| vec![PsOp::Move(x, y)];
        // An unknown one.
        assert_eq!(moved("10 20 2 99 callothersubr pop pop"), to(10.0, 20.0));
        // Sum, difference; product, quotient.
        assert_eq!(moved("7 3 2 20 callothersubr pop 7 3 2 21 callothersubr pop"), to(10.0, 4.0));
        assert_eq!(moved("7 3 2 22 callothersubr pop 7 2 2 23 callothersubr pop"), to(21.0, 3.5));
        // Store 5 at 3 and read it back; the weights from 4 on.
        assert_eq!(moved("5 3 2 24 callothersubr 3 1 25 callothersubr pop 4 1 19 callothersubr 5 1 25 callothersubr pop"), to(5.0, 0.5));
        // 1 when 3 <= 4, else 2.
        assert_eq!(moved("1 2 3 4 4 27 callothersubr pop 1 2 4 3 4 27 callothersubr pop"), to(1.0, 2.0));
    }

    /// [`text_font`] with `intro` before its CharStrings.
    fn two_glyphs(intro: &str) -> String {
        let a = "0 600 hsbw 10 20 rmoveto 100 0 rlineto endchar";
        text_font("", intro, &[(".notdef", "0 500 hsbw endchar"), ("A", a)])
    }

    #[test]
    fn the_charstring_procedures_may_have_any_name() {
        let text = two_glyphs("/Subrs 1 array\ndup 0 ## RD { return } NP\nND")
            .replace("RD {", "get-cs {")
            .replace("} NP", "} put-sub")
            .replace("} ND", "} put-cs");
        let (ps, warnings) = read_text(&text);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(ps, read_text(&two_glyphs("")).0);
        assert_eq!(ps.glyphs.len(), 2);
    }

    #[test]
    fn a_reference_to_charstrings_before_the_dictionary_is_passed_over() {
        let (ps, warnings) = read_text(&two_glyphs("/Base findfont dup /CharStrings get pop"));
        assert_eq!((ps.glyphs.len(), warnings), (2, Vec::new()));
    }

    #[test]
    fn a_charstrings_dictionary_that_breaks_off_is_reported() {
        let text = two_glyphs("");
        let (ps, warnings) = read_text(text.split("100 0 rlineto").next().unwrap());
        assert_eq!(ps.glyphs.len(), 1);
        assert!(warnings.iter().any(|w| w.contains("breaks off after 1 glyph;")), "{warnings:?}");
    }

    #[test]
    fn the_word_eexec_in_a_comment_does_not_end_the_clear_text() {
        let text = two_glyphs("");
        let commented = text.replace("/FontName", "% The private part follows eexec below.\n/FontName");
        assert_eq!(read_text(&commented).0, read_text(&text).0);
    }

    #[test]
    fn a_pfb_file_of_text_segments_reads() {
        let text = two_glyphs("");
        let (clear, rest) = text.split_at(text.find("dup\n/Private").unwrap());
        let segment = |data: &str| [&[0x80, 1][..], &(data.len() as u32).to_le_bytes()[..], data.as_bytes()].concat();
        let pfb = [segment(clear), segment(rest), vec![0x80, 3]].concat();
        let ps = read_type1(&pfb, &mut Vec::new()).unwrap();
        assert_eq!(ps, read_text(&text).0);
    }

    #[test]
    fn the_font_dictionary_s_values_become_parameters() {
        let private = "/FamilyBlues [-15 0 700 715] def\n/StemSnapH [40 50] def\n/StdHW [50] def\n/StdVW [80] def\n/ForceBold true def";
        let top = "/version (1.9996) def\n/FamilyName () def\n/FullName (Text Bold) def\n/isFixedPitch true def\n/UnderlinePosition -120 def\n\
                   /UnderlineThickness 60 def\n/FSType 260 def";
        let d = decompile_type1(text_font(top, private, &[("A", "0 500 hsbw endchar")]).as_bytes()).unwrap();
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        let (font, params) = (&d.font, &d.font.info.params);
        assert_eq!((font.version_major, font.version_minor), (2, 0));
        assert_eq!(font.family_name, "Text Bold", "the family name is blank");
        assert_eq!(*font.masters[0].stem_values.in_order(&font.stems), [50.0, 40.0, 80.0]);
        let int = |v: i64| Value::Number(Number::int(v));
        for (key, v) in [("postscriptIsFixedPitch", 1), ("underlinePosition", -120), ("underlineThickness", 60), ("postscriptForceBold", 1)] {
            assert_eq!(params.get(key), Some(&int(v)), "{key}");
        }
        let items = |key: &str| params.get(key).and_then(Value::as_array).map(|a| a.items.clone()).unwrap_or_default();
        assert_eq!(items("fsType"), [int(2), int(8)]);
        assert_eq!(items("Family Alignment Zones").len(), 2);

        // The defaults of the export are not stated.
        let plain = decompile_type1(text_font("/FSType 8 def", "", &[("A", "0 500 hsbw endchar")]).as_bytes()).unwrap();
        assert!(plain.font.info.params.is_empty(), "{:?}", plain.font.info.params);
    }

    #[test]
    fn the_style_name_is_the_rest_of_the_full_name_else_the_weight() {
        for (family, full, weight, style) in [
            ("Foo Sans", "Foo Sans Bold Italic", "Heavy", "Bold Italic"),
            ("Foo Sans", "Foo  Sans-Bold", "Heavy", "Bold"),
            ("Foo", "Foobar Bold", "Heavy", "Heavy"),
            ("Foo Sans", "FooSans Bold", "Heavy", "Heavy"),
            ("Foo", "Foo", "Heavy", "Heavy"),
            ("Foo", "Foo -", "Heavy", "Heavy"),
            ("Foo", "", "Heavy", "Heavy"),
            ("", "Foo Bold", "Heavy", "Heavy"),
            ("Foo", "Foo", " ", "Regular"),
        ] {
            let top = format!("/FamilyName ({family}) def\n/FullName ({full}) def\n/Weight ({weight}) def");
            let font = decompile_type1(text_font(&top, "", &[("A", "0 500 hsbw endchar")]).as_bytes()).unwrap().font;
            assert_eq!(font.masters[0].name, style, "{family} / {full} / {weight}");
        }

        // The PostScript name is stated only when the family and that style do not give it.
        let ps = |name: &str| PsFont {
            font_name: name.into(),
            top: TopDict {
                family_name: Some("Foo".into()),
                full_name: Some("Foo Bold Italic".into()),
                weight: Some("Bold".into()),
                ..Default::default()
            },
            glyphs: vec![PsGlyph { name: ".notdef".into(), ..PsGlyph::default() }],
            ..PsFont::default()
        };
        let stated = |name: &str| to_font(&ps(name), Vec::new()).unwrap().font.info.properties.value("postscriptFontName").map(str::to_string);
        assert_eq!(stated("Foo-BoldItalic"), None);
        assert_eq!(stated("Foo-Bold"), Some("Foo-Bold".into()));
    }

    #[test]
    fn dictionary_values_out_of_range_do_not_refuse_the_font() {
        let top = "/FontBBox {0 -9000000 0 9000000} def\n/ItalicAngle 9000000 def";
        let private = "/BlueValues [-9000000 0 700 710] def\n/OtherBlues [-9000000 -8000000] def\n/StdHW [9000000] def";
        let font = decompile_type1(text_font(top, private, &[("A", "0 500 hsbw endchar")]).as_bytes()).unwrap().font;
        assert_eq!(font.masters[0].zones, [AlignmentZone { pos: 700.0, size: 10.0 }]);
        assert!(font.stems.is_empty());
    }

    #[test]
    fn a_seac_code_without_a_standard_character_is_reported() {
        let d = decompile_type1(text_font("", "", &[(".notdef", "0 500 hsbw endchar"), ("A", "0 500 hsbw 0 0 0 65 0 seac")]).as_bytes()).unwrap();
        assert!(d.font.glyph("A").unwrap().layers[0].shapes.is_empty());
        assert!(d.warnings.iter().any(|w| w.contains("accented")), "{:?}", d.warnings);
    }
}
