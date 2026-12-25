//! Kern: the gap between any two letters, in the weight of its line.
//!
//! | Module | Holds |
//! |---|---|
//! | [`paint`] | the fields of the gaps, their values and marks |
//! | [`panel`] | the panel Kerning: its tabs, its menu and its bottom row |
//! | [`form`] | the pair in the panel Properties |
//! | [`pane`] | the options bar |
//! | [`caret`] | kerning at the caret of the Text tool |
//! | [`reach`] | how many letters the value of the held pair goes to |
//! | [`group`] | the tab Groups, and the large view of a group over the canvas |
//! | [`list`] | the tab Pairs |
//! | [`chosen`] | which rows of a list are chosen, and its keyboard |
//! | [`many`] | changing, copying and deleting the chosen pairs |
//! | [`idle`] | the pairs of letters and groups the font does not have |
//! | [`values`] | what a change of a pair writes, for the letters or their groups |
//! | [`groups`] | what becomes of the kerning of a glyph that changes its group |
//! | [`pairs`], [`words`] | which pairs the panel lists, and words that have a pair |
//! | [`near`] | how near two letters come to each other |
//! | [`reading`] | which letter of a pair is read first, and which join |
//! | [`seen`] | the pairs one has checked |
//! | [`sheet`] | the tab Collisions: the pairs of the line, of the groups of the held pair, or of the font, with their gaps |
//! | [`gaps`] | measured pairs in the order of their gaps |
//! | [`wide`] | measuring every kerned pair of the font beside the window's work |
//! | [`tidy`] | taking kerning from another drawing, and deleting pairs that change nothing |
//!
//! The held gap follows the held letter ([`Line::gap_of`]); a gap taken by the pointer or the keys is kept by the two
//! letters beside it.

pub mod caret;
pub mod chosen;
pub mod form;
pub mod gaps;
pub mod group;
pub mod groups;
pub mod idle;
pub mod list;
pub mod many;
pub mod near;
pub mod paint;
pub mod pairs;
pub mod pane;
pub mod panel;
pub mod reach;
pub mod reading;
pub mod seen;
pub mod sheet;
pub mod tidy;
pub mod values;
pub mod wide;
pub mod words;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::Rect as Area;
use craft::keymap::Chord;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{CursorIcon, Key, Painter, Rect, Ui};
use glyphcraft_engine::DocState;
use glyphcraft_spacing::metrics_source;
use serde_json::{Value, json};

use self::near::Near;
use self::pairs::Pairs;
use self::reading::to_left;
use self::seen::{NOTE, Seen};
use self::values::{Held, Pair};
use self::words::Found;
use super::lay::{Gap, Line};
use super::texts::{Offer, Spot, TextId};
use super::tool::{Button, Phase, Pointer, Tool, ToolDef};
use super::{Canvas, EditWords, item};
use crate::places::kit::panel::Turn;
use crate::places::kit::{self, Icon, number};
use crate::places::properties::Thing;
use crate::places::shared::ink::Ink;
use crate::places::shared::line::Side;
use crate::places::shared::order::Flow;
use crate::places::shared::stand::Stand;
use crate::places::shared::store::{View, WeightKey};
use crate::places::tokens::Look;
use crate::places::{PlaceCx, Press};

pub const DEF: ToolDef = ToolDef {
    id: "kern",
    buttons: &[Button::new("kern", Icon::Kerning, Key::K, |ui| Env::of(ui).words::<EditWords>().kern.as_str().to_string())],
    make: || Box::new(Kern::default()),
};

craft::ui::words! {
    /// The words of the Kern tool.
    pub struct KernToolWords {
        value: "glyphcraftEditKern.value" = "Kerning value";
        /// What the number under a gap is called: `{value}` is that number.
        at_gap: template "glyphcraftEditKern.atGap" = "Kerning {value}";
        /// The undo steps of one letter that is kerned without its group, and with it again. `{letter}` is that letter.
        only: "glyphcraftEditKern.only" = "Kern {letter} alone";
        back: "glyphcraftEditKern.back" = "Kern {letter} with group";
        /// The undo step. `{pair}` is the pair, such as Vo.
        kern_of: "glyphcraftEditKern.kernOf" = "Kern {pair}";
        /// The weight has the kerning of the weight `{weight}`.
        locked: "glyphcraftEditKern.locked" = "Kerning of {weight}";
        touch: "glyphcraftEditKern.touch" = "Touching";
        kerns: "glyphcraftEditKern.kerns" = "Pairs that change";
        cancel: "glyphcraftEditKern.cancel" = "Cancel";
        /// The tabs of the panel.
        pairs: "glyphcraftEditKern.pairs" = "Pairs";
        groups_tab: "glyphcraftEditKern.groupsTab" = "Groups";
        collisions: "glyphcraftEditKern.collisions" = "Collisions";
        /// The menu of the panel.
        kern_auto: "glyphcraftEditKern.kernAuto" = "Kern Automatically…";
        clean: "glyphcraftEditKern.clean" = "Clean Up Kerning…";
        remove_small: "glyphcraftEditKern.removeSmall" = "Remove Small Values…";
        /// Pairs of single glyphs go to the groups of these glyphs. What it did, as the numbers of all pairs, or that there
        /// was none.
        compress: "glyphcraftEditKern.compress" = "Compress Kerning";
        compressed: template "glyphcraftEditKern.compressed" = "Pairs before: {before}, now: {after}";
        compressed_none: "glyphcraftEditKern.compressedNone" = "No pair can go to a group";
        take: "glyphcraftEditKern.take" = "Copy from Master…";
        open_list: "glyphcraftEditKern.openList" = "Open Pair List…";
        shape_groups: "glyphcraftEditKern.shapeGroups" = "Groups from Shapes…";
        copy_groups: "glyphcraftEditKern.copyGroups" = "Copy Groups from Font…";
        find_pair: "glyphcraftEditKern.findPair" = "Find pair";
        which: "glyphcraftEditKern.which" = "Which pairs";
        common: "glyphcraftEditKern.common" = "Common pairs";
        common_hebrew: "glyphcraftEditKern.commonHebrew" = "Common Hebrew pairs";
        common_arabic: "glyphcraftEditKern.commonArabic" = "Common Arabic pairs";
        all: "glyphcraftEditKern.all" = "All pairs";
        exceptions: "glyphcraftEditKern.exceptions" = "Exceptions";
        /// Pairs of letters or groups the font does not have.
        idle: "glyphcraftEditKern.idle" = "Unused";
        idle_count: template "glyphcraftEditKern.idleCount" = "Unused: {count}";
        pair_list: "glyphcraftEditKern.pairList" = "Pair list";
        sort: "glyphcraftEditKern.sort" = "Sort Pairs";
        by_frequency: "glyphcraftEditKern.byFrequency" = "By Frequency";
        by_left: "glyphcraftEditKern.byLeft" = "By Left Glyph";
        by_right: "glyphcraftEditKern.byRight" = "By Right Glyph";
        by_value: "glyphcraftEditKern.byValue" = "By Value";
        by_distance: "glyphcraftEditKern.byDistance" = "By Distance";
        /// The field with the value of a pair.
        kerning: "glyphcraftEditKern.kerning" = "Kerning";
        check: "glyphcraftEditKern.check" = "Mark as Checked";
        uncheck: "glyphcraftEditKern.uncheck" = "Mark as Unchecked";
        check_next: "glyphcraftEditKern.checkNext" = "Check and Next Pair";
        /// `{count}` is how many of all are checked, such as 3 / 20.
        checked: "glyphcraftEditKern.checked" = "Checked pairs";
        checked_count: template "glyphcraftEditKern.checkedCount" = "Checked pairs: {count}";
        no_pairs: "glyphcraftEditKern.noPairs" = "No pairs";
        /// Also the undo step.
        add_pair: "glyphcraftEditKern.addPair" = "Add Pair";
        copy_pairs: "glyphcraftEditKern.copyPairs" = "Copy Pairs";
        paste_pairs: "glyphcraftEditKern.pastePairs" = "Paste Pairs";
        copied: "glyphcraftEditKern.copied" = "Copied pairs: {count}";
        /// After a cut of pairs of both directions.
        cut_one_way: "glyphcraftEditKern.cutOneWay" = "Pairs of the other direction were not cut";
        /// At a weight between masters.
        cut_between: "glyphcraftEditKern.cutBetween" = "Nothing was cut: choose a master first";
        /// The chosen pairs are not what was pressed last in the list.
        cut_unpicked: "glyphcraftEditKern.cutUnpicked" = "Nothing was cut: choose the pairs in the list first";
        /// Also the undo step.
        delete: "glyphcraftEditKern.delete" = "Delete Pair";
        delete_all: "glyphcraftEditKern.deleteAll" = "Delete in All Masters";
        /// Both ask whether the group gets the name everywhere or in this pair alone.
        rename_left: "glyphcraftEditKern.renameLeft" = "Rename Left Group…";
        rename_right: "glyphcraftEditKern.renameRight" = "Rename Right Group…";
        /// The undo step of a change to several pairs.
        kern_many: "glyphcraftEditKern.kernMany" = "Kern {count} pairs";
        /// Which pairs the tab Collisions shows, beside those that touch, and what it says without a held one.
        near: "glyphcraftEditKern.near" = "Near";
        every: "glyphcraftEditKern.every" = "All";
        no_pair: "glyphcraftEditKern.noPair" = "No pair selected";
        update: "glyphcraftEditKern.update" = "Update";
        /// The pair in Properties.
        previous_pair: "glyphcraftEditKern.previousPair" = "Previous Pair";
        next_pair: "glyphcraftEditKern.nextPair" = "Next Pair";
        first_glyph: "glyphcraftEditKern.firstGlyph" = "First glyph";
        second_glyph: "glyphcraftEditKern.secondGlyph" = "Second glyph";
        group: "glyphcraftEditKern.group" = "Group";
        no_group: "glyphcraftEditKern.noGroup" = "No Group";
        exception: "glyphcraftEditKern.exception" = "Exception";
        glyph: "glyphcraftEditKern.glyph" = "Glyph";
        /// Under the name of a group.
        glyphs: count "glyphcraftEditKern.glyphs" = "{n} glyph" | "{n} glyphs";
        add_line: "glyphcraftEditKern.addLine" = "Add Line with Group Members";
        no_line: "glyphcraftEditKern.noLine" = "No room for another line";
        show_groups: "glyphcraftEditKern.showGroups" = "Show Kerning Groups";
        delete_exception: "glyphcraftEditKern.deleteException" = "Delete Exception";
        /// The switch for the letters that move along, pale behind the held pair.
        behind: "glyphcraftEditKern.behind" = "Show Group Members";
        /// The options bar.
        pair: "glyphcraftEditKern.pair" = "Pair";
        no_such_pair: "glyphcraftEditKern.noSuchPair" = "No such pair";
        numbers: "glyphcraftEditKern.numbers" = "Show Numbers";
        /// The drawing kerning is taken from, the button, which names the drawing it goes into, and the undo step.
        take_from: "glyphcraftEditKern.takeFrom" = "Copy from";
        take_into: "glyphcraftEditKern.takeInto" = "Copy into {weight}";
        take_label: "glyphcraftEditKern.takeLabel" = "Copy Kerning";
        take_none: "glyphcraftEditKern.takeNone" = "No other master";
        take_chosen: "glyphcraftEditKern.takeChosen" = "Only selected: {count}";
        /// Beside the number of pairs that name a letter or a group this font does not have.
        take_lacking: "glyphcraftEditKern.takeLacking" = "Not in this font";
        /// Pairs that have the value their groups give anyway.
        covered: template "glyphcraftEditKern.covered" = "Same as group: {count}";
        clean_up: "glyphcraftEditKern.cleanUp" = "Clean Up {count}";
        clean_label: "glyphcraftEditKern.cleanLabel" = "Clean Up Kerning";
        /// `{weights}` are the names of the drawings beside a weight that is none of them: a change goes to all of these.
        calculated: "glyphcraftEditKern.calculated" = "Masters that change";
        calculated_in: template "glyphcraftEditKern.calculatedIn" = "Masters that change: {weights}";
        changed_in: "glyphcraftEditKern.changedIn" = "Changed in {weights}";
        unknown_number: "glyphcraftEditKern.unknownNumber" = "Not a number";
    }
}

/// How far one press moves, in units: plain, and with Shift.
const STEPS: [f64; 2] = [1.0, 10.0];
/// A gap that is dragged takes the values that are multiples of this, in units.
const DRAG: f64 = 2.0;
/// How long after the last press a run of presses is one undo step, in seconds.
const RUN: f64 = 0.7;
/// Most drawings that are named beside a value.
const NAMED: usize = 2;
/// How near a gap the pointer takes it, in points.
const REACH: f64 = 12.0;
/// How far the shaped gap may differ from the kerning before feature code is said to move it, in units.
const BY_CODE: f64 = 1.5;

/// `text` with `{name}` filled in, to be drawn.
fn fill(text: &str, name: &str, value: &str) -> String {
    craft::i18n::fmt(text, &[(name, value)])
}

/// `text` with `{name}` filled in, for an undo step: without marks of direction around the value.
fn step_name(text: &str, name: &str, value: &str) -> String {
    craft::i18n::fmt_plain(text, &[(name, value)])
}

/// A value with its sign.
fn signed(v: f64) -> String {
    let text = number(v);
    if v > 0.0 && text != "0" { format!("+{text}") } else { text }
}

/// The letter as it is called in words.
fn call(view: &View, name: &str) -> String {
    if view.doc.order.flow(name) == Flow::ToLeft { reading::called(&view.doc, name) } else { view.doc.show(name) }
}

/// The pair as it is called, in the order one reads.
fn show(view: &View, pair: &Pair) -> String {
    let (first, second) = if to_left(view, pair) { (&pair.1, &pair.0) } else { (&pair.0, &pair.1) };
    format!("{}{}", call(view, first), call(view, second))
}

/// Whether `held` is the pair `asked`. Letters that join may stand in the form their neighbours give them.
fn alike(view: &View, held: &Pair, asked: &Pair) -> bool {
    let turned = to_left(view, asked);
    let same = |a: &str, b: &str| a == b || (turned && reading::plain(a) == reading::plain(b));
    same(&held.0, &asked.0) && same(&held.1, &asked.1)
}

/// Whether the font kerns the pair in a drawing that the weight of `view` is made of, by whatever value.
fn has_value(view: &View, pair: &Pair) -> bool {
    let masters: Vec<String> = view.weight().map(|w| w.sources().map(str::to_string).collect()).unwrap_or_default();
    !values::stored_for(view, std::slice::from_ref(pair), &masters).is_empty()
}

/// Which drawings a change at the weight of `view` goes to, where it is none of them: their names while they are few, else
/// their number, and what the sign with it is called.
fn drawings_beside(view: &View, words: &KernToolWords) -> Option<(String, String)> {
    let names = view.weight()?.between(&view.doc.font);
    let all = names.join(", ");
    let title = words.calculated.as_str();
    match names.len() {
        0 => None,
        1..=NAMED => Some((all, title.to_string())),
        many => Some((many.to_string(), words.calculated_in.fill(&[("weights", &all)]))),
    }
}

/// At a weight between the drawings, says which of them a change goes to: the pair gets the value there in all of them, and
/// changes at several such weights add up.
fn tell_between(view: &View, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
    let names = view.weight().map(|w| w.between(&view.doc.font).join(", ")).unwrap_or_default();
    if !names.is_empty() {
        cx.say(fill(words.changed_in.as_str(), "weights", &names));
    }
}

/// The kerning of the pair at the weight of `view`, as every field shows it.
fn value(view: &View, pair: &Pair) -> f64 {
    whole_units(view, view.kern(&pair.0, &pair.1))
}

/// The kerning `value` at the weight of `view`. Between two drawings it has fractions nobody set. A half goes up, below 0
/// too: a change by whole units then moves the number that shows by as much, so what was typed is what stands there.
fn whole_units(view: &View, value: f64) -> f64 {
    // A half that was calculated can lie a hair under it.
    const HAIR: f64 = 1e-6;
    if view.weight().is_some_and(|w| w.drawn.is_some()) { value } else { (value + 0.5 + HAIR).floor() }
}

/// How far each drawing goes when `to` is typed for `rows`. Between two drawings a pair has a value of its own in each: all
/// go as far as the one that shows. `None` for several pairs, which get the value itself.
fn typed_by(view: &View, rows: &[Pair], to: f64) -> Option<f64> {
    if let [pair] = rows { Some(to - value(view, pair)) } else { None }
}

/// The two letters of a gap of a line.
fn pair_of(line: &Line, gap: usize) -> Option<Pair> {
    let gap = line.gaps.get(gap)?;
    Some((Arc::clone(&line.letters.get(gap.left)?.name), Arc::clone(&line.letters.get(gap.right)?.name)))
}

/// The gap a press at `x` units takes: from the middle of the letter before a gap to the middle of the one after it is that
/// gap's room. Beside the first and the last of those rooms a gap is taken within `reach` units.
fn gap_at(line: &Line, x: f64, reach: f64) -> Option<usize> {
    let middle = |i: usize| line.letters.get(i).map(|l| l.x + l.drawn.width / 2.0);
    let from_centre = |g: &Gap| ((g.from + g.to) / 2.0 - x).abs();
    let holds = |g: &Gap| middle(g.left).zip(middle(g.right)).is_some_and(|(a, b)| a.min(b) <= x && x <= a.max(b));
    let inside = line.gaps.iter().enumerate().filter(|(_, g)| holds(g)).min_by(|a, b| from_centre(a.1).total_cmp(&from_centre(b.1)));
    if let Some((i, _)) = inside {
        return Some(i);
    }
    let far = |g: &Gap| (g.from.min(g.to) - x).max(x - g.from.max(g.to)).max(0.0);
    let near = line.gaps.iter().enumerate().filter(|(_, g)| far(g) <= reach);
    near.min_by(|a, b| far(a.1).total_cmp(&far(b.1)).then(from_centre(a.1).total_cmp(&from_centre(b.1)))).map(|(i, _)| i)
}

/// The line and the gap that a press at `pointer` takes.
fn gap_under(pointer: &Pointer, canvas: &Canvas) -> Option<(usize, usize)> {
    let hit = pointer.hit.as_ref()?;
    let line = canvas.laid.lines.get(hit.line)?;
    Some((hit.line, gap_at(line, hit.x, REACH / (line.scale * canvas.eye.zoom))?))
}

/// The weight whose kerning the weight of `view` has instead of its own: there it cannot be changed.
fn locked(view: &View) -> Option<String> {
    let font = &view.doc.font;
    let mut sources = view.weight()?.sources().filter_map(|id| metrics_source(font, id).filter(|m| m.id != id));
    sources.next().map(|m| m.name.clone())
}

/// Whether the gap of a line can be kerned there.
fn free(line: &Line, gap: usize) -> bool {
    pair_of(line, gap).is_some_and(|p| reading::reads(&line.view, &p).is_some()) && locked(&line.view).is_none()
}

/// The room of a gap on the canvas.
fn area_of(line: &Line, gap: usize) -> Option<Area> {
    let gap = line.gaps.get(gap)?;
    let x = |units: f64| line.left + units * line.scale;
    Some(Area::new(x(gap.from.min(gap.to)), line.top, x(gap.from.max(gap.to)), line.bottom))
}

/// The held gap.
struct Target {
    line: usize,
    gap: usize,
    pair: Pair,
    /// The font at the weight of the line.
    view: View,
}

/// A pair offered in the strip, until its text is shaped ([`Kern::insist`]).
struct Asked {
    text: TextId,
    pair: Pair,
    /// The letters around it by their own names, in the order one reads, and the first of the pair among them.
    names: Vec<Arc<str>>,
    at: usize,
    /// Where it was offered on the axes.
    place: Stand,
}

/// A change under way: shown on the canvas, not yet an undo step.
struct Change {
    pair: Pair,
    weight: WeightKey,
    /// What it writes, with the values from before it.
    held: Vec<Held>,
    /// Units added so far.
    delta: f64,
    how: How,
}

/// The pointer has a gap.
#[derive(Clone, Copy)]
struct Drag {
    /// Points on the screen per font unit.
    scale: f64,
    /// The pair is read from right to left.
    to_left: bool,
    /// The value before the first move.
    from: f64,
}

/// How far a gap with the value `from` goes when it is dragged by `by` units: to the nearest multiple of [`DRAG`].
fn in_steps(from: f64, by: f64) -> f64 {
    if by.abs() < 1.0 { 0.0 } else { ((from + by) / DRAG).round() * DRAG - from }
}

/// The number that was typed for a value.
fn number_of(text: &str) -> Option<f64> {
    let text = text.trim().replace(['\u{2212}', '–'], "-");
    text.strip_prefix('+').unwrap_or(&text).parse::<f64>().ok().filter(|v| v.is_finite())
}

#[derive(Clone, Copy)]
enum How {
    /// The pointer has the gap.
    Drag,
    /// Arrow presses, the last one at `at` seconds.
    Presses { at: f64 },
}

/// Pairs whose number is dragged in a field or on a slider: what it writes, with the values from before it, and where the
/// number was.
struct Turning {
    held: Vec<Held>,
    from: f64,
    label: String,
}

/// The Kern tool.
#[derive(Default)]
pub struct Kern {
    /// The line that was last made of pairs one after the other, and those pairs.
    paired: Option<(TextId, Vec<Pair>)>,
    /// The letters beside the gap that was taken, the left one first.
    pick: Option<(Spot, Spot)>,
    asked: Option<Asked>,
    change: Option<Change>,
    /// As `change`, for several pairs of the list.
    many: Option<many::Many>,
    turning: Option<Turning>,
    drag: Option<Drag>,
    caret: Option<caret::AtCaret>,
    /// The gap a press would take, by its line: set by the pointer in each pass it rests on the canvas.
    ghost: Option<(usize, usize)>,
    /// Only the held gap has its value under it.
    bare: bool,
    /// Where the values of the other gaps stand, by their lines, as they were painted last.
    low: RefCell<Vec<((usize, usize), Rect)>>,
    /// The value is being typed at the gap; `true` until its field has the keyboard.
    typing: Option<bool>,
    /// The tab of the panel that is in front, and the row of its menu that was picked and not yet carried out.
    tab: panel::Tab,
    picked: Option<&'static str>,
    /// The search of the tab Pairs wants the keyboard.
    ask_find: bool,
    pairs: Pairs,
    near: Near,
    seen: Seen,
    words: Found,
    list: list::List,
    reach: Option<Rc<reach::Reach>>,
    /// The letters the held pair is kerned with stand pale behind it.
    behind: bool,
    group: group::Page,
    sheet: sheet::Sheet,
}

impl Kern {
    fn target(&self, canvas: &Canvas) -> Option<Target> {
        let spot = canvas.held_spot()?;
        let (at, letter) = canvas.laid.find(spot)?;
        let line = canvas.laid.lines.get(at)?;
        let kept = self.pick.filter(|(a, b)| spot == *a || spot == *b);
        let taken = kept.and_then(|(a, b)| line.gaps.iter().position(|g| line.spot(g.left) == Some(a) && line.spot(g.right) == Some(b)));
        let gap = taken.or_else(|| line.gap_of(letter))?;
        Some(Target { line: at, gap, pair: pair_of(line, gap)?, view: line.view.clone() })
    }

    /// The line and the gap that a press at `pointer` takes: that of the value there, which stands under its line.
    fn under_pointer(&self, pointer: &Pointer, canvas: &Canvas) -> Option<(usize, usize)> {
        let value = self.low.borrow().iter().find(|(_, rect)| rect.contains(pointer.at)).map(|(at, _)| *at);
        value.or_else(|| gap_under(pointer, canvas))
    }

    /// Makes what is under way an undo step.
    fn finish(&mut self, cx: &mut PlaceCx<'_>) {
        cx.commit();
        self.change = None;
        self.many = None;
        self.turning = None;
        self.drag = None;
    }

    /// Whether a change is under way.
    fn changing(&self) -> bool {
        self.change.is_some() || self.many.is_some() || self.turning.is_some()
    }

    /// Puts back what the change under way did.
    fn cancel(&mut self, cx: &mut PlaceCx<'_>) {
        cx.cancel();
        self.change = None;
        self.many = None;
        self.turning = None;
        self.drag = None;
    }

    /// Ends a run of arrow presses some time after the last one.
    fn end_run(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let single = self.change.as_ref().and_then(|c| if let How::Presses { at } = c.how { Some(at) } else { None });
        let Some(at) = single.or(self.many.as_ref().map(|m| m.at)) else { return };
        let left = at + RUN - cx.now();
        if left <= 0.0 {
            self.finish(cx);
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left + 0.01));
        }
    }

    /// What one says about a pair does not carry over to the next one.
    fn fresh(&mut self) {
        self.typing = None;
    }

    /// Takes the gap `gap` of the line `at`: holds the letter after it as one reads.
    fn hold_gap(&mut self, at: usize, gap: usize, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let laid = Rc::clone(&canvas.laid);
        let Some(line) = laid.lines.get(at) else { return };
        if pair_of(line, gap).is_none() {
            return;
        }
        if self.target(canvas).is_none_or(|t| (t.line, t.gap) != (at, gap)) {
            self.finish(cx);
            self.fresh();
        }
        self.keep_gap(line, gap, canvas, cx);
    }

    /// The gap `gap` of a line is the held one from now on.
    fn keep_gap(&mut self, line: &Line, gap: usize, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let (Some(beside), Some(pair)) = (line.gaps.get(gap), pair_of(line, gap)) else { return };
        let (Some(a), Some(b)) = (line.spot(beside.left), line.spot(beside.right)) else { return };
        self.pick = Some((a, b));
        self.asked = None;
        canvas.hold(if to_left(&line.view, &pair) { a } else { b }, cx);
    }

    /// The held pair as the list has it, when it was chosen there. One that was offered stands on the canvas a little later.
    fn led_by_list(&self, canvas: &Canvas, cx: &PlaceCx<'_>) -> Option<&Pair> {
        let led = self.list.led.as_ref().filter(|_| self.list.shown.is_some())?;
        let coming = self.list.going.as_ref().is_some_and(|(pair, since)| pair == led && cx.now() - since < list::COMING);
        let held = || self.target(canvas).is_some_and(|t| alike(&t.view, &t.pair, led));
        (coming || held()).then_some(led)
    }

    /// Goes to the pair before or after the held one: in the list when it was chosen there, else in the lines.
    fn walk(&mut self, by: isize, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if let Some(led) = self.led_by_list(canvas, cx).cloned() {
            // On from the row of the held pair, whichever others were chosen since.
            self.list.chosen.only(&led);
            self.next_row(by, false, canvas, cx);
        } else {
            self.next(by, canvas, cx);
        }
    }

    /// Marks the held pair as checked and goes to the one after it.
    fn check_next(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let pair = self.led_by_list(canvas, cx).cloned().or_else(|| self.target(canvas).map(|t| t.pair));
        let Some(pair) = pair else { return };
        // Pairs no font kerns are no work to be checked.
        if reading::reads(&cx.view, &pair).is_some() {
            self.seen.mark(&cx.view, &pair);
        }
        self.walk(1, canvas, cx);
    }

    /// Goes `by` gaps on in the order one reads, through all lines of all texts.
    fn next(&mut self, by: isize, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.list.led = None;
        // Also at the last gap, where one stays.
        self.finish(cx);
        let laid = Rc::clone(&canvas.laid);
        let mut all: Vec<(usize, usize)> = Vec::new();
        // A line made of the pairs of a group stops at those only, not at what stands between one and the next.
        let joint = |(l, g): (usize, usize)| {
            let at = laid.lines.get(l).and_then(|line| Some((line.text, pair_of(line, g)?)));
            self.paired.as_ref().zip(at).is_some_and(|((text, pairs), (of, at))| *text == of && !pairs.contains(&at))
        };
        for (l, line) in laid.lines.iter().enumerate() {
            let read = |g: usize| {
                let gap = line.gaps.get(g)?;
                Some(line.letters.get(gap.left)?.items.start.min(line.letters.get(gap.right)?.items.start))
            };
            let mut gaps: Vec<usize> =
                (0..line.gaps.len()).filter(|g| pair_of(line, *g).is_some_and(|p| reading::reads(&line.view, &p).is_some())).collect();
            gaps.sort_by_key(|g| read(*g));
            all.extend(gaps.into_iter().map(|g| (l, g)));
        }
        let now = self.target(canvas).and_then(|t| all.iter().position(|at| *at == (t.line, t.gap)));
        let stops = |nth: &usize| all.get(*nth).is_some_and(|at| !joint(*at));
        let to = match now {
            None => (0..all.len()).find(stops),
            Some(now) if by < 0 => (0..now).rev().find(stops),
            Some(now) => (now + 1..all.len()).find(stops),
        };
        if let Some((l, g)) = to.or(now).and_then(|to| all.get(to).copied()) {
            self.hold_gap(l, g, canvas, cx);
            if let Some(area) = laid.lines.get(l).and_then(|line| area_of(line, g)) {
                canvas.reveal(area);
            }
        }
    }

    /// The undo step of a change to `pair`, in English.
    fn label(view: &View, pair: &Pair) -> String {
        step_name(KernToolWords::english().kern_of.as_str(), "pair", &show(view, pair))
    }

    /// The held gap stands `delta` units off where it was when this drag or run of presses began.
    fn move_by(&mut self, delta: f64, how: How, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        if let Some(target) = self.target(canvas) {
            self.move_at(&target, delta, how, cx, words);
        }
    }

    /// As [`Kern::move_by`] for the gap of `target`.
    fn move_at(&mut self, target: &Target, delta: f64, how: How, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let label = Self::label(&target.view, &target.pair);
        if !self.goes_on(target, matches!(how, How::Drag)) {
            if self.changing() {
                self.change = None;
                self.many = None;
                cx.commit();
            }
            let held = values::hold(&target.view, &target.pair);
            if held.is_empty() {
                return;
            }
            cx.begin(&label);
            tell_between(&target.view, cx, words);
            let (pair, weight) = (target.pair.clone(), target.view.key());
            self.change = Some(Change { pair, weight, held, delta: 0.0, how });
        }
        if let Some(change) = &mut self.change {
            change.delta = delta;
            change.how = how;
            cx.preview(values::change(&change.held, delta, &label));
        }
    }

    /// One more press of a key moves the held gap by `by` units; presses that follow each other are one step.
    fn press_by(&mut self, by: f64, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        if let Some(target) = self.target(canvas) {
            self.press_at(&target, by, cx, words);
        }
    }

    /// As [`Kern::press_by`] for the gap of `target`.
    fn press_at(&mut self, target: &Target, by: f64, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let run = match &self.change {
            Some(c) if self.goes_on(target, false) => c.delta,
            _ => 0.0,
        };
        let at = cx.now();
        self.move_at(target, run + by, How::Presses { at }, cx, words);
    }

    fn goes_on(&self, target: &Target, drag: bool) -> bool {
        let same = |c: &Change| c.pair == target.pair && matches!(c.how, How::Drag) == drag && c.weight == target.view.key();
        self.change.as_ref().is_some_and(same)
    }

    /// Carries out what the hand does on a number that is the value of `pair`: every one of `rows` changes by as much.
    fn turn_value(&mut self, turn: Turn<f64>, view: &View, (pair, rows): (&Pair, &[Pair]), cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let label = || if let [one] = rows { Self::label(view, one) } else { many::label(rows.len()) };
        match turn {
            Turn::Begin => {
                self.finish(cx);
                let held = values::hold_all(view, rows);
                if held.is_empty() || locked(view).is_some() {
                    return;
                }
                let label = label();
                cx.begin(&label);
                tell_between(view, cx, words);
                self.turning = Some(Turning { held, from: value(view, pair), label });
            }
            Turn::To(to) | Turn::Done(to) => {
                let Some(turning) = &self.turning else { return };
                let by = to - turning.from;
                if let Some(command) = values::set_all(&turning.held, &turning.label, |h| h.value() + by) {
                    cx.preview(command);
                }
                if matches!(turn, Turn::Done(_)) {
                    self.finish(cx);
                }
            }
            Turn::Put(to) => {
                self.finish(cx);
                if !Self::open_here(view, cx, words) {
                    return;
                }
                let by = typed_by(view, rows, to);
                let at = |h: &Held| by.map_or(to, |by| h.value() + by);
                let held = values::hold_all(view, rows);
                let other = held.iter().filter(|h| (at(h) - h.value()).abs() > 1e-6);
                if let Some(command) = values::set_all(other, &label(), at) {
                    tell_between(view, cx, words);
                    cx.edit(command);
                }
            }
            Turn::Back => {
                if self.turning.is_some() {
                    self.cancel(cx);
                }
            }
        }
    }

    /// The held gap `delta` units wider, as one step.
    fn nudge(&mut self, delta: f64, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        self.finish(cx);
        let Some(t) = self.target(canvas) else { return };
        let held = values::hold(&t.view, &t.pair);
        if !held.is_empty() {
            tell_between(&t.view, cx, words);
            cx.edit(values::change(&held, delta, &Self::label(&t.view, &t.pair)));
        }
    }

    /// What a field for the value of the held pair gave.
    fn typed_value(&mut self, typed: &kit::Typed, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let Some(text) = &typed.entered else { return };
        if !typed.stepped {
            self.enter(text, canvas, cx, words);
        } else if let Some((t, to)) = self.target(canvas).zip(number_of(text)) {
            self.press_by(to - value(&t.view, &t.pair), canvas, cx, words);
        }
    }

    /// Gives the held pair the value that was typed.
    fn enter(&mut self, text: &str, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        let Some(t) = self.target(canvas) else { return };
        let Some(to) = number_of(text) else {
            cx.say(words.unknown_number.as_str());
            return;
        };
        let delta = to - value(&t.view, &t.pair);
        if delta.abs() > 1e-6 {
            self.nudge(delta, canvas, cx, words);
        }
    }

    /// Kerns one letter of the pair alone from now on, or gives it back to its group.
    fn toggle_only(&mut self, side: Side, canvas: &Canvas, cx: &mut PlaceCx<'_>, words: &KernToolWords) {
        self.finish(cx);
        let Some(t) = self.target(canvas) else { return };
        if t.view.doc.kerning.as_ref().and_then(|index| values::group(index, &t.pair, side)).is_none() {
            return;
        }
        if values::alone(&t.view, &t.pair).has(side) {
            let label = step_name(KernToolWords::english().back.as_str(), "letter", &call(&t.view, values::letter(&t.pair, side)));
            if let Some(command) = values::back(&t.view, &t.pair, side, &label) {
                cx.edit(command);
            }
        } else {
            let label = step_name(KernToolWords::english().only.as_str(), "letter", &call(&t.view, values::letter(&t.pair, side)));
            if let Some(command) = values::open(&t.view, &t.pair, side, &label) {
                tell_between(&t.view, cx, words);
                cx.edit(command);
            }
        }
    }

    /// Offers the pair in the strip, in a word that has it, or else between control letters.
    fn offer_pair(&mut self, pair: &Pair, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        self.fresh();
        let doc = Rc::clone(&cx.view.doc);
        let turned = to_left(&cx.view, pair);
        let found = self.words.with(cx, pair);
        let (mut names, mut at): (Vec<Arc<str>>, usize) = match found.first().filter(|w| w.letters.len() > 2) {
            Some(word) => (word.letters.clone(), word.at),
            None => {
                let (before, after) = words::around(&doc, pair);
                let mut names: Vec<Arc<str>> = before.into_iter().flatten().collect();
                let at = names.len();
                names.extend([Arc::clone(&pair.0), Arc::clone(&pair.1)]);
                names.extend(after.into_iter().rev().flatten());
                (names, at)
            }
        };
        // The words of letters read from right to left come as they stand on the paper, a text as it is typed. Joined forms
        // are typed as their letters, so that the text joins them.
        if turned {
            names.reverse();
            at = names.len().saturating_sub(at + 2);
        }
        let own = names.clone();
        if turned {
            for name in &mut names {
                let plain = reading::plain(name);
                if plain != &**name && doc.font.glyph(plain).is_some() {
                    *name = plain.into();
                }
            }
        }
        let items = names.iter().map(|n| item(&doc, n)).collect();
        let text = canvas.like(items, cx);
        let place = text.at().clone();
        self.pick = None;
        canvas.offer(Offer { by: "kern", name: show(&cx.view, pair), text, hold: Some(at + 1) }, cx);
        self.asked = canvas.strip_id().map(|text| Asked { text, pair: pair.clone(), names: own, at, place });
        self.insist(canvas, cx);
    }

    /// Once the text offered for a pair is shaped: where the font's features made something else of a letter, its parts or
    /// another form, the text shows its letters as they are. The pair asked for is the one that is held. Letters that join
    /// may stand in the form their neighbours give them.
    fn insist(&mut self, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if !canvas.whole {
            return;
        }
        let Some(asked) = self.asked.take().filter(|asked| canvas.strip_id() == Some(asked.text)) else { return };
        let held = self.target(canvas).filter(|t| canvas.laid.lines.get(t.line).is_some_and(|line| line.text == asked.text));
        if held.is_some_and(|t| alike(&cx.view, &t.pair, &asked.pair)) {
            return;
        }
        let doc = Rc::clone(&cx.view.doc);
        let mut text = canvas.like(asked.names.iter().map(|n| item(&doc, n)).collect(), cx).standing(asked.place);
        text.plain = true;
        self.pick = None;
        let offer = Offer { by: "kern", name: show(&cx.view, &asked.pair), text, hold: Some(asked.at + 1) };
        canvas.by_itself(cx, |canvas, cx| canvas.offer(offer, cx));
    }

    /// Puts the next letter of the group in the place of the held pair's letter at `side`, in the text. After the last letter
    /// comes the first.
    fn member(&mut self, side: Side, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.finish(cx);
        let Some(t) = self.target(canvas) else { return };
        let reach = self.reach(&t);
        let own = values::letter(&t.pair, side);
        let place = |name: &Arc<str>| t.view.doc.order.at.get(name).copied().unwrap_or(usize::MAX);
        let mut names: Vec<&Arc<str>> = reach.at(side).all.iter().map(|(name, _)| name).collect();
        names.sort_by_key(|name| (place(name), Arc::clone(name)));
        let Some(at) = names.iter().position(|name| *name == own) else { return };
        let typed = |name: &Arc<str>| reading::typed_as(&t.view.doc, name);
        let now = typed(own);
        let Some(new) = names.iter().cycle().skip(at + 1).take(names.len()).map(|name| typed(name)).find(|name| *name != now) else { return };

        let laid = Rc::clone(&canvas.laid);
        let Some(line) = laid.lines.get(t.line) else { return };
        let beside = |gap: &Gap| if side == Side::Left { gap.left } else { gap.right };
        let Some(spot) = line.gaps.get(t.gap).and_then(|gap| line.spot(beside(gap))) else { return };
        let Some(spot) = canvas.put(spot, &new, cx) else { return };
        self.fresh();
        let laid = Rc::clone(&canvas.laid);
        let Some((at, letter)) = laid.find(spot) else { return };
        let Some(line) = laid.lines.get(at) else { return };
        match line.gaps.iter().position(|gap| beside(gap) == letter) {
            Some(gap) => self.keep_gap(line, gap, canvas, cx),
            None => canvas.hold(spot, cx),
        }
    }

    /// The first gap with this pair, taken and shown: in a line at the weight of the window, which is the one the pair was asked
    /// for at, and among those the row in use; else in another row of that text. Without one the pair is offered. While it is
    /// opened at a place, only the lines that stand there count.
    pub(super) fn go_to(&mut self, pair: &Pair, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let laid = Rc::clone(&canvas.laid);
        let (key, opens) = (cx.view.key(), canvas.aim.is_some());
        let gaps = laid.lines.iter().enumerate().filter(|(_, line)| canvas.is_there(line)).filter_map(|(l, line)| {
            let (away, (other, row)) = (!opens && line.view.key() != key, canvas.away(line));
            let gap = (0..line.gaps.len()).filter(|_| !(away && other)).find(|g| pair_of(line, *g).as_ref() == Some(pair))?;
            Some(((away, other, row), l, gap))
        });
        match gaps.min_by_key(|(rank, ..)| *rank) {
            Some((_, l, g)) => {
                self.hold_gap(l, g, canvas, cx);
                if let Some(area) = laid.lines.get(l).and_then(|line| area_of(line, g)) {
                    canvas.reveal(area);
                }
            }
            None => self.offer_pair(pair, canvas, cx),
        }
    }

    fn step(press: Press) -> f64 {
        let [plain, shift] = STEPS;
        if press.mods.shift { shift } else { plain }
    }

    /// By how much an arrow to a side changes the value of `target`: the second letter goes where the arrow points.
    fn pointed(press: Press, target: &Target) -> f64 {
        let way = if (press.key == Key::ArrowRight) != to_left(&target.view, &target.pair) { 1.0 } else { -1.0 };
        way * Self::step(press)
    }
}

impl Tool for Kern {
    fn take(&mut self, _: &'static str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        if self.target(canvas).is_none() {
            let laid = Rc::clone(&canvas.laid);
            // The row in use comes first: a tool that is taken leads to no other place on the axes without need.
            let lines = laid.lines.iter().enumerate().filter(|(_, line)| !line.gaps.is_empty() && !canvas.away(line).0);
            let first = lines.min_by_key(|(_, line)| canvas.away(line));
            if let Some((at, line)) = first {
                self.hold_gap(at, if line.to_left { line.gaps.len() - 1 } else { 0 }, canvas, cx);
            }
        }
    }

    fn thing(&self, canvas: &Canvas) -> Option<Thing> {
        self.target(canvas).map(|target| Thing::Pair(target.pair.0, target.pair.1))
    }

    fn letters(&self, canvas: &Canvas) -> Option<(TextId, Range<usize>)> {
        let target = self.target(canvas)?;
        let line = canvas.laid.lines.get(target.line)?;
        let gap = line.gaps.get(target.gap)?;
        let (a, b) = (&line.letters.get(gap.left)?.items, &line.letters.get(gap.right)?.items);
        Some((line.text, a.start.min(b.start)..a.end.max(b.end)))
    }

    fn takes_letters(&self) -> bool {
        !self.large()
    }

    /// The Edit menu is about the value of the held pair, as in the list of pairs: the drawings of its letters stay.
    fn edit_held(&mut self, id: &str, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let Some(pair) = self.target(canvas).map(|t| t.pair) else { return false };
        // The large view of the groups covers the pair: nothing of what is out of sight changes.
        if self.large() {
            return true;
        }
        let words = cx.app.tongue.words::<KernToolWords>();
        match id {
            "edit.copy" => {
                self.copy_rows(&[pair], cx, &words);
            }
            "edit.cut" if !self.refuses_cut(cx, &words) => self.cut_rows(&[pair], cx, &words),
            "edit.paste" => self.paste_rows(cx, &words),
            "edit.delete" => self.delete_rows(&[pair], false, cx, &words),
            _ => {}
        }
        true
    }

    fn leave(&mut self, _: &mut Canvas, _: &mut PlaceCx<'_>) {
        self.fresh();
        self.asked = None;
        self.list.wants = None;
    }

    fn pass(&mut self, ui: &Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.ghost = None;
        self.insist(canvas, cx);
        self.seen.follow(&cx.view.doc.font);
        self.end_run(ui, cx);
        if let Some(t) = self.target(canvas).filter(|_| self.behind) {
            self.reach(&t);
        }
    }

    fn pointer(&mut self, ui: &Ui, pointer: &Pointer, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<KernToolWords>();
        match pointer.phase {
            Phase::Press => {
                let Some((at, gap)) = self.under_pointer(pointer, canvas) else { return };
                let laid = Rc::clone(&canvas.laid);
                let Some(line) = laid.lines.get(at) else { return };
                self.finish(cx);
                self.list.led = None;
                self.hold_gap(at, gap, canvas, cx);
                if let Some(pair) = pair_of(line, gap).filter(|_| free(line, gap)) {
                    let (to_left, from) = (to_left(&line.view, &pair), value(&line.view, &pair));
                    self.drag = Some(Drag { scale: line.scale * canvas.eye.zoom, to_left, from });
                }
            }
            Phase::Drag => {
                let Some(mut drag) = self.drag else { return };
                // The press may have ended the typing of a number, which is entered after the line was laid out.
                if let Some(target) = self.target(canvas).filter(|_| self.change.is_none()) {
                    drag.from = value(&target.view, &target.pair);
                    self.drag = Some(drag);
                }
                // The second letter goes with the pointer.
                let right = f64::from(pointer.at.x - pointer.from.x) / drag.scale;
                let delta = in_steps(drag.from, if drag.to_left { -right } else { right });
                if delta.is_finite() && delta != self.change.as_ref().map_or(0.0, |c| c.delta) {
                    self.move_by(delta, How::Drag, canvas, cx, &words);
                }
            }
            Phase::Drop | Phase::Click | Phase::Double => {
                if self.drag.is_some() {
                    self.finish(cx);
                }
            }
            Phase::Hover => {
                let free = |at: &(usize, usize)| canvas.laid.lines.get(at.0).is_some_and(|line| free(line, at.1));
                self.ghost = self.under_pointer(pointer, canvas).filter(free);
            }
        }
    }

    fn cursor(&self, pointer: &Pointer, canvas: &Canvas) -> CursorIcon {
        let over = self.under_pointer(pointer, canvas).is_some_and(|(at, gap)| canvas.laid.lines.get(at).is_some_and(|line| free(line, gap)));
        if self.drag.is_some() || over { CursorIcon::ResizeHorizontal } else { CursorIcon::Default }
    }

    fn key(&mut self, ui: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        if press.mods.command || press.mods.ctrl {
            return false;
        }
        let words = Env::of(ui).words::<KernToolWords>();
        let target = self.target(canvas);
        let open = target.as_ref().is_some_and(|t| reading::reads(&t.view, &t.pair).is_some() && locked(&t.view).is_none());
        match press.key {
            Key::ArrowLeft | Key::ArrowRight => {
                let Some(t) = target else { return false };
                if open {
                    self.press_at(&t, Self::pointed(press, &t), cx, &words);
                }
            }
            Key::ArrowUp => self.walk(-1, canvas, cx),
            Key::ArrowDown => self.walk(1, canvas, cx),
            // The second glyph as one reads, with Shift the first.
            Key::Tab => {
                let Some(t) = target else { return true };
                let second = if to_left(&t.view, &t.pair) { Side::Left } else { Side::Right };
                self.member(if press.mods.shift { second.other() } else { second }, canvas, cx);
            }
            Key::Escape if self.changing() => self.cancel(cx),
            // What follows does something once, however long the key is held.
            Key::Q | Key::E | Key::A | Key::G | Key::X | Key::Slash | Key::Enter | Key::Equals | Key::Delete | Key::Backspace if press.repeat => {}
            Key::Q if open => self.toggle_only(Side::Left, canvas, cx, &words),
            Key::E if open => self.toggle_only(Side::Right, canvas, cx, &words),
            // As in the list of pairs: with Alt out of every weight.
            Key::Delete | Key::Backspace if press.mods.alt => {
                if let Some(t) = target {
                    self.delete_rows(&[t.pair], true, cx, &words);
                }
            }
            Key::Delete | Key::Backspace if open => {
                if let Some(t) = target {
                    self.delete_rows(&[t.pair], false, cx, &words);
                }
            }
            Key::Equals if open => {
                self.finish(cx);
                self.typing = Some(true);
            }
            Key::G => self.show_tab(panel::Tab::Groups, cx),
            Key::A => self.show_tab(panel::Tab::Collisions, cx),
            Key::X => {
                if let Some(t) = target {
                    self.offer_pair(&(t.pair.1, t.pair.0), canvas, cx);
                }
            }
            Key::Enter => self.check_next(canvas, cx),
            Key::Slash => {
                self.tab = panel::Tab::Pairs;
                self.ask_find = true;
            }
            Key::Q | Key::E | Key::Delete | Key::Backspace => {}
            _ => return false,
        }
        true
    }

    fn claims(&self) -> &'static [Chord] {
        chosen::EVERYWHERE
    }

    fn panel_key(&mut self, ui: &Ui, press: Press, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        self.list_key(ui, press, canvas, cx)
    }

    fn under(&self, painter: &Painter, look: &Look, canvas: &Canvas) {
        self.bands(painter, look, canvas);
    }

    fn behind(&self, painter: &Painter, look: &Look, ink: &Ink, canvas: &Canvas) {
        self.along(painter, look, ink, canvas);
    }

    fn over(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.at_gap(ui, canvas, cx);
    }

    fn options(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        self.row(ui, canvas, cx);
    }

    fn left(&mut self, ui: &mut Ui, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) -> bool {
        self.panel(ui, canvas, cx);
        true
    }

    fn kern(&mut self) -> Option<&mut Kern> {
        Some(self)
    }

    fn weight_letters(&self, canvas: &Canvas) -> Option<Vec<Arc<str>>> {
        self.target(canvas).map(|t| vec![t.pair.0, t.pair.1])
    }

    fn settle(&mut self) {
        self.change = None;
        self.many = None;
        self.turning = None;
        self.drag = None;
    }

    fn another_font(&mut self) {
        (self.typing, self.picked) = (None, None);
        self.list.another_font();
        self.group.another_font();
    }

    /// `pair` names the letters in the order one reads, as commands take them.
    fn open(&mut self, at: &Value, canvas: &mut Canvas, cx: &mut PlaceCx<'_>) {
        let name = |i: usize| at.get("pair").and_then(|p| p.get(i)).and_then(Value::as_str).filter(|n| cx.view.doc.font.glyph(n).is_some());
        self.list.led = None;
        let pair = name(0).zip(name(1)).map(|(first, second)| reading::pair(&cx.view.doc, Arc::from(first), Arc::from(second)));
        match pair {
            Some(pair) => self.go_to(&pair, canvas, cx),
            None => self.take("kern", canvas, cx),
        }
    }

    fn save(&self) -> Value {
        json!({ "list": self.list.save(), "behind": self.behind, "bare": self.bare })
    }

    fn restore(&mut self, state: &Value) {
        if let Some(list) = state.get("list") {
            self.list.restore(list);
        }
        self.behind = state.get("behind").and_then(Value::as_bool).unwrap_or(false);
        self.bare = state.get("bare").and_then(Value::as_bool).unwrap_or(false);
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        vec![("kern.seen", Value::String(self.seen.write()))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if let Some(seen) = value.as_str().filter(|_| part == "kern.seen") {
            self.seen.read(seen);
        }
    }

    fn notes(&mut self, doc: &DocState) -> Vec<(&'static str, Value)> {
        self.seen.note(doc).map(|note| (NOTE, note)).into_iter().collect()
    }
}

#[cfg(test)]
mod tests;
