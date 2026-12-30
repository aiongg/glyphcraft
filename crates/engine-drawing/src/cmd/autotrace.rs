//! Autotrace: a layer's placed image traced into outlines ([`glyphcraft_scan::outline`]).
//! Rows: `glyph.autotraceImage`, and `image.getTracedOutline`, which gives the outline and changes nothing.
//!
//! The image file is read through the session's asset store and decoded within the trace's
//! 64-megapixel limit; a PDF's first page is drawn to pixels first. Its pixels map into the glyph through the image's transform, counted from
//! the image's bottom-left corner, so the outline lands where the image is drawn; a crop limits
//! the trace to the part shown. The contours are added after the layer's shapes, rounded to the
//! font's grid. Images are decoded and traced before the edit, which then applies every glyph's
//! result as one undo step.

use glyphcraft_color::{AssetError, AssetStore};
use glyphcraft_geom::{Affine, BezPath, Point, Vec2, round_point};
use glyphcraft_model::{Font, Image, Layer, MAX_COORDINATE, MAX_OUTLINE_ELEMENTS, Metrics, Node, NodeKind, Path, Shape, metric};
use glyphcraft_pathops::trace::{self, Bitmap, TraceOptions};
use glyphcraft_pathops::{Contour, contours_from_bez};
use glyphcraft_scan::Picture;
use glyphcraft_scan::outline::{self, Scale, Settings};
use serde_json::{Value, json};

use super::common::grid;
use super::*;
use crate::params::{Params, TargetKind};

/// Most degrees between the directions into and out of an on-curve node for it to be smooth.
/// Looser than an exact join because handles are rounded to the grid.
const SMOOTH_DEGREES: f64 = 3.0;
/// Most skipped glyphs quoted when nothing could be traced.
const MAX_LISTED: usize = 5;
/// The type of an image is taken to be at most this many times its height: an image drawn small in the glyph is traced
/// by its own size.
const MOST_TYPE_PER_HEIGHT: f64 = 1.5;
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
            "{glyphs?: [names] (default: every glyph whose layer has an image), layer?: id (default: the first master's layer), threshold?: number (above 0 and below 1, default 0.5), smoothness?: number (0 to 1, default 0.25), speck?: number (0 or more, in square pixels, default 2.5), removeImage?: bool (default false), picture?: id of the layer whose image is traced (default: `layer`, or without an image there the first shown background behind it that has one)} trace a placed image into outlines on `layer`. A pixel darker than `threshold` is ink (0 is white, 1 black; transparent pixels count as white). Higher `smoothness` keeps fewer corners and fits curves more loosely. The contours are added to the layer's paths where the image is drawn, rounded to the grid; a crop limits the trace to the part shown, and specks smaller than `speck` are dropped. `removeImage` then removes each unlocked image. A placed PDF's first page is drawn at 4 pixels per point, or fewer to stay within 64 megapixels; other images over 64 megapixels and traces of more than 100,000 contours are refused. Glyphs that cannot be traced are listed with the reason, and the call fails when none can → {traced: [{glyph, layer, contours, imageRemoved}], skipped: [{glyph, layer, reason}]}",
            has_doc,
            autotrace
        )
        .targets(&[TargetKind::Glyphs]),
        cmd!(
            query "image.getTracedOutline",
            "Get Traced Outline",
            [],
            None,
            "{glyph: name, layer?: id (default: the first master's layer), threshold?: number (above 0 and below 1, default 0.5), smoothness?: number (0 to 1, default 0.25), speck?: number (0 or more, in square pixels, default 2.5)} the outline `glyph.autotraceImage` would add for the image of this layer, in the glyph's units; the font stays as it is, and a locked glyph is traced too → {glyph, layer, contours, outline: SVG path data, reason?: \"unreadable\" (the image file) | \"empty\" (nothing darker than the threshold) | \"tooDetailed\" (the image or its outline is past a limit), when there is no outline}",
            has_doc,
            traced_outline
        ),
    ]
}

fn options_of(p: &Params) -> Result<TraceOptions> {
    let options = TraceOptions {
        threshold: p.opt_f64("threshold")?.unwrap_or(TRACE_THRESHOLD),
        smoothness: p.opt_f64("smoothness")?.unwrap_or(TRACE_SMOOTHNESS),
        speck: p.opt_f64("speck")?.unwrap_or(trace::DEFAULT_SPECK),
    };
    options.validate().map_err(|e| p.bad(e.to_string()))?;
    Ok(options)
}

fn traced_outline(s: &mut Session, value: &Value) -> Result<Value> {
    let p = Params::new("image.getTracedOutline", value)?;
    let options = options_of(&p)?;
    let font = s.font()?;
    let name = p.str("glyph")?;
    let layer_id = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };
    let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("no glyph `{name}`")))?;
    let layer = glyph.layers.iter().find(|l| l.id == layer_id).ok_or_else(|| p.bad(format!("glyph `{name}` has no layer `{layer_id}`")))?;
    let Some(picture) = glyph.picture_layer(layer) else { return Err(p.bad("the layer has no image")) };
    let traced = trace_layer(s.assets().as_ref(), picture, &options, (grid(font), cap_height(font, &picture.master)));
    crate::work::check()?;
    let paths = match traced {
        Ok(paths) => paths,
        Err(why) => return Ok(json!({ "glyph": name, "layer": layer_id, "contours": 0, "outline": "", "reason": why.key() })),
    };
    let mut outline = BezPath::new();
    for path in &paths {
        outline.extend(path.to_bez().map_err(|e| p.bad(e))?);
    }
    Ok(json!({ "glyph": name, "layer": layer_id, "contours": paths.len(), "outline": outline.to_svg() }))
}

/// Why an image gives no outline, with the words for it.
enum Untraced {
    /// The file is missing, or is no image that can be read.
    Unreadable(String),
    /// Nothing is darker than the threshold.
    Empty,
    /// The image or its outline is past a limit.
    TooDetailed(String),
}

impl Untraced {
    fn key(&self) -> &'static str {
        match self {
            Untraced::Unreadable(_) => "unreadable",
            Untraced::Empty => "empty",
            Untraced::TooDetailed(_) => "tooDetailed",
        }
    }

    fn message(self) -> String {
        match self {
            Untraced::Unreadable(why) | Untraced::TooDetailed(why) => why,
            Untraced::Empty => "the image has nothing darker than the threshold".into(),
        }
    }
}

/// One glyph's traced paths, waiting for the edit.
struct Traced {
    glyph: String,
    paths: Vec<Path>,
    /// The layer whose picture it was.
    picture: String,
}

fn autotrace(s: &mut Session, value: &Value) -> Result<Value> {
    const ID: &str = "glyph.autotraceImage";
    let p = Params::new(ID, value)?;
    let options = options_of(&p)?;
    let remove = p.bool_or("removeImage", false)?;
    let named = p.opt_str("picture")?.map(str::to_string);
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
    let step = grid(font);
    let store = s.assets();
    let mut done: Vec<Traced> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    for name in &names {
        crate::work::check()?;
        let Some(glyph) = font.glyph(name) else { continue };
        let reason = if glyph.info.locked {
            Err("the glyph is locked".to_string())
        } else if let Some(layer) = glyph.layers.iter().find(|l| l.id == layer_id) {
            let named = named.as_ref().and_then(|id| glyph.layers.iter().find(|l| l.id == *id && l.info.image.is_some()));
            let picture = named.or_else(|| glyph.picture_layer(layer)).unwrap_or(layer);
            trace_layer(store.as_ref(), picture, &options, (step, cap_height(font, &picture.master)))
                .map(|paths| (paths, picture.id.clone()))
                .map_err(Untraced::message)
        } else {
            Err("the glyph has no such layer".to_string())
        };
        match reason {
            Ok((paths, picture)) => done.push(Traced { glyph: name.clone(), paths, picture }),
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
        let mut out = Vec::with_capacity(done.len());
        for t in done {
            let mut g = font.glyph_mut(&t.glyph)?;
            let Some(layer) = g.layers.iter_mut().find(|l| l.id == layer_id) else { continue };
            let contours = t.paths.len();
            layer.shapes.extend(t.paths.into_iter().map(Shape::Path));
            let picture = g.layers.iter_mut().find(|l| l.id == t.picture);
            let gone = picture.filter(|l| remove && l.info.image.as_ref().is_some_and(|i| !i.locked)).and_then(|l| l.info.image.take());
            let removed = gone.is_some();
            out.push(json!({"glyph": t.glyph, "layer": layer_id, "contours": contours, "imageRemoved": removed}));
        }
        Ok(out)
    })?;
    Ok(json!({"traced": traced, "skipped": skipped}))
}

/// The height of the capitals of a master, which is the size of the type an image is traced as.
fn cap_height(font: &Font, master: &str) -> f64 {
    let value = font.masters.iter().find(|m| m.id == master).and_then(|m| {
        let definition = font.metrics.iter().find(|d| d.is_plain(metric::CAP_HEIGHT))?;
        m.metric_values.on(definition.id).map(|v| v.pos)
    });
    value.unwrap_or_else(|| Metrics::defaults(font.source.format, font.units_per_em).cap_height)
}

/// The outline of the bitmap in its own pixels, y up; `type_px` is the height of the type in them.
fn outline_of(bitmap: &Bitmap, type_px: f64, options: &TraceOptions) -> std::result::Result<Vec<BezPath>, glyphcraft_scan::Error> {
    let picture = Picture::new(bitmap.width(), bitmap.height(), bitmap.darkness().to_vec())?;
    let type_px = type_px.min(MOST_TYPE_PER_HEIGHT * f64::from(bitmap.height())).clamp(2.0, 1e5);
    // Smoothness 0.25, the default, is the outline tracing's own tolerance and corner angle.
    let loose = 0.5 + 2.0 * options.smoothness;
    let settings = Settings {
        tolerance: (options.smoothness != trace::DEFAULT_SMOOTHNESS).then(|| (outline::TOLERANCE_SHARE * type_px).max(0.45) * loose),
        corners: outline::DEFAULT_CORNERS + 40.0 * (options.smoothness - trace::DEFAULT_SMOOTHNESS),
        threshold: options.threshold,
        speck: Some(options.speck),
        ..Settings::default()
    };
    let scale = Scale { type_px, type_units: type_px, origin: Point::ZERO };
    Ok(outline::trace(&picture, &scale, &settings, &|| crate::work::check().is_err())?.paths)
}

/// The traced paths of `layer`'s image, or why there are none.
fn trace_layer(store: &dyn AssetStore, layer: &Layer, options: &TraceOptions, (step, cap): (f64, f64)) -> std::result::Result<Vec<Path>, Untraced> {
    let image = layer.info.image.as_ref().ok_or_else(|| Untraced::Unreadable("the layer has no image".into()))?;
    let paths = trace_image(store, (image, &layer.master), options, (step, cap))?;
    if paths.is_empty() {
        return Err(Untraced::Empty);
    }
    let existing: usize = layer
        .shapes
        .iter()
        .map(|sh| match sh {
            Shape::Path(path) => path.nodes.len(),
            _ => 0,
        })
        .sum();
    let added: usize = paths.iter().map(|path| path.nodes.len()).sum();
    if existing.saturating_add(added) > MAX_OUTLINE_ELEMENTS {
        return Err(Untraced::TooDetailed(format!("the traced outline would give the layer more than {MAX_OUTLINE_ELEMENTS} nodes")));
    }
    Ok(paths)
}

/// `image`, of a layer of `master`, traced and placed in the glyph, as closed paths rounded to `step`.
fn trace_image(
    store: &dyn AssetStore,
    (image, master): (&Image, &str),
    options: &TraceOptions,
    (step, cap): (f64, f64),
) -> std::result::Result<Vec<Path>, Untraced> {
    let unreadable = Untraced::Unreadable;
    let detailed = Untraced::TooDetailed;
    let file = image.path.as_deref().ok_or_else(|| unreadable("the image names no file".into()))?;
    let bytes = store.read(&store.on_layer(master, file)).map_err(|e| match e {
        AssetError::TooLarge { .. } => detailed(e.to_string()),
        _ => unreadable(e.to_string()),
    })?;
    let pixels = glyphcraft_imagery::sniff(&bytes).map_or(0, |info| u64::from(info.width) * u64::from(info.height));
    let decoded =
        super::image::decode_pixels(&bytes, trace::MAX_PIXELS).map_err(|e| if pixels > trace::MAX_PIXELS { detailed(e) } else { unreadable(e) })?;
    drop(bytes);
    let (rgba, unit) = (decoded.image, decoded.units_per_pixel);
    let mut bitmap = Bitmap::from_rgba(rgba.width, rgba.height, &rgba.pixels).map_err(|e| unreadable(e.to_string()))?;
    drop(rgba);
    // A PDF is drawn at several pixels per point, and its crop is in points.
    let mut place = image.transform.affine() * Affine::scale(unit);
    let crop = image.crop.map(|c| c.map(|v| v / unit));
    if let Some((x, y, w, h)) = crop.and_then(|c| crop_box(c, bitmap.width(), bitmap.height())) {
        bitmap = bitmap.cropped(x, y, w, h).map_err(|e| unreadable(e.to_string()))?;
        place *= Affine::translate((f64::from(x), f64::from(y)));
    }
    // Reading a large picture takes a while, and tracing it a while more.
    crate::work::check().map_err(|e| unreadable(e.to_string()))?;
    let per_pixel = place.determinant().abs().sqrt();
    let type_px = if per_pixel > 0.0 { cap.abs() / per_pixel } else { f64::from(bitmap.height()) };
    let traced = outline_of(&bitmap, type_px, options).map_err(|e| detailed(e.to_string()))?;
    // A mirroring transform turns every contour round; turn them back.
    let mirrored = place.determinant() < 0.0;
    let mut out = Vec::new();
    for bez in traced {
        for contour in contours_from_bez(&(place * bez)) {
            let contour = if mirrored { contour.reversed().map_err(|e| detailed(e.to_string()))? } else { contour };
            if let Some(path) = to_path(&contour, step).map_err(detailed)? {
                out.push(path);
            }
        }
    }
    Ok(out)
}

/// A crop rectangle `[x, y, width, height]` (image pixels from the bottom-left) as whole pixels
/// within a `width × height` image: the pixels it touches. `None` when it is not usable.
fn crop_box([x, y, w, h]: [f64; 4], width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    if ![x, y, w, h].iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let clamp = |v: f64, max: u32| v.clamp(0.0, f64::from(max)) as u32;
    let (x0, y0) = (clamp(x.floor(), width), clamp(y.floor(), height));
    let (x1, y1) = (clamp((x + w).ceil(), width), clamp((y + h).ceil(), height));
    (x1 > x0 && y1 > y0).then_some((x0, y0, x1 - x0, y1 - y0))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crops_cover_the_pixels_they_touch_within_the_image() {
        assert_eq!(crop_box([10.5, 0.0, 20.0, 5.2], 100, 50), Some((10, 0, 21, 6)));
        assert_eq!(crop_box([-5.0, 40.0, 500.0, 500.0], 100, 50), Some((0, 40, 100, 10)));
        assert_eq!(crop_box([200.0, 0.0, 5.0, 5.0], 100, 50), None);
        assert_eq!(crop_box([0.0, 0.0, f64::NAN, 5.0], 100, 50), None);
        assert_eq!(crop_box([0.0, 0.0, -5.0, 5.0], 100, 50), None);
    }
}
