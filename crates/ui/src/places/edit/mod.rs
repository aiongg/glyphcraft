//! Edit: one canvas with the person's texts, and tools that act on them (`docs/ui-canvas.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`texts`] | the texts, the offered one, their undo steps, what a save keeps |
//! | [`stands`] | the place of every line on the axes, and the font at it |
//! | [`lay`] | where every line, letter and gap stands |
//! | [`eye`] | the view: the one way between the canvas and the screen |
//! | [`hit`] | what a point is on |
//! | [`label`] | the label over each line: its fields, moving, copying and deleting it, and Add Line under the last one |
//! | [`zoom`] | the zoom in percent and what to fit, in the row at the bottom of the window |
//! | [`tool`] | what a tool is, and the list of them |
//! | [`again`] | the way back to the glyph one let go of |
//! | [`lacks`] | the characters of a text that the font lacks, and the buttons that add them |
//! | [`missing`] | the row over the axes: what is missing of a glyph whose masters don't match, and its repair |
//! | [`undone`] | undo and redo bring what they change into view |
//! | [`checks`] | what is wrong in the font: the panel |
//! | [`color`] | colors: the layer one draws on, the palettes, letters painted in color |
//! | [`bar`] | the options bar: its parts, and what every tool has at the right end |
//! | [`shows`] | the eye: what shows on the canvas |
//! | [`frame`] | the dock around the canvas: the rail, where the panels stand |
//! | [`panels`] | the panels, a file for each |
//! | [`words`] | the panel Text: words, samples and own texts for the canvas |
//! | [`preview`] | the panel Preview: the text at hand small |
//! | [`drawing`] | the canvas of the drawing tools, inside a text |
//! | [`outline`], [`typing`], [`space`], [`kern`], [`hand`] | the tools |
//!
//! [`Canvas`] is what every tool works on, [`Edit`] the place: it lays the canvas out, paints it, and hands events to the
//! tool that is on.

mod again;
mod bar;
pub mod checks;
pub mod color;
pub mod drawing;
pub mod eye;
pub mod frame;
pub mod hand;
pub mod hit;
pub mod kern;
mod label;
pub mod lacks;
pub mod lay;
pub mod layers;
pub mod missing;
pub mod outline;
mod pane;
pub mod panels;
pub mod preview;
pub mod shows;
pub mod space;
pub mod stands;
pub mod texts;
pub mod tool;
pub mod typing;
mod undone;
pub mod words;
mod zoom;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Affine, Point, Rect as Area};
use craft::behavior::overlay::Side;
use craft::keymap::{Chord, Mods};
use craft::ui::runtime::env::Env;
use craft::ui::runtime::focus::{self, FocusTarget};
use craft::ui::runtime::windows::WindowHost;
use egui::layers::ShapeIdx;
use egui::{Align2, Color32, Event, Id, Key, LayerId, Modifiers, Painter, PointerButton, Pos2, Rect, Response, Shape, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::color::layers::{GlyphColor, glyph_color};
use glyphcraft_engine::{DocState, font_record};
use glyphcraft_model::{Font, metric};
use glyphcraft_textlayout::Item;
use glyphcraft_tools::Selection;
use serde_json::{Map, Value, json};

use self::eye::Eye;
use self::frame::rail::{self, SLOTS};
use self::hit::Hit;
use self::lay::{Around, Block, Laid, Letter, Line};
use self::stands::Rows;
use self::texts::{At, Known, LEADS, Offer, Own, RECORD, SIZES, Spot, Stack, Text, TextId};
use self::tool::{Phase, Pointer, TOOLS, Tool};
use super::kit;
use super::proof::lacking;
use super::shared::cell;
use super::shared::doc::{Doc, MAX_TEXT};
use super::shared::ink::Ink;
use super::shared::letters::{Caption, Letters};
use super::shared::line::Stage;
use super::shared::pan::{self, Move};
use super::shared::rulers;
use super::shared::scripts;
use super::shared::store::{Lacks, View};
use super::shared::weights::Weight;
use super::shared::words::Words;
use super::tokens::{Look, font, gap, size};
use super::{Place, PlaceCx, PlaceDef, Press, Reads, Why};
use crate::app::catalog::SELECT_TOOL;
use crate::app::timing::time;
use crate::canvas::color::swatch;
use crate::canvas::text::TEXT_TOOL;
use crate::canvas::tokens as canvas_tokens;
use crate::dialogs::windows::modal_open;
use crate::places::used;

craft::ui::words! {
    /// The words of Edit.
    pub struct EditWords {
        /// The place's name in the bar.
        title: "glyphcraftEdit.title" = "Edit";
        select: "glyphcraftEdit.select" = "Select";
        pen: "glyphcraftEdit.pen" = "Pen";
        convert: "glyphcraftEdit.convert" = "Convert Node";
        pencil: "glyphcraftEdit.pencil" = "Pencil";
        lasso: "glyphcraftEdit.lasso" = "Lasso";
        scale: "glyphcraftEdit.scale" = "Scale";
        rotate: "glyphcraftEdit.rotate" = "Rotate";
        rapid: "glyphcraftEdit.rapid" = "Rapid Pen";
        spiro: "glyphcraftEdit.spiro" = "Spiro Pen";
        thickness: "glyphcraftEdit.thickness" = "Stroke Thickness";
        pixel: "glyphcraftEdit.pixel" = "Pixel";
        rectangle: "glyphcraftEdit.rectangle" = "Rectangle";
        oval: "glyphcraftEdit.oval" = "Ellipse";
        knife: "glyphcraftEdit.knife" = "Knife";
        eraser: "glyphcraftEdit.eraser" = "Eraser";
        note: "glyphcraftEdit.note" = "Note";
        hint: "glyphcraftEdit.hint" = "Hint";
        interpolate: "glyphcraftEdit.interpolate" = "Curve Interpolation";
        measure: "glyphcraftEdit.measure" = "Measure";
        text: "glyphcraftEdit.text" = "Text";
        space: "glyphcraftEdit.space" = "Spacing";
        kern: "glyphcraftEdit.kern" = "Kerning";
        hand: "glyphcraftEdit.hand" = "Hand";
        zoom: "glyphcraftEdit.zoom" = "Zoom";
        /// Gives the held letter a drawing at a weight that lies between two drawings.
        draw_here: "glyphcraftEdit.drawHere" = "Draw {weight} here";
        this_text: "glyphcraftEdit.thisText" = "This text";
        size: "glyphcraftEdit.size" = "Size";
        line_spacing: "glyphcraftEdit.lineSpacing" = "Line spacing";
        layer_at: template "glyphcraftEdit.layerAt" = "{weight}, layer at {place}";
        weight: "glyphcraftEdit.weight" = "Weight";
        height_lines: "glyphcraftEdit.heightLines" = "Height lines";
        in_color: "glyphcraftEdit.inColor" = "In color";
        line: "glyphcraftEdit.line" = "Line";
        move_line: "glyphcraftEdit.moveLine" = "Move Line";
        duplicate_line: "glyphcraftEdit.duplicateLine" = "Duplicate Line";
        delete_line: "glyphcraftEdit.deleteLine" = "Delete Line";
        add_line: "glyphcraftEdit.addLine" = "Add Line";
        zoom_field: "glyphcraftEdit.zoomField" = "Zoom";
        no_number: "glyphcraftEdit.noNumber" = "Not a number";
        full: "glyphcraftEdit.full" = "No room for another line";
    }
}

/// What leads here as `line` to begin a new line of text.
pub const NEW_LINE: &str = "new";

pub const DEF: PlaceDef = PlaceDef {
    id: "edit",
    title: |ui| Env::of(ui).words::<EditWords>().title.as_str().to_string(),
    key: Some(Key::E),
    shows: true,
    make: || Box::new(Edit::default()),
};

/// The size of a first text, in points per em.
const FIRST: f32 = 120.0;
/// Where the first text begins in a view nobody moved: from the left edge, and its label from the upper one.
const GUTTER: f64 = 44.0;
const ABOVE: f64 = 26.0;
/// The room a thing that is brought into view gets around it, on the canvas.
const AIR: f64 = 24.0;
/// What a view that is fitted to something leaves free at its sides, and over and under it, on the screen; on a small paper
/// no more than this part of it.
const FREE: Vec2 = vec2(70.0, 45.0);
const FREE_PART: f32 = 0.15;
/// The room before the caret on the side one types towards, on the screen.
const AHEAD: f64 = 80.0;
/// A letter that is opened leaves the view as it is when an em is at least so high on the screen.
const LARGE: f64 = 240.0;
/// The points per em on the screen a letter has after one came near to it.
const NEAR: f64 = 320.0;
/// The parts of the paper's width and height that the words a font is shown with take, and of its height with an offered
/// line under them.
const FILL: (f64, f64) = (0.76, 0.5);
const FILL_WITH_OFFER: f64 = 0.36;
/// The height the numbers under a letter take, below its descender.
const NUMBERS: f32 = 36.0;
/// Letters that are opened together stand this many in a line, and their text is called by this many of them.
const IN_A_ROW: usize = 12;
const NAMED: usize = 6;
/// The keys of a line that is selected as a whole, and of the one with the caret Duplicate Line, although commands have
/// some of them.
const LINE_KEYS: &[Chord] = &[
    Chord::new(Mods::CMD, craft::keymap::Key::D),
    Chord::new(Mods::NONE, craft::keymap::Key::Backspace),
    Chord::new(Mods::NONE, craft::keymap::Key::Delete),
    Chord::new(Mods::NONE, craft::keymap::Key::Enter),
];
/// How far under the upper edge of a text the middle of its label stands, on the screen. A text has one from this height
/// of the room for it on.
const HEAD_DOWN: f32 = 15.0;
/// The edge of the line in use, at the left of the paper.
const EDGE: f32 = 3.0;
const HEAD_FROM: f64 = 20.0;

/// What [`Canvas::laid`] was made from.
struct From {
    font: Arc<Font>,
    texts: u64,
}

/// Texts that were just opened, until they are shaped and stand still on the paper.
struct Fresh {
    /// The size of the words the font is shown with, which goes by the paper; `None` for texts somebody made.
    size: Option<f32>,
    /// The view as it was put last.
    eye: Option<Eye>,
}

/// The view the texts were given when they were opened. It is given anew for another size of the paper, until the person
/// changes something about it ([`Canvas::fit_again`]).
#[derive(Clone, Copy)]
struct Fitted {
    /// As in [`Fresh`].
    size: Option<f32>,
    eye: Eye,
    /// The width of the paper and the size of the window. The height of the paper alone also changes with what a tool or a
    /// letter shows under it, which moves nothing.
    room: (f32, Vec2),
}

/// A letter another place showed in a word ([`Place::leads`], [`PlaceCx::open_in_edit`]).
struct Lead {
    glyph: Arc<str>,
    word: String,
    item: usize,
    /// Beyond the usual ones, as a text has them.
    features: Vec<String>,
    /// The weight it was seen at; `None`: that of the texts here.
    weight: Option<View>,
}

impl Lead {
    /// `None` for a letter without a word, which the tool brings.
    fn read(at: &Value, glyph: &Arc<str>, weight: Option<View>) -> Option<Lead> {
        let word = at.get("word")?.as_str().filter(|w| !w.is_empty())?;
        let item = at.get("item").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok())?;
        let features = texts::features(at.get("features")).unwrap_or_default();
        Some(Lead { glyph: Arc::clone(glyph), word: word.chars().take(MAX_TEXT).collect(), item, features, weight })
    }
}

/// The weight that Edit is opened at, which `at` gives by its place in the row the window has now. Read it before anything here
/// takes hold of a line: the row then stands where that line does, and another weight has this place in it.
fn weight_of(at: &Value, cx: &PlaceCx<'_>) -> Option<View> {
    let weight = at.get("weight").and_then(Value::as_u64).and_then(|weight| usize::try_from(weight).ok())?;
    Some(cx.view.at(weight)).filter(|view| view.weight().is_some())
}

/// What a place on the canvas belongs to ([`Still`]).
#[derive(Clone, Copy, Debug)]
enum On {
    Letter(Spot),
    /// The caret before an item of the text.
    Caret(usize),
    Line,
    /// Where the line begins, at its upper edge.
    Start,
}

/// How a letter that was opened is brought into view ([`Canvas::bring_whole`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opened {
    /// Wholly in sight.
    Whole,
    /// Large enough to draw in.
    Large,
}

/// A place in a text that stays where it is on the screen while the look of the text changes: its size, line spacing,
/// weight, features or language, and the letters a tool puts around its own ([`Canvas::stay`]).
#[derive(Clone, Copy, Debug)]
struct Still {
    text: TextId,
    row: usize,
    on: On,
    /// How far across the letter or the line, as a part of its width, and how many font units over the baseline.
    part: f64,
    up: f64,
    at: Pos2,
    /// The view as it was put last. Once somebody moves it, nothing is held in place any more.
    eye: Eye,
}

/// Whether two views show the same.
fn alike(a: &Eye, b: &Eye) -> bool {
    (a.zoom / b.zoom - 1.0).abs() < 1e-3 && (a.at - b.at).hypot() * a.zoom < 1.0
}

/// The canvas: the texts, where they stand, the view, and the held letter.
#[derive(Default)]
pub struct Canvas {
    pub stack: Stack,
    pub laid: Rc<Laid>,
    pub eye: Eye,
    /// How deep the rulers at the left and the top of the paper are; 0 while they don't show.
    edge: f32,
    held: Option<Spot>,
    /// The letter that was held last ([`Canvas::select_again`]).
    was: Option<Spot>,
    /// The text of the letter one let go of: it stays the one in use, until a click beside all of them.
    last: Option<TextId>,
    /// The line one selected as a whole ([`Canvas::whole_line`]).
    chosen: Option<TextId>,
    /// The line that was in use last, and its place among the lines from the top. It is the one worked in while none is in use
    /// ([`Canvas::text`]).
    used: Option<(TextId, usize)>,
    /// The strip under the canvas goes to another place for the line that was in use last ([`Canvas::take_up`]).
    led: bool,
    /// The font at the place of each line.
    stands: Rows,
    /// The font whose masters and axes the places of the lines go by ([`Canvas::carry`]).
    placed: Option<Arc<Font>>,
    /// What stands between the letters of the texts ([`Canvas::surround`]).
    around: Option<Around>,
    from: Option<From>,
    /// `laid` need not be made again in the next pass.
    whole: bool,
    /// The letter and the place on the axes the window was told last, to notice when it changes them, and its count of letters
    /// asked for then.
    told: Option<(Arc<str>, Option<At>, u64)>,
    /// The view and the held letter from before a text was offered.
    before: Option<(Eye, Option<Spot>)>,
    fresh: Option<Fresh>,
    fitted: Option<Fitted>,
    still: Option<Still>,
    /// A letter was opened, which is to come into view ([`Canvas::bring_whole`]).
    opened: Option<Opened>,
    /// The view from before the letter was fitted to the paper, for Ctrl 0 to go back to.
    away: Option<Eye>,
    /// The zoom the line in use was last brought into view at ([`Canvas::keep_line`]).
    zoomed: f64,
    /// A line got another size or line spacing, and what one works on is to be in view then.
    sized: bool,
    /// Space is held: only the letters show.
    clean: bool,
    /// The tool that is on types: what one has in hand is the caret.
    types: bool,
    /// The letter a text was offered for, until its text is shaped ([`Canvas::insist`]).
    wanted: Option<(TextId, Arc<str>)>,
    /// A step of the font was asked for, and what it changes is to be seen.
    undone: Option<undone::Undone>,
    /// Where the labels of the lines stand on the screen, as they were painted last.
    labelled: Vec<Rect>,
    /// How much of the lower part of the paper the row lies over that says which styles can't be used.
    covered: f32,
    /// What has the keyboard while the paper does.
    pub paper: Option<Id>,
    /// The shapes of this pass that are the ground, the letters and what a tool shows under them.
    painted: Option<(LayerId, Range<usize>)>,
    /// What the Layers panel and the drawing share.
    pub layers: layers::Layers,
    /// The line that measures the room of letters, for the tool Spacing and for Properties.
    pub height: space::Height,
    /// Whether a text has letters with colors, as it was laid out.
    colors: Option<(Rc<Laid>, TextId, bool)>,
    /// The signs of the characters the font lacks, of the texts as they were laid out ([`cell::sign_of`]).
    signs: (Option<Rc<Laid>>, HashMap<char, String>),
}

impl Canvas {
    /// The texts of the font `font` as they are left while another one shows.
    fn leave(&self, font: u64) -> Left {
        let stack = &self.stack;
        let (texts, made, changed) = (stack.saved(), stack.made(), stack.noted().is_some());
        let eye = self.before.map_or(self.eye, |(eye, _)| eye);
        let place = |spot: Spot| Some((stack.texts().position(|text| text.id == spot.text)?, spot));
        let held = self.held.and_then(place).or_else(|| self.before.and_then(|(_, held)| held).and_then(place));
        Left { font, texts, kept: stack.kept(), known: stack.known.clone(), changed, made, eye, fitted: self.fitted, held }
    }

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

    /// The text one works in: the one in use, else the one that was last, or that now stands in its place, else the first one.
    pub fn text(&self) -> Option<&Text> {
        let last = || self.used.and_then(|(id, at)| self.stack.get(id).or_else(|| self.stack.texts().take(at + 1).last()));
        self.in_use().and_then(|id| self.stack.get(id)).or_else(last).or_else(|| self.stack.texts().next())
    }

    /// Remembers the line in use, for when none is.
    fn note_use(&mut self) {
        if let Some(id) = self.in_use() {
            self.used = self.stack.texts().position(|text| text.id == id).map(|at| (id, at));
        }
    }

    /// The strip under the canvas, or a key that chooses a master, is about to go to another place on the axes: with no line in
    /// use that is for the last one, which comes into use as it goes there. No letter of it is held.
    fn take_up(&mut self) {
        if self.in_use().is_none()
            && let Some(id) = self.text().map(|text| text.id)
        {
            (self.last, self.chosen, self.led) = (Some(id), None, true);
        }
    }

    /// The line in use: that of the letter one holds or let go of last, or with the caret. `None` after a click beside all
    /// lines: what one types or presses in Glyphs then begins a new one, like the line that was in use last.
    pub fn in_use(&self) -> Option<TextId> {
        self.held.map(|spot| spot.text).or(self.last).filter(|id| self.stack.get(*id).is_some())
    }

    /// Nothing is selected any more: no letter and no line.
    pub fn deselect(&mut self, cx: &mut PlaceCx<'_>) {
        self.note_use();
        (self.held, self.last, self.chosen) = (None, None, None);
        drop_inside(cx);
    }

    /// The line that is selected as a whole, by a click beside its letters or on its label.
    pub fn whole_line(&self) -> Option<TextId> {
        self.chosen.filter(|id| self.held.is_none() && self.in_use() == Some(*id))
    }

    /// Selects a line as a whole: no letter of it is held.
    fn choose_line(&mut self, id: TextId, cx: &mut PlaceCx<'_>) {
        cx.old_window().tools.selection = Selection::new();
        self.let_go();
        self.work_in(id, cx);
        self.chosen = Some(id);
    }

    /// A click where [`Canvas::is_beside`] says so: in the band of a line it selects that line, elsewhere it deselects.
    pub fn click_beside(&mut self, at: Pos2, cx: &mut PlaceCx<'_>) {
        let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
        let line = self.laid.blocks.iter().find(|block| at.y >= y(self.top_of(block)) && at.y < y(block.bottom)).map(|block| block.text);
        match line {
            Some(id) => self.choose_line(id, cx),
            None => self.deselect(cx),
        }
    }

    /// Where something under a line goes that begins at `y` on the screen and reaches `need` further down: it stays over the
    /// row that covers the lower part of the paper. What is below the paper stays there.
    fn uncovered(&self, y: f32, need: f32) -> f32 {
        let end = self.eye.paper.bottom();
        if self.covered <= 0.0 || y >= end { y } else { y.min(end - self.covered - need) }
    }

    /// Whether a point of the screen is on a label or on what else stands over the canvas.
    pub fn is_covered(&self, at: Pos2) -> bool {
        self.labelled.iter().any(|rect| rect.contains(at))
    }

    /// Whether a point of the screen is beside the letters of every line and the labels, and away from the numbers under the
    /// letters ([`Canvas::click_beside`]).
    pub fn is_beside(&self, at: Pos2) -> bool {
        let near = |line: &Line| {
            let area = line.area();
            let (from, to) = (self.eye.to_screen((area.x0, area.y0).into()), self.eye.to_screen((area.x1, area.y1).into()));
            Rect::from_min_max(from, pos2(to.x, to.y + NUMBERS)).expand2(vec2(gap::M, 0.0)).contains(at)
        };
        !self.laid.lines.iter().any(near) && !self.is_covered(at)
    }

    /// Works in a line without holding one of its letters, at its place on the axes.
    fn work_in(&mut self, id: TextId, cx: &mut PlaceCx<'_>) {
        if self.in_use() == Some(id) {
            return;
        }
        (self.held, self.last) = (None, Some(id));
        self.place(cx);
        self.tell(cx);
    }

    /// Has the window stand where the line in use does on every axis: what is read and changed there from then on is of its
    /// weight. Of a line whose rows have weights of their own the window keeps the one of these it has while no letter is held.
    fn place(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(id) = self.in_use() else { return };
        let Some(at) = self.weight_at().cloned() else { return };
        let own = |text: &Text| text.own.values().filter_map(|own| own.at.clone()).collect::<Vec<At>>();
        let rows = self.stack.get(id).filter(|_| self.held.is_none()).map(own).unwrap_or_default();
        let now = cx.view.key();
        if rows.iter().any(|at| self.stands.view(at, cx).key() == now) {
            return;
        }
        let view = self.stands.view(&at, cx);
        if view.key() != cx.view.key() {
            cx.hold_line(&view);
        }
    }

    /// Leads a line to `to`, in design units, on the axis at the place `axis` of the font. It keeps its place on the others, its
    /// weight among them. It is done at once: what one presses next may bring another line into use.
    pub fn set_axis(&mut self, id: TextId, axis: usize, to: f64, cx: &mut PlaceCx<'_>) {
        self.adopt(id, cx);
        let Some(mut location) = cx.view.weight().map(|weight| weight.location.clone()) else { return };
        let Some(slot) = location.get_mut(axis).filter(|slot| **slot != to) else { return };
        *slot = to;
        let view = self.stands.view(&At { name: String::new(), location }, cx);
        cx.choose_view(&view);
        self.weigh(cx);
        self.lay(cx);
        self.tell(cx);
    }

    /// Gives a line the weight of `view`, which is one of the row at its own place. Its rows have none of their own any more.
    fn set_weight(&mut self, id: TextId, view: &View, cx: &mut PlaceCx<'_>) {
        let Some(at) = view.weight().map(At::of) else { return };
        self.adopt(id, cx);
        self.look(id, |text| {
            text.at = at;
            text.own.values_mut().for_each(|own| own.at = None);
        });
        cx.choose_view(view);
        self.lay(cx);
        self.tell(cx);
    }

    /// The person changes something about a line: an offered one is theirs from then on. Returns whether it was offered.
    pub fn adopt(&mut self, id: TextId, cx: &mut PlaceCx<'_>) -> bool {
        let offered = self.strip_id() == Some(id);
        if offered {
            self.keep(cx);
        }
        self.work_in(id, cx);
        offered
    }

    /// Gives a line another size or line spacing: an undo step, the whole of a drag one.
    pub fn measure(&mut self, id: TextId, size: f32, lead: f32, cx: &mut PlaceCx<'_>) {
        let offered = self.adopt(id, cx);
        self.stay_sized();
        if offered {
            // The step that made it the person's has it.
            let (size, lead) = (size.clamp(*SIZES.start(), *SIZES.end()), lead.clamp(*LEADS.start(), *LEADS.end()));
            self.stack.look(id, |text| (text.size, text.lead) = (size, lead));
        } else {
            let depth = depth(cx);
            self.stack.measure(id, depth, size, lead);
        }
    }

    /// Breaks a line in two at its caret ([`Stack::split`]).
    fn split_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        let (depth, offered) = (depth(cx), self.strip_id() == Some(id));
        let new = self.stack.split(depth, id)?;
        if offered {
            self.before = None;
        }
        self.lay(cx);
        Some(new)
    }

    /// Makes lines of the rows that were just written into one ([`Stack::part`]).
    fn part_text(&mut self, id: TextId, new: Range<usize>, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        let last = self.stack.part(id, new)?;
        self.lay(cx);
        Some(last)
    }

    /// Puts what stands in a line behind the one over it ([`Stack::join`]).
    fn join_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) -> Option<(TextId, usize)> {
        // Into the offered line nothing goes before it is the person's; it is the last one, so it is never the upper.
        let (depth, offered) = (depth(cx), self.strip_id() == Some(id));
        let joined = self.stack.join(depth, id)?;
        if offered {
            self.before = None;
        }
        self.lay(cx);
        Some(joined)
    }

    /// A press on the letter `name` in Glyphs, while no caret stands in a text: it takes the place of the held letter, and
    /// the view stays; without one it begins a new line. `false` when the canvas is full.
    pub fn pick(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        if let Some(spot) = self.held.and_then(|spot| self.put(spot, name, cx)) {
            self.hold(spot, cx);
            return true;
        }
        self.begin_with(name, cx)
    }

    /// Begins a new line with the letter `name` and holds it. `false` when the canvas is full.
    fn begin_with(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        let new = item(&cx.view.doc, name);
        let Some(id) = self.new_text(cx) else { return false };
        self.write(id, cx, |text| {
            let _ = text.replace(0..0, vec![new]);
        });
        self.stack.rest();
        self.hold(Spot { text: id, item: 0, nth: 0 }, cx);
        self.reveal_held();
        true
    }

    /// Puts the letter `name` in the place of the one at `spot`, as a step of its own, and gives its place. Letters that
    /// became one glyph go together. `None`, with nothing changed, where no letter of a text stands.
    pub fn put(&mut self, spot: Spot, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> Option<Spot> {
        let (line, letter) = self.laid.find(spot)?;
        let items = self.laid.lines.get(line)?.letters.get(letter)?.items.clone();
        if items.is_empty() {
            return None;
        }
        let (at, new) = (items.start, item(&cx.view.doc, name));
        self.write(spot.text, cx, |text| {
            let _ = text.replace(items, vec![new]);
        });
        self.stack.rest();
        Some(Spot { text: spot.text, item: at, nth: 0 })
    }

    /// An empty line goes when one leaves it. While one `types`, the one with the caret stays.
    fn sweep(&mut self, types: bool, cx: &mut PlaceCx<'_>) {
        let stays = self.in_use().filter(|_| types);
        if self.stack.litter(stays) {
            self.stay();
            // Of an empty line one was in, the end of the one over it is held.
            let left =
                self.held.map(|spot| spot.text).filter(|id| Some(*id) != stays && self.stack.get(*id).is_some_and(|text| text.items.is_empty()));
            let over = left.and_then(|id| self.stack.beside(id, -1)).filter(|text| !text.items.is_empty());
            let over = over.map(|text| Spot { text: text.id, item: text.items.len() - 1, nth: 0 });
            self.stack.sweep(stays);
            self.lay(cx);
            if let Some(spot) = over.filter(|spot| self.laid.find(*spot).is_some()) {
                self.hold(spot, cx);
            }
        }
    }

    /// Holds no letter, until one is pressed or asked for.
    fn let_go(&mut self) {
        self.last = self.held.take().map(|spot| spot.text).or(self.last);
        self.chosen = None;
    }

    /// Holds a letter. The window goes to it and to the place of its line on the axes; that ends a change that is open for
    /// another. Where no letter stands, as at the caret in an empty line, the window goes to the place alone.
    pub fn hold(&mut self, spot: Spot, cx: &mut PlaceCx<'_>) {
        (self.held, self.was, self.chosen) = (Some(spot), Some(spot), None);
        let Some((name, view)) = self.held().map(|(line, letter)| (Arc::clone(&letter.name), line.view.clone())) else {
            self.place(cx);
            // A letter the window went to meanwhile is still to be brought.
            if let Some((_, at, asked)) = &mut self.told {
                (*at, *asked) = (cx.view.weight().map(At::of), cx.focus.asked);
            }
            return;
        };
        if !name.is_empty() {
            cx.hold(&name);
        }
        cx.hold_line(&view);
        self.tell(cx);
    }

    fn tell(&mut self, cx: &PlaceCx<'_>) {
        self.told = Some((Arc::clone(&cx.focus.glyph), cx.view.weight().map(At::of), cx.focus.asked));
    }

    /// Holds the letter `name` where a text has it: in the text one works in, else in the first one from the top.
    pub fn go(&mut self, name: &str, cx: &mut PlaceCx<'_>) -> bool {
        if self.held().is_some_and(|(_, letter)| &*letter.name == name) {
            self.reveal_held();
            return true;
        }
        let laid = Rc::clone(&self.laid);
        let now = self.text().map(|text| text.id);
        let find = |here: bool| {
            let mut lines = laid.lines.iter().filter(|line| (Some(line.text) == now) == here);
            lines.find_map(|line| Some((line.spot(line.named(name)?)?, line.area())))
        };
        let Some((spot, area)) = find(true).or_else(|| find(false)) else { return false };
        self.hold(spot, cx);
        // Of its line as much as there is room for, and the letter in any case.
        self.reveal(area);
        self.reveal_held();
        true
    }

    /// Holds the letter `name` in a line that stands at the weight of `view`, the one worked in before others. `false` where no
    /// line does.
    fn go_at(&mut self, name: &str, view: &View, cx: &mut PlaceCx<'_>) -> bool {
        let key = view.key();
        self.go_where(name, |line| line.view.key() == key, cx)
    }

    /// Holds the letter `name` in a line that is one of `these`: the one that is held, else the first of the text one works in
    /// before others.
    fn go_where(&mut self, name: &str, these: impl Fn(&Line) -> bool, cx: &mut PlaceCx<'_>) -> bool {
        let laid = Rc::clone(&self.laid);
        let now = self.text().map(|text| text.id);
        let find = |here: bool| {
            let mut lines = laid.lines.iter().filter(|line| (Some(line.text) == now) == here && these(line));
            lines.find_map(|line| line.spot(line.named(name)?))
        };
        let held = self.held.filter(|_| self.held().is_some_and(|(line, letter)| &*letter.name == name && these(line)));
        let Some(spot) = held.or_else(|| find(true)).or_else(|| find(false)) else { return false };
        self.hold(spot, cx);
        self.reveal_held();
        true
    }

    /// Leads the line in use to the place of `view`, with the letter that is held.
    fn lead_to(&mut self, view: &View, cx: &mut PlaceCx<'_>) {
        cx.hold_line(view);
        let held = self.held;
        self.weigh(cx);
        // Another row of the text may stand there: the row of the held letter goes there too, for it was asked for in its word or
        // its pair.
        if let Some(spot) = held.filter(|_| self.held != held)
            && let Some(row) = self.stack.get(spot.text).map(|text| text.row_of(spot.item))
        {
            let at = cx.view.weight().map(At::of);
            self.held = held;
            self.look(spot.text, |text| {
                if let Some(own) = text.own.get_mut(&row) {
                    own.at = at;
                }
            });
        }
        self.lay(cx);
        self.tell(cx);
    }

    /// What led the window where it is, if that happened since it was told last ([`Focus::why`]). For another letter than the one
    /// it had it is that letter, whatever was chosen after it.
    fn meant(&self, cx: &PlaceCx<'_>) -> Option<Why> {
        let (glyph, _, asked) = self.told.as_ref()?;
        let (new, away) = (*asked != cx.focus.asked, self.is_led_away(cx));
        match cx.focus.why {
            Why::Line if new => Some(Why::Line),
            // Asked for in the Edit of the other side, which shows it.
            Why::Letter(Some(slot)) if new && slot != cx.slot => Some(Why::Line),
            why @ Why::Letter(_) if new && away => Some(why),
            _ if *glyph != cx.focus.glyph => Some(Why::Letter(None)),
            _ => away.then_some(Why::Weight),
        }
    }

    /// The Edit of the other side took hold of a letter or a line. Linked sides show the same letter at the same weight: a line
    /// here that stands there and has it, else a text offered for it. No line goes anywhere for that.
    fn show_too(&mut self, cx: &mut PlaceCx<'_>) {
        let (name, view, asked) = (Arc::clone(&cx.focus.glyph), cx.view.clone(), cx.focus.asked);
        let same = self.told.as_ref().is_some_and(|(told, ..)| *told == name);
        let held = self.held().map(|(line, letter)| letter.name == name && line.view.key() == view.key());
        let there = match held {
            Some(there) => there,
            None => same && self.in_use().is_some() && self.stands_at(&view, cx),
        };
        if there || cx.view.doc.font.glyph(&name).is_none() {
            return;
        }
        if !self.go_at(&name, &view, cx) {
            self.offer_letter(&name, cx);
            self.lead_to(&view, cx);
        }
        if !same {
            self.opened = self.opened.or(Some(Opened::Large));
        }
        // The other side has nothing to follow in turn.
        if cx.focus.glyph == name && cx.view.key() == view.key() {
            cx.focus.asked = asked;
        }
    }

    /// Whether the text in use, or a row of it, stands at the weight of `view`.
    fn stands_at(&mut self, view: &View, cx: &mut PlaceCx<'_>) -> bool {
        let Some(text) = self.text() else { return false };
        let all: Vec<At> = std::iter::once(&text.at).chain(text.own.values().filter_map(|own| own.at.as_ref())).cloned().collect();
        all.iter().any(|at| self.stands.view(at, cx).key() == view.key())
    }

    /// Whether the window went to another place on the axes since it was told where the line in use stands.
    fn is_led_away(&self, cx: &PlaceCx<'_>) -> bool {
        self.told.as_ref().is_some_and(|(_, at, _)| *at != cx.view.weight().map(At::of))
    }

    /// Holds the letter `name` where a text has the word `items` with it at `item`: in a line that stands at the weight of `view`
    /// before others, and among those in the text one works in.
    fn go_in_word(&mut self, name: &str, items: &[Item], item: usize, view: Option<&View>, cx: &mut PlaceCx<'_>) -> bool {
        if items.is_empty() {
            return false;
        }
        let laid = Rc::clone(&self.laid);
        let (now, held, key) = (self.text().map(|text| text.id), self.held, view.map(View::key));
        let words = self.stack.texts().flat_map(|text| {
            let all = text.items.items().windows(items.len()).enumerate().filter(move |(_, some)| *some == items);
            all.map(move |(from, _)| Spot { text: text.id, item: from + item, nth: 0 })
        });
        let found = words.filter_map(|spot| {
            let (line, letter) = laid.find(spot)?;
            let line = laid.lines.get(line)?;
            (&*line.letters.get(letter)?.name == name).then_some((spot, line))
        });
        let far = |line: &Line| key.as_ref().is_some_and(|key| line.view.key() != *key);
        let Some((spot, line)) = found.min_by_key(|(spot, line)| (far(line), Some(spot.text) != now, Some(*spot) != held)) else { return false };
        self.hold(spot, cx);
        self.reveal(line.area());
        true
    }

    fn reveal_held(&mut self) {
        if let Some(area) = self.held().map(|(line, letter)| letter_area(line, letter)) {
            self.reveal(area);
        }
    }

    /// The room of what one works on: the caret while one types, else the held letter.
    fn hand_area(&self) -> Option<Area> {
        if !self.types {
            return self.held().map(|(line, letter)| letter_area(line, letter));
        }
        let text = self.text()?;
        let caret = text.items.cursor();
        let line = self.laid.lines.iter().find(|l| l.text == text.id && l.items.start <= caret && caret <= l.items.end)?;
        let x = line.left + line.caret_x(caret) * line.scale;
        Some(Area::new(x, line.top, x, line.bottom))
    }

    /// Where a part of the canvas is on the screen.
    fn on_screen(&self, area: Area) -> Rect {
        Rect::from_two_pos(self.eye.to_screen((area.x0, area.y0).into()), self.eye.to_screen((area.x1, area.y1).into()))
    }

    /// Zooms by a factor around what one works on, also where that was out of view; with neither a letter nor a caret around
    /// the middle of the paper.
    pub fn zoom_by(&mut self, by: f64) {
        let desk = self.desk();
        let middle = desk.center();
        let mut about = middle;
        if let Some(area) = self.hand_area() {
            if !self.on_screen(area).intersects(desk) {
                self.eye.pull(middle - self.on_screen(area).center());
            }
            about = self.on_screen(area).clamp(middle);
        }
        self.eye.grow(by, about);
        self.keep_line();
        self.zoomed = self.eye.zoom;
        self.reveal_hand();
    }

    /// Brings what one works on into view, where the paper has room for all of it.
    fn reveal_hand(&mut self) {
        let Some(area) = self.hand_area() else { return };
        let (room, desk) = (self.on_screen(area), self.desk());
        if room.width() <= desk.width() && room.height() <= desk.height() {
            self.reveal(area);
        }
    }

    /// The line in use stands wholly in view where the paper is wide enough for it: when a part of it is out of view, it begins
    /// at the gutter again.
    fn keep_line(&mut self) {
        let desk = self.desk();
        if !self.whole || self.fresh.is_some() || !desk.is_positive() {
            return;
        }
        let Some(id) = self.text().map(|text| text.id) else { return };
        let mut lines = self.laid.lines.iter().filter(|line| line.text == id).peekable();
        let to_left = lines.peek().is_some_and(|line| line.to_left);
        let Some(area) = lines.map(Line::area).reduce(|a, b| a.union(b)).filter(Area::is_finite) else { return };
        let top = self.laid.blocks.iter().find(|block| block.text == id).map_or(area.y0, |block| self.top_of(block));
        let (zoom, paper, edge) = (self.eye.zoom, self.eye.paper, f64::from(self.edge));
        if area.width() * zoom + GUTTER + AHEAD > f64::from(desk.width()) {
            return;
        }
        let all = self.on_screen(area);
        if all.left() < desk.left() || all.right() > desk.right() {
            self.eye.at.x = if to_left { area.x1 + (GUTTER - f64::from(paper.width())) / zoom } else { area.x0 - (GUTTER + edge) / zoom };
        }
        if (area.y1 - top) * zoom <= f64::from(desk.height()) {
            let x = self.eye.at.x;
            self.eye.show(Area::new(x, top - edge / zoom, x, area.y1));
        }
    }

    /// After a zoom by the wheel, a pinch or a click of the Zoom tool.
    fn follow_zoom(&mut self) {
        if (self.eye.zoom - self.zoomed).abs() > 1e-9 {
            self.zoomed = self.eye.zoom;
            self.keep_line();
        }
    }

    /// Once a line that got another size stands still, brings what one works on into view.
    fn follow_size(&mut self) {
        if self.sized && self.whole && self.fresh.is_none() {
            self.sized = false;
            self.keep_line();
            self.reveal_hand();
        }
    }

    /// Looks at the canvas as `eye` does.
    pub fn frame(&mut self, eye: Eye) {
        self.eye = Eye { paper: self.eye.paper, ..eye };
        self.zoomed = eye.zoom;
    }

    /// Fits the held letter to the paper and remembers the view from before; where it is fitted already, with `back` set,
    /// goes back to that one. Without a letter it is the line, and on an empty canvas the first view.
    pub fn fit_glyph(&mut self, back: bool) {
        let [glyph, line, _] = self.fits();
        let Some(eye) = glyph.or(line) else {
            let home = self.home(true);
            self.frame(home);
            return;
        };
        if !alike(&eye, &self.eye) {
            self.away = Some(self.eye);
            self.frame(eye);
        } else if back && let Some(away) = self.away.take() {
            self.frame(away);
        }
    }

    /// Moves the view by hand.
    pub fn pull(&mut self, by: Vec2) {
        let before = self.eye;
        self.eye.pull(by);
        self.stop_at_the_end(&before);
    }

    /// A view moved by hand goes no further than to where half of the paper is empty; what is smaller than that stays in view
    /// as a whole. A view that was further out already may stay there.
    pub fn stop_at_the_end(&mut self, before: &Eye) {
        let areas = self.laid.lines.iter().map(Line::area);
        let Some(all) = areas.reduce(|a, b| a.union(b)).filter(Area::is_finite) else { return };
        let (desk, zoom, edge) = (self.desk(), self.eye.zoom, f64::from(self.edge) / self.eye.zoom);
        let top = self.laid.blocks.first().map_or(all.y0, |block| self.top_of(block).min(all.y0));
        // `at` is where the paper begins on the canvas, `was` where it did.
        let one = |at: f64, was: f64, (low, high): (f64, f64), room: f32| {
            let (room, size) = (f64::from(room) / zoom, high - low);
            let least = low - (room / 2.0).max(room - size) - edge;
            let most = high - (room / 2.0).min(size) - edge;
            if at < least {
                at.max(least.min(was))
            } else if at > most {
                at.min(most.max(was))
            } else {
                at
            }
        };
        self.eye.at.x = one(self.eye.at.x, before.at.x, (all.x0, all.x1), desk.width());
        self.eye.at.y = one(self.eye.at.y, before.at.y, (top, all.y1), desk.height());
    }

    /// The view in which `area` fills the paper, zoomed at most `most` times.
    fn filled(&self, area: Area, most: f64) -> Option<Eye> {
        let desk = self.desk();
        if !desk.is_positive() {
            return None;
        }
        let part = |room: f32, free: f32, takes: f64| f64::from(room - 2.0 * free.min(room * FREE_PART)) / takes.max(1.0);
        let zoom = part(desk.width(), FREE.x, area.width()).min(part(desk.height(), FREE.y, area.height()));
        let mut eye = self.eye;
        eye.grow(zoom.min(most) / eye.zoom, desk.center());
        let by = desk.center() - eye.paper.min;
        eye.at = (area.center().x - f64::from(by.x) / eye.zoom, area.center().y - f64::from(by.y) / eye.zoom).into();
        Some(eye).filter(|eye| eye.at.x.is_finite() && eye.at.y.is_finite())
    }

    /// The views of Fit Glyph, Fit Line and Fit All Lines: the held letter, the line one works in and all lines fill the paper.
    pub fn fits(&self) -> [Option<Eye>; 3] {
        let lines = &self.laid.lines;
        let held = self.held();
        let glyph = held.and_then(|(line, letter)| self.filled(whole_glyph(line, letter), f64::INFINITY));
        let now = self.text().map(|text| text.id);
        let used = held.map(|(line, _)| line).or_else(|| lines.iter().find(|line| Some(line.text) == now)).or_else(|| lines.first());
        let line = used.and_then(|line| self.filled(line.area(), f64::INFINITY));
        let all = lines.iter().map(Line::area).reduce(|a, b| a.union(b)).and_then(|area| self.filled(area, 1.0));
        [glyph, line, all]
    }

    /// The line, where in it `on` begins, and how wide that is, in font units.
    fn room(&self, text: TextId, row: usize, on: On) -> Option<(&Line, f64, f64)> {
        if let On::Letter(spot) = on {
            let (line, letter) = self.laid.find(spot)?;
            let line = self.laid.lines.get(line)?;
            let letter = line.letters.get(letter)?;
            return Some((line, letter.x, letter.drawn.width));
        }
        let line = self.laid.lines.iter().find(|line| line.text == text && line.row == row)?;
        Some(match on {
            On::Caret(item) => (line, line.caret_x(item), 0.0),
            _ => (line, 0.0, line.width),
        })
    }

    /// What of a letter, a caret or a line shows on the paper, as something to hold in place: the middle of that, on the
    /// baseline or as near to it as shows. `None` when nothing of it does.
    fn still_at(&self, text: TextId, row: usize, on: On) -> Option<Still> {
        let desk = self.desk();
        let (line, x, width) = self.room(text, row, on)?;
        let stage = self.eye.stage(line, x);
        let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
        let all = Rect::from_min_max(pos2(stage.origin.x, y(line.top)), pos2(stage.x(width), y(line.bottom)));
        let seen = all.intersect(desk);
        if !all.is_finite() || seen.is_negative() || stage.scale <= 0.0 {
            return None;
        }
        let at = pos2(seen.center().x, stage.origin.y.min(seen.bottom()).max(seen.top()));
        let part = if all.width() > 0.0 { f64::from((at.x - all.left()) / all.width()) } else { 0.0 };
        let up = f64::from((stage.origin.y - at.y) / stage.scale);
        Some(Still { text, row, on, part, up, at, eye: self.eye })
    }

    /// The text one works in is about to be laid out anew: what one has in hand stays where it is on the screen. That is the
    /// caret while one types, else the held letter, and where neither shows, the middle of what shows of the text.
    fn stay(&mut self) {
        self.stay_at(false);
    }

    /// As [`Canvas::stay`] for another size or line spacing: without a held letter the line stays where it begins.
    fn stay_sized(&mut self) {
        self.sized = true;
        self.stay_at(true);
    }

    fn stay_at(&mut self, sized: bool) {
        // Texts that were just opened get a view of their own, and a change that is not laid out yet goes on.
        if self.fresh.is_some() || self.still.is_some_and(|still| (still.eye.at, still.eye.zoom) == (self.eye.at, self.eye.zoom)) {
            return;
        }
        self.still = None;
        let Some(text) = self.text().filter(|_| self.desk().is_positive()) else { return };
        let (id, caret) = (text.id, text.items.cursor());
        if sized && (self.types || self.held.is_none()) {
            let first = self.laid.lines.iter().find(|line| line.text == id);
            self.still = first.map(|line| Still {
                text: id,
                row: line.row,
                on: On::Start,
                part: 0.0,
                up: 0.0,
                at: self.eye.to_screen(start_of(line)),
                eye: self.eye,
            });
            return;
        }
        let hand =
            if self.types { Some((text.row_of(caret), On::Caret(caret))) } else { self.held.map(|spot| (text.row_of(spot.item), On::Letter(spot))) };
        self.still = hand.and_then(|(row, on)| self.still_at(id, row, on)).or_else(|| {
            let lines = self.laid.lines.iter().filter(|line| line.text == id);
            let seen: Vec<Still> = lines.filter_map(|line| self.still_at(id, line.row, On::Line)).collect();
            seen.get(seen.len() / 2).copied()
        });
    }

    /// Moves the view so that what is held in place stands where it stood, until the texts are laid out for good.
    fn settle_still(&mut self) {
        let Some(mut still) = self.still.take() else { return };
        if (still.eye.at, still.eye.zoom) != (self.eye.at, self.eye.zoom) {
            return;
        }
        let there = self.room(still.text, still.row, still.on);
        let there = there.map(|(line, x, width)| match still.on {
            On::Start => start_of(line),
            _ => Point::new(line.left + (x + still.part * width) * line.scale, line.base - still.up * line.scale),
        });
        let Some(there) = there else { return };
        let mut eye = self.eye;
        eye.pull(still.at - eye.to_screen(there));
        if !(eye.at.x.is_finite() && eye.at.y.is_finite()) {
            return;
        }
        (self.eye, still.eye) = (eye, eye);
        if !self.whole {
            self.still = Some(still);
        }
    }

    /// Changes how a text looks: no undo step. What one has in hand stays where it is on the screen.
    pub fn look(&mut self, id: TextId, change: impl FnOnce(&mut Text)) {
        self.stay();
        self.stack.look(id, change);
    }

    /// Puts letters around every letter of the person's texts, or takes them away. They show and are measured with the lines
    /// and are no part of the texts: nobody holds them, and nothing is saved of them. A tool that puts them there takes
    /// them away when it is left. The held letter stays where it is.
    pub fn surround(&mut self, around: Option<Around>, cx: &mut PlaceCx<'_>) {
        let same = match (&self.around, &around) {
            (Some(now), Some(new)) => Rc::ptr_eq(now, new),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.stay();
        (self.around, self.from) = (around, None);
        self.lay(cx);
        if let Some(area) = self.held().map(|(line, letter)| letter_area(line, letter)) {
            self.reveal(area);
        }
    }

    /// Brings a part of the canvas into view, moving as little as needed.
    pub fn reveal(&mut self, area: Area) {
        // Texts that were just opened get a view of their own.
        if self.fresh.is_none() {
            let area = self.with_air(area);
            self.eye.show(area);
        }
    }

    /// `area` with the rulers' band and some room around it, which is no larger on a view that is zoomed in, and only what
    /// the paper has left.
    fn with_air(&self, area: Area) -> Area {
        let (desk, zoom) = (self.desk(), self.eye.zoom);
        let air = |room: f32, takes: f64| (AIR / zoom.max(1.0)).min((f64::from(room) / zoom - takes) / 2.0).max(0.0);
        let (x, y) = (air(desk.width(), area.width()), air(desk.height(), area.height()));
        let edge = f64::from(self.edge) / zoom;
        Area::new(area.x0 - x - edge, area.y0 - y - edge, area.x1 + x, area.y1 + y)
    }

    /// Once the texts stand still, brings a letter that was opened into view. One to draw in (`draws`) is fitted to the paper,
    /// unless it is large and wholly in view already. With another tool it is wholly in sight, and the view zooms out only for
    /// a letter larger than the paper.
    fn bring_whole(&mut self, draws: bool) {
        if !self.whole || self.fresh.is_some() || !self.desk().is_positive() {
            return;
        }
        let Some(opened) = self.opened.take() else { return };
        if draws && opened == Opened::Large {
            let large = self
                .held()
                .is_some_and(|(line, letter)| self.points(line) >= LARGE && self.desk().contains_rect(self.on_screen(whole_glyph(line, letter))));
            if !large {
                self.fit_glyph(false);
            }
            return;
        }
        let Some(area) = self.held().map(|(line, letter)| letter_area(line, letter)) else { return };
        let desk = self.desk();
        let (wide, high) = (area.width() * self.eye.zoom, area.height() * self.eye.zoom);
        if (wide > f64::from(desk.width()) || high > f64::from(desk.height()))
            && let Some(eye) = self.filled(area, self.eye.zoom)
        {
            self.frame(eye);
        }
        self.reveal(area);
    }

    /// Where the room of a text begins with its head, which is no higher on a view that is zoomed in: the first line stands
    /// as far under the name at every size and zoom.
    fn top_of(&self, block: &Block) -> f64 {
        let first = self.laid.lines.get(block.lines.start).filter(|_| !block.lines.is_empty());
        first.map_or(block.top, |line| line.top - lay::HEAD / self.eye.zoom.max(1.0))
    }

    /// The paper without the rulers, where they show.
    fn desk(&self) -> Rect {
        let paper = self.eye.paper;
        Rect::from_min_max(paper.min + Vec2::splat(self.edge), paper.max)
    }

    fn strip_id(&self) -> Option<TextId> {
        self.stack.strip().map(|offer| offer.text.id)
    }

    /// The view one begins with: the first line at the upper left of the paper, at the upper right where it is read from
    /// right to left, not zoomed. `strip`: the offered one counts too.
    fn home(&self, strip: bool) -> Eye {
        let desk = self.desk();
        let without = self.strip_id().filter(|_| !strip);
        let lines = || self.laid.lines.iter().filter(move |line| Some(line.text) != without);
        let mut eye = Eye { zoom: 1.0, at: (-GUTTER, -ABOVE).into(), ..self.eye };
        let Some(area) = lines().map(Line::area).reduce(|a, b| a.union(b)).filter(Area::is_finite) else { return eye };
        let to_left = lines().next().is_some_and(|line| line.to_left);
        let x = if to_left { area.x1 + GUTTER - f64::from(desk.width()) } else { area.x0 - GUTTER };
        let by = desk.min - self.eye.paper.min;
        eye.at = (x - f64::from(by.x), area.y0 - lay::HEAD - ABOVE - f64::from(by.y)).into();
        eye
    }

    /// The size at which every line stands comfortably on the paper; `None` without a letter.
    fn fitting(&self) -> Option<f32> {
        let desk = self.desk();
        let (mut wide, mut high) = (0.0_f64, 0.0_f64);
        for line in &self.laid.lines {
            let size = f64::from(self.stack.get(line.text)?.size);
            wide = wide.max(line.width * line.scale / size);
            high = high.max((line.bottom - line.top) / size);
        }
        if wide <= 0.0 || high <= 0.0 {
            return None;
        }
        let part = if self.stack.strip().is_some() { FILL_WITH_OFFER } else { FILL.1 };
        let size = (f64::from(desk.width()) * FILL.0 / wide).min(f64::from(desk.height()) * part / high) as f32;
        size.is_finite().then(|| size.round().clamp(*SIZES.start(), *SIZES.end()))
    }

    /// Gives texts that were just opened a view of them, and words nobody asked for the size that suits the paper. That
    /// takes some passes, until the lines are shaped and the panels stand; the first thing the person does ends it.
    /// Returns whether something moved.
    fn settle_in(&mut self, window: Vec2, cx: &mut PlaceCx<'_>) -> bool {
        self.fit_again(window);
        let Some(mut fresh) = self.fresh.take() else { return false };
        let moved = fresh.eye.is_some_and(|eye| (eye.at, eye.zoom) != (self.eye.at, self.eye.zoom));
        if moved || (fresh.size.is_some() && self.stack.made()) {
            return false;
        }
        if !self.desk().is_positive() {
            self.fresh = Some(fresh);
            return false;
        }
        let mut still = true;
        if let Some(now) = fresh.size
            && let Some(size) = self.fitting().filter(|size| *size != now)
        {
            self.stack.fit(now, size);
            self.lay(cx);
            fresh.size = Some(size);
            still = false;
        }
        let mut eye = self.home(true);
        if let Some((line, letter)) = self.held() {
            eye.show(letter_area(line, letter).inflate(AIR, AIR));
        }
        still &= (eye.at, eye.zoom) == (self.eye.at, self.eye.zoom);
        if let Some((_, held)) = self.before {
            self.before = Some((self.home(false), held));
        }
        self.eye = eye;
        fresh.eye = Some(eye);
        if !still || !self.whole {
            self.fresh = Some(fresh);
        } else {
            // An offered text has a view of its own while it shows.
            let eye = self.before.map_or(eye, |(eye, _)| eye);
            self.fitted = Some(Fitted { size: fresh.size, eye, room: (self.desk().width(), window) });
        }
        !still
    }

    /// Begins to fit the texts anew when the paper has another width or the window another size than they were fitted to.
    /// The first thing the person does to the view, or to words nobody asked for, ends that. While an offered
    /// text shows, the view is that of this one, and the others wait.
    fn fit_again(&mut self, window: Vec2) {
        if self.fresh.is_some() || self.stack.strip().is_some() || !self.desk().is_positive() {
            return;
        }
        let Some(fitted) = self.fitted else { return };
        if (fitted.eye.at, fitted.eye.zoom) != (self.eye.at, self.eye.zoom) || (fitted.size.is_some() && self.stack.made()) {
            self.fitted = None;
        } else if fitted.room != (self.desk().width(), window) {
            self.fresh = Some(Fresh { size: fitted.size, eye: Some(fitted.eye) });
        }
    }

    /// Where the middle of a text's label stands on the screen, while it shows. That of the line in use stays under the
    /// ruler as long as the line shows.
    fn head_of(&self, block: &Block) -> Option<f32> {
        let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
        let desk = self.desk();
        let mut at = y(self.top_of(block)) + HEAD_DOWN;
        // The label of a line larger than the paper stays in sight.
        if self.in_use() == Some(block.text) {
            at = at.max(desk.top() + HEAD_DOWN).min(y(block.bottom) - HEAD_DOWN);
        }
        let shows = lay::HEAD * self.eye.zoom >= HEAD_FROM;
        (shows && at - HEAD_DOWN / 2.0 >= desk.top() && at < desk.bottom()).then_some(at)
    }

    /// A text of the size of the one worked in and at its place on every axis.
    pub fn like(&self, items: Vec<Item>, cx: &PlaceCx<'_>) -> Text {
        let held = self.held().and_then(|(line, _)| line.view.weight()).map(At::of);
        let at = held.or_else(|| self.weight_at().filter(|at| **at != At::default()).cloned());
        let at = at.or_else(|| cx.view.weight().map(At::of)).unwrap_or_default();
        Text::new(items, at, self.text().map_or(FIRST, |text| text.size))
    }

    /// Puts a text under the others in the place of the one offered last, holds its letter and shows it. The person's texts
    /// stay as and where they are.
    pub fn offer(&mut self, offer: Offer, cx: &mut PlaceCx<'_>) {
        if self.stack.strip().is_none() {
            self.before = Some((self.eye, self.held));
        }
        let spot = self.stack.offer(offer);
        self.lay(cx);
        if let Some(spot) = spot {
            self.hold(spot, cx);
        }
        let strip = self.stack.strip().map(|offer| offer.text.id);
        if let Some(block) = self.laid.blocks.last().filter(|b| Some(b.text) == strip) {
            let lines = self.laid.lines.get(block.lines.clone()).unwrap_or_default();
            let wide = lines.iter().map(Line::area).reduce(|a, b| a.union(b)).unwrap_or_default();
            self.reveal(Area::new(wide.x0, self.top_of(block), wide.x1, wide.y1));
            // Of a text larger than the paper the letter shows.
            self.reveal_held();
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
        self.want(name, cx);
    }

    /// Offers the letters another place asks for by their names in `glyphs`, side by side and as they are. `false` when it
    /// asks for fewer than two the font has.
    fn offer_letters(&mut self, at: &Value, cx: &mut PlaceCx<'_>) -> bool {
        let doc = Rc::clone(&cx.view.doc);
        let asked = at.get("glyphs").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        let names: Vec<Arc<str>> = asked.filter(|name| doc.font.glyph(name).is_some()).take(MAX_TEXT).map(Arc::from).collect();
        if names.len() < 2 {
            return false;
        }
        let mut items = Vec::with_capacity(names.len() + names.len() / IN_A_ROW);
        for (i, name) in names.iter().enumerate() {
            if i > 0 && i.is_multiple_of(IN_A_ROW) {
                items.push(Item::LineBreak);
            }
            items.push(item(&doc, name));
        }
        let mut text = self.like(items, cx);
        text.plain = true;
        let mut title: Vec<String> = names.iter().take(NAMED).map(|name| doc.show(name)).collect();
        if names.len() > NAMED {
            title.push("…".into());
        }
        self.offer(Offer { by: "letter", name: title.join(" "), text, hold: Some(0) }, cx);
        true
    }

    /// Offers the letter `name` in every weight of the row that has a drawing of it, each in a line of its own. The line of
    /// the held weight is held.
    fn offer_weights(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let Some(glyph) = doc.font.glyph(name) else { return };
        let has = |weight: &Weight| weight.drawn.as_deref().is_some_and(|id| glyph.layer(id).is_some());
        let drawn: Vec<(usize, &Weight)> = doc.weights.iter().enumerate().filter(|(_, weight)| has(weight)).collect();
        let mut items = Vec::with_capacity(2 * drawn.len());
        for _ in &drawn {
            if !items.is_empty() {
                items.push(Item::LineBreak);
            }
            items.push(item(&doc, name));
        }
        if items.is_empty() {
            return;
        }
        let mut text = self.like(items, cx);
        text.plain = true;
        // The row is that of the window.
        text.at = cx.view.weight().map_or(text.at, At::of);
        // The numbers under a letter stand between its line and the next.
        text.lead = (1.0 + NUMBERS / text.size).min(*LEADS.end());
        text.own = drawn.iter().enumerate().map(|(row, (_, weight))| (row, Own { at: Some(At::of(weight)), features: None })).collect();
        // A line break stands between two letters.
        let hold = drawn.iter().position(|(weight, _)| *weight == cx.view.weight).unwrap_or(0) * 2;
        self.offer(Offer { by: "weights", name: doc.show(name), text, hold: Some(hold) }, cx);
    }

    /// The text just offered is for the letter `name`: it opens as itself, whatever the font's features make of it.
    pub fn want(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        self.wanted = self.strip_id().map(|id| (id, Arc::clone(name)));
        self.insist(cx);
    }

    /// Once the text offered for a letter is shaped: where the font's features made something else of the letter, a form
    /// of it or its parts, the text shows its letters as they are. The letter asked for is the one that opens.
    fn insist(&mut self, cx: &mut PlaceCx<'_>) {
        if !self.whole {
            return;
        }
        let Some((id, name)) = self.wanted.take() else { return };
        let other = self.held().is_some_and(|(line, letter)| line.text == id && letter.name != name);
        if let Some(spot) = self.held.filter(|_| other && self.strip_id() == Some(id)) {
            self.stack.look(id, |text| text.plain = true);
            self.lay(cx);
            self.hold(spot, cx);
        }
    }

    /// Brings the caret of a text into view, with room for more letters on both sides of it; a line the paper has room for
    /// stands in view as a whole ([`Canvas::keep_line`]). Of a line higher than the paper the baseline shows, with more room over it than under it. `false` while the text does not stand still yet.
    pub fn reveal_caret(&mut self, id: TextId, caret: usize) -> bool {
        if !self.whole || self.fresh.is_some() || !self.eye.paper.is_positive() {
            return false;
        }
        self.keep_line();
        let laid = Rc::clone(&self.laid);
        let Some(line) = laid.lines.iter().find(|l| l.text == id && l.items.start <= caret && caret <= l.items.end) else { return true };
        let zoom = self.eye.zoom;
        let (edge, air) = (f64::from(self.edge) / zoom, AIR / zoom);
        let x = line.left + line.caret_x(caret) * line.scale;
        let high = f64::from(self.eye.paper.height()) / zoom;
        let (top, bottom) = (line.top - edge - air, line.bottom + air);
        let (top, bottom) = if bottom - top <= high { (top, bottom) } else { (line.base - 0.4 * high, line.base + 0.15 * high) };
        let ahead = AHEAD.min(f64::from(self.desk().width()) / 3.0) / zoom;
        // Before the first letter there is nothing to see but the gutter.
        let gutter = GUTTER / zoom;
        let area = line.area();
        let (before, after) = (ahead.min(x - area.x0 + gutter), ahead.min(area.x1 - x + gutter));
        let (before, after) = if line.to_left { (ahead, after.max(0.0)) } else { (before.max(0.0), ahead) };
        self.eye.show(Area::new(x - edge - before, top, x + after, bottom));
        true
    }

    /// The offered text becomes the person's.
    pub fn keep(&mut self, cx: &mut PlaceCx<'_>) {
        let depth = depth(cx);
        if self.stack.keep(depth).is_some() {
            self.before = None;
        }
    }

    /// The offered text goes, and the view back to where it was before. The letter from before is held again, unless one of the
    /// texts is held by now.
    pub fn close(&mut self, cx: &mut PlaceCx<'_>) {
        if self.stack.close().is_none() {
            return;
        }
        let before = self.before.take();
        if let Some((eye, _)) = before {
            self.frame(eye);
        }
        self.lay(cx);
        if self.held().is_none() {
            let held = before.and_then(|(_, held)| held).filter(|spot| self.laid.find(*spot).is_some());
            let first = held.or_else(|| self.laid.lines.iter().find_map(|line| line.spot(line.first()?)));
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

    /// An empty text under all others, with the size, the place on the axes and the line spacing of the one worked in. An offered
    /// one over it is the person's from then on. `None` when the canvas is full.
    pub fn new_text(&mut self, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        self.keep(cx);
        let depth = depth(cx);
        let lead = self.text().map_or(1.0, |text| text.lead);
        let text = Text { lead, ..self.like(Vec::new(), cx) };
        let id = self.stack.add(depth, text, None)?;
        self.lay(cx);
        if let Some(block) = self.laid.blocks.last() {
            self.reveal(Area::new(0.0, self.top_of(block), 0.0, block.bottom));
        }
        Some(id)
    }

    /// Takes a line out. The one that stands there then is in use.
    pub fn remove_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) {
        if self.strip_id() == Some(id) {
            self.close(cx);
            return;
        }
        let depth = depth(cx);
        let next = self.stack.remove(depth, id);
        self.lay(cx);
        if let Some(next) = next {
            self.work_in(next, cx);
        }
    }

    /// A copy of a line under it, in use. `None` when the canvas is full.
    pub fn double_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        self.adopt(id, cx);
        let depth = depth(cx);
        let new = self.stack.twice(depth, id)?;
        self.lay(cx);
        self.work_in(new, cx);
        if let Some(block) = self.laid.blocks.iter().find(|block| block.text == new) {
            self.reveal(Area::new(0.0, self.top_of(block), 0.0, block.bottom));
        }
        Some(new)
    }

    /// Moves a text `by` places down.
    pub fn shift_text(&mut self, id: TextId, by: isize, cx: &mut PlaceCx<'_>) {
        let depth = depth(cx);
        self.stack.shift(depth, id, by);
        self.lay(cx);
    }

    /// Takes back or does again a step of the texts, when it is their turn and not the font's. The window is where the line in use
    /// then stands at once, for what else happens in this pass.
    pub fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        self.note_use();
        let done = self.step(redo, cx);
        if done {
            self.stack.align(cx.view.doc.along);
        }
        if done && !cx.changing() {
            self.lay(cx);
            self.place(cx);
            if self.whole {
                self.agree(self.types, cx);
            }
            self.tell(cx);
        }
        done
    }

    fn step(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        let depth = depth(cx);
        let before = self.held.and_then(|spot| Some((spot, self.stack.get(spot.text)?.items.items().to_vec())));
        let all = before.as_ref().map(|_| self.stack.letters_in_order());
        let used = self.in_use().and_then(|id| self.stack.texts().position(|text| text.id == id));
        let still = self.still;
        if self.stack.measures(redo) {
            self.stay_sized();
        }
        let done = if redo { self.stack.redo(depth) } else { self.stack.undo(depth) };
        if !done {
            self.still = still;
        }
        // A line that was broken in two or joined: the letters are the same ones in the same order, in other lines.
        if let Some((spot, all)) = self.held.zip(all).filter(|_| done) {
            let now = self.stack.letters_in_order();
            let same = all.len() == now.len() && all.iter().zip(&now).all(|(a, b)| a.2 == b.2);
            if let Some((text, item, _)) = all.iter().position(|(text, item, _)| (*text, *item) == (spot.text, spot.item)).and_then(|at| now.get(at))
                && same
            {
                self.held = Some(Spot { text: *text, item: *item, nth: spot.nth });
                return true;
            }
        }
        // The held letter is known by its place in the text, which the step may have moved.
        if let Some((spot, before)) = before.filter(|_| done)
            && let Some(text) = self.stack.get(spot.text)
        {
            self.held = Some(Spot { item: texts::followed(&before, text.items.items(), spot.item), ..spot });
        }
        // The line one worked in went with the step: the one over it is in use.
        if let Some(at) = used.filter(|_| done && self.held.is_none() && self.in_use().is_none()) {
            let next = self.stack.texts().nth(at.saturating_sub(1)).map(|text| text.id);
            if let Some(next) = next {
                self.lay(cx);
                self.work_in(next, cx);
            }
        }
        done
    }

    /// The place on the axes of the held row, else of the text one works in.
    fn weight_at(&self) -> Option<&At> {
        let text = self.text()?;
        let row = self.held.filter(|spot| spot.text == text.id).map(|spot| text.row_of(spot.item));
        Some(row.map_or(&text.at, |row| text.at_of(row)))
    }

    /// The window went to another place on the axes: the line in use goes there. Of a line whose rows have weights of their own
    /// every row goes along on the further axes, and on that of the weights the row of the new weight is held, or the held one
    /// goes there.
    fn weigh(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(at) = cx.view.weight().map(At::of) else { return };
        let (now, along) = (cx.view.key(), cx.view.doc.along);
        let Some(id) = self.in_use() else { return };
        let Some(was) = self.weight_at().cloned() else { return };
        if self.stands.view(&was, cx).key() == now {
            return;
        }
        let has_own = |text: &Text| text.own.values().any(|own| own.at.is_some());
        if along.is_some() && !was.stands_beside(&at, along) && self.stack.get(id).is_some_and(has_own) {
            self.look(id, |text| {
                let all = std::iter::once(&mut text.at).chain(text.own.values_mut().filter_map(|own| own.at.as_mut()));
                all.for_each(|own| *own = own.beside(&at.location, along));
            });
        }
        let Some(text) = self.stack.get(id).cloned() else { return };
        let rows = text.rows();
        let own = |row: usize| text.own.get(&row).and_then(|own| own.at.as_ref());
        let row = self.held.map(|spot| text.row_of(spot.item)).filter(|row| own(*row).is_some());
        if let (Some(row), Some(spot)) = (row, self.held) {
            // The held row first: another one may have the same weight.
            let mut others = std::iter::once(row).chain((0..rows.len()).filter(|other| *other != row));
            let there = others.find(|row| own(*row).is_some_and(|at| self.stands.view(at, cx).key() == now));
            if let Some(there) = there {
                if let (Some(from), Some(to)) = (rows.get(row), rows.get(there)) {
                    let item = (to.start + spot.item.saturating_sub(from.start)).min(to.end.saturating_sub(1)).max(to.start);
                    self.held = Some(Spot { item, ..spot });
                }
                return;
            }
        }
        self.look(id, |text| match row.and_then(|row| text.own.get_mut(&row)) {
            Some(own) => own.at = Some(at),
            None => text.at = at,
        });
    }

    /// The masters or the axes of the font changed: a line at a master goes along with it, one elsewhere keeps its place.
    fn carry(&mut self, cx: &PlaceCx<'_>) {
        let now = &cx.view.doc.font;
        if self.placed.as_ref().is_some_and(|font| Arc::ptr_eq(font, now)) {
            return;
        }
        if let Some(before) = self.placed.replace(Arc::clone(now))
            && !(Arc::ptr_eq(&before.masters, &now.masters) && Arc::ptr_eq(&before.axes, &now.axes))
        {
            self.stack.carry(|at| stands::carried(at, &before, now));
        }
    }

    /// Lays the texts out when they or the font changed.
    fn lay(&mut self, cx: &mut PlaceCx<'_>) {
        self.carry(cx);
        let font = Arc::clone(&cx.view.doc.font);
        let of = |f: &From| Arc::ptr_eq(&f.font, &font) && f.texts == self.stack.revision;
        let same = self.from.as_ref().is_some_and(of);
        if same && self.whole {
            return;
        }
        let (laid, whole) = time("text", || lay::lay(&self.stack, &mut self.stands, self.around.as_ref(), cx));
        // Letters between two drawings are made after the pass that asked for them, and a pass may lay the texts out again.
        let made = |line: &Line| line.letters.iter().all(|letter| letter.missing.is_some() || line.view.ready(&letter.name));
        self.whole = whole && laid.lines.iter().all(made);
        self.laid = Rc::new(laid);
        self.from = Some(From { font, texts: self.stack.revision });
        self.settle_still();
    }

    /// Brings the window to the held letter and the place of its line, whatever changed them: undo, a feature that joins
    /// letters, a text that went. When the letter itself is gone, the nearest one of its text is held, or the first of all
    /// when the text is gone too. While one `types`, the caret may stand on an empty line, and nothing is held.
    fn agree(&mut self, types: bool, cx: &mut PlaceCx<'_>) {
        let Some(spot) = self.held else { return };
        let now = self.held().map(|(line, letter)| (Arc::clone(&letter.name), line.view.key()));
        if let Some((name, weight)) = now {
            if weight != cx.view.key() || (!name.is_empty() && name != cx.focus.glyph) {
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
            let letters = line.letters.iter().filter(|letter| letter.stands() && !letter.is_around());
            letters.map(move |letter| Spot { text, item: letter.items.start, nth: 0 })
        });
        let next = if there { near.min_by_key(|to| to.item.abs_diff(spot.item)) } else { near.next() };
        if let Some(next) = next {
            self.hold(next, cx);
        }
    }

    /// Brings the canvas in step with the font and the window, once at the beginning of a pass. Returns the letter the
    /// window went to since the last one, and the weight it was asked for at, if the window went there with it: so also the
    /// letter it had, where somebody asked for that at another weight. While a letter `waits` for its word to be shaped, the
    /// place the window went to is meant for that one.
    fn follow(&mut self, types: bool, waits: bool, cx: &mut PlaceCx<'_>) -> Option<(Arc<str>, Option<View>)> {
        self.carry(cx);
        let glyph = Arc::clone(&cx.focus.glyph);
        let (led, meant) = (std::mem::take(&mut self.led), self.meant(cx));
        let other = self.told.is_none() || matches!(meant, Some(Why::Letter(_)));
        // A letter was asked for at another place: that is a place for its line, and not for the one in use.
        let asked = (other && !led && self.is_led_away(cx)).then(|| cx.view.clone());
        if led || (meant == Some(Why::Weight) && !waits) {
            self.weigh(cx);
        }
        self.lay(cx);
        self.insist(cx);
        if meant == Some(Why::Line) && !waits {
            if !self.whole {
                // Until the lines have their letters none of them can be told to have this one.
                return None;
            }
            self.show_too(cx);
        }
        // A change that is open must not end for this.
        if !cx.changing() {
            if asked.is_none() {
                self.place(cx);
            }
            // Lines that are still being shaped have other letters for a pass.
            if !other && self.whole {
                self.agree(types, cx);
            }
            self.replace_used(cx);
        }
        self.note_use();
        self.tell(cx);
        other.then_some((glyph, asked))
    }

    /// No line is in use, and the last one that was is gone: the one in its place is remembered, and the strip shows where that
    /// one stands.
    fn replace_used(&mut self, cx: &mut PlaceCx<'_>) {
        if self.in_use().is_some() || self.used.is_none_or(|(id, _)| self.stack.get(id).is_some()) {
            return;
        }
        let next = self.text().map(|text| (text.id, text.at.clone()));
        self.used = next.as_ref().and_then(|(id, _)| Some((*id, self.stack.texts().position(|text| text.id == *id)?)));
        if let Some((_, at)) = next {
            let view = self.stands.view(&at, cx);
            cx.hold_line(&view);
        }
    }

    /// The band and the edge of the line in use, and the height lines in the color `heights` where the text has them. `ground`:
    /// the color the person chose for the canvas.
    fn paint_ground(&self, painter: &Painter, look: &Look, heights: Option<Color32>, ground: Option<Color32>) {
        let paper = self.eye.paper;
        if let Some(ground) = ground {
            painter.rect_filled(paper, 0.0, ground);
        }
        let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
        let used = self.in_use();
        if let Some(block) = self.laid.blocks.iter().find(|b| Some(b.text) == used) {
            let band = Rect::from_x_y_ranges(paper.x_range(), y(self.top_of(block))..=y(block.bottom));
            painter.rect_filled(band, 0.0, look.pane);
        }
        let seen = self.laid.seen(&self.eye);
        for line in self.laid.lines.get(seen).unwrap_or_default() {
            let shows = Some(line.text) == used && self.stack.get(line.text).is_some_and(|text| text.heights);
            let Some(color) = heights.filter(|_| shows) else { continue };
            let stage = self.eye.stage(line, 0.0);
            for height in line.heights.iter() {
                let (y, thick) = stage.height_line(*height, painter.pixels_per_point());
                painter.hline(paper.x_range(), y, Stroke::new(thick, color));
            }
        }
        // Over the height lines.
        if let Some(block) = self.laid.blocks.iter().find(|b| Some(b.text) == used) {
            let left = self.desk().left();
            let edge = Rect::from_x_y_ranges(left..=left + EDGE, y(self.top_of(block))..=y(block.bottom));
            painter.rect_filled(edge, 0.0, look.hold);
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
            let Some(weight) = line.view.weight() else { continue };
            if self.stack.get(line.text).is_some_and(|text| text.black) {
                continue;
            }
            // A letter may reach out of its room by an em.
            let em = line.view.em();
            let shows = |letter: &&Letter| {
                let stage = self.eye.stage(line, letter.x);
                letter.missing.is_none() && stage.point(-em, 0.0).x <= right && stage.point(letter.drawn.width + em, 0.0).x >= left
            };
            let names: Vec<Arc<str>> = line.letters.iter().filter(shows).map(|l| Arc::clone(&l.name)).collect();
            let art = self.layers.color.art();
            match &weight.drawn {
                Some(master) => names.iter().for_each(|name| art.letter(name, master, assets.as_ref())),
                None => art.between(&names, &weight.location, &mut cx.old_window().session, assets.as_ref()),
            }
        }
    }

    /// Finds the signs of the characters the font lacks.
    fn find_signs(&mut self, cx: &mut PlaceCx<'_>) {
        if self.signs.0.as_ref().is_some_and(|laid| Rc::ptr_eq(laid, &self.laid)) {
            return;
        }
        let data = cx.old_window().session.glyph_data().ok();
        let lacks: HashSet<char> = self.laid.lines.iter().flat_map(|line| &line.letters).filter_map(|letter| letter.missing).collect();
        let signs = lacks.into_iter().filter_map(|c| Some((c, cell::sign_of(&cx.view.doc, data.as_deref(), c)?))).collect();
        self.signs = (Some(Rc::clone(&self.laid)), signs);
    }

    /// The sign of a character the font lacks; `None` for one that shows nothing.
    fn sign_of(&self, c: char) -> Option<&str> {
        self.signs.1.get(&c).map(String::as_str)
    }

    /// Where the held letter stands is read from the view of today's canvas, also while that does not draw it.
    fn lend(&self, cx: &mut PlaceCx<'_>) {
        let app = cx.old_window();
        if let Some((line, letter)) = self.held()
            && let Some(glyph) = app.models.canvas.glyph.as_ref().filter(|glyph| glyph.name == *letter.name)
        {
            app.view.canvas = self.eye.lend(line, letter, glyph.ascender);
        }
    }

    /// Takes what was painted so far back out of the pass, for a canvas that covers the paper.
    fn lift(&mut self, ctx: &egui::Context) -> Vec<Shape> {
        let Some((layer, range)) = self.painted.take() else { return Vec::new() };
        ctx.graphics_mut(|graphics| {
            let list = graphics.entry(layer);
            let taken = range.map(|at| {
                let mut out = Shape::Noop;
                list.mutate_shape(ShapeIdx(at), |shape| std::mem::swap(&mut out, &mut shape.shape));
                out
            });
            taken.filter(|shape| *shape != Shape::Noop).collect()
        })
    }

    /// The letters that show, without the one today's canvas draws (`skip`). Those of the line in use lie on top.
    fn paint_letters(&self, painter: &Painter, look: &Look, ink: &Ink, skip: Option<Spot>) {
        self.paint_lines(painter, look, ink, skip, false);
        self.paint_lines(painter, look, ink, skip, true);
    }

    /// Those of the lines not in use, or of the one that is.
    fn paint_lines(&self, painter: &Painter, look: &Look, ink: &Ink, skip: Option<Spot>, used: bool) {
        let skip = skip.and_then(|spot| self.laid.find(spot));
        let held = self.held.and_then(|spot| self.laid.find(spot));
        let seen = self.laid.seen(&self.eye);
        let on_top = self.in_use();
        for (l, line) in self.laid.lines.iter().enumerate().skip(seen.start).take(seen.len()) {
            if (Some(line.text) == on_top) != used {
                continue;
            }
            let black = self.stack.get(line.text).is_some_and(|text| text.black);
            let colors = line.view.weight().filter(|_| !black).and_then(|weight| self.layers.color.letters(weight));
            for (i, letter) in line.letters.iter().enumerate() {
                let stage = self.eye.stage(line, letter.x);
                // A letter whose drawings don't match shows as the nearest master has it.
                let near = if matches!(letter.drawn.lacks, Some(Lacks::Blend(_))) { line.view.nearest(&letter.name) } else { None };
                if letter.missing.is_none() && letter.drawn.bounds.is_none() && !cell::stands(&line.view, &letter.name) {
                    self.paint_undrawn(painter, look, (line, letter), &stage, (held == Some((l, i)), near.is_some()));
                }
                if skip == Some((l, i)) {
                    continue;
                }
                if letter.missing.is_none()
                    && let Some(art) = colors.and_then(|colors| colors.art(&letter.name))
                {
                    let (at, scale) = (stage.point(0.0, letter.y), f64::from(stage.scale));
                    let to_screen = Affine::new([scale, 0.0, 0.0, -scale, f64::from(at.x), f64::from(at.y)]);
                    crate::canvas::color::paint::draw(painter, art, to_screen, swatch::text(look.ink));
                    continue;
                }
                if let Some(near) = near {
                    ink.letter(painter, &near, stage.point(0.0, letter.y), stage.scale, look.pale);
                    continue;
                }
                if no_picture(line, letter) {
                    let (at, wide) = (stage.point(0.0, letter.y), letter.drawn.width as f32 * stage.scale);
                    lacking::sign(painter, (at.x, at.y), wide, line.view.em() as f32 * stage.scale, look.warn);
                    continue;
                }
                match letter.missing {
                    None => ink.letter(painter, &letter.drawn, stage.point(0.0, letter.y), stage.scale, look.ink),
                    Some(c) => {
                        let Some(sign) = self.sign_of(c) else { continue };
                        let foot = stage.point(letter.drawn.width / 2.0, 0.0);
                        // A number stays within the room of its letter.
                        let most = if cell::is_number(sign) { letter.drawn.width as f32 * stage.scale } else { f32::INFINITY };
                        cell::put_sign(painter, sign, foot, cell::sign_size(&line.view, sign, stage.scale), most, look.pale);
                    }
                }
            }
        }
    }

    /// A letter that is not drawn yet: its sign, pale, as in the lists of letters, or its number or name where the window's
    /// font has no sign for it, and the sides of the held one. They show where the drawing goes and are no part of it. Of one that
    /// shows as the nearest master has it (`near`) only the sides.
    fn paint_undrawn(&self, painter: &Painter, look: &Look, (line, letter): (&Line, &Letter), stage: &Stage, (held, near): (bool, bool)) {
        let width = letter.drawn.width;
        if let Some(sign) = cell::sign(&line.view.doc, &letter.name).filter(|_| !near) {
            let (foot, size) = (stage.point(width / 2.0, 0.0), cell::sign_size(&line.view, &sign, stage.scale));
            cell::put_sign(painter, &sign, foot, size, f32::INFINITY, look.pale);
        } else if !near
            && !no_picture(line, letter)
            && !cell::is_blank(&line.view, &letter.name)
            && let Some(told) = cell::told(&line.view.doc, &letter.name)
        {
            // Within the room of the letter. One without a width has that of a character the font lacks.
            let em = line.view.em() as f32 * stage.scale;
            let most = if width > 0.0 { width as f32 * stage.scale } else { em / 2.0 };
            let size = cell::sign_size(&line.view, &told, stage.scale);
            cell::put_sign(painter, &told, stage.point(width / 2.0, 0.0), size, most, look.pale);
        }
        if held {
            let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
            for x in [0.0, width] {
                painter.vline(stage.point(x, 0.0).x.round() + 0.5, y(line.top)..=y(line.bottom), Stroke::new(1.0, look.edge));
            }
        }
    }
}

/// Whether a letter has no picture at the weight of its line and nothing else would say so: its drawings do not blend, or
/// this weight has no drawing of it and the window's font no sign for it.
fn no_picture(line: &Line, letter: &Letter) -> bool {
    match &letter.drawn.lacks {
        Some(Lacks::Blend(_)) => true,
        Some(Lacks::Drawing) => !cell::is_blank(&line.view, &letter.name) && cell::sign(&line.view.doc, &letter.name).is_none(),
        None => false,
    }
}

/// The texts of an open font while another one shows.
struct Left {
    font: u64,
    texts: Value,
    /// Those of them for the font to keep ([`Stack::kept`]), what it is known to hold, and whether the person changed
    /// something ([`Stack::noted`]).
    kept: Value,
    known: Vec<Known>,
    changed: bool,
    /// They are somebody's ([`Stack::made`]).
    made: bool,
    eye: Eye,
    fitted: Option<Fitted>,
    /// The letter one held, with the number of its text among the person's.
    held: Option<(usize, Spot)>,
}

/// The texts of a font that came and did not show yet. The canvas is still that of the font before, with all its steps, in case
/// that one comes back.
struct Arrived {
    of: MadeOf,
    canvas: Canvas,
}

/// What [`Edit::bring`] makes texts of, beside what the canvas itself noted, whose change ends what waits.
struct MadeOf {
    font: Arc<Font>,
    weight: Option<At>,
    /// The revision of the settings, which have the lists of words.
    settings: u64,
    languages: Option<Vec<String>>,
}

impl MadeOf {
    fn is(&self, other: &MadeOf) -> bool {
        Arc::ptr_eq(&self.font, &other.font) && (&self.weight, self.settings, &self.languages) == (&other.weight, other.settings, &other.languages)
    }
}

/// The room of a letter on the canvas: its advance, as high as its line.
fn letter_area(line: &Line, letter: &Letter) -> Area {
    let x = |x: f64| line.left + x * line.scale;
    Area::new(x(letter.x), line.top, x(letter.x + letter.drawn.width), line.bottom)
}

/// A glyph from the descender to the ascender of the font, and more where it is taller, deeper or wider than its room.
fn whole_glyph(line: &Line, letter: &Letter) -> Area {
    let y = |y: f64| line.base - y * line.scale;
    let area = letter_area(line, letter);
    let room = Area::new(area.x0, y(line.view.level(metric::ASCENDER, 0.74)), area.x1, y(line.view.level(metric::DESCENDER, -0.26))).abs();
    let x = |x: f64| line.left + (letter.x + x) * line.scale;
    let drawn = letter.drawn.bounds.map(|b| Area::new(x(b.x0), y(letter.y + b.y1), x(b.x1), y(letter.y + b.y0)));
    drawn.filter(Area::is_finite).map_or(room, |drawn| room.union(drawn))
}

/// Where a line begins, at its upper edge.
fn start_of(line: &Line) -> Point {
    let area = line.area();
    Point::new(if line.to_left { area.x1 } else { area.x0 }, area.y0)
}

/// Lets go of what is selected inside the letter.
fn drop_inside(cx: &mut PlaceCx<'_>) {
    let tools = &mut cx.old_window().tools;
    tools.image = false;
    tools.selection = Selection::new();
}

/// The glyph `name` as an item of a text: typed where the font has a character for it, so that it joins its neighbours.
pub fn item(doc: &Doc, name: &Arc<str>) -> Item {
    let code = doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
    Item::Glyph { name: Arc::clone(name), typed: code.filter(|c| doc.letter(*c) == Some(name)) }
}

/// How many undo steps the font has: where a step of the texts stands among them. A change that is open is one of them: it
/// ends before anything else is done.
fn depth(cx: &mut PlaceCx<'_>) -> usize {
    let app = cx.old_window();
    app.session.active().map_or(0, |doc| doc.history.undo.len()) + usize::from(app.change_open)
}

/// What a press did while a field had the keyboard. It waits until every field was drawn once more for what is held, and
/// has entered there what was typed ([`Place::after`]).
enum Waits {
    /// For the tool.
    Pointer(Pointer),
    /// A line comes into use.
    Line(TextId),
}

/// The place.
pub struct Edit {
    canvas: Canvas,
    /// One of each of [`TOOLS`], in that order.
    tools: Vec<Box<dyn Tool>>,
    /// The tool that is on, and its button.
    on: usize,
    button: &'static str,
    /// The button of the pass before: another one may select the last glyph again ([`again`]).
    before: &'static str,
    /// The button another place opened Edit with.
    led_to: Option<&'static str>,
    /// The tools the buttons of the rail show: of each that stands for several, the one that was on last.
    faces: Vec<&'static str>,
    letters: Letters,
    words: Words,
    /// What the files of the panels keep.
    panels: panels::State,
    /// The panel Text.
    text_panel: words::Panel,
    /// The panel Preview.
    preview: preview::Preview,
    /// The font the texts are of.
    font: Option<u64>,
    /// Those of a font that came, until they show ([`Edit::begin`]).
    arrived: Option<Arrived>,
    left: Vec<Left>,
    /// Where the button went down and what was there, until it comes up or the change behind it is an undo step.
    pressed: Option<(Pos2, Option<Hit>)>,
    /// Empty between two passes.
    waits: Vec<Waits>,
    /// A key of this pass changed the tool. What the keys after it write comes with them ([`Press::text`]), as
    /// [`Edit::write`] is over by then. On a slow computer several keys come in one pass.
    late: bool,
    checks: checks::Checks,
    lacks: lacks::Lacks,
    /// What is missing of the held letter.
    missing: crate::places::shared::missing::Watch,
    /// The letter another place sent, until the texts are shaped.
    lead: Option<Lead>,
}

impl Default for Edit {
    fn default() -> Self {
        let button = TOOLS.first().and_then(|tool| tool.buttons.first()).map_or("", |b| b.id);
        Edit {
            canvas: Canvas::default(),
            tools: TOOLS.iter().map(|tool| (tool.make)()).collect(),
            on: 0,
            button,
            before: button,
            led_to: None,
            faces: Vec::new(),
            letters: Letters::default(),
            words: Words::default(),
            panels: panels::State::default(),
            text_panel: words::Panel::default(),
            preview: preview::Preview::default(),
            font: None,
            arrived: None,
            left: Vec::new(),
            pressed: None,
            waits: Vec::new(),
            late: false,
            checks: checks::Checks::default(),
            lacks: lacks::Lacks::default(),
            missing: Default::default(),
            lead: None,
        }
    }
}

impl Edit {
    /// Hands the canvas to the tool that is on.
    fn tool<R>(&mut self, f: impl FnOnce(&mut dyn Tool, &mut Canvas) -> R) -> Option<R> {
        let tool = self.tools.get_mut(self.on)?;
        Some(f(tool.as_mut(), &mut self.canvas))
    }

    /// Whether the tool that is on draws letters, whether or not one is open.
    fn draws_letters(&self) -> bool {
        TOOLS.get(self.on).is_some_and(|tool| tool.id == outline::DEF.id)
    }

    /// The letter `name` was pressed in the list of letters. A double click opens it large: its first press put it there.
    fn pick(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        if self.letters.twice && self.draws_letters() && self.canvas.held().is_some_and(|(_, letter)| letter.name == *name) {
            self.canvas.opened = Some(Opened::Large);
            return;
        }
        self.tool(|tool, canvas| tool.pick(name, canvas, cx));
    }

    /// Brings the letter `name`, which was asked for at the weight of `view`: in a line that stands there, else in the one that
    /// has it or that the tool takes, which goes there. No other line moves.
    fn bring_at(&mut self, name: &Arc<str>, view: Option<&View>, cx: &mut PlaceCx<'_>) {
        if view.is_some_and(|view| self.canvas.go_at(name, view, cx)) {
            return;
        }
        let holds = |canvas: &Canvas| canvas.held().is_some_and(|(_, letter)| letter.name == *name);
        if view.is_none() || !holds(&self.canvas) {
            self.tool(|tool, canvas| tool.bring(name, canvas, cx));
        }
        // The text offered for it may show another form of it at first ([`Canvas::insist`]).
        let offered = self.canvas.wanted.as_ref().is_some_and(|(_, wanted)| wanted == name);
        if let Some(view) = view.filter(|_| offered || holds(&self.canvas)) {
            self.canvas.lead_to(view, cx);
        }
    }

    /// What stands under a letter in the list of letters: both sides while Space is on.
    fn letter_note(&self) -> Option<Caption<'static>> {
        let spaces = TOOLS.get(self.on).is_some_and(|tool| tool.id == space::DEF.id);
        spaces.then_some(&space::both_sides as Caption<'static>)
    }

    /// The Kerning tool while the large view of its groups lies over the canvas.
    fn large_groups(&mut self) -> Option<&mut kern::Kern> {
        frame::bodies::kern(&mut self.tools).filter(|kern| kern.large())
    }

    /// The Kerning tool while the Text tool is on: it kerns the pair at the caret.
    fn at_caret(&mut self) -> Option<(&mut kern::Kern, &Canvas)> {
        TOOLS.get(self.on).filter(|tool| tool.id == typing::DEF.id)?;
        Some((frame::bodies::kern(&mut self.tools)?, &self.canvas))
    }

    fn tool_on(&self) -> Option<&dyn Tool> {
        self.tools.get(self.on).map(|tool| &**tool)
    }

    /// `button` is on: the rail shows it.
    fn turn_to(&mut self, button: &'static str) {
        self.button = button;
        if let Some(slot) = rail::slot_of(button).filter(|_| !self.faces.contains(&button)) {
            self.faces.retain(|id| !slot.has(id));
            self.faces.push(button);
        }
    }

    /// Chooses the tool behind a button.
    fn choose(&mut self, button: &'static str, cx: &mut PlaceCx<'_>) {
        if let Some(kern) = self.large_groups() {
            kern.close_large();
        }
        let Some(at) = TOOLS.iter().position(|tool| tool.buttons.iter().any(|b| b.id == button)) else { return };
        if at != self.on {
            cx.commit();
            // The change may be of a tool that works beside the one that is on, as Kerning does for the caret.
            for tool in &mut self.tools {
                tool.settle();
            }
            self.tool(|tool, canvas| tool.leave(canvas, cx));
            self.pressed = None;
            self.waits.clear();
        }
        self.on = at;
        self.turn_to(button);
        self.tool(|tool, canvas| tool.take(button, canvas, cx));
    }

    /// The texts of the font `doc` that was opened: its own, else a word it has, never those of another font. Those of one that
    /// showed before are as they were left. They are made of the font alone and nothing of them is laid out.
    fn bring(&mut self, doc: &Rc<Doc>, with: &Reads<'_>) -> Canvas {
        let own = font_record::get(&doc.font, RECORD).map(|(_, value)| value);
        let mut canvas = Canvas::default();
        let left = self.left.iter().find(|left| left.font == doc.id);
        match (left, &own) {
            (Some(left), _) if left.made => canvas.stack.read(&left.texts, doc),
            (Some(left), _) => canvas.stack.words(&left.texts, doc),
            (None, Some(own)) => {
                canvas.stack.read_own(own, doc);
                if canvas.stack.is_given() && canvas.stack.foreign(doc) {
                    canvas.stack.read(&Value::Null, doc);
                }
            }
            (None, None) => canvas.stack.read(&Value::Null, doc),
        }
        if let Some(left) = left {
            canvas.stack.known.clone_from(&left.known);
            if left.changed {
                canvas.stack.unsaved();
            }
        }
        canvas.fresh = left.is_none().then_some(Fresh { size: None, eye: None });
        if canvas.stack.mine().is_empty() {
            // Chosen for the font as it is now: nobody saw one that was chosen before.
            self.words.forget_first();
            let word = self.words.first_in(doc, with);
            let text = Text::new(doc.items(&word, MAX_TEXT), with.weight.map(At::of).unwrap_or_default(), FIRST);
            canvas.stack.words(&json!({ "texts": [text.saved()] }), doc);
            canvas.fresh = Some(Fresh { size: Some(text.size), eye: None });
        }
        canvas
    }

    /// Shows the texts of the font when it is another one than before: they take the place of the ones here, which are kept as
    /// they are left, and are laid out, and the tool takes hold of a letter.
    fn begin(&mut self, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        if self.font == Some(doc.id) {
            return;
        }
        let session = &cx.app.session;
        let open: Vec<u64> = session.documents().iter().map(|doc| doc.id).collect();
        let with = Reads { settings: session.settings(), languages: cx.languages.now(), weight: cx.view.weight() };
        self.arrive_with(&doc, &with);
        let Some(Arrived { canvas, .. }) = self.arrived.take() else { return };
        let told = self.canvas.told.take().map(|(glyph, ..)| glyph);
        if let Some(before) = self.font {
            self.left.retain(|left| left.font != before && open.contains(&left.font));
            if open.contains(&before) {
                self.left.push(self.canvas.leave(before));
            }
        }
        self.font = Some(doc.id);
        let left = self.left.iter().position(|left| left.font == doc.id).map(|at| self.left.remove(at));
        // The panel goes on; what stands behind changes with the font (`layers::behind`).
        let layers = std::mem::take(&mut self.canvas.layers);
        self.canvas = Canvas { eye: self.canvas.eye, layers, ..canvas };
        // The tool takes hold of its letter, and today's canvas its drawing tool.
        self.canvas.lay(cx);
        let first = self.canvas.laid.lines.iter().find_map(|line| line.spot(line.first()?));
        let glyph = Arc::clone(&cx.focus.glyph);
        // The letter held in the font one comes from is no wish for this one: the one held here before comes back.
        let asked = told.as_ref().is_some_and(|told| *told != glyph && doc.font.glyph(told).is_some());
        let again = left.as_ref().and_then(|left| left.held).filter(|_| !asked).and_then(|(text, spot)| {
            let spot = Spot { text: self.canvas.stack.mine().get(text)?.id, ..spot };
            self.canvas.laid.find(spot).map(|_| spot)
        });
        if let Some(spot) = again {
            self.canvas.hold(spot, cx);
        } else if !self.canvas.go(&glyph, cx)
            && let Some(first) = first
        {
            self.canvas.hold(first, cx);
        }
        self.choose(self.button, cx);
        if let Some(left) = left {
            self.canvas.frame(left.eye);
            self.canvas.fitted = left.fitted;
        }
    }

    /// Has the texts of `doc` wait here, made anew where anything they were made of is another by now.
    fn arrive_with(&mut self, doc: &Rc<Doc>, with: &Reads<'_>) {
        let of = MadeOf {
            font: Arc::clone(&doc.font),
            weight: with.weight.map(At::of),
            settings: with.settings.revision(),
            languages: with.languages.map(<[String]>::to_vec),
        };
        if !self.arrived.as_ref().is_some_and(|there| there.of.is(&of)) {
            self.arrived = Some(Arrived { of, canvas: self.bring(doc, with) });
        }
    }

    /// Whether Escape leads back to the place one came from: with Select, and with the tool one was led to. From another
    /// tool it goes to Select first.
    fn leads_back(&self, cx: &PlaceCx<'_>) -> bool {
        cx.way_back().is_some() && (self.button == "select" || self.led_to == Some(self.button))
    }

    /// Holds the letter another place showed in a word: where a text has that word with the letter in that form, else in the
    /// word itself, which is offered. Waits until the texts are shaped, for the forms are not there before.
    fn arrive(&mut self, cx: &mut PlaceCx<'_>) {
        if !self.canvas.whole {
            return;
        }
        let Some(lead) = self.lead.take() else { return };
        let items = cx.view.doc.items(&lead.word, MAX_TEXT);
        if lead.item >= items.len() {
            // No letter stands there: then it is the letter alone.
            let there = lead.weight.as_ref().is_some_and(|view| self.canvas.go_at(&lead.glyph, view, cx));
            if !there && !self.canvas.go(&lead.glyph, cx) {
                self.canvas.offer_letter(&lead.glyph, cx);
            }
        } else if !self.canvas.go_in_word(&lead.glyph, &items, lead.item, lead.weight.as_ref(), cx) {
            let mut text = self.canvas.like(items, cx);
            text.features = lead.features;
            self.canvas.offer(Offer { by: "letter", name: cx.view.doc.show(&lead.glyph), text, hold: Some(lead.item) }, cx);
        }
        if let Some(weight) = &lead.weight {
            self.canvas.lead_to(weight, cx);
        }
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
            self.canvas.pull(by);
        }
        let pulls = paper.dragged_by(PointerButton::Middle) || (space && self.pressed.is_none() && paper.dragged_by(PointerButton::Primary));
        if pulls {
            self.canvas.pull(paper.drag_delta());
        }
        pulls || (space && self.pressed.is_none())
    }

    /// Works out what the pointer does, for the tool.
    fn point(&mut self, ui: &Ui, paper: &Response, cx: &mut PlaceCx<'_>) {
        let (at, down, any_down, mods) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_pressed(), i.pointer.any_down(), i.modifiers));
        let Some(at) = at else { return };
        let here = || Hit::of(&self.canvas.laid, &self.canvas.eye, at);
        // A tap goes down and comes up in one pass.
        let tap = down && !any_down && paper.clicked();
        if tap || (down && paper.is_pointer_button_down_on()) {
            let press = Pointer { phase: Phase::Press, at, from: at, mods, hit: here() };
            let phase = if paper.double_clicked() { Phase::Double } else { Phase::Click };
            let up = tap.then(|| Pointer { phase, ..press.clone() });
            // The caret of a tool that types is no field: a press there acts at once.
            let waits = WindowHost::of(ui.ctx()).typing();
            for pointer in std::iter::once(press).chain(up) {
                if waits {
                    self.waits.push(Waits::Pointer(pointer));
                } else {
                    self.tell(ui, pointer, cx);
                }
            }
            return;
        }
        let (phase, from, hit) = if let Some((from, hit)) = self.pressed.clone() {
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
            (phase, from, hit)
        } else if paper.hovered() && !any_down {
            (Phase::Hover, at, here())
        } else {
            return;
        };
        self.tell(ui, Pointer { phase, at, from, mods, hit }, cx);
    }

    /// Tells the tool what the pointer did.
    fn tell(&mut self, ui: &Ui, pointer: Pointer, cx: &mut PlaceCx<'_>) {
        let Pointer { phase, at, .. } = pointer;
        match phase {
            Phase::Press => self.pressed = Some((at, pointer.hit.clone())),
            Phase::Drop | Phase::Click | Phase::Double => self.pressed = None,
            Phase::Hover | Phase::Drag => {}
        }
        // The label takes its own clicks and lies over the letters; a drag that begins on it is the tool's.
        if matches!(phase, Phase::Press | Phase::Click | Phase::Double) && self.canvas.is_covered(at) && (self.canvas.types || phase != Phase::Press)
        {
            return;
        }
        // A click beside the letters selects the line, one beside all lines deselects. A tool that types does it as the
        // button goes down.
        let hand = matches!(self.button, "hand" | "zoom");
        let types = self.tool_on().is_some_and(|tool| tool.types());
        if matches!(phase, Phase::Click | Phase::Double) && !types && !hand && self.canvas.is_beside(at) {
            self.canvas.click_beside(at, cx);
            return;
        }
        self.tool(|tool, canvas| {
            ui.ctx().set_cursor_icon(tool.cursor(&pointer, canvas));
            tool.pointer(ui, &pointer, canvas, cx);
        });
    }

    /// Hands what was written to a tool that types, up to the Escape that leaves it. Copy, Cut and Paste come as commands
    /// ([`Place::copy_text`]).
    fn write(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        for event in ui.input(|i| i.events.clone()) {
            match event {
                Event::Key { key: Key::Escape, pressed: true, .. } => return,
                Event::Text(text) => {
                    cx.uses_middle(ui.ctx());
                    self.tool(|tool, canvas| tool.typed(&text, canvas, cx));
                }
                _ => {}
            }
        }
    }

    /// The rulers in the units of the held line, counted from the held letter, or of the line with the caret. While a
    /// letter is drawn they are those of today's canvas, which guides are pulled from.
    fn rulers(&self, ui: &Ui) {
        let caret = || {
            let text = self.canvas.text()?;
            let row = text.row_of(text.items.cursor());
            self.canvas.laid.lines.iter().find(|line| line.text == text.id && line.row == row).map(|line| (line, 0.0))
        };
        let Some((line, x)) = self.canvas.held().map(|(line, letter)| (line, letter.x)).or_else(caret) else { return };
        let stage = self.canvas.eye.stage(line, x);
        let zero = stage.point(0.0, 0.0);
        rulers::Rulers::new(self.canvas.eye.paper, (f64::from(zero.x), f64::from(zero.y)).into(), f64::from(stage.scale)).paint(ui);
    }

    /// The weights of the lines that have one of their own, behind their last letters.
    fn weights_of_lines(&self, ui: &Ui) {
        let look = Look::of(ui);
        let held = self.canvas.held().map(|(line, _)| (line.text, line.row));
        for line in self.canvas.laid.lines.get(self.canvas.laid.seen(&self.canvas.eye)).unwrap_or_default() {
            let own = |text: &Text| text.own.get(&line.row).is_some_and(|own| own.at.is_some());
            let Some(weight) = line.view.weight().filter(|_| self.canvas.stack.get(line.text).is_some_and(own)) else { continue };
            // Half as high as a small letter, away from the numbers under it.
            let middle = line.base - line.view.em() * line.scale / 4.0;
            let at = self.canvas.eye.to_screen((line.area().x1, middle).into()) + vec2(gap::L, 0.0);
            let color = if held == Some((line.text, line.row)) { look.hold } else { look.quiet };
            kit::say(ui, at, Align2::LEFT_CENTER, &weight.name, font(size::TEXT), color);
        }
    }
}

impl Edit {
    /// The keys of a line that is selected as a whole, and Duplicate Line for the one with the caret.
    fn line_key(&mut self, ui: &Ui, press: Press, types: bool, cx: &mut PlaceCx<'_>) -> bool {
        let words = Env::of(ui).words::<EditWords>();
        let whole = self.canvas.whole_line().filter(|_| !types);
        let Some(id) = whole.or_else(|| self.canvas.in_use().filter(|_| types)) else { return false };
        let chord = (press.mods.command || press.mods.ctrl) && !press.mods.shift && !press.mods.alt;
        match press.key {
            Key::D if chord => {
                if self.canvas.double_text(id, cx).is_none() {
                    cx.say(words.full.as_str());
                }
            }
            Key::Backspace | Key::Delete if whole.is_some() && press.mods == Modifiers::NONE => self.canvas.remove_text(id, cx),
            Key::Enter if whole.is_some() && press.mods == Modifiers::NONE => {
                self.choose("text", cx);
                let end = self.canvas.stack.get(id).map_or(0, |text| text.items.len());
                typing::put(&mut self.canvas, cx, id, end, end);
            }
            _ => return false,
        }
        true
    }
}

/// Whether a press on a panel ended that was beside whatever has the keyboard now: one on the empty room or on a row of a panel
/// leaves it with the tab of the panel, which has no use for what one types. A field, a control that was pressed itself, a
/// menu and a dialog keep it.
fn left_by_press(ui: &Ui) -> bool {
    let ctx = ui.ctx();
    let Some(at) = used::ended(ctx) else { return false };
    if WindowHost::of(ctx).typing() || used::menu_open(ctx) {
        return false;
    }
    let keeps = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).map(|response| response.rect);
    keeps.is_some_and(|keeps| !keeps.contains(at))
}

/// The keys under which a file that was chosen for a panel comes to [`Edit::take_file`].
pub const IMPORT_TEXTS: &str = "importTexts";
pub const SAVE_PICTURE: &str = "savePicture";
pub const BACKGROUND_FONT: &str = "backgroundFont";

impl Edit {
    /// Hands a file one chose to the panel that asked for it. Whether there was one: nothing else changes then.
    fn take_file(&mut self, at: &Value, cx: &mut PlaceCx<'_>) -> bool {
        let file = |key: &str| at.get(key).and_then(Value::as_str).map(std::path::PathBuf::from);
        if let Some(path) = file(IMPORT_TEXTS) {
            self.text_panel.import(&path, cx);
        } else if let Some(path) = file(SAVE_PICTURE) {
            self.preview.write(&path, cx);
        } else if let Some(path) = file(BACKGROUND_FONT) {
            self.canvas.layers.choose_font(&path);
        } else {
            return false;
        }
        true
    }
}

impl Place for Edit {
    fn has_foot(&self) -> bool {
        true
    }

    fn foot(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.zoom_field(ui, cx);
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        ui.spacing_mut().item_spacing.x = 2.0;
        let mut chosen = None;
        let rail = frame::rail_shows(cx);
        for slot in SLOTS.iter().filter(|_| !rail) {
            let Some(face) = slot.face(self) else { continue };
            let on = slot.has(self.button);
            let response = kit::icon_button(ui, face.icon, &(face.name)(ui), &face.keys(), Some(on), true);
            chosen = slot.pressed(ui, self, &response, Side::Below).or(chosen);
        }
        if let Some(button) = chosen {
            self.choose(button, cx);
        }
        if !rail {
            ui.add_space(gap::L);
        }
        self.bar(ui, cx);
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        if self.tool(|tool, canvas| tool.left(ui, canvas, cx)) == Some(true) {
            return;
        }
        let held = Arc::clone(&cx.focus.glyph);
        let note = self.letter_note();
        if let Some(name) = self.letters.show(ui, &cx.view, cx.ink, &held, note) {
            self.pick(&name, cx);
        }
    }

    fn middle(&mut self, ui: &mut Ui, paper: &Response, cx: &mut PlaceCx<'_>) {
        self.late = false;
        self.waits.clear();
        self.begin(cx);
        self.panels.batch.batch.tend(ui, cx);
        if let Some(kern) = frame::bodies::kern(&mut self.tools) {
            kern.group_dialogs(ui, cx);
        }
        self.panels.compare.tend(ui, cx);
        self.canvas.eye.paper = ui.max_rect();
        self.canvas.edge = if cx.old_window().view.display.rulers { rulers::band() } else { 0.0 };
        self.canvas.paper = Some(paper.id);
        let Edit { tools, canvas, .. } = self;
        if let Some(kern) = frame::bodies::kern(tools).filter(|kern| kern.large()) {
            kern.large_view(ui, canvas, cx);
            return;
        }
        // Type text from a menu or Search is this place's Text tool; today's canvas goes on selecting under it.
        if cx.old_window().view.tool == TEXT_TOOL {
            cx.run(SELECT_TOOL, json!({ "tool": "select" }));
            self.choose("text", cx);
        }
        let types = self.tool_on().is_some_and(|tool| tool.types());
        self.canvas.types = types;
        if types {
            craft_ext::ui::runtime::keys::gate::writing(ui.ctx(), true);
        }
        let went = self.canvas.follow(types, self.lead.is_some(), cx);
        if self.lead.is_some() {
            self.arrive(cx);
        } else if let Some((name, view)) = went {
            // The letter one has, asked for at another weight, stays as large as it is.
            let had = view.is_some() && self.canvas.held().is_some_and(|(_, letter)| letter.name == name);
            self.bring_at(&name, view.as_ref(), cx);
            if self.draws_letters() && !had {
                self.canvas.opened = self.canvas.opened.or(Some(Opened::Large));
            }
        }
        if let Some(changed) = self.canvas.out_of_sight(cx) {
            // Where a line stands at the drawing that changed, no line has to go there.
            if !self.canvas.go_where(&changed.name, |line| changed.is_in(&line.view), cx) {
                self.tool(|tool, canvas| tool.bring(&changed.name, canvas, cx));
            }
            self.canvas.show_changed(&changed, cx);
            ui.ctx().request_repaint();
        }
        self.canvas.layers.pass(ui, cx);
        self.canvas.layers.color.pass(ui, cx);
        if self.canvas.settle_in(ui.ctx().content_rect().size(), cx) {
            ui.ctx().request_repaint();
        }
        if self.lead.is_none() {
            let draws = self.draws_letters();
            self.canvas.bring_whole(draws);
        }
        if !ui.input(|i| i.pointer.any_down()) {
            self.canvas.follow_size();
        }
        self.tool(|tool, canvas| tool.pass(ui, canvas, cx));
        if let Some((kern, canvas)) = self.at_caret() {
            kern.caret_pass(ui, canvas, cx);
        }
        self.canvas.sweep(types, cx);
        if let Some(button) = self.tool_on().and_then(|tool| tool.button()) {
            self.turn_to(button);
        }
        // By a key, the rail, the menu or a command.
        if std::mem::replace(&mut self.before, self.button) != self.button && again::draws(self.button) {
            self.canvas.select_again(cx);
        }
        let focused = ui.ctx().memory(|m| m.focused());
        let here = focused.is_none_or(|id| id == paper.id);
        // What is typed in a dialog is not for the text behind it, wherever the keyboard is.
        if types && cx.active && !modal_open(ui.ctx()) {
            if here {
                self.write(ui, cx);
            } else {
                // Another control has the keyboard: what it leaves of the letters comes with their keys, or to
                // [`Place::typed`]. What an open menu leaves is for nobody.
                self.late = !used::menu_open(ui.ctx());
                if left_by_press(ui) {
                    let _ = focus::request(ui.ctx(), FocusTarget::Id(paper.id));
                }
            }
        }
        let draws = self.tool_on().is_some_and(|tool| tool.draws());
        let on_board = self.tool_on().and_then(|tool| tool.board()).is_some_and(|board| focused == Some(board));
        let space = (here || on_board) && cx.active && !types && pan::space(ui.ctx());
        self.canvas.clean = space;
        if !draws && !self.look_around(ui, paper, space) {
            self.point(ui, paper, cx);
        }
        self.canvas.follow_zoom();
        let look = Look::of(ui);
        let ink = cx.ink;
        let painter = ui.painter().clone();
        let open = self.canvas.held_spot().filter(|_| draws);
        let app = cx.old_window();
        let settings = app.session.settings();
        let heights = app.view.display.metrics.then(|| canvas_tokens::metric_line(settings, look));
        let ground = canvas_tokens::chosen(settings, "canvas", look.dark);
        let first = painter.add(Shape::Noop);
        self.canvas.paint_ground(&painter, look, heights, ground);
        if let Some(tool) = self.tools.get(self.on).filter(|_| !space) {
            tool.under(&painter, look, &self.canvas);
            tool.behind(&painter, look, ink, &self.canvas);
        }
        self.panels.compare.behind(ui, &painter, &self.canvas, cx);
        time("colors", || self.canvas.find_colors(look, cx));
        self.canvas.find_signs(cx);
        time("letters", || self.canvas.paint_letters(&painter, look, ink, open));
        self.canvas.painted = Some((painter.layer_id(), first.0..painter.add(Shape::Noop).0));
        if !space || draws {
            self.tool(|tool, canvas| tool.over(ui, canvas, cx));
        }
        if !space {
            if let Some((kern, canvas)) = self.at_caret() {
                kern.caret_value(ui, canvas);
            }
            self.lacks.signs(ui, &self.canvas, cx);
        }
        self.lacks.pass(ui, cx);
        if !draws {
            self.canvas.lend(cx);
            if self.canvas.edge > 0.0 {
                self.rulers(ui);
            }
        }
        self.weights_of_lines(ui);
        self.labels(ui, cx);
        self.checks.arrive(ui.ctx(), draws, cx);
        self.panels.compare.over(ui, &self.canvas, cx);
        self.missing_row(ui, space, cx);
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.tool(|tool, canvas| tool.right(ui, canvas, cx));
        pane::this_text(ui, &mut self.canvas, cx);
    }

    fn panel(&mut self, id: &str, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.show_panel(id, ui, cx);
    }

    fn panel_head(&mut self, id: &'static str, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.show_panel_head(id, ui, cx);
    }

    fn panel_dot(&mut self, id: &str, ui: &Ui, cx: &mut PlaceCx<'_>) -> Option<String> {
        self.dot_of(id, ui, cx)
    }

    fn after(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let waited = std::mem::take(&mut self.waits);
        if waited.is_empty() {
            return;
        }
        for what in waited {
            match what {
                Waits::Pointer(pointer) => self.tell(ui, pointer, cx),
                Waits::Line(id) => {
                    self.canvas.adopt(id, cx);
                }
            }
        }
        ui.ctx().request_repaint();
    }

    fn held_tool(&self) -> &'static str {
        self.button
    }

    fn led(&mut self) {
        self.canvas.take_up();
    }

    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        self.tool_on().and_then(|tool| tool.weight_letters(&self.canvas)).unwrap_or_else(|| vec![Arc::clone(&cx.focus.glyph)])
    }

    fn drawn_at(&self, cx: &mut PlaceCx<'_>) -> Option<Vec<f64>> {
        self.canvas.held()?;
        self.tool_on().filter(|tool| tool.draws())?;
        layers::place_shown(cx)
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if let Some(kern) = self.large_groups() {
            return kern.large_key(ui, press, cx);
        }
        let chord = press.mods.command || press.mods.ctrl;
        if chord && press.key == Key::Z && self.canvas.undo(press.mods.shift, cx) {
            return true;
        }
        if self.panels.compare.key(press, cx) {
            return true;
        }
        let Edit { tools, canvas, .. } = self;
        if tools.iter_mut().any(|tool| tool.panel_key(ui, press, canvas, cx)) {
            return true;
        }
        let types = self.tool_on().is_some_and(|tool| tool.types());
        if types
            && (self.late || press.handed)
            && let Some(text) = press.text
        {
            cx.uses_middle(ui.ctx());
            self.tool(|tool, canvas| tool.typed(text.encode_utf8(&mut [0; 4]), canvas, cx));
            return true;
        }
        if self.at_caret().is_some_and(|(kern, canvas)| kern.caret_key(ui, press, canvas, cx)) {
            cx.uses_middle(ui.ctx());
            return true;
        }
        // Escape lets go of something, and what has Cmd is a command: neither says that one goes on working on the canvas.
        let works = press.key != Key::Escape && !chord;
        if self.line_key(ui, press, types, cx) {
            if works {
                cx.uses_middle(ui.ctx());
            }
            return true;
        }
        let button = tool::keyed(press).filter(|_| !types);
        // The tool in hand finishes its drag before another one is chosen.
        if button.is_some() && ui.input(|i| i.pointer.any_down()) {
            return true;
        }
        let late = button.is_some_and(|b| b.late) && self.on != 0;
        if (button.is_none() || late) && self.tool(|tool, canvas| tool.key(ui, press, canvas, cx)) == Some(true) {
            if works {
                cx.uses_middle(ui.ctx());
            }
            return true;
        }
        if let Some(button) = button {
            if !press.repeat {
                cx.uses_middle(ui.ctx());
                self.late = true;
                self.choose(button.id, cx);
            }
            return true;
        }
        match press.key {
            Key::Escape => self.let_go(cx),
            Key::Enter if !types && press.mods == Modifiers::NONE && self.canvas.select_again(cx) => {
                cx.uses_middle(ui.ctx());
                true
            }
            Key::Slash if !types && press.mods == Modifiers::NONE => {
                self.letters.focus_find = true;
                true
            }
            _ => types && !chord,
        }
    }

    /// For the caret. What came in the main window while the canvas had the keyboard is written already ([`Edit::write`]).
    fn typed(&mut self, ui: &Ui, text: &str, handed: bool, cx: &mut PlaceCx<'_>) -> bool {
        if !(self.late || handed) || self.large_groups().is_some() || !self.takes_text() {
            return false;
        }
        cx.uses_middle(ui.ctx());
        self.tool(|tool, canvas| tool.typed(text, canvas, cx));
        true
    }

    fn claims(&self) -> &'static [Chord] {
        // Nothing is held while a line is selected as a whole, so the tool has no use for its own.
        if self.canvas.whole_line().is_some() && self.tool_on().is_some_and(|tool| !tool.types()) {
            return LINE_KEYS;
        }
        self.tool_on().map(|tool| tool.claims()).unwrap_or_default()
    }

    fn let_go(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        // Escape comes here from the canvas, which hears it first, and from [`Place::key`].
        if let Some(kern) = self.large_groups() {
            kern.leave_large(cx);
            return true;
        }
        if self.leads_back(cx) {
            return false;
        }
        // Also where the canvas selects with the tool, as with Lasso, or shows no letter to draw.
        if self.button != "select" {
            self.late = true;
            self.choose("select", cx);
            return true;
        }
        let selection = &mut cx.old_window().tools.selection;
        if !selection.is_empty() {
            *selection = Selection::new();
        } else {
            self.canvas.let_go();
        }
        true
    }

    fn close_page(&mut self) -> bool {
        if let Some(kern) = self.large_groups() {
            kern.close_large();
            return true;
        }
        self.tool(|tool, _| tool.close_page()).unwrap_or(false)
    }

    fn takes_text(&self) -> bool {
        self.tool_on().is_some_and(|tool| tool.types())
    }

    fn copy_text(&mut self, takes: bool, cx: &mut PlaceCx<'_>) -> Option<Option<String>> {
        if !self.takes_text() {
            return None;
        }
        self.tool(|tool, canvas| tool.copy(takes, canvas, cx))
    }

    fn paste_text(&mut self, text: &str, cx: &mut PlaceCx<'_>) {
        if self.takes_text() {
            self.tool(|tool, canvas| tool.typed(text, canvas, cx));
        }
    }

    fn select_all(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        if let Some(kern) = self.large_groups() {
            kern.select_group(cx);
            return true;
        }
        if self.draws_letters() {
            // What the command selects is of the last glyph. While that one is let go of, Delete is for the line.
            self.canvas.select_again(cx);
        }
        self.tool(|tool, canvas| tool.select_all(canvas, cx)).unwrap_or(false)
    }

    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        if self.take_file(at, cx) {
            return;
        }
        // What one held in the place one comes from, before the font's text begins here with a letter of its own.
        // The letter the window begins with by itself is nobody's choice.
        let before = Arc::clone(&cx.focus.glyph);
        let chosen = (scripts::first_letter(&cx.view.doc).as_ref() != Some(&before)).then_some(before);
        let weight = weight_of(at, cx);
        self.begin(cx);
        self.canvas.lay(cx);
        let (called, paired) = (at.get("glyph").is_some(), at.get("pair").is_some_and(Value::is_array));
        let new_line = at.get("line").and_then(Value::as_str) == Some(NEW_LINE);
        // Where the window was led before this, read before a tool takes hold of a line that stands elsewhere.
        let (meant, led) = (self.canvas.meant(cx), self.canvas.is_led_away(cx).then(|| cx.view.clone()));
        let weight = weight.or_else(|| led.clone().filter(|_| paired || (called && !new_line)));
        self.led_to = at.get("tool").and_then(Value::as_str).and_then(tool::button).map(|(_, button)| button.id);
        if let Some(button) = self.led_to {
            self.choose(button, cx);
        }
        // A font that shows here for the first time began with a letter of its text: the one asked for is brought.
        let asked = at.get("glyph").and_then(Value::as_str).map(Arc::<str>::from).or(chosen);
        let asked = asked.filter(|name| cx.view.doc.font.glyph(name).is_some());
        self.lead = asked.as_ref().and_then(|name| Lead::read(at, name, weight.clone()));
        let named = asked.clone().filter(|name| new_line && at.get("glyph").and_then(Value::as_str) == Some(&**name));
        if called {
            let fits = at.get("fit").and_then(Value::as_bool) != Some(false);
            self.canvas.opened = Some(if fits { Opened::Large } else { Opened::Whole });
        }
        // The weight that was asked for with a thing to show.
        let mut held_at = None;
        if let Some(name) = named.as_ref() {
            self.lead = None;
            held_at = weight;
            if !self.draws_letters() {
                self.choose("select", cx);
            }
            self.canvas.deselect(cx);
            if !self.canvas.begin_with(name, cx) {
                self.canvas.offer_letter(name, cx);
            }
        } else if let Some(lead) = &self.lead {
            // The word is offered with it: brought before, the letter would be held already and the word left out.
            cx.hold(&lead.glyph);
        } else if at.get("weights").and_then(Value::as_bool) == Some(true) {
            let name = asked.unwrap_or_else(|| Arc::clone(&cx.focus.glyph));
            // The row of the weight one looked at, and that weight in it.
            if let Some(weight) = &weight {
                cx.hold_view(weight);
            }
            self.canvas.offer_weights(&name, cx);
            self.canvas.opened = self.canvas.opened.map(|_| Opened::Whole);
        } else {
            let several = self.canvas.offer_letters(at, cx);
            if several {
                self.canvas.opened = self.canvas.opened.map(|_| Opened::Whole);
            }
            // The window has the letter already. One that nobody asked for here comes with the next pass.
            if let Some(name) = asked.filter(|_| !several) {
                if called {
                    let held = self.canvas.held().filter(|(_, letter)| letter.name == name).map(|(line, _)| line.view.key());
                    if held.is_none() || weight.as_ref().is_some_and(|view| held != Some(view.key())) {
                        self.bring_at(&name, weight.as_ref(), cx);
                    }
                } else if meant != Some(Why::Line) && (self.canvas.held.is_none() || name != cx.focus.glyph) {
                    // A weight that was chosen since is for the line in use, which has the letter let go of.
                    let mut led = led.filter(|_| weight.is_none());
                    if meant == Some(Why::Weight)
                        && let Some(view) = led.take().filter(|_| self.canvas.in_use().is_some())
                    {
                        self.canvas.lead_to(&view, cx);
                    }
                    self.bring_at(&name, led.as_ref(), cx);
                }
            }
            // The text goes along in the next pass, as after a press in the row of weights.
            held_at = weight;
            if let Some(weight) = &held_at {
                cx.hold_view(weight);
            }
        }
        self.arrive(cx);
        self.tool(|tool, canvas| tool.open(at, canvas, cx));
        // A tool that holds what it was opened at, such as a gap, takes the weight its line still has.
        if let Some(weight) = &held_at {
            if called || paired {
                self.canvas.lead_to(weight, cx);
            } else {
                cx.hold_view(weight);
            }
        }
        if let Some(lead) = at.get("color").and_then(Value::as_str).and_then(color::Lead::of) {
            self.canvas.layers.color.lead_to(lead);
        }
        if let Some(what) = at.get("checks").and_then(Value::as_str) {
            self.checks.turn_to(what, cx);
        }
        match at.get("transform").and_then(Value::as_str) {
            Some("panel") => self.panels.transform.begin_at_front(),
            Some("batch") => self.panels.batch.offer_transform(),
            _ => {}
        }
        if new_line && named.is_none() {
            self.start_line(cx);
        }
        if ["with", "path"].iter().any(|key| at.get(*key).is_some_and(Value::is_string)) {
            self.panels.compare.open(at, cx);
        }
        // Whatever else is asked for shows on the canvas.
        if let Some(kern) = frame::bodies::kern(&mut self.tools) {
            match at.get("groups").and_then(Value::as_str) {
                Some(glyph) => kern.show_groups(glyph, crate::places::shared::line::Side::Left, cx),
                None => kern.close_large(),
            }
        }
    }

    fn view(&mut self, what: Move, cx: &mut PlaceCx<'_>) -> bool {
        if let Some(kern) = self.large_groups() {
            kern.zoom_large(what.factor());
            return true;
        }
        match what {
            Move::In | Move::Out => self.canvas.zoom_by(what.factor().map_or(1.0, f64::from)),
            Move::Back => self.canvas.fit_glyph(true),
            Move::All => {
                if let [_, _, Some(eye)] = self.canvas.fits() {
                    self.canvas.frame(eye);
                }
            }
            Move::Actual => {
                let one = self.canvas.held().map(|(line, _)| line.scale).or_else(|| Some(f64::from(self.canvas.text()?.size) / cx.view.em()));
                if let Some(one) = one.filter(|one| *one > 0.0) {
                    self.canvas.zoom_by(1.0 / (one * self.canvas.eye.zoom));
                }
            }
        }
        true
    }

    fn peek(&mut self, peek: layers::Peek) {
        self.canvas.layers.want(peek);
    }

    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        let own = self.canvas.undo(redo, cx);
        if !own {
            self.canvas.undoing(cx);
        }
        own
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

    fn hidden(&mut self) {
        self.arrived = None;
        self.checks.stop();
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if tag == checks::FIXED {
            self.checks.answer(out, cx);
            return;
        }
        if kern::group::TAGS.contains(&tag) {
            if let Some(kern) = frame::bodies::kern(&mut self.tools) {
                kern.group_answer(tag, out, cx);
            }
            return;
        }
        if tag == lacks::TAG {
            self.lacks.answer(out, cx);
            return;
        }
        if tag == super::change::TAG {
            self.panels.batch.batch.answer(out, cx);
            return;
        }
        if tag == super::compare::TAG {
            self.panels.compare.answer(out);
            return;
        }
        if tag == layers::TAG {
            self.canvas.layers.answer(out, cx);
            return;
        }
        self.tool(|tool, canvas| tool.answer(tag, out, canvas, cx));
    }

    fn save(&self) -> Value {
        let tools: Map<String, Value> = TOOLS.iter().zip(&self.tools).map(|(def, tool)| (def.id.to_string(), tool.save())).collect();
        json!({ "tool": self.button, "faces": self.faces, "tools": tools, "height": self.canvas.height.save(), "textPanel": self.text_panel.save(), "preview": self.preview.save(), "letters": self.letters.save() })
    }

    fn restore(&mut self, state: &Value) {
        if let Some(panel) = state.get("textPanel") {
            self.text_panel.restore(panel);
        }
        if let Some(preview) = state.get("preview") {
            self.preview.restore(preview);
        }
        self.canvas.height.restore(state.get("height"));
        if let Some(letters) = state.get("letters") {
            self.letters.restore(letters);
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
        let faces = state.get("faces").and_then(Value::as_array).into_iter().flatten();
        for (_, button) in faces.filter_map(Value::as_str).filter_map(tool::button) {
            if !self.faces.contains(&button.id) {
                self.faces.push(button.id);
            }
        }
    }

    fn read(&mut self, doc: &Rc<Doc>, with: &Reads<'_>) {
        if self.font == Some(doc.id) {
            self.arrived = None;
        } else {
            self.arrive_with(doc, with);
        }
    }

    fn stays(&self) -> bool {
        self.font.is_some()
    }

    /// The texts are given only once they are somebody's.
    fn work(&self) -> Vec<(&'static str, Value)> {
        let mut work: Vec<(&'static str, Value)> = self.tools.iter().flat_map(|tool| tool.work()).collect();
        if self.font.is_some() && self.canvas.stack.made() {
            work.push(("edit.texts", self.canvas.stack.kept()));
        }
        work.push(("edit.own", self.text_panel.own()));
        work.extend(self.canvas.layers.save().get_mut("behind").map(|behind| ("edit.behind", behind.take())));
        work.extend(self.preview.work());
        work.push(self.panels.batch.work());
        work.push(self.panels.compare.work());
        work
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        match part {
            // The lines are those of the font's file.
            "edit.texts" => {}
            // The window has them, not one Edit.
            super::frame::work::SCRIPTS => {}
            "edit.own" => self.text_panel.take_own(value),
            "edit.behind" => self.canvas.layers.restore(&json!({ "behind": value })),
            "edit.previewWeight" => self.preview.take_weight(value),
            panels::batch::WORK => self.panels.batch.batch.take_kept(value),
            panels::compare::WORK => self.panels.compare.take_work(value),
            _ => self.tools.iter_mut().for_each(|tool| tool.take_work(part, value)),
        }
    }

    fn notes(&mut self, doc: &DocState) -> Vec<(&'static str, Value)> {
        let mut notes: Vec<(&'static str, Value)> = self.tools.iter_mut().flat_map(|tool| tool.notes(doc)).collect();
        let (mine, known) = if self.font == Some(doc.id) {
            (self.canvas.stack.noted(), &self.canvas.stack.known)
        } else {
            let Some(left) = self.left.iter().find(|left| left.font == doc.id) else { return notes };
            (left.changed.then(|| left.kept.clone()), &left.known)
        };
        if let Some(mine) = mine {
            let there = font_record::get(&doc.font, RECORD).map(|(_, texts)| texts).unwrap_or_default();
            notes.push((RECORD, texts::joined(known, &mine, &there)));
        }
        notes
    }

    fn noted(&mut self, doc: u64, name: &str, before: &Value, now: &Value) {
        if name != RECORD {
            return;
        }
        // What waits was made from the texts before.
        self.arrived = None;
        if self.font == Some(doc) {
            let mine = self.canvas.stack.kept();
            texts::follow(&mut self.canvas.stack.known, &mine, before, now);
        } else if let Some(left) = self.left.iter_mut().find(|left| left.font == doc) {
            texts::follow(&mut left.known, &left.kept, before, now);
        }
    }
}

#[cfg(test)]
mod axes_tests;
#[cfg(test)]
mod between_tests;
#[cfg(test)]
mod press_tests;
#[cfg(test)]
mod tests;
