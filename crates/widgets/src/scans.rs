//! The scans behind letters as the window shows them. One store for the canvas and for the small pictures in Layers, kept in the
//! egui context, so that a page is read once.
//!
//! A file is read on a thread of its own. What is seen of it is calculated on one more thread, the newest request of each [`Slot`]
//! after the other. One that has begun is finished: while a number is dragged, stopping at every change would show nothing. The last
//! picture of a slot stays until the next is there.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use egui::epaint::Vertex;
use egui::{Color32, ColorImage, Context, Id, Mesh, Painter, Pos2, Shape, TextureHandle, TextureOptions, Ui, ViewportId, pos2};
use glyphcraft_kit::Cx;
use glyphcraft_kit::engine::color::AssetStore;
use glyphcraft_kit::engine::guard::catch_panic;
use glyphcraft_kit::engine::imagery::{self, ImageFormat};
use glyphcraft_kit::engine::links::is_inside;
use glyphcraft_kit::engine::model::Image;
use glyphcraft_kit::engine::scan_view::{Look, Opened, Unread, opened};
use kurbo::{Affine, Rect};

use crate::picture_file::{Found, decoded};

/// The most bytes of decoded pages that are kept while they are not seen.
const MOST_BYTES: usize = 400 << 20;
/// The most files that are kept, large or small.
const MOST_FILES: usize = 64;
/// No side of a whole picture is longer, in pixels.
const SIDE: u32 = 4096;
/// The smallest pixels of a part, in pixels of the scan. They are finer than the scan's own, since Levels makes steps of those once small
/// type is enlarged.
const FINEST: f64 = 0.125;
/// The most of those: a whole letter at the size of the screen, but not a whole window, so that a number can be dragged.
const MOST_FINE: f64 = (1u64 << 21) as f64;
/// The most pixels of a part on the screen.
const MOST_PIXELS: f64 = (1u64 << 24) as f64;
/// The most bytes of calculated parts that are kept while they are not seen.
const MOST_SHOWN: u64 = 200 << 20;

/// A page of a file, as an image on a layer of `master` names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct File {
    pub font: u64,
    pub master: String,
    pub path: String,
    /// From 1.
    pub page: u32,
}

/// What is known of a file.
#[derive(Clone)]
pub enum Have {
    Reading,
    Ready(Arc<Page>),
    /// A format that is kept but not drawn.
    Other(ImageFormat),
    Nothing,
}

/// A page that was read.
pub struct Page {
    /// Another one for each time a file is read.
    number: u64,
    /// `None` for a file with more pixels than are calculated with.
    pub opened: Option<Opened>,
    /// The whole picture, for a file whose clear pixels are to stay clear and for one that is too large, with the picture's own size.
    pub whole: Option<(TextureHandle, [u32; 2])>,
}

impl Page {
    /// The size in the image's own units.
    pub fn size(&self) -> Option<(f64, f64)> {
        let scan = self.opened.as_ref().map(|opened| {
            let (width, height) = opened.scan.size();
            (f64::from(width) * opened.unit, f64::from(height) * opened.unit)
        });
        scan.or_else(|| self.whole.as_ref().map(|(_, [width, height])| (f64::from(*width), f64::from(*height))))
    }

    /// The whole picture of a file that is too large to calculate with.
    pub fn uncut(&self) -> Option<Shown> {
        let (texture, [width, height]) = self.whole.as_ref().filter(|_| self.opened.is_none())?;
        let (width, height) = (f64::from(*width), f64::from(*height));
        Some(Shown { texture: texture.clone(), place: Affine::new([width, 0.0, 0.0, -height, 0.0, height]) })
    }
}

/// By what a file is known to be the same one.
#[derive(Clone)]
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

/// A place on the screen that shows a part of a scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    pub id: Id,
    /// The slots with a lower one are calculated first.
    pub rank: u8,
}

/// A part of a scan as it is asked for.
#[derive(Clone)]
struct Wish {
    page: Arc<Page>,
    look: Look,
    /// In pixels of the scan.
    area: Rect,
    size: (u32, u32),
}

impl Wish {
    /// Whether this one has all that `needs` is, with pixels as large as `by` of those of the scan.
    fn serves(&self, page: &Page, look: &Look, needs: Rect, by: f64) -> bool {
        let own = self.area.width() / f64::from(self.size.0.max(1));
        let area = self.area.inflate(own, own);
        let holds = area.x0 <= needs.x0 && area.y0 <= needs.y0 && area.x1 >= needs.x1 && area.y1 >= needs.y1;
        self.page.number == page.number && holds && (own / by - 1.0).abs() < 0.05 && self.look.shows_same(look)
    }
}

/// A part that was calculated.
#[derive(Clone)]
pub struct Shown {
    pub texture: TextureHandle,
    /// From the unit square of the texture, whose y runs down, to the image's own units, whose y runs up.
    pub place: Affine,
}

impl Shown {
    /// Draws the part where `image` lies; `at` gives the place of a point of the letter on the screen.
    pub fn paint(&self, painter: &Painter, image: &Image, at: impl Fn(kurbo::Point) -> Pos2, color: Color32) {
        let place = image.transform.affine() * self.place;
        let corner = |x: f32, y: f32| Vertex { pos: at(place * kurbo::Point::new(f64::from(x), f64::from(y))), uv: pos2(x, y), color };
        quad(painter, &self.texture, [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)]);
    }
}

/// Draws a texture between four corners.
pub fn quad(painter: &Painter, texture: &TextureHandle, corners: [Vertex; 4]) {
    if corners.iter().any(|corner| !corner.pos.is_finite()) {
        return;
    }
    let mut mesh = Mesh::with_texture(texture.id());
    mesh.vertices.extend(corners);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// When something was last on the screen. Each window of the system counts its own frames, and one that rests counts none.
#[derive(Default)]
struct Seen {
    /// Grows with everything that is seen, in any window.
    order: u64,
    /// The last frame of each window that showed it.
    frames: Vec<(ViewportId, u64)>,
}

impl Seen {
    fn mark(&mut self, ctx: &Context, order: &mut u64) {
        *order = order.saturating_add(1);
        self.order = *order;
        let (at, now) = (ctx.viewport_id(), ctx.cumulative_frame_nr());
        match self.frames.iter_mut().find(|(window, _)| *window == at) {
            Some((_, frame)) => *frame = now,
            None => self.frames.push((at, now)),
        }
    }

    /// Whether no window shows it: each has drawn without it, or is closed.
    fn is_over(&self, ctx: &Context) -> bool {
        // egui counts no passes for a window that is closed, and must not be asked for its frames.
        let shows = |at: ViewportId, frame: u64| {
            let is_there = at == ctx.viewport_id() || ctx.cumulative_pass_nr_for(at) > 0;
            is_there && frame.saturating_add(2) >= ctx.cumulative_frame_nr_for(at)
        };
        !self.frames.iter().any(|(at, frame)| shows(*at, *frame))
    }
}

#[derive(Default)]
struct Kept {
    done: Option<Wish>,
    shown: Option<Shown>,
    bytes: u64,
    seen: Seen,
}

/// A file that is read or was.
struct Known {
    have: Have,
    seen: Seen,
    /// The number of the last time it was begun to be read.
    read: u64,
}

#[derive(Default)]
struct Inner {
    files: HashMap<File, Known>,
    /// The state each file was read in.
    states: HashMap<File, State>,
    /// The revision of each font its files were last compared for.
    compared: HashMap<u64, u64>,
    slots: HashMap<Id, Kept>,
    /// The newest request of each slot.
    waiting: Vec<(Slot, Wish)>,
    /// The one that is calculated now.
    running: Option<(Id, Wish)>,
    works: bool,
    /// How many times a file was begun to be read.
    read: u64,
    /// The last [`Seen::order`].
    order: u64,
    /// The window and its frame in which what is no longer seen was last dropped.
    tidied: Option<(ViewportId, u64)>,
}

#[derive(Clone, Default)]
pub struct Scans(Arc<Mutex<Inner>>);

impl Scans {
    /// The store of the app, which all its windows share.
    pub fn of(ctx: &Context) -> Scans {
        ctx.data_mut(|data| data.get_temp_mut_or_default::<Scans>(Id::unique("glyphcraft.scans")).clone())
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What is known of `file`, which is read when it wasn't yet.
    pub fn file(&self, ui: &Ui, cx: &Cx<'_>, file: &File) -> Have {
        self.compare(ui, cx);
        let number = {
            let mut guard = self.inner();
            let inner = &mut *guard;
            inner.tidy(ui.ctx());
            if let Some(known) = inner.files.get_mut(file) {
                known.seen.mark(ui.ctx(), &mut inner.order);
                return known.have.clone();
            }
            inner.read = inner.read.saturating_add(1);
            let mut seen = Seen::default();
            seen.mark(ui.ctx(), &mut inner.order);
            inner.files.insert(file.clone(), Known { have: Have::Reading, seen, read: inner.read });
            inner.read
        };
        let (scans, ctx, file) = (self.clone(), ui.ctx().clone(), file.clone());
        let side = u32::try_from(ctx.input(|input| input.max_texture_side)).unwrap_or(SIDE).min(SIDE);
        cx.work(move |session, _, _| {
            let assets = session.assets();
            let name = assets.on_layer(&file.master, &file.path).into_owned();
            let state = State::of(assets.as_ref(), &name);
            scans.inner().states.insert(file.clone(), state);
            let (again, lost) = (scans.clone(), file.clone());
            let work = move || {
                let have = catch_panic(|| read(number, &ctx, assets.as_ref(), (&name, file.page), side)).unwrap_or(Have::Nothing);
                scans.found(&file, number, have);
                redraw(&ctx);
            };
            match std::thread::Builder::new().name("scan file".to_owned()).spawn(work) {
                Ok(_) => None,
                Err(e) => {
                    again.found(&lost, number, Have::Nothing);
                    Some(format!("The picture could not be read: {e}"))
                }
            }
        });
        Have::Reading
    }

    /// Keeps what the reading `number` of a file gave, unless the file has changed since and is read anew.
    fn found(&self, file: &File, number: u64, have: Have) {
        if let Some(known) = self.inner().files.get_mut(file).filter(|known| known.read == number) {
            known.have = have;
        }
    }

    /// Once the font is another one, or the window comes to the front, looks which files are others than those read.
    fn compare(&self, ui: &Ui, cx: &Cx<'_>) {
        let Some((font, revision)) = cx.doc().map(|doc| (doc.id, doc.revision)) else { return };
        let (down, came) =
            ui.input(|input| (input.pointer.any_down(), input.events.iter().any(|event| matches!(event, egui::Event::WindowFocused(true)))));
        {
            let mut inner = self.inner();
            if (inner.compared.get(&font) == Some(&revision) && !came) || down {
                return;
            }
            inner.compared.insert(font, revision);
            if inner.files.is_empty() {
                return;
            }
        }
        let (scans, ctx) = (self.clone(), ui.ctx().clone());
        cx.work(move |session, _, _| {
            let font = session.active().map(|doc| doc.id)?;
            let assets = session.assets();
            let known = scans.inner().states.clone();
            for (file, state) in known.into_iter().filter(|(file, _)| file.font == font) {
                if State::of(assets.as_ref(), &assets.on_layer(&file.master, &file.path)).same(&state) {
                    continue;
                }
                let mut inner = scans.inner();
                inner.states.remove(&file);
                inner.files.remove(&file);
                redraw(&ctx);
            }
            None
        });
    }

    /// The last picture of `slot`.
    pub fn last(&self, ctx: &Context, slot: Slot) -> Option<Shown> {
        let mut guard = self.inner();
        let inner = &mut *guard;
        let kept = inner.slots.get_mut(&slot.id)?;
        kept.seen.mark(ctx, &mut inner.order);
        kept.shown.clone()
    }

    /// The part of `page` that `look` shows in `needs`, in pixels of the scan, each pixel of the picture `by` of those wide. `room` is
    /// calculated along, so that the page can be moved a little. Gives the last picture of the slot until that is done.
    pub fn part(&self, ctx: &Context, slot: Slot, page: &Arc<Page>, look: &Look, (needs, room): (Rect, Rect), by: f64) -> Option<Shown> {
        let most = ctx.input(|input| input.max_texture_side).max(1) as f64;
        let by = by
            .max((room.area() / MOST_FINE).sqrt().clamp(FINEST, 1.0))
            .max(room.width() / most)
            .max(room.height() / most)
            .max((room.area() / MOST_PIXELS).sqrt());
        let serves = |wish: &Wish| wish.serves(page, look, needs, by);
        let mut guard = self.inner();
        let inner = &mut *guard;
        let kept = inner.slots.entry(slot.id).or_default();
        kept.seen.mark(ctx, &mut inner.order);
        let shown = kept.shown.clone();
        let done = kept.done.as_ref().is_some_and(serves);
        let begun = inner.running.as_ref().is_some_and(|(id, wish)| *id == slot.id && serves(wish));
        if done || begun {
            inner.waiting.retain(|(one, _)| one.id != slot.id);
            return shown;
        }
        if inner.waiting.iter().any(|(one, wish)| one.id == slot.id && serves(wish)) {
            return shown;
        }
        inner.waiting.retain(|(one, _)| one.id != slot.id);
        let side = |length: f64| (length / by).ceil().clamp(1.0, most) as u32;
        let size = (side(room.width()), side(room.height()));
        // Every pixel is as high as wide.
        let area = Rect::new(room.x0, room.y0, room.x0 + f64::from(size.0) * by, room.y0 + f64::from(size.1) * by);
        inner.waiting.push((slot, Wish { page: Arc::clone(page), look: look.clone(), area, size }));
        if !std::mem::replace(&mut inner.works, true) {
            drop(guard);
            let (scans, ctx) = (self.clone(), ctx.clone());
            if let Err(e) = std::thread::Builder::new().name("scan".to_owned()).spawn(move || scans.calculate(&ctx)) {
                log::error!("a scan can't be calculated: {e}");
                self.inner().works = false;
            }
        }
        shown
    }

    /// Calculates what waits until nothing does.
    fn calculate(&self, ctx: &Context) {
        loop {
            let (slot, wish) = {
                let mut inner = self.inner();
                let first = (0..inner.waiting.len()).min_by_key(|at| inner.waiting.get(*at).map(|(slot, _)| slot.rank));
                let Some(first) = first else {
                    inner.works = false;
                    return;
                };
                let (slot, wish) = inner.waiting.remove(first);
                inner.running = Some((slot.id, wish.clone()));
                (slot, wish)
            };
            let begun = std::time::Instant::now();
            let shown = catch_panic(|| calculated(ctx, &wish)).ok().flatten();
            log::debug!("a part of a scan, {} × {}: {:.1} ms", wish.size.0, wish.size.1, begun.elapsed().as_secs_f64() * 1e3);
            let mut inner = self.inner();
            inner.running = None;
            if let Some(kept) = inner.slots.get_mut(&slot.id) {
                // Four bytes a pixel.
                kept.bytes = u64::from(wish.size.0) * u64::from(wish.size.1) * 4;
                (kept.done, kept.shown) = (Some(wish), shown);
            }
            drop(inner);
            redraw(ctx);
        }
    }
}

impl Inner {
    /// Drops what no window shows, longest unseen first: pages over [`MOST_BYTES`], and parts over [`MOST_SHOWN`].
    fn tidy(&mut self, ctx: &Context) {
        let now = Some((ctx.viewport_id(), ctx.cumulative_frame_nr()));
        if std::mem::replace(&mut self.tidied, now) == now {
            return;
        }
        let bytes = |have: &Have| match have {
            Have::Ready(page) => page.opened.as_ref().map_or(0, |opened| opened.scan.bytes()),
            _ => 0,
        };
        let mut all: usize = self.files.values().map(|known| bytes(&known.have)).sum();
        while all > MOST_BYTES || self.files.len() > MOST_FILES {
            let old = self.files.iter().filter(|(_, known)| known.seen.is_over(ctx) && !matches!(known.have, Have::Reading));
            let Some(oldest) = old.min_by_key(|(_, known)| known.seen.order).map(|(file, _)| file.clone()) else { break };
            self.states.remove(&oldest);
            all = all.saturating_sub(self.files.remove(&oldest).map_or(0, |known| bytes(&known.have)));
        }
        let mut unseen: Vec<(u64, Id, u64)> =
            self.slots.iter().filter(|(_, kept)| kept.seen.is_over(ctx)).map(|(id, kept)| (kept.seen.order, *id, kept.bytes)).collect();
        unseen.sort_unstable_by_key(|(order, ..)| std::cmp::Reverse(*order));
        let mut held = 0_u64;
        for (_, id, bytes) in unseen {
            held = held.saturating_add(bytes);
            // One without a picture was never calculated, and nobody waits for it any more.
            if bytes == 0 || held > MOST_SHOWN {
                self.slots.remove(&id);
            }
        }
        self.waiting.retain(|(slot, _)| self.slots.contains_key(&slot.id));
        // What was calculated holds on to its page no longer than the page is kept.
        let pages: Vec<u64> =
            self.files.values().filter_map(|known| if let Have::Ready(page) = &known.have { Some(page.number) } else { None }).collect();
        for kept in self.slots.values_mut().filter(|kept| kept.done.as_ref().is_some_and(|done| !pages.contains(&done.page.number))) {
            kept.done = None;
        }
    }
}

/// Asks for a frame of every window: egui would ask for one of the window that is being drawn, whichever that is, when it is told
/// from another thread.
fn redraw(ctx: &Context) {
    ctx.request_repaint_of(ViewportId::ROOT);
}

fn read(number: u64, ctx: &Context, assets: &dyn AssetStore, (name, page): (&str, u32), side: u32) -> Have {
    let Ok(bytes) = assets.read(name) else { return Have::Nothing };
    let Ok(info) = imagery::sniff(&bytes) else { return Have::Nothing };
    if info.format != ImageFormat::Pdf && !info.format.decodable() {
        return Have::Other(info.format);
    }
    let opened = match opened(&bytes, page) {
        Ok(opened) => Some(opened),
        Err(Unread::TooLarge(_)) => None,
        Err(Unread::Unreadable(_)) => return Have::Nothing,
    };
    let whole = opened.as_ref().is_none_or(|opened| opened.clear).then(|| match decoded(assets, name, side) {
        Found::Pixels(image, size) => {
            let pixels = ColorImage::from_rgba_unmultiplied([image.width as usize, image.height as usize], &image.pixels);
            Some((ctx.load_texture("whole scan", pixels, TextureOptions::LINEAR), size))
        }
        Found::Other(_) | Found::Nothing => None,
    });
    let whole = whole.flatten();
    if opened.is_none() && whole.is_none() {
        return Have::Nothing;
    }
    Have::Ready(Arc::new(Page { number, opened, whole }))
}

fn calculated(ctx: &Context, wish: &Wish) -> Option<Shown> {
    let opened = wish.page.opened.as_ref()?;
    let part = wish.look.shown(&opened.scan, wish.area, wish.size).map_err(|e| log::warn!("a part of a scan: {e}")).ok()?;
    let pixels = ColorImage::from_rgba_unmultiplied([part.width as usize, part.height as usize], &part.pixels);
    let high = f64::from(opened.scan.size().1);
    let (area, unit) = (part.area, opened.unit);
    let place = Affine::new([area.width() * unit, 0.0, 0.0, -area.height() * unit, area.x0 * unit, (high - area.y0) * unit]);
    Some(Shown { texture: ctx.load_texture("part of a scan", pixels, TextureOptions::LINEAR), place })
}
