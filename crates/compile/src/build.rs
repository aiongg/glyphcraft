//! Per-table builders and assembly (`docs/spec/40-compile.md` §§ 1.5, 1.8).
//!
//! The builders read only the resolved font, what [`crate::info`] derives from it, the final
//! glyph order and the prepared outlines. `glyf`/`loca` come first: composite bounds, side
//! bearings, `hhea` and `vhea` extents, `maxp` limits and the `head` box all follow from the
//! written glyphs.
//!
//! Every field is derived as fontc 1.0.0 derives it (`fontbe/src`, Apache-2.0, see `NOTICE`):
//! composite bounds, `USE_MY_METRICS` and component flags from `glyphs.rs`; `hmtx`, `hhea`,
//! `maxp` and the `head` box from `metrics_and_limits.rs`; `vhea` and `vmtx` from
//! `vertical_metrics.rs`; `head` from `head.rs`; `OS/2` from `os2.rs`; `post` from `post.rs`.
//! Where GlyphCraft writes something else, `docs/spec/40-compile.md` › Where GlyphCraft differs
//! from fontc says what and why.
//!
//! A font with CFF outlines (which fontc does not write) follows ufo2ft's `OutlineOTFCompiler`
//! (MIT, see `NOTICE`) and what fontTools recomputes when it saves one: `CFF ` in place of
//! `glyf`/`loca`, `maxp` 0.5, `post` 3.0, glyph boxes from the charstrings rounded half up for
//! `hmtx` and `vmtx`, rounded outwards for the `hhea` and `vhea` extents, and the `head` box from
//! the CFF `FontBBox`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glyphcraft_geom::{Affine, Point, Rect};
use glyphcraft_model::{MAX_OUTLINE_ELEMENTS, ModelError, Resolved, ResolvedGlyph, SourceFormat};
use read_fonts::tables::gdef::Gdef;
use read_fonts::{FontData, FontRead};
use write_fonts::FontBuilder;
use write_fonts::tables::glyf::{Anchor, Bbox, Component, ComponentFlags, CompositeGlyph, GlyfLocaBuilder, Glyph as TtGlyph, SimpleGlyph, Transform};
use write_fonts::tables::head::{Flags, Head, MacStyle};
use write_fonts::tables::hhea::Hhea;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::loca::LocaFormat;
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::name::{Name, NameRecord};
use write_fonts::tables::os2::{Os2, SelectionFlags};
use write_fonts::tables::post::Post;
use write_fonts::tables::vhea::Vhea;
use write_fonts::tables::vmtx::Vmtx;
use write_fonts::types::{F2Dot14, FWord, Fixed, GlyphId, GlyphId16, LongDateTime, NameId, Tag, UfWord, Version16Dot16};

use crate::cff;
use crate::export_params::Web;
use crate::info::{self, Info};
use crate::layout_tables::NamePlace;
use crate::outline::{Flavour, Prepared};
use crate::ufo_flags;
use crate::{CompileError, MAX_POST_NAMES, MAX_TT_POINTS, Options, i16_of, ot_round, ranges, u16_of};

/// Seconds between 1904-01-01 (the `head` epoch) and 1970-01-01 (the Unix epoch).
const HEAD_EPOCH_OFFSET: i64 = 2_082_844_800;

fn table<E: std::fmt::Display>(table: &'static str) -> impl Fn(E) -> CompileError {
    move |e| CompileError::Table { table, message: e.to_string() }
}

struct Built {
    glyph: TtGlyph,
    /// The entry of a glyph with cubic curves, which `write-fonts` cannot write; `glyph` holds
    /// its points and box.
    cubic: Option<crate::cubic::Encoded>,
    /// Points and contours (simple glyphs), for `maxp`.
    points: u16,
    contours: u16,
}

/// The written component transform as an affine map: F2Dot14 values and whole-unit offsets, as
/// a reader of the font sees it.
fn written_affine(c: &Component) -> Affine {
    let Anchor::Offset { x, y } = c.anchor else { return Affine::IDENTITY };
    let t = &c.transform;
    Affine::new([f64::from(t.xx.to_f32()), f64::from(t.yx.to_f32()), f64::from(t.xy.to_f32()), f64::from(t.yy.to_f32()), f64::from(x), f64::from(y)])
}

/// `glyf` entries for every glyph of the order.
fn build_glyphs(
    order: &[ResolvedGlyph],
    outlines: &[Prepared],
    use_my_metrics: bool,
    stated: &HashMap<String, ufo_flags::GlyphFlags>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Built>, CompileError> {
    let gids: HashMap<&str, u16> = order.iter().enumerate().filter_map(|(i, g)| Some((g.name.as_str(), u16::try_from(i).ok()?))).collect();
    let widths: HashMap<&str, f64> = order.iter().map(|g| (g.name.as_str(), g.width)).collect();
    let mut built = Vec::with_capacity(order.len());
    for (g, prepared) in order.iter().zip(outlines) {
        let glyph_error = |message: String| CompileError::Glyph { glyph: g.name.clone(), message };
        let entry = match prepared {
            Prepared::Empty => Built { glyph: TtGlyph::Empty, cubic: None, points: 0, contours: 0 },
            Prepared::Simple(_) | Prepared::Points(_) | Prepared::Cubic(_) => {
                let cubic = match prepared {
                    Prepared::Cubic(c) => Some(c.encode().map_err(glyph_error)?),
                    _ => None,
                };
                let simple = match prepared {
                    Prepared::Points(simple) => simple.clone(),
                    Prepared::Cubic(c) => c.glyph.clone(),
                    Prepared::Simple(path) => SimpleGlyph::from_bezpath(path).map_err(|e| glyph_error(format!("{e:?}")))?,
                    _ => SimpleGlyph::default(),
                };
                let point_count: usize = simple.contours.iter().map(|c| c.len()).sum();
                if point_count > MAX_TT_POINTS || simple.contours.len() > MAX_TT_POINTS {
                    return Err(glyph_error(format!("the outline has {point_count} points; a TrueType glyph holds at most {MAX_TT_POINTS}")));
                }
                let (points, contours) = (u16::try_from(point_count).unwrap_or(u16::MAX), u16::try_from(simple.contours.len()).unwrap_or(u16::MAX));
                Built { glyph: if contours == 0 { TtGlyph::Empty } else { TtGlyph::Simple(simple) }, cubic, points, contours }
            }
            Prepared::Composite { components, overlaps } => {
                let mut parts = Vec::with_capacity(components.len());
                let glyph_flags = stated.get(&g.name);
                let bases: Vec<&str> = components.iter().map(|c| c.base.as_str()).collect();
                let flags = glyph_flags.and_then(|f| f.for_components(&bases)).unwrap_or_default();
                // The first component the source marks with `useMyMetrics` true takes the flag. None
                // is chosen automatically once the source states the key, true or false, for any
                // component (`compile.componentFlags`).
                let marked = flags.iter().position(|s| s.use_my_metrics == Some(true));
                let mut metrics_from_component = flags.iter().any(|s| s.use_my_metrics.is_some());
                for (k, c) in components.iter().enumerate() {
                    let gid = gids.get(c.base.as_str()).ok_or_else(|| glyph_error(format!("the component `{}` is not in the font", c.base)))?;
                    let [a, b, cc, d, e, f] = c.transform.as_coeffs();
                    let own = flags.get(k).copied().unwrap_or_default();
                    // `USE_MY_METRICS` on the first component that has the glyph's advance and is
                    // not moved horizontally, scaled or turned (`compile.useMyMetrics`), unless the
                    // source states the flag for the component.
                    let use_my_metrics = match own.use_my_metrics {
                        Some(true) if marked == Some(k) => {
                            if widths.get(c.base.as_str()).is_some_and(|w| u16_of(*w) != u16_of(g.width)) {
                                warnings.push(format!(
                                    "the glyph `{}`: its component `{}` is marked to give the glyph its metrics, but their advances differ; the flag is written as the source states it",
                                    g.name, c.base
                                ));
                            }
                            true
                        }
                        Some(_) => false,
                        None => {
                            let auto = use_my_metrics
                                && !metrics_from_component
                                && widths.get(c.base.as_str()).is_some_and(|w| reuses_metrics(g.width, *w, &c.transform));
                            metrics_from_component |= auto;
                            auto
                        }
                    };
                    let component = Component::new(
                        GlyphId16::new(*gid),
                        Anchor::Offset { x: i16_of(e), y: i16_of(f) },
                        Transform { xx: F2Dot14::from_f64(a), yx: F2Dot14::from_f64(b), xy: F2Dot14::from_f64(cc), yy: F2Dot14::from_f64(d) },
                        // ROUND_XY_TO_GRID unless the source turns it off, as fontc and ufo2ft
                        // write it; OVERLAP_COMPOUND on the first component of a glyph the source
                        // marks as overlapping (`compile.componentFlags`), of one that keeps
                        // overlapping components (`compile.overlappingComponents`), and of any in a
                        // variable font (`compile.overlapFlags`).
                        ComponentFlags {
                            round_xy_to_grid: own.round_to_grid.unwrap_or(true),
                            use_my_metrics,
                            overlap_compound: k == 0 && (*overlaps || glyph_flags.is_some_and(|f| f.overlap)),
                            ..Default::default()
                        },
                    );
                    parts.push((component, Bbox::default()));
                }
                let composite = CompositeGlyph::try_from_iter(parts).map_err(|e| glyph_error(e.to_string()))?;
                Built { glyph: TtGlyph::Composite(composite), cubic: None, points: 0, contours: 0 }
            }
        };
        built.push(entry);
    }
    composite_boxes(&mut built, order)?;
    Ok(built)
}

/// Whether a composite of advance `width` can take its metrics from a component of advance
/// `component_width` placed by `transform`: the same advance once rounded, and a transform that
/// is the identity but for a vertical offset and a horizontal one that rounds to zero (fontc's
/// `can_reuse_metrics`, after ufo2ft's instruction compiler).
fn reuses_metrics(width: f64, component_width: f64, transform: &Affine) -> bool {
    if u16_of(width) != u16_of(component_width) {
        return false;
    }
    let [a, b, c, d, e, _] = transform.as_coeffs();
    [a, b, c, d, ot_round(e)] == [1.0, 0.0, 0.0, 1.0, 0.0]
}

/// Whether the font as written is monospaced, by the rule of the check of the flags ([`glyphcraft_spacing::monospace`]).
/// `gdef` is its `GDEF` table.
fn is_monospaced(order: &[ResolvedGlyph], gdef: Option<&[u8]>) -> bool {
    let advances: Vec<u16> = order.iter().map(|g| u16_of(g.width)).collect();
    let chars = order.iter().enumerate().flat_map(|(i, g)| g.unicodes.iter().map(move |c| (*c, i)));
    let gdef = gdef.and_then(|bytes| Gdef::read(FontData::new(bytes)).ok());
    let classes = gdef.as_ref().and_then(|g| g.glyph_class_def()).and_then(Result::ok);
    let is_mark = |glyph: usize| u32::try_from(glyph).is_ok_and(|g| classes.as_ref().is_some_and(|c| c.get(GlyphId::new(g)) == 3));
    glyphcraft_spacing::monospace::monospaced(&advances, chars, is_mark) == Some(true)
}

/// Sets every composite's box (`compile.compositeBounds`): the written points of the simple
/// glyphs it reaches, under the written transforms, rounded half up.
fn composite_boxes(built: &mut [Built], order: &[ResolvedGlyph]) -> Result<(), CompileError> {
    let mut boxes: Vec<(usize, Bbox)> = Vec::new();
    for (i, b) in built.iter().enumerate() {
        let TtGlyph::Composite(composite) = &b.glyph else { continue };
        let mut budget = MAX_OUTLINE_ELEMENTS;
        let mut rect: Option<Rect> = None;
        reach(built, composite, Affine::IDENTITY, 0, &mut budget, &mut rect)
            .ok_or_else(|| ModelError::OutlineTooLarge(order.get(i).map_or_else(String::new, |g| g.name.clone())))?;
        boxes.push((i, rect.unwrap_or_default().into()));
    }
    for (i, bbox) in boxes {
        if let Some(Built { glyph: TtGlyph::Composite(c), .. }) = built.get_mut(i) {
            c.bbox = bbox;
        }
    }
    Ok(())
}

/// Adds the points `composite` draws under `affine` to `rect`. `None` when the work exceeds the
/// budget or the nesting the depth limit.
fn reach(built: &[Built], composite: &CompositeGlyph, affine: Affine, depth: usize, budget: &mut usize, rect: &mut Option<Rect>) -> Option<()> {
    if depth > glyphcraft_model::MAX_COMPONENT_DEPTH {
        return None;
    }
    for c in composite.components() {
        // Charged for itself: a tree of composites of empty glyphs has no points to charge for.
        *budget = budget.checked_sub(1)?;
        let affine = affine * written_affine(c);
        match &built.get(usize::from(c.glyph.to_u16()))?.glyph {
            TtGlyph::Empty => {}
            TtGlyph::Simple(s) => {
                for p in s.contours.iter().flat_map(|c| c.iter()) {
                    *budget = budget.checked_sub(1)?;
                    let p = affine * Point::new(f64::from(p.x), f64::from(p.y));
                    *rect = Some(rect.map_or_else(|| Rect::from_points(p, p), |r| r.union_pt(p)));
                }
            }
            TtGlyph::Composite(inner) => reach(built, inner, affine, depth + 1, budget, rect)?,
        }
    }
    Some(())
}

/// `maxp`'s composite limits: (points, contours, depth) of the largest composite, as fontTools
/// computes them.
fn composite_limits(built: &[Built]) -> (u16, u16, u16) {
    fn limits(built: &[Built], i: usize, depth: usize, memo: &mut BTreeMap<usize, (u16, u16, u16)>) -> (u16, u16, u16) {
        if let Some(l) = memo.get(&i) {
            return *l;
        }
        let Some(b) = built.get(i) else { return (0, 0, 0) };
        let l = match &b.glyph {
            TtGlyph::Composite(c) if depth <= glyphcraft_model::MAX_COMPONENT_DEPTH => c.components().iter().fold((0u16, 0u16, 0u16), |acc, comp| {
                let child = limits(built, usize::from(comp.glyph.to_u16()), depth + 1, memo);
                (acc.0.saturating_add(child.0), acc.1.saturating_add(child.1), acc.2.max(child.2.saturating_add(1)))
            }),
            _ => (b.points, b.contours, 0),
        };
        memo.insert(i, l);
        l
    }
    let mut memo = BTreeMap::new();
    let mut max = (0u16, 0u16, 0u16);
    for (i, b) in built.iter().enumerate() {
        if matches!(b.glyph, TtGlyph::Composite(_)) {
            let l = limits(built, i, 0, &mut memo);
            max = (max.0.max(l.0), max.1.max(l.1), max.2.max(l.2));
        }
    }
    max
}

/// Advances and side bearings with their summaries, for `hhea`/`hmtx` or `vhea`/`vmtx`
/// (fontc's `MetricsBuilder`).
#[derive(Default)]
struct MetricsBuilder {
    metrics: Vec<LongMetric>,
    advance_max: u16,
    min_first: Option<i16>,
    min_second: Option<i16>,
    max_extent: Option<i16>,
}

impl MetricsBuilder {
    /// One glyph: its advance, its first side bearing and, when it has an outline, the extent
    /// of the outline along the advance.
    fn update(&mut self, advance: u16, side_bearing: i16, bounds: Option<i32>) {
        self.metrics.push(LongMetric::new(advance, side_bearing));
        self.advance_max = self.advance_max.max(advance);
        if let Some(bounds) = bounds {
            self.min_first = Some(self.min_first.map_or(side_bearing, |v| v.min(side_bearing)));
            let second = clamp16(i32::from(advance) - i32::from(side_bearing) - bounds);
            self.min_second = Some(self.min_second.map_or(second, |v| v.min(second)));
            let extent = clamp16(i32::from(side_bearing) + bounds);
            self.max_extent = Some(self.max_extent.map_or(extent, |v| v.max(extent)));
        }
    }

    /// The long metrics and the side bearings of the run of equal advances at the end, which
    /// need no advance of their own.
    fn split(&self) -> (Vec<LongMetric>, Vec<i16>) {
        let mut long = self.metrics.clone();
        let last = long.last().map(|m| m.advance);
        let run = long.iter().rev().take_while(|m| Some(m.advance) == last).count();
        let short = long.split_off(long.len() - run.saturating_sub(1));
        (long, short.into_iter().map(|m| m.side_bearing).collect())
    }
}

/// What the outline tables tell the metrics tables.
struct Boxes {
    /// Each glyph's integer box, as `hmtx`, `vmtx` and `head` read it; `None` when it draws
    /// nothing.
    glyphs: Vec<Option<Bbox>>,
    /// Each glyph's width and height, for the `hhea` and `vhea` extents.
    extents: Vec<Option<(i32, i32)>>,
    /// The `head` box.
    font: Bbox,
    /// `head.indexToLocFormat`: 1 for long `loca` offsets, else 0.
    loc_format: i16,
    /// `glyf` holds cubic curves: `head.glyphDataFormat` is 1.
    cubic: bool,
}

/// `glyf` and `loca`, with the boxes and `maxp` that follow from them.
/// `composite_programs`: the programs of composite glyphs, by index in the glyph order.
fn truetype(
    order: &[ResolvedGlyph],
    outlines: &[Prepared],
    composite_programs: &[(usize, Vec<u8>)],
    use_my_metrics: bool,
    stated: &HashMap<String, ufo_flags::GlyphFlags>,
    builder: &mut FontBuilder,
    warnings: &mut Vec<String>,
) -> Result<(Boxes, Maxp), CompileError> {
    let mut built = build_glyphs(order, outlines, use_my_metrics, stated, warnings)?;
    for (gid, program) in composite_programs {
        if let Some(Built { glyph: TtGlyph::Composite(c), .. }) = built.get_mut(*gid) {
            c.set_instructions(program);
        }
    }
    let (mut max_points, mut max_contours, mut max_elements) = (0u16, 0u16, 0u16);
    let mut boxes = Boxes {
        glyphs: Vec::with_capacity(built.len()),
        extents: Vec::with_capacity(built.len()),
        font: Bbox::default(),
        loc_format: 0,
        cubic: false,
    };
    let mut font_box: Option<Bbox> = None;
    for b in &built {
        max_points = max_points.max(b.points);
        max_contours = max_contours.max(b.contours);
        if let TtGlyph::Composite(c) = &b.glyph {
            max_elements = max_elements.max(u16::try_from(c.components().len()).unwrap_or(u16::MAX));
        }
        let bbox = b.glyph.bbox();
        if let Some(bbox) = bbox {
            font_box = Some(font_box.map_or(bbox, |f| f.union(bbox)));
        }
        boxes.glyphs.push(bbox);
        boxes.extents.push(bbox.map(|b| (i32::from(b.x_max) - i32::from(b.x_min), i32::from(b.y_max) - i32::from(b.y_min))));
    }
    boxes.font = font_box.unwrap_or_default();
    let (composite_points, composite_contours, depth) = composite_limits(&built);
    let mut glyf = GlyfLocaBuilder::new();
    for b in &built {
        let added = match &b.cubic {
            Some(entry) => glyf.add_glyph(entry),
            None => glyf.add_glyph(&b.glyph),
        };
        added.map_err(table("glyf"))?;
    }
    let (glyf, loca, loca_format) = glyf.build();
    let maxp = Maxp {
        num_glyphs: u16::try_from(order.len()).map_err(|_| CompileError::TooManyGlyphs(order.len()))?,
        max_points: Some(max_points),
        max_contours: Some(max_contours),
        max_composite_points: Some(composite_points),
        max_composite_contours: Some(composite_contours),
        max_zones: Some(1),
        max_twilight_points: Some(0),
        max_storage: Some(0),
        max_function_defs: Some(0),
        max_instruction_defs: Some(0),
        max_stack_elements: Some(0),
        max_size_of_instructions: Some(0),
        max_component_elements: Some(max_elements),
        max_component_depth: Some(depth),
    };
    builder.add_table(&loca).map_err(table("loca"))?;
    builder.add_table(&glyf).map_err(table("glyf"))?;
    let cubic = built.iter().filter(|b| b.cubic.is_some()).count();
    boxes.cubic = cubic > 0;
    if cubic > 0 {
        warnings.push(format!(
            "{cubic} {glyphs} written with cubic curves in glyf (glyphDataFormat 1), a draft of the format that few programs read",
            glyphs = glyphcraft_model::noun(cubic, "glyph is", "glyphs are")
        ));
    }
    boxes.loc_format = match loca_format {
        LocaFormat::Short => 0,
        LocaFormat::Long => 1,
    };
    Ok((boxes, maxp))
}

/// The `CFF ` table, with the boxes and `maxp` (version 0.5) that follow from it. Glyph boxes
/// are the drawn charstrings' bounds rounded half up, the extents rounded outwards and the font
/// box is the table's `FontBBox`, as fontTools recomputes `hmtx`, `hhea` and `head` from a CFF
/// table when it writes a font.
fn postscript(input: &CffInput, builder: &mut FontBuilder, warnings: &mut Vec<String>) -> Result<(Boxes, Maxp), CompileError> {
    let built = match input.cid {
        Some(plan) => crate::cid::build(
            plan,
            input.source,
            input.font,
            input.info,
            input.order,
            input.outlines,
            input.names,
            input.synthesised_notdef,
            input.hinting,
            input.two_decimals,
            input.project,
            input.rounding,
            input.cff.warn_unhinted,
            warnings,
        )?,
        None => cff::build(
            input.source,
            input.font,
            input.info,
            input.order,
            input.outlines,
            input.names,
            input.synthesised_notdef,
            input.hinting,
            input.two_decimals,
            input.project,
            input.rounding,
            input.cff,
            warnings,
        )?,
    };
    let clamp = |v: i64| i16::try_from(v.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or(0);
    let bbox = |[x_min, y_min, x_max, y_max]: [i64; 4]| Bbox { x_min: clamp(x_min), y_min: clamp(y_min), x_max: clamp(x_max), y_max: clamp(y_max) };
    let glyphs: Vec<Option<Bbox>> = if input.two_decimals {
        built.glyph_bounds.iter().map(|b| b.map(|b| bbox(crate::makeotf::metrics::int_box(&b)))).collect()
    } else {
        built.glyph_bounds.iter().map(|b| b.map(|b| bbox(b.round_with_tolerance(cff::ROUND_TOLERANCE)))).collect()
    };
    let font = if input.two_decimals { crate::makeotf::metrics::font_box(&glyphs) } else { bbox(built.font_bbox) };
    let boxes = Boxes {
        glyphs,
        extents: built
            .glyph_bounds
            .iter()
            .map(|b| {
                b.map(|b| {
                    let [x_min, y_min, x_max, y_max] = b.round_out();
                    let span = |a: i64, b: i64| i32::try_from(b.saturating_sub(a)).unwrap_or(i32::MAX);
                    (span(x_min, x_max), span(y_min, y_max))
                })
            })
            .collect(),
        font,
        loc_format: 0,
        cubic: false,
    };
    let maxp =
        Maxp { num_glyphs: u16::try_from(input.order.len()).map_err(|_| CompileError::TooManyGlyphs(input.order.len()))?, ..Default::default() };
    let table = if input.cff.optimize_widths { widths_optimized(built.table, warnings) } else { built.table };
    let table = if input.subroutinize { subroutinized(table, false, input.cff.max_subrs, warnings) } else { table };
    builder.add_raw(Tag::new(b"CFF "), table);
    Ok((boxes, maxp))
}

/// The source's Disable Subroutines parameter is on.
fn subroutines_disabled(font: &Resolved) -> bool {
    font.params.get(DISABLE_SUBROUTINES).and_then(glyphcraft_model::param_flag).unwrap_or(false)
}

/// The custom parameter that writes `CFF ` charstrings without subroutines.
const DISABLE_SUBROUTINES: &str = "Disable Subroutines";

/// `table` (a `CFF ` table, or `CFF2` when `cff2`) with its charstrings subroutinised
/// ([`glyphcraft_cff::subr::subroutinize_table`]), or `table` itself when that is not smaller. A
/// table the subroutiniser refuses (too many tokens, a self-check that failed) is kept as it is,
/// with a warning: the export never fails for want of subroutines.
fn subroutinized(table: Vec<u8>, cff2: bool, max_subrs: usize, warnings: &mut Vec<String>) -> Vec<u8> {
    use glyphcraft_cff::subr::{SubrOptions, subroutinize_table};
    match subroutinize_table(&table, cff2, &SubrOptions { max_subrs, ..SubrOptions::default() }) {
        Ok(out) if out.len() < table.len() => out,
        Ok(_) => table,
        Err(e) => {
            let name = if cff2 { "CFF2" } else { "CFF" };
            warnings.push(format!("the {name} table was written without subroutines: {e}"));
            table
        }
    }
}

/// `table` (a `CFF ` table) with the `defaultWidthX` and `nominalWidthX` that make its widths
/// smallest ([`glyphcraft_cff::subr::optimize_widths_table`]), or `table` itself, with a warning,
/// when that fails.
fn widths_optimized(table: Vec<u8>, warnings: &mut Vec<String>) -> Vec<u8> {
    match glyphcraft_cff::subr::optimize_widths_table(&table) {
        Ok((out, _)) => out,
        Err(e) => {
            warnings.push(format!("the CFF widths were written as they are: {e}"));
            table
        }
    }
}

/// The `CFF2` table of a variable font, subroutinised as [`subroutinized`] does when
/// `subroutinize`, with the boxes and `maxp` (version 0.5) of its outlines at the origin, rounded
/// as [`postscript`] rounds them.
fn cff2_table(
    built: &glyphcraft_cff::cff2::Cff2Built,
    glyphs: usize,
    subroutinize: bool,
    builder: &mut FontBuilder,
    warnings: &mut Vec<String>,
) -> Result<(Boxes, Maxp), CompileError> {
    let clamp = |v: i64| i16::try_from(v.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or(0);
    let bbox = |[x_min, y_min, x_max, y_max]: [i64; 4]| Bbox { x_min: clamp(x_min), y_min: clamp(y_min), x_max: clamp(x_max), y_max: clamp(y_max) };
    let union = built.glyph_bounds.iter().flatten().fold(None, |acc: Option<glyphcraft_cff::Bounds>, b| {
        Some(match acc {
            None => *b,
            Some(a) => glyphcraft_cff::Bounds {
                x_min: a.x_min.min(b.x_min),
                y_min: a.y_min.min(b.y_min),
                x_max: a.x_max.max(b.x_max),
                y_max: a.y_max.max(b.y_max),
            },
        })
    });
    let boxes = Boxes {
        glyphs: built.glyph_bounds.iter().map(|b| b.map(|b| bbox(b.round_with_tolerance(cff::ROUND_TOLERANCE)))).collect(),
        extents: built
            .glyph_bounds
            .iter()
            .map(|b| {
                b.map(|b| {
                    let [x_min, y_min, x_max, y_max] = b.round_out();
                    let span = |a: i64, b: i64| i32::try_from(b.saturating_sub(a)).unwrap_or(i32::MAX);
                    (span(x_min, x_max), span(y_min, y_max))
                })
            })
            .collect(),
        font: union.map_or(Bbox::default(), |u| bbox(u.round_out())),
        loc_format: 0,
        cubic: false,
    };
    let maxp = Maxp { num_glyphs: u16::try_from(glyphs).map_err(|_| CompileError::TooManyGlyphs(glyphs))?, ..Default::default() };
    let table =
        if subroutinize { subroutinized(built.table.clone(), true, glyphcraft_cff::subr::DEFAULT_MAX_SUBRS, warnings) } else { built.table.clone() };
    builder.add_raw(Tag::new(b"CFF2"), table);
    Ok((boxes, maxp))
}

/// What [`postscript`] reads.
struct CffInput<'a> {
    source: Option<&'a glyphcraft_model::Font>,
    font: &'a Resolved,
    info: &'a Info,
    order: &'a [ResolvedGlyph],
    outlines: &'a [Prepared],
    names: &'a [String],
    synthesised_notdef: bool,
    hinting: &'a crate::HintingOptions,
    /// Subroutinise the table ([`crate::Options::subroutinize`], resolved).
    subroutinize: bool,
    /// Write a CID-keyed table ([`crate::cid`]).
    cid: Option<&'a crate::cid::CidPlan>,
    /// Coordinates to two decimals and the reference's glyph boxes
    /// ([`crate::makeotf::Finish::two_decimals`]).
    two_decimals: bool,
    /// What a project compile reads for the Top DICT strings.
    project: Option<&'a crate::makeotf::metrics::Source>,
    /// How coordinates are rounded otherwise.
    rounding: cff::Rounding,
    cff: &'a crate::CffOptions,
}

/// Adds the names the feature code's `name` block writes. `allocated` (the IDs and texts the
/// variable compile added) keep their IDs should the code's meet them. Returns the places of the
/// records the code has written.
pub(crate) fn merge_code_names(
    names: &mut Vec<info::NameRecord>,
    code: Option<&[u8]>,
    allocated: &[(u16, String)],
    warnings: &mut Vec<String>,
) -> Vec<NamePlace> {
    let Some(code) = code else { return Vec::new() };
    let protected: Vec<u16> = allocated.iter().map(|(id, _)| *id).filter(|id| *id >= crate::var::names::FIRST_FONT_NAME_ID).collect();
    crate::layout_tables::merge_names(names, code, &protected, warnings)
}

/// Gives the generated records of name `id` the text `text`, unless the code (its records are at `coded`) states the
/// Windows English one itself; a record of the code's keeps its text in any case.
fn set_generated_name(names: &mut [info::NameRecord], id: u16, coded: &[NamePlace], text: &str) {
    if coded.iter().any(|&(platform, _, language, i)| (platform, language, i) == (3, 0x409, id)) {
        return;
    }
    for r in names.iter_mut().filter(|r| r.id == id && !coded.contains(&(r.platform, r.encoding, r.language, r.id))) {
        text.clone_into(&mut r.text);
    }
}

/// The `CPAL` table, its labels given name IDs above every font-specific ID in `names`, to
/// which their records are added.
pub(crate) fn cpal_with_labels(
    pending: &crate::color::PendingCpal,
    names: &mut Vec<info::NameRecord>,
    warnings: &mut Vec<String>,
) -> Result<Vec<u8>, CompileError> {
    let first_font_id = crate::var::names::FIRST_FONT_NAME_ID;
    let first = match names.iter().map(|r| r.id).filter(|id| *id >= first_font_id).max() {
        Some(highest) => highest.saturating_add(1),
        None => first_font_id,
    };
    let built = crate::color::cpal::build(&pending.plan, &pending.added, first, warnings)?;
    if !built.names.is_empty() {
        names.extend(built.names.into_iter().map(|(id, text)| info::NameRecord { platform: 3, encoding: 1, language: 0x409, id, text }));
        names.sort_by_key(|r| (r.platform, r.encoding, r.language, r.id));
    }
    Ok(built.table)
}

/// Builds every table and the font file. `synthesised_notdef`: glyph 0 is the compiler's own
/// `.notdef`.
#[allow(clippy::too_many_arguments)]
pub fn assemble(
    source: Option<&glyphcraft_model::Font>,
    font: &Resolved,
    order: &[ResolvedGlyph],
    outlines: &[Prepared],
    flavour: Flavour,
    synthesised_notdef: bool,
    layout: &crate::layout::LayoutTables,
    kern: Option<&[u8]>,
    color: &[(Tag, Vec<u8>)],
    extra: &crate::Extra,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Result<Vec<u8>, CompileError> {
    let mut info = info::derive(font, &options.style_name, warnings);
    if (info.fixed_pitch || !info.fixed_pitch_stated) && is_monospaced(order, layout.compiled.gdef.as_deref()) {
        info.fixed_pitch = true;
        info.panose.get_or_insert(glyphcraft_spacing::monospace::PANOSE);
    }
    if options.project.as_ref().is_some_and(|p| p.no_windows_style) {
        info.names.retain(|r| (r.platform, r.id) != (3, 17));
    }
    info::add_names(&mut info, &extra.names);
    info::add_localized_names(&mut info, &extra.localized_names);
    let blocks = &layout.compiled;
    let coded = merge_code_names(&mut info.names, blocks.name.as_deref(), &extra.names, warnings);
    // A project compile's version string follows the feature code's FontRevision, unless the
    // code names the version itself.
    if let (true, Some(revision)) = (options.project.is_some(), blocks.head.font_revision) {
        set_generated_name(&mut info.names, 5, &coded, &crate::makeotf::metrics::version_string(revision));
    }
    // A project compile writes the reference's unique identifier, with the vendor id and the
    // licence code, unless the feature code sets one.
    if let Some(project) = options.project.as_ref() {
        let text = match project.metrics.as_ref() {
            Some(source) => {
                let vendor = blocks.os2.vendor_id.unwrap_or_else(|| crate::makeotf::metrics::vendor(source.trademark.as_deref()));
                let postscript_name = info.name(6).unwrap_or_default();
                Some(crate::makeotf::metrics::unique_id(
                    blocks.head.font_revision.unwrap_or(f64::from(font.version_major) + f64::from(font.version_minor) / 1000.0),
                    vendor,
                    &postscript_name,
                    project.licence.as_deref(),
                ))
            }
            None => project.licence.as_deref().and_then(|code| info.name(3).map(|id| format!("{id};{code}"))),
        };
        if let Some(text) = text {
            set_generated_name(&mut info.names, 3, &coded, &text);
        }
    }
    if options.version_stamp {
        info::stamp_version(&mut info, font);
    }
    let cpal = match &extra.cpal {
        Some(pending) => Some(cpal_with_labels(pending, &mut info.names, warnings)?),
        None => None,
    };
    let m = info.metrics;
    let mut builder = FontBuilder::new();
    // Glyph names: in `post` for TrueType, unless there are too many; in the charset for CFF.
    let names = if flavour == Flavour::Cff || order.len() <= MAX_POST_NAMES { crate::names::final_names(font, order, warnings) } else { Vec::new() };
    let tt_hinting = match (flavour, source) {
        (Flavour::TrueType, Some(source)) => crate::tt_hints::tt_hinting(
            source,
            font,
            order,
            outlines,
            options,
            (m.win_ascent, m.win_descent),
            info.fs_type,
            extra.cvar.as_ref(),
            warnings,
        )?,
        _ => None,
    };
    let cvar = match (&tt_hinting, source, &extra.cvar) {
        (Some(h), Some(source), Some(masters)) => {
            crate::var::cvar::font_cvar(source, masters, order, &h.cvt, options, (m.win_ascent, m.win_descent), warnings)
        }
        _ => None,
    };
    if let Some(hinting) = &tt_hinting {
        hinting.add_to_names(&mut info);
    }
    // Glyphs with a program are written from the points their program was compiled against.
    let instructed: Option<Vec<Prepared>> = tt_hinting.as_ref().filter(|h| !h.glyphs.is_empty()).map(|h| {
        let mut all = outlines.to_vec();
        for (gid, glyph) in &h.glyphs {
            if let Some(slot) = all.get_mut(*gid) {
                *slot = Prepared::Points(glyph.clone());
            }
        }
        all
    });
    let outlines = instructed.as_deref().unwrap_or(outlines);
    let (boxes, mut maxp) = match flavour {
        Flavour::TrueType => {
            let mut stated = ufo_flags::collect(source, &font.master, order);
            if extra.overlap_compound {
                for g in order.iter().filter(|g| !g.components.is_empty()) {
                    stated.entry(g.name.clone()).or_default().overlap = true;
                }
            }
            let programs = tt_hinting.as_ref().map_or(&[][..], |h| h.composites.as_slice());
            truetype(order, outlines, programs, options.use_my_metrics, &stated, &mut builder, warnings)?
        }
        Flavour::Cff => match &extra.cff2 {
            Some(built) => {
                let subroutinize = options.subroutinize.unwrap_or_else(|| !subroutines_disabled(font));
                cff2_table(built, order.len(), subroutinize, &mut builder, warnings)?
            }
            None => {
                let subroutinize = options.subroutinize.unwrap_or_else(|| !subroutines_disabled(font));
                let input = CffInput {
                    source,
                    font,
                    info: &info,
                    order,
                    outlines,
                    names: &names,
                    synthesised_notdef,
                    hinting: &options.hinting,
                    subroutinize,
                    cid: extra.cid.as_ref(),
                    two_decimals: options.project.as_ref().is_some_and(|p| p.two_decimals),
                    project: options.project.as_ref().and_then(|p| p.metrics.as_ref()),
                    rounding: cff::Rounding::new(options.cff.round_tolerance, source, font),
                    cff: &options.cff,
                };
                postscript(&input, &mut builder, warnings)?
            }
        },
    };

    // The reference makes a name-keyed font CID-keyed after building it.
    let own_cid = extra.cid.as_ref().is_some_and(|plan| !plan.converted());
    if let Some(source) = options.project.as_ref().and_then(|p| p.metrics.as_ref()) {
        crate::makeotf::metrics::apply(&mut info, source, order, &boxes.glyphs, boxes.font, font.units_per_em, own_cid);
        if own_cid || !blocks.vmtx.is_empty() {
            crate::makeotf::metrics::vertical(&mut info, font.units_per_em);
        }
    }
    let m = info.metrics;

    // Horizontal metrics, from the glyphs as written.
    let mut horizontal = MetricsBuilder::default();
    for (i, g) in order.iter().enumerate() {
        let advance = u16_of(g.width);
        if ot_round(g.width) != f64::from(advance) {
            warnings.push(format!("glyph `{}`: the advance width {} does not fit the font and was written as {advance}", g.name, g.width));
        }
        let bbox = boxes.glyphs.get(i).copied().flatten();
        let extent = boxes.extents.get(i).copied().flatten();
        horizontal.update(advance, bbox.map_or(0, |b| b.x_min), extent.map(|e| e.0));
    }
    let bounds = boxes.font;

    // cmap: every code point to its glyph id (conflicts were refused in preflight).
    let mut mappings: Vec<(char, GlyphId)> = Vec::new();
    let mut code_points: BTreeSet<u32> = BTreeSet::new();
    for (gid, g) in order.iter().enumerate() {
        for &cp in &g.unicodes {
            let Some(ch) = char::from_u32(cp) else { continue };
            if code_points.insert(cp) {
                mappings.push((ch, GlyphId::new(u32::try_from(gid).unwrap_or(0))));
            }
        }
    }
    let cmap = crate::cmap::table(mappings, warnings)?;
    if options.project.as_ref().is_some_and(|p| p.metrics.is_some()) {
        // The reference reads no range bits from the source; the feature code's still win below.
        info.unicode_ranges = Some(crate::makeotf::coverage::unicode_ranges(&code_points));
        let planned = extra.cid.as_ref().and_then(crate::cid::CidPlan::mac_script);
        let mac_script = planned.or_else(|| options.project.as_ref().and_then(|p| p.mac_script));
        info.code_pages = Some(crate::makeotf::coverage::code_pages(&code_points, mac_script));
    }

    let mut mac_style = MacStyle::empty();
    if info.selection.contains(SelectionFlags::BOLD) {
        mac_style |= MacStyle::BOLD;
    }
    if info.selection.contains(SelectionFlags::ITALIC) {
        mac_style |= MacStyle::ITALIC;
    }
    let modified = options.timestamp;
    let created = info.created.unwrap_or(modified);
    let date = |t: i64| LongDateTime::new(t.saturating_add(HEAD_EPOCH_OFFSET));
    // The revision is the major version, a point and the minor version written with at least
    // three digits, read as a number (minor 7 is .007, minor 7000 is .7).
    let revision = format!("{}.{:03}", info.version_major, info.version_minor).parse::<f64>().unwrap_or(0.0);
    let mut head = Head {
        font_revision: Fixed::from_f64(revision),
        // Left side bearings are always the glyphs' xMin here, so bit 1 is always true.
        // A hinted font's programs depend on the size in whole pixels (guess on
        // `hinting.tt.export.generatedPrograms`).
        flags: info.head_flags
            | Flags::LSB_AT_X_0
            | if tt_hinting.is_some() { Flags::INSTRUCTIONS_MAY_DEPEND_ON_POINT_SIZE | Flags::FORCE_INTEGER_PPEM } else { Flags::empty() },
        units_per_em: info::declared_units_per_em(font, warnings),
        created: date(created),
        modified: date(modified),
        x_min: bounds.x_min,
        y_min: bounds.y_min,
        x_max: bounds.x_max,
        y_max: bounds.y_max,
        mac_style,
        lowest_rec_ppem: info.lowest_rec_ppem,
        index_to_loc_format: boxes.loc_format,
        ..Default::default()
    };
    crate::layout_tables::apply_head(&blocks.head, &mut head, warnings);
    // The reference truncates the feature code's FontRevision to 16.16 bits; the ordinary
    // compile rounds it. The feature compiler hands over the rounded value, so the decimal the
    // code wrote is taken back from it to four places (a 16.16 step is 0.000015) first.
    if let (true, Some(revision)) = (options.project.is_some(), blocks.head.font_revision)
        && revision.is_finite()
    {
        let written = (revision * 10_000.0).round() / 10_000.0;
        #[allow(clippy::cast_possible_truncation)]
        let bits = (written * 65536.0).trunc().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
        head.font_revision = Fixed::from_bits(bits);
    }
    let (h_metrics, h_side_bearings) = horizontal.split();
    let mut hhea = Hhea {
        ascender: FWord::new(i16_of(m.hhea_ascender)),
        descender: FWord::new(i16_of(m.hhea_descender)),
        line_gap: FWord::new(i16_of(m.hhea_line_gap)),
        advance_width_max: UfWord::new(horizontal.advance_max),
        min_left_side_bearing: FWord::new(horizontal.min_first.unwrap_or(0)),
        min_right_side_bearing: FWord::new(horizontal.min_second.unwrap_or(0)),
        x_max_extent: FWord::new(horizontal.max_extent.unwrap_or(0)),
        caret_slope_rise: i16_of(m.caret_slope_rise),
        caret_slope_run: i16_of(m.caret_slope_run),
        caret_offset: i16_of(m.caret_offset),
        number_of_h_metrics: u16::try_from(h_metrics.len()).unwrap_or(u16::MAX),
    };
    crate::layout_tables::apply_hhea(&blocks.hhea, &mut hhea);
    let max_context = crate::layout_tables::os2_max_context(blocks)?;
    let mut os2 = os2(&info, &horizontal.metrics, &code_points, max_context);
    crate::layout_tables::apply_os2(&blocks.os2, &mut os2);
    let web = Web::read(&font.params, options.web_container, warnings);
    if let Some(fs_type) = web.fs_type() {
        os2.fs_type = fs_type;
    }
    if let Some(source) = options.project.as_ref().and_then(|p| p.metrics.as_ref()) {
        crate::makeotf::metrics::after_overrides(&mut os2, &mut hhea, source, &blocks.os2, &blocks.hhea, font.units_per_em);
        os2.x_avg_char_width = crate::makeotf::metrics::average_width(horizontal.metrics.iter().map(|l| l.advance));
        if blocks.os2.panose.is_none() {
            os2.panose_10 = crate::makeotf::metrics::panose(os2.us_weight_class, os2.us_width_class, info.fixed_pitch);
        }
        let height = u32::from(os2.us_win_ascent) + u32::from(os2.us_win_descent);
        if height < u32::from(font.units_per_em) {
            warnings.push(format!(
                "negative internal leading: the Windows ascent and descent add up to {height}, less than the {} units of the em",
                font.units_per_em
            ));
        }
    }

    // Glyph names (`compile.postVersion`): in `post` 2.0 for TrueType when there are few enough;
    // CFF keeps them in its charset and has `post` 3.0. A CFF2 table stores no names, so a CFF2
    // font keeps them in `post` 2.0 as fontmake does. Post Table Type chooses otherwise.
    let stated_post = crate::export_params::post_type(&font.params, warnings);
    let post_format = match flavour {
        _ if web.no_post_names => 3,
        // A release project compile drops the glyph names.
        Flavour::TrueType => options.post_format.or(stated_post).unwrap_or(if options.project.as_ref().is_some_and(|p| p.release) { 3 } else { 2 }),
        Flavour::Cff => stated_post.unwrap_or(if extra.cff2.is_some() { 2 } else { 3 }),
    };
    let mut post = if post_format == 3 {
        Post { version: Version16Dot16::VERSION_3_0, ..Default::default() }
    } else if order.len() > MAX_POST_NAMES {
        warnings.push(format!("the font has more than {MAX_POST_NAMES} glyphs, so glyph names were left out of it"));
        Post { version: Version16Dot16::VERSION_3_0, ..Default::default() }
    } else {
        Post::new_v2(names.iter().map(String::as_str))
    };
    post.italic_angle = Fixed::from_f64(extra.post_italic_angle.unwrap_or(info.italic_angle));
    post.underline_position = FWord::new(i16_of(m.underline_position));
    post.underline_thickness = FWord::new(i16_of(m.underline_thickness));
    post.is_fixed_pitch = u32::from(info.fixed_pitch);

    let name = Name::new(
        info.names
            .iter()
            .filter(|r| web.keeps_name(r.id))
            .map(|r| NameRecord::new(r.platform, r.encoding, r.language, NameId::new(r.id), r.text.clone().into()))
            .collect(),
    );

    if let Some(h) = &tt_hinting {
        set_program_limits(&mut maxp, h, outlines);
        if !h.cvt.is_empty() {
            builder.add_raw(Tag::new(b"cvt "), h.cvt.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>());
            if let Some(cvar) = &cvar {
                builder.add_raw(Tag::new(b"cvar"), cvar.as_slice());
            }
        }
        if !h.fpgm.is_empty() {
            builder.add_raw(Tag::new(b"fpgm"), h.fpgm.clone());
        }
        if !h.prep.is_empty() {
            builder.add_raw(Tag::new(b"prep"), h.prep.clone());
        }
    }
    if boxes.cubic {
        // `write-fonts` always writes 0 for the table's last field, `glyphDataFormat`.
        let mut bytes = write_fonts::dump_table(&head).map_err(table("head"))?;
        if let Some(format) = bytes.get_mut(52..54) {
            format.copy_from_slice(&1u16.to_be_bytes());
        }
        builder.add_raw(Tag::new(b"head"), bytes);
    } else {
        builder.add_table(&head).map_err(table("head"))?;
    }
    builder.add_table(&hhea).map_err(table("hhea"))?;
    builder.add_table(&maxp).map_err(table("maxp"))?;
    builder.add_table(&os2).map_err(table("OS/2"))?;
    builder.add_table(&Hmtx::new(h_metrics, h_side_bearings)).map_err(table("hmtx"))?;
    builder.add_table(&cmap).map_err(table("cmap"))?;
    builder.add_table(&name).map_err(table("name"))?;
    builder.add_table(&post).map_err(table("post"))?;
    // A project compile's glyph classes are the reference's, unless the code gives them.
    let project_gdef = if options.project.as_ref().is_some_and(|p| p.metrics.is_some())
        && !blocks.gdef_from_code
        && !crate::export_params::without_opentype(&font.params)
    {
        match crate::makeotf::gdef::replace(blocks.gdef.as_deref(), blocks.gsub.as_deref(), blocks.gpos.as_deref()) {
            Ok(bytes) => bytes,
            Err(message) => {
                warnings.push(format!("the glyph classes of the project compile were not made: {message}"));
                None
            }
        }
    } else {
        None
    };
    for (tag, bytes) in layout.tables() {
        if project_gdef.is_some() && tag.to_be_bytes() == *b"GDEF" {
            continue;
        }
        builder.add_raw(tag, bytes);
    }
    if let Some(bytes) = project_gdef {
        builder.add_raw(Tag::new(b"GDEF"), bytes);
    }
    if let Some(kern) = kern {
        builder.add_raw(Tag::new(b"kern"), kern);
    }
    let hinted = tt_hinting.is_some();
    if let Some(gasp) = crate::gasp::gasp_table(font, flavour, hinted, warnings)? {
        builder.add_table(&gasp).map_err(table("gasp"))?;
    }
    if info.vertical {
        // In a font made here a form for columns is as high as the editor shows it, not as wide as the letter it replaces.
        let vrt2 = match font.format {
            SourceFormat::Native => BTreeMap::new(),
            _ => crate::layout_tables::vrt2_sources(blocks.gsub.as_deref()),
        };
        let (mut vhea, vmtx) = vertical(order, &boxes, &info, &blocks.vmtx, &vrt2);
        crate::layout_tables::apply_vhea(&blocks.vhea, &mut vhea);
        builder.add_table(&vhea).map_err(table("vhea"))?;
        builder.add_table(&vmtx).map_err(table("vmtx"))?;
        if flavour == Flavour::Cff {
            let origins: Vec<i16> = order
                .iter()
                .enumerate()
                .map(|(i, g)| code_vmtx(&blocks.vmtx.origins, i).unwrap_or_else(|| info.metrics.vertical_origin(g.vert_origin)))
                .collect();
            if let Some(vorg) = crate::extras::vorg_table(&origins) {
                builder.add_raw(Tag::new(b"VORG"), vorg);
            }
        }
    } else {
        if crate::layout_tables::sets_vhea(&blocks.vhea) {
            warnings.push("feature code: the vhea table block was left out: the font has no vertical metrics".into());
        }
        if !blocks.vmtx.is_empty() {
            warnings.push("feature code: the vmtx table block was left out: the font has no vertical metrics".into());
        }
    }
    if let Some(meta) = crate::extras::meta_table(&font.params, warnings)? {
        builder.add_raw(Tag::new(b"meta"), meta);
    }
    if let Some(plan) = &extra.math {
        builder.add_raw(Tag::new(b"MATH"), crate::math::build(plan, order, &boxes.glyphs, warnings)?);
    }
    for (tag, bytes) in color.iter().chain(&extra.tables) {
        // The code's `STAT` replaces a variable font's own.
        if blocks.stat.is_some() && *tag == Tag::new(b"STAT") {
            continue;
        }
        builder.add_raw(*tag, bytes.as_slice());
    }
    if let Some(cpal) = &cpal {
        builder.add_raw(Tag::new(b"CPAL"), cpal.as_slice());
    }
    if let Some(ttfa) = tt_hinting.as_ref().and_then(|h| h.ttfa.as_ref()) {
        builder.add_raw(Tag::new(b"TTFA"), ttfa.as_slice());
    }
    Ok(builder.build())
}

/// `maxp`'s program values: the merged needs of the TrueType programs, and the longest glyph
/// program.
fn set_program_limits(maxp: &mut Maxp, h: &crate::tt_hints::TtHinting, outlines: &[Prepared]) {
    let l = &h.limits;
    let longest = outlines
        .iter()
        .filter_map(|o| match o {
            Prepared::Points(g) => u16::try_from(g.instructions.len()).ok(),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    maxp.max_zones = Some(l.max_zones.max(1));
    maxp.max_twilight_points = Some(l.max_twilight_points);
    maxp.max_storage = Some(l.max_storage);
    maxp.max_function_defs = Some(l.max_function_defs);
    maxp.max_instruction_defs = Some(l.max_instruction_defs);
    maxp.max_stack_elements = Some(l.max_stack_elements);
    maxp.max_size_of_instructions = Some(longest.max(l.max_size_of_instructions));
}

/// `OS/2` version 4 (`compile.os2*`); version 5 when the feature code sets an optical size.
fn os2(info: &Info, metrics: &[LongMetric], code_points: &BTreeSet<u32>, max_context: u16) -> Os2 {
    let m = &info.metrics;
    // The mean of the advances that are not zero, in single precision as fontc computes it.
    let (count, total) = metrics.iter().filter(|l| l.advance > 0).fold((0u64, 0u64), |(c, t), l| (c + 1, t + u64::from(l.advance)));
    #[allow(clippy::cast_precision_loss)]
    let average = if count == 0 { 0.0 } else { (total as f32 / count as f32 + 0.5).floor() };
    let unicode = info.unicode_ranges.clone().unwrap_or_else(|| ranges::unicode_range_bits(code_points));
    let pages = info.code_pages.clone().unwrap_or_else(|| ranges::code_page_bits(code_points));
    let [u1, u2, u3, u4] = ranges::words::<4>(&unicode);
    let [c1, c2] = ranges::words::<2>(&pages);
    let first = code_points.first().copied().unwrap_or(0xFFFF).min(0xFFFF);
    let last = code_points.last().copied().unwrap_or(0).min(0xFFFF);
    Os2 {
        x_avg_char_width: f64::from(average).clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16,
        us_weight_class: info.weight_class,
        us_width_class: info.width_class,
        fs_type: info.fs_type,
        y_subscript_x_size: i16_of(m.subscript_x_size),
        y_subscript_y_size: i16_of(m.subscript_y_size),
        y_subscript_x_offset: i16_of(m.subscript_x_offset),
        y_subscript_y_offset: i16_of(m.subscript_y_offset),
        y_superscript_x_size: i16_of(m.superscript_x_size),
        y_superscript_y_size: i16_of(m.superscript_y_size),
        y_superscript_x_offset: i16_of(m.superscript_x_offset),
        y_superscript_y_offset: i16_of(m.superscript_y_offset),
        y_strikeout_size: i16_of(m.strikeout_size),
        y_strikeout_position: i16_of(m.strikeout_position),
        s_family_class: info.family_class,
        panose_10: info.panose.unwrap_or_default(),
        ul_unicode_range_1: u1,
        ul_unicode_range_2: u2,
        ul_unicode_range_3: u3,
        ul_unicode_range_4: u4,
        ach_vend_id: info.vendor,
        fs_selection: info.selection,
        us_first_char_index: u16::try_from(first).unwrap_or(u16::MAX),
        us_last_char_index: u16::try_from(last).unwrap_or(u16::MAX),
        s_typo_ascender: i16_of(m.typo_ascender),
        s_typo_descender: i16_of(m.typo_descender),
        s_typo_line_gap: i16_of(m.typo_line_gap),
        us_win_ascent: u16_of(m.win_ascent),
        us_win_descent: u16_of(m.win_descent),
        ul_code_page_range_1: Some(c1),
        ul_code_page_range_2: Some(c2),
        sx_height: Some(i16_of(m.x_height)),
        s_cap_height: Some(i16_of(m.cap_height)),
        us_default_char: Some(0),
        // The space, whether the font has one or not, as ufo2ft and fontc write it.
        us_break_char: Some(32),
        // The longest context of the compiled lookups (`compile.os2MaxContext`).
        us_max_context: Some(max_context),
        ..Default::default()
    }
}

/// `vhea` and `vmtx` (`compile.verticalMetrics`): each glyph's vertical advance, its own or the
/// typographic ascender to descender, and its top side bearing from its vertical origin, its
/// own or the typographic ascender. The model measures a vertical origin down from the
/// typographic ascender, for every source format (glyphsLib's rule, which the UFO reader
/// follows). The feature code's `table vmtx` block (`fea.table.vmtx`) overrides both, by glyph.
/// A glyph a `vrt2` substitution gives (`vrt2`: its target glyph and the glyph it replaces, by
/// glyph id) with no vertical advance of its own and none in the block takes the horizontal
/// advance of the glyph it replaces.
fn vertical(order: &[ResolvedGlyph], boxes: &Boxes, info: &Info, code: &glyphcraft_fea::VmtxValues, vrt2: &BTreeMap<u16, u16>) -> (Vhea, Vmtx) {
    let m = &info.metrics;
    let mut v = MetricsBuilder::default();
    for (i, g) in order.iter().enumerate() {
        let upright = u16::try_from(i).ok().and_then(|id| vrt2.get(&id)).and_then(|source| order.get(usize::from(*source)));
        let advance = match (code_vmtx(&code.advances, i), g.vert_width, upright) {
            (Some(a), _, _) => u16::try_from(a).unwrap_or(0),
            (None, Some(own), _) => u16_of(own),
            (None, None, Some(upright)) => u16_of(upright.width),
            (None, None, None) => u16_of(m.typo_ascender - m.typo_descender),
        };
        let origin = code_vmtx(&code.origins, i).unwrap_or_else(|| m.vertical_origin(g.vert_origin));
        let bbox = boxes.glyphs.get(i).copied().flatten();
        let top = clamp16(i32::from(origin) - i32::from(bbox.map_or(0, |b| b.y_max)));
        v.update(advance, top, boxes.extents.get(i).copied().flatten().map(|e| e.1));
    }
    let (long, short) = v.split();
    let vhea = Vhea {
        version: Version16Dot16::VERSION_1_1,
        ascender: FWord::new(i16_of(m.vhea_ascender)),
        descender: FWord::new(i16_of(m.vhea_descender)),
        line_gap: FWord::new(i16_of(m.vhea_line_gap)),
        advance_height_max: UfWord::new(v.advance_max),
        min_top_side_bearing: FWord::new(v.min_first.unwrap_or(0)),
        min_bottom_side_bearing: FWord::new(v.min_second.unwrap_or(0)),
        y_max_extent: FWord::new(v.max_extent.unwrap_or(0)),
        caret_slope_rise: i16_of(m.vhea_caret_slope_rise),
        caret_slope_run: i16_of(m.vhea_caret_slope_run),
        caret_offset: i16_of(m.vhea_caret_offset),
        number_of_long_ver_metrics: u16::try_from(long.len()).unwrap_or(u16::MAX),
    };
    (vhea, Vmtx::new(long, short))
}

/// The value the feature code's `table vmtx` block gives glyph `i` at the default location.
fn code_vmtx(values: &BTreeMap<GlyphId16, glyphcraft_fea::Metric>, i: usize) -> Option<i16> {
    let id = u16::try_from(i).ok()?;
    values.get(&GlyphId16::new(id)).map(|m| m.default)
}

fn clamp16(v: i32) -> i16 {
    i16::try_from(v.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or(0)
}
