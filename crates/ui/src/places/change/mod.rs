//! Change: the same change to many letters at once, or new letters made from drawn ones.
//!
//! At the left the changes one begins from; the options row says which letters; the middle shows each of them before and
//! after; the right pane has the steps with their numbers. Nothing changes the font until the button in the options row
//! is pressed, and then it is one undo step.
//!
//! | Module | Holds |
//! |---|---|
//! | [`recipe`] | what a change is made of, the ready ones, which letter comes of which |
//! | [`steps`] | the steps, their numbers and the commands they become |
//! | [`run`] | doing a change on a copy of the font, and what looks wrong afterwards |
//! | [`looks`] | the letters after the change, for the ones on the paper |
//! | [`grid`] | the middle |
//! | [`pane`] | the left and the right pane |

pub mod grid;
pub mod looks;
pub mod pane;
pub mod recipe;
pub mod run;
pub mod steps;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::Entry as Choice;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Align, Key, Layout, Response, Ui, vec2};
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use self::looks::Looks;
use self::recipe::{Pair, Pairs, Ready, Recipe};
use self::run::{Fault, Order};
use super::glyphs::data::Known;
use super::kit::{self, Hint};
use super::release::parts::main_button;
use super::release::work::{Desk, Running};
use super::shared::letters::LetterWords;
use super::shared::order::Kind;
use super::tokens::{Look, font, gap, size};
use super::{Place, PlaceCx, PlaceDef, Press, Seen};

craft::ui::words! {
    /// The words of Change.
    pub struct ChangeWords {
        /// The place's name in the bar.
        title: "glyphcraftChange.title" = "Change";
        // Which letters.
        which: "glyphcraftChange.which" = "Which letters";
        all: "glyphcraftChange.all" = "All letters";
        chosen: "glyphcraftChange.chosen" = "Chosen letters";
        typed: "glyphcraftChange.typed" = "Typed letters";
        type_here: "glyphcraftChange.typeHere" = "Type letters, or /name";
        nothing: "glyphcraftChange.nothing" = "Choose which letters to change";
        nothing_made: "glyphcraftChange.nothingMade" = "No new letters come of these";
        // Seeing it.
        over: "glyphcraftChange.over" = "Over";
        over_tip: "glyphcraftChange.overTip" = "The letter as it is, as a line over the changed one";
        beside: "glyphcraftChange.beside" = "Beside";
        beside_tip: "glyphcraftChange.besideTip" = "Before and after beside each other";
        after: "glyphcraftChange.after" = "After";
        after_tip: "glyphcraftChange.afterTip" = "Only the changed letters";
        size: "glyphcraftChange.size" = "Size of the letters";
        /// `{count}` is how many.
        look_at: "glyphcraftChange.lookAt" = "{count} to look at";
        // Doing it.
        change_one: "glyphcraftChange.changeOne" = "Change 1 letter";
        change_many: "glyphcraftChange.changeMany" = "Change {count} letters";
        make_one: "glyphcraftChange.makeOne" = "Make 1 letter";
        make_many: "glyphcraftChange.makeMany" = "Make {count} letters";
        working: "glyphcraftChange.working" = "Working: {percent}%";
        stop: "glyphcraftChange.stop" = "Stop";
        stopped: "glyphcraftChange.stopped" = "Stopped. Nothing changed.";
        moved: "glyphcraftChange.moved" = "The font changed meanwhile. Nothing was done.";
        changed: "glyphcraftChange.changed" = "Letters changed: {count}";
        made: "glyphcraftChange.made" = "New letters: {count}";
        undo_note: "glyphcraftChange.undoNote" = "Undo takes it back in one step.";
        show_them: "glyphcraftChange.showThem" = "Show them in Glyphs";
        go_on: "glyphcraftChange.goOn" = "Change them again";
        // The ready changes.
        new_letters: "glyphcraftChange.newLetters" = "New letters";
        same_letters: "glyphcraftChange.sameLetters" = "The same letters";
        own: "glyphcraftChange.own" = "Own change";
        small_caps: "glyphcraftChange.smallCaps" = "Small capitals";
        small_figures: "glyphcraftChange.smallFigures" = "Raised and lowered";
        own_ending: "glyphcraftChange.ownEnding" = "Copies with an ending";
        larger: "glyphcraftChange.larger" = "Larger or smaller";
        bolder: "glyphcraftChange.bolder" = "Bolder or lighter";
        narrower: "glyphcraftChange.narrower" = "Narrower or wider";
        slanted: "glyphcraftChange.slanted" = "Slanted";
        one_width: "glyphcraftChange.oneWidth" = "One width for all";
        more_room: "glyphcraftChange.moreRoom" = "More or less room";
        rounder: "glyphcraftChange.rounder" = "Round corners";
        more: "glyphcraftChange.more" = "Filters and other actions…";
        // The steps.
        steps: "glyphcraftChange.steps" = "Steps";
        add_step: "glyphcraftChange.addStep" = "Add a step";
        remove_step: "glyphcraftChange.removeStep" = "Remove this step";
        no_steps: "glyphcraftChange.noSteps" = "Add what should happen to the letters.";
        size_step: "glyphcraftChange.sizeStep" = "Size";
        width_step: "glyphcraftChange.widthStep" = "Width";
        thickness_step: "glyphcraftChange.thicknessStep" = "Thickness";
        slant_step: "glyphcraftChange.slantStep" = "Slant";
        sides_step: "glyphcraftChange.sidesStep" = "Side spaces";
        one_width_step: "glyphcraftChange.oneWidthStep" = "One width, centered";
        move_step: "glyphcraftChange.moveStep" = "Move";
        corners_step: "glyphcraftChange.cornersStep" = "Round corners";
        outline_step: "glyphcraftChange.outlineStep" = "Grow or shrink the outline";
        percent: "glyphcraftChange.percent" = "Percent";
        thicker: "glyphcraftChange.thicker" = "Thicker by";
        degrees: "glyphcraftChange.degrees" = "Degrees";
        left: "glyphcraftChange.left" = "Left";
        right: "glyphcraftChange.right" = "Right";
        width: "glyphcraftChange.width" = "Width";
        across: "glyphcraftChange.across" = "Right";
        up: "glyphcraftChange.up" = "Up";
        radius: "glyphcraftChange.radius" = "Radius";
        grow: "glyphcraftChange.grow" = "Units";
        stems: "glyphcraftChange.stems" = "Stems";
        stems_keep: "glyphcraftChange.stemsKeep" = "Stay as thick";
        stems_thinner: "glyphcraftChange.stemsThinner" = "A little along";
        stems_along: "glyphcraftChange.stemsAlong" = "Go along";
        counted: "glyphcraftChange.counted" = "Counted in";
        units: "glyphcraftChange.units" = "Units";
        of_stem: "glyphcraftChange.ofStem" = "% of the stem";
        // What it makes.
        makes: "glyphcraftChange.makes" = "Makes";
        makes_same: "glyphcraftChange.makesSame" = "Same letters";
        makes_new: "glyphcraftChange.makesNew" = "New letters";
        ending: "glyphcraftChange.ending" = "Name ending";
        bad_ending: "glyphcraftChange.badEnding" = "An ending has letters, figures, _ and -, as .sc or .alt";
        height: "glyphcraftChange.height" = "Height";
        height_auto: "glyphcraftChange.heightAuto" = "small letters";
        with_signs: "glyphcraftChange.withSigns" = "Figures and signs too";
        small_size: "glyphcraftChange.smallSize" = "Size %";
        small_stems: "glyphcraftChange.smallStems" = "Stems %";
        raised: "glyphcraftChange.raised" = "Raised by";
        there: "glyphcraftChange.there" = "There already, stay as drawn: {count}";
        draw_again: "glyphcraftChange.drawAgain" = "Draw these again too";
        drawn: "glyphcraftChange.drawn" = "Built from other letters, become drawings of their own: {count}";
        locked: "glyphcraftChange.locked" = "Locked, stay as they are: {count}";
        left_out: "glyphcraftChange.leftOut" = "Left out: {count}";
        take_back: "glyphcraftChange.takeBack" = "Take them back in";
        weights: "glyphcraftChange.weights" = "Weights";
        every_weight: "glyphcraftChange.everyWeight" = "Every weight";
        this_weight: "glyphcraftChange.thisWeight" = "Only {weight}";
        // One letter.
        blend: "glyphcraftChange.blend" = "Its weights no longer fit each other";
        closed: "glyphcraftChange.closed" = "A shape closes up in {weight}";
        open: "glyphcraftChange.open" = "An outline is open in {weight}";
        wide: "glyphcraftChange.wide" = "Width";
        thick: "glyphcraftChange.thick" = "Stem";
        leave_out: "glyphcraftChange.leaveOut" = "Leave it out";
        take_in: "glyphcraftChange.takeIn" = "Take it in";
        in_edit: "glyphcraftChange.inEdit" = "Open in Edit";
        key_walk: "glyphcraftChange.keyWalk" = "go through the letters";
        key_out: "glyphcraftChange.keyOut" = "leave out or take in";
        key_next: "glyphcraftChange.keyNext" = "next to look at";
        key_draw: "glyphcraftChange.keyDraw" = "draw";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "change",
    title: |ui| Env::of(ui).words::<ChangeWords>().title.as_str().to_string(),
    key: None,
    group: None,
    // The bar has no room for it by itself: Search, Glyphs and the list of places lead here.
    shows: false,
    make: || Box::new(Change::default()),
};

/// The sizes of the letters, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 32.0..=240.0;
/// So many drawings are changed by the command itself, in the window; more on a thread of their own.
const BY_COMMAND: usize = 1_500;
/// So many commands are run again in the window; a change made of more lands as a whole.
const COMMANDS: usize = 200;
/// So many letters of the choice stand in the row of weights while none is held.
const IN_ROW: usize = 3;
/// How often a run begins again when the font changed under it.
const TRIES: u8 = 3;

/// Which letters change.
#[derive(Clone, Debug, PartialEq)]
pub enum Group {
    /// The ones another place sent.
    Chosen(Rc<Vec<Arc<str>>>),
    All,
    Kind(Kind),
    /// One of the person's own sets, by its path.
    Own(Vec<String>),
    Typed,
}

/// How before and after are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    #[default]
    Over,
    Beside,
    After,
}

/// Everything that decides what is done.
#[derive(Clone, PartialEq)]
struct Asked {
    group: Group,
    typed: String,
    out: HashSet<Arc<str>>,
    recipe: Recipe,
}

/// The letters a change is about, worked out once for each question and font.
struct Listed {
    doc: (u64, u64),
    asked: Asked,
    /// The drawing that changes alone.
    alone: Option<String>,
    /// Those that change, and with them the ones left out by hand: what the paper shows.
    all: Rc<Vec<Pair>>,
    going: Rc<Vec<Pair>>,
    pairs: Pairs,
    /// How many are built from other letters and become drawings of their own.
    drawn: usize,
    order: Rc<Order>,
}

/// What came of a run.
struct Outcome {
    ran: Vec<steps::Command>,
    font: Arc<Font>,
    wrong: HashMap<Arc<str>, Fault>,
}

/// A change under way.
struct Work {
    running: Running<Result<Outcome, String>>,
    base: Arc<Font>,
    pairs: Rc<Vec<Pair>>,
    order: Rc<Order>,
    asked: Asked,
    label: String,
    tries: u8,
}

/// A change that was made.
struct Done {
    asked: Asked,
    pairs: Rc<Vec<Pair>>,
    wrong: HashMap<Arc<str>, Fault>,
    /// The revision of the font before it, and the one it led to: another one means that it was undone or built on.
    before: u64,
    after: Option<u64>,
}

/// The state of one instance of Change.
pub struct Change {
    doc: Option<u64>,
    ready: Ready,
    recipe: Recipe,
    /// `recipe` as it was taken up: until it differs, nobody set anything.
    began: Recipe,
    /// The settings used last, by ready change.
    used: BTreeMap<&'static str, Recipe>,
    /// `None` until one chose: the kind of the letter one holds.
    group: Option<Group>,
    typed: String,
    /// The letters left out, by the name they would have.
    out: HashSet<Arc<str>>,
    /// The letter that is held in the grid, by the name it will have.
    at: Option<Arc<str>>,
    how: How,
    size: f32,
    known: Known,
    /// The own sets are read again.
    own_due: bool,
    listed: Option<Listed>,
    looks: Looks,
    grid: grid::Grid,
    work: Option<Work>,
    /// The change that waits for the answer of the engine.
    landing: Option<Done>,
    done: Option<Done>,
}

impl Default for Change {
    fn default() -> Self {
        Change {
            doc: None,
            ready: Ready::default(),
            recipe: Recipe::default(),
            began: Recipe::default(),
            used: BTreeMap::new(),
            group: None,
            typed: String::new(),
            out: HashSet::new(),
            at: None,
            how: How::default(),
            size: 72.0,
            known: Known::default(),
            own_due: true,
            listed: None,
            looks: Looks::default(),
            grid: grid::Grid::default(),
            work: None,
            landing: None,
            done: None,
        }
    }
}

fn fill(text: &str, name: &str, value: &str) -> String {
    text.replace(&format!("{{{name}}}"), value)
}

/// `text` as a number, as people write one. `None` for anything else.
fn number_of(text: &str) -> Option<f64> {
    let plain = text.trim().trim_end_matches(['%', '°']).trim().replace('\u{2212}', "-").replace(',', ".");
    plain.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Does the whole change on a copy of the font and looks at what came of it.
fn work(session: &mut Session, desk: &Desk, order: &Order, pairs: &[Pair]) -> Result<Outcome, String> {
    let font = |session: &Session| session.doc().map(|d| Arc::clone(&d.font)).map_err(|e| e.to_string());
    let before = font(session)?;
    let from: Vec<&str> = pairs.iter().map(|p| &*p.from).collect();
    let mixed_before: HashSet<String> = run::mixed(session, &from).into_iter().collect();
    let ran = run::carry_out(session, desk, order, pairs)?;
    let to: Vec<&str> = pairs.iter().map(|p| &*p.to).collect();
    let mixed: HashSet<String> = run::mixed(session, &to).into_iter().collect();
    let after = font(session)?;
    let mut wrong = HashMap::new();
    for pair in pairs {
        if desk.stopped() {
            return Err(String::new());
        }
        let blend = mixed.contains(&*pair.to) && !mixed_before.contains(&*pair.from);
        let fault = if blend { Some(Fault::Blend) } else { run::fault(&before, &after, pair, &order.masters) };
        if let Some(fault) = fault {
            wrong.insert(Arc::clone(&pair.to), fault);
        }
    }
    Ok(Outcome { ran, font: after, wrong })
}

impl Change {
    /// Another font shows: nothing of the last one stays chosen.
    fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        let id = cx.view.doc.id;
        if self.doc.replace(id) != Some(id) {
            self.stop();
            self.looks.clear();
            self.listed = None;
            self.landing = None;
            self.done = None;
            self.out.clear();
            self.at = None;
            self.own_due = true;
            if matches!(self.group, Some(Group::Chosen(_))) {
                self.group = None;
            }
        }
        if std::mem::take(&mut self.own_due) || (!cx.changing() && self.known.own_is_stale(cx)) {
            self.known.read_own(cx);
        }
        if self.group.is_none() {
            let kind = cx.view.doc.order.entry(&cx.focus.glyph).map(|e| e.kind);
            self.group = Some(kind.map_or(Group::All, Group::Kind));
        }
    }

    fn group(&self) -> Group {
        self.group.clone().unwrap_or(Group::All)
    }

    fn asked(&self) -> Asked {
        Asked { group: self.group(), typed: self.typed.trim().to_string(), out: self.out.clone(), recipe: self.recipe.clone() }
    }

    /// The letters of the choice.
    fn names(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        let doc = &cx.view.doc;
        match self.group() {
            Group::Chosen(names) => names.to_vec(),
            Group::All => doc.order.letters().map(|e| Arc::clone(&e.name)).collect(),
            Group::Kind(kind) => {
                let range = doc.order.sections.iter().find(|(k, _)| *k == kind).map(|(_, range)| range.clone()).unwrap_or_default();
                doc.order.entries.get(range).unwrap_or_default().iter().map(|e| Arc::clone(&e.name)).collect()
            }
            Group::Own(path) => {
                let set = self.known.own.iter().find(|o| o.path == path);
                set.map(|o| o.names.iter().map(|n| Arc::from(n.as_str())).collect()).unwrap_or_default()
            }
            Group::Typed => doc.letters(self.typed.trim()),
        }
    }

    /// Brings the list of letters in line with the question and the font.
    fn list(&mut self, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let alone = (self.recipe.one_weight && !self.recipe.makes_new()).then(|| cx.view.weight().and_then(|w| w.nearest()).map(str::to_string));
        let alone = alone.flatten();
        let asked = self.asked();
        let same = |l: &Listed| l.doc == (doc.id, doc.revision) && l.asked == asked && l.alone == alone;
        if self.listed.as_ref().is_some_and(same) {
            return;
        }
        let data = cx.old_window().session.glyph_data().ok();
        let names = self.names(cx);
        let pairs = recipe::pairs(&doc.font, data.as_deref(), &self.recipe, &names);
        let all = Rc::new(pairs.list.clone());
        let going = if self.out.is_empty() { Rc::clone(&all) } else { Rc::new(all.iter().filter(|p| !self.out.contains(&p.to)).cloned().collect()) };
        let masters = match &alone {
            Some(id) => vec![id.clone()],
            None => doc.font.masters.iter().map(|m| m.id.clone()).collect(),
        };
        let drawn = if self.recipe.steps.iter().any(steps::Step::needs_outlines) { run::alone(&doc.font, &going) } else { 0 };
        let order = Order { recipe: self.recipe.clone(), masters, sample: run::sample(&going) };
        // The pictures are asked for by the order: an equal one keeps them.
        let order = match &self.listed {
            Some(old) if *old.order == order => Rc::clone(&old.order),
            _ => Rc::new(order),
        };
        self.listed = Some(Listed { doc: (doc.id, doc.revision), asked, alone, all, going, pairs, drawn, order });
    }

    /// What the grid shows: the letters that change, or the ones that did.
    fn shown(&self) -> Rc<Vec<Pair>> {
        match (&self.done, &self.listed) {
            (Some(done), _) => Rc::clone(&done.pairs),
            (None, Some(listed)) => Rc::clone(&listed.all),
            (None, None) => Rc::default(),
        }
    }

    fn going(&self) -> usize {
        self.listed.as_ref().map_or(0, |l| l.going.len())
    }

    /// The letters that need a look, in the order of the grid.
    fn faults(&self) -> Vec<Arc<str>> {
        match &self.done {
            Some(done) => done.pairs.iter().filter(|p| done.wrong.contains_key(&p.to)).map(|p| Arc::clone(&p.to)).collect(),
            None => self.looks.faults().iter().filter(|n| !self.out.contains(*n)).cloned().collect(),
        }
    }

    fn fault(&self, name: &str) -> Option<&Fault> {
        match &self.done {
            Some(done) => done.wrong.get(name),
            None => self.looks.fault(name),
        }
    }

    /// Forgets a change that was made once something else is asked for, it was undone, or the font went on.
    fn watch(&mut self, cx: &PlaceCx<'_>) {
        let asked = self.asked();
        let Some(done) = &mut self.done else { return };
        let now = cx.view.doc.revision;
        let gone = match done.after {
            Some(after) => after != now,
            None => {
                if now != done.before {
                    done.after = Some(now);
                }
                false
            }
        };
        if gone || done.asked != asked {
            self.done = None;
        }
    }

    /// Takes up the ready change `ready` with the settings it had last.
    fn take_up(&mut self, ready: Ready, cx: &PlaceCx<'_>) {
        self.keep_used();
        let width = cx.view.get(&cx.focus.glyph).width;
        self.ready = ready;
        self.recipe = self.used.get(ready.id()).cloned().unwrap_or_else(|| ready.recipe(if width > 0.0 { width } else { cx.view.em() / 2.0 }));
        self.began = self.recipe.clone();
        self.out.clear();
        self.done = None;
        // Small capitals find their capitals themselves, and small figures begin with the figures.
        let has = |kind: Kind| cx.view.doc.order.sections.iter().any(|(k, _)| *k == kind);
        if !matches!(self.group, Some(Group::Chosen(_) | Group::Own(_))) {
            match ready {
                Ready::SmallCaps => self.group = Some(Group::All),
                Ready::SmallFigures if has(Kind::Figure) => self.group = Some(Group::Kind(Kind::Figure)),
                _ => {}
            }
        }
    }

    /// The settings of the ready change that shows, when somebody set them.
    fn set(&self) -> Option<&Recipe> {
        (self.recipe != self.began || self.used.contains_key(self.ready.id())).then_some(&self.recipe)
    }

    fn keep_used(&mut self) {
        if let Some(recipe) = self.set().cloned() {
            self.used.insert(self.ready.id(), recipe);
        }
    }

    fn stop(&mut self) {
        if let Some(work) = &self.work {
            work.running.desk.stop();
        }
        self.work = None;
    }

    /// Whether the button does something now.
    fn can_go(&self) -> bool {
        self.work.is_none() && self.landing.is_none() && self.done.is_none() && self.going() > 0 && !self.recipe.idle() && self.looks.error.is_none()
    }

    /// Does the change, on a thread of its own.
    fn go(&mut self, label: String, cx: &mut PlaceCx<'_>) {
        if !self.can_go() {
            return;
        }
        self.keep_used();
        let Some(listed) = &self.listed else { return };
        let (pairs, order, asked) = (Rc::clone(&listed.going), Rc::clone(&listed.order), listed.asked.clone());
        self.start(pairs, order, asked, label, 0, cx);
    }

    fn start(&mut self, pairs: Rc<Vec<Pair>>, order: Rc<Order>, asked: Asked, label: String, tries: u8, cx: &mut PlaceCx<'_>) {
        cx.end();
        let base = Arc::clone(&cx.view.doc.font);
        let (some, how) = ((*pairs).clone(), (*order).clone());
        let job = move |session: &mut Session, desk: &Desk| work(session, desk, &how, &some);
        self.work = Running::start(cx, "change letters", job).map(|running| Work { running, base, pairs, order, asked, label, tries });
    }

    /// Takes what a run made into the font, as one undo step.
    fn land(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, words: &ChangeWords) {
        let Some(work) = self.work.take() else { return };
        // Something else is being moved: it becomes an undo step first.
        if cx.old_window().session.interaction().is_some() {
            cx.end();
            self.work = Some(work);
            ui.ctx().request_repaint();
            return;
        }
        let out = match work.running.take() {
            None => {
                self.work = Some(work);
                return;
            }
            Some(Ok(Ok(out))) => out,
            Some(Ok(Err(error)) | Err(error)) => {
                cx.say(if error.is_empty() { words.stopped.as_str().to_string() } else { error });
                return;
            }
        };
        if !Arc::ptr_eq(&work.base, &cx.view.doc.font) {
            if work.tries < TRIES {
                self.start(work.pairs, work.order, work.asked, work.label, work.tries + 1, cx);
            } else {
                cx.say(words.moved.as_str());
            }
            return;
        }
        let done = Done { asked: work.asked, pairs: work.pairs, wrong: out.wrong, before: cx.view.doc.revision, after: None };
        if out.ran.len() <= COMMANDS && done.pairs.len().saturating_mul(work.order.masters.len()) <= BY_COMMAND {
            // The same commands again, so that they can be recorded and repeated like any others.
            let steps: Vec<Value> = out.ran.iter().map(|(id, params)| json!({ "command": id, "params": params })).collect();
            self.landing = Some(done);
            cx.ask("done", "command.batch", json!({ "label": work.label, "steps": steps }));
            return;
        }
        let font = out.font;
        let app = cx.old_window();
        let put = app.session.edit(&work.label, move |f| {
            *f = Font::clone(&font);
            Ok(())
        });
        match put {
            Ok(()) => {
                app.view_changed();
                self.done = Some(done);
            }
            Err(error) => cx.say(error.to_string()),
        }
        ui.ctx().request_repaint();
    }

    /// Holds the letter `to` of the grid, and with it the letter it comes from.
    fn hold(&mut self, to: &Arc<str>, cx: &mut PlaceCx<'_>) {
        let shown = self.shown();
        let Some(pair) = shown.iter().find(|p| p.to == *to) else { return };
        self.at = Some(Arc::clone(to));
        cx.hold(if self.done.is_some() { &pair.to } else { &pair.from });
    }

    /// The place in the grid of the letter one holds.
    fn place(&self, shown: &[Pair]) -> Option<usize> {
        let at = self.at.as_ref()?;
        shown.iter().position(|p| p.to == *at)
    }

    /// Goes to the letter `by` further on and brings it on the paper.
    fn walk(&mut self, by: isize, cx: &mut PlaceCx<'_>) {
        let shown = self.shown();
        let last = shown.len().saturating_sub(1);
        let next = self.place(&shown).map_or(0, |i| i.saturating_add_signed(by).min(last));
        if let Some(pair) = shown.get(next) {
            self.hold(&pair.to, cx);
            self.grid.reveal = Some(next);
        }
    }

    /// Goes to the next letter that needs a look.
    fn next_fault(&mut self, cx: &mut PlaceCx<'_>) {
        let faults = self.faults();
        let shown = self.shown();
        let here = self.place(&shown);
        let place = |name: &Arc<str>| shown.iter().position(|p| p.to == *name);
        let next = faults.iter().find(|n| place(n) > here).or_else(|| faults.first()).cloned();
        if let Some(name) = next {
            self.grid.reveal = place(&name);
            self.hold(&name, cx);
        }
    }

    fn leave_out(&mut self, to: &Arc<str>) {
        if self.done.is_none() && self.work.is_none() && !self.out.remove(to) {
            self.out.insert(Arc::clone(to));
        }
    }

    fn open_in_edit(&self, cx: &mut PlaceCx<'_>) {
        cx.open_in_edit(Seen::letter(&cx.focus.glyph));
    }

    /// Today's window of every filter and command, on the letters chosen here.
    fn all_actions(&self, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let chosen: Vec<String> = self.names(cx).iter().filter(|n| font.glyph(n).is_some()).map(|n| n.to_string()).collect();
        let app = cx.old_window();
        app.view.font_view.anchor = chosen.last().cloned();
        app.view.font_view.selected = chosen;
        app.view_changed();
        cx.fire(CommandRef::with_params("dialog.actions", json!({ "open": true, "scope": "selected" })));
    }

    /// The choice of the letters, in the options row.
    fn choose(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ChangeWords) {
        let kinds = Env::of(ui).words::<LetterWords>();
        let mut groups: Vec<(Group, String)> = Vec::new();
        let now = self.group();
        if let Group::Chosen(names) = &now {
            groups.push((now.clone(), format!("{} {}", words.chosen.as_str(), names.len())));
        }
        groups.push((Group::All, format!("{} {}", words.all.as_str(), cx.view.doc.order.letters().count())));
        for (kind, range) in &cx.view.doc.order.sections {
            groups.push((Group::Kind(*kind), format!("{} {}", kinds.kind(*kind), range.len())));
        }
        groups.extend(self.known.own.iter().map(|o| (Group::Own(o.path.clone()), o.name.clone())));
        groups.push((Group::Typed, words.typed.as_str().to_string()));
        let at = groups.iter().position(|(g, _)| *g == now).unwrap_or(0);
        let choices: Vec<Choice<usize>> = groups.iter().enumerate().map(|(i, (_, name))| Choice::new(i, name.clone())).collect();
        if let Some((group, _)) = kit::pick(ui, words.which.as_str(), &at, &choices, 190.0).and_then(|i| groups.into_iter().nth(i)) {
            self.group = Some(group);
            self.out.clear();
        }
        if self.group == Some(Group::Typed) {
            let rect = ui.allocate_space(vec2(190.0, size::control())).1;
            let id = cx.slot.with(("change", "typed"));
            let _ = kit::find(ui, rect, id, words.type_here.as_str(), &mut self.typed, false);
        }
    }

    /// The button that does it, or how far it is.
    fn button(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &ChangeWords) {
        if let Some(work) = &self.work {
            let percent = (work.running.desk.progress().part() * 100.0).floor();
            if kit::button(ui, words.stop.as_str(), false, true).clicked() {
                work.running.desk.stop();
            }
            let text = fill(words.working.as_str(), "percent", &format!("{percent:.0}"));
            let wide = kit::lay(ui.painter(), &text, font(size::TEXT), Look::of(ui).quiet).size().x;
            let rect = ui.allocate_space(vec2(wide, size::control())).1;
            kit::say(ui, rect.left_center(), egui::Align2::LEFT_CENTER, &text, font(size::TEXT), Look::of(ui).quiet);
            return;
        }
        let count = self.done.as_ref().map_or(self.going(), |d| d.pairs.len());
        let text = match (self.recipe.makes_new(), count) {
            (true, 1) => words.make_one.as_str().to_string(),
            (true, _) => fill(words.make_many.as_str(), "count", &count.to_string()),
            (false, 1) => words.change_one.as_str().to_string(),
            (false, _) => fill(words.change_many.as_str(), "count", &count.to_string()),
        };
        if main_button(ui, &text, self.can_go()).clicked() {
            self.go(self.ready.title(words).to_string(), cx);
        }
    }
}

impl Place for Change {
    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        let words = Env::of(ui).words::<ChangeWords>();
        ui.spacing_mut().item_spacing.x = gap::S;
        self.choose(ui, cx, &words);
        let ways = [
            (How::Over, words.over.as_str(), words.over_tip.as_str()),
            (How::Beside, words.beside.as_str(), words.beside_tip.as_str()),
            (How::After, words.after.as_str(), words.after_tip.as_str()),
        ];
        if let Some(how) = kit::segments(ui, self.how, &ways) {
            self.how = how;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            self.button(ui, cx, &words);
            ui.add_space(gap::S);
            let track = if ui.available_width() < 300.0 { 64.0 } else { 110.0 };
            if kit::size_slider(ui, words.size.as_str(), &mut self.size, SIZES, track) {
                self.grid.reveal = self.place(&self.shown());
            }
            let faults = self.faults().len();
            if faults > 0 && kit::button(ui, &fill(words.look_at.as_str(), "count", &faults.to_string()), false, true).clicked() {
                self.next_fault(cx);
            }
        });
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.ready_list(ui, cx);
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        let words = Env::of(ui).words::<ChangeWords>();
        self.land(ui, cx, &words);
        self.watch(cx);
        self.list(cx);
        self.paper(ui, cx, &words);
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.about(ui, cx);
    }

    /// The row of weights shows the letter held here, else the first ones of the choice.
    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        let shown = self.shown();
        let name = |pair: &Pair| Arc::clone(if self.done.is_some() { &pair.to } else { &pair.from });
        if let Some(pair) = self.place(&shown).and_then(|i| shown.get(i)) {
            return vec![name(pair)];
        }
        let going = shown.iter().filter(|p| self.done.is_some() || !self.out.contains(&p.to));
        let mut some: Vec<Arc<str>> = Vec::new();
        for letter in going.map(name).filter(|n| cx.view.doc.font.glyph(n).is_some()) {
            if !some.contains(&letter) {
                some.push(letter);
            }
            if some.len() == IN_ROW {
                break;
            }
        }
        if some.is_empty() { vec![Arc::clone(&cx.focus.glyph)] } else { some }
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<ChangeWords>();
        let mut keys = vec![Hint::new("← ↑ → ↓", words.key_walk.as_str())];
        if self.done.is_none() {
            keys.push(Hint::new("X", words.key_out.as_str()));
        }
        if !self.faults().is_empty() {
            keys.push(Hint::new("Tab", words.key_next.as_str()));
        }
        keys.push(Hint::new("Enter", words.key_draw.as_str()));
        keys
    }

    fn key(&mut self, _: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if !press.mods.is_none() {
            return false;
        }
        let row = isize::try_from(self.grid.columns).unwrap_or(1).max(1);
        match press.key {
            Key::ArrowLeft => self.walk(-1, cx),
            Key::ArrowRight => self.walk(1, cx),
            Key::ArrowUp => self.walk(-row, cx),
            Key::ArrowDown => self.walk(row, cx),
            Key::Tab if !self.faults().is_empty() => self.next_fault(cx),
            Key::X if !press.repeat => {
                if let Some(at) = self.at.clone() {
                    self.leave_out(&at);
                }
            }
            Key::Enter if !press.repeat => self.open_in_edit(cx),
            _ => return false,
        }
        true
    }

    /// `ready` is one of the ready changes, `names` the letters it is about, `text` typed ones. Without letters it takes
    /// the ones chosen in Glyphs when they are several.
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.own_due = true;
        self.enter(cx);
        if let Some(ready) = at.get("ready").and_then(Value::as_str).and_then(Ready::of) {
            self.take_up(ready, cx);
        }
        let font = Arc::clone(&cx.view.doc.font);
        let there = |list: Vec<Arc<str>>| -> Vec<Arc<str>> { list.into_iter().filter(|n| font.glyph(n).is_some()).collect() };
        let sent = at.get("names").and_then(Value::as_array).map(|l| there(l.iter().filter_map(Value::as_str).map(Arc::from).collect()));
        let sent = sent.filter(|l| !l.is_empty());
        if let Some(text) = at.get("text").and_then(Value::as_str) {
            self.typed = text.chars().take(super::shared::doc::MAX_TEXT).collect();
            self.group = Some(Group::Typed);
            self.out.clear();
        }
        let chosen = sent.or_else(|| {
            let selected = &cx.old_window().view.font_view.selected;
            let several = at.get("text").is_none() && at.get("ready").is_none() && selected.len() > 1;
            several.then(|| there(selected.iter().map(|n| Arc::from(n.as_str())).collect())).filter(|l| l.len() > 1)
        });
        if let Some(names) = chosen {
            self.group = Some(Group::Chosen(Rc::new(names)));
            self.out.clear();
        }
    }

    fn answer(&mut self, tag: &'static str, out: &Result<Value, String>, _: &mut PlaceCx<'_>) {
        if tag == "done" {
            let landed = self.landing.take();
            if out.is_ok() {
                self.done = landed;
            }
        }
    }

    fn returns(&self) -> bool {
        true
    }

    fn save(&self) -> Value {
        let how = match self.how {
            How::Over => "over",
            How::Beside => "beside",
            How::After => "after",
        };
        json!({ "ready": self.ready.id(), "how": how, "size": self.size })
    }

    fn restore(&mut self, state: &Value) {
        if let Some(ready) = state.get("ready").and_then(Value::as_str).and_then(Ready::of) {
            self.ready = ready;
            self.recipe = self.used.get(ready.id()).cloned().unwrap_or_else(|| ready.recipe(500.0));
            self.began = self.recipe.clone();
        }
        self.how = match state.get("how").and_then(Value::as_str) {
            Some("beside") => How::Beside,
            Some("after") => How::After,
            _ => How::Over,
        };
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        let mut used: serde_json::Map<String, Value> = self.used.iter().map(|(id, r)| ((*id).to_string(), json!(r))).collect();
        used.extend(self.set().map(|recipe| (self.ready.id().to_string(), json!(recipe))));
        vec![("change.used", Value::Object(used))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        for (id, kept) in value.as_object().filter(|_| part == "change.used").into_iter().flatten() {
            if let (Some(ready), Ok(recipe)) = (Ready::of(id), serde_json::from_value::<Recipe>(kept.clone())) {
                self.used.insert(ready.id(), recipe.sound());
            }
        }
        if let Some(recipe) = self.used.get(self.ready.id()) {
            self.recipe = recipe.clone();
            self.began = self.recipe.clone();
        }
    }
}

#[cfg(test)]
mod tests;
