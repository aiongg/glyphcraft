//! The reference's variable feature syntax lowered to plain feature-file text (M9.11).
//!
//! Rows: `featureCode.ifdefVariable`, `featureCode.ifndefVariable`,
//! `featureCode.ifdefOtherSymbols`, `featureCode.condition`, `featureCode.conditionRange`,
//! `featureCode.conditionLowerInclusive`, `featureCode.conditionMultipleAxes`,
//! `featureCode.conditionScope`, `featureCode.conditionLowering`, `featureCode.variablePos`,
//! `featureCode.variablePosMultiple`, `featureCode.variablePosFourValue`,
//! `featureCode.variablePosCoordinates`, `featureCode.variablePosLowering`,
//! `featureCode.mm.staticVersusVariable`, `switching.conditionalSubstitution`.
//!
//! Ported from glyphsLib 6.15.0 `builder/variable_features.py` (Apache-2.0, see `NOTICE`): the
//! value-record, anchor and scalar forms it recognises, its scope rules for `condition`, the
//! user-coordinate mapping, the overlay order and the text it writes. The overlay itself is
//! `glyphcraft_interp::overlay`, a port of fontTools' `overlayFeatureVariations`;
//! `fixed_shortest` ports fontTools' `nearestMultipleShortestRepr` (misc/fixedTools.py, MIT
//! License, see `NOTICE`).
//!
//! Contract:
//! - Runs after [`crate::lower::lower`], which keeps or drops the `#ifdef VARIABLE` and
//!   `#ifndef VARIABLE` blocks by target and refuses other symbols, `#else` and nesting.
//! - [`LowerTarget::Variable`]: a value followed by `(tag:coord …) value` alternatives becomes
//!   a variable scalar `(tag=default…:v tag=coord:v …)` in external (user) coordinates, or in a font that holds a part of
//!   its design `(v tag=coordd:v …)` in the design's internal ones ([`DesignPart`]), each value rounded to a whole number; in a value record or anchor, one scalar per component
//!   (a component equal at every location stays a plain number). A feature block holding
//!   `condition` statements becomes the block with its unconditional rules, then a
//!   `conditionset` and `variation` blocks per region, overlapping regions split into
//!   non-overlapping ones, most specific first. Condition limits are internal coordinates
//!   mapped to external ones, on a falling map the lower to the upper; a limit on a flat piece of the map
//!   takes in the piece; a missing limit, or one past the axis's end, is the axis's end; an
//!   inverted range is dropped with a warning. One that only places outside of a part of the design satisfy is no mistake:
//!   its rules are left out, or kept in a block that holds nowhere where they define something other code can name. Condition sets are numbered across every call on one [`VariableSyntax`].
//!   A shaper gets the ordinary rules and those of the blocks whose conditions hold, so each
//!   `variation` block repeats the `script`, `language` and `lookupflag` statements in force before
//!   its condition, and the `language` statements behind it that would take its default rules. A
//!   language only a condition names is named after the ordinary rules too. What a block cannot
//!   say is refused (`surroundings`).
//! - Lookups apply in the order in which the text defines them, so a named lookup block that goes
//!   into several regions is written again under a new name wherever a reference to the first one
//!   would apply it too early, lose its flags, or let the rules around it share a lookup
//!   (`write_stretch`). Other code cannot name such a lookup in a statement, and is refused.
//! - The regions are split per feature block here. The compiler joins those of different blocks
//!   ([`VariableSyntax::conditions`]), and gives a script that only conditions name the default
//!   script's lookups where none of them holds, and such a language those of the script's default
//!   language.
//! - [`LowerTarget::Static`]: each value is the variable scalar evaluated at the location;
//!   each condition keeps or drops its rules by whether the location satisfies it (lower limit
//!   inclusive, upper limit strict, as the handbook describes).
//! - Text the lowering does not touch is copied unchanged; [`Lowered::map`] points the output
//!   back into the input.
//! - Refusals (a condition inside a lookup or outside a feature block, an unknown or repeated
//!   axis, a malformed range or value, the limits below) come back with their byte range and a
//!   message; nothing panics.
//!
//! Differences from glyphsLib: a number that ends a glyph name (`a1 (wght:700) 5`) is not read
//! as a value; condition sets are keyed by their numbers, not by their text.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;

use glyphcraft_geom::variation::{VariationModel, normalize_value};
use glyphcraft_interp::designspace::{AxisInfo, Designspace};
use glyphcraft_interp::overlay::{AxisSpan, OverlayRule, RegionBox, overlay};
use glyphcraft_model::axes::Mapping;
use glyphcraft_model::{AxisRange, Font, NumberDef};

use crate::source_map::OffsetMap;

/// Most condition sets one [`VariableSyntax`] may define.
pub const MAX_CONDITION_SETS: usize = 4_096;
/// Most alternatives one variable value may list.
pub const MAX_VALUE_ALTERNATIVES: usize = 64;
/// Most axes one condition or variable value may name.
pub const MAX_CONDITION_AXES: usize = glyphcraft_model::MAX_AXIS_VALUES;
/// Most `condition` statements one feature block may hold.
pub const MAX_CONDITIONS: usize = 64;
/// Longest feature text lowered, and longest output, in bytes.
pub const MAX_CODE_BYTES: usize = 16 * 1024 * 1024;
/// Deepest brace nesting read.
pub const MAX_NESTING_DEPTH: usize = glyphcraft_fea::MAX_NESTING_DEPTH;
/// Longest value record or anchor (`<` to `>`) read for variable values, in bytes.
pub const MAX_VALUE_RECORD_BYTES: usize = 4_096;
/// Most refusals reported for one text.
pub const MAX_ERRORS: usize = 100;
/// Largest value or coordinate read, in either direction.
pub const MAX_NUMBER: f64 = 1e9;

/// An axis as the feature code sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureAxis {
    pub tag: String,
    pub name: String,
    /// Minimum, origin and maximum in internal coordinates.
    pub internal: AxisRange,
    /// Minimum, origin and maximum in external coordinates.
    pub external: AxisRange,
    /// External to internal map, `(external, internal)` sorted by external value; empty for
    /// identity.
    pub map: Vec<(f64, f64)>,
}

impl FeatureAxis {
    /// The axis `info` of a designspace, named `name` in the font.
    fn of_design(info: &AxisInfo, name: &str) -> FeatureAxis {
        let map = if info.map.is_identity() { Vec::new() } else { info.map.pairs().to_vec() };
        FeatureAxis { tag: info.tag.trim_end().to_string(), name: name.to_string(), internal: info.internal, external: info.external, map }
    }

    /// The axis of a design in a variable font that stands still on it, at the internal coordinate `at`.
    fn pinned(&self, at: f64) -> FeatureAxis {
        let user = if self.map.is_empty() { at } else { self.mapping().to_user(at) };
        let point = |v: f64| AxisRange { minimum: v, default: v, maximum: v };
        FeatureAxis { internal: point(at), external: point(user), ..self.clone() }
    }

    fn mapping(&self) -> Mapping {
        Mapping::new(self.map.clone(), self.external.default)
    }

    /// Whether the internal values fall as the external ones rise.
    fn falls(&self) -> bool {
        let AxisRange { minimum, maximum, .. } = self.internal;
        minimum > maximum || (minimum == maximum && self.mapping().falls())
    }

    /// Internal coordinate `v` normalized to −1…1, clamped to the range. On an axis whose internal
    /// values fall as its external ones rise, the external minimum is still −1.
    fn normalize(&self, v: f64) -> f64 {
        let sign = if self.falls() { -1.0 } else { 1.0 };
        let AxisRange { minimum, default, maximum } = self.internal;
        normalize_value(sign * v, sign * minimum, sign * default, sign * maximum, false).unwrap_or(0.0)
    }

    /// The external coordinate of a place at internal coordinate `v`: the default where the origin stands, else the map
    /// read backwards ([`Mapping::to_user`]), within the axis for a place on it, as the font's named instances have it
    /// (`glyphcraft_interp::designspace::AxisInfo::to_external`).
    fn to_external(&self, v: f64) -> f64 {
        let AxisRange { minimum, default, maximum } = self.internal;
        if same(v, default) {
            return self.external.default;
        }
        let user = short(if self.map.is_empty() { v } else { self.mapping().to_user(v) });
        let on_axis = (minimum.min(maximum)..=minimum.max(maximum)).contains(&v) || same(v, minimum) || same(v, maximum);
        if on_axis { user.max(self.external.minimum).min(self.external.maximum) } else { user }
    }

    /// The external range in which the internal coordinate is `low` or more and `high` or less, a missing limit being the
    /// axis's end. Where the map falls, `low` limits the external values from above. Of the external values a flat piece of
    /// the map has for one limit, the range takes in all. A limit past the axis's end is the end; one past the other end
    /// stays, for the range to come out inverted.
    fn external_range(&self, low: Option<f64>, high: Option<f64>) -> (f64, f64) {
        let ends = |v: f64| {
            let (lowest, highest) = if self.map.is_empty() { (v, v) } else { self.mapping().user_ends(v) };
            // Rounding a limit at the axis's end must not take it off the axis.
            let there = [(self.internal.minimum, self.external.minimum), (self.internal.maximum, self.external.maximum)];
            let there = there.into_iter().filter(|(internal, _)| same(*internal, v)).map(|(_, external)| external);
            there.fold((short(lowest), short(highest)), |(lowest, highest), end| (lowest.min(end), highest.max(end)))
        };
        let (from, to) = if self.falls() { (high, low) } else { (low, high) };
        (
            from.map_or(self.external.minimum, |v| ends(v).0.max(self.external.minimum)),
            to.map_or(self.external.maximum, |v| ends(v).1.min(self.external.maximum)),
        )
    }
}

/// A master as the feature code sees it: its location and number values.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureMaster {
    /// Its index in `Font::masters`.
    pub index: usize,
    pub name: String,
    /// Internal coordinates, parallel to [`FeatureAxes::axes`].
    pub location: Vec<f64>,
    /// The master's number values by number name.
    pub numbers: Vec<(String, f64)>,
}

/// The designspace the lowering works in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureAxes {
    pub axes: Vec<FeatureAxis>,
    pub masters: Vec<FeatureMaster>,
    /// Set for a variable font that holds only a part of its design.
    pub part: Option<DesignPart>,
}

/// The design of which a variable font holds a part: the feature code is written for the design.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DesignPart {
    /// The axes, parallel to [`FeatureAxes::axes`], of each design a location in the code can be meant in, the likeliest
    /// first ([`Designspace::design_axes`]).
    pub designs: Vec<Vec<FeatureAxis>>,
    /// The axes the font does not have, as indices into [`FeatureAxes::axes`], each with the internal coordinate it stands
    /// still at.
    pub pinned: Vec<(usize, f64)>,
}

impl FeatureAxes {
    /// The axes and masters of `font`, for its static fonts: the axis maps and ranges the font states
    /// (`glyphcraft_model::axes::mapping`), drawn out to masters outside them. Each axis has its default where the
    /// variable font has it: a value without a location stands there, so an instance gets what the variable font shows
    /// at its place.
    pub fn from_font(font: &Font) -> FeatureAxes {
        let design = Designspace::new(font).ok();
        let defaults = |i: usize| design.as_ref()?.axes().iter().find(|a| a.font_axis == i).map(|a| (a.external.default, a.internal.default));
        let axes = font
            .axes
            .iter()
            .enumerate()
            .take(MAX_CONDITION_AXES)
            .map(|(i, axis)| {
                let mapping = glyphcraft_model::axes::mapping(font, i);
                let masters = font.masters.iter().map(|m| m.location.design(&font.axes, i));
                let external = drawn_out(glyphcraft_model::axes::range(font, i), &mapping, masters);
                let (default, internal_default) = defaults(i).unwrap_or((external.default, mapping.to_design(external.default)));
                let external = AxisRange { default, ..external };
                let internal = AxisRange {
                    minimum: mapping.to_design(external.minimum),
                    default: internal_default,
                    maximum: mapping.to_design(external.maximum),
                };
                let map = if mapping.is_identity() { Vec::new() } else { mapping.into_pairs() };
                FeatureAxis { tag: axis.tag.chars().take(4).collect(), name: axis.name.clone(), internal, external, map }
            })
            .collect::<Vec<_>>();
        let masters = (0..font.masters.len()).filter_map(|i| feature_master(font, i)).collect();
        FeatureAxes { axes, masters, part: None }
    }

    /// The axes and masters of the variable font of `font` that `designspace` describes. An axis the variable font does not
    /// have is a point, where the font stands still.
    pub fn of_design(font: &Font, designspace: &Designspace) -> Result<FeatureAxes, glyphcraft_interp::InterpError> {
        let named = |infos: Vec<AxisInfo>| -> Vec<FeatureAxis> {
            infos.iter().zip(font.axes.iter()).take(MAX_CONDITION_AXES).map(|(info, axis)| FeatureAxis::of_design(info, &axis.name)).collect()
        };
        let designs: Vec<Vec<FeatureAxis>> = designspace.design_axes(font)?.into_iter().map(named).collect();
        let origin = designspace.origin().and_then(|m| font.masters.get(m.index));
        let mut pinned = Vec::new();
        let mut axes = Vec::with_capacity(font.axes.len());
        for (i, axis) in font.axes.iter().enumerate().take(MAX_CONDITION_AXES) {
            if let Some(info) = designspace.axes().iter().find(|a| a.font_axis == i) {
                axes.push(FeatureAxis::of_design(info, &axis.name));
                continue;
            }
            let Some(whole) = designs.first().and_then(|d| d.get(i)) else { continue };
            let at = designspace.pinned().iter().find(|(axis, _)| *axis == i).map(|(_, at)| *at);
            let at = at.or_else(|| origin.map(|m| m.location.design(&font.axes, i))).unwrap_or(whole.internal.default);
            pinned.push((i, at));
            axes.push(whole.pinned(at));
        }
        let masters = designspace.masters().iter().filter_map(|m| feature_master(font, m.index)).collect();
        let part = (!designs.is_empty()).then_some(DesignPart { designs, pinned });
        Ok(FeatureAxes { axes, masters, part })
    }

    /// A variable value with `values` (parallel to [`FeatureAxes::masters`]) at the masters: in user coordinates,
    /// `(wght=100:10 wght=900:30)`, or for a part of a design in the variable font's own, `(10 wght=1p:30)`, where a user
    /// coordinate would mean the design. `None` without axes. Two masters at one location with different values are an error
    /// naming them.
    pub fn master_scalar(&self, values: &[i32]) -> Result<Option<String>, String> {
        if self.axes.is_empty() {
            return Ok(None);
        }
        let mut seen: Vec<(String, &str, i32)> = Vec::new();
        for (master, value) in self.masters.iter().zip(values) {
            let at = |i: usize, a: &FeatureAxis| master.location.get(i).copied().unwrap_or(a.internal.default);
            let axes = self.axes.iter().enumerate();
            let location: Vec<String> = match &self.part {
                Some(part) => axes
                    .filter(|(i, _)| !part.pinned.iter().any(|(axis, _)| axis == i))
                    .map(|(i, a)| (a, a.normalize(at(i, a))))
                    .filter(|(_, v)| *v != 0.0)
                    .map(|(a, v)| format!("{}={v}p", a.tag))
                    .collect(),
                None => axes.map(|(i, a)| format!("{}={}", a.tag, number_text(a.to_external(at(i, a))))).collect(),
            };
            let location = location.join(",");
            match seen.iter().find(|(l, _, _)| *l == location) {
                Some((_, _, v)) if v == value => {}
                Some((_, other, v)) => {
                    let place = if location.is_empty() { "of the default" } else { location.as_str() };
                    return Err(format!("masters `{other}` and `{}` share the location {place} but give the token {v} and {value}", master.name));
                }
                None => seen.push((location, master.name.as_str(), *value)),
            }
        }
        // The value of the default stands first, without a location.
        seen.sort_by_key(|(location, _, _)| !location.is_empty());
        let entry = |(location, _, value): &(String, &str, i32)| if location.is_empty() { value.to_string() } else { format!("{location}:{value}") };
        Ok(Some(format!("({})", seen.iter().map(entry).collect::<Vec<_>>().join(" "))))
    }

    fn axis(&self, tag: &str) -> Option<(usize, &FeatureAxis)> {
        self.axes.iter().enumerate().find(|(_, a)| a.tag == tag)
    }
}

/// The master at `index` of `font`.
fn feature_master(font: &Font, index: usize) -> Option<FeatureMaster> {
    let master = font.masters.get(index)?;
    let number = |n: &NumberDef| master.number_values.on(n.id).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
    Some(FeatureMaster {
        index,
        name: font.master_label(master).to_string(),
        location: (0..font.axes.len().min(MAX_CONDITION_AXES)).map(|i| master.location.design(&font.axes, i)).collect(),
        numbers: font.numbers.iter().map(|n| (n.name.clone(), number(n))).collect(),
    })
}

/// What the code is lowered for.
#[derive(Clone, Debug, PartialEq)]
pub enum LowerTarget {
    /// A static font at this internal location (parallel to [`FeatureAxes::axes`]; a missing
    /// value is the axis origin).
    Static(Vec<f64>),
    /// A variable font.
    Variable,
}

/// Lowered feature text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lowered {
    pub text: String,
    /// From the output back to the input; the identity when the text is unchanged.
    pub map: OffsetMap,
    /// Rules dropped because they can never apply (an inverted condition range).
    pub warnings: Vec<VariableSyntaxError>,
}

/// Why a stretch of feature text could not be lowered.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct VariableSyntaxError {
    /// Byte offset in the input.
    pub offset: usize,
    /// Length in bytes of the stretch the message is about.
    pub len: usize,
    pub message: String,
}

fn refusal(range: Range<usize>, message: impl Into<String>) -> VariableSyntaxError {
    VariableSyntaxError { offset: range.start, len: range.end.saturating_sub(range.start), message: message.into() }
}

/// `code` with the variable syntax lowered for `target`; condition sets are numbered from 1.
pub fn lower_variable_syntax(code: &str, axes: &FeatureAxes, target: &LowerTarget) -> Result<Lowered, Vec<VariableSyntaxError>> {
    VariableSyntax::new(axes.clone(), target.clone()).lower(code)
}

/// The lowering for one assembly: the condition sets defined so far are shared by every text
/// lowered with it, so each is defined once and the names do not clash.
#[derive(Clone, Debug)]
pub struct VariableSyntax {
    axes: FeatureAxes,
    target: LowerTarget,
    /// The `(tag, min, max)` conditions of each set defined so far, sorted by tag, and its name.
    condition_sets: Vec<(ConditionKey, String)>,
    /// The feature blocks with conditions.
    blocks: Vec<LoweredBlock>,
    /// By feature, the languages its code names outside conditions.
    outside: HashMap<String, NamedLanguages>,
    /// Whether the code includes files beside its feature blocks, which may hold blocks too.
    unread: bool,
    /// The new names of lookup blocks written again.
    names: CopyNames,
    /// The lookups that some region has under a new name, and the feature that defines each.
    copied: HashMap<String, String>,
    /// Whether the condition set that holds nowhere is defined.
    nowhere: bool,
}

/// How the part added to the name of a lookup block written again begins.
const COPY: &str = "gcRegion";

/// Names for lookup blocks written again, none of which the code has.
#[derive(Clone, Debug, Default)]
struct CopyNames {
    /// More underscores than follow [`COPY`] anywhere in the code so far.
    underscores: usize,
    written: usize,
}

impl CopyNames {
    /// Keeps the names out of the way of those in `code`.
    fn avoid(&mut self, code: &str) {
        for (at, _) in code.match_indices(COPY) {
            let behind = code.as_bytes().get(at.saturating_add(COPY.len())..).unwrap_or_default();
            let run = behind.iter().take_while(|b| **b == b'_').count();
            self.underscores = self.underscores.max(run.saturating_add(1));
        }
    }

    /// A new name for the lookup `name`.
    fn take(&mut self, name: &str) -> String {
        let new = format!("{name}_{COPY}{}{}", "_".repeat(self.underscores), self.written);
        self.written = self.written.saturating_add(1);
        new
    }
}

/// A feature block with conditions, as `variation` blocks.
#[derive(Clone, Debug)]
struct LoweredBlock {
    feature: String,
    /// The numbers of its condition sets, in order.
    sets: Vec<usize>,
    /// The script and language of each language its conditions name, and the places in `sets` where they do.
    languages: BTreeMap<System, Vec<usize>>,
}

/// A script (`None` before any `script` statement) and a language.
type System = (Option<String>, String);

/// The languages that some code names for a feature.
#[derive(Clone, Debug, Default)]
struct NamedLanguages {
    /// By language, its scripts.
    scripts: HashMap<String, BTreeSet<Option<String>>>,
    /// The code includes files, which may name any.
    any: bool,
}

impl NamedLanguages {
    /// Adds those of a stretch of code; `now` is what is in force ahead of it, and then behind it.
    fn read(&mut self, statements: &[(Says, &str)], now: &mut InForce) {
        for (says, text) in statements {
            now.apply(says);
            match says {
                Says::Language { tags, .. } => {
                    for tag in tags.iter().filter(|tag| tag.as_str() != "dflt") {
                        self.scripts.entry(tag.clone()).or_default().insert(now.script.clone());
                    }
                }
                Says::Rule => self.any |= text.is_empty(),
                Says::Script(_) | Says::Flags(_) => {}
            }
        }
    }

    fn join(&mut self, other: NamedLanguages) {
        self.any |= other.any;
        for (language, scripts) in other.scripts {
            self.scripts.entry(language).or_default().extend(scripts);
        }
    }

    /// Whether `system` may be among them: the script before any `script` statement is not known here.
    fn has(&self, (script, language): &System) -> bool {
        self.any || self.scripts.get(language).is_some_and(|scripts| script.is_none() || scripts.contains(&None) || scripts.contains(script))
    }
}

/// A condition set's `(tag, min, max)` ranges in external coordinates, sorted by tag.
type ConditionKey = Vec<(String, f64, f64)>;
/// A location as `(axis index, internal coordinate)` pairs and the values stated there.
type Alternative = (Vec<(usize, f64)>, Vec<f64>);
/// A stretch of a feature body: its condition (`None`: unconditional), the statement that set
/// it, and the stretch.
type Segment = (Option<Vec<Limit>>, Range<usize>, Range<usize>);

impl VariableSyntax {
    pub fn new(axes: FeatureAxes, target: LowerTarget) -> Self {
        Self {
            axes,
            target,
            condition_sets: Vec::new(),
            blocks: Vec::new(),
            outside: HashMap::new(),
            unread: false,
            names: CopyNames::default(),
            copied: HashMap::new(),
            nowhere: false,
        }
    }

    /// Notes `code`, another text of the assembly, whose lookup names the lowered texts must not take.
    pub(crate) fn avoid_names(&mut self, code: &str) {
        self.names.avoid(code);
    }

    /// The condition sets of each feature block lowered so far: what
    /// [`glyphcraft_fea::CompileRequest::overlaid`] takes, for the rules of every block whose
    /// condition holds to apply.
    pub fn conditions(&self) -> Vec<glyphcraft_fea::ConditionBlock> {
        let tag = |tag: &str| glyphcraft_fea::Tag::new_checked(tag.as_bytes()).ok();
        let region = |i: &usize| -> Option<Vec<(glyphcraft_fea::Tag, f64, f64)>> {
            self.condition_sets.get(*i)?.0.iter().map(|(axis, min, max)| Some((tag(axis)?, *min, *max))).collect()
        };
        // The languages only the conditions of a block name, in all the code of its feature.
        let languages = |block: &LoweredBlock| -> Vec<glyphcraft_fea::ConditionLanguage> {
            let outside = self.outside.get(&block.feature);
            let own = block.languages.iter().filter(|(system, _)| !self.unread && !outside.is_some_and(|outside| outside.has(system)));
            own.filter_map(|((script, language), regions)| {
                let script = match script {
                    Some(script) => Some(tag(script)?),
                    None => None,
                };
                Some(glyphcraft_fea::ConditionLanguage { script, language: tag(language)?, regions: regions.clone() })
            })
            .collect()
        };
        self.blocks
            .iter()
            .filter_map(|block| {
                let regions: Vec<_> = block.sets.iter().filter_map(region).collect();
                // They go by the places of the regions, which hold only when all are there.
                let languages = if regions.len() == block.sets.len() { languages(block) } else { Vec::new() };
                Some(glyphcraft_fea::ConditionBlock { feature: tag(&block.feature)?, regions, languages })
            })
            .collect()
    }

    /// Notes the languages that the blocks of `code` without conditions name.
    fn note_outside(&mut self, code: &str, masked: &str) {
        let m = masked.as_bytes();
        let includes = |range: Range<usize>| said(code, masked, range).iter().any(|(says, text)| matches!(says, Says::Rule) && text.is_empty());
        let mut pos = 0;
        while let Some(brace) = m.get(pos..).and_then(|rest| rest.iter().position(|c| *c == b'{')).map(|n| pos.saturating_add(n)) {
            self.unread |= includes(pos..brace);
            let body = brace.saturating_add(1);
            // The lowering reports braces that don't match.
            let Ok(Some(close)) = block_end(m, body) else { return };
            let head = masked.get(pos..brace).and_then(|head| head.rsplit(';').next()).unwrap_or("");
            let mut words = head.split_whitespace();
            // A `variation` block of the code itself is not one of the conditions read here.
            if let (Some("feature" | "variation"), Some(tag)) = (words.next(), words.next())
                && conditions(m, body..close).is_empty()
            {
                self.outside.entry(tag.to_string()).or_default().read(&said(code, masked, body..close), &mut InForce::default());
            }
            pos = close.saturating_add(1);
        }
        self.unread |= includes(pos..code.len());
    }

    /// `code` lowered; see the module contract.
    pub fn lower(&mut self, code: &str) -> Result<Lowered, Vec<VariableSyntaxError>> {
        if code.len() > MAX_CODE_BYTES {
            return Err(vec![refusal(0..0, format!("the feature code is larger than {} MB", MAX_CODE_BYTES >> 20))]);
        }
        let masked = mask(code);
        if matches!(self.target, LowerTarget::Variable) {
            self.note_outside(code, &masked);
            self.names.avoid(code);
        }
        if !has_variable_syntax(&masked) {
            self.names_no_copied(&masked, 0..masked.len()).map_err(|e| vec![e])?;
            return Ok(Lowered { text: code.to_string(), map: OffsetMap::identity(), warnings: Vec::new() });
        }
        let (values_text, values_map) = self.lower_values(code)?;
        let mut warnings = Vec::new();
        let (text, conditions_map) = self
            .lower_conditions(&values_text, &mut warnings)
            .map_err(|errors| errors.into_iter().map(|e| remap(e, &values_map)).collect::<Vec<_>>())?;
        let warnings = warnings.into_iter().map(|w| remap(w, &values_map)).collect();
        Ok(Lowered { text, map: OffsetMap::compose(&values_map, &conditions_map), warnings })
    }

    // ── Values ──────────────────────────────────────────────────────────────────────────────

    /// The values pass: value records, anchors and scalars with `(tag:coord)` alternatives.
    fn lower_values(&self, code: &str) -> Result<(String, OffsetMap), Vec<VariableSyntaxError>> {
        let b = code.as_bytes();
        let mut out = Out::default();
        let mut errors = Vec::new();
        let mut copied = 0;
        let mut i = 0;
        while let Some(&c) = b.get(i) {
            let replaced = match c {
                b'#' => {
                    i = line_end(b, i);
                    continue;
                }
                b'"' => {
                    i = string_end(b, i).unwrap_or(i.saturating_add(1));
                    continue;
                }
                b'<' => value_record_end(b, i).map(|end| (end, self.value_record(code, i, end))),
                b'-' | b'0'..=b'9' if !i.checked_sub(1).and_then(|p| b.get(p)).is_some_and(|p| is_name_byte(*p)) => {
                    let Some(number) = number_end(b, i) else {
                        i = i.saturating_add(1);
                        continue;
                    };
                    match scalar_end(b, number) {
                        Some(end) => Some((end, self.scalar(code, i, end))),
                        None => {
                            i = number;
                            continue;
                        }
                    }
                }
                _ => None,
            };
            match replaced {
                Some((end, Ok(Some(text)))) => {
                    out.copy(code, copied..i);
                    out.write(&text, i..end);
                    copied = end;
                    i = end;
                }
                Some((end, Ok(None))) => i = end,
                Some((end, Err(e))) => {
                    if errors.len() < MAX_ERRORS {
                        errors.push(e);
                    }
                    i = end;
                }
                None => i = i.saturating_add(1),
            }
            if out.text.len() > MAX_CODE_BYTES {
                return Err(vec![too_long()]);
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        if copied == 0 && out.text.is_empty() {
            return Ok((code.to_string(), OffsetMap::identity()));
        }
        out.copy(code, copied..code.len());
        Ok((out.text, out.map))
    }

    /// The lowered form of the value record `code[start..end]` (`<` to `>`), or `None` to keep it.
    fn value_record(&self, code: &str, start: usize, end: usize) -> Result<Option<String>, VariableSyntaxError> {
        let range = start..end;
        let record = code.get(start.saturating_add(1)..end.saturating_sub(1)).unwrap_or("").trim();
        if let Some(rest) = record.strip_prefix("anchor") {
            if !record.contains('(') || record.contains("NULL") || record.contains("contourpoint") || has_standard_location(record) {
                return Ok(None);
            }
            let scalars = self.scalars(rest, 2, record, "anchor", &range)?;
            return Ok(Some(format!("<anchor {}>", scalars.join(" "))));
        }
        if !record.contains('(') || has_keyword(record) || has_standard_location(record) {
            return Ok(None);
        }
        let scalars = self.scalars(record, 4, record, "value record", &range)?;
        Ok(Some(format!("<{}>", scalars.join(" "))))
    }

    /// The lowered form of the scalar `code[start..end]`: a default value, then alternatives.
    fn scalar(&self, code: &str, start: usize, end: usize) -> Result<Option<String>, VariableSyntaxError> {
        let range = start..end;
        let text = code.get(range.clone()).unwrap_or("");
        let invalid = || refusal(range.clone(), format!("invalid variable position value `{text}`"));
        let tokens = tokens(text);
        let Some((default, rest)) = tokens.split_first() else { return Ok(None) };
        if rest.len() > MAX_VALUE_ALTERNATIVES.saturating_mul(2) {
            return Err(refusal(range.clone(), format!("a variable value lists more than {MAX_VALUE_ALTERNATIVES} alternatives")));
        }
        let default = self.value(default, &range)?;
        let mut alternatives = Vec::new();
        for pair in rest.chunks(2) {
            let (Some(location), Some(value)) = (pair.first(), pair.get(1)) else { return Err(invalid()) };
            if !location.starts_with('(') || value.starts_with('(') {
                return Err(invalid());
            }
            alternatives.push((self.location(location, &range)?, vec![self.value(value, &range)?]));
        }
        Ok(Some(self.render(&[default], &alternatives, &range)?.join(" ")))
    }

    /// The scalars of a record whose tokens (`tokens(text)`) are `count` default values, then a
    /// location and `count` values per alternative.
    fn scalars(&self, text: &str, count: usize, record: &str, kind: &str, range: &Range<usize>) -> Result<Vec<String>, VariableSyntaxError> {
        if text.len() > MAX_VALUE_RECORD_BYTES {
            return Err(refusal(range.clone(), format!("a variable {kind} is longer than {MAX_VALUE_RECORD_BYTES} bytes")));
        }
        let invalid = || refusal(range.clone(), format!("invalid variable {kind}: <{record}>"));
        let tokens = tokens(text);
        let group = count.saturating_add(1);
        if tokens.len() < count.saturating_mul(2).saturating_add(1) || !tokens.len().saturating_sub(count).is_multiple_of(group) {
            return Err(invalid());
        }
        if tokens.len() / group > MAX_VALUE_ALTERNATIVES {
            return Err(refusal(range.clone(), format!("a variable {kind} lists more than {MAX_VALUE_ALTERNATIVES} alternatives")));
        }
        let number = |t: &&str| if t.starts_with('(') { Err(invalid()) } else { self.value(t, range) };
        let defaults = tokens.iter().take(count).map(number).collect::<Result<Vec<_>, _>>()?;
        let mut alternatives = Vec::new();
        for chunk in tokens.get(count..).unwrap_or(&[]).chunks(group) {
            let Some((location, values)) = chunk.split_first() else { return Err(invalid()) };
            if !location.starts_with('(') {
                return Err(invalid());
            }
            let parsed = self.location(location, range)?;
            if parsed.is_empty() {
                return Err(refusal(range.clone(), format!("invalid axis location {location} in {kind}: <{record}>")));
            }
            alternatives.push((parsed, values.iter().map(number).collect::<Result<Vec<_>, _>>()?));
        }
        self.render(&defaults, &alternatives, range)
    }

    /// One output value per component: a scalar for the variable target (a plain number where
    /// every location agrees), the value at the location for a static target.
    fn render(&self, defaults: &[f64], alternatives: &[Alternative], range: &Range<usize>) -> Result<Vec<String>, VariableSyntaxError> {
        match &self.target {
            LowerTarget::Variable => {
                let default_location =
                    self.axes.axes.iter().map(|a| format!("{}={}", a.tag, number_text(a.external.default))).collect::<Vec<_>>().join(",");
                // In a part of a design the code's coordinates mean the design, and the feature compiler reads them there.
                let designed = self.axes.part.is_some();
                Ok(defaults
                    .iter()
                    .enumerate()
                    .map(|(i, d)| {
                        let value = |vals: &Vec<f64>| vals.get(i).copied().unwrap_or(*d);
                        if alternatives.iter().all(|(_, vals)| value(vals) == *d) {
                            return integer_text(*d);
                        }
                        let default = integer_text(*d);
                        let mut entries = vec![if designed { default } else { format!("{default_location}:{default}") }];
                        for (location, vals) in alternatives {
                            let location = if designed { self.design_location(location) } else { self.external_location(location) };
                            entries.push(format!("{location}:{}", integer_text(value(vals))));
                        }
                        format!("({})", entries.join(" "))
                    })
                    .collect())
            }
            LowerTarget::Static(at) => {
                let normalized = |location: &[(usize, f64)]| -> Vec<f64> {
                    self.axes
                        .axes
                        .iter()
                        .enumerate()
                        .map(|(i, a)| {
                            let v = location.iter().find(|(axis, _)| *axis == i).map_or(a.internal.default, |(_, v)| *v);
                            a.normalize(v)
                        })
                        .collect()
                };
                let mut locations = vec![normalized(&[])];
                let mut masters = vec![defaults.to_vec()];
                for (location, vals) in alternatives {
                    // Two values at one normalised location: the later one wins, as in the
                    // variable font, where the feature compiler keys the values by location.
                    let location = normalized(location);
                    match locations.iter().position(|l| *l == location) {
                        Some(at) => {
                            if let Some(m) = masters.get_mut(at) {
                                *m = vals.clone();
                            }
                        }
                        None => {
                            locations.push(location);
                            masters.push(vals.clone());
                        }
                    }
                }
                let here: Vec<(usize, f64)> = at.iter().copied().enumerate().collect();
                let fail =
                    |e: glyphcraft_geom::variation::VariationError| refusal(range.clone(), format!("the variable value cannot be evaluated: {e}"));
                let model = VariationModel::new(&locations, false).map_err(fail)?;
                let values = model.interpolate(&normalized(&here), &masters).map_err(fail)?;
                Ok(values.iter().map(|v| integer_text(*v)).collect())
            }
        }
    }

    /// A rounded value token.
    fn value(&self, token: &str, range: &Range<usize>) -> Result<f64, VariableSyntaxError> {
        token
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && v.abs() <= MAX_NUMBER)
            .map(ot_round)
            .ok_or_else(|| refusal(range.clone(), format!("the value {token} is out of range")))
    }

    /// The `(axis index, internal coordinate)` pairs of a `(tag:coord …)` token.
    fn location(&self, token: &str, range: &Range<usize>) -> Result<Vec<(usize, f64)>, VariableSyntaxError> {
        let b = token.as_bytes();
        let mut out: Vec<(usize, f64)> = Vec::new();
        let mut i = 0;
        while i < b.len() {
            let Some((tag, coord, end)) = axis_spec(b, i) else {
                i = i.saturating_add(1);
                continue;
            };
            i = end;
            let (index, _) = self.known_axis(tag, range)?;
            let coord = coord
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && v.abs() <= MAX_NUMBER)
                .ok_or_else(|| refusal(range.clone(), format!("the coordinate {coord} is out of range")))?;
            if out.iter().any(|(a, _)| *a == index) {
                return Err(refusal(range.clone(), format!("the location {token} gives axis `{tag}` twice")));
            }
            if out.len() >= MAX_CONDITION_AXES {
                return Err(refusal(range.clone(), format!("a location names more than {MAX_CONDITION_AXES} axes")));
            }
            out.push((index, coord));
        }
        Ok(out)
    }

    fn known_axis(&self, tag: &str, range: &Range<usize>) -> Result<(usize, &FeatureAxis), VariableSyntaxError> {
        self.axes.axis(tag).ok_or_else(|| {
            let known = self.axes.axes.iter().map(|a| format!("`{}`", a.tag)).collect::<Vec<_>>();
            let known = if known.is_empty() { "the font has no axes".to_string() } else { format!("expected one of {}", known.join(", ")) };
            refusal(range.clone(), format!("unknown axis `{tag}` in the feature code; {known}"))
        })
    }

    /// `tag=coord,…` in external coordinates.
    fn external_location(&self, location: &[(usize, f64)]) -> String {
        location
            .iter()
            .filter_map(|(i, v)| self.axes.axes.get(*i).map(|a| format!("{}={}", a.tag, number_text(a.to_external(*v)))))
            .collect::<Vec<_>>()
            .join(",")
    }

    /// `tag=coordd,…` in the design's internal coordinates.
    fn design_location(&self, location: &[(usize, f64)]) -> String {
        let axis = |(i, v): &(usize, f64)| self.axes.axes.get(*i).map(|a| format!("{}={v}d", a.tag));
        location.iter().filter_map(axis).collect::<Vec<_>>().join(",")
    }

    // ── Conditions ──────────────────────────────────────────────────────────────────────────

    /// The conditions pass: each feature block holding `condition` statements rewritten.
    fn lower_conditions(&mut self, code: &str, warnings: &mut Vec<VariableSyntaxError>) -> Result<(String, OffsetMap), Vec<VariableSyntaxError>> {
        let masked = mask(code);
        let m = masked.as_bytes();
        let mut out = Out::default();
        let mut errors = Vec::new();
        let mut copied = 0;
        let mut pos = 0;
        let mut outside: Vec<Range<usize>> = Vec::new();
        while let Some(start) = feature_start(m, pos) {
            let FeatureStart { keyword, tag, extension, body } = start;
            let close = match block_end(m, body) {
                Ok(Some(close)) => close,
                Ok(None) => break,
                Err(()) => {
                    errors.push(refusal(keyword..body, format!("the braces are nested more than {MAX_NESTING_DEPTH} deep")));
                    break;
                }
            };
            let tail = feature_tail(m, close.saturating_add(1), code.get(tag.clone()).unwrap_or(""));
            let body_conditions = conditions(m, body..close);
            match tail {
                Some(end) if !body_conditions.is_empty() => {
                    outside.push(copied..keyword);
                    out.copy(code, copied..keyword);
                    let tag_text = code.get(tag).unwrap_or("");
                    if let Err(e) = self.names_no_copied(&masked, copied..end)
                        && errors.len() < MAX_ERRORS
                    {
                        errors.push(e);
                    }
                    match self.feature(code, &masked, tag_text, extension, keyword..end, body..close, &body_conditions, &mut out, warnings) {
                        Ok(()) => {}
                        Err(e) => {
                            if errors.len() < MAX_ERRORS {
                                errors.push(e);
                            }
                        }
                    }
                    copied = end;
                    pos = end;
                }
                _ => pos = tail.unwrap_or(close.saturating_add(1)),
            }
            if out.text.len() > MAX_CODE_BYTES {
                return Err(vec![too_long()]);
            }
        }
        if let Err(e) = self.names_no_copied(&masked, copied..code.len())
            && errors.len() < MAX_ERRORS
        {
            errors.push(e);
        }
        outside.push(copied..code.len());
        for range in outside {
            if let Some(c) = conditions(m, range).first()
                && errors.len() < MAX_ERRORS
            {
                errors.push(refusal(c.statement.clone(), "a `condition` statement must be inside a feature block (`feature tag { … } tag;`)"));
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        if out.text.is_empty() && copied == 0 {
            return Ok((code.to_string(), OffsetMap::identity()));
        }
        out.copy(code, copied..code.len());
        Ok((out.text, out.map))
    }

    /// One feature block with conditions, written to `out`.
    #[allow(clippy::too_many_arguments)]
    fn feature(
        &mut self,
        code: &str,
        masked: &str,
        tag: &str,
        extension: bool,
        whole: Range<usize>,
        body: Range<usize>,
        found: &[Condition],
        out: &mut Out,
        warnings: &mut Vec<VariableSyntaxError>,
    ) -> Result<(), VariableSyntaxError> {
        if found.len() > MAX_CONDITIONS {
            return Err(refusal(whole, format!("feature `{tag}` holds more than {MAX_CONDITIONS} `condition` statements")));
        }
        let m = masked.as_bytes();
        let mut segments: Vec<Segment> = Vec::new();
        let mut last = body.start;
        let mut current: Option<(Vec<Limit>, Range<usize>)> = None;
        for c in found {
            let depth = depth_at(m, body.start, c.statement.start);
            if depth > 0 {
                let text = code.get(c.statement.clone()).unwrap_or("").trim();
                return Err(refusal(
                    c.statement.clone(),
                    format!("a `condition` statement cannot be inside a lookup block (feature `{tag}`): {text}"),
                ));
            }
            let (limits, statement) = current.take().map_or((None, whole.start..whole.start), |(l, s)| (Some(l), s));
            segments.push((limits, statement, last..c.statement.start));
            let params = masked.get(c.params.clone()).unwrap_or("");
            // A bare `condition;` gives `None`: the rules after it are unconditional again.
            current = self.limits(params, &c.params)?.map(|l| (l, c.statement.clone()));
            last = c.statement.end;
        }
        let (limits, statement) = current.map_or((None, whole.start..whole.start), |(l, s)| (Some(l), s));
        segments.push((limits, statement, last..body.end));

        let ext = if extension { " useExtension" } else { "" };
        let head = whole.start..body.start;
        let tail = body.end..whole.end;
        match self.target.clone() {
            LowerTarget::Static(at) => {
                let kept: Vec<Range<usize>> = segments
                    .into_iter()
                    .filter(|(limits, _, _)| {
                        limits.as_ref().is_none_or(|l| {
                            l.iter().all(|x| x.holds_at(at.get(x.axis).copied().or_else(|| self.axes.axes.get(x.axis).map(|a| a.internal.default))))
                        })
                    })
                    .map(|(_, _, r)| r)
                    .collect();
                out.write(&format!("feature {tag}{ext} {{\n"), head);
                out.copy_stripped(code, &kept);
                out.write(&format!("\n}} {tag};\n"), tail);
            }
            LowerTarget::Variable => {
                let mut base = Vec::new();
                let mut conditional: Vec<(Vec<Limit>, Range<usize>, Range<usize>)> = Vec::new();
                // The segments whose rules apply somewhere, in order, and whether each is conditional.
                let mut placed: Vec<Placed> = Vec::new();
                // Those that apply only outside of the font's part of the design and define what other code can name.
                let mut elsewhere: Vec<Elsewhere> = Vec::new();
                // What the ordinary rules so far leave in force, and its flags.
                let (mut in_force, mut flags) = (InForce::default(), Rc::<str>::from(""));
                let mut ordinary = |range: &Range<usize>, flags: &mut Rc<str>| {
                    let statements = said(code, masked, range.clone());
                    statements.iter().for_each(|(says, _)| in_force.apply(says));
                    if statements.iter().any(|(says, _)| !matches!(says, Says::Rule)) {
                        *flags = Rc::from(in_force.flags.as_str());
                    }
                };
                for (limits, statement, range) in segments {
                    match limits {
                        None => {
                            placed.push(Placed { conditional: false, statement, range: range.clone() });
                            ordinary(&range, &mut flags);
                            base.push(range);
                        }
                        Some(_) if code.get(range.clone()).unwrap_or("").trim().is_empty() => {}
                        Some(l) if l.iter().any(|x| x.user_min > x.user_max) && !l.iter().any(|x| x.void) => {
                            if glyphcraft_fea::defines(code.get(range.clone()).unwrap_or("")) {
                                elsewhere.push(Elsewhere { statement, range, flags: flags.clone(), behind: conditional.len() });
                            }
                        }
                        Some(l) if l.iter().any(|x| x.user_min > x.user_max) => {
                            let ranges = l
                                .iter()
                                .map(|x| format!("{} < {} < {}", number_text(x.user_min), x.tag, number_text(x.user_max)))
                                .collect::<Vec<_>>()
                                .join(", ");
                            warnings.push(refusal(
                                statement,
                                format!("the rules after condition `{ranges}` in feature `{tag}` are dropped: the condition can never match"),
                            ));
                        }
                        Some(l) if l.iter().all(|x| self.whole_axis(x)) => {
                            placed.push(Placed { conditional: false, statement, range: range.clone() });
                            ordinary(&range, &mut flags);
                            base.push(range);
                        }
                        Some(l) => {
                            placed.push(Placed { conditional: true, statement: statement.clone(), range: range.clone() });
                            conditional.push((l, statement, range));
                        }
                    }
                }
                let surroundings = surroundings(code, masked, tag, &placed)?;
                out.write(&format!("feature {tag}{ext} {{\n"), head.clone());
                out.copy_stripped(code, &base);
                for statement in &surroundings.base {
                    out.write(&format!("\n{statement}"), head.clone());
                }
                out.write(&format!("\n}} {tag};\n"), tail.clone());
                self.outside.entry(tag.to_string()).or_default().join(surroundings.outside);
                self.variations(code, masked, tag, &conditional, &surroundings.blocks, &elsewhere, &whole, out)?;
            }
        }
        Ok(())
    }

    /// Writes a stretch that applies nowhere in the font under a condition set that holds nowhere: its limits are the wrong way
    /// round, and the feature compiler leaves its records out (`glyphcraft_fea::Part`).
    fn write_elsewhere(&mut self, code: &str, tag: &str, stretch: &Elsewhere, out: &mut Out) -> Result<(), VariableSyntaxError> {
        // The other sets are numbered from 1.
        const NOWHERE: &str = "conditionset_0";
        let Elsewhere { statement, range, flags, .. } = stretch;
        if !self.nowhere {
            let ranged = self.axes.axes.iter().find(|a| a.external.minimum < a.external.maximum);
            let Some(FeatureAxis { tag, external, .. }) = ranged else { return Ok(()) };
            let (low, high) = (number_text(external.maximum), number_text(external.minimum));
            out.write(&format!("\nconditionset {NOWHERE} {{\n    {tag} {low} {high};\n}} {NOWHERE};\n"), statement.clone());
            self.nowhere = true;
        }
        out.write(&format!("\nvariation {tag} {NOWHERE} {{\n"), statement.clone());
        if !flags.is_empty() {
            out.write(&format!("lookupflag {flags};\n"), statement.clone());
        }
        out.copy(code, range.clone());
        out.write(&format!("\n}} {tag};\n"), statement.clone());
        if out.text.len() > MAX_CODE_BYTES { Err(too_long()) } else { Ok(()) }
    }

    /// The `conditionset` and `variation` blocks of a feature's conditional segments, with the stretches `elsewhere` among them:
    /// each behind the segments whose definitions it names, and ahead of those that stand behind it in the code.
    #[allow(clippy::too_many_arguments)]
    fn variations(
        &mut self,
        code: &str,
        masked: &str,
        tag: &str,
        conditional: &[(Vec<Limit>, Range<usize>, Range<usize>)],
        around: &[Around],
        elsewhere: &[Elsewhere],
        whole: &Range<usize>,
        out: &mut Out,
    ) -> Result<(), VariableSyntaxError> {
        // The segments each of `elsewhere` needs, and those written.
        let mut definers: HashMap<&str, usize> = HashMap::new();
        for (index, (_, _, range)) in conditional.iter().enumerate().filter(|_| !elsewhere.is_empty()) {
            defined_names(masked, range.clone()).into_iter().for_each(|name| {
                definers.entry(name).or_insert(index);
            });
        }
        let needs = |stretch: &Elsewhere| -> BTreeSet<usize> {
            let names = words(masked.get(stretch.range.clone()).unwrap_or(""));
            names.filter_map(|name| definers.get(bare(name)).copied()).filter(|index| *index < stretch.behind).collect()
        };
        let mut waiting: VecDeque<(&Elsewhere, BTreeSet<usize>)> = elsewhere.iter().map(|e| (e, needs(e))).collect();
        let mut done: BTreeSet<usize> = BTreeSet::new();
        let boxes: Vec<Vec<AxisSpan>> = conditional
            .iter()
            .map(|(limits, _, _)| {
                let mut spans: Vec<AxisSpan> =
                    limits.iter().filter(|l| !self.whole_axis(l)).map(|l| AxisSpan { axis: l.axis, min: l.user_min, max: l.user_max }).collect();
                spans.sort_by_key(|s| s.axis);
                spans
            })
            .collect();
        // The overlay only compares bounds, and drops spans of exactly (−1, 1) as normalised
        // coordinates that constrain nothing. Its input is user coordinates, so each bound goes
        // in as its rank among the bounds of its axis, past 1, and comes back after.
        let mut bounds: Vec<(usize, f64)> = boxes.iter().flatten().flat_map(|s| [(s.axis, s.min), (s.axis, s.max)]).collect();
        bounds.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        bounds.dedup();
        let encode = |axis: usize, v: f64| bounds.iter().position(|b| *b == (axis, v)).map_or(v, |rank| rank as f64 + 2.0);
        let decode = |axis: usize, v: f64| {
            let rank = v - 2.0;
            bounds.get(rank as usize).filter(|b| rank >= 0.0 && b.0 == axis).map_or(v, |b| b.1)
        };

        // fontTools merges rules with the same region first, keeping the last one's place.
        let mut rules: Vec<(RegionBox, Vec<usize>)> = Vec::new();
        for (index, spans) in boxes.iter().enumerate().rev() {
            let region = RegionBox(spans.iter().map(|s| AxisSpan { axis: s.axis, min: encode(s.axis, s.min), max: encode(s.axis, s.max) }).collect());
            match rules.iter_mut().find(|(r, _)| *r == region) {
                Some((_, indices)) => indices.push(index),
                None => rules.push((region, vec![index])),
            }
        }
        rules.reverse();
        let rules: Vec<OverlayRule<Vec<usize>>> = rules.into_iter().map(|(region, payload)| OverlayRule { boxes: vec![region], payload }).collect();
        let records = overlay(&rules, glyphcraft_interp::MAX_OVERLAY_WORK)
            .map_err(|e| refusal(whole.clone(), format!("the conditions of feature `{tag}` cannot be combined: {e}")))?;

        // The overlay skips single-point overlaps; a region inside a broader one goes first.
        let mut ordered: Vec<(RegionBox, Vec<usize>)> = Vec::new();
        for record in records {
            let indices = record.payloads.into_iter().flatten().collect();
            let region = RegionBox(
                record.region.0.iter().map(|s| AxisSpan { axis: s.axis, min: decode(s.axis, s.min), max: decode(s.axis, s.max) }).collect(),
            );
            let at = ordered.iter().position(|(other, _)| box_within(&region, other)).unwrap_or(ordered.len());
            ordered.insert(at, (region, indices));
        }
        let stretches: Vec<Vec<Piece>> = conditional.iter().map(|(_, _, range)| pieces(code, masked, range.clone())).collect();
        let mut defined: HashMap<(usize, usize), usize> = HashMap::new();
        let mut sets: Vec<usize> = Vec::with_capacity(ordered.len());
        let mut languages: BTreeMap<System, Vec<usize>> = BTreeMap::new();
        for (i, (region, _)) in ordered.iter().enumerate() {
            let mut conditions: Vec<(String, f64, f64)> =
                region.0.iter().filter_map(|s| self.axes.axes.get(s.axis).map(|a| (a.tag.clone(), s.min, s.max))).collect();
            conditions.sort_by(|a, b| a.0.cmp(&b.0));
            let known = self.condition_sets.iter().position(|(c, _)| *c == conditions);
            sets.push(known.unwrap_or(self.condition_sets.len()));
            let name = match known.and_then(|i| self.condition_sets.get(i)) {
                Some((_, name)) => name.clone(),
                None => {
                    if self.condition_sets.len() >= MAX_CONDITION_SETS {
                        return Err(refusal(whole.clone(), format!("the feature code needs more than {MAX_CONDITION_SETS} condition sets")));
                    }
                    let name = format!("conditionset_{}", self.condition_sets.len().saturating_add(1));
                    let body = conditions
                        .iter()
                        .map(|(t, lo, hi)| format!("{t} {} {}", number_text(*lo), number_text(*hi)))
                        .collect::<Vec<_>>()
                        .join(";\n    ");
                    out.write(&format!("\nconditionset {name} {{\n    {body};\n}} {name};\n"), whole.clone());
                    self.condition_sets.push((conditions, name.clone()));
                    name
                }
            };
            let mut written = Written::default();
            let mut merged = BTreeSet::new();
            for (j, (other, indices)) in ordered.iter().enumerate() {
                if j == i || box_within(region, other) {
                    merged.extend(indices.iter().copied());
                }
            }
            for index in merged {
                let Some((_, statement, _)) = conditional.get(index) else { continue };
                while let Some((stretch, _)) = waiting.pop_front_if(|(stretch, needs)| stretch.behind <= index && needs.is_subset(&done)) {
                    self.write_elsewhere(code, tag, stretch, out)?;
                }
                done.insert(index);
                out.write(&format!("\nvariation {tag} {name} {{\n"), statement.clone());
                let around = around.get(index);
                for system in around.into_iter().flat_map(|a| &a.named) {
                    let places = languages.entry(system.clone()).or_default();
                    if places.last() != Some(&i) {
                        places.push(i);
                    }
                }
                for before in around.into_iter().flat_map(|a| &a.before) {
                    out.write(&format!("{before}\n"), statement.clone());
                    if out.text.len() > MAX_CODE_BYTES {
                        return Err(too_long());
                    }
                }
                let pieces = stretches.get(index).map(Vec::as_slice).unwrap_or_default();
                self.write_stretch(code, masked, tag, (index, pieces), &mut written, &mut defined, out)?;
                for after in around.into_iter().flat_map(|a| &a.after) {
                    out.write(&format!("\n{after}"), statement.clone());
                    if out.text.len() > MAX_CODE_BYTES {
                        return Err(too_long());
                    }
                }
                out.write(&format!("\n}} {tag};\n"), statement.clone());
                if out.text.len() > MAX_CODE_BYTES {
                    return Err(too_long());
                }
            }
        }
        for (stretch, _) in waiting {
            self.write_elsewhere(code, tag, stretch, out)?;
        }
        if !sets.is_empty() {
            self.blocks.push(LoweredBlock { feature: tag.to_string(), sets, languages });
        }
        Ok(())
    }

    /// The rules of a conditional stretch (its number and pieces) in one region, behind what is
    /// `written` there. `defined` holds the pieces written in any region, by stretch and place, and the
    /// order they came in.
    ///
    /// A lookup's place in the text that defines it is its place in the order of application. A
    /// reference to a block of an earlier region therefore stands for the block only where the region
    /// has no lookup of its own yet, and where the blocks it refers to were defined in this order.
    /// It does not end the lookup before it, and does not leave the block's flags to the rules behind,
    /// so a block without rules, or with a `lookupflag`, `script` or `language` statement ahead of
    /// further rules of its stretch, is always written again.
    #[allow(clippy::too_many_arguments)]
    fn write_stretch(
        &mut self,
        code: &str,
        masked: &str,
        tag: &str,
        (index, pieces): (usize, &[Piece]),
        written: &mut Written,
        defined: &mut HashMap<(usize, usize), usize>,
        out: &mut Out,
    ) -> Result<(), VariableSyntaxError> {
        for (n, piece) in pieces.iter().enumerate() {
            let next = defined.len();
            let order = *defined.entry((index, n)).or_insert(next);
            let again = order < next;
            match piece {
                Piece::Text { range, rules } => {
                    out.copy_renaming(code, masked, range.clone(), &written.renamed, again);
                    written.own |= *rules;
                }
                Piece::Block { block, rules, .. } if !again => {
                    out.copy_renaming(code, masked, block.whole.clone(), &written.renamed, false);
                    written.own |= *rules;
                }
                Piece::Block { block, rules, settings } => {
                    let name = code.get(block.name.clone()).unwrap_or("");
                    let behind = pieces.get(n.saturating_add(1)..).unwrap_or_default();
                    let leaves = *settings && behind.iter().any(Piece::has_rules);
                    if *rules && !leaves && !written.own && written.last.is_none_or(|last| last < order) {
                        out.write(&format!("lookup {name};"), block.whole.clone());
                        written.last = Some(order);
                    } else {
                        let name = bare(name);
                        let new = self.names.take(name);
                        out.copy(code, block.whole.start..block.name.start);
                        out.write(&new, block.name.clone());
                        out.copy_renaming(code, masked, block.name.end..block.closing.start, &written.renamed, true);
                        out.write(&new, block.closing.clone());
                        out.copy(code, block.closing.end..block.whole.end);
                        written.own |= *rules;
                        self.copied.entry(name.to_string()).or_insert_with(|| tag.to_string());
                        written.renamed.insert(name.to_string(), new);
                    }
                }
            }
            if out.text.len().max(out.read) > MAX_CODE_BYTES {
                return Err(too_long());
            }
        }
        Ok(())
    }

    /// Refuses a statement in `range` that applies a lookup which an earlier feature block has under
    /// several names: where the conditions of both hold, the lookup would apply twice. In a rule its
    /// name is fine, as every copy does the same.
    fn names_no_copied(&self, masked: &str, range: Range<usize>) -> Result<(), VariableSyntaxError> {
        if self.copied.is_empty() {
            return Ok(());
        }
        for Reference { name, statement } in references(masked.as_bytes(), range) {
            let lookup = bare(masked.get(name.clone()).unwrap_or(""));
            if let Some(tag) = self.copied.get(lookup).filter(|_| statement) {
                return Err(refusal(
                    name,
                    format!(
                        "lookup `{lookup}` is defined after a condition of feature `{tag}` that overlaps another one, so a variable font has it \
                         several times and it cannot be used here; define it before the feature block"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Whether `limit` spans its axis's whole user range, so constrains nothing.
    fn whole_axis(&self, limit: &Limit) -> bool {
        self.axes.axes.get(limit.axis).is_some_and(|a| (limit.user_min, limit.user_max) == (a.external.minimum, a.external.maximum))
    }

    /// The limits of a condition's parameters, or `None` for a bare `condition;`.
    fn limits(&self, params: &str, range: &Range<usize>) -> Result<Option<Vec<Limit>>, VariableSyntaxError> {
        if params.trim().is_empty() {
            return Ok(None);
        }
        let mut limits: Vec<Limit> = Vec::new();
        for part in params.split(',') {
            let part = part.trim();
            if limits.len() >= MAX_CONDITION_AXES {
                return Err(refusal(range.clone(), format!("a condition names more than {MAX_CONDITION_AXES} axes")));
            }
            let Some((min, tag, max)) = axis_range(part) else {
                return Err(refusal(range.clone(), format!("invalid condition axis range `{part}`: write `min < tag < max`, either limit optional")));
            };
            let (axis, found) = self.known_axis(tag, range)?;
            let parse = |v: &str| {
                v.parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && v.abs() <= MAX_NUMBER)
                    .ok_or_else(|| refusal(range.clone(), format!("the limit {v} is out of range")))
            };
            let int_min = min.map(parse).transpose()?;
            let int_max = max.map(parse).transpose()?;
            if limits.iter().any(|l| l.axis == axis) {
                return Err(refusal(range.clone(), format!("the condition gives axis `{tag}` twice")));
            }
            // The compiler refuses a bound past the axis's end, where nothing more is limited.
            let (user_min, user_max) = found.external_range(int_min, int_max);
            let inverted = |a: &FeatureAxis| {
                let (from, to) = a.external_range(int_min, int_max);
                from > to
            };
            let mut designs = self.axes.part.iter().flat_map(|part| &part.designs).filter_map(|axes| axes.get(axis));
            let void = inverted(found) && designs.all(inverted);
            limits.push(Limit { axis, tag: found.tag.clone(), user_min, user_max, int_min, int_max, void });
        }
        Ok(Some(limits))
    }
}

/// A stretch of a feature body whose rules apply somewhere in the design.
struct Placed {
    conditional: bool,
    /// The `condition` statement it is under.
    statement: Range<usize>,
    range: Range<usize>,
}

/// A conditional stretch that applies only outside of the font's part of the design and defines what other code can name.
struct Elsewhere {
    /// The `condition` statement it is under.
    statement: Range<usize>,
    range: Range<usize>,
    /// The lookup flags in force where it starts, for its lookup blocks.
    flags: Rc<str>,
    /// How many of the segments that apply in the font stand ahead of it.
    behind: usize,
}

/// The words of masked feature code.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || matches!(c, ';' | '{' | '}' | '=' | '<' | '>' | '[' | ']' | '(' | ')' | '\'' | ','))
        .filter(|w| !w.is_empty())
}

/// The names of the lookups, classes, anchors, value records and locations that the code in `range` defines.
fn defined_names(masked: &str, range: Range<usize>) -> Vec<&str> {
    let mut out = Vec::new();
    for statement in masked.get(range).unwrap_or("").split_inclusive([';', '{', '}']) {
        let mut found = words(statement);
        let name = match found.next() {
            Some("lookup") if statement.ends_with('{') => found.next(),
            Some("anchorDef" | "valueRecordDef" | "markClass" | "locationDef") => found.last(),
            Some(class) if class.starts_with('@') => Some(class),
            _ => None,
        };
        out.extend(name.map(bare));
    }
    out
}

/// The statements to write around a conditional stretch in its `variation` block.
#[derive(Default)]
struct Around {
    before: Vec<String>,
    after: Vec<String>,
    /// The languages the stretch names, but for the default one.
    named: Vec<System>,
}

/// What the feature block and the `variation` blocks need beside the rules written in them.
#[derive(Default)]
struct Surroundings {
    /// At the end of the feature block.
    base: Vec<String>,
    /// One for each conditional stretch, in order.
    blocks: Vec<Around>,
    /// The languages the ordinary rules name.
    outside: NamedLanguages,
}

/// A statement that says where, or how, the rules after it apply, or a rule.
enum Says {
    Script(String),
    Language { tags: Vec<String>, include: bool },
    Flags(String),
    Rule,
}

/// The [`Says`] statements of `range`, in order, with their text.
fn said<'a>(code: &'a str, masked: &str, range: Range<usize>) -> Vec<(Says, &'a str)> {
    let mut out = Vec::new();
    let mut start = range.start;
    // Behind a closing brace comes the block's name, which may look like a keyword.
    let mut name = false;
    // The end of the range ends a statement too: an include statement needs no semicolon.
    for (offset, byte) in masked.get(range.clone()).unwrap_or("").bytes().chain(std::iter::once(b'{')).enumerate() {
        if !matches!(byte, b';' | b'{' | b'}') {
            continue;
        }
        let at = range.start.saturating_add(offset);
        let span = start..at.saturating_add(1);
        start = span.end;
        let label = std::mem::replace(&mut name, byte == b'}');
        let mut rest = masked.get(span.start..at).unwrap_or("").trim_start();
        // An included file may hold rules, and they stand ahead of the statement.
        while let Some((_, after)) = rest.strip_prefix("include").and_then(|r| r.trim_start().strip_prefix('(')).and_then(|r| r.split_once(')')) {
            out.push((Says::Rule, ""));
            rest = after.trim_start_matches(|c: char| c.is_whitespace() || c == ';');
        }
        if byte != b';' || label {
            continue;
        }
        let from = at.saturating_sub(rest.len());
        let mut words = rest.split_whitespace();
        let Some(keyword) = words.next() else { continue };
        let says = match keyword {
            "script" => Says::Script(words.next().unwrap_or("").to_string()),
            "language" => {
                let excludes = |w: &str| matches!(w, "exclude_dflt" | "excludeDFLT");
                let (options, tags): (Vec<&str>, Vec<&str>) =
                    words.partition(|w| excludes(w) || matches!(*w, "include_dflt" | "includeDFLT" | "required"));
                Says::Language { tags: tags.into_iter().map(str::to_string).collect(), include: !options.into_iter().any(excludes) }
            }
            "lookupflag" => {
                let flags = words.collect::<Vec<_>>().join(" ");
                Says::Flags(if flags == "0" { String::new() } else { flags })
            }
            "sub" | "substitute" | "rsub" | "reversesub" | "pos" | "position" | "enum" | "enumerate" | "ignore" | "lookup" => Says::Rule,
            _ => continue,
        };
        // From the keyword: comments before it are not part of the statement.
        out.push((says, code.get(from..span.end).unwrap_or("")));
    }
    out
}

/// Where rules go: the script and language in force, and the lookup flags.
#[derive(Clone, Default)]
struct InForce {
    /// `None` before any `script` statement.
    script: Option<String>,
    /// The languages of the last statement; `None` for the default language.
    language: Option<String>,
    /// Empty without flags.
    flags: String,
}

impl InForce {
    fn apply(&mut self, says: &Says) {
        match says {
            Says::Script(script) => {
                // Naming the script in force with the default language keeps the flags.
                if self.script.as_ref() != Some(script) || self.language.is_some() {
                    self.flags.clear();
                }
                self.script = Some(script.clone());
                self.language = None;
            }
            Says::Language { tags, .. } => self.language = Some(tags.join(" ")).filter(|t| t != "dflt"),
            Says::Flags(flags) => self.flags.clone_from(flags),
            Says::Rule => {}
        }
    }
}

/// What the blocks of a feature with the stretches `placed` need, so that a shaper has at every
/// location the rules the stretches that apply there give in one feature block. An error where the
/// blocks cannot say it: a rule after a condition's rules whose script, language or flags are those
/// only where the condition holds, and a language that a condition alone names without the default
/// rules, or ahead of further ones.
fn surroundings(code: &str, masked: &str, tag: &str, placed: &[Placed]) -> Result<Surroundings, VariableSyntaxError> {
    let said: Vec<Vec<(Says, &str)>> = placed.iter().map(|p| said(code, masked, p.range.clone())).collect();
    let condition = |p: &Placed| code.get(p.statement.clone()).unwrap_or("").trim().to_string();
    // The languages the ordinary rules name, and whether with the default rules in the end.
    let mut named: HashMap<System, bool> = HashMap::new();
    let mut out = Surroundings::default();
    let (mut now, mut in_force) = (InForce::default(), InForce::default());
    for (_, statements) in placed.iter().zip(&said).filter(|(p, _)| !p.conditional) {
        out.outside.read(statements, &mut in_force);
        for (says, _) in statements {
            now.apply(says);
            if let Says::Language { tags, include } = says {
                named.extend(tags.iter().map(|tag| ((now.script.clone(), tag.clone()), *include)));
            }
        }
    }
    // The `language` statements from each stretch on that take default rules, with their scripts.
    let mut later: Vec<(Option<&str>, &str)> = Vec::new();
    let mut later_from: Vec<usize> = vec![0; placed.len()];
    let mut script: Option<&str> = None;
    let mut scripts: Vec<Vec<Option<&str>>> = Vec::with_capacity(said.len());
    for statements in &said {
        let mut found = Vec::new();
        for (says, text) in statements {
            match says {
                Says::Script(_) => script = Some(text),
                Says::Language { include: true, .. } => found.push(script),
                _ => {}
            }
        }
        scripts.push(found);
    }
    for (index, statements) in said.iter().enumerate().rev() {
        if let Some(from) = later_from.get_mut(index) {
            *from = later.len();
        }
        let languages = statements.iter().filter(|(says, _)| matches!(says, Says::Language { include: true, .. }));
        for ((_, text), script) in languages.rev().zip(scripts.get(index).into_iter().flatten().rev()) {
            later.push((*script, *text));
        }
    }

    let mut now = InForce::default();
    // The statements of the ordinary rules so far.
    let mut before: Vec<String> = Vec::new();
    // The last `script` statement among them, and their bytes.
    let mut before_script: Option<&str> = None;
    let mut before_bytes = 0usize;
    // The conditions after whose rules the script, the language, the flags are not known.
    let (mut script_of, mut language_of, mut flags_of): (Option<&Placed>, Option<&Placed>, Option<&Placed>) = (None, None, None);
    // A condition that names a language of its own, and its script.
    let mut own: Option<(&Placed, Option<String>)> = None;
    let mut size = 0usize;
    for (index, (place, statements)) in placed.iter().zip(&said).enumerate() {
        let entry = now.clone();
        let mut default_rules = false;
        let mut script_statement: Option<&str> = None;
        let mut systems: Vec<System> = Vec::new();
        for (says, text) in statements {
            match says {
                Says::Rule => {
                    if let Some(under) = script_of.or(language_of).or(flags_of) {
                        return Err(refusal(
                            under.statement.clone(),
                            format!(
                                "feature `{tag}`: the rules after `{}` leave another script, language or `lookupflag` for a rule that follows, \
                                 which a variable font cannot give it only where the condition holds; state them again before that rule",
                                condition(under)
                            ),
                        ));
                    }
                    if now.language.is_none() {
                        default_rules = true;
                        if !place.conditional
                            && let Some((under, script)) = &own
                            && (now.script.is_none() || now.script == *script)
                        {
                            return Err(refusal(
                                under.statement.clone(),
                                format!(
                                    "feature `{tag}`: default rules follow the language that only `{}` names; \
                                     name the language before the condition",
                                    condition(under)
                                ),
                            ));
                        }
                    }
                }
                Says::Script(_) => {
                    (script_of, language_of) = (None, None);
                    script_statement = Some(text);
                }
                Says::Language { .. } => language_of = None,
                Says::Flags(_) => flags_of = None,
            }
            now.apply(says);
            let Says::Language { tags, include } = says else { continue };
            if !place.conditional {
                continue;
            }
            let mut new = false;
            for language in tags.iter().filter(|language| language.as_str() != "dflt") {
                let system = (now.script.clone(), language.clone());
                match named.get(&system).copied() {
                    Some(ordinary) if ordinary == *include => {}
                    None if *include => {
                        named.insert(system.clone(), true);
                        new = true;
                    }
                    _ => {
                        return Err(refusal(
                            place.statement.clone(),
                            format!(
                                "feature `{tag}`: language `{language}` after `{}` takes the default rules differently from outside \
                                 the condition, which a variable font cannot do",
                                condition(place)
                            ),
                        ));
                    }
                }
                systems.push(system);
            }
            if new {
                let script = script_statement.or(before_script);
                size = size.saturating_add(script.map_or(0, str::len)).saturating_add(text.len());
                if size > MAX_CODE_BYTES {
                    return Err(too_long());
                }
                out.base.extend(script.map(str::to_string));
                out.base.push((*text).to_string());
                own = Some((place, now.script.clone()));
            }
        }
        if place.conditional {
            // The default rules of this block go to the languages named behind it, as in one block.
            let behind = later_from.get(index).copied().filter(|_| default_rules).unwrap_or(0);
            // Counted before they are written: a script statement is repeated for each language behind it.
            let behind = later.get(..behind).unwrap_or_default();
            size = behind.iter().fold(size.saturating_add(before_bytes), |n, (script, text)| {
                n.saturating_add(script.map_or(0, str::len)).saturating_add(text.len()).saturating_add(1)
            });
            if size > MAX_CODE_BYTES {
                return Err(too_long());
            }
            let after = behind.iter().rev().map(|(script, text)| match script {
                Some(script) => format!("{script} {text}"),
                None => (*text).to_string(),
            });
            out.blocks.push(Around { before: before.clone(), after: after.collect(), named: systems });
            if now.script != entry.script {
                script_of = Some(place);
            }
            if now.language != entry.language {
                language_of = Some(place);
            }
            if now.flags != entry.flags {
                flags_of = Some(place);
            }
            now = entry;
        } else {
            for (says, text) in statements.iter().filter(|(says, _)| !matches!(says, Says::Rule)) {
                if matches!(says, Says::Script(_)) {
                    before_script = Some(text);
                }
                before_bytes = before_bytes.saturating_add(text.len());
                before.push((*text).to_string());
            }
        }
    }
    Ok(out)
}

/// One axis range of a condition.
#[derive(Clone, Debug)]
struct Limit {
    axis: usize,
    tag: String,
    /// The range in external coordinates, a missing limit being the axis's end.
    user_min: f64,
    user_max: f64,
    /// The limits as written (internal coordinates).
    int_min: Option<f64>,
    int_max: Option<f64>,
    /// No place of the design satisfies it. One that only places outside of a part of the design satisfy is no mistake.
    void: bool,
}

impl Limit {
    /// Whether internal coordinate `v` is inside: the lower limit inclusive, the upper strict.
    fn holds_at(&self, v: Option<f64>) -> bool {
        let Some(v) = v else { return false };
        self.int_min.is_none_or(|lo| lo <= v) && self.int_max.is_none_or(|hi| v < hi)
    }
}

/// A `condition …;` statement: the whole statement and its parameters, byte ranges.
#[derive(Clone, Debug)]
struct Condition {
    statement: Range<usize>,
    params: Range<usize>,
}

/// Where a `feature tag {` starts: the keyword, the tag, `useExtension`, the body's first byte.
struct FeatureStart {
    keyword: usize,
    tag: Range<usize>,
    extension: bool,
    body: usize,
}

fn too_long() -> VariableSyntaxError {
    refusal(0..0, format!("the lowered feature code would be larger than {} MB", MAX_CODE_BYTES >> 20))
}

fn remap(mut e: VariableSyntaxError, map: &OffsetMap) -> VariableSyntaxError {
    let range = map.source_range(e.offset..e.offset.saturating_add(e.len));
    e.offset = range.start;
    e.len = range.end.saturating_sub(range.start);
    e
}

// ── Output ──────────────────────────────────────────────────────────────────────────────────

/// Output text with its map back to the input.
#[derive(Default)]
struct Out {
    text: String,
    map: OffsetMap,
    /// The bytes [`Out::copy_renaming`] has read, which may leave most of them out.
    read: usize,
}

impl Out {
    fn copy(&mut self, code: &str, range: Range<usize>) {
        if let Some(s) = code.get(range.clone()).filter(|s| !s.is_empty()) {
            let start = self.text.len();
            self.text.push_str(s);
            self.map.push(start..self.text.len(), range);
        }
    }

    fn write(&mut self, s: &str, origin: Range<usize>) {
        let start = self.text.len();
        self.text.push_str(s);
        self.map.push(start..self.text.len(), origin);
    }

    /// `range` with the lookups that `renamed` names under their new names where the code refers to
    /// them. Where the text is written `again`, its `markClass` statements are left out: they hold for
    /// the whole file, and the compiler refuses one behind a rule that uses a mark class.
    fn copy_renaming(&mut self, code: &str, masked: &str, range: Range<usize>, renamed: &HashMap<String, String>, again: bool) {
        self.read = self.read.saturating_add(range.len());
        let mut edits: Vec<(Range<usize>, &str)> = Vec::new();
        if !renamed.is_empty() {
            let new = |name: &Range<usize>| code.get(name.clone()).and_then(|n| renamed.get(bare(n)));
            edits.extend(references(masked.as_bytes(), range.clone()).into_iter().filter_map(|r| Some((r.name.clone(), new(&r.name)?.as_str()))));
        }
        if again {
            edits.extend(mark_class_statements(masked, range.clone()).into_iter().map(|statement| (statement, "")));
            edits.sort_by_key(|(place, _)| place.start);
        }
        let mut at = range.start;
        for (place, with) in edits {
            self.copy(code, at..place.start);
            if !with.is_empty() {
                self.write(with, place.clone());
            }
            at = place.end;
        }
        self.copy(code, at..range.end);
    }

    /// The ranges joined, white space trimmed from both ends of the whole.
    fn copy_stripped(&mut self, code: &str, ranges: &[Range<usize>]) {
        let text = |r: &Range<usize>| code.get(r.clone()).unwrap_or("");
        let Some(first) = ranges.iter().position(|r| !text(r).trim().is_empty()) else { return };
        let last = ranges.iter().rposition(|r| !text(r).trim().is_empty()).unwrap_or(first);
        for (i, r) in ranges.iter().enumerate().take(last.saturating_add(1)).skip(first) {
            let s = text(r);
            let mut start = r.start;
            let mut end = r.end;
            if i == first {
                start = start.saturating_add(s.len().saturating_sub(s.trim_start().len()));
            }
            if i == last {
                end = end.saturating_sub(s.len().saturating_sub(s.trim_end().len()));
            }
            self.copy(code, start..end.max(start));
        }
    }
}

/// Whether `code` names the axis `tag` where feature code names axes: in a `condition` statement,
/// in the location of a variable value (`(wght:400)`, `wght=400:10`), in a `conditionset` block and
/// in the `DesignAxis` and `location` statements of a STAT table. A glyph, class or feature of that
/// name does not count, nor does anything in a comment or a string.
pub fn names_axis(code: &str, tag: &str) -> bool {
    let tag = tag.trim_end();
    if tag.is_empty() {
        return false;
    }
    let masked = mask(code);
    let m = masked.as_bytes();
    let conditions = conditions(m, 0..m.len());
    let part_of_name = |c: &u8| is_name_byte(*c) || matches!(c, b'-' | b'@' | b'\\');
    let is_number = |i: usize| number_end(m, skip_ws(m, i)).is_some();
    let mut from = 0;
    while let Some(at) = masked.get(from..).and_then(|rest| rest.find(tag)).map(|n| from.saturating_add(n)) {
        let end = at.saturating_add(tag.len());
        from = end;
        let before = m.get(..at).unwrap_or(&[]);
        if before.last().is_some_and(part_of_name) || m.get(end).is_some_and(part_of_name) {
            continue;
        }
        let next = conditions.partition_point(|c| c.params.end <= at);
        if conditions.get(next).is_some_and(|c| c.params.contains(&at)) {
            return true;
        }
        let after = skip_ws(m, end);
        if matches!(m.get(after), Some(b':' | b'=')) && is_number(after.saturating_add(1)) {
            return true;
        }
        let head = before.trim_ascii_end();
        let starts_statement = matches!(head.last(), Some(b'{' | b';'));
        let word = head.rsplit(|c| !is_name_byte(*c)).next().unwrap_or(&[]);
        if is_number(after) && (starts_statement || word == b"DesignAxis" || word == b"location") {
            return true;
        }
    }
    false
}

// ── Scanning ────────────────────────────────────────────────────────────────────────────────

/// `code` with comments and strings blanked: braces and keywords in them do not count. A
/// string runs to the next `"` on its line; without one the `"` is plain text.
fn mask(code: &str) -> String {
    let b = code.as_bytes();
    let mut out = String::with_capacity(code.len());
    let mut copied = 0;
    let mut i = 0;
    while let Some(ahead) = b.get(i..).and_then(|rest| rest.iter().position(|c| matches!(c, b'#' | b'"'))) {
        i = i.saturating_add(ahead);
        let end = if b.get(i) == Some(&b'#') {
            line_end(b, i)
        } else {
            match string_end(b, i) {
                Some(end) => end,
                None => {
                    i = i.saturating_add(1);
                    continue;
                }
            }
        };
        out.push_str(code.get(copied..i).unwrap_or(""));
        // Blank byte for byte, so offsets stay the same.
        out.extend(std::iter::repeat_n(' ', end.saturating_sub(i)));
        copied = end;
        i = end;
    }
    out.push_str(code.get(copied..).unwrap_or(""));
    out
}

/// The end of the line, or of the comment, at `from`: a line feed or a carriage return ends it.
fn line_end(b: &[u8], from: usize) -> usize {
    b.get(from..).and_then(|rest| rest.iter().position(|c| matches!(c, b'\n' | b'\r'))).map_or(b.len(), |n| from.saturating_add(n))
}

/// The end (after the closing quote) of a string starting at `from`, closed on the same line.
fn string_end(b: &[u8], from: usize) -> Option<usize> {
    let rest = b.get(from.saturating_add(1)..)?;
    let n = rest.iter().position(|c| *c == b'"' || *c == b'\n')?;
    (rest.get(n) == Some(&b'"')).then_some(from.saturating_add(n).saturating_add(2))
}

/// Letters, digits, `_`, `.` and every non-ASCII byte: the characters of a name.
fn is_name_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c >= 0x80
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while b.get(i).is_some_and(u8::is_ascii_whitespace) {
        i = i.saturating_add(1);
    }
    i
}

/// The end of a number `-?\d+(\.\d+)?` at `i`.
fn number_end(b: &[u8], i: usize) -> Option<usize> {
    let mut j = if b.get(i) == Some(&b'-') { i.saturating_add(1) } else { i };
    let digits = |mut k: usize| {
        while b.get(k).is_some_and(u8::is_ascii_digit) {
            k = k.saturating_add(1);
        }
        k
    };
    let k = digits(j);
    if k == j {
        return None;
    }
    j = k;
    if b.get(j) == Some(&b'.') && b.get(j.saturating_add(1)).is_some_and(u8::is_ascii_digit) {
        j = digits(j.saturating_add(1));
    }
    Some(j)
}

/// A four-character axis tag at `i`.
fn tag_end(b: &[u8], i: usize) -> Option<usize> {
    let end = i.checked_add(4)?;
    b.get(i..end)?.iter().all(u8::is_ascii_alphanumeric).then_some(end)
}

/// `tag : number` at `i`: the tag, the number and the end.
fn axis_spec(b: &[u8], i: usize) -> Option<(&str, &str, usize)> {
    let tag = tag_end(b, i)?;
    let colon = skip_ws(b, tag);
    if b.get(colon) != Some(&b':') {
        return None;
    }
    let start = skip_ws(b, colon.saturating_add(1));
    let end = number_end(b, start)?;
    let text = |r: Range<usize>| b.get(r).and_then(|s| std::str::from_utf8(s).ok());
    Some((text(i..tag)?, text(start..end)?, end))
}

/// The end of the alternatives `(tag:coord …) value …` after a number ending at `from`; `None`
/// when there is none.
fn scalar_end(b: &[u8], from: usize) -> Option<usize> {
    let mut end = from;
    let mut count = 0;
    while let Some(next) = alternative_end(b, end) {
        end = next;
        count += 1;
        if count > MAX_VALUE_ALTERNATIVES {
            break;
        }
    }
    (count > 0).then_some(end)
}

/// `\s*\(\s*spec(\s*,?\s*spec)*\s*\)\s*number` at `i`.
fn alternative_end(b: &[u8], i: usize) -> Option<usize> {
    let open = skip_ws(b, i);
    if b.get(open) != Some(&b'(') {
        return None;
    }
    let (_, _, mut j) = axis_spec(b, skip_ws(b, open.saturating_add(1)))?;
    loop {
        let mut k = skip_ws(b, j);
        if b.get(k) == Some(&b',') {
            k = skip_ws(b, k.saturating_add(1));
        }
        match axis_spec(b, k) {
            Some((_, _, end)) => j = end,
            None => break,
        }
    }
    let close = skip_ws(b, j);
    if b.get(close) != Some(&b')') {
        return None;
    }
    number_end(b, skip_ws(b, close.saturating_add(1)))
}

/// The end (after `>`) of a value record starting with `<` at `i`; one nested `<…>` allowed, no
/// `;` inside.
fn value_record_end(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i.saturating_add(1);
    loop {
        match *b.get(j)? {
            b'>' => return Some(j.saturating_add(1)),
            b';' => return None,
            b'<' => {
                let rest = b.get(j.saturating_add(1)..)?;
                let n = rest.iter().position(|c| matches!(c, b'<' | b'>' | b';'))?;
                if rest.get(n) != Some(&b'>') {
                    return None;
                }
                j = j.saturating_add(n).saturating_add(2);
            }
            _ => j = j.saturating_add(1),
        }
    }
}

/// The `(…)` groups and numbers of a value, in order.
fn tokens(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    // Once no `)` follows, no later `(` opens a group: searching again would be quadratic.
    let mut closed = true;
    while let Some(&c) = b.get(i) {
        if c == b'(' {
            if closed {
                match b.get(i..).and_then(|rest| rest.iter().position(|c| *c == b')')) {
                    Some(n) => {
                        let end = i.saturating_add(n).saturating_add(1);
                        out.extend(text.get(i..end));
                        i = end;
                        continue;
                    }
                    None => closed = false,
                }
            }
        } else if let Some(end) = number_end(b, i) {
            out.extend(text.get(i..end));
            i = end;
            continue;
        }
        i = i.saturating_add(1);
    }
    out
}

/// Whether `record` has `device`, `contourpoint` or `NULL` as a word.
fn has_keyword(record: &str) -> bool {
    ["device", "contourpoint", "NULL"].iter().any(|word| {
        record.match_indices(word).any(|(at, w)| {
            let before = at.checked_sub(1).and_then(|p| record.as_bytes().get(p));
            let after = record.as_bytes().get(at.saturating_add(w.len()));
            let word_byte = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_' || *c >= 0x80;
            !before.is_some_and(word_byte) && !after.is_some_and(word_byte)
        })
    })
}

/// Whether `record` already holds a standard variable value: a location, then a number or a
/// record of them (`wght=400:10`, `wght=1n:10`, `wght=600d+,wdth=80:<10 20>`, `@bold:10`).
fn has_standard_location(record: &str) -> bool {
    let b = record.as_bytes();
    (0..b.len()).any(|i| {
        // Only a named location has an `@` in a value record or anchor.
        if b.get(i) == Some(&b'@') {
            return true;
        }
        let Some(tag) = tag_end(b, i) else { return false };
        let eq = skip_ws(b, tag);
        if b.get(eq) != Some(&b'=') {
            return false;
        }
        let Some(mut end) = number_end(b, skip_ws(b, eq.saturating_add(1))) else { return false };
        if b.get(end).is_some_and(|c| matches!(c, b'u' | b'd' | b'n' | b'p')) {
            end = end.saturating_add(1);
            if b.get(end).is_some_and(|c| matches!(c, b'+' | b'-')) {
                end = end.saturating_add(1);
            }
        }
        // A comma goes on to the location's next axis.
        matches!(b.get(skip_ws(b, end)), Some(b':' | b','))
    })
}

/// Whether the masked text holds anything this pass rewrites: a `condition` keyword or a
/// `(tag:` location.
fn has_variable_syntax(masked: &str) -> bool {
    let b = masked.as_bytes();
    !conditions(b, 0..b.len()).is_empty()
        || b.iter().enumerate().any(|(i, c)| {
            *c == b'(' && {
                let at = skip_ws(b, i.saturating_add(1));
                tag_end(b, at).is_some_and(|end| b.get(skip_ws(b, end)) == Some(&b':'))
            }
        })
}

/// The `condition …;` statements in `range` of the masked text: the word `condition` on its own
/// (not part of a name) as the first word of a statement, up to the next `;`. A glyph named
/// `condition` inside a rule is no statement.
fn conditions(m: &[u8], range: Range<usize>) -> Vec<Condition> {
    const WORD: &[u8] = b"condition";
    let starts_statement = |i: usize| {
        let before = m.get(..i).and_then(|head| head.iter().rposition(|c| !c.is_ascii_whitespace()));
        before.and_then(|p| m.get(p)).is_none_or(|c| matches!(c, b';' | b'{' | b'}'))
    };
    let mut out = Vec::new();
    // Most code has none.
    if m.get(range.clone()).and_then(|part| std::str::from_utf8(part).ok()).is_some_and(|part| !part.contains("condition")) {
        return out;
    }
    let mut i = range.start;
    while i.saturating_add(WORD.len()) <= range.end {
        let end = i.saturating_add(WORD.len());
        let is_word = m.get(i..end) == Some(WORD)
            && !i.checked_sub(1).and_then(|p| m.get(p)).is_some_and(|c| is_name_byte(*c))
            && !m.get(end).is_some_and(|c| is_name_byte(*c))
            && starts_statement(i);
        if !is_word {
            i = i.saturating_add(1);
            continue;
        }
        let Some(semi) = m.get(end..range.end).and_then(|rest| rest.iter().position(|c| *c == b';')).map(|n| end.saturating_add(n)) else {
            break;
        };
        out.push(Condition { statement: i..semi.saturating_add(1), params: end..semi });
        i = semi.saturating_add(1);
    }
    out
}

/// The next `feature tag (useExtension)? {` at or after `from` in the masked text.
fn feature_start(m: &[u8], from: usize) -> Option<FeatureStart> {
    const WORD: &[u8] = b"feature";
    let mut i = from;
    while i < m.len() {
        let at = m.get(i..)?.windows(WORD.len()).position(|w| w == WORD)?.saturating_add(i);
        i = at.saturating_add(1);
        if at.checked_sub(1).and_then(|p| m.get(p)).is_some_and(|c| is_name_byte(*c)) {
            continue;
        }
        let after = at.saturating_add(WORD.len());
        let tag_start = skip_ws(m, after);
        if tag_start == after {
            continue;
        }
        let Some(tag_stop) = tag_end(m, tag_start) else { continue };
        let mut j = tag_stop;
        let mut extension = false;
        let k = skip_ws(m, j);
        if k > j && m.get(k..k.saturating_add(12)) == Some(b"useExtension".as_slice()) {
            j = k.saturating_add(12);
            extension = true;
        }
        let brace = skip_ws(m, j);
        if m.get(brace) == Some(&b'{') {
            return Some(FeatureStart { keyword: at, tag: tag_start..tag_stop, extension, body: brace.saturating_add(1) });
        }
    }
    None
}

/// A `lookup name { … } name;` block: all of it, its name, the text in its braces, and the name
/// behind them.
struct LookupBlock {
    whole: Range<usize>,
    name: Range<usize>,
    body: Range<usize>,
    closing: Range<usize>,
}

/// A part of a conditional stretch.
enum Piece {
    /// Text without lookup blocks, and whether it has rules, which make lookups of their own.
    Text { range: Range<usize>, rules: bool },
    /// A lookup block, and whether it has rules, and `lookupflag`, `script` or `language` statements,
    /// which stay in force behind it.
    Block { block: LookupBlock, rules: bool, settings: bool },
}

impl Piece {
    fn has_rules(&self) -> bool {
        match self {
            Piece::Text { rules, .. } | Piece::Block { rules, .. } => *rules,
        }
    }
}

/// What a region has so far.
#[derive(Default)]
struct Written {
    /// A lookup defined in this region.
    own: bool,
    /// The place, among the pieces of all regions, of the last block referred to.
    last: Option<usize>,
    /// The new names of the blocks written again here.
    renamed: HashMap<String, String>,
}

/// The parts of `range`, without the white space at its ends.
fn pieces(code: &str, masked: &str, range: Range<usize>) -> Vec<Piece> {
    let text = code.get(range.clone()).unwrap_or("");
    let start = range.start.saturating_add(text.len().saturating_sub(text.trim_start().len()));
    let end = range.end.saturating_sub(text.len().saturating_sub(text.trim_end().len())).max(start);
    let between = |range: Range<usize>| {
        // A reference makes no lookup.
        let rule = |(says, text): &(Says, &str)| matches!(says, Says::Rule) && !text.starts_with("lookup");
        Piece::Text { rules: said(code, masked, range.clone()).iter().any(rule), range }
    };
    let mut out = Vec::new();
    let mut at = start;
    for block in lookup_blocks(masked.as_bytes(), start..end) {
        out.push(between(at..block.whole.start));
        at = block.whole.end;
        let said = said(code, masked, block.body.clone());
        let rules = said.iter().any(|(says, _)| matches!(says, Says::Rule));
        let settings = said.iter().any(|(says, _)| !matches!(says, Says::Rule));
        out.push(Piece::Block { block, rules, settings });
    }
    out.push(between(at..end));
    out
}

/// A place that names a lookup without defining it, and whether it is a statement of its own.
struct Reference {
    name: Range<usize>,
    statement: bool,
}

/// The references to lookups in `range` of the masked text, in order: `lookup name;` and the
/// `lookup name` of contextual rules.
fn references(m: &[u8], range: Range<usize>) -> Vec<Reference> {
    let ends = |c: u8| c.is_ascii_whitespace() || matches!(c, b';' | b'{' | b'}' | b'[' | b']' | b'(' | b')' | b'<' | b'>' | b'\'' | b',');
    let word_end = |mut i: usize| {
        while i < range.end && m.get(i).is_some_and(|c| !ends(*c)) {
            i = i.saturating_add(1);
        }
        i
    };
    let mut out = Vec::new();
    let mut starts = true;
    let mut i = range.start;
    while i < range.end {
        let Some(&c) = m.get(i) else { break };
        if ends(c) {
            if !c.is_ascii_whitespace() {
                starts = matches!(c, b';' | b'{' | b'}');
            }
            i = i.saturating_add(1);
            continue;
        }
        let word = i..word_end(i);
        i = word.end;
        let first = std::mem::replace(&mut starts, false);
        if m.get(word) != Some(b"lookup".as_slice()) {
            continue;
        }
        let start = skip_ws(m, i);
        let name = start..word_end(start);
        if name.is_empty() {
            continue;
        }
        i = name.end;
        let behind = skip_ws(m, name.end);
        let defines = m.get(behind) == Some(&b'{') || m.get(behind..word_end(behind)) == Some(b"useExtension".as_slice());
        if !defines {
            out.push(Reference { name, statement: first && m.get(behind) == Some(&b';') });
        }
    }
    out
}

/// The `markClass …;` statements in `range` of the masked text, in order.
fn mark_class_statements(masked: &str, range: Range<usize>) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = range.start;
    for (offset, byte) in masked.get(range.clone()).unwrap_or("").bytes().enumerate() {
        if !matches!(byte, b';' | b'{' | b'}') {
            continue;
        }
        let at = range.start.saturating_add(offset);
        let statement = masked.get(start..at).unwrap_or("").trim_start();
        start = at.saturating_add(1);
        let keyword =
            statement.strip_prefix("markClass").is_some_and(|rest| rest.starts_with(|c: char| c.is_whitespace() || matches!(c, '[' | '@' | '\\')));
        if byte == b';' && keyword {
            out.push(at.saturating_sub(statement.len())..start);
        }
    }
    out
}

/// A name without the backslash that keeps it from being read as a keyword.
fn bare(name: &str) -> &str {
    name.strip_prefix('\\').unwrap_or(name)
}

/// The named lookup blocks in `range` of the masked text, in order.
fn lookup_blocks(m: &[u8], range: Range<usize>) -> Vec<LookupBlock> {
    const WORD: &[u8] = b"lookup";
    let name_end = |mut i: usize| {
        while m.get(i).is_some_and(|c| !c.is_ascii_whitespace() && !matches!(c, b'{' | b'}' | b';')) {
            i = i.saturating_add(1);
        }
        i
    };
    let mut out = Vec::new();
    let mut starts = true;
    let mut i = range.start;
    while i < range.end {
        let Some(&c) = m.get(i) else { break };
        if c.is_ascii_whitespace() || matches!(c, b';' | b'{' | b'}') {
            starts |= !c.is_ascii_whitespace();
            i = i.saturating_add(1);
            continue;
        }
        let word = i..name_end(i);
        i = word.end;
        if !std::mem::replace(&mut starts, false) || m.get(word.clone()) != Some(WORD) {
            continue;
        }
        let name_start = skip_ws(m, word.end);
        let name = name_start..name_end(name_start);
        let mut brace = skip_ws(m, name.end);
        if m.get(brace..brace.saturating_add(12)) == Some(b"useExtension".as_slice()) {
            brace = skip_ws(m, brace.saturating_add(12));
        }
        if m.get(brace) != Some(&b'{') {
            continue;
        }
        let Ok(Some(close)) = block_end(m, brace.saturating_add(1)) else { break };
        let closing_start = skip_ws(m, close.saturating_add(1));
        let closing = closing_start..name_end(closing_start);
        let mut end = skip_ws(m, closing.end);
        if m.get(end) == Some(&b';') {
            end = end.saturating_add(1);
        }
        if end > range.end {
            break;
        }
        out.push(LookupBlock { whole: word.start..end, name, body: brace.saturating_add(1)..close, closing });
        i = end;
        starts = true;
    }
    out
}

/// The index of the `}` closing the block whose body starts at `from`; `Err` past
/// [`MAX_NESTING_DEPTH`].
fn block_end(m: &[u8], from: usize) -> Result<Option<usize>, ()> {
    let mut depth = 1usize;
    for (i, c) in m.iter().enumerate().skip(from) {
        match c {
            b'{' => {
                depth = depth.saturating_add(1);
                if depth > MAX_NESTING_DEPTH {
                    return Err(());
                }
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Ok(Some(i));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

/// The end of `\s*tag\s*;` at `from`.
fn feature_tail(m: &[u8], from: usize, tag: &str) -> Option<usize> {
    let start = skip_ws(m, from);
    let end = start.checked_add(tag.len())?;
    if tag.is_empty() || m.get(start..end) != Some(tag.as_bytes()) {
        return None;
    }
    let semi = skip_ws(m, end);
    (m.get(semi) == Some(&b';')).then_some(semi.saturating_add(1))
}

/// Opening minus closing braces in `m[from..to]`.
fn depth_at(m: &[u8], from: usize, to: usize) -> i64 {
    m.get(from..to).unwrap_or(&[]).iter().fold(0i64, |d, c| match c {
        b'{' => d.saturating_add(1),
        b'}' => d.saturating_sub(1),
        _ => d,
    })
}

/// `[min <] tag [< max]`, the whole of `part`, at least one limit.
fn axis_range(part: &str) -> Option<(Option<&str>, &str, Option<&str>)> {
    let b = part.as_bytes();
    let mut i = 0;
    let mut min = None;
    if let Some(end) = number_end(b, 0) {
        let lt = skip_ws(b, end);
        if b.get(lt) == Some(&b'<') {
            min = part.get(0..end);
            i = skip_ws(b, lt.saturating_add(1));
        }
    }
    let tag_stop = tag_end(b, i)?;
    let tag = part.get(i..tag_stop)?;
    let mut max = None;
    let mut j = tag_stop;
    let lt = skip_ws(b, j);
    if b.get(lt) == Some(&b'<') {
        let start = skip_ws(b, lt.saturating_add(1));
        let end = number_end(b, start)?;
        max = part.get(start..end);
        j = end;
    }
    (j == b.len() && (min.is_some() || max.is_some())).then_some((min, tag, max))
}

/// Whether every axis range of `a` is inside `b`'s (an axis a box leaves out spans everything).
fn box_within(a: &RegionBox, b: &RegionBox) -> bool {
    let span = |r: &RegionBox, axis: usize| r.0.iter().find(|s| s.axis == axis).map_or((f64::NEG_INFINITY, f64::INFINITY), |s| (s.min, s.max));
    a.0.iter().chain(b.0.iter()).all(|s| {
        let (a_min, a_max) = span(a, s.axis);
        let (b_min, b_max) = span(b, s.axis);
        !(a_min < b_min || a_max > b_max)
    })
}

// ── Numbers ─────────────────────────────────────────────────────────────────────────────────

/// fontTools' `otRound`: halves round up.
fn ot_round(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// A whole number as text.
fn integer_text(v: f64) -> String {
    let v = ot_round(v);
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

/// A number as its shortest decimal, without a trailing `.0`.
fn number_text(v: f64) -> String {
    if v == 0.0 { "0".into() } else { format!("{v}") }
}

/// `range` (external) drawn out to `masters` (internal coordinates) outside it, as the designspace draws an axis out to
/// its masters (`glyphcraft_interp::designspace`). Virtual masters are not among them.
fn drawn_out(range: AxisRange, mapping: &Mapping, masters: impl Iterator<Item = f64>) -> AxisRange {
    let (a, b) = (mapping.to_design(range.minimum), mapping.to_design(range.maximum));
    let outside = |v: &f64| (*v < a.min(b) || *v > a.max(b)) && !same(*v, a) && !same(*v, b);
    masters.filter(outside).map(|v| mapping.to_user(v)).fold(range, |r, user| AxisRange {
        minimum: r.minimum.min(user),
        maximum: r.maximum.max(user),
        ..r
    })
}

/// Whether two coordinates are the same, to the rounding of a computed one.
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * (1.0 + a.abs().max(b.abs()))
}

/// The external coordinate `user` at the precision of a 16.16 fixed-point number and with the fewest
/// decimals that keep it (fontTools' `floatToFixedToStr`).
fn short(user: f64) -> f64 {
    fixed_shortest(user).parse::<f64>().unwrap_or(user)
}

/// fontTools' `nearestMultipleShortestRepr(value, 1 / 65536)`.
fn fixed_shortest(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return "0".into();
    }
    let factor = 1.0 / 65536.0;
    let value = ot_round(value / factor) * factor;
    let eps = 0.5 * factor;
    let (lo, hi) = (value - eps, value + eps);
    if lo.trunc() != hi.trunc() {
        return format!("{}", value.round_ties_even());
    }
    let lo_s = format!("{lo:.8}");
    let hi_s = format!("{hi:.8}");
    let first_diff = lo_s.bytes().zip(hi_s.bytes()).position(|(a, b)| a != b).unwrap_or(lo_s.len());
    match lo_s.find('.') {
        Some(period) if first_diff > period && lo_s.len() == hi_s.len() => format!("{:.*}", first_diff.saturating_sub(period), value),
        _ => format!("{value}"),
    }
}

#[cfg(test)]
#[path = "fea_variable_tests.rs"]
mod tests;
