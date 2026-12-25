//! Decomposing components and corners (M6.6), and the entry of Component from Selection ([`super::make_component`]). Rows:
//! `glyph.decomposeGlyph`, `glyph.decomposeGlyphForAllMasters`, `component.decompose`,
//! `cornerComponent.decompose`, `glyph.componentFromSelection`
//! (`spec/inventory/09-reusing-shapes.toml`, `05-font-view.toml`).
//!
//! A component is replaced by what the editor draws for it: a smart component by its outline
//! interpolated at its values ([`smart::component_shapes`]), any other by its base glyph's layer
//! (chosen as anchor propagation chooses it, [`base_layer`]) with that layer's corner components
//! fitted in ([`glyphcraft_model::attach::fit_layer`]), moved by the component's transform. A contour
//! under a mirroring transform is reversed, as export decomposition reverses it, and so are the
//! contours of a component with the Reverse Paths attribute; a component that stays takes the
//! attribute on. Decomposed shapes take the component's place in the layer's shape order, and the
//! layer's hints are renumbered so they keep pointing at the same nodes.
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

use std::collections::BTreeSet;

use glyphcraft_components::propagate::{AnchorSource, EffectiveAnchor, base_layer, effective_anchors_with};
<<<<<<< HEAD
use glyphcraft_geom::{Affine, Point};
use glyphcraft_hinting::{RemapMode, RemapReport, Upkeep, remap_layer};
||||||| merged common ancestors
use glyphcraft_geom::{Affine, Point};
use glyphcraft_hinting::{RemapMode, Renumbered, remap_layer};
=======
use glyphcraft_geom::Affine;
use glyphcraft_hinting::{RemapMode, Renumbered, remap_layer};
>>>>>>> e40686b
use glyphcraft_model::ORIGIN_ANCHOR;
use glyphcraft_model::corner::{self, CornerTarget};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{
<<<<<<< HEAD
    Anchor, Component, Font, Glyph, Layer, LayerSide, MAX_COMPONENT_DEPTH, MAX_COORDINATE, MAX_GLYPHS, MAX_OUTLINE_ELEMENTS, Shape, Transform, smart,
||||||| merged common ancestors
    Anchor, Component, Font, Glyph, Hint, Layer, LayerSide, MAX_COMPONENT_DEPTH, MAX_COORDINATE, MAX_GLYPHS, MAX_OUTLINE_ELEMENTS, Shape, Transform,
    smart,
=======
    Anchor, Component, Font, Hint, Layer, LayerSide, MAX_COMPONENT_DEPTH, MAX_COORDINATE, MAX_OUTLINE_ELEMENTS, Shape, Transform, smart,
>>>>>>> e40686b
};
use serde_json::{Value, json};

use super::common::{LOCKED, Outcome, Scope, components_by_lock, in_range, locked_component, report_locked, scope};
<<<<<<< HEAD
use super::shared::{MAX_LAYER_SHAPES, hint_shapes_on};
||||||| merged common ancestors
use super::shared::{MAX_LAYER_SHAPES, hint_shapes_on, renumber_hints};
=======
use super::make_component::{component_from_selection, suggested_name};
use super::shared::{MAX_LAYER_SHAPES, renumber_hints};
>>>>>>> e40686b
use super::*;
use crate::EngineError;
use crate::params::{MAX_TARGETS, Params, TargetKind, Targets, kind};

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
            "{glyph: name} or {glyphs: [names]}, with {layer?: id} or {layers?: [ids]} (default: the first master's layer) replace every component of the layer by the paths of its base glyph, descending through nested components until none remain. A smart component becomes its outline at its values; corner components of the base glyphs are fitted in first; the paths of a component with the Reverse Paths attribute are reversed. The anchors the components passed on that the layer lacks are added, so marks attach as before. Hints on the layer's paths keep pointing at the same nodes. A layer without components, a locked glyph or a missing layer is skipped and listed; with one `glyph` each is an error. A locked component stays as it is and is listed, with one `glyph` too; `component` in its entry is its index after the command → {glyphs: [names], skipped: [{glyph, layer?, component?: index, reason}], anchorsAdded: number, warnings: [string]}",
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
            "{glyph: name, layer?: id, components?: [indices]} (`shapes` is accepted in place of `components`) replace the chosen components (default: every component of the layer) by their contents, one level deep: components inside their base glyphs stay components, with the transforms combined. A smart component becomes its outline at its values; corner components of the base glyph are fitted in first; the paths of a component with the Reverse Paths attribute are reversed, and the components inside it take the attribute on. No anchors are added. An index that is not a component is an error, and so is one of a locked component; without indices the locked components stay as they are and are listed in `skipped`, each with its index after the command. A component that was locked inside the base glyph comes in unlocked → {glyph, layer, decomposed: number, warnings: [string], skipped?: [{glyph, layer, component: index, reason}], selection: {glyph, layer, shapes}}",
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
            "{glyph: name, layer?: id (a master layer), shapes?: [indices] (default: every path and component), name?: string, masters?: \"matching\" (default) | \"own\"} move the shapes into a new glyph (one whose name starts with an underscore does not export), at their coordinates, and put a component of it at offset zero where the first of them was. Closed paths of the glyph with the same drawing, moved or mirrored, become components of it in the same step (`linked` counts them); `notLinked` lists those that are drawn differently on another layer or locked. The glyph looks the same: automatic alignment is turned off on components it would move, in the new glyph too, which `warnings` says, and where a layer would come out more than 1 unit different all the same, the command is refused with that layer and nothing changes. Without `name`, a glyph whose name starts with _part. and that draws the same is used (`created` false); else the new one is _part. and the glyph's name, with .001, .002… while that is taken. Where the closed paths are the one accent that is missing of those the glyph is composed of, such as acutecomb in eacute, they become that accent: the glyph acutecomb while it is missing, or empty and not locked, one of its variants that draws the same, else a new variant, acutecomb.001. The accent gets the anchors it lacks, and so does the letter below when nothing holds the accent, unless that would move a part of another letter; anchors that are there stay as they are. `warnings` names the other letters that show the new accent where no anchor holds it. Every master and intermediate layer with the same shapes and node types in the same order does the same; one that is built differently, where those indices may be other shapes, stays as it is, the new glyph's layer for it is empty, and it is listed in `skipped`. \"own\", or `matchLayers: false`, changes the named layer alone. Hints move with the paths they point at; those on paths that are linked go. Anchors of the glyph stay. A name that is already a glyph is an error, except that of the empty accent → {name, created: bool, glyph, layer, component: index, components: [indices, the selected shapes first], linked: count, notLinked: [{shapes, reason}], skipped: [{layer, name: that of its master, reason}], warnings: [string], selection: {glyph, layer, shapes}}",
            has_doc,
            component_from_selection
        )
        .targets(&[TargetKind::Layer, TargetKind::Shapes])
        .context(&["canvas"]),
    ]
}

// ── Drawing components as shapes ────────────────────────────────────────────────────────────────

/// What one command may still spend over every layer it decomposes ([`MAX_CALL_NODES`],
/// [`MAX_CALL_SHAPES`], [`MAX_CALL_VISITS`]).
struct CallBudget {
    nodes_left: usize,
    shapes_left: usize,
    visits_left: usize,
    /// A limit of the whole command ran out: decomposing more layers would fail too.
    spent: bool,
}

impl CallBudget {
    fn new() -> Self {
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

/// Turns components into the shapes they draw, within the work limits of one layer and of the
/// command.
struct Expander<'f, 'b> {
    font: &'f Font,
    /// The master of the layer being decomposed.
    master: &'f str,
    /// Descend through nested components (Decompose Glyph) instead of keeping them (Decompose).
    nested: bool,
    nodes_left: usize,
    shapes_left: usize,
    visits_left: usize,
    smart_draws: usize,
    call: &'b mut CallBudget,
    warnings: Vec<String>,
}

impl<'f, 'b> Expander<'f, 'b> {
    fn new(font: &'f Font, master: &'f str, nested: bool, call: &'b mut CallBudget) -> Self {
        Self {
            font,
            master,
            nested,
            nodes_left: MAX_OUTLINE_ELEMENTS,
            shapes_left: MAX_LAYER_SHAPES,
            visits_left: MAX_LAYER_SHAPES,
            smart_draws: smart::MAX_SMART_DRAWS_PER_LAYER,
            call,
            warnings: Vec::new(),
        }
    }

    /// Takes one shape with `nodes` nodes from the layer's budget and the command's.
    fn charge(&mut self, nodes: usize) -> std::result::Result<(), String> {
        self.shapes_left = self.shapes_left.checked_sub(1).ok_or_else(|| format!("the layer would hold more than {MAX_LAYER_SHAPES} shapes"))?;
        self.nodes_left = self.nodes_left.checked_sub(nodes).ok_or_else(|| format!("the layer would hold more than {MAX_OUTLINE_ELEMENTS} nodes"))?;
        let call = &mut *self.call;
        take(&mut call.shapes_left, &mut call.spent, 1, "shapes", MAX_CALL_SHAPES)?;
        take(&mut call.nodes_left, &mut call.spent, nodes, "nodes", MAX_CALL_NODES)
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
    /// `depth` is 1 for a component of the layer being decomposed.
    fn component(&mut self, c: &Component, layer: &Layer, depth: usize, out: &mut Vec<Shape>) -> std::result::Result<(), String> {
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
        let from = base_layer(font, base, layer, c).ok_or_else(|| format!("glyph `{}` has no layer for master `{}`", c.glyph, layer.master))?;
        let cornered = match glyphcraft_model::attach::fit_layer(font, from) {
            Ok(Some(fit)) => {
                for f in fit.failed {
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
    /// one.
    fn place(
        &mut self,
        shape: &Shape,
        within: Option<&Component>,
        context: &Layer,
        depth: usize,
        out: &mut Vec<Shape>,
    ) -> std::result::Result<(), String> {
        let affine = within.map_or(Affine::IDENTITY, Component::affine);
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
                if (affine.determinant() < 0.0) != within.is_some_and(Component::is_reversed) {
                    path.reverse();
                }
                out.push(Shape::Path(path));
            }
            Shape::Component(inner) => {
                let mut inner = inner.clone();
                if affine != Affine::IDENTITY {
                    inner.transform = Transform::Matrix((affine * inner.affine()).as_coeffs());
                }
                if let Some(outer) = within {
                    inner.reverse_within(outer);
                }
                if self.nested {
                    self.component(&inner, context, depth + 1, out)?;
                } else {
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
}

/// Decomposes the components of `layer` at `which` (every component when `None`).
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
    Ok(Decomposed { shapes, map, added, components, warnings: ex.warnings })
}

/// `shapes` (one side of `layer`) with every component of a glyph `doomed` accepts decomposed,
/// including those that decomposing brings in from nested glyphs; other components are kept,
/// with the transforms combined (glyph.removeGlyph with `components: "decompose"`).
pub(crate) fn decompose_where(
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
/// layer's own anchors, so alone it may pass on others.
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
        for name in &sc.glyphs {
            let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
            if glyph.info.locked {
                if sc.single {
                    return Err(EngineError::Locked(name.clone()));
                }
                out.skip(name, None, LOCKED);
                continue;
            }
            let first_change = changes.len();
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
                if free.is_empty() {
                    if held.is_empty() {
                        out.skip(name, Some(id.as_str()), "the layer has no components");
                    }
                    out.skipped.extend(held.into_iter().map(|i| locked_component(name, id, i)));
                    continue;
                }
                match full_decomposition(font, &data, name, layer, (free, held), &mut call) {
                    Ok(done) => {
                        out.skipped.extend(done.held.into_iter().map(|i| locked_component(name, id, i)));
                        anchors_added += done.anchors_added;
                        warnings.extend(done.warnings);
                        changes.push((name.clone(), done.layer));
                    }
                    Err(reason) if sc.single || call.spent => return Err(p.bad(format!("glyph `{name}` layer `{id}`: {reason}"))),
                    Err(reason) => out.skip(name, Some(id.as_str()), reason),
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
    let mut t = layer_target(&p, ID)?;
    let chosen = match (indices(&p, "components")?, indices(&p, "shapes")?) {
        (Some(_), Some(_)) => return Err(p.bad("give `components` or `shapes`, not both")),
        (a, b) => a.or(b),
    };
    let (added, count, warnings, held) = s.edit("Decompose", |font| {
        let new = {
            let r = t.resolve(font)?;
            crate::check_unlocked(r.glyph)?;
            let layer = r.layer;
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
            let d = decompose_shapes(font, layer, Some(&which), false, &mut CallBudget::new()).map_err(|m| p.bad(m))?;
            let at = |i: usize| d.map.get(i).copied().flatten();
            let held: Vec<Value> = held.into_iter().filter_map(at).map(|i| locked_component(&t.glyph, &layer.id, i)).collect();
            let mut new = layer.clone();
            new.shapes = d.shapes;
            (new, (d.added, d.components, d.warnings, held))
        };
        let (layer, (added, count, warnings, held)) = new;
        t.edit_layer(font, |l| {
            *l = layer;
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

<<<<<<< HEAD
||||||| merged common ancestors
/// `new`, made from `old` (a layer of glyph `glyph`) by fitting corners, with its PostScript hints
/// and TrueType instructions moved to where their nodes went. Fitting keeps the other corners and
/// attachments on their nodes itself, so the session's hint upkeep, which compares whole hint
/// lists, cannot follow them.
fn keep_path_hints(old: &Layer, mut new: Layer, glyph: &str, report: &mut glyphcraft_hinting::RemapReport) -> Layer {
    // Without shapes only the hints that count paths are followed: no corner or attachment.
    let on_paths = |h: &Hint| glyphcraft_hinting::follows_nodes(h, &[]);
    let all = std::mem::take(&mut new.info.hints);
    let mut before = old.clone();
    before.info.hints = all.iter().filter(|h| on_paths(h)).cloned().collect();
    new.info.hints.clone_from(&before.info.hints);
    let Some(mut moved) = remap_layer(&before, &new, glyph, RemapMode::Edit, report) else {
        new.info.hints = all;
        return new;
    };
    let mut moved = std::mem::take(&mut moved.info.hints).into_iter();
    new.info.hints = all.into_iter().filter_map(|h| if on_paths(&h) { moved.next() } else { Some(h) }).collect();
    new
}

=======
/// `new`, made from `old` (a layer of glyph `glyph`) by fitting corners, with its PostScript hints
/// and TrueType instructions moved to where their nodes went. Fitting keeps the other corners and
/// attachments on their nodes itself, so the session's hint upkeep, which leaves a layer with
/// changed hints alone, cannot follow them.
fn keep_path_hints(old: &Layer, mut new: Layer, glyph: &str, report: &mut glyphcraft_hinting::RemapReport) -> Layer {
    // Without shapes only the hints that count paths are followed: no corner or attachment.
    let on_paths = |h: &Hint| glyphcraft_hinting::follows_nodes(h, &[]);
    let all = std::mem::take(&mut new.info.hints);
    let mut before = old.clone();
    before.info.hints = all.iter().filter(|h| on_paths(h)).cloned().collect();
    new.info.hints.clone_from(&before.info.hints);
    let Some(mut moved) = remap_layer(&before, &new, glyph, RemapMode::Edit, report) else {
        new.info.hints = all;
        return new;
    };
    let mut moved = std::mem::take(&mut moved.info.hints).into_iter();
    new.info.hints = all.into_iter().filter_map(|h| if on_paths(&h) { moved.next() } else { Some(h) }).collect();
    new
}

>>>>>>> e40686b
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
<<<<<<< HEAD
    let glyph = p.str("glyph")?;
    let font = s.font()?;
    if font.glyph(glyph).is_none() {
        return Err(p.bad(format!("there is no glyph `{glyph}`")));
    }
    Ok(json!({"name": suggested_part_name(font, glyph)}))
}

/// One master layer split by Component from Selection.
struct Split {
    /// The new glyph's layer: the moved shapes and the hints on them.
    part: Layer,
    /// The original layer with a component in their place.
    rest: Layer,
    /// Hints without node tracking (caps, segments…) that linked moved and kept shapes and were
    /// removed.
    dropped_hints: usize,
}

/// Moves the shapes of `layer` at `picked` (sorted, all present) into a new
/// layer of glyph `name` and puts a component of `name` where the first of them was. Hints on
/// moved shapes only go with them, renumbered for the new layer; the others stay, and the end of the edit keeps them on their
/// nodes.
fn split(layer: &Layer, picked: &BTreeSet<usize>, name: &str, upkeep: &mut Upkeep) -> Split {
    let first = picked.first().copied().unwrap_or(0);
    let mut part = Layer::new(layer.master.as_str(), layer.width);
    let mut rest = layer.clone();
    rest.shapes = Vec::with_capacity(layer.shapes.len().saturating_sub(picked.len()).saturating_add(1));
    for (i, shape) in layer.shapes.iter().enumerate() {
        if i == first {
            rest.shapes.push(Shape::Component(Component::new(name, 0.0, 0.0)).anew());
        }
        if picked.contains(&i) {
            part.shapes.push(shape.clone());
        } else {
            rest.shapes.push(shape.clone());
        }
    }
    let mut dropped_hints = 0;
    if !layer.info.hints.is_empty() {
        let len = layer.shapes.len();
        let (mut stay, mut go) = (Vec::new(), Vec::new());
        for h in layer.info.hints.iter() {
            let refs = hint_shapes_on(h, &layer.shapes);
            if refs.iter().all(|i| *i >= len || !picked.contains(i)) {
                stay.push(h.clone());
            } else if refs.iter().all(|i| picked.contains(i)) {
                go.push(h.clone());
            } else if glyphcraft_hinting::follows_nodes(h, &layer.shapes) {
                // Kept on its nodes on the kept shapes; what sits on moved ones is unlinked or reported.
                stay.push(h.clone());
            } else {
                dropped_hints += 1;
            }
        }
        rest.info.hints = stay;
        if !go.is_empty() {
            part.info.hints = go;
            let mut report = RemapReport::default();
            if let Some(renumbered) = remap_layer(layer, &part, name, RemapMode::Edit, &mut report) {
                part = renumbered;
            }
            upkeep.add(name, &part.id, report);
        }
    }
    Split { part, rest, dropped_hints }
}

fn component_from_selection(s: &mut Session, value: &Value) -> Result<Value> {
    const ID: &str = "glyph.componentFromSelection";
    let p = Params::new(ID, value)?;
    let mut t = Targets::parse(&p)?;
    if t.side != LayerSide::Foreground {
        return Err(p.bad("works on the foreground of a layer"));
    }
    if !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `shapes` only"));
    }
    let own = match p.opt_str("masters")? {
        Some("own") => true,
        None | Some("matching") => p.get("matchLayers") == Some(&Value::Bool(false)),
        Some(_) => return Err(p.bad("`masters` must be \"matching\" or \"own\"")),
    };
||||||| merged common ancestors
    let glyph = p.str("glyph")?;
    let font = s.font()?;
    if font.glyph(glyph).is_none() {
        return Err(p.bad(format!("there is no glyph `{glyph}`")));
    }
    Ok(json!({"name": suggested_part_name(font, glyph)}))
}

/// One master layer split by Component from Selection.
struct Split {
    /// The new glyph's layer: the moved shapes and the hints on them.
    part: Layer,
    /// The original layer with a component in their place.
    rest: Layer,
    /// Hints without node tracking (caps, segments…) that linked moved and kept shapes and were
    /// removed.
    dropped_hints: usize,
}

/// Moves the shapes of `layer` (of glyph `glyph`) at `picked` (sorted, all present) into a new
/// layer of glyph `name` and puts a component of `name` where the first of them was. Hints on
/// moved shapes only go with them; the others stay, kept on their nodes ([`renumber_hints`]): a
/// PostScript end on a moved path becomes a number, a TrueType instruction or corner component on
/// one is removed and reported in `done`. The original layer is added to `done`, so the session's
/// hint upkeep leaves it alone.
fn split(layer: &Layer, picked: &BTreeSet<usize>, name: &str, glyph: &str, done: &mut Renumbered) -> Split {
    let first = picked.first().copied().unwrap_or(0);
    let mut part = Layer::new(layer.master.as_str(), layer.width);
    let mut rest = layer.clone();
    rest.shapes = Vec::with_capacity(layer.shapes.len().saturating_sub(picked.len()).saturating_add(1));
    let mut moved: Vec<Option<usize>> = vec![None; layer.shapes.len()];
    let mut kept: Vec<Option<usize>> = vec![None; layer.shapes.len()];
    for (i, shape) in layer.shapes.iter().enumerate() {
        if i == first {
            rest.shapes.push(Shape::Component(Component::new(name, 0.0, 0.0)));
        }
        if picked.contains(&i) {
            if let Some(slot) = moved.get_mut(i) {
                *slot = Some(part.shapes.len());
            }
            part.shapes.push(shape.clone());
        } else {
            if let Some(slot) = kept.get_mut(i) {
                *slot = Some(rest.shapes.len());
            }
            rest.shapes.push(shape.clone());
        }
    }
    let mut dropped_hints = 0;
    if !layer.info.hints.is_empty() {
        let len = layer.shapes.len();
        let (mut stay, mut go) = (Vec::new(), Vec::new());
        let in_map = |map: &[Option<usize>], i: usize| map.get(i).is_some_and(Option::is_some);
        for h in layer.info.hints.iter() {
            let refs = hint_shapes_on(h, &layer.shapes);
            if refs.iter().all(|&i| i >= len || in_map(kept.as_slice(), i)) {
                stay.push(h.clone());
            } else if refs.iter().all(|&i| in_map(moved.as_slice(), i)) {
                go.push(h.clone());
            } else if glyphcraft_hinting::follows_nodes(h, &layer.shapes) {
                // Kept on its nodes on the kept shapes; what sits on moved ones is unlinked or reported.
                stay.push(h.clone());
            } else {
                dropped_hints += 1;
            }
        }
        // `renumber_hints` reads the hints from the layer before the edit and from the new one.
        let with_hints = |hints: &[Hint]| {
            let mut l = layer.clone();
            l.info.hints = hints.to_vec();
            l
        };
        // A reference past the old shapes pointed at nothing before and is left as it is.
        rest.info.hints = stay.clone();
        renumber_hints(&with_hints(&stay), &mut rest, LayerSide::Foreground, glyph, &|i| kept.get(i).map_or(Some(i), |m| *m), &mut done.report);
        done.insert(glyph, &layer.id, LayerSide::Foreground);
        if !go.is_empty() {
            part.info.hints = go.clone();
            renumber_hints(&with_hints(&go), &mut part, LayerSide::Foreground, name, &|i| moved.get(i).copied().flatten(), &mut done.report);
        }
    }
    Split { part, rest, dropped_hints }
}

fn component_from_selection(s: &mut Session, value: &Value) -> Result<Value> {
    const ID: &str = "glyph.componentFromSelection";
    let p = Params::new(ID, value)?;
    let mut t = Targets::parse(&p)?;
    if t.side != LayerSide::Foreground {
        return Err(p.bad("works on the foreground of a layer"));
    }
    if !(t.points.is_empty() && t.segments.is_empty() && t.anchors.is_empty() && t.guides.is_empty() && t.annotations.is_empty()) {
        return Err(p.bad("takes `shapes` only"));
    }
    let own = match p.opt_str("masters")? {
        Some("own") => true,
        None | Some("matching") => p.get("matchLayers") == Some(&Value::Bool(false)),
        Some(_) => return Err(p.bad("`masters` must be \"matching\" or \"own\"")),
    };
=======
    let t = Targets::parse(&p)?;
>>>>>>> e40686b
    let data = s.glyph_data()?;
    let font = s.font()?;
    if font.glyph(&t.glyph).is_none() {
        return Err(p.bad(format!("there is no glyph `{}`", t.glyph)));
    }
<<<<<<< HEAD
    let (layer_id, first, skipped, warnings) = s.edit_told("Component from Selection", |font, told| {
        let (layer_id, first, width, part_layers, rewrites, skipped, warnings) = {
            let r = t.resolve(font)?;
            crate::check_unlocked(r.glyph)?;
            let source = r.layer;
            if !source.is_master_layer() {
                return Err(p.bad(format!("layer `{}` is not a master layer: Component from Selection works on master layers", source.id)));
            }
            let picked: BTreeSet<usize> = if t.shapes.is_empty() {
                source.shapes.iter().enumerate().filter(|(_, sh)| matches!(sh, Shape::Path(_) | Shape::Component(_))).map(|(i, _)| i).collect()
            } else {
                t.shapes.iter().copied().collect()
            };
            let Some(&first) = picked.first() else { return Err(p.bad("the layer has no paths or components to move")) };
            for &i in &picked {
                if !matches!(source.shapes.get(i), Some(Shape::Path(_) | Shape::Component(_))) {
                    return Err(p.bad(format!("shape {i} is not a path or a component")));
                }
            }
            let unlike = super::every_master::unlike(font, &t.glyph, &source.id);
            let left = |m: &glyphcraft_model::Master, why: &str| json!({"layer": m.id, "name": font.master_label(m), "reason": why});
            let glyph: &Glyph = r.glyph;
            let (mut part_layers, mut rewrites, mut skipped, mut warnings) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for m in font.masters.iter() {
                let Some(layer) = glyph.layer(&m.id) else {
                    part_layers.push(Layer::new(m.id.as_str(), source.width));
                    skipped.push(left(m, "the glyph has no layer for this master"));
                    continue;
                };
                if own && layer.id != source.id {
                    part_layers.push(Layer::new(m.id.as_str(), layer.width));
                    continue;
                }
                if let Some((_, _, why)) = unlike.iter().find(|(id, _, _)| *id == m.id) {
                    part_layers.push(Layer::new(m.id.as_str(), layer.width));
                    skipped.push(left(m, why));
                    continue;
                }
                let sp = split(layer, &picked, &name, &mut told.upkeep);
                if sp.dropped_hints > 0 {
                    warnings.push(format!("layer `{}`: {} hints linked moved and kept shapes and were removed", m.id, sp.dropped_hints));
                }
                part_layers.push(sp.part);
                rewrites.push(sp.rest);
            }
            (source.id.clone(), first, source.width, part_layers, rewrites, skipped, warnings)
        };
        let index = glyphcraft_model::insertion_index(font, &data, &Glyph::new(name.as_str()));
        font.add_glyph_at(index, &name, Vec::new(), width)?;
        let mut part = font.glyph_mut(&name)?;
        part.layers = part_layers;
        // An underscore name makes a part that does not export (`components.underscoreNameNotExported`).
        part.export = !name.starts_with('_');
        drop(part);
        let mut g = font.glyph_mut(&t.glyph)?;
        for layer in rewrites {
            if let Some(slot) = g.layers.iter_mut().find(|l| l.id == layer.id) {
                *slot = layer;
            }
        }
        Ok((layer_id, first, skipped, warnings))
    })?;
    t.layer = Some(layer_id.clone());
    t.shapes = vec![first];
    Ok(json!({
        "name": name,
        "glyph": t.glyph,
        "layer": layer_id,
        "component": first,
        "skipped": skipped,
        "warnings": warnings,
        "selection": t.to_json(),
    }))
||||||| merged common ancestors
    let (layer_id, first, skipped, warnings, done) = s.edit("Component from Selection", |font| {
        let mut done = Renumbered::default();
        let (layer_id, first, width, part_layers, rewrites, skipped, warnings) = {
            let r = t.resolve(font)?;
            crate::check_unlocked(r.glyph)?;
            let source = r.layer;
            if !source.is_master_layer() {
                return Err(p.bad(format!("layer `{}` is not a master layer: Component from Selection works on master layers", source.id)));
            }
            let picked: BTreeSet<usize> = if t.shapes.is_empty() {
                source.shapes.iter().enumerate().filter(|(_, sh)| matches!(sh, Shape::Path(_) | Shape::Component(_))).map(|(i, _)| i).collect()
            } else {
                t.shapes.iter().copied().collect()
            };
            let Some(&first) = picked.first() else { return Err(p.bad("the layer has no paths or components to move")) };
            for &i in &picked {
                if !matches!(source.shapes.get(i), Some(Shape::Path(_) | Shape::Component(_))) {
                    return Err(p.bad(format!("shape {i} is not a path or a component")));
                }
            }
            let unlike = super::every_master::unlike(font, &t.glyph, &source.id);
            let left = |m: &glyphcraft_model::Master, why: &str| json!({"layer": m.id, "name": font.master_label(m), "reason": why});
            let glyph: &Glyph = r.glyph;
            let (mut part_layers, mut rewrites, mut skipped, mut warnings) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for m in font.masters.iter() {
                let Some(layer) = glyph.layer(&m.id) else {
                    part_layers.push(Layer::new(m.id.as_str(), source.width));
                    skipped.push(left(m, "the glyph has no layer for this master"));
                    continue;
                };
                if own && layer.id != source.id {
                    part_layers.push(Layer::new(m.id.as_str(), layer.width));
                    continue;
                }
                if let Some((_, _, why)) = unlike.iter().find(|(id, _, _)| *id == m.id) {
                    part_layers.push(Layer::new(m.id.as_str(), layer.width));
                    skipped.push(left(m, why));
                    continue;
                }
                let sp = split(layer, &picked, &name, &t.glyph, &mut done);
                if sp.dropped_hints > 0 {
                    warnings.push(format!("layer `{}`: {} hints linked moved and kept shapes and were removed", m.id, sp.dropped_hints));
                }
                part_layers.push(sp.part);
                rewrites.push(sp.rest);
            }
            (source.id.clone(), first, source.width, part_layers, rewrites, skipped, warnings)
        };
        let index = glyphcraft_model::insertion_index(font, &data, &Glyph::new(name.as_str()));
        font.add_glyph_at(index, &name, Vec::new(), width)?;
        let mut part = font.glyph_mut(&name)?;
        part.layers = part_layers;
        // An underscore name makes a part that does not export (`components.underscoreNameNotExported`).
        part.export = !name.starts_with('_');
        drop(part);
        let mut g = font.glyph_mut(&t.glyph)?;
        for layer in rewrites {
            if let Some(slot) = g.layers.iter_mut().find(|l| l.id == layer.id) {
                *slot = layer;
            }
        }
        Ok((layer_id, first, skipped, warnings, done))
    })?;
    s.hints_renumbered(done);
    t.layer = Some(layer_id.clone());
    t.shapes = vec![first];
    Ok(json!({
        "name": name,
        "glyph": t.glyph,
        "layer": layer_id,
        "component": first,
        "skipped": skipped,
        "warnings": warnings,
        "selection": t.to_json(),
    }))
=======
    Ok(json!({"name": suggested_name(font, &data, &t.glyph, t.layer.as_deref(), &t.shapes)}))
>>>>>>> e40686b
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
