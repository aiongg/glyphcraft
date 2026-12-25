//! `textPreview.waterfall`: one line of text laid out at each of a list of sizes (rows `textPreview.waterfall`,
//! `view.previewWaterfall`).
//!
//! A line stands at the master or the instance shown and is shaped through its full preview font, as Text Preview
//! shapes. With an optical-size axis each line stands where the font draws text of its size: the size in points, kept
//! within the axis range and mapped to the axis's internal scale, takes the place of the shown style's value on that
//! axis. There the outlines and widths are interpolated, while the substitutions, the kerning and the mark positions
//! are the shown style's, whose font is compiled once and not once per size.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_fontinfo::target;
use glyphcraft_model::{AxisRange, Font, axes};
use glyphcraft_spacing::kerning::KernIndex;
use glyphcraft_textlayout::preview::{self, Drawn};
use glyphcraft_textlayout::{Charmap, Direction, Item, LENGTH_RANGE, Layout, Options, Text, shape_line};
use serde_json::{Value, json};

use super::preview_line::{Place, direction, location_object, place, text_of, view_at};
use super::text_preview::{At, SIZE_RANGE, at, direction_name, drawn_entry, missing_glyphs};
use super::*;
use crate::interp_cache::MAX_VIEW_GLYPHS;
use crate::params::Params;
use crate::prelude::*;

/// The sizes of a waterfall that names none, in points.
const DEFAULT_SIZES: [f64; 15] = [72.0, 64.0, 48.0, 36.0, 30.0, 24.0, 18.0, 14.0, 12.0, 10.0, 9.0, 8.0, 6.0, 5.0, 4.0];
/// Most sizes.
const MAX_SIZES: usize = 32;
/// Most items a line holds; a longer source shows its first ones.
const MAX_ITEMS: usize = 500;
/// The optical-size axis.
const OPTICAL_SIZE: &str = "opsz";

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "textPreview.waterfall",
        "Text Preview Waterfall",
        [],
        None,
        "{text?: string | glyphs?: [names] (one of them; line breaks and other control characters are left out, and after 500 characters or glyphs the rest), sizes?: [points] (at most 32, each 4 to 1000; default 72, 64, 48, 36, 30, 24, 18, 14, 12, 10, 9, 8, 6, 5, 4), useOpticalSize?: bool (default true), master?: id or name | instance?: name or index (default: the first master), direction?: \"ltr\" | \"rtl\" (default: the first letter's)} one line of text at each size, shaped through the master's or instance's preview font. With an optical-size axis (`opsz`) and useOpticalSize each line stands at the location of the master or instance shown with its size on that axis, within the axis range: outlines and widths are interpolated there, substitutions, kerning and marks are those of the master or instance shown. Glyphs are listed as `textPreview.layout` lists them, in font units; draw them from `font.glyphOutlines` at the line's location and times its scale → {unitsPerEm, direction, master, instance, opticalSize: bool (the lines follow the axis), cut: bool (the text was longer), message (why the text is not shaped), warnings, lines: [{size, opticalSize: axis value | null, location: {axis tag: internal value}, scale, length, lineHeight, ascender, shaped, glyphs: [{name | char, source, item, x, y, advance, center?}]}]}",
        has_doc,
        waterfall
    )]
}

fn sizes(p: &Params) -> Result<Vec<f64>> {
    let Some(list) = p.opt_array("sizes")? else { return Ok(DEFAULT_SIZES.to_vec()) };
    if list.is_empty() || list.len() > MAX_SIZES {
        return Err(p.bad(format!("`sizes` holds 1 to {MAX_SIZES} sizes")));
    }
    let size = |v: &Value| v.as_f64().filter(|v| SIZE_RANGE.contains(v)).ok_or_else(|| p.bad("each of `sizes` must lie from 4 to 1000 points"));
    list.iter().map(size).collect()
}

/// The items of the line, and whether some were cut.
fn items(p: &Params, font: &Font) -> Result<(Vec<Item>, bool)> {
    let mut out: Vec<Item> = match (p.opt_str("text")?, p.opt_strings("glyphs")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `text` or `glyphs`, not both")),
        (Some(text), None) => {
            let map = Charmap::new(font);
            text.chars().filter(|c| !c.is_control()).take(MAX_ITEMS + 1).map(|c| map.item(c)).collect()
        }
        (None, Some(names)) => {
            if let Some(name) = names.iter().find(|n| font.glyph(n).is_none()) {
                return Err(p.bad(format!("there is no glyph `{}`", name.chars().take(100).collect::<String>())));
            }
            names.into_iter().take(MAX_ITEMS + 1).map(Item::glyph).collect()
        }
        (None, None) => Vec::new(),
    };
    if out.is_empty() {
        return Err(p.bad("give `text` or `glyphs` with something to show"));
    }
    let cut = out.len() > MAX_ITEMS;
    out.truncate(MAX_ITEMS);
    Ok((out, cut))
}

/// The line laid out at one place.
struct Laid {
    layout: Layout,
    drawn: Vec<Drawn>,
    length: f64,
    shaped: bool,
    error: Option<String>,
}

fn lay(p: &Params, at: &At, text: &Text, direction: Direction, index: Option<&KernIndex>) -> Result<Laid> {
    let options = Options { direction, line_width: *LENGTH_RANGE.end(), index, single_line: true, bidi: true, ..Options::default() };
    let layout = glyphcraft_textlayout::layout(&at.view, &at.master, text, &options).map_err(|e| p.bad(e.to_string()))?;
    let mut shaped = HashMap::new();
    if let Some(shaper) = at.shaper.as_deref()
        && let Some(line) = shape_line(&at.view, &at.master, text, &layout, 0, shaper)
    {
        shaped.insert(0usize, Arc::new(line));
    }
    let mut drawn = Vec::new();
    preview::drawn(text, &layout, &shaped, 0..layout.lines.len(), usize::MAX, &mut drawn);
    let line = shaped.get(&0);
    let length = line.map(|l| l.length).or_else(|| layout.lines.first().map(|l| l.length)).filter(|l| l.is_finite()).unwrap_or(0.0);
    let error = line.and_then(|l| l.error.clone());
    Ok(Laid { shaped: line.is_some(), layout, drawn, length, error })
}

/// Where the lines stand on the optical-size axis: the axis, its range in points, and its map from points to internal
/// values.
struct Optical {
    axis: usize,
    range: AxisRange,
    mapping: axes::Mapping,
}

impl Optical {
    fn of(font: &Font) -> Option<Optical> {
        let axis = font.axes.iter().position(|a| a.tag.trim_end() == OPTICAL_SIZE)?;
        Some(Optical { axis, range: axes::range(font, axis), mapping: axes::mapping(font, axis) })
    }

    /// The axis value for text of `size` points.
    fn value(&self, size: f64) -> f64 {
        size.min(self.range.maximum).max(self.range.minimum)
    }

    /// `home` with the axis at `value`; `None` when it stands there already.
    fn location(&self, home: &[f64], value: f64) -> Option<Vec<f64>> {
        let internal = self.mapping.to_design(value);
        let mut out = home.to_vec();
        let slot = out.get_mut(self.axis)?;
        if !internal.is_finite() || (*slot - internal).abs() < 1e-9 {
            return None;
        }
        *slot = internal;
        Some(out)
    }
}

/// The glyphs of the line that `at` cannot show, in the order of the text.
fn left_out(items: &[Item], at: &At) -> Vec<String> {
    let mut seen = HashSet::new();
    let names = items.iter().filter_map(|i| if let Item::Glyph { name, .. } = i { Some(&**name) } else { None });
    names.filter(|n| seen.insert(*n) && at.view.glyph(n).and_then(|g| g.layer(&at.master)).is_none()).map(str::to_string).collect()
}

fn waterfall(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("textPreview.waterfall", v)?;
    let font = Arc::clone(&s.doc()?.font);
    if p.get("location").is_some() {
        return Err(p.bad("a waterfall shows a `master` or an `instance`; the optical-size axis is the only one it moves along"));
    }
    let sizes = sizes(&p)?;
    let optical = if p.bool_or("useOpticalSize", true)? { Optical::of(&font) } else { None };
    let (items, cut) = items(&p, &font)?;
    let direction = direction(&p, &font, &items)?;
    let shown = place(&p, &font)?;
    let values: Cow<'_, [f64]> = match &shown {
        Place::Master(id) => font.masters.iter().find(|m| m.id == *id).map(|m| m.location.in_order(&font.axes)).unwrap_or_default(),
        Place::Instance(i) => font.instances.get(*i).map(|i| i.location.in_order(&font.axes)).unwrap_or_default(),
        Place::Location(values) => Cow::Borrowed(values),
    };
    let home: Vec<f64> = (0..font.axes.len()).map(|i| axes::design_value(&values, i)).collect();
    let text = text_of(&p, items.clone())?;

    // The shown style's line. Its glyphs, the ones shaping made included, are what the other lines' views hold.
    let mut seen = HashSet::new();
    let typed = items.iter().filter_map(|i| if let Item::Glyph { name, .. } = i { Some(name.to_string()) } else { None });
    let mut names: Vec<String> = typed.filter(|n| seen.insert(n.clone())).collect();
    let mut style = at(s, &p, &shown, &names, false, None)?;
    let index = if matches!(shown, Place::Master(_)) { Some(s.kern_index()?) } else { None };
    let mut line = lay(&p, &style, &text, direction, index.as_deref())?;
    let interpolated = matches!(shown, Place::Instance(_));
    if interpolated {
        let more = missing_glyphs(&line.drawn, &style.view, &font);
        if !more.is_empty() && names.len().saturating_add(more.len()) <= MAX_VIEW_GLYPHS {
            names.extend(more);
            style = at(s, &p, &shown, &names, false, None)?;
            line = lay(&p, &style, &text, direction, None)?;
        }
    }
    for d in &line.drawn {
        if let preview::Source::Glyph(name) = &d.source
            && names.len() < MAX_VIEW_GLYPHS
            && !names.iter().any(|n| **n == **name)
        {
            names.push(name.to_string());
        }
    }

    let upm = f64::from(font.units_per_em.max(1));
    let mut warnings: Vec<String> = Vec::new();
    let mut warn = |at: &At, place: &str| {
        let glyphs = left_out(&items, at);
        if !glyphs.is_empty() {
            warnings.push(format!("left out {place}, where they have no outline: {}", glyphs.join(", ")));
        }
    };
    warn(&style, "in the master or instance shown");
    let mut message = style.message.clone().or_else(|| line.error.clone());

    let mut lines = Vec::with_capacity(sizes.len());
    for size in &sizes {
        crate::work::check()?;
        let value = optical.as_ref().map(|o| o.value(*size));
        let moved = optical.as_ref().zip(value).and_then(|(o, value)| o.location(&home, value));
        let there = match &moved {
            None => None,
            Some(location) => {
                let (view, master) = view_at(s, &p, &Place::Location(location.clone()), &names, false)?;
                let there = At { view, master, shaper: style.shaper.clone(), message: None };
                warn(&there, &format!("at {size} points"));
                let laid = lay(&p, &there, &text, direction, None)?;
                message = message.or_else(|| laid.error.clone());
                Some(laid)
            }
        };
        let laid = there.as_ref().unwrap_or(&line);
        let glyphs: Vec<Value> = laid.drawn.iter().map(|d| drawn_entry(d, direction, upm)).collect();
        lines.push(json!({
            "size": size,
            "opticalSize": value,
            "location": location_object(&font, moved.as_deref().unwrap_or(&home)),
            "scale": size / upm,
            "length": laid.length,
            "lineHeight": laid.layout.line_height,
            "ascender": laid.layout.ascender,
            "shaped": laid.shaped,
            "glyphs": glyphs,
        }));
    }
    let (master, instance) = match &shown {
        Place::Master(id) => (json!(id), Value::Null),
        Place::Instance(i) => (Value::Null, json!(font.instances.get(*i).map(target::instance_name).unwrap_or_default())),
        Place::Location(_) => (Value::Null, Value::Null),
    };
    Ok(json!({
        "unitsPerEm": upm,
        "direction": direction_name(direction),
        "master": master,
        "instance": instance,
        "opticalSize": optical.is_some(),
        "cut": cut,
        "message": message,
        "warnings": warnings,
        "lines": lines,
    }))
}
