//! Undo per glyph and for Font Info: which steps of the one history each has, and taking one of them back alone.
//!
//! The history stays one list of fonts. A step taken back out of turn is a new entry on top of it
//! ([`crate::step_scope::TakeBack`]), so work on other glyphs keeps its place and its Redo.
//!
//! The steps that changed a glyph stand in one order, whoever takes them back. Undo takes a step back in a glyph only when it is
//! the newest there that stands ([`Line`]), and Redo brings back only the one that was taken back in it last. A step without a
//! font-wide change is taken back and done again glyph by glyph, also where one Undo does all of them ([`Ledger`]).

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_model::guide_data::{self, Link};
use glyphcraft_model::{FileStore, Font, Glyph, LayerSide, Master, Renamed, ScanPage, Shape};
use serde_json::{Value, json};

use super::*;
use crate::filter_steps::FilterChange;
use crate::glyph_renames::{self, GlyphRenames};
use crate::include_files::IncludeTexts;
use crate::interp_cache::with_parts;
use crate::step_scope::{TakeBack, TakeBackStep, drawn_differently};
use crate::{DocState, EngineError, HistoryEntry};

mod followed;

use followed::After;

/// The step changed more than glyphs' own content.
pub(super) fn is_whole(e: &HistoryEntry) -> bool {
    e.whole || !e.includes.is_empty() || e.filters.is_some()
}

/// The names at the end of the history of the glyphs that an older font has.
struct Names {
    to: HashMap<String, String>,
    /// The names that others took from removed glyphs.
    taken: HashSet<String>,
}

impl Names {
    fn of(renames: Arc<[Renamed]>) -> Self {
        let to: HashMap<String, String> = forth(&renames).map(|(from, to)| (from.clone(), to.clone())).collect();
        let taken = to.values().filter(|name| !to.contains_key(*name)).cloned().collect();
        Self { to, taken }
    }

    fn now<'a>(&'a self, name: &'a str) -> Option<&'a str> {
        self.to.get(name).map(String::as_str).or_else(|| (!self.taken.contains(name)).then_some(name))
    }
}

/// The name of one glyph, followed through renames. The name of a removed glyph may go to another one, which is not meant then;
/// Undo of both brings the removed one back under its name.
#[derive(Clone)]
struct Called {
    name: String,
    /// How many removed glyphs, one after the other, had the name taken.
    covered: usize,
}

impl Called {
    fn new(name: &str) -> Self {
        Self { name: name.to_string(), covered: 0 }
    }

    /// The name; empty while another glyph has it.
    fn now(&self) -> &str {
        if self.covered == 0 { &self.name } else { "" }
    }

    /// Goes through the renames of one event, pairs of the name a glyph leaves and the one it takes.
    fn go<'r>(&mut self, renames: impl Iterator<Item = (&'r String, &'r String)>) {
        let (mut leaves, mut taken) = (None, false);
        for (from, to) in renames.filter(|(from, to)| from != to) {
            if *from == self.name {
                leaves = Some(to);
            }
            taken |= *to == self.name;
        }
        match leaves {
            Some(to) if self.covered == 0 => self.name.clone_from(to),
            Some(_) if !taken => self.covered = self.covered.saturating_sub(1),
            None if taken => self.covered = self.covered.saturating_add(1),
            _ => {}
        }
    }
}

fn forth(renames: &[Renamed]) -> impl Iterator<Item = (&String, &String)> {
    renames.iter().map(|r| (&r.from, &r.to))
}

/// The most glyphs the name of a step says it changed.
const MAX_NAMED: usize = 3;

/// Whose steps a command asks for.
#[derive(Clone, Copy)]
pub(super) enum Of<'a> {
    /// A glyph, by the name it has now.
    Glyph(&'a str),
    /// Font Info: the font-wide steps made with no glyph open.
    Font,
}

/// What one entry of the undo list is to a glyph or to Font Info.
struct Seen {
    /// The glyph's name before the entry.
    before: String,
    /// The entry is one of the steps asked for.
    changed: bool,
    /// The glyphs whose part of the entry Undo in the letter takes back, by their names before it: the letter itself first, where
    /// it is one of them, and those it was made of that were changed from it. Empty for Font Info.
    parts: Vec<String>,
}

/// How much of a step stands, as far as one glyph or Font Info has it.
#[derive(Default)]
struct Standing {
    /// [`Seen::parts`] by the names they have at the entry that is looked at, and in the end by those they have now.
    parts: Vec<Called>,
    /// The first of `parts` is the letter itself.
    itself: bool,
    /// The parts that are taken back.
    away: BTreeSet<usize>,
    /// The step was taken back as a whole, for Font Info and for steps that are no glyph's.
    all: bool,
}

impl Standing {
    /// The letter's own part decides where it has one: what is left of the others then is theirs to take back.
    fn taken(&self) -> bool {
        match self.parts.len() {
            0 => self.all,
            _ if self.itself => self.away.contains(&0),
            parts => self.away.len() == parts,
        }
    }

    fn untouched(&self) -> bool {
        !self.all && self.away.is_empty()
    }

    /// Notes that `part`, or all that stands of the step, was taken back or, when `redone`, done again. Returns the parts that came
    /// or went.
    fn note(&mut self, part: Option<usize>, redone: bool) -> BTreeSet<usize> {
        let meant = match part {
            Some(part) => BTreeSet::from([part]),
            None => {
                self.all = !redone;
                (0..self.parts.len()).collect()
            }
        };
        let moved: BTreeSet<usize> = meant.into_iter().filter(|part| self.away.contains(part) == redone).collect();
        if redone {
            self.away.retain(|part| !moved.contains(part));
        } else {
            self.away.extend(&moved);
        }
        moved
    }

    fn names(&self, parts: &BTreeSet<usize>) -> Vec<String> {
        parts.iter().filter_map(|part| self.parts.get(*part)).map(|part| part.now().to_string()).collect()
    }

    fn rename(&mut self, renames: &[Renamed]) {
        self.parts.iter_mut().for_each(|part| part.go(forth(renames)));
    }
}

/// An entry that took a step back and can be done again.
struct Again {
    step: u64,
    /// Its place in the [`Reading`].
    index: usize,
    /// The parts it took back that are still away.
    parts: BTreeSet<usize>,
}

/// What the history says of a glyph or of Font Info.
pub(super) struct Own {
    seen: Vec<Seen>,
    steps: HashMap<u64, Standing>,
    /// The numbers of the steps taken back.
    taken: HashSet<u64>,
    /// Newest last.
    redo: Vec<Again>,
}

/// `font`, which was current while the images of the document were told from `path`, with its relative image paths as they are now.
fn here(doc: &DocState, font: &Arc<Font>, path: Option<&Path>) -> Arc<Font> {
    let ufo = glyphcraft_model::is_ufo_family(doc.file_format());
    crate::assets::brought_back(Arc::clone(font), path, doc.image_base().as_deref(), ufo)
}

/// A font of the history, and where the document was while it was current.
type Kept<'a> = (&'a Arc<Font>, Option<&'a Path>);

/// An entry of the history, or a step of the redo list that is taken back again.
#[derive(Clone, Copy)]
struct Event<'a> {
    entry: &'a HistoryEntry,
    /// What stands of the step is taken back: Undo without `glyph` moved it to the redo list.
    back: bool,
    /// The fonts from before and after it.
    before: Kept<'a>,
    after: Kept<'a>,
    /// Those that stand beside it in the history. They differ from its own where a save changed one of them.
    beside: (Kept<'a>, Kept<'a>),
}

impl<'a> Event<'a> {
    fn of(entry: &'a HistoryEntry, beside: (Kept<'a>, Kept<'a>)) -> Self {
        let kept = |(font, path): &'a (Arc<Font>, Option<PathBuf>)| -> Kept<'a> { (font, path.as_deref()) };
        let (before, after) = entry.own.as_deref().map_or(beside, |own| (kept(&own.before), kept(&own.after)));
        Self { entry, back: false, before, after, beside }
    }

    fn taken_back(&self) -> Self {
        Self { back: true, before: self.after, after: self.before, beside: (self.beside.1, self.beside.0), ..*self }
    }
}

impl Event<'_> {
    fn renames(&self) -> Cow<'_, [Renamed]> {
        if self.back { glyph_renames::reversed(&self.entry.renames).into() } else { (&*self.entry.renames).into() }
    }

    /// Whether it goes with the files a save moved ([`HistoryEntry::moved_files`]), which the save did as part of it where a batch
    /// did both. An entry that takes a step back may have brought single files along for the letters it put back.
    fn moved_files(&self) -> bool {
        let (before, after) = (self.before.0, self.after.0);
        let changed_files = || self.entry.takes_back.is_none() && !same(&before.files, &after.files);
        self.entry.moved_files || before.source.format != after.source.format || changed_files()
    }

    /// A step itself, not one that is taken back or done again.
    fn is_step(&self) -> bool {
        self.entry.takes_back.is_none() && !self.back
    }

    /// The step that is taken back or done again.
    fn takes(&self) -> Option<u64> {
        if self.back { Some(self.entry.step) } else { self.entry.takes_back.as_ref().map(|t| t.step) }
    }
}

/// The history in the order it happened: the undo list, then the redo list as if it was done, and then each of its steps taken back,
/// the newest first. [`keep_redo`] makes the same of the lists themselves, so what is read here is what Undo and Redo find.
pub(super) struct Reading<'a> {
    doc: &'a DocState,
    events: Vec<Event<'a>>,
}

impl<'a> Reading<'a> {
    pub(super) fn new(doc: &'a DocState) -> Self {
        let (undo, later) = (&doc.history.undo, &doc.history.redo);
        let now: Kept = (&doc.font, None);
        let kept = |e: &'a HistoryEntry| -> Kept<'a> { (&e.font, e.path.as_deref()) };
        let mut events: Vec<Event> = Vec::with_capacity(undo.len().saturating_add(later.len().saturating_mul(2)));
        for (i, entry) in undo.iter().enumerate() {
            events.push(Event::of(entry, (kept(entry), undo.get(i + 1).map_or(now, kept))));
        }
        // An entry of the redo list keeps the font after it.
        let mut before = now;
        for entry in later.iter().rev() {
            events.push(Event::of(entry, (before, kept(entry))));
            before = kept(entry);
        }
        if !later.is_empty() {
            let live = live(undo.iter().chain(later.iter().rev()));
            let done = events.iter().skip(undo.len()).rev().filter(|event| event.entry.takes_back.is_none() && live.contains(&event.entry.step));
            let back: Vec<Event> = done.map(Event::taken_back).collect();
            events.extend(back);
        }
        Self { doc, events }
    }

    fn ledger(&self) -> Ledger {
        Ledger::of(self.events.iter().map(|event| (event.entry, event.back)))
    }

    fn event(&self, at: usize) -> Result<&Event<'a>> {
        self.events.get(at).ok_or_else(gone)
    }

    /// The font before the event at `at`.
    fn was(&self, at: usize) -> Result<Arc<Font>> {
        self.event(at).map(|event| here(self.doc, event.before.0, event.before.1))
    }

    /// The font after it.
    fn after(&self, at: usize) -> Result<Arc<Font>> {
        self.event(at).map(|event| here(self.doc, event.after.0, event.after.1))
    }

    /// The fonts beside the event at `at`, before and after it. What is put back besides glyphs is read from these: when the font was
    /// saved in another format after the step, its parts go back with the format they are written for.
    fn beside(&self, at: usize) -> Result<(Arc<Font>, Arc<Font>)> {
        let (before, after) = self.event(at)?.beside;
        Ok((here(self.doc, before.0, before.1), here(self.doc, after.0, after.1)))
    }

    /// Whether the event at `at` is a step that goes with the files a save moved ([`Event::moved_files`]), or takes one back.
    fn moved_files(&self, at: usize) -> Result<bool> {
        let event = self.event(at)?;
        let takes = |one: &Event| one.is_step() && Some(one.entry.step) == event.takes() && one.moved_files();
        Ok(event.moved_files() || self.events.iter().any(takes))
    }

    /// The renames of the events from `at` on, as one.
    fn renames_from(&self, at: usize) -> Arc<[Renamed]> {
        self.renames_to_end(at, &[])
    }

    /// The same with those of one more event at the end.
    fn renames_to_end(&self, at: usize, last: &[Renamed]) -> Arc<[Renamed]> {
        let mut all = GlyphRenames::default();
        self.events.iter().skip(at).for_each(|event| all.add(&event.renames()));
        all.add(last);
        all.pairs()
    }

    /// The name before each event of the glyph called `now` now, and its name at the end; empty where another glyph had the name.
    fn trail(&self, now: &str) -> Vec<String> {
        let first = self.doc.history.undo.len();
        let mut names = vec![now.to_string()];
        let mut called = Called::new(now);
        for event in self.events.iter().take(first).rev() {
            called.go(event.entry.renames.iter().map(|r| (&r.to, &r.from)));
            names.push(called.now().to_string());
        }
        names.reverse();
        let mut called = Called::new(now);
        for event in self.events.iter().skip(first) {
            called.go(forth(&event.renames()));
            names.push(called.now().to_string());
        }
        names
    }
}

/// A glyph called `before` in the older font and `after` in the newer differs between them in more than its name.
fn redrawn((older, before): (&Font, &str), (newer, after): (&Font, &str)) -> bool {
    match (older.glyph(before), newer.glyph(after)) {
        (Some(a), Some(b)) => drawn_differently(a, b),
        (a, b) => a.is_some() || b.is_some(),
    }
}

/// The step changed the glyph itself, which did not only follow.
fn changes(event: &Event, before: &str, after: &str) -> bool {
    let e = event.entry;
    e.takes_back.is_none()
        && e.direct.iter().any(|d| d == before || d == after)
        && (!is_whole(e) || redrawn((event.before.0, before), (event.after.0, after)))
}

/// The steps that changed one glyph itself, in the order they stand and in the order they were taken back in it.
#[derive(Default)]
struct Line {
    standing: Vec<u64>,
    /// The last one is the next that Redo may bring back. A new change of the glyph ends that.
    away: Vec<u64>,
}

impl Line {
    fn of(reading: &Reading, glyph: &str) -> Self {
        let names = reading.trail(glyph);
        let mut line = Self::default();
        for (event, name) in reading.events.iter().zip(names.windows(2)) {
            let [before, after] = name else { continue };
            let (step, redone) = match &event.entry.takes_back {
                Some(t) if t.glyph.as_ref().is_none_or(|glyph| glyph == before) => (t.step, t.redo),
                Some(_) => continue,
                None if event.back => (event.entry.step, false),
                None => {
                    if changes(event, before, after) {
                        line.standing.push(event.entry.step);
                        line.away.clear();
                    }
                    continue;
                }
            };
            let alone = event.entry.takes_back.as_ref().is_some_and(|t| t.glyph.is_some() && !t.whole);
            let (from, to) = if redone { (&mut line.away, &mut line.standing) } else { (&mut line.standing, &mut line.away) };
            let at = from.iter().rposition(|one| *one == step);
            if let Some(at) = at {
                from.remove(at);
            }
            // The step itself may have been dropped from the history. A font-wide one, such as a kerning value, is not in the line.
            if at.is_some() || (alone && !to.contains(&step)) {
                to.push(step);
            }
        }
        line
    }

    /// Whether `step` is the next to be taken back in the glyph, or to be done again.
    fn comes_to(&self, step: u64, redoing: bool) -> bool {
        if redoing { self.away.last() == Some(&step) } else { self.standing.last() == Some(&step) }
    }
}

impl Own {
    pub(super) fn of(reading: &Reading, of: Of) -> Self {
        let doc = reading.doc;
        let names = match of {
            Of::Glyph(name) => reading.trail(name),
            Of::Font => vec![String::new(); reading.events.len().saturating_add(1)],
        };
        let mut out = Self { seen: Vec::with_capacity(reading.events.len()), steps: HashMap::new(), taken: HashSet::new(), redo: Vec::new() };
        for (i, (event, name)) in reading.events.iter().zip(names.windows(2)).enumerate() {
            let [before, after] = name else { continue };
            let (e, older, newer) = (event.entry, event.before.0, event.after.0);
            let step = e.takes_back.is_none() && !event.back;
            let changed = step
                && match of {
                    Of::Font => is_whole(e) && e.made_in.is_none(),
                    Of::Glyph(_) if is_whole(e) => e.made_in.as_ref() == Some(before) || redrawn((older, before), (newer, after)),
                    Of::Glyph(_) => e.direct.contains(after),
                };
            let parts = match of {
                Of::Glyph(_) if step => parts_in(doc, e, before, changed, older),
                _ => Vec::new(),
            };
            let seen = Seen { changed: changed || !parts.is_empty(), before: before.clone(), parts };
            out.follow(of, (i, event, &seen));
            out.rename(&event.renames());
            out.seen.push(seen);
        }
        out.taken = out.steps.iter().filter(|(_, standing)| standing.taken()).map(|(step, _)| *step).collect();
        out
    }

    fn rename(&mut self, renames: &[Renamed]) {
        if !renames.is_empty() {
            self.steps.values_mut().for_each(|standing| standing.rename(renames));
        }
    }

    /// Goes one event on.
    fn follow(&mut self, of: Of, (i, event, s): (usize, &Event, &Seen)) {
        let e = event.entry;
        let (step, glyph, redone) = match &e.takes_back {
            Some(t) => (t.step, t.glyph.as_ref(), t.redo),
            None if event.back => (e.step, None, false),
            None => {
                if s.changed {
                    // A new change ends the Redo.
                    self.redo.clear();
                    let itself = s.parts.first() == Some(&s.before);
                    let parts = s.parts.iter().map(|part| Called::new(part)).collect();
                    self.steps.insert(e.step, Standing { parts, itself, ..Standing::default() });
                } else {
                    self.end_redo_of(event);
                }
                return;
            }
        };
        // The step itself may have been dropped from the history. Then only what was taken back in the letter alone is the letter's.
        if !self.steps.contains_key(&step) && (matches!(of, Of::Font) || glyph != Some(&s.before)) {
            return;
        }
        let standing = self.steps.entry(step).or_default();
        let part = match (glyph, of) {
            // A letter took back the whole of a font-wide step that changed nothing else.
            (None, _) | (Some(_), Of::Font) => None,
            (Some(glyph), Of::Glyph(_)) => {
                if standing.parts.is_empty() && *glyph == s.before {
                    (standing.parts, standing.itself) = (vec![Called::new(glyph)], true);
                }
                let Some(part) = standing.parts.iter().position(|part| part.now() == glyph) else { return };
                Some(part)
            }
        };
        let stood = !standing.all;
        let parts = standing.note(part, redone);
        // What is left of a step that the letter has a part in itself is no Redo of the letter.
        let (itself, font) = (standing.itself, matches!(of, Of::Font));
        let counts = |parts: &BTreeSet<usize>| if itself { parts.contains(&0) } else { !parts.is_empty() };
        if redone {
            self.redo.retain_mut(|again| {
                if again.step != step {
                    return true;
                }
                again.parts.retain(|part| !parts.contains(part));
                !font && counts(&again.parts)
            });
        } else if if font { stood } else { counts(&parts) } {
            self.redo.push(Again { step, index: i, parts });
        }
    }

    /// A change of other glyphs from elsewhere ends the Redo of what was changed in them from here. The letter's own part stays.
    fn end_redo_of(&mut self, event: &Event) {
        let steps = &self.steps;
        self.redo.retain_mut(|again| {
            let Some(standing) = steps.get(&again.step) else { return true };
            let hit = |part: &usize| {
                let called = standing.parts.get(*part).filter(|_| !standing.itself || *part > 0);
                called.is_some_and(|called| {
                    let mut after = called.clone();
                    after.go(forth(&event.entry.renames));
                    changes(event, called.now(), after.now())
                })
            };
            if !again.parts.iter().any(hit) {
                return true;
            }
            again.parts.retain(|part| standing.itself && *part == 0);
            !again.parts.is_empty()
        });
    }

    /// The glyphs by their names now that the step `step` changed, when it is this letter's only because they were changed from it.
    fn within(&self, step: u64) -> Vec<String> {
        let standing = self.steps.get(&step).filter(|standing| !standing.itself);
        standing.map(|standing| standing.names(&(0..standing.parts.len()).collect())).unwrap_or_default()
    }

    /// The glyphs by their names now whose part of `step` goes when the step is taken back.
    fn to_undo(&self, step: u64) -> Vec<String> {
        let Some(standing) = self.steps.get(&step) else { return Vec::new() };
        standing.names(&(0..standing.parts.len()).filter(|part| !standing.away.contains(part)).collect())
    }

    fn to_redo(&self, again: &Again) -> Vec<String> {
        self.steps.get(&again.step).map(|standing| standing.names(&again.parts)).unwrap_or_default()
    }

    /// What of `parts` of `step` comes next in each glyph: all, or the letter's own part alone. An error names the glyph in the way
    /// where the letter has no part itself.
    fn free(&self, reading: &Reading, step: u64, mut parts: Vec<String>, redoing: bool) -> std::result::Result<Vec<String>, String> {
        let itself = self.steps.get(&step).is_some_and(|standing| standing.itself);
        // A step that is this letter's with all it changed for the font goes as a whole, or not ([`restored`]).
        let wide = reading.events.iter().any(|event| event.entry.step == step && event.entry.takes_back.is_none() && is_whole(event.entry));
        let font = &reading.doc.font;
        let free = |other: &String| font.glyph(other).is_some() && (wide || Line::of(reading, other).comes_to(step, redoing));
        match parts.iter().skip(usize::from(itself)).find(|other| !free(other)) {
            Some(other) if !itself => Err(other.clone()),
            Some(_) => {
                parts.truncate(1);
                Ok(parts)
            }
            None => Ok(parts),
        }
    }

    /// The newest of the steps that is not taken back.
    fn next_undo(&self, doc: &DocState) -> Option<usize> {
        let undo = doc.history.undo.iter().zip(&self.seen).enumerate().rev();
        undo.filter(|(_, (e, s))| s.changed && !self.taken.contains(&e.step)).map(|(i, _)| i).next()
    }
}

/// [`Seen::parts`] of a step: `changed` says that the letter called `letter` before it has it anyway, `older` is the font before it.
///
/// A step made while the letter was open that changed nothing but the letter and glyphs it was made of then is the letter's with
/// all it changed, whichever command made it.
fn parts_in(doc: &DocState, e: &HistoryEntry, letter: &str, changed: bool, older: &Font) -> Vec<String> {
    let through = || doc.history.through.get(&e.step).is_some_and(|t| t.iter().any(|one| one == letter));
    let open = e.made_in.as_deref() == Some(letter) || through();
    if open && !is_whole(e) && e.direct.iter().any(|d| d != letter) {
        let made_of = with_parts(older, &[letter.to_string()]);
        if e.direct.iter().all(|d| made_of.contains(d)) {
            let (mut parts, others): (Vec<String>, Vec<String>) = e.direct.iter().cloned().partition(|d| d == letter);
            parts.extend(others);
            return parts;
        }
    }
    if changed {
        return vec![letter.to_string()];
    }
    // Made in a component opened in this letter: the step is the component's, and this letter's too.
    let made_in = e.made_in.as_ref().filter(|made| open && *made != letter && (is_whole(e) || e.direct.contains(made)));
    made_in.cloned().into_iter().collect()
}

/// The parts of a font besides its glyphs, one at a time: those held once, then those shared between fonts. The pages of scans are
/// not among them: each of them counts alone ([`reapply_pages`]).
macro_rules! each_part {
    ($plain:ident, $shared:ident) => {
        $plain!(source);
        $shared!(files);
        each_part_of_any_format!($plain, $shared);
    };
}

/// [`each_part`] without the format and the files that come with it, which every glyph with an image counts on.
macro_rules! each_part_of_any_format {
    ($plain:ident, $shared:ident) => {
        $plain!(family_name, units_per_em, version_major, version_minor, axes, metrics, stems, numbers, note);
        $shared!(masters, instances, info, kerning, features, groups, display_strings, bitmap_strikes, extra);
    };
}

fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

fn same_glyphs(a: &Font, b: &Font) -> bool {
    let (a, b) = (a.glyphs.as_arcs(), b.glyphs.as_arcs());
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
}

/// `current` with what differs between `had` and `want` set as `want` has it. With `checked`, `None` when `current`
/// has changed one of those parts since `had`: setting it would lose that change. The list of open tabs, which every save writes into
/// the font and no step changes, stays as `current` has it.
fn reapply(doc: &DocState, current: &Font, want: &Font, had: &Font, checked: bool) -> Option<Font> {
    let tabs = |font: &Font| font.info.user_data.get(crate::TABS_KEY).cloned();
    let now = tabs(current);
    if tabs(want) == now && tabs(had) == now {
        return reapply_parts(doc, current, want, had, checked);
    }
    let without = |font: &Font| {
        let mut font = font.clone();
        super::file::carry_tabs(&mut font, None);
        font
    };
    let mut out = reapply_parts(doc, &without(current), &without(want), &without(had), checked)?;
    super::file::carry_tabs(&mut out, now.as_ref().and_then(|tabs| tabs.as_str()));
    Some(out)
}

/// [`reapply`], for fonts without a list of open tabs, or with the same.
fn reapply_parts(doc: &DocState, current: &Font, want: &Font, had: &Font, checked: bool) -> Option<Font> {
    let mut out = current.clone();
    macro_rules! plain {
        ($($part:ident),*) => {$(
            if want.$part != had.$part {
                if checked && current.$part != had.$part && current.$part != want.$part {
                    return None;
                }
                out.$part = want.$part.clone();
            }
        )*};
    }
    macro_rules! shared {
        ($($part:ident),*) => {$(
            if !same(&want.$part, &had.$part) {
                if checked && !same(&current.$part, &had.$part) && !same(&current.$part, &want.$part) {
                    return None;
                }
                out.$part = want.$part.clone();
            }
        )*};
    }
    plain!(source);
    each_part_of_any_format!(plain, shared);
    out.files = reapply_files(current, want, had, checked)?;
    out.scans = reapply_pages(current, want, had, checked)?;
    let files_moved = out.source.format != current.source.format || !same(&out.files, &current.files);
    if same_glyphs(want, had) && !files_moved {
        return Some(out);
    }
    if same_names(want, had) {
        // A save may have given the files of images other names. No step does that, so letters are compared without them.
        use crate::image_carry::named_anew;
        let (mut stay, mut back) = (Vec::new(), Vec::new());
        for (w, h) in want.glyphs.as_arcs().iter().zip(had.glyphs.as_arcs()) {
            let alike = same(w, h);
            if alike && !files_moved {
                continue;
            }
            let now = current.glyph(&h.name);
            // What the step left alone stays as it is now, and takes its files along.
            if alike || now.is_some_and(|now| !same(now, h)) && named_anew((want, w), (had, h)) {
                let has_image = |glyph: &Glyph| glyph.layers.iter().any(|layer| !crate::assets::images_of(layer).is_empty());
                if files_moved && now.is_some_and(|now| !same(now, w) && has_image(now)) {
                    stay.push(h.name.as_str());
                }
                continue;
            }
            let as_left = |now: &Arc<Glyph>| now == h || !drawn_differently(now, w) || named_anew((current, now), (had, h));
            if checked && !now.is_some_and(as_left) {
                return None;
            }
            back.push(w.name.as_str());
        }
        with_glyphs_and_files_of(doc, &mut out, back.into_iter(), want).ok().flatten()?;
        with_glyphs_and_files_of(doc, &mut out, stay.into_iter(), current).ok().flatten()?;
        return Some(out);
    }
    // Glyphs were added, removed, renamed or reordered: only as long as no glyph changed since.
    if !same_glyphs(current, had) {
        return None;
    }
    out.glyphs = want.glyphs.clone();
    Some(out)
}

/// The files for [`reapply`]. An image that came or went since goes by the glyphs that name it; any other file changed since is in the way.
fn reapply_files(current: &Font, want: &Font, had: &Font, checked: bool) -> Option<Arc<FileStore>> {
    if same(&want.files, &had.files) {
        return Some(Arc::clone(&current.files));
    }
    if checked && !same(&current.files, &had.files) && !same(&current.files, &want.files) {
        let of_image = |key: &str| {
            let folder = key.rsplit_once('/').map_or("", |(folder, _)| folder);
            key.starts_with(crate::links::PACKED) || folder == "images" || folder.ends_with(".ufo/images")
        };
        // A page names its scan too.
        let by_glyphs = same(&current.scans, &had.scans);
        let in_the_way = |key: &String| match (current.files.0.get(key), had.files.0.get(key)) {
            (Some(now), Some(had)) => now != had,
            (None, None) => false,
            _ => !by_glyphs || !of_image(key),
        };
        if current.files.0.keys().chain(had.files.0.keys()).any(in_the_way) {
            return None;
        }
    }
    Some(Arc::clone(&want.files))
}

/// The pages of scans for [`reapply`], page by page. One that came or went with its last letter and is there again stays as it is now.
fn reapply_pages(current: &Font, want: &Font, had: &Font, checked: bool) -> Option<Arc<Vec<ScanPage>>> {
    let (before, after) = (want, had);
    if same(&want.scans, &had.scans) {
        return Some(Arc::clone(&current.scans));
    }
    if same(&current.scans, &had.scans) {
        return Some(Arc::clone(&want.scans));
    }
    let of = |font: &Font, id: &str| font.scans.iter().find(|page| page.id == id).cloned();
    let mut pages = Vec::clone(&current.scans);
    let gone = had.scans.iter().filter(|page| of(want, &page.id).is_none());
    for page in want.scans.iter().chain(gone) {
        let (now, want, had) = (of(current, &page.id), of(want, &page.id), of(had, &page.id));
        if want == had || now == want || (had.is_none() && now.is_some()) {
            continue;
        }
        if checked && now != had {
            // Letters that came since keep their page as it is now. One that only got its adjustments in the step would lose those
            // made since.
            if want.is_none() && !got_page(before, after, &page.id) {
                continue;
            }
            return None;
        }
        let at = pages.iter().position(|one| one.id == page.id);
        match (at.and_then(|at| pages.get_mut(at)), want) {
            (Some(slot), Some(want)) => *slot = want,
            (None, Some(want)) => pages.push(want),
            (_, None) => pages.retain(|one| one.id != page.id),
        }
    }
    Some(Arc::new(pages))
}

/// Whether an image that is in both fonts lies on the page `id` in `after` and did not in `before`.
fn got_page(before: &Font, after: &Font, id: &str) -> bool {
    const SIDES: [LayerSide; 2] = [LayerSide::Foreground, LayerSide::Background];
    after.glyphs.changed_since(&before.glyphs).any(|(now, was)| {
        now.layers.iter().any(|layer| {
            let was = was.and_then(|was| was.layers.iter().find(|one| one.id == layer.id));
            SIDES.into_iter().any(|side| {
                let (now, was) = (layer.image_on(side), was.and_then(|was| was.image_on(side)));
                now.zip(was).is_some_and(|(now, was)| now.scan.as_deref() == Some(id) && was.scan.is_none() && now.same_page(was))
            })
        })
    })
}

/// The same glyphs in the same order, by name.
fn same_names(a: &Font, b: &Font) -> bool {
    a.glyphs.as_arcs().iter().map(|g| &g.name).eq(b.glyphs.as_arcs().iter().map(|g| &g.name))
}

/// Something besides glyphs differs.
fn parts_differ(a: &Font, b: &Font) -> bool {
    macro_rules! plain {
        ($($part:ident),*) => {$(
            if a.$part != b.$part {
                return true;
            }
        )*};
    }
    macro_rules! shared {
        ($($part:ident),*) => {$(
            if !same(&a.$part, &b.$part) {
                return true;
            }
        )*};
    }
    each_part!(plain, shared);
    !same(&a.scans, &b.scans)
}

/// A component of `of`, followed through the glyphs of `font`, that is missing or leads back.
fn broken_components(font: &Font, of: &str) -> bool {
    fn bases<'a>(font: &'a Font, name: &str) -> impl Iterator<Item = &'a str> {
        let layers = font.glyph(name).into_iter().flat_map(|g| g.layers.iter());
        layers.flat_map(|l| &l.shapes).filter_map(|s| match s {
            Shape::Component(c) => Some(c.glyph.as_str()),
            _ => None,
        })
    }
    let mut seen: HashSet<&str> = HashSet::new();
    let mut open: Vec<&str> = bases(font, of).collect();
    while let Some(name) = open.pop() {
        if name == of || font.glyph(name).is_none() {
            return true;
        }
        if seen.insert(name) {
            open.extend(bases(font, name));
        }
    }
    false
}

/// A code point of `restored` that two glyphs have and one had in `current`.
fn doubled_code(current: &Font, want: &Font, restored: &Font) -> Option<u32> {
    let (now, then) = (current.glyphs.as_arcs(), restored.glyphs.as_arcs());
    if now.len() == then.len() && now.iter().zip(then).all(|(a, b)| Arc::ptr_eq(a, b) || a.unicodes == b.unicodes) {
        return None;
    }
    let doubled = |font: &Font| {
        let mut seen = HashSet::new();
        font.glyphs.iter().flat_map(|g| &g.unicodes).filter(|c| !seen.insert(**c)).copied().collect::<HashSet<u32>>()
    };
    let had: HashSet<u32> = doubled(current).union(&doubled(want)).copied().collect();
    doubled(restored).into_iter().find(|c| !had.contains(c))
}

/// What a step taken back may restore, whichever of Undo, Redo or a take-back entry it is: code points stay single and
/// components can be drawn. Linked metrics are set in line as the new entry is made ([`Session::push_take_back`]).
fn holds(current: &Font, want: &Font, restored: &Font) -> std::result::Result<(), String> {
    if let Some(code) = doubled_code(current, want, restored) {
        return Err(format!("another glyph has U+{code:04X} now"));
    }
    if !components_hold(current, restored) {
        return Err("a component would be missing or contain itself".into());
    }
    Ok(())
}

/// Every glyph `restored` changes of `current` has components that can be drawn.
fn components_hold(current: &Font, restored: &Font) -> bool {
    restored.glyphs.changed_since(&current.glyphs).all(|(g, _)| !broken_components(restored, &g.name))
        && restored.glyphs.gone_since(&current.glyphs).all(|g| {
            // A glyph that goes must not leave a component of it behind.
            !restored
                .glyphs
                .as_arcs()
                .iter()
                .any(|u| u.layers.iter().flat_map(|l| &l.shapes).any(|s| matches!(s, Shape::Component(c) if c.glyph == g.name)))
        })
}

/// `source`, a font of the history, with its glyphs named as they are in `font`, where `renames` lead from the one to the other. A
/// renamed glyph has the code points it has in `font`: they came with its name.
fn named_as_in(font: &Font, source: &Arc<Font>, renames: &[Renamed]) -> Result<Arc<Font>> {
    let pairs: Vec<(String, String)> = renames.iter().filter(|r| source.glyph(&r.from).is_some()).map(|r| (r.from.clone(), r.to.clone())).collect();
    if pairs.is_empty() {
        return Ok(Arc::clone(source));
    }
    let mut renamed = Font::clone(source);
    // A glyph whose name another one took was removed in between.
    let leaves: HashSet<&str> = pairs.iter().map(|(from, _)| from.as_str()).collect();
    let taken: HashSet<&str> = pairs.iter().map(|(_, to)| to.as_str()).filter(|to| !leaves.contains(to)).collect();
    renamed.glyphs.retain(|glyph| !taken.contains(glyph.name.as_str()));
    // The component references follow the renames too.
    glyphcraft_model::rename_glyphs(&mut renamed, &pairs)?;
    for (_, name) in &pairs {
        if let Some(now) = font.glyph(name) {
            renamed.glyph_mut(name)?.unicodes.clone_from(&now.unicodes);
        }
    }
    Ok(Arc::new(renamed))
}

/// Replaces the glyph called `name` in `font` by the one `source` has.
fn with_glyph_of(font: &mut Font, name: &str, source: &Font) -> Result<()> {
    let missing = || EngineError::Disabled("edit.undo".into(), format!("the history holds no glyph `{name}` to put back"));
    let glyph = source.glyph(name).map(|glyph| Glyph::clone(glyph)).ok_or_else(missing)?;
    *font.glyph_mut(name)? = glyph;
    Ok(())
}

fn gone() -> EngineError {
    EngineError::Internal("the step is no longer in the history".into())
}

/// Whether the event at `index` is taken back for `of` with all it changed, not as the glyph's drawing alone. For an
/// entry that took a step back this is how it did, so that Redo goes the same way.
fn goes_whole(reading: &Reading, of: Of, index: usize) -> Result<bool> {
    if reading.moved_files(index)? {
        return Ok(true);
    }
    let entry = reading.event(index)?.entry;
    let source = match &entry.takes_back {
        // Taken back for the whole font, a glyph that brings it back takes its own part.
        Some(t) if t.glyph.is_none() && matches!(of, Of::Glyph(_)) => {
            let step = reading.events.iter().find(|event| event.entry.step == t.step && event.entry.takes_back.is_none());
            step.ok_or_else(gone)?.entry
        }
        Some(t) => return Ok(t.whole),
        None => entry,
    };
    Ok(matches!(of, Of::Font) || is_whole(source) || !same_names(&*reading.was(index)?, &*reading.after(index)?))
}

/// The font with what the event at `index` changed put back as it was before it, for `of` alone; `None` when that
/// cannot be done without taking other work with it.
fn restored(reading: &Reading, of: Of, own: &Own, index: usize) -> Result<Option<Font>> {
    let event = reading.event(index)?;
    let (entry, current) = (event.entry, &reading.doc.font);
    let (want, had) = reading.beside(index)?;
    let (want, had) = (&*want, &*had);
    let out = match of {
        Of::Font => reapply(reading.doc, current, want, had, true),
        Of::Glyph(glyph) if goes_whole(reading, of, index)? => {
            // Only kerning, guides and the glyph itself: never a step that changed which glyphs there are, and no
            // glyph renamed since.
            let before = &own.seen.get(index).ok_or_else(gone)?.before;
            // A step that names no glyph is this one's only when no glyph's drawing changed. Redo was allowed when the
            // step was taken back.
            let taken_for_all = event.back || entry.takes_back.as_ref().is_some_and(|t| t.glyph.is_none());
            let allowed = if taken_for_all && reading.moved_files(index)? {
                // What the step changed in other glyphs would come along.
                event.takes().and_then(|step| reading.ledger().steps.get(&step).map(Vec::len)).is_none_or(|glyphs| glyphs <= 1)
            } else {
                event.back
                    || entry.takes_back.is_some()
                    || same_names(want, had)
                        && entry.made_in.as_ref().is_none_or(|g| g == before)
                        && entry.direct.iter().all(|d| d == glyph)
                        && (!entry.direct.is_empty() || same_glyphs(want, had))
                        && entry.includes.is_empty()
                        && entry.filters.is_none()
            };
            let alone = allowed && reading.renames_from(index).is_empty();
            if alone { reapply(reading.doc, current, want, had, true) } else { None }
        }
        Of::Glyph(glyph) => put_back(reading, &[glyph], index)?,
    };
    Ok(out)
}

/// The font with each of `glyphs` put back as it was before the event at `index`, which changed nothing else but what followed;
/// `None` as for [`restored`].
fn restored_glyphs<S: AsRef<str>>(reading: &Reading, glyphs: &[S], index: usize) -> Result<Option<Font>> {
    let (want, had) = (reading.was(index)?, reading.after(index)?);
    if reading.moved_files(index)? || !same_names(&want, &had) {
        let (want, had) = reading.beside(index)?;
        return Ok(reapply(reading.doc, &reading.doc.font, &want, &had, true));
    }
    put_back(reading, glyphs, index)
}

/// The font with each of `glyphs`, by their names now, put back as it was before the event at `index`, and with what the step
/// changed besides glyphs ([`put_parts_back`]). The files of their images come along, as the font may have been saved in another format
/// since; `None` when there is no place for one.
fn put_back<S: AsRef<str>>(reading: &Reading, glyphs: &[S], index: usize) -> Result<Option<Font>> {
    let current = &reading.doc.font;
    let want = named_as_in(current, &reading.was(index)?, &reading.renames_from(index))?;
    let mut out = Font::clone(current);
    let Some(()) = with_glyphs_and_files_of(reading.doc, &mut out, glyphs.iter().map(AsRef::as_ref), &want)? else { return Ok(None) };
    // What came along for the drawing that goes away now.
    let named = glyphs.iter().filter_map(|glyph| current.glyph(glyph.as_ref())).flat_map(|glyph| crate::image_carry::stored(current, glyph));
    let came: Vec<String> = named.map(|(_, key)| key).filter(|key| !want.files.0.contains_key(key)).collect();
    crate::links::drop_unused(&mut out, &came);
    put_parts_back(reading, &mut out, glyphs, index)?;
    Ok(Some(out))
}

/// Puts back in `out` what a step that is not font-wide ([`is_whole`]) changed besides glyphs: the links of global guides and metric
/// lines follow the nodes of a glyph that got other places. The links to the nodes of `glyphs` go with them, the rest goes once
/// nothing of the step stands and comes once all of it does, each part where it still is as it was left.
fn put_parts_back<S: AsRef<str>>(reading: &Reading, out: &mut Font, glyphs: &[S], index: usize) -> Result<()> {
    let event = reading.event(index)?;
    let back = event.is_step() || event.entry.takes_back.as_ref().is_some_and(|t| t.redo);
    let step = event.takes().unwrap_or(event.entry.step);
    // The step itself may have been dropped from the history.
    let made = reading.events.iter().position(|event| event.is_step() && event.entry.step == step).unwrap_or(index);
    let (was, after) = (reading.was(made)?, reading.after(made)?);
    let (want, had) = if back || made == index { (was, after) } else { (after, was) };
    if is_whole(reading.event(made)?.entry) || !parts_differ(&want, &had) {
        return Ok(());
    }
    glyphs.iter().try_for_each(|glyph| with_links_to(out, glyph.as_ref(), &want, &had))?;
    let mut now = reading.ledger();
    glyphs.iter().for_each(|glyph| now.take(step, Some(&glyph.as_ref().to_string()), !back, reading.events.len()));
    let (standing, all) = (now.standing(step).len(), now.steps.get(&step).map_or(0, Vec::len));
    if standing == if back { 0 } else { all } {
        with_parts_of(out, &want, &had);
    }
    Ok(())
}

/// The links `now` with those that are `of` one glyph as in `want`; `None` where they are the same in `had`, or changed since.
fn relinked<T: Clone + PartialEq>(now: &[T], want: &[T], had: &[T], of: impl Fn(&T) -> bool) -> Option<Vec<T>> {
    let pick = |links: &[T]| links.iter().filter(|link| of(link)).cloned().collect::<Vec<T>>();
    let (want, had) = (pick(want), pick(had));
    if want == had || pick(now) != had {
        return None;
    }
    let mut want = want.into_iter();
    let mut out: Vec<T> = now.iter().filter_map(|link| if of(link) { want.next() } else { Some(link.clone()) }).collect();
    out.extend(want);
    Some(out)
}

/// Gives the global guides and metric lines of `out` their links to the nodes of `glyph` as in `want`, where they are as in `had`.
fn with_links_to(out: &mut Font, glyph: &str, want: &Font, had: &Font) -> Result<()> {
    if same(&want.masters, &had.masters) {
        return Ok(());
    }
    let of = |link: &Link| link.glyph.as_deref() == Some(glyph);
    for master in Arc::make_mut(&mut out.masters) {
        let same_one = |font: &Font| font.masters.iter().find(|one| one.id == master.id).cloned();
        let (Some(want), Some(had)) = (same_one(want), same_one(had)) else { continue };
        for guide in &mut master.guides {
            let links = |master: &Master| master.guides.iter().find(|one| one.id == guide.id).map(guide_data::links);
            if let (Some(want), Some(had)) = (links(&want), links(&had))
                && let Some(links) = relinked(&guide_data::links(guide), &want, &had, of)
            {
                guide_data::set_links(guide, &links).map_err(EngineError::Internal)?;
            }
        }
        let lines = guide_data::line_links;
        if let Some(links) = relinked(&lines(master), &lines(&want), &lines(&had), |(_, link)| of(link)) {
            guide_data::set_line_links(master, &links).map_err(EngineError::Internal)?;
        }
    }
    Ok(())
}

/// Gives `out` the parts besides glyphs that differ between `had` and `want` as `want` has them, where `out` has them as in `had`. The
/// format and its files stay: the glyphs that are not put back count on them.
fn with_parts_of(out: &mut Font, want: &Font, had: &Font) {
    if !same(&out.masters, &had.masters) && !same(&want.masters, &had.masters) {
        let of = |font: &Font, id: &str| font.masters.iter().find(|master| master.id == id).cloned();
        for master in Arc::make_mut(&mut out.masters) {
            let (Some(want), Some(had)) = (of(want, &master.id), of(had, &master.id)) else { continue };
            for guide in &mut master.guides {
                let of = |master: &Master| master.guides.iter().find(|one| one.id == guide.id).cloned();
                if let (Some(want), Some(had)) = (of(&want), of(&had))
                    && *guide == had
                {
                    *guide = want;
                }
            }
            if master.metric_values == had.metric_values {
                master.metric_values = want.metric_values;
            }
            if master.user_data == had.user_data {
                master.user_data = want.user_data;
            }
        }
    }
    macro_rules! plain {
        ($($part:ident),*) => {$(
            if want.$part != had.$part && out.$part == had.$part {
                out.$part = want.$part.clone();
            }
        )*};
    }
    macro_rules! shared {
        ($($part:ident),*) => {$(
            if !same(&want.$part, &had.$part) && same(&out.$part, &had.$part) {
                out.$part = Arc::clone(&want.$part);
            }
        )*};
    }
    each_part_of_any_format!(plain, shared);
    if let Some(scans) = reapply_pages(out, want, had, true) {
        out.scans = scans;
    }
}

/// Moves the redo list back into the undo list, followed by an entry for each of its steps that takes back what stood of it, as the
/// Undo did that brought it there: the font stays as it is and nothing is left that a new entry on top would drop.
fn keep_redo(s: &mut Session, at: usize) -> Result<()> {
    let doc = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?;
    let n = doc.history.redo.len();
    if n == 0 {
        return Ok(());
    }
    let (mut renamed, mut filters) = (GlyphRenames::default(), Vec::new());
    super::edit::travel(doc, n, true, &mut renamed, &mut filters);
    let first = doc.history.undo.len().saturating_sub(n);
    let live = live(doc.history.undo.iter());
    // What else is there took back or brought back steps that Undo took along with one that stood.
    let stood = |e: &&HistoryEntry| e.takes_back.is_none() && live.contains(&e.step);
    let again: Vec<HistoryEntry> = doc.history.undo.iter().skip(first).rev().filter(stood).cloned().collect();
    for e in again {
        let doc = s.documents().get(at).ok_or(EngineError::NoDocument)?;
        let before = here(doc, &e.font, e.path.as_deref());
        let of = TakeBack { step: e.step, glyph: None, redo: false, cancels: None, own_redo: false, whole: true };
        let renames = glyph_renames::reversed(&e.renames).into();
        let includes = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?.includes.swap(&e.includes);
        let filters = e.filters.as_ref().map(FilterChange::reversed);
        let take = TakeBackStep { label: e.label.clone(), of, renames, includes, filters };
        // The very font from before, nothing to follow.
        s.push_exact_take_back(at, take, Arc::clone(&before))?;
        if let Some(entry) = s.docs_mut().get_mut(at).and_then(|doc| doc.history.undo.last_mut()) {
            entry.moved_files = e.moved_files;
            if let Some(own) = &e.own {
                entry.set_own(own.reversed());
            }
        }
    }
    Ok(())
}

/// Takes back the newest step of `of` (or does the last one taken back again, when `redoing`), in the document at
/// `at`. Returns the step's label and number, the number of the new entry and whether the filters on the computer
/// are as the history has them.
fn one(s: &mut Session, at: usize, of: Of, redoing: bool) -> Result<(Arc<str>, u64, u64, bool)> {
    let id = if redoing { "edit.redo" } else { "edit.undo" };
    let refuse = |why: String| EngineError::Disabled(id.into(), why);
    keep_redo(s, at)?;
    let doc = s.documents().get(at).ok_or(EngineError::NoDocument)?;
    let place = match of {
        Of::Glyph(glyph) if doc.font.glyph(glyph).is_none() => return Err(refuse(format!("there is no glyph `{glyph}`"))),
        Of::Glyph(glyph) => format!("`{glyph}`"),
        Of::Font => "Font Info".to_string(),
    };
    let reading = Reading::new(doc);
    let own = Own::of(&reading, of);
    let (step, index, parts) = if redoing {
        let again = own.redo.last().ok_or_else(|| refuse(format!("nothing to redo in {place}")))?;
        (again.step, again.index, own.to_redo(again))
    } else {
        let index = own.next_undo(doc).ok_or_else(|| refuse(format!("nothing to undo in {place}")))?;
        let step = reading.event(index)?.entry.step;
        (step, index, own.to_undo(step))
    };
    let parts = own.free(&reading, step, parts, redoing).map_err(|other| {
        refuse(match doc.font.glyph(&other) {
            Some(_) if redoing => format!("another step comes first in `{other}`"),
            Some(_) => format!("`{other}` was changed since. Undo it in `{other}`."),
            None if other.is_empty() => "a glyph it changed is removed".to_string(),
            None => format!("there is no glyph `{other}` any more"),
        })
    })?;
    let source = reading.event(index)?.entry;
    let (label, before_step) = (source.label.clone(), reading.was(index)?);
    let (includes, filters) = (source.includes.clone(), source.filters.clone());
    let renames: Arc<[Renamed]> = match of {
        Of::Font => glyph_renames::reversed(&source.renames).into(),
        Of::Glyph(_) => Arc::default(),
    };
    let Put { glyphs, whole, restored } = put(&reading, of, &own, index, parts, redoing)?;
    let restored = restored.ok_or_else(|| refuse(format!("\"{label}\" cannot be taken back in {place} alone. Undo it on the Glyphs view.")))?;
    let after = After { reading: &reading, renames: &renames, moved: HashSet::from([step]) };
    let restored = after.settled(restored, (step, redoing), &glyphs)?;
    holds(&doc.font, &before_step, &restored)
        .map_err(|why| refuse(format!("\"{label}\" cannot be {} in {place}: {why}", if redoing { "done again" } else { "taken back" })))?;
    let includes = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?.includes.swap(&includes);
    let of = TakeBack { step, glyph: None, redo: redoing, cancels: None, own_redo: redoing, whole };
    let take = TakeBackStep { label: label.clone(), of, renames, includes, filters: filters.as_ref().map(FilterChange::reversed) };
    let entry = push_for(s, at, take, glyphs, restored, &before_step)?;
    let put = match filters {
        Some(filters) => s.put_filters_back(&[filters])?,
        None => true,
    };
    Ok((label, step, entry, put))
}

/// Makes `restored` the font with one entry for each of `glyphs`, or one for the whole step when there are none: the first has the
/// change. Returns the number of the last.
fn push_for(s: &mut Session, at: usize, mut take: TakeBackStep, glyphs: Vec<String>, restored: Font, before_step: &Arc<Font>) -> Result<u64> {
    let mut glyphs = glyphs.into_iter();
    take.of.glyph = glyphs.next();
    let (label, of) = (take.label.clone(), take.of.clone());
    let mut number = s.push_take_back(at, take, restored, before_step)?;
    for glyph in glyphs {
        let font = Arc::clone(&s.documents().get(at).ok_or(EngineError::NoDocument)?.font);
        let of = TakeBack { glyph: Some(glyph), ..of.clone() };
        let take = TakeBackStep { label: label.clone(), of, renames: Arc::default(), includes: IncludeTexts::default(), filters: None };
        number = s.push_exact_take_back(at, take, font)?;
    }
    Ok(number)
}

/// What taking back an event comes to.
struct Put {
    /// The glyphs it is taken back in, each with an entry of its own; none for all that stands of the step.
    glyphs: Vec<String>,
    /// As [`TakeBack::whole`].
    whole: bool,
    /// The font with it, or `None` when it cannot be done without taking other work along.
    restored: Option<Font>,
}

/// Takes the event at `index` back in `parts`, glyphs by their names now that `own` gave for it, or for Font Info.
fn put(reading: &Reading, of: Of, own: &Own, index: usize, parts: Vec<String>, redoing: bool) -> Result<Put> {
    match (of, parts.as_slice()) {
        (Of::Font, _) => Ok(Put { glyphs: Vec::new(), whole: goes_whole(reading, of, index)?, restored: restored(reading, of, own, index)? }),
        (Of::Glyph(letter), [one]) => {
            let theirs = (one != letter).then(|| Own::of(reading, Of::Glyph(one)));
            let of = Of::Glyph(one);
            let restored = restored(reading, of, theirs.as_ref().unwrap_or(own), index)?;
            Ok(Put { whole: goes_whole(reading, of, index)?, restored, glyphs: parts })
        }
        (Of::Glyph(_), _) => {
            let restored = restored_glyphs(reading, &parts, index)?;
            // Undo takes all that stands. Redo brings back what one Undo took, which can be less than is away.
            Ok(Put { glyphs: if redoing { parts } else { Vec::new() }, whole: !redoing, restored })
        }
    }
}

/// `edit.undo` and `edit.redo` with `glyph` or `scope`: `n` steps, all or none.
pub(super) fn step_through(s: &mut Session, at: usize, of: Of, n: usize, redoing: bool) -> Result<Value> {
    let kept = s.documents().get(at).cloned().ok_or(EngineError::NoDocument)?;
    let mut done = Vec::with_capacity(n);
    for _ in 0..n {
        match one(s, at, of, redoing) {
            Ok(one) => done.push(one),
            Err(e) => {
                if let Some(doc) = s.docs_mut().get_mut(at) {
                    *doc = kept;
                }
                return Err(e);
            }
        }
    }
    let revision = s.documents().get(at).map(|d| d.revision);
    let labels: Vec<Arc<str>> = done.iter().map(|d| d.0.clone()).collect();
    let (step, entry) = done.last().map(|d| (d.1, d.2)).ok_or_else(gone)?;
    let mut out = serde_json::Map::new();
    out.insert(if redoing { "redone" } else { "undone" }.into(), super::edit::labels_json(&labels));
    out.insert("revision".into(), json!(revision));
    out.insert("step".into(), json!(step));
    out.insert("entry".into(), json!(entry));
    if done.iter().any(|d| !d.3) {
        out.insert("filtersStay".into(), json!(true));
    }
    Ok(Value::Object(out))
}

/// The number of the newest step of the whole history that is not taken back.
pub(super) fn newest_live(doc: &DocState) -> Option<u64> {
    if !has_take_backs(doc) {
        return doc.history.undo.last().map(|e| e.step);
    }
    let live = live(doc.history.undo.iter());
    doc.history.undo.iter().rev().find(|e| live.contains(&e.step)).map(|e| e.step)
}

fn next_json(entry: &HistoryEntry, newest: Option<u64>) -> Value {
    json!({"step": entry.step, "label": entry.label.as_ref(), "whole": is_whole(entry), "newest": newest == Some(entry.step)})
}

/// The step `edit.undo` without `glyph` and `scope` would come to; `newest` is [`newest_live`].
pub(super) fn next_of_all(doc: &DocState, newest: Option<u64>) -> Value {
    let next = newest.and_then(|step| doc.history.undo.iter().rev().find(|e| e.takes_back.is_none() && e.step == step));
    next.map_or(Value::Null, |e| next_json(e, newest))
}

/// `edit.history` with `glyph` or `scope`: its steps, newest first, and what Undo and Redo would do.
pub(super) fn history(doc: &DocState, of: Of, limit: usize) -> Value {
    let reading = Reading::new(doc);
    let own = Own::of(&reading, of);
    let labels: HashMap<u64, &str> = doc.history.undo.iter().chain(&doc.history.redo).map(|e| (e.step, e.label.as_ref())).collect();
    let steps: Vec<Value> = doc
        .history
        .undo
        .iter()
        .zip(&own.seen)
        .rev()
        .filter(|(_, s)| s.changed)
        .take(limit)
        .map(|(e, _)| {
            let (all, standing) = (own.within(e.step), own.to_undo(e.step));
            let said = if all.is_empty() || standing.is_empty() { &all } else { &standing };
            let mut step = json!({"step": e.step, "label": named(&e.label, said), "takenBack": own.taken.contains(&e.step), "whole": is_whole(e)});
            if let Some(step) = step.as_object_mut() {
                if let Some(others) = names_json(&all) {
                    step.insert("in".into(), others);
                }
                if doc.history.outside.contains(&e.step) {
                    step.insert("byScript".into(), json!(true));
                }
                if own.steps.values().all(Standing::untouched) && saved_after(doc, e.step) {
                    step.insert("saved".into(), json!(true));
                }
            }
            step
        })
        .collect();
    // What Undo or Redo would change by way of `index`: the glyphs, when it can be done.
    let comes_to = |step: u64, index: usize, parts: Vec<String>, redoing: bool| {
        let parts = own.free(&reading, step, parts, redoing).ok()?;
        let Put { glyphs, restored, .. } = put(&reading, of, &own, index, parts.clone(), redoing).ok()?;
        let (font, before) = (restored?, reading.was(index).ok()?);
        let can = |font: &Font| holds(&doc.font, &before, font).is_ok();
        // What follows is worked out only where it may make the difference.
        if !can(&font) {
            let renames = if matches!(of, Of::Font) { glyph_renames::reversed(&reading.event(index).ok()?.entry.renames) } else { Vec::new() };
            let after = After { reading: &reading, renames: &renames, moved: HashSet::from([step]) };
            after.settled(font, (step, redoing), &glyphs).ok().filter(can)?;
        }
        Some(if own.within(step).is_empty() { Vec::new() } else { parts })
    };
    let newest = newest_live(doc);
    let index = own.next_undo(doc);
    let next = index.and_then(|i| doc.history.undo.get(i));
    let undoes = index.zip(next).and_then(|(i, e)| comes_to(e.step, i, own.to_undo(e.step), false));
    // While the next one can't be done again, none is.
    let redoes = own.redo.last().and_then(|again| comes_to(again.step, again.index, own.to_redo(again), true));
    let redo = own.redo.iter().rev().take(if redoes.is_some() { limit } else { 0 });
    let redo: Vec<Value> = redo
        .map(|again| {
            let others = if own.within(again.step).is_empty() { Vec::new() } else { own.to_redo(again) };
            let label = labels.get(&again.step).map(|label| named(label, &others));
            let mut json = json!({"step": again.step, "label": label, "byScript": doc.history.outside.contains(&again.step)});
            if let (Some(others), Some(json)) = (names_json(&others), json.as_object_mut()) {
                json.insert("in".into(), others);
            }
            json
        })
        .collect();
    json!({
        "document": doc.id,
        "steps": steps,
        "redo": redo,
        "newest": newest,
        "next": next.map(|e| {
            let mut json = next_json(e, newest);
            let others = if own.within(e.step).is_empty() { Vec::new() } else { own.to_undo(e.step) };
            if let (Some(names), Some(json)) = (names_json(&others), json.as_object_mut()) {
                json.insert("label".into(), json!(named(&e.label, &others)));
                json.insert("in".into(), names);
            }
            json
        }),
        "canUndo": undoes.is_some(),
        "canRedo": redoes.is_some(),
        "blocked": next.filter(|_| undoes.is_none()).map(|e| json!({"step": e.step, "label": e.label.as_ref()})),
        "dropped": doc.history.dropped,
    })
}

/// The name `label` of a step in a letter's own list: one that changed only glyphs the letter is made of says which.
fn named(label: &str, others: &[String]) -> String {
    match others {
        [] => label.to_string(),
        others if others.len() > MAX_NAMED => format!("{label} in {} glyphs", others.len()),
        others => format!("{label} in {}", others.join(", ")),
    }
}

/// Those glyphs as the answer of `edit.history` has them: a name, or a list of several.
fn names_json(others: &[String]) -> Option<Value> {
    match others {
        [] => None,
        [one] => Some(json!(one)),
        several => Some(json!(several)),
    }
}

/// Whether the font as the step `step` left it is the one in the file.
fn saved_after(doc: &DocState, step: u64) -> bool {
    let undo = &doc.history.undo;
    let Some(at) = undo.iter().rposition(|e| e.step == step) else { return false };
    match undo.get(at + 1) {
        Some(next) => Arc::ptr_eq(&next.font, &doc.saved),
        None => !doc.font_modified(),
    }
}

/// What of the steps of the whole history is taken back. A step without a font-wide change is that glyph by glyph, one with such a
/// change as one.
#[derive(Default)]
struct Ledger {
    /// A number for each glyph, which it keeps when it is renamed.
    ids: HashMap<String, usize>,
    /// The numbers of removed glyphs whose names others took, by that name, the last one taken last.
    covered: HashMap<String, Vec<usize>>,
    count: usize,
    /// The glyphs of each step; none for one with a font-wide change.
    steps: HashMap<u64, Vec<usize>>,
    /// What is taken back of each step, in which glyph, and the place of the entry that did it.
    away: HashMap<Key, usize>,
}

type Key = (u64, Option<usize>);

impl Ledger {
    fn read<'a>(entries: impl Iterator<Item = &'a HistoryEntry>) -> Self {
        Self::of(entries.map(|e| (e, false)))
    }

    /// Of the entries, or with `true` of what stands of a step that is taken back ([`Event::back`]).
    fn of<'a>(entries: impl Iterator<Item = (&'a HistoryEntry, bool)>) -> Self {
        let mut out = Self::default();
        for (i, (e, back)) in entries.enumerate() {
            let took = if back { Some((e.step, None, false)) } else { e.takes_back.as_ref().map(|t| (t.step, t.glyph.as_ref(), t.redo)) };
            match took {
                None => {
                    let glyphs = if is_whole(e) { Vec::new() } else { e.direct.iter().map(|d| out.id(d)).collect() };
                    out.steps.insert(e.step, glyphs);
                }
                Some((step, glyph, redo)) => out.take(step, glyph, redo, i),
            }
            if back {
                out.follow(&glyph_renames::reversed(&e.renames));
            } else {
                out.follow(&e.renames);
            }
        }
        out
    }

    /// The entry at `at` takes `step` back, or does it again, in `glyph` or in all it changed.
    fn take(&mut self, step: u64, glyph: Option<&String>, redo: bool, at: usize) {
        let keys: Vec<Key> = match (self.steps.get(&step), glyph) {
            (Some(glyphs), None) if !glyphs.is_empty() => glyphs.iter().map(|id| (step, Some(*id))).collect(),
            (Some(glyphs), _) if glyphs.is_empty() => vec![(step, None)],
            // The step itself may have been dropped from the history.
            (_, glyph) => vec![(step, glyph.map(|name| self.id(name)))],
        };
        for key in keys {
            if redo {
                self.away.remove(&key);
            } else {
                self.away.entry(key).or_insert(at);
            }
        }
    }

    fn id(&mut self, name: &str) -> usize {
        if let Some(id) = self.ids.get(name) {
            return *id;
        }
        self.count = self.count.saturating_add(1);
        self.ids.insert(name.to_string(), self.count);
        self.count
    }

    fn follow(&mut self, renames: &[Renamed]) {
        let renames = || renames.iter().filter(|r| r.from != r.to);
        let moved: Vec<(&String, usize)> = renames().map(|r| (&r.to, self.id(&r.from))).collect();
        for r in renames() {
            self.ids.remove(&r.from);
        }
        for (name, id) in moved {
            if let Some(gone) = self.ids.insert(name.clone(), id) {
                self.covered.entry(name.clone()).or_default().push(gone);
            }
        }
        // Undo of the rename is followed by that of the removal: the name is the removed glyph's again.
        for r in renames() {
            if !self.ids.contains_key(&r.from)
                && let Some(gone) = self.covered.get_mut(&r.from).and_then(Vec::pop)
            {
                self.ids.insert(r.from.clone(), gone);
            }
        }
    }

    /// The names now of `glyphs`; `None` when one of them is removed and another glyph has its name.
    fn names(&self, glyphs: &[usize]) -> Option<Vec<&str>> {
        let names: HashMap<usize, &str> = self.ids.iter().map(|(name, id)| (*id, name.as_str())).collect();
        glyphs.iter().map(|id| names.get(id).copied()).collect()
    }

    /// The glyphs the step changed itself, as they were called then, and whether it stands in each.
    fn standing_in<'e>(&self, entry: &'e HistoryEntry) -> HashMap<&'e str, bool> {
        let ids = self.steps.get(&entry.step).map_or(&[][..], Vec::as_slice);
        let stands = |at: usize| match ids.get(at) {
            Some(id) => !self.away.contains_key(&(entry.step, Some(*id))),
            None => self.stands(entry.step),
        };
        entry.direct.iter().enumerate().map(|(at, name)| (name.as_str(), stands(at))).collect()
    }

    fn stands(&self, step: u64) -> bool {
        match self.steps.get(&step).map(Vec::as_slice) {
            None | Some([]) => !self.away.contains_key(&(step, None)),
            Some(glyphs) => glyphs.iter().any(|id| !self.away.contains_key(&(step, Some(*id)))),
        }
    }

    /// The glyphs by number in which a step without a font-wide change stands.
    fn standing(&self, step: u64) -> Vec<usize> {
        let glyphs = self.steps.get(&step).into_iter().flatten().copied();
        glyphs.filter(|id| !self.away.contains_key(&(step, Some(*id)))).collect()
    }

    /// What is away of the steps older than `step`.
    fn away_before(&self, step: u64) -> HashSet<Key> {
        self.away.keys().filter(|key| key.0 < step).copied().collect()
    }
}

/// The steps of the whole history that are not taken back entirely, as far as `entries` say.
pub(super) fn live<'a>(entries: impl Iterator<Item = &'a HistoryEntry>) -> HashSet<u64> {
    let ledger = Ledger::read(entries);
    ledger.steps.keys().filter(|step| ledger.stands(**step)).copied().collect()
}

/// Whether any entry of the document's history takes another back; without one, Undo and Redo go down the list.
pub(super) fn has_take_backs(doc: &DocState) -> bool {
    doc.history.undo.iter().chain(&doc.history.redo).any(|e| e.takes_back.is_some())
}

/// Where the newest step that Undo without `glyph` takes is in the undo list, and whether going down the list to it is right.
pub(super) fn next_whole_undo(doc: &DocState) -> Option<(usize, bool)> {
    let now = Ledger::read(doc.history.undo.iter());
    let at = doc.history.undo.iter().rposition(|e| now.steps.contains_key(&e.step) && now.stands(e.step))?;
    let step = doc.history.undo.get(at)?.step;
    // Going down the list is right when what is taken back of older steps is the same there and here. Both readings give a glyph the
    // same number, as they begin with the same entries.
    let then = Ledger::read(doc.history.undo.iter().take(at));
    Some((at, then.away_before(step) == now.away_before(step)))
}

/// Takes away the redo entries that go with the one just done again, up to the next step that Redo does on its own.
pub(super) fn redo_the_rest(doc: &mut DocState, renamed: &mut GlyphRenames, filters: &mut Vec<FilterChange>) {
    // Doing again moves entries between the lists and leaves the two together as they are.
    let live = live(doc.history.undo.iter().chain(doc.history.redo.iter().rev()));
    while doc.history.redo.last().is_some_and(|next| next.takes_back.is_some() || !live.contains(&next.step)) {
        super::edit::travel(doc, 1, true, renamed, filters);
    }
}

/// The places of the entries that Redo without `glyph` can take away once the redo list is empty, the next one last: those by which
/// something is taken back, with no new change after them. They count in the undo list followed by the redo list, newest last.
pub(super) fn taking_back(doc: &DocState) -> Vec<usize> {
    let entries: Vec<&HistoryEntry> = doc.history.undo.iter().chain(doc.history.redo.iter().rev()).collect();
    let first = entries.iter().rposition(|e| e.takes_back.is_none()).map_or(0, |newest| newest.saturating_add(1));
    let by: BTreeSet<usize> = Ledger::read(entries.into_iter()).away.into_values().collect();
    by.range(first..).copied().collect()
}

/// The entry that Redo without `glyph` takes away while nothing is on the redo list.
pub fn newest_taking_back(doc: &DocState) -> Option<&HistoryEntry> {
    let at = taking_back(doc).pop()?;
    doc.history.undo.get(at)
}

/// Redo without `glyph` when the redo list is empty: takes away the newest entry Undo made.
pub(super) fn redo_newest(s: &mut Session, at: usize, renamed: &mut GlyphRenames, filters: &mut Vec<FilterChange>) -> Result<Arc<str>> {
    let nothing = || EngineError::Disabled("edit.redo".into(), "nothing to redo".into());
    let doc = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?;
    let index = taking_back(doc).pop().ok_or_else(nothing)?;
    if index + 1 == doc.history.undo.len() {
        let label = super::edit::travel(doc, 1, false, renamed, filters).pop().ok_or_else(nothing)?;
        doc.history.redo.pop();
        return Ok(label);
    }
    let source = doc.history.undo.get(index).ok_or_else(gone)?;
    let (number, label, t) = (source.step, source.label.clone(), source.takes_back.clone().ok_or_else(gone)?);
    let (includes, put) = (source.includes.clone(), source.filters.clone());
    let renames: Arc<[Renamed]> = glyph_renames::reversed(&source.renames).into();
    let reading = Reading::new(doc);
    let before = reading.was(index)?;
    // The glyphs that are still as this entry left them: some may have brought back their own part.
    let ledger = Ledger::read(doc.history.undo.iter());
    let mut glyphs: Vec<usize> = ledger.away.iter().filter(|(_, by)| **by == index).filter_map(|(key, _)| key.1).collect();
    glyphs.sort_unstable();
    let over_later = || EngineError::Disabled("edit.redo".into(), format!("\"{label}\" cannot be done again over the later changes"));
    let glyphs: Vec<String> = ledger.names(&glyphs).ok_or_else(over_later)?.into_iter().map(str::to_string).collect();
    let restored = if glyphs.is_empty() {
        let (before, after) = reading.beside(index)?;
        reapply(doc, &doc.font, &before, &after, true)
    } else {
        restored_glyphs(&reading, &glyphs, index)?
    };
    // A step with a font-wide change stays one entry, for the glyph it was taken back in.
    let glyphs = if glyphs.is_empty() { t.glyph.into_iter().collect() } else { glyphs };
    let after = After { reading: &reading, renames: &renames, moved: HashSet::from([t.step]) };
    let restored = after.settled(restored.ok_or_else(over_later)?, (t.step, !t.redo), &glyphs)?;
    if holds(&doc.font, &before, &restored).is_err() {
        return Err(over_later());
    }
    let doc = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?;
    let includes = doc.includes.swap(&includes);
    let of = TakeBack { step: t.step, glyph: None, redo: !t.redo, cancels: Some(number), own_redo: false, whole: t.whole };
    let take = TakeBackStep { label: label.clone(), of, renames, includes, filters: put.as_ref().map(FilterChange::reversed) };
    push_for(s, at, take, glyphs, restored, &before)?;
    filters.extend(put);
    Ok(label)
}

/// Takes back the step at `index` of the undo list while older steps stay taken back above it: what is taken back of
/// them stays so. Returns the step's label.
pub(super) fn take_whole_step(s: &mut Session, at: usize, index: usize, filters_put: &mut Vec<FilterChange>) -> Result<Arc<str>> {
    let step = s.documents().get(at).and_then(|d| d.history.undo.get(index)).ok_or_else(gone)?.step;
    keep_redo(s, at)?;
    let doc = s.documents().get(at).ok_or(EngineError::NoDocument)?;
    // Keeping the redo list may have dropped the oldest steps.
    let index = doc.history.undo.iter().position(|e| e.step == step && e.takes_back.is_none()).ok_or_else(gone)?;
    let source = doc.history.undo.get(index).ok_or_else(gone)?;
    let reading = Reading::new(doc);
    let (label, before_step) = (source.label.clone(), reading.was(index)?);
    let (includes, filters) = (source.includes.clone(), source.filters.clone());
    let refuse = || EngineError::Disabled("edit.undo".into(), format!("\"{label}\" cannot be taken back without other work going with it"));
    let now = reading.ledger();
    let standing = now.standing(step);
    let (restored, mut moved, back) = if standing.is_empty() || reading.moved_files(index)? {
        let back: Vec<Renamed> = glyph_renames::reversed(&reading.renames_from(index));
        let (restored, moved) = before_wide(&reading, index, &now, &back)?.ok_or_else(refuse)?;
        (restored, moved, back)
    } else {
        // It is the newest step that stands, so it is the newest in each of its glyphs.
        let restored = restored_glyphs(&reading, &now.names(&standing).ok_or_else(refuse)?, index)?;
        (restored.ok_or_else(refuse)?, HashSet::new(), Vec::new())
    };
    moved.insert(step);
    let restored = After { reading: &reading, renames: &back, moved }.settled(restored, (step, false), &[])?;
    if holds(&doc.font, &before_step, &restored).is_err() {
        return Err(refuse());
    }
    let renames: Arc<[Renamed]> = back.into();
    let includes = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?.includes.swap(&includes);
    let of = TakeBack { step, glyph: None, redo: false, cancels: None, own_redo: false, whole: true };
    let take = TakeBackStep { label: label.clone(), of, renames, includes, filters: filters.as_ref().map(FilterChange::reversed) };
    s.push_take_back(at, take, restored, &before_step)?;
    filters_put.extend(filters);
    Ok(label)
}

/// Replaces the glyphs called `names` in `font`, which is to be the font of `doc`, by those `source` has, and takes the files of their
/// images along that `font` lacks: into the `images/` folder of a UFO, else into the font itself. `None` when there is no place for one.
fn with_glyphs_and_files_of<'n>(doc: &DocState, font: &mut Font, names: impl Iterator<Item = &'n str>, source: &Font) -> Result<Option<()>> {
    use crate::image_carry::{KEYED, pictures, rename, settle, stored};
    use crate::links::{PACKED, pack};
    // A native file can hold a font that was read from a UFO. Images are not looked for in `images/` there.
    let in_ufo = glyphcraft_model::is_ufo_family(doc.file_format()) && glyphcraft_model::is_ufo_family(font.source.format);
    let mut came = Vec::new();
    for name in names {
        with_glyph_of(font, name, source)?;
        let (Some(glyph), Some(at)) = (source.glyph(name), font.glyphs.position(name)) else { return Ok(None) };
        let held = font.glyph(name).map(|glyph| stored(font, glyph)).unwrap_or_default();
        let mut renames = HashMap::new();
        for (image, key) in stored(source, glyph) {
            let Some(bytes) = source.files.0.get(&key) else { continue };
            let there = held.get(&image).filter(|key| in_ufo || key.starts_with(PACKED));
            if there.and_then(|key| font.files.0.get(key)) == Some(bytes) {
                continue;
            }
            let new = if in_ufo {
                format!("{KEYED}{key}")
            } else {
                let Ok(path) = pack(font, key.rsplit('/').next().unwrap_or(&key), bytes) else { return Ok(None) };
                path
            };
            renames.insert(image, new);
        }
        if !renames.is_empty() {
            rename(font, at, &renames);
            came.push(glyph);
        }
    }
    if came.is_empty() {
        return Ok(Some(()));
    }
    let left = settle(font, &source.files);
    // A file of a UFO that got no place is not among those left: its image names a file that is not there, or another one.
    let has_its_own = |glyph: &Glyph| {
        let now = font.glyph(&glyph.name).map(|now| pictures(font, now)).unwrap_or_default();
        pictures(source, glyph).iter().enumerate().all(|(i, was)| was.is_none() || now.get(i) == Some(was))
    };
    Ok((left.is_empty() && came.iter().all(|glyph| has_its_own(glyph))).then_some(()))
}

/// The font before the step at `index`, which has a font-wide change or goes with the files a save moved, with what was taken back of
/// older steps or done again since. `back` leads from the names now to those it had. With it the older steps of which something else
/// stands now than then.
fn before_wide(reading: &Reading, index: usize, now: &Ledger, back: &[Renamed]) -> Result<Option<(Font, HashSet<u64>)>> {
    let doc = reading.doc;
    let step = reading.event(index)?.entry.step;
    let then = Ledger::read(doc.history.undo.iter().take(index)).away_before(step);
    let changed: Vec<Key> = then.symmetric_difference(&now.away_before(step)).copied().collect();
    let steps: HashSet<u64> = changed.iter().map(|key| key.0).collect();
    let mut restored = Font::clone(&*reading.beside(index)?.0);
    // What entries above did to older steps besides single glyphs' drawings.
    for (above, event) in reading.events.iter().enumerate().skip(index + 1) {
        let Some(t) = event.entry.takes_back.as_ref().filter(|t| steps.contains(&t.step)) else { continue };
        let (from, to) = (reading.was(above)?, reading.after(above)?);
        if now.steps.get(&t.step).is_none_or(Vec::is_empty) || parts_differ(&from, &to) {
            let Some(with) = reapply(doc, &restored, &to, &from, false) else { return Ok(None) };
            restored = with;
        }
    }
    let glyphs: Vec<usize> = changed.iter().filter_map(|key| key.1).collect::<BTreeSet<usize>>().into_iter().collect();
    let Some(names) = now.names(&glyphs) else { return Ok(None) };
    let current = named_as_in(&restored, &doc.font, back)?;
    let mut stay = Vec::new();
    for name in names {
        let then = back.iter().find(|r| r.from == name).map_or(name, |r| &r.to);
        match (current.glyph(then).is_some(), restored.glyph(then).is_some()) {
            (true, true) => stay.push(then),
            (false, false) => {}
            _ => return Ok(None),
        }
    }
    let Some(()) = with_glyphs_and_files_of(doc, &mut restored, stay.into_iter(), &current)? else { return Ok(None) };
    Ok(Some((restored, steps)))
}
