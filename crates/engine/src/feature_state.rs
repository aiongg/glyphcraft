//! The last feature compile of each open document (M8.15; `docs/plans/M8.md` § 3, The preview
//! font): the preview font, its feature list and the diagnostics, for the Features menu, Edit
//! View shaping, inline errors and `font.features.listErrors`.
//!
//! Rows: `features.menuNeedsCompile` (the state), `fontInfo.features.inlineErrors`,
//! `textPreview.shaping` (the shared build).
//!
//! Session state only: not undoable, never saved, dropped when the document closes. A compile
//! records the document revision it read and a hash of what it compiled (the assembled code,
//! the glyph order with the code points, the master), so `font.features.compile` asked again for
//! the same code reuses the result instead of compiling it again. The result describes the font
//! while that hash and the hash of the entries' stored code are unchanged
//! ([`FeatureState::is_current`]): moving a node or editing a width keeps the diagnostics, an
//! edit to the code or to the glyph set does not, and neither does a change of an included file on disk, once it
//! was looked for ([`crate::kept_files`]). One compile is kept per open document, for each reader
//! ([`crate::file_access::PerReader`]): a compile made for the person may name included files, or hold their rules, that a
//! request confined to a folder must not hear of.
//!
//! The code is compiled once per document revision, master and state of the included files: `font.features.compile` and
//! Text Preview both build through [`build_previews`], which gives Edit View's font, Text
//! Preview's font and the diagnostics from one compile, and each leaves its build in
//! [`PreviewBuilds`] for the other to take.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use glyphcraft_compile::automatic::AutomaticCode;
use glyphcraft_compile::preview::{PreviewBuild, PreviewFont};
use glyphcraft_compile::{CompileError, Options};
use glyphcraft_fea::FeatureSummary;
use glyphcraft_features::EntryDiagnostic;
use glyphcraft_model::Font;

use crate::cmd::features_targets::{TargetCheck, TargetsKey, targets_key};
use crate::cmd::registry::SlotInit;
use crate::file_access::{PerReader, Reader};
use crate::{DocState, Session};

/// The result of one `font.features.compile`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureState {
    /// The document revision ([`DocState::revision`]) the compile read.
    pub revision: u64,
    /// The master compiled.
    pub master: String,
    /// The preview font; `None` when the compile failed.
    pub preview: Option<Arc<PreviewFont>>,
    /// The features of the preview font, in feature-list order (empty when it failed).
    pub features: Vec<FeatureSummary>,
    /// Errors and warnings, mapped to the entries. A diagnostic's index here is its id in
    /// `font.features.listErrors` and `applyFix`.
    pub diagnostics: Vec<EntryDiagnostic>,
    /// Why the preview font could not be built, when the code itself compiles.
    pub preview_message: Option<String>,
    /// The hash of the compiler's input: the assembled files, the glyph order with the code
    /// points, the master and the include folder.
    pub source_hash: u64,
    /// [`FeatureState::source_hash`] with the entries as they are stored, where an export writes the automatic ones anew;
    /// it tells a change of the font without writing them. Zero when they do not assemble.
    pub stored_hash: u64,
    /// The hash of the stored code of every entry, which the diagnostics' places are ranges of.
    pub code_hash: u64,
    /// The included files the compile read ([`crate::kept_files::IncludesSeen::key`]).
    pub includes: u64,
}

/// What a document's last compile says of the document as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// It describes the document.
    Current,
    /// Everything that is known is as the compile read it, but the automatic code an export writes would have to be
    /// written again to tell whether it is the same (after an added anchor, say). The next compile tells.
    Unsure,
    /// The document moved on.
    Outdated,
}

impl FeatureState {
    /// The compile describes the document as it is now, as far as is known ([`Standing::Unsure`] counts). The places of
    /// its diagnostics are right in the stored code.
    pub fn is_current(&self, s: &Session, doc: &DocState) -> bool {
        self.standing(s, doc) != Standing::Outdated
    }

    /// Whether the compile describes the document as it is now: it read this revision and the included files as they are,
    /// or the compiler's input is the one it read ([`FeatureState::source_hash`]). The answer for a later revision is kept
    /// per document, so asking again each frame assembles the code once per edit, and once more when automatic code was
    /// written since, which may settle it.
    pub fn standing(&self, s: &Session, doc: &DocState) -> Standing {
        let includes = s.includes_seen(doc).key;
        if self.revision == doc.revision && self.includes == includes {
            return Standing::Current;
        }
        // Zero: the code did not assemble, and nothing was hashed.
        if self.source_hash == 0 {
            return Standing::Outdated;
        }
        let answers = found(s).map(|f| f.answers.clone()).unwrap_or_default();
        let written = s.automatic_code_of(doc).count();
        let key = (doc.revision, self.source_hash, includes);
        let answered = |(k, count, standing): &(AnswerKey, u64, Standing)| {
            (*k == key && (*standing != Standing::Unsure || *count == written)).then_some(*standing)
        };
        if let Some(known) = answers.lock().ok().and_then(|a| a.get(&doc.id).and_then(answered)) {
            return known;
        }
        let standing = crate::cmd::features_compile::standing(s, doc, self);
        if let Ok(mut a) = answers.lock() {
            a.insert(doc.id, (key, written, standing));
        }
        standing
    }

    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.diagnostic.is_error())
    }
}

/// One preview build of a document revision and master, or why it failed.
#[derive(Clone, Debug)]
pub struct SharedBuild {
    pub doc: u64,
    /// The document revision ([`DocState::revision`]) the build read.
    pub revision: u64,
    pub master: String,
    /// Stands for the included files as they were before the build ([`crate::kept_files::IncludesSeen::key`]).
    pub includes: u64,
    pub result: Result<Arc<PreviewBuild>, Arc<CompileError>>,
}

/// The last preview build of each document, by its id.
type Builds = HashMap<u64, Arc<SharedBuild>>;

/// The last preview build of each document for each reader, shared by `font.features.compile` and Text Preview,
/// which builds on a thread of its own: a handle to one store that every clone sees.
#[derive(Clone, Debug, Default)]
pub struct PreviewBuilds(Arc<Mutex<PerReader<Builds>>>);

impl PreviewBuilds {
    /// The build of `doc` at `revision` for `master` with the included files `includes`, if one was kept.
    pub fn get(&self, doc: u64, revision: u64, master: &str, includes: u64) -> Option<Arc<SharedBuild>> {
        let builds = self.0.lock().ok()?;
        builds.get()?.get(&doc).filter(|b| b.revision == revision && b.master == master && b.includes == includes).cloned()
    }

    /// Keeps `build` as its document's last build, unless a build of a later revision is kept.
    pub fn put(&self, build: SharedBuild) {
        // A poisoned store is only a cache: the build is not kept.
        let Ok(mut builds) = self.0.lock() else { return };
        let builds = builds.get_mut();
        if builds.get(&build.doc).is_some_and(|b| b.revision > build.revision) {
            return;
        }
        builds.insert(build.doc, Arc::new(build));
    }

    /// Drops the builds of documents not in `open`.
    fn retain(&self, open: &[u64]) {
        if let Ok(mut builds) = self.0.lock() {
            builds.all_mut().for_each(|builds| builds.retain(|id, _| open.contains(id)));
        }
    }
}

/// Both preview fonts of `master` and the code's diagnostics, from one compile of the feature
/// code (`glyphcraft_compile::preview::layout_fonts_with`).
pub fn build_previews(font: &Font, master: &str, options: &Options) -> Result<PreviewBuild, CompileError> {
    glyphcraft_compile::preview::layout_fonts_with(font, master, options)
}

/// What an answer is for: (revision, source hash, included files).
type AnswerKey = (u64, u64, u64);

/// Whether a document's last compile still describes it, by document id, with how often automatic code had been written.
type Answers = Arc<Mutex<HashMap<u64, (AnswerKey, u64, Standing)>>>;

/// A compile of one document revision and master done before `font.features.compile` asks for it
/// ([`compile_ahead`]); the command of that revision and master takes it instead of compiling.
#[derive(Clone, Debug)]
pub struct AheadCompile {
    pub doc: u64,
    pub revision: u64,
    pub state: FeatureState,
    /// The compile reused the document's last one.
    pub cached: bool,
    /// For whom it was compiled: with automation roots, files outside the read root count as missing.
    pub reader: Reader,
    /// The check of every target, when the compile was asked to make it.
    pub targets: Option<Arc<TargetCheck>>,
}

/// Compiles `font`, document `doc` at `revision`, for `master` as `font.features.compile` does, on any thread and
/// without the session: the Features tab runs it on a worker and hands the result to
/// [`SessionFeaturesExt::keep_ahead_compile`]. `cx` is `crate::cmd::features_check::check_context`'s, `previous` the
/// document's last compile, `builds` the session's preview builds, which Text Preview reads too. `targets` also checks
/// the code for every target, as the command's `targets: "all"` does. Nothing is changed besides `builds`. `None` when the
/// compile fails, and the command then says why, or when the work it is part of (`crate::work`) was cancelled.
#[allow(clippy::too_many_arguments, reason = "what a compile reads, without the session")]
pub fn compile_ahead(
    font: &Font,
    doc: u64,
    revision: u64,
    master: &str,
    cx: &crate::cmd::features_check::CheckContext,
    previous: Option<Arc<FeatureState>>,
    builds: &PreviewBuilds,
    targets: bool,
) -> Option<AheadCompile> {
    crate::cmd::features_compile::compile_ahead(font, doc, revision, master, cx, previous, builds, targets)
}

/// The last check of a document's code for every target.
#[derive(Clone, Debug)]
struct KeptTargets {
    /// The document revision the check read.
    revision: u64,
    /// `targets_key` of the font it read.
    key: Option<TargetsKey>,
    /// The included files, on disk and changed in the document, when it was made ([`crate::kept_files::IncludesSeen::key`]).
    includes: u64,
    check: Arc<TargetCheck>,
}

/// By document id: the revision checked, the one asked about and how often automatic code had been written, and the answer.
type TargetAnswers = Arc<Mutex<HashMap<u64, ((u64, u64, u64), bool)>>>;

/// The features area's session slot.
#[derive(Default)]
struct FeaturesSlot {
    /// What was found for each reader.
    found: PerReader<Found>,
    preview_builds: PreviewBuilds,
    /// The automatic code last written, which the builds and the checks share. It is written from the font alone, and asked for
    /// with that font.
    automatic: AutomaticCode,
}

/// What the compiles of one reader found.
#[derive(Default)]
struct Found {
    states: HashMap<u64, Arc<FeatureState>>,
    /// The last check of every target of each document.
    targets: HashMap<u64, KeptTargets>,
    /// Whether a document's check still describes it, by document id.
    target_answers: TargetAnswers,
    /// The last compile done ahead of `font.features.compile`.
    ahead: Option<Arc<AheadCompile>>,
    /// [`FeatureState::is_current`]'s answers, kept through `&Session`.
    answers: Answers,
}

impl Found {
    /// Drops what is of documents not in `open`.
    fn retain(&mut self, open: &[u64]) {
        self.states.retain(|id, _| open.contains(id));
        self.targets.retain(|id, _| open.contains(id));
        if let Ok(mut answers) = self.answers.lock() {
            answers.retain(|id, _| open.contains(id));
        }
        if let Ok(mut answers) = self.target_answers.lock() {
            answers.retain(|id, _| open.contains(id));
        }
    }
}

/// What was found for the reader this thread works for.
fn found(s: &Session) -> Option<&Found> {
    s.slot::<FeaturesSlot>()?.found.get()
}

/// Every session starts with the features slot, so the preview builds store exists before
/// Text Preview, which reads it through `&Session`, first asks for it.
pub(crate) fn slot_init() -> SlotInit {
    SlotInit::of::<FeaturesSlot>()
}

/// The last feature compile and the preview builds of each open document, as they were made for the reader the calling
/// thread works for.
pub trait SessionFeaturesExt {
    /// The store of preview builds that `font.features.compile` and Text Preview share.
    fn preview_builds(&self) -> PreviewBuilds;

    /// The automatic code last written for `doc` as an export writes it, which every build and check of its feature code
    /// reads.
    fn automatic_code_of(&self, doc: &DocState) -> AutomaticCode;

    /// The active document's last feature compile, if it has one.
    fn feature_state(&self) -> Option<Arc<FeatureState>>;

    /// The last feature compile of the document with this id.
    fn feature_state_of(&self, doc_id: u64) -> Option<Arc<FeatureState>>;

    /// Keeps `state` as the document's last compile, replacing the one before; states of
    /// documents no longer open are dropped.
    fn set_feature_state(&mut self, doc_id: u64, state: FeatureState);

    /// Keeps `compile` for the `font.features.compile` of the same revision and master, in place of the one kept before.
    fn keep_ahead_compile(&mut self, compile: AheadCompile);

    /// Drops the compile kept ahead: the command it was made for has run, or was refused.
    fn drop_ahead_compile(&mut self);

    /// The compile kept ahead for the document with this id.
    fn ahead_compile_of(&self, doc_id: u64) -> Option<Arc<AheadCompile>>;

    /// Forgets the document's last compile.
    fn clear_feature_state(&mut self, doc_id: u64);

    /// Keeps `check` as the active document's check of every target, made on its font as it is.
    fn keep_target_check(&mut self, check: Arc<TargetCheck>);

    /// The active document's last check of every target, while it describes the document: the included files are as they
    /// were, and it read this revision, or the code reads no tokens and nothing else it depends on changed.
    fn target_check(&self) -> Option<Arc<TargetCheck>>;
}

impl Session {
    /// [`targets_key`] of the document as it is now.
    fn targets_key(&self, doc: &DocState) -> Option<TargetsKey> {
        targets_key(&doc.font, &self.glyph_data_of(doc).ok()?, &self.automatic_code_of(doc))
    }

    /// Lets go of the fonts that the automatic code of closed documents was written for.
    pub(crate) fn drop_closed_automatic_code(&self) {
        let open: Vec<u64> = self.documents().iter().map(|d| d.id).collect();
        if let Some(slot) = self.slot::<FeaturesSlot>() {
            slot.automatic.retain(&open);
        }
    }
}

impl SessionFeaturesExt for Session {
    fn preview_builds(&self) -> PreviewBuilds {
        self.slot::<FeaturesSlot>().map(|f| f.preview_builds.clone()).unwrap_or_default()
    }

    fn automatic_code_of(&self, doc: &DocState) -> AutomaticCode {
        self.slot::<FeaturesSlot>().map(|f| f.automatic.of_document(doc.id)).unwrap_or_default()
    }

    fn feature_state(&self) -> Option<Arc<FeatureState>> {
        self.active().and_then(|doc| self.feature_state_of(doc.id))
    }

    fn feature_state_of(&self, doc_id: u64) -> Option<Arc<FeatureState>> {
        found(self)?.states.get(&doc_id).cloned()
    }

    fn set_feature_state(&mut self, doc_id: u64, state: FeatureState) {
        let open: Vec<u64> = self.documents().iter().map(|d| d.id).collect();
        let slot = self.slot_mut::<FeaturesSlot>();
        slot.preview_builds.retain(&open);
        // A build that landed after its document was closed left its result.
        slot.automatic.retain(&open);
        slot.found.all_mut().for_each(|found| found.retain(&open));
        let found = slot.found.get_mut();
        // A later compile of the same revision may read changed included files.
        found.ahead = None;
        if open.contains(&doc_id) {
            found.states.insert(doc_id, Arc::new(state));
        }
    }

    fn keep_ahead_compile(&mut self, compile: AheadCompile) {
        // Kept by its own reader: it may land while somebody else acts, and is then not found.
        if compile.reader == Reader::here() {
            self.slot_mut::<FeaturesSlot>().found.get_mut().ahead = Some(Arc::new(compile));
        }
    }

    fn drop_ahead_compile(&mut self) {
        self.slot_mut::<FeaturesSlot>().found.get_mut().ahead = None;
    }

    fn ahead_compile_of(&self, doc_id: u64) -> Option<Arc<AheadCompile>> {
        found(self)?.ahead.as_ref().filter(|a| a.doc == doc_id).cloned()
    }

    fn clear_feature_state(&mut self, doc_id: u64) {
        for found in self.slot_mut::<FeaturesSlot>().found.all_mut() {
            found.states.remove(&doc_id);
            found.targets.remove(&doc_id);
        }
    }

    fn keep_target_check(&mut self, check: Arc<TargetCheck>) {
        let Some(doc) = self.active() else { return };
        let includes = self.includes_seen(doc).key;
        let (id, kept) = (doc.id, KeptTargets { revision: doc.revision, key: self.targets_key(doc), includes, check });
        let open: Vec<u64> = self.documents().iter().map(|d| d.id).collect();
        let found = self.slot_mut::<FeaturesSlot>().found.get_mut();
        found.retain(&open);
        found.targets.insert(id, kept);
    }

    fn target_check(&self) -> Option<Arc<TargetCheck>> {
        let doc = self.active()?;
        let slot = found(self)?;
        let kept = slot.targets.get(&doc.id)?;
        if kept.includes != self.includes_seen(doc).key {
            return None;
        }
        if kept.revision == doc.revision {
            return Some(Arc::clone(&kept.check));
        }
        let wanted = kept.key?;
        let asked = (kept.revision, doc.revision, self.automatic_code_of(doc).count());
        let known = slot.target_answers.lock().ok().and_then(|a| a.get(&doc.id).filter(|(k, _)| *k == asked).map(|(_, same)| *same));
        let same = match known {
            Some(same) => same,
            None => {
                let same = self.targets_key(doc).is_some_and(|now| now.stands_for(&wanted));
                if let Ok(mut answers) = slot.target_answers.lock() {
                    answers.insert(doc.id, (asked, same));
                }
                same
            }
        };
        same.then(|| Arc::clone(&kept.check))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compile_is_kept_per_document_and_goes_stale_with_an_edit() {
        let mut s = Session::with_document();
        let Some(id) = s.active().map(|d| d.id) else { panic!("no document") };
        let revision = s.doc().map(|d| d.revision).unwrap_or_default();
        s.set_feature_state(
            id,
            FeatureState {
                revision,
                master: String::new(),
                preview: None,
                features: Vec::new(),
                diagnostics: Vec::new(),
                preview_message: None,
                source_hash: 0,
                stored_hash: 0,
                code_hash: 0,
                includes: 0,
            },
        );
        let Some(state) = s.feature_state() else { panic!("no state kept") };
        assert!(state.is_current(&s, s.doc().unwrap()));
        s.edit("Rename", |f| {
            f.family_name = "Other".into();
            Ok(())
        })
        .unwrap();
        // Zero: a state that hashed nothing describes only the revision it read.
        assert!(!state.is_current(&s, s.doc().unwrap()));
        s.set_feature_state(id + 1000, state.as_ref().clone());
        assert!(s.feature_state_of(id + 1000).is_none());
    }
}
