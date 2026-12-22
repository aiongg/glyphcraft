//! The `avar` table as a designspace snippet (M12.76; row `dump`, view `avar=designspace`).
//! Oracle: fontTools `varLib.avar.unbuild`.
//!
//! Ported from fontTools 4.66 `varLib/avar/unbuild.py` (MIT, Copyright (c) 2017 Just van Rossum,
//! Behdad Esfahbod and the fontTools authors; see `NOTICE`): `unbuild`. The mappings come from
//! [`glyphcraft_decompile::cross_axis`], which opening a font reads them with too.
//!
//! - Each axis prints its `fvar` range and, unless its segment map is empty or the identity, the
//!   map in user coordinates, sorted by input.
//! - With `avar` version 2, the input locations are the peaks and corners of the variation
//!   store's regions; the ones the variation model does not need are pruned, and each kept
//!   location prints the axes the store moves (unrounded deltas) as a cross-axis mapping. The
//!   mapping at the default location is left out when it moves nothing.
//! - Numbers print as integers when whole, otherwise as Python writes floats.

use std::fmt::Write as _;

use glyphcraft_decompile::cross_axis::{self, CrossAxisError, Location};
use read_fonts::tables::fvar::Fvar;
use read_fonts::{FontData, FontRead};

use super::{FvarAxis, denormalize_value, fvar_axes, read_avar};
use crate::sfnt::{SfntFont, tag_str};
use crate::{Result, TablesError};

/// The font's `avar` table (or its `fvar` axes alone) as designspace XML.
pub fn avar_designspace(font: &SfntFont) -> Result<String> {
    let axes = fvar_axes(font)?;
    let names = axis_names(font, &axes)?;
    let (segments, mappings) = mappings(font, &axes)?;
    let mut out = String::new();
    let mut line = |s: &str| {
        out.push_str(s);
        out.push('\n');
    };
    line("<?xml version='1.0' encoding='UTF-8'?>");
    line("<designspace format=\"5.1\">");
    line("  <axes>");
    for (i, axis) in axes.iter().enumerate() {
        let name = names.get(i).map_or("", String::as_str);
        let map = segments.iter().find(|(a, _)| *a == i).map(|(_, m)| m);
        let closing = if map.is_some() { ">" } else { "/>" };
        line(&format!(
            "    <axis tag=\"{}\" name=\"{name}\" minimum=\"{}\" maximum=\"{}\" default=\"{}\"{closing}",
            escape_attr(&tag_str(axis.tag)),
            num(axis.minimum),
            num(axis.maximum),
            num(axis.default)
        ));
        if let Some(map) = map {
            for (k, v) in map {
                line(&format!("      <map input=\"{}\" output=\"{}\"/>", num(*k), num(*v)));
            }
            line("    </axis>");
        }
    }
    if !mappings.is_empty() {
        line("    <mappings>");
        for (input, output) in &mappings {
            line("      <mapping>");
            for (element, location) in [("input", input), ("output", output)] {
                line(&format!("        <{element}>"));
                // fontTools sorts the dimensions by axis tag.
                let mut dims: Vec<(String, usize, f64)> =
                    location.iter().map(|&(i, v)| (axes.get(i).map(|a| tag_str(a.tag)).unwrap_or_default(), i, v)).collect();
                dims.sort_by(|a, b| a.0.cmp(&b.0));
                for (_, i, v) in dims {
                    let name = names.get(i).map_or("", String::as_str);
                    line(&format!("          <dimension name=\"{name}\" xvalue=\"{}\"/>", num(v)));
                }
                line(&format!("        </{element}>"));
            }
            line("      </mapping>");
        }
        line("    </mappings>");
    }
    line("  </axes>");
    line("</designspace>");
    Ok(out)
}

/// Each axis's name as `getDebugName` gives it, or its tag; escaped for an attribute.
fn axis_names(font: &SfntFont, axes: &[FvarAxis]) -> Result<Vec<String>> {
    let data = font.get(*b"fvar").ok_or_else(|| TablesError::MissingTable("fvar".into()))?;
    let fvar = Fvar::read(FontData::new(data)).map_err(|e| TablesError::invalid(format!("the fvar table cannot be read: {e}")))?;
    let records = fvar.axes().map_err(|e| TablesError::invalid(format!("the fvar axes cannot be read: {e}")))?;
    let name_table = font.get(*b"name");
    Ok(axes
        .iter()
        .zip(records)
        .map(|(axis, record)| {
            let name = name_table
                .and_then(|data| crate::ttx::otdata::debug_name(data, i64::from(record.axis_name_id().to_u16())))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| tag_str(axis.tag));
            escape_attr(&name)
        })
        .collect())
}

/// The segment maps that change something, by axis index, in user coordinates and sorted by
/// input; and the version 2 cross-axis mappings, in user coordinates.
#[allow(clippy::type_complexity)]
fn mappings(font: &SfntFont, axes: &[FvarAxis]) -> Result<(Vec<(usize, Vec<(f64, f64)>)>, Vec<(Location, Location)>)> {
    let Some(avar) = read_avar(font, axes)? else { return Ok((Vec::new(), Vec::new())) };
    let identity = [(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)];
    let mut segments = Vec::new();
    for (i, seg) in avar.segments.iter().enumerate() {
        if seg.is_empty() || (seg.len() == identity.len() && identity.iter().all(|p| seg.contains(p))) {
            continue;
        }
        let Some(axis) = axes.get(i) else { continue };
        let mut map: Vec<(f64, f64)> = Vec::with_capacity(seg.len());
        for &(k, v) in seg {
            let (k, v) = (denormalize_value(k, axis), denormalize_value(v, axis));
            // A dictionary keeps the last value of a repeated key.
            match map.iter_mut().find(|(mk, _)| *mk == k) {
                Some(slot) => slot.1 = v,
                None => map.push((k, v)),
            }
        }
        map.sort_by(|a, b| a.0.total_cmp(&b.0));
        segments.push((i, map));
    }
    // Version 1 has no variation store, whatever follows its segment maps.
    let mappings = if avar.major >= 2 {
        cross_axis::read(&avar.table, axes.len())
            .map_err(|e| match e {
                CrossAxisError::TooLarge { what, limit } => TablesError::TooLarge { what, limit },
                CrossAxisError::Invalid(message) => TablesError::invalid(message),
            })?
            .mappings
    } else {
        Vec::new()
    };
    let user = |loc: &Location| -> Location { loc.iter().map(|&(a, v)| (a, axes.get(a).map_or(v, |axis| denormalize_value(v, axis)))).collect() };
    let mappings = mappings.iter().map(|m| (user(&m.input), user(&m.output))).collect();
    Ok((segments, mappings))
}

/// A number as `unbuild` prints it: an integer when whole, otherwise as Python writes a float.
fn num(v: f64) -> String {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 1e15 {
        let mut s = String::new();
        let _ = write!(s, "{}", v as i64);
        s
    } else {
        crate::ttx::py_float(v)
    }
}

/// fontTools' `escapeattr`.
fn escape_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#13;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}
