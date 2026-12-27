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
use glyphcraft_fontinfo::{Scope, Scopes};
use glyphcraft_model::master_lists::{ADDED_PARAMS, SELECTION_FLAGS};
use glyphcraft_model::param_names::{self, ITALIC_ANGLE, ParamKey, catalogue_name};
use glyphcraft_model::plist::{Num, Number, Value as Plist};
use glyphcraft_model::{Family, Font, Param, Params, Target, is_ufo_family, param_flag};

use super::custom_params::where_;
use super::*;
use crate::EngineError;

/// Most warnings [`warnings`] gives.
const MAX_WARNINGS: usize = 100;
/// Most names one of them lists of a parameter with feature code.
const MAX_NAMED: usize = 10;

// ---------- marks ----------

/// The key of the mark in a parameter's extra data. Marks exist only in copies made here.
const MARK: &str = "effectiveParameterRow";
/// The bits of a mark that hold the row; the level is above them.
const ROW_BITS: u32 = 32;

/// A level and a row of its list. A row of [`Effective::steps`] has [`OF_STEPS`] added.
pub type Place = (Scope, usize);

/// Added to the row of a master other than the one that counts. A list is far shorter.
const OF_STEPS: usize = 1 << 31;

/// The row of a place in its own list, and whether that is the list of [`Effective::steps`].
pub fn row_of(place: Place) -> (usize, bool) {
    (place.1 % OF_STEPS, place.1 >= OF_STEPS)
}

/// The parameters the export steps read from the master an instance sits at, also where the rest
/// comes from the origin master (`crate::export_steps`).
const STEP_PARAMS: [&str; 3] = ["Filter", "PreFilter", "Scale to UPM"];

fn is_step(p: &Param) -> bool {
    spec_of(&p.name).is_some_and(|s| STEP_PARAMS.contains(&s.name))
}

/// `font` with every parameter marked with its place.
pub fn marked(font: &Font) -> Font {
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
pub enum Effect {
    Applies,
    SwitchedOff,
    Repeated,
    Unknown,
    Idle,
    Unsupported,
}

impl Effect {
    pub fn name(self) -> &'static str {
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
pub struct Entry<'f> {
    /// The catalogue's spelling.
    pub name: String,
    pub spelling: Option<&'f str>,
    pub value: Cow<'f, Plist>,
    pub from: &'static str,
    pub place: Option<Place>,
    pub effect: Effect,
    pub reason: Option<Cow<'static, str>>,
    pub when: Option<&'static str>,
    pub interpolated: bool,
    pub replaces: Vec<(Place, &'f Plist)>,
    /// Without effect in this export for a reason there is nothing to say about: its use is
    /// elsewhere.
    expected: bool,
}

/// The parameters of one export.
pub struct Effective<'f> {
    pub entries: Vec<Entry<'f>>,
    /// The index of the master that counts.
    pub master: Option<usize>,
    /// The index of the master whose [`STEP_PARAMS`] count, when it is another one.
    pub steps: Option<usize>,
    pub interpolated: bool,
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
pub fn effective<'f>(font: &'f Font, marks: &Font, build: &Build) -> Result<Effective<'f>> {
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

/// What to say of a parameter that is read and names glyphs, masters, axes, classes, prefixes or features `font` lacks:
/// nothing happens for them.
fn unknown_names(font: &Font, entry: &Entry<'_>) -> Option<String> {
    let (mut names, mut count) = glyphcraft_fontinfo::names::unknown(font, &entry.name, &entry.value);
    if count == 0 {
        let param = Param::new(entry.name.clone(), entry.value.clone().into_owned());
        let lists = [&font.info.params].into_iter().chain(font.masters.iter().map(|m| &m.params)).chain(font.instances.iter().map(|i| &i.params));
        let all = lists.flat_map(|list| list.0.iter());
        names = glyphcraft_features::params::missing_entries(&font.features, all, &param);
        count = names.len();
        names.truncate(MAX_NAMED);
    }
    if count == 0 {
        return None;
    }
    let more = count.saturating_sub(names.len());
    let more = if more == 0 { String::new() } else { format!(" and {more} more") };
    Some(format!("names what the font does not have, and does nothing for it: {}{more}", names.join(", ")))
}

/// The parameters of `font` (with its linked sources) that do nothing in the exports `builds`,
/// one text each: those these exports do not read from where they are set, those no export
/// supports yet, and those that name what the font lacks. Left out are parameters used elsewhere (by the editor, when saving, in the other
/// kind of export), switched-off and repeated rows, and names the catalogue does not know, unless one looks misspelled. A
/// build whose levels cannot be worked out is passed over: its export reports why.
pub fn warnings(font: &Font, builds: &[Build]) -> Result<Vec<String>> {
    let marks = marked(font);
    let mut seen: HashSet<String> = HashSet::new();
    let mut slips: HashMap<String, Option<&'static str>> = HashMap::new();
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
        for entry in found.entries.iter().filter(|e| !e.expected || matches!(e.effect, Effect::Applies | Effect::Unknown)) {
            let Some(place @ (level, _)) = entry.place else { continue };
            let index = match level {
                Scope::Font => 0,
                Scope::Master => found.steps.filter(|_| row_of(place).1).or(found.master).unwrap_or(0),
                Scope::Instance => instance,
            };
            if entry.effect == Effect::Applies {
                if let Some(text) = unknown_names(font, entry) {
                    let text = format!("the custom parameter `{}` of {} {text}", entry.name, where_(level, font, index));
                    if seen.insert(text.clone()) {
                        out.push(text);
                    }
                }
                continue;
            }
            if entry.effect == Effect::Unknown {
                let meant = *slips.entry(entry.name.to_string()).or_insert_with(|| catalog::misspelled(&entry.name).map(|p| p.name));
                if let Some(meant) = meant {
                    let text = format!(
                        "the custom parameter `{}` of {} does nothing: no parameter has this name. Did you mean `{meant}`?",
                        entry.name,
                        where_(level, font, index)
                    );
                    if seen.insert(text.clone()) {
                        out.push(text);
                    }
                }
                continue;
            }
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
