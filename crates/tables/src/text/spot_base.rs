//! The `BASE` listings: `list` (spot `-t BASE=4`, the stored structure) and `friendly`
//! (`=5`, one line of baseline values per script under the baseline tags). Ported from AFDKO
//! `c/spot/BASE.c` and the device table writer of `tto.c` (Apache-2.0, Copyright 2014 Adobe
//! Systems Incorporated).
//!
//! Where spot follows a null offset or a coordinate of an unknown format and crashes, the
//! listing leaves that coordinate out.

use super::Out;
use super::spot::{header, tag_at, u16_at, u32_at};
use crate::{Result, TablesError};

/// Most records the listing visits.
const MAX_BASE_STEPS: usize = 1 << 22;

const W: &str = "BASE";

struct State {
    steps: usize,
    /// `friendly`: how many baseline tags the last tag list had (spot keeps it from one axis to
    /// the next), the value each tag had in the previous script, and the column printed next.
    tags: usize,
    previous: Vec<i32>,
    column: usize,
    default: usize,
    differs: bool,
}

impl State {
    fn spend(&mut self, n: usize) -> Result<()> {
        self.steps = self.steps.checked_sub(n).ok_or(TablesError::TooLarge { what: "the records of the 'BASE' listing", limit: MAX_BASE_STEPS })?;
        Ok(())
    }
}

/// spot `-t BASE=4` or `=5`.
pub(super) fn base(d: &[u8], level: u8, offset: u32, out: &mut Out) -> Result<()> {
    // Every part of spot's BASE dump prints at level 4 or 5; below that it prints nothing.
    if level < 4 {
        return Ok(());
    }
    let mut st = State { steps: MAX_BASE_STEPS, tags: 0, previous: Vec::new(), column: 0, default: 0, differs: false };
    let horiz = u16_at(d, 4, W)?;
    let vert = u16_at(d, 6, W)?;
    if level == 4 {
        out.line(&header("BASE", offset))?;
        let v = u32_at(d, 0, W)?;
        out.line(&format!("Version  ={}.{} ({v:08x})", v >> 16, (v >> 12) & 0xF))?;
        out.line(&format!("HorizAxis={horiz:04x}"))?;
        out.line(&format!("VertAxis ={vert:04x}"))?;
    }
    axis(d, horiz, "horiz", level, &mut st, out)?;
    axis(d, vert, "vert", level, &mut st, out)
}

fn axis(d: &[u8], at: u16, kind: &str, level: u8, st: &mut State, out: &mut Out) -> Result<()> {
    if at == 0 {
        return Ok(());
    }
    let a = usize::from(at);
    let tag_list = u16_at(d, a, W)?;
    let script_list = u16_at(d, a + 2, W)?;
    if level == 4 {
        out.line(&format!("--- Axis ({at:04x}) [{kind}]"))?;
        out.line(&format!("BaseTagList   ={tag_list:04x}"))?;
        out.line(&format!("BaseScriptList={script_list:04x}"))?;
    } else {
        out.push(&format!("{kind}Axis.BaseTagList            "))?;
    }
    if tag_list != 0 {
        let t = a + usize::from(tag_list);
        let n = usize::from(u16_at(d, t, W)?);
        st.spend(n.saturating_add(1))?;
        let tags = (0..n).map(|i| tag_at(d, t + 2 + 4 * i, W)).collect::<Result<Vec<_>>>()?;
        if level == 4 {
            out.line(&format!("--- BaseTagList ({tag_list:04x})"))?;
            out.line(&format!("BaseTagCount={n}"))?;
            if n != 0 {
                out.line("--- BaselineTag[index]=tag")?;
                for (i, tag) in tags.iter().enumerate() {
                    out.push(&format!("[{i}]={tag} "))?;
                }
                out.line("")?;
            }
        } else if n != 0 {
            st.tags = n;
            for tag in &tags {
                out.push(&format!("{tag}     "))?;
            }
            out.line("")?;
        }
    }
    if level == 5 {
        out.push(if kind == "vert" { "vertAxis.BaseScriptList  " } else { "horizAxis.BaseScriptList " })?;
    }
    // spot reads the script list even when its offset is 0.
    let s = a + usize::from(script_list);
    let n = usize::from(u16_at(d, s, W)?);
    st.spend(n.saturating_add(1))?;
    let mut records = Vec::with_capacity(n);
    for i in 0..n {
        records.push((tag_at(d, s + 2 + 6 * i, W)?, u16_at(d, s + 6 + 6 * i, W)?));
    }
    if level == 4 {
        out.line(&format!("--- BaseScriptList ({script_list:04x})"))?;
        out.line(&format!("BaseScriptCount={n}"))?;
        out.line("--- BaseScriptRecord[index]={BaseScriptTag,BaseScript}")?;
        for (i, (tag, off)) in records.iter().enumerate() {
            out.push(&format!("[{i}]={{{tag},{off:04x}}} "))?;
        }
        out.line("")?;
        for (tag, off) in &records {
            script(d, s + usize::from(*off), *off, tag, level, st, out)?;
        }
    } else {
        st.previous = vec![-1; st.tags];
        for (i, (tag, off)) in records.iter().enumerate() {
            if i > 0 {
                out.push(".                        ")?;
            }
            out.push(&format!("{tag} "))?;
            script(d, s + usize::from(*off), *off, tag, level, st, out)?;
            out.line("")?;
        }
        out.line("")?;
    }
    Ok(())
}

fn script(d: &[u8], at: usize, off: u16, tag: &str, level: u8, st: &mut State, out: &mut Out) -> Result<()> {
    let values = u16_at(d, at, W)?;
    let default_min_max = u16_at(d, at + 2, W)?;
    let n = usize::from(u16_at(d, at + 4, W)?);
    st.spend(n.saturating_add(1))?;
    let mut langs = Vec::with_capacity(n);
    for i in 0..n {
        langs.push((tag_at(d, at + 6 + 6 * i, W)?, u16_at(d, at + 10 + 6 * i, W)?));
    }
    if level == 5 {
        if values == 0 {
            out.line("spot [WARNING]: no baseline values found in script.")?;
        }
        base_values(d, at, values, level, st, out)?;
        if n != 0 {
            out.line("spot [WARNING]: BaseLangSysCount dump not supported.")?;
        }
        return Ok(());
    }
    out.line(&format!("--- BaseScript ({off:04x}) [{tag}]"))?;
    out.line(&format!("BaseValues      ={values:04x}"))?;
    out.line(&format!("DefaultMinMax   ={default_min_max:04x}"))?;
    out.line(&format!("BaseLangSysCount={n}"))?;
    if n != 0 {
        out.line("--- BaseLangSysRecord[index]={BaseLangSysTag,MinMax}")?;
        for (i, (tag, m)) in langs.iter().enumerate() {
            out.push(&format!("[{i}]={{{tag},{m:04x}}} "))?;
        }
        out.line("")?;
    }
    base_values(d, at, values, level, st, out)?;
    min_max(d, at, default_min_max, st, out)?;
    for (_, m) in &langs {
        min_max(d, at, *m, st, out)?;
    }
    Ok(())
}

fn base_values(d: &[u8], parent: usize, off: u16, level: u8, st: &mut State, out: &mut Out) -> Result<()> {
    if off == 0 {
        return Ok(());
    }
    let at = parent + usize::from(off);
    let default = u16_at(d, at, W)?;
    let n = usize::from(u16_at(d, at + 2, W)?);
    st.spend(n.saturating_add(1))?;
    let coords = (0..n).map(|i| u16_at(d, at + 4 + 2 * i, W)).collect::<Result<Vec<_>>>()?;
    if level == 4 {
        out.line(&format!("--- BaseValues ({off:04x})"))?;
        out.line(&format!("DefaultIndex  ={default}"))?;
        out.line(&format!("BaseCoordCount={n}"))?;
        out.line("--- BaseCoord[index]=offset")?;
        for (i, c) in coords.iter().enumerate() {
            out.push(&format!("[{i}]={c:04x} "))?;
        }
        out.line("")?;
        for c in &coords {
            coord(d, at, *c, level, st, out)?;
        }
        return Ok(());
    }
    st.default = usize::from(default);
    st.column = 0;
    st.differs = false;
    for c in &coords {
        coord(d, at, *c, level, st, out)?;
    }
    if st.differs {
        out.line("\nspot [WARNING]: value of baseline differs by script")?;
    }
    st.differs = false;
    Ok(())
}

fn min_max(d: &[u8], parent: usize, off: u16, st: &mut State, out: &mut Out) -> Result<()> {
    if off == 0 {
        return Ok(());
    }
    let at = parent + usize::from(off);
    let (min, max) = (u16_at(d, at, W)?, u16_at(d, at + 2, W)?);
    let n = usize::from(u16_at(d, at + 4, W)?);
    st.spend(n.saturating_add(1))?;
    let mut records = Vec::with_capacity(n);
    for i in 0..n {
        let r = at + 6 + 8 * i;
        records.push((tag_at(d, r, W)?, u16_at(d, r + 4, W)?, u16_at(d, r + 6, W)?));
    }
    out.line(&format!("--- MinMax ({off:04x})"))?;
    out.line(&format!("MinCoord       ={min:04x}"))?;
    out.line(&format!("MaxCoord       ={max:04x}"))?;
    out.line(&format!("FeatMinMaxCount={n}"))?;
    if n != 0 {
        out.line("--- FeatMinMaxRecord[index]={FeatureTableTag,MinCoord,MaxCoord}")?;
        for (i, (tag, lo, hi)) in records.iter().enumerate() {
            out.push(&format!("[{i}]={{{tag},{lo:04x},{hi:04x}}} "))?;
        }
        out.line("")?;
    }
    coord(d, at, min, 4, st, out)?;
    coord(d, at, max, 4, st, out)?;
    for (_, lo, hi) in &records {
        coord(d, at, *lo, 4, st, out)?;
        coord(d, at, *hi, 4, st, out)?;
    }
    Ok(())
}

fn coord(d: &[u8], parent: usize, off: u16, level: u8, st: &mut State, out: &mut Out) -> Result<()> {
    if off == 0 {
        return Ok(());
    }
    st.spend(1)?;
    let at = parent + usize::from(off);
    let format = u16_at(d, at, W)?;
    if !(1..=4).contains(&format) {
        return Ok(());
    }
    let value = u16_at(d, at + 2, W)? as i16;
    if level == 5 {
        if format != 1 {
            return out.line("\nspot [WARNING]: unsupported BaseCoordFormat");
        }
        if st.column >= st.tags {
            return out.line("\nspot [WARNING]: nCoords not same as nTags");
        }
        if st.column == st.default {
            out.push(&format!("<{value:6}> "))?;
        } else {
            out.push(&format!(" {value:6}  "))?;
        }
        if let Some(prev) = st.previous.get_mut(st.column) {
            if *prev == -1 {
                *prev = i32::from(value);
            } else if *prev != i32::from(value) {
                st.differs = true;
                *prev = i32::from(value);
            }
        }
        st.column += 1;
        return Ok(());
    }
    out.line(&format!("--- BaseCoord ({off:04x})"))?;
    out.line(&format!("BaseCoordFormat={format}"))?;
    match format {
        4 => out.line(&format!("IdBaseCoord     ={}", u16_at(d, at + 2, W)?))?,
        _ => out.line(&format!("Coordinate     ={value}"))?,
    }
    match format {
        2 => {
            out.line(&format!("ReferenceGlyph ={}", u16_at(d, at + 4, W)?))?;
            out.line(&format!("BaseCoordPoint ={}", u16_at(d, at + 6, W)?))?;
        }
        3 => {
            let dev = u16_at(d, at + 4, W)?;
            device(d, at + usize::from(dev), dev, st, out)?;
        }
        _ => {}
    }
    Ok(())
}

/// spot's level-4 device table: sizes, format and the packed delta words.
fn device(d: &[u8], at: usize, off: u16, st: &mut State, out: &mut Out) -> Result<()> {
    let (start, end, format) = (u16_at(d, at, W)?, u16_at(d, at + 2, W)?, u16_at(d, at + 4, W)?);
    out.line(&format!("--- DeviceTable ({off:04x})"))?;
    out.line(&format!("StartSize  ={start}"))?;
    out.line(&format!("EndSize    ={end}"))?;
    out.line(&format!("DeltaFormat={format}"))?;
    // Formats past 3 (a variation index) have no delta words.
    let sizes = i64::from(end) - i64::from(start) + 1;
    let words = if (1..=3).contains(&format) && sizes > 0 { (sizes * (1 << format) + 15) / 16 } else { 0 };
    let words = usize::try_from(words).unwrap_or(0);
    st.spend(words)?;
    out.line("--- DeltaValue[index]=value")?;
    for i in 0..words {
        out.push(&format!("[{i}]={:04x} ", u16_at(d, at + 6 + 2 * i, W)?))?;
    }
    out.line("")
}
