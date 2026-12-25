//! What the custom parameters do in one export: `font.customParameters.effective`, the warnings
//! `file.exportCheck` gives for parameters without effect, and `font.customParameters.move`, which
//! reorders rows. Rows: `fontInfo.customParameters.precedence`,
//! `fontInfo.customParameters.masterInterpolation`, `customParameters.unknownKept`.
//!
//! The levels are not merged again here. Each row of the font, the masters and the exports is
//! marked with its place, the compiler's own code interpolates and merges the marked font
//! ([`Information::of`]), and the marks that are left say which rows count. Which export reads a
//! parameter at all, and from which levels, is `glyphcraft_fontinfo::reach`.
//!
//! The work grows with the number of rows, not faster: a list may hold 100,000.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_compile::information::{Build, Information};
use glyphcraft_fontinfo::catalog::{self, ParamSpec};
use glyphcraft_fontinfo::reach::{self, Use};
use glyphcraft_fontinfo::{Scope, Scopes, value as fv};
use glyphcraft_model::master_lists::{ADDED_PARAMS, SELECTION_FLAGS};
use glyphcraft_model::param_names::{self, ITALIC_ANGLE, ParamKey, catalogue_name};
use glyphcraft_model::plist::{Num, Number, Value as Plist};
use glyphcraft_model::{Family, Font, Param, Params, Target, is_ufo_family, param_flag};
use serde_json::{Map, Value, json};

use super::custom_params::{describe_target, scope, slot, targets, where_};
use super::*;
use crate::EngineError;
use crate::params::Params as Args;

/// Most warnings [`warnings`] gives.
const MAX_WARNINGS: usize = 100;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "font.customParameters.effective",
            "Show Effective Custom Parameters",
            [],
            None,
            "{scope: \"font\"|\"master\"|\"instance\", target?: id|name|index (needed when the font has more than one master or instance)} what the custom parameters do in one export: the static font of an instance, the variable font of a variable font setting, the static font of a master, or with scope font the variable font of the whole designspace. Linked fonts are read as an export reads them. Values are as they stand before Scale to UPM → {scope, target?: {index, id, name}, export: \"static\"|\"variable\"|\"master\", master: {index, id, name} (the master whose parameters count: the one an instance sits at, interpolated or not; the origin master for an instance away from the masters, for a variable font, and for an interpolated instance of a UFO or designspace), interpolated: bool (the masters are interpolated for this export), parameters: [{name (the catalog's spelling), spelling? (the row's own, when it differs), value, from: \"font\"|\"master\"|\"instance\"|\"masters\" (worked out from several masters, no one row)|\"default\" (the export's own value where no level sets one), row? (its place in that level's list), master?: {index, id, name} (when the row is of another master than `master`: an interpolated instance of a UFO or designspace runs the Filter, PreFilter and Scale to UPM of the master it sits at), effect, reason?, when? (the files it counts in), interpolated?: true (the value was worked out between the masters and is not the row's own), replaces?: [{from, row, value, master?}] (the rows of less specific levels it stands in for)}], warnings?: [text] (of the linked fonts)}. effect: \"applies\" (this export reads the value; one it cannot use is reported when the font is exported), \"switchedOff\", \"repeated\" (another row of the same level counts), \"unknown\" (not in the catalog), \"noEffect\" (this export does not read it from here; reason says why) or \"unsupported\" (no export does what it asks for yet; reason says what is missing). Names kept in the General fields are no rows and are not listed; font.customParameters.list gives the rows as stored",
            has_doc,
            effective_command
        ).own_text(const { &["value"] }),
        cmd!(
            "font.customParameters.move",
            "Move Custom Parameter",
            [],
            None,
            "{scope: \"font\"|\"master\"|\"instance\", target?: id|name|index (needed when the font has more than one master or instance), row: integer (the row to move, from 0, as font.customParameters.list counts them), toIndex: integer (the row it becomes)} move one custom parameter within its list, as one undo step; the rows between shift by one. The order counts for parameters that may repeat: Filter and PreFilter strings run from the first row to the last, and of a parameter that takes one value the first enabled row counts → {scope, target?: {index, id, name}, name, row: toIndex}",
            has_doc,
            move_row
        ),
    ]
}

// ---------- marks ----------

/// The key of the mark in a parameter's extra data. Marks exist only in copies made here.
const MARK: &str = "effectiveParameterRow";
/// The bits of a mark that hold the row; the level is above them.
const ROW_BITS: u32 = 32;

/// A level and a row of its list. A row of [`Effective::steps`] has [`OF_STEPS`] added.
type Place = (Scope, usize);

/// Added to the row of a master other than the one that counts. A list is far shorter.
const OF_STEPS: usize = 1 << 31;

/// The row of a place in its own list, and whether that is the list of [`Effective::steps`].
fn row_of(place: Place) -> (usize, bool) {
    (place.1 % OF_STEPS, place.1 >= OF_STEPS)
}

/// The parameters the export steps read from the master an instance sits at, also where the rest
/// comes from the origin master (`crate::export_steps`).
const STEP_PARAMS: [&str; 3] = ["Filter", "PreFilter", "Scale to UPM"];

fn is_step(p: &Param) -> bool {
    spec_of(&p.name).is_some_and(|s| STEP_PARAMS.contains(&s.name))
}

/// `font` with every parameter marked with its place.
fn marked(font: &Font) -> Font {
    fn mark(params: &mut Params, level: i64) {
        for (row, p) in params.0.iter_mut().enumerate() {
            let Ok(row) = u32::try_from(row) else { return };
            p.extra.insert(Family::Native, MARK, Plist::Number(Number::int((level << ROW_BITS) | i64::from(row))));
        }
    }
    let mut out = font.clone();
    mark(&mut Arc::make_mut(&mut out.info).params, 0);
    Arc::make_mut(&mut out.masters).iter_mut().for_each(|m| mark(&mut m.params, 1));
    Arc::make_mut(&mut out.instances).iter_mut().for_each(|i| mark(&mut i.params, 2));
    out
}

/// The place a parameter of a marked font came from; `None` for one the export made.
fn place_of(p: &Param) -> Option<Place> {
    let Num::Int(mark) = p.extra.get(Family::Native, MARK)?.as_num()? else { return None };
    let level = Scope::ALL.get(usize::try_from(mark >> ROW_BITS).ok()?).copied()?;
    Some((level, usize::try_from(mark & i64::from(u32::MAX)).ok()?))
}

fn placed(p: &Param) -> Option<(Place, &Param)> {
    Some((place_of(p)?, p))
}

// ---------- what each row does ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Effect {
    Applies,
    SwitchedOff,
    Repeated,
    Unknown,
    Idle,
    Unsupported,
}

impl Effect {
    fn name(self) -> &'static str {
        match self {
            Effect::Applies => "applies",
            Effect::SwitchedOff => "switchedOff",
            Effect::Repeated => "repeated",
            Effect::Unknown => "unknown",
            Effect::Idle => "noEffect",
            Effect::Unsupported => "unsupported",
        }
    }
}

/// One parameter of an export.
struct Entry<'f> {
    /// The catalogue's spelling.
    name: String,
    spelling: Option<&'f str>,
    value: Cow<'f, Plist>,
    from: &'static str,
    place: Option<Place>,
    effect: Effect,
    reason: Option<Cow<'static, str>>,
    when: Option<&'static str>,
    interpolated: bool,
    replaces: Vec<(Place, &'f Plist)>,
    /// Without effect in this export for a reason there is nothing to say about: its use is
    /// elsewhere.
    expected: bool,
}

/// The parameters of one export.
struct Effective<'f> {
    entries: Vec<Entry<'f>>,
    /// The index of the master that counts.
    master: Option<usize>,
    /// The index of the master whose [`STEP_PARAMS`] count, when it is another one.
    steps: Option<usize>,
    interpolated: bool,
}

/// What stands in for a replaced row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Winner {
    Row(Place),
    /// A value the export made, by catalogue name.
    Made(String),
}

fn winner(p: &Param) -> Winner {
    place_of(p).map_or_else(|| Winner::Made(catalogue_name(&p.name).into_owned()), Winner::Row)
}

/// What a row turns out to do.
enum Verdict<'i> {
    /// It counts, with the value the export has for it; `None` for the one it stores.
    Applies(Option<&'i Param>),
    Idle(Effect, Option<Cow<'static, str>>, bool),
    ReplacedBy(Winner),
}

/// Why a master's row does not reach an instance of a UFO or a designspace.
const ONLY_NUMBERS: &str = "an instance of this source takes numbers from its masters, and everything else from its default source";
const DEFAULT_BITS: &str = "an instance of this source takes the selection bits from its default source";
const OWN_RECORDS: &str = "the master states name records of its own, which take the place of all of the font's";

fn no_effect(reason: impl Into<Cow<'static, str>>, expected: bool) -> Verdict<'static> {
    Verdict::Idle(Effect::Idle, Some(reason.into()), expected)
}

fn repeated() -> Verdict<'static> {
    Verdict::Idle(Effect::Repeated, None, true)
}

fn spec_of(name: &str) -> Option<&'static ParamSpec> {
    catalog::lookup(name).or_else(|| catalog::lookup(&catalogue_name(name)))
}

/// The levels `levels` names, as a reason lists them.
fn levels_text(levels: Scopes, variable: bool) -> String {
    let names: Vec<&str> = Scope::ALL
        .into_iter()
        .filter(|s| levels.allows(*s))
        .map(|s| match s {
            Scope::Font => "the font",
            Scope::Master => "the master",
            Scope::Instance if variable => "its variable font setting",
            Scope::Instance => "the instance itself",
        })
        .collect();
    names.join(" or ")
}

/// What the export reads, by place and by name.
struct Reading<'i> {
    info: &'i Information,
    variable: bool,
    /// A static instance, not a master.
    instance: bool,
    /// The marked rows the merge left, with their values in this export.
    merged: HashMap<Place, &'i Param>,
    /// The first merged row of each parameter: the one a reader of one value finds.
    first: HashMap<ParamKey<'i>, &'i Param>,
    /// The rows in the lists the stages read directly.
    kept: HashMap<Place, &'i Param>,
    /// For a parameter read directly from some levels, the row that counts.
    direct: HashMap<&'static str, Place>,
    /// The [`STEP_PARAMS`] of the master that counts give way to those of another one.
    other_steps: bool,
}

impl<'i> Reading<'i> {
    fn usage(&self, spec: &ParamSpec) -> Option<Use> {
        reach::reach(spec.name).map(|r| if self.variable { r.variable_font } else { r.static_font })
    }

    /// Whether a row at `level` is there for the other kind of export.
    fn for_other_kind(&self, spec: &ParamSpec, level: Scope) -> bool {
        level != Scope::Instance && reach::reach(spec.name).is_some_and(|r| if self.variable { r.static_font } else { r.variable_font }.reads(level))
    }

    fn judge(&self, place: Place, p: &Param) -> Verdict<'i> {
        if p.disabled {
            return Verdict::Idle(Effect::SwitchedOff, None, true);
        }
        let Some((spec, usage)) = spec_of(&p.name).and_then(|spec| Some((spec, self.usage(spec)?))) else {
            return Verdict::Idle(Effect::Unknown, None, true);
        };
        let level = place.0;
        if self.other_steps && level == Scope::Master && !row_of(place).1 && is_step(p) {
            return no_effect("the instance sits at another master, whose rows of this parameter count", true);
        }
        match usage {
            Use::Elsewhere(why) => no_effect(why, true),
            Use::NoEffect(why) => no_effect(why, self.for_other_kind(spec, level)),
            Use::Unsupported(why) => Verdict::Idle(Effect::Unsupported, Some(why.into()), false),
            Use::First(levels) | Use::Every(levels) if !levels.allows(level) => {
                let kind = if self.variable { "a variable font" } else { "a static font" };
                no_effect(format!("{kind} reads it from {} only", levels_text(levels, self.variable)), self.for_other_kind(spec, level))
            }
            Use::Merged => self.merged(place, p, spec),
            Use::First(levels) => match self.direct.get(spec.name) {
                Some(w) if *w == place => self.in_force(place, levels),
                Some(w) if w.0 == level => repeated(),
                Some(w) => Verdict::ReplacedBy(Winner::Row(*w)),
                None => self.in_force(place, levels),
            },
            Use::Every(levels) => self.in_force(place, levels),
            Use::Name => self.name(place, p, spec),
        }
    }

    /// A row a stage reads directly from one of `levels`, unless the list it is in lost it on the
    /// way to the export: a variable font setting's parameters take the place of the font's and the
    /// masters', and an interpolated master has no metrics links. What only the font states
    /// (linked fonts, the glyph data) is read before that.
    fn in_force(&self, place: Place, levels: Scopes) -> Verdict<'i> {
        match self.kept.get(&place).copied() {
            Some(p) => Verdict::Applies(Some(p)),
            None if levels == Scopes::FONT => Verdict::Applies(None),
            None if self.variable => no_effect("the variable font setting sets it too, which takes the place of the font's and the master's", false),
            None => no_effect("an interpolated instance does not take it from its master", true),
        }
    }

    fn merged(&self, place: Place, p: &Param, spec: &ParamSpec) -> Verdict<'i> {
        // The tables hold one angle; a script's is what the editor shows for its glyphs.
        if spec.name == ITALIC_ANGLE && p.value.as_str().is_some_and(|v| v.contains(':')) {
            return no_effect("an angle for one script is not written to a font; only the editor reads it", true);
        }
        let several = spec.repeatable && spec.name != ITALIC_ANGLE;
        let first = self.first.get(&param_names::key(p)).copied();
        if let Some(own) = self.merged.get(&place).copied()
            && (several || first.and_then(place_of) == Some(place))
        {
            return Verdict::Applies(Some(own));
        }
        let from_default = self.instance && place.0 == Scope::Master && is_ufo_family(self.info.resolved.format);
        let Some(first) = first else {
            // A master of a UFO may state that it has none ([`glyphcraft_model::master_lists`]).
            if ADDED_PARAMS.contains(&spec.name) && !self.instance {
                return no_effect(OWN_RECORDS, false);
            }
            return no_effect("an instance of this source does not take it over from the font or its masters", true);
        };
        match winner(first) {
            Winner::Row((level, _)) if level == place.0 => repeated(),
            Winner::Row((level, _)) if level < place.0 && from_default && SELECTION_FLAGS.contains(&spec.name) => no_effect(DEFAULT_BITS, true),
            // The merge lets a less specific level stand for a flag that is on there (the
            // `fsSelection` bits), and for what an instance of a UFO does not take from a master.
            Winner::Row((level, _)) if level < place.0 && param_flag(&p.value) == Some(false) => no_effect(
                format!("it is on in {}, and a value that is off does not turn it off", levels_text(Scopes::of(level), self.variable)),
                false,
            ),
            Winner::Row((level, _)) if level < place.0 => no_effect(ONLY_NUMBERS, true),
            w => Verdict::ReplacedBy(w),
        }
    }

    /// A row that holds a name.
    fn name(&self, place: Place, p: &Param, spec: &ParamSpec) -> Verdict<'i> {
        let ufo = is_ufo_family(self.info.resolved.format);
        let spellings = glyphcraft_compile::info::name_params(spec.name, ufo, self.instance);
        if !spellings.contains(&p.name.as_str()) {
            return no_effect("this name is read from the General fields, not from a custom parameter spelled like this", false);
        }
        if self.info.resolved.properties.value(spec.name).is_some_and(|v| !v.is_empty()) {
            return no_effect("the General field of this name is set, and it is read first", false);
        }
        let Some(first) = spellings.iter().find_map(|n| self.first.get(&(Cow::Borrowed(*n), None))).copied() else {
            return no_effect("an instance of this source does not take it over from the font or its masters", true);
        };
        match winner(first) {
            Winner::Row(w) if w == place => Verdict::Applies(Some(first)),
            Winner::Row((level, _)) if level == place.0 => repeated(),
            Winner::Row((level, _)) if level < place.0 && first.name == p.name => no_effect(ONLY_NUMBERS, true),
            Winner::Row((level, _)) if level < place.0 => no_effect("another spelling of this name is read first", false),
            w => Verdict::ReplacedBy(w),
        }
    }
}

/// The custom parameters of the font `build` of `font`, whose [`marked`] copy is `marks`. `font`
/// has its linked sources. An error is one the export itself meets.
fn effective<'f>(font: &'f Font, marks: &Font, build: &Build) -> Result<Effective<'f>> {
    let info = Information::of(marks, build)?;
    let instance = match build {
        Build::Static(Target::Instance(i)) => Some(*i),
        Build::Static(Target::Master(_)) => None,
        Build::Variable(setting) => *setting,
    };
    let master = font.masters.iter().position(|m| m.id == info.master);
    // The master an interpolated instance sits at: the export steps read their parameters there,
    // as the font states them.
    let at = instance
        .filter(|_| info.interpolated)
        .and_then(|i| font.master_at(&font.instances.get(i)?.location.in_order(&font.axes)))
        .and_then(|at| font.masters.iter().position(|m| m.id == at.id));
    let steps = at.filter(|at| Some(*at) != master);
    let rows = |params: &'f Params| params.0.iter().enumerate();
    let mut of_master: Vec<(usize, &'f Param)> = master.and_then(|i| font.masters.get(i)).into_iter().flat_map(|m| rows(&m.params)).collect();
    let of_steps = steps.and_then(|i| font.masters.get(i)).into_iter().flat_map(|m| rows(&m.params));
    of_master.extend(of_steps.filter(|(_, p)| is_step(p)).map(|(row, p)| (row + OF_STEPS, p)));
    let levels: Vec<(Scope, Vec<(usize, &'f Param)>)> = [
        Some((Scope::Font, rows(&font.info.params).collect())),
        master.map(|_| (Scope::Master, of_master)),
        instance.and_then(|i| font.instances.get(i)).map(|i| (Scope::Instance, rows(&i.params).collect())),
    ]
    .into_iter()
    .flatten()
    .collect();
    let lists: Vec<&Params> = [
        Some(&info.font.info.params),
        info.font.masters.iter().find(|m| m.id == info.resolved.master).map(|m| &m.params),
        instance.and_then(|i| info.font.instances.get(i)).map(|i| &i.params),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut reading = Reading {
        info: &info,
        variable: matches!(build, Build::Variable(_)),
        instance: matches!(build, Build::Static(Target::Instance(_))),
        merged: info.resolved.params.0.iter().filter(|p| !p.disabled).filter_map(placed).collect(),
        first: HashMap::new(),
        kept: lists.iter().flat_map(|l| l.0.iter()).filter_map(placed).collect(),
        direct: HashMap::new(),
        other_steps: steps.is_some(),
    };
    if at.is_some() {
        for (level, rows) in levels.iter().filter(|(level, _)| *level == Scope::Master) {
            let read = rows.iter().filter(|(row, p)| row_of((*level, *row)).1 == steps.is_some() && !p.disabled && is_step(p));
            reading.kept.extend(read.map(|(row, p)| ((*level, *row), *p)));
        }
    }
    for p in info.resolved.params.0.iter().filter(|p| !p.disabled) {
        reading.first.entry(param_names::key(p)).or_insert(p);
    }
    for (level, rows) in levels.iter().rev() {
        for (row, p) in rows.iter().copied().filter(|(_, p)| !p.disabled) {
            let Some(spec) = spec_of(&p.name) else { continue };
            if *level == Scope::Master && steps.is_some() && !row_of((*level, row)).1 && is_step(p) {
                continue;
            }
            if let Some(usage @ Use::First(_)) = reading.usage(spec)
                && usage.reads(*level)
            {
                reading.direct.entry(spec.name).or_insert((*level, row));
            }
        }
    }

    let mut entries: Vec<Entry<'f>> = Vec::new();
    let mut at: HashMap<Winner, usize> = HashMap::new();
    let mut replaced: Vec<(Winner, (Place, &'f Plist))> = Vec::new();
    // One row counts per level where a parameter that takes one value is read from every level.
    let mut counted: HashSet<(Scope, &str)> = HashSet::new();
    for (level, rows) in &levels {
        for (row, p) in rows.iter().copied() {
            let place = (*level, row);
            let spec = spec_of(&p.name);
            let mut verdict = reading.judge(place, p);
            if let (Verdict::Applies(_), Some(spec)) = (&verdict, spec)
                && !spec.repeatable
                && !counted.insert((*level, spec.name))
            {
                verdict = repeated();
            }
            let (effect, reason, expected, value) = match verdict {
                Verdict::ReplacedBy(w) => {
                    replaced.push((w, (place, &p.value)));
                    continue;
                }
                Verdict::Applies(read) => (Effect::Applies, None, true, read.map(|r| &r.value)),
                Verdict::Idle(effect, reason, expected) => (effect, reason, expected, None),
            };
            let changed = value.filter(|v| **v != p.value);
            let name = spec.map_or(p.name.as_str(), |s| s.name);
            at.insert(Winner::Row(place), entries.len());
            entries.push(Entry {
                name: name.to_string(),
                spelling: (name != p.name).then_some(p.name.as_str()),
                value: changed.map_or(Cow::Borrowed(&p.value), |v| Cow::Owned(v.clone())),
                from: level.name(),
                place: Some(place),
                effect,
                reason,
                when: spec.filter(|_| effect == Effect::Applies).and_then(|s| reach::reach(s.name)?.when),
                interpolated: changed.is_some(),
                replaces: Vec::new(),
                expected,
            });
        }
    }

    // Values no row holds: numbers interpolated where the master that counts sets none, and the
    // export's own defaults.
    let from_masters: HashSet<Cow<'_, str>> =
        lists.iter().flat_map(|l| l.0.iter()).filter(|p| place_of(p).is_none()).map(|p| catalogue_name(&p.name)).collect();
    for p in info.resolved.params.0.iter().filter(|p| !p.disabled) {
        let made = winner(p);
        let Some(spec) = spec_of(&p.name).filter(|s| reading.usage(s) == Some(Use::Merged)) else { continue };
        let first = reading.first.get(&param_names::key(p)).is_some_and(|q| std::ptr::eq(*q, p));
        if !first || !matches!(made, Winner::Made(_)) {
            continue;
        }
        let interpolated = from_masters.contains(spec.name);
        at.insert(made, entries.len());
        entries.push(Entry {
            name: spec.name.to_string(),
            spelling: None,
            value: Cow::Owned(p.value.clone()),
            from: if interpolated { "masters" } else { "default" },
            place: None,
            effect: Effect::Applies,
            reason: None,
            when: reach::reach(spec.name).and_then(|r| r.when),
            interpolated,
            replaces: Vec::new(),
            expected: true,
        });
    }
    for (by, row) in replaced {
        if let Some(entry) = at.get(&by).and_then(|i| entries.get_mut(*i)) {
            entry.replaces.push(row);
        }
    }
    Ok(Effective { entries, master, steps, interpolated: info.interpolated })
}

/// The parameters of `font` (with its linked sources) that do nothing in the exports `builds`,
/// one text each: those these exports do not read from where they are set, and those no export
/// supports yet. Left out are parameters used elsewhere (by the editor, when saving, in the other
/// kind of export), switched-off and repeated rows, and names the catalogue does not know. A
/// build whose levels cannot be worked out is passed over: its export reports why.
pub(super) fn warnings(font: &Font, builds: &[Build]) -> Result<Vec<String>> {
    let marks = marked(font);
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for build in builds {
        crate::work::check()?;
        let found = match effective(font, &marks, build) {
            Ok(found) => found,
            Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
            Err(_) => continue,
        };
        let instance = match build {
            Build::Static(Target::Instance(i)) | Build::Variable(Some(i)) => *i,
            Build::Static(Target::Master(_)) | Build::Variable(None) => 0,
        };
        for entry in found.entries.iter().filter(|e| !e.expected) {
            let Some(place @ (level, _)) = entry.place else { continue };
            let index = match level {
                Scope::Font => 0,
                Scope::Master => found.steps.filter(|_| row_of(place).1).or(found.master).unwrap_or(0),
                Scope::Instance => instance,
            };
            let what = if entry.effect == Effect::Unsupported { "is not supported" } else { "has no effect in this export" };
            let reason = entry.reason.as_deref().unwrap_or_default();
            let text = format!("the custom parameter `{}` of {} {what}: {reason}", entry.name, where_(level, font, index));
            if seen.insert(text.clone()) {
                out.push(text);
            }
        }
    }
    if out.len() > MAX_WARNINGS {
        let more = out.len() - MAX_WARNINGS;
        out.truncate(MAX_WARNINGS);
        out.push(format!(
            "{more} {parameters}",
            parameters = glyphcraft_model::noun(
                more,
                "more custom parameter has no effect; font.customParameters.effective lists it",
                "more custom parameters have no effect; font.customParameters.effective lists them"
            )
        ));
    }
    Ok(out)
}

// ---------- commands ----------

/// The one master or instance `target` names (0 for the font).
fn one_target(p: &Args, font: &Font, scope: Scope) -> Result<usize> {
    match targets(p, font, scope, "target")?.as_slice() {
        [one] => Ok(*one),
        many => Err(p.bad(format!("`target` names {} {}s; give one", many.len(), scope.name()))),
    }
}

fn effective_command(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Args::new("font.customParameters.effective", p)?;
    let scope = scope(&p)?;
    let data = s.glyph_data()?;
    let doc = s.doc()?;
    let mut notes = Vec::new();
    let font = crate::export_steps::linked(&doc.font, doc.path.as_deref(), &data, &mut notes)?;
    let font: &Font = &font;
    let i = one_target(&p, font, scope)?;
    let (build, kind) = match scope {
        Scope::Font => (Build::Variable(None), "variable"),
        Scope::Master => {
            let id = font.masters.get(i).map(|m| m.id.clone()).ok_or_else(|| p.bad(format!("there is no master #{i}")))?;
            (Build::Static(Target::Master(id)), "master")
        }
        Scope::Instance if font.instances.get(i).is_some_and(|inst| inst.kind.is_some()) => (Build::Variable(Some(i)), "variable"),
        Scope::Instance => (Build::Static(Target::Instance(i)), "static"),
    };
    let found = effective(font, &marked(font), &build)?;
    let steps = found.steps.map(|m| describe_target(font, Scope::Master, m));
    let mut out = json!({
        "scope": scope.name(),
        "export": kind,
        "master": found.master.map_or(Value::Null, |m| describe_target(font, Scope::Master, m)),
        "interpolated": found.interpolated,
        "parameters": found.entries.iter().map(|e| entry_json(e, steps.as_ref())).collect::<Vec<_>>(),
    });
    if let Some(obj) = out.as_object_mut() {
        if scope != Scope::Font {
            obj.insert("target".into(), describe_target(font, scope, i));
        }
        if !notes.is_empty() {
            obj.insert("warnings".into(), json!(notes));
        }
    }
    Ok(out)
}

/// `steps`: the master of the rows of [`Effective::steps`].
fn entry_json(entry: &Entry<'_>, steps: Option<&Value>) -> Value {
    let place_json = |out: &mut Map<String, Value>, place: Place| {
        let (row, of_steps) = row_of(place);
        out.insert("row".into(), json!(row));
        if let Some(master) = steps.filter(|_| of_steps) {
            out.insert("master".into(), master.clone());
        }
    };
    let mut out = Map::new();
    out.insert("name".into(), json!(entry.name));
    if let Some(spelling) = entry.spelling {
        out.insert("spelling".into(), json!(spelling));
    }
    out.insert("value".into(), fv::to_json(&entry.value));
    out.insert("from".into(), json!(entry.from));
    if let Some(place) = entry.place {
        place_json(&mut out, place);
    }
    out.insert("effect".into(), json!(entry.effect.name()));
    if let Some(reason) = &entry.reason {
        out.insert("reason".into(), json!(reason));
    }
    if let Some(when) = entry.when {
        out.insert("when".into(), json!(when));
    }
    if entry.interpolated {
        out.insert("interpolated".into(), json!(true));
    }
    if !entry.replaces.is_empty() {
        let rows: Vec<Value> = entry
            .replaces
            .iter()
            .map(|(place, value)| {
                let mut row = Map::new();
                row.insert("from".into(), json!(place.0.name()));
                place_json(&mut row, *place);
                row.insert("value".into(), fv::to_json(value));
                Value::Object(row)
            })
            .collect();
        out.insert("replaces".into(), json!(rows));
    }
    Value::Object(out)
}

fn move_row(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Args::new("font.customParameters.move", p)?;
    let scope = scope(&p)?;
    let index = |key: &str| -> Result<usize> {
        let n = p.opt_int(key, 0, i64::from(u32::MAX))?.ok_or_else(|| p.bad(format!("`{key}` is required")))?;
        usize::try_from(n).map_err(|_| p.bad(format!("`{key}` is too large")))
    };
    let (from, to) = (index("row")?, index("toIndex")?);
    let i = one_target(&p, s.font()?, scope)?;
    let name = s.edit("Move Custom Parameter", |font| {
        let at = where_(scope, font, i);
        let (params, _) = slot(&p, font, scope, i)?;
        let rows = params.0.len();
        for (key, n) in [("row", from), ("toIndex", to)] {
            if n >= rows {
                return Err(p.bad(format!(
                    "{at} has {rows} {custom}, counted from 0; `{key}` {n} is past the last one",
                    custom = glyphcraft_model::noun(rows, "custom parameter row", "custom parameter rows")
                )));
            }
        }
        let param = params.0.remove(from);
        let name = param.name.clone();
        params.0.insert(to, param);
        Ok(name)
    })?;
    let mut out = json!({"scope": scope.name(), "name": name, "row": to});
    if scope != Scope::Font
        && let Some(obj) = out.as_object_mut()
    {
        obj.insert("target".into(), describe_target(s.font()?, scope, i));
    }
    Ok(out)
}
