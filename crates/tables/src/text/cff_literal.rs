//! The CFF literal view (`-t CFF=literal`, `-t CFF2=literal`): the structures of a `CFF ` or
//! `CFF2` table as AFDKO `tx -dcf` writes them, at its levels 0 (byte ranges), 1 (every byte,
//! INDEX headers included) and 5 (values, the default), with its table selection (`-T`), its
//! flowed-data switch (`-b`) and its flattened listing of selected glyphs (`-g`). Ported from
//! AFDKO `c/shared/tx_shared.cpp`, the `dcf` mode (Apache-2.0, Copyright 2014 Adobe Systems
//! Incorporated).
//!
//! Byte ranges are absolute: the table's offset in the font file plus the offset in the table.
//! Charstrings are written as stored (subroutine calls not followed); the length of each hint
//! mask comes from a first pass that follows the calls and counts the stems, as `tx` does, and a
//! subroutine's mask length is the stem count after the last call to it. Like `tx`, the saved
//! counts keep their low eight bits, and a stem hint given through `blend` counts the operands
//! left once the deltas are taken off, with the region count of the item variation data the
//! glyph's `vsindex` selects.
//!
//! With selected glyphs only their charstrings are written, subroutine calls followed and
//! `return` left out, under `### CharStrings (flattened)`, plus the structures `parts` names. A
//! selector is a glyph index or range (`5`, `5-9`), a glyph name (name-keyed fonts), or a CID or
//! CID range (`/5`, `/5-/9`; CID-keyed fonts), as `tx -g` reads them; selectors that match
//! nothing are skipped, and a glyph selected twice is written twice.
//!
//! Where `tx` reads past the table (a VarStore or FDSelect cut short), the view fails with a
//! message instead; so it does where `tx` stops with a fatal error part way (a stack underflow
//! or a call to a missing subroutine while it follows calls). Before the first structure that sets its separator, `tx` prints a null
//! pointer as `(null)`: the CFF2 Top DICT shows it when no stem-counting pass ran before it,
//! and so does this view.

use super::Out;
use crate::{Result, TablesError};
use std::collections::{BTreeMap, HashMap};

/// How much the literal view writes (`tx -dcf -0`, `-1`, `-5`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CffLevel {
    /// The byte range of each structure.
    Offsets,
    /// Every byte, with the INDEX counts and offset arrays.
    Bytes,
    /// The values, String INDEX entries numbered by SID and subroutines by their biased number.
    #[default]
    Values,
}

/// Most operands a charstring stack holds while it is listed (the CFF2 stack depth, which
/// `tx` also uses for CFF).
const MAX_STACK: usize = 513;
/// Most items an INDEX may hold: more than a font's glyph count can reach.
const MAX_INDEX_COUNT: usize = 65_536;
/// Most glyphs the selectors of the flattened listing may name, repeats included.
const MAX_SELECTED: usize = 1 << 20;
/// Deepest subroutine nesting followed while stems are counted (`tx`'s limit).
const MAX_SUBR_DEPTH: usize = 10;
/// Most operators the stem-counting pass runs per glyph.
const MAX_OPS_PER_GLYPH: usize = 100_000;
/// Most operators and operands the walks that follow subroutine calls read, over all of them.
const MAX_STEPS: usize = 1 << 28;
/// Most local subroutines the font dicts hold together. Font dicts may share one Subrs INDEX, so
/// the size of the table does not bound them.
const MAX_LOCAL_SUBRS: usize = 1 << 21;
/// Most bytes the Private DICTs of the font dicts take together; font dicts may share these too.
const MAX_PRIVATE_BYTES: usize = 1 << 24;

/// The structures `--cff-parts` selects, by their `tx -dcf -T` letters.
const PARTS: &str = "hntsgeCfFcpl";

fn cut() -> TablesError {
    TablesError::invalid("the 'CFF ' table is cut short")
}

fn byte(d: &[u8], at: usize) -> Result<u8> {
    d.get(at).copied().ok_or_else(cut)
}

fn readn(d: &[u8], at: usize, n: usize) -> Result<usize> {
    let mut v = 0usize;
    for k in 0..n {
        v = (v << 8) | usize::from(byte(d, at.saturating_add(k))?);
    }
    Ok(v)
}

/// A CFF INDEX: where it starts and ends, the size of its count (2, or 4 in CFF2), its offset
/// size and its items as ranges.
struct Index {
    begin: usize,
    end: usize,
    count_size: usize,
    off_size: usize,
    items: Vec<(usize, usize)>,
}

impl Index {
    fn read(d: &[u8], begin: usize, cff2: bool) -> Result<Self> {
        let count_size = if cff2 { 4 } else { 2 };
        let count = readn(d, begin, count_size)?;
        if count == 0 {
            return Ok(Self { begin, end: begin + count_size, count_size, off_size: 0, items: Vec::new() });
        }
        if count > MAX_INDEX_COUNT {
            return Err(TablesError::TooLarge { what: "the items of a CFF INDEX", limit: MAX_INDEX_COUNT });
        }
        let off_size = usize::from(byte(d, begin + count_size)?);
        if !(1..=4).contains(&off_size) {
            return Err(TablesError::invalid("a CFF INDEX has an invalid offset size"));
        }
        let offsets = begin + count_size + 1;
        let data_ref = offsets + (count + 1) * off_size - 1;
        let mut items = Vec::with_capacity(count);
        let mut prev = readn(d, offsets, off_size)?;
        for k in 1..=count {
            let next = readn(d, offsets + k * off_size, off_size)?;
            let (a, b) = (data_ref.saturating_add(prev), data_ref.saturating_add(next));
            if b < a || b > d.len() {
                return Err(TablesError::invalid("a CFF INDEX has offsets out of order or past the table"));
            }
            items.push((a, b));
            prev = next;
        }
        let end = data_ref.saturating_add(prev);
        Ok(Self { begin, end, count_size, off_size, items })
    }
}

/// The operators of a DICT with their numeric operands; of a repeated operator the first.
fn dict_ops(d: &[u8]) -> Vec<(u16, Vec<f64>)> {
    let mut out = Vec::new();
    let mut seen = super::txdump::SeenOps::new();
    let mut stack = Vec::new();
    let mut i = 0usize;
    let b = |k: usize| d.get(k).copied().unwrap_or(0);
    while let Some(&b0) = d.get(i) {
        i += 1;
        match b0 {
            0..=27 | 31 => {
                let op = if b0 == 12 {
                    i += 1;
                    1200 + u16::from(b(i - 1))
                } else {
                    u16::from(b0)
                };
                let operands = std::mem::take(&mut stack);
                if seen.first(op) {
                    out.push((op, operands));
                }
            }
            28 => {
                stack.push(f64::from(i16::from_be_bytes([b(i), b(i + 1)])));
                i += 2;
            }
            29 => {
                stack.push(f64::from(i32::from_be_bytes([b(i), b(i + 1), b(i + 2), b(i + 3)])));
                i += 4;
            }
            30 => {
                // Reals are not needed for the structure; skip the nibbles.
                while let Some(&n) = d.get(i) {
                    i += 1;
                    if n & 0x0F == 0x0F || n >> 4 == 0x0F {
                        break;
                    }
                }
                stack.push(0.0);
            }
            32..=246 => stack.push(f64::from(i16::from(b0) - 139)),
            247..=250 => {
                stack.push(f64::from((i16::from(b0) - 247) * 256 + i16::from(b(i)) + 108));
                i += 1;
            }
            251..=254 => {
                stack.push(f64::from(-(i16::from(b0) - 251) * 256 - i16::from(b(i)) - 108));
                i += 1;
            }
            _ => {}
        }
        if stack.len() > MAX_STACK {
            break;
        }
    }
    out
}

fn op_arg(ops: &[(u16, Vec<f64>)], op: u16, k: usize) -> Option<f64> {
    ops.iter().find(|(o, _)| *o == op).and_then(|(_, a)| a.get(k).copied())
}

/// The Top DICT of a CFF table, from its first entry.
fn top_dict(d: &[u8]) -> Option<Vec<(u16, Vec<f64>)>> {
    let names = Index::read(d, usize::from(*d.get(2)?), false).ok()?;
    let tops = Index::read(d, names.end, false).ok()?;
    let (a, b) = *tops.items.first()?;
    Some(dict_ops(d.get(a..b)?))
}

/// Whether a `CFF ` table is CID-keyed (its Top DICT has ROS).
pub(crate) fn is_cid(d: &[u8]) -> bool {
    top_dict(d).is_some_and(|ops| ops.iter().any(|(o, _)| *o == 1230))
}

/// A run of subroutines: their ranges, bias, and the stem count after the last call to each
/// (its low eight bits, as `tx` keeps it).
#[derive(Default)]
struct Subrs {
    items: Vec<(usize, usize)>,
    bias: i64,
    stems: Vec<u8>,
}

impl Subrs {
    fn new(index: Option<&Index>) -> Self {
        let items = index.map(|i| i.items.clone()).unwrap_or_default();
        let bias = match items.len() {
            n if n < 1240 => 107,
            n if n < 33900 => 1131,
            _ => 32768,
        };
        let stems = vec![0; items.len()];
        Self { items, bias, stems }
    }
}

/// One font dict: its Private DICT range, local subroutines and default `vsindex`.
struct Fd {
    private: Option<(usize, usize)>,
    local: Option<Index>,
    subrs: Subrs,
    vsindex: usize,
}

/// What the font dicts read so far take: bytes of Private DICTs and local subroutines.
#[derive(Default)]
struct FdTotals {
    private_bytes: usize,
    local_subrs: usize,
}

fn fd_of(d: &[u8], ops: &[(u16, Vec<f64>)], cff2: bool, totals: &mut FdTotals) -> Result<Fd> {
    let size = op_arg(ops, 18, 0).unwrap_or(0.0).max(0.0) as usize;
    let Some(offset) = op_arg(ops, 18, 1).map(|o| o.max(0.0) as usize) else {
        return Ok(Fd { private: None, local: None, subrs: Subrs::default(), vsindex: 0 });
    };
    let end = offset.saturating_add(size);
    let private = d.get(offset..end).ok_or_else(cut)?;
    totals.private_bytes = totals.private_bytes.saturating_add(private.len());
    if totals.private_bytes > MAX_PRIVATE_BYTES {
        return Err(TablesError::TooLarge { what: "the Private DICTs of a CFF table", limit: MAX_PRIVATE_BYTES });
    }
    let private = dict_ops(private);
    let local = match op_arg(&private, 19, 0) {
        Some(s) => Some(Index::read(d, offset.saturating_add(s.max(0.0) as usize), cff2)?),
        None => None,
    };
    totals.local_subrs = totals.local_subrs.saturating_add(local.as_ref().map_or(0, |i| i.items.len()));
    if totals.local_subrs > MAX_LOCAL_SUBRS {
        return Err(TablesError::TooLarge { what: "the local subroutines of a CFF table's font dicts", limit: MAX_LOCAL_SUBRS });
    }
    let subrs = Subrs::new(local.as_ref());
    let vsindex = op_arg(&private, 22, 0).map_or(0, |v| v.max(0.0) as usize);
    Ok(Fd { private: Some((offset, end)), local, subrs, vsindex })
}

/// Writes one item of an INDEX: its index as printed and its byte range.
type IndexItem<'a> = dyn FnMut(&mut Flow<'_>, usize, (usize, usize)) -> Result<()> + 'a;

/// The flowed text of `tx`: separators that depend on whether flowed data is broken into lines.
/// While `quiet` (the stem-counting pass) the arguments, operators and mask bytes of
/// charstrings are not written and leave the separator as it is.
struct Flow<'a> {
    out: &'a mut Out,
    sep: &'static str,
    wrap: bool,
    quiet: bool,
}

impl Flow<'_> {
    fn raw(&mut self, s: &str) -> Result<()> {
        self.out.push(s)
    }
    /// Text added to the flowed data (`tx`'s `flowAdd`).
    fn add(&mut self, s: &str) -> Result<()> {
        if self.quiet { Ok(()) } else { self.out.push(s) }
    }
    fn title(&mut self, t: &str) -> Result<()> {
        self.sep = "";
        self.out.line(&format!("--- {t}"))
    }
    fn brk(&mut self, s: &str) -> Result<()> {
        self.out.push(self.sep)?;
        self.out.push(s)?;
        self.sep = if self.wrap { "\n" } else { " " };
        Ok(())
    }
    fn arg(&mut self, s: &str) -> Result<()> {
        if self.quiet {
            return Ok(());
        }
        self.out.push(self.sep)?;
        self.out.push(s)?;
        self.sep = " ";
        Ok(())
    }
    fn op(&mut self, s: &str) -> Result<()> {
        if self.quiet {
            return Ok(());
        }
        self.out.push(self.sep)?;
        self.out.push(s)?;
        self.sep = if self.wrap { "\n  " } else { " " };
        Ok(())
    }
    fn elem_beg(&mut self, index: i64, complex: bool) -> Result<()> {
        self.out.push(self.sep)?;
        self.out.push(&format!("[{index}]={{{}", if complex && self.wrap { "\n" } else { "" }))
    }
    fn elem_end(&mut self) -> Result<()> {
        self.out.push("}")?;
        self.sep = if self.wrap { "\n" } else { " " };
        Ok(())
    }
    fn end(&mut self) -> Result<()> {
        self.out.push("\n")
    }
}

/// A number as C's `%g` writes it.
pub(super) fn g(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e6 {
        return format!("{}", v as i64);
    }
    let e = format!("{v:.5e}");
    let (mantissa, exp) = e.split_once('e').unwrap_or((e.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: String| -> String { if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s } };
    if (-4..6).contains(&exp) {
        trim(format!("{v:.*}", (5 - exp) as usize))
    } else {
        format!("{}e{}{:02}", trim(mantissa.to_string()), if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

const DICT_OPS: [&str; 32] = [
    "version",
    "Notice",
    "FullName",
    "FamilyName",
    "Weight",
    "FontBBox",
    "BlueValues",
    "OtherBlues",
    "FamilyBlues",
    "FamilyOtherBlues",
    "StdHW",
    "StdVW",
    "escape",
    "UniqueID",
    "XUID",
    "charset",
    "Encoding",
    "CharStrings",
    "Private",
    "Subrs",
    "defaultWidthX",
    "nominalWidthX",
    "vsindex",
    "blend",
    "VarStore",
    "maxstack",
    "reserved26",
    "reserved27",
    "shortint",
    "longint",
    "real",
    "blendLE",
];

const DICT_ESC_OPS: [&str; 40] = [
    "Copyright",
    "isFixedPitch",
    "ItalicAngle",
    "UnderlinePosition",
    "UnderlineThickness",
    "PaintType",
    "CharstringType",
    "FontMatrix",
    "StrokeWidth",
    "BlueScale",
    "BlueShift",
    "BlueFuzz",
    "StemSnapH",
    "StemSnapV",
    "ForceBold",
    "reservedESC15",
    "lenIV",
    "LanguageGroup",
    "ExpansionFactor",
    "initialRandomSeed",
    "SyntheticBase",
    "PostScript",
    "BaseFontName",
    "BaseFontBlend",
    "numMasters",
    "reservedESC25",
    "reservedESC26",
    "reservedESC27",
    "reservedESC28",
    "reservedESC29",
    "ROS",
    "CIDFontVersion",
    "CIDFontRevision",
    "CIDFontType",
    "CIDCount",
    "UIDBase",
    "FDArray",
    "FDIndex",
    "FontName",
    "Chameleon",
];

const CS_OPS: [&str; 32] = [
    "reserved0",
    "hstem",
    "reserved2",
    "vstem",
    "vmoveto",
    "rlineto",
    "hlineto",
    "vlineto",
    "rrcurveto",
    "reserved9",
    "callsubr",
    "return",
    "escape",
    "reserved13",
    "endchar",
    "vsindex",
    "blend",
    "reserved17",
    "hstemhm",
    "hintmask",
    "cntrmask",
    "rmoveto",
    "hmoveto",
    "vstemhm",
    "rcurveline",
    "rlinecurve",
    "vvcurveto",
    "hhcurveto",
    "shortint",
    "callgsubr",
    "vhcurveto",
    "hvcurveto",
];

const CS_ESC_OPS: [&str; 39] = [
    "dotsection",
    "reservedESC1",
    "reservedESC2",
    "and",
    "or",
    "not",
    "reservedESC6",
    "reservedESC7",
    "reservedESC8",
    "abs",
    "add",
    "sub",
    "div",
    "reservedESC13",
    "neg",
    "eq",
    "reservedESC16",
    "reservedESC17",
    "drop",
    "reservedESC19",
    "put",
    "get",
    "ifelse",
    "random",
    "mul",
    "reservedESC25",
    "sqrt",
    "dup",
    "exch",
    "index",
    "roll",
    "reservedESC31",
    "reservedESC32",
    "reservedESC33",
    "hflex",
    "flex",
    "hflex1",
    "flex1",
    "cntron",
];

/// A DICT's operators and operands, as `tx` lists them.
fn dump_dict(f: &mut Flow, d: &[u8]) -> Result<()> {
    f.sep = if f.wrap { "  " } else { "" };
    let mut i = 0usize;
    let b = |k: usize| d.get(k).copied().unwrap_or(0);
    while let Some(&b0) = d.get(i) {
        i += 1;
        match b0 {
            12 => {
                let esc = b(i);
                i += 1;
                match DICT_ESC_OPS.get(usize::from(esc)) {
                    Some(name) => f.op(name)?,
                    None => f.op(&format!("reservedESC{esc}"))?,
                }
            }
            28 => {
                f.arg(&i16::from_be_bytes([b(i), b(i + 1)]).to_string())?;
                i += 2;
            }
            29 => {
                f.arg(&i32::from_be_bytes([b(i), b(i + 1), b(i + 2), b(i + 3)]).to_string())?;
                i += 4;
            }
            30 => {
                let mut s = String::new();
                let mut count = 0usize;
                let mut cur = 0u8;
                loop {
                    let nibble = if count & 1 == 1 {
                        cur & 0x0F
                    } else {
                        let Some(&n) = d.get(i) else { break };
                        i += 1;
                        cur = n;
                        n >> 4
                    };
                    count += 1;
                    if nibble == 0x0F {
                        break;
                    }
                    s.push(char::from(*b"0123456789.EE?-?".get(usize::from(nibble)).unwrap_or(&b'?')));
                    if nibble == 0x0C {
                        s.push('-');
                    }
                }
                f.arg(&s)?;
            }
            0..=27 | 31 => f.op(DICT_OPS.get(usize::from(b0)).copied().unwrap_or("reserved"))?,
            247..=250 => {
                f.arg(&(108 + 256 * (i32::from(b0) - 247) + i32::from(b(i))).to_string())?;
                i += 1;
            }
            251..=254 => {
                f.arg(&(-108 - 256 * (i32::from(b0) - 251) - i32::from(b(i))).to_string())?;
                i += 1;
            }
            255 => f.op("reserved255")?,
            _ => f.arg(&(i32::from(b0) - 139).to_string())?,
        }
    }
    if f.wrap {
        f.raw("\n")?;
    }
    Ok(())
}

/// The charstring operand bytes at `i`: the value and the bytes it takes, or `None` for an
/// operator byte.
fn cs_number(d: &[u8], i: usize, b0: u8) -> Option<(f64, usize)> {
    let b = |k: usize| d.get(k).copied().unwrap_or(0);
    match b0 {
        28 => Some((f64::from(i16::from_be_bytes([b(i), b(i + 1)])), 2)),
        32..=246 => Some((f64::from(i16::from(b0) - 139), 0)),
        247..=250 => Some((f64::from(108 + 256 * (i32::from(b0) - 247) + i32::from(b(i))), 1)),
        251..=254 => Some((f64::from(-108 - 256 * (i32::from(b0) - 251) - i32::from(b(i))), 1)),
        255 => Some((f64::from(i32::from_be_bytes([b(i), b(i + 1), b(i + 2), b(i + 3)])) / 65536.0, 4)),
        _ => None,
    }
}

/// One walk over a charstring, as `tx`'s `dumpCstr`: it writes the charstring (unless the flow
/// is quiet) and, when `flatten`, follows subroutine calls and counts the stem coordinates for
/// the hint masks; otherwise the masks are `stems` coordinates long.
struct Walk<'a> {
    d: &'a [u8],
    flatten: bool,
    stems: i64,
    end_hints: bool,
    stack: Vec<f64>,
    ops: usize,
    /// The operators and operands read, for [`MAX_STEPS`].
    steps: usize,
    /// The region count of the current `vsindex`, for stems given through `blend`.
    regions: usize,
    /// The region count of each item variation data of the VarStore.
    region_counts: &'a [usize],
}

impl<'a> Walk<'a> {
    fn new(d: &'a [u8], region_counts: &'a [usize], flatten: bool, stems: i64, vsindex: usize) -> Self {
        let regions = region_counts.get(vsindex).copied().unwrap_or(0);
        Walk { d, flatten, stems, end_hints: false, stack: Vec::new(), ops: 0, steps: 0, regions, region_counts }
    }

    fn flush(&mut self, f: &mut Flow) -> Result<()> {
        if f.quiet {
            self.stack.clear();
            return Ok(());
        }
        for v in self.stack.drain(..) {
            f.arg(&g(v))?;
        }
        Ok(())
    }

    fn command(&mut self, f: &mut Flow, name: &str) -> Result<()> {
        self.flush(f)?;
        f.op(name)
    }

    /// Adds this walk to the steps of all walks, or stops the view at their limit.
    fn charge(&self, total: &mut usize) -> Result<()> {
        *total = total.saturating_add(self.steps);
        if *total > MAX_STEPS {
            return Err(TablesError::TooLarge {
                what: "the charstring operators and operands of a CFF table, subroutine calls followed",
                limit: MAX_STEPS,
            });
        }
        Ok(())
    }

    fn underflow() -> TablesError {
        TablesError::invalid("a charstring operator has too few operands")
    }

    fn run(&mut self, f: &mut Flow, range: (usize, usize), global: &mut Subrs, local: &mut Subrs, in_subr: bool, depth: usize) -> Result<()> {
        let cs = self.d.get(range.0..range.1).ok_or_else(cut)?;
        if !in_subr {
            f.sep = if f.wrap { "  " } else { "" };
        }
        let mut i = 0usize;
        while let Some(&b0) = cs.get(i) {
            i += 1;
            self.steps += 1;
            if let Some((v, n)) = cs_number(cs, i, b0) {
                i += n;
                if self.stack.len() >= MAX_STACK {
                    return Err(TablesError::invalid("a charstring overflows its stack"));
                }
                self.stack.push(v);
                continue;
            }
            self.ops += 1;
            if self.ops > MAX_OPS_PER_GLYPH {
                return Err(TablesError::invalid("a charstring runs too many operators"));
            }
            let name = CS_OPS.get(usize::from(b0)).copied().unwrap_or("reserved");
            match b0 {
                1 | 3 | 18 | 23 => {
                    if self.flatten {
                        self.stems = self.stems.saturating_add(self.stack.len() as i64);
                    }
                    self.command(f, name)?;
                }
                4 | 21 | 22 => {
                    self.end_hints = true;
                    self.command(f, name)?;
                }
                // Without the calls followed, the operands may be in the caller of this subroutine.
                16 if self.flatten => {
                    let n = *self.stack.last().ok_or_else(Self::underflow)?;
                    if !self.end_hints {
                        // The operands left once the count and the deltas are taken off.
                        let deltas = (n as i64).saturating_mul(self.regions as i64);
                        self.stems = self.stems.saturating_add((self.stack.len() as i64 - 1).saturating_sub(deltas));
                    }
                    self.command(f, name)?;
                }
                15 if self.flatten => {
                    self.regions = 0;
                    if !self.region_counts.is_empty() {
                        let v = *self.stack.last().ok_or_else(Self::underflow)?;
                        // An index past the VarStore leaves no regions (`tx` warns).
                        if v >= 0.0 {
                            self.regions = self.region_counts.get(v as usize).copied().unwrap_or(0);
                        }
                    }
                    self.command(f, name)?;
                }
                10 | 29 if self.flatten => {
                    if depth >= MAX_SUBR_DEPTH {
                        return Err(TablesError::invalid("charstring subroutines nest too deep"));
                    }
                    let subrs: &mut Subrs = if b0 == 10 { &mut *local } else { &mut *global };
                    let arg = (self.stack.pop().ok_or_else(Self::underflow)? as i64).saturating_add(subrs.bias);
                    let Some(callee) = usize::try_from(arg).ok().and_then(|a| subrs.items.get(a).copied()) else {
                        return Err(TablesError::invalid("a charstring calls a subroutine that does not exist"));
                    };
                    self.run(f, callee, global, local, true, depth + 1)?;
                    if f.quiet {
                        let subrs: &mut Subrs = if b0 == 10 { &mut *local } else { &mut *global };
                        if let Some(slot) = usize::try_from(arg).ok().and_then(|a| subrs.stems.get_mut(a)) {
                            *slot = self.stems as u8;
                        }
                    }
                }
                11 if self.flatten => {}
                19 | 20 => {
                    if self.flatten && !self.end_hints {
                        self.stems = self.stems.saturating_add(self.stack.len() as i64);
                    }
                    self.end_hints = true;
                    self.flush(f)?;
                    f.op(&format!("{name}["))?;
                    // Coordinates to stems, stems to bytes; a negative count takes no bytes.
                    let len = usize::try_from(((self.stems / 2) + 7) / 8).unwrap_or(0);
                    let shown = if f.quiet { 0 } else { len };
                    for k in 0..shown {
                        let Some(m) = cs.get(i + k) else { break };
                        f.add(&format!("{m:02X}"))?;
                    }
                    i = i.saturating_add(len);
                    f.add("]")?;
                }
                12 => {
                    let esc = cs.get(i).copied().unwrap_or(0);
                    i += 1;
                    match CS_ESC_OPS.get(usize::from(esc)) {
                        Some(name) => self.command(f, name)?,
                        None => self.command(f, &format!("reservedESC{esc}"))?,
                    }
                }
                _ => self.command(f, name)?,
            }
        }
        if !in_subr && f.wrap && !f.quiet {
            self.flush(f)?;
            f.raw("\n")?;
        }
        Ok(())
    }
}
/// The glyphs of the flattened listing (`tx -dcf -g`): the selectors, and the glyph names
/// (in glyph order) that named glyphs are found by.
pub struct Selection<'a> {
    pub selectors: &'a [String],
    pub names: &'a [String],
}

/// The glyphs the selectors pick, in their order: glyph indices or ranges (`5`, `5-9`), the
/// names of a name-keyed font, and the CIDs or CID ranges (`/5`, `/5-/9`) of a CID-keyed font.
/// `cids` holds the CID of each glyph of a CID-keyed font.
fn select(selection: &Selection<'_>, cids: Option<&[usize]>, glyphs: usize) -> Result<Vec<usize>> {
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    // `tx` finds no glyph of a CID-keyed font by name.
    let names = if cids.is_some() { &[][..] } else { selection.names };
    for (gid, n) in names.iter().enumerate().take(glyphs) {
        by_name.entry(n.as_str()).or_insert(gid);
    }
    let mut by_cid: BTreeMap<usize, usize> = BTreeMap::new();
    for (gid, cid) in cids.unwrap_or_default().iter().enumerate() {
        by_cid.entry(*cid).or_insert(gid);
    }
    let mut out = Vec::new();
    let mut push = |gid: usize| -> Result<()> {
        if out.len() >= MAX_SELECTED {
            return Err(TablesError::TooLarge { what: "the glyphs selected for the CFF literal view", limit: MAX_SELECTED });
        }
        out.push(gid);
        Ok(())
    };
    for s in selection.selectors {
        if let Some(rest) = s.strip_prefix('/') {
            let Some((lo, after)) = leading_u16(rest) else { continue };
            let hi = after.strip_prefix("-/").and_then(leading_u16).map_or(lo, |(h, _)| h);
            if lo <= hi && cids.is_some() {
                for &gid in by_cid.range(usize::from(lo)..=usize::from(hi)).map(|(_, g)| g) {
                    push(gid)?;
                }
            }
        } else if s.starts_with(|c: char| c.is_ascii_digit()) {
            let Some((lo, after)) = leading_u16(s) else { continue };
            let hi = after.strip_prefix('-').and_then(leading_u16).map_or(lo, |(h, _)| h);
            for gid in usize::from(lo)..=usize::from(hi).min(glyphs.saturating_sub(1)) {
                if gid < glyphs {
                    push(gid)?;
                }
            }
        } else if let Some(&gid) = by_name.get(s.as_str()) {
            push(gid)?;
        }
    }
    Ok(out)
}

/// The number at the start of `s` as C's `%hu` reads it (wrapped to 16 bits), and the rest.
fn leading_u16(s: &str) -> Option<(u16, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let digits = s.get(..end).filter(|d| !d.is_empty())?;
    let value = digits.parse::<u64>().map_or(u16::MAX, |v| (v & 0xFFFF) as u16);
    Some((value, s.get(end..).unwrap_or_default()))
}

/// The region count of each item variation data of the VarStore at `at` (`tx`'s
/// `dcf_getvsIndices`), as far as the table holds them.
pub(super) fn region_counts(d: &[u8], at: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let Ok(count) = readn(d, at + 8, 2) else { return out };
    for k in 0..count {
        let Ok(off) = readn(d, at + 10 + 4 * k, 4) else { break };
        let Ok(n) = readn(d, (at + 2).saturating_add(off).saturating_add(4), 2) else { break };
        out.push(n);
    }
    out
}

/// The VarStore of a CFF2 table, which starts at `at` with its length.
fn dump_var_store(f: &mut Flow, d: &[u8], at: usize) -> Result<()> {
    let ivs = at + 2;
    f.raw(&format!("length ={}\n", readn(d, at, 2)?))?;
    f.raw(&format!("format = {}\n", readn(d, ivs, 2)?))?;
    let region_list = readn(d, ivs + 2, 4)?;
    f.raw(&format!("regionListOffset = {region_list:08x}\n"))?;
    let count = readn(d, ivs + 6, 2)?;
    f.raw(&format!("subtableCount = {count}\n--- subtableOffsets[index]={{offset}}\n"))?;
    let mut offsets = Vec::with_capacity(count);
    for i in 0..count {
        let o = readn(d, ivs + 8 + 4 * i, 4)?;
        f.raw(&format!("[{i}]={{{o:08x}}}\n"))?;
        offsets.push(o);
    }
    let mut p = ivs.saturating_add(region_list);
    let axes = readn(d, p, 2)?;
    let regions = readn(d, p + 2, 2)?;
    f.raw(&format!("--- RegionList\naxisCount = {axes}\nregionCount = {regions}\n--- RegionCoords[region,axis]={{start,peak,end}}\n"))?;
    p += 4;
    // `tx` reads the F2Dot14 coordinates unsigned, so -1.0 prints as 3.
    let coord = |at: usize| -> Result<String> { Ok(g(readn(d, at, 2)? as f64 / 16384.0)) };
    for i in 0..regions {
        for axis in 0..axes {
            f.raw(&format!("[{i},{axis}]={{{},{},{}}}\n", coord(p)?, coord(p + 2)?, coord(p + 4)?))?;
            p += 6;
        }
    }
    for (i, o) in offsets.iter().enumerate() {
        let mut p = ivs.saturating_add(*o);
        let (items, shorts, indexes) = (readn(d, p, 2)?, readn(d, p + 2, 2)?, readn(d, p + 4, 2)?);
        f.raw(&format!(
            "--- VarStoreSubtable[{i}]\nitemCount        = {items}\nshortDeltaCount  = {shorts}\nregionIndexCount = {indexes}\n--- RegionIndex[region]={{index}}\n"
        ))?;
        p += 6;
        for r in 0..indexes {
            f.raw(&format!("[{r}]={{{}}}\n", readn(d, p, 2)?))?;
            p += 2;
        }
        f.raw("--- DeltaValue[item,region]={delta}\n")?;
        // `tx` reads as many deltas per item as the region list has regions.
        for t in 0..items {
            for r in 0..regions {
                let delta = if r < shorts {
                    p += 2;
                    i32::from(readn(d, p - 2, 2)? as u16 as i16)
                } else {
                    p += 1;
                    i32::from(byte(d, p - 1)? as i8)
                };
                f.raw(&format!("[{t},{r}]={{{delta}}}\n"))?;
            }
        }
    }
    f.raw("\n")
}

/// The ranges of FDSelect formats 3 and 4: where they start, the size of the count, of the
/// first glyph and of the font dict index.
fn fd_ranges(format: u8, at: usize) -> Option<(usize, usize, usize, usize)> {
    match format {
        3 => Some((at + 3, 2, 2, 1)),
        4 => Some((at + 5, 4, 4, 2)),
        _ => None,
    }
}

/// The literal view of a `CFF ` or `CFF2` table found at `base` in the font file. `parts` holds
/// the `tx -dcf -T` letters of the structures to write; empty writes all of them, or with a
/// selection only the flattened charstrings of the selected glyphs.
pub fn dump(d: &[u8], base: u32, parts: &str, level: CffLevel, wrap: bool, selection: Option<&Selection<'_>>) -> Result<String> {
    if let Some(c) = parts.chars().find(|c| !PARTS.contains(*c)) {
        return Err(TablesError::BadOptions(format!("`{c}` is not a CFF part: give letters of {PARTS}")));
    }
    let selection = selection.filter(|s| !s.selectors.is_empty());
    let flattened = selection.is_some();
    // Selected glyphs add their charstrings to the parts given, or are all that is written.
    let on = |c: char| (parts.is_empty() && !flattened) || parts.contains(c) || (flattened && c == 'c');
    let level = if flattened && level == CffLevel::Offsets { CffLevel::Values } else { level };
    let major = byte(d, 0)?;
    let cff2 = match major {
        1 => false,
        2 => true,
        _ => return Err(TablesError::invalid("the CFF table has an unknown major version")),
    };
    let header_size = usize::from(byte(d, 2)?);
    let (names, tops, strings, top_range, globals) = if cff2 {
        let end = header_size + readn(d, 3, 2)?;
        if end > d.len() {
            return Err(cut());
        }
        (None, None, None, (header_size, end), Index::read(d, end, true)?)
    } else {
        let names = Index::read(d, header_size, false)?;
        let tops = Index::read(d, names.end, false)?;
        let strings = Index::read(d, tops.end, false)?;
        let globals = Index::read(d, strings.end, false)?;
        let range = *tops.items.first().ok_or_else(|| TablesError::invalid("the CFF table has no Top DICT"))?;
        (Some(names), Some(tops), Some(strings), range, globals)
    };
    let top = dict_ops(d.get(top_range.0..top_range.1).ok_or_else(cut)?);
    let cid = !cff2 && top.iter().any(|(o, _)| *o == 1230);
    let keyed = cid || cff2;
    let offset = |op: u16, default: usize| op_arg(&top, op, 0).map_or(default, |v| v.max(0.0) as usize);
    let charstrings_at = op_arg(&top, 17, 0).ok_or_else(|| TablesError::invalid("the CFF Top DICT has no CharStrings"))?;
    let charstrings = Index::read(d, charstrings_at.max(0.0) as usize, cff2)?;
    let glyphs = charstrings.items.len();

    // The structures that are not INDEXes, with their ranges.
    let encoding = if cff2 { 0 } else { offset(16, 0) };
    let encoding_end = if encoding > 1 && !cid {
        let format = byte(d, encoding)?;
        let n = usize::from(byte(d, encoding + 1)?);
        let mut end = encoding + 2 + if format & 0x7F == 0 { n } else { 2 * n };
        if format & 0x80 != 0 {
            end += 1 + 3 * usize::from(byte(d, end)?);
        }
        end
    } else {
        0
    };
    // The charset, and the SID or CID of each glyph.
    let charset = if cff2 { 0 } else { offset(15, 0) };
    let mut ids: Vec<usize> = vec![0];
    let charset_end = if charset > 2 {
        let format = byte(d, charset)?;
        let mut at = charset + 1;
        match format {
            0 => {
                for _ in 1..glyphs {
                    ids.push(readn(d, at, 2)?);
                    at += 2;
                }
            }
            1 | 2 => {
                let mut gid = 1usize;
                while gid < glyphs {
                    let first = readn(d, at, 2)?;
                    let n = if format == 1 { usize::from(byte(d, at + 2)?) } else { readn(d, at + 2, 2)? };
                    at += if format == 1 { 3 } else { 4 };
                    gid += n + 1;
                    for k in 0..=n {
                        if ids.len() >= glyphs {
                            break;
                        }
                        ids.push(first + k);
                    }
                }
            }
            _ => return Err(TablesError::invalid("the CFF charset has an unknown format")),
        }
        at
    } else {
        ids = (0..glyphs).collect();
        0
    };
    let fd_select = if keyed { op_arg(&top, 1237, 0).map(|v| v.max(0.0) as usize) } else { None };
    let fd_select_end = match fd_select {
        Some(at) => match byte(d, at)? {
            0 => Some(at + 1 + glyphs),
            format => {
                let Some((start, count_size, first_size, fd_size)) = fd_ranges(format, at) else {
                    return Err(TablesError::invalid("the CFF FDSelect has an unknown format"));
                };
                let n = readn(d, at + 1, count_size)?;
                if n.saturating_mul(first_size + fd_size) > d.len() {
                    return Err(cut());
                }
                Some(start + n * (first_size + fd_size) + first_size)
            }
        },
        None => None,
    };
    let fd_array = if keyed { op_arg(&top, 1236, 0).map(|v| Index::read(d, v.max(0.0) as usize, cff2)).transpose()? } else { None };
    let mut fds = Vec::new();
    let mut totals = FdTotals::default();
    match &fd_array {
        Some(index) => {
            for &(a, b) in &index.items {
                fds.push(fd_of(d, &dict_ops(d.get(a..b).ok_or_else(cut)?), cff2, &mut totals)?);
            }
        }
        None => fds.push(fd_of(d, &top, cff2, &mut totals)?),
    }
    // The font dict of each glyph, from FDSelect formats 0, 3 and 4.
    let mut glyph_fd = vec![0usize; glyphs];
    if let Some(at) = fd_select {
        let format = byte(d, at)?;
        if format == 0 {
            for (gid, slot) in glyph_fd.iter_mut().enumerate() {
                *slot = usize::from(byte(d, at + 1 + gid)?);
            }
        } else if let Some((start, count_size, first_size, fd_size)) = fd_ranges(format, at) {
            let n = readn(d, at + 1, count_size)?;
            let mut covered = 0usize;
            let mut p = start;
            for _ in 0..n {
                let first = readn(d, p, first_size)?;
                let fd = readn(d, p + first_size, fd_size)?;
                p += first_size + fd_size;
                let next = readn(d, p, first_size)?;
                if first < covered || next < first {
                    return Err(TablesError::invalid("the CFF FDSelect ranges are out of order"));
                }
                covered = next;
                for slot in glyph_fd.iter_mut().take(next).skip(first) {
                    *slot = fd;
                }
            }
        }
    }
    let var_store = if cff2 { op_arg(&top, 24, 0).map(|v| v.max(0.0) as usize) } else { None };
    let var_store_end = match var_store {
        Some(at) => Some(at + 2 + readn(d, at, 2)?),
        None => None,
    };
    let region_counts = var_store.map(|at| region_counts(d, at)).unwrap_or_default();
    let selected = match selection {
        Some(s) => select(s, cid.then_some(ids.as_slice()), glyphs)?,
        None => Vec::new(),
    };

    let mut out = Out::new();
    // `tx` starts with a null separator, which C's printf writes as `(null)`.
    let mut f = Flow { out: &mut out, sep: "(null)", wrap, quiet: false };

    // What the walks that follow subroutine calls have read.
    let mut total = 0usize;
    // Stem counts for the hint masks, from a quiet pass that follows the subroutine calls.
    let mut global = Subrs::new(Some(&globals));
    let mut glyph_stems = vec![0u8; glyphs];
    // The hint state (stems ended, region count) the last glyph walk left, which `tx` keeps.
    let mut carry = (false, 0usize);
    if level != CffLevel::Offsets && (on('g') || on('l') || (on('c') && !flattened)) {
        f.quiet = true;
        let mut empty = Subrs::default();
        for (gid, range) in charstrings.items.iter().enumerate() {
            let fd = glyph_fd.get(gid).copied().unwrap_or(0);
            let (local, vsindex) = match fds.get_mut(fd) {
                Some(fd) => (&mut fd.subrs, fd.vsindex),
                None => (&mut empty, 0),
            };
            let mut walk = Walk::new(d, &region_counts, true, 0, vsindex);
            // A charstring that cannot be followed keeps the stems counted before the failure.
            let _ = walk.run(&mut f, *range, &mut global, local, false, 0);
            carry = (walk.end_hints, walk.regions);
            walk.charge(&mut total)?;
            if let Some(slot) = glyph_stems.get_mut(gid) {
                *slot = walk.stems as u8;
            }
        }
        f.quiet = false;
    }

    let abs = |at: usize| u64::from(base).saturating_add(at as u64);
    let tag_line = |f: &mut Flow, title: &str, begin: usize, end: usize| -> Result<()> {
        let range = format!("({:08x}-{:08x})", abs(begin), abs(end).saturating_sub(1));
        if level == CffLevel::Offsets {
            let dots = " ................";
            let n = dots.len().saturating_sub(title.len());
            f.raw(&format!("### {title}{} {range}\n", dots.get(..n).unwrap_or(dots)))
        } else {
            f.raw(&format!("### {title} {range}\n"))
        }
    };
    // An INDEX with each item written by `item` (index as printed, range).
    let index = |f: &mut Flow, title: &str, index: &Index, item: &mut IndexItem<'_>| -> Result<()> {
        tag_line(f, title, index.begin, index.end)?;
        if level == CffLevel::Offsets {
            return Ok(());
        }
        if level == CffLevel::Bytes {
            f.raw(&format!("count  ={}\n", index.items.len()))?;
            if index.items.is_empty() {
                return Ok(());
            }
            f.raw(&format!("offSize={}\n", index.off_size))?;
            f.title("offset[index]=value")?;
            let offsets = index.begin + index.count_size + 1;
            for k in 0..=index.items.len() {
                f.brk(&format!("[{k}]={}", readn(d, offsets + k * index.off_size, index.off_size)?))?;
            }
            f.end()?;
        } else if index.items.is_empty() {
            return f.raw("empty\n");
        }
        f.title("object[index]={value}")?;
        for (k, r) in index.items.iter().enumerate() {
            item(f, k, *r)?;
        }
        f.end()
    };
    let string = |f: &mut Flow, k: i64, (a, b): (usize, usize)| -> Result<()> {
        f.elem_beg(k, false)?;
        let text: String = d.get(a..b).unwrap_or_default().iter().map(|c| char::from(*c)).collect();
        f.raw(&text)?;
        f.elem_end()
    };
    let dict = |f: &mut Flow, k: usize, (a, b): (usize, usize)| -> Result<()> {
        f.elem_beg(k as i64, true)?;
        dump_dict(f, d.get(a..b).ok_or_else(cut)?)?;
        f.elem_end()
    };
    // A charstring as stored, its hint masks `stems` coordinates long.
    let charstring = |f: &mut Flow, k: i64, range: (usize, usize), stems: u8| -> Result<()> {
        f.elem_beg(k, true)?;
        let mut walk = Walk::new(d, &region_counts, false, i64::from(stems), 0);
        walk.run(f, range, &mut Subrs::default(), &mut Subrs::default(), false, 0)?;
        f.elem_end()
    };
    let biased = |k: usize, bias: i64| if level == CffLevel::Values { k as i64 - bias } else { k as i64 };

    if on('h') {
        tag_line(&mut f, "Header", 0, header_size)?;
        if level != CffLevel::Offsets {
            f.raw(&format!("major  ={major}\nminor  ={}\nhdrSize={header_size}\noffSize={}\n", byte(d, 1)?, byte(d, 3)?))?;
        }
    }
    if let Some(names) = &names
        && on('n')
    {
        index(&mut f, "Name INDEX", names, &mut |f, k, r| string(f, k as i64, r))?;
    }
    if on('t') {
        match &tops {
            Some(tops) => index(&mut f, "Top DICT INDEX", tops, &mut |f, k, r| dict(f, k, r))?,
            // The CFF2 Top DICT is written at every level.
            None => {
                tag_line(&mut f, "Top DICT Data", top_range.0, top_range.1)?;
                dict(&mut f, 0, top_range)?;
                f.end()?;
            }
        }
    }
    if let Some(strings) = &strings
        && on('s')
    {
        let shift = if level == CffLevel::Values { 391 } else { 0 };
        index(&mut f, "String INDEX", strings, &mut |f, k, r| string(f, k as i64 + shift, r))?;
    }
    if on('g') {
        index(&mut f, "GlobalSubrINDEX", &globals, &mut |f, k, r| {
            charstring(f, biased(k, global.bias), r, global.stems.get(k).copied().unwrap_or(0))
        })?;
    }
    if on('e') && !cid && !cff2 {
        match encoding {
            0 => f.raw("### Encoding ........ (Standard)\n")?,
            1 => f.raw("### Encoding ........ (Expert)\n")?,
            at => {
                tag_line(&mut f, "Encoding", at, encoding_end)?;
                if level != CffLevel::Offsets {
                    let format = byte(d, at)?;
                    f.raw(&format!("format ={format:x}\n"))?;
                    let n = usize::from(byte(d, at + 1)?);
                    let mut p = at + 2;
                    if format & 0x7F == 0 {
                        f.raw(&format!("nCodes ={n}\n"))?;
                        f.title("glyph[gid]=code")?;
                        for gid in 1..=n {
                            f.brk(&format!("[{gid}]={}", byte(d, p)?))?;
                            p += 1;
                        }
                    } else {
                        f.raw(&format!("nRanges={n}\n"))?;
                        f.title("Range1={first,nLeft}")?;
                        for k in 0..n {
                            f.brk(&format!("[{k}]={{{},{}}}", byte(d, p)?, byte(d, p + 1)?))?;
                            p += 2;
                        }
                    }
                    f.end()?;
                    if format & 0x80 != 0 {
                        let n = usize::from(byte(d, p)?);
                        p += 1;
                        f.raw(&format!("nSups={n}\n"))?;
                        f.title("Supplement={code,sid}")?;
                        for k in 0..n {
                            f.brk(&format!("[{k}]={{{},{}}}", byte(d, p)?, readn(d, p + 1, 2)?))?;
                            p += 3;
                        }
                        f.end()?;
                    }
                }
            }
        }
    }
    if on('C') && !cff2 {
        match charset {
            0 => f.raw("### Charset ......... (ISOAdobe)\n")?,
            1 => f.raw("### Charset ......... (Expert)\n")?,
            2 => f.raw("### Charset ......... (Expert Subset)\n")?,
            at => {
                tag_line(&mut f, "Charset", at, charset_end)?;
                if level != CffLevel::Offsets {
                    let format = byte(d, at)?;
                    f.raw(&format!("format={format}\n"))?;
                    let mut p = at + 1;
                    let mut gid = 1usize;
                    match format {
                        0 => {
                            f.title(if cid { "glyph[gid]=cid" } else { "glyph[gid]=sid" })?;
                            while gid < glyphs {
                                f.brk(&format!("[{gid}]={}", readn(d, p, 2)?))?;
                                p += 2;
                                gid += 1;
                            }
                        }
                        _ => {
                            f.title(if format == 1 { "Range1[index]={first,nLeft}" } else { "Range2[index]={first,nLeft}" })?;
                            let mut k = 0usize;
                            while gid < glyphs {
                                let first = readn(d, p, 2)?;
                                let n = if format == 1 { usize::from(byte(d, p + 2)?) } else { readn(d, p + 2, 2)? };
                                f.brk(&format!("[{k}]={{{first},{n}}}"))?;
                                p += if format == 1 { 3 } else { 4 };
                                gid += n + 1;
                                k += 1;
                            }
                        }
                    }
                    f.end()?;
                }
            }
        }
    }
    if on('f')
        && let (Some(at), Some(end)) = (fd_select, fd_select_end)
    {
        tag_line(&mut f, "FDSelect", at, end)?;
        if level != CffLevel::Offsets {
            let format = byte(d, at)?;
            f.raw(&format!("format ={format}\n"))?;
            if format == 0 {
                f.title("glyph[gid]=fd")?;
                for gid in 0..glyphs {
                    f.brk(&format!("[{gid}]={}", byte(d, at + 1 + gid)?))?;
                }
                f.end()?;
            } else if let Some((start, count_size, first_size, fd_size)) = fd_ranges(format, at) {
                let n = readn(d, at + 1, count_size)?;
                f.raw(&format!("nRanges={n}\n"))?;
                f.title(if format == 3 { "Range3[index]={first,fd}" } else { "Range4[index]={first,fd}" })?;
                let mut p = start;
                for k in 0..n {
                    f.brk(&format!("[{k}]={{{},{}}}", readn(d, p, first_size)?, readn(d, p + first_size, fd_size)?))?;
                    p += first_size + fd_size;
                }
                f.end()?;
                f.raw(&format!("sentinel={}\n", readn(d, p, first_size)?))?;
            }
        }
    }
    if on('f')
        && let (Some(at), Some(end)) = (var_store, var_store_end)
    {
        tag_line(&mut f, "VarStore", at, end)?;
        if level != CffLevel::Offsets {
            dump_var_store(&mut f, d, at)?;
        }
    }
    if on('F')
        && let Some(fd_array) = &fd_array
    {
        index(&mut f, "FDArray INDEX", fd_array, &mut |f, k, r| dict(f, k, r))?;
    }
    if flattened {
        f.raw("### CharStrings (flattened)\n")?;
        f.sep = "";
        f.raw(if cid { "--- glyph[tag]={cid,path}\n" } else { "--- glyph[tag]={name,path}\n" })?;
        let mut empty = Subrs::default();
        for &gid in &selected {
            let label = match (cid, selection) {
                (true, _) => format!("\\{}", ids.get(gid).copied().unwrap_or(gid)),
                (false, Some(s)) => s.names.get(gid).cloned().unwrap_or_else(|| format!("glyph{gid:05}")),
                (false, None) => format!("glyph{gid:05}"),
            };
            f.raw(&format!("{}[{gid}]={{{label},{}", f.sep, if wrap { "\n" } else { " " }))?;
            let fd = glyph_fd.get(gid).copied().unwrap_or(0);
            let (local, vsindex) = match fds.get_mut(fd) {
                Some(fd) => (&mut fd.subrs, fd.vsindex),
                None => (&mut empty, 0),
            };
            let range = charstrings.items.get(gid).copied().ok_or_else(cut)?;
            let mut walk = Walk::new(d, &region_counts, true, 0, vsindex);
            walk.run(&mut f, range, &mut global, local, false, 0)?;
            walk.charge(&mut total)?;
            carry = (walk.end_hints, walk.regions);
            f.elem_end()?;
        }
        f.end()?;
    } else if on('c') {
        index(&mut f, "CharStrings INDEX", &charstrings, &mut |f, k, r| charstring(f, k as i64, r, glyph_stems.get(k).copied().unwrap_or(0)))?;
    }
    let many = fds.len() > 1;
    for (i, fd) in fds.iter().enumerate() {
        if many && (on('p') || on('l')) {
            f.raw(&format!("--- FD[{i}]\n"))?;
        }
        if on('p')
            && let Some((a, b)) = fd.private
        {
            tag_line(&mut f, "Private DICT", a, b)?;
            if level != CffLevel::Offsets {
                dump_dict(&mut f, d.get(a..b).ok_or_else(cut)?)?;
            }
        }
        if on('l')
            && let Some(local) = &fd.local
        {
            if flattened {
                // `tx` leaves its flatten switch on after the flattened charstrings, so the local
                // subroutines are then listed with their calls followed, `return` left out, and
                // the hint state the last walk left.
                let mut subrs = Subrs { items: fd.subrs.items.clone(), bias: fd.subrs.bias, stems: Vec::new() };
                index(&mut f, "Local Subr INDEX", local, &mut |f, k, r| {
                    f.elem_beg(biased(k, fd.subrs.bias), true)?;
                    let stems = fd.subrs.stems.get(k).copied().unwrap_or(0);
                    let mut walk = Walk { end_hints: carry.0, regions: carry.1, ..Walk::new(d, &region_counts, true, i64::from(stems), 0) };
                    walk.run(f, r, &mut global, &mut subrs, false, 0)?;
                    walk.charge(&mut total)?;
                    carry = (walk.end_hints, walk.regions);
                    f.elem_end()
                })?;
            } else {
                index(&mut f, "Local Subr INDEX", local, &mut |f, k, r| {
                    charstring(f, biased(k, fd.subrs.bias), r, fd.subrs.stems.get(k).copied().unwrap_or(0))
                })?;
            }
        }
    }
    Ok(out.text)
}
