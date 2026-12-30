//! The Filter menu: one `filter.*` command for each filter of
//! [`glyphcraft_pathops::filters::registry`], `filter.apply` (any filter by name, with the
//! arguments of its export string or its command's parameters), `filter.list` and
//! `filter.repeatLastFilter` (`docs/spec/11-filters.md`).
//!
//! A filter changes the paths of whole layers: one `glyph` or a `glyphs` list (Font View), the
//! first master's layer unless `layer` or `layers` names others. Components stay as they are;
//! a locked path changes like any other and keeps its lock. With `glyphs`, a locked glyph or one
//! without the named layer is skipped and listed in `skipped`; with one `glyph` it is an error. A
//! run over many glyphs is one undo step.
//!
//! Three operations the reference documents as filters are Path menu commands: Transformations,
//! Add Extremes and Remove Overlap. They are in the same registry under their export names, and
//! `filter.apply` runs them through their own commands.
//!
//! [`parse_filter_string`] reads an export-filter string (the `Filter` and `PreFilter` custom
//! parameters); export runs it with [`run_filter_string`].

pub use glyphcraft_engine_base::cmd::filter::*;

use std::collections::{BTreeSet, HashMap, HashSet};

use glyphcraft_geom::Point;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::super_smooth::resolved_shapes;
use glyphcraft_model::{Font, Layer, LayerSide, Node, NodeKind, Path, Shape, ShapeAttrs, shown_metrics};
use glyphcraft_pathops::filters::round_corners::corner_fit;
use glyphcraft_pathops::filters::{
    self, Args, Context, Filter, FilterString, Input, MAX_ITEMS, MAX_SCOPE_NAMES, MasterMetrics, Param, ParamKind, Slot, Value as Arg,
};
use glyphcraft_pathops::{Contour, Node as PNode, NodeKind as PKind};
use serde_json::{Map, Value, json};

use super::common::{Scope, each_layer, grid, in_range, master_metrics, scope};
use super::corner_made::{CornerKind, fitting, remember};
use super::keep_marks::{Marks, as_drawn, settled_shapes};
use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind, Targets};
use crate::settings::Reserved;

/// The parameters that say where a filter runs; everything else configures it.
const TARGET_KEYS: [&str; 12] =
    ["glyph", "glyphs", "layer", "layers", "side", "points", "segments", "segment", "shapes", "anchors", "guides", "annotations"];

const LAYER_TARGETS: &[TargetKind] = &[TargetKind::Glyphs, TargetKind::Layer];
const SELECTION_TARGETS: &[TargetKind] = &[TargetKind::Glyphs, TargetKind::Layer, TargetKind::Points, TargetKind::Segments];

/// A command's `run` is a plain function, so the command of the filter at registry position `I`
/// runs `slot::<I>`. The registry may hold at most this many filters.
const SLOTS: [Run; 16] = [
    slot::<0>, slot::<1>, slot::<2>, slot::<3>, slot::<4>, slot::<5>, slot::<6>, slot::<7>, slot::<8>, slot::<9>, slot::<10>, slot::<11>, slot::<12>,
    slot::<13>, slot::<14>, slot::<15>,
];

fn slot<const I: usize>(s: &mut Session, v: &Value) -> Result<Value> {
    let f = filters::registry().get(I).copied().ok_or_else(|| EngineError::Internal(format!("no filter at registry position {I}")))?;
    run_filter(s, v, f)
}

pub fn specs() -> Vec<CommandSpec> {
    let mut v: Vec<CommandSpec> = filters::registry()
        .iter()
        .zip(SLOTS)
        .map(|(f, run)| CommandSpec {
            id: f.id(),
            label: f.label(),
            menu: &["Filter"],
            shortcut: None,
            params: f.doc(),
            enabled: has_doc,
            run,
            journal: true,
            targets: if f.takes_selection() { SELECTION_TARGETS } else { LAYER_TARGETS },
            when: None,
            context: &[],
            files: &[],
            writes_files: false,
            showing_tab: None,
            own_text: &[],
        })
        .collect();
    v.extend([
        cmd!(
            "filter.apply",
            "Apply Filter",
            [],
            None,
            "{filter: name (the export name, e.g. \"RoundCorner\", or the command id, e.g. \"filter.roundCorners\"), args?: [items] (the export string's items after the name: \"20\", \"Key: value\") | {key: value} (the filter command's parameters), string?: export-filter string in place of filter and args (e.g. \"RoundCorner; 20; 1; exclude: a,b\"), include?: [names], exclude?: [names], glyph?: name | glyphs?: [names], layer?: id | layers?: [ids], points?, segments? (with glyph, for filters that take a selection)} runs a filter by name, as an export-time filter string does. Without glyph or glyphs, every glyph of the font; include or exclude narrow that list. Transformations, AddExtremes and RemoveOverlap run their Path menu commands. See filter.list for the names and parameters → the filter command's result with {filter: name, command: id, leftOut?: [names] (the glyphs include or exclude left out, when at most 1000)}",
            has_doc,
            apply
        )
        .targets(SELECTION_TARGETS),
        cmd!(
            query "filter.list",
            "List Filters",
            [],
            None,
            "{} every filter → {filters: [{name (export name), command, label, menu, origin: \"built-in\", selection: bool (takes points and segments), params: [{key, label, kind: \"number\" | \"integer\" | \"bool\" | \"choice\", min?, max?, choices?, default (null with sameAs: key when it takes that parameter's value), sameAs?, required, slot: {position: n} | {key: name} | null (not in the export string), doc}], string?: an export string with the defaults (absent when the filter has no string form), doc}], last: {command, label} of the filter that filter.repeatLastFilter would run, or null}",
            always,
            list
        ),
        cmd!(
            "filter.repeatLastFilter",
            "Repeat Last Filter",
            [],
            Some("Cmd+R"),
            "{glyph: name | glyphs: [names], layer?: id | layers?: [ids], points?, segments?} runs the last filter of the session again (the last filter.* command, or filter.apply), with the same settings, on these targets: `points` and `segments` narrow a filter that takes a node selection (Round Corners rounds only those corners) and are dropped for one that changes whole layers → that filter's result with {repeated: {command, params}}",
            can_repeat,
            repeat
        )
        .targets(SELECTION_TARGETS),
    ]);
    v
}

// ── Filter commands ─────────────────────────────────────────────────────────────────────────────

fn run_filter(s: &mut Session, params: &Value, f: &'static dyn Filter) -> Result<Value> {
    let p = Params::new(f.id(), params)?;
    let mut given: Vec<(&str, Input)> = Vec::new();
    for param in f.params() {
        if let Some(value) = p.get(param.key) {
            given.push((param.key, input(&p, param.key, value)?));
        }
    }
    let args = Args::new(f.params(), given).map_err(|e| p.bad(e))?;
    let font = s.font()?;
    let scope = scope(&p, font)?;
    let only = chosen_paths(&p, f, &scope, font)?;
    for key in ["side", "shapes", "anchors", "guides", "annotations"] {
        if p.get(key).is_some() && !(key == "shapes" && only.is_some()) {
            return Err(p.bad(format!("`{key}` is not taken: a filter changes the paths of whole layers")));
        }
    }
    let selected = if ["points", "segments", "segment"].iter().any(|k| p.get(k).is_some()) {
        if !f.takes_selection() {
            return Err(p.bad("this filter changes whole layers: `points` and `segments` are not taken"));
        }
        if !scope.single || p.get("layers").is_some() {
            return Err(p.bad("`points` and `segments` name nodes in one layer: give `glyph` and at most one `layer`"));
        }
        let t = Targets::parse(&p)?;
        t.resolve(font)?;
        Some(t)
    } else {
        None
    };
    let masters = master_data(font);
    let angles = glyph_angles(font, &scope, &*s.glyph_data()?);
    let step = grid(font);
    let font_quadratic = font.draws_quadratic();
    let matching = font.masters.len() > 1;
    // Chosen before the first master changes, for all of them.
    let alike = args.flag("compatible") && selected.is_none();
    let corners = if alike { corners_of(font, &scope) } else { HashMap::new() };
    // The glyphs an offset in place could not be drawn for.
    let in_place = args.flag("exactWhereThin") && args.flag("keepCompatible") && !args.flag("makeStroke") && !args.flag("autoStroke");
    let mut thin: Vec<String> = Vec::new();
    let out = s.edit(f.label(), |font| {
        each_layer(font, &scope, f.id(), |name, layer| {
            let nodes = |layer: &Layer| -> Vec<usize> {
                layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p.nodes.len()) } else { None }).collect()
            };
            let before = if in_place { nodes(layer) } else { Vec::new() };
            let data = masters.get(&layer.master);
            let mut metrics = data.map(|d| d.metrics).unwrap_or_default();
            if let Some(angle) = angles.get(&(name.to_string(), layer.master.clone())) {
                metrics.italic_angle = *angle;
            }
            let cx = Context {
                grid: step,
                quadratic: glyphcraft_model::curve_type::quadratic_curves(&layer.shapes).unwrap_or(font_quadratic),
                vertical_stems: data.map(|d| d.vertical.as_slice()).unwrap_or_default(),
                horizontal_stems: data.map(|d| d.horizontal.as_slice()).unwrap_or_default(),
                metrics,
                matching,
                ..Context::default()
            };
            let corners = alike.then(|| corners.get(&(name.to_string(), layer.id.clone())).map(Vec::as_slice).unwrap_or_default());
            let left = filter_layer(&p, layer, f, &args, cx, (selected.as_ref(), only.as_ref(), corners))?;
            if in_place && nodes(layer) != before && thin.last().is_none_or(|last| last != name) {
                thin.push(name.to_owned());
            }
            Ok(left)
        })
    })?;
    let mut v = out.to_json();
    if !thin.is_empty()
        && let Some(o) = v.as_object_mut()
    {
        o.insert("thin".into(), json!(thin));
    }
    if f.has_string_form()
        && let Some(o) = v.as_object_mut()
    {
        o.insert("string".into(), json!(FilterString::write(f, &args, &[], &[])));
    }
    remember_filter(s, f.id(), params);
    Ok(v)
}

/// The filters that also change some paths of a layer alone, named in `shapes`.
const TAKES_PATHS: [&str; 1] = ["filter.offsetCurve"];

/// The paths that `shapes` names, for a filter that takes them; `None` without the list.
fn chosen_paths(p: &Params, f: &dyn Filter, scope: &Scope, font: &Font) -> Result<Option<HashSet<usize>>> {
    if p.get("shapes").is_none() || !TAKES_PATHS.contains(&f.id()) {
        return Ok(None);
    }
    if !scope.single || p.get("layers").is_some() {
        return Err(p.bad("`shapes` names paths in one layer: give `glyph` and at most one `layer`"));
    }
    let t = Targets::parse(p)?;
    t.resolve(font)?;
    Ok(Some(t.shapes.iter().copied().collect()))
}

/// The italic angle of each glyph of `scope` in each master, which a script's `italicAngle`
/// entry can set apart from the master's.
pub(crate) fn glyph_angles(font: &Font, scope: &Scope, data: &GlyphData) -> HashMap<(String, String), f64> {
    let mut out = HashMap::new();
    for glyph in scope.glyphs.iter().filter_map(|name| font.glyph(name)) {
        for master in font.masters.iter() {
            if let Some(angle) = shown_metrics::glyph_italic_angle(font, master, Some(glyph), Some(data)) {
                out.insert((glyph.name.clone(), master.id.clone()), angle);
            }
        }
    }
    out
}

/// What a filter reads of a master.
struct MasterData {
    vertical: Vec<f64>,
    horizontal: Vec<f64>,
    metrics: MasterMetrics,
}

fn master_data(font: &Font) -> HashMap<String, MasterData> {
    font.masters
        .iter()
        .map(|m| {
            let stems = |horizontal: bool| -> Vec<f64> {
                let widths: Vec<f64> = font.stem_widths(m, horizontal).into_iter().filter(|v| v.is_finite()).collect();
                if widths.iter().any(|v| *v > 0.0) { widths } else { font.first_stem(m, horizontal).into_iter().collect() }
            };
            let mm = master_metrics(font, m);
            let metrics = MasterMetrics {
                units_per_em: f64::from(font.units_per_em),
                ascender: mm.ascender,
                descender: mm.descender,
                cap_height: mm.cap_height,
                x_height: mm.x_height,
                italic_angle: mm.italic_angle,
            };
            (m.id.clone(), MasterData { vertical: stems(false), horizontal: stems(true), metrics })
        })
        .collect()
}

/// The filters that copy a layer's foreground to its background before they change it, so the
/// original stays at hand (`background.usedByFilters`).
const BACK_UP_FIRST: [&str; 1] = ["filter.hatchOutline"];

/// Runs `f` on the paths of `layer`, but for locked ones. `selected`: the node selection of a single-layer
/// run. `only`: the paths it changes, instead of all.
fn filter_layer(
    p: &Params,
    layer: &mut Layer,
    f: &dyn Filter,
    args: &Args,
    cx: Context,
    (selected, only, corners): (Option<&Targets>, Option<&HashSet<usize>>, Option<&[(usize, usize)]>),
) -> Result<Option<String>> {
    // Rounded corners keep the look of the rest of a path, and with it the super-smooth nodes. Any other filter makes new outlines.
    let look = f.id() == "filter.roundCorners" && !args.flag("visualCorrections");
    let read = if look { settled_shapes(&layer.shapes) } else { resolved_shapes(&layer.shapes) }.into_owned();
    let (contours, slots, sources) = layer_contours(&read, only);
    if contours.is_empty() {
        return Ok(None);
    }
    // Without a selection a filter changes the whole layer; one that names only handles
    // must not read as none.
    let whole = !selected.is_some_and(Targets::has_lists);
    if !whole && selected.is_none_or(|t| selection(layer, t, &slots).is_empty()) {
        return Ok(Some("the selection has no corner".into()));
    }
    let runs = runs_alike(&read, &slots);
    if runs.len() < 2 {
        return filter_paths(p, layer, f, args, cx, &read, (contours, slots, sources), (selected, corners), look, &mut false).map(|()| None);
    }
    // From the last one on: another number of paths moves only what comes after them.
    let mut kept = false;
    for run in runs.iter().rev() {
        let part = layer_contours(&read, Some(run));
        if !whole && selected.is_none_or(|t| selection(layer, t, &part.1).is_empty()) {
            continue;
        }
        filter_paths(p, layer, f, args, cx, &read, part, (selected, corners), look, &mut kept)?;
    }
    Ok(None)
}

/// The paths `slots` of `shapes`, taken together where they follow each other and look the same: a layer in color paints such a run
/// as one shape, and a filter must not make one outline of two colors.
fn runs_alike(shapes: &[Shape], slots: &[usize]) -> Vec<HashSet<usize>> {
    // The label is only for the eye of the designer.
    let look = |slot: usize| path_at(shapes, slot).map(|path| ShapeAttrs { color: None, ..path.info.attrs.clone() });
    let mut runs: Vec<HashSet<usize>> = Vec::new();
    let mut before = None;
    for &slot in slots {
        let now = look(slot);
        match runs.last_mut() {
            Some(run) if before == now => {
                run.insert(slot);
            }
            _ => runs.push(HashSet::from([slot])),
        }
        before = now;
    }
    runs
}

/// Runs `f` on the contours of some paths of `layer`, which are painted as one. `kept`: the background has the drawing from before.
#[allow(clippy::too_many_arguments)]
fn filter_paths(
    p: &Params,
    layer: &mut Layer,
    f: &dyn Filter,
    args: &Args,
    cx: Context,
    read: &[Shape],
    (contours, slots, sources): (Vec<Contour>, Vec<usize>, Vec<(usize, usize)>),
    (selected, corners): (Option<&Targets>, Option<&[(usize, usize)]>),
    look: bool,
    kept: &mut bool,
) -> Result<()> {
    // A radius of 0 rounds nothing. The registry would still add the nodes of a rounding, of no length.
    if f.id() == "filter.roundCorners" && args.number("radius") <= 0.0 {
        return Ok(());
    }
    let picked = selected.map(|t| selection(layer, t, &slots)).unwrap_or_default();
    // With `compatible` the nodes that are named are rounded, whatever they look like here.
    let alike = args.flag("compatible");
    let corners =
        corners.map(|corners| in_contours(corners.iter().copied(), &slots)).or_else(|| (alike && selected.is_some()).then(|| picked.clone()));
    let cx = Context { selection: &picked, corners: corners.as_deref(), ..cx };
    let out = f.apply(&contours, args, &cx).map_err(|e| p.bad(e.to_string()))?;
    if out == contours {
        return Ok(());
    }
    if BACK_UP_FIRST.contains(&f.id()) && !std::mem::replace(kept, true) {
        // As Selection to Background with nothing selected: the background becomes a copy.
        super::background::copy_side(layer, LayerSide::Foreground, None, false);
    }
    let rounds = look && !picked.is_empty();
    let sharp: Vec<Option<Path>> = slots.iter().map(|s| path_at(read, *s).filter(|_| rounds).cloned()).collect();
    write_back(p, layer, (read, cx.grid), &slots, &sources, out)?;
    for (c, (slot, sharp)) in slots.iter().zip(sharp).enumerate() {
        let Some(sharp) = sharp else { continue };
        let corners: Vec<usize> = picked
            .iter()
            .filter(|(contour, node)| *contour == c && (alike || contours.get(c).is_some_and(|contour| corner_fit(contour, *node).is_some())))
            .map(|(_, node)| *node)
            .collect();
        if let Some(Shape::Path(cut)) = layer.shapes.get_mut(*slot) {
            remember(&sharp, cut, &corners, CornerKind::Round, |corner| fitting(&sharp, corner, CornerKind::Round, args.number("radius")));
        }
    }
    Ok(())
}

fn path_at(shapes: &[Shape], at: usize) -> Option<&Path> {
    match shapes.get(at) {
        Some(Shape::Path(path)) => Some(path),
        _ => None,
    }
}

/// The paths among `shapes` as contours, the shape index of each, and the (shape, node)
/// address of every node; a node's tag is its index in that list. `only` names the paths to take, instead of all that are not locked.
fn layer_contours(shapes: &[Shape], only: Option<&HashSet<usize>>) -> (Vec<Contour>, Vec<usize>, Vec<(usize, usize)>) {
    let (mut contours, mut slots, mut sources) = (Vec::new(), Vec::new(), Vec::new());
    for (si, shape) in shapes.iter().enumerate().filter(|(si, _)| only.is_none_or(|only| only.contains(si))) {
        let Shape::Path(path) = shape else { continue };
        if only.is_none() && path.info.locked {
            continue;
        }
        let nodes = path
            .nodes
            .iter()
            .enumerate()
            .map(|(ni, n)| {
                sources.push((si, ni));
                PNode { point: Point::new(n.x, n.y), kind: pkind(n.kind), smooth: n.smooth, tag: Some(sources.len() - 1) }
            })
            .collect();
        contours.push(Contour::new(path.closed, nodes));
        slots.push(si);
    }
    (contours, slots, sources)
}

/// The selected on-curve nodes as (contour, node): selected nodes, and both end nodes of selected
/// segments. Handles select no corner.
fn selection(layer: &Layer, t: &Targets, slots: &[usize]) -> Vec<(usize, usize)> {
    let path = |s: usize| match layer.shapes.get(s) {
        Some(Shape::Path(p)) => Some(p),
        _ => None,
    };
    let mut nodes: Vec<(usize, usize)> = Vec::new();
    for &(s, n) in &t.points {
        if path(s).and_then(|p| p.nodes.get(n)).is_some_and(Node::on_curve) {
            nodes.push((s, n));
        }
    }
    for &(s, n) in &t.segments {
        if let Some(seg) = path(s).and_then(|p| p.segment_ending_at(n)) {
            nodes.push((s, seg.start));
            nodes.push((s, seg.end));
        }
    }
    in_contours(nodes.into_iter(), slots)
}

/// Nodes by their (shape, node) address as (contour, node), each once. `slots` has the shape of each contour.
fn in_contours(nodes: impl Iterator<Item = (usize, usize)>, slots: &[usize]) -> Vec<(usize, usize)> {
    let contours: HashMap<usize, usize> = slots.iter().enumerate().map(|(contour, shape)| (*shape, contour)).collect();
    let mut seen = HashSet::new();
    nodes.filter_map(|(shape, node)| Some((*contours.get(&shape)?, node))).filter(|at| seen.insert(*at)).collect()
}

/// The corners to round with `compatible` in the layers of `scope`, by glyph and layer: the same nodes in every layer of a glyph that
/// is built the same way, its sources outside the scope included.
fn corners_of(font: &Font, scope: &Scope) -> HashMap<(String, String), Places> {
    let mut out = HashMap::new();
    for glyph in scope.glyphs.iter().filter_map(|name| font.glyph(name)) {
        let layers: Vec<&Layer> = glyph.layers.iter().filter(|layer| layer.is_source_layer() || scope.layers.contains(&layer.id)).collect();
        for (layer, corners) in layers.iter().zip(corners_alike(&layers, false)) {
            out.insert((glyph.name.clone(), layer.id.clone()), corners);
        }
    }
    out
}

/// Replaces the filtered paths of `layer` with `out`, made from `read`, the shapes in the form the filter read, on the grid of `step`. With as many results as inputs, each takes
/// its input's place; otherwise all of them take the place of the first input. A path has the
/// attributes of the input its first surviving node came from, or of the input in its place where none survived: the inputs
/// look the same ([`runs_alike`]). The first path from an input keeps its identifier, and a surviving node keeps its name and user
/// data. A path that comes back as it was read is the drawn one, super-smooth nodes included.
fn write_back(
    p: &Params,
    layer: &mut Layer,
    (read, step): (&[Shape], f64),
    slots: &[usize],
    sources: &[(usize, usize)],
    out: Vec<Contour>,
) -> Result<()> {
    let old = |s: usize| path_at(read, s);
    // By their places among these the marks know the paths.
    let drawn: Vec<(usize, &Path)> = slots.iter().filter_map(|&s| Some((s, path_at(&layer.shapes, s)?))).collect();
    let marks = Marks::of(drawn.iter().map(|(_, path)| *path));
    let places: HashMap<usize, usize> = drawn.iter().enumerate().map(|(i, (s, _))| (*s, i)).collect();
    let mut claimed = HashSet::new();
    let mut paths = Vec::with_capacity(out.len());
    let (mut firsts, mut from) = (Vec::with_capacity(out.len()), Vec::with_capacity(out.len()));
    for c in out {
        let first = c.nodes.iter().find_map(|n| n.tag).and_then(|t| sources.get(t)).map(|(s, _)| *s);
        let mut path = Path::new(c.closed, Vec::with_capacity(c.nodes.len()));
        path.id = first.and_then(old).map(|src| src.id).unwrap_or_default();
        if let Some(src) = first.filter(|s| claimed.insert(*s)).and_then(old) {
            path.info = src.info.clone();
            path.extra = src.extra.clone();
        } else if let Some(like) = first.or_else(|| slots.get(paths.len()).or(slots.first()).copied()).and_then(old)
            && !like.info.attrs.is_empty()
        {
            path.info.attrs = like.info.attrs.clone();
        }
        for n in &c.nodes {
            let (x, y) = (n.point.x, n.point.y);
            if !(in_range(x) && in_range(y)) {
                return Err(p.bad(format!("the result has a point ({x}, {y}) outside the coordinate range")));
            }
            let source = n.tag.and_then(|t| sources.get(t)).and_then(|&(s, i)| old(s).and_then(|p| p.nodes.get(i)));
            let mut node = source.cloned().unwrap_or_else(|| Node::new(x, y, mkind(n.kind)));
            node.x = x;
            node.y = y;
            node.set_kind(mkind(n.kind));
            node.smooth = n.smooth && n.on_curve();
            if !node.smooth {
                node.tangent = false;
            }
            path.nodes.push(node);
        }
        let sources = c.nodes.iter().filter_map(|n| sources.get(n.tag?)).filter_map(|(s, _)| places.get(s).copied());
        from.push(Some(sources.collect::<BTreeSet<usize>>()));
        firsts.push(first);
        paths.push(path);
    }
    marks.put_from(from.into_iter().zip(&mut paths).collect(), step);
    for (first, path) in firsts.into_iter().zip(&mut paths) {
        if let Some((read, drawn)) = first.and_then(|s| Some((old(s)?, path_at(&layer.shapes, s)?))) {
            as_drawn(path, read, drawn);
        }
    }
    let paths: Vec<Shape> = paths.into_iter().map(Shape::Path).collect();
    if paths.len() == slots.len() {
        for (&s, path) in slots.iter().zip(paths) {
            if let Some(shape) = layer.shapes.get_mut(s) {
                *shape = path;
            }
        }
        return Ok(());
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

fn pkind(k: NodeKind) -> PKind {
    match k {
        NodeKind::Line => PKind::Line,
        NodeKind::Curve => PKind::Curve,
        NodeKind::QCurve => PKind::QCurve,
        NodeKind::OffCurve => PKind::OffCurve,
    }
}

fn mkind(k: PKind) -> NodeKind {
    match k {
        PKind::Line => NodeKind::Line,
        PKind::Curve => NodeKind::Curve,
        PKind::QCurve => NodeKind::QCurve,
        PKind::OffCurve => NodeKind::OffCurve,
    }
}

fn apply(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("filter.apply", v)?;
    // The filter string, from `string` or from `filter` and `args`.
    let mut fs = match (p.opt_str("string")?, p.get("filter")) {
        (Some(_), Some(_)) => return Err(p.bad("give `string`, or `filter` with `args`, not both")),
        (Some(_), None) if p.get("args").is_some() => return Err(p.bad("`string` holds the arguments: give it or `args`, not both")),
        (Some(text), None) => parse_filter_string(text).map_err(|e| p.bad(format!("`string`: {e}")))?,
        (None, _) => {
            let name = p.str("filter")?;
            let mut fs = FilterString { name: name.to_string(), ..Default::default() };
            if let Some(Value::Array(items)) = p.get("args") {
                if items.len() >= MAX_ITEMS {
                    return Err(p.bad(format!("`args` holds {} items; at most {} are allowed", items.len(), MAX_ITEMS - 1)));
                }
                let mut text = name.to_string();
                for item in items {
                    let item = match item {
                        Value::String(t) if !t.contains(';') => t.clone(),
                        Value::Number(n) => n.to_string(),
                        Value::Bool(b) => u8::from(*b).to_string(),
                        other => {
                            return Err(
                                p.bad(format!("`args` must hold strings without semicolons or numbers, found {}", crate::params::kind(other)))
                            );
                        }
                    };
                    text.push(';');
                    text.push_str(&item);
                }
                fs = parse_filter_string(&text).map_err(|e| p.bad(format!("`args`: {e}")))?;
            }
            fs
        }
    };
    let object = match p.get("args") {
        Some(Value::Object(m)) => Some(m),
        Some(Value::Array(_)) | None => None,
        Some(other) => return Err(p.bad(format!("`args` must be a list of items or an object of parameters, got {}", crate::params::kind(other)))),
    };
    let entry = find(&fs.name).ok_or_else(|| p.bad(format!("unknown filter `{}`; the filters are {}", fs.name, names().join(", "))))?;
    for (key, list) in [("include", &mut fs.include), ("exclude", &mut fs.exclude)] {
        let Some(names) = p.opt_strings(key)? else { continue };
        if !list.is_empty() {
            return Err(p.bad(format!("`{key}` is given in the filter string and as a parameter")));
        }
        if names.len() > MAX_SCOPE_NAMES {
            return Err(p.bad(format!("`{key}` names more than {MAX_SCOPE_NAMES} glyphs")));
        }
        *list = names.into_iter().map(str::to_string).collect();
    }
    if !fs.include.is_empty() && !fs.exclude.is_empty() {
        return Err(p.bad("give `include` or `exclude`, not both"));
    }

    // The command and its settings.
    let (command, mut params) = match (entry, object) {
        (Entry::Contour(f), Some(object)) => {
            let mut given = Vec::with_capacity(object.len());
            for (key, value) in object {
                if !value.is_null() {
                    given.push((key.as_str(), input(&p, key, value)?));
                }
            }
            let args = Args::new(f.params(), given).map_err(|e| p.bad(format!("`args`: {e}")))?;
            (f.id(), args_json(&args))
        }
        (Entry::Contour(f), _) if !f.has_string_form() => return Err(p.bad(no_string_form(f))),
        (Entry::Contour(f), _) => {
            let args = f.read_items(&fs.items).map_err(|e| p.bad(format!("{}: {e}", fs.name)))?;
            (f.id(), args_json(&args))
        }
        (Entry::Command(name, id), Some(object)) => {
            if let Some(key) = object.keys().find(|k| TARGET_KEYS.contains(&k.as_str()) || k.as_str() == "string") {
                return Err(p.bad(format!("`args` holds the settings of {name}; give `{key}` outside it")));
            }
            (id, object.clone())
        }
        (Entry::Command(name, id), _) if name == "Transformations" => {
            let text = FilterString { name: name.to_string(), items: fs.items.clone(), ..Default::default() }.to_string();
            let mut m = Map::new();
            m.insert("string".into(), json!(text));
            (id, m)
        }
        (Entry::Command(name, id), _) => {
            if let Some(item) = fs.items.first() {
                return Err(p.bad(format!("{name} takes no arguments, got \"{item}\"")));
            }
            (id, Map::new())
        }
    };

    // The targets: every glyph unless `glyph` or `glyphs` names some, narrowed by include and
    // exclude.
    for key in TARGET_KEYS {
        if let Some(value) = p.get(key) {
            params.insert(key.into(), value.clone());
        }
    }
    let font = s.font()?;
    let mut left_out = Vec::new();
    if let Some(glyph) = p.opt_str("glyph")? {
        if !fs.includes(glyph) {
            left_out.push(glyph.to_string());
        }
    } else {
        let all = match p.opt_glyphs("glyphs", font)? {
            Some(g) => g,
            None => {
                // Every glyph that has one of the layers asked for.
                let layers = match p.get("layers") {
                    Some(_) => p.strings("layers")?,
                    None => Vec::new(),
                };
                let there = |g: &glyphcraft_model::Glyph| layers.is_empty() || g.layers.iter().any(|l| layers.contains(&l.id.as_str()));
                font.glyphs.as_arcs().iter().filter(|g| there(g)).map(|g| g.name.clone()).collect()
            }
        };
        let (kept, out): (Vec<String>, Vec<String>) = all.into_iter().partition(|g| fs.includes(g));
        left_out = out;
        params.insert("glyphs".into(), json!(kept));
    }
    let nothing = params.get("glyphs").and_then(Value::as_array).is_some_and(Vec::is_empty) || (params.contains_key("glyph") && !left_out.is_empty());
    // A list that names the glyphs names all of them: the glyphs their components show are not added.
    if matches!(command, "filter.adjustStems" | "filter.changeWeight" | "filter.condenseExtend") && !(fs.include.is_empty() && fs.exclude.is_empty())
    {
        params.insert("components".into(), json!(false));
    }
    if command == "path.removeOverlap" {
        // A filter changes locked paths too.
        params.insert("ignoreLocks".into(), json!(true));
    }
    let mut v = if nothing { json!({"glyphs": [], "skipped": []}) } else { s.execute(command, &Value::Object(params))? };
    if let Some(o) = v.as_object_mut() {
        o.insert("filter".into(), json!(fs.name));
        o.insert("command".into(), json!(command));
        if !left_out.is_empty() && left_out.len() <= MAX_REPORTED {
            o.insert("leftOut".into(), json!(left_out));
        }
    }
    Ok(v)
}

/// Most glyph names `filter.apply` lists as left out by `include` or `exclude`.
const MAX_REPORTED: usize = 1_000;

// ── filter.list ─────────────────────────────────────────────────────────────────────────────────

fn list(s: &mut Session, _: &Value) -> Result<Value> {
    let mut out: Vec<Value> = filters::registry()
        .iter()
        .map(|f| {
            let mut entry = json!({
                "name": f.name(),
                "command": f.id(),
                "label": f.label(),
                "menu": ["Filter"],
                "origin": "built-in",
                "selection": f.takes_selection(),
                "params": f.params().iter().map(param_json).collect::<Vec<_>>(),
                "doc": f.doc(),
            });
            if f.has_string_form()
                && let Some(o) = entry.as_object_mut()
            {
                o.insert("string".into(), json!(FilterString::write(*f, &Args::defaults(f.params()), &[], &[])));
            }
            entry
        })
        .collect();
    for (name, id, label, menu) in COMMAND_FILTERS {
        let Some(spec) = super::registry::find(id) else { continue };
        out.push(json!({
            "name": name,
            "command": id,
            "label": label,
            "menu": menu,
            "origin": "built-in",
            "selection": spec.targets.contains(&TargetKind::Points),
            "params": [],
            "doc": spec.params,
        }));
    }
    Ok(json!({"filters": out, "last": last_named(s)}))
}

fn param_json(p: &Param) -> Value {
    let mut m = Map::new();
    m.insert("key".into(), json!(p.key));
    m.insert("label".into(), json!(p.label));
    match p.kind {
        ParamKind::Number { min, max } => {
            m.insert("kind".into(), json!("number"));
            m.insert("min".into(), json!(min));
            m.insert("max".into(), json!(max));
        }
        ParamKind::Integer { min, max } => {
            m.insert("kind".into(), json!("integer"));
            m.insert("min".into(), json!(min));
            m.insert("max".into(), json!(max));
        }
        ParamKind::Bool => {
            m.insert("kind".into(), json!("bool"));
        }
        ParamKind::Choice(words) => {
            m.insert("kind".into(), json!("choice"));
            m.insert("choices".into(), json!(words));
        }
    }
    let default = match p.default {
        Arg::Number(n) => json!(n),
        Arg::Bool(b) => json!(b),
        Arg::Word(w) => json!(w),
        Arg::SameAs(other) => {
            m.insert("sameAs".into(), json!(other));
            Value::Null
        }
    };
    m.insert("default".into(), default);
    m.insert("required".into(), json!(p.required));
    let slot = match p.slot {
        Slot::Position(n) => json!({"position": n}),
        Slot::Key(k) => json!({"key": k}),
        Slot::None => Value::Null,
    };
    m.insert("slot".into(), slot);
    m.insert("doc".into(), json!(p.doc));
    Value::Object(m)
}

// ── filter.repeatLastFilter ─────────────────────────────────────────────────────────────────────

/// The last filter run in this session, from the journal: a `filter.*` command of the registry,
/// or `filter.apply`, run by itself or as a step of a `command.batch`. A step of a batch that names its
/// layers (`everyMaster: false` or `"listed"`) is given with `matchLayers: false` when the steps with this filter don't
/// name all the masters: repeated, it is for the layer in hand alone.
pub fn last_filter(s: &Session) -> Option<(String, Value)> {
    let kept = || s.settings().reserved::<(String, Value)>(Reserved::LastFilter).ok().flatten().filter(|(id, _)| is_filter(id));
    s.journal()
        .iter()
        .rev()
        .find_map(|(id, params)| {
            if is_filter(id) {
                return Some((id.clone(), params.clone()));
            }
            let steps = params.get("steps").filter(|_| id == "command.batch")?.as_array()?;
            let names_layers = params.get("everyMaster").is_some_and(|every| *every == Value::Bool(false) || every.as_str() == Some("listed"));
            steps.iter().rev().find_map(|step| {
                let id = step.get("command")?.as_str().filter(|id| is_filter(id))?;
                let mut params = step.get("params").cloned().unwrap_or_default();
                let of_it = steps.iter().filter(|other| other.get("command") == step.get("command"));
                let chosen = names_layers && !for_all_masters(s, of_it);
                if let Some(map) = params.as_object_mut().filter(|_| chosen) {
                    map.insert("matchLayers".into(), Value::Bool(false));
                }
                Some((id.to_string(), params))
            })
        })
        .or_else(kept)
}

/// The filters outside the registry; with those in it, what runs again.
const OTHER_FILTERS: [&str; 7] = [
    "filter.apply",
    "filter.adjustStems",
    "filter.changeWeight",
    "filter.condenseExtend",
    "filter.changeXHeight",
    "filter.nonLinearTransform",
    "path.simplify",
];

fn is_filter(id: &str) -> bool {
    OTHER_FILTERS.contains(&id) || filters::registry().iter().any(|f| f.id() == id)
}

/// Keeps the filter that has just run and its settings, so that it can be repeated after a restart.
pub(super) fn remember_filter(s: &mut Session, id: &str, params: &Value) {
    // A preview may not change the settings.
    if s.is_previewing() {
        return;
    }
    let mut params = params.as_object().cloned().unwrap_or_default();
    for key in TARGET_KEYS {
        params.remove(key);
    }
    // Settings too large to keep leave nothing to repeat, not an older filter.
    if s.settings_mut().set_reserved(Reserved::LastFilter, &(id, params)).is_err() {
        s.settings_mut().clear_reserved(Reserved::LastFilter);
    }
}

/// The last filter and the name the menu gives it.
fn last_named(s: &Session) -> Value {
    let Some((id, params)) = last_filter(s) else { return Value::Null };
    let named = params.get("filter").and_then(Value::as_str).filter(|_| id == "filter.apply");
    let label = named
        .and_then(|name| filters::registry().iter().find(|f| f.name() == name || f.id() == name).map(|f| f.label()))
        .or_else(|| super::registry::find(&id).map(|c| c.label));
    json!({"command": id, "label": label})
}

/// Whether `steps` of a batch name every master of the font between them; one that names no layer is for the first.
fn for_all_masters<'a>(s: &'a Session, steps: impl Iterator<Item = &'a Value>) -> bool {
    let masters = s.font().map(|font| font.masters.as_slice()).unwrap_or_default();
    let mut layers: HashSet<&str> = HashSet::new();
    for step in steps {
        let mut named = step.get("params").into_iter().flat_map(layers_in).peekable();
        if named.peek().is_none() {
            layers.extend(masters.first().map(|m| m.id.as_str()));
        }
        layers.extend(named);
    }
    masters.iter().all(|m| layers.contains(m.id.as_str()))
}

/// The layers that the parameters of a step name.
fn layers_in(params: &Value) -> impl Iterator<Item = &str> {
    let listed = params.get("layers").and_then(Value::as_array).into_iter().flatten();
    params.get("layer").into_iter().chain(listed).filter_map(Value::as_str)
}

fn can_repeat(s: &Session) -> std::result::Result<(), String> {
    has_doc(s)?;
    last_filter(s).map(|_| ()).ok_or_else(|| "no filter has run yet".into())
}

/// Whether the filter a `filter.apply` call with `params` names takes a node selection.
fn applied_takes_selection(params: &Map<String, Value>) -> bool {
    let text = |key: &str| params.get(key).and_then(Value::as_str);
    let name = text("filter").map(str::to_string).or_else(|| text("string").and_then(|t| FilterString::parse(t).ok()).map(|fs| fs.name));
    match name.and_then(|name| find(&name)) {
        Some(Entry::Contour(f)) => f.takes_selection(),
        Some(Entry::Command(_, id)) => super::registry::find(id).is_some_and(|c| c.targets.contains(&TargetKind::Points)),
        None => false,
    }
}

fn repeat(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("filter.repeatLastFilter", v)?;
    if p.get("glyph").is_none() && p.get("glyphs").is_none() {
        return Err(p.bad("`glyph` or `glyphs` is required"));
    }
    let (id, last) = last_filter(s).ok_or_else(|| p.bad("no filter has run yet"))?;
    let mut params = match last {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    // The current targets replace the last run's; a node selection only reaches a filter that
    // takes one, and any other changes the whole layer.
    let takes_selection = if id == "filter.apply" {
        applied_takes_selection(&params)
    } else {
        filters::registry().iter().find(|f| f.id() == id).is_some_and(|f| f.takes_selection())
    };
    for key in TARGET_KEYS {
        params.remove(key);
        let selection = matches!(key, "points" | "segments" | "segment");
        if let Some(value) = p.get(key)
            && (takes_selection || !selection)
        {
            params.insert(key.into(), value.clone());
        }
    }
    let params = Value::Object(params);
    let mut out = s.execute(&id, &params)?;
    if let Some(o) = out.as_object_mut() {
        o.insert("repeated".into(), json!({"command": id, "params": params}));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A filter past the last slot would get no command.
    #[test]
    fn every_registered_filter_has_a_command_slot() {
        // Makes the command tables known.
        let _ = glyphcraft_engine::Session::new();
        assert!(filters::registry().len() <= SLOTS.len(), "add slots to SLOTS");
        for f in filters::registry() {
            assert!(find_command(f.id()).is_some(), "{} has no command", f.id());
        }
    }
}
