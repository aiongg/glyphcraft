//! Decomposing components and corners (M6.6), and the entry of Component from Selection ([`super::make_component`]). Commands:
//! `glyph.decomposeGlyph`, `glyph.decomposeGlyphForAllMasters`, `component.decompose`,
//! `cornerComponent.decompose`, `glyph.componentFromSelection`.
//!
//! A component is replaced by what the editor draws for it: a smart component by its outline
//! interpolated at its values ([`smart::component_shapes`]), any other by its base glyph's layer
//! (chosen as anchor propagation chooses it, [`base_layer`]) with that layer's corner components
//! fitted in ([`glyphcraft_model::attach::fit_layer`]), moved by the component's transform. A contour
//! under a mirroring transform is reversed, as export decomposition reverses it, and so are the
//! contours of a component with the Reverse Paths attribute; a component that stays takes the
//! attribute on. A stroke stays a stroke, as thick as it was drawn ([`glyphcraft_model::stroke_scale`]);
//! where a width and a height cannot say how thick, it becomes its outline, on every layer built like this one that is decomposed
//! with it, so that they still interpolate ([`outline_strokes`]). Decomposed shapes take the component's place in the layer's shape
//! order, and the layer's hints are renumbered so they keep pointing at the same nodes.
//!
//! A locked component named by its index is refused; a command given a whole layer or many glyphs
//! leaves it in place and lists it in `skipped`. The lock covers a component on its own layer only:
//! locked components inside a base glyph are decomposed with it, and one that decomposing brings
//! onto the layer is unlocked there.
//!
//! Limits: one layer holds at most [`MAX_LAYER_SHAPES`] shapes and [`MAX_OUTLINE_ELEMENTS`] nodes,
//! and decomposing it visits at most [`MAX_LAYER_SHAPES`] components, nested ones included, so a
//! fan-out of components that draw nothing is refused too. One command holds at most
//! [`MAX_CALL_NODES`] nodes and [`MAX_CALL_SHAPES`] shapes over all its layers, and visits at most
//! [`MAX_CALL_VISITS`] components; past these the command is refused and nothing changes.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use glyphcraft_compile::thickness::{outline_of_pen, outlines_of_pen};
use glyphcraft_components::propagate::{AnchorSource, EffectiveAnchor, base_layer, effective_anchors_with};
use glyphcraft_geom::Affine;
use glyphcraft_hinting::{RemapMode, RemapReport, remap_layer};
use glyphcraft_model::ORIGIN_ANCHOR;
use glyphcraft_model::corner::{self, CornerTarget};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::signature::{Sig, signature_of};
use glyphcraft_model::stroke_scale::{has_strokes, path_pen, place_stroke, turn_stroked};
use glyphcraft_model::{
    Anchor, Component, Font, Glyph, Layer, LayerSide, MAX_COMPONENT_DEPTH, MAX_COORDINATE, MAX_OUTLINE_ELEMENTS, Path, Shape, smart,
};
use serde_json::{Value, json};

use super::common::{LOCKED, Outcome, Scope, components_by_lock, in_range, locked_component, report_locked, scope};
use super::make_component::{component_from_selection, suggested_name};
use super::shared::MAX_LAYER_SHAPES;
use super::*;
use crate::EngineError;
use crate::params::{MAX_TARGETS, Params, TargetKind, Targets, kind, on_side};

/// Most nodes one command may hold in the layers it decomposes, over all of them: the new layers
/// are kept until the edit lands, so this bounds their memory. Each layer has its own
/// [`MAX_OUTLINE_ELEMENTS`] too.
const MAX_CALL_NODES: usize = 10_000_000;
/// Most shapes one command may hold in the layers it decomposes, over all of them.
const MAX_CALL_SHAPES: usize = 1_000_000;
/// Most components one command may visit over all the layers it decomposes.
const MAX_CALL_VISITS: usize = 20_000_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.decomposeGlyph",
            "Decompose Glyph",
            ["Glyph"],
            Some("Cmd+Shift+D"),
            "{glyph: name, side?: \"foreground\" | \"background\"} or {glyphs: [names]}, with {layer?: id} or {layers?: [ids]} (default: the first master's layer) replace every component of the layer by the paths of its base glyph, descending through nested components until none remain. A smart component becomes its outline at its values; corner components of the base glyphs are fitted in first; the paths of a component with the Reverse Paths attribute are reversed. The anchors the components passed on that the layer lacks are added, so marks attach as before. Hints on the layer's paths keep pointing at the same nodes. A stroke that a component scales so that a width and a height cannot say how thick it is becomes its outline, on all the layers given that are built alike; `warnings` name a layer that no longer matches. A layer without components, a locked glyph or a missing layer is skipped and listed; with one `glyph` each is an error. A locked component stays as it is and is listed, with one `glyph` too; `component` in its entry is its index after the command → {glyphs: [names], skipped: [{glyph, layer?, component?: index, reason}], anchorsAdded: number, warnings: [string]}",
            has_doc,
            decompose_glyph
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            query "glyph.suggestPartName",
            "Suggest Part Name",
            [],
            None,
            "{glyph: name, layer?: id, shapes?: [indices]} the name glyph.componentFromSelection gives a new glyph for the shapes when `name` is left out: that of the accent they draw, else `_part.` and the glyph's name, with `.001`, `.002`… appended while the name is taken → {name}",
            has_doc,
            suggest_part_name
        ),
        cmd!(
            "glyph.decomposeGlyphForAllMasters",
            "Decompose Components for All Masters",
            ["Glyph"],
            Some("Cmd+Alt+Shift+D"),
            "{glyph: name} or {glyphs: [names]} glyph.decomposeGlyph on the master layer of every master. Other layers keep their components. A master layer without components is skipped and listed; with one `glyph` it is an error when no master layer has components. A locked component stays as it is and is listed → {glyphs: [names], skipped: [{glyph, layer?, component?: index, reason}], anchorsAdded: number, warnings: [string]}",
            has_doc,
            decompose_glyph_all_masters
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            "component.decompose",
            "Decompose",
            [],
            None,
            "{glyph: name, layer?: id, components?: [indices], side?: \"foreground\" | \"background\"} (`shapes` is accepted in place of `components`) replace the chosen components (default: every component of the layer) by their contents, one level deep: components inside their base glyphs stay components, with the transforms combined. A smart component becomes its outline at its values; corner components of the base glyph are fitted in first; the paths of a component with the Reverse Paths attribute are reversed, and the components inside it take the attribute on. A stroke that the component scales so that a width and a height cannot say how thick it is becomes its outline; `warnings` name a layer that no longer matches then. No anchors are added. An index that is not a component is an error, and so is one of a locked component; without indices the locked components stay as they are and are listed in `skipped`, each with its index after the command. A component that was locked inside the base glyph comes in unlocked → {glyph, layer, decomposed: number, warnings: [string], skipped?: [{glyph, layer, component: index, reason}], selection: {glyph, layer, shapes}}",
            has_doc,
            decompose_components
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes])
        .context(&["canvas.component"]),
        cmd!(
            "cornerComponent.decompose",
            "Decompose Corner",
            [],
            None,
            "{glyph: name, layer?: id, corners?: [indices]} fit the chosen corner components (positions in the layer's hint list; default: every corner component of the layer) into their paths and remove them; the other corners and the hints on the paths keep their nodes. For a corner on an extra node the two paths are joined there, as it is drawn; the other hints of the layer move to the joined outline, and those on a part that went are removed. A corner whose paths no longer cross there, or whose corner glyph does not exist, is an error → {glyph, layer, decomposed: number, selection: {glyph, layer}}",
            has_doc,
            decompose_corners
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "glyph.componentFromSelection",
            "Component from Selection",
            ["Glyph"],
            None,
            "{glyph: name, layer?: id (a master layer), shapes?: [indices] (default: every path and component), points?: [[shape, node]], name?: string, masters?: \"matching\" (default) | \"own\"} move the shapes into a new glyph (one whose name starts with an underscore does not export), at their coordinates, and put a component of it at offset zero where the first of them was. With `points` (nodes of one closed path that follow each other) instead of `shapes`, a straight line between the two ends first cuts them off as a path of their own, on every master or not at all. Closed paths of the glyph with the same drawing, moved or mirrored, become components of it in the same step (`linked` counts them); `notLinked` lists those that are drawn differently on another layer or locked. The glyph looks the same: automatic alignment is turned off on components it would move, in the new glyph too, which `warnings` says, and where a layer would come out more than 1 unit different all the same, the command is refused with that layer and nothing changes. Without `name`, a glyph whose name starts with _part. and that draws the same is used (`created` false); else the new one is _part. and the glyph's name, with .001, .002… while that is taken. Where the closed paths are the one accent that is missing of those the glyph is composed of, such as acutecomb in eacute, they become that accent: the glyph acutecomb while it is missing, or empty and not locked, one of its variants that draws the same, else a new variant, acutecomb.001. The accent gets the anchors it lacks, and so does the letter below when nothing holds the accent, unless that would move a part of another letter; anchors that are there stay as they are. `warnings` names the other letters that show the new accent where no anchor holds it. Every master and intermediate layer with the same shapes and node types in the same order does the same; one that is built differently, where those indices may be other shapes, stays as it is, the new glyph's layer for it is empty, and it is listed in `skipped`. \"own\", or `matchLayers: false`, changes the named layer alone. Hints move with the paths they point at; those on paths that are linked go. Anchors of the glyph stay. A name that is already a glyph is an error, except that of the empty accent → {name, created: bool, glyph, layer, component: index, components: [indices, the selected shapes first], linked: count, notLinked: [{shapes, reason}], skipped: [{layer, name: that of its master, reason}], warnings: [string], selection: {glyph, layer, shapes}}",
            has_doc,
            component_from_selection
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes, TargetKind::Points])
        .context(&["canvas"]),
    ]
}

// ── Drawing components as shapes ────────────────────────────────────────────────────────────────

/// What one command may still spend over every layer it decomposes ([`MAX_CALL_NODES`],
/// [`MAX_CALL_SHAPES`], [`MAX_CALL_VISITS`]).
pub(crate) struct CallBudget {
    nodes_left: usize,
    shapes_left: usize,
    visits_left: usize,
    /// A limit of the whole command ran out: decomposing more layers would fail too.
    spent: bool,
}

impl CallBudget {
    pub(crate) fn new() -> Self {
        Self { nodes_left: MAX_CALL_NODES, shapes_left: MAX_CALL_SHAPES, visits_left: MAX_CALL_VISITS, spent: false }
    }
}

/// Takes `n` from `left`, one of the command's budgets; marks the command `spent` when it runs
/// out.
fn take(left: &mut usize, spent: &mut bool, n: usize, what: &str, limit: usize) -> std::result::Result<(), String> {
    match left.checked_sub(n) {
        Some(rest) => {
            *left = rest;
            Ok(())
        }
        None => {
            *spent = true;
            Err(format!("decomposing would take more than {limit} {what} over all the layers; decompose fewer glyphs at a time"))
        }
    }
}

/// What one layer may still hold.
struct Room {
    nodes_left: usize,
    shapes_left: usize,
}

impl Room {
    fn new() -> Self {
        Self { nodes_left: MAX_OUTLINE_ELEMENTS, shapes_left: MAX_LAYER_SHAPES }
    }

    /// Takes one shape with `nodes` nodes from the layer's budget and the command's.
    fn charge(&mut self, nodes: usize, call: &mut CallBudget) -> std::result::Result<(), String> {
        self.shapes_left = self.shapes_left.checked_sub(1).ok_or_else(|| format!("the layer would hold more than {MAX_LAYER_SHAPES} shapes"))?;
        self.nodes_left = self.nodes_left.checked_sub(nodes).ok_or_else(|| format!("the layer would hold more than {MAX_OUTLINE_ELEMENTS} nodes"))?;
        take(&mut call.shapes_left, &mut call.spent, 1, "shapes", MAX_CALL_SHAPES)?;
        take(&mut call.nodes_left, &mut call.spent, nodes, "nodes", MAX_CALL_NODES)
    }
}

/// Turns components into the shapes they draw, within the work limits of one layer and of the
/// command.
struct Expander<'f, 'b> {
    font: &'f Font,
    /// The master of the layer being decomposed.
    master: &'f str,
    /// Descend through nested components (Decompose Glyph) instead of keeping them (Decompose).
    nested: bool,
    room: Room,
    visits_left: usize,
    smart_draws: usize,
    call: &'b mut CallBudget,
    warnings: Vec<String>,
    /// Components of a decomposed one that are decomposed too although `nested` is off: where their shapes are, and their glyph.
    restroked: Vec<(Range<usize>, String)>,
}

impl<'f, 'b> Expander<'f, 'b> {
    fn new(font: &'f Font, master: &'f str, nested: bool, call: &'b mut CallBudget) -> Self {
        Self {
            font,
            master,
            nested,
            room: Room::new(),
            visits_left: MAX_LAYER_SHAPES,
            smart_draws: smart::MAX_SMART_DRAWS_PER_LAYER,
            call,
            warnings: Vec::new(),
            restroked: Vec::new(),
        }
    }

    /// Takes one shape with `nodes` nodes from the layer's budget and the command's.
    fn charge(&mut self, nodes: usize) -> std::result::Result<(), String> {
        self.room.charge(nodes, self.call)
    }

    /// Counts one component, or one shape that draws nothing, looked at: a component whose base
    /// draws nothing still costs the time to reach it, and nesting multiplies that.
    fn visit(&mut self) -> std::result::Result<(), String> {
        self.visits_left =
            self.visits_left.checked_sub(1).ok_or_else(|| format!("decomposing the layer visits more than {MAX_LAYER_SHAPES} components"))?;
        let call = &mut *self.call;
        take(&mut call.visits_left, &mut call.spent, 1, "component visits", MAX_CALL_VISITS)
    }

    /// Appends to `out` the shapes the component `c` of `layer` draws, in `layer`'s coordinates.
    /// `depth` is 1 for a component of the layer being decomposed. A component painted as a whole on a color layer leaves
    /// each of the shapes that paint.
    fn component(&mut self, c: &Component, layer: &Layer, depth: usize, out: &mut Vec<Shape>) -> std::result::Result<(), String> {
        let first = out.len();
        self.shapes_of(c, layer, depth, out)?;
        let paint = &c.info.attrs;
        if paint.fill_color.is_some() || paint.gradient.is_some() {
            for shape in out.iter_mut().skip(first) {
                let attrs = match shape {
                    Shape::Path(path) => &mut path.info.attrs,
                    Shape::Component(inner) => &mut inner.info.attrs,
                    Shape::Image(_) | Shape::Raw(_) => continue,
                };
                (attrs.fill_color, attrs.gradient) = (paint.fill_color, paint.gradient.clone());
                if attrs.stroke_width.is_some() {
                    attrs.stroke_color = paint.fill_color;
                }
            }
        }
        Ok(())
    }

    fn shapes_of(&mut self, c: &Component, layer: &Layer, depth: usize, out: &mut Vec<Shape>) -> std::result::Result<(), String> {
        if depth > MAX_COMPONENT_DEPTH {
            return Err(format!("components nest more than {MAX_COMPONENT_DEPTH} deep below `{}`, or a glyph uses itself", c.glyph));
        }
        self.visit()?;
        if c.transform.numbers().iter().any(|v| !v.is_finite()) {
            return Err(format!("the transform of the component `{}` is not a number", c.glyph));
        }
        let font = self.font;
        let base = font.glyph(&c.glyph).ok_or_else(|| format!("the component's glyph `{}` does not exist", c.glyph))?;
        match smart::component_shapes(font, c, &layer.master, &mut self.smart_draws) {
            // The drawn shapes carry the component's transform and reversal already.
            Ok(Some(drawn)) => {
                for shape in &drawn {
                    self.place(shape, None, layer, depth, out)?;
                }
                return Ok(());
            }
            Ok(None) => {}
            // The editor draws such a component from its base layer; decomposing follows it.
            Err(reason) => self.warnings.push(format!("the smart component `{}` was decomposed from its base layer: {reason}", c.glyph)),
        }
        // Strokes kept along the medial axis: the outlines as they are drawn, nested ones included.
        if glyphcraft_model::kept_outline::is_kept(font, c) {
            for path in glyphcraft_model::pinned::component_paths(font, c, &layer.master)? {
                self.charge(path.nodes.len())?;
                out.push(Shape::Path(path));
            }
            return Ok(());
        }
        let from = base_layer(font, base, layer, c).ok_or_else(|| format!("glyph `{}` has no layer for master `{}`", c.glyph, layer.master))?;
        let cornered = match glyphcraft_model::attach::fit_layer(font, from) {
            Ok(Some(fit)) => {
                for f in fit.failed.into_iter().chain(fit.repeated) {
                    self.warnings.push(format!("glyph `{}` was decomposed without its {f}", c.glyph));
                }
                Some(fit.shapes)
            }
            Ok(None) => None,
            Err(e) => {
                self.warnings.push(format!("glyph `{}` was decomposed without its corners and attachments: {e}", c.glyph));
                None
            }
        };
        for shape in cornered.as_deref().unwrap_or(&from.shapes) {
            self.place(shape, Some(c), from, depth, out)?;
        }
        Ok(())
    }

    /// Appends `shape` of `context` to `out` as the component `within` places it; as it is without
    /// one. A stroke whose thickness a width and a height cannot say still has its pen ([`outline_strokes`]).
    fn place(
        &mut self,
        shape: &Shape,
        within: Option<&Component>,
        context: &Layer,
        depth: usize,
        out: &mut Vec<Shape>,
    ) -> std::result::Result<(), String> {
        let affine = within.map_or(Affine::IDENTITY, Component::affine);
        let pen = within.map_or(Affine::IDENTITY, Component::stroke_pen);
        match shape {
            Shape::Path(path) => {
                self.charge(path.nodes.len())?;
                let mut path = path.clone();
                for n in &mut path.nodes {
                    n.map(affine);
                }
                if !path.nodes.iter().all(|n| in_range(n.x) && in_range(n.y)) {
                    return Err(format!("decomposing puts points beyond ±{MAX_COORDINATE}"));
                }
                place_stroke(&mut path, pen);
                if (affine.determinant() < 0.0) != within.is_some_and(Component::is_reversed) {
                    turn_stroked(&mut path);
                }
                out.push(Shape::Path(path));
            }
            Shape::Component(inner) => {
                let mut inner = inner.clone();
                if affine != Affine::IDENTITY {
                    inner.take_out_of(affine, pen);
                }
                if let Some(outer) = within {
                    inner.reverse_within(outer);
                }
                // No share of the scale says how thick the strokes in it are drawn, so they are taken out of it too.
                let restroked = inner.has_own_pen() && has_strokes(self.font, &inner.glyph);
                if self.nested || restroked {
                    let first = out.len();
                    self.component(&inner, context, depth + 1, out)?;
                    if !self.nested {
                        self.restroked.push((first..out.len(), inner.glyph.clone()));
                    }
                } else {
                    inner.drop_own_pen();
                    // The lock held it in its own glyph; here it is part of what was decomposed.
                    if inner.info.locked {
                        inner.info.locked = false;
                    }
                    // What a pinned component is made of keeps the pinned master.
                    if context.master != self.master && inner.info.master_id.is_none() {
                        inner.info.master_id = Some(context.master.clone());
                    }
                    self.charge(0)?;
                    out.push(Shape::Component(inner));
                }
            }
            // Outlines leave images and unreadable shapes out; so does decomposition.
            Shape::Image(_) | Shape::Raw(_) => self.visit()?,
        }
        Ok(())
    }
}

/// A layer's shapes after decomposing some of its components.
struct Decomposed {
    shapes: Vec<Shape>,
    /// The new index of every old shape; `None` for a decomposed component.
    map: Vec<Option<usize>>,
    /// The indices of the shapes decomposition added.
    added: Vec<usize>,
    components: usize,
    warnings: Vec<String>,
    /// [`Expander::restroked`].
    restroked: Vec<(Range<usize>, String)>,
}

impl Decomposed {
    /// Gives the shapes the numbers they have after [`outline_strokes`].
    fn follow(&mut self, places: &[usize]) {
        for at in self.map.iter_mut().flatten() {
            *at = places.get(*at).copied().unwrap_or(*at);
        }
        let start = |i: usize| places.get(i).copied().unwrap_or(self.shapes.len());
        self.added = self.added.iter().flat_map(|&i| start(i)..start(i + 1)).collect();
    }
}

/// What [`outline_strokes`] did to a layer.
pub(crate) struct Outlined {
    /// The new index of every shape; a stroke that became outlines has that of the first one.
    places: Vec<usize>,
    /// Which layers have the same number were built alike and got the same outlines.
    group: usize,
    /// How the layer was built before one of its strokes became outlines; `None` when none did.
    was: Option<Vec<Sig>>,
}

/// Puts outlines in place of the strokes in `layers`, decomposed layers of one glyph with what a message calls each, whose
/// thickness a width and a height cannot say. Where one layer has such a stroke, those built like it get the outline of the same
/// path too, with the same nodes, so that they still interpolate. Where that cannot be made, `warnings` say so and each layer is
/// treated alone. A layer that would come out too large has the reason in its place, and its shapes stay.
pub(crate) fn outline_strokes(
    layers: &mut [(&str, &mut Vec<Shape>)],
    call: &mut CallBudget,
    warnings: &mut Vec<String>,
) -> Vec<std::result::Result<Outlined, String>> {
    let penned = |path: &Path| path_pen(&path.info.attrs).is_some();
    if !layers.iter().any(|(_, shapes)| shapes.iter().any(|s| matches!(s, Shape::Path(path) if penned(path)))) {
        return layers.iter().map(|(_, shapes)| Ok(Outlined { places: (0..shapes.len()).collect(), group: 0, was: None })).collect();
    }
    let mut groups: Vec<(Vec<Sig>, Vec<usize>)> = Vec::new();
    for (i, (_, shapes)) in layers.iter().enumerate() {
        let sig = signature_of(shapes);
        match groups.iter_mut().find(|(other, _)| *other == sig) {
            Some((_, group)) => group.push(i),
            None => groups.push((sig, vec![i])),
        }
    }
    let mut out: Vec<(usize, std::result::Result<Outlined, String>)> = Vec::with_capacity(layers.len());
    for (number, (sig, group)) in groups.into_iter().enumerate() {
        let mut made: Vec<(Room, BTreeMap<usize, Vec<Path>>, Option<String>)> = group
            .iter()
            .map(|i| {
                let mut room = Room::new();
                let shapes = layers.get(*i).map(|(_, shapes)| shapes.as_slice()).unwrap_or_default();
                let nodes: usize = shapes.iter().map(|s| if let Shape::Path(path) = s { path.nodes.len() } else { 0 }).sum();
                room.nodes_left = room.nodes_left.saturating_sub(nodes);
                room.shapes_left = room.shapes_left.saturating_sub(shapes.len());
                (room, BTreeMap::new(), None)
            })
            .collect();
        for shape in 0..sig.len() {
            let path = |i: &usize| {
                let (label, shapes) = layers.get(*i)?;
                if let Some(Shape::Path(path)) = shapes.get(shape) { Some((path, *label)) } else { None }
            };
            let (paths, labels): (Vec<&Path>, Vec<&str>) = group.iter().filter_map(path).unzip();
            if !paths.iter().any(|path| penned(path)) {
                continue;
            }
            let together = if paths.len() > 1 { outlines_of_pen(&paths, &labels) } else { Ok(None) };
            let outlines: Vec<std::result::Result<Option<Vec<Path>>, String>> = match together {
                Ok(Some(list)) => list.into_iter().map(|paths| Ok(Some(paths))).collect(),
                other => {
                    if let Err(why) = other {
                        warnings.push(format!(
                            "the stroke of shape {shape} cannot become outlines with the same nodes on the layers {} ({why}), so they no longer match",
                            labels.iter().map(|label| format!("`{label}`")).collect::<Vec<_>>().join(", ")
                        ));
                    }
                    paths.iter().map(|path| outline_of_pen(path)).collect()
                }
            };
            for (outline, (room, put, failed)) in outlines.into_iter().zip(&mut made).filter(|(_, (_, _, failed))| failed.is_none()) {
                let charged = outline.and_then(|paths| {
                    paths.iter().flatten().try_for_each(|path| room.charge(path.nodes.len(), call))?;
                    Ok(paths)
                });
                match charged {
                    Ok(Some(paths)) => {
                        put.insert(shape, paths);
                    }
                    Ok(None) => {}
                    Err(why) => *failed = Some(why),
                }
            }
        }
        for (i, (_, mut put, failed)) in group.into_iter().zip(made) {
            if let Some(why) = failed {
                out.push((i, Err(why)));
                continue;
            }
            let Some((_, shapes)) = layers.get_mut(i) else { continue };
            let was = (!put.is_empty()).then(|| sig.clone());
            let mut places = Vec::with_capacity(shapes.len());
            let mut new = Vec::with_capacity(shapes.len());
            for (k, shape) in std::mem::take(&mut **shapes).into_iter().enumerate() {
                places.push(new.len());
                match put.remove(&k) {
                    Some(paths) => new.extend(paths.into_iter().map(Shape::Path)),
                    None => new.push(shape),
                }
            }
            **shapes = new;
            out.push((i, Ok(Outlined { places, group: number, was })));
        }
    }
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, done)| done).collect()
}

/// What to say when strokes became outlines on the layer `id` of `glyph`, built like `was` before that, and another layer that
/// was built like it, before the command or then, is not among `with`, the layers decomposed in the same step.
fn left_behind(glyph: &Glyph, id: &str, was: &[Sig], with: &[&str]) -> Option<String> {
    let before = glyph.layers.iter().find(|l| l.id == id).map(|l| signature_of(&l.shapes));
    let other = glyph.layers.iter().filter(|l| l.id != id && l.is_source_layer() && !with.contains(&l.id.as_str())).find(|l| {
        let own = signature_of(&l.shapes);
        own == was || Some(&own) == before.as_ref()
    })?;
    Some(format!(
        "glyph `{}`: a stroke became its outline on layer `{id}` and not on layer `{}`, so they no longer match; decompose both in one step to keep them alike",
        glyph.name, other.id
    ))
}

/// Decomposes the components of `layer` at `which` (every component when `None`). Strokes keep their pens ([`outline_strokes`]).
fn decompose_shapes(
    font: &Font,
    layer: &Layer,
    which: Option<&BTreeSet<usize>>,
    nested: bool,
    call: &mut CallBudget,
) -> std::result::Result<Decomposed, String> {
    let mut ex = Expander::new(font, &layer.master, nested, call);
    let mut shapes = Vec::with_capacity(layer.shapes.len());
    let mut map = Vec::with_capacity(layer.shapes.len());
    let mut added = Vec::new();
    let mut components = 0usize;
    for (i, shape) in layer.shapes.iter().enumerate() {
        match shape {
            Shape::Component(c) if which.is_none_or(|w| w.contains(&i)) => {
                let start = shapes.len();
                ex.component(c, layer, 1, &mut shapes)?;
                added.extend(start..shapes.len());
                map.push(None);
                components += 1;
            }
            other => {
                ex.charge(if let Shape::Path(p) = other { p.nodes.len() } else { 0 })?;
                map.push(Some(shapes.len()));
                shapes.push(other.clone());
            }
        }
    }
    Ok(Decomposed { shapes, map, added, components, warnings: ex.warnings, restroked: ex.restroked })
}

/// `shapes` (one side of `layer`) with every component of a glyph `doomed` accepts decomposed,
/// including those that decomposing brings in from nested glyphs; other components are kept,
/// with the transforms combined.
pub(crate) fn decompose_where(
    font: &Font,
    layer: &Layer,
    shapes: &[Shape],
    doomed: impl Fn(&str) -> bool,
) -> std::result::Result<Vec<Shape>, String> {
    let mut shapes = decompose_with_pens(font, layer, shapes, doomed)?;
    let done = outline_strokes(&mut [(layer.id.as_str(), &mut shapes)], &mut CallBudget::new(), &mut Vec::new());
    done.into_iter().collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(shapes)
}

/// [`decompose_where`] for one of several layers of a glyph (glyph.removeGlyph with `components: "decompose"`): strokes keep their
/// pens, and [`outline_strokes`] of all the layers follows.
pub(crate) fn decompose_with_pens(
    font: &Font,
    layer: &Layer,
    shapes: &[Shape],
    doomed: impl Fn(&str) -> bool,
) -> std::result::Result<Vec<Shape>, String> {
    let mut side = layer.clone();
    side.shapes = shapes.to_vec();
    let mut call = CallBudget::new();
    // Each pass descends one level of nesting.
    for _ in 0..=MAX_COMPONENT_DEPTH {
        let which: BTreeSet<usize> =
            side.shapes.iter().enumerate().filter(|(_, s)| matches!(s, Shape::Component(c) if doomed(&c.glyph))).map(|(i, _)| i).collect();
        if which.is_empty() {
            return Ok(side.shapes);
        }
        side.shapes = decompose_shapes(font, &side, Some(&which), false, &mut call)?.shapes;
    }
    Err(format!("components nest more than {MAX_COMPONENT_DEPTH} deep, or a glyph uses itself"))
}

/// For each of `shapes` whether it is a component of a glyph `marks` accepts.
fn are_marks(shapes: &[Shape], marks: &mut impl FnMut(&str) -> bool) -> Vec<bool> {
    shapes.iter().map(|shape| matches!(shape, Shape::Component(c) if marks(&c.glyph))).collect()
}

/// The shapes of `layer`, each with whether it is a mark: a component of a glyph `marks` accepts is one, a path is none. A
/// component `holds` accepts, one of a letter with marks in it, is replaced by its own components and paths, level by level.
pub(crate) fn decompose_to_marks(
    font: &Font,
    layer: &Layer,
    mut marks: impl FnMut(&str) -> bool,
    mut holds: impl FnMut(&Component, &Layer) -> bool,
) -> std::result::Result<Vec<(Shape, bool)>, String> {
    let mut side = layer.clone();
    let mut call = CallBudget::new();
    let mut found = are_marks(&side.shapes, &mut marks);
    // Each pass descends one level of nesting.
    for _ in 0..=MAX_COMPONENT_DEPTH {
        let which: BTreeSet<usize> =
            side.shapes.iter().enumerate().filter(|(_, s)| matches!(s, Shape::Component(c) if holds(c, &side))).map(|(i, _)| i).collect();
        if which.is_empty() {
            let outlined = outline_strokes(&mut [(layer.id.as_str(), &mut side.shapes)], &mut call, &mut Vec::new());
            let mut out = Vec::with_capacity(side.shapes.len());
            for done in outlined {
                let places = done?.places;
                for (i, shape) in std::mem::take(&mut side.shapes).into_iter().enumerate() {
                    let was = places.partition_point(|place| *place <= i).checked_sub(1);
                    out.push((shape, was.and_then(|was| found.get(was)).copied().unwrap_or(false)));
                }
            }
            return Ok(out);
        }
        let done = decompose_shapes(font, &side, Some(&which), false, &mut call)?;
        let mut now = are_marks(&done.shapes, &mut marks);
        for (was, to) in found.iter().zip(&done.map) {
            if let Some(slot) = to.and_then(|to| now.get_mut(to)) {
                *slot = *was;
            }
        }
        for (shapes, glyph) in &done.restroked {
            if marks(glyph) {
                now.iter_mut().take(shapes.end).skip(shapes.start).for_each(|mark| *mark = true);
            }
        }
        (side.shapes, found) = (done.shapes, now);
    }
    Err(format!("components nest more than {MAX_COMPONENT_DEPTH} deep, or a glyph uses itself"))
}

/// The anchors of `effective`, a layer's anchors after propagation, that its components pass on and
/// `layer` lacks: what the layer has to store once those components are paths. Stored anchors are
/// read from the layer's `*origin` anchor and passed-on ones are not, so its position is added.
pub(crate) fn passed_anchors(effective: Vec<EffectiveAnchor>, layer: &Layer) -> Vec<Anchor> {
    let (ox, oy) = layer.anchors.iter().rfind(|a| a.name == ORIGIN_ANCHOR).map_or((0.0, 0.0), |a| (a.x, a.y));
    effective
        .into_iter()
        .filter(|a| matches!(a.source, AnchorSource::Component { .. }) && !layer.anchors.iter().any(|own| own.name == a.name))
        .map(|a| Anchor::new(a.name, a.x + ox, a.y + oy))
        .collect()
}

/// What [`full_decomposition`] made of one layer.
struct FullDecomposition {
    layer: Layer,
    /// The locked components, by their index on the new layer.
    held: Vec<usize>,
    anchors_added: usize,
    warnings: Vec<String>,
}

/// `layer` of `glyph` with the components at `free` decomposed down to paths and those at `held`
/// left in place, plus the anchors its components passed on that it lacks. The held components'
/// anchors are added too: what a component passes on depends on the components before it and on the
/// layer's own anchors, so alone it may pass on others. Strokes keep their pens ([`outline_strokes`]).
fn full_decomposition(
    font: &Font,
    data: &GlyphData,
    glyph: &str,
    layer: &Layer,
    (free, held): (Vec<usize>, Vec<usize>),
    call: &mut CallBudget,
) -> std::result::Result<FullDecomposition, String> {
    let mut warnings = Vec::new();
    let passed: Vec<Anchor> = match effective_anchors_with(font, Some(data), glyph, &layer.id) {
        Ok(list) => passed_anchors(list, layer),
        Err(e) => {
            warnings.push(format!("glyph `{glyph}`: no anchors were added: {e}"));
            Vec::new()
        }
    };
    let free: BTreeSet<usize> = free.into_iter().collect();
    let d = decompose_shapes(font, layer, Some(&free), true, call)?;
    warnings.extend(d.warnings.iter().map(|w| format!("glyph `{glyph}`: {w}")));
    let held = held.into_iter().filter_map(|i| d.map.get(i).copied().flatten()).collect();
    let mut out = layer.clone();
    out.shapes = d.shapes;
    let anchors_added = passed.len();
    out.anchors.extend(passed);
    Ok(FullDecomposition { layer: out, held, anchors_added, warnings })
}

// ── Parameters ──────────────────────────────────────────────────────────────────────────────────

/// A list of indices under `key`, repeats dropped; `None` when absent.
fn indices(p: &Params, key: &str) -> Result<Option<BTreeSet<usize>>> {
    let Some(list) = p.opt_array(key)? else { return Ok(None) };
    if list.len() > MAX_TARGETS {
        return Err(p.bad(format!("`{key}` holds {} entries; at most {MAX_TARGETS} are allowed", list.len())));
    }
    let mut out = BTreeSet::new();
    for v in list {
        let i = v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| p.bad(format!("`{key}` must hold indices (whole numbers from 0), found {} ({v})", kind(v))))?;
        out.insert(i);
    }
    Ok(Some(out))
}

/// Refuses a `side` other than the foreground.
fn foreground_only(p: &Params) -> Result<()> {
    if p.get("side").is_some_and(|v| v.as_str() != Some(LayerSide::Foreground.as_str())) {
        return Err(p.bad("works on the foreground of a layer"));
    }
    Ok(())
}

/// The one layer a single-layer command names.
fn layer_target(p: &Params, command: &'static str) -> Result<Targets> {
    foreground_only(p)?;
    Ok(Targets::new(command, p.str("glyph")?, p.opt_str("layer")?.map(str::to_string)))
}

// ── Decompose Glyph ─────────────────────────────────────────────────────────────────────────────

fn decompose_glyph(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("glyph.decomposeGlyph", value)?;
    // In a background only its own components can become paths.
    if p.get("side").and_then(Value::as_str).is_some_and(|side| side != "foreground") {
        return decompose_components(s, value);
    }
    foreground_only(&p)?;
    let sc = scope(&p, s.font()?)?;
    decompose_in_scope(s, &p, &sc, "Decompose Glyph", true)
}

fn decompose_glyph_all_masters(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("glyph.decomposeGlyphForAllMasters", value)?;
    if let Some(k) = ["layer", "layers", "side"].iter().find(|k| p.get(k).is_some()) {
        return Err(p.bad(format!("`{k}` is not taken: every master layer is decomposed")));
    }
    let font = s.font()?;
    let mut sc = scope(&p, font)?;
    sc.layers = font.masters.iter().map(|m| m.id.clone()).collect();
    decompose_in_scope(s, &p, &sc, "Decompose Components for All Masters", false)
}

/// Fully decomposes every layer of `sc`. With `strict`, a missing layer of a single glyph is an
/// error; without it (all masters) it is skipped. A locked component stays and is listed; a layer
/// with no other components is left unchanged.
fn decompose_in_scope(s: &mut Session, p: &Params, sc: &Scope, label: &str, strict: bool) -> Result<Value> {
    let data = s.glyph_data()?;
    let (out, anchors_added, warnings) = s.edit(label, |font| {
        let mut out = Outcome::default();
        let mut anchors_added = 0usize;
        let mut warnings = Vec::new();
        let mut changes: Vec<(String, Layer)> = Vec::new();
        // One budget for every layer: the new layers are all held until the edit lands.
        let mut call = CallBudget::new();
        let mut any_held = false;
        crate::work::plan(sc.glyphs.len());
        for name in &sc.glyphs {
            crate::work::check()?;
            crate::work::advance(1, name);
            let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
            if glyph.info.locked {
                if sc.single {
                    return Err(EngineError::Locked(name.clone()));
                }
                out.skip(name, None, LOCKED);
                continue;
            }
            let first_change = changes.len();
            let bad = |id: &str, reason: &str| p.bad(format!("glyph `{name}` layer `{id}`: {reason}"));
            let mut made: Vec<(&str, std::result::Result<FullDecomposition, String>)> = Vec::new();
            for layer in sc.layers.iter().filter_map(|id| glyph.layers.iter().find(|l| l.id == *id)) {
                let (free, held) = components_by_lock(layer);
                if free.is_empty() {
                    continue;
                }
                let done = full_decomposition(font, &data, name, layer, (free, held), &mut call);
                match done {
                    Err(reason) if sc.single || call.spent => return Err(bad(&layer.id, &reason)),
                    done => made.push((&layer.id, done)),
                }
            }
            // The strokes of all the layers at once, so that they stay alike.
            let mut notes = Vec::new();
            let outlined = {
                let ready = made.iter_mut().filter_map(|(id, done)| Some((*id, &mut done.as_mut().ok()?.layer.shapes)));
                outline_strokes(&mut ready.collect::<Vec<_>>(), &mut call, &mut notes)
            };
            let ids: Vec<&str> = made.iter().map(|(id, _)| *id).collect();
            let mut told = BTreeSet::new();
            for ((id, done), outlined) in made.iter_mut().filter(|(_, done)| done.is_ok()).zip(outlined) {
                match outlined {
                    Ok(outlined) => {
                        if let Ok(done) = done {
                            done.held.iter_mut().for_each(|at| *at = outlined.places.get(*at).copied().unwrap_or(*at));
                        }
                        if let Some(was) = &outlined.was
                            && told.insert(outlined.group)
                        {
                            warnings.extend(left_behind(glyph, id, was, &ids));
                        }
                    }
                    Err(reason) if sc.single || call.spent => return Err(bad(id, &reason)),
                    Err(reason) => *done = Err(reason),
                }
            }
            warnings.extend(notes.into_iter().map(|note| format!("glyph `{name}`: {note}")));
            for id in &sc.layers {
                let Some(layer) = glyph.layers.iter().find(|l| l.id == *id) else {
                    if sc.single && strict {
                        return Err(p.bad(format!("glyph `{name}` has no layer `{id}`")));
                    }
                    out.skip(name, Some(id.as_str()), "the glyph has no such layer");
                    continue;
                };
                let (free, held) = components_by_lock(layer);
                any_held |= !held.is_empty();
                let done = made.iter().position(|(own, _)| own == id).map(|i| made.remove(i).1);
                if free.is_empty() {
                    if held.is_empty() {
                        out.skip(name, Some(id.as_str()), "the layer has no components");
                    }
                    out.skipped.extend(held.into_iter().map(|i| locked_component(name, id, i)));
                    continue;
                }
                match done {
                    Some(Ok(done)) => {
                        out.skipped.extend(done.held.into_iter().map(|i| locked_component(name, id, i)));
                        anchors_added += done.anchors_added;
                        warnings.extend(done.warnings);
                        changes.push((name.clone(), done.layer));
                    }
                    Some(Err(reason)) => out.skip(name, Some(id.as_str()), reason),
                    None => {}
                }
            }
            if changes.len() > first_change {
                out.glyphs.push(name.clone());
            }
        }
        if sc.single && out.glyphs.is_empty() && !any_held {
            let name = sc.glyphs.first().map_or("", String::as_str);
            return Err(p.bad(format!("glyph `{name}` has no components on the layers given")));
        }
        for (name, layer) in changes {
            let mut g = font.glyph_mut(&name)?;
            if let Some(slot) = g.layers.iter_mut().find(|l| l.id == layer.id) {
                *slot = layer;
            }
        }
        Ok((out, anchors_added, warnings))
    })?;
    Ok(json!({"glyphs": out.glyphs, "skipped": out.skipped, "anchorsAdded": anchors_added, "warnings": warnings}))
}

// ── Decompose (one level) ───────────────────────────────────────────────────────────────────────

fn decompose_components(s: &mut Session, value: &Value) -> Result<Value> {
    const ID: &str = "component.decompose";
    let p = Params::new(ID, value)?;
    let mut t = Targets::new(ID, p.str("glyph")?, p.opt_str("layer")?.map(str::to_string));
    if let Some(side) = p.opt_str("side")? {
        t.side = LayerSide::parse(side).ok_or_else(|| p.bad(format!("`side` must be \"foreground\" or \"background\", got \"{side}\"")))?;
    }
    let chosen = match (indices(&p, "components")?, indices(&p, "shapes")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `components` or `shapes`, not both")),
        (a, b) => a.or(b),
    };
    let (added, count, warnings, held) = s.edit("Decompose", |font| {
        let new = {
            let r = t.resolve(font)?;
            crate::check_unlocked(r.glyph)?;
            let seen = on_side(r.layer, t.side);
            let layer = &*seen;
            let (free, held) = components_by_lock(layer);
            let (which, held): (BTreeSet<usize>, Vec<usize>) = match &chosen {
                Some(list) => {
                    for &i in list {
                        match layer.shapes.get(i) {
                            Some(Shape::Component(c)) if c.info.locked => {
                                return Err(p.bad(format!("component {i} is locked: unlock it to decompose it")));
                            }
                            Some(Shape::Component(_)) => {}
                            Some(_) => return Err(p.bad(format!("shape {i} is not a component"))),
                            None => {
                                return Err(p.bad(format!(
                                    "shape {i} does not resolve: the layer has {} {shapes}",
                                    layer.shapes.len(),
                                    shapes = glyphcraft_model::noun(layer.shapes.len(), "shape", "shapes")
                                )));
                            }
                        }
                    }
                    (list.clone(), Vec::new())
                }
                None => (free.into_iter().collect(), held),
            };
            if which.is_empty() {
                if held.is_empty() {
                    return Err(p.bad("the layer has no components"));
                }
                let held: Vec<Value> = held.into_iter().map(|i| locked_component(&t.glyph, &layer.id, i)).collect();
                return Ok((Vec::new(), 0, Vec::new(), held));
            }
            let mut call = CallBudget::new();
            let mut d = decompose_shapes(font, layer, Some(&which), false, &mut call).map_err(|m| p.bad(m))?;
            let outlined = outline_strokes(&mut [(layer.id.as_str(), &mut d.shapes)], &mut call, &mut Vec::new());
            for done in outlined {
                let done = done.map_err(|m| p.bad(m))?;
                d.follow(&done.places);
                d.warnings.extend(done.was.and_then(|was| left_behind(r.glyph, &layer.id, &was, &[])));
            }
            let at = |i: usize| d.map.get(i).copied().flatten();
            let held: Vec<Value> = held.into_iter().filter_map(at).map(|i| locked_component(&t.glyph, &layer.id, i)).collect();
            let mut new = layer.clone();
            new.shapes = d.shapes;
            (new, (d.added, d.components, d.warnings, held))
        };
        let (layer, (added, count, warnings, held)) = new;
        t.edit_side(font, |l| {
            l.shapes = layer.shapes;
            Ok(())
        })?;
        Ok((added, count, warnings, held))
    })?;
    t.layer = Some(t.layer_id(s.font()?)?);
    let layer = t.layer.clone();
    t.shapes = added;
    let mut reply = json!({"glyph": t.glyph, "layer": layer, "decomposed": count, "warnings": warnings, "selection": t.to_json()});
    report_locked(&mut reply, held);
    Ok(reply)
}

// ── Decompose Corner ────────────────────────────────────────────────────────────────────────────

fn decompose_corners(s: &mut Session, value: &Value) -> Result<Value> {
    const ID: &str = "cornerComponent.decompose";
    let p = Params::new(ID, value)?;
    let mut t = layer_target(&p, ID)?;
    let chosen = indices(&p, "corners")?;
    let count = s.edit_told("Decompose Corner", |font, told| {
        let mut joins = false;
        let (layer, count) = {
            let r = t.resolve(font)?;
            crate::check_unlocked(r.glyph)?;
            let hints = &r.layer.info.hints;
            let which: Vec<usize> = match &chosen {
                Some(list) => list.iter().copied().collect(),
                None => hints.iter().enumerate().filter(|(_, h)| corner::is_corner(h)).map(|(i, _)| i).collect(),
            };
            if which.is_empty() {
                return Err(p.bad("the layer has no corner components"));
            }
            for &i in &which {
                let hint = hints.get(i).ok_or_else(|| p.bad(format!("`corners`: the layer has no hint {i}")))?;
                let c = corner::corner_hint(hint)
                    .map_err(|m| p.bad(format!("`corners`: hint {i}: {m}")))?
                    .ok_or_else(|| p.bad(format!("`corners`: hint {i} is not a corner component")))?;
                match c.target {
                    CornerTarget::Intersection { shape, other_shape, .. } => {
                        let path = |s: usize| matches!(r.layer.shapes.get(s), Some(Shape::Path(_)));
                        if !path(shape) || !path(other_shape) {
                            return Err(p.bad(format!("corner {i} points at shapes {shape} and {other_shape}, which are not both paths")));
                        }
                        joins = true;
                    }
                    CornerTarget::Node { shape, .. } => {
                        if !matches!(r.layer.shapes.get(shape), Some(Shape::Path(_))) {
                            return Err(p.bad(format!("corner {i} points at shape {shape}, which is not a path")));
                        }
                    }
                }
                if font.glyph(&c.name).is_none() {
                    return Err(p.bad(format!("corner {i}: there is no corner glyph `{}`", c.name)));
                }
            }
            let layer = if joins {
                let new = corner::decompose_joined_corners(font, r.layer, &which).map_err(|e| p.bad(e.to_string()))?;
                let mut before = r.layer.clone();
                before.info.hints = new.info.hints.clone();
                // A joined corner takes nodes away where two paths crossed, as Remove Overlap does.
                told.done.insert(&t.glyph, &new.id, LayerSide::Foreground);
                let mut report = RemapReport::default();
                let new = remap_layer(&before, &new, &t.glyph, RemapMode::OverlapRemoval, &mut report).unwrap_or(new);
                told.upkeep.add(&t.glyph, &new.id, report);
                new
            } else {
                corner::decompose_corners(font, r.layer, &which).map_err(|e| p.bad(e.to_string()))?
            };
            (layer, which.len())
        };
        t.edit_layer(font, |l| {
            *l = layer;
            Ok(())
        })?;
        Ok(count)
    })?;
    t.layer = Some(t.layer_id(s.font()?)?);
    Ok(json!({"glyph": t.glyph, "layer": t.layer, "decomposed": count, "selection": t.to_json()}))
}

// ── Component from Selection ────────────────────────────────────────────────────────────────────

fn suggest_part_name(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("glyph.suggestPartName", value)?;
    let t = Targets::parse(&p)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    if font.glyph(&t.glyph).is_none() {
        return Err(p.bad(format!("there is no glyph `{}`", t.glyph)));
    }
    Ok(json!({"name": suggested_name(font, &data, &t.glyph, t.layer.as_deref(), &t.shapes)}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use glyphcraft_model::{Glyph, Path};

    use super::*;

    /// The command's budget runs across layers: layers that each fit their own limits are refused
    /// once together they pass the command's, and the budget says it is spent.
    #[test]
    fn one_budget_covers_every_layer_of_a_command() {
        let mut font = Font::new("Budget");
        let master = font.masters.first().unwrap().id.clone();
        let mut base = Glyph::new("box");
        let mut l = Layer::new(master.as_str(), 500.0);
        l.shapes.push(Shape::Path(Path::rect(0.0, 0.0, 100.0, 100.0)));
        base.layers.push(l);
        font.glyphs.push(base);
        let mut user = Layer::new(master.as_str(), 500.0);
        user.shapes.push(Shape::Component(Component::new("box", 0.0, 0.0)));

        let mut call = CallBudget { nodes_left: MAX_CALL_NODES, shapes_left: 3, visits_left: MAX_CALL_VISITS, spent: false };
        for _ in 0..3 {
            decompose_shapes(&font, &user, None, true, &mut call).unwrap();
        }
        let e = decompose_shapes(&font, &user, None, true, &mut call).err().unwrap();
        assert!(e.contains("over all the layers"), "{e}");
        assert!(call.spent);
    }
}
