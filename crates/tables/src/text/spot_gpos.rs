//! The `GPOS=pairs` listing (spot `-t GPOS=6`): the kerning of the `kern` and `vkrn` features as
//! AFM `KPX` lines, one block per script and language. Ported from AFDKO `c/spot/GPOS.c`
//! (`GPOSDump` at level 6, `dumpSinglePos*`, `dumpPosPair*`, `printValueRecord`, `strcmpAFM`)
//! and `c/spot/tto.c` (`ttoDecompileByScript`, the coverage and class enumeration); Apache-2.0,
//! Copyright 2014 Adobe Systems Incorporated.
//!
//! spot writes the pairs to a temporary file, one `Script … Language …` line before the
//! subtables of each language system, then reads the file back: each block's lines are parsed
//! with `sscanf`, sorted (glyph pair, then single before class pairs, then value), and the first
//! line of each glyph pair is kept. This module builds the same lines and runs the same pass.
//! Language systems come in spot's order: per script its language records, then the default
//! one as `dflt`.

use super::Out;
use super::spot::{Names, cut, u16_at, u32_at};
use crate::{Result, TablesError};

/// Most pairs, glyphs and records the listing visits.
const MAX_GPOS_STEPS: usize = 1 << 24;

/// Most bytes of temporary-file lines the listing holds: each line carries two glyph names.
const MAX_GPOS_LINE_BYTES: usize = 1 << 28;

const W: &str = "GPOS";

struct Lines {
    steps: usize,
    bytes: usize,
    lines: Vec<String>,
    last: Option<([u8; 4], [u8; 4])>,
}

impl Lines {
    fn spend(&mut self, n: usize) -> Result<()> {
        self.steps =
            self.steps.checked_sub(n).ok_or(TablesError::TooLarge { what: "the pairs of the 'GPOS' kerning listing", limit: MAX_GPOS_STEPS })?;
        Ok(())
    }

    fn push(&mut self, line: String) -> Result<()> {
        self.bytes = self.bytes.saturating_add(line.len());
        if self.bytes > MAX_GPOS_LINE_BYTES {
            return Err(TablesError::TooLarge { what: "the lines of the 'GPOS' kerning listing", limit: MAX_GPOS_LINE_BYTES });
        }
        self.lines.push(line);
        Ok(())
    }
}

fn tag(d: &[u8], at: usize) -> Result<[u8; 4]> {
    d.get(at..at + 4).and_then(|b| <[u8; 4]>::try_from(b).ok()).ok_or_else(|| cut(W))
}

fn tag_text(t: [u8; 4]) -> String {
    t.iter().map(|c| char::from(*c)).collect()
}

/// spot `-t GPOS=6`.
pub(super) fn kern_pairs(d: &[u8], names: &Names, out: &mut Out) -> Result<()> {
    let mut l = Lines { steps: MAX_GPOS_STEPS, bytes: 0, lines: Vec::new(), last: None };
    let scripts = usize::from(u16_at(d, 4, W)?);
    let features = usize::from(u16_at(d, 6, W)?);
    let lookups = usize::from(u16_at(d, 8, W)?);
    let feature_count = usize::from(u16_at(d, features, W)?);
    let lookup_count = usize::from(u16_at(d, lookups, W)?);
    let systems = |s: usize, l: &mut Lines, script: [u8; 4], lang: [u8; 4]| -> Result<()> {
        let n = usize::from(u16_at(d, s + 4, W)?);
        l.spend(n.saturating_add(1))?;
        for m in 0..n {
            let index = usize::from(u16_at(d, s + 6 + 2 * m, W)?);
            if index >= feature_count {
                continue;
            }
            let rec = features + 2 + 6 * index;
            let feature = tag(d, rec)?;
            if &feature != b"kern" && &feature != b"vkrn" {
                continue;
            }
            let f = features + usize::from(u16_at(d, rec + 4, W)?);
            let k = usize::from(u16_at(d, f + 2, W)?);
            l.spend(k)?;
            for n in 0..k {
                let index = usize::from(u16_at(d, f + 4 + 2 * n, W)?);
                if index < lookup_count {
                    lookup(d, lookups + usize::from(u16_at(d, lookups + 2 + 2 * index, W)?), (feature, script, lang), names, l)?;
                }
            }
        }
        Ok(())
    };
    let n = usize::from(u16_at(d, scripts, W)?);
    for j in 0..n {
        let rec = scripts + 2 + 6 * j;
        let script_tag = tag(d, rec)?;
        let script = scripts + usize::from(u16_at(d, rec + 4, W)?);
        let default = usize::from(u16_at(d, script, W)?);
        let langs = usize::from(u16_at(d, script + 2, W)?);
        l.spend(langs.saturating_add(1))?;
        for k in 0..langs {
            let lrec = script + 4 + 6 * k;
            systems(script + usize::from(u16_at(d, lrec + 4, W)?), &mut l, script_tag, tag(d, lrec)?)?;
        }
        if default != 0 {
            systems(script + default, &mut l, script_tag, *b"dflt")?;
        }
    }
    write_afm(&l.lines, out)
}

type Tags = ([u8; 4], [u8; 4], [u8; 4]);

fn lookup(d: &[u8], at: usize, tags: Tags, names: &Names, l: &mut Lines) -> Result<()> {
    let kind = u16_at(d, at, W)?;
    let n = usize::from(u16_at(d, at + 4, W)?);
    l.spend(n)?;
    for i in 0..n {
        subtable(d, kind, at + usize::from(u16_at(d, at + 6 + 2 * i, W)?), tags, names, l, false)?;
    }
    Ok(())
}

fn subtable(d: &[u8], kind: u16, at: usize, tags: Tags, names: &Names, l: &mut Lines, nested: bool) -> Result<()> {
    let (feature, script, lang) = tags;
    if l.last != Some((script, lang)) {
        l.push(format!("Script {} Language {}", tag_text(script), tag_text(lang)))?;
        l.last = Some((script, lang));
    }
    let vertical = &feature == b"vkrn";
    match kind {
        1 => single(d, at, vertical, names, l),
        2 => pair(d, at, vertical, names, l),
        // An extension inside an extension is not followed, as spot follows one level.
        9 if !nested && u16_at(d, at, W)? == 1 => {
            let inner = u16_at(d, at + 2, W)?;
            let off = u32_at(d, at + 4, W)? as usize;
            subtable(d, inner, at.saturating_add(off), tags, names, l, true)
        }
        _ => Ok(()),
    }
}

/// A value record's fields as spot holds them (absent fields 0), and its size.
#[derive(Default, Clone, Copy)]
struct Value {
    fields: [i32; 8],
}

impl Value {
    fn read(d: &[u8], at: usize, format: u16) -> Result<Self> {
        let mut v = Value::default();
        let mut p = at;
        for (bit, field) in v.fields.iter_mut().enumerate() {
            if format & (1 << bit) != 0 {
                let raw = u16_at(d, p, W)?;
                // Placements and advances are signed; device offsets are not.
                *field = if bit < 4 { i32::from(raw as i16) } else { i32::from(raw) };
                p += 2;
            }
        }
        Ok(v)
    }

    fn get(&self, bit: usize) -> i32 {
        self.fields.get(bit).copied().unwrap_or(0)
    }

    /// `printValueRecord` at level 6.
    fn print(&self, format: u16) -> String {
        if format == 0 {
            return String::new();
        }
        if format.count_ones() == 1 {
            let bit = format.trailing_zeros() as usize;
            return if bit < 8 { format!(" {}", self.get(bit)) } else { String::new() };
        }
        let mut s = format!("{} {} {} {}", self.get(0), self.get(1), self.get(2), self.get(3));
        if self.get(4) != 0 || self.get(6) != 0 {
            s.push_str(&format!("< device  {} {} {} {} >", self.get(4), self.get(5), self.get(6), self.get(7)));
        }
        s
    }
}

fn value_size(format: u16) -> usize {
    2 * (format & 0xFF).count_ones() as usize
}

/// The glyphs of a coverage table in the order it lists them; none for a null offset.
fn coverage(d: &[u8], parent: usize, off: u16, l: &mut Lines) -> Result<Vec<u16>> {
    if off == 0 {
        return Ok(Vec::new());
    }
    let at = parent + usize::from(off);
    let format = u16_at(d, at, W)?;
    let n = usize::from(u16_at(d, at + 2, W)?);
    let mut out = Vec::new();
    match format {
        1 => {
            l.spend(n)?;
            for i in 0..n {
                out.push(u16_at(d, at + 4 + 2 * i, W)?);
            }
        }
        2 => {
            for i in 0..n {
                let r = at + 4 + 6 * i;
                let (start, end) = (u16_at(d, r, W)?, u16_at(d, r + 2, W)?);
                l.spend(usize::from(end.saturating_sub(start)).saturating_add(1))?;
                out.extend(start..=end);
            }
        }
        _ => {}
    }
    Ok(out)
}

/// The glyphs of each class of a class definition, in the order it lists them; glyphs of
/// classes past `count` are left out.
fn classes(d: &[u8], parent: usize, off: u16, count: usize, l: &mut Lines) -> Result<Vec<Vec<u16>>> {
    let mut out = vec![Vec::new(); count];
    if off == 0 {
        return Ok(out);
    }
    let at = parent + usize::from(off);
    let mut put = |g: u16, c: u16| {
        if let Some(list) = out.get_mut(usize::from(c)) {
            list.push(g);
        }
    };
    match u16_at(d, at, W)? {
        1 => {
            let start = u16_at(d, at + 2, W)?;
            let n = usize::from(u16_at(d, at + 4, W)?);
            l.spend(n)?;
            for i in 0..n {
                put(start.wrapping_add(i as u16), u16_at(d, at + 6 + 2 * i, W)?);
            }
        }
        2 => {
            let n = usize::from(u16_at(d, at + 2, W)?);
            for i in 0..n {
                let r = at + 4 + 6 * i;
                let (start, end, class) = (u16_at(d, r, W)?, u16_at(d, r + 2, W)?, u16_at(d, r + 4, W)?);
                l.spend(usize::from(end.saturating_sub(start)).saturating_add(1))?;
                for g in start..=end {
                    put(g, class);
                }
            }
        }
        _ => {}
    }
    Ok(out)
}

fn single(d: &[u8], at: usize, vertical: bool, names: &Names, l: &mut Lines) -> Result<()> {
    let format = u16_at(d, at, W)?;
    let cov = coverage(d, at, u16_at(d, at + 2, W)?, l)?;
    let vf = u16_at(d, at + 4, W)?;
    let (prefix, bit) = if vertical { ("KPY", 1 << 3) } else { ("KPX", 1 << 2) };
    for (i, g) in cov.iter().enumerate() {
        let value = match format {
            1 => Value::read(d, at + 6, vf)?,
            2 => Value::read(d, at + 8 + i * value_size(vf), vf)?,
            _ => return Ok(()),
        };
        l.push(format!("{prefix} {} GC_ALL_GLYPHS {} 1", names.get(u32::from(*g)), value.print(bit)))?;
    }
    Ok(())
}

fn pair(d: &[u8], at: usize, vertical: bool, names: &Names, l: &mut Lines) -> Result<()> {
    let format = u16_at(d, at, W)?;
    let cov = coverage(d, at, u16_at(d, at + 2, W)?, l)?;
    let (vf1, vf2) = (u16_at(d, at + 4, W)?, u16_at(d, at + 6, W)?);
    let record = 2 + value_size(vf1) + value_size(vf2);
    if format == 1 {
        let prefix = if vertical { "KPY" } else { "KPX" };
        for (i, g) in cov.iter().enumerate() {
            let set = at + usize::from(u16_at(d, at + 10 + 2 * i, W)?);
            let n = usize::from(u16_at(d, set, W)?);
            l.spend(n)?;
            let first = names.get(u32::from(*g));
            for j in 0..n {
                let r = set + 2 + j * record;
                let second = names.get(u32::from(u16_at(d, r, W)?));
                let v1 = Value::read(d, r + 2, vf1)?;
                l.push(format!("{prefix} {first} {second} {} 0", v1.print(vf1)))?;
            }
        }
        return Ok(());
    }
    if format != 2 {
        return Ok(());
    }
    let n1 = usize::from(u16_at(d, at + 12, W)?);
    let n2 = usize::from(u16_at(d, at + 14, W)?);
    // Each subtable holds a list per class, however few glyphs it names.
    l.spend(n1.saturating_add(n2))?;
    let class1 = classes(d, at, u16_at(d, at + 8, W)?, n1, l)?;
    let class2 = classes(d, at, u16_at(d, at + 10, W)?, n2, l)?;
    let cell = |c1: usize, c2: usize| -> Result<(Value, Value)> {
        let r = c1.saturating_mul(n2).saturating_add(c2).saturating_mul(record - 2).saturating_add(at.saturating_add(16));
        Ok((Value::read(d, r, vf1)?, Value::read(d, r + value_size(vf1), vf2)?))
    };
    // Left class 0: the covered glyphs no other left class holds, in glyph order.
    let mut zero: Vec<u16> = cov.clone();
    let others: std::collections::HashSet<u16> = class1.iter().skip(1).flatten().copied().collect();
    zero.retain(|g| !others.contains(g));
    zero.sort_unstable();
    zero.dedup();
    let covered: std::collections::HashSet<u16> = cov.iter().copied().collect();
    let mut rows: Vec<(u16, usize)> = zero.into_iter().map(|g| (g, 0)).collect();
    for (c1, glyphs) in class1.iter().enumerate().skip(1) {
        rows.extend(glyphs.iter().filter(|g| covered.contains(g)).map(|g| (*g, c1)));
    }
    for (g1, c1) in rows {
        let first = names.get(u32::from(g1));
        for (c2, glyphs) in class2.iter().enumerate() {
            let (v1, v2) = cell(c1, c2)?;
            // A cell of an empty class costs a step too: there can be 65,535 squared of them.
            l.spend(glyphs.len().max(1))?;
            let (xadv, yadv, xpla, ypla) = (v1.get(2), v1.get(3), v2.get(0), v2.get(1));
            let (prefix, numbers) = if xadv != 0 {
                ("KPX", xadv.to_string())
            } else if yadv != 0 {
                ("KPY", yadv.to_string())
            } else if xpla != 0 && ypla != 0 {
                ("KPXY", format!("{xpla} {ypla}"))
            } else if xpla != 0 {
                ("KPX2", xpla.to_string())
            } else if ypla != 0 {
                ("KPY2", ypla.to_string())
            } else {
                continue;
            };
            for g2 in glyphs {
                l.push(format!("{prefix} {first} {} {numbers} 1", names.get(u32::from(*g2))))?;
            }
        }
    }
    Ok(())
}

/// One parsed line of the temporary file.
struct Entry {
    pair: String,
    value: i32,
    value2: i32,
    class: bool,
}

/// `sscanf(line, "%5s %64s %64s %d %d %d")`: the strings, the numbers and how many matched.
fn scan(line: &str) -> (Vec<String>, Vec<i32>, usize) {
    let mut rest = line;
    let mut words = Vec::new();
    let mut numbers = Vec::new();
    for width in [5usize, 64, 64] {
        rest = rest.trim_start();
        if rest.is_empty() {
            let matched = words.len();
            return (words, numbers, matched);
        }
        let end = rest.char_indices().find(|(i, c)| c.is_whitespace() || *i >= width).map_or(rest.len(), |(i, _)| i);
        let (word, tail) = rest.split_at(end);
        words.push(word.to_string());
        rest = tail;
    }
    for _ in 0..3 {
        rest = rest.trim_start();
        let sign = usize::from(rest.starts_with(['+', '-']));
        let digits = rest.get(sign..).map_or(0, |r| r.bytes().take_while(u8::is_ascii_digit).count());
        if digits == 0 {
            break;
        }
        let (number, tail) = rest.split_at(sign + digits);
        // C's %d overflows silently; a value past i32 keeps its low bits here.
        numbers.push(number.parse::<i64>().map_or(0, |n| n as i32));
        rest = tail;
    }
    let matched = words.len() + numbers.len();
    (words, numbers, matched)
}

fn entry(line: &str) -> Entry {
    let (words, numbers, matched) = scan(line);
    let word = |i: usize| words.get(i).map_or("", String::as_str);
    let number = |i: usize| numbers.get(i).copied().unwrap_or(0);
    let (value2, class) = match matched {
        5 => (0, number(1) != 0),
        6 => (number(1), number(2) != 0),
        _ => (0, false),
    };
    Entry { pair: format!("{} {} {}", word(0), word(1), word(2)), value: number(0), value2, class }
}

/// The second half of `GPOSDump` at level 6: blocks per language system, sorted, duplicates out.
fn write_afm(lines: &[String], out: &mut Out) -> Result<()> {
    let Some(first) = lines.iter().position(|l| l.starts_with("Scrip")) else { return Ok(()) };
    out.line(&format!("Comment Begin {}", lines.get(first).map_or("", String::as_str)))?;
    let mut block: Vec<Entry> = Vec::new();
    let mut rest = lines.iter().skip(first + 1);
    loop {
        let next = rest.next();
        match next {
            Some(line) if line.starts_with(' ') => continue,
            Some(line) if !line.starts_with("Script") => {
                block.push(entry(line));
                continue;
            }
            _ => {}
        }
        block.sort_by(|a, b| a.pair.as_bytes().cmp(b.pair.as_bytes()).then(a.class.cmp(&b.class)).then(a.value.cmp(&b.value)));
        let mut kept: Vec<&Entry> = Vec::new();
        for e in &block {
            if kept.last().is_none_or(|k| k.pair != e.pair) {
                kept.push(e);
            }
        }
        out.line(&format!("StartKernPairs {}", kept.len()))?;
        for e in kept {
            let mut s = format!("{} {}", e.pair, e.value);
            if e.value2 != 0 {
                s.push_str(&e.value2.to_string());
            }
            out.line(&s)?;
        }
        out.line("EndKernPairs")?;
        out.line("Comment End Script")?;
        match next {
            Some(line) => {
                out.line(&format!("Comment Begin {line}"))?;
                block.clear();
            }
            None => return Ok(()),
        }
    }
}
