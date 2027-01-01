//! Drawing letters: the filled shape of a glyph in a master, as large as asked. A shape is filled once for each size and
//! kept until the glyph changes, or one it is made of.

use std::cell::{RefCell, RefMut};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::{Color32, Mesh, Painter, Pos2, Rect, Stroke, pos2, vec2};
use glyphcraft_engine::DocState;
use glyphcraft_engine::cmd::layer_display::canvas_outline;
use glyphcraft_engine::model::{Font, Layer, Shape};
pub use glyphcraft_geom::path_from_svg;
pub use kurbo::BezPath;
use kurbo::{Affine, PathEl, Shape as _};

use crate::fill::nonzero;

/// The most points one outline is flattened to, so that a pathological one cannot fill memory.
const MAX_POINTS: usize = 200_000;
/// The most shapes kept. A window full of small letters has far fewer.
const MAX_KEPT: usize = 4_000;
/// The largest side a filled shape is kept for, in points; larger ones are cut to the window and filled each time.
const MAX_KEPT_SIDE: f64 = 400.0;
/// With more changed glyphs than this everything is made again.
const MAX_CHANGED: usize = 64;
/// How deep components are followed. Deeper ones count as changed.
const MAX_DEEP: usize = 16;

type Key = (String, String, u32, u32);

/// The filled letters of each open font.
#[derive(Default)]
pub struct Letters {
    /// By the font's id.
    kept: RefCell<HashMap<u64, Kept>>,
}

#[derive(Default)]
struct Kept {
    /// The font the shapes belong to, and its revision.
    revision: u64,
    font: Option<Arc<Font>>,
    paths: HashMap<(String, String), Option<Arc<BezPath>>>,
    meshes: HashMap<Key, Option<Arc<Mesh>>>,
}

impl Kept {
    /// Drops the shapes that this revision of the font may have changed. A drag of a node changes one glyph many times a
    /// second, while hundreds of others are seen.
    fn follow(&mut self, doc: &DocState) {
        let before = self.font.replace(Arc::clone(&doc.font));
        let changed = before.as_ref().and_then(|before| changed(before, &doc.font));
        self.revision = doc.revision;
        let Some(changed) = changed else {
            self.paths.clear();
            self.meshes.clear();
            return;
        };
        if changed.is_empty() {
            return;
        }
        let mut known = HashMap::new();
        let kept = kept_layers(before.as_deref(), &doc.font, &changed);
        let mut stays =
            |glyph: &str, layer: &str| kept.contains(&(glyph, layer.trim_end_matches('\n'))) || !touched(&doc.font, &changed, &mut known, glyph, 0);
        self.paths.retain(|(glyph, layer), _| stays(glyph, layer));
        self.meshes.retain(|(glyph, layer, ..), _| stays(glyph, layer));
    }
}

/// The names of the glyphs that differ between two states of a font. `None` when there are many, or when something changed
/// that any outline may depend on.
fn changed(before: &Font, now: &Font) -> Option<HashSet<String>> {
    let same = before.units_per_em == now.units_per_em
        && Arc::ptr_eq(&before.masters, &now.masters)
        && Arc::ptr_eq(&before.info, &now.info)
        && before.axes == now.axes
        && before.glyphs.len() == now.glyphs.len();
    let mut changed = HashSet::new();
    for (before, now) in before.glyphs.iter().zip(now.glyphs.iter()).filter(|(before, now)| same && !Arc::ptr_eq(before, now)) {
        // Corners, caps and brushes, which hints name, begin with an underscore.
        if before.name != now.name || now.name.starts_with('_') || changed.len() >= MAX_CHANGED {
            return None;
        }
        changed.insert(now.name.to_string());
    }
    same.then_some(changed)
}

/// The layers of the changed glyphs that are as they were, by glyph and id: a drag changes one of them. Those with
/// components aren't among them, as what they are made of may have changed.
fn kept_layers<'a>(before: Option<&'a Font>, now: &'a Font, changed: &HashSet<String>) -> HashSet<(&'a str, &'a str)> {
    let pairs = changed.iter().filter_map(|name| Some((before?.glyph(name)?, now.glyph(name)?)));
    let same =
        pairs.flat_map(|(before, now)| now.layers.iter().filter(|layer| before.layers.contains(layer)).map(|layer| (now.name.as_str(), layer)));
    let components = |shapes: &[Shape]| shapes.iter().any(|shape| matches!(shape, Shape::Component(_)));
    same.filter(|(_, layer)| !components(&layer.shapes) && !layer.info.background.as_ref().is_some_and(|behind| components(&behind.shapes)))
        .map(|(glyph, layer)| (glyph, layer.id.as_str()))
        .collect()
}

/// Whether a glyph changed, or one of its components did.
fn touched(font: &Font, changed: &HashSet<String>, known: &mut HashMap<String, bool>, glyph: &str, deep: usize) -> bool {
    if changed.contains(glyph) || deep > MAX_DEEP {
        return true;
    }
    if let Some(known) = known.get(glyph) {
        return *known;
    }
    // Until it is known, for a glyph that contains itself.
    known.insert(glyph.to_owned(), false);
    let shapes = font.glyph(glyph).into_iter().flat_map(|glyph| &glyph.layers).flat_map(|layer| layer.shapes.iter());
    let found = shapes.filter_map(|shape| if let Shape::Component(part) = shape { Some(part.glyph.as_str()) } else { None });
    let found = found.collect::<HashSet<_>>().into_iter().any(|part| touched(font, changed, known, part, deep.saturating_add(1)));
    known.insert(glyph.to_owned(), found);
    found
}

/// What stays free between a letter and the edge of its box.
const EDGE: f32 = 3.0;

/// The room of a cell above the baseline and below it, as parts of the em, in a font whose letters need no more; and the
/// most it grows to, so that a few very tall letters don't make all of them small.
const ABOVE: (f32, f32) = (1.11, 1.8);
const BELOW: (f32, f32) = (0.39, 0.8);
/// How deep components are followed for the height of a letter.
const DEEP: usize = 4;

thread_local! {
    /// The room by font, so that it is measured once: an edit must not move every letter.
    static ROOMS: RefCell<HashMap<(u64, u16, usize, usize), (f32, f32)>> = RefCell::default();
}

/// The room every cell of this font has above and below the baseline, in ems: the same for all, so that the tallest
/// letters with their accents fit.
pub fn cell_room(doc: &DocState) -> (f32, f32) {
    let font = &doc.font;
    let key = (doc.id, font.units_per_em, font.glyphs.len(), font.masters.len());
    if let Some(room) = ROOMS.with(|rooms| rooms.borrow().get(&key).copied()) {
        return room;
    }
    let mut heights = HashMap::new();
    let (mut top, mut bottom) = (0.0_f64, 0.0_f64);
    for glyph in font.glyphs.iter() {
        let letter = glyph.unicodes.first().and_then(|code| char::from_u32(*code)).is_some_and(char::is_alphabetic);
        if !letter {
            continue;
        }
        for master in font.masters.iter() {
            if let Some((low, high)) = heights_of(font, &glyph.name, &master.id, &mut heights, 0) {
                (bottom, top) = (bottom.min(low), top.max(high));
            }
        }
    }
    let upm = f64::from(font.units_per_em.max(1));
    let room = (((top / upm) as f32 + 0.04).clamp(ABOVE.0, ABOVE.1), ((-bottom / upm) as f32 + 0.04).clamp(BELOW.0, BELOW.1));
    ROOMS.with(|rooms| rooms.borrow_mut().insert(key, room));
    room
}

/// Lowest and highest point of a letter in a master, its components with it.
fn heights_of(font: &Font, glyph: &str, master: &str, known: &mut HashMap<(String, String), Option<(f64, f64)>>, deep: usize) -> Option<(f64, f64)> {
    let key = (glyph.to_owned(), master.to_owned());
    if let Some(found) = known.get(&key) {
        return *found;
    }
    let mut out: Option<(f64, f64)> = None;
    let mut grow = |low: f64, high: f64| out = Some(out.map_or((low, high), |(a, b)| (a.min(low), b.max(high))));
    let layer = font.glyph(glyph).and_then(|own| own.layers.iter().find(|layer| layer.id == master));
    for shape in layer.into_iter().flat_map(|layer| &layer.shapes) {
        match shape {
            Shape::Path(path) => path.nodes.iter().for_each(|node| grow(node.y, node.y)),
            Shape::Component(part) if deep < DEEP => {
                if let Some((low, high)) = heights_of(font, &part.glyph, master, known, deep + 1) {
                    let at = part.affine();
                    let (a, b) = ((at * kurbo::Point::new(0.0, low)).y, (at * kurbo::Point::new(0.0, high)).y);
                    grow(a.min(b), a.max(b));
                }
            }
            _ => {}
        }
    }
    known.insert(key, out);
    out
}

/// The scale and the baseline with which a letter stands in a cell of `rect`.
pub fn cell_place(doc: &DocState, rect: Rect) -> (f32, f32) {
    let (above, below) = cell_room(doc);
    let upm = f32::from(doc.font.units_per_em.max(1));
    (rect.height() / (upm * (above + below)), rect.top() + rect.height() * above / (above + below))
}

impl Letters {
    fn fresh(&self, doc: &DocState) -> RefMut<'_, Kept> {
        RefMut::map(self.kept.borrow_mut(), |fonts| {
            let kept = fonts.entry(doc.id).or_default();
            if kept.revision != doc.revision {
                kept.follow(doc);
            }
            kept
        })
    }

    /// Drops what is kept of a font that was closed.
    pub fn forget(&self, font: u64) {
        self.kept.borrow_mut().remove(&font);
    }

    /// The outline of a glyph with its components, in font units: in a master, or that of another of its layers by its id.
    /// `None` for a glyph the font lacks.
    pub fn outline(&self, doc: &DocState, glyph: &str, layer: &str) -> Option<Arc<BezPath>> {
        let mut kept = self.fresh(doc);
        let key = (glyph.to_owned(), layer.to_owned());
        let made = || {
            let own = doc.font.glyph(glyph)?;
            let found = own.layers.iter().find(|other| other.id == layer);
            let path = match found {
                Some(found) if is_styled(doc, found) => Ok(canvas_outline(&doc.font, found)),
                Some(found) => doc.font.layer_outline_of(own, found),
                None => doc.font.outline_of(own, layer),
            };
            path.ok().map(Arc::new)
        };
        kept.paths.entry(key).or_insert_with(made).clone()
    }

    /// The outline of what lies in the background of a layer.
    pub fn background(&self, doc: &DocState, glyph: &str, layer: &str) -> Option<Arc<BezPath>> {
        let own = doc.font.glyph(glyph)?;
        let front = own.layers.iter().find(|other| other.id == layer)?;
        let behind = front.info.background.as_ref().filter(|behind| !behind.shapes.is_empty())?;
        let mut kept = self.fresh(doc);
        // No id of a layer holds a line break.
        let key = (glyph.to_owned(), format!("{layer}\n"));
        let made = || {
            let mut alone = Layer::new(front.master.clone(), front.width);
            alone.shapes = behind.shapes.clone();
            doc.font.layer_outline_of(own, &alone).ok().map(Arc::new)
        };
        kept.paths.entry(key).or_insert_with(made).clone()
    }

    /// Fills a glyph with its origin at `at` and `scale` points for one font unit.
    pub fn paint(&self, painter: &Painter, doc: &DocState, glyph: &str, master: &str, at: Pos2, scale: f32, colour: Color32) {
        self.paint_as(painter, doc, (glyph, master), (at, scale), colour, false);
    }

    /// The same turned clockwise around the origin, as a letter lies in a column.
    #[expect(clippy::too_many_arguments, reason = "as paint")]
    pub fn paint_turned(&self, painter: &Painter, doc: &DocState, glyph: &str, master: &str, at: Pos2, scale: f32, colour: Color32) {
        self.paint_as(painter, doc, (glyph, master), (at, scale), colour, true);
    }

    fn paint_as(&self, painter: &Painter, doc: &DocState, (glyph, master): (&str, &str), (at, scale): (Pos2, f32), colour: Color32, turned: bool) {
        let Some(path) = self.outline(doc, glyph, master) else { return };
        let bounds = path.bounding_box();
        let pixels = painter.ctx().pixels_per_point();
        if bounds.width().max(bounds.height()) * f64::from(scale) > MAX_KEPT_SIDE {
            let s = f64::from(scale);
            let [a, b, c, d] = if turned { [0.0, s, s, 0.0] } else { [s, 0.0, 0.0, -s] };
            let affine = Affine::new([a, b, c, d, f64::from(at.x), f64::from(at.y)]);
            if let Some(mesh) = nonzero(&flatten(&path, affine), painter.clip_rect(), colour, pixels) {
                painter.add(mesh);
            }
            return;
        }
        // On whole pixels a kept shape is as sharp as a new one.
        let at = pos2((at.x * pixels).round() / pixels, (at.y * pixels).round() / pixels);
        let mut kept = self.fresh(doc);
        if kept.meshes.len() > MAX_KEPT {
            kept.meshes.clear();
        }
        let key = (glyph.to_owned(), master.to_owned(), scale.to_bits(), pixels.to_bits());
        let mesh = kept.meshes.entry(key).or_insert_with(|| {
            let scale = f64::from(scale);
            let everything = Rect::from_center_size(Pos2::ZERO, vec2(4096.0, 4096.0));
            nonzero(&flatten(&path, Affine::new([scale, 0.0, 0.0, -scale, 0.0, 0.0])), everything, Color32::WHITE, pixels).map(Arc::new)
        });
        if let Some(mesh) = mesh {
            let mut mesh = Mesh::clone(mesh);
            if turned {
                for vertex in &mut mesh.vertices {
                    vertex.pos = pos2(-vertex.pos.y, vertex.pos.x);
                }
            }
            mesh.translate(at.to_vec2());
            for vertex in &mut mesh.vertices {
                vertex.color = tinted(vertex.color, colour);
            }
            painter.add(mesh);
        }
    }

    /// Fills a glyph as large as fits `rect` with the height of the em, in the middle of it.
    pub fn paint_in(&self, painter: &Painter, doc: &DocState, glyph: &str, master: &str, rect: Rect, colour: Color32) {
        let (scale, baseline) = cell_place(doc, rect);
        let width = doc.font.glyph(glyph).and_then(|g| g.layers.iter().find(|layer| layer.id == master)).map_or(0.0, |layer| layer.width);
        let at = pos2(rect.center().x - width as f32 * scale / 2.0, baseline);
        self.paint(&painter.with_clip_rect(painter.clip_rect().intersect(rect)), doc, glyph, master, at, scale, colour);
    }

    /// Fills a glyph with `em` points for the em, in the middle of `rect` by what it draws: an accent can have no width.
    /// All stand on one line, but one that would leave `rect` above or below is moved into it.
    #[expect(clippy::too_many_arguments, reason = "as paint_in, and the size")]
    pub fn paint_middle(&self, painter: &Painter, doc: &DocState, glyph: &str, master: &str, rect: Rect, em: f32, colour: Color32) {
        let Some(path) = self.outline(doc, glyph, master) else { return };
        let bounds = path.bounding_box();
        let scale = em / f32::from(doc.font.units_per_em.max(1));
        let middle = ((bounds.x0 + bounds.x1) / 2.0) as f32;
        let line = rect.center().y + em * 0.26;
        let (highest, lowest) = (rect.top() + EDGE + bounds.y1 as f32 * scale, rect.bottom() - EDGE + bounds.y0 as f32 * scale);
        let at = pos2(rect.center().x - middle * scale, line.min(lowest).max(highest));
        self.paint(painter, doc, glyph, master, at, scale, colour);
    }

    /// How wide what [`Letters::paint_middle`] fills is; 0 for a glyph without a drawing.
    pub fn drawn_width(&self, doc: &DocState, glyph: &str, master: &str, em: f32) -> f32 {
        let path = self.outline(doc, glyph, master).filter(|path| !path.elements().is_empty());
        path.map_or(0.0, |path| path.bounding_box().width() as f32 * em / f32::from(doc.font.units_per_em.max(1)))
    }
}

/// Whether a path of the layer, or of a component in it, has a stroke or cuts others away.
pub fn is_styled(doc: &DocState, layer: &Layer) -> bool {
    let own = |layer: &Layer| layer.shapes.iter().any(|shape| matches!(shape, Shape::Path(path) if !path.info.attrs.is_empty()));
    let base = |name: &str| doc.font.glyph(name).and_then(|glyph| glyph.layer(&layer.master)).is_some_and(own);
    own(layer) || layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(part) if !part.info.attrs.is_empty() || base(&part.glyph)))
}

/// Fills an outline that is no glyph of a master, such as one calculated for an instance: its origin at `at`, `scale` points
/// for one font unit. It is filled anew each time, so it is for a few small letters.
pub fn fill(painter: &Painter, path: &BezPath, at: Pos2, scale: f32, colour: Color32) {
    let affine = Affine::new([f64::from(scale), 0.0, 0.0, -f64::from(scale), f64::from(at.x), f64::from(at.y)]);
    if let Some(mesh) = nonzero(&flatten(path, affine), painter.clip_rect(), colour, painter.ctx().pixels_per_point()) {
        painter.add(mesh);
    }
}

/// Draws one shape as large as fits `rect`: filled, or as a line `stroke` units wide. Gives where its origin lies and the points for
/// one font unit. It is worked out anew each time.
pub fn fit(painter: &Painter, path: &BezPath, rect: Rect, stroke: Option<f64>, colour: Color32) -> Option<(Pos2, f32)> {
    let line = stroke.filter(|width| width.is_finite()).unwrap_or(0.0).max(0.0);
    let bounds = path.bounding_box().inflate(line / 2.0, line / 2.0);
    if !(bounds.is_finite() && !path.elements().is_empty()) {
        return None;
    }
    let scale = (rect.width() / (bounds.width() as f32).max(1.0)).min(rect.height() / (bounds.height() as f32).max(1.0));
    let middle = bounds.center();
    let at = pos2(rect.center().x - middle.x as f32 * scale, rect.center().y + middle.y as f32 * scale);
    if stroke.is_none() {
        fill(painter, path, at, scale, colour);
        return Some((at, scale));
    }
    let affine = Affine::new([f64::from(scale), 0.0, 0.0, -f64::from(scale), f64::from(at.x), f64::from(at.y)]);
    for contour in flatten(path, affine) {
        painter.line(contour, Stroke::new((line as f32 * scale).max(1.0), colour));
    }
    Some((at, scale))
}

/// `colour` as strong as the share of a pixel a white shape covers.
fn tinted(share: Color32, colour: Color32) -> Color32 {
    if share.a() == u8::MAX { colour } else { colour.gamma_multiply_u8(share.a()) }
}

/// How far the lines drawn for a curve lie from it, in points. Coarser ones show as facets on large letters.
const FLATNESS: f64 = 0.05;

/// The contours of `path` mapped by `affine`, as polylines.
pub fn flatten(path: &BezPath, affine: Affine) -> Vec<Vec<Pos2>> {
    let mapped = affine * path.clone();
    let mut contours: Vec<Vec<Pos2>> = Vec::new();
    let mut count = 0usize;
    let point = |p: kurbo::Point| pos2(p.x as f32, p.y as f32);
    glyphcraft_geom::flatten(&mapped, FLATNESS, |el| {
        count = count.saturating_add(1);
        if count > MAX_POINTS {
            return;
        }
        match el {
            PathEl::MoveTo(p) => contours.push(vec![point(p)]),
            PathEl::LineTo(p) => {
                if let Some(contour) = contours.last_mut() {
                    contour.push(point(p));
                }
            }
            PathEl::ClosePath => {
                if let Some(contour) = contours.last_mut()
                    && let Some(first) = contour.first().copied()
                {
                    contour.push(first);
                }
            }
            _ => {}
        }
    });
    contours.retain(|c| c.len() > 1 && c.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    contours
}
