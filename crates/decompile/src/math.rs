//! The `MATH` table of a compiled font read into the source data the compiler writes it from
//! (`glyphcraft_compile::math`; row `open.compiledIsLossy`), so an opened math font exports the
//! same table.
//!
//! | In the table | In the document |
//! |---|---|
//! | the constants and `MinConnectorOverlap` | a dictionary of numbers by the specification's names in the default master's user data, [`CONSTANTS_KEY`]; constants that are zero are left out |
//! | the extended shape coverage | the key [`EXTENDED_SHAPE_KEY`] in the glyph's user data |
//! | vertical and horizontal variants and assemblies | [`VARIANTS_KEY`] in the glyph's user data: `hVariants`, `vVariants` (glyph names) and `hAssembly`, `vAssembly` (parts as `[name, flags, start connector, end connector]`) |
//! | italic correction | the anchor `math.ic` at the advance width plus the correction; an assembly's italic correction goes on the anchor of its last part, where the compiler takes it from |
//! | top accent attachment | the anchor `math.ta` |
//! | math kerning | the anchors `math.tr1`, `math.tl1`, `math.br1`, `math.bl1` and on: each a kern value at a correction height; the last value has no height in the table, so its anchor sits at the glyph's top (one unit above the previous height at least) |
//!
//! An anchor of a glyph without its own height is at the glyph's top. The advances of variants
//! and parts are not kept: the compiler measures them from the glyphs again. Device and variation
//! index tables of the values are not read; the default values stay (a variable font's `MATH`
//! varies through them), with a warning.
//!
//! Only the glyphs in the first [`MAX_ENTRIES`] places of each coverage list are read, and at most
//! [`MAX_VARIANTS`] variants, [`MAX_PARTS`] parts and [`MAX_KERN_POINTS`] kern points a glyph
//! has, [`MAX_ITEMS`] of them for the whole table.

use std::collections::BTreeMap;
use std::sync::Arc;

use glyphcraft_model::plist::{Array, Dict, Number, Str, Value};
use glyphcraft_model::{Anchor, MAX_COORDINATE};
use skrifa::MetadataProvider;
use skrifa::prelude::{LocationRef, Size};
use skrifa::raw::tables::layout::CoverageTable;
use skrifa::raw::tables::math::{Math, MathConstants, MathKern, MathValueRecord};
use skrifa::raw::types::{GlyphId, Tag};
use skrifa::raw::{FontRead, FontRef, TableProvider};

use crate::Decompiled;

/// The tables [`import`] reads, which `lib.rs` leaves out of its "tables not read" warning.
pub(crate) const TABLES: [&str; 1] = ["MATH"];

/// Most glyphs read from one coverage list of the table.
pub const MAX_ENTRIES: usize = 16_384;
/// Most variants of one glyph in one direction.
pub const MAX_VARIANTS: usize = 256;
/// Most parts of one assembly.
pub const MAX_PARTS: usize = 256;
/// Most kerning points of one corner of a glyph.
pub const MAX_KERN_POINTS: usize = 64;
/// Most variants, parts and kerning points read from one table: many glyphs can share one list.
pub const MAX_ITEMS: usize = 1_000_000;
/// Where counting the glyphs of a coverage list stops. A list without repeats is no longer; ranges
/// that overlap can make it as long as the square of that.
const MAX_COUNTED: usize = 65_536;

/// The master's dictionary of constants (`glyphcraft_compile::math::CONSTANTS_KEY`).
pub const CONSTANTS_KEY: &str = "com.nagwa.MATHPlugin.constants";
/// A glyph's variants and assemblies.
pub const VARIANTS_KEY: &str = "com.nagwa.MATHPlugin.variants";
/// Marks a glyph as an extended shape.
pub const EXTENDED_SHAPE_KEY: &str = "com.nagwa.MATHPlugin.extendedShape";
const MIN_CONNECTOR_OVERLAP: &str = "MinConnectorOverlap";
const ITALIC_ANCHOR: &str = "math.ic";
const TOP_ACCENT_ANCHOR: &str = "math.ta";

/// The constants in table order, by the specification's names.
pub const CONSTANT_NAMES: [&str; 56] = [
    "ScriptPercentScaleDown",
    "ScriptScriptPercentScaleDown",
    "DelimitedSubFormulaMinHeight",
    "DisplayOperatorMinHeight",
    "MathLeading",
    "AxisHeight",
    "AccentBaseHeight",
    "FlattenedAccentBaseHeight",
    "SubscriptShiftDown",
    "SubscriptTopMax",
    "SubscriptBaselineDropMin",
    "SuperscriptShiftUp",
    "SuperscriptShiftUpCramped",
    "SuperscriptBottomMin",
    "SuperscriptBaselineDropMax",
    "SubSuperscriptGapMin",
    "SuperscriptBottomMaxWithSubscript",
    "SpaceAfterScript",
    "UpperLimitGapMin",
    "UpperLimitBaselineRiseMin",
    "LowerLimitGapMin",
    "LowerLimitBaselineDropMin",
    "StackTopShiftUp",
    "StackTopDisplayStyleShiftUp",
    "StackBottomShiftDown",
    "StackBottomDisplayStyleShiftDown",
    "StackGapMin",
    "StackDisplayStyleGapMin",
    "StretchStackTopShiftUp",
    "StretchStackBottomShiftDown",
    "StretchStackGapAboveMin",
    "StretchStackGapBelowMin",
    "FractionNumeratorShiftUp",
    "FractionNumeratorDisplayStyleShiftUp",
    "FractionDenominatorShiftDown",
    "FractionDenominatorDisplayStyleShiftDown",
    "FractionNumeratorGapMin",
    "FractionNumDisplayStyleGapMin",
    "FractionRuleThickness",
    "FractionDenominatorGapMin",
    "FractionDenomDisplayStyleGapMin",
    "SkewedFractionHorizontalGap",
    "SkewedFractionVerticalGap",
    "OverbarVerticalGap",
    "OverbarRuleThickness",
    "OverbarExtraAscender",
    "UnderbarVerticalGap",
    "UnderbarRuleThickness",
    "UnderbarExtraDescender",
    "RadicalVerticalGap",
    "RadicalDisplayStyleVerticalGap",
    "RadicalRuleThickness",
    "RadicalExtraAscender",
    "RadicalKernBeforeDegree",
    "RadicalKernAfterDegree",
    "RadicalDegreeBottomRaisePercent",
];

/// The corners math kerning applies to, in the order of a `MathKernInfoRecord`.
const SIDES: [Side; 4] = [
    Side { prefix: "math.tr", right: true },
    Side { prefix: "math.tl", right: false },
    Side { prefix: "math.br", right: true },
    Side { prefix: "math.bl", right: false },
];

#[derive(Clone, Copy)]
struct Side {
    prefix: &'static str,
    right: bool,
}

impl Side {
    /// The anchor x that gives the kern value `kern`, for a glyph `width` wide.
    fn anchor_x(self, kern: f64, width: f64) -> f64 {
        if self.right { kern + width } else { -kern }
    }
}

/// One part of a glyph assembly.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    glyph: String,
    flags: u16,
    start: f64,
    end: f64,
}

/// The variants and assemblies of one glyph.
#[derive(Clone, Debug, Default, PartialEq)]
struct Variants {
    h_variants: Vec<String>,
    v_variants: Vec<String>,
    h_assembly: Vec<Part>,
    v_assembly: Vec<Part>,
}

impl Variants {
    fn is_empty(&self) -> bool {
        self.h_variants.is_empty() && self.v_variants.is_empty() && self.h_assembly.is_empty() && self.v_assembly.is_empty()
    }

    /// The stored form, keys in the compiler's order, only those with content.
    fn to_value(&self) -> Value {
        let list = |items: Vec<Value>| Value::Array(Array { items, ..Default::default() });
        let names = |names: &[String]| list(names.iter().map(|n| Value::String(Str::new(n.as_str()))).collect());
        let parts = |parts: &[Part]| {
            list(
                parts
                    .iter()
                    .map(|p| {
                        list(vec![
                            Value::String(Str::new(p.glyph.as_str())),
                            Value::Number(Number::int(i64::from(p.flags))),
                            number_value(p.start),
                            number_value(p.end),
                        ])
                    })
                    .collect(),
            )
        };
        let mut d = Dict::new();
        if !self.h_assembly.is_empty() {
            d.insert("hAssembly", parts(&self.h_assembly));
        }
        if !self.h_variants.is_empty() {
            d.insert("hVariants", names(&self.h_variants));
        }
        if !self.v_assembly.is_empty() {
            d.insert("vAssembly", parts(&self.v_assembly));
        }
        if !self.v_variants.is_empty() {
            d.insert("vVariants", names(&self.v_variants));
        }
        Value::Dict(d)
    }
}

fn number_value(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        Value::Number(Number::int(v as i64))
    } else {
        Number::float(v).map_or(Value::Number(Number::int(0)), Value::Number)
    }
}

/// What the table says about one glyph.
#[derive(Default)]
struct PerGlyph {
    extended: bool,
    variants: Variants,
    /// The italic correction, from the glyph's list or from an assembly that ends in it.
    italic: Option<f64>,
    accent: Option<f64>,
    /// Per corner, the kern values with the height each applies below; the last has none.
    kerns: [Vec<(f64, Option<f64>)>; 4],
}

impl PerGlyph {
    fn anchors(&self, width: f64, top: f64) -> Vec<Anchor> {
        let mut out = Vec::new();
        if let Some(ic) = self.italic.filter(|v| *v != 0.0) {
            out.push(Anchor::new(ITALIC_ANCHOR, width + ic, top));
        }
        if let Some(x) = self.accent {
            out.push(Anchor::new(TOP_ACCENT_ANCHOR, x, top));
        }
        for (side, points) in SIDES.iter().zip(&self.kerns) {
            let mut previous: Option<f64> = None;
            for (i, (kern, height)) in points.iter().enumerate() {
                // The compiler sorts by height and drops the last one, so any height above the
                // others keeps the order.
                let y = height.unwrap_or_else(|| previous.map_or(top, |p| top.max(p + 1.0)));
                previous = Some(y);
                out.push(Anchor::new(format!("{}{}", side.prefix, i + 1), side.anchor_x(*kern, width), y));
            }
        }
        out
    }
}

/// The font as the reader needs it, by glyph id.
struct Glyphs<'a> {
    names: &'a [String],
    widths: &'a [f64],
    top: &'a dyn Fn(usize) -> f64,
}

/// What a `MATH` table holds, as the source stores it.
#[derive(Default)]
struct Collected {
    constants: Vec<(&'static str, f64)>,
    glyphs: BTreeMap<usize, PerGlyph>,
}

/// Counts what was left out, for the warnings.
#[derive(Default)]
struct Cut {
    notes: Vec<String>,
    long_lists: usize,
    outside: usize,
    devices: usize,
    /// Variants, parts and kern points kept so far, against [`MAX_ITEMS`].
    items: usize,
    full: bool,
}

impl Cut {
    /// Whether a list of `n` more items fits in [`MAX_ITEMS`]; it is counted when it does.
    fn room(&mut self, n: usize) -> bool {
        let items = self.items.saturating_add(n);
        if items > MAX_ITEMS {
            self.full = true;
            return false;
        }
        self.items = items;
        true
    }
}

/// The first [`MAX_ENTRIES`] glyphs of `coverage` with their values.
fn covered<'v, T>(coverage: CoverageTable<'_>, values: &'v [T], what: &str, cut: &mut Cut) -> Vec<(usize, &'v T)> {
    let count = coverage.iter().take(MAX_COUNTED).count().min(values.len());
    if count > MAX_ENTRIES {
        cut.notes.push(format!("the {what} of the `MATH` table lists {count} glyphs; only the first {MAX_ENTRIES} were read"));
    }
    coverage.iter().zip(values).take(MAX_ENTRIES).map(|(g, v)| (usize::from(g.to_u16()), v)).collect()
}

fn coverage_glyphs(coverage: CoverageTable<'_>, what: &str, cut: &mut Cut) -> Vec<usize> {
    let count = coverage.iter().take(MAX_COUNTED).count();
    if count > MAX_ENTRIES {
        cut.notes.push(format!("the {what} of the `MATH` table lists {count} glyphs; only the first {MAX_ENTRIES} were read"));
    }
    coverage.iter().take(MAX_ENTRIES).map(|g| usize::from(g.to_u16())).collect()
}

fn value(r: &MathValueRecord, cut: &mut Cut) -> f64 {
    if !r.device_offset().is_null() {
        cut.devices += 1;
    }
    f64::from(r.value().to_i16())
}

/// The constants in [`CONSTANT_NAMES`] order.
fn constants(c: &MathConstants, cut: &mut Cut) -> [f64; 56] {
    let mut v = |r: &MathValueRecord| value(r, cut);
    [
        f64::from(c.script_percent_scale_down()),
        f64::from(c.script_script_percent_scale_down()),
        f64::from(c.delimited_sub_formula_min_height().to_u16()),
        f64::from(c.display_operator_min_height().to_u16()),
        v(c.math_leading()),
        v(c.axis_height()),
        v(c.accent_base_height()),
        v(c.flattened_accent_base_height()),
        v(c.subscript_shift_down()),
        v(c.subscript_top_max()),
        v(c.subscript_baseline_drop_min()),
        v(c.superscript_shift_up()),
        v(c.superscript_shift_up_cramped()),
        v(c.superscript_bottom_min()),
        v(c.superscript_baseline_drop_max()),
        v(c.sub_superscript_gap_min()),
        v(c.superscript_bottom_max_with_subscript()),
        v(c.space_after_script()),
        v(c.upper_limit_gap_min()),
        v(c.upper_limit_baseline_rise_min()),
        v(c.lower_limit_gap_min()),
        v(c.lower_limit_baseline_drop_min()),
        v(c.stack_top_shift_up()),
        v(c.stack_top_display_style_shift_up()),
        v(c.stack_bottom_shift_down()),
        v(c.stack_bottom_display_style_shift_down()),
        v(c.stack_gap_min()),
        v(c.stack_display_style_gap_min()),
        v(c.stretch_stack_top_shift_up()),
        v(c.stretch_stack_bottom_shift_down()),
        v(c.stretch_stack_gap_above_min()),
        v(c.stretch_stack_gap_below_min()),
        v(c.fraction_numerator_shift_up()),
        v(c.fraction_numerator_display_style_shift_up()),
        v(c.fraction_denominator_shift_down()),
        v(c.fraction_denominator_display_style_shift_down()),
        v(c.fraction_numerator_gap_min()),
        v(c.fraction_num_display_style_gap_min()),
        v(c.fraction_rule_thickness()),
        v(c.fraction_denominator_gap_min()),
        v(c.fraction_denom_display_style_gap_min()),
        v(c.skewed_fraction_horizontal_gap()),
        v(c.skewed_fraction_vertical_gap()),
        v(c.overbar_vertical_gap()),
        v(c.overbar_rule_thickness()),
        v(c.overbar_extra_ascender()),
        v(c.underbar_vertical_gap()),
        v(c.underbar_rule_thickness()),
        v(c.underbar_extra_descender()),
        v(c.radical_vertical_gap()),
        v(c.radical_display_style_vertical_gap()),
        v(c.radical_rule_thickness()),
        v(c.radical_extra_ascender()),
        v(c.radical_kern_before_degree()),
        v(c.radical_kern_after_degree()),
        f64::from(c.radical_degree_bottom_raise_percent()),
    ]
}

/// The kern points of one corner: values with their heights, the last without.
fn kern_points(kern: &MathKern, cut: &mut Cut) -> Vec<(f64, Option<f64>)> {
    let count = kern.kern_values().len();
    if count > MAX_KERN_POINTS {
        cut.long_lists += 1;
    }
    if !cut.room(count.min(MAX_KERN_POINTS)) {
        return Vec::new();
    }
    let heights: Vec<f64> = kern.correction_height().iter().take(MAX_KERN_POINTS).map(|h| value(h, cut)).collect();
    let values: Vec<f64> = kern.kern_values().iter().take(MAX_KERN_POINTS).map(|k| value(k, cut)).collect();
    values.iter().enumerate().map(|(i, k)| (*k, heights.get(i).copied())).collect()
}

/// The entry of glyph `gid`, or `None` (counted) when the font has no such glyph.
fn slot<'a>(out: &'a mut Collected, glyphs: &Glyphs, gid: usize, cut: &mut Cut) -> Option<&'a mut PerGlyph> {
    if gid < glyphs.names.len() {
        Some(out.glyphs.entry(gid).or_default())
    } else {
        cut.outside += 1;
        None
    }
}

fn read_glyph_info(math: &Math, glyphs: &Glyphs, out: &mut Collected, cut: &mut Cut, warnings: &mut Vec<String>) {
    let Ok(info) = math.math_glyph_info() else {
        warnings
            .push("the glyph data of the `MATH` table could not be read: italic corrections, accents, kerning and extended shapes are lost".into());
        return;
    };
    match info.math_italics_correction_info() {
        Some(Ok(t)) => match t.coverage() {
            Ok(coverage) => {
                for (gid, r) in covered(coverage, t.italics_correction(), "italic corrections", cut) {
                    let v = value(r, cut);
                    if let Some(e) = slot(out, glyphs, gid, cut) {
                        e.italic = Some(v);
                    }
                }
            }
            Err(_) => warnings.push("the italic corrections of the `MATH` table could not be read".into()),
        },
        Some(Err(_)) => warnings.push("the italic corrections of the `MATH` table could not be read".into()),
        None => {}
    }
    match info.math_top_accent_attachment() {
        Some(Ok(t)) => match t.top_accent_coverage() {
            Ok(coverage) => {
                for (gid, r) in covered(coverage, t.top_accent_attachment(), "top accent attachments", cut) {
                    let v = value(r, cut);
                    if let Some(e) = slot(out, glyphs, gid, cut) {
                        e.accent = Some(v);
                    }
                }
            }
            Err(_) => warnings.push("the top accents of the `MATH` table could not be read".into()),
        },
        Some(Err(_)) => warnings.push("the top accents of the `MATH` table could not be read".into()),
        None => {}
    }
    match info.extended_shape_coverage() {
        Some(Ok(coverage)) => {
            for gid in coverage_glyphs(coverage, "extended shapes", cut) {
                if let Some(e) = slot(out, glyphs, gid, cut) {
                    e.extended = true;
                }
            }
        }
        Some(Err(_)) => warnings.push("the extended shapes of the `MATH` table could not be read".into()),
        None => {}
    }
    match info.math_kern_info() {
        Some(Ok(t)) => match t.math_kern_coverage() {
            Ok(coverage) => {
                let data = t.offset_data();
                for (gid, record) in covered(coverage, t.math_kern_info_records(), "math kerning", cut) {
                    let corners = [
                        record.top_right_math_kern(data),
                        record.top_left_math_kern(data),
                        record.bottom_right_math_kern(data),
                        record.bottom_left_math_kern(data),
                    ];
                    let read: Vec<Vec<(f64, Option<f64>)>> = corners
                        .into_iter()
                        .map(|k| match k {
                            Some(Ok(k)) => kern_points(&k, cut),
                            _ => Vec::new(),
                        })
                        .collect();
                    if let Some(e) = slot(out, glyphs, gid, cut) {
                        for (to, from) in e.kerns.iter_mut().zip(read) {
                            *to = from;
                        }
                    }
                }
            }
            Err(_) => warnings.push("the math kerning of the `MATH` table could not be read".into()),
        },
        Some(Err(_)) => warnings.push("the math kerning of the `MATH` table could not be read".into()),
        None => {}
    }
}

fn read_variants(math: &Math, glyphs: &Glyphs, out: &mut Collected, cut: &mut Cut, warnings: &mut Vec<String>) {
    let Ok(variants) = math.math_variants() else {
        warnings.push("the variants of the `MATH` table could not be read: size variants and assemblies are lost".into());
        return;
    };
    let overlap = f64::from(variants.min_connector_overlap().to_u16());
    if overlap != 0.0 {
        out.constants.push((MIN_CONNECTOR_OVERLAP, overlap));
    }
    for horizontal in [true, false] {
        let (coverage, constructions) = if horizontal {
            (variants.horiz_glyph_coverage(), variants.horiz_glyph_constructions())
        } else {
            (variants.vert_glyph_coverage(), variants.vert_glyph_constructions())
        };
        let coverage = match coverage {
            Some(Ok(c)) => c,
            Some(Err(_)) => {
                warnings.push("a coverage list of the variants in the `MATH` table could not be read".into());
                continue;
            }
            None => continue,
        };
        let what = if horizontal { "horizontal variants" } else { "vertical variants" };
        for (i, gid) in coverage_glyphs(coverage, what, cut).into_iter().enumerate() {
            let Some(base) = glyphs.names.get(gid) else {
                cut.outside += 1;
                continue;
            };
            let Ok(construction) = constructions.get(i) else {
                warnings.push(format!("the variants of glyph `{base}` in the `MATH` table could not be read"));
                continue;
            };
            let name = |g: u16| glyphs.names.get(usize::from(g)).cloned();
            let records = construction.math_glyph_variant_records();
            if records.len() > MAX_VARIANTS {
                cut.long_lists += 1;
            }
            let mut list: Vec<String> = Vec::new();
            let shown = if cut.room(records.len().min(MAX_VARIANTS)) { MAX_VARIANTS } else { 0 };
            for r in records.iter().take(shown) {
                match name(r.variant_glyph().to_u16()) {
                    Some(n) => list.push(n),
                    None => cut.outside += 1,
                }
            }
            let mut assembly: Vec<Part> = Vec::new();
            let mut ic = 0.0;
            let mut last = None;
            if let Some(a) = construction.glyph_assembly() {
                match a {
                    Ok(a) => {
                        ic = value(a.italics_correction(), cut);
                        let parts = a.part_records();
                        if parts.len() > MAX_PARTS {
                            cut.long_lists += 1;
                        }
                        let shown = if cut.room(parts.len().min(MAX_PARTS)) { MAX_PARTS } else { 0 };
                        for p in parts.iter().take(shown) {
                            let gid = usize::from(p.glyph_id().to_u16());
                            match glyphs.names.get(gid) {
                                Some(n) => {
                                    assembly.push(Part {
                                        glyph: n.clone(),
                                        flags: p.part_flags().bits(),
                                        start: f64::from(p.start_connector_length().to_u16()),
                                        end: f64::from(p.end_connector_length().to_u16()),
                                    });
                                    last = Some(gid);
                                }
                                None => cut.outside += 1,
                            }
                        }
                    }
                    Err(_) => warnings.push(format!("the assembly of glyph `{base}` in the `MATH` table could not be read")),
                }
            }
            let entry = out.glyphs.entry(gid).or_default();
            if horizontal {
                (entry.variants.h_variants, entry.variants.h_assembly) = (list, assembly);
            } else {
                (entry.variants.v_variants, entry.variants.v_assembly) = (list, assembly);
            }
            // The compiler takes an assembly's italic correction from its last part's anchor.
            if let (Some(last), true) = (last, ic != 0.0) {
                let part = out.glyphs.entry(last).or_default();
                match part.italic {
                    Some(own) if own != ic => cut.notes.push(format!(
                        "glyph `{}` has an italic correction of its own ({own}) and ends an assembly with another ({ic}); the first one is kept",
                        glyphs.names.get(last).map_or("", String::as_str)
                    )),
                    _ => part.italic = Some(ic),
                }
            }
        }
    }
}

/// Reads `math` for a font whose glyphs are `glyphs`.
fn read(math: &Math, glyphs: &Glyphs, warnings: &mut Vec<String>) -> Collected {
    let mut out = Collected::default();
    let mut cut = Cut::default();
    match math.math_constants() {
        Ok(c) => {
            let values = constants(&c, &mut cut);
            out.constants = CONSTANT_NAMES.iter().copied().zip(values).filter(|(_, v)| *v != 0.0).collect();
        }
        Err(_) => warnings.push("the constants of the `MATH` table could not be read".into()),
    }
    read_glyph_info(math, glyphs, &mut out, &mut cut, warnings);
    read_variants(math, glyphs, &mut out, &mut cut, warnings);
    warnings.append(&mut cut.notes);
    if cut.long_lists > 0 {
        warnings.push(format!(
            "{} {lists} longer than the limits ({MAX_VARIANTS} variants, {MAX_PARTS} parts, {MAX_KERN_POINTS} kern points); the first entries of each were read",
            cut.long_lists, lists = glyphcraft_model::noun(cut.long_lists, "list of the `MATH` table is", "lists of the `MATH` table are")));
    }
    if cut.full {
        warnings.push(format!(
            "the `MATH` table holds more than {MAX_ITEMS} variants, assembly parts and kern points; the lists past that were left out"
        ));
    }
    if cut.outside > 0 {
        warnings.push(format!(
            "the `MATH` table names {} {glyphs} left out",
            cut.outside,
            glyphs =
                glyphcraft_model::noun(cut.outside, "glyph that the font does not have; it was", "glyphs that the font does not have; they were")
        ));
    }
    if cut.devices > 0 {
        warnings.push(format!(
            "{} {values}",
            cut.devices,
            values = glyphcraft_model::noun(
                cut.devices,
                "value of the `MATH` table has device or variation tables, which were not read: the default value was kept",
                "values of the `MATH` table have device or variation tables, which were not read: the default values were kept"
            )
        ));
    }
    out
}

/// Reads the `MATH` table of `sfnt` into `d.font`, adding what was left out to `d.warnings`.
/// Run before anything that adds or removes glyphs: the table names glyphs by their place in
/// the font.
pub(crate) fn import(sfnt: &FontRef, d: &mut Decompiled) {
    let Some(data) = sfnt.table_data(Tag::new(b"MATH")) else { return };
    let Ok(math) = Math::read(data) else {
        d.warnings.push("the `MATH` table could not be read: the math data is lost".into());
        return;
    };
    let count = d.font.glyphs.len();
    if usize::from(sfnt.maxp().map(|m| m.num_glyphs()).unwrap_or(0)) != count {
        d.warnings.push("the `MATH` table was not read: the font's glyphs do not match its glyph count".into());
        return;
    }
    let names: Vec<String> = d.font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect();
    let metrics = sfnt.glyph_metrics(Size::unscaled(), LocationRef::default());
    let widths: Vec<f64> =
        (0..count).map(|i| u32::try_from(i).ok().and_then(|i| metrics.advance_width(GlyphId::new(i))).map_or(0.0, f64::from)).collect();
    let top = |i: usize| {
        let bounds = u32::try_from(i).ok().and_then(|i| metrics.bounds(GlyphId::new(i)));
        bounds.map_or(0.0, |b| f64::from(b.y_max).ceil()).clamp(-MAX_COORDINATE, MAX_COORDINATE)
    };
    let glyphs = Glyphs { names: &names, widths: &widths, top: &top };
    let collected = read(&math, &glyphs, &mut d.warnings);
    apply(collected, &glyphs, d);
}

fn apply(collected: Collected, glyphs: &Glyphs, d: &mut Decompiled) {
    let Some(master) = d.font.masters.first().map(|m| m.id.clone()) else { return };
    let mut dict = Dict::new();
    for (name, v) in &collected.constants {
        dict.insert(*name, number_value(*v));
    }
    if let Some(m) = Arc::make_mut(&mut d.font.masters).first_mut() {
        m.user_data.0.insert(CONSTANTS_KEY, Value::Dict(dict));
    }
    for (gid, per) in collected.glyphs {
        let Some(mut glyph) = d.font.glyphs.get_mut_at(gid) else { continue };
        if per.extended {
            glyph.info.user_data.0.insert(EXTENDED_SHAPE_KEY, Value::Bool(true));
        }
        if !per.variants.is_empty() {
            glyph.info.user_data.0.insert(VARIANTS_KEY, per.variants.to_value());
        }
        let width = glyphs.widths.get(gid).copied().unwrap_or(0.0);
        let anchors = per.anchors(width, (glyphs.top)(gid));
        if let Some(layer) = glyph.layer_mut(&master) {
            layer.anchors.extend(anchors);
        }
    }
}

#[cfg(test)]
#[path = "math_tests.rs"]
pub(crate) mod tests;
