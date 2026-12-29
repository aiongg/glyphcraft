//! Derived metrics of aligned composites, and the re-alignment step the engine runs after each
//! font-changing command (M6.2).
//!
//! Rows: `components.anchoredMarksDoNotAffectSidebearings`, `metricsKey.autoAlignedOffset` (the
//! offset arithmetic), the re-alignment half of `components.liveUpdateFromBaseGlyph`.
//!
//! Contract:
//! - [`derived_metrics`]: an aligned layer's width and sidebearings come from the bases that stand
//!   in the row (advances summed, with the gaps the layer has between them; no kerning is looked up; marks and components
//!   placed by hand do not count), plus the offsets of `=+N` / `=-N` metrics keys ([`parse_offset`]).
//! - [`realign`] is the engine hook. After a font-changing command it takes the font before and
//!   after, and re-aligns the glyphs that changed and every glyph that depends on them, in
//!   dependency order, each layer at most once. It returns the font to keep, pointer-equal to
//!   `new` when nothing moves, so the engine can put it in the same undo step. The font before also says which gaps stay
//!   between the bases of a row ([`align_layer_after`]). An error means the
//!   command fails and the engine rolls back.
//! - Glyphs in a cycle, and the glyphs above one, are skipped, not an error: the editor shows
//!   them as placeholders. A layer whose components nest too deep, whose anchors cannot be read
//!   for a missing glyph or layer, or whose work passes a limit, is skipped the same way and
//!   keeps its stored positions, so one unusual glyph never blocks edits to its bases.
//! - Only the layers that changed are re-aligned, and those with a component that reads
//!   ([`base_read`]) a changed or re-aligned layer of its base: on the same master, pinned to
//!   another (`ComponentInfo::master_id`), or from an intermediate layer, which may read the
//!   base's layers of every master. A component of a smart glyph reads all its layers. Every other
//!   layer keeps its stored positions, also when its glyph gains, loses or reorders layers.
//! - Only a change of something alignment reads moves a part: the fields of a glyph and a layer
//!   that `same_glyph_facts` and `same_layer_facts` name (not a note, a color, a guide or a hint),
//!   the location of a master (the intermediate layers follow, `place`), the italic angle and the grid (the
//!   layers follow whose only component stands above or below the baseline, `leaning_layers`), and the
//!   alignment setting and Propagate Anchors (every layer follows).
//! - Locked glyphs are skipped: a lock keeps the glyph's drawing as it is.
//! - A number alone on its layer that a metrics key or the name of its glyph kept in its place, and that has lost it, gets its
//!   alignment turned off ([`hold_freed_numbers`]): what the change left, such as a width typed over the key, stays.
//! - The dependency order is worked out for the affected glyphs only, from an index of each base
//!   glyph's users. The index of the last glyph tables seen is kept per thread and brought up to
//!   date from the glyphs that differ, so one edit costs a pointer comparison over the glyphs
//!   plus the work on the glyphs that follow it, not a pass over every layer. The anchor results
//!   alignment reads are kept the same way ([`AnchorCache`] checks each one against the font).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use glyphcraft_geom::{BezPath, Shape as _};
use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Alignment, Component, Font, Glyph, GlyphTable, Layer, Master, PerAxis, Shape, Transform};

use crate::ComponentsError;
use crate::align::{Before, align_layer_after, align_layer_cached, alignment_off, find_layer, freed_number, lone_lean, plan_layer_after};
use crate::propagate::{AnchorCache, BaseRead, base_read, propagate_anchors_enabled};

/// The width and sidebearings automatic alignment gives a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DerivedMetrics {
    pub width: f64,
    /// `None` for a layer without outlines.
    pub lsb: Option<f64>,
    pub rsb: Option<f64>,
}

/// The amount of an offset key: `=+18` → `Some(18.0)`, `=-12` → `Some(-12.0)`. `None` for any
/// other text, and for numbers that are not finite.
pub fn parse_offset(key: &str) -> Option<f64> {
    let rest = key.trim().strip_prefix('=')?.trim_start();
    let (sign, number) = match (rest.strip_prefix('+'), rest.strip_prefix('-')) {
        (Some(n), _) => (1.0, n.trim()),
        (_, Some(n)) => (-1.0, n.trim()),
        _ => return None,
    };
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    let value = sign * number.parse::<f64>().ok()?;
    value.is_finite().then_some(value)
}

/// The left and right offsets of `layer`'s metrics keys: the layer's own key for a side, else
/// the glyph's; 0 for a side whose key is missing or not an offset.
pub(crate) fn offsets(glyph: &Glyph, layer: &Layer) -> (f64, f64) {
    let side = |own: &Option<String>, glyph_key: &Option<String>| {
        let key = own.as_deref().filter(|k| !k.trim().is_empty()).or_else(|| glyph_key.as_deref().filter(|k| !k.trim().is_empty()));
        key.and_then(parse_offset).unwrap_or(0.0)
    };
    let (own, shared) = (&layer.info.metrics_keys, &glyph.info.metrics_keys);
    (side(&own.left, &shared.left), side(&own.right, &shared.right))
}

/// Whether a metrics key of `layer`, its own or the glyph's, sets the width or a side: every key but an offset.
pub(crate) fn has_keys(glyph: &Glyph, layer: &Layer) -> bool {
    let (own, shared) = (&layer.info.metrics_keys, &glyph.info.metrics_keys);
    let key = |own: &'_ Option<String>, shared: &'_ Option<String>| {
        let own = own.as_deref().filter(|k| !k.trim().is_empty());
        own.or_else(|| shared.as_deref().filter(|k| !k.trim().is_empty())).map(str::to_string)
    };
    let side = |key: Option<String>| key.is_some_and(|k| parse_offset(&k).is_none());
    key(&own.width, &shared.width).is_some() || side(key(&own.left, &shared.left)) || side(key(&own.right, &shared.right))
}

/// What alignment reads of the parts in the row of one layer.
struct Reached<'a> {
    width: f64,
    /// Where the parts begin and end, and which glyph reaches there; `None` without outlines.
    ends: Option<[(f64, &'a str); 2]>,
}

/// `before` is the font whose gaps stay in the row ([`plan_layer_after`]).
fn reached<'a>(
    before: &Font,
    font: &'a Font,
    data: &GlyphData,
    g: &'a Glyph,
    l: &'a Layer,
) -> Result<Option<(Reached<'a>, Vec<&'a str>)>, ComponentsError> {
    let Some(plan) = plan_layer_after(&mut Before::new(before), font, g, l, &mut AnchorCache::new(data))? else { return Ok(None) };
    let Some(width) = plan.width else { return Ok(None) };
    let mut ends: Option<[(f64, &str); 2]> = None;
    let mut names = Vec::new();
    for part in plan.parts.iter().filter(|p| p.in_row) {
        let Some((base, base_layer)) = &part.source else { continue };
        let Some(base_glyph) = font.glyph(base) else { continue };
        let name = base_glyph.name.as_str();
        names.push(name);
        let smart = match l.shapes.get(part.shape) {
            Some(Shape::Component(c)) if !base_glyph.info.parts.is_empty() => Some(c),
            _ => None,
        };
        let outline = match (smart, &part.located, l.shapes.get(part.shape)) {
            (Some(c), ..) => placed_component_outline(font, g, l, c, part.transform)?,
            (None, Some(location), Some(Shape::Component(c))) => {
                let mut at = c.clone();
                at.set_location(location);
                placed_component_outline(font, g, l, &at, part.transform)?
            }
            _ => {
                let mut outline = layer_outline(font, base_glyph, base_layer)?;
                outline.apply_affine(part.transform.affine());
                outline
            }
        };
        if outline.elements().is_empty() {
            continue;
        }
        let b = outline.bounding_box();
        let [lo, hi] = ends.unwrap_or([(b.x0, name), (b.x1, name)]);
        ends = Some([if b.x0 < lo.0 { (b.x0, name) } else { lo }, if b.x1 > hi.0 { (b.x1, name) } else { hi }]);
    }
    Ok(Some((Reached { width, ends }, names)))
}

/// The derived metrics of `glyph`'s layer `layer`, with the layer's offset keys applied; `None`
/// when the layer's metrics are not derived ([`crate::align::derives_width`]).
pub fn derived_metrics(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Result<Option<DerivedMetrics>, ComponentsError> {
    derived_metrics_since(font, font, data, glyph, layer)
}

/// [`derived_metrics`] of a `font` that a change has not finished with: what alignment gives the layer at the end of it.
/// `before` is the font before the change.
pub fn derived_metrics_since(
    before: &Font,
    font: &Font,
    data: &GlyphData,
    glyph: &str,
    layer: &str,
) -> Result<Option<DerivedMetrics>, ComponentsError> {
    let (g, l) = find_layer(font, glyph, layer)?;
    let Some((Reached { width, ends }, _)) = reached(before, font, data, g, l)? else { return Ok(None) };
    Ok(Some(DerivedMetrics { width, lsb: ends.map(|[lo, _]| lo.0), rsb: ends.map(|[_, hi]| width - hi.0) }))
}

/// The glyphs the left and the right sidebearing of an aligned layer come from: the base parts that reach furthest to
/// each side, or the first base part where none is drawn. `None` when the layer's metrics are not derived.
pub fn side_sources(font: &Font, data: &GlyphData, glyph: &str, layer: &str) -> Result<Option<[String; 2]>, ComponentsError> {
    let (g, l) = find_layer(font, glyph, layer)?;
    let Some((Reached { ends, .. }, names)) = reached(font, font, data, g, l)? else { return Ok(None) };
    let first = names.first();
    let ends = ends.map(|ends| ends.map(|(_, name)| name.to_string()));
    Ok(ends.or_else(|| first.map(|name| [name.to_string(), name.to_string()])))
}

/// The outline the component `c` of `glyph`'s layer `layer` draws with `transform`, resolved as
/// [`Font::outline`] resolves it: a smart component is interpolated at its values.
fn placed_component_outline(font: &Font, glyph: &Glyph, layer: &Layer, c: &Component, transform: Transform) -> Result<BezPath, ComponentsError> {
    let mut placed = c.clone();
    placed.transform = transform;
    let mut lent = Glyph::new(glyph.name.clone());
    let mut copy = Layer::new(layer.master.clone(), layer.width);
    copy.shapes = vec![Shape::Component(placed)];
    lent.layers = vec![copy];
    Ok(font.outline_of(&lent, &layer.master)?)
}

/// The resolved outline of `glyph`'s layer `layer_id`; nested components read their master
/// layers, as [`Font::outline`] does.
fn layer_outline(font: &Font, glyph: &Glyph, layer_id: &str) -> Result<BezPath, ComponentsError> {
    let Some(layer) = glyph.layers.iter().find(|l| l.id == layer_id) else { return Ok(BezPath::new()) };
    if layer.is_master_layer() {
        return Ok(font.outline_of(glyph, layer_id)?);
    }
    // The model resolves master layers only: lend this layer the master's id.
    let mut lent = Glyph::new(glyph.name.clone());
    let mut copy = layer.clone();
    copy.id.clone_from(&layer.master);
    lent.layers = vec![copy];
    Ok(font.outline_of(&lent, &layer.master)?)
}

/// The names of the glyphs whose `Arc` differs between `old` and `new`, those added, and those
/// removed, in `new`'s order then removed ones. Every glyph when a font setting alignment reads changed.
pub fn changed_glyphs(old: &Font, new: &Font) -> Vec<String> {
    if reach(old, new) == Reach::Everything {
        return new.glyphs.iter().map(|g| g.name.clone()).collect();
    }
    differing_glyphs(old, new)
}

/// The composites a change of the font itself, beside its glyphs, can move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Nothing,
    /// The layers at a location between the masters.
    Intermediate,
    Everything,
}

/// Which composites follow what differs between `old` and `new` beside their glyphs: every layer for the alignment
/// setting and Propagate Anchors, the intermediate layers when a master or an axis moves, came or went ([`place`]).
fn reach(old: &Font, new: &Font) -> Reach {
    let settings = !Arc::ptr_eq(&old.info, &new.info)
        && (alignment_off(old) != alignment_off(new) || propagate_anchors_enabled(old) != propagate_anchors_enabled(new));
    if settings {
        return Reach::Everything;
    }
    let places = |f: &Font| f.masters.iter().map(place).map(|(id, at)| (id.to_string(), at.clone())).collect::<BTreeMap<String, PerAxis<f64>>>();
    let masters = !Arc::ptr_eq(&old.masters, &new.masters) && places(old) != places(new);
    let axes = !old.axes.shares(&new.axes) && !old.axes.iter().map(|a| &a.tag).eq(new.axes.iter().map(|a| &a.tag));
    if masters || axes { Reach::Intermediate } else { Reach::Nothing }
}

/// What alignment reads of a master: its id and where it is. Only the parts of an intermediate layer are read by location
/// ([`base_read`]); those of a master layer come from the layers of the same master. The italic angle, a metric or a
/// parameter, has a rule of its own ([`leaning_layers`]). The other metrics, numbers and guides
/// place anchors that have expressions over them ([`crate::expressions`]), and what stands on such an anchor follows
/// because the anchor's glyph changes. The other fields, and the order of the masters, move nothing. A new field is
/// sorted into one of these groups here.
fn place(master: &Master) -> (&str, &PerAxis<f64>) {
    let Master {
        id,
        location,
        metric_values: _,
        number_values: _,
        guides: _,
        name: _,
        icon: _,
        visible: _,
        name_parts: _,
        stem_values: _,
        zones: _,
        properties: _,
        params: _,
        user_data: _,
        extra: _,
    } = master;
    (id.as_str(), location)
}

fn differing_glyphs(old: &Font, new: &Font) -> Vec<String> {
    let (now, before) = (new.glyphs.as_arcs(), old.glyphs.as_arcs());
    if std::ptr::eq(now, before) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (i, g) in now.iter().enumerate() {
        if before.get(i).is_some_and(|b| Arc::ptr_eq(b, g)) {
            continue;
        }
        if old.glyph(&g.name).is_some_and(|b| Arc::ptr_eq(b, g)) {
            continue;
        }
        out.push(g.name.clone());
    }
    out.extend(before.iter().filter(|b| new.glyph(&b.name).is_none()).map(|b| b.name.clone()));
    out
}

/// `font` with `changed` and every glyph that depends on them re-aligned, in dependency order. No gap stays between bases.
pub fn realign_glyphs(font: Font, data: &GlyphData, changed: &[String]) -> Result<Font, ComponentsError> {
    realign_on(font, data, changed, Scope::default())
}

/// What of a glyph changed, as alignment reads it.
enum Change {
    /// The glyph is new, gone or renamed, or something of the whole glyph changed ([`same_glyph_facts`]).
    Whole,
    /// These layers (ids) are new or changed ([`same_layer_facts`]). None when layers were only taken away.
    Layers(HashSet<String>),
}

/// The changes of an edit, by glyph name.
type Changes = HashMap<String, Change>;

/// Whether layer `id` of `glyph` is among `changes`.
fn has_changed(changes: &Changes, glyph: &str, id: &str) -> bool {
    match changes.get(glyph) {
        Some(Change::Whole) => true,
        Some(Change::Layers(ids)) => ids.contains(id),
        None => false,
    }
}

/// The layers of the affected glyphs that are re-aligned.
#[derive(Clone, Copy, Default)]
struct Scope<'a> {
    /// Those that changed; `None`: every layer.
    changes: Option<&'a Changes>,
    /// Those at a location between the masters.
    intermediate: bool,
    /// The font before a change that took layers away: those that read one of them there.
    before: Option<&'a Font>,
    /// The font before the change and the glyphs renamed since, for the gaps that stay in a row.
    gaps_of: Option<(&'a Font, &'a Renamed)>,
}

/// [`realign_glyphs`] on the layers in `scope`, and those that read a re-aligned layer.
fn realign_on(font: Font, data: &GlyphData, changed: &[String], scope: Scope<'_>) -> Result<Font, ComponentsError> {
    if changed.is_empty() || alignment_off(&font) {
        return Ok(font);
    }
    let order = affected_order(&font, changed);
    let affected: HashSet<usize> = order.iter().copied().collect();
    // Glyph position → the ids of its layers that did not change and are re-aligned because they read a
    // changed or re-aligned base layer. Bases come first in `order`, so one pass fills it.
    let mut followed: HashMap<usize, HashSet<String>> = HashMap::new();
    let mut cache = take_anchor_cache(data);
    let out = realign_in_order(font, order, &affected, scope, &mut followed, &mut cache);
    keep_anchor_cache(cache);
    out
}

/// The loop of [`realign_on`]: each glyph of `order` re-aligned on the wanted layers.
fn realign_in_order(
    mut font: Font,
    order: Vec<usize>,
    affected: &HashSet<usize>,
    scope: Scope<'_>,
    followed: &mut HashMap<usize, HashSet<String>>,
    cache: &mut AnchorCache,
) -> Result<Font, ComponentsError> {
    let mut before = scope.gaps_of.map(|(font, renamed)| Before::renamed(font, renamed));
    for i in order {
        let Some(glyph) = font.glyphs.as_arcs().get(i).cloned() else { continue };
        let mut updates: Vec<(usize, Layer)> = Vec::new();
        for (k, layer) in glyph.layers.iter().enumerate() {
            if !layer.shapes.iter().any(|s| matches!(s, Shape::Component(_))) {
                continue;
            }
            let wanted = match scope.changes {
                None => true,
                Some(changes) if has_changed(changes, &glyph.name, &layer.id) => true,
                Some(changes) => {
                    let follows = (scope.intermediate && !layer.info.attrs.coordinates.is_empty())
                        || reads_realigned(&font, layer, affected, changes, followed)
                        || scope.before.is_some_and(|old| read_a_lost_layer(old, &font, &glyph.name, layer));
                    if follows {
                        followed.entry(i).or_default().insert(layer.id.clone());
                    }
                    follows
                }
            };
            // A locked glyph keeps its drawing; what its components pass on to other glyphs changes all the same.
            if !wanted || glyph.info.locked || layer.is_held() {
                continue;
            }
            let aligned = match &mut before {
                Some(before) => align_layer_after(before, &font, &glyph, layer, cache),
                None => align_layer_cached(&font, &glyph, layer, cache),
            };
            match aligned {
                Ok(Some(new_layer)) => updates.push((k, new_layer)),
                // States of the font the editor shows as placeholders; they block no edit.
                Ok(None)
                | Err(
                    ComponentsError::Cycle(_)
                    | ComponentsError::TooDeep { .. }
                    | ComponentsError::MissingGlyph(_)
                    | ComponentsError::MissingLayer { .. }
                    | ComponentsError::LimitExceeded { .. },
                ) => {}
                Err(e) => return Err(e),
            }
        }
        if updates.is_empty() {
            continue;
        }
        if let Some(mut g) = font.glyphs.get_mut_at(i) {
            for (k, new_layer) in updates {
                if let Some(slot) = g.layers.get_mut(k) {
                    *slot = new_layer;
                }
            }
        }
    }
    Ok(font)
}

/// Whether a component of `layer` reads a base layer this pass re-aligns or that changed: the
/// base is affected, and a layer the component reads is among `changes` or listed in `followed`. A
/// base interpolated at an intermediate layer's location is read from its master and intermediate
/// layers, a smart glyph from its pole layers as well.
fn reads_realigned(font: &Font, layer: &Layer, affected: &HashSet<usize>, changes: &Changes, followed: &HashMap<usize, HashSet<String>>) -> bool {
    layer.shapes.iter().any(|s| {
        let Shape::Component(c) = s else { return false };
        let Some(base) = font.glyphs.position(&c.glyph).filter(|b| affected.contains(b)) else { return false };
        let Some(glyph) = font.glyphs.as_arcs().get(base) else { return false };
        let moves = |l: &Layer| has_changed(changes, &c.glyph, &l.id) || followed.get(&base).is_some_and(|ids| ids.contains(&l.id));
        match base_read(font, glyph, layer, c) {
            Some(BaseRead::Layer(l)) => moves(l) || (!glyph.info.parts.is_empty() && glyph.layers.iter().any(moves)),
            Some(BaseRead::Located { .. }) => glyph.layers.iter().any(moves),
            None => false,
        }
    })
}

/// Whether a component of `glyph`'s layer `layer` read a layer of its base in `old` that `new` no longer has.
fn read_a_lost_layer(old: &Font, new: &Font, glyph: &str, layer: &Layer) -> bool {
    let Some(was) = old.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == layer.id)) else { return false };
    was.shapes.iter().any(|s| {
        let Shape::Component(c) = s else { return false };
        let Some(base) = old.glyph(&c.glyph) else { return false };
        let lost = |l: &Layer| new.glyph(&c.glyph).is_none_or(|g| !g.layers.iter().any(|o| o.id == l.id));
        match base_read(old, base, was, c) {
            Some(BaseRead::Layer(l)) => lost(l),
            Some(BaseRead::Located { .. }) => base.layers.iter().any(lost),
            None => false,
        }
    })
}

/// Base name → the positions of the glyphs with a component of it, ascending, each once.
type Users = HashMap<String, Vec<usize>>;

/// The [`Users`] of one glyph table.
struct UsersOf {
    table: GlyphTable,
    users: Users,
}

/// Glyph tables whose users are kept.
const REMEMBERED_TABLES: usize = 2;
/// A kept index is updated rather than built again while at most this fraction (one in N) of
/// the glyphs differ.
const UPDATE_SHARE: usize = 4;
/// Anchor results kept between edits; past it the kept results are dropped.
const MAX_KEPT_ANCHORS: usize = 50_000;

thread_local! {
    /// The users of the glyph tables re-aligned last, newest first. Holding a table keeps its
    /// storage alive and unchanged (every change to a shared table copies it first), so a table
    /// at the same address holds the same glyphs.
    static USERS: RefCell<Vec<UsersOf>> = const { RefCell::new(Vec::new()) };
    /// The anchor results of the last re-alignment, for the next one.
    static ANCHORS: RefCell<Option<AnchorCache>> = const { RefCell::new(None) };
}

/// The kept results when they were read from `data`, else none.
fn take_anchor_cache(data: &GlyphData) -> AnchorCache {
    let kept = ANCHORS.with(|c| c.try_borrow_mut().ok().and_then(|mut c| c.take()));
    kept.filter(|cache| cache.reads(data)).unwrap_or_else(|| AnchorCache::new(data))
}

fn keep_anchor_cache(cache: AnchorCache) {
    if cache.len() > MAX_KEPT_ANCHORS {
        return;
    }
    ANCHORS.with(|c| {
        if let Ok(mut c) = c.try_borrow_mut() {
            *c = Some(cache);
        }
    });
}

/// Adds glyph `i` to the users of each glyph it has a component of.
fn add_users(users: &mut Users, glyph: &Glyph, i: usize) {
    for name in component_names(glyph) {
        match users.get_mut(name) {
            Some(list) => {
                if let Err(at) = list.binary_search(&i) {
                    list.insert(at, i);
                }
            }
            None => {
                users.insert(name.to_string(), vec![i]);
            }
        }
    }
}

/// Takes glyph `i`, as `glyph` was, out of the users of each glyph it had a component of.
fn remove_users(users: &mut Users, glyph: &Glyph, i: usize) {
    for name in component_names(glyph) {
        let Some(list) = users.get_mut(name) else { continue };
        if let Ok(at) = list.binary_search(&i) {
            list.remove(at);
        }
        if list.is_empty() {
            users.remove(name);
        }
    }
}

fn users_of(glyphs: &[Arc<Glyph>]) -> Users {
    let mut users = Users::new();
    for (i, g) in glyphs.iter().enumerate() {
        add_users(&mut users, g, i);
    }
    users
}

/// Brings `kept` up to date for `table`, which has as many glyphs, from the glyphs that differ;
/// false (and `kept` unusable) when too many differ.
fn update_users(kept: &mut UsersOf, table: &GlyphTable) -> bool {
    let (was, now) = (kept.table.as_arcs(), table.as_arcs());
    let limit = now.len() / UPDATE_SHARE;
    let differ: Vec<usize> = (0..now.len())
        .filter(|&i| !matches!((was.get(i), now.get(i)), (Some(a), Some(b)) if Arc::ptr_eq(a, b)))
        .take(limit.saturating_add(1))
        .collect();
    if differ.len() > limit {
        return false;
    }
    for i in differ {
        if let Some(g) = was.get(i) {
            remove_users(&mut kept.users, g, i);
        }
        if let Some(g) = now.get(i) {
            add_users(&mut kept.users, g, i);
        }
    }
    kept.table = table.clone();
    true
}

/// Runs `f` on the users of `font`'s glyphs: the kept index of the same table, a kept index of a
/// table of the same length brought up to date, or one built from every glyph.
fn with_users<R>(font: &Font, f: impl FnOnce(&Users) -> R) -> R {
    USERS.with(|cell| {
        let Ok(mut kept) = cell.try_borrow_mut() else { return f(&users_of(font.glyphs.as_arcs())) };
        let now = font.glyphs.as_arcs();
        let entry = if let Some(at) = kept.iter().position(|k| std::ptr::eq(k.table.as_arcs(), now)) {
            kept.remove(at)
        } else {
            let mut updated = None;
            if let Some(at) = kept.iter().position(|k| k.table.as_arcs().len() == now.len()) {
                let mut entry = kept.remove(at);
                if update_users(&mut entry, &font.glyphs) {
                    updated = Some(entry);
                }
            }
            updated.unwrap_or_else(|| UsersOf { table: font.glyphs.clone(), users: users_of(now) })
        };
        let out = f(&entry.users);
        kept.insert(0, entry);
        kept.truncate(REMEMBERED_TABLES);
        out
    })
}

/// The positions of `changed` and of every glyph that uses one of them, directly or through
/// other composites, each after all its bases. Glyphs on or above a cycle are left out.
fn affected_order(font: &Font, changed: &[String]) -> Vec<usize> {
    with_users(font, |users| order_with(font, users, changed))
}

/// [`affected_order`] with the users of `font`'s glyphs.
fn order_with(font: &Font, users: &Users, changed: &[String]) -> Vec<usize> {
    let glyphs = font.glyphs.as_arcs();
    let mut affected: HashSet<usize> = HashSet::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut seen_names: HashSet<&str> = HashSet::new();
    for name in changed {
        if !seen_names.insert(name.as_str()) {
            continue;
        }
        if let Some(i) = font.glyphs.position(name)
            && affected.insert(i)
        {
            queue.push_back(i);
        }
        // A removed or renamed glyph leaves users behind that must follow too.
        for &u in users.get(name.as_str()).map(Vec::as_slice).unwrap_or(&[]) {
            if affected.insert(u) {
                queue.push_back(u);
            }
        }
    }
    while let Some(i) = queue.pop_front() {
        let Some(g) = glyphs.get(i) else { continue };
        for &u in users.get(g.name.as_str()).map(Vec::as_slice).unwrap_or(&[]) {
            if affected.insert(u) {
                queue.push_back(u);
            }
        }
    }
    // Kahn's order inside the affected set: a glyph is ready once its affected bases are done.
    let mut waiting: HashMap<usize, usize> = HashMap::with_capacity(affected.len());
    for &i in &affected {
        let Some(g) = glyphs.get(i) else { continue };
        let bases = component_names(g).filter_map(|n| font.glyphs.position(n)).filter(|b| affected.contains(b)).collect::<HashSet<_>>().len();
        waiting.insert(i, bases);
    }
    let mut ready: Vec<usize> = waiting.iter().filter(|(_, n)| **n == 0).map(|(i, _)| *i).collect();
    ready.sort_unstable();
    let mut ready: VecDeque<usize> = ready.into();
    let mut order = Vec::with_capacity(affected.len());
    while let Some(i) = ready.pop_front() {
        order.push(i);
        let Some(g) = glyphs.get(i) else { continue };
        for &u in users.get(g.name.as_str()).map(Vec::as_slice).unwrap_or(&[]) {
            if let Some(n) = waiting.get_mut(&u)
                && *n > 0
            {
                *n -= 1;
                if *n == 0 {
                    ready.push_back(u);
                }
            }
        }
    }
    order
}

/// The distinct base names of the components on every layer of `glyph`.
pub(crate) fn component_names(glyph: &Glyph) -> impl Iterator<Item = &str> {
    let mut seen: HashSet<&str> = HashSet::new();
    glyph
        .layers
        .iter()
        .flat_map(|l| l.shapes.iter())
        .filter_map(|s| match s {
            Shape::Component(c) => Some(c.glyph.as_str()),
            _ => None,
        })
        .filter(move |n| seen.insert(n))
}

/// The engine hook: `new` with the glyphs changed since `old`, and their dependents,
/// re-aligned ([`changed_glyphs`], then [`realign_glyphs`]).
///
/// Only the layers the change touched and those that read one of them are re-aligned, so an edit
/// leaves every other layer as stored. What a change of the masters or the font settings reaches, `reach` says.
pub fn realign(old: &Font, new: Font, data: &GlyphData) -> Result<Font, ComponentsError> {
    let changed = changed_glyphs(old, &new);
    realign_known(old, new, data, &changed)
}

/// [`realign`] with the glyphs that changed since `old` already known (in the order
/// [`changed_glyphs`] gives them), so the font is not compared glyph by glyph again.
pub(crate) fn realign_known(old: &Font, new: Font, data: &GlyphData, changed: &[String]) -> Result<Font, ComponentsError> {
    let renamed = renamed_glyphs(old, &new, changed);
    let new = hold_freed_numbers(old, new, data, changed, &renamed);
    let reach = reach(old, &new);
    let gaps_of = Some((old, &renamed));
    if reach == Reach::Everything {
        let all: Vec<String> = new.glyphs.iter().map(|g| g.name.clone()).collect();
        return realign_on(new, data, &all, Scope { gaps_of, ..Scope::default() });
    }
    let Touched { mut glyphs, mut changes, lost } = touched(old, &new, changed);
    for (glyph, layers) in leaning_layers(old, &new, data) {
        match changes.get_mut(&glyph) {
            Some(Change::Whole) => {}
            Some(Change::Layers(ids)) => ids.extend(layers),
            None => {
                glyphs.push(glyph.clone());
                changes.insert(glyph, Change::Layers(layers));
            }
        }
    }
    let intermediate = reach == Reach::Intermediate;
    if intermediate {
        let known: HashSet<String> = glyphs.iter().cloned().collect();
        glyphs.extend(new.glyphs.iter().filter(|g| has_intermediate_parts(g) && !known.contains(&g.name)).map(|g| g.name.clone()));
    }
    if glyphs.is_empty() {
        return Ok(new);
    }
    realign_on(new, data, &glyphs, Scope { changes: Some(&changes), intermediate, before: lost.then_some(old), gaps_of })
}

/// New name → old name of the glyphs that a change renamed.
pub(crate) type Renamed = HashMap<String, String>;

/// The glyphs among `changed` that `old` has under another name. A rename keeps a glyph's position in the table.
fn renamed_glyphs(old: &Font, new: &Font, changed: &[String]) -> Renamed {
    let added = changed.iter().filter(|name| old.glyph(name).is_none());
    added
        .filter_map(|name| {
            let was = old.glyphs.as_arcs().get(new.glyphs.position(name)?)?;
            new.glyph(&was.name).is_none().then(|| (name.clone(), was.name.clone()))
        })
        .collect()
}

/// `new` with the numbers placed by hand that lost what kept them in their place since `old` ([`freed_number`]).
fn hold_freed_numbers(old: &Font, mut new: Font, data: &GlyphData, changed: &[String], renamed: &Renamed) -> Font {
    if alignment_off(&new) {
        return new;
    }
    for name in changed {
        let (Some(was), Some(now)) = (old.glyph(renamed.get(name).unwrap_or(name)), new.glyph(name)) else { continue };
        if Arc::ptr_eq(was, now) {
            continue;
        }
        let freed = now.layers.iter().enumerate().filter_map(|(k, layer)| {
            let before = was.layers.iter().find(|l| l.id == layer.id)?;
            Some((k, freed_number(data, (old, was, before), (&new, now, layer))?))
        });
        let freed: Vec<(usize, usize)> = freed.collect();
        if freed.is_empty() {
            continue;
        }
        let Ok(mut glyph) = new.glyph_mut(name) else { continue };
        for (k, shape) in freed {
            if let Some(Shape::Component(c)) = glyph.layers.get_mut(k).and_then(|l| l.shapes.get_mut(shape)) {
                c.info.alignment = Alignment::Disabled;
            }
        }
    }
    new
}

/// The layers of `new` whose only component a change of the italic angle, or of the grid it is rounded to, brings to
/// another place: the glyph's name and the layers' ids. Only one that stands above or below the baseline leans.
fn leaning_layers(old: &Font, new: &Font, data: &GlyphData) -> Vec<(String, HashSet<String>)> {
    if Arc::ptr_eq(&old.info, &new.info) && Arc::ptr_eq(&old.masters, &new.masters) && old.metrics.shares(&new.metrics) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for glyph in new.glyphs.iter() {
        let leans = |l: &&Layer| lone_lean(old, data, glyph, l) != lone_lean(new, data, glyph, l);
        let ids: HashSet<String> = glyph.layers.iter().filter(leans).map(|l| l.id.clone()).collect();
        if !ids.is_empty() {
            out.push((glyph.name.clone(), ids));
        }
    }
    out
}

/// Whether `glyph` has components on a layer at a location between the masters.
fn has_intermediate_parts(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|l| !l.info.attrs.coordinates.is_empty() && l.shapes.iter().any(|s| matches!(s, Shape::Component(_))))
}

/// What a change did to glyphs that alignment reads.
struct Touched {
    /// The glyphs it did it to.
    glyphs: Vec<String>,
    changes: Changes,
    /// A layer was taken away.
    lost: bool,
}

/// What the change from `old` to `new` did to the glyphs `changed`.
fn touched(old: &Font, new: &Font, changed: &[String]) -> Touched {
    let mut out = Touched { glyphs: Vec::new(), changes: Changes::new(), lost: false };
    for name in changed {
        let change = match (old.glyph(name), new.glyph(name)) {
            (Some(was), Some(now)) if Arc::ptr_eq(was, now) => continue,
            (Some(was), Some(now)) => {
                let lost = loses_a_layer(was, now);
                out.lost |= lost;
                if same_glyph_facts(was, now) {
                    let layers = changed_layers(was, now);
                    if layers.is_empty() && !lost {
                        continue;
                    }
                    Change::Layers(layers)
                } else {
                    Change::Whole
                }
            }
            _ => Change::Whole,
        };
        out.glyphs.push(name.clone());
        out.changes.insert(name.clone(), change);
    }
    out
}

/// Whether `was` has a layer that `now` has not.
fn loses_a_layer(was: &Glyph, now: &Glyph) -> bool {
    let ids: HashSet<&str> = now.layers.iter().map(|l| l.id.as_str()).collect();
    was.layers.iter().any(|l| !ids.contains(l.id.as_str()))
}

/// Whether what alignment reads of a glyph beside its layers is the same: what makes it a mark, a ligature or a
/// number, its script, which may have an italic angle of its own, its metrics keys, its smart properties, and the lock,
/// which holds its own parts. A renamed glyph counts as a new one.
fn same_glyph_facts(a: &Glyph, b: &Glyph) -> bool {
    a.unicodes == b.unicodes
        && a.info.category == b.info.category
        && a.info.sub_category == b.info.sub_category
        && a.info.script == b.info.script
        && a.info.metrics_keys == b.info.metrics_keys
        && a.info.parts == b.info.parts
        && a.info.locked == b.info.locked
}

/// Whether what alignment reads of a layer is the same: its drawing, width and anchors, its offset keys, its place
/// between the masters and what kind of layer it is, and its user data, which holds the recipe of an automatic layer.
fn same_layer_facts(a: &Layer, b: &Layer) -> bool {
    a.id == b.id
        && a.master == b.master
        && a.width == b.width
        && a.shapes == b.shapes
        && a.anchors == b.anchors
        && a.info.metrics_keys == b.info.metrics_keys
        && a.info.attrs == b.info.attrs
        && a.info.user_data == b.info.user_data
}

/// The ids of the layers of `now` that `was` does not have, or has otherwise for alignment. The order of the layers is
/// no difference.
fn changed_layers(was: &Glyph, now: &Glyph) -> HashSet<String> {
    let before: HashMap<&str, &Layer> = was.layers.iter().map(|l| (l.id.as_str(), l)).collect();
    let same = |l: &Layer| before.get(l.id.as_str()).is_some_and(|b| same_layer_facts(b, l));
    now.layers.iter().filter(|l| !same(l)).map(|l| l.id.clone()).collect()
}
