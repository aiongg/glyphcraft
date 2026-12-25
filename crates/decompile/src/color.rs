//! Colour tables of a compiled font read back into the model (`color.open.compiledColorTables`).
//!
//! - `CPAL` becomes the font's `Color Palettes` parameter (lists of 0–255 integer lists), every
//!   palette in table order. A version 1 table whose palette types, palette labels or palette
//!   entry labels say something gives the version 4 dictionary instead: type bit 0 becomes the
//!   `light` background style, bit 1 `dark`, and each label's English name (else its first)
//!   the palette's `name` or the row's entry in `names`.
//! - `COLR` version 0 records become palette layers: one layer per record, bottom first, with the
//!   outline of the record's layer glyph and its palette entry (65,535 is the text colour).
//! - A `COLR` version 1 glyph whose paints are all solid palette colours at full opacity becomes
//!   palette layers in the same way. Any other version 1 glyph becomes one full-colour layer, one
//!   group of paths per layer glyph, filled with a palette colour or a linear, radial or conic
//!   gradient whose geometry is stored as fractions of the group's bounding box. Colours stay
//!   palette references, so the palettes keep every row.
//! - Transformations (`PaintTransform`, `PaintTranslate`, `PaintScale`, `PaintRotate`,
//!   `PaintSkew` and their variable forms, read at the default location) are applied: around a
//!   `PaintGlyph` they move the copied outline and its fill, between a `PaintGlyph` and its brush
//!   the fill only. A linear gradient maps exactly under any transformation, a sweep gradient
//!   only under a similarity (turns, mirrors, uniform scales and moves).
//! - A radial gradient's circles, drawn through any transformation, are ellipses. They open when
//!   they have the proportions of the layer glyph's box, which is what a radial gradient with
//!   radii draws (`compile.colrGradientGeometry`): circles in a square box, ellipses squashed by
//!   the box's height over its width and turned by the gradient's angle in any other. Circles in
//!   a box that is not square open as the version 3 form (a circle around the start out to the
//!   farthest corner of the box) where they are that; any others open with their radii as
//!   fractions of the box's width and are marked `circle`. Other ellipses are reported.
//! - A glyph whose paints use anything else (blends, nested clips, a fill that no glyph clips)
//!   keeps its plain outline, and the warnings name it.
//! - The layer glyphs a colour glyph used are removed: an export makes them again from the
//!   layers. A layer glyph is kept when it has a code point, is a colour glyph itself, has an
//!   embedded bitmap, or a remaining glyph (as a component) or the feature code uses it.
//! - `sbix` and `CBDT` bitmaps become iColor layers (`crate::sbix`, `crate::cbdt`); a size both
//!   tables hold is read from `sbix`. The `SVG ` table becomes svg layers (`crate::svg`).
//!
//! Every master gets the colour layers, each made from the layer glyph's layer of that master,
//! with the base glyph's width on that master.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{Affine, Point, Shape as _};
use glyphcraft_model::plist::{Array, Dict, Layout, Number, Str, Value};
use glyphcraft_model::{
    Color, ColorStop, Extend, Font, Glyph, Gradient, GradientKind, Layer, Node, NodeKind, PaletteEntry, Path, Shape, ShapeAttrs, drop_range_stops,
};
use skrifa::MetadataProvider;
use skrifa::color::{Brush, ColorPainter, CompositeMode, Transform};
use skrifa::prelude::LocationRef;
use skrifa::raw::types::{BoundingBox, GlyphId, Tag};
use skrifa::raw::{FontRef, TableProvider};

use crate::Decompiled;

/// The tables [`import`] reads, which `lib.rs` leaves out of its "tables not read" warning.
pub const TABLES: &[&str] = &["COLR", "CPAL", "sbix", "CBDT", "CBLC", "SVG "];
/// Most palettes read from `CPAL`; the rest are left out with a warning.
pub const MAX_PALETTES: usize = 256;
/// Most colours in one palette (65,535 is the text colour's index).
pub const MAX_PALETTE_ROWS: usize = 65_534;
/// Most palette colours read in all, palettes times rows.
pub const MAX_PALETTE_COLORS: usize = 1 << 20;
/// Most colour layers of one glyph, or layer glyphs in one full-colour layer.
pub const MAX_COLOR_LAYERS: usize = 1_024;
/// Most stops of one gradient (`glyphcraft_model::MAX_GRADIENT_STOPS`).
pub const MAX_STOPS: usize = glyphcraft_model::MAX_GRADIENT_STOPS;
/// Most painter calls over every colour glyph; past it the remaining glyphs keep their outlines.
pub const MAX_PAINT_CALLS: usize = 4_000_000;
/// Most nodes copied into colour layers over the whole font.
pub const MAX_COPIED_NODES: usize = 10_000_000;
/// Gradient positions as fractions of a bounding box are kept within this much.
const MAX_FRACTION: f64 = 10_000.0;
/// A bounding box narrower than this is treated as having no width.
const MIN_EXTENT: f64 = 1e-6;
/// Largest scale a paint transformation may apply; a larger one is reported, as copied outlines
/// would leave the model's coordinate range.
pub const MAX_TRANSFORM_SCALE: f64 = 1_000.0;
/// A transformation whose determinant is smaller than this flattens what it draws.
const MIN_DETERMINANT: f64 = 1e-9;
/// How far, relative to its scale, a transformation may be from a similarity and still count as one.
const SIMILARITY_TOLERANCE: f64 = 1e-4;
const COLOR_PALETTES: &str = "Color Palettes";
const FOREGROUND: u16 = 0xFFFF;

/// Glyphs that only colour glyphs draw with, by glyph id: [`remove_layer_glyphs`] takes them out
/// once every table that names glyphs by id is read.
pub(crate) type LayerGlyphs = BTreeMap<u16, String>;

/// Reads the colour tables of `sfnt` into `d.font`, adding what was left out to `d.warnings`.
/// Returns the layer glyphs the colour layers replace; the document still has them.
pub(crate) fn import(sfnt: &FontRef, d: &mut Decompiled) -> LayerGlyphs {
    let sbix_sizes = crate::sbix::import(sfnt, d);
    crate::cbdt::import(sfnt, d, &sbix_sizes);
    crate::svg::import(sfnt, d);
    let rows = read_palettes(sfnt, d);
    read_colr(sfnt, d, rows)
}

/// `CPAL` into `Color Palettes`; the number of rows read.
fn read_palettes(sfnt: &FontRef, d: &mut Decompiled) -> usize {
    if sfnt.cpal().is_err() {
        if sfnt.table_data(Tag::new(b"CPAL")).is_some() {
            d.warnings.push("the `CPAL` table could not be read: the color palettes are lost".into());
        }
        return 0;
    }
    let all = sfnt.color_palettes();
    let count = usize::from(all.len());
    let mut palettes: Vec<Vec<[u8; 4]>> = Vec::new();
    let mut rows = 0usize;
    for index in 0..all.len() {
        let Some(palette) = all.get(index) else {
            d.warnings.push(format!("palette {index} of the `CPAL` table could not be read; it and the later ones are left out"));
            break;
        };
        let colors = palette.colors();
        if palettes.is_empty() {
            rows = colors.len().min(MAX_PALETTE_ROWS);
            if colors.len() > MAX_PALETTE_ROWS {
                d.warnings.push(format!("the palettes have {} colors; only the first {MAX_PALETTE_ROWS} were read", colors.len()));
            }
        }
        if palettes.len() >= MAX_PALETTES || (palettes.len() + 1).saturating_mul(rows) > MAX_PALETTE_COLORS {
            d.warnings.push(format!("the `CPAL` table has {count} palettes; only the first {} were read", palettes.len()));
            break;
        }
        palettes.push(colors.iter().take(rows).map(|c| [c.red(), c.green(), c.blue(), c.alpha()]).collect());
    }
    if palettes.is_empty() || rows == 0 {
        return 0;
    }
    let labels = read_labels(sfnt, palettes.len(), rows);
    let value = if labels.is_empty() { list_form(&palettes) } else { dictionary_form(&palettes, &labels) };
    Arc::make_mut(&mut d.font.info).params.set(COLOR_PALETTES, value);
    rows
}

/// What `CPAL` version 1 says about the palettes besides their colours.
#[derive(Default)]
struct Labels {
    /// Per palette: its label's name, and whether its type marks it for light and for dark
    /// backgrounds.
    palettes: Vec<(Option<String>, bool, bool)>,
    /// Per row: its label's name.
    entries: Vec<Option<String>>,
}

impl Labels {
    fn is_empty(&self) -> bool {
        self.palettes.iter().all(|(name, light, dark)| name.is_none() && !light && !dark) && self.entries.iter().all(Option::is_none)
    }
}

/// Palette type bit 0: the palette suits light backgrounds.
const LIGHT_BACKGROUND: u32 = 0x0001;
/// Palette type bit 1: the palette suits dark backgrounds.
const DARK_BACKGROUND: u32 = 0x0002;
/// A label that names nothing.
const NO_LABEL: u16 = 0xFFFF;

/// The palette types, palette labels and palette entry labels of a version 1 `CPAL`, for the
/// first `palettes` palettes and `rows` rows; empty for version 0 or an array that cannot be read.
fn read_labels(sfnt: &FontRef, palettes: usize, rows: usize) -> Labels {
    let Ok(cpal) = sfnt.cpal() else { return Labels::default() };
    if cpal.version() < 1 {
        return Labels::default();
    }
    let names = crate::variable::Names::new(sfnt);
    let mut seen: HashMap<u16, Option<String>> = HashMap::new();
    let mut text = |id: u16| -> Option<String> {
        if id == NO_LABEL {
            return None;
        }
        seen.entry(id)
            .or_insert_with(|| names.english(&[skrifa::string::StringId::new(id)]).map(|s| crate::clean_name(s.trim())).filter(|s| !s.is_empty()))
            .clone()
    };
    let types: Vec<u32> = match cpal.palette_types_array() {
        Some(Ok(a)) => a.iter().take(palettes).map(|t| t.get().bits()).collect(),
        _ => Vec::new(),
    };
    let palette_labels: Vec<u16> = match cpal.palette_labels_array() {
        Some(Ok(a)) => a.iter().take(palettes).map(|l| l.get().to_u16()).collect(),
        _ => Vec::new(),
    };
    let entry_labels: Vec<u16> = match cpal.palette_entry_labels_array() {
        Some(Ok(a)) => a.iter().take(rows).map(|l| l.get().to_u16()).collect(),
        _ => Vec::new(),
    };
    let palettes = (0..palettes)
        .map(|i| {
            let t = types.get(i).copied().unwrap_or(0);
            (palette_labels.get(i).and_then(|id| text(*id)), t & LIGHT_BACKGROUND != 0, t & DARK_BACKGROUND != 0)
        })
        .collect();
    let entries = entry_labels.iter().map(|id| text(*id)).collect();
    Labels { palettes, entries }
}

fn compact(items: Vec<Value>) -> Value {
    Value::Array(Array { items, layout: Layout::Compact, ..Array::default() })
}

fn multiline(items: Vec<Value>) -> Value {
    Value::Array(Array { items, layout: Layout::Multiline, ..Array::default() })
}

/// The version 3 form: lists of 0–255 integer lists.
fn list_form(palettes: &[Vec<[u8; 4]>]) -> Value {
    let n = |v: u8| Value::Number(Number::int(i64::from(v)));
    multiline(palettes.iter().map(|p| multiline(p.iter().map(|c| compact(c.iter().map(|v| n(*v)).collect())).collect())).collect())
}

/// The version 4 form, the one that holds palette names, background styles and colour names:
/// `{names = {row = name}; palettes = ({backgroundStyle; colors; name}…)}`, components from 0 to
/// 1 to four places.
fn dictionary_form(palettes: &[Vec<[u8; 4]>], labels: &Labels) -> Value {
    let unit = |v: u8| {
        let f = (f64::from(v) / 255.0 * 10_000.0).round() / 10_000.0;
        Value::Number(Number::float(f).unwrap_or_else(|| Number::int(0)))
    };
    let list: Vec<Value> = palettes
        .iter()
        .enumerate()
        .map(|(i, colours)| {
            let mut p = Dict::new();
            let (name, light, dark) = labels.palettes.get(i).cloned().unwrap_or_default();
            let styles: Vec<Value> =
                [(light, "light"), (dark, "dark")].iter().filter(|(on, _)| *on).map(|(_, s)| Value::String(Str::new(*s))).collect();
            if !styles.is_empty() {
                p.insert("backgroundStyle", compact(styles));
            }
            p.insert("colors", multiline(colours.iter().map(|c| compact(c.iter().map(|v| unit(*v)).collect())).collect()));
            if let Some(name) = name {
                p.insert("name", Value::String(Str::new(name)));
            }
            Value::Dict(p)
        })
        .collect();
    let mut top = Dict::new();
    let mut names = Dict::new();
    for (row, name) in labels.entries.iter().enumerate() {
        if let Some(name) = name {
            names.insert(row.to_string(), Value::String(Str::new(name.as_str())));
        }
    }
    if !names.entries.is_empty() {
        top.insert("names", Value::Dict(names));
    }
    top.insert("palettes", multiline(list));
    Value::Dict(top)
}

/// One stop of a gradient: offset, palette index, alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stop {
    offset: f64,
    index: u16,
    alpha: f64,
}

/// What one layer glyph is filled with, in font units.
#[derive(Clone, Debug, PartialEq)]
enum Fill {
    Solid {
        index: u16,
        alpha: f64,
    },
    Linear {
        p0: (f64, f64),
        p1: (f64, f64),
        stops: Vec<Stop>,
        extend: Extend,
    },
    /// Circles of radii `r0` and `r1` drawn through `ellipse` (a transformation without a
    /// move; the identity for circles) about centres `c0` and `c1`.
    Radial {
        c0: (f64, f64),
        r0: f64,
        c1: (f64, f64),
        r1: f64,
        ellipse: Affine,
        stops: Vec<Stop>,
        extend: Extend,
    },
    Sweep {
        center: (f64, f64),
        start: f64,
        end: f64,
        stops: Vec<Stop>,
        extend: Extend,
    },
}

/// A layer glyph and its fill: one layer of a colour glyph.
#[derive(Clone, Debug, PartialEq)]
struct Item {
    glyph: u32,
    fill: Fill,
    /// The transformation the layer glyph's outline is drawn through; the fill's geometry is
    /// already in font units.
    transform: Affine,
}

fn affine(t: Transform) -> Affine {
    Affine::new([t.xx, t.yx, t.xy, t.yy, t.dx, t.dy].map(finite))
}

/// Whether `t` is a transformation colour layers can take: finite, within
/// [`MAX_TRANSFORM_SCALE`] and the model's coordinate range, and not flattening.
fn usable(t: Affine) -> bool {
    let [a, b, c, d, e, f] = t.as_coeffs();
    [a, b, c, d].iter().all(|v| v.is_finite() && v.abs() <= MAX_TRANSFORM_SCALE)
        && [e, f].iter().all(|v| v.is_finite() && v.abs() <= glyphcraft_model::MAX_COORDINATE)
        && t.determinant().abs() > MIN_DETERMINANT
}

/// The uniform scale of `t` when it is a similarity (its columns at right angles and equally
/// long), else `None`.
fn similarity_scale(t: Affine) -> Option<f64> {
    let [a, b, c, d, _, _] = t.as_coeffs();
    let det = t.determinant().abs();
    let tolerance = SIMILARITY_TOLERANCE * det;
    ((a * c + b * d).abs() <= tolerance && ((a * a + b * b) - (c * c + d * d)).abs() <= tolerance).then(|| det.sqrt())
}

fn unit(alpha: f32) -> f64 {
    let a = f64::from(alpha);
    if a.is_finite() { a.clamp(0.0, 1.0) } else { 1.0 }
}

fn finite(v: f32) -> f64 {
    let v = f64::from(v);
    if v.is_finite() { v } else { 0.0 }
}

fn extend(e: skrifa::color::Extend) -> Extend {
    match e {
        skrifa::color::Extend::Repeat => Extend::Repeat,
        skrifa::color::Extend::Reflect => Extend::Reflect,
        _ => Extend::Pad,
    }
}

fn stops(stops: &[skrifa::color::ColorStop]) -> Option<Vec<Stop>> {
    // Two more than a gradient holds: an export adds as many to one that repeats ([`set_fill`]).
    (stops.len() <= MAX_STOPS + 2)
        .then(|| stops.iter().map(|s| Stop { offset: finite(s.offset), index: s.palette_index, alpha: unit(s.alpha) }).collect())
}

impl Fill {
    /// The fill drawn through `t`, in font units; the reason when it has no such form. `t` is
    /// [`usable`].
    fn transformed(self, t: Affine) -> Result<Fill, &'static str> {
        if t == Affine::IDENTITY {
            return Ok(self);
        }
        let map = |p: (f64, f64)| {
            let q = t * Point::new(p.0, p.1);
            (q.x, q.y)
        };
        let [a, b, c, d, _, _] = t.as_coeffs();
        let det = t.determinant();
        Ok(match self {
            Fill::Solid { index, alpha } => Fill::Solid { index, alpha },
            Fill::Linear { p0, p1, stops, extend } => {
                // The colour bands run at right angles to p0–p1 and stay parallel lines under any
                // transformation; their new direction is the old one through the inverse
                // transpose, and p1 moves along it to where the band of offset 1 now lies.
                let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
                let (nx, ny) = ((d * dx - b * dy) / det, (a * dy - c * dx) / det);
                let (len, n_len) = (dx * dx + dy * dy, nx * nx + ny * ny);
                let q0 = map(p0);
                let q1 = if n_len > MIN_EXTENT && len.is_finite() && n_len.is_finite() {
                    (q0.0 + nx * len / n_len, q0.1 + ny * len / n_len)
                } else {
                    map(p1)
                };
                Fill::Linear { p0: q0, p1: q1, stops, extend }
            }
            // Whether the ellipse fits the model is settled against the outline's box.
            Fill::Radial { c0, r0, c1, r1, ellipse, stops, extend } => {
                Fill::Radial { c0: map(c0), r0, c1: map(c1), r1, ellipse: Affine::new([a, b, c, d, 0.0, 0.0]) * ellipse, stops, extend }
            }
            Fill::Sweep { center, start, end, mut stops, extend } => {
                similarity_scale(t).ok_or("a sweep gradient squashed or skewed by a transformation")?;
                let turned = |deg: f64| {
                    let (sin, cos) = deg.to_radians().sin_cos();
                    (b * cos + d * sin).atan2(a * cos + c * sin).to_degrees().rem_euclid(360.0)
                };
                let (from, span) = (turned(start), end - start);
                if det > 0.0 {
                    Fill::Sweep { center: map(center), start: from, end: from + span, stops, extend }
                } else {
                    // A mirror turns the sweep clockwise: it now runs from `from - span` up to
                    // `from` with its stops reversed.
                    stops.reverse();
                    for s in &mut stops {
                        s.offset = 1.0 - s.offset;
                    }
                    Fill::Sweep { center: map(center), start: from - span, end: from, stops, extend }
                }
            }
        })
    }

    /// `None` for a gradient with more stops than [`stops`] takes.
    fn from_brush(brush: &Brush<'_>) -> Option<Fill> {
        let pt = |p: skrifa::raw::types::Point<f32>| (finite(p.x), finite(p.y));
        Some(match brush {
            Brush::Solid { palette_index, alpha } => Fill::Solid { index: *palette_index, alpha: unit(*alpha) },
            Brush::LinearGradient { p0, p1, color_stops, extend: e } => {
                Fill::Linear { p0: pt(*p0), p1: pt(*p1), stops: stops(color_stops)?, extend: extend(*e) }
            }
            Brush::RadialGradient { c0, r0, c1, r1, color_stops, extend: e } => Fill::Radial {
                c0: pt(*c0),
                r0: finite(*r0).abs(),
                c1: pt(*c1),
                r1: finite(*r1).abs(),
                ellipse: Affine::IDENTITY,
                stops: stops(color_stops)?,
                extend: extend(*e),
            },
            Brush::SweepGradient { c0, start_angle, end_angle, color_stops, extend: e } => {
                // The brush turns clockwise, with the font's angles and stops reversed when it
                // turned them around; the model counts counter-clockwise, as the font does.
                let (mut start, mut end) = (360.0 - finite(*start_angle), 360.0 - finite(*end_angle));
                let mut stops = stops(color_stops)?;
                if start > end {
                    std::mem::swap(&mut start, &mut end);
                    stops.reverse();
                    for s in &mut stops {
                        s.offset = 1.0 - s.offset;
                    }
                }
                Fill::Sweep { center: pt(*c0), start, end, stops, extend: extend(*e) }
            }
        })
    }
}

/// Collects a colour glyph's paints as a list of layer glyphs and fills, and notes the first
/// paint that has no such form.
#[derive(Default)]
struct Collect {
    items: Vec<Item>,
    lost: Option<&'static str>,
    /// Clips and blend layers pushed and not yet popped, the root clip box aside.
    depth: usize,
    /// The transformations pushed and not yet popped, each combined with the ones below it.
    transforms: Vec<Affine>,
    root_box: bool,
    calls: usize,
}

impl Collect {
    fn lose(&mut self, why: &'static str) {
        if self.lost.is_none() {
            self.lost = Some(why);
        }
    }

    /// The transformation everything painted now is drawn through.
    fn current(&self) -> Affine {
        self.transforms.last().copied().unwrap_or(Affine::IDENTITY)
    }
}

impl ColorPainter for Collect {
    fn push_transform(&mut self, t: Transform) {
        self.calls += 1;
        let next = self.current() * affine(t);
        self.transforms.push(next);
    }

    fn pop_transform(&mut self) {
        self.transforms.pop();
    }

    fn push_clip_glyph(&mut self, _: GlyphId) {
        self.calls += 1;
        self.depth += 1;
    }

    fn push_clip_box(&mut self, _: BoundingBox<f32>) {
        self.calls += 1;
        // The clip box a version 1 glyph's clip list gives is pushed around the whole glyph.
        if self.depth == 0 && self.transforms.is_empty() && self.items.is_empty() && !self.root_box {
            self.root_box = true;
        } else {
            self.depth += 1;
        }
    }

    fn pop_clip(&mut self) {
        if self.depth > 0 {
            self.depth -= 1;
        } else {
            self.root_box = false;
        }
    }

    fn fill(&mut self, _: Brush<'_>) {
        self.calls += 1;
        self.lose("a fill that is not clipped to one glyph");
    }

    fn fill_glyph(&mut self, glyph_id: GlyphId, brush_transform: Option<Transform>, brush: Brush<'_>) {
        self.calls += 1;
        if self.depth > 0 {
            return self.lose("a glyph drawn inside a clip or a blend");
        }
        if self.items.len() >= MAX_COLOR_LAYERS {
            return self.lose("more than 1,024 layers");
        }
        let outline = self.current();
        let brush_space = brush_transform.map_or(outline, |t| outline * affine(t));
        if !usable(outline) || !usable(brush_space) {
            return self.lose("a transformation that flattens or overflows what it draws");
        }
        let Some(fill) = Fill::from_brush(&brush) else {
            return self.lose("a gradient with more than 256 stops");
        };
        match fill.transformed(brush_space) {
            Ok(fill) => self.items.push(Item { glyph: glyph_id.to_u32(), fill, transform: outline }),
            Err(why) => self.lose(why),
        }
    }

    fn push_layer(&mut self, _: CompositeMode) {
        self.calls += 1;
        self.depth += 1;
    }

    fn pop_layer(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
}

/// The base glyph ids of `COLR`, versions 0 and 1, each once, in id order.
fn base_glyphs(colr: &skrifa::raw::tables::colr::Colr<'_>) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    if let Some(Ok(records)) = colr.base_glyph_records() {
        out.extend(records.iter().map(|r| u32::from(r.glyph_id().to_u16())));
    }
    if let Some(Ok(list)) = colr.base_glyph_list() {
        out.extend(list.base_glyph_paint_records().iter().map(|r| u32::from(r.glyph_id().to_u16())));
    }
    out
}

/// `COLR` into colour layers; the layer glyphs they replace.
fn read_colr(sfnt: &FontRef, d: &mut Decompiled, rows: usize) -> LayerGlyphs {
    let colr = match sfnt.colr() {
        Ok(c) => c,
        Err(e) => {
            if sfnt.table_data(Tag::new(b"COLR")).is_some() {
                d.warnings.push(format!("the `COLR` table could not be read ({e}): the color layers are lost"));
            }
            return LayerGlyphs::new();
        }
    };
    if colr.item_variation_store().is_some() {
        d.warnings.push("the `COLR` paints vary along the axes, which color layers do not: they were read at the default location".into());
    }
    let glyphs = sfnt.color_glyphs();
    let mut calls = 0usize;
    let mut nodes = 0usize;
    let mut lost: Vec<(String, &'static str)> = Vec::new();
    let mut over_budget = false;
    let mut out_of_range = false;
    let mut colored: Vec<(String, Vec<Layer>)> = Vec::new();
    let mut used: HashSet<u32> = HashSet::new();
    let mut bases: HashSet<u32> = HashSet::new();
    let names: Vec<String> = d.font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect();
    for gid in base_glyphs(&colr) {
        let Some(name) = names.get(gid as usize) else { continue };
        bases.insert(gid);
        if calls > MAX_PAINT_CALLS || nodes > MAX_COPIED_NODES {
            over_budget = true;
            continue;
        }
        let Some(glyph) = glyphs.get(GlyphId::new(gid)) else { continue };
        let mut painter = Collect::default();
        let painted = glyph.paint(LocationRef::default(), &mut painter);
        calls = calls.saturating_add(painter.calls);
        if let Err(e) = painted {
            lost.push((
                name.clone(),
                if matches!(e, skrifa::color::PaintError::DepthLimitExceeded) { "paints nested too deep" } else { "unreadable paints" },
            ));
            continue;
        }
        if let Some(why) = painter.lost {
            lost.push((name.clone(), why));
            continue;
        }
        if painter.items.is_empty() {
            continue;
        }
        let layers = match color_layers(&d.font, name, &names, &painter.items, &mut nodes) {
            Ok(layers) => layers,
            Err(why) => {
                lost.push((name.clone(), why));
                continue;
            }
        };
        let uses_rows = |i: u16| i == FOREGROUND || usize::from(i) < rows;
        if !painter.items.iter().all(|it| fill_indices(&it.fill).all(uses_rows)) {
            out_of_range = true;
        }
        used.extend(painter.items.iter().map(|it| it.glyph));
        colored.push((name.clone(), layers));
    }
    if over_budget {
        d.warnings.push(format!(
            "the `COLR` table is too large to read whole (more than {MAX_PAINT_CALLS} paints or {MAX_COPIED_NODES} nodes): the later color glyphs open with their outlines only"
        ));
    }
    if !lost.is_empty() {
        let shown: Vec<String> = lost.iter().take(5).map(|(g, why)| format!("`{g}` ({why})")).collect();
        let more = lost.len().saturating_sub(5);
        d.warnings.push(format!(
            "the color of {} {glyphs} no layer form: {}{}",
            lost.len(),
            shown.join(", "),
            if more > 0 { format!(" and {more} more") } else { String::new() },
            glyphs =
                glyphcraft_model::noun(lost.len(), "glyph was not read, because its paints have", "glyphs was not read, because their paints have")
        ));
    }
    if out_of_range {
        d.warnings.push("some color layers use a palette color the palettes do not have".into());
    }
    for (name, layers) in colored {
        if let Some(mut g) = d.font.glyphs.get_mut(&name) {
            g.layers.extend(layers);
        }
    }
    replaced_glyphs(&d.font, &names, &used, &bases)
}

fn fill_indices(fill: &Fill) -> Box<dyn Iterator<Item = u16> + '_> {
    match fill {
        Fill::Solid { index, .. } => Box::new(std::iter::once(*index)),
        Fill::Linear { stops, .. } | Fill::Radial { stops, .. } | Fill::Sweep { stops, .. } => Box::new(stops.iter().map(|s| s.index)),
    }
}

/// Whether `items` read as palette layers: every fill a solid colour at full opacity.
fn palette_form(items: &[Item]) -> bool {
    items.iter().all(|it| matches!(it.fill, Fill::Solid { alpha, .. } if alpha >= 1.0))
}

/// The colour layers of `base` for every master, made from `items`; the reason when a fill has
/// no form on some master's outline.
fn color_layers(font: &Font, base: &str, names: &[String], items: &[Item], nodes: &mut usize) -> Result<Vec<Layer>, &'static str> {
    let Some(glyph) = font.glyph(base) else { return Ok(Vec::new()) };
    let palette = palette_form(items);
    let mut out = Vec::new();
    let mut taken: HashSet<String> = glyph.layers.iter().map(|l| l.id.clone()).collect();
    for master in font.masters.iter() {
        let Some(width) = glyph.layers.iter().find(|l| l.id == master.id).map(|l| l.width) else { continue };
        let shapes_of = |gid: u32| -> Vec<Shape> {
            names
                .get(gid as usize)
                .and_then(|n| font.glyph(n))
                .and_then(|g| g.layers.iter().find(|l| l.id == master.id))
                .map(|l| l.shapes.clone())
                .unwrap_or_default()
        };
        let shapes_through = |item: &Item| {
            let mut shapes = shapes_of(item.glyph);
            transform_shapes(&mut shapes, item.transform);
            shapes
        };
        let mut new_layer = |kind_name: String, entry: Option<PaletteEntry>, shapes: Vec<Shape>| {
            *nodes = nodes.saturating_add(shapes.iter().map(shape_nodes).sum());
            let mut l = Layer::new(master.id.as_str(), width);
            let mut n = 0usize;
            l.id = loop {
                let id = format!("{}.color{n}", master.id);
                n += 1;
                if taken.insert(id.clone()) {
                    break id;
                }
            };
            l.info.name = Some(kind_name);
            match entry {
                Some(e) => l.info.attrs.color_palette = Some(e),
                None => l.info.attrs.full_color = true,
            }
            l.shapes = shapes;
            l
        };
        if palette {
            for item in items {
                let Fill::Solid { index, .. } = item.fill else { continue };
                let (entry, label) = if index == FOREGROUND {
                    (PaletteEntry::Foreground, "Color *".to_string())
                } else {
                    (PaletteEntry::Index(index), format!("Color {index}"))
                };
                out.push(new_layer(label, Some(entry), shapes_through(item)));
            }
        } else {
            let mut shapes = Vec::new();
            for item in items {
                let mut group = shapes_through(item);
                let bounds = if matches!(item.fill, Fill::Solid { .. }) { [0.0; 4] } else { run_bounds(font, &master.id, &group) };
                for s in &mut group {
                    match s {
                        Shape::Path(p) => set_fill(&mut p.info.attrs, &item.fill, bounds)?,
                        Shape::Component(c) => set_fill(&mut c.info.attrs, &item.fill, bounds)?,
                        Shape::Image(_) | Shape::Raw(_) => {}
                    }
                }
                shapes.extend(group);
            }
            out.push(new_layer("Color".to_string(), None, shapes));
        }
    }
    Ok(out)
}

/// `shapes` drawn through `t`: path nodes are mapped, a component's transformation is combined
/// with `t`, and a path drawn through a mirror is reversed so it keeps its direction.
/// Coordinates are kept within the model's range ([`usable`] bounds `t`, not the outline).
fn transform_shapes(shapes: &mut [Shape], t: Affine) {
    if t == Affine::IDENTITY {
        return;
    }
    let limit = glyphcraft_model::MAX_COORDINATE;
    let mirrored = t.determinant() < 0.0;
    for s in shapes {
        match s {
            Shape::Path(p) => {
                for n in &mut p.nodes {
                    let q = t * Point::new(n.x, n.y);
                    n.x = if q.x.is_finite() { q.x.clamp(-limit, limit) } else { 0.0 };
                    n.y = if q.y.is_finite() { q.y.clamp(-limit, limit) } else { 0.0 };
                }
                if mirrored {
                    p.reverse();
                }
            }
            Shape::Component(c) => c.transform = glyphcraft_model::Transform::Matrix((t * c.affine()).as_coeffs()),
            Shape::Image(_) | Shape::Raw(_) => {}
        }
    }
}

fn shape_nodes(s: &Shape) -> usize {
    match s {
        Shape::Path(p) => p.nodes.len(),
        _ => 1,
    }
}

fn color(index: u16, alpha: f64) -> Color {
    Color::Palette { index, alpha }
}

/// A point as fractions of `bounds` (min x, min y, max x, max y), as a node whose
/// [`Node::point`] the gradient takes.
fn fraction(p: (f64, f64), bounds: [f64; 4]) -> Node {
    let [x0, y0, x1, y1] = bounds;
    let f = |v: f64, lo: f64, hi: f64| {
        let w = hi - lo;
        if w > MIN_EXTENT { ((v - lo) / w).clamp(-MAX_FRACTION, MAX_FRACTION) } else { 0.0 }
    };
    Node::new(f(p.0, x0, x1), f(p.1, y0, y1), NodeKind::Line)
}

/// `fill` as the paint attributes of a shape whose group has `bounds`; the reason when a radial
/// gradient's ellipse has no form in that box, or a gradient has too many stops.
fn set_fill(attrs: &mut ShapeAttrs, fill: &Fill, bounds: [f64; 4]) -> Result<(), &'static str> {
    // The reader of the table moves a line's first stop to 0 and its last to 1 with the geometry, so
    // a repeating line repeats over 0 to 1 here; the end stops an export adds for that are taken off.
    let line = |stops: &[Stop], extend: Extend| {
        let mut line: Vec<ColorStop> = stops.iter().map(|s| ColorStop { offset: s.offset, color: color(s.index, s.alpha) }).collect();
        drop_range_stops(&mut line, extend);
        if line.len() > MAX_STOPS { Err("a gradient with more than 256 stops") } else { Ok(line) }
    };
    attrs.fill_color = None;
    attrs.gradient = None;
    match fill {
        Fill::Solid { index, alpha } => attrs.fill_color = Some(color(*index, *alpha)),
        Fill::Linear { p0, p1, stops, extend } => {
            attrs.gradient = Some(Gradient {
                kind: GradientKind::Linear { start: fraction(*p0, bounds).point(), end: fraction(*p1, bounds).point() },
                stops: line(stops, *extend)?,
                extend: *extend,
            });
        }
        Fill::Radial { c0, r0, c1, r1, ellipse, stops, extend } => {
            let (start_radius, end_radius, angle, circle) = radial_shape(*c0, *r0, *c1, *r1, *ellipse, bounds)?;
            attrs.gradient = Some(Gradient {
                kind: GradientKind::Radial {
                    start: fraction(*c0, bounds).point(),
                    end: fraction(*c1, bounds).point(),
                    start_radius,
                    end_radius,
                    angle,
                    circle,
                },
                stops: line(stops, *extend)?,
                extend: *extend,
            });
        }
        Fill::Sweep { center, start, end, stops, extend } => {
            attrs.gradient = Some(Gradient {
                kind: GradientKind::Conic { center: fraction(*center, bounds).point(), start_angle: *start, angle: end - start, control_radius: 0.5 },
                stops: line(stops, *extend)?,
                extend: *extend,
            });
        }
    }
    Ok(())
}

/// How far, relative to their size, an ellipse's proportions may differ from its box's and
/// still open as the box's ellipse; the export rounds centres and radii to whole units.
const ELLIPSE_TOLERANCE: f64 = 5e-3;

/// A radial gradient's radii as fractions of the width of `bounds`, its angle in degrees, and
/// whether it is marked `circle`:
/// circles of radii `r0` and `r1` about `c0` and `c1`, drawn through `ellipse`, in the model's
/// form, where the circles take the box's proportions and the angle turns them
/// (`compile.colrGradientGeometry`). Circles in a box that is not square have that form only as
/// the version 3 gradient (both radii 0: a circle around the start out to the farthest corner);
/// other circles there keep their radii as fractions of the width and are marked.
fn radial_shape(c0: (f64, f64), r0: f64, c1: (f64, f64), r1: f64, ellipse: Affine, bounds: [f64; 4]) -> Result<(f64, f64, f64, bool), &'static str> {
    let [x0, y0, x1, y1] = bounds;
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= MIN_EXTENT {
        return Ok((0.0, 0.0, 0.0, false));
    }
    // The semi-axes of the unit circle drawn through `ellipse`, and the major axis's direction,
    // from the eigenvalues of its matrix times its transpose.
    let [a, b, c, d, _, _] = ellipse.as_coeffs();
    let (p, q, r) = (a * a + c * c, a * b + c * d, b * b + d * d);
    let (mean, spread) = ((p + r) / 2.0, ((p - r) / 2.0).hypot(q));
    let (major, minor) = ((mean + spread).max(0.0).sqrt(), (mean - spread).max(0.0).sqrt());
    let direction = (2.0 * q).atan2(p - r).to_degrees() / 2.0;
    let near = |x: f64, y: f64| (x - y).abs() <= ELLIPSE_TOLERANCE * x.abs().max(y.abs());
    let width_fraction = |v: f64| (v / w).clamp(0.0, MAX_FRACTION);
    if !(major.is_finite() && minor > MIN_EXTENT) {
        return Err("a radial gradient flattened by a transformation");
    }
    if near(major, minor) {
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
        let farthest = corners.iter().map(|&(x, y)| (x - c0.0).hypot(y - c0.1)).fold(0.0, f64::max);
        if r0 * major <= 0.5 && (c1.0 - c0.0).hypot(c1.1 - c0.1) <= 0.5 && (r1 * major - farthest).abs() <= 1.0 {
            return Ok((0.0, 0.0, 0.0, false));
        }
        // A flat box draws circles whatever the gradient says.
        let circle = h > MIN_EXTENT && (w - h).abs() > 1e-9 * w;
        return Ok((width_fraction(r0 * major), width_fraction(r1 * major), 0.0, circle));
    }
    // The model's ellipse spans the box's width along its angle and its height across it.
    let (along, angle) = if w >= h && near(major / minor, w / h) {
        (major, direction)
    } else if h > w && near(major / minor, h / w) {
        (minor, direction - 90.0)
    } else {
        return Err("a radial gradient whose ellipse does not have its box's proportions");
    };
    let angle = angle.rem_euclid(180.0);
    let angle = if angle.abs() < 1e-9 || (180.0 - angle).abs() < 1e-9 { 0.0 } else { angle };
    Ok((width_fraction(r0 * along), width_fraction(r1 * along), angle, false))
}

/// The bounding box of everything `shapes` draw on `master`, components included, which is what
/// gradient fractions are fractions of (`glyphcraft_color::paint`).
fn run_bounds(font: &Font, master: &str, shapes: &[Shape]) -> [f64; 4] {
    let mut b: Option<[f64; 4]> = None;
    for s in shapes {
        match s {
            Shape::Path(p) => path_bounds(p, &mut b),
            Shape::Component(c) => {
                let Ok(path) = font.component_outline(c, master) else { continue };
                if !path.elements().is_empty() {
                    let r = path.bounding_box();
                    include(&mut b, (r.x0, r.y0));
                    include(&mut b, (r.x1, r.y1));
                }
            }
            Shape::Image(_) | Shape::Raw(_) => {}
        }
    }
    b.unwrap_or([0.0; 4])
}

/// The bounding box of the paths in `shapes`, curve extremes included; all zero without paths.
#[cfg(test)]
fn group_bounds(shapes: &[Shape]) -> [f64; 4] {
    let mut b: Option<[f64; 4]> = None;
    for s in shapes {
        if let Shape::Path(p) = s {
            path_bounds(p, &mut b);
        }
    }
    b.unwrap_or([0.0; 4])
}

fn include(b: &mut Option<[f64; 4]>, (x, y): (f64, f64)) {
    if !(x.is_finite() && y.is_finite()) {
        return;
    }
    *b = Some(match *b {
        None => [x, y, x, y],
        Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
    });
}

fn lerp(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// A quadratic segment's end and its extremes on both axes.
fn quad_bounds(b: &mut Option<[f64; 4]>, p0: (f64, f64), c: (f64, f64), p1: (f64, f64)) {
    include(b, p1);
    for axis in 0..2 {
        let (a, m, z) = if axis == 0 { (p0.0, c.0, p1.0) } else { (p0.1, c.1, p1.1) };
        let denom = a - 2.0 * m + z;
        if denom.abs() > f64::EPSILON {
            let t = (a - m) / denom;
            if t > 0.0 && t < 1.0 {
                include(b, lerp(lerp(p0, c, t), lerp(c, p1, t), t));
            }
        }
    }
}

/// A cubic segment's end and its extremes on both axes.
fn cubic_bounds(b: &mut Option<[f64; 4]>, p0: (f64, f64), c0: (f64, f64), c1: (f64, f64), p1: (f64, f64)) {
    include(b, p1);
    let at = |t: f64| {
        let (a, bb, c) = (lerp(p0, c0, t), lerp(c0, c1, t), lerp(c1, p1, t));
        lerp(lerp(a, bb, t), lerp(bb, c, t), t)
    };
    for axis in 0..2 {
        let pick = |p: (f64, f64)| if axis == 0 { p.0 } else { p.1 };
        let (v0, v1, v2, v3) = (pick(p0), pick(c0), pick(c1), pick(p1));
        // The derivative over 3: a t² + b t + c.
        let a = -v0 + 3.0 * v1 - 3.0 * v2 + v3;
        let bq = 2.0 * (v0 - 2.0 * v1 + v2);
        let c = v1 - v0;
        let mut roots = Vec::with_capacity(2);
        if a.abs() < 1e-12 {
            if bq.abs() > 1e-12 {
                roots.push(-c / bq);
            }
        } else {
            let disc = bq * bq - 4.0 * a * c;
            if disc >= 0.0 {
                let s = disc.sqrt();
                roots.push((-bq + s) / (2.0 * a));
                roots.push((-bq - s) / (2.0 * a));
            }
        }
        for t in roots {
            if t > 0.0 && t < 1.0 {
                include(b, at(t));
            }
        }
    }
}

/// Adds the outline of `path` to `b`: lines, cubic curves, and quadratic splines with their
/// implied on-curve points.
fn path_bounds(path: &Path, b: &mut Option<[f64; 4]>) {
    let nodes = &path.nodes;
    let n = nodes.len();
    let at = |i: usize| nodes.get(i % n.max(1)).map(|nd| ((nd.x, nd.y), nd.kind));
    let Some(start) = nodes.iter().position(|nd| nd.kind != NodeKind::OffCurve) else {
        // A closed quadratic contour of off-curve points only: every on-curve point is implied.
        for i in 0..n {
            let (Some((prev, _)), Some((cur, _)), Some((next, _))) = (at(i + n - 1), at(i), at(i + 1)) else { continue };
            quad_bounds(b, lerp(prev, cur, 0.5), cur, lerp(cur, next, 0.5));
        }
        return;
    };
    let Some((first, _)) = at(start) else { return };
    include(b, first);
    let steps = if path.closed { n } else { n.saturating_sub(1 + start) };
    let mut prev = first;
    let mut offs: Vec<(f64, f64)> = Vec::new();
    for k in 1..=steps {
        let Some((p, kind)) = at(start + k) else { continue };
        if kind == NodeKind::OffCurve {
            offs.push(p);
            continue;
        }
        match (offs.as_slice(), kind) {
            ([], _) => include(b, p),
            ([c0, c1], NodeKind::Curve) => cubic_bounds(b, prev, *c0, *c1, p),
            (list, _) => {
                let mut s = prev;
                for (j, c) in list.iter().enumerate() {
                    let e = list.get(j + 1).map_or(p, |next| lerp(*c, *next, 0.5));
                    quad_bounds(b, s, *c, e);
                    s = e;
                }
            }
        }
        prev = p;
        offs.clear();
    }
}

/// The layer glyphs `used` names, except base glyphs, glyphs with code points and glyphs another
/// glyph uses as a component.
fn replaced_glyphs(font: &Font, names: &[String], used: &HashSet<u32>, bases: &HashSet<u32>) -> LayerGlyphs {
    let mut remove: HashMap<&str, u16> = used
        .iter()
        .filter(|gid| !bases.contains(*gid))
        .filter_map(|gid| Some((names.get(*gid as usize)?.as_str(), u16::try_from(*gid).ok()?)))
        .filter(|(n, _)| font.glyph(n).is_some_and(|g| g.unicodes.is_empty()))
        .collect();
    if remove.is_empty() {
        return LayerGlyphs::new();
    }
    // Every glyph that stays keeps the glyphs its components use, and theirs in turn.
    let index: HashMap<&str, &Glyph> = font.glyphs.as_arcs().iter().map(|g| (g.name.as_str(), g.as_ref())).collect();
    let mut work: Vec<&Glyph> = font.glyphs.as_arcs().iter().filter(|g| !remove.contains_key(g.name.as_str())).map(|g| g.as_ref()).collect();
    while let Some(g) = work.pop() {
        for l in &g.layers {
            for s in &l.shapes {
                if let Shape::Component(c) = s
                    && remove.remove(c.glyph.as_str()).is_some()
                    && let Some(kept) = index.get(c.glyph.as_str())
                {
                    work.push(kept);
                }
            }
        }
    }
    remove.into_iter().map(|(name, gid)| (gid, name.to_string())).collect()
}

/// Removes the glyphs of `layers` from the document, its kerning and the recorded glyph order. A
/// glyph with an embedded bitmap stays, and so does what it uses as components.
pub(crate) fn remove_layer_glyphs(font: &mut Font, layers: &LayerGlyphs) {
    let mut gone: HashSet<&str> = layers.values().map(String::as_str).collect();
    let mut kept: Vec<String> = Vec::new();
    for name in font.bitmap_strikes.iter().flat_map(|s| &s.glyphs).map(|g| g.glyph.as_str()) {
        if gone.remove(name) {
            kept.push(name.to_string());
        }
    }
    keep_components(font, kept, &mut gone);
    if gone.is_empty() {
        return;
    }
    font.glyphs.retain(|g| !gone.contains(g.name.as_str()));
    crate::feature_variations::forget_glyphs(font, &gone);
}

/// Takes out of `gone` the glyphs that `kept` ones use as components, and theirs in turn.
fn keep_components(font: &Font, mut kept: Vec<String>, gone: &mut HashSet<&str>) {
    while let Some(name) = kept.pop() {
        let Some(g) = font.glyph(&name) else { continue };
        for s in g.layers.iter().flat_map(|l| &l.shapes) {
            if let Shape::Component(c) = s
                && gone.remove(c.glyph.as_str())
            {
                kept.push(c.glyph.clone());
            }
        }
    }
}

/// Takes the glyphs `named` (the ones feature code uses) out of `layers`, with the glyphs they use
/// as components.
pub(crate) fn keep_named(font: &Font, layers: &mut LayerGlyphs, named: &HashSet<u16>) {
    let kept: Vec<String> = named.iter().filter_map(|g| layers.remove(g)).collect();
    let mut gone: HashSet<&str> = layers.values().map(String::as_str).collect();
    keep_components(font, kept, &mut gone);
    let gone: HashSet<String> = gone.into_iter().map(str::to_string).collect();
    layers.retain(|_, name| gone.contains(name.as_str()));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use glyphcraft_compile::{Options, compile_ttf};
    use glyphcraft_model::{Family, Snippet};

    use super::*;

    fn int_rows(v: &Value) -> Vec<Vec<Vec<i64>>> {
        let list = |v: &Value| v.as_array().map(|a| a.items.clone()).unwrap_or_default();
        list(v)
            .iter()
            .map(|p| list(p).iter().map(|c| list(c).iter().map(|n| n.as_num().map_or(-1, |n| n.as_f64() as i64)).collect()).collect())
            .collect()
    }

    fn palettes_value(rows: &[Vec<[i64; 4]>]) -> Value {
        let colour = |c: &[i64; 4]| {
            Value::Array(Array { items: c.iter().map(|v| Value::Number(Number::int(*v))).collect(), layout: Layout::Compact, ..Array::default() })
        };
        Value::Array(Array {
            items: rows.iter().map(|p| Value::Array(Array { items: p.iter().map(colour).collect(), ..Array::default() })).collect(),
            ..Array::default()
        })
    }

    fn palette_layer(master: &str, id: &str, entry: PaletteEntry, rect: [f64; 4]) -> Layer {
        let mut l = Layer::new(master, 600.0);
        l.id = id.into();
        l.info.attrs.color_palette = Some(entry);
        l.shapes.push(Shape::Path(Path::rect(rect[0], rect[1], rect[2], rect[3])));
        l
    }

    #[test]
    fn cpal_version_1_types_and_labels_open_as_the_version_4_dictionary() {
        let dict = glyphcraft_model::plist::openstep::parse(
            "{names = {\"0\" = Ink;}; palettes = ({backgroundStyle = (light); colors = ((1,0,0,1),(0,0,1,0.502)); name = Day;},{backgroundStyle = (dark); colors = ((0,1,0,1),(0.0392,0.0784,0.1176,0.1569)); name = Night;});}",
        )
        .unwrap()
        .root;
        let mut f = Font::new("Labelled");
        let master = f.masters[0].id.clone();
        Arc::make_mut(&mut f.info).params.set(COLOR_PALETTES, dict.clone());
        {
            let mut a = f.glyph_mut("A").unwrap();
            a.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 500.0, 500.0)));
            a.layers.push(palette_layer(&master, "a0", PaletteEntry::Index(0), [0.0, 0.0, 500.0, 500.0]));
            a.layers.push(palette_layer(&master, "a1", PaletteEntry::Index(1), [100.0, 100.0, 400.0, 400.0]));
        }
        let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
        assert_eq!(FontRef::new(&bytes).unwrap().cpal().unwrap().version(), 1);
        let d = crate::decompile(&bytes, None).unwrap();
        assert_eq!(d.font.info.params.get(COLOR_PALETTES), Some(&dict), "names, styles and colors come back");
        assert!(!d.warnings.iter().any(|w| w.contains("CPAL")), "{:?}", d.warnings);
        d.font.check().unwrap();
        // Compiled again, the table says the same.
        let again = compile_ttf(&d.font, &Options::default()).unwrap().bytes;
        let font = FontRef::new(&again).unwrap();
        let cpal = font.cpal().unwrap();
        let types: Vec<u32> = cpal.palette_types_array().unwrap().unwrap().iter().map(|t| t.get().bits()).collect();
        assert_eq!(types, [1, 2]);
        let label = cpal.palette_entry_labels_array().unwrap().unwrap()[0].get().to_u16();
        let name = font.localized_strings(skrifa::string::StringId::new(label)).english_or_first().map(|s| s.to_string());
        assert_eq!(name.as_deref(), Some("Ink"));
    }

    #[test]
    fn a_palette_font_opens_back_to_the_same_palettes_and_palette_layers() {
        let mut f = Font::new("Colour Back");
        let master = f.masters[0].id.clone();
        let palettes = vec![vec![[255, 0, 0, 255], [0, 0, 255, 128]], vec![[0, 255, 0, 255], [10, 20, 30, 40]]];
        Arc::make_mut(&mut f.info).params.set(COLOR_PALETTES, palettes_value(&palettes));
        {
            let mut a = f.glyph_mut("A").unwrap();
            a.layers[0].width = 600.0;
            a.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 500.0, 500.0)));
            a.layers.push(palette_layer(&master, "a-back", PaletteEntry::Index(1), [0.0, 0.0, 500.0, 500.0]));
            a.layers.push(palette_layer(&master, "a-front", PaletteEntry::Foreground, [100.0, 100.0, 400.0, 300.0]));
        }
        {
            let mut b = f.glyph_mut("B").unwrap();
            b.layers[0].width = 600.0;
            b.layers.push(palette_layer(&master, "b0", PaletteEntry::Index(0), [50.0, 0.0, 250.0, 700.0]));
        }
        let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
        let d = crate::decompile(&bytes, None).unwrap();
        let back = &d.font;

        assert_eq!(
            int_rows(back.info.params.get(COLOR_PALETTES).unwrap()),
            palettes.iter().map(|p| p.iter().map(|c| c.to_vec()).collect()).collect::<Vec<Vec<Vec<i64>>>>()
        );
        let colour = |name: &str| -> Vec<(Option<PaletteEntry>, [f64; 4], f64)> {
            let g = back.glyph(name).unwrap();
            g.layers.iter().filter(|l| !l.is_master_layer()).map(|l| (l.info.attrs.color_palette, group_bounds(&l.shapes), l.width)).collect()
        };
        assert_eq!(
            colour("A"),
            vec![
                (Some(PaletteEntry::Index(1)), [0.0, 0.0, 500.0, 500.0], 600.0),
                (Some(PaletteEntry::Foreground), [100.0, 100.0, 400.0, 300.0], 600.0),
            ]
        );
        assert_eq!(colour("B"), vec![(Some(PaletteEntry::Index(0)), [50.0, 0.0, 250.0, 700.0], 600.0)]);
        // The layer glyphs are gone, from the glyphs and from the recorded glyph order.
        assert!(
            back.glyphs.as_arcs().iter().all(|g| !g.name.contains(".color")),
            "{:?}",
            back.glyphs.as_arcs().iter().map(|g| &g.name).collect::<Vec<_>>()
        );
        let order = format!("{:?}", back.extra.get(Family::Glyphs, "customParameters"));
        assert!(!order.contains(".color"), "{order}");
        assert!(!d.warnings.iter().any(|w| w.contains("COLR") || w.contains("CPAL")), "{:?}", d.warnings);
        back.check().unwrap();
    }

    /// Layer glyphs leave the document, and what the font says by glyph id still arrives: feature
    /// code, kerning and anchors.
    #[test]
    fn a_palette_font_keeps_its_features_kerning_and_anchors() {
        use glyphcraft_model::{Anchor, KernFirst, MasterKerning};
        let mut f = Font::new("Colour Layout");
        let master = f.masters[0].id.clone();
        Arc::make_mut(&mut f.info).params.set(COLOR_PALETTES, palettes_value(&[vec![[255, 0, 0, 255], [0, 0, 255, 255]]]));
        f.add_glyph("acutecomb", vec![0x301], 0.0).unwrap();
        for (name, id) in [("A", "a0"), ("B", "b0")] {
            let mut g = f.glyph_mut(name).unwrap();
            g.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 500.0, 500.0)));
            g.layers.push(palette_layer(&master, id, PaletteEntry::Index(1), [0.0, 0.0, 500.0, 500.0]));
        }
        f.glyph_mut("A").unwrap().layers[0].anchors.push(Anchor::new("top", 250.0, 700.0));
        f.glyph_mut("acutecomb").unwrap().layers[0].anchors.push(Anchor::new("_top", 0.0, 500.0));
        Arc::make_mut(&mut f.features).features.push(Snippet { name: "liga".into(), code: "sub A B by C;".into(), ..Default::default() });
        let pairs = vec![KernFirst { first: "A".into(), seconds: vec![("B".into(), -40.0)] }];
        Arc::make_mut(&mut f.kerning).ltr.0.push(MasterKerning { master, firsts: pairs });
        let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
        let d = crate::decompile(&bytes, None).unwrap();

        assert!(d.font.glyphs.as_arcs().iter().all(|g| !g.name.contains(".color")), "the layer glyphs are gone");
        let liga = d.font.features.features.iter().find(|s| s.name == "liga").map(|s| s.code.clone()).unwrap_or_default();
        assert!(liga.contains("sub A B by C;"), "{liga} {:?}", d.warnings);
        assert!(d.font.glyph("A").unwrap().layers[0].anchors.iter().any(|a| a.name == "top" && a.y == 700.0), "{:?}", d.warnings);
        assert!(!d.font.kerning.is_empty());
        assert!(!d.warnings.iter().any(|w| w.contains("glyph count")), "{:?}", d.warnings);
        d.font.check().unwrap();
    }

    /// A layer glyph the feature code names stays, so the code still compiles.
    #[test]
    fn a_layer_glyph_the_features_name_stays_a_glyph() {
        let mut f = Font::new("Named Layer");
        let mut layers: LayerGlyphs = [(1, "part"), (2, "piece"), (3, "loose")].map(|(g, n)| (g, n.to_string())).into();
        for name in ["part", "piece", "loose"] {
            f.add_glyph(name, vec![], 0.0).unwrap();
        }
        f.glyph_mut("part").unwrap().layers[0].shapes.push(Shape::Component(glyphcraft_model::Component::new("piece", 0.0, 0.0)));
        keep_named(&f, &mut layers, &HashSet::from([1]));
        assert_eq!(layers.values().map(String::as_str).collect::<Vec<_>>(), ["loose"], "`piece` is a component of `part`");
        remove_layer_glyphs(&mut f, &layers);
        assert!(f.glyph("part").is_some() && f.glyph("piece").is_some() && f.glyph("loose").is_none());
    }

    fn layer_font() -> (Font, Vec<String>) {
        let mut f = Font::new("Paints");
        let master = f.masters[0].id.clone();
        let mut lg = Glyph::new("base.color0");
        let mut l = Layer::new(master.as_str(), 0.0);
        l.shapes.push(Shape::Path(Path::rect(100.0, 0.0, 300.0, 200.0)));
        lg.layers.push(l);
        f.glyphs.push(lg);
        let mut base = Glyph::new("base");
        base.layers.push(Layer::new(master.as_str(), 700.0));
        f.glyphs.push(base);
        let names = f.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect();
        (f, names)
    }

    #[test]
    fn version_one_paints_become_a_full_colour_layer_with_gradients_in_bounding_box_fractions() {
        let (f, names) = layer_font();
        let lg = u32::try_from(names.iter().position(|n| n == "base.color0").unwrap()).unwrap();
        let stops = vec![Stop { offset: 0.0, index: 0, alpha: 1.0 }, Stop { offset: 1.0, index: FOREGROUND, alpha: 0.5 }];
        let mut nodes = 0;
        let mut fill = |fill: Fill| -> ShapeAttrs {
            let layers = color_layers(&f, "base", &names, &[Item { glyph: lg, fill, transform: Affine::IDENTITY }], &mut nodes).unwrap();
            assert_eq!(layers.len(), 1);
            let l = &layers[0];
            assert!(l.info.attrs.full_color && l.info.attrs.color_palette.is_none());
            assert_eq!(l.width, 700.0);
            let Shape::Path(p) = &l.shapes[0] else { panic!("a path") };
            p.info.attrs.clone()
        };

        let linear = fill(Fill::Linear { p0: (100.0, 0.0), p1: (300.0, 200.0), stops: stops.clone(), extend: Extend::Reflect });
        let g = linear.gradient.unwrap();
        let GradientKind::Linear { start, end } = g.kind else { panic!("{:?}", g.kind) };
        assert_eq!((start.x, start.y, end.x, end.y), (0.0, 0.0, 1.0, 1.0));
        assert_eq!(g.extend, Extend::Reflect);
        assert_eq!(g.stops[1].color, Color::Palette { index: FOREGROUND, alpha: 0.5 });
        assert!(linear.fill_color.is_none());

        // A layer glyph made of components has the box they draw: the rectangle moved by (1000, 0).
        let mut composite = Glyph::new("composite");
        let mut l = Layer::new(f.masters[0].id.as_str(), 0.0);
        l.shapes.push(Shape::Component(glyphcraft_model::Component::new("base.color0", 1000.0, 0.0)));
        composite.layers.push(l);
        let mut with_composite = f.clone();
        with_composite.glyphs.push(composite);
        let group = with_composite.glyph("composite").unwrap().layers[0].shapes.clone();
        assert_eq!(run_bounds(&with_composite, &f.masters[0].id, &group), [1100.0, 0.0, 1300.0, 200.0]);

        let radial = fill(Fill::Radial {
            c0: (200.0, 100.0),
            r0: 0.0,
            c1: (200.0, 100.0),
            r1: 100.0,
            ellipse: Affine::IDENTITY,
            stops: stops.clone(),
            extend: Extend::Pad,
        });
        let GradientKind::Radial { start, end_radius, .. } = radial.gradient.unwrap().kind else { panic!("radial") };
        assert_eq!((start.x, start.y, end_radius), (0.5, 0.5, 0.5));

        let sweep = fill(Fill::Sweep { center: (100.0, 200.0), start: 30.0, end: 120.0, stops, extend: Extend::Pad });
        let GradientKind::Conic { center, start_angle, angle, .. } = sweep.gradient.unwrap().kind else { panic!("conic") };
        assert_eq!((center.x, center.y, start_angle, angle), (0.0, 1.0, 30.0, 90.0));

        // A translucent solid fill keeps its alpha in a full-colour layer.
        let solid = fill(Fill::Solid { index: 1, alpha: 0.25 });
        assert_eq!(solid.fill_color, Some(Color::Palette { index: 1, alpha: 0.25 }));

        // Opaque solid fills only: palette layers, one per layer glyph.
        let items = [Fill::Solid { index: 1, alpha: 1.0 }, Fill::Solid { index: FOREGROUND, alpha: 1.0 }].map(|fill| Item {
            glyph: lg,
            fill,
            transform: Affine::IDENTITY,
        });
        let layers = color_layers(&f, "base", &names, &items, &mut nodes).unwrap();
        let entries: Vec<_> = layers.iter().map(|l| (l.info.attrs.color_palette, l.info.name.clone())).collect();
        assert_eq!(entries, vec![(Some(PaletteEntry::Index(1)), Some("Color 1".into())), (Some(PaletteEntry::Foreground), Some("Color *".into()))]);
        assert_ne!(layers[0].id, layers[1].id);
    }

    #[test]
    fn paints_without_a_layer_form_are_reported_not_guessed() {
        let solid = || Brush::Solid { palette_index: 0, alpha: 1.0 };
        // The clip box around a whole glyph is fine.
        let mut c = Collect::default();
        c.push_clip_box(BoundingBox { x_min: 0.0, y_min: 0.0, x_max: 10.0, y_max: 10.0 });
        c.fill_glyph(GlyphId::new(3), None, solid());
        c.pop_clip();
        assert_eq!((c.items.len(), c.lost), (1, None));
        // A blend, a nested clip or an unclipped fill is not a layer.
        let mut c = Collect::default();
        c.push_layer(CompositeMode::SrcOver);
        c.fill_glyph(GlyphId::new(3), None, solid());
        assert!(c.lost.is_some());
        let mut c = Collect::default();
        c.push_clip_glyph(GlyphId::new(2));
        c.fill(solid());
        assert!(c.lost.is_some());
    }

    fn matrix(m: [f32; 6]) -> Transform {
        Transform { xx: m[0], yx: m[1], xy: m[2], yy: m[3], dx: m[4], dy: m[5] }
    }

    #[test]
    fn transformed_paints_open_with_moved_outlines_and_fills() {
        let (f, names) = layer_font();
        let lg = u32::try_from(names.iter().position(|n| n == "base.color0").unwrap()).unwrap();
        let pt = skrifa::raw::types::Point::new;
        let line = [
            skrifa::color::ColorStop { offset: 0.0, palette_index: 0, alpha: 1.0 },
            skrifa::color::ColorStop { offset: 1.0, palette_index: 1, alpha: 1.0 },
        ];
        let mut nodes = 0;
        let first_path = |items: &[Item], nodes: &mut usize| {
            let layers = color_layers(&f, "base", &names, items, nodes).unwrap();
            let Shape::Path(p) = &layers[0].shapes[0] else { panic!("a path") };
            p.clone()
        };

        // A PaintTranslate around the PaintGlyph moves the outline: the layer glyph's rectangle
        // (100,0)–(300,200) opens 50 right and 20 up.
        let mut c = Collect::default();
        c.push_transform(matrix([1.0, 0.0, 0.0, 1.0, 50.0, 20.0]));
        c.fill_glyph(GlyphId::new(lg), None, Brush::Solid { palette_index: 0, alpha: 1.0 });
        c.pop_transform();
        assert_eq!((c.items.len(), c.lost), (1, None));
        let moved = first_path(&c.items, &mut nodes);
        assert_eq!(group_bounds(&[Shape::Path(moved)]), [150.0, 20.0, 350.0, 220.0]);

        // A transformation between the PaintGlyph and its brush moves the fill only: a linear
        // gradient scaled 2× keeps its outline and doubles its end points.
        let mut c = Collect::default();
        let brush = Brush::LinearGradient { p0: pt(100.0, 0.0), p1: pt(150.0, 100.0), color_stops: &line, extend: skrifa::color::Extend::Pad };
        c.fill_glyph(GlyphId::new(lg), Some(matrix([2.0, 0.0, 0.0, 2.0, 0.0, 0.0])), brush);
        assert_eq!(c.lost, None);
        assert_eq!(c.items[0].transform, Affine::IDENTITY);
        let Fill::Linear { p0, p1, .. } = &c.items[0].fill else { panic!("{:?}", c.items[0].fill) };
        assert_eq!((*p0, *p1), ((200.0, 0.0), (300.0, 200.0)));

        // A linear gradient squashed vertically keeps its colour bands at right angles to the
        // squashed vector: (0,0)–(100,100) halved in y has its band of offset 1 through (100,50),
        // so the end point lies on the line x + 2y = 200 along the direction (1, 2).
        let mut c = Collect::default();
        let brush = Brush::LinearGradient { p0: pt(0.0, 0.0), p1: pt(100.0, 100.0), color_stops: &line, extend: skrifa::color::Extend::Pad };
        c.fill_glyph(GlyphId::new(lg), Some(matrix([1.0, 0.0, 0.0, 0.5, 0.0, 0.0])), brush);
        let Fill::Linear { p1, .. } = &c.items[0].fill else { panic!("{:?}", c.items[0].fill) };
        assert!((p1.0 - 40.0).abs() < 1e-9 && (p1.1 - 80.0).abs() < 1e-9, "{p1:?}");

        // A turned radial gradient maps its centres; a uniform scale scales its radii, so in the
        // turned outline's square box the circles open with radii 10 and 40 of its 400 width.
        let mut c = Collect::default();
        c.push_transform(matrix([0.0, 2.0, -2.0, 0.0, 0.0, 0.0]));
        let brush =
            Brush::RadialGradient { c0: pt(10.0, 0.0), r0: 5.0, c1: pt(10.0, 0.0), r1: 20.0, color_stops: &line, extend: skrifa::color::Extend::Pad };
        c.fill_glyph(GlyphId::new(lg), None, brush);
        c.pop_transform();
        assert_eq!(c.lost, None);
        let Fill::Radial { c0, .. } = &c.items[0].fill else { panic!("{:?}", c.items[0].fill) };
        assert!(c0.0.abs() < 1e-9 && (c0.1 - 20.0).abs() < 1e-9, "{c0:?}");
        let turned = first_path(&c.items, &mut nodes);
        assert_eq!(group_bounds(&[Shape::Path(turned.clone())]), [-400.0, 200.0, 0.0, 600.0]);
        let Some(GradientKind::Radial { start_radius, end_radius, angle, .. }) = turned.info.attrs.gradient.clone().map(|g| g.kind) else {
            panic!("radial")
        };
        assert!((start_radius - 0.025).abs() < 1e-9 && (end_radius - 0.1).abs() < 1e-9 && angle == 0.0, "{start_radius} {end_radius} {angle}");

        // A mirrored sweep runs the other way round with its stops reversed.
        let mut c = Collect::default();
        let brush =
            Brush::SweepGradient { c0: pt(0.0, 0.0), start_angle: 0.0, end_angle: 90.0, color_stops: &line, extend: skrifa::color::Extend::Pad };
        let plain = Fill::from_brush(&brush).unwrap();
        c.fill_glyph(GlyphId::new(lg), Some(matrix([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0])), brush);
        let (Fill::Sweep { start: s0, end: e0, stops: st0, .. }, Fill::Sweep { start, end, stops, .. }) = (&plain, &c.items[0].fill) else {
            panic!("{:?}", c.items[0].fill)
        };
        assert!(((end - start) - (e0 - s0)).abs() < 1e-9, "the sweep keeps its span");
        assert!((end.rem_euclid(360.0) - (180.0 - s0).rem_euclid(360.0)).abs() < 1e-6, "{s0} {e0} -> {start} {end}");
        assert_eq!(stops[0].index, st0[1].index);
    }

    #[test]
    fn the_end_stops_an_export_adds_to_a_repeating_gradient_are_taken_off() {
        let at = |offset: f64, index: u16| Stop { offset, index, alpha: 1.0 };
        let read = |stops: Vec<Stop>, extend: Extend| {
            let mut attrs = ShapeAttrs::default();
            let fill = Fill::Linear { p0: (0.0, 0.0), p1: (100.0, 0.0), stops, extend };
            set_fill(&mut attrs, &fill, [0.0, 0.0, 100.0, 100.0]).map(|()| attrs.gradient.unwrap().stops.iter().map(|s| s.offset).collect::<Vec<_>>())
        };
        let line = || vec![at(0.0, 0), at(0.25, 0), at(0.75, 1), at(1.0, 1)];
        assert_eq!(read(line(), Extend::Repeat).unwrap(), [0.25, 0.75]);
        assert_eq!(read(line(), Extend::Reflect).unwrap(), [0.25, 0.75]);
        assert_eq!(read(line(), Extend::Pad).unwrap(), [0.0, 0.25, 0.75, 1.0]);
        // End stops in a colour of their own, and the last two stops of a line, stay.
        assert_eq!(read(vec![at(0.0, 1), at(0.25, 0), at(1.0, 1)], Extend::Repeat).unwrap(), [0.0, 0.25, 1.0]);
        assert_eq!(read(vec![at(0.0, 0), at(1.0, 0)], Extend::Repeat).unwrap(), [0.0, 1.0]);
        // The most stops a gradient holds, and the two the export added.
        let many = |n: u16| {
            let mut stops = vec![at(0.0, 0)];
            stops.extend((0..n).map(|i| at(0.25 + f64::from(i) / 1024.0, i)));
            stops.push(at(1.0, n - 1));
            stops
        };
        assert_eq!(read(many(256), Extend::Repeat).unwrap().len(), MAX_STOPS);
        assert!(read(many(256), Extend::Pad).is_err() && read(many(257), Extend::Repeat).is_err());
    }

    #[test]
    fn squashed_or_skewed_radial_gradients_are_reported() {
        let line = [skrifa::color::ColorStop { offset: 0.0, palette_index: 0, alpha: 1.0 }];
        let radial = || Brush::RadialGradient {
            c0: skrifa::raw::types::Point::new(0.0, 0.0),
            r0: 0.0,
            c1: skrifa::raw::types::Point::new(0.0, 0.0),
            r1: 10.0,
            color_stops: &line,
            extend: skrifa::color::Extend::Pad,
        };
        // Skewed with its outline, the gradient's ellipse no longer has the box's proportions.
        let (f, names) = layer_font();
        let lg = u32::try_from(names.iter().position(|n| n == "base.color0").unwrap()).unwrap();
        let mut c = Collect::default();
        c.push_transform(matrix([1.0, 0.0, 0.5, 1.0, 0.0, 0.0]));
        c.fill_glyph(GlyphId::new(lg), None, radial());
        c.pop_transform();
        assert_eq!((c.items.len(), c.lost), (1, None));
        let mut nodes = 0;
        assert_eq!(
            color_layers(&f, "base", &names, &c.items, &mut nodes).err(),
            Some("a radial gradient whose ellipse does not have its box's proportions")
        );
        // A transformation that flattens the glyph is reported too.
        let mut c = Collect::default();
        c.push_transform(matrix([1.0, 0.0, 0.0, 0.0, 0.0, 0.0]));
        c.fill_glyph(GlyphId::new(3), None, Brush::Solid { palette_index: 0, alpha: 1.0 });
        assert!(c.lost.is_some());
    }

    #[test]
    fn radial_ellipses_open_when_they_have_their_box_proportions() {
        // An ellipse half as tall as it is wide, turned 30°, in a box twice as wide as it is tall.
        let wide = [0.0, 0.0, 400.0, 200.0];
        let turned = Affine::rotate(30f64.to_radians()) * Affine::scale_non_uniform(1.0, 0.5);
        let (r0, r1, angle, circle) = radial_shape((200.0, 100.0), 0.0, (250.0, 100.0), 100.0, turned, wide).unwrap();
        assert!(!circle && r0 == 0.0 && (r1 - 0.25).abs() < 1e-9 && (angle - 30.0).abs() < 1e-6, "{r0} {r1} {angle}");
        // In a tall box the ellipse's long axis runs across the gradient's angle.
        let tall = [0.0, 0.0, 200.0, 400.0];
        let (_, r1, angle, _) = radial_shape((100.0, 200.0), 0.0, (100.0, 200.0), 100.0, Affine::scale_non_uniform(1.0, 2.0), tall).unwrap();
        assert!((r1 - 0.5).abs() < 1e-9 && angle.abs() < 1e-6, "{r1} {angle}");
        // Circles open as they are in a square box, and in a wide box as the version 3 form; any
        // other circle there keeps its radius as a fraction of the width and is marked.
        let square = [0.0, 0.0, 200.0, 200.0];
        assert_eq!(radial_shape((100.0, 100.0), 0.0, (100.0, 100.0), 50.0, Affine::IDENTITY, square), Ok((0.0, 0.25, 0.0, false)));
        let far = 200f64.hypot(100.0);
        assert_eq!(radial_shape((200.0, 100.0), 0.0, (200.0, 100.0), far, Affine::IDENTITY, wide), Ok((0.0, 0.0, 0.0, false)));
        assert_eq!(radial_shape((200.0, 100.0), 0.0, (200.0, 100.0), 50.0, Affine::IDENTITY, wide), Ok((0.0, 0.125, 0.0, true)));
        // A skewed ellipse has no box's proportions.
        let skew = Affine::new([1.0, 0.0, 0.5, 1.0, 0.0, 0.0]);
        assert!(radial_shape((200.0, 100.0), 0.0, (200.0, 100.0), 50.0, skew, wide).is_err());
        assert!(radial_shape((100.0, 100.0), 0.0, (100.0, 100.0), 50.0, skew, square).is_err());
    }

    /// A circle of any radius on a wide outline, the usual gradient of a colour font made
    /// elsewhere, keeps its colour layer and compiles back to the same circle.
    #[test]
    fn a_circular_gradient_on_a_wide_outline_stays_a_circle() {
        let mut f = Font::new("Circle Back");
        let master = f.masters[0].id.clone();
        Arc::make_mut(&mut f.info).params.set(COLOR_PALETTES, palettes_value(&[vec![[255, 0, 0, 255], [0, 0, 255, 255]]]));
        let centre = glyphcraft_geom::Point::new(0.5, 0.5);
        let to_the_corner = Gradient {
            kind: GradientKind::Radial { start: centre, end: centre, start_radius: 0.0, end_radius: 0.0, angle: 0.0, circle: false },
            stops: vec![ColorStop { offset: 0.0, color: color(0, 1.0) }, ColorStop { offset: 1.0, color: color(1, 1.0) }],
            extend: Extend::Pad,
        };
        {
            let mut a = f.glyph_mut("A").unwrap();
            a.layers[0].width = 600.0;
            a.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 100.0, 500.0, 300.0)));
            let mut l = Layer::new(master.as_str(), 600.0);
            l.id = "a-colour".into();
            l.info.attrs.full_color = true;
            let mut p = Path::rect(100.0, 100.0, 500.0, 300.0);
            p.info.attrs.gradient = Some(to_the_corner);
            l.shapes = vec![Shape::Path(p)];
            a.layers.push(l);
        }
        let mut bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
        let radii = |bytes: &[u8]| {
            let d = crate::decompile(bytes, None).unwrap();
            let glyph = d.font.glyph("A").unwrap();
            let layer = glyph.layers.iter().find(|l| l.info.attrs.full_color).unwrap_or_else(|| panic!("no color layer: {:?}", d.warnings));
            let Shape::Path(p) = &layer.shapes[0] else { panic!("a path") };
            let Some(GradientKind::Radial { start_radius, end_radius, circle, .. }) = p.info.attrs.gradient.as_ref().map(|g| g.kind) else {
                panic!("{:?}", p.info.attrs)
            };
            (start_radius, end_radius, circle, d.font)
        };
        let (r0, r1, circle, _) = radii(&bytes);
        assert_eq!((r0, r1, circle), (0.0, 0.0, false), "the version 3 form is exact");

        // The PaintRadialGradient: x0, y0, r0, x1, y1 and r1, the corner's distance 224. A radius
        // of 100 in its place is a circle that is not the version 3 form.
        let paint: Vec<u8> = [300u16, 200, 0, 300, 200, 224].iter().flat_map(|v| v.to_be_bytes()).collect();
        let at: Vec<usize> = (0..bytes.len()).filter(|&i| bytes[i..].starts_with(&paint)).collect();
        assert_eq!(at.len(), 1, "one radial paint");
        bytes[at[0] + 10..at[0] + 12].copy_from_slice(&100u16.to_be_bytes());
        let (r0, r1, circle, opened) = radii(&bytes);
        assert_eq!((r0, r1, circle), (0.0, 0.25, true));

        // It exports as the same circle, with no transform squashing it.
        let again = compile_ttf(&opened, &Options::default()).unwrap().bytes;
        let circle_of_100: Vec<u8> = [300u16, 200, 0, 300, 200, 100].iter().flat_map(|v| v.to_be_bytes()).collect();
        assert_eq!(again.windows(circle_of_100.len()).filter(|w| *w == circle_of_100.as_slice()).count(), 1);
        let (_, r1, circle, _) = radii(&again);
        assert!(circle && r1 == 0.25, "written without a transform: {circle} {r1}");
    }

    /// A version 4 radial gradient with radii on a wide path compiles to circles drawn through a
    /// transform and opens back to the same gradient.
    #[test]
    fn a_turned_elliptical_radial_gradient_survives_compile_and_open() {
        let mut f = Font::new("Ellipse Back");
        let master = f.masters[0].id.clone();
        Arc::make_mut(&mut f.info).params.set(COLOR_PALETTES, palettes_value(&[vec![[255, 0, 0, 255], [0, 0, 255, 255]]]));
        let radial = Gradient {
            kind: GradientKind::Radial {
                start: glyphcraft_geom::Point::new(0.5, 0.5),
                end: glyphcraft_geom::Point::new(0.6, 0.5),
                start_radius: 0.05,
                end_radius: 0.4,
                angle: 30.0,
                circle: false,
            },
            stops: vec![ColorStop { offset: 0.0, color: color(0, 1.0) }, ColorStop { offset: 1.0, color: color(1, 1.0) }],
            extend: Extend::Pad,
        };
        {
            let mut a = f.glyph_mut("A").unwrap();
            a.layers[0].width = 600.0;
            a.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 100.0, 500.0, 300.0)));
            let mut l = Layer::new(master.as_str(), 600.0);
            l.id = "a-colour".into();
            l.info.attrs.full_color = true;
            let mut p = Path::rect(100.0, 100.0, 500.0, 300.0);
            p.info.attrs.gradient = Some(radial);
            l.shapes = vec![Shape::Path(p)];
            a.layers.push(l);
        }
        let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
        let d = crate::decompile(&bytes, None).unwrap();
        let back = d.font.glyph("A").unwrap();
        let colour: Vec<&Layer> = back.layers.iter().filter(|l| !l.is_master_layer()).collect();
        assert_eq!(colour.len(), 1, "one full-color layer: {:?}", d.warnings);
        let Shape::Path(p) = &colour[0].shapes[0] else { panic!("a path") };
        let Some(GradientKind::Radial { start, end, start_radius, end_radius, angle, circle }) = p.info.attrs.gradient.as_ref().map(|g| g.kind)
        else {
            panic!("{:?}", p.info.attrs)
        };
        let near = |a: f64, b: f64| (a - b).abs() < 0.01;
        assert!(near(start.x, 0.5) && near(start.y, 0.5) && near(end.x, 0.6) && near(end.y, 0.5), "{start:?} {end:?}");
        assert!(near(start_radius, 0.05) && near(end_radius, 0.4), "{start_radius} {end_radius}");
        assert!((angle - 30.0).abs() < 0.5, "{angle}");
        assert!(!circle, "an ellipse of the box");
    }

    #[test]
    fn path_bounds_include_curve_extremes() {
        let n = Node::new;
        let cubic = Path::new(
            true,
            vec![n(0.0, 0.0, NodeKind::Line), n(0.0, 100.0, NodeKind::OffCurve), n(100.0, 100.0, NodeKind::OffCurve), n(100.0, 0.0, NodeKind::Curve)],
        );
        assert_eq!(group_bounds(&[Shape::Path(cubic)]), [0.0, 0.0, 100.0, 75.0]);
        let quad = Path::new(true, vec![n(0.0, 0.0, NodeKind::Line), n(50.0, 100.0, NodeKind::OffCurve), n(100.0, 0.0, NodeKind::QCurve)]);
        assert_eq!(group_bounds(&[Shape::Path(quad)]), [0.0, 0.0, 100.0, 50.0]);
    }

    /// What GlyphCraft's COLR version 1 writer makes of a full-colour layer opens back to the same
    /// paints: gradient positions are fractions of the curve bounds of each layer glyph's outline
    /// on both sides.
    #[test]
    fn a_full_colour_layer_with_gradients_survives_compile_and_open() {
        let mut f = Font::new("Gradient Back");
        let master = f.masters[0].id.clone();
        Arc::make_mut(&mut f.info).params.set(COLOR_PALETTES, palettes_value(&[vec![[255, 0, 0, 255], [0, 0, 255, 255]]]));
        let linear = |start: (f64, f64), end: (f64, f64), first: u16| Gradient {
            kind: GradientKind::Linear { start: glyphcraft_geom::Point::new(start.0, start.1), end: glyphcraft_geom::Point::new(end.0, end.1) },
            stops: vec![ColorStop { offset: 0.0, color: color(first, 1.0) }, ColorStop { offset: 1.0, color: color(1 - first, 0.5) }],
            extend: Extend::Reflect,
        };
        let shaded = linear((0.25, 0.5), (0.75, 1.0), 0);
        // A curve whose top (75) lies below its control points (100).
        let n = Node::new;
        let curved = linear((0.0, 0.0), (1.0, 1.0), 1);
        let conic = Gradient {
            kind: GradientKind::Conic { center: glyphcraft_geom::Point::new(0.5, 0.5), start_angle: 30.0, angle: 90.0, control_radius: 0.5 },
            stops: vec![ColorStop { offset: 0.0, color: color(0, 1.0) }, ColorStop { offset: 1.0, color: color(1, 0.5) }],
            extend: Extend::Pad,
        };
        let shapes = {
            let mut a = Path::rect(100.0, 100.0, 500.0, 400.0);
            a.info.attrs.gradient = Some(shaded.clone());
            let mut b = Path::rect(0.0, 0.0, 100.0, 100.0);
            b.info.attrs.fill_color = Some(color(1, 1.0));
            let mut c = Path::new(
                true,
                vec![
                    n(0.0, 0.0, NodeKind::Line),
                    n(0.0, 100.0, NodeKind::OffCurve),
                    n(100.0, 100.0, NodeKind::OffCurve),
                    n(100.0, 0.0, NodeKind::Curve),
                ],
            );
            c.info.attrs.gradient = Some(curved.clone());
            let mut d = Path::rect(200.0, 0.0, 400.0, 200.0);
            d.info.attrs.gradient = Some(conic.clone());
            vec![Shape::Path(a), Shape::Path(b), Shape::Path(c), Shape::Path(d)]
        };
        {
            let mut a = f.glyph_mut("A").unwrap();
            a.layers[0].width = 600.0;
            a.layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 500.0, 400.0)));
            let mut l = Layer::new(master.as_str(), 600.0);
            l.id = "a-colour".into();
            l.info.attrs.full_color = true;
            l.shapes = shapes;
            a.layers.push(l);
        }
        let bytes = compile_ttf(&f, &Options::default()).unwrap().bytes;
        let d = crate::decompile(&bytes, None).unwrap();
        let back = d.font.glyph("A").unwrap();
        let colour: Vec<&Layer> = back.layers.iter().filter(|l| !l.is_master_layer()).collect();
        assert_eq!(colour.len(), 1, "one full-color layer");
        assert!(colour[0].info.attrs.full_color);
        let paths: Vec<(&ShapeAttrs, [f64; 4])> = colour[0]
            .shapes
            .iter()
            .map(|s| match s {
                Shape::Path(p) => (&p.info.attrs, group_bounds(std::slice::from_ref(s))),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(paths.len(), 4);
        assert_eq!(paths[0].1, [100.0, 100.0, 500.0, 400.0]);
        assert_eq!((paths[0].0.gradient.as_ref(), paths[0].0.fill_color), (Some(&shaded), None));
        assert_eq!((paths[1].0.gradient.as_ref(), paths[1].0.fill_color), (None, Some(color(1, 1.0))));
        let Some(Gradient { kind: GradientKind::Linear { start, end }, stops, extend }) = &paths[2].0.gradient else { panic!("{:?}", paths[2].0) };
        let near = |a: f64, b: f64| (a - b).abs() < 0.02;
        assert!(near(start.x, 0.0) && near(start.y, 0.0) && near(end.x, 1.0) && near(end.y, 1.0), "{start:?} {end:?}");
        assert_eq!((stops, *extend), (&curved.stops, Extend::Reflect));
        // The sweep keeps its counter-clockwise direction and its stop order.
        let Some(Gradient { kind: GradientKind::Conic { center, start_angle, angle, .. }, stops, extend }) = &paths[3].0.gradient else {
            panic!("{:?}", paths[3].0)
        };
        assert!(near(center.x, 0.5) && near(center.y, 0.5), "{center:?}");
        assert!((start_angle - 30.0).abs() < 0.05 && (angle - 90.0).abs() < 0.05, "{start_angle} {angle}");
        assert_eq!((stops, *extend), (&conic.stops, Extend::Pad));
    }
}
