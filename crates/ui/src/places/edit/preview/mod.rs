//! The panel Preview: the text at hand small, while one draws, spaces or kerns it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`page`] | the text laid out for the width of the panel |
//! | [`fit`] | letters fitted to pixels by their hinting |
//! | [`picture`] | the page as pixels: turned, inverted, blurred |
//!
//! It shows the line one works in, all lines of the canvas or the texts of the person, in the styles and at the size chosen
//! here. The picture is kept as a texture until what it shows changes.

mod fit;
mod page;
mod picture;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use craft::host::PickRequest;
use craft::ui::primitives::TextureCache;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Color32, ColorImage, Rect, Role, Sense, TextureOptions, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_imagery::{Rgba8, to_png};
use glyphcraft_model::Font;
use glyphcraft_textlayout::Item;
use serde_json::{Value, json};

use self::fit::Fit;
use self::page::{Of, Page, UNIT};
use self::picture::Sheet;
use super::texts::{MAX_LETTERS, Own, Spot, Text, read_at, reader, write_at};
use super::{Canvas, Edit, refused};
use crate::control::OWN;
use crate::places::PlaceCx;
use crate::places::kit::panel::{Choice, IconButton, List, MenuRow, Number};
use crate::places::kit::{self, Icon, Way};
use crate::places::shared::doc::{Doc, MAX_TEXT};
use crate::places::shared::stand::Stand;
use crate::places::shared::turned;
use crate::places::shared::weights::nearest_along;
use crate::places::tokens::{AS_IT_IS, Look, gap, part, size};
use crate::shell::dock;

craft::ui::words! {
    /// The words of the panel Preview.
    pub struct PreviewWords {
        /// What the preview shows.
        source: "glyphcraftEditPreview.source" = "Preview text";
        line: "glyphcraftEditPreview.line" = "Selected line";
        all_lines: "glyphcraftEditPreview.allLines" = "All lines";
        mine: "glyphcraftEditPreview.mine" = "My texts";
        style: "glyphcraftEditPreview.style" = "Preview instance";
        /// The style that is the one of the text on the canvas.
        same_style: "glyphcraftEditPreview.sameStyle" = "Current Instance";
        all_styles: "glyphcraftEditPreview.allStyles" = "All Instances";
        size: "glyphcraftEditPreview.size" = "Size";
        inverted: "glyphcraftEditPreview.inverted" = "Invert";
        turned: "glyphcraftEditPreview.turned" = "Turn Upside Down";
        blurred: "glyphcraftEditPreview.blurred" = "Blur";
        pixels: "glyphcraftEditPreview.pixels" = "Show Pixels";
        /// The picture itself.
        picture: "glyphcraftEditPreview.picture" = "Text preview";
        save: "glyphcraftEditPreview.save" = "Save Picture…";
        window: "glyphcraftEditPreview.window" = "Open in New Window";
        /// The name of the file of a picture.
        file: "glyphcraftEditPreview.file" = "Preview";
        not_saved: template "glyphcraftEditPreview.notSaved" = "Picture not saved: {why}";
        no_window: "glyphcraftEditPreview.noWindow" = "No file window here";
    }
}

/// The sizes in points or pixels per em, and those to choose from.
const SIZES: std::ops::RangeInclusive<f32> = 6.0..=400.0;
const COMMON: [f64; 6] = [9.0, 12.0, 16.0, 24.0, 48.0, 96.0];
/// How many points a pixel is wide.
const ZOOM: f32 = 2.0;
/// The widths of the controls, the height of their row, and the panel they need two rows in.
const SOURCE: f32 = 150.0;
const STYLE: f32 = 130.0;
const SIZE: f32 = 92.0;
const BAR: f32 = 40.0;
const NARROW: f32 = SOURCE + STYLE + SIZE + 170.0;
/// Whether there is a disk to save a picture on.
const DISK: bool = cfg!(not(target_arch = "wasm32"));
/// The most pixels of a picture that is saved.
const MOST_PIXELS: f32 = 64_000_000.0;
/// How far a text is blurred, in parts of its size, and in points at least.
const BLUR: f32 = 0.08;
const BLUR_LEAST: f32 = 1.5;
/// The pixels a blur reaches over in the picture: a blurred picture needs no finer ones.
const BLUR_PIXELS: f32 = 4.0;
/// Most pixels of a picture on a side.
const MAX_SIDE: f32 = 8192.0;

/// What the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Line,
    All,
    Mine,
}

const SOURCES: [(Source, &str); 3] = [(Source::Line, "line"), (Source::All, "all"), (Source::Mine, "mine")];

/// The styles it shows them in.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Style {
    /// Those of the text.
    #[default]
    Current,
    Every,
    /// The one that is as heavy as this place, where the held line stands on the other axes.
    At(Stand),
}

/// What the panel remembers.
pub struct Preview {
    source: Source,
    style: Style,
    /// The font that the place of the style is of.
    font: Option<Arc<Font>>,
    /// The style as it was written, until a font is there to read it for.
    kept: Option<Value>,
    size: f32,
    turned: bool,
    inverted: bool,
    blurred: bool,
    pixels: bool,
    page: Page,
    fit: Fit,
    /// The letter the page was moved to last.
    held: Option<Spot>,
    /// Save Picture was chosen: the next pass makes it.
    wanted: bool,
    /// The picture to write once its file is chosen.
    made: Option<Vec<u8>>,
}

impl Default for Preview {
    fn default() -> Self {
        Preview {
            source: Source::default(),
            style: Style::default(),
            font: None,
            kept: None,
            size: 48.0,
            turned: false,
            inverted: false,
            blurred: false,
            pixels: false,
            page: Page::default(),
            fit: Fit::default(),
            held: None,
            wanted: false,
            made: None,
        }
    }
}

/// The rows behind the three dots.
pub fn rows(_: &Edit, ui: &Ui) -> Vec<MenuRow> {
    let words = Env::of(ui).words::<PreviewWords>();
    vec![MenuRow::new("save", words.save.as_str()).off(!DISK), MenuRow::new("window", words.window.as_str())]
}

pub fn picked(edit: &mut Edit, row: &'static str, cx: &mut PlaceCx<'_>) {
    match row {
        "save" => edit.preview.wanted = true,
        "window" => {
            let panel = super::panels::preview::DEF.panel();
            let workspace = &mut cx.old_window().view.workspace;
            // It begins a window only where it has no place yet.
            let _ = workspace.set_visible(panel, false, None, false, |p| p.permissions());
            workspace.forget_hidden(|hidden| *hidden == panel);
            dock::show_window(workspace, panel, true, Rect::NOTHING);
        }
        _ => {}
    }
}

/// The panel.
pub fn show(edit: &mut Edit, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
    let Edit { preview, canvas, text_panel, .. } = edit;
    preview.follow(cx);
    preview.controls(ui, cx);
    let mine = if preview.source == Source::Mine { text_panel.mine(&cx.view.doc.font) } else { Vec::new() };
    preview.paper(ui, canvas, mine, cx);
}

impl Preview {
    pub fn save(&self) -> Value {
        let source = SOURCES.iter().find(|(source, _)| *source == self.source).map_or("", |(_, name)| *name);
        json!({
            "source": source, "every": self.style == Style::Every, "size": self.size,
            "turned": self.turned, "inverted": self.inverted, "blurred": self.blurred, "pixels": self.pixels,
        })
    }

    /// Takes what [`Preview::save`] gave. The value is untrusted.
    pub fn restore(&mut self, state: &Value) {
        let on = |key: &str| state.get(key).and_then(Value::as_bool).unwrap_or(false);
        let source = state.get("source").and_then(Value::as_str);
        self.source = SOURCES.iter().find(|(_, name)| Some(*name) == source).map(|(source, _)| *source).unwrap_or_default();
        if on("every") {
            self.style = Style::Every;
        }
        (self.turned, self.inverted, self.blurred, self.pixels) = (on("turned"), on("inverted"), on("blurred"), on("pixels"));
        if let Some(size) = state.get("size").and_then(Value::as_f64) {
            self.resize(size as f32);
        }
    }

    /// The style, which is one of a font.
    pub fn work(&self) -> [(&'static str, Value); 1] {
        let at = if let Style::At(at) = &self.style { self.font.as_deref().map(|font| write_at(at, font)) } else { self.kept.clone() };
        [("edit.previewWeight", json!(at))]
    }

    pub fn take_weight(&mut self, weight: &Value) {
        self.kept = Some(weight.clone()).filter(|weight| weight.is_object());
    }

    /// The place of the style goes along with the masters and axes of the font.
    fn follow(&mut self, cx: &PlaceCx<'_>) {
        let doc = &cx.view.doc;
        if let Some(at) = self.kept.take().and_then(|kept| read_at(&kept, &reader(doc))) {
            self.style = Style::At(at);
        } else if let (Style::At(at), Some(before)) = (&mut self.style, &self.font) {
            // A change that is still open may be given up.
            if Arc::ptr_eq(before, &doc.font) || cx.changing() {
                return;
            }
            *at = at.carried(&before.axes, &doc.font);
        }
        self.font = Some(Arc::clone(&doc.font));
    }

    /// Writes the picture that was made to the file that was chosen for it.
    pub fn write(&mut self, path: &Path, cx: &mut PlaceCx<'_>) {
        let Some(picture) = self.made.take() else { return };
        if let Err(why) = glyphcraft_engine::file_access::write(path, &picture) {
            let why = refused(cx, &why);
            let words = cx.old_window().tongue.words::<PreviewWords>();
            cx.say(words.not_saved.fill(&[("why", why.as_str())]));
        }
    }

    /// Sizes are whole, as pixels are.
    fn resize(&mut self, size: f32) {
        if size.is_finite() {
            self.size = size.round().clamp(*SIZES.start(), *SIZES.end());
        }
    }

    /// The bar over the text: what shows, its styles and size, and at the end how it looks. A narrow panel has two rows.
    fn controls(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<PreviewWords>();
        let wide = ui.available_width();
        let narrow = wide < NARROW;
        let bar = ui.allocate_space(vec2(wide, if narrow { BAR + part::field() + part::S } else { BAR })).1;
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Look::of(ui).rule());
        let line = |nth: f32| bar.top() + BAR / 2.0 + nth * (part::field() + part::S);
        let (left, right) = (bar.left() + part::SIDE, bar.right() - part::M);
        let way = Way::of(bar);
        let field = |x: f32, y: f32, wide: f32| way.rect(Rect::from_min_size(pos2(x, y - part::field() / 2.0), vec2(wide, part::field())));
        let half = ((right - left - part::S) / 2.0).max(1.0);
        let (source, style) = if narrow { (half, half) } else { (SOURCE, STYLE) };
        let second = left + source + part::S;
        let (size_at, low) = if narrow { (left, line(1.0)) } else { (second + style + part::S, line(0.0)) };

        let choices = [
            Choice::new(Source::Line, words.line.as_str()),
            Choice::new(Source::All, words.all_lines.as_str()),
            Choice::new(Source::Mine, words.mine.as_str()),
        ];
        if let Some(source) = List::new(words.source.as_str(), Some(&self.source), &choices).show(ui, field(left, line(0.0), source)) {
            self.source = source;
        }
        self.styles(ui, field(second, line(0.0), style), cx, &words);
        let now = f64::from(self.size);
        let range = f64::from(*SIZES.start())..=f64::from(*SIZES.end());
        let number = Number::new(words.size.as_str(), Some(now)).icon(Icon::Size).unit("pt").common(&COMMON).range(range).decimals(0);
        let turn = number.show(ui, field(size_at, low, SIZE));
        if let Some(size) = turn.and_then(|turn| turned::value(ui, cx.slot.with("preview size"), now, turn)) {
            self.resize(size as f32);
        }
        let switches = [
            (Icon::Dark, words.inverted.as_str(), &mut self.inverted),
            (Icon::UpsideDown, words.turned.as_str(), &mut self.turned),
            (Icon::Blur, words.blurred.as_str(), &mut self.blurred),
            (Icon::Pixels, words.pixels.as_str(), &mut self.pixels),
        ];
        let side = size::icon_button();
        let mut x = right - side * switches.len() as f32;
        for (icon, name, on) in switches {
            let rect = way.rect(Rect::from_min_size(pos2(x, low - side / 2.0), vec2(side, side)));
            if IconButton::new(icon, name).on(*on).show(ui, rect).clicked() {
                *on = !*on;
            }
            x += side;
        }
    }

    fn styles(&mut self, ui: &mut Ui, rect: Rect, cx: &PlaceCx<'_>, words: &PreviewWords) {
        let weights = &cx.view.doc.weights;
        // The style of the text, all of them, then each.
        let mut choices = vec![Choice::new(0, words.same_style.as_str()), Choice::new(1, words.all_styles.as_str())];
        choices.extend(weights.iter().enumerate().map(|(nth, weight)| Choice::new(nth + 2, weight.name.as_str())));
        let now = match &self.style {
            Style::Current => 0,
            Style::Every => 1,
            Style::At(at) => as_heavy(at, &cx.view.doc).map_or(0, |nth| nth + 2),
        };
        let picked = List::new(words.style.as_str(), Some(&now), &choices).off(weights.len() < 2).show(ui, rect);
        if let Some(nth) = picked {
            self.style = match nth.checked_sub(2) {
                Some(nth) => weights.get(nth).map(|weight| weight.stand()).map_or(Style::Current, Style::At),
                None if nth == 1 => Style::Every,
                None => Style::Current,
            };
        }
    }

    /// The text to show, at the size pages are laid out at.
    fn text(&self, canvas: &Canvas, mine: &[String], cx: &PlaceCx<'_>) -> Option<Text> {
        let doc = &cx.view.doc;
        let mut text = match self.source {
            Source::Line => canvas.text()?.clone(),
            Source::All => of_lines(canvas.texts().texts().next()?, canvas.texts().texts().flat_map(lines_of)),
            Source::Mine => {
                let mut like = canvas.text().cloned().unwrap_or_else(|| Text::new(Vec::new(), cx.stand().clone(), UNIT));
                (like.language, like.rtl) = (None, None);
                let line = |text: &String| Row { items: doc.items(&text.replace('\n', " "), MAX_TEXT), at: None, features: None };
                of_lines(&like, mine.iter().map(line))
            }
        };
        text.size = UNIT;
        match &self.style {
            Style::At(at) => {
                if let Some(weight) = as_heavy(at, doc).and_then(|nth| doc.weights.get(nth)) {
                    text = text.standing(weight.stand());
                }
            }
            Style::Every if doc.weights.len() > 1 => {
                let lines: Vec<Row> = lines_of(&text).collect();
                let all = doc.weights.iter().flat_map(|weight| lines.iter().map(|line| Row { at: Some(weight.stand()), ..line.clone() }));
                text = of_lines(&text, all);
            }
            Style::Every | Style::Current => {}
        }
        Some(text)
    }

    /// The text in the room that is left, which scrolls where it is longer.
    fn paper(&mut self, ui: &mut Ui, canvas: &mut Canvas, mine: Vec<String>, cx: &mut PlaceCx<'_>) {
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
            let side = (ZOOM * screen).round().max(1.0) / screen;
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
        let stand = (self.source == Source::Mine && id.is_none()).then(|| cx.stand());
        let of = Of { texts: canvas.texts().revision, text: id, source: self.source, mine, style: self.style.clone(), stand };
        let doc = Rc::clone(&cx.view.doc);
        if !self.page.is_of(&of, &doc) {
            let text = self.text(canvas, &of.mine, cx);
            self.page.take(of, text, &doc);
        }
        let units = f64::from(points) / cx.view.em();
        // The preview shows what comes out of the font, not a drawing that is left out of it.
        cx.finished(|cx| {
            self.page.lay(f64::from((room.width() - 2.0 * gap::S).max(1.0)) / units, cx);
            if self.pixels {
                self.fit.follow(self.page.turn, &self.page.laid, ui.ctx(), cx);
            }
        });

        // Pages are laid out at another size than they show.
        let zoom = f64::from(points / UNIT);
        let lines = &self.page.laid.lines;
        let top = lines.first().map_or(0.0, |line| line.top);
        let down = |y: f64| gap::S + ((y - top) * zoom) as f32;
        let high = lines.last().map_or(0.0, |line| down(line.bottom) + gap::S);
        // The page follows the held letter.
        let follows = self.source == Source::Line && self.style != Style::Every;
        let held = canvas.held_spot().filter(|spot| follows && Some(spot.text) == id);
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
        if std::mem::take(&mut self.wanted) {
            let side = |points: f32| (points * grid).floor().clamp(1.0, MAX_SIDE);
            let wide = side(room.width());
            let high = side(high).min((MOST_PIXELS / wide).floor());
            let picture = self.draw([wide, high], Shown { from: 0.0, grid, points, blur, ink, paper }, look, canvas, cx);
            self.save_picture(picture.and_then(png), ui, cx);
        }
    }

    /// Asks where the picture is to go.
    fn save_picture(&mut self, picture: Option<Vec<u8>>, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<PreviewWords>();
        let Some(picture) = picture else { return };
        self.made = Some(picture);
        // The name of the file and the words for the status line.
        let english = PreviewWords::english();
        let name = format!("{}.png", english.file.as_str());
        let title = words.save.as_str().trim_end_matches('…');
        let request = PickRequest::save("export").title(title).filter("PNG", &["png"]).file_name(name).suggested_extension("png");
        cx.pick_for(request, english.no_window.as_str(), super::SAVE_PICTURE, json!({}));
    }

    /// The picture of so many pixels that `shown` says.
    fn draw(&self, [wide, high]: [f32; 2], shown: Shown, look: &Look, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> Option<ColorImage> {
        let Shown { from, grid, points, blur, ink, paper } = shown;
        cx.finished(|cx| canvas.layers.color.begin(look, cx));
        let assets: Arc<dyn glyphcraft_engine::color::AssetStore> = OWN.run(|| cx.old_window().session.files_seen());
        let sheet = Sheet {
            laid: &self.page.laid,
            fit: self.pixels.then_some(&self.fit),
            size: [wide as u32, high as u32],
            em: f64::from(points * grid),
            from: f64::from((from * grid).round()),
            edge: f64::from((gap::S * grid).round()),
            ink,
            paper,
            turned: self.turned,
            blur: f64::from(blur * grid),
        };
        let black = self.page.black();
        let picture = sheet.draw(|line, letter| {
            let weight = line.view.weight().filter(|_| !black)?;
            let master = weight.drawn.as_deref()?;
            canvas.layers.color.art().letter(&letter.name, master, assets.as_ref());
            canvas.layers.color.letters(weight)?.art(&letter.name).cloned()
        });
        // The canvas shows the drawings.
        canvas.layers.color.begin(look, cx);
        picture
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
        let image = || self.draw([wide, high], shown, look, canvas, cx).unwrap_or_else(|| ColorImage::filled([1, 1], paper));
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

/// The weight of the row that is as heavy as the place `at`, or nearest to it. Without axes it is that of the same master.
fn as_heavy(at: &Stand, doc: &Doc) -> Option<usize> {
    let row = &*doc.weights;
    let drawn = at.master().and_then(|id| row.iter().position(|weight| weight.drawn.as_deref() == Some(id)));
    drawn.or_else(|| nearest_along(row, *at.values().get(doc.along?)?, doc.along?))
}

/// A line of the page. What it lacks is that of the text.
#[derive(Clone)]
struct Row {
    items: Vec<Item>,
    at: Option<Stand>,
    features: Option<Vec<String>>,
}

/// The lines of a text, each with the place and the features it is set in.
fn lines_of(text: &Text) -> impl Iterator<Item = Row> + '_ {
    text.rows().into_iter().enumerate().map(move |(row, items)| Row {
        items: text.items.items().get(items).unwrap_or_default().to_vec(),
        at: Some(text.at_of(row).clone()),
        features: Some(text.features_of(row).to_vec()),
    })
}

/// `lines` as one text that looks like `like`, as many as the canvas could hold.
fn of_lines(like: &Text, lines: impl Iterator<Item = Row>) -> Text {
    let (mut items, mut owns): (Vec<Item>, Vec<Own>) = (Vec::new(), Vec::new());
    for line in lines {
        if items.len() + line.items.len() >= MAX_LETTERS {
            break;
        }
        if !owns.is_empty() {
            items.push(Item::LineBreak);
        }
        items.extend(line.items);
        owns.push(Own::new(line.at, line.features));
    }
    let mut text = Text::new(items, like.at().clone(), like.size);
    (text.lead, text.black, text.features) = (like.lead, like.black, like.features.clone());
    (text.language, text.rtl) = (like.language.clone(), like.rtl);
    text.with_own(owns)
}

fn png(picture: ColorImage) -> Option<Vec<u8>> {
    let [width, height] = picture.size.map(|side| u32::try_from(side).unwrap_or(0));
    let pixels = picture.pixels.iter().flat_map(|color| color.to_array()).collect();
    to_png(&Rgba8 { width, height, pixels }).ok()
}

#[cfg(test)]
mod tests;
