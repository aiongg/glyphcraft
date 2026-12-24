//! Start: a new font, opening a file, and the fonts one worked on, each with its name or a sample text in its own letters
//! ([`faces`]). The one place that shows without a font: the frame goes here when the last one closes, and on to the
//! letters when one opens (`frame::Places::read`).
//!
//! A font dropped anywhere on the window opens (`app/open.rs`). [`pick`] is the page that begins a font with ready-made
//! sets and languages. Such a font opens in Glyphs, as every font without a drawn letter does: one picks there what to
//! draw first, and in Edit a word of it would be empty.

mod faces;
pub mod pick;

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Key, Layout, Rect, Response, ScrollArea, Ui, pos2, vec2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use self::faces::{Faces, Line, Which};
use self::pick::Picking;
use super::kit::panel::{Button, Number, Slider, Text, Turn, one};
use super::kit::{self, Hint, Icon, say};
use super::shared::doc::MAX_TEXT;
use super::shared::ink::Ink;
use super::tokens::{Look, bold, font, gap, part, size};
use super::{Parts, Place, PlaceCx, PlaceDef, Press, inset};
use crate::app::GlyphCraftApp;
use crate::app::document_menu::OPEN_RECENT;
use crate::shell::start::NEW_FROM_GLYPH_SETS;

craft::ui::words! {
    /// The words of Start.
    pub struct StartWords {
        /// The place's name in the bar.
        title: "glyphcraftPlaceStart.title" = "Start";
        new: "glyphcraftPlaceStart.newFont" = "New Font…";
        open: "glyphcraftPlaceStart.openFont" = "Open…";
        sets: "glyphcraftPlaceStart.setsAndLanguages" = "Sets and Languages…";
        recent: "glyphcraftPlaceStart.recent" = "Recent fonts";
        /// The field for the words the fonts are shown with.
        sample: "glyphcraftPlaceStart.sample" = "Sample text";
        size: "glyphcraftPlaceStart.size" = "Size";
        reset: "glyphcraftPlaceStart.reset" = "Reset";
        dropping: "glyphcraftPlaceStart.dropping" = "Drop it to open it";
        now: "glyphcraftPlaceStart.now" = "Open now";
        not_saved: "glyphcraftPlaceStart.notSaved" = "Not saved yet";
        none: "glyphcraftPlaceStart.none" = "No fonts yet";
        none_note: "glyphcraftPlaceStart.noneNote" = "Fonts you open or save are listed here.";
        // The page of sets and languages.
        picking: "glyphcraftPlaceStart.picking" = "Sets and languages";
        find: "glyphcraftPlaceStart.find" = "A set or a language";
        /// The button that makes the font, and with so many letters.
        make: "glyphcraftPlaceStart.make" = "New Font";
        make_count: "glyphcraftPlaceStart.makeCount" = "New Font  {count}";
        nothing: "glyphcraftPlaceStart.nothing" = "Nothing found";
        close: "glyphcraftPlaceStart.close" = "Close";
        key_close: "glyphcraftPlaceStart.keyClose" = "close";
        key_choose: "glyphcraftPlaceStart.keyChoose" = "choose";
        key_open: "glyphcraftPlaceStart.keyOpen" = "open";
        key_new: "glyphcraftPlaceStart.keyNew" = "new font";
        key_file: "glyphcraftPlaceStart.keyFile" = "open a file";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "start",
    title: |ui| Env::of(ui).words::<StartWords>().title.as_str().to_string(),
    key: None,
    shows: true,
    make: || Box::new(Start::default()),
};

/// The column with the buttons, and the most of a narrow window it takes.
const COLUMN: f32 = 200.0;
const COLUMN_SHARE: f32 = 0.4;
/// The widest the page of sets and languages gets.
const LIST: f32 = 1050.0;
/// The fields over the list: their widths, and the least part of a narrow row they keep.
const SAMPLE: f32 = 210.0;
const SIZE: f32 = 200.0;
const FIELDS_SHARE: f32 = 0.6;
/// The size the fonts are shown at, in points.
const SIZES: RangeInclusive<f64> = 16.0..=96.0;
const USUAL_SIZE: f64 = 44.0;
/// The height of a line of a font by its size, and where its baseline is in it.
const LINE: f32 = 1.25;
const BASELINE: f32 = 0.76;
/// The height of the line under it.
const UNDER: f32 = 16.0;
/// What the answer to New from Glyph Sets is known by.
const MADE: &str = "made";

pub struct Start {
    /// The row one chose with the arrows or a press.
    at: usize,
    /// Bring it into view in the next pass.
    reveal: bool,
    /// There are fonts to choose from.
    some: bool,
    faces: Faces,
    /// What the fonts are shown with; empty: each with its name.
    sample: String,
    /// The size they are shown at, and the one a drag of it began at.
    size: f64,
    size_before: Option<f64>,
    /// The page of sets and languages, while it shows.
    picking: Option<Picking>,
}

impl Default for Start {
    fn default() -> Start {
        Start {
            at: 0,
            reveal: false,
            some: false,
            faces: Faces::default(),
            sample: String::new(),
            size: USUAL_SIZE,
            size_before: None,
            picking: None,
        }
    }
}

/// A font of the list.
struct Yours {
    which: Which,
    /// What its file is called, or its title while it has none.
    name: String,
    /// Its family, as far as it is known without reading the file.
    family: String,
    /// `None` for a font that is in no file.
    path: Option<PathBuf>,
    /// The font, while it is open.
    font: Option<Arc<Font>>,
    /// What shows it; `None` for the font the window already has.
    command: Option<CommandRef>,
}

/// The open fonts, the active one first, then the recent files that are still there.
fn fonts(app: &GlyphCraftApp) -> Vec<Yours> {
    let file_name = |path: &Path| path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy()).into_owned();
    let documents = app.session.documents();
    let active = app.session.active().map(|d| d.id);
    let mut out: Vec<Yours> = documents
        .iter()
        .enumerate()
        .map(|(index, d)| Yours {
            which: Which::Open(d.id),
            name: d.path.as_deref().map_or_else(|| d.title.clone(), file_name),
            family: if d.font.family_name.trim().is_empty() { d.title.clone() } else { d.font.family_name.clone() },
            path: d.path.clone(),
            font: Some(Arc::clone(&d.font)),
            command: (active != Some(d.id)).then(|| CommandRef::with_params("document.activate", json!({ "index": index }))),
        })
        .collect();
    out.sort_by_key(|font| font.command.is_some());
    let closed = app.recent_files.there().map(Path::new).filter(|path| !documents.iter().any(|d| d.path.as_deref() == Some(*path)));
    out.extend(closed.map(|path| Yours {
        which: Which::File(path.to_path_buf()),
        name: file_name(path),
        family: path.file_stem().map_or_else(|| file_name(path), |n| n.to_string_lossy().into_owned()),
        path: Some(path.to_path_buf()),
        font: None,
        command: Some(CommandRef::with_params(OPEN_RECENT, json!({ "path": path.to_string_lossy() }))),
    }));
    out
}

fn show(font: &Yours, cx: &mut PlaceCx<'_>) {
    match &font.command {
        Some(command) => cx.fire(command.clone()),
        None => cx.go(super::edit::DEF.id, Value::Null),
    }
}

/// A font of the list: `sample` or its name in its own letters, `high` points in size, and under it which file it is. Until
/// its letters are there, and when it lacks them, the words stand in the face of the window, quiet.
fn row(
    ui: &mut Ui,
    ink: &Ink,
    words: &StartWords,
    (nth, on): (usize, bool),
    yours: &Yours,
    shown: Option<(&str, Option<&Line>)>,
    (sample, high): (&str, f32),
) -> Response {
    let look = Look::of(ui);
    let (line, under) = (high * LINE, size::line(UNDER));
    let rect = ui.allocate_space(vec2(ui.available_width(), (2.0 * gap::M + line + under).ceil() + 1.0)).1;
    let mut response = kit::press_on(ui, rect, ui.scope_id().with(("font", nth)), &yours.name, true, on);
    if let Some(path) = &yours.path {
        response = response.on_hover_text(path.to_string_lossy().into_owned());
    }
    if on || response.hovered() {
        ui.painter().rect_filled(rect, 0.0, if on { look.soft } else { look.band });
    }
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
    kit::controls::focus_ring(ui, &response, rect.shrink(gap::XS), look);

    let (left, top, width) = (rect.left() + gap::L, rect.top() + gap::M, rect.width() - 2.0 * gap::L);
    let family = shown.map(|(family, _)| family).filter(|family| !family.trim().is_empty()).unwrap_or(&yours.family);
    if let Some(set) = shown.and_then(|(_, line)| line) {
        let scale = high / set.em as f32;
        let inside = rect.with_max_x(rect.right() - gap::L);
        let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(inside));
        for (letter, at) in &set.letters {
            ink.letter(&clip, letter, pos2(left + *at as f32 * scale, top + line * BASELINE), scale, look.ink);
        }
    } else {
        let text = if sample.is_empty() { family } else { sample };
        kit::lay_line(ui, pos2(left, top + line / 2.0), text, font(high), look.quiet, width);
    }
    let file = if yours.path.is_some() { yours.name.as_str() } else { words.not_saved.as_str() };
    let mut about: Vec<&str> = Vec::new();
    about.extend((!sample.is_empty()).then_some(family));
    about.push(file);
    about.extend(yours.font.is_some().then_some(words.now.as_str()));
    kit::lay_line(ui, pos2(left, top + line + under / 2.0), &about.join(" · "), font(part::TEXT), look.quiet, width);
    response
}

impl Start {
    fn pick(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        match Picking::new(cx) {
            Ok(picking) => self.picking = Some(picking),
            Err(error) => cx.say(error),
        }
        ui.ctx().request_repaint();
    }

    fn close(&mut self, ui: &Ui) {
        self.picking = None;
        ui.ctx().request_repaint();
    }

    /// Makes the font: with what was picked, else the one with the basic letters.
    fn make(&mut self, cx: &mut PlaceCx<'_>) {
        if let Some(picking) = &mut self.picking
            && picking.count() > 0
        {
            cx.ask(MADE, NEW_FROM_GLYPH_SETS, picking.params());
        } else {
            self.picking = None;
            cx.fire(CommandRef::new("file.new"));
        }
    }

    /// What was picked, over the page at the left; a press takes it out.
    fn picked(&mut self, ui: &mut Ui, words: &StartWords, cx: &mut PlaceCx<'_>) {
        let Some(picking) = &mut self.picking else { return };
        let count = picking.count();
        let label = if count > 0 { words.make_count.as_str().replace("{count}", &count.to_string()) } else { words.make.as_str().to_string() };
        let rect = one(ui);
        let make = Button::new(&label).main().show(ui, rect).clicked();
        ui.add_space(gap::L);
        let mut out = None;
        for pick in picking.picks().to_vec() {
            let count = picking.count_of(&pick).to_string();
            let row = ui.push_id(&pick, |ui| kit::row(ui, Some(Icon::Close), picking.name(&pick), &count, false)).inner;
            if row.clicked() {
                out = Some(pick);
            }
        }
        if let Some(pick) = out {
            picking.toggle(pick);
            ui.ctx().request_repaint();
        }
        if make {
            self.make(cx);
        }
    }

    /// The ways to a font that is not in the list.
    fn column(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &StartWords) {
        let rect = one(ui);
        if Button::new(words.new.as_str()).icon(Icon::FontNew).main().key("Ctrl N").show(ui, rect).clicked() {
            self.make(cx);
        }
        ui.add_space(gap::S);
        let rect = one(ui);
        if Button::new(words.open.as_str()).icon(Icon::Folder).key("Ctrl O").show(ui, rect).clicked() {
            cx.fire(CommandRef::new("file.open"));
        }
        ui.add_space(gap::S);
        let rect = one(ui);
        if Button::new(words.sets.as_str()).show(ui, rect).clicked() {
            self.pick(ui, cx);
        }
    }

    /// The row over the list: what the fonts are shown with, and how large.
    fn head(&mut self, ui: &mut Ui, rect: Rect, words: &StartWords) {
        let look = Look::of(ui);
        ui.painter().rect_filled(rect, 0.0, look.pane);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, look.rule());
        let inside = Rect::from_center_size(rect.center(), vec2((rect.width() - 2.0 * gap::S).max(0.0), part::field()));
        let title = kit::lay(ui.painter(), words.recent.as_str(), bold(part::TITLE), look.text).size().x;
        let all = SAMPLE + gap::S + SIZE;
        let fields = all.min((inside.width() - title - gap::L).max(inside.width() * FIELDS_SHARE));
        kit::lay_line(ui, inside.left_center(), words.recent.as_str(), bold(part::TITLE), look.text, inside.width() - fields - gap::S);
        let size_at = inside.with_min_x(inside.right() - fields * SIZE / all);
        let sample_at = Rect::from_x_y_ranges(inside.right() - fields..=size_at.left() - gap::S, inside.y_range());

        let name = words.sample.as_str();
        if let Some(text) = Text::new(name, Some(self.sample.as_str())).placeholder(name).icon(Icon::Type).show(ui, sample_at) {
            self.sample = text.chars().take(MAX_TEXT).collect();
        }
        let number = Number::new(words.size.as_str(), Some(self.size)).unit("pt").range(SIZES).decimals(0);
        match Slider::new(number).usual(USUAL_SIZE, words.reset.as_str()).show_in(ui, size_at) {
            Some(Turn::Begin) => self.size_before = Some(self.size),
            Some(Turn::To(to) | Turn::Done(to) | Turn::Put(to)) => self.size = to,
            Some(Turn::Back) => self.size = self.size_before.take().unwrap_or(self.size),
            None => {}
        }
    }

    /// The fonts one can go on with.
    fn list(&mut self, ui: &mut Ui, rect: Rect, cx: &mut PlaceCx<'_>, words: &StartWords) {
        let look = Look::of(ui);
        let fonts = fonts(cx.old_window());
        self.at = self.at.min(fonts.len().saturating_sub(1));
        let wanted: Vec<_> = fonts.iter().map(|f| (f.which.clone(), f.font.clone())).collect();
        self.faces.keep(cx.old_window(), ui.ctx(), &wanted);
        self.some = !fonts.is_empty();
        if fonts.is_empty() {
            let at = rect.center() - vec2(0.0, gap::XL);
            let title = say(ui, at, Align2::CENTER_CENTER, words.none.as_str(), bold(size::TITLE), look.text);
            say(ui, title.center_bottom() + vec2(0.0, gap::M), Align2::CENTER_TOP, words.none_note.as_str(), font(size::TEXT), look.quiet);
            return;
        }
        let sample = if self.sample.trim().is_empty() { "" } else { self.sample.as_str() };
        kit::part(ui, rect, "fonts", Layout::top_down(Align::Min), |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for (nth, yours) in fonts.iter().enumerate() {
                    let on = nth == self.at;
                    let shown = self.faces.shown(&yours.which, sample);
                    let response = row(ui, cx.ink, words, (nth, on), yours, shown, (sample, self.size as f32));
                    if on && std::mem::take(&mut self.reveal) {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        self.at = nth;
                        show(yours, cx);
                    }
                }
            });
        });
    }
}

impl Place for Start {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        // The page of sets and languages has a row with its name, and what was picked at the right.
        let page = self.picking.is_some();
        Parts { options: page, left: false, right: page, weights: false }
    }

    fn options(&mut self, ui: &mut Ui, _: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<StartWords>();
        let look = Look::of(ui);
        let galley = kit::lay(ui.painter(), words.picking.as_str(), bold(size::TEXT), look.text);
        let rect = ui.allocate_space(galley.size()).1;
        ui.painter().galley(rect.min, galley, look.text);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if kit::button(ui, words.close.as_str(), false, true).clicked() {
                self.close(ui);
            }
        });
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<StartWords>();
        let look = Look::of(ui);
        let whole = ui.max_rect();
        let enter = self.picking.as_mut().map(|picking| picking.page(ui, cx.slot.with("find a set"), &words));
        match enter {
            Some(true) => self.make(cx),
            Some(false) => {}
            None => {
                let edge = whole.left() + COLUMN.min(whole.width() * COLUMN_SHARE);
                let (column, rest) = (whole.with_max_x(edge), whole.with_min_x(edge));
                ui.painter().rect_filled(column, 0.0, look.pane);
                ui.painter().vline(edge - 0.5, column.y_range(), look.rule());
                kit::part(ui, column.shrink2(vec2(gap::M, gap::L)), "column", Layout::top_down(Align::Min), |ui| self.column(ui, cx, &words));
                let under = rest.top() + size::options().min(rest.height());
                self.head(ui, rest.with_max_y(under), &words);
                self.list(ui, rest.with_min_y(under), cx, &words);
            }
        }
        if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) {
            ui.painter().rect_filled(whole, 0.0, look.soft);
            ui.painter().rect_stroke(whole.shrink(gap::M), look.radius_menu, egui::Stroke::new(2.0, look.hold), egui::StrokeKind::Inside);
            say(ui, whole.center(), Align2::CENTER_CENTER, words.dropping.as_str(), bold(size::TITLE), look.text);
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<StartWords>();
        inset(ui, gap::L, |ui| {
            ui.add_space(gap::L);
            self.picked(ui, &words, cx);
        });
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<StartWords>();
        let mut keys = Vec::new();
        if let Some(picking) = &self.picking {
            if !picking.picks().is_empty() {
                keys.push(Hint::new("Enter", words.key_new.as_str()));
            }
            keys.push(Hint::new("Esc", words.key_close.as_str()));
            return keys;
        }
        if self.some {
            keys.push(Hint::new("↑ ↓", words.key_choose.as_str()));
            keys.push(Hint::new("Enter", words.key_open.as_str()));
        }
        keys.push(Hint::new("N", words.key_new.as_str()));
        keys.push(Hint::new("O", words.key_file.as_str()));
        keys
    }

    fn close_page(&mut self) -> bool {
        self.picking.take().is_some()
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if !press.mods.is_none() {
            return false;
        }
        if let Some(picking) = &self.picking {
            // The page has the keyboard until it closes.
            let some = !picking.picks().is_empty();
            match press.key {
                Key::Escape => self.close(ui),
                Key::Enter if some && !press.repeat => self.make(cx),
                _ => {}
            }
            return true;
        }
        match press.key {
            Key::ArrowDown | Key::ArrowUp => {
                self.at = if press.key == Key::ArrowDown { self.at.saturating_add(1) } else { self.at.saturating_sub(1) };
                self.reveal = true;
            }
            Key::Enter if !press.repeat => {
                if let Some(yours) = fonts(cx.old_window()).get(self.at) {
                    show(yours, cx);
                }
            }
            Key::N if !press.repeat => self.make(cx),
            Key::O if !press.repeat => cx.fire(CommandRef::new("file.open")),
            _ => return false,
        }
        true
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if tag != MADE || out.is_err() {
            return;
        }
        // The new font is the one that shows by now: it follows the languages it was made for.
        let languages = self.picking.take().map(|picking| picking.picked_languages()).unwrap_or_default();
        for key in languages.iter().rev() {
            cx.languages.used(key);
        }
        if !languages.is_empty() {
            cx.languages.choose(languages);
            cx.languages.renew();
        }
    }

    fn hidden(&mut self) {
        self.faces.clear();
    }

    fn save(&self) -> Value {
        json!({ "size": self.size })
    }

    fn restore(&mut self, state: &Value) {
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = size.clamp(*SIZES.start(), *SIZES.end());
        }
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        vec![("start.text", json!(self.sample))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if let Some(text) = value.as_str().filter(|_| part == "start.text") {
            self.sample = text.chars().take(MAX_TEXT).collect();
        }
    }

    /// The list of recent files is refreshed with the menus.
    fn uses_old_models(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests;
