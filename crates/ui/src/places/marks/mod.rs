//! Marks: where accents, vowel signs, points and tones sit on their base glyphs (cards N1 to N3 and P27).
//!
//! One chooses a mark at the left and sees it on every base glyph, or a base glyph and sees every mark on it. The anchor
//! of a base glyph is dragged in its cell; a cell whose base glyph lacks the anchor shows a plus.
//!
//! | Module | Holds |
//! |---|---|
//! | [`known`] | what the font knows: the anchors of every glyph, which marks sit there, which glyphs lack one |
//! | [`cells`] | which mark stands on which base glyph |
//! | `page` | the grid in the middle |
//! | `list` | the left pane |
//! | [`edit`] | the commands that move, give and take an anchor |
//! | [`ready`] | letters and marks the font could have |
//!
//! Everything shown comes from the font: its glyphs, its marks and the anchors that join them, whatever the script.

pub mod cells;
pub mod edit;
pub mod known;
mod list;
mod page;
pub mod ready;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::keymap::{Chord, Key as CKey, Mods};
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Key, Response, Ui, vec2};
use glyphcraft_engine::font_changes::FontChange;
use serde_json::{Value, json};

use self::cells::{By, Cell, Head, Lacking};
use self::edit::Grab;
use self::known::{Keeper, Known, at_part, live, put_on, shared};
use self::ready::{MissingMark, Unbuilt};
use super::edit::drawing::{change_every, several};
use super::follow::{Made, Then};
use super::kit::panel::{self, IconButton, Number, Slider, Turn};
use super::kit::{self, Icon};
use super::properties::{Of, Thing, p27_mark};
use super::shared::line::Cluster;
use super::shared::store::WeightKey;
use super::shared::weights::Weight;
use super::tokens::{Look, part};
use super::{Parts, Place, PlaceCx, PlaceDef, Press, Seen};
use crate::app::carry::Names;
use crate::app::notices::counted;

craft::ui::words! {
    /// The words of Marks.
    pub struct MarksWords {
        /// The place's name in the bar, of the left pane and of its first segment.
        title: "glyphcraftMarks.title" = "Marks";
        bases: "glyphcraftMarks.bases" = "Base glyphs";
        menu: "glyphcraftMarks.menu" = "Panel Menu";
        find_mark: "glyphcraftMarks.findMark" = "Find mark";
        find_glyph: "glyphcraftMarks.findGlyph" = "Find glyph";
        set_anchors: "glyphcraftMarks.setAnchors" = "Set Default Anchors";
        add_missing: "glyphcraftMarks.addMissing" = "Add Missing Marks…";
        build: "glyphcraftMarks.build" = "Create Composites";
        take_dots: "glyphcraftMarks.takeDots" = "Take the Dots Off";
        add_mark: "glyphcraftMarks.addMark" = "Add Mark…";
        delete_mark: "glyphcraftMarks.deleteMark" = "Delete Mark";
        missing_anchors: "glyphcraftMarks.missingAnchors" = "Missing anchors";
        no_anchor: "glyphcraftMarks.noAnchor" = "No anchor";
        add_count: count "glyphcraftMarks.addCount" = "Add {n} Glyph" | "Add {n} Glyphs";
        cancel: "glyphcraftMarks.cancel" = "Cancel";
        properties: "glyphcraftMarks.properties" = "Properties";
        all: "glyphcraftMarks.all" = "All";
        show_anchors: "glyphcraftMarks.showAnchors" = "Show anchors";
        all_masters: "glyphcraftMarks.allMasters" = "Show All Masters";
        every_master: "glyphcraftMarks.everyMaster" = "Edit All Masters";
        size: "glyphcraftMarks.size" = "Glyph size";
        reset: "glyphcraftMarks.reset" = "Reset";
        uppercase: "glyphcraftMarks.uppercase" = "Uppercase";
        lowercase: "glyphcraftMarks.lowercase" = "Lowercase";
        letters: "glyphcraftMarks.letters" = "Other letters";
        marks: "glyphcraftMarks.marks" = "Marks";
        /// A cell of the grid: `{mark}` on `{letter}`.
        on: template "glyphcraftMarks.on" = "{mark} on {letter}";
        /// The same on one part of a ligature, whose anchor there is `{place}`.
        on_part: template "glyphcraftMarks.onPart" = "{mark} on {letter}, {place}";
        /// The anchor `{place}` of `{letter}`.
        anchor_on: template "glyphcraftMarks.anchorOn" = "Anchor {place} on {letter}";
        give_one: "glyphcraftMarks.giveOne" = "Add Anchor";
        move_anchor: "glyphcraftMarks.moveAnchor" = "Move Anchor";
        edit_cell: "glyphcraftMarks.editCell" = "Edit Glyph";
        add_case: "glyphcraftMarks.addCase" = "Add Uppercase Form";
        remove_anchor: "glyphcraftMarks.removeAnchor" = "Delete Anchor";
        nothing_missing: "glyphcraftMarks.nothingMissing" = "Nothing missing";
        no_font_marks: "glyphcraftMarks.noFontMarks" = "No marks";
        no_font_places: "glyphcraftMarks.noFontPlaces" = "No anchors";
        built: count "glyphcraftMarks.built" = "{n} built" | "{n} built";
        built_none: "glyphcraftMarks.builtNone" = "Nothing built";
        /// After Add Uppercase Form: `{mark}` is the new form, and so many capitals are built with it now.
        taken: count "glyphcraftMarks.taken" = "{n} glyph uses {mark}" | "{n} glyphs use {mark}";
        /// `{taken}` is the line above; so many capitals are locked and keep the plain mark.
        left_locked: count "glyphcraftMarks.leftLocked" = "{taken}, {n} locked" | "{taken}, {n} locked";
        /// The sections of Properties.
        anchor_section: "glyphcraftMarks.anchorSection" = "Anchor on {glyph}";
        marks_section: "glyphcraftMarks.marksSection" = "Marks on {glyph}";
        horizontal: "glyphcraftMarks.horizontal" = "Horizontal position";
        vertical: "glyphcraftMarks.vertical" = "Vertical position";
        edit_glyph: "glyphcraftMarks.editGlyph" = "Edit Glyph {glyph}";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "marks",
    title: |ui| Env::of(ui).words::<MarksWords>().title.as_str().to_string(),
    key: Some(Key::M),
    shows: true,
    make: || Box::new(Marks::default()),
};

/// The undo step of an anchor that moves.
const MOVE_ANCHOR: &str = "Move Anchor";
/// The sizes of the glyphs in the grid, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 24.0..=240.0;
const SIZE: f32 = 72.0;
/// The line between two groups of the bar.
const LINE: f32 = 18.0;
const COMMON: [f64; 5] = [36.0, 48.0, 72.0, 96.0, 144.0];
/// The keys read here: Set Default Anchors goes to all glyphs and not to the held one, and Edit All Masters.
const CLAIMS: &[Chord] = &[Chord::new(Mods::CMD, CKey::U), Chord::new(Mods { shift: true, ..Mods::CMD }, CKey::E)];
/// How far an arrow moves an anchor with Shift.
const FAR: f64 = 10.0;

/// The name of a glyph without its forms: `uni0650` for `uni0650.small`.
fn stem(name: &str) -> &str {
    name.split_once('.').map_or(name, |(stem, _)| if stem.is_empty() { name } else { stem })
}

/// Whether marks sit at anchors of this name: not where letters join, where a cursor stands or what a script reads.
fn for_marks(name: &str) -> bool {
    let plain = name.trim_start_matches('_');
    !(plain.is_empty() || name.starts_with(['*', '#']) || ["caret", "vcaret", "entry", "exit", "origin"].iter().any(|n| plain.starts_with(n)))
}

/// How long the list `key` of a reply is.
fn length(reply: &Value, key: &str) -> usize {
    reply.get(key).and_then(Value::as_array).map_or(0, Vec::len)
}

/// Edit All Masters, the switch of Edit: a change goes to every master.
pub fn every_master(cx: &mut PlaceCx<'_>) -> bool {
    several(cx) && cx.old_window().view.display.match_when_editing
}

/// The marks one is about to add.
struct Adding {
    rows: Vec<AddRow>,
}

struct AddRow {
    code: u32,
    name: Arc<str>,
    on: bool,
}

impl Adding {
    fn of(missing: Vec<MissingMark>) -> Adding {
        Adding { rows: missing.into_iter().map(|m| AddRow { code: m.code, name: m.name, on: true }).collect() }
    }
}

/// What the cells were worked out from.
#[derive(PartialEq)]
struct Asked {
    by: By,
    chosen: Arc<str>,
    only_missing: bool,
    weight: WeightKey,
}

/// The selected cell: its base glyph, its mark, and the part of a ligature.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Held {
    base: Arc<str>,
    mark: Arc<str>,
    part: Option<usize>,
}

type Groups = Rc<Vec<(Head, Vec<Cell>)>>;
type Bases = Rc<Vec<(Head, Vec<Arc<str>>)>>;
type Counts = (WeightKey, HashMap<Arc<str>, usize>);

/// The state of one instance of Marks.
pub struct Marks {
    /// The form at the right (card P27).
    form: p27_mark::Form,
    by: By,
    /// The mark and the base glyph chosen at the left; empty until one is.
    mark: Arc<str>,
    base: Arc<str>,
    query: String,
    selected: Option<Held>,
    size: f32,
    /// The size the grid was last laid out at.
    laid_size: f32,
    only_missing: bool,
    anchors: bool,
    all_masters: bool,
    /// The selected cell is to be scrolled into view.
    reveal: bool,
    /// The row of the chosen mark is to be scrolled into view.
    reveal_row: bool,
    keeper: Keeper,
    lacking: Lacking,
    /// What the lacking glyphs, the cells and the base glyphs were worked out from.
    seen: Option<Rc<Known>>,
    cells: Option<(Asked, Groups)>,
    bases: Option<Bases>,
    /// How many cells of each mark lack the anchor, at a weight.
    counts: Option<Counts>,
    drawn: Vec<page::Drawn>,
    drag: Option<page::Drag>,
    adding: Option<Adding>,
    unbuilt: Option<(Rc<Known>, WeightKey, Rc<Vec<Unbuilt>>)>,
    dots: Option<(Rc<Known>, bool)>,
    /// How far the glyphs of each cell reach.
    reach: Option<page::Measured>,
}

impl Default for Marks {
    fn default() -> Self {
        Marks {
            form: p27_mark::Form::default(),
            by: By::default(),
            mark: Arc::from(""),
            base: Arc::from(""),
            query: String::new(),
            selected: None,
            size: SIZE,
            laid_size: SIZE,
            only_missing: false,
            anchors: true,
            all_masters: false,
            reveal: false,
            reveal_row: false,
            keeper: Keeper::default(),
            lacking: Lacking::default(),
            seen: None,
            cells: None,
            bases: None,
            counts: None,
            drawn: Vec::new(),
            drag: None,
            adding: None,
            unbuilt: None,
            dots: None,
            reach: None,
        }
    }
}

impl Marks {
    /// What is known of the font; while an anchor is dragged, what was known before.
    fn known(&mut self, cx: &PlaceCx<'_>) -> Option<Rc<Known>> {
        let known = self.keeper.get(cx, cx.app.session.interaction().is_some())?;
        if !self.seen.as_ref().is_some_and(|seen| Rc::ptr_eq(seen, &known)) {
            self.seen = Some(Rc::clone(&known));
            self.lacking = Lacking::default();
            self.cells = None;
            self.bases = None;
            self.counts = None;
        }
        Some(known)
    }

    /// The mark or the base glyph chosen at the left: the first there is until one is chosen.
    fn chosen(&mut self, known: &Known, cx: &PlaceCx<'_>) -> Arc<str> {
        match self.by {
            By::Mark => {
                if !known.marks.contains(&self.mark) {
                    let listed = cells::listed(known);
                    let sits = listed.iter().find(|m| !cells::sits_at(known, m).is_empty());
                    self.mark = sits.or_else(|| listed.first()).map_or_else(|| Arc::from(""), Arc::clone);
                }
                Arc::clone(&self.mark)
            }
            By::Base => {
                if known.font.glyph(&self.base).is_none() {
                    let held = Arc::clone(&cx.glyph);
                    self.base = if cells::is_base(known, &held) {
                        held
                    } else {
                        self.bases(known).iter().find_map(|(_, names)| names.first().map(Arc::clone)).unwrap_or(held)
                    };
                }
                Arc::clone(&self.base)
            }
        }
    }

    /// The base glyphs in their groups.
    fn bases(&mut self, known: &Known) -> Bases {
        if let Some(bases) = &self.bases {
            return Rc::clone(bases);
        }
        let mut groups: [(Head, Vec<Arc<str>>); 3] = [Head::Uppercase, Head::Lowercase, Head::Letters].map(|h| (h, Vec::new()));
        for e in known.order.entries.iter().filter(|e| known.letter(e)) {
            let head = Head::of(known, &e.name);
            if let Some((_, names)) = groups.iter_mut().find(|(h, _)| *h == head) {
                names.push(Arc::clone(&e.name));
            }
        }
        let bases = Rc::new(groups.to_vec());
        self.bases = Some(Rc::clone(&bases));
        bases
    }

    /// The cells of the grid.
    fn cells(&mut self, known: &Rc<Known>, cx: &PlaceCx<'_>) -> Groups {
        let chosen = self.chosen(known, cx);
        let Some(weight) = cx.view.weight() else { return Groups::default() };
        let asked = Asked { by: self.by, chosen, only_missing: self.only_missing, weight: cx.view.key() };
        if let Some((was, groups)) = &self.cells
            && *was == asked
        {
            return Rc::clone(groups);
        }
        let groups = Rc::new(cells::build(known, weight, &mut self.lacking, asked.by, &asked.chosen, asked.only_missing));
        self.cells = Some((asked, Rc::clone(&groups)));
        groups
    }

    fn select(&mut self, cell: &Cell, cx: &mut PlaceCx<'_>) {
        self.selected = Some(Held { base: Arc::clone(&cell.base), mark: Arc::clone(&cell.mark), part: cell.part() });
        cx.hold(&cell.base);
    }

    /// Selects `mark` on `base`: on `part` of a ligature where it sits there too, else on the first one it sits on.
    fn select_mark(&mut self, base: Arc<str>, mark: Arc<str>, part: Option<usize>, cx: &PlaceCx<'_>) {
        let known = self.keeper.last().map(Rc::clone);
        let cells = known.zip(cx.view.weight()).map(|(known, weight)| cells::on(&known, weight, &mut self.lacking, &base, &mark));
        let parts: Vec<_> = cells.iter().flatten().map(Cell::part).collect();
        let part = if parts.contains(&part) { part } else { parts.first().copied().unwrap_or(part) };
        self.selected = Some(Held { base, mark, part });
        self.reveal = true;
    }

    /// The selected cell as the font has it now. `None` when its part of a ligature has no place for the mark any more: what one
    /// does next must not go to another part.
    fn selected_cell(&mut self, known: &Known, cx: &PlaceCx<'_>) -> Option<Cell> {
        let Held { base, mark, part } = self.selected.clone()?;
        let mut cells = cells::on(known, cx.view.weight()?, &mut self.lacking, &base, &mark);
        let at = cells.iter().position(|cell| cell.part() == part)?;
        Some(cells.swap_remove(at))
    }

    /// Chooses a mark or a base glyph at the left.
    fn choose(&mut self, name: &Arc<str>, cx: &mut PlaceCx<'_>) {
        match self.by {
            By::Mark => {
                self.mark = Arc::clone(name);
                // The selected base glyph stays selected, with the new mark.
                if let Some(known) = self.keeper.last()
                    && let Some(Held { base, part, .. }) = self.selected.clone()
                {
                    let mark = cells::form(known, name, &base);
                    self.select_mark(base, mark, part, cx);
                }
            }
            By::Base => {
                self.base = Arc::clone(name);
                self.selected = None;
                cx.hold(name);
            }
        }
    }

    fn turn(&mut self, by: By, cx: &mut PlaceCx<'_>) {
        if self.by == by {
            return;
        }
        self.by = by;
        self.query.clear();
        if let Some(Held { base, mark, .. }) = self.selected.clone() {
            match by {
                By::Base => {
                    self.base = base;
                    if self.base != cx.glyph {
                        cx.hold(&self.base);
                    }
                }
                By::Mark => self.mark = mark,
            }
        }
    }

    /// The selected cell, while its base glyph is the held one.
    fn held_cell(&self, cx: &PlaceCx<'_>) -> Option<Held> {
        self.selected.clone().filter(|held| held.base == cx.glyph)
    }

    /// The anchor of the selected cell, to be moved.
    fn grab(&mut self, cx: &mut PlaceCx<'_>) -> Option<(Arc<str>, Grab)> {
        let base = self.held_cell(cx)?.base;
        let known = self.known(cx)?;
        let cell = self.selected_cell(&known, cx).filter(|cell| !cell.missing)?;
        let every = every_master(cx);
        Grab::of(&known, &cx.view.doc.font, cx.view.weight()?, &base, &cell.at, every).map(|grab| (base, grab))
    }
}

impl Place for Marks {
    fn carry(&mut self, change: &FontChange) {
        let Some(names) = Names::of(change) else { return };
        let held = self.selected.iter_mut().flat_map(|held| [&mut held.base, &mut held.mark]);
        held.chain([&mut self.mark, &mut self.base]).chain(&mut self.open_next).for_each(|name| names.shared(name));
    }

    fn another_font(&mut self) {
        self.form = p27_mark::Form::default();
        (self.selected, self.adding) = (None, None);
    }

    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts::ALL
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        let choices = [(false, words.all.as_str(), ""), (true, words.missing_anchors.as_str(), "")];
        if let Some(only) = kit::segments(ui, self.only_missing, &choices) {
            self.only_missing = only;
        }
        // Between two groups of a bar.
        let between = ui.allocate_space(vec2(9.0, part::field())).1;
        let line = egui::Rect::from_center_size(between.center(), vec2(1.0, LINE));
        ui.painter().vline(between.center().x, line.y_range(), egui::Stroke::new(1.0, Look::of(ui).edge));
        if IconButton::new(Icon::Anchor, words.show_anchors.as_str()).on(self.anchors).next(ui, 28.0).clicked() {
            self.anchors = !self.anchors;
        }
        let one = cx.view.doc.weights.iter().filter(|w| w.drawn.is_some()).count() < 2;
        if IconButton::new(Icon::Bolder, words.all_masters.as_str()).on(self.all_masters).off(one).next(ui, 28.0).clicked() {
            self.all_masters = !self.all_masters;
            self.reveal = true;
        }
        let many = several(cx);
        let every = every_master(cx);
        if IconButton::new(Icon::AllMasters, words.every_master.as_str()).key("Ctrl Shift E").on(every).off(!many).next(ui, 28.0).clicked() {
            change_every(cx);
        }
        ui.with_layout(kit::from_end(egui::Align::Center), |ui| {
            let width = ui.available_width().min(250.0);
            let rect = ui.allocate_space(vec2(width, part::field())).1;
            let number = Number::new(words.size.as_str(), Some(f64::from(self.size)))
                .range(f64::from(*SIZES.start())..=f64::from(*SIZES.end()))
                .unit("pt")
                .decimals(0)
                .common(&COMMON);
            let slider = Slider::new(number).usual(f64::from(SIZE), words.reset.as_str()).log();
            if let Some(Turn::To(to) | Turn::Done(to) | Turn::Put(to)) = slider.show_in(ui, rect)
                && to.is_finite()
            {
                self.size = (to as f32).clamp(*SIZES.start(), *SIZES.end());
            }
        });
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        self.pane(ui, cx, &words);
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        self.page(ui, canvas, cx, &words);
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<MarksWords>();
        panel::tabs(ui, cx.slot.with("marks.properties"), &[words.properties.as_str()], 0, ("", &[]));
        let cell = self.held_cell(cx);
        let mark = (self.by == By::Mark && !self.mark.is_empty()).then(|| Arc::clone(&self.mark));
        panel::flow(ui, "p27", |ui| match (cell, mark) {
            (Some(held), _) => {
                let known = self.known(cx);
                self.form.at = known.and_then(|known| self.selected_cell(&known, cx)).map(|cell| cell.at);
                let thing = Thing::Mark(held.mark);
                self.form.show(ui, &mut Of::new(&thing), cx);
            }
            (None, Some(mark)) => self.form.alone(ui, cx, &mark),
            (None, None) => {}
        });
        // A mark of that list was pressed: its cell on the same base glyph.
        if let Some(mark) = self.form.picked.take() {
            if self.by == By::Mark {
                self.mark = self.keeper.last().map_or_else(|| Arc::clone(&mark), |known| cells::plain(known, &mark));
            }
            let part = self.selected.as_ref().and_then(|held| held.part);
            self.select_mark(Arc::clone(&cx.glyph), mark, part, cx);
        }
    }

    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        match self.held_cell(cx) {
            Some(held) => vec![held.base, held.mark],
            None => vec![Arc::clone(&cx.glyph)],
        }
    }

    fn weight_cluster(&self, weight: &Weight, cx: &PlaceCx<'_>) -> Option<Cluster> {
        let Held { base, mark, part } = self.held_cell(cx)?;
        let known = self.keeper.last()?;
        let font = &cx.view.doc.font;
        let spots = |glyph: &str| live(font, &known.data, weight, glyph);
        let places = shared(&spots(&base), &spots(&mark));
        let put = put_on(&base, &mark, at_part(&places, part)?, &spots)?;
        let width = cx.view.shown_at(weight, &base).0.width;
        Some(Cluster { glyphs: vec![(base, 0.0, 0.0), (put.name, put.dx, put.dy)], width })
    }

    fn key(&mut self, ui: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods.command || press.mods.ctrl {
            if press.key == Key::E && press.mods.shift && !press.mods.alt && !press.repeat && several(cx) {
                change_every(cx);
                return true;
            }
            let anchors = press.key == Key::U && !press.mods.shift && !press.mods.alt;
            if anchors && let Some(known) = self.known(cx) {
                self.set_anchors(&known, cx);
                return true;
            }
            return false;
        }
        let step = if press.mods.shift { FAR } else { 1.0 };
        let by = match press.key {
            Key::ArrowLeft => Some((-step, 0.0)),
            Key::ArrowRight => Some((step, 0.0)),
            Key::ArrowUp => Some((0.0, step)),
            Key::ArrowDown => Some((0.0, -step)),
            _ => None,
        };
        if let Some((dx, dy)) = by {
            let Some((_, grab)) = self.grab(cx) else { return false };
            cx.uses_middle(ui.ctx());
            cx.edit(grab.moved(dx, dy, MOVE_ANCHOR));
            return true;
        }
        match press.key {
            Key::Enter => {
                // Without a cell: the mark that is chosen, while it is the held glyph.
                let mark = (self.by == By::Mark && self.mark == cx.glyph).then(|| Arc::clone(&self.mark));
                let Some(glyph) = self.held_cell(cx).map(|held| held.base).or(mark) else { return false };
                cx.open_in_edit(Seen::letter(&glyph));
                true
            }
            Key::Delete | Key::Backspace => {
                let Some((base, grab)) = self.grab(cx) else { return false };
                if let Some(command) = edit::remove(&cx.view.doc.font, &base, &grab.spot, MarksWords::english().remove_anchor.as_str()) {
                    cx.edit(command);
                }
                true
            }
            _ => false,
        }
    }

    fn claims(&self) -> &'static [Chord] {
        CLAIMS
    }

    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        let text = |name: &str| at.get(name).and_then(Value::as_str);
        match text("page") {
            Some("missing") => self.only_missing = true,
            Some("marks") => self.by = By::Mark,
            _ => {}
        }
        // Without a glyph one comes back to what one left.
        if at.get("glyph").is_none() && text("spot").is_none() && text("page") != Some("one") {
            return;
        }
        let Some(known) = self.known(cx) else { return };
        let held = Arc::clone(&cx.glyph);
        if known.marks.contains(&held) {
            self.by = By::Mark;
            self.mark = held;
            return;
        }
        if !cells::is_base(&known, &held) {
            return;
        }
        if text("spot").is_some() {
            self.by = By::Base;
        }
        if self.by == By::Base {
            self.base = Arc::clone(&held);
        }
        let groups = self.cells(&known, cx);
        let spot = text("spot");
        let found = groups.iter().flat_map(|(_, cells)| cells).find(|c| c.base == held && spot.is_none_or(|s| *c.at == *s));
        if let Some(cell) = found {
            self.selected = Some(Held { base: Arc::clone(&cell.base), mark: Arc::clone(&cell.mark), part: cell.part() });
            self.reveal = true;
        }
    }

    fn settle(&mut self) {
        self.drag = None;
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if tag == "built"
            && let Ok(reply) = out
        {
            let words = cx.app.tongue.words::<MarksWords>();
            let count = length(reply, "composed");
            cx.say(if count == 0 { words.built_none.as_str().to_string() } else { counted(&cx.app.tongue, &words.built, count) });
        }
    }

    fn follow(&mut self, then: Then, made: &Made, reply: &Value, cx: &mut PlaceCx<'_>) {
        match then {
            // The new form of a mark.
            Then::Glyph => {
                let Made::Glyph(name) = made else { return };
                cx.open_in_edit(Seen::letter(name));
                let (count, locked) = (length(reply, "capitals"), length(reply, "skipped"));
                if (count, locked) == (0, 0) {
                    return;
                }
                let (words, t) = (cx.app.tongue.words::<MarksWords>(), &cx.app.tongue);
                let mut said = craft::i18n::fmt(&counted(t, &words.taken, count), &[("mark", &**name)]);
                if locked > 0 {
                    said = craft::i18n::fmt(&counted(t, &words.left_locked, locked), &[("taken", said.as_str())]);
                }
                cx.say_undo(said);
            }
            Then::Mark => {
                if let Made::Glyphs(names) = made {
                    self.choose_first(names, cx);
                }
            }
            Then::Hold(_) | Then::Master(_) | Then::Style(_) | Then::Axis(_) | Then::Rule | Then::Feature => {}
        }
    }

    fn returns(&self) -> bool {
        true
    }

    fn save(&self) -> Value {
        json!({
            "baseGlyphs": self.by == By::Base,
            "size": self.size,
            "missing": self.only_missing,
            "anchors": self.anchors,
            "allMasters": self.all_masters,
        })
    }

    fn restore(&mut self, state: &Value) {
        let on = |name: &str| state.get(name).and_then(Value::as_bool);
        self.by = if on("baseGlyphs") == Some(true) { By::Base } else { By::Mark };
        self.only_missing = on("missing") == Some(true);
        self.anchors = on("anchors") != Some(false);
        self.all_masters = on("allMasters") == Some(true);
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
            self.laid_size = self.size;
        }
    }
}

#[cfg(test)]
mod tests;
