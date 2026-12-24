//! Start: the fonts one worked on, a new one, and opening a file. The one place that shows without a font: the frame
//! goes here when the last one closes, and on to the letters when one opens (`frame::Places::read`).
//!
//! A font dropped anywhere on the window opens (`app/open.rs`). [`pick`] is the page that begins a font with ready-made
//! sets and languages. Such a font opens in Glyphs, as every font without a drawn letter does: one picks there what to
//! draw first, and in Edit a word of it would be empty.

pub mod pick;

use std::path::Path;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Key, Layout, Rect, Response, ScrollArea, Ui, pos2, vec2};
use glyphcraft_model::{Font, Glyph, axes};
use serde_json::{Value, json};

use self::pick::Picking;
use super::kit::{self, Hint, Icon, say};
use super::shared::scripts::{is_drawn, plain_script_of};
use super::shared::store::Drawn;
use super::tokens::{Look, bold, font, gap, size};
use super::{Parts, Place, PlaceCx, PlaceDef, Press, inset};
use crate::app::GlyphCraftApp;
use crate::app::document_menu::OPEN_RECENT;
use crate::shell::start::NEW_FROM_GLYPH_SETS;

craft::ui::words! {
    /// The words of Start.
    pub struct StartWords {
        /// The place's name in the bar.
        title: "glyphcraftPlaceStart.title" = "Start";
        yours: "glyphcraftPlaceStart.yours" = "Your fonts";
        new: "glyphcraftPlaceStart.new" = "New font";
        new_note: "glyphcraftPlaceStart.newNote" = "An empty font with the basic letters. The name can wait.";
        begin: "glyphcraftPlaceStart.begin" = "Or begin with";
        sets: "glyphcraftPlaceStart.sets" = "Sets and languages…";
        open: "glyphcraftPlaceStart.open" = "Open a file…";
        folder: "glyphcraftPlaceStart.folder" = "Open a folder…";
        drop: "glyphcraftPlaceStart.drop" = "You can also drop a font anywhere here.";
        dropping: "glyphcraftPlaceStart.dropping" = "Drop it to open it";
        now: "glyphcraftPlaceStart.now" = "Open now";
        not_saved: "glyphcraftPlaceStart.notSaved" = "Not saved yet";
        none: "glyphcraftPlaceStart.none" = "No fonts yet";
        none_note: "glyphcraftPlaceStart.noneNote" = "Fonts you open or save are listed here.";
        // The page of sets and languages.
        picking: "glyphcraftPlaceStart.picking" = "Sets and languages";
        find: "glyphcraftPlaceStart.find" = "A set or a language";
        /// The button that makes a font with so many letters.
        new_count: "glyphcraftPlaceStart.newCount" = "New font  {count}";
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
    group: None,
    shows: |_| true,
    make: || Box::new(Start::default()),
};

/// A row with letters of its font, and one with a name only.
const ROW: f32 = 112.0;
const SHORT: f32 = 60.0;
/// The widest the list gets, and the part of it at the right where a font's name and folder stand.
const LIST: f32 = 1050.0;
const ABOUT: f32 = 0.32;
/// The size of the letters that show an open font, and how many there are.
const LETTERS: f32 = 82.0;
const FEW: usize = 8;
/// The size of the name of a font that is not open.
const NAME: f32 = 22.0;
/// What the answer to New from Glyph Sets is known by.
const MADE: &str = "made";

#[derive(Default)]
pub struct Start {
    /// The row one chose with the arrows or a press.
    at: usize,
    /// Bring it into view in the next pass.
    reveal: bool,
    /// There are fonts to choose from.
    some: bool,
    /// The letters of the open fonts, made once per change of a font.
    words: Vec<(Arc<Font>, Option<Word>)>,
    /// The page of sets and languages, while it shows.
    picking: Option<Picking>,
}

/// The letters that show an open font.
struct Word {
    /// The letters with their places, in font units.
    letters: Vec<(Drawn, f64)>,
    width: f64,
    em: f64,
}

/// The first few drawn letters of `font`, each of its scripts with its share; what else is drawn when these are none.
/// Accented letters are left out: they would fill the row with one letter.
fn first_letters(font: &Font) -> Vec<&Glyph> {
    let mut scripts: Vec<(&str, Vec<&Glyph>)> = Vec::new();
    let mut others: Vec<&Glyph> = Vec::new();
    for glyph in font.glyphs.iter().filter(|g| is_drawn(g)) {
        let glyph: &Glyph = glyph;
        let Some(code) = glyph.unicodes.first().copied() else { continue };
        let Some(script) = char::from_u32(code).and_then(plain_script_of) else {
            if others.len() < FEW {
                others.push(glyph);
            }
            continue;
        };
        let at = scripts.iter().position(|(s, _)| *s == script);
        if let Some((_, list)) = at.and_then(|i| scripts.get_mut(i)) {
            if list.len() < FEW {
                list.push(glyph);
            }
        } else if scripts.len() < FEW {
            scripts.push((script, vec![glyph]));
        }
    }
    if scripts.is_empty() {
        return others;
    }
    // The scripts take turns until the row is full, and each keeps its letters together.
    let turns = (0..FEW).flat_map(|turn| scripts.iter().enumerate().filter(move |(_, (_, l))| turn < l.len()).map(|(i, _)| i));
    let mut shares = vec![0; scripts.len()];
    for script in turns.take(FEW) {
        if let Some(share) = shares.get_mut(script) {
            *share += 1;
        }
    }
    scripts.iter().zip(shares).flat_map(|((_, list), share)| list.iter().copied().take(share)).collect()
}

impl Word {
    /// `None` while hardly anything is drawn.
    fn of(font: &Font) -> Option<Word> {
        let master = &axes::origin(font).or(font.masters.first())?.id;
        let mut width = 0.0;
        let place = |d: Drawn| {
            let at = width;
            width += d.width;
            (d, at)
        };
        let drawn = first_letters(font).into_iter().map(|g| Drawn::of(font, g, master)).filter(|d| d.bounds.is_some());
        let letters: Vec<(Drawn, f64)> = drawn.map(place).collect();
        (!letters.is_empty()).then(|| Word { letters, width, em: f64::from(font.units_per_em.max(1)) })
    }
}

/// A font of the list.
struct Yours {
    name: String,
    /// Its folder; empty for a font that is in no file.
    folder: String,
    /// The font, while it is open.
    font: Option<Arc<Font>>,
    /// What shows it; `None` for the font the window already has.
    command: Option<CommandRef>,
}

/// The open fonts, the active one first, then the recent files that are still there.
fn fonts(app: &GlyphCraftApp) -> Vec<Yours> {
    let folder = |path: &Path| path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let documents = app.session.documents();
    let active = app.session.active().map(|d| d.id);
    let mut out: Vec<Yours> = documents
        .iter()
        .enumerate()
        .map(|(index, d)| Yours {
            name: d.title.clone(),
            folder: d.path.as_deref().map(folder).unwrap_or_default(),
            font: Some(Arc::clone(&d.font)),
            command: (active != Some(d.id)).then(|| CommandRef::with_params("document.activate", json!({ "index": index }))),
        })
        .collect();
    out.sort_by_key(|font| font.command.is_some());
    let closed = app.recent_files.there().map(Path::new).filter(|path| !documents.iter().any(|d| d.path.as_deref() == Some(*path)));
    out.extend(closed.map(|path| Yours {
        name: path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy()).into_owned(),
        folder: folder(path),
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

/// The one button of the page that is filled with the accent.
fn main_button(ui: &mut Ui, words: &str) -> Response {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), size::control() + gap::M)).1;
    let response = kit::press(ui, rect, ui.scope_id().with(("main", words)), words, true);
    ui.painter().rect_filled(rect, look.radius, look.hold);
    kit::controls::focus_ring(ui, &response, rect, look);
    say(ui, rect.center(), Align2::CENTER_CENTER, words, bold(size::TEXT), look.on_hold);
    response
}

/// Quiet words over as many lines as they need.
fn note(ui: &mut Ui, words: &str) {
    let look = Look::of(ui);
    let galley = ui.painter().layout(words.to_string(), font(size::SMALL), look.quiet, ui.available_width());
    let rect = ui.allocate_space(galley.size()).1;
    ui.painter().galley(rect.min, galley, look.quiet);
}

/// A font of the list: a few of its letters, or its name when it is not open, and beside it what it is called and where it is.
fn row(ui: &mut Ui, cx: &PlaceCx<'_>, words: &StartWords, nth: usize, yours: &Yours, word: Option<&Word>, on: bool) -> Response {
    let look = Look::of(ui);
    let rect = ui.allocate_space(vec2(ui.available_width(), if word.is_some() { ROW } else { SHORT })).1;
    let response = kit::press_on(ui, rect, ui.scope_id().with(("font", nth)), &yours.name, true, on);
    if on || response.hovered() {
        ui.painter().rect_filled(rect, look.radius_menu, if on { look.soft } else { look.band });
    }
    let (x, middle) = (rect.left() + gap::L, rect.center().y);
    let about = rect.right() - rect.width() * ABOUT;
    let room = about - x - gap::XL;
    let width = rect.right() - gap::L - about;
    let under = if yours.folder.is_empty() { words.not_saved.as_str() } else { yours.folder.as_str() };
    if let Some(word) = word {
        // A long word is set smaller, so that it fits.
        let scale = (LETTERS / word.em as f32).min(room.max(1.0) / (word.width as f32).max(1.0));
        let clip = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        for (letter, at) in &word.letters {
            cx.ink.letter(&clip, letter, pos2(x + *at as f32 * scale, middle + LETTERS * 0.24), scale, look.ink);
        }
        kit::lay_line(ui, pos2(about, middle - 20.0), &yours.name, bold(size::TITLE), look.text, width);
        kit::lay_line(ui, pos2(about, middle), under, font(size::SMALL), look.quiet, width);
        kit::lay_line(ui, pos2(about, middle + 20.0), words.now.as_str(), font(size::SMALL), look.quiet, width);
    } else {
        let end = if yours.font.is_some() { words.now.as_str() } else { "" };
        kit::lay_line(ui, pos2(x, middle), &yours.name, font(NAME), look.text, room);
        kit::lay_line(ui, pos2(about, if end.is_empty() { middle } else { middle - 10.0 }), under, font(size::SMALL), look.quiet, width);
        kit::lay_line(ui, pos2(about, middle + 10.0), end, font(size::SMALL), look.quiet, width);
    }
    response
}

impl Start {
    /// Brings the letters in line with the open fonts.
    fn set_words(&mut self, fonts: &[Yours]) {
        let mut old = std::mem::take(&mut self.words);
        for font in fonts.iter().filter_map(|f| f.font.as_ref()) {
            let kept = old.iter().position(|(seen, _)| Arc::ptr_eq(seen, font)).map(|i| old.swap_remove(i));
            self.words.push(kept.unwrap_or_else(|| (Arc::clone(font), Word::of(font))));
        }
    }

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
        let label = if count > 0 { words.new_count.as_str().replace("{count}", &count.to_string()) } else { words.new.as_str().to_string() };
        let make = main_button(ui, &label).clicked();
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

    /// The fonts one can go on with.
    fn list(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &StartWords) {
        let look = Look::of(ui);
        let whole = ui.max_rect();
        let fonts = fonts(cx.old_window());
        self.at = self.at.min(fonts.len().saturating_sub(1));
        self.set_words(&fonts);
        self.some = !fonts.is_empty();
        if fonts.is_empty() {
            let at = whole.center() - vec2(0.0, 40.0);
            let title = say(ui, at, Align2::CENTER_CENTER, words.none.as_str(), bold(size::TITLE), look.text);
            say(ui, title.center_bottom() + vec2(0.0, gap::M), Align2::CENTER_TOP, words.none_note.as_str(), font(size::TEXT), look.quiet);
            return;
        }
        let width = (whole.width() - 2.0 * gap::XL).min(LIST);
        let list = Rect::from_min_size(pos2(whole.center().x - width / 2.0, whole.top()), vec2(width, whole.height()));
        kit::part(ui, list, "fonts", Layout::top_down(Align::Min), |ui| {
            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, gap::XS);
                ui.add_space(gap::M);
                for (nth, yours) in fonts.iter().enumerate() {
                    let seen = yours.font.as_ref().and_then(|f| self.words.iter().find(|(w, _)| Arc::ptr_eq(w, f)));
                    let word = seen.and_then(|(_, word)| word.as_ref());
                    let response = row(ui, cx, words, nth, yours, word, nth == self.at);
                    if nth == self.at && std::mem::take(&mut self.reveal) {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        self.at = nth;
                        show(yours, cx);
                    }
                }
                ui.add_space(gap::M);
            });
        });
    }
}

impl Place for Start {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { options: true, left: false, right: true, weights: false }
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<StartWords>();
        let look = Look::of(ui);
        let title = if self.picking.is_some() { &words.picking } else { &words.yours };
        let galley = kit::lay(ui.painter(), title.as_str(), bold(size::TEXT), look.text);
        let rect = ui.allocate_space(galley.size()).1;
        ui.painter().galley(rect.min, galley, look.text);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if self.picking.is_some() {
                if kit::button(ui, words.close.as_str(), false, true).clicked() {
                    self.close(ui);
                }
            } else if kit::button(ui, words.open.as_str(), false, true).clicked() {
                cx.fire(CommandRef::new("file.open"));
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
            None => self.list(ui, cx, &words),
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
            if self.picking.is_some() {
                self.picked(ui, &words, cx);
                return;
            }
            if main_button(ui, words.new.as_str()).clicked() {
                self.make(cx);
            }
            ui.add_space(gap::S);
            note(ui, words.new_note.as_str());
            ui.add_space(gap::XL);
            let look = Look::of(ui);
            let head = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
            say(ui, head.left_center(), Align2::LEFT_CENTER, words.begin.as_str(), bold(size::TEXT), look.text);
            if kit::row(ui, None, words.sets.as_str(), "", false).clicked() {
                self.pick(ui, cx);
            }
            if kit::row(ui, None, words.folder.as_str(), "", false).clicked() {
                cx.fire(CommandRef::new("file.openFolder"));
            }
            ui.add_space(gap::XL);
            note(ui, words.drop.as_str());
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

    /// The list of recent files is refreshed with the menus.
    fn uses_old_models(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests;
