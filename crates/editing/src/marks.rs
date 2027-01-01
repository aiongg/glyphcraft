//! What the headless tools' scene shows beside the geometry: the PostScript hint marks (`scene.ps_hints`), the
//! Higher-Order Interpolation tool's marks (`scene.hoi`) and the edited side's placed image (`scene.image`). The window uses the same functions, with its own view state
//! and design tokens.

use glyphcraft_engine::Session;
use glyphcraft_engine::cmd::layer_display::vertical_span;
use glyphcraft_engine::color::AssetStore as _;
use glyphcraft_engine::interp::hoi::{Span, auto_center, handles, neighbour_layer, position, rotation_center};
use glyphcraft_engine::interp::{Designspace, GlyphSources};
use glyphcraft_engine::model::{Font, Glyph, HoiCurve, HoiDirection, Layer, LayerSide, Path, Shape};
use glyphcraft_geom::Point;
use glyphcraft_tools::handles::{CompatEnd, SceneImage, TtBadge};
use glyphcraft_tools::hint_drag::{HintLayout, HintMark, HintMarks};
use glyphcraft_tools::hoi::{HoiMarks, Kind, MAX_NODES, Span as Mark, Toward};
use glyphcraft_tools::image::ImageGeom;
use serde_json::{Value, json};

use crate::target::{EditTarget, active_layer, active_master, edited_glyph, resolve};

/// Straight pieces a drawn curve is made of.
const CURVE_SAMPLES: usize = 24;

/// The edited layer's PostScript hints as `hint.ps.listHints` reports them, placed for drawing and hitting with
/// `layout`. Not shown (and empty) while `shown` is false (Show Hints off), while the background is edited, or when the
/// list cannot be read.
pub fn ps_marks(session: &mut Session, edit: &EditTarget, shown: bool, layout: HintLayout) -> HintMarks {
    let mut out = HintMarks { layout, ..HintMarks::default() };
    let Ok(font) = session.font() else { return out };
    let Some(target) = resolve(font, edit).filter(|t| shown && t.side == LayerSide::Foreground) else { return out };
    let bottom = active_master(font, edit).map(|m| vertical_span(font, m).0).filter(|b| b.is_finite()).unwrap_or(0.0);
    let Ok(list) = session.query("hint.ps.listHints", &json!({"glyph": target.glyph, "layer": target.layer})) else { return out };
    out.shown = true;
    out.bottom = bottom;
    out.hints = list.get("hints").and_then(Value::as_array).map(|a| a.iter().filter_map(HintMark::from_value).collect()).unwrap_or_default();
    out
}

/// The edited side's placed image with its file's pixel size, and whether it is drawn: `show_image` (View › Show
/// Image) is on, or the side has no paths and no components. `None` without an image on the edited side. An image
/// whose file cannot be read has no size; it can be hit only through its crop.
pub fn scene_image(session: &Session, edit: &EditTarget, show_image: bool, sizes: &mut ImageSizes) -> Option<SceneImage> {
    let font = session.font().ok()?;
    let target = resolve(font, edit)?;
    let layer = active_layer(font, edit)?;
    let (image, shapes) = match target.side {
        LayerSide::Foreground => (layer.info.image.as_ref()?, layer.shapes.as_slice()),
        LayerSide::Background => {
            let background = layer.info.background.as_ref()?;
            (background.image.as_ref()?, background.shapes.as_slice())
        }
        // While the mask is edited its image stays where it is.
        LayerSide::Mask | LayerSide::BackgroundMask => return None,
    };
    let empty = !shapes.iter().any(|s| matches!(s, Shape::Path(_) | Shape::Component(_)));
    let size = sizes.get(session, &layer.master, image.path.as_deref());
    Some(SceneImage { geom: ImageGeom::new(image, size), shown: show_image || empty })
}

/// Most badges stacked on one spot that are placed apart; deeper ones share the last place.
const MAX_BADGE_SLOT: usize = 64;

/// The draggable line ends of the Master Compatibility view of the edited glyph: the start nodes and component centres
/// on the layers beside the edited one, as `interpolation.compatibilityView` places them. None on the background.
pub fn compat_ends(font: &Font, edit: &EditTarget) -> Vec<CompatEnd> {
    use glyphcraft_engine::interp::compat_view::{LinkKind, view};
    let Some(target) = resolve(font, edit).filter(|t| t.side == LayerSide::Foreground) else { return Vec::new() };
    let Some(glyph) = font.glyph(&target.glyph) else { return Vec::new() };
    let Some(layer) = glyph.layers.iter().find(|l| l.id == target.layer) else { return Vec::new() };
    let placed = view(font, glyph, layer, &std::collections::BTreeSet::new());
    let lines = placed.links.iter().filter(|l| matches!(l.kind, LinkKind::Start | LinkKind::Centre));
    lines
        .flat_map(|l| l.ends.iter())
        .filter_map(|end| {
            let shape = end.shape?;
            let beside = placed.layers.get(end.placed).filter(|l| !l.current && !l.layer.is_empty())?;
            Some(CompatEnd { at: end.at, layer: beside.layer.clone(), shape })
        })
        .collect()
}

/// The badges of the edited layer's TrueType instructions as `hint.displayItems` places them. None on the background
/// or when the list cannot be read.
pub fn tt_badges(session: &mut Session, edit: &EditTarget) -> Vec<TtBadge> {
    let Ok(font) = session.font() else { return Vec::new() };
    let Some(target) = resolve(font, edit).filter(|t| t.side == LayerSide::Foreground) else { return Vec::new() };
    let Ok(items) = session.query("hint.displayItems", &json!({"glyph": target.glyph, "layer": target.layer, "kind": "tt"})) else {
        return Vec::new();
    };
    let point = |v: Option<&Value>| match v.and_then(Value::as_array).map(Vec::as_slice) {
        Some([x, y]) => Some(Point::new(x.as_f64()?, y.as_f64()?)).filter(|p| p.x.is_finite() && p.y.is_finite()),
        _ => None,
    };
    let index_pair = |v: Option<&Value>| match v.and_then(Value::as_array).map(Vec::as_slice) {
        Some([a, b]) => Some((usize::try_from(a.as_u64()?).ok()?, usize::try_from(b.as_u64()?).ok()?)),
        _ => None,
    };
    let layer = session.font().ok().and_then(|font| font.glyph(&target.glyph)?.layers.iter().find(|layer| layer.id == target.layer));
    let ids = layer.map(glyphcraft_engine::hinting::tt_instruction_ids).unwrap_or_default();
    let list = items.get("instructions").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter_map(|ins| {
            let index = usize::try_from(ins.get("index")?.as_u64()?).ok()?;
            let badge = ins.get("badge")?;
            let anchor = point(badge.get("at"))?;
            let slot = badge.get("slot").and_then(Value::as_u64).and_then(|s| usize::try_from(s).ok()).unwrap_or(0).min(MAX_BADGE_SLOT);
            let kind = ins.get("type").and_then(Value::as_str).unwrap_or_default();
            let referenced = ins.get("references").and_then(Value::as_array).is_some_and(|r| !r.is_empty());
            Some(TtBadge {
                index,
                id: ids.get(index).copied().unwrap_or_default(),
                anchor,
                horizontal: ins.get("direction").and_then(Value::as_str) == Some("horizontal"),
                offset: !(matches!(kind, "stem" | "tripleStem" | "shift") && referenced),
                slot,
                target_node: index_pair(ins.get("targetNode")),
            })
        })
        .collect()
}

/// Most image files whose pixel size [`ImageSizes`] keeps.
const MAX_KEPT_SIZES: usize = 16;

/// The pixel sizes of image files, each read once while the session's [`FilesSeen`] has the same number: a drag asks
/// for the image on every event, and the size comes from the file's header.
///
/// [`FilesSeen`]: glyphcraft_engine::kept_files::FilesSeen
#[derive(Clone, Debug, Default)]
pub struct ImageSizes {
    /// The files the sizes were read from: of another document, or of files that changed since, the number differs.
    number: u64,
    sizes: std::collections::HashMap<String, Option<(f64, f64)>>,
}

impl ImageSizes {
    /// The pixel size of the file of the image `path` on a layer of `master`, read from the session's assets the first time.
    pub fn get(&mut self, session: &Session, master: &str, path: Option<&str>) -> Option<(f64, f64)> {
        let seen = session.files_seen();
        let file = seen.on_layer(master, path?);
        let path = file.as_ref();
        seen.note(path);
        if self.number != seen.number() {
            *self = ImageSizes { number: seen.number(), ..ImageSizes::default() };
        }
        if let Some(size) = self.sizes.get(path) {
            return *size;
        }
        let size = glyphcraft_engine::cmd::file_pixel_size(session, Some(path));
        if self.sizes.len() >= MAX_KEPT_SIZES {
            self.sizes.clear();
        }
        self.sizes.insert(path.to_string(), size);
        size
    }
}

/// The layer next to `layer` along `axis`.
pub fn neighbour<'g>(font: &Font, glyph: &'g Glyph, layer: &Layer, axis: &str, toward: Toward) -> Option<&'g Layer> {
    let ds = Designspace::new(font).ok()?;
    let sources = GlyphSources::of(font, &ds, &glyph.name).ok()?;
    let id = neighbour_layer(&ds, &sources, &layer.id, axis, toward == Toward::Up).ok()??;
    glyph.layers.iter().find(|l| l.id == id)
}

pub fn curve_of<'p>(lower: &'p Path, node: usize, axis: &str) -> Option<&'p HoiCurve> {
    lower.nodes.get(node)?.info.hoi.0.iter().find(|e| e.axis == axis).map(|e| &e.curve)
}

/// The tag of the axis the Higher-Order Interpolation tool edits along: `chosen` when the font has an axis of that tag,
/// else its first axis.
pub fn axis<'a>(font: &'a Font, chosen: Option<&str>) -> Option<&'a str> {
    let tags = || font.axes.iter().map(|a| a.tag.as_str());
    chosen.and_then(|tag| tags().find(|t| *t == tag)).or_else(|| tags().next())
}

/// What the Higher-Order Interpolation tool shows and edits on the edited glyph's active layer along the axis `chosen`
/// names; `None` while the background is edited, and in a font without an axis or two masters. At most [`MAX_NODES`]
/// nodes of a layer are taken, in shape order.
pub fn hoi_marks(font: &Font, edit: &EditTarget, chosen: Option<&str>) -> Option<HoiMarks> {
    if !edit.side.is_outline() || font.axes.is_empty() || font.masters.len() < 2 {
        return None;
    }
    let axis = axis(font, chosen)?;
    let glyph = font.glyph(edited_glyph(font, edit)?)?;
    let layer = active_layer(font, edit)?;
    let below = neighbour(font, glyph, layer, axis, Toward::Down);
    let above = neighbour(font, glyph, layer, axis, Toward::Up);
    let mut spans = Vec::new();
    if let Some(below) = below {
        node_paths(below, layer, axis, Toward::Down, &mut spans);
    }
    if let Some(above) = above {
        node_paths(layer, above, axis, Toward::Up, &mut spans);
    }
    let nodes = |layer: Option<&Layer>| layer.map(node_points).unwrap_or_default();
    Some(HoiMarks { axis: axis.to_string(), here: node_points(layer), below: nodes(below), above: nodes(above), spans })
}

/// The positions of `layer`'s path nodes.
fn node_points(layer: &Layer) -> Vec<Point> {
    layer.shapes.iter().filter_map(path_of).flat_map(|p| p.nodes.iter()).take(MAX_NODES).map(|n| Point::new(n.x, n.y)).collect()
}

/// The path of each node from `lower` to `upper`, one of them the edited layer (`toward` is the way to the other), where the two layers have the same shape with as many nodes.
fn node_paths(lower: &Layer, upper: &Layer, axis: &str, toward: Toward, out: &mut Vec<Mark>) {
    let mut left = MAX_NODES;
    for (shape, (a, b)) in lower.shapes.iter().zip(&upper.shapes).enumerate() {
        let (Some(a), Some(b)) = (path_of(a), path_of(b)) else { continue };
        if a.nodes.len() != b.nodes.len() {
            continue;
        }
        // One centre for the whole path: `node_span` would find it again for each node.
        let Some(auto_center) = auto_center(a, b) else { continue };
        let indices = a.indices_from_start().zip(b.indices_from_start());
        for ((below, above), (n, m)) in indices.zip(a.from_start().zip(b.from_start())) {
            if left == 0 {
                return;
            }
            left -= 1;
            let span = Span { lower: (n.x, n.y), upper: (m.x, m.y), auto_center };
            // The commands take the node on the edited layer.
            let node = if toward == Toward::Up { below } else { above };
            let curve = curve_of(a, below, axis);
            let b = describe_knobs(curve, &span);
            let knobs = if curve.is_none() { vec![span.linear(0.5)] } else { b.knobs };
            let curve: Vec<Point> = match curve {
                None => Vec::new(),
                Some(c) => (0..=CURVE_SAMPLES).map(|k| point(position(c, &span, k as f64 / CURVE_SAMPLES as f64))).collect(),
            };
            out.push(Mark {
                shape,
                node,
                toward,
                lower: point(span.lower),
                upper: point(span.upper),
                kind: b.kind,
                knobs: knobs.into_iter().map(point).collect(),
                curve,
            });
        }
    }
}

fn point((x, y): (f64, f64)) -> Point {
    Point::new(x, y)
}

/// A curve's type, its knobs in glyph coordinates (none when one is not finite) and a rotation's direction.
pub struct Knobs {
    pub kind: Kind,
    pub knobs: Vec<(f64, f64)>,
    pub direction: Option<HoiDirection>,
}

pub fn describe_knobs(curve: Option<&HoiCurve>, span: &Span) -> Knobs {
    let (kind, knobs, direction) = match curve {
        None => (Kind::Linear, Vec::new(), None),
        Some(HoiCurve::Point { x, y }) => (Kind::IntermediatePoint, vec![(*x, *y)], None),
        Some(HoiCurve::Timing(t)) => {
            let (h1, h2) = handles(span, t);
            (Kind::Handles, vec![h1, h2], None)
        }
        Some(HoiCurve::Rotation { center, direction }) => (Kind::Rotation, vec![rotation_center(*center, span)], *direction),
    };
    let knobs = if knobs.iter().all(|(x, y)| x.is_finite() && y.is_finite()) { knobs } else { Vec::new() };
    Knobs { kind, knobs, direction }
}

pub fn path_of(shape: &Shape) -> Option<&Path> {
    match shape {
        Shape::Path(p) => Some(p),
        _ => None,
    }
}
