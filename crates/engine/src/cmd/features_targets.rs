//! Checking feature code for every build that compiles it (M8.51): the masters, the static instances and the variable
//! font. `font.features.compile` and `font.features.check` take `targets`.
//!
//! Each target's code is assembled as its export assembles it: automatic entries written anew
//! (`glyphcraft_compile::automatic`), an instance's Add, Replace and Remove parameters applied,
//! tokens expanded with the target's values, `#ifdef VARIABLE` blocks kept or dropped, variable syntax lowered at its
//! location. The assembled code is then compiled on its own, without generated kerning and marks; targets whose code is
//! the same text share one compile. An instance between the masters is interpolated only when the code has a `$` token,
//! since nothing else in the code reads its values. The standard variable syntax (`(10 wght=700:30)`, `variation` blocks)
//! is read at the target's location, so targets with such code compile apart. Each diagnostic names the targets it occurs in.
//!
//! [`check_targets`] runs on a font and a [`CheckContext`] without the session, so the Features tab runs it on a worker.
//!
//! A check that its host cancels (`crate::work`) stops between two targets and gives nothing: the window cancels the one
//! of a font that changed since, a client the command it asked for.
//!
//! Limits: at most [`MAX_TARGETS`] targets, [`MAX_DIAGNOSTICS`] diagnostics; each compile is capped by
//! `glyphcraft_fea`'s limits.

use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use glyphcraft_compile::automatic::{AutomaticCode, origin, written_anew_at};
use glyphcraft_fea::{CompileRequest, Diagnostic, FeaVariations, GlyphOrder, MAX_DIAGNOSTICS, Severity};
use glyphcraft_features::params::apply_instance_params;
use glyphcraft_features::var_info::{StaticLocation, VariableFeatures};
use glyphcraft_features::{EntryDiagnostic, EntryKind, EntryRange, EntryRef, FeatureError, Target, TargetValues, assemble, stored_place};
use glyphcraft_fontinfo::target as lists;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Params as FontParams};
use serde_json::{Value, json};

use super::features::{group, group_mut};
use super::features_check::CheckContext;
use super::features_compile::{Entries, compiler_order, diagnostics_json, includes_others, master_id, request_diagnostic};
use crate::Result;
use crate::feature_state::FeatureState;
use crate::params::Params;

/// Most targets one check takes.
pub const MAX_TARGETS: usize = 256;

/// One build whose feature code is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckTarget {
    /// The master with this id.
    Master(String),
    /// The static instance at this index of `Font::instances`.
    Instance(usize),
    /// The variable font of the whole designspace.
    Variable,
}

impl CheckTarget {
    /// The name the target is reported under.
    pub(crate) fn label(&self, font: &Font) -> String {
        match self {
            CheckTarget::Master(id) => {
                let name = font.masters.iter().find(|m| m.id == *id).map(|m| m.name.as_str()).filter(|n| !n.is_empty());
                format!("master {}", name.unwrap_or(id))
            }
            CheckTarget::Instance(i) => match font.instances.get(*i).map(lists::instance_name).filter(|n| !n.is_empty()) {
                Some(name) => format!("instance {name}"),
                None => format!("instance #{i}"),
            },
            CheckTarget::Variable => "variable font".to_string(),
        }
    }

    /// The build whose automatic code the target has; `None` for the variable font of a font without a master.
    fn built(&self, font: &Font) -> Option<glyphcraft_model::Target> {
        match self {
            CheckTarget::Master(id) => Some(glyphcraft_model::Target::Master(id.clone())),
            CheckTarget::Instance(i) => Some(glyphcraft_model::Target::Instance(*i)),
            CheckTarget::Variable => origin(font).map(|m| glyphcraft_model::Target::Master(m.id.clone())),
        }
    }
}

/// One error or warning and the targets it occurs in, as indices into [`TargetCheck::targets`].
#[derive(Clone, Debug, PartialEq)]
pub struct TargetDiagnostic {
    pub found: EntryDiagnostic,
    pub targets: Vec<usize>,
}

/// What a check of several targets found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TargetCheck {
    /// The targets checked, each with the name it is reported under.
    pub targets: Vec<(CheckTarget, String)>,
    pub found: Vec<TargetDiagnostic>,
    /// Compiles run: targets with the same assembled code share one.
    pub compiled: usize,
    /// Targets past [`MAX_TARGETS`], not checked.
    pub skipped: usize,
}

impl TargetCheck {
    /// The names of the targets `d` occurs in.
    pub fn names(&self, d: &TargetDiagnostic) -> Vec<&str> {
        d.targets.iter().filter_map(|t| self.targets.get(*t)).map(|(_, name)| name.as_str()).collect()
    }

    /// The targets the diagnostic `d` of another compile is limited to: their names when the check found it in some
    /// targets and not in others, else `None`.
    pub fn limited_to(&self, d: &EntryDiagnostic) -> Option<Vec<&str>> {
        self.found.iter().find(|f| same(&f.found, d)).filter(|f| f.targets.len() < self.targets.len()).map(|f| self.names(f))
    }

    /// The diagnostics that are not among `known`, those of the compile of one master.
    pub fn beyond<'a>(&'a self, known: &'a [EntryDiagnostic]) -> impl Iterator<Item = &'a TargetDiagnostic> {
        self.found.iter().filter(move |f| !known.iter().any(|k| same(&f.found, k)))
    }
}

/// The two diagnostics say the same of the same place in the stored code.
fn same(a: &EntryDiagnostic, b: &EntryDiagnostic) -> bool {
    a.place == b.place && a.diagnostic.severity == b.diagnostic.severity && a.diagnostic.message == b.diagnostic.message
}

/// Every target of `font`: its masters, its exported static instances (but those Ignore out of bounds instances leaves
/// out), and the variable font of a font with axes and several masters.
pub fn all_targets(font: &Font) -> Vec<CheckTarget> {
    let masters = font.masters.iter().map(|m| CheckTarget::Master(m.id.clone()));
    let exported: Vec<usize> = font.instances.iter().enumerate().filter(|(_, inst)| inst.exports && inst.kind.is_none()).map(|(i, _)| i).collect();
    let instances = glyphcraft_interp::instance::without_out_of_bounds(font, exported).0.into_iter().map(CheckTarget::Instance);
    let variable = (!font.axes.is_empty() && font.masters.len() > 1).then_some(CheckTarget::Variable);
    masters.chain(instances).chain(variable).collect()
}

/// The `targets` parameter: `"all"`, `"variable"`, or a list of `{master}`, `{instance}` and `"variable"`; with whether
/// it is every target. `None` when absent.
pub(super) fn targets_param(p: &Params, font: &Font) -> Result<Option<(Vec<CheckTarget>, bool)>> {
    let one = |v: &Value| -> Result<CheckTarget> {
        if v.as_str() == Some("variable") {
            return Ok(CheckTarget::Variable);
        }
        if let Some(master) = v.get("master") {
            let name = master.as_str().ok_or_else(|| p.bad("`targets`: `master` is an id or a name"))?;
            return Ok(CheckTarget::Master(master_id(p, font, Some(name))?));
        }
        if let Some(instance) = v.get("instance") {
            let at = lists::parse(instance).and_then(|r| lists::instance(font, &r)).map_err(|e| p.bad(format!("`targets`: `instance`: {e}")))?;
            if font.instances.get(at).is_some_and(|inst| inst.kind.is_some()) {
                return Err(p.bad("`targets`: name a static instance, or \"variable\" for the variable font"));
            }
            return Ok(CheckTarget::Instance(at));
        }
        Err(p.bad("each of `targets` is {master: id|name}, {instance: index|id|name} or \"variable\""))
    };
    match p.get("targets") {
        None => Ok(None),
        Some(Value::String(all)) if all == "all" => Ok(Some((all_targets(font), true))),
        Some(Value::Array(list)) => {
            if list.len() > MAX_TARGETS {
                return Err(p.bad(format!("`targets` holds more than {MAX_TARGETS} targets")));
            }
            let mut out = Vec::new();
            for v in list {
                let target = one(v)?;
                if !out.contains(&target) {
                    out.push(target);
                }
            }
            Ok(Some((out, false)))
        }
        Some(v) => Ok(Some((vec![one(v)?], false))),
    }
}

/// Checks `features` (the font's own, or with a draft in place of an entry's code) for `targets`. Fails only when the work
/// it is part of was cancelled, which is asked before each target.
pub fn check_targets(font: &Font, features: &Features, cx: &CheckContext, targets: Vec<CheckTarget>) -> Result<TargetCheck> {
    // The automatic code goes by the entries checked, and that of others is kept apart from the stored ones'.
    let others = (!std::ptr::eq(features, font.features.as_ref())).then(|| {
        let font = Font { features: Arc::new(features.clone()), ..font.clone() };
        (font, CheckContext { automatic: cx.automatic.aside(), ..cx.clone() })
    });
    let (font, cx) = others.as_ref().map_or((font, cx), |(font, cx)| (font, cx));
    Ok(run_targets(font, cx, None, targets)?.0)
}

/// Checks `next`, an edit of the entries of `font`, for `targets` as [`check_targets`] does, but writes no automatic code:
/// that may take longer than a command of the window may. The automatic entries which the edit leaves alone are compiled as
/// an export wrote them last for `font`, where that is kept, else as the font stores them. What is wrong in them is not
/// reported: an export writes them anew, and the compile after the edit tells. The code is then compiled again without
/// those places, at most [`MAX_CUTS`] times, so that they hide no error of the other entries; what is still wrong in them
/// after that may.
///
/// Automatic code of an earlier state of the font can put an error into the entries that go by it: what is found here may
/// not be there in an export where [`writes_anew`] says so, and [`check_targets`] tells. `cuts` hands what one check took
/// out to the next one of the same automatic code.
pub(super) fn check_edit(font: &Font, next: &Features, cx: &CheckContext, targets: &[CheckTarget], cuts: &mut Cuts) -> Result<TargetCheck> {
    let mut untouched = Untouched::new(font, next, cx, cuts);
    let edited = Font { features: Arc::new(next.clone()), ..font.clone() };
    let (mut check, mut wrong) = run_targets(&edited, cx, Some(&untouched), targets.to_vec())?;
    for _ in 0..MAX_CUTS {
        if !untouched.cut(&wrong) {
            break;
        }
        (check, wrong) = run_targets(&edited, cx, Some(&untouched), targets.to_vec())?;
    }
    untouched.keep_cuts(cuts);
    Ok(check)
}

/// How often [`check_edit`] compiles without the places that were wrong in automatic code: what one compile finds can hide
/// what the next one finds.
const MAX_CUTS: usize = 3;

/// The code of automatic entries without the places that were wrong in it, by the code as it was.
pub(super) type Cuts = HashMap<(EntryKind, String), String>;

/// Whether an export of one of `targets` writes automatic ones of `entries`, edited ones of `font`, anew.
pub(super) fn writes_anew(font: &Font, entries: &Features, targets: &[CheckTarget]) -> bool {
    let kinds = [EntryKind::Prefix, EntryKind::Class, EntryKind::Feature];
    kinds.into_iter().any(|kind| group(entries, kind).iter().any(|e| e.automatic))
        && targets.iter().filter_map(|target| target.built(font)).any(|built| written_anew_at(font, &built))
}

/// The automatic entries that an edit leaves as the font has them.
struct Untouched {
    /// The edited entries, with these as [`check_edit`] compiles them.
    made: Arc<Features>,
    /// Each with its code before anything was cut out.
    entries: Vec<(EntryRef, String)>,
}

impl Untouched {
    fn new(font: &Font, next: &Features, cx: &CheckContext, cuts: &Cuts) -> Self {
        let kept = cx.automatic.known(font, &cx.glyph_data, None).flatten();
        let (mut made, mut entries) = (next.clone(), Vec::new());
        for kind in [EntryKind::Prefix, EntryKind::Class, EntryKind::Feature] {
            let before = group(&font.features, kind);
            let mut seen: HashMap<String, usize> = HashMap::new();
            for (index, entry) in group_mut(&mut made, kind).iter_mut().enumerate().filter(|(_, e)| e.automatic) {
                let earlier = seen.entry(entry.name.clone()).or_default();
                let nth = *earlier;
                *earlier += 1;
                if !before.iter().any(|e| e.automatic && e.name == entry.name && e.code == entry.code) {
                    continue;
                }
                if let Some(kept) = &kept {
                    match group(&kept.features, kind).iter().filter(|e| e.automatic && e.name == entry.name).nth(nth) {
                        Some(written) => entry.code.clone_from(&written.code),
                        // An export leaves it out.
                        None => entry.disabled = true,
                    }
                }
                let uncut = (kind, entry.code.clone());
                if let Some(cut) = cuts.get(&uncut) {
                    entry.code.clone_from(cut);
                }
                entries.push((EntryRef { kind, index }, uncut.1));
            }
        }
        Self { made: Arc::new(made), entries }
    }

    fn holds(&self, d: &EntryDiagnostic) -> bool {
        d.place.as_ref().is_some_and(|place| self.entries.iter().any(|(entry, _)| *entry == place.entry))
    }

    /// Adds what was cut out to `cuts`.
    fn keep_cuts(self, cuts: &mut Cuts) {
        for (at, uncut) in self.entries {
            if let Some(entry) = group(&self.made, at.kind).get(at.index).filter(|entry| entry.code != uncut) {
                cuts.insert((at.kind, uncut), entry.code.clone());
            }
        }
    }

    /// Takes the places `wrong` out of the code: a name out of a class, the lines out of a prefix or a feature, where the
    /// generators write a statement a line. Whether there was anything to take out.
    fn cut(&mut self, wrong: &[EntryRange]) -> bool {
        let made = Arc::make_mut(&mut self.made);
        let mut cuts: Vec<EntryRangeKey> = Vec::new();
        for place in wrong {
            let Some(entry) = group(made, place.entry.kind).get(place.entry.index) else { continue };
            let (Some(before), Some(after)) = (entry.code.get(..place.range.start), entry.code.get(place.range.end..)) else { continue };
            let (start, end) = match place.entry.kind {
                EntryKind::Class => (place.range.start, place.range.end),
                EntryKind::Prefix | EntryKind::Feature => {
                    (before.rfind('\n').map_or(0, |at| at + 1), after.find('\n').map_or(entry.code.len(), |at| place.range.end + at))
                }
            };
            cuts.push((place.entry, start, end));
        }
        // From the last one on, so that the places before stay right; of two that overlap one is left for the next time.
        cuts.sort_unstable();
        cuts.dedup();
        let mut last: Option<(EntryRef, usize)> = None;
        let mut any = false;
        for (at, start, end) in cuts.into_iter().rev() {
            if start >= end || last.is_some_and(|(entry, from)| entry == at && end > from) {
                continue;
            }
            if let Some(entry) = group_mut(made, at.kind).get_mut(at.index)
                && entry.code.get(start..end).is_some()
            {
                entry.code.replace_range(start..end, "");
                (last, any) = (Some((at, start)), true);
            }
        }
        any
    }
}

/// Checks the entries of `font` for `targets`. The places of the errors in the entries that are `untouched` come apart, in
/// the code compiled for them.
fn run_targets(
    font: &Font,
    cx: &CheckContext,
    untouched: Option<&Untouched>,
    mut targets: Vec<CheckTarget>,
) -> Result<(TargetCheck, Vec<EntryRange>)> {
    let skipped = targets.len().saturating_sub(MAX_TARGETS);
    targets.truncate(MAX_TARGETS);
    let mut out = TargetCheck { skipped, ..TargetCheck::default() };
    let order = match compiler_order(font, &cx.glyph_data) {
        Ok(order) => order,
        Err(d) => {
            let every = (0..targets.len()).collect();
            out.found.push(TargetDiagnostic { found: EntryDiagnostic { place: None, diagnostic: d }, targets: every });
            out.targets = targets.into_iter().map(|t| (t.label(font), t)).map(|(label, t)| (t, label)).collect();
            return Ok((out, Vec::new()));
        }
    };
    let mut run = Run { font, cx, order: &order, compiled: HashMap::new(), untouched, wrong: Vec::new() };
    let mut places: HashMap<(Option<EntryRangeKey>, Severity, String), usize> = HashMap::new();
    for (at, target) in targets.into_iter().enumerate() {
        crate::work::check()?;
        for found in run.target(&target) {
            let key = (found.place.as_ref().map(range_key), found.diagnostic.severity, found.diagnostic.message.clone());
            match places.get(&key).copied() {
                Some(i) => {
                    if let Some(known) = out.found.get_mut(i).filter(|k| k.targets.last() != Some(&at)) {
                        known.targets.push(at);
                    }
                }
                None if out.found.len() < MAX_DIAGNOSTICS => {
                    places.insert(key, out.found.len());
                    out.found.push(TargetDiagnostic { found, targets: vec![at] });
                }
                None => {}
            }
        }
        let label = target.label(font);
        out.targets.push((target, label));
    }
    out.compiled = run.compiled.len();
    Ok((out, run.wrong))
}

/// An entry's range as a map key.
type EntryRangeKey = (EntryRef, usize, usize);

fn range_key(place: &EntryRange) -> EntryRangeKey {
    (place.entry, place.range.start, place.range.end)
}

/// One check's inputs, and the diagnostics of each assembled text compiled so far, by its hash.
struct Run<'a> {
    font: &'a Font,
    cx: &'a CheckContext,
    order: &'a GlyphOrder,
    compiled: HashMap<u64, Vec<Diagnostic>>,
    /// For the check of an edit ([`check_edit`]).
    untouched: Option<&'a Untouched>,
    /// The places of the errors in the untouched entries.
    wrong: Vec<EntryRange>,
}

impl Run<'_> {
    /// The diagnostics of `target`, placed in the stored entries.
    fn target(&mut self, target: &CheckTarget) -> Vec<EntryDiagnostic> {
        let (font, stored, cx) = (self.font, self.font.features.as_ref(), self.cx);
        let built = target.built(font);
        let untouched = self.untouched.filter(|_| built.as_ref().is_some_and(|built| written_anew_at(font, built)));
        let entries = match (untouched, &built) {
            (Some(untouched), _) => Entries::compiled_as(stored, Arc::clone(&untouched.made)),
            (None, Some(built)) if self.untouched.is_none() => Entries::exported(font, built, &cx.glyph_data, &cx.automatic),
            _ => Entries::as_stored(stored),
        };
        let at = at_target(font, entries.made(), &cx.glyph_data, target, false, |made| self.compile(made));
        let mut out: Vec<EntryDiagnostic> = at.refused.into_iter().map(request_diagnostic).collect();
        match at.read {
            Ok(found) => {
                let (theirs, found): (Vec<_>, Vec<_>) = found.into_iter().partition(|d| untouched.is_some_and(|u| u.holds(d)));
                self.wrong.extend(theirs.into_iter().filter(|d| d.diagnostic.is_error()).filter_map(|d| d.place));
                out.extend(found.into_iter().map(|d| stored_place(stored, &at.features, d)));
            }
            Err(message) => out.push(request_diagnostic(message)),
        }
        out
    }

    /// The diagnostics of the code of one build, compiled unless the same text was before.
    fn compile(&mut self, made: &TargetInputs<'_>) -> Vec<EntryDiagnostic> {
        let variations = made.variations;
        let assembly = match assemble(made.font, made.features, &made.target, made.values) {
            Ok(assembly) => assembly,
            Err(FeatureError::Code(found)) => return found,
            Err(e) => return vec![request_diagnostic(e.to_string())],
        };
        let (map, mut out) = (assembly.map, assembly.warnings);
        let (mut files, overlaid) = (assembly.files, assembly.conditions);
        if let Some(dir) = &self.cx.include_dir {
            files = files.with_include_dir(dir.clone());
        }
        if let Some(check) = crate::file_access::include_check() {
            files = files.with_include_check(check);
        }
        files = files.with_include_texts(self.cx.include_texts.clone());
        let mut hasher = DefaultHasher::new();
        variations.is_some().hash(&mut hasher);
        for (path, text) in files.iter() {
            path.hash(&mut hasher);
            text.hash(&mut hasher);
        }
        // A static target's variable values and condition sets are read at its location; other code compiles alike at
        // every location.
        let at = if variations.is_none() { StaticLocation::of_target(made.values) } else { None };
        // A named location's coordinates may be in another file than the values that use it.
        let varies = |text: &str| ["conditionset", "locationDef"].iter().any(|k| text.contains(k)) || (text.contains('(') && text.contains('='));
        if let Some(at) = at.as_ref().filter(|_| includes_others(&files) || files.iter().any(|(_, text)| varies(text))) {
            at.hash(&mut hasher);
        }
        let order = self.order;
        let found = self.compiled.entry(hasher.finish()).or_insert_with(|| {
            let mut request = CompileRequest::new(&files, order);
            request.variations = variations.map(|v| v as &dyn FeaVariations);
            request.overlaid = &overlaid;
            request.instance = at.as_ref().map(StaticLocation::instance);
            match glyphcraft_fea::compile(&request) {
                Ok(compiled) => compiled.warnings,
                Err(found) => found,
            }
        });
        out.extend(found.iter().cloned().map(|d| map.map(d)));
        out
    }
}

/// What one build's feature code is assembled from.
pub(crate) struct TargetInputs<'a> {
    /// The font, or the instance's interpolated one.
    pub font: &'a Font,
    /// The entries, an instance's parameters applied.
    pub features: &'a Features,
    pub target: Target,
    pub values: &'a dyn TargetValues,
    /// For the variable font.
    pub variations: Option<&'a VariableFeatures>,
}

/// What [`at_target`] read.
pub(crate) struct AtTarget<'a, T> {
    /// What the reader made, or why the build's values cannot be had.
    pub read: std::result::Result<T, String>,
    /// The entries, an instance's parameters applied.
    pub features: Cow<'a, Features>,
    /// The instance's feature parameters that cannot be applied, each with the reason.
    pub refused: Vec<String>,
}

/// Gives `read` what the code of `target` is assembled from. An instance between the masters is interpolated when its
/// code has a token or `interpolate` asks for it, since nothing else reads its values.
pub(crate) fn at_target<'f, T>(
    font: &Font,
    features: &'f Features,
    data: &GlyphData,
    target: &CheckTarget,
    interpolate: bool,
    read: impl FnOnce(&TargetInputs<'_>) -> T,
) -> AtTarget<'f, T> {
    let mut made: Cow<'f, Features> = Cow::Borrowed(features);
    let mut refused = Vec::new();
    let read = match target {
        CheckTarget::Master(id) => glyphcraft_compile::token_values(font, data, id).map_err(|e| e.to_string()).map(|values| {
            let target = Target::Master(id.clone());
            read(&TargetInputs { font, features, target, values: &values, variations: None })
        }),
        CheckTarget::Variable => variable_inputs(font, features, data, read),
        CheckTarget::Instance(index) => match font.instances.get(*index) {
            Some(inst) => {
                // One parameter at a time, so one that cannot be applied is reported and the rest hold.
                for param in inst.params.0.iter().filter(|p| !p.disabled) {
                    match apply_instance_params(&made, &FontParams(vec![param.clone()])) {
                        Ok(next) if next == *made => {}
                        Ok(next) => made = Cow::Owned(next),
                        Err(e) => refused.push(e.to_string()),
                    }
                }
                instance_inputs(font, &made, data, *index, interpolate, read)
            }
            None => Err("the instance is gone".to_string()),
        },
    };
    AtTarget { read, features: made, refused }
}

fn variable_inputs<T>(
    font: &Font,
    features: &Features,
    data: &GlyphData,
    read: impl FnOnce(&TargetInputs<'_>) -> T,
) -> std::result::Result<T, String> {
    let failed = |e: String| format!("the variable font's code cannot be compiled: {e}");
    let (origin, layout, axes) = glyphcraft_compile::var::feature_layout(font).map_err(|e| failed(e.to_string()))?;
    let values = glyphcraft_compile::token_values(font, data, &origin).map_err(|e| failed(e.to_string()))?.for_design(&axes);
    let variations = VariableFeatures::new(font, &layout, &axes).map_err(|e| failed(e.to_string()))?;
    Ok(read(&TargetInputs { font, features, target: Target::Variable, values: &values, variations: Some(&variations) }))
}

fn instance_inputs<T>(
    font: &Font,
    features: &Features,
    data: &GlyphData,
    index: usize,
    interpolate: bool,
    read: impl FnOnce(&TargetInputs<'_>) -> T,
) -> std::result::Result<T, String> {
    let target = glyphcraft_model::Target::Instance(index);
    let away = glyphcraft_compile::needs_instance_font(font, &target).is_some();
    let at: Cow<'_, Font> = if away && (interpolate || uses_tokens(features)) {
        Cow::Owned(interpolated(font, features, index).map_err(|e| format!("the instance cannot be interpolated: {e}"))?)
    } else {
        Cow::Borrowed(font)
    };
    let master = match &at {
        Cow::Owned(made) => made.masters.first(),
        // Without tokens the code reads nothing of the instance but its location.
        Cow::Borrowed(font) => {
            let location = font.instances.get(index).filter(|_| !away).map(|inst| &inst.location);
            location.and_then(|l| font.master_at(&l.in_order(&font.axes))).or(font.masters.first())
        }
    };
    let master = master.map(|m| m.id.clone()).ok_or("the font has no master")?;
    let mut values = glyphcraft_compile::token_values(&at, data, &master).map_err(|e| e.to_string())?;
    if let Some((axes, location)) = glyphcraft_compile::instance_feature_axes(font, &target) {
        values = values.with_feature_axes(axes, location);
    }
    Ok(read(&TargetInputs { font: &at, features, target: Target::Master(master), values: &values, variations: None }))
}

/// `font` with the code `features` at its instance `index`, reduced to one master, as an export
/// reads it: a glyph that cannot be interpolated stops it only when the export needs the glyph.
fn interpolated(font: &Font, features: &Features, index: usize) -> std::result::Result<Font, String> {
    let font = Font { features: std::sync::Arc::new(features.clone()), ..font.clone() };
    glyphcraft_compile::instance_source(&font, index, &glyphcraft_compile::Options::default(), &mut Vec::new()).map_err(|e| e.to_string())
}

/// Whether an enabled entry's code has a token, whose value may differ between targets.
pub(crate) fn uses_tokens(f: &Features) -> bool {
    f.prefixes.iter().chain(&f.classes).chain(&f.features).any(|e| !e.disabled && e.code.contains('$'))
}

/// Diagnostics of targets as data: as `font.features.listErrors` gives them, with `targets` (names) and without `id` and
/// `fixes`.
pub(super) fn targets_json<'a>(features: &Features, check: &TargetCheck, found: impl Iterator<Item = &'a TargetDiagnostic>) -> Vec<Value> {
    let found: Vec<&TargetDiagnostic> = found.collect();
    let state = FeatureState { diagnostics: found.iter().map(|f| f.found.clone()).collect(), ..FeatureState::default() };
    let mut list = diagnostics_json(features, &state, None, &Default::default());
    for (value, f) in list.iter_mut().zip(&found) {
        if let Some(object) = value.as_object_mut() {
            object.remove("id");
            object.remove("fixes");
            object.insert("targets".into(), json!(check.names(f)));
        }
    }
    list
}

/// The errors and warnings of `found`.
pub(super) fn count<'a>(found: impl Iterator<Item = &'a TargetDiagnostic>) -> (usize, usize) {
    found.fold((0, 0), |(errors, warnings), f| if f.found.diagnostic.is_error() { (errors + 1, warnings) } else { (errors, warnings + 1) })
}

/// The names of the targets `check` read.
pub(super) fn names_json(check: &TargetCheck) -> Value {
    json!(check.targets.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>())
}

/// What the check of every target reads ([`targets_key`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TargetsKey {
    /// The font with its entries as they are stored.
    font: u64,
    /// The automatic code as an export writes it; `None` where it would have to be written to know it.
    written: Option<u64>,
}

impl TargetsKey {
    /// Whether a check of the font at `kept` may stand for one of the font at `self`: nothing says that they differ, though
    /// the automatic code may have to be written to know it now. A check whose own automatic code is not known stands for no
    /// other state of the font, since no later writing could tell that they differ.
    pub fn stands_for(&self, kept: &Self) -> bool {
        self.font == kept.font && kept.written.is_some_and(|read| self.written.is_none_or(|now| now == read))
    }
}

/// A hash of what the check of every target reads, apart from outlines and metrics; `None` when the code has tokens,
/// which may read those.
pub(crate) fn targets_key(font: &Font, data: &Arc<GlyphData>, automatic: &AutomaticCode) -> Option<TargetsKey> {
    if uses_tokens(&font.features) {
        return None;
    }
    let mut hasher = DefaultHasher::new();
    for list in [&font.features.prefixes, &font.features.classes, &font.features.features] {
        list.len().hash(&mut hasher);
        for e in list {
            (&e.name, &e.code, e.disabled).hash(&mut hasher);
        }
    }
    let masters = font.masters.iter().map(|m| glyphcraft_model::Target::Master(m.id.clone()));
    let instances = (0..font.instances.len()).map(glyphcraft_model::Target::Instance);
    let anew: Vec<bool> = masters.chain(instances).map(|target| written_anew_at(font, &target)).collect();
    anew.hash(&mut hasher);
    let written = if anew.contains(&true) { automatic.known(font, data, None) } else { Some(None) };
    let written = written.map(|written| {
        let mut hasher = DefaultHasher::new();
        for list in written.iter().flat_map(|w| [&w.features.prefixes, &w.features.classes, &w.features.features]) {
            list.len().hash(&mut hasher);
            list.iter().for_each(|e| (&e.name, &e.code).hash(&mut hasher));
        }
        hasher.finish()
    });
    for g in font.glyphs.as_arcs() {
        (&g.name, g.export, &g.unicodes).hash(&mut hasher);
    }
    for n in font.numbers.iter() {
        n.name.hash(&mut hasher);
    }
    for m in font.masters.iter() {
        (&m.id, &m.name).hash(&mut hasher);
        m.location.in_order(&font.axes).iter().chain(m.number_values.in_order(&font.numbers).iter()).for_each(|v| v.to_bits().hash(&mut hasher));
    }
    for inst in font.instances.iter() {
        (&inst.name, inst.exports, inst.kind.is_some()).hash(&mut hasher);
        inst.location.in_order(&font.axes).iter().for_each(|v| v.to_bits().hash(&mut hasher));
        // A parameter may add, replace or remove entries.
        format!("{:?}", inst.params).hash(&mut hasher);
    }
    format!("{:?}", font.axes).hash(&mut hasher);
    Some(TargetsKey { font: hasher.finish(), written })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A check stands for the font as it is now while nothing says that it read other code; one that does not say which
    /// automatic code it read stands for none.
    #[test]
    fn a_check_stands_for_the_font_while_its_automatic_code_may_be_the_same() {
        let key = |font, written| TargetsKey { font, written };
        for (now, kept, stands) in [
            (key(1, Some(5)), key(1, Some(5)), true),
            (key(1, Some(6)), key(1, Some(5)), false),
            (key(1, None), key(1, Some(5)), true),
            (key(1, Some(5)), key(1, None), false),
            (key(1, None), key(1, None), false),
            (key(2, Some(5)), key(1, Some(5)), false),
        ] {
            assert_eq!(now.stands_for(&kept), stands, "{now:?} {kept:?}");
        }
    }
}
