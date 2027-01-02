//! Autotrace: the image behind a letter traced into outlines ([`super::traced_letter`]).
//! Rows: `glyph.autotraceImage`, and `image.getTracedOutline`, which gives the outline and changes nothing.
//!
//! Images are decoded and traced before the edit, which then applies every glyph's result as one undo step. The numbers of a letter
//! on a page of Trace Pages are kept with the work on that page in the same step.

use std::sync::Arc;

use glyphcraft_geom::{BezPath, Point, Vec2, round_point};
use glyphcraft_model::{Font, Glyph, Layer, MAX_COORDINATE, MAX_OUTLINE_ELEMENTS, Node, NodeKind, Path, Shape};
use glyphcraft_pathops::Contour;
use glyphcraft_pathops::trace;
use serde_json::{Value, json};

use super::layers::new_layer_id;
use super::trace_pages::beside;
use super::traced_letter::{self, Bench, Found, Shared, Source, Untraced, Wanted, picture_of};
use super::*;
use crate::EngineError;
use crate::params::{Params, TargetKind};

pub(super) const ID: &str = "glyph.autotraceImage";
/// The name of the background an outline goes to where the image's own layer has no room for it.
const TRACED: &str = "Traced";

/// Most degrees between the directions into and out of an on-curve node for it to be smooth.
/// Looser than an exact join because handles are rounded to the grid.
const SMOOTH_DEGREES: f64 = 3.0;
/// Most skipped glyphs quoted when nothing could be traced.
const MAX_LISTED: usize = 5;
/// What a trace goes by that is not told.
pub const TRACE_THRESHOLD: f64 = trace::DEFAULT_THRESHOLD;
pub const TRACE_SMOOTHNESS: f64 = trace::DEFAULT_SMOOTHNESS;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.autotraceImage",
            "Autotrace Image",
            ["Glyph", "Images"],
            None,
            "{glyphs?: [names] (default: every glyph whose layer has an image), layer?: id (default: the first master's layer), threshold?: number (above 0 and below 1, default 0.5), smoothness?: number (0 to 1, default 0.25), speck?: number (0 or more, in square pixels of the scan, default 2.5), from?: \"image\" | \"average\" (default \"image\"; \"average\": of all prints of the letter on the pages Trace Pages read it from, for a glyph that was made from such an average), tolerance?: units, corners?: degrees (6 to 174, default 38), offset?: units, upright?, level?: units (width given to upright and level stems), keptNumbers?: bool (default false; true: what is not given is as Trace Pages has it for the letter, and without `from` a letter Trace Pages made is drawn from its page again as there: averaged, or handwriting tidied), existing?: \"add\" | \"replace\" | \"background\" (default \"add\"; what happens where the layer has shapes), removeImage?: bool (default false), picture?: id of the layer whose image is traced (default: `layer`, or without an image there the first shown background behind it that has one)} trace a placed image into outlines on `layer`. A pixel darker than `threshold` is ink (0 is white, 1 black; transparent pixels count as white). Higher `smoothness` keeps fewer corners and fits curves more loosely; `corners` and `tolerance` go before it. The contours are added to the layer's paths where the image is drawn, rounded to the grid, or take the place of its shapes, or go to a background behind them. Numbers other than `threshold`, `smoothness` and `speck` of a letter that takes the place of its drawing are kept with the work on its page, where Trace Pages finds them; a mask limits the trace to the part shown, the adjustments of the image that are not hidden count, and specks smaller than `speck` are dropped. `removeImage` then removes each unlocked image. A placed PDF's first page is drawn at 4 pixels per point, or fewer to stay within 64 megapixels; other images over 64 megapixels and traces of more than 100,000 contours are refused. Glyphs that cannot be traced are listed with the reason, and the call fails when none can → {traced: [{glyph, layer, contours, imageRemoved, prints?: how many it is the average of}], skipped: [{glyph, layer, reason}]}",
            has_doc,
            autotrace
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            query "image.getTracedOutline",
            "Get Traced Outline",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), threshold?: number (above 0 and below 1, default 0.5), smoothness?: number (0 to 1, default 0.25), speck?: number (0 or more, in square pixels of the scan, default 2.5), from?, tolerance?, corners?, offset?, upright?, level?, keptNumbers? (as for `glyph.autotraceImage`)} the outline `glyph.autotraceImage` would add for the image of this layer, in the glyph's units; the font stays as it is, and a locked glyph is traced too → {glyph, layer, contours, outline: SVG path data, reason?: \"unreadable\" (the image file) | \"empty\" (nothing darker than the threshold) | \"tooDetailed\" (the image or its outline is past a limit), when there is no outline}",
            has_doc,
            traced_outline
        ),
    ]
}

/// What happens to the outline where the layer has shapes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Existing {
    Add,
    Replace,
    Background,
}

impl Existing {
    fn read(p: &Params) -> Result<Existing> {
        match p.opt_str("existing")? {
            None | Some("add") => Ok(Existing::Add),
            Some("replace") => Ok(Existing::Replace),
            Some("background") => Ok(Existing::Background),
            Some(other) => Err(p.bad(format!("`existing` is \"add\", \"replace\" or \"background\", not \"{other}\""))),
        }
    }
}

/// What the window of the document has read and drawn already, or nothing yet.
fn bench_of(s: &Session) -> Arc<Bench> {
    s.doc().ok().and_then(|doc| doc.ext::<Shared>()).map(|shared| Arc::clone(&shared.0)).unwrap_or_default()
}

fn traced_outline(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("image.getTracedOutline", value)?;
    let wanted = Wanted::read(&p, value)?;
    let font = s.font()?;
    let name = p.str("glyph")?;
    let layer_id = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("no glyph `{name}`")))?;
    let layer = glyph.layers.iter().find(|l| l.id == layer_id).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer_id}`")))?;
    let Some(picture) = glyph.picture_layer(layer) else { return Err(p.bad("the layer has no image")) };
    let (store, bench) = (s.assets(), bench_of(s));
    let traced = traced_letter::trace(&Source { font, store: store.as_ref(), bench: &bench }, glyph, layer, picture, &wanted).found;
    crate::work::check()?;
    let paths = match traced {
        Ok(found) => found.paths,
        Err(why) => return Ok(json!({ "glyph": name, "layer": layer_id, "contours": 0, "outline": "", "reason": why.key() })),
    };
    let mut outline = BezPath::new();
    for path in &paths {
        outline.extend(path.to_bez().map_err(|e| p.bad(e))?);
    }
    Ok(json!({ "glyph": name, "layer": layer_id, "contours": paths.len(), "outline": outline.to_svg() }))
}

fn nodes_in(shapes: &[Shape]) -> usize {
    shapes.iter().map(|shape| if let Shape::Path(path) = shape { path.nodes.len() } else { 0 }).sum()
}

/// Says no to an outline the layer has no room for.
fn fits(layer: &Layer, found: Found, existing: Existing) -> std::result::Result<Found, Untraced> {
    let there = if existing == Existing::Add { nodes_in(&layer.shapes) } else { 0 };
    let added: usize = found.paths.iter().map(|path| path.nodes.len()).sum();
    if there.saturating_add(added) > MAX_OUTLINE_ELEMENTS {
        return Err(Untraced::TooDetailed(format!("the traced outline would give the layer more than {MAX_OUTLINE_ELEMENTS} nodes")));
    }
    Ok(found)
}

fn autotrace(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new(ID, value)?;
    let wanted = Wanted::read(&p, value)?;
    let existing = Existing::read(&p)?;
    let remove = p.bool_or("removeImage", false)?;
    let named = p.opt_str("picture")?;
    let font = s.font()?;
    let layer_id = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let names: Vec<String> = match p.opt_glyphs("glyphs", font)? {
        Some(g) if g.is_empty() => return Err(p.bad("`glyphs` is empty")),
        Some(g) => g,
        None => {
            font.glyphs.iter().filter(|g| g.layers.iter().any(|l| l.id == layer_id && g.picture_layer(l).is_some())).map(|g| g.name.clone()).collect()
        }
    };
    if names.is_empty() {
        return Err(p.bad(format!("no glyph has an image on layer `{layer_id}`")));
    }
    let (store, bench) = (s.assets(), bench_of(s));
    let source = Source { font, store: store.as_ref(), bench: &bench };
    let mut done: Vec<(String, Found)> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    // The letters of one page follow each other: it is read once.
    let mut found: Vec<(usize, std::result::Result<Found, String>)> = Vec::with_capacity(names.len());
    let mut order: Vec<(Option<(&str, Option<u32>)>, usize)> =
        names.iter().enumerate().map(|(at, name)| (page_of(font, name, &layer_id), at)).collect();
    order.sort();
    let one = |name: &String| {
        let glyph = font.glyph(name)?;
        if glyph.info.locked {
            return Some(Err("the glyph is locked".to_string()));
        }
        let Some(layer) = glyph.layers.iter().find(|l| l.id == layer_id) else { return Some(Err("the glyph has no such layer".to_string())) };
        let picture = picture_of(glyph, layer, named).unwrap_or(layer);
        let traced = traced_letter::trace(&source, glyph, layer, picture, &wanted).found;
        Some(traced.and_then(|found| fits(layer, found, existing)).map_err(Untraced::message))
    };
    let made = beside(order.len(), "Tracing", |n, _| one(names.get(order.get(n)?.1)?))?;
    for ((_, at), made) in order.iter().zip(made) {
        // `None` within: there is no such glyph.
        if let Some(made) = made.unwrap_or_else(|| Some(Err("it could not be traced".to_string()))) {
            found.push((*at, made));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    for (at, found) in found {
        let Some(name) = names.get(at) else { continue };
        match found {
            Ok(found) => done.push((name.clone(), found)),
            Err(reason) => skipped.push(json!({"glyph": name, "layer": layer_id, "reason": reason})),
        }
    }
    crate::work::check()?;
    if done.is_empty() && !super::common::only_locked(&skipped) {
        let listed: Vec<String> = skipped
            .iter()
            .take(MAX_LISTED)
            .map(|v| {
                let field = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
                format!("`{}`: {}", field("glyph"), field("reason"))
            })
            .collect();
        return Err(p.bad(format!("nothing could be traced ({})", listed.join("; "))));
    }
    let traced = s.edit("Autotrace Image", |font| {
        let (mut out, mut kept) = (Vec::with_capacity(done.len()), Vec::new());
        for (name, found) in done {
            let Found { paths, picture, own, prints, .. } = found;
            let mut glyph = font.glyph_mut(&name)?;
            let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == layer_id) else { continue };
            let contours = paths.len();
            let shapes = paths.into_iter().map(Shape::Path);
            if layer.shapes.is_empty() || existing == Existing::Replace {
                layer.shapes = shapes.collect();
                if !layer.info.hints.is_empty() {
                    layer.info.hints.clear();
                }
                kept.extend(own);
            } else if existing == Existing::Add {
                layer.shapes.extend(shapes);
            } else {
                put_behind(&mut glyph, &layer_id, &picture, shapes.collect())?;
            }
            let picture = glyph.layers.iter_mut().find(|l| l.id == picture);
            let gone = picture.filter(|l| remove && l.info.image.as_ref().is_some_and(|i| !i.locked)).and_then(|l| l.info.image.take());
            let mut told = json!({"glyph": name, "layer": layer_id, "contours": contours, "imageRemoved": gone.is_some()});
            if let (Some(prints), Some(told)) = (prints, told.as_object_mut()) {
                told.insert("prints".to_owned(), prints.into());
            }
            out.push(told);
        }
        traced_letter::keep(font, &kept);
        Ok(out)
    })?;
    Ok(json!({"traced": traced, "skipped": skipped}))
}

/// Puts an outline behind the drawing: on the background that holds the image, or where that is drawn on, on one of its own.
fn put_behind(glyph: &mut Glyph, layer: &str, picture: &str, shapes: Vec<Shape>) -> Result<()> {
    let free = |own: &&mut Layer| own.id == picture && own.id != layer && own.shapes.is_empty() && own.is_background_layer();
    if let Some(behind) = glyph.layers.iter_mut().find(free) {
        behind.shapes = shapes;
        return Ok(());
    }
    let Some((master, width)) = glyph.layers.iter().find(|own| own.id == layer).map(|own| (own.master.clone(), own.width)) else { return Ok(()) };
    let taken = |name: &str| glyph.layers.iter().any(|own| own.info.name.as_deref() == Some(name));
    let title = (1..=glyph.layers.len() + 1).map(|n| if n == 1 { TRACED.to_owned() } else { format!("{TRACED} {n}") }).find(|name| !taken(name));
    let id = new_layer_id(&format!("{}|{master}|traced|{}", glyph.name, glyph.layers.len()), |id| glyph.layers.iter().any(|own| own.id == id));
    let mut behind = Layer::new(&master, width);
    behind.id = id.ok_or_else(|| EngineError::Internal("no free layer id".into()))?;
    behind.info.name = title;
    behind.info.visible = true;
    behind.make_background(false);
    behind.shapes = shapes;
    let at = glyph.layers.iter().rposition(|own| own.master == master).map_or(glyph.layers.len(), |at| at + 1);
    glyph.layers.insert(at, behind);
    Ok(())
}

/// The file and the page the image of a glyph shows.
fn page_of<'f>(font: &'f Font, name: &str, layer: &str) -> Option<(&'f str, Option<u32>)> {
    let glyph = font.glyph(name)?;
    let image = glyph.picture_layer(glyph.layers.iter().find(|l| l.id == layer)?)?.info.image.as_ref()?;
    Some((image.path.as_deref()?, image.page))
}

fn node_kind(k: glyphcraft_pathops::NodeKind) -> NodeKind {
    match k {
        glyphcraft_pathops::NodeKind::Line => NodeKind::Line,
        glyphcraft_pathops::NodeKind::Curve => NodeKind::Curve,
        glyphcraft_pathops::NodeKind::QCurve => NodeKind::QCurve,
        glyphcraft_pathops::NodeKind::OffCurve => NodeKind::OffCurve,
    }
}

/// One traced contour as a closed model path on the grid; `None` when fewer than three nodes
/// are left once nodes that repeat the one before are dropped.
pub(super) fn to_path(contour: &Contour, step: f64) -> std::result::Result<Option<Path>, String> {
    let mut nodes: Vec<Node> = Vec::with_capacity(contour.nodes.len());
    for n in &contour.nodes {
        let at = round_point(n.point, step);
        if !(at.x.is_finite() && at.y.is_finite() && at.x.abs() <= MAX_COORDINATE && at.y.abs() <= MAX_COORDINATE) {
            return Err(format!("the traced outline lies beyond ±{MAX_COORDINATE} units"));
        }
        let node = Node::new(at.x, at.y, node_kind(n.kind));
        let repeats = node.kind == NodeKind::Line && nodes.last().is_some_and(|prev| prev.on_curve() && prev.point() == at);
        if !repeats {
            nodes.push(node);
        }
    }
    if nodes.len() > 1
        && nodes.last().is_some_and(|l| l.kind == NodeKind::Line)
        && nodes.first().is_some_and(|f| f.on_curve() && Some(f.point()) == nodes.last().map(Node::point))
    {
        nodes.pop();
    }
    if nodes.len() < 3 {
        return Ok(None);
    }
    mark_smooth(&mut nodes);
    Ok(Some(Path::new(true, nodes)))
}

/// Marks on-curve nodes of a closed path smooth where a handle leaves them in the direction the
/// path arrives in (within [`SMOOTH_DEGREES`]).
fn mark_smooth(nodes: &mut [Node]) {
    let count = nodes.len();
    let points: Vec<(Point, bool)> = nodes.iter().map(|n| (n.point(), n.on_curve())).collect();
    for (i, node) in nodes.iter_mut().enumerate() {
        if !node.on_curve() {
            continue;
        }
        let (Some(&(prev, prev_on)), Some(&(next, next_on))) = (points.get((i + count - 1) % count), points.get((i + 1) % count)) else {
            continue;
        };
        if prev_on && next_on {
            continue;
        }
        let here = node.point();
        let (a, b): (Vec2, Vec2) = (here - prev, next - here);
        if a.hypot() <= 0.0 || b.hypot() <= 0.0 {
            continue;
        }
        node.smooth = a.cross(b).atan2(a.dot(b)).abs().to_degrees() <= SMOOTH_DEGREES;
    }
}
