//! The same steps for many glyphs, or for copies of them. A recipe is carried out on a copy of the font on a thread of its
//! own, and what comes of it goes into the font as one undo step. The panel Batch Edit (`edit::panels::batch`) shows it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`recipe`] | what a recipe is made of, which glyph comes of which, and its file |
//! | [`steps`] | the steps, their numbers and the commands they become |
//! | [`run`] | carrying a recipe out, and what looks wrong afterwards |
//! | [`skipped`] | the glyphs a run leaves as they are, and why |
//! | [`trial`] | the run that shows what the button will do |

pub mod recipe;
pub mod run;
pub mod skipped;
pub mod steps;
mod trial;

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeSet, HashSet};
use std::io::Read as _;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use craft::host::PickRequest;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::{Session, extensions, file_access};
use glyphcraft_model::Font;
use serde_json::{Value, json};

use self::recipe::{MAX_FILE, Make, Pair, Pairs, Recipe};
use self::run::Order;
use self::skipped::{Report, Skipped, Why};
use self::steps::Step;
use self::trial::{Trial, Wanted};
use super::PlaceCx;
use super::glyphs::data::Known;
use super::release::work::{Desk, Running};
use super::shared::order::{Entry, Kind};
use super::shared::store::View;
use crate::app::plain_text;
use crate::app::targets::BATCH;
use crate::app::tongue::Tongue;
use crate::shell::every_master::LISTED;

craft::ui::words! {
    /// The words of the panel Batch Edit.
    pub struct BatchWords {
        /// The undo step of a recipe with several steps.
        title: "glyphcraftBatch.title" = "Batch Edit";
        // Which glyphs.
        glyphs: "glyphcraftBatch.glyphs" = "Glyphs";
        selected: "glyphcraftBatch.selected" = "Selected glyphs";
        all: "glyphcraftBatch.all" = "All glyphs";
        masters: "glyphcraftBatch.masters" = "Masters";
        all_masters: "glyphcraftBatch.allMasters" = "All masters";
        // The steps.
        add_step: "glyphcraftBatch.addStep" = "Add Step";
        delete_step: "glyphcraftBatch.deleteStep" = "Delete Step";
        weight_step: "glyphcraftBatch.weightStep" = "Change Weight";
        width_step: "glyphcraftBatch.widthStep" = "Change Width";
        corners_step: "glyphcraftBatch.cornersStep" = "Round Corners";
        slant_step: "glyphcraftBatch.slantStep" = "Slant";
        scale_step: "glyphcraftBatch.scaleStep" = "Scale";
        spacing_step: "glyphcraftBatch.spacingStep" = "Change Spacing";
        extremes_step: "glyphcraftBatch.extremesStep" = "Add Extremes";
        overlap_step: "glyphcraftBatch.overlapStep" = "Remove Overlap";
        roughen_step: "glyphcraftBatch.roughenStep" = "Roughen";
        one_width_step: "glyphcraftBatch.oneWidthStep" = "Set Width";
        move_step: "glyphcraftBatch.moveStep" = "Move";
        offset_step: "glyphcraftBatch.offsetStep" = "Offset Curve";
        hatch_step: "glyphcraftBatch.hatchStep" = "Hatch Outline";
        extrude_step: "glyphcraftBatch.extrudeStep" = "Extrude";
        // Their numbers.
        amount: "glyphcraftBatch.amount" = "Amount";
        reset: "glyphcraftBatch.reset" = "Reset";
        left: "glyphcraftBatch.left" = "Left";
        right: "glyphcraftBatch.right" = "Right";
        width: "glyphcraftBatch.width" = "Width";
        horizontal: "glyphcraftBatch.horizontal" = "Horizontal";
        vertical: "glyphcraftBatch.vertical" = "Vertical";
        angle: "glyphcraftBatch.angle" = "Angle";
        segment: "glyphcraftBatch.segment" = "Segment length";
        stems: "glyphcraftBatch.stems" = "Stems";
        stems_keep: "glyphcraftBatch.stemsKeep" = "Keep";
        stems_thinner: "glyphcraftBatch.stemsThinner" = "Scale by half";
        stems_along: "glyphcraftBatch.stemsAlong" = "Scale";
        unit: "glyphcraftBatch.unit" = "Unit";
        units: "glyphcraftBatch.units" = "Units";
        of_stem: "glyphcraftBatch.ofStem" = "% of stem";
        // What comes of them.
        result: "glyphcraftBatch.result" = "Result";
        change_glyphs: "glyphcraftBatch.changeGlyphs" = "Change glyphs";
        new_glyphs: "glyphcraftBatch.newGlyphs" = "New glyphs";
        kind: "glyphcraftBatch.kind" = "Kind";
        copies: "glyphcraftBatch.copies" = "Copies";
        small_caps: "glyphcraftBatch.smallCaps" = "Small Caps";
        scripts: "glyphcraftBatch.scripts" = "Subscripts / Superscripts";
        suffix: "glyphcraftBatch.suffix" = "Suffix";
        bad_suffix: template "glyphcraftBatch.badSuffix" = "Invalid suffix: {text}";
        height: "glyphcraftBatch.height" = "Height";
        x_height: "glyphcraftBatch.xHeight" = "x-height";
        figures: "glyphcraftBatch.figures" = "figures";
        symbols: "glyphcraftBatch.symbols" = "Figures and symbols";
        size: "glyphcraftBatch.size" = "Size";
        stem_width: "glyphcraftBatch.stemWidth" = "Stem width";
        shift: template "glyphcraftBatch.shift" = "Vertical shift {suffix}";
        replace: "glyphcraftBatch.replace" = "Replace existing glyphs";
        existing: "glyphcraftBatch.existing" = "Existing";
        locked: "glyphcraftBatch.locked" = "Locked";
        decomposed: "glyphcraftBatch.decomposed" = "Decomposed";
        // Why a glyph is skipped.
        missing: "glyphcraftBatch.missing" = "Not in the font";
        has_suffix: "glyphcraftBatch.hasSuffix" = "Has the suffix";
        no_capital: "glyphcraftBatch.noCapital" = "No capital";
        no_drawing: "glyphcraftBatch.noDrawing" = "No drawing";
        no_outline: "glyphcraftBatch.noOutline" = "No outline";
        components: "glyphcraftBatch.components" = "Components";
        aligned: "glyphcraftBatch.aligned" = "Automatic alignment";
        no_stem: "glyphcraftBatch.noStem" = "No stem found";
        unsure: "glyphcraftBatch.unsure" = "Nodes might not match";
        no_change: "glyphcraftBatch.noChange" = "Nothing to change";
        not_made: "glyphcraftBatch.notMade" = "Not made";
        failed: "glyphcraftBatch.failed" = "Failed";
        /// The masters a reason is about, and the reason.
        of_masters: template "glyphcraftBatch.ofMasters" = "{names}: {why}";
        // Doing it.
        change: count "glyphcraftBatch.change" = "Change {n} Glyph" | "Change {n} Glyphs";
        add: count "glyphcraftBatch.add" = "Add {n} Glyph" | "Add {n} Glyphs";
        stop: "glyphcraftBatch.stop" = "Stop";
        stopped: "glyphcraftBatch.stopped" = "Stopped";
        moved: "glyphcraftBatch.moved" = "Nothing done: the font changed";
        changed: template "glyphcraftBatch.changed" = "Glyphs changed: {n}";
        changed_skipped: template "glyphcraftBatch.changedSkipped" = "Glyphs changed: {n}, skipped: {skipped}";
        made: template "glyphcraftBatch.made" = "New glyphs: {n}";
        made_skipped: template "glyphcraftBatch.madeSkipped" = "New glyphs: {n}, skipped: {skipped}";
        to_check: template "glyphcraftBatch.toCheck" = "Glyphs to check: {n}";
        // The view of the glyphs.
        view_grid: "glyphcraftBatch.viewGrid" = "Grid";
        view_text: "glyphcraftBatch.viewText" = "Text";
        line_in_use: "glyphcraftBatch.lineInUse" = "Line in use";
        sample_text: "glyphcraftBatch.sampleText" = "Sample Text";
        glyph_size: "glyphcraftBatch.glyphSize" = "Glyph size";
        show_changes: "glyphcraftBatch.showChanges" = "Show Changes";
        close_view: "glyphcraftBatch.closeView" = "Close";
        before: "glyphcraftBatch.before" = "Before";
        after: "glyphcraftBatch.after" = "After";
        not_possible: "glyphcraftBatch.notPossible" = "Not Possible";
        no_glyphs: "glyphcraftBatch.noGlyphs" = "No glyphs";
        /// Why a row of a menu does nothing while the view lies over the canvas.
        covered: "glyphcraftBatch.covered" = "Close the view of Batch Edit first";
        // What the last run did.
        last_run: "glyphcraftBatch.lastRun" = "Last Run";
        run_changed: "glyphcraftBatch.runChanged" = "Changed";
        run_added: "glyphcraftBatch.runAdded" = "Added";
        run_skipped: "glyphcraftBatch.runSkipped" = "Skipped";
        // The file of a recipe.
        save_row: "glyphcraftBatch.saveRow" = "Save Recipe…";
        open_row: "glyphcraftBatch.openRow" = "Open Recipe…";
        save_recipe: "glyphcraftBatch.saveRecipe" = "Save Recipe";
        open_recipe: "glyphcraftBatch.openRecipe" = "Open Recipe";
        recipes: "glyphcraftBatch.recipes" = "Recipes";
        no_recipe: template "glyphcraftBatch.noRecipe" = "Not a recipe: {file}";
        no_window: "glyphcraftBatch.noWindow" = "No file window available";
    }
}

/// The answer of the engine to a run ([`Batch::answer`]).
pub const TAG: &str = "batch";
/// So many drawings are changed by the command itself, in the window; more on a thread of their own.
const BY_COMMAND: usize = 1_500;
/// So many commands are run again in the window; a change made of more lands as a whole.
const COMMANDS: usize = 200;
/// How often a run begins again when the font changed under it.
const TRIES: u8 = 3;
/// So many glyphs open in Edit from the message about a run.
const OPENED: usize = 100;

/// Which glyphs change.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Who {
    /// The ones selected in Glyphs while the held one is among them, else the held one.
    #[default]
    Selected,
    All,
    Kind(Kind),
    /// One of the person's own sets, by its path.
    Own(Vec<String>),
}

/// What is done with the file of a recipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Save,
    Open,
}

/// The glyphs a recipe is about, worked out once for each question and font.
struct Listed {
    doc: (u64, u64),
    who: Who,
    /// The glyphs of [`Who::Selected`] and [`Who::Own`].
    given: Vec<String>,
    make: Make,
    again: bool,
    /// Whether a step works on outlines alone.
    outlines: bool,
    /// Every glyph something could come of, and those of them that are not left out.
    all: Rc<Vec<Pair>>,
    left_out: BTreeSet<Arc<str>>,
    pairs: Rc<Vec<Pair>>,
    /// The glyphs of the question nothing comes of.
    skipped: Rc<Vec<Skipped>>,
    /// How many there are for each reason.
    beside: Vec<(Why, usize)>,
    decomposed: usize,
}

/// What came of a run.
struct Outcome {
    ran: Vec<steps::Command>,
    font: Arc<Font>,
    wrong: HashSet<Arc<str>>,
    /// How many glyphs changed or were made.
    changed: usize,
    skipped: Vec<Skipped>,
}

/// A run under way.
struct Work {
    running: Running<Result<Outcome, String>>,
    base: Arc<Font>,
    pairs: Rc<Vec<Pair>>,
    /// The glyphs nothing comes of, as the panel counted them.
    skipped: Rc<Vec<Skipped>>,
    order: Rc<Order>,
    label: String,
    tries: u8,
}

/// What is said of a run that landed, and the glyphs to open with it.
struct Said {
    words: String,
    opens: Vec<String>,
    last: Last,
}

/// The run that landed last.
#[derive(Clone)]
struct Last {
    report: Rc<Report>,
    /// `report` in the language of the window, and which language that is.
    drawn: Rc<Report>,
    tongue: Option<u64>,
    /// The font before it. While the font is this one the run is undone.
    base: Weak<Font>,
}

impl Last {
    fn new(report: Rc<Report>, base: Weak<Font>, t: &Tongue) -> Last {
        Last { drawn: Rc::new(report.drawn(t)), report, tongue: t.generation(), base }
    }
}

impl Said {
    fn of(pairs: &[Pair], out: &Outcome, last: Last, words: &BatchWords, t: &Tongue) -> Said {
        let Outcome { wrong, font, .. } = out;
        let new = last.report.new;
        let text = if wrong.is_empty() { last.report.words(words, t) } else { words.to_check.fill(&[("n", t.count(wrong.len()).as_str())]) };
        let shows = |pair: &&Pair| if wrong.is_empty() { new && font.glyph(&pair.to).is_some() } else { wrong.contains(&pair.to) };
        let opens = pairs.iter().filter(shows).take(OPENED).map(|pair| pair.to.to_string()).collect();
        Said { words: text, opens, last }
    }

    fn say(self, cx: &mut PlaceCx<'_>) {
        if self.opens.is_empty() {
            cx.say_undo(self.words);
        } else {
            cx.say_open(self.words, self.opens);
        }
    }
}

/// A recipe, the glyphs it is for, and the run under way.
#[derive(Default)]
pub struct Batch {
    doc: Option<u64>,
    recipe: Recipe,
    /// The recipe is somebody's, also once it is empty again.
    own: bool,
    pub who: Who,
    /// The glyphs that stay as they are although the recipe is for them, by the names of what would come of them.
    pub left_out: BTreeSet<Arc<str>>,
    known: Known,
    /// The own sets are read again.
    known_due: bool,
    listed: Option<Listed>,
    work: Option<Work>,
    /// What is said once the engine answers.
    landing: Option<Said>,
    last: Option<Last>,
    /// The panel has not shown the last run yet.
    unseen: bool,
    /// How many runs changed the font.
    landed: u64,
    trial: Trial,
    due: Option<File>,
    /// What came of a file window: the recipe that was opened, or why there is none.
    came: Rc<Cell<Option<Result<Recipe, String>>>>,
}

/// Carries `order` out on a copy of the font and looks at what came of it.
fn work(session: &mut Session, desk: &Desk, order: &Order, pairs: &[Pair]) -> Result<Outcome, String> {
    let font = |session: &Session| session.doc().map(|d| Arc::clone(&d.font)).map_err(|e| e.to_string());
    let before = font(session)?;
    let from: Vec<&str> = pairs.iter().map(|p| &*p.from).collect();
    let mixed_before: HashSet<String> = run::mixed(session, &from).into_iter().collect();
    let (ran, notes) = run::carry_out(session, desk, order, pairs)?;
    let after = font(session)?;
    let to: Vec<&str> = pairs.iter().map(|p| &*p.to).filter(|name| after.glyph(name).is_some()).collect();
    let mixed: HashSet<String> = run::mixed(session, &to).into_iter().collect();
    let changing: HashSet<&str> = to.iter().copied().collect();
    let (mut wrong, mut changed, mut skipped) = (HashSet::new(), 0, Vec::new());
    for pair in pairs {
        if desk.stopped() {
            return Err(String::new());
        }
        let blend = mixed.contains(&*pair.to) && !mixed_before.contains(&*pair.from);
        if blend || notes.is_twisted(&pair.to) || run::fault(&before, &after, pair, &order.masters).is_some() {
            wrong.insert(Arc::clone(&pair.to));
        }
        let (did, left) = notes.outcome(&before, &after, pair, &order.masters, &changing);
        changed += usize::from(did);
        skipped.extend(left);
    }
    Ok(Outcome { ran, font: after, wrong, changed, skipped })
}

/// Carries `wanted` out on a copy of the font, on a thread of its own.
fn begin(wanted: &Wanted, tries: u8, cx: &mut PlaceCx<'_>) -> Option<Work> {
    cx.end();
    let base = Arc::clone(&cx.view.doc.font);
    let Wanted { pairs, skipped, order, label } = wanted;
    let (some, how) = ((**pairs).clone(), (**order).clone());
    let job = move |session: &mut Session, desk: &Desk| work(session, desk, &how, &some);
    let running = Running::start(cx, "batch edit", job)?;
    Some(Work { running, base, pairs: Rc::clone(pairs), skipped: Rc::clone(skipped), order: Rc::clone(order), label: label.clone(), tries })
}

/// The recipe in the file at `path`; `None` when it is something else.
fn read(path: &Path) -> Result<Option<Recipe>, String> {
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    let file = file_access::open(path).map_err(said)?;
    let mut bytes = Vec::new();
    let most = u64::try_from(MAX_FILE).unwrap_or(u64::MAX).saturating_add(1);
    file.take(most).read_to_end(&mut bytes).map_err(said)?;
    Ok(if bytes.len() > MAX_FILE { None } else { Recipe::read(&bytes) })
}

impl Batch {
    pub fn recipe(&self) -> &Recipe {
        &self.recipe
    }

    /// The recipe is `recipe` from now on. A run under way keeps the one it began with.
    pub fn set(&mut self, recipe: Recipe) {
        self.recipe = recipe.sound();
        self.own = true;
    }

    /// The recipe as this computer keeps it; nothing until somebody made one.
    pub fn kept(&self) -> Value {
        if self.own { json!(self.recipe) } else { Value::Null }
    }

    pub fn take_kept(&mut self, value: &Value) {
        // What cannot be read is left alone.
        if let Ok(recipe) = serde_json::from_value::<Recipe>(value.clone()) {
            self.set(recipe);
        }
    }

    /// The file window opens in the next pass.
    pub fn ask_file(&mut self, what: File) {
        self.due = Some(what);
    }

    /// The panel came to show: sets may have been made since.
    pub fn shown_again(&mut self) {
        self.known_due = true;
    }

    /// The person's own sets, by their paths, with their names and how many glyphs they have.
    pub fn own_sets(&self) -> impl Iterator<Item = (&Vec<String>, &str, usize)> {
        self.known.own.iter().map(|own| (&own.path, own.name.as_str(), own.names.len()))
    }

    /// What goes on whether the panel shows or not: a run lands, a file window opens and answers. Call it in every pass.
    pub fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<BatchWords>();
        let id = cx.view.doc.id;
        if self.doc.replace(id) != Some(id) {
            self.stop();
            self.work = None;
            self.landing = None;
            self.last = None;
            self.listed = None;
            self.left_out.clear();
            self.trial.end();
            self.known_due = true;
        }
        let t = Tongue::of(ui);
        if let Some(last) = self.last.as_mut().filter(|last| last.tongue != t.generation()) {
            *last = Last::new(Rc::clone(&last.report), Weak::clone(&last.base), &t);
        }
        if let Some(what) = self.due.take() {
            self.file(what, ui, cx, &words);
        }
        match self.came.take() {
            Some(Ok(recipe)) => self.set(recipe),
            Some(Err(why)) => cx.say(why),
            None => {}
        }
        self.land(ui, cx, &words);
    }

    fn file(&self, what: File, ui: &Ui, cx: &mut PlaceCx<'_>, words: &BatchWords) {
        let (came, ctx, t) = (Rc::clone(&self.came), ui.ctx().clone(), Tongue::of(ui));
        let no_window = BatchWords::english().no_window;
        let kind = |request: PickRequest| request.filter(words.recipes.as_str(), &["json"]);
        match what {
            File::Save => {
                let request = kind(PickRequest::save("recipe").title(words.save_recipe.as_str()));
                let request = request.file_name("Recipe.json").suggested_extension("json");
                let text = self.recipe.written();
                cx.pick(request, no_window.as_str(), move |path| {
                    if let Err(why) = extensions::write_file(&path, text.as_bytes()) {
                        came.set(Some(Err(plain_text::refusal(&t, &why, None))));
                        ctx.request_repaint();
                    }
                    None
                });
            }
            File::Open => {
                let request = kind(PickRequest::open("recipe").title(words.open_recipe.as_str()));
                let other = words.no_recipe.clone();
                cx.pick(request, no_window.as_str(), move |path| {
                    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
                    let recipe = read(&path)
                        .map_err(|why| plain_text::refusal(&t, &why, None))
                        .and_then(|found| found.ok_or_else(|| other.fill(&[("file", name.as_str())])));
                    came.set(Some(recipe));
                    ctx.request_repaint();
                    None
                });
            }
        }
    }

    /// The glyphs of [`Who::Selected`] and [`Who::Own`].
    fn given<'a>(&'a self, cx: &'a mut PlaceCx<'_>) -> Cow<'a, [String]> {
        match &self.who {
            Who::All | Who::Kind(_) => Cow::Borrowed(&[]),
            Who::Own(path) => {
                let own = self.known.own.iter().find(|own| own.path == *path);
                Cow::Borrowed(own.map(|own| own.names.as_slice()).unwrap_or_default())
            }
            Who::Selected => {
                let held = Arc::clone(&cx.glyph);
                let there = cx.view.doc.font.glyph(&held).is_some();
                let selected = &cx.old_window().view.font_view.selected;
                if there && !selected.iter().any(|name| **name == *held) {
                    Cow::Owned(vec![held.to_string()])
                } else {
                    Cow::Borrowed(selected.as_slice())
                }
            }
        }
    }

    /// Brings the list of glyphs in line with the question and the font.
    pub fn list(&mut self, cx: &mut PlaceCx<'_>) {
        if std::mem::take(&mut self.known_due) || (!cx.changing() && self.known.own_is_stale(cx)) {
            self.known.read_own(cx);
        }
        let doc = Rc::clone(&cx.view.doc);
        let at = (doc.id, doc.revision);
        let outlines = self.recipe.steps.iter().any(Step::needs_outlines);
        let given = self.given(cx);
        let same = |l: &Listed| {
            (l.doc, l.outlines, l.again) == (at, outlines, self.recipe.again)
                && l.who == self.who
                && l.make == self.recipe.make
                && *l.given == *given
                && l.left_out == self.left_out
        };
        if self.listed.as_ref().is_some_and(same) {
            return;
        }
        let given = given.into_owned();
        let names: Vec<Arc<str>> = match &self.who {
            Who::Selected | Who::Own(_) => given.iter().map(|name| Arc::from(name.as_str())).collect(),
            Who::All => doc.order.letters().map(|e| Arc::clone(&e.name)).collect(),
            Who::Kind(kind) => {
                let range = doc.order.sections.iter().find(|(k, _)| k == kind).map(|(_, range)| range.clone()).unwrap_or_default();
                doc.order.entries.get(range).unwrap_or_default().iter().map(|e| Arc::clone(&e.name)).collect()
            }
        };
        let data = cx.old_window().session.glyph_data().ok();
        let Pairs { list, mut skipped } = recipe::pairs(&doc.font, data.as_deref(), &self.recipe, &names);
        if self.who == Who::All {
            let blank = |entry: &&Entry| entry.kind == Kind::Blank;
            skipped.extend(doc.order.entries.iter().filter(blank).map(|entry| Skipped::new(&entry.name, Why::Empty)));
        }
        let mut beside: Vec<(Why, usize)> = Vec::new();
        for (why, _) in skipped.iter().flat_map(|one| &one.why) {
            match beside.iter_mut().find(|(known, _)| known == why) {
                Some((_, count)) => *count += 1,
                None => beside.push((why.clone(), 1)),
            }
        }
        let all = Rc::new(list);
        let stays = |pair: &&Pair| !self.left_out.contains(&pair.to);
        let pairs = if self.left_out.is_empty() { Rc::clone(&all) } else { Rc::new(all.iter().filter(stays).cloned().collect()) };
        let decomposed = if outlines { run::alone(&doc.font, &pairs) } else { 0 };
        let (who, make, again) = (self.who.clone(), self.recipe.make.clone(), self.recipe.again);
        let (left_out, skipped) = (self.left_out.clone(), Rc::new(skipped));
        self.listed = Some(Listed { doc: at, who, given, make, again, outlines, all, left_out, pairs, skipped, beside, decomposed });
    }

    /// How many glyphs change or are made.
    pub fn count(&self) -> usize {
        self.listed.as_ref().map_or(0, |l| l.pairs.len())
    }

    /// Every glyph something could come of, also those that are left out.
    pub fn all(&self) -> Rc<Vec<Pair>> {
        self.listed.as_ref().map(|l| Rc::clone(&l.all)).unwrap_or_default()
    }

    /// The glyphs of the question nothing can come of, and why.
    pub fn skipped(&self) -> Rc<Vec<Skipped>> {
        self.listed.as_ref().map(|l| Rc::clone(&l.skipped)).unwrap_or_default()
    }

    /// How many runs changed the font so far.
    pub fn landed(&self) -> u64 {
        self.landed
    }

    /// Whether the last run passed glyphs by.
    pub fn passed_by(&self) -> bool {
        self.last.as_ref().is_some_and(|last| !last.report.skipped.is_empty())
    }

    /// Works out what the button would do now, for [`Batch::tried`]. Call it in every pass that shows it.
    pub fn try_out(&mut self, cx: &mut PlaceCx<'_>) {
        // The run of the button has the thread, and what is dragged in the font is not in it yet.
        if self.work.is_some() || self.landing.is_some() || cx.old_window().session.interaction().is_some() {
            return;
        }
        let wanted = self.wanted(cx);
        self.trial.go_on(wanted.as_ref(), cx);
    }

    /// The font as the steps would leave it ([`Trial::view`]).
    pub fn tried(&self) -> Option<View> {
        self.trial.view()
    }

    /// The glyphs the steps would leave as they are, with the reason.
    pub fn untouched(&self) -> &[Skipped] {
        self.trial.left()
    }

    /// Why the steps cannot be carried out.
    pub fn refusal(&self) -> Option<&str> {
        self.trial.refusal()
    }

    /// As [`Trial::fulfil`].
    pub fn fulfil(&mut self) -> bool {
        self.trial.fulfil()
    }

    /// Nobody looks at what the steps would do any more.
    pub fn end_trial(&mut self) {
        self.trial.end();
    }

    /// Why glyphs are left out, with how many there are for each reason.
    pub fn beside(&self) -> Vec<(Why, usize)> {
        self.listed.as_ref().map(|l| l.beside.clone()).unwrap_or_default()
    }

    /// How many glyphs have components that become outlines.
    pub fn decomposed(&self) -> usize {
        self.listed.as_ref().map_or(0, |l| l.decomposed)
    }

    /// What the last run did to `font`, unless it is undone.
    pub fn report(&self, font: &Arc<Font>) -> Option<Rc<Report>> {
        let last = self.last.as_ref().filter(|last| !std::ptr::eq(last.base.as_ptr(), Arc::as_ptr(font)))?;
        Some(Rc::clone(&last.drawn))
    }

    /// Whether the last run landed since this was asked.
    pub fn take_unseen(&mut self) -> bool {
        std::mem::take(&mut self.unseen)
    }

    /// How far the run under way is, 0 to 1.
    pub fn progress(&self) -> Option<f32> {
        self.work.as_ref().map(|work| work.running.desk.progress().part())
    }

    pub fn stop(&self) {
        if let Some(work) = &self.work {
            work.running.desk.stop();
        }
    }

    /// Whether [`Batch::go`] does something now.
    pub fn can_go(&self) -> bool {
        self.work.is_none() && self.landing.is_none() && self.count() > 0 && !self.recipe.idle()
    }

    /// Carries the recipe out, on a thread of its own.
    pub fn go(&mut self, cx: &mut PlaceCx<'_>) {
        // A press on the button also enters what was being typed.
        self.list(cx);
        if !self.can_go() {
            return;
        }
        let Some(wanted) = self.wanted(cx) else { return };
        self.last = None;
        let tried = self.trial.take(&wanted, &cx.view.doc.font).filter(|_| cx.old_window().session.interaction().is_none());
        self.work = tried.or_else(|| begin(&wanted, 0, cx));
        // What the trial made lands in the next pass.
        if let Some(ctx) = &cx.old_window().window {
            ctx.request_repaint();
        }
    }

    /// What the button would do now. `None` when it would change nothing.
    fn wanted(&self, cx: &PlaceCx<'_>) -> Option<Wanted> {
        let listed = self.listed.as_ref().filter(|l| !l.pairs.is_empty() && !self.recipe.idle())?;
        let (pairs, skipped) = (Rc::clone(&listed.pairs), Rc::clone(&listed.skipped));
        let held = cx.view.weight().and_then(|w| w.nearest()).filter(|_| self.recipe.one_weight && !self.recipe.makes_new());
        let masters: Vec<String> = held.map_or_else(|| cx.view.doc.font.masters.iter().map(|m| m.id.clone()).collect(), |id| vec![id.to_string()]);
        let order = Rc::new(Order { recipe: self.recipe.clone(), masters, sample: run::sample(&pairs) });
        let english = BatchWords::english();
        let label = match self.recipe.steps.as_slice() {
            [step] if !self.recipe.makes_new() => step.kind.title(&english),
            _ => english.title.as_str(),
        };
        Some(Wanted { pairs, skipped, order, label: label.to_string() })
    }

    /// Takes what a run made into the font, as one undo step.
    fn land(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, words: &BatchWords) {
        let Some(work) = self.work.take() else { return };
        let t = Tongue::of(ui);
        // Something else is being moved: it becomes an undo step first.
        if cx.old_window().session.interaction().is_some() {
            self.work = Some(work);
            return;
        }
        let mut out = match work.running.take() {
            None => {
                self.work = Some(work);
                return;
            }
            Some(Ok(Ok(out))) => out,
            Some(Ok(Err(error)) | Err(error)) => {
                cx.say(if error.is_empty() { words.stopped.as_str().to_string() } else { plain_text::refusal(&t, &error, Some(&cx.view.doc.font)) });
                return;
            }
        };
        if !Arc::ptr_eq(&work.base, &cx.view.doc.font) {
            if work.tries < TRIES {
                let Work { pairs, skipped, order, label, tries, .. } = work;
                self.work = begin(&Wanted { pairs, skipped, order, label }, tries + 1, cx);
            } else {
                cx.say(words.moved.as_str());
            }
            return;
        }
        let skipped = work.skipped.iter().cloned().chain(std::mem::take(&mut out.skipped)).collect();
        let report = Rc::new(Report { new: work.order.recipe.makes_new(), changed: out.changed, skipped });
        self.unseen = true;
        if out.changed == 0 {
            // Nothing to undo.
            cx.say(report.words(words, &t));
            self.last = Some(Last::new(report, Weak::new(), &t));
            ui.ctx().request_repaint();
            return;
        }
        let said = Said::of(&work.pairs, &out, Last::new(report, Arc::downgrade(&work.base), &t), words, &t);
        if out.ran.len() <= COMMANDS && work.pairs.len().saturating_mul(work.order.masters.len()) <= BY_COMMAND {
            // The same commands again, so that they can be recorded and repeated like any others.
            let steps: Vec<Value> = out.ran.iter().map(|(id, params)| json!({ "command": id, "params": params })).collect();
            self.landing = Some(said);
            // Its own choice of masters counts, also when it is a single one. Of several those that match stay alike.
            let every = if work.order.masters.len() > 1 { json!(LISTED) } else { json!(false) };
            cx.ask(TAG, BATCH, json!({ "label": work.label, "steps": steps, "everyMaster": every }));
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
                self.landed += 1;
                self.last = Some(said.last.clone());
                said.say(cx);
            }
            Err(error) => cx.say(plain_text::refusal(&t, &error.to_string(), Some(&cx.view.doc.font))),
        }
        ui.ctx().request_repaint();
    }

    /// The engine's answer to [`TAG`]. The window says why it refused.
    pub fn answer(&mut self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        if let Some(said) = self.landing.take()
            && out.is_ok()
        {
            self.landed += 1;
            self.last = Some(said.last.clone());
            said.say(cx);
        }
    }
}
