//! The mark cloud: while anchors are selected, the marks that attach at them, laid over every glyph of the text that
//! has an anchor of that name (`appearance.markCloudOnAnchorSelection`, `appearance.displayMarkCloud`).
//! In the window with places that is a switch (`view.showMarkCloud`); while it is off, the edited glyph shows the outline
//! of one mark, and nothing while something is dragged.
//!
//! Which marks attach comes from [`glyphcraft_engine::components::marks`]; a glyph's anchors are its effective ones, so a
//! composite shows the cloud at the anchors it gets from its components, where the font that is built has them
//! ([`PassedAnchors`]: a UFO passes them on only when its filter list says so). The marks of one list and anchor are one shape
//! placed at each glyph's anchor: a fill of their union, one texture per zoom step for all the glyphs, and on the
//! edited glyph their outlines.
//! [`refresh`] keeps the shapes while a drag runs, and only places them again.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use craft::behavior::kurbo::Affine;
use craft::ui::primitives::TextureCache;
use egui::{Color32, ColorImage, Pos2, Rect, Shape, Stroke, TextureOptions};
use glyphcraft_engine::compile::PassedAnchors;
use glyphcraft_engine::components::marks::{AttachingMark, attaching_marks, listed_marks};
use glyphcraft_engine::components::propagate::{AnchorSource, effective_anchors_with};
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_engine::model::{Font, LayerSide};
use glyphcraft_geom::{BezPath, Shape as _};
use glyphcraft_render::{Style, render_path};

use super::color::paint::{texture_scale, textured_quad};
use super::layers::PaintCx;
use super::paint::{outline_shapes, screen};
use super::text::{shows_text, text_mode};
use super::tools::{Target, target};
use crate::app::GlyphCraftApp;

/// Most text items that show a cloud.
const MAX_ITEMS: usize = 500;
/// Most selected anchors that show one.
const MAX_ANCHORS: usize = 16;
/// Most path elements one cloud holds; marks that would exceed it are left out.
const MAX_ELEMENTS: usize = 50_000;

/// The marks of one list that attach at one anchor, around the anchor at (0, 0).
#[derive(Debug)]
pub struct MarkShape {
    pub outline: BezPath,
    bounds: glyphcraft_geom::Rect,
    /// Tells the outline's textures from those of other shapes.
    key: u64,
}

/// The cloud of one anchor on one glyph.
#[derive(Clone, Debug)]
pub struct CloudPart {
    /// The text item; `None` for the edited glyph.
    pub item: Option<usize>,
    /// The anchor, in the glyph's font units.
    pub at: [f64; 2],
    pub shape: Arc<MarkShape>,
}

impl PartialEq for CloudPart {
    fn eq(&self, other: &Self) -> bool {
        self.item == other.item && self.at == other.at && Arc::ptr_eq(&self.shape, &other.shape)
    }
}

/// What the canvas draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cloud {
    pub parts: Vec<CloudPart>,
    /// Only outlines show.
    pub thin: bool,
}

/// What the parts were placed from.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    doc: (u64, u64),
    data: u64,
    target: Target,
    anchors: Vec<String>,
    text: Option<u64>,
    marks: Marks,
}

/// Which of the marks that attach show.
#[derive(Clone, Debug, PartialEq)]
enum Marks {
    All,
    /// The first of these that attaches, else a common one.
    One(Vec<String>),
}

/// The shapes by the database's list and the anchor's name; `None` when no mark attaches.
type Shapes = HashMap<(Option<Vec<String>>, String), Option<Arc<MarkShape>>>;

/// The shapes and what they were made from.
#[derive(Debug, Default)]
pub struct CloudCache {
    key: Option<Key>,
    /// The document and its revision, the glyph data's revision and the master the shapes are of.
    made: Option<((u64, u64), u64, String)>,
    shapes: Shapes,
    /// The marks that stand on the edited letter in the text.
    pub beside: Vec<String>,
    /// The mark the person chose to see at an anchor; where it does not attach another one shows.
    pub chosen: Option<String>,
}

/// Brings `ToolView::cloud` up to date.
pub fn refresh(app: &mut GlyphCraftApp) {
    let Some(key) = key(app) else {
        if app.tools.cloud.key.is_some() {
            let CloudCache { beside, chosen, .. } = std::mem::take(&mut app.tools.cloud);
            app.tools.cloud = CloudCache { beside, chosen, ..CloudCache::default() };
            app.tools.view.cloud = Cloud::default();
        }
        return;
    };
    if app.tools.cloud.key.as_ref() == Some(&key) {
        return;
    }
    let mut cache = std::mem::take(&mut app.tools.cloud);
    let parts = parts(app, &key, &mut cache).unwrap_or_default();
    let thin = key.marks != Marks::All;
    cache.key = Some(key);
    app.tools.cloud = cache;
    app.tools.view.cloud = Cloud { parts, thin };
}

/// What to show a cloud for; `None` for no cloud.
fn key(app: &GlyphCraftApp) -> Option<Key> {
    let anchors: Vec<String> = app.view.selected().selection.anchors.iter().filter(|a| !a.starts_with('_')).take(MAX_ANCHORS).cloned().collect();
    let one = app.places.is_some() && !app.session.view_switches().mark_cloud;
    let off = match app.places {
        Some(_) => one && app.session.interaction().is_some(),
        None => !app.session.settings().get_bool("appearance.displayMarkCloud").unwrap_or(true),
    };
    if anchors.is_empty() || text_mode(&app.view) || off {
        return None;
    }
    let target = target(&app.session, &app.view).filter(|t| t.side == LayerSide::Foreground)?;
    let doc = app.session.active()?;
    let text = (!one && shows_text(&doc.font, &app.view)).then_some(app.view.text.revision);
    let marks = if one { Marks::One(app.tools.cloud.chosen.iter().chain(&app.tools.cloud.beside).cloned().collect()) } else { Marks::All };
    Some(Key { doc: (doc.id, doc.revision), data: app.session.glyph_data_revision(), target, anchors, text, marks })
}

fn parts(app: &GlyphCraftApp, key: &Key, cache: &mut CloudCache) -> Option<Vec<CloudPart>> {
    let font = app.session.font().ok()?;
    let data = app.session.glyph_data().ok()?;
    let master = key.target.layer_in(font)?.master.clone();
    let made = (key.doc, key.data, master.clone());
    // While a drag runs, the marks stay as they were when it began.
    let same_drag = app.session.interaction().is_some()
        && cache.made.as_ref().is_some_and(|((doc, _), data, m)| *doc == key.doc.0 && *data == key.data && *m == master);
    let others = cache.key.as_ref().is_some_and(|last| last.marks != key.marks);
    if others || (cache.made.as_ref() != Some(&made) && !same_drag) {
        cache.shapes.clear();
        cache.made = Some(made);
    }
    let mut items: Vec<(Option<usize>, &str, &str)> = vec![(None, key.target.glyph.as_str(), key.target.layer.as_str())];
    if key.text.is_some() {
        let text = &app.view.tab().text;
        let edited = text.edited_index();
        let others = (0..text.len()).filter(|i| Some(*i) != edited).filter_map(|i| {
            let name = text.item_glyph(i)?;
            Some((Some(i), name, text.layer_of(i, name).unwrap_or(master.as_str())))
        });
        items.extend(others.take(MAX_ITEMS));
    }
    // The places of the selected anchors on each glyph, by name and layer, with the shape each shows.
    let mut placed: HashMap<(&str, &str), Vec<Placed>> = HashMap::new();
    let passed = PassedAnchors::of(font, &master);
    let mut out = Vec::new();
    for (item, glyph, layer) in items {
        let on = placed
            .entry((glyph, layer))
            .or_insert_with(|| clouds_on(font, &data, (glyph, layer), key, (master.as_str(), &passed), &mut cache.shapes));
        out.extend(on.iter().map(|(at, shape)| CloudPart { item, at: *at, shape: Arc::clone(shape) }));
    }
    Some(out)
}

/// Where a mark goes and the shape it shows.
type Placed = ([f64; 2], Arc<MarkShape>);

/// The selected anchors that a layer of a glyph has in the font that is built, with the marks that attach at each.
fn clouds_on(
    font: &Font,
    data: &GlyphData,
    (glyph, layer): (&str, &str),
    key: &Key,
    (master, passed): (&str, &PassedAnchors),
    shapes: &mut Shapes,
) -> Vec<Placed> {
    let Ok(anchors) = effective_anchors_with(font, Some(data), glyph, layer) else { return Vec::new() };
    let all = passed.reach(glyph);
    let mut listed: Option<Option<Vec<String>>> = None;
    let mut out = Vec::new();
    for name in &key.anchors {
        let Some(a) = anchors.iter().find(|a| a.name == *name && (all || a.source == AnchorSource::Own)) else { continue };
        let list = listed.get_or_insert_with(|| listed_marks(data, glyph)).clone();
        let shape = shapes
            .entry((list, name.clone()))
            .or_insert_with_key(|(list, name)| shape(font, &marks(font, data, &key.marks, list.as_deref(), name, master), master));
        if let Some(shape) = shape
            && a.x.is_finite()
            && a.y.is_finite()
        {
            out.push(([a.x, a.y], Arc::clone(shape)));
        }
    }
    out
}

/// The marks of `listed` that show at `anchor`.
fn marks(font: &Font, data: &GlyphData, which: &Marks, listed: Option<&[String]>, anchor: &str, master: &str) -> Vec<AttachingMark> {
    let Marks::One(beside) = which else { return attaching_marks(font, data, listed, anchor, master) };
    let there = attaching_marks(font, data, Some(beside), anchor, master).into_iter().next();
    let code = |mark: &AttachingMark| font.glyph(&mark.glyph).and_then(|g| g.unicodes.iter().min().copied()).unwrap_or(u32::MAX);
    let one = there.or_else(|| attaching_marks(font, data, listed, anchor, master).into_iter().min_by_key(code));
    one.into_iter().collect()
}

/// `marks` as one shape around the anchor; `None` when none has an outline.
fn shape(font: &Font, marks: &[AttachingMark], master: &str) -> Option<Arc<MarkShape>> {
    let mut outline = BezPath::new();
    for mark in marks {
        let Ok(mut path) = font.outline(&mark.glyph, master) else { continue };
        if outline.elements().len() + path.elements().len() > MAX_ELEMENTS {
            break;
        }
        path.apply_affine(Affine::translate((-mark.x, -mark.y)));
        outline.extend(path.elements().iter().copied());
    }
    if outline.elements().is_empty() {
        return None;
    }
    let mut hasher = DefaultHasher::new();
    format!("{outline:?}").hash(&mut hasher);
    Some(Arc::new(MarkShape { bounds: outline.bounding_box(), key: hasher.finish(), outline }))
}

/// The fill of `shape` in `colour`, on the quad `corners` (its bounds on screen, top left first).
fn fill(cx: &PaintCx<'_>, shape: &MarkShape, corners: [Pos2; 4], colour: Color32) -> Option<Shape> {
    let b = shape.bounds;
    let (scale, width, height) = texture_scale(cx.camera.scale() * f64::from(cx.painter.pixels_per_point()), b)?;
    let image = || {
        let to_pixels = Affine::new([scale, 0.0, 0.0, -scale, -b.x0 * scale, b.y1 * scale]);
        let style = Style { ink: [u8::MAX; 4], background: [0; 4], anti_alias: true };
        match render_path(&shape.outline, to_pixels, width, height, &style) {
            Ok(image) => ColorImage::from_rgba_premultiplied([width as usize, height as usize], &image.pixels),
            Err(_) => ColorImage::filled([1, 1], Color32::TRANSPARENT),
        }
    };
    let texture = TextureCache::texture_with(cx.painter.ctx(), ("glyphcraftMarkCloud", shape.key, scale.to_bits()), TextureOptions::LINEAR, image);
    Some(textured_quad(texture, corners, colour))
}

pub fn paint(cx: &PaintCx<'_>) {
    cx.painter.extend(shapes(cx));
}

/// The cloud's fills unless it is thin, and the marks' outlines on the edited glyph.
pub fn shapes(cx: &PaintCx<'_>) -> Vec<Shape> {
    if !cx.display.anchors {
        return Vec::new();
    }
    let t = cx.tokens;
    let colour = t.outline.gamma_multiply(t.mark_cloud_opacity);
    let mut out = Vec::new();
    for part in &cx.tools.cloud.parts {
        let origin = match part.item {
            None => [0.0, 0.0],
            Some(item) => match cx.text.glyphs.iter().find(|g| g.item == item) {
                Some(g) => g.at,
                None => continue,
            },
        };
        let [x, y] = [origin[0] + part.at[0], origin[1] + part.at[1]];
        let b = part.shape.bounds;
        let place = |px: f64, py: f64| screen(cx, [x + px, y + py]);
        let (Some(p0), Some(p1), Some(p2), Some(p3)) = (place(b.x0, b.y1), place(b.x1, b.y1), place(b.x1, b.y0), place(b.x0, b.y0)) else {
            continue;
        };
        let corners = [p0, p1, p2, p3];
        if !Rect::from_points(&corners).intersects(cx.rect) {
            continue;
        }
        if !cx.tools.cloud.thin {
            out.extend(fill(cx, &part.shape, corners, colour));
        }
        if part.item.is_none() {
            let stroke = Stroke::new(t.outline_width, t.outline.gamma_multiply(t.mark_cloud_outline_opacity));
            out.extend(outline_shapes(cx, &(Affine::translate((x, y)) * &part.shape.outline), stroke));
        }
    }
    out
}
