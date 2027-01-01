//! A font scaled to a new units-per-em: every value measured in font units, as the
//! `font.info.scaleToUnitsPerEm` row's guess lists them, multiplied by `new / old` and rounded to
//! the font's grid (no rounding when the grid step is 0).
//!
//! | Scaled | Kept |
//! |---|---|
//! | nodes of every path, in every layer and background, with their higher-order interpolation points and centres | component scales, rotations and slants, interpolation timings |
//! | component offsets | italic angles, smart-component values |
//! | anchors, layer and master guides (their positions, thickness and markers) | guide angles and magnetism (screen points) |
//! | hint positions and widths (`place`), the place of a cap along the stem | hint node references, the width that names a ghost hint's kind |
//! | annotation positions and widths | number values (`Font::numbers`) |
//! | placed images (position and size) | image crops (in image pixels) |
//! | advance widths, vertical widths and origins | percentages and ratios |
//! | stroke widths and heights, also those written as text, and a node's own; shadow offsets and blurs | gradients (fractions of the shape's box), raw shapes of another family, or with data that does not read |
//! | master metric positions and overshoots, zones, stem widths | |
//! | raw shapes as stored (shape groups, quartic, Hobby and spiral paths) | |
//! | kerning in every direction, contextual kerning | |
//! | the lengths in metrics keys: constants, offsets, heights (`=H+20`, `=n@200`) | their factors and divisors (`=H*0.5`) |
//! | parameters whose catalogue entry has [`crate::ParamSpec::units`] (font, masters, exports), a script before the number (`greek: 705`) kept; the UFO lengths without an entry (caret offsets, blue and stem lists, default and nominal widths); a UFO's `post` underline position | how a step works: grid and keyboard steps, the curve error, the units in one point |
//! | the zones of Family Alignment Zones and TTFZones, the widths of TTFStems | their names, filters, alignments and deltas (pixels at a size) |
//! | the control values of `cvt Table`, whole numbers whatever the grid | one that would leave the table's range, which is no length of the font |
//! | the hinting values of a CID font's sub-fonts, by the same names as the parameters; the edited hint values of each script | |
//! | the constants of the `MATH` table, the connectors of its glyph assemblies | its three percentages |
//! | | numbers inside texts: feature code (reported when it has positions), Filter and PreFilter strings, the TrueType autohinter's options and control instructions ([`unscaled_texts`]), expressions of anchors and strokes |
//!
//! A scaling that would move any value past [`crate::MAX_SCALED_COORDINATE`] is refused, and the
//! font is unchanged. The factor is `units_per_em / font.units_per_em`, always finite.
//!
//! A raw shape ([`RawShape`], `.glyphs` syntax) is scaled in its stored form: the first two
//! numbers of each node in `nodes` (an array per node, or version 2's `"x y TYPE"` text), `pos`,
//! the offset of `transform`, `strokeWidth` and `strokeHeight` in `attr`, and the same keys in
//! nested `shapes`, `paths` and `components` to [`MAX_RAW_DEPTH`]. A raw shape with any of those
//! in a form that does not read is kept as it was and reported in the warnings.
//!
//! A stroke width or height that would round to 0 keeps its unrounded value, so a thin stroke
//! stays a stroke; shadows are not rounded.
//!
//! [`Scaler`] does the same for glyphs, layers and attributes on their way into a font of another
//! units per em (the paste commands).
//!
//! Rows: `font.info.scaleToUnitsPerEm`, `fontInfo.unitsPerEm.resizeTrick` (M7.4); the `Scale to
//! UPM` parameter at export (`engine/src/export_steps.rs`, M7.10).

use std::cell::{Cell, OnceCell};
use std::sync::Arc;

use glyphcraft_geom::{Affine, grid_step, round_to_grid};
use glyphcraft_model::attach::map_cap_place;
use glyphcraft_model::drawing::{self, Change, NodeAt, NoteMut, PartAt};
use glyphcraft_model::fc_keys::FORM_FOR;
use glyphcraft_model::{
    Family, Font, Glyph, Guide, Hint, HoiCurve, KernTable, Layer, LayerSide, MetricId, MetricsKeys, Params, RawShape, ShapeAttrs, Transform,
    UserData, cid, guide_data, hint_groups, hint_place, metric, node_width,
};
use glyphcraft_plist::{Number, Str, Value};
use glyphcraft_spacing::{Field, Scope, parse_stored};

use crate::error::ScaleError;

/// How deep shapes nested inside a raw shape are followed; a raw shape nested deeper is kept as
/// it was and reported.
pub const MAX_RAW_DEPTH: usize = 64;

/// The underline an export writes for a font that states none, the same numbers at every size of the em.
const UNSTATED_UNDERLINE: [(&str, f64); 2] = [("underlinePosition", -100.0), ("underlineThickness", 50.0)];

/// States the underline that `scaled`, a font scaled from `units_per_em`, had without stating it: it would keep its numbers
/// and change against the letters. For fonts that are exported or go on as the document.
pub fn keep_underline(scaled: &mut Font, units_per_em: u16) {
    if scaled.units_per_em == units_per_em {
        return;
    }
    let factor = f64::from(scaled.units_per_em) / f64::from(units_per_em.max(1));
    for (name, value) in UNSTATED_UNDERLINE {
        let stated = scaled.info.params.get(name).is_some() || scaled.masters.iter().all(|m| m.params.get(name).is_some());
        if let Some(value) = Number::float((value * factor).round()).filter(|_| !stated) {
            Arc::make_mut(&mut scaled.info).params.set(name, Value::Number(value));
        }
    }
}

/// `font` with units per em `units_per_em` and every value in font units scaled to match.
pub fn scale_font(font: &Font, units_per_em: u16) -> Result<Font, ScaleError> {
    scale_font_reporting(font, units_per_em).map(|(font, _)| font)
}

/// [`scale_font`] with its warnings: the raw shapes kept at their old size, and feature code that
/// positions glyphs.
pub fn scale_font_reporting(font: &Font, units_per_em: u16) -> Result<(Font, Vec<String>), ScaleError> {
    let settings = &font.info.settings;
    let grid = grid_step(settings.grid_length.unwrap_or(1.0), settings.grid_sub_division.unwrap_or(1.0));
    let scaler = Scaler::between(font.units_per_em, units_per_em, grid)?;
    if units_per_em == font.units_per_em {
        return Ok((font.clone(), Vec::new()));
    }
    let mut out = font.clone();
    out.units_per_em = units_per_em;

    for i in 0..out.glyphs.len() {
        let Some(mut guard) = out.glyphs.get_mut_at(i) else { continue };
        let glyph: &mut Glyph = &mut guard;
        scaler.glyph(glyph)?;
        scaler.links(glyph, &|name| font.glyph(name).is_some())?;
    }

    let angles: Vec<MetricId> = font.metrics.iter().filter(|d| d.kind == metric::ITALIC_ANGLE).map(|d| d.id).collect();
    for (m, old) in Arc::make_mut(&mut out.masters).iter_mut().zip(font.masters.iter()) {
        let what = format!("master `{}`", font.master_label(old));
        let lengths: Vec<MetricId> = m.metric_values.keys().copied().filter(|id| !angles.contains(id)).collect();
        for id in lengths {
            let Some(v) = m.metric_values.on_mut(id) else { continue };
            v.pos = scaler.len(v.pos, &what)?;
            v.over = scaler.len(v.over, &what)?;
        }
        for z in &mut m.zones {
            z.pos = scaler.len(z.pos, &what)?;
            z.size = scaler.len(z.size, &what)?;
        }
        for s in m.stem_values.values_mut() {
            *s = scaler.len(*s, &what)?;
        }
        for g in &mut m.guides {
            scaler.guide(g, &what)?;
        }
        scaler.params(&mut m.params, &what)?;
        scaler.font_data(&mut m.user_data, &what)?;
    }

    if !out.instances.is_empty() {
        for (i, inst) in Arc::make_mut(&mut out.instances).iter_mut().enumerate() {
            let what = if inst.name.is_empty() { format!("instance #{i}") } else { format!("instance `{}`", inst.name) };
            scaler.params(&mut inst.params, &what)?;
        }
    }

    if !out.info.params.is_empty() {
        scaler.params(&mut Arc::make_mut(&mut out.info).params, "the font")?;
    }
    if FONT_DATA_KEYS.iter().any(|key| out.info.user_data.get(key).is_some()) {
        scaler.font_data(&mut Arc::make_mut(&mut out.info).user_data, "the font")?;
    }

    if !out.kerning.is_empty() {
        let k = Arc::make_mut(&mut out.kerning);
        for table in [&mut k.ltr, &mut k.rtl, &mut k.vertical] {
            scaler.kern_table(table)?;
        }
        for c in &mut k.context {
            let what = format!("contextual kerning `{}`", c.context);
            for (_, v) in &mut c.values {
                *v = scaler.len(*v, &what)?;
            }
        }
    }
    let mut warnings = scaler.warnings();
    if positions_in_features(&out) {
        warnings.push("the feature code positions glyphs with numbers of its own, which were not scaled".into());
    }
    Ok((out, warnings))
}

/// Whether enabled feature code that is not generated holds a positioning rule or a named value or
/// anchor, which are written in font units.
fn positions_in_features(font: &Font) -> bool {
    let f = &font.features;
    f.prefixes.iter().chain(&f.features).filter(|s| !s.disabled && !s.automatic).any(|s| {
        s.code
            .lines()
            .map(|line| line.split('#').next().unwrap_or(""))
            .flat_map(|line| line.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '@' | '\\'))))
            .any(|word| matches!(word, "pos" | "position" | "valueRecordDef" | "anchorDef"))
    })
}

/// Parameters whose text may hold font units among other numbers, and the filter steps that run
/// after a Scale to UPM.
const TEXTS: [&str; 4] = ["Filter", "PreFilter", "TTFAutohint options", "TTFAutohint control instructions"];

/// A warning for each kind of parameter of `font` whose text can hold distances that
/// [`scale_font`] leaves as written.
pub fn unscaled_texts(font: &Font) -> Vec<String> {
    let lists = || font.masters.iter().map(|m| &m.params).chain(font.instances.iter().map(|i| &i.params)).chain([&font.info.params]);
    TEXTS
        .iter()
        .filter(|name| lists().any(|p| p.0.iter().any(|p| p.name == **name)))
        .map(|name| format!("the {name} parameters keep their numbers; distances in them were not scaled"))
        .collect()
}

/// The UFO lib key of the underline position in `post`, a length kept in a master's user data.
const POST_UNDERLINE_POSITION: &str = "public.openTypePostUnderlinePosition";

/// The constants of the `MATH` table, a dictionary of numbers in a master's user data, and those
/// of them that are percentages.
const MATH_CONSTANTS: &str = "com.nagwa.MATHPlugin.constants";
const MATH_PERCENTAGES: [&str; 3] = ["ScriptPercentScaleDown", "ScriptScriptPercentScaleDown", "RadicalDegreeBottomRaisePercent"];
/// The variants and assemblies of a glyph in the `MATH` table, in its user data or its layer's;
/// each part of an assembly is `[glyph, flags, start connector, end connector]`.
const MATH_VARIANTS: &str = "com.nagwa.MATHPlugin.variants";
const MATH_ASSEMBLIES: [&str; 2] = ["hAssembly", "vAssembly"];

/// The keys [`Scaler::font_data`] scales.
const FONT_DATA_KEYS: [&str; 3] = [POST_UNDERLINE_POSITION, MATH_CONSTANTS, cid::FD_ARRAY_KEY];

/// The control values of a font hinted elsewhere: a list, or a text of whole numbers.
const CVT_TABLE: &str = "cvt Table";

/// The parameters that are a list of dictionaries, each with the keys of its lengths, in every
/// spelling the hinting settings read. Zones may be `{pos, size}` pairs too.
const ENTRY_LENGTHS: [(&str, &[&str]); 3] =
    [("Family Alignment Zones", &["pos", "position", "size"]), ("TTFZones", &["pos", "position", "size"]), ("TTFStems", &["width", "size"])];

/// UFO `fontinfo.plist` keys measured in units that are parameters here and have no catalogue
/// entry.
const UFO_LENGTHS: [&str; 10] = [
    "openTypeHheaCaretOffset",
    "openTypeVheaCaretOffset",
    "postscriptBlueValues",
    "postscriptOtherBlues",
    "postscriptFamilyBlues",
    "postscriptFamilyOtherBlues",
    "postscriptStemSnapH",
    "postscriptStemSnapV",
    "postscriptDefaultWidthX",
    "postscriptNominalWidthX",
];

/// The factor and the grid every value is scaled and rounded with.
pub struct Scaler {
    factor: f64,
    /// The grid step; 0 for no rounding.
    grid: f64,
    /// How many raw shapes were kept unscaled, and where the first one is.
    kept: Cell<usize>,
    first_kept: OnceCell<String>,
}

impl Scaler {
    /// Scales from one units per em to another and rounds to the grid step `grid` (0 for no
    /// rounding).
    pub fn between(from: u16, to: u16, grid: f64) -> Result<Self, ScaleError> {
        for units_per_em in [to, from] {
            if !crate::UPM_RANGE.contains(&units_per_em) {
                return Err(ScaleError::UnitsPerEm(u32::from(units_per_em)));
            }
        }
        Ok(Self { factor: f64::from(to) / f64::from(from), grid, kept: Cell::new(0), first_kept: OnceCell::new() })
    }

    /// The raw shapes kept at their old size, as a warning; empty when there were none.
    pub fn warnings(&self) -> Vec<String> {
        let kept = self.kept.get();
        if kept == 0 {
            return Vec::new();
        }
        let first = self.first_kept.get().map(String::as_str).unwrap_or("a glyph");
        vec![format!(
            "{kept} shape{s} kept at the old size because {its} stored data could not be read (the first in {first})",
            s = if kept == 1 { "" } else { "s" },
            its = if kept == 1 { "its" } else { "their" },
        )]
    }

    /// A length or coordinate scaled and rounded; `what` names its place in the refusal.
    pub fn len(&self, v: f64, what: &str) -> Result<f64, ScaleError> {
        self.within(round_to_grid(v * self.factor, self.grid), what)
    }

    /// A length scaled and not rounded.
    fn exact(&self, v: f64, what: &str) -> Result<f64, ScaleError> {
        self.within(v * self.factor, what)
    }

    fn within(&self, s: f64, what: &str) -> Result<f64, ScaleError> {
        if !s.is_finite() || s.abs() > crate::MAX_SCALED_COORDINATE {
            return Err(ScaleError::OutOfRange { what: what.to_string() });
        }
        // Rounding a small negative value gives -0, which writers would spell `-0`.
        Ok(if s == 0.0 { 0.0 } else { s })
    }

    /// A ratio (an image's scale) multiplied by the factor, not rounded.
    fn ratio(&self, v: f64, what: &str) -> Result<f64, ScaleError> {
        let s = v * self.factor;
        if s.is_finite() { Ok(s) } else { Err(ScaleError::OutOfRange { what: what.to_string() }) }
    }

    /// Every layer of `g`, and its assemblies in the `MATH` table.
    pub fn glyph(&self, g: &mut Glyph) -> Result<(), ScaleError> {
        if g.info.user_data.get(MATH_VARIANTS).is_some() {
            let what = format!("glyph `{}`", g.name);
            self.assemblies(&mut g.info.user_data, &what)?;
        }
        // The box a form of a letter was begun with.
        if g.info.user_data.get(FORM_FOR).is_some() {
            let what = format!("glyph `{}`", g.name);
            if let Some(Value::Dict(form)) = g.info.user_data.0.get_mut(FORM_FOR)
                && let Some(boxes) = form.get_mut("boxes")
            {
                self.number(boxes, &what, 0)?;
            }
        }
        for l in &mut g.layers {
            let what = format!("glyph `{}`, layer `{}`", g.name, l.id);
            self.layer(l, &what)?;
        }
        Ok(())
    }

    /// The lengths in the metrics keys of `g` and its layers (`=H+20`, `=64`, `=n@200`); `exists` says which glyphs the font of the
    /// keys has. A key that does not read stays as it is.
    pub fn links(&self, g: &mut Glyph, exists: &dyn Fn(&str) -> bool) -> Result<(), ScaleError> {
        let name = g.name.to_string();
        if !g.info.metrics_keys.is_empty() {
            self.keys(&mut g.info.metrics_keys, Scope::Glyph, exists, &name)?;
        }
        for l in &mut g.layers {
            if !l.info.metrics_keys.is_empty() {
                self.keys(&mut l.info.metrics_keys, Scope::Local, exists, &name)?;
            }
        }
        Ok(())
    }

    fn keys(&self, keys: &mut MetricsKeys, scope: Scope, exists: &dyn Fn(&str) -> bool, glyph: &str) -> Result<(), ScaleError> {
        for field in Field::ALL {
            let Some(text) = field.key_mut(keys) else { continue };
            let Ok(mut key) = parse_stored(text, scope, field, exists) else { continue };
            let mut scaled = false;
            for v in key.lengths_mut() {
                // The place it gives is rounded, so the key keeps fractions: they bring the old number back in the old units.
                *v = (self.exact(*v, &format!("a metrics key of glyph `{glyph}`"))? * 1000.0).round() / 1000.0;
                scaled = true;
            }
            if scaled {
                *text = key.stored();
            }
        }
        Ok(())
    }

    /// Everything `l` holds ([`glyphcraft_model::drawing`]); `what` names the layer in a refusal.
    pub fn layer(&self, l: &mut Layer, what: &str) -> Result<(), ScaleError> {
        let background = if l.info.background.is_some() { format!("{what} (background)") } else { String::new() };
        drawing::change_layer(l, &mut Scaling { scaler: self, what, background: &background })?;
        // Writing through an empty box would allocate one; most layers have no extra data.
        if l.info.user_data.get(MATH_VARIANTS).is_some() {
            self.assemblies(&mut l.info.user_data, what)?;
        }
        Ok(())
    }

    /// A raw shape scaled in its stored form, or kept whole and counted when part of it does not
    /// read. A value past the limit is refused as anywhere else.
    fn raw(&self, r: &mut RawShape, what: &str) -> Result<(), ScaleError> {
        let mut scaled = r.value.clone();
        if r.family == Family::Glyphs && self.raw_value(&mut scaled, what, 0)? {
            r.value = scaled;
        } else {
            self.kept.set(self.kept.get().saturating_add(1));
            let _ = self.first_kept.set(what.to_string());
        }
        Ok(())
    }

    /// `false` when a key that holds coordinates has a form that does not read.
    fn raw_value(&self, v: &mut Value, what: &str, depth: usize) -> Result<bool, ScaleError> {
        let Value::Dict(d) = v else { return Ok(false) };
        for (key, value) in &mut d.entries {
            let read = match key.as_str() {
                "nodes" => self.raw_nodes(value, what)?,
                "pos" => self.raw_numbers(value, 0, what)?,
                // An affine matrix: only its offset is in font units.
                "transform" => self.raw_numbers(value, 4, what)?,
                "attr" => self.raw_attr(value, what)?,
                "shapes" | "paths" | "components" => match value {
                    Value::Array(a) if depth < MAX_RAW_DEPTH => {
                        let mut read = true;
                        for item in &mut a.items {
                            if !self.raw_value(item, what, depth + 1)? {
                                read = false;
                                break;
                            }
                        }
                        read
                    }
                    _ => false,
                },
                _ => true,
            };
            if !read {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Each node's first two numbers: `(x, y, type…)` or version 2's `"x y TYPE…"`.
    fn raw_nodes(&self, v: &mut Value, what: &str) -> Result<bool, ScaleError> {
        let Value::Array(a) = v else { return Ok(false) };
        for node in &mut a.items {
            let read = match node {
                Value::Array(n) => match n.items.get_mut(..2) {
                    Some([x, y]) => self.raw_number(x, what)? && self.raw_number(y, what)?,
                    _ => false,
                },
                Value::String(s) => match self.node_text(s.as_str(), what)? {
                    Some(text) => {
                        *s = Str::new(text);
                        true
                    }
                    None => false,
                },
                _ => false,
            };
            if !read {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `"x y TYPE…"` with x and y scaled and the rest kept, or `None` when it does not start
    /// with two numbers.
    fn node_text(&self, text: &str, what: &str) -> Result<Option<String>, ScaleError> {
        let mut words = text.split_whitespace();
        let (Some(x), Some(y)) = (words.next(), words.next()) else { return Ok(None) };
        let parse = |w: &str| w.parse::<f64>().ok().filter(|v| v.is_finite());
        let (Some(x), Some(y)) = (parse(x), parse(y)) else { return Ok(None) };
        let mut out = format!("{} {}", number_text(self.len(x, what)?), number_text(self.len(y, what)?));
        for w in words {
            out.push(' ');
            out.push_str(w);
        }
        Ok(Some(out))
    }

    /// The numbers of a list from index `from` on, as an array or as brace text `{a, b, …}`.
    fn raw_numbers(&self, v: &mut Value, from: usize, what: &str) -> Result<bool, ScaleError> {
        match v {
            Value::Array(a) => {
                for item in a.items.iter_mut().skip(from) {
                    if !self.raw_number(item, what)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Value::String(s) => {
                let Some(inner) = s.as_str().trim().strip_prefix('{').and_then(|t| t.strip_suffix('}')) else { return Ok(false) };
                let mut parts = Vec::new();
                for (i, part) in inner.split(',').enumerate() {
                    let Some(n) = part.trim().parse::<f64>().ok().filter(|n| n.is_finite()) else { return Ok(false) };
                    parts.push(if i < from { part.trim().to_string() } else { number_text(self.len(n, what)?) });
                }
                *s = Str::new(format!("{{{}}}", parts.join(", ")));
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// `strokeWidth` and `strokeHeight` when they are numbers or text that reads as one; an
    /// expression is kept.
    fn raw_attr(&self, v: &mut Value, what: &str) -> Result<bool, ScaleError> {
        let Value::Dict(d) = v else { return Ok(true) };
        for (key, value) in &mut d.entries {
            if matches!(key.as_str(), "strokeWidth" | "strokeHeight") {
                self.raw_number(value, what)?;
            }
        }
        Ok(true)
    }

    /// A number, or a text that reads as one, scaled; `false` for anything else.
    fn raw_number(&self, v: &mut Value, what: &str) -> Result<bool, ScaleError> {
        match v {
            Value::Number(n) => {
                *v = number_value(self.len(n.value().as_f64(), what)?);
                Ok(true)
            }
            Value::String(s) => match s.as_str().trim().parse::<f64>().ok().filter(|x| x.is_finite()) {
                Some(x) => {
                    *s = Str::new(number_text(self.len(x, what)?));
                    Ok(true)
                }
                None => Ok(false),
            },
            _ => Ok(false),
        }
    }

    /// The stroke's width and height and the shadows of `a`; expressions are kept.
    pub fn attrs(&self, a: &mut ShapeAttrs, what: &str) -> Result<(), ScaleError> {
        let at = PartAt { side: LayerSide::Foreground, index: 0 };
        drawing::change_attrs(a, at, &mut Scaling { scaler: self, what, background: what })
    }

    /// A length scaled and rounded, but not to nothing: one that would round to 0 stays exact.
    fn thickness(&self, v: f64, what: &str) -> Result<f64, ScaleError> {
        let rounded = self.len(v, what)?;
        if rounded == 0.0 { self.exact(v, what) } else { Ok(rounded) }
    }

    /// A component's offset; its scale, rotation and slant are kept.
    fn offset(&self, t: &mut Transform, what: &str) -> Result<(), ScaleError> {
        match t {
            Transform::Decomposed { pos, .. } => {
                pos.0 = self.len(pos.0, what)?;
                pos.1 = self.len(pos.1, what)?;
            }
            Transform::Matrix([_, _, _, _, dx, dy]) => {
                *dx = self.len(*dx, what)?;
                *dy = self.len(*dy, what)?;
            }
        }
        Ok(())
    }

    /// A placed image keeps its place over the scaled outline: its position is scaled and its
    /// own scale multiplied by the factor.
    fn image(&self, t: &mut Transform, what: &str) -> Result<(), ScaleError> {
        match t {
            Transform::Decomposed { pos, scale, .. } => {
                pos.0 = self.len(pos.0, what)?;
                pos.1 = self.len(pos.1, what)?;
                scale.0 = self.ratio(scale.0, what)?;
                scale.1 = self.ratio(scale.1, what)?;
            }
            Transform::Matrix([xx, yx, xy, yy, dx, dy]) => {
                for v in [xx, yx, xy, yy] {
                    *v = self.ratio(*v, what)?;
                }
                *dx = self.len(*dx, what)?;
                *dy = self.len(*dy, what)?;
            }
        }
        Ok(())
    }

    fn guide(&self, g: &mut Guide, what: &str) -> Result<(), ScaleError> {
        g.x = self.len(g.x, what)?;
        g.y = self.len(g.y, what)?;
        guide_data::scale_lengths(g, self.factor, self.factor, |v| round_to_grid(v, self.grid))
            .map_err(|_| ScaleError::OutOfRange { what: what.to_string() })
    }

    /// `{a, b}` with both numbers scaled, or `None` when the text is not of that form.
    fn brace_text(&self, text: &str, what: &str) -> Result<Option<String>, ScaleError> {
        let Some(inner) = text.trim().strip_prefix('{').and_then(|t| t.strip_suffix('}')) else { return Ok(None) };
        let mut parts = Vec::with_capacity(2);
        for part in inner.split(',') {
            let Some(v) = part.trim().parse::<f64>().ok().filter(|v| v.is_finite()) else { return Ok(None) };
            if parts.len() >= 2 {
                return Ok(None);
            }
            parts.push(number_text(self.len(v, what)?));
        }
        Ok(Some(format!("{{{}}}", parts.join(", "))))
    }

    fn kern_table(&self, table: &mut KernTable) -> Result<(), ScaleError> {
        for mk in &mut table.0 {
            let what = format!("the kerning of master `{}`", mk.master);
            for f in &mut mk.firsts {
                for (_, v) in &mut f.seconds {
                    *v = self.len(*v, &what)?;
                }
            }
        }
        Ok(())
    }

    /// The parameters measured in font units, by the catalogue; disabled ones too, so that
    /// enabling one later gives a value of the right size.
    fn params(&self, params: &mut Params, owner: &str) -> Result<(), ScaleError> {
        for p in &mut params.0 {
            let what = || format!("parameter `{}` of {owner}", p.name);
            if let Some((_, keys)) = ENTRY_LENGTHS.iter().find(|(name, _)| p.name == *name) {
                let what = what();
                self.entries(&mut p.value, keys, &what)?;
            } else if p.name == CVT_TABLE {
                self.control_values(&mut p.value);
            } else if is_length(&p.name) {
                let what = what();
                self.number(&mut p.value, &what, 0)?;
            }
        }
        Ok(())
    }

    /// The lengths of a list of zones or stems: the values under `keys` of a dictionary, and every
    /// number of a pair or of brace text.
    fn entries(&self, list: &mut Value, keys: &[&str], what: &str) -> Result<(), ScaleError> {
        let Value::Array(a) = list else { return Ok(()) };
        for item in &mut a.items {
            match item {
                Value::Dict(entry) => {
                    for (_, v) in entry.entries.iter_mut().filter(|(k, _)| keys.contains(&k.as_str())) {
                        self.number(v, what, 0)?;
                    }
                }
                Value::Array(_) => self.number(item, what, 0)?,
                Value::String(s) => {
                    if let Some(text) = self.brace_text(s.as_str(), what)? {
                        *s = Str::new(text);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// `cvt Table`, a list or a text of numbers between commas, spaces and brackets, which stay as
    /// written. Values are whole; anything that is no number is kept.
    fn control_values(&self, v: &mut Value) {
        match v {
            Value::Number(n) => {
                if let Some(scaled) = self.control_value(n.value().as_f64()) {
                    *v = number_value(scaled);
                }
            }
            Value::Array(a) => {
                for item in a.items.iter_mut().filter(|item| !matches!(item, Value::Array(_))) {
                    self.control_values(item);
                }
            }
            Value::String(s) => {
                let text = s.as_str();
                let mut out = String::with_capacity(text.len());
                for piece in text.split_inclusive(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '[' | ']' | '{' | '}')) {
                    let word = piece.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '[' | ']' | '{' | '}'));
                    match word.parse::<f64>().ok().and_then(|n| self.control_value(n)) {
                        Some(scaled) => out.push_str(&number_text(scaled)),
                        None => out.push_str(word),
                    }
                    out.push_str(piece.get(word.len()..).unwrap_or(""));
                }
                *s = Str::new(out);
            }
            _ => {}
        }
    }

    /// A control value scaled, or `None` for one that is no number or would leave the `cvt ` table's
    /// range.
    fn control_value(&self, v: f64) -> Option<f64> {
        let scaled = round_to_grid(v * self.factor, 1.0);
        let scaled = if scaled == 0.0 { 0.0 } else { scaled };
        (f64::from(i16::MIN)..=f64::from(i16::MAX)).contains(&scaled).then_some(scaled)
    }

    /// What the user data of a master or the font holds in font units: a UFO's `post` underline
    /// position, the `MATH` constants, the hinting values of a CID font's sub-fonts and those of each script.
    fn font_data(&self, data: &mut UserData, what: &str) -> Result<(), ScaleError> {
        for (key, value) in &mut data.0.entries {
            match (key.as_str(), value) {
                (POST_UNDERLINE_POSITION, v) => self.number(v, what, 0)?,
                (MATH_CONSTANTS, Value::Dict(constants)) => {
                    for (_, v) in constants.entries.iter_mut().filter(|(k, _)| !MATH_PERCENTAGES.contains(&k.as_str())) {
                        self.number(v, what, 0)?;
                    }
                }
                (cid::FD_ARRAY_KEY, Value::Array(subfonts)) => {
                    for subfont in &mut subfonts.items {
                        let Value::Dict(subfont) = subfont else { continue };
                        let Some(Value::Dict(private)) = subfont.get_mut("PrivateDict") else { continue };
                        for (_, v) in private.entries.iter_mut().filter(|(k, _)| is_length(k.as_str())) {
                            self.number(v, what, 0)?;
                        }
                    }
                }
                (hint_groups::GROUP_VALUES_KEY, Value::Dict(groups)) => {
                    for (_, group) in &mut groups.entries {
                        let Value::Dict(values) = group else { continue };
                        for (_, v) in &mut values.entries {
                            self.number(v, what, 0)?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The connectors of the `MATH` assemblies in a glyph's or a layer's user data.
    fn assemblies(&self, data: &mut UserData, what: &str) -> Result<(), ScaleError> {
        let Some(Value::Dict(variants)) = data.0.get_mut(MATH_VARIANTS) else { return Ok(()) };
        for key in MATH_ASSEMBLIES {
            let Some(Value::Array(parts)) = variants.get_mut(key) else { continue };
            for part in &mut parts.items {
                let Value::Array(part) = part else { continue };
                for connector in part.items.iter_mut().skip(2) {
                    self.number(connector, what, 0)?;
                }
            }
        }
        Ok(())
    }

    /// A parameter value's numbers scaled: a number, a text that reads as one (a script name and a
    /// colon may stand before it), and the items of a list or a dictionary (to
    /// [`crate::MAX_VALUE_DEPTH`]). Other values are kept.
    fn number(&self, v: &mut Value, what: &str, depth: usize) -> Result<(), ScaleError> {
        match v {
            Value::Number(n) => *v = number_value(self.len(n.value().as_f64(), what)?),
            Value::String(s) => {
                if let Some((_, x)) = crate::value::per_script(s.as_str()) {
                    // The script stays as written, with the space after its colon.
                    let text = s.as_str();
                    let number_at = text.find(':').map_or(0, |colon| {
                        let after = text.get(colon + 1..).unwrap_or("");
                        colon + 1 + (after.len() - after.trim_start().len())
                    });
                    *s = Str::new(format!("{}{}", text.get(..number_at).unwrap_or(""), number_text(self.len(x, what)?)));
                }
            }
            Value::Array(a) if depth < crate::MAX_VALUE_DEPTH => {
                for item in &mut a.items {
                    self.number(item, what, depth + 1)?;
                }
            }
            Value::Dict(d) if depth < crate::MAX_VALUE_DEPTH => {
                for (_, item) in &mut d.entries {
                    self.number(item, what, depth + 1)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Everything a layer holds, scaled by `scaler`; `what` and `background` name its two sides in a
/// refusal.
struct Scaling<'a> {
    scaler: &'a Scaler,
    what: &'a str,
    background: &'a str,
}

impl<'a> Scaling<'a> {
    fn what(&self, side: LayerSide) -> &'a str {
        match side {
            LayerSide::Foreground => self.what,
            LayerSide::Background | LayerSide::Mask | LayerSide::BackgroundMask => self.background,
        }
    }

    /// Each of `values`, scaled and rounded.
    fn lens<const N: usize>(&self, side: LayerSide, values: [&mut f64; N]) -> Result<(), ScaleError> {
        for v in values {
            *v = self.scaler.len(*v, self.what(side))?;
        }
        Ok(())
    }
}

impl Change for Scaling<'_> {
    type Error = ScaleError;

    fn width(&mut self, width: &mut f64) -> Result<(), ScaleError> {
        self.lens(LayerSide::Foreground, [width])
    }

    fn vert_width(&mut self, height: &mut f64) -> Result<(), ScaleError> {
        self.lens(LayerSide::Foreground, [height])
    }

    fn vert_origin(&mut self, origin: &mut f64) -> Result<(), ScaleError> {
        self.lens(LayerSide::Foreground, [origin])
    }

    fn node(&mut self, at: NodeAt, x: &mut f64, y: &mut f64) -> Result<(), ScaleError> {
        self.lens(at.side, [x, y])
    }

    /// Timings are fractions and percentages.
    fn curve(&mut self, at: NodeAt, curve: &mut HoiCurve) -> Result<(), ScaleError> {
        curve.position_mut().map_or(Ok(()), |(x, y)| self.lens(at.side, [x, y]))
    }

    fn node_widths(&mut self, at: NodeAt, widths: &mut [f64; 2]) -> Result<(), ScaleError> {
        let what = self.what(at.side);
        for w in widths {
            *w = self.scaler.thickness(*w, what)?;
            if !node_width::valid_side(*w) {
                return Err(ScaleError::OutOfRange { what: what.to_string() });
            }
        }
        Ok(())
    }

    /// The base glyph is scaled too, so only the offset is.
    fn component(&mut self, at: PartAt, _base: &str, placement: &mut Transform) -> Result<(), ScaleError> {
        self.scaler.offset(placement, self.what(at.side))
    }

    fn image(&mut self, side: LayerSide, _shape: Option<usize>, placement: &mut Transform) -> Result<(), ScaleError> {
        self.scaler.image(placement, self.what(side))
    }

    fn raw(&mut self, at: PartAt, shape: &mut RawShape) -> Result<(), ScaleError> {
        self.scaler.raw(shape, self.what(at.side))
    }

    fn stroke(&mut self, at: PartAt, size: &mut f64) -> Result<(), ScaleError> {
        *size = self.scaler.thickness(*size, self.what(at.side))?;
        Ok(())
    }

    /// A size or a move does not turn it.
    fn nib(&mut self, _at: PartAt, _angle: &mut f64) -> Result<(), ScaleError> {
        Ok(())
    }

    fn shadow(&mut self, at: PartAt, blur: &mut f64, offset: &mut [f64; 2]) -> Result<(), ScaleError> {
        for v in std::iter::once(blur).chain(offset) {
            *v = self.scaler.exact(*v, self.what(at.side))?;
        }
        Ok(())
    }

    fn anchor(&mut self, at: PartAt, x: &mut f64, y: &mut f64) -> Result<(), ScaleError> {
        self.lens(at.side, [x, y])
    }

    fn guide(&mut self, at: PartAt, guide: &mut Guide) -> Result<(), ScaleError> {
        self.scaler.guide(guide, self.what(at.side))
    }

    fn hint(&mut self, at: PartAt, hint: &mut Hint) -> Result<bool, ScaleError> {
        let what = self.what(at.side);
        let factor = self.scaler.factor;
        map_cap_place(hint, |v| self.scaler.within(round_to_grid(v * factor, self.scaler.grid), what))?;
        hint_place::map(hint, Affine::scale(factor), |v| self.scaler.within(round_to_grid(v, self.scaler.grid), what))
    }

    fn annotation(&mut self, at: PartAt, note: NoteMut<'_>) -> Result<(), ScaleError> {
        self.lens(at.side, [note.x, note.y, note.width])
    }
}

/// Whether the parameter `name`, in any of its spellings, is measured in font units.
fn is_length(name: &str) -> bool {
    UFO_LENGTHS.contains(&name) || crate::catalog::lookup(name).is_some_and(|spec| spec.units)
}

/// Whole numbers beyond this are written as floats (exact integers in an `f64` end at 2^53).
const MAX_EXACT_INTEGER: f64 = 9_007_199_254_740_992.0;

/// A finite number as a property-list number: an integer when it is whole.
fn number_value(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < MAX_EXACT_INTEGER {
        return Value::Number(Number::int(v as i64));
    }
    Value::Number(Number::float(v).unwrap_or_else(|| Number::int(0)))
}

/// A finite number as text, without a decimal point when it is whole.
fn number_text(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < MAX_EXACT_INTEGER { format!("{}", v as i64) } else { format!("{v}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_model::{
        AlignmentZone, Anchor, Background, Color, Component, Dimension, Hoi, HoiAxis, HoiCenter, HoiTiming, KernFirst, LayerInfo, MasterKerning,
        Param, Path, Rare, Shadow, Shape, StemDef,
    };

    fn font() -> Font {
        let mut font = Font::new("Scale");
        {
            let mut g = font.glyph_mut("A").unwrap();
            let l = g.layer_mut("m01").unwrap();
            l.shapes.push(Shape::Path(Path::rect(15.0, 0.0, 333.0, 701.0)));
            l.anchors.push(Anchor::new("top", 301.0, 701.0));
            l.info = Rare::new(LayerInfo {
                guides: vec![Guide { x: 11.0, y: -7.0, angle: 90.0, ..Default::default() }],
                background: Some(Background { shapes: vec![Shape::Path(Path::rect(1.0, 3.0, 5.0, 7.0))], ..Default::default() }),
                ..Default::default()
            });
        }
        {
            let mut g = font.glyph_mut("B").unwrap();
            let l = g.layer_mut("m01").unwrap();
            let mut c = Component::new("A", 13.0, -9.0);
            if let Transform::Decomposed { scale, .. } = &mut c.transform {
                *scale = (0.5, 0.5);
            }
            l.shapes.push(Shape::Component(c));
        }
        font.stems = vec![StemDef { name: "Stem".into(), ..Default::default() }].into();
        let m = &mut Arc::make_mut(&mut font.masters)[0];
        m.stem_values = glyphcraft_model::Keyed::as_read(vec![83.0]);
        m.zones = vec![AlignmentZone { pos: 550.0, size: 13.0 }];
        m.user_data.0.insert(POST_UNDERLINE_POSITION, Value::Number(Number::int(-75)));
        font.kerning = Arc::new(glyphcraft_model::Kerning {
            ltr: KernTable(vec![MasterKerning {
                master: "m01".into(),
                firsts: vec![KernFirst { first: "A".into(), seconds: vec![("B".into(), -37.0)] }],
            }]),
            ..Default::default()
        });
        font
    }

    #[test]
    fn scale_font_doubles_outlines_and_metrics_and_keeps_component_scales() {
        let font = font();
        let big = scale_font(&font, 2000).unwrap();
        assert_eq!(big.units_per_em, 2000);
        let a = big.glyph("A").unwrap().layer("m01").unwrap();
        assert_eq!(a.width, 1200.0);
        assert_eq!(a.anchors[0].x, 602.0);
        assert_eq!(a.info.guides[0].x, 22.0);
        assert_eq!(a.info.guides[0].angle, 90.0);
        let Shape::Component(c) = &big.glyph("B").unwrap().layer("m01").unwrap().shapes[0] else { panic!("component") };
        let Transform::Decomposed { pos, scale, .. } = c.transform else { panic!("decomposed") };
        assert_eq!((pos, scale), ((26.0, -18.0), (0.5, 0.5)));
        assert_eq!(*big.masters[0].stem_values.in_order(&big.stems), [166.0]);
        assert_eq!(big.masters[0].user_data.get(POST_UNDERLINE_POSITION).and_then(Value::as_num).map(|n| n.as_f64()), Some(-150.0));
        assert_eq!(big.masters[0].metric_values.on(big.metrics[0].id).unwrap().pos, 1600.0);
        assert_eq!(big.kerning.ltr.get("m01", "A", "B"), Some(-74.0));
    }

    #[test]
    fn scale_font_scales_a_guides_thickness_and_markers() {
        let mut font = font();
        {
            let mut g = font.glyph_mut("A").unwrap();
            let guide = &mut g.layer_mut("m01").unwrap().info.guides[0];
            guide_data::set_thickness(guide, Some(-20.0)).unwrap();
            guide_data::set_markers(guide, &[-50.0, 125.0]).unwrap();
            guide_data::set_magnetism(guide, Some(8.0)).unwrap();
        }
        let mut thin = Guide { y: 100.0, ..Default::default() };
        guide_data::set_thickness(&mut thin, Some(3.0)).unwrap();
        Arc::make_mut(&mut font.masters)[0].guides = vec![thin, Guide::default()];
        let of = |font: &Font| {
            let local = font.glyph("A").unwrap().layer("m01").unwrap().info.guides[0].clone();
            (guide_data::thickness(&local), guide_data::markers(&local), guide_data::magnetism(&local))
        };
        let big = scale_font(&font, 2000).unwrap();
        assert_eq!(of(&big), (Some(-40.0), vec![-100.0, 250.0], Some(8.0)));
        assert_eq!(guide_data::thickness(&big.masters[0].guides[0]), Some(6.0));
        assert_eq!(big.masters[0].guides[1], Guide::default(), "a plain guide gets no data");
        assert!(scale_font(&big, 1000).unwrap() == font);
        // A band of 0.3 units stays a band.
        let small = scale_font(&font, 100).unwrap();
        assert!(guide_data::thickness(&small.masters[0].guides[0]).is_some_and(|t| (t - 0.3).abs() < 1e-9));
        // A band wider than a guide may have is refused, as a coordinate past its limit is.
        guide_data::set_thickness(&mut Arc::make_mut(&mut font.masters)[0].guides[1], Some(6000.0)).unwrap();
        assert!(matches!(scale_font(&font, 2000), Err(ScaleError::OutOfRange { .. })));
    }

    #[test]
    fn scale_font_round_trip_restores_whole_values() {
        let font = font();
        let back = scale_font(&scale_font(&font, 2048).unwrap(), 1000).unwrap();
        assert!(back == font, "1000 → 2048 → 1000 changed the font");
    }

    #[test]
    fn scale_font_scales_thin_strokes_shadows_and_interpolation_points() {
        let mut font = font();
        {
            let mut g = font.glyph_mut("A").unwrap();
            let Shape::Path(p) = &mut g.layer_mut("m01").unwrap().shapes[0] else { panic!("not a path") };
            p.info.attrs.stroke_width = Some(Dimension::Number(31.0));
            p.info.attrs.stroke_height = Some(Dimension::Number(1.0));
            p.info.attrs.shadow = Some(Shadow { blur: 5.0, color: Color::Rgba([0.0, 0.0, 0.0, 0.5]), offset: [12.0, -8.0] });
            p.nodes[0].info.hoi = Hoi(vec![
                HoiAxis { axis: "wght".into(), curve: HoiCurve::Point { x: 150.0, y: 210.0 } },
                HoiAxis { axis: "wdth".into(), curve: HoiCurve::Rotation { center: Some(HoiCenter::At { x: 40.0, y: -60.0 }), direction: None } },
                HoiAxis { axis: "opsz".into(), curve: HoiCurve::Timing(HoiTiming { lower_amplitude: Some(10.0), ..Default::default() }) },
            ]);
        }
        let small = scale_font(&font, 100).unwrap();
        let glyph = small.glyph("A").unwrap();
        let Shape::Path(p) = &glyph.layer("m01").unwrap().shapes[0] else { panic!("not a path") };
        assert_eq!(p.info.attrs.stroke_width, Some(Dimension::Number(3.0)));
        // 0.1 would round to no stroke at all.
        assert!(matches!(p.info.attrs.stroke_height, Some(Dimension::Number(v)) if (v - 0.1).abs() < 1e-9));
        let shadow = p.info.attrs.shadow.unwrap();
        assert!((shadow.blur - 0.5).abs() < 1e-9 && (shadow.offset[0] - 1.2).abs() < 1e-9 && (shadow.offset[1] + 0.8).abs() < 1e-9);
        let curves: Vec<&HoiCurve> = p.nodes[0].info.hoi.0.iter().map(|a| &a.curve).collect();
        assert_eq!(curves[0], &HoiCurve::Point { x: 15.0, y: 21.0 });
        assert_eq!(curves[1], &HoiCurve::Rotation { center: Some(HoiCenter::At { x: 4.0, y: -6.0 }), direction: None });
        assert!(matches!(curves[2], HoiCurve::Timing(t) if t.lower_amplitude == Some(10.0)), "a percentage stays");
    }

    #[test]
    fn a_stroke_size_written_as_text_is_scaled_and_an_expression_is_kept() {
        let mut font = font();
        let raw = glyphcraft_plist::openstep::parse_value("{attr = {strokeHeight = \"w * 2\"; strokeWidth = \"20\";}; nodes = ();}").unwrap();
        {
            let mut g = font.glyph_mut("A").unwrap();
            let l = g.layer_mut("m01").unwrap();
            let Shape::Path(p) = &mut l.shapes[0] else { panic!("not a path") };
            p.info.attrs.stroke_width = Some(Dimension::Expression(" 20".into()));
            p.info.attrs.stroke_height = Some(Dimension::Expression("w * 2".into()));
            node_width::set(&mut p.nodes[1], Some([10.0, 0.0])).unwrap();
            l.shapes.push(Shape::Raw(RawShape::new(Family::Glyphs, raw)));
        }
        let big = scale_font(&font, 2000).unwrap();
        let shapes = &big.glyph("A").unwrap().layer("m01").unwrap().shapes;
        let (Shape::Path(p), Shape::Raw(raw)) = (&shapes[0], &shapes[1]) else { panic!("a path and a raw shape") };
        let text = |t: &str| Some(Dimension::Expression(t.into()));
        assert_eq!((&p.info.attrs.stroke_width, &p.info.attrs.stroke_height), (&text("40"), &text("w * 2")));
        assert_eq!(node_width::get(&p.nodes[1]), Some([20.0, 0.0]));
        let attr = raw.value.as_dict().and_then(|d| d.get("attr")).and_then(Value::as_dict).unwrap();
        assert_eq!((attr.get("strokeWidth").and_then(Value::as_str), attr.get("strokeHeight").and_then(Value::as_str)), (Some("40"), Some("w * 2")));
    }

    #[test]
    fn scale_font_refuses_coordinates_past_the_limit_and_bad_targets() {
        let mut font = font();
        font.glyph_mut("C").unwrap().layer_mut("m01").unwrap().anchors.push(Anchor::new("far", 5000.0, 0.0));
        assert!(matches!(scale_font(&font, 16384), Err(ScaleError::OutOfRange { .. })));
        assert!(matches!(scale_font(&font, 8), Err(ScaleError::UnitsPerEm(8))));
    }

    #[test]
    fn scale_font_scales_units_parameters_and_hint_places() {
        let mut font = font();
        let info = Arc::make_mut(&mut font.info);
        info.params.0.push(Param::new("typoAscender", Value::Number(Number::int(100))));
        info.params.0.push(Param::new("Scale to UPM", Value::Number(Number::int(2048))));
        for (name, value) in [("ascender", "greek: 705"), ("Default Layer Width", "hebrew:460"), ("descender", " -250 "), ("capHeight", "tall")] {
            info.params.0.push(Param::new(name, Value::String(Str::new(value))));
        }
        let mut place = glyphcraft_plist::Dict::new();
        place.insert("place", Value::String(Str::new("{10, 21}")));
        let hint = Hint::new(glyphcraft_model::Family::Glyphs, Value::Dict(place));
        let cap = glyphcraft_model::attach::CapHint { place: 15.0, ..glyphcraft_model::attach::CapHint::new("_cap.a", 0, 0) };
        font.glyph_mut("A").unwrap().layer_mut("m01").unwrap().info.hints.extend([hint, cap.to_hint()]);
        let big = scale_font(&font, 2000).unwrap();
        assert_eq!(big.info.params.get("typoAscender"), Some(&Value::Number(Number::int(200))));
        assert_eq!(big.info.params.get("Scale to UPM"), Some(&Value::Number(Number::int(2048))));
        // A script before the number stays; a text that is no number is kept.
        let text = |name: &str| big.info.params.get(name).and_then(Value::as_str);
        assert_eq!(text("ascender"), Some("greek: 1410"));
        assert_eq!(text("Default Layer Width"), Some("hebrew:920"));
        assert_eq!(text("descender"), Some("-500"));
        assert_eq!(text("capHeight"), Some("tall"));
        let h = &big.glyph("A").unwrap().layer("m01").unwrap().info.hints[0];
        assert_eq!(h.value.as_dict().unwrap().get("place").and_then(Value::as_str), Some("{20, 42}"));
        let cap = &big.glyph("A").unwrap().layer("m01").unwrap().info.hints[1];
        assert_eq!(glyphcraft_model::attach::cap_hint(cap).unwrap().unwrap().place, 30.0);
    }

    #[test]
    fn scale_font_scales_ufo_lengths_without_a_catalogue_entry_and_family_zones() {
        let mut font = font();
        let number = |v: i64| Value::Number(Number::int(v));
        let list = |v: &[i64]| Value::Array(glyphcraft_plist::Array { items: v.iter().map(|v| number(*v)).collect(), ..Default::default() });
        let mut zone = glyphcraft_plist::Dict::new();
        zone.insert("pos", number(500));
        zone.insert("size", number(-12));
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        master.params.0.push(Param::new("openTypeHheaCaretOffset", number(-7)));
        master.params.0.push(Param::new("openTypeVheaCaretOffset", number(9)));
        master.params.0.push(Param::new("postscriptFamilyBlues", list(&[-10, 0])));
        master.params.0.push(Param::new("openTypeHheaCaretSlopeRise", number(1000)));
        master.params.0.push(Param::new(
            "Family Alignment Zones",
            Value::Array(glyphcraft_plist::Array { items: vec![Value::Dict(zone)], ..Default::default() }),
        ));
        let big = scale_font(&font, 2000).unwrap();
        let params = &big.masters[0].params;
        assert_eq!(params.get("openTypeHheaCaretOffset"), Some(&number(-14)));
        assert_eq!(params.get("openTypeVheaCaretOffset"), Some(&number(18)));
        assert_eq!(params.get("postscriptFamilyBlues"), Some(&list(&[-20, 0])));
        assert_eq!(params.get("openTypeHheaCaretSlopeRise"), Some(&number(1000)), "a slope is a ratio");
        let Some(Value::Array(zones)) = params.get("Family Alignment Zones") else { panic!("zones") };
        let zone = zones.items[0].as_dict().unwrap();
        assert_eq!((zone.get("pos"), zone.get("size")), (Some(&number(1000)), Some(&number(-24))));
    }

    fn parsed(text: &str) -> Value {
        glyphcraft_plist::openstep::parse_value(text).unwrap()
    }

    #[test]
    fn scale_font_scales_truetype_zones_and_stems_and_keeps_their_deltas() {
        let mut font = font();
        let zones = "({name = xHeight; position = 500; size = 12; align = cap; deltas = {m01 = {\"24\" = 1;};}; filter = \"name == x\";}, {name = cap; pos = \"700\"; size = 14;})";
        Arc::make_mut(&mut font.info).params.0.push(Param::new("TTFZones", parsed("({name = xHeight; position = 501; size = 13;})")));
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        master.params.0.push(Param::new("TTFZones", parsed(zones)));
        master.params.0.push(Param::new(
            "TTFStems",
            parsed("({horizontal = 1; name = Thin; width = 16;}, {name = Wide; size = 81; deltas = {m01 = {\"9\" = -8;};};})"),
        ));
        master.params.0.push(Param::new("TTFBlueFuzz", parsed("2")));
        master.params.0.push(Param::new("TTFMinimumDistance", parsed("0.25")));
        master.params.0.push(Param::new("Family Alignment Zones", parsed("(\"{500, 12}\", (0, -11))")));
        let big = scale_font(&font, 2000).unwrap();
        assert_eq!(big.info.params.get("TTFZones"), Some(&parsed("({name = xHeight; position = 1002; size = 26;})")));
        let params = &big.masters[0].params;
        assert_eq!(
            params.get("TTFZones"),
            Some(&parsed(
                "({name = xHeight; position = 1000; size = 24; align = cap; deltas = {m01 = {\"24\" = 1;};}; filter = \"name == x\";}, {name = cap; pos = \"1400\"; size = 28;})"
            ))
        );
        assert_eq!(
            params.get("TTFStems"),
            Some(&parsed("({horizontal = 1; name = Thin; width = 32;}, {name = Wide; size = 162; deltas = {m01 = {\"9\" = -8;};};})"))
        );
        assert_eq!((params.get("TTFBlueFuzz"), params.get("TTFMinimumDistance")), (Some(&parsed("4")), Some(&parsed("0.25"))));
        assert_eq!(params.get("Family Alignment Zones"), Some(&parsed("(\"{1000, 24}\", (0, -22))")));
    }

    #[test]
    fn scale_font_scales_control_values_and_keeps_those_past_the_table() {
        let mut font = font();
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        master.params.0.push(Param::new("cvt Table", Value::String(Str::new("[12, -3,40 x 20000]"))));
        Arc::make_mut(&mut font.info).params.0.push(Param::new("cvt Table", parsed("(15, \"-7\")")));
        let big = scale_font(&font, 2000).unwrap();
        assert_eq!(big.masters[0].params.get("cvt Table").and_then(Value::as_str), Some("[24, -6,80 x 20000]"));
        assert_eq!(big.info.params.get("cvt Table"), Some(&parsed("(30, \"-14\")")));
    }

    #[test]
    fn scale_font_scales_distances_the_editor_and_generated_features_read() {
        let mut font = font();
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        for (name, value) in [
            ("opticalOffset", "{left = 11; right = 7;}"),
            ("suggestDistance", "{x = 81; y = 63;}"),
            ("inkTrapWidth", "21"),
            ("EditView Line Height", "1210"),
            ("TrueType Curve Error", "0.6"),
            ("Point To Unit Ratio", "4"),
        ] {
            master.params.0.push(Param::new(name, parsed(value)));
        }
        let big = scale_font(&font, 2000).unwrap();
        for (name, value) in [
            ("opticalOffset", "{left = 22; right = 14;}"),
            ("suggestDistance", "{x = 162; y = 126;}"),
            ("inkTrapWidth", "42"),
            ("EditView Line Height", "2420"),
            ("TrueType Curve Error", "0.6"),
            ("Point To Unit Ratio", "4"),
        ] {
            assert_eq!(big.masters[0].params.get(name), Some(&parsed(value)), "{name}");
        }
    }

    #[test]
    fn scale_font_scales_node_widths_math_data_and_cid_hinting_values() {
        let mut font = font();
        {
            let mut g = font.glyph_mut("A").unwrap();
            let variants = "{vVariants = (B); vAssembly = ((A, 1, 31, 17), (B, 0, 5, 0));}";
            g.info.user_data.0.insert(MATH_VARIANTS, parsed(variants));
            let l = g.layer_mut("m01").unwrap();
            l.info.user_data.0.insert(MATH_VARIANTS, parsed(variants));
            let Shape::Path(p) = &mut l.shapes[0] else { panic!("not a path") };
            node_width::set(&mut p.nodes[1], Some([13.0, 0.0])).unwrap();
        }
        let master = &mut Arc::make_mut(&mut font.masters)[0];
        master.user_data.0.insert(MATH_CONSTANTS, parsed("{AxisHeight = 251; ScriptPercentScaleDown = 70; MinConnectorOverlap = 40;}"));
        master.user_data.0.insert(
            cid::FD_ARRAY_KEY,
            parsed("({FontName = Han; PrivateDict = {postscriptBlueValues = (-12, 0, 880); postscriptStemSnapH = (41); postscriptBlueScale = 0.039625; postscriptBlueFuzz = 1;};})"),
        );
        master.user_data.0.insert("com.example.note", parsed("251"));
        let big = scale_font(&font, 2000).unwrap();
        let g = big.glyph("A").unwrap();
        let scaled = parsed("{vVariants = (B); vAssembly = ((A, 1, 62, 34), (B, 0, 10, 0));}");
        let l = g.layer("m01").unwrap();
        assert_eq!((g.info.user_data.get(MATH_VARIANTS), l.info.user_data.get(MATH_VARIANTS)), (Some(&scaled), Some(&scaled)));
        let Shape::Path(p) = &l.shapes[0] else { panic!("not a path") };
        assert_eq!((node_width::get(&p.nodes[0]), node_width::get(&p.nodes[1])), (None, Some([26.0, 0.0])));
        let data = &big.masters[0].user_data;
        assert_eq!(data.get(MATH_CONSTANTS), Some(&parsed("{AxisHeight = 502; ScriptPercentScaleDown = 70; MinConnectorOverlap = 80;}")));
        assert_eq!(
            data.get(cid::FD_ARRAY_KEY),
            Some(&parsed(
                "({FontName = Han; PrivateDict = {postscriptBlueValues = (-24, 0, 1760); postscriptStemSnapH = (82); postscriptBlueScale = 0.039625; postscriptBlueFuzz = 2;};})"
            ))
        );
        assert_eq!(data.get("com.example.note"), Some(&parsed("251")), "another tool's data is kept");
    }

    #[test]
    fn scale_font_reports_numbers_it_leaves_inside_texts() {
        let mut font = font();
        assert!(scale_font_reporting(&font, 2000).unwrap().1.is_empty() && unscaled_texts(&font).is_empty());
        let snippet = |code: &str| glyphcraft_model::Snippet { name: "kern".into(), code: code.into(), ..Default::default() };
        Arc::make_mut(&mut font.features).features.push(snippet("sub A by B; # pos A 10;"));
        assert!(scale_font_reporting(&font, 2000).unwrap().1.is_empty());
        Arc::make_mut(&mut font.features).features.push(snippet("pos A B -20;"));
        assert_eq!(scale_font_reporting(&font, 2000).unwrap().1.len(), 1);
        Arc::make_mut(&mut font.masters)[0].params.0.push(Param::new("Filter", Value::String(Str::new("RoundCorner;20"))));
        assert!(unscaled_texts(&font).iter().any(|w| w.contains("Filter")));
    }

    fn raw(text: &str) -> Shape {
        Shape::Raw(RawShape::new(Family::Glyphs, glyphcraft_plist::openstep::parse_value(text).unwrap()))
    }

    #[test]
    fn scale_font_scales_raw_shapes_and_keeps_unreadable_ones_with_a_warning() {
        let mut font = font();
        {
            let mut g = font.glyph_mut("C").unwrap();
            let l = g.layer_mut("m01").unwrap();
            // A quartic path, a group holding a version 2 path and a transformed component, and
            // a shape group marker without coordinates.
            l.shapes.push(raw("{closed = 1; nodes = ((10,0,l),(20,5,u),(30.5,7,u),(40,0,l)); attr = {strokeWidth = 12; strokeHeight = \"w/2\";};}"));
            l.shapes.push(raw(
                "{shapes = ({nodes = (\"3 4 LINE SMOOTH\", \"5 -6 OFFCURVE\");}, {ref = A; transform = \"{1, 0, 0, 1, 7, -8}\";}, {ref = B; pos = (9,10);});}",
            ));
            l.shapes.push(raw("{groupId = g1; attr = {name = Top;};}"));
            // Not readable: a node of one number.
            l.shapes.push(raw("{nodes = ((1,1,l),(2));}"));
        }
        let (big, warnings) = scale_font_reporting(&font, 2000).unwrap();
        let shapes = &big.glyph("C").unwrap().layer("m01").unwrap().shapes;
        let value = |i: usize| match shapes.get(i) {
            Some(Shape::Raw(r)) => r.value.clone(),
            other => panic!("shape {i}: {other:?}"),
        };
        let parse = |t: &str| glyphcraft_plist::openstep::parse_value(t).unwrap();
        assert_eq!(
            value(0),
            parse("{closed = 1; nodes = ((20,0,l),(40,10,u),(61,14,u),(80,0,l)); attr = {strokeWidth = 24; strokeHeight = \"w/2\";};}")
        );
        assert_eq!(
            value(1),
            parse(
                "{shapes = ({nodes = (\"6 8 LINE SMOOTH\", \"10 -12 OFFCURVE\");}, {ref = A; transform = \"{1, 0, 0, 1, 14, -16}\";}, {ref = B; pos = (18,20);});}"
            )
        );
        assert_eq!(value(2), parse("{groupId = g1; attr = {name = Top;};}"));
        assert_eq!(value(3), parse("{nodes = ((1,1,l),(2));}"), "an unreadable raw shape is kept whole");
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].starts_with("1 shape kept at the old size") && warnings[0].contains("glyph `C`"), "{warnings:?}");

        // A raw coordinate past the limit refuses the scaling like any other.
        let mut far = self::font();
        far.glyph_mut("C").unwrap().layer_mut("m01").unwrap().shapes.push(raw("{nodes = ((5000,0,l));}"));
        assert!(matches!(scale_font(&far, 16384), Err(ScaleError::OutOfRange { .. })));
    }

    #[test]
    fn scale_font_keeps_raw_shapes_nested_past_the_depth_limit() {
        let mut text = String::from("{nodes = ((1,2,l));}");
        for _ in 0..=MAX_RAW_DEPTH {
            text = format!("{{shapes = ({text});}}");
        }
        let mut font = font();
        font.glyph_mut("C").unwrap().layer_mut("m01").unwrap().shapes.push(raw(&text));
        let (big, warnings) = scale_font_reporting(&font, 2000).unwrap();
        let Some(Shape::Raw(r)) = big.glyph("C").unwrap().layer("m01").unwrap().shapes.first().cloned() else { panic!("raw shape") };
        assert_eq!(r.value, glyphcraft_plist::openstep::parse_value(&text).unwrap());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }

    /// A link follows its glyph after every edit, so a number left behind would move the glyph.
    #[test]
    fn the_lengths_in_metrics_keys_are_scaled() {
        let mut font = Font::new("Keys");
        font.glyph_mut("A").unwrap();
        // `A-1` is a glyph here, so `=A-1` holds no number.
        font.glyphs.push(Glyph::new("A-1"));
        let cases = [
            ("=A+20", "=A+40"),
            ("=|A-15@201", "=|A-30@402"),
            ("=A*0.5", "=A*0.5"),
            ("=A-1", "=A-1"),
            ("=64", "=128"),
            ("=-12", "=-24"),
            ("=|", "=|"),
            ("A", "A"),
            ("=A+1+2", "=A+1+2"),
        ];
        for (key, scaled) in cases {
            {
                let mut g = font.glyph_mut("A").unwrap();
                g.info = Rare::default();
                g.info.metrics_keys.left = Some(key.into());
                let l = g.layer_mut("m01").unwrap();
                l.info = Rare::default();
                l.info.metrics_keys.right = Some(key.into());
            }
            let big = scale_font(&font, 2000).unwrap();
            let a = big.glyph("A").unwrap();
            assert_eq!(a.info.metrics_keys.left.as_deref(), Some(scaled), "{key}");
            assert_eq!(a.layer("m01").unwrap().info.metrics_keys.right.as_deref(), Some(scaled), "{key}");
            assert!(scale_font(&big, 1000).unwrap() == font, "{key}");
        }
    }
}
