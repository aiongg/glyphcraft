//! PostScript hints at export: per glyph, manual hints when the hint-source layer has any,
//! resolved through node links in the master being built; else the autohinter, unless Autohint
//! is off, the glyph is in Disable autohinting for glyphs, or Export PostScript Hints is off
//! (`docs/plans/M10.md` § 3 › PostScript export).
//!
//! Manual hints:
//!
//! | Step | Rule |
//! |---|---|
//! | source layer | [`glyphcraft_hinting::ps::ps_hint_layer`]: the main master's layer (Get Hints From Master, else the first master), else the first other master's layer with hints; a special layer that replaces the master layer uses its own |
//! | edges | a node reference is read on the glyph's layer in the master being built, so hints follow the outline into every master; a number is used as it is |
//! | stems | made positive (lower edge first) and rounded as the charstring stores them; a top ghost written with width −20, a bottom ghost with −21; duplicates dropped; beyond [`MAX_STEM_HINTS`] the first are kept, with a warning; then a stem whose numbers a charstring cannot hold ([`writable_stems`]) left out with a warning |
//! | hint replacement | only when two stems of one direction overlap: masks are built along the outline (see [`masks`]) |
//! | components | a glyph without hints of its own takes those of its components, moved and scaled with them (in a variable font only when it has no intermediate layers); those of a turned, mirrored, slanted or smart component are left out |
//! | autohinting | skipped for a glyph whose hint-source layer, or one of whose components, has any PostScript hint, even when none of them can be written |
//! | flex | what the autohinter finds on the outline, also for a glyph with no stem hints, unless one of the glyph's masks falls between the two curves |
//!
//! The autohinter ([`autohinted`]) runs on the outline as the charstring draws it, against the
//! zones and stems of the Private dict being written ([`autohint_dict`]), with otfautohint's
//! defaults: what otfautohint gives on the unhinted font. Its stems, hint masks, counter masks
//! and flex are written as it gives them; a result the charstring cannot hold leaves the glyph
//! unhinted, with a warning.
//!
//! The autohinter takes the inside of counter-clockwise contours for ink. A glyph of an opened
//! compiled font whose outline runs clockwise ([`clockwise`]) is hinted with its contours turned
//! ([`turned`]), and its masks and flex are moved to the outline as it is exported ([`turn_back`]).
//! Where its masks go in the charstring follows otfautohint's charstring writer (AFDKO 5.0.1
//! `otfautohint/glyphData.py`, Apache-2.0, Copyright 2021 Adobe; see `NOTICE`).
//!
//! A hint whose node the built master's layer lacks takes the node's position on the layer the
//! hint is stored on, with a warning (guess on `hinting.ps.masters.transferByNodeLink`); one that
//! cannot be placed there either is left out. Rows:
//! `hinting.ps.export.*`, `hinting.ps.masters.*` (export), `export.autohintCff`,
//! `hinting.ps.export.autohintOption`, `hinting.ps.export.autohintParameter`.

use glyphcraft_autohint::{ElementPos, FdDict, GlyphHints, HintInput, HintMask, Options, StemSet, Zone, ZoneSet, hint_glyph};
use glyphcraft_cff::{CharstringHints, MAX_STEM_HINTS, Number, PrivateDict, writable_stems};
pub use glyphcraft_cff::{Mask, PathOp, StemHint};
use glyphcraft_geom::Shape as _;
use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_hinting::ps::ps_hint_layer;
use glyphcraft_hinting::{HintSettings, PsHintKind, ps_hints};
use glyphcraft_model::{Font, Layer, MAX_COMPONENT_DEPTH, ResolvedGlyph, Shape, SourceFormat, Target};
use glyphcraft_pathops::{TIME_LIMIT, run_with_time_limit};

use crate::cff::ROUND_TOLERANCE;
use crate::{CompileError, ot_round};

/// How far a node may lie from a stem edge and still count as on it, in font units: charstring
/// coordinates are rounded to whole units.
const EDGE_TOLERANCE: f64 = 0.5;
/// How much the total area of a glyph's contours may change when overlaps are removed, in square
/// font units, before the glyph counts as overlapping (the union's intersection points are not
/// on any grid).
const OVERLAP_AREA_TOLERANCE: f64 = 1.0;

/// The zones and stems of the Private dict `private` in the autohinter's validated form, read
/// as otfautohint reads them from a compiled font (StemSnap first, then StdHW/StdVW). Identical
/// zones are merged first: the Private dict keeps the duplicates the source has, which the
/// autohinter would reject as overlapping. Zones or stems the autohinter cannot use leave it
/// running without them, with a warning; `None` (with a warning) only when even that fails. `em` is
/// the font's units per em, the stem width of a direction without standard stems.
pub fn autohint_dict(private: &PrivateDict, em: f64, name: &str, warnings: &mut Vec<String>) -> Option<FdDict> {
    let value = |n: &Number| match *n {
        Number::Int(i) => i as f64,
        Number::Real(r) => r,
    };
    let zones = |list: &[Number]| -> Vec<Zone> {
        let mut out: Vec<Zone> = Vec::new();
        for [a, b] in list.as_chunks::<2>().0 {
            let zone = Zone { bottom: value(a), top: value(b), is_bottom: false, name: String::new() };
            if !out.iter().any(|z| z.bottom == zone.bottom && z.top == zone.top) {
                out.push(zone);
            }
        }
        out
    };
    let set = ZoneSet {
        blue_values: zones(&private.blue_values),
        other_blues: zones(&private.other_blues),
        family_blues: zones(&private.family_blues),
        family_other_blues: zones(&private.family_other_blues),
        blue_fuzz: value(&private.blue_fuzz),
    };
    let stems = |snap: &[Number], std: Option<&Number>| -> Vec<f64> {
        if snap.is_empty() { std.map(value).into_iter().collect() } else { snap.iter().map(value).collect() }
    };
    let stems = StemSet { h: stems(&private.stem_snap_h, private.std_hw.as_ref()), v: stems(&private.stem_snap_v, private.std_vw.as_ref()) };
    let first = match FdDict::new(name, &set, &stems, None) {
        Ok(d) => return Some(d),
        Err(e) => e,
    };
    // As otfautohint's allowNoBlues: missing zones or stems replaced by inactive ones, then the
    // zones left out, then the stems too.
    let fallbacks = [(&set, &stems), (&ZoneSet::default(), &stems), (&ZoneSet::default(), &StemSet::default())];
    for (zones, stems) in fallbacks {
        if let Ok(d) = FdDict::new(name, zones, stems, Some(em)) {
            warnings.push(format!("PostScript autohinting: {first}; the glyphs were autohinted without what cannot be used"));
            return Some(d);
        }
    }
    warnings.push(format!("PostScript autohinting is not possible: {first}"));
    None
}

/// The autohinter's zones and stems for master `master` of `font`: those of the Private dict an
/// export of the master writes ([`autohint_dict`]). Warnings go to `warnings`; the error says why
/// the master's settings cannot be read.
pub fn master_autohint_dict(font: &Font, master: &str, warnings: &mut Vec<String>) -> Result<Option<FdDict>, String> {
    let resolved = font.resolve(&Target::Master(master.to_string())).map_err(|e| e.to_string())?;
    let settings = HintSettings::for_master(font, master).map_err(|e| e.to_string())?;
    let private = crate::cff::private_dict(&resolved, Some(&settings), warnings);
    Ok(autohint_dict(&private, f64::from(font.units_per_em), master, warnings))
}

/// The autohinter's options for an export: otfautohint's defaults with what the PostScript
/// Autohint parameters of `settings` change.
pub fn export_options(settings: &HintSettings) -> Options {
    let defaults = Options::default();
    Options { no_flex: settings.ps_autohint_no_flex, max_segments: settings.ps_autohint_max_segments.unwrap_or(defaults.max_segments), ..defaults }
}

/// The charstring hints of `glyph`, whose outline as prepared for CFF is `path`, or `None` for
/// an unhinted charstring. `font` is the source the glyph was resolved from and `settings` the
/// hint settings of the master or instance being built; `dict` is the autohinter's zones and
/// stems, and `autohint` says whether autohinting is on. With a `dict`, a glyph gets the flex the
/// autohinter finds on its outline: a hand-hinted one where no mask of its own falls inside it,
/// and one that is not hinted as flex alone. `options` come from [`export_options`]; with
/// PostScript Autohint All a glyph that is autohinted loses its hand hints. `whole`: the coordinates are written in whole units,
/// so an autohinted `path` is rewritten as the charstring draws it, unless the writer would join
/// lines of the result ([`writes_back`]); otherwise it stays as it is and the hints, still in whole
/// units, are placed on its steps. Warnings go to `warnings`.
#[allow(clippy::too_many_arguments)]
pub fn glyph_hints(
    font: &Font,
    settings: &HintSettings,
    glyph: &ResolvedGlyph,
    path: &mut Vec<PathOp>,
    whole: bool,
    dict: Option<&FdDict>,
    autohint: bool,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Result<Option<CharstringHints>, CompileError> {
    if !settings.export_ps_hints {
        return Ok(None);
    }
    let autohinting = autohint && !settings.disable_autohint_glyphs.contains(&glyph.name);
    let replace = settings.ps_autohint_all && autohinting && dict.is_some();
    let manual = if replace { None } else { manual_hints(font, settings, &glyph.name, path, true, warnings) };
    if let Some(mut manual) = manual {
        // Hand hints none of which can be written: no autohinting, only flex.
        if manual.is_empty() {
            return Ok(dict.and_then(|dict| flex_alone(font, &glyph.name, path, whole, dict, options)));
        }
        if let Some(dict) = dict {
            let turn = clockwise(font, path) == Some(true);
            let found = autohinted_turned(&glyph.name, path, turn, dict, options, &mut Vec::new()).map(|h| h.flex).unwrap_or_default();
            manual.flex = found.into_iter().filter(|f| !manual.masks.iter().any(|(op, _)| *op == f + 1)).collect();
            if manual.validate(&glyph.name, path).is_err() {
                manual.flex.clear();
            }
        }
        return Ok(Some(manual));
    }
    let Some(dict) = dict else { return Ok(None) };
    if !autohinting {
        return Ok(flex_alone(font, &glyph.name, path, whole, dict, options));
    }
    let (drawn, starts) = charstring_path_mapped(path);
    let turn = clockwise(font, &drawn) == Some(true);
    let mut hints = autohinted_turned(&glyph.name, &drawn, turn, dict, options, warnings);
    if let Some(found) = &mut hints {
        if whole && writes_back(&drawn) {
            *path = drawn;
        } else {
            place_on_steps(found, &starts, path);
        }
    }
    Ok(hints)
}

/// Moves the masks and the flex of `hints`, made for the path [`charstring_path_mapped`] draws
/// `path` as (`starts`), to the steps of `path`: a mask before the first step the drawn step it
/// names was made from, and a flex to its two curves, left out when they are not two steps in a
/// row there or a mask falls between them.
fn place_on_steps(hints: &mut CharstringHints, starts: &[usize], path: &[PathOp]) {
    for (op, _) in &mut hints.masks {
        *op = if *op == 0 { 0 } else { starts.get(*op).copied().unwrap_or(path.len()) };
    }
    hints.masks.retain(|(op, _)| *op < path.len().max(1));
    let curve = |i: usize| matches!(path.get(i), Some(PathOp::CurveTo(..)));
    let flex = std::mem::take(&mut hints.flex);
    hints.flex = flex
        .into_iter()
        .filter_map(|f| {
            let (first, second) = (*starts.get(f)?, *starts.get(f.checked_add(1)?)?);
            (second == first.checked_add(1)? && curve(first) && curve(second)).then_some(first)
        })
        .filter(|f| !hints.masks.iter().any(|(op, _)| *op == f + 1))
        .collect();
}

/// The flex of a glyph that gets no stem hints; `None`, with no warning, when there is none. With
/// `whole` coordinates and any flex, `path` is rewritten as the charstring draws it, unless the
/// writer would join lines of the result ([`writes_back`]). `font` is the
/// source the glyph comes from.
fn flex_alone(font: &Font, name: &str, path: &mut Vec<PathOp>, whole: bool, dict: &FdDict, options: &Options) -> Option<CharstringHints> {
    // Flex is two curves in a row: most glyphs need no run of the autohinter.
    if options.no_flex || !path.windows(2).any(|pair| matches!(pair, [PathOp::CurveTo(..), PathOp::CurveTo(..)])) {
        return None;
    }
    let (drawn, steps) = charstring_path_mapped(path);
    let other_way = (clockwise(font, &drawn) == Some(true)).then(|| turned(&drawn));
    let hinted = other_way.as_ref().map_or(drawn.as_slice(), |(path, _)| path.as_slice());
    let (contours, starts) = contours(hinted);
    let found = hint_glyph(&HintInput { name, contours: &contours, without_overlap: None, dict, options }).ok()?;
    let mut hints = CharstringHints { flex: charstring_hints(&found, &starts, hinted.len()).flex, ..CharstringHints::default() };
    if let Some((_, from)) = &other_way {
        turn_back(&mut hints, &drawn, from);
    }
    let whole = whole && writes_back(&drawn);
    let drawn = if whole {
        drawn
    } else {
        place_on_steps(&mut hints, &steps, path);
        std::mem::take(path)
    };
    let usable = !hints.flex.is_empty() && hints.validate(name, &drawn).is_ok();
    if usable || !whole {
        *path = drawn;
    }
    usable.then_some(hints)
}

/// `path` as the charstring draws it, which is what the autohinter must see to hint as the
/// reference does on a compiled font: coordinates rounded as the encoder rounds them, then the
/// steps the specialiser removes (`glyphcraft_cff`'s pass 3): a curve whose first and last
/// handles lie on its ends becomes a line, a zero-length line goes, and a horizontal (or
/// vertical) step right after a line of the same direction is joined to it. Successive movetos keep the last.
pub fn charstring_path(path: &[PathOp]) -> Vec<PathOp> {
    charstring_path_mapped(path).0
}

/// Whether the charstring writer draws `drawn`, a path [`charstring_path`] made, step for step. It
/// does not when a curve that became a line stands before a line of the same direction: the writer
/// joins two lines, but not a line to a curve it turns into one, so only the path `drawn` was made
/// from is written as `drawn`.
fn writes_back(drawn: &[PathOp]) -> bool {
    charstring_path(drawn) == drawn
}

/// [`charstring_path`], with, per step of the result, the index in `path` of the first step it
/// was made from (a dropped step counts with the step after it).
pub fn charstring_path_mapped(path: &[PathOp]) -> (Vec<PathOp>, Vec<usize>) {
    let r = |(x, y): (f64, f64)| (ot_round(x), ot_round(y));
    let mut out: Vec<PathOp> = Vec::with_capacity(path.len());
    let mut starts: Vec<usize> = Vec::with_capacity(path.len());
    // The first step of `path` not yet part of a step of `out`.
    let mut pending = 0usize;
    let mut current = (0.0, 0.0);
    // The direction of the last line drawn, when the step before this one was that line.
    let mut last_line: Option<bool> = None;
    for (i, op) in path.iter().enumerate() {
        let step = match *op {
            PathOp::MoveTo(p) => {
                let p = r(p);
                if let Some(PathOp::MoveTo(prev)) = out.last_mut() {
                    *prev = p;
                } else {
                    out.push(PathOp::MoveTo(p));
                    starts.push(pending);
                }
                pending = i + 1;
                current = p;
                last_line = None;
                continue;
            }
            PathOp::LineTo(p) => PathOp::LineTo(r(p)),
            PathOp::CurveTo(a, b, p) => {
                let (a, b, p) = (r(a), r(b), r(p));
                if a == current && b == p { PathOp::LineTo(p) } else { PathOp::CurveTo(a, b, p) }
            }
        };
        let was_line = matches!(op, PathOp::LineTo(_));
        let PathOp::LineTo(p) = step else {
            out.push(step);
            starts.push(pending);
            pending = i + 1;
            current = end(&step);
            last_line = None;
            continue;
        };
        if p == current {
            // Dropped; the line before it is no longer right before the next step.
            last_line = None;
            continue;
        }
        let horizontal = p.1 == current.1;
        let axis = (horizontal || p.0 == current.0).then_some(horizontal);
        match (axis, last_line, out.last_mut()) {
            (Some(h), Some(prev), Some(PathOp::LineTo(prev_end))) if h == prev => *prev_end = p,
            _ => {
                out.push(PathOp::LineTo(p));
                starts.push(pending);
            }
        }
        pending = i + 1;
        current = p;
        last_line = if was_line { axis } else { None };
    }
    (out, starts)
}

fn end(op: &PathOp) -> (f64, f64) {
    match *op {
        PathOp::MoveTo(p) | PathOp::LineTo(p) | PathOp::CurveTo(_, _, p) => p,
    }
}

/// Whether the outline `path` of a glyph of `font` is hinted with its contours turned: `font` was
/// opened from a compiled font, which may have them the wrong way round, and the signed areas of
/// the contours add up to less than nothing. The space between two
/// such edges is a counter to the autohinter, not a stem. `None` for such a font's outline that
/// covers no area, which leaves the decision to the glyph's next master: the masters of a glyph
/// are turned together or not at all, so that their contours keep matching.
pub fn clockwise(font: &Font, path: &[PathOp]) -> Option<bool> {
    if font.source.format != SourceFormat::Binary {
        return Some(false);
    }
    let area: f64 = contours(path).0.iter().map(|c| c.area()).sum();
    (area != 0.0).then_some(area < 0.0)
}

/// `path` with each contour drawn the other way round, starting at its last point, and, per step
/// of the result, the step of `path` it draws. The contours keep their order and their movetos
/// their places; turned twice, a path is itself again.
pub fn turned(path: &[PathOp]) -> (Vec<PathOp>, Vec<usize>) {
    let (mut out, mut from) = (Vec::with_capacity(path.len()), Vec::with_capacity(path.len()));
    let mut at = 0usize;
    while let Some(first) = path.get(at) {
        let drawn = path.iter().skip(at + 1).take_while(|op| !matches!(op, PathOp::MoveTo(_))).count();
        let steps = path.get(at..=at + drawn).unwrap_or_default();
        out.push(PathOp::MoveTo(end(steps.last().unwrap_or(first))));
        from.push(at);
        for (i, pair) in steps.windows(2).enumerate().rev() {
            let [before, step] = pair else { continue };
            out.push(match *step {
                PathOp::CurveTo(a, b, _) => PathOp::CurveTo(b, a, end(before)),
                PathOp::MoveTo(_) | PathOp::LineTo(_) => PathOp::LineTo(end(before)),
            });
            from.push(at + i + 1);
        }
        at += drawn + 1;
    }
    (out, from)
}

/// Moves the masks and the flex of `hints`, made for a path [`turned`] from `path` (`from`), to the
/// steps of `path`. Every step is drawn under the mask it had, so a mask starts where that
/// changes along `path`, and a contour's moveto takes the mask of the step after it. A flex names the
/// first of its two curves, which is the second one of the turned path.
pub fn turn_back(hints: &mut CharstringHints, path: &[PathOp], from: &[usize]) {
    let masks = std::mem::take(&mut hints.masks);
    if !masks.is_empty() {
        // Per step of `path`, the mask in force there, as an index in `masks`.
        let mut under = vec![0usize; from.len()];
        let mut current = 0usize;
        for (i, &step) in from.iter().enumerate() {
            while masks.get(current + 1).is_some_and(|(op, _)| *op <= i) {
                current += 1;
            }
            if let Some(slot) = under.get_mut(step) {
                *slot = current;
            }
        }
        let is_move = |i: usize| matches!(path.get(i), None | Some(PathOp::MoveTo(_)));
        for (step, own) in under.iter().enumerate() {
            let at = match is_move(step) {
                // Nothing is drawn from here.
                true if is_move(step + 1) => continue,
                true => under.get(step + 1).unwrap_or(own),
                false => own,
            };
            let Some((_, mask)) = masks.get(*at) else { continue };
            if hints.masks.last().is_none_or(|(_, last)| last != mask) {
                // The first mask applies from the start.
                let op = if hints.masks.is_empty() { 0 } else { step };
                hints.masks.push((op, mask.clone()));
            }
        }
    }
    hints.flex = hints.flex.iter().filter_map(|f| from.get(f.checked_add(1)?).copied()).collect();
    hints.flex.sort_unstable();
}

/// [`autohinted`], with the contours of `path` turned for the autohinter when `turn` says so
/// ([`clockwise`]). The hints are those of `path` as it is.
fn autohinted_turned(
    name: &str,
    path: &[PathOp],
    turn: bool,
    dict: &FdDict,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Option<CharstringHints> {
    if !turn {
        return autohinted(name, path, dict, options, warnings);
    }
    let (other_way, from) = turned(path);
    let mut hints = autohinted(name, &other_way, dict, options, warnings)?;
    turn_back(&mut hints, path, &from);
    Some(hints)
}

/// [`autohinted`] on `path` as the static charstring draws it ([`charstring_path_mapped`]), with
/// each mask moved before the first step of `path` that the drawn step it names was made from, so
/// that it names a step of `path`. `turn`: the contours are turned for the autohinter
/// ([`clockwise`]). Flex is left out: it names curves of the drawn path.
pub fn autohinted_on_steps(
    name: &str,
    path: &[PathOp],
    turn: bool,
    dict: &FdDict,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Option<CharstringHints> {
    let (drawn, starts) = charstring_path_mapped(path);
    let mut hints = autohinted_turned(name, &drawn, turn, dict, options, warnings)?;
    hints.flex.clear();
    place_on_steps(&mut hints, &starts, path);
    Some(hints)
}

/// The autohinter's hints for the outline `path` of glyph `name`, as charstring hints, or `None`
/// (with a warning when the autohinter failed or its result cannot be written).
///
/// A glyph that `options` select for overlap handling (`overlap_forcing`, else `overlap_list`;
/// a single outline is never hinted in several masters) is hinted against its contours with
/// their overlaps removed ([`overlap_free`]), as otfautohint does, and the hints are written for
/// `path` as it is. A glyph whose overlaps cannot be removed is hinted on its own outline, with a
/// warning.
pub fn autohinted(name: &str, path: &[PathOp], dict: &FdDict, options: &Options, warnings: &mut Vec<String>) -> Option<CharstringHints> {
    autohinted_reporting(name, path, dict, options, warnings, &mut Vec::new()).map(|h| h.hints)
}

/// The autohinter's result for one outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Autohinted {
    pub hints: CharstringHints,
    /// The outline `hints` belong to, when the autohinter changed it (`reorder_contours` and
    /// `allow_changes`: contours reordered, straight curves made lines); `None` when they belong to the outline given.
    pub path: Option<Vec<PathOp>>,
}

/// [`autohinted`], with the autohinter's near-miss reports ([`glyphcraft_autohint::GlyphHints::info`])
/// appended to `info`, also when the glyph gets no hints, and with the outline the hints belong
/// to ([`Autohinted::path`]).
pub fn autohinted_reporting(
    name: &str,
    path: &[PathOp],
    dict: &FdDict,
    options: &Options,
    warnings: &mut Vec<String>,
    info: &mut Vec<String>,
) -> Option<Autohinted> {
    let (contours, starts) = contours(path);
    let wanted = options.overlap_forcing.unwrap_or_else(|| options.overlap_list.contains(name));
    let free = if wanted {
        overlap_free(&contours).unwrap_or_else(|e| {
            warnings.push(format!("glyph `{name}`: hinted with its overlaps, which could not be removed: {e}"));
            None
        })
    } else {
        None
    };
    let input = HintInput { name, contours: &contours, without_overlap: free.as_deref(), dict, options };
    let hints = match hint_glyph(&input) {
        Ok(h) => h,
        Err(e) => {
            warnings.push(format!("glyph `{name}`: the PostScript autohinter failed ({e}); it was exported without hints"));
            return None;
        }
    };
    info.extend(hints.info.iter().cloned());
    if hints.is_empty() {
        return None;
    }
    let changed = changed_outline(path, &starts, &hints.order, &hints.lines);
    let (path, starts) = match &changed {
        Some((path, starts)) => (path.as_slice(), starts.as_slice()),
        None => (path, starts.as_slice()),
    };
    let out = charstring_hints(&hints, starts, path.len());
    let only = |s: &[StemHint]| writable_stems(s, ROUND_TOLERANCE).into_iter().all(|ok| ok);
    if let Err(e) = out.validate(name, path).map_err(|e| e.to_string()).and_then(|()| {
        if only(&out.h_stems) && only(&out.v_stems) { Ok(()) } else { Err("a stem lies beyond the numbers a charstring can hold".into()) }
    }) {
        warnings.push(format!("glyph `{name}`: the PostScript autohinter's hints cannot be written ({e}); it was exported without hints"));
        return None;
    }
    Some(Autohinted { hints: out, path: changed.map(|(path, _)| path) })
}

/// `path`, whose contours start at `starts`, with its contours in `order` (contour `i` of the
/// result is contour `order[i]`; empty keeps the order) and the curves at `lines` (positions in
/// the result) drawn as lines, with the new contour starts. `None` when nothing changes.
fn changed_outline(path: &[PathOp], starts: &[usize], order: &[usize], lines: &[ElementPos]) -> Option<(Vec<PathOp>, Vec<usize>)> {
    let reorder = !order.is_empty() && order.len() == starts.len();
    if !reorder && lines.is_empty() {
        return None;
    }
    let mut out = path.get(..starts.first().copied().unwrap_or(0)).unwrap_or_default().to_vec();
    let mut new_starts = Vec::with_capacity(starts.len());
    for i in 0..starts.len() {
        let from = if reorder { order.get(i).copied().unwrap_or(i) } else { i };
        let Some(&start) = starts.get(from) else { continue };
        let end = starts.get(from + 1).copied().unwrap_or(path.len());
        new_starts.push(out.len());
        out.extend_from_slice(path.get(start..end).unwrap_or_default());
    }
    for pos in lines {
        let Some(&start) = new_starts.get(pos.subpath) else { continue };
        let end = new_starts.get(pos.subpath + 1).copied().unwrap_or(out.len());
        let at = start.saturating_add(1).saturating_add(pos.element);
        if let Some(op) = out.get_mut(at).filter(|_| at < end)
            && let PathOp::CurveTo(_, _, p) = *op
        {
            *op = PathOp::LineTo(p);
        }
    }
    (out != path).then_some((out, new_starts))
}

/// `contours` with their overlaps removed (`glyphcraft_pathops::union`), the outline the
/// autohinter's overlap handling hints against; `None` when removing them changes neither the
/// number of contours nor the area they cover (a counter running against its outer contour is
/// kept by the union). An error when removal fails or takes longer than [`TIME_LIMIT`].
pub fn overlap_free(contours: &[BezPath]) -> Result<Option<Vec<BezPath>>, String> {
    if contours.is_empty() {
        return Ok(None);
    }
    let input = contours.to_vec();
    let free = match run_with_time_limit(TIME_LIMIT, move || glyphcraft_pathops::union(&input)) {
        Ok(Ok(free)) => free,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(e) => return Err(e.to_string()),
    };
    let total = |paths: &[BezPath]| paths.iter().map(|p| p.area().abs()).filter(|a| a.is_finite()).sum::<f64>();
    let changed = contours.len() != free.len() || (total(contours) - total(free.as_slice())).abs() > OVERLAP_AREA_TOLERANCE;
    Ok(changed.then_some(free))
}

/// The outlines without overlaps ([`overlap_free`]) of the masters of glyph `name` that are hinted
/// together, one entry per master, `None` where the outline has no overlap. The masters share one
/// set of stems, so when the overlaps of one cannot be removed every entry is `None`, with a
/// warning: all of them are hinted as drawn.
pub fn overlap_free_masters(name: &str, masters: &[&[BezPath]], warnings: &mut Vec<String>) -> Vec<Option<Vec<BezPath>>> {
    in_every_master(name, masters, overlap_free, warnings)
}

/// [`overlap_free_masters`], with `remove` taking the overlaps out of one master's contours.
fn in_every_master(
    name: &str,
    masters: &[&[BezPath]],
    remove: impl Fn(&[BezPath]) -> Result<Option<Vec<BezPath>>, String>,
    warnings: &mut Vec<String>,
) -> Vec<Option<Vec<BezPath>>> {
    let mut out = Vec::with_capacity(masters.len());
    for (i, contours) in masters.iter().enumerate() {
        match remove(contours) {
            Ok(free) => out.push(free),
            Err(e) => {
                warnings.push(format!("glyph `{name}`: hinted with its overlaps, which could not be removed in master {i}: {e}"));
                return vec![None; masters.len()];
            }
        }
    }
    out
}

/// The closed contours `path` draws, as the autohinter reads a charstring, and the index in
/// `path` of each contour's moveto. A moveto with nothing drawn after it starts no contour.
pub fn contours(path: &[PathOp]) -> (Vec<BezPath>, Vec<usize>) {
    let (mut out, mut starts) = (Vec::new(), Vec::new());
    let mut current: Vec<PathEl> = Vec::new();
    let mut at = 0;
    let mut finish = |current: &mut Vec<PathEl>, at: usize| {
        if current.len() > 1 {
            current.push(PathEl::ClosePath);
            out.push(BezPath::from_vec(std::mem::take(current)));
            starts.push(at);
        }
        current.clear();
    };
    let pt = |(x, y): (f64, f64)| Point::new(x, y);
    for (i, op) in path.iter().enumerate() {
        match *op {
            PathOp::MoveTo(p) => {
                finish(&mut current, at);
                current.push(PathEl::MoveTo(pt(p)));
                at = i;
            }
            PathOp::LineTo(p) => current.push(PathEl::LineTo(pt(p))),
            PathOp::CurveTo(a, b, p) => current.push(PathEl::CurveTo(pt(a), pt(b), pt(p))),
        }
    }
    finish(&mut current, at);
    (out, starts)
}

/// The autohinter's result as charstring hints for a path of `ops` operations whose contours
/// start at `starts`. An element names the operation after its contour's moveto; a mask on a
/// contour's implicit closing line goes before that contour's own moveto (the hinter walks each
/// contour from its closing line), after the start mask for the first contour. The mask on the
/// second curve of a flex is dropped, as the reference does.
pub fn charstring_hints(hints: &GlyphHints, starts: &[usize], ops: usize) -> CharstringHints {
    let stem = |s: &glyphcraft_autohint::Stem| StemHint { edge: s.lb, width: s.rt - s.lb };
    let mask = |m: &HintMask| Mask { h: m.h.clone(), v: m.v.clone() };
    let op_of = |pos: &ElementPos| -> Option<usize> {
        let start = *starts.get(pos.subpath)?;
        let end = starts.get(pos.subpath + 1).copied().unwrap_or(ops);
        let op = start.checked_add(1)?.checked_add(pos.element)?;
        if op < end { Some(op) } else { Some(start) }
    };
    let mut out = CharstringHints {
        h_stems: hints.h.iter().map(stem).collect(),
        v_stems: hints.v.iter().map(stem).collect(),
        counters: hints.counters.iter().map(mask).collect(),
        flex: hints.flex.iter().filter_map(op_of).collect(),
        masks: Vec::new(),
    };
    if !hints.masks.is_empty() || hints.start_mask.is_some() {
        let all = Mask { h: vec![true; out.h_stems.len()], v: vec![true; out.v_stems.len()] };
        out.masks.push((0, hints.start_mask.as_ref().map(mask).unwrap_or(all)));
        let mut placed: Vec<(usize, Mask)> = hints
            .masks
            .iter()
            .filter_map(|(pos, m)| op_of(pos).map(|op| (op, mask(m))))
            .filter(|(op, _)| !out.flex.iter().any(|f| f + 1 == *op))
            .collect();
        placed.sort_by_key(|(op, _)| *op);
        for (op, m) in placed {
            match out.masks.last_mut() {
                Some((last, slot)) if *last == op => *slot = m,
                _ => out.masks.push((op, m)),
            }
        }
    }
    out
}

/// The glyph's manual hints resolved in the master being built, or `None` when its hint-source
/// layer has none and neither has any of its components (the autohinter may then hint it).
/// `components`: whether the hints of its components count.
pub fn manual_hints(
    font: &Font,
    settings: &HintSettings,
    name: &str,
    path: &[PathOp],
    components: bool,
    warnings: &mut Vec<String>,
) -> Option<CharstringHints> {
    let glyph = font.glyph(name)?;
    let built = glyph.layer(&settings.master)?;
    match ps_hint_layer(font, glyph, settings, built) {
        Some(source) => hints_on_layer(name, source, built, path, warnings),
        None if components => component_hints(font, settings, name, built, path, warnings),
        None => None,
    }
}

/// The manual hints of glyph `name` resolved on its intermediate layer `layer_id` (in a
/// variable font): the layer's own hints, else those the master of `settings` uses, through
/// node links. `None` when neither has any.
pub fn intermediate_manual_hints(
    font: &Font,
    settings: &HintSettings,
    name: &str,
    layer_id: &str,
    path: &[PathOp],
    warnings: &mut Vec<String>,
) -> Option<CharstringHints> {
    let glyph = font.glyph(name)?;
    let built = glyph.layers.iter().find(|l| l.id == layer_id)?;
    let source = match ps_hint_layer(font, glyph, settings, built) {
        Some(own) => own,
        None => ps_hint_layer(font, glyph, settings, glyph.layer(&settings.master)?)?,
    };
    hints_on_layer(name, source, built, path, warnings)
}

/// Stems by direction, each with the index of the hint it comes from, for warnings.
#[derive(Default)]
struct Stems {
    h: Vec<(usize, StemHint)>,
    v: Vec<(usize, StemHint)>,
}

/// Where a component puts the hints of its glyph: scales above 0 and offsets, no turning and no slanting.
#[derive(Clone, Copy)]
struct HintPlace {
    x: (f64, f64),
    y: (f64, f64),
}

impl HintPlace {
    const AS_DRAWN: Self = Self { x: (1.0, 0.0), y: (1.0, 0.0) };

    /// This place with the component of `transform` inside it. `None` when an edge would not stay level or upright, or would
    /// change sides.
    fn inside(self, transform: glyphcraft_geom::Affine) -> Option<Self> {
        let [xx, yx, xy, yy, dx, dy] = transform.as_coeffs();
        let straight = yx.abs() < 1e-9 && xy.abs() < 1e-9 && xx > 0.0 && yy > 0.0 && [xx, yy, dx, dy].iter().all(|n| n.is_finite());
        straight.then(|| Self { x: (self.x.0 * xx, self.x.0 * dx + self.x.1), y: (self.y.0 * yy, self.y.0 * dy + self.y.1) })
    }
}

/// Most components looked at for the hints of one glyph, those inside components included.
const MAX_HINTED_COMPONENTS: usize = 256;

/// The manual hints of the components of `built`, the layer of glyph `name` in the master being built, where they stand in it.
/// `None` when no component has any. The hints of a component that is turned, mirrored, slanted or smart are left out.
fn component_hints(
    font: &Font,
    settings: &HintSettings,
    name: &str,
    built: &Layer,
    path: &[PathOp],
    warnings: &mut Vec<String>,
) -> Option<CharstringHints> {
    let mut stems = Stems::default();
    let mut found = false;
    let mut left = MAX_HINTED_COMPONENTS;
    let mut open = vec![(built, HintPlace::AS_DRAWN, 0usize)];
    while let Some((layer, place, depth)) = open.pop() {
        for shape in &layer.shapes {
            let Shape::Component(c) = shape else { continue };
            let Some(rest) = left.checked_sub(1) else { break };
            left = rest;
            // Drawn from other values or another layer than the master's: the hints would not lie on its edges.
            if !c.info.smart_values.is_empty() || c.info.master_id.is_some() {
                continue;
            }
            let Some(place) = place.inside(c.affine()) else { continue };
            let Some((base, layer)) = font.glyph(&c.glyph).and_then(|g| Some((g, g.layer(&settings.master)?))) else { continue };
            if let Some(source) = ps_hint_layer(font, base, settings, layer) {
                // Its own export names what is wrong with its hints.
                found |= read_stems(&c.glyph, source, layer, place, &mut stems, &mut Vec::new());
            } else if depth < MAX_COMPONENT_DEPTH {
                open.push((layer, place, depth + 1));
            }
        }
    }
    found.then(|| written_hints(name, stems, path, warnings))
}

/// The PostScript hints of `source` with their node references read on `built`, where the outline has
/// the nodes.
fn hints_on_layer(name: &str, source: &Layer, built: &Layer, path: &[PathOp], warnings: &mut Vec<String>) -> Option<CharstringHints> {
    let mut stems = Stems::default();
    if !read_stems(name, source, built, HintPlace::AS_DRAWN, &mut stems, warnings) {
        return Some(CharstringHints::default());
    }
    Some(written_hints(name, stems, path, warnings))
}

/// Adds the hints of `source`, read on `built` and put at `place`, to `stems`; `false` when they cannot be read.
fn read_stems(name: &str, source: &Layer, built: &Layer, place: HintPlace, stems: &mut Stems, warnings: &mut Vec<String>) -> bool {
    let listed = glyphcraft_hinting::listed_like(source, built);
    let (source, built) = (listed.resolved(), built.resolved());
    let (source, built) = (&*source, &*built);
    let hints = match ps_hints(source) {
        Ok(h) => h,
        Err(e) => {
            warnings.push(format!("glyph `{name}`: its PostScript hints cannot be read ({e}); it was exported without hints"));
            return false;
        }
    };
    for (index, hint) in hints {
        let (a, b) = match hint.edges(built) {
            Ok(e) => e,
            Err(e) => match hint.edges(source) {
                Ok(fallback) => {
                    warnings.push(format!("glyph `{name}`: PostScript hint {index} took its position from the layer it is stored on: {e}"));
                    fallback
                }
                Err(e) => {
                    warnings.push(format!("glyph `{name}`: PostScript hint {index} was left out: {e}"));
                    continue;
                }
            },
        };
        let (scale, offset) = if hint.horizontal { place.y } else { place.x };
        let (a, b) = (a * scale + offset, b * scale + offset);
        // Rounded as the encoder writes it, so duplicates and the overlaps that decide the masks
        // are those of the charstring.
        let stem = match hint.kind {
            PsHintKind::Stem => StemHint::between(a, b),
            PsHintKind::GhostTop => StemHint::top_ghost(a),
            PsHintKind::GhostBottom => StemHint::bottom_ghost(a),
        }
        .normalised(ROUND_TOLERANCE);
        let list = if hint.horizontal { &mut stems.h } else { &mut stems.v };
        if !list.iter().any(|(_, s)| *s == stem) {
            list.push((index, stem));
        }
    }
    true
}

/// `stems` as the charstring of glyph `name` holds them, with masks along `path`.
fn written_hints(name: &str, stems: Stems, path: &[PathOp], warnings: &mut Vec<String>) -> CharstringHints {
    let Stems { mut h, mut v } = stems;
    // Truncated first: leaving stems out changes the offsets the stems after them are written at,
    // so the stems written are the ones checked.
    let total = h.len() + v.len();
    if total > MAX_STEM_HINTS {
        warnings
            .push(format!("glyph `{name}`: {total} PostScript stem hints, more than the {MAX_STEM_HINTS} a charstring holds; the first were kept"));
        h.truncate(MAX_STEM_HINTS);
        v.truncate(MAX_STEM_HINTS - h.len());
    }
    let mut out = CharstringHints::default();
    for (list, stems) in [(h, &mut out.h_stems), (v, &mut out.v_stems)] {
        let only: Vec<StemHint> = list.iter().map(|(_, s)| *s).collect();
        for ((index, stem), ok) in list.into_iter().zip(writable_stems(&only, ROUND_TOLERANCE)) {
            if ok {
                stems.push(stem);
            } else {
                warnings.push(format!("glyph `{name}`: PostScript hint {index} lies beyond the numbers a charstring can hold; it was left out"));
            }
        }
    }
    out.masks = masks(&out.h_stems, &out.v_stems, path);
    out
}

/// Hint masks for `h` and `v` along `path`, empty when no two stems of one direction overlap.
///
/// Each path operation turns on the stems an edge of which its end point lies on. The first mask
/// applies from the start; a new mask starts at the first operation that turns on a stem
/// overlapping one the current mask holds, and holds what the operations from there turn on.
/// Where one point turns on two overlapping stems, the first in source order wins. A stem no
/// point touches goes into every mask it fits.
pub fn masks(h: &[StemHint], v: &[StemHint], path: &[PathOp]) -> Vec<(usize, Mask)> {
    let conflicts = |stems: &[StemHint]| -> Vec<Vec<bool>> {
        stems.iter().enumerate().map(|(i, a)| stems.iter().enumerate().map(|(j, b)| i != j && a.overlaps(b)).collect()).collect()
    };
    let (ch, cv) = (conflicts(h), conflicts(v));
    if !ch.iter().chain(&cv).flatten().any(|c| *c) {
        return Vec::new();
    }
    let empty = || Mask { h: vec![false; h.len()], v: vec![false; v.len()] };
    // Whether stem `k` clashes with a stem `on` holds.
    let clash = |c: &[Vec<bool>], on: &[bool], k: usize| c.get(k).is_some_and(|row| row.iter().zip(on).any(|(x, o)| *x && *o));
    let mut touched_any = (vec![false; h.len()], vec![false; v.len()]);
    let mut out: Vec<(usize, Mask)> = vec![(0, empty())];
    for (i, op) in path.iter().enumerate() {
        let (x, y) = match *op {
            PathOp::MoveTo(p) | PathOp::LineTo(p) | PathOp::CurveTo(_, _, p) => p,
        };
        let th = first_wins(on_edge(h, y), &ch);
        let tv = first_wins(on_edge(v, x), &cv);
        for (list, touched) in [(&th, &mut touched_any.0), (&tv, &mut touched_any.1)] {
            for &k in list {
                if let Some(t) = touched.get_mut(k) {
                    *t = true;
                }
            }
        }
        let Some((at, current)) = out.last() else { break };
        let needs_new = th.iter().any(|&k| !current.h.get(k).copied().unwrap_or(false) && clash(&ch, &current.h, k))
            || tv.iter().any(|&k| !current.v.get(k).copied().unwrap_or(false) && clash(&cv, &current.v, k));
        if needs_new && i > *at {
            out.push((i, empty()));
        }
        let Some((_, m)) = out.last_mut() else { break };
        for k in th {
            if !clash(&ch, &m.h, k)
                && let Some(b) = m.h.get_mut(k)
            {
                *b = true;
            }
        }
        for k in tv {
            if !clash(&cv, &m.v, k)
                && let Some(b) = m.v.get_mut(k)
            {
                *b = true;
            }
        }
    }
    for (_, m) in &mut out {
        for (touched, c, on) in [(&touched_any.0, &ch, &mut m.h), (&touched_any.1, &cv, &mut m.v)] {
            for (k, t) in touched.iter().enumerate() {
                if !t
                    && !clash(c, on, k)
                    && let Some(b) = on.get_mut(k)
                {
                    *b = true;
                }
            }
        }
    }
    out.dedup_by(|later, earlier| later.1 == earlier.1);
    out
}

/// `stems` without those that clash with an earlier one of them.
fn first_wins(stems: Vec<usize>, conflicts: &[Vec<bool>]) -> Vec<usize> {
    let mut kept: Vec<usize> = Vec::with_capacity(stems.len());
    for k in stems {
        if !kept.iter().any(|&j| conflicts.get(j).and_then(|row| row.get(k)).copied().unwrap_or(false)) {
            kept.push(k);
        }
    }
    kept
}

/// The stems with an edge at `at`.
fn on_edge(stems: &[StemHint], at: f64) -> Vec<usize> {
    stems
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            let (a, b) = s.edges();
            (a - at).abs() <= EDGE_TOLERANCE || (b - at).abs() <= EDGE_TOLERANCE
        })
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<PathOp> {
        vec![PathOp::MoveTo((x0, y0)), PathOp::LineTo((x1, y0)), PathOp::LineTo((x1, y1)), PathOp::LineTo((x0, y1))]
    }

    #[test]
    fn overlapping_stems_are_split_into_masks_along_the_outline() {
        // Two boxes one above the other whose horizontal stems overlap: 0..300 and 200..500.
        let mut path = rect(0.0, 0.0, 100.0, 300.0);
        path.extend(rect(0.0, 200.0, 100.0, 500.0));
        let h = [StemHint::between(0.0, 300.0), StemHint::between(200.0, 500.0), StemHint::top_ghost(900.0)];
        let v = [StemHint::between(0.0, 100.0)];
        let m = masks(&h, &v, &path);
        let on = |h: [bool; 3]| Mask { h: h.to_vec(), v: vec![true] };
        assert_eq!(m, vec![(0, on([true, false, true])), (4, on([false, true, true]))]);
        // Two ghosts at one point: the first wins and no second, equal mask follows.
        let ghosts = [StemHint::top_ghost(300.0), StemHint::bottom_ghost(300.0)];
        assert_eq!(masks(&ghosts, &[], &path), vec![(0, Mask { h: vec![true, false], v: vec![] })]);
        // Without an overlap: no masks.
        assert!(masks(&h[..1], &v, &path).is_empty());
    }

    #[test]
    fn overlaps_are_removed_in_every_master_or_in_none() {
        let bars = |x: f64| contours(&[rect(100.0, 0.0, 180.0, 700.0), rect(x, 0.0, x + 80.0, 700.0)].concat()).0;
        let (narrow, wide, apart) = (bars(140.0), bars(160.0), bars(300.0));
        let mut warnings = Vec::new();
        let free = overlap_free_masters("n", &[&narrow, &wide, &apart], &mut warnings);
        let counts: Vec<Option<usize>> = free.iter().map(|f| f.as_ref().map(Vec::len)).collect();
        assert_eq!(counts, vec![Some(1), Some(1), None], "the bars that lie apart have no overlap");
        assert!(warnings.is_empty(), "{warnings:?}");

        // The second master's overlaps cannot be removed: the first is hinted as drawn too.
        let remove = |c: &[BezPath]| if c == wide.as_slice() { Err("too slow".to_string()) } else { overlap_free(c) };
        let free = in_every_master("n", &[&narrow, &wide, &apart], remove, &mut warnings);
        assert_eq!(free, vec![None, None, None]);
        assert_eq!(warnings, vec!["glyph `n`: hinted with its overlaps, which could not be removed in master 1: too slow".to_string()]);
    }

    #[test]
    fn autohinted_masks_move_to_the_steps_they_were_made_from() {
        use PathOp::{LineTo, MoveTo};
        // Two boxes whose horizontal stems overlap (0..80 and 40..120), so the hints need
        // replacing along the outline. `split` draws the first box's bottom in two lines and adds
        // a zero-length line, which the charstring joins and drops.
        let clean = [rect(0.0, 0.0, 200.0, 80.0), rect(400.0, 40.0, 600.0, 120.0)].concat();
        let mut split = vec![MoveTo((0.0, 0.0)), LineTo((100.0, 0.0)), LineTo((200.0, 0.0)), LineTo((200.0, 0.0)), LineTo((200.0, 80.0))];
        split.push(LineTo((0.0, 80.0)));
        split.extend(rect(400.0, 40.0, 600.0, 120.0));
        let (drawn, starts) = charstring_path_mapped(&split);
        assert_eq!(drawn, clean);
        // The joined line starts at step 1; the dropped step goes with the line after it.
        assert_eq!(starts, vec![0, 1, 3, 5, 6, 7, 8, 9]);

        let zones = ZoneSet {
            blue_values: vec![Zone { bottom: -10.0, top: 0.0, ..Default::default() }, Zone { bottom: 700.0, top: 710.0, ..Default::default() }],
            blue_fuzz: 1.0,
            ..Default::default()
        };
        let dict = FdDict::new("t", &zones, &StemSet { h: vec![80.0], v: vec![80.0] }, None).unwrap();
        let mut warnings = Vec::new();
        let direct = autohinted("boxes", &clean, &dict, &Options::default(), &mut warnings).unwrap();
        assert!(direct.masks.len() >= 2, "the overlap needs hint replacement: {direct:?}");
        let moved = autohinted_on_steps("boxes", &split, false, &dict, &Options::default(), &mut warnings).unwrap();
        assert_eq!((&moved.h_stems, &moved.v_stems), (&direct.h_stems, &direct.v_stems));
        let expected: Vec<(usize, Mask)> = direct.masks.iter().map(|(op, m)| (starts[*op], m.clone())).collect();
        assert_eq!(moved.masks, expected);
        assert!(moved.masks.iter().all(|(op, _)| *op < split.len()));
    }

    #[test]
    fn the_autohint_parameters_change_what_an_export_hints() {
        use glyphcraft_hinting::{Edge, PsHint, set_ps_hints};
        let mut font = Font::new("Options");
        set_ps_hints(&mut font.glyph_mut("a").unwrap().layers[0], &[PsHint::stem(true, Edge::Value(10.0), Edge::Value(20.0))]).unwrap();
        let zones = ZoneSet {
            blue_values: vec![Zone { bottom: -10.0, top: 0.0, ..Default::default() }, Zone { bottom: 700.0, top: 710.0, ..Default::default() }],
            blue_fuzz: 1.0,
            ..Default::default()
        };
        let dict = FdDict::new("t", &zones, &StemSet { h: vec![80.0], v: vec![80.0] }, None).unwrap();
        let settings = HintSettings::for_master(&font, "m01").unwrap();
        let run = |settings: &HintSettings, autohint: bool| {
            let mut path = [rect(0.0, 0.0, 200.0, 80.0), rect(400.0, 40.0, 600.0, 120.0)].concat();
            let glyph = ResolvedGlyph::new("a", 600.0);
            let options = export_options(settings);
            glyph_hints(&font, settings, &glyph, &mut path, true, Some(&dict), autohint, &options, &mut Vec::new()).unwrap()
        };
        let by_hand = run(&settings, true).unwrap();
        assert_eq!(by_hand.h_stems, [StemHint::between(10.0, 20.0)]);

        let all = HintSettings { ps_autohint_all: true, ..settings.clone() };
        let replaced = run(&all, true).unwrap();
        assert_ne!(replaced.h_stems, by_hand.h_stems, "{replaced:?}");
        assert!(!replaced.v_stems.is_empty(), "{replaced:?}");
        // Without autohinting the hand hints stay.
        assert_eq!(run(&all, false).unwrap().h_stems, by_hand.h_stems);

        // Each direction of the two boxes has more than one segment: only the bounding box is left to hint, as in otfautohint.
        let limited = HintSettings { ps_autohint_max_segments: Some(1), ..all };
        let boxed = run(&limited, true).unwrap();
        assert_eq!((boxed.h_stems, boxed.v_stems), (vec![StemHint::between(0.0, 120.0)], vec![StemHint::between(0.0, 600.0)]));

        let no_flex = HintSettings { ps_autohint_no_flex: true, ..settings };
        assert!(export_options(&no_flex).no_flex);
    }

    #[test]
    fn hinting_keeps_the_fractions_of_an_outline_that_is_not_in_whole_units() {
        use PathOp::{CurveTo, LineTo, MoveTo};
        let zones = ZoneSet {
            blue_values: vec![Zone { bottom: -10.0, top: 0.0, ..Default::default() }, Zone { bottom: 700.0, top: 710.0, ..Default::default() }],
            blue_fuzz: 1.0,
            ..Default::default()
        };
        let dict = FdDict::new("t", &zones, &StemSet { h: vec![80.0], v: vec![80.0] }, None).unwrap();
        let font = Font::new("Fractions");
        let settings = HintSettings::for_master(&font, "m01").unwrap();
        let run = |path: &[PathOp], whole: bool, autohint: bool| {
            let mut drawn = path.to_vec();
            let glyph = ResolvedGlyph::new("made", 600.0);
            let hints = glyph_hints(&font, &settings, &glyph, &mut drawn, whole, Some(&dict), autohint, &export_options(&settings), &mut Vec::new())
                .unwrap()
                .unwrap();
            (hints, drawn)
        };

        let bar = rect(100.25, 0.0, 180.25, 700.0);
        let (hints, drawn) = run(&bar, false, true);
        assert_eq!(drawn, bar, "the outline stays as it was given");
        assert_eq!(hints.v_stems, vec![StemHint { edge: 100.0, width: 80.0 }], "the stems are whole");
        assert_eq!(run(&bar, true, true).1, rect(100.0, 0.0, 180.0, 700.0));

        // A box whose top is a shallow dip of two curves, without stem hints. Its bottom is drawn in
        // two lines, which whole units join.
        let dip = [
            MoveTo((0.25, 0.0)),
            LineTo((300.25, 0.0)),
            LineTo((600.25, 0.0)),
            LineTo((600.25, 100.0)),
            CurveTo((500.25, 95.0), (400.25, 95.0), (300.25, 95.0)),
            CurveTo((200.25, 95.0), (100.25, 95.0), (0.25, 100.0)),
        ];
        let (hints, drawn) = run(&dip, false, false);
        assert_eq!((hints.flex, drawn.as_slice()), (vec![4], dip.as_slice()));
        let (hints, drawn) = run(&dip, true, false);
        assert_eq!((hints.flex, drawn.len()), (vec![3], 5));
    }

    #[test]
    fn a_clockwise_outline_of_an_opened_font_gets_the_hints_of_its_counter_clockwise_twin() {
        use PathOp::{CurveTo, LineTo, MoveTo};
        let zones = ZoneSet {
            blue_values: vec![Zone { bottom: -10.0, top: 0.0, ..Default::default() }, Zone { bottom: 700.0, top: 710.0, ..Default::default() }],
            blue_fuzz: 1.0,
            ..Default::default()
        };
        let dict = FdDict::new("t", &zones, &StemSet { h: vec![80.0], v: vec![80.0] }, None).unwrap();
        let source = Font::new("Drawn");
        let mut opened = Font::new("Opened");
        opened.source.format = SourceFormat::Binary;
        let run = |font: &Font, path: &[PathOp], whole: bool, autohint: bool| {
            let settings = HintSettings::for_master(font, "m01").unwrap();
            let mut drawn = path.to_vec();
            let (glyph, options) = (ResolvedGlyph::new("made", 600.0), export_options(&settings));
            let mut warnings = Vec::new();
            let hints = glyph_hints(font, &settings, &glyph, &mut drawn, whole, Some(&dict), autohint, &options, &mut warnings).unwrap();
            assert!(warnings.is_empty(), "{warnings:?}");
            (hints, drawn)
        };

        // Hint replacement: two boxes whose horizontal stems overlap (0..80 and 40..120), and one
        // contour that steps from 300..380 up to 340..420.
        let step = vec![
            MoveTo((0.0, 300.0)),
            LineTo((300.0, 300.0)),
            LineTo((300.0, 340.0)),
            LineTo((600.0, 340.0)),
            LineTo((600.0, 420.0)),
            LineTo((250.0, 420.0)),
            LineTo((250.0, 380.0)),
            LineTo((0.0, 380.0)),
        ];
        let ink = [rect(0.0, 0.0, 200.0, 80.0), rect(400.0, 40.0, 600.0, 120.0), step].concat();
        let (other_way, from) = turned(&ink);
        assert_eq!(other_way[..4], [MoveTo((0.0, 80.0)), LineTo((200.0, 80.0)), LineTo((200.0, 0.0)), LineTo((0.0, 0.0))]);
        assert_eq!(from[..5], [0, 3, 2, 1, 4]);
        assert_eq!(turned(&other_way).0, ink);
        let expected = run(&source, &ink, true, true).0.unwrap();
        assert!(expected.masks.len() >= 2, "the overlaps need hint replacement: {expected:?}");
        let (hints, drawn) = run(&opened, &other_way, true, true);
        let hints = hints.unwrap();
        assert_eq!(drawn, other_way, "the outline keeps its direction");
        assert_eq!((&hints.h_stems, &hints.v_stems), (&expected.h_stems, &expected.v_stems));
        assert_eq!(hints.masks[0].0, 0);
        let under = |h: &CharstringHints, op: usize| h.masks.iter().rev().find(|(at, _)| *at <= op).unwrap().1.clone();
        for (op, &twin) in from.iter().enumerate().filter(|(op, _)| !matches!(other_way[*op], MoveTo(_))) {
            assert_eq!(under(&hints, op), under(&expected, twin), "step {op}: {hints:?} {expected:?}");
        }
        // A source drawn clockwise is hinted as it is drawn, as the reference hints it; an opened font
        // drawn counter-clockwise needs no turning.
        assert_ne!(run(&source, &other_way, true, true).0, Some(hints));
        assert_eq!(run(&opened, &ink, true, true).0, Some(expected));
        assert_eq!(clockwise(&opened, &[MoveTo((0.0, 0.0)), LineTo((100.0, 0.0))]), None, "no area");

        // Flex: a box whose top is a shallow dip of two curves. The turned box starts with the dip;
        // its bottom is drawn in two lines, which whole units join.
        let dip = [
            MoveTo((0.25, 100.0)),
            CurveTo((100.25, 95.0), (200.25, 95.0), (300.25, 95.0)),
            CurveTo((400.25, 95.0), (500.25, 95.0), (600.25, 100.0)),
            LineTo((600.25, 0.0)),
            LineTo((300.25, 0.0)),
            LineTo((0.25, 0.0)),
        ];
        for (autohint, whole, steps) in [(false, true, 5), (false, false, 6), (true, true, 5), (true, false, 6)] {
            let (hints, drawn) = run(&opened, &dip, whole, autohint);
            let hints = hints.unwrap();
            assert_eq!((hints.flex.as_slice(), drawn.len()), (&[1][..], steps), "autohint {autohint}, whole {whole}");
            assert_eq!(hints.h_stems.is_empty(), !autohint);
        }
        assert_eq!(run(&source, &dip, true, false).0, None);
    }

    #[test]
    fn masks_and_flex_are_moved_to_the_steps_they_draw() {
        use PathOp::{CurveTo, LineTo, MoveTo};
        let curve = |x: f64| CurveTo((x, 1.0), (x + 1.0, 1.0), (x + 2.0, 0.0));
        // A moveto that draws nothing, a contour with a flex at steps 3 and 4, and a second contour.
        let path = [
            MoveTo((9.0, 9.0)),
            MoveTo((0.0, 0.0)),
            LineTo((1.0, 0.0)),
            curve(1.0),
            curve(3.0),
            MoveTo((0.0, 5.0)),
            LineTo((1.0, 5.0)),
            LineTo((1.0, 6.0)),
        ];
        let (_, from) = turned(&path);
        assert_eq!(from, [0, 1, 4, 3, 2, 5, 7, 6]);
        let mask = |on: usize| Mask { h: (0..4).map(|i| i == on).collect(), v: Vec::new() };
        let mut hints = CharstringHints { flex: vec![2], masks: vec![(0, mask(0)), (4, mask(1)), (5, mask(2)), (7, mask(3))], ..Default::default() };
        turn_back(&mut hints, &path, &from);
        // The line at step 2 had mask 1 and the curves mask 0; step 7 had mask 2 and step 6 mask 3.
        assert_eq!(hints.masks, vec![(0, mask(1)), (3, mask(0)), (5, mask(3)), (7, mask(2))]);
        assert_eq!(hints.flex, vec![3]);
    }

    #[test]
    fn allow_changes_returns_the_reordered_and_straightened_outline_the_hints_belong_to() {
        use PathOp::{CurveTo, LineTo, MoveTo};
        let zones = ZoneSet {
            blue_values: vec![Zone { bottom: -10.0, top: 0.0, ..Default::default() }, Zone { bottom: 700.0, top: 710.0, ..Default::default() }],
            blue_fuzz: 1.0,
            ..Default::default()
        };
        let dict = FdDict::new("t", &zones, &StemSet { h: vec![80.0], v: vec![80.0] }, None).unwrap();
        let allow = Options { allow_changes: true, reorder_contours: true, ..Options::default() };
        let run = |path: &[PathOp], options: &Options| autohinted_reporting("o", path, &dict, options, &mut Vec::new(), &mut Vec::new()).unwrap();

        // Two boxes on their own, then a box and its counter, whose edges make stems together:
        // the linked pair is moved to the front.
        let far = [rect(1000.0, 1000.0, 1080.0, 1080.0), rect(2000.0, 2000.0, 2080.0, 2080.0)].concat();
        let counter = vec![MoveTo((80.0, 80.0)), LineTo((80.0, 420.0)), LineTo((320.0, 420.0)), LineTo((320.0, 80.0))];
        let pair = [rect(0.0, 0.0, 400.0, 500.0), counter].concat();
        let path = [far.clone(), pair.clone()].concat();
        assert_eq!(run(&path, &Options::default()).path, None, "nothing moves without the option");
        let changed = run(&path, &allow);
        assert_eq!(changed.path, Some([pair, far].concat()));
        assert!(changed.hints.masks.iter().all(|(op, _)| *op < path.len()));

        // A bottom edge drawn as a curve with its control points on the line.
        let flat = vec![MoveTo((0.0, 0.0)), CurveTo((100.0, 0.0), (200.0, 0.0), (300.0, 0.0)), LineTo((300.0, 80.0)), LineTo((0.0, 80.0))];
        assert_eq!(run(&flat, &Options::default()).path, None);
        let mut line = flat.clone();
        line[1] = LineTo((300.0, 0.0));
        assert_eq!(run(&flat, &allow).path, Some(line));
    }
}

/// Most glyph names the `cff.warnUnhinted` warning lists before it gives the count of the rest.
pub const MAX_UNHINTED_LISTED: usize = 100;

/// The warning `cff.warnUnhinted` asks for (makeotf reports unhinted glyphs unless `-shw` is
/// given): the glyphs, in glyph order, that draw an outline but carry no stem hint in the written
/// charstrings. `glyphs` gives each glyph's name and whether it is such a glyph; `.notdef` is
/// never listed. `None` when there is none.
pub fn unhinted_warning<'a>(glyphs: impl IntoIterator<Item = (&'a str, bool)>) -> Option<String> {
    let names: Vec<&str> = glyphs.into_iter().filter(|(name, unhinted)| *unhinted && *name != crate::order::NOTDEF).map(|(name, _)| name).collect();
    if names.is_empty() {
        return None;
    }
    let shown: Vec<String> = names.iter().take(MAX_UNHINTED_LISTED).map(|n| format!("`{n}`")).collect();
    let more = names.len().saturating_sub(MAX_UNHINTED_LISTED);
    let list = if more > 0 { format!("{} and {more} more", shown.join(", ")) } else { shown.join(", ") };
    let count = names.len();
    let what = if count == 1 { "glyph has" } else { "glyphs have" };
    Some(format!("{count} {what} an outline but no stem hints: {list}"))
}

/// Whether a static CFF glyph draws an outline and its charstring holds no stem hint.
pub fn is_unhinted(glyph: &glyphcraft_cff::Glyph) -> bool {
    !glyph.path.is_empty() && glyph.hints.as_ref().is_none_or(CharstringHints::is_empty)
}

#[cfg(test)]
mod unhinted_tests {
    use super::{MAX_UNHINTED_LISTED, unhinted_warning};

    #[test]
    fn the_warning_skips_notdef_and_hinted_glyphs_and_counts_past_the_limit() {
        assert_eq!(unhinted_warning([(".notdef", true), ("a", false)]), None);
        assert_eq!(
            unhinted_warning([(".notdef", true), ("a", true), ("b", false)]).as_deref(),
            Some("1 glyph has an outline but no stem hints: `a`")
        );
        let names: Vec<String> = (0..MAX_UNHINTED_LISTED + 5).map(|i| format!("g{i}")).collect();
        let text = unhinted_warning(names.iter().map(|n| (n.as_str(), true))).unwrap_or_default();
        assert!(text.starts_with("105 glyphs have"), "{text}");
        assert!(text.ends_with("`g99` and 5 more"), "{text}");
        assert!(!text.contains("`g100`"), "{text}");
    }
}
