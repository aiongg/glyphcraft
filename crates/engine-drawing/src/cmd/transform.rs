//! Transformations: the Palette's mirror, scale, rotate, slant and align buttons, Path › Align
//! Selection, and Path › Transformations with its export-filter string.
//!
//! Every transformation is one affine map about an origin, applied by [`apply`]. The Palette
//! buttons, the Transformations dialog, the bounding-box knobs and the Rotate and Scale tools all
//! call these commands; a tool passes its fixed point as `origin` and runs the command inside
//! an interaction, so a drag is one undo step.
//!
//! The Palette's mirror, scale, rotate and slant commands also take `image: true`, which adds the
//! layer's placed image to what they change (without target lists, the image alone); a box
//! origin then includes the image's shown part.

pub mod each;
mod strokes;

pub use glyphcraft_engine_base::cmd::transform::*;
pub use glyphcraft_pathops::medial::Measured;
pub use strokes::stroke_facts;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::{Affine, Point, Rect, Vec2, round_point, round_to_grid};
use glyphcraft_model::drawing::{self, Change, NodeAt, NoteMut, PartAt};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::{Holder, can_place, edit_placed, placed, placed_x};
use glyphcraft_model::{
    Component, Font, Glyph, Guide, Hint, HoiCurve, Layer, LayerParts, LayerSide, MAX_COORDINATE, Master, Node, NodeKind, Path, RawShape, Shape,
    Transform, guide_data, hint_place, metric, nib,
};
use glyphcraft_pathops as po;
use glyphcraft_tools::Scene;
use glyphcraft_tools::bbox::FixedPoint;
use serde_json::{Map, Value, json};

use super::arrange::{Arrange, Edge, To};
use super::attachment_match::{Attached, edit_matched};
use super::common::{grid, in_range, locked_entry, master_metrics, report_locked};
use super::corner_helpers::to_contour;
use super::mirror_attached;
use super::node::{Plan, duplicate, undo_label, with_matched};
use super::transform_layers::{leave_where_put, matched, report_freed};
use super::transform_metrics::{self as tm, Shift};
use super::*;
use crate::EngineError;
use crate::params::{GuideScope, Params, ResolvedTargets, TargetKind, Targets};

/// A node as (shape index, node index).
type NodeRef = (usize, usize);

/// Largest linear coefficient a component's or image's matrix may reach.
const MAX_MATRIX_FACTOR: f64 = 10_000.0;
/// Most layer ids `layers` may hold.
const MAX_LAYERS: usize = 1024;
/// Most layers one batch may change (glyphs × layers).
const MAX_LAYER_JOBS: usize = 1_000_000;

const TRANSFORM_TARGETS: &[TargetKind] =
    &[TargetKind::Glyphs, TargetKind::Layer, TargetKind::Points, TargetKind::Segments, TargetKind::Shapes, TargetKind::Anchors, TargetKind::Guides];
const ALIGN_TARGETS: &[TargetKind] = &[
    TargetKind::Layer,
    TargetKind::Points,
    TargetKind::Segments,
    TargetKind::Shapes,
    TargetKind::Anchors,
    TargetKind::Guides,
    TargetKind::Annotations,
];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "transform.restart",
            "Restart From Before",
            [],
            None,
            "{from: revision, glyphs: [names]} puts the glyphs back as they were while the document had the revision `from`, which the undo history holds (nothing to do at the current revision); the Transform panel works each number out from there → {glyphs: count}",
            has_doc,
            restart
        ),
        cmd!(
            "transform.mirrorHorizontal",
            "Mirror Horizontally",
            ["Path", "Transform"],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?: \"foreground\" | \"background\", points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index], anchors?: [name], guides?: [{scope: \"local\" | \"global\", index}], annotations?: [index], image?: bool, origin?: origin, keepAlignment?: bool = false, matchLayers?: bool} flips left to right across the vertical line through the origin. Target lists go with `glyph`; without them, or with `glyphs`, the whole layer (shapes, anchors, the placed image and the guides of the letter; locked ones stay) is changed. `image: true` (with `glyph`) changes the layer's placed image on that side too, and alone without target lists; a locked image, or none, refuses it. An on-curve node carries its handles. origin: {mode: \"box\" (default) | \"reference\" | \"metrics\" | \"layer\", boxPoint?: \"topLeft\" | \"top\" | \"topRight\" | \"left\" | \"center\" (default) | \"right\" | \"bottomLeft\" | \"bottom\" | \"bottomRight\", metric?: \"ascender\" | \"capHeight\" | \"halfCapHeight\" | \"xHeight\" | \"halfXHeight\" | \"baseline\" | \"descender\", point?: [x, y]}, a metric name, or [x, y]. A metrics origin sits at half the advance width; the layer origin at half the width, midway between ascender and descender. For a glyph of the han, hangul, kana or bopomofo script a metrics origin is the layer origin. Points and anchors are rounded to the grid; a mirror, scale, rotation or slant that undoes the last of these on the same targets and origin, with nothing changed in between, gives back the coordinates from before it exactly. A locked component, anchor or guide named in the target lists refuses it; without lists, locked components and anchors stay. A locked `glyph` is refused; a locked one in `glyphs` is left as it is and listed in `skipped`. A component whose base glyph is in `glyphs` too is not transformed twice. With `corners?: [hint indices]` and/or `caps?: [hint indices]` (and `glyph`, `layer?`, `matchLayers?: bool`; no other target or origin) it flips those corner and cap components in place instead, as their setScale with `flip` does, in one undo step, and returns {glyph, layer, corners?, caps?, warning?, selection, matched?, skipped?}. The corner and cap components on a foreground path that is mirrored whole flip with it, so the drawing is mirrored: when one of them has a corner, those paths are reversed as well, since a corner's mirror image needs it and a counter has to stay opposite to the path around it, and hints and power-guide links stay on their nodes. Hints stored as positions go along when every path is moved whole; one whose stem ends neither upright nor level is left out. `inexact` lists the attachments that are not or may not be the mirror image: segment components, brushes, corners aligned to both sides or to none, caps on a path that was reversed, and a fitted cap without alignment. A component that automatic alignment would put back elsewhere is taken out of automatic alignment, in the same undo step, and listed in `freed`; with `glyphs` alignment places it again. `keepAlignment: true` leaves it aligned: it is flipped, and alignment gives it its place. With `glyphs`, `matchLayers: true` changes every master, intermediate and alternate layer of each of them, matching or not. With `glyph` it makes the same change on every other master, intermediate and alternate layer of the glyph with the same shapes and node types, in the same undo step: about the same point of each layer's own box; guides, annotations and the image change on the edited layer only, and a master or intermediate layer that differs, or holds a locked component or anchor among the targets, is left alone and listed in `skipped` → {glyphs: [names], layers: count, origin?: [x, y] (with one layer), freed?: [{glyph, layer, components: [index]}], matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}], inexact?: [{glyph, layer, hints: [hint indices]}]}",
            has_doc,
            mirror_horizontal
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.mirrorVertical",
            "Mirror Vertically",
            ["Path", "Transform"],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?: [[shape, node]], segments?, shapes?: [index], anchors?: [name], guides?: [{scope, index}], annotations?, image?: bool, origin?: origin, matchLayers?: bool} flips top to bottom across the horizontal line through the origin; targets, `image`, origin, `corners` and `caps`, and the attachments on mirrored paths, as for transform.mirrorHorizontal; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?, inexact?}",
            has_doc,
            mirror_vertical
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.scale",
            "Scale",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, x: percent, y?: percent (default x), origin?: origin, matchLayers?: bool, copy?: bool, width?: bool} scales about the origin; 100 changes nothing, a negative value also mirrors, corner and cap components included; at most ±1,000,000. `strokes: {method: \"medialAxis\" | \"master\", master?: id, upright?: share, level?: share, serifLength?: share, serifThickness?: share}` keeps the thickness of the strokes of whole closed paths, a share of 1 (the default) being the thickness before: \"medialAxis\" works from the one drawing, \"master\" blends with another master whose drawing matches (`master`, else the first that serves; serif shares do not apply). No node is added or removed; components and anchors scale plainly, except that all of an italic letter keeps its angle: the percentages count for its upright form; not with `copy`; with `glyphs`, `layers` may name several. The strokes of a layer that would cross itself change less than asked; it is listed in `thinned` with the share it got (0: plain scaling). `width: true` makes the advance widths of whole layers wider or narrower by the same share, and the outline then scales from x = 0, so both sidebearings scale; with \"medialAxis\", a letter that is one upright stroke, a dot or a comma (I, l, a period, quotes) gets as much wider as its stroke, at 100 percent too. `copy: true` leaves what is named as it is and transforms a duplicate of it (of a whole layer: of its paths and components), in the same undo step; the reply's `selection` names the duplicate; not with `image`, `corners` or `caps`; Targets, `image`, origin and `inexact` as for transform.mirrorHorizontal; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?, inexact?, thinned?: [{glyph, layer, share}]}",
            has_doc,
            scale
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.reverseScale",
            "Reverse Scale",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, x: percent, y?: percent (default x), origin?: origin, matchLayers?: bool, copy?: bool, width?: bool} scales by 100 / percent, undoing transform.scale with the same values; 0 is refused; `copy: true` leaves what is named as it is and transforms a duplicate of it (of a whole layer: of its paths and components), in the same undo step; the reply's `selection` names the duplicate; not with `image`, `corners` or `caps`; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
            has_doc,
            reverse_scale
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.rotateClockwise",
            "Rotate Clockwise",
            ["Path", "Transform"],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, angle: degrees, origin?: origin, matchLayers?: bool, copy?: bool} rotates clockwise about the origin; multiples of 90° are exact; `copy: true` leaves what is named as it is and transforms a duplicate of it (of a whole layer: of its paths and components), in the same undo step; the reply's `selection` names the duplicate; not with `image`, `corners` or `caps`; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
            has_doc,
            rotate_clockwise
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.rotateCounterclockwise",
            "Rotate Counterclockwise",
            ["Path", "Transform"],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, angle: degrees, origin?: origin, matchLayers?: bool, copy?: bool} rotates counterclockwise about the origin; multiples of 90° are exact; `copy: true` leaves what is named as it is and transforms a duplicate of it (of a whole layer: of its paths and components), in the same undo step; the reply's `selection` names the duplicate; not with `image`, `corners` or `caps`; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
            has_doc,
            rotate_counterclockwise
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.slantLeft",
            "Slant Left",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, angle: degrees (between -90 and 90), origin?: origin, matchLayers?: bool} shears horizontally by the tangent of the angle, leaning left; the origin's height stays fixed; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
            has_doc,
            slant_left
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.slantRight",
            "Slant Right",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, angle: degrees (between -90 and 90), origin?: origin, matchLayers?: bool} shears horizontally by the tangent of the angle, leaning right; the origin's height stays fixed; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
            has_doc,
            slant_right
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.slantDown",
            "Slant Down",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, angle: degrees (between -90 and 90), origin?: origin, matchLayers?: bool} shears vertically by the tangent of the angle: what lies right of the origin moves down, what lies left moves up; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
            has_doc,
            slant_down
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.slantUp",
            "Slant Up",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, angle: degrees (between -90 and 90), origin?: origin, matchLayers?: bool} shears vertically by the tangent of the angle: what lies right of the origin moves up, what lies left moves down; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
            has_doc,
            slant_up
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.again",
            "Transform Again",
            ["Path", "Transform"],
            Some("Cmd+D"),
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, matchLayers?: bool} runs the last flip, turn, scaling or slant of the session (transform.mirrorHorizontal to transform.slantUp, by itself or as a step of command.batch) again, by the same amount and about the same origin, on these targets, and on one master alone when that one was kept to it with `matchLayers: false` A mirror of `corners` or `caps` in place is passed over → that command's result with {repeated: {command, params}}",
            can_turn_again,
            again
        )
        .targets(TRANSFORM_TARGETS)
        .when("editView"),
        each::spec(),
        cmd!(
            "transform.alignLeft",
            "Align Left",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index], anchors?: [name], guides?: [{scope: \"local\" | \"global\", index}], annotations?: [index], to?: \"selection\" (default) | \"glyph\" | \"heights\", matchLayers?: bool} moves each selected object so its left edge meets the left edge of the selection's box. Objects: each component, each path that is given or whose on-curve nodes are all given (except an open path of two on-curve nodes given alone, which counts as its two ends) together with the outermost path it lies in and everything in that one, each other on-curve node with its handles, each lone handle, each anchor, each guide (by the point it passes through; its angle stays) and each annotation; without target lists, every shape of the layer. When only paths of one such whole are given, each of them moves by itself, so that a hole can be centered in its ring; with another `to`, only when the outermost is not among them. Ignores the transformation origin. `to` names the box the objects are brought to, here and in the other align commands: \"selection\" the box around the objects, of which fewer than two change nothing; \"glyph\" from 0 to the advance width and as high as everything drawn on the side; \"heights\" from 0 to the advance width and from the baseline to the x-height, the cap height for an uppercase glyph. A component that automatic alignment would put back elsewhere is taken out of automatic alignment, in the same undo step, and listed in `freed`; `keepAlignment: true` leaves it aligned: it is changed, and alignment gives it its place. `matchLayers: true` makes the same change on every other master, intermediate and alternate layer of the glyph with the same shapes and node types, in the same undo step: each layer's objects line up with each other; guides, annotations and the image change on the edited layer only, and a master or intermediate layer that differs, or holds a locked component or anchor among the targets, is left alone and listed in `skipped` → {glyph, moved: count, message?, freed?: [{glyph, layer, components: [index]}], matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
            has_doc,
            align_left
        )
        .targets(ALIGN_TARGETS),
        cmd!(
            "transform.alignCenterHorizontal",
            "Align Horizontal Centers",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, to?: \"selection\" (default) | \"glyph\" | \"heights\", matchLayers?: bool} moves each selected object so its horizontal center is the center of the selection's box: they share one vertical axis. Objects as for transform.alignLeft, `matchLayers` and `freed` too → {glyph, moved: count, message?, freed?, matched?, skipped?}",
            has_doc,
            align_center_horizontal
        )
        .targets(ALIGN_TARGETS),
        cmd!(
            "transform.alignRight",
            "Align Right",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, to?: \"selection\" (default) | \"glyph\" | \"heights\", matchLayers?: bool} moves each selected object so its right edge meets the right edge of the selection's box. Objects as for transform.alignLeft, `matchLayers` and `freed` too → {glyph, moved: count, message?, freed?, matched?, skipped?}",
            has_doc,
            align_right
        )
        .targets(ALIGN_TARGETS),
        cmd!(
            "transform.alignTop",
            "Align Top",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, to?: \"selection\" (default) | \"glyph\" | \"heights\", matchLayers?: bool} moves each selected object so its top edge meets the top edge of the selection's box. Objects as for transform.alignLeft, `matchLayers` and `freed` too → {glyph, moved: count, message?, freed?, matched?, skipped?}",
            has_doc,
            align_top
        )
        .targets(ALIGN_TARGETS),
        cmd!(
            "transform.alignCenterVertical",
            "Align Vertical Centers",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, to?: \"selection\" (default) | \"glyph\" | \"heights\", matchLayers?: bool} moves each selected object so its vertical center is the center of the selection's box: they share one horizontal axis. Objects as for transform.alignLeft, `matchLayers` and `freed` too → {glyph, moved: count, message?, freed?, matched?, skipped?}",
            has_doc,
            align_center_vertical
        )
        .targets(ALIGN_TARGETS),
        cmd!(
            "transform.alignBottom",
            "Align Bottom",
            [],
            None,
            "{glyph: name, layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, to?: \"selection\" (default) | \"glyph\" | \"heights\", matchLayers?: bool} moves each selected object so its bottom edge meets the bottom edge of the selection's box. Objects as for transform.alignLeft, `matchLayers` and `freed` too → {glyph, moved: count, message?, freed?, matched?, skipped?}",
            has_doc,
            align_bottom
        )
        .targets(ALIGN_TARGETS),
        cmd!(
            "path.alignSelection",
            "Align Selection",
            ["Path"],
            Some("Cmd+Shift+A"),
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index] (paths, or one component), anchors?: [name], axis?: \"auto\" (default) | \"vertical\" | \"horizontal\" | \"slant\", origin?: origin (default the box center)} lines the selected nodes, handles and anchors up on one coordinate. vertical: they share one x; horizontal: one y; slant: one line along the master's italic angle, moving sideways (vertical in an upright); auto collapses the smallest of the selection's width, height and, in an italic, width across the italic angle (a tie of width and height shares one x). The coordinate is the origin's (see transform.mirrorHorizontal): the box's left, center or right for a box origin. A smooth node's handles move with it. One node alone moves onto the nearest node of the background. One anchor with one point moves horizontally above or below the point, with two points between them, along the master's italic angle; the points stay. One component (in `shapes`) with one node moves so its origin point lands on the node: the base glyph's `origin` anchor, else where its baseline meets its left sidebearing line; a locked or automatically aligned component refuses it. Fewer than two points change nothing → {glyph, moved: count, axis?: \"x\" | \"y\" | \"slant\", coordinate? (for slant, the x of the line at y 0), anchor?, x?, component?, origin?: [x, y], message?}",
            has_doc,
            align_selection
        )
        .targets(ALIGN_TARGETS),
        cmd!(
            "path.transformations",
            "Transformations",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, layers?: [ids] (with glyphs; default the first master's layer), side?, points?: [[shape, node]], segments?, shapes?: [index], anchors?: [name] (target lists with glyph; without them, whole layers; lists that hold every shape of the layer take its unlocked anchors along), translate?: {x, y}, scale?: {x: percent, y?: percent (default x)}, slant?: degrees, cursivy?: bool, origin?: \"ascender\" | \"capHeight\" | \"halfCapHeight\" | \"xHeight\" | \"halfXHeight\" | \"baseline\" (default) | \"descender\" or an origin object as for transform.mirrorHorizontal, string?: export-filter string, matchLayers?: bool (with glyph)} scales, then slants, about the origin, then translates. `string` takes the place of the other settings, e.g. \"Transformations;ScaleX:90;ScaleY:90;Slant:10;SlantCorrection:0;OffsetX:20;Origin:4;\" (Origin 0 cap height … 4 baseline; LSB, RSB or Width change the metrics after the transformation, added with a sign and set without one; include: or exclude: name the glyphs); with `string` and no glyph or glyphs, every glyph is changed. cursivy needs a horizontal and a vertical stem in the layer's master: the slant is corrected so that round strokes keep their thickness; closed paths' curves move, straight segments stay on the plain slant. Points and anchors are rounded to the grid, except with `string`, which leaves them unrounded as an export does. Locks, components, `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
            has_doc,
            transformations
        )
        .targets(&[TargetKind::Glyphs, TargetKind::Layer, TargetKind::Points, TargetKind::Segments, TargetKind::Shapes, TargetKind::Anchors]),
        cmd!(
            query "path.transformations.copyFilterParameter",
            "Copy Filter Parameter",
            [],
            None,
            "{translate?: {x, y}, scale?: {x: percent, y?: percent}, slant?: degrees, cursivy?: bool, origin?: \"capHeight\" | \"halfCapHeight\" | \"xHeight\" | \"halfXHeight\" | \"baseline\" (default)} the Transformations settings as the value of a Filter custom parameter: no spaces, a semicolon after every item, settings at their neutral value left out, the origin always written. The export scales about x = 0 and scales the advance, while path.transformations scales about half the advance and keeps it: when every exported glyph needs the same correction (a horizontal scale: they all have one advance width), OffsetX, OffsetY and Width are written so that the export gives what path.transformations gives; otherwise the settings are written as they are and `warnings` says so → {text, parameter: \"Filter\", warnings: [text]}",
            always,
            copy_filter_parameter
        ),
        cmd!(
            query "path.transformations.copyPreFilterParameter",
            "Copy PreFilter Parameter",
            [],
            None,
            "{translate?: {x, y}, scale?: {x: percent, y?: percent}, slant?: degrees, cursivy?: bool, origin?: \"capHeight\" | \"halfCapHeight\" | \"xHeight\" | \"halfXHeight\" | \"baseline\" (default)} the same text as path.transformations.copyFilterParameter, for a PreFilter custom parameter → {text, parameter: \"PreFilter\", warnings: [text]}",
            always,
            copy_prefilter_parameter
        ),
    ]
}

/// Whether the metrics origin of `glyph` in the active document is the centre of the layer: the
/// glyph's script is han, hangul, kana or bopomofo, as stored or as the glyph data gives it. The
/// Transformations section shows the layer-centre control in place of the metric heights then.
pub fn layer_center_origin(s: &Session, glyph: &str) -> bool {
    let Ok(font) = s.font() else { return false };
    let data = s.glyph_data().ok();
    super::widths::is_cjk(font, data.as_deref(), glyph)
}

/// [`fixed_point`] of an `origin` parameter, as the transform commands take it; the center of the selection's box when it
/// cannot be read.
pub fn tool_origin(origin: &Value, font: &Font, data: Option<&GlyphData>, scene: &Scene<'_>, chosen: &glyphcraft_tools::Selection) -> FixedPoint {
    let given = json!({"origin": origin});
    let read = Params::new("transform.setOrigin", &given).and_then(|p| parse_origin(&p, Origin::Box(BoxPoint::Center)));
    fixed_point(read.unwrap_or(Origin::Box(BoxPoint::Center)), font, data, scene, chosen)
}

/// The anchors that go along with `sel` though nobody named them: every unlocked one of a side whose paths, components
/// and images `sel` moves whole. Slanted without its anchors, a letter would have its accents in the wrong place.
fn along(parts: LayerParts, sel: &Selection) -> BTreeSet<usize> {
    let paths = whole_paths(parts, sel);
    if parts.shapes.is_empty() || !(0..parts.shapes.len()).all(|i| sel.shapes.contains(&i) || paths.contains(&i)) {
        return BTreeSet::new();
    }
    parts.anchors.iter().enumerate().filter(|(_, a)| !a.info.locked).map(|(i, _)| i).collect()
}

/// Whether the hints stored as positions go along with `sel`: it moves every path of the side
/// whole, or on a side without paths every shape. Where only a part of the outline moves, nothing
/// says which stems of it a position means, and it stays.
fn takes_hints(parts: LayerParts, sel: &Selection) -> bool {
    let whole = whole_paths(parts, sel);
    let is_path = |i: usize| matches!(parts.shapes.get(i), Some(Shape::Path(_)));
    let (paths, others): (Vec<usize>, Vec<usize>) = (0..parts.shapes.len()).partition(|i| is_path(*i));
    if paths.is_empty() { !others.is_empty() && others.iter().all(|i| sel.shapes.contains(i)) } else { paths.iter().all(|i| whole.contains(i)) }
}

/// `m`, a map about `o`, moved by half a step where it is a quarter turn that puts the nodes of the grid halfway between two
/// steps, as one about the center of a box 101 wide and 300 high does. Rounded one by one, nodes on either side of an axis would
/// move apart. The way it moves depends on which coordinate of `o` is the half one, so that the next turn about the center of the box moves it back.
fn quarter_on_grid(o: Point, m: Affine, step: f64) -> Affine {
    const NEAR: f64 = 1e-6;
    let [a, b, c, d, e, f] = m.as_coeffs();
    let quarter = a.abs() < NEAR && d.abs() < NEAR && (b.abs() - 1.0).abs() < NEAR && (c.abs() - 1.0).abs() < NEAR && b * c < 0.0;
    if !quarter || step <= 0.0 {
        return m;
    }
    let half = |v: f64| ((v / step).rem_euclid(1.0) - 0.5).abs() < NEAR;
    let by = if half(o.x) { -0.5 * step } else { 0.5 * step };
    let on = |v: f64| if half(v) { v + by } else { v };
    Affine::new([a, b, c, d, on(e), on(f)])
}

/// A counterclockwise rotation. Quarter turns use exact sines and cosines, so four of them, or
/// one each way, give back the start coordinates.
fn rotation(degrees: f64) -> Affine {
    let a = degrees.rem_euclid(360.0);
    let (c, s) = if a == 0.0 {
        (1.0, 0.0)
    } else if a == 90.0 {
        (0.0, 1.0)
    } else if a == 180.0 {
        (-1.0, 0.0)
    } else if a == 270.0 {
        (0.0, -1.0)
    } else {
        (a.to_radians().cos(), a.to_radians().sin())
    };
    Affine::new([c, s, -s, c, 0.0, 0.0])
}

/// `p` mapped by `m`, rounded to the grid, within the coordinate limits.
fn map_point(p: &Params, m: Affine, at: Point, step: f64) -> Result<Point> {
    let q = round_point(m * at, step);
    if in_range(q.x) && in_range(q.y) {
        Ok(q)
    } else {
        Err(p.bad(format!("the result puts a point at ({}, {}), beyond ±{MAX_COORDINATE}", q.x, q.y)))
    }
}

/// A placement followed by `m`. A placement without rotation or slant keeps its decomposed form
/// under a map without rotation or slant; anything else becomes a matrix.
fn compose(p: &Params, t: &Transform, m: Affine) -> Result<Transform> {
    let [a, b, c, d, e, f] = m.as_coeffs();
    let out = match *t {
        Transform::Decomposed { pos, scale, angle, slant } if b == 0.0 && c == 0.0 && angle == 0.0 && slant == (0.0, 0.0) => {
            Transform::Decomposed { pos: (a * pos.0 + e, d * pos.1 + f), scale: (scale.0 * a, scale.1 * d), angle, slant }
        }
        _ => Transform::Matrix((m * t.affine()).as_coeffs()),
    };
    check_placement(p, &out)?;
    Ok(out)
}

/// Refuses a placement whose matrix or offset is out of range.
fn check_placement(p: &Params, t: &Transform) -> Result<()> {
    let [a, b, c, d, e, f] = t.affine().as_coeffs();
    if [a, b, c, d].iter().all(|v| v.is_finite() && v.abs() <= MAX_MATRIX_FACTOR) && in_range(e) && in_range(f) {
        Ok(())
    } else {
        Err(p.bad(format!("the result scales a component or image beyond {MAX_MATRIX_FACTOR}× or moves it beyond ±{MAX_COORDINATE}")))
    }
}

/// The maps of whole layers that are transformed together, by glyph and layer id. A component
/// whose base glyph is among them shows the base as already transformed.
struct BaseMaps<'t>(HashMap<&'t str, Vec<BaseMap>>);

struct BaseMap {
    layer: String,
    map: Affine,
    /// The middle of the base before, where each layer has a map of its own ([`strokes::Plan`]).
    middle: Option<Point>,
}

impl<'t> BaseMaps<'t> {
    fn of(font: &Font, jobs: &'t [Targets], maps: &[(Point, Affine)], middles: &[Point]) -> Result<Self> {
        let mut out: HashMap<&str, Vec<BaseMap>> = HashMap::new();
        // One layer has no base among the jobs, and a component never shows a background.
        if jobs.len() > 1 {
            for (at, (t, (_, m))) in jobs.iter().zip(maps).enumerate().filter(|(_, (t, _))| t.side == LayerSide::Foreground) {
                let own = BaseMap { layer: t.layer_id(font)?, map: *m, middle: middles.get(at).copied() };
                out.entry(t.glyph.as_str()).or_default().push(own);
            }
        }
        Ok(Self(out))
    }

    /// The map of the layer that `c`, in a layer of `master` mapped by `m`, shows. A base with a map of its own counts as
    /// mapped by `m` and moved to where it is, so that the component is not scaled by the difference.
    fn base(&self, font: &Font, c: &Component, master: &str, m: Affine) -> Option<Affine> {
        let maps = self.0.get(c.glyph.as_str())?;
        let base = font.glyph(&c.glyph)?;
        let id = &c.pinned_layer(base).or_else(|| base.layer(master))?.id;
        let own = maps.iter().find(|own| own.layer == *id)?;
        Some(match own.middle {
            Some(middle) => Affine::translate(own.map * middle - m * middle) * m,
            None => own.map,
        })
    }

    /// The placements, by shape index, that make the components of `sel` with a transformed base
    /// look as the whole layer mapped by `m`: `m ∘ placement ∘ base⁻¹`.
    fn placements(&self, p: &Params, font: &Font, r: &ResolvedTargets<'_>, sel: &Selection, m: Affine) -> Result<Vec<(usize, Transform)>> {
        let mut out = Vec::new();
        if self.0.is_empty() {
            return Ok(out);
        }
        for &i in &sel.shapes {
            let Some(Shape::Component(c)) = r.parts.shapes.get(i) else { continue };
            // A map that flattens the base cannot be taken back.
            let Some(base) = self.base(font, c, &r.master.id, m).filter(|b| b.determinant().abs() > 1e-9) else { continue };
            out.push((i, follow_base(p, &c.transform, m, base)?));
        }
        Ok(out)
    }
}

/// `m ∘ t ∘ base⁻¹`, in the stored form of `t` when only its offset changes.
fn follow_base(p: &Params, t: &Transform, m: Affine, base: Affine) -> Result<Transform> {
    let old = t.affine().as_coeffs();
    let [a, b, c, d, e, f] = (m * t.affine() * base.inverse()).as_coeffs();
    // Without the error of the division, an offset that comes out whole is whole.
    let pos = ((e * 1e9).round() / 1e9, (f * 1e9).round() / 1e9);
    let same = [a, b, c, d].iter().zip(&old).all(|(x, y)| (x - y).abs() < 1e-9);
    let out = match *t {
        Transform::Decomposed { scale, angle, slant, .. } if same => Transform::Decomposed { pos, scale, angle, slant },
        Transform::Matrix([a, b, c, d, _, _]) if same => Transform::Matrix([a, b, c, d, pos.0, pos.1]),
        _ => Transform::Matrix([a, b, c, d, pos.0, pos.1]),
    };
    check_placement(p, &out)?;
    Ok(out)
}

/// A guide through the mapped point, along the mapped direction, in a layer `width` wide, its
/// thickness and markers mapped with it.
fn map_guide(p: &Params, g: &mut Guide, m: Affine, holder: Holder, width: f64) -> Result<()> {
    let mut to = placed(g, holder, width);
    map_placed(p, &mut to, m)?;
    if !can_place(g, to.x, holder, width) {
        return Err(p.bad(format!(
            "the result puts a guide further than {MAX_COORDINATE} from what its x counts from: the right sidebearing, or the middle of the width"
        )));
    }
    edit_placed(g, holder, width, |g| {
        *g = to;
        Ok(())
    })
}

fn map_placed(p: &Params, g: &mut Guide, m: Affine) -> Result<()> {
    let q = m * Point::new(g.x, g.y);
    if !(in_range(q.x) && in_range(q.y)) {
        return Err(p.bad(format!("the result puts a guide at ({}, {}), beyond ±{MAX_COORDINATE}", q.x, q.y)));
    }
    let (along, across) = guide_data::length_factors(g.angle, m);
    guide_data::scale_lengths(g, along, across, |v| v).map_err(|e| p.bad(e))?;
    let [a, b, c, d, _, _] = m.as_coeffs();
    let r = g.angle.to_radians();
    let (dx, dy) = (r.cos(), r.sin());
    let (ex, ey) = (a * dx + c * dy, b * dx + d * dy);
    if ex.hypot(ey) > 1e-12 {
        // Rounded to 1e-9 degree so 90° stays 90° after cos/sin.
        let angle = (ey.atan2(ex).to_degrees().rem_euclid(360.0) * 1e9).round() / 1e9;
        // The same line either way round: a mirrored horizontal guide has not turned.
        let turn = (angle - g.angle).rem_euclid(180.0);
        if g.angle_locked && turn.min(180.0 - turn) > 1e-6 {
            return Err(p.bad("the guide's angle is locked: unlock it to turn the guide"));
        }
        g.angle = if angle >= 360.0 { 0.0 } else { angle };
    }
    g.x = q.x;
    g.y = q.y;
    Ok(())
}

/// Moves `sel` in one side of `layer` by `m`, with all that belongs to it ([`drawing`]). Points and
/// anchors are rounded to the grid.
pub(crate) fn apply(p: &Params, layer: &mut Layer, side: LayerSide, sel: &Selection, m: Affine, step: f64) -> Result<()> {
    check_resolves(p, layer.parts(side), sel)?;
    let width = layer.width;
    // A path turns its nib when all of it moves.
    let moves = |i: usize, n: usize| sel.shapes.contains(&i) || sel.points.contains(&(i, n));
    let all =
        |(i, shape): (usize, &Shape)| matches!(shape, Shape::Path(path) if !path.nodes.is_empty() && (0..path.nodes.len()).all(|n| moves(i, n)));
    let whole = layer.parts(side).shapes.iter().enumerate().filter(|of| all(*of)).map(|(i, _)| i).collect();
    drawing::change_side(layer, side, &mut Moved { p, sel, m, step, width, whole })
}

/// Refuses a selection that names something `parts` does not have.
fn check_resolves(p: &Params, parts: LayerParts, sel: &Selection) -> Result<()> {
    if let Some((s, n)) = sel.points.iter().find(|(s, n)| !sel.shapes.contains(s) && parts.node(*s, *n).is_none()) {
        return Err(p.bad(format!("point [{s}, {n}] does not resolve")));
    }
    let lists = [
        ("shape", &sel.shapes, parts.shapes.len()),
        ("anchor", &sel.anchors, parts.anchors.len()),
        ("local guide", &sel.local_guides, parts.guides.len()),
        ("annotation", &sel.annotations, parts.annotations.len()),
    ];
    for (what, chosen, len) in lists {
        if let Some(i) = chosen.iter().find(|i| **i >= len) {
            return Err(p.bad(format!("{what} {i} does not resolve")));
        }
    }
    Ok(())
}

/// What a transformation of `sel` by `m` does with each part of one side of a layer `width` wide.
struct Moved<'a, 'p> {
    p: &'a Params<'p>,
    sel: &'a Selection,
    m: Affine,
    step: f64,
    width: f64,
    /// The paths every node of which moves.
    whole: BTreeSet<usize>,
}

impl Moved<'_, '_> {
    fn moves(&self, at: NodeAt) -> bool {
        self.sel.shapes.contains(&at.shape) || self.sel.points.contains(&(at.shape, at.node))
    }

    fn point(&self, x: &mut f64, y: &mut f64, step: f64) -> Result<()> {
        let q = map_point(self.p, self.m, Point::new(*x, *y), step)?;
        (*x, *y) = (q.x, q.y);
        Ok(())
    }
}

impl Change for Moved<'_, '_> {
    type Error = EngineError;

    /// The advances belong to the whole layer: [`run_jobs`] changes them once everything is moved.
    fn width(&mut self, _width: &mut f64) -> Result<()> {
        Ok(())
    }

    fn vert_width(&mut self, _height: &mut f64) -> Result<()> {
        Ok(())
    }

    fn vert_origin(&mut self, _origin: &mut f64) -> Result<()> {
        Ok(())
    }

    fn node(&mut self, at: NodeAt, x: &mut f64, y: &mut f64) -> Result<()> {
        if self.moves(at) { self.point(x, y, self.step) } else { Ok(()) }
    }

    /// The curve is the node's own, so it goes with it, whatever else of the path moves. With the
    /// same map on both layers of a span the way between them is mapped with it: exactly, but for
    /// a rotation or a timing under a scale that is not the same both ways, or a slant.
    fn curve(&mut self, at: NodeAt, curve: &mut HoiCurve) -> Result<()> {
        if !self.moves(at) {
            return Ok(());
        }
        if let Some((x, y)) = curve.position_mut() {
            self.point(x, y, self.step)?;
        }
        if self.m.determinant() < 0.0 {
            curve.mirror();
        }
        Ok(())
    }

    /// Strokes and shadows keep their size.
    fn node_widths(&mut self, _at: NodeAt, _widths: &mut [f64; 2]) -> Result<()> {
        Ok(())
    }

    fn component(&mut self, at: PartAt, _base: &str, placement: &mut Transform) -> Result<()> {
        if self.sel.shapes.contains(&at.index) {
            *placement = compose(self.p, placement, self.m)?;
        }
        Ok(())
    }

    /// The layer's placed image is no shape: it moves only when it is asked for (`image: true`).
    fn image(&mut self, _side: LayerSide, shape: Option<usize>, placement: &mut Transform) -> Result<()> {
        if shape.is_some_and(|i| self.sel.shapes.contains(&i)) {
            *placement = compose(self.p, placement, self.m)?;
        }
        Ok(())
    }

    fn raw(&mut self, at: PartAt, _shape: &mut RawShape) -> Result<()> {
        if self.sel.shapes.contains(&at.index) {
            return Err(self.p.bad(format!("shape {} is of a kind that cannot be transformed yet", at.index)));
        }
        Ok(())
    }

    fn stroke(&mut self, _at: PartAt, _size: &mut f64) -> Result<()> {
        Ok(())
    }

    /// A path that is moved in part keeps its nib, as a node that is dragged does.
    fn nib(&mut self, at: PartAt, angle: &mut f64) -> Result<()> {
        if self.whole.contains(&at.index) {
            *angle = nib::turned(*angle, self.m);
        }
        Ok(())
    }

    fn shadow(&mut self, _at: PartAt, _blur: &mut f64, _offset: &mut [f64; 2]) -> Result<()> {
        Ok(())
    }

    fn anchor(&mut self, at: PartAt, x: &mut f64, y: &mut f64) -> Result<()> {
        if self.sel.anchors.contains(&at.index) { self.point(x, y, self.step) } else { Ok(()) }
    }

    fn guide(&mut self, at: PartAt, guide: &mut Guide) -> Result<()> {
        if self.sel.local_guides.contains(&at.index) { map_guide(self.p, guide, self.m, Holder::Layer, self.width) } else { Ok(()) }
    }

    fn hint(&mut self, _at: PartAt, hint: &mut Hint) -> Result<bool> {
        if !self.sel.stored_hints {
            return Ok(true);
        }
        hint_place::map(hint, self.m, |v| {
            let v = round_to_grid(v, self.step);
            if in_range(v) { Ok(v) } else { Err(self.p.bad(format!("the result puts a hint at {v}, beyond ±{MAX_COORDINATE}"))) }
        })
    }

    fn annotation(&mut self, at: PartAt, note: NoteMut<'_>) -> Result<()> {
        if self.sel.annotations.contains(&at.index) { self.point(note.x, note.y, 0.0) } else { Ok(()) }
    }
}

/// Runs `edit`, which moves the points `touched`, then turns the handles of the smooth nodes next
/// to a line in those paths back onto their lines ([`super::node::keep_tangents`]), except the
/// handles in `placed`.
fn keeping_tangents<T>(
    layer: &mut Layer,
    side: LayerSide,
    touched: &BTreeSet<NodeRef>,
    placed: &BTreeSet<NodeRef>,
    step: f64,
    edit: impl FnOnce(&mut Layer) -> Result<T>,
) -> Result<T> {
    let paths: BTreeSet<usize> = touched.iter().map(|p| p.0).collect();
    let before: Vec<(usize, Vec<Point>)> = {
        let parts = layer.parts(side);
        paths.into_iter().filter_map(|i| Some((i, parts.path(i)?.nodes.iter().map(Node::point).collect()))).collect()
    };
    let out = edit(layer)?;
    let mut parts = layer.parts_mut(side);
    for (i, old) in before {
        if let Some(path) = parts.path_mut(i) {
            super::node::keep_tangents(path, &old, step, |j| placed.contains(&(i, j)));
        }
    }
    Ok(out)
}

/// Where Cursivy puts the nodes of `sel` that it moves off the place the map `m` gives them,
/// unrounded. It reads the outline, and a super-smooth node goes as far from where it is drawn as its place in the outline goes.
fn cursivy_places(p: &Params, parts: LayerParts, sel: &Selection, m: Affine, options: po::CursivyOptions) -> Result<Vec<(usize, usize, Point)>> {
    let moves = |s: usize, n: usize| sel.shapes.contains(&s) || sel.points.contains(&(s, n));
    let (mut contours, mut upright, mut shapes) = (Vec::new(), Vec::new(), Vec::new());
    for (i, shape) in parts.shapes.iter().enumerate() {
        let Shape::Path(path) = shape else { continue };
        let read = path.settled();
        let nodes = read
            .nodes
            .iter()
            .enumerate()
            .map(|(k, n)| po::Node {
                point: if moves(i, k) { m * n.point() } else { n.point() },
                kind: match n.kind {
                    NodeKind::Line => po::NodeKind::Line,
                    NodeKind::Curve => po::NodeKind::Curve,
                    NodeKind::QCurve => po::NodeKind::QCurve,
                    NodeKind::OffCurve => po::NodeKind::OffCurve,
                },
                smooth: n.smooth,
                tag: None,
            })
            .collect();
        let contour = po::Contour::new(path.closed, nodes);
        let mut unmoved = contour.clone();
        for (node, n) in unmoved.nodes.iter_mut().zip(&read.nodes) {
            node.point = n.point();
        }
        // A path that makes no outline is slanted only.
        if contour.to_bez().is_ok() {
            contours.push(contour);
            upright.push(unmoved);
            shapes.push(i);
        }
    }
    let shape = |c: usize| shapes.get(c).copied();
    let places = po::cursivy(&contours, |c, n| shape(c).is_some_and(|s| moves(s, n)), options).map_err(|e| p.bad(e.to_string()))?;
    // Cursivy corrects the curves; the straight diagonals are corrected on the outline it leaves.
    let mut corrected = contours.clone();
    for (c, n, at) in places {
        if let Some(node) = corrected.get_mut(c).and_then(|c| c.nodes.get_mut(n)) {
            node.point = at;
        }
    }
    po::keep_diagonals(&upright, &mut corrected, 0.0);
    let places = contours.iter().zip(&corrected).enumerate().flat_map(|(c, (sheared, now))| {
        let changed = sheared.nodes.iter().zip(&now.nodes).enumerate();
        changed.filter(|(_, (a, b))| a.point != b.point).map(move |(n, (_, b))| (c, n, b.point))
    });
    let places: Vec<_> = places.filter(|(c, n, _)| shape(*c).is_some_and(|s| moves(s, *n))).collect();
    let off = |s: usize, n: usize| {
        let path = parts.path(s).filter(|path| path.nodes.get(n).is_some_and(Node::is_super_smooth))?;
        let (drawn, place) = (path.nodes.get(n)?.point(), path.effective_place(n).ok()?);
        Some(m * drawn - m * place)
    };
    let at_node = |(c, n, at): (usize, usize, Point)| shape(c).map(|s| (s, n, at + off(s, n).unwrap_or(Vec2::ZERO)));
    Ok(places.into_iter().filter_map(at_node).collect())
}

// ── Running a transformation ───────────────────────────────────────────────────────────────────

/// The layers a transformation changes: one target object (`glyph`, with or without target
/// lists), or the same layer of several glyphs (`glyphs`; with `many_layers`, `layers` names
/// several). With `all_glyphs`, neither given means every glyph.
fn jobs(p: &Params, font: &Font, many_layers: bool, all_glyphs: bool) -> Result<Vec<Targets>> {
    if p.get("glyph").is_some() {
        if p.get("glyphs").is_some() {
            return Err(p.bad("give `glyph` (with target lists) or `glyphs`, not both"));
        }
        if p.get("layers").is_some() {
            return Err(p.bad("`layers` goes with `glyphs`; with `glyph`, give `layer`"));
        }
        return Ok(vec![Targets::parse(p)?]);
    }
    for key in ["points", "segments", "segment", "shapes", "anchors", "guides", "annotations"] {
        if p.get(key).is_some() {
            return Err(p.bad(format!("`{key}` names things in one glyph: give `glyph`, not `glyphs`")));
        }
    }
    let glyphs = match p.opt_glyphs("glyphs", font)? {
        Some(g) => g,
        None if all_glyphs => font.glyphs.as_arcs().iter().map(|g| g.name.clone()).collect(),
        None => return Err(p.bad("`glyph` or `glyphs` is required")),
    };
    let side = match p.opt_str("side")? {
        None => LayerSide::Foreground,
        Some(s) => LayerSide::parse(s).ok_or_else(|| p.bad(format!("`side` must be \"foreground\" or \"background\", got \"{s}\"")))?,
    };
    let mut layers: Vec<Option<String>> = vec![p.opt_str("layer")?.map(str::to_string)];
    // Glyphs named together need not match: each of their drawings is changed by itself.
    let every = p.bool_or("matchLayers", false)? && p.get("layers").is_none();
    if many_layers && let Some(a) = p.opt_array("layers")? {
        if p.get("layer").is_some() {
            return Err(p.bad("give `layer` or `layers`, not both"));
        }
        if a.len() > MAX_LAYERS {
            return Err(p.bad(format!("`layers` holds {} ids; at most {MAX_LAYERS} are allowed", a.len())));
        }
        let mut seen = HashSet::new();
        layers = p.strings("layers")?.into_iter().filter(|id| seen.insert(*id)).map(|id| Some(id.to_string())).collect();
    }
    if glyphs.len().saturating_mul(layers.len()) > MAX_LAYER_JOBS {
        return Err(p.bad(format!("this would change more than {MAX_LAYER_JOBS} layers")));
    }
    let mut out = Vec::with_capacity(glyphs.len().saturating_mul(layers.len()));
    for name in &glyphs {
        let sources = font.glyph(name).filter(|_| every).map(|glyph| {
            let sources = glyph.layers.iter().filter(|layer| layer.is_source_layer());
            let drawn = sources.filter(|layer| layer.has_side(side));
            drawn.map(|layer| Some(layer.id.clone())).collect::<Vec<_>>()
        });
        let layers = sources.as_ref().unwrap_or(&layers);
        if out.len().saturating_add(layers.len()) > MAX_LAYER_JOBS {
            return Err(p.bad(format!("this would change more than {MAX_LAYER_JOBS} layers")));
        }
        for layer in layers {
            let mut t = Targets::new(p.command(), name.clone(), layer.clone());
            t.side = side;
            out.push(t);
        }
    }
    Ok(out)
}

/// Takes the layers of locked glyphs out of the `jobs` of a run over `glyphs` and returns their `skipped` entries, one
/// a glyph. The one `glyph` stays in: [`run_jobs`] refuses it when it is locked.
fn skip_locked_jobs(p: &Params, font: &Font, jobs: &mut Vec<Targets>) -> Vec<Value> {
    let mut skipped = Vec::new();
    if p.get("glyph").is_some() {
        return skipped;
    }
    // Jobs come glyph by glyph.
    let mut last = None;
    jobs.retain(|t| {
        let held = font.glyph(&t.glyph).is_some_and(|g| g.info.locked);
        if held && last.as_ref() != Some(&t.glyph) {
            skipped.push(locked_entry(&t.glyph));
            last = Some(t.glyph.clone());
        }
        !held
    });
    skipped
}

/// Adds to `jobs`, the one layer of `glyph`, the layers that `matchLayers` matches with it. A layer in which something the
/// targets name is locked is left out.
fn matched_jobs(p: &Params, font: &Font, jobs: &mut Vec<Targets>) -> Result<Option<Plan>> {
    let ([t], true) = (jobs.as_slice(), p.get("glyph").is_some()) else { return Ok(None) };
    // Without target lists `image` is the image alone, which belongs to the edited layer.
    if !t.has_lists() && super::image::targeted(p)? {
        return Ok(None);
    }
    let (plan, more) = matched(p, font, t, |t, r| movable(t, r.parts, r.master).map(|_| ()))?;
    jobs.extend(more);
    Ok(plan)
}

/// The paths of a side that `sel` moves whole.
fn whole_paths(parts: LayerParts, sel: &Selection) -> BTreeSet<usize> {
    let named = |i: usize, nodes: usize| nodes > 0 && (0..nodes).all(|n| sel.points.contains(&(i, n)));
    let paths = parts.shapes.iter().enumerate().filter_map(|(i, s)| if let Shape::Path(path) = s { Some((i, path.nodes.len())) } else { None });
    paths.filter(|&(i, nodes)| sel.shapes.contains(&i) || named(i, nodes)).map(|(i, _)| i).collect()
}

/// What [`run_jobs`] did.
struct Ran {
    /// The origin used in each layer.
    origins: Vec<Point>,
    /// `{glyph, layer, hints}` for each layer with attachments that are not mirrored exactly
    /// ([`mirror_attached`]).
    inexact: Vec<Value>,
    /// `{glyph, layer, components}` for each layer with components taken out of automatic alignment
    /// ([`leave_where_put`]).
    freed: Vec<Value>,
    /// With `copy`, the duplicate in the first job's layer.
    copy: Option<Targets>,
}

/// The jobs of a transformation of a copy: what each of `jobs` names is duplicated where it stands, and the job is of
/// the duplicate. A job with nothing to duplicate is left out, never kept: without lists it would be the whole layer.
fn duplicated(font: &mut Font, data: &GlyphData, jobs: &[Targets]) -> Result<Vec<Targets>> {
    let mut out = Vec::with_capacity(jobs.len());
    for t in jobs {
        let mut of = t.clone();
        {
            let r = t.resolve(font)?;
            crate::check_unlocked(r.glyph)?;
            let sel = movable(t, r.parts, r.master)?;
            if sel.whole_layer {
                of.shapes = sel.shapes.into_iter().collect();
            }
        }
        if of.has_lists() {
            // Not to the grid: the transformation rounds what it moves, and a copy is to come out as the original would.
            let made = duplicate(font, data, &of, 0.0)?;
            if made.has_lists() {
                out.push(made);
            }
        }
    }
    match (out.is_empty(), jobs.first()) {
        (true, Some(t)) => Err(t.bad("there is nothing to copy: a copy is made of whole paths, segments, components and anchors")),
        _ => Ok(out),
    }
}

/// Whether a job changes the placed image only: it is given without target lists.
fn image_alone(image: bool, t: &Targets) -> bool {
    image && !t.has_lists()
}

/// Runs `lin` about `origin`, then `shift`, on every job, as one undo step. A `lin` that mirrors
/// flips the corners and caps of the paths it moves whole ([`mirror_attached`]).
///
/// `image` is the box of the placed image of the first job's layer when the image is transformed too:
/// see [`image_bounds`]. Anchors that go along ([`along`]) do not count for a box origin, which is that of what was
/// named. `settings` holds the rest of a transformation: the optical correction of
/// its slant, for which every layer's master needs its stems ([`primary_stems`]), and the metrics
/// changed once every layer is transformed.
///
/// Every layer's origin is found before any layer changes, so the result does not depend on the
/// order of the glyphs, and a composite and its base transformed together both move once.
#[allow(clippy::too_many_arguments)]
fn run_jobs(
    s: &mut Session,
    p: &Params,
    label: &str,
    jobs: &[Targets],
    origin: Origin,
    lin: Affine,
    shift: Vec2,
    image: Option<Rect>,
    settings: Option<&Transformations>,
    copy: bool,
    kept: &strokes::Plan,
) -> Result<Ran> {
    let step = if settings.is_some_and(|t| t.exact) { 0.0 } else { grid(s.font()?) };
    let keep = p.bool_or("keepAlignment", false)?;
    // The advance width goes with a scale of whole letters: the outline then scales from x = 0, so both sidebearings do.
    let wider = width_factor(p, lin)?;
    let data = s.glyph_data()?;
    s.edit_told(label, |font, told| {
        let copies = if copy { Some(duplicated(font, &data, jobs)?) } else { None };
        let jobs = copies.as_deref().unwrap_or(jobs);
        let chosen = |t: &Targets, r: &ResolvedTargets<'_>| -> Result<Selection> {
            if image_alone(image.is_some(), t) { Ok(Selection::default()) } else { movable(t, r.parts, r.master) }
        };
        let mut maps = Vec::with_capacity(jobs.len());
        let several_glyphs = jobs.windows(2).any(|pair| matches!(pair, [a, b] if a.glyph != b.glyph));
        // Jobs come glyph by glyph: the script is looked up once per glyph.
        let mut glyph_origin: Option<(&str, Origin)> = None;
        for (at, t) in jobs.iter().enumerate() {
            let image = image.filter(|_| at == 0);
            let origin = match glyph_origin {
                Some((name, o)) if name == t.glyph => o,
                _ => {
                    let o = origin_for(origin, font, Some(&data), &t.glyph);
                    glyph_origin = Some((t.glyph.as_str(), o));
                    o
                }
            };
            let r = t.resolve(font)?;
            crate::check_unlocked(r.glyph)?;
            let sel = chosen(t, &r)?;
            let bounds = if matches!(origin, Origin::Box(_)) { union(selection_box(font, r.master, r.parts, &sel), image) } else { None };
            let mut o = origin_point(origin, bounds, font, r.master, r.layer.width);
            if wider.is_some() && !t.has_lists() {
                o.x = 0.0;
            }
            let scale = kept.scales.get(at).copied().unwrap_or(lin);
            let m = match kept.sides.get(at).copied().flatten() {
                // The box of an italic becomes wider or narrower by another share than its letter: the point of the box that
                // stays is the same part of its width as before.
                Some(sides) if bounds.is_some() && !(wider.is_some() && !t.has_lists()) => {
                    Affine::translate(shift + o.to_vec2() - Vec2::new(sides.place(o.x), (scale * o).y)) * scale
                }
                _ => Affine::translate(shift) * about(o, scale),
            };
            let m = match wider.filter(|_| !t.has_lists()) {
                Some(_) => {
                    let leaning = kept.sides.get(at).is_some_and(Option::is_some);
                    Affine::translate(Vec2::new(italic_shift(font, &r, o.y, scale, leaning), 0.0)) * m
                }
                None => m,
            };
            let (left, _) = kept.wider.get(at).copied().unwrap_or_default();
            let m = Affine::translate(Vec2::new(left, 0.0)) * m;
            // Components keep fractions, so those alone turn about the exact point. With several glyphs the maps are all on the
            // grid, or a component would take up the difference between its own and that of its base.
            let rounded = several_glyphs
                || !sel.points.is_empty()
                || sel.shapes.iter().any(|i| r.parts.path(*i).is_some())
                || !sel.anchors.is_empty()
                || !along(r.parts, &sel).is_empty();
            maps.push((o, if rounded { quarter_on_grid(o, m, step) } else { m }));
        }
        let bases = BaseMaps::of(font, jobs, &maps, &kept.middles)?;
        let (mut inexact, mut freed) = (Vec::new(), Vec::new());
        let mut relinks = mirror_attached::Relinks::default();
        for (at, (t, &(_, m))) in jobs.iter().zip(&maps).enumerate() {
            let (sel, placements, master, width, stems) = {
                let r = t.resolve(font)?;
                let mut sel = chosen(t, &r)?;
                let anchors = along(r.parts, &sel);
                sel.anchors.extend(anchors);
                // The letter's own guides go with the whole letter. They are added here so that they do not widen a box origin.
                if sel.whole_layer && !copy {
                    sel.local_guides.extend(r.parts.guides.iter().enumerate().filter(|(_, g)| !g.locked).map(|(i, _)| i));
                }
                sel.stored_hints = takes_hints(r.parts, &sel);
                let placements = bases.placements(p, font, &r, &sel, m)?;
                for (i, _) in &placements {
                    sel.shapes.remove(i);
                }
                let stems = match settings.filter(|s| s.cursivy) {
                    Some(c) => Some(c.cursivy_options(font, r.master).ok_or_else(|| no_stems(p, font, r.master))?),
                    None => None,
                };
                (sel, placements, r.master.id.clone(), r.layer.width, stems)
            };
            let mirrored = t.edit_layer(font, |l| {
                let corrected = match stems {
                    Some(options) => cursivy_places(p, l.parts(t.side), &sel, m, options)?,
                    None => Vec::new(),
                };
                apply(p, l, t.side, &sel, m, step)?;
                let [.., e, f] = m.as_coeffs();
                let mut parts = l.parts_mut(t.side);
                let kept = kept.places.get(at).into_iter().flatten().map(|&(s, n, to)| (s, n, to + Vec2::new(e, f)));
                for (i, placement) in placements {
                    if let Some(Shape::Component(c)) = parts.shapes.get_mut(i) {
                        c.transform = placement;
                    }
                }
                for (s, n, at) in corrected.into_iter().chain(kept) {
                    let node = parts.node_mut(s, n).ok_or_else(|| p.bad(format!("point [{s}, {n}] does not resolve")))?;
                    let q = map_point(p, Affine::IDENTITY, at, step)?;
                    (node.x, node.y) = (q.x, q.y);
                }
                if image.is_some() && at == 0 {
                    let placed = super::image::target_mut(p, t, l)?;
                    placed.place(compose(p, &placed.transform, m)?);
                } else if sel.whole_layer && !copy {
                    let placed = match t.side {
                        LayerSide::Foreground => l.info.image.as_mut(),
                        LayerSide::Background => l.info.background.as_mut().and_then(|b| b.image.as_mut()),
                        // The mask is moved on its image.
                        LayerSide::Mask | LayerSide::BackgroundMask => None,
                    };
                    if let Some(placed) = placed.filter(|image| !image.locked) {
                        placed.place(compose(p, &placed.transform, m)?);
                    }
                }
                if !(mirror_attached::mirrors(lin) && t.side == LayerSide::Foreground) {
                    return Ok(mirror_attached::Mirrored::default());
                }
                let whole = whole_paths(l.parts(t.side), &sel);
                mirror_attached::mirror(p, l, &t.glyph, &whole, lin)
            })?;
            if !mirrored.turns.is_empty() {
                // An attachment is at the other end of its segment now, which its node's id does not say.
                told.done.insert(&t.glyph, &t.resolve(font)?.layer.id, LayerSide::Foreground);
            }
            relink(font, p, t, mirrored.turns, &mut relinks)?;
            // A run over `glyphs` changes the letters the components show as well, and alignment places them on those.
            if m != Affine::IDENTITY && p.get("glyph").is_some() && !keep {
                freed.extend(leave_where_put(font, &data, t, &sel.shapes)?);
            }
            if !mirrored.inexact.is_empty() {
                inexact.push(json!({"glyph": t.glyph, "layer": t.resolve(font)?.layer.id, "hints": mirrored.inexact}));
            }
            if !sel.global_guides.is_empty() {
                let masters = Arc::make_mut(&mut font.masters);
                let master = masters.iter_mut().find(|x| x.id == master).ok_or_else(|| p.bad(format!("there is no master `{master}`")))?;
                for &i in &sel.global_guides {
                    let g = master.guides.get_mut(i).ok_or_else(|| p.bad(format!("global guide {i} does not resolve")))?;
                    map_guide(p, g, m, Holder::Master, width)?;
                }
            }
        }
        relinks.apply(font).map_err(|m| p.bad(m))?;
        for (at, t) in jobs.iter().enumerate().filter(|(_, t)| !t.has_lists() && t.side == LayerSide::Foreground) {
            let (left, right) = kept.wider.get(at).copied().unwrap_or_default();
            if wider.is_some() || left + right != 0.0 {
                let width = round_to_grid(t.resolve(font)?.layer.width * wider.unwrap_or(1.0) + left + right, step);
                let mode = tm::Mode::Width { width: Shift { value: width, relative: false }, difference: tm::Difference::Right };
                tm::change_targets(p, font, std::slice::from_ref(t), mode, step)?;
            }
        }
        if let Some(settings) = settings {
            if let Some(mode) = settings.metrics_mode() {
                tm::change_targets(p, font, jobs, mode, step)?;
            } else if settings.exact {
                // The export filter scales the advances with the outline.
                for t in jobs.iter().filter(|t| !t.has_lists() && t.side == LayerSide::Foreground) {
                    if settings.scale.0 != 100.0 {
                        let width = t.resolve(font)?.layer.width * settings.scale.0 / 100.0;
                        let mode = tm::Mode::Width { width: Shift { value: width, relative: false }, difference: tm::Difference::Right };
                        tm::change_targets(p, font, std::slice::from_ref(t), mode, step)?;
                    }
                    if settings.scale.1 != 100.0 && t.resolve(font)?.layer.info.vert_width.is_some() {
                        t.edit_layer(font, |l| scale_height(p, l, settings.scale.1 / 100.0))?;
                    }
                }
            }
        }
        let copy = copies.as_ref().and_then(|c| c.first()).cloned();
        Ok(Ran { origins: maps.into_iter().map(|(o, _)| o).collect(), inexact, freed, copy })
    })
}

/// What a scale with `width` multiplies the advance widths by; `None` without it, and where nothing gets wider or narrower.
fn width_factor(p: &Params, lin: Affine) -> Result<Option<f64>> {
    let [x, b, c, ..] = lin.as_coeffs();
    let scales = b == 0.0 && c == 0.0 && x.is_finite() && x > 0.0 && (x - 1.0).abs() > 1e-9;
    Ok((p.bool_or("width", false)? && scales).then_some(x))
}

/// How far sideways a letter goes so that its scale about (0, `y`), together with its advance width, scales both sidebearings
/// alike: those of an italic are measured along its slant from half the x-height, not from `y`. 0 in an upright master. With
/// `leaning` the scale keeps the angle of the letter.
fn italic_shift(font: &Font, r: &ResolvedTargets<'_>, y: f64, scale: Affine, leaning: bool) -> f64 {
    let [across, _, _, up, ..] = scale.as_coeffs();
    let share = if leaning { 1.0 - across } else { across * (1.0 - up) / up };
    let by = glyphcraft_spacing::measure::slant_at(font, r.glyph, r.layer, y) * share;
    if by.is_finite() { by } else { 0.0 }
}

/// Multiplies the advance height that `layer` states by `by`.
fn scale_height(p: &Params, layer: &mut Layer, by: f64) -> Result<()> {
    let Some(height) = layer.info.vert_width.map(|h| h * by) else { return Ok(()) };
    if !in_range(height) {
        return Err(p.bad(format!("the result has an advance height of {height}, beyond ±{MAX_COORDINATE}")));
    }
    layer.info.vert_width = Some(height);
    Ok(())
}

/// Notes in `relinks` the paths `turns` of job `t`'s layer that were reversed, so that the links of
/// its master stay on their nodes. A master's links name the nodes of master layers.
fn relink(font: &mut Font, p: &Params, t: &Targets, turns: mirror_attached::Turns, relinks: &mut mirror_attached::Relinks) -> Result<()> {
    if turns.is_empty() {
        return Ok(());
    }
    let master = {
        let r = t.resolve(font)?;
        r.layer.is_master_layer().then(|| r.master.id.clone())
    };
    master.map_or(Ok(()), |id| relinks.add(font, &id, &t.glyph, turns).map_err(|m| p.bad(m)))
}

fn result(jobs: &[Targets], ran: &Ran, locked: Vec<Value>) -> Value {
    let mut names: Vec<&str> = Vec::new();
    for t in jobs {
        if names.last() != Some(&t.glyph.as_str()) {
            names.push(&t.glyph);
        }
    }
    let mut out = json!({"glyphs": names, "layers": jobs.len()});
    if let Some(map) = out.as_object_mut() {
        if let [o] = ran.origins.as_slice() {
            map.insert("origin".into(), json!([o.x, o.y]));
        }
        if !ran.inexact.is_empty() {
            map.insert("inexact".into(), json!(ran.inexact));
        }
    }
    if let Some(copy) = &ran.copy
        && let Some(map) = out.as_object_mut()
    {
        map.insert("selection".into(), copy.to_json());
    }
    report_freed(&mut out, &ran.freed);
    report_locked(&mut out, locked);
    out
}

/// With `image: true`, the box of the layer's placed image: the image of one glyph's layer
/// only, refused when it is missing or locked. `None` without the flag.
fn image_bounds(s: &Session, p: &Params, jobs: &[Targets]) -> Result<Option<Rect>> {
    if !super::image::targeted(p)? {
        return Ok(None);
    }
    let ([t], true) = (jobs, p.get("glyph").is_some()) else {
        return Err(p.bad("`image` names the placed image of one layer: give `glyph`, not `glyphs`"));
    };
    super::image::shown_box(s, p, t).map(Some)
}

/// The foreground layer of each job, with its id and the name of its glyph.
fn drawn_layers(font: &Font, jobs: &[Targets]) -> Vec<(String, String, Layer)> {
    let drawn = jobs.iter().filter(|t| t.side == LayerSide::Foreground);
    drawn.filter_map(|t| Some((t.layer_id(font).ok()?, t.glyph.clone(), t.resolve(font).ok()?.layer.clone()))).collect()
}

/// One Palette transformation.
///
/// A transformation that undoes the last one exactly (`transform.oppositeButtonsExact`) gives back
/// the layers from before that one instead of mapping the rounded coordinates again: see
/// [`LastPalette`].
fn palette(s: &mut Session, v: &Value, id: &'static str, label: &str, lin: impl FnOnce(&Params) -> Result<Affine>) -> Result<Value> {
    let p = Params::new(id, v)?;
    let lin = lin(&p)?;
    let origin = parse_origin(&p, Origin::Box(BoxPoint::Center))?;
    let strokes = if id == "transform.scale" { strokes::Strokes::parse(&p)? } else { None };
    let mut jobs = jobs(&p, s.font()?, strokes.is_some(), false)?;
    let image = image_bounds(s, &p, &jobs)?;
    let locked = skip_locked_jobs(&p, s.font()?, &mut jobs);
    let copy = p.bool_or("copy", false)?;
    if copy && strokes.is_some() {
        return Err(p.bad("`strokes` changes what is there: leave out `copy` or `strokes`"));
    }
    if copy && (image.is_some() || p.get("corners").is_some() || p.get("caps").is_some()) {
        return Err(p.bad("a placed image, `corners` and `caps` are not copied: leave out `copy` or them"));
    }
    // Every glyph is locked: the last transformation stays the one the next may undo exactly.
    if jobs.is_empty() {
        return Ok(result(&jobs, &Ran { origins: Vec::new(), inexact: Vec::new(), freed: Vec::new(), copy: None }, locked));
    }
    let plan = matched_jobs(&p, s.font()?, &mut jobs)?;
    // A drag with the Rotate or Scale tool previews from the interaction's start: no memory. Nor for a copy, which
    // the opposite button does not take away.
    if copy || s.interaction().is_some() || strokes.is_some() {
        let blends = strokes.as_ref().is_some_and(strokes::Strokes::blends);
        let doc = s.doc()?.id;
        let mut kept = match &strokes {
            Some(strokes) => {
                let originals = std::mem::take(s.slot_mut::<strokes::Originals>());
                let planned = strokes::plan(&p, s.font()?, &mut jobs, lin, strokes, (&originals, doc));
                *s.slot_mut::<strokes::Originals>() = originals;
                planned?
            }
            None => Default::default(),
        };
        s.slot_mut::<LastPalette>().0 = None;
        let mut locked = locked;
        locked.append(&mut kept.skipped);
        if jobs.is_empty() {
            return Ok(result(&jobs, &Ran { origins: Vec::new(), inexact: Vec::new(), freed: Vec::new(), copy: None }, locked));
        }
        let before = if blends { drawn_layers(s.font()?, &jobs) } else { Vec::new() };
        let ran = run_jobs(s, &p, label, &jobs, origin, lin, Vec2::ZERO, image, None, copy, &kept)?;
        for (at, glyph, layer) in before {
            let after = s.font()?.glyph(&glyph).and_then(|g| g.layer(&at)).cloned();
            if let Some(after) = after {
                s.slot_mut::<strokes::Originals>().note(doc, &glyph, layer, after);
            }
        }
        let mut out = with_matched(result(&jobs, &ran, locked), plan);
        if !kept.narrow.is_empty()
            && let Some(map) = out.as_object_mut()
        {
            map.insert("narrow".into(), json!(kept.narrow));
        }
        if !kept.thinned.is_empty()
            && let Some(map) = out.as_object_mut()
        {
            map.insert("thinned".into(), json!(kept.thinned));
        }
        return Ok(out);
    }
    let (doc, before) = {
        let d = s.doc()?;
        (d.id, d.font.clone())
    };
    let wider = p.bool_or("width", false)?;
    let step = PaletteStep { doc, revision: 0, before, jobs, image: image.is_some(), origin, lin, wider, origins: Vec::new() };
    let ran = match undone_layers(s, &step)? {
        Some((layers, origins)) => {
            restore(s, &p, label, &step.jobs, layers, step.image, mirror_attached::mirrors(lin))?;
            Ran { origins, inexact: Vec::new(), freed: Vec::new(), copy: None }
        }
        None => run_jobs(s, &p, label, &step.jobs, origin, lin, Vec2::ZERO, image, None, false, &Default::default())?,
    };
    let out = with_matched(result(&step.jobs, &ran, locked), plan);
    let revision = s.doc()?.revision;
    s.slot_mut::<LastPalette>().0 = Some(PaletteStep { revision, origins: ran.origins, ..step });
    Ok(out)
}

/// The commands that Transform Again repeats.
const TURNS: [&str; 10] = [
    "transform.mirrorHorizontal",
    "transform.mirrorVertical",
    "transform.scale",
    "transform.reverseScale",
    "transform.rotateClockwise",
    "transform.rotateCounterclockwise",
    "transform.slantLeft",
    "transform.slantRight",
    "transform.slantDown",
    "transform.slantUp",
];
/// What they are told beside their targets.
const TOLD: [&str; 7] = ["angle", "x", "y", "origin", "copy", "width", "strokes"];
/// How many commands back Transform Again looks: a window asks whether there is one at each change.
const MOST_BACK: usize = 1_000;

/// The last of [`TURNS`] that ran, by itself or as a step of a batch, with what it was told beside its targets. A mirror
/// of corners or caps in place is none of them. One that was kept to a single master (`matchLayers: false`) says so.
pub fn last_turn(s: &Session) -> Option<(&'static str, Map<String, Value>)> {
    let turn = |id: &str, params: &Value| {
        let id = TURNS.into_iter().find(|turn| *turn == id)?;
        // A mirror of `corners` or `caps` flips them where they sit, as their scale does, and names them by their
        // places in one layer: repeated without them it would mirror a whole layer.
        if params.get("corners").is_some() || params.get("caps").is_some() {
            return None;
        }
        let mut told: Map<String, Value> = TOLD.iter().filter_map(|key| Some(((*key).to_string(), params.get(*key)?.clone()))).collect();
        if params.get("matchLayers") == Some(&Value::Bool(false)) {
            told.insert("matchLayers".into(), Value::Bool(false));
        }
        Some((id, told))
    };
    s.journal().iter().rev().take(MOST_BACK).find_map(|(id, params)| {
        turn(id, params).or_else(|| {
            let steps = params.get("steps").filter(|_| id == "command.batch")?.as_array()?;
            steps.iter().rev().find_map(|step| turn(step.get("command")?.as_str()?, step.get("params")?))
        })
    })
}

/// What Transform Again says before there is anything to repeat.
pub const NO_TURN: &str = "nothing was flipped, turned, scaled or slanted yet";

fn can_turn_again(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    last_turn(s).map(|_| ()).ok_or_else(|| NO_TURN.into())
}

fn again(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("transform.again", v)?;
    let (id, mut told) = last_turn(s).ok_or_else(|| p.bad(NO_TURN))?;
    let mut params = v.as_object().cloned().unwrap_or_default();
    if params.contains_key("matchLayers") {
        told.remove("matchLayers");
    }
    params.extend(told);
    let params = Value::Object(params);
    let mut out = s.execute(id, &params)?;
    if let Some(out) = out.as_object_mut() {
        out.insert("repeated".into(), json!({"command": id, "params": params}));
    }
    Ok(out)
}

/// The last Palette transformation, kept for the one after it (`transform.oppositeButtonsExact`).
///
/// A session slot is not rolled back with a failing command, so it is written only after the
/// transformation succeeded, and it names the document's revision right after it: any other
/// change, an undo included, gives the document a revision never used before.
#[derive(Default)]
struct LastPalette(Option<PaletteStep>);

struct PaletteStep {
    doc: u64,
    revision: u64,
    /// The font before the transformation.
    before: Arc<Font>,
    jobs: Vec<Targets>,
    image: bool,
    origin: Origin,
    lin: Affine,
    /// Whether the advance widths went with it.
    wider: bool,
    /// The origin used in each layer.
    origins: Vec<Point>,
}

/// When `next` undoes the remembered transformation: the layers it changed as they were before
/// it, by job, and the origins it used. `None` when anything differs: the document, its
/// revision, the targets, the image flag, the origin, or a linear map that is not the inverse.
fn undone_layers(s: &Session, next: &PaletteStep) -> Result<Option<(Vec<Layer>, Vec<Point>)>> {
    let Some(last) = s.slot::<LastPalette>().and_then(|l| l.0.as_ref()) else { return Ok(None) };
    let same = last.doc == next.doc
        && last.revision == s.doc()?.revision
        && last.image == next.image
        && last.origin == next.origin
        && last.wider == next.wider
        && last.jobs.len() == next.jobs.len()
        && last.jobs.iter().zip(&next.jobs).all(|(a, b)| same_targets(a, b))
        && undoes(last.lin, next.lin);
    if !same {
        return Ok(None);
    }
    let mut layers = Vec::with_capacity(last.jobs.len());
    for t in &last.jobs {
        // A layer the transformation added has nothing to go back to: map it as usual.
        let Ok(r) = t.resolve(&last.before) else { return Ok(None) };
        layers.push(r.layer.clone());
    }
    Ok(Some((layers, last.origins.clone())))
}

/// Whether two target objects name the same things (the command that parsed them aside).
fn same_targets(a: &Targets, b: &Targets) -> bool {
    a.glyph == b.glyph
        && a.layer == b.layer
        && a.side == b.side
        && a.points == b.points
        && a.segments == b.segments
        && a.shapes == b.shapes
        && a.anchors == b.anchors
        && a.guides == b.guides
        && a.annotations == b.annotations
}

/// Whether `next` after `last` is the identity, up to floating-point error: mirror twice,
/// scale by s and by 1/s, rotate or slant by +a and −a.
fn undoes(last: Affine, next: Affine) -> bool {
    const TOLERANCE: f64 = 1e-9;
    let [a, b, c, d, e, f] = (next * last).as_coeffs();
    [a - 1.0, b, c, d - 1.0, e, f].iter().all(|v| v.abs() <= TOLERANCE)
}

/// Puts back each job's layer from before the transformation being undone, and the master's
/// global guides where a job moved some, as one undo step. `mirrored`: that transformation
/// mirrored, so it reversed the paths of a layer with corners on them; with `image` alone it moved no path.
fn restore(s: &mut Session, p: &Params, label: &str, jobs: &[Targets], layers: Vec<Layer>, image: bool, mirrored: bool) -> Result<()> {
    let before = s.slot::<LastPalette>().and_then(|l| l.0.as_ref()).map(|l| l.before.clone()).ok_or_else(|| p.bad("nothing to undo exactly"))?;
    s.edit_told(label, |font, told| {
        let mut relinks = mirror_attached::Relinks::default();
        for (t, old) in jobs.iter().zip(layers) {
            told.done.put_back(&t.glyph, &old.id);
            let turns = if mirrored && t.side == LayerSide::Foreground && !image_alone(image, t) {
                let r = t.resolve(font)?;
                mirror_attached::turns(r.layer, &whole_paths(r.parts, &selection(t, r.parts)))
            } else {
                mirror_attached::Turns::new()
            };
            t.edit_layer(font, |l| {
                *l = old;
                Ok(())
            })?;
            relink(font, p, t, turns, &mut relinks)?;
            if t.guides.iter().any(|g| g.scope == GuideScope::Global) {
                // The guides put back hold the links from before: only what comes after may move those.
                relinks.apply(font).map_err(|m| p.bad(m))?;
                let (id, guides) = {
                    let r = t.resolve(&before)?;
                    (r.master.id.clone(), r.master.guides.clone())
                };
                let masters = Arc::make_mut(&mut font.masters);
                let m = masters.iter_mut().find(|x| x.id == id).ok_or_else(|| p.bad(format!("there is no master `{id}`")))?;
                m.guides = guides;
                told.done.put_back("", &id);
            }
        }
        relinks.apply(font).map_err(|m| p.bad(m))
    })
}

/// `x` and `y` in percent (`y` defaults to `x`).
fn percents(p: &Params) -> Result<(f64, f64)> {
    let x = p.f64("x")?;
    let y = p.opt_f64("y")?.unwrap_or(x);
    if x.abs() > MAX_PERCENT || y.abs() > MAX_PERCENT {
        return Err(p.bad(format!("scale percentages must be within ±{MAX_PERCENT}")));
    }
    Ok((x, y))
}

/// The shear factor for a slant angle (strictly between -90° and 90°).
fn slant_factor(p: &Params, key: &str, degrees: f64) -> Result<f64> {
    if degrees.abs() >= 90.0 {
        return Err(p.bad(format!("`{key}` must be between -90 and 90 degrees, got {degrees}")));
    }
    Ok(degrees.to_radians().tan())
}

fn mirror_horizontal(s: &mut Session, v: &Value) -> Result<Value> {
    const ID: &str = "transform.mirrorHorizontal";
    const LABEL: &str = "Mirror Horizontally";
    if let Some(out) = mirror_attachments(s, v, true, ID, LABEL)? {
        return Ok(out);
    }
    palette(s, v, ID, LABEL, |_| Ok(Affine::new([-1.0, 0.0, 0.0, 1.0, 0.0, 0.0])))
}

fn mirror_vertical(s: &mut Session, v: &Value) -> Result<Value> {
    const ID: &str = "transform.mirrorVertical";
    const LABEL: &str = "Mirror Vertically";
    if let Some(out) = mirror_attachments(s, v, false, ID, LABEL)? {
        return Ok(out);
    }
    palette(s, v, ID, LABEL, |_| Ok(Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 0.0])))
}

/// The keys mirroring with `corners` or `caps` does not take: the attachments flip in place, on
/// the foreground of one glyph's layer.
const NOT_WITH_ATTACHMENTS: [&str; 10] = ["glyphs", "side", "points", "segments", "shapes", "anchors", "guides", "annotations", "image", "origin"];

/// Mirroring with `corners` or `caps` flips those components in place, as their scale does
/// (`setScale` with `flip`), as one undo step named after the mirror; `None` without either.
fn mirror_attachments(s: &mut Session, v: &Value, horizontal: bool, id: &'static str, label: &str) -> Result<Option<Value>> {
    let (with_corners, with_caps) = (v.get("corners").is_some(), v.get("caps").is_some());
    if !with_corners && !with_caps {
        return Ok(None);
    }
    let p = Params::new(id, v)?;
    if let Some(key) = NOT_WITH_ATTACHMENTS.iter().find(|k| v.get(**k).is_some()) {
        return Err(p.bad(format!("`corners` and `caps` flip components in place: `{key}` is not taken with them")));
    }
    let mut t = Targets::parse(&p)?;
    let mut lists = Vec::new();
    if with_corners {
        lists.push((Attached::Corner, super::corner::corner_list(&p)?));
    }
    if with_caps {
        lists.push((Attached::Cap, super::attach_cap::cap_list(&p)?));
    }
    let layer = t.layer_id(s.font()?)?;
    t.layer = Some(layer.clone());
    let plan = edit_matched(s, &p, &t, label, &lists, |l, lists| {
        lists.iter().try_for_each(|(kind, list)| match kind {
            Attached::Corner => super::corner::flip_corners(&p, l, list, horizontal),
            _ => super::attach_cap::flip_caps(&p, l, list, horizontal),
        })
    })?;
    let mut selection = Targets::new(id, t.glyph.clone(), Some(layer.clone())).to_json();
    let mut out = json!({ "glyph": t.glyph, "layer": layer });
    for (kind, list) in &lists {
        let key = if *kind == Attached::Corner { "corners" } else { "caps" };
        for object in [&mut selection, &mut out] {
            if let Some(o) = object.as_object_mut() {
                o.insert(key.into(), json!(list));
            }
        }
    }
    let font = s.font()?;
    let warning = with_corners
        .then(|| super::corner::fit_warning(font, &t.glyph, &layer))
        .flatten()
        .or_else(|| with_caps.then(|| super::attach_cap::fit_warning(font, &t.glyph, &layer)).flatten());
    if let Some(o) = out.as_object_mut() {
        o.insert("selection".into(), selection);
        if let Some(w) = warning {
            o.insert("warning".into(), json!(w));
        }
    }
    Ok(Some(with_matched(out, plan)))
}

fn restart(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("transform.restart", v)?;
    let from = v.get("from").and_then(Value::as_u64).ok_or_else(|| p.bad("`from` must be a revision"))?;
    let names = v.get("glyphs").and_then(Value::as_array).ok_or_else(|| p.bad("`glyphs` must be a list of names"))?;
    let doc = s.doc()?;
    if doc.revision == from {
        return Ok(json!({"glyphs": 0}));
    }
    let old = doc.history.undo.iter().rev().find(|step| step.revision == from).map(|step| Arc::clone(&step.font));
    let old = old.ok_or_else(|| p.bad("the undo history no longer has that revision"))?;
    let mut count = 0;
    s.edit("Transform", |font| {
        for name in names.iter().filter_map(Value::as_str) {
            let Some(was) = old.glyph(name) else { continue };
            *font.glyph_mut(name)? = Glyph::clone(was);
            count += 1;
        }
        Ok(())
    })?;
    Ok(json!({"glyphs": count}))
}

fn scale(s: &mut Session, v: &Value) -> Result<Value> {
    palette(s, v, "transform.scale", "Scale", |p| {
        let (x, y) = percents(p)?;
        Ok(Affine::scale_non_uniform(x / 100.0, y / 100.0))
    })
}

fn reverse_scale(s: &mut Session, v: &Value) -> Result<Value> {
    palette(s, v, "transform.reverseScale", "Reverse Scale", |p| {
        let (x, y) = percents(p)?;
        if x == 0.0 || y == 0.0 {
            return Err(p.bad("a scale of 0 percent cannot be reversed"));
        }
        Ok(Affine::scale_non_uniform(100.0 / x, 100.0 / y))
    })
}

fn rotate_clockwise(s: &mut Session, v: &Value) -> Result<Value> {
    palette(s, v, "transform.rotateClockwise", "Rotate Clockwise", |p| Ok(rotation(-p.f64("angle")?)))
}

fn rotate_counterclockwise(s: &mut Session, v: &Value) -> Result<Value> {
    palette(s, v, "transform.rotateCounterclockwise", "Rotate Counterclockwise", |p| Ok(rotation(p.f64("angle")?)))
}

fn slant_left(s: &mut Session, v: &Value) -> Result<Value> {
    palette(s, v, "transform.slantLeft", "Slant Left", |p| Ok(Affine::new([1.0, 0.0, -slant_factor(p, "angle", p.f64("angle")?)?, 1.0, 0.0, 0.0])))
}

fn slant_right(s: &mut Session, v: &Value) -> Result<Value> {
    palette(s, v, "transform.slantRight", "Slant Right", |p| Ok(Affine::new([1.0, 0.0, slant_factor(p, "angle", p.f64("angle")?)?, 1.0, 0.0, 0.0])))
}

fn slant_down(s: &mut Session, v: &Value) -> Result<Value> {
    palette(s, v, "transform.slantDown", "Slant Down", |p| Ok(Affine::new([1.0, -slant_factor(p, "angle", p.f64("angle")?)?, 0.0, 1.0, 0.0, 0.0])))
}

fn slant_up(s: &mut Session, v: &Value) -> Result<Value> {
    palette(s, v, "transform.slantUp", "Slant Up", |p| Ok(Affine::new([1.0, slant_factor(p, "angle", p.f64("angle")?)?, 0.0, 1.0, 0.0, 0.0])))
}

// ── Aligning ───────────────────────────────────────────────────────────────────────────────────

/// One object the align buttons move as a whole, with its box.
struct Unit {
    bounds: Rect,
    sel: Selection,
}

/// The paths that `sel` names by their nodes: every on-curve node is named, which is what a selected path is, whatever off-curve
/// nodes lie between them; of a path without on-curve nodes, every node. An open path of two on-curve nodes that is all of
/// `sel` is not one of them: its two ends line up with each other.
fn paths_by_nodes(parts: LayerParts, sel: &Selection) -> BTreeSet<usize> {
    let on_curves = |path: &Path| path.nodes.iter().filter(|n| n.on_curve()).count();
    let named = |i: usize, path: &Path| {
        let only_handles = on_curves(path) == 0;
        let mut nodes = path.nodes.iter().enumerate().filter(|(_, node)| only_handles || node.on_curve());
        !path.nodes.is_empty() && nodes.all(|(n, _)| sel.points.contains(&(i, n)))
    };
    let alone = |i: usize| {
        sel.points.iter().all(|&(s, _)| s == i)
            && sel.shapes.is_empty()
            && sel.anchors.is_empty()
            && sel.local_guides.is_empty()
            && sel.global_guides.is_empty()
            && sel.annotations.is_empty()
    };
    let paths = parts.shapes.iter().enumerate().filter_map(|(i, s)| if let Shape::Path(path) = s { Some((i, path)) } else { None });
    let two_ends = |i: usize, path: &Path| !path.closed && on_curves(path) == 2 && alone(i);
    paths.filter(|&(i, path)| named(i, path) && !two_ends(i, path)).map(|(i, _)| i).collect()
}

/// For each shape of `parts` the one it goes with: a path with the outermost path it lies in, so that a ring keeps its hole,
/// and anything else with itself.
pub fn outer_shapes(parts: LayerParts) -> Vec<usize> {
    let paths = parts.shapes.iter().enumerate().filter_map(|(i, s)| if let Shape::Path(path) = s { Some((i, to_contour(path))) } else { None });
    let (at, contours): (Vec<usize>, Vec<po::Contour>) = paths.unzip();
    let mut out: Vec<usize> = (0..parts.shapes.len()).collect();
    for (path, outer) in po::outermost(&contours).unwrap_or_default().into_iter().enumerate() {
        if let (Some(path), Some(outer)) = (at.get(path), at.get(outer))
            && let Some(out) = out.get_mut(*path)
        {
            *out = *outer;
        }
    }
    out
}

/// The shapes that move as one when those in `picked` are lined up: each goes with its outer path and all that lies in it.
/// Within one ring the paths move by themselves, so that a hole can be centred: when the ring itself is not picked, or with
/// `free`, which says that nothing else is lined up with them.
pub fn moved_as_one(parts: LayerParts, picked: &BTreeSet<usize>, free: bool) -> Vec<BTreeSet<usize>> {
    let outer = outer_shapes(parts);
    let of = |i: usize| outer.get(i).copied().unwrap_or(i);
    let mut wholes: BTreeMap<usize, BTreeSet<usize>> = picked.iter().map(|&i| (of(i), BTreeSet::new())).collect();
    if wholes.len() == 1 && (free || !wholes.keys().all(|outer| picked.contains(outer))) {
        return picked.iter().map(|&i| BTreeSet::from([i])).collect();
    }
    for i in 0..parts.shapes.len() {
        if let Some(whole) = wholes.get_mut(&of(i)) {
            whole.insert(i);
        }
    }
    wholes.into_values().collect()
}

/// The objects of a selection: its shapes, named as such or by their nodes ([`paths_by_nodes`]), each with what goes with it
/// ([`moved_as_one`]); each on-curve node of the other paths with its handles, each lone handle, each anchor, each guide by
/// the point it passes through, each annotation. Without target lists, the shapes of the layer.
fn align_units(font: &Font, master: &Master, parts: LayerParts, sel: &Selection, to: To) -> Vec<Unit> {
    let mut units = Vec::new();
    let picked: BTreeSet<usize> = sel.shapes.union(&paths_by_nodes(parts, sel)).copied().collect();
    let beside = sel.named_points.iter().any(|(s, _)| !picked.contains(s))
        || !(sel.anchors.is_empty() && sel.local_guides.is_empty() && sel.global_guides.is_empty() && sel.annotations.is_empty());
    let wholes = moved_as_one(parts, &picked, to == To::Selection && !beside && !sel.whole_layer);
    let shapes: BTreeSet<usize> = wholes.iter().flatten().copied().collect();
    for whole in wholes {
        let boxes = whole.iter().filter_map(|i| parts.shapes.get(*i)).filter_map(|s| shape_box(font, &master.id, s));
        if let Some(bounds) = boxes.reduce(|a, b| a.union(b)) {
            units.push(Unit { bounds, sel: Selection { shapes: whole, ..Selection::default() } });
        }
    }
    if sel.whole_layer {
        return units;
    }
    let single: BTreeSet<NodeRef> = sel.named_points.iter().filter(|(s, _)| !shapes.contains(s)).copied().collect();
    let mut covered = BTreeSet::new();
    let on_curve = |&(s, n): &(usize, usize)| parts.node(s, n).is_some_and(Node::on_curve);
    for &(s, n) in single.iter().filter(|a| on_curve(a)) {
        let Some(node) = parts.node(s, n) else { continue };
        // A handle between two of the nodes, as quadratic curves have, moves with the first only.
        let points: BTreeSet<_> = std::iter::once((s, n)).chain(handles_of(parts, s, n).into_iter().filter(|h| !covered.contains(h))).collect();
        covered.extend(points.iter().copied());
        units.push(Unit { bounds: dot(node.point()), sel: Selection { points, ..Selection::default() } });
    }
    for &(s, n) in single.iter().filter(|a| !on_curve(a) && !covered.contains(*a)) {
        let Some(node) = parts.node(s, n) else { continue };
        units.push(Unit { bounds: dot(node.point()), sel: Selection { points: BTreeSet::from([(s, n)]), ..Selection::default() } });
    }
    for &i in &sel.anchors {
        let Some(a) = parts.anchors.get(i) else { continue };
        units.push(Unit { bounds: dot(Point::new(a.x, a.y)), sel: Selection { anchors: BTreeSet::from([i]), ..Selection::default() } });
    }
    let at = |g: &Guide, holder: Holder| Point::new(placed_x(g, holder, parts.width), g.y);
    for &i in &sel.local_guides {
        let Some(g) = parts.guides.get(i) else { continue };
        units.push(Unit { bounds: dot(at(g, Holder::Layer)), sel: Selection { local_guides: BTreeSet::from([i]), ..Selection::default() } });
    }
    for &i in &sel.global_guides {
        let Some(g) = master.guides.get(i) else { continue };
        units.push(Unit { bounds: dot(at(g, Holder::Master)), sel: Selection { global_guides: BTreeSet::from([i]), ..Selection::default() } });
    }
    for &i in &sel.annotations {
        let Some(a) = parts.annotations.get(i) else { continue };
        units.push(Unit { bounds: dot(Point::new(a.x, a.y)), sel: Selection { annotations: BTreeSet::from([i]), ..Selection::default() } });
    }
    units
}

fn align(s: &mut Session, v: &Value, id: &'static str, label: &str, edge: Edge) -> Result<Value> {
    let p = Params::new(id, v)?;
    let to = To::parse(&p)?;
    arrange(s, &p, label, Arrange::Align(edge, to))
}

/// Puts the objects that `p` names in the order `how`, as one undo step called `label`.
pub(super) fn arrange(s: &mut Session, p: &Params, label: &str, how: Arrange) -> Result<Value> {
    let t = Targets::parse(p)?;
    let font = s.font()?;
    let units = {
        let r = t.resolve(font)?;
        align_units(font, r.master, r.parts, &movable(&t, r.parts, r.master)?, how.to()).len()
    };
    if units == 0 {
        return Ok(json!({"glyph": t.glyph, "moved": 0, "message": "Nothing is selected to align."}));
    }
    let (least, message) = how.least();
    if units < least {
        return Ok(json!({"glyph": t.glyph, "moved": 0, "message": message}));
    }
    let (plan, more) = matched(p, font, &t, |t, r| movable(t, r.parts, r.master).map(|_| ()))?;
    let data = s.glyph_data()?;
    let (moved, freed) = s.edit(label, |font| {
        let (moved, own) = line_up(font, &data, p, &t, how)?;
        let mut freed: Vec<Value> = own.into_iter().collect();
        for t in &more {
            freed.extend(line_up(font, &data, p, t, how)?.1);
        }
        Ok((moved, freed))
    })?;
    let mut out = json!({"glyph": t.glyph, "moved": moved});
    report_freed(&mut out, &freed);
    Ok(with_matched(out, plan))
}

/// The box that [`To`] names for the layer `r`, whose objects lie in the box `own`.
fn area_of(font: &Font, r: &ResolvedTargets, to: To, own: Rect) -> Rect {
    let (low, high) = match to {
        To::Selection => return own,
        To::Glyph => {
            let drawn = r.parts.shapes.iter().filter_map(|shape| shape_box(font, &r.master.id, shape)).reduce(|a, b| a.union(b)).unwrap_or(own);
            (drawn.y0, drawn.y1)
        }
        To::Heights => {
            let m = master_metrics(font, r.master);
            let top = if super::corner_helpers::is_uppercase(r.glyph) { m.cap_height } else { m.x_height };
            (font.metric_pos(r.master, metric::BASELINE, 0.0), top)
        }
    };
    Rect::new(0.0, low, r.layer.width, high)
}

/// Puts the objects `t` names on its layer in the order `how`. Returns how many moved, and the components taken out of
/// automatic alignment for it.
fn line_up(font: &mut Font, data: &GlyphData, p: &Params, t: &Targets, how: Arrange) -> Result<(usize, Option<Value>)> {
    let step = grid(font);
    let (units, shifts, master, width) = {
        let r = t.resolve(font)?;
        let units = align_units(font, r.master, r.parts, &movable(t, r.parts, r.master)?, how.to());
        let boxes: Vec<Rect> = units.iter().map(|u| u.bounds).collect();
        let Some(own) = boxes.iter().copied().reduce(|a, b| a.union(b)) else { return Ok((0, None)) };
        // A layer with fewer objects than it takes, as another master can have, stays as it is.
        if boxes.len() < how.least().0 {
            return Ok((0, None));
        }
        let shifts = how.shifts(&boxes, area_of(font, &r, how.to(), own));
        (units, shifts, r.master.id.clone(), r.layer.width)
    };
    let moves = || units.iter().zip(shifts.iter().copied()).filter(|(_, d)| *d != Vec2::ZERO);
    // Handles that are objects of their own stay where the alignment puts them.
    let touched: BTreeSet<NodeRef> = units.iter().flat_map(|u| u.sel.points.iter().copied()).collect();
    let lone: BTreeSet<NodeRef> = units.iter().filter(|u| u.sel.points.len() == 1).flat_map(|u| u.sel.points.iter().copied()).collect();
    let mut moved = t.edit_layer(font, |l| {
        keeping_tangents(l, t.side, &touched, &lone, step, |l| {
            let mut moved = 0usize;
            for (u, d) in moves().filter(|(u, _)| u.sel.global_guides.is_empty()) {
                apply(p, l, t.side, &u.sel, Affine::translate(d), step)?;
                moved += 1;
            }
            Ok(moved)
        })
    })?;
    // Global guides belong to the master, not the layer.
    let global: Vec<(usize, Vec2)> = moves().flat_map(|(u, d)| u.sel.global_guides.iter().map(move |&i| (i, d))).collect();
    if !global.is_empty() {
        let masters = Arc::make_mut(&mut font.masters);
        let m = masters.iter_mut().find(|x| x.id == master).ok_or_else(|| p.bad(format!("there is no master `{master}`")))?;
        for (i, d) in global {
            let g = m.guides.get_mut(i).ok_or_else(|| p.bad(format!("global guide {i} does not resolve")))?;
            map_guide(p, g, Affine::translate(d), Holder::Master, width)?;
            moved += 1;
        }
    }
    let shapes = units.iter().flat_map(|u| u.sel.shapes.iter().copied()).collect();
    Ok((moved, leave_where_put(font, data, t, &shapes)?))
}

fn align_left(s: &mut Session, v: &Value) -> Result<Value> {
    align(s, v, "transform.alignLeft", "Align Left", Edge::Left)
}

fn align_center_horizontal(s: &mut Session, v: &Value) -> Result<Value> {
    align(s, v, "transform.alignCenterHorizontal", "Align Horizontal Centers", Edge::CenterHorizontal)
}

fn align_right(s: &mut Session, v: &Value) -> Result<Value> {
    align(s, v, "transform.alignRight", "Align Right", Edge::Right)
}

fn align_top(s: &mut Session, v: &Value) -> Result<Value> {
    align(s, v, "transform.alignTop", "Align Top", Edge::Top)
}

fn align_center_vertical(s: &mut Session, v: &Value) -> Result<Value> {
    align(s, v, "transform.alignCenterVertical", "Align Vertical Centers", Edge::CenterVertical)
}

fn align_bottom(s: &mut Session, v: &Value) -> Result<Value> {
    align(s, v, "transform.alignBottom", "Align Bottom", Edge::Bottom)
}

/// What Align Selection lines up along.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum AlignAxis {
    /// The smallest of the selection's width, its height and, in an italic, its width across the italic angle.
    Auto,
    /// One x.
    X,
    /// One y.
    Y,
    /// One line along the italic angle.
    Slant,
}

/// Path › Align Selection: the selected points onto one coordinate.
fn align_selection(s: &mut Session, v: &Value) -> Result<Value> {
    align_selection_as(s, v, "path.alignSelection")
}

pub(super) fn align_selection_as(s: &mut Session, v: &Value, command: &'static str) -> Result<Value> {
    let p = Params::new(command, v)?;
    let t = Targets::parse(&p)?;
    if !t.guides.is_empty() || !t.annotations.is_empty() {
        return Err(p.bad("aligns nodes, handles and anchors; guides and annotations are not aligned"));
    }
    let axis = match p.opt_str("axis")? {
        None | Some("auto") => AlignAxis::Auto,
        Some("vertical") => AlignAxis::X,
        Some("horizontal") => AlignAxis::Y,
        Some("slant") => AlignAxis::Slant,
        Some(other) => return Err(p.bad(format!("`axis` must be auto, vertical, horizontal or slant, got \"{other}\""))),
    };
    let origin = parse_origin(&p, Origin::Box(BoxPoint::Center))?;
    let plan = Plan::of(s.font()?, &p, &t)?;
    let data = s.glyph_data()?;
    let reply = s.edit(&undo_label(&p, "Align Selection"), |font| {
        let reply = align_in(font, &data, &p, &t, axis, origin)?;
        if let Some(plan) = &plan {
            let axis = match reply.get("axis").and_then(Value::as_str) {
                Some("x") => AlignAxis::X,
                Some("slant") => AlignAxis::Slant,
                Some(_) => AlignAxis::Y,
                None => axis,
            };
            plan.apply_targets(font, &p, &t, |font, at| align_in(font, &data, &p, at, axis, origin).map(|_| ()))?;
        }
        Ok(reply)
    })?;
    Ok(with_matched(reply, plan))
}

/// Align Selection on the layer `t` names. Returns the reply.
fn align_in(font: &mut Font, data: &GlyphData, p: &Params, t: &Targets, axis: AlignAxis, origin: Origin) -> Result<Value> {
    if let Some(out) = super::anchor::align_special(font, data, p, t, axis)? {
        return Ok(out);
    }
    let step = grid(font);
    let r = t.resolve(font)?;
    // Whole paths take part with all their points; a component only in the case above.
    let mut points: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &i in &t.shapes {
        match r.parts.shapes.get(i) {
            Some(Shape::Path(path)) => points.extend((0..path.nodes.len()).map(|n| (i, n))),
            _ => {
                return Err(p.bad(format!(
                    "shape {i} is not a path: a component is aligned only when it is selected with exactly one node; the Palette's align buttons line components up with each other"
                )));
            }
        }
    }
    let sel = movable(t, r.parts, r.master)?;
    points.extend(sel.named_points.iter().copied());
    let anchors = sel.anchors.clone();
    let none = || json!({"glyph": t.glyph, "moved": 0, "message": "Select at least two points to align them."});
    if !t.has_lists() {
        return Ok(none());
    }

    // One node alone goes onto the nearest node of the background.
    let lone = if anchors.is_empty() && points.len() == 1 { points.first().copied() } else { None };
    if let Some((s0, n0)) = lone
        && let Some(node) = r.parts.node(s0, n0).filter(|n| n.on_curve())
    {
        if !t.side.is_outline() {
            return Ok(json!({"glyph": t.glyph, "moved": 0, "message": "A background node has no background to align with."}));
        }
        let from = node.point();
        let bg = r.layer.parts(LayerSide::Background);
        let nearest = bg
            .shapes
            .iter()
            .filter_map(|shape| match shape {
                Shape::Path(path) => Some(path),
                _ => None,
            })
            .flat_map(|path| path.nodes.iter().filter(|n| n.on_curve()).map(Node::point))
            .fold(None::<Point>, |best, q| match best {
                Some(b) if b.distance(from) <= q.distance(from) => Some(b),
                _ => Some(q),
            });
        let Some(to) = nearest else {
            return Ok(json!({"glyph": t.glyph, "moved": 0, "message": "The background has no node to align the node with."}));
        };
        let sel = Selection { points: std::iter::once((s0, n0)).chain(handles_of(r.parts, s0, n0)).collect(), ..Selection::default() };
        t.edit_layer(font, |l| {
            keeping_tangents(l, t.side, &sel.points, &BTreeSet::new(), step, |l| apply(p, l, t.side, &sel, Affine::translate(to - from), step))
        })?;
        return Ok(json!({"glyph": t.glyph, "moved": 1, "to": [to.x, to.y]}));
    }

    let positions: Vec<Point> = points
        .iter()
        .filter_map(|(s, n)| r.parts.node(*s, *n).map(Node::point))
        .chain(anchors.iter().filter_map(|i| r.parts.anchors.get(*i)).map(|a| Point::new(a.x, a.y)))
        .collect();
    if positions.len() < 2 {
        return Ok(none());
    }
    let Some(bounds) = glyphcraft_geom::bounds(positions.iter().copied()) else { return Ok(none()) };
    // Moved back by the italic angle, what lies on one line along it has one x.
    let lean = glyphcraft_model::shown_metrics::glyph_slant(font, r.master, Some(r.glyph), Some(data));
    let leaned: Vec<Point> = positions.iter().map(|q| Point::new(q.x - lean * q.y, q.y)).collect();
    let Some(upright) = glyphcraft_geom::bounds(leaned.iter().copied()) else { return Ok(none()) };
    let way = match axis {
        AlignAxis::Auto => {
            let x = bounds.width() <= bounds.height();
            // Across the slant: a width measured level stands a little longer than the same one at right angles.
            let across = upright.width() / lean.hypot(1.0);
            if lean != 0.0 && across < bounds.width().min(bounds.height()) {
                AlignAxis::Slant
            } else if x {
                AlignAxis::X
            } else {
                AlignAxis::Y
            }
        }
        AlignAxis::Slant if lean == 0.0 => AlignAxis::X,
        other => other,
    };
    let o = match (way, origin) {
        (AlignAxis::Slant, Origin::Box(_)) => origin_point(origin, Some(upright), font, r.master, r.layer.width),
        (AlignAxis::Slant, _) => {
            let o = origin_point(origin, Some(bounds), font, r.master, r.layer.width);
            Point::new(o.x - lean * o.y, o.y)
        }
        _ => origin_point(origin, Some(bounds), font, r.master, r.layer.width),
    };
    let target = if way == AlignAxis::Y { o.y } else { o.x };
    // The handles of a smooth node that is not itself among the points move with it.
    let mut followers: Vec<(NodeRef, Vec<NodeRef>)> = Vec::new();
    let mut followed: BTreeSet<NodeRef> = BTreeSet::new();
    for &(s0, n0) in &points {
        if r.parts.node(s0, n0).is_some_and(|n| n.on_curve() && n.smooth) {
            let handles: Vec<_> = handles_of(r.parts, s0, n0).into_iter().filter(|h| !points.contains(h) && followed.insert(*h)).collect();
            if !handles.is_empty() {
                followers.push(((s0, n0), handles));
            }
        }
    }
    let shift = |at: Point| match way {
        AlignAxis::Y => Vec2::new(0.0, target - at.y),
        AlignAxis::Slant => Vec2::new(target + lean * at.y - at.x, 0.0),
        _ => Vec2::new(target - at.x, 0.0),
    };
    let moved = t.edit_layer(font, |l| {
        let mut moved = keeping_tangents(l, t.side, &points, &points, step, |l| {
            let mut moved = 0usize;
            for &(s0, n0) in &points {
                let Some(at) = l.parts(t.side).node(s0, n0).map(Node::point) else { continue };
                let d = shift(at);
                if d == Vec2::ZERO {
                    continue;
                }
                let mut sel = Selection { points: BTreeSet::from([(s0, n0)]), ..Selection::default() };
                if let Some((_, handles)) = followers.iter().find(|(k, _)| *k == (s0, n0)) {
                    sel.points.extend(handles.iter().copied());
                }
                apply(p, l, t.side, &sel, Affine::translate(d), step)?;
                moved += 1;
            }
            Ok(moved)
        })?;
        for &i in &anchors {
            let Some(at) = l.parts(t.side).anchors.get(i).map(|a| Point::new(a.x, a.y)) else { continue };
            let d = shift(at);
            if d != Vec2::ZERO {
                apply(p, l, t.side, &Selection { anchors: BTreeSet::from([i]), ..Selection::default() }, Affine::translate(d), step)?;
                moved += 1;
            }
        }
        Ok(moved)
    })?;
    Ok(
        json!({"glyph": t.glyph, "moved": moved, "axis": match way { AlignAxis::Y => "y", AlignAxis::Slant => "slant", _ => "x" }, "coordinate": target}),
    )
}

fn no_stems(p: &Params, font: &Font, master: &Master) -> EngineError {
    p.bad(format!("Cursivy needs a horizontal and a vertical stem in master `{}` (Font Info › Masters › Stems)", font.master_label(master)))
}

fn transformations(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("path.transformations", v)?;
    let export_string = p.opt_str("string")?.is_some();
    let (mut args, mut jobs) = match p.opt_str("string")? {
        Some(text) => {
            if let Some(key) = ["translate", "scale", "slant", "cursivy", "origin"].into_iter().find(|k| p.get(k).is_some()) {
                return Err(p.bad(format!("`string` holds every setting: give it or `{key}`, not both")));
            }
            let args = parse_transformations(text).map_err(|e| p.bad(format!("`string`: {e}")))?;
            (args, jobs(&p, s.font()?, true, true)?)
        }
        None => (transformations_from_params(&p)?, jobs(&p, s.font()?, true, false)?),
    };
    args.exact = export_string;
    jobs.retain(|t| args.includes(&t.glyph));
    let locked = skip_locked_jobs(&p, s.font()?, &mut jobs);
    if args.metrics_mode().is_some() && jobs.iter().any(|t| t.has_lists() || t.side != LayerSide::Foreground) {
        return Err(p.bad("`LSB`, `RSB` and `Width` change whole layers: leave out the target lists and the background"));
    }
    let shift = Vec2::new(args.translate.0, args.translate.1);
    // The export string follows the reference compiler's filter (ufo2ft): the origin is at x = 0
    // and a metric height, slant comes before scale, and the advance is scaled with the outline.
    let (origin, lin) = match (export_string, args.origin) {
        (true, Origin::Metric(m)) => (Origin::MetricLeft(m), args.linear_export()),
        (true, other) => (other, args.linear_export()),
        (false, other) => (other, args.linear()),
    };
    let plan = matched_jobs(&p, s.font()?, &mut jobs)?;
    let ran = run_jobs(s, &p, "Transformations", &jobs, origin, lin, shift, None, Some(&args), false, &Default::default())?;
    Ok(with_matched(result(&jobs, &ran, locked), plan))
}

fn copy_parameter(s: &Session, v: &Value, id: &'static str, parameter: &str) -> Result<Value> {
    let p = Params::new(id, v)?;
    let (args, warning) = matching_export(s, &transformations_from_params(&p)?, None);
    let text = write_transformations(&args).map_err(|e| p.bad(e))?;
    let warnings: Vec<&str> = warning.into_iter().collect();
    Ok(json!({"text": text, "parameter": parameter, "warnings": warnings}))
}

fn copy_filter_parameter(s: &mut Session, v: &Value) -> Result<Value> {
    copy_parameter(s, v, "path.transformations.copyFilterParameter", "Filter")
}

fn copy_prefilter_parameter(s: &mut Session, v: &Value) -> Result<Value> {
    copy_parameter(s, v, "path.transformations.copyPreFilterParameter", "PreFilter")
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_engine::Session;

    /// A triangle in `g` and an empty `h`.
    fn one_path() -> Session {
        let mut s = Session::with_document();
        s.edit("fixture", |font| {
            let nodes = [(0.0, 0.0), (100.0, 0.0), (0.0, 50.0)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
            let master = font.default_master()?.id.clone();
            for name in ["g", "h"] {
                let mut glyph = glyphcraft_model::Glyph::new(name);
                let mut layer = Layer::new(master.clone(), 600.0);
                if name == "g" {
                    layer.shapes.push(Shape::Path(glyphcraft_model::Path::new(true, nodes.to_vec())));
                }
                glyph.layers.push(layer);
                font.glyphs.remove(name);
                font.glyphs.push(glyph);
            }
            Ok(())
        })
        .unwrap();
        s
    }

    fn corners(s: &Session, glyph: &str) -> Vec<Vec<(f64, f64)>> {
        let shapes = &s.font().unwrap().glyph(glyph).unwrap().layers[0].shapes;
        let at = |shape: &Shape| match shape {
            Shape::Path(path) => path.nodes.iter().map(|n| (n.x, n.y)).collect(),
            _ => Vec::new(),
        };
        shapes.iter().map(at).collect()
    }

    #[test]
    fn a_turn_of_a_copy_leaves_the_original() {
        let mut s = one_path();
        let before = corners(&s, "g");
        for asked in [json!({"glyph": "g", "shapes": [0]}), json!({"glyph": "g"})] {
            let mut asked = asked;
            asked["angle"] = json!(90);
            asked["origin"] = json!([0, 0]);
            asked["copy"] = json!(true);
            let reply = s.execute("transform.rotateCounterclockwise", &asked).unwrap();
            let now = corners(&s, "g");
            assert_eq!(now[..1], before[..]);
            assert_eq!(now[1..], [vec![(0.0, 0.0), (0.0, 100.0), (-50.0, 0.0)]]);
            assert_eq!(reply["selection"]["points"], json!([[1, 0], [1, 1], [1, 2]]));
            s.execute("edit.undo", &json!({})).unwrap();
            assert_eq!(corners(&s, "g"), before, "one step");
        }
        // Nothing to copy: nothing changes.
        assert!(s.execute("transform.scale", &json!({"glyph": "h", "x": 50, "copy": true})).is_err());
        assert!(corners(&s, "h").is_empty());
    }

    #[test]
    fn the_ascender_and_the_descender_stay_in_place() {
        let mut s = one_path();
        let (up, down) = {
            let font = s.font().unwrap();
            let master = font.default_master().unwrap();
            (MetricPoint::Ascender.height(font, master), MetricPoint::Descender.height(font, master))
        };
        assert!(down < 0.0 && up > 50.0);
        for (metric, at) in [("ascender", up), ("descender", down)] {
            s.execute("transform.scale", &json!({"glyph": "g", "x": 100, "y": 200, "origin": {"mode": "metrics", "metric": metric}})).unwrap();
            assert_eq!(corners(&s, "g")[0][2].1, (at + 2.0 * (50.0 - at)).round(), "{metric}");
            s.execute("edit.undo", &json!({})).unwrap();
        }
        // The export string has no code for either.
        let kept = Transformations { origin: Origin::Metric(MetricPoint::Ascender), ..Transformations::default() };
        assert!(write_transformations(&kept).is_err());
    }

    #[test]
    fn the_export_string_reads_and_writes() {
        let t = parse_transformations("Transformations;Slant:10;SlantCorrection:0;Origin:4;").unwrap();
        assert_eq!((t.slant, t.cursivy, t.origin), (10.0, false, Origin::Metric(MetricPoint::Baseline)));
        assert_eq!(write_transformations(&t).unwrap(), "Transformations;Slant:10;SlantCorrection:0;Origin:4;");

        let t = parse_transformations(" Transformations; ScaleX: 80; ScaleY: 90.5; OffsetX: +20; OffsetY: -5; Origin: 2; include: a b,c ").unwrap();
        assert_eq!((t.scale, t.translate, t.origin), ((80.0, 90.5), (20.0, -5.0), Origin::Metric(MetricPoint::XHeight)));
        assert_eq!(t.include, ["a", "b", "c"]);
        assert!(t.includes("b") && !t.includes("d"));
        assert_eq!(parse_transformations(&write_transformations(&t).unwrap()).unwrap(), t);
        // A sign adds to the metric, no sign replaces it.
        let t = parse_transformations("Transformations; LSB: +20; RSB: 35; Origin: 4").unwrap();
        assert_eq!((t.lsb, t.rsb), (Some(Shift { value: 20.0, relative: true }), Some(Shift { value: 35.0, relative: false })));
        assert_eq!(write_transformations(&t).unwrap(), "Transformations;LSB:+20;RSB:35;Origin:4;");
        let t = parse_transformations("Transformations;Width:-12.5;Origin:4;").unwrap();
        assert_eq!(t.width, Some(Shift { value: -12.5, relative: true }));
        assert_eq!(write_transformations(&t).unwrap(), "Transformations;Width:-12.5;Origin:4;");
        // Neutral settings are left out; the origin is always written.
        assert_eq!(write_transformations(&Transformations::default()).unwrap(), "Transformations;Origin:4;");

        for bad in [
            "",
            "RemoveOverlap",
            "Transformations;Slant",
            "Transformations;Slant:90",
            "Transformations;ScaleX:abc",
            "Transformations;Origin:5",
            "Transformations;LSB:10;Width:500",
            "Transformations;RSB:40000",
            "Transformations;Width:wide",
            "Transformations;Mystery:1",
            "Transformations;Slant:1;Slant:2",
            "Transformations;include:a;exclude:b",
            "Transformations;OffsetX:1e300",
        ] {
            assert!(parse_transformations(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn quarter_turns_are_exact() {
        let p = Point::new(37.0, -12.0);
        let mut q = p;
        for _ in 0..4 {
            q = rotation(90.0) * q;
        }
        assert_eq!(q, p);
        assert_eq!(rotation(-90.0) * (rotation(90.0) * p), p);
        assert_eq!(rotation(450.0) * p, rotation(90.0) * p);
    }

    #[test]
    fn box_points_pick_edges_and_centres() {
        let r = Rect::new(0.0, 0.0, 101.0, 50.0);
        assert_eq!(BoxPoint::TopLeft.point_in(r), Point::new(0.0, 50.0));
        assert_eq!(BoxPoint::Center.point_in(r), Point::new(50.5, 25.0));
        assert_eq!(BoxPoint::BottomRight.point_in(r), Point::new(101.0, 0.0));
        assert_eq!(MetricPoint::from_code(4), Some(MetricPoint::Baseline));
        assert_eq!(MetricPoint::from_code(5), None);
    }
}
