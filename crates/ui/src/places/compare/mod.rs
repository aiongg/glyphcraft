//! Compare: what changed in the font since it was saved or since an older version, or how another font differs from it,
//! and taking single things back.
//!
//! At the left what the font is compared with; the middle shows the letters that differ, a text in both, the pairs, or
//! names and rules; the right pane tells of the one that is held and takes it back. The other font is only read.
//!
//! | Module | Holds |
//! |---|---|
//! | [`found`] | what differs, over all letters, pairs, names and rules |
//! | [`other`] | the other font: reading it, and letters laid over each other |
//! | [`take`] | taking letters and pairs back, and what comes along |
//! | [`grid`] | the letters that differ |
//! | [`kerning`] | the pairs that differ |
//! | [`lines`] | a text set in both fonts |
//! | [`more`] | names, heights, styles and rules |
//! | [`pane`] | the left and the right pane |

pub mod found;
pub mod grid;
pub mod kerning;
pub mod lines;
pub mod more;
pub mod other;
pub mod pane;
pub mod take;

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use craft::host::{PickId, PickRequest, Picked};
use craft::ui::runtime::env::Env;
use egui::{Align, Align2, Key, Layout, Rect, Response, Ui, pos2, vec2};
use glyphcraft_engine::Session;
use glyphcraft_model::Font;
use serde_json::{Value, json};

use self::found::{Dir, Found, Kind, Letter, Pair};
use self::other::{Compared, Other, Overs, With};
use self::take::{Places, Plan};
use super::kit::{self, Hint, say};
use super::release::work::{Desk, Running};
use super::shared::store::View;
use super::tokens::{Look, bold, font, gap, size};
use super::weights::stem::Stems;
use super::{Parts, Place, PlaceCx, PlaceDef, Press};

craft::ui::words! {
    /// The words of Compare.
    pub struct CompareWords {
        /// The place's name in Search and the list of places.
        title: "glyphcraftCompare.title" = "Compare";
        // With what.
        with: "glyphcraftCompare.with" = "This font before";
        last_saved: "glyphcraftCompare.lastSaved" = "As last saved";
        at_start: "glyphcraftCompare.atStart" = "As it began";
        no_versions: "glyphcraftCompare.noVersions" = "No earlier versions yet. With this switch on, each save keeps the one before it.";
        keep: "glyphcraftCompare.keep" = "Keep earlier versions";
        others: "glyphcraftCompare.others" = "Another font";
        choose: "glyphcraftCompare.choose" = "Choose a file…";
        choose_title: "glyphcraftCompare.chooseTitle" = "Compare with";
        fonts: "glyphcraftCompare.fonts" = "Fonts";
        no_window: "glyphcraftCompare.noWindow" = "This system shows no window to choose a file.";
        // The head.
        since: template "glyphcraftCompare.since" = "Since {when}";
        since_saved: "glyphcraftCompare.sinceSaved" = "Since it was last saved";
        since_start: "glyphcraftCompare.sinceStart" = "Since it began";
        against: template "glyphcraftCompare.against" = "Compared with {name}";
        same: "glyphcraftCompare.same" = "Nothing differs";
        letters_differ: template "glyphcraftCompare.lettersDiffer" = "Letters: {n}";
        pairs_differ: template "glyphcraftCompare.pairsDiffer" = "Pairs: {n}";
        more_differ: template "glyphcraftCompare.moreDiffer" = "Names and rules: {n}";
        scaled: template "glyphcraftCompare.scaled" = "It has {n} units per em and is shown at the size of this font.";
        all_back: "glyphcraftCompare.allBack" = "Go back to all of it";
        comparing: template "glyphcraftCompare.comparing" = "Comparing: {n}%";
        stop: "glyphcraftCompare.stop" = "Stop";
        stopped: "glyphcraftCompare.stopped" = "You stopped it.";
        failed: "glyphcraftCompare.failed" = "The other font cannot be read";
        again: "glyphcraftCompare.again" = "Compare again";
        // The pages.
        letters: "glyphcraftCompare.letters" = "Letters";
        text: "glyphcraftCompare.text" = "In a text";
        kerning: "glyphcraftCompare.kerning" = "Kerning";
        more: "glyphcraftCompare.more" = "Names and rules";
        // Seeing both.
        over: "glyphcraftCompare.over" = "Over each other";
        beside: "glyphcraftCompare.beside" = "Side by side";
        then: "glyphcraftCompare.then" = "Then";
        now: "glyphcraftCompare.now" = "Now";
        theirs: "glyphcraftCompare.theirs" = "Other font";
        ours: "glyphcraftCompare.ours" = "This font";
        size: "glyphcraftCompare.size" = "Size of the letters";
        no_weight: template "glyphcraftCompare.noWeight" = "The other font has no weight that goes with {weight}.";
        // The groups of letters.
        drawn: "glyphcraftCompare.drawn" = "Drawn differently";
        moved: "glyphcraftCompare.moved" = "Moved up or down";
        space: "glyphcraftCompare.space" = "Only the space beside them";
        new_since: "glyphcraftCompare.newSince" = "New since then";
        gone_since: "glyphcraftCompare.goneSince" = "Taken out since then";
        only_here: "glyphcraftCompare.onlyHere" = "Only in this font";
        only_there: "glyphcraftCompare.onlyThere" = "Only in the other font";
        parts: "glyphcraftCompare.parts" = "Made of a letter that differs";
        anchors: "glyphcraftCompare.anchors" = "Only the anchors";
        codes: "glyphcraftCompare.codes" = "Only the name or the characters";
        all_same: "glyphcraftCompare.allSame" = "Every letter is the same";
        back_many: template "glyphcraftCompare.backMany" = "Go back to all {n}";
        take_many: template "glyphcraftCompare.takeMany" = "Take all {n}";
        // One letter.
        is_drawn: "glyphcraftCompare.isDrawn" = "The drawing";
        is_moved: "glyphcraftCompare.isMoved" = "The height it stands at";
        is_space: "glyphcraftCompare.isSpace" = "The space beside it";
        is_parts: "glyphcraftCompare.isParts" = "A letter it is made of";
        is_anchors: "glyphcraftCompare.isAnchors" = "The anchors";
        is_codes: "glyphcraftCompare.isCodes" = "The name or the characters";
        differs: "glyphcraftCompare.differs" = "What differs";
        differs_at: template "glyphcraftCompare.differsAt" = "At {weights}";
        called: template "glyphcraftCompare.called" = "Called {name} there";
        go_back: "glyphcraftCompare.goBack" = "Go back to this";
        take_shape: "glyphcraftCompare.takeShape" = "Take this one";
        bring_back: "glyphcraftCompare.bringBack" = "Bring it back";
        take_letter: "glyphcraftCompare.takeLetter" = "Take this letter";
        only: template "glyphcraftCompare.only" = "Only at {weight}";
        locked: "glyphcraftCompare.locked" = "This letter is locked and stays as it is.";
        locked_many: template "glyphcraftCompare.lockedMany" = "Locked, stay as they are: {n}";
        along: "glyphcraftCompare.along" = "Comes along";
        along_note: "glyphcraftCompare.alongNote" = "The letters it is made of differ too.";
        follow: "glyphcraftCompare.follow" = "Changes with it";
        measures: "glyphcraftCompare.measures" = "Measures";
        width: "glyphcraftCompare.width" = "Width";
        left: "glyphcraftCompare.left" = "Left";
        right: "glyphcraftCompare.right" = "Right";
        thick: "glyphcraftCompare.thick" = "Stem";
        in_edit: "glyphcraftCompare.inEdit" = "Open in Edit";
        none_held: "glyphcraftCompare.noneHeld" = "Press a letter to see more of it.";
        // Pairs.
        same_pairs: "glyphcraftCompare.samePairs" = "Every pair is the same";
        listed: template "glyphcraftCompare.listed" = "The {n} largest differences are listed.";
        group_of: template "glyphcraftCompare.groupOf" = "{letter} and {n} more";
        empty_group: template "glyphcraftCompare.emptyGroup" = "Group {name}, empty now";
        regroup: template "glyphcraftCompare.regroup" = "These letters get their group back: {letters}";
        in_kern: "glyphcraftCompare.inKern" = "Open in Kern";
        no_value: "glyphcraftCompare.noValue" = "none";
        // The text.
        type_here: "glyphcraftCompare.typeHere" = "Type a text";
        no_words: "glyphcraftCompare.noWords" = "No words with these letters. Type a text above.";
        // Names and rules.
        names: "glyphcraftCompare.names" = "Names";
        heights: "glyphcraftCompare.heights" = "Heights";
        weights: "glyphcraftCompare.weights" = "Weights";
        styles: "glyphcraftCompare.styles" = "Styles";
        features: "glyphcraftCompare.features" = "Features";
        classes: "glyphcraftCompare.classes" = "Classes";
        code: "glyphcraftCompare.code" = "Code before the features";
        same_more: "glyphcraftCompare.sameMore" = "Names, heights, styles and rules are the same";
        in_release: "glyphcraftCompare.inRelease" = "Names in Release";
        in_features: "glyphcraftCompare.inFeatures" = "Open Features";
        // Undo.
        undo_letters: "glyphcraftCompare.undoLetters" = "Take Letters from Another Version";
        undo_pairs: "glyphcraftCompare.undoPairs" = "Take Kerning from Another Version";
        // Keys.
        key_walk: "glyphcraftCompare.keyWalk" = "next difference";
        key_peek: "glyphcraftCompare.keyPeek" = "hold: only the other one";
        key_way: "glyphcraftCompare.keyWay" = "over or beside";
        key_take: "glyphcraftCompare.keyTake" = "take it back";
        key_open: "glyphcraftCompare.keyOpen" = "draw";
        key_kern: "glyphcraftCompare.keyKern" = "kern";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "compare",
    title: |ui| Env::of(ui).words::<CompareWords>().title.as_str().to_string(),
    key: None,
    group: None,
    // The bar has no room for it by itself: Search, Release and the File menu lead here.
    shows: false,
    make: || Box::new(Compare::default()),
};

/// The sizes of the letters, in points per em.
const SIZES: std::ops::RangeInclusive<f32> = 32.0..=240.0;
/// How long the font stands still before it is compared again, in seconds.
const PAUSE: f64 = 0.4;
/// Most files remembered, and the longest path of one.
const FILES: usize = 6;
const PATH: usize = 4_096;
/// Whether files can be opened by their path and versions are kept.
const DISK: bool = cfg!(not(target_arch = "wasm32"));
/// The setting that keeps the font before each save.
const VERSIONS: &str = "user.useVersions";
/// The room of the head over the pages.
const HEAD: f32 = 74.0;

/// What the middle shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Letters,
    Text,
    Kerning,
    More,
}

impl Page {
    const ALL: [Page; 4] = [Page::Letters, Page::Text, Page::Kerning, Page::More];

    /// Its name in saved setups and on the control channel.
    fn id(self) -> &'static str {
        match self {
            Page::Letters => "letters",
            Page::Text => "text",
            Page::Kerning => "kerning",
            Page::More => "more",
        }
    }

    fn of(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.id() == id)
    }
}

/// How the letters of both fonts are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Over,
    Beside,
    Then,
    Now,
}

impl Way {
    const ALL: [Way; 4] = [Way::Over, Way::Beside, Way::Then, Way::Now];

    fn id(self) -> &'static str {
        match self {
            Way::Over => "over",
            Way::Beside => "beside",
            Way::Then => "then",
            Way::Now => "now",
        }
    }
}

/// What is compared: another one of these needs another answer.
#[derive(Clone)]
struct Question {
    doc: u64,
    font: Arc<Font>,
    /// The font as it was last saved.
    saved: Arc<Font>,
    with: With,
    /// Counts the times the person asked for it anew.
    turn: u32,
}

impl Question {
    /// The other font is the same one.
    fn same_other(&self, other: &Question) -> bool {
        self.doc == other.doc
            && self.turn == other.turn
            && self.with == other.with
            && self.font.units_per_em == other.font.units_per_em
            && (self.with != With::Saved || Arc::ptr_eq(&self.saved, &other.saved))
    }

    fn same(&self, other: &Question) -> bool {
        self.same_other(other) && Arc::ptr_eq(&self.font, &other.font)
    }
}

/// What came of comparing.
struct Answer {
    of: Question,
    /// Differs for every answer there was.
    serial: u64,
    /// Its letters stand in the order of the page.
    found: Found,
    other: Other,
    /// The groups of letters, as ranges of [`Found::letters`].
    groups: Vec<(Kind, Range<usize>)>,
}

/// A comparison under way.
struct Job {
    of: Question,
    running: Running<Result<Compared, String>>,
}

/// The versions kept of the active font's file, the newest first; a browser keeps none.
#[cfg(not(target_arch = "wasm32"))]
fn kept_versions(session: &Session) -> Vec<With> {
    session.kept_versions().into_iter().map(|(v, file)| With::Version { id: v.id, file, at: v.saved }).collect()
}
#[cfg(target_arch = "wasm32")]
fn kept_versions(_: &Session) -> Vec<With> {
    Vec::new()
}

/// The versions kept of the font's file.
struct Kept {
    doc: u64,
    saved: Arc<Font>,
    /// The newest first.
    list: Vec<With>,
    /// The font has a file.
    filed: bool,
}

/// A pair by its direction and sides.
type PairKey = (Dir, String, String);

/// Something the person asked to take back. It waits until the comparison is about the font as it is.
enum Wish {
    /// Letters by their names in the other font, at one drawing or all.
    Letters {
        there: Vec<Arc<str>>,
        only: Option<String>,
    },
    Pairs {
        pairs: Vec<PairKey>,
        only: Option<String>,
    },
}

/// The state of one instance of Compare.
pub struct Compare {
    doc: Option<u64>,
    /// What the font is compared with; `None` until one chose or the page was first shown.
    with: Option<With>,
    turn: u32,
    /// The files compared with lately, the last one first.
    files: Vec<PathBuf>,
    kept: Option<Kept>,
    picking: Option<PickId>,
    job: Option<Job>,
    answer: Option<Answer>,
    failed: Option<(Question, String)>,
    serial: u64,
    /// The font that stands still, and since when.
    still: Option<(Arc<Font>, f64)>,
    /// The next comparison need not wait for the font to stand still.
    hurry: bool,
    wishes: Vec<Wish>,
    page: Page,
    way: Way,
    /// Only the other font shows, while a key is held.
    peek: bool,
    size: f32,
    overs: Overs,
    stems: Stems,
    /// The letter that is held: its place in the list, whether the font has it, and its name.
    held: Option<usize>,
    at: Option<(bool, Arc<str>)>,
    /// The letter of the window when it was last looked at.
    focus: Option<Arc<str>>,
    columns: usize,
    /// The held letter or pair is brought into view.
    reveal: bool,
    planned: Option<(u64, usize, Rc<Plan>)>,
    pair: usize,
    pair_key: Option<PairKey>,
    sides: kerning::Sides,
    text: lines::Text,
}

impl Default for Compare {
    fn default() -> Self {
        Compare {
            doc: None,
            with: None,
            turn: 0,
            files: Vec::new(),
            kept: None,
            picking: None,
            job: None,
            answer: None,
            failed: None,
            serial: 0,
            still: None,
            hurry: false,
            wishes: Vec::new(),
            page: Page::default(),
            way: Way::default(),
            peek: false,
            size: 72.0,
            overs: Overs::default(),
            stems: Stems::default(),
            held: None,
            at: None,
            focus: None,
            columns: 1,
            reveal: false,
            planned: None,
            pair: 0,
            pair_key: None,
            sides: kerning::Sides::default(),
            text: lines::Text::default(),
        }
    }
}

/// Orders the letters by their group and then as the fonts order them, and says which letters each group has.
fn grouped(letters: &mut [Letter], place: impl Fn(&Letter) -> usize) -> Vec<(Kind, Range<usize>)> {
    letters.sort_by_cached_key(|l| (l.kind, place(l)));
    let mut groups: Vec<(Kind, Range<usize>)> = Vec::new();
    for (i, letter) in letters.iter().enumerate() {
        match groups.last_mut() {
            Some((kind, range)) if *kind == letter.kind => range.end = i + 1,
            _ => groups.push((letter.kind, i..i + 1)),
        }
    }
    groups
}

fn key_of(pair: &Pair) -> PairKey {
    (pair.dir, pair.first.clone(), pair.second.clone())
}

impl Compare {
    /// Another font shows: nothing of the last one stays.
    fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        let session = &cx.old_window().session;
        let Some(doc) = session.active() else { return };
        if self.doc.replace(doc.id) != Some(doc.id) {
            self.stop();
            self.with = None;
            self.answer = None;
            self.failed = None;
            self.wishes.clear();
            self.held = None;
            self.at = None;
            self.planned = None;
            self.pair = 0;
            self.pair_key = None;
            self.sides.clear();
            self.text.forget();
        }
        if !self.kept.as_ref().is_some_and(|k| k.doc == doc.id && Arc::ptr_eq(&k.saved, &doc.saved)) {
            self.kept = Some(Kept { doc: doc.id, saved: Arc::clone(&doc.saved), list: kept_versions(session), filed: doc.path.is_some() });
        }
        if self.with.is_none() {
            // A font without changes is the one that was saved; the version before it says more.
            let newest = self.kept.as_ref().and_then(|k| k.list.first()).filter(|_| !doc.modified());
            self.with = Some(newest.cloned().unwrap_or(With::Saved));
        }
    }

    fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.running.desk.stop();
        }
    }

    /// Compares with `with` from now on; choosing the same again reads it again.
    fn choose(&mut self, with: With) {
        if let With::File(path) = &with {
            self.files.retain(|p| p != path);
            self.files.insert(0, path.clone());
            self.files.truncate(FILES);
        }
        if self.with.as_ref() == Some(&with) {
            self.turn = self.turn.wrapping_add(1);
        }
        self.with = Some(with);
        self.wishes.clear();
    }

    fn question(&self, cx: &mut PlaceCx<'_>) -> Option<Question> {
        let with = self.with.clone()?;
        let saved = cx.old_window().session.active().map(|d| Arc::clone(&d.saved))?;
        Some(Question { doc: cx.view.doc.id, font: Arc::clone(&cx.view.doc.font), saved, with, turn: self.turn })
    }

    /// Takes the answer that came, and compares again when the font or the choice changed.
    fn keep(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let Some(now) = self.question(cx) else { return };
        if let Some(job) = self.job.take() {
            if !job.of.same(&now) {
                job.running.desk.stop();
            } else if let Some(out) = job.running.take() {
                match out {
                    Ok(Ok(compared)) => self.land(job.of, compared, cx),
                    Ok(Err(error)) | Err(error) => self.failed = Some((job.of, error)),
                }
            } else {
                self.job = Some(job);
                return;
            }
        }
        let known = self.answer.as_ref().is_some_and(|a| a.of.same(&now)) || self.failed.as_ref().is_some_and(|(of, _)| of.same(&now));
        if known {
            return;
        }
        let time = cx.now();
        let since = match &self.still {
            Some((font, since)) if Arc::ptr_eq(font, &now.font) => *since,
            _ => {
                self.still = Some((Arc::clone(&now.font), time));
                time
            }
        };
        // Only a font being worked on is waited for.
        let old = self.answer.as_ref().filter(|a| a.of.same_other(&now));
        let wait = PAUSE - (time - since);
        if old.is_some() && !self.hurry && wait > 0.0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        let read = old.map(|a| a.other.read.clone());
        self.hurry = false;
        let (font, saved, with) = (Arc::clone(&now.font), Arc::clone(&now.saved), now.with.clone());
        let job = move |_: &mut Session, desk: &Desk| other::work(&font, &with, &saved, read, desk);
        self.job = Running::start(cx, "compare fonts", job).map(|running| Job { of: now, running });
    }

    fn land(&mut self, of: Question, compared: Compared, cx: &PlaceCx<'_>) {
        let Compared { read, mut found } = compared;
        // The same font as before keeps the letters it made.
        let other = match self.answer.take() {
            Some(old) if Arc::ptr_eq(&old.other.read.font, &read.font) => Ok(old.other),
            _ => Other::new(read),
        };
        let other = match other {
            Ok(other) => other,
            Err(error) => {
                self.failed = Some((of, error));
                return;
            }
        };
        let (here, there) = (Rc::clone(&cx.view.doc.order), Rc::clone(&other.doc.order));
        let place = |l: &Letter| {
            let order = if l.here { &here } else { &there };
            order.at.get(&*l.name).copied().unwrap_or(usize::MAX)
        };
        let groups = grouped(&mut found.letters, place);
        self.serial += 1;
        self.planned = None;
        self.failed = None;
        self.sides.clear();
        // The held letter and pair stay; one that no longer differs hands over to what stands in its place.
        let last = found.letters.len().checked_sub(1);
        let by_name = self.at.as_ref().and_then(|(here, name)| found.letters.iter().position(|l| l.here == *here && l.name == *name));
        let focus = || found.letters.iter().position(|l| l.here && *l.name == *cx.focus.glyph);
        self.held = by_name.or(self.held).or_else(focus).or(Some(0)).zip(last).map(|(i, last)| i.min(last));
        self.at = self.held.and_then(|i| found.letters.get(i)).map(|l| (l.here, Arc::clone(&l.name)));
        let same = self.pair_key.as_ref().and_then(|key| found.pairs.iter().position(|p| key_of(p) == *key));
        self.pair = same.unwrap_or(self.pair).min(found.pairs.len().saturating_sub(1));
        self.pair_key = found.pairs.get(self.pair).map(key_of);
        self.answer = Some(Answer { of, serial: self.serial, found, other, groups });
    }

    /// Whether the answer is about the font as it is now.
    fn fresh(&self, cx: &PlaceCx<'_>) -> bool {
        self.answer.as_ref().is_some_and(|a| Arc::ptr_eq(&a.of.font, &cx.view.doc.font) && self.answers(a))
    }

    /// Whether the answer is about the font one chose.
    fn answers(&self, answer: &Answer) -> bool {
        self.doc == Some(answer.of.doc) && self.with.as_ref() == Some(&answer.of.with) && self.turn == answer.of.turn
    }

    /// Follows the letter of the window when it changed elsewhere.
    fn follow(&mut self, cx: &PlaceCx<'_>) {
        if self.focus.as_deref() == Some(&*cx.focus.glyph) {
            return;
        }
        self.focus = Some(Arc::clone(&cx.focus.glyph));
        let there = self.answer.as_ref().and_then(|a| a.found.letters.iter().position(|l| l.here && l.name == cx.focus.glyph));
        if let Some(i) = there {
            self.held = Some(i);
            self.at = Some((true, Arc::clone(&cx.focus.glyph)));
        }
    }

    fn held_letter(&self) -> Option<(&Answer, &Letter)> {
        let answer = self.answer.as_ref()?;
        Some((answer, answer.found.letters.get(self.held?)?))
    }

    /// Holds the letter at `i` of the list.
    fn hold(&mut self, i: usize, cx: &mut PlaceCx<'_>) {
        let Some(letter) = self.answer.as_ref().and_then(|a| a.found.letters.get(i)) else { return };
        let (here, name) = (letter.here, Arc::clone(&letter.name));
        self.held = Some(i);
        if here {
            cx.hold(&name);
            self.focus = Some(Arc::clone(&cx.focus.glyph));
        }
        self.at = Some((here, name));
    }

    fn hold_pair(&mut self, i: usize) {
        if let Some(pair) = self.answer.as_ref().and_then(|a| a.found.pairs.get(i)) {
            self.pair_key = Some(key_of(pair));
            self.pair = i;
        }
    }

    /// Goes to another difference: `across` steps along the list, or `down` rows.
    fn walk(&mut self, across: isize, down: isize, cx: &mut PlaceCx<'_>) {
        let Some(answer) = &self.answer else { return };
        self.reveal = true;
        if self.page == Page::Kerning {
            let last = answer.found.pairs.len().saturating_sub(1);
            self.hold_pair(self.pair.saturating_add_signed(across + down).min(last));
            return;
        }
        let last = answer.found.letters.len().saturating_sub(1);
        let next = match self.held {
            None => 0,
            Some(i) if down != 0 => grid::row_beside(&answer.groups, self.columns, i, down > 0),
            Some(i) => i.saturating_add_signed(across).min(last),
        };
        self.hold(next, cx);
    }

    /// What comes along when the held letter is taken.
    fn plan(&mut self, cx: &PlaceCx<'_>) -> Option<Rc<Plan>> {
        let (answer, i) = (self.answer.as_ref()?, self.held?);
        if let Some((serial, of, plan)) = &self.planned
            && (*serial, *of) == (answer.serial, i)
        {
            return Some(Rc::clone(plan));
        }
        let plan = take::plan(&cx.view.doc.font, &answer.other.read.font, &answer.found, &Places::of(&answer.found), &[i]);
        let plan = Rc::new(plan);
        self.planned = Some((answer.serial, i, Rc::clone(&plan)));
        Some(plan)
    }

    /// The drawing one holds, if it was drawn: what "only at this weight" is about.
    fn drawn_here(cx: &PlaceCx<'_>) -> Option<(String, String)> {
        let weight = cx.view.weight()?;
        Some((weight.drawn.clone()?, weight.name.clone()))
    }

    /// Asks for the held letter from the other font, at the drawing `only` or all of them, and goes on to the next one.
    fn take_letter(&mut self, only: Option<String>, cx: &mut PlaceCx<'_>) {
        let Some((answer, letter)) = self.held_letter() else { return };
        let Some(there) = letter.there.clone() else { return };
        let count = answer.found.letters.len();
        let all = only.is_none();
        self.wishes.push(Wish::Letters { there: vec![there], only });
        if all && let Some(i) = self.held {
            // The last one goes back to the one before it.
            let next = if i + 1 < count { i + 1 } else { i.saturating_sub(1) };
            self.hold(next, cx);
        }
    }

    fn take_pair(&mut self, only: Option<String>) {
        let Some(answer) = &self.answer else { return };
        let count = answer.found.pairs.len();
        let Some(pair) = answer.found.pairs.get(self.pair) else { return };
        let all = only.is_none();
        self.wishes.push(Wish::Pairs { pairs: vec![key_of(pair)], only });
        if all {
            self.hold_pair(if self.pair + 1 < count { self.pair + 1 } else { self.pair.saturating_sub(1) });
        }
    }

    /// Takes back the next thing that was asked for, as one undo step.
    fn grant(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, words: &CompareWords) {
        if self.wishes.is_empty() {
            return;
        }
        if !self.fresh(cx) {
            // A comparison that was stopped or failed never comes to it.
            if self.job.is_none() && self.failed.is_some() {
                self.wishes.clear();
            }
            return;
        }
        ui.ctx().request_repaint();
        // Something else is being moved: it becomes an undo step first.
        if cx.old_window().session.interaction().is_some() {
            cx.end();
            return;
        }
        let wish = self.wishes.remove(0);
        let Some(answer) = &self.answer else { return };
        let found = &answer.found;
        let then = Arc::clone(&answer.other.read.font);
        let done = match &wish {
            Wish::Letters { there, only } => {
                let places = Places::of(found);
                let chosen: Vec<usize> = there.iter().filter_map(|n| places.there(n)).collect();
                let plan = take::plan(&cx.view.doc.font, &then, found, &places, &chosen);
                if plan.locked > 0 {
                    cx.say(words.locked_many.fill(&[("n", plan.locked.to_string().as_str())]));
                }
                if plan.letters.is_empty() {
                    return;
                }
                let kin = answer.of.with.kin();
                cx.old_window().session.edit(words.undo_letters.as_str(), |f| {
                    take::letters(f, &then, found, &plan, only.as_deref(), kin);
                    Ok(())
                })
            }
            Wish::Pairs { pairs, only } => {
                let asked: HashSet<(Dir, &str, &str)> = pairs.iter().map(|(dir, a, b)| (*dir, a.as_str(), b.as_str())).collect();
                let chosen: Vec<&Pair> = found.pairs.iter().filter(|p| asked.contains(&(p.dir, p.first.as_str(), p.second.as_str()))).collect();
                if chosen.is_empty() {
                    return;
                }
                cx.old_window().session.edit(words.undo_pairs.as_str(), |f| {
                    take::pairs(f, &then, &chosen, only.as_deref());
                    Ok(())
                })
            }
        };
        match done {
            Ok(()) => {
                cx.old_window().view_changed();
                self.hurry = true;
            }
            Err(error) => cx.say(error.to_string()),
        }
    }

    /// Goes back to the whole font as it was.
    fn all_back(&mut self, cx: &mut PlaceCx<'_>) {
        match &self.with {
            Some(With::Saved) => cx.run("file.revertToSaved", json!({})),
            Some(With::Version { id, .. }) => cx.run("file.revertTo", json!({ "version": id })),
            _ => return,
        }
        self.hurry = true;
    }

    fn pick_file(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<CompareWords>();
        let request =
            PickRequest::open("document").title(words.choose_title.as_str()).filter(words.fonts.as_str(), crate::app::open::OPEN_EXTENSIONS);
        self.picking = Some(cx.old_window().host.files().pick(request));
    }

    /// Takes the file that was chosen.
    fn poll(&mut self, cx: &mut PlaceCx<'_>, words: &CompareWords) {
        let Some(id) = self.picking.take() else { return };
        match cx.old_window().host.files().take_answer(id) {
            None => self.picking = Some(id),
            Some(Picked::Paths(paths)) => {
                if let Some(path) = paths.into_iter().next() {
                    self.choose(With::File(path));
                }
            }
            Some(Picked::Cancelled) => {}
            Some(_) => cx.say(words.no_window.as_str()),
        }
    }

    /// How the letters are shown now.
    fn way_now(&self) -> Way {
        if self.peek { Way::Then } else { self.way }
    }

    /// What the two fonts are called: the other one, and this one.
    fn sides<'w>(&self, words: &'w CompareWords) -> (&'w str, &'w str) {
        match &self.with {
            Some(With::File(_)) => (words.theirs.as_str(), words.ours.as_str()),
            _ => (words.then.as_str(), words.now.as_str()),
        }
    }

    /// Whether the other font is this one at another time.
    fn kin(&self) -> bool {
        self.with.as_ref().is_none_or(With::kin)
    }

    /// The title over the pages.
    fn heading(&self, words: &CompareWords) -> String {
        let filed = self.kept.as_ref().is_some_and(|k| k.filed);
        match &self.with {
            Some(with @ With::File(_)) => words.against.fill(&[("name", pane::name_of(with, filed, words).as_str())]),
            Some(with @ With::Version { .. }) => words.since.fill(&[("when", pane::name_of(with, filed, words).as_str())]),
            _ if filed => words.since_saved.as_str().to_string(),
            _ => words.since_start.as_str().to_string(),
        }
    }

    /// The head over the pages: what is compared, how much differs, which colour is which, and going back to all of it.
    fn head(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, rect: Rect, words: &CompareWords) {
        let look = Look::of(ui);
        let Some(answer) = &self.answer else { return };
        let left = rect.left() + gap::XL;
        let title = pos2(left, rect.top() + 26.0);
        kit::lay_line(ui, title, &self.heading(words), bold(18.0), look.text, (rect.width() * 0.6).max(120.0));
        let found = &answer.found;
        let mut told: Vec<String> = Vec::new();
        for (n, template) in
            [(found.letters.len(), &words.letters_differ), (found.pair_count, &words.pairs_differ), (found.facts.len(), &words.more_differ)]
        {
            if n > 0 {
                told.push(template.fill(&[("n", n.to_string().as_str())]));
            }
        }
        if told.is_empty() {
            told.push(words.same.as_str().to_string());
        }
        if let Some(had) = answer.other.read.scaled {
            told.push(words.scaled.fill(&[("n", had.to_string().as_str())]));
        }
        let y = rect.top() + 52.0;
        let mut x = say(ui, pos2(left, y), Align2::LEFT_CENTER, &told.join("   "), font(size::TEXT), look.quiet).right() + gap::XL;
        if matches!(self.page, Page::Letters | Page::Text) && self.way_now() == Way::Over && !found.is_empty() {
            let (then, now) = self.sides(words);
            for (name, colour) in [(then, look.bad), (now, look.hold)] {
                ui.painter().circle_filled(pos2(x + 4.0, y), 4.0, colour);
                x = say(ui, pos2(x + 13.0, y), Align2::LEFT_CENTER, name, font(size::SMALL), look.quiet).right() + gap::M;
            }
        }
        let back = self.kin() && !found.is_empty() && self.job.is_none() && self.fresh(cx) && self.wishes.is_empty();
        let kin = self.kin() && !found.is_empty();
        let percent = self.job.as_ref().map(|j| (j.running.desk.progress().part() * 100.0).floor());
        let at = Rect::from_min_max(pos2(rect.center().x, rect.top() + 8.0), pos2(rect.right() - gap::L, rect.top() + 42.0));
        let (mut stop, mut all) = (false, false);
        kit::part(ui, at, "compare.do", Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = gap::S;
            if let Some(percent) = percent {
                stop = kit::button(ui, words.stop.as_str(), false, true).clicked();
                let text = words.comparing.fill(&[("n", format!("{percent:.0}").as_str())]);
                let wide = kit::lay(ui.painter(), &text, font(size::TEXT), look.quiet).size().x;
                let room = ui.allocate_space(vec2(wide, size::control())).1;
                say(ui, room.left_center(), Align2::LEFT_CENTER, &text, font(size::TEXT), look.quiet);
            } else if kin {
                all = kit::button(ui, words.all_back.as_str(), false, back).clicked();
            }
        });
        if stop && let Some(job) = &self.job {
            job.running.desk.stop();
        }
        if all {
            self.all_back(cx);
        }
    }

    /// What stands in the middle while there is nothing to show yet: how far it is, or why it stopped.
    fn waiting(&mut self, ui: &mut Ui, words: &CompareWords) {
        let look = Look::of(ui);
        let middle = ui.max_rect().center();
        let rect = Rect::from_center_size(middle, vec2(ui.max_rect().width().min(420.0), 160.0));
        let (mut stop, mut again) = (false, false);
        let failed = self.failed.as_ref().filter(|_| self.job.is_none()).map(|(_, error)| error.clone());
        let progress = self.job.as_ref().map(|j| j.running.desk.progress().part());
        kit::part(ui, rect, "compare.wait", Layout::top_down(Align::Center), |ui| {
            if let Some(error) = failed {
                let title = if error.is_empty() { words.stopped.as_str() } else { words.failed.as_str() };
                let line = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
                say(ui, line.center(), Align2::CENTER_CENTER, title, bold(size::TITLE), look.text);
                super::release::parts::note(ui, &error);
                ui.add_space(gap::M);
                again = kit::button(ui, words.again.as_str(), false, true).clicked();
            } else if let Some(part) = progress {
                let line = ui.allocate_space(vec2(ui.available_width(), size::control())).1;
                let text = words.comparing.fill(&[("n", format!("{:.0}", (part * 100.0).floor()).as_str())]);
                say(ui, line.center(), Align2::CENTER_CENTER, &text, font(size::TITLE), look.quiet);
                super::release::parts::bar(ui, words.title.as_str(), part);
                ui.add_space(gap::M);
                stop = kit::button(ui, words.stop.as_str(), false, true).clicked();
            }
        });
        if stop && let Some(job) = &self.job {
            job.running.desk.stop();
        }
        if again {
            self.turn = self.turn.wrapping_add(1);
        }
    }
}

impl Place for Compare {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { options: true, left: true, right: matches!(self.page, Page::Letters | Page::Kerning), weights: self.page != Page::More }
    }

    fn options(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        let words = Env::of(ui).words::<CompareWords>();
        ui.spacing_mut().item_spacing.x = gap::S;
        let count = |n: usize| if n > 0 { format!(" {n}") } else { String::new() };
        let found = self.answer.as_ref().filter(|a| self.answers(a)).map(|a| &a.found);
        let names = [
            (Page::Letters, format!("{}{}", words.letters.as_str(), count(found.map_or(0, |f| f.letters.len())))),
            (Page::Text, words.text.as_str().to_string()),
            (Page::Kerning, format!("{}{}", words.kerning.as_str(), count(found.map_or(0, |f| f.pair_count)))),
            (Page::More, format!("{}{}", words.more.as_str(), count(found.map_or(0, |f| f.facts.len())))),
        ];
        let pages: Vec<(Page, &str, &str)> = names.iter().map(|(page, name)| (*page, name.as_str(), "")).collect();
        if let Some(page) = kit::segments(ui, self.page, &pages) {
            self.page = page;
            self.reveal = true;
        }
        if matches!(self.page, Page::Letters | Page::Text) {
            let (then, now) = self.sides(&words);
            let ways = [(Way::Over, words.over.as_str(), ""), (Way::Beside, words.beside.as_str(), ""), (Way::Then, then, ""), (Way::Now, now, "")];
            if let Some(way) = kit::segments(ui, self.way, &ways) {
                self.way = way;
            }
        }
        if matches!(self.page, Page::Letters | Page::Text) {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let track = if ui.available_width() < 300.0 { 64.0 } else { 110.0 };
                if kit::size_slider(ui, words.size.as_str(), &mut self.size, SIZES, track) {
                    self.reveal = true;
                }
            });
        }
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        self.sources(ui, cx);
    }

    fn middle(&mut self, ui: &mut Ui, canvas: &Response, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        let words = Env::of(ui).words::<CompareWords>();
        let here = ui.ctx().memory(|m| m.focused()).is_none_or(|id| id == canvas.id);
        self.peek = here && cx.active && matches!(self.page, Page::Letters | Page::Text) && ui.input(|i| i.key_down(Key::Space));
        self.poll(cx, &words);
        self.keep(ui, cx);
        self.grant(ui, cx, &words);
        self.follow(cx);
        self.overs.begin();
        let failed = self.job.is_none() && self.failed.is_some() && !self.fresh(cx);
        if failed || !self.answer.as_ref().is_some_and(|a| self.answers(a)) {
            self.waiting(ui, &words);
            return;
        }
        let whole = ui.max_rect();
        let (head, room) = whole.split_top_bottom_at_y(whole.top() + HEAD.min(whole.height()));
        self.head(ui, cx, head, &words);
        match self.page {
            Page::Letters => self.letters_page(ui, cx, room, &words),
            Page::Text => self.text_page(ui, cx, room, &words),
            Page::Kerning => self.kerning_page(ui, cx, room, &words),
            Page::More => self.more_page(ui, cx, room, &words),
        }
        self.made_later(ui);
    }

    fn right(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        if !self.answer.as_ref().is_some_and(|a| self.answers(a)) {
            return;
        }
        match self.page {
            Page::Letters => self.about_letter(ui, cx),
            Page::Kerning => self.about_pair(ui, cx),
            Page::Text | Page::More => {}
        }
        self.made_later(ui);
    }

    /// How much of the black differs at each weight, or how much the width does; for a pair its values.
    fn weight_note(&self, view: &View, cx: &PlaceCx<'_>) -> String {
        match self.page {
            Page::Letters => self.letter_note(view),
            Page::Kerning => self.pair_note(view, cx),
            Page::Text | Page::More => String::new(),
        }
    }

    fn weight_letters(&self, cx: &PlaceCx<'_>) -> Vec<Arc<str>> {
        match self.page {
            Page::Letters => match &self.at {
                Some((true, name)) => vec![Arc::clone(name)],
                // The row shows this font, which lacks the letter.
                Some((false, _)) => Vec::new(),
                None => vec![Arc::clone(&cx.focus.glyph)],
            },
            Page::Kerning => self.pair_letters(cx),
            Page::Text | Page::More => vec![Arc::clone(&cx.focus.glyph)],
        }
    }

    fn keys(&self, ui: &Ui, _: &PlaceCx<'_>) -> Vec<Hint> {
        let words = Env::of(ui).words::<CompareWords>();
        let mut keys = Vec::new();
        let listed = match self.page {
            Page::Letters => self.held.is_some(),
            Page::Kerning => self.pair_key.is_some(),
            Page::Text | Page::More => false,
        };
        if listed {
            keys.push(Hint::new(if self.page == Page::Letters { "← ↑ → ↓" } else { "↑ ↓" }, words.key_walk.as_str()));
        }
        if matches!(self.page, Page::Letters | Page::Text) {
            keys.push(Hint::new("Space", words.key_peek.as_str()));
            keys.push(Hint::new("Tab", words.key_way.as_str()));
        }
        if listed {
            keys.push(Hint::new("T", words.key_take.as_str()));
            keys.push(Hint::new("Enter", if self.page == Page::Letters { words.key_open.as_str() } else { words.key_kern.as_str() }));
        }
        keys
    }

    fn key(&mut self, _: &Ui, press: Press, cx: &mut PlaceCx<'_>) -> bool {
        if !press.mods.is_none() {
            return false;
        }
        let listed = matches!(self.page, Page::Letters | Page::Kerning);
        match press.key {
            Key::ArrowLeft if listed => self.walk(-1, 0, cx),
            Key::ArrowRight if listed => self.walk(1, 0, cx),
            Key::ArrowUp if listed => self.walk(0, -1, cx),
            Key::ArrowDown if listed => self.walk(0, 1, cx),
            Key::Tab if self.page != Page::Kerning => self.way = if self.way == Way::Over { Way::Beside } else { Way::Over },
            // Held down it shows the other font alone; it does nothing by itself.
            Key::Space => {}
            Key::T if listed && !press.repeat => {
                if self.page == Page::Letters {
                    self.take_letter(None, cx);
                } else {
                    self.take_pair(None);
                }
            }
            Key::Enter if listed && !press.repeat => {
                if self.page == Page::Letters {
                    self.open_in_edit(cx);
                } else {
                    self.open_in_kern(cx);
                }
            }
            _ => return false,
        }
        true
    }

    /// `with` is `saved` or the id of a version, `path` another font's file, `page` one of the pages.
    fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        let text = |key: &str| at.get(key).and_then(Value::as_str);
        if let Some(page) = text("page").and_then(Page::of) {
            self.page = page;
            self.reveal = true;
        }
        if let Some(path) = text("path").filter(|p| DISK && p.len() <= PATH).map(PathBuf::from).filter(|p| p.is_absolute()) {
            self.choose(With::File(path));
            return;
        }
        match text("with") {
            Some("saved") => self.choose(With::Saved),
            Some(id) => {
                let named = |with: &&With| matches!(with, With::Version { id: kept, .. } if kept == id);
                if let Some(with) = self.kept.as_ref().and_then(|k| k.list.iter().find(named)).cloned() {
                    self.choose(with);
                }
            }
            None => {}
        }
    }

    fn returns(&self) -> bool {
        true
    }

    fn save(&self) -> Value {
        json!({ "page": self.page.id(), "way": self.way.id(), "size": self.size, "words": self.text.choice() })
    }

    fn restore(&mut self, state: &Value) {
        let text = |key: &str| state.get(key).and_then(Value::as_str);
        if let Some(page) = text("page").and_then(Page::of) {
            self.page = page;
        }
        if let Some(way) = text("way").and_then(|id| Way::ALL.into_iter().find(|w| w.id() == id)) {
            self.way = way;
        }
        if let Some(size) = state.get("size").and_then(Value::as_f64).filter(|s| s.is_finite()) {
            self.size = (size as f32).clamp(*SIZES.start(), *SIZES.end());
        }
        if let Some(id) = text("words") {
            self.text.choose(id);
        }
    }

    fn work(&self) -> Vec<(&'static str, Value)> {
        let files: Vec<&str> = self.files.iter().filter_map(|p| p.to_str()).filter(|p| p.len() <= PATH).collect();
        vec![("compare.files", json!(files))]
    }

    fn take_work(&mut self, part: &str, value: &Value) {
        if let Some(files) = value.as_array().filter(|_| part == "compare.files") {
            let paths = files.iter().filter_map(Value::as_str).filter(|p| p.len() <= PATH).map(PathBuf::from);
            self.files = paths.filter(|p| p.is_absolute()).take(FILES).collect();
        }
    }
}

#[cfg(test)]
mod tests;
