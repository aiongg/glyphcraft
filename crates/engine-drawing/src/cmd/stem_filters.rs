//! The stem filters (M13.24), on `glyphcraft_pathops::stems`: `filter.adjustStems`,
//! `filter.changeWeight`, `filter.condenseExtend`, `filter.changeXHeight`
//! (`glyphcraft_pathops::stem_filters` has what each one moves).
//!
//! Like the other filters they change the paths of whole layers, locked ones included: one
//! `glyph` or a `glyphs` list, the first master's layer unless `layer` or `layers` names others.
//! With `glyphs`, a locked glyph, a missing layer or a layer the filter leaves as it is goes to
//! `skipped`; with one `glyph`, a locked glyph or a missing layer is an error.
//!
//! Condense/Extend, Change x-Height and Change Weight also carry what sits beside the outline
//! along the same map (`PositionMap`): unlocked anchors, and the offsets of unlocked components
//! that are not aligned (of a horizontally aligned one, only the height moves). An offset moves by
//! what the map does to it relative to the origin, so a component at the origin stays there.
//! Aligned components are left to realignment. A layer of components alone is measured by the
//! outline they draw, and paths are measured together with the components that touch them. Adjust Stems moves paths only.
//! A run over many glyphs is one undo step, and moved points land on the font's grid.
//!
//! Adjust Stems, Change Weight and Condense/Extend also change the glyphs that the components show, through nested ones,
//! each once: a change of `é` is a change of `e`, which `é` follows. Marks stay as they are, and so do locked glyphs, which
//! are listed in `skipped`. A drawing of components alone is measured without its marks.
//!
//! The metrics a filter reads (zones, x-height, ascender, italic angle) are those of the layer's
//! master.

pub use glyphcraft_engine_base::cmd::stem_filters::*;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_components::align::{self, AlignMode};
use glyphcraft_components::compose::is_mark;
use glyphcraft_geom::{Point, Rect, Shape as _};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::follow_width;
use glyphcraft_model::metric;
use glyphcraft_model::{Font, Glyph, Layer, MAX_OUTLINE_ELEMENTS, Metrics, ModelError, Node, NodeKind, Path, Shape, Transform};
use glyphcraft_pathops::stem_filters::{
    self as sf, AdjustStems, ChangeWeight, ChangeXHeight, CondenseExtend, CounterMode, PositionMap, StemRule, WeightMethod,
};
use glyphcraft_pathops::strokes::Strokes;
use glyphcraft_pathops::{self as po, Contour, NodeKind as PKind, contours_from_bez, round_to_grid};
use serde_json::{Map, json};

use super::common::{Outcome, Scope, each_layer, grid, in_range, master_metrics, scope};
use super::keep_marks::{as_drawn, follow};
use super::layer_display::resolved;
use super::weight_numbers::{Asked, Wanted};
use super::*;
use crate::EngineError;
use crate::params::Params;

const LAYER_TARGETS: &[TargetKind] = &[TargetKind::Glyphs, TargetKind::Layer];

/// Why Change Weight left a drawing as it was.
const NO_ROOM: &str = "its strokes and counters have no room for the change";

/// Most components of a layer that are looked at beside its paths.
const MAX_PARTS: usize = 1_000;
/// Why a letter of components whose letters are all locked is left as it is.
const PARTS_LOCKED: &str = "the letters it is made of are locked";
const TOO_LARGE: &str = "what its components draw has too many points";
/// What a component takes, in work units, for each node, shape and path element read for it, and what it takes at least.
const PART_WORK: usize = 20;
const LEAST_PART_WORK: usize = 100;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "filter.adjustStems",
            "Adjust Stems",
            ["Filter"],
            None,
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids], vertical?: [{from: number, to: number, set?: number, offset?: number}], horizontal?: [{…the same}], components?: bool (default true)} changes the width of each vertical stem (width measured across) and horizontal stem (width measured up) whose width lies from `from` to `to`: to `set` units, or by `offset` units (one of the two). The first rule of the stem's direction that holds its width applies; at most 64 rules each. Both edges move by half the change, except that a horizontal stem's edge on the baseline, x-height, cap height, ascender or descender stays and the other edge takes the whole change. Diagonal stems stay. The glyphs that components show change too (through nested ones, each once; not marks); `components: false` leaves them → {glyphs: [changed], skipped: [{glyph, layer?, reason}], stems: number of stems changed}",
            has_doc,
            adjust
        )
        .targets(LAYER_TARGETS),
        cmd!(
            "filter.changeWeight",
            "Change Weight…",
            ["Filter"],
            None,
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids], thick?: units (how thick the thick strokes become), thin?: units (how thick the thin ones become; default: what usually goes with `thick`, see `filter.strokeThickness`), thickNow?: units, thinNow?: units (how thick they are; default: each master's own, as `filter.strokeThickness` gives them) | addThick?: units, addThin?: units (added to each master's own numbers, for a change of several masters at once) | amount?: units (how much thicker every stem gets; negative thins, within ±1000), horizontal?: units (with `amount`: how much thicker horizontal strokes get, default `amount`; a leaning stroke gets something between the two), keep?: \"sidebearings\" (default: both stay and the width grows or shrinks with the stems; counters shrink as the letter gets bolder) | \"width\" (the advance width stays and the sidebearings change; default for CJK, Hangul and kana characters with method auto or cjk) | \"counters\" (counters keep their widths and so do the sidebearings; the letter gets wider), method?: \"auto\" (default: cjk for CJK, Hangul and kana characters, else lcg) | \"lcg\" (keep the zones: letter heights stay) | \"cjk\" (only expand) | \"custom\" (lcg with the given zones), zones?: {bottom: y, top: y, serifHeight?: units} (default: the baseline, the x-height for lowercase and the cap height for the rest, serif height 0), cleanup?: bool (remove overlaps after, default false), components?: bool (default true)} thickens or thins the outline. With `thick`, `thin`, `addThick` or `addThin` each stroke changes by how thick it is, whichever way it runs: one at most as thick as the thin strokes in their proportion, one between them and the thick strokes on the straight line between the two, and a thicker one, as a dot, gains as many units as the thick strokes; where the two are within 6% of each other, all up to the thick strokes change by the share of those. Unlocked anchors move across with their stems, the glyphs that components show change too (through nested ones, each once; not marks; `components: false` leaves them), and heights stay. No edge takes more than a part of the counter or the stroke in front of it, so small counters stay open and thin strokes stay whole. A drawing that would cross itself or close up gets three, two or one quarter of the change, else none, and is named in `limited` with that share; one with a part too thin for the whole of a negative `amount` stays as it was (share 0) → {glyphs: [changed], skipped: [{glyph, layer?, reason}], limited?: [{glyph, layer, share: 0 to 0.75}]}",
            has_doc,
            change_weight
        )
        .targets(LAYER_TARGETS),
        cmd!(
            "filter.condenseExtend",
            "Condense / Extend…",
            ["Filter"],
            None,
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids], counters?: {scale?: percent (default 100), add?: units (default 0)}, sidebearings?: {scale?: percent, add?: units}, components?: bool (default true)} narrows or widens the outline while the vertical stems keep their widths: the spaces between and beside the stems scale, each counter between two stems also takes `add`, and both sidebearings scale and take their own `add`; the advance width follows. Straight diagonal strokes keep their thickness too. A slanted master is unslanted by its italic angle first and reslanted after. Unlocked anchors and unaligned components move across as the outline does; aligned components are left to realignment. The glyphs that components show change too (through nested ones, each once; not marks; `components: false` leaves them), and the letters built of them follow. Scales above 0% and at most 1000%. A drawing without an advance width is left as it is and listed in `skipped` → {glyphs: [changed], skipped: [{glyph, layer?, reason}]}",
            has_doc,
            condense_extend
        )
        .targets(LAYER_TARGETS),
        cmd!(
            "filter.changeXHeight",
            "Change x-Height…",
            ["Filter"],
            None,
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids], from?: y (default: the master's x-height), to: y, serifHeight?: units (default 0)} moves the x-height from `from` to `to` by stretching the outline between the baseline and the x-height. Within the serif height of the baseline nothing moves; within it of the x-height the outline shifts rigidly; between the x-height and the master's ascender the outline stretches so the ascender stays. Unlocked anchors and unaligned components move up or down as the outline does. When every small letter that is drawn on a master is changed, that master's x-height becomes `to` → {glyphs: [changed], skipped: [{glyph, layer?, reason}]}",
            has_doc,
            change_x_height
        )
        .targets(LAYER_TARGETS),
    ]
}

// ── Shared ──────────────────────────────────────────────────────────────────────────────────────

/// What a stem filter reads of a layer.
struct Cx<'a> {
    glyph: &'a str,
    /// The master of the layer.
    master: &'a str,
    metrics: Metrics,
    unicode: Option<u32>,
    width: f64,
    grid: f64,
    /// Units per em.
    em: f64,
    /// The layer has components and no paths: the contours are what the components draw.
    composite: bool,
    /// The paths with the components that touch them, when some do.
    whole: Option<Vec<Contour>>,
}

/// What a stem filter made of a layer's paths.
struct Change {
    contours: Vec<Contour>,
    width_change: f64,
    /// The node lists differ from the input's (overlaps were removed).
    rebuilt: bool,
    stems: usize,
    /// Where anchors and component offsets go.
    map: PositionMap,
    /// The part of the change the drawing had room for.
    share: f64,
}

impl Change {
    fn moved(contours: Vec<Contour>) -> Self {
        Self { contours, width_change: 0.0, rebuilt: false, stems: 0, map: PositionMap::Stay, share: 1.0 }
    }
}

/// The new places of a layer's anchors (index, x, y) and component offsets (shape index, x, y).
#[derive(Default)]
struct Carried {
    anchors: Vec<(usize, f64, f64)>,
    offsets: Vec<(usize, f64, f64)>,
}

impl Carried {
    fn is_empty(&self) -> bool {
        self.anchors.is_empty() && self.offsets.is_empty()
    }
}

/// `to` rounded to `grid` where it differs from `from`, each coordinate on its own; `None` when neither moves.
fn moved_to(from: Point, to: Point, grid: f64) -> Option<(f64, f64)> {
    let rounded = round_to_grid(to, grid);
    let pick = |a: f64, b: f64, r: f64| if (b - a).abs() > 1e-9 { r } else { a };
    let (x, y) = (pick(from.x, to.x, rounded.x), pick(from.y, to.y, rounded.y));
    (x != from.x || y != from.y).then_some((x, y))
}

/// Where `map` takes the unlocked anchors and the unaligned, unlocked components of `glyph`'s layer `layer`.
fn carry(p: &Params, font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, map: &PositionMap, grid: f64) -> Result<Carried> {
    let mut out = Carried::default();
    if *map == PositionMap::Stay {
        return Ok(out);
    }
    let checked = |x: f64, y: f64| -> Result<()> {
        if in_range(x) && in_range(y) { Ok(()) } else { Err(p.bad(format!("the result has a point ({x}, {y}) outside the coordinate range"))) }
    };
    for (i, a) in layer.anchors.iter().enumerate() {
        if a.info.locked {
            continue;
        }
        let from = Point::new(a.x, a.y);
        if let Some((x, y)) = moved_to(from, map.apply(from), grid) {
            checked(x, y)?;
            out.anchors.push((i, x, y));
        }
    }
    let origin = map.apply(Point::ZERO);
    let modes: HashMap<usize, AlignMode> = align::aligned_components(font, data, glyph, layer).into_iter().collect();
    for (i, shape) in layer.shapes.iter().enumerate() {
        let Shape::Component(c) = shape else { continue };
        if c.info.locked {
            continue;
        }
        let aligned = modes.get(&i).copied();
        if aligned == Some(AlignMode::Full) {
            continue;
        }
        let from = match c.transform {
            Transform::Matrix([.., x, y]) => Point::new(x, y),
            Transform::Decomposed { pos, .. } => Point::new(pos.0, pos.1),
        };
        let mapped = map.apply(from);
        let mut to = Point::new(mapped.x - origin.x, mapped.y - origin.y);
        if aligned == Some(AlignMode::Horizontal) {
            to.x = from.x;
        }
        if let Some((x, y)) = moved_to(from, to, grid) {
            checked(x, y)?;
            out.offsets.push((i, x, y));
        }
    }
    Ok(out)
}

fn place(layer: &mut Layer, carried: &Carried) {
    for &(i, x, y) in &carried.anchors {
        if let Some(a) = layer.anchors.get_mut(i) {
            a.x = x;
            a.y = y;
        }
    }
    for &(i, x, y) in &carried.offsets {
        if let Some(Shape::Component(c)) = layer.shapes.get_mut(i) {
            match &mut c.transform {
                Transform::Matrix([.., dx, dy]) => (*dx, *dy) = (x, y),
                Transform::Decomposed { pos, .. } => *pos = (x, y),
            }
        }
    }
}

/// The glyphs the components of a layer show, without marks.
fn shown_by<'a>(font: &'a Font, data: &'a GlyphData, layer: &'a Layer) -> impl Iterator<Item = &'a Glyph> {
    let components = layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c) } else { None });
    components.filter(|c| !is_mark(font, data, &c.glyph)).filter_map(|c| font.glyph(&c.glyph).map(|glyph| &**glyph))
}

/// Adds to `scope` the glyphs that the components of its layers show, through nested ones. A locked glyph is added, so that
/// it is listed, and its own components are left.
fn follow_components(font: &Font, data: &GlyphData, scope: &mut Scope) -> Result<()> {
    let mut seen: HashSet<String> = scope.glyphs.iter().cloned().collect();
    let mut next = 0;
    while let Some(name) = scope.glyphs.get(next).cloned() {
        next += 1;
        crate::work::check()?;
        let Some(glyph) = font.glyph(&name).filter(|glyph| !glyph.info.locked) else { continue };
        for layer in glyph.layers.iter().filter(|layer| scope.layers.contains(&layer.id)) {
            for base in shown_by(font, data, layer) {
                if seen.insert(base.name.to_string()) {
                    scope.glyphs.push(base.name.to_string());
                }
            }
        }
    }
    Ok(())
}

/// Runs `op` on the paths of every layer the parameters name, as one edit. `op` returns
/// `None` when it leaves a layer as it is. All layers share one work budget, which `op` draws
/// from; when it runs out the command fails, naming where it stopped, and changes nothing.
fn run_layers(s: &mut Session, p: &Params, label: &str, mut op: impl FnMut(&Cx, &[Contour], &mut usize) -> Result<Option<Change>>) -> Result<Value> {
    let font = s.font()?;
    let mut scope = scope(p, font)?;
    let data = s.glyph_data()?;
    let font = s.font()?;
    // Change x-Height moves heights alone, which the components of a letter get from realignment.
    let follows = p.command() != "filter.changeXHeight" && p.bool_or("components", true)?;
    if follows {
        // With one `glyph`, what it lacks or has locked is an error, also when its letters join the run.
        let one = scope.single.then(|| scope.glyphs.first().and_then(|name| font.glyph(name))).flatten();
        if let Some(glyph) = one {
            if glyph.info.locked {
                return Err(EngineError::Locked(glyph.name.to_string()));
            }
            if let Some(id) = scope.layers.iter().find(|id| !glyph.layers.iter().any(|layer| layer.id == **id)) {
                return Err(p.bad(format!("glyph `{}` has no layer `{id}`", glyph.name)));
            }
        }
        follow_components(font, &data, &mut scope)?;
        scope.single &= scope.glyphs.len() == 1;
    }
    let metrics: HashMap<String, Metrics> = font.masters.iter().map(|m| (m.id.clone(), master_metrics(font, m))).collect();
    let fallback = font.masters.first().map(|m| master_metrics(font, m)).unwrap_or_default();
    let unicodes: HashMap<String, Option<u32>> =
        scope.glyphs.iter().map(|g| (g.clone(), font.glyph(g).and_then(|g| g.unicodes.first().copied()))).collect();
    let angles = super::filter::glyph_angles(font, &scope, &data);
    let step = grid(font);
    let em = f64::from(font.units_per_em);
    // Components are measured and their alignment read as the font was before the run.
    let before = Arc::clone(&s.doc()?.font);
    let carries = p.command() != "filter.adjustStems";
    let narrows = p.command() == "filter.condenseExtend";
    let new_x_height = if p.command() == "filter.changeXHeight" { p.opt_f64("to")? } else { None };
    let masters: HashMap<String, String> = font.masters.iter().map(|m| (m.id.clone(), m.name.clone())).collect();
    let mut stems = 0usize;
    let mut limited: Vec<Value> = Vec::new();
    let mut work = MAX_STEM_FILTER_WORK;
    let (mut done, mut current) = (0usize, String::new());
    let out = s.edit(label, |font| {
        let done_layers = each_layer(font, &scope, p.command(), |name, layer| {
            if current != name {
                if !current.is_empty() {
                    done += 1;
                }
                name.clone_into(&mut current);
            }
            // What the outline has where it differs from the drawing: the stems are measured on it, and the nodes go as far as its
            // places do.
            let read = Some(layer.resolved()).filter(|read| matches!(read, Cow::Owned(_))).map(Cow::into_owned);
            let (contours, slots, sources) = layer_contours(read.as_ref().unwrap_or(layer));
            let composite = carries
                && !layer.shapes.iter().any(|s| matches!(s, Shape::Path(_)))
                && layer.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
            // Whether the letters this one is made of are changed in the same run.
            let (made_of, all_locked) = {
                let mut parts = follows.then(|| shown_by(&before, &data, layer)).into_iter().flatten().peekable();
                (parts.peek().is_some(), parts.all(|part| part.info.locked))
            };
            if made_of && contours.is_empty() {
                if all_locked {
                    return Ok(Some(PARTS_LOCKED.into()));
                }
                // Nothing of it is carried: it follows its letters as they are.
                if !carries {
                    return Ok(None);
                }
            }
            if contours.is_empty() && !composite {
                return Ok(Some("the layer has no paths".into()));
            }
            // A mark without an advance has no sides or counters to narrow, and it keeps the width 0.
            if layer.width == 0.0 && narrows {
                return Ok(Some("it has no advance width".into()));
            }
            let mut layer_metrics = metrics.get(&layer.master).copied().unwrap_or(fallback);
            if let Some(angle) = angles.get(&(name.to_string(), layer.master.clone())) {
                layer_metrics.italic_angle = *angle;
            }
            let whole = if composite { Ok(None) } else { with_parts(&before, layer, &contours, &mut work) };
            if matches!(whole, Err(TooMuch::Layer)) {
                return Ok(Some(TOO_LARGE.into()));
            }
            let master_id = layer.master.clone();
            let cx = Cx {
                glyph: name,
                master: &master_id,
                metrics: layer_metrics,
                unicode: unicodes.get(name).copied().flatten(),
                width: layer.width,
                grid: step,
                em,
                composite,
                whole: whole.unwrap_or_default(),
            };
            // The marks of a letter made of others keep their widths, so they are left out of what is measured.
            let drawn = composite.then(|| {
                let measured = |shape: &&Shape| !made_of || !matches!(shape, Shape::Component(c) if is_mark(&before, &data, &c.glyph));
                let shapes: Vec<Shape> = layer.shapes.iter().filter(measured).cloned().collect();
                contours_from_bez(&resolved(&before, &shapes, &layer.master))
            });
            let change = op(&cx, drawn.as_deref().unwrap_or(&contours), &mut work)?;
            if work == 0 {
                return Err(p.bad(format!(
                    "the filter reached its work limit at glyph `{name}` (layer `{}`) after {done} {glyphs}; nothing was changed: run it on fewer glyphs at a time",
                    layer.id,
            glyphs = glyphcraft_model::noun(done, "whole glyph", "whole glyphs")
                )));
            }
            let Some(mut change) = change else { return Ok(Some("no stem matched".into())) };
            if layer.width == 0.0 {
                change.width_change = 0.0;
            }
            if change.share < 1.0 && !composite {
                limited.extend(crate::carried_on::limited(name, &layer.id, change.share));
                if change.share <= 0.0 {
                    return Ok(Some(NO_ROOM.into()));
                }
            }
            if composite {
                change.contours.clear();
                change.rebuilt = false;
                // An aligned composite takes its width from realignment.
                if before.glyph(name).is_some_and(|glyph| glyphcraft_spacing::derives_metrics(&before, &data, glyph, layer)) {
                    change.width_change = 0.0;
                }
            }
            let carried = match before.glyph(name) {
                Some(glyph) => carry(p, &before, &data, glyph, layer, &change.map, step)?,
                None => Carried::default(),
            };
            if (composite || change.contours == contours) && change.width_change == 0.0 && carried.is_empty() {
                return Ok((!(composite && made_of)).then(|| UNCHANGED.into()));
            }
            // Before `write`, which may replace paths and so renumber the shapes.
            place(layer, &carried);
            let master = masters.get(&layer.master).unwrap_or(&layer.master).clone();
            write(p, (name, &master), layer, (read.as_ref(), &contours, step), &slots, &sources, &change)?;
            stems += change.stems;
            Ok(None)
        })?;
        if let Some(to) = new_x_height {
            move_x_height(font, &scope, &done_layers, to)?;
        }
        Ok(done_layers)
    })?;
    let mut v = out.to_json();
    if p.command() == "filter.adjustStems"
        && let Some(o) = v.as_object_mut()
    {
        o.insert("stems".into(), json!(stems));
    }
    crate::carried_on::report(&mut v, limited);
    Ok(v)
}

/// Why [`with_parts`] gives no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TooMuch {
    /// The work does not suffice; what is left of it is 0.
    Work,
    /// The layer draws more than [`MAX_OUTLINE_ELEMENTS`].
    Layer,
}

/// `contours`, the paths of `layer`, with what the components draw that touch them or one another: together they are one
/// shape, whose stems count. A mark that stands apart is not part of it. `None` when no component touches.
///
/// Each component is paid for from `work` once it is drawn, also one that stands apart or cannot be read. What one takes is
/// [`Font::component_outline_counted`]'s estimate, and a single one may take more than `work` holds.
pub(super) fn with_parts(font: &Font, layer: &Layer, contours: &[Contour], work: &mut usize) -> std::result::Result<Option<Vec<Contour>>, TooMuch> {
    let bounds = |list: &[Contour]| {
        let boxes = list.iter().filter_map(|c| c.to_bez().ok()).filter(|b| b.elements().len() > 1).map(|b| b.bounding_box());
        boxes.reduce(|a, b| a.union(b))
    };
    let mut boxes: Vec<Rect> = contours.iter().filter_map(|c| bounds(std::slice::from_ref(c))).collect();
    let mut apart: Vec<(Vec<Contour>, Rect)> = Vec::new();
    let mut total = contours.iter().fold(0usize, |n, c| n.saturating_add(c.nodes.len()));
    let parts = layer.shapes.iter().filter_map(|shape| if let Shape::Component(c) = shape { Some(c) } else { None });
    for part in parts.take(MAX_PARTS) {
        let (drawn, read) = font.component_outline_counted(part, &layer.master);
        let past = matches!(drawn, Err(ModelError::OutlineTooLarge(_)));
        // One that cannot be resolved for another reason draws nothing.
        let drawn = drawn.unwrap_or_default();
        total = total.saturating_add(drawn.elements().len());
        *work = work.saturating_sub(read.saturating_mul(PART_WORK).max(LEAST_PART_WORK));
        if *work == 0 {
            return Err(TooMuch::Work);
        }
        if past || total > MAX_OUTLINE_ELEMENTS {
            return Err(TooMuch::Layer);
        }
        let drawn = contours_from_bez(&drawn);
        apart.extend(bounds(&drawn).map(|around| (drawn, around)));
    }
    let mut whole = contours.to_vec();
    let mut next = 0;
    // Each box that belongs to the shape brings in what touches it.
    while let Some(around) = boxes.get(next).copied() {
        next += 1;
        if apart.is_empty() {
            break;
        }
        *work = work.saturating_sub(apart.len());
        if *work == 0 {
            return Err(TooMuch::Work);
        }
        let touches = |b: &Rect| b.x0 <= around.x1 && around.x0 <= b.x1 && b.y0 <= around.y1 && around.y0 <= b.y1;
        let (near, far): (Vec<_>, Vec<_>) = apart.into_iter().partition(|(_, b)| touches(b));
        apart = far;
        for (drawn, b) in near {
            whole.extend(drawn);
            boxes.push(b);
        }
    }
    Ok((whole.len() > contours.len()).then_some(whole))
}

/// Writes `change` into `layer`: node by node, or, for rebuilt contours, as new paths in place of
/// the old ones (each keeping the attributes and lock of the path its first surviving node came
/// from, and surviving nodes their names and user data). `read` is the layer as the outline has it, where that differs from
/// `layer`, with the contours the change was made to and the grid. Rebuilt contours have no super-smooth nodes, except in a
/// path that stays as it was.
#[allow(clippy::too_many_arguments)]
fn write(
    p: &Params,
    (glyph, master): (&str, &str),
    layer: &mut Layer,
    (read, contours, step): (Option<&Layer>, &[Contour], f64),
    slots: &[usize],
    sources: &[(usize, usize)],
    change: &Change,
) -> Result<()> {
    let width = layer.width + change.width_change;
    if !(in_range(width) && width >= 0.0) {
        let width = (width * 100.0).round() / 100.0;
        return Err(p.bad(format!("glyph `{glyph}` in `{master}` would get the advance width {width}")));
    }
    for n in change.contours.iter().flat_map(|c| &c.nodes) {
        let (x, y) = (n.point.x, n.point.y);
        if !(in_range(x) && in_range(y)) {
            return Err(p.bad(format!("the result has a point ({x}, {y}) outside the coordinate range")));
        }
    }
    let before = layer.width;
    layer.width = width;
    follow_width(layer, before);
    if !change.rebuilt {
        for ((&slot, contour), was) in slots.iter().zip(&change.contours).zip(contours) {
            let Some(Shape::Path(path)) = layer.shapes.get_mut(slot) else {
                return Err(EngineError::Internal("a filtered path is gone".into()));
            };
            if path.nodes.len() != contour.nodes.len() || was.nodes.len() != contour.nodes.len() {
                return Err(EngineError::Internal("a stem filter changed a path's node count".into()));
            }
            for ((node, new), was) in path.nodes.iter_mut().zip(&contour.nodes).zip(&was.nodes) {
                follow(node, was.point, new.point, step);
            }
        }
        return Ok(());
    }
    let old = |shapes: &[Shape], s: usize| match shapes.get(s) {
        Some(Shape::Path(p)) => Some(p.clone()),
        _ => None,
    };
    let mut claimed = HashSet::new();
    // A contour without a node of the old ones, such as a new counter, looks like the one before it.
    let mut like = slots.first().copied();
    let mut paths = Vec::with_capacity(change.contours.len());
    for c in &change.contours {
        let first = c.nodes.iter().find_map(|n| n.tag).and_then(|t| sources.get(t)).map(|(s, _)| *s);
        let mut path = Path::new(c.closed, Vec::with_capacity(c.nodes.len()));
        path.id = first.and_then(|s| layer.shapes.get(s)).map(Shape::id).unwrap_or_default();
        if let Some(src) = first.filter(|s| claimed.insert(*s)).and_then(|s| old(&layer.shapes, s)) {
            path.info = src.info.clone();
            path.extra = src.extra.clone();
        }
        like = first.or(like);
        if let Some(src) = like.and_then(|s| old(&layer.shapes, s))
            && src.info.attrs != path.info.attrs
        {
            path.info.attrs = src.info.attrs.clone();
        }
        for n in &c.nodes {
            let source = n.tag.and_then(|t| sources.get(t)).and_then(|&(s, i)| match read.unwrap_or(layer).shapes.get(s) {
                Some(Shape::Path(p)) => p.nodes.get(i).cloned(),
                _ => None,
            });
            let mut node = source.unwrap_or_else(|| Node::new(n.point.x, n.point.y, mkind(n.kind)));
            node.x = n.point.x;
            node.y = n.point.y;
            node.set_kind(mkind(n.kind));
            node.smooth = n.smooth && n.on_curve();
            if !node.smooth {
                node.tangent = false;
            }
            path.nodes.push(node);
        }
        if let Some((read, s)) = read.zip(first)
            && let (Some(read), Some(drawn)) = (read.path(s), layer.path(s))
        {
            as_drawn(&mut path, read, drawn);
        }
        paths.push(Shape::Path(path));
    }
    let first = slots.first().copied().unwrap_or(layer.shapes.len());
    let replaced: HashSet<usize> = slots.iter().copied().collect();
    let old_shapes = std::mem::take(&mut layer.shapes);
    let mut paths = Some(paths);
    for (i, shape) in old_shapes.into_iter().enumerate() {
        if i == first {
            layer.shapes.extend(paths.take().unwrap_or_default());
        }
        if !replaced.contains(&i) {
            layer.shapes.push(shape);
        }
    }
    layer.shapes.extend(paths.take().unwrap_or_default());
    Ok(())
}

fn mkind(k: PKind) -> NodeKind {
    match k {
        PKind::Line => NodeKind::Line,
        PKind::Curve => NodeKind::Curve,
        PKind::QCurve => NodeKind::QCurve,
        PKind::OffCurve => NodeKind::OffCurve,
    }
}

/// A finite number of the object `m` (a part of parameter `key`), if present.
fn number(p: &Params, key: &str, m: &Map<String, Value>, field: &str) -> Result<Option<f64>> {
    match m.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_f64().filter(|n| n.is_finite()).map(Some).ok_or_else(|| p.bad(format!("`{key}.{field}` must be a finite number"))),
    }
}

/// Refuses keys of the object `m` (parameter `key`) other than `allowed`.
fn only(p: &Params, key: &str, m: &Map<String, Value>, allowed: &[&str]) -> Result<()> {
    match m.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(p.bad(format!("`{key}` takes {}, not `{k}`", allowed.join(", ")))),
        None => Ok(()),
    }
}

/// The checks a filter makes on its options before it touches a layer, with no contours.
fn validate<T>(p: &Params, r: std::result::Result<T, glyphcraft_pathops::PathOpError>) -> Result<()> {
    r.map(|_| ()).map_err(|e| p.bad(e.to_string()))
}

// ── filter.adjustStems ──────────────────────────────────────────────────────────────────────────

fn rules(p: &Params, key: &str) -> Result<Vec<StemRule>> {
    let Some(list) = p.opt_array(key)? else { return Ok(Vec::new()) };
    if list.len() > sf::MAX_RULES {
        return Err(p.bad(format!("`{key}` holds {} rules; at most {} are allowed", list.len(), sf::MAX_RULES)));
    }
    list.iter()
        .map(|r| {
            let Value::Object(m) = r else {
                return Err(p.bad(format!("each `{key}` rule must be an object {{from, to, set?, offset?}}")));
            };
            only(p, key, m, &["from", "to", "set", "offset"])?;
            let need = |field: &str| number(p, key, m, field)?.ok_or_else(|| p.bad(format!("each `{key}` rule needs `{field}`")));
            Ok(StemRule { from: need("from")?, to: need("to")?, set: number(p, key, m, "set")?, offset: number(p, key, m, "offset")? })
        })
        .collect()
}

fn adjust(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("filter.adjustStems", v)?;
    let vertical = rules(&p, "vertical")?;
    let horizontal = rules(&p, "horizontal")?;
    if vertical.is_empty() && horizontal.is_empty() {
        return Err(p.bad("give `vertical` or `horizontal` rules"));
    }
    let base = AdjustStems { vertical, horizontal, ..AdjustStems::default() };
    validate(&p, sf::adjust_stems(&[], &base))?;
    let out = run_layers(s, &p, "Adjust Stems", |cx, contours, work| {
        let m = &cx.metrics;
        let options = AdjustStems { fixed_heights: vec![0.0, m.x_height, m.cap_height, m.ascender, m.descender], grid: cx.grid, ..base.clone() };
        let out = sf::adjust_stems_within(contours, cx.whole.as_deref(), &options, work).map_err(|e| p.bad(format!("glyph `{}`: {e}", cx.glyph)))?;
        Ok((out.stems > 0).then(|| Change { stems: out.stems, ..Change::moved(out.contours) }))
    })?;
    super::filter::remember_filter(s, "filter.adjustStems", v);
    Ok(out)
}

// ── The x-height line ───────────────────────────────────────────────────────────────────────────

/// Sets the x-height of each master of `scope` in which every drawn small letter of the font was changed: all are among
/// the glyphs, and none was left out for a reason of its own.
fn move_x_height(font: &mut Font, scope: &Scope, done: &Outcome, to: f64) -> Result<()> {
    let small = |c: char| c.is_lowercase() && c.to_uppercase().next() != Some(c);
    let changed: HashSet<&str> = scope.glyphs.iter().map(String::as_str).collect();
    let masters: Vec<String> = font.masters.iter().map(|m| m.id.clone()).filter(|id| scope.layers.contains(id)).collect();
    for master in masters {
        let drawn = |g: &Glyph| g.layers.iter().any(|l| l.id == master && l.shapes.iter().any(|s| matches!(s, Shape::Path(_))));
        let letters: Vec<&str> = font
            .glyphs
            .iter()
            .filter(|g| g.unicodes.first().copied().and_then(char::from_u32).is_some_and(small) && drawn(g))
            .map(|g| g.name.as_str())
            .collect();
        let left_out = done.skipped.iter().any(|entry| {
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            text("glyph").is_some_and(|name| letters.contains(&name))
                && text("layer").is_none_or(|layer| layer == master)
                && text("reason") != Some(UNCHANGED)
        });
        if !letters.is_empty() && !left_out && letters.iter().all(|name| changed.contains(name)) {
            font.set_metric_pos(&master, metric::X_HEIGHT, to)?;
        }
    }
    Ok(())
}

/// Why a letter that needs no change is listed.
const UNCHANGED: &str = "nothing changed";

// ── filter.changeWeight ─────────────────────────────────────────────────────────────────────────

/// CJK ideographs, Hangul and kana: the characters the `auto` method only expands.
fn is_cjk(u: u32) -> bool {
    matches!(u, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Whether the glyph is lowercase: by its character, else by the first letter of its name.
fn is_lowercase(cx: &Cx) -> bool {
    match cx.unicode.and_then(char::from_u32) {
        Some(c) => c.is_lowercase(),
        None => cx.glyph.chars().next().is_some_and(|c| c.is_lowercase()),
    }
}

fn change_weight(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("filter.changeWeight", v)?;
    let wanted = Wanted::parse(&p)?;
    let by_thickness = wanted.is_some();
    let amount = if by_thickness { 0.0 } else { p.f64("amount")? };
    let level = p.opt_f64("horizontal")?.unwrap_or(amount);
    let method = p.opt_str("method")?.unwrap_or("auto");
    if !["auto", "lcg", "cjk", "custom"].contains(&method) {
        return Err(p.bad(format!("`method` must be auto, lcg, cjk or custom, got `{method}`")));
    }
    let zones = match p.opt_object("zones")? {
        Some(m) => {
            only(&p, "zones", m, &["bottom", "top", "serifHeight"])?;
            let need = |field: &str| number(&p, "zones", m, field)?.ok_or_else(|| p.bad(format!("`zones` needs `{field}`")));
            Some((need("bottom")?, need("top")?, number(&p, "zones", m, "serifHeight")?.unwrap_or(0.0)))
        }
        None => None,
    };
    if method == "custom" && zones.is_none() {
        return Err(p.bad("the custom method needs `zones`"));
    }
    let keep = p.opt_str("keep")?;
    if let Some(other) = keep.filter(|keep| !["sidebearings", "width", "counters"].contains(keep)) {
        return Err(p.bad(format!("`keep` must be sidebearings, width or counters, got `{other}`")));
    }
    let cleanup = p.bool_or("cleanup", false)?;
    let options = |cx: &Cx, strokes: Option<Strokes>| {
        let method = match method {
            "cjk" => WeightMethod::Cjk,
            "auto" if cx.unicode.is_some_and(is_cjk) => WeightMethod::Cjk,
            _ => WeightMethod::Lcg,
        };
        let m = &cx.metrics;
        let (bottom, top, serif_height) = zones.unwrap_or((0.0, if is_lowercase(cx) { m.x_height } else { m.cap_height }, 0.0));
        let counters = if keep == Some("counters") { CounterMode::Retain } else { CounterMode::Squish };
        ChangeWeight {
            strokes,
            amount,
            level,
            em: cx.em,
            method,
            bottom,
            top,
            serif_height,
            counters,
            cleanup: cleanup && !cx.composite,
            grid: cx.grid,
        }
    };
    let first = Cx {
        glyph: "",
        master: "",
        metrics: Metrics { x_height: 500.0, cap_height: 700.0, ..Metrics::default() },
        unicode: None,
        width: 0.0,
        grid: 0.0,
        em: 1000.0,
        composite: false,
        whole: None,
    };
    validate(&p, sf::change_weight(&[], &options(&first, None)))?;
    let mut asked = match wanted {
        Some(wanted) => Some(Asked::new(Arc::clone(&s.doc()?.font), s.glyph_data()?, wanted)),
        None => None,
    };
    let out = run_layers(s, &p, "Change Weight", |cx, contours, work| {
        let strokes = asked.as_mut().map(|asked| asked.of(&p, cx.glyph, cx.master)).transpose()?;
        let options = options(cx, strokes);
        let out = sf::change_weight_within(contours, cx.whole.as_deref(), &options, work).map_err(|e| p.bad(format!("glyph `{}`: {e}", cx.glyph)))?;
        // A letter that is made lighter by an amount gets the whole change or none.
        if !by_thickness && (amount < 0.0 || level < 0.0) && out.share < 1.0 {
            return Ok(Some(Change { share: 0.0, ..Change::moved(contours.to_vec()) }));
        }
        let keep_width = keep == Some("width") || (keep.is_none() && options.method == WeightMethod::Cjk);
        let mut change =
            Change { contours: out.contours, width_change: out.width_change, rebuilt: out.rebuilt, stems: 0, map: out.map, share: out.share };
        if !keep_width && change.share > 0.0 {
            keep_sidebearings(contours, &mut change, cx.grid);
        }
        Ok(Some(change))
    })?;
    super::filter::remember_filter(s, "filter.changeWeight", v);
    Ok(out)
}

/// Moves what was made of `before` across, so that it begins where `before` began, and lets the width grow by what the
/// outline grew.
fn keep_sidebearings(before: &[Contour], change: &mut Change, grid: f64) {
    let across = |contours: &[Contour]| {
        contours.iter().filter_map(|c| c.to_bez().ok()).map(|path| path.bounding_box()).reduce(|a, b| a.union(b)).map(|b| (b.x0, b.x1))
    };
    let (Some((left, right)), Some((new_left, new_right))) = (across(before), across(&change.contours)) else { return };
    let round = |v: f64| round_to_grid(Point::new(v, 0.0), grid).x;
    let dx = round(left - new_left);
    for node in change.contours.iter_mut().flat_map(|c| &mut c.nodes) {
        node.point.x += dx;
    }
    change.map = std::mem::take(&mut change.map).shifted(dx);
    change.width_change = round((new_right - new_left) - (right - left));
}

/// Gives the straight diagonal strokes their old thickness back. The sidebearings stay where the filter put them: the
/// outline begins where it began, and the width grows by what the outline grows.
fn keep_diagonal_strokes(before: &[Contour], change: &mut Change, grid: f64) {
    let across = |contours: &[Contour]| {
        contours.iter().filter_map(|c| c.to_bez().ok()).map(|path| path.bounding_box()).reduce(|a, b| a.union(b)).map(|b| (b.x0, b.x1))
    };
    let Some((left, right)) = across(&change.contours) else { return };
    po::keep_diagonals(before, &mut change.contours, grid);
    let Some((new_left, new_right)) = across(&change.contours) else { return };
    let round = |v: f64| round_to_grid(Point::new(v, 0.0), grid).x;
    let dx = round(left - new_left);
    for node in change.contours.iter_mut().flat_map(|c| &mut c.nodes) {
        node.point.x += dx;
    }
    change.map = std::mem::take(&mut change.map).shifted(dx);
    change.width_change += round((new_right - new_left) - (right - left));
}

// ── filter.condenseExtend ───────────────────────────────────────────────────────────────────────

/// `{scale?: percent, add?: units}` of the parameter `key`, as (factor, add).
fn scale_add(p: &Params, key: &str) -> Result<Option<(f64, f64)>> {
    let Some(m) = p.opt_object(key)? else { return Ok(None) };
    only(p, key, m, &["scale", "add"])?;
    let scale = number(p, key, m, "scale")?.unwrap_or(100.0);
    Ok(Some((scale / 100.0, number(p, key, m, "add")?.unwrap_or(0.0))))
}

fn condense_extend(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("filter.condenseExtend", v)?;
    let counters = scale_add(&p, "counters")?;
    let sidebearings = scale_add(&p, "sidebearings")?;
    if counters.is_none() && sidebearings.is_none() {
        return Err(p.bad("give `counters` or `sidebearings`"));
    }
    let (counter_scale, counter_add) = counters.unwrap_or((1.0, 0.0));
    let (sidebearing_scale, sidebearing_add) = sidebearings.unwrap_or((1.0, 0.0));
    let options = |cx: &Cx| CondenseExtend {
        counter_scale,
        counter_add,
        sidebearing_scale,
        sidebearing_add,
        italic_angle: cx.metrics.italic_angle,
        width: cx.width,
        grid: cx.grid,
    };
    let first =
        Cx { glyph: "", master: "", metrics: Metrics::default(), unicode: None, width: 0.0, grid: 0.0, em: 1000.0, composite: false, whole: None };
    validate(&p, sf::condense_extend(&[], &options(&first)))?;
    let out = run_layers(s, &p, "Condense / Extend", |cx, contours, work| {
        let out =
            sf::condense_extend_within(contours, cx.whole.as_deref(), &options(cx), work).map_err(|e| p.bad(format!("glyph `{}`: {e}", cx.glyph)))?;
        let mut change =
            Change { contours: out.contours, width_change: out.width_change, rebuilt: out.rebuilt, stems: 0, map: out.map, share: out.share };
        keep_diagonal_strokes(contours, &mut change, cx.grid);
        Ok(Some(change))
    })?;
    super::filter::remember_filter(s, "filter.condenseExtend", v);
    Ok(out)
}

// ── filter.changeXHeight ────────────────────────────────────────────────────────────────────────

fn change_x_height(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("filter.changeXHeight", v)?;
    let to = p.f64("to")?;
    let from = p.opt_f64("from")?;
    let serif_height = p.opt_f64("serifHeight")?.unwrap_or(0.0);
    let options =
        |cx: &Cx| ChangeXHeight { from: from.unwrap_or(cx.metrics.x_height), to, serif_height, ascender: cx.metrics.ascender, grid: cx.grid };
    let font = s.font()?;
    let metrics = font.masters.first().map(|m| master_metrics(font, m)).unwrap_or_default();
    let first = Cx { glyph: "", master: "", metrics, unicode: None, width: 0.0, grid: 0.0, em: 1000.0, composite: false, whole: None };
    validate(&p, sf::change_x_height(&[], &options(&first)))?;
    let out = run_layers(s, &p, "Change x-Height", |cx, contours, _| {
        let o = options(cx);
        let out = sf::change_x_height(contours, &o).map_err(|e| p.bad(format!("glyph `{}`: {e}", cx.glyph)))?;
        Ok(Some(Change { map: PositionMap::XHeight(o), ..Change::moved(out) }))
    })?;
    super::filter::remember_filter(s, "filter.changeXHeight", v);
    Ok(out)
}
