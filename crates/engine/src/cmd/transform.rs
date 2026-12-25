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

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use glyphcraft_geom::{Affine, Point, Rect, Shape as _, Vec2, round_point, round_to_grid};
use glyphcraft_model::drawing::{self, Change, NodeAt, NoteMut, PartAt};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::{Holder, can_place, edit_placed, placed, placed_x};
use glyphcraft_model::{
    Component, Font, Guide, Hint, HoiCurve, Layer, LayerParts, LayerSide, MAX_COORDINATE, MAX_GLYPHS, Master, Metrics, Node, NodeKind, Path,
    RawShape, Shape, Transform, guide_data, hint_place, metric,
};
use glyphcraft_pathops as po;
use glyphcraft_spacing::{SIDEBEARING_RANGE, WIDTH_RANGE};
use glyphcraft_tools::Scene;
pub use glyphcraft_tools::bbox::BoxPoint;
use glyphcraft_tools::bbox::{FixedPoint, NamedOrigin};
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
use crate::params::{GuideScope, Params, ResolvedTargets, TargetKind, Targets, kind};

mod each;

/// A node as (shape index, node index).
type NodeRef = (usize, usize);

/// Largest scale, in percent (a factor of 10,000).
const MAX_PERCENT: f64 = 1_000_000.0;
/// Largest linear coefficient a component's or image's matrix may reach.
const MAX_MATRIX_FACTOR: f64 = 10_000.0;
/// Most layer ids `layers` may hold.
const MAX_LAYERS: usize = 1024;
/// Most layers one batch may change (glyphs × layers).
const MAX_LAYER_JOBS: usize = 1_000_000;
/// Longest export-filter string read, in bytes.
const MAX_FILTER_STRING: usize = 1 << 20;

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
            "transform.mirrorHorizontal",
            "Mirror Horizontally",
            ["Path", "Transform"],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?: \"foreground\" | \"background\", points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index], anchors?: [name], guides?: [{scope: \"local\" | \"global\", index}], annotations?: [index], image?: bool, origin?: origin, matchLayers?: bool} flips left to right across the vertical line through the origin. Target lists go with `glyph`; without them, or with `glyphs`, the whole layer (shapes and anchors) is changed. `image: true` (with `glyph`) changes the layer's placed image on that side too, and alone without target lists; a locked image, or none, refuses it. An on-curve node carries its handles. origin: {mode: \"box\" (default) | \"reference\" | \"metrics\" | \"layer\", boxPoint?: \"topLeft\" | \"top\" | \"topRight\" | \"left\" | \"center\" (default) | \"right\" | \"bottomLeft\" | \"bottom\" | \"bottomRight\", metric?: \"baseline\" | \"halfXHeight\" | \"xHeight\" | \"halfCapHeight\" | \"capHeight\", point?: [x, y]}, a metric name, or [x, y]. A metrics origin sits at half the advance width; the layer origin at half the width, midway between ascender and descender. For a glyph of the han, hangul, kana or bopomofo script a metrics origin is the layer origin. Points and anchors are rounded to the grid; a mirror, scale, rotation or slant that undoes the last of these on the same targets and origin, with nothing changed in between, gives back the coordinates from before it exactly. A locked component, anchor or guide named in the target lists refuses it; without lists, locked components and anchors stay. A locked `glyph` is refused; a locked one in `glyphs` is left as it is and listed in `skipped`. A component whose base glyph is in `glyphs` too is not transformed twice. With `corners?: [hint indices]` and/or `caps?: [hint indices]` (and `glyph`, `layer?`, `matchLayers?: bool`; no other target or origin) it flips those corner and cap components in place instead, as their setScale with `flip` does, in one undo step, and returns {glyph, layer, corners?, caps?, warning?, selection, matched?, skipped?}. The corner and cap components on a foreground path that is mirrored whole flip with it, so the drawing is mirrored: when one of them has a corner, those paths are reversed as well, since a corner's mirror image needs it and a counter has to stay opposite to the path around it, and hints and power-guide links stay on their nodes. Hints stored as positions go along when every path is moved whole; one whose stem ends neither upright nor level is left out. `inexact` lists the attachments that are not or may not be the mirror image: segment components, brushes, corners aligned to both sides or to none, caps on a path that was reversed, and a fitted cap without alignment. A component that automatic alignment would put back elsewhere is taken out of automatic alignment, in the same undo step, and listed in `freed`; with `glyphs` alignment places it again. `matchLayers: true` makes the same change on every other master, intermediate and alternate layer of the glyph with the same shapes and node types, in the same undo step: about the same point of each layer's own box; guides, annotations and the image change on the edited layer only, and a master or intermediate layer that differs, or holds a locked component or anchor among the targets, is left alone and listed in `skipped` → {glyphs: [names], layers: count, origin?: [x, y] (with one layer), freed?: [{glyph, layer, components: [index]}], matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}], inexact?: [{glyph, layer, hints: [hint indices]}]}",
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
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, x: percent, y?: percent (default x), origin?: origin, matchLayers?: bool, copy?: bool} scales about the origin; 100 changes nothing, a negative value also mirrors, corner and cap components included; at most ±1,000,000. `copy: true` leaves what is named as it is and transforms a duplicate of it (of a whole layer: of its paths and components), in the same undo step; the reply's `selection` names the duplicate; not with `image`, `corners` or `caps`; Targets, `image`, origin and `inexact` as for transform.mirrorHorizontal; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?, inexact?}",
            has_doc,
            scale
        )
        .targets(TRANSFORM_TARGETS),
        cmd!(
            "transform.reverseScale",
            "Reverse Scale",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, image?: bool, x: percent, y?: percent (default x), origin?: origin, matchLayers?: bool, copy?: bool} scales by 100 / percent, undoing transform.scale with the same values; 0 is refused; `copy: true` leaves what is named as it is and transforms a duplicate of it (of a whole layer: of its paths and components), in the same undo step; the reply's `selection` names the duplicate; not with `image`, `corners` or `caps`; `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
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
            "{glyph?: name, glyphs?: [names], layer?: id, side?, points?, segments?, shapes?, anchors?, guides?, annotations?, matchLayers?: bool} runs the last flip, turn, scaling or slant of the session (transform.mirrorHorizontal to transform.slantUp, by itself or as a step of command.batch) again, by the same amount and about the same origin, on these targets, and on one master alone when that one was kept to it with `matchLayers: false` A mirror of `corners` or `caps` in place is passed over → that command's result with {repeated: {command, params}}",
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
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index], anchors?: [name], guides?: [{scope: \"local\" | \"global\", index}], annotations?: [index], to?: \"selection\" (default) | \"glyph\" | \"heights\", matchLayers?: bool} moves each selected object so its left edge meets the left edge of the selection's box. Objects: each component, each path that is given or whose on-curve nodes are all given (except an open path of two on-curve nodes given alone, which counts as its two ends) together with the outermost path it lies in and everything in that one, each other on-curve node with its handles, each lone handle, each anchor, each guide (by the point it passes through; its angle stays) and each annotation; without target lists, every shape of the layer. When only paths of one such whole are given, each of them moves by itself, so that a hole can be centered in its ring; with another `to`, only when the outermost is not among them. Ignores the transformation origin. `to` names the box the objects are brought to, here and in the other align commands: \"selection\" the box around the objects, of which fewer than two change nothing; \"glyph\" from 0 to the advance width and as high as everything drawn on the side; \"heights\" from 0 to the advance width and from the baseline to the x-height, the cap height for an uppercase glyph. A component that automatic alignment would put back elsewhere is taken out of automatic alignment, in the same undo step, and listed in `freed`. `matchLayers: true` makes the same change on every other master, intermediate and alternate layer of the glyph with the same shapes and node types, in the same undo step: each layer's objects line up with each other; guides, annotations and the image change on the edited layer only, and a master or intermediate layer that differs, or holds a locked component or anchor among the targets, is left alone and listed in `skipped` → {glyph, moved: count, message?, freed?: [{glyph, layer, components: [index]}], matched?: [{glyph, layer}], skipped?: [{glyph, layer, reason}]}",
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
            "{glyph: name, layer?: id, side?, points?: [[shape, node]], segments?: [[shape, node]], shapes?: [index] (paths, or one component), anchors?: [name], axis?: \"auto\" (default) | \"vertical\" | \"horizontal\", origin?: origin (default the box center)} lines the selected nodes, handles and anchors up on one coordinate. vertical: they share one x; horizontal: one y; auto collapses the smaller of the selection's width and height (a tie shares one x). The coordinate is the origin's (see transform.mirrorHorizontal): the box's left, center or right for a box origin. A smooth node's handles move with it. One node alone moves onto the nearest node of the background. One anchor with one point moves horizontally above or below the point, with two points between them, along the master's italic angle; the points stay. One component (in `shapes`) with one node moves so its origin point lands on the node: the base glyph's `origin` anchor, else where its baseline meets its left sidebearing line; a locked or automatically aligned component refuses it. Fewer than two points change nothing → {glyph, moved: count, axis?: \"x\" | \"y\", coordinate?, anchor?, x?, component?, origin?: [x, y], message?}",
            has_doc,
            align_selection
        )
        .targets(ALIGN_TARGETS),
        cmd!(
            "path.transformations",
            "Transformations",
            [],
            None,
            "{glyph?: name, glyphs?: [names], layer?: id, layers?: [ids] (with glyphs; default the first master's layer), side?, points?: [[shape, node]], segments?, shapes?: [index], anchors?: [name] (target lists with glyph; without them, whole layers; lists that hold every shape of the layer take its unlocked anchors along), translate?: {x, y}, scale?: {x: percent, y?: percent (default x)}, slant?: degrees, cursivy?: bool, origin?: \"capHeight\" | \"halfCapHeight\" | \"xHeight\" | \"halfXHeight\" | \"baseline\" (default) or an origin object as for transform.mirrorHorizontal, string?: export-filter string, matchLayers?: bool (with glyph)} scales, then slants, about the origin, then translates. `string` takes the place of the other settings, e.g. \"Transformations;ScaleX:90;ScaleY:90;Slant:10;SlantCorrection:0;OffsetX:20;Origin:4;\" (Origin 0 cap height … 4 baseline; LSB, RSB or Width change the metrics after the transformation, added with a sign and set without one; include: or exclude: name the glyphs); with `string` and no glyph or glyphs, every glyph is changed. cursivy needs a horizontal and a vertical stem in the layer's master: the slant is corrected so that round strokes keep their thickness; closed paths' curves move, straight segments stay on the plain slant. Points and anchors are rounded to the grid, except with `string`, which leaves them unrounded as an export does. Locks, components, `matchLayers` and `freed` as for transform.mirrorHorizontal → {glyphs: [names], layers: count, origin?: [x, y], freed?, matched?, skipped?}",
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

// ── Origins ─────────────────────────────────────────────────────────────────────────────────────

/// A height taken from the master's metrics. The order is the export string's `Origin` code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetricPoint {
    CapHeight,
    HalfCapHeight,
    XHeight,
    HalfXHeight,
    Baseline,
}

impl MetricPoint {
    const ALL: [(&'static str, MetricPoint); 5] = [
        ("capHeight", MetricPoint::CapHeight),
        ("halfCapHeight", MetricPoint::HalfCapHeight),
        ("xHeight", MetricPoint::XHeight),
        ("halfXHeight", MetricPoint::HalfXHeight),
        ("baseline", MetricPoint::Baseline),
    ];

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().find(|(n, _)| *n == s).map(|(_, m)| *m)
    }

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(_, m)| *m == self).map_or("baseline", |(n, _)| n)
    }

    /// The export string's `Origin` value: 0 cap height … 4 baseline.
    pub fn code(self) -> u8 {
        match self {
            MetricPoint::CapHeight => 0,
            MetricPoint::HalfCapHeight => 1,
            MetricPoint::XHeight => 2,
            MetricPoint::HalfXHeight => 3,
            MetricPoint::Baseline => 4,
        }
    }

    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.get(usize::from(code)).map(|(_, m)| *m)
    }

    fn y(self, m: &Metrics, baseline: f64) -> f64 {
        match self {
            MetricPoint::CapHeight => m.cap_height,
            MetricPoint::HalfCapHeight => m.cap_height / 2.0,
            MetricPoint::XHeight => m.x_height,
            MetricPoint::HalfXHeight => m.x_height / 2.0,
            MetricPoint::Baseline => baseline,
        }
    }
}

/// The fixed point of a transformation (`transform.setOrigin` keeps the shell's choice).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin {
    /// A point of the box around what is transformed.
    Box(BoxPoint),
    /// A point the user placed (the Rotate and Scale tools' click).
    Reference(Point),
    /// A metric height of the layer's master, at half the advance width.
    Metric(MetricPoint),
    /// The centre of the layer: half the width, midway between ascender and descender.
    Layer,
    /// A metric height of the layer's master, at x = 0 (the export string's origin).
    MetricLeft(MetricPoint),
}

/// Reads `origin`; `default` when it is absent.
pub(super) fn parse_origin(p: &Params, default: Origin) -> Result<Origin> {
    let Some(v) = p.get("origin") else { return Ok(default) };
    match v {
        Value::String(s) => MetricPoint::parse(s)
            .map(Origin::Metric)
            .ok_or_else(|| p.bad(format!("`origin`: \"{s}\" is not capHeight, halfCapHeight, xHeight, halfXHeight or baseline"))),
        Value::Array(_) => point(p, "origin", v).map(Origin::Reference),
        Value::Object(o) => {
            let field = |key: &str| o.get(key).filter(|v| !v.is_null());
            let text = |key: &str| match field(key) {
                None => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.as_str())),
                Some(other) => Err(p.bad(format!("`origin.{key}` must be a string, got {}", kind(other)))),
            };
            match text("mode")?.unwrap_or("box") {
                "box" => match text("boxPoint")? {
                    None => Ok(Origin::Box(BoxPoint::Center)),
                    Some(s) => BoxPoint::parse(s).map(Origin::Box).ok_or_else(|| {
                        p.bad(format!(
                            "`origin.boxPoint`: \"{s}\" is not topLeft, top, topRight, left, center, right, bottomLeft, bottom or bottomRight"
                        ))
                    }),
                },
                "reference" => {
                    let v = field("point").ok_or_else(|| p.bad("`origin`: mode \"reference\" needs `point: [x, y]`"))?;
                    point(p, "origin.point", v).map(Origin::Reference)
                }
                "metrics" => match text("metric")? {
                    None => Ok(Origin::Metric(MetricPoint::Baseline)),
                    Some(s) => MetricPoint::parse(s)
                        .map(Origin::Metric)
                        .ok_or_else(|| p.bad(format!("`origin.metric`: \"{s}\" is not baseline, halfXHeight, xHeight, halfCapHeight or capHeight"))),
                },
                "layer" => Ok(Origin::Layer),
                other => Err(p.bad(format!("`origin.mode` must be box, reference, metrics or layer, got \"{other}\""))),
            }
        }
        other => Err(p.bad(format!("`origin` must be an object {{mode, boxPoint?, metric?, point?}}, a metric name or [x, y], got {}", kind(other)))),
    }
}

/// An `[x, y]` point within the coordinate limits.
fn point(p: &Params, key: &str, v: &Value) -> Result<Point> {
    if let Value::Array(a) = v
        && let [x, y] = a.as_slice()
        && let (Some(x), Some(y)) = (x.as_f64(), y.as_f64())
        && in_range(x)
        && in_range(y)
    {
        return Ok(Point::new(x, y));
    }
    Err(p.bad(format!("`{key}` must be [x, y], two numbers within ±{MAX_COORDINATE}")))
}

/// Whether the metrics origin of `glyph` in the active document is the centre of the layer: the
/// glyph's script is han, hangul, kana or bopomofo, as stored or as the glyph data gives it. The
/// Transformations section shows the layer-centre control in place of the metric heights then.
pub fn layer_center_origin(s: &Session, glyph: &str) -> bool {
    let Ok(font) = s.font() else { return false };
    let data = s.glyph_data().ok();
    super::widths::is_cjk(font, data.as_deref(), glyph)
}

/// `origin` for a layer of `glyph`: a metrics origin is the layer centre for a CJK glyph.
fn origin_for(origin: Origin, font: &Font, data: Option<&GlyphData>, glyph: &str) -> Origin {
    match origin {
        Origin::Metric(_) if super::widths::is_cjk(font, data, glyph) => Origin::Layer,
        other => other,
    }
}

/// Where `origin` is for one layer. `bounds` is the box of what is transformed (used by a box
/// origin; with nothing to transform the origin does not matter).
pub fn origin_point(origin: Origin, bounds: Option<Rect>, font: &Font, master: &Master, width: f64) -> Point {
    match origin {
        Origin::Box(b) => bounds.map_or(Point::ZERO, |r| b.point_in(r)),
        Origin::Reference(p) => p,
        Origin::Metric(m) => Point::new(width / 2.0, m.y(&master_metrics(font, master), font.metric_pos(master, metric::BASELINE, 0.0))),
        Origin::MetricLeft(m) => Point::new(0.0, m.y(&master_metrics(font, master), font.metric_pos(master, metric::BASELINE, 0.0))),
        Origin::Layer => {
            let m = master_metrics(font, master);
            Point::new(width / 2.0, (m.ascender + m.descender) / 2.0)
        }
    }
}

/// `origin` for the Rotate and Scale tools with `chosen` on the layer of `scene`: the point the transform commands go about when
/// they are given the same origin and `chosen` as their targets.
pub fn fixed_point(origin: Origin, font: &Font, data: Option<&GlyphData>, scene: &Scene<'_>, chosen: &glyphcraft_tools::Selection) -> FixedPoint {
    let named = match origin {
        Origin::Reference(at) => return FixedPoint::At(at),
        Origin::Box(point) => NamedOrigin::Box(point),
        Origin::Metric(m) | Origin::MetricLeft(m) => NamedOrigin::Metric(m.name()),
        Origin::Layer => NamedOrigin::Layer,
    };
    FixedPoint::Found(place_of(origin_for(origin, font, data, &scene.glyph), font, scene, chosen), named)
}

/// Where `origin` is for `chosen`; `None` with nothing to transform.
fn place_of(origin: Origin, font: &Font, scene: &Scene<'_>, chosen: &glyphcraft_tools::Selection) -> Option<Point> {
    let targets = Value::Object(chosen.targets(scene));
    let t = Targets::parse(&Params::new("transform.scale", &targets).ok()?).ok()?;
    // Hints alone are no targets, and without targets a command takes the whole layer.
    if !chosen.is_empty() && !t.has_lists() {
        return None;
    }
    let r = t.resolve(font).ok()?;
    let bounds = if matches!(origin, Origin::Box(_)) {
        // What is locked refuses the command; its box still shows where the point would be.
        let sel = movable(&t, r.parts, r.master).unwrap_or_else(|_| selection(&t, r.parts));
        Some(selection_box(font, r.master, r.parts, &sel)?)
    } else {
        None
    };
    Some(origin_point(origin, bounds, font, r.master, r.layer.width))
}

/// [`fixed_point`] of an `origin` parameter, as the transform commands take it; the center of the selection's box when it
/// cannot be read.
pub fn tool_origin(origin: &Value, font: &Font, data: Option<&GlyphData>, scene: &Scene<'_>, chosen: &glyphcraft_tools::Selection) -> FixedPoint {
    let given = json!({"origin": origin});
    let read = Params::new("transform.setOrigin", &given).and_then(|p| parse_origin(&p, Origin::Box(BoxPoint::Center)));
    fixed_point(read.unwrap_or(Origin::Box(BoxPoint::Center)), font, data, scene, chosen)
}

// ── What is transformed ────────────────────────────────────────────────────────────────────────

/// What a transformation moves in one side of a layer. Every index was checked by
/// [`Targets::resolve`].
#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// The addressed nodes and handles (the selection's box is measured from these).
    pub named_points: BTreeSet<(usize, usize)>,
    /// Every point moved: the addressed ones, the handles of addressed on-curve nodes and the
    /// handles of addressed segments.
    pub points: BTreeSet<(usize, usize)>,
    /// Whole shapes: every node of a path, the placement of a component or image.
    pub shapes: BTreeSet<usize>,
    pub anchors: BTreeSet<usize>,
    pub local_guides: BTreeSet<usize>,
    pub global_guides: BTreeSet<usize>,
    pub annotations: BTreeSet<usize>,
    /// The hints stored as positions, which nobody can name: they go along with the whole outline
    /// ([`takes_hints`]).
    pub stored_hints: bool,
    /// No target lists: the whole layer (shapes and anchors).
    pub whole_layer: bool,
}

/// What `t` moves in `parts`: its lists, or the whole layer when it has none.
pub fn selection(t: &Targets, parts: LayerParts) -> Selection {
    let mut sel = Selection::default();
    if !t.has_lists() {
        sel.shapes = (0..parts.shapes.len()).collect();
        sel.anchors = (0..parts.anchors.len()).collect();
        sel.whole_layer = true;
        return sel;
    }
    sel.shapes = t.shapes.iter().copied().collect();
    sel.named_points.extend(t.points.iter().copied());
    for &(s, n) in &t.segments {
        if let Some(seg) = parts.path(s).and_then(|p| p.segment_ending_at(n)) {
            sel.named_points.insert((s, seg.start));
            sel.named_points.insert((s, seg.end));
            sel.points.extend(seg.handles.iter().map(|h| (s, *h)));
        }
    }
    // The points of a whole shape move with it.
    sel.named_points.retain(|(s, _)| !sel.shapes.contains(s));
    sel.points.retain(|(s, _)| !sel.shapes.contains(s));
    for &(s, n) in &sel.named_points {
        sel.points.insert((s, n));
        sel.points.extend(handles_of(parts, s, n));
    }
    sel.anchors = t.anchors.iter().filter_map(|name| parts.anchor(name).map(|(i, _)| i)).collect();
    for g in &t.guides {
        match g.scope {
            GuideScope::Local => sel.local_guides.insert(g.index),
            GuideScope::Global => sel.global_guides.insert(g.index),
        };
    }
    sel.annotations = t.annotations.iter().copied().collect();
    sel
}

/// What a transformation of `t` moves in `parts`. A locked component, anchor or guide that `t`
/// names refuses it (`components.lockedCannotMove`, `guide.lock`); in a whole layer the locked
/// components and anchors stay where they are.
fn movable(t: &Targets, parts: LayerParts, master: &Master) -> Result<Selection> {
    let mut sel = selection(t, parts);
    let component = |i: &usize| matches!(parts.shapes.get(*i), Some(Shape::Component(c)) if c.info.locked);
    let anchor = |i: &usize| parts.anchors.get(*i).is_some_and(|a| a.info.locked);
    if sel.whole_layer {
        sel.shapes.retain(|i| !component(i));
        sel.anchors.retain(|i| !anchor(i));
        return Ok(sel);
    }
    if let Some(i) = sel.shapes.iter().find(|i| component(i)) {
        return Err(t.bad(format!("component {i} is locked: unlock it to move it")));
    }
    if let Some(a) = sel.anchors.iter().filter(|i| anchor(i)).find_map(|i| parts.anchors.get(*i)) {
        return Err(t.bad(format!("anchor `{}` is locked: unlock it to change it", a.name)));
    }
    let locked = |guides: &[Guide], list: &BTreeSet<usize>| list.iter().copied().find(|i| guides.get(*i).is_some_and(|g| g.locked));
    for (scope, found) in [("local", locked(parts.guides, &sel.local_guides)), ("global", locked(&master.guides, &sel.global_guides))] {
        if let Some(i) = found {
            return Err(t.bad(format!("{scope} guide {i} is locked: unlock it to change it")));
        }
    }
    Ok(sel)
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

/// The off-curve neighbours of on-curve node `n`: the handles that belong to it. A lone
/// off-curve node has none.
fn handles_of(parts: LayerParts, s: usize, n: usize) -> Vec<(usize, usize)> {
    let Some(path) = parts.path(s) else { return Vec::new() };
    if !path.nodes.get(n).is_some_and(Node::on_curve) {
        return Vec::new();
    }
    let len = path.nodes.len();
    let next = if n + 1 < len {
        Some(n + 1)
    } else if path.closed {
        Some(0)
    } else {
        None
    };
    let prev = if n > 0 {
        Some(n - 1)
    } else if path.closed {
        len.checked_sub(1)
    } else {
        None
    };
    [prev, next].into_iter().flatten().filter(|&i| i != n && path.nodes.get(i).is_some_and(|x| !x.on_curve())).map(|i| (s, i)).collect()
}

/// The box of a path's curve, or of its nodes when it has no segment.
pub(super) fn path_box(path: &Path) -> Option<Rect> {
    match path.to_bez() {
        // A path of one node has no segment, and the box of none is one at the origin.
        Ok(b) if b.segments().next().is_some() => Some(b.bounding_box()),
        _ => glyphcraft_geom::bounds(path.nodes.iter().map(Node::point)),
    }
}

/// The box of one shape: a path's curve, a component's outline, an image's placement point.
fn shape_box(font: &Font, master: &str, shape: &Shape) -> Option<Rect> {
    match shape {
        Shape::Path(p) => path_box(p),
        Shape::Component(c) => match font.component_outline(c, master) {
            Ok(b) if !b.elements().is_empty() => Some(b.bounding_box()),
            _ => Some(dot(c.affine() * Point::ZERO)),
        },
        Shape::Image(img) => Some(dot(img.transform.affine() * Point::ZERO)),
        Shape::Raw(_) => None,
    }
}

fn dot(p: Point) -> Rect {
    Rect::from_points(p, p)
}

fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

/// The box of a selection, the one a box origin and the bounding-box knobs use: addressed
/// points and whole shapes, then anchors, guides and annotations. For a whole layer, the shapes
/// alone, or the anchors when it has no shapes.
pub fn selection_box(font: &Font, master: &Master, parts: LayerParts, sel: &Selection) -> Option<Rect> {
    let points = glyphcraft_geom::bounds(sel.named_points.iter().filter_map(|(s, n)| parts.node(*s, *n)).map(Node::point));
    let shapes = sel.shapes.iter().filter_map(|i| parts.shapes.get(*i)).filter_map(|s| shape_box(font, &master.id, s)).reduce(|a, b| a.union(b));
    let anchors = glyphcraft_geom::bounds(sel.anchors.iter().filter_map(|i| parts.anchors.get(*i)).map(|a| Point::new(a.x, a.y)));
    let main = union(points, shapes);
    if sel.whole_layer {
        return main.or(anchors);
    }
    let guides = glyphcraft_geom::bounds(
        sel.local_guides
            .iter()
            .filter_map(|i| Some((Holder::Layer, parts.guides.get(*i)?)))
            .chain(sel.global_guides.iter().filter_map(|i| Some((Holder::Master, master.guides.get(*i)?))))
            .map(|(holder, g)| Point::new(placed_x(g, holder, parts.width), g.y)),
    );
    let notes = glyphcraft_geom::bounds(sel.annotations.iter().filter_map(|i| parts.annotations.get(*i)).map(|a| Point::new(a.x, a.y)));
    union(union(main, anchors), union(guides, notes))
}

// ── Applying a map ─────────────────────────────────────────────────────────────────────────────

/// `lin` about `o`: the map that keeps `o` where it is.
fn about(o: Point, lin: Affine) -> Affine {
    Affine::translate(o.to_vec2()) * lin * Affine::translate(-o.to_vec2())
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
struct BaseMaps<'t>(HashMap<&'t str, Vec<(String, Affine)>>);

impl<'t> BaseMaps<'t> {
    fn of(font: &Font, jobs: &'t [Targets], maps: &[(Point, Affine)]) -> Result<Self> {
        let mut out: HashMap<&str, Vec<(String, Affine)>> = HashMap::new();
        // One layer has no base among the jobs, and a component never shows a background.
        if jobs.len() > 1 {
            for (t, (_, m)) in jobs.iter().zip(maps).filter(|(t, _)| t.side == LayerSide::Foreground) {
                out.entry(t.glyph.as_str()).or_default().push((t.layer_id(font)?, *m));
            }
        }
        Ok(Self(out))
    }

    /// The map of the layer that `c`, in a layer of `master`, shows.
    fn base(&self, font: &Font, c: &Component, master: &str) -> Option<Affine> {
        let maps = self.0.get(c.glyph.as_str())?;
        let base = font.glyph(&c.glyph)?;
        let id = &c.pinned_layer(base).or_else(|| base.layer(master))?.id;
        maps.iter().find(|(layer, _)| layer == id).map(|(_, m)| *m)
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
            let Some(base) = self.base(font, c, &r.master.id).filter(|b| b.determinant().abs() > 1e-9) else { continue };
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
    drawing::change_side(layer, side, &mut Moved { p, sel, m, step, width })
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
    let (mut contours, mut shapes) = (Vec::new(), Vec::new());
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
        // A path that makes no outline is slanted only.
        if contour.to_bez().is_ok() {
            contours.push(contour);
            shapes.push(i);
        }
    }
    let shape = |c: usize| shapes.get(c).copied();
    let places = po::cursivy(&contours, |c, n| shape(c).is_some_and(|s| moves(s, n)), options).map_err(|e| p.bad(e.to_string()))?;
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
        for layer in &layers {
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
) -> Result<Ran> {
    let step = if settings.is_some_and(|t| t.exact) { 0.0 } else { grid(s.font()?) };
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
            let o = origin_point(origin, bounds, font, r.master, r.layer.width);
            let m = Affine::translate(shift) * about(o, lin);
            // Components keep fractions, so those alone turn about the exact point. With several glyphs the maps are all on the
            // grid, or a component would take up the difference between its own and that of its base.
            let rounded = several_glyphs
                || !sel.points.is_empty()
                || sel.shapes.iter().any(|i| r.parts.path(*i).is_some())
                || !sel.anchors.is_empty()
                || !along(r.parts, &sel).is_empty();
            maps.push((o, if rounded { quarter_on_grid(o, m, step) } else { m }));
        }
        let bases = BaseMaps::of(font, jobs, &maps)?;
        let (mut inexact, mut freed) = (Vec::new(), Vec::new());
        let mut relinks = mirror_attached::Relinks::default();
        for (at, (t, &(_, m))) in jobs.iter().zip(&maps).enumerate() {
            let (sel, placements, master, width, stems) = {
                let r = t.resolve(font)?;
                let mut sel = chosen(t, &r)?;
                let anchors = along(r.parts, &sel);
                sel.anchors.extend(anchors);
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
                let mut parts = l.parts_mut(t.side);
                for (i, placement) in placements {
                    if let Some(Shape::Component(c)) = parts.shapes.get_mut(i) {
                        c.transform = placement;
                    }
                }
                for (s, n, at) in corrected {
                    let node = parts.node_mut(s, n).ok_or_else(|| p.bad(format!("point [{s}, {n}] does not resolve")))?;
                    let q = map_point(p, Affine::IDENTITY, at, step)?;
                    (node.x, node.y) = (q.x, q.y);
                }
                if image.is_some() && at == 0 {
                    let placed = super::image::target_mut(p, t, l)?;
                    placed.transform = compose(p, &placed.transform, m)?;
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
            if m != Affine::IDENTITY && p.get("glyph").is_some() {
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
        if let Some(settings) = settings {
            if let Some(mode) = settings.metrics_mode() {
                tm::change_targets(p, font, jobs, mode, step)?;
            } else if settings.exact {
                // The export filter scales the advances with the outline.
                for t in jobs.iter().filter(|t| !t.has_lists() && t.side == LayerSide::Foreground) {
                    if settings.scale.0 != 100.0 {
                        let width = t.resolve(font)?.layer.width * settings.scale.0 / 100.0;
                        let mode = tm::Mode::Width { width: Shift { value: width, relative: false }, both: false };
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

/// One Palette transformation.
///
/// A transformation that undoes the last one exactly (`transform.oppositeButtonsExact`) gives back
/// the layers from before that one instead of mapping the rounded coordinates again: see
/// [`LastPalette`].
fn palette(s: &mut Session, v: &Value, id: &'static str, label: &str, lin: impl FnOnce(&Params) -> Result<Affine>) -> Result<Value> {
    let p = Params::new(id, v)?;
    let lin = lin(&p)?;
    let origin = parse_origin(&p, Origin::Box(BoxPoint::Center))?;
    let mut jobs = jobs(&p, s.font()?, false, false)?;
    let image = image_bounds(s, &p, &jobs)?;
    let locked = skip_locked_jobs(&p, s.font()?, &mut jobs);
    let copy = p.bool_or("copy", false)?;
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
    if copy || s.interaction().is_some() {
        s.slot_mut::<LastPalette>().0 = None;
        return run_jobs(s, &p, label, &jobs, origin, lin, Vec2::ZERO, image, None, copy).map(|ran| with_matched(result(&jobs, &ran, locked), plan));
    }
    let (doc, before) = {
        let d = s.doc()?;
        (d.id, d.font.clone())
    };
    let step = PaletteStep { doc, revision: 0, before, jobs, image: image.is_some(), origin, lin, origins: Vec::new() };
    let ran = match undone_layers(s, &step)? {
        Some((layers, origins)) => {
            restore(s, &p, label, &step.jobs, layers, step.image, mirror_attached::mirrors(lin))?;
            Ran { origins, inexact: Vec::new(), freed: Vec::new(), copy: None }
        }
        None => run_jobs(s, &p, label, &step.jobs, origin, lin, Vec2::ZERO, image, None, false)?,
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
const TOLD: [&str; 5] = ["angle", "x", "y", "origin", "copy"];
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
enum AlignAxis {
    /// The smaller of the selection's width and height.
    Auto,
    /// One x.
    X,
    /// One y.
    Y,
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
        Some(other) => return Err(p.bad(format!("`axis` must be auto, vertical or horizontal, got \"{other}\""))),
    };
    let origin = parse_origin(&p, Origin::Box(BoxPoint::Center))?;
    let plan = Plan::of(s.font()?, &p, &t)?;
    let data = s.glyph_data()?;
    let reply = s.edit(&undo_label(&p, "Align Selection"), |font| {
        let reply = align_in(font, &data, &p, &t, axis, origin)?;
        if let Some(plan) = &plan {
            let axis = match reply.get("axis").and_then(Value::as_str) {
                Some("x") => AlignAxis::X,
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
    if let Some(out) = super::anchor::align_special(font, data, p, t)? {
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
        if t.side == LayerSide::Background {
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
    let on_x = match axis {
        AlignAxis::X => true,
        AlignAxis::Y => false,
        AlignAxis::Auto => bounds.width() <= bounds.height(),
    };
    let o = origin_point(origin, Some(bounds), font, r.master, r.layer.width);
    let target = if on_x { o.x } else { o.y };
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
    let shift = |at: Point| if on_x { Vec2::new(target - at.x, 0.0) } else { Vec2::new(0.0, target - at.y) };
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
    Ok(json!({"glyph": t.glyph, "moved": moved, "axis": if on_x { "x" } else { "y" }, "coordinate": target}))
}

// ── Path › Transformations and its export string ───────────────────────────────────────────────

/// The settings of Path › Transformations, which the `Transformations` export filter also
/// carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Transformations {
    /// Font units.
    pub translate: (f64, f64),
    /// Percent per axis.
    pub scale: (f64, f64),
    /// Degrees; a plain shear by the tangent.
    pub slant: f64,
    /// The slant with optical correction (`SlantCorrection` in the string).
    pub cursivy: bool,
    pub origin: Origin,
    /// Changes of the sidebearings or the width, which only the export string carries.
    pub lsb: Option<Shift>,
    pub rsb: Option<Shift>,
    pub width: Option<Shift>,
    /// Glyph scoping of the export string: only these glyphs, or every glyph but these.
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    /// Read from an export string: the moved points stay unrounded (the compiler rounds once, at the
    /// end), and the advance is scaled with the outline.
    pub exact: bool,
}

impl Default for Transformations {
    fn default() -> Self {
        Self {
            translate: (0.0, 0.0),
            scale: (100.0, 100.0),
            slant: 0.0,
            cursivy: false,
            origin: Origin::Metric(MetricPoint::Baseline),
            lsb: None,
            rsb: None,
            width: None,
            include: Vec::new(),
            exclude: Vec::new(),
            exact: false,
        }
    }
}

impl Transformations {
    /// The linear part, about the origin: scale, then slant.
    fn linear(&self) -> Affine {
        let (sx, sy) = (self.scale.0 / 100.0, self.scale.1 / 100.0);
        let shear = self.slant.to_radians().tan();
        Affine::new([1.0, 0.0, shear, 1.0, 0.0, 0.0]) * Affine::scale_non_uniform(sx, sy)
    }

    /// The linear part of the export filter: slant, then scale (the reference compiler's filter
    /// builds its matrix in that order).
    fn linear_export(&self) -> Affine {
        let (sx, sy) = (self.scale.0 / 100.0, self.scale.1 / 100.0);
        let shear = self.slant.to_radians().tan();
        Affine::scale_non_uniform(sx, sy) * Affine::new([1.0, 0.0, shear, 1.0, 0.0, 0.0])
    }

    /// The change of metrics, as Transform Metrics makes it.
    fn metrics_mode(&self) -> Option<tm::Mode> {
        match (self.width, self.lsb, self.rsb) {
            (Some(width), _, _) => Some(tm::Mode::Width { width, both: false }),
            (None, None, None) => None,
            (None, lsb, rsb) => Some(tm::Mode::Sides { lsb, rsb }),
        }
    }

    /// The correction of this slant in a layer of `master`; `None` without stems. The outline's
    /// stems are scaled with it.
    fn cursivy_options(&self, font: &Font, master: &Master) -> Option<po::CursivyOptions> {
        let (vertical, horizontal) = primary_stems(font, master)?;
        let (sx, sy) = (self.scale.0 / 100.0, self.scale.1 / 100.0);
        Some(po::CursivyOptions { shear: self.slant.to_radians().tan(), vertical_stem: vertical * sx.abs(), horizontal_stem: horizontal * sy.abs() })
    }

    /// Whether the export string's glyph scoping lets `glyph` through.
    pub fn includes(&self, glyph: &str) -> bool {
        (self.include.is_empty() || self.include.iter().any(|g| g == glyph)) && !self.exclude.iter().any(|g| g == glyph)
    }

    fn check(&self) -> std::result::Result<(), String> {
        let (sx, sy) = self.scale;
        if !(sx.is_finite() && sy.is_finite() && sx.abs() <= MAX_PERCENT && sy.abs() <= MAX_PERCENT) {
            return Err(format!("scale percentages must be within ±{MAX_PERCENT}"));
        }
        if !(self.slant.is_finite() && self.slant.abs() < 90.0) {
            return Err(format!("the slant must be between -90 and 90 degrees, got {}", self.slant));
        }
        if !(in_range(self.translate.0) && in_range(self.translate.1)) {
            return Err(format!("the offset must be within ±{MAX_COORDINATE}"));
        }
        if self.width.is_some() && (self.lsb.is_some() || self.rsb.is_some()) {
            return Err("give `Width`, or `LSB` and `RSB`, not both".into());
        }
        for (key, side) in [("LSB", self.lsb), ("RSB", self.rsb)] {
            if side.is_some_and(|s| !SIDEBEARING_RANGE.contains(&s.value)) {
                return Err(format!("`{key}` must be between -32768 and 32767"));
            }
        }
        if self.width.is_some_and(|w| !WIDTH_RANGE.contains(&w.value.abs())) {
            return Err("`Width` must be between 0 and 65535, or change it by at most that".into());
        }
        Ok(())
    }
}

/// Reads the settings of `path.transformations` and its copy commands from parameters.
pub(super) fn transformations_from_params(p: &Params) -> Result<Transformations> {
    let num = |o: &Map<String, Value>, key: &str, name: &str| -> Result<Option<f64>> {
        match o.get(key).filter(|v| !v.is_null()) {
            None => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|n| n.is_finite())
                .map(Some)
                .ok_or_else(|| p.bad(format!("`{name}.{key}` must be a finite number, got {}", kind(v)))),
        }
    };
    let mut out = Transformations::default();
    if let Some(o) = p.opt_object("translate")? {
        out.translate = (num(o, "x", "translate")?.unwrap_or(0.0), num(o, "y", "translate")?.unwrap_or(0.0));
    }
    if let Some(o) = p.opt_object("scale")? {
        let x = num(o, "x", "scale")?.ok_or_else(|| p.bad("`scale.x` is required"))?;
        out.scale = (x, num(o, "y", "scale")?.unwrap_or(x));
    }
    out.slant = p.opt_f64("slant")?.unwrap_or(0.0);
    out.cursivy = p.bool_or("cursivy", false)?;
    out.origin = parse_origin(p, Origin::Metric(MetricPoint::Baseline))?;
    out.check().map_err(|e| p.bad(e))?;
    Ok(out)
}

/// Reads a `Transformations` export-filter string: `Transformations;Key:value;…`, spaces
/// allowed around items, keys and values. A `LSB`, `RSB` or `Width` value with a sign is added to
/// the metric; one without replaces it.
pub fn parse_transformations(text: &str) -> std::result::Result<Transformations, String> {
    if text.len() > MAX_FILTER_STRING {
        return Err(format!("the string is longer than {MAX_FILTER_STRING} bytes"));
    }
    let mut items = text.split(';').map(str::trim).filter(|s| !s.is_empty());
    match items.next() {
        Some("Transformations") => {}
        Some(other) => return Err(format!("the string names the filter \"{other}\", not Transformations")),
        None => return Err("the string is empty".into()),
    }
    let number = |key: &str, value: &str| -> std::result::Result<f64, String> {
        value.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("`{key}` must be a number, got \"{value}\""))
    };
    let shift = |key: &str, value: &str| -> std::result::Result<Shift, String> {
        Ok(Shift { value: number(key, value)?, relative: value.starts_with(['+', '-']) })
    };
    let names = |key: &str, value: &str| -> std::result::Result<Vec<String>, String> {
        let list: Vec<String> = value.split([' ', ',']).filter(|n| !n.is_empty()).map(str::to_string).collect();
        if list.len() > MAX_GLYPHS {
            return Err(format!("`{key}` names more than {MAX_GLYPHS} glyphs"));
        }
        Ok(list)
    };
    let mut out = Transformations::default();
    let mut seen = HashSet::new();
    for item in items {
        let (key, value) = item.split_once(':').ok_or_else(|| format!("\"{item}\" is not a Key:value item"))?;
        let (key, value) = (key.trim(), value.trim());
        if !seen.insert(key) {
            return Err(format!("`{key}` is given twice"));
        }
        match key {
            "ScaleX" => out.scale.0 = number(key, value)?,
            "ScaleY" => out.scale.1 = number(key, value)?,
            "Slant" => out.slant = number(key, value)?,
            "SlantCorrection" => {
                out.cursivy = match value {
                    "1" | "true" => true,
                    "0" | "false" => false,
                    _ => return Err(format!("`SlantCorrection` must be 1 or 0, got \"{value}\"")),
                }
            }
            "OffsetX" => out.translate.0 = number(key, value)?,
            "OffsetY" => out.translate.1 = number(key, value)?,
            "Origin" => {
                out.origin = value.parse::<u8>().ok().and_then(MetricPoint::from_code).map(Origin::Metric).ok_or_else(|| {
                    format!("`Origin` must be 0 (cap height), 1 (half cap height), 2 (x-height), 3 (half x-height) or 4 (baseline), got \"{value}\"")
                })?
            }
            "LSB" => out.lsb = Some(shift(key, value)?),
            "RSB" => out.rsb = Some(shift(key, value)?),
            "Width" => out.width = Some(shift(key, value)?),
            "include" => out.include = names(key, value)?,
            "exclude" => out.exclude = names(key, value)?,
            other => return Err(format!("unknown key `{other}`")),
        }
    }
    if !out.include.is_empty() && !out.exclude.is_empty() {
        return Err("give `include` or `exclude`, not both".into());
    }
    out.check()?;
    Ok(out)
}

/// Writes settings as a `Transformations` export-filter string: no spaces, a semicolon after
/// every item, settings at their neutral value left out, the origin always written. Only a
/// metric origin can be written.
pub fn write_transformations(t: &Transformations) -> std::result::Result<String, String> {
    let Origin::Metric(origin) = t.origin else {
        return Err("the export string holds only a metric origin: capHeight, halfCapHeight, xHeight, halfXHeight or baseline".into());
    };
    let mut out = String::from("Transformations;");
    let mut item = |key: &str, value: &dyn std::fmt::Display| {
        let _ = write!(out, "{key}:{value};");
    };
    for (key, shift) in [("LSB", t.lsb), ("RSB", t.rsb), ("Width", t.width)] {
        match shift {
            Some(Shift { value, relative: true }) => item(key, &format_args!("{value:+}")),
            Some(Shift { value, relative: false }) => item(key, &value),
            None => {}
        }
    }
    if t.scale.0 != 100.0 {
        item("ScaleX", &t.scale.0);
    }
    if t.scale.1 != 100.0 {
        item("ScaleY", &t.scale.1);
    }
    if t.slant != 0.0 || t.cursivy {
        item("Slant", &t.slant);
        item("SlantCorrection", &u8::from(t.cursivy));
    }
    if t.translate.0 != 0.0 {
        item("OffsetX", &t.translate.0);
    }
    if t.translate.1 != 0.0 {
        item("OffsetY", &t.translate.1);
    }
    item("Origin", &origin.code());
    if !t.include.is_empty() {
        item("include", &t.include.join(","));
    }
    if !t.exclude.is_empty() {
        item("exclude", &t.exclude.join(","));
    }
    Ok(out)
}

/// The first vertical and the first horizontal stem value of `master` that are above zero, which
/// Cursivy needs.
fn primary_stems(font: &Font, master: &Master) -> Option<(f64, f64)> {
    Some((font.first_stem(master, false)?, font.first_stem(master, true)?))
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
    let ran = run_jobs(s, &p, "Transformations", &jobs, origin, lin, shift, None, Some(&args), false)?;
    Ok(with_matched(result(&jobs, &ran, locked), plan))
}

const WIDTHS_DIFFER: &str = "the export scales each glyph about x = 0 and scales its advance; Transformations scales it about half the advance and keeps the advance. The exported glyphs have different advances, so no one offset makes the two agree: the export places the outlines elsewhere than Transformations does";
const ORIGINS_DIFFER: &str = "Transformations uses the layer center as the origin of ideographic glyphs, the export the metric height for every glyph, so the export places the outlines of some glyphs elsewhere than Transformations does";
const ORDER_DIFFERS: &str = "the export slants before it scales, Transformations scales before it slants; with a different horizontal and vertical scale the export gives another slant, and another position, than Transformations does";

/// The settings whose export string gives what `t` gives as parameters of `path.transformations`.
///
/// The two forms differ in the origin (x = 0 against half the advance, and for a CJK glyph the
/// layer centre), in the advance (scaled against kept) and in the order of scale and slant. A
/// filter parameter runs on every exported glyph, so one string can make up for the origin and
/// the advance only when the correction is the same on each of their layers. When it is not, `t`
/// comes back as it is, with the reason. `only`: the glyphs the string is limited to.
pub(super) fn matching_export(s: &Session, t: &Transformations, only: Option<&HashSet<&str>>) -> (Transformations, Option<&'static str>) {
    let as_is = |why| (t.clone(), why);
    let Origin::Metric(height) = t.origin else { return as_is(None) };
    let (shown, exported) = (t.linear(), t.linear_export());
    if shown.as_coeffs().iter().zip(exported.as_coeffs()).any(|(a, b)| (a - b).abs() > 1e-9) {
        return as_is(Some(ORDER_DIFFERS));
    }
    if shown == Affine::IDENTITY {
        return as_is(None);
    }
    let scales_advance = t.scale.0 != 100.0;
    let Ok(font) = s.font() else { return as_is(scales_advance.then_some(WIDTHS_DIFFER)) };
    let data = s.glyph_data().ok();
    let (mut advance, mut offset): (Option<f64>, Option<Vec2>) = (None, None);
    for g in font.glyphs.as_arcs().iter().filter(|g| g.export && only.is_none_or(|only| only.contains(g.name.as_str()))) {
        let origin = origin_for(t.origin, font, data.as_deref(), &g.name);
        for l in g.layers.iter().filter(|l| l.is_master_layer() || crate::export_steps::is_special(l)) {
            if scales_advance && (*advance.get_or_insert(l.width) - l.width).abs() > 1e-6 {
                return as_is(Some(WIDTHS_DIFFER));
            }
            if l.shapes.is_empty() && l.anchors.is_empty() {
                continue;
            }
            let Some(master) = font.masters.iter().find(|m| m.id == l.master) else { continue };
            let map = |origin, lin| about(origin_point(origin, None, font, master, l.width), lin).translation();
            let d = map(origin, shown) - map(Origin::MetricLeft(height), exported);
            if (*offset.get_or_insert(d) - d).hypot() > 1e-6 {
                return as_is(Some(ORIGINS_DIFFER));
            }
        }
    }
    // Nothing drawn: there is no outline whose place could differ, only the advance to keep.
    let Some(offset) = offset.or(advance.map(|_| Vec2::ZERO)) else { return as_is(None) };
    let micro = |v: f64| (v * 1e6).round() / 1e6;
    let mut out = t.clone();
    out.translate = (micro(t.translate.0 + offset.x), micro(t.translate.1 + offset.y));
    out.width = advance.map(|value| Shift { value, relative: false });
    match out.check() {
        Ok(()) => (out, None),
        Err(_) => as_is(Some(WIDTHS_DIFFER)),
    }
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
