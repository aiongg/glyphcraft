//! What differs between the open font and another one: itself as it was last saved, a version a save kept, or the font of
//! another file. What one chooses is taken over from there with the command `document.takeFrom`; the other font is only
//! read. The panel Compare (`edit::panels::compare`) shows it.
//!
//! | Module | Holds |
//! |---|---|
//! | [`found`] | what differs, over all glyphs, pairs, names and rules |
//! | [`other`] | the other font: reading it, and its glyphs |
//! | [`kerning`] | what the sides of a pair show by, and their values |
//! | [`rows`] | what the row of a change says and draws |

pub mod found;
pub mod kerning;
pub mod other;
pub mod rows;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use craft::host::PickRequest;
use craft::i18n::{DateFormat, DateStyle, DateTime, TimeZone};
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::Session;
use glyphcraft_engine::file_access::{self, Scope};
use glyphcraft_engine::other_font::{Matched, Parts, Plan};
use glyphcraft_model::Font;
use glyphcraft_spacing::kerning::Side;
use serde_json::{Map, Value, json};

use self::found::{Dir, Found, Letter, Pair};
use self::other::{Compared, Other, With};
use super::PlaceCx;
use super::release::work::{Desk, Running};
use crate::app::tongue::host_of;

craft::ui::words! {
    /// The words of the panel Compare.
    pub struct CompareWords {
        // The two fonts.
        font: "glyphcraftCompare.font" = "Font";
        with: "glyphcraftCompare.with" = "With";
        saved: template "glyphcraftCompare.saved" = "Saved {when}";
        last_saved: "glyphcraftCompare.lastSaved" = "Saved";
        /// The font as it began, while it has no file.
        as_opened: "glyphcraftCompare.asOpened" = "As Opened";
        open_font: "glyphcraftCompare.openFont" = "Open Font…";
        choose_title: "glyphcraftCompare.chooseTitle" = "Open Font";
        fonts: "glyphcraftCompare.fonts" = "Fonts";
        no_window: "glyphcraftCompare.noWindow" = "No file window available";
        // Comparing.
        comparing: template "glyphcraftCompare.comparing" = "Comparing: {n} %";
        stop: "glyphcraftCompare.stop" = "Stop";
        stopped: "glyphcraftCompare.stopped" = "Stopped";
        failed: "glyphcraftCompare.failed" = "Font not readable";
        again: "glyphcraftCompare.again" = "Compare Again";
        scaled: template "glyphcraftCompare.scaled" = "Scaled from {n} units per em";
        no_master: template "glyphcraftCompare.noMaster" = "No matching master: {master}";
        // What differs.
        changes: "glyphcraftCompare.changes" = "Changes";
        same: "glyphcraftCompare.same" = "No Changes";
        outline: "glyphcraftCompare.outline" = "Outline";
        height: "glyphcraftCompare.height" = "Height";
        spacing: "glyphcraftCompare.spacing" = "Spacing";
        components: "glyphcraftCompare.components" = "Components";
        anchors: "glyphcraftCompare.anchors" = "Anchors";
        codes: "glyphcraftCompare.codes" = "Name / Unicode";
        new: "glyphcraftCompare.new" = "New";
        /// Of a glyph only the other font has.
        missing: "glyphcraftCompare.missing" = "Missing";
        kerning: "glyphcraftCompare.kerning" = "Kerning";
        group_of: template "glyphcraftCompare.groupOf" = "{glyph} +{n}";
        empty_group: template "glyphcraftCompare.emptyGroup" = "Group {name}";
        names: "glyphcraftCompare.names" = "Names";
        heights: "glyphcraftCompare.heights" = "Heights";
        masters: "glyphcraftCompare.masters" = "Masters";
        styles: "glyphcraftCompare.styles" = "Instances";
        /// Before the name of a style that differs.
        style: "glyphcraftCompare.style" = "Instance";
        /// A style, and what became of it.
        style_is: template "glyphcraftCompare.styleIs" = "{style}: {value}";
        exported: "glyphcraftCompare.exported" = "exported";
        not_exported: "glyphcraftCompare.notExported" = "not exported";
        /// A height, and the master it belongs to.
        height_at: template "glyphcraftCompare.heightAt" = "{height}, {master}";
        features: "glyphcraftCompare.features" = "Features";
        classes: "glyphcraftCompare.classes" = "Classes";
        code: "glyphcraftCompare.code" = "Prefix";
        // Taking them over.
        use_other: "glyphcraftCompare.useOther" = "Use Other Version";
        use_other_at: template "glyphcraftCompare.useOtherAt" = "Use Other Version in {master}";
        along: template "glyphcraftCompare.along" = "With components: {names}";
        follow: template "glyphcraftCompare.follow" = "Dependent glyphs: {n}";
        regrouped: template "glyphcraftCompare.regrouped" = "Back in group: {names}";
        changed: template "glyphcraftCompare.changed" = "Glyphs changed: {n}";
        pairs_changed: template "glyphcraftCompare.pairsChanged" = "Pairs changed: {n}";
        locked: template "glyphcraftCompare.locked" = "Locked: {n}";
        // The menus.
        overlay: "glyphcraftCompare.overlay" = "Overlay Glyphs";
        alone: "glyphcraftCompare.alone" = "Show Other Version Only";
        select_all: "glyphcraftCompare.selectAll" = "Select All";
        select_same: "glyphcraftCompare.selectSame" = "Select Same Change";
        open_glyph: "glyphcraftCompare.openGlyph" = "Open Glyph";
        open_pair: "glyphcraftCompare.openPair" = "Open in Kerning";
        open_info: "glyphcraftCompare.openInfo" = "Open Font Info";
        open_masters: "glyphcraftCompare.openMasters" = "Open Masters";
        open_features: "glyphcraftCompare.openFeatures" = "Open Features";
        revert: template "glyphcraftCompare.revert" = "Revert Font: {version}";
        keep: "glyphcraftCompare.keep" = "Keep Earlier Versions";
        compare_masters: "glyphcraftCompare.compareMasters" = "Compare Masters…";
    }
}

/// How long the font stands still before it is compared again, in seconds.
const PAUSE: f64 = 0.4;
/// Most files remembered, and the longest path of one.
pub(in crate::places) const FILES: usize = 6;
const PATH: usize = 4_096;
/// Whether files can be opened by their path and versions are kept.
pub const DISK: bool = cfg!(not(target_arch = "wasm32"));
/// The setting that keeps the font before each save.
pub const VERSIONS: &str = "user.useVersions";
/// The answer of the engine to what was taken over ([`Compare::landed`]).
pub const TAG: &str = "compare.take";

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

/// A pair by its direction and sides.
type PairKey = (Dir, String, String);

fn key_of(pair: &Pair) -> PairKey {
    (pair.dir, pair.first.clone(), pair.second.clone())
}

/// A change of the list, by what it is about: the same one in the next answer is equal to it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Glyph {
        /// Its name in the font; for one the font lacks, the name there.
        name: Arc<str>,
        here: bool,
        /// Its name in the other font, which has it.
        there: Option<Arc<str>>,
        locked: bool,
    },
    Pair {
        key: PairKey,
        /// The font lacks one of its glyphs: it cannot be taken without that glyph.
        lacks: bool,
    },
    /// A name, a height, a style or a rule, by its place in [`Found::facts`].
    Fact(usize),
}

impl Item {
    /// Whether the other font's version of it can be taken over.
    pub fn takes(&self) -> bool {
        match self {
            Item::Glyph { there, locked, .. } => there.is_some() && !locked,
            Item::Pair { lacks, .. } => !lacks,
            Item::Fact(_) => false,
        }
    }
}

/// What came of comparing.
pub struct Answer {
    of: Question,
    /// Differs for every answer there was.
    serial: u64,
    /// Its glyphs stand in the order of the list.
    found: Found,
    other: Other,
    /// The list: the glyphs, then the pairs, then the facts of [`Answer::found`], each in the order it has there.
    pub items: Rc<Vec<Item>>,
    /// The glyphs of the font that differ, by their places in the list.
    here: HashMap<Arc<str>, usize>,
}

impl Answer {
    fn new(of: Question, serial: u64, found: Found, other: Other) -> Answer {
        let locked = |name: &str| of.font.glyph(name).is_some_and(|glyph| glyph.info.locked);
        let glyph = |l: &Letter| {
            let locked = l.here && locked(&l.name);
            Item::Glyph { name: Arc::clone(&l.name), here: l.here, there: l.there.clone(), locked }
        };
        let glyphs = found.letters.iter().map(glyph);
        let pairs = found.pairs.iter().map(|pair| Item::Pair { key: key_of(pair), lacks: pair.lacks });
        let items = Rc::new(glyphs.chain(pairs).chain((0..found.facts.len()).map(Item::Fact)).collect::<Vec<_>>());
        let here = found.letters.iter().enumerate().filter(|(_, l)| l.here).map(|(nth, l)| (Arc::clone(&l.name), nth)).collect();
        Answer { of, serial, found, other, items, here }
    }

    /// The change of the glyph `name` of the font.
    pub fn item_of(&self, name: &str) -> Option<&Item> {
        self.items.get(*self.here.get(name)?)
    }

    fn letter(&self, nth: usize) -> Option<&Letter> {
        self.found.letters.get(nth)
    }

    fn pair(&self, nth: usize) -> Option<&Pair> {
        self.found.pairs.get(nth.checked_sub(self.found.letters.len())?)
    }

    fn fact(&self, nth: usize) -> Option<&found::Fact> {
        self.found.facts.get(nth.checked_sub(self.found.letters.len() + self.found.pairs.len())?)
    }

    /// Whether the change at `nth` can be taken at the drawing `master` alone: it differs there, and elsewhere.
    pub fn takes_at(&self, nth: usize, master: &str) -> bool {
        if !self.items.get(nth).is_some_and(Item::takes) {
            return false;
        }
        match (self.letter(nth), self.pair(nth)) {
            (Some(l), _) => l.here && l.masters.len() > 1 && l.masters.iter().any(|id| id == master),
            (_, Some(pair)) => pair.values.len() > 1 && pair.values.iter().any(|v| v.master == master),
            _ => false,
        }
    }

    /// The changes of the list that are of the same kind as the one at `nth`.
    pub fn like(&self, nth: usize) -> Vec<Item> {
        let kind = |nth: usize| (self.letter(nth).map(|l| l.kind), self.fact(nth).map(|f| f.about));
        let one = kind(nth);
        self.items.iter().enumerate().filter(|(nth, _)| kind(*nth) == one).map(|(_, item)| item.clone()).collect()
    }

    /// What the glyph `name` of the font is called in the other one. `None` for one that is not there, and, unless `all`
    /// are asked for, for one that does not differ.
    pub fn there<'a>(&'a self, name: &'a str, all: bool) -> Option<&'a str> {
        match self.here.get(name) {
            Some(nth) => self.letter(*nth)?.there.as_deref(),
            None => all.then_some(name),
        }
    }

    pub fn other(&self) -> &Other {
        &self.other
    }

    /// The drawings both fonts have: the id here, the id there.
    pub fn masters(&self) -> &[(String, String)] {
        &self.found.masters
    }

    /// What the font calls the glyph the other one calls `there`.
    fn name_here(&self, there: &str) -> String {
        let letter = self.found.letters.iter().find(|l| l.here && l.there.as_deref() == Some(there));
        letter.map_or(there, |l| &*l.name).to_string()
    }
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

/// When the file at `path` was written, in seconds since 1970.
fn written_at(path: &Path) -> Option<u64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    at.duration_since(UNIX_EPOCH).ok().map(|since| since.as_secs())
}

/// The versions kept of the font's file.
struct Kept {
    doc: u64,
    saved: Arc<Font>,
    /// The newest first.
    list: Vec<With>,
    /// The font has a file.
    filed: bool,
    /// When that file was written.
    at: Option<u64>,
}

/// What the person asked to take over, one undo step. It waits until the comparison is about the font as it is.
struct Wish {
    /// Glyphs by their names in the other font.
    glyphs: Vec<Arc<str>>,
    pairs: Vec<PairKey>,
    /// At this drawing alone.
    only: Option<String>,
}

/// The comparison of one instance of Edit.
pub struct Compare {
    doc: Option<u64>,
    /// What the font is compared with; `None` until one chose or it was first compared.
    with: Option<With>,
    /// The scope of whoever chose it.
    scope: Scope,
    turn: u32,
    /// The files compared with lately, the last one first.
    files: Vec<PathBuf>,
    kept: Option<Kept>,
    job: Option<Job>,
    answer: Option<Answer>,
    failed: Option<(Question, String)>,
    serial: u64,
    /// The font that stands still, and since when.
    still: Option<(Arc<Font>, f64)>,
    /// The next comparison need not wait for the font to stand still.
    hurry: bool,
    wishes: Vec<Wish>,
    /// What the command answered, until it is said.
    came: Option<Value>,
    /// What comes along with a glyph, by the answer and its name there.
    planned: Option<(u64, Arc<str>, Rc<Plan>)>,
    sides: kerning::Sides,
    /// How dates are written in the language of the window; `None` in English, as the engine writes them.
    dates: Option<Arc<DateFormat>>,
}

impl Default for Compare {
    fn default() -> Self {
        Compare {
            doc: None,
            with: None,
            scope: Scope::PERSON,
            turn: 0,
            files: Vec::new(),
            kept: None,
            job: None,
            answer: None,
            failed: None,
            serial: 0,
            still: None,
            hurry: false,
            wishes: Vec::new(),
            came: None,
            planned: None,
            sides: kerning::Sides::default(),
            dates: None,
        }
    }
}

impl Compare {
    /// Compares while the panel `shows`, and takes over what was asked for also after it closed. Call it in every pass.
    pub fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, shows: bool) {
        if let Some(out) = self.came.take() {
            Compare::say(&out, &Env::of(ui).words::<CompareWords>(), cx);
        }
        if !shows && self.wishes.is_empty() {
            self.leave();
            return;
        }
        let host = host_of(ui).filter(|_| !cx.app.tongue.is_english());
        self.dates = host.and_then(|host| Some(host.i18n()?.dates()));
        self.enter(cx);
        self.keep(ui, cx);
        self.grant(ui, cx);
    }

    /// Another font shows: nothing of the last one stays.
    fn enter(&mut self, cx: &mut PlaceCx<'_>) {
        let session = &cx.old_window().session;
        let Some(doc) = session.active() else { return };
        if self.doc.replace(doc.id) != Some(doc.id) {
            self.leave();
            self.with = None;
            self.answer = None;
            self.failed = None;
            self.wishes.clear();
            self.planned = None;
            self.sides.clear();
        }
        if !self.kept.as_ref().is_some_and(|k| k.doc == doc.id && Arc::ptr_eq(&k.saved, &doc.saved)) {
            let at = doc.path.as_deref().and_then(written_at);
            self.kept = Some(Kept { doc: doc.id, saved: Arc::clone(&doc.saved), list: kept_versions(session), filed: doc.path.is_some(), at });
        }
        if self.with.is_none() {
            // A font without changes is the one that was saved; the version before it says more.
            let newest = self.kept.as_ref().and_then(|k| k.list.first()).filter(|_| !doc.modified());
            self.with = Some(newest.cloned().unwrap_or(With::Saved));
            self.scope = file_access::scope();
        }
    }

    fn leave(&mut self) {
        if let Some(job) = self.job.take() {
            job.running.desk.stop();
        }
    }

    /// Ends the comparison under way, which then says that it was stopped.
    pub fn stop(&self) {
        if let Some(job) = &self.job {
            job.running.desk.stop();
        }
    }

    /// Compares with `with` from now on; choosing the same again reads it again.
    pub fn choose(&mut self, with: With) {
        if let With::File(path) = &with {
            self.files.retain(|p| p != path);
            self.files.insert(0, path.clone());
            self.files.truncate(FILES);
        }
        if self.with.as_ref() == Some(&with) {
            self.again();
        }
        self.with = Some(with);
        self.scope = file_access::scope();
        self.wishes.clear();
    }

    /// Reads the other font again and compares anew.
    pub fn again(&mut self) {
        self.turn = self.turn.wrapping_add(1);
    }

    /// `with` is `saved` or the id of a version, `path` another font's file.
    pub fn open(&mut self, at: &Value, cx: &mut PlaceCx<'_>) {
        self.enter(cx);
        let text = |key: &str| at.get(key).and_then(Value::as_str);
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

    pub fn pick_file(&self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<CompareWords>();
        let request =
            PickRequest::open("document").title(words.choose_title.as_str()).filter(words.fonts.as_str(), crate::app::open::OPEN_EXTENSIONS);
        cx.pick_for(request, CompareWords::english().no_window.as_str(), "path", json!({}));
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
        let job = move |s: &mut Session, desk: &Desk| {
            let data = s.glyph_data().map_err(|e| e.to_string())?;
            other::work(&font, &data, &with, &saved, read, desk)
        };
        let running = self.scope.run(|| Running::start(cx, "compare fonts", job));
        self.job = running.map(|running| Job { of: now, running });
    }

    fn land(&mut self, of: Question, compared: Compared, cx: &PlaceCx<'_>) {
        let Compared { read, mut found } = compared;
        // The same font as before keeps the glyphs it made.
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
        // By what differs most, then as the fonts order them.
        let (here, there) = (Rc::clone(&cx.view.doc.order), Rc::clone(&other.doc.order));
        found.letters.sort_by_cached_key(|l| {
            let order = if l.here { &here } else { &there };
            (l.kind, order.at.get(&*l.name).copied().unwrap_or(usize::MAX))
        });
        self.serial += 1;
        self.planned = None;
        self.failed = None;
        self.sides.clear();
        self.answer = Some(Answer::new(of, self.serial, found, other));
    }

    /// Whether the answer is about the font one chose.
    fn answers(&self, answer: &Answer) -> bool {
        self.doc == Some(answer.of.doc) && self.with.as_ref() == Some(&answer.of.with) && self.turn == answer.of.turn
    }

    /// Whether the answer is about the font as it is now.
    fn fresh(&self, cx: &PlaceCx<'_>) -> bool {
        self.answer(cx).is_some_and(|a| Arc::ptr_eq(&a.of.font, &cx.view.doc.font))
    }

    /// What differs, for the font that shows and the one that was chosen. It can be about the font as it was a moment ago.
    /// `None` while there is none yet, and when comparing failed.
    pub fn answer(&self, cx: &PlaceCx<'_>) -> Option<&Answer> {
        let answer = self.answer.as_ref().filter(|a| a.of.doc == cx.view.doc.id && self.answers(a))?;
        let failed = self.job.is_none() && self.failed.is_some() && !Arc::ptr_eq(&answer.of.font, &cx.view.doc.font);
        (!failed).then_some(answer)
    }

    /// Why there is no answer; empty when it was stopped.
    pub fn why(&self) -> Option<&str> {
        self.failed.as_ref().filter(|_| self.job.is_none()).map(|(_, error)| error.as_str())
    }

    /// How far the comparison under way is, 0 to 1.
    pub fn progress(&self) -> Option<f32> {
        self.job.as_ref().map(|job| job.running.desk.progress().part())
    }

    pub fn with(&self) -> Option<&With> {
        self.with.as_ref()
    }

    /// What one can compare with: the font at another time, then the files compared with lately.
    pub fn choices(&self, words: &CompareWords) -> Vec<(With, String)> {
        let kept = self.kept.iter().flat_map(|k| &k.list).cloned();
        let all = std::iter::once(With::Saved).chain(kept).chain(self.files.iter().cloned().map(With::File));
        all.map(|with| {
            let name = self.name_of(&with, words);
            (with, name)
        })
        .collect()
    }

    fn name_of(&self, with: &With, words: &CompareWords) -> String {
        let when = |at: Option<u64>| {
            let at = i64::try_from(at?).ok()?;
            let written = crate::app::clock::local_minute_at(at)?;
            Some(self.dates.as_ref().map_or(written, |dates| dates.format(DateTime::from_unix(at, TimeZone::Local), DateStyle::DATE_TIME)))
        };
        let saved = |when: &str| words.saved.fill(&[("when", when)]);
        match with {
            With::Saved if !self.filed() => words.as_opened.as_str().to_string(),
            With::Saved => {
                let at = when(self.kept.as_ref().and_then(|k| k.at));
                at.map_or_else(|| words.last_saved.as_str().to_string(), |at| saved(&at))
            }
            With::Version { id, at, .. } => saved(&when(Some(*at)).unwrap_or_else(|| id.clone())),
            With::File(path) => path.file_name().map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy()).into_owned(),
        }
    }

    /// Whether the font has a file, whose versions can be kept.
    pub fn filed(&self) -> bool {
        self.kept.as_ref().is_some_and(|k| k.filed)
    }

    /// What comes along when the glyph the other font calls `there` is taken.
    fn plan(&mut self, there: &Arc<str>, cx: &PlaceCx<'_>) -> Option<Rc<Plan>> {
        let answer = self.answer.as_ref()?;
        if let Some((serial, of, plan)) = &self.planned
            && *serial == answer.serial
            && of == there
        {
            return Some(Rc::clone(plan));
        }
        let plan = Rc::new(Matched::of(&cx.view.doc.font, &answer.other.read.font).plan(
            cx.view.doc.data.as_deref()?,
            [&**there],
            Parts::Differing,
            None,
            answer.of.with.kin(),
        ));
        self.planned = Some((answer.serial, Arc::clone(there), Rc::clone(&plan)));
        Some(plan)
    }

    /// Asks for the other font's version of the changes `chosen`, at the drawing `only` or all of them.
    pub fn take(&mut self, chosen: impl Fn(&Item) -> bool, only: Option<String>, cx: &PlaceCx<'_>) {
        let Some(answer) = self.answer(cx) else { return };
        let mut wish = Wish { glyphs: Vec::new(), pairs: Vec::new(), only };
        for (nth, item) in answer.items.iter().enumerate().filter(|(_, item)| item.takes() && chosen(item)) {
            if wish.only.as_ref().is_some_and(|master| !answer.takes_at(nth, master)) {
                continue;
            }
            match item {
                Item::Glyph { there, .. } => wish.glyphs.extend(there.clone()),
                Item::Pair { key, .. } => wish.pairs.push(key.clone()),
                Item::Fact(_) => {}
            }
        }
        if !(wish.glyphs.is_empty() && wish.pairs.is_empty()) {
            self.wishes.push(wish);
        }
    }

    /// Takes over the next thing that was asked for, as one undo step.
    fn grant(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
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
        let Wish { mut glyphs, mut pairs, only } = self.wishes.remove(0);
        let Some(answer) = &self.answer else { return };
        // What a wish before it took over is the same by now.
        let there: HashSet<&str> = answer.found.letters.iter().filter_map(|l| l.there.as_deref()).collect();
        glyphs.retain(|name| there.contains(&**name));
        if !pairs.is_empty() {
            let differ: HashSet<&Item> = answer.items.iter().filter(|item| matches!(item, Item::Pair { .. })).collect();
            pairs.retain(|key| differ.contains(&Item::Pair { key: key.clone(), lacks: false }));
        }
        if glyphs.is_empty() && pairs.is_empty() {
            return;
        }
        let mut params = Map::new();
        match &answer.of.with {
            With::Saved => {}
            With::Version { id, .. } => {
                params.insert("version".into(), json!(id));
            }
            With::File(path) => {
                params.insert("path".into(), json!(path.to_string_lossy()));
            }
        }
        if !glyphs.is_empty() {
            let names: Vec<&str> = glyphs.iter().map(|n| &**n).collect();
            params.insert("glyphs".into(), json!(names));
        }
        if !pairs.is_empty() {
            let named = |(dir, first, second): &PairKey| {
                let side = |raw: &str| Side::from_stored(raw).command();
                json!({ "left": side(first), "right": side(second), "direction": dir.direction().name() })
            };
            let pairs: Vec<Value> = pairs.iter().map(named).collect();
            params.insert("pairs".into(), Value::Array(pairs));
        }
        if let Some(master) = only {
            params.insert("master".into(), json!(master));
        }
        if let Some(file) = &answer.other.read.file {
            cx.old_window().session.lend_font(file);
        }
        cx.ask(TAG, "document.takeFrom", Value::Object(params));
        self.hurry = true;
    }

    /// The answer to [`TAG`]. The window says why it was refused.
    pub fn landed(&mut self, out: &Result<Value, String>) {
        self.came = out.as_ref().ok().cloned();
    }

    /// Says what was taken over, from what the command answered.
    fn say(out: &Value, words: &CompareWords, cx: &mut PlaceCx<'_>) {
        let count = |key: &str| out.get(key).and_then(Value::as_array).map_or(0, Vec::len);
        let pairs = out.get("pairs").and_then(Value::as_u64).unwrap_or(0);
        let told = [
            (&words.changed, count("glyphs") + count("parts")),
            (&words.pairs_changed, usize::try_from(pairs).unwrap_or(usize::MAX)),
            (&words.locked, count("skipped")),
        ];
        let told = told.into_iter().filter(|(_, n)| *n > 0);
        let told: Vec<String> = told.map(|(words, n)| words.fill(&[("n", cx.app.tongue.count(n).as_str())])).collect();
        if !told.is_empty() {
            cx.say_undo(told.join("  "));
        }
    }

    /// What the font goes back to with [`Compare::revert`]; `None` when it is compared with another font or nothing
    /// differs.
    pub fn reverts_to(&self, words: &CompareWords) -> Option<String> {
        let answer = self.answer.as_ref().filter(|a| self.answers(a) && !a.items.is_empty() && self.wishes.is_empty())?;
        answer.of.with.kin().then(|| self.name_of(&answer.of.with, words))
    }

    /// Goes back to the whole font as it was.
    pub fn revert(&mut self, cx: &mut PlaceCx<'_>) {
        match &self.with {
            Some(With::Saved) => cx.run("file.revertToSaved", json!({})),
            Some(With::Version { id, .. }) => cx.run("file.revertTo", json!({ "version": id })),
            _ => return,
        }
        self.hurry = true;
    }

    /// Makes the glyphs between two drawings that were asked for in this pass.
    pub fn made_later(&mut self, ui: &Ui) {
        if self.answer.as_mut().is_some_and(|a| a.other.fulfil()) {
            ui.ctx().request_repaint();
        }
    }

    /// The files compared with lately, as this computer keeps them.
    pub fn files(&self) -> Value {
        let files: Vec<&str> = self.files.iter().filter_map(|p| p.to_str()).filter(|p| p.len() <= PATH).collect();
        json!(files)
    }

    pub fn take_files(&mut self, value: &Value) {
        if let Some(files) = value.as_array() {
            let paths = files.iter().filter_map(Value::as_str).filter(|p| p.len() <= PATH).map(PathBuf::from);
            self.files = paths.filter(|p| p.is_absolute()).take(FILES).collect();
        }
    }
}
