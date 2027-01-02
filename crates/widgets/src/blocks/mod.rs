//! The blocks a dialog, a window or a panel is put together from (docs/window.md › Blocks). A block knows no dialog and no
//! command of the engine: it gets what it shows and says what a person did. What differs between its users is an option whose
//! default leaves the others as they are, or a place that the user fills.

pub mod app_head;
pub mod arrangement;
pub mod axis;
pub mod axis_places;
pub mod built_from;
mod busy;
pub mod cell_grid;
pub mod changes;
pub mod code_text;
pub mod default_map;
pub mod drawn_word;
pub mod find_here;
pub mod folder_path;
pub mod four_places;
pub mod from_to;
pub mod gathered;
pub mod glyph_line;
pub mod glyph_rows;
pub mod glyph_state;
pub mod glyph_strip;
pub mod group_rows;
pub mod guided_letters;
pub mod headed_list;
pub mod height_lines;
pub mod joined;
pub mod letter_grid;
pub mod letter_overlay;
pub mod line_pair;
pub mod master_map;
pub mod masters;
pub mod metric_rows;
pub mod moved_keys;
pub mod name_grid;
pub mod note_rows;
pub mod open_rows;
pub mod option_picture;
pub mod page_menu;
pub mod pair_rows;
pub mod pick_list;
pub mod position_line;
pub mod problem_rows;
pub mod range_line;
pub mod repair;
pub mod report_text;
pub mod rule_examples;
pub mod sample;
pub mod saved_rows;
pub mod shape_columns;
mod side_mark;
pub mod sides;
pub mod signed_rows;
pub mod stem_marks;
pub mod step_list;
pub mod style_boxes;
pub mod style_rows;
pub mod tabs;
pub mod text_preview;
pub mod then_now;
pub mod tick_count;
pub mod value_table;
mod whole;

pub use app_head::app_head;
pub use arrangement::{Arranged, PictureColumn, arrangement};
pub use axis::{AxisMap, MapHand, MapPoint, MapRows, Mapped, axis_line, map_rows_wide};
pub use axis_places::{AxisPlace, axis_places};
pub use built_from::{Built, BuiltFrom};
pub use busy::{on_message, ring_part, turning, turning_in_row};
pub use cell_grid::{Cell, CellGrid};
pub use changes::{Change, Changes};
pub use code_text::CodeText;
pub use default_map::{DefaultMaster, default_map};
pub use drawn_word::{drawn_word, drawn_word_width};
pub use find_here::FindHere;
pub use folder_path::folder_path;
pub use four_places::{FamilyPlace, four_places, four_places_wide};
pub use from_to::from_to;
pub use gathered::{Gathered, Gathering, LetterSet};
pub use glyph_line::GlyphLine;
pub use glyph_rows::{GlyphRow, GlyphRows, Picked, Remark};
pub use glyph_state::GlyphState;
pub use glyph_strip::{GlyphStrip, Sign};
pub use group_rows::{GroupRow, GroupRows, RowSaid};
pub use headed_list::{HeadedGroup, HeadedList, HeadedRow};
pub use height_lines::{Fit, Height, Placed, height_lines};
pub use joined::Joined;
pub use letter_grid::{GridSaid, LetterGrid};
pub use letter_overlay::{Edge, LetterOverlay, Overlaid, OverlayCard};
pub use line_pair::{Spacing, line_pair};
pub use master_map::{MapCell, master_map};
pub use masters::AllMasters;
pub use metric_rows::{MetricRow, MetricRows};
pub use moved_keys::moved_keys;
pub use name_grid::{NameGrid, Named};
pub use note_rows::note_rows;
pub use open_rows::{OpenRow, Opened, open_rows};
pub use option_picture::OptionPicture;
pub use page_menu::PageMenu;
pub use pair_rows::{Kern, PairRow, PairRows, Side, Turned};
pub use pick_list::{Count, Entry, Fill, PickList, Rows};
pub use position_line::{PositionLine, Spread};
pub use problem_rows::{PROBLEM_ROW, ProblemHit, ProblemRow, ProblemRows};
pub use range_line::range_line;
pub use repair::{MarkedDrawing, PickedGlyph, glyph_choice, marked_pair};
pub use report_text::report_text;
pub use rule_examples::{Example, Looked, Piece, RuleExamples};
pub use sample::{Sample, sample};
pub use saved_rows::{SavedRow, saved_rows};
pub use shape_columns::{ShapeColumn, ShapeColumns, ShapesSaid};
pub use side_mark::{groups_toggle, side_switch};
pub use sides::sides;
pub use signed_rows::{Has, SignedRow, signed_rows, signed_rows_told};
pub use stem_marks::stem_marks;
pub use step_list::{Listed, StepList, step_choices};
pub use style_boxes::{StyleBox, style_boxes};
pub use style_rows::{StyleRow, StyleRows};
pub use tabs::{Tabs, segments};
pub use text_preview::{Letter, Stand, TextPreview};
pub use then_now::{ThenNow, then_now};
pub use tick_count::TickCount;
pub use value_table::{ValueRow, ValueTable, Valued};
pub use whole::{OneSize, whole_glyph};

use egui::{
    Align2, Color32, EventFilter, FocusDirection, FontId, Id, Key, Painter, Pos2, Rangef, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    pos2, vec2,
};
use glyphcraft_kit::controls::{Face, font_as, fresh, words_as_in, words_in};
use glyphcraft_kit::dialog::pass_on;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::faces::{self, stand_in};
use glyphcraft_kit::letters::{Letters, fill};
use glyphcraft_kit::tongue::{self, Label, own};
use glyphcraft_kit::way::{self, Way};
use glyphcraft_kit::{Cx, Look, gap, icons, size};

use crate::fields::trimmed;

/// The lines or rows of large letters that are seen at once. More end in a cut one, which shows that they go on.
const LINES: usize = 3;
const CUT: f32 = 0.3;

/// Where the pictures of glyphs come from: a font, or a copy of it on which something was tried, and one of its masters or
/// layers.
#[derive(Clone, Copy)]
pub struct Drawn<'a> {
    pub letters: &'a Letters,
    pub doc: &'a DocState,
    pub master: &'a str,
}

impl<'a> Drawn<'a> {
    /// The font of the window in the master in view.
    pub fn of(cx: &Cx<'a>) -> Option<Drawn<'a>> {
        cx.doc().zip(cx.master()).map(|(doc, master)| Drawn { letters: cx.letters, doc, master })
    }

    fn has(&self, name: &str) -> bool {
        self.letters.outline(self.doc, name, self.master).is_some_and(|path| !path.elements().is_empty())
    }
}

/// A glyph as it is drawn, in `ink`, or its letter in gray while it has no drawing. `false` when there is neither.
fn glyph(ui: &Ui, place: Rect, drawn: Option<Drawn<'_>>, name: &str, letter: &str, ink: Color32) -> bool {
    if let Some(drawn) = drawn.filter(|drawn| drawn.has(name)) {
        whole_glyph(ui.painter(), drawn, name, place, ink);
        return true;
    }
    let mut characters = letter.chars();
    if let Some(one) = characters.next().filter(|_| characters.next().is_none()) {
        let font = drawn.map(|drawn| &*drawn.doc.font);
        if faces::Face::of(ui, one, font) == faces::Face::Nowhere {
            return false;
        }
        stand_in(ui, place, place.height() * 0.6, one, Look::of(ui).pale, font);
        return true;
    }
    if letter.is_empty() || !shows(ui, place, letter) {
        return false;
    }
    let font = FontId::proportional(place.height() * 0.6);
    ui.painter().text(place.center(), Align2::CENTER_CENTER, letter, font, Look::of(ui).pale);
    true
}

/// The width of a letter in a master, in font units.
fn advance(drawn: Drawn<'_>, name: &str) -> Option<f64> {
    drawn.doc.font.glyph(name)?.layer(drawn.master).map(|layer| layer.width)
}

/// A letter from `at` on, `em` points for the em, moved by parts of a pixel: some changes of a side are no more than that.
fn letter_at(painter: &Painter, drawn: Drawn<'_>, name: &str, at: Pos2, em: f32, ink: Color32) {
    if let Some(path) = drawn.letters.outline(drawn.doc, name, drawn.master) {
        fill(painter, &path, at, em / f32::from(drawn.doc.font.units_per_em.max(1)), ink);
    }
}

/// `number` with a real minus, at most one decimal.
fn number(number: f64) -> String {
    trimmed(number, 1).replace('-', "−")
}

/// A number, or what it was in gray, an arrow and what it becomes, at the right of `place`. As all that is made of numbers, it is
/// written from the left in every language.
fn before_after(ui: &Ui, place: Rect, was: Option<f64>, then: f64) {
    let look = Look::of(ui);
    let font = FontId::proportional(size::WORDS);
    let then = number(then);
    let was = was.map(number).filter(|was| *was != then);
    way::as_it_is(|| {
        words_in(ui, place, own(&then), font.clone(), look.text, Align2::RIGHT_CENTER);
        if let Some(was) = was {
            let rest = place.with_max_x(place.right() - wide(ui, &then, Face::Plain, size::WORDS) - gap::xs());
            words_in(ui, rest, own(format!("{was} →")), font, look.quiet, Align2::RIGHT_CENTER);
        }
    });
}

/// The arrow from what was to what comes of it, for words and pictures that stand one after the other as the window reads.
fn onward() -> Label<'static> {
    own(if way::from_right() { "←" } else { "→" })
}

/// The name of what a dialog is about, and how much of it there is at the end of the line, or ✓ when nothing is missing.
pub fn headline<'l>(ui: &mut Ui, name: impl Into<Label<'l>>, count: &Count) {
    let (look, name, words) = (Look::of(ui), name.into(), count.words());
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), Sense::hover());
    let way = Way::of(rect);
    let mut right = rect.right();
    if count.is_complete() {
        icons::paint(ui.painter(), way.pos(pos2(right - size::ICON / 2.0, rect.center().y)), "check", size::ICON, look.quiet);
        right -= size::ICON;
    } else {
        let font = FontId::proportional(size::WORDS);
        let wide = ui.painter().layout_no_wrap(words.shown().to_owned(), font.clone(), look.quiet).size().x.ceil();
        right -= wide;
        words_in(ui, way.rect(rect.with_min_x(right)), &words, font, look.quiet, Align2::RIGHT_CENTER);
    }
    words_as_in(ui, way.rect(rect.with_max_x(right - gap::s())), &name, Face::Bold, size::WORDS, look.text, Align2::LEFT_CENTER);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{name} {words}")));
}

/// A few quiet words, only as wide as they are: a number beside the buttons of a dialog.
pub fn headline_quiet<'l>(ui: &mut Ui, words: impl Into<Label<'l>>) {
    let (look, words) = (Look::of(ui), words.into());
    let width = wide(ui, &words, Face::Plain, size::WORDS);
    let (rect, response) = ui.allocate_exact_size(vec2(width, size::control()), Sense::hover());
    words_in(ui, rect, &words, FontId::proportional(size::WORDS), look.quiet, Align2::LEFT_CENTER);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.shown()));
}

/// How wide a line of words is.
fn wide(ui: &Ui, words: &str, face: Face, high: f32) -> f32 {
    ui.painter().layout_no_wrap(words.to_owned(), font_as(ui, face, high), Color32::PLACEHOLDER).size().x.ceil()
}

/// A number as it is read: `2,179` in English, and as the language of the window writes it in any other.
pub fn grouped(number: u64) -> String {
    let count = usize::try_from(number).ok();
    let elsewhere = tongue::with(|tongue| count.filter(|_| !tongue.is_english()).map(|count| tongue.count(count)));
    if let Some(shown) = elsewhere {
        return shown;
    }
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// One stop for Tab that goes through its own content with the arrows.
pub struct Stop {
    pub id: Id,
    /// It has the keys.
    pub has: bool,
    /// It got them by a key, not by a click: it shows that it has them.
    pub ring: bool,
}

/// How long after Tab, in seconds, a stop that gets the keys got them by it.
const TABBED: f64 = 0.5;

/// The keys such a stop takes itself; Tab goes on to the next one.
const OWN: EventFilter = EventFilter { tab: false, vertical_arrows: true, horizontal_arrows: true, escape: true };

/// Makes `rect` such a stop. While it has the keys, the arrows are its own, and Return and Esc are the dialog's.
pub fn stop(ui: &Ui, id: Id, rect: Rect) -> Stop {
    ui.interact(rect, id, Sense::focusable_noninteractive());
    // As craft does for its controls: `Response::has_focus` would also ask whether the system has the window in front.
    let has = ui.memory(|memory| memory.has_focus(id));
    let (shown, tabbed) = (id.with("ring"), id.with("tabbed"));
    // A dialog that opens gives the keys to its first stop, which shows nothing then. Tab can take a frame to get here.
    let (now, tab) = ui.input(|input| (input.time, input.key_pressed(Key::Tab)));
    if tab {
        ui.data_mut(|data| data.insert_temp(tabbed, now));
    }
    if !has {
        ui.data_mut(|data| data.remove_temp::<bool>(shown));
        return Stop { id, has, ring: false };
    }
    let by_tab = ui.data(|data| data.get_temp::<f64>(tabbed)).is_some_and(|at| now - at < TABBED);
    ui.memory_mut(|memory| memory.set_focus_lock_filter(id, OWN));
    pass_on(ui);
    Stop { id, has, ring: ui.data_mut(|data| *data.get_temp_mut_or(shown, by_tab)) }
}

impl Stop {
    /// Takes the keys, `by_key` or by a click.
    pub fn take(&self, ui: &Ui, by_key: bool) {
        ui.data_mut(|data| data.insert_temp(self.id.with("ring"), by_key));
        ui.memory_mut(|memory| {
            memory.request_focus_with_filter(self.id, OWN);
            // The arrow that led here would take egui on to the next widget in its direction.
            memory.move_focus(FocusDirection::None);
        });
        ui.ctx().request_repaint();
    }
}

/// A sheet of paper with something on it that scrolls when it is higher than the sheet.
#[derive(Default)]
struct Paper<'a> {
    /// What its ids are made of: English, whatever the language of the window is.
    name: &'a str,
    height: f32,
    /// How high what lies on it is.
    total: f32,
    /// How far an arrow scrolls it; `None` when the arrows do something else in it, which asks for the keys itself.
    step: Option<f32>,
    /// What is to be brought into view.
    reveal: Option<Rangef>,
    /// The room at the top that doesn't scroll.
    head: f32,
    /// Only what lies on it, without the paper.
    bare: bool,
}

impl Paper<'_> {
    fn stop(&self, ui: &Ui) -> Id {
        ui.scope_id().with(self.name)
    }

    /// `draw` gets the place of all that lies on it, and which part of its height is seen.
    fn show(self, ui: &mut Ui, draw: impl FnOnce(&mut Ui, Rect, Rangef)) -> Stop {
        let id = self.stop(ui);
        let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), self.height), Sense::hover());
        if !self.bare {
            ui.painter().rect_filled(whole, size::RADIUS, Look::of(ui).paper);
        }
        let goes_on = self.total > self.height - self.head + 1.0;
        let keys = if goes_on || self.step.is_none() { stop(ui, id, whole) } else { Stop { id, has: false, ring: false } };
        let kept = id.with("scrolled");
        let (offset, room) = ui.data(|data| data.get_temp::<(f32, f32)>(kept)).unwrap_or((0.0, self.height - self.head));
        let mut to = None;
        // A pass that only measures has a scroll area of its own.
        if fresh(ui) {
            if let Some(step) = self.step.filter(|_| keys.has) {
                let by = ui.input(|input| {
                    let pressed = |key: Key| input.num_presses(key) as f32;
                    let ends = pressed(Key::End) - pressed(Key::Home);
                    let pages = pressed(Key::PageDown) - pressed(Key::PageUp);
                    (pressed(Key::ArrowDown) - pressed(Key::ArrowUp)) * step + pages * (room - step).max(step) + ends * self.total
                });
                to = (by != 0.0).then(|| (offset + by).clamp(0.0, (self.total - room).max(0.0)));
            }
            if let Some(reveal) = self.reveal {
                if reveal.min < offset {
                    to = Some(reveal.min.max(0.0));
                } else if reveal.max > offset + room {
                    to = Some(reveal.max - room);
                }
            }
        }
        let under = whole.shrink(1.0).with_min_y(whole.top() + self.head.max(1.0));
        let mut inner = ui.new_child(UiBuilder::new().max_rect(under).id_salt(self.name));
        let mut area = ScrollArea::vertical().id_salt(self.name).auto_shrink(false).min_scrolled_height(0.0);
        // The edge takes a point at the top and at the bottom: what fits the sheet doesn't scroll by these two.
        if !goes_on {
            area =
                area.scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).scroll_source(egui::scroll_area::ScrollSource::NONE);
        }
        if let Some(to) = to {
            area = area.vertical_scroll_offset(to);
        }
        let out = area.show_viewport(&mut inner, |ui, seen| {
            ui.set_height(self.total);
            let all = Rect::from_min_size(ui.max_rect().min, vec2(ui.available_width(), self.total));
            draw(ui, all, seen.y_range());
        });
        if fresh(ui) {
            let seen = (out.state.clamped_offset().y, out.inner_rect.height());
            ui.data_mut(|data| data.insert_temp(kept, seen));
        }
        // Where the arrows go through what lies on it, that shows which one has them.
        if !self.bare || keys.ring {
            edge(ui, whole, keys.ring && self.step.is_some());
        }
        keys
    }
}

/// `count` rows on the [`Paper`] `name`, each `row` high, with `pad` above and under them. Only those that are seen are drawn.
fn rows(ui: &mut Ui, name: &str, height: f32, pad: f32, row: f32, count: usize, mut draw: impl FnMut(&mut Ui, usize, Rect)) {
    let total = count as f32 * row + 2.0 * pad;
    Paper { name, height, total, step: Some(row), ..Paper::default() }.show(ui, |ui, all, seen| {
        let first = ((seen.min - pad) / row).floor().max(0.0) as usize;
        let last = (((seen.max - pad) / row).ceil().max(0.0) as usize).min(count);
        for at in first..last {
            draw(ui, at, Rect::from_min_size(pos2(all.left(), all.top() + pad + at as f32 * row), vec2(all.width(), row)));
        }
    });
}

/// The height of a sheet that ends with a whole row, at most `height`: `pad` above and under rows of `row`.
fn whole_rows(height: f32, pad: f32, row: f32) -> f32 {
    // Room that is short by less than a point comes from rounding.
    ((height - 2.0 * pad + 1.0) / row).floor().max(1.0) * row + 2.0 * pad
}

/// The yellow sign of something that is not as it should be; what that is stands under the pointer.
pub fn warning<'l>(ui: &mut Ui, what: impl Into<Label<'l>>) {
    let what = what.into();
    let (rect, _) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    warning_at(ui, rect, ui.scope_id().with(("warning", what.english())), what.shown());
}

/// The same in `rect`; `what` is in the language of the window already.
fn warning_at(ui: &Ui, rect: Rect, id: Id, what: &str) {
    icons::paint(ui.painter(), rect.center(), "warning", size::ICON, Look::of(ui).warn);
    let response = ui.interact(rect, id, Sense::HOVER);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, what));
    response.on_hover_text(what);
}

/// A small round dial beside the field of an angle: its hand points `degrees` counterclockwise from the right.
pub fn dial(ui: &mut Ui, degrees: f64) {
    let (rect, _) = ui.allocate_exact_size(vec2(size::ICON, size::control()), Sense::hover());
    let look = Look::of(ui);
    let (centre, radius) = (rect.center(), size::ICON / 2.0 - 1.0);
    let stroke = Stroke::new(1.5, look.text);
    ui.painter().circle_stroke(centre, radius, stroke);
    let angle = (degrees.rem_euclid(360.0) as f32).to_radians();
    if angle.is_finite() {
        ui.painter().line_segment([centre, centre + radius * vec2(angle.cos(), -angle.sin())], stroke);
    }
}

/// What `add` draws, with a red ring around it when it is `bad`: a field whose value is missing.
pub fn ringed<R>(ui: &mut Ui, bad: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let out = ui.scope(add);
    if bad {
        ui.painter().rect_stroke(out.response.rect, size::RADIUS, Stroke::new(1.0, Look::of(ui).bad), StrokeKind::Inside);
    }
    out.inner
}

/// A line across, between two groups of a dialog.
pub fn line(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), gap::s()), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, Look::of(ui).line));
}

/// How many of `count` rows or lines of large letters a question shows.
fn lines_seen(count: usize) -> f32 {
    if count > LINES { LINES as f32 + CUT } else { count.max(1) as f32 }
}

/// The edge of what lies on paper: the thin line of a control, or the ring of what has the keys.
fn edge(ui: &Ui, rect: Rect, ring: bool) {
    let look = Look::of(ui);
    let stroke = if ring { Stroke::new(2.0, look.hold) } else { Stroke::new(1.0, look.edge) };
    ui.painter().rect_stroke(rect, size::RADIUS, stroke, StrokeKind::Inside);
}

/// Whether the app has letters for `text`. When it has none, a font of the system is asked for: craft looks for one for what was
/// drawn and could not be shown, so it is drawn once more without a color.
fn shows(ui: &Ui, rect: Rect, text: &str) -> bool {
    let font = FontId::proportional(size::WORDS);
    let has = ui.fonts_mut(|fonts| fonts.has_glyphs(&font, text));
    if !has {
        ui.painter().text(rect.left_top(), Align2::LEFT_TOP, text, font, Color32::TRANSPARENT);
    }
    has
}
