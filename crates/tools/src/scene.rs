//! What a tool sees of the document: one layer and what is drawn around it.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};

use glyphcraft_components::align::{AlignMode, Standing, aligned_components_with, standing};
use glyphcraft_components::default_anchors::EMPTY_MARK;
use glyphcraft_components::undrawn::layer_or_stand_in;
use glyphcraft_geom::{Affine, BezPath, CubicBez, ParamCurve, PathEl, Point, QuadBez};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::shown_metrics::{SHOULDER_HEIGHT, glyph_slant, shown_metrics};
use glyphcraft_model::{Anchor, Annotation, Component, Font, Glyph, Guide, Layer, LayerSide, Node, Path, Shape, ShapeId, metric};

use crate::geometry::{bounds, usable, winding};
use crate::selection::{GuideRef, GuideScope, Item};
use crate::{MAX_COMPONENT_POINTS, SmartHandle, SmartSize};

/// Points sampled along each curve of a component's outline for inside tests.
const CURVE_SAMPLES: usize = 8;
/// The most a place may tilt a level line, in units of height per unit of length, for the line to count as level.
const LEVEL: f64 = 1e-9;

/// A component's outline, resolved by the caller, in the layer's coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct ComponentGeom {
    /// The component's index among the layer's shapes.
    pub shape: usize,
    /// The component is locked (`components.lockedCannotMove`), aligned automatically in both
    /// directions, or held by an anchor (`components.autoAlignedCannotMove`): it cannot be dragged, unless the drag frees
    /// it ([`crate::free_parts`]). One that is aligned only horizontally and hangs on no anchor can be dragged;
    /// `selection.move` keeps its x.
    pub locked: bool,
    /// The component is aligned horizontally: a drag moves it up and down only.
    pub x_fixed: bool,
    /// On-curve points of the outline (snap targets).
    pub nodes: Vec<Point>,
    /// Off-curve points of the outline (snap targets).
    pub handles: Vec<Point>,
    polygons: Vec<Vec<Point>>,
    bounds: Option<(Point, Point)>,
}

impl ComponentGeom {
    /// Whether `p` is inside the component's outline (nonzero rule), or inside its placeholder's box.
    pub fn contains(&self, p: Point) -> bool {
        match self.bounds {
            Some((lo, hi)) if (lo.x..=hi.x).contains(&p.x) && (lo.y..=hi.y).contains(&p.y) => winding(p, &self.polygons) != 0,
            _ => false,
        }
    }
}

/// One layer as the tools see it, with what is drawn around it.
#[derive(Clone, Debug)]
pub struct Scene<'a> {
    /// The glyph's name, for the commands' `glyph` parameter.
    pub glyph: String,
    /// The layer's id, for the commands' `layer` parameter.
    pub layer_id: String,
    /// The side being edited, for the commands' `side` parameter.
    pub side: LayerSide,
    /// The edited side as a layer: for the background, [`side_view`] of the layer.
    pub layer: Cow<'a, Layer>,
    /// The guides of the layer's master.
    pub global_guides: &'a [Guide],
    /// The global guides, by index, whose filter leaves out this glyph. They are not drawn, so
    /// they are not hit, snapped to or stepped through either.
    pub hidden_global_guides: Vec<usize>,
    /// Horizontal metric lines (baseline, x-height, cap height, ascender, descender), in font units.
    pub metric_lines: Vec<f64>,
    /// How far sideways the layer's master leans the glyph for one unit up; 0 for an upright one.
    pub slant: f64,
    /// Half the x-height: the slanted sides of the box cross the upright ones there.
    pub half_height: f64,
    /// The upright sides of the box are on the canvas. An italic letter in the Slanted Box has none.
    pub upright_sides: bool,
    /// The glyph is open where a copy of it stands in another glyph ([`Scene::placed_by`]): the metric lines, the zones and
    /// the global guides one sees are at their places in that one.
    pub placed: bool,
    /// The glyph is locked: points can be selected but not moved.
    pub locked: bool,
    /// Path focus: when set, only these shapes can be hit and selected.
    pub focus: Option<Vec<usize>>,
    /// The shapes, by index, that are hidden from sight ([`Scene::hide_shapes`]): not hit, selected or snapped to.
    pub hidden_shapes: BTreeSet<usize>,
    /// The hidden paths of the background, which nothing snaps to.
    pub hidden_behind: HashSet<ShapeId>,
    /// The background and the guides are showing (`view.showBackground`, `view.showGuides`);
    /// a dragged point snaps only to what is showing.
    pub background_shown: bool,
    pub guides_shown: bool,
    /// The nodes and handles are drawn, or the tool works on them whether they are drawn or not. Without them their
    /// segments cannot be hit either.
    pub nodes_shown: bool,
    /// The anchors are drawn.
    pub anchors_shown: bool,
    /// The annotations are drawn.
    pub annotations_shown: bool,
    /// The handles, by shape and node, that are not drawn for want of room ([`crate::apart`]): they are not hit, and a
    /// marquee takes one only with a node it belongs to.
    pub hidden_handles: BTreeSet<(usize, usize)>,
    /// The `.glyphs` format version whose conventions the stroke positions follow (3 unless the font came from a version 4 file).
    pub glyphs_version: u32,
    /// The smart handles of the selected smart components, resolved by the caller.
    pub smart_handles: Vec<SmartHandle>,
    /// The selected smart components and their Width and Height properties, resolved by the
    /// caller (`smart.widthHeightFollowBoundingBox`).
    pub smart_sizes: Vec<SmartSize>,
    /// The layer's PostScript hints while Show Hints is on, resolved by the caller.
    pub ps_hints: crate::hint_drag::HintMarks,
    /// The corner components the Edit View selects, fitted ([`crate::attachment`]); foreground only.
    pub attachments: Vec<crate::attachment::AttachmentMark>,
    /// The extra nodes the Select tool finds and selects, while View › Nodes › Extra Nodes shows them.
    pub extra_nodes: Vec<crate::extra_nodes::ExtraNode>,
    /// The snapping suggestions that are on and what they read from the document, resolved by
    /// the caller.
    pub suggest: crate::suggestions::Suggest,
    /// The interpolation paths the Higher-Order Interpolation tool edits, resolved by the caller while it is the tool.
    pub hoi: Option<crate::hoi::HoiMarks>,
    /// The edited side's placed image, resolved by the caller ([`crate::handles`]).
    pub image: Option<crate::handles::SceneImage>,
    /// The draggable compatibility line ends while the Master Compatibility view shows, resolved by the caller.
    pub compat_ends: Vec<crate::handles::CompatEnd>,
    /// The TrueType instructions' badges while the Instructor is the tool, resolved by the caller.
    pub tt_badges: Vec<crate::handles::TtBadge>,
    components: Vec<ComponentGeom>,
    component_points: usize,
    /// The on-curve and off-curve points of the background's components.
    background_nodes: Vec<Point>,
    background_handles: Vec<Point>,
    /// The document's font; `None` for a bare layer.
    font: Option<&'a Font>,
    /// Its glyph data; `None` for a bare layer, or when the caller gave none.
    data: Option<GlyphData>,
}

impl<'a> Scene<'a> {
    /// Where the sides of the box that are on the canvas stand at height `y`.
    pub(crate) fn sides_at(&self, y: f64) -> impl Iterator<Item = f64> {
        let width = if self.layer.width.is_finite() { self.layer.width } else { 0.0 };
        let upright = (self.upright_sides || self.slant == 0.0).then_some([0.0, width]);
        let shift = self.slant * (y - self.half_height);
        let slanted = (self.slant != 0.0 && shift.is_finite()).then_some([shift, width + shift]);
        upright.into_iter().chain(slanted).flatten()
    }

    /// A scene of a bare layer: no component outlines, no metric lines, no global guides.
    pub fn new(glyph: impl Into<String>, layer_id: impl Into<String>, layer: &'a Layer) -> Self {
        Self::bare(glyph.into(), layer_id.into(), Cow::Borrowed(layer))
    }

    fn bare(glyph: String, layer_id: String, layer: Cow<'a, Layer>) -> Self {
        Self {
            glyph,
            layer_id,
            side: LayerSide::Foreground,
            layer,
            global_guides: &[],
            hidden_global_guides: Vec::new(),
            metric_lines: Vec::new(),
            slant: 0.0,
            half_height: 0.0,
            upright_sides: true,
            placed: false,
            locked: false,
            focus: None,
            hidden_shapes: BTreeSet::new(),
            hidden_behind: HashSet::new(),
            background_shown: true,
            guides_shown: true,
            nodes_shown: true,
            anchors_shown: true,
            annotations_shown: true,
            hidden_handles: BTreeSet::new(),
            glyphs_version: 3,
            components: Vec::new(),
            smart_handles: Vec::new(),
            smart_sizes: Vec::new(),
            ps_hints: crate::hint_drag::HintMarks::default(),
            attachments: Vec::new(),
            extra_nodes: Vec::new(),
            suggest: crate::suggestions::Suggest::default(),
            hoi: None,
            image: None,
            compat_ends: Vec::new(),
            tt_badges: Vec::new(),
            component_points: 0,
            background_nodes: Vec::new(),
            background_handles: Vec::new(),
            font: None,
            data: None,
        }
    }

    /// The document's font, for a scene built from one.
    pub(crate) fn font(&self) -> Option<&'a Font> {
        self.font
    }

    /// The document's glyph data, for a scene built with it.
    pub fn data(&self) -> Option<&GlyphData> {
        self.data.as_ref()
    }

    /// The components of `layer` of `glyph` that alignment places, and why each stands where it does; none without a font.
    pub(crate) fn standing(&self, glyph: &Glyph, layer: &Layer) -> Option<Vec<(usize, Standing)>> {
        let built_in = if self.data.is_none() { GlyphData::new().ok() } else { None };
        standing(self.font?, self.data.as_ref().or(built_in.as_ref())?, glyph, layer).ok()
    }

    /// The scene of a glyph's layer in `font`: the layer by id, or the first master's layer when
    /// `layer_id` is `None`; an empty one where the glyph has none in that master yet. `None` when there is no such glyph or
    /// layer.
    pub fn from_font(font: &'a Font, glyph: &str, layer_id: Option<&str>) -> Option<Self> {
        Self::from_font_side(font, None, glyph, layer_id, LayerSide::Foreground)
    }

    /// [`Scene::from_font`] for one side of the layer. `data` is the document's glyph data, which
    /// gives the glyph's script for the per-script metric lines when it stores none (the built-in
    /// database when `None`).
    pub fn from_font_side(font: &'a Font, data: Option<&GlyphData>, glyph: &str, layer_id: Option<&str>, side: LayerSide) -> Option<Self> {
        let g = font.glyph(glyph)?;
        let id = match layer_id {
            Some(id) => id,
            None => font.masters.first()?.id.as_str(),
        };
        let own: Cow<'a, Layer> = layer_or_stand_in(font, data, g, id)?;
        let viewed: Cow<'a, Layer> = match &own {
            Cow::Borrowed(layer) => side_view(layer, side),
            Cow::Owned(layer) => Cow::Owned(side_view(layer, side).into_owned()),
        };
        let layer: &Layer = &own;
        let mut scene = Scene::bare(g.name.to_string(), layer.id.clone(), viewed);
        scene.font = Some(font);
        scene.data = data.cloned();
        scene.side = side;
        scene.locked = g.info.locked;
        scene.glyphs_version = font.source.glyphs_version.unwrap_or(3);
        if side == LayerSide::Foreground {
            scene.attachments = crate::attachment::marks(font, layer, crate::attachment::selectable_kind);
        }
        if let Ok(master) = font.master(&layer.master) {
            scene.global_guides = &master.guides;
            scene.slant = glyph_slant(font, master, Some(g), data);
            let half = font.metric_pos(master, metric::X_HEIGHT, f64::from(font.units_per_em) * 0.5) / 2.0;
            scene.half_height = if half.is_finite() { half } else { 0.0 };
            // The lines the canvas draws for this glyph, per-script parameters applied.
            let shown = shown_metrics(font, master, g, data);
            let snapped = [metric::DESCENDER, metric::X_HEIGHT, SHOULDER_HEIGHT, metric::CAP_HEIGHT, metric::ASCENDER];
            let mut lines = vec![0.0];
            lines.extend(shown.iter().filter(|m| m.is_plain() && snapped.contains(&m.kind.as_str()) && m.y.is_finite()).map(|m| m.y));
            scene.metric_lines = lines;
        }
        let mut components = Vec::new();
        // Alignment reads the foreground layer; background components are not aligned.
        let modes: HashMap<usize, AlignMode> =
            if side == LayerSide::Foreground { aligned_components_with(font, data, &g.name, layer).into_iter().collect() } else { HashMap::new() };
        // An accent at a height of its own, too, moves only where somebody means it: by the arrow keys or its field.
        let hangs: HashSet<usize> = if modes.values().any(|mode| *mode == AlignMode::Horizontal) {
            let all = scene.standing(g, layer).unwrap_or_default();
            all.into_iter().filter(|(_, why)| matches!(why, Standing::Held(_) | Standing::Carries(_))).map(|(at, _)| at).collect()
        } else {
            HashSet::new()
        };
        for (i, shape) in scene.layer.shapes.iter().enumerate() {
            let Shape::Component(c) = shape else { continue };
            let outline = font.component_outline(c, &layer.master).ok().filter(|o| !o.elements().is_empty());
            let drawn = outline.ok_or_else(|| placeholder_box(font, c, &layer.master));
            let aligned = modes.get(&i).copied();
            let stays = c.info.locked || aligned == Some(AlignMode::Full) || hangs.contains(&i);
            components.push((i, drawn, stays, aligned == Some(AlignMode::Horizontal)));
        }
        for (i, drawn, locked, x_fixed) in components {
            match drawn {
                Ok(outline) => scene.add_component(i, &outline, locked),
                Err(corners) => scene.add_placeholder(i, corners, locked),
            }
            if let Some(c) = scene.components.iter_mut().find(|c| c.shape == i) {
                c.x_fixed = x_fixed;
            }
        }
        let background: Vec<BezPath> = scene
            .layer
            .info
            .background
            .iter()
            .flat_map(|b| &b.shapes)
            .filter_map(|s| match s {
                Shape::Component(c) => font.component_outline(c, &layer.master).ok(),
                _ => None,
            })
            .collect();
        for outline in &background {
            scene.add_background_component(outline);
        }
        Some(scene)
    }

    /// This scene of a glyph that is open where a copy of it stands in another glyph. `by`: the glyph's units to the other's.
    /// `hangs`: the anchors the place comes from. They are drawn, but the tools don't find them: moving one would move the
    /// copy, and with it the ground under the pointer. The metric lines go to where they are in the glyph's own units, or
    /// out where the place tilts them; the global guides, which belong to the other glyph, go out.
    pub fn placed_by(mut self, by: Affine, hangs: &[String]) -> Self {
        self.placed = true;
        if self.layer.anchors.iter().any(|anchor| hangs.contains(&anchor.name)) {
            self.layer.to_mut().anchors.retain(|anchor| !hangs.contains(&anchor.name));
        }
        let [_, tilt, _, stretch, _, up] = by.as_coeffs();
        if tilt.abs() < LEVEL {
            self.metric_lines.iter_mut().for_each(|y| *y = (*y - up) / stretch);
            self.metric_lines.retain(|y| y.is_finite());
        } else {
            self.metric_lines.clear();
        }
        self.hidden_global_guides = (0..self.global_guides.len()).collect();
        self
    }

    /// Whether new curves are quadratic: as the layer's own curves, else as the font's.
    pub fn draws_quadratic(&self) -> bool {
        glyphcraft_model::curve_type::quadratic_curves(&self.layer.shapes).unwrap_or_else(|| self.font.is_some_and(Font::draws_quadratic))
    }

    /// Adds the outline of the component at shape index `shape`, already placed in the layer.
    /// Outlines with unusable coordinates are left out; past [`MAX_COMPONENT_POINTS`] sampled
    /// points in all, the rest of the outlines are cut off.
    pub fn add_component(&mut self, shape: usize, outline: &BezPath, locked: bool) {
        let mut geom = ComponentGeom { shape, locked, x_fixed: false, nodes: Vec::new(), handles: Vec::new(), polygons: Vec::new(), bounds: None };
        let mut poly: Vec<Point> = Vec::new();
        let mut last = Point::ZERO;
        let mut budget = MAX_COMPONENT_POINTS.saturating_sub(self.component_points);
        for el in outline.elements() {
            if budget == 0 {
                break;
            }
            let before = poly.len();
            match *el {
                PathEl::MoveTo(p) => {
                    if poly.len() > 2 {
                        geom.polygons.push(std::mem::take(&mut poly));
                    }
                    poly.clear();
                    poly.push(p);
                    geom.nodes.push(p);
                    last = p;
                }
                PathEl::LineTo(p) => {
                    poly.push(p);
                    geom.nodes.push(p);
                    last = p;
                }
                PathEl::QuadTo(c, p) => {
                    let q = QuadBez::new(last, c, p);
                    poly.extend((1..=CURVE_SAMPLES).map(|k| q.eval(k as f64 / CURVE_SAMPLES as f64)));
                    geom.handles.push(c);
                    geom.nodes.push(p);
                    last = p;
                }
                PathEl::CurveTo(a, b, p) => {
                    let cb = CubicBez::new(last, a, b, p);
                    poly.extend((1..=CURVE_SAMPLES).map(|k| cb.eval(k as f64 / CURVE_SAMPLES as f64)));
                    geom.handles.push(a);
                    geom.handles.push(b);
                    geom.nodes.push(p);
                    last = p;
                }
                PathEl::ClosePath => {
                    if poly.len() > 2 {
                        geom.polygons.push(std::mem::take(&mut poly));
                    }
                    poly.clear();
                }
            }
            budget = budget.saturating_sub(poly.len().saturating_sub(before).max(1));
        }
        if poly.len() > 2 {
            geom.polygons.push(poly);
        }
        let all_usable = geom.polygons.iter().flatten().chain(&geom.nodes).chain(&geom.handles).all(|p| usable(*p));
        if !all_usable {
            return;
        }
        let used = geom.polygons.iter().map(Vec::len).sum::<usize>() + geom.nodes.len() + geom.handles.len();
        self.component_points = self.component_points.saturating_add(used);
        geom.bounds = bounds(geom.polygons.iter().flatten().copied());
        self.components.retain(|c| c.shape != shape);
        self.components.push(geom);
    }

    /// Adds the component at shape index `shape` that has no outline to draw, as the box its placeholder shows: a
    /// click inside it selects the component. It has no nodes to snap to. A box with unusable corners is left out.
    pub fn add_placeholder(&mut self, shape: usize, corners: [Point; 4], locked: bool) {
        if !corners.iter().all(|p| usable(*p)) {
            return;
        }
        let bounds = bounds(corners);
        self.components.retain(|c| c.shape != shape);
        self.components.push(ComponentGeom {
            shape,
            locked,
            x_fixed: false,
            nodes: Vec::new(),
            handles: Vec::new(),
            polygons: vec![corners.to_vec()],
            bounds,
        });
    }

    /// Adds the outline of a component of the background, already placed, as snap targets.
    /// Unusable coordinates are left out, and all components share [`MAX_COMPONENT_POINTS`].
    pub fn add_background_component(&mut self, outline: &BezPath) {
        for el in outline.elements() {
            let (handles, node) = match *el {
                PathEl::MoveTo(p) | PathEl::LineTo(p) => ([None, None], p),
                PathEl::QuadTo(c, p) => ([Some(c), None], p),
                PathEl::CurveTo(a, b, p) => ([Some(a), Some(b)], p),
                PathEl::ClosePath => continue,
            };
            if self.component_points >= MAX_COMPONENT_POINTS {
                return;
            }
            self.component_points = self.component_points.saturating_add(1);
            self.background_nodes.extend(Some(node).filter(|p| usable(*p)));
            self.background_handles.extend(handles.into_iter().flatten().filter(|p| usable(*p)));
        }
    }

    /// The background's on-curve points (of paths, where the outline has them, and components) and anchors, or with
    /// `on_curve` false its off-curve points: snap targets while the background shows.
    pub fn background_points(&self, on_curve: bool) -> impl Iterator<Item = Point> + '_ {
        let background = self.layer.info.background.as_ref();
        let paths = background.into_iter().flat_map(|b| &b.shapes).filter_map(|s| match s {
            Shape::Path(p) if !self.hidden_behind.contains(&s.id()) => Some(p),
            _ => None,
        });
        let nodes = paths.flat_map(move |p| {
            let wanted = p.nodes.iter().enumerate().filter(move |(_, n)| n.on_curve() == on_curve);
            wanted.map(move |(i, n)| if n.is_super_smooth() { p.effective_place(i).unwrap_or(n.point()) } else { n.point() })
        });
        let anchors = background.into_iter().filter(move |_| on_curve).flat_map(|b| &b.anchors).map(|a| Point::new(a.x, a.y));
        let components = if on_curve { &self.background_nodes } else { &self.background_handles };
        nodes.chain(anchors).chain(components.iter().copied())
    }

    /// The command target of the edited layer: `glyph`, `layer`, and `side` when it is the
    /// background. Commands add their own parameters to it.
    pub fn target(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut m = serde_json::Map::new();
        m.insert("glyph".into(), self.glyph.as_str().into());
        m.insert("layer".into(), self.layer_id.as_str().into());
        if !self.side.is_outline() {
            m.insert("side".into(), self.side.as_str().into());
        }
        m
    }

    /// The resolved components, in the order they were added.
    pub fn components(&self) -> &[ComponentGeom] {
        &self.components
    }

    /// The global guides that show in this glyph, with their indices.
    pub fn shown_global_guides(&self) -> impl Iterator<Item = (usize, &'a Guide)> + '_ {
        self.global_guides.iter().enumerate().filter(|(i, _)| !self.hidden_global_guides.contains(i))
    }

    /// The guides that show in this glyph, the local ones first.
    pub fn shown_guides(&self) -> impl Iterator<Item = (GuideScope, &Guide)> + '_ {
        let global = self.shown_global_guides().map(|(_, g)| (GuideScope::Global, g));
        self.local_guides().iter().map(|g| (GuideScope::Local, g)).chain(global)
    }

    /// The layer's own guides.
    pub fn local_guides(&self) -> &[Guide] {
        &self.layer.info.guides
    }

    /// Where a guide of the scene lies in this layer; `scope` is the guide's own.
    pub fn knob(&self, scope: GuideScope, g: &Guide) -> Point {
        Point::new(glyphcraft_model::guide_follow::placed_x(g, scope.into(), self.layer.width), g.y)
    }

    /// Hides the shapes whose ids are in `hidden`.
    pub fn hide_shapes(&mut self, hidden: &HashSet<ShapeId>) {
        if !hidden.is_empty() {
            let behind = self.layer.info.background.iter().flat_map(|b| &b.shapes).map(Shape::id);
            self.hidden_behind = behind.filter(|id| hidden.contains(id)).collect();
            self.hidden_shapes = self.layer.shapes.iter().enumerate().filter(|(_, shape)| hidden.contains(&shape.id())).map(|(i, _)| i).collect();
        }
    }

    /// Whether the shape at `shape` can be hit and selected: it is not hidden, and in the path focus.
    pub fn shape_editable(&self, shape: usize) -> bool {
        !self.hidden_shapes.contains(&shape) && self.focus.as_ref().is_none_or(|f| f.contains(&shape))
    }

    /// Whether a lock of its own holds the shape at `shape`: a locked path or component.
    pub fn shape_locked(&self, shape: usize) -> bool {
        match self.layer.shapes.get(shape) {
            Some(Shape::Path(p)) => p.info.locked,
            Some(Shape::Component(c)) => c.info.locked,
            _ => false,
        }
    }

    /// Whether a lock keeps `item` from being selected (`path.lockPath`, `component.lock`, `guide.lock`, a locked
    /// anchor), so that no key and no drag reaches it. What sits on a locked path goes with the path. The lock of the
    /// whole glyph is not meant: its points can be selected and stay where they are.
    pub fn item_locked(&self, item: &Item) -> bool {
        match item {
            Item::Point(shape, _) | Item::Shape(shape) => self.shape_locked(*shape),
            Item::Anchor(name) => self.layer.anchors.iter().any(|a| a.name == *name && a.info.locked),
            Item::Guide(at) => crate::guide_drag::guide(self, *at).is_some_and(|g| g.locked),
            Item::Annotation(_) => false,
            Item::Hint(hint) => self.layer.info.hints.get(*hint).is_some_and(|h| crate::attachment::on_locked_path(self, h)),
            Item::Intersection([a, _, b, _]) => self.shape_locked(*a) || self.shape_locked(*b),
        }
    }

    /// The path at shape index `shape`.
    pub fn path(&self, shape: usize) -> Option<&Path> {
        match self.layer.shapes.get(shape)? {
            Shape::Path(p) => Some(p),
            _ => None,
        }
    }

    /// The node `[shape, node]`.
    pub fn node(&self, shape: usize, node: usize) -> Option<&Node> {
        self.path(shape)?.nodes.get(node)
    }

    /// The paths that can be hit and selected, with their shape indices.
    pub fn paths(&self) -> impl Iterator<Item = (usize, &Path)> + '_ {
        self.layer.shapes.iter().enumerate().filter_map(move |(i, s)| match s {
            Shape::Path(p) if self.shape_editable(i) => Some((i, p)),
            _ => None,
        })
    }

    /// The paths whose points are drawn, so that they can be hit and selected, with their shape indices.
    pub fn shown_paths(&self) -> impl Iterator<Item = (usize, &Path)> + '_ {
        self.paths().filter(|_| self.nodes_shown)
    }

    /// The anchors that are drawn.
    pub fn shown_anchors(&self) -> &[Anchor] {
        if self.anchors_shown { &self.layer.anchors } else { &[] }
    }

    /// The annotations that are drawn, at their indices.
    pub fn shown_annotations(&self) -> &[Annotation] {
        if self.annotations_shown { &self.layer.info.annotations } else { &[] }
    }

    /// Whether `guide` is drawn: guides show, and its filter lets it into this glyph.
    pub fn guide_shown(&self, guide: GuideRef) -> bool {
        self.guides_shown && (guide.scope == GuideScope::Local || !self.hidden_global_guides.contains(&guide.index))
    }

    /// Whether `[shape, node]` is an on-curve node at an end of an open path.
    pub fn is_open_end(&self, shape: usize, node: usize) -> bool {
        let Some(path) = self.path(shape) else { return false };
        let last = path.nodes.len().saturating_sub(1);
        !path.closed && path.nodes.get(node).is_some_and(Node::on_curve) && (node == 0 || node == last)
    }
}

/// The lower left corner of a box with sides of `side` where the mark on `layer` will be drawn: on the anchor it attaches
/// by, under it for one below, and beside it for one at a side. `None` for a layer with something on it and for no mark.
fn empty_mark(layer: &Layer, side: f64) -> Option<(f64, f64)> {
    let anchor = layer.anchors.iter().find(|a| a.name.len() > 1 && a.name.starts_with('_') && a.x.is_finite() && a.y.is_finite())?;
    if !layer.shapes.is_empty() {
        return None;
    }
    let (across, up) = match anchor.name.as_str() {
        "_topright" => (0.0, 0.0),
        "_topleft" => (-1.0, 0.0),
        "_center" => (-0.5, -0.5),
        "_ogonek" => (-0.5, -1.0),
        name if name.starts_with("_bottom") => (-0.5, -1.0),
        _ => (-0.5, 0.0),
    };
    Some((anchor.x + across * side, anchor.y + up * side))
}

/// The box that stands for `component` of a layer of `master` when its base glyph gives no outline (empty, missing or
/// circular): as wide as the base glyph's advance (half an em without one) and half an em tall, placed by the
/// component's transform. For an empty mark it is a small one at the anchor the mark attaches by, where it will stand.
/// Bottom left, bottom right, top right, top left.
pub fn placeholder_box(font: &Font, component: &Component, master: &str) -> [Point; 4] {
    let em = f64::from(font.units_per_em);
    let layer = font.glyph(&component.glyph).and_then(|g| g.layer(master));
    let affine = component.affine();
    if let Some((x, y)) = layer.and_then(|l| empty_mark(l, em * EMPTY_MARK)) {
        let side = em * EMPTY_MARK;
        return [Point::new(x, y), Point::new(x + side, y), Point::new(x + side, y + side), Point::new(x, y + side)].map(|p| affine * p);
    }
    let advance = layer.map_or(0.0, |l| l.width);
    let w = if advance.is_finite() && advance > 0.0 { advance } else { em / 2.0 };
    let h = em / 2.0;
    [Point::new(0.0, 0.0), Point::new(w, 0.0), Point::new(w, h), Point::new(0.0, h)].map(|p| affine * p)
}

/// `layer` as seen from `side`: the layer itself for the foreground; for the background, a copy
/// whose shapes, anchors, guides, hints and annotations are the background's and whose background
/// holds the foreground's. Addresses into the copy are addresses into the background, and what
/// the tools treat as "the background" (snapping) is the foreground.
pub fn side_view(layer: &Layer, side: LayerSide) -> Cow<'_, Layer> {
    if side == LayerSide::Foreground {
        return Cow::Borrowed(layer);
    }
    let mut view = layer.clone();
    if side.is_mask() {
        view.shapes = layer.parts(side).shapes.to_vec();
        view.anchors.clear();
        let info = &mut *view.info;
        info.guides.clear();
        info.hints.clear();
        info.annotations.clear();
        return Cow::Owned(view);
    }
    let info = &mut *view.info;
    let mut b = info.background.take().unwrap_or_default();
    std::mem::swap(&mut view.shapes, &mut b.shapes);
    std::mem::swap(&mut view.anchors, &mut b.anchors);
    std::mem::swap(&mut info.guides, &mut b.guides);
    std::mem::swap(&mut info.hints, &mut b.hints);
    std::mem::swap(&mut info.annotations, &mut b.annotations);
    info.background = (!b.is_empty()).then_some(b);
    Cow::Owned(view)
}
