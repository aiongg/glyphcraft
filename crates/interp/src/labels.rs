//! The names special layers are shown with in the Layers palette and elsewhere (M9.16; the
//! palette that shows them is M9.21's).
//!
//! Rows: `intermediateLayer.braceLabel`, `alternateLayer.bracketLabel`,
//! `alternateLayer.axisAbbreviations`.
//!
//! Contract: pure text functions of the font and a layer. An intermediate layer reads
//! `{coordinate, …}`, an alternate layer `[range …]` with each axis abbreviated, a layer that is
//! both shows both ([`special_label`]). Non-special layers have no label.
//!
//! - Brace label: one value per font axis, in axis order, joined by `, `. An empty coordinate
//!   shows the value it inherits from the layer's master (a guess on
//!   `intermediateLayer.braceLabel`).
//! - Bracket label: one entry per axis that has a bound, joined by `, `: `90‹wg` for a minimum,
//!   `wg‹140` for a maximum (a guess: the handbook shows no maximum alone), `25‹wd‹50` for both.
//!   An alternate layer without any bound is `[]`.
//! - Numbers are written in their shortest form, rounded to three decimals: `90`, `90.5`.

use glyphcraft_model::axes::{Mapping, mapping};
use glyphcraft_model::{Axis, AxisRule, Font, Layer};

/// The intermediate-layer label of `layer` (`{400}`, `{400, 100}`); `None` when it is not an
/// intermediate layer.
pub fn brace_label(font: &Font, layer: &Layer) -> Option<String> {
    brace(font, layer, &[])
}

/// [`brace_label`] through the map of each axis; an axis without one keeps its design values.
fn brace(font: &Font, layer: &Layer, maps: &[Mapping]) -> Option<String> {
    let coords = layer.info.attrs.coordinates.in_order(&font.axes);
    if coords.is_empty() {
        return None;
    }
    let master = font.masters.iter().find(|m| m.id == layer.master);
    // Without axes there is nothing to inherit from: show what the layer stores.
    let count = if font.axes.is_empty() { coords.len() } else { font.axes.len() };
    let parts: Vec<String> = (0..count)
        .map(|i| {
            let at = coords.get(i).copied().flatten().or_else(|| master.map(|m| m.location.design(&font.axes, i)));
            at.map(|v| number(maps.get(i).map_or(v, |map| map.to_user(v)))).unwrap_or_default()
        })
        .collect();
    Some(format!("{{{}}}", parts.join(", ")))
}

/// Whether the ranges `a` and `b` share places while neither lies within the other. A bound they only touch at is none.
pub fn partly_overlap(a: &[AxisRule], b: &[AxisRule]) -> bool {
    let ends = |r: &AxisRule| (r.min.unwrap_or(f64::NEG_INFINITY), r.max.unwrap_or(f64::INFINITY));
    let pairs = || a.iter().map(ends).zip(b.iter().map(ends));
    let shares = pairs().all(|((lo, hi), (from, to))| lo.max(from) < hi.min(to));
    let within = pairs().all(|((lo, hi), (from, to))| lo >= from && hi <= to);
    let around = pairs().all(|((lo, hi), (from, to))| lo <= from && hi >= to);
    shares && !within && !around
}

/// The alternate-layer label of `layer` (`[600‹wg]`); `None` when it is not an alternate layer.
pub fn bracket_label(font: &Font, layer: &Layer) -> Option<String> {
    bracket(font, layer, &[])
}

/// [`bracket_label`] through the maps, as [`brace`].
fn bracket(font: &Font, layer: &Layer, maps: &[Mapping]) -> Option<String> {
    let rules = layer.info.attrs.axis_rules.in_order(&font.axes);
    if rules.is_empty() {
        return None;
    }
    let parts: Vec<String> = rules
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            let abbr = font.axes.get(i).map_or_else(|| format!("axis{}", i.saturating_add(1)), axis_abbreviation);
            let ends = match maps.get(i) {
                Some(map) if map.falls() => (r.max.map(|v| map.to_user(v)), r.min.map(|v| map.to_user(v))),
                Some(map) => (r.min.map(|v| map.to_user(v)), r.max.map(|v| map.to_user(v))),
                None => (r.min, r.max),
            };
            match ends {
                (Some(lo), Some(hi)) => Some(format!("{}‹{abbr}‹{}", number(lo), number(hi))),
                (Some(lo), None) => Some(format!("{}‹{abbr}", number(lo))),
                (None, Some(hi)) => Some(format!("{abbr}‹{}", number(hi))),
                (None, None) => None,
            }
        })
        .collect();
    Some(format!("[{}]", parts.join(", ")))
}

/// The whole label of a special layer: the bracket part, then the brace part, separated by a
/// space when the layer is both (`[90‹wg] {400}`); `None` for a layer that is neither.
pub fn special_label(font: &Font, layer: &Layer) -> Option<String> {
    special(font, layer, &[])
}

fn special(font: &Font, layer: &Layer, maps: &[Mapping]) -> Option<String> {
    match (bracket(font, layer, maps), brace(font, layer, maps)) {
        (Some(a), Some(b)) => Some(format!("{a} {b}")),
        (a, b) => a.or(b),
    }
}

/// What `layer` is called in a message: its master's name, with the label of a special layer (`Light`, `Light {400}`).
pub fn layer_title(font: &Font, layer: &Layer) -> String {
    title(font, layer, &[])
}

/// [`layer_title`] with the values people see on the axes ([`mapping`]) in place of the design values.
pub fn layer_title_as_seen(font: &Font, layer: &Layer) -> String {
    let maps: Vec<Mapping> = (0..font.axes.len()).map(|i| mapping(font, i)).collect();
    title(font, layer, &maps)
}

fn title(font: &Font, layer: &Layer, maps: &[Mapping]) -> String {
    let master = font.masters.iter().find(|m| m.id == layer.master).map_or(layer.master.as_str(), |m| font.master_label(m));
    match special(font, layer, maps) {
        Some(label) => format!("{master} {label}"),
        None => master.to_string(),
    }
}

/// The short form of `axis` used in alternate-layer labels.
pub fn axis_abbreviation(axis: &Axis) -> String {
    match axis.tag.as_str() {
        "ital" => "it",
        "opsz" => "oz",
        "slnt" => "sl",
        "wdth" => "wd",
        "wght" => "wg",
        other => other,
    }
    .to_string()
}

/// `v` in its shortest form, rounded to three decimals; `?` for a value that is not finite.
fn number(v: f64) -> String {
    if !v.is_finite() {
        return "?".to_string();
    }
    let r = (v * 1000.0).round() / 1000.0;
    // −0 reads as 0.
    format!("{}", if r == 0.0 { 0.0 } else { r })
}
