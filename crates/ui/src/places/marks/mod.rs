//! Marks: where accents, vowel signs, points and tones sit on their letters.
//!
//! | Module | Holds |
//! |---|---|
//! | [`known`] | what the font knows: the anchors of every letter, which marks sit there, which letters lack one |
//! | [`sheet`] | the overview: every letter with every mark, or what a language writes |
//! | [`grid`] | which letters and marks the overview has |
//! | [`combination`] | the right pane of the overview: the held combination and what holds it |
//! | [`one`] | one combination, large: its mark is moved there, and the letters that change with it show beside it |
//! | [`stand`] | a combination taken apart, what holds each mark, and which letters a move changes |
//! | [`grip`] | the hand on a mark and the numbers beside it |
//! | [`badge`] | states in short: an icon with a number |
//! | [`gaps`] | the letters without an anchor their kin have, and the letters with marks that can be built |
//! | [`dots`] | letters that keep their dot under a mark above |
//! | [`edit`] | the commands that move, give and take an anchor |
//! | [`ready`] | letters with marks that have a code of their own and that the font could have |
//! | [`table`] | the marks themselves, each with its forms |
//! | [`shaped`] | combinations as a line of text shows them, laid out at any weight |
//! | [`looked`] | the combinations one has looked at |
//!
//! Everything shown comes from the font: its letters, its marks and the anchors that join them, whatever the script.

pub mod badge;
pub mod combination;
pub mod dots;
pub mod edit;
pub mod gaps;
pub mod grid;
pub mod grip;
pub mod known;
pub mod looked;
pub mod one;
pub mod ready;
pub mod shaped;
pub mod sheet;
pub mod stand;
pub mod table;

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Color32, Key, Pos2, Response, Ui, vec2};
use serde_json::{Value, json};

use self::edit::Reach;
use self::gaps::Gaps;
use self::known::{Keeper, Known, Put};
use self::one::{One, STEPS};
use self::ready::Unbuilt;
use self::sheet::Sheet;
use self::stand::Side;
use self::table::Table;
use super::kit::{self, Hint, number};
use super::properties::{Of, Properties, Thing};
use super::shared::line::{Cluster, Stage};
use super::shared::pan::{self, Move, Pan, Sizes};
use super::shared::store::View;
use super::tokens::{Look, font, gap, size};
use super::{Parts, Place, PlaceCx, PlaceDef, Press};

craft::ui::words! {
    /// The words of Marks.
    pub struct MarksWords {
        /// The place's name in the bar.
        title: "glyphcraftMarks.title" = "Marks";
        sheet: "glyphcraftMarks.sheet" = "Combinations";
        sheet_tip: "glyphcraftMarks.sheetTip" = "Every glyph with every mark";
        script: "glyphcraftMarks.script" = "Script";
        lowercase: "glyphcraftMarks.lowercase" = "Lowercase";
        uppercase: "glyphcraftMarks.uppercase" = "Capitals";
        /// How a letter that joins stands in a word.
        alone: "glyphcraftMarks.alone" = "Alone";
        start: "glyphcraftMarks.start" = "Start";
        middle: "glyphcraftMarks.middle" = "Middle";
        end: "glyphcraftMarks.end" = "End";
        /// The choice of a mark every letter of the sheet carries already.
        first_name: "glyphcraftMarks.firstName" = "First mark";
        no_first: "glyphcraftMarks.noFirst" = "One mark";
        first: "glyphcraftMarks.first" = "On top of: {mark}";
        find_language: "glyphcraftMarks.findLanguage" = "Find a language";
        this_font: "glyphcraftMarks.thisFont" = "Whole font";
        /// `{count}` letters a language needs and the font has not.
        lacking: "glyphcraftMarks.lacking" = "{count} letters missing";
        lacking_one: "glyphcraftMarks.lackingOne" = "1 letter missing";
        /// `{count}` combinations of the table have a mark without an anchor to sit at.
        no_places: "glyphcraftMarks.noPlaces" = "{count} lack an anchor";
        no_places_one: "glyphcraftMarks.noPlacesOne" = "1 lacks an anchor";
        /// `{count}` combinations of the table show the dot of i or j under a mark above.
        dots: "glyphcraftMarks.dots" = "{count} keep their dot";
        dots_one: "glyphcraftMarks.dotsOne" = "1 keeps its dot";
        keeps_dot: "glyphcraftMarks.keepsDot" = "keeps its dot";
        take_dots: "glyphcraftMarks.takeDots" = "Take the dots off";
        /// The last row of a search: `{count}` more languages have the sought name.
        no_marks_in: "glyphcraftMarks.noMarksIn" = "+{count} without marks";
        looked: "glyphcraftMarks.looked" = "{seen} / {count}";
        /// The font takes the letter and the mark apart: nobody writes them together.
        unwritten: "glyphcraftMarks.unwritten" = "not written so";
        no_place: "glyphcraftMarks.noPlace" = "no anchor";
        anchor_tip: "glyphcraftMarks.anchorTip" = "Point where a mark attaches to a base glyph";
        /// Letter and mark have their anchors, and the font's features do not use them.
        no_rule: "glyphcraftMarks.noRule" = "not in the features";
        not_there: "glyphcraftMarks.notThere" = "not in the font";
        unshaped: "glyphcraftMarks.unshaped" = "Shown without the font's features: {reason}";
        give_one: "glyphcraftMarks.giveOne" = "Add Anchor";
        build_one: "glyphcraftMarks.buildOne" = "Build it";
        in_words: "glyphcraftMarks.inWords" = "In words";
        key_right: "glyphcraftMarks.keyRight" = "looks right, next";
        key_language: "glyphcraftMarks.keyLanguage" = "find a language";
        key_back: "glyphcraftMarks.keyBack" = "all combinations";
        missing: "glyphcraftMarks.missing" = "Missing";
        missing_tip: "glyphcraftMarks.missingTip" = "Missing anchors and glyphs";
        nothing_missing: "glyphcraftMarks.nothingMissing" = "Nothing missing";
        /// The way back from one combination to the sheet of all.
        all: "glyphcraftMarks.all" = "All combinations";
        previous: "glyphcraftMarks.previous" = "Previous";
        next: "glyphcraftMarks.next" = "Next";
        /// What a move of the mark goes to: the names of three pictures. `{mark}` is a name such as Acute accent.
        only: "glyphcraftMarks.only" = "Only {letter}";
        everywhere: "glyphcraftMarks.everywhere" = "{mark} on every glyph";
        all_above: "glyphcraftMarks.allAbove" = "All marks above {letter}";
        all_below: "glyphcraftMarks.allBelow" = "All marks below {letter}";
        all_here: "glyphcraftMarks.allHere" = "These marks on {letter}";
        /// The three moves in the Edit menu, and going back to the anchors.
        undo_letter: "glyphcraftMarks.undoLetter" = "Move the Marks on {letter}";
        undo_mark: "glyphcraftMarks.undoMark" = "Move the {mark} on Every Glyph";
        undo_follow: "glyphcraftMarks.undoFollow" = "Link {letter} to the Anchors";
        undo_only: "glyphcraftMarks.undoOnly" = "Move the {mark} in {letter}";
        not_here: "glyphcraftMarks.notHere" = "No anchor here";
        one_drawing: "glyphcraftMarks.oneDrawing" = "One drawing";
        moves: "glyphcraftMarks.moves" = "Moves";
        these_change: "glyphcraftMarks.theseChange" = "Linked glyphs";
        key_what: "glyphcraftMarks.keyWhat" = "what moves";
        key_other: "glyphcraftMarks.keyOther" = "next mark";
        key_open: "glyphcraftMarks.keyOpen" = "move the mark";
        table: "glyphcraftMarks.table" = "The marks";
        table_tip: "glyphcraftMarks.tableTip" = "Each mark with its forms";
        size: "glyphcraftMarks.size" = "Size of the glyph";
        this_weight: "glyphcraftMarks.thisWeight" = "This weight";
        this_weight_tip: "glyphcraftMarks.thisWeightTip" = "Move in this weight";
        every_weight: "glyphcraftMarks.everyWeight" = "Every weight";
        every_weight_tip: "glyphcraftMarks.everyWeightTip" = "Move in every weight";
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
        height: "glyphcraftMarks.height" = "Height";
        across: "glyphcraftMarks.across" = "Off the middle";
        /// `{place}` is a place such as Above, `{letter}` a letter.
        added: "glyphcraftMarks.added" = "Anchor on {letter}: {place}";
        remove: "glyphcraftMarks.remove" = "Remove Anchor";
        removed: "glyphcraftMarks.removed" = "Take the anchor off {letter}: {place}";
        unbuilt: "glyphcraftMarks.unbuilt" = "Can be built";
        build_all: "glyphcraftMarks.buildAll" = "Build all {count}";
        built: "glyphcraftMarks.built" = "{count} built";
        built_none: "glyphcraftMarks.builtNone" = "Nothing built";
        /// `{place}` is a place such as Above.
        lack: "glyphcraftMarks.lack" = "No anchor: {place}";
        give: "glyphcraftMarks.give" = "Add to all {count}";
        gave: "glyphcraftMarks.gave" = "Anchor on {count} glyphs: {place}";
        gave_one: "glyphcraftMarks.gaveOne" = "Anchor on 1 glyph: {place}";
        /// `{count}` more marks or letters than there is room for.
        and_more: "glyphcraftMarks.andMore" = "+{count}";
        no_font_marks: "glyphcraftMarks.noFontMarks" = "No marks";
        no_font_places: "glyphcraftMarks.noFontPlaces" = "No anchors";
        /// Shown in a font none of whose marks sits on a letter, above the button for the next step.
        what_accents_are: "glyphcraftMarks.whatAccentsAre" = "An accented letter is a base glyph and a mark.";
        draw_first: "glyphcraftMarks.drawFirst" = "Draw an acute accent";
        /// `{mark}` is a name such as Acute accent.
        draw_one: "glyphcraftMarks.drawOne" = "Draw: {mark}";
        usual_places: "glyphcraftMarks.usualPlaces" = "Add usual anchors";
        add_letters: "glyphcraftMarks.addLetters" = "Go to Glyphs";
        to_features: "glyphcraftMarks.toFeatures" = "Go to Features";
        normal: "glyphcraftMarks.normal" = "Normal";
        capitals: "glyphcraftMarks.capitals" = "For capitals";
        narrow: "glyphcraftMarks.narrow" = "Narrow";
        other: "glyphcraftMarks.other" = "Other forms";
        stacked: "glyphcraftMarks.stacked" = "Stacked";
        draw: "glyphcraftMarks.draw" = "Draw it";
        where_sits: "glyphcraftMarks.whereSits" = "Where it sits";
        used: "glyphcraftMarks.used" = "Linked glyphs";
        not_drawn: "glyphcraftMarks.notDrawn" = "Not drawn";
        start_from: "glyphcraftMarks.startFrom" = "Copy the normal one";
        stack: "glyphcraftMarks.stack" = "Stack it with";
        key_move: "glyphcraftMarks.keyMove" = "move the mark";
        key_every: "glyphcraftMarks.keyEvery" = "every weight";
        key_clean: "glyphcraftMarks.keyClean" = "only glyphs";
        key_walk: "glyphcraftMarks.keyWalk" = "walk";
        key_draw: "glyphcraftMarks.keyDraw" = "draw it";
    }
}

impl MarksWords {
    /// A mark that sits at the anchor `name`, where its name is not one of the usual ones.
    pub fn sign<'k>(&self, known: &'k Known, name: &str) -> Option<&'k Arc<str>> {
        let plain = name.trim_start_matches('_');
        known.sign(name).filter(|_| self.place(plain) == plain)
    }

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
    shows: true,
    make: || Box::new(Marks::default()),
};

/// How long after the last press a run of presses is one undo step, in seconds.
const RUN: f64 = 0.7;
/// The sizes of the letter, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 160.0..=1200.0;
const SIZE: f32 = 440.0;

/// What the middle shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Every letter with every mark.
    #[default]
    Sheet,
    /// One of these combinations, large.
    One,
    Gaps,
    Table,
}

/// The state of one instance of Marks.
pub struct Marks {
    properties: Properties,
    pub mode: Mode,
    pub reach: Reach,
    pub size: f32,
    pan: Pan,
    clean: bool,
    keeper: Keeper,
    one: One,
    gaps: Gaps,
    unbuilt: Option<(Rc<Known>, Rc<Vec<Unbuilt>>)>,
    /// So many letters were built: to be said in the next pass.
    built: Option<usize>,
    table: Table,
    sheet: Sheet,
}

impl Default for Marks {
    fn default() -> Self {
        Marks {
            properties: Properties::default(),
            mode: Mode::default(),
            reach: Reach::default(),
            size: SIZE,
            pan: Pan::default(),
            clean: false,
            keeper: Keeper::default(),
            one: One::default(),
            gaps: Gaps::default(),
            unbuilt: None,
            built: None,
            table: Table::default(),
            sheet: Sheet::default(),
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

/// Quiet words over the width of the pane, on as many lines as they take.
fn note(ui: &mut Ui, text: &str) {
    let look = Look::of(ui);
    let galley = ui.painter().layout(text.to_string(), font(size::SMALL), look.quiet, ui.available_width());
    let rect = ui.allocate_space(vec2(ui.available_width(), galley.size().y + gap::S)).1;
    ui.painter().galley(rect.min, galley, look.quiet);
}

/// Draws glyphs that stand together, `scale` points per unit, their origin at `at`.
fn draw(ui: &Ui, cx: &PlaceCx<'_>, puts: &[Put], at: Pos2, scale: f32, colour: Color32) {
    let stage = Stage { origin: at, scale };
    for put in puts {
        cx.ink.letter(ui.painter(), &cx.view.get(&put.name), stage.point(put.dx, put.dy), scale, colour);
    }
}

impl Marks {
    fn known(&mut self, cx: &PlaceCx<'_>) -> Option<Rc<Known>> {
        self.keeper.get(cx, cx.app.session.interaction().is_some())
    }

    /// Makes what is under way an undo step now, so that the next pass reads the font with it.
    fn finish(&mut self, cx: &mut PlaceCx<'_>) {
        self.close(cx);
        self.one.hand.drop_it();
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

    /// Changes what the middle shows. A combination that is open stays the held one even if the sheet has no cell for it.
    fn turn(&mut self, mode: Mode) {
        self.mode = mode;
        self.sheet.single = mode == Mode::One;
        self.one.numbers.close();
    }

    fn show(&mut self, mode: Mode, cx: &mut PlaceCx<'_>) {
        if self.mode == Mode::One && mode == Mode::Sheet {
            self.overview(cx);
            return;
        }
        self.finish(cx);
        self.turn(mode);
        self.table.follow();
        self.sheet.follow();
    }

    /// Opens a combination that shows the anchor `spot` of the held glyph: the letter with the first mark that sits
    /// there, or for the anchor of a mark a letter it sits on. An accent that stands alone is shown among the marks.
    /// `false` when there is nothing to show.
    fn open_spot(&mut self, spot: &str, cx: &mut PlaceCx<'_>) -> bool {
        let Some(known) = self.known(cx) else { return false };
        let Some(weight) = cx.view.weight().cloned() else { return false };
        let held = Arc::clone(&cx.focus.glyph);
        if let Some(on) = spot.strip_prefix('_') {
            if known.marks.contains(&held) && !known.typed_after(&held) {
                self.show(Mode::Table, cx);
                return true;
            }
            let Some(letter) = known.carrier(&held, on) else { return false };
            self.open_these(&[letter, held], Side::Mark, cx);
            return true;
        }
        let sitting = known.sitting(&weight, &held, spot);
        let Some(mark) = known.shown_with(sitting.iter().map(|p| &p.name)).cloned() else { return false };
        // A mark that carries another one stands on a letter itself.
        let below = known.stands_on(&held).then(|| known.places(&held)).and_then(|own| {
            let mut own: Vec<&str> = own.iter().filter_map(|n| n.strip_prefix('_')).collect();
            own.sort_unstable();
            own.iter().find_map(|at| known.carrier(&held, at))
        });
        let names: Vec<Arc<str>> = below.into_iter().chain([held, mark]).collect();
        self.open_these(&names, Side::Letter, cx);
        true
    }
}

impl Place for Marks {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { left: self.mode == Mode::Sheet, right: self.mode != Mode::Gaps, ..Parts::ALL }
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        let choices = [
            (Mode::Sheet, words.sheet.as_str(), words.sheet_tip.as_str()),
            (Mode::Gaps, words.missing.as_str(), words.missing_tip.as_str()),
            (Mode::Table, words.table.as_str(), words.table_tip.as_str()),
        ];
        // One combination belongs to the sheet it stands in.
        let now = if self.mode == Mode::One { Mode::Sheet } else { self.mode };
        if let Some(mode) = kit::segments(ui, now, &choices) {
            self.show(mode, cx);
        }
        match self.mode {
            Mode::Sheet => self.sheet_options(ui, cx, &words),
            Mode::One => self.one_options(ui, cx, &words),
            Mode::Gaps | Mode::Table => return,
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
        let words = Env::of(ui).words::<MarksWords>();
        self.languages(ui, cx, &words);
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        if let Some(count) = self.built.take() {
            cx.say(if count == 0 { words.built_none.as_str().to_string() } else { fill(words.built.as_str(), "count", &count.to_string()) });
        }
        self.clean = self.mode == Mode::One && cx.active && ui.input(|i| i.key_down(Key::Space)) && one::rests(ui, canvas, &self.one);
        match self.mode {
            Mode::Sheet => self.combinations_sheet(ui, cx, &words),
            Mode::One => {
                let sizes = Sizes { range: SIZES, usual: SIZE, actual: cx.view.em() as f32 };
                self.pan.read(ui, canvas, self.clean, &mut self.size, &sizes);
                self.one_paper(ui, canvas, cx, &words);
            }
            Mode::Gaps => self.gaps_page(ui, cx, &words),
            Mode::Table => self.marks_table(ui, cx, &words),
        }
        // A run of presses ends by itself.
        if let Some(at) = self.one.pressed() {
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
            Mode::One => {
                let thing = self.opened(cx).and_then(|open| Some(Thing::Mark(open.mark()?))).unwrap_or(Thing::Master);
                if !self.properties.show_in_pane(ui, &mut Of::new(&thing), cx) {
                    self.one_pane(ui, cx, &words);
                }
            }
            Mode::Gaps => {}
            Mode::Table => self.table_pane(ui, cx, &words),
        }
    }

    fn weight_cluster(&self, view: &View, cx: &PlaceCx<'_>) -> Option<Cluster> {
        self.cluster(view, cx)
    }

    fn keys(&self, ui: &Ui, cx: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<MarksWords>();
        let walk = Hint::new("← → ↑ ↓", words.key_walk.as_str());
        match self.mode {
            Mode::Gaps => return Vec::new(),
            Mode::Table => return vec![walk, Hint::new("Enter", words.key_draw.as_str())],
            Mode::Sheet => {
                return vec![
                    walk,
                    Hint::new("Tab", words.key_right.as_str()),
                    Hint::new("Enter", words.key_open.as_str()),
                    Hint::new("/", words.key_language.as_str()),
                ];
            }
            Mode::One => {}
        }
        let [_, shift, alt] = STEPS;
        let mut keys = vec![
            Hint::new("Esc", words.key_back.as_str()),
            Hint::new("← → ↑ ↓", words.key_move.as_str()),
            Hint::new("Shift", number(shift)),
            Hint::new("Alt", number(alt)),
            Hint::new("Tab", words.key_right.as_str()),
            Hint::new("Q", words.key_what.as_str()),
        ];
        if self.sheet.held.len() > 2 {
            keys.push(Hint::new("W", words.key_other.as_str()));
        }
        if cx.view.doc.weights.len() > 1 {
            keys.push(Hint::new("E", words.key_every.as_str()));
        }
        keys.push(Hint::new("Space", words.key_clean.as_str()));
        keys.extend(pan::hints(ui, self.pan.moved()));
        keys
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods.command || press.mods.ctrl {
            return false;
        }
        match self.mode {
            Mode::Sheet => self.sheet_key(press, cx),
            Mode::One => {
                let words = Env::of(ui).words::<MarksWords>();
                self.one_key(press, cx, &words)
            }
            Mode::Gaps => false,
            Mode::Table => self.table_key(press, cx),
        }
    }

    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        let text = |name: &str| at.get(name).and_then(Value::as_str);
        if text("spot").is_some_and(|spot| self.open_spot(spot, cx)) {
            return;
        }
        match text("page") {
            Some("marks") => self.show(Mode::Table, cx),
            Some("missing") => self.show(Mode::Gaps, cx),
            Some("one") => self.turn_to_one(None, None, cx),
            Some("combinations") => self.show(Mode::Sheet, cx),
            _ => {
                let held = Arc::clone(&cx.focus.glyph);
                let Some(known) = self.known(cx) else { return };
                let stays = match self.mode {
                    Mode::Table => known.marks.contains(&held),
                    // Back from Edit with a glyph of the combination.
                    Mode::One => self.sheet.has(&known, &held),
                    Mode::Sheet | Mode::Gaps => false,
                };
                // Without a letter one comes back to what one left.
                if !stays && at.get("glyph").is_some() {
                    self.show(Mode::Sheet, cx);
                }
            }
        }
        self.table.follow();
        self.sheet.follow();
    }

    fn clean(&self) -> bool {
        self.clean
    }

    fn view(&mut self, what: Move, _: &mut PlaceCx<'_>) -> bool {
        let one = self.mode == Mode::One;
        if one {
            self.pan.ask(what);
        }
        one
    }

    fn settle(&mut self) {
        self.one.settle();
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if tag == table::FIRST && out.is_ok() {
            self.first_added(cx);
        }
        if tag == "built"
            && let Ok(reply) = out
        {
            self.built = Some(reply.get("composed").and_then(Value::as_array).map_or(0, Vec::len));
        }
    }

    fn returns(&self) -> bool {
        true
    }

    fn leads(&self) -> Value {
        self.lead()
    }

    fn save(&self) -> Value {
        let page = match self.mode {
            Mode::Sheet | Mode::One => "combinations",
            Mode::Gaps => "missing",
            Mode::Table => "marks",
        };
        json!({ "page": page, "size": self.size, "everyWeight": self.reach == Reach::Every, "sheet": self.sheet.save() })
    }

    fn restore(&mut self, state: &Value) {
        self.turn(match state.get("page").and_then(Value::as_str) {
            Some("marks") => Mode::Table,
            Some("missing") => Mode::Gaps,
            _ => Mode::Sheet,
        });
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

    fn work(&self) -> Vec<(&'static str, Value)> {
        vec![("marks.looked", self.sheet.looked.write())]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if part == "marks.looked" {
            self.sheet.looked.read(value);
        }
    }
}

#[cfg(test)]
mod tests;
