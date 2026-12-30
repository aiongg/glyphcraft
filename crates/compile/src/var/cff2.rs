//! The `CFF2` flavour of the variable compile (M9.13).
//!
//! Rows: `compile.cff2VariableBuild`, `compile.cff2CompanionTables`.
//!
//! Each glyph's cubic sources become blended charstrings for
//! [`glyphcraft_cff::cff2::write_cff2`]: the sources' coordinates are rounded to whole units, as
//! fontmake rounds its CFF masters, and the deltas come from the glyph's variation model with
//! fontTools' tolerance of 0.01 unit, so intermediate sources can give fractional deltas. A grid
//! finer than a unit, or the compile's own tolerance, replaces that ([`Cff2Rounding`]). Glyphs
//! with the same sources share a region list; list 0 is the masters' model, which the Private
//! DICT's blended blue zones and stems use. Each master's Private DICT values are those its
//! static CFF export writes, family blues from Family Alignment Zones included.
//!
//! Font DICTs ([`FontDicts`]): a CID-keyed source with sub-fonts gets one Font DICT per sub-font
//! and an FDSelect, each glyph in its sub-font's Font DICT as the static CID-keyed export puts it
//! (a glyph in no sub-font goes to Font DICT 0, with a warning; an alternate layer's or a colour
//! layer's glyph goes with the glyph it is made from). A sub-font that stores its own
//! hinting values has them in its Private DICT, the same at every location, and autohints its
//! glyphs with them; the others take the font's blended Private DICT. Sources must
//! draw the same segments; the closing line of a contour is left out only where every source
//! can leave it out.
//!
//! Companion tables: `hmtx` with `HVAR`, `post` 2.0 with the glyph names, `maxp` 0.5; no `glyf`,
//! `loca` or `gvar`.
//!
//! Hints: per source, the hints a static CFF export of its master writes: manual PostScript
//! hints resolved through node links on the source's layer (an intermediate layer uses its own
//! hints, else its master's), else the autohinter's when Autohint is on. They are merged into
//! one structure as fontTools merges hinted masters ([`glyphcraft_cff::cff2::shared_hints`]), with
//! the stem edges and widths blended over the glyph's model, intermediate and alternate sources
//! included. Flex is dropped, as the merge draws it as two curves. When every source of a
//! varying glyph is autohinted, the sources are hinted together ([`autohinted_together`]): the
//! origin decides the stems and masks and the other sources follow it, so they never differ in
//! structure. A variable font keeps its overlaps, so the autohinter reads each source's outline
//! with its overlaps removed, as otfautohint does by default for a variable font; the outline
//! written keeps them. A glyph whose sources' hints still differ in structure (manual hints that do not
//! match, or sources that cannot be hinted together) is written without hints, with a warning;
//! fontTools refuses such a merge. So is a glyph whose stem blends do not fit the charstring's
//! operand stack ([`write`]).

use std::collections::HashMap;

use glyphcraft_autohint::{FdDict, GlyphHints};
use glyphcraft_cff::cff2::{Blend, BlendOp, BlendStem, Cff2Built, Cff2Font, Cff2Glyph, Cff2Hints, Cff2Private, RegionAxis, SharedHints};
use glyphcraft_cff::{CharstringHints, Number, PathOp, PrivateDict, StemHint};
use glyphcraft_geom::BezPath;
use glyphcraft_geom::variation::{Region, VariationModel};
use glyphcraft_hinting::HintSettings;
use glyphcraft_hinting::settings::PS_AUTOHINT_FONT_INFO;
use glyphcraft_model::cid::CidFont;
use glyphcraft_model::{Font, Resolved, Target};

use super::Source;
use super::gvar::Models;
use crate::{CompileError, HintingOptions, ot_round};

/// fontTools' rounding tolerance for CFF2 coordinates and deltas (`CFF2CharStringMergePen`).
pub const CFF2_ROUND_TOLERANCE: f64 = 0.01;

/// How the coordinates and deltas of `CFF2` outlines are rounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cff2Rounding {
    /// Source coordinates to whole units, deltas when within [`CFF2_ROUND_TOLERANCE`].
    Whole,
    /// Both to an integer when that moves them by at most this much (`cff.roundTolerance`), as in
    /// a static `CFF ` table.
    Within(f64),
    /// Both to hundredths of a unit (`fontInfo.grid.fractionalCff`).
    Hundredths,
}

impl Cff2Rounding {
    /// The compile's own `tolerance`, else what a grid finer than a unit (`fractional`) asks for.
    pub(crate) fn new(tolerance: Option<f64>, fractional: bool) -> Self {
        match tolerance {
            Some(t) => Cff2Rounding::Within(t),
            None if fractional => Cff2Rounding::Hundredths,
            None => Cff2Rounding::Whole,
        }
    }

    fn coordinate(self, v: f64) -> f64 {
        match self {
            Cff2Rounding::Whole => ot_round(v),
            _ => self.delta(v),
        }
    }

    fn delta(self, v: f64) -> f64 {
        match self {
            Cff2Rounding::Whole => round_tolerant(v),
            Cff2Rounding::Within(t) => {
                let r = ot_round(v);
                if t >= 0.5 || (r - v).abs() <= t { r } else { v }
            }
            Cff2Rounding::Hundredths => ot_round(v * 100.0) / 100.0,
        }
    }

    /// The tolerance the table writer rounds with.
    fn writer_tolerance(self) -> f64 {
        match self {
            Cff2Rounding::Whole => CFF2_ROUND_TOLERANCE,
            Cff2Rounding::Within(t) => t,
            Cff2Rounding::Hundredths => 0.0,
        }
    }
}

/// One glyph's cubic outlines at each of its sources.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CubicSources {
    pub glyph: String,
    /// Normalized location of each source; the first is the origin.
    pub locations: Vec<Vec<f64>>,
    /// Per source, the glyph's contours, the same structure in each.
    pub paths: Vec<Vec<BezPath>>,
    /// Per source, the layer it is drawn from, for its hints; `None` leaves the glyph unhinted.
    pub layers: Vec<Option<SourceLayer>>,
    /// How many of the sources, the last ones, only sample the outline between the others
    /// ([`super::hoi`]): they have no layer, and hints there are interpolated.
    pub samples: usize,
}

/// The layer one source of a glyph is drawn from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceLayer {
    /// The source's master, or the master an intermediate layer belongs to: its hint settings
    /// apply.
    pub master: String,
    /// The intermediate layer's id; `None` for a master's own layer (an alternate layer that
    /// stands at a master is that master's layer of the alternate glyph).
    pub intermediate: Option<String>,
}

/// The Font DICTs of a CID-keyed source with sub-fonts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontDicts {
    /// Per sub-font, in index order: its name and its own Private DICT values; `None` takes the
    /// font's, blended over the masters.
    pub subfonts: Vec<(String, Option<PrivateDict>)>,
    /// Glyph name → Font DICT (the first sub-font that lists it).
    pub of_glyph: HashMap<String, u16>,
}

impl FontDicts {
    /// The sub-fonts of `prepared`; `None` for a source that is not CID-keyed or has none. CID
    /// data that cannot be read, or more sub-fonts than a table holds, give one Font DICT, with a
    /// warning.
    pub fn read(prepared: &Font, warnings: &mut Vec<String>) -> Option<FontDicts> {
        let cid = match CidFont::read(prepared) {
            Ok(Some(cid)) if !cid.subfonts.is_empty() => cid,
            Ok(_) => return None,
            Err(e) => {
                warnings.push(format!("the CID-keyed data of the font cannot be read ({e}), so the CFF2 table has one Font DICT"));
                return None;
            }
        };
        if cid.subfonts.len() > glyphcraft_cff::cff2::MAX_FONT_DICTS {
            warnings.push(format!(
                "the font has {} sub-fonts, more than a CFF2 table holds ({}), so the table has one Font DICT",
                cid.subfonts.len(),
                glyphcraft_cff::cff2::MAX_FONT_DICTS
            ));
            return None;
        }
        let mut of_glyph = HashMap::new();
        for (fd, sub) in (0u16..).zip(&cid.subfonts) {
            for g in &sub.glyphs {
                of_glyph.entry(g.clone()).or_insert(fd);
            }
        }
        let subfonts = cid.subfonts.iter().map(|s| (s.name.clone(), s.private().map(|d| crate::cid::private_from(d, warnings, &s.name).0))).collect();
        Some(FontDicts { subfonts, of_glyph })
    }

    /// The Font DICT of `glyph`: that of the first sub-font that lists it, else, for a glyph the
    /// compiler made (an alternate layer's or a colour layer's), its source glyph's.
    fn listed(&self, glyph: &str) -> Option<u16> {
        self.of_glyph.get(glyph).or_else(|| crate::cid::made_from(glyph).and_then(|parent| self.of_glyph.get(parent))).copied()
    }

    fn of(&self, glyph: &str) -> u16 {
        self.listed(glyph).unwrap_or(0)
    }
}

/// What a static export of one master hints with.
struct MasterHinting {
    settings: HintSettings,
    /// The autohinter's zones and stems, when the master exports PostScript hints.
    dict: Option<FdDict>,
    autohint: bool,
}

/// The source the glyphs' hints are read from and each master's hint settings.
pub struct HintContext<'a> {
    font: &'a Font,
    masters: HashMap<String, MasterHinting>,
    /// Per Font DICT, the autohinter's zones and stems of a sub-font with its own hinting values;
    /// they replace the master's for that sub-font's glyphs.
    fd_dicts: Vec<Option<FdDict>>,
}

impl<'a> HintContext<'a> {
    /// The hint settings of `masters` in `prepared`, read as each master's static export reads
    /// them; `None` when the export writes no hints.
    pub fn new(
        prepared: &'a Font,
        masters: &[String],
        hinting: &HintingOptions,
        font_dicts: Option<&FontDicts>,
        warnings: &mut Vec<String>,
    ) -> Result<Option<Self>, CompileError> {
        if hinting.strip {
            return Ok(None);
        }
        let mut out = HashMap::new();
        let mut notes = Vec::new();
        let em = f64::from(prepared.units_per_em);
        for id in masters {
            let resolved = crate::drawing::resolve(prepared, &Target::Master(id.clone()))?;
            let Some(settings) = crate::cff::hint_settings(prepared, &resolved, &mut notes) else { continue };
            if settings.ps_autohint_font_info.is_some() {
                let note = format!("`{PS_AUTOHINT_FONT_INFO}` was not applied: override sets are not read in a variable font");
                push_unique(&mut notes, vec![note]);
            }
            let private = crate::cff::private_dict(&resolved, Some(&settings), &mut Vec::new());
            let autohint = settings.autohint.unwrap_or(hinting.autohint);
            let mut dict_notes = Vec::new();
            let dict = if settings.export_ps_hints { crate::cff_hints::autohint_dict(&private, em, &resolved.master, &mut dict_notes) } else { None };
            if autohint {
                notes.append(&mut dict_notes);
            }
            out.insert(id.clone(), MasterHinting { settings, dict, autohint });
        }
        let mut fd_notes = Vec::new();
        let fd_dicts = font_dicts
            .map(|f| {
                f.subfonts
                    .iter()
                    .map(|(name, private)| private.as_ref().and_then(|p| crate::cff_hints::autohint_dict(p, em, name, &mut fd_notes)))
                    .collect()
            })
            .unwrap_or_default();
        if out.values().any(|m| m.autohint && m.settings.export_ps_hints) {
            notes.append(&mut fd_notes);
        }
        push_unique(warnings, notes);
        Ok(Some(HintContext { font: prepared, masters: out, fd_dicts }))
    }
}

/// Appends the warnings of `notes` that `warnings` does not hold yet: each master repeats them.
fn push_unique(warnings: &mut Vec<String>, notes: Vec<String>) {
    for n in notes {
        if !warnings.contains(&n) {
            warnings.push(n);
        }
    }
}

/// How one source of a glyph is hinted.
enum Plan<'c> {
    /// Manual hints resolved on the source's layer, flex left out.
    Manual(CharstringHints),
    /// The autohinter, against these zones and stems.
    Auto(&'c FdDict),
    Unhinted,
}

/// How the source drawn from `layer` as `path` is hinted: as the static export of its master
/// hints that master (manual hints, else the autohinter when Autohint is on, with the zones of
/// Font DICT `fd` when its sub-font has its own); an intermediate layer takes its own manual
/// hints, else its master's through node links.
/// `components`: whether a glyph without hints of its own takes those of its components, which all its sources must then have.
fn plan<'c>(
    ctx: &'c HintContext<'_>,
    layer: Option<&SourceLayer>,
    fd: u16,
    name: &str,
    path: &[PathOp],
    components: bool,
    warnings: &mut Vec<String>,
) -> Plan<'c> {
    let Some((layer, master)) = layer.and_then(|l| ctx.masters.get(&l.master).map(|m| (l, m))) else { return Plan::Unhinted };
    if !master.settings.export_ps_hints {
        return Plan::Unhinted;
    }
    let autohinting = master.autohint && !master.settings.disable_autohint_glyphs.iter().any(|n| n == name);
    let dict = ctx.fd_dicts.get(usize::from(fd)).and_then(Option::as_ref).or(master.dict.as_ref());
    // PostScript Autohint All: an autohinted source loses its hand hints.
    let manual = match &layer.intermediate {
        _ if master.settings.ps_autohint_all && autohinting && dict.is_some() => None,
        None => crate::cff_hints::manual_hints(ctx.font, &master.settings, name, path, components, warnings),
        Some(id) => crate::cff_hints::intermediate_manual_hints(ctx.font, &master.settings, name, id, path, warnings),
    };
    if let Some(manual) = manual {
        return if manual.is_empty() { Plan::Unhinted } else { Plan::Manual(CharstringHints { flex: Vec::new(), ..manual }) };
    }
    match dict {
        Some(dict) if autohinting => Plan::Auto(dict),
        _ => Plan::Unhinted,
    }
}

/// The autohinter's options for a CFF2 glyph: no flex, which a CFF2 merge draws as two curves, and
/// overlap handling for every glyph, one that does not vary or whose sources are hinted one by one
/// included. The sources of a glyph are hinted together, so the smallest PostScript Autohint Max
/// Segments of the masters holds for all.
fn cff2_autohint_options(ctx: &HintContext<'_>) -> glyphcraft_autohint::Options {
    let defaults = glyphcraft_autohint::Options::default();
    let max_segments = ctx.masters.values().filter_map(|m| m.settings.ps_autohint_max_segments).min().unwrap_or(defaults.max_segments);
    glyphcraft_autohint::Options { no_flex: true, overlap_forcing: Some(true), max_segments, ..defaults }
}

/// What hinting every source of a glyph together gave.
enum Together {
    /// One structure, per source its hints.
    Hinted(Vec<CharstringHints>),
    /// The autohinter found no stems on the origin: the glyph is unhinted.
    Unhinted,
    /// The hints found cannot be written (the message for the export): the glyph is unhinted.
    Unwritable(String),
    /// The sources cannot be hinted together (why); each is hinted on its own instead.
    Incompatible(String),
}

/// The autohinter run on every source of glyph `name` at once (`paths`, the origin first, one
/// dictionary each): the origin decides the stems and masks, and each other source gets the
/// same stems, found on its own outline by point correspondence, in the same order
/// ([`glyphcraft_autohint::hint_masters`]). The paths are hinted as drawn, coordinates rounded,
/// so masks name their steps directly; with `turn` their contours are turned for the autohinter
/// ([`crate::cff_hints::clockwise`]) and the masks moved back to the paths as they are.
///
/// Unless `options` turn overlap handling off, the stems are found on each source's outline with
/// its overlaps removed and placed on the path as it is; when they cannot be removed in every
/// source, the glyph is hinted with its overlaps, with a warning if it gets hints.
fn autohinted_together(
    name: &str,
    paths: &[Vec<PathOp>],
    turn: bool,
    dicts: &[&FdDict],
    options: &glyphcraft_autohint::Options,
    warnings: &mut Vec<String>,
    info: &mut Vec<String>,
) -> Together {
    let rounded: Vec<Vec<PathOp>> = paths.iter().map(|p| p.iter().map(round_op).collect()).collect();
    // The paths as the autohinter reads them, and, when they are turned, the step each step draws.
    let (hinted, from): (Vec<Vec<PathOp>>, Vec<Option<Vec<usize>>>) = rounded
        .iter()
        .map(|p| {
            if turn {
                let (path, from) = crate::cff_hints::turned(p);
                (path, Some(from))
            } else {
                (p.clone(), None)
            }
        })
        .unzip();
    let drawn: Vec<(Vec<BezPath>, Vec<usize>)> = hinted.iter().map(|p| crate::cff_hints::contours(p)).collect();
    let own: Vec<&[BezPath]> = drawn.iter().map(|(contours, _)| contours.as_slice()).collect();
    // As the autohinter decides: the glyphs asked for, else those hinted in several masters, where
    // a source that draws nothing does not count.
    let wanted = options
        .overlap_forcing
        .unwrap_or_else(|| options.overlap_list.contains(name) || own.iter().filter(|contours| !contours.is_empty()).count() > 1);
    let mut overlap_notes = Vec::new();
    let free = if wanted { crate::cff_hints::overlap_free_masters(name, &own, &mut overlap_notes) } else { vec![None; own.len()] };
    let inputs: Vec<glyphcraft_autohint::HintInput> = own
        .iter()
        .zip(&free)
        .zip(dicts)
        .map(|((contours, free), dict)| glyphcraft_autohint::HintInput { name, contours, without_overlap: free.as_deref(), dict, options })
        .collect();
    let results = match glyphcraft_autohint::hint_masters(&inputs) {
        Ok(r) => r,
        Err(e) => return Together::Incompatible(e.to_string()),
    };
    if let Some(origin) = results.first() {
        info.extend(origin.info.iter().cloned());
    }
    if results.first().is_none_or(GlyphHints::is_empty) {
        return Together::Unhinted;
    }
    let mut out = Vec::with_capacity(results.len());
    for (((hints, (_, starts)), path), from) in results.iter().zip(&drawn).zip(&rounded).zip(&from) {
        // A turned path has as many steps as the path it was made from.
        let mut h = crate::cff_hints::charstring_hints(hints, starts, path.len());
        h.flex.clear();
        if let Some(from) = from {
            crate::cff_hints::turn_back(&mut h, path, from);
        }
        let writable = |s: &[StemHint]| glyphcraft_cff::writable_stems(s, crate::cff::ROUND_TOLERANCE).into_iter().all(|ok| ok);
        let checked = h.validate(name, path).map_err(|e| e.to_string()).and_then(|()| {
            if writable(&h.h_stems) && writable(&h.v_stems) { Ok(()) } else { Err("a stem lies beyond the numbers a charstring can hold".into()) }
        });
        if let Err(e) = checked {
            return Together::Unwritable(format!(
                "glyph `{name}`: the PostScript autohinter's hints cannot be written ({e}); it was exported without hints"
            ));
        }
        out.push(h);
    }
    warnings.append(&mut overlap_notes);
    Together::Hinted(out)
}

/// The masters of glyph `name` of a compiled `CFF2` font hinted together as the export hints a
/// glyph's sources (row `autohint.ps.runFont`): `paths` and `dicts` hold one entry per master,
/// the origin first; flex is left out, whatever `options` says. `options` also say whether the
/// glyph is hinted against its outline without overlaps; by default it is when it has several
/// masters. Returns one set of hints per master, `None` when the autohinter finds no stems, or why
/// the glyph cannot be hinted. A glyph hinted with its overlaps because they cannot be removed
/// adds a warning to `warnings`, and the autohinter's near-miss reports for the origin go to `info`.
/// The contours are hinted in the direction the table draws them, as otfautohint does.
pub fn autohint_masters(
    name: &str,
    paths: &[Vec<PathOp>],
    dicts: &[&FdDict],
    options: &glyphcraft_autohint::Options,
    warnings: &mut Vec<String>,
    info: &mut Vec<String>,
) -> Result<Option<Vec<CharstringHints>>, String> {
    let options = glyphcraft_autohint::Options { no_flex: true, ..options.clone() };
    match autohinted_together(name, paths, false, dicts, &options, warnings, info) {
        Together::Hinted(list) => Ok(Some(list)),
        Together::Unhinted => Ok(None),
        Together::Unwritable(why) => Err(why),
        Together::Incompatible(why) => Err(format!("its masters cannot be hinted together ({why})")),
    }
}

fn round_op(op: &PathOp) -> PathOp {
    let r = |(x, y): (f64, f64)| (ot_round(x), ot_round(y));
    match *op {
        PathOp::MoveTo(p) => PathOp::MoveTo(r(p)),
        PathOp::LineTo(p) => PathOp::LineTo(r(p)),
        PathOp::CurveTo(a, b, c) => PathOp::CurveTo(r(a), r(b), r(c)),
    }
}

/// Per sampling source of `g`, the weights of its other sources there.
fn sample_weights(g: &CubicSources) -> Result<Vec<Vec<f64>>, String> {
    let own = g.locations.len().saturating_sub(g.samples);
    let (Some(own), Some(sampled)) = (g.locations.get(..own), g.locations.get(own..)) else { return Ok(Vec::new()) };
    if sampled.is_empty() {
        return Ok(Vec::new());
    }
    let model = VariationModel::new(own, false).map_err(|e| e.to_string())?;
    Ok(sampled.iter().map(|l| model.master_scalars(l)).collect())
}

/// The blended hints of glyph `g`, whose sources draw `ops`, over `model` (`None` for a glyph
/// that does not vary), or `None` for an unhinted charstring.
fn glyph_hints(
    ctx: &HintContext<'_>,
    g: &CubicSources,
    fd: u16,
    ops: &[Vec<PathOp>],
    model: Option<&VariationModel>,
    warnings: &mut Vec<String>,
) -> Result<Option<Cff2Hints>, CompileError> {
    let name = g.glyph.as_str();
    let mut notes = Vec::new();
    let ops = ops.get(..ops.len().saturating_sub(g.samples)).unwrap_or(ops);
    let sampled = sample_weights(g).map_err(|message| CompileError::Glyph { glyph: name.to_string(), message })?;
    let components = (0..ops.len()).all(|slot| matches!(g.layers.get(slot), Some(Some(l)) if l.intermediate.is_none()));
    let plans: Vec<Plan> = ops
        .iter()
        .enumerate()
        .map(|(slot, path)| plan(ctx, g.layers.get(slot).and_then(Option::as_ref), fd, name, path, components, &mut notes))
        .collect();
    let dicts: Vec<&FdDict> = plans
        .iter()
        .filter_map(|p| match p {
            Plan::Auto(d) => Some(*d),
            _ => None,
        })
        .collect();
    // One decision for all sources, so that their contours keep matching.
    let turn = ops.iter().find_map(|path| crate::cff_hints::clockwise(ctx.font, path)).unwrap_or(false);
    // Autohinted sources are hinted together, so that they share one structure.
    let mut together = None;
    if plans.len() > 1 && dicts.len() == plans.len() {
        match autohinted_together(name, ops, turn, &dicts, &cff2_autohint_options(ctx), &mut notes, &mut Vec::new()) {
            Together::Hinted(list) => together = Some(list),
            Together::Unhinted => {
                push_unique(warnings, notes);
                return Ok(None);
            }
            Together::Unwritable(why) => {
                notes.push(why);
                push_unique(warnings, notes);
                return Ok(None);
            }
            Together::Incompatible(why) => {
                notes.push(format!("glyph `{name}`: its sources cannot be autohinted together ({why}); each was hinted on its own"))
            }
        }
    }
    let found: Vec<Option<CharstringHints>> = match together {
        Some(list) => list.into_iter().map(Some).collect(),
        None => plans
            .into_iter()
            .zip(ops)
            .map(|(p, path)| match p {
                Plan::Manual(h) => Some(h),
                Plan::Auto(dict) => crate::cff_hints::autohinted_on_steps(name, path, turn, dict, &cff2_autohint_options(ctx), &mut notes),
                Plan::Unhinted => None,
            })
            .collect(),
    };
    push_unique(warnings, notes);
    if found.iter().all(Option::is_none) {
        return Ok(None);
    }
    let Some(list) = found.into_iter().collect::<Option<Vec<CharstringHints>>>() else {
        warnings.push(format!(
            "glyph `{name}`: some of its sources have no PostScript hints (a master or intermediate layer left unhinted), so it was exported \
             without hints"
        ));
        return Ok(None);
    };
    let shared = match glyphcraft_cff::cff2::shared_hints(&list, crate::cff::ROUND_TOLERANCE) {
        Ok(s) => s,
        Err(e) => {
            warnings.push(format!(
                "glyph `{name}`: its PostScript hints differ in structure between its sources ({e}), so it was exported without hints"
            ));
            return Ok(None);
        }
    };
    let blend = |mut values: Vec<f64>| -> Result<Blend, CompileError> {
        for weights in &sampled {
            values.push(weights.iter().zip(&values).map(|(w, v)| w * v).sum());
        }
        match model {
            Some(m) => blend_with(m, &values, round_tolerant).map_err(|e| CompileError::Glyph { glyph: name.to_string(), message: e }),
            None => Ok(Blend::fixed(values.first().copied().unwrap_or(0.0))),
        }
    };
    let hints = blended_hints(shared, blend)?;
    Ok((!hints.is_empty()).then_some(hints))
}

/// `shared` with each stem's edge and width, one value per master, blended by `blend`.
fn blended_hints(shared: SharedHints, blend: impl Fn(Vec<f64>) -> Result<Blend, CompileError>) -> Result<Cff2Hints, CompileError> {
    let stems = |list: &[Vec<StemHint>]| -> Result<Vec<BlendStem>, CompileError> {
        list.iter()
            .map(|per_master| {
                Ok(BlendStem {
                    edge: blend(per_master.iter().map(|s| s.edge).collect())?,
                    width: blend(per_master.iter().map(|s| s.width).collect())?,
                })
            })
            .collect()
    };
    Ok(Cff2Hints { h_stems: stems(&shared.h_stems)?, v_stems: stems(&shared.v_stems)?, masks: shared.masks, counters: shared.counters })
}

/// A master's normalized location and its Private DICT values.
pub type MasterPrivate = (Vec<f64>, PrivateDict);

fn round_tolerant(v: f64) -> f64 {
    let r = ot_round(v);
    if (r - v).abs() <= CFF2_ROUND_TOLERANCE { r } else { v }
}

fn number(n: &Number) -> f64 {
    match n {
        Number::Int(i) => *i as f64,
        Number::Real(r) => *r,
    }
}

/// The Private DICT values of the origin (first) and of each master source at a distinct
/// location.
pub(super) fn master_privates(
    prepared: &Font,
    origin: &Resolved,
    sources: &[Source],
    warnings: &mut Vec<String>,
) -> Result<Vec<MasterPrivate>, CompileError> {
    // As the static export reads it: the hint settings give the family zones. Their warnings
    // are the hint context's to report; the font-hint checks run on the origin's settings.
    let private = |resolved: &Resolved, warnings: &mut Vec<String>| {
        let settings = crate::cff::hint_settings(prepared, resolved, &mut Vec::new());
        crate::cff::master_private_dict(resolved, settings.as_ref(), warnings)
    };
    if let Some(settings) = crate::cff::hint_settings(prepared, origin, &mut Vec::new()) {
        crate::cff::hint_findings(prepared, &settings, warnings);
    }
    let zero = vec![0.0; sources.first().map_or(0, |s| s.normalized.len())];
    let mut out: Vec<MasterPrivate> = vec![(zero.clone(), private(origin, warnings))];
    for s in sources {
        let Some(id) = s.master.as_ref() else { continue };
        if s.normalized == zero || out.iter().any(|(l, _)| *l == s.normalized) {
            continue;
        }
        let resolved = crate::drawing::resolve(prepared, &Target::Master(id.clone()))?;
        out.push((s.normalized.clone(), private(&resolved, &mut Vec::new())));
    }
    Ok(out)
}

/// Region pool and region lists of the variation store being built.
#[derive(Default)]
struct Store {
    regions: Vec<Vec<RegionAxis>>,
    by_region: HashMap<Vec<u64>, u16>,
    lists: Vec<Vec<u16>>,
    by_list: HashMap<Vec<u16>, u16>,
}

impl Store {
    fn region(&mut self, r: &Region) -> Result<u16, CompileError> {
        let key: Vec<u64> = r.0.iter().flat_map(|a| [a.start, a.peak, a.end]).map(|v| (v + 0.0).to_bits()).collect();
        if let Some(&i) = self.by_region.get(&key) {
            return Ok(i);
        }
        let i = u16::try_from(self.regions.len()).map_err(|_| too_many("regions"))?;
        self.regions.push(r.0.iter().map(|a| RegionAxis { start: a.start, peak: a.peak, end: a.end }).collect());
        self.by_region.insert(key, i);
        Ok(i)
    }

    /// The region list of `model`'s regions besides the default.
    fn list(&mut self, model: &VariationModel) -> Result<u16, CompileError> {
        let list = model.regions().iter().skip(1).map(|r| self.region(r)).collect::<Result<Vec<u16>, _>>()?;
        if let Some(&i) = self.by_list.get(&list) {
            return Ok(i);
        }
        let i = u16::try_from(self.lists.len()).map_err(|_| too_many("region lists"))?;
        self.lists.push(list.clone());
        self.by_list.insert(list, i);
        Ok(i)
    }
}

fn too_many(what: &str) -> CompileError {
    CompileError::Table { table: "CFF2", message: format!("more {what} than a CFF2 table can hold") }
}

/// The drawing steps of each source of `g`, the same kinds in each.
fn source_ops(g: &CubicSources) -> Result<Vec<Vec<PathOp>>, CompileError> {
    let joined: Vec<BezPath> = g
        .paths
        .iter()
        .map(|list| {
            let mut p = BezPath::new();
            list.iter().for_each(|c| p.extend(c.clone()));
            p
        })
        .collect();
    let same = |a: &PathOp, b: &PathOp| std::mem::discriminant(a) == std::mem::discriminant(b);
    for drop_closing in [true, false] {
        let ops: Vec<Vec<PathOp>> = joined.iter().map(|p| crate::cff::path_ops(p, drop_closing)).collect();
        let first = ops.first().map_or(&[][..], Vec::as_slice);
        if ops.iter().all(|o| o.len() == first.len() && o.iter().zip(first).all(|(a, b)| same(a, b))) {
            return Ok(ops);
        }
    }
    Err(CompileError::Glyph { glyph: g.glyph.clone(), message: "its sources do not draw the same segments, so it cannot vary in CFF2".into() })
}

fn flat(ops: &[PathOp], rounding: Cff2Rounding) -> Vec<f64> {
    let mut v = Vec::with_capacity(ops.len() * 6);
    for op in ops {
        match *op {
            PathOp::MoveTo(p) | PathOp::LineTo(p) => v.extend([p.0, p.1]),
            PathOp::CurveTo(a, b, c) => v.extend([a.0, a.1, b.0, b.1, c.0, c.1]),
        }
    }
    v.into_iter().map(|v| rounding.coordinate(v)).collect()
}

/// The blended drawing steps of `default` with one delta list per region (`deltas[r][j]` for
/// the `j`th coordinate).
fn blend_ops(shape: &[PathOp], values: &[f64], deltas: &[Vec<f64>]) -> Vec<BlendOp> {
    let mut j = 0usize;
    let mut next = || {
        let b = Blend { default: values.get(j).copied().unwrap_or(0.0), deltas: deltas.iter().map(|d| d.get(j).copied().unwrap_or(0.0)).collect() };
        j += 1;
        b
    };
    let mut point = || (next(), next());
    shape
        .iter()
        .map(|op| match op {
            PathOp::MoveTo(_) => BlendOp::MoveTo(point()),
            PathOp::LineTo(_) => BlendOp::LineTo(point()),
            PathOp::CurveTo(..) => {
                let (a, b, c) = (point(), point(), point());
                BlendOp::CurveTo(a, b, c)
            }
        })
        .collect()
}

/// Blends one value per master over `model` (masters in the caller's order). The deltas are not
/// rounded, as fontTools merges Private DICTs, except for floating-point noise around whole
/// numbers.
fn blend_values(model: &VariationModel, values: &[f64]) -> Result<Blend, CompileError> {
    let snap = |v: f64| if (v - v.round()).abs() < 1e-9 { v.round() } else { v };
    blend_with(model, values, snap).map_err(|message| CompileError::Table { table: "CFF2", message })
}

/// Blends one value per master over `model`, each delta passed through `round`.
fn blend_with(model: &VariationModel, values: &[f64], round: fn(f64) -> f64) -> Result<Blend, String> {
    let rows: Vec<Vec<f64>> = values.iter().map(|v| vec![*v]).collect();
    let d = model.deltas_with(&rows, round).map_err(|e| e.to_string())?;
    let default = d.first().and_then(|r| r.first()).copied().unwrap_or(0.0);
    Ok(Blend { default, deltas: d.iter().skip(1).map(|r| r.first().copied().unwrap_or(0.0)).collect() })
}

/// `values`, a list of zones as pairs of edges, without the zones that have no height at any location and those that
/// repeat an earlier one at every location.
fn zones_once(values: Vec<Blend>) -> Vec<Blend> {
    let mut out: Vec<Blend> = Vec::with_capacity(values.len());
    for pair in values.chunks(2) {
        if !matches!(pair, [a, b] if a == b) && !out.chunks(2).any(|p| p == pair) {
            out.extend_from_slice(pair);
        }
    }
    out
}

/// The Private DICT of the font: the origin's values, with the lists and stems that every master
/// gives in the same shape blended over the masters' model.
fn private(model: &VariationModel, masters: &[MasterPrivate], warnings: &mut Vec<String>) -> Result<Cff2Private, CompileError> {
    let Some((_, origin)) = masters.first() else { return Ok(Cff2Private::default()) };
    let mut list = |what: &str, get: fn(&PrivateDict) -> &Vec<Number>| -> Result<Vec<Blend>, CompileError> {
        let lists: Vec<&Vec<Number>> = masters.iter().map(|(_, p)| get(p)).collect();
        let len = get(origin).len();
        // A varying list is one blend of every value, which must fit the operand stack.
        let fits = len.saturating_mul(model.regions().len()).saturating_add(1) <= glyphcraft_cff::cff2::MAX_STACK;
        if !fits {
            warnings.push(format!("{what}: the font has too many masters to vary it, so the origin's values are written for every location"));
            return Ok(get(origin).iter().map(|n| Blend::fixed(number(n))).collect());
        }
        if lists.iter().any(|l| l.len() != len) {
            let counts: Vec<String> = lists.iter().map(|l| l.len().to_string()).collect();
            warnings.push(format!("{what}: the masters have {} values, so the origin's are written for every location", counts.join(", ")));
            return Ok(get(origin).iter().map(|n| Blend::fixed(number(n))).collect());
        }
        (0..len).map(|j| blend_values(model, &lists.iter().map(|l| l.get(j).map_or(0.0, number)).collect::<Vec<_>>())).collect()
    };
    let blue_values = zones_once(list("BlueValues", |p| &p.blue_values)?);
    let other_blues = zones_once(list("OtherBlues", |p| &p.other_blues)?);
    let family_blues = zones_once(list("FamilyBlues", |p| &p.family_blues)?);
    let family_other_blues = zones_once(list("FamilyOtherBlues", |p| &p.family_other_blues)?);
    let stem_snap_h = list("StemSnapH", |p| &p.stem_snap_h)?;
    let stem_snap_v = list("StemSnapV", |p| &p.stem_snap_v)?;
    let stem = |get: fn(&PrivateDict) -> Option<Number>| -> Result<Option<Blend>, CompileError> {
        let values: Option<Vec<f64>> = masters.iter().map(|(_, p)| get(p).map(|n| number(&n))).collect();
        match values {
            Some(v) => blend_values(model, &v).map(Some),
            None => Ok(get(origin).map(|n| Blend::fixed(number(&n)))),
        }
    };
    let has_blues = [&origin.blue_values, &origin.other_blues, &origin.family_blues, &origin.family_other_blues].iter().any(|l| !l.is_empty());
    let all = |get: fn(&PrivateDict) -> Number| -> Result<Option<Blend>, CompileError> {
        if !has_blues {
            return Ok(None);
        }
        blend_values(model, &masters.iter().map(|(_, p)| number(&get(p))).collect::<Vec<_>>()).map(Some)
    };
    Ok(Cff2Private {
        blue_values,
        other_blues,
        family_blues,
        family_other_blues,
        std_hw: stem(|p| p.std_hw)?,
        std_vw: stem(|p| p.std_vw)?,
        stem_snap_h,
        stem_snap_v,
        blue_scale: all(|p| p.blue_scale)?,
        blue_shift: all(|p| p.blue_shift)?,
        blue_fuzz: all(|p| p.blue_fuzz)?,
        language_group: Some(number(&origin.language_group) as i64),
    })
}

/// A sub-font's own Private DICT values, the same at every location.
fn fixed_private(p: &PrivateDict) -> Cff2Private {
    let list = |v: &[Number]| -> Vec<Blend> { v.iter().map(|n| Blend::fixed(number(n))).collect() };
    let has_blues = [&p.blue_values, &p.other_blues, &p.family_blues, &p.family_other_blues].iter().any(|l| !l.is_empty());
    let zone = |n: Number| has_blues.then(|| Blend::fixed(number(&n)));
    Cff2Private {
        blue_values: list(&p.blue_values),
        other_blues: list(&p.other_blues),
        family_blues: list(&p.family_blues),
        family_other_blues: list(&p.family_other_blues),
        std_hw: p.std_hw.map(|n| Blend::fixed(number(&n))),
        std_vw: p.std_vw.map(|n| Blend::fixed(number(&n))),
        stem_snap_h: list(&p.stem_snap_h),
        stem_snap_v: list(&p.stem_snap_v),
        blue_scale: zone(p.blue_scale),
        blue_shift: zone(p.blue_shift),
        blue_fuzz: zone(p.blue_fuzz),
        language_group: Some(number(&p.language_group) as i64),
    }
}

/// The `CFF2` contents of `glyphs` (in glyph order) for a font with `axis_count` axes, whose
/// masters (origin first) give the Private DICT; with hints when `hints` is given, and one Font
/// DICT per sub-font when `font_dicts` is given.
#[allow(clippy::too_many_arguments)]
pub fn cff2_font(
    axis_count: u16,
    glyphs: &[CubicSources],
    masters: &[MasterPrivate],
    units_per_em: u16,
    hints: Option<&HintContext<'_>>,
    font_dicts: Option<&FontDicts>,
    rounding: Cff2Rounding,
    warnings: &mut Vec<String>,
) -> Result<Cff2Font, CompileError> {
    let bad = |glyph: &str, e: String| CompileError::Glyph { glyph: glyph.to_string(), message: e };
    let mut store = Store::default();
    let master_locations: Vec<Vec<f64>> = masters.iter().map(|(l, _)| l.clone()).collect();
    let master_model = VariationModel::new(&master_locations, false).map_err(|e| bad("", e.to_string()))?;
    store.list(&master_model)?;
    let private = private(&master_model, masters, warnings)?;
    let privates: Vec<Cff2Private> = match font_dicts {
        Some(f) => f.subfonts.iter().map(|(_, own)| own.as_ref().map_or_else(|| private.clone(), fixed_private)).collect(),
        None => Vec::new(),
    };
    let several = privates.len() > 1;
    let mut fd_select = Vec::with_capacity(if several { glyphs.len() } else { 0 });
    let mut homeless = Vec::new();

    // Each glyph's deltas and hints on their own; the variation data lists them share are
    // numbered afterwards, in glyph order.
    let made = crate::parallel::per_glyph(
        glyphs,
        |g| g.glyph.as_str(),
        Models::default,
        |models, g, _| {
            let mut notes = Vec::new();
            let fd = font_dicts.map_or(0, |f| f.of(&g.glyph));
            let ops = source_ops(g)?;
            let shape = ops.first().map_or(&[][..], Vec::as_slice);
            if g.locations.len() < 2 {
                let values = flat(shape, rounding);
                let hints = match hints {
                    Some(ctx) => glyph_hints(ctx, g, fd, ops.get(..1).unwrap_or(&[]), None, &mut notes)?,
                    None => None,
                };
                return Ok((Cff2Glyph { name: g.glyph.clone(), vsindex: 0, path: blend_ops(shape, &values, &[]), hints }, notes));
            }
            if g.locations.len() != ops.len() {
                return Err(bad(
                    &g.glyph,
                    format!("it needs one source outline for each source location: it has {} for {}", ops.len(), g.locations.len()),
                ));
            }
            let model = models.get(&g.locations).map_err(|e| bad(&g.glyph, e))?;
            let values: Vec<Vec<f64>> = ops.iter().map(|o| flat(o, rounding)).collect();
            let deltas = model.deltas_with(&values, |v| rounding.delta(v)).map_err(|e| bad(&g.glyph, e.to_string()))?;
            let default = deltas.first().cloned().unwrap_or_default();
            let rest = deltas.get(1..).unwrap_or(&[]);
            let hints = match hints {
                Some(ctx) => glyph_hints(ctx, g, fd, &ops, Some(model), &mut notes)?,
                None => None,
            };
            Ok((Cff2Glyph { name: g.glyph.clone(), vsindex: 0, path: blend_ops(shape, &default, rest), hints }, notes))
        },
        &mut Vec::new(),
    )?;
    let mut models = Models::default();
    let mut out = Vec::with_capacity(made.len());
    for (g, (mut glyph, notes)) in glyphs.iter().zip(made) {
        crate::check_stop()?;
        if let Some(f) = font_dicts
            && f.listed(&g.glyph).is_none()
            && g.glyph != crate::order::NOTDEF
        {
            homeless.push(g.glyph.clone());
        }
        if several {
            fd_select.push(font_dicts.map_or(0, |f| f.of(&g.glyph)));
        }
        if g.locations.len() >= 2 {
            glyph.vsindex = store.list(models.get(&g.locations).map_err(|e| bad(&g.glyph, e))?)?;
        }
        push_unique(warnings, notes);
        out.push(glyph);
    }
    if !homeless.is_empty() {
        warnings.push(format!("{} belong to no sub-font, so they are written with sub-font 0", crate::cid::list(&homeless)));
    }
    // Font DICT 0 is the first sub-font's, which may have its own values.
    let mut privates = privates.into_iter();
    let private = privates.next().unwrap_or(private);
    let upm = f64::from(units_per_em);
    let font_matrix = (units_per_em != 1000 && units_per_em > 0).then(|| [1.0 / upm, 0.0, 0.0, 1.0 / upm, 0.0, 0.0]);
    Ok(Cff2Font {
        axis_count,
        regions: store.regions,
        region_lists: store.lists,
        glyphs: out,
        private,
        fd_privates: privates.collect(),
        fd_select,
        font_matrix,
        round_tolerance: rounding.writer_tolerance(),
        generic: false,
    })
}

/// The `CFF2` table of `font`, with a warning for each glyph written without its hints because a
/// stem's blend does not fit the operand stack.
pub fn write(font: &Cff2Font, warnings: &mut Vec<String>) -> Result<Cff2Built, CompileError> {
    let built = glyphcraft_cff::cff2::write_cff2(font).map_err(|e| CompileError::Table { table: "CFF2", message: e.to_string() })?;
    for name in &built.unhinted {
        warnings.push(format!(
            "glyph `{name}`: its PostScript hints vary over more regions than a CFF2 charstring can hold at once, so it was exported without hints"
        ));
    }
    Ok(built)
}

/// One glyph of already compiled CFF masters.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompiledSources {
    pub glyph: String,
    /// Normalized location of each master that draws the glyph; the first is the origin.
    pub locations: Vec<Vec<f64>>,
    /// Per master, the drawing steps of its charstring, the same kinds in each.
    pub ops: Vec<Vec<PathOp>>,
    /// Per master, the hints of its charstring.
    pub hints: Vec<Option<CharstringHints>>,
}

/// The `CFF2` contents of `glyphs` (in glyph order) merged from compiled CFF masters, as
/// fontTools' `varLib.cff` merges them: the charstrings' numbers blended (a master's fractional
/// coordinate is kept, rounded only within [`CFF2_ROUND_TOLERANCE`]), the hints merged where
/// every master has the same stems and masks (a glyph whose masters differ there is written
/// without hints, with one warning naming them), and the Private DICT of `privates` (the masters',
/// the origin first) blended.
pub fn cff2_from_compiled(
    axis_count: u16,
    glyphs: &[CompiledSources],
    privates: &[MasterPrivate],
    units_per_em: u16,
    warnings: &mut Vec<String>,
) -> Result<Cff2Font, CompileError> {
    let bad = |glyph: &str, e: String| CompileError::Glyph { glyph: glyph.to_string(), message: e };
    let mut store = Store::default();
    let master_locations: Vec<Vec<f64>> = privates.iter().map(|(l, _)| l.clone()).collect();
    let master_model = VariationModel::new(&master_locations, false).map_err(|e| bad("", e.to_string()))?;
    store.list(&master_model)?;
    let private = private(&master_model, privates, warnings)?;

    let mut models = Models::default();
    let mut unhinted = Vec::new();
    let mut out = Vec::with_capacity(glyphs.len());
    for g in glyphs {
        crate::check_stop()?;
        let shape = g.ops.first().map_or(&[][..], Vec::as_slice);
        let same =
            |o: &Vec<PathOp>| o.len() == shape.len() && o.iter().zip(shape).all(|(a, b)| std::mem::discriminant(a) == std::mem::discriminant(b));
        if g.ops.len() != g.locations.len() || !g.ops.iter().all(same) {
            return Err(bad(&g.glyph, "its masters do not draw the same segments, so it cannot vary in CFF2".into()));
        }
        let model = match g.locations.len() {
            0 | 1 => None,
            _ => Some(models.get(&g.locations).map_err(|e| bad(&g.glyph, e))?),
        };
        let values: Vec<Vec<f64>> = g.ops.iter().map(|o| flat(o, Cff2Rounding::Within(CFF2_ROUND_TOLERANCE))).collect();
        let (vsindex, default, rest) = match model {
            Some(m) => {
                let mut deltas = m.deltas_with(&values, round_tolerant).map_err(|e| bad(&g.glyph, e.to_string()))?.into_iter();
                (store.list(m)?, deltas.next().unwrap_or_default(), deltas.collect::<Vec<_>>())
            }
            None => (0, values.into_iter().next().unwrap_or_default(), Vec::new()),
        };
        let hints = match g.hints.iter().cloned().collect::<Option<Vec<CharstringHints>>>() {
            Some(list) if !list.is_empty() => match glyphcraft_cff::cff2::shared_hints(&list, crate::cff::ROUND_TOLERANCE) {
                Ok(shared) => {
                    let blend = |values: Vec<f64>| -> Result<Blend, CompileError> {
                        match model {
                            Some(m) => blend_with(m, &values, round_tolerant).map_err(|e| bad(&g.glyph, e)),
                            None => Ok(Blend::fixed(values.first().copied().unwrap_or(0.0))),
                        }
                    };
                    let hints = blended_hints(shared, blend)?;
                    (!hints.is_empty()).then_some(hints)
                }
                Err(_) => {
                    unhinted.push(g.glyph.clone());
                    None
                }
            },
            _ => {
                if g.hints.iter().any(Option::is_some) {
                    unhinted.push(g.glyph.clone());
                }
                None
            }
        };
        out.push(Cff2Glyph { name: g.glyph.clone(), vsindex, path: blend_ops(shape, &default, &rest), hints });
    }
    if !unhinted.is_empty() {
        warnings.push(format!("the masters hint these glyphs differently, so they are written without hints: {}", crate::cid::list(&unhinted)));
    }
    let upm = f64::from(units_per_em);
    let font_matrix = (units_per_em != 1000 && units_per_em > 0).then(|| [1.0 / upm, 0.0, 0.0, 1.0 / upm, 0.0, 0.0]);
    Ok(Cff2Font {
        axis_count,
        regions: store.regions,
        region_lists: store.lists,
        glyphs: out,
        private,
        fd_privates: Vec::new(),
        fd_select: Vec::new(),
        font_matrix,
        round_tolerance: CFF2_ROUND_TOLERANCE,
        generic: false,
    })
}

#[cfg(test)]
#[path = "cff2_tests.rs"]
mod tests;
