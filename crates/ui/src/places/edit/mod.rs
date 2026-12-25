//! Edit: one canvas with the person's texts, and tools that act on them (`docs/ui-canvas.md`).
//!
//! | Module | Holds |
//! |---|---|
//! | [`texts`] | the texts as the state of the window has them, and a rule that is tried in one |
//! | [`asked`] | what Edit is asked for from outside its canvas, and what it answers of itself |
//! | [`lay`] | where every line, letter and gap stands |
//! | [`eye`] | the view: the one way between the canvas and the screen |
//! | [`hit`] | what a point is on |
//! | [`label`] | the label over each line: its fields, moving, copying and deleting it, and Add Line under the last one |
//! | [`zoom`] | the zoom in percent and what to fit, in the row at the bottom of the window |
//! | [`tool`] | what a tool is, and the list of them |
//! | [`again`] | the way back to the glyph one let go of |
//! | [`alternate`] | Make Alternate: the new form in the place of its letter |
//! | [`ligature`] | Make Ligature: the letters it joins, its menu, and what undo brings back |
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
//! | [`part`] | what is open inside the held letter, as an accent in é |
//! | [`drawing`] | the canvas of the drawing tools, inside a text |
//! | [`outline`], [`typing`], [`space`], [`kern`], [`hand`] | the tools |
//!
//! [`Canvas`] is what every tool works on, [`Edit`] the place: it lays the canvas out, paints it, and hands events to the
//! tool that is on.
//!
//! The texts, the held letter and what is open in it, the line in use and what waits are in the state of the window
//! ([`glyphcraft_window::edit`]), for each font and side. The canvas reads its copy of that ([`Canvas::mine`]) and changes it only by
//! [`Canvas::act`]. What it has itself is how one looks at them: the view, what comes into it, one glyph alone.

mod again;
pub mod alone;
pub mod alternate;
pub mod asked;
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
pub mod ligature;
pub mod missing;
pub mod outline;
mod pane;
pub mod panels;
pub mod part;
pub mod preview;
mod row;
pub mod shows;
pub mod space;
pub mod texts;
pub mod tool;
pub mod typing;
mod undone;
pub mod words;
mod zones;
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
use craft_ext::ui::runtime::clicks;
use craft_ext::ui::runtime::shown::passes;
use egui::layers::ShapeIdx;
use egui::{Align2, Color32, Event, Id, Key, LayerId, Modifiers, Painter, PointerButton, Pos2, Rect, Response, Shape, Stroke, Ui, Vec2, pos2, vec2};
use glyphcraft_engine::color::layers::{GlyphColor, glyph_color};
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_engine::{DocState, font_record};
use glyphcraft_model::{Font, metric};
use glyphcraft_textlayout::Item;
use glyphcraft_tools::{Selection, ViewChange};
use glyphcraft_window::edit::{Crop, Edit as EditState, EditAct, Waits as Awaited};
use glyphcraft_window::shared::Shared;
use glyphcraft_window::{Action, State};
use serde_json::{Map, Value, json};

use self::asked::{LineRow, Wish};
use self::eye::Eye;
use self::frame::rail::{self, SLOTS};
use self::hit::Hit;
use self::lay::{Around, Block, Laid, Letter, Line};
use self::texts::{Offer, Own, RECORD, SIZES, Spot, Stack, Text, TextId, With};
use self::tool::{Phase, Pointer, TOOLS, Tool};
use super::kit;
use super::proof::lacking;
use super::shared::cell;
use super::shared::doc::{Doc, MAX_TEXT};
use super::shared::ink::Ink;
use super::shared::letters::{Caption, Letters};
use super::shared::line::Stage;
use super::shared::pan::{self, Aim, Move, Off};
use super::shared::rulers;
use super::shared::scripts;
use super::shared::scripts::is_drawn;
use super::shared::stand::Stand;
use super::shared::store::Lacks;
use super::shared::weights::Weight;
use super::shared::words::Words;
use super::tokens::{Look, font, gap, size};
use super::{FirstTexts, Place, PlaceCx, PlaceDef, Press, Reads};
use crate::app::carry::{NO_GLYPH, Names};
use crate::app::catalog::SELECT_TOOL;
use crate::app::plain_text;
use crate::app::timing::time;
use crate::canvas::color::swatch;
use crate::canvas::text::TEXT_TOOL;
use crate::canvas::tokens as canvas_tokens;
use crate::canvas::tools::apply;
use crate::control::OWN;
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
        /// The two views of the canvas: the lines of text, or one glyph of them.
        lines: "glyphcraftEdit.lines" = "Lines";
        one_glyph: "glyphcraftEdit.oneGlyph" = "One Glyph";
        previous_in_line: "glyphcraftEdit.previousInLine" = "Previous Glyph in Line";
        next_in_line: "glyphcraftEdit.nextInLine" = "Next Glyph in Line";
        /// Gives the held letter a drawing at a weight that lies between two drawings.
        draw_here: template "glyphcraftEdit.drawHere" = "Draw {weight} here";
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
/// How many view commands wait for a letter that is on its way.
const MAX_TURNS: usize = 64;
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
    /// The files the feature code includes ([`crate::places::shared::doc::Doc::includes`]).
    includes: u64,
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

/// The letter `glyph` that another place showed in a word ([`PlaceCx::open_in_edit`]), as [`EditAct::Wait`] takes it. `place`: where it was
/// seen on the axes. `None` for a letter without a word, which the tool brings.
fn word_at(at: &Value, glyph: &Arc<str>, place: Option<Stand>) -> Option<Awaited> {
    let word = at.get("word")?.as_str().filter(|w| !w.is_empty())?;
    let item = at.get("item").and_then(Value::as_u64).and_then(|i| usize::try_from(i).ok())?;
    let features = texts::features(at.get("features")).unwrap_or_default();
    Some(Awaited::Word { glyph: Arc::clone(glyph), word: word.chars().take(MAX_TEXT).collect(), item, features, at: place })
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
    /// What the state of the window has of this side: the texts, the held letter and what is open in it, the line in use, what
    /// waits. A copy by its address, which [`Canvas::see`] alone writes.
    mine: Shared<EditState>,
    /// The document whose texts these are; `None` before any showed.
    doc: Option<u64>,
    /// The side they were read from last: with another one they have to be laid out again.
    side: Option<bool>,
    pub laid: Rc<Laid>,
    pub eye: Eye,
    /// How deep the rulers at the left and the top of the paper are; 0 while they don't show.
    edge: f32,
    part_view: part::PartView,
    /// This pass drew the frame of Crop Picture.
    crop_drawn: bool,
    /// Somebody dragged the value of a line in this pass ([`Canvas::pass_over`]).
    dragged: bool,
    /// The rule that is tried in the offered text ([`Canvas::show_trial`]).
    trial: Option<texts::Trial>,
    /// While something is opened: the place on the axes it is asked for at. Only lines that stand there count as having it, and
    /// what is offered for it stands there.
    aim: Option<Stand>,
    /// What stands between the letters of the texts ([`Canvas::surround`]).
    around: Option<Around>,
    from: Option<From>,
    /// `laid` need not be made again in the next pass.
    whole: bool,
    /// The view from before a text was offered.
    before: Option<Eye>,
    fresh: Option<Fresh>,
    fitted: Option<Fitted>,
    still: Option<Still>,
    /// A letter was opened, which is to come into view ([`Canvas::bring_whole`]).
    opened: Option<Opened>,
    /// The letter `opened` is about, where one was named.
    opened_for: Option<Arc<str>>,
    /// The view from before the letter was fitted to the paper, for Ctrl 0 to go back to.
    away: Option<Eye>,
    /// The zoom the line in use was last brought into view at ([`Canvas::keep_line`]).
    zoomed: f64,
    /// A line got another size or line spacing, and what one works on is to be in view then.
    sized: bool,
    /// Space is held: only the letters show.
    clean: bool,
    /// View commands that came while a letter that was opened is still on its way, in their order ([`Canvas::turn`]). What the
    /// program does meanwhile leaves them; a press, a key or a request for another letter drops them.
    turns: Vec<Move>,
    /// Where the caret was when a view command had put the view, until the next pass is over: what brought it there came before
    /// the command, whose view stands.
    framed: Option<typing::Seen>,
    /// A step of the font was asked for, and what it changes is to be seen.
    undone: Option<undone::Undone>,
    /// Where the labels of the lines stand on the screen, as they were painted last.
    labelled: Vec<Rect>,
    /// Those of them that let the held letter have the pointer where it reaches into them, as an accent does, and the point of it the
    /// pointer is on. While a button is down it is the point that was pressed.
    heads: Vec<Rect>,
    on_ink: Option<Pos2>,
    /// How much of the lower part of the paper the row lies over that says which styles can't be used.
    covered: f32,
    /// The held letter shows alone.
    alone: Option<alone::Alone>,
    /// The letter that was put behind the held one, until its line is shaped ([`Canvas::find_behind`]).
    behind: Option<(Spot, Arc<str>)>,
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
    /// What the state has of this side. It is read here and changed by [`Canvas::act`].
    pub fn mine(&self) -> &EditState {
        &self.mine
    }

    pub fn texts(&self) -> &Stack {
        self.mine.texts()
    }

    /// Reads what the state has of the side `second`, and lets go of what the view kept for something that is gone from there. Where
    /// it has nothing there are no texts here either.
    fn see(&mut self, state: &State, second: bool) {
        let Some(doc) = self.doc else { return };
        let mine = state.doc(doc).and_then(|doc| doc.desk(second).share_edit()).unwrap_or_default();
        if self.side.replace(second) != Some(second) {
            self.whole = false;
        }
        if Shared::ptr_eq(&mine, &self.mine) {
            return;
        }
        let held = self.stood();
        self.mine = mine;
        self.close_to(self.mine.part().map_or(0, |part| part.steps().len()), held);
        let strip = self.strip_id();
        if strip.is_none() {
            self.before = None;
        }
        self.trial = self.trial.take().filter(|trial| Some(trial.text) == strip);
    }

    /// Changes what the state has of this side: the only way there is. All that is read and changed through `cx` from then on is of
    /// the line that is in use after it, with the letter held there. Whether anything is another now.
    pub fn act(&mut self, cx: &mut PlaceCx<'_>, act: EditAct) -> bool {
        let waited = self.mine.waits().is_some();
        let changed = self.send(cx, act);
        if waited && self.mine.waits().is_none() {
            // Those that name a place are about the letter that doesn't come.
            self.turns.retain(|what| !what.names_place());
        }
        changed
    }

    /// The frame of Crop Picture, while one places it.
    pub fn crop(&self) -> Option<&Crop> {
        self.mine.crop()
    }

    /// The frame of Crop Picture comes. Show Image goes on, for the picture has to be in sight.
    pub fn start_crop(&mut self, crop: Crop, cx: &mut PlaceCx<'_>) {
        if self.crop().is_some_and(|now| now.glyph == crop.glyph && now.layer == crop.layer) {
            return;
        }
        if !cx.old_window().view.display.image {
            cx.run("view.showImage", json!({ "on": true }));
        }
        self.act(cx, EditAct::Crop(Some(crop)));
    }

    /// The frame goes. With `keep` the picture is cropped to it: one undo step, and none where that is the part that shows.
    pub fn end_crop(&mut self, keep: bool, cx: &mut PlaceCx<'_>) {
        let Some(crop) = self.crop().cloned() else { return };
        self.act(cx, EditAct::Crop(None));
        if !keep {
            return;
        }
        let on = json!({ "glyph": &*crop.glyph, "layer": crop.layer });
        let info = cx.query("image.getInfo", &on).unwrap_or_default();
        let Some(image) = info.get("image") else { return };
        if drawing::crop::frame_of(image).is_none_or(|stored| stored == crop.rect) {
            return;
        }
        if drawing::crop::whole_of(image) == Some(crop.rect) {
            cx.run("image.resetCrop", on);
        } else {
            cx.run("image.setCrop", json!({ "glyph": &*crop.glyph, "layer": crop.layer, "rect": crop.rect }));
        }
    }

    /// [`Canvas::act`] for the answer to what waited: the view commands go on to wait for the letter that comes.
    fn send(&mut self, cx: &mut PlaceCx<'_>, act: EditAct) -> bool {
        let Some(doc) = self.doc else { return false };
        let had = self.has_part();
        let before = self.mine.letter().cloned();
        let changed = cx.app.act(&Action::Edit { doc, second: cx.second, act });
        self.see(&cx.app.view.state, cx.second);
        if had && !self.has_part() {
            // The next letter may be the glyph that was open, by itself now.
            cx.app.view.placed = None;
        }
        // The letter that was to come into view is left for another: nothing is to come into view any more.
        if before.is_some() && before == self.opened_for && before.as_ref() != self.mine.letter() {
            self.opened = None;
        }
        if cx.view.doc.id == doc {
            cx.stands(&self.mine);
        }
        changed
    }

    /// [`Canvas::act`] for one that makes a line. That is in use then, and given; `None` when the canvas is full.
    fn act_new(&mut self, cx: &mut PlaceCx<'_>, act: EditAct) -> Option<TextId> {
        let before = self.texts().texts().count();
        self.act(cx, act);
        self.in_use().filter(|_| self.texts().texts().count() > before)
    }

    /// The letter that stands at `spot` as the texts are laid out, if the font has it.
    fn letter_at(&self, spot: Spot, font: &Font) -> Option<Arc<str>> {
        let (line, letter) = self.laid.find(spot)?;
        let name = &self.laid.lines.get(line)?.letters.get(letter)?.name;
        font.glyph(name).map(|_| Arc::clone(name))
    }

    /// The font as the texts were laid out with it.
    fn font(&self) -> Option<&Font> {
        self.from.as_ref().map(|from| &*from.font)
    }

    /// How the canvas is left while another font shows.
    fn leave(&self, font: u64) -> Left {
        let alone = self.alone.clone().map(|alone| (alone, self.eye));
        Left { font, eye: self.lines_eye(), before: self.before, alone, fitted: self.fitted }
    }

    /// Glyphs of the font have other names: what is to come into view or to stand behind another letter keeps its own. The state has
    /// the names of all else.
    fn rename(&mut self, names: &Names<'_>) {
        for name in self.opened_for.iter_mut().chain(self.behind.iter_mut().map(|(_, name)| name)) {
            names.shared(name);
        }
        self.opened_for.take_if(|name| &**name == NO_GLYPH);
        self.behind.take_if(|(_, name)| &**name == NO_GLYPH);
    }

    /// The held letter and its line. Kern's gap hangs on it ([`Line::gap_of`]), and so does the letter open for drawing.
    pub fn held(&self) -> Option<(&Line, &Letter)> {
        self.laid_at(self.mine.held()?)
    }

    /// What stands at `spot` as the texts are laid out, and its line.
    fn laid_at(&self, spot: Spot) -> Option<(&Line, &Letter)> {
        let (line, letter) = self.laid.find(spot)?;
        let line = self.laid.lines.get(line)?;
        Some((line, line.letters.get(letter)?))
    }

    pub fn held_spot(&self) -> Option<Spot> {
        self.mine.held()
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
        self.reveal_held();
    }

    /// The text one works in: the one in use, else the one that was last, or that now stands in its place, else the first one.
    pub fn text(&self) -> Option<&Text> {
        self.mine.text()
    }

    /// The line and row whose place on the axes is that of this side, also while no line is in use: then it is the one that was
    /// in use last.
    pub fn line_in_use(&self) -> Option<LineRow> {
        self.mine.line_in_use()
    }

    /// The place on the axes that the label of a line shows.
    pub fn stand_in(&self, id: TextId) -> Option<&Stand> {
        let text = self.texts().get(id)?;
        Some(text.at_of(self.mine.row_in(text)))
    }

    /// The line in use: that of the letter one holds or let go of last, or with the caret. `None` after a click beside all
    /// lines: what one types or presses in Glyphs then begins a new one, like the line that was in use last.
    pub fn in_use(&self) -> Option<TextId> {
        self.mine.in_use()
    }

    /// Nothing is selected any more: no letter and no line.
    pub fn deselect(&mut self, cx: &mut PlaceCx<'_>) {
        self.act(cx, EditAct::Deselect);
        drop_inside(cx);
    }

    /// The line that is selected as a whole, by a click beside its letters or on its label.
    pub fn whole_line(&self) -> Option<TextId> {
        self.mine.whole_line()
    }

    /// Selects a line as a whole: no letter of it is held.
    fn choose_line(&mut self, id: TextId, cx: &mut PlaceCx<'_>) {
        cx.old_window().select(Selection::new());
        self.act(cx, EditAct::Choose(id));
    }

    /// A click where [`Canvas::is_beside`] says so: in the band of a line it selects that line, elsewhere it deselects. Beside one
    /// glyph alone it lets go of what is selected in that, and `twice` it leads back to the lines.
    ///
    /// While a glyph is open inside the held letter it does nothing: a second click closes one level ([`Canvas::close_part`]), and
    /// this one would close them all.
    pub fn click_beside(&mut self, at: Pos2, twice: bool, cx: &mut PlaceCx<'_>) {
        if self.has_part() {
            return;
        }
        if self.is_alone() {
            self.click_beside_field(twice, cx);
            return;
        }
        let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
        let line = self.laid.blocks.iter().find(|block| at.y >= y(self.top_of(block)) && at.y < y(block.bottom)).map(|block| block.text);
        match line {
            Some(id) => self.choose_line(id, cx),
            None => self.deselect(cx),
        }
    }

    /// Where something under a line goes that begins at `y` on the screen and reaches `need` further down: all of it stays on
    /// the paper, and over the row that covers its lower part. What begins below the paper stays there.
    fn uncovered(&self, y: f32, need: f32) -> f32 {
        let end = self.eye.paper.bottom();
        if y >= end { y } else { y.min(end - self.covered - need) }
    }

    /// Whether a point of the screen is on a label or on what else stands over the canvas.
    pub fn is_covered(&self, at: Pos2) -> bool {
        // A click may end a little beside where it began.
        let on_ink = self.on_ink.is_some_and(|ink| ink.distance(at) < gap::M);
        self.labelled.iter().any(|rect| rect.contains(at) && !(on_ink && self.heads.contains(rect)))
    }

    /// Whether a point of the screen is beside the letters of every line and the labels, and away from the numbers under the
    /// letters ([`Canvas::click_beside`]). Only the glyph that shows alone counts then.
    pub fn is_beside(&self, at: Pos2) -> bool {
        if self.is_alone() {
            return !self.field().is_some_and(|field| field.contains(at)) && !self.is_covered(at);
        }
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
            // A value of the line may be on its way, which goes on.
            self.wait_no_more(cx);
        } else {
            self.act(cx, EditAct::WorkIn(id));
        }
    }

    /// Takes a line to `to` on the axes, which brings it into use, also when none was. A line that is gone by now moves nothing.
    /// `drag`: the value is on its way, and the line has it once nobody goes on with that ([`Canvas::pass_over`]). `visit`: the number
    /// that was given for this going.
    fn move_to(&mut self, (id, row): LineRow, to: Stand, drag: bool, visit: Option<u64>, cx: &mut PlaceCx<'_>) {
        if self.texts().get(id).is_none_or(|text| text.row_with(row).is_none()) {
            return;
        }
        // Nobody goes on with something new while a value is on its way: an axis that is animated moves in every pass.
        if !(drag && self.texts().dragged() == Some((id, row))) {
            self.work_in(id, cx);
        }
        self.stay();
        let to = to.settled(&cx.view.doc.font);
        if let Some(master) = to.master() {
            // A master that is chosen shows its own drawing, and none between the weights.
            layers::show_own(cx, master);
        }
        self.dragged |= drag;
        self.act(cx, if drag { EditAct::Drag { text: id, row, to, visit } } else { EditAct::Move { text: id, row, to, visit } });
        self.lay_and_agree(cx);
    }

    /// [`Canvas::move_to`] for the label of a line and for Properties. An offered line is the person's from then on.
    pub fn lead_line(&mut self, id: TextId, to: Stand, drag: bool, cx: &mut PlaceCx<'_>) {
        self.adopt(id, cx);
        if let Some(line) = self.line_in_use().filter(|(text, _)| *text == id) {
            self.move_to(line, to, drag, None, cx);
        }
    }

    /// Escape in the middle of a drag: the line is where it was before. `false` when no value of a line is dragged.
    fn give_up_drag(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let drags = self.texts().dragged().is_some();
        if drags {
            self.act(cx, EditAct::CancelDrag);
            self.lay_and_agree(cx);
        }
        drags
    }

    /// The pass is over: a drag that nobody went on with in it has ended. `down`: a button is, so that one goes on that did not move
    /// in this pass.
    fn pass_over(&mut self, down: bool, cx: &mut PlaceCx<'_>) {
        if !std::mem::take(&mut self.dragged) && !down && self.texts().dragged().is_some() {
            self.act(cx, EditAct::EndDrag);
            self.lay_and_agree(cx);
        }
    }

    /// The person changes something about a line: an offered one is theirs from then on.
    pub fn adopt(&mut self, id: TextId, cx: &mut PlaceCx<'_>) {
        if self.strip_id() == Some(id) {
            self.keep(cx);
        }
        self.work_in(id, cx);
    }

    /// Gives a line another size or line spacing: an undo step, the whole of a drag one. An offered line is the person's from then on,
    /// in the same step.
    pub fn measure(&mut self, id: TextId, size: f32, lead: f32, cx: &mut PlaceCx<'_>) {
        self.work_in(id, cx);
        self.stay_sized();
        self.act(cx, EditAct::Measure { text: id, size, lead });
    }

    /// The button is up: the next size or line spacing is a step of its own.
    fn measured(&mut self, cx: &mut PlaceCx<'_>) {
        if self.texts().measuring() {
            self.act(cx, EditAct::Measured);
        }
    }

    /// Breaks a line in two at its caret, and gives the one to go on in ([`Stack::split`]).
    fn split_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        let new = self.act_new(cx, EditAct::Split(id))?;
        self.lay(cx);
        Some(new)
    }

    /// Puts what stands in a line behind the one over it, and gives that one and where the two meet ([`Stack::join`]).
    fn join_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) -> Option<(TextId, usize)> {
        let before = self.texts().texts().count();
        self.act(cx, EditAct::Join(id));
        let over = self.in_use().filter(|_| self.texts().texts().count() < before)?;
        self.lay(cx);
        Some((over, self.texts().get(over)?.items.cursor()))
    }

    /// A press on the letter `name` in Glyphs, while no caret stands in a text: it takes the place of the held letter, and
    /// the view stays; without one it begins a new line. `false` when the canvas is full.
    pub fn pick(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        self.turns.clear();
        self.leave_part(cx);
        if self.is_alone() {
            return self.pick_alone(name, cx);
        }
        if let Some(spot) = self.mine.held().and_then(|spot| self.put(spot, name, cx)) {
            self.hold(spot, cx);
            return true;
        }
        self.begin_with(name, cx)
    }

    /// Begins a new line with the letter `name` and holds it. `false` when the canvas is full.
    fn begin_with(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        let new = item(&cx.view.doc, name);
        let Some(id) = self.new_text(cx) else { return false };
        self.write(id, 0..0, vec![new], cx);
        self.rest(cx);
        self.brings(id, 0, name, cx);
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
        self.write(spot.text, items, vec![new], cx);
        self.rest(cx);
        self.brings(spot.text, at, name, cx);
        Some(Spot { text: spot.text, item: at, nth: 0 })
    }

    /// An empty line goes when one leaves it. While one types, the one with the caret stays.
    fn sweep(&mut self, cx: &mut PlaceCx<'_>) {
        if self.texts().litter(self.in_use().filter(|_| self.mine.types())) {
            self.stay();
            self.act(cx, EditAct::Sweep);
            self.lay(cx);
        }
    }

    /// Holds no letter, until one is pressed or asked for.
    fn let_go(&mut self, cx: &mut PlaceCx<'_>) {
        self.act(cx, EditAct::LetGo);
    }

    /// Holds a letter. The window goes to it and to the place of its line on the axes; that ends a change that is open for
    /// another. Where no letter stands, as at the caret in an empty line, the window goes to the place alone.
    ///
    /// What is open inside the letter before closes ([`Canvas::close_to`]), and the new letter is in sight in the view from before.
    /// Where the pointer chose that, the view stays ([`Canvas::hold_pressed`]).
    pub fn hold(&mut self, spot: Spot, cx: &mut PlaceCx<'_>) {
        let letter = self.letter_at(spot, &cx.view.doc.font);
        if self.mine.held() == Some(spot) {
            // Other texts or features made another letter of it.
            if letter.is_some() && self.mine.letter() != letter.as_ref() {
                self.act(cx, EditAct::LaidOut { held: Some(spot), letter });
            }
            return;
        }
        // A letter that was to come with its word, which is not waited for any more.
        let waited = self.waits_for_word();
        let closes = self.has_part();
        self.act(cx, EditAct::Hold { spot, letter });
        if waited && self.mine.letter() != self.opened_for.as_ref() {
            self.opened = None;
        }
        if closes {
            self.keep_in_sight();
        }
    }

    /// The held letter was picked again: the side that is linked goes over to it.
    fn pick_again(&mut self, cx: &mut PlaceCx<'_>) {
        if let Some(spot) = self.mine.held() {
            let letter = self.letter_at(spot, &cx.view.doc.font);
            self.act(cx, EditAct::Hold { spot, letter });
        }
    }

    /// What stands at `spot`, now that the texts are laid out, is the held letter. Nobody asked for it.
    fn hold_as_laid(&mut self, spot: Spot, cx: &mut PlaceCx<'_>) {
        let letter = self.letter_at(spot, &cx.view.doc.font);
        let had = self.has_part() && self.mine.held() != Some(spot);
        self.act(cx, EditAct::LaidOut { held: Some(spot), letter });
        if had && !self.has_part() {
            self.keep_in_sight();
        }
    }

    /// Whether a line stands where something is asked for, if a place was named for it.
    pub fn is_there(&self, line: &Line) -> bool {
        let at = || self.texts().get(line.text).map(|text| text.at_of(line.row));
        self.aim.as_ref().is_none_or(|aim| at().is_some_and(|at| at.meets(aim)))
    }

    /// Where the letter `name` stands in a line that is one of `these`, with the room of that line: the one that is held, else the
    /// row in use, else the first of the text one works in, else the topmost.
    fn find(&self, name: &str, these: impl Fn(&Line) -> bool) -> Option<(Spot, Area)> {
        if let Some((spot, (line, letter))) = self.mine.held().zip(self.held())
            && &*letter.name == name
            && these(line)
        {
            return Some((spot, line.area()));
        }
        let there = self.laid.lines.iter().filter(|line| these(line));
        let has = there.filter_map(|line| Some((line, line.spot(line.named(name)?)?)));
        has.min_by_key(|(line, _)| self.away(line)).map(|(line, spot)| (spot, line.area()))
    }

    /// How far a line is from the one in use, for a choice among several: the least is the row in use, then come the others of its
    /// text.
    pub fn away(&self, line: &Line) -> (bool, bool) {
        let text = self.text();
        (text.map(|text| text.id) != Some(line.text), text.map(|text| self.mine.row_in(text)) != Some(line.row))
    }

    /// Opens the letter `name` from a panel of Edit: where a line that stands at the place of the one in use has it, else in an
    /// offered one there. No line moves.
    pub fn open_letter(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        self.wait_no_more(cx);
        self.turns.clear();
        let before = self.aim.clone();
        self.aim.get_or_insert_with(|| cx.stand());
        if !self.go(name, cx) {
            self.offer_letter(name, cx);
        }
        self.aim = before;
    }

    /// Puts the letter `name` in the place of the held one, `shown`: the letters beside it stay, so a pair keeps its
    /// partner. Where `shown` is not the held letter, or both are typed alike, `name` is opened instead.
    pub fn stand_for(&mut self, shown: &str, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        self.wait_no_more(cx);
        let doc = Rc::clone(&cx.view.doc);
        let typed = kern::reading::typed_as(&doc, name);
        let stands = self.held().is_some_and(|(_, letter)| &*letter.name == shown && kern::reading::typed_as(&doc, &letter.name) != typed);
        match self.held_spot().filter(|_| stands).and_then(|spot| self.put(spot, &typed, cx)) {
            Some(spot) => self.hold(spot, cx),
            None => self.open_letter(name, cx),
        }
    }

    /// Holds the letter `name` where a text has it: in the text one works in, else in the first one from the top. While
    /// something is opened at a place, only the lines that stand there count.
    pub fn go(&mut self, name: &str, cx: &mut PlaceCx<'_>) -> bool {
        let Some((spot, area)) = self.find(name, |line| self.is_there(line)) else { return false };
        if self.mine.held() != Some(spot) {
            self.hold(spot, cx);
            // Of its line as much as there is room for, and the letter in any case.
            self.reveal(area);
        } else {
            self.leave_part(cx);
        }
        self.reveal_held();
        true
    }

    /// Holds the letter `name` in a line that is one of `these` ([`Canvas::find`]).
    fn go_where(&mut self, name: &str, these: impl Fn(&Line) -> bool, cx: &mut PlaceCx<'_>) -> bool {
        let Some((spot, _)) = self.find(name, these) else { return false };
        self.hold(spot, cx);
        self.reveal_held();
        true
    }

    /// The letter that the linked side went to is held where a line has it, and else nothing changes here. Until the lines have their
    /// letters none of them can be told to have this one, and it waits.
    fn go_with_linked(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(Awaited::Letter(name)) = self.mine.waits().cloned() else { return };
        if !self.whole {
            return;
        }
        // It is held as the answer to what waits, so that the state knows where it came from and does not send it back.
        if let Some((spot, _)) = self.find(&name, |_| true) {
            let letter = self.letter_at(spot, &cx.view.doc.font);
            let another = self.mine.held() != Some(spot);
            self.send(cx, EditAct::Hold { spot, letter });
            if another {
                self.reveal_held();
            }
        } else {
            self.send(cx, EditAct::StopWaiting);
        }
    }

    /// Whether the letter that waits is one that another place showed in a word.
    fn waits_for_word(&self) -> bool {
        matches!(self.mine.waits(), Some(Awaited::Word { .. }))
    }

    /// What waited for the texts to be shaped is over: the person goes on with something else.
    fn wait_no_more(&mut self, cx: &mut PlaceCx<'_>) {
        if self.mine.waits().is_some() {
            self.act(cx, EditAct::StopWaiting);
        }
    }

    /// What waits is taken out, to be done now.
    fn take_wait(&mut self, cx: &mut PlaceCx<'_>) -> Option<Awaited> {
        let waits = self.mine.waits().cloned()?;
        self.send(cx, EditAct::StopWaiting);
        Some(waits)
    }

    /// What waits is set aside until [`Canvas::wait_again`], which takes whether anything was.
    fn set_aside(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        self.mine.waits().is_some() && self.send(cx, EditAct::SetAside)
    }

    fn wait_again(&mut self, aside: bool, cx: &mut PlaceCx<'_>) {
        if aside {
            self.send(cx, EditAct::WaitAgain);
        }
    }

    /// Does what nobody asked for just now: what waits for the texts to be shaped goes on waiting.
    pub fn by_itself<R>(&mut self, cx: &mut PlaceCx<'_>, does: impl FnOnce(&mut Canvas, &mut PlaceCx<'_>) -> R) -> R {
        let aside = self.set_aside(cx);
        let out = does(self, cx);
        self.wait_again(aside, cx);
        out
    }

    /// Holds the letter `name` where a text has the word `items` with it at `item`, in the text one works in before others. As for
    /// [`Canvas::go`], a place that was named counts.
    fn go_in_word(&mut self, name: &str, items: &[Item], item: usize, cx: &mut PlaceCx<'_>) -> bool {
        if items.is_empty() {
            return false;
        }
        let laid = Rc::clone(&self.laid);
        let (now, held) = (self.text().map(|text| text.id), self.mine.held());
        let words = self.texts().texts().flat_map(|text| {
            let all = text.items.items().windows(items.len()).enumerate().filter(move |(_, some)| *some == items);
            all.map(move |(from, _)| Spot { text: text.id, item: from + item, nth: 0 })
        });
        let found = words.filter_map(|spot| {
            let (line, letter) = laid.find(spot)?;
            let line = laid.lines.get(line).filter(|line| self.is_there(line))?;
            (&*line.letters.get(letter)?.name == name).then_some((spot, line))
        });
        let Some((spot, line)) = found.min_by_key(|(spot, _)| (Some(spot.text) != now, Some(*spot) != held)) else { return false };
        self.leave_part(cx);
        self.hold(spot, cx);
        self.reveal(line.area());
        true
    }

    /// Brings the held letter into view with the room it has in its line. Where the paper is not that high it is the glyph itself,
    /// from the ascender to the descender or as it is drawn: at the upper edge of a high line there is nothing to see.
    fn reveal_held(&mut self) {
        let Some((line, letter)) = self.held() else { return };
        let (room, glyph) = (letter_area(line, letter), whole_glyph(line, letter));
        let most = f64::from(self.desk().height()) / self.eye.zoom;
        let fits = [room, glyph].into_iter().find(|area| area.height() <= most);
        let area = fits.or_else(|| drawn_area(line, letter)).unwrap_or(glyph);
        self.reveal(area);
    }

    /// The room of what one works on: the caret while one types, else the held letter.
    fn hand_area(&self) -> Option<Area> {
        if !self.mine.types() {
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

    /// How wide a line can be, on the canvas, to stand wholly in view from the gutter on. Without a paper, as before the first
    /// pass, nothing limits it.
    fn line_room(&self) -> f64 {
        let desk = self.desk();
        if desk.is_positive() { (f64::from(desk.width()) - GUTTER - AHEAD) / self.eye.zoom } else { f64::INFINITY }
    }

    /// The line in use stands wholly in view where the paper is wide enough for it: when a part of it is out of view, it begins
    /// at the gutter again.
    fn keep_line(&mut self) {
        let desk = self.desk();
        if !self.whole || self.fresh.is_some() || self.is_apart() || !desk.is_positive() {
            return;
        }
        let Some(id) = self.text().map(|text| text.id) else { return };
        let mut lines = self.laid.lines.iter().filter(|line| line.text == id).peekable();
        let to_left = lines.peek().is_some_and(|line| line.to_left);
        let Some(area) = lines.map(Line::area).reduce(|a, b| a.union(b)).filter(Area::is_finite) else { return };
        let top = self.laid.blocks.iter().find(|block| block.text == id).map_or(area.y0, |block| self.top_of(block));
        let (zoom, paper, edge) = (self.eye.zoom, self.eye.paper, f64::from(self.edge));
        if area.width() > self.line_room() {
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

    /// Whether `what` waits: for the paper, for the first view of the texts, or for a letter that was opened, which gets a view of its
    /// own once the texts stand still. A place in a letter also waits for the letters beside it to be shaped, since they move it.
    fn waits_for(&self, what: Move) -> bool {
        let first = self.fresh.as_ref().is_some_and(|fresh| fresh.eye.is_none());
        let opens = self.opened.is_some() || matches!(self.mine.waits(), Some(Awaited::Word { .. } | Awaited::Letter(_)));
        let shapes = !self.whole && (what.names_place() || self.held().is_none());
        first || opens || shapes || !self.eye.paper.is_positive()
    }

    /// Carries out a view command, after those before it and once it need not wait ([`Canvas::waits_for`]). `em` and `margin`: the
    /// units of an em, and the part of the paper that stays free beside a rectangle.
    fn turn(&mut self, what: Move, em: f64, margin: f64) -> Result<(), Off> {
        self.turn_on(em, margin);
        if self.turns.is_empty() && !self.waits_for(what) {
            return self.carry_out(what, em, margin);
        }
        if matches!(what, Move::To(aim) if aim.is_whole()) {
            self.turns.clear();
        }
        if self.turns.len() >= MAX_TURNS {
            return Err(Off::Full(MAX_TURNS));
        }
        self.turns.push(what);
        Ok(())
    }

    /// Carries out the view commands that waited, up to the first that still does.
    fn turn_on(&mut self, em: f64, margin: f64) {
        while let Some(what) = self.turns.first().copied().filter(|what| !self.waits_for(*what)) {
            self.turns.remove(0);
            if let Err(why) = self.carry_out(what, em, margin) {
                log::warn!("{what:?} waited, and now {why}");
            }
        }
    }

    /// The view that a command asked for wins over what the program would still bring into view for what came before it: the
    /// caret, and what one works on in a line that got another size. A zoom about that place, before the texts stand still,
    /// puts it nowhere yet.
    fn carry_out(&mut self, what: Move, em: f64, margin: f64) -> Result<(), Off> {
        self.turn_now(what, em, margin)?;
        self.looks_elsewhere();
        let about = matches!(what, Move::In | Move::Out | Move::Actual | Move::To(Aim::Zoom { center: None, .. }));
        if !about || (self.whole && self.fresh.is_none()) {
            self.framed = typing::caret_now(self);
            self.sized = false;
        }
        Ok(())
    }

    fn turn_now(&mut self, what: Move, em: f64, margin: f64) -> Result<(), Off> {
        match what {
            Move::In | Move::Out => self.zoom_by(what.factor().map_or(1.0, f64::from)),
            Move::Back => self.fit_glyph(true),
            Move::All => {
                if let [_, _, Some(eye)] = self.fits() {
                    self.frame(eye);
                }
            }
            Move::Actual => return self.zoom_to(1.0, em),
            Move::To(Aim::Zoom { zoom, center: None }) => return self.zoom_to(zoom, em),
            Move::To(Aim::Scroll { x: None, y: None, by: [x, y] }) => {
                let (mut eye, far) = (self.eye, crate::shell::view::MAX_SCROLL);
                eye.at = Point::new((eye.at.x - x / eye.zoom).clamp(-far, far), (eye.at.y - y / eye.zoom).clamp(-far, far));
                self.frame(eye);
            }
            Move::To(aim) => {
                let (line, letter) = self.held().ok_or(Off::NoLetter)?;
                // Counted from the baseline, the numbers of the letter need no height of the font.
                let mut view = self.eye.lend(line, letter, 0.0);
                let aim = self.in_letter(aim, Point::new(view.center.x, -view.center.y));
                crate::shell::view::turn(&mut view, aim, 0.0, margin);
                let mut eye = self.eye;
                eye.follow(&view, line, letter, 0.0);
                self.frame(eye);
            }
        }
        Ok(())
    }

    /// Zooms until a font unit of the held letter, else of the line one works in, takes `points`.
    fn zoom_to(&mut self, points: f64, em: f64) -> Result<(), Off> {
        let one = self.held().map(|(line, _)| line.scale).or_else(|| Some(f64::from(self.text()?.size) / em));
        let one = one.filter(|one| *one > 0.0).ok_or(Off::NoLetter)?;
        self.zoom_by(points / (one * self.eye.zoom));
        Ok(())
    }

    /// The hand or the zoom of today's canvas moved the view while it drew the held letter.
    fn moved(&mut self, change: &ViewChange) {
        if let ViewChange::Pan { dx, dy } = change {
            let by = vec2(*dx as f32, *dy as f32);
            if by.is_finite() {
                self.pull(by);
            }
            return;
        }
        let Some((line, letter)) = self.held() else { return };
        let mut view = self.eye.lend(line, letter, 0.0);
        apply::move_view(&mut view, change, 0.0);
        let mut eye = self.eye;
        eye.take_back(&view, line, letter, 0.0);
        self.eye = eye;
        self.looks_elsewhere();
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
        if by != Vec2::ZERO {
            self.looks_elsewhere();
        }
        let before = self.eye;
        self.eye.pull(by);
        self.stop_at_the_end(&before);
    }

    /// A view moved by hand goes no further than to where half of the paper is empty; what is smaller than that stays in view
    /// as a whole. A view that was further out already may stay there.
    pub fn stop_at_the_end(&mut self, before: &Eye) {
        let one = self.held().filter(|_| self.is_alone()).map(|(line, letter)| whole_glyph(line, letter));
        let lines = || self.laid.lines.iter().map(Line::area).reduce(|a, b| a.union(b));
        let Some(all) = one.or_else(lines).filter(Area::is_finite) else { return };
        let (desk, zoom, edge) = (self.desk(), self.eye.zoom, f64::from(self.edge) / self.eye.zoom);
        let first = self.laid.blocks.first().filter(|_| !self.is_alone());
        let top = first.map_or(all.y0, |block| self.top_of(block).min(all.y0));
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
        // The lines don't show.
        if self.is_alone() {
            return [glyph, None, None];
        }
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

    /// As [`Canvas::stay`] where letters are joined or taken apart: the place before the item `item` stays, because the held letter
    /// becomes another one of another width.
    fn stay_before(&mut self, (text, row): (TextId, usize), item: usize) {
        if self.is_kept() {
            return;
        }
        let on = On::Caret(item);
        self.still = self.room(text, row, on).map(|(line, x, _)| {
            let at = self.eye.to_screen(Point::new(line.left + x * line.scale, line.base));
            Still { text, row, on, part: 0.0, up: 0.0, at, eye: self.eye }
        });
    }

    /// Texts that were just opened get a view of their own, and a change that is not laid out yet goes on.
    fn is_kept(&self) -> bool {
        let goes_on = |still: Still| (still.eye.at, still.eye.zoom) == (self.eye.at, self.eye.zoom);
        self.is_apart() || self.fresh.is_some() || self.still.is_some_and(goes_on)
    }

    fn stay_at(&mut self, sized: bool) {
        if self.is_kept() {
            return;
        }
        self.still = None;
        let Some(text) = self.text().filter(|_| self.desk().is_positive()) else { return };
        let (id, caret) = (text.id, text.items.cursor());
        if sized && (self.mine.types() || self.mine.held().is_none()) {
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
        let hand = if self.mine.types() {
            Some((text.row_of(caret), On::Caret(caret)))
        } else {
            self.mine.held().map(|spot| (text.row_of(spot.item), On::Letter(spot)))
        };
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
    pub fn look(&mut self, id: TextId, look: texts::Look, cx: &mut PlaceCx<'_>) {
        self.stay();
        self.act(cx, EditAct::Look { text: id, look });
    }

    /// Shows a rule that is being made in a line of the offered text, or no longer. It ends with that text.
    pub fn show_trial(&mut self, trial: Option<texts::Trial>) {
        let same = match (&self.trial, &trial) {
            (Some(a), Some(b)) => a.same(b),
            (a, b) => a.is_none() && b.is_none(),
        };
        if !same {
            (self.trial, self.whole) = (trial, false);
        }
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
        // Texts that were just opened get a view of their own, and so does a letter that shows alone.
        if self.fresh.is_none() && !self.is_apart() {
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
        let Some(opened) = self.opened.take().filter(|_| !self.is_apart()) else { return };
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
        self.texts().strip().map(|offer| offer.text.id)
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
            let size = f64::from(self.texts().get(line.text)?.size);
            wide = wide.max(line.width * line.scale / size);
            high = high.max((line.bottom - line.top) / size);
        }
        if wide <= 0.0 || high <= 0.0 {
            return None;
        }
        let part = if self.texts().strip().is_some() { FILL_WITH_OFFER } else { FILL.1 };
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
        if moved || (fresh.size.is_some() && self.texts().made()) {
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
            self.act(cx, EditAct::Fit { from: now, to: size });
            self.lay(cx);
            fresh.size = Some(size);
            still = false;
        }
        let mut eye = self.home(true);
        if let Some((line, letter)) = self.held() {
            eye.show(letter_area(line, letter).inflate(AIR, AIR));
        }
        still &= (eye.at, eye.zoom) == (self.eye.at, self.eye.zoom);
        if self.before.is_some() {
            self.before = Some(self.home(false));
        }
        self.eye = eye;
        fresh.eye = Some(eye);
        if !still || !self.whole {
            self.fresh = Some(fresh);
        } else {
            // An offered text has a view of its own while it shows.
            let eye = self.before.unwrap_or(eye);
            self.fitted = Some(Fitted { size: fresh.size, eye, room: (self.desk().width(), window) });
        }
        !still
    }

    /// The paper is `paper` from now on, and what it shows stays where it is on the screen.
    fn stays_put(&mut self, paper: Rect) {
        let by = paper.min - self.eye.paper.min;
        if !self.eye.paper.is_positive() || !by.is_finite() {
            return;
        }
        let moved = |eye: Eye| Eye { at: eye.at + craft::behavior::kurbo::Vec2::new(f64::from(by.x), f64::from(by.y)) / eye.zoom, ..eye };
        if self.is_apart() {
            let lines = moved(self.lines_eye());
            self.keep_lines_eye(lines);
        }
        self.eye = moved(self.eye);
        self.part_view.shift(moved);
    }

    /// Begins to fit the texts anew when the paper has another width or the window another size than they were fitted to.
    /// The first thing the person does to the view, or to words nobody asked for, ends that. While an offered
    /// text shows, the view is that of this one, and the others wait.
    fn fit_again(&mut self, window: Vec2) {
        if self.fresh.is_some() || self.is_alone() || self.texts().strip().is_some() || !self.desk().is_positive() {
            return;
        }
        let Some(fitted) = self.fitted else { return };
        if (fitted.eye.at, fitted.eye.zoom) != (self.eye.at, self.eye.zoom) || (fitted.size.is_some() && self.texts().made()) {
            self.fitted = None;
        } else if fitted.room != (self.desk().width(), window) {
            self.fresh = Some(Fresh { size: fitted.size, eye: Some(fitted.eye) });
        }
    }

    /// Where the middle of a text's label stands on the screen when it has not left its place over the text.
    fn head_place(&self, block: &Block) -> f32 {
        self.eye.to_screen((0.0, self.top_of(block)).into()).y + HEAD_DOWN
    }

    /// Where the middle of a text's label stands on the screen, while it shows. That of the line in use stays under the
    /// ruler as long as the line shows.
    fn head_of(&self, block: &Block) -> Option<f32> {
        let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
        let desk = self.desk();
        let mut at = self.head_place(block);
        // The label of a line larger than the paper stays in sight.
        if self.in_use() == Some(block.text) {
            at = at.max(desk.top() + HEAD_DOWN).min(y(block.bottom) - HEAD_DOWN);
        }
        let shows = lay::HEAD * self.eye.zoom >= HEAD_FROM;
        (shows && at - HEAD_DOWN / 2.0 >= desk.top() && at < desk.bottom()).then_some(at)
    }

    /// A text of the size of the one worked in and at its place on every axis, or where something is opened.
    pub fn like(&self, items: Vec<Item>, cx: &PlaceCx<'_>) -> Text {
        let at = self.aim.as_ref().or_else(|| self.mine.stand()).cloned().unwrap_or_else(|| cx.stand());
        Text::new(items, at, self.text().map_or(FIRST, |text| text.size))
    }

    /// Puts a text under the others in the place of the one offered last, holds its letter and shows it. The person's texts
    /// stay as and where they are.
    pub fn offer(&mut self, offer: Offer, cx: &mut PlaceCx<'_>) {
        self.leave_part(cx);
        // The letter it is for comes with it, whatever form of that stands in it before it is shaped.
        let before = if self.strip_id().is_none() { Some(self.lines_eye()) } else { self.before };
        let opened = self.opened;
        self.act(cx, EditAct::Offer(offer));
        self.before = before;
        self.lay(cx);
        let strip = self.strip_id();
        if let Some(spot) = self.mine.held().filter(|spot| Some(spot.text) == strip) {
            self.hold(spot, cx);
        }
        self.opened = opened;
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

    /// Offers the letter `name` in every weight that has a drawing of it at the place one opens or stands at, each in a line of its
    /// own. The line of the weight there is held.
    fn offer_weights(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        let mut text = self.like(Vec::new(), cx);
        let view = cx.view_at(text.at());
        let doc = Rc::clone(&view.doc);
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
        let _ = text.replace(0..0, items);
        text.plain = true;
        let text = text.with_numbers(NUMBERS).with_own(drawn.iter().map(|(_, weight)| Own::new(Some(weight.stand()), None)));
        // A line break stands between two letters.
        let hold = drawn.iter().position(|(weight, _)| *weight == view.weight).unwrap_or(0) * 2;
        self.offer(Offer { by: "weights", name: doc.show(name), text, hold: Some(hold) }, cx);
    }

    /// The text just offered is for the letter `name`: it opens as itself, whatever the font's features make of it.
    pub fn want(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        self.act(cx, EditAct::ForLetter(Arc::clone(name)));
        self.insist(cx);
    }

    /// Once the text offered for a letter is shaped: where the font's features made something else of the letter, a form
    /// of it or its parts, the text shows its letters as they are. The letter asked for is the one that opens.
    fn insist(&mut self, cx: &mut PlaceCx<'_>) {
        let Some((id, name)) = self.mine.offered_for().filter(|_| self.whole) else { return };
        let plain = self.held().is_some_and(|(line, letter)| line.text == id && letter.name != *name);
        self.act(cx, EditAct::ForLetterShaped { plain });
        if let Some(spot) = self.mine.held().filter(|_| plain) {
            self.lay(cx);
            self.hold_as_laid(spot, cx);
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
        if self.strip_id().is_some() {
            self.act(cx, EditAct::Keep);
        }
    }

    /// The offered text goes, and the view back to where it was before. The letter from before is held again, unless one of the
    /// texts is held by now.
    pub fn close(&mut self, cx: &mut PlaceCx<'_>) {
        if self.strip_id().is_none() {
            return;
        }
        self.leave_part(cx);
        let before = self.before;
        self.act(cx, EditAct::Close);
        if let Some(eye) = before
            && !self.keep_lines_eye(eye)
        {
            self.frame(eye);
        }
        self.lay_and_agree(cx);
    }

    /// Puts `items` in the place of a range of a text and lays it out, so that the letters can be read at once. Changes that follow each
    /// other in one text are one step until [`Canvas::rest`]. `false`, with nothing changed, where the canvas is too full.
    pub fn write(&mut self, id: TextId, range: Range<usize>, items: Vec<Item>, cx: &mut PlaceCx<'_>) -> bool {
        self.writes(EditAct::Write { text: id, range, items }, cx)
    }

    /// [`Canvas::write`] as a step of its own, in which each line break among the items begins a line of its own. The one with the
    /// caret is in use then.
    fn write_lines(&mut self, id: TextId, range: Range<usize>, items: Vec<Item>, cx: &mut PlaceCx<'_>) -> bool {
        self.writes(EditAct::WriteLines { text: id, range, items }, cx)
    }

    fn writes(&mut self, act: EditAct, cx: &mut PlaceCx<'_>) -> bool {
        let before = self.texts().rewritten();
        self.act(cx, act);
        self.lay(cx);
        self.texts().rewritten() != before
    }

    /// Typing stopped: what comes next is a step of its own.
    pub fn rest(&mut self, cx: &mut PlaceCx<'_>) {
        self.act(cx, EditAct::Rest);
    }

    /// Puts the caret of a text and the other end of its selection.
    pub fn caret(&mut self, id: TextId, anchor: usize, cursor: usize, cx: &mut PlaceCx<'_>) {
        self.act(cx, EditAct::Caret { text: id, anchor, cursor });
    }

    /// Puts a text under all others and shows it. An offered one over it is the person's from then on. `None` when the canvas is full.
    pub fn add_text(&mut self, text: Text, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        let new = self.act_new(cx, EditAct::Add { text, at: None });
        self.lay(cx);
        if let Some(new) = new {
            self.reveal_text(new);
        }
        new
    }

    /// An empty text under all others, with the size, the place on the axes and the line spacing of the one worked in. An offered
    /// one over it is the person's from then on. `None` when the canvas is full.
    pub fn new_text(&mut self, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        let lead = self.text().map_or(1.0, |text| text.lead);
        let mut text = self.like(Vec::new(), cx);
        text.lead = lead;
        self.add_text(text, cx)
    }

    /// Brings a line into view as high as it is with its head. One higher than the paper comes from the ascender to the descender:
    /// at its upper edge there is nothing to see.
    fn reveal_text(&mut self, id: TextId) {
        let Some(block) = self.laid.blocks.iter().find(|block| block.text == id) else { return };
        let most = f64::from(self.desk().height()) / self.eye.zoom;
        let first = self.laid.lines.get(block.lines.start).filter(|line| line.text == id);
        let (mut from, mut to) = (self.top_of(block), block.bottom);
        if let Some(line) = first.filter(|_| to - from > most) {
            (from, to) = font_high(line);
        }
        self.reveal(Area::new(0.0, from, 0.0, to));
    }

    /// Whether something of a line is in sight, as high as the font.
    fn text_shows(&self, id: TextId) -> bool {
        let desk = self.desk();
        self.laid.lines.iter().filter(|line| line.text == id).any(|line| {
            let (area, (from, to)) = (line.area(), font_high(line));
            desk.intersects(self.on_screen(Area::new(area.x0, from, area.x1, to)))
        })
    }

    /// Takes a line out. The one that stands there then is in use.
    pub fn remove_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) {
        self.leave_part(cx);
        if self.strip_id() == Some(id) {
            self.close(cx);
            return;
        }
        self.act(cx, EditAct::Remove(id));
        self.lay(cx);
        if let Some(next) = self.in_use().filter(|next| !self.text_shows(*next)) {
            self.reveal_text(next);
        }
    }

    /// A copy of a line under it, in use. `None` when the canvas is full.
    pub fn double_text(&mut self, id: TextId, cx: &mut PlaceCx<'_>) -> Option<TextId> {
        self.leave_part(cx);
        let new = self.act_new(cx, EditAct::Twice(id))?;
        self.lay(cx);
        self.reveal_text(new);
        Some(new)
    }

    /// Moves a text `by` places down.
    pub fn shift_text(&mut self, id: TextId, by: isize, cx: &mut PlaceCx<'_>) {
        self.act(cx, EditAct::Shift { text: id, by });
        self.lay(cx);
    }

    /// Takes back or does again a step of the texts, when it is their turn and not the font's. The window is where the line in use
    /// then stands at once, for what else happens in this pass.
    pub fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        if !self.texts().is_next(redo, font_step(cx)) {
            return false;
        }
        if self.texts().measures(redo) {
            self.stay_sized();
        }
        let had = self.has_part();
        self.act(cx, EditAct::Step { redo, alone: self.is_alone() });
        if !cx.changing() {
            self.lay_and_agree(cx);
        }
        if had && !self.has_part() {
            // Another letter stands there now.
            self.keep_in_sight();
        }
        true
    }

    /// Lays the texts out when they or the font changed.
    fn lay(&mut self, cx: &mut PlaceCx<'_>) {
        let (font, includes) = (Arc::clone(&cx.view.doc.font), cx.view.doc.includes);
        let of = |f: &From| Arc::ptr_eq(&f.font, &font) && f.includes == includes && f.texts == self.texts().revision;
        let same = self.from.as_ref().is_some_and(of);
        if same && self.whole {
            return;
        }
        let (laid, whole) = time("text", || lay::lay(self.mine.texts(), self.trial.as_ref(), self.around.as_ref(), cx));
        // Letters between two drawings are made after the pass that asked for them, and a pass may lay the texts out again.
        let made = |line: &Line| line.letters.iter().all(|letter| letter.missing.is_some() || line.view.ready(&letter.name));
        self.whole = whole && laid.lines.iter().all(made);
        self.laid = Rc::new(laid);
        self.from = Some(From { font, includes, texts: self.texts().revision });
        self.settle_still();
    }

    /// Lays the texts out, and holds at once what came of the held letter.
    fn lay_and_agree(&mut self, cx: &mut PlaceCx<'_>) {
        self.lay(cx);
        if self.whole && !cx.changing() {
            self.agree(cx);
        }
    }

    /// Brings the window to the held letter, whatever changed it: undo, a feature that joins letters, a text that went. When the letter
    /// itself is gone, the nearest one of its text is held, or the first of all when the text is gone too. While one types, the caret
    /// may stand on an empty line, and nothing is held.
    fn agree(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(spot) = self.mine.held() else { return };
        if self.held().is_some() {
            let letter = self.letter_at(spot, &cx.view.doc.font);
            if letter.is_some() && self.mine.letter() != letter.as_ref() {
                self.hold_as_laid(spot, cx);
            }
            return;
        }
        let there = self.texts().get(spot.text).is_some();
        if self.mine.types() && there {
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
            self.hold_as_laid(next, cx);
        }
    }

    /// Brings the canvas in step with the font, once at the beginning of a pass, and the window with it.
    fn go_on(&mut self, cx: &mut PlaceCx<'_>) {
        self.lay(cx);
        self.insist(cx);
        self.find_behind(cx);
        self.go_with_linked(cx);
        // A change that is open must not end for this, and lines that are still being shaped have other letters for a pass.
        if self.whole && !cx.changing() {
            self.agree(cx);
        }
    }

    /// The band and the edge of the line in use, which one glyph alone goes without, and the height lines in the color `heights` where the text has them. `ground`:
    /// the color the person chose for the canvas. The alignment zones lie under the height lines, in the color `zones`.
    fn paint_ground(&self, painter: &Painter, look: &Look, heights: Option<Color32>, zones: Option<Color32>, ground: Option<Color32>) {
        let paper = self.eye.paper;
        if let Some(ground) = ground {
            painter.rect_filled(paper, 0.0, ground);
        }
        let y = |y: f64| self.eye.to_screen((0.0, y).into()).y;
        let used = self.in_use();
        let block = self.laid.blocks.iter().find(|b| Some(b.text) == used && !self.is_alone());
        if let Some(block) = block {
            let band = Rect::from_x_y_ranges(paper.x_range(), y(self.top_of(block))..=y(block.bottom));
            painter.rect_filled(band, 0.0, look.pane);
        }
        let seen = self.laid.seen(&self.eye);
        for (l, line) in self.laid.lines.iter().enumerate().skip(seen.start).take(seen.len()) {
            let shows = Some(line.text) == used && self.shows_line(l) && self.texts().get(line.text).is_some_and(|text| text.heights);
            if !shows {
                continue;
            }
            let stage = self.eye.stage(line, 0.0);
            if let Some(color) = zones {
                zones::paint(painter, paper.x_range(), &stage, &line.zones, color);
            }
            let Some(color) = heights else { continue };
            for height in line.heights.iter() {
                let (y, thick) = stage.height_line(*height, painter.pixels_per_point());
                painter.hline(paper.x_range(), y, Stroke::new(thick, color));
            }
        }
        // Over the height lines.
        if let Some(block) = block {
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
        let assets: Arc<dyn glyphcraft_engine::color::AssetStore> = OWN.run(|| cx.old_window().session.files_seen());
        let (left, right) = (self.eye.paper.left(), self.eye.paper.right());
        for line in laid.lines.get(laid.seen(&self.eye)).unwrap_or_default() {
            let Some(weight) = line.view.weight() else { continue };
            if self.texts().get(line.text).is_some_and(|text| text.black) {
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
    fn lend(&mut self, cx: &mut PlaceCx<'_>) {
        let app = cx.old_window();
        if let Some((line, letter)) = self.held()
            && let Some(glyph) = app.models.canvas.glyph.as_ref().filter(|glyph| glyph.name == **self.open_name().unwrap_or(&letter.name))
        {
            app.view.canvas = self.eye.lend(line, letter, glyph.ascender);
            self.place_view(cx);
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

    /// The letters that show, without the one today's canvas draws (`skip`). The one that has a glyph open inside shows without that
    /// ([`Canvas::paint_around`]). Those of the line in use lie on top.
    fn paint_letters(&self, painter: &Painter, look: &Look, ink: &Ink, skip: Option<Spot>) {
        self.paint_lines(painter, look, ink, skip, false);
        self.paint_lines(painter, look, ink, skip, true);
    }

    /// Those of the lines not in use, or of the one that is.
    fn paint_lines(&self, painter: &Painter, look: &Look, ink: &Ink, skip: Option<Spot>, used: bool) {
        let skip = skip.and_then(|spot| self.laid.find(spot));
        let held = self.mine.held().and_then(|spot| self.laid.find(spot));
        let seen = self.laid.seen(&self.eye);
        let on_top = self.in_use();
        let shape = self.shows_shape_alone();
        for (l, line) in self.laid.lines.iter().enumerate().skip(seen.start).take(seen.len()) {
            if (Some(line.text) == on_top) != used {
                continue;
            }
            let black = self.texts().get(line.text).is_some_and(|text| text.black);
            let colors = line.view.weight().filter(|_| !black).and_then(|weight| self.layers.color.letters(weight));
            for (i, letter) in line.letters.iter().enumerate() {
                if (self.is_alone() || shape) && held != Some((l, i)) {
                    continue;
                }
                let stage = self.eye.stage(line, letter.x);
                // A letter whose drawings don't match shows as the nearest master has it.
                let near = if matches!(letter.drawn.lacks, Some(Lacks::Blend(_))) { line.view.nearest(&letter.name) } else { None };
                if !shape && letter.missing.is_none() && letter.drawn.bounds.is_none() && !cell::stands(&line.view, &letter.name) {
                    self.paint_undrawn(painter, look, (line, letter), &stage, (held == Some((l, i)), near.is_some()));
                }
                if skip == Some((l, i)) || (held == Some((l, i)) && self.paint_around(painter, look, ink, (stage.point(0.0, letter.y), stage.scale)))
                {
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

/// How the canvas of an open font was left while another one shows. Its texts are in the state of the window.
struct Left {
    font: u64,
    /// The view of the lines.
    eye: Eye,
    /// As in [`Canvas`].
    before: Option<Eye>,
    /// The held letter where it showed alone, and the view of it.
    alone: Option<(alone::Alone, Eye)>,
    fitted: Option<Fitted>,
}

/// What the texts of a font that came and did not show yet were made of ([`Edit::texts_of`]), beside what the canvas itself noted.
struct MadeOf {
    doc: u64,
    font: Arc<Font>,
    /// The revision of the settings, which have the lists of words.
    settings: u64,
    languages: Option<Vec<String>>,
    /// Another place took that of Edit before they showed: the side may stand elsewhere when it comes back.
    left: bool,
}

impl MadeOf {
    fn is(&self, other: &MadeOf) -> bool {
        self.is_of(&other.font) && (self.settings, &self.languages) == (other.settings, &other.languages)
    }

    fn is_of(&self, font: &Arc<Font>) -> bool {
        !self.left && Arc::ptr_eq(&self.font, font)
    }
}

/// The room of a letter on the canvas: its advance, as high as its line.
fn letter_area(line: &Line, letter: &Letter) -> Area {
    let x = |x: f64| line.left + x * line.scale;
    Area::new(x(letter.x), line.top, x(letter.x + letter.drawn.width), line.bottom)
}

/// A glyph from the descender to the ascender of the font, and more where it is taller, deeper or wider than its room.
fn whole_glyph(line: &Line, letter: &Letter) -> Area {
    let (area, (from, to)) = (letter_area(line, letter), font_high(line));
    let room = Area::new(area.x0, from, area.x1, to).abs();
    drawn_area(line, letter).map_or(room, |drawn| room.union(drawn))
}

/// Where the outline of a letter lies; `None` where nothing is drawn.
fn drawn_area(line: &Line, letter: &Letter) -> Option<Area> {
    let x = |x: f64| line.left + (letter.x + x) * line.scale;
    let y = |y: f64| line.base - (letter.y + y) * line.scale;
    letter.drawn.bounds.map(|b| Area::new(x(b.x0), y(b.y1), x(b.x1), y(b.y0))).filter(Area::is_finite)
}

/// Where the ascender and the descender of a line stand on the canvas.
fn font_high(line: &Line) -> (f64, f64) {
    let y = |y: f64| line.base - y * line.scale;
    (y(line.view.level(metric::ASCENDER, 0.74)), y(line.view.level(metric::DESCENDER, -0.26)))
}

/// Where a line begins, at its upper edge.
fn start_of(line: &Line) -> Point {
    let area = line.area();
    Point::new(if line.to_left { area.x1 } else { area.x0 }, area.y0)
}

/// Lets go of what is selected inside the letter.
fn drop_inside(cx: &mut PlaceCx<'_>) {
    cx.old_window().edit_selected(|selected| {
        selected.image = false;
        selected.selection = Selection::new();
    });
}

/// The glyph `name` as an item of a text: typed where the font has a character for it, so that it joins its neighbours.
pub fn item(doc: &Doc, name: &Arc<str>) -> Item {
    let code = doc.order.entry(name).and_then(|e| e.code).and_then(char::from_u32);
    Item::Glyph { name: Arc::clone(name), typed: code.filter(|c| doc.letter(*c) == Some(name)) }
}

/// Where the drawing stands that something is to be opened at: a master, or the one that a further drawing of the letter belongs to.
fn place_of_layer(at: &Value, font: &Font) -> Option<Stand> {
    let layer = at.get("layer")?.as_str()?;
    if let Some(at) = Stand::at_master(font, layer) {
        return Some(at);
    }
    let glyph = font.glyph(at.get("glyph")?.as_str()?)?;
    Stand::at_master(font, &glyph.layers.iter().find(|own| own.id == layer)?.master)
}

/// The number of the font's newest undo step, 0 for none: where a step of the texts stands among the font's. A change that is
/// open counts with the number it will have: it ends before anything else is done.
fn font_step(cx: &PlaceCx<'_>) -> u64 {
    cx.app.session.active().map_or(0, |doc| cx.app.font_step(doc))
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
    /// Those of the fonts that came are in the state, and can be made anew until they show ([`Edit::begin`]).
    arrived: Vec<MadeOf>,
    left: Vec<Left>,
    /// Where the button went down and what was there, until it comes up or the change behind it is an undo step.
    pressed: Option<(Pos2, Option<Hit>)>,
    /// Empty between two passes.
    waits: Vec<Waits>,
    /// The panels were hidden in the last pass.
    bare: bool,
    /// A key of this pass changed the tool. What the keys after it write comes with them ([`Press::text`]), as
    /// [`Edit::write`] is over by then. On a slow computer several keys come in one pass.
    late: bool,
    checks: checks::Checks,
    lacks: lacks::Lacks,
    ligatures: ligature::Ligatures,
    /// What is missing of the held letter.
    missing: crate::places::shared::missing::Watch,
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
            arrived: Vec::new(),
            left: Vec::new(),
            pressed: None,
            waits: Vec::new(),
            bare: false,
            late: false,
            checks: checks::Checks::default(),
            lacks: lacks::Lacks::default(),
            ligatures: Default::default(),
            missing: Default::default(),
        }
    }
}

impl Edit {
    /// Hands the canvas to the tool that is on.
    fn tool<R>(&mut self, f: impl FnOnce(&mut dyn Tool, &mut Canvas) -> R) -> Option<R> {
        let tool = self.tools.get_mut(self.on)?;
        Some(f(tool.as_mut(), &mut self.canvas))
    }

    /// Whether the tool that is on works on what stands between the letters of a line.
    fn needs_lines(&self) -> bool {
        TOOLS.get(self.on).is_some_and(|tool| [typing::DEF.id, space::DEF.id, kern::DEF.id].contains(&tool.id))
    }

    /// Whether the tool that is on draws letters, whether or not one is open.
    fn draws_letters(&self) -> bool {
        TOOLS.get(self.on).is_some_and(|tool| tool.id == outline::DEF.id)
    }

    /// The letter `name` was pressed in the list of letters. A double click opens it large: its first press put it there.
    fn pick(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        if self.letters.twice && self.draws_letters() && self.canvas.held().is_some_and(|(_, letter)| letter.name == *name) {
            self.canvas.opened = Some(Opened::Large);
            self.canvas.opened_for = Some(Arc::clone(name));
            return;
        }
        self.tool(|tool, canvas| tool.pick(name, canvas, cx));
    }

    /// Brings the letter `name` for the tool that is on: in a line that has it where [`Canvas::aim`] says, else in one that is
    /// offered there. No line moves.
    fn bring_letter(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        let there = self.canvas.held().is_some_and(|(line, letter)| letter.name == *name && self.canvas.is_there(line));
        if there {
            self.canvas.leave_part(cx);
        } else {
            self.tool(|tool, canvas| tool.bring(name, canvas, cx));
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

    /// The pass is over for a place of a line that is dragged, here or in a screen that is linked beside. While such a screen has
    /// the keyboard, Escape does not come to [`Place::key`].
    fn drag_goes_on(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        if kit::gives_up(ui.ctx()) {
            self.canvas.give_up_drag(cx);
        }
        self.canvas.pass_over(ui.input(|i| i.pointer.any_down()), cx);
    }

    /// Chooses the tool behind a button. What is to wait for the texts to be shaped is set after this.
    fn choose(&mut self, button: &'static str, cx: &mut PlaceCx<'_>) {
        self.canvas.wait_no_more(cx);
        self.panels.batch.close_view();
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
        // Text, Spacing and Kerning work on the letter in the line, and so does Hint (`outline`). The hand moves the view alone.
        if TOOLS.get(at).is_some_and(|tool| tool.id != outline::DEF.id && tool.id != hand::DEF.id) {
            self.canvas.leave_part(cx);
        }
        self.on = at;
        // The frame of Crop Picture is drawn and held with the drawing tools.
        if !self.draws_letters() {
            self.canvas.end_crop(false, cx);
        }
        self.turn_to(button);
        self.tell_types(cx);
        if self.needs_lines() {
            self.canvas.among_lines();
        }
        self.tool(|tool, canvas| tool.take(button, canvas, cx));
    }

    /// Tells the state whether what one has in hand is the caret. Whether it is.
    fn tell_types(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let types = self.tool_on().is_some_and(|tool| tool.types());
        if self.canvas.mine.types() != types {
            self.canvas.act(cx, EditAct::Types(types));
        }
        types
    }

    /// Takes the Kerning tool for a pair that was chosen in the list of pairs. The tool that was on lets go of the canvas first,
    /// so the pair is held once more.
    fn hold_listed_pair(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(pair) = frame::bodies::kern(&mut self.tools).and_then(kern::Kern::wants_tool) else { return };
        if self.button == kern::DEF.id {
            return;
        }
        self.choose(kern::DEF.id, cx);
        if let Some(kern) = frame::bodies::kern(&mut self.tools) {
            kern.go_to(&pair, &mut self.canvas, cx);
        }
    }

    /// The texts of the font `doc` for the state of the window, where that has none of this side; made anew where anything they were
    /// made of is another by now, until they show.
    fn texts_of(&mut self, doc: &Rc<Doc>, with: &Reads<'_>) -> Option<FirstTexts> {
        let (font, languages) = (Arc::clone(&doc.font), with.languages.map(<[String]>::to_vec));
        let of = MadeOf { doc: doc.id, font, settings: with.settings.revision(), languages, left: false };
        let due = self.arrived.iter().find(|made| made.doc == doc.id).map_or(!with.has_texts, |made| !made.is(&of));
        if !due {
            return None;
        }
        self.arrived.retain(|made| made.doc != doc.id);
        self.arrived.push(of);
        Some(self.first_texts(doc, with))
    }

    /// The texts of the font `doc` that was opened: its own, else a word it has, never those of another font.
    fn first_texts(&mut self, doc: &Doc, with: &Reads<'_>) -> FirstTexts {
        let own = font_record::get(&doc.font, RECORD).map(|(_, value)| value);
        let read = own.as_ref().map(|own| texts::read_texts(own, &texts::reader(doc))).filter(|texts| !texts.is_empty());
        let is_readable = |texts: &Vec<Text>| {
            let mut ids = texts::Ids::default();
            let stack = Stack::opened(&mut With { ids: &mut ids, font: &doc.font, font_step: 0 }, texts, None, false);
            !(stack.is_given() && stack.foreign(&doc.font, is_drawn))
        };
        if let Some(texts) = read.filter(is_readable) {
            return FirstTexts { texts, own, given: false };
        }
        // Chosen for the font as it is now: nobody saw one that was chosen before.
        self.words.forget_first();
        let word = self.words.first_in(doc, with);
        FirstTexts { texts: vec![Text::new(doc.items(&word, MAX_TEXT), with.at.clone(), FIRST)], own, given: true }
    }

    /// Shows the texts of the font when it is another one than before: they take the place of the ones here and are laid out, and the
    /// tool takes hold of a letter. The view goes on where the font was left.
    fn begin(&mut self, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        if self.font == Some(doc.id) {
            return;
        }
        let open: Vec<u64> = cx.app.session.documents().iter().map(|doc| doc.id).collect();
        // What waits was made for the place and the letter this side had as the font came.
        if !self.arrived.iter().any(|made| made.doc == doc.id && made.is_of(&doc.font)) {
            let at = cx.stand();
            let has_texts = cx.app.view.state.doc(doc.id).is_some_and(|state| state.desk(cx.second).edit().is_some());
            let with = Reads { settings: cx.app.session.settings(), languages: cx.languages.now(), at: &at, has_texts };
            if let Some(texts) = self.texts_of(&doc, &with) {
                cx.app.act(&texts.of(doc.id, cx.second));
            }
        }
        self.arrived.retain(|made| made.doc != doc.id && open.contains(&made.doc));
        if let Some(before) = self.font {
            self.left.retain(|left| left.font != before && open.contains(&left.font));
            if open.contains(&before) {
                // The view that is kept is the one from before something was opened inside the letter.
                let held = self.canvas.stood();
                self.canvas.close_to(0, held);
                self.left.push(self.canvas.leave(before));
            }
        }
        self.font = Some(doc.id);
        // The other font may have a glyph of the same name, which stands nowhere.
        cx.old_window().view.placed = None;
        let left = self.left.iter().position(|left| left.font == doc.id).map(|at| self.left.remove(at));
        // The panel goes on; what stands behind changes with the font (`layers::behind`).
        let layers = std::mem::take(&mut self.canvas.layers);
        self.canvas = Canvas { eye: self.canvas.eye, layers, doc: Some(doc.id), ..Canvas::default() };
        self.canvas.see(&cx.app.view.state, cx.second);
        if self.canvas.has_part() {
            // The letter is edited again: how one looked at what was open in it is not kept.
            self.canvas.by_itself(cx, |canvas, cx| canvas.act(cx, EditAct::LeavePart));
        }
        if left.is_none() {
            // Words nobody asked for get the size that suits the paper.
            let size = self.canvas.texts().texts().next().map(|text| text.size).filter(|_| !self.canvas.texts().made());
            self.canvas.fresh = Some(Fresh { size, eye: None });
        }
        cx.stands(&self.canvas.mine);
        // The tool takes hold of its letter, and today's canvas its drawing tool. What waits is for after that, and where it is the
        // letter of the linked side, that side does not come here first.
        let aside = self.canvas.set_aside(cx);
        self.canvas.lay(cx);
        let laid = Rc::clone(&self.canvas.laid);
        let used = self.canvas.text().map(|text| text.id);
        let lines = || laid.lines.iter().filter(|line| Some(line.text) == used);
        let letter = self.canvas.mine.letter().cloned();
        let named = || lines().find_map(|line| line.spot(line.named(letter.as_deref()?)?));
        let held = self.canvas.mine.held().filter(|spot| laid.find(*spot).is_some());
        if let Some(spot) = held.or_else(named).or_else(|| lines().find_map(|line| line.spot(line.first()?))) {
            self.canvas.hold(spot, cx);
        }
        self.choose(self.button, cx);
        if let Some(left) = left {
            self.canvas.frame(left.eye);
            (self.canvas.before, self.canvas.fitted) = (left.before, left.fitted);
            // A tool that was chosen over the other font may need the lines.
            if let Some((alone, eye)) = left.alone.filter(|_| !self.needs_lines() && self.canvas.fresh.is_none()) {
                self.canvas.alone_again(alone, eye);
            }
        }
        self.canvas.wait_again(aside, cx);
    }

    /// Whether Escape leads back to the place one came from: with Select, and with the tool one was led to. From another
    /// tool it goes to Select first.
    fn leads_back(&self, cx: &PlaceCx<'_>) -> bool {
        cx.way_back().is_some() && (self.button == "select" || self.led_to == Some(self.button))
    }

    /// Holds the letter another place showed in a word: where a text has that word with the letter in that form, else in the
    /// word itself, which is offered. Waits until the texts are shaped, for the forms are not there before.
    fn arrive(&mut self, cx: &mut PlaceCx<'_>) {
        if !self.canvas.whole || !self.canvas.waits_for_word() {
            return;
        }
        let Some(Awaited::Word { glyph, word, item, features, at }) = self.canvas.take_wait(cx) else { return };
        let aim = std::mem::replace(&mut self.canvas.aim, at);
        let items = cx.view.doc.items(&word, MAX_TEXT);
        if item >= items.len() {
            // No letter stands there: then it is the letter alone.
            if !self.canvas.go(&glyph, cx) {
                self.canvas.offer_letter(&glyph, cx);
            }
        } else if !self.canvas.go_in_word(&glyph, &items, item, cx) {
            let mut text = self.canvas.like(items, cx);
            text.features = features;
            self.canvas.offer(Offer { by: "letter", name: cx.view.doc.show(&glyph), text, hold: Some(item) }, cx);
        }
        self.canvas.aim = aim;
    }

    /// The wheel, a pinch and a drag with Space or the middle button move and zoom the view, whatever tool is on. `true`
    /// while the pointer is the view's. While a tool draws, today's canvas does this ([`Eye::take_back`]).
    fn look_around(&mut self, ui: &Ui, paper: &Response, space: bool) -> bool {
        let over = paper.contains_pointer();
        let at = ui.input(|i| i.pointer.latest_pos()).filter(|_| over);
        if let (Some(at), Some(by)) = (at, pan::pinch(ui, paper.rect)) {
            self.canvas.looks_elsewhere();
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
        // A tap goes down and comes up in one pass.
        let tap = down && !any_down && paper.clicked();
        // In a slow pass the button comes up and goes down again, as in a double click. egui calls the paper not pressed then.
        let ended = paper.clicked() || paper.drag_stopped_by(PointerButton::Primary);
        let again = down && any_down && ended && paper.contains_pointer();
        if again && self.pressed.is_some() {
            self.go_on(ui, paper, at, cx);
        }
        if tap || again || (down && paper.is_pointer_button_down_on()) {
            let press = Pointer { phase: Phase::Press, at, from: at, mods, hit: self.canvas.hit(at) };
            let phase = if clicks::twice(paper) { Phase::Double } else { Phase::Click };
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
        self.go_on(ui, paper, at, cx);
    }

    /// What the pointer does after a press, or over the paper with no button down.
    fn go_on(&mut self, ui: &Ui, paper: &Response, at: Pos2, cx: &mut PlaceCx<'_>) {
        let (any_down, mods) = ui.input(|i| (i.pointer.any_down(), i.modifiers));
        let here = || self.canvas.hit(at);
        let (phase, from, hit) = if let Some((from, hit)) = self.pressed.clone() {
            let phase = if paper.drag_stopped_by(PointerButton::Primary) {
                Phase::Drop
            } else if paper.dragged_by(PointerButton::Primary) {
                Phase::Drag
            } else if clicks::twice(paper) {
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

    /// The button went down on the paper: what is still being shaped does not lead away from there.
    fn pressed_at(&mut self, pointer: &Pointer, cx: &mut PlaceCx<'_>) {
        self.canvas.wait_no_more(cx);
        self.canvas.turns.clear();
        self.pressed = Some((pointer.at, pointer.hit.clone()));
    }

    /// Tells the tool what the pointer did.
    fn tell(&mut self, ui: &Ui, pointer: Pointer, cx: &mut PlaceCx<'_>) {
        let Pointer { phase, at, .. } = pointer;
        match phase {
            Phase::Press => self.pressed_at(&pointer, cx),
            Phase::Drop | Phase::Click | Phase::Double => self.pressed = None,
            Phase::Hover | Phase::Drag => {}
        }
        // The label takes its own clicks and lies over the letters; a drag that begins on it is the tool's.
        if matches!(phase, Phase::Press | Phase::Click | Phase::Double)
            && self.canvas.is_covered(at)
            && (self.canvas.mine.types() || phase != Phase::Press)
        {
            return;
        }
        // A click beside the letters selects the line, one beside all lines deselects. A tool that types does it as the
        // button goes down.
        let hand = matches!(self.button, "hand" | "zoom");
        let types = self.tool_on().is_some_and(|tool| tool.types());
        if matches!(phase, Phase::Click | Phase::Double) && !types && !hand && self.canvas.is_beside(at) {
            if phase != Phase::Double || !self.canvas.close_part(cx) {
                self.canvas.click_beside(at, phase == Phase::Double, cx);
            }
            return;
        }
        self.tool(|tool, canvas| {
            ui.ctx().set_cursor_icon(tool.cursor(&pointer, canvas));
            tool.pointer(ui, &pointer, canvas, cx);
        });
        if matches!(phase, Phase::Click | Phase::Double) && self.canvas.held().is_some() {
            self.canvas.pick_again(cx);
        }
    }

    /// Hands what was written to a tool that types, up to the Escape that leaves it. Copy, Cut and Paste come as commands
    /// ([`Place::copy_text`]).
    fn write(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        for event in ui.input(|i| i.events.clone()) {
            match event {
                Event::Key { key: Key::Escape, pressed: true, .. } => return,
                Event::Text(text) => {
                    cx.uses_middle(ui.ctx());
                    self.canvas.turns.clear();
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
            let own = self.canvas.texts().get(line.text).is_some_and(Text::has_own_places);
            let Some(weight) = line.view.weight().filter(|_| own) else { continue };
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
                let end = self.canvas.texts().get(id).map_or(0, |text| text.items.len());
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

    /// [`Place::key`].
    fn takes_key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        // While the canvas has the keyboard these come to the frame by its tool.
        if self.canvas.crop().is_some() && press.mods == Modifiers::NONE && !press.repeat && matches!(press.key, Key::Enter | Key::Escape) {
            self.canvas.end_crop(press.key == Key::Enter, cx);
            return true;
        }
        if press.key == Key::Escape && self.canvas.give_up_drag(cx) {
            return true;
        }
        if self.panels.batch.covers() {
            if press.key == Key::Escape {
                self.panels.batch.leave(cx);
                return true;
            }
            // What has Cmd is a command, and `Place::covers` says which of them run.
            return !(press.mods.command || press.mods.ctrl);
        }
        if let Some(kern) = self.large_groups() {
            return kern.large_key(press, cx);
        }
        let chord = press.mods.command || press.mods.ctrl;
        if chord && press.key == Key::Z && self.canvas.undo(press.mods.shift, cx) {
            return true;
        }
        let guides = chord && !press.mods.shift && !press.mods.alt && press.key == Key::G;
        if guides && !press.repeat && !self.tool_on().is_some_and(|tool| tool.types()) && !ui.input(|i| i.pointer.any_down()) {
            return drawing::add_guide(ui, self.canvas.eye.paper, cx);
        }
        if self.panels.compare.key(press, cx) {
            return true;
        }
        let Edit { tools, canvas, .. } = self;
        if tools.iter_mut().any(|tool| tool.panel_key(ui, press, canvas, cx)) {
            self.hold_listed_pair(cx);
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
        if !types && !ui.input(|i| i.pointer.any_down()) {
            let selected = cx.old_window().view.selected();
            let free = selected.selection.is_empty() && !selected.image;
            if let Some(right) = self.canvas.step_key(press, free) {
                self.canvas.step_in_line(right, cx);
                cx.uses_middle(ui.ctx());
                return true;
            }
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
        let held = Arc::clone(&cx.glyph);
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
        let bare = cx.old_window().view.lent.bare;
        if std::mem::replace(&mut self.bare, bare) != bare {
            self.canvas.stays_put(ui.max_rect());
        }
        self.canvas.eye.paper = ui.max_rect();
        self.canvas.edge = if cx.old_window().view.display.rulers { rulers::band() } else { 0.0 };
        self.canvas.paper = Some(paper.id);
        // Type text from a menu or Search is this place's Text tool; today's canvas goes on selecting under it. As any tool it
        // closes what lies over the canvas.
        if cx.old_window().view.tool == TEXT_TOOL {
            cx.run(SELECT_TOOL, json!({ "tool": "select" }));
            let aside = self.canvas.set_aside(cx);
            self.choose("text", cx);
            self.canvas.wait_again(aside, cx);
        }
        // The frame of Crop Picture is drawn and held with the drawing tools.
        if self.canvas.crop().is_some() && !self.draws_letters() {
            self.choose("select", cx);
        }
        if self.batch_view(ui, cx) {
            self.canvas.end_crop(false, cx);
            self.drag_goes_on(ui, cx);
            return;
        }
        let Edit { tools, canvas, .. } = self;
        if let Some(kern) = frame::bodies::kern(tools).filter(|kern| kern.large()) {
            kern.large_view(ui, canvas, cx);
            canvas.end_crop(false, cx);
            self.drag_goes_on(ui, cx);
            return;
        }
        let types = self.tell_types(cx);
        if types {
            craft_ext::ui::runtime::keys::gate::writing(ui.ctx(), true);
        }
        // With a tool that draws, the press goes to the drawing and not to [`Edit::pressed_at`].
        if paper.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
            self.canvas.wait_no_more(cx);
            self.canvas.turns.clear();
        }
        let pass = passes(ui.ctx());
        self.canvas.undone_waits(pass);
        self.canvas.go_on(cx);
        self.arrive(cx);
        self.follow_ligature(pass, cx);
        self.settle_alternate(cx);
        if let Some(changed) = self.canvas.out_of_sight(cx) {
            // A word that was opened meanwhile still comes.
            let aside = self.canvas.set_aside(cx);
            // What is open alone closes, so that the letter that changed shows.
            if self.canvas.shows_shape_alone() {
                self.canvas.leave_part(cx);
            }
            cx.old_window().tools.go_to_changed();
            // A line that shows the drawing that changed is taken, else one that has the letter goes there, which is no step of its
            // own. Without either the letter comes in an offered line there.
            let to = changed.place(&cx.view.doc.font);
            let shows = self.canvas.go_where(&changed.name, |line| changed.is_in(&line.view), cx);
            let goes = !shows && to.is_some() && self.canvas.go_where(&changed.name, |_| true, cx);
            if let Some(to) = to.clone().filter(|_| goes) {
                cx.move_to(to);
            }
            if !shows && !goes {
                self.canvas.aim = to;
                self.tool(|tool, canvas| tool.bring(&changed.name, canvas, cx));
                self.canvas.aim = None;
            }
            self.canvas.wait_again(aside, cx);
            ui.ctx().request_repaint();
        }
        self.canvas.layers.pass(ui, cx);
        self.canvas.layers.color.pass(ui, cx);
        if self.canvas.settle_in(ui.ctx().content_rect().size(), cx) {
            ui.ctx().request_repaint();
        }
        if !self.canvas.waits_for_word() {
            let (draws, comes, eye) = (self.draws_letters(), self.canvas.opened.is_some(), self.canvas.eye);
            self.canvas.bring_whole(draws);
            // A view that stays has been come near already, and what it was before is kept.
            if comes && self.canvas.opened.is_none() && self.canvas.eye != eye {
                self.canvas.came_whole(cx);
            }
        }
        self.canvas.settle_alone(cx);
        self.open_wanted(cx);
        let margin = cx.old_window().models.canvas_tokens.fit_margin;
        self.canvas.turn_on(cx.view.em(), margin);
        if !ui.input(|i| i.pointer.any_down()) {
            self.canvas.follow_size();
        }
        self.tool(|tool, canvas| tool.pass(ui, canvas, cx));
        self.canvas.framed = None;
        if let Some((kern, canvas)) = self.at_caret() {
            kern.caret_pass(ui, canvas, cx);
        }
        self.canvas.sweep(cx);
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
        let looks = !draws && self.look_around(ui, paper, space);
        if !draws && !looks {
            self.point(ui, paper, cx);
        }
        if !looks {
            self.letters_menu(ui, paper, draws, cx);
        }
        self.offer_ligatures(ui, cx);
        self.canvas.follow_zoom();
        let look = Look::of(ui);
        let ink = cx.ink;
        let painter = ui.painter().clone();
        // While a glyph is open inside the held letter, that one shows under it.
        let open = self.canvas.held_spot().filter(|_| draws && !self.canvas.has_part());
        let app = cx.old_window();
        let settings = app.session.settings();
        let heights = app.view.display.metrics.then(|| canvas_tokens::metric_line(settings, look));
        let ground = canvas_tokens::chosen(settings, "canvas", look.dark);
        // Between the letters one judges the white, so the tools that set it go without zones.
        let spacing = self.needs_lines();
        let zones = (app.view.display.alignment_zones && !space && !spacing).then(|| canvas_tokens::metric_line(settings, look));
        time("colors", || {
            self.canvas.find_colors(look, cx);
            self.canvas.find_around(draws, cx);
        });
        let first = painter.add(Shape::Noop);
        self.canvas.paint_ground(&painter, look, heights, zones, ground);
        if let Some(tool) = self.tools.get(self.on).filter(|_| !space) {
            tool.under(&painter, look, &self.canvas);
            tool.behind(&painter, look, ink, &self.canvas);
        }
        self.panels.compare.behind(ui, &painter, &self.canvas, cx);
        self.canvas.find_signs(cx);
        time("letters", || self.canvas.paint_letters(&painter, look, ink, open));
        self.canvas.painted = Some((painter.layer_id(), first.0..painter.add(Shape::Noop).0));
        // Where both sides show this place, the place of what is open is the one of the side in use, which drew first or draws next.
        let placed = (!cx.active && cx.other == Some(cx.place)).then(|| cx.old_window().view.placed.clone());
        if !space || draws {
            self.tool(|tool, canvas| tool.over(ui, canvas, cx));
        }
        // A frame of Crop Picture that this pass did not draw is gone: no key is for what is out of sight.
        if !std::mem::take(&mut self.canvas.crop_drawn) {
            self.canvas.end_crop(false, cx);
        }
        if !space {
            if let Some((kern, canvas)) = self.at_caret() {
                kern.caret_value(ui, canvas);
            }
            if !self.canvas.is_alone() && !self.canvas.shows_shape_alone() {
                self.lacks.signs(ui, &self.canvas, cx);
            }
        }
        self.lacks.pass(ui, cx);
        if !draws {
            self.canvas.lend(cx);
            if self.canvas.edge > 0.0 {
                self.rulers(ui);
            }
        }
        if let Some(placed) = placed {
            cx.old_window().view.placed = placed;
        }
        self.find_part_bar(ui, space, cx);
        if self.canvas.is_alone() {
            kit::way::as_it_is(|| self.glyphs_in_line(ui, cx));
        } else {
            self.weights_of_lines(ui);
            // They lie on the paper, over the lines they are about.
            kit::way::as_it_is(|| self.labels(ui, cx));
        }
        self.checks.arrive(ui.ctx(), draws, cx);
        self.panels.compare.over(ui, &self.canvas, cx);
        self.missing_row(ui, space, cx);
        self.part_bar(ui, cx);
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
        if !waited.is_empty() {
            ui.ctx().request_repaint();
        }
        for what in waited {
            match what {
                Waits::Pointer(pointer) => self.tell(ui, pointer, cx),
                Waits::Line(id) => {
                    self.canvas.adopt(id, cx);
                }
            }
        }
        self.drag_goes_on(ui, cx);
    }

    fn held_tool(&self) -> &'static str {
        self.button
    }

    fn one_glyph(&self) -> Option<bool> {
        (!self.covers()).then(|| self.canvas.is_alone())
    }

    fn show_one_glyph(&mut self, on: bool, cx: &mut PlaceCx<'_>) -> Result<(), &'static str> {
        self.begin(cx);
        // The view of one glyph and that of the lines are kept as they were before anything was opened inside a letter.
        if on != self.canvas.is_alone() {
            while self.canvas.close_part(cx) {}
        }
        if !on {
            self.canvas.among_lines();
            return Ok(());
        }
        // A line without a glyph changes nothing, the tool neither.
        if !self.canvas.can_go_alone() {
            return Err("the line in use has no glyph");
        }
        if self.needs_lines() {
            self.choose("select", cx);
        }
        if self.canvas.go_alone(cx) { Ok(()) } else { Err("the line in use has no glyph") }
    }

    fn has_in_line(&self, next: bool) -> bool {
        // With Text the caret is what goes along the line.
        !self.tool_on().is_some_and(|tool| tool.types())
            && self.canvas.held().is_some_and(|(line, _)| self.canvas.beside_held(next != line.to_left).is_some())
    }

    fn step_in_line(&mut self, next: bool, cx: &mut PlaceCx<'_>) -> bool {
        self.begin(cx);
        if self.tool_on().is_some_and(|tool| tool.types()) {
            return false;
        }
        let to_left = self.canvas.held().is_some_and(|(line, _)| line.to_left);
        self.canvas.step_in_line(next != to_left, cx)
    }

    fn bring_behind(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) -> bool {
        self.begin(cx);
        self.canvas.bring_behind(name, cx)
    }

    fn see(&mut self, state: &State, second: bool) {
        let waited = self.canvas.mine.waits().is_some();
        self.canvas.see(state, second);
        if waited && self.canvas.mine.waits().is_none() {
            // The letter that waited is gone from the font, and with it what a command wanted of its view.
            self.canvas.turns.retain(|what| !what.names_place());
        }
    }

    fn lead(&mut self, wish: Wish, cx: &mut PlaceCx<'_>) {
        self.begin(cx);
        self.canvas.lay(cx);
        match wish {
            Wish::Move { line, to, drag, visit } => {
                if let Some(line) = line.or_else(|| self.canvas.line_in_use()) {
                    self.canvas.move_to(line, to, drag, Some(visit), cx);
                }
            }
            Wish::Bring { name, at } => {
                self.canvas.wait_no_more(cx);
                self.canvas.aim = Some(at.unwrap_or_else(|| cx.stand()));
                if self.canvas.held().is_some_and(|(line, letter)| letter.name == name && self.canvas.is_there(line)) {
                    self.canvas.leave_part(cx);
                    self.canvas.aim = None;
                    return;
                }
                self.canvas.turns.clear();
                self.bring_letter(&name, cx);
                self.canvas.aim = None;
                if self.draws_letters() {
                    self.canvas.opened = self.canvas.opened.or(Some(Opened::Large));
                    self.canvas.opened_for = Some(name);
                }
            }
            Wish::Part(wanted) => self.open_part(wanted, cx),
            Wish::Leave => self.canvas.leave_part(cx),
        }
    }

    fn go_with_linked(&mut self, cx: &mut PlaceCx<'_>) {
        self.begin(cx);
        self.canvas.lay(cx);
        self.canvas.go_with_linked(cx);
    }

    fn carry(&mut self, change: &FontChange) {
        if self.font == Some(change.document) {
            if let Some(names) = Names::of(change).filter(|names| !names.same_glyphs()) {
                self.canvas.rename(&names);
            }
            if let Some(undone) = &mut self.canvas.undone {
                undone.rename(&change.renames);
            }
            self.canvas.layers.carry(change);
            self.panels.palettes.carry(change);
            self.panels.properties.carry(change);
        }
    }

    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        self.tool_on().and_then(|tool| tool.weight_letters(&self.canvas)).unwrap_or_else(|| vec![Arc::clone(&cx.glyph)])
    }

    fn drawn_at(&self, cx: &mut PlaceCx<'_>) -> Option<Vec<f64>> {
        self.canvas.held()?;
        self.tool_on().filter(|tool| tool.draws())?;
        layers::place_shown(cx)
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let took = self.takes_key(ui, press, cx);
        if took {
            self.canvas.turns.clear();
        }
        took
    }

    /// For the caret. What came in the main window while the canvas had the keyboard is written already ([`Edit::write`]).
    fn typed(&mut self, ui: &Ui, text: &str, handed: bool, cx: &mut PlaceCx<'_>) -> bool {
        if !(self.late || handed) || self.large_groups().is_some() || !self.takes_text() {
            return false;
        }
        cx.uses_middle(ui.ctx());
        self.canvas.turns.clear();
        self.tool(|tool, canvas| tool.typed(text, canvas, cx));
        true
    }

    fn claims(&self) -> &'static [Chord] {
        if self.panels.batch.covers() {
            return &[];
        }
        // Nothing is held while a line is selected as a whole, so the tool has no use for its own.
        if self.canvas.whole_line().is_some() && self.tool_on().is_some_and(|tool| !tool.types()) {
            return LINE_KEYS;
        }
        self.tool_on().map(|tool| tool.claims()).unwrap_or_default()
    }

    fn let_go(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        // Escape comes here from the canvas, which hears it first, and from [`Place::key`].
        if self.panels.batch.covers() {
            self.panels.batch.leave(cx);
            return true;
        }
        if let Some(kern) = self.large_groups() {
            kern.leave_large(cx);
            return true;
        }
        // What is open inside the letter closes, and one glyph alone leads back to the lines, before Escape leads anywhere else.
        if !self.canvas.has_part() && !self.canvas.is_alone() && self.leads_back(cx) {
            return false;
        }
        // Also where the canvas selects with the tool, as with Lasso, or shows no letter to draw.
        if self.button != "select" {
            self.late = true;
            self.choose("select", cx);
            return true;
        }
        let app = cx.old_window();
        if !app.view.selected().selection.is_empty() {
            app.select(Selection::new());
        } else if !self.canvas.close_part(cx) {
            if self.canvas.is_alone() && cx.old_window().view.selected().image {
                drop_inside(cx);
            } else if self.canvas.is_alone() {
                self.canvas.among_lines();
            } else {
                self.canvas.let_go(cx);
            }
        }
        true
    }

    fn close_page(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        if self.panels.batch.covers() {
            self.panels.batch.leave(cx);
            return true;
        }
        if let Some(kern) = self.large_groups() {
            kern.close_large();
            return true;
        }
        self.tool(|tool, _| tool.close_page()).unwrap_or(false)
    }

    fn covers(&self) -> bool {
        self.panels.batch.covers()
    }

    fn takes_text(&self) -> bool {
        !self.panels.batch.covers() && self.tool_on().is_some_and(|tool| tool.types())
    }

    fn copy_text(&mut self, takes: bool, cx: &mut PlaceCx<'_>) -> Option<Option<String>> {
        if !self.takes_text() {
            return None;
        }
        self.tool(|tool, canvas| tool.copy(takes, canvas, cx))
    }

    fn edit_held(&mut self, id: &str, cx: &mut PlaceCx<'_>) -> bool {
        self.tool(|tool, canvas| tool.edit_held(id, canvas, cx)).unwrap_or(false)
    }

    fn paste_text(&mut self, text: &str, cx: &mut PlaceCx<'_>) {
        if self.takes_text() {
            self.tool(|tool, canvas| tool.typed(text, canvas, cx));
        }
    }

    fn select_all(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        if self.panels.batch.covers() {
            self.panels.batch.batch.turned.clear();
            return true;
        }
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
        // What is asked for shows on the canvas.
        self.panels.batch.close_view();
        if let Some(which) = at.get("ligature").and_then(Value::as_str) {
            self.begin(cx);
            self.canvas.lay(cx);
            return self.make_ligature(which, cx);
        }
        if let Some(copies) = at.get("alternates") {
            return self.alternates_made(copies, cx);
        }
        let asked = cx.take_asked();
        let to = place_of_layer(at, &cx.view.doc.font).or(asked);
        self.begin(cx);
        self.canvas.lay(cx);
        self.canvas.wait_no_more(cx);
        self.canvas.turns.clear();
        self.led_to = at.get("tool").and_then(Value::as_str).and_then(tool::button).map(|(_, button)| button.id);
        if let Some(button) = self.led_to {
            self.choose(button, cx);
        }
        let called = at.get("glyph").is_some();
        let new_line = at.get("line").and_then(Value::as_str) == Some(NEW_LINE);
        let weights = at.get("weights").and_then(Value::as_bool) == Some(true);
        let several = ["pair", "glyphs"].iter().any(|key| at.get(*key).is_some_and(Value::is_array));
        if new_line || weights || several {
            self.canvas.among_lines();
        }
        let asked = at.get("glyph").and_then(Value::as_str).map(Arc::<str>::from);
        let asked = asked.filter(|name| cx.view.doc.font.glyph(name).is_some());
        let named = asked.clone().filter(|_| new_line);
        if called {
            let fits = at.get("fit").and_then(Value::as_bool) != Some(false);
            self.canvas.opened = Some(if fits { Opened::Large } else { Opened::Whole });
            self.canvas.opened_for = asked.clone();
        }
        // What is named opens at the place that was asked for, else where one stands, and no line moves for it. A place that is
        // named alone is one for the line in use.
        let opens = called || new_line || weights || several;
        self.canvas.aim = opens.then(|| to.clone().unwrap_or_else(|| cx.stand()));
        if let Some(name) = named.as_ref() {
            if !self.draws_letters() {
                self.choose("select", cx);
            }
            self.canvas.deselect(cx);
            if !self.canvas.begin_with(name, cx) {
                self.canvas.offer_letter(name, cx);
            }
        } else if let Some(word) = asked.as_ref().and_then(|name| word_at(at, name, self.canvas.aim.clone())) {
            // The word is offered with it: brought before, the letter would be held already and the word left out.
            self.canvas.act(cx, EditAct::Wait(word));
        } else if weights {
            let name = asked.clone().unwrap_or_else(|| Arc::clone(&cx.glyph));
            self.canvas.offer_weights(&name, cx);
            self.canvas.opened = self.canvas.opened.map(|_| Opened::Whole);
        } else if self.canvas.offer_letters(at, cx) {
            self.canvas.opened = self.canvas.opened.map(|_| Opened::Whole);
        } else if let Some(name) = &asked {
            self.bring_letter(name, cx);
        }
        if let Some((line, to)) = self.canvas.line_in_use().zip(to.filter(|_| !opens)) {
            self.canvas.move_to(line, to, false, None, cx);
        }
        self.arrive(cx);
        // The tool may hold something of its own, and still the word comes that waits for the texts to be shaped.
        self.tool(|tool, canvas| canvas.by_itself(cx, |canvas, cx| tool.open(at, canvas, cx)));
        if let Some(lead) = at.get("color").and_then(Value::as_str).and_then(color::Lead::of) {
            self.canvas.layers.color.lead_to(lead);
        }
        if let Some(rows) = layers::Lead::read(at, asked.as_ref().unwrap_or(&cx.glyph)) {
            self.canvas.layers.lead_to(rows);
        }
        if let Some(what) = at.get("checks").and_then(Value::as_str) {
            self.checks.turn_to(what, cx);
        }
        match at.get("transform").and_then(Value::as_str) {
            Some("panel") => self.panels.transform.begin_at_front(),
            Some("batch") => self.panels.batch.offer_transform(),
            _ => {}
        }
        if at.get("batch").and_then(Value::as_bool) == Some(true) {
            let held = Arc::clone(asked.as_ref().unwrap_or(&cx.glyph));
            self.panels.batch.come(at.get("step"), &held, cx);
        }
        if new_line && named.is_none() {
            self.start_line(cx);
        }
        self.canvas.aim = None;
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

    fn view(&mut self, what: Move, cx: &mut PlaceCx<'_>) -> Result<(), Off> {
        if self.panels.batch.covers() {
            if matches!(what, Move::To(_)) {
                return Err(Off::Covered);
            }
            self.panels.batch.zoom(what.factor());
            return Ok(());
        }
        if let Some(kern) = self.large_groups() {
            if matches!(what, Move::To(_)) {
                return Err(Off::Covered);
            }
            kern.zoom_large(what.factor());
            return Ok(());
        }
        // The font may have come to the front since the last pass.
        self.begin(cx);
        let (em, margin) = (cx.view.em(), cx.old_window().models.canvas_tokens.fit_margin);
        self.canvas.turn(what, em, margin)
    }

    fn view_moved(&mut self, change: &ViewChange) {
        self.canvas.moved(change);
    }

    fn peek(&mut self, peek: layers::Peek) {
        self.canvas.layers.want(peek);
    }

    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        // Under the view of Batch Edit nobody sees the step of a text: the font's comes first there.
        let own = !self.panels.batch.covers() && self.canvas.undo(redo, cx);
        if !own {
            self.canvas.undoing(cx);
        }
        own
    }

    /// Today's panels and menus act on the letter the drawing tools point the old window at.
    fn follows_canvas(&self) -> bool {
        self.draws_letters()
    }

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

    fn another_font(&mut self) {
        self.panels.properties.another_font();
        self.panels.palettes = Default::default();
        self.panels.history.another_font();
        self.text_panel.another_font();
        self.lacks.another_font();
        self.tools.iter_mut().for_each(|tool| tool.another_font());
    }

    fn hidden(&mut self) {
        self.arrived.iter_mut().for_each(|made| made.left = true);
        self.checks.stop();
        self.panels.batch.hidden();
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
        if tag == ligature::TAG {
            return self.ligature_answer(out, cx);
        }
        if tag == ligature::MOVED {
            return self.ligature_moved(out, cx);
        }
        if tag == lacks::TAG {
            self.lacks.answer(out, cx);
            return;
        }
        if tag == panels::batch::ADDED {
            return self.panels.batch.added(out, cx);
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

    fn read(&mut self, doc: &Rc<Doc>, with: &Reads<'_>) -> Option<FirstTexts> {
        if self.font == Some(doc.id) { None } else { self.texts_of(doc, with) }
    }

    fn stays(&self) -> bool {
        self.font.is_some()
    }

    /// The texts are given only once they are somebody's.
    fn work(&self) -> Vec<(&'static str, Value)> {
        let mut work: Vec<(&'static str, Value)> = self.tools.iter().flat_map(|tool| tool.work()).collect();
        if let Some(font) = self.canvas.font().filter(|_| self.canvas.text().is_some() && self.canvas.texts().made()) {
            work.push(("edit.texts", self.canvas.texts().kept(font)));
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
            panels::batch::WORK => self.panels.batch.take_kept(value),
            panels::compare::WORK => self.panels.compare.take_work(value),
            _ => self.tools.iter_mut().for_each(|tool| tool.take_work(part, value)),
        }
    }

    fn notes(&mut self, doc: &DocState) -> Vec<(&'static str, Value)> {
        self.tools.iter_mut().flat_map(|tool| tool.notes(doc)).collect()
    }
}

/// Why something failed, in the language of the window: `why` is the English of the command or of the file.
pub(crate) fn refused(cx: &mut PlaceCx<'_>, why: &str) -> String {
    let font = Arc::clone(&cx.view.doc.font);
    let tongue = Arc::clone(&cx.old_window().tongue);
    plain_text::refusal(&tongue, why, Some(&font))
}

#[cfg(test)]
mod alone_tests;
#[cfg(test)]
mod alternate_tests;
#[cfg(test)]
mod axes_tests;
#[cfg(test)]
mod between_tests;
#[cfg(test)]
mod ligature_tests;
#[cfg(test)]
mod part_shape_tests;
#[cfg(test)]
mod part_tests;
#[cfg(test)]
mod place_tests;
#[cfg(test)]
mod press_tests;
#[cfg(test)]
mod tests;
