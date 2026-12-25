//! What the selection says about a context menu item, beyond the targets it needs ([`supplies`]):
//!
//! | Rule | Items |
//! |---|---|
//! | [`visible`] | Lock Path or Unlock Path, never both; a guide's Lock or Unlock, Make Global or Make Local; Guide Properties… for one editable guide; Slice Along Guide for one guide; Open Corner for a selected corner node that is not an open end; Make Node First for nodes of closed paths; Decompose Corner on a node that holds a corner component; Add Cap Component for the two nodes of one straight segment; Add Segment Component for selected segments; Add Brush for selected segments or nodes that end one; Decompose Cap, Segment Component or Brush for one selected or on a selected node; Edit Shape for one selected corner, cap, segment component or brush |
//! | [`component_targets`] | the component section: Enable Automatic Alignment, Disable Automatic Alignment, Lock Component, Unlock Component and Flatten Components act on the selected components they change and hide when there are none |
//! | [`label`] | Reverse Selected Contours while a path is selected, Reverse All Contours otherwise; Replace names the kind of part that is selected; Edit Shape for the glyph of each kind of attachment |
//! | [`ready`] | Connect Nodes needs two open ends; Close Open Paths needs an open path; Toggle Super Smooth needs a node between two curves or one that is super-smooth; Decompose needs every selected component unlocked |
//! | [`checked`] | Locked (the glyph), Measurement Guide, Reverse Paths, Toggle Super Smooth |

use std::collections::BTreeSet;

use glyphcraft_engine::CommandSpec;
use glyphcraft_engine::components::align::aligned_components_with;
use glyphcraft_engine::components::describe::is_nested;
use glyphcraft_engine::model::corner::{CornerTarget, corner_hint, is_corner};
use glyphcraft_engine::model::{Font, Layer, LayerSide, Path, Shape};
use glyphcraft_engine::params::TargetKind;
use glyphcraft_tools::attachment::{self, AttachmentKind};
use glyphcraft_tools::{GuideScope, Item, Scene, Selection, guide_drag};
use serde_json::Value;

use crate::app::models::components::{caps_on_nodes, segments_on_nodes, selected_components};
use crate::canvas::tools::targets::{selected_segments, selection_targets};
use crate::places::doors;

/// The context menu item that opens the Guide Properties dialog.
pub const GUIDE_PROPERTIES: &str = guide_drag::PROPERTIES_DIALOG;

/// Commands that take selection targets but act on the whole layer when given none (their params docs say so), so
/// they stay enabled without a selection.
const WHOLE_LAYER_WITHOUT_TARGETS: &[&str] =
    &["edit.copy", "edit.cut", "path.expandOutline", "path.expandOutlineForAllMasters", "path.eraseOpenCorners"];

/// The target lists a selection can fill, their parameter keys, and what to select for them.
const OBJECT_TARGETS: &[(TargetKind, &str, &str)] = &[
    (TargetKind::Points, "points", "nodes"),
    (TargetKind::Segments, "segments", "segments"),
    (TargetKind::Shapes, "shapes", "paths or components"),
    (TargetKind::Anchors, "anchors", "anchors"),
    (TargetKind::Guides, "guides", "guides"),
    (TargetKind::Annotations, "annotations", "annotations"),
];

/// What to select for `spec` (`nodes`, `paths or components`), when it acts on selected objects; `None` for a command
/// that takes no target lists, that takes `glyphs` (it then acts on whole glyphs), or that acts on the whole layer
/// without targets.
pub fn objects_wanted(spec: &CommandSpec) -> Option<String> {
    let wanted: Vec<&(TargetKind, &str, &str)> = OBJECT_TARGETS.iter().filter(|(k, _, _)| spec.targets.contains(k)).collect();
    if wanted.is_empty() || spec.targets.contains(&TargetKind::Glyphs) || WHOLE_LAYER_WITHOUT_TARGETS.contains(&spec.id) {
        return None;
    }
    Some(match wanted.as_slice() {
        [one] => one.2.to_string(),
        [a, b] => format!("{} or {}", a.2, b.2),
        _ => "something".to_string(),
    })
}

/// Whether the selection gives `spec` what it acts on; the error says what to select. A command that needs no
/// objects ([`objects_wanted`]) needs no selection.
pub fn supplies(scene: &Scene, selection: &Selection, spec: &CommandSpec) -> Result<(), String> {
    let Some(what) = objects_wanted(spec) else { return Ok(()) };
    let m = selection_targets(scene, selection, spec);
    // Selected attachments reach Delete as `hints`, Copy and Cut under their kind's key, the mirrors as `corners`.
    // Add Corner Component also takes extra nodes.
    let corners = ["hints", "corners", "caps", "segmentComponents", "brushes", "extraNodes"].iter().any(|k| m.contains_key(*k));
    if !corners && !OBJECT_TARGETS.iter().any(|(kind, key, _)| spec.targets.contains(kind) && m.contains_key(*key)) {
        return Err(format!("select {what} first"));
    }
    ready(scene, selection, spec.id)
}

/// The shapes an item acts on: the selected shapes and the shapes of the selected points.
fn target_shapes(selection: &Selection) -> BTreeSet<usize> {
    selection.shapes.iter().copied().chain(selection.points.iter().map(|&(s, _)| s)).collect()
}

fn target_paths<'s>(scene: &'s Scene<'_>, selection: &Selection) -> Vec<&'s Path> {
    target_shapes(selection).into_iter().filter_map(|s| scene.path(s)).collect()
}

/// Whether node `node` of `path` is one of its two open ends.
fn open_end(path: &Path, node: usize) -> bool {
    !path.closed && path.nodes.len() > 1 && (node == 0 || node + 1 == path.nodes.len())
}

/// The one-layer command of a command "in All Masters"; any other command itself.
pub fn one_layer(id: &str) -> &str {
    id.strip_suffix("InAllMasters").unwrap_or(id)
}

/// Whether the item shows at all.
pub fn visible(scene: &Scene, selection: &Selection, id: &str) -> bool {
    let paths = target_paths(scene, selection);
    let all_locked = !paths.is_empty() && paths.iter().all(|p| p.info.locked);
    let guides: Vec<_> = selection.guides.iter().filter_map(|&r| guide_drag::guide(scene, r).map(|g| (r, g))).collect();
    let guides_locked = !guides.is_empty() && guides.iter().all(|(_, g)| g.locked);
    match one_layer(id) {
        "glyph.decomposeGlyph" => scene.layer.shapes.iter().any(|shape| matches!(shape, glyphcraft_engine::model::Shape::Component(_))),
        "path.lockPath" => !all_locked,
        "path.unlockPath" => all_locked,
        "guide.unlock" => guides_locked,
        _ if id.starts_with("guide.") && guides_locked && id != "guide.add" && id != "guide.addGlobal" => false,
        "guide.lock" => !guides_locked,
        "guide.sliceContours" => guides.len() == 1,
        "guide.makeGlobal" => guides.is_empty() || guides.iter().any(|(r, _)| r.scope == GuideScope::Local),
        "guide.makeLocal" => guides.iter().any(|(r, _)| r.scope == GuideScope::Global),
        GUIDE_PROPERTIES => matches!(guides.as_slice(), [(r, g)] if guide_drag::editable(scene, *r, g)),
        "path.openCorner" => selection
            .on_curve_points(scene)
            .iter()
            .any(|&(s, n)| scene.path(s).is_some_and(|p| p.nodes.get(n).is_some_and(|node| node.on_curve() && !node.smooth) && !open_end(p, n))),
        "path.makeNodeFirst" => {
            let nodes = selection.on_curve_points(scene);
            !nodes.is_empty() && nodes.iter().all(|&(s, _)| scene.path(s).is_some_and(|p| p.closed))
        }
        "cornerComponent.decompose" => !selected_corners(scene, selection).is_empty(),
        "capComponent.add" => cap_nodes(scene, selection),
        "segmentComponent.add" => !selected_segments(scene, selection).is_empty(),
        "brush.add" => {
            !selected_segments(scene, selection).is_empty()
                || selection.on_curve_points(scene).iter().any(|&(s, n)| scene.path(s).is_some_and(|p| p.ends_segment(n)))
        }
        "cornerComponent.editGlyph" | "segmentComponent.editGlyph" | "brush.editGlyph" => edited_attachment(scene, selection) == Some(id),
        _ => match decompose_kind(id) {
            Some(kind) => !selected_attachments(scene, selection, kind).is_empty(),
            None => true,
        },
    }
}

/// The selected components the component section's item `id` acts on, by shape index: for the alignment and lock items
/// those whose state it changes, so that an item without any hides (Enable Automatic Alignment refuses a locked component,
/// and every one in a font that turns alignment off), for Flatten Components the unlocked nested ones. `None` for an
/// item of another section. Component
/// commands act on the foreground, so there are none while the background is edited.
pub fn component_targets(font: Option<&Font>, scene: &Scene, selection: &Selection, id: &str) -> Option<Vec<usize>> {
    let state = id.strip_prefix("component.")?;
    if !matches!(state, "setBaseGlyph" | "enableAutomaticAlignment" | "disableAutomaticAlignment" | "lock" | "unlock" | "flatten") {
        return None;
    }
    if scene.side == LayerSide::Background {
        return Some(Vec::new());
    }
    let aligned: BTreeSet<usize> =
        font.map(|f| aligned_components_with(f, scene.data(), &scene.glyph, &scene.layer).into_iter().map(|(i, _)| i).collect()).unwrap_or_default();
    let locked = |i: usize| matches!(scene.layer.shapes.get(i), Some(Shape::Component(c)) if c.info.locked);
    let alignment_off = font.is_some_and(|f| f.info.settings.disables_automatic_alignment == Some(true));
    let wanted = |i: &usize| match state {
        "enableAutomaticAlignment" => !alignment_off && !locked(*i) && !aligned.contains(i),
        "disableAutomaticAlignment" => aligned.contains(i),
        "lock" => !locked(*i) && !aligned.contains(i),
        "unlock" => locked(*i),
        "flatten" => {
            !locked(*i) && matches!((font, scene.layer.shapes.get(*i)), (Some(f), Some(Shape::Component(c))) if is_nested(f, &scene.layer, c))
        }
        _ => true,
    };
    Some(selected_components(&scene.layer, selection).into_iter().filter(wanted).collect())
}

/// The label the item shows in place of its command's; `None` for the command's own.
pub fn label(scene: &Scene, selection: &Selection, id: &str) -> Option<&'static str> {
    if id == "anchor.remove" {
        return Some(if selection.anchors.len() > 1 { "Delete Anchors" } else { "Delete Anchor" });
    }
    if matches!(id, "cornerComponent.editGlyph" | "segmentComponent.editGlyph" | "brush.editGlyph") {
        return Some("Edit Shape");
    }
    if id == doors::ADD {
        return Some("Add to Other Glyphs…");
    }
    if id == doors::REPLACE {
        return doors::kind(&scene.layer, scene.side, selection).map(doors::Kind::replaces);
    }
    if id != "path.reverseContours" {
        return None;
    }
    let spec = glyphcraft_engine::find_command(id)?;
    let chosen = selection_targets(scene, selection, spec).contains_key("shapes");
    Some(if chosen { "Reverse Selected Contours" } else { "Reverse All Contours" })
}

/// Whether the item can run on what is selected; the reason when it cannot.
pub fn ready(scene: &Scene, selection: &Selection, id: &str) -> Result<(), String> {
    match one_layer(id) {
        "path.connectNodes" => {
            let ends = selection.on_curve_points(scene);
            let both_open = ends.iter().all(|&(s, n)| scene.path(s).is_some_and(|p| open_end(p, n)));
            if ends.len() == 2 && both_open { Ok(()) } else { Err("select two open ends of paths".into()) }
        }
        "path.closeOpenPaths" => {
            let open = target_paths(scene, selection).iter().any(|p| !p.closed && p.nodes.iter().filter(|n| n.on_curve()).count() >= 2);
            if open { Ok(()) } else { Err("none of the selected paths is open".into()) }
        }
        "path.toggleSuperSmooth" if bends(scene, selection).is_empty() => Err("only a node between two curves can be super-smooth".into()),
        "component.decompose" => {
            let locked = |i: &usize| matches!(scene.layer.shapes.get(*i), Some(Shape::Component(c)) if c.info.locked);
            if selection.shapes.iter().any(locked) { Err("a selected component is locked: unlock it to decompose it".into()) } else { Ok(()) }
        }
        _ => Ok(()),
    }
}

/// Of each selected node that can be super-smooth or is, whether it is. A node that became one of a line stays marked.
fn bends(scene: &Scene, selection: &Selection) -> Vec<bool> {
    let bend = |(shape, node): (usize, usize)| {
        let path = scene.path(shape)?;
        let marked = path.nodes.get(node)?.is_super_smooth();
        (marked || path.joint(node).is_some()).then_some(marked)
    };
    selection.on_curve_points(scene).into_iter().filter_map(bend).collect()
}

/// Whether every selected node that can be super-smooth is, so that the item takes the state away.
pub fn super_smooth(scene: &Scene, selection: &Selection) -> bool {
    let bends = bends(scene, selection);
    !bends.is_empty() && bends.iter().all(|marked| *marked)
}

/// Whether every selected path has Reverse Paths on, so that the item turns it off.
pub fn paths_reversed(scene: &Scene, selection: &Selection) -> bool {
    let Some(spec) = glyphcraft_engine::find_command("path.setReversePaths") else { return false };
    let targets = selection_targets(scene, selection, spec);
    let shapes = targets.get("shapes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let reversed = |v: &Value| {
        let path = v.as_u64().and_then(|i| usize::try_from(i).ok()).and_then(|i| scene.path(i));
        path.is_some_and(|p| p.info.attrs.reverse_paths)
    };
    !shapes.is_empty() && shapes.iter().all(reversed)
}

/// Whether a checkable item shows its check mark; `None` for an item that is not checkable.
pub fn checked(scene: &Scene, selection: &Selection, id: &str) -> Option<bool> {
    match id {
        "glyph.toggleLocked" => Some(scene.locked),
        "path.setReversePaths" => Some(paths_reversed(scene, selection)),
        "path.toggleSuperSmooth" => Some(super_smooth(scene, selection)),
        "guide.toggleMeasurement" => {
            let shown: Vec<bool> = selection.guides.iter().filter_map(|&r| guide_drag::guide(scene, r)).map(|g| g.show_measurement).collect();
            Some(!shown.is_empty() && shown.iter().all(|&s| s))
        }
        _ => None,
    }
}

/// Whether exactly two on-curve nodes are selected and they are the two ends of one straight segment, where a cap
/// sits.
fn cap_nodes(scene: &Scene, selection: &Selection) -> bool {
    let &[(sa, a), (sb, b)] = selection.on_curve_points(scene).as_slice() else { return false };
    if sa != sb {
        return false;
    }
    let Some(path) = scene.path(sa) else { return false };
    path.segments().iter().any(|seg| seg.handles.is_empty() && ((seg.start == a && seg.end == b) || (seg.start == b && seg.end == a)))
}

/// The attachment kind a Decompose item acts on, other than corners.
pub fn decompose_kind(id: &str) -> Option<AttachmentKind> {
    match id {
        "capComponent.decompose" => Some(AttachmentKind::Cap),
        "segmentComponent.decompose" => Some(AttachmentKind::Segment),
        "brush.decompose" => Some(AttachmentKind::Brush),
        _ => None,
    }
}

/// The command that edits the glyph of the selected attachment, where one alone is selected.
fn edited_attachment(scene: &Scene, selection: &Selection) -> Option<&'static str> {
    match attachment::items(scene, selection).as_slice() {
        [Item::Hint(only)] => scene.layer.info.hints.get(*only).and_then(attachment::kind).map(|kind| kind.edits().0),
        _ => None,
    }
}

/// The selected caps, segment components or brushes (by `kind`) and those on the selected nodes, by hint index: a cap
/// on either of its nodes, the others on the node that ends their segment.
pub fn selected_attachments(scene: &Scene, selection: &Selection, kind: AttachmentKind) -> Vec<usize> {
    let mut out = attachment::selected(scene, selection, kind);
    let points: Vec<(usize, usize)> = selection.points.iter().copied().collect();
    match kind {
        AttachmentKind::Cap => out.extend(caps_on_nodes(&scene.layer, &points).into_iter().map(|(i, _)| i)),
        AttachmentKind::Segment | AttachmentKind::Brush => {
            out.extend(segments_on_nodes(&scene.layer, &points, kind == AttachmentKind::Brush).into_iter().map(|(i, _)| i));
        }
        AttachmentKind::Corner => out.extend(selected_corners(scene, selection)),
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The selected corner components and those on the selected nodes, by hint index.
pub fn selected_corners(scene: &Scene, selection: &Selection) -> Vec<usize> {
    let mut out = glyphcraft_tools::attachment::selected_corners(scene, selection);
    out.extend(corners_on_nodes(&scene.layer, &selection.points));
    out.sort_unstable();
    out.dedup();
    out
}

/// The corner component hints of `layer` that sit on one of `points`, by hint index.
fn corners_on_nodes(layer: &Layer, points: &BTreeSet<(usize, usize)>) -> Vec<usize> {
    layer
        .info
        .hints
        .iter()
        .enumerate()
        .filter(|(_, h)| is_corner(h))
        .filter_map(|(i, h)| {
            let corner = corner_hint(h).ok().flatten()?;
            let CornerTarget::Node { shape, node } = corner.target else { return None };
            let Some(Shape::Path(path)) = layer.shapes.get(shape) else { return None };
            // The hint counts a closed path's nodes with the start node last.
            let len = path.nodes.len();
            let model = if path.closed && len > 0 { (node + 1) % len } else { node };
            points.contains(&(shape, model)).then_some(i)
        })
        .collect()
}
