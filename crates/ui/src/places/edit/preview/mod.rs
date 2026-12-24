//! The panel Preview: the text at hand small, while one draws, spaces or kerns it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`page`] | the text laid out for the width of the panel |
//! | [`fit`] | letters fitted to pixels by their hinting |
//! | [`picture`] | the page as pixels: turned, inverted, blurred |
//!
//! It shows the text of the held letter with its features and weights, or words of its own, in a weight and a size chosen
//! here. The picture is kept as a texture until what it shows changes.

mod fit;
mod page;
mod picture;

use std::rc::Rc;

use craft::ui::contract::Entry;
use craft::ui::primitives::TextureCache;
use craft::ui::runtime::env::Env;
use egui::{Align, Color32, ColorImage, Layout, Rect, Role, Sense, TextureOptions, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use serde_json::{Value, json};

use self::fit::Fit;
use self::page::{Of, Page, UNIT};
use self::picture::Sheet;
use super::texts::{At, Spot, Text};
use super::{Canvas, Edit, EditWords};
use crate::places::kit::{self, Icon};
use crate::places::shared::doc::MAX_TEXT;
use crate::places::tokens::{AS_IT_IS, Look, gap, size};
use crate::places::{PlaceCx, inset};

craft::ui::words! {
    /// The words of the panel Preview.
    pub struct PreviewWords {
        turned: "glyphcraftEditPreview.turned" = "Upside down";
        inverted: "glyphcraftEditPreview.inverted" = "Inverted";
        blurred: "glyphcraftEditPreview.blurred" = "Blurred";
        pixels: "glyphcraftEditPreview.pixels" = "As pixels";
        zoom: "glyphcraftEditPreview.zoom" = "Pixel zoom";
        style: "glyphcraftEditPreview.style" = "Preview style";
        /// The style that is the one of the text on the canvas.
        same_style: "glyphcraftEditPreview.sameStyle" = "As on canvas";
        size: "glyphcraftEditPreview.size" = "Preview size";
        slider: "glyphcraftEditPreview.slider" = "Smaller or larger";
        /// What the preview shows: the text of the canvas, or one typed here.
        canvas: "glyphcraftEditPreview.canvas" = "Canvas";
        own: "glyphcraftEditPreview.own" = "Own";
        own_tip: "glyphcraftEditPreview.ownTip" = "Own text";
        words: "glyphcraftEditPreview.words" = "Words to preview";
        /// The picture itself.
        picture: "glyphcraftEditPreview.picture" = "Text preview";
    }
}

/// The sizes in points or pixels per em.
const SIZES: std::ops::RangeInclusive<f32> = 8.0..=400.0;
/// How many points a pixel can be wide.
const ZOOMS: [u8; 4] = [1, 2, 4, 8];
/// The widths of the controls.
const TRACK: f32 = 56.0;
const NUMBER: f32 = 48.0;
const STYLE: f32 = 132.0;
const ZOOM: f32 = 60.0;
/// How far a text is blurred, in parts of its size, and in points at least.
const BLUR: f32 = 0.08;
const BLUR_LEAST: f32 = 1.5;
/// The pixels a blur reaches over in the picture: a blurred picture needs no finer ones.
const BLUR_PIXELS: f32 = 4.0;
/// Most pixels of a picture on a side.
const MAX_SIDE: f32 = 8192.0;

/// What the panel remembers.
pub struct Preview {
    /// It shows [`Preview::words`] in the place of the text at hand.
    own: bool,
    words: String,
    /// Counts the changes of the words.
    wrote: u64,
    /// The weight; `None`: those of the text.
    at: Option<At>,
    size: f32,
    turned: bool,
    inverted: bool,
    blurred: bool,
    pixels: bool,
    zoom: u8,
    page: Page,
    fit: Fit,
    /// The letter the page was moved to last.
    held: Option<Spot>,
}

impl Default for Preview {
    fn default() -> Self {
        Preview {
            own: false,
            words: String::new(),
            wrote: 0,
            at: None,
            size: 24.0,
            turned: false,
            inverted: false,
            blurred: false,
            pixels: false,
            zoom: 2,
            page: Page::default(),
            fit: Fit::default(),
            held: None,
        }
    }
}

/// The panel.
pub fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let Edit { preview, canvas, .. } = edit;
    preview.controls(ui, cx);
    preview.paper(ui, canvas, cx);
}

impl Preview {
    pub fn save(&self) -> Value {
        json!({
            "own": self.own, "size": self.size,
            "turned": self.turned, "inverted": self.inverted, "blurred": self.blurred, "pixels": self.pixels, "zoom": self.zoom,
        })
    }

    /// Takes what [`Preview::save`] gave. The value is untrusted.
    pub fn restore(&mut self, state: &Value) {
        let on = |key: &str| state.get(key).and_then(Value::as_bool).unwrap_or(false);
        (self.own, self.turned, self.inverted) = (on("own"), on("turned"), on("inverted"));
        (self.blurred, self.pixels) = (on("blurred"), on("pixels"));
        if let Some(size) = state.get("size").and_then(Value::as_f64) {
            self.resize(size as f32);
        }
        let zoom = state.get("zoom").and_then(Value::as_u64);
        self.zoom = ZOOMS.into_iter().find(|z| Some(u64::from(*z)) == zoom).unwrap_or(2);
    }

    /// The words of its own, and the weight, which is one of a font.
    pub fn work(&self) -> [(&'static str, Value); 2] {
        [("edit.preview", json!(self.words)), ("edit.previewWeight", json!(self.at.as_ref().map(At::write)))]
    }

    pub fn take_words(&mut self, words: &Value) {
        if let Some(words) = words.as_str() {
            self.words = words.chars().take(MAX_TEXT).collect();
            self.wrote += 1;
        }
    }

    pub fn take_weight(&mut self, weight: &Value) {
        self.at = At::read(weight);
    }

    /// Sizes are whole, as pixels are.
    fn resize(&mut self, size: f32) {
        if size.is_finite() {
            self.size = size.round().clamp(*SIZES.start(), *SIZES.end());
        }
    }

    fn controls(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<PreviewWords>();
        inset(ui, gap::S, |ui| {
            ui.add_space(gap::XS);
            // As many beside each other as fit.
            let area = Rect::from_min_max(ui.cursor().min, pos2(ui.max_rect().right(), f32::INFINITY));
            let flow = Layout::left_to_right(Align::Min).with_main_wrap(true);
            let mut row = ui.new_child(UiBuilder::new().max_rect(area).layout(flow).id_salt("preview controls"));
            row.spacing_mut().item_spacing = vec2(gap::XS, gap::XS);
            self.switches(&mut row, &words);
            self.style(&mut row, &words, cx);
            self.sizes(&mut row, &words, cx);
            let source = [(false, words.canvas.as_str(), ""), (true, words.own.as_str(), words.own_tip.as_str())];
            if let Some(own) = kit::segments(&mut row, self.own, &source) {
                self.own = own;
            }
            let used = row.min_rect().height();
            ui.allocate_space(vec2(ui.available_width(), used));
            if self.own {
                ui.add_space(gap::XS);
                let rect = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
                let typed = kit::typed(ui, rect, cx.slot.with("preview words"), words.words.as_str(), &self.words, words.words.as_str(), false);
                if let Some(entered) = typed.entered {
                    self.words = entered.chars().take(MAX_TEXT).collect();
                    self.wrote += 1;
                }
            }
            ui.add_space(gap::XS);
        });
    }

    fn switches(&mut self, ui: &mut Ui, words: &PreviewWords) {
        let switches = [
            (Icon::Turn, words.turned.as_str(), &mut self.turned),
            (Icon::Dark, words.inverted.as_str(), &mut self.inverted),
            (Icon::Blur, words.blurred.as_str(), &mut self.blurred),
            (Icon::Pixels, words.pixels.as_str(), &mut self.pixels),
        ];
        for (icon, name, on) in switches {
            if kit::icon_button(ui, icon, name, "", Some(*on), true).clicked() {
                *on = !*on;
            }
        }
    }

    /// The weight, where the font has several.
    fn style(&mut self, ui: &mut Ui, words: &PreviewWords, cx: &PlaceCx<'_>) {
        let weights = &cx.view.doc.weights;
        if weights.len() < 2 {
            return;
        }
        // 0 is the style of the text, the weights follow.
        let own = weights.iter().enumerate().map(|(i, weight)| Entry::new(i + 1, weight.name.clone()));
        let choices: Vec<Entry<usize>> = std::iter::once(Entry::new(0, words.same_style.as_str().to_string())).chain(own).collect();
        let now = self.at.as_ref().and_then(|at| at.find(weights)).map_or(0, |at| at + 1);
        if let Some(picked) = kit::pick(ui, words.style.as_str(), &now, &choices, STYLE) {
            self.at = picked.checked_sub(1).and_then(|at| weights.get(at)).map(At::of);
        }
    }

    fn sizes(&mut self, ui: &mut Ui, words: &PreviewWords, cx: &mut PlaceCx<'_>) {
        let mut at = self.size.log2();
        if kit::size_slider(ui, words.slider.as_str(), &mut at, SIZES.start().log2()..=SIZES.end().log2(), TRACK) {
            self.resize(at.exp2());
        }
        let rect = ui.allocate_space(vec2(NUMBER, size::control())).1;
        let typed = kit::typed_number(ui, rect, cx.slot.with("preview size"), words.size.as_str(), &self.size.to_string(), "", false);
        if let Some(entered) = typed.entered {
            match entered.trim().parse::<f32>().ok().filter(|v| v.is_finite()) {
                Some(size) => self.resize(size),
                None => cx.say(Env::of(ui).words::<EditWords>().no_number.as_str()),
            }
        }
        if self.pixels {
            let choices = ZOOMS.map(|zoom| Entry::new(zoom, format!("{zoom}\u{d7}")));
            if let Some(zoom) = kit::pick(ui, words.zoom.as_str(), &self.zoom, &choices, ZOOM) {
                self.zoom = zoom;
            }
        }
    }

    /// The text to show, at the size pages are laid out at.
    fn text(&self, canvas: &Canvas, cx: &PlaceCx<'_>) -> Option<Text> {
        let doc = &cx.view.doc;
        let now = canvas.text();
        let mut text = if self.own {
            let at = now.map(|now| now.at.clone()).unwrap_or_default();
            let mut text = Text::new(doc.items(&self.words, MAX_TEXT), at, UNIT);
            if let Some(now) = now {
                (text.features, text.language, text.black) = (now.features.clone(), now.language.clone(), now.black);
            }
            text
        } else {
            now?.clone()
        };
        text.size = UNIT;
        if let Some(at) = self.at.as_ref().filter(|at| at.find(&doc.weights).is_some()) {
            text.at = at.clone();
            for own in text.own.values_mut() {
                own.at = None;
            }
        }
        Some(text)
    }

    /// The text in the room that is left, which scrolls where it is longer.
    fn paper(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let (ink, paper) = if self.inverted { (look.paper, look.ink) } else { (look.ink, look.paper) };
        let room = ui.available_rect_before_wrap();
        if !room.is_positive() {
            return;
        }
        ui.painter().rect_filled(room, 0.0, paper);
        // A pixel of the preview is some whole pixels of the screen wide.
        let screen = ui.pixels_per_point();
        let blur = if self.blurred { (self.size * BLUR).max(BLUR_LEAST) } else { 0.0 };
        let (grid, points) = if self.pixels {
            let side = (f32::from(self.zoom) * screen).round().max(1.0) / screen;
            (1.0 / side, self.size * side)
        } else if self.blurred {
            (screen.min(BLUR_PIXELS / blur), self.size)
        } else {
            (screen, self.size)
        };
        if !(grid.is_finite() && grid > 0.0 && points.is_finite()) {
            return;
        }

        let id = canvas.text().map(|text| text.id);
        let of = Of { texts: canvas.stack.revision, text: id, own: self.own.then_some(self.wrote), at: self.at.clone() };
        let doc = Rc::clone(&cx.view.doc);
        if !self.page.is_of(&of, &doc) {
            let text = self.text(canvas, cx);
            self.page.take(of, text, &doc);
        }
        let units = f64::from(points) / cx.view.em();
        self.page.lay(f64::from((room.width() - 2.0 * gap::S).max(1.0)) / units, cx);
        if self.pixels {
            self.fit.follow(self.page.turn, &self.page.laid, ui.ctx(), cx);
        }

        // Pages are laid out at another size than they show.
        let zoom = f64::from(points / UNIT);
        let lines = &self.page.laid.lines;
        let top = lines.first().map_or(0.0, |line| line.top);
        let down = |y: f64| gap::S + ((y - top) * zoom) as f32;
        let high = lines.last().map_or(0.0, |line| down(line.bottom) + gap::S);
        // The page follows the held letter.
        let held = canvas.held_spot().filter(|spot| !self.own && Some(spot.text) == id);
        let mut target = None;
        if held != self.held {
            self.held = held;
            let item = held.map(|spot| self.page.moved(spot.item));
            let line = item.and_then(|item| lines.iter().find(|line| line.items.contains(&item)));
            target = line.map(|line| (down(line.top), down(line.bottom)));
        }
        kit::bare_scroll(ui);
        egui::ScrollArea::vertical().id_salt("edit preview").auto_shrink([false, false]).show_viewport(ui, |ui, seen| {
            let origin = ui.max_rect().min;
            ui.set_height(high);
            if let Some((from, to)) = target.filter(|(from, to)| *from < seen.top() || *to > seen.bottom()) {
                let rect = Rect::from_min_max(origin + vec2(0.0, from), origin + vec2(1.0, to));
                ui.scroll_to_rect_animation(rect, None, egui::style::ScrollAnimation::none());
            }
            let at = Rect::from_min_size(origin + seen.min.to_vec2(), seen.size()).intersect(room);
            self.picture(ui, at, Shown { from: seen.top(), grid, points, blur, ink, paper }, canvas, cx);
        });
    }

    /// Puts the picture of what shows into `room`.
    fn picture(&self, ui: &mut Ui, room: Rect, shown: Shown, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<PreviewWords>();
        let response = ui.interact(room, ui.scope_id().with("picture"), Sense::hover());
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Image, true, words.picture.as_str());
            let weight = self.page.weight().map(|weight| weight.name.as_str()).unwrap_or_default();
            info.current_text_value = Some(format!("{} · {weight} · {}", self.page.words(), self.size));
            info
        });
        let Shown { from, grid, points, blur, ink, paper } = shown;
        let screen = ui.pixels_per_point();
        let corner = pos2((room.left() * screen).round() / screen, (room.top() * screen).round() / screen);
        let side = |points: f32| (points * grid).floor().clamp(1.0, MAX_SIDE);
        let (wide, high) = (side(room.width()), side(room.height()));
        let (em, from, edge) = (points * grid, (from * grid).round(), (gap::S * grid).round());

        let look = Look::of(ui);
        let palette = canvas.layers.color.here(cx, look).map(|here| here.scheme.shown);
        let key = (
            ("glyphcraftEditPreview", self.page.turn, self.pixels.then_some(self.fit.turn), palette),
            [wide, high, em, from, edge, blur, grid].map(f32::to_bits),
            (self.turned, self.pixels, look.dark),
            [ink, paper, look.ink].map(|color| color.to_array()),
        );
        let image = || {
            canvas.layers.color.begin(look, cx);
            let assets = cx.old_window().session.assets();
            let sheet = Sheet {
                laid: &self.page.laid,
                fit: self.pixels.then_some(&self.fit),
                size: [wide as u32, high as u32],
                em: f64::from(em),
                from: f64::from(from),
                edge: f64::from(edge),
                ink,
                paper,
                turned: self.turned,
                blur: f64::from(blur * grid),
            };
            let black = self.page.black();
            let drawn = sheet.draw(|line, letter| {
                let weight = line.view.weight().filter(|_| !black)?;
                let master = weight.drawn.as_deref()?;
                canvas.layers.color.art().letter(&letter.name, master, assets.as_ref());
                canvas.layers.color.letters(weight)?.art(&letter.name).cloned()
            });
            drawn.unwrap_or_else(|| ColorImage::filled([1, 1], paper))
        };
        let smooth = if self.pixels { TextureOptions::NEAREST } else { TextureOptions::LINEAR };
        let texture = TextureCache::texture_with(ui.ctx(), key, smooth, image);
        let rect = Rect::from_min_size(corner, vec2(wide / grid, high / grid));
        ui.painter().image(texture, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), AS_IT_IS);
    }
}

/// What of the page shows, and how.
#[derive(Clone, Copy)]
struct Shown {
    /// The upper end of what shows of the page, in points.
    from: f32,
    /// Pixels of the picture per point.
    grid: f32,
    /// Points per em.
    points: f32,
    /// In points.
    blur: f32,
    ink: Color32,
    paper: Color32,
}

#[cfg(test)]
mod tests;
