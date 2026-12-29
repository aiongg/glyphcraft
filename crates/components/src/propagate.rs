//! Anchor propagation (M6.1): the effective anchors of a glyph's layer, its own anchors plus the
//! anchors its components pass on.
//!
//! Rows: `components.topBottomAnchorsPropagate`, `components.ownAnchorOverridesPropagated`,
//! `components.propagateAnchorsParameter`, `components.ligatureNumberedAnchors`,
//! `components.verticalFlipSwapsTopBottomAnchors`, `transform.mirrorComponentAnchors`,
//! `Propagate Anchors`, `compile.glyphsOutlinePreSteps` (the propagation half).
//!
//! Provenance: this module is written from the reference handbook's description, the behaviour
//! facts in `docs/plans/M6.md` § 2, and the outputs of the reference compilers observed as a
//! black box (§ 5's propagation measure is the specification). It is never written from fontc's
//! or glyphsLib's propagation source, which derive from the reference app's code; neither is read
//! or ported. The rules below were found by running glyphsLib's public `propagate_all_anchors` on
//! fonts built for the purpose and comparing its output with a model of these rules, on random
//! fonts and on every master layer of the corpus.
//!
//! Contract:
//! - [`effective_anchors`] gives a layer's anchors after propagation, in the composite's
//!   coordinates. A layer without components keeps its own anchors as stored; of two anchors of one
//!   name on a layer only the last counts, here and in every rule below.
//! - Order: the order of first insertion into one list, keyed by name. Components are read in
//!   order, then the layer's own anchors; a later anchor of a name replaces the earlier one in
//!   its place, and an anchor removed and added again goes to the end.
//! - Layer choice for a component's base ([`base_read`], shared with alignment): the base's
//!   master layer of the master the component names (`ComponentInfo::master_id`), else the
//!   base's layer with the same id. On an intermediate layer, next the base's intermediate layer
//!   at the same design location (empty coordinates taking their master's value) and with the
//!   same alternate ranges, the rule compile matches intermediate sources by; without one, the
//!   base interpolated at that location from its master and intermediate layers
//!   ([`glyphcraft_model::pinned::LocationSources`]), each layer's effective anchors weighed by
//!   name. A base whose layers cannot be interpolated there, or do not all have the anchors of
//!   the origin's layer, is read at its master layer of the layer's own master, which is also
//!   the choice on a master layer. A base without any of these passes nothing on.
//! - A component of a smart glyph passes on the anchors that the glyph's pole layers propagate
//!   for the master the component names, else the composite layer's master, interpolated at the
//!   component's values ([`glyphcraft_model::smart::interpolate_anchors`]): a pole layer drawn
//!   with components gives what its components pass on, as any layer does. With one pole layer,
//!   or pole layers that cannot be interpolated, the base's layer is read as for any component;
//!   for a whole master, the last case is listed in [`MasterAnchors::smart_fallbacks`]. Each
//!   interpolation is charged to the layer's work budget before it runs, and its result is
//!   reused for components with the same values.
//! - When [`propagate_anchors_enabled`] is false the result is the layer's own anchors.
//! - Errors: a cycle ([`ComponentsError::Cycle`]), nesting past [`MAX_COMPONENT_DEPTH`], more
//!   than [`MAX_LAYER_ANCHORS`] anchors or [`MAX_LAYER_COMPONENTS`] components, a base read at a
//!   location that has layers at more than [`MAX_LOCATION_SOURCES`], a transform that is not
//!   finite, a missing layer of the glyph asked for. A missing base glyph passes nothing
//!   on and is not an error (compile's preflight reports it).
//! - A whole master ([`effective_anchors_for_master`]) never fails for one glyph: a glyph whose
//!   anchors cannot be worked out keeps its own anchors and is listed in
//!   [`MasterAnchors::failed`]. Each layer has its own work budget there, and the master has
//!   [`MAX_MASTER_PROPAGATION_WORK`] for all its layers; past it, the glyphs not yet worked out
//!   keep their own anchors and are listed as failed.
//! - Nesting is measured as the longest chain of components below a layer, wherever the layer
//!   is reached from, and a layer's work budget counts only its own steps (a base's steps go to
//!   the base), so a whole master within [`MAX_MASTER_PROPAGATION_WORK`] gives every glyph the
//!   same result in any glyph order. Past that limit, which glyphs are left out depends on the
//!   order.
//! - Propagated anchors are computed, never stored in the font.
//! - [`AnchorCache`] keeps results across edits. An entry stays valid while the glyph's `Arc`
//!   and the `Arc`s of every glyph it reaches through components are pointer-equal to those it
//!   was computed from; the font has no revision counter, so pointers are the key. A cache belongs to
//!   the glyph database it was made with ([`AnchorCache::reads`]).
//!
//! The rules, for one layer with components (names are compared exactly, case included):
//!
//! | Step | Rule |
//! |---|---|
//! | Mark with own anchors | a glyph of category Mark whose layer has anchors of its own keeps only those (with `*origin` applied) |
//! | `*origin` | a base's `*origin` anchor is subtracted from its other anchors and dropped; the layer's own `*origin` does the same to its own anchors |
//! | anchor attribute | for every component after the first: when the base has `_X` and `X`, where `X` is the attribute up to its first underscore, its `X` takes the attribute's name |
//! | transform | the component's transform is applied, positions rounded to 6 decimals |
//! | flips | see [`flips`]; a horizontal flip swaps `left`/`right` and `exit`/`entry` in the name, a vertical one `top`/`bottom` |
//! | opposite names | a base that is not a Mark and has `_top` (after flips) passes on no `bottom` or `_bottom`; with `_bottom`, no `top` or `_top` |
//! | `exit` | a component with no underscore anchor left (other than a lone `_`), after the first, removes the `exit…` anchors gathered so far unless it has an anchor whose name starts with `exit` |
//! | underscore | only the first component passes on an underscore anchor, only its first one, and none when the layer has underscore anchors of its own |
//! | `entry` | names that start with `entry` (before flips) come only from the first component |
//! | ligatures | in a glyph of subcategory Ligature, each component that counts as bases (see [`base_count`]) numbers its other names: `X_N` becomes `X_(N+k)` and an unnumbered `X` (or `X_text`) becomes `X_(k+1)`, `k` being the bases before it; `_`, `entry` and `exit` names keep theirs |
//! | own anchors | the layer's own anchors replace or join the list; an own `_top` then removes `bottom` and `_bottom`, an own `_bottom` removes `top` and `_top` |
//!
//! [`MAX_COMPONENT_DEPTH`]: crate::MAX_COMPONENT_DEPTH
//! [`MAX_LAYER_ANCHORS`]: crate::MAX_LAYER_ANCHORS
//! [`MAX_LAYER_COMPONENTS`]: crate::MAX_LAYER_COMPONENTS

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_glyphdata::{Category, GlyphData, SubCategory};
use glyphcraft_model::pinned::{LocationError, LocationSources, MAX_LOCATION_SOURCES, intermediate_location, is_outline_layer, is_redirected};
use glyphcraft_model::stroke_scale::is_restroked;
use glyphcraft_model::{Anchor, Axes, Component, Font, FontInfo, Glyph, Layer, Master, Shape, param_flag, smart};

use crate::align::{Kind as AlignKind, in_range, kind_of};
use crate::{ComponentsError, MAX_ANCHOR_NAME_LEN, MAX_COMPONENT_DEPTH, MAX_LAYER_ANCHORS, MAX_LAYER_COMPONENTS};

/// The font custom parameter that turns propagation off when its checkbox is off.
pub const PROPAGATE_ANCHORS_PARAM: &str = "Propagate Anchors";

/// Most anchors handled (read from a base and placed) in one call, nested composites included;
/// for a whole master, by each layer apart from its bases. A layer may hold
/// [`MAX_LAYER_COMPONENTS`] components of bases with [`MAX_LAYER_ANCHORS`] anchors each; this
/// bounds the product.
pub const MAX_PROPAGATION_WORK: usize = 20_000_000;

/// Most anchors handled for a whole master ([`effective_anchors_for_master`]), all its layers
/// together; each layer also keeps its own [`MAX_PROPAGATION_WORK`].
pub const MAX_MASTER_PROPAGATION_WORK: usize = 100_000_000;

/// Where an effective anchor comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum AnchorSource {
    /// Stored on the layer itself.
    Own,
    /// Passed on by the component at shape index `component` (an index into `Layer::shapes`),
    /// whose base glyph is `base`.
    Component { component: usize, base: String },
}

/// One anchor of a layer after propagation, in the composite's coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectiveAnchor {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub source: AnchorSource,
    /// A turned component lies on the way from the glyph that has the anchor of its own.
    pub turned: bool,
}

/// Whether the font propagates anchors: true unless the font's Propagate Anchors parameter is
/// present and off.
pub fn propagate_anchors_enabled(font: &Font) -> bool {
    font.info.params.get(PROPAGATE_ANCHORS_PARAM).and_then(param_flag).unwrap_or(true)
}

/// The effective anchors of `glyph`'s layer `layer` (a layer id; a master layer's id is its
/// master's id). Categories come from the glyphs and the built-in glyph database. See the module
/// doc.
pub fn effective_anchors(font: &Font, glyph: &str, layer: &str) -> Result<Vec<EffectiveAnchor>, ComponentsError> {
    let data = GlyphData::new().ok();
    effective_anchors_with(font, data.as_ref(), glyph, layer)
}

/// [`effective_anchors`] with the glyph database to read categories from (a font's custom glyph
/// data on top of the built-in one); `None` reads only the categories the glyphs store.
pub fn effective_anchors_with(font: &Font, data: Option<&GlyphData>, glyph: &str, layer: &str) -> Result<Vec<EffectiveAnchor>, ComponentsError> {
    let mut run = Run::new(font, data);
    let anchors = run.layer_anchors(glyph, layer)?;
    Ok(anchors.to_vec())
}

/// How far a component's horizontal may lean, as a slope, and still count as not turned: about one degree.
const LEVEL: f64 = 0.02;

/// Whether `comp` is turned by other than half a turn: its horizontal is no longer one. A mirrored, slanted or scaled
/// component is not turned.
fn is_turned(comp: &Component) -> bool {
    let [a, b, ..] = matrix(comp);
    b.abs() > LEVEL * a.abs()
}

/// [`effective_anchors_with`] without the anchors a turned component moved to the side: a `top` drawn above a shape does
/// not lie above it any more once the shape is turned by a quarter. One turned by half, or mirrored, is renamed by the
/// flips and stays. An anchor of a glyph's own stays, however its outline came to be.
pub fn upright_anchors(font: &Font, data: Option<&GlyphData>, glyph: &str, layer: &str) -> Result<Vec<EffectiveAnchor>, ComponentsError> {
    let mut all = effective_anchors_with(font, data, glyph, layer)?;
    all.retain(|a| !a.turned);
    Ok(all)
}

/// The effective anchors of every glyph's master layer of `master`, computed in dependency order
/// so each base is worked out once. For compile and for whole-font checks. Glyphs without a layer
/// for `master` are left out. Fails only when there is no such master.
pub fn effective_anchors_for_master(font: &Font, master: &str) -> Result<MasterAnchors, ComponentsError> {
    let data = GlyphData::new().ok();
    effective_anchors_for_master_with(font, data.as_ref(), master)
}

/// [`effective_anchors_for_master`] with the glyph database to read categories from.
pub fn effective_anchors_for_master_with(font: &Font, data: Option<&GlyphData>, master: &str) -> Result<MasterAnchors, ComponentsError> {
    master_anchors(font, data, master, MAX_MASTER_PROPAGATION_WORK)
}

/// [`effective_anchors_for_master_with`] with `limit` steps for the whole master.
pub(crate) fn master_anchors(font: &Font, data: Option<&GlyphData>, master: &str, limit: usize) -> Result<MasterAnchors, ComponentsError> {
    font.master(master)?;
    let mut run = Run::new(font, data);
    run.whole_master = true;
    run.master_limit = limit;
    let mut anchors = HashMap::with_capacity(font.glyphs.len());
    for g in font.glyphs.iter() {
        let Some(layer) = g.layer(master) else { continue };
        let list = match run.anchors_of(g, layer, 0) {
            Ok((list, _)) => list.to_vec(),
            Err(e) => {
                // The glyph found too deep depends on which glyphs were worked out first; the
                // glyph asked for does not.
                let e = match e {
                    ComponentsError::TooDeep { limit, .. } => ComponentsError::TooDeep { glyph: g.name.clone(), limit },
                    e => e,
                };
                run.failed.push((g.name.clone(), e));
                own_anchors(layer)
            }
        };
        anchors.insert(g.name.clone(), list);
    }
    Ok(MasterAnchors { anchors, failed: run.failed, smart_fallbacks: run.smart_fallbacks })
}

/// The effective anchors of the layers `wanted` (glyph, layer id), worked out together so each
/// base is read once, within the limits of a whole master. A layer whose anchors cannot be worked
/// out keeps its own.
pub fn effective_anchors_of_layers(font: &Font, data: Option<&GlyphData>, wanted: &[(&str, &str)]) -> LayerAnchors {
    let mut run = Run::new(font, data);
    run.whole_master = true;
    let mut anchors = Vec::with_capacity(wanted.len());
    for &(glyph, layer) in wanted {
        anchors.push(match run.layer_anchors(glyph, layer) {
            Ok(list) => list.to_vec(),
            Err(e) => {
                run.failed.push((glyph.to_string(), e));
                font.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == layer)).map(own_anchors).unwrap_or_default()
            }
        });
    }
    LayerAnchors { anchors, failed: run.failed }
}

/// Whether a layer of `glyph` has a smart component, one that is drawn from another layer than its own master's, or one whose
/// strokes keep their thickness. Such a component needs the layers of its base glyph, and a font at one location has only one
/// of each glyph.
pub fn needs_layers(font: &Font, glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| l.shapes.iter().any(|s| shape_needs_layers(font, l, s)))
}

fn shape_needs_layers(font: &Font, layer: &Layer, shape: &Shape) -> bool {
    let Shape::Component(c) = shape else { return false };
    font.glyph(&c.glyph).is_some_and(|base| !base.info.parts.is_empty()) || is_redirected(font, c, layer) || is_restroked(font, c)
}

/// The layer of its base glyph a component is drawn from.
#[derive(PartialEq)]
enum DrawnFrom<'a> {
    /// The one at the place of the component's own layer, an intermediate one.
    Place,
    Layer(&'a str),
    Location(BTreeMap<String, f64>),
}

/// What a component is to [`pass_part_anchors`].
#[derive(PartialEq)]
struct Part<'a> {
    base: &'a str,
    /// Whether it is drawn from the pole layers of its glyph, as paths alone. A smart component that cannot be drawn is
    /// one like any other, and components among what it draws stay and are read at the location.
    smart: bool,
    from: DrawnFrom<'a>,
}

/// The components of `layer` by their index among its shapes. Each smart component drawn takes from `draws_left`.
fn parts_of<'a>(font: &'a Font, layer: &'a Layer, draws_left: &mut usize) -> BTreeMap<usize, Part<'a>> {
    let components = layer.shapes.iter().enumerate().filter_map(|(i, s)| if let Shape::Component(c) = s { Some((i, c)) } else { None });
    // As many as the drawing of one layer may take.
    let draws = (*draws_left).min(smart::MAX_SMART_DRAWS_PER_LAYER);
    let mut left = draws;
    let mut part = |c: &'a Component| {
        let base = font.glyph(&c.glyph);
        let from = if let Some(at) = c.location() {
            DrawnFrom::Location(at)
        } else if let Some(pinned) = base.and_then(|b| c.pinned_layer(b)) {
            DrawnFrom::Layer(&pinned.id)
        } else if layer.info.attrs.coordinates.is_empty() {
            DrawnFrom::Layer(&layer.master)
        } else {
            DrawnFrom::Place
        };
        let smart = matches!(
            smart::component_shapes(font, c, &layer.master, &mut left),
            Ok(Some(shapes)) if shapes.iter().all(|s| matches!(s, Shape::Path(_)))
        );
        Part { base: &c.glyph, smart, from }
    };
    let parts = components.map(|(i, c)| (i, part(c))).collect();
    *draws_left = draws_left.saturating_sub(draws.saturating_sub(left));
    parts
}

/// The indices of the smart and redirected components of `layers`, and of those drawn as paths for their strokes, when every layer has the same components: of the same
/// glyphs in the same places, and a redirected one drawn from the same layer in all of them. One drawn at a location is
/// not among them unless it is smart: propagation does not read the location.
fn same_parts(font: &Font, layers: &[&Layer], draws_left: &mut usize) -> Option<HashSet<usize>> {
    let (first, others) = layers.split_first()?;
    let shapes = layers.iter().flat_map(|l| l.shapes.iter().enumerate().map(move |(i, s)| (i, *l, s)));
    let redirected: HashSet<usize> =
        shapes.filter(|(_, l, s)| matches!(s, Shape::Component(c) if is_redirected(font, c, l))).map(|(i, ..)| i).collect();
    let wanted = parts_of(font, first, draws_left);
    let same = |(i, a): (&usize, &Part), (j, b): (&usize, &Part)| {
        i == j && a.base == b.base && a.smart == b.smart && (!redirected.contains(i) || a.from == b.from)
    };
    let all_same =
        others.iter().map(|l| parts_of(font, l, draws_left)).all(|p| p.len() == wanted.len() && wanted.iter().zip(&p).all(|(a, b)| same(a, b)));
    let from_a_layer = |i: &usize, p: &Part| redirected.contains(i) && !matches!(p.from, DrawnFrom::Location(_));
    let as_paths = |i: &usize| layers.iter().any(|l| matches!(l.shapes.get(*i), Some(Shape::Component(c)) if is_restroked(font, c)));
    all_same.then(|| wanted.iter().filter(|(i, p)| p.smart || from_a_layer(i, p) || as_paths(i)).map(|(i, _)| *i).collect())
}

/// Writes into the glyphs `hosts` of `to` the anchors that smart components, components drawn from another layer and those
/// drawn as paths for their strokes pass on to them in `font`, for a font that is interpolated: at one location such a component has the one layer its base
/// glyph has there, and passes on that one's anchors. The other components pass theirs on at the location, where their
/// base glyphs can have drawings of their own.
///
/// Only the layers the glyph is made from count, not its backups. A glyph is left as it is unless all of them have the
/// same components ([`same_parts`]): the layers for a range are interpolated by themselves, and an anchor written for a
/// part only they have would stand in the masters too.
///
/// A stored anchor goes before one passed on, so nothing is written where that would take another anchor away: an anchor
/// that not every layer has from the same component or as its own, `_top` and its like in a glyph that is no mark, and in
/// a mark unless it covers all that is passed on, because a mark with anchors of its own takes none from its components.
/// Nor is anything written where only some layers have an origin anchor, which the glyph then lacks at the location.
pub fn pass_part_anchors(font: &Font, data: Option<&GlyphData>, to: &mut Font, hosts: &[String]) {
    let mut run = Run::new(font, data);
    run.whole_master = true;
    let mut draws_left = smart::MAX_SMART_DRAWS;
    for host in hosts.iter().filter_map(|name| font.glyph(name)) {
        let layers: Vec<&Layer> = host.layers.iter().filter(|l| l.is_source_layer()).collect();
        let Some(parts) = same_parts(font, &layers, &mut draws_left).filter(|p| !p.is_empty()) else { continue };
        let Ok(lists) = layers.iter().map(|l| run.layer_anchors(&host.name, &l.id)).collect::<Result<Vec<_>, _>>() else { continue };
        let origins = layers.iter().filter(|l| l.anchors.iter().any(|a| a.name == "*origin")).count();
        if origins != 0 && origins != layers.len() {
            continue;
        }
        let mark = run.kind(host).mark;
        // How many layers have each name, and the component that passes it on in one of them.
        let mut found: HashMap<&str, (usize, Option<usize>)> = HashMap::new();
        for a in lists.iter().flat_map(|list| list.iter()) {
            let from = if let AnchorSource::Component { component, .. } = &a.source { Some(*component) } else { None };
            let (count, part) = found.entry(a.name.as_str()).or_insert((0, from));
            // A name that comes from two components is never complete.
            let differs = matches!((*part, from), (Some(a), Some(b)) if a != b);
            *count = if differs { usize::MAX } else { count.saturating_add(1) };
            *part = part.or(from);
        }
        let written = |name: &str, count: usize, part: Option<usize>| {
            count == lists.len() && part.is_some_and(|i| parts.contains(&i)) && (mark || !name.starts_with('_'))
        };
        let names: HashSet<&str> = found.iter().filter(|(name, (count, part))| written(name, *count, *part)).map(|(name, _)| *name).collect();
        let left_out = |a: &EffectiveAnchor| a.source != AnchorSource::Own && !names.contains(a.name.as_str());
        if names.is_empty() || (mark && lists.iter().any(|list| list.iter().any(left_out))) {
            continue;
        }
        let Ok(mut glyph) = to.glyph_mut(&host.name) else { continue };
        for (layer, list) in layers.iter().zip(&lists) {
            let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == layer.id) else { continue };
            // Stored anchors are read from the glyph's origin anchor.
            let (ox, oy) = layer.anchors.iter().rfind(|a| a.name == "*origin").map_or((0.0, 0.0), |a| (a.x, a.y));
            // Of two anchors of one name the last counts.
            let own: HashMap<String, usize> = layer.anchors.iter().enumerate().map(|(i, a)| (a.name.clone(), i)).collect();
            let mut more = Vec::new();
            for a in list.iter().filter(|a| names.contains(a.name.as_str())) {
                let (x, y) = (a.x + ox, a.y + oy);
                match own.get(a.name.as_str()).and_then(|i| layer.anchors.get_mut(*i)) {
                    Some(own) => (own.x, own.y) = (x, y),
                    None => more.push(Anchor::new(a.name.clone(), x, y)),
                }
            }
            layer.anchors.extend(more);
        }
    }
}

/// What [`effective_anchors_of_layers`] works out.
#[derive(Debug, Default, PartialEq)]
pub struct LayerAnchors {
    /// The effective anchors of each layer asked for, in order.
    pub anchors: Vec<Vec<EffectiveAnchor>>,
    /// The glyphs with a layer whose anchors could not be worked out, with the reason.
    pub failed: Vec<(String, ComponentsError)>,
}

/// What [`effective_anchors_for_master`] works out for one master.
#[derive(Debug, Default, PartialEq)]
pub struct MasterAnchors {
    /// The effective anchors by glyph name.
    pub anchors: HashMap<String, Vec<EffectiveAnchor>>,
    /// The glyphs whose anchors could not be worked out, with the reason. Each keeps its own
    /// anchors, and composites using it take those.
    pub failed: Vec<(String, ComponentsError)>,
    /// Glyphs with a smart component whose pole layers could not be interpolated, with the
    /// reason; the component passes on its base layer's anchors instead.
    pub smart_fallbacks: Vec<(String, String)>,
}

/// One cached result and what it was computed from.
#[derive(Clone, Debug)]
struct CacheEntry {
    /// Every glyph name the result read, with the glyph it found (`None`: missing then).
    glyphs: Vec<(String, Option<Arc<Glyph>>)>,
    info: Arc<FontInfo>,
    /// Intermediate layers read their bases by location, which the axes and masters decide.
    axes: Axes,
    masters: Arc<Vec<Master>>,
    anchors: Arc<[EffectiveAnchor]>,
}

impl CacheEntry {
    fn is_current(&self, font: &Font) -> bool {
        Arc::ptr_eq(&self.info, &font.info)
            && self.axes.shares(&font.axes)
            && Arc::ptr_eq(&self.masters, &font.masters)
            && self.glyphs.iter().all(|(name, seen)| match (seen, font.glyphs.get(name)) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            })
    }
}

/// A cache of [`effective_anchors_with`] results for one glyph database. See the module doc for when an entry is valid.
#[derive(Clone, Debug)]
pub struct AnchorCache {
    data: GlyphData,
    /// Keyed by (glyph, layer id).
    entries: HashMap<(String, String), CacheEntry>,
    /// What each glyph is to alignment, with the category and code points it was worked out from.
    kinds: HashMap<String, (Option<String>, Vec<u32>, AlignKind)>,
}

impl AnchorCache {
    /// An empty cache that reads categories from `data`: the glyph data of the document the fonts are of.
    pub fn new(data: &GlyphData) -> Self {
        Self { data: data.clone(), entries: HashMap::new(), kinds: HashMap::new() }
    }

    /// The glyph data it reads.
    pub fn data(&self) -> &GlyphData {
        &self.data
    }

    /// What the glyph called `name` is to alignment.
    pub(crate) fn kind(&mut self, font: &Font, name: &str) -> AlignKind {
        let glyph = font.glyph(name);
        let category = glyph.and_then(|g| g.info.category.as_deref());
        let unicodes = glyph.map_or(&[][..], |g| g.unicodes.as_slice());
        if let Some((stored, codes, kind)) = self.kinds.get(name)
            && stored.as_deref() == category
            && codes == unicodes
        {
            return *kind;
        }
        let kind = kind_of(font, &self.data, name);
        self.kinds.insert(name.to_string(), (category.map(str::to_string), unicodes.to_vec(), kind));
        kind
    }

    /// Whether the results are what `data` gives.
    pub fn reads(&self, data: &GlyphData) -> bool {
        self.data.is_same(data)
    }

    /// [`effective_anchors_with`], from the cache when the entry is still valid.
    pub fn get(&mut self, font: &Font, glyph: &str, layer: &str) -> Result<Arc<[EffectiveAnchor]>, ComponentsError> {
        let key = (glyph.to_string(), layer.to_string());
        if let Some(entry) = self.entries.get(&key)
            && entry.is_current(font)
        {
            return Ok(entry.anchors.clone());
        }
        let mut run = Run::new(font, Some(&self.data));
        run.reached = Some(HashMap::new());
        let anchors = run.layer_anchors(glyph, layer)?;
        let glyphs = run.reached.take().map(|m| m.into_iter().collect()).unwrap_or_default();
        self.entries.insert(
            key,
            CacheEntry { glyphs, info: font.info.clone(), axes: font.axes.clone(), masters: font.masters.clone(), anchors: anchors.clone() },
        );
        Ok(anchors)
    }

    /// Drops the entries `font` no longer matches.
    pub fn retain_current(&mut self, font: &Font) {
        self.entries.retain(|_, entry| entry.is_current(font));
    }

    /// How many results are kept.
    pub fn len(&self) -> usize {
        self.entries.len().max(self.kinds.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// What propagation needs to know about a glyph's classification.
#[derive(Clone, Copy, Debug, Default)]
struct Kind {
    mark: bool,
    ligature: bool,
}

/// A layer's effective anchors and its height: the longest chain of components followed below
/// the layer.
type Worked = (Arc<[EffectiveAnchor]>, usize);

/// A smart component's interpolation: its base glyph, master and values (property, value bits),
/// sorted by property, the first value of each property only.
type SmartKey = (String, String, Vec<(String, u64)>);
/// What a smart component passes on: `None` when its base's layer is read as for any component.
type SmartResult = Result<Option<Arc<[EffectiveAnchor]>>, String>;

/// One propagation computation: memoised results per (glyph, layer id).
struct Run<'a> {
    font: &'a Font,
    data: Option<&'a GlyphData>,
    enabled: bool,
    memo: HashMap<(String, String), Worked>,
    counts: HashMap<(String, String), (i64, usize)>,
    kinds: HashMap<String, Kind>,
    /// Glyphs whose layers are being worked out, outermost first (cycle detection).
    chain: Vec<String>,
    work: usize,
    /// When set, every glyph name looked up, with what was found (for [`AnchorCache`]).
    reached: Option<HashMap<String, Option<Arc<Glyph>>>>,
    /// A whole-master run: each layer has its own work budget, and a layer that fails keeps its
    /// own anchors and is listed in `failed`.
    whole_master: bool,
    failed: Vec<(String, ComponentsError)>,
    /// A whole-master run's steps so far, all layers together, and their limit.
    master_work: usize,
    master_limit: usize,
    /// Smart-component interpolations already made.
    smart: HashMap<SmartKey, SmartResult>,
    smart_fallbacks: Vec<(String, String)>,
}

/// An anchor on its way through one component: its name now, its position, its name before the
/// flips (after the anchor attribute) and its name without the attribute, after the flips.
struct Moving {
    name: String,
    x: f64,
    y: f64,
    before_flip: String,
    plain: String,
    turned: bool,
}

/// The anchors a smart component passes on, and the height of its pole layers.
type SmartAnchors = (Option<Arc<[EffectiveAnchor]>>, usize);

impl<'a> Run<'a> {
    fn new(font: &'a Font, data: Option<&'a GlyphData>) -> Self {
        Run {
            font,
            data,
            enabled: propagate_anchors_enabled(font),
            memo: HashMap::new(),
            counts: HashMap::new(),
            kinds: HashMap::new(),
            chain: Vec::new(),
            work: 0,
            reached: None,
            whole_master: false,
            failed: Vec::new(),
            master_work: 0,
            master_limit: MAX_MASTER_PROPAGATION_WORK,
            smart: HashMap::new(),
            smart_fallbacks: Vec::new(),
        }
    }

    fn glyph(&mut self, name: &str) -> Option<&'a Arc<Glyph>> {
        let found = self.font.glyphs.get(name);
        if let Some(reached) = &mut self.reached {
            reached.entry(name.to_string()).or_insert_with(|| found.cloned());
        }
        found
    }

    fn charge(&mut self, n: usize) -> Result<(), ComponentsError> {
        self.work = self.work.saturating_add(n);
        if self.work > MAX_PROPAGATION_WORK {
            return Err(ComponentsError::LimitExceeded { what: "anchor propagation steps", limit: MAX_PROPAGATION_WORK });
        }
        if self.whole_master {
            self.master_work = self.master_work.saturating_add(n);
            if self.master_work > self.master_limit {
                return Err(ComponentsError::LimitExceeded { what: "anchor propagation steps on one master", limit: self.master_limit });
            }
        }
        Ok(())
    }

    /// The top-level request: the layer with id `layer` of `glyph`.
    fn layer_anchors(&mut self, glyph: &str, layer: &str) -> Result<Arc<[EffectiveAnchor]>, ComponentsError> {
        let g = self.glyph(glyph).ok_or_else(|| ComponentsError::MissingGlyph(glyph.to_string()))?;
        let l = g
            .layers
            .iter()
            .find(|l| l.id == layer)
            .ok_or_else(|| ComponentsError::MissingLayer { glyph: glyph.to_string(), layer: layer.to_string() })?;
        self.anchors_of(g, l, 0).map(|(anchors, _)| anchors)
    }

    fn kind(&mut self, g: &Glyph) -> Kind {
        if let Some(k) = self.kinds.get(&g.name) {
            return *k;
        }
        let stored_cat = g.info.category.as_deref();
        let stored_sub = g.info.sub_category.as_deref();
        let looked_up = if stored_cat.is_none() || stored_sub.is_none() { self.data.map(|d| d.lookup(&g.name, &g.unicodes)) } else { None };
        let mark = match stored_cat {
            Some(c) => c == "Mark",
            None => looked_up.as_ref().and_then(|i| i.category.as_ref()).is_some_and(|c| c.value == Category::Mark),
        };
        let ligature = match stored_sub {
            Some(s) => s == "Ligature",
            None => looked_up.as_ref().and_then(|i| i.sub_category.as_ref()).is_some_and(|s| s.value == SubCategory::Ligature),
        };
        let k = Kind { mark, ligature };
        self.kinds.insert(g.name.clone(), k);
        k
    }

    /// The effective anchors of `layer` of `g` and the layer's height, memoised.
    fn anchors_of(&mut self, g: &'a Glyph, layer: &'a Layer, depth: usize) -> Result<Worked, ComponentsError> {
        let key = (g.name.clone(), layer.id.clone());
        if let Some((found, height)) = self.memo.get(&key) {
            if depth.saturating_add(*height) > MAX_COMPONENT_DEPTH {
                return Err(ComponentsError::TooDeep { glyph: g.name.clone(), limit: MAX_COMPONENT_DEPTH });
            }
            return Ok((found.clone(), *height));
        }
        if depth > MAX_COMPONENT_DEPTH {
            return Err(ComponentsError::TooDeep { glyph: g.name.clone(), limit: MAX_COMPONENT_DEPTH });
        }
        if let Some(start) = self.chain.iter().position(|n| *n == g.name) {
            return Err(ComponentsError::Cycle(self.chain.get(start..).map(<[String]>::to_vec).unwrap_or_default()));
        }
        self.chain.push(g.name.clone());
        let outer_work = if self.whole_master { std::mem::take(&mut self.work) } else { self.work };
        let result = self.compute(g, layer, depth);
        if self.whole_master {
            self.work = outer_work;
        }
        self.chain.pop();
        let (anchors, height): Worked = match result {
            Ok((list, height)) => (list.into(), height),
            // A cycle and nesting too deep depend on where the layer is reached from, so they
            // fail the glyph asked for; every other failure belongs to this layer, which then
            // reads no base.
            Err(e) if self.whole_master && !matches!(e, ComponentsError::Cycle(_) | ComponentsError::TooDeep { .. }) => {
                self.failed.push((g.name.clone(), e));
                (own_anchors(layer).into(), 0)
            }
            Err(e) => return Err(e),
        };
        self.memo.insert(key, (anchors.clone(), height));
        Ok((anchors, height))
    }

    /// The layer's effective anchors and its height.
    fn compute(&mut self, g: &'a Glyph, layer: &'a Layer, depth: usize) -> Result<(Vec<EffectiveAnchor>, usize), ComponentsError> {
        if layer.anchors.len() > MAX_LAYER_ANCHORS {
            return Err(ComponentsError::LimitExceeded { what: "anchors on one layer", limit: MAX_LAYER_ANCHORS });
        }
        let own = || own_anchors(layer);
        let comps: Vec<(usize, &'a Component)> =
            layer.shapes.iter().enumerate().filter_map(|(i, s)| if let Shape::Component(c) = s { Some((i, c)) } else { None }).collect();
        if comps.len() > MAX_LAYER_COMPONENTS {
            return Err(ComponentsError::LimitExceeded { what: "components on one layer", limit: MAX_LAYER_COMPONENTS });
        }
        if comps.is_empty() || !self.enabled || crate::auto_layer::stops_anchor_inheritance(layer) {
            return Ok((own(), 0));
        }
        self.charge(layer.anchors.len())?;
        let kind = self.kind(g);
        if kind.mark && !layer.anchors.is_empty() {
            return Ok((origin_adjusted(own()), 0));
        }
        let own_under: HashSet<&str> = layer.anchors.iter().map(|a| a.name.as_str()).filter(|n| n.starts_with('_')).collect();
        let mut out = Ordered::default();
        let mut before: i64 = 0;
        let mut height: usize = 0;
        for (i, &(shape, comp)) in comps.iter().enumerate() {
            let Some(base) = self.glyph(&comp.glyph) else { continue };
            let Some(read) = base_read(self.font, base, layer, comp) else { continue };
            let Some(base_layer) = read.layer() else { continue };
            let master = comp.pinned_layer(base).map_or(layer.master.as_str(), |l| l.master.as_str());
            let (smart, poles_height) = self.smart_anchors(&g.name, base, comp, master, depth)?;
            height = height.max(poles_height);
            let located = match (&smart, &read) {
                (None, BaseRead::Located { location, master, .. }) => self.located_anchors(base, location, master, depth)?,
                _ => None,
            };
            let inherited = match (smart, located) {
                (Some(anchors), _) => anchors,
                (None, Some((anchors, below))) => {
                    height = height.max(below);
                    anchors
                }
                (None, None) => {
                    let (anchors, below) = self.anchors_of(base, base_layer, depth + 1)?;
                    height = height.max(below.saturating_add(1));
                    anchors
                }
            };
            self.charge(inherited.len())?;
            let (bases, below) = self.base_count(base, base_layer, depth + 1)?;
            height = height.max(below.saturating_add(1));
            let base_kind = self.kind(base);
            let moved = move_through(&g.name, comp, i, &inherited)?;
            let drop = opposite_names(if base_kind.mark { None } else { Some(base_layer.anchors.as_slice()) }, flips(&matrix(comp)));
            let moved: Vec<Moving> = moved.into_iter().filter(|m| !drop.contains(m.plain.as_str())).collect();
            if i > 0 && !moved.iter().any(|m| is_attaching(&m.name)) && !moved.iter().any(|m| m.before_flip.starts_with("exit")) {
                out.remove_where(|n| n.starts_with("exit"));
            }
            let mut seen_under = false;
            for m in moved {
                let mut name = m.name;
                if name.starts_with('_') {
                    if i != 0 || !own_under.is_empty() || seen_under {
                        continue;
                    }
                    seen_under = true;
                }
                if m.before_flip.starts_with("entry") && i != 0 {
                    continue;
                }
                if kind.ligature && bases > 0 && !name.starts_with('_') && !name.starts_with("entry") && !name.starts_with("exit") {
                    name = ligature_name(&name, before);
                }
                check_name(&name)?;
                let source = AnchorSource::Component { component: shape, base: comp.glyph.clone() };
                out.insert(EffectiveAnchor { name, x: m.x, y: m.y, source, turned: m.turned })?;
            }
            before = before.saturating_add(bases);
        }
        for a in origin_adjusted(own()) {
            out.insert(a)?;
        }
        let own_drop = opposite_names(Some(layer.anchors.as_slice()), (false, false));
        out.remove_where(|n| own_drop.contains(n));
        Ok((out.into_vec(), height))
    }

    /// The anchors a smart component of `glyph` passes on, its base's pole layers' propagated
    /// anchors interpolated at its values, and the height of those layers. `None` when `base` is
    /// not a smart glyph, has one pole layer for `master` or cannot be interpolated; the base's
    /// layer then passes on its anchors as for any component. Fails when a pole layer's own
    /// propagation fails or the work budget runs out.
    fn smart_anchors(&mut self, glyph: &str, base: &'a Glyph, comp: &Component, master: &str, depth: usize) -> Result<SmartAnchors, ComponentsError> {
        if base.info.parts.is_empty() {
            return Ok((None, 0));
        }
        // Read on every use, so the pole layers' nesting counts wherever the component is.
        let poles: Vec<&'a Layer> = smart::pole_layers(base, master).take(smart::MAX_SMART_POLE_LAYERS.saturating_add(1)).collect();
        let mut propagated: Vec<(&'a str, Arc<[EffectiveAnchor]>)> = Vec::new();
        let mut height = 0;
        // With one pole layer, or too many, the interpolation stops before reading anchors.
        if (2..=smart::MAX_SMART_POLE_LAYERS).contains(&poles.len()) {
            for l in poles {
                let (anchors, below) = self.anchors_of(base, l, depth + 1)?;
                height = height.max(below.saturating_add(1));
                propagated.push((l.id.as_str(), anchors));
            }
        }
        // Charged on every use, cached or not, so each layer's budget does not depend on which
        // layer interpolated first.
        let most = propagated.iter().map(|(_, a)| a.len()).max().unwrap_or(0);
        self.charge(smart::anchor_interpolation_cost(base, comp, master, most))?;
        // The interpolation reads the first value of each property.
        let mut values: Vec<(String, u64)> = comp.info.smart_values.iter().map(|v| (v.property.clone(), v.value.to_bits())).collect();
        values.sort_by(|a, b| a.0.cmp(&b.0));
        values.dedup_by(|later, first| later.0 == first.0);
        let key = (base.name.clone(), master.to_string(), values);
        let result = match self.smart.get(&key) {
            Some(r) => r.clone(),
            None => {
                let lists: HashMap<&str, Vec<Anchor>> =
                    propagated.iter().map(|(id, list)| (*id, list.iter().map(|a| Anchor::new(a.name.clone(), a.x, a.y)).collect())).collect();
                // An interpolated anchor is turned when a pole layer had it through a turned part.
                let turned: HashSet<&str> =
                    propagated.iter().flat_map(|(_, list)| list.iter()).filter(|a| a.turned).map(|a| a.name.as_str()).collect();
                let anchor = |a: Anchor| EffectiveAnchor { turned: turned.contains(a.name.as_str()), ..own_anchor(a.name, a.x, a.y) };
                let r: SmartResult = smart::interpolate_anchors(base, comp, master, |l| lists.get(l.id.as_str()).map_or(&[][..], Vec::as_slice))
                    .map(|found| found.map(|list| list.into_iter().map(anchor).collect()));
                self.smart.insert(key, r.clone());
                r
            }
        };
        match result {
            Ok(found) => Ok((found, height)),
            Err(e) => {
                let note = (glyph.to_string(), format!("smart component `{}`: {e}", base.name));
                if self.smart_fallbacks.last() != Some(&note) {
                    self.smart_fallbacks.push(note);
                }
                Ok((None, height))
            }
        }
    }

    /// The anchors `base` passes on at an intermediate layer's `location` (see [`BaseRead`]): the
    /// effective anchors of its sources weighed there, and the height of those layers. `None`
    /// when the sources cannot be interpolated or lack an anchor of the first one.
    fn located_anchors(
        &mut self,
        base: &'a Glyph,
        location: &BTreeMap<String, f64>,
        master: &str,
        depth: usize,
    ) -> Result<Option<Worked>, ComponentsError> {
        let Some(sources) = location_sources(self.font, base, location, master)? else { return Ok(None) };
        let mut lists = Vec::with_capacity(sources.layers.len());
        let mut height = 0;
        for &l in &sources.layers {
            let (anchors, below) = self.anchors_of(base, l, depth + 1)?;
            height = height.max(below.saturating_add(1));
            lists.push(anchors);
        }
        let most = lists.iter().map(|l| l.len()).max().unwrap_or(0);
        self.charge(most.saturating_mul(lists.len()).saturating_mul(2))?;
        Ok(weigh_anchors(&sources, &lists).map(|list| (list.into(), height)))
    }

    /// How many ligature parts `g`'s layer counts as when it is a component of a ligature, and
    /// the height this count reads. See the module doc's table and [`anchor_base_count`].
    fn base_count(&mut self, g: &'a Glyph, layer: &'a Layer, depth: usize) -> Result<(i64, usize), ComponentsError> {
        let key = (g.name.clone(), layer.id.clone());
        if let Some(&(n, height)) = self.counts.get(&key) {
            if depth.saturating_add(height) > MAX_COMPONENT_DEPTH {
                return Err(ComponentsError::TooDeep { glyph: g.name.clone(), limit: MAX_COMPONENT_DEPTH });
            }
            return Ok((n, height));
        }
        if depth > MAX_COMPONENT_DEPTH {
            return Err(ComponentsError::TooDeep { glyph: g.name.clone(), limit: MAX_COMPONENT_DEPTH });
        }
        let kind = self.kind(g);
        let has_components = layer.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
        let counted = if !has_components {
            if kind.mark { (0, 0) } else { (anchor_base_count(&own_anchors(layer), kind.ligature), 0) }
        } else if kind.mark && !layer.anchors.is_empty() {
            (0, 0)
        } else {
            let mut sum: i64 = 0;
            let mut height: usize = 0;
            for s in &layer.shapes {
                let Shape::Component(c) = s else { continue };
                let Some(base) = self.glyph(&c.glyph) else { continue };
                let Some(bl) = base_layer(self.font, base, layer, c) else { continue };
                let (n, below) = self.base_count(base, bl, depth + 1)?;
                sum = sum.saturating_add(n);
                height = height.max(below.saturating_add(1));
            }
            if sum > 0 {
                (sum, height)
            } else {
                let (anchors, own_height) = self.anchors_of(g, layer, depth)?;
                (anchor_base_count(&anchors, kind.ligature), height.max(own_height))
            }
        };
        self.counts.insert(key, counted);
        Ok(counted)
    }
}

/// The anchors `comp` (the `index`-th component of a layer of `glyph`) passes on from its base's
/// effective anchors, in the composite's coordinates, before the rules that depend on the
/// rest of the layer.
fn move_through(glyph: &str, comp: &Component, index: usize, inherited: &[EffectiveAnchor]) -> Result<Vec<Moving>, ComponentsError> {
    let m = matrix(comp);
    if m.iter().any(|v| !v.is_finite()) {
        return Err(ComponentsError::BadPlacement { glyph: glyph.to_string() });
    }
    let (xf, yf) = flips(&m);
    let turned = is_turned(comp);
    let adjusted = origin_adjusted(inherited.to_vec());
    let rename_to = comp.info.anchor.as_deref().filter(|_| index > 0).and_then(|attr| {
        let x = attr.split('_').next().unwrap_or(attr);
        let under = format!("_{x}");
        let has = |n: &str| adjusted.iter().any(|a| a.name == n);
        (has(&under) && has(x)).then(|| (x.to_string(), attr.to_string()))
    });
    let mut out = Vec::with_capacity(adjusted.len());
    for a in adjusted {
        let plain = rename_flipped(&a.name, xf, yf);
        let before_flip = match &rename_to {
            Some((x, attr)) if a.name == *x => attr.clone(),
            _ => a.name,
        };
        let name = rename_flipped(&before_flip, xf, yf);
        let [xx, yx, xy, yy, dx, dy] = m;
        let x = round6(xx * a.x + xy * a.y + dx);
        let y = round6(yx * a.x + yy * a.y + dy);
        if !(x.is_finite() && y.is_finite()) {
            return Err(ComponentsError::BadPlacement { glyph: glyph.to_string() });
        }
        out.push(Moving { name, x, y, before_flip, plain, turned: turned || a.turned });
    }
    Ok(out)
}

/// What a component on a layer reads of its base glyph ([`base_read`]).
#[derive(Clone, Debug)]
pub enum BaseRead<'g> {
    /// One of the base's layers.
    Layer(&'g Layer),
    /// The base interpolated at an intermediate layer's location, which no layer of the base
    /// sits at: `location` holds the layer's coordinates by axis tag, the other axes take the
    /// value of `master` (the layer's master). `fallback` is the base's layer of that master,
    /// read when the interpolation fails and wherever only one layer will do.
    Located { location: BTreeMap<String, f64>, master: String, fallback: Option<&'g Layer> },
}

impl<'g> BaseRead<'g> {
    /// The layer read, or for a location the fallback layer.
    pub fn layer(&self) -> Option<&'g Layer> {
        match self {
            BaseRead::Layer(l) => Some(l),
            BaseRead::Located { fallback, .. } => *fallback,
        }
    }
}

/// What the component `c` on `layer` reads of `base`, for propagation and alignment alike: the
/// layer the component is pinned to ([`Component::pinned_layer`]), else the layer with the same
/// id; for an intermediate `layer`, next the base's intermediate layer at the same location and
/// with the same alternate ranges, else the base at that location; else the master layer of
/// `layer`'s master. `None` when the base has none of these.
pub fn base_read<'g>(font: &Font, base: &'g Glyph, layer: &Layer, c: &Component) -> Option<BaseRead<'g>> {
    if let Some(l) = c.pinned_layer(base).or_else(|| base.layers.iter().find(|l| l.id == layer.id)) {
        return Some(BaseRead::Layer(l));
    }
    let fallback = base.layer(&layer.master);
    let Some(at) = intermediate_location(font, layer) else { return fallback.map(BaseRead::Layer) };
    let rules = &layer.info.attrs.axis_rules;
    let same_place = base.layers.iter().find(|l| {
        !l.is_master_layer()
            && is_outline_layer(l)
            && l.info.attrs.axis_rules == *rules
            && intermediate_location(font, l).is_some_and(|own| own == at)
    });
    if let Some(l) = same_place {
        return Some(BaseRead::Layer(l));
    }
    let location = layer_location(font, layer).unwrap_or_default();
    Some(BaseRead::Located { location, master: layer.master.clone(), fallback })
}

/// The location that the intermediate layer `layer` states, by axis tag; `None` for any other layer. An axis that is not in it
/// takes the value of the layer's master.
pub(crate) fn layer_location(font: &Font, layer: &Layer) -> Option<BTreeMap<String, f64>> {
    intermediate_location(font, layer)?;
    let stated = layer.info.attrs.coordinates.in_order(&font.axes);
    Some(stated.iter().zip(font.axes.iter()).filter_map(|(v, axis)| v.filter(|v| v.is_finite()).map(|v| (axis.tag.clone(), v))).collect())
}

/// The one layer of `base` that the component `c` on `layer` reads ([`base_read`]); for a base
/// read at a location, its master layer of `layer`'s master.
pub fn base_layer<'g>(font: &Font, base: &'g Glyph, layer: &Layer, c: &Component) -> Option<&'g Layer> {
    base_read(font, base, layer, c)?.layer()
}

/// The layers `base` is interpolated from at `location`; `None` when it cannot be interpolated there, where it is read
/// at its master layer. A base with more sources than are read is an error: its master layer is not a stand-in for a
/// drawing that interpolates.
pub(crate) fn location_sources<'g>(
    font: &Font,
    base: &'g Glyph,
    location: &BTreeMap<String, f64>,
    master: &str,
) -> Result<Option<LocationSources<'g>>, ComponentsError> {
    match LocationSources::of(font, base, location, master) {
        Ok(sources) => Ok(Some(sources)),
        Err(LocationError::TooManyLocations { .. }) => {
            Err(ComponentsError::LimitExceeded { what: "locations to interpolate one component's glyph from", limit: MAX_LOCATION_SOURCES })
        }
        Err(LocationError::Unusable(_)) => Ok(None),
    }
}

/// A base glyph's effective anchors and advance width at a location.
pub(crate) type LocatedBase = (Arc<[EffectiveAnchor]>, f64);

/// The effective anchors and the advance width of `base` at an intermediate layer's `location`
/// (see [`BaseRead::Located`]), each source layer's anchors read through `cache`. `None` when the
/// sources cannot be interpolated there or lack an anchor of the first one.
pub(crate) fn located_base(
    cache: &mut AnchorCache,
    font: &Font,
    base: &Glyph,
    location: &BTreeMap<String, f64>,
    master: &str,
) -> Result<Option<LocatedBase>, ComponentsError> {
    let Some(sources) = location_sources(font, base, location, master)? else { return Ok(None) };
    let mut lists = Vec::with_capacity(sources.layers.len());
    for l in &sources.layers {
        lists.push(cache.get(font, &base.name, &l.id)?);
    }
    let widths: Vec<Vec<f64>> = sources.layers.iter().map(|l| vec![l.width]).collect();
    let width = sources.model.interpolate(&sources.at, &widths).ok().and_then(|v| v.first().copied()).filter(|w| in_range(*w));
    Ok(width.zip(weigh_anchors(&sources, &lists)).map(|(w, list)| (list.into(), w)))
}

/// The anchors of the first of `lists` (one effective-anchor list per layer of `sources`), each
/// placed by weighing the anchors of the same name in every list at `sources.at`. `None` when a
/// list lacks one of those names, the sources cannot be interpolated or a position lies beyond
/// the coordinate limit.
pub(crate) fn weigh_anchors(sources: &LocationSources<'_>, lists: &[Arc<[EffectiveAnchor]>]) -> Option<Vec<EffectiveAnchor>> {
    let first = lists.first()?;
    if lists.len() != sources.layers.len() {
        return None;
    }
    let mut rows = Vec::with_capacity(lists.len());
    for list in lists {
        let mut by_name: HashMap<&str, (f64, f64)> = HashMap::with_capacity(list.len());
        for a in list.iter() {
            by_name.entry(a.name.as_str()).or_insert((a.x, a.y));
        }
        let mut row = Vec::with_capacity(first.len().saturating_mul(2));
        for a in first.iter() {
            let &(x, y) = by_name.get(a.name.as_str())?;
            row.extend([x, y]);
        }
        rows.push(row);
    }
    let values = sources.model.interpolate(&sources.at, &rows).ok()?;
    let placed: Vec<EffectiveAnchor> =
        first.iter().zip(values.as_chunks::<2>().0).map(|(a, &[x, y])| EffectiveAnchor { x: round6(x), y: round6(y), ..a.clone() }).collect();
    (placed.len() == first.len() && placed.iter().all(|a| in_range(a.x) && in_range(a.y))).then_some(placed)
}

/// A layer's own anchors. A name that stands twice keeps its first place and its last position, as the mark
/// writer reads it.
fn own_anchors(layer: &Layer) -> Vec<EffectiveAnchor> {
    let mut out: Vec<EffectiveAnchor> = Vec::with_capacity(layer.anchors.len());
    let mut at: HashMap<&str, usize> = HashMap::with_capacity(layer.anchors.len());
    for a in &layer.anchors {
        let anchor = own_anchor(a.name.clone(), a.x, a.y);
        match at.get(a.name.as_str()).and_then(|k| out.get_mut(*k)) {
            Some(slot) => *slot = anchor,
            None => {
                at.insert(a.name.as_str(), out.len());
                out.push(anchor);
            }
        }
    }
    out
}

fn own_anchor(name: String, x: f64, y: f64) -> EffectiveAnchor {
    EffectiveAnchor { name, x, y, source: AnchorSource::Own, turned: false }
}

/// `anchors` with the `*origin` anchor's position subtracted from the others, and that
/// anchor dropped.
fn origin_adjusted(anchors: Vec<EffectiveAnchor>) -> Vec<EffectiveAnchor> {
    let Some((ox, oy)) = anchors.iter().find(|a| a.name == "*origin").map(|a| (a.x, a.y)) else { return anchors };
    anchors
        .into_iter()
        .filter(|a| a.name != "*origin")
        .map(|mut a| {
            a.x -= ox;
            a.y -= oy;
            a
        })
        .collect()
}

/// An underscore anchor in the sense of the `exit` rule: a lone `_` does not count.
fn is_attaching(name: &str) -> bool {
    name.starts_with('_') && name.len() > 1
}

/// The names removed because of `_top` or `_bottom` among `anchors` (renamed by the flips).
fn opposite_names(anchors: Option<&[Anchor]>, (xf, yf): (bool, bool)) -> HashSet<&'static str> {
    let mut drop = HashSet::new();
    let Some(anchors) = anchors else { return drop };
    for a in anchors.iter().filter(|a| a.name.starts_with('_')) {
        match rename_flipped(&a.name, xf, yf).as_str() {
            "_top" => drop.extend(["bottom", "_bottom"]),
            "_bottom" => drop.extend(["top", "_top"]),
            _ => {}
        }
    }
    drop
}

/// The component's transform as `[xx, yx, xy, yy, dx, dy]`, with entries within 1e-12 of 0 set
/// to 0 so that a decomposed 180° rotation reads as the exact matrix a file would store.
fn matrix(comp: &Component) -> [f64; 6] {
    let mut m = comp.affine().as_coeffs();
    for v in m.iter_mut().take(4) {
        if v.abs() < 1e-12 {
            *v = 0.0;
        }
    }
    m
}

/// Whether a transform flips anchors horizontally and vertically, for renaming them.
///
/// The rule reproduces the reference compilers' renaming on every matrix tried: with `θ` the
/// angle of the transformed x axis, the transform is taken apart as `M · R(−θ)`, and an axis is
/// flipped when its diagonal entry there is negative. A transform whose x axis points exactly
/// left (a 180° rotation, a horizontal mirror) swaps both answers.
fn flips(m: &[f64; 6]) -> (bool, bool) {
    let [a, b, c, d, _, _] = *m;
    let t = b.atan2(a);
    let (sin, cos) = t.sin_cos();
    let mut xf = a * cos - c * sin < 0.0;
    let mut yf = b * sin + d * cos < 0.0;
    if b == 0.0 && a < 0.0 {
        xf = !xf;
        yf = !yf;
    }
    (xf, yf)
}

/// `name` as a flipped component passes it on.
fn rename_flipped(name: &str, xf: bool, yf: bool) -> String {
    let mut n = name.to_string();
    if xf {
        if n.contains("left") {
            n = n.replace("left", "right");
        } else if n.contains("right") {
            n = n.replace("right", "left");
        }
        if n.contains("exit") {
            n = n.replace("exit", "entry");
        } else if n.contains("entry") {
            n = n.replace("entry", "exit");
        }
    }
    if yf {
        if n.contains("bottom") {
            n = n.replace("bottom", "top");
        } else if n.contains("top") {
            n = n.replace("top", "bottom");
        }
    }
    n
}

/// Rounds to 6 decimals, as the reference compilers do after a transform.
fn round6(v: f64) -> f64 {
    let r = (v * 1e6).round() / 1e6;
    if r.is_finite() { r } else { v }
}

/// The text before the first underscore and the number after it, when the rest is an integer.
fn split_number(name: &str) -> (&str, Option<i64>) {
    match name.split_once('_') {
        Some((stem, rest)) => (stem, parse_integer(rest)),
        None => (name, None),
    }
}

/// An integer as the reference compilers read one: optional spaces around, an optional sign,
/// ASCII digits with single underscores between them. `None` for anything else, or a number
/// beyond 64 bits.
fn parse_integer(text: &str) -> Option<i64> {
    let t = text.trim();
    let (negative, digits) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return None;
    }
    let mut value: i64 = 0;
    for ch in digits.chars().filter(|c| *c != '_') {
        let d = ch.to_digit(10)?;
        value = value.checked_mul(10)?.checked_add(i64::from(d))?;
    }
    Some(if negative { -value } else { value })
}

/// The name an anchor takes in a ligature when `before` bases come before its component.
fn ligature_name(name: &str, before: i64) -> String {
    match split_number(name) {
        (stem, Some(n)) => format!("{stem}_{}", n.saturating_add(before)),
        (stem, None) => format!("{stem}_{}", before.saturating_add(1)),
    }
}

/// How many ligature parts a layer's anchors say it has, when its components do not say.
///
/// After `*origin`: a ligature counts 1 when it has an anchor and no underscore anchor, else 0.
/// Any other glyph takes the largest of: 1 for each unnumbered name (an `entry…` or `exit…` name
/// counts as unnumbered), unless the layer has underscore anchors or the name starts with `#`;
/// `N` for a name `X_N`, and `N + 1` for `caret…_N`. Underscore names count nothing.
fn anchor_base_count(anchors: &[EffectiveAnchor], ligature: bool) -> i64 {
    let anchors = origin_adjusted(anchors.to_vec());
    let under = anchors.iter().any(|a| a.name.starts_with('_'));
    if ligature {
        return i64::from(!under && anchors.iter().any(|a| !a.name.starts_with('#')));
    }
    let mut count: i64 = 0;
    for a in anchors.iter().filter(|a| !a.name.starts_with('_')) {
        let number = if a.name.starts_with("entry") || a.name.starts_with("exit") { None } else { split_number(&a.name).1 };
        match number {
            None if !under && !a.name.starts_with('#') => count = count.max(1),
            None => {}
            Some(n) if a.name.starts_with("caret") => count = count.max(n.saturating_add(1)),
            Some(n) => count = count.max(n),
        }
    }
    count
}

fn check_name(name: &str) -> Result<(), ComponentsError> {
    if name.len() > MAX_ANCHOR_NAME_LEN {
        return Err(ComponentsError::LimitExceeded { what: "bytes in a propagated anchor name", limit: MAX_ANCHOR_NAME_LEN });
    }
    Ok(())
}

/// Anchors keyed by name in order of first insertion: a later anchor of a name replaces the
/// earlier one in its place; a removed name added again goes to the end.
#[derive(Default)]
struct Ordered {
    items: Vec<Option<EffectiveAnchor>>,
    index: HashMap<String, usize>,
}

impl Ordered {
    fn insert(&mut self, a: EffectiveAnchor) -> Result<(), ComponentsError> {
        if let Some(&i) = self.index.get(&a.name)
            && let Some(slot) = self.items.get_mut(i)
        {
            *slot = Some(a);
            return Ok(());
        }
        if self.index.len() >= MAX_LAYER_ANCHORS {
            return Err(ComponentsError::LimitExceeded { what: "anchors on one layer", limit: MAX_LAYER_ANCHORS });
        }
        self.index.insert(a.name.clone(), self.items.len());
        self.items.push(Some(a));
        Ok(())
    }

    fn remove_where(&mut self, mut pred: impl FnMut(&str) -> bool) {
        let gone: Vec<String> = self.index.keys().filter(|n| pred(n)).cloned().collect();
        for name in gone {
            if let Some(i) = self.index.remove(&name)
                && let Some(slot) = self.items.get_mut(i)
            {
                *slot = None;
            }
        }
    }

    fn into_vec(self) -> Vec<EffectiveAnchor> {
        self.items.into_iter().flatten().collect()
    }
}
