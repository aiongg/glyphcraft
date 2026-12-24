//! Marks: where accents, vowel signs, points and tones sit on their letters.
//!
//! | Module | Holds |
//! |---|---|
//! | [`known`] | what the font knows: the places on every letter, which marks sit there, which letters lack one |
//! | [`paper`] | the middle of Places: a letter with its places and the marks that sit there |
//! | [`pane`] | the right pane of Places: the places of the letter, the letters that follow, lack one or can be built |
//! | [`edit`] | the commands that move, give and take a place |
//! | [`ready`] | letters with marks that have a code of their own and that the font could have |
//! | [`table`] | the marks themselves, each with its forms |
//! | [`sheet`] | the sheet of every letter with every mark, or of what a language writes |
//! | [`grid`] | which letters and marks the sheet has |
//! | [`shaped`] | combinations as a line of text shows them, laid out at any weight |
//! | [`combination`] | the right pane of the sheet: the held combination and what holds it |
//! | [`looked`] | the combinations one has looked at |
//!
//! Everything shown comes from the font: its letters, its marks and the anchors that join them, whatever the script.

pub mod combination;
pub mod edit;
pub mod grid;
pub mod known;
pub mod looked;
pub mod pane;
pub mod paper;
pub mod ready;
pub mod shaped;
pub mod sheet;
pub mod table;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Key, Pos2, Response, Ui};
use serde_json::{Value, json};

use self::edit::{Held, Reach};
use self::known::{Keeper, Known, Spot};
use self::ready::Unbuilt;
use self::sheet::Sheet;
use self::table::Table;
use super::kit::{self, Hint, number};
use super::shared::letters::Letters;
use super::shared::line::{Cluster, Side};
use super::shared::order::Kind;
use super::shared::pan::{self, Move, Pan, Sizes};
use super::shared::store::View;
use super::shared::weights::Weight;
use super::space::links::{self, Entered};
use super::{Parts, Place, PlaceCx, PlaceDef, Press};

craft::ui::words! {
    /// The words of Marks.
    pub struct MarksWords {
        /// The place's name in the bar.
        title: "glyphcraftMarks.title" = "Marks";
        sheet: "glyphcraftMarks.sheet" = "Combinations";
        sheet_tip: "glyphcraftMarks.sheetTip" = "Every letter with every mark";
        script: "glyphcraftMarks.script" = "Script";
        lowercase: "glyphcraftMarks.lowercase" = "Lowercase";
        uppercase: "glyphcraftMarks.uppercase" = "Capitals";
        /// How a letter that joins stands in a word.
        alone: "glyphcraftMarks.alone" = "Alone";
        start: "glyphcraftMarks.start" = "Start";
        middle: "glyphcraftMarks.middle" = "Middle";
        end: "glyphcraftMarks.end" = "End";
        /// The choice of a mark every letter of the sheet carries already.
        first_name: "glyphcraftMarks.firstName" = "A mark that is there already";
        no_first: "glyphcraftMarks.noFirst" = "One mark";
        first: "glyphcraftMarks.first" = "On top of: {mark}";
        find_language: "glyphcraftMarks.findLanguage" = "Find a language";
        this_font: "glyphcraftMarks.thisFont" = "All of this font";
        /// `{count}` letters a language needs and the font has not.
        lacking: "glyphcraftMarks.lacking" = "{count} missing";
        looked: "glyphcraftMarks.looked" = "{seen} of {count} looked at";
        no_marks_written: "glyphcraftMarks.noMarksWritten" = "The list of this language names no marks the sheet can show";
        no_script_marks: "glyphcraftMarks.noScriptMarks" = "No mark of the font goes with these letters";
        /// The font takes the letter and the mark apart: nobody writes them together.
        unwritten: "glyphcraftMarks.unwritten" = "not written so";
        unwritten_text: "glyphcraftMarks.unwrittenText" = "This letter does not take the mark: text shows it on a dotted circle.";
        no_place: "glyphcraftMarks.noPlace" = "no place";
        not_there: "glyphcraftMarks.notThere" = "not in the font";
        unshaped: "glyphcraftMarks.unshaped" = "Shown without the font's features: {reason}";
        mark_loose: "glyphcraftMarks.markLoose" = "The mark is not held at its place.";
        lacks_place: "glyphcraftMarks.lacksPlace" = "{letter} has no place for it: {place}.";
        give_one: "glyphcraftMarks.giveOne" = "Give it one";
        font_lacks: "glyphcraftMarks.fontLacks" = "The font lacks {letter}.";
        held_by: "glyphcraftMarks.heldBy" = "What holds it";
        held_by_text: "glyphcraftMarks.heldByText" = "Press one to move it there.";
        all_marks_on: "glyphcraftMarks.allMarksOn" = "All marks on {letter}";
        on_all_letters: "glyphcraftMarks.onAllLetters" = "{mark} on all letters";
        one_letter: "glyphcraftMarks.oneLetter" = "Also one letter of the font: {name}";
        not_one_letter: "glyphcraftMarks.notOneLetter" = "It could be one letter of the font too.";
        build_one: "glyphcraftMarks.buildOne" = "Build it";
        in_words: "glyphcraftMarks.inWords" = "In words";
        key_right: "glyphcraftMarks.keyRight" = "looks right, next";
        key_letter: "glyphcraftMarks.keyLetter" = "place on the letter";
        key_mark: "glyphcraftMarks.keyMark" = "place on the mark";
        key_language: "glyphcraftMarks.keyLanguage" = "find a language";
        key_back: "glyphcraftMarks.keyBack" = "back to the combinations";
        spots: "glyphcraftMarks.spots" = "Places";
        spots_tip: "glyphcraftMarks.spotsTip" = "Where marks sit on a letter";
        table: "glyphcraftMarks.table" = "The marks";
        table_tip: "glyphcraftMarks.tableTip" = "Each mark with its forms";
        size: "glyphcraftMarks.size" = "Size of the letter";
        this_weight: "glyphcraftMarks.thisWeight" = "This weight";
        this_weight_tip: "glyphcraftMarks.thisWeightTip" = "A move changes only this weight";
        every_weight: "glyphcraftMarks.everyWeight" = "Every weight";
        every_weight_tip: "glyphcraftMarks.everyWeightTip" = "A move changes every weight by as much";
        top: "glyphcraftMarks.top" = "Above";
        bottom: "glyphcraftMarks.bottom" = "Below";
        center: "glyphcraftMarks.center" = "Through the middle";
        ogonek: "glyphcraftMarks.ogonek" = "Tail";
        topright: "glyphcraftMarks.topright" = "At the top right";
        topleft: "glyphcraftMarks.topleft" = "At the top left";
        bottomright: "glyphcraftMarks.bottomright" = "At the bottom right";
        bottomleft: "glyphcraftMarks.bottomleft" = "At the bottom left";
        right: "glyphcraftMarks.right" = "At the right";
        left: "glyphcraftMarks.left" = "At the left";
        /// `{place}` is a place such as Above.
        sits: "glyphcraftMarks.sits" = "Sits here: {place}";
        its_places: "glyphcraftMarks.itsPlaces" = "Its places";
        no_places: "glyphcraftMarks.noPlaces" = "No mark can sit on it yet.";
        height: "glyphcraftMarks.height" = "Height";
        across: "glyphcraftMarks.across" = "From the left";
        add: "glyphcraftMarks.add" = "Add a place";
        /// `{place}` is a place, `{letter}` a letter.
        added: "glyphcraftMarks.added" = "{place} on {letter}";
        move_undo: "glyphcraftMarks.moveUndo" = "Move {place} on {letter}";
        remove: "glyphcraftMarks.remove" = "Take it out";
        removed: "glyphcraftMarks.removed" = "Take {place} off {letter}";
        /// `{letter}` is the letter this one is made of.
        comes: "glyphcraftMarks.comes" = "It comes from {letter} and moves with it.";
        go_to: "glyphcraftMarks.goTo" = "Go to {letter}";
        own: "glyphcraftMarks.own" = "Give this letter its own";
        no_marks: "glyphcraftMarks.noMarks" = "No mark of the font sits at this place.";
        follow: "glyphcraftMarks.follow" = "Follow this letter";
        unbuilt: "glyphcraftMarks.unbuilt" = "Can be built";
        unbuilt_text: "glyphcraftMarks.unbuiltText" = "The font has the letter and the marks. A press builds one.";
        build_all: "glyphcraftMarks.buildAll" = "Build all {count}";
        /// Every letter of the font that can be built, not only those of the held letter.
        build_font: "glyphcraftMarks.buildFont" = "All {count} of the font";
        built: "glyphcraftMarks.built" = "{count} built, in every weight. Undo takes them out.";
        built_none: "glyphcraftMarks.builtNone" = "Nothing was built";
        /// `{place}` is a place such as Above.
        lack: "glyphcraftMarks.lack" = "Without {place}";
        lack_text: "glyphcraftMarks.lackText" = "Letters like them have it.";
        give: "glyphcraftMarks.give" = "Give it to all {count}";
        gave: "glyphcraftMarks.gave" = "{place} on {count} letters";
        /// `{count}` more marks or letters than there is room for.
        and_more: "glyphcraftMarks.andMore" = "+{count}";
        with_mark: "glyphcraftMarks.withMark" = "{letter} with {mark}";
        no_font_marks: "glyphcraftMarks.noFontMarks" = "The font has no marks yet";
        no_font_marks_text: "glyphcraftMarks.noFontMarksText" = "Add some in Glyphs: accents, vowel signs, points or tones.";
        add_letters: "glyphcraftMarks.addLetters" = "Go to Glyphs";
        normal: "glyphcraftMarks.normal" = "Normal";
        capitals: "glyphcraftMarks.capitals" = "For capitals";
        narrow: "glyphcraftMarks.narrow" = "Narrow";
        other: "glyphcraftMarks.other" = "Other forms";
        stacked: "glyphcraftMarks.stacked" = "Stacked";
        draw: "glyphcraftMarks.draw" = "Draw it";
        where_sits: "glyphcraftMarks.whereSits" = "Where it sits";
        used: "glyphcraftMarks.used" = "Part of these letters, all follow";
        unused: "glyphcraftMarks.unused" = "No letter is built with it.";
        not_drawn: "glyphcraftMarks.notDrawn" = "Not drawn yet.";
        start_from: "glyphcraftMarks.startFrom" = "Start from the normal one";
        stack: "glyphcraftMarks.stack" = "Stack it with";
        key_move: "glyphcraftMarks.keyMove" = "move the place";
        key_next: "glyphcraftMarks.keyNext" = "next letter";
        key_place: "glyphcraftMarks.keyPlace" = "next place";
        key_every: "glyphcraftMarks.keyEvery" = "this weight, every weight";
        key_find: "glyphcraftMarks.keyFind" = "find a letter";
        key_clean: "glyphcraftMarks.keyClean" = "only letters";
        key_walk: "glyphcraftMarks.keyWalk" = "walk";
        key_draw: "glyphcraftMarks.keyDraw" = "draw it";
        key_draw_place: "glyphcraftMarks.keyDrawPlace" = "draw";
    }
}

impl MarksWords {
    /// What a place is called: the usual names in words, any other as the font has it.
    pub fn place(&self, name: &str) -> String {
        if let Some(on) = name.strip_prefix('_').filter(|n| !n.is_empty()) {
            return fill(self.sits.as_str(), "place", &self.place(on));
        }
        let (plain, number) = match name.rsplit_once('_') {
            Some((plain, n)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => (plain, Some(n)),
            _ => (name, None),
        };
        let words = match plain {
            "top" => &self.top,
            "bottom" => &self.bottom,
            "center" => &self.center,
            "ogonek" => &self.ogonek,
            "topright" => &self.topright,
            "topleft" => &self.topleft,
            "bottomright" => &self.bottomright,
            "bottomleft" => &self.bottomleft,
            "right" => &self.right,
            "left" => &self.left,
            _ => return name.to_string(),
        };
        match number {
            Some(n) => format!("{} {n}", words.as_str()),
            None => words.as_str().to_string(),
        }
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "marks",
    title: |ui| Env::of(ui).words::<MarksWords>().title.as_str().to_string(),
    key: Some(Key::M),
    group: None,
    shows: |facts| facts.marks || facts.letters,
    make: || Box::new(Marks::default()),
};

/// How far one press moves a place, in units: plain, with Shift, with Alt.
const STEPS: [f64; 3] = [5.0, 20.0, 1.0];
/// How long after the last press a run of presses is one undo step, in seconds.
const RUN: f64 = 0.7;
/// The sizes of the letter, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 160.0..=1200.0;
const SIZE: f32 = 440.0;

/// What the middle shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Sheet,
    Spots,
    Table,
}

/// A coordinate one types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    Height,
    Across,
}

/// A place on its way: shown on the paper, not yet an undo step.
struct Change {
    held: Held,
    weight: usize,
    reach: Reach,
    dx: f64,
    dy: f64,
    how: How,
}

enum How {
    /// The pointer has the place.
    Drag,
    /// Arrow presses, the last one at `at` seconds.
    Presses { at: f64 },
}

/// The letters of a script without a place, and the state of the font they were looked up in.
struct Lack {
    known: Rc<Known>,
    spot: Arc<str>,
    script: Option<String>,
    list: Rc<Vec<Arc<str>>>,
}

/// The state of one instance of Marks.
pub struct Marks {
    pub mode: Mode,
    /// The place one holds.
    pub spot: Option<Arc<str>>,
    /// The one mark shown at the held place; all of them in pale without it.
    only: Option<Arc<str>>,
    pub reach: Reach,
    pub size: f32,
    pan: Pan,
    clean: bool,
    letters: Letters,
    keeper: Keeper,
    change: Option<Change>,
    /// The pointer took a place here, at this many points per unit.
    drag: Option<(Pos2, f32)>,
    /// The number on the paper that is being typed; `true` until the field has the keyboard.
    typing: Option<bool>,
    /// The letters without the held place, and what they were looked up for.
    lack: Option<Lack>,
    unbuilt: Option<(Rc<Known>, Rc<Vec<Unbuilt>>)>,
    /// So many letters were built: to be said in the next pass.
    built: Option<usize>,
    table: Table,
    sheet: Sheet,
    /// One came to Places from the sheet: Escape goes back there.
    back: bool,
}

impl Default for Marks {
    fn default() -> Self {
        Marks {
            mode: Mode::default(),
            spot: None,
            only: None,
            reach: Reach::default(),
            size: SIZE,
            pan: Pan::default(),
            clean: false,
            letters: Letters::default(),
            keeper: Keeper::default(),
            change: None,
            drag: None,
            typing: None,
            lack: None,
            unbuilt: None,
            built: None,
            table: Table::default(),
            sheet: Sheet::default(),
            back: false,
        }
    }
}

/// `text` with `{name}` filled in.
fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

/// Whether marks sit at anchors of this name: not where letters join, where a cursor stands or what a script reads.
fn for_marks(name: &str) -> bool {
    let plain = name.trim_start_matches('_');
    !(plain.is_empty() || name.starts_with(['*', '#']) || ["caret", "vcaret", "entry", "exit", "origin"].iter().any(|n| plain.starts_with(n)))
}

impl Marks {
    fn known(&mut self, cx: &PlaceCx<'_>) -> Option<Rc<Known>> {
        self.keeper.get(cx, cx.app.session.interaction().is_some())
    }

    /// The places of the held letter as they are now, also while one moves.
    fn spots(cx: &PlaceCx<'_>, known: &Known, weight: &Weight) -> Vec<Spot> {
        let mut spots = if cx.app.session.interaction().is_some() {
            known::live(&cx.view.doc.font, &known.data, weight, &cx.focus.glyph)
        } else {
            known.spots(weight, &cx.focus.glyph)
        };
        spots.retain(|s| for_marks(&s.name));
        spots
    }

    /// Keeps the held place one the letter has: the same on the next letter, else its first.
    fn sync(&mut self, spots: &[Spot]) {
        if self.change.is_none() && !self.spot.as_ref().is_some_and(|n| spots.iter().any(|s| s.name == *n)) {
            self.spot = spots.iter().find(|s| !s.name.starts_with('_')).or(spots.first()).map(|s| Arc::clone(&s.name));
            self.typing = None;
        }
    }

    /// Makes what is under way an undo step now, so that the next pass reads the font with it.
    fn finish(&mut self, cx: &mut PlaceCx<'_>) {
        cx.commit();
        self.settle();
    }

    fn label(text: &str, spot: &str, cx: &PlaceCx<'_>, words: &MarksWords) -> String {
        fill(&fill(text, "place", &words.place(spot)), "letter", &cx.view.doc.show(&cx.focus.glyph))
    }

    /// The held place stands `dx` and `dy` units off where it was when this drag or run of presses began.
    fn move_by(&mut self, dx: f64, dy: f64, how: How, cx: &mut PlaceCx<'_>, words: &MarksWords) {
        let Some(spot) = self.spot.clone() else { return };
        let label = Self::label(words.move_undo.as_str(), &spot, cx, words);
        if !self.goes_on(&spot, cx, matches!(how, How::Drag)) {
            if self.change.take().is_some() {
                cx.commit();
            }
            let Some(weight) = cx.view.weight().cloned() else { return };
            let held = edit::hold(&cx.view.doc.font, &weight, self.reach, &cx.focus.glyph, &spot);
            if held.at.is_empty() {
                return;
            }
            cx.begin(&label);
            self.change = Some(Change { held, weight: cx.focus.weight, reach: self.reach, dx: 0.0, dy: 0.0, how: How::Drag });
        }
        if let Some(change) = &mut self.change {
            (change.dx, change.dy) = (dx, dy);
            change.how = how;
            cx.preview(edit::shift(&change.held, dx, dy, &label));
        }
    }

    fn goes_on(&self, spot: &Arc<str>, cx: &PlaceCx<'_>, drag: bool) -> bool {
        self.change.as_ref().is_some_and(|c| {
            c.held.spot == *spot
                && c.held.glyph == cx.focus.glyph
                && c.weight == cx.focus.weight
                && c.reach == self.reach
                && matches!(c.how, How::Drag) == drag
        })
    }

    /// How far the run of presses that goes on has moved the held place.
    fn run(&self, cx: &PlaceCx<'_>) -> (f64, f64) {
        let on = self.spot.as_ref().is_some_and(|s| self.goes_on(s, cx, false));
        self.change.as_ref().filter(|_| on).map_or((0.0, 0.0), |c| (c.dx, c.dy))
    }

    /// Moves the held place to a coordinate that was typed; the other weights move by as much when the change goes to
    /// every weight.
    fn enter(&mut self, axis: Axis, text: &str, spots: &[Spot], cx: &mut PlaceCx<'_>, words: &MarksWords) {
        self.finish(cx);
        let Some(Entered::Value(to)) = links::read(text, Side::Left, |_| None) else { return };
        let Some(now) = self.spot.as_ref().and_then(|n| spots.iter().find(|s| s.name == *n)) else { return };
        let (dx, dy) = match axis {
            Axis::Height => (0.0, to - now.y),
            Axis::Across => (to - now.x, 0.0),
        };
        let Some(weight) = cx.view.weight().cloned() else { return };
        let held = edit::hold(&cx.view.doc.font, &weight, self.reach, &cx.focus.glyph, &now.name);
        if !held.at.is_empty() && (dx.abs() > 1e-6 || dy.abs() > 1e-6) {
            let label = Self::label(words.move_undo.as_str(), &now.name, cx, words);
            cx.edit(edit::shift(&held, dx, dy, &label));
        }
    }

    /// The units a press moves by.
    fn step(press: Press) -> f64 {
        let [plain, shift, alt] = STEPS;
        if press.mods.shift {
            shift
        } else if press.mods.alt {
            alt
        } else {
            plain
        }
    }

    /// The letters without the place `spot`; worked out once per change of the font.
    fn lacking(&mut self, known: &Rc<Known>, spot: &Arc<str>, glyph: &str) -> Rc<Vec<Arc<str>>> {
        let script = known.script(glyph);
        if let Some(lack) = &self.lack
            && Rc::ptr_eq(&lack.known, known)
            && lack.spot == *spot
            && lack.script == script
        {
            return Rc::clone(&lack.list);
        }
        let list = Rc::new(known.lacking(spot, script.as_ref()));
        self.lack = Some(Lack { known: Rc::clone(known), spot: Arc::clone(spot), script, list: Rc::clone(&list) });
        list
    }

    /// The letters with marks the font could have, at the weight it starts from; worked out once per change of the font.
    fn unbuilt(&mut self, known: &Rc<Known>, cx: &PlaceCx<'_>) -> Rc<Vec<Unbuilt>> {
        if let Some((seen, list)) = &self.unbuilt
            && Rc::ptr_eq(seen, known)
        {
            return Rc::clone(list);
        }
        let doc = &cx.view.doc;
        let list = Rc::new(doc.weights.get(doc.start).map(|w| ready::unbuilt(known, doc, w)).unwrap_or_default());
        self.unbuilt = Some((Rc::clone(known), Rc::clone(&list)));
        list
    }

    fn build(&mut self, names: &[&str], cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        cx.ask("built", "glyph.addGlyphs", json!({ "text": names.join(" "), "onExisting": "keep" }));
    }

    fn show(&mut self, mode: Mode, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.mode = mode;
        self.typing = None;
        self.back = false;
        self.table.follow();
        self.sheet.follow();
    }
}

impl Place for Marks {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { left: self.mode != Mode::Table, ..Parts::ALL }
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        let choices = [
            (Mode::Sheet, words.sheet.as_str(), words.sheet_tip.as_str()),
            (Mode::Spots, words.spots.as_str(), words.spots_tip.as_str()),
            (Mode::Table, words.table.as_str(), words.table_tip.as_str()),
        ];
        if let Some(mode) = kit::segments(ui, self.mode, &choices) {
            self.show(mode, cx);
        }
        if self.mode == Mode::Table {
            return;
        }
        if self.mode == Mode::Sheet {
            self.sheet_options(ui, cx, &words);
        } else if cx.view.doc.weights.len() > 1 {
            let choices = [
                (Reach::Weight, words.this_weight.as_str(), words.this_weight_tip.as_str()),
                (Reach::Every, words.every_weight.as_str(), words.every_weight_tip.as_str()),
            ];
            if let Some(reach) = kit::segments(ui, self.reach, &choices) {
                self.finish(cx);
                self.reach = reach;
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let track = if ui.available_width() < 200.0 { 72.0 } else { 120.0 };
            match self.mode {
                Mode::Sheet => kit::size_slider(ui, words.size.as_str(), &mut self.sheet.size, sheet::SIZES, track),
                _ => kit::size_slider(ui, words.size.as_str(), &mut self.size, SIZES, track),
            };
        });
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        if self.mode == Mode::Sheet {
            let words = Env::of(ui).words::<MarksWords>();
            self.languages(ui, cx, &words);
            return;
        }
        let held = Arc::clone(&cx.focus.glyph);
        if let Some(name) = self.letters.show(ui, &cx.view, cx.ink, &held, None) {
            self.finish(cx);
            cx.hold(&name);
        }
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        if let Some(count) = self.built.take() {
            cx.say(if count == 0 { words.built_none.as_str().to_string() } else { fill(words.built.as_str(), "count", &count.to_string()) });
        }
        let here = ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == canvas.id);
        self.clean = here && self.mode == Mode::Spots && cx.active && ui.input(|i| i.key_down(Key::Space)) && self.typing.is_none();
        match self.mode {
            Mode::Sheet => self.combinations_sheet(ui, cx, &words),
            Mode::Spots => {
                let sizes = Sizes { range: SIZES, usual: SIZE, actual: cx.view.em() as f32 };
                self.pan.read(ui, canvas, self.clean, &mut self.size, &sizes);
                self.paper(ui, canvas, cx, &words);
            }
            Mode::Table => self.marks_table(ui, cx, &words),
        }
        // A run of presses ends by itself.
        if let Some(Change { how: How::Presses { at }, .. }) = &self.change {
            let left = at + RUN - ui.input(|i| i.time);
            if left <= 0.0 {
                self.finish(cx);
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left + 0.01));
            }
        }
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        match self.mode {
            Mode::Sheet => self.combination_pane(ui, cx, &words),
            Mode::Spots => self.pane(ui, cx, &words),
            Mode::Table => self.table_pane(ui, cx, &words),
        }
    }

    fn weight_cluster(&self, view: &View, cx: &PlaceCx<'_>) -> Option<Cluster> {
        self.cluster(view, cx)
    }

    fn keys(&self, ui: &Ui, cx: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<MarksWords>();
        if self.mode == Mode::Table {
            return vec![Hint::new("← → ↑ ↓", words.key_walk.as_str()), Hint::new("Enter", words.key_draw.as_str())];
        }
        if self.mode == Mode::Sheet {
            return vec![
                Hint::new("← → ↑ ↓", words.key_walk.as_str()),
                Hint::new("Tab", words.key_right.as_str()),
                Hint::new("Q", words.key_letter.as_str()),
                Hint::new("W", words.key_mark.as_str()),
                Hint::new("/", words.key_language.as_str()),
            ];
        }
        let [_, shift, alt] = STEPS;
        let mut keys = vec![
            Hint::new("← → ↑ ↓", words.key_move.as_str()),
            Hint::new("Shift", number(shift)),
            Hint::new("Alt", number(alt)),
            Hint::new("Tab", words.key_next.as_str()),
            Hint::new("Q", words.key_place.as_str()),
        ];
        if cx.view.doc.weights.len() > 1 {
            keys.push(Hint::new("E", words.key_every.as_str()));
        }
        keys.extend([Hint::new("/", words.key_find.as_str()), Hint::new("Space", words.key_clean.as_str())]);
        keys.extend(pan::hints(ui, self.pan.moved()));
        keys.push(Hint::new("D", words.key_draw_place.as_str()));
        if self.back {
            keys.insert(0, Hint::new("Esc", words.key_back.as_str()));
        }
        keys
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods.command || press.mods.ctrl {
            return false;
        }
        if self.mode == Mode::Table {
            return self.table_key(press, cx);
        }
        if self.mode == Mode::Sheet {
            return self.sheet_key(press, cx);
        }
        if self.pan.key(press) {
            return true;
        }
        let words = Env::of(ui).words::<MarksWords>();
        match press.key {
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => {
                let by = Self::step(press);
                let (dx, dy) = match press.key {
                    Key::ArrowLeft => (-by, 0.0),
                    Key::ArrowRight => (by, 0.0),
                    Key::ArrowUp => (0.0, by),
                    _ => (0.0, -by),
                };
                let run = self.run(cx);
                let at = cx.now();
                self.move_by(run.0 + dx, run.1 + dy, How::Presses { at }, cx, &words);
            }
            Key::Tab => {
                let by = if press.mods.shift { -1 } else { 1 };
                let order = Rc::clone(&cx.view.doc.order);
                if let Some(next) = self.letters.next(&order, &cx.focus.glyph, by) {
                    self.finish(cx);
                    cx.hold(&next);
                }
            }
            Key::Q => {
                self.finish(cx);
                let Some(known) = self.known(cx) else { return true };
                let Some(weight) = cx.view.weight().cloned() else { return true };
                let spots = Self::spots(cx, &known, &weight);
                let at = self.spot.as_ref().and_then(|n| spots.iter().position(|s| s.name == *n));
                let next = at.map_or(0, |at| (at + 1) % spots.len().max(1));
                self.spot = spots.get(next).map(|s| Arc::clone(&s.name));
                self.only = None;
            }
            Key::E if cx.view.doc.weights.len() > 1 => {
                self.finish(cx);
                self.reach = if self.reach == Reach::Every { Reach::Weight } else { Reach::Every };
            }
            Key::Slash => self.letters.focus_find = true,
            // Held down it shows only the letters; it does nothing by itself.
            Key::Space => {}
            Key::Escape if self.change.is_some() => {
                self.change = None;
                cx.cancel();
            }
            Key::Escape if self.back => self.show(Mode::Sheet, cx),
            _ => return false,
        }
        true
    }

    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.back = false;
        if let Some(spot) = at.get("spot").and_then(Value::as_str) {
            self.mode = Mode::Spots;
            self.spot = Some(spot.into());
        }
        match at.get("page").and_then(Value::as_str) {
            Some("marks") => self.mode = Mode::Table,
            Some("places") => self.mode = Mode::Spots,
            Some("combinations") => self.mode = Mode::Sheet,
            _ => {
                // A letter one comes with is looked at with its places.
                let mark = cx.view.doc.order.entry(&cx.focus.glyph).is_some_and(|e| e.kind == Kind::Mark);
                if at.get("glyph").is_some() && !mark {
                    self.mode = Mode::Spots;
                }
            }
        }
        self.typing = None;
        self.table.follow();
        self.sheet.follow();
    }

    fn clean(&self) -> bool {
        self.clean
    }

    fn view(&mut self, what: Move, _: &mut PlaceCx<'_>) -> bool {
        let spots = self.mode == Mode::Spots;
        if spots {
            self.pan.ask(what);
        }
        spots
    }

    fn settle(&mut self) {
        self.change = None;
        self.drag = None;
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, _: &mut PlaceCx<'_>) {
        if tag == "built"
            && let Ok(reply) = out
        {
            self.built = Some(reply.get("composed").and_then(Value::as_array).map_or(0, Vec::len));
        }
    }

    fn returns(&self) -> bool {
        true
    }

    fn save(&self) -> Value {
        let page = match self.mode {
            Mode::Sheet => "combinations",
            Mode::Spots => "places",
            Mode::Table => "marks",
        };
        json!({ "page": page, "size": self.size, "everyWeight": self.reach == Reach::Every, "sheet": self.sheet.save() })
    }

    fn restore(&mut self, state: &Value) {
        self.mode = match state.get("page").and_then(Value::as_str) {
            Some("marks") => Mode::Table,
            Some("places") => Mode::Spots,
            _ => Mode::Sheet,
        };
        if let Some(sheet) = state.get("sheet") {
            self.sheet.restore(sheet);
        }
        if state.get("everyWeight").and_then(Value::as_bool) == Some(true) {
            self.reach = Reach::Every;
        }
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
    }
}

#[cfg(test)]
mod tests;
