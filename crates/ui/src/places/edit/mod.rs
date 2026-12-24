//! Edit: one canvas with the person's texts, and tools that act on them (`docs/ui-canvas.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`texts`] | the texts, the strip, their undo steps, what a save keeps |
//! | [`lay`] | where every line, letter and gap stands |
//! | [`eye`] | the view: the one way between the canvas and the screen |
//! | [`hit`] | what a point is on |
//! | [`tool`] | what a tool is, and the list of them |
//! | [`color`] | colors: the layer one draws on, the palettes, letters painted in color |
//! | [`frame`] | the dock around the canvas: the rail and the panels |
//! | [`outline`], [`typing`], [`space`], [`kern`], [`hand`] | the tools |
//!
//! [`Canvas`] is what every tool works on, [`Edit`] the place: it lays the canvas out, paints it, and hands events to the
//! tool that is on.

pub mod color;
pub mod eye;
pub mod frame;
pub mod hand;
pub mod hit;
pub mod kern;
pub mod lay;
pub mod layers;
pub mod outline;
mod pane;
pub mod space;
pub mod texts;
pub mod tool;
pub mod typing;

use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Affine, Rect as Area};
use craft::ui::runtime::env::Env;
use egui::{Align2, Event, Id, Key, Modifiers, Painter, PointerButton, Pos2, Rect, Response, Stroke, Ui, vec2};
use glyphcraft_engine::color::layers::{GlyphColor, glyph_color};
use glyphcraft_engine::{DocState, font_record};
use glyphcraft_model::Font;
use glyphcraft_textlayout::Item;
use serde_json::{Map, Value, json};

use self::eye::Eye;
use self::hit::Hit;
use self::lay::{Laid, Letter, Line};
use self::texts::{At, Offer, RECORD, Spot, Stack, Text, TextId};
use self::tool::{Phase, Pointer, TOOLS, Tool};
use super::kit::text::say_on;
use super::kit::{self, Hint};
use super::shared::doc::{Doc, MAX_TEXT};
use super::shared::ink::Ink;
use super::shared::letters::Letters;
use super::shared::pan::{self, Move};
use super::shared::rulers;
use super::shared::scripts;
use super::shared::store::View;
use super::shared::weights::Weight;
use super::shared::words::Words;
use super::tokens::{Look, font, gap, size};
use super::{Place, PlaceCx, PlaceDef, Press};
use crate::app::catalog::SELECT_TOOL;
use crate::app::timing::time;
use crate::canvas::color::swatch;
use crate::canvas::text::TEXT_TOOL;

craft::ui::words! {
    /// The words of Edit.
    pub struct EditWords {
        /// The place's name in the bar.
        title: "glyphcraftEdit.title" = "Edit";
        keep: "glyphcraftEdit.keep" = "Keep";
        close: "glyphcraftEdit.close" = "Close";
        select: "glyphcraftEdit.select" = "Select";
        pen: "glyphcraftEdit.pen" = "Pen";
        pencil: "glyphcraftEdit.pencil" = "Draw by hand";
        shapes: "glyphcraftEdit.shapes" = "Rectangle, oval";
        measure: "glyphcraftEdit.measure" = "Measure";
        text: "glyphcraftEdit.text" = "Text";
        space: "glyphcraftEdit.space" = "Space";
        kern: "glyphcraftEdit.kern" = "Kern";
        hand: "glyphcraftEdit.hand" = "Move the view";
        new_line: "glyphcraftEdit.newLine" = "new line";
        this_text: "glyphcraftEdit.thisText" = "This text";
        size: "glyphcraftEdit.size" = "Size";
        line_spacing: "glyphcraftEdit.lineSpacing" = "Line spacing";
        weight: "glyphcraftEdit.weight" = "Weight";
        height_lines: "glyphcraftEdit.heightLines" = "Height lines";
        in_color: "glyphcraftEdit.inColor" = "In color";
        move_up: "glyphcraftEdit.moveUp" = "Move up";
        move_down: "glyphcraftEdit.moveDown" = "Move down";
        remove: "glyphcraftEdit.remove" = "Remove text";
        new_text: "glyphcraftEdit.newText" = "New text";
        no_number: "glyphcraftEdit.noNumber" = "Not a number";
        full: "glyphcraftEdit.full" = "No room for another text";
        /// How the lines of a stroke meet and end, and where it lies.
        join: "glyphcraftEdit.join" = "Join and ends";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "edit",
    title: |ui| Env::of(ui).words::<EditWords>().title.as_str().to_string(),
    key: Some(Key::E),
    group: Some("letters"),
    shows: |facts| facts.letters,
    make: || Box::new(Edit::default()),
};

/// The size of a first text, in points per em.
const FIRST: f32 = 120.0;
/// Height lines have their names from this size on, and this far apart, in points on the screen.
const NAMES_FROM: f64 = 70.0;
const NAMES_APART: f32 = 11.0;
/// The room a thing that is brought into view gets around it, on the canvas.
const AIR: f64 = 24.0;
/// The points per em on the screen a letter has after one came near to it.
const NEAR: f64 = 320.0;

/// What [`Canvas::laid`] was made from.
struct From {
    font: Arc<Font>,
    weights: Rc<Vec<Weight>>,
    texts: u64,
}

/// The canvas: the texts, where they stand, the view, and the held letter.
#[derive(Default)]
pub struct Canvas {
    pub stack: Stack,
    pub laid: Rc<Laid>,
    pub eye: Eye,
    held: Option<Spot>,
    from: Option<From>,
    /// `laid` need not be made again in the next pass.
    whole: bool,
    /// The letter and the weight the window was told last, to notice when it changes them.
    told: Option<(Arc<str>, usize)>,
    /// The view from before the strip came.
    before: Option<Eye>,
    /// What has the keyboard while the paper does.
    pub paper: Option<Id>,
    /// What the Layers panel and the drawing share.
    pub layers: layers::Layers,
    /// Whether a text has letters with colors, as it was laid out.
    colors: Option<(Rc<Laid>, TextId, bool)>,
}

impl Canvas {
    /// The held letter and its line. Kern's gap hangs on it ([`Line::gap_of`]), and so does the letter open for drawing.
    pub fn held(&self) -> Option<(&Line, &Letter)> {
        let (line, letter) = self.laid.find(self.held?)?;
        let line = self.laid.lines.get(line)?;
        Some((line, line.letters.get(letter)?))
    }

    pub fn held_spot(&self) -> Option<Spot> {
        self.held
    }

    /// The points an em of a line takes on the screen. What can be done to a letter there hangs on this and not on the
    /// scale, which says nothing without the units per em.
    pub fn points(&self, line: &Line) -> f64 {
        line.view.em() * line.scale * self.eye.zoom
    }

    /// Zooms in on the held letter, which stays where it is on the screen as far as the paper has room for it.
    pub fn approach(&mut self) {
        let Some((line, letter)) = self.held() else { return };
        let (points, area) = (self.points(line), letter_area(line, letter));
        let middle = self.eye.to_screen(area.center());
        if points > 0.0 && points < NEAR {
            self.eye.grow(NEAR / points, middle);
        }
        self.reveal(area);
    }

    /// The text one works in: that of the held letter, else the first one.
    pub fn text(&self) -> Option<&Text> {
        self.held.and_then(|spot| self.stack.get(spot.text)).or_else(|| self.stack.texts().next())
    }

    /// Holds a letter. The window goes to it and to the weight of its line; that ends a change that is open for another.
    pub fn hold(&mut self, spot: Spot, cx: &mut PlaceCx<'_>) {
        self.held = Some(spot);
        let Some((name, weight)) = self.held().map(|(line, letter)| (Arc::clone(&letter.name), line.view.weight)) else { return };
        if !name.is_empty() {
            cx.hold(&name);
        }
        cx.hold_weight(weight);
        self.tell(cx);
    }

    fn tell(&mut self, cx: &PlaceCx<'_>) {
        self.told = Some((Arc::clone(&cx.focus.glyph), cx.focus.weight));
    }

    /// Holds the letter `name` where a text has it: in the text one works in, else in the first one from the top.
    pub fn go(&mut self, name: &str, cx: &mut PlaceCx<'_>) -> bool {
        if self.held().is_some_and(|(_, letter)| &*letter.name == name) {
            return true;
        }
        let laid = Rc::clone(&self.laid);
        let now = self.text().map(|text| text.id);
        let find = |here: bool| {
            let mut lines = laid.lines.iter().filter(|line| (Some(line.text) == now) == here);
            lines.find_map(|line| Some((line.spot(line.letters.iter().position(|l| &*l.name == name)?)?, line.area())))
        };
        let Some((spot, area)) = find(true).or_else(|| find(false)) else { return false };
        self.hold(spot, cx);
        self.reveal(area);
        true
    }

    /// Brings a part of the canvas into view, moving as little as needed.
    pub fn reveal(&mut self, area: Area) {
        self.eye.show(area.inflate(AIR, AIR));
    }

    /// A text that looks like the one worked in.
    pub fn like(&self, items: Vec<Item>, cx: &PlaceCx<'_>) -> Text {
        let doc = &cx.view.doc;
        let now = self.text();
        let at = self.held().map(|(line, _)| line.view.weight).or(now.and_then(|text| text.at.find(&doc.weights)));
        let at = doc.weights.get(at.unwrap_or(cx.focus.weight)).map(At::of).unwrap_or_default();
        Text::new(items, at, now.map_or(FIRST, |text| text.size))
    }

    /// Puts a text into the strip in the place of the last one, holds its letter and shows it. The person's texts stay as
    /// and where they are.
    pub fn offer(&mut self, offer: Offer, cx: &mut PlaceCx<'_>) {
        if self.stack.strip().is_none() {
            self.before = Some(self.eye);
        }
        let spot = self.stack.offer(offer);
        self.lay(cx);
        if let Some(spot) = spot {
            self.hold(spot, cx);
        }
        let strip = self.stack.strip().map(|offer| offer.text.id);
        if let Some(block) = self.laid.blocks.first().filter(|b| Some(b.text) == strip) {
            let lines = self.laid.lines.get(block.lines.clone()).unwrap_or_default();
            let wide = lines.iter().map(Line::area).reduce(|a, b| a.union(b)).unwrap_or_default();
            self.reveal(Area::new(wide.x0, block.top, wide.x1, block.bottom));
        }
    }

    /// Offers the letter `name` between the letters it is judged by.
    pub fn offer_letter(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let around: Vec<Arc<str>> = scripts::beside(&doc, name).into_iter().flatten().collect();
        let mut names: Vec<&Arc<str>> = around.iter().flat_map(|a| [a, name, a]).collect();
        if names.is_empty() {
            names.push(name);
        }
        let hold = names.iter().position(|n| *n == name);
        let text = self.like(names.into_iter().map(|n| item(&doc, n)).collect(), cx);
        self.offer(Offer { by: "letter", name: doc.show(name), text, hold }, cx);
    }

    /// The offered text becomes the person's.
    pub fn keep(&mut self, cx: &mut PlaceCx<'_>) {
        let depth = depth(cx);
        if self.stack.keep(depth).is_some() {
            self.before = None;
        }
    }

    /// The strip goes, and the view back to where it was before.
    pub fn close(&mut self, cx: &mut PlaceCx<'_>) {
        if self.stack.close().is_none() {
            return;
        }
        if let Some(before) = self.before.take() {
            self.eye = Eye { paper: self.eye.paper, ..before };
        }
        self.lay(cx);
        if self.held().is_none() {
            let first = self.laid.lines.iter().find_map(|line| line.spot(line.letters.iter().position(Letter::stands)?));
            self.held = None;
            if let Some(spot) = first {
                self.hold(spot, cx);
            }
        }
    }

    /// Changes the words of a text and lays it out, so that the letters can be read at once.
    pub fn write(&mut self, id: TextId, cx: &mut PlaceCx<'_>, change: impl FnOnce(&mut Text)) {
        let depth = depth(cx);
        self.stack.write(id, depth, change);
        self.lay(cx);
    }

    /// An empty text under the person's others, that looks like the one worked in. `None` when the canvas is full.
    pub fn new_text(&mut self, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        let depth = depth(cx);
        let text = self.like(Vec::new(), cx);
        let id = self.stack.add(depth, text, None)?;
        self.lay(cx);
        if let Some(block) = self.laid.blocks.last() {
            self.reveal(Area::new(0.0, block.top, 0.0, block.bottom));
        }
        Some(id)
    }

    /// Works in a text: holds its first letter.
    pub fn hold_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) {
        self.hold(Spot { text: id, item: 0, nth: 0 }, cx);
    }

    pub fn remove_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) {
        let depth = depth(cx);
        self.stack.remove(depth, id);
        self.lay(cx);
    }

    /// Moves a text `by` places down.
    pub fn shift_text(&mut self, id: TextId, by: isize, cx: &mut PlaceCx<'_>) {
        let depth = depth(cx);
        self.stack.shift(depth, id, by);
        self.lay(cx);
    }

    /// Takes back or does again a step of the texts, when it is their turn and not the font's.
    pub fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        let depth = depth(cx);
        let before = self.held.and_then(|spot| Some((spot, self.stack.get(spot.text)?.items.items().to_vec())));
        let done = if redo { self.stack.redo(depth) } else { self.stack.undo(depth) };
        // The held letter is known by its place in the text, which the step may have moved.
        if let Some((spot, before)) = before.filter(|_| done)
            && let Some(text) = self.stack.get(spot.text)
        {
            self.held = Some(Spot { item: texts::followed(&before, text.items.items(), spot.item), ..spot });
        }
        done
    }

    /// The weight one holds was changed in the row: the text one works in goes there. A line with a weight of its own
    /// leaves its text alone: the line of that weight is held, or the line itself goes there.
    fn weigh(&mut self, weight: usize, cx: &PlaceCx<'_>) {
        let Some(at) = cx.view.doc.weights.get(weight).map(At::of) else { return };
        let Some(text) = self.text() else { return };
        let (id, rows) = (text.id, text.rows());
        let own = |row: usize| text.own.get(&row).and_then(|own| own.at.as_ref());
        let row = self.held.map(|spot| text.row_of(spot.item)).filter(|row| own(*row).is_some());
        let other = row.and_then(|_| (0..rows.len()).find(|r| own(*r) == Some(&at)));
        if let (Some(row), Some(other), Some(spot)) = (row, other, self.held) {
            if let (Some(from), Some(to)) = (rows.get(row), rows.get(other)) {
                let item = (to.start + spot.item.saturating_sub(from.start)).min(to.end.saturating_sub(1)).max(to.start);
                self.held = Some(Spot { item, ..spot });
            }
            return;
        }
        self.stack.look(id, |text| match row.and_then(|row| text.own.get_mut(&row)) {
            Some(own) => own.at = Some(at),
            None => text.at = at,
        });
    }

    /// Lays the texts out when they, the font or the row of weights changed.
    fn lay(&mut self, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let of = |f: &From| Arc::ptr_eq(&f.font, &doc.font) && Rc::ptr_eq(&f.weights, &doc.weights) && f.texts == self.stack.revision;
        let same = self.from.as_ref().is_some_and(of);
        if same && self.whole {
            return;
        }
        let (laid, whole) = time("text", || lay::lay(&self.stack, cx));
        // Letters between two drawings are made after the pass that asked for them.
        let made_later = laid.lines.iter().any(|line| line.view.weight().is_some_and(|w| w.drawn.is_none()));
        self.whole = whole && (same || !made_later);
        self.laid = Rc::new(laid);
        self.from = Some(From { font: Arc::clone(&doc.font), weights: Rc::clone(&doc.weights), texts: self.stack.revision });
    }

    /// Brings the window to the held letter and the weight of its line, whatever changed them: undo, a feature that joins
    /// letters, a text that went. When the letter itself is gone, the nearest one of its text is held, or the first of all
    /// when the text is gone too. While one `types`, the caret may stand on an empty line, and nothing is held.
    fn agree(&mut self, types: bool, cx: &mut PlaceCx<'_>) {
        let Some(spot) = self.held else { return };
        let now = self.held().map(|(line, letter)| (Arc::clone(&letter.name), line.view.weight));
        if let Some((name, weight)) = now {
            if weight != cx.focus.weight || (!name.is_empty() && name != cx.focus.glyph) {
                self.hold(spot, cx);
            }
            return;
        }
        let there = self.stack.get(spot.text).is_some();
        if types && there {
            return;
        }
        let lines = self.laid.lines.iter().filter(|line| !there || line.text == spot.text);
        let mut near = lines.flat_map(|line| {
            let text = line.text;
            let letters = line.letters.iter().filter(|letter| letter.stands());
            letters.map(move |letter| Spot { text, item: letter.items.start, nth: 0 })
        });
        let next = if there { near.min_by_key(|to| to.item.abs_diff(spot.item)) } else { near.next() };
        if let Some(next) = next {
            self.hold(next, cx);
        }
    }

    /// Brings the canvas in step with the font and the window, once at the beginning of a pass. Returns the letter the
    /// window went to since the last one.
    fn follow(&mut self, types: bool, cx: &mut PlaceCx<'_>) -> Option<Arc<str>> {
        let row = cx.focus.weight;
        if self.told.as_ref().is_some_and(|(_, weight)| *weight != row) {
            self.weigh(row, cx);
        }
        self.lay(cx);
        let glyph = Arc::clone(&cx.focus.glyph);
        let other = self.told.as_ref().is_none_or(|(told, _)| *told != glyph);
        // Lines that are still being shaped have other letters for a pass, and a change that is open must not end for them.
        if !other && self.whole && !cx.changing() {
            self.agree(types, cx);
        }
        self.tell(cx);
        other.then_some(glyph)
    }

    /// The tint of the strip, and the height lines with their names.
    fn paint_ground(&self, painter: &Painter, look: &Look) {
        let paper = self.eye.paper;
        let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
        let strip = self.stack.strip().map(|offer| offer.text.id);
        if let Some(block) = self.laid.blocks.first().filter(|b| Some(b.text) == strip) {
            painter.rect_filled(Rect::from_x_y_ranges(paper.x_range(), y(block.top)..=y(block.bottom)), 0.0, look.pane);
        }
        let held = self.held().map(|(line, _)| (line.text, line.row));
        for line in self.laid.lines.get(self.laid.seen(&self.eye)).unwrap_or_default() {
            let Some(text) = self.stack.get(line.text).filter(|text| text.heights) else { continue };
            let stage = self.eye.stage(line, 0.0);
            let named = f64::from(text.size) * self.eye.zoom >= NAMES_FROM && (line.row == 0 || held == Some((line.text, line.row)));
            let mut last: Option<f32> = None;
            for height in line.heights.iter() {
                let at = stage.point(0.0, height.y).y.round() + 0.5;
                painter.hline(paper.x_range(), at, Stroke::new(1.0, look.hair));
                if named && last.is_none_or(|last| (last - at).abs() >= NAMES_APART) {
                    say_on(
                        painter,
                        Pos2::new(paper.left() + rulers::band() + gap::S, at - 2.0),
                        Align2::LEFT_BOTTOM,
                        &height.name,
                        font(size::CAPTION),
                        look.quiet,
                    );
                    last = Some(at);
                }
            }
        }
    }

    /// Whether a letter of a text has colors.
    pub fn colored(&mut self, id: TextId, cx: &PlaceCx<'_>) -> bool {
        if let Some((laid, text, colored)) = &self.colors
            && Rc::ptr_eq(laid, &self.laid)
            && *text == id
        {
            return *colored;
        }
        let font = &cx.view.doc.font;
        let has = |name: &str| font.glyph(name).is_some_and(|g| glyph_color(g) != GlyphColor::None);
        let colored = self.laid.lines.iter().filter(|line| line.text == id).any(|line| line.letters.iter().any(|l| has(&l.name)));
        self.colors = Some((Rc::clone(&self.laid), id, colored));
        colored
    }

    /// Finds the colors of the letters that show.
    fn find_colors(&mut self, look: &Look, cx: &mut PlaceCx<'_>) {
        self.layers.color.begin(look, cx);
        let laid = Rc::clone(&self.laid);
        let assets = cx.old_window().session.assets();
        let (left, right) = (self.eye.paper.left(), self.eye.paper.right());
        for line in laid.lines.get(laid.seen(&self.eye)).unwrap_or_default() {
            let Some(master) = line.view.weight().and_then(|w| w.drawn.as_deref()) else { continue };
            if self.stack.get(line.text).is_some_and(|text| text.black) {
                continue;
            }
            // A letter may reach out of its room by an em.
            let em = line.view.em();
            for letter in line.letters.iter().filter(|l| l.missing.is_none()) {
                let stage = self.eye.stage(line, letter.x);
                if stage.point(-em, 0.0).x <= right && stage.point(letter.drawn.width + em, 0.0).x >= left {
                    self.layers.color.art().letter(&letter.name, master, assets.as_ref());
                }
            }
        }
    }

    /// The letters that show, without the one today's canvas draws (`skip`).
    fn paint_letters(&self, painter: &Painter, look: &Look, ink: &Ink, skip: Option<Spot>) {
        let skip = skip.and_then(|spot| self.laid.find(spot));
        let seen = self.laid.seen(&self.eye);
        for (l, line) in self.laid.lines.iter().enumerate().skip(seen.start).take(seen.len()) {
            let black = self.stack.get(line.text).is_some_and(|text| text.black);
            let master = line.view.weight().and_then(|w| w.drawn.as_deref()).filter(|_| !black);
            for (_, letter) in line.letters.iter().enumerate().filter(|(i, _)| skip != Some((l, *i))) {
                let stage = self.eye.stage(line, letter.x);
                if letter.missing.is_none()
                    && let Some(art) = master.and_then(|master| self.layers.color.found(&letter.name, master))
                {
                    let (at, scale) = (stage.point(0.0, letter.y), f64::from(stage.scale));
                    let to_screen = Affine::new([scale, 0.0, 0.0, -scale, f64::from(at.x), f64::from(at.y)]);
                    crate::canvas::color::paint::draw(painter, art, to_screen, swatch::text(look.ink));
                    continue;
                }
                match letter.missing {
                    None => ink.letter(painter, &letter.drawn, stage.point(0.0, letter.y), stage.scale, look.ink),
                    Some(c) => {
                        let at = stage.point(letter.drawn.width / 2.0, 0.0);
                        let points = (line.view.em() as f32 * stage.scale * 0.8).clamp(1.0, 200.0);
                        say_on(painter, at, Align2::CENTER_BOTTOM, &c.to_string(), font(points), look.pale);
                    }
                }
            }
        }
    }
}

/// The room of a letter on the canvas: its advance, as high as its line.
fn letter_area(line: &Line, letter: &Letter) -> Area {
    let x = |x: f64| line.left + x * line.scale;
    Area::new(x(letter.x), line.top, x(letter.x + letter.drawn.width), line.bottom)
}

/// The glyph `name` as an item of a text: typed where the font has a character for it, so that it joins its neighbours.
pub fn item(doc: &Doc, name: &Arc<str>) -> Item {
    let code = doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
    Item::Glyph { name: Arc::clone(name), typed: code.filter(|c| doc.letter(*c) == Some(name)) }
}

/// How many undo steps the font has: where a step of the texts stands among them.
fn depth(cx: &mut PlaceCx<'_>) -> usize {
    cx.old_window().session.active().map_or(0, |doc| doc.history.undo.len())
}

/// The place.
pub struct Edit {
    canvas: Canvas,
    /// One of each of [`TOOLS`], in that order.
    tools: Vec<Box<dyn Tool>>,
    /// The tool that is on, and its button.
    on: usize,
    button: &'static str,
    letters: Letters,
    words: Words,
    /// The font the texts are of.
    font: Option<u64>,
    /// The texts this computer keeps for fonts that have none.
    kept: Value,
    /// The texts of other open fonts that no save has written yet.
    left: Vec<(u64, Value)>,
    /// Where the button went down and what was there, until it comes up or the change behind it is an undo step.
    pressed: Option<(Pos2, Option<Hit>)>,
    /// The Text tool was chosen by its key, which may have written that letter too.
    by_key: bool,
}

impl Default for Edit {
    fn default() -> Self {
        let button = TOOLS.first().and_then(|tool| tool.buttons.first()).map_or("", |b| b.id);
        Edit {
            canvas: Canvas::default(),
            tools: TOOLS.iter().map(|tool| (tool.make)()).collect(),
            on: 0,
            button,
            letters: Letters::default(),
            words: Words::default(),
            font: None,
            kept: Value::Null,
            left: Vec::new(),
            pressed: None,
            by_key: false,
        }
    }
}

impl Edit {
    /// Hands the canvas to the tool that is on.
    fn tool<R>(&mut self, f: impl FnOnce(&mut dyn Tool, &mut Canvas) -> R) -> Option<R> {
        let tool = self.tools.get_mut(self.on)?;
        Some(f(tool.as_mut(), &mut self.canvas))
    }

    fn tool_on(&self) -> Option<&dyn Tool> {
        self.tools.get(self.on).map(|tool| &**tool)
    }

    /// Chooses the tool behind a button.
    fn choose(&mut self, button: &'static str, cx: &mut PlaceCx<'_>) {
        let Some(at) = TOOLS.iter().position(|tool| tool.buttons.iter().any(|b| b.id == button)) else { return };
        if at != self.on {
            cx.commit();
            self.tool(|tool, canvas| {
                tool.settle();
                tool.leave(canvas, cx);
            });
            self.pressed = None;
        }
        (self.on, self.button) = (at, button);
        self.tool(|tool, canvas| tool.take(button, canvas, cx));
    }

    /// The texts of a font that was opened: its own, else this computer's, else a word it has.
    fn begin(&mut self, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        if self.font == Some(doc.id) {
            return;
        }
        if let Some(before) = self.font {
            self.kept = self.canvas.stack.saved();
            if let Some(texts) = self.canvas.stack.noted() {
                self.left.retain(|(id, _)| *id != before);
                self.left.push((before, texts));
            }
        }
        self.font = Some(doc.id);
        let own = font_record::get(&doc.font, RECORD).map(|(_, value)| value);
        let mut canvas = Canvas { eye: self.canvas.eye, ..Canvas::default() };
        let left = self.left.iter().position(|(id, _)| *id == doc.id).map(|at| self.left.remove(at).1);
        canvas.stack.read(left.as_ref().or(own.as_ref()).unwrap_or(&self.kept), &doc);
        if left.is_some() {
            canvas.stack.unsaved();
        }
        if canvas.stack.mine().is_empty() {
            let word = self.words.first(cx);
            let text = canvas.like(doc.items(&word, MAX_TEXT), cx);
            // Nobody made it: a save leaves no trace of it.
            canvas.stack.read(&json!({ "texts": [text.saved()] }), &doc);
        }
        (canvas.eye.zoom, canvas.eye.at) = (1.0, (-4.0 * AIR, -AIR).into());
        // What stands behind stays when another font is looked at.
        canvas.layers = std::mem::take(&mut self.canvas.layers);
        self.canvas = canvas;
        // The tool takes hold of its letter, and today's canvas its drawing tool.
        self.canvas.lay(cx);
        let first = self.canvas.laid.lines.iter().find_map(|line| line.spot(line.letters.iter().position(Letter::stands)?));
        let glyph = Arc::clone(&cx.focus.glyph);
        if !self.canvas.go(&glyph, cx)
            && let Some(first) = first
        {
            self.canvas.hold(first, cx);
        }
        self.choose(self.button, cx);
    }

    /// The wheel, a pinch and a drag with Space or the middle button move and zoom the view, whatever tool is on. `true`
    /// while the pointer is the view's. While a tool draws, today's canvas does this ([`Eye::take_back`]).
    fn look_around(&mut self, ui: &Ui, paper: &Response, space: bool) -> bool {
        let over = paper.contains_pointer();
        let at = ui.input(|i| i.pointer.latest_pos()).filter(|_| over);
        if let (Some(at), Some(by)) = (at, pan::pinch(ui, paper.rect)) {
            self.canvas.eye.grow(f64::from(by), at);
        } else if over {
            let by = ui.input(|i| i.smooth_scroll_delta());
            self.canvas.eye.pull(by);
        }
        let pulls = paper.dragged_by(PointerButton::Middle) || (space && self.pressed.is_none() && paper.dragged_by(PointerButton::Primary));
        if pulls {
            self.canvas.eye.pull(paper.drag_delta());
        }
        pulls || (space && self.pressed.is_none())
    }

    /// Tells the tool what the pointer does.
    fn point(&mut self, ui: &Ui, paper: &Response, cx: &mut PlaceCx<'_>) {
        let (at, down, any_down, mods) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.any_down(), i.modifiers));
        let Some(at) = at else { return };
        let here = || Hit::of(&self.canvas.laid, &self.canvas.eye, at);
        let (phase, from, hit) = if down && paper.is_pointer_button_down_on() {
            let hit = here();
            self.pressed = Some((at, hit.clone()));
            (Phase::Press, at, hit)
        } else if let Some((from, hit)) = self.pressed.clone() {
            let phase = if paper.drag_stopped_by(PointerButton::Primary) {
                Phase::Drop
            } else if paper.dragged_by(PointerButton::Primary) {
                Phase::Drag
            } else if paper.double_clicked() {
                Phase::Double
            } else if paper.clicked() {
                Phase::Click
            } else {
                if !any_down {
                    self.pressed = None;
                }
                return;
            };
            if phase != Phase::Drag {
                self.pressed = None;
            }
            (phase, from, hit)
        } else if paper.hovered() && !any_down {
            (Phase::Hover, at, here())
        } else {
            return;
        };
        let pointer = Pointer { phase, at, from, mods, hit };
        self.tool(|tool, canvas| {
            ui.ctx().set_cursor_icon(tool.cursor(&pointer, canvas));
            tool.pointer(ui, &pointer, canvas, cx);
        });
    }

    /// Hands what was written and pasted to a tool that types.
    fn write(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        // The key that chose the Text tool writes nothing.
        let chose = std::mem::take(&mut self.by_key) && ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { key: Key::T, .. })));
        for event in ui.input(|i| i.events.clone()) {
            match event {
                Event::Text(text) if !chose => {
                    self.tool(|tool, canvas| tool.typed(&text, canvas, cx));
                }
                Event::Paste(text) => {
                    self.tool(|tool, canvas| tool.typed(&text, canvas, cx));
                }
                Event::Copy | Event::Cut => {
                    let cut = event == Event::Cut;
                    if let Some(text) = self.tool(|tool, canvas| tool.copy(cut, canvas, cx)).flatten() {
                        ui.ctx().copy_text(text);
                    }
                }
                _ => {}
            }
        }
    }

    /// The rulers in the units of the held line, counted from the held letter. While a letter is drawn they are those of
    /// today's canvas, which guides are pulled from.
    fn rulers(&self, ui: &Ui) {
        let Some((line, letter)) = self.canvas.held() else { return };
        let stage = self.canvas.eye.stage(line, letter.x);
        let zero = stage.point(0.0, 0.0);
        rulers::Rulers::new(self.canvas.eye.paper, (f64::from(zero.x), f64::from(zero.y)).into(), f64::from(stage.scale)).paint(ui);
    }

    /// The head of the strip: what it shows, Keep and Close.
    fn head(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let Some(name) = self.canvas.stack.strip().map(|offer| offer.name.clone()) else { return };
        let Some(top) = self.canvas.laid.blocks.first().map(|b| b.top) else { return };
        let words = Env::of(ui).words::<EditWords>();
        let look = Look::of(ui);
        let paper = self.canvas.eye.paper;
        let y = (self.canvas.eye.to_screen((0.0, top).into()).y).max(paper.top()) + gap::L;
        let mut x = paper.left() + gap::M;
        x = kit::say(ui, Pos2::new(x, y), Align2::LEFT_CENTER, &name, font(size::TEXT), look.text).right() + gap::L;
        let mut pressed = [false; 2];
        for (word, pressed) in [words.keep.as_str(), words.close.as_str()].into_iter().zip(&mut pressed) {
            let rect = kit::say(ui, Pos2::new(x, y), Align2::LEFT_CENTER, word, font(size::TEXT), look.hold);
            *pressed = kit::press(ui, rect.expand2(vec2(gap::XS, gap::XS)), cx.slot.with(("strip", word)), word, true).clicked();
            x = rect.right() + gap::L;
        }
        match pressed {
            [true, _] => self.canvas.keep(cx),
            [_, true] => self.canvas.close(cx),
            _ => {}
        }
    }
}

impl Place for Edit {
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut chosen = None;
        let rail = frame::rail_shows(cx);
        for button in TOOLS.iter().flat_map(|tool| tool.buttons).filter(|_| !rail) {
            if kit::icon_button(ui, button.icon, &(button.name)(ui), button.key.name(), Some(button.id == self.button), true).clicked() {
                chosen = Some(button.id);
            }
        }
        if let Some(button) = chosen {
            self.choose(button, cx);
        }
        if !rail {
            ui.add_space(gap::L);
        }
        pane::size_of(ui, &mut self.canvas);
        ui.add_space(gap::L);
        self.tool(|tool, canvas| tool.options(ui, canvas, cx));
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        if self.tool(|tool, canvas| tool.left(ui, canvas, cx)) == Some(true) {
            return;
        }
        let held = Arc::clone(&cx.focus.glyph);
        if let Some(name) = self.letters.show(ui, &cx.view, cx.ink, &held, None) {
            self.tool(|tool, canvas| tool.bring(&name, canvas, cx));
        }
    }

    fn middle(&mut self, ui: &mut Ui, paper: &Response, cx: &mut PlaceCx<'_>) {
        self.begin(cx);
        self.canvas.eye.paper = ui.max_rect();
        self.canvas.paper = Some(paper.id);
        // Type text from a menu or Search is this place's Text tool; today's canvas goes on selecting under it.
        if cx.old_window().view.tool == TEXT_TOOL {
            cx.run(SELECT_TOOL, json!({ "tool": "select" }));
            self.choose("text", cx);
        }
        let types = self.tool_on().is_some_and(|tool| tool.types());
        if let Some(name) = self.canvas.follow(types, cx) {
            self.tool(|tool, canvas| tool.bring(&name, canvas, cx));
        }
        self.canvas.layers.color.pass(cx);
        self.tool(|tool, canvas| tool.pass(ui, canvas, cx));
        if let Some(button) = self.tool_on().and_then(|tool| tool.button()) {
            self.button = button;
        }
        let here = ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == paper.id);
        if types && here && cx.active {
            self.write(ui, cx);
        }
        let draws = self.tool_on().is_some_and(|tool| tool.draws());
        let space = here && cx.active && !types && !draws && ui.input(|i| i.key_down(Key::Space));
        if !draws && !self.look_around(ui, paper, space) {
            self.point(ui, paper, cx);
        }
        let look = Look::of(ui);
        let ink = cx.ink;
        let painter = ui.painter().clone();
        let open = self.canvas.held_spot().filter(|_| draws);
        self.canvas.paint_ground(&painter, look);
        if let Some(tool) = self.tools.get(self.on).filter(|_| !space) {
            tool.under(&painter, look, &self.canvas);
        }
        time("colors", || self.canvas.find_colors(look, cx));
        time("letters", || self.canvas.paint_letters(&painter, look, ink, open));
        if !space {
            self.tool(|tool, canvas| tool.over(ui, canvas, cx));
        }
        if !draws {
            self.rulers(ui);
        }
        self.head(ui, cx);
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.tool(|tool, canvas| tool.right(ui, canvas, cx));
        pane::this_text(ui, &mut self.canvas, cx);
    }

    fn panel(&mut self, id: &str, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.show_panel(id, ui, cx);
    }

    fn held_tool(&self) -> &'static str {
        self.button
    }

    fn weight_note(&self, view: &View, _: &PlaceCx<'_>) -> String {
        self.tool_on().map(|tool| tool.weight_note(view, &self.canvas)).unwrap_or_default()
    }

    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        self.tool_on().and_then(|tool| tool.weight_letters(&self.canvas)).unwrap_or_else(|| vec![Arc::clone(&cx.focus.glyph)])
    }

    fn weight_off(&self, view: &View, _: &PlaceCx<'_>) -> bool {
        self.tool_on().is_some_and(|tool| tool.weight_off(view, &self.canvas))
    }

    fn keys(&self, ui: &Ui, cx: &PlaceCx<'_>) -> Vec<Hint> {
        self.tool_on().map(|tool| tool.keys(ui, &self.canvas, cx)).unwrap_or_default()
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let chord = press.mods.command || press.mods.ctrl;
        if chord && press.key == Key::Z && self.canvas.undo(press.mods.shift, cx) {
            return true;
        }
        let types = self.tool_on().is_some_and(|tool| tool.types());
        let rail = TOOLS.iter().flat_map(|tool| tool.buttons).find(|b| b.key == press.key);
        if let Some(button) = rail.filter(|_| !types && press.mods == Modifiers::NONE) {
            if !press.repeat {
                self.by_key = button.id == "text";
                self.choose(button.id, cx);
            }
            return true;
        }
        if self.tool(|tool, canvas| tool.key(ui, press, canvas, cx)) == Some(true) {
            return true;
        }
        match press.key {
            Key::Escape if self.on != 0 => {
                if let Some(button) = TOOLS.first().and_then(|tool| tool.buttons.first()) {
                    self.choose(button.id, cx);
                }
                true
            }
            Key::Slash if !types && press.mods == Modifiers::NONE => {
                self.letters.focus_find = true;
                true
            }
            _ => types && !chord,
        }
    }

    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.begin(cx);
        self.canvas.lay(cx);
        if let Some((_, button)) = at.get("tool").and_then(Value::as_str).and_then(tool::button) {
            self.choose(button.id, cx);
        }
        // A font that shows here for the first time began with a letter of its text: the one asked for is brought.
        let asked = at.get("glyph").and_then(Value::as_str).filter(|name| **name != *cx.focus.glyph && cx.view.doc.font.glyph(name).is_some());
        if let Some(name) = asked.map(Arc::<str>::from) {
            self.tool(|tool, canvas| tool.bring(&name, canvas, cx));
        }
        self.tool(|tool, canvas| tool.open(at, canvas, cx));
    }

    fn view(&mut self, what: Move, cx: &mut PlaceCx<'_>) -> bool {
        let middle = self.canvas.eye.paper.center();
        match what {
            Move::In | Move::Out => self.canvas.eye.grow(what.factor().map_or(1.0, f64::from), middle),
            Move::Back => (self.canvas.eye.zoom, self.canvas.eye.at) = (1.0, (-4.0 * AIR, -AIR).into()),
            Move::Actual => {
                let one = self.canvas.held().map(|(line, _)| line.scale).or_else(|| Some(f64::from(self.canvas.text()?.size) / cx.view.em()));
                if let Some(one) = one.filter(|one| *one > 0.0) {
                    self.canvas.eye.grow(1.0 / (one * self.canvas.eye.zoom), middle);
                }
            }
        }
        true
    }

    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        self.canvas.undo(redo, cx)
    }

    /// Today's panels and menus act on the letter the drawing tools point the old window at.
    fn uses_old_models(&self) -> bool {
        true
    }

    fn points_itself(&self) -> bool {
        self.tool_on().is_some_and(|tool| tool.draws())
    }

    fn settle(&mut self) {
        self.pressed = None;
        for tool in &mut self.tools {
            tool.settle();
        }
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        self.tool(|tool, canvas| tool.answer(tag, out, canvas, cx));
    }

    fn save(&self) -> Value {
        let texts = if self.font.is_some() { self.canvas.stack.saved() } else { self.kept.clone() };
        let tools: Map<String, Value> = TOOLS.iter().zip(&self.tools).map(|(def, tool)| (def.id.to_string(), tool.save())).collect();
        json!({ "texts": texts, "tool": self.button, "tools": tools, "layers": self.canvas.layers.save() })
    }

    fn restore(&mut self, state: &Value) {
        self.kept = state.get("texts").cloned().unwrap_or_default();
        if let Some(layers) = state.get("layers") {
            self.canvas.layers.restore(layers);
        }
        for (def, tool) in TOOLS.iter().zip(&mut self.tools) {
            if let Some(state) = state.get("tools").and_then(|t| t.get(def.id)) {
                tool.restore(state);
            }
        }
        if let Some((def, button)) = state.get("tool").and_then(Value::as_str).and_then(tool::button) {
            self.on = TOOLS.iter().position(|t| t.id == def.id).unwrap_or_default();
            self.button = button.id;
        }
    }

    fn stays(&self) -> bool {
        self.font.is_some()
    }

    fn inherit(&mut self, state: &Value) {
        self.kept = state.get("texts").cloned().unwrap_or_default();
    }

    fn notes(&mut self, doc: &DocState) -> Vec<(&'static str, Value)> {
        let mut notes: Vec<(&'static str, Value)> = self.tools.iter_mut().flat_map(|tool| tool.notes(doc)).collect();
        if self.font == Some(doc.id) {
            notes.extend(self.canvas.stack.noted().map(|texts| (RECORD, texts)));
        }
        notes
    }
}

#[cfg(test)]
mod tests;
