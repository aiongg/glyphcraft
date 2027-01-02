//! The right of the window Proof: all pages below each other. Only those in view are drawn, on a thread beside the window,
//! and the pictures drawn last are kept.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use egui::{
    Align, Align2, Color32, ColorImage, CursorIcon, FontId, Key, Layout, Modifiers, Rect, ScrollArea, Sense, TextureHandle, TextureOptions, Ui,
    UiBuilder, pos2, vec2,
};
use glyphcraft_kit::{Look, Value, Way, fill, size, told};

use super::Made;

/// The most pixels of the picture of a page.
const PIXELS: u64 = 1 << 23;
/// The most pixels of all pictures that are kept.
const KEPT_PIXELS: usize = 1 << 25;
/// The least and the most the pages are shown at, against the whole page, and one step of ⌘+ and ⌘−.
const ZOOM: (f32, f32) = (0.5, 12.0);
const STEP: f32 = 1.25;
/// The fewest pictures kept.
const KEPT: usize = 8;
/// Above the first page, between two, and at the sides.
const TOP: f32 = 18.0;
const BETWEEN: f32 = 16.0;
const SIDE: f32 = 18.0;

/// Which picture: of which pages, which page, how many pixels wide.
type PageKey = (u64, usize, u32);

struct Kept {
    key: PageKey,
    texture: Result<TextureHandle, String>,
    used: u64,
}

#[derive(Default)]
pub struct Pages {
    /// How much larger than the whole page it is shown; 0 before the first frame, which counts as 1.
    zoom: f32,
    /// Where the scrolled view stands, and the sheet it is of.
    at: egui::Vec2,
    of: usize,
    kept: Vec<Kept>,
    drawing: RefCell<Option<(PageKey, Receiver<Result<ColorImage, String>>)>>,
    frame: u64,
}

impl Pages {
    /// The pages of `made`, paler while they are older than what is wanted; `why` says why there are none.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, sheet: usize, made: Option<&Made>, stale: bool, why: &str) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.shade);
        self.arrive(ui);
        self.frame = self.frame.wrapping_add(1);
        let Some(made) = made.filter(|made| made.pages > 0) else {
            if !why.is_empty() {
                let wide = (rect.width() - 2.0 * SIDE).max(1.0);
                let mut job = egui::text::LayoutJob::simple(told(why), FontId::proportional(size::WORDS), look.quiet, wide);
                job.halign = Align::Center;
                let galley = ui.painter().layout_job(job);
                ui.painter().galley(pos2(rect.center().x, rect.center().y - galley.size().y / 2.0), galley, look.quiet);
            }
            return;
        };
        let number =
            |at: usize, or: f64| made.asked.pointer(&format!("/pageSize/{at}")).and_then(Value::as_f64).filter(|side| *side >= 1.0).unwrap_or(or);
        let (wide, high) = (number(0, 612.0) as f32, number(1, 792.0) as f32);
        // A page and the top of the next are seen, and no page is larger than on paper.
        let scale = ((rect.width() - 2.0 * SIDE) / wide).min((rect.height() - 65.0) / high).clamp(0.05, 1.0);
        let count = made.pages;
        if std::mem::replace(&mut self.of, sheet) != sheet {
            (self.zoom, self.at) = (1.0, egui::Vec2::ZERO);
        }
        let held = vec2(wide * scale, high * scale);
        let moved = self.gestures(ui, rect, held, count);
        let page = held * self.zoom;
        let step = page.y + BETWEEN;
        // Wider than the view: the pages can be moved sideways too.
        let across = (page.x + 2.0 * SIDE).max(rect.width());
        let ppp = ui.ctx().pixels_per_point();
        let pixels = (page.x * ppp).round().clamp(1.0, 4096.0) as u32;
        let density = f64::from(pixels) / f64::from(wide);
        let mut in_view = 0;
        let mut missing = None;
        // A page that is wider than the view grows to the right, where the scroll area counts it.
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("scroll").layout(Layout::top_down(Align::Min)));
        // Letters are judged on these pages: no edge of them fades into the ground.
        child.spacing_mut().scroll.fade.strength = 0.0;
        let mut scroll = ScrollArea::both().id_salt(("proof pages", sheet)).auto_shrink(false).max_height(rect.height());
        if let Some(to) = moved {
            scroll = scroll.scroll_offset(to);
        }
        scroll.show_viewport(&mut child, |ui, seen| {
            self.at = seen.min.to_vec2();
            ui.set_width(across);
            ui.set_height(TOP + count as f32 * step);
            let all = ui.max_rect();
            let first = (((seen.min.y - TOP) / step).floor().max(0.0) as usize).min(count - 1);
            let last = (((seen.max.y - TOP) / step).floor().max(0.0) as usize).min(count - 1);
            in_view = (((seen.center().y - TOP) / step).floor().max(0.0) as usize).min(count - 1);
            for at in first..=last {
                let corner = pos2(all.left() + (across - page.x) / 2.0, all.top() + TOP + at as f32 * step);
                let place = Rect::from_min_size(corner, page);
                let response = ui.interact(place, ui.scope_id().with(("page", at)), Sense::hover());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, fill!("Page {number}", number = at + 1).shown()));
                let shadow = egui::epaint::Shadow { offset: [0, 1], blur: 5, spread: 0, color: Color32::from_black_alpha(50) };
                ui.painter().add(shadow.as_shape(place, 0.0));
                // Paper is white in every appearance.
                ui.painter().rect_filled(place, 0.0, Color32::WHITE);
                let key = (made.version, at, pixels);
                if !self.kept.iter().any(|kept| kept.key == key) {
                    missing.get_or_insert(key);
                }
                // Until it is drawn: the page at another size, or as it was before.
                let best =
                    self.kept.iter_mut().filter(|kept| kept.key.1 == at).max_by_key(|kept| (kept.key == key, kept.key.0 == made.version, kept.key.0));
                if let Some(kept) = best {
                    kept.used = self.frame;
                    match &kept.texture {
                        Ok(texture) => {
                            ui.painter().image(texture.id(), place, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        Err(why) => {
                            let font = FontId::proportional(size::WORDS);
                            ui.painter().text(place.center(), Align2::CENTER_CENTER, told(why), font, Color32::DARK_GRAY);
                        }
                    }
                }
                if stale {
                    ui.painter().rect_filled(place, 0.0, Color32::from_white_alpha(110));
                }
            }
        });
        if let Some(key) = missing {
            self.draw(ui, key, Arc::clone(&made.pdf), density);
        }
        let words = format!("{} / {count}", in_view + 1);
        let galley = ui.painter().layout_no_wrap(words, FontId::proportional(13.0), Color32::WHITE);
        let size = galley.size() + vec2(18.0, 6.0);
        let badge = Way::of(rect).rect(Rect::from_min_size(rect.right_bottom() - vec2(18.0, 14.0) - size, size));
        ui.painter().rect_filled(badge, glyphcraft_kit::size::RADIUS, Color32::from_rgb(0x3b, 0x40, 0x46));
        ui.painter().galley(badge.min + vec2(9.0, 3.0), galley, Color32::WHITE);
    }

    /// Pinch, ⌘ and the wheel, ⌘+, ⌘− and ⌘0 size the pages; Space and a drag move them. Gives where the view goes to,
    /// if it was moved here. `held` is a page at its size on the whole.
    fn gestures(&mut self, ui: &mut Ui, rect: Rect, held: egui::Vec2, count: usize) -> Option<egui::Vec2> {
        if self.zoom <= 0.0 {
            self.zoom = 1.0;
        }
        let over = ui.input(|input| input.pointer.hover_pos()).filter(|at| rect.contains(*at) && ui.rect_contains_pointer(rect));
        let typing = ui.ctx().egui_wants_keyboard_input();
        let (mut factor, whole) = ui.input_mut(|input| {
            let mut factor = 1.0;
            if input.consume_key(Modifiers::COMMAND, Key::Plus) || input.consume_key(Modifiers::COMMAND, Key::Equals) {
                factor = STEP;
            }
            if input.consume_key(Modifiers::COMMAND, Key::Minus) {
                factor = 1.0 / STEP;
            }
            (factor, input.consume_key(Modifiers::COMMAND, Key::Num0))
        });
        if whole {
            // The page in view stays in view.
            let page = ((self.at.y + rect.height() / 2.0 - TOP) / (held.y * self.zoom + BETWEEN)).floor().clamp(0.0, count as f32 - 1.0);
            self.zoom = 1.0;
            return Some(vec2(0.0, page * (held.y + BETWEEN)));
        }
        if over.is_some() {
            factor *= ui.input(|input| input.zoom_delta());
        }
        let space = !typing && ui.input(|input| input.key_down(Key::Space));
        let mut to = None;
        if space && over.is_some() {
            let down = ui.input(|input| input.pointer.primary_down());
            ui.ctx().set_cursor_icon(if down { CursorIcon::Grabbing } else { CursorIcon::Grab });
            if down {
                to = Some((self.at - ui.input(|input| input.pointer.delta())).max(egui::Vec2::ZERO));
            }
        }
        let zoom = (self.zoom * factor).clamp(ZOOM.0, ZOOM.1);
        if factor.is_finite() && zoom != self.zoom {
            // What is under the pointer, or else in the middle, stays there.
            let from = over.unwrap_or(rect.center()) - rect.min;
            let (old, new) = (held * self.zoom, held * zoom);
            let left = |page: egui::Vec2| ((page.x + 2.0 * SIDE).max(rect.width()) - page.x) / 2.0;
            let x = (self.at.x + from.x - left(old)) / old.x.max(1.0);
            // The page under it, and how far down that page: the gaps don't grow.
            let y = (self.at.y + from.y - TOP).max(0.0) / (old.y + BETWEEN);
            let down = y.floor() * (new.y + BETWEEN) + y.fract() * (old.y + BETWEEN) * (new.y / old.y.max(1.0));
            to = Some(vec2(left(new) + x * new.x - from.x, TOP + down - from.y).max(egui::Vec2::ZERO));
            self.zoom = zoom;
        }
        to
    }

    /// Starts drawing a page, unless one is being drawn.
    fn draw(&mut self, ui: &Ui, key: PageKey, pdf: Arc<Vec<u8>>, density: f64) {
        let mut drawing = self.drawing.borrow_mut();
        if drawing.is_some() {
            return;
        }
        let (send, receive) = channel();
        *drawing = Some((key, receive));
        let (ctx, asking) = (ui.ctx().clone(), ui.ctx().viewport_id());
        let work = move || {
            let _ = send.send(picture(&pdf, key.1, density));
            ctx.request_repaint_of(asking);
        };
        // The browser has no threads.
        if cfg!(target_arch = "wasm32") {
            work();
        } else {
            // Without a thread the sender is gone with the work, and the page says that it cannot be shown.
            let _ = std::thread::Builder::new().name("proof page".to_owned()).spawn(work);
        }
    }

    /// Takes over the page that was drawn.
    fn arrive(&mut self, ui: &Ui) {
        let mut drawing = self.drawing.borrow_mut();
        let Some((key, receive)) = drawing.as_ref() else { return };
        let key = *key;
        let image = match receive.try_recv() {
            Ok(image) => image,
            Err(TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("The page cannot be shown.".to_owned()),
        };
        *drawing = None;
        let texture = image.map(|image| ui.ctx().load_texture("proof", image, TextureOptions::LINEAR));
        self.kept.retain(|kept| kept.key != key);
        let large = |kept: &Kept| kept.texture.as_ref().map_or(0, |texture| texture.size().iter().product());
        while self.kept.len() >= KEPT || self.kept.len() > 1 && self.kept.iter().map(large).sum::<usize>() > KEPT_PIXELS {
            let Some(at) = (0..self.kept.len()).min_by_key(|at| self.kept.get(*at).map_or(0, |kept| kept.used)) else { break };
            self.kept.swap_remove(at);
        }
        self.kept.push(Kept { key, texture, used: self.frame });
        ui.ctx().request_repaint();
    }
}

fn picture(pdf: &[u8], page: usize, density: f64) -> Result<ColorImage, String> {
    let drawn = glyphcraft_io_pdf::render_pdf_page(pdf, page, density, PIXELS).map_err(|e| format!("The page cannot be shown: {e}"))?;
    let side = [drawn.image.width as usize, drawn.image.height as usize];
    if side.iter().product::<usize>().checked_mul(4) != Some(drawn.image.pixels.len()) {
        return Err("The page cannot be shown: its picture is incomplete.".to_owned());
    }
    Ok(ColorImage::from_rgba_unmultiplied(side, &drawn.image.pixels))
}
