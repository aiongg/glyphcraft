//! Audit queries for a window to build on (H.qa.4): `audit.glyphsWithIssue`, the glyph names a
//! selection of "glyphs with this issue" needs, and `audit.quickOutlineErrors`, the two outline
//! faults the always-on error display marks while drawing.
//!
//! This module is a child of [`super`] (the audit module) because the first command runs the
//! audit's own examination.

use std::collections::BTreeMap;

use glyphcraft_model::{Layer, Node, NodeKind, Shape, shown_metrics};

use super::*;

/// Most overlaps and near-straight segments one `audit.quickOutlineErrors` call lists each.
const MAX_QUICK_RESULTS: usize = 10_000;
/// The angle, in degrees, within which a line counts as nearly horizontal, vertical or italic.
const DEFAULT_MAX_ANGLE: f64 = 0.5;
/// Largest `maxAngle`, in degrees.
const MAX_MAX_ANGLE: f64 = 45.0;
/// An angle below this many degrees counts as exact.
const EXACT_DEGREES: f64 = 1e-9;

pub(super) fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "audit.glyphsWithIssue",
            "Glyphs with This Problem",
            [],
            None,
            "{check: checkId (a layer, glyph or source check; compiled-font checks have no glyphs), masters?: [ids] (only results of those masters)} the names of the glyphs of the open document that have a result of the check, in font order, as audit.run would find them with the document's profile thresholds and without the result cap; results on the ignore list are left out. The names are what a selection of glyphs with this problem holds; nothing is kept or changed → {check, glyphs: [names], count}",
            has_doc,
            glyphs_with_issue
        ),
        cmd!(
            query "audit.quickOutlineErrors",
            "Quick Outline Problems",
            [],
            None,
            "{glyph: name, layer?: id (default: the default master's layer), maxAngle?: degrees = 0.5} the two problems the quick display marks, without running the audit: points of the layer that lie on one another (on-curve nodes with the same coordinates) and straight segments within maxAngle of horizontal, vertical or the master's italic angle without being exactly so. Addresses are [shape, node] as the path commands take them → {glyph, layer, italicAngle, overlappingPoints: [{point: [x, y], points: [[shape, node]]}], nearSegments: [{kind: \"horizontal\" | \"vertical\" | \"italic\", segment: [shape, node] (the node that ends it), points: [[shape, node], [shape, node]], angle: degrees off}], count, truncated?: bool}",
            has_doc,
            quick_outline_errors
        ),
    ]
}

fn glyphs_with_issue(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.glyphsWithIssue", v)?;
    let id = p.str("check")?;
    let spec = audit::find(id).ok_or_else(|| p.bad(format!("there is no check `{id}`")))?;
    if matches!(spec.scope, CheckScope::Binary | CheckScope::Family) {
        return Err(p.bad(format!("`{id}` examines compiled fonts, which have no glyphs of the document to select")));
    }
    let doc = s.doc()?;
    let mut settings = DocumentSettings::read(&doc.font).0;
    let mut run = read_run(&p, s, &doc.font, &mut settings)?;
    run.checks = vec![spec];
    run.modules = Default::default();
    run.include_ignored = false;
    let ex = examine_target(&mut document_target_of(doc), &run, false);
    work::check()?;
    let found: HashSet<&str> = ex.hits.iter().filter(|h| !h.ignored).map(|h| h.finding.location.glyph.as_str()).collect();
    let names: Vec<&str> = doc.font.glyphs.as_arcs().iter().map(|g| g.name.as_str()).filter(|n| found.contains(n)).collect();
    Ok(json!({"check": id, "glyphs": names, "count": names.len()}))
}

/// A direction's angle off `reference` (both in radians, as lines, so modulo half a turn), in
/// degrees.
fn off_degrees(theta: f64, reference: f64) -> f64 {
    let d = (theta - reference).rem_euclid(std::f64::consts::PI);
    d.min(std::f64::consts::PI - d).to_degrees()
}

fn quick_outline_errors(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.quickOutlineErrors", v)?;
    let max = p.opt_f64("maxAngle")?.unwrap_or(DEFAULT_MAX_ANGLE);
    if !(0.0..=MAX_MAX_ANGLE).contains(&max) {
        return Err(p.bad(format!("`maxAngle` must be between 0 and {MAX_MAX_ANGLE} degrees, got {max}")));
    }
    let data = s.glyph_data()?;
    let font = &s.doc()?.font;
    let name = p.str("glyph")?;
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
    let layer_id = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let layer = glyph.layers.iter().find(|l| l.id == layer_id).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer_id}`")))?;
    let italic = font
        .master(&layer.master)
        .ok()
        .and_then(|m| shown_metrics::glyph_italic_angle(font, m, Some(glyph), Some(&*data)))
        .filter(|a| a.is_finite())
        .unwrap_or(0.0);
    let (overlaps, segments, truncated) = scan(&layer.resolved(), max, italic);
    let count = overlaps.len() + segments.len();
    let mut out = json!({
        "glyph": name,
        "layer": layer_id,
        "italicAngle": italic,
        "overlappingPoints": overlaps,
        "nearSegments": segments,
        "count": count,
    });
    if truncated && let Some(map) = out.as_object_mut() {
        map.insert("truncated".into(), json!(true));
    }
    Ok(out)
}

fn on_curve(n: &Node) -> bool {
    n.kind != NodeKind::OffCurve
}

/// The coordinates as a key where -0 and 0 are one place.
fn place(n: &Node) -> (u64, u64) {
    ((n.x + 0.0).to_bits(), (n.y + 0.0).to_bits())
}

fn scan(layer: &Layer, max: f64, italic: f64) -> (Vec<Value>, Vec<Value>, bool) {
    let mut at: BTreeMap<(u64, u64), Vec<[usize; 2]>> = BTreeMap::new();
    let mut segments = Vec::new();
    let mut truncated = false;
    let italic_ref = std::f64::consts::FRAC_PI_2 - italic.to_radians();
    for (si, shape) in layer.shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { continue };
        for (ni, n) in path.nodes.iter().enumerate() {
            if !n.x.is_finite() || !n.y.is_finite() || !on_curve(n) {
                continue;
            }
            at.entry(place(n)).or_default().push([si, ni]);
            if n.kind != NodeKind::Line {
                continue;
            }
            let prev = match ni.checked_sub(1) {
                Some(i) => path.nodes.get(i),
                None if path.closed => path.nodes.last(),
                None => None,
            };
            let Some(prev) = prev.filter(|q| on_curve(q) && q.x.is_finite() && q.y.is_finite()) else { continue };
            let (dx, dy) = (n.x - prev.x, n.y - prev.y);
            if dx == 0.0 && dy == 0.0 {
                continue;
            }
            let theta = dy.atan2(dx);
            let mut axes = vec![("horizontal", 0.0), ("vertical", std::f64::consts::FRAC_PI_2)];
            if italic != 0.0 {
                axes.push(("italic", italic_ref));
            }
            let offs: Vec<(&str, f64)> = axes.into_iter().map(|(k, r)| (k, off_degrees(theta, r))).collect();
            if offs.iter().any(|(_, o)| *o < EXACT_DEGREES) {
                continue;
            }
            let Some(&(kind, off)) = offs.iter().min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            if off > max {
                continue;
            }
            if segments.len() >= MAX_QUICK_RESULTS {
                truncated = true;
                continue;
            }
            let prev_index = ni.checked_sub(1).unwrap_or_else(|| path.nodes.len().saturating_sub(1));
            segments.push(json!({"kind": kind, "segment": [si, ni], "points": [[si, prev_index], [si, ni]], "angle": off}));
        }
    }
    let mut overlaps = Vec::new();
    for (key, points) in at {
        if points.len() < 2 {
            continue;
        }
        if overlaps.len() >= MAX_QUICK_RESULTS {
            truncated = true;
            break;
        }
        overlaps.push(json!({"point": [f64::from_bits(key.0), f64::from_bits(key.1)], "points": points}));
    }
    (overlaps, segments, truncated)
}
