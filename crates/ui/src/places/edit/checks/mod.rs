//! The panel Checks (card C1): what is wrong in the font, the held glyph or the files.
//!
//! | Module | Holds |
//! |---|---|
//! | [`blending`] | the button for letters whose shapes stand in another order from weight to weight |
//! | [`dents`] | the kinks between two drawings: which ones, and the place halfway |
//! | [`digest`] | what a repair did, for the words one reads after it |
//! | [`found`] | a run of the checks and its answer, sorted for the list |
//! | [`list`] | what shows: a row for each kind of fault, the strip of its glyphs, the bottom row |
//! | [`noted`] | which glyphs the last look at a font found something in, for the set With issues in Glyphs |
//! | [`plain`] | the common faults in few words |
//! | [`repairs`] | the repairs one pressed for, which the window's frame puts into the font |
//!
//! The checks run on a copy of the font on a thread of their own (`release::work`), again when the font stood still for
//! a moment, and examine only the drawings that changed ([`glyphcraft_engine::AuditMemory`]). The whole font is looked at
//! while the list shows. Those that need the finished files compile them, so they run when one asks. For the dot at the icon
//! of the panel ([`Checks::dot`]) the held letter alone is looked at, in a large font too.
//!
//! In a large font ([`found::large`]) nothing but the held letter is looked at before somebody presses Check Again, and again after each change of the font; Fix All is not tried there.
//!
//! What Fix All does is tried on such a copy first ([`found::try_all`]), so it is off where nothing can be repaired. The press takes the font from there, and the repair of one kind is
//! made on a copy too: nothing is checked or compiled in the window. A look or a trial ends as soon as the font is another
//! one, and when one leaves the place. A repair goes on when one leaves, and is dropped when the font is another one.
//!
//! A run away from the document leaves the one the engine keeps for commands and agents alone. So a repair names its
//! checks and letters instead of results, and finds them again in the font as it is then.

pub mod blending;
mod dents;
pub mod digest;
pub mod found;
mod list;
pub mod noted;
mod plain;
pub mod repairs;
pub mod unattached;

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use craft::host::PickRequest;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::WordSet as _;
use craft_ext::ui::runtime::shown::is_recent;
use egui::Context;
use glyphcraft_engine::Session;
use serde_json::{Value, json};

use self::digest::Digest;
use self::found::{About, Alone, Chosen, Found, Kind, KindKey, Profiles, Repair, Scope, Start, Tried};
use self::list::{List, ListKey, Row};
use self::plain::PlainWords;
use self::repairs::{Anew, Pressed, Ready};
use crate::app::Msg;
use crate::app::tongue::Tongue;
use crate::places::kit::panel::MenuRow;
use crate::places::release::work::{Checked, Desk};
use crate::places::shared::stand::Stand;
use crate::places::tokens::Look;
use crate::places::{PlaceCx, put};
use crate::shell::font_audit::reveal::font_info_tab;
use crate::shell::font_audit::run::Severity;
use crate::shell::font_info_tabs::show_code;

craft::ui::words! {
    /// The words of the panel Checks.
    pub struct ChecksWords {
        /// On its tab where it stands outside the dock, and over the glyphs of all faults in Glyphs.
        title: "glyphcraftChecks.title" = "Checks";
        menu: "glyphcraftChecks.menu" = "Panel Menu";
        /// What the list is about.
        font: "glyphcraftChecks.font" = "Font";
        letter: "glyphcraftChecks.letter" = "Glyph";
        files: "glyphcraftChecks.files" = "Files";
        edit_profile: "glyphcraftChecks.editProfile" = "Choose Checks…";
        report: "glyphcraftChecks.report" = "Save Report…";
        show_ignored: "glyphcraftChecks.showIgnored" = "Show Ignored";
        no_window: "glyphcraftChecks.noWindow" = "No file window here";
        /// The sets of checks that come with the app.
        outlines: "glyphcraftChecks.outlines" = "Outlines";
        opentype: "glyphcraftChecks.opentype" = "OpenType";
        universal: "glyphcraftChecks.universal" = "Universal";
        strict: "glyphcraftChecks.strict" = "Strict";
        legibility: "glyphcraftChecks.legibility" = "Vehicles";
        fix: "glyphcraftChecks.fix" = "Fix";
        ignore: "glyphcraftChecks.ignore" = "Ignore";
        unignore: "glyphcraftChecks.unignore" = "Stop Ignoring";
        again: "glyphcraftChecks.again" = "Check Again";
        in_grid: "glyphcraftChecks.inGrid" = "Show in Grid";
        /// Also the name of the step in the history.
        fix_all: "glyphcraftChecks.fixAll" = "Fix All";
        /// Glyphs without a drawing, which are no faults.
        empty: "glyphcraftChecks.empty" = "Empty glyphs";
        /// Some of the font files could not be made, so nothing is known of them. Leads to what stops them.
        unmade: "glyphcraftChecks.unmade" = "Files not checked";
        /// In place of the list: nobody asked yet for a look at a large font, and nothing was found.
        not_checked: "glyphcraftChecks.notChecked" = "Not checked";
        none: "glyphcraftChecks.none" = "No problems";
        nothing_fixed: "glyphcraftChecks.nothingFixed" = "Nothing could be fixed";
        /// After a repair: how many glyphs it repaired, or that it repaired something of the whole font.
        fixed: count "glyphcraftChecks.fixed" = "Fixed in {n} glyph." | "Fixed in {n} glyphs.";
        fixed_font: "glyphcraftChecks.fixedFont" = "Fixed.";
        /// With how many of its faults are left.
        fixed_part: template "glyphcraftChecks.fixedPart" = "Fixed in part: {n} left.";
        /// Behind the number of glyphs: how many faults of the font or of pairs are left.
        font_left: template "glyphcraftChecks.fontLeft" = "Left in the font: {n}.";
        /// Behind that: in how many glyphs some of the faults are left, and in how many the repair was not made, and why.
        stay_part: template "glyphcraftChecks.stayPart" = "Problems left in {n}.";
        stay_faults: template "glyphcraftChecks.stayFaults" = "Not fixed in {n}: that would make more problems than it solves.";
        stay_shape: template "glyphcraftChecks.stayShape" = "Not fixed in {n}: the glyph would look different.";
        stay_blend: template "glyphcraftChecks.stayBlend" = "Not fixed in {n}: the masters would no longer match.";
        stay_locked: template "glyphcraftChecks.stayLocked" = "Not fixed in {n}: locked.";
        stay_components: template "glyphcraftChecks.stayComponents" = "Not fixed in {n}: components aren’t decomposed with Fix All.";
        stay_drawing: template "glyphcraftChecks.stayDrawing" = "Not fixed in {n}: no automatic fix.";
        /// Last: faults the repair brought up, each with how many more there are.
        raised: template "glyphcraftChecks.raised" = "New: {faults}.";
        /// A repair was not taken: the font is another one than at the press.
        moved: "glyphcraftChecks.moved" = "The font changed meanwhile. Press Fix again.";
        /// A repair was tried and taken back.
        more_faults: "glyphcraftChecks.moreFaults" = "Not fixed: that would make more problems than it solves. Press the glyph to draw it.";
        other_shape: "glyphcraftChecks.otherShape" = "Not fixed: the glyph would look different. Press the glyph to draw it.";
        no_blend: "glyphcraftChecks.noBlend" = "Not fixed: the masters would no longer match. Press the glyph to draw it.";
        locked: "glyphcraftChecks.locked" = "Not fixed: the glyph or one of its components is locked.";
        /// The tooltip of a kink, whose line has only the names of the glyph and of the two masters.
        kink: template "glyphcraftChecks.kink" = "A node is smooth in {one} and in {other}, and makes a corner between them.";
        /// At the icon of the panel, which has a dot then.
        problems: count "glyphcraftChecks.problems" = "{n} problem in this glyph" | "{n} problems in this glyph";
    }
}

/// The ids of the rows of the menu that choose a set of checks, by the place of the set in the list of the engine.
const SETS: [&str; 16] = [
    "set.0", "set.1", "set.2", "set.3", "set.4", "set.5", "set.6", "set.7", "set.8", "set.9", "set.10", "set.11", "set.12", "set.13", "set.14",
    "set.15",
];
/// The kinds of file a report is saved as, the usual one first.
const REPORTS: [&[&str]; 4] = [&["html", "htm"], &["md", "markdown"], &["txt", "log"], &["json"]];
/// The answer to a repair ([`Checks::answer`]).
pub const FIXED: &str = "checks.fixed";
/// The checks whose faults the page Line spacing of Release repairs.
const LINES: [&str; 2] = ["check.metrics.hheaMatchesTypo", "check.metrics.winAscentDescent"];
/// How long a letter stays pale after its repair, at least, in seconds: until the font has changed.
const PALE: f64 = 0.6;
/// Most entries of the list of what is ignored that one press makes or takes out.
const MAX_ENTRIES: usize = 60_000;
/// Passes a letter that is gone to has to show before its points are selected, and the most one waits for it.
const SETTLED: u8 = 3;
const PATIENCE: u8 = 60;

/// A font at a revision, with what stands for the files its feature code includes. No check reads an image.
type At = (u64, u64, u64);
type Answer = Result<Found, String>;
/// The font, its files when they were checked as they are now, and the letter when it is about one.
type TryKey = (At, Option<At>, Option<Arc<str>>);

/// A letter whose fault was repaired or ignored, until the next run says what is left.
struct Wait {
    check: String,
    about: About,
    /// `None`: every one of its kind.
    name: Option<Arc<str>>,
    since: f64,
}

/// The points of a fault one goes to, until its letter shows.
struct Wanted {
    font: At,
    glyph: Arc<str>,
    master: String,
    layer: String,
    points: Vec<[usize; 2]>,
    passes: u8,
    there: u8,
}

/// What the dot at the icon of the panel says, and what that was read from.
struct Said {
    font: At,
    /// Whether the files were checked as well.
    files: bool,
    glyph: Arc<str>,
    count: usize,
}

/// How the checks of the font and its files stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not all of it is known of the font as it is now.
    Looking,
    /// Nobody asked yet for a look at a large font.
    Waiting,
    /// Some of it could not be looked at.
    Failed,
    /// All of it is known.
    Known,
}

/// What the list is about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    #[default]
    Font,
    /// The held glyph.
    Glyph,
    /// The files that would be made of the font.
    Files,
}

/// What a press in the list asks for.
enum Act {
    Show(Shows),
    Go(Arc<Kind>, Option<usize>),
    /// The place of a kink: the letter, by its place in the kind, and which of its kinks.
    Dent(Arc<Kind>, usize, usize),
    /// All of a kind, or the letters named.
    Fix(Arc<Kind>, Option<Vec<usize>>),
    /// Every fault the list shows that can be repaired without changing how a letter looks, as it was tried; the details
    /// stay.
    FixAll(Tried),
    Ignore(Arc<Kind>, Option<usize>),
    Unignore(Arc<Kind>, Option<usize>),
    /// These glyphs, in Glyphs, under this title.
    Grid(String, Vec<Arc<str>>),
    /// Selects a kind, or no longer.
    Select(KindKey),
    /// What stops the files, in Release.
    Stops,
}

/// The checks of one place.
#[derive(Default)]
pub struct Checks {
    whole: Checked<At, Answer>,
    /// The held letter of a large font, while the list is about it alone.
    held: Checked<(At, Arc<str>), Answer>,
    files: Checked<At, Answer>,
    /// How many faults the held letter has, while the font was not looked at as it is now.
    dot: Checked<(At, Arc<str>), Result<usize, String>>,
    said: Option<Said>,
    /// What Fix All does with what is known of the font and its files, or with one letter.
    tried: Checked<TryKey, Result<Tried, String>>,
    /// What the buttons of the single kinds in the list do.
    alone: Checked<ListKey, Result<Vec<Alone>, String>>,
    /// The font whose files somebody asked to be checked.
    asked: Option<At>,
    /// The large font somebody asked to be checked.
    agreed: Option<At>,
    /// The repairs that had ended without a change when the list last looked ([`repairs::Repairs::vain`]).
    vain: u64,
    shows: Shows,
    /// Somebody asked for the font or its files ([`Checks::turn_to`]) since the list showed last.
    led: bool,
    ignored: bool,
    list: Option<(ListKey, Rc<List>)>,
    /// The sets of checks to choose from, of the font as it was then.
    profiles: Option<(At, Profiles)>,
    /// The kind that is selected and shows its glyphs.
    selected: Option<KindKey>,
    waits: Vec<Wait>,
    /// What is known of the repair a macro takes down, and its calls, but for those a trial told of already.
    asks: Option<(Digest, Vec<Value>)>,
    wanted: Option<Wanted>,
    /// The pass the list showed in last.
    shown: Option<u64>,
    /// The words of the window, for what is said after a repair.
    words: Option<Arc<ChecksWords>>,
    plain: Option<Arc<PlainWords>>,
}

fn now(cx: &PlaceCx<'_>) -> At {
    let doc = &cx.view.doc;
    (doc.id, doc.revision, doc.includes)
}

/// The answer about the font `id`, which may be of an earlier revision.
fn known(of: &Checked<At, Answer>, id: u64) -> Option<(&At, &Found)> {
    of.known().filter(|(at, _)| at.0 == id).and_then(|(at, found)| Some((at, found.as_ref().ok()?)))
}

impl Checks {
    /// Has the whole font looked at again when it changed. `files`: also what would be written.
    pub fn keep(&mut self, ctx: &Context, cx: &mut PlaceCx<'_>, files: bool) {
        let at = now(cx);
        let large = found::large(&cx.view.doc.font);
        let goes = !large || self.agreed == Some(at);
        let files = files && goes;
        self.outdate(at, files);
        if cx.changing() {
            return;
        }
        if goes {
            let memory = known(&self.whole, at.0).and_then(|(_, found)| found.memory.clone());
            self.whole.keep(cx, ctx, &at, "checks", move |session: &mut Session, desk: &Desk| found::look(session, desk, &Scope::Source, memory));
        }
        if large && self.here() && !self.whole.fresh(&at) {
            self.look_at_held(ctx, cx);
        }
        if files {
            self.asked = Some(at);
        }
        self.asked = self.asked.filter(|asked| asked.0 == at.0);
        // One after the other in a large font: each takes much memory.
        if let Some(asked) = self.asked.filter(|_| goes && (!large || self.whole.fresh(&at))) {
            self.files
                .keep(cx, ctx, &asked, "checks of the files", |session: &mut Session, desk: &Desk| found::look(session, desk, &Scope::Files, None));
        }
        if let Some((of, whole)) = known(&self.whole, at.0) {
            let files = known(&self.files, at.0).filter(|(files, _)| *files == of).map(|(_, found)| found);
            let kinds = whole.kinds.iter().chain(files.into_iter().flat_map(|files| &files.kinds));
            cx.noted().keep(*of, files.is_some(), kinds);
        }
        self.attempt(ctx, cx, at);
        let (fresh, time) = (!goes || self.whole.fresh(&at), cx.now());
        let fixing = cx.repairs().busy(at.0);
        // What was to be repaired and was not has its colour back.
        if std::mem::replace(&mut self.vain, cx.repairs().vain()) != cx.repairs().vain() {
            self.waits.clear();
        }
        self.waits.retain(|wait| !fresh || fixing || time - wait.since < PALE);
        if fresh && !self.waits.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(PALE));
        }
    }

    /// What the dot at the icon of the panel says: how many faults the held letter has. `None`, and no dot, without one; what
    /// makes no file wrong is none. Called in every pass that shows the icon. The look at the whole font counts while it is of
    /// the font as it is now. Else the letter is looked at alone, away from the window, once the font stood still. Another
    /// letter or a change ends that look, and while something is dragged none begins and the dot stays.
    pub fn dot(&mut self, words: &ChecksWords, ctx: &Context, cx: &mut PlaceCx<'_>) -> Option<String> {
        let at = now(cx);
        let glyph = Arc::clone(&cx.glyph);
        let (key, changing) = ((at, Arc::clone(&glyph)), cx.changing());
        self.dot.halt(|of| changing || *of != key);
        if let Some((_, whole)) = known(&self.whole, at.0).filter(|(of, _)| **of == at) {
            let files = known(&self.files, at.0).filter(|(of, _)| **of == at).map(|(_, found)| found);
            let same = |said: &Said| said.font == at && said.files == files.is_some() && said.glyph == glyph;
            if !self.said.as_ref().is_some_and(same) {
                let count = found::troubles(whole.kinds.iter().chain(files.iter().flat_map(|files| &files.kinds)), &glyph);
                self.said = Some(Said { font: at, files: files.is_some(), glyph: Arc::clone(&glyph), count });
            }
        } else if !changing && !self.comes(ctx, cx) && cx.view.doc.font.glyph(&glyph).is_some() {
            let name = Arc::clone(&glyph);
            self.dot.keep(cx, ctx, &key, "check for the dot", move |session: &mut Session, desk: &Desk| found::troubled(session, desk, &name));
            if let Some((_, Ok(count))) = self.dot.known().filter(|(of, _)| **of == key) {
                self.said = Some(Said { font: at, files: false, glyph: Arc::clone(&glyph), count: *count });
            }
        }
        match self.troubles(cx) {
            0 => None,
            n => Some(words.problems.text(n as u64, &cx.app.tongue.count(n))),
        }
    }

    /// How many faults the dot knows of the held letter, which may be of the font before the last change.
    fn troubles(&self, cx: &PlaceCx<'_>) -> usize {
        let said = self.said.as_ref().filter(|said| said.font.0 == cx.view.doc.id && said.glyph == cx.glyph);
        said.map_or(0, |said| said.count)
    }

    /// Whether the list shows and has the whole font looked at, so that nobody needs to look at a letter alone.
    fn comes(&self, ctx: &Context, cx: &PlaceCx<'_>) -> bool {
        let goes = !found::large(&cx.view.doc.font) || self.agreed == Some(now(cx));
        goes && self.shown.is_some_and(|shown| is_recent(ctx, shown))
    }

    /// Has the held letter looked at alone.
    fn look_at_held(&mut self, ctx: &Context, cx: &mut PlaceCx<'_>) {
        let at = now(cx);
        let scope = Scope::Letter(Arc::clone(&cx.glyph));
        let key = (at, Arc::clone(&cx.glyph));
        self.held.keep(cx, ctx, &key, "checks of a letter", move |session: &mut Session, desk: &Desk| found::look(session, desk, &scope, None));
    }

    /// Whether the list is about the held letter alone.
    fn here(&self) -> bool {
        self.shows == Shows::Glyph
    }

    /// Whether the list is about the held letter in a large font, which is then looked at alone.
    fn alone_here(&self, cx: &PlaceCx<'_>) -> bool {
        self.here() && found::large(&cx.view.doc.font)
    }

    /// Whether what the list is about was looked at as it is now, but for the files.
    fn looked(&self, cx: &PlaceCx<'_>) -> bool {
        let at = now(cx);
        self.whole.fresh(&at) || (self.alone_here(cx) && self.held.fresh(&(at, Arc::clone(&cx.glyph))))
    }

    /// What the list is made of, but for the files: the last look at the font, or that at the held letter alone.
    fn base(&self, cx: &PlaceCx<'_>) -> Option<(At, &Found)> {
        let id = cx.view.doc.id;
        if self.alone_here(cx)
            && !self.whole.fresh(&now(cx))
            && let Some(((at, name), Ok(found))) = self.held.known()
            && at.0 == id
            && *name == cx.glyph
        {
            return Some((*at, found));
        }
        known(&self.whole, id).map(|(at, found)| (*at, found))
    }

    /// Ends the work on the font as it was before `at`. Edit does not begin a look at the files again that an edit cut
    /// short: there it runs when one asks. Release, with `files`, always looks at them.
    fn outdate(&mut self, at: At, files: bool) {
        self.whole.halt(|of| *of != at);
        self.files.halt(|of| *of != at);
        self.tried.halt(|(of, _, _)| *of != at);
        self.alone.halt(|of| of.whole != Some(at));
        if !files && self.asked.is_some_and(|asked| asked != at && !self.files.fresh(&asked)) {
            self.asked = self.files.known().map(|(of, _)| *of);
        }
    }

    /// Ends all looks and trials: the place does not show any more. They begin again when it shows. A repair goes on.
    pub fn stop(&mut self) {
        self.whole.halt(|_| true);
        self.held.halt(|_| true);
        self.dot.halt(|_| true);
        self.files.halt(|_| true);
        self.tried.halt(|_| true);
        self.alone.halt(|_| true);
    }

    /// The looks that find again what the list shows. In a large font only the held letter was looked at.
    fn scopes(&self, cx: &PlaceCx<'_>) -> Vec<Scope> {
        let letter = self.here() && found::large(&cx.view.doc.font);
        let mut scopes = vec![if letter { Scope::Letter(Arc::clone(&cx.glyph)) } else { Scope::Source }];
        scopes.extend(known(&self.files, cx.view.doc.id).map(|_| Scope::Files));
        scopes
    }

    /// Tries Fix All once what there is to repair in the font `at` is known; in a large font only for the held letter.
    fn attempt(&mut self, ctx: &Context, cx: &mut PlaceCx<'_>, at: At) {
        let listed = self.shown.is_some_and(|shown| is_recent(ctx, shown));
        let large = !self.here() && found::large(&cx.view.doc.font);
        if !listed || large || !self.looked(cx) || self.asked.is_some_and(|asked| !self.files.fresh(&asked)) {
            return;
        }
        let start = match self.here().then(|| Arc::clone(&cx.glyph)) {
            Some(glyph) => Start { scopes: vec![Scope::Letter(glyph)], kinds: None, memory: None },
            None => {
                let Some((_, whole)) = known(&self.whole, at.0) else { return };
                let files = known(&self.files, at.0).filter(|(of, _)| **of == at).map(|(_, files)| files);
                let kinds = whole.kinds.iter().chain(files.iter().flat_map(|files| &files.kinds)).cloned().collect();
                let scopes = if files.is_some() { vec![Scope::Source, Scope::Files] } else { vec![Scope::Source] };
                Start { scopes, kinds: Some(kinds), memory: whole.memory.clone() }
            }
        };
        let letter = match start.scopes.first() {
            Some(Scope::Letter(glyph)) => Some(Arc::clone(glyph)),
            _ => None,
        };
        let key = (at, start.scopes.contains(&Scope::Files).then_some(at), letter);
        self.tried.keep(cx, ctx, &key, "trial of the repairs", move |session: &mut Session, desk: &Desk| found::try_all(session, desk, start));
    }

    /// Tries the buttons of the single kinds in the list `key`, once Fix All was tried.
    fn attempt_alone(&mut self, ctx: &Context, cx: &mut PlaceCx<'_>, key: &ListKey, list: &List) {
        let at = now(cx);
        let looked = self.looked(cx) && key.whole == Some(at) && self.asked.is_none_or(|asked| self.files.fresh(&asked));
        let tried = self.tried.known().is_some_and(|((of, _, _), _)| *of == at);
        if !looked || !tried || self.alone.fresh(key) || cx.changing() || cx.repairs().busy(at.0) {
            return;
        }
        let rows = list.rows.iter().filter(|row| row.fixable > 0);
        let rows: Vec<(Arc<Kind>, Vec<usize>)> = rows.map(|row| (Arc::clone(&row.kind), row.letters.clone())).collect();
        self.alone.keep(cx, ctx, key, "trial of each repair", move |session: &mut Session, desk: &Desk| found::try_alone(session, desk, &rows));
    }

    /// What the button of `kind` does by itself, and whether that is of the list as it is now. `None` while nobody knows. A
    /// button that did nothing before a change of the font stays away until it is tried again.
    fn alone(&self, kind: &Kind) -> Option<(&Alone, bool)> {
        let (key, _) = self.list.as_ref()?;
        let (of, alone) = self.alone.known()?;
        let same = of.here == key.here && of.whole.map(|at| at.0) == key.whole.map(|at| at.0);
        let of_kind = |a: &&Alone| a.kind.0 == kind.check && a.kind.1 == kind.about && a.kind.2 == kind.grade;
        let alone = alone.as_ref().ok().filter(|_| same)?.iter().find(of_kind)?;
        Some((alone, of == key))
    }

    /// How much of a row its button repairs: nothing where a trial showed that it repairs nothing.
    fn fixable(&self, row: &Row) -> usize {
        if self.alone(&row.kind).is_some_and(|(alone, _)| alone.font.is_none()) { 0 } else { row.fixable }
    }

    /// Why the button of `row` is not there, where a trial told that.
    fn unfixed<'w>(&self, row: &Row, words: &'w ChecksWords) -> Option<&'w str> {
        let (alone, _) = self.alone(&row.kind).filter(|(alone, _)| row.fixable > 0 && alone.font.is_none())?;
        Some(alone.told.nothing(words))
    }

    /// What Fix All does in what the list shows, and whether that holds for the font as it is now.
    fn tried(&self, cx: &PlaceCx<'_>) -> Option<(&Tried, bool)> {
        let at = now(cx);
        let ((of, _, letter), tried) = self.tried.known()?;
        let here = letter.is_some() == self.here() && letter.as_ref().is_none_or(|letter| *letter == cx.glyph);
        let tried = tried.as_ref().ok().filter(|tried| here && of.0 == at.0 && tried.fewer > 0)?;
        Some((tried, *of == at && self.looked(cx)))
    }

    /// Reads the sets of checks one can choose from, and the font's own, for the menu.
    fn read_profiles(&mut self, cx: &mut PlaceCx<'_>) {
        let at = now(cx);
        if self.profiles.as_ref().is_none_or(|(of, _)| *of != at) {
            let profiles = cx.query("audit.profile.list", &json!({})).map(|list| Profiles::read(&list)).unwrap_or_default();
            self.profiles = Some((at, profiles));
        }
    }

    /// The rows behind the three dots of the panel: what the card has, then the sets of checks.
    pub fn menu(&self, words: &ChecksWords) -> Vec<MenuRow> {
        let mut rows = vec![
            MenuRow::new("choose", words.edit_profile.as_str()),
            MenuRow::new("report", words.report.as_str()).off(self.report().is_none()),
            MenuRow::new("ignored", words.show_ignored.as_str()).on(self.ignored),
        ];
        let Some((_, Profiles { all, chosen })) = &self.profiles else { return rows };
        if !all.is_empty() {
            rows.push(MenuRow::Line);
        }
        let named = |id: &str| match id {
            "outlines" => words.outlines.as_str().to_string(),
            "opentype" => words.opentype.as_str().to_string(),
            "universal" => words.universal.as_str().to_string(),
            "strict" => words.strict.as_str().to_string(),
            "legibility" => words.legibility.as_str().to_string(),
            other => other.to_string(),
        };
        rows.extend(SETS.into_iter().zip(all).map(|(row, (id, label))| {
            let name = label.clone().unwrap_or_else(|| named(id));
            MenuRow::new(row, name).on(id == chosen)
        }));
        rows
    }

    /// A row of [`Checks::menu`] was picked.
    pub fn picked(&mut self, row: &str, cx: &mut PlaceCx<'_>) {
        match row {
            "choose" => cx.fire(CommandRef::new("audit.editProfile")),
            "report" => self.save_report(cx),
            "ignored" => self.ignored = !self.ignored,
            set => {
                let nth = SETS.iter().position(|id| *id == set);
                let profile = nth.zip(self.profiles.as_ref()).and_then(|(nth, (_, profiles))| profiles.all.get(nth));
                if let Some((id, _)) = profile {
                    cx.run("audit.profile.setDefault", json!({ "profile": id }));
                }
            }
        }
    }

    /// The last answer of the engine about what the list is about.
    fn report(&self) -> Option<&Arc<Value>> {
        let of = if self.shows == Shows::Files { &self.files } else { &self.whole };
        of.last().and_then(|found| found.as_ref().ok()).map(|found| &found.report)
    }

    /// Asks where the report goes, and writes it there as what the name ends in.
    fn save_report(&self, cx: &mut PlaceCx<'_>) {
        let (Some(report), Some(words)) = (self.report().map(Arc::clone), &self.words) else { return };
        let english = ChecksWords::english();
        let title = words.report.as_str().trim_end_matches('…');
        let mut request = PickRequest::save("report").title(title);
        for endings in REPORTS {
            let name = endings.first().map(|ending| ending.to_ascii_uppercase()).unwrap_or_default();
            request = request.filter(name, endings);
        }
        let request = request.file_name(format!("{}.html", english.title.as_str())).suggested_extension("html");
        cx.pick(request, english.no_window.as_str(), move |path| {
            Some(Msg::run("audit.export", json!({ "path": path.to_string_lossy(), "results": &*report })))
        });
    }

    /// The list is about the font or its files from now on, when `what` is `font` or `files`.
    pub fn turn_to(&mut self, what: &str, cx: &PlaceCx<'_>) {
        self.led = true;
        match what {
            "font" => self.shows = Shows::Font,
            "files" => (self.shows, self.asked) = (Shows::Files, Some(now(cx))),
            _ => {}
        }
    }

    /// How the font as it is now stands, and its files. Known only when nothing is left to look at, so that a number stays.
    pub fn state(&self, cx: &PlaceCx<'_>) -> State {
        let at = now(cx);
        if !self.whole.fresh(&at) || !self.files.fresh(&at) {
            let waits = found::large(&cx.view.doc.font) && self.agreed != Some(at);
            return if waits { State::Waiting } else { State::Looking };
        }
        match (known(&self.whole, at.0), known(&self.files, at.0)) {
            (Some((_, whole)), Some((_, files))) => match (found::errors(&whole.kinds), found::errors(&files.kinds)) {
                (0, 0) if !files.unmade.is_empty() => State::Failed,
                _ => State::Known,
            },
            _ => State::Failed,
        }
    }

    /// How many faults there are in the font and in its files, as the list counts them, without those `apart` is true of: it
    /// gets the check and, for a fault in a letter, the letter. `None` while either was not looked at.
    pub fn faults_but(&self, cx: &PlaceCx<'_>, apart: impl Fn(&str, Option<&str>) -> bool) -> Option<(usize, usize)> {
        let id = cx.view.doc.id;
        let (_, whole) = known(&self.whole, id)?;
        let (_, files) = known(&self.files, id)?;
        Some((found::faults_but(&whole.kinds, &apart), found::faults_but(&files.kinds, &apart)))
    }

    /// The letters without a drawing.
    fn empty(&self, cx: &PlaceCx<'_>) -> Arc<[Arc<str>]> {
        self.base(cx).map(|(_, found)| Arc::clone(&found.empty)).unwrap_or_default()
    }

    /// Why some files could not be checked, as far as they were asked for.
    fn unmade(&self, cx: &PlaceCx<'_>) -> &[String] {
        known(&self.files, cx.view.doc.id).map(|(_, found)| found.unmade.as_slice()).unwrap_or_default()
    }

    /// The list as it shows, made once for each answer and choice.
    fn list(&mut self, cx: &PlaceCx<'_>) -> (ListKey, Rc<List>) {
        let id = cx.view.doc.id;
        let (whole, files) = (self.base(cx), known(&self.files, id).map(|(at, found)| (*at, found)));
        let key = ListKey {
            whole: whole.map(|(at, _)| at),
            files: files.map(|(at, _)| at),
            shows: self.shows,
            here: self.here().then(|| Arc::clone(&cx.glyph)),
            ignored: self.ignored,
        };
        if let Some((of, list)) = &self.list
            && *of == key
        {
            return (key, Rc::clone(list));
        }
        let shown = [whole.filter(|_| self.shows != Shows::Files), files.filter(|_| self.shows != Shows::Font)];
        let kinds = shown.into_iter().flatten().flat_map(|(_, found)| &found.kinds);
        let list = Rc::new(List::of(kinds, &key));
        self.list = Some((key.clone(), Rc::clone(&list)));
        (key, list)
    }

    fn waits(&self, kind: &Kind, name: Option<&Arc<str>>) -> bool {
        let of = |wait: &Wait| wait.about == kind.about && wait.check == kind.check;
        self.waits.iter().any(|wait| of(wait) && (wait.name.is_none() || wait.name.as_ref() == name))
    }

    fn wait(&mut self, kind: &Kind, name: Option<Arc<str>>, cx: &PlaceCx<'_>) {
        self.waits.push(Wait { check: kind.check.clone(), about: kind.about, name, since: cx.now() });
    }

    /// Runs `command` for each of `entries`, as one undo step.
    fn each(&self, cx: &mut PlaceCx<'_>, command: &str, mut entries: Vec<Value>, label: impl Fn(&ChecksWords) -> &str) {
        if entries.len() > 1 {
            let english = ChecksWords::english();
            let label = label(&english);
            let steps: Vec<Value> = entries.into_iter().take(MAX_ENTRIES).map(|entry| json!({ "command": command, "params": entry })).collect();
            cx.run("command.batch", json!({ "label": label, "steps": steps }));
        } else if let Some(entry) = entries.pop() {
            cx.run(command, entry);
        }
    }

    fn act(&mut self, act: Act, cx: &mut PlaceCx<'_>) {
        match act {
            Act::Go(kind, letter) => self.go(&kind, letter, cx),
            Act::Dent(kind, letter, nth) => self.go_between(&kind, letter, nth, cx),
            Act::Fix(kind, letters) => {
                let (params, names) = found::fix(&kind, letters.as_deref());
                let told = found::before(&kind, letters.as_deref());
                if names.is_empty() {
                    self.wait(&kind, None, cx);
                }
                for name in names {
                    self.wait(&kind, Some(name), cx);
                }
                if recorded(cx) {
                    self.asks = Some((told, vec![params.clone()]));
                    cx.ask(FIXED, "audit.fix", params);
                } else {
                    let label = ChecksWords::english().fix.as_str().to_string();
                    // The trial made the same font already.
                    let made = self.alone(&kind).filter(|(alone, fresh)| *fresh && alone.call == params).map(|(alone, _)| alone);
                    let ready = made.and_then(|alone| Some(Ready { at: cx.view.doc.revision, font: alone.font.clone()?, told: alone.told.clone() }));
                    let anew = Anew::One(Chosen::of(&kind, letters.as_deref(), self.scopes(cx)));
                    cx.repair(Pressed { label, calls: vec![params], anew, told, ready });
                }
            }
            Act::FixAll(tried) => {
                let label = ChecksWords::english().fix_all.as_str().to_string();
                if !recorded(cx) {
                    // The button can be pressed only while the trial is of the font as it is.
                    let Tried { calls, scopes, font, told, .. } = tried;
                    let ready = font.map(|font| Ready { at: cx.view.doc.revision, font, told });
                    cx.repair(Pressed { label, calls, anew: Anew::All(scopes), told: Digest::default(), ready });
                    return;
                }
                self.asks = Some((tried.told, Vec::new()));
                let steps: Vec<Value> = tried.calls.iter().map(|call| json!({ "command": "audit.fix", "params": call })).collect();
                cx.ask(FIXED, "command.batch", json!({ "label": label, "steps": steps }));
            }
            Act::Ignore(kind, letter) => {
                let name = letter.and_then(|i| kind.letters.get(i)).map(|letter| Arc::clone(&letter.name));
                // The checks behind a cause find letters with other causes as well: only its own are ignored.
                let whole = name.is_none() && blending::by_cause(&kind.check);
                let names: Vec<Option<&Arc<str>>> =
                    if whole { kind.letters.iter().map(|letter| Some(&letter.name)).collect() } else { vec![name.as_ref()] };
                let entries = names.into_iter().flat_map(|name| kind.checks().into_iter().map(move |check| entry(check, name.map(|n| &**n))));
                let entries: Vec<Value> = entries.collect();
                self.wait(&kind, name, cx);
                self.each(cx, "audit.ignoreIssue", entries, |words| words.ignore.as_str());
            }
            // A row of the whole font takes back all of its check.
            Act::Unignore(kind, None) if !blending::by_cause(&kind.check) => {
                cx.run("audit.unignoreIssue", entry(&kind.check, None));
            }
            // The row of a letter, or of a cause, takes back what is its own and leaves what other letters have.
            Act::Unignore(kind, letter) => {
                let name = letter.and_then(|i| kind.letters.get(i)).map(|letter| &*letter.name);
                let ours = |glyph: &str| name.map_or_else(|| kind.letters.iter().any(|l| *l.name == *glyph), |name| name == glyph);
                let listed = cx.query("audit.listIgnored", &json!({})).unwrap_or_default();
                let text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
                let entries = listed.get("entries").and_then(Value::as_array).into_iter().flatten();
                let mut all: BTreeSet<(String, String)> = entries.map(|e| (text(e, "check"), text(e, "glyph"))).collect();
                all.retain(|(check, _)| kind.checks().contains(&check.as_str()));
                // Without an entry of its own a letter is ignored with all that a check finds.
                let own = all.iter().any(|(_, glyph)| !glyph.is_empty() && ours(glyph));
                all.retain(|(_, glyph)| if own { !glyph.is_empty() && ours(glyph) } else { glyph.is_empty() });
                let one = |(check, glyph): &(String, String)| match glyph.as_str() {
                    "" => json!({ "check": check, "fontWide": true }),
                    glyph => entry(check, Some(glyph)),
                };
                let entries = all.iter().map(one).collect();
                self.each(cx, "audit.unignoreIssue", entries, |words| words.unignore.as_str());
            }
            Act::Show(shows) => {
                self.shows = shows;
                if shows == Shows::Files {
                    self.asked = Some(now(cx));
                }
            }
            Act::Grid(title, names) => in_grid(&title, &names, (None, None), cx),
            Act::Stops => cx.go("release", json!({ "page": "files" })),
            Act::Select(key) => self.selected = if self.selected.as_ref() == Some(&key) { None } else { Some(key) },
        }
    }

    /// Looks at everything again, also at a large font and at the files where they show or were asked for.
    fn again(&mut self, cx: &PlaceCx<'_>) {
        let at = now(cx);
        self.agreed = Some(at);
        self.held = Checked::default();
        if self.whole.fresh(&at) {
            self.whole = Checked::default();
        }
        if self.shows == Shows::Files || self.asked.is_some() {
            self.asked = Some(at);
            if self.files.fresh(&at) {
                self.files = Checked::default();
            }
        }
    }

    /// Goes to the place that repairs a fault, with its letter held at the weight it was found in.
    fn go(&mut self, kind: &Kind, letter: Option<usize>, cx: &mut PlaceCx<'_>) {
        let letter = letter.and_then(|i| kind.letters.get(i));
        let there = |name: &str| cx.view.doc.font.glyph(name).is_some();
        let name = letter.map(|letter| Arc::clone(&letter.name)).filter(|name| there(name));
        let master = letter.and_then(|letter| letter.master.clone());
        let stand = master.as_ref().and_then(|id| Stand::at_master(&cx.view.doc.font, id));
        // A screen that has letters shows this one.
        let with_name = |mut at: Value| {
            if let Some(name) = &name {
                put(&mut at, "glyph", &**name);
            }
            at
        };
        match (kind.repair, &name) {
            (Repair::Drawing, Some(name)) => {
                self.want(name, letter, master, cx);
                cx.go_at("edit", stand, json!({ "tool": "select", "glyph": &**name }));
            }
            (Repair::Spacing, Some(name)) => cx.go_at("edit", stand, json!({ "tool": "space", "glyph": &**name })),
            (Repair::Kerning, _) => {
                let pair = letter.and_then(|letter| Some([&*letter.name, &**letter.second.as_ref()?]));
                cx.go_at("edit", stand, pair.map_or_else(|| json!({ "tool": "kern" }), |pair| json!({ "tool": "kern", "pair": pair })));
            }
            (repair, name) => {
                match repair {
                    Repair::Marks => cx.go_at("marks", stand, with_name(if name.is_some() { json!({ "page": "one" }) } else { json!({}) })),
                    Repair::Features => {
                        let spot = letter.map_or(&kind.spot, |letter| &letter.spot);
                        let code = Arc::clone(&cx.view.doc.font.features);
                        cx.go_at("features", stand, with_name(json!({})));
                        // Its bytes are of the code that was looked at; in any other they are other text.
                        let same = self.whole.fresh(&now(cx));
                        if let Some((entry, bytes)) = spot.as_ref().and_then(|spot| spot.now(&code)) {
                            show_code(cx.old_window(), entry, bytes.filter(|_| same));
                        }
                    }
                    Repair::Weights => cx.go_at("weights", stand, with_name(json!({ "view": if name.is_some() { "letter" } else { "styles" } }))),
                    Repair::Letters if name.is_some() => {
                        let names: Vec<Arc<str>> =
                            kind.letters.iter().filter(|letter| !letter.ignored).map(|letter| Arc::clone(&letter.name)).collect();
                        in_grid(&Self::english(kind), &names, (name.as_ref(), stand), cx);
                    }
                    Repair::Letters => cx.go_at("glyphs", stand, json!({})),
                    _ if LINES.contains(&kind.check.as_str()) => cx.fire(CommandRef::with_params("font.info", json!({ "page": "lines" }))),
                    _ => {
                        // Font Info opens over Edit, which goes on showing the letter.
                        if let Some(name) = name {
                            cx.hold(name);
                        }
                        let field = kind.field.as_deref().unwrap_or_default();
                        cx.fire(CommandRef::with_params("font.info", json!({ "tab": font_info_tab(field), "field": field })));
                    }
                }
            }
        }
    }

    /// Goes to Masters, at the place between two drawings where a node makes a corner, with a ring around it.
    fn go_between(&mut self, kind: &Kind, letter: usize, nth: usize, cx: &mut PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        let there = kind.letters.get(letter).and_then(|letter| {
            let (glyph, dent) = (font.glyph(&letter.name)?, letter.dents.get(nth)?);
            Some((&letter.name, dent.place(&font, glyph)?, dent.at(glyph)))
        });
        let Some((name, place, at)) = there else { return self.go(kind, Some(letter), cx) };
        let stand = Stand::new(place.clone(), None);
        cx.go_at("weights", Some(stand), json!({ "view": "letter", "glyph": &**name, "node": { "location": place, "at": at } }));
    }

    /// What a kind is called: in our words where there are some, else as the engine calls it, in the language of `t`.
    fn label<'k>(&'k self, kind: &'k Kind, t: &'k Tongue) -> Cow<'k, str> {
        self.plain.as_ref().and_then(|plain| plain.of(kind)).map_or_else(|| t.name(&kind.label), Cow::Borrowed)
    }

    /// [`Checks::label`] in English, for the grid, which keeps the title it is given.
    fn english(kind: &Kind) -> String {
        PlainWords::english().of(kind).unwrap_or(&kind.label).to_string()
    }

    /// Remembers the points of a fault, when they are still those of the drawing that will show.
    fn want(&mut self, name: &Arc<str>, letter: Option<&found::Letter>, master: Option<String>, cx: &PlaceCx<'_>) {
        let font = now(cx);
        self.wanted = None;
        let (Some(letter), Some(master)) = (letter, master) else { return };
        let Some(layer) = letter.layer.clone().filter(|_| !letter.points.is_empty() && self.whole.fresh(&font)) else { return };
        let glyph = cx.view.doc.font.glyph(name);
        if glyph.is_some_and(|glyph| glyph.layers.iter().any(|l| l.id == layer && l.is_master_layer() && l.master == master)) {
            self.wanted = Some(Wanted { font, glyph: Arc::clone(name), master, layer, points: letter.points.clone(), passes: 0, there: 0 });
        }
    }

    /// Selects the points of the fault one went to, once its letter is open for drawing (`draws`). Called in every pass.
    pub fn arrive(&mut self, ctx: &Context, draws: bool, cx: &mut PlaceCx<'_>) {
        let Some(mut wanted) = self.wanted.take() else { return };
        if wanted.font != now(cx) || wanted.passes > PATIENCE {
            return;
        }
        let drawn = cx.view.weight().and_then(|weight| weight.drawn.as_ref());
        let there = draws && cx.glyph == wanted.glyph && drawn == Some(&wanted.master);
        wanted.passes += 1;
        wanted.there += u8::from(there);
        if wanted.there < SETTLED {
            self.wanted = Some(wanted);
            ctx.request_repaint();
            return;
        }
        cx.run("selection.set", json!({ "glyph": &*wanted.glyph, "layer": wanted.layer, "points": wanted.points, "shapes": [] }));
    }

    /// The answer to [`FIXED`]. A refusal shows by itself.
    pub fn answer(&mut self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        let (mut told, calls) = self.asks.take().unwrap_or_default();
        for (call, reply) in calls.iter().zip(out) {
            told.add(call, reply);
        }
        if out.is_err() || !told.changed() {
            self.waits.clear();
        }
        if let (Ok(_), Some(words), Some(plain)) = (out, &self.words, &self.plain) {
            cx.say(told.text(words, plain, &cx.app.tongue));
        }
    }
}

/// Shows `names` in Glyphs, under `title`, which is English, with `lead` chosen, at `stand` on the axes.
fn in_grid(title: &str, names: &[Arc<str>], (lead, stand): (Option<&Arc<str>>, Option<Stand>), cx: &mut PlaceCx<'_>) {
    let names: Vec<&str> = names.iter().map(|name| &**name).collect();
    let mut at = json!({ "show": { "title": title, "names": names } });
    if let Some(lead) = lead {
        put(&mut at, "glyph", &**lead);
    }
    cx.go_at("glyphs", stand, at);
}

/// What `audit.ignoreIssue` and `audit.unignoreIssue` take: a check, in one glyph or in all.
fn entry(check: &str, glyph: Option<&str>) -> Value {
    match glyph {
        Some(glyph) => json!({ "check": check, "glyph": glyph }),
        None => json!({ "check": check }),
    }
}

/// Whether a macro is being recorded, which takes commands.
fn recorded(cx: &mut PlaceCx<'_>) -> bool {
    cx.old_window().session.extensions().recording.is_some()
}

/// The colour of a sign for something as bad as this.
fn tint(look: &Look, worst: Severity) -> egui::Color32 {
    match worst {
        Severity::Fail => look.bad,
        Severity::Warn => look.warn,
        Severity::Info => look.quiet,
    }
}

#[cfg(test)]
mod tests;
