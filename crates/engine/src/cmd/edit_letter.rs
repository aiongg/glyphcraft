//! Undo per glyph and for Font Info: which steps of the one history each has, and taking one of them back alone.
//!
//! The history stays one list of fonts. A step taken back out of turn is a new entry on top of it
//! ([`crate::step_scope::TakeBack`]), so work on other glyphs keeps its place and its Redo.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, LayerSide, Renamed, ScanPage, Shape};
use serde_json::{Value, json};

use super::*;
use crate::filter_steps::FilterChange;
use crate::glyph_renames::{self, GlyphRenames};
use crate::interp_cache::with_parts;
use crate::step_scope::{TakeBack, TakeBackStep, drawn_differently};
use crate::{DocState, EngineError, HistoryEntry};

/// The step changed more than glyphs' own content.
pub(super) fn is_whole(e: &HistoryEntry) -> bool {
    e.whole || !e.includes.is_empty() || e.filters.is_some()
}

/// The name before `renames` of the glyph called `name` after them.
fn before_renames(renames: &[Renamed], name: &str) -> String {
    renames.iter().find(|r| r.to == name).map_or_else(|| name.to_string(), |r| r.from.clone())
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
    parts: Vec<String>,
    /// The first of `parts` is the letter itself.
    itself: bool,
    /// The step was taken back as a whole.
    all: bool,
    /// The parts taken back one by one.
    alone: BTreeSet<usize>,
    /// Those still to come after another part of a step taken back as a whole was brought back.
    left: BTreeSet<usize>,
}

impl Standing {
    fn away(&self) -> BTreeSet<usize> {
        (0..self.parts.len()).filter(|part| self.is_away(*part)).collect()
    }

    fn is_away(&self, part: usize) -> bool {
        self.all || self.alone.contains(&part) || self.left.contains(&part)
    }

    /// The letter's own part decides where it has one: what is left of the others then is theirs to take back.
    fn taken(&self) -> bool {
        if self.itself { self.is_away(0) } else { self.all || (!self.parts.is_empty() && (0..self.parts.len()).all(|part| self.is_away(part))) }
    }

    fn untouched(&self) -> bool {
        !self.all && self.alone.is_empty() && self.left.is_empty()
    }

    /// Notes that `part`, or the whole step, was taken back or, when `redone`, done again. Returns the parts that came or went.
    fn note(&mut self, part: Option<usize>, redone: bool) -> BTreeSet<usize> {
        let was = self.away();
        match (part, redone) {
            (None, false) => self.all = true,
            (None, true) => {
                self.all = false;
                self.left.clear();
            }
            (Some(part), false) => {
                self.alone.insert(part);
            }
            (Some(part), true) => {
                self.alone.remove(&part);
                if std::mem::take(&mut self.all) {
                    self.left = (0..self.parts.len()).collect();
                }
                self.left.remove(&part);
            }
        }
        was.symmetric_difference(&self.away()).copied().collect()
    }

    fn names(&self, parts: &BTreeSet<usize>) -> Vec<String> {
        parts.iter().filter_map(|part| self.parts.get(*part)).cloned().collect()
    }

    fn rename(&mut self, renames: &[Renamed]) {
        for name in &mut self.parts {
            if let Some(renamed) = renames.iter().find(|r| r.from == *name) {
                name.clone_from(&renamed.to);
            }
        }
    }
}

/// An entry that took a step back and can be done again.
struct Again {
    step: u64,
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
    crate::assets::rebased(Arc::clone(font), path, doc.image_base().as_deref(), ufo)
}

/// The font the entry at `index` of the undo list replaced.
fn was(doc: &DocState, index: usize) -> Result<Arc<Font>> {
    doc.history.undo.get(index).map(|e| here(doc, &e.font, e.path.as_deref())).ok_or_else(gone)
}

/// The font the entry at `index` of the undo list led to.
fn after(doc: &DocState, index: usize) -> Arc<Font> {
    doc.history.undo.get(index + 1).map_or_else(|| Arc::clone(&doc.font), |e| here(doc, &e.font, e.path.as_deref()))
}

impl Own {
    /// Reads the undo list and then the redo list, which holds what was taken back for the whole font: it counts as taken back,
    /// as if each of its entries had one on top that does so.
    pub(super) fn of(doc: &DocState, of: Of) -> Self {
        let (undo, later) = (&doc.history.undo, &doc.history.redo);
        let now = match of {
            Of::Glyph(name) => name.to_string(),
            Of::Font => String::new(),
        };
        let see = |e: &HistoryEntry, before: String, name: &str, older: &Font, newer: &Font| {
            let changed = e.takes_back.is_none()
                && match of {
                    Of::Font => is_whole(e) && e.made_in.is_none(),
                    Of::Glyph(_) if is_whole(e) => {
                        e.made_in.as_deref() == Some(before.as_str())
                            || match (older.glyph(&before), newer.glyph(name)) {
                                (Some(a), Some(b)) => drawn_differently(a, b),
                                (a, b) => a.is_some() || b.is_some(),
                            }
                    }
                    Of::Glyph(_) => e.direct.iter().any(|d| d == name),
                };
            let parts = match of {
                Of::Glyph(_) if e.takes_back.is_none() => parts_in(doc, e, &before, changed, older),
                _ => Vec::new(),
            };
            Seen { changed: changed || !parts.is_empty(), before, parts }
        };
        let mut seen = Vec::with_capacity(undo.len().saturating_add(later.len()));
        let mut name = now.clone();
        for (i, e) in undo.iter().enumerate().rev() {
            let before = before_renames(&e.renames, &name);
            let newer = undo.get(i + 1).map_or(&doc.font, |n| &n.font);
            seen.push(see(e, before.clone(), &name, &e.font, newer));
            name = before;
        }
        seen.reverse();
        // An entry of the redo list keeps the font after it.
        let (mut name, mut older) = (now, &doc.font);
        for e in later.iter().rev() {
            let after = e.renames.iter().find(|r| r.from == name).map_or_else(|| name.clone(), |r| r.to.clone());
            seen.push(see(e, name, &after, older, &e.font));
            (name, older) = (after, &e.font);
        }
        let mut out = Self { seen: Vec::new(), steps: HashMap::new(), taken: HashSet::new(), redo: Vec::new() };
        for (i, (e, s)) in undo.iter().chain(later.iter().rev()).zip(&seen).enumerate() {
            out.follow(of, (i, e, s), false);
            out.rename(&e.renames);
        }
        // The redo list again, the way it would be taken back: the newest step first.
        for (j, e) in later.iter().enumerate() {
            let i = undo.len() + later.len() - 1 - j;
            let Some(s) = seen.get(i) else { continue };
            out.rename(&glyph_renames::reversed(&e.renames));
            out.follow(of, (i, e, s), true);
        }
        out.taken = out.steps.iter().filter(|(_, standing)| standing.taken()).map(|(step, _)| *step).collect();
        out.seen = seen;
        out
    }

    fn rename(&mut self, renames: &[Renamed]) {
        if !renames.is_empty() {
            self.steps.values_mut().for_each(|standing| standing.rename(renames));
        }
    }

    /// Goes one entry on, or `back` over it.
    fn follow(&mut self, of: Of, (i, e, s): (usize, &HistoryEntry, &Seen), back: bool) {
        let (step, glyph, redone) = match &e.takes_back {
            Some(t) => (t.step, t.glyph.as_ref(), t.redo != back),
            None if back => (e.step, None, false),
            None => {
                if s.changed {
                    // A new change ends the Redo.
                    self.redo.clear();
                    let itself = s.parts.first() == Some(&s.before);
                    self.steps.insert(e.step, Standing { parts: s.parts.clone(), itself, ..Standing::default() });
                } else {
                    self.end_redo_of(&e.direct);
                }
                return;
            }
        };
        let known = self.steps.contains_key(&step);
        let standing = self.steps.entry(step).or_default();
        let part = match (glyph, of) {
            (Some(_), Of::Font) => return,
            (None, Of::Font) if !known => return,
            (None, _) => None,
            (Some(glyph), Of::Glyph(_)) => {
                // The step itself may have been dropped from the history.
                if standing.parts.is_empty() && *glyph == s.before {
                    (standing.parts, standing.itself) = (vec![glyph.clone()], true);
                }
                let Some(part) = standing.parts.iter().position(|part| part == glyph) else { return };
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

    /// A change of `glyphs` from elsewhere ends the Redo of what was changed in them from here. The letter's own part stays.
    fn end_redo_of(&mut self, glyphs: &[String]) {
        let steps = &self.steps;
        self.redo.retain_mut(|again| {
            let Some(standing) = steps.get(&again.step) else { return true };
            let hit = |part: &usize| standing.parts.get(*part).is_some_and(|name| glyphs.contains(name));
            if !again.parts.iter().any(hit) {
                return true;
            }
            again.parts.retain(|part| standing.itself && *part == 0);
            !again.parts.is_empty()
        });
    }

    /// The glyphs by their names now that the step `step` changed, when it is this letter's only because they were changed from it.
    fn within(&self, step: u64) -> &[String] {
        self.steps.get(&step).filter(|standing| !standing.itself).map_or(&[], |standing| &standing.parts)
    }

    /// The glyphs by their names now whose part of `step` goes when the step is taken back.
    fn to_undo(&self, step: u64) -> Vec<String> {
        let Some(standing) = self.steps.get(&step) else { return Vec::new() };
        standing.names(&(0..standing.parts.len()).filter(|part| !standing.is_away(*part)).collect())
    }

    fn to_redo(&self, again: &Again) -> Vec<String> {
        self.steps.get(&again.step).map(|standing| standing.names(&again.parts)).unwrap_or_default()
    }

    /// What of `parts` of `step` can go without later work on a glyph going with it: all, or the letter's own part alone. An error
    /// names the glyph in the way where the letter has no part itself.
    fn free(&self, doc: &DocState, step: u64, mut parts: Vec<String>) -> std::result::Result<Vec<String>, String> {
        let itself = self.steps.get(&step).is_some_and(|standing| standing.itself);
        let others = parts.iter().skip(usize::from(itself));
        match others.into_iter().find(|other| doc.font.glyph(other).is_none() || changed_since(doc, other, step)) {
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
        $plain!(source, family_name, units_per_em, version_major, version_minor, axes, metrics, stems, numbers, note);
        $shared!(masters, instances, info, kerning, features, groups, display_strings, files, bitmap_strikes, extra);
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
/// has changed one of those parts since `had`: setting it would lose that change.
fn reapply(current: &Font, want: &Font, had: &Font, checked: bool) -> Option<Font> {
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
    each_part!(plain, shared);
    out.scans = reapply_pages(current, want, had, checked)?;
    if same_glyphs(want, had) {
        return Some(out);
    }
    if same_names(want, had) {
        for (w, h) in want.glyphs.as_arcs().iter().zip(had.glyphs.as_arcs()) {
            if same(w, h) {
                continue;
            }
            if checked && !current.glyph(&h.name).is_some_and(|c| c == h || !drawn_differently(c, w)) {
                return None;
            }
            *out.glyph_mut(&w.name).ok()? = Glyph::clone(w);
        }
        return Some(out);
    }
    // Glyphs were added, removed, renamed or reordered: only as long as no glyph changed since.
    if !same_glyphs(current, had) {
        return None;
    }
    out.glyphs = want.glyphs.clone();
    Some(out)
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

/// `font` with the glyph called `name` in it replaced by the one `source` has, where `renames` lead from the names of
/// `source` to those of `font`. A renamed glyph keeps the code points it has in `font`: they came with its name.
fn with_glyph_of(font: &mut Font, name: &str, source: &Font, renames: &[Renamed]) -> Result<()> {
    let mut glyph = if renames.is_empty() {
        source.glyph(name).map(|g| Glyph::clone(g))
    } else {
        // The component references follow the later renames too.
        let mut renamed = source.clone();
        let pairs: Vec<(String, String)> =
            renames.iter().filter(|r| source.glyph(&r.from).is_some()).map(|r| (r.from.clone(), r.to.clone())).collect();
        glyphcraft_model::rename_glyphs(&mut renamed, &pairs)?;
        renamed.glyph(name).map(|g| Glyph::clone(g))
    }
    .ok_or_else(|| EngineError::Disabled("edit.undo".into(), format!("the history holds no glyph `{name}` to put back")))?;
    let mut current = font.glyph_mut(name)?;
    if renames.iter().any(|r| r.to == name) {
        glyph.unicodes.clone_from(&current.unicodes);
    }
    *current = glyph;
    Ok(())
}

/// The renames of the entries from `from` on, as one.
fn renames_from(doc: &DocState, from: usize) -> Arc<[Renamed]> {
    let mut all = GlyphRenames::default();
    doc.history.undo.iter().skip(from).for_each(|e| all.add(&e.renames));
    all.pairs()
}

fn gone() -> EngineError {
    EngineError::Internal("the step is no longer in the history".into())
}

/// Whether the entry at `index` is taken back for `of` with all it changed, not as the glyph's drawing alone. For an
/// entry that took a step back this is how it did, so that Redo goes the same way.
fn goes_whole(doc: &DocState, of: Of, index: usize) -> Result<bool> {
    let entry = doc.history.undo.get(index).ok_or_else(gone)?;
    let source = match &entry.takes_back {
        // Taken back for the whole font, a glyph that brings it back takes its own part.
        Some(t) if t.glyph.is_none() && matches!(of, Of::Glyph(_)) => {
            doc.history.undo.iter().find(|e| e.step == t.step && e.takes_back.is_none()).ok_or_else(gone)?
        }
        Some(t) => return Ok(t.whole),
        None => entry,
    };
    let (want, had) = (was(doc, index)?, after(doc, index));
    Ok(matches!(of, Of::Font) || is_whole(source) || parts_differ(&want, &had) || !same_names(&want, &had))
}

/// The font with what the entry at `index` changed put back as it was before it, for `of` alone; `None` when that
/// cannot be done without taking other work with it.
fn restored(doc: &DocState, of: Of, own: &Own, index: usize) -> Result<Option<Font>> {
    let entry = doc.history.undo.get(index).ok_or_else(gone)?;
    let (want, had) = (was(doc, index)?, after(doc, index));
    let (want, had) = (&*want, &*had);
    let out = match of {
        Of::Font => reapply(&doc.font, want, had, true),
        Of::Glyph(glyph) if goes_whole(doc, of, index)? => {
            // Only kerning, guides and the glyph itself: never a step that changed which glyphs there are, and no
            // glyph renamed since.
            let before = &own.seen.get(index).ok_or_else(gone)?.before;
            // A step that names no glyph is this one's only when no glyph's drawing changed. Redo was allowed when the
            // step was taken back.
            let allowed = entry.takes_back.is_some()
                || same_names(want, had)
                    && entry.made_in.as_ref().is_none_or(|g| g == before)
                    && entry.direct.iter().all(|d| d == glyph)
                    && (!entry.direct.is_empty() || same_glyphs(want, had))
                    && entry.includes.is_empty()
                    && entry.filters.is_none();
            let alone = allowed && renames_from(doc, index).is_empty();
            if alone { reapply(&doc.font, want, had, true) } else { None }
        }
        Of::Glyph(glyph) => {
            let mut restored = Font::clone(&doc.font);
            // What it was then, put back under the name it has now.
            with_glyph_of(&mut restored, glyph, want, &renames_from(doc, index))?;
            Some(restored)
        }
    };
    Ok(out)
}

/// Moves the redo list back into the undo list, as the steps followed by entries that take each back again: the font
/// stays as it is and nothing is left that a new entry on top would drop.
fn keep_redo(s: &mut Session, at: usize) -> Result<()> {
    let doc = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?;
    let n = doc.history.redo.len();
    if n == 0 {
        return Ok(());
    }
    let (mut renamed, mut filters) = (GlyphRenames::default(), Vec::new());
    super::edit::travel(doc, n, true, &mut renamed, &mut filters);
    let first = doc.history.undo.len().saturating_sub(n);
    let again: Vec<HistoryEntry> = doc.history.undo.iter().skip(first).rev().cloned().collect();
    for e in again {
        let doc = s.documents().get(at).ok_or(EngineError::NoDocument)?;
        let before = here(doc, &e.font, e.path.as_deref());
        let of = e.takes_back.as_ref().map_or_else(
            || TakeBack { step: e.step, glyph: None, redo: false, cancels: None, own_redo: false, whole: true },
            |t| TakeBack { step: t.step, glyph: t.glyph.clone(), redo: !t.redo, cancels: None, own_redo: false, whole: t.whole },
        );
        let renames = glyph_renames::reversed(&e.renames).into();
        let includes = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?.includes.swap(&e.includes);
        let filters = e.filters.as_ref().map(FilterChange::reversed);
        let take = TakeBackStep { label: e.label.clone(), of, renames, includes, filters };
        // The very font from before, nothing to follow.
        s.push_exact_take_back(at, take, Arc::clone(&before))?;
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
    let own = Own::of(doc, of);
    let (step, index, parts) = if redoing {
        let again = own.redo.last().ok_or_else(|| refuse(format!("nothing to redo in {place}")))?;
        (again.step, again.index, own.to_redo(again))
    } else {
        let index = own.next_undo(doc).ok_or_else(|| refuse(format!("nothing to undo in {place}")))?;
        let step = doc.history.undo.get(index).ok_or_else(gone)?.step;
        (step, index, own.to_undo(step))
    };
    let parts = own.free(doc, step, parts).map_err(|other| {
        refuse(match doc.font.glyph(&other) {
            Some(_) if redoing => format!("`{other}` was changed since"),
            Some(_) => format!("`{other}` was changed since. Undo it in `{other}`."),
            None => format!("there is no glyph `{other}` any more"),
        })
    })?;
    let source = doc.history.undo.get(index).ok_or_else(gone)?;
    let (label, before_step) = (source.label.clone(), was(doc, index)?);
    let (includes, filters) = (source.includes.clone(), source.filters.clone());
    let renames: Arc<[Renamed]> = match of {
        Of::Font => glyph_renames::reversed(&source.renames).into(),
        Of::Glyph(_) => Arc::default(),
    };
    let Put { glyph, whole, restored } = put(doc, of, &own, index, &parts)?;
    let restored = restored.ok_or_else(|| refuse(format!("\"{label}\" cannot be taken back in {place} alone. Undo it on the Glyphs view.")))?;
    holds(&doc.font, &before_step, &restored)
        .map_err(|why| refuse(format!("\"{label}\" cannot be {} in {place}: {why}", if redoing { "done again" } else { "taken back" })))?;
    let includes = s.docs_mut().get_mut(at).ok_or(EngineError::NoDocument)?.includes.swap(&includes);
    let take = TakeBackStep {
        label: label.clone(),
        of: TakeBack { step, glyph, redo: redoing, cancels: None, own_redo: redoing, whole },
        renames,
        includes,
        filters: filters.as_ref().map(FilterChange::reversed),
    };
    let entry = s.push_take_back(at, take, restored, &before_step)?;
    let put = match filters {
        Some(filters) => s.put_filters_back(&[filters])?,
        None => true,
    };
    Ok((label, step, entry, put))
}

/// Whether `glyph` itself has a change newer than `step` that stands: putting back the older drawing would take it along.
fn changed_since(doc: &DocState, glyph: &str, step: u64) -> bool {
    let own = Own::of(doc, Of::Glyph(glyph));
    own.steps.iter().any(|(newer, standing)| *newer > step && standing.itself && !standing.taken())
}

/// What taking back an entry comes to.
struct Put {
    /// The glyph it is taken back in; `None` for all the step changed.
    glyph: Option<String>,
    /// As [`TakeBack::whole`].
    whole: bool,
    /// The font with it, or `None` when it cannot be done without taking other work along.
    restored: Option<Font>,
}

/// Takes the entry at `index` back in `parts`, glyphs by their names now that `own` gave for it, or for Font Info.
fn put(doc: &DocState, of: Of, own: &Own, index: usize, parts: &[String]) -> Result<Put> {
    match (of, parts) {
        (Of::Font, _) => Ok(Put { glyph: None, whole: goes_whole(doc, of, index)?, restored: restored(doc, of, own, index)? }),
        (Of::Glyph(letter), [one]) => {
            let theirs = (one != letter).then(|| Own::of(doc, Of::Glyph(one)));
            let of = Of::Glyph(one);
            let restored = restored(doc, of, theirs.as_ref().unwrap_or(own), index)?;
            Ok(Put { glyph: Some(one.clone()), whole: goes_whole(doc, of, index)?, restored })
        }
        // All of the step that still stands, or all that was taken back with it.
        (Of::Glyph(_), _) => {
            let (want, had) = (was(doc, index)?, after(doc, index));
            let restored = if parts_differ(&want, &had) || !same_names(&want, &had) {
                reapply(&doc.font, &want, &had, true)
            } else {
                let renames = renames_from(doc, index);
                let mut restored = Font::clone(&doc.font);
                for glyph in parts {
                    with_glyph_of(&mut restored, glyph, &want, &renames)?;
                }
                Some(restored)
            };
            Ok(Put { glyph: None, whole: true, restored })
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
    next_whole_undo(doc).and_then(|(at, _)| doc.history.undo.get(at)).map(|e| e.step)
}

fn next_json(entry: &HistoryEntry, newest: Option<u64>) -> Value {
    json!({"step": entry.step, "label": entry.label.as_ref(), "whole": is_whole(entry), "newest": newest == Some(entry.step)})
}

/// The step `edit.undo` without `glyph` and `scope` would come to.
pub(super) fn next_of_all(doc: &DocState) -> Value {
    let newest = newest_live(doc);
    let next = newest.and_then(|step| doc.history.undo.iter().rev().find(|e| e.takes_back.is_none() && e.step == step));
    next.map_or(Value::Null, |e| next_json(e, newest))
}

/// `edit.history` with `glyph` or `scope`: its steps, newest first, and what Undo and Redo would do.
pub(super) fn history(doc: &DocState, of: Of, limit: usize) -> Value {
    let own = Own::of(doc, of);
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
            let mut step =
                json!({"step": e.step, "label": named(&own, e.step, &e.label), "takenBack": own.taken.contains(&e.step), "whole": is_whole(e)});
            if let Some(step) = step.as_object_mut() {
                if let Some(others) = within_json(&own, e.step) {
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
    let redo = own.redo.iter().rev().take(limit);
    let redo: Vec<Value> = redo
        .map(|Again { step, .. }| {
            let label = labels.get(step).map(|label| named(&own, *step, label));
            let mut json = json!({"step": step, "label": label, "byScript": doc.history.outside.contains(step)});
            if let (Some(others), Some(json)) = (within_json(&own, *step), json.as_object_mut()) {
                json.insert("in".into(), others);
            }
            json
        })
        .collect();
    let index = own.next_undo(doc);
    let next = index.and_then(|i| doc.history.undo.get(i));
    let possible = index.zip(next).is_some_and(|(i, e)| {
        let Ok(parts) = own.free(doc, e.step, own.to_undo(e.step)) else { return false };
        let Ok(Put { restored: Some(font), .. }) = put(doc, of, &own, i, &parts) else { return false };
        was(doc, i).is_ok_and(|want| holds(&doc.font, &want, &font).is_ok())
    });
    json!({
        "document": doc.id,
        "steps": steps,
        "redo": redo,
        "newest": newest_live(doc),
        "next": next.map(|e| {
            let mut json = next_json(e, newest_live(doc));
            if let (Some(others), Some(json)) = (within_json(&own, e.step), json.as_object_mut()) {
                json.insert("label".into(), json!(named(&own, e.step, &e.label)));
                json.insert("in".into(), others);
            }
            json
        }),
        "canUndo": possible,
        "canRedo": !own.redo.is_empty(),
        "blocked": next.filter(|_| !possible).map(|e| json!({"step": e.step, "label": e.label.as_ref()})),
        "dropped": doc.history.dropped,
    })
}

/// The name `label` of a step in a letter's own list: one that changed only glyphs the letter is made of says which.
fn named(own: &Own, step: u64, label: &str) -> String {
    match own.within(step) {
        [] => label.to_string(),
        others if others.len() > MAX_NAMED => format!("{label} in {} glyphs", others.len()),
        others => format!("{label} in {}", others.join(", ")),
    }
}

/// Those glyphs as the answer of `edit.history` has them: a name, or a list of several.
fn within_json(own: &Own, step: u64) -> Option<Value> {
    match own.within(step) {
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

/// Every glyph name of a history under the name it had first, so that a renamed glyph stays one.
#[derive(Default)]
struct Names(HashMap<String, String>);

impl Names {
    fn first<'a>(&'a self, name: &'a str) -> &'a str {
        self.0.get(name).map_or(name, String::as_str)
    }

    fn follow(&mut self, renames: &[Renamed]) {
        let moved: Vec<(String, String)> = renames.iter().map(|r| (r.to.clone(), self.first(&r.from).to_string())).collect();
        renames.iter().for_each(|r| {
            self.0.remove(&r.from);
        });
        self.0.extend(moved);
    }

    /// The name now of the glyph first called `first`.
    fn now<'a>(&'a self, first: &'a str) -> &'a str {
        self.0.iter().find(|(_, f)| *f == first).map_or(first, |(now, _)| now.as_str())
    }
}

/// The parts of steps that are taken back after `entries`: a step's number, with a glyph's first name or `None` for
/// the whole step.
fn cancelled<'a>(entries: impl Iterator<Item = &'a HistoryEntry>) -> (HashSet<(u64, Option<String>)>, Names) {
    let (mut out, mut names) = (HashSet::new(), Names::default());
    // The glyphs of each step, and those left taken back when one glyph brought back its part of a step taken back whole.
    let mut glyphs: HashMap<u64, Vec<String>> = HashMap::new();
    let mut left: HashSet<(u64, Option<String>)> = HashSet::new();
    for e in entries {
        let glyph = e.takes_back.as_ref().and_then(|t| t.glyph.as_deref()).map(|g| names.first(g).to_string());
        names.follow(&e.renames);
        let Some(t) = &e.takes_back else {
            glyphs.insert(e.step, e.direct.iter().map(|d| names.first(d).to_string()).collect());
            continue;
        };
        let step = t.step;
        if !t.redo {
            out.insert((step, glyph));
        } else if glyph.is_none() {
            out.remove(&(step, None));
            left.retain(|key| key.0 != step || !out.remove(key));
        } else {
            out.remove(&(step, glyph.clone()));
            left.remove(&(step, glyph.clone()));
            if out.remove(&(step, None)) && !t.whole {
                for other in glyphs.get(&step).into_iter().flatten().filter(|other| glyph.as_ref() != Some(*other)) {
                    // One that was taken back alone before stays so.
                    if out.insert((step, Some(other.clone()))) {
                        left.insert((step, Some(other.clone())));
                    }
                }
            }
        }
    }
    (out, names)
}

/// The steps of the whole history that are not taken back entirely, as far as `entries` say.
pub(super) fn live<'a>(entries: impl Iterator<Item = &'a HistoryEntry> + Clone) -> HashSet<u64> {
    let (cancelled, _) = cancelled(entries.clone());
    let mut names = Names::default();
    let mut out = HashSet::new();
    for e in entries {
        names.follow(&e.renames);
        if e.takes_back.is_some() || cancelled.contains(&(e.step, None)) {
            continue;
        }
        let taken = |glyph: &str| cancelled.contains(&(e.step, Some(names.first(glyph).to_string())));
        // A step with a font-wide change is taken back in the letter it was made in with all it changed.
        let stands = if is_whole(e) || e.direct.is_empty() { !e.made_in.as_deref().is_some_and(taken) } else { e.direct.iter().any(|d| !taken(d)) };
        if stands {
            out.insert(e.step);
        }
    }
    out
}

/// Whether any entry of the document's history takes another back; without one, Undo and Redo go down the list.
pub(super) fn has_take_backs(doc: &DocState) -> bool {
    doc.history.undo.iter().chain(&doc.history.redo).any(|e| e.takes_back.is_some())
}

/// Where the newest step that Undo without `glyph` takes is in the undo list, and whether every entry above it takes
/// back that step or a newer one, so that going down the list to it is right.
pub(super) fn next_whole_undo(doc: &DocState) -> Option<(usize, bool)> {
    let live = live(doc.history.undo.iter());
    let at = doc.history.undo.iter().rposition(|e| live.contains(&e.step))?;
    let step = doc.history.undo.get(at)?.step;
    // Going down the list is right when what is taken back of older steps is the same there and here.
    let (then, _) = cancelled(doc.history.undo.iter().take(at));
    let (now, _) = cancelled(doc.history.undo.iter());
    let clean = then.symmetric_difference(&now).all(|(older, _)| *older >= step);
    Some((at, clean))
}

/// Takes away the redo entries that go with the one just done again, up to the next step that Redo does on its own.
pub(super) fn redo_the_rest(doc: &mut DocState, renamed: &mut GlyphRenames, filters: &mut Vec<FilterChange>) {
    // Doing again moves entries between the lists and leaves the two together as they are.
    let live = live(doc.history.undo.iter().chain(doc.history.redo.iter().rev()));
    while doc.history.redo.last().is_some_and(|next| next.takes_back.is_some() || !live.contains(&next.step)) {
        super::edit::travel(doc, 1, true, renamed, filters);
    }
}

/// The places of the entries that Redo without `glyph` can take away once the redo list is empty, the next one last: those
/// that Undo made, with no new change after them. They count in the undo list followed by the redo list, newest last.
pub(super) fn taking_back(doc: &DocState) -> Vec<usize> {
    let all = || doc.history.undo.iter().chain(doc.history.redo.iter().rev());
    let entries: Vec<&HistoryEntry> = all().collect();
    let mut stack: Vec<usize> = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        let Some(t) = &e.takes_back else {
            stack.clear();
            continue;
        };
        let entry = |i: &usize| entries.get(*i);
        if let Some(cancels) = t.cancels {
            stack.retain(|i| entry(i).is_some_and(|e| e.step != cancels));
        } else if t.own_redo {
            // What took the step back is done with.
            stack.retain(|i| entry(i).and_then(|e| e.takes_back.as_ref()).is_none_or(|b| b.step != t.step || b.glyph != t.glyph));
        } else {
            stack.push(i);
        }
    }
    // A step that the glyphs brought back one by one is all there again.
    let (away, _) = cancelled(all());
    let steps: HashSet<u64> = away.into_iter().map(|key| key.0).collect();
    stack.retain(|i| entries.get(*i).and_then(|e| e.takes_back.as_ref()).is_some_and(|t| t.redo || steps.contains(&t.step)));
    stack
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
    let before = was(doc, index)?;
    // Letters that brought back their own part of a step taken back for all: only the others are still to come.
    let (away, names) = cancelled(doc.history.undo.iter());
    let split = t.glyph.is_none() && !away.contains(&(t.step, None));
    let left: Vec<&str> = away.iter().filter(|key| split && key.0 == t.step).filter_map(|key| key.1.as_deref()).map(|g| names.now(g)).collect();
    // The way the step was taken back: a glyph's drawing alone, or all of it.
    let restored = match t.glyph.as_deref().filter(|_| !t.whole) {
        None if !left.is_empty() => {
            let mut restored = Font::clone(&doc.font);
            let since = renames_from(doc, index);
            for glyph in left {
                with_glyph_of(&mut restored, glyph, &before, &since)?;
            }
            Some(restored)
        }
        Some(glyph) => {
            let mut restored = Font::clone(&doc.font);
            with_glyph_of(&mut restored, glyph, &before, &renames_from(doc, index))?;
            Some(restored)
        }
        None => reapply(&doc.font, &before, &after(doc, index), true),
    };
    let restored = restored
        .filter(|restored| holds(&doc.font, &before, restored).is_ok())
        .ok_or_else(|| EngineError::Disabled("edit.redo".into(), format!("\"{label}\" cannot be done again over the later changes")))?;
    let includes = doc.includes.swap(&includes);
    let of = TakeBack { step: t.step, glyph: t.glyph, redo: !t.redo, cancels: Some(number), own_redo: false, whole: t.whole };
    let take = TakeBackStep { label: label.clone(), of, renames, includes, filters: put.as_ref().map(FilterChange::reversed) };
    s.push_take_back(at, take, restored, &before)?;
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
    let (label, before_step) = (source.label.clone(), was(doc, index)?);
    let (includes, filters) = (source.includes.clone(), source.filters.clone());
    let since = renames_from(doc, index);
    let back: Vec<Renamed> = glyph_renames::reversed(&since);
    let (then, _) = cancelled(doc.history.undo.iter().take(index));
    let (now, names) = cancelled(doc.history.undo.iter());
    let changed: Vec<&(u64, Option<String>)> = then.symmetric_difference(&now).filter(|(older, _)| *older < step).collect();
    let refuse = || EngineError::Disabled("edit.undo".into(), format!("\"{label}\" cannot be taken back without other work going with it"));
    let mut restored = Font::clone(&before_step);
    // What entries above did to older steps besides single glyphs' drawings.
    for (above, e) in doc.history.undo.iter().enumerate().skip(index + 1) {
        let Some(t) = e.takes_back.as_ref().filter(|t| t.step < step && changed.iter().any(|c| c.0 == t.step)) else { continue };
        let (from, to) = (was(doc, above)?, after(doc, above));
        if t.glyph.is_none() || parts_differ(&from, &to) {
            restored = reapply(&restored, &to, &from, false).ok_or_else(refuse)?;
        }
    }
    for first in changed.iter().filter_map(|c| c.1.as_deref()) {
        let name = names.now(first);
        let then = before_renames(&since, name);
        if doc.font.glyph(name).is_some() && restored.glyph(&then).is_some() {
            with_glyph_of(&mut restored, &then, &doc.font, &back)?;
        }
    }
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
