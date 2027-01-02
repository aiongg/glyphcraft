//! GlyphCraft engine (L5): a [`Session`] of open fonts, their undo history, and the command
//! registry. **Every user-visible action is a command** ([`cmd::CommandSpec`]): the UI, the CLI,
//! the control channel and the MCP server all call [`Session::execute`] with a command id and JSON
//! parameters, and get JSON back.
//!
//! Three properties hold for every command, and `tests/engine/command_sweep.rs` checks them:
//! - it never panics, whatever the parameters and the document state;
//! - when it returns `Err`, the session is exactly as it was before the call;
//! - when it returns `Ok`, every open font still passes [`glyphcraft_model::Font::check`].
//!
//! How they are kept: fonts change only through [`Session::edit`], which works on a copy and
//! swaps it in after the checks pass; around that, [`Session::execute`] snapshots the session
//! before a command that is not a query and restores it on any error or internal failure. A
//! command that calls other commands and ignores an inner error keeps the inner successes: the
//! outer command decides what its transaction is.
//!
//! A locked glyph refuses every edit of its drawing (decision 0004 item 7): [`Session::edit`]
//! rejects a change to the layers or metrics keys of a glyph that was locked, and taking its lock
//! off, whichever command makes it (`locks`); [`check_unlocked`] lets a command refuse early with
//! the same message.
//!
//! A drag or a dialog preview is one *interaction* ([`Session::begin`], [`Session::preview`],
//! [`Session::commit`], [`Session::cancel`]): previews run on the snapshot taken at the start
//! without history, and the commit makes one undo step and one journal entry.
#![forbid(unsafe_code)]

pub mod agent_rules;
pub mod assets;
pub mod astray;
pub mod base_groups;
pub mod beside;
pub mod carried_on;
pub mod changes;
pub mod cmd;
pub mod color_drawing;
pub mod crash_reports;
pub mod detached;
pub mod dialog;
pub mod dimension_cuts;
pub mod doc_ref;
pub mod edit_tabs;
pub mod events;
pub mod export_steps;
pub mod extension_index;
pub mod extensions;
pub mod external_autohint;
pub mod feature_state;
pub mod file_access;
pub mod filter_steps;
pub mod finished;
mod first_thing;
pub mod folder_save;
pub mod font_changes;
pub mod font_record;
pub mod glyph_changes;
pub mod glyph_data;
pub mod glyph_renames;
pub mod held_texts;
pub mod help;
pub mod image_carry;
pub mod include_files;
pub mod interp_cache;
pub mod io;
pub mod joined_letters;
pub mod kept_files;
pub mod kept_pages;
pub mod linked;
pub mod links;
pub mod locks;
pub mod log;
pub mod macros;
pub mod other_font;
pub mod own_fonts;
pub mod own_pictures;
pub mod preview_font;
pub mod preview_shapers;
pub mod project;
pub mod proposals;
pub mod recovery;
pub mod save_beside;
pub mod scan_view;
pub mod selection_targets;
pub mod shortcuts;
pub mod slots;
pub mod spaced;
pub mod spacing_state;
pub mod stated_placement;
pub mod stem_width;
pub mod step_names;
pub mod step_scope;
pub mod tabs;
pub mod text_session;
pub mod undo_steps;
#[cfg(not(target_arch = "wasm32"))]
pub mod versions;
pub mod view_state;

pub use cmd::metrics_keys::KeyInterp;
pub use cmd::{CommandInfo, CommandSpec, command_specs, find_command};
pub use detached::Detached;
pub use glyphcraft_color as color;
pub use glyphcraft_compile as compile;
/// The thread limit of the compiler's per-glyph stages.
pub use glyphcraft_compile::parallel;
pub use glyphcraft_components as components;
pub use glyphcraft_container as container;
pub use glyphcraft_engine_core::{
    Clock, EngineError, Result, check_unlocked, clock, crash, guard, language_list, params, params_doc, sample_strings, settings, word_lists, work,
};
pub use glyphcraft_fea as fea;
pub use glyphcraft_features as features;
pub use glyphcraft_fontinfo as fontinfo;
pub use glyphcraft_format as format;
pub use glyphcraft_hinting as hinting;
pub use glyphcraft_imagery as imagery;
pub use glyphcraft_interp as interp;
pub use glyphcraft_model as model;
pub use glyphcraft_pathops as pathops;
pub use glyphcraft_plugins as plugins;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glyphcraft_hinting::{RemapReport, Renumbered, Upkeep};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, LayerSide, PropsCache, Renamed};
use serde_json::{Value, json};

use font_changes::{ChangeKind, FontChange};
use glyph_renames::{GlyphRenames, SinceSaved};
use locks::{Lock, PathRule, Reach};
use undo_steps::StepChange;

/// The extension traits through which the command areas reach their state on a [`Session`] or a
/// [`DocState`] ([`slots`]): `use glyphcraft_engine::prelude::*;`.
pub mod prelude {
    pub use crate::feature_state::SessionFeaturesExt;
    pub use crate::interp_cache::SessionInterpExt;
    pub use crate::spacing_state::SessionSpacingExt;
    pub use crate::text_session::SessionTextExt;
}

/// Most undo steps kept per document. A step is a pointer to the font as it was (glyphs it shares
/// with its neighbours are not copied) plus a label.
pub const UNDO_LIMIT: usize = 10_000;
/// Most bytes, by [`HistoryEntry::approx_bytes`], one document's undo and redo steps may hold
/// beyond what the current font shares; past it the oldest steps are dropped.
pub const UNDO_BYTES: usize = 1 << 30;
/// What a step is counted to hold besides its own glyphs: the label, the font's other parts.
const STEP_OVERHEAD_BYTES: usize = 4 * 1024;
/// Most journal entries kept; older ones are dropped.
pub const JOURNAL_LIMIT: usize = 10_000;
/// How deeply commands may call other commands.
pub const MAX_DEPTH: u32 = 16;

/// Glyphs by the number of their document and their name.
type PutBack = std::collections::HashSet<(u64, String)>;

/// `new` with the automatic layers, anchor expressions and composites that follow its changes
/// since `old` brought up to date (`glyphcraft_components::expressions::follow_changes`, which
/// ends in `glyphcraft_components::metrics::realign`), then the marks of letters that were spaced ([`spaced`]), checked as every
/// edit is; `None` when nothing changes. `what` names the command or interaction in the error; `doc` is the document's number and
/// `data` its glyph data. Linked metrics wait for Update Metrics, whatever happens to what they are linked to. The glyphs
/// that follow get `stamp` as their last change, as edited glyphs do, and what is made anew in them its numbers from `ids`.
/// What names nodes follows them ([`follow_nodes`]). `put_back` is the glyphs the command put back as they were saved, whose
/// marks are the saved ones; `None` when all of `new` is an earlier state.
fn realigned(
    what: &str,
    old: &Arc<Font>,
    new: &Arc<Font>,
    data: &GlyphData,
    doc: u64,
    ids: &mut glyphcraft_model::Ids,
    stamp: Option<&str>,
    upkeep: &mut Upkeep,
    put_back: Option<&PutBack>,
) -> Result<Option<Arc<Font>>> {
    if Arc::ptr_eq(old, new) {
        return Ok(None);
    }
    let mut next = glyphcraft_components::expressions::follow_changes(old, Font::clone(new), data)
        .map_err(|e| EngineError::Disabled(what.to_string(), format!("the composites that follow this change cannot be aligned: {e}")))?;
    // Taking a step back sets no sides: which letters were spaced is what the history holds.
    if let Some(put_back) = put_back {
        spaced::mark(old, &mut next, data, &|glyph| put_back.contains(&(doc, glyph.to_string())));
    }
    if next.same_as(new) {
        return Ok(None);
    }
    ids.number(&mut next, new, &[]);
    follow_nodes(new, &mut next, &Renumbered::default(), true, upkeep);
    if let Some(stamp) = stamp
        && clock::writes_last_change(&next)
    {
        clock::stamp_changed(&mut next, new, stamp);
    }
    next.check_changed(new)?;
    Ok(Some(Arc::new(next)))
}

/// `new` with the default anchors on the parts of built letters that were first drawn since `old`
/// (`glyphcraft_components::first_places`); `None` when none were.
fn with_first_anchors(old: &Font, new: &Font, data: &GlyphData) -> Option<Font> {
    use glyphcraft_components::first_places::{drawn_now, follow_drawings};
    let drawn = drawn_now(old, new);
    if drawn.is_empty() {
        return None;
    }
    follow_drawings(old, new, data, &drawn).filter(|next| next.check_changed(new).is_ok())
}

/// What the session makes of `new`, the font a command leaves of `old`: for commands that decide by what follows from their
/// change ([`Session::realign_after`] does the same). [`Session::edit`] also has color layers follow their master layer.
pub fn followed(old: &Font, new: &Font, data: &GlyphData) -> std::result::Result<Font, glyphcraft_components::ComponentsError> {
    let new = with_first_anchors(old, new, data).unwrap_or_else(|| new.clone());
    glyphcraft_components::expressions::follow_changes(old, new, data)
}

/// A document's font before a save and after it, as the format written reads it; or before the document went back to a
/// version of its file and after it.
pub struct SavedFont {
    doc: u64,
    before: Arc<Font>,
    after: Arc<Font>,
}

/// The font whose differences from document `doc`'s are the running command's edits: `old`, the font from before the
/// command, with what `saves` made of it. A save fits the font to its format (a UFO's filter list goes to every master),
/// which moves nothing: aligned for it, the document would differ from the file just written.
fn since_saves(old: &Arc<Font>, doc: u64, saves: &[SavedFont]) -> Arc<Font> {
    let mut from = Arc::clone(old);
    for save in saves.iter().filter(|save| save.doc == doc) {
        if Arc::ptr_eq(&from, &save.before) {
            from = Arc::clone(&save.after);
            continue;
        }
        // The command edited the font before it saved it. A change of the masters or the font info reaches every
        // composite, so the save's own is taken over; the edited glyphs still count as edited.
        let masters = Arc::ptr_eq(&from.masters, &save.before.masters);
        let info = Arc::ptr_eq(&from.info, &save.before.info);
        let next = Arc::make_mut(&mut from);
        if masters {
            next.masters = Arc::clone(&save.after.masters);
        }
        if info {
            next.info = Arc::clone(&save.after.info);
        }
    }
    from
}

/// What an edit says of itself besides the font it leaves ([`Session::edit_told`]).
#[derive(Default)]
pub struct Told {
    /// Every rename the edit made.
    pub renames: Vec<Renamed>,
    /// The hints it kept on their nodes itself, the layers it put back, and whether it removes overlaps.
    pub done: Renumbered,
    /// What it removed or unlinked of the hints it kept itself.
    pub upkeep: Upkeep,
    /// The whole font is another state of the document: whatever names a node in it names the right one.
    pub stands: bool,
    /// Whether it may take the lock off a glyph.
    pub lock: Lock,
}

impl Told {
    /// Says that the edit kept the hints of the outline of `layer` on their nodes itself, with what `report` says it removed.
    pub fn hints_kept(&mut self, glyph: &str, layer: &str, report: RemapReport) {
        self.done.insert(glyph, layer, LayerSide::Foreground);
        self.upkeep.add(glyph, layer, report);
    }
}

/// Keeps what names shapes and nodes by number in `next`, which an edit made of `old`, on the same ones
/// (`glyphcraft_hinting::remap`): the hints and guide links of the layers and, with `outside`, what lies outside of them
/// ([`follow_outside`]). Both are numbered states of one document. What was removed or unlinked goes into `upkeep`.
pub fn follow_nodes(old: &Font, next: &mut Font, done: &Renumbered, outside: bool, upkeep: &mut Upkeep) {
    glyphcraft_hinting::follow_layers(old, next, done, upkeep);
    if outside {
        follow_outside(old, next, done, upkeep);
    }
}

/// [`follow_nodes`] for the global guides and metric lines of the masters, for the stored selections of the glyphs and for their
/// dimension cuts.
fn follow_outside(old: &Font, next: &mut Font, done: &Renumbered, upkeep: &mut Upkeep) {
    glyphcraft_hinting::follow_masters(old, next, done, upkeep);
    cmd::selections::follow(old, next, done);
    dimension_cuts::follow(old, next, done);
}

/// A command's result with what the hint upkeep did added as `hintUpkeep` (`removed`: one
/// message per removed TrueType instruction, corner, cap, segment, brush or set of power-guide
/// links; `unlinked`: PostScript ends turned into numbers;
/// `moved`: TrueType points moved to a node that combining paths created). A `null` result becomes an
/// object holding only the report. An array or scalar result is returned as it is and the report
/// is dropped: wrapping it in an object would change the result type its callers parse, and the
/// upkeep itself is already done and in the undo step.
fn with_hint_upkeep(v: Value, upkeep: glyphcraft_hinting::RemapReport) -> Value {
    if upkeep.is_empty() {
        return v;
    }
    let report = serde_json::json!({"removed": upkeep.removed, "unlinked": upkeep.unlinked, "moved": upkeep.moved});
    match v {
        Value::Object(mut map) => {
            map.insert("hintUpkeep".to_string(), report);
            Value::Object(map)
        }
        Value::Null => serde_json::json!({ "hintUpkeep": report }),
        other => other,
    }
}

/// Records `before`, the document at `revision`, as the step that undoes its last change, and drops the redo steps.
/// Then drops the oldest steps while the history holds more than `budget` bytes ([`History::trim_to`]) and returns
/// the message for the event log when it dropped any. `renames` are the glyphs the change renamed.
pub fn push_undo(doc: &mut DocState, label: Arc<str>, before: Arc<Font>, revision: u64, renames: Arc<[Renamed]>, budget: usize) -> Option<String> {
    push_numbered(doc, undo_steps::next_number(), label, before, revision, renames, budget)
}

/// [`push_undo`] for a step that has its number `step` already.
fn push_numbered(
    doc: &mut DocState,
    step: u64,
    label: Arc<str>,
    before: Arc<Font>,
    revision: u64,
    renames: Arc<[Renamed]>,
    budget: usize,
) -> Option<String> {
    let approx_bytes = unshared_bytes(&before, &doc.font).saturating_add(glyph_renames::approx_bytes(&renames));
    let includes = include_files::IncludeTexts::default();
    let (direct, whole, made_in, through) = doc.scope.take(&before, &doc.font);
    if !through.is_empty() {
        doc.history.through.insert(step, through.into());
    }
    doc.history.undo.push(HistoryEntry {
        step,
        label,
        font: before,
        path: doc.image_base(),
        revision,
        renames,
        one_edit: false,
        includes,
        filters: None,
        approx_bytes,
        direct,
        whole,
        takes_back: None,
        made_in,
        own: None,
        moved_files: false,
    });
    doc.steps.note(StepChange::Made(step));
    if doc.history.undo.len() > UNDO_LIMIT {
        let extra = doc.history.undo.len() - UNDO_LIMIT;
        doc.history.undo.drain(..extra);
        doc.history.dropped = doc.history.dropped.saturating_add(extra);
    }
    doc.history.redo.clear();
    let (undo, redo) = doc.history.trim_to(budget);
    let steps = |n: usize, kind: &str| if n == 1 { format!("1 {kind} step") } else { format!("{n} {kind} steps") };
    match (undo, redo) {
        (0, 0) => None,
        (n, 0) => Some(format!("{}: the oldest {} dropped to stay within the undo memory budget", doc.title, were(&steps(n, "undo"), n))),
        (n, r) => Some(format!(
            "{}: the oldest {} and {} were dropped to stay within the undo memory budget",
            doc.title,
            steps(n, "undo"),
            steps(r, "redo")
        )),
    }
}

/// Most labels of each history list `document.inspect` shows; `edit.history` lists more.
const INSPECT_HISTORY_LABELS: usize = 100;

/// The labels of the newest [`INSPECT_HISTORY_LABELS`] entries of a history list, oldest first.
fn newest_labels(list: &[HistoryEntry]) -> Vec<&str> {
    let skip = list.len().saturating_sub(INSPECT_HISTORY_LABELS);
    list.iter().skip(skip).map(|h| h.label.as_ref()).collect()
}

/// `what` followed by "was" for one, "were" for more.
fn were(what: &str, n: usize) -> String {
    if n == 1 { format!("{what} was") } else { format!("{what} were") }
}

/// A rough size of one glyph's data in memory, for the undo memory budget: 48 bytes per node,
/// 64 per shape and 256 for the rest. It bounds the worst case; it is not a measurement.
pub fn approx_bytes(g: &glyphcraft_model::Glyph) -> usize {
    let (mut nodes, mut shapes) = (0usize, 0usize);
    for layer in &g.layers {
        shapes = shapes.saturating_add(layer.shapes.len());
        for shape in &layer.shapes {
            if let glyphcraft_model::Shape::Path(path) = shape {
                nodes = nodes.saturating_add(path.nodes.len());
            }
        }
    }
    nodes.saturating_mul(48).saturating_add(shapes.saturating_mul(64)).saturating_add(256)
}

/// What a step holding `old` keeps alive that `new`, the font that replaced it, does not share: the
/// glyphs of `old` that are not the very same allocation in `new`, plus [`STEP_OVERHEAD_BYTES`].
pub fn unshared_bytes(old: &Font, new: &Font) -> usize {
    let (was, now) = (old.glyphs.as_arcs(), new.glyphs.as_arcs());
    if std::ptr::eq(was, now) {
        return STEP_OVERHEAD_BYTES;
    }
    let mut bytes = STEP_OVERHEAD_BYTES;
    for (i, g) in was.iter().enumerate() {
        let shared = match now.get(i) {
            Some(n) if Arc::ptr_eq(n, g) => true,
            Some(n) if n.name == g.name => false,
            _ => new.glyph(&g.name).is_some_and(|n| Arc::ptr_eq(n, g)),
        };
        if !shared {
            bytes = bytes.saturating_add(approx_bytes(g));
        }
    }
    bytes
}

/// One undo step: the font as it was before the change.
#[derive(Clone, Debug)]
pub struct HistoryEntry {
    /// The step's number: it keeps it when it is undone and redone, and no other step gets it ([`undo_steps`]).
    pub step: u64,
    pub label: Arc<str>,
    pub font: Arc<Font>,
    /// Where the document was saved while `font` was current ([`DocState::image_base`]). Its relative image paths start
    /// from that file's folder; undo and redo rewrite them when the document was saved into
    /// another folder since.
    pub path: Option<PathBuf>,
    /// The document's revision while `font` was current.
    pub revision: u64,
    /// The glyphs the step renamed, the name before the change first, in the undo and in the redo list alike.
    pub renames: Arc<[Renamed]>,
    /// One edit made it. A step can hold any number of them ([`Session::one_step`]), and one that takes the place of the whole
    /// font counts as many.
    pub one_edit: bool,
    /// The included files the step changed, as they were while `font` was current.
    pub includes: include_files::IncludeTexts,
    /// The filters on the computer, when the step changed them.
    pub filters: Option<filter_steps::FilterChange>,
    /// The bytes this step holds that the font which replaced it does not share ([`unshared_bytes`]), its renames' and
    /// its texts'.
    pub approx_bytes: usize,
    /// The glyphs the step changed itself, not by following another ([`step_scope`]).
    pub direct: Arc<[String]>,
    /// It changed more than glyphs' own content: a font field, or which glyphs there are.
    pub whole: bool,
    /// Set for an entry that takes an older step back.
    pub takes_back: Option<step_scope::TakeBack>,
    /// The glyph that was open when the step was made. A font-wide step that changed only what that glyph is open for
    /// (kerning, global guides) is one of its steps.
    pub made_in: Option<String>,
    /// The fonts from before and after the step, where one that stands beside it in the history was changed since without a step.
    pub own: Option<Arc<own_fonts::OwnFonts>>,
    /// The step changed a glyph with an image, and a save beside it put the files of images into the font or took them out. The
    /// glyphs of each font name these files as that font has them, so the step is taken back with all that differs between the fonts
    /// beside it, in no glyph alone. Such a step has no fonts of its own.
    pub moved_files: bool,
}

#[derive(Clone, Debug, Default)]
pub struct History {
    pub undo: Vec<HistoryEntry>,
    pub redo: Vec<HistoryEntry>,
    /// How many of the oldest undo steps were given up, for their number or for memory.
    pub dropped: usize,
    /// The numbers of the steps a script or an agent made ([`Session::mark_outside`]).
    pub outside: std::collections::BTreeSet<u64>,
    /// For a step made in a component opened in a letter: the letters come through, the outermost first ([`Session::work_through`]).
    pub through: std::collections::BTreeMap<u64, Arc<[String]>>,
}

impl History {
    /// Says of the newest undo step whether one edit made it.
    fn newest_is_one_edit(&mut self, one_edit: bool) {
        if let Some(step) = self.undo.last_mut() {
            step.one_edit = one_edit;
        }
    }

    /// The bytes all undo and redo steps are counted to hold.
    pub fn approx_bytes(&self) -> usize {
        self.undo.iter().chain(&self.redo).fold(0usize, |sum, e| sum.saturating_add(e.approx_bytes))
    }

    /// Drops steps while the history holds more than `budget` bytes: redo steps first, the one
    /// furthest from the current font first, then the oldest undo steps. The newest undo step stays.
    /// Returns how many undo and redo steps were dropped.
    pub(crate) fn trim_to(&mut self, budget: usize) -> (usize, usize) {
        let mut total = self.approx_bytes();
        if total <= budget {
            return (0, 0);
        }
        let mut redo = 0;
        for e in &self.redo {
            if total <= budget {
                break;
            }
            total = total.saturating_sub(e.approx_bytes);
            redo += 1;
        }
        self.redo.drain(..redo);
        let mut undo = 0;
        for e in self.undo.iter().take(self.undo.len().saturating_sub(1)) {
            if total <= budget {
                break;
            }
            total = total.saturating_sub(e.approx_bytes);
            undo += 1;
        }
        self.undo.drain(..undo);
        self.dropped = self.dropped.saturating_add(undo);
        (undo, redo)
    }
}

/// One open font.
#[derive(Clone, Debug)]
pub struct DocState {
    /// Stable for the session, unlike the document's position, which closing another document
    /// changes.
    pub id: u64,
    pub font: Arc<Font>,
    pub history: History,
    /// What happened to the steps of `history` ([`DocState::step_changes`]).
    pub steps: undo_steps::StepLog,
    /// What the edits not yet recorded as a step changed.
    pub(crate) scope: step_scope::StepScope,
    /// Where the document is saved (`None`: never saved).
    pub path: Option<PathBuf>,
    pub title: String,
    /// Set from [`next_revision`] by every change; agents and caches compare it to notice edits.
    /// A command that fails puts the document's revision back with its font, so numbers are
    /// never reused: a later change cannot get the number of a font that was rolled back.
    pub revision: u64,
    /// The font as it is on disk (for a new document: as it was created). Undoing back to it
    /// makes the document unmodified again.
    pub saved: Arc<Font>,
    /// The numbers its axes and styles and what is in its layers got so far. Undo leaves the count as it is.
    pub ids: glyphcraft_model::Ids,
    /// The glyphs renamed since `saved`.
    pub(crate) since_saved: Arc<SinceSaved>,
    /// What the file on disk looked like when it was last read or written, so a save notices a
    /// change made by something else in between.
    pub stamp: Option<io::Stamp>,
    /// Recovered from a copy and not saved yet: its file may hold work the copy does not, so a save over it asks.
    pub recovered: bool,
    /// The command areas' state for this document ([`slots`]).
    pub(crate) exts: slots::DocExts,
    /// The glyph data files beside the source, merged with the user's.
    pub glyph_data: glyph_data::CustomData,
    /// The `CustomFilter*.plist` files beside the source.
    pub(crate) filter_files: Arc<Vec<glyphcraft_glyphquery::FilterFile>>,
    /// The included feature files changed here ([`include_files`]).
    pub includes: include_files::IncludeState,
}

/// A revision number no document or project has had: the counter is shared by the whole
/// process and only grows, so rollback never makes two different fonts share one revision.
pub(crate) fn next_revision() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl DocState {
    /// Marks the document as changed: it gets a revision number not used before.
    pub fn bump_revision(&mut self) {
        self.revision = next_revision();
    }

    /// Makes `font` the saved font, whose glyphs have the names of the document's.
    pub fn set_saved(&mut self, font: Arc<Font>) {
        self.saved = font;
        self.since_saved = Arc::default();
    }

    /// Keeps count of the glyphs an undo step renamed, as it is made or done again.
    pub fn note_renames(&mut self, renames: &[Renamed]) {
        if !renames.is_empty() {
            Arc::make_mut(&mut self.since_saved).add(renames, &self.saved);
        }
    }

    /// [`DocState::note_renames`] for an edit of a running batch, which counts once the batch ends: undo takes the batch
    /// back as one step.
    fn note_batch_renames(&mut self, renames: &[Renamed]) {
        if !renames.is_empty() {
            Arc::make_mut(&mut self.since_saved).add_to_batch(renames);
        }
    }

    /// The glyphs renamed since the document was saved, those of a running batch too, the saved name first.
    pub fn renames_since_saved(&self) -> Arc<[Renamed]> {
        let mut since = SinceSaved::clone(&self.since_saved);
        since.end_batch(&self.saved);
        since.pairs()
    }

    /// Takes back [`DocState::note_renames`] for an undone step.
    pub fn undo_renames(&mut self, renames: &[Renamed]) {
        if !renames.is_empty() {
            Arc::make_mut(&mut self.since_saved).undo(renames, &self.saved);
        }
    }

    /// Whether the document holds unsaved work: a change of its font, or of the text of a file its feature code includes.
    pub fn modified(&self) -> bool {
        self.font_modified() || !self.changed_includes().is_empty()
    }

    /// Whether the font differs from its file.
    pub fn font_modified(&self) -> bool {
        !Arc::ptr_eq(&self.font, &self.saved)
    }

    /// What a window calls the document: its title, or the whole name of its file when the title alone would name a file of
    /// another format (`Copy.glyphcraft` for `Copy.glyphcraft.designspace`).
    pub fn shown_name(&self) -> String {
        let file = self.path.as_deref().filter(|p| p.file_stem().is_some_and(|stem| stem == self.title.as_str()));
        match file.and_then(std::path::Path::file_name) {
            Some(name) if cmd::file_picker::format_of(&self.title).is_some() => name.to_string_lossy().into_owned(),
            _ => self.title.clone(),
        }
    }

    /// The name a new file of the document is offered under: the font's for one never saved, once it has a name, else the
    /// title. Without the characters a file name cannot have everywhere.
    pub fn file_name(&self) -> String {
        let family = self.font.family_name.trim();
        let named = self.path.is_none() && !family.is_empty() && !family.starts_with("Untitled");
        let name = if named { family } else { self.title.as_str() };
        let safe: String = name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '-' } else { c }).collect();
        safe.trim_start_matches('.').to_string()
    }

    /// The texts of the included files changed here and not written yet, which every compile reads in place of the
    /// files.
    pub fn changed_includes(&self) -> &include_files::IncludeTexts {
        self.includes.changed()
    }

    /// Where the tab strip and the tabs' texts are kept: a change of either makes a new one ([`DocState::set_ext`]).
    fn kept_views(&self) -> (Option<*const edit_tabs::DocTabs>, Option<*const text_session::TextSessions>) {
        (self.ext().map(std::ptr::from_ref), self.ext().map(std::ptr::from_ref))
    }

    /// The format of the document's file, which Save writes: the one it was last saved in, else
    /// native for a document opened from a native file, else the one its font was read from. A
    /// native file can hold a font read from another format (`font.source`), which decides other
    /// things (the metrics' defaults, what a UFO's components mean) and stays.
    pub fn file_format(&self) -> glyphcraft_model::SourceFormat {
        self.ext::<SavedAs>().map_or(self.font.source.format, |s| s.0)
    }

    /// The file whose folder the relative image paths of the font start from ([`io::SaveFormat::image_base`]); `None` for a
    /// document that was never saved.
    pub fn image_base(&self) -> Option<PathBuf> {
        let path = self.path.as_deref()?;
        Some(if self.file_format() == glyphcraft_model::SourceFormat::NativeFolder { path.join(io::FOLDER_MAIN) } else { path.to_path_buf() })
    }

    /// Records the format of the document's file, with what the file looks like now.
    pub fn set_file_format(&mut self, format: glyphcraft_model::SourceFormat) {
        self.set_ext(SavedAs(format));
        self.stamp = self.stamp_now();
    }

    /// What the document's file looks like now, to compare with [`DocState::stamp`]; `None` without a file.
    pub fn stamp_now(&self) -> Option<io::Stamp> {
        io::stamp_with(self.path.as_deref()?, &self.saved, self.file_format(), self.written_ufos())
    }

    /// Whether the document's file was read or written here, or is the one of recovered work, and is there no more: it was moved,
    /// renamed or deleted, or its drive is gone. Never for a request that may not know what became of it.
    pub fn file_is_gone(&self) -> bool {
        let known = self.stamp.is_some() || (self.recovered && self.path.is_some());
        known && self.tells_of_files() && self.stamp_now().is_none()
    }

    /// The files and folders [`DocState::stamp_now`] looks at, the document's own first; none without a file.
    pub fn stamped_files(&self) -> Vec<PathBuf> {
        self.path.as_deref().map_or_else(Vec::new, |path| io::stamped_files(path, &self.saved, self.file_format(), self.written_ufos()))
    }

    /// Whether this thread may be told what became of the document's files since they were read or written: a confined
    /// request only when all of them lie inside its folders, since [`DocState::stamp_now`] is one for all.
    pub fn tells_of_files(&self) -> bool {
        crate::file_access::current().is_none() || self.stamped_files().iter().all(|file| crate::file_access::may_tell(file))
    }

    /// The names of the UFOs saves of this designspace wrote, beside those its masters name.
    pub fn written_ufos(&self) -> &[String] {
        self.ext::<WrittenUfos>().map_or(&[], |w| w.0.as_slice())
    }

    /// Whether Save has no format to write the document back in, so it is view-only until Save As
    /// gives it a source file (`open.compiledIsViewOnly`): a compiled font, or a source of a
    /// format that is only read.
    pub fn view_only(&self) -> bool {
        self.file_format() == glyphcraft_model::SourceFormat::Binary
    }

    /// The member of a font collection the document was opened from.
    pub fn collection_face(&self) -> Option<u32> {
        self.ext::<CollectionFace>().map(|f| f.0)
    }
}

/// The name `file.open` and `document.inspect` give a document's format.
pub fn format_name(format: glyphcraft_model::SourceFormat) -> &'static str {
    use glyphcraft_model::SourceFormat as F;
    match format {
        F::Native => "glyphcraft",
        F::NativeFolder => "glyphcraftfolder",
        F::Glyphs => "glyphs",
        F::GlyphsPackage => "glyphspackage",
        F::Ufo => "ufo",
        F::Ufoz => "ufoz",
        F::Designspace => "designspace",
        F::Binary => "binary",
    }
}

/// The format a document was last saved in, and native for one opened from a native file
/// ([`DocState::file_format`]).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) struct SavedAs(pub glyphcraft_model::SourceFormat);

/// The UFOs the last save of a designspace wrote, or began to ([`DocState::written_ufos`]).
pub struct WrittenUfos(pub Vec<String>);

/// Where a font carries the tabs of the window that shows it (11.9).
pub use glyphcraft_format::folder::TABS_KEY;

/// The tabs a window leaves with its document for the next save to write into the font; `None` when the font is to carry
/// none. A document without this keeps what its font holds.
pub struct TabsForFile(pub Option<String>);

/// A document read from a native file of a newer format version than this build writes. It
/// stays on the document after Save As, so later native saves leave the newer keys out too.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
#[derive(Clone, Copy)]
pub struct NewerFile {
    pub version: u32,
    /// The person accepted that a native file written from the document drops those keys.
    pub drop_accepted: bool,
}

/// The collection member a document was opened from ([`DocState::collection_face`]).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub struct CollectionFace(pub u32);

/// The format module a document was opened through, so its file is read again the same way. Its recovery copies carry it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OpenedThrough {
    /// The module's id.
    pub module: String,
    /// Its parameters with their defaults filled in; one read from a recovery folder may hold anything.
    #[serde(default)]
    pub params: serde_json::Map<String, Value>,
    /// SHA-256 of the module file, lowercase hex; empty when not known.
    #[serde(default)]
    pub sha256: String,
}

/// Whether the host runs the command of this id with these parameters itself, on state of its own that the engine does not
/// have ([`Session::set_host_steps`]).
pub type HostSteps = fn(&str, &Value) -> bool;

/// The open documents and everything commands act on.
#[derive(Default)]
pub struct Session {
    pub docs: Vec<DocState>,
    pub active: Option<usize>,
    journal: Vec<(String, Value)>,
    depth: u32,
    /// The documents a command works on a copy of ([`beside`]), and how often a change of one was refused.
    away: Vec<u64>,
    refused_away: u64,
    /// How often a command was refused because an interaction runs.
    refused_held: u64,
    /// What the refused commands were about.
    refused_about: beside::About,
    /// A command that builds characters runs ([`proposals`]).
    proposing: bool,
    /// The shapes that are not to be seen (`view.setShapeHidden`). A view setting: no file and no export knows of it.
    pub hidden_shapes: std::collections::HashSet<glyphcraft_model::ShapeId>,
    /// What became of the fonts, for the host ([`font_changes`]).
    pub font_changes: font_changes::Changes,
    /// What the edits of the running command removed or unlinked of the hints and links on nodes that went.
    pub upkeep: Upkeep,
    /// While a step of several edits runs that may put layers back as they were: the document's id and its font before the step.
    /// What names nodes from outside their layer follows them once from there ([`Session::with_hold`]), since a layer that is
    /// put back can't bring back the link that a guide lost to it.
    hold: Option<(u64, Arc<Font>)>,
    /// What the running command may do to locked paths ([`locks::path_rule`]), and the glyphs it had to leave alone for one.
    path_rule: PathRule,
    path_reach: Reach,
    held_glyphs: Vec<String>,
    /// The same for a layer that is locked as a whole, the glyph the running command names, and whether it passes over such locks.
    held_layers: Vec<String>,
    target_glyph: Option<String>,
    passes_layer_locks: bool,
    /// The drawing the running command names, unless it is one of the commands for layers themselves.
    target_layer: Option<String>,
    /// The reply of the last commit's command ([`Session::committed`]).
    committed: Option<Value>,
    /// Checks that take long are left out ([`Session::leave_out_checks`]), and whether one was.
    quick: Option<bool>,
    /// What the running command wrote to files or took back from them ([`Session::note_file`]).
    saves: Vec<SavedFont>,
    /// The glyph the person works in ([`Session::work_in`]).
    working: Option<String>,
    through: Vec<String>,
    /// The glyphs the running command, or the last preview, put back as they were saved ([`Session::note_put_back`]).
    put_back: PutBack,
    untitled: u32,
    next_id: u64,
    /// Tells its copies from those of another session, whose documents have the same numbers.
    pub mark: cmd::SessionMark,
    /// While `command.batch` runs: the font of each document it changed, as it was before.
    pub batch: Option<Batch>,
    pub interaction: Option<Interaction>,
    settings: settings::UserSettings,
    /// The copies of unsaved work ([`recovery`]).
    recovery: recovery::State,
    /// The local crash reports ([`crash_reports`]).
    crash: crash_reports::State,
    /// Where earlier versions of saved files are kept ([`versions`]); `None` keeps none.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    versions_dir: Option<std::path::PathBuf>,
    /// Whether saves keep versions whatever `user.useVersions` says ([`versions`]).
    always_versions: bool,
    /// The user's custom glyph data files.
    pub user_glyph_data: glyph_data::CustomData,
    /// The entries of the user's `Groups*.plist` files.
    user_groups: Option<Arc<glyphcraft_glyphquery::Groups>>,
    /// Counts the changes to the user's glyph data, the glyph data beside a source and the
    /// user's groups, which change what the sidebar lists without a new document revision.
    glyph_data_revision: u64,
    /// What [`Session::edit`] stamps on changed glyphs; `None` stamps nothing.
    pub clock: Option<Clock>,
    /// Each open document's effective glyph properties, by document id.
    props: HashMap<u64, Arc<PropsCache>>,
    /// The list of languages with the user's changes.
    languages: glyph_data::KnownLanguages,
    /// The language sets named through the glyph data last asked for.
    language_index: Option<Arc<glyphcraft_glyphquery::LanguageIndex>>,
    /// The command areas' session state ([`slots`]).
    slots: slots::SessionSlots,
    /// The file cache and in-memory files behind [`Session::assets`].
    assets: assets::SessionAssets,
    /// Installed modules, macros, recording, the command log (`extensions`).
    pub extensions: extensions::ExtensionState,
    /// Exports may write where an Export Folder parameter climbs out of the destination folder.
    export_outside: bool,
    /// The user's feature code snippet folder ([`Session::set_snippets_dir`]).
    snippets_dir: Option<PathBuf>,
    /// The open projects (`project`).
    projects: project::Projects,
    /// External Preview while the app serves it (`cmd::sharing`).
    sharing: cmd::sharing::SharingState,
    /// The glyph paths previews have trimmed of their open corners (`cmd::preview_line::filled`).
    pub corner_cache: cmd::stroke::CornerCache,
    /// Edit View's on/off switches ([`view_state`]).
    pub view_switches: view_state::ViewSwitches,
    /// The TrueType Instructor's view state and the interpolation tool's axis ([`view_state`]).
    pub tool_state: view_state::ToolState,
    /// The window's commands that can have a keyboard shortcut ([`shortcuts`]).
    window_commands: Vec<shortcuts::WindowCommand>,
    /// Only the commands of `window_commands` have a shortcut.
    window_has_all: bool,
    /// The steps the host runs itself ([`Session::set_host_steps`]).
    host_steps: Option<HostSteps>,
    /// What the window holds while a request runs ([`Session::with_held_texts`]).
    held_texts: Vec<held_texts::HeldText>,
    /// The command that runs is a request of an agent in the open window ([`agent_rules`]).
    for_agent: bool,
    /// What the fonts and projects that steps of an agent's command opened linked to then.
    opened_links: agent_rules::Links,
    /// What was linked before the agent's command that runs.
    agent_had: Option<Arc<agent_rules::Links>>,
    /// The parameters of that command, whose `discard` also covers its steps.
    request_discard: Value,
    /// The fonts whose steps to redo a step of it gave up with `discard`.
    redo_given_up: Vec<u64>,
    /// A step of it was refused: no later step runs, also where a script goes on.
    agent_refused: bool,
    /// What happened: commands run, documents opened, saved and closed, hosts' failures ([`events`]).
    events: events::EventLog,
    /// The undo memory budget of each document, in bytes; `None` is [`UNDO_BYTES`].
    undo_budget: Option<usize>,
    /// Messages about undo steps the running command dropped, for the event log once the command is kept: a command
    /// that fails gets its dropped steps back.
    dropped_steps: Vec<String>,
    /// The running command, or a step of the batch or macro it runs, named a document or project by its id that was not
    /// the active one then ([`Session::note_target`]).
    elsewhere: bool,
}

/// A running interaction (see [`Session::begin`]).
pub struct Interaction {
    label: Arc<str>,
    /// The number the undo step gets that a commit makes.
    step: u64,
    /// The document it edits.
    pub doc: u64,
    /// The font when it began; every preview starts from it.
    pub before: Arc<Font>,
    /// The numbers the document had given then. Every preview counts on from there, so that a new axis or path has the same
    /// number in each of them.
    ids: glyphcraft_model::Ids,
    /// How far any of the previews counted.
    furthest: glyphcraft_model::Ids,
    /// The document's revision then.
    revision: u64,
    /// The last preview that succeeded: what the commit journals.
    last: Option<(String, Value)>,
    /// The glyphs that preview renamed.
    renames: Arc<[Renamed]>,
    /// That preview left out checks that take long ([`Session::leaves_out_checks`]): the commit runs it once more with them.
    unchecked: bool,
    /// The commit is running it.
    in_full: bool,
    /// That preview made one edit.
    one_edit: bool,
    /// That preview named another document or project than the active one.
    elsewhere: bool,
}

/// The state of a running `command.batch` (see [`Session::edit`]).
pub struct Batch {
    pub(crate) label: Arc<str>,
    /// The documents changed so far.
    pub before: Vec<BatchDoc>,
}

/// A document a running batch changed.
pub struct BatchDoc {
    pub doc: u64,
    /// Its font before the batch, and that font's revision.
    pub font: Arc<Font>,
    pub(crate) revision: u64,
    /// The glyphs the batch renamed in it so far.
    pub(crate) renames: GlyphRenames,
    /// The batch made one edit of it so far ([`HistoryEntry::one_edit`]).
    pub one_edit: bool,
    /// The included files the batch changed in it so far, as they were before.
    pub includes: include_files::IncludeTexts,
    /// What the batch changed in the filters on the computer so far.
    pub filters: Option<filter_steps::FilterChange>,
}

impl Batch {
    /// Records a change of document `doc`, whose font was `font` at `revision`, that renamed `renames`.
    pub fn changed(&mut self, doc: u64, font: Arc<Font>, revision: u64, renames: &[Renamed]) {
        match self.before.iter_mut().find(|b| b.doc == doc) {
            Some(b) => {
                b.renames.add(renames);
                b.one_edit = false;
            }
            None => {
                let renames = GlyphRenames::of(renames);
                self.before.push(BatchDoc { doc, font, revision, renames, one_edit: true, includes: Default::default(), filters: None });
            }
        }
    }
}

/// Whether the command `id` changes the settings of the app alone, and no document.
fn is_settings_command(id: &str) -> bool {
    id.starts_with("settings.")
}

impl Session {
    pub fn new() -> Self {
        // In the browser every absolute path is in the memory store (`files.put`, `files.get`).
        #[cfg(target_arch = "wasm32")]
        glyphcraft_format::output::hold(std::path::Path::new("/"));
        Self::default()
    }

    /// A session without documents that has this one's settings, glyph data and clock: for work
    /// on a file that is not open here, or on an earlier state of one that is.
    pub fn without_documents(&self) -> Self {
        let mut s = Self::new();
        s.settings = self.settings.clone();
        s.user_glyph_data = self.user_glyph_data.clone();
        s.user_groups = self.user_groups.clone();
        s.clock = self.clock.clone();
        s
    }

    /// A session with one new, untitled font open.
    pub fn with_document() -> Self {
        let mut s = Self::new();
        s.push_document(Font::new("Untitled"), None);
        // The starting document is the event log's baseline, not an event.
        s.events.seen(&s.docs, s.active);
        s
    }

    pub fn active(&self) -> Option<&DocState> {
        self.active.and_then(|i| self.docs.get(i))
    }

    pub fn doc(&self) -> Result<&DocState> {
        self.active().ok_or(EngineError::NoDocument)
    }

    pub fn doc_mut(&mut self) -> Result<&mut DocState> {
        self.active.and_then(|i| self.docs.get_mut(i)).ok_or(EngineError::NoDocument)
    }

    pub fn font(&self) -> Result<&Font> {
        self.doc().map(|d| d.font.as_ref())
    }

    pub fn documents(&self) -> &[DocState] {
        &self.docs
    }

    /// Top-level commands that ran and changed something, oldest first, with their parameters
    /// (for actions, replays and bug reports). Queries are not recorded.
    pub fn journal(&self) -> &[(String, Value)] {
        &self.journal
    }

    /// Opens `font` as a new, unmodified document and makes it the active one, if it passes the
    /// model's checks.
    pub fn add_document(&mut self, font: Font, path: Option<PathBuf>) -> Result<()> {
        font.check()?;
        self.push_document(font, path);
        // A host opening a document outside a command: record it now, before whatever runs next. Inside a
        // command, the command's own event comes first.
        if self.depth == 0 {
            self.observe_events();
        }
        Ok(())
    }

    /// [`Session::add_document`] for a font already known to be valid.
    pub fn push_document(&mut self, mut font: Font, path: Option<PathBuf>) {
        let ids = glyphcraft_model::Ids::of_opened(&mut font, self.docs.is_empty());
        self.push_numbered_document(font, ids, path);
    }

    /// [`Session::push_document`] for the font of a document that has given the numbers `ids`.
    pub(crate) fn push_numbered_document(&mut self, font: Font, ids: glyphcraft_model::Ids, path: Option<PathBuf>) {
        let title = match &path {
            Some(p) => p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            None => {
                self.untitled += 1;
                if self.untitled == 1 { "Untitled".to_string() } else { format!("Untitled {}", self.untitled) }
            }
        };
        let font = Arc::new(font);
        let stamp = path.as_deref().and_then(|p| io::document_stamp(p, &font, font.source.format));
        self.next_id += 1;
        self.docs.push(DocState {
            id: self.next_id,
            saved: font.clone(),
            since_saved: Arc::default(),
            font,
            ids,
            history: History::default(),
            steps: undo_steps::StepLog::default(),
            scope: step_scope::StepScope::default(),
            path,
            title,
            revision: 0,
            stamp,
            recovered: false,
            exts: slots::DocExts::default(),
            glyph_data: glyph_data::CustomData::default(),
            filter_files: Arc::default(),
            includes: Default::default(),
        });
        self.active = Some(self.docs.len() - 1);
    }

    /// Opens `font` as unsaved work recovered from a copy: it counts as changed, and a save over the file `path` it came
    /// from is refused until it is forced. `original` is that file as it is now, with its stamp: what another program
    /// changes is told from it. Without one the document has no stamp, and the file is compared with nothing. `format`
    /// is the one Save writes, whatever `font` was read from.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn push_recovered(
        &mut self,
        font: Font,
        path: Option<PathBuf>,
        format: glyphcraft_model::SourceFormat,
        original: Option<(Font, io::Stamp)>,
        title: Option<String>,
    ) {
        self.push_document(font, path);
        let Some(doc) = self.docs.last_mut() else { return };
        doc.recovered = true;
        doc.set_ext(SavedAs(format));
        (doc.saved, doc.stamp) = match original {
            Some((font, stamp)) => {
                let mut font = doc.ids.of_document(&font, &[&doc.font]).into_owned();
                doc.ids.number_state(&mut font, &doc.font);
                (Arc::new(font), Some(stamp))
            }
            None => (Arc::new(Font::clone(&doc.font)), None),
        };
        if let Some(title) = title {
            doc.title = title;
        }
        doc.bump_revision();
    }

    /// Closes the active document; the one that followed it (else the one before) becomes active.
    pub fn close_active(&mut self) -> Result<()> {
        let i = self.active.filter(|i| *i < self.docs.len()).ok_or(EngineError::NoDocument)?;
        let closed = self.docs.remove(i).id;
        self.active = if self.docs.is_empty() { None } else { Some(i.min(self.docs.len() - 1)) };
        self.drop_automatic_code_of(closed);
        Ok(())
    }

    /// Changes the active font as one undo step. `f` edits a private copy (glyphs it does not
    /// touch stay shared with the snapshot). The copy replaces the font only if `f` succeeds and
    /// the result passes the model's checks, so a failed edit leaves nothing behind. An edit that
    /// leaves the font as it was makes no undo step and does not count as a change. A stated axis
    /// range takes in the masters and instances the edit put outside it
    /// (`glyphcraft_model::axes::widen_stated_ranges`), in the same step, and an axis whose map ended at
    /// its last master goes on to one placed further out (`glyphcraft_interp::reach`). Inside
    /// `command.batch` the step is not pushed: the batch makes one step of all its edits.
    pub fn edit<T>(&mut self, label: &str, f: impl FnOnce(&mut Font) -> Result<T>) -> Result<T> {
        self.edit_renaming(label, |font, _| f(font))
    }

    /// [`Session::edit`] for an edit that renames glyphs: `f` adds every rename it makes to the list. The document's
    /// text sessions show renamed glyphs under their new names and lose removed ones, and undo goes by the list too;
    /// a rename missing from it counts as a glyph removed and another added.
    pub fn edit_renaming<T>(&mut self, label: &str, f: impl FnOnce(&mut Font, &mut Vec<Renamed>) -> Result<T>) -> Result<T> {
        self.edit_with(label, Lock::Stays, f)
    }

    /// [`Session::edit_renaming`] that says whether the edit may take the lock off a glyph ([`locks`]).
    pub fn edit_with<T>(&mut self, label: &str, lock: Lock, f: impl FnOnce(&mut Font, &mut Vec<Renamed>) -> Result<T>) -> Result<T> {
        self.edit_told(label, |font, told| {
            told.lock = lock;
            f(font, &mut told.renames)
        })
    }

    /// [`Session::edit`] for an edit that has more to say of what it did ([`Told`]). Every edit numbers what it made, and then the
    /// hints, guide links and stored selections go with the nodes they are on, so the next edit of the same command finds them
    /// right.
    pub fn edit_told<T>(&mut self, label: &str, f: impl FnOnce(&mut Font, &mut Told) -> Result<T>) -> Result<T> {
        let i = self.active.filter(|i| *i < self.docs.len()).ok_or(EngineError::NoDocument)?;
        self.not_away(self.doc()?.id)?;
        let stamp = self.stamp();
        let budget = self.undo_budget();
        // Every preview starts from the font before the interaction, so the texts follow only its commit.
        let previewing = self.interaction.is_some();
        // A command tells of all its edits at once ([`font_changes`]).
        let alone = self.depth == 0 && self.batch.is_none() && !previewing;
        let doc = self.docs.get_mut(i).ok_or(EngineError::NoDocument)?;
        let steps = doc.last_step_change();
        let mut next = Font::clone(&doc.font);
        let mut told = Told::default();
        let out = f(&mut next, &mut told)?;
        let Told { renames, mut done, mut upkeep, stands, lock } = told;
        for name in locks::changed_paths(&next, &doc.font, self.path_rule, &self.path_reach) {
            if self.path_rule == PathRule::Refuse {
                return Err(EngineError::Interaction(format!("glyph `{name}`: {}", locks::LOCKED_PATH)));
            }
            let Some(old) = doc.font.glyph(&name) else { continue };
            next.glyph_mut(&name)?.layers = old.layers.clone();
            old.layers.iter().for_each(|layer| done.put_back(&name, &layer.id));
            if !self.held_glyphs.contains(&name) {
                self.held_glyphs.push(name);
            }
        }
        if !self.passes_layer_locks {
            for (name, id) in locks::changed_held(&next, &doc.font) {
                if self.target_glyph.as_deref() == Some(name.as_str()) {
                    return Err(EngineError::Interaction(format!("glyph `{name}`: {}", locks::LOCKED_LAYER)));
                }
                let Some(old) = doc.font.glyph(&name).and_then(|g| g.layers.iter().find(|l| l.id == id)) else { continue };
                if let Some(layer) = next.glyph_mut(&name)?.layers.iter_mut().find(|l| l.id == id) {
                    *layer = old.clone();
                    done.put_back(&name, &id);
                }
                if !self.held_layers.contains(&name) {
                    self.held_layers.push(name);
                }
            }
        }
        cmd::color_layers_follow_master(&mut next, &doc.font);
        cmd::color_parts_follow(&mut next, &doc.font);
        glyphcraft_interp::reach::go_on_to_masters(&mut next, &doc.font);
        glyphcraft_model::axes::widen_stated_ranges(&mut next, &doc.font);
        next.settle_scans(&doc.font).map_err(EngineError::Interaction)?;
        if next.same_as(&doc.font) {
            return Ok(out);
        }
        if self.proposing {
            proposals::mark(&mut next, &doc.font);
        }
        doc.ids.number_with(&mut next, &doc.font, &renames, &done.states);
        if !stands {
            done.set_renames(&renames);
            let outside = self.hold.as_ref().is_none_or(|(held, _)| *held != doc.id);
            follow_nodes(&doc.font, &mut next, &done, outside, &mut upkeep);
        }
        if let Some(id) = &self.target_layer
            && locks::changes_version(&next, &doc.font, id)
        {
            return Err(EngineError::Interaction(locks::KEPT_VERSION.to_owned()));
        }
        if let Some(name) = locks::broken(&next, &doc.font, &renames, lock) {
            return Err(EngineError::Locked(name));
        }
        if let Some(stamp) = stamp
            && clock::writes_last_change(&next)
        {
            clock::stamp_changed(&mut next, &doc.font, &stamp);
        }
        next.check_changed(&doc.font)?;
        doc.scope.add(&doc.font, &next, !renames.is_empty(), self.working.as_deref(), &self.through);
        let (before, revision) = (std::mem::replace(&mut doc.font, Arc::new(next)), doc.revision);
        doc.bump_revision();
        if !previewing {
            text_session::follow_glyphs(doc, &before, &renames);
            if self.batch.is_some() {
                doc.note_batch_renames(&renames);
            } else {
                doc.note_renames(&renames);
            }
        }
        if !renames.is_empty() {
            self.font_changes.renamed(doc.id, &renames);
        }
        // What earlier edits of the command took away from what is put back here is there again.
        if stands {
            self.upkeep = Upkeep::default();
        } else {
            self.upkeep.forget(&done.states);
        }
        self.upkeep.extend(upkeep);
        match &mut self.batch {
            Some(batch) => batch.changed(doc.id, before, revision, &renames),
            None => {
                let renames = GlyphRenames::of(&renames).pairs();
                let dropped = push_undo(doc, label.into(), Arc::clone(&before), revision, Arc::clone(&renames), budget);
                doc.history.newest_is_one_edit(true);
                if alone {
                    self.font_changes.note(FontChange::made(doc, before, renames, steps));
                }
                if let Some(dropped) = dropped {
                    self.note_dropped(dropped);
                }
            }
        }
        Ok(out)
    }

    /// Says which glyph the person works in, for the steps made from now on; a window sets it before each action.
    pub fn work_in(&mut self, glyph: Option<&str>) {
        self.working = glyph.map(str::to_string);
        self.through.clear();
    }

    /// Says through which letters the person came to the glyph they work in, as a component opened in a letter. Undo in one of
    /// them takes back what is changed from here too. [`Session::work_in`] forgets them.
    pub fn work_through(&mut self, letters: &[String]) {
        self.through = letters.to_vec();
    }

    /// Begins a step that is taken back as a whole when it fails or does harm, and returns what the steps before it removed or
    /// unlinked of the hints, for [`Session::end_step`].
    pub fn begin_step(&mut self) -> Upkeep {
        std::mem::take(&mut self.upkeep)
    }

    /// Ends the step that began with `earlier`. What it removed or unlinked is reported only when it `holds`.
    pub fn end_step(&mut self, earlier: Upkeep, holds: bool) {
        let own = std::mem::replace(&mut self.upkeep, earlier);
        if holds {
            self.upkeep.extend(own);
        }
    }

    /// Runs `step`, which may put layers back as they were before it, and has what names nodes from outside their layer follow them
    /// once it is over. The step begins with an empty [`Session::upkeep`], so that what it takes back of its own is not that of an
    /// earlier one.
    pub fn with_hold<T>(&mut self, step: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let doc = self.doc()?;
        let first = self.hold.is_none();
        if first {
            self.hold = Some((doc.id, Arc::clone(&doc.font)));
        }
        let earlier = self.begin_step();
        let out = step(self);
        self.end_step(earlier, true);
        let held = if first { self.hold.take() } else { None };
        // Also after a failure: the caller may go on with the edits that succeeded.
        let followed = held.map_or(Ok(()), |(doc, from)| self.follow_from(doc, &from));
        let out = out?;
        followed.map(|()| out)
    }

    /// Has what names nodes of document `doc` from outside their layer follow them from the font `from` to the one it has, in place.
    fn follow_from(&mut self, doc: u64, from: &Arc<Font>) -> Result<()> {
        let Some(doc) = self.docs.iter_mut().find(|open| open.id == doc) else { return Ok(()) };
        if Arc::ptr_eq(&doc.font, from) {
            return Ok(());
        }
        let mut next = Font::clone(&doc.font);
        follow_outside(from, &mut next, &Renumbered::default(), &mut self.upkeep);
        if next.same_as(&doc.font) {
            return Ok(());
        }
        next.check_changed(&doc.font)?;
        doc.font = Arc::new(next);
        doc.bump_revision();
        Ok(())
    }

    /// The edit just made took the place of the whole font `before`: what stands in one of its lists now need not be what stood
    /// there. An edit that changed nothing made no step, and the newest one is another's.
    pub fn replaced_the_font(&mut self, before: &Arc<Font>) {
        let Some(id) = self.active().filter(|doc| !Arc::ptr_eq(&doc.font, before)).map(|doc| doc.id) else { return };
        match &mut self.batch {
            Some(batch) => batch.before.iter_mut().filter(|b| b.doc == id).for_each(|b| b.one_edit = false),
            None => {
                if let Ok(doc) = self.doc_mut() {
                    doc.history.newest_is_one_edit(false);
                }
            }
        }
    }

    /// The active document's newest undo step, when it is the last thing that happened: no batch is running and no
    /// step was undone after it. Its label, the font it restores and the document's revision now.
    pub(crate) fn newest_undo_step(&self) -> Option<(&str, &Font, u64)> {
        let doc = self.active()?;
        if self.batch.is_some() || !doc.history.redo.is_empty() {
            return None;
        }
        doc.history.undo.last().map(|h| (h.label.as_ref(), h.font.as_ref(), doc.revision))
    }

    /// Puts the message about dropped undo steps ([`push_undo`]) in the event log: at once outside a command, else
    /// when the running command is kept.
    pub fn note_dropped(&mut self, message: String) {
        if self.depth == 0 {
            self.events.error(&message);
        } else {
            self.dropped_steps.push(message);
        }
    }

    /// Remembers when `params`, of a command that is about to run for a request, name another open document or project
    /// than the active one: a recorded macro has no word for that ([`extensions::ExtensionState::after_command`]).
    pub fn note_target(&mut self, command: &str, params: &Value) {
        let document = self.active().map(|doc| doc.id);
        let project = self.active_project().map(|project| project.id);
        self.elsewhere |= extensions::names_another(command, params, document, project);
    }

    /// How many undo steps the active document has; 0 without a document.
    pub fn undo_len(&self) -> usize {
        self.active().map_or(0, |d| d.history.undo.len())
    }

    /// Takes the active document's newest `n` undo steps back: the document has the font from before them again, as
    /// undoing them gives, and nothing to redo. The font is the very one the steps began from, so a document that was
    /// unmodified before them is unmodified again.
    pub fn withdraw_newest_undo_steps(&mut self, n: usize) -> Result<()> {
        self.not_away(self.doc()?.id)?;
        let doc = self.doc_mut()?;
        let keep = doc.history.undo.len().saturating_sub(n);
        let steps: Vec<HistoryEntry> = doc.history.undo.drain(keep..).collect();
        let mut renamed = Vec::new();
        let filters: Vec<filter_steps::FilterChange> = steps.iter().rev().filter_map(|step| step.filters.clone()).collect();
        for step in steps.iter().rev() {
            doc.includes.swap(&step.includes);
            doc.steps.note(StepChange::Withdrawn(step.step));
            renamed.push(glyph_renames::reversed(&step.renames));
            doc.undo_renames(&step.renames);
        }
        let Some(first) = steps.into_iter().next() else { return Ok(()) };
        let ufo = glyphcraft_model::is_ufo_family(doc.file_format());
        doc.font = assets::brought_back(first.font, first.path.as_deref(), doc.image_base().as_deref(), ufo);
        doc.bump_revision();
        let id = doc.id;
        renamed.iter().for_each(|renames| self.font_changes.renamed(id, renames));
        self.put_filters_back(&filters)?;
        Ok(())
    }

    /// Drops the active document's newest `n` undo steps and keeps its font: their changes join the step before
    /// them, which then undoes all of them at once. Naming a new anchor or note this way stays part of its add.
    pub fn fold_newest_undo_steps(&mut self, n: usize) -> Result<()> {
        self.not_away(self.doc()?.id)?;
        let doc = self.doc_mut()?;
        let keep = doc.history.undo.len().saturating_sub(n);
        let mut renames = GlyphRenames::default();
        let mut includes = include_files::IncludeTexts::default();
        let mut filters: Option<filter_steps::FilterChange> = None;
        let mut direct = std::collections::BTreeSet::new();
        let (mut whole, mut moved_files) = (false, false);
        for step in doc.history.undo.iter().skip(keep.saturating_sub(1)) {
            direct.extend(step.direct.iter().cloned());
            whole |= step.whole;
            moved_files |= step.moved_files;
            renames.add(&step.renames);
            include_files::keep_first(&mut includes, &step.includes);
            filters = match (filters.take(), step.filters.clone()) {
                (Some(earlier), Some(later)) => Some(earlier.with_later(later)),
                (one, other) => one.or(other),
            };
        }
        let own = own_fonts::of_one(doc.history.undo.get(keep.saturating_sub(1)..).unwrap_or_default());
        doc.history.undo.truncate(keep);
        if let Some(step) = doc.history.undo.last_mut() {
            step.own = own.map(Arc::new);
            step.moved_files = moved_files;
            step.renames = renames.pairs();
            step.one_edit = false;
            step.includes = includes;
            step.filters = filters;
            step.direct = direct.into_iter().collect();
            step.whole = whole;
            doc.steps.note(StepChange::FoldedInto(step.step));
        }
        Ok(())
    }

    /// Makes the newest undo step one of the whole font: Undo in a letter takes it back with all it changed, not the
    /// letter's part alone.
    pub fn newest_undo_step_is_whole(&mut self) -> Result<()> {
        if let Some(step) = self.doc_mut()?.history.undo.last_mut() {
            step.whole = true;
        }
        Ok(())
    }

    /// No `command.batch` is running (for tests and the command sweep).
    pub fn batch_is_idle(&self) -> bool {
        self.batch.is_none()
    }

    /// A number that every step made from now on is at least; for [`Session::mark_outside`].
    pub fn next_step(&self) -> u64 {
        undo_steps::next_number()
    }

    /// Marks the undo steps made since `first` ([`Session::next_step`]) as made by a script or an agent.
    pub fn mark_outside(&mut self, first: u64) {
        for doc in &mut self.docs {
            let made = doc.history.undo.iter().map(|entry| entry.step).filter(|step| *step >= first);
            doc.history.outside.extend(made);
        }
    }

    /// Runs `f` as one undo step named `label`, as `command.batch` does: the documents `f`
    /// changes get one step each, and only when `f` succeeds. Inside a running batch `f` is part
    /// of that batch.
    pub fn one_step<T>(&mut self, label: &str, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let outer = self.batch.is_none();
        if outer {
            self.batch = Some(Batch { label: label.into(), before: Vec::new() });
        }
        let out = f(self);
        if outer {
            let finished = self.batch.take();
            let budget = self.undo_budget();
            if let Some(batch) = finished {
                for b in batch.before {
                    let Some(i) = self.position_of(b.doc) else { continue };
                    let Some(doc) = self.docs.get_mut(i) else { continue };
                    Arc::make_mut(&mut doc.since_saved).end_batch(&doc.saved);
                    if out.is_err() || doc.font.same_as(&b.font) && b.includes.is_empty() && b.filters.is_none() {
                        doc.scope = Default::default();
                        continue;
                    }
                    let (steps, renames) = (doc.last_step_change(), b.renames.pairs());
                    let dropped = push_undo(doc, batch.label.clone(), Arc::clone(&b.font), b.revision, Arc::clone(&renames), budget);
                    doc.history.newest_is_one_edit(b.one_edit);
                    include_files::note(doc, b.includes);
                    if let Some(filters) = b.filters {
                        filter_steps::note(doc, filters);
                    }
                    if self.depth == 0 {
                        self.font_changes.note(FontChange::made(doc, b.font, renames, steps));
                    }
                    if let Some(dropped) = dropped {
                        self.note_dropped(dropped);
                    }
                }
            }
            if self.depth == 0 {
                self.extensions.after_batch(&self.docs);
            }
        }
        out
    }

    /// The last-change text for an edit made now; `None` without a clock.
    fn stamp(&self) -> Option<String> {
        self.clock.as_ref().and_then(|c| c()).and_then(clock::last_change_text)
    }

    /// Seconds since the Unix epoch from the session's clock; `None` without one.
    pub fn now(&self) -> Option<i64> {
        self.clock.as_ref().and_then(|c| c())
    }

    /// Sets the clock [`Session::edit`] reads to stamp Last Changed on the glyphs an edit
    /// changes (`fontView.column.lastChanged`). `None`, the default, stamps nothing.
    pub fn set_clock(&mut self, clock: Option<Clock>) {
        self.clock = clock;
    }

    /// Lets exports write files outside their destination folder when an Export Folder parameter
    /// climbs out of it with `..`. Off by default: headless, MCP and control-channel exports skip
    /// such a font with a message. The desktop app turns it on for what the user runs there.
    pub fn set_export_outside(&mut self, allow: bool) {
        self.export_outside = allow;
    }

    /// Whether exports may write outside their destination folder ([`Session::set_export_outside`]). Those of a
    /// request never do ([`file_access::Scope::request`]).
    pub fn export_outside(&self) -> bool {
        self.export_outside && !file_access::scope().is_request()
    }

    /// The folder of the user's feature code snippets, which the snippet commands use when they
    /// are not given a `folder`. `None`, the default, means none: the snippet list has the
    /// built-in snippets only and Show Snippet Folder refuses. The desktop app sets it to the
    /// `snippets` folder in its settings folder.
    pub fn set_snippets_dir(&mut self, dir: Option<PathBuf>) {
        self.snippets_dir = dir;
    }

    /// The folder set by [`Session::set_snippets_dir`].
    pub fn snippets_dir(&self) -> Option<&Path> {
        self.snippets_dir.as_deref()
    }

    /// The user's settings (`settings.get`).
    pub fn settings(&self) -> &settings::UserSettings {
        &self.settings
    }

    /// Installed modules, macros, the recording and the command log.
    pub fn extensions(&self) -> &extensions::ExtensionState {
        &self.extensions
    }

    /// Whether the log setting asks for console lines (`extensions().console` writes them).
    pub fn console_on(&self) -> bool {
        matches!(self.settings().get(log::CONSOLE_SETTING), Ok(serde_json::Value::Bool(true)))
    }

    /// The extension state, for the commands and the app (folder sync, safe mode). It is not
    /// part of the rollback snapshot: a command that changes it does so only after it succeeds.
    pub fn extensions_mut(&mut self) -> &mut extensions::ExtensionState {
        &mut self.extensions
    }

    /// External Preview's address and the devices waiting or refused (`cmd::sharing`).
    pub fn sharing(&self) -> &cmd::sharing::SharingState {
        &self.sharing
    }

    /// For the app that serves External Preview, and for the sharing commands.
    pub fn sharing_mut(&mut self) -> &mut cmd::sharing::SharingState {
        &mut self.sharing
    }

    /// The window's commands and fixed keys, which the shortcut commands list with the engine's. Empty while no window
    /// has handed them over; the rows of [`window_commands`] stand for them then.
    pub fn window_commands(&self) -> &[shortcuts::WindowCommand] {
        &self.window_commands
    }

    /// Hands over the window's commands and fixed keys; a window calls this once, when it starts.
    pub fn set_window_commands(&mut self, commands: Vec<shortcuts::WindowCommand>) {
        self.window_commands = commands;
    }

    /// Hands over every command that can have a shortcut in this window, those that run a command of the engine under the
    /// name they have there. The shortcut commands list them alone, so no key counts as taken by a command the window
    /// does not have.
    pub fn set_all_window_commands(&mut self, commands: Vec<shortcuts::WindowCommand>) {
        self.window_commands = commands;
        self.window_has_all = true;
    }

    /// Whether the window's list stands for the engine's commands as well.
    pub fn window_has_all(&self) -> bool {
        self.window_has_all
    }

    /// Tells the session which commands its host runs itself, in place of the engine's. Sent by itself, such a command goes
    /// to the host; as a step of a batch, macro or script it would run here, and the host would not follow. So a run with
    /// such a step is refused: before anything runs where the step can be seen by then, else (an earlier step gives it or
    /// writes its macro, or a script module works it out) when its turn comes, and the run is undone. Without a host that
    /// says so, every step runs here. The tabs that show are such a host's own: a command on them needs [`Session::lend_tab`].
    pub fn set_host_steps(&mut self, runs: HostSteps) {
        self.host_steps = Some(runs);
    }

    /// The user's settings, for the app (loading) and for the commands that own reserved ids.
    /// A command that fails after changing them is rolled back with the rest of the session.
    pub fn settings_mut(&mut self) -> &mut settings::UserSettings {
        &mut self.settings
    }

    /// The glyph data the active document's commands read: the built-in database with the
    /// user's custom files and the files beside the source on top. Without a document, the
    /// built-in database with the user's files.
    pub fn glyph_data(&self) -> Result<Arc<GlyphData>> {
        match self.active() {
            Some(doc) => self.glyph_data_of(doc),
            None => self.user_glyph_data.merged.clone().map_or_else(glyph_data::builtin, Ok),
        }
    }

    /// The active document's effective glyph properties, up to date with its font and glyph
    /// data. Only the glyphs that changed since the last call are computed again.
    pub fn effective_props(&mut self) -> Result<Arc<PropsCache>> {
        let doc = self.doc()?;
        let (id, font) = (doc.id, doc.font.clone());
        let data = self.glyph_data()?;
        let open: Vec<u64> = self.docs.iter().map(|d| d.id).collect();
        self.props.retain(|id, _| open.contains(id));
        let cache = self.props.entry(id).or_default();
        Arc::make_mut(cache).update(&font, &data);
        Ok(cache.clone())
    }

    /// Sets the active document's display strings (the texts of its Edit View tabs). This is
    /// view state, not an edit: it adds no undo step, and an unmodified document stays
    /// unmodified (`text.displayStrings`). Undo and redo keep them: a step that holds the strings
    /// replaced here takes the new ones.
    pub fn set_display_strings(&mut self, strings: Vec<String>) -> Result<()> {
        let doc = self.doc_mut()?;
        if *doc.font.display_strings == strings {
            return Ok(());
        }
        let unchanged = !doc.font_modified();
        let (old, new) = (doc.font.display_strings.clone(), Arc::new(strings));
        let with = |font: &Font| {
            let mut font = Font::clone(font);
            font.display_strings = new.clone();
            Arc::new(font)
        };
        let saved = doc.saved.clone();
        doc.font = with(&doc.font);
        if unchanged {
            doc.saved = doc.font.clone();
        }
        // The saved font may be one of the steps: it stays the same one in both places.
        let mut saved_step = None;
        for entry in doc.history.undo.iter_mut().chain(&mut doc.history.redo).filter(|e| e.font.display_strings == old) {
            let is_saved = Arc::ptr_eq(&entry.font, &saved);
            entry.font = with(&entry.font);
            if is_saved {
                saved_step = Some(entry.font.clone());
            }
        }
        if let Some(font) = saved_step.filter(|_| !unchanged) {
            doc.saved = font;
        }
        Ok(())
    }

    /// [`Session::glyph_data`] for one document.
    pub fn glyph_data_of(&self, doc: &DocState) -> Result<Arc<GlyphData>> {
        if !glyph_data::ignores_source_files(&doc.font)
            && let Some(d) = &doc.glyph_data.merged
        {
            return Ok(d.clone());
        }
        self.user_glyph_data.merged.clone().map_or_else(glyph_data::builtin, Ok)
    }

    /// Sets the user's custom glyph data files (name, bytes), in order: the app reads them from
    /// the `Info` folder of its settings folder ([`Session::load_user_info`]). Malformed files are skipped; the problems are returned.
    pub fn set_user_glyph_data(&mut self, files: &[(&str, &[u8])]) -> Vec<String> {
        let mut problems = Vec::new();
        let parsed = glyph_data::parse_files(files, &mut problems);
        let merged = glyph_data::merge(&[&parsed], &mut problems);
        self.user_glyph_data = glyph_data::CustomData { files: Arc::new(parsed), merged };
        self.glyph_data_revision += 1;
        for i in 0..self.docs.len() {
            self.remerge_doc(i, &mut problems);
        }
        problems
    }

    /// Sets the glyph data files that sit beside the active document's source (name, bytes).
    /// `file.open` reads them from disk; tests and the browser build hand them in. Malformed
    /// files are skipped; the problems are returned.
    pub fn set_source_glyph_data(&mut self, files: &[(&str, &[u8])]) -> Result<Vec<String>> {
        let i = self.active.filter(|i| *i < self.docs.len()).ok_or(EngineError::NoDocument)?;
        let mut problems = Vec::new();
        let parsed = glyph_data::parse_files(files, &mut problems);
        if let Some(doc) = self.docs.get_mut(i) {
            doc.glyph_data.files = Arc::new(parsed);
        }
        self.glyph_data_revision += 1;
        self.remerge_doc(i, &mut problems);
        Ok(problems)
    }

    /// Rebuilds a document's merged glyph data from the user's files and its own.
    fn remerge_doc(&mut self, i: usize, problems: &mut Vec<String>) {
        let user = self.user_glyph_data.files.clone();
        let Some(doc) = self.docs.get_mut(i) else { return };
        let own = doc.glyph_data.files.clone();
        doc.glyph_data.merged = if own.is_empty() { None } else { glyph_data::merge(&[&user, &own], problems) };
    }

    /// The position of the document with this id.
    pub fn position_of(&self, id: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.id == id)
    }

    pub fn docs_mut(&mut self) -> &mut [DocState] {
        &mut self.docs
    }

    pub fn set_active(&mut self, i: usize) -> Result<()> {
        if i >= self.docs.len() {
            return Err(EngineError::NoDocument);
        }
        self.active = Some(i);
        Ok(())
    }

    /// Runs the command `id`. See the crate docs for what every command guarantees. While an
    /// interaction runs, only queries, view commands and the commands of the settings run; editing commands wait for its
    /// commit or cancel.
    /// A top-level command that is not a read-only query goes into the event log ([`Session::events`]), with
    /// the documents it opened, saved or closed.
    ///
    /// The commands on the open dialog (`dialog.open`, `dialog.set`, …) run while an interaction runs, and it is what
    /// they preview, keep or run that is logged and journaled.
    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value> {
        if self.depth == 0
            && let Some(run) = cmd::registry::session_command(id)
        {
            return guard::catch_panic_in(id, || run(self, params)).unwrap_or_else(|panic| {
                // Whatever was open is put away: the document has the font the dialog opened on.
                self.depth = 0;
                self.forget_dialog();
                if self.interaction.is_some() {
                    self.cancel_now()?;
                }
                Err(EngineError::Internal(format!("`{id}` failed unexpectedly: {panic}")))
            });
        }
        let spec = cmd::registry::find(id);
        let logged = self.depth == 0 && !spec.is_some_and(|c| !c.journal);
        // Each open document's font before the command, to say in its event what it changed.
        let before: Vec<(u64, Arc<Font>)> = if logged { self.docs.iter().map(|d| (d.id, d.font.clone())).collect() } else { Vec::new() };
        if logged {
            self.observe_events();
        }
        // A view switch, a tool's view state or a setting changes no document, so it may change during a drag or a preview.
        let edits = spec.is_some_and(|c| c.journal) && !view_state::is_view_command(id) && !is_settings_command(id);
        let result = if self.depth == 0 && self.interaction.is_some() && edits {
            let why = self.dialog_in_the_way().unwrap_or_else(|| "an interaction is running: commit or cancel it first".into());
            self.refused_held = self.refused_held.wrapping_add(1);
            self.note_refused(id, params);
            Err(EngineError::Disabled(id.to_string(), why))
        } else {
            let script = (self.depth == 0 && id.starts_with("script.")).then(|| self.next_step());
            let result = self.run_command(id, params, true, |_| Ok(()));
            if let Some(first) = script {
                self.mark_outside(first);
            }
            result
        };
        if logged {
            self.log_command(id, result.as_ref().map(drop).map_err(ToString::to_string), &before);
        }
        result
    }

    /// Records a command run in the event log, with what it changed in each document against `before` (each
    /// document's id and font before it ran), then the documents it opened, saved or closed.
    fn log_command(&mut self, id: &str, result: std::result::Result<(), String>, before: &[(u64, Arc<Font>)]) {
        let active = self.active();
        let revision = active.map(|d| d.revision);
        let mut fields = changes::command_fields(before, &self.docs, active.map(|d| d.id), result.is_ok());
        if let Some(spec) = cmd::registry::find(id) {
            fields.insert("label".into(), json!(spec.label));
        }
        self.events.command(id, result, revision, fields);
        self.observe_events();
    }

    /// Finds the selected TrueType instructions in the font as it is now.
    pub fn follow_instructions(&mut self) {
        if let Some(selected) = &mut self.tool_state.instructor.selected
            && let Some(doc) = self.docs.iter().find(|doc| doc.id == selected.doc)
        {
            selected.follow(&doc.font);
        }
    }

    /// Records in the event log what changed since it last looked: documents opened, saved and closed, the active
    /// document, the settings, the extensions, the glyph data and the view switches.
    fn observe_events(&mut self) {
        self.follow_instructions();
        let marks = events::SessionMarks {
            settings: self.settings.clone(),
            extensions: (self.extensions.revision(), self.extensions.safe_mode),
            glyph_data: self.glyph_data_revision,
            view: self.view_switches,
            tools: self.tool_state.clone(),
        };
        self.events.observe(&self.docs, self.active);
        self.events.observe_session(marks);
    }

    /// The event log's entries after sequence number `since` (0: all it holds), oldest first, after recording
    /// the documents opened, saved or closed since it last looked: `events.list` on the control channel and MCP.
    pub fn events(&mut self, since: u64) -> events::EventPage {
        self.observe_events();
        self.events.after(since)
    }

    /// [`Session::events`] narrowed by `query`: the kinds and document it names, at most its `limit` entries.
    pub fn events_filtered(&mut self, query: &events::ListQuery) -> events::EventPage {
        self.observe_events();
        self.events.after_filtered(query)
    }

    /// Empties the event log and returns how many entries it held; sequence numbers keep counting.
    pub fn clear_events(&mut self) -> usize {
        self.events.clear()
    }

    /// Records a failure that was not a command run (a tool's input, a request the host refused) in the event
    /// log. The text is cut at [`events::MAX_EVENT_TEXT`] bytes.
    pub fn record_error(&mut self, message: &str) {
        self.events.error(message);
    }

    /// Records what a host saw happen outside the commands (the active tool, the edit selection) in the event log.
    /// `data` must be a JSON object; its top-level texts are cut at [`events::MAX_EVENT_TEXT`] bytes.
    pub fn record_host_event(&mut self, kind: events::HostEvent, data: Value) {
        self.events.host(kind, data);
    }

    /// The undo memory budget of each document, in bytes ([`UNDO_BYTES`] unless set).
    pub fn undo_budget(&self) -> usize {
        self.undo_budget.unwrap_or(UNDO_BYTES)
    }

    /// Sets the undo memory budget of each document, in bytes, from the next change on. Tests use a
    /// small one to see steps dropped.
    pub fn set_undo_budget_for_tests(&mut self, bytes: usize) {
        self.undo_budget = Some(bytes);
    }

    /// Runs the query `id` without writing it to the command log, for views that read engine
    /// state on every frame. A command that is not a query is refused.
    pub fn query(&mut self, id: &str, params: &Value) -> Result<Value> {
        let spec = cmd::registry::lookup(id)?;
        if spec.journal {
            return Err(EngineError::Disabled(id.to_string(), "it changes the document: run it as a command".into()));
        }
        self.run_command(id, params, false, |_| Ok(()))
    }

    /// Runs `spec` with locked paths kept as [`locks::path_rule`] says. A step of a batch goes by its own rule, one that another
    /// command runs by that of the command.
    fn run_spec(&mut self, spec: &CommandSpec, params: &Value) -> Result<Value> {
        let own = self.depth <= 1 || self.batch.is_some();
        let outer = (self.path_rule, self.path_reach.clone(), std::mem::take(&mut self.held_glyphs));
        let outer_layers = (std::mem::take(&mut self.held_layers), self.target_glyph.clone(), self.passes_layer_locks);
        let outer_target = self.target_layer.clone();
        if own {
            (self.path_rule, self.path_reach) = (locks::path_rule(spec.id, params), locks::reach(spec.id, params));
            self.target_glyph = params.get("glyph").and_then(Value::as_str).map(str::to_string);
            self.passes_layer_locks = locks::passes_layer_locks(spec.id, params);
            self.target_layer = params.get("layer").and_then(Value::as_str).filter(|_| !spec.id.starts_with("layers.")).map(str::to_string);
        }
        let proposing = self.proposing;
        self.proposing |= proposals::proposes(spec.id);
        let out = cmd::off_grid::run(spec.id, params, || first_thing::run(self, spec, params));
        self.proposing = proposing;
        (self.path_rule, self.path_reach) = (outer.0, outer.1);
        let held = std::mem::replace(&mut self.held_glyphs, outer.2);
        let layers = std::mem::replace(&mut self.held_layers, outer_layers.0);
        (self.target_glyph, self.passes_layer_locks) = (outer_layers.1, outer_layers.2);
        self.target_layer = outer_target;
        out.map(|reply| locks::list_held(locks::list_held(reply, &held, locks::LOCKED_PATH), &layers, locks::LOCKED_LAYER))
    }

    /// [`Session::execute`] without the interaction rule. `record`: journal the command when it
    /// succeeds. `accept` judges the outcome before it is kept; its error rolls the command back.
    fn run_command(&mut self, id: &str, params: &Value, record: bool, accept: impl Fn(&Session) -> Result<()>) -> Result<Value> {
        let refused = self.refused_away;
        let done = self.run_any_command(id, params, record, accept);
        if self.refused_away != refused {
            self.note_refused(id, params);
        }
        done
    }

    fn run_any_command(&mut self, id: &str, params: &Value, record: bool, accept: impl Fn(&Session) -> Result<()>) -> Result<Value> {
        let spec = cmd::registry::lookup(id)?;
        if let Some(why) = cmd::cannot_run(spec, self, params) {
            return Err(EngineError::Disabled(id.to_string(), why));
        }
        if selection_targets::ignores_side(spec, params) {
            return Err(EngineError::BadParams { command: id.to_string(), message: "`side`: it works on the letter itself".to_owned() });
        }
        self.keep_off(spec, params)?;
        if self.depth >= MAX_DEPTH {
            return Err(EngineError::Internal(format!("commands nested more than {MAX_DEPTH} deep at `{id}`")));
        }
        if self.depth == 0 {
            self.agent_refused = false;
        }
        if self.for_agent {
            agent_rules::refuse(self, id, params)?;
        }
        // Steps a command runs itself are its own business; what a request names is checked.
        let checked = match (self.depth, file_access::current()) {
            (0, Some(roots)) => Some(file_access::command::check(self, spec, params, &roots)?),
            _ => None,
        };
        let params = checked.as_ref().unwrap_or(params);
        work::check()?;
        let _level = work::enter();
        if self.depth > 0 {
            // A step of another command: the outer call owns the snapshot and the journal. The
            // modules are read again, so a step sees what an earlier step installed or removed.
            let _modules = extensions::ModuleScope::enter(&self.extensions);
            self.depth += 1;
            let files = glyphcraft_format::written::mark();
            // Each step of an agent's gives up work only with its own `discard`.
            // A batch is judged by its steps.
            let work = (self.for_agent && id != "command.batch").then(|| agent_rules::Work::of(self));
            let open: Option<Vec<u64>> = self.for_agent.then(|| self.docs.iter().map(|doc| doc.id).collect());
            let projects: Vec<u64> = self.projects().iter().map(|p| p.id).collect();
            let r = self.run_spec(spec, params);
            self.depth -= 1;
            // What a font or project the step opened links to: the later steps add nothing to it.
            if let Some(open) = open {
                let new = |owner| match owner {
                    agent_rules::Owner::Font(id) => !open.contains(&id),
                    agent_rules::Owner::Project(id) => !projects.contains(&id),
                };
                let opened = agent_rules::links(self, new);
                self.opened_links.extend(opened);
            }
            // Judged also after a step that failed, which may have done part of its work.
            let r = match work.map_or(Ok(()), |work| work.judge_step(self, id, params)) {
                Ok(()) => r,
                Err(e) => {
                    self.agent_refused = true;
                    r.and(Err(e))
                }
            };
            // The next step may read what this one wrote.
            if glyphcraft_format::written::mark() != files {
                self.wrote_files();
            }
            return r;
        }
        self.docs.iter_mut().for_each(|doc| doc.includes.begin_command());
        // Read before the command runs: it may rename or remove what is chosen.
        let marked = (record && spec.journal).then(|| cmd::macro_chosen::mark(self.font().ok()?, &self.extensions, id, params)).flatten();
        // Named before the command runs too: it may close a font or save it under another name.
        let named = doc_ref::lasting(&self.docs, id, params);
        let marked = marked.map(|m| doc_ref::lasting(&self.docs, id, &m).into_owned());
        // Snapshot for rollback. It copies pointers and labels, no glyph data, but it does walk
        // each document's history, so queries (which change nothing) skip it.
        self.opened_links.clear();
        self.redo_given_up.clear();
        let judged = self.for_agent.then(|| agent_rules::Before::of(self));
        self.agent_had = judged.as_ref().map(agent_rules::Before::had);
        self.request_discard = if self.for_agent { serde_json::json!({ "discard": params.get("discard") }) } else { Value::Null };
        let snapshot = (spec.journal || judged.is_some()).then(|| {
            let view = (self.view_switches, self.tool_state.clone());
            (self.docs.clone(), self.active, self.untitled, self.settings.clone(), self.projects.clone(), view)
        });
        let macros = self.extensions.macros_revision;
        let _modules = extensions::ModuleScope::enter(&self.extensions);
        self.depth = 1;
        self.font_changes.begin_command();
        self.upkeep = Upkeep::default();
        self.hold = None;
        self.saves.clear();
        self.put_back.clear();
        self.dropped_steps.clear();
        self.elsewhere = false;
        self.note_target(id, params);
        let files = glyphcraft_format::written::mark();
        let (outcome, written) = glyphcraft_format::written::collect(|| {
            guard::catch_panic_in(id, || {
                cmd::host_steps::look_ahead(self, id, params)?;
                self.run_spec(spec, params)
            })
        });
        self.depth = 0;
        self.path_rule = PathRule::default();
        self.path_reach = Reach::default();
        self.held_glyphs.clear();
        self.held_layers.clear();
        self.target_glyph = None;
        self.passes_layer_locks = false;
        self.target_layer = None;
        if glyphcraft_format::written::mark() != files {
            self.wrote_files();
        }
        let result = match outcome {
            Ok(r) => r
                .and_then(|v| {
                    self.realign_after(id, snapshot.as_ref().filter(|_| spec.journal).map(|s| s.0.as_slice()))
                        .map(|upkeep| with_hint_upkeep(v, upkeep))
                })
                .and_then(|v| accept(self).map(|()| v))
                .and_then(|v| match &snapshot {
                    Some((before, ..)) if !self.away.is_empty() => self.left_alone(before).map(|()| v),
                    _ => Ok(v),
                })
                .and_then(|v| match &judged {
                    Some(before) => before.judge(self, id, params).map(|()| v),
                    None => Ok(v),
                }),
            Err(panic) => Err(EngineError::Internal(format!("`{id}` failed unexpectedly: {panic}"))),
        };
        // What an edit created that a UFO document's file cannot hold (previews and queries skip it).
        let result = match (result, &snapshot) {
            (Ok(v), Some((before, ..))) if record && spec.journal => Ok(cmd::format_warnings::attach(&self.docs, before, id, v)),
            (r, _) => r,
        };
        // A cancel the command did not stop at undoes it here; from here on it is too late. Files already written
        // stand, so a command that wrote some is kept.
        let result = result.and_then(|v| {
            if written.count > 0 {
                work::keep();
            } else if spec.journal {
                work::seal()?;
            }
            Ok(v)
        });
        if record {
            let window = self.host_steps.is_some();
            let (journal, elsewhere) = (spec.journal, self.elsewhere);
            let run =
                extensions::Ran { command: id, params: &named, docs: &self.docs, marked, journal, elsewhere, window, in_batch: self.batch.is_some() };
            if let Some(left_out) = self.extensions.after_command(run, &result) {
                self.events.error(&left_out);
            }
        }
        if let Ok(reply) = &result {
            cmd::note_export(self, reply, &written.files);
        }
        let dropped = std::mem::take(&mut self.dropped_steps);
        match result {
            Ok(value) => {
                if let Some(before) = &judged {
                    before.put_back(self);
                }
                for message in dropped {
                    self.events.error(&message);
                }
                // A preview is told with the font its interaction began from, a step of a host's `one_step` with the whole of it.
                if record
                    && spec.journal
                    && self.batch.is_none()
                    && let Some((before, ..)) = &snapshot
                {
                    let kind = match id {
                        "edit.undo" => ChangeKind::Undo,
                        "edit.redo" => ChangeKind::Redo,
                        _ => ChangeKind::Edit,
                    };
                    self.tell_changes(kind, before);
                }
                if spec.journal && record {
                    self.keep_in_journal(id, params);
                }
                Ok(value)
            }
            Err(e) => {
                if let Some((mut docs, active, untitled, settings, projects, view)) = snapshot {
                    if written.count > 0 {
                        cmd::keep_file_notes(&self.docs, &mut docs);
                    }
                    (self.docs, self.active, self.untitled, self.settings, self.projects) = (docs, active, untitled, settings, projects);
                    (self.view_switches, self.tool_state) = view;
                }
                if self.extensions.macros_revision != macros {
                    crate::macros::read_again(&mut self.extensions);
                }
                Err(e)
            }
        }
    }

    /// The journal holds no tab of the window, whose ids are good for one command.
    fn keep_in_journal(&mut self, id: &str, params: &Value) {
        let params = if self.host_steps.is_some() { text_session::without_window_tabs(params).into_owned() } else { params.clone() };
        self.journal.push((id.to_string(), params));
        if self.journal.len() > JOURNAL_LIMIT {
            let extra = self.journal.len() - JOURNAL_LIMIT;
            self.journal.drain(..extra);
        }
    }

    /// Re-aligns the composites that follow what command `id` changed in each open document,
    /// in place, as part of the command's own undo step. `before` is the documents as they were
    /// (`None` for a query). Undo and redo put back fonts as they were and are left alone; a
    /// document the command opened has no `before` and is not aligned. Previews run through
    /// [`Session::run_command`], so each preview is aligned too. What a save made of the font to
    /// write it, and a version of the file put back, is no change to follow ([`since_saves`]).
    ///
    /// Returned is what all edits of the command removed or unlinked of the hints and links on nodes that went.
    fn realign_after(&mut self, id: &str, before: Option<&[DocState]>) -> Result<glyphcraft_hinting::RemapReport> {
        let mut upkeep = std::mem::take(&mut self.upkeep);
        let saves = std::mem::take(&mut self.saves);
        let Some(before) = before else { return Ok(upkeep.total()) };
        if matches!(id, "edit.undo" | "edit.redo") {
            return Ok(upkeep.total());
        }
        self.follow_first_drawings(before);
        let stamp = self.stamp();
        let data = self.docs.iter().map(|doc| self.glyph_data_of(doc)).collect::<Result<Vec<_>>>()?;
        let mut outcome = Ok(());
        for (doc, data) in self.docs.iter_mut().zip(&data) {
            let Some(old) = before.iter().find(|d| d.id == doc.id) else { continue };
            let from = since_saves(&old.font, doc.id, &saves);
            match realigned(id, &from, &doc.font, data, doc.id, &mut doc.ids, stamp.as_deref(), &mut upkeep, Some(&self.put_back)) {
                Ok(Some(font)) => doc.font = font,
                Ok(None) => {}
                Err(e) => {
                    outcome = Err(e);
                    break;
                }
            }
            // Glyphs put back as they were saved, and the letters built of them, have new dates. When nothing else was changed,
            // the font is the saved one.
            let puts_back = self.put_back.iter().any(|(of, _)| *of == doc.id);
            if puts_back && doc.font_modified() && font_record::same_font_but_dates(&doc.font, &doc.saved) {
                doc.font = Arc::clone(&doc.saved);
            }
        }
        outcome.map(|()| upkeep.total())
    }

    /// Gives the parts of built letters that command `id` drew first their default anchors
    /// (`glyphcraft_components::first_places`), as part of the command's own undo step. The letters follow in
    /// [`Session::realign_after`].
    fn follow_first_drawings(&mut self, before: &[DocState]) {
        let mut changed: Vec<(u64, Arc<Font>)> = Vec::new();
        for doc in &self.docs {
            let Some(old) = before.iter().find(|d| d.id == doc.id) else { continue };
            if glyphcraft_components::first_places::drawn_now(&old.font, &doc.font).is_empty() {
                continue;
            }
            let Ok(data) = self.glyph_data_of(doc) else { continue };
            changed.extend(with_first_anchors(&old.font, &doc.font, &data).map(|next| (doc.id, Arc::new(next))));
        }
        for (id, font) in changed {
            if let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) {
                doc.font = font;
            }
        }
    }

    /// Tells the session that the running command saved document `doc`, or took it back to a version of its file: its font
    /// was `before` until then and is `after` as that file reads.
    pub fn note_file(&mut self, doc: u64, before: Arc<Font>, after: Arc<Font>) {
        self.saves.push(SavedFont { doc, before, after });
    }

    /// Tells the session that the running command put `glyphs` of the active document back as they were saved: that sets no
    /// sides ([`spaced`]).
    pub fn note_put_back(&mut self, glyphs: impl IntoIterator<Item = String>) -> Result<()> {
        let doc = self.doc()?.id;
        self.put_back.extend(glyphs.into_iter().map(|glyph| (doc, glyph)));
        Ok(())
    }

    /// Starts an interaction on the active document: a drag, or a dialog with a live preview.
    /// The font as it is now is the snapshot every [`Session::preview`] starts from. One
    /// interaction runs at a time, outside commands and batches, and none begins while a dialog is open
    /// (`dialog.open`), which holds its own.
    pub fn begin(&mut self, label: &str) -> Result<()> {
        self.not_in_a_dialog()?;
        self.begin_now(label)
    }

    /// Refuses while a dialog is open.
    fn not_in_a_dialog(&self) -> Result<()> {
        self.dialog_in_the_way().map_or(Ok(()), |why| Err(EngineError::Interaction(why)))
    }

    /// [`Session::begin`], for the open dialog too.
    pub fn begin_now(&mut self, label: &str) -> Result<()> {
        if self.interaction.is_some() {
            return Err(EngineError::Interaction("an interaction is already running: commit or cancel it first".into()));
        }
        if self.depth > 0 || self.batch.is_some() {
            return Err(EngineError::Interaction("an interaction cannot begin inside a command".into()));
        }
        self.not_away(self.doc()?.id)?;
        let doc = self.doc()?;
        let id = doc.id;
        self.interaction = Some(Interaction {
            label: label.into(),
            step: undo_steps::next_number(),
            doc: id,
            before: doc.font.clone(),
            ids: doc.ids,
            furthest: doc.ids,
            revision: doc.revision,
            last: None,
            renames: Arc::default(),
            unchecked: false,
            in_full: false,
            one_edit: false,
            elsewhere: false,
        });
        self.committed = None;
        self.events.interaction("begun", label, id, serde_json::Map::new());
        Ok(())
    }

    /// The label of the running interaction, if one runs.
    pub fn interaction(&self) -> Option<&str> {
        self.interaction.as_ref().map(|i| i.label.as_ref())
    }

    /// The font the running interaction began from, which cancelling it gives back.
    pub fn interaction_start(&self) -> Option<&Font> {
        self.interaction.as_ref().map(|i| i.before.as_ref())
    }

    /// From here on, commands leave out the checks that take long, as those of a preview do. For a copy of the font that shows
    /// what a change will be like: what it holds is only good to keep unless [`Session::left_out_checks`].
    pub fn leave_out_checks(&mut self) {
        self.quick = Some(false);
    }

    /// Whether a command left out a check since [`Session::leave_out_checks`].
    pub fn left_out_checks(&self) -> bool {
        self.quick == Some(true)
    }

    /// Whether the last preview left out a check that takes long, so that the commit can end in something else.
    pub fn is_unchecked(&self) -> bool {
        self.interaction.as_ref().is_some_and(|it| it.unchecked)
    }

    /// Whether what runs is a preview, which changes nothing that a cancel would not take back.
    pub fn is_previewing(&self) -> bool {
        self.interaction.is_some()
    }

    /// The active document's font without what a running preview made of it.
    pub fn font_before_preview(&self) -> Result<Arc<Font>> {
        let doc = self.doc()?;
        Ok(Arc::clone(self.interaction.as_ref().filter(|it| it.doc == doc.id).map_or(&doc.font, |it| &it.before)))
    }

    /// Whether what runs is a preview, which has to be quick: then a check that takes long is left out, and the commit makes it.
    pub fn leaves_out_checks(&mut self) -> bool {
        if let Some(left) = &mut self.quick {
            *left = true;
            return true;
        }
        match &mut self.interaction {
            Some(it) if !it.in_full => {
                it.unchecked = true;
                true
            }
            _ => false,
        }
    }

    /// Runs an editing command on the interaction's snapshot, replacing the previous preview,
    /// without history or journal. A preview that fails changes nothing: the previous one stays
    /// shown. Undo, redo and commands that open, close or switch documents, write files or change the settings or the
    /// view cannot be previewed: a cancel would not take that back. An open dialog's interaction takes its previews from
    /// `dialog.set` alone.
    pub fn preview(&mut self, id: &str, params: &Value) -> Result<Value> {
        self.not_in_a_dialog()?;
        self.preview_now(id, params)
    }

    /// [`Session::preview`], for the open dialog too.
    pub(crate) fn preview_now(&mut self, id: &str, params: &Value) -> Result<Value> {
        let (doc_id, before, ids, label) = match &self.interaction {
            Some(i) => (i.doc, i.before.clone(), i.ids, i.label.clone()),
            None => return Err(EngineError::Interaction("no interaction is running: begin one first".into())),
        };
        let spec = cmd::registry::lookup(id)?;
        if !spec.journal || matches!(id, "edit.undo" | "edit.redo") || view_state::is_view_command(id) || edit_tabs::TAB_COMMANDS.contains(&id) {
            return Err(EngineError::Interaction(format!("`{id}` cannot be previewed: only editing commands can")));
        }
        if spec.writes_files {
            return Err(EngineError::Interaction(format!("`{id}` cannot be previewed: it writes files")));
        }
        let i = self.interaction_doc(doc_id)?;
        let kept = (self.settings.clone(), self.view_switches, self.tool_state.clone());
        let views = self.docs.get(i).map(DocState::kept_views);
        let doc = self.docs.get_mut(i).ok_or(EngineError::NoDocument)?;
        let (shown, shown_revision) = (std::mem::replace(&mut doc.font, before.clone()), doc.revision);
        doc.ids = ids;
        let count = self.docs.len();
        let was_unchecked = self.interaction.as_mut().is_some_and(|it| std::mem::take(&mut it.unchecked));
        // The batch state keeps `edit` from recording undo steps; it is discarded afterwards.
        self.batch = Some(Batch { label: "".into(), before: Vec::new() });
        let result = self.run_command(id, params, false, |s| {
            if s.docs.len() != count || s.active != Some(i) {
                Err(EngineError::Interaction(format!("`{id}` cannot be previewed: it opens, closes or switches documents")))
            } else if s.settings != kept.0 || s.view_switches != kept.1 || s.tool_state != kept.2 || s.docs.get(i).map(DocState::kept_views) != views
            {
                Err(EngineError::Interaction(format!("`{id}` cannot be previewed: it changes the settings or the view")))
            } else {
                Ok(())
            }
        });
        let made = self.batch.take().and_then(|b| b.before.into_iter().find(|b| b.doc == doc_id));
        let doc = self.docs.get_mut(i).ok_or(EngineError::NoDocument)?;
        if let Some(it) = &mut self.interaction {
            it.furthest.go_on_from(doc.ids);
        }
        match result {
            Ok(value) => {
                doc.revision = if Arc::ptr_eq(&doc.font, &shown) { shown_revision } else { next_revision() };
                let changed = changes::between(&before, &doc.font);
                let (renames, one_edit) = made.map(|made| (made.renames.pairs(), made.one_edit)).unwrap_or_default();
                if let Some(it) = &mut self.interaction {
                    it.last = Some((id.to_string(), params.clone()));
                    it.renames = Arc::clone(&renames);
                    it.one_edit = one_edit;
                    it.elsewhere = self.elsewhere;
                }
                let after = Arc::clone(&doc.font);
                self.font_changes.note(FontChange {
                    document: doc_id,
                    before,
                    after,
                    renames,
                    one_edit,
                    steps: Vec::new(),
                    kind: ChangeKind::Preview,
                });
                let mut fields = serde_json::Map::new();
                fields.insert("command".into(), json!(id));
                fields.insert("changes".into(), changed.to_json());
                self.events.interaction("previewed", &label, doc_id, fields);
                Ok(value)
            }
            Err(e) => {
                (doc.font, doc.revision) = (shown, shown_revision);
                if let Some(it) = &mut self.interaction {
                    it.unchecked = was_unchecked;
                }
                Err(e)
            }
        }
    }

    /// Runs the last preview once more, with the checks it left out. Its reply is [`Session::committed`]. One that fails now
    /// leaves the preview as it is shown.
    fn check_preview(&mut self) -> Result<()> {
        self.committed = None;
        let Some(it) = self.interaction.as_mut().filter(|it| it.unchecked) else { return Ok(()) };
        let Some((id, params)) = it.last.clone() else { return Ok(()) };
        it.in_full = true;
        let reply = self.preview_now(&id, &params);
        if let Some(it) = &mut self.interaction {
            it.in_full = false;
        }
        match reply {
            Ok(reply) => self.committed = Some(reply),
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => self.events.error(&format!("`{id}` was kept as previewed, without its last check: {e}")),
        }
        Ok(())
    }

    /// What the last commit's command replied, when it ran once more for the commit: with checks that its previews left out, it can
    /// have left a layer as it was that they changed.
    pub fn committed(&self) -> Option<&Value> {
        self.committed.as_ref()
    }

    /// Ends the interaction, keeping the last preview as one undo step labelled with the
    /// interaction's label, and journals the last previewed command. Returns whether the font
    /// changed (an interaction that changed nothing leaves no undo step and no journal entry).
    ///
    /// A command whose previews left out a check that takes long runs once more for it, which can change what is kept
    /// ([`Session::committed`]). When that is cancelled, the interaction goes on with its last preview.
    ///
    /// A commit that changed the font, or failed, goes into the event log as its last previewed command. An open
    /// dialog's interaction is committed by `dialog.confirm` alone.
    pub fn commit(&mut self) -> Result<bool> {
        self.not_in_a_dialog()?;
        self.commit_now()
    }

    /// [`Session::commit`], for the open dialog too.
    pub fn commit_now(&mut self) -> Result<bool> {
        self.check_preview()?;
        let last = self.interaction.as_ref().and_then(|it| it.last.as_ref()).map(|(id, _)| id.clone());
        let before: Vec<(u64, Arc<Font>)> = self.interaction.as_ref().map(|it| vec![(it.doc, it.before.clone())]).unwrap_or_default();
        let ending = self.interaction.as_ref().map(|it| (it.label.clone(), it.doc));
        let result = self.commit_interaction();
        if let Some(id) = &last
            && !matches!(result, Ok(false))
        {
            self.log_command(id, result.as_ref().map(drop).map_err(ToString::to_string), &before);
        }
        if let Some((label, doc)) = ending {
            let mut fields = serde_json::Map::new();
            match &result {
                Ok(changed) => {
                    fields.insert("command".into(), json!(last));
                    fields.insert("changed".into(), json!(changed));
                    self.events.interaction("committed", &label, doc, fields);
                }
                Err(e) => {
                    fields.insert("error".into(), json!(e.to_string()));
                    self.events.interaction("cancelled", &label, doc, fields);
                }
            }
        }
        result
    }

    fn commit_interaction(&mut self) -> Result<bool> {
        let it = self.interaction.take().ok_or_else(|| EngineError::Interaction("no interaction is running".into()))?;
        let Some(i) = self.position_of(it.doc) else { return Ok(false) };
        let stamp = self.stamp();
        let budget = self.undo_budget();
        let data = self.glyph_data_of(self.docs.get(i).ok_or(EngineError::NoDocument)?)?;
        let doc = self.docs.get_mut(i).ok_or(EngineError::NoDocument)?;
        doc.ids.go_on_from(it.furthest);
        if Arc::ptr_eq(&doc.font, &it.before) || doc.font.same_as(&it.before) {
            doc.font = it.before;
            doc.scope = Default::default();
            self.font_changes.note(FontChange::cancelled(doc));
            return Ok(false);
        }
        // Each preview was aligned as it ran (`run_command`); this catches a font changed by
        // other means meanwhile. A failure ends the interaction as a cancel would.
        // What it would unlink has nobody to be told to: the reply of the preview is out.
        let mut upkeep = Upkeep::default();
        let doc = self.docs.get_mut(i).ok_or(EngineError::NoDocument)?;
        let aligned = realigned(&it.label, &it.before, &doc.font, &data, it.doc, &mut doc.ids, stamp.as_deref(), &mut upkeep, Some(&self.put_back));
        let doc = self.docs.get_mut(i).ok_or(EngineError::NoDocument)?;
        match aligned {
            Ok(Some(font)) => {
                doc.font = font;
                doc.bump_revision();
            }
            Ok(None) => {}
            Err(e) => {
                doc.font = it.before;
                doc.bump_revision();
                self.font_changes.note(FontChange::cancelled(doc));
                return Err(e);
            }
        }
        text_session::follow_glyphs(doc, &it.before, &it.renames);
        doc.note_renames(&it.renames);
        let marked = it.last.as_ref().and_then(|(id, params)| cmd::macro_chosen::mark(&it.before, &self.extensions, id, params));
        // The numbers grow along the undo list, also when something else made a step meanwhile.
        let later = doc.history.undo.last().is_some_and(|newest| newest.step > it.step);
        let step = if later { undo_steps::next_number() } else { it.step };
        let steps = doc.last_step_change();
        let dropped = push_numbered(doc, step, it.label, Arc::clone(&it.before), it.revision, Arc::clone(&it.renames), budget);
        doc.history.newest_is_one_edit(it.one_edit);
        self.font_changes.note(FontChange { kind: ChangeKind::Commit, ..FontChange::made(doc, it.before, it.renames, steps) });
        if let Some(dropped) = dropped {
            self.note_dropped(dropped);
        }
        if let Some(entry) = it.last {
            // The interaction counts as one top-level command, its last preview's: the command
            // log and a running macro recording see it once.
            let (command, params) = (&entry.0, &entry.1);
            let named = doc_ref::lasting(&self.docs, command, params);
            let marked = marked.map(|m| doc_ref::lasting(&self.docs, command, &m).into_owned());
            let (elsewhere, window) = (it.elsewhere, self.host_steps.is_some());
            let run = extensions::Ran { command, params: &named, docs: &self.docs, marked, journal: true, elsewhere, window, in_batch: false };
            if let Some(left_out) = self.extensions.after_command(run, &Ok(Value::Null)) {
                self.events.error(&left_out);
            }
            self.keep_in_journal(command, params);
        }
        Ok(true)
    }

    /// Ends the interaction and puts the snapshot back: the document's font is the very font it
    /// was when the interaction began. An open dialog closes with it, also one that runs its command on OK and so
    /// holds no interaction.
    pub fn cancel(&mut self) -> Result<()> {
        if self.forget_dialog() && self.interaction.is_none() {
            return Ok(());
        }
        self.cancel_now()
    }

    /// Ends the interaction alone.
    pub(crate) fn cancel_now(&mut self) -> Result<()> {
        let it = self.interaction.take().ok_or_else(|| EngineError::Interaction("no interaction is running".into()))?;
        self.events.interaction("cancelled", &it.label, it.doc, serde_json::Map::new());
        if let Some(doc) = self.position_of(it.doc).and_then(|i| self.docs.get_mut(i)) {
            doc.ids.go_on_from(it.furthest);
            doc.scope = Default::default();
            if !Arc::ptr_eq(&doc.font, &it.before) {
                doc.font = it.before;
                doc.bump_revision();
            }
            self.font_changes.note(FontChange::cancelled(doc));
        }
        self.follow_instructions();
        Ok(())
    }

    /// The position of the interaction's document; it must still be the active one.
    fn interaction_doc(&mut self, id: u64) -> Result<usize> {
        match self.position_of(id) {
            Some(i) if self.active == Some(i) => Ok(i),
            Some(_) => Err(EngineError::Interaction("the interaction's document is no longer the active one".into())),
            None => {
                if let Some(it) = self.interaction.take() {
                    self.events.interaction("cancelled", &it.label, it.doc, serde_json::Map::new());
                }
                Err(EngineError::Interaction("the interaction's document was closed".into()))
            }
        }
    }

    /// A summary of the session for agents and UIs: `document.inspect` on the control channel and MCP. A document's
    /// `id` is the `document` its events carry; `interaction` is the running one (`Session::begin`), `dialog` the open
    /// one ([`Session::dialog_state`]), and `projects` lists the open projects as `project.list` does.
    pub fn inspect(&self) -> Value {
        let docs: Vec<Value> = self
            .docs
            .iter()
            .enumerate()
            .map(|(i, d)| {
                json!({
                    "index": i,
                    "id": d.id,
                    "active": self.active == Some(i),
                    "title": d.title,
                    "path": d.path.as_ref().map(|p| p.to_string_lossy()),
                    "modified": d.modified(),
                    "revision": d.revision,
                    "familyName": d.font.family_name,
                    "glyphs": d.font.glyphs.len(),
                    "masters": d.font.masters.iter().map(|m| json!({"id": m.id, "name": m.name})).collect::<Vec<_>>(),
                    "undo": newest_labels(&d.history.undo),
                    "redo": newest_labels(&d.history.redo),
                    "undoCount": d.history.undo.len(),
                    "redoCount": d.history.redo.len(),
                    "canUndo": !d.history.undo.is_empty(),
                    "canRedo": !d.history.redo.is_empty(),
                    "viewOnly": d.view_only(),
                    "format": format_name(if d.view_only() && d.ext::<NewerFile>().is_some() {
                        glyphcraft_model::SourceFormat::Native
                    } else {
                        d.file_format()
                    }),
                    "face": d.collection_face(),
                })
            })
            .collect();
        let interaction = self.interaction.as_ref().map(|i| json!({"label": i.label.as_ref(), "document": i.doc}));
        let projects: Vec<Value> = self.projects().iter().map(|p| p.summary()).collect();
        json!({
            "documents": docs,
            "active": self.active,
            "interaction": interaction,
            "dialog": self.dialog_state(),
            "projects": projects,
            "activeProject": self.active_project().map(|p| p.id),
        })
    }
}
