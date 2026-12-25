//! Masters: the masters, styles and axes of the font as lists, their map, and a text in every one of them. Properties, at
//! the right, has the values of the row that is selected. One glyph beside itself in every weight and a word in every
//! weight are two more views. Under Properties stand the glyphs that are not compatible in all masters, with what repairs
//! them.
//!
//! | Module | Holds |
//! |---|---|
//! | [`lists`] | the left pane: the three lists, with what adds, orders and deletes their rows |
//! | [`screen`] | the middle: map, sample, and the text in every master or style |
//! | [`map`] | two axes with the masters and styles, and the place one looks at |
//! | [`letter`] | the view of one glyph: a column per drawing with its points and numbers |
//! | [`word`] | the view of a word: a row per weight |
//! | [`columns`] | which columns there are, and where each letter comes from |
//! | [`family`] | which styles there are, and the commands on them |
//! | [`add`], [`styles`] | adding a weight |
//! | [`between`] | any place between the drawings: the slider, and making the place a style |
//! | [`pane`] | what the right pane has in the two views |
//! | [`compat`] | the compatibility of the masters at the bottom of the right pane, with the repairs |
//! | [`faults`] | the letters that do not blend and those that may turn between the drawings, with what puts them right |
//! | [`again`] | beginning a drawing again from the other weights |
//! | [`edit`] | the commands that change a letter in one weight or in every weight |
//! | [`axis`] | places on the axis of the row of weights |
//! | [`pick`] | what is selected: the master, the style or the drawing that all of this shows and acts on |
//! | [`selected`] | the drawing that is selected in the views of a glyph and of a word |
//! | [`stem`] | how thick a letter is |
//! | [`steps`] | styles placed by the thickness of the held letter |
//! | [`names`] | the usual names of weights |
//! | [`values`] | the dialog that gives a master the values of another one |

pub mod add;
pub mod again;
mod aim;
pub mod axis;
pub mod between;
pub mod columns;
pub mod compat;
pub mod edit;
pub mod ends;
pub mod family;
pub mod faults;
pub mod letter;
pub mod lists;
pub mod map;
pub mod names;
pub mod pane;
mod pick;
pub mod screen;
mod selected;
pub mod stem;
pub mod steps;
pub mod styles;
pub mod values;
pub mod word;

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Key, Response, Ui, vec2};
use glyphcraft_engine::font_changes::FontChange;
use glyphcraft_model::{Font, Glyph, axes};
use serde_json::{Value, json};

use self::again::{AGAIN, Again};
use self::columns::Column;
use self::family::Kept;
use self::faults::Faults;
use self::lists::{Lists, Pick, Tab};
use self::map::Map;
use self::pick::Chosen;
use self::stem::Stems;
use self::steps::Proposal;
use self::styles::ADDED;
use super::edit::space::links::Links;
use super::follow::{Made, Then};
use super::kit::{self, panel};
use super::properties::{Of, Properties};
use super::shared::letters::Letters;
use super::shared::line::Side;
use super::shared::pan::{self, Move, Off, Pan, Sizes};
use super::shared::stand::Stand;
use super::shared::weights::{APART, Weight};
use super::shared::words::{Words, typed};
use super::tokens::{gap, size};
use super::{Parts, Place, PlaceCx, PlaceDef, Press, used};
use crate::app::font_view::listed;

craft::ui::words! {
    /// The words of Weights.
    pub struct WeightsWords {
        /// The place's name in the bar.
        title: "glyphcraftWeights.title" = "Masters";
        letter: "glyphcraftWeights.letter" = "One glyph";
        word: "glyphcraftWeights.word" = "A word";
        text: "glyphcraftWeights.text" = "Word";
        drawings: "glyphcraftWeights.drawings" = "Masters only";
        drawings_tip: "glyphcraftWeights.drawingsTip" = "The masters and the current position";
        every: "glyphcraftWeights.every" = "All instances";
        every_weight_tip: "glyphcraftWeights.allTip" = "The calculated instances too";
        between: "glyphcraftWeights.between" = "Any position";
        between_tip: "glyphcraftWeights.betweenTip" = "A position between the masters, also between two instances";
        place: "glyphcraftWeights.place" = "Position between the masters";
        place_number: "glyphcraftWeights.placeNumber" = "Position on the axis";
        make_style: "glyphcraftWeights.makeStyle" = "Make Instance";
        only: "glyphcraftWeights.only" = "only this glyph";
        calculated: "glyphcraftWeights.calculated" = "calculated";
        drawn: "glyphcraftWeights.drawn" = "drawn";
        draw_here: "glyphcraftWeights.drawHere" = "Draw Here";
        stem: "glyphcraftWeights.stem" = "Stem";
        left: "glyphcraftWeights.left" = "Left";
        width: "glyphcraftWeights.width" = "Width";
        /// One of the four numbers above or below, and the weight it is of: `Width Bold`.
        number_of: template "glyphcraftWeights.numberOf" = "{number} {weight}";
        right: "glyphcraftWeights.right" = "Right";
        no_number: "glyphcraftWeights.noNumber" = "Type a number";
        no_letters: "glyphcraftWeights.noLetters" = "No glyphs yet";
        /// The undo step of a change to one letter.
        change_of: "glyphcraftWeights.changeOf" = "Masters of {letter}";
        goes_to: "glyphcraftWeights.goesTo" = "Changes apply to";
        this_weight: "glyphcraftWeights.thisWeight" = "This master";
        every_weight: "glyphcraftWeights.everyWeight" = "All masters";
        every_tip: "glyphcraftWeights.everyTip" = "All masters change by the same amount";
        this_letter: "glyphcraftWeights.thisLetter" = "This glyph";
        draw_only: "glyphcraftWeights.drawOnly" = "Draw only this glyph in {weight}";
        calculate: "glyphcraftWeights.calculate" = "Calculate Again in {weight}";
        same_width: "glyphcraftWeights.sameWidth" = "Same width as in {weight}";
        same_already: "glyphcraftWeights.sameAlready" = "Same width in every master already";
        thickness: "glyphcraftWeights.thickness" = "Thickness";
        fault: "glyphcraftWeights.fault" = "Doesn’t match";
        /// Instead of a weight's name, for a drawing of one letter between the weights.
        single: "glyphcraftWeights.single" = "Intermediate layer";
        fault_points: "glyphcraftWeights.faultPoints" = "{weight} has other nodes than {other}.";
        fault_undrawn: "glyphcraftWeights.faultUndrawn" = "{weight} is not drawn yet.";
        fault_shapes: "glyphcraftWeights.faultShapes" = "Shapes in {weight}: {count}, in {other}: {others}.";
        fault_parts: "glyphcraftWeights.faultParts" = "{weight} is not built of the same components as {other}.";
        fault_order: "glyphcraftWeights.faultOrder" = "The shapes of {weight} stand in another order than in {other}.";
        fault_start: "glyphcraftWeights.faultStart" = "An outline of {weight} begins at another node than in {other}.";
        fault_reverse: "glyphcraftWeights.faultReverse" = "An outline of {weight} runs the other way than in {other}.";
        fault_anchor: "glyphcraftWeights.faultAnchor" = "Not every master has the anchor {anchor}.";
        fault_anchors: "glyphcraftWeights.faultAnchors" = "{weight} has other anchors than {other}.";
        fault_kink: "glyphcraftWeights.faultKink" = "A node is smooth in {weight} and in {other}, and has a kink of {angle}° between them.";
        /// The drawings blend, and one of them has a flaw that the others do not have.
        fault_crosses: "glyphcraftWeights.faultCrosses" = "A path crosses itself in {weight}, and not in {other}.";
        fault_closed: "glyphcraftWeights.faultClosed" = "A path in {weight} is nearly collapsed.";
        fault_handle: "glyphcraftWeights.faultHandle" = "A handle points back into its curve in {weight}, and not in {other}.";
        /// Why the drawings don't match, or a flaw of one, and the styles that come out distorted by it.
        and_distorts: template "glyphcraftWeights.andDistorts" = "{why}. {styles}";
        smooth: "glyphcraftWeights.smooth" = "Smooth Node between Masters";
        repair_order: "glyphcraftWeights.repairOrder" = "Fix Order";
        repair_again: "glyphcraftWeights.repairAgain" = "Redraw from Other Masters";
        /// The same for several selected glyphs, which opens Batch Edit.
        repair_several: "glyphcraftWeights.repairSeveral" = "Redraw from Other Masters\u{2026}";
        /// Said once a drawing began again as a copy.
        copied_lighter: "glyphcraftWeights.copiedLighter" = "Copied from {other}: make it lighter now.";
        copied_bolder: "glyphcraftWeights.copiedBolder" = "Copied from {other}: make it bolder now.";
        /// Where the two differ in more than their weight, or one holds another weight than the one that was filled.
        copied: "glyphcraftWeights.copied" = "Copied from {other}: draw {weight} now.";
        /// Said of glyphs whose strokes and counters left no room for all of a change of weight.
        limited_one: "glyphcraftWeights.limitedOne" = "{letter} had no room for the whole change. Look at it.";
        limited_many: count "glyphcraftWeights.limitedMany" =
            "{n} glyph had no room for the whole change. Look at it." | "{n} glyphs had no room for the whole change. Look at them.";
        /// Follows one of the two above: the glyphs among them that got no part of the change.
        unchanged: template "glyphcraftWeights.unchanged" = "Unchanged: {names}.";
        /// Said once a drawing began again as more than a copy.
        began_again: "glyphcraftWeights.beganAgain" = "{weight} is made from the other masters now.";
        /// Said once a style of the font got a master, where a new weight was asked for.
        drawn_now: "glyphcraftWeights.drawnNow" = "{name} was a calculated instance. It has its own master now.";
        heavier: "glyphcraftWeights.heavier" = "Heavier: {name}";
        lighter: "glyphcraftWeights.lighter" = "Lighter: {name}";
        /// Behind either of them, in a menu.
        with_widths: "glyphcraftWeights.withWidths" = "{weight}, every letter as wide as before";
        in_between: "glyphcraftWeights.inBetween" = "In between: {name}";
        /// The undo step of a weight that is added.
        add_step: "glyphcraftWeights.addStep" = "Add {name}";
        too_many: count "glyphcraftWeights.tooMany" =
            "Too many glyphs: a second master can be started here for up to {n} glyph" | "Too many glyphs: a second master can be started here for up to {n} glyphs";
        place_taken: "glyphcraftWeights.placeTaken" = "Another instance is at this position";
        stem_of: "glyphcraftWeights.stemOf" = "Stem of {letter}";
        /// In the row of a style whose place is proposed: its stem now and there.
        stem_goes: "glyphcraftWeights.stemGoes" = "Stem {now} → {then}";
        stem_nowhere: "glyphcraftWeights.stemNowhere" = "No position has a stem of {stem} units";
        even_steps: "glyphcraftWeights.evenSteps" = "Even steps for {letter}";
        by_units: "glyphcraftWeights.byUnits" = "Same units";
        by_units_tip: "glyphcraftWeights.byUnitsTip" = "From instance to instance the stem grows by as many units";
        by_ratio: "glyphcraftWeights.byRatio" = "Same ratio";
        by_ratio_tip: "glyphcraftWeights.byRatioTip" = "From instance to instance the stem grows by the same ratio";
        steps_even: "glyphcraftWeights.stepsEven" = "Steps already even";
        steps_none: "glyphcraftWeights.stepsNone" =
            "The instances stay: there is no position for even steps, or something on the axis is in the way";
        /// Said when the other styles go to even steps.
        steps_some: "glyphcraftWeights.stepsSome" =
            "Some instances stay: there is no position for an even step, or something on the axis is in the way";
        take_places: "glyphcraftWeights.takePlaces" = "Use These Positions";
        leave_places: "glyphcraftWeights.leavePlaces" = "Keep Current Positions";
        start_stays: "glyphcraftWeights.startStays" = "The font starts from this master, so it stays";
        /// Said when drawings went with a style or an axis, or a style is calculated from now on.
        gone: count "glyphcraftWeights.gone" =
            "{n} drawing of {weight} deleted. Press Undo to restore." | "{n} drawings of {weight} deleted. Press Undo to restore.";
        /// Instead of the names of more weights than fit there.
        gone_weights: count "glyphcraftWeights.goneWeights" = "{n} master" | "{n} masters";
        /// Said when an axis ends elsewhere, because a master went or somebody typed another end.
        deleted: "glyphcraftWeights.deleted" = "{weight} deleted.";
        ends_at: "glyphcraftWeights.endsAt" = "{axis} now ends at {value}.";
        begins_at: "glyphcraftWeights.beginsAt" = "{axis} now begins at {value}.";
        one_place: "glyphcraftWeights.onePlace" = "{axis} now has one place, {value}.";
        starts_from: "glyphcraftWeights.startsFrom" = "The font now starts from {name}.";
        off_for_export: "glyphcraftWeights.offForExport" = "Off for export: {styles}.";
        /// Said when a new master reaches styles that are off for export, with a button that switches them on.
        reached_again: "glyphcraftWeights.reachedAgain" = "Within the masters again, but off for export: {styles}.";
        export_again: "glyphcraftWeights.exportAgain" = "Export Them";
        dont_export: "glyphcraftWeights.dontExport" = "Don’t Export";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "weights",
    title: |ui| Env::of(ui).words::<WeightsWords>().title.as_str().to_string(),
    key: None,
    // A font with one weight can get a second one here.
    shows: true,
    make: || Box::new(Weights::default()),
};

/// What the question that gives a letter another thickness is called.
const THICKER: &str = "thicker";
/// Most glyphs that another place asks for at once, and that a message opens in Edit.
const MAX_ASKED: usize = 5_000;
const MAX_OPENED: usize = 50;
/// How deep the replies of commands within commands are read.
const MAX_WITHIN: usize = 6;

/// How many times the usual size the letters can have.
const ZOOM: std::ops::RangeInclusive<f32> = 0.25..=20.0;

/// What the middle shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The screen: the lists, the map and the text in every master or style.
    #[default]
    Masters,
    Letter,
    Word,
}

/// Which weights stand beside each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    Drawings,
    Every,
    /// The drawings and a place one pulls along the axis.
    Between,
}

/// A number of a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Stem,
    Side(Side),
    Width,
}

/// The number one types into: the column's key, which number, and `true` until the field has the keyboard.
#[derive(Clone, Debug)]
struct Typing {
    key: String,
    what: What,
    fresh: bool,
}

/// The pointer took a side of a column's letter at `x`, at `scale` points per unit.
#[derive(Clone, Debug)]
struct Drag {
    x: f32,
    scale: f32,
    side: Side,
    column: Column,
}

/// The change a drag has open: the units moved so far.
struct Change {
    delta: f64,
}

/// The font and the letter it was made for, the layer, and how the drawing begins again.
type Begun = (Arc<Font>, Arc<str>, String, Rc<Again>);

/// A node to look at, where another place found it: its glyph, the place on every axis, and where it is there.
struct Marked {
    glyph: Arc<Glyph>,
    location: Vec<f64>,
    at: (f64, f64),
}

impl Marked {
    /// What `node` of [`Place::open`] says of the held glyph.
    fn read(node: &Value, cx: &PlaceCx<'_>) -> Option<Marked> {
        let numbers = |key: &str| -> Option<Vec<f64>> {
            let list = node.get(key)?.as_array()?.iter().map(Value::as_f64).collect::<Option<Vec<f64>>>()?;
            list.iter().all(|v| v.is_finite()).then_some(list)
        };
        let [x, y] = numbers("at")?.try_into().ok()?;
        Some(Marked { glyph: Arc::clone(cx.view.doc.font.glyph(&cx.glyph)?), location: numbers("location")?, at: (x, y) })
    }

    /// Where it is on `glyph` at `weight`; `None` at any other place, and once the glyph changed.
    fn on(&self, glyph: &Arc<Glyph>, weight: &Weight) -> Option<(f64, f64)> {
        let here = |(i, v): (usize, &f64)| (axes::design_value(&weight.location, i) - v).abs() < APART;
        (Arc::ptr_eq(glyph, &self.glyph) && self.location.iter().enumerate().all(here)).then_some(self.at)
    }
}

/// The state of one instance of Weights.
pub struct Weights {
    properties: Properties,
    lists: Lists,
    map: Map,
    pub mode: Mode,
    pan: Pan,
    /// How many times the usual size the letters have, and the mode that is for.
    zoom: f32,
    zoom_of: Mode,
    pub show: Show,
    /// A change goes to every drawing.
    pub all: bool,
    /// The word once the person typed one, where it comes from before, and which of its letters is held.
    pub text: Option<String>,
    words: Words,
    pub at: usize,
    /// The place between the drawings one looks at, on the design axis.
    pub place: Option<f64>,
    letters: Letters,
    typing: Option<Typing>,
    drag: Option<Drag>,
    chosen: Chosen,
    change: Option<Change>,
    links: Option<(Arc<Font>, Option<String>, Rc<Links>)>,
    family: Kept,
    /// Places for styles that wait to be taken.
    proposal: Option<Proposal>,
    faults: Faults,
    marked: Option<Marked>,
    /// What goes past the last master.
    ends: ends::Ends,
    /// Copy Values from Master, while it is open.
    copying: Option<values::Copying>,
    stems: Stems,
    /// How the drawing that doesn't blend begins again, for one state of the font, and its layer.
    again: Option<Begun>,
    /// The words for what a command answers, which comes without a window.
    says: Option<Arc<WeightsWords>>,
    /// What to say once the drawing that begins again is there, or the master of a style.
    begun: Option<String>,
    /// The row of the held glyph in the compatibility of the masters is closed.
    shut: bool,
    /// That list scrolls to the row in the next pass.
    reveal: bool,
    /// The glyphs another place asked for: the list has only their rows.
    only: Option<HashSet<Arc<str>>>,
    /// The plain letters shown beside the held one.
    beside: Option<(Arc<Font>, Arc<str>, Vec<char>)>,
}

impl Default for Weights {
    fn default() -> Self {
        Weights {
            properties: Properties::default(),
            lists: Lists::default(),
            map: Map::default(),
            mode: Mode::default(),
            pan: Pan::default(),
            zoom: 1.0,
            zoom_of: Mode::default(),
            show: Show::Drawings,
            all: false,
            text: None,
            words: Words::default(),
            at: 0,
            place: None,
            letters: Letters::default(),
            typing: None,
            drag: None,
            chosen: Chosen::default(),
            change: None,
            links: None,
            family: Kept::default(),
            proposal: None,
            faults: Faults::default(),
            marked: None,
            ends: ends::Ends::default(),
            copying: None,
            stems: Stems::default(),
            again: None,
            says: None,
            begun: None,
            shut: false,
            reveal: false,
            only: None,
            beside: None,
        }
    }
}

/// The glyphs that `reply`, or the reply of a command within it, calls `limited`: they got a smaller part of a change of weight
/// than was asked for, or none, which the second value says. Each once, in the order of the reply.
fn limited(reply: &Value) -> Vec<(String, bool)> {
    fn read(reply: &Value, depth: usize, out: &mut Vec<(String, bool)>) {
        let list = |key: &str| reply.get(key).and_then(Value::as_array).into_iter().flatten();
        let one = |one: &Value| Some((one.get("glyph")?.as_str()?.to_string(), one.get("share").and_then(Value::as_f64).is_some_and(|s| s <= 0.0)));
        out.extend(list("limited").filter_map(one));
        if depth > 0 {
            list("results").for_each(|within| read(within, depth - 1, out));
        }
    }
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    read(reply, MAX_WITHIN, &mut out);
    out.retain(|(name, _)| seen.insert(name.clone()));
    out
}

/// `text` with `{name}` filled in, to be drawn.
pub fn fill(text: &str, name: &str, value: &str) -> String {
    craft::i18n::fmt(text, &[(name, value)])
}

/// [`fill`] for the name of an undo step, whose `text` is English.
fn step_name(text: &str, name: &str, value: &str) -> String {
    craft::i18n::fmt_plain(text, &[(name, value)])
}

impl Weights {
    /// Reads what the person does to the view. `actual` is the zoom at which a font unit takes a point. Returns the zoom
    /// before and after it.
    fn read_view(&mut self, ui: &Ui, canvas: &Response, cx: &PlaceCx<'_>, actual: f32) -> (f32, f32) {
        let here = ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == canvas.id);
        let space = here && cx.active && self.typing.is_none() && pan::space(ui.ctx());
        let was = self.zoom;
        self.pan.read(ui, canvas, space, &mut self.zoom, &Sizes { range: ZOOM, actual });
        (was, self.zoom)
    }

    /// A mode that comes up shows its letters in the usual view.
    fn begin_view(&mut self) {
        if self.zoom_of != self.mode {
            self.zoom_of = self.mode;
            self.zoom = 1.0;
            self.pan.begin();
        }
    }

    /// The word the person typed, else one the font has.
    fn shown_word(&mut self, cx: &PlaceCx<'_>) -> String {
        self.text.clone().unwrap_or_else(|| self.words.first(cx))
    }

    /// Makes what is under way an undo step now, so that the next pass reads the font with it.
    fn finish(&mut self, cx: &mut PlaceCx<'_>) {
        cx.commit();
        self.settle();
    }

    fn links(&mut self, cx: &PlaceCx<'_>, master: Option<&str>) -> Rc<Links> {
        let font = &cx.view.doc.font;
        match &self.links {
            Some((seen, of, links)) if Arc::ptr_eq(seen, font) && of.as_deref() == master => Rc::clone(links),
            _ => {
                let links = Rc::new(Links::read_at(font, cx.view.doc.data.as_deref(), master));
                self.links = Some((Arc::clone(font), master.map(str::to_string), Rc::clone(&links)));
                links
            }
        }
    }

    /// Goes to the drawing of `name` that has a flaw, or to the place between the drawings where it may turn or breaks. One
    /// that does not blend has no picture there.
    fn show_fault(&mut self, cx: &mut PlaceCx<'_>, name: &str) {
        let Some((fault, glyph)) = self.faults.of(name).zip(cx.view.doc.font.glyph(name)) else { return };
        if let Some(layer) = fault.flawed() {
            (self.mode, self.show) = (Mode::Letter, Show::Drawings);
            self.select_master(layer, cx);
            return;
        }
        if self.faults.blends(&fault)
            && let Some(at) = fault.place(&cx.view.doc, glyph)
        {
            self.mode = Mode::Letter;
            self.show = Show::Between;
            self.place = Some(at);
        }
    }
}

impl Weights {
    /// The last section of Properties of the style at the place `index` of the font: its place by the thickness of a stem.
    fn place_by_stem(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, index: usize) {
        let words = Env::of(ui).words::<WeightsWords>();
        let family = self.family(cx);
        if let Some(style) = family.styles.iter().find(|style| style.instance == Some(index)) {
            panel::flow(ui, "masters.stem", |ui| self.stem_controls(ui, cx, &family, style, &words));
        }
    }
}

impl Place for Weights {
    fn another_font(&mut self) {
        self.properties = Properties::default();
        self.typing = None;
        self.only = None;
    }

    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        // The screen has the axes on its map.
        let views = self.mode != Mode::Masters;
        Parts { options: views, weights: views, ..Parts::ALL }
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<WeightsWords>();
        let modes = [(Mode::Masters, words.title.as_str(), ""), (Mode::Letter, words.letter.as_str(), ""), (Mode::Word, words.word.as_str(), "")];
        if let Some(mode) = kit::segments(ui, self.mode, &modes) {
            self.finish(cx);
            self.mode = mode;
        }
        let weights = &cx.view.doc.weights;
        let drawn = weights.iter().filter(|w| w.drawn.is_some()).count();
        let axes = !cx.view.doc.font.axes.is_empty();
        let mut shows: Vec<(Show, &str, &str)> = vec![(Show::Drawings, words.drawings.as_str(), words.drawings_tip.as_str())];
        if weights.len() > drawn && self.mode == Mode::Letter {
            shows.push((Show::Every, words.every.as_str(), words.every_weight_tip.as_str()));
        }
        if self.mode == Mode::Word {
            // A word stands in every weight anyway.
            shows = vec![(Show::Every, words.every.as_str(), "")];
        }
        if drawn > 1 && axes {
            shows.push((Show::Between, words.between.as_str(), words.between_tip.as_str()));
        }
        // What this view does not offer reads as its first choice.
        let now = if shows.iter().any(|(show, ..)| *show == self.show) { self.show } else { shows.first().map_or(Show::Drawings, |s| s.0) };
        if shows.len() > 1
            && let Some(show) = kit::segments(ui, now, &shows)
        {
            self.finish(cx);
            self.show = show;
        }
        if now == Show::Between {
            self.place_controls(ui, cx, &words);
        } else {
            self.style_here(ui, cx, &words);
        }
        if self.mode == Mode::Word {
            let width = (ui.available_width() - gap::S).clamp(80.0, 260.0);
            let rect = ui.allocate_space(vec2(width, size::control())).1;
            let before = self.shown_word(cx);
            let mut text = before.clone();
            kit::find(ui, rect, cx.slot.with("weights word"), words.text.as_str(), &mut text, false);
            if text != before {
                self.text = Some(text);
            }
        }
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        if self.mode == Mode::Masters {
            self.lists_pane(ui, cx);
            return;
        }
        let held = Arc::clone(&cx.glyph);
        if let Some(name) = self.letters.show(ui, &cx.view, cx.ink, &held, None) {
            self.finish(cx);
            cx.hold(&name);
        }
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<WeightsWords>();
        self.ends.offer(cx, &words);
        self.says = Some(words);
        if self.faults.work(cx) {
            ui.ctx().request_repaint();
        }
        self.begin_view();
        match self.mode {
            Mode::Letter => self.one_letter(ui, canvas, cx),
            Mode::Word => self.one_word(ui, canvas, cx),
            Mode::Masters => self.screen(ui, cx),
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.right_pane(ui, cx, |weights, ui, cx| {
            if weights.mode != Mode::Masters {
                weights.pane(ui, cx);
                return;
            }
            let listing = weights.read_lists(cx);
            let (marked, visit) = (weights.marked(cx, &listing), cx.visit());
            if let Some((thing, at)) = weights.shown(cx, &listing) {
                // A master that is only selected shows its own numbers, not those of the place.
                match at {
                    Some(at) => cx.seeing(&at, |cx| weights.properties.show_in_pane(ui, &mut Of::new(&thing), cx)),
                    None => weights.properties.show_in_pane(ui, &mut Of::new(&thing), cx),
                };
                cx.folding = None;
            }
            // What is dragged or typed there moves the row away from where one stands, or takes one along.
            if cx.changing() || cx.visit() != visit {
                weights.keep(marked.as_ref(), cx);
            }
            if let Some(Pick::Style(index)) = marked {
                weights.place_by_stem(ui, cx, index);
            }
        });
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        let lists = self.mode == Mode::Masters;
        if lists && press.mods == egui::Modifiers::ALT && matches!(press.key, Key::ArrowUp | Key::ArrowDown) {
            return self.nudge_master(ui, cx, press.key == Key::ArrowUp);
        }
        if press.mods.command || press.mods.ctrl || press.mods.alt {
            return false;
        }
        if !lists && self.pan.key(press) {
            return true;
        }
        let by = if matches!(press.key, Key::ArrowRight | Key::ArrowDown) { 1 } else { -1 };
        let along = matches!(press.key, Key::ArrowLeft | Key::ArrowRight);
        match press.key {
            Key::ArrowUp | Key::ArrowDown if lists => {
                self.step_row(cx, by);
                let listing = self.read_lists(cx);
                cx.picks_in(ui.ctx(), used::LEFT, self.thing_of_row(cx, &listing));
            }
            Key::ArrowLeft | Key::ArrowRight | Key::A | Key::Slash if lists => return false,
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                if along == (self.mode == Mode::Letter) {
                    self.finish(cx);
                    // Past either end it stays where it is.
                    if self.mode == Mode::Word {
                        if let Some(to) = self.row_at(cx).checked_add_signed(by) {
                            self.select_weight(to, cx);
                        }
                    } else {
                        let list = self.columns(cx);
                        let to = self.column_at(&list, cx).and_then(|now| list.get(now.checked_add_signed(by)?));
                        if let Some(column) = to {
                            self.select_column(column, cx);
                        }
                    }
                } else if along {
                    self.step_in_word(cx, by);
                } else {
                    let order = Rc::clone(&cx.view.doc.order);
                    if let Some(next) = self.letters.next(&order, &cx.glyph, by) {
                        self.finish(cx);
                        cx.hold(&next);
                    }
                }
            }
            Key::A if !press.repeat => {
                self.finish(cx);
                self.all = !self.all;
            }
            Key::Tab => self.next_fault(cx),
            Key::Slash => self.letters.focus_find = true,
            Key::D if !press.repeat => {
                self.finish(cx);
                let seen = self.as_seen(cx);
                cx.open_in_edit(seen);
            }
            Key::Escape if self.change.is_some() => {
                cx.cancel();
                self.settle();
            }
            Key::Escape if lists && self.proposal.is_some() => self.proposal = None,
            _ => return false,
        }
        true
    }

    /// `view`: a list, or the view of one glyph or of a word. `problems`: the names of glyphs, for a list of problems with only
    /// their rows. `master`: the layer id of the drawing to select; in the lists, that of the masters comes to the front. `node`:
    /// a node of the glyph that gets a ring, by its place `at` where every axis stands at `location`.
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        match at.get("view").and_then(Value::as_str) {
            Some("letter") => self.mode = Mode::Letter,
            Some("word") => self.mode = Mode::Word,
            Some(view) => {
                if let Some(tab) = Tab::of(view) {
                    (self.mode, self.lists.tab) = (Mode::Masters, tab);
                }
            }
            None => {}
        }
        self.typing = None;
        self.marked = at.get("node").and_then(|node| Marked::read(node, cx));
        if let Some(names) = at.get("problems").and_then(Value::as_array) {
            self.only = Some(names.iter().filter_map(Value::as_str).take(MAX_ASKED).map(Arc::from).collect());
        } else if at.get("glyph").is_some() {
            self.only = None;
        }
        if at.get("glyph").is_some() {
            (self.shut, self.reveal) = (false, true);
        }
        if let Some(layer) = at.get("master").and_then(Value::as_str) {
            self.lists.follow = true;
            self.select_master(layer, cx);
        }
    }

    fn view(&mut self, what: Move, cx: &mut PlaceCx<'_>) -> Result<(), Off> {
        if self.mode == Mode::Masters || matches!(what, Move::To(_)) {
            return Err(Off::NoView);
        }
        if cx.view.doc.font.glyph(&cx.glyph).is_none() {
            return Err(Off::NoLetter);
        }
        self.begin_view();
        self.pan.go(what, &mut self.zoom, &ZOOM, 1.0);
        Ok(())
    }

    /// Places that are only proposed go first; the font is as it was before them.
    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        self.check_proposal(cx);
        !redo && self.mode == Mode::Masters && self.proposal.take().is_some()
    }

    fn undoes(&self) -> bool {
        self.mode == Mode::Masters && self.proposal.is_some()
    }

    fn carry(&mut self, change: &FontChange) {
        self.chosen.carry(change);
        self.properties.carry(change);
    }

    fn settle(&mut self) {
        self.change = None;
        self.drag = None;
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let begun = if [ADDED, AGAIN].contains(&tag) { self.begun.take() } else { None };
        let (Ok(reply), Some(words)) = (out, &self.says) else { return };
        let names = if [ADDED, AGAIN, THICKER].contains(&tag) { limited(reply) } else { Vec::new() };
        let no_room = match names.as_slice() {
            [] => None,
            [(one, _)] => Some(fill(words.limited_one.as_str(), "letter", &cx.view.doc.show(one))),
            all => Some(words.limited_many.text(all.len() as u64, &cx.app.tongue.count(all.len()))),
        };
        let same: Vec<String> = names.iter().filter(|(_, same)| *same).map(|(name, _)| cx.view.doc.show(name)).collect();
        let same: Vec<&str> = same.iter().map(String::as_str).collect();
        let no_room =
            no_room.map(|said| if same.is_empty() { said } else { format!("{said} {}", words.unchanged.fill(&[("names", listed(&same).as_str())])) });
        match (begun, no_room) {
            (Some(begun), Some(no_room)) => cx.say_undo(format!("{begun} {no_room}")),
            (Some(begun), None) => cx.say_undo(begun),
            (None, Some(no_room)) => cx.say_open(no_room, names.into_iter().take(MAX_OPENED).map(|(name, _)| name).collect()),
            (None, None) => {}
        }
    }

    fn follow(&mut self, then: Then, made: &Made, _: &Value, cx: &mut PlaceCx<'_>) {
        if matches!(then, Then::Hold(_)) {
            let font = &cx.view.doc.font;
            // The row of weights may be too long to have it.
            let location = match made {
                Made::Style(i) => font.instances.get(*i).map(|style| &style.location),
                Made::Master(id) => font.master(id).ok().map(|master| &master.location),
                _ => None,
            };
            let Some(to) = location.map(|location| Stand::new(family::full(font, location), None)) else { return };
            self.lists.follow = true;
            cx.move_to(to);
            return;
        }
        let row = match made {
            Made::Master(id) => Pick::Master(id.clone()),
            Made::Style(i) => Pick::Style(*i),
            Made::Axis(i) => Pick::Axis(*i),
            Made::Rule(_) | Made::Feature(_) | Made::Glyph(_) | Made::Glyphs(_) => return,
        };
        let listing = self.read_lists(cx);
        self.pick_row(&row, cx, &listing);
    }

    fn save(&self) -> Value {
        let mode = match self.mode {
            Mode::Letter => "letter",
            Mode::Word => "word",
            Mode::Masters => self.lists.tab.id(),
        };
        let show = match self.show {
            Show::Drawings => "drawings",
            Show::Every => "every",
            Show::Between => "between",
        };
        json!({ "view": mode, "show": show })
    }

    fn returns(&self) -> bool {
        true
    }

    fn restore(&mut self, state: &Value) {
        let word = |key: &str| state.get(key).and_then(Value::as_str);
        // The window opens with the lists, whichever view was left.
        self.mode = Mode::Masters;
        self.lists.tab = word("view").and_then(Tab::of).unwrap_or_default();
        self.show = match word("show") {
            Some("every") => Show::Every,
            Some("between") => Show::Between,
            _ => Show::Drawings,
        };
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        vec![("weights.text", json!(self.text)), ("weights.place", json!(self.place))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        match part {
            "weights.text" => {
                if let Some(text) = typed(Some(value)) {
                    self.text = text;
                }
            }
            "weights.place" => self.place = value.as_f64().filter(|v| v.is_finite()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
