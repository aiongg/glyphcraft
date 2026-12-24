//! Weights: a letter, or a word, in every weight of the font. One corrects its sides, width and thickness here, draws
//! single letters between the drawings, puts right the ones that do not blend and looks at those that may turn.
//!
//! | Module | Holds |
//! |---|---|
//! | [`letter`] | the middle as one letter: a column per drawing with its points and numbers |
//! | [`word`] | the middle as a word: a row per weight |
//! | [`columns`] | which columns there are, and where each letter comes from |
//! | [`styles`] | the middle and the pane as the list of styles, with the axes |
//! | [`family`] | which styles there are, and the commands on them |
//! | [`add`] | adding a weight |
//! | [`between`] | any place between the drawings: the slider, and making the place a style |
//! | [`pane`] | the right pane |
//! | [`faults`] | the letters that do not blend and those that may turn between the drawings, with what puts them right |
//! | [`again`] | beginning a drawing again from the other weights |
//! | [`edit`] | the commands that change a letter in one weight or in every weight |
//! | [`axis`] | places on the axis of the row of weights |
//! | [`stem`] | how thick a letter is |
//! | [`steps`] | styles placed by the thickness of the held letter |
//! | [`names`] | the usual names of weights |

pub mod add;
pub mod again;
pub mod axis;
pub mod between;
pub mod columns;
pub mod edit;
pub mod family;
pub mod faults;
pub mod letter;
pub mod names;
pub mod pane;
pub mod stem;
pub mod steps;
pub mod styles;
pub mod word;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Key, Response, Ui, vec2};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use self::add::Sides;
use self::again::{AGAIN, Again};
use self::columns::Column;
use self::family::Kept;
use self::faults::Faults;
use self::stem::Stems;
use self::steps::Proposal;
use self::styles::{ADDED, Chosen};
use super::edit::space::links::Links;
use super::kit::{self, Hint, number, press, say};
use super::properties::{Of, Properties, Thing};
use super::shared::letters::Letters;
use super::shared::line::Side;
use super::shared::pan::{self, Move, Pan, Sizes};
use super::shared::store::View;
use super::shared::words::{Words, typed};
use super::tokens::{Look, bold, gap, size};
use super::{Place, PlaceCx, PlaceDef, Press};

craft::ui::words! {
    /// The words of Weights.
    pub struct WeightsWords {
        /// The place's name in the bar.
        title: "glyphcraftWeights.title" = "Weights";
        letter: "glyphcraftWeights.letter" = "One glyph";
        word: "glyphcraftWeights.word" = "A word";
        text: "glyphcraftWeights.text" = "Word";
        drawings: "glyphcraftWeights.drawings" = "Drawings";
        drawings_tip: "glyphcraftWeights.drawingsTip" = "What is drawn, and the weight you hold";
        every: "glyphcraftWeights.every" = "All weights";
        every_weight_tip: "glyphcraftWeights.allTip" = "The calculated weights too";
        between: "glyphcraftWeights.between" = "Any place";
        between_tip: "glyphcraftWeights.betweenTip" = "A place between the drawings, also between two styles";
        place: "glyphcraftWeights.place" = "Place between the drawings";
        place_number: "glyphcraftWeights.placeNumber" = "Weight of this place";
        make_style: "glyphcraftWeights.makeStyle" = "Make it a style";
        only: "glyphcraftWeights.only" = "only this glyph";
        calculated: "glyphcraftWeights.calculated" = "calculated";
        drawn: "glyphcraftWeights.drawn" = "drawn";
        /// Of a drawing no style is made of, in a font with styles.
        drawn_only: "glyphcraftWeights.drawnOnly" = "drawn, becomes no file";
        draw_here: "glyphcraftWeights.drawHere" = "Draw it here";
        stem: "glyphcraftWeights.stem" = "Stem";
        left: "glyphcraftWeights.left" = "Left";
        width: "glyphcraftWeights.width" = "Width";
        right: "glyphcraftWeights.right" = "Right";
        no_number: "glyphcraftWeights.noNumber" = "Type a number";
        no_letters: "glyphcraftWeights.noLetters" = "No glyphs yet";
        /// The undo step of a change to one letter.
        change_of: "glyphcraftWeights.changeOf" = "Weights of {letter}";
        goes_to: "glyphcraftWeights.goesTo" = "A change goes to";
        this_weight: "glyphcraftWeights.thisWeight" = "This weight";
        every_weight: "glyphcraftWeights.everyWeight" = "Every weight";
        every_tip: "glyphcraftWeights.everyTip" = "Every drawing changes by as much";
        this_letter: "glyphcraftWeights.thisLetter" = "This glyph";
        draw_only: "glyphcraftWeights.drawOnly" = "Draw only this glyph in {weight}";
        calculate: "glyphcraftWeights.calculate" = "Calculate it again in {weight}";
        same_width: "glyphcraftWeights.sameWidth" = "Same width as in {weight}";
        same_already: "glyphcraftWeights.sameAlready" = "It has this width in every drawing";
        thickness: "glyphcraftWeights.thickness" = "Thickness";
        /// On the button in the options row, with the number of letters.
        repair_one: "glyphcraftWeights.repairOne" = "1 glyph to repair";
        repair_many: "glyphcraftWeights.repairMany" = "{count} glyphs to repair";
        repair_tip: "glyphcraftWeights.repairTip" = "Go to the next glyph to repair";
        to_repair: "glyphcraftWeights.toRepair" = "Glyphs to repair";
        /// As [`WeightsWords::repair_one`], for letters that blend and may turn on the way.
        look_one: "glyphcraftWeights.lookOne" = "1 glyph to look at";
        look_many: "glyphcraftWeights.lookMany" = "{count} glyphs to look at";
        look_tip: "glyphcraftWeights.lookTip" = "Go to the next glyph to look at";
        to_look: "glyphcraftWeights.toLook" = "Glyphs to look at";
        to_look_note: "glyphcraftWeights.toLookNote" = "They blend and stop no file. Some may turn or break between the weights.";
        fault: "glyphcraftWeights.fault" = "Does not blend";
        /// The title over what may go wrong between two drawings that blend.
        may_turn: "glyphcraftWeights.mayTurn" = "May turn between the weights";
        may_turn_note: "glyphcraftWeights.mayTurnNote" = "It blends. When it looks right in between, leave it.";
        show_between: "glyphcraftWeights.showBetween" = "Show it in between";
        /// Instead of a weight's name, for a drawing of one letter between the weights.
        single: "glyphcraftWeights.single" = "The drawing in between";
        fault_points: "glyphcraftWeights.faultPoints" = "{weight} has other nodes than {other}.";
        fault_undrawn: "glyphcraftWeights.faultUndrawn" = "{weight} is not drawn yet.";
        fault_shapes: "glyphcraftWeights.faultShapes" = "Shapes in {weight}: {count}, in {other}: {others}.";
        fault_parts: "glyphcraftWeights.faultParts" = "{weight} is not built of the same components as {other}.";
        fault_order: "glyphcraftWeights.faultOrder" = "The shapes of {weight} stand in another order than in {other}.";
        fault_start: "glyphcraftWeights.faultStart" = "An outline of {weight} begins at another node than in {other}.";
        fault_reverse: "glyphcraftWeights.faultReverse" = "An outline of {weight} runs the other way than in {other}.";
        fault_anchor: "glyphcraftWeights.faultAnchor" = "Not every drawing has the anchor {anchor}.";
        fault_anchors: "glyphcraftWeights.faultAnchors" = "{weight} has other anchors than {other}.";
        /// The title over a point that is smooth in the drawings and not between them.
        fault_between: "glyphcraftWeights.faultBetween" = "Breaks between the drawings";
        fault_kink: "glyphcraftWeights.faultKink" = "A node is smooth in {weight} and in {other}, and turns by {angle}° between them.";
        smooth: "glyphcraftWeights.smooth" = "Smooth it in every drawing";
        smooth_by: "glyphcraftWeights.smoothBy" = "The drawings change by {units} units at most";
        smooth_not: "glyphcraftWeights.smoothNot" = "No small change makes it smooth. It needs your eye, in Edit.";
        show_kink: "glyphcraftWeights.showKink" = "Show where it is worst";
        repair_start: "glyphcraftWeights.repairStart" = "Begin at the same node";
        repair_order: "glyphcraftWeights.repairOrder" = "Take the same order";
        repair_again: "glyphcraftWeights.repairAgain" = "Begin again from the other weights";
        /// Asked before a drawing begins again as a copy, where the font doesn't say how it differs.
        copy_note: "glyphcraftWeights.copyNote" = "{weight} will look like {other} until you draw it.";
        copy_go: "glyphcraftWeights.copyGo" = "Begin with a copy";
        copy_leave: "glyphcraftWeights.copyLeave" = "Cancel";
        /// Said once a drawing began again as a copy.
        copied_lighter: "glyphcraftWeights.copiedLighter" = "Copied from {other}: make it lighter now.";
        copied_bolder: "glyphcraftWeights.copiedBolder" = "Copied from {other}: make it bolder now.";
        /// Where the two differ in more than their weight, or one holds another weight than the one that was filled.
        copied: "glyphcraftWeights.copied" = "Copied from {other}: draw {weight} now.";
        /// Said once a drawing began again as more than a copy.
        began_again: "glyphcraftWeights.beganAgain" = "{weight} is made from the other weights now.";
        /// Why no drawing can begin again.
        again_alone: "glyphcraftWeights.againAlone" = "No other weight of this glyph is drawn.";
        again_apart: "glyphcraftWeights.againApart" = "The other weights do not blend with each other. Put those right first.";
        open_draw: "glyphcraftWeights.openDraw" = "Open it in Edit";
        styles: "glyphcraftWeights.styles" = "Styles";
        add_weight: "glyphcraftWeights.addWeight" = "Add a weight";
        heavier: "glyphcraftWeights.heavier" = "Heavier: {name}";
        lighter: "glyphcraftWeights.lighter" = "Lighter: {name}";
        /// Behind either of them, in a menu.
        with_sides: "glyphcraftWeights.withSides" = "{weight}, with the same side spaces";
        /// The two ways a second drawing can begin.
        sides_give: "glyphcraftWeights.sidesGive" = "Keep the widths";
        sides_give_tip: "glyphcraftWeights.sidesGiveTip" = "Every glyph stays as wide as it is. Strokes take their room inside the glyph and beside it. A side that follows another glyph can end a few units off, and setting it right changes the width again.";
        sides_stay: "glyphcraftWeights.sidesStay" = "Keep the side spaces";
        sides_stay_tip: "glyphcraftWeights.sidesStayTip" = "Glyphs get as much wider or narrower as their strokes change";
        in_between: "glyphcraftWeights.inBetween" = "In between: {name}";
        /// The undo step of a weight that is added.
        add_step: "glyphcraftWeights.addStep" = "Add {name}";
        too_many: "glyphcraftWeights.tooMany" = "A second weight can be begun here for up to {count} glyphs";
        one_weight: "glyphcraftWeights.oneWeight" = "This font has one drawing. A second one makes every weight between them.";
        /// What a row of the list of styles is called for those who hear it.
        style_row: "glyphcraftWeights.styleRow" = "Style {name}";
        /// The undo step of a change to a style.
        style_step: "glyphcraftWeights.styleStep" = "Change {name}";
        style_name: "glyphcraftWeights.styleName" = "Name of the style";
        style_number: "glyphcraftWeights.styleNumber" = "Weight number";
        style_place: "glyphcraftWeights.stylePlace" = "Place on the axis";
        number_range: "glyphcraftWeights.numberRange" = "The weight number is from 1 to 1000";
        place_taken: "glyphcraftWeights.placeTaken" = "Another style is at this place";
        place_beyond: "glyphcraftWeights.placeBeyond" = "A calculated style lies between the drawings, from {low} to {high}";
        stem_of: "glyphcraftWeights.stemOf" = "Stem of {letter}";
        /// In the row of a style whose place is proposed: its stem now and there.
        stem_goes: "glyphcraftWeights.stemGoes" = "Stem {now} → {then}";
        stem_nowhere: "glyphcraftWeights.stemNowhere" = "The stem is nowhere {stem} units between the drawings";
        even_steps: "glyphcraftWeights.evenSteps" = "Even steps for {letter}";
        by_units: "glyphcraftWeights.byUnits" = "Same units";
        by_units_tip: "glyphcraftWeights.byUnitsTip" = "From style to style the stem grows by as many units";
        by_ratio: "glyphcraftWeights.byRatio" = "Same ratio";
        by_ratio_tip: "glyphcraftWeights.byRatioTip" = "From style to style the stem grows by the same part of itself";
        steps_even: "glyphcraftWeights.stepsEven" = "The steps are even already";
        steps_none: "glyphcraftWeights.stepsNone" = "This glyph has no even steps between the drawings";
        take_places: "glyphcraftWeights.takePlaces" = "Take these places";
        leave_places: "glyphcraftWeights.leavePlaces" = "Leave them as they are";
        calculated_choice: "glyphcraftWeights.calculatedChoice" = "Calculated";
        calculated_tip: "glyphcraftWeights.calculatedTip" = "From the drawings beside it";
        drawn_choice: "glyphcraftWeights.drawnChoice" = "Drawn";
        drawn_tip: "glyphcraftWeights.drawnTip" = "A drawing of its own, begun from the calculated one";
        start_stays: "glyphcraftWeights.startStays" = "The font starts from this drawing, so it stays";
        end_stays: "glyphcraftWeights.endStays" = "It has no drawing on either side to be calculated from";
        bold_button: "glyphcraftWeights.boldButton" = "Bold button";
        bold_nothing: "glyphcraftWeights.boldNothing" = "Nothing";
        /// In the row of a style: what the Bold button of an app gives.
        bold_gives: "glyphcraftWeights.boldGives" = "Bold: {name}";
        take_out: "glyphcraftWeights.takeOut" = "Take {name} out";
        /// Said when drawings went with a style or an axis, or a style is calculated from now on.
        gone_one: "glyphcraftWeights.goneOne" = "1 drawing of {weight} is gone. Undo brings it back.";
        gone_many: "glyphcraftWeights.goneMany" = "{count} drawings of {weight} are gone. Undo brings them back.";
        /// Instead of the names of more weights than fit there.
        gone_weights: "glyphcraftWeights.goneWeights" = "{count} weights";
        axes: "glyphcraftWeights.axes" = "Axes";
        axis_name: "glyphcraftWeights.axisName" = "Name of the axis";
        axis_out: "glyphcraftWeights.axisOut" = "Take {axis} out, with its styles";
        add_axis: "glyphcraftWeights.addAxis" = "Add an axis…";
        axis_points: "glyphcraftWeights.axisPoints" = "Numbers along the axis…";
        all_details: "glyphcraftWeights.allDetails" = "Every detail of the styles…";
        key_style: "glyphcraftWeights.keyStyle" = "style";
        key_weight: "glyphcraftWeights.keyWeight" = "weight";
        key_letter: "glyphcraftWeights.keyLetter" = "glyph";
        key_repair: "glyphcraftWeights.keyRepair" = "next to repair";
        key_all: "glyphcraftWeights.keyAll" = "change every weight";
        key_draw: "glyphcraftWeights.keyDraw" = "draw";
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

/// How many times the usual size the letters can have.
const ZOOM: std::ops::RangeInclusive<f32> = 0.25..=20.0;

/// What the middle shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Letter,
    Word,
    /// The list of styles.
    Styles,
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

/// The state of one instance of Weights.
pub struct Weights {
    properties: Properties,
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
    /// A place to hold as soon as the row has a weight there.
    hold_next: Option<f64>,
    letters: Letters,
    typing: Option<Typing>,
    drag: Option<Drag>,
    change: Option<Change>,
    links: Option<(Arc<Font>, Rc<Links>)>,
    family: Kept,
    chosen: Option<Chosen>,
    /// What becomes of the side spaces in a second drawing.
    sides: Sides,
    /// Places for styles that wait to be taken.
    proposal: Option<Proposal>,
    /// The list of styles scrolls to the chosen one.
    follow: bool,
    faults: Faults,
    stems: Stems,
    /// How the drawing that doesn't blend begins again, for one state of the font, and its layer.
    again: Option<Begun>,
    /// The letter whose drawing is to begin again as a copy, while that is asked.
    asked: Option<Arc<str>>,
    /// What to say once the drawing that begins again is there.
    begun: Option<String>,
    /// The plain letters shown beside the held one.
    beside: Option<(Arc<Font>, Arc<str>, Vec<char>)>,
}

impl Default for Weights {
    fn default() -> Self {
        Weights {
            properties: Properties::default(),
            mode: Mode::Letter,
            pan: Pan::default(),
            zoom: 1.0,
            zoom_of: Mode::Letter,
            show: Show::Drawings,
            all: false,
            text: None,
            words: Words::default(),
            at: 0,
            place: None,
            hold_next: None,
            letters: Letters::default(),
            typing: None,
            drag: None,
            change: None,
            links: None,
            family: Kept::default(),
            chosen: None,
            sides: Sides::Give,
            proposal: None,
            follow: false,
            faults: Faults::default(),
            stems: Stems::default(),
            again: None,
            asked: None,
            begun: None,
            beside: None,
        }
    }
}

/// `text` with `{name}` filled in.
pub fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

impl Weights {
    /// Reads what the person does to the view. `actual` is the zoom at which a font unit takes a point. Returns the zoom
    /// before and after it.
    fn read_view(&mut self, ui: &Ui, canvas: &Response, cx: &PlaceCx<'_>, actual: f32) -> (f32, f32) {
        let here = ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == canvas.id);
        let space = here && cx.active && self.typing.is_none() && ui.input(|i| i.key_down(Key::Space));
        let was = self.zoom;
        self.pan.read(ui, canvas, space, &mut self.zoom, &Sizes { range: ZOOM, usual: 1.0, actual });
        (was, self.zoom)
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

    fn links(&mut self, cx: &PlaceCx<'_>) -> Rc<Links> {
        let font = &cx.view.doc.font;
        match &self.links {
            Some((seen, links)) if Arc::ptr_eq(seen, font) => Rc::clone(links),
            _ => {
                let links = Rc::new(Links::read(font));
                self.links = Some((Arc::clone(font), Rc::clone(&links)));
                links
            }
        }
    }

    /// Holds the letter after the held one in `list` and shows it large.
    fn next_fault(&mut self, cx: &mut PlaceCx<'_>, list: &[Arc<str>]) {
        if let Some(name) = faults::next(list, &cx.view.doc.font, &cx.focus.glyph) {
            self.hold_fault(cx, &name);
            self.mode = Mode::Letter;
        }
    }

    /// Holds `name` and shows what is wrong with it.
    fn hold_fault(&mut self, cx: &mut PlaceCx<'_>, name: &Arc<str>) {
        self.finish(cx);
        cx.hold(name);
        self.show_fault(cx, name);
    }

    /// Goes to the place between the drawings where `name` may turn or breaks. One that does not blend has no picture
    /// there.
    fn show_fault(&mut self, cx: &PlaceCx<'_>, name: &str) {
        let Some((fault, glyph)) = self.faults.of(name).zip(cx.view.doc.font.glyph(name)) else { return };
        if self.faults.blends(&fault)
            && let Some(at) = fault.place(&cx.view.doc, glyph)
        {
            self.mode = Mode::Letter;
            self.show = Show::Between;
            self.place = Some(at);
        }
    }

    /// The buttons that say how many letters do not blend, and how many one may look at. Each goes to the next one.
    fn fault_buttons(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &WeightsWords) {
        let look = Look::of(ui);
        let kinds = [
            (self.faults.list(), "letters to repair", [&words.repair_one, &words.repair_many, &words.repair_tip], look.warn),
            (self.faults.to_look(), "letters to look at", [&words.look_one, &words.look_many, &words.look_tip], look.quiet),
        ];
        for (list, id, [one, many, tip], colour) in kinds {
            if list.is_empty() {
                continue;
            }
            let text = if list.len() == 1 { one.as_str().to_string() } else { fill(many.as_str(), "count", &list.len().to_string()) };
            let wide = kit::lay(ui.painter(), &text, bold(size::SMALL), colour).size().x;
            let rect = ui.allocate_space(vec2(wide + 2.0 * gap::M, size::line(26.0))).1;
            let response = press(ui, rect, cx.slot.with(id), &text, true);
            ui.painter().rect_filled(rect, rect.height() / 2.0, colour.gamma_multiply(if response.hovered() { 0.28 } else { 0.16 }));
            say(ui, rect.center(), Align2::CENTER_CENTER, &text, bold(size::SMALL), colour);
            if response.on_hover_text(tip.as_str()).clicked() {
                self.next_fault(cx, &list);
            }
        }
    }
}

impl Place for Weights {
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<WeightsWords>();
        let modes = [(Mode::Letter, words.letter.as_str(), ""), (Mode::Word, words.word.as_str(), ""), (Mode::Styles, words.styles.as_str(), "")];
        if let Some(mode) = kit::segments(ui, self.mode, &modes) {
            self.finish(cx);
            self.mode = mode;
        }
        let weights = &cx.view.doc.weights;
        let drawn = weights.iter().filter(|w| w.drawn.is_some()).count();
        let single = weights.len() < 2;
        let axes = !cx.view.doc.font.axes.is_empty();
        let mut shows: Vec<(Show, &str, &str)> = vec![(Show::Drawings, words.drawings.as_str(), words.drawings_tip.as_str())];
        if weights.len() > drawn && self.mode == Mode::Letter {
            shows.push((Show::Every, words.every.as_str(), words.every_weight_tip.as_str()));
        }
        if self.mode == Mode::Word {
            // A word stands in every weight anyway.
            shows = vec![(Show::Every, words.every.as_str(), "")];
        }
        if drawn > 1 && axes && !self.shows_styles() {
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
        if self.shows_styles() || single {
            self.add_button(ui, cx, &words);
        }
        self.fault_buttons(ui, cx, &words);
        if self.mode != Mode::Letter {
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
        let held = Arc::clone(&cx.focus.glyph);
        if let Some(name) = self.letters.show(ui, &cx.view, cx.ink, &held, None) {
            self.finish(cx);
            cx.hold(&name);
        }
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        self.hold_asked(cx);
        if self.faults.work(cx) {
            ui.ctx().request_repaint();
        }
        if self.zoom_of != self.mode {
            self.zoom_of = self.mode;
            self.zoom = 1.0;
            self.pan.back();
        }
        match self.mode {
            Mode::Letter => self.one_letter(ui, canvas, cx),
            Mode::Word => self.one_word(ui, canvas, cx),
            Mode::Styles => {
                let words = Env::of(ui).words::<WeightsWords>();
                self.styles(ui, cx, &words);
            }
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        if self.shows_styles() {
            let family = self.family(cx);
            let thing = self.chosen(cx, &family).map_or(Thing::Master, Thing::Style);
            if !self.properties.show_in_pane(ui, &mut Of::new(&thing), cx) {
                let words = Env::of(ui).words::<WeightsWords>();
                self.styles_pane(ui, cx, &words);
            }
        } else {
            self.pane(ui, cx);
        }
    }

    fn weight_note(&self, view: &View, cx: &PlaceCx<'_>) -> String {
        self.stems.of(&view.get(&cx.focus.glyph), view.em()).map(|v| number(v.round())).unwrap_or_default()
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<WeightsWords>();
        if self.shows_styles() {
            return vec![Hint::new("↑ ↓", words.key_style.as_str()), Hint::new("D", words.key_draw.as_str())];
        }
        let (across, down) = if self.mode == Mode::Word {
            (words.key_letter.as_str(), words.key_weight.as_str())
        } else {
            (words.key_weight.as_str(), words.key_letter.as_str())
        };
        let mut keys = vec![Hint::new("← →", across), Hint::new("↑ ↓", down), Hint::new("A", words.key_all.as_str())];
        if !self.faults.list().is_empty() {
            keys.push(Hint::new("Tab", words.key_repair.as_str()));
        }
        keys.extend(pan::hints(ui, self.pan.moved()));
        keys.push(Hint::new("D", words.key_draw.as_str()));
        keys
    }

    fn key(&mut self, _: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods.command || press.mods.ctrl || press.mods.alt {
            return false;
        }
        if !self.shows_styles() && self.pan.key(press) {
            return true;
        }
        let by = if matches!(press.key, Key::ArrowRight | Key::ArrowDown) { 1 } else { -1 };
        let along = matches!(press.key, Key::ArrowLeft | Key::ArrowRight);
        match press.key {
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if self.shows_styles() => self.step_style(cx, by),
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                if along == (self.mode == Mode::Letter) {
                    self.finish(cx);
                    // Past either end it stays where it is.
                    if let Some(to) = cx.focus.weight.checked_add_signed(by) {
                        cx.hold_weight(to);
                    }
                } else if along {
                    self.step_in_word(cx, by);
                } else {
                    let order = Rc::clone(&cx.view.doc.order);
                    if let Some(next) = self.letters.next(&order, &cx.focus.glyph, by) {
                        self.finish(cx);
                        cx.hold(&next);
                    }
                }
            }
            Key::A if !press.repeat => {
                self.finish(cx);
                self.all = !self.all;
            }
            Key::Tab => {
                let list = self.faults.list();
                self.next_fault(cx, &list);
            }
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
            Key::Escape if self.shows_styles() && self.proposal.is_some() => self.proposal = None,
            Key::Escape if self.asked.is_some() => self.asked = None,
            _ => return false,
        }
        true
    }

    fn open(&mut self, at: &Value, _: &mut PlaceCx<'_>) {
        match at.get("view").and_then(Value::as_str) {
            Some("letter") => self.mode = Mode::Letter,
            Some("word") => self.mode = Mode::Word,
            Some("styles") => self.mode = Mode::Styles,
            _ => {}
        }
        self.typing = None;
    }

    fn view(&mut self, what: Move, _: &mut PlaceCx<'_>) -> bool {
        let letters = !self.shows_styles();
        if letters {
            self.pan.ask(what);
        }
        letters
    }

    /// Places that are only proposed go first; the font is as it was before them.
    fn undo(&mut self, redo: bool, cx: &mut PlaceCx<'_>) -> bool {
        self.check_proposal(cx);
        !redo && self.shows_styles() && self.proposal.take().is_some()
    }

    fn undoes(&self) -> bool {
        self.shows_styles() && self.proposal.is_some()
    }

    fn settle(&mut self) {
        self.change = None;
        self.drag = None;
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if tag == ADDED && out.is_err() {
            self.hold_next = None;
        }
        if tag == AGAIN
            && let Some(words) = self.begun.take().filter(|_| out.is_ok())
        {
            cx.say_undo(words);
        }
    }

    fn save(&self) -> Value {
        let mode = match self.mode {
            Mode::Letter => "letter",
            Mode::Word => "word",
            Mode::Styles => "styles",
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
        self.mode = match word("view") {
            Some("word") => Mode::Word,
            Some("styles") => Mode::Styles,
            _ => Mode::Letter,
        };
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
