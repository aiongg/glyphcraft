//! The part Letters: a row for each letter with all its examples, and the one under the pointer where it stands on the page.

use std::cmp::Ordering;

use egui::{
    Align, Align2, Color32, ColorImage, CursorIcon, FontId, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
};
use glyphcraft_geom::Point;
use glyphcraft_kit::controls::{Face, longer, words_as_in, words_in};
use glyphcraft_kit::{Look, Way, gap, own, size};
use glyphcraft_scan::Picture;
use glyphcraft_scan::reading::Place;

use glyphcraft_widgets::blocks::turning;

use crate::pictures::{Kept, Part, alpha, part};
use crate::rows::{Picks, Row, Rows, THREADS};
use crate::work::State;

const ROW: f32 = 80.0;
const CELL: f32 = 60.0;
const STEP: f32 = 68.0;
/// Where the cells start, and how far the average stands from the examples.
const CELLS: f32 = 66.0;
const APART: f32 = 10.0;
/// The x-height and the baseline from the top of a cell.
const X_HEIGHT: f32 = 18.0;
const BASE: f32 = 40.0;
/// The pixels of a cell, and the x-height of an example in them.
const PIXELS: usize = 120;
pub const CUT_X: f64 = (PIXELS as f32 * X_HEIGHT / CELL) as f64;
/// Cells on one texture, and how many textures are made in one frame.
const TOGETHER: usize = 8;
const IN_A_FRAME: usize = 3;
const ABSENT: f32 = 44.0;
const ABSENT_LINE: f32 = 26.0;
/// The words before the letters that are not there, and where these start after the English ones.
const NOT_THERE: &str = "Not on the page";
const ABSENT_AT: f32 = 124.0;
/// How high the picture of the place on the page is.
pub const PLACE: f32 = 95.0;

pub struct Letters {
    pub rows: Rows,
    cells: Kept<(String, u64, Option<usize>)>,
    places: Kept<(u64, Part, u32)>,
    /// The example the pointer was over last.
    pointed: Option<(u64, Place)>,
    names: Vec<String>,
    absent: Vec<&'static str>,
    version: Option<u64>,
}

impl Default for Letters {
    fn default() -> Self {
        let (cells, places) = (Kept::new(400), Kept::new(24));
        Letters { rows: Rows::default(), cells, places, pointed: None, names: Vec::new(), absent: Vec::new(), version: None }
    }
}

/// The order of the rows within their class: that of each alphabet, its letters with accents after the plain ones.
const ALPHABETS: [&str; 4] = [
    "a b c d e f g h i j k l m n o p q r s t u v w x y z \
     A B C D E F G H I J K L M N O P Q R S T U V W X Y Z \
     fi fl ff ffi ffl ſ ß æ œ ä ö ü é è ê à â ç ñ Ä Ö Ü É Æ $ £ %",
    "α β γ δ ε ζ η θ ι κ λ μ ν ξ ο π ρ σ ς τ υ φ χ ψ ω \
     Α Β Γ Δ Ε Ζ Η Θ Ι Κ Λ Μ Ν Ξ Ο Π Ρ Σ Τ Υ Φ Χ Ψ Ω \
     ά έ ή ί ό ύ ώ ϊ ϋ ἀ ἁ ἄ ἅ ἐ ἑ ἔ ἕ ἠ ἡ ἤ ἥ ἰ ἱ ἴ ἵ ὀ ὁ ὄ ὅ ὐ ὑ ὔ ὕ ὠ ὡ ὤ ὥ \
     ὰ ὲ ὴ ὶ ὸ ὺ ὼ ᾶ ῆ ῖ ῦ ῶ ᾳ ῃ ῳ ᾷ ῇ ῷ ἦ ἧ ἶ ἷ ὖ ὗ ὦ ὧ ῥ ·",
    "а б в г д е ё ж з и й к л м н о п р с т у ф х ц ч ш щ ъ ы ь э ю я і ї є ґ ў ѣ \
     А Б В Г Д Е Ё Ж З И Й К Л М Н О П Р С Т У Ф Х Ц Ч Ш Щ Ъ Ы Ь Э Ю Я І Ї Є №",
    "א ב ג ד ה ו ז ח ט י כ ך ל מ ם נ ן ס ע פ ף צ ץ ק ר ש ת ־ ׳ ״",
];
const FIGURES_AND_MARKS: &str = "0 1 2 3 4 5 6 7 8 9 . , ; : ! ? - – — ( ) [ ] & * § † ’ ‘ “ ” „ « » /";

/// Small letters, capitals, figures, ligatures, and the rest.
fn class(name: &str) -> u8 {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(one), None) if one.is_numeric() => 2,
        (Some(one), None) if one.is_uppercase() => 1,
        (Some(one), None) if one.is_alphabetic() => 0,
        (Some(one), Some(_)) if one.is_alphabetic() => 3,
        _ => 4,
    }
}

/// The alphabet, by its place in [`ALPHABETS`], that a letter without accents is of.
fn alphabet_of(name: &str) -> Option<usize> {
    let mut chars = name.chars();
    let (Some(one), None) = (chars.next(), chars.next()) else { return None };
    match one {
        'a'..='z' | 'A'..='Z' => Some(0),
        'α'..='ω' | 'Α'..='Ω' => Some(1),
        'а'..='я' | 'А'..='Я' => Some(2),
        'א'..='ת' => Some(3),
        _ => None,
    }
}

/// The plain letters of the alphabet most of `names` are of, and the figures; none while no alphabet is known.
fn usual<'a>(names: impl Iterator<Item = &'a String>) -> Vec<&'static str> {
    let mut counts = [0usize; ALPHABETS.len()];
    for own in names.filter_map(|name| alphabet_of(name)) {
        if let Some(count) = counts.get_mut(own) {
            *count += 1;
        }
    }
    let most = counts.iter().enumerate().rev().filter(|(_, count)| **count > 0).max_by_key(|(_, count)| **count).map(|(own, _)| own);
    let Some((most, all)) = most.and_then(|own| Some((own, ALPHABETS.get(own)?))) else { return Vec::new() };
    let figures = FIGURES_AND_MARKS.split_whitespace().filter(|name| name.bytes().all(|byte| byte.is_ascii_digit()));
    all.split_whitespace().filter(|name| alphabet_of(name) == Some(most)).chain(figures).collect()
}

impl Letters {
    fn renew(&mut self, state: &State) {
        if self.version == Some(state.version) {
            return;
        }
        self.version = Some(state.version);
        let order: Vec<&str> = ALPHABETS.iter().chain([&FIGURES_AND_MARKS]).flat_map(|all| all.split_whitespace()).collect();
        let place = |name: &str| order.iter().position(|own| *own == name).unwrap_or(usize::MAX);
        let mut names: Vec<(u8, usize, &String)> = state.examples.keys().map(|name| (class(name), place(name), name)).collect();
        names.sort_by(|one, other| match (one.0, one.1).cmp(&(other.0, other.1)) {
            Ordering::Equal => one.2.cmp(other.2),
            order => order,
        });
        self.names = names.into_iter().map(|(_, _, name)| name.clone()).collect();
        self.absent = usual(state.examples.keys()).into_iter().filter(|name| !state.examples.contains_key(*name)).collect();
        self.absent.sort_by_key(|name| class(name));
    }

    /// Draws the rows. Gives what is taken after a click.
    pub fn show(&mut self, ui: &mut Ui, rect: Rect, state: &State, picks: &Picks) -> Option<Picks> {
        self.renew(state);
        let look = Look::of(ui);
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("letters"));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        let start = ABSENT_AT + longer(ui, &[NOT_THERE.into()]);
        let absent = self.absent_height(start, rect.width());
        let high = ROW * self.names.len() as f32 + absent;
        let mut turned = None;
        ScrollArea::vertical().id_salt("letters").auto_shrink(false).show_viewport(&mut child, |ui, view| {
            ui.set_height(high);
            let top = ui.max_rect().top();
            let first = (view.top() / ROW).floor().max(0.0) as usize;
            let last = ((view.bottom() / ROW).ceil().max(0.0) as usize).min(self.names.len());
            let seen: Vec<String> = self.names.get(first..last).unwrap_or_default().to_vec();
            let names: Vec<&str> = seen.iter().map(String::as_str).collect();
            self.rows.go_on(ui, state, picks, &names, THREADS);
            let mut room = IN_A_FRAME;
            for (at, name) in seen.iter().enumerate() {
                let place = Rect::from_min_size(pos2(rect.left(), top + ROW * (first + at) as f32), vec2(rect.width(), ROW));
                if let Some(cell) = self.one(ui, place, state, name, &mut room) {
                    turned = self.rows.turned(state, picks, name, cell);
                }
                ui.painter().hline(rect.x_range(), place.bottom() - 0.5, look.rule());
            }
            if room == 0 {
                ui.ctx().request_repaint();
            }
            self.show_absent(ui, pos2(rect.left(), top + ROW * self.names.len() as f32), start, rect.width());
        });
        turned
    }

    /// One row. Gives the cell that was clicked: `Some(None)` is the average.
    fn one(&mut self, ui: &mut Ui, place: Rect, state: &State, name: &str, room: &mut usize) -> Option<Option<usize>> {
        let (look, way) = (Look::of(ui), Way::of(place));
        let count = state.examples.get(name).map_or(0, Vec::len);
        let left = place.left() + gap::l() - 2.0;
        let letter = Rect::from_min_size(pos2(left, place.top() + 20.0), vec2(CELLS - gap::l(), 22.0));
        words_in(ui, way.rect(letter), own(name), FontId::proportional(18.0), look.text, Align2::LEFT_CENTER);
        let below = Rect::from_min_size(pos2(left, letter.bottom()), vec2(CELLS - gap::l(), 16.0));
        words_in(ui, way.rect(below), own(count.to_string()), FontId::proportional(size::SMALL), look.quiet, Align2::LEFT_CENTER);
        let Some(row) = self.rows.row(name).map(std::sync::Arc::clone) else {
            turning(ui, way.pos(pos2(place.left() + CELLS + CELL / 2.0, place.center().y)));
            return None;
        };
        let taken = self.rows.taken(name).cloned().unwrap_or_default();
        let several = taken.count() > 1;
        let start = if row.average.is_some() { STEP + APART } else { 0.0 };
        let wide = start + STEP * row.order.len() as f32 + gap::s();
        let room_for_cells = way.rect(place.with_min_x(place.left() + CELLS));
        let all = wide.max(room_for_cells.width());
        let mut clicked = None;
        // What is wider than the room grows to the right, where the scroll area counts it; the cells turn by themselves.
        let across = Layout::top_down(Align::Min);
        ui.scope_builder(UiBuilder::new().max_rect(room_for_cells).id_salt(("cells", name)).layout(across), |ui| {
            // How far the area scrolls when the window reads from the right, where the first cell stands at the end of the way, and
            // how far it is scrolled from the first cell on.
            let way_back = way.turns().then(|| all - room_for_cells.width());
            let key = ui.scope_id().with("scrolled");
            let (before, far) = ui.data(|data| data.get_temp::<(Option<f32>, f32)>(key)).unwrap_or_default();
            let mut cells = ScrollArea::horizontal().id_salt(name).auto_shrink(false);
            if way_back != before {
                cells = cells.horizontal_scroll_offset(way_back.map_or(far, |most| (most - far).max(0.0)));
            }
            let output = cells.show_viewport(ui, |ui, view| {
                ui.set_width(wide);
                ui.set_height(ROW - 1.0);
                let origin = pos2(ui.max_rect().left(), place.top() + 9.0);
                let way = Way::of(Rect::from_min_size(origin, vec2(all, CELL)));
                let view = Way::of(Rect::from_x_y_ranges(0.0..=all, view.y_range())).rect(view);
                let area = way.rect(Rect::from_min_size(origin, vec2(wide, CELL)));
                let whole = ui.interact(area.intersect(ui.clip_rect()), ui.scope_id().with("row"), Sense::click());
                whole.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, format!("{name}: {count}")));
                let under = whole.hover_pos().and_then(|at| {
                    let x = way.x(at.x) - origin.x;
                    if row.average.is_some() && x < CELL {
                        return Some(None);
                    }
                    let cell = ((x - start) / STEP).floor();
                    let inside = cell >= 0.0 && x - start - cell * STEP < CELL && (cell as usize) < row.order.len();
                    inside.then_some(Some(cell as usize))
                });
                if let Some(under) = under {
                    ui.set_cursor_icon(CursorIcon::PointingHand);
                    if whole.clicked() {
                        clicked = Some(under);
                    }
                    let at = under.and_then(|cell| row.order.get(cell)).and_then(|at| state.examples.get(name)?.get(*at));
                    if let Some(at) = at {
                        self.pointed = Some((state.version, *at));
                    }
                }
                let mut number = 0;
                let mut cell = |ui: &Ui, left: f32, is_under: bool, is_taken: bool| {
                    let rect = way.rect(Rect::from_min_size(pos2(origin.x + left, origin.y), vec2(CELL, CELL)));
                    number += usize::from(is_taken);
                    if !ui.is_rect_visible(rect) {
                        return rect;
                    }
                    if is_taken {
                        ui.painter().rect(rect, size::RADIUS, look.soft.gamma_multiply(0.4), Stroke::new(1.0, look.hold), StrokeKind::Inside);
                    } else if is_under {
                        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                    }
                    if is_taken && several {
                        let corner = Way::of(rect).rect(Rect::from_min_max(rect.min, pos2(rect.right() - 5.0, rect.top() + 18.0)));
                        words_as_in(ui, corner, own(number.to_string()), Face::Bold, 10.0, look.hold, Align2::RIGHT_CENTER);
                    }
                    rect
                };
                if row.average.is_some() {
                    let rect = cell(ui, 0.0, under == Some(None), taken.average);
                    self.texture(ui, state, name, &row, None, room).inspect(|texture| {
                        ui.painter().image(*texture, rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), look.ink);
                    });
                }
                for at in 0..row.order.len() {
                    let left = start + STEP * at as f32;
                    let is_taken = taken.cells.get(at).copied().unwrap_or(false);
                    let rect = cell(ui, left, under == Some(Some(at)), is_taken);
                    if left > view.right() || left + CELL < view.left() {
                        continue;
                    }
                    let Some(texture) = self.texture(ui, state, name, &row, Some(at / TOGETHER), room) else { continue };
                    let share = 1.0 / TOGETHER as f32;
                    let from = (at % TOGETHER) as f32 * share;
                    let tint = if row.pale.get(at).copied().unwrap_or(false) { look.ink.gamma_multiply(0.3) } else { look.ink };
                    ui.painter().image(texture, rect, Rect::from_min_max(pos2(from, 0.0), pos2(from + share, 1.0)), tint);
                }
            });
            let side = output.state.clamped_offset().x;
            ui.data_mut(|data| data.insert_temp(key, (way_back, way_back.map_or(side, |most| most - side))));
        });
        clicked
    }

    /// The texture of some cells of a row, or of the average. A few are made in each frame.
    fn texture(&mut self, ui: &Ui, state: &State, name: &str, row: &Row, group: Option<usize>, room: &mut usize) -> Option<egui::TextureId> {
        let key = (name.to_owned(), row.key(), group);
        if !self.cells.has(&key) {
            *room = room.checked_sub(1)?;
        }
        let make = || {
            let Some(group) = group else {
                let mut image = ColorImage::filled([PIXELS, PIXELS], Color32::TRANSPARENT);
                if let Some((picture, anchor, type_px)) = &row.average {
                    lay(&mut image, 0, picture, *anchor, CUT_X * glyphcraft_scan::reading::TYPE_PER_X / type_px.max(1.0));
                }
                return image;
            };
            let mut image = ColorImage::filled([PIXELS * TOGETHER, PIXELS], Color32::TRANSPARENT);
            let places = state.examples.get(name).map(Vec::as_slice).unwrap_or_default();
            for (cell, at) in row.order.iter().skip(group * TOGETHER).take(TOGETHER).enumerate() {
                if let Some(cut) = places.get(*at).and_then(|place| state.reading.cut(*place, CUT_X).ok()) {
                    lay(&mut image, cell, &cut.picture, cut.anchor, 1.0);
                }
            }
            image
        };
        Some(self.cells.get(ui, &key, make).id())
    }

    fn absent_places(&self, start: f32, width: f32) -> (Vec<(f32, f32)>, f32) {
        let (mut x, mut y) = (start, 0.0);
        let mut places = Vec::with_capacity(self.absent.len());
        for _ in &self.absent {
            if x + 22.0 > width - gap::l() {
                (x, y) = (start, y + ABSENT_LINE);
            }
            places.push((x, y));
            x += 23.0;
        }
        (places, y)
    }

    fn absent_height(&self, start: f32, width: f32) -> f32 {
        if self.absent.is_empty() { 0.0 } else { ABSENT + self.absent_places(start, width).1 }
    }

    fn show_absent(&self, ui: &Ui, at: egui::Pos2, start: f32, width: f32) {
        if self.absent.is_empty() {
            return;
        }
        let (look, way) = (Look::of(ui), Way::of(Rect::from_min_size(at, vec2(width, ABSENT))));
        let words = Rect::from_min_size(at + vec2(gap::l() - 2.0, 0.0), vec2(start - 14.0, ABSENT));
        words_in(ui, way.rect(words), NOT_THERE, FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
        for (name, (x, y)) in self.absent.iter().zip(self.absent_places(start, width).0) {
            let middle = at + vec2(x + 8.0, y + ABSENT / 2.0);
            ui.painter().text(way.pos(middle), Align2::CENTER_CENTER, *name, FontId::proportional(16.0), look.quiet.gamma_multiply(0.7));
        }
        ui.painter().hline(at.x..=at.x + width, at.y + self.absent_height(start, width) - 0.5, look.rule());
    }

    /// The example under the pointer in its place on the page, the ink around it pale.
    pub fn show_place(&mut self, ui: &Ui, rect: Rect, state: &State) {
        let look = Look::of(ui);
        ui.painter().rect(rect, size::RADIUS, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        let Some((_, (scan, line, letter))) = self.pointed.filter(|(version, _)| *version == state.version) else { return };
        let (Some(sheet), Some(page)) = (state.sheets.get(scan), state.reading.page(scan)) else { return };
        let Some(line) = sheet.lines.get(line) else { return };
        let Some(letter) = line.letters.get(letter) else { return };
        let bounds = letter.bounds;
        let inner = rect.shrink(1.0);
        // As large as in a cell, or smaller when the letter would not fit.
        let fits = (f64::from(inner.width() - 20.0) / bounds.width().max(1.0)).min(f64::from(inner.height() - 20.0) / bounds.height().max(1.0));
        let scale = (f64::from(X_HEIGHT) / line.x_height.max(1.0)).min(fits);
        let (half_w, half_h) = (f64::from(inner.width()) / 2.0 / scale, f64::from(inner.height()) / 2.0 / scale);
        let middle = bounds.center();
        let px = |value: f64, most: u32| value.max(0.0).min(f64::from(most)) as u32;
        let (width, height) = (page.ink.width(), page.ink.height());
        let shown = Part {
            left: px((middle.x - half_w).floor(), width),
            top: px((middle.y - half_h).floor(), height),
            right: px((middle.x + half_w).ceil(), width),
            bottom: px((middle.y + half_h).ceil(), height),
        };
        let step = ((1.0 / (scale * f64::from(ui.ctx().pixels_per_point()))).floor().max(1.0)) as u32;
        let texture = self.places.get(ui, &(sheet.drawn, shown, step), || part(&page.ink, shown, step));
        let to_screen = |x: f64, y: f64| inner.center() + vec2(((x - middle.x) * scale) as f32, ((y - middle.y) * scale) as f32);
        let [w, h] = texture.size();
        let end = to_screen(f64::from(shown.left) + w as f64 * f64::from(step), f64::from(shown.top) + h as f64 * f64::from(step));
        let whole = Rect::from_min_max(to_screen(f64::from(shown.left), f64::from(shown.top)), end);
        let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().with_clip_rect(inner).image(texture.id(), whole, all, look.ink.gamma_multiply(0.35));
        let own = Rect::from_min_max(to_screen(bounds.x0, bounds.y0), to_screen(bounds.x1, bounds.y1)).expand(1.0);
        ui.painter().with_clip_rect(own.intersect(inner)).image(texture.id(), whole, all, look.ink);
        ui.painter().rect_stroke(own, 0.0, Stroke::new(1.0, look.hold), StrokeKind::Outside);
    }
}

/// Lays a cut-out into a cell of the image, its anchor in the middle of the cell on the baseline.
fn lay(image: &mut ColorImage, cell: usize, picture: &Picture, anchor: Point, scale: f64) {
    let across = image.size.first().copied().unwrap_or(0);
    let (width, height) = (i64::from(picture.width()), i64::from(picture.height()));
    let base = PIXELS as f64 * f64::from(BASE / CELL);
    let ink = |x: i64, y: i64| {
        let inside = (0..width).contains(&x) && (0..height).contains(&y);
        inside.then(|| picture.ink().get((y * width + x) as usize)).flatten().map_or(0.0, |ink| f64::from(*ink))
    };
    for y in 0..PIXELS {
        for x in 0..PIXELS {
            // From the middle of a pixel of the cell to the cut-out, which counts from the bottom left.
            let u = (x as f64 + 0.5 - PIXELS as f64 / 2.0) / scale + anchor.x - 0.5;
            let v = height as f64 - (anchor.y + (base - y as f64 - 0.5) / scale) - 0.5;
            let (i, j) = (u.floor(), v.floor());
            let (s, t) = (u - i, v - j);
            let (i, j) = (i as i64, j as i64);
            let value = (1.0 - t) * ((1.0 - s) * ink(i, j) + s * ink(i + 1, j)) + t * ((1.0 - s) * ink(i, j + 1) + s * ink(i + 1, j + 1));
            if value >= 1.0
                && let Some(pixel) = image.pixels.get_mut(y * across + cell * PIXELS + x)
            {
                *pixel = alpha(value.min(255.0) as u8);
            }
        }
    }
}
