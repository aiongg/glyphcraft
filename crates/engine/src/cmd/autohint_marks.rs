//! What the PostScript autohinter found on a UFO glyph, in the form otfautohint stores in the
//! GLIF (`glyphcraft_io_ufo::pskeys`): hint sets and flex curves by the points they start at.
//!
//! Rows: `autohint.ps.writeToDefaultLayer`, `autohint.ps.hintAll`.
//!
//! Which point stands for a drawing step follows `drawPoints` in AFDKO 5.0.1
//! `otfautohint/glyphData.py` (Apache-2.0, Copyright 2021 Adobe; see `NOTICE`): a line is named
//! by its end, a curve by its first handle, a contour's start and its closing line by the start
//! point. As in the charstring (`cff_hints::charstring_hints`), a mask on the first contour's
//! closing line replaces the start mask; otfautohint's UFO writer leaves that mask out.

use std::collections::BTreeMap;

use glyphcraft_autohint::{GlyphHints, Options};
use glyphcraft_compile::cff_hints::{Mask, PathOp, StemHint, charstring_hints, contours};
use glyphcraft_hinting::NodeRef;
use glyphcraft_io_ufo::pskeys::{self, HintMark, HintStems};
use glyphcraft_model::{Font, Glyph, Layer, NodeKind, Shape, is_ufo_family};

/// Most glyph names the warning about unmarked glyphs lists.
const MAX_NAMED: usize = 20;

/// The marks for `hints`, found on `path`, the drawing steps of `layer`. `None` in a document that
/// is not a UFO's, and for a layer such hints cannot be written on: then `glyph` is added to
/// `unmarked`.
pub(super) fn marks(
    font: &Font,
    glyph: &str,
    layer: &Layer,
    path: &[PathOp],
    hints: &GlyphHints,
    options: &Options,
    unmarked: &mut Vec<String>,
) -> Option<Vec<HintMark>> {
    if !is_ufo_family(font.source.format) {
        return None;
    }
    // Checked on a copy, so that storing them cannot fail.
    let found = hint_marks(layer, path, hints, options).filter(|m| pskeys::set_autohint(&mut layer.clone(), m).is_ok());
    if found.is_none() && unmarked.last().is_none_or(|last| last != glyph) {
        unmarked.push(glyph.to_string());
    }
    found
}

/// The warning about the glyphs [`marks`] could not serve.
pub(super) fn unmarked_warning(unmarked: &[String]) -> Option<String> {
    if unmarked.is_empty() {
        return None;
    }
    let named = unmarked.iter().take(MAX_NAMED).map(|g| format!("`{g}`")).collect::<Vec<_>>().join(", ");
    let more = unmarked.len().saturating_sub(MAX_NAMED);
    let more = if more > 0 { format!(" and {more} more") } else { String::new() };
    Some(format!(
        "the stems of these glyphs are stored without the hint sets other PostScript tools read, which need closed cubic contours alone, hinted points without repeated names, and contours the hinter did not reorder: {named}{more}"
    ))
}

/// Whether the glyph's UFO layer `name` holds an autohinter's hints for the outline `layer`, one
/// of its master layers, has now.
pub(super) fn hinted_on_layer(glyph: &Glyph, layer: &Layer, name: &str) -> bool {
    glyph
        .layers
        .iter()
        .filter(|l| !l.is_master_layer() && l.master == layer.master && l.info.name.as_deref() == Some(name))
        .any(|l| pskeys::is_current(l) && pskeys::same_outline(l, layer))
}

fn hint_marks(layer: &Layer, path: &[PathOp], hints: &GlyphHints, options: &Options) -> Option<Vec<HintMark>> {
    let nodes = step_nodes(layer, path)?;
    let (_, starts) = contours(path);
    let first = *starts.first()?;
    let drawn = charstring_hints(hints, &starts, path.len());
    // The places are those of the contours as the hinter ordered them.
    if options.allow_changes && !(drawn.masks.is_empty() && drawn.flex.is_empty()) {
        return None;
    }
    let counters = drawn.counters.first().map_or((false, false), |m| (m.h.contains(&true), m.v.contains(&true)));
    let pick = |stems: &[StemHint], on: Option<&[bool]>| -> Vec<(f64, f64)> {
        stems.iter().enumerate().filter(|(i, _)| on.is_none_or(|on| on.get(*i) == Some(&true))).map(|(_, s)| (s.edge, s.width)).collect()
    };
    let stems = |m: Option<&Mask>| HintStems {
        h: pick(&drawn.h_stems, m.map(|m| m.h.as_slice())),
        v: pick(&drawn.v_stems, m.map(|m| m.v.as_slice())),
        counters,
    };
    let mut at: BTreeMap<usize, (Option<HintStems>, bool)> = BTreeMap::new();
    if drawn.masks.is_empty() {
        at.entry(first).or_default().0 = Some(stems(None));
    }
    for (op, m) in &drawn.masks {
        at.entry((*op).max(first)).or_default().0 = Some(stems(Some(m)));
    }
    for op in &drawn.flex {
        at.entry(*op).or_default().1 = true;
    }
    at.into_iter().map(|(op, (stems, flex))| Some(HintMark { node: *nodes.get(op)?, stems, flex })).collect()
}

/// The node that stands for each step of `path`, or `None` when `path` is not the layer's closed
/// cubic contours as they are (components, corner components, open or quadratic contours).
fn step_nodes(layer: &Layer, path: &[PathOp]) -> Option<Vec<NodeRef>> {
    let mut paths = Vec::new();
    for shape in &layer.shapes {
        match shape {
            Shape::Path(p) => paths.push(p),
            Shape::Image(_) => {}
            Shape::Component(_) | Shape::Raw(_) => return None,
        }
    }
    let mut out: Vec<NodeRef> = Vec::with_capacity(path.len());
    for (pi, p) in paths.iter().enumerate() {
        let count = p.nodes.len();
        if count == 0 {
            continue;
        }
        if !p.closed {
            return None;
        }
        let first = p.nodes.iter().position(|n| n.on_curve())?;
        out.push(NodeRef::new(pi, first));
        let drawn = out.len();
        let mut handle: Option<NodeRef> = None;
        for step in 1..=count {
            let i = (first + step) % count;
            let at = NodeRef::new(pi, i);
            match p.nodes.get(i)?.kind {
                NodeKind::OffCurve => handle = handle.or(Some(at)),
                // The line back to the start is implied.
                NodeKind::Line if step < count => out.push(at),
                NodeKind::Line => {}
                NodeKind::Curve => out.push(handle.take()?),
                NodeKind::QCurve => return None,
            }
        }
        // `path` has no step for a line that ends on the start when the contour closes there.
        if out.len() > drawn && matches!(path.get(out.len() - 1), None | Some(PathOp::MoveTo(_))) {
            out.pop();
        }
    }
    let on = |r: &NodeRef, (x, y): (f64, f64)| r.resolve(layer).is_some_and(|n| n.x == x && n.y == y);
    let same = |r: &NodeRef, op: &PathOp| match *op {
        PathOp::MoveTo(p) | PathOp::LineTo(p) => on(r, p),
        PathOp::CurveTo(handle, _, _) => on(r, handle),
    };
    (out.len() == path.len() && out.iter().zip(path).all(|(r, op)| same(r, op))).then_some(out)
}
