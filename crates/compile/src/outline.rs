//! Outline preparation (`docs/spec/40-compile.md` § 1.3), in the reference compilers' filter
//! order (`compile.filterOrder`): decompose, remove overlaps, convert curves, fix the direction.
//! Invisible open corners are erased before all of these ([`erase_open_corners`],
//! `compile.glyphsOutlinePreSteps`), so a component draws its base without them.
//!
//! 1. **Decompose** (`compile.mixedGlyphsBecomeSimple`,
//!    `compile.overflowingComponentTransformDecompose`, `compile.otfDecomposesAllComponents`): a
//!    glyph becomes contours when it has both contours and components (unless
//!    [`crate::components_opt::ComponentOptions::split_mixed`] split it before), when a component's 2×2
//!    transform has a value outside −2 to 2 (the F2Dot14 range of `glyf`), or, for CFF, whenever
//!    it has components. Every other composite stays a composite. A decomposed glyph keeps its own
//!    contours first, then the components' contours in breadth-first order, each transformed and,
//!    when the transform mirrors it, reversed; glyphs that are decomposed themselves are
//!    decomposed before the glyphs that use them. This is fontc's `convert_components_to_contours`
//!    and `resolve_inconsistencies` (`fontir/src/glyph.rs`, Apache-2.0).
//! 2. **Overlaps** (`compile.removeOverlapsStatic`, `export.removeOverlapOption`), unless the
//!    options keep them: every glyph that has contours after step 1 becomes the nonzero union of
//!    its closed contours, as Path › Remove Overlap makes it ([`glyphcraft_pathops::remove_overlap`];
//!    result points stay unrounded until the glyph is written, as in fontmake). Open paths take
//!    no part and are left out, with a warning. A composite whose components overlap each other
//!    becomes the union of them, or keeps them and is marked ([`crate::overlapping`]); every other
//!    composite keeps its components. Each glyph runs on a worker thread under
//!    [`Settings::overlap_time_limit`] (docs/plans/M3.md › M3.6, rule 8): a glyph that runs out
//!    of time or fails keeps its overlaps, with a warning naming it. In the browser the union
//!    runs inline.
//! 3. **Curves** (TrueType only, `compile.cu2quTolerance`, `compile.ttfCurveModes`): in the
//!    default mode ([`CurveMode::Cu2Qu`]) every cubic segment becomes a quadratic spline within
//!    the tolerance, by kurbo's port of fontTools' cu2qu (`cubics_to_quadratic_splines`), as fontc
//!    converts them. A segment it cannot convert within 100 pieces (not seen in practice) is
//!    approximated by kurbo's subdivision instead. [`CurveMode::KeepQuad`] converts nothing: the
//!    source's curves must already be quadratic, and a glyph with a cubic segment stops the
//!    compile, as fontmake's `keep-quad` mode refuses it. [`CurveMode::Mixed`] converts a cubic
//!    segment only where one quadratic curve is within the tolerance, and
//!    [`CurveMode::KeepCubic`] converts none; the cubic curves left are written into `glyf`
//!    as cubic ([`crate::cubic`]).
//! 4. **Direction** (TrueType only, `compile.reverseContourDirection`): contours are reversed,
//!    from the PostScript convention sources use to the TrueType one, unless the options keep
//!    the direction. Composites are not touched.
//! 5. **Implied on-curve points** (TrueType only, `compile.dropImpliedOnCurves`): an on-curve
//!    point exactly halfway between two off-curve points is left out by default, as fontc writes
//!    glyphs. With [`Settings::drop_implied`] off, only the points that the conversion or a
//!    quadratic spline of the source implies are left out, and every on-curve point the outline
//!    has as a node is written, as fontmake writes glyphs by default.
//!
//! The `sortContours` and `reverseContourDirection` filters of the source that ask to run last
//! ([`crate::source_filters`]) run between steps 2 and 3, on the curves as drawn, so that both
//! outline formats get the same contour order.
//!
//! Rounding (`compile.rounding`) happens when the glyph is written: `write-fonts` rounds every
//! point half up, and the table builders round component offsets and advances the same way
//! ([`crate::ot_round`]).

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::Duration;

use glyphcraft_geom::{Affine, BezPath, CubicBez, PathEl, Point, cubics_to_quadratic_splines};
use glyphcraft_model::{MAX_COMPONENT_DEPTH, MAX_COORDINATE, MAX_OUTLINE_ELEMENTS, ModelError, ResolvedComponent, ResolvedGlyph};
use glyphcraft_pathops::{OpenPaths, OverlapOptions, PathOpError, contours_from_bez, remove_overlap, run_with_time_limit};

use crate::overlapping::{self, OverlappingComponents, Settled};
use crate::source_filters::OutlineFilters;
use crate::{CompileError, Expansion, MAX_COMPONENTS, MAX_EXPANDED_ELEMENTS, MAX_TT_COORDINATE, MAX_TT_POINTS, preflight::transformed};

/// The outline format of the font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavour {
    /// Quadratic outlines in `glyf`, with composites.
    TrueType,
    /// Cubic outlines in `CFF `, no composites (M2.3).
    Cff,
}

/// How the curves of a TrueType outline are made (`compile.ttfCurveModes`; the reference
/// compiler's `--ttf-curves`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CurveMode {
    /// Every cubic segment becomes a quadratic spline (`cu2qu`).
    #[default]
    Cu2Qu,
    /// A cubic segment that one quadratic curve replaces within the tolerance becomes that curve;
    /// the others stay cubic (`mixed`).
    Mixed,
    /// No conversion: the outlines must be quadratic already (`keep-quad`).
    KeepQuad,
    /// No conversion: cubic segments stay cubic (`keep-cubic`).
    KeepCubic,
}

impl CurveMode {
    /// Every mode.
    pub const ALL: [CurveMode; 4] = [CurveMode::Cu2Qu, CurveMode::Mixed, CurveMode::KeepQuad, CurveMode::KeepCubic];

    /// The mode's name as the reference compiler spells it.
    pub fn name(self) -> &'static str {
        match self {
            CurveMode::Cu2Qu => "cu2qu",
            CurveMode::Mixed => "mixed",
            CurveMode::KeepQuad => "keep-quad",
            CurveMode::KeepCubic => "keep-cubic",
        }
    }

    /// The mode called `name`; `None` for a name that is not one of [`Self::name`]'s.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// How outlines are prepared.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub flavour: Flavour,
    /// The most a quadratic curve may be from the cubic it replaces, in font units.
    pub tolerance: f64,
    pub keep_direction: bool,
    /// How TrueType curves are made.
    pub curves: CurveMode,
    /// Leave out every on-curve point that two off-curve points imply, not only those the
    /// conversion and the source's quadratic splines imply.
    pub drop_implied: bool,
    /// Most path elements decomposition may create over all glyphs
    /// ([`crate::MAX_EXPANDED_ELEMENTS`] in a compile).
    pub max_expanded: usize,
    pub remove_overlap: bool,
    /// What becomes of composites whose components overlap.
    pub overlapping: OverlappingComponents,
    /// How long one glyph's overlap removal may run.
    pub overlap_time_limit: Duration,
    /// Components are drawn in with single-precision arithmetic, as the reference's UFO reader
    /// places them (a project compile writing CFF, [`decomposed_single`]).
    pub single_precision: bool,
}

/// One glyph ready for its table.
#[derive(Clone, Debug, PartialEq)]
pub enum Prepared {
    /// No outline.
    Empty,
    /// Contours: quadratic and in TrueType direction for TrueType, as drawn for CFF. Coordinates
    /// are not rounded yet.
    Simple(BezPath),
    /// Components, by glyph name, each with its transform. `overlaps`: the glyph is written with
    /// the mark of overlapping components, `OVERLAP_COMPOUND`.
    Composite { components: Vec<ResolvedComponent>, overlaps: bool },
    /// Rounded quadratic points made with the other sources of a variable font, so every source
    /// keeps the same points; written as they are (TrueType only).
    Points(write_fonts::tables::glyf::SimpleGlyph),
    /// Rounded points with at least one cubic curve among them (TrueType only, the curve modes
    /// that keep cubic curves).
    Cubic(crate::cubic::CubicGlyph),
}

/// Erases the invisible open corners ([`glyphcraft_pathops::erase_invisible_corners`]) of the
/// contours of the glyphs `erased` names.
/// With `loops`, loops of any size go ([`glyphcraft_pathops::erase_unfilled_loops_within`]).
pub(crate) fn erase_open_corners(glyphs: &mut [ResolvedGlyph], loops: bool, erased: impl Fn(&str) -> bool) -> Result<(), crate::CompileError> {
    let erase = if loops { glyphcraft_pathops::erase_unfilled_loops_within } else { glyphcraft_pathops::erase_invisible_corners_within };
    for g in glyphs {
        if g.contours.is_empty() || !erased(&g.name) {
            continue;
        }
        crate::check_stop()?;
        let mut work = glyphcraft_pathops::MAX_CORNER_WORK;
        for contour in &mut g.contours {
            if let Some(closed) = erase(contour, &mut work) {
                *contour = closed;
            }
        }
    }
    Ok(())
}

/// Is a component one that `glyf` cannot store: reversed, or with a value in its 2×2 transform that
/// is out of range?
pub(crate) fn unstorable(c: &ResolvedComponent) -> bool {
    c.reversed || c.transform.as_coeffs().iter().take(4).any(|v| !(-2.0..=2.0).contains(v))
}

/// Should `g` be decomposed for `flavour`?
pub fn must_decompose(g: &ResolvedGlyph, flavour: Flavour) -> bool {
    !g.components.is_empty() && (flavour == Flavour::Cff || !g.contours.is_empty() || g.components.iter().any(unstorable))
}

/// Prepares every glyph of the final order.
pub fn prepare(glyphs: &[ResolvedGlyph], s: &Settings, warnings: &mut Vec<String>) -> Result<Vec<Prepared>, CompileError> {
    prepare_filtered(glyphs, s, &OutlineFilters::default(), &HashSet::new(), warnings)
}

/// [`prepare`] with the source's filters for the final contours. The composites `held` names stay
/// composites when their components overlap ([`overlapping::held`]).
pub(crate) fn prepare_filtered(
    glyphs: &[ResolvedGlyph],
    s: &Settings,
    filters: &OutlineFilters,
    held: &HashSet<String>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Prepared>, CompileError> {
    let index: HashMap<&str, usize> = glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
    let decompose: Vec<bool> = glyphs.iter().map(|g| must_decompose(g, s.flavour)).collect();
    let mut memo: HashMap<usize, Vec<BezPath>> = HashMap::new();
    let mut expansion = Expansion::new(s.max_expanded);
    let mut parts = overlapping::Components::new(glyphs, &index, &decompose, MAX_EXPANDED_ELEMENTS);
    let mut untested: Vec<&str> = Vec::new();
    // Decomposition shares one budget over the glyphs, so it runs first, in glyph order, up to the
    // first glyph it refuses; a glyph before that one may still fail below, and is then the first.
    let mut drawn = Vec::with_capacity(glyphs.len());
    let mut refused = None;
    for (i, g) in glyphs.iter().enumerate() {
        crate::check_stop()?;
        let mut draw = || -> Result<Drawn, CompileError> {
            Ok(if decompose.get(i) == Some(&true) && s.single_precision {
                let mut out = Vec::new();
                let mut budget = MAX_OUTLINE_ELEMENTS;
                decomposed_single(
                    glyphs,
                    &index,
                    i,
                    None,
                    false,
                    0,
                    &mut Walk { out: &mut out, budget: &mut budget, expansion: &mut expansion, name: &g.name },
                )?;
                Drawn::Contours(out)
            } else if decompose.get(i) == Some(&true) {
                Drawn::Contours(decomposed(glyphs, &index, &decompose, i, 0, &mut memo, &mut expansion)?)
            } else if !g.components.is_empty() {
                let done = composite(g)?;
                if s.overlapping == OverlappingComponents::Leave {
                    Drawn::Done(done)
                } else {
                    match parts.meet(g) {
                        Some(false) => Drawn::Done(done),
                        Some(true) => Drawn::Meeting(done),
                        None => {
                            if !held.contains(&g.name) {
                                untested.push(&g.name);
                            }
                            Drawn::Done(overlapping::marked(&done))
                        }
                    }
                }
            } else {
                Drawn::Contours(g.contours.clone())
            })
        };
        match draw() {
            Ok(d) => drawn.push((g, d)),
            Err(e) => {
                refused = Some(e);
                break;
            }
        }
    }
    let done = crate::parallel::per_glyph(
        &drawn,
        |(g, _)| g.name.as_str(),
        || (),
        |(), (g, drawn), warnings| match drawn {
            Drawn::Done(done) => Ok((done.clone(), Note::Nothing)),
            Drawn::Meeting(done) => {
                let join = s.overlapping == OverlappingComponents::Join && !held.contains(&g.name);
                Ok(settled(g, done, parts.drawn(g), join, s, filters, warnings))
            }
            Drawn::Contours(contours) => {
                let contours = contours.clone();
                let mut contours = if s.remove_overlap { without_overlaps(g, contours, s.overlap_time_limit, warnings) } else { contours };
                filters.run(&g.name, std::slice::from_mut(&mut contours));
                Ok((simple(g, contours, s, warnings)?, Note::Nothing))
            }
        },
        warnings,
    )?;
    if let Some(e) = refused {
        return Err(e);
    }
    if s.overlapping == OverlappingComponents::Join && !untested.is_empty() {
        warnings.push(format!(
            "the components of {} were not tested for overlaps, since their outlines are too large together; they stay components, marked as overlapping",
            crate::tt_hints::names(&untested)
        ));
    }
    let (mut out, notes): (Vec<Prepared>, Vec<Note>) = done.into_iter().unzip();
    let mut open: Vec<&str> = Vec::new();
    let mut kept: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (g, note) in glyphs.iter().zip(notes) {
        match note {
            Note::Nothing => {}
            Note::OpenPaths => open.push(&g.name),
            Note::Kept(why) => kept.entry(why).or_default().push(&g.name),
        }
    }
    if !open.is_empty() {
        warnings.push(format!(
            "open paths were left out where the overlapping components of these glyphs were joined, since overlap removal takes closed paths only: {}",
            crate::tt_hints::names(&open)
        ));
    }
    for (why, glyphs) in kept {
        warnings
            .push(format!("overlapping components were not joined but kept, marked as overlapping, in {}: {why}", crate::tt_hints::names(&glyphs)));
    }
    overlapping::mark_users(glyphs, &index, &mut out);
    Ok(out)
}

/// A glyph after decomposition.
enum Drawn {
    Done(Prepared),
    /// A composite two of whose components may overlap.
    Meeting(Prepared),
    /// Contours still to have their overlaps removed and their curves converted.
    Contours(Vec<BezPath>),
}

/// What the build is to say about a composite that was tested for overlaps, for all such glyphs
/// together.
enum Note {
    Nothing,
    /// It was joined without its open paths.
    OpenPaths,
    /// It was to be joined and keeps its components, for this reason.
    Kept(String),
}

/// The composite `done` of glyph `g` after the test for overlaps between `parts`, the contours of
/// its components: joined into one outline when they overlap and `join` asks for it, else marked.
/// A glyph that cannot be tested or joined, or whose joined outline `glyf` cannot store, keeps its
/// components, so that no font fails for it.
fn settled(
    g: &ResolvedGlyph,
    done: &Prepared,
    parts: Vec<Vec<BezPath>>,
    join: bool,
    s: &Settings,
    filters: &OutlineFilters,
    warnings: &mut Vec<String>,
) -> (Prepared, Note) {
    let failed = match overlapping::settle(parts, s.overlap_time_limit, join, s.remove_overlap) {
        Ok(Settled::Apart) => return (done.clone(), Note::Nothing),
        Ok(Settled::Overlapping) => return (overlapping::marked(done), Note::Nothing),
        Ok(Settled::Joined { mut contours, open }) => {
            filters.run(&g.name, std::slice::from_mut(&mut contours));
            let mut notes = Vec::new();
            match simple(g, contours, s, &mut notes) {
                Ok(outline) if point_limit_kept(&outline) => {
                    warnings.append(&mut notes);
                    return (outline, if open > 0 { Note::OpenPaths } else { Note::Nothing });
                }
                Ok(_) => format!("their joined outline has more points than the {MAX_TT_POINTS} a TrueType glyph holds"),
                Err(CompileError::Glyph { message, .. }) => message,
                Err(e) => e.to_string(),
            }
        }
        Err(why) => why,
    };
    (overlapping::marked(done), if join { Note::Kept(failed) } else { Note::Nothing })
}

/// Does `outline` have at most the points a TrueType glyph holds? A path is counted by its
/// elements, each of which has two points at most.
fn point_limit_kept(outline: &Prepared) -> bool {
    match outline {
        Prepared::Simple(path) => path.elements().len().saturating_mul(2) <= MAX_TT_POINTS,
        Prepared::Points(g) | Prepared::Cubic(crate::cubic::CubicGlyph { glyph: g, .. }) => {
            g.contours.iter().map(|c| c.len()).sum::<usize>() <= MAX_TT_POINTS
        }
        Prepared::Empty | Prepared::Composite { .. } => true,
    }
}

/// A composite as it is written, after the checks `glyf` needs.
pub(crate) fn composite(g: &ResolvedGlyph) -> Result<Prepared, CompileError> {
    let bad = |message: String| CompileError::Glyph { glyph: g.name.clone(), message };
    if g.components.len() > MAX_COMPONENTS {
        return Err(bad(format!("{} components; a glyph holds at most {MAX_COMPONENTS}", g.components.len())));
    }
    for c in &g.components {
        let [.., dx, dy] = c.transform.as_coeffs();
        if !(dx.abs() <= MAX_TT_COORDINATE && dy.abs() <= MAX_TT_COORDINATE) {
            return Err(bad(format!("the component `{}` is placed more than {MAX_TT_COORDINATE} units from the origin", c.base)));
        }
    }
    Ok(Prepared::Composite { components: g.components.clone(), overlaps: false })
}

/// The contours of glyph `i` with all its components drawn in.
pub(crate) fn decomposed(
    glyphs: &[ResolvedGlyph],
    index: &HashMap<&str, usize>,
    decompose: &[bool],
    i: usize,
    depth: usize,
    memo: &mut HashMap<usize, Vec<BezPath>>,
    expansion: &mut Expansion,
) -> Result<Vec<BezPath>, CompileError> {
    if let Some(done) = memo.get(&i) {
        return Ok(done.clone());
    }
    let Some(g) = glyphs.get(i) else { return Ok(Vec::new()) };
    if depth > MAX_COMPONENT_DEPTH {
        return Err(ModelError::ComponentCycle(g.name.clone()).into());
    }
    let too_large = || CompileError::from(ModelError::OutlineTooLarge(g.name.clone()));
    let mut out = g.contours.clone();
    let mut budget = MAX_OUTLINE_ELEMENTS.checked_sub(out.iter().map(|c| c.elements().len()).sum()).ok_or_else(too_large)?;
    let mut frontier: VecDeque<(&str, Affine, bool)> = g.components.iter().map(|c| (c.base.as_str(), c.transform, c.reversed)).collect();
    while let Some((base, affine, reversed)) = frontier.pop_front() {
        budget = budget.checked_sub(1).ok_or_else(too_large)?;
        // Charged to the font as well: a shared tree of composites without contours costs
        // every glyph that uses it a visit per path through it.
        expansion.take(1, &g.name)?;
        let Some(&j) = index.get(base) else { continue };
        let Some(r) = glyphs.get(j) else { continue };
        if decompose.get(j) == Some(&true) {
            for c in decomposed(glyphs, index, decompose, j, depth + 1, memo, expansion)? {
                budget = budget.checked_sub(c.elements().len()).ok_or_else(too_large)?;
                expansion.take(c.elements().len(), &g.name)?;
                out.push(transformed(&c, affine, reversed));
            }
        } else {
            for c in &r.contours {
                budget = budget.checked_sub(c.elements().len()).ok_or_else(too_large)?;
                expansion.take(c.elements().len(), &g.name)?;
                out.push(transformed(c, affine, reversed));
            }
            frontier.extend(r.components.iter().map(|c| (c.base.as_str(), affine * c.transform, reversed != c.reversed)));
        }
    }
    memo.insert(i, out.clone());
    Ok(out)
}

/// A component transform in single precision, as AFDKO's UFO reader keeps it (`Transform`,
/// `matMult` and `setPointKeyValue` in `c/shared/uforead.cpp`, Apache-2.0): coefficients
/// `[xx, xy, yx, yy, dx, dy]` as `f32`, and whether it only moves.
#[derive(Clone, Copy)]
struct SingleTransform {
    m: [f32; 6],
    offset_only: bool,
}

impl SingleTransform {
    /// `None` for the identity, which leaves points as they are read.
    fn of(transform: Affine) -> Option<Self> {
        let m = transform.as_coeffs().map(|v| v as f32);
        let [xx, xy, yx, yy, dx, dy] = m;
        let offset_only = xx == 1.0 && yy == 1.0 && xy == 0.0 && yx == 0.0;
        (!offset_only || dx != 0.0 || dy != 0.0).then_some(Self { m, offset_only })
    }

    /// Whether every coefficient is finite: a value past the `f32` range, or a product of two
    /// large ones, is not.
    fn is_finite(&self) -> bool {
        self.m.iter().all(|v| v.is_finite())
    }

    /// The transform of a component with `local` inside a glyph placed by `outer`. An outer
    /// move adds to the inner offsets; anything else multiplies the matrices.
    fn within(local: Option<Self>, outer: Option<Self>) -> Option<Self> {
        match (local, outer) {
            (None, outer) => outer,
            (local, None) => local,
            (Some(mut a), Some(b)) if b.offset_only => {
                a.m[4] += b.m[4];
                a.m[5] += b.m[5];
                Some(a)
            }
            (Some(Self { m: a, .. }), Some(Self { m: b, .. })) => {
                let [a0, a1, a2, a3, a4, a5] = a;
                let [b0, b1, b2, b3, b4, b5] = b;
                Some(Self {
                    m: [a0 * b0 + a1 * b2, a0 * b1 + a1 * b3, a2 * b0 + a3 * b2, a2 * b1 + a3 * b3, a4 * b0 + a5 * b2 + b4, a4 * b1 + a5 * b3 + b5],
                    offset_only: false,
                })
            }
        }
    }

    fn apply(&self, p: Point) -> Point {
        let (x, y) = (p.x as f32, p.y as f32);
        let [xx, xy, yx, yy, dx, dy] = self.m;
        Point::new(f64::from(xx * x + yx * y + dx), f64::from(xy * x + yy * y + dy))
    }
}

/// `contour` with every point read in single precision and placed by `t`; `None` when a point
/// lands past ±[`MAX_COORDINATE`] or is not a number.
fn single_contour(contour: &BezPath, t: Option<SingleTransform>) -> Option<BezPath> {
    let place = |p: Point| {
        let q = match &t {
            Some(t) => t.apply(p),
            None => Point::new(f64::from(p.x as f32), f64::from(p.y as f32)),
        };
        (q.is_finite() && q.x.abs() <= MAX_COORDINATE && q.y.abs() <= MAX_COORDINATE).then_some(q)
    };
    let path: BezPath = contour
        .elements()
        .iter()
        .map(|el| {
            Some(match *el {
                PathEl::MoveTo(p) => PathEl::MoveTo(place(p)?),
                PathEl::LineTo(p) => PathEl::LineTo(place(p)?),
                PathEl::QuadTo(a, p) => PathEl::QuadTo(place(a)?, place(p)?),
                PathEl::CurveTo(a, b, p) => PathEl::CurveTo(place(a)?, place(b)?, place(p)?),
                PathEl::ClosePath => PathEl::ClosePath,
            })
        })
        .collect::<Option<_>>()?;
    // The reference keeps the point order of a mirrored component, so its contours run the
    // other way round; observed with makeotf 5.0.1 on flipped and mirrored components (H.out.4).
    Some(path)
}

/// Where [`decomposed_single`] puts contours, and what it may still add.
struct Walk<'a> {
    out: &'a mut Vec<BezPath>,
    budget: &'a mut usize,
    expansion: &'a mut Expansion,
    name: &'a str,
}

/// The contours of glyph `i` placed by `t`, then those of its components depth first, each
/// placed by its transform within `t`, all in single precision: the reference's UFO reader
/// reads coordinates and transforms as `f32` and combines them before placing a point, so a
/// component's point can land a hundredth away from where double precision puts it once the
/// charstring keeps two decimals. `reversed` turns the contours round.
fn decomposed_single(
    glyphs: &[ResolvedGlyph],
    index: &HashMap<&str, usize>,
    i: usize,
    t: Option<SingleTransform>,
    reversed: bool,
    depth: usize,
    walk: &mut Walk,
) -> Result<(), CompileError> {
    let Some(g) = glyphs.get(i) else { return Ok(()) };
    let too_large = || CompileError::from(ModelError::OutlineTooLarge(walk.name.to_string()));
    let out_of_range = || CompileError::Glyph {
        glyph: walk.name.to_string(),
        message: format!("a component places points beyond ±{MAX_COORDINATE} in single precision"),
    };
    if depth > MAX_COMPONENT_DEPTH {
        return Err(ModelError::ComponentCycle(walk.name.to_string()).into());
    }
    for c in &g.contours {
        *walk.budget = walk.budget.checked_sub(c.elements().len()).ok_or_else(too_large)?;
        if depth > 0 {
            walk.expansion.take(c.elements().len(), walk.name)?;
        }
        let placed = single_contour(c, t).ok_or_else(out_of_range)?;
        walk.out.push(if reversed { placed.reverse_subpaths() } else { placed });
    }
    for c in &g.components {
        *walk.budget = walk.budget.checked_sub(1).ok_or_else(too_large)?;
        // Charged to the font as well: a shared tree of composites without contours costs
        // every glyph that uses it a visit per path through it.
        walk.expansion.take(1, walk.name)?;
        let Some(&j) = index.get(c.base.as_str()) else { continue };
        let placed = SingleTransform::within(SingleTransform::of(c.transform), t);
        if placed.is_some_and(|p| !p.is_finite()) {
            return Err(out_of_range());
        }
        decomposed_single(glyphs, index, j, placed, reversed != c.reversed, depth + 1, walk)?;
    }
    Ok(())
}

/// `contours` with their overlaps removed, or as they are, with a warning, when that fails or
/// takes longer than `limit`.
fn without_overlaps(g: &ResolvedGlyph, contours: Vec<BezPath>, limit: Duration, warnings: &mut Vec<String>) -> Vec<BezPath> {
    if contours.is_empty() {
        return contours;
    }
    let input = contours.clone();
    let job = move || merged(&input);
    let kept = |why: String| format!("glyph `{}` keeps its overlapping contours: {why}", g.name);
    match run_with_time_limit(limit, job) {
        Ok(Ok((paths, open))) => {
            if open > 0 {
                warnings.push(format!(
                    "glyph `{}`: {open} {paths} left out; overlap removal takes closed paths only",
                    g.name,
                    paths = glyphcraft_model::noun(open, "open path was", "open paths were")
                ));
            }
            paths
        }
        Ok(Err(e)) => {
            warnings.push(kept(e.to_string()));
            contours
        }
        Err(e) => {
            warnings.push(kept(e.to_string()));
            contours
        }
    }
}

/// The union of the closed contours among `input`, and how many open paths it leaves out.
pub(crate) fn merged(input: &[BezPath]) -> Result<(Vec<BezPath>, usize), PathOpError> {
    let nodes: Vec<_> = input.iter().flat_map(contours_from_bez).collect();
    let open = nodes.iter().filter(|c| !c.closed && c.nodes.len() > 1).count();
    let merged = remove_overlap(&nodes, OverlapOptions { grid: 0.0, open_paths: OpenPaths::Remove })?;
    let paths = merged.iter().map(|c| c.to_bez().map(with_closing_line)).collect::<Result<_, _>>()?;
    Ok((paths, open))
}

/// `path` with an explicit line back to the start of each closed subpath that does not end
/// there, the form [`glyphcraft_model::Path::to_contour`] gives compilers.
fn with_closing_line(path: BezPath) -> BezPath {
    let mut out = BezPath::new();
    let (mut start, mut current) = (Point::ZERO, Point::ZERO);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => (start, current) = (p, p),
            PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => current = p,
            PathEl::ClosePath => {
                if current != start {
                    out.line_to(start);
                }
                current = start;
            }
        }
        out.push(*el);
    }
    out
}

/// Every point of `path`, on-curve and off-curve.
pub(crate) fn points(path: &BezPath) -> impl Iterator<Item = Point> + '_ {
    path.elements().iter().flat_map(|el| {
        let (a, b, c) = match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => (Some(p), None, None),
            PathEl::QuadTo(a, p) => (Some(a), Some(p), None),
            PathEl::CurveTo(a, b, p) => (Some(a), Some(b), Some(p)),
            PathEl::ClosePath => (None, None, None),
        };
        [a, b, c].into_iter().flatten()
    })
}

/// Does `path` have a contour that is not closed? (TrueType contours are always closed.)
pub(crate) fn has_open_contour(path: &BezPath) -> bool {
    let mut open = false;
    for el in path.elements() {
        match el {
            PathEl::MoveTo(_) if open => return true,
            PathEl::MoveTo(_) => open = true,
            PathEl::ClosePath => open = false,
            _ => {}
        }
    }
    open
}

/// A glyph of contours only, prepared for `s.flavour`.
fn simple(g: &ResolvedGlyph, contours: Vec<BezPath>, s: &Settings, warnings: &mut Vec<String>) -> Result<Prepared, CompileError> {
    let mut path = BezPath::new();
    for c in contours {
        path.extend(c);
    }
    if path.elements().is_empty() {
        return Ok(Prepared::Empty);
    }
    if s.flavour == Flavour::Cff {
        return Ok(Prepared::Simple(path));
    }
    // Checked on every point, control points included, and before any curve work: the
    // conversion does work in proportion to the size of what it is given.
    if points(&path).any(|p| !(p.x.abs() <= MAX_TT_COORDINATE && p.y.abs() <= MAX_TT_COORDINATE)) {
        return Err(CompileError::Glyph {
            glyph: g.name.clone(),
            message: format!("a point lies more than {MAX_TT_COORDINATE} units from the origin, further than a TrueType outline can store"),
        });
    }
    if has_open_contour(&path) {
        warnings.push(format!("glyph `{}` has an open path; TrueType outlines are closed, so it was closed", g.name));
    }
    let converted = match s.curves {
        CurveMode::Cu2Qu => to_quadratic(&path, s.tolerance),
        CurveMode::Mixed => to_mixed(&path, s.tolerance),
        CurveMode::KeepQuad => {
            refuse_cubic(&g.name, [&path])?;
            path.clone()
        }
        CurveMode::KeepCubic => path.clone(),
    };
    let converted = if s.keep_direction { converted } else { converted.reverse_subpaths() };
    if crate::cubic::has_cubic(&converted) {
        let nodes = if s.drop_implied { Vec::new() } else { on_curve_nodes(&path) };
        return match crate::cubic::cubic_glyphs(std::slice::from_ref(&converted), &nodes).and_then(|mut v| v.pop()) {
            Some(glyph) => Ok(Prepared::Cubic(glyph)),
            None => Err(CompileError::Glyph { glyph: g.name.clone(), message: "its outline has a segment before its first point".into() }),
        };
    }
    if s.drop_implied {
        return Ok(Prepared::Simple(converted));
    }
    // Positions are not changed by the conversion's end points or by reversing, so the nodes of
    // `path` find their points in `converted`.
    let nodes = on_curve_nodes(&path);
    Ok(match crate::points::interpolatable_glyphs(std::slice::from_ref(&converted), &nodes).and_then(|mut v| v.pop()) {
        Some(glyph) => Prepared::Points(glyph),
        None => Prepared::Simple(converted),
    })
}

/// An error naming `glyph` when one of `paths` has a cubic segment, which
/// [`CurveMode::KeepQuad`] does not take.
pub(crate) fn refuse_cubic<'a>(glyph: &str, paths: impl IntoIterator<Item = &'a BezPath>) -> Result<(), CompileError> {
    if paths.into_iter().any(crate::cubic::has_cubic) {
        return Err(CompileError::Glyph {
            glyph: glyph.to_string(),
            message: "it has cubic curves, which the keep-quad curve mode does not convert; convert them to quadratic curves or use the cu2qu mode"
                .into(),
        });
    }
    Ok(())
}

/// The on-curve points of `path` that are nodes of the outline: every point a move, a line or a
/// cubic segment ends at, and every end of a quadratic segment except the points a quadratic
/// spline of the source implies (exactly halfway between its two off-curve neighbours, which is
/// how [`glyphcraft_model::Path::to_contour`] writes them). The points cu2qu adds inside a spline
/// are not in `path` at all.
pub(crate) fn on_curve_nodes(path: &BezPath) -> Vec<Point> {
    let els = path.elements();
    let mut out = Vec::new();
    let mut start = None::<Point>;
    for (i, el) in els.iter().enumerate() {
        match *el {
            PathEl::MoveTo(p) => {
                start = Some(p);
                // A closed subpath made only of off-curve nodes starts at an implied point: the
                // one between its last and its first off-curve point.
                let first = match els.get(i + 1) {
                    Some(PathEl::QuadTo(c, _)) => Some(*c),
                    _ => None,
                };
                let rest = els.get(i + 1..).unwrap_or_default();
                let end = rest.iter().position(|e| matches!(e, PathEl::MoveTo(_))).unwrap_or(rest.len());
                let closing = rest.get(..end).unwrap_or_default().iter().rev().find(|e| !matches!(e, PathEl::ClosePath));
                let implied = match (first, closing) {
                    (Some(a), Some(PathEl::QuadTo(b, q))) => *q == p && b.midpoint(a) == p,
                    _ => false,
                };
                if !implied {
                    out.push(p);
                }
            }
            PathEl::LineTo(p) | PathEl::CurveTo(_, _, p) => out.push(p),
            PathEl::QuadTo(c, p) => {
                let implied = match els.get(i + 1) {
                    Some(PathEl::QuadTo(next, _)) => c.midpoint(*next) == p,
                    // The segment that closes the subpath ends at its start, which the move decided.
                    Some(PathEl::ClosePath) => start == Some(p),
                    _ => false,
                };
                if !implied {
                    out.push(p);
                }
            }
            PathEl::ClosePath => {}
        }
    }
    out
}

/// `path` with every cubic segment replaced by a quadratic spline at most `tolerance` font units
/// from it (cu2qu, as kurbo ports it). Lines, quadratic segments, moves and closes are kept.
pub fn to_quadratic(path: &BezPath, tolerance: f64) -> BezPath {
    converted(path, tolerance, false)
}

/// `path` with each cubic segment that one quadratic curve replaces within `tolerance` font units
/// replaced by it, and the others kept cubic (cu2qu's `all_quadratic=False`).
pub fn to_mixed(path: &BezPath, tolerance: f64) -> BezPath {
    converted(path, tolerance, true)
}

fn converted(path: &BezPath, tolerance: f64, mixed: bool) -> BezPath {
    let tolerance = if tolerance.is_finite() && tolerance > 0.0 { tolerance } else { 1.0 };
    let mut out = BezPath::new();
    let (mut last, mut start) = (Point::ZERO, Point::ZERO);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                out.move_to(p);
                (last, start) = (p, p);
            }
            PathEl::LineTo(p) => {
                out.line_to(p);
                last = p;
            }
            PathEl::QuadTo(c, p) => {
                out.quad_to(c, p);
                last = p;
            }
            PathEl::CurveTo(c1, c2, p) => {
                let cubic = CubicBez::new(last, c1, c2, p);
                let spline = cubics_to_quadratic_splines(&[cubic], tolerance).and_then(|mut v| v.pop());
                match spline {
                    spline if mixed && !spline.as_ref().is_some_and(|s| s.to_quads().count() == 1) => out.push(*el),
                    Some(spline) => spline.to_quads().for_each(|q| out.quad_to(q.p1, q.p2)),
                    None => cubic.to_quads(tolerance).for_each(|(_, _, q)| out.quad_to(q.p1, q.p2)),
                }
                last = p;
            }
            PathEl::ClosePath => {
                out.close_path();
                last = start;
            }
        }
    }
    out
}
