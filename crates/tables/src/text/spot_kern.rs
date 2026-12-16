//! The `kern` listings: `headers`, `indices`, `names` and `pairs` (spot `-t kern=2` to `=5`).
//! Ported from AFDKO `c/spot/kern.c` (Apache-2.0, Copyright 2014 Adobe Systems Incorporated).
//!
//! Levels 2 to 4 write the stored structure of every subtable (formats 0, 2 and 3), level 5 the
//! kerning pairs each subtable makes. A table whose 32-bit version is not 1.0 is read as the
//! Microsoft form, as spot reads it. Fonts with a `BLND` table (multiple-master kerning) are not
//! read as such: every value is one number.

use super::Out;
use super::spot::{Names, cut, u8_at, u16_at, u32_at};
use crate::{Result, TablesError};

/// Most pairs or array cells a listing visits, printed or not.
const MAX_KERN_STEPS: usize = 1 << 24;

struct Steps(usize);

impl Steps {
    fn spend(&mut self) -> Result<()> {
        self.0 = self.0.checked_sub(1).ok_or(TablesError::TooLarge { what: "the pairs of the 'kern' listing", limit: MAX_KERN_STEPS })?;
        Ok(())
    }
}

/// One subtable: where it starts, its full length, its header size and its format.
struct Subtable {
    start: usize,
    length: usize,
    header: usize,
    format: u16,
}

/// spot `-t kern=LEVEL`.
pub(super) fn kern(d: &[u8], level: u8, offset: u32, names: &Names, out: &mut Out) -> Result<()> {
    let microsoft = u32_at(d, 0, "kern")? != 0x0001_0000;
    let mut subtables = Vec::new();
    let (count, mut at) = if microsoft { (u32::from(u16_at(d, 2, "kern")?), 4usize) } else { (u32_at(d, 4, "kern")?, 8usize) };
    let mut steps = Steps(MAX_KERN_STEPS);
    // spot reads every subtable before it writes anything; format 3 size errors print here.
    let mut early = Vec::new();
    for _ in 0..count {
        steps.spend()?;
        if at >= d.len() {
            return Err(cut("kern"));
        }
        let sub = if microsoft {
            let coverage = u16_at(d, at + 4, "kern")?;
            Subtable { start: at, length: usize::from(u16_at(d, at + 2, "kern")?), header: 6, format: coverage >> 8 }
        } else {
            let coverage = u16_at(d, at + 4, "kern")?;
            Subtable { start: at, length: u32_at(d, at, "kern")? as usize, header: 8, format: coverage & 0xFF }
        };
        if sub.format == 3 {
            // spot measures against the Apple header size whichever form the table has.
            let size = 8 + format3_size(d, sub.start + sub.header)?;
            if size > sub.length {
                early.push(format!("Error: kern subtable format 3 size '{size}' is greater than subtable length '{}'. Skipping.", sub.length as u32));
            } else if size < sub.length {
                early.push(format!("Error: kern subtable format 3 size '{size}' is less than subtable length '{}'.", sub.length as u32));
            }
        }
        let length = sub.length;
        subtables.push(sub);
        if length == 0 {
            break;
        }
        at = at.saturating_add(length);
    }
    if level < 5 {
        for line in &early {
            out.line(line)?;
        }
        out.line(&format!("### [kern] ({offset:08x}) [{} format]", if microsoft { "Microsoft" } else { "Apple" }))?;
        if microsoft {
            out.line(&format!("version={}", u16_at(d, 0, "kern")?))?;
            out.line(&format!("nTables={count}"))?;
        } else {
            let v = u32_at(d, 0, "kern")?;
            out.line(&format!("version={}.{} ({v:08x})", v >> 16, (v >> 12) & 0xF))?;
            out.line(&format!("nTables={count}"))?;
        }
    }
    for (i, sub) in subtables.iter().enumerate() {
        if level < 5 {
            out.line(&format!("--- subtable[{i}]"))?;
            if microsoft {
                out.line(&format!("version ={}", u16_at(d, sub.start, "kern")?))?;
                out.line(&format!("length  ={}", sub.length))?;
            } else {
                out.line(&format!("length    ={}", sub.length))?;
            }
            out.line(&format!("coverage{}={:04x}", if microsoft { "" } else { "  " }, u16_at(d, sub.start + 4, "kern")?))?;
            if !microsoft {
                out.line(&format!("tupleIndex={}", u16_at(d, sub.start + 6, "kern")?))?;
            }
        }
        let body = sub.start + sub.header;
        // The length spot hands the format writers: the subtable without its header (unsigned).
        let length = (sub.length as u32).wrapping_sub(sub.header as u32) as usize;
        match (sub.format, level) {
            (0, 5) => pairs0(d, body, names, &mut steps, out)?,
            (0, _) => dump0(d, body, level, names, out)?,
            (2, 5) => pairs2(d, sub.start, body, names, &mut steps, out)?,
            (2, _) => dump2(d, sub.start, body, length, level, &mut steps, out)?,
            (3, 5) => pairs3(d, body, length, names, &mut steps, out)?,
            (3, _) => dump3(d, body, length, level, names, out)?,
            _ => {}
        }
    }
    Ok(())
}

fn format3_size(d: &[u8], body: usize) -> Result<usize> {
    let glyphs = usize::from(u16_at(d, body, "kern")?);
    let values = usize::from(u8_at(d, body + 2, "kern")?);
    let left = usize::from(u8_at(d, body + 3, "kern")?);
    let right = usize::from(u8_at(d, body + 4, "kern")?);
    Ok(6 + 2 * values + 2 * glyphs + left * right)
}

fn i16_at(d: &[u8], at: usize) -> Result<i16> {
    Ok(u16_at(d, at, "kern")? as i16)
}

fn dump0(d: &[u8], body: usize, level: u8, names: &Names, out: &mut Out) -> Result<()> {
    let n = u16_at(d, body, "kern")?;
    out.line("--- format 0")?;
    out.line(&format!("nPairs       ={n}"))?;
    out.line(&format!("searchRange  ={}", u16_at(d, body + 2, "kern")?))?;
    out.line(&format!("entrySelector={}", u16_at(d, body + 4, "kern")?))?;
    out.line(&format!("rangeShift   ={}", u16_at(d, body + 6, "kern")?))?;
    if level < 3 {
        return Ok(());
    }
    out.line("--- pair[index]={left,right,value+}")?;
    for i in 0..usize::from(n) {
        let p = body + 8 + 6 * i;
        let (left, right, value) = (u16_at(d, p, "kern")?, u16_at(d, p + 2, "kern")?, i16_at(d, p + 4)?);
        if level == 4 {
            out.push(&format!("[{i}]={{<{}>,<{}>,{value}}} ", names.get(u32::from(left)), names.get(u32::from(right))))?;
        } else {
            out.push(&format!("[{i}]={{{left},{right},{value}}} "))?;
        }
    }
    out.line("")
}

/// The pairs of a format 0 subtable (without the sentinel, see the guess on row `dump`).
fn pairs0(d: &[u8], body: usize, names: &Names, steps: &mut Steps, out: &mut Out) -> Result<()> {
    out.line("--- format 0 [left right value]")?;
    for k in 0..usize::from(u16_at(d, body, "kern")?) {
        steps.spend()?;
        let p = body + 8 + 6 * k;
        let left = u32::from(u16_at(d, p, "kern")?);
        let right = u32::from(u16_at(d, p + 2, "kern")?);
        out.line(&format!("{} {} {}", names.get(left), names.get(right), i16_at(d, p + 4)?))?;
    }
    Ok(())
}

/// A format 2 class table: first glyph and the stored class values (byte offsets).
fn class2(d: &[u8], at: usize) -> Result<(u16, Vec<u16>)> {
    let first = u16_at(d, at, "kern")?;
    let n = usize::from(u16_at(d, at + 2, "kern")?);
    let classes = (0..n).map(|i| u16_at(d, at + 4 + 2 * i, "kern")).collect::<Result<_>>()?;
    Ok((first, classes))
}

fn dump2(d: &[u8], start: usize, body: usize, length: usize, level: u8, steps: &mut Steps, out: &mut Out) -> Result<()> {
    let row_width = u16_at(d, body, "kern")?;
    let (left_at, right_at, array_at) = (u16_at(d, body + 2, "kern")?, u16_at(d, body + 4, "kern")?, u16_at(d, body + 6, "kern")?);
    out.line("--- format 2")?;
    out.line(&format!("rowWidth        ={row_width}"))?;
    out.line(&format!("leftClassOffset ={left_at:04x}"))?;
    out.line(&format!("rightClassOffset={right_at:04x}"))?;
    out.line(&format!("arrayOffset     ={array_at:04x}"))?;
    let left = class2(d, start + usize::from(left_at))?;
    let right = class2(d, start + usize::from(right_at))?;
    for (label, (first, classes)) in [("left", &left), ("right", &right)] {
        out.line(&format!("--- {label} class table"))?;
        out.line(&format!("firstGlyph={first}"))?;
        out.line(&format!("nGlyphs   ={}", classes.len()))?;
        if level >= 3 {
            out.line("--- classes[index]=class")?;
            for (i, c) in classes.iter().enumerate() {
                out.push(&format!("[{i}]={c:04x} "))?;
            }
            out.line("")?;
        }
    }
    out.line("--- value array[left,right]=non-zero value")?;
    let fixed = 8 + 4 + 2 * left.1.len() + 4 + 2 * right.1.len();
    let elements = length.checked_sub(fixed).map_or(0, |n| n / 2);
    let cols = usize::from(row_width / 2);
    let rows = elements.checked_div(cols).unwrap_or(0);
    if level < 3 {
        return Ok(());
    }
    let array = start + usize::from(array_at);
    for i in 0..rows {
        for j in 0..cols {
            steps.spend()?;
            let value = i16_at(d, array + 2 * (i * cols + j))?;
            if value != 0 {
                out.push(&format!("[{i},{j}]={value} "))?;
            }
        }
    }
    out.line("")
}

/// The pairs of a format 2 subtable: the class values are byte offsets of a row (left, from the
/// subtable start) and a column (right) of the value array.
fn pairs2(d: &[u8], start: usize, body: usize, names: &Names, steps: &mut Steps, out: &mut Out) -> Result<()> {
    let array_at = usize::from(u16_at(d, body + 6, "kern")?);
    let (lfirst, left) = class2(d, start + usize::from(u16_at(d, body + 2, "kern")?))?;
    let (rfirst, right) = class2(d, start + usize::from(u16_at(d, body + 4, "kern")?))?;
    out.line("--- format 2 [left right value]")?;
    for (i, l) in left.iter().enumerate() {
        let l = usize::from(*l);
        if l == array_at {
            continue;
        }
        for (j, r) in right.iter().enumerate() {
            steps.spend()?;
            let r = usize::from(*r);
            if r == 0 {
                continue;
            }
            // spot indexes the array by ((left - arrayOffset) + right) / 2 words.
            let Some(words) = (l + r).checked_sub(array_at).map(|n| n / 2) else { continue };
            let value = i16_at(d, start + array_at + 2 * words)?;
            if value != 0 {
                let a = names.get(u32::from(lfirst) + i as u32);
                let b = names.get(u32::from(rfirst) + j as u32);
                out.line(&format!("{a} {b} {value}"))?;
            }
        }
    }
    Ok(())
}

struct Format3 {
    glyphs: usize,
    values: Vec<i16>,
    left: Vec<u8>,
    right: Vec<u8>,
    right_count: usize,
    index: Vec<u8>,
}

fn read3(d: &[u8], body: usize) -> Result<Format3> {
    let glyphs = usize::from(u16_at(d, body, "kern")?);
    let nvalues = usize::from(u8_at(d, body + 2, "kern")?);
    let left_count = usize::from(u8_at(d, body + 3, "kern")?);
    let right_count = usize::from(u8_at(d, body + 4, "kern")?);
    let mut at = body + 6;
    let values = (0..nvalues).map(|i| i16_at(d, at + 2 * i)).collect::<Result<Vec<_>>>()?;
    at += 2 * nvalues;
    let bytes = |at: usize, n: usize| -> Result<Vec<u8>> { d.get(at..at + n).map(<[u8]>::to_vec).ok_or_else(|| cut("kern")) };
    let left = bytes(at, glyphs)?;
    let right = bytes(at + glyphs, glyphs)?;
    let index = bytes(at + 2 * glyphs, left_count * right_count)?;
    Ok(Format3 { glyphs, values, left, right, right_count, index })
}

fn dump3(d: &[u8], body: usize, length: usize, level: u8, names: &Names, out: &mut Out) -> Result<()> {
    out.line("--- format 3")?;
    out.line(&format!("glyphCount        ={}", u16_at(d, body, "kern")?))?;
    out.line(&format!("kernValueCount ={}", u8_at(d, body + 2, "kern")?))?;
    out.line(&format!("leftClassCount={}", u8_at(d, body + 3, "kern")?))?;
    out.line(&format!("rightClassCount ={}", u8_at(d, body + 4, "kern")?))?;
    out.line(&format!("flags={}", u8_at(d, body + 5, "kern")?))?;
    if format3_size(d, body)? > length {
        return out.line("kern subtable format 3 size is larger than length!");
    }
    if level < 3 {
        return Ok(());
    }
    let f = read3(d, body)?;
    out.line("--- kernValue[index]=value")?;
    for (i, v) in f.values.iter().enumerate() {
        out.push(&format!("[{i}]={v}, "))?;
    }
    out.line("")?;
    for (label, classes) in [("leftClass", &f.left), ("rightClass", &f.right)] {
        out.line(&format!("--- {label}[glyphIndex]=class value"))?;
        for (i, c) in classes.iter().enumerate() {
            if level == 4 {
                out.push(&format!("[{i}]<{}>={c} ", names.get(i as u32)))?;
            } else if label == "leftClass" {
                // spot leaves the closing bracket out here.
                out.push(&format!("[{i}={c} "))?;
            } else {
                out.push(&format!("[{i}]={c} "))?;
            }
        }
        out.line("")?;
    }
    out.line("--- kernValueIndex[index]=kern value index")?;
    for (i, k) in f.index.iter().enumerate() {
        out.push(&format!("[{i}]={k} "))?;
    }
    out.line("")
}

fn pairs3(d: &[u8], body: usize, length: usize, names: &Names, steps: &mut Steps, out: &mut Out) -> Result<()> {
    let size = format3_size(d, body)?;
    if size > length {
        return out.line(&format!("Error: kern subtable format 3 size '{size}' is greater than subtable length '{}'. Skipping.", length as u32));
    }
    let f = read3(d, body)?;
    out.line("--- format 3 [left right value]")?;
    for l in 0..f.glyphs {
        let lc = usize::from(f.left.get(l).copied().unwrap_or(0));
        for r in 0..f.glyphs {
            steps.spend()?;
            let rc = usize::from(f.right.get(r).copied().unwrap_or(0));
            // Class values past the counts index past the arrays in spot; here they kern nothing.
            let Some(k) = f.index.get(lc * f.right_count + rc) else { continue };
            let Some(value) = f.values.get(usize::from(*k)) else { continue };
            if *value != 0 {
                out.line(&format!("{} {} {value}", names.get(l as u32), names.get(r as u32)))?;
            }
        }
    }
    Ok(())
}
