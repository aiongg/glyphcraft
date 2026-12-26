//! The same steps for many glyphs, or for copies of them. A recipe is carried out on a copy of the font on a thread of its
//! own, and what comes of it goes into the font as one undo step. The panel Batch Edit (`edit::panels::batch`) shows it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`recipe`] | what a recipe is made of, which glyph comes of which, and its file |
//! | [`steps`] | the steps, their numbers and the commands they become |
//! | [`plan`] | the glyphs of the steps that find them themselves, in groups |
//! | [`run`] | carrying a recipe out, and what looks wrong afterwards |
//! | [`skipped`] | the glyphs a run leaves as they are, and why |
//! | [`trial`] | the run that shows what the button will do |

pub mod export;
mod linked;
pub mod plan;
pub mod recipe;
pub mod run;
pub mod skipped;
pub mod steps;
mod trial;

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, HashSet};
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

use self::plan::{Answer, Group, Planned, Question, Scope, Section, Take};
use self::recipe::{MAX_FILE, Make, Pair, Pairs, Recipe};
use self::run::Order;
use self::skipped::{Report, Skipped, Why};
use self::steps::{Kind as Does, Step};
use self::trial::{Trial, Wanted};
use super::PlaceCx;
use super::glyphs::data::Known;
use super::release::work::{Checked, Desk, Running};
use super::shared::doc::Doc;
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
        current_set: "glyphcraftBatch.currentSet" = "Current set";
        masters: "glyphcraftBatch.masters" = "Masters";
        all_masters: "glyphcraftBatch.allMasters" = "All masters";
        // The steps.
        add_step: "glyphcraftBatch.addStep" = "Add Step";
        delete_step: "glyphcraftBatch.deleteStep" = "Delete Step";
        shape_step: "glyphcraftBatch.shapeStep" = "Add Shape";
        accent_step: "glyphcraftBatch.accentStep" = "Add Accent";
        replace_step: "glyphcraftBatch.replaceStep" = "Replace Component";
        replace_shape_step: "glyphcraftBatch.replaceShapeStep" = "Replace Shape";
        redraw_step: "glyphcraftBatch.redrawStep" = "Redraw from Other Masters";
        /// A step for one master and one for all of them, which a recipe from a file can have.
        masters_clash: "glyphcraftBatch.mastersClash" = "Steps need different masters";
        weight_step: "glyphcraftBatch.weightStep" = "Change Weight";
        width_step: "glyphcraftBatch.widthStep" = "Change Width";
        corners_step: "glyphcraftBatch.cornersStep" = "Round Corners";
        slant_step: "glyphcraftBatch.slantStep" = "Slant";
        scale_step: "glyphcraftBatch.scaleStep" = "Scale";
        spacing_step: "glyphcraftBatch.spacingStep" = "Change Spacing";
        auto_space_step: "glyphcraftBatch.autoSpaceStep" = "Auto Space";
        extremes_step: "glyphcraftBatch.extremesStep" = "Add Extremes";
        overlap_step: "glyphcraftBatch.overlapStep" = "Remove Overlap";
        roughen_step: "glyphcraftBatch.roughenStep" = "Roughen";
        one_width_step: "glyphcraftBatch.oneWidthStep" = "Set Width";
        move_step: "glyphcraftBatch.moveStep" = "Move";
        offset_step: "glyphcraftBatch.offsetStep" = "Offset Curve";
        hatch_step: "glyphcraftBatch.hatchStep" = "Hatch Outline";
        extrude_step: "glyphcraftBatch.extrudeStep" = "Extrude";
        // What they are given.
        shape: "glyphcraftBatch.shape" = "Shape";
        find_shape: "glyphcraftBatch.findShape" = "Find Shape";
        no_shapes: "glyphcraftBatch.noShapes" = "No shapes";
        accent: "glyphcraftBatch.accent" = "Accent";
        find_accent: "glyphcraftBatch.findAccent" = "Find Accent";
        no_accents: "glyphcraftBatch.noAccents" = "No accents";
        from: "glyphcraftBatch.from" = "From";
        to: "glyphcraftBatch.to" = "To";
        find_component: "glyphcraftBatch.findComponent" = "Find Component";
        no_components: "glyphcraftBatch.noComponents" = "No components";
        find_glyph: "glyphcraftBatch.findGlyph" = "Find Glyph";
        baseline: "glyphcraftBatch.baseline" = "Baseline";
        cap_height: "glyphcraftBatch.capHeight" = "Cap height";
        ascender: "glyphcraftBatch.ascender" = "Ascender";
        descender: "glyphcraftBatch.descender" = "Descender";
        side: "glyphcraftBatch.side" = "Side";
        both: "glyphcraftBatch.both" = "Both";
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
        method: "glyphcraftBatch.method" = "Method";
        optical: "glyphcraftBatch.optical" = "Optical";
        tight: "glyphcraftBatch.tight" = "Tight";
        fixed: "glyphcraftBatch.fixed" = "Fixed";
        distance: "glyphcraftBatch.distance" = "Distance";
        sidebearings: "glyphcraftBatch.sidebearings" = "Sidebearings";
        /// The glyphs whose spacing the others follow.
        spaced_like: "glyphcraftBatch.spacedLike" = "Spaced like";
        add_glyph: "glyphcraftBatch.addGlyph" = "Add Glyph";
        remove_glyph: "glyphcraftBatch.removeGlyph" = "Remove Glyph";
        // What comes of them.
        result: "glyphcraftBatch.result" = "Result";
        change_glyphs: "glyphcraftBatch.changeGlyphs" = "Change glyphs";
        new_glyphs: "glyphcraftBatch.newGlyphs" = "New glyphs";
        // The steps as filters of the instances.
        add_export: "glyphcraftBatch.addExport" = "Add to Export";
        all_instances: "glyphcraftBatch.allInstances" = "All Instances";
        added_export: "glyphcraftBatch.addedExport" = "Added to export";
        one_master: "glyphcraftBatch.oneMaster" = "One master only";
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
        no_capital: "glyphcraftBatch.noCapital" = "No uppercase";
        no_drawing: "glyphcraftBatch.noDrawing" = "No drawing";
        no_outline: "glyphcraftBatch.noOutline" = "No outline";
        components: "glyphcraftBatch.components" = "Components";
        aligned: "glyphcraftBatch.aligned" = "Automatic alignment";
        no_stem: "glyphcraftBatch.noStem" = "No stem found";
        unsure: "glyphcraftBatch.unsure" = "Nodes might not match";
        no_change: "glyphcraftBatch.noChange" = "Nothing to change";
        not_made: "glyphcraftBatch.notMade" = "Not made";
        failed: "glyphcraftBatch.failed" = "Failed";
        // Why a step that finds its glyphs skips one.
        the_shape: "glyphcraftBatch.theShape" = "The shape itself";
        no_height: "glyphcraftBatch.noHeight" = "No such height";
        open_paths: "glyphcraftBatch.openPaths" = "Open paths";
        damaged: "glyphcraftBatch.damaged" = "Damaged drawing";
        too_complex: "glyphcraftBatch.tooComplex" = "Too many points";
        no_end: "glyphcraftBatch.noEnd" = "No flat stem end";
        direction: "glyphcraftBatch.direction" = "Wrong path direction";
        short_end: "glyphcraftBatch.shortEnd" = "Stem end too short";
        no_shape: "glyphcraftBatch.noShape" = "Shape not drawn";
        right_only: "glyphcraftBatch.rightOnly" = "Can’t be mirrored";
        unfitted: "glyphcraftBatch.unfitted" = "Shape doesn’t fit";
        full: "glyphcraftBatch.full" = "Too many hints";
        locked_path: "glyphcraftBatch.lockedPath" = "Locked path";
        own_drawing: "glyphcraftBatch.ownDrawing" = "Own drawing";
        unlike: "glyphcraftBatch.unlike" = "Built differently";
        no_letter: "glyphcraftBatch.noLetter" = "Base letter missing";
        no_accent: "glyphcraftBatch.noAccent" = "Not used with this accent";
        unused: "glyphcraftBatch.unused" = "Component not used";
        unsearched: "glyphcraftBatch.unsearched" = "Not searched";
        no_width: "glyphcraftBatch.noWidth" = "No width";
        linked: "glyphcraftBatch.linked" = "Linked sidebearings";
        no_pattern: "glyphcraftBatch.noPattern" = "No glyph to space like";
        other_widths: "glyphcraftBatch.otherWidths" = "Widths of another master";
        /// None of the glyphs whose spacing the others follow is drawn.
        not_drawn: template "glyphcraftBatch.notDrawn" = "Not drawn: {glyphs}";
        // How far the search for the glyphs of the steps is.
        searching: "glyphcraftBatch.searching" = "Searching…";
        /// The glyph at which the search became more work than one run may take.
        search_ended: template "glyphcraftBatch.searchEnded" = "Search stopped at {glyph}";
        /// A glyph a step names and the font lacks.
        lacking: template "glyphcraftBatch.lacking" = "Not in the font: {glyph}";
        // The groups of glyphs that are off at first.
        other_shape: "glyphcraftBatch.otherShape" = "Other Shape";
        other_accent: "glyphcraftBatch.otherAccent" = "Other Accent";
        other_glyphs: "glyphcraftBatch.otherGlyphs" = "Other Glyphs";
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
    /// The glyph set that Glyphs shows.
    Set,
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

/// Which glyphs a recipe is for, asked once for each choice and font.
struct Asked {
    doc: (u64, u64),
    who: Who,
    /// The glyphs of [`Who::Selected`] and [`Who::Own`].
    given: Vec<String>,
    make: Make,
    again: bool,
    /// Whether a step works on outlines alone.
    outlines: bool,
    /// Whether the glyphs are those the steps find ([`Recipe::finds`]).
    finds: bool,
    /// The steps that find them and have something to do, with their places in the recipe.
    steps: Vec<(usize, Step)>,
    /// The one master that changes.
    layer: Option<String>,
    /// A glyph a step names and the font lacks.
    lacks: Option<String>,
    /// A step has no glyph to follow and waits for a number ([`Step::waits`]).
    waits: bool,
    /// What the engine has to answer first; `None` when there is nothing to ask.
    question: Option<Question>,
}

/// What the panel and the view were set to.
#[derive(PartialEq)]
struct Begun {
    recipe: Recipe,
    who: Who,
    /// The glyphs of [`Who::Selected`] and [`Who::Own`].
    given: Vec<String>,
    turned: BTreeMap<Arc<str>, bool>,
}

/// The glyphs a recipe is about. While a question is open it is the list of before.
#[derive(Default)]
struct Listed {
    /// The font it is of, when no question was asked for it, else the question.
    doc: Option<(u64, u64)>,
    of: Option<Question>,
    /// Whether a step works on outlines alone.
    outlines: bool,
    /// Every glyph something could come of, group by group.
    all: Rc<Vec<Pair>>,
    /// The groups of the glyphs the steps found, and none for a recipe whose glyphs are all on from the start.
    groups: HashMap<Arc<str>, Group>,
    sections: Rc<Vec<Section>>,
    turned: BTreeMap<Arc<str>, bool>,
    /// Those of `all` that take part.
    pairs: Rc<Vec<Pair>>,
    /// The glyphs each step takes that finds them.
    takes: Arc<BTreeMap<usize, Take>>,
    /// The glyphs of the question nothing comes of.
    skipped: Rc<Vec<Skipped>>,
    /// How many there are for each reason.
    beside: Vec<(Why, usize)>,
    decomposed: usize,
}

/// How many of `skipped` there are for each reason.
fn counted(skipped: &[Skipped]) -> Vec<(Why, usize)> {
    let mut out: Vec<(Why, usize)> = Vec::new();
    for (why, _) in skipped.iter().flat_map(|one| &one.why) {
        match out.iter_mut().find(|(known, _)| known.is_like(why)) {
            Some((_, count)) => *count += 1,
            None => out.push((why.clone(), 1)),
        }
    }
    out
}

/// The recipe and the choice of glyphs somebody had when a command brought a step of its own ([`Batch::lead`]).
struct Aside {
    recipe: Recipe,
    who: Who,
}

/// What came of a run.
struct Outcome {
    ran: Vec<steps::Command>,
    font: Arc<Font>,
    wrong: HashSet<Arc<str>>,
    /// How many glyphs changed or were made.
    changed: usize,
    skipped: Vec<Skipped>,
    /// Checks were left out ([`Session::leave_out_checks`]): good to show, not to keep.
    unchecked: bool,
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
    /// It leaves out the checks that take long.
    quick: bool,
}

impl Work {
    /// Whether `out`, what came of it, is what a run with all checks gives. Without them a master may have been put back that keeps
    /// its change, so another step may be refused, too.
    fn is_final(&self, out: &Result<Outcome, String>) -> bool {
        out.as_ref().map_or(!self.quick, |out| !out.unchecked)
    }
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
    /// What was in place of the recipe and of `who` before a command brought its step.
    aside: Option<Aside>,
    /// The glyphs somebody switched, by the names of what would come of them, and whether they are on. The others are as their
    /// group is at first.
    pub turned: BTreeMap<Arc<str>, bool>,
    known: Known,
    /// The own sets are read again.
    known_due: bool,
    asked: Option<Asked>,
    /// What the engine says of [`Asked::question`].
    plan: Checked<Question, Result<Vec<Answer>, String>>,
    listed: Option<Listed>,
    work: Option<Work>,
    /// What is said once the engine answers.
    landing: Option<Said>,
    last: Option<Last>,
    /// The panel has not shown the last run yet.
    unseen: bool,
    /// How many runs changed the font.
    landed: u64,
    /// What the run under way was begun with.
    begun: Option<Begun>,
    trial: Trial,
    due: Option<File>,
    /// What came of a file window: the recipe that was opened, or why there is none.
    came: Rc<Cell<Option<Result<Recipe, String>>>>,
}

/// The one master `recipe` changes; `None` when it changes all of them.
fn one_master(recipe: &Recipe, cx: &PlaceCx<'_>) -> Option<String> {
    let held = cx.view.weight().and_then(|w| w.nearest()).filter(|_| recipe.for_one_master() && !recipe.makes_new());
    held.map(|id| id.to_string())
}

/// The masters `recipe` changes.
pub fn masters_of(recipe: &Recipe, cx: &PlaceCx<'_>) -> Vec<String> {
    one_master(recipe, cx).map_or_else(|| cx.view.doc.font.masters.iter().map(|m| m.id.clone()).collect(), |id| vec![id])
}

/// Carries `order` out on a copy of the font and looks at what came of it.
fn work(session: &mut Session, desk: &Desk, order: &Order, pairs: &[Pair]) -> Result<Outcome, String> {
    let font = |session: &Session| session.doc().map(|d| Arc::clone(&d.font)).map_err(|e| e.to_string());
    let before = font(session)?;
    // A letter that an accent makes is not there yet.
    let from: Vec<&str> = pairs.iter().map(|p| &*p.from).filter(|name| before.glyph(name).is_some()).collect();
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
        // What gives the others their spacing keeps its own, and nobody has to be told.
        let meant =
            |left: &Skipped| matches!(left.why.as_slice(), [(Why::NoChange, _)]) && order.recipe.steps.iter().all(|step| step.keeps(&pair.to));
        skipped.extend(left.filter(|left| !meant(left)));
    }
    Ok(Outcome { ran, font: after, wrong, changed, skipped, unchecked: session.left_out_checks() })
}

/// Carries `wanted` out on a copy of the font, on a thread of its own; a `quick` run leaves out the checks that take long.
fn begin(wanted: &Wanted, tries: u8, quick: bool, cx: &mut PlaceCx<'_>) -> Option<Work> {
    cx.end();
    let base = Arc::clone(&cx.view.doc.font);
    let Wanted { pairs, skipped, order, label } = wanted;
    let (some, how) = ((**pairs).clone(), (**order).clone());
    let job = move |session: &mut Session, desk: &Desk| {
        if quick {
            session.leave_out_checks();
        }
        work(session, desk, &how, &some)
    };
    let running = Running::start(cx, "batch edit", job)?;
    Some(Work { running, base, pairs: Rc::clone(pairs), skipped: Rc::clone(skipped), order: Rc::clone(order), label: label.clone(), tries, quick })
}

/// What `work` was for once more, with all checks.
fn begin_in_full(work: Work, cx: &mut PlaceCx<'_>) -> Option<Work> {
    let Work { pairs, skipped, order, label, tries, .. } = work;
    begin(&Wanted { pairs, skipped, order, label }, tries, false, cx)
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
        self.own |= self.aside.is_none();
    }

    /// A command brings `step`: it is the recipe, for `who`, until [`Batch::end_lead`]. Somebody's own recipe and choice of
    /// glyphs are set aside meanwhile; a second step takes the place of the first.
    pub fn lead(&mut self, step: Step, who: Who) {
        // A master that is spaced already is not spaced again with the one in use.
        let one_weight = step.kind == Does::Space;
        let recipe = std::mem::replace(&mut self.recipe, Recipe { steps: vec![step], one_weight, ..Recipe::default() }.sound());
        let who = std::mem::replace(&mut self.who, who);
        self.aside.get_or_insert(Aside { recipe, who });
        self.start_again();
    }

    /// Somebody's own recipe and choice of glyphs are back.
    pub fn end_lead(&mut self) {
        if let Some(Aside { recipe, who }) = self.aside.take() {
            (self.recipe, self.who) = (recipe, who);
            self.start_again();
        }
    }

    /// Another recipe is there at once: nothing of the list of before is about it.
    fn start_again(&mut self) {
        self.turned.clear();
        self.listed = None;
    }

    /// The recipe as this computer keeps it, which is never one that a command brought; nothing until somebody made one.
    pub fn kept(&self) -> Value {
        if self.own { json!(self.aside.as_ref().map_or(&self.recipe, |aside| &aside.recipe)) } else { Value::Null }
    }

    pub fn take_kept(&mut self, value: &Value) {
        // What cannot be read is left alone.
        let Ok(recipe) = serde_json::from_value::<Recipe>(value.clone()) else { return };
        match &mut self.aside {
            Some(aside) => (aside.recipe, self.own) = (recipe.sound(), true),
            None => self.set(recipe),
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
            (self.asked, self.listed) = (None, None);
            self.plan = Checked::default();
            self.turned.clear();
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
            Some(Ok(recipe)) => {
                // Who opens a file wants to keep it, and for their own choice of glyphs.
                self.end_lead();
                self.set(recipe);
            }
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

    /// The glyphs of [`Who::Selected`], [`Who::Set`] and [`Who::Own`].
    fn given<'a>(&'a self, cx: &'a mut PlaceCx<'_>) -> Cow<'a, [String]> {
        match &self.who {
            Who::All | Who::Kind(_) => Cow::Borrowed(&[]),
            Who::Own(path) => {
                let own = self.known.own.iter().find(|own| own.path == *path);
                Cow::Borrowed(own.map(|own| own.names.as_slice()).unwrap_or_default())
            }
            Who::Set => {
                let doc = Rc::clone(&cx.view.doc);
                match cx.old_window().view.tabs().set() {
                    Some(set) => Cow::Borrowed(set),
                    None => Cow::Owned(doc.order.letters().map(|e| e.name.to_string()).collect()),
                }
            }
            Who::Selected => {
                let held = Arc::clone(&cx.glyph);
                let there = cx.view.doc.font.glyph(&held).is_some();
                let selected = cx.old_window().view.tabs().selected();
                if there && !selected.iter().any(|name| **name == *held) { Cow::Owned(vec![held.to_string()]) } else { Cow::Borrowed(selected) }
            }
        }
    }

    /// The glyphs the recipe is for, without those switched off; `None` where that is every glyph of the font.
    pub fn limited_to(&self, cx: &mut PlaceCx<'_>) -> Option<Vec<String>> {
        if self.who == Who::All && self.turned.values().all(|on| *on) {
            return None;
        }
        let doc = Rc::clone(&cx.view.doc);
        let given = self.given(cx).into_owned();
        let on = |name: &Arc<str>| self.turned.get(name) != Some(&false);
        Some(self.names(&given, &doc).into_iter().filter(on).map(|name| name.to_string()).collect())
    }

    /// The one master that changes; `None` when all of them do.
    fn one_master(&self, cx: &PlaceCx<'_>) -> Option<String> {
        one_master(&self.recipe, cx)
    }

    /// Brings the list of glyphs in line with the choice of them, the steps and the font. The engine says which ones the steps
    /// take that find them, on a thread of its own: until it answers, the list of before stays. Call it in every pass that
    /// shows the list.
    pub fn list(&mut self, cx: &mut PlaceCx<'_>) {
        if std::mem::take(&mut self.known_due) || (!cx.changing() && self.known.own_is_stale(cx)) {
            self.known.read_own(cx);
        }
        self.look(cx);
        let Some(asked) = &self.asked else { return };
        if !asked.finds {
            let there = |l: &Listed| l.doc == Some(asked.doc) && l.turned == self.turned;
            if !self.listed.as_ref().is_some_and(there) {
                self.listed = Some(self.plain(asked, cx));
            }
            return;
        }
        let Some(question) = &asked.question else {
            // A step that has nothing to look for finds nothing.
            self.plan = Checked::default();
            self.listed = None;
            return;
        };
        let ctx = cx.old_window().window.clone().unwrap_or_default();
        let job = question.clone();
        self.plan.keep(cx, &ctx, question, "batch glyphs", move |session, desk| plan::ask(session, desk, &job));
        match self.plan.known() {
            Some((of, Ok(answers))) => {
                let there = |l: &Listed| (l.of.as_ref(), l.outlines) == (Some(of), asked.outlines) && l.turned == self.turned;
                if !self.listed.as_ref().is_some_and(there) {
                    self.listed = Some(self.found(of, answers, asked.outlines, cx));
                }
            }
            _ if self.plan.fresh(question) => self.listed = None,
            _ => {}
        }
    }

    /// Notes what the glyphs are asked for by now, and puts the question to the engine together when that changed.
    fn look(&mut self, cx: &mut PlaceCx<'_>) {
        let doc = Rc::clone(&cx.view.doc);
        let at = (doc.id, doc.revision);
        let outlines = self.recipe.steps.iter().any(Step::needs_outlines);
        let finds = self.recipe.finds();
        let masters = if finds || self.recipe.spaces() { masters_of(&self.recipe, cx) } else { Vec::new() };
        let mut waits = false;
        let mut steps: Vec<(usize, Step)> = Vec::new();
        for (nth, step) in self.recipe.steps.iter().enumerate().filter(|(_, step)| step.kind.finds() && !step.idle()) {
            if step.waits(&doc.font, &masters) {
                waits = true;
            } else if finds {
                steps.push((nth, step.asked()));
            }
        }
        let layer = self.one_master(cx).filter(|_| finds);
        let given = self.given(cx);
        // Whether the same is asked, if of another font.
        let alike = |a: &Asked| a.finds == finds && a.steps == steps && a.layer == layer && a.who == self.who && *a.given == *given;
        let same =
            |a: &Asked| (a.doc, a.outlines, a.again, a.waits) == (at, outlines, self.recipe.again, waits) && a.make == self.recipe.make && alike(a);
        if self.asked.as_ref().is_some_and(same) {
            return;
        }
        // What was switched on or off was that for the steps and glyphs of before.
        let other = self.asked.as_ref().is_some_and(|a| (a.finds || finds) && !alike(a));
        let given = given.into_owned();
        if other {
            self.turned.clear();
        }
        let of_copies = self.recipe.makes_new().then_some(&self.recipe.steps).into_iter().flatten().filter(|step| !step.idle());
        let lacks = steps.iter().map(|(_, step)| step).chain(of_copies).find_map(|step| step.lacks(&doc.font)).map(str::to_string);
        let fit: Vec<(usize, Step)> = steps.iter().filter(|(_, step)| !step.misfit()).cloned().collect();
        let question = (!fit.is_empty() && lacks.is_none()).then(|| Question {
            doc: at,
            steps: fit,
            names: Arc::new(self.names(&given, &doc)),
            scope: match &self.who {
                Who::All => Scope::All,
                Who::Kind(kind) => Scope::Kind(*kind),
                Who::Selected | Who::Set | Who::Own(_) => Scope::Chosen,
            },
            layer: layer.clone(),
        });
        let (who, make, again) = (self.who.clone(), self.recipe.make.clone(), self.recipe.again);
        self.asked = Some(Asked { doc: at, who, given, make, again, outlines, finds, steps, layer, lacks, waits, question });
        if !finds {
            // Nobody waits for an answer any more, and the list is of another recipe.
            self.plan = Checked::default();
            self.listed = None;
        }
    }

    /// The glyphs the recipe is for; `given` are those of [`Who::Selected`], [`Who::Set`] and [`Who::Own`].
    fn names(&self, given: &[String], doc: &Doc) -> Vec<Arc<str>> {
        match &self.who {
            Who::Selected | Who::Set | Who::Own(_) => given.iter().map(|name| Arc::from(name.as_str())).collect(),
            Who::All => doc.order.letters().map(|e| Arc::clone(&e.name)).collect(),
            Who::Kind(kind) => {
                let range = doc.order.sections.iter().find(|(k, _)| k == kind).map(|(_, range)| range.clone()).unwrap_or_default();
                doc.order.entries.get(range).unwrap_or_default().iter().map(|e| Arc::clone(&e.name)).collect()
            }
        }
    }

    /// The list for a recipe whose steps are for every glyph.
    fn plain(&self, asked: &Asked, cx: &mut PlaceCx<'_>) -> Listed {
        let doc = Rc::clone(&cx.view.doc);
        let data = cx.old_window().session.glyph_data().ok();
        let Pairs { list, mut skipped } = recipe::pairs(&doc.font, data.as_deref(), &self.recipe, &self.names(&asked.given, &doc));
        if self.who == Who::All {
            let blank = |entry: &&Entry| entry.kind == Kind::Blank;
            skipped.extend(doc.order.entries.iter().filter(blank).map(|entry| Skipped::new(&entry.name, Why::Empty)));
        }
        let all = Rc::new(list);
        let stays = |pair: &&Pair| self.turned.get(&pair.to) != Some(&false);
        let pairs = if self.turned.is_empty() { Rc::clone(&all) } else { Rc::new(all.iter().filter(stays).cloned().collect()) };
        let on = if pairs.len() == all.len() { Some(true) } else { pairs.is_empty().then_some(false) };
        let sections = if all.is_empty() { Vec::new() } else { vec![Section { group: Group::On, on, range: 0..all.len() }] };
        Listed {
            doc: Some(asked.doc),
            of: None,
            outlines: asked.outlines,
            groups: HashMap::new(),
            sections: Rc::new(sections),
            turned: self.turned.clone(),
            takes: Arc::default(),
            beside: counted(&skipped),
            skipped: Rc::new(skipped),
            decomposed: if asked.outlines { run::alone(&doc.font, &pairs) } else { 0 },
            all,
            pairs,
        }
    }

    /// The list of the glyphs that are named in the `answers` to `of`.
    fn found(&self, of: &Question, answers: &[Answer], outlines: bool, cx: &PlaceCx<'_>) -> Listed {
        let font = &cx.view.doc.font;
        // A glyph somebody chose has a reason also when no answer knows it.
        let first = of.steps.first().filter(|_| of.scope == Scope::Chosen).map(|(_, step)| step);
        let unnamed = |name: &Arc<str>| {
            let why = plan::unnamed(first?);
            Some(if font.glyph(name).is_none() { Why::Missing } else { why })
        };
        let Planned { all, groups, sections, pairs, takes, skipped } = plan::together(answers, &of.names, &self.turned, unnamed);
        Listed {
            doc: None,
            of: Some(of.clone()),
            outlines,
            groups,
            sections: Rc::new(sections),
            turned: self.turned.clone(),
            takes: Arc::new(takes),
            beside: counted(&skipped),
            skipped: Rc::new(skipped),
            decomposed: if outlines { run::alone(font, &pairs) } else { 0 },
            all: Rc::new(all),
            pairs: Rc::new(pairs),
        }
    }

    /// Whether the engine still looks for the glyphs of the steps. Until it answers, [`Batch::all`] is the list of before and the
    /// button does nothing.
    pub fn asks(&self) -> bool {
        self.asked.as_ref().and_then(|asked| asked.question.as_ref()).is_some_and(|question| !self.plan.fresh(question))
    }

    /// The glyph at which the search for places ended, being more work than one run may take. The glyphs after it are not
    /// possible.
    pub fn stopped_at(&self) -> Option<&str> {
        let (_, answers) = self.plan.known()?;
        answers.as_ref().ok()?.iter().find_map(|answer| answer.stopped.as_deref())
    }

    /// A glyph a step names and the font lacks: the button does nothing then.
    pub fn lacks(&self) -> Option<&str> {
        self.asked.as_ref().and_then(|asked| asked.lacks.as_deref())
    }

    /// Whether a step has no glyph to follow in the masters that change, and waits for a number.
    pub fn waits(&self) -> bool {
        self.asked.as_ref().is_some_and(|asked| asked.waits)
    }

    /// Why the engine did not say which glyphs the steps are for.
    fn unanswered(&self) -> Option<&str> {
        let question = self.asked.as_ref()?.question.as_ref().filter(|question| self.plan.fresh(question))?;
        match self.plan.known() {
            Some((of, Err(why))) if of == question => Some(why),
            _ => self.plan.failure(),
        }
    }

    /// The groups of [`Batch::all`], in the order they stand there. One that is off at first has a check for all of it
    /// ([`Batch::turn_group`]).
    pub fn sections(&self) -> Rc<Vec<Section>> {
        self.listed.as_ref().map(|l| Rc::clone(&l.sections)).unwrap_or_default()
    }

    /// The group of a glyph of [`Batch::all`], by its [`Pair::to`].
    pub fn group(&self, name: &str) -> Group {
        self.listed.as_ref().and_then(|l| l.groups.get(name).copied()).unwrap_or_default()
    }

    /// Whether that glyph takes part.
    pub fn takes_part(&self, name: &str) -> bool {
        self.turned.get(name).copied().unwrap_or(self.group(name).on())
    }

    /// Whether [`Batch::all`] is the list for other steps, glyphs or masters than the engine is asked for now. What is pressed in
    /// it was not meant for the list to come. A change of the font alone leaves the glyphs what they are.
    fn is_of_before(&self) -> bool {
        let Some(question) = self.asked.as_ref().and_then(|asked| asked.question.as_ref()).filter(|_| self.asks()) else { return false };
        let alike = |of: &Question| {
            let names = question.scope != Scope::Chosen || of.names == question.names;
            names && (&of.steps, of.scope, &of.layer) == (&question.steps, question.scope, &question.layer)
        };
        !self.listed.as_ref().and_then(|listed| listed.of.as_ref()).is_some_and(alike)
    }

    /// Switches that glyph on or off.
    pub fn turn(&mut self, name: &Arc<str>) {
        if self.is_of_before() {
            return;
        }
        let on = !self.takes_part(name);
        self.turned.insert(Arc::clone(name), on);
    }

    /// Switches every glyph of `group` on, or off when all of them are on.
    pub fn turn_group(&mut self, group: Group) {
        if self.is_of_before() {
            return;
        }
        let sections = self.sections();
        let Some(section) = sections.iter().find(|section| section.group == group) else { return };
        let all = self.all();
        let names: Vec<&Arc<str>> = all.get(section.range.clone()).unwrap_or_default().iter().map(|pair| &pair.to).collect();
        let on = !names.iter().all(|name| self.takes_part(name));
        self.turned.extend(names.into_iter().map(|name| (Arc::clone(name), on)));
    }

    /// How many glyphs change or are made.
    pub fn count(&self) -> usize {
        self.listed.as_ref().map_or(0, |l| l.pairs.len())
    }

    /// Every glyph something could come of, also those that are off. One that a step makes is not in the font yet.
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
        // The run of before stays as long as the list of before.
        if self.asks() {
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

    /// Why the steps cannot be carried out. What the trial says is of the steps of before while the engine looks for glyphs.
    pub fn refusal(&self) -> Option<&str> {
        self.unanswered().or_else(|| self.trial.refusal().filter(|_| !self.asks()))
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
        self.work.is_none() && self.landing.is_none() && self.count() > 0 && !self.waits() && self.is_whole()
    }

    /// Whether the steps have what they need, and the glyphs are known for them.
    fn is_whole(&self) -> bool {
        // A step for one master and one for all of them, which only a file can put together, do not run.
        let masters = !self.recipe.takes_one_master() || !self.recipe.takes_every_master();
        masters && !self.recipe.idle() && !self.recipe.misfit() && !self.asks() && self.lacks().is_none()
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
        self.begun = Some(self.set_to());
        let tried = self.trial.take(&wanted, &cx.view.doc.font).filter(|_| cx.old_window().session.interaction().is_none());
        self.work = tried.or_else(|| begin(&wanted, 0, false, cx));
        // What the trial made lands in the next pass.
        if let Some(ctx) = &cx.old_window().window {
            ctx.request_repaint();
        }
    }

    /// What the button would do now. `None` when it would change nothing.
    fn wanted(&self, cx: &PlaceCx<'_>) -> Option<Wanted> {
        let listed = self.listed.as_ref().filter(|l| !l.pairs.is_empty() && self.is_whole())?;
        // What the steps don't find among all glyphs nobody asked for: the report of the run has no word for it.
        let asked_for = listed.of.as_ref().is_none_or(|of| of.scope == Scope::Chosen);
        let skipped = if asked_for { Rc::clone(&listed.skipped) } else { Rc::default() };
        let pairs = Rc::clone(&listed.pairs);
        let masters = masters_of(&self.recipe, cx);
        let order = Rc::new(Order { recipe: self.recipe.clone(), masters, sample: run::sample(&pairs), takes: Arc::clone(&listed.takes) });
        let english = BatchWords::english();
        let label = match self.recipe.steps.as_slice() {
            [step] if !self.recipe.makes_new() => step.title(&english),
            _ => english.title.as_str(),
        };
        Some(Wanted { pairs, skipped, order, label: label.to_string() })
    }

    fn set_to(&self) -> Begun {
        let given = self.asked.as_ref().map(|asked| asked.given.clone()).unwrap_or_default();
        Begun { recipe: self.recipe.clone(), who: self.who.clone(), given, turned: self.turned.clone() }
    }

    /// A run landed: the view it was begun from closes, and not one that shows another recipe or other glyphs by now.
    fn lands(&mut self) {
        if self.begun.take().is_some_and(|begun| begun == self.set_to()) {
            self.landed += 1;
        }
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
        let Some(made) = work.running.take() else {
            self.work = Some(work);
            return;
        };
        let made = made.unwrap_or_else(Err);
        let is_final = work.is_final(&made);
        let stopped = !is_final && work.running.desk.stopped();
        let mut out = match made {
            Ok(out) if !stopped => out,
            Err(_) if !is_final && !stopped && Arc::ptr_eq(&work.base, &cx.view.doc.font) => {
                self.work = begin_in_full(work, cx);
                return;
            }
            made => {
                let error = made.err().filter(|_| !stopped).unwrap_or_default();
                cx.say(if error.is_empty() { words.stopped.as_str().to_string() } else { plain_text::refusal(&t, &error, Some(&cx.view.doc.font)) });
                return;
            }
        };
        if !Arc::ptr_eq(&work.base, &cx.view.doc.font) {
            // The glyphs the steps found are those of the font before: one that is gone by now would be made again.
            if work.tries < TRIES && work.order.takes.is_empty() {
                let Work { pairs, skipped, order, label, tries, .. } = work;
                self.work = begin(&Wanted { pairs, skipped, order, label }, tries + 1, false, cx);
            } else {
                cx.say(words.moved.as_str());
            }
            return;
        }
        if !is_final {
            self.work = begin_in_full(work, cx);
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
                self.lands();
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
            self.lands();
            self.last = Some(said.last.clone());
            said.say(cx);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::places::testing;
    use crate::testing::TestApp;

    fn within<R>(t: &mut TestApp, f: impl FnOnce(&mut PlaceCx<'_>) -> R) -> R {
        let mut places = t.app.places.take().unwrap();
        let out = places.with(&mut t.app, false, |_, cx| f(cx)).unwrap();
        t.app.places = Some(places);
        out
    }

    fn answered(t: &mut TestApp, batch: &mut Batch) {
        for _ in 0..600 {
            within(t, |cx| batch.list(cx));
            if !batch.asks() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
            t.frames(2);
        }
        panic!("no answer");
    }

    /// The button is off until the engine has said which glyphs of the font as it is use the part, and the list of before
    /// stays meanwhile. The part changes in every master, also when the recipe was for one before.
    #[test]
    fn the_button_waits_for_the_answer() {
        let mut t = testing::started_with(testing::parts());
        let mut batch = Batch { who: Who::All, ..Batch::default() };
        let step = Step { from: "_corner.slab".into(), part: "_corner.foot".into(), ..Step::new(Does::Replace, 0.0) };
        batch.set(Recipe { steps: vec![step.clone()], one_weight: true, ..Recipe::default() });
        within(&mut t, |cx| batch.list(cx));
        assert!(batch.asks() && !batch.can_go() && within(&mut t, |cx| batch.wanted(cx).is_none()));
        answered(&mut t, &mut batch);
        assert!(batch.can_go() && batch.count() == 1);
        let masters = within(&mut t, |cx| batch.wanted(cx).unwrap().order.masters.clone());
        assert_eq!(masters, testing::masters(&t.app.session));

        let lock = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            font.glyph_mut("h")?.info.locked = true;
            Ok(())
        };
        t.app.session.edit("lock", lock).unwrap();
        t.app.view_changed();
        t.frames(2);
        within(&mut t, |cx| batch.list(cx));
        assert!(batch.asks() && !batch.can_go() && batch.count() == 1);
        answered(&mut t, &mut batch);
        assert_eq!((batch.count(), batch.skipped().as_slice()), (0, &[Skipped::new(&"h".into(), Why::Locked)][..]));

        // The font lacks what the step names: nothing is asked.
        batch.set(Recipe { steps: vec![Step { part: "_corner.gone".into(), ..step }], ..Recipe::default() });
        within(&mut t, |cx| batch.list(cx));
        assert!(!batch.asks() && !batch.can_go() && batch.lacks() == Some("_corner.gone"));
    }

    /// A glyph that was switched stays on or off while only the font changes, also when it is in another group then, and not
    /// once another height is chosen.
    #[test]
    fn another_question_switches_the_glyphs_back() {
        let mut t = testing::started_with(testing::parts());
        let mut batch = Batch { who: Who::All, ..Batch::default() };
        let step = Step { part: "_corner.foot".into(), source: "n".into(), ..Step::new(Does::Shape, 0.0) };
        let recipe = |height| Recipe { steps: vec![Step { height, ..step.clone() }], ..Recipe::default() };
        batch.set(recipe(steps::Height::Baseline));
        answered(&mut t, &mut batch);
        let first = batch.count();
        batch.turn_group(Group::OtherShape);
        within(&mut t, |cx| batch.list(cx));
        assert!(batch.takes_part("h") && batch.count() == first + 1);

        let bare = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            font.glyph_mut("h")?.layers.iter_mut().for_each(|layer| layer.info.hints.clear());
            Ok(())
        };
        t.app.session.edit("bare", bare).unwrap();
        t.app.session.execute("glyph.addShape", &json!({"shape": "_corner.slab", "height": "baseline", "glyphs": ["n"]})).unwrap();
        t.app.view_changed();
        t.frames(2);
        // The list of before is still there to press.
        within(&mut t, |cx| batch.list(cx));
        assert!(batch.asks());
        batch.turn(&"n".into());
        assert_eq!(batch.turned.get("n"), Some(&false));
        answered(&mut t, &mut batch);
        assert_eq!((batch.group("h"), batch.group("n")), (Group::On, Group::OtherShape));
        assert!(batch.takes_part("h") && !batch.takes_part("n"));
        batch.set(recipe(steps::Height::Ascender));
        within(&mut t, |cx| batch.list(cx));
        assert!(batch.asks() && batch.turned.is_empty());
        // What is pressed now is meant for the height of before.
        batch.turn(&"n".into());
        batch.turn_group(Group::OtherShape);
        assert!(batch.turned.is_empty());
    }

    /// A distance or a glyph to follow does not change which glyphs Auto Space can take, so what was left out stays out.
    #[test]
    fn another_distance_leaves_out_what_was_left_out() {
        let mut t = testing::started();
        let mut batch = Batch { who: Who::All, ..Batch::default() };
        let recipe = |step: Step| Recipe { steps: vec![step], one_weight: true, ..Recipe::default() };
        let new = || Step::new(Does::Space, 0.0);
        batch.set(recipe(new()));
        answered(&mut t, &mut batch);
        assert_eq!(batch.count(), 4, "n, o, h and H");
        batch.turn(&"o".into());
        batch.set(recipe(Step { a: 10.0, like: vec!["h".into()], ..new() }));
        within(&mut t, |cx| batch.list(cx));
        assert!(!batch.asks() && !batch.takes_part("o") && batch.count() == 3 && batch.can_go());
        batch.set(recipe(Step { way: steps::Way::Tight, ..new() }));
        within(&mut t, |cx| batch.list(cx));
        assert!(batch.asks() && batch.turned.is_empty());
    }

    /// In a master with nothing to follow Auto Space does nothing until it is given the white.
    #[test]
    fn auto_space_waits_for_the_white_where_nothing_is_drawn_to_follow() {
        let mut t = testing::started();
        let undraw = |font: &mut Font| -> glyphcraft_engine::Result<()> {
            for name in ["n", "o", "H"] {
                font.glyph_mut(name)?.layers.iter_mut().for_each(|layer| layer.shapes.clear());
            }
            Ok(())
        };
        t.app.session.edit("undraw", undraw).unwrap();
        t.app.view_changed();
        t.frames(2);
        let mut batch = Batch { who: Who::All, ..Batch::default() };
        let recipe = |step: Step| Recipe { steps: vec![step], one_weight: true, ..Recipe::default() };
        // A difference is no white.
        batch.set(recipe(Step::new(Does::Space, 10.0)));
        within(&mut t, |cx| batch.list(cx));
        assert!(batch.waits() && !batch.asks() && !batch.can_go() && batch.count() == 0);
        batch.set(recipe(Step { white: Some(0.0), ..Step::new(Does::Space, 10.0) }));
        answered(&mut t, &mut batch);
        assert!(!batch.waits() && batch.can_go() && batch.count() == 1);

        // Copies wait for it too, and the view has them meanwhile.
        let copies = |step: Step| Recipe { make: Make::New { ending: ".alt".into() }, steps: vec![step], ..Recipe::default() };
        batch.set(copies(Step::new(Does::Space, 10.0)));
        answered(&mut t, &mut batch);
        assert!(batch.waits() && !batch.can_go() && batch.count() > 0);
        batch.set(copies(Step { white: Some(0.0), ..Step::new(Does::Space, 10.0) }));
        answered(&mut t, &mut batch);
        assert!(!batch.waits() && batch.can_go());
    }

    /// Without a distance the letters the others follow stay on purpose; another glyph that is spaced like them already is
    /// told of.
    #[test]
    fn the_letters_the_others_follow_are_no_skipped_glyphs() {
        let mut session = testing::font();
        session.execute("spacing.setRightSidebearing", &json!({"glyphs": ["h"], "value": 100})).unwrap();
        let recipe = Recipe { steps: vec![Step::new(Does::Space, 0.0)], one_weight: true, ..Recipe::default() };
        let names = ["n", "o", "h", "H"].map(Arc::<str>::from);
        let list = recipe::pairs(session.font().unwrap(), None, &recipe, &names).list;
        let order = Order { recipe, masters: vec!["m01".into()], sample: Vec::new(), takes: Arc::default() };
        let out = work(&mut session, &Desk::alone(), &order, &list).unwrap();
        assert_eq!((out.changed, out.skipped), (1, Vec::new()));
        let out = work(&mut session, &Desk::alone(), &order, &list).unwrap();
        assert_eq!((out.changed, out.skipped), (0, vec![Skipped::new(&"h".into(), Why::NoChange)]));
    }

    /// The landing closes the view of the recipe and the glyphs the run was begun with, and none that shows others.
    #[test]
    fn a_landing_closes_only_what_it_was_begun_from() {
        type Change = fn(&mut Batch, Recipe, Step);
        let recipe = |a| Recipe { steps: vec![Step::new(Does::Slant, a)], ..Recipe::default() };
        let door = || Step { part: "acutecomb".into(), ..Step::new(Does::Accent, 0.0) };
        let changes: [(&str, Change, bool); 6] = [
            ("nothing", |_, _, _| {}, true),
            ("another number", |batch, other, _| batch.set(other), false),
            ("other glyphs", |batch, _, _| batch.who = Who::All, false),
            ("a glyph is left out", |batch, _, _| batch.turn(&"n".into()), false),
            ("a command brings a step", |batch, _, door| batch.lead(door, Who::All), false),
            (
                "a step that came and went",
                |batch, _, door| {
                    batch.lead(door, Who::All);
                    batch.end_lead();
                },
                true,
            ),
        ];
        for (what, change, closes) in changes {
            let mut batch = Batch::default();
            batch.set(recipe(10.0));
            batch.begun = Some(batch.set_to());
            change(&mut batch, recipe(20.0), door());
            batch.lands();
            assert_eq!(batch.landed(), u64::from(closes), "{what}");
        }
    }
}
