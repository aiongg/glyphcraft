//! Path operations (M3.6): Remove Overlap and the boolean operations, Correct Path Direction,
//! Add and Force Extremes, Tidy up Paths, Simplify Path, Open Corner and Reconnect Nodes, Cut with Line (the
//! Knife tool's command), Erase (the Eraser's), conversion between cubic and quadratic curves, and Round Coordinates
//! (`docs/spec/03a-edit-view-drawing.md` §§ 8 and 12–15, `docs/spec/11-filters.md`,
//! `docs/spec/05-font-view.md` › Batch-Processing).
//!
//! Whole-layer commands take one `glyph` (with `layer`, `side` and target lists) or a `glyphs`
//! list with `layer` or `layers` (Font View). With `glyphs`, and in the all-masters forms, a
//! locked glyph and a layer the operation cannot finish are skipped and listed in `skipped`; with
//! one `glyph` they are errors.
//!
//! Tidy up Paths returns `incompatible`: the glyphs whose layers could interpolate before the run
//! and no longer can (`tidyUp.mayBreakCompatibility`). Round Coordinates returns the same key,
//! always empty.
//!
//! The geometry comes from `glyphcraft-pathops`. Each layer's operation runs through
//! [`po::run_with_time_limit`]: the boolean engine can take very long on rare inputs
//! (docs/plans/M3.md › M3.6, rule 8), so on native targets the operation runs on a worker thread
//! and a layer that takes longer than [`po::TIME_LIMIT`] is left as it was. Nodes carry a tag through
//! each operation, so a node that survives keeps its name, identifier, lock and user data, and a
//! result path keeps the attributes of the path it comes from.

pub use glyphcraft_engine_base::cmd::pathops::*;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use glyphcraft_geom::fit::smoothing_accuracy;
use glyphcraft_geom::{BezPath, Line, Point, Rect, Shape as _, Vec2, round_to_grid};
use glyphcraft_model::{
    Family, Font, Glyph, Layer, LayerPartsMut, LayerSide, MAX_COORDINATE, Master, Node, NodeId, NodeKind, Path, Shape, ShapeAttrs, ShapeId, Transform,
};
use glyphcraft_pathops::{self as po, BoolOp, MaskMode, OpenPaths, OrderRule, OverlapOptions, PathOpError, TIME_LIMIT, run_with_time_limit};
use serde_json::{Value, json};

use super::common::{Outcome, each_layer, grid, in_range, scope};
use super::contour_order;
use super::corner_helpers::handles_of;
use super::corner_made::{self, CornerKind};
use super::keep_marks::{Marks, as_drawn};
use super::keep_widths::{Level, MadeFrom};
use super::node::{Plan, group, is_together, segments_of_handles, undo_label, with_matched};
use super::stroke::{MASK_MODE_KEY, format_version, mask_mode};
use super::*;
use crate::interp_cache::InterpCache;
use crate::params::{Params, TargetKind as K, Targets, kind};
use crate::prelude::*;
use crate::{EngineError, Told};

/// Open Corner's overlap, as a share of the em, for a master without stems of either direction.
const DEFAULT_OVERLAP_SHARE: f64 = 0.04;
/// Largest Open Corner overlap a caller may give, in units.
pub(super) const MAX_OVERLAP: f64 = 10_000.0;
/// Range of the cubic-to-quadratic tolerance, in units.
const MIN_TOLERANCE: f64 = 0.001;
const MAX_TOLERANCE: f64 = 1_000.0;
/// The smoothing of Simplify Path when none is given.
const SMOOTHING: f64 = 25.0;
/// The keys that address things inside one layer; they go with one `glyph`.
const LIST_KEYS: [&str; 7] = ["points", "segments", "segment", "shapes", "anchors", "guides", "annotations"];

type Op<T> = std::result::Result<T, String>;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "path.removeOverlap",
            "Remove Overlap",
            ["Path"],
            Some("Cmd+Shift+O"),
            "{glyph: name, layer?: id (default the first master's), side?: \"foreground\" | \"background\", shapes?: [index] (default every path)} or {glyphs: [names], layer?: id | layers?: [ids]}, keepOpenPaths?: bool = true, keepContourOrder?: bool = true, ignoreLocks?: bool (default false). Merges the overlapping closed paths into outlines without overlaps (nonzero rule; new points on the grid); open paths and one-node paths stay as they are, and keepOpenPaths false deletes those among the paths. With keepContourOrder the result paths keep the order and start points of the paths they come from: a path that comes back unchanged takes its old place and start point, a merged path the place and start point of the first earlier path with a node on its top point, and the rest follow; without it they come in the engine's order. Small open corners are erased first when an export of the font erases them in every glyph. Components stay. A glyph in which a locked path would change is refused, or skipped with `glyphs`; with ignoreLocks locked paths are merged like the others. With `glyphs`, a locked glyph or a layer that cannot be done (one taking longer than 5 s included) is skipped and left as it was → {glyphs: [names], skipped: [{glyph, layer?, reason}], selection?: {glyph, layer, shapes} (one glyph: the result paths)}",
            has_doc,
            remove_overlap
        )
        .targets(&[K::Glyphs, K::Layer, K::Shapes]),
        cmd!(
            "path.removeOverlapForAllMasters",
            "Remove Overlap for All Masters",
            ["Path"],
            None,
            "{glyphs: [names] | glyph: name, keepOpenPaths?: bool = true, keepContourOrder?: bool = true, ignoreLocks?: bool = false} path.removeOverlap on every master layer of the glyphs. A glyph in which a locked path would change in one of them is left alone in all, listed in `skipped` (an error with one `glyph`); with ignoreLocks locked paths are merged like the others. A locked glyph is skipped (an error with one `glyph`); a layer that cannot be done is skipped and left as it was → {glyphs: [names], skipped: [{glyph, layer?, reason}]}",
            has_doc,
            remove_overlap_for_all_masters
        )
        .targets(&[K::Glyphs]),
        cmd!(
            "transform.booleanUnion",
            "Unite",
            [],
            None,
            "{glyph: name, layer?: id, side?, shapes?: [index] (default every path)} or {glyphs: [names], layer?: id | layers?: [ids]}, ignoreLocks?: bool (default false). Merges the closed paths into their combined outline (nonzero rule); open paths stay as they are. A glyph in which a locked path would change is refused, or skipped with `glyphs`; with ignoreLocks locked paths are combined like the others. With `glyphs`, a locked glyph or a layer that cannot be done is skipped → {glyphs, skipped, selection?: {glyph, layer, shapes}}",
            has_doc,
            boolean_union
        )
        .targets(&[K::Glyphs, K::Layer, K::Shapes]),
        cmd!(
            "transform.booleanSubtract",
            "Subtract",
            [],
            None,
            "{glyph: name, layer?: id, side?, shapes?: [index], among?: bool = false} or {glyphs: [names], layer?: id | layers?: [ids]}, ignoreLocks?: bool (default false). Cuts the closed paths in `shapes` out of the other closed paths of the layer. Two or more `shapes` that reach no other closed path are combined with each other: the frontmost (the last one) is cut out of those behind it. With `among` the paths in `shapes`, two or more, are combined with each other in any case and no other path takes part. Without `shapes`, the frontmost closed path is cut out of the rest. Each group is merged first. A path that overlaps none of the other side stays as it is; when none does, nothing changes and the command is refused. Needs closed paths on both sides; with `glyphs` a layer without them is skipped. A glyph in which a locked path would change is refused, or skipped with `glyphs`; with ignoreLocks locked paths are combined like the others. → {glyphs, skipped, selection?: {glyph, layer, shapes}}",
            has_doc,
            boolean_subtract
        )
        .targets(&[K::Glyphs, K::Layer, K::Shapes]),
        cmd!(
            "transform.booleanIntersect",
            "Intersect",
            [],
            None,
            "{glyph: name, layer?: id, side?, shapes?: [index], among?: bool = false} or {glyphs: [names], layer?: id | layers?: [ids]}, ignoreLocks?: bool (default false). Keeps the area where the closed paths in `shapes` and the other closed paths overlap. Two or more `shapes` that reach no other closed path are combined with each other, the frontmost (the last one) with those behind it. With `among` the paths in `shapes`, two or more, are combined with each other in any case and no other path takes part. Without `shapes`, the frontmost closed path plays the selected part. A path that overlaps none of the other side stays as it is; when none does, nothing changes and the command is refused. Needs closed paths on both sides; with `glyphs` a layer without them is skipped. A glyph in which a locked path would change is refused, or skipped with `glyphs`; with ignoreLocks locked paths are combined like the others. → {glyphs, skipped, selection?: {glyph, layer, shapes}}",
            has_doc,
            boolean_intersect
        )
        .targets(&[K::Glyphs, K::Layer, K::Shapes]),
        cmd!(
            "transform.booleanExclude",
            "Exclude",
            [],
            None,
            "{glyph: name, layer?: id, side?, shapes?: [index], among?: bool = false} or {glyphs: [names], layer?: id | layers?: [ids]}, ignoreLocks?: bool (default false). Keeps the area of the closed paths in `shapes` and of the other closed paths, without the area where the two overlap. Which paths are set against which is as for transform.booleanSubtract, `among` too. A path that overlaps none of the other side stays as it is; when none does, nothing changes and the command is refused. Needs closed paths on both sides; with `glyphs` a layer without them is skipped. A glyph in which a locked path would change is refused, or skipped with `glyphs`; with ignoreLocks locked paths are combined like the others. → {glyphs, skipped, selection?: {glyph, layer, shapes}}",
            has_doc,
            boolean_exclude
        )
        .targets(&[K::Glyphs, K::Layer, K::Shapes]),
        cmd!(
            "path.correctPathDirection",
            "Correct Path Direction",
            ["Path"],
            Some("Cmd+Shift+R"),
            "{glyph: name, layer?: id, side?} or {glyphs: [names], layer?: id | layers?: [ids]}. Outer closed paths run counter-clockwise and counters clockwise, by nesting; each closed path starts at its lowest, then leftmost, on-curve node; paths and components are sorted from the bottom left to the top right, by the sum of the coordinates of the bottom-left corner of their bounds. Open paths keep their direction → {glyphs, skipped, selection?: {glyph, layer}}",
            has_doc,
            correct_path_direction
        )
        .targets(&[K::Glyphs, K::Layer]),
        cmd!(
            "path.correctPathDirectionForAllMasters",
            "Correct Path Direction for All Masters",
            ["Path"],
            Some("Cmd+Alt+Shift+R"),
            "{glyphs: [names] | glyph: name} path.correctPathDirection on every master layer and every intermediate and alternate layer of the glyphs; other layers are left alone. A locked glyph is skipped (an error with one `glyph`) → {glyphs, skipped: [{glyph, layer?, reason}]}",
            has_doc,
            correct_path_direction_for_all_masters
        )
        .targets(&[K::Glyphs]),
        cmd!(
            "path.addExtremes",
            "Add Extremes",
            ["Path"],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], shapes?: [index], minSegment?: units, allMasters?: bool = false} or {glyphs: [names], layer?: id | layers?: [ids], minSegment?: units, allMasters?: bool}. Adds a node at each horizontal and vertical extreme of the segments whose two end nodes are in `points`, of the paths in `shapes`, or of every path; skips an extreme closer than 3 units, or than both 10 units and a tenth of the segment's chord, to a segment end or to the extreme before it (the check for missing extremes reports the same ones). First, a smooth node between two cubics within 2 units or 1% of the curve's chord of an extreme moves onto it when the refitted curves stay within half a unit, and any other node within 2 units and 2° of an extreme gets its handles made exactly horizontal or vertical. New nodes are smooth and on the grid. With `minSegment` (units, 0 or more) that distance replaces the rule: an extreme closer than it to a segment end or the extreme before is skipped. With `allMasters: true` it works on every master, intermediate and alternate layer of the glyphs: those that are built the same get the same nodes, one without an extreme of its own there at the same share of the curve; `points` and `shapes` then name a part of `layer` → {glyphs, skipped, selection?: {glyph, layer, shapes}}",
            has_doc,
            add_extremes
        )
        .targets(&[K::Glyphs, K::Layer, K::Points, K::Shapes]),
        cmd!(
            "path.forceExtremes",
            "Force Extremes",
            ["Path"],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], shapes?: [index], allMasters?: bool = false} or {glyphs: [names], layer?: id | layers?: [ids], allMasters?: bool}. path.addExtremes without the short-segment exception: every extreme that rounds to a new point gets a node (takes no `minSegment`) → {glyphs, skipped, selection?: {glyph, layer, shapes}}",
            has_doc,
            force_extremes
        )
        .targets(&[K::Glyphs, K::Layer, K::Points, K::Shapes]),
        cmd!(
            "path.addInflections",
            "Add Inflections",
            ["Path"],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], shapes?: [index]} or {glyphs: [names], layer?: id | layers?: [ids]}. Adds a smooth node at each inflection of the cubic segments whose two end nodes are in `points`, of the paths in `shapes`, or of every path, splitting each segment there without changing the outline (new points on the grid). An inflection within 1 unit of a segment end gets no node → {glyphs, skipped, selection?: {glyph, layer, shapes}}",
            has_doc,
            add_inflections
        )
        .targets(&[K::Glyphs, K::Layer, K::Points, K::Shapes]),
        cmd!(
            "path.tidyUpPaths",
            "Tidy up Paths",
            ["Path"],
            Some("Cmd+Shift+T"),
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], shapes?: [index], straighten?: units (0 to 100, default 0), allMasters?: bool = false} or {glyphs: [names], layer?: id | layers?: [ids], straighten?, allMasters?}. On the nodes in `points`, the paths in `shapes`, or every path: straight curves become lines when either end node is selected (with `straighten`, also curves that stray less than that many units from the line between their ends), a node on the one before it is merged into it, a node on the line between its on-curve neighbors is removed when its segments run along that line (lines, or curves whose handles lie on it), and each node becomes smooth when a curve meets it and its directions are within 1°, else a corner. With `allMasters` every master, intermediate and alternate layer is tidied. Layers built the same that are tidied together, by `allMasters` or `layers`, stay so: a curve becomes a line, and a node goes, only where that is so in each of them. On one layer, removing points can break compatibility with other masters: `incompatible` lists the glyphs whose layers could interpolate before and no longer can → {glyphs, skipped, incompatible: [names], selection?: {glyph, layer, shapes}}",
            has_doc,
            tidy_up_paths
        )
        .targets(&[K::Glyphs, K::Layer, K::Points, K::Shapes]),
        cmd!(
            "path.tidyUpPathsForAllMasters",
            "Tidy up Paths for All Masters",
            ["Path"],
            Some("Cmd+Alt+Shift+T"),
            "{glyphs: [names] | glyph: name} path.tidyUpPaths with `allMasters` on every path of the glyphs. A locked glyph is skipped (an error with one `glyph`) → {glyphs, skipped: [{glyph, layer?, reason}], incompatible: [names]}",
            has_doc,
            tidy_up_paths_for_all_masters
        )
        .targets(&[K::Glyphs]),
        cmd!(
            "path.simplify",
            "Simplify Path…",
            ["Path"],
            None,
            "{glyph: name, layer?: id, side?, shapes?: [index] (default every path)} or {glyphs: [names], layer?: id | layers?: [ids]}, smoothing?: 0 to 100 (default 25), tolerance?: units, more than 0 and at most 100 (instead of `smoothing`: how far a curve may move; smoothing 0 gives 0.5, 25 gives 1 and 100 gives 8 thousandths of the em). Draws the curves again with as few nodes as stay near them. Corners, straight segments, the ends of an open path and the first node of a closed one stay, and so do strokes and locked paths. cornerAngle?: 1 to 60 degrees, from which turn a corner stays; with it, straight pieces up to a twentieth of the em that turn by less are drawn again as curves. New points on the grid. Removing nodes can break compatibility with other masters: `incompatible` lists the glyphs whose layers could interpolate before and no longer can → {glyphs, skipped, incompatible: [names], selection?: {glyph, layer, shapes}}",
            has_doc,
            simplify
        )
        .targets(&[K::Glyphs, K::Layer, K::Shapes]),
        cmd!(
            "path.openCorner",
            "Open Corner",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]] (corner nodes; a handle stands for its segment), segments?: [[shape, node]] (both end nodes), overlap?: number | [x, y] (default half the master's first vertical and first horizontal stem; 4% of the em without stems)} turns each corner node into two nodes whose segments go on past the corner and cross in a small triangle. Smooth nodes, open path ends and nearly straight corners are left alone → {selection: {glyph, layer, points}} (the new nodes)",
            has_doc,
            open_corner
        )
        .targets(&[K::Layer, K::Points, K::Segments])
        .context(&["canvas.node", "canvas.segment"]),
        cmd!(
            "path.reconnectNodes",
            "Reconnect Nodes",
            [],
            None,
            "{glyph: name, layer?: id, side?, points: [[shape, node]] (an even number of on-curve nodes)} pairs the nodes, nearest first. The two nodes of an open corner become one corner node again; any other pair is rewired: the path into each node continues along the path out of the other, which joins two paths or splits one → {selection: {glyph, layer, points}}",
            has_doc,
            reconnect_nodes
        )
        .targets(&[K::Layer, K::Points])
        .context(&["canvas.node"]),
        cmd!(
            "path.cutWithLine",
            "Cut with Line",
            [],
            None,
            "{glyph: name, layer?: id, side?, from: [x, y], to: [x, y], shapes?: [index] (default every path)} cuts the paths the line crosses: closed paths are closed again along the line (pieces of overlapping paths join one another, each on its side of the line; a stretch where the line ends inside a shape is not cut); open paths are split. New points on the grid → {selection: {glyph, layer, points} (the nodes made on the line), warnings?: [text] (the line crosses components, which are not cut)}",
            has_doc,
            cut_with_line
        )
        .targets(&[K::Layer, K::Shapes]),
        cmd!(
            "path.erase",
            "Erase",
            [],
            None,
            "{glyph: name, layer?: id, side?, way: [[x, y]] (the positions of the eraser, 1 to 20,000), size: 1 to 1000 units across, square?: bool = false (a circle), tolerance?: units = 1 (how closely the way is followed), shapes?: [index] (default every path), matchLayers?: bool = false (the same area in every matching master, intermediate and alternate layer)}. Takes the area an eraser covers on its way out of the paths. A closed path stays closed, a piece cut off becomes a path of its own, and a path wholly covered goes; an open path is cut where the eraser passes and loses that part. New points on the grid. Locked paths and components stay. Nothing covered: nothing changes → {changed: bool, selection: {glyph, layer, shapes} (with `shapes`, what is left of them), matched?, skipped?}",
            has_doc,
            erase
        )
        .targets(&[K::Layer, K::Shapes]),
        cmd!(
            "path.convertToCubic",
            "Convert to Cubic",
            ["Path", "Convert"],
            None,
            "{glyph: name, layer?: id, side?} or {glyphs: [names], layer?: id | layers?: [ids]} or {glyphs | glyph, allMasters: true}. Rewrites every quadratic segment as cubic ones, exactly: a spline with several off-curve points gets a smooth node at each implied point; coordinates are not rounded → {glyphs, skipped, segments: count}",
            has_doc,
            convert_to_cubic
        )
        .targets(&[K::Glyphs, K::Layer]),
        cmd!(
            "path.convertToQuadratic",
            "Convert to Quadratic",
            ["Path", "Convert"],
            None,
            "{glyph: name, layer?: id, side?} or {glyphs: [names], layer?: id | layers?: [ids]} or {glyphs | glyph, allMasters: true}, tolerance?: units (0.001 to 1000; default 0.001 em, the compiler's), mixed?: bool. Rewrites every cubic segment as a quadratic spline within the tolerance; new off-curve points on the grid. With mixed, a cubic that one quadratic curve cannot replace stays cubic. With allMasters, the master layers with contours are converted together and stay compatible when their contours have the same node structure, else each alone → {glyphs, skipped, segments: count}",
            has_doc,
            convert_to_quadratic
        )
        .targets(&[K::Glyphs, K::Layer]),
        cmd!(
            "path.roundCoordinates",
            "Round Coordinates",
            ["Path"],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]]} or {glyphs: [names], layer?: id | layers?: [ids]} or {glyphs | glyph, allMasters: true}. Moves every node, handle, anchor and component offset to the nearest point of the font's grid (whole units when the font has no grid). With `points` or `segments` it moves only those nodes, the handles next to each on-curve one, and every node of each segment; anchors and components stay. `incompatible` lists the glyphs whose layers could interpolate before and no longer can (as Tidy up Paths); `collapsed` lists the handles rounding moved onto the on-curve node next to them, which were not there before → {glyphs, skipped, incompatible: [names], collapsed: [{glyph, layer, shape, node}]}",
            has_doc,
            round_coordinates
        )
        .targets(&[K::Glyphs, K::Layer, K::Points, K::Segments]),
        cmd!(
            "path.roundCoordinatesForAllMasters",
            "Round Coordinates for All Masters",
            ["Path"],
            None,
            "{glyphs: [names] | glyph: name} path.roundCoordinates on every master layer of the glyphs. A locked glyph is skipped (an error with one `glyph`) → {glyphs, skipped, incompatible: [names], collapsed: [{glyph, layer, shape, node}]}",
            has_doc,
            round_coordinates_for_all_masters
        )
        .targets(&[K::Glyphs]),
    ]
}

// ── Contours in, paths out ──────────────────────────────────────────────────────────────────────

/// What a command selects after it ran on one layer: nodes, or whole paths.
#[derive(Default)]
struct Picked {
    points: Vec<(usize, usize)>,
    shapes: Vec<usize>,
    /// The paths were combined with each other, and that changed them ([`note_merged`]).
    merged: bool,
    /// The paths that took part, by their places among the shapes before.
    took: Vec<usize>,
}

/// The form of its paths an operation reads ([`glyphcraft_model::super_smooth`]).
#[derive(Clone, Copy, PartialEq)]
enum Reads {
    /// [`Path::resolved`]: the operation makes a new outline.
    Outline,
    /// [`Path::settled`]: it rewrites part of each path and keeps its look, on the grid of this step.
    Look(f64),
}

/// The paths of one layer side that take part in an operation, as contours whose nodes are tagged
/// with their place.
struct Input {
    /// The shape index of each contour.
    slots: Vec<usize>,
    /// The paths as the operation reads them.
    paths: Vec<Path>,
    /// Those of them that are drawn with super-smooth nodes, as they are drawn, by contour.
    drawn: BTreeMap<usize, Path>,
    contours: Vec<po::Contour>,
    /// For each tag, the contour and node it was given to.
    origin: Vec<(usize, usize)>,
    /// The grid's step; 0 for [`Reads::Outline`], whose paths have no marks.
    step: f64,
}

impl Input {
    fn new(shapes: &[Shape], reads: Reads, take: impl Fn(usize) -> bool) -> Self {
        let step = if let Reads::Look(step) = reads { step } else { 0.0 };
        let mut input = Self { slots: Vec::new(), paths: Vec::new(), drawn: BTreeMap::new(), contours: Vec::new(), origin: Vec::new(), step };
        for (i, shape) in shapes.iter().enumerate() {
            let Shape::Path(path) = shape else { continue };
            if !take(i) {
                continue;
            }
            let c = input.contours.len();
            if path.has_super_smooth() {
                input.drawn.insert(c, path.clone());
            }
            let path = match reads {
                Reads::Outline => path.resolved(),
                Reads::Look(_) => path.settled(),
            };
            let mut nodes = Vec::with_capacity(path.nodes.len());
            for (k, n) in path.nodes.iter().enumerate() {
                nodes.push(po::Node { point: n.point(), kind: po_kind(n.kind), smooth: n.smooth, tag: Some(input.origin.len()) });
                input.origin.push((c, k));
            }
            input.slots.push(i);
            input.contours.push(po::Contour::new(path.closed, nodes));
            input.paths.push(path.into_owned());
        }
        input
    }

    /// The path of the contour `c` as it was drawn.
    fn before(&self, c: usize) -> Option<&Path> {
        self.drawn.get(&c).or_else(|| self.paths.get(c))
    }

    /// Gives the result paths their super-smooth nodes back: those the operation left as they were, and with [`Reads::Look`] those
    /// that still have a meaning. Looks after the widths along their strokes too. `from` has the contours that each of `paths` was
    /// made from.
    fn put_marks(&self, paths: &mut [(usize, Path)], from: Vec<MadeFrom>) {
        let marks = Marks::of(self.drawn.values()).with_widths(&self.paths);
        if self.drawn.is_empty() && marks.is_empty() {
            return;
        }
        marks.put_from(from.into_iter().chain(std::iter::repeat(None)).zip(paths.iter_mut().map(|(_, path)| path)).collect(), self.step);
        let mut taken = BTreeSet::new();
        for (source, path) in paths {
            // The path it comes from first: another one can have the same nodes.
            let own = self.drawn.get_key_value(&*source);
            let same = own.into_iter().chain(&self.drawn).filter(|(c, _)| !taken.contains(*c));
            let same = same.filter_map(|(c, drawn)| Some((*c, self.paths.get(*c)?, drawn))).find(|(_, read, drawn)| as_drawn(path, read, drawn));
            taken.extend(same.map(|(c, ..)| c));
        }
    }
}

/// What an operation gives back.
struct Done {
    /// Each result contour with the input contour it comes from; `None`: the one its first tagged
    /// node comes from.
    contours: Vec<(Option<usize>, po::Contour)>,
    /// Nodes to select, as (result contour, node).
    selection: Vec<(usize, usize)>,
    /// The contours were combined with each other: nodes that another one covers went, and crossings came.
    merged: bool,
    /// The input contours that only cut the others, as masks do. No result looks like them.
    cutters: BTreeSet<usize>,
    /// For each result contour the input contour whose fill and stroke it has, where the operation says it. Empty: it is worked out.
    looks: Vec<Option<usize>>,
}

impl Done {
    fn merged(contours: Vec<po::Contour>) -> Self {
        Self {
            contours: contours.into_iter().map(|c| (None, c)).collect(),
            selection: Vec::new(),
            merged: true,
            cutters: BTreeSet::new(),
            looks: Vec::new(),
        }
    }

    fn cut_by(self, cutters: BTreeSet<usize>) -> Self {
        Self { cutters, ..self }
    }

    fn in_place(contours: Vec<po::Contour>) -> Self {
        Self {
            contours: contours.into_iter().enumerate().map(|(i, c)| (Some(i), c)).collect(),
            selection: Vec::new(),
            merged: false,
            cutters: BTreeSet::new(),
            looks: Vec::new(),
        }
    }

    /// The contours of `input` that each result was made from: the one stated, and those its nodes come from. Any of them where
    /// they were combined, since a part between two crossings has no node of its own.
    fn from(&self, input: &Input) -> Vec<MadeFrom> {
        let from = |(source, contour): &(Option<usize>, po::Contour)| -> MadeFrom {
            let nodes = contour.nodes.iter().filter_map(|n| input.origin.get(n.tag?)).map(|(c, _)| *c);
            (!self.merged).then(|| nodes.chain(*source).collect())
        };
        self.contours.iter().map(from).collect()
    }

    fn rewired(r: po::Rewired) -> Self {
        Self {
            contours: r.sources.into_iter().map(Some).zip(r.contours).collect(),
            selection: r.selection,
            merged: false,
            cutters: BTreeSet::new(),
            looks: Vec::new(),
        }
    }
}

fn po_kind(k: NodeKind) -> po::NodeKind {
    match k {
        NodeKind::Line => po::NodeKind::Line,
        NodeKind::Curve => po::NodeKind::Curve,
        NodeKind::QCurve => po::NodeKind::QCurve,
        NodeKind::OffCurve => po::NodeKind::OffCurve,
    }
}

fn model_kind(k: po::NodeKind) -> NodeKind {
    match k {
        po::NodeKind::Line => NodeKind::Line,
        po::NodeKind::Curve => NodeKind::Curve,
        po::NodeKind::QCurve => NodeKind::QCurve,
        po::NodeKind::OffCurve => NodeKind::OffCurve,
    }
}

/// The result contours as model paths, each with the input contour it belongs to. A node that
/// survived keeps the data of the node it was; a path keeps the data of the path it comes from.
/// An identifier goes to the first copy only. A contour that comes from none and that no node survived into, such as a counter
/// between crossing bars, is a new path: with the id of another one its nodes would pass for the nodes of that.
fn to_paths(input: &Input, done: &Done) -> Op<Vec<(usize, Path)>> {
    let mut used_tags = HashSet::new();
    let mut used_paths = HashSet::new();
    let mut out = Vec::with_capacity(done.contours.len());
    let sources: Vec<usize> = done
        .contours
        .iter()
        .map(|(source, contour)| {
            let tagged = contour.nodes.iter().find_map(|n| n.tag).and_then(|t| input.origin.get(t)).map(|&(c, _)| c);
            source.filter(|s| *s < input.paths.len()).or(tagged).unwrap_or(0)
        })
        .collect();
    // Contours that touch in a node both have it. It is the one of the contour that its own path became, else of the first.
    let mut homes: HashMap<usize, usize> = HashMap::new();
    for own in [true, false] {
        for (at, ((_, contour), source)) in done.contours.iter().zip(&sources).enumerate() {
            for t in contour.nodes.iter().filter_map(|n| n.tag) {
                if !own || input.origin.get(t).is_some_and(|(c, _)| c == source) {
                    homes.entry(t).or_insert(at);
                }
            }
        }
    }
    for (at, ((stated, contour), source)) in done.contours.iter().zip(sources).enumerate() {
        let mut nodes = Vec::with_capacity(contour.nodes.len());
        let mut keeps_a_node = false;
        for n in &contour.nodes {
            if !(in_range(n.point.x) && in_range(n.point.y)) {
                return Err(format!("the result has a coordinate beyond ±{MAX_COORDINATE}"));
            }
            // `+ 0.0` turns a negative zero into zero.
            let mut m = Node::new(n.point.x + 0.0, n.point.y + 0.0, model_kind(n.kind));
            m.smooth = n.smooth && n.kind != po::NodeKind::OffCurve;
            let old = n.tag.and_then(|t| {
                let &(c, k) = input.origin.get(t)?;
                Some((t, input.paths.get(c)?.nodes.get(k)?))
            });
            if let Some((t, old)) = old {
                // `homes` has a tag until its node is taken.
                if old.on_curve() == m.on_curve() && homes.get(&t) == Some(&at) {
                    m.id = old.id;
                    homes.remove(&t);
                    keeps_a_node = true;
                }
                m.tangent = old.tangent && m.smooth;
                m.locked = old.locked;
                m.orientation = old.orientation;
                m.info = old.info.clone();
                if !used_tags.insert(t) && m.info.identifier.is_some() {
                    m.info.identifier = None;
                }
            }
            nodes.push(m);
        }
        let mut path = Path::new(contour.closed, nodes);
        if let Some(old) = input.paths.get(source) {
            path.id = if stated.is_some() || keeps_a_node { old.id } else { ShapeId::ANEW };
            path.info = old.info.clone();
            path.extra = old.extra.clone();
            if !used_paths.insert(source) && path.info.identifier.is_some() {
                path.info.identifier = None;
            }
        }
        path.to_bez()?;
        out.push((source, path));
    }
    if done.merged {
        look_like_the_front(input, done, &mut out);
    }
    Ok(out)
}

/// Gives each path that was combined of several the fill, the stroke and the other attributes of the front one of them. A hole is
/// painted with the shape around it, so it takes those of that shape.
fn look_like_the_front(input: &Input, done: &Done, paths: &mut [(usize, Path)]) {
    let attrs = |c: usize| input.paths.get(c).map(|path| &path.info.attrs);
    if (1..input.paths.len()).all(|c| attrs(c) == attrs(0)) {
        return;
    }
    if !done.looks.is_empty() {
        for ((_, path), look) in paths.iter_mut().zip(&done.looks) {
            if let Some(look) = look.and_then(attrs) {
                path.info.attrs = look.clone();
            }
        }
        return;
    }
    let area = |path: &Path| path.to_bez().ok().filter(|_| path.closed).map(|bez| (bez.bounding_box(), bez));
    let start = |path: &Path| path.nodes.iter().find(|n| n.on_curve()).map(Node::point);
    let inside = |of: &Option<(Rect, BezPath)>, at: Option<Point>| {
        at.zip(of.as_ref()).is_some_and(|(at, (bounds, bez))| bounds.contains(at) && bez.contains(at))
    };
    let was: Vec<_> = input.paths.iter().map(|path| (area(path), start(path))).collect();
    // One that took no part stays as it is, and says nothing about the others.
    let made = |(at, (_, path)): (usize, &(usize, Path))| {
        let stays = done.contours.get(at).is_some_and(|(stated, _)| stated.is_some());
        if stays { (None, None) } else { (area(path), start(path)) }
    };
    let now: Vec<_> = paths.iter().enumerate().map(made).collect();
    // The smallest contour around another one, and how many there are.
    let around = |at: usize, point: Option<Point>| {
        let all = now.iter().enumerate().filter(|(other, (area, _))| *other != at && inside(area, point));
        let size = |other: usize| now.get(other).and_then(|(area, _)| Some(area.as_ref()?.0.area())).unwrap_or(f64::MAX);
        let all: Vec<usize> = all.map(|(other, _)| other).collect();
        (all.len(), all.into_iter().min_by(|a, b| size(*a).total_cmp(&size(*b))))
    };
    let looks: Vec<Option<usize>> = done
        .contours
        .iter()
        .zip(&now)
        .map(|((stated, contour), (area, start))| {
            if stated.is_some() {
                return *stated;
            }
            let nodes: BTreeSet<usize> = contour.nodes.iter().filter_map(|n| input.origin.get(n.tag?)).map(|(c, _)| *c).collect();
            let of = |(c, (whole, point)): (usize, &(Option<(Rect, BezPath)>, Option<Point>))| {
                let part = nodes.contains(&c) || inside(area, *point) || inside(whole, *start);
                (part && !done.cutters.contains(&c)).then_some(c)
            };
            was.iter().enumerate().filter_map(of).next_back()
        })
        .collect();
    for (at, ((_, path), (_, start))) in paths.iter_mut().zip(&now).enumerate() {
        let (depth, outer) = around(at, *start);
        let own = looks.get(at).copied().flatten();
        let hole = if depth % 2 == 1 { outer.and_then(|outer| looks.get(outer).copied().flatten()) } else { None };
        if let Some(look) = hole.or(own).and_then(attrs)
            && *look != path.info.attrs
        {
            path.info.attrs = look.clone();
        }
    }
}

/// Puts `paths` in place of the input's paths: each where the path it comes from was, in order;
/// shapes that took no part keep their order around them. Returns each path's new index.
fn place(shapes: &mut Vec<Shape>, input: &Input, paths: Vec<(usize, Path)>) -> Vec<usize> {
    let count = paths.len();
    let mut buckets: Vec<Vec<(usize, Path)>> = (0..input.slots.len()).map(|_| Vec::new()).collect();
    let mut orphans = Vec::new();
    for (r, (source, path)) in paths.into_iter().enumerate() {
        match buckets.get_mut(source) {
            Some(b) => b.push((r, path)),
            None => orphans.push((r, path)),
        }
    }
    let slot_of: HashMap<usize, usize> = input.slots.iter().enumerate().map(|(c, &s)| (s, c)).collect();
    let mut index = vec![0; count];
    let mut out = Vec::with_capacity(shapes.len().saturating_add(count));
    let mut put = |out: &mut Vec<Shape>, r: usize, path: Path| {
        if let Some(i) = index.get_mut(r) {
            *i = out.len();
        }
        out.push(Shape::Path(path));
    };
    for (j, shape) in std::mem::take(shapes).into_iter().enumerate() {
        let bucket = match slot_of.get(&j) {
            Some(&c) => buckets.get_mut(c),
            None => None,
        };
        match bucket {
            Some(bucket) => {
                for (r, path) in bucket.drain(..) {
                    put(&mut out, r, path);
                }
            }
            None => out.push(shape),
        }
    }
    for (r, path) in orphans {
        put(&mut out, r, path);
    }
    *shapes = out;
    index
}

/// Runs `job` on the input's contours within `limit` and puts the result in place of the input's
/// paths in `shapes`. `Ok(None)` when no path takes part; nothing changes when the job fails.
fn apply(
    shapes: &mut Vec<Shape>,
    input: Input,
    limit: Duration,
    job: impl FnOnce(Vec<po::Contour>) -> std::result::Result<Done, PathOpError> + Send + 'static,
) -> Op<Option<Picked>> {
    Ok(apply_with(shapes, input, limit, |contours| Ok((job(contours)?, ())))?.map(|(picked, ())| picked))
}

/// [`apply`] of a job that has more to say than its contours.
fn apply_with<T: Send + 'static>(
    shapes: &mut Vec<Shape>,
    input: Input,
    limit: Duration,
    job: impl FnOnce(Vec<po::Contour>) -> std::result::Result<(Done, T), PathOpError> + Send + 'static,
) -> Op<Option<(Picked, T)>> {
    apply_ordered(shapes, input, limit, job, false)
}

/// [`apply_with`] that, with `keep_order`, puts the closed result paths back in the order of the
/// closed input paths with their start points ([`in_earlier_order`]).
fn apply_ordered<T: Send + 'static>(
    shapes: &mut Vec<Shape>,
    mut input: Input,
    limit: Duration,
    job: impl FnOnce(Vec<po::Contour>) -> std::result::Result<(Done, T), PathOpError> + Send + 'static,
    keep_order: bool,
) -> Op<Option<(Picked, T)>> {
    if input.contours.is_empty() {
        return Ok(None);
    }
    let contours = std::mem::take(&mut input.contours);
    let (done, more) = run_with_time_limit(limit, move || job(contours)).map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let mut paths = to_paths(&input, &done)?;
    let mut from = done.from(&input);
    if keep_order {
        paths = in_earlier_order(&input, paths);
        // They are in another order now.
        from.clear();
    }
    input.put_marks(&mut paths, from);
    let as_before =
        |paths: &[(usize, Path)]| paths.len() == input.paths.len() && paths.iter().enumerate().all(|(c, (_, path))| input.before(c) == Some(path));
    let merged = done.merged && !as_before(&paths);
    let index = place(shapes, &input, paths);
    let points = done.selection.iter().filter_map(|&(r, k)| index.get(r).map(|&s| (s, k))).collect();
    let mut made = index;
    made.sort_unstable();
    Ok(Some((Picked { points, shapes: made, merged, took: input.slots }, more)))
}

/// Paths with their slots in the layer's path order.
type SlottedPaths = Vec<(usize, Path)>;

/// The closed result paths in the order of the closed input paths, each starting where the path it
/// is matched to started ([`OrderRule::Unchanged`]). The k-th of them takes the slot of the k-th
/// closed input path, and extra ones follow the last; open paths keep their slots.
fn in_earlier_order(input: &Input, paths: Vec<(usize, Path)>) -> Vec<(usize, Path)> {
    let slots: Vec<usize> = input.paths.iter().enumerate().filter(|(_, p)| p.closed).map(|(c, _)| c).collect();
    let Some(&last) = slots.last() else { return paths };
    let old: Vec<&Path> = input.paths.iter().filter(|p| p.closed).collect();
    let (closed, open): (SlottedPaths, SlottedPaths) = paths.into_iter().partition(|(_, p)| p.closed);
    let ordered = contour_order::restore_order(closed.into_iter().map(|(_, p)| p).collect(), &old, OrderRule::Unchanged);
    let mut out: Vec<(usize, Path)> = ordered.into_iter().enumerate().map(|(k, p)| (slots.get(k).copied().unwrap_or(last), p)).collect();
    out.extend(open);
    out
}

// ── Targets ─────────────────────────────────────────────────────────────────────────────────────

/// The paths among `t.shapes`; `None` without a `shapes` list (every path takes part).
fn chosen_paths(t: Option<&Targets>, shapes: &[Shape]) -> Op<Option<BTreeSet<usize>>> {
    let Some(t) = t.filter(|t| !t.shapes.is_empty()) else { return Ok(None) };
    let set: BTreeSet<usize> = t.shapes.iter().copied().filter(|&i| matches!(shapes.get(i), Some(Shape::Path(_)))).collect();
    if set.is_empty() {
        return Err("none of `shapes` is a path".into());
    }
    Ok(Some(set))
}

/// The nodes a command acts on, path by path (`None`: the whole path); `None` without `points`
/// or `shapes` (every path, whole).
fn chosen_nodes(t: Option<&Targets>, shapes: &[Shape]) -> Op<Option<BTreeMap<usize, Option<Vec<usize>>>>> {
    let Some(t) = t.filter(|t| !(t.points.is_empty() && t.shapes.is_empty())) else { return Ok(None) };
    let is_path = |s: usize| matches!(shapes.get(s), Some(Shape::Path(_)));
    let mut map: BTreeMap<usize, Option<Vec<usize>>> = BTreeMap::new();
    for &(s, k) in t.points.iter().filter(|(s, _)| is_path(*s)) {
        if let Some(list) = map.entry(s).or_insert_with(|| Some(Vec::new())) {
            list.push(k);
        }
    }
    for &s in t.shapes.iter().filter(|s| is_path(**s)) {
        map.insert(s, None);
    }
    if map.is_empty() {
        return Err("none of the targets is on a path".into());
    }
    Ok(Some(map))
}

/// Refuses the target lists a command does not take.
fn takes_only(p: &Params, t: &Targets, keys: &[&str]) -> Result<()> {
    let given = [
        ("points", !t.points.is_empty()),
        ("segments", !t.segments.is_empty()),
        ("shapes", !t.shapes.is_empty()),
        ("anchors", !t.anchors.is_empty()),
        ("guides", !t.guides.is_empty()),
        ("annotations", !t.annotations.is_empty()),
    ];
    match given.iter().find(|(key, on)| *on && !keys.contains(key)) {
        Some((key, _)) => Err(p.bad(format!("does not take `{key}`"))),
        None => Ok(()),
    }
}

/// A command for one glyph only.
fn one_glyph(p: &Params) -> Result<Targets> {
    if p.get("glyphs").is_some() {
        return Err(p.bad("acts on one glyph: give `glyph`, not `glyphs`"));
    }
    Targets::parse(p)
}

/// `{glyph, layer, side, points | shapes}` for a command's `selection` result.
fn selection_json(p: &Params, t: &Targets, layer: &str, picked: Option<Picked>) -> Value {
    let mut sel = Targets::new(p.command(), t.glyph.clone(), Some(layer.to_string()));
    sel.side = t.side;
    if let Some(picked) = picked {
        if picked.points.is_empty() {
            sel.shapes = picked.shapes;
        } else {
            sel.points = picked.points;
        }
    }
    sel.to_json()
}

/// One layer of one glyph with target lists, or the same layers of several glyphs.
enum Form {
    One(Targets),
    Many(super::common::Scope),
}

fn form(p: &Params, font: &Font) -> Result<Form> {
    if p.get("glyph").is_some() && p.get("glyphs").is_some() {
        return Err(p.bad("give `glyph` or `glyphs`, not both"));
    }
    if p.get("glyph").is_some() && p.get("layers").is_none() {
        return Ok(Form::One(Targets::parse(p)?));
    }
    if let Some(key) = LIST_KEYS.iter().chain(&["side"]).find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("`{key}` goes with one `glyph` and one `layer`")));
    }
    Ok(Form::Many(scope(p, font)?))
}

/// Says that the edit combined paths when `picked` does: an instruction or corner on a node that went moves to the nearest one made.
fn note_merged(told: &mut Told, picked: Option<&Picked>) {
    told.done.overlap |= picked.is_some_and(|picked| picked.merged);
}

pub use crate::locks::LOCKED_PATH;

/// The commands that work out by themselves whether they would change a locked path, and then leave the glyph alone.
pub const MERGES: [&str; 6] = [
    "path.removeOverlap",
    "path.removeOverlapForAllMasters",
    "transform.booleanUnion",
    "transform.booleanSubtract",
    "transform.booleanIntersect",
    "transform.booleanExclude",
];

/// Whether the command asks for locks: one of [`MERGES`], unless `ignoreLocks` is given.
fn asks_for_locks(p: &Params) -> Result<bool> {
    Ok(MERGES.contains(&p.command()) && !p.bool_or("ignoreLocks", false)?)
}

/// How a merge ran, to see what it did to locked paths.
struct Merge<'a> {
    /// The font before it.
    was: &'a Font,
    side: LayerSide,
    /// In the one layer it ran on, the paths that took part, by their places before, and those made of them, by their places now.
    /// `None`: all paths of all layers.
    parts: Option<(&'a [usize], &'a [usize])>,
    /// It unites what the paths fill, so paths that all came back fill the same as before in the directions they had.
    unites: bool,
}

impl<'a> Merge<'a> {
    fn new(p: &Params, was: &'a Font, side: LayerSide, parts: Option<(&'a [usize], &'a [usize])>) -> Self {
        let unites = matches!(p.command(), "path.removeOverlap" | "path.removeOverlapForAllMasters" | "transform.booleanUnion");
        Self { was, side, parts, unites }
    }

    fn took(&self, was: &[Shape]) -> Vec<usize> {
        self.parts.map_or_else(|| places_of_paths(was), |(took, _)| took.to_vec())
    }

    fn made(&self, now: &[Shape]) -> Vec<usize> {
        self.parts.map_or_else(|| places_of_paths(now), |(_, made)| made.to_vec())
    }
}

fn places_of_paths(shapes: &[Shape]) -> Vec<usize> {
    shapes.iter().enumerate().filter(|(_, shape)| matches!(shape, Shape::Path(_))).map(|(at, _)| at).collect()
}

/// Sees to it that the merge left the locked paths of `glyphs` as they are, on all the layers `which` accepts. A path that is locked
/// on one of them counts as locked on those with as many shapes.
///
/// A merge gives its result directions of its own: outlines run one way and counters the other. When a locked path came back
/// turned round, all paths made with it are turned as well, so that a counter stays one. A glyph in which the locked paths cannot
/// all stay as they are in such a result gets back what it had, and is returned with the id of each of these layers.
fn keep_locked(
    font: &mut Font,
    told: &mut Told,
    merge: &Merge<'_>,
    glyphs: &[String],
    which: impl Fn(&Layer) -> bool,
) -> Result<Vec<(String, String)>> {
    let side = merge.side;
    let mut held = Vec::new();
    for old in glyphs.iter().filter_map(|name| merge.was.glyph(name)) {
        let layers: Vec<&Layer> = old.layers.iter().filter(|l| which(l)).collect();
        // By the number of shapes.
        let mut locked: HashMap<usize, BTreeSet<usize>> = HashMap::new();
        for shapes in layers.iter().map(|l| l.parts(side).shapes) {
            let on = shapes.iter().enumerate().filter(|(_, shape)| matches!(shape, Shape::Path(path) if path.info.locked)).map(|(at, _)| at);
            locked.entry(shapes.len()).or_default().extend(on);
        }
        if locked.values().all(BTreeSet::is_empty) {
            continue;
        }
        let Some(now) = font.glyph(&old.name) else { continue };
        let came = |old: &Layer| -> Option<Through> {
            let now = now.layers.iter().find(|l| l.id == old.id)?.parts(side).shapes;
            let was = old.parts(side).shapes;
            came_through(merge, was, now, locked.get(&was.len())?)
        };
        let found: Option<Vec<(&Layer, Through)>> = layers.iter().map(|old| Some((*old, came(old)?))).collect();
        let Some(found) = found else {
            held.extend(layers.iter().map(|l| (old.name.clone(), l.id.clone())));
            put_glyph_back(font, told, old, &which)?;
            continue;
        };
        // A layer in which nothing locked says how its paths run goes with the others, to match them.
        let says = |turned: bool| found.iter().any(|(_, through)| through.turned == Some(turned));
        let others = says(true) && !says(false);
        let mut glyph = font.glyph_mut(&old.name)?;
        for layer in &mut glyph.layers {
            let Some((old, through)) = found.iter().find(|(old, _)| old.id == layer.id) else { continue };
            let (was, now) = (old.parts(side).shapes, layer.parts(side).shapes);
            let turn = through.turned.unwrap_or(others && now != was);
            if through.pairs.is_empty() && !turn {
                continue;
            }
            let made = merge.made(now);
            put_through(layer.parts_mut(side).shapes, was, &made, &through.pairs, turn);
        }
    }
    Ok(held)
}

fn path_at(shapes: &[Shape], at: usize) -> Option<&Path> {
    if let Shape::Path(path) = shapes.get(at)? { Some(path) } else { None }
}

/// What became of the paths of a layer that have to stay as they are.
#[derive(Default)]
struct Through {
    /// Each of them, by its place among the shapes before and its place now.
    pairs: Vec<(usize, usize)>,
    /// Whether the merge turned the locked ones round; `None` when nothing says so, as when none is locked.
    turned: Option<bool>,
}

/// Finds the paths `locked` of `was` among those that `merge` made in `now`, each at a place of its own. `None` when one is not
/// there, or when some came back as they ran and others turned round: no result has them all as they were. When all paths of
/// a union came back, there was nothing to unite: then all of them stay as they are instead of being turned.
fn came_through(merge: &Merge<'_>, was: &[Shape], now: &[Shape], locked: &BTreeSet<usize>) -> Option<Through> {
    let (first, rest): (Vec<usize>, Vec<usize>) = merge.took(was).into_iter().partition(|at| locked.contains(at));
    if first.is_empty() {
        return Some(Through::default());
    }
    let made = merge.made(now);
    type ByPoints = HashMap<(bool, Vec<Spot>), Vec<(ShapeId, usize)>>;
    let mut by_points = ByPoints::new();
    for at in &made {
        if let Some(path) = path_at(now, *at) {
            by_points.entry(points_of(path)).or_default().push((path.id, *at));
        }
    }
    let mut pairs = Vec::new();
    // Finds where a path is now. Whether it runs as it did, and whether turned round.
    let mut find = |at: usize| -> Option<(bool, bool)> {
        let path = path_at(was, at)?;
        let there = by_points.get_mut(&points_of(path))?;
        // Its own copy first: another one can have the same points.
        let nth = there.iter().position(|(id, _)| *id == path.id).unwrap_or(0);
        let to = there.get(nth)?.1;
        there.remove(nth);
        let (same, turned) = ways(path_at(now, to)?, path);
        pairs.push((at, to));
        (same || turned).then_some((same, turned))
    };
    let (mut same, mut turned) = (true, true);
    for at in &first {
        let way = find(*at)?;
        (same, turned) = (same && way.0, turned && way.1);
    }
    if same {
        // With both, they are the same either way round.
        return Some(Through { pairs, turned: (!turned).then_some(false) });
    }
    let count = first.len().saturating_add(rest.len());
    if merge.unites && made.len() == count && rest.iter().all(|at| find(*at).is_some()) {
        // Every path is among the pairs, so none is turned here, but the other layers have to match them as they are.
        return Some(Through { pairs, turned: turned.then_some(true) });
    }
    pairs.truncate(first.len());
    turned.then_some(Through { pairs, turned: Some(true) })
}

/// A point of a path as two paths are compared: its place, and whether the curve passes it.
type Spot = (u64, u64, bool);

fn spots(path: &Path) -> Vec<Spot> {
    // `+ 0.0` turns a negative zero into zero.
    path.nodes.iter().map(|n| ((n.x + 0.0).to_bits(), (n.y + 0.0).to_bits(), n.on_curve())).collect()
}

/// What two paths with the same points have in common, wherever they begin and whichever way they run.
fn points_of(path: &Path) -> (bool, Vec<Spot>) {
    let mut points = spots(path);
    points.sort_unstable();
    (path.closed, points)
}

/// Whether `now` runs through its points as `was` does, and whether it does so turned round. A closed path may begin at another
/// point. No merge turns an open path round, so one says nothing of how the others run.
fn ways(now: &Path, was: &Path) -> (bool, bool) {
    let (now, there) = (spots(now), spots(was));
    if !was.closed || there.is_empty() {
        let same = now == there;
        return (same, same);
    }
    let first = there.first();
    let starts: Vec<usize> = (0..now.len()).filter(|at| now.get(*at) == first).collect();
    // One that passes a point over and over counts as changed.
    if starts.len().saturating_mul(now.len()) > PAIRING_WORK {
        return (false, false);
    }
    let runs = |list: &[Spot]| starts.iter().any(|at| now.iter().cycle().skip(*at).take(now.len()).eq(list));
    let back: Vec<Spot> = first.into_iter().chain(there.iter().skip(1).rev()).copied().collect();
    (runs(&there), runs(&back))
}

/// Puts the paths `pairs` of `was` back at their places among `shapes`, with their numbers and all they have, and turns the others
/// that were `made` round when `turn` is set. A path made beside a locked one can have taken from it what only one can have.
fn put_through(shapes: &mut [Shape], was: &[Shape], made: &[usize], pairs: &[(usize, usize)], turn: bool) {
    let kept: HashMap<usize, &Path> = pairs.iter().filter_map(|(from, to)| Some((*to, path_at(was, *from)?))).collect();
    let paths: HashSet<ShapeId> = kept.values().map(|path| path.id).collect();
    let nodes: HashSet<NodeId> = kept.values().flat_map(|path| &path.nodes).map(|node| node.id).collect();
    let mut names: HashSet<&str> = kept.values().filter_map(|path| path.info.identifier.as_deref()).collect();
    names.extend(kept.values().flat_map(|path| &path.nodes).filter_map(|node| node.info.identifier.as_deref()));
    for at in made {
        let Some(Shape::Path(path)) = shapes.get_mut(*at) else { continue };
        if let Some(own) = kept.get(at) {
            *path = (*own).clone();
            continue;
        }
        if turn && path.closed {
            turn_round(path);
        }
        if path.info.locked {
            path.info.locked = false;
        }
        if paths.contains(&path.id) {
            path.id = ShapeId::ANEW;
        }
        if path.info.identifier.as_deref().is_some_and(|name| names.contains(name)) {
            path.info.identifier = None;
        }
        for node in &mut path.nodes {
            if nodes.contains(&node.id) {
                node.id = NodeId::default();
            }
            if node.info.identifier.as_deref().is_some_and(|name| names.contains(name)) {
                node.info.identifier = None;
            }
        }
    }
}

/// Gives the layers of a glyph that `which` accepts the drawing back that they have in `old`.
pub fn put_glyph_back(font: &mut Font, told: &mut Told, old: &Glyph, which: impl Fn(&Layer) -> bool) -> Result<()> {
    let mut glyph = font.glyph_mut(&old.name)?;
    for layer in glyph.layers.iter_mut().filter(|l| which(l)) {
        if let Some(old_layer) = old.layers.iter().find(|l| l.id == layer.id) {
            *layer = old_layer.clone();
            told.done.put_back(&old.name, &old_layer.id);
        }
    }
    Ok(())
}

/// Refuses a merge that a lock kept from `held`, layers by glyph, when one glyph was asked for; else lists them as skipped.
fn leave_held(p: &Params, single: bool, out: &mut Outcome, held: Vec<(String, String)>) -> Result<()> {
    if single && !held.is_empty() {
        return Err(p.bad(LOCKED_PATH));
    }
    let at: HashSet<(&str, &str)> = held.iter().map(|(glyph, layer)| (glyph.as_str(), layer.as_str())).collect();
    let names: HashSet<&str> = at.iter().map(|(glyph, _)| *glyph).collect();
    out.glyphs.retain(|name| !names.contains(name.as_str()));
    // A layer that was skipped for another reason stands there once.
    out.skipped.retain(|entry| {
        let text = |key: &str| entry.get(key).and_then(Value::as_str);
        !text("glyph").zip(text("layer")).is_some_and(|entry| at.contains(&entry))
    });
    for (glyph, layer) in &held {
        out.skip(glyph, Some(layer.as_str()), LOCKED_PATH);
    }
    Ok(())
}

/// Runs `op` on the addressed layers and returns `{glyphs, skipped, selection?}`. `op` gets the
/// layer, the side, and the target object when one glyph is addressed with `glyph`; it returns
/// what to select (`None`: nothing to do), or why it leaves the layer alone. `lists` are the
/// target lists the command takes.
fn run_layers(
    s: &mut Session,
    p: &Params,
    label: &str,
    lists: &[&str],
    op: impl Fn(&mut Layer, LayerSide, Option<&Targets>) -> Op<Option<Picked>>,
) -> Result<Value> {
    let was = asks_for_locks(p)?.then(|| s.doc().map(|doc| Arc::clone(&doc.font))).transpose()?;
    match form(p, s.font()?)? {
        Form::One(t) => {
            takes_only(p, &t, lists)?;
            let layer = t.layer_id(s.font()?)?;
            let picked = s.edit_told(label, |font, told| {
                let picked = t.edit_layer(font, |l| {
                    // Editing a background the layer does not have would add an empty one.
                    if t.side == LayerSide::Background && l.info.background.is_none() {
                        return Ok(None);
                    }
                    op(l, t.side, Some(&t)).map_err(|m| p.bad(m))
                })?;
                note_merged(told, picked.as_ref());
                if let (Some(was), Some(picked)) = (&was, &picked) {
                    let merge = Merge::new(p, was, t.side, Some((picked.took.as_slice(), picked.shapes.as_slice())));
                    let held = keep_locked(font, told, &merge, std::slice::from_ref(&t.glyph), |l| l.id == layer)?;
                    leave_held(p, true, &mut Outcome::default(), held)?;
                }
                Ok(picked)
            })?;
            let selection = selection_json(p, &t, &layer, picked);
            Ok(json!({"glyphs": [t.glyph], "skipped": [], "selection": selection}))
        }
        Form::Many(scope) => {
            let single = scope.single;
            let out = s.edit_told(label, |font, told| {
                let mut out = each_layer(font, &scope, p.command(), |_, layer| match op(layer, LayerSide::Foreground, None) {
                    Ok(picked) => {
                        note_merged(told, picked.as_ref());
                        Ok(None)
                    }
                    Err(why) if single => Err(p.bad(why)),
                    Err(why) => Ok(Some(why)),
                })?;
                if let Some(was) = &was {
                    let merge = Merge::new(p, was, LayerSide::Foreground, None);
                    let held = keep_locked(font, told, &merge, &scope.glyphs, |l| scope.layers.contains(&l.id))?;
                    leave_held(p, single, &mut out, held)?;
                }
                Ok(out)
            })?;
            Ok(out.to_json())
        }
    }
}

/// Master layers.
fn master_layer(l: &Layer) -> bool {
    l.is_master_layer()
}

/// Master layers, and the intermediate and alternate layers that interpolate with them.
fn master_or_special_layer(l: &Layer) -> bool {
    l.is_master_layer() || !l.info.attrs.coordinates.is_empty() || !l.info.attrs.axis_rules.is_empty()
}

/// The glyphs of an all-masters form, and whether one `glyph` was given.
fn all_masters_glyphs(p: &Params, font: &Font) -> Result<(Vec<String>, bool)> {
    if let Some(key) = ["layer", "layers", "side"].iter().chain(LIST_KEYS.iter()).find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("takes no `{key}`: it acts on every master layer of the glyphs")));
    }
    let scope = scope(p, font)?;
    Ok((scope.glyphs, scope.single))
}

/// Runs `f` once per glyph on the glyph's layers that `which` accepts. A locked glyph is an error
/// when `single`, else skipped. `f` returns whether it changed the glyph and may add skips. Call
/// inside [`Session::edit`].
fn each_glyph(
    font: &mut Font,
    glyphs: &[String],
    single: bool,
    which: impl Fn(&Layer) -> bool,
    mut f: impl FnMut(&str, Vec<&mut Layer>, &mut Outcome) -> Result<bool>,
) -> Result<Outcome> {
    let mut out = Outcome::default();
    crate::work::plan(glyphs.len());
    for name in glyphs {
        crate::work::check()?;
        crate::work::advance(1, name);
        if font.glyph(name).is_some_and(|g| g.info.locked) {
            if single {
                return Err(EngineError::Locked(name.clone()));
            }
            out.skip(name, None, "the glyph is locked");
            continue;
        }
        let mut g = font.glyph_mut(name)?;
        let level = Level::before(&g, LayerSide::Foreground, &which);
        let layers: Vec<&mut Layer> = g.layers.iter_mut().filter(|l| which(l)).collect();
        if f(name, layers, &mut out)? {
            level.after(&mut g, LayerSide::Foreground, &which);
            out.glyphs.push(name.clone());
        }
    }
    Ok(out)
}

/// Runs `op` on the layers `which` accepts of every glyph; a layer it cannot do is skipped.
fn run_all_masters(
    s: &mut Session,
    p: &Params,
    label: &str,
    which: fn(&Layer) -> bool,
    op: impl Fn(&mut Layer, LayerSide, Option<&Targets>) -> Op<Option<Picked>>,
) -> Result<Value> {
    let (glyphs, single) = all_masters_glyphs(p, s.font()?)?;
    let was = asks_for_locks(p)?.then(|| s.doc().map(|doc| Arc::clone(&doc.font))).transpose()?;
    let out = s.edit_told(label, |font, told| {
        let mut out = each_glyph(font, &glyphs, single, which, |name, layers, out| {
            let mut changed = false;
            for layer in layers {
                match op(layer, LayerSide::Foreground, None) {
                    Ok(picked) => {
                        note_merged(told, picked.as_ref());
                        changed = true;
                    }
                    Err(why) => out.skip(name, Some(layer.id.as_str()), why),
                }
            }
            Ok(changed)
        })?;
        if let Some(was) = &was {
            let held = keep_locked(font, told, &Merge::new(p, was, LayerSide::Foreground, None), &glyphs, which)?;
            leave_held(p, single, &mut out, held)?;
        }
        Ok(out)
    })?;
    Ok(out.to_json())
}

/// Runs `f` once per glyph on the layers `layers` lists, the first of them the one in hand: what is worked out for all of
/// them at once keeps them alike (`matchLayers: "together"`, sent by [`super::every_master`]). `f` returns whether it changed
/// the glyph and may add skips.
fn run_together(s: &mut Session, p: &Params, label: &str, f: impl Fn(&str, &mut [&mut Layer], &mut Outcome) -> Op<bool>) -> Result<Value> {
    let scope = scope(p, s.font()?)?;
    let place = |l: &Layer| scope.layers.iter().position(|id| *id == l.id);
    let out = s.edit(label, |font| {
        each_glyph(
            font,
            &scope.glyphs,
            scope.single,
            |l| place(l).is_some(),
            |name, mut layers, out| {
                layers.sort_by_key(|l| place(l));
                match f(name, &mut layers, out) {
                    Err(why) if scope.single => Err(p.bad(why)),
                    Err(why) => {
                        out.skip(name, None, why);
                        Ok(false)
                    }
                    Ok(changed) => Ok(changed),
                }
            },
        )
    })?;
    Ok(out.to_json())
}

// ── Remove Overlap and the booleans ─────────────────────────────────────────────────────────────

/// Remove Overlap's options: the engine's, and whether the contour order is kept.
fn overlap_options(p: &Params, font: &Font) -> Result<(OverlapOptions, bool)> {
    let keep = p.bool_or("keepOpenPaths", true)?;
    let order = p.bool_or("keepContourOrder", true)?;
    Ok((OverlapOptions { grid: grid(font), open_paths: if keep { OpenPaths::Keep } else { OpenPaths::Remove } }, order))
}

/// Remove Overlap on one layer. Invisible open corners are erased first in a font whose export
/// erases them (`openCorner.invisibleWhenSmall`). With `keep_order` the result paths come back in
/// the earlier order with their earlier start points.
fn remove_overlap_in(
    layer: &mut Layer,
    side: LayerSide,
    t: Option<&Targets>,
    options: OverlapOptions,
    corners: bool,
    version: u32,
    keep_order: bool,
    cut: &ComponentPaths,
) -> Op<Option<Picked>> {
    let master = layer.master.clone();
    let shapes = layer.parts_mut(side).shapes;
    let chosen = chosen_paths(t, shapes)?;
    let origins = decompose_masked(shapes, &master, version, cut)?;
    // A shape selected keeps being selected where the components before it became several paths.
    let chosen = chosen.map(|c| origins.iter().enumerate().filter(|(_, (from, _))| c.contains(from)).map(|(i, _)| i).collect::<BTreeSet<_>>());
    let input = Input::new(shapes, Reads::Outline, |i| chosen.as_ref().is_none_or(|c| c.contains(&i)));
    let masks: Vec<Mask> = input.slots.iter().map(|&i| origins.get(i).and_then(|&(from, mode)| mode.map(|m| (m, from)))).collect();
    let grid = options.grid;
    let cutters: BTreeSet<usize> = masks.iter().enumerate().filter(|(_, mask)| mask.is_some()).map(|(c, _)| c).collect();
    let job = move |c: Vec<po::Contour>| -> std::result::Result<(Done, ()), PathOpError> {
        let mut contours = c;
        let mut work = po::MAX_CORNER_WORK;
        for c in contours.iter_mut().filter(|c| corners && c.closed) {
            if let Some(erased) = po::erase_invisible_corners_in(c, options.grid, &mut work)? {
                *c = erased;
            }
        }
        if masks.iter().any(Option::is_some) {
            contours = apply_masks(contours, &masks, grid)?;
        }
        Ok((Done::merged(po::remove_overlap(&contours, options)?).cut_by(cutters), ()))
    };
    let picked = apply_ordered(shapes, input, TIME_LIMIT, job, keep_order)?.map(|(picked, ())| picked);
    // The rest of what a mask cut is an ordinary path.
    for &i in picked.iter().flat_map(|p| &p.shapes) {
        if let Some(Shape::Path(path)) = shapes.get_mut(i) {
            path.info.attrs.mask = None;
            path.info.attrs.extra.remove(Family::Native, MASK_MODE_KEY);
        }
    }
    Ok(picked)
}

/// The paths each component in the layers of `glyphs` with a mask draws, by (the component as JSON, master).
type ComponentPaths = HashMap<(String, String), std::result::Result<Vec<Path>, String>>;

/// What a contour does as a mask, and the shape it is of: the contours of one component cut together.
type Mask = Option<(MaskMode, usize)>;

fn shape_mask(shape: &Shape, version: u32) -> Option<MaskMode> {
    match shape {
        Shape::Path(p) => mask_mode(&p.info.attrs, version),
        Shape::Component(c) => mask_mode(&c.info.attrs, version),
        Shape::Image(_) | Shape::Raw(_) => None,
    }
}

fn masked_component_paths(font: &Font, glyphs: &[String], version: u32) -> ComponentPaths {
    let mut out = ComponentPaths::new();
    for name in glyphs {
        let Some(g) = font.glyph(name) else { continue };
        for layer in &g.layers {
            let background = layer.info.background.as_ref().map_or(&[][..], |b| b.shapes.as_slice());
            for shapes in [layer.shapes.as_slice(), background] {
                let Some(last) = shapes.iter().rposition(|s| shape_mask(s, version).is_some()) else { continue };
                for shape in shapes.iter().take(last + 1) {
                    let Shape::Component(c) = shape else { continue };
                    let Ok(json) = serde_json::to_string(c) else { continue };
                    out.entry((json, layer.master.clone())).or_insert_with(|| glyphcraft_model::pinned::component_paths(font, c, &layer.master));
                }
            }
        }
    }
    out
}

/// Turns the components that a mask of `shapes` cuts, or that are masks, into their paths. For each shape afterwards:
/// the index it had before, and what it does as a mask.
fn decompose_masked(shapes: &mut Vec<Shape>, master: &str, version: u32, cut: &ComponentPaths) -> Op<Vec<(usize, Option<MaskMode>)>> {
    let last = shapes.iter().rposition(|s| shape_mask(s, version).is_some());
    let mut out = Vec::with_capacity(shapes.len());
    let mut origins = Vec::with_capacity(shapes.len());
    for (from, shape) in std::mem::take(shapes).into_iter().enumerate() {
        let mode = shape_mask(&shape, version);
        match shape {
            Shape::Component(c) if last.is_some_and(|last| from <= last) => {
                let json = serde_json::to_string(&c).map_err(|e| e.to_string())?;
                let paths = cut.get(&(json, master.to_string())).ok_or_else(|| format!("the component `{}` could not be read", c.glyph))?;
                let paths = paths.as_ref().map_err(Clone::clone)?;
                if paths.iter().any(|p| mask_mode(&p.info.attrs, version).is_some()) {
                    return Err(format!("the component `{}` has a mask of its own: decompose it first", c.glyph));
                }
                for path in paths {
                    out.push(Shape::Path(path.clone()));
                    origins.push((from, mode));
                }
            }
            other => {
                out.push(other);
                origins.push((from, mode));
            }
        }
    }
    *shapes = out;
    Ok(origins)
}

/// The contours left when each mask has cut those listed before it.
fn apply_masks(contours: Vec<po::Contour>, masks: &[Mask], grid: f64) -> std::result::Result<Vec<po::Contour>, PathOpError> {
    let mut below = Vec::new();
    let mut listed = contours.into_iter().zip(masks).peekable();
    while let Some((contour, mask)) = listed.next() {
        let Some((mode, shape)) = *mask else {
            below.push(contour);
            continue;
        };
        let mut cutting = vec![contour];
        while let Some((next, _)) = listed.next_if(|(_, m)| m.is_some_and(|(_, of)| of == shape)) {
            cutting.push(next);
        }
        let op = match mode {
            // A mask that is not closed cuts nothing.
            MaskMode::Subtract if !cutting.iter().any(fills) => continue,
            MaskMode::Subtract => BoolOp::Difference,
            MaskMode::Intersect => BoolOp::Intersection,
        };
        below = po::boolean(&below, &cutting, op, grid)?;
    }
    Ok(below)
}

fn remove_overlap(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.removeOverlap", v)?;
    let (options, order) = overlap_options(&p, s.font()?)?;
    let corners = erases_corners(s.font()?);
    let version = format_version(s.font()?);
    let cut = masked_component_paths(s.font()?, &named_glyphs(&p, s.font()?), version);
    run_layers(s, &p, "Remove Overlap", &["shapes"], |layer, side, t| remove_overlap_in(layer, side, t, options, corners, version, order, &cut))
}

fn remove_overlap_for_all_masters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.removeOverlapForAllMasters", v)?;
    let (options, order) = overlap_options(&p, s.font()?)?;
    let corners = erases_corners(s.font()?);
    let version = format_version(s.font()?);
    let cut = masked_component_paths(s.font()?, &named_glyphs(&p, s.font()?), version);
    run_all_masters(s, &p, "Remove Overlap for All Masters", master_layer, |layer, side, t| {
        remove_overlap_in(layer, side, t, options, corners, version, order, &cut)
    })
}

/// Whether an export of `font` erases the invisible open corners of every glyph of every master.
fn erases_corners(font: &Font) -> bool {
    super::stroke::OpenCorners::of(font).all()
}

/// Takes part in a boolean operation: a closed path of more than one node.
fn fills(c: &po::Contour) -> bool {
    c.closed && c.nodes.len() > 1
}

/// Whether the paths `set` are combined with each other: two or more of them are closed, and none reaches a closed path
/// outside the set.
fn among_themselves(input: &Input, set: &BTreeSet<usize>) -> bool {
    let boxes = |inside: bool| {
        let on = input.contours.iter().zip(&input.slots).filter(move |(c, slot)| fills(c) && set.contains(*slot) == inside);
        on.filter_map(|(c, _)| c.nodes.iter().map(|n| Rect::from_points(n.point, n.point)).reduce(|a, b| a.union(b))).collect::<Vec<Rect>>()
    };
    let (own, others) = (boxes(true), boxes(false));
    own.len() > 1 && !own.iter().any(|a| others.iter().any(|b| share_area(a, b)))
}

fn share_area(a: &Rect, b: &Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

fn boolean_in(layer: &mut Layer, side: LayerSide, t: Option<&Targets>, (op, among): (BoolOp, bool), grid: f64) -> Op<Option<Picked>> {
    let shapes = layer.parts_mut(side).shapes;
    let chosen = chosen_paths(t, shapes)?;
    if op == BoolOp::Union {
        let input = Input::new(shapes, Reads::Outline, |i| chosen.as_ref().is_none_or(|c| c.contains(&i)));
        return apply(shapes, input, TIME_LIMIT, move |c| Ok(Done::merged(po::boolean(&c, &[], BoolOp::Union, grid)?)));
    }
    let mut input = Input::new(shapes, Reads::Outline, |_| true);
    let front = |input: &Input| -> Vec<bool> {
        let front = input.contours.iter().rposition(fills);
        (0..input.contours.len()).map(|i| Some(i) == front).collect()
    };
    // The selected paths against the others. Without a selection, and with a selection that meets no other path, it is
    // the frontmost closed path against those behind it; with `among` those of the selection alone.
    let selected = match &chosen {
        Some(set) if among || among_themselves(&input, set) => {
            input = Input::new(shapes, Reads::Outline, |i| set.contains(&i));
            front(&input)
        }
        Some(set) => input.slots.iter().map(|s| set.contains(s)).collect(),
        None => front(&input),
    };
    let on = |want: bool| input.contours.iter().zip(&selected).any(|(c, &s)| s == want && fills(c));
    if !(on(true) && on(false)) {
        return Err("needs two closed shapes that lie over each other: select both, or the one in front".into());
    }
    let (contours, sides) = (input.contours.clone(), selected.clone());
    let meets = run_with_time_limit(TIME_LIMIT, move || meeting(&contours, &sides, grid)).map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    if !meets.contains(&true) {
        return Err("the shapes do not overlap, so nothing was changed".into());
    }
    let like: Vec<ShapeAttrs> = input.paths.iter().map(|path| path.info.attrs.clone()).collect();
    apply(shapes, input, TIME_LIMIT, move |contours| {
        let (mut a, mut b, mut apart) = (Vec::new(), Vec::new(), Vec::new());
        for (at, ((c, s), meets)) in contours.into_iter().zip(selected).zip(meets).enumerate() {
            match (meets, s) {
                (false, _) => apart.push((at, c)),
                (true, true) => a.push(c),
                (true, false) => b.push((at, c)),
            }
        }
        if op == BoolOp::Difference {
            // Paths of two colors are cut one after the other, so that they don't become one outline.
            let mut runs: Vec<(usize, Vec<po::Contour>)> = Vec::new();
            for (at, contour) in b {
                match runs.last_mut() {
                    Some((first, run)) if like.get(*first) == like.get(at) => run.push(contour),
                    _ => runs.push((at, vec![contour])),
                }
            }
            let (mut out, mut looks) = (Vec::new(), Vec::new());
            for (first, run) in runs {
                let left = po::boolean(&run, &a, op, grid)?;
                looks.extend(left.iter().map(|_| Some(first)));
                out.extend(left);
            }
            looks.extend(apart.iter().map(|(at, _)| Some(*at)));
            out.extend(apart.into_iter().map(|(_, contour)| contour));
            return Ok(Done { looks, ..Done::merged(out) });
        }
        let b: Vec<po::Contour> = b.into_iter().map(|(_, contour)| contour).collect();
        let mut out: Vec<(Option<usize>, po::Contour)> = po::boolean(&a, &b, op, grid)?.into_iter().map(|contour| (None, contour)).collect();
        // What takes no part stays the path it is.
        out.extend(apart.into_iter().map(|(at, contour)| (Some(at), contour)));
        Ok(Done { contours: out, ..Done::merged(Vec::new()) })
    })
}

/// Which contours take part in an operation of the `selected` ones with the others. The contours of a side that share area belong
/// together, such as an O and its counter, and all of them take part when what they fill together overlaps what the other side
/// fills. The rest overlaps nothing it could be combined with, so it has to stay as it is.
fn meeting(contours: &[po::Contour], selected: &[bool], grid: f64) -> std::result::Result<Vec<bool>, PathOpError> {
    struct Part<'a> {
        contour: &'a po::Contour,
        at: usize,
        selected: bool,
        bounds: Rect,
    }
    let mut parts = Vec::new();
    for ((at, contour), selected) in contours.iter().enumerate().zip(selected).filter(|((_, c), _)| fills(c)) {
        let points = contour.nodes.iter().map(|n| Rect::from_points(n.point, n.point));
        parts.extend(points.reduce(|a, b| a.union(b)).map(|bounds| Part { contour, at, selected: *selected, bounds }));
    }
    let overlap = |a: &[po::Contour], b: &[po::Contour]| Ok::<bool, PathOpError>(!po::boolean(a, b, BoolOp::Intersection, grid)?.is_empty());
    let mut groups: Vec<Vec<&Part<'_>>> = Vec::new();
    for one in &parts {
        let (mut own, mut rest) = (vec![one], Vec::new());
        for group in groups {
            let mut joins = false;
            for other in group.iter().filter(|p| p.selected == one.selected && share_area(&p.bounds, &one.bounds)) {
                if overlap(std::slice::from_ref(one.contour), std::slice::from_ref(other.contour))? {
                    joins = true;
                    break;
                }
            }
            if joins { own.extend(group) } else { rest.push(group) }
        }
        rest.push(own);
        groups = rest;
    }
    let mut meets = vec![false; contours.len()];
    for group in &groups {
        let reached = |p: &&Part<'_>| group.iter().any(|own| own.selected != p.selected && share_area(&own.bounds, &p.bounds));
        let others: Vec<po::Contour> = parts.iter().filter(reached).map(|p| p.contour.clone()).collect();
        let own: Vec<po::Contour> = group.iter().map(|p| p.contour.clone()).collect();
        if !others.is_empty() && overlap(&own, &others)? {
            for part in group {
                if let Some(on) = meets.get_mut(part.at) {
                    *on = true;
                }
            }
        }
    }
    Ok(meets)
}

fn boolean(s: &mut Session, v: &Value, id: &'static str, label: &str, op: BoolOp) -> Result<Value> {
    let p = Params::new(id, v)?;
    let step = grid(s.font()?);
    let among = p.bool_or("among", false)?;
    if among && p.get("shapes").is_none() {
        return Err(p.bad("`among` needs `shapes`: the paths to combine with each other"));
    }
    let warning = open_paths_left(s.font()?, &p)?;
    let out = run_layers(s, &p, label, &["shapes"], |layer, side, t| boolean_in(layer, side, t, (op, among), step))?;
    Ok(with_warning(out, warning))
}

/// What a shape operation says when the letters it is run on have open paths, or the selection holds one: they are not
/// combined.
fn open_paths_left(font: &Font, p: &Params) -> Result<Option<String>> {
    let names: Vec<&str> = match p.opt_str("glyph")? {
        Some(glyph) => vec![glyph],
        None => p.get("glyphs").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default(),
    };
    let chosen: Option<Vec<u64>> = p.get("shapes").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_u64).collect());
    let layer = p.opt_str("layer")?;
    let side = if p.opt_str("side")? == Some("background") { LayerSide::Background } else { LayerSide::Foreground };
    let open = names.iter().filter_map(|name| font.glyph(name)).any(|g| {
        let first = font.masters.first().map(|m| m.id.as_str());
        let Some(layer) = layer.or(first).and_then(|id| g.layer(id)) else { return false };
        layer
            .parts(side)
            .shapes
            .iter()
            .enumerate()
            .any(|(i, shape)| matches!(shape, Shape::Path(path) if !path.closed) && chosen.as_ref().is_none_or(|c| c.contains(&(i as u64))))
    });
    Ok(open.then(|| "open paths are not combined: they stay as they are".to_string()))
}

fn boolean_union(s: &mut Session, v: &Value) -> Result<Value> {
    boolean(s, v, "transform.booleanUnion", "Unite", BoolOp::Union)
}

fn boolean_subtract(s: &mut Session, v: &Value) -> Result<Value> {
    boolean(s, v, "transform.booleanSubtract", "Subtract", BoolOp::Difference)
}

fn boolean_intersect(s: &mut Session, v: &Value) -> Result<Value> {
    boolean(s, v, "transform.booleanIntersect", "Intersect", BoolOp::Intersection)
}

fn boolean_exclude(s: &mut Session, v: &Value) -> Result<Value> {
    boolean(s, v, "transform.booleanExclude", "Exclude", BoolOp::Exclusion)
}

// ── Correct Path Direction ──────────────────────────────────────────────────────────────────────

/// The outline each component in the layers of `glyphs` draws, placed by its transform, by
/// (the component as JSON, master): smart components of one glyph draw differently by their values.
type Outlines = HashMap<(String, String), BezPath>;

fn component_outlines(font: &Font, glyphs: &[String]) -> Outlines {
    let mut out = Outlines::new();
    for name in glyphs {
        let Some(g) = font.glyph(name) else { continue };
        for layer in &g.layers {
            let background = layer.info.background.as_ref().map_or(&[][..], |b| b.shapes.as_slice());
            for shape in layer.shapes.iter().chain(background) {
                let Shape::Component(c) = shape else { continue };
                let Ok(json) = serde_json::to_string(c) else { continue };
                let key = (json, layer.master.clone());
                if !out.contains_key(&key)
                    && let Ok(outline) = font.component_outline(c, &layer.master)
                {
                    out.insert(key, outline);
                }
            }
        }
    }
    out
}

/// The glyphs a command's `glyph` or `glyphs` names, as far as they can be read (the command
/// itself reports bad parameters).
fn named_glyphs(p: &Params, font: &Font) -> Vec<String> {
    match p.opt_str("glyph") {
        Ok(Some(name)) => vec![name.to_string()],
        _ => p.opt_glyphs("glyphs", font).ok().flatten().unwrap_or_default(),
    }
}

fn bounds_of(path: &BezPath) -> Option<Rect> {
    (!path.elements().is_empty()).then(|| path.bounding_box())
}

/// A path or component in its new place among the shapes.
struct Put {
    /// The shape it was.
    from: usize,
    /// Of a path: its nodes in their new order, each by the index it had and its kind now. One without an index is the
    /// start a path of off-curve nodes only gets, between its last node and its first.
    nodes: Vec<(Option<usize>, NodeKind)>,
}

/// Where Correct Path Direction puts the paths and components of `shapes`, drawn in `master`; `None` without a path.
fn corrected(shapes: &[Shape], master: &str, outlines: &Outlines) -> Op<Option<Vec<Put>>> {
    let mut input = Input::new(shapes, Reads::Outline, |_| true);
    if input.contours.is_empty() {
        return Ok(None);
    }
    let contours = std::mem::take(&mut input.contours);
    let directed =
        run_with_time_limit(TIME_LIMIT, move || po::correct_direction(&contours)).map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    // Paths and components sorted together, as the paths among themselves are sorted.
    let mut items: Vec<((f64, f64), Put)> = Vec::with_capacity(shapes.len());
    for (source, contour) in directed.order.into_iter().zip(directed.contours) {
        let (Some(path), Some(&from)) = (input.paths.get(source), input.slots.get(source)) else { continue };
        let was = |n: &po::Node| n.tag.and_then(|t| input.origin.get(t)).map(|&(_, k)| k);
        let nodes = contour.nodes.iter().map(|n| (was(n), model_kind(n.kind))).collect();
        items.push((po::shape_order(bounds_of(&path.to_bez()?)), Put { from, nodes }));
    }
    for (from, shape) in shapes.iter().enumerate() {
        if let Shape::Component(c) = shape {
            let b = serde_json::to_string(c).ok().and_then(|json| outlines.get(&(json, master.to_string()))).and_then(bounds_of);
            items.push((po::shape_order(b), Put { from, nodes: Vec::new() }));
        }
    }
    items.sort_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.total_cmp(&b.0.1)));
    Ok(Some(items.into_iter().map(|(_, put)| put).collect()))
}

/// Puts `shapes`, built like `edited` (the shapes `order` was worked out for), in that order; the other shapes keep their
/// places. Fails, and changes nothing, when they are built differently.
fn put_in_order(shapes: &mut Vec<Shape>, order: &[Put], edited: &[Shape]) -> Op<()> {
    let moved = |put: &Put| match (shapes.get(put.from)?, edited.get(put.from)?) {
        (Shape::Path(path), Shape::Path(like)) => {
            let mut path = path.clone();
            path.list_like(like);
            let start = |kind: NodeKind| {
                let at = path.nodes.last()?.point().midpoint(path.nodes.first()?.point());
                Some(Node::new(at.x, at.y, kind))
            };
            let node = |&(was, kind): &(Option<usize>, NodeKind)| match was {
                Some(was) => path.nodes.get(was).cloned().map(|mut node| {
                    node.set_kind(kind);
                    node
                }),
                None => start(kind),
            };
            let nodes = put.nodes.iter().map(node).collect::<Option<Vec<Node>>>()?;
            path.nodes = nodes;
            Some(Shape::Path(path))
        }
        (own @ Shape::Component(_), Shape::Component(_)) => Some(own.clone()),
        _ => None,
    };
    let items = order.iter().map(moved).collect::<Option<Vec<Shape>>>().filter(|_| shapes.len() == edited.len());
    let mut items = items.ok_or("its shapes or node types differ from the edited layer's")?.into_iter();
    let mut out = Vec::with_capacity(shapes.len());
    for shape in std::mem::take(shapes) {
        if matches!(shape, Shape::Path(_) | Shape::Component(_)) {
            out.extend(items.next());
        } else {
            out.push(shape);
        }
    }
    out.extend(items);
    *shapes = out;
    Ok(())
}

fn correct_direction_in(layer: &mut Layer, side: LayerSide, outlines: &Outlines) -> Op<Option<Picked>> {
    let master = layer.master.clone();
    let shapes = layer.parts_mut(side).shapes;
    let edited = shapes.clone();
    let Some(order) = corrected(&edited, &master, outlines)? else { return Ok(None) };
    put_in_order(shapes, &order, &edited)?;
    Ok(Some(Picked::default()))
}

/// Whether the nodes of `path` belong to those of `like` as they are listed.
pub fn pairs_up(path: &Path, like: &Path, work: &mut usize) -> bool {
    path.same_structure(like) && listed_as(path, like, work).is_some_and(|listed| listed.nodes == path.nodes)
}

/// Correct Path Direction on `layers`, all of which are built the same way but for the order of the nodes of closed paths: the order of
/// the shapes, the start nodes and the directions are worked out on the first and are the same on the others. Their drawings may
/// need opposite directions, as when a counter reaches over the edge in one master; turned in one of them alone, the masters
/// would no longer match.
fn correct_together(glyph: &str, layers: &mut [&mut Layer], outlines: &Outlines, out: &mut Outcome) -> Op<bool> {
    let Some((first, others)) = layers.split_first_mut() else { return Ok(false) };
    let edited = first.shapes.clone();
    let Some(order) = corrected(&edited, &first.master, outlines)? else { return Ok(false) };
    put_in_order(&mut first.shapes, &order, &edited)?;
    for other in others {
        let mut work = PAIRING_WORK;
        let mut shapes = other.shapes.clone();
        for pair in shapes.iter_mut().zip(&edited) {
            if let (Shape::Path(path), Shape::Path(like)) = pair
                && let Some(listed) = listed_as(path, like, &mut work)
            {
                *path = listed;
            }
        }
        match put_in_order(&mut shapes, &order, &edited) {
            Ok(()) => other.shapes = shapes,
            Err(why) => out.skip(glyph, Some(other.id.as_str()), why),
        }
    }
    Ok(true)
}

fn correct_path_direction(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.correctPathDirection", v)?;
    const LABEL: &str = "Correct Path Direction";
    let outlines = component_outlines(s.font()?, &named_glyphs(&p, s.font()?));
    if is_together(&p) {
        return run_together(s, &p, LABEL, |glyph, layers, out| correct_together(glyph, layers, &outlines, out));
    }
    run_layers(s, &p, LABEL, &[], |layer, side, _| correct_direction_in(layer, side, &outlines))
}

fn correct_path_direction_for_all_masters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.correctPathDirectionForAllMasters", v)?;
    let outlines = component_outlines(s.font()?, &named_glyphs(&p, s.font()?));
    run_all_masters(s, &p, "Correct Path Direction for All Masters", master_or_special_layer, |layer, side, _| {
        correct_direction_in(layer, side, &outlines)
    })
}

// ── Extremes and Tidy up ────────────────────────────────────────────────────────────────────────

/// Runs `f` on each path that takes part (with its selected nodes, or `None` for all of them) and
/// puts each result in its place. Without a choice locked paths take no part.
fn each_contour<F>(shapes: &mut Vec<Shape>, t: Option<&Targets>, step: f64, f: F) -> Op<Option<Picked>>
where
    F: Fn(&po::Contour, Option<&[usize]>) -> std::result::Result<po::Contour, PathOpError> + Send + 'static,
{
    let choice = chosen_nodes(t, shapes)?;
    let free = |i: usize| path_at(shapes, i).is_some_and(|path| !path.info.locked);
    let input = Input::new(shapes, Reads::Look(step), |i| choice.as_ref().map_or_else(|| free(i), |m| m.contains_key(&i)));
    let selected: Vec<Option<Vec<usize>>> = input.slots.iter().map(|s| choice.as_ref().and_then(|m| m.get(s).cloned().flatten())).collect();
    apply(shapes, input, TIME_LIMIT, move |contours| {
        let out = contours.iter().zip(&selected).map(|(c, sel)| f(c, sel.as_deref())).collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(Done::in_place(out))
    })
}

fn extremes(s: &mut Session, v: &Value, id: &'static str, label: &str, force: bool) -> Result<Value> {
    let p = Params::new(id, v)?;
    let min_segment = p.opt_f64("minSegment")?;
    if min_segment.is_some_and(|n| force || !(n.is_finite() && n >= 0.0)) {
        return Err(p.bad("`minSegment` is a number of units, 0 or more, and belongs to path.addExtremes"));
    }
    let options = po::ExtremesOptions { force, grid: grid(s.font()?), min_segment };
    if p.bool_or("allMasters", false)? {
        return in_all_masters(s, &p, label, options.grid, move |drawn, chosen| po::add_extremes_together(drawn, chosen, options));
    }
    if names_several_layers(&p) {
        return on_layers_together(s, &p, label, options.grid, move |drawn, chosen| po::add_extremes_together(drawn, chosen, options));
    }
    run_layers(s, &p, label, &["points", "shapes"], |layer, side, t| {
        each_contour(layer.parts_mut(side).shapes, t, options.grid, move |c, sel| po::add_extremes(c, sel, options))
    })
}

/// `op`, which takes the drawings of one path and the nodes chosen on it, on every master, intermediate and alternate layer of the
/// glyphs. It gets the drawings of layers that are built the same together, so that they still are. With `points` or `shapes` these name
/// a part of the addressed layer, and only the layers built like it take part.
fn in_all_masters(
    s: &mut Session,
    p: &Params,
    label: &str,
    grid: f64,
    op: impl Fn(&[&po::Contour], Option<&[usize]>) -> std::result::Result<Vec<po::Contour>, PathOpError> + Clone + Send + 'static,
) -> Result<Value> {
    let form = form(p, s.font()?)?;
    let (glyphs, one) = match &form {
        Form::One(t) => {
            takes_only(p, t, &["points", "shapes"])?;
            if t.side == LayerSide::Background {
                return Err(p.bad("`allMasters` goes with the foreground"));
            }
            (vec![t.glyph.clone()], Some((t, t.layer_id(s.font()?)?)))
        }
        Form::Many(scope) => (scope.glyphs.clone(), None),
    };
    let part = one.as_ref().filter(|(t, _)| !(t.points.is_empty() && t.shapes.is_empty()));
    let mut picked = None;
    let out = s.edit(label, |font| {
        each_glyph(font, &glyphs, one.is_some(), master_or_special_layer, |name, mut layers, out| {
            // The layer in hand first: its lists stay as they are, and what is chosen is on it.
            layers.sort_by_key(|layer| one.as_ref().is_some_and(|(_, id)| *id != layer.id));
            let choice = match (part, layers.first()) {
                (Some((t, id)), Some(layer)) if *id == layer.id => chosen_nodes(Some(t), &layer.shapes).map_err(|why| p.bad(why))?,
                (Some(_), _) => return Err(p.bad("`allMasters` goes with a layer that the masters are mixed from")),
                _ => None,
            };
            let mut changed = false;
            while !layers.is_empty() {
                let first = layers.remove(0);
                let (alike, others): (Vec<_>, Vec<_>) = layers.into_iter().partition(|layer| built_alike(first, layer));
                layers = if choice.is_some() { Vec::new() } else { others };
                let id = first.id.clone();
                let mut group = vec![first];
                group.extend(alike);
                match paths_together(&mut group, choice.as_ref(), grid, op.clone()) {
                    Ok((own, any)) => {
                        changed |= any;
                        if one.as_ref().is_some_and(|(_, hand)| *hand == id) {
                            picked = own;
                        }
                    }
                    Err(why) if one.is_some() => return Err(p.bad(why)),
                    Err(why) => group.iter().for_each(|layer| out.skip(name, Some(layer.id.as_str()), why.clone())),
                }
            }
            Ok(changed)
        })
    })?;
    let mut out = out.to_json();
    if let (Some((t, layer)), Some(out)) = (&one, out.as_object_mut()) {
        out.insert("selection".into(), selection_json(p, t, layer, picked));
    }
    Ok(out)
}

fn names_several_layers(p: &Params) -> bool {
    p.get("layers").and_then(Value::as_array).is_some_and(|layers| layers.len() > 1)
}

/// [`in_all_masters`] on the layers that `layers` names.
fn on_layers_together(
    s: &mut Session,
    p: &Params,
    label: &str,
    grid: f64,
    op: impl Fn(&[&po::Contour], Option<&[usize]>) -> std::result::Result<Vec<po::Contour>, PathOpError> + Clone + Send + 'static,
) -> Result<Value> {
    run_together(s, p, label, |name, layers, out| {
        let mut rest: Vec<&mut Layer> = layers.iter_mut().map(|layer| &mut **layer).collect();
        let mut changed = false;
        while !rest.is_empty() {
            let first = rest.remove(0);
            let (alike, others): (Vec<_>, Vec<_>) = rest.into_iter().partition(|layer| built_alike(first, layer));
            rest = others;
            let mut group = vec![first];
            group.extend(alike);
            match paths_together(&mut group, None, grid, op.clone()) {
                Ok((_, any)) => changed |= any,
                Err(why) => group.iter().for_each(|layer| out.skip(name, Some(layer.id.as_str()), why.clone())),
            }
        }
        Ok(changed)
    })
}

/// Whether two layers have paths of the same nodes at the same places among their shapes.
fn built_alike(a: &Layer, b: &Layer) -> bool {
    let same = |pair: (&Shape, &Shape)| match pair {
        (Shape::Path(a), Shape::Path(b)) => a.same_structure(b),
        (Shape::Path(_), _) | (_, Shape::Path(_)) => false,
        _ => true,
    };
    a.shapes.len() == b.shapes.len() && a.shapes.iter().zip(&b.shapes).all(same)
}

/// `op` on layers that are [`built_alike`]: what to select on the first, and whether any of them changed. Without a choice
/// a path that is locked in one of them takes no part.
fn paths_together(
    layers: &mut [&mut Layer],
    choice: Option<&BTreeMap<usize, Option<Vec<usize>>>>,
    grid: f64,
    op: impl Fn(&[&po::Contour], Option<&[usize]>) -> std::result::Result<Vec<po::Contour>, PathOpError> + Send + 'static,
) -> Op<(Option<Picked>, bool)> {
    let locked: BTreeSet<usize> = layers
        .iter()
        .flat_map(|layer| layer.shapes.iter().enumerate())
        .filter(|(_, shape)| matches!(shape, Shape::Path(path) if path.info.locked))
        .map(|(i, _)| i)
        .collect();
    let takes = |i: usize| choice.map_or_else(|| !locked.contains(&i), |choice| choice.contains_key(&i));
    let mut drawings: Vec<Vec<Shape>> = layers.iter().map(|layer| layer.shapes.clone()).collect();
    if let Some((first, others)) = drawings.split_first_mut() {
        for (shape, like) in others.iter_mut().flat_map(|other| other.iter_mut().zip(first.iter())) {
            if let (Shape::Path(path), Shape::Path(like)) = (shape, like) {
                path.list_like(like);
            }
        }
    }
    let inputs: Vec<Input> = drawings.iter().map(|shapes| Input::new(shapes, Reads::Look(grid), takes)).collect();
    let slots = inputs.first().map(|input| input.slots.clone()).unwrap_or_default();
    let chosen: Vec<Option<Vec<usize>>> = slots.iter().map(|slot| choice.and_then(|choice| choice.get(slot).cloned().flatten())).collect();
    let contours: Vec<Vec<po::Contour>> = inputs.iter().map(|input| input.contours.clone()).collect();
    let count = contours.len();
    let made = run_with_time_limit(TIME_LIMIT, move || {
        let mut made: Vec<Vec<po::Contour>> = vec![Vec::new(); count];
        for (c, chosen) in chosen.iter().enumerate() {
            let drawn: Vec<&po::Contour> = contours.iter().filter_map(|list| list.get(c)).collect();
            for (list, contour) in made.iter_mut().zip(op(&drawn, chosen.as_deref())?) {
                list.push(contour);
            }
        }
        Ok::<_, PathOpError>(made)
    });
    let made = made.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    let mut picked = Vec::with_capacity(count);
    for ((shapes, input), contours) in drawings.iter_mut().zip(inputs).zip(made) {
        picked.push(apply(shapes, input, TIME_LIMIT, move |_| Ok(Done::in_place(contours)))?);
    }
    let mut changed = false;
    for (layer, shapes) in layers.iter_mut().zip(drawings) {
        if layer.shapes != shapes {
            layer.shapes = shapes;
            changed = true;
        }
    }
    Ok((picked.into_iter().next().flatten(), changed))
}

fn add_extremes(s: &mut Session, v: &Value) -> Result<Value> {
    extremes(s, v, "path.addExtremes", "Add Extremes", false)
}

fn force_extremes(s: &mut Session, v: &Value) -> Result<Value> {
    extremes(s, v, "path.forceExtremes", "Force Extremes", true)
}

fn add_inflections(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.addInflections", v)?;
    let grid = grid(s.font()?);
    run_layers(s, &p, "Add Inflections", &["points", "shapes"], |layer, side, t| {
        each_contour(layer.parts_mut(side).shapes, t, grid, move |c, sel| po::add_inflections(c, sel, grid).map(|(c, _)| c))
    })
}

fn tidy_up_paths(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.tidyUpPaths", v)?;
    let straighten = match p.opt_f64("straighten")? {
        Some(v) if !(0.0..=po::MAX_STRAIGHTEN).contains(&v) => {
            return Err(p.bad(format!("`straighten` must be between 0 and {}", po::MAX_STRAIGHTEN)));
        }
        v => v.unwrap_or(0.0),
    };
    let before = font_before(s)?;
    let step = grid(s.font()?);
    if p.bool_or("allMasters", false)? {
        let out = in_all_masters(s, &p, "Tidy up Paths for All Masters", step, move |drawn, chosen| po::tidy_up_together(drawn, chosen, straighten))?;
        return Ok(note_incompatible(s, before, out));
    }
    if names_several_layers(&p) {
        let out = on_layers_together(s, &p, "Tidy up Paths", step, move |drawn, chosen| po::tidy_up_together(drawn, chosen, straighten))?;
        return Ok(note_incompatible(s, before, out));
    }
    let out = run_layers(s, &p, "Tidy up Paths", &["points", "shapes"], |layer, side, t| {
        each_contour(layer.parts_mut(side).shapes, t, step, move |c, sel| po::tidy_up_straightening(c, sel, straighten))
    })?;
    Ok(note_incompatible(s, before, out))
}

fn tidy_up_paths_for_all_masters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.tidyUpPathsForAllMasters", v)?;
    let before = font_before(s)?;
    let step = grid(s.font()?);
    all_masters_glyphs(&p, s.font()?)?;
    let out = in_all_masters(s, &p, "Tidy up Paths for All Masters", step, |drawn, chosen| po::tidy_up_together(drawn, chosen, 0.0))?;
    Ok(note_incompatible(s, before, out))
}

fn simplify(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.simplify", v)?;
    let font = s.font()?;
    let (step, em) = (grid(font), f64::from(font.units_per_em));
    let tolerance = match (p.opt_f64("smoothing")?, p.opt_f64("tolerance")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `smoothing` or `tolerance`, not both")),
        (_, Some(t)) if !(t > 0.0 && t <= po::MAX_SIMPLIFY) => {
            return Err(p.bad(format!("`tolerance` must be more than 0 and at most {}", po::MAX_SIMPLIFY)));
        }
        (_, Some(t)) => t,
        (Some(s), _) if !(0.0..=100.0).contains(&s) => return Err(p.bad("`smoothing` must be between 0 and 100")),
        (smoothing, _) => (smoothing_accuracy(smoothing.unwrap_or(SMOOTHING)) * em / 1000.0).clamp(MIN_TOLERANCE, po::MAX_SIMPLIFY),
    };
    let corners = match p.opt_f64("cornerAngle")? {
        Some(a) if !(1.0..=po::MAX_CORNER_DEGREES).contains(&a) => {
            return Err(p.bad(format!("`cornerAngle` must be between 1 and {} degrees", po::MAX_CORNER_DEGREES)));
        }
        angle => angle.map(|degrees| po::Corners { degrees, short: em / 20.0 }),
    };
    let before = font_before(s)?;
    let out = run_layers(s, &p, "Simplify Path", &["shapes"], |layer, side, t| {
        let shapes = layer.parts_mut(side).shapes;
        let chosen = chosen_paths(t, shapes)?;
        let free = |i: usize| matches!(shapes.get(i), Some(Shape::Path(path)) if !path.info.locked);
        let input = Input::new(shapes, Reads::Outline, |i| free(i) && chosen.as_ref().is_none_or(|c| c.contains(&i)));
        apply(shapes, input, TIME_LIMIT, move |contours| {
            Ok(Done::in_place(contours.iter().map(|c| po::simplify_from_angle(c, tolerance, step, corners)).collect::<std::result::Result<_, _>>()?))
        })
    })?;
    super::filter::remember_filter(s, "path.simplify", v);
    Ok(note_incompatible(s, before, out))
}

/// The active document's font and revision, before an edit [`note_incompatible`] reports on.
fn font_before(s: &Session) -> Result<(Arc<Font>, u64)> {
    let doc = s.doc()?;
    Ok((Arc::clone(&doc.font), doc.revision))
}

/// `out` with `incompatible`: the glyphs among `out.glyphs` whose layers could interpolate in
/// `before` and no longer can. A font without a designspace to check against lists none. The old
/// font is checked only for glyphs that are incompatible now.
fn note_incompatible(s: &mut Session, before: (Arc<Font>, u64), mut out: Value) -> Value {
    let (old_font, old_revision) = before;
    let names: Vec<String> =
        out.get("glyphs").and_then(Value::as_array).map(|a| a.iter().filter_map(|g| g.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let mut old = InterpCache::default();
    let broken: Vec<String> = names
        .into_iter()
        .filter(|g| s.glyph_compat(g).is_some_and(|c| !c.ok) && old.compat(&old_font, old_revision, g).is_ok_and(|c| c.ok))
        .collect();
    if let Some(o) = out.as_object_mut() {
        o.insert("incompatible".into(), json!(broken));
    }
    out
}

// ── Open Corner, Reconnect Nodes, Cut with Line ─────────────────────────────────────────────────

/// The on-curve node before `node` on `path` (around the end of a closed path).
fn previous_on_curve(path: &Path, node: usize) -> Option<usize> {
    let n = path.nodes.len();
    (1..n).map(|d| (node + n - d) % n).filter(|&i| path.closed || i < node).find(|&i| path.nodes.get(i).is_some_and(Node::on_curve))
}

/// Open Corner's overlap: the `overlap` parameter, else [`default_overlap`].
fn corner_overlap(p: &Params, font: &Font, master: &Master) -> Result<Vec2> {
    let bad = || p.bad(format!("`overlap` must be a number or [x, y], each above 0 and at most {MAX_OVERLAP}"));
    let check = |v: &Value| v.as_f64().filter(|v| v.is_finite() && *v > 0.0 && *v <= MAX_OVERLAP).ok_or_else(bad);
    match p.get("overlap") {
        None | Some(Value::Null) => {}
        Some(n @ Value::Number(_)) => {
            let v = check(n)?;
            return Ok(Vec2::new(v, v));
        }
        Some(Value::Array(a)) => {
            return match a.as_slice() {
                [x, y] => Ok(Vec2::new(check(x)?, check(y)?)),
                _ => Err(bad()),
            };
        }
        Some(other) => return Err(p.bad(format!("`overlap` must be a number or [x, y], found {}", kind(other)))),
    }
    Ok(default_overlap(font, master))
}

/// How far the sides of an open corner go past it when nobody says: half the master's first vertical
/// stem (for horizontal segments) and half its first horizontal stem (for vertical ones). A master
/// with stems of one direction uses them for both; one without stems uses a share of the em.
pub(super) fn default_overlap(font: &Font, master: &Master) -> Vec2 {
    let first = |horizontal: bool| font.first_stem(master, horizontal).filter(|v| *v <= 2.0 * MAX_OVERLAP).map(|v| v / 2.0);
    let (vertical, horizontal) = (first(false), first(true));
    let fallback = f64::from(font.units_per_em) * DEFAULT_OVERLAP_SHARE;
    Vec2::new(vertical.or(horizontal).unwrap_or(fallback), horizontal.or(vertical).unwrap_or(fallback))
}

fn open_corner(s: &mut Session, v: &Value) -> Result<Value> {
    open_corner_as(s, v, "path.openCorner")
}

/// The corners to open, by path.
type Corners = BTreeMap<usize, BTreeSet<usize>>;

/// Opens `corners` among `shapes`. Returns what to select and the corners that opened.
fn open_corners_in(shapes: &mut Vec<Shape>, corners: &Corners, overlap: Vec2, step: f64) -> Op<Option<(Picked, Corners)>> {
    let input = Input::new(shapes, Reads::Look(step), |i| corners.contains_key(&i));
    let slots = input.slots.clone();
    let before = input.paths.clone();
    let lists: Vec<Vec<usize>> = slots.iter().map(|s| corners.get(s).map(|n| n.iter().copied().collect()).unwrap_or_default()).collect();
    let done = apply_with(shapes, input, TIME_LIMIT, move |contours| {
        let mut done = Done::in_place(Vec::new());
        let mut open = Vec::new();
        for (i, (c, nodes)) in contours.iter().zip(&lists).enumerate() {
            let opened = po::open_corners(c, nodes, overlap, step)?;
            done.selection.extend(opened.nodes.iter().map(|&n| (i, n)));
            done.contours.push((Some(i), opened.contour));
            open.push(opened.corners);
        }
        Ok((done, open))
    })?;
    let Some((picked, open)) = done else { return Ok(None) };
    // Sides that go past the corner by different lengths have no one size.
    if overlap.x == overlap.y {
        for ((slot, sharp), corners) in slots.iter().zip(&before).zip(&open) {
            if let Some(Shape::Path(cut)) = shapes.get_mut(*slot) {
                let corners: Vec<usize> = corners.to_vec();
                corner_made::remember(sharp, cut, &corners, CornerKind::Open, |_| overlap.x);
            }
        }
    }
    Ok(Some((picked, slots.into_iter().zip(open.into_iter().map(|list| list.into_iter().collect())).collect())))
}

pub(super) fn open_corner_as(s: &mut Session, v: &Value, command: &'static str) -> Result<Value> {
    let p = Params::new(command, v)?;
    let t = one_glyph(&p)?;
    takes_only(&p, &t, &["points", "segments"])?;
    let font = s.font()?;
    let step = grid(font);
    let layer = t.layer_id(font)?;
    let (overlap, corners) = {
        let r = t.resolve(font)?;
        let overlap = corner_overlap(&p, font, r.master)?;
        let mut corners = Corners::new();
        for (shape, points) in group(&t.points) {
            let Some(path) = r.parts.path(shape) else { continue };
            let mut nodes: BTreeSet<usize> = points.iter().copied().filter(|&n| path.nodes.get(n).is_some_and(Node::on_curve)).collect();
            nodes.extend(segments_of_handles(&path.segments(), &points).flat_map(|g| [g.start, g.end]));
            if !nodes.is_empty() {
                corners.insert(shape, nodes);
            }
        }
        for &(shape, node) in &t.segments {
            let Some(path) = r.parts.path(shape) else { continue };
            let set = corners.entry(shape).or_default();
            set.insert(node);
            set.extend(previous_on_curve(path, node));
        }
        (overlap, corners)
    };
    if corners.values().all(BTreeSet::is_empty) {
        return Err(p.bad("give corner nodes or handles of a segment in `points`, or segments in `segments`"));
    }
    let plan = Plan::of(font, &p, &t)?;
    let mut overlaps: HashMap<String, Vec2> = HashMap::new();
    for l in plan.as_ref().map(|plan| plan.layers(font)).unwrap_or_default() {
        overlaps.insert(l.id.clone(), corner_overlap(&p, font, font.master(&l.master)?)?);
    }
    let picked = s.edit(&undo_label(&p, "Open Corner"), |font| {
        let opened = t.edit_layer(font, |l| open_corners_in(l.parts_mut(t.side).shapes, &corners, overlap, step).map_err(|m| p.bad(m)))?;
        let Some((picked, opened)) = opened else { return Ok(None) };
        if let Some(plan) = &plan {
            plan.apply(font, &p, |id, parts| {
                let overlap = overlaps.get(id).copied().unwrap_or(overlap);
                open_corners_in(parts.shapes, &opened, overlap, step).map(|_| ())
            })?;
        }
        Ok(Some(picked))
    })?;
    Ok(with_matched(json!({ "selection": selection_json(&p, &t, &layer, picked) }), plan))
}

/// Takes the records of cut corners off the nodes in `picked` that are sharp corners now.
fn drop_corner_records(shapes: &mut [Shape], picked: &Picked) {
    for &(shape, node) in &picked.points {
        if let Some(Shape::Path(path)) = shapes.get_mut(shape) {
            corner_made::drop_gone(path, &[node]);
        }
    }
}

fn reconnect_nodes(s: &mut Session, v: &Value) -> Result<Value> {
    reconnect_nodes_as(s, v, "path.reconnectNodes")
}

pub(super) fn reconnect_nodes_as(s: &mut Session, v: &Value, command: &'static str) -> Result<Value> {
    let p = Params::new(command, v)?;
    let t = one_glyph(&p)?;
    takes_only(&p, &t, &["points"])?;
    if t.points.is_empty() {
        return Err(p.bad("give the nodes to reconnect in `points`"));
    }
    let font = s.font()?;
    let step = grid(font);
    let layer = t.layer_id(font)?;
    let plan = Plan::of(font, &p, &t)?;
    let picked = s.edit(&undo_label(&p, "Reconnect Nodes"), |font| {
        let done = t.edit_layer(font, |l| {
            let shapes = l.parts_mut(t.side).shapes;
            let input = Input::new(shapes, Reads::Look(step), |_| true);
            let at: HashMap<usize, usize> = input.slots.iter().enumerate().map(|(c, &s)| (s, c)).collect();
            let nodes = t
                .points
                .iter()
                .map(|&(shape, node)| at.get(&shape).map(|&c| (c, node)).ok_or_else(|| p.bad(format!("point [{shape}, {node}] is not on a path"))))
                .collect::<Result<Vec<_>>>()?;
            let done = apply_with(shapes, input, TIME_LIMIT, move |c| {
                let (rewired, pairs) = po::reconnect_nodes_paired(&c, &nodes, step)?;
                Ok((Done::rewired(rewired), pairs))
            })
            .map_err(|m| p.bad(m))?;
            if let Some((picked, _)) = &done {
                drop_corner_records(shapes, picked);
            }
            Ok(done)
        })?;
        let Some((picked, pairs)) = done else { return Ok(None) };
        if let Some(plan) = &plan {
            plan.apply(font, &p, |_, parts| {
                let pairs = pairs.clone();
                let input = Input::new(parts.shapes, Reads::Look(step), |_| true);
                let picked = apply(parts.shapes, input, TIME_LIMIT, move |c| Ok(Done::rewired(po::reconnect_pairs(&c, &pairs, step)?)))?;
                if let Some(picked) = &picked {
                    drop_corner_records(parts.shapes, picked);
                }
                Ok(())
            })?;
        }
        Ok(Some(picked))
    })?;
    Ok(with_matched(json!({ "selection": selection_json(&p, &t, &layer, picked) }), plan))
}

/// A point parameter `[x, y]`, within the coordinate range.
fn point(p: &Params, key: &str) -> Result<Point> {
    let bad = || p.bad(format!("`{key}` must be [x, y], two finite numbers within ±{MAX_COORDINATE}"));
    match p.array(key)?.as_slice() {
        [x, y] => {
            let (x, y) = (x.as_f64().ok_or_else(bad)?, y.as_f64().ok_or_else(bad)?);
            if in_range(x) && in_range(y) { Ok(Point::new(x, y)) } else { Err(bad()) }
        }
        _ => Err(bad()),
    }
}

fn cut_with_line(s: &mut Session, v: &Value) -> Result<Value> {
    cut_with_line_as(s, v, "path.cutWithLine")
}

/// What a knife line says about the components it crosses on the side `t` addresses: it cuts and marks paths only.
pub(super) fn components_crossed(font: &Font, t: &Targets, from: Point, to: Point) -> Result<Option<String>> {
    let r = t.resolve(font)?;
    let line = Line::new(from, to);
    let crossed = r.parts.shapes.iter().filter(|shape| {
        matches!(shape, Shape::Component(_))
            && crate::export_steps::as_paths(font, std::slice::from_ref(shape), &r.layer.master).is_ok_and(|paths| {
                paths.iter().any(|path| {
                    let Shape::Path(path) = path else { return false };
                    path.to_bez().is_ok_and(|bez| bez.segments().any(|segment| !segment.intersect_line(line).is_empty()))
                })
            })
    });
    Ok(match crossed.count() {
        0 => None,
        1 => Some("the line crosses a component, which is left as it is: decompose it to cut it".into()),
        n => Some(format!("the line crosses {n} components, which are left as they are: decompose them to cut them")),
    })
}

/// Adds the sentence of [`components_crossed`] to a reply.
pub(super) fn with_warning(mut out: Value, warning: Option<String>) -> Value {
    if let (Some(warning), Some(o)) = (warning, out.as_object_mut()) {
        o.insert("warnings".into(), json!([warning]));
    }
    out
}

pub(super) fn cut_with_line_as(s: &mut Session, v: &Value, command: &'static str) -> Result<Value> {
    let p = Params::new(command, v)?;
    let t = one_glyph(&p)?;
    takes_only(&p, &t, &["shapes"])?;
    let (from, to) = (point(&p, "from")?, point(&p, "to")?);
    if from == to {
        return Err(p.bad("`from` and `to` are the same point: the line has no length"));
    }
    let font = s.font()?;
    let step = grid(font);
    let layer = t.layer_id(font)?;
    let plan = Plan::of(font, &p, &t)?;
    let warning = components_crossed(font, &t, from, to)?;
    let picked = s.edit(&undo_label(&p, "Cut with Line"), |font| {
        let done = t.edit_layer(font, |l| {
            if t.side == LayerSide::Background && l.info.background.is_none() {
                return Ok(None);
            }
            let shapes = l.parts_mut(t.side).shapes;
            let chosen = chosen_paths(Some(&t), shapes).map_err(|m| p.bad(m))?;
            let input = Input::new(shapes, Reads::Look(step), |i| chosen.as_ref().is_none_or(|c| c.contains(&i)));
            apply_with(shapes, input, TIME_LIMIT, move |c| {
                let cuts = po::find_cuts(&c, from, to)?;
                Ok((Done::rewired(po::cut_at(&c, &cuts, step)?), (cuts, c)))
            })
            .map_err(|m| p.bad(m))
        })?;
        let Some((picked, (cuts, here))) = done else { return Ok(None) };
        if let Some(plan) = &plan {
            let input = |shapes: &[Shape]| -> Op<Input> {
                let chosen = chosen_paths(Some(&t), shapes)?;
                Ok(Input::new(shapes, Reads::Look(step), |i| chosen.as_ref().is_none_or(|c| c.contains(&i))))
            };
            let carried = plan.carry_cut(font, &p, |layer| {
                let there = input(layer.parts(t.side).shapes)?.contours;
                cuts.carried((from, to), &here, &there, step).map_err(|e| e.to_string())
            })?;
            plan.apply(font, &p, |id, parts| {
                let cuts = carried.get(id).cloned().unwrap_or_default();
                let input = input(parts.shapes)?;
                apply(parts.shapes, input, TIME_LIMIT, move |c| Ok(Done::rewired(po::cut_at(&c, &cuts, step)?))).map(|_| ())
            })?;
        }
        Ok(Some(picked))
    })?;
    // The new nodes, or nothing when the line crossed no path.
    let picked = picked.map(|mut picked| {
        picked.shapes.clear();
        picked
    });
    Ok(with_warning(with_matched(json!({ "selection": selection_json(&p, &t, &layer, picked) }), plan), warning))
}

/// Takes what the eraser covers out of one layer's paths; the paths left of those it may change, or `None` when it covers
/// nothing.
fn erase_in(
    shapes: &mut Vec<Shape>,
    chosen: Option<&BTreeSet<usize>>,
    way: Vec<Point>,
    tip: po::EraserTip,
    by: (f64, f64),
) -> Op<Option<Vec<usize>>> {
    let free = |i: usize| matches!(shapes.get(i), Some(Shape::Path(path)) if !path.info.locked);
    let mut input = Input::new(shapes, Reads::Outline, |i| free(i) && chosen.is_none_or(|c| c.contains(&i)));
    if input.contours.is_empty() {
        return Ok(None);
    }
    let contours = std::mem::take(&mut input.contours);
    let (tolerance, step) = by;
    let erased = run_with_time_limit(TIME_LIMIT, move || po::erase(&contours, &po::eraser_area(&way, tip, tolerance)?, step))
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    if !erased.changed {
        return Ok(None);
    }
    let contours = erased.contours.into_iter().map(|(from, c)| (Some(from), c)).collect();
    let done = Done { contours, ..Done::in_place(Vec::new()) };
    let mut paths = to_paths(&input, &done)?;
    input.put_marks(&mut paths, done.from(&input));
    let mut left = place(shapes, &input, paths);
    left.sort_unstable();
    Ok(Some(left))
}

fn erase(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.erase", v)?;
    let t = one_glyph(&p)?;
    takes_only(&p, &t, &["shapes"])?;
    let bad = || p.bad(format!("`way` must hold 1 to {} positions [x, y], finite numbers within ±{MAX_COORDINATE}", po::MAX_ERASER_WAY));
    let list = p.array("way")?;
    if list.is_empty() || list.len() > po::MAX_ERASER_WAY {
        return Err(bad());
    }
    let way: Vec<Point> = list
        .iter()
        .map(|at| match at.as_array().map(Vec::as_slice) {
            Some([x, y]) => x.as_f64().zip(y.as_f64()).filter(|(x, y)| in_range(*x) && in_range(*y)).map(|(x, y)| Point::new(x, y)),
            _ => None,
        })
        .collect::<Option<_>>()
        .ok_or_else(bad)?;
    let tip = po::EraserTip { size: p.f64("size")?, square: p.bool_or("square", false)? };
    if !po::ERASER_SIZES.contains(&tip.size) {
        return Err(p.bad(format!("`size` must be {} to {}", po::ERASER_SIZES.start(), po::ERASER_SIZES.end())));
    }
    let tolerance = p.opt_f64("tolerance")?.unwrap_or(1.0);
    if !(tolerance > 0.0 && tolerance <= MAX_TOLERANCE) {
        return Err(p.bad(format!("`tolerance` must be more than 0 and at most {MAX_TOLERANCE}")));
    }
    let font = s.font()?;
    let step = grid(font);
    let layer = t.layer_id(font)?;
    let plan = Plan::of(font, &p, &t)?;
    let left = s.edit("Erase", |font| {
        let on = |font: &mut Font, t: &Targets| {
            t.edit_layer(font, |l| {
                if t.side == LayerSide::Background && l.info.background.is_none() {
                    return Ok(None);
                }
                let shapes = l.parts_mut(t.side).shapes;
                let chosen = chosen_paths(Some(t), shapes).map_err(|m| p.bad(m))?;
                erase_in(shapes, chosen.as_ref(), way.clone(), tip, (tolerance, step)).map_err(|m| p.bad(m))
            })
        };
        let left = on(font, &t)?;
        if let Some(plan) = &plan {
            plan.apply_targets(font, &p, &t, |font, at| on(font, at).map(|_| ()))?;
        }
        Ok(left)
    })?;
    // What was selected stays selected; the indices of the other shapes may have moved.
    let changed = left.is_some();
    let shapes = if t.shapes.is_empty() { Vec::new() } else { left.unwrap_or_else(|| t.shapes.clone()) };
    let selection = selection_json(&p, &t, &layer, Some(Picked { shapes, ..Picked::default() }));
    Ok(with_matched(json!({ "changed": changed, "selection": selection }), plan))
}

/// Converts the master layers of one glyph. For quadratic curves, layers with the same contours
/// ([`convert_together`]) are converted together so they stay compatible; otherwise each layer
/// alone.
fn convert_layers(layers: &mut [&mut Layer], quadratic: bool, tolerance: f64, step: f64, mixed: bool) -> usize {
    let joint = quadratic && layers.len() > 1 && convert_together(&layers.iter().map(|l| &**l).collect::<Vec<&Layer>>());
    if !joint {
        return layers.iter_mut().map(|l| convert_shapes(&mut l.shapes, quadratic, tolerance, step, mixed)).sum();
    }
    let mut drawn: Vec<Vec<&mut Path>> = layers
        .iter_mut()
        .map(|l| l.shapes.iter_mut().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).collect::<Vec<&mut Path>>())
        .filter(|paths| !paths.is_empty())
        .collect();
    let mut count = 0;
    for i in 0..drawn.first().map_or(0, Vec::len) {
        let mut paths: Vec<Path> = drawn.iter().filter_map(|list| list.get(i).map(|p| Path::clone(p))).collect();
        if let Some((first, others)) = paths.split_first_mut() {
            others.iter_mut().for_each(|p| {
                p.list_like(first);
            });
        }
        let read: Vec<Path> = paths.iter().map(|path| path.settled().into_owned()).collect();
        let Some((new, n)) = quadratic_paths(&read.iter().collect::<Vec<&Path>>(), tolerance, step, mixed) else { continue };
        for (list, mut path) in drawn.iter_mut().zip(new) {
            if let Some(old) = list.get_mut(i) {
                Marks::of([&**old]).put(&mut path, step);
                **old = path;
            }
        }
        count += n;
    }
    count
}

fn convert(s: &mut Session, v: &Value, id: &'static str, label: &str, quadratic: bool) -> Result<Value> {
    let p = Params::new(id, v)?;
    let font = s.font()?;
    let tolerance = match p.opt_f64("tolerance")? {
        _ if !quadratic => 0.0,
        Some(t) if (MIN_TOLERANCE..=MAX_TOLERANCE).contains(&t) => t,
        Some(_) => return Err(p.bad(format!("`tolerance` must be between {MIN_TOLERANCE} and {MAX_TOLERANCE} units"))),
        None => glyphcraft_compile::DEFAULT_CONVERSION_ERROR * f64::from(font.units_per_em),
    };
    let step = grid(font);
    let mixed = quadratic && p.bool_or("mixed", false)?;
    let count = Cell::new(0usize);
    let mut out = if p.bool_or("allMasters", false)? {
        let (glyphs, single) = all_masters_glyphs(&p, font)?;
        s.edit(label, |font| {
            each_glyph(font, &glyphs, single, master_layer, |_, mut layers, _| {
                let n = convert_layers(&mut layers, quadratic, tolerance, step, mixed);
                count.set(count.get().saturating_add(n));
                Ok(n > 0)
            })
        })?
        .to_json()
    } else if is_together(&p) {
        run_together(s, &p, label, |_, layers, _| {
            let n = convert_layers(layers, quadratic, tolerance, step, mixed);
            count.set(count.get().saturating_add(n));
            Ok(n > 0)
        })?
    } else {
        run_layers(s, &p, label, &[], |layer, side, _| {
            let n = convert_shapes(layer.parts_mut(side).shapes, quadratic, tolerance, step, mixed);
            count.set(count.get().saturating_add(n));
            Ok(None)
        })?
    };
    if let Some(o) = out.as_object_mut() {
        o.insert("segments".into(), json!(count.get()));
    }
    Ok(out)
}

fn convert_to_cubic(s: &mut Session, v: &Value) -> Result<Value> {
    convert(s, v, "path.convertToCubic", "Convert to Cubic", false)
}

fn convert_to_quadratic(s: &mut Session, v: &Value) -> Result<Value> {
    convert(s, v, "path.convertToQuadratic", "Convert to Quadratic", true)
}

// ── Round Coordinates ───────────────────────────────────────────────────────────────────────────

/// The nodes Round Coordinates moves on a selection, path by path: each node in `points` with the
/// handles next to it when it is on-curve, and every node of each segment in `segments`. `None`
/// without either list (the whole layer).
fn round_selection(t: Option<&Targets>, shapes: &[Shape]) -> Option<BTreeMap<usize, BTreeSet<usize>>> {
    let t = t.filter(|t| !(t.points.is_empty() && t.segments.is_empty()))?;
    let mut map: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &(s, k) in &t.points {
        let Some(Shape::Path(path)) = shapes.get(s) else { continue };
        let set = map.entry(s).or_default();
        set.insert(k);
        if path.nodes.get(k).is_some_and(Node::on_curve) {
            set.extend(handles_of(path, k));
        }
    }
    for &(s, k) in &t.segments {
        let Some(Shape::Path(path)) = shapes.get(s) else { continue };
        if let Some(seg) = path.segment_ending_at(k) {
            map.entry(s).or_default().extend(seg.handles.iter().copied().chain([seg.start, seg.end]));
        }
    }
    Some(map)
}

fn round_in(layer: &mut Layer, side: LayerSide, step: f64, t: Option<&Targets>) {
    let r = |v: f64| round_to_grid(v, step) + 0.0;
    let LayerPartsMut { shapes, anchors, .. } = layer.parts_mut(side);
    if let Some(picked) = round_selection(t, shapes) {
        for (s, nodes) in picked {
            let Some(Shape::Path(path)) = shapes.get_mut(s) else { continue };
            for k in nodes {
                if let Some(n) = path.nodes.get_mut(k) {
                    (n.x, n.y) = (r(n.x), r(n.y));
                }
            }
        }
        return;
    }
    for shape in shapes.iter_mut() {
        match shape {
            Shape::Path(path) if path.info.locked => {}
            Shape::Path(path) => {
                for n in &mut path.nodes {
                    (n.x, n.y) = (r(n.x), r(n.y));
                }
            }
            Shape::Component(c) => match &mut c.transform {
                Transform::Decomposed { pos, .. } => *pos = (r(pos.0), r(pos.1)),
                Transform::Matrix(m) => {
                    for v in m.iter_mut().skip(4) {
                        *v = r(*v);
                    }
                }
            },
            Shape::Image(_) | Shape::Raw(_) => {}
        }
    }
    for a in anchors.iter_mut() {
        (a.x, a.y) = (r(a.x), r(a.y));
    }
}

/// The font's grid step; whole units when the font has no grid.
fn round_step(font: &Font) -> f64 {
    let step = grid(font);
    if step > 0.0 { step } else { 1.0 }
}

fn round_coordinates(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.roundCoordinates", v)?;
    let step = round_step(s.font()?);
    let before = font_before(s)?;
    let op = |layer: &mut Layer, side: LayerSide, t: Option<&Targets>| -> Op<Option<Picked>> {
        round_in(layer, side, step, t);
        Ok(None)
    };
    let mut out = if p.bool_or("allMasters", false)? {
        run_all_masters(s, &p, "Round Coordinates", master_layer, op)?
    } else {
        run_layers(s, &p, "Round Coordinates", &["points", "segments"], op)?
    };
    // Rounding adds and removes nothing, so what was selected still is.
    if let (Some(points), Some(selection)) = (v.get("points"), out.get_mut("selection").and_then(Value::as_object_mut)) {
        selection.insert("points".to_string(), points.clone());
    }
    Ok(note_rounding(s, before, out))
}

fn round_coordinates_for_all_masters(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.roundCoordinatesForAllMasters", v)?;
    let step = round_step(s.font()?);
    let before = font_before(s)?;
    let out = run_all_masters(s, &p, "Round Coordinates for All Masters", master_layer, |layer, side, _| {
        round_in(layer, side, step, None);
        Ok(None)
    })?;
    Ok(note_rounding(s, before, out))
}

/// `out` with `incompatible` (the compatibility check, as for Tidy up Paths) and `collapsed`: the
/// handles that rounding moved onto the on-curve node next to them. Rounding adds, removes and
/// retypes no point, so the check rarely finds a new mismatch; a collapsed handle leaves the
/// outline compatible but changes the curve's shape, so it is listed apart.
fn note_rounding(s: &mut Session, before: (Arc<Font>, u64), out: Value) -> Value {
    let old = Arc::clone(&before.0);
    let mut out = note_incompatible(s, before, out);
    let names: Vec<String> =
        out.get("glyphs").and_then(Value::as_array).map(|a| a.iter().filter_map(|g| g.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let mut collapsed = Vec::new();
    if let Ok(font) = s.font() {
        for name in &names {
            let (Some(g_old), Some(g_new)) = (old.glyph(name), font.glyph(name)) else { continue };
            for new_layer in &g_new.layers {
                let Some(old_layer) = g_old.layers.iter().find(|l| l.id == new_layer.id) else { continue };
                for (shape, (a, b)) in old_layer.shapes.iter().zip(&new_layer.shapes).enumerate() {
                    let (Shape::Path(pa), Shape::Path(pb)) = (a, b) else { continue };
                    if pa.nodes.len() != pb.nodes.len() {
                        continue;
                    }
                    for node in 0..pb.nodes.len() {
                        if handle_on_node(pb, node) && !handle_on_node(pa, node) {
                            collapsed.push(json!({"glyph": name, "layer": new_layer.id, "shape": shape, "node": node}));
                        }
                    }
                }
            }
        }
    }
    if let Some(o) = out.as_object_mut() {
        o.insert("collapsed".into(), json!(collapsed));
    }
    out
}

/// Whether `node` of `path` is a handle lying exactly on a neighbouring on-curve node.
fn handle_on_node(path: &Path, node: usize) -> bool {
    let n = path.nodes.len();
    let Some(h) = path.nodes.get(node).filter(|h| h.kind == NodeKind::OffCurve) else { return false };
    let neighbours = [(node + n - 1) % n, (node + 1) % n];
    neighbours.iter().any(|&k| {
        let reachable = path.closed || (k + 1 == node && node > 0) || (k == node + 1 && k < n);
        reachable && path.nodes.get(k).is_some_and(|m| m.kind != NodeKind::OffCurve && m.x == h.x && m.y == h.y)
    })
}

#[cfg(test)]
mod tests {
    use glyphcraft_geom::ParamCurve as _;
    use glyphcraft_model::NodeKind::{Curve, Line, OffCurve};

    use super::*;

    // A layer whose operation never finishes must come back unchanged, with the reason, and
    // without waiting for the worker.
    #[test]
    fn a_layer_that_runs_out_of_time_is_left_as_it_was() {
        let mut shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)), Shape::Path(Path::rect(50.0, 50.0, 150.0, 150.0))];
        let before = shapes.clone();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let input = Input::new(&shapes, Reads::Outline, |_| true);
        let out = apply(&mut shapes, input, Duration::from_millis(20), move |c| {
            let _ = rx.recv();
            Ok(Done::merged(c))
        });
        drop(tx);
        match out {
            Err(why) => assert!(why.contains("longer than 0.02 s"), "{why}"),
            Ok(_) => panic!("the blocked job finished"),
        }
        assert_eq!(shapes, before);
    }

    /// The shapes of a glyph with the paths `shapes` after `run`, and what `run` gave back.
    fn after(shapes: &[Path], run: impl FnOnce(&mut Session) -> Result<Value>) -> (Vec<Shape>, Result<Value>) {
        let mut s = Session::with_document();
        s.edit("draw", |font| {
            font.glyph_mut("a")?.layers[0].shapes = shapes.iter().cloned().map(Shape::Path).collect();
            Ok(())
        })
        .unwrap();
        let reply = run(&mut s);
        let now = s.font().unwrap().glyph("a").unwrap().layers[0].shapes.clone();
        (now, reply)
    }

    #[test]
    fn remove_overlap_cuts_with_a_mask() {
        let mut mask = Path::rect(300.0, -50.0, 500.0, 500.0);
        mask.info.attrs.mask = Some(1);
        let (shapes, reply) = after(&[Path::rect(0.0, 0.0, 400.0, 400.0), mask], |s| remove_overlap(s, &json!({"glyph": "a"})));
        reply.unwrap();
        let [Shape::Path(cut)] = shapes.as_slice() else { panic!("{} shapes", shapes.len()) };
        assert_eq!(cut.info.attrs.mask, None);
        assert!(cut.nodes.iter().all(|n| n.x <= 300.0), "{:?}", cut.nodes);
    }

    #[test]
    fn remove_overlap_cuts_a_component_below_a_mask() {
        let mut s = Session::with_document();
        s.edit("draw", |font| {
            font.add_glyph("box", Vec::new(), 500.0)?;
            font.glyph_mut("box")?.layers[0].shapes = vec![Shape::Path(Path::rect(0.0, 0.0, 400.0, 400.0))];
            let mut mask = Path::rect(300.0, -50.0, 500.0, 500.0);
            mask.info.attrs.mask = Some(1);
            let component = Shape::Component(glyphcraft_model::Component::new("box", 0.0, 0.0));
            font.glyph_mut("a")?.layers[0].shapes = vec![component, Shape::Path(mask)];
            Ok(())
        })
        .unwrap();
        remove_overlap(&mut s, &json!({"glyph": "a"})).unwrap();
        let shapes = &s.font().unwrap().glyph("a").unwrap().layers[0].shapes;
        let [Shape::Path(cut)] = shapes.as_slice() else { panic!("{} shapes", shapes.len()) };
        assert!(cut.nodes.iter().all(|n| n.x <= 300.0), "{:?}", cut.nodes);
    }

    #[test]
    fn remove_overlap_keeps_open_paths_and_stray_nodes() {
        let mut open = Path::rect(20.0, 20.0, 40.0, 300.0);
        open.closed = false;
        let mut stray = open.clone();
        stray.nodes.truncate(1);
        let drawn = [open.clone(), Path::rect(0.0, 0.0, 100.0, 100.0), Path::rect(50.0, 50.0, 150.0, 150.0), stray];
        let (now, reply) = after(&drawn, |s| remove_overlap(s, &json!({"glyph": "a"})));
        assert!(reply.is_ok());
        assert_eq!(now.len(), 3, "the squares became one");
        let paths = now.iter().filter_map(|shape| if let Shape::Path(p) = shape { Some(p) } else { None });
        assert_eq!(paths.filter(|p| !p.closed).map(|p| p.nodes.len()).collect::<Vec<_>>(), [open.nodes.len(), 1]);
    }

    #[test]
    fn a_boolean_operation_leaves_shapes_that_overlap_nothing() {
        let o = [Path::rect(0.0, 0.0, 300.0, 300.0), Path::rect(100.0, 100.0, 200.0, 200.0)];
        let area = |shapes: &[Shape]| -> f64 {
            shapes.iter().filter_map(|shape| if let Shape::Path(p) = shape { p.to_bez().ok() } else { None }).map(|b| b.area().abs()).sum()
        };
        // Apart, side by side, and in the bounds of the other without touching it.
        let mut corner = Path::rect(0.0, 0.0, 100.0, 100.0);
        corner.nodes.truncate(3);
        let pairs = [
            [Path::rect(0.0, 0.0, 100.0, 100.0), Path::rect(200.0, 0.0, 300.0, 100.0)],
            [Path::rect(0.0, 0.0, 100.0, 100.0), Path::rect(100.0, 0.0, 200.0, 100.0)],
            [corner, Path::rect(0.0, 60.0, 30.0, 90.0)],
        ];
        for drawn in &pairs {
            for op in [boolean_subtract, boolean_intersect, boolean_exclude] {
                for picked in [json!({"glyph": "a"}), json!({"glyph": "a", "shapes": [0, 1]}), json!({"glyph": "a", "shapes": [1]})] {
                    let (now, reply) = after(drawn, |s| op(s, &picked));
                    assert!(reply.is_err(), "{picked}");
                    assert_eq!(now.len(), 2);
                    assert_eq!(area(&now), area(&drawn.clone().map(Shape::Path)));
                }
                let (now, reply) = after(drawn, |s| op(s, &json!({"glyphs": ["a"]})));
                assert_eq!(reply.unwrap()["skipped"][0]["glyph"], json!("a"));
                assert_eq!(area(&now), area(&drawn.clone().map(Shape::Path)));
            }
        }
        // Something in the counter of an O, which it fills or not, reaches nothing of the ring.
        let mut counter = o[1].clone();
        counter.nodes.reverse();
        let mut turned = Path::rect(140.0, 140.0, 160.0, 160.0);
        turned.nodes.reverse();
        for inner in [Path::rect(140.0, 140.0, 160.0, 160.0), turned, Path::rect(100.0, 100.0, 200.0, 200.0)] {
            let drawn = [o[0].clone(), counter.clone(), inner];
            for op in [boolean_subtract, boolean_intersect, boolean_exclude] {
                for picked in [json!({"glyph": "a"}), json!({"glyph": "a", "shapes": [2]}), json!({"glyph": "a", "shapes": [0, 1]})] {
                    let (now, reply) = after(&drawn, |s| op(s, &picked));
                    assert!(reply.is_err(), "{picked}");
                    assert_eq!(now, drawn.clone().map(Shape::Path));
                }
            }
        }
        // A bar over the ring of an O, with a dot beside them and a second bar that reaches nothing.
        let drawn = [
            o[0].clone(),
            o[1].clone(),
            Path::rect(500.0, 0.0, 510.0, 10.0),
            Path::rect(-50.0, 0.0, 50.0, 300.0),
            Path::rect(700.0, 0.0, 710.0, 10.0),
        ];
        let apart = 200.0;
        for (op, left) in [(boolean_subtract as fn(&mut Session, &Value) -> Result<Value>, 65_000.0), (boolean_intersect, 15_000.0)] {
            let mut drawn = drawn.to_vec();
            if let Some(counter) = drawn.get_mut(1) {
                counter.nodes.reverse();
            }
            let (now, reply) = after(&drawn, |s| op(s, &json!({"glyph": "a", "shapes": [3, 4]})));
            assert!(reply.is_ok());
            let signed: f64 = now.iter().filter_map(|shape| if let Shape::Path(p) = shape { p.to_bez().ok() } else { None }).map(|b| b.area()).sum();
            assert!((signed - left - apart).abs() < 1e-6, "{signed}");
        }
    }

    #[test]
    fn surviving_nodes_keep_their_data_and_a_split_path_its_identifier_once() {
        let mut path = Path::rect(0.0, 0.0, 100.0, 100.0);
        path.info.identifier = Some("p1".into());
        if let Some(n) = path.nodes.first_mut() {
            n.info.name = Some("corner".into());
        }
        let mut shapes = vec![Shape::Path(path)];
        let input = Input::new(&shapes, Reads::Outline, |_| true);
        let picked = apply(&mut shapes, input, TIME_LIMIT, |c| {
            Ok(Done::rewired(po::cut_with_line(&c, Point::new(50.0, -10.0), Point::new(50.0, 110.0), 1.0)?))
        })
        .unwrap()
        .unwrap();
        assert_eq!(shapes.len(), 2);
        assert_eq!(picked.points.len(), 4, "two new nodes in each piece");
        let paths: Vec<&Path> = shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).collect();
        let ids: Vec<Option<&String>> = paths.iter().map(|p| p.info.identifier.as_ref()).collect();
        assert_eq!(ids.iter().filter(|i| i.is_some()).count(), 1, "{ids:?}");
        let named: Vec<&Node> = paths.iter().flat_map(|p| &p.nodes).filter(|n| n.info.name.is_some()).collect();
        assert_eq!(named.len(), 1);
        assert_eq!((named[0].x, named[0].y), (0.0, 0.0));
    }

    /// These curves need 60 and 58 pieces each by itself, and more than a common spline may have.
    #[test]
    fn curves_without_a_common_spline_get_as_many_nodes_in_every_master() {
        let wave = |size: f64| {
            let nodes = [(0.0, 0.0, Line), (size, 0.0, OffCurve), (0.0, size, OffCurve), (size, size, Curve)];
            Path::new(false, nodes.into_iter().map(|(x, y, kind)| Node::new(x, y, kind)).collect())
        };
        let (large, small) = (wave(1000.0), wave(900.0));
        let (made, count) = quadratic_paths(&[&small, &large], 0.001, 0.001, false).unwrap();
        assert_eq!((count, made.len()), (1, 2));
        assert_eq!(made[0].nodes.len(), 121, "a start, 60 controls and 60 ends");
        assert!(made[0].same_structure(&made[1]));
        assert!((made[0].nodes[2].x - small.to_bez().unwrap().segments().next().unwrap().eval(1.0 / 60.0).x).abs() < 0.01);
    }

    #[test]
    fn quadratic_splines_become_exact_cubics_and_back() {
        // One quadratic spline with two off-curve points: an implied on-curve point at (100, 100).
        let q = |x, y| Node::new(x, y, NodeKind::OffCurve);
        let path =
            Path::new(true, vec![Node::new(0.0, 0.0, NodeKind::Line), q(0.0, 100.0), q(200.0, 100.0), Node::new(200.0, 0.0, NodeKind::QCurve)]);
        let (cubic, n) = cubic_path(&path).unwrap();
        assert_eq!(n, 1);
        let kinds: Vec<NodeKind> = cubic.nodes.iter().map(|n| n.kind).collect();
        assert_eq!(kinds, [Line, OffCurve, OffCurve, Curve, OffCurve, OffCurve, Curve]);
        assert_eq!((cubic.nodes[3].x, cubic.nodes[3].y, cubic.nodes[3].smooth), (100.0, 100.0, true));
        let area = |p: &Path| p.to_bez().unwrap().area();
        assert!((area(&path) - area(&cubic)).abs() < 1e-9);
        let (back, _) = quadratic_paths(&[&cubic], 1.0, 1.0, false).unwrap();
        assert!(back[0].nodes.iter().all(|n| n.kind != Curve));
        assert!((area(&back[0]) - area(&path)).abs() < 200.0);
    }
}
