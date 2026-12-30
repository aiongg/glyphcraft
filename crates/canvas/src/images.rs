//! *Show Image*: the picture behind the open letter. Its file is read and decoded on a thread of its own and kept while the
//! letter is worked on; a file that is missing or can't be drawn shows a mark in its place.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use egui::epaint::Vertex;
use egui::{Align2, Color32, ColorImage, FontId, Mesh, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use glyphcraft_kit::engine::color::AssetStore;
use glyphcraft_kit::engine::guard::catch_panic;
use glyphcraft_kit::engine::imagery::{self, ImageFormat, Rgba8};
use glyphcraft_kit::engine::model::{self, Image, Layer, LayerSide};
use glyphcraft_kit::{Cx, size};
use glyphcraft_tools::image::ImageGeom;

use crate::open::Open;
use crate::{IMAGE, Page};

/// The most files kept, each at most `SIDE` pixels long.
const KEPT: usize = 8;
const SIDE: u32 = 4096;
/// How a file whose opacity isn't said is drawn, in percent, and how much of that a locked one keeps.
const FAINT: f64 = 50.0;
const LOCKED: f32 = 0.5;
/// The pixels a point of a PDF page gets.
const PDF: f64 = 4.0;
/// The side of the mark for a file that isn't there.
pub(crate) const MARK: f32 = 48.0;
/// Half the side of a handle.
const KNOB: f32 = 2.5;

/// The font, the master whose folder the path belongs to, and the path the drawing states.
type Key = (u64, String, String);

/// What was found in a file. The size is the picture's own: its pixels, or the points of a PDF page.
enum Found {
    Pixels(Rgba8, [u32; 2]),
    /// A format that is kept but not drawn.
    Other(ImageFormat),
    Nothing,
}

enum Kept {
    Reading,
    Ready(TextureHandle, [u32; 2]),
    Other(ImageFormat),
    Nothing,
}

#[derive(Default)]
pub(crate) struct Images {
    kept: HashMap<Key, Kept>,
    /// What the threads found.
    found: Arc<Mutex<Vec<(Key, Found)>>>,
}

fn of_side(layer: &Layer, side: LayerSide) -> Option<(&Image, bool)> {
    let (image, shapes) = match side {
        LayerSide::Foreground => (layer.info.image.as_ref()?, layer.shapes.as_slice()),
        LayerSide::Background => {
            let background = layer.info.background.as_ref()?;
            (background.image.as_ref()?, background.shapes.as_slice())
        }
    };
    let empty = !shapes.iter().any(|shape| matches!(shape, model::Shape::Path(_) | model::Shape::Component(_)));
    Some((image, empty))
}

impl Images {
    /// Draws the pictures of the open letter: those of the further backgrounds that are seen, that of the front, and over it
    /// that of the background while one works there.
    /// `selected` is `true` while the one in hand is selected.
    pub fn paint(&mut self, ui: &Ui, page: &Page<'_>, selected: bool) {
        self.take_in(ui);
        let Some(open) = Open::of(page) else { return };
        let own = open.glyph.layers.iter().find(|layer| layer.id == open.layer.id).unwrap_or(&open.layer);
        let seen = |layer: &&Layer| layer.id != own.id && layer.info.visible && layer.lies_behind(&open.master.id);
        for behind in open.glyph.layers.iter().filter(seen).filter(|_| page.cx.is_on(IMAGE)) {
            if let Some(image) = &behind.info.image {
                self.draw(ui, &open, &behind.master, image);
            }
        }
        let sides = [LayerSide::Foreground, LayerSide::Background];
        for side in sides.into_iter().filter(|side| *side == LayerSide::Foreground || *side == open.side) {
            let Some((image, empty)) = of_side(own, side) else { continue };
            if !empty && !page.cx.is_on(IMAGE) {
                continue;
            }
            let geom = self.draw(ui, &open, &own.master, image);
            if let Some(geom) = geom.filter(|geom| selected && !geom.locked && side == open.side) {
                frame(ui, &open, &geom);
            }
        }
    }

    /// Takes in what the threads found, and forgets every file when the window comes to the front: it may have changed.
    fn take_in(&mut self, ui: &Ui) {
        if ui.input(|input| input.events.iter().any(|event| matches!(event, egui::Event::WindowFocused(true)))) {
            self.kept.retain(|_, kept| matches!(kept, Kept::Reading));
        }
        let found = std::mem::take(&mut *self.found.lock().unwrap_or_else(PoisonError::into_inner));
        for (key, found) in found {
            let kept = match found {
                Found::Pixels(image, size) => {
                    let pixels = ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.pixels);
                    Kept::Ready(ui.ctx().load_texture("picture", pixels, TextureOptions::LINEAR), size)
                }
                Found::Other(format) => Kept::Other(format),
                Found::Nothing => Kept::Nothing,
            };
            self.kept.insert(key, kept);
        }
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, key: &Key) {
        if self.kept.len() >= KEPT {
            self.kept.retain(|_, kept| matches!(kept, Kept::Reading));
        }
        self.kept.insert(key.clone(), Kept::Reading);
        let (found, ctx, key) = (Arc::clone(&self.found), ui.ctx().clone(), key.clone());
        let side = u32::try_from(ctx.input(|input| input.max_texture_side)).unwrap_or(SIDE).min(SIDE);
        cx.work(move |session, _, _| {
            let assets = session.assets();
            let file = assets.on_layer(&key.1, &key.2).into_owned();
            let work = move || {
                let read = catch_panic(|| decoded(assets.as_ref(), &file, side)).unwrap_or(Found::Nothing);
                found.lock().unwrap_or_else(PoisonError::into_inner).push((key, read));
                ctx.request_repaint();
            };
            match std::thread::Builder::new().name("picture".to_owned()).spawn(work) {
                Ok(_) => None,
                Err(e) => Some(format!("The picture could not be read: {e}")),
            }
        });
    }

    fn draw(&mut self, ui: &Ui, open: &Open<'_>, master: &str, image: &Image) -> Option<ImageGeom> {
        let key = (open.doc.id, master.to_owned(), image.path.clone().unwrap_or_default());
        if image.path.is_some() && !self.kept.contains_key(&key) {
            self.read(ui, open.page.cx, &key);
        }
        let kept = self.kept.get(&key).unwrap_or(&Kept::Nothing);
        let corner = ImageGeom::new(image, None).affine * kurbo::Point::ZERO;
        match kept {
            Kept::Reading => None,
            Kept::Other(format) => {
                mark(ui, open, open.at(corner.x, corner.y), Some(&format!("{format:?}").to_uppercase()));
                None
            }
            Kept::Nothing => {
                mark(ui, open, open.at(corner.x, corner.y), None);
                None
            }
            Kept::Ready(texture, [width, height]) => {
                let (width, height) = (f64::from(*width), f64::from(*height));
                let geom = ImageGeom::new(image, Some((width, height)));
                let part = geom.visible()?;
                let alpha = (image.alpha.filter(|alpha| alpha.is_finite()).unwrap_or(FAINT).clamp(0.0, 100.0) / 100.0) as f32;
                let color = Color32::WHITE.gamma_multiply(if image.locked { alpha * LOCKED } else { alpha });
                let mut mesh = Mesh::with_texture(texture.id());
                let ends = [(part.x0, part.y0), (part.x1, part.y0), (part.x1, part.y1), (part.x0, part.y1)];
                for ((x, y), pos) in ends.into_iter().zip(corners(open, &geom)?) {
                    // The rows of the pixels run down, the picture's own y runs up.
                    let uv = pos2((x / width) as f32, (1.0 - y / height) as f32);
                    mesh.vertices.push(Vertex { pos, uv, color });
                }
                mesh.add_triangle(0, 1, 2);
                mesh.add_triangle(0, 2, 3);
                ui.painter().add(Shape::mesh(mesh));
                Some(geom)
            }
        }
    }
}

/// The corners of what is seen of a picture, on the screen.
fn corners(open: &Open<'_>, geom: &ImageGeom) -> Option<[Pos2; 4]> {
    let corners = geom.corners()?.map(|corner| open.at(corner.x, corner.y));
    corners.iter().all(|at| at.x.abs() < 1e6 && at.y.abs() < 1e6).then_some(corners)
}

/// The edge of the selected picture with its eight handles.
fn frame(ui: &Ui, open: &Open<'_>, geom: &ImageGeom) {
    let Some(corners) = corners(open, geom) else { return };
    let look = &open.page.look;
    ui.painter().add(Shape::closed_line(corners.to_vec(), Stroke::new(1.0, look.hand)));
    for (_, knob) in geom.knobs() {
        let square = Rect::from_center_size(open.at(knob.x, knob.y), Vec2::splat(2.0 * KNOB));
        ui.painter().rect(square, 0.0, look.paper, Stroke::new(1.0, look.hand), StrokeKind::Middle);
    }
}

/// The mark for a picture that can't be drawn: a square with a cross, or with the name of its format.
fn mark(ui: &Ui, open: &Open<'_>, at: Pos2, format: Option<&str>) {
    if !(at.x.abs() < 1e6 && at.y.abs() < 1e6) {
        return;
    }
    let (painter, look) = (ui.painter(), &open.page.look);
    let rect = Rect::from_min_size(pos2(at.x, at.y - MARK), vec2(MARK, MARK));
    let stroke = Stroke::new(1.0, look.dot);
    painter.rect(rect, 0.0, look.pane, stroke, StrokeKind::Inside);
    match format {
        Some(format) => {
            painter.text(rect.center(), Align2::CENTER_CENTER, format, FontId::proportional(size::SMALL), look.quiet);
        }
        None => {
            painter.line_segment([rect.left_top(), rect.right_bottom()], stroke);
            painter.line_segment([rect.right_top(), rect.left_bottom()], stroke);
        }
    }
    let words =
        if format.is_some() { "This kind of picture isn\u{2019}t drawn" } else { "The file of this picture is missing or can\u{2019}t be read" };
    if ui.rect_contains_pointer(rect) && !ui.input(|input| input.pointer.any_down()) {
        egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), ui.scope_id().with("picture"), rect).show(|ui| ui.label(words));
    }
}

/// Reads the file; the limits on what is read are those of `imagery` and `io-pdf`.
fn decoded(assets: &dyn AssetStore, file: &str, side: u32) -> Found {
    let Ok(bytes) = assets.read(file) else { return Found::Nothing };
    let Ok(info) = imagery::sniff(&bytes) else { return Found::Nothing };
    if info.format == ImageFormat::Pdf {
        return page(&bytes, side);
    }
    if !info.format.decodable() {
        return Found::Other(info.format);
    }
    if bytes.len() > imagery::MAX_FILE_BYTES {
        return Found::Nothing;
    }
    match imagery::decode_rgba(&bytes, imagery::MAX_PIXELS) {
        Ok(image) => whole(image).map_or(Found::Nothing, |image| {
            let size = [image.width, image.height];
            Found::Pixels(shrunk(image, side), size)
        }),
        Err(_) => Found::Nothing,
    }
}

/// The first page of a PDF, whose size counts in points.
fn page(bytes: &[u8], side: u32) -> Found {
    let Ok((width, height)) = glyphcraft_io_pdf::page_size(bytes) else { return Found::Nothing };
    let points = |length: f64| length.round().clamp(1.0, f64::from(u32::MAX)) as u32;
    let fit = f64::from(side) / width.max(height);
    let scale = if fit.is_finite() && fit > 0.0 { PDF.min(fit) } else { return Found::Nothing };
    match glyphcraft_io_pdf::render_pdf(bytes, scale, u64::from(side) * u64::from(side)) {
        Ok(drawn) => whole(drawn.image).map_or(Found::Nothing, |image| Found::Pixels(shrunk(image, side), [points(width), points(height)])),
        Err(_) => Found::Nothing,
    }
}

/// The picture, when it has just the pixels its size says.
fn whole(image: Rgba8) -> Option<Rgba8> {
    let pixels = u64::from(image.width) * u64::from(image.height) * 4;
    (pixels > 0 && u64::try_from(image.pixels.len()).ok() == Some(pixels)).then_some(image)
}

/// Smaller by a whole factor, so that no side is longer than `side`: each pixel is the mean of a square.
fn shrunk(image: Rgba8, side: u32) -> Rgba8 {
    let by = image.width.max(image.height).div_ceil(side.max(1)) as usize;
    if by <= 1 {
        return image;
    }
    let (width, height) = (image.width as usize, image.height as usize);
    let (across, down) = (width.div_ceil(by), height.div_ceil(by));
    let mut pixels = Vec::with_capacity(across * down * 4);
    for top in (0..height).step_by(by) {
        for left in (0..width).step_by(by) {
            let (mut sum, mut count) = ([0u32; 4], 0u32);
            for y in top..(top + by).min(height) {
                let from = (y * width + left) * 4;
                let until = (y * width + (left + by).min(width)) * 4;
                for pixel in image.pixels.get(from..until).unwrap_or_default().chunks_exact(4) {
                    for (sum, part) in sum.iter_mut().zip(pixel) {
                        *sum += u32::from(*part);
                    }
                    count += 1;
                }
            }
            pixels.extend(sum.map(|sum| sum.checked_div(count).and_then(|mean| u8::try_from(mean).ok()).unwrap_or(0)));
        }
    }
    let smaller = |length: usize| u32::try_from(length).unwrap_or(u32::MAX);
    Rgba8 { width: smaller(across), height: smaller(down), pixels }
}
