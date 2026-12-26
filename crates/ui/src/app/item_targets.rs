//! What some menu items take from the selection beyond the target lists of their command, and why they are greyed out
//! when the selection or the font does not fit.
//!
//! | Items | Take | Wait for |
//! |---|---|---|
//! | Make Ink Trap, Loop Corner | the selected corner nodes | a corner node |
//! | Set Servant Node | the selected nodes, without the handles | a node |
//! | Make Parallel | the four selected nodes | the end nodes of two straight segments, or a shape of four of them |
//! | Slide Node Along Curve | the selected node | one node |
//! | Insert Node at Coordinate | the selected segment | one segment |
//! | Replace with Corner | one segment per path, or the gap of an open path selected as a whole | not two segments of one path |
//! | Name Contour | the path the selection is on | one path |
//! | Balance Handles | the selected nodes and handles | a curve segment among them |
//! | Same Width, Same Height | the paths selected as a whole, without the components | a path |
//! | Set Guide Thickness, Add Guide Markers | the selected guide | one guide that is not locked |
//! | Set Status | | a glyph, and statuses in the font |
//! | Non-Linear Transform, the turns of Path › Transform | | a glyph |
//! | Autotrace Image | | an image on the layer of a chosen glyph |
//! | Regenerate Bitmap Glyphs, Remove Bitmap Glyphs | | bitmap strikes in the font |

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_engine::cmd::status;
use glyphcraft_engine::model::NodeKind;
use glyphcraft_tools::segment::segments;
use glyphcraft_tools::{GuideRef, Scene, Selection, guide_drag};
use serde_json::{Map, Value, json};

use super::{GlyphCraftApp, targets};
use crate::canvas::tools::targets::{selected_paths, selected_segments};

const CORNER: &str = "a corner node";
const NODES: &str = "nodes";
const PARALLEL: &str = "the four end nodes of two straight segments";
const ONE_NODE: &str = "one node";
const ONE_SEGMENT: &str = "one segment";
const REPLACED: &str = "one segment of a path, or a whole open path";
const ONE_CONTOUR: &str = "one contour";
const PATHS: &str = "one or more whole paths";
const ONE_GUIDE: &str = "one guide";
const CURVE: &str = "a curve segment";

/// The items that act on parts of the edited glyph, and what to select for each.
const PARTS: &[(&str, &str)] = &[
    ("path.makeInkTrap", CORNER),
    ("path.loopCorner", CORNER),
    ("path.setServantNode", NODES),
    ("path.makeParallel", PARALLEL),
    ("path.slideNode", ONE_NODE),
    ("path.insertNodeAt", ONE_SEGMENT),
    ("path.replaceWithCorner", REPLACED),
    ("path.nameContour", ONE_CONTOUR),
    ("path.scaleToSameSize", PATHS),
    ("guide.setThickness", ONE_GUIDE),
    ("guide.addMarkers", ONE_GUIDE),
    ("fitCurve.applyStep", CURVE),
    ("fitCurve.balanceHandles", CURVE),
];

const SELECT_GLYPH: &str = "select a glyph first";

fn select(what: &str) -> String {
    format!("select {what} first")
}

/// Why the menu item of the command `id` cannot run on what is chosen now, for the items of this module; `at` is the
/// edited glyph with its selection, `None` while Font View is in front. `None` when it can, and for every other item.
pub(crate) fn refusal(app: &GlyphCraftApp, at: Option<&(Scene<'_>, &Selection)>, id: &str) -> Option<String> {
    let font = app.session.font().ok()?;
    match id {
        "glyph.setStatus" if status::definitions(font).is_empty() => {
            Some("the font has no statuses: add them with Font › Status Definitions… first".into())
        }
        "filter.nonLinearTransform" if at.is_some() && app.view.edits_background() => {
            Some("this changes the foreground: leave the background first".into())
        }
        "glyph.setStatus" | "filter.nonLinearTransform" | "transform.rotateClockwise" | "transform.rotateCounterclockwise" => {
            (!app.targets_chosen()).then(|| SELECT_GLYPH.into())
        }
        "glyph.autotraceImage" => {
            let has = |glyph: &str, layer: &str| font.glyph(glyph).is_some_and(|g| g.layers.iter().any(|l| l.id == layer && l.info.image.is_some()));
            let groups = targets::chosen_glyphs(font, &app.view);
            let any = if groups.is_empty() {
                at.is_none_or(|(scene, _)| has(&scene.glyph, &scene.layer_id))
            } else {
                groups.iter().any(|group| group.glyphs.iter().any(|glyph| has(glyph, &group.layer)))
            };
            (!any).then(|| "the glyph has no image to trace: place one with Glyph › Add Image… first".into())
        }
        "bitmap.regenerateGlyphs" | "bitmap.removeGlyphs" => {
            font.bitmap_strikes.is_empty().then(|| "the font has no bitmap strikes: add one with Font › Bitmap Strikes… first".into())
        }
        _ => {
            let &(_, what) = PARTS.iter().find(|(part, _)| *part == id)?;
            match at {
                Some((scene, selection)) => complete(scene, selection, id, &mut Map::new()).err(),
                None => Some(format!("edit a glyph and select {what} first")),
            }
        }
    }
}

/// Puts what the item of the command `id` takes from the selection into its parameters `m`. The error says what to
/// select, and `m` is as it was. Any other command is left alone.
pub(crate) fn complete(scene: &Scene, selection: &Selection, id: &str, m: &mut Map<String, Value>) -> Result<(), String> {
    match id {
        "path.makeInkTrap" | "path.loopCorner" => {
            let mut corners = selection.on_curve_points(scene);
            corners.retain(|&(s, n)| scene.node(s, n).is_some_and(|node| !node.smooth) && !scene.is_open_end(s, n));
            if corners.is_empty() {
                return Err(select(CORNER));
            }
            m.insert("points".into(), pairs(&corners));
        }
        "path.setServantNode" => {
            let nodes = selection.on_curve_points(scene);
            if nodes.is_empty() {
                return Err(select(NODES));
            }
            m.insert("points".into(), pairs(&nodes));
        }
        "path.makeParallel" => {
            let nodes = parallel_nodes(scene, selection).ok_or_else(|| select(PARALLEL))?;
            m.insert("points".into(), pairs(&nodes));
        }
        "path.slideNode" => {
            let &[(s, n)] = selection.on_curve_points(scene).as_slice() else { return Err(select(ONE_NODE)) };
            m.insert("node".into(), json!([s, n]));
        }
        "path.insertNodeAt" => {
            let &[segment] = selected_segments(scene, selection).as_slice() else { return Err(select(ONE_SEGMENT)) };
            m.insert("segments".into(), pairs(&[segment]));
        }
        "path.replaceWithCorner" => {
            let (segments, gaps) = replaced(scene, selection).ok_or_else(|| select(REPLACED))?;
            for (key, list) in [("segments", pairs(&segments)), ("shapes", json!(gaps))] {
                m.remove(key);
                if list.as_array().is_some_and(|l| !l.is_empty()) {
                    m.insert(key.into(), list);
                }
            }
        }
        "path.nameContour" => {
            let touched: BTreeSet<usize> = selection.points.iter().map(|&(s, _)| s).chain(selection.shapes.iter().copied()).collect();
            let mut paths = touched.into_iter().filter(|&s| scene.path(s).is_some());
            let (Some(path), None) = (paths.next(), paths.next()) else { return Err(select(ONE_CONTOUR)) };
            m.insert("path".into(), json!(path));
        }
        "fitCurve.applyStep" | "fitCurve.balanceHandles" => {
            if !on_a_curve(scene, selection) {
                return Err(select(CURVE));
            }
        }
        "path.scaleToSameSize" => {
            let mut paths: BTreeSet<usize> = selection.shapes.iter().copied().filter(|&s| scene.path(s).is_some()).collect();
            paths.extend(selected_paths(scene, selection));
            if paths.is_empty() {
                return Err(select(PATHS));
            }
            m.insert("shapes".into(), json!(paths));
        }
        "guide.setThickness" | "guide.addMarkers" => {
            let mut guides = selection.guides.iter().copied();
            let (Some(at), None) = (guides.next(), guides.next()) else { return Err(select(ONE_GUIDE)) };
            let guide = guide_drag::guide(scene, at).ok_or_else(|| select(ONE_GUIDE))?;
            if !guide_drag::editable(scene, at, guide) {
                return Err("the guide or its glyph is locked: unlock it first".into());
            }
            m.insert("guide".into(), guide_json(at));
        }
        _ => {}
    }
    Ok(())
}

/// Whether the selected nodes and handles name a cubic segment, as Fit Curve takes one: by a handle, or by both its ends.
fn on_a_curve(scene: &Scene, selection: &Selection) -> bool {
    let shapes: BTreeSet<usize> = selection.points.iter().map(|&(s, _)| s).collect();
    shapes.into_iter().any(|s| {
        let Some(path) = scene.path(s) else { return false };
        let has = |n: usize| selection.points.contains(&(s, n));
        path.segments().into_iter().any(|segment| {
            let &[a, b] = segment.handles.as_slice() else { return false };
            path.nodes.get(segment.end).is_some_and(|n| n.kind == NodeKind::Curve) && (has(a) || has(b) || (has(segment.start) && has(segment.end)))
        })
    })
}

fn pairs(list: &[(usize, usize)]) -> Value {
    Value::Array(list.iter().map(|&(s, n)| json!([s, n])).collect())
}

fn guide_json(at: GuideRef) -> Value {
    json!({"scope": at.scope.as_str(), "index": at.index})
}

/// The selected nodes when Make Parallel can take them: four, which are the ends of two straight segments that do not
/// touch, or the corners of a shape of four straight segments.
fn parallel_nodes(scene: &Scene, selection: &Selection) -> Option<Vec<(usize, usize)>> {
    let nodes = selection.on_curve_points(scene);
    if nodes.len() != 4 {
        return None;
    }
    let mut lines = 0usize;
    // How many of the straight segments each node ends.
    let mut ends: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let shapes: BTreeSet<usize> = nodes.iter().map(|&(s, _)| s).collect();
    for shape in shapes {
        let Some(path) = scene.path(shape) else { continue };
        for seg in segments(shape, path) {
            let (a, b) = ((shape, seg.start), (shape, seg.end));
            if a != b && seg.is_line() && nodes.contains(&a) && nodes.contains(&b) {
                lines += 1;
                *ends.entry(a).or_insert(0) += 1;
                *ends.entry(b).or_insert(0) += 1;
            }
        }
    }
    let each = |n: usize| ends.len() == 4 && ends.values().all(|&e| e == n);
    ((lines == 2 && each(1)) || (lines == 4 && each(2))).then_some(nodes)
}

/// Segments as `[shape, node]`, and open paths by their shape.
type SegmentsAndGaps = (Vec<(usize, usize)>, BTreeSet<usize>);

/// The segments, one per path, and the open paths whose gap Replace with Corner takes. An open path selected as a whole
/// gives its gap. `None` when nothing is selected for it, or two segments of one path are.
fn replaced(scene: &Scene, selection: &Selection) -> Option<SegmentsAndGaps> {
    let mut gaps: BTreeSet<usize> = selection.shapes.iter().copied().chain(selected_paths(scene, selection)).collect();
    gaps.retain(|&s| scene.path(s).is_some_and(|p| !p.closed));
    let mut segments = selected_segments(scene, selection);
    segments.retain(|(s, _)| !gaps.contains(s));
    let paths: BTreeSet<usize> = segments.iter().map(|&(s, _)| s).collect();
    (paths.len() == segments.len() && !(segments.is_empty() && gaps.is_empty())).then_some((segments, gaps))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
#[path = "item_targets_tests.rs"]
mod tests;
