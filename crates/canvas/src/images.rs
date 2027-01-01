//! *Show Image*: the picture behind the open letter. Its file is read and decoded on a thread of its own and kept while the
//! letter is worked on; a file that is missing or can't be drawn shows a mark in its place.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use egui::epaint::Vertex;
use egui::{Align2, Color32, ColorImage, FontId, Mesh, Pos2, Rect, Shape, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use glyphcraft_kit::engine::color::AssetStore;
use glyphcraft_kit::engine::guard::catch_panic;
use glyphcraft_kit::engine::imagery::ImageFormat;
use glyphcraft_kit::engine::links::is_inside;
use glyphcraft_kit::engine::model::{self, Image, Layer, LayerSide};
use glyphcraft_kit::{Cx, size};
use glyphcraft_tools::image::ImageGeom;
use glyphcraft_widgets::picture_file::{Found, decoded};

use crate::open::Open;
use crate::{IMAGE, Page};

/// The most files kept, each at most `SIDE` pixels long.
const KEPT: usize = 8;
const SIDE: u32 = 4096;
/// How a file whose opacity isn't said is drawn, in percent, and how much of that a locked one keeps.
const FAINT: f64 = 50.0;
const LOCKED: f32 = 0.5;
/// The side of the mark for a file that isn't there.
pub(crate) const MARK: f32 = 48.0;
/// Half the side of a handle.
const KNOB: f32 = 2.5;

/// The font, the master whose folder the path belongs to, and the path the drawing states.
type Key = (u64, String, String);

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
    /// The files kept in the state they were read in, and those that were seen in another one since.
    states: Rc<RefCell<States>>,
    /// The state of the font the files were last compared for.
    compared: Option<(u64, u64)>,
}

#[derive(Default)]
struct States {
    read: HashMap<Key, State>,
    other: Vec<Key>,
}

/// By what a file is known to be the same one.
enum State {
    /// The version of a file on the disk.
    Disk(Option<u64>),
    /// The bytes the font holds. A path can get others, and Undo brings the first ones back.
    Held(Option<Arc<[u8]>>),
}

impl State {
    fn of(assets: &dyn AssetStore, file: &str) -> State {
        if is_inside(file) { State::Held(assets.read(file).ok()) } else { State::Disk(assets.version(file)) }
    }

    fn same(&self, other: &State) -> bool {
        match (self, other) {
            (State::Disk(one), State::Disk(two)) => one == two,
            (State::Held(None), State::Held(None)) => true,
            (State::Held(Some(one)), State::Held(Some(two))) => Arc::ptr_eq(one, two),
            _ => false,
        }
    }
}

fn of_side(layer: &Layer, side: LayerSide) -> Option<(&Image, bool)> {
    let (image, shapes) = match side {
        LayerSide::Foreground => (layer.info.image.as_ref()?, layer.shapes.as_slice()),
        LayerSide::Background => {
            let background = layer.info.background.as_ref()?;
            (background.image.as_ref()?, background.shapes.as_slice())
        }
        // Its image is that of the side it belongs to.
        LayerSide::Mask | LayerSide::BackgroundMask => return None,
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
        self.compare(ui, page.cx);
        let Some(open) = Open::of(page) else { return };
        let own = open.glyph.layers.iter().find(|layer| layer.id == open.layer.id).unwrap_or(&open.layer);
        let seen = |layer: &&Layer| layer.id != own.id && layer.info.visible && layer.lies_behind(&open.master.id);
        for behind in open.glyph.layers.iter().filter(seen).filter(|_| page.cx.is_on(IMAGE)) {
            if let Some(image) = &behind.info.image {
                self.draw(ui, &open, &behind.master, image);
            }
        }
        let sides = [LayerSide::Foreground, LayerSide::Background];
        for side in sides.into_iter().filter(|side| *side == LayerSide::Foreground || *side == open.side.of_image()) {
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
        let kept = &mut self.kept;
        self.states.borrow_mut().other.retain(|key| {
            let reading = matches!(kept.get(key), Some(Kept::Reading));
            if !reading {
                kept.remove(key);
            }
            reading
        });
    }

    /// Once the font is another one, looks which files are others than those read: *Update* in the window Links takes one in
    /// while the main window stays behind.
    fn compare(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let now = cx.doc().map(|doc| (doc.id, doc.revision));
        if self.compared == now || ui.input(|input| input.pointer.any_down()) {
            return;
        }
        self.compared = now;
        self.states.borrow_mut().read.retain(|key, _| self.kept.contains_key(key));
        if self.kept.is_empty() {
            return;
        }
        let (states, ctx) = (Rc::clone(&self.states), ui.ctx().clone());
        cx.work(move |session, _, _| {
            let Some(font) = session.active().map(|doc| doc.id) else { return None };
            let assets = session.assets();
            let mut states = states.borrow_mut();
            let States { read, other } = &mut *states;
            read.retain(|key, state| {
                let same = key.0 != font || State::of(assets.as_ref(), &assets.on_layer(&key.1, &key.2)).same(state);
                if !same {
                    other.push(key.clone());
                }
                same
            });
            if !other.is_empty() {
                ctx.request_repaint();
            }
            None
        });
    }

    fn read(&mut self, ui: &Ui, cx: &Cx<'_>, key: &Key) {
        if self.kept.len() >= KEPT {
            self.kept.retain(|_, kept| matches!(kept, Kept::Reading));
            self.states.borrow_mut().read.retain(|key, _| self.kept.contains_key(key));
        }
        self.kept.insert(key.clone(), Kept::Reading);
        let (found, ctx, key) = (Arc::clone(&self.found), ui.ctx().clone(), key.clone());
        let side = u32::try_from(ctx.input(|input| input.max_texture_side)).unwrap_or(SIDE).min(SIDE);
        let states = Rc::clone(&self.states);
        cx.work(move |session, _, _| {
            let assets = session.assets();
            let file = assets.on_layer(&key.1, &key.2).into_owned();
            states.borrow_mut().read.insert(key.clone(), State::of(assets.as_ref(), &file));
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
