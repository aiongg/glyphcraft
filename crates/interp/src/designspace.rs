//! The designspace of a font or of one variable font setting (M9.2).
//!
//! Rows: `axes.definition`, `axes.tagRules`, `axes.coordinatesAreFreeNumbers`,
//! `axes.linearSpread`, `axes.internalVersusExternal`, `axes.unusedAxesDropped`,
//! `masters.mustCoverDesignspace`, `masters.minimalSetup`, `masters.cornerAndIntermediateSetups`,
//! `variable.originMaster`, `variable.originIsFallback`, `variable.originNeedsMinimalSetup`,
//! `axisLocation.*`, `axisMappings.*`, `virtualMaster.*`, `variableFontSetting.disableMasters`,
//! `variableFontSetting.defaultWhenNone`, `instances.extrapolatedExcludedFromVariable`,
//! `font.axes`, `master.axesValues`, `instance.axesValues`, `instance.type`.
//!
//! Contract (`docs/plans/M9.md` § 3 › Design decisions):
//! - Coordinates are **internal** (design) everywhere in the model and in commands. External
//!   (user) coordinates appear only at the table boundary (`fvar`, `avar`, `STAT`, feature
//!   variations) and when a command asks for them. Normalized coordinates (−1…1, 0 at the
//!   origin) are what the variation model works in.
//! - The map from external to internal coordinates is the font's Axis Mappings parameter, else
//!   the masters' Axis Location parameters, else identity (`glyphcraft_model::axes::mapping`
//!   derives it as the oracles do); with both present the oracles' precedence applies. A
//!   variable font setting's own Axis Mappings replaces the font's for that setting. A map that
//!   neither rises nor falls throughout is ignored with a warning ([`Designspace::warnings`]), and
//!   no variable font is written with it ([`Designspace::axis_faults`]);
//!   one that falls throughout is used, with a warning: beyond its ends internal values rise
//!   again with the external ones, as in fontTools (`glyphcraft_model::axes::piecewise_linear_map`).
//! - The origin is the first master unless the Variable Font Origin parameter (or its older name)
//!   names another (`docs/plans/M9.md` § 7 question 3, decided: the handbook's rule). The
//!   difference from the oracles is recorded in `docs/spec/40-compile.md` § 4a.
//! - [`Designspace::for_setting`] applies a variable font setting: its Disable Masters list
//!   removes masters, and when it removes any, every axis ends at the outermost master or virtual
//!   master that is left, whatever its Axis Mappings or a stated range say; the map between them, the
//!   default and an end where a master still stands keep their values. An axis on which every
//!   remaining master and virtual master sits at the same value is dropped.
//! - Axis ranges cover the masters and the virtual masters; with every master in the font, an explicit
//!   Axis Mappings parameter (or a range the source states) widens them to its ends, as the oracles do. Instances outside
//!   the ranges are [`Placement::Outside`] (extrapolated: allowed for static instances, left out
//!   of variable fonts).
//! - Normalization follows the oracles: internal values are normalized against the internal
//!   values at the external minimum, default and maximum, and the sign follows the external axis
//!   even where internal values fall as external ones rise.
//! - Building a designspace checks every count against [`crate::error`]'s limits and refuses
//!   coordinates that are not finite. Pure; no I/O.
//!
//! The axis ranges and normalization follow fontc's `glyphs2fontir/src/toir.rs` (`to_ir_axis`)
//! and fontdrasil's `CoordConverter` (`fontdrasil/src/coords.rs`), Apache-2.0.

use std::sync::Arc;

use glyphcraft_geom::variation::normalize_value;
use glyphcraft_model::axes::{self, Mapping};
use glyphcraft_model::{AxisRange, Font, Master, PerAxis};

use crate::params::{self, ORIGIN, ORIGIN_BY_NAME};
use crate::problems::number;
use crate::{InterpError, MAX_AXES, MAX_COORDINATE, MAX_INSTANCES, MAX_MAPPING_POINTS, MAX_SOURCES};

/// Two coordinates closer than this (relative to their size) are the same.
const SAME: f64 = 1e-9;

/// A location in internal (design) coordinates: one value per axis of the designspace, in its
/// axis order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Location(pub Vec<f64>);

/// A location in external (user) coordinates, one value per axis.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserLocation(pub Vec<f64>);

/// A location in normalized coordinates: −1 at an axis minimum, 0 at the origin, 1 at the
/// maximum; beyond ±1 for an extrapolated location.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NormLocation(pub Vec<f64>);

/// The coordinate space a value is given in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Internal,
    External,
}

/// One axis of a designspace.
#[derive(Clone, Debug, PartialEq)]
pub struct AxisInfo {
    /// The four-character OpenType tag.
    pub tag: String,
    pub name: String,
    pub hidden: bool,
    /// The internal coordinates at the external minimum, at the origin and at the external
    /// maximum. `minimum` is greater than `maximum` on an axis whose internal values fall as its
    /// external values rise.
    pub internal: AxisRange,
    /// Minimum, origin and maximum in external coordinates.
    pub external: AxisRange,
    /// External to internal map of the axis (identity when the font sets none).
    pub map: Mapping,
    /// The axis's index in `Font::axes` (differs from its index here when a setting dropped an
    /// axis).
    pub font_axis: usize,
}

impl AxisInfo {
    /// The lowest and the highest internal value of the axis. On an axis whose internal values
    /// fall as its external ones rise, `internal.minimum` is the highest.
    pub fn internal_span(&self) -> (f64, f64) {
        (self.internal.minimum.min(self.internal.maximum), self.internal.minimum.max(self.internal.maximum))
    }

    /// What [`Designspace::warnings`] says when the axis's map falls; `None` when it rises or is
    /// flat.
    pub(crate) fn falling_map_warning(&self) -> Option<String> {
        let (first, last) = (self.map.pairs().first()?, self.map.pairs().last()?);
        (last.1 < first.1).then(|| {
            format!(
                "the mapping of axis {} falls from {} to {} as the external value rises from {} to {}; beyond those ends the internal value rises with the external one",
                self.name, first.1, last.1, first.0, last.0
            )
        })
    }

    /// +1 when internal values rise with external ones, −1 when they fall.
    pub(crate) fn sign(&self) -> f64 {
        if self.internal.minimum > self.internal.maximum { -1.0 } else { 1.0 }
    }

    /// The internal range turned to rise with the external one: (minimum, default, maximum).
    fn oriented(&self) -> (f64, f64, f64) {
        let s = self.sign();
        (s * self.internal.minimum, s * self.internal.default, s * self.internal.maximum)
    }

    /// The external value of `v` (internal): the default where the origin stands, else the map read backwards. A value of the
    /// axis has an external value of the axis, also where the map gives several and reads back another.
    pub fn to_external(&self, v: f64) -> f64 {
        if same(v, self.internal.default) {
            return self.external.default;
        }
        let user = self.map.to_user(v);
        if self.contains(v) { user.max(self.external.minimum).min(self.external.maximum) } else { user }
    }

    /// `v` (internal) normalized; extrapolated beyond the range.
    fn normalize(&self, v: f64, extrapolate: bool) -> Option<f64> {
        let (lo, def, hi) = self.oriented();
        normalize_value(self.sign() * v, lo, def, hi, extrapolate)
    }

    /// Whether `v` (internal) is within the range, both ends included.
    pub(crate) fn contains(&self, v: f64) -> bool {
        let (lo, _, hi) = self.oriented();
        let v = self.sign() * v;
        let slack = SAME * (1.0 + v.abs());
        v.is_finite() && (lo - slack..=hi + slack).contains(&v)
    }

    /// Whether the axis goes on past `last`, the outermost place of a drawing on one side of the origin, to its end `end` there
    /// (both [`AxisInfo::oriented`]). A place this close to the end is at the end in the font.
    fn goes_on(&self, last: f64, end: f64) -> bool {
        let (lo, origin, hi) = self.oriented();
        let side = if same(last, origin) { hi - lo } else { (end - origin).abs() };
        (end - last).abs() * F2DOT14_ONE > 0.5 * side
    }
}

/// A master of the designspace.
#[derive(Clone, Debug, PartialEq)]
pub struct MasterInfo {
    pub id: String,
    pub name: String,
    /// What a message calls it ([`Font::master_label`]).
    pub label: String,
    /// Its index in `Font::masters`.
    pub index: usize,
    pub location: Location,
}

/// A virtual master: a location the interpolation treats as a master that has no layers of its
/// own, so intermediate layers on an axis with a single master have something to interpolate
/// from (`virtualMaster.*`).
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualMasterInfo {
    pub name: String,
    pub location: Location,
}

/// Where a location lies relative to the axis ranges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// On or within every axis range.
    Inside,
    /// Beyond the range of at least one axis: an extrapolated location.
    Outside,
}

/// The axes, masters and origin a font interpolates with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Designspace {
    pub(crate) axes: Vec<AxisInfo>,
    pub(crate) masters: Vec<MasterInfo>,
    pub(crate) virtual_masters: Vec<VirtualMasterInfo>,
    /// Index into `masters`.
    pub(crate) origin: Option<usize>,
    setting: Option<usize>,
    /// Axes a variable font's part of the designspace pins: `(font axis, design value)`.
    pub(crate) pinned: Vec<(usize, f64)>,
    /// Font axes whose range that part narrows.
    pub(crate) narrowed: Vec<usize>,
    /// Whether the setting leaves masters out, so that the axes end at those that are left.
    pub(crate) masters_left_out: bool,
    /// The ends the axes have because of that, where the font as a whole goes on: `(font axis, side)`, the side as the sign of
    /// the design values past the end, seen from the origin.
    pub(crate) cut_ends: Vec<(usize, f64)>,
    /// The axes that go with them, on which nothing varies any more: `(font axis, design value)`.
    pub(crate) unused: Vec<(usize, f64)>,
    /// The maps that were ignored for turning back.
    turned_maps: Vec<AxisFault>,
    warnings: Vec<String>,
}

/// The coordinates the model of some drawings is made in, and asked in. They are the normalized ones, except on an axis where
/// those drawings lie on one side of the origin at most: there the longer side measures both. Normalized coordinates measure
/// each side of the origin by its own length, and what a model carries on past the origin, to a side without a drawing, would
/// go too far or not far enough by the ratio of the two.
pub(crate) struct ModelSpace<'d> {
    designspace: &'d Designspace,
    /// For each axis the length that measures both sides, where one does.
    longer: Vec<Option<f64>>,
}

impl ModelSpace<'_> {
    pub(crate) fn at(&self, location: &Location) -> Result<NormLocation, InterpError> {
        let mut out = self.designspace.to_normalized(location)?;
        for (((slot, v), axis), longer) in out.0.iter_mut().zip(&location.0).zip(&self.designspace.axes).zip(&self.longer) {
            if let Some(longer) = longer {
                *slot = (axis.sign() * v - axis.oriented().1) / longer;
            }
        }
        Ok(out)
    }
}

/// What [`AxisFault`] is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisFaultKind {
    /// The axis goes on past its last master, so the drawings go back to the origin's.
    PastMasters,
    /// The map from user to design values neither rises nor falls throughout.
    Mapping,
}

/// An axis that turns back: a variable font with it shows wrong drawings under right names, so none is written.
#[derive(Clone, Debug, PartialEq)]
pub struct AxisFault {
    /// The axis, as an index into `Font::axes`.
    pub axis: usize,
    pub kind: AxisFaultKind,
    /// The user values between which it turns back: from the last good one to the one that is wrong.
    pub from: f64,
    pub to: f64,
    /// What is wrong, with the axis and both values, and what to do; without a full stop.
    pub message: String,
}

impl std::fmt::Display for AxisFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// The faults of `faults` in one text.
pub fn faults_text(faults: &[AxisFault]) -> String {
    faults.iter().map(|f| f.message.as_str()).collect::<Vec<_>>().join("; ")
}

/// A coordinate checked to be finite and within [`MAX_COORDINATE`].
fn usable(v: f64, what: impl FnOnce() -> String) -> Result<f64, InterpError> {
    if v.is_finite() && v.abs() <= MAX_COORDINATE { Ok(v) } else { Err(InterpError::BadNumber { what: what() }) }
}

/// The internal coordinate on font axis `i` of a master or instance location; a location shorter
/// than the axes has the reference's defaults.
fn coordinate(location: &[f64], i: usize, what: impl FnOnce() -> String) -> Result<f64, InterpError> {
    match location.get(i) {
        Some(v) => usable(*v, what),
        None => Ok(axes::design_value(location, i)),
    }
}

/// The OpenType tag of an axis: printable ASCII, not starting with a space; a longer tag
/// exports its first four characters and a shorter one is padded with spaces.
pub fn export_tag(raw: &str) -> Result<String, InterpError> {
    let bad = || InterpError::BadAxisTag(raw.to_string());
    let tag: String = raw.chars().take(4).collect();
    if tag.is_empty() || tag.starts_with(' ') || !tag.chars().all(|c| (' '..='~').contains(&c)) {
        return Err(bad());
    }
    Ok(format!("{tag:<4}"))
}

/// The index in `masters` of the origin: the master the Variable Font Origin parameter names
/// (by id, or by name as older files do), else the master the older Variation Font Origin
/// parameter names, else the first.
fn origin_index(font: &Font, masters: &[&Master]) -> Result<Option<usize>, InterpError> {
    for (param, by_id) in [(ORIGIN, true), (ORIGIN_BY_NAME, false)] {
        let Some(value) = font.info.params.get(param) else { continue };
        let named = value.as_str().ok_or_else(|| InterpError::BadParameter { name: param.to_string(), reason: "it is not a master name".into() })?;
        let by_name = || masters.iter().position(|m| m.name == named);
        let found = if by_id { masters.iter().position(|m| m.id == named).or_else(by_name) } else { by_name() };
        return match found {
            Some(i) => Ok(Some(i)),
            None => Err(InterpError::BadMasterSetup(format!("the {param} parameter names `{named}`, which is not among the masters"))),
        };
    }
    Ok((!masters.is_empty()).then_some(0))
}

/// Whether the internal values of `pairs` (sorted by external value) never fall, or never rise.
fn monotonic(pairs: &[(f64, f64)]) -> bool {
    let rises = pairs.windows(2).all(|w| matches!(w, [a, b] if b.1 >= a.1));
    let falls = pairs.windows(2).all(|w| matches!(w, [a, b] if b.1 <= a.1));
    rises || falls
}

/// The first two points, `(user, design)`, between which a map goes against its own direction, the one from its first
/// point to its last. `None` for a map that rises or falls throughout; a flat part turns nothing back.
fn turning_points(pairs: &[(f64, f64)]) -> Option<((f64, f64), (f64, f64))> {
    if monotonic(pairs) {
        return None;
    }
    let falls = pairs.first().zip(pairs.last()).is_some_and(|(first, last)| last.1 < first.1);
    pairs.windows(2).find_map(|w| match w {
        [a, b] if (falls && b.1 > a.1) || (!falls && b.1 < a.1) => Some((*a, *b)),
        _ => None,
    })
}

impl Designspace {
    /// The designspace of the whole font: every axis, every master, the virtual masters and the
    /// origin. Refuses bad axis tags, duplicate tags, unusable mappings, coordinates that are not
    /// finite and counts beyond the limits.
    pub fn new(font: &Font) -> Result<Designspace, InterpError> {
        let all: Vec<usize> = (0..font.masters.len()).collect();
        build(font, &all, None)
    }

    /// The designspace of the whole font with the master at `origin` (an index into
    /// `Font::masters`) as its origin, whatever the font declares.
    pub(crate) fn with_origin(font: &Font, origin: usize) -> Result<Designspace, InterpError> {
        let all: Vec<usize> = (0..font.masters.len()).collect();
        build(font, &all, Some(origin))
    }

    /// The designspace of the variable font setting at `setting` (an index into
    /// `Font::instances` whose kind is `variable`): the region its `<axis-subsets>` and the
    /// discrete axes give it ([`crate::regions`]), where the masters its Disable Masters parameter
    /// names, by name or id, are removed. When any is, each axis ends at the outermost of the remaining masters and the
    /// virtual masters, and axes on which these all sit at one value are dropped. The setting's Axis Mappings, when it has
    /// one, replaces the font's.
    pub fn for_setting(font: &Font, setting: usize) -> Result<Designspace, InterpError> {
        Self::for_setting_within(font, setting, || crate::regions::setting_limits(font, setting))
    }

    /// [`Designspace::for_setting`], where `limits` gives what the setting takes of each axis.
    pub(crate) fn for_setting_within(
        font: &Font,
        setting: usize,
        limits: impl FnOnce() -> Result<Option<Vec<crate::regions::AxisLimit>>, InterpError>,
    ) -> Result<Designspace, InterpError> {
        let instance = font.instances.get(setting).ok_or(InterpError::UnknownInstance(setting))?;
        if instance.kind.as_deref() != Some("variable") {
            return Err(InterpError::NotAVariableSetting(setting));
        }
        let disabled = params::disabled_masters(instance);
        let mut warnings: Vec<String> = disabled
            .iter()
            .filter(|n| !font.masters.iter().any(|m| params::names_master(n, m)))
            .map(|n| format!("{} names `{n}`, which is not a master", params::DISABLE_MASTERS))
            .collect();
        let (lite, keep) = setting_masters(font, instance, &disabled)?;
        let subset = keep.len() != font.masters.len();
        let mut ds = build(&lite, &keep, None)?;
        ds.setting = Some(setting);
        warnings.append(&mut ds.warnings);
        ds.warnings = warnings;
        if let Some(limits) = limits()? {
            ds.restrict(&lite, &limits)?;
        }
        if subset {
            let gone = ds.left_out(font, &keep);
            ds.end_at_masters(font, &gone);
            ds.drop_unused_axes();
            let bare = ds.ends_without_drawing(font, &gone);
            ds.warnings.extend(bare);
        }
        Ok(ds)
    }

    /// What the locations in feature code can mean where this variable font holds only a part of the design it is made from:
    /// the axes, one per axis of `font` in its order, of up to three designs, the likeliest reading first. They are the masters
    /// the setting keeps, over their whole range; every master, with that design's default; and every master with the default
    /// the font declares. Empty when the variable font has the axes of all three, so that there is one reading.
    ///
    /// `font` is the font this designspace was made from.
    pub fn design_axes(&self, font: &Font) -> Result<Vec<Vec<AxisInfo>>, InterpError> {
        let all: Vec<usize> = (0..font.masters.len()).collect();
        let instance = self.setting.and_then(|i| font.instances.get(i));
        let (kept, keep) = match instance {
            Some(instance) => setting_masters(font, instance, &params::disabled_masters(instance))?,
            None => (font.clone(), all.clone()),
        };
        let mut whole = font.clone();
        if let Some(value) = instance.and_then(|i| i.params.get(params::AXIS_MAPPINGS)) {
            Arc::make_mut(&mut whole.info).params.set(params::AXIS_MAPPINGS, value.clone());
        }
        let mut read = build(&kept, &keep, None)?;
        if keep.len() != font.masters.len() {
            let gone = read.left_out(font, &keep);
            read.end_at_masters(font, &gone);
        }
        let origin = read.origin().map(|m| m.index);
        let mut out = vec![stated_axes(&kept, read)];
        for origin in [origin, None] {
            // A design that cannot be had is no reading; the variable font itself could be made.
            if let Ok(design) = build(&whole, &all, origin) {
                let axes = stated_axes(&whole, design);
                if !out.iter().any(|known| same_axes(known, &axes)) {
                    out.push(axes);
                }
            }
        }
        let whole_font = out.len() == 1 && out.first().is_some_and(|axes| same_axes(axes, &self.axes));
        Ok(if whole_font { Vec::new() } else { out })
    }

    /// The design values on axis `k` of the masters and the virtual masters.
    fn source_values(&self, k: usize) -> impl Iterator<Item = f64> + '_ {
        let sources = self.masters.iter().map(|m| &m.location).chain(self.virtual_masters.iter().map(|v| &v.location));
        sources.filter_map(move |l| l.0.get(k).copied())
    }

    /// Ends each axis at the outermost master or virtual master, for a variable font that leaves masters out. An end stands at
    /// the user value the axis has for that source: the outermost, where its map gives several, and the default for the
    /// origin. The default stays, and so does an end where a source stands. `gone` are the masters left out.
    fn end_at_masters(&mut self, font: &Font, gone: &[&Master]) {
        self.masters_left_out = true;
        for k in 0..self.axes.len() {
            let values: Vec<f64> = self.source_values(k).collect();
            let Some(a) = self.axes.get_mut(k) else { continue };
            let (sign, (lo, origin, hi)) = (a.sign(), a.oriented());
            let low = values.iter().map(|v| sign * v).fold(origin, f64::min);
            let high = values.iter().map(|v| sign * v).fold(origin, f64::max);
            let (cut_low, cut_high) = (low > lo && a.goes_on(low, lo), high < hi && a.goes_on(high, hi));
            let e = a.external;
            if cut_low {
                let end = end_at_origin(low, origin);
                a.internal.minimum = sign * end;
                a.external.minimum = if end == origin { e.default } else { a.map.user_ends(sign * end).0.max(e.minimum).min(e.default) };
            }
            if cut_high {
                let end = end_at_origin(high, origin);
                a.internal.maximum = sign * end;
                a.external.maximum = if end == origin { e.default } else { a.map.user_ends(sign * end).1.min(e.maximum).max(e.default) };
            }
            let ends = [(-1.0, if cut_low { low } else { lo }, cut_low), (1.0, if cut_high { high } else { hi }, cut_high)];
            for (side, end, moved) in ends {
                let past = |m: &&Master| {
                    let v = sign * m.location.design(&font.axes, a.font_axis);
                    side * (v - end) > 0.0 && !same(v, end)
                };
                if moved || gone.iter().any(past) {
                    self.cut_ends.push((a.font_axis, side * sign));
                }
            }
        }
    }

    /// The masters of this part of the design that are not among `keep`, the indices of those that are left.
    fn left_out<'a>(&self, font: &'a Font, keep: &[usize]) -> Vec<&'a Master> {
        let here = |m: &Master| self.admits(|i| Some(m.location.design(&font.axes, i)));
        let gone = font.masters.iter().enumerate().filter(|(i, m)| !keep.contains(i) && here(m));
        gone.map(|(_, m)| m).collect()
    }

    /// What cannot end at the masters that are left, with `gone` the masters left out: another source holds an axis open past
    /// them, and letters without a layer of their own have no drawing to go on to there. That is so where only a virtual master
    /// stands past the last master, and where past the last one that differs from the origin on the axis alone the others
    /// differ on another axis too. One warning for each such end that a master left out reached past, with the instances there.
    fn ends_without_drawing(&self, font: &Font, gone: &[&Master]) -> Vec<String> {
        let Some(origin) = self.origin() else { return Vec::new() };
        let mut out = Vec::new();
        for (k, a) in self.axes.iter().enumerate() {
            let (lo, from, hi) = a.oriented();
            let at = |v: f64| a.sign() * v;
            // Whether a place stands at the origin's value on every other axis, those that went included.
            let alone = |l: &PerAxis<f64>| {
                let others = self.axes.iter().zip(&origin.location.0).enumerate().filter(|(j, _)| *j != k).map(|(_, (b, o))| (b.font_axis, *o));
                others.chain(self.unused.iter().copied()).all(|(i, o)| same(l.design(&font.axes, i), o))
            };
            let alone_here = |l: &Location| l.0.iter().zip(&origin.location.0).enumerate().all(|(j, (v, o))| j == k || same(*v, *o));
            for (side, end, user) in [(-1.0, lo, a.external.minimum), (1.0, hi, a.external.maximum)] {
                let farther = |x: f64, y: f64| if side * (y - x) > 0.0 { y } else { x };
                for only_alone in [false, true] {
                    let masters = self.masters.iter().filter(|m| !only_alone || alone_here(&m.location));
                    let last = masters.filter_map(|m| m.location.0.get(k)).map(|v| at(*v)).fold(from, farther);
                    if side * (end - last) <= 0.0 || !a.goes_on(last, end) {
                        continue;
                    }
                    let past = |l: &PerAxis<f64>| {
                        let v = at(l.design(&font.axes, a.font_axis));
                        side * (v - last) > 0.0 && !same(v, last) && (!only_alone || alone(l))
                    };
                    let names: Vec<&str> = gone.iter().filter(|m| past(&m.location)).map(|m| font.master_label(m)).collect();
                    if names.is_empty() {
                        continue;
                    }
                    let instances = self.named_instances(font).into_iter().filter_map(|i| font.instances.get(i));
                    let instances: Vec<&str> = instances.filter(|inst| past(&inst.location)).map(|inst| inst.name.as_str()).collect();
                    let shown = if instances.is_empty() { String::new() } else { format!(", also in the instances {}", listed(&instances)) };
                    let (gone, axis, last) = (listed(&names), &a.name, number(a.to_external(at(last))));
                    out.push(if only_alone {
                        format!(
                            "without the master {gone}, letters without a layer of their own go back to the drawing of the origin `{}` past {last} on the {axis} axis alone{shown}: the sources there differ from it on another axis too, or are Virtual Masters; keep the master, or leave no source past {last}",
                            origin.label
                        )
                    } else {
                        format!(
                            "without the master {gone}, the {axis} axis still goes on to {}, where a Virtual Master stands: past {last}, letters without a layer of their own there have no drawing to go on to{shown}; move the Virtual Master, or keep the master",
                            number(user)
                        )
                    });
                    break;
                }
            }
        }
        out
    }

    /// Removes the axes on which every master and virtual master sits at the origin's value.
    fn drop_unused_axes(&mut self) {
        let Some(origin) = self.origin().map(|m| m.location.0.clone()) else { return };
        let used: Vec<bool> = (0..self.axes.len())
            .map(|k| {
                let Some(&o) = origin.get(k) else { return true };
                self.source_values(k).any(|v| !same(v, o))
            })
            .collect();
        let gone = self.axes.iter().zip(&origin).zip(&used).filter(|(_, used)| !**used);
        self.unused = gone.map(|((a, o), _)| (a.font_axis, *o)).collect();
        self.retain_axes(&used);
    }

    /// Keeps the axes whose flag is set, in the axis list and in every source's location.
    pub(crate) fn retain_axes(&mut self, used: &[bool]) {
        let keep = |values: &mut Vec<f64>| {
            let mut flags = used.iter();
            values.retain(|_| flags.next().copied().unwrap_or(true));
        };
        for m in &mut self.masters {
            keep(&mut m.location.0);
        }
        for v in &mut self.virtual_masters {
            keep(&mut v.location.0);
        }
        let mut flags = used.iter();
        self.axes.retain(|_| flags.next().copied().unwrap_or(true));
    }

    /// The axes, in the font's axis order (less any a setting dropped).
    pub fn axes(&self) -> &[AxisInfo] {
        &self.axes
    }

    /// The axis with tag `tag` and its index here.
    pub fn axis(&self, tag: &str) -> Option<(usize, &AxisInfo)> {
        self.axes.iter().enumerate().find(|(_, a)| a.tag == tag)
    }

    /// The masters, in the font's order (less any a setting disabled).
    pub fn masters(&self) -> &[MasterInfo] {
        &self.masters
    }

    /// The master with id `id`.
    pub fn master(&self, id: &str) -> Option<&MasterInfo> {
        self.masters.iter().find(|m| m.id == id)
    }

    pub fn virtual_masters(&self) -> &[VirtualMasterInfo] {
        &self.virtual_masters
    }

    /// The origin master: the default of every axis, whose outlines a variable font stores.
    /// `None` only for a font without masters.
    pub fn origin(&self) -> Option<&MasterInfo> {
        self.origin.and_then(|i| self.masters.get(i))
    }

    /// The variable font setting this designspace was built for; `None` for the whole font.
    pub fn setting(&self) -> Option<usize> {
        self.setting
    }

    /// What building the designspace ignored: a mapping that neither rises nor falls, a virtual
    /// master that cannot be read, a disabled master name that is not a master; and each mapping
    /// that falls throughout, which is used. For the export report.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The internal location of the instance at `instance` in `Font::instances`, its
    /// coordinates matched to this designspace's axes.
    pub fn instance_location(&self, font: &Font, instance: usize) -> Result<Location, InterpError> {
        let inst = font.instances.get(instance).ok_or(InterpError::UnknownInstance(instance))?;
        let values = self
            .axes
            .iter()
            .map(|a| {
                coordinate(&inst.location.in_order(&font.axes), a.font_axis, || format!("the {} coordinate of instance `{}`", a.name, inst.name))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Location(values))
    }

    /// The internal location of the design coordinates `design` (parallel to `Font::axes`, as an
    /// instance's), matched to this designspace's axes; an axis `design` does not reach takes
    /// the origin's value.
    pub fn location_from_design(&self, design: &[f64]) -> Result<Location, InterpError> {
        let values = self
            .axes
            .iter()
            .map(|a| coordinate(design, a.font_axis, || format!("the {} coordinate of the location", a.name)))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Location(values))
    }

    /// The static instances a variable font names (`instances.extrapolatedExcludedFromVariable`):
    /// the exported ones inside the axis ranges, as indices into `Font::instances`.
    pub fn named_instances(&self, font: &Font) -> Vec<usize> {
        (0..font.instances.len().min(crate::MAX_INSTANCES))
            .filter(|&i| font.instances.get(i).is_some_and(glyphcraft_model::Instance::is_named_in_variable_fonts))
            .filter(|&i| font.instances.get(i).is_some_and(|inst| self.admits_location(&inst.location.in_order(&font.axes))))
            .filter(|&i| self.instance_location(font, i).is_ok_and(|l| self.classify(&l) == Placement::Inside))
            .collect()
    }

    /// Checks that a location has one usable value per axis.
    fn check_location(&self, values: &[f64]) -> Result<(), InterpError> {
        if values.len() != self.axes.len() {
            return Err(InterpError::BadNumber { what: format!("a location (values: {}, axes: {})", values.len(), self.axes.len()) });
        }
        for (v, a) in values.iter().zip(&self.axes) {
            usable(*v, || format!("the {} coordinate {v}", a.name))?;
        }
        Ok(())
    }

    /// `location` normalized for the variation model. Values beyond an axis range extrapolate.
    /// Refuses a location of the wrong length or with a value that is not finite.
    pub fn to_normalized(&self, location: &Location) -> Result<NormLocation, InterpError> {
        self.check_location(&location.0)?;
        let values = location
            .0
            .iter()
            .zip(&self.axes)
            .map(|(v, a)| a.normalize(*v, true).ok_or_else(|| InterpError::BadNumber { what: format!("the range of axis {}", a.name) }))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(NormLocation(values))
    }

    /// `location` in external coordinates ([`AxisInfo::to_external`]).
    pub fn to_external(&self, location: &Location) -> Result<UserLocation, InterpError> {
        self.check_location(&location.0)?;
        Ok(UserLocation(location.0.iter().zip(&self.axes).map(|(v, a)| a.to_external(*v)).collect()))
    }

    /// The coordinates for a model of drawings at `sources`; see [`ModelSpace`].
    pub(crate) fn model_space<'l>(&self, sources: impl Iterator<Item = &'l Location>) -> ModelSpace<'_> {
        let mut sides = vec![(false, false); self.axes.len()];
        for location in sources {
            for ((side, v), axis) in sides.iter_mut().zip(&location.0).zip(&self.axes) {
                let (v, (_, origin, _)) = (axis.sign() * v, axis.oriented());
                if !same(v, origin) {
                    side.0 |= v < origin;
                    side.1 |= v > origin;
                }
            }
        }
        let longer = |((below, above), axis): ((bool, bool), &AxisInfo)| {
            let (lo, origin, hi) = axis.oriented();
            let longer = (origin - lo).max(hi - origin);
            (longer > 0.0 && !(below && above)).then_some(longer)
        };
        let longer = sides.into_iter().zip(&self.axes).map(longer).collect();
        ModelSpace { designspace: self, longer }
    }

    /// `location` in internal coordinates, through each axis's map.
    pub fn to_internal(&self, location: &UserLocation) -> Result<Location, InterpError> {
        self.check_location(&location.0)?;
        Ok(Location(location.0.iter().zip(&self.axes).map(|(v, a)| a.map.to_design(*v)).collect()))
    }

    /// Whether `location` is within every axis range (both ends included). A location of the
    /// wrong length or with a value that is not finite is outside.
    pub fn classify(&self, location: &Location) -> Placement {
        let inside = location.0.len() == self.axes.len() && location.0.iter().zip(&self.axes).all(|(v, a)| a.contains(*v));
        if inside { Placement::Inside } else { Placement::Outside }
    }

    /// The `avar` segment map of the axis at `axis`: `(external, internal)` pairs in normalized
    /// coordinates, sorted, with −1, 0 and 1 present. `None` for an unknown axis and for a map
    /// that is the identity once normalized (no `avar` entry needed).
    ///
    /// Map points outside the external range are left out. An end of the range without a point
    /// of its own gets the map's value there, read through the map (which extrapolates past its
    /// own ends), so an axis range wider than the map keeps the map's slope at its ends.
    pub fn avar_map(&self, axis: usize) -> Option<Vec<(f64, f64)>> {
        let a = self.axes.get(axis)?;
        let ext = a.external;
        let mut points: Vec<(f64, f64)> = Vec::new();
        for &(user, design) in a.map.pairs() {
            if user < ext.minimum || user > ext.maximum {
                continue;
            }
            let key = normalize_value(user, ext.minimum, ext.default, ext.maximum, false)?;
            let value = a.normalize(design, false)?;
            match points.iter_mut().find(|p| p.0 == key) {
                Some(p) => p.1 = value,
                None => points.push((key, value)),
            }
        }
        for (end, user) in [(-1.0, ext.minimum), (0.0, ext.default), (1.0, ext.maximum)] {
            if !points.iter().any(|p| p.0 == end) {
                // A range that stops at the default on one side keeps that end's identity point.
                let value = if end == 0.0 || user == ext.default { end } else { a.normalize(a.map.to_design(user), false)? };
                points.push((end, value));
            }
        }
        points.sort_by(|p, q| p.0.total_cmp(&q.0));
        if points.iter().all(|(k, v)| (k - v).abs() <= SAME) { None } else { Some(points) }
    }

    /// What a variable font cannot show from its origin (`masters.minimalSetup`,
    /// `variable.originNeedsMinimalSetup`), as a warning: on some side of the origin masters differ
    /// from it on an axis, but none on that axis alone, so nothing changes along the axis until
    /// another one moves too. The font can be built all the same, as fontc and fontmake build it. A
    /// side with no master at all is no gap, wherever the range or the map of the axis ends: the
    /// axis just changes nothing there.
    pub fn origin_gap(&self) -> Option<String> {
        let origin = self.origin()?;
        let (axis, label) = self.unreached_from(&origin.location.0)?;
        Some(format!(
            "nothing changes on the {axis} axis alone {label} the origin `{}`: every master there differs from it on another axis too; add a master that differs on {axis} alone, or choose another origin",
            origin.label
        ))
    }

    /// Where an axis goes on past its last master, as `(font axis, warning)`: from that master on
    /// the drawing goes back, and at the end of the axis it is the one at the origin's value again,
    /// as in fontc's and fontmake's fonts. `font` is the font the designspace was built from.
    pub fn past_masters(&self, font: &Font) -> Vec<(usize, String)> {
        self.goes_past(font).into_iter().map(|fault| (fault.axis, fault.message)).collect()
    }

    /// The axes that turn back in the variable font of this designspace, each once, with the reason: a map that does not
    /// keep one direction, else a range that goes on past the last master. The compiler writes no font while there is one.
    /// `font` is the font the designspace was built from.
    pub fn axis_faults(&self, font: &Font) -> Vec<AxisFault> {
        // A map says nothing on an axis the font does not vary on.
        let varies = |i: usize| self.axes.iter().any(|a| a.font_axis == i && a.external.minimum < a.external.maximum);
        let mut out: Vec<AxisFault> = self.turned_maps.iter().filter(|f| varies(f.axis)).cloned().collect();
        for fault in self.goes_past(font) {
            if !out.iter().any(|f| f.axis == fault.axis) {
                out.push(fault);
            }
        }
        out
    }

    /// The ranges that go on past the last master. The region of an outermost master reaches to the normalized end of the
    /// axis (−1 or 1), where its deltas are 0; `avar` always rises and has no part in it. A side of the origin without a
    /// master changes nothing and is left out, and so is a map that is flat from the last master on. Virtual masters draw
    /// nothing, so none counts as the last.
    fn goes_past(&self, font: &Font) -> Vec<AxisFault> {
        let Some(origin) = self.origin() else { return Vec::new() };
        let mut out = Vec::new();
        for (k, a) in self.axes.iter().enumerate() {
            let Some(&from) = origin.location.0.get(k) else { continue };
            let sides = [(-1.0, a.internal.minimum, a.external.minimum), (1.0, a.internal.maximum, a.external.maximum)];
            for (side, internal_end, end) in sides {
                let direction = side * a.sign();
                let farther = |x: f64, y: f64| if direction * (y - x) > 0.0 { y } else { x };
                let last = self.masters.iter().filter_map(|m| m.location.0.get(k).copied()).fold(from, farther);
                if same(last, from) || same(last, internal_end) || direction * (internal_end - last) <= 0.0 {
                    continue;
                }
                // A master this close to the end is at the end in the font.
                if a.normalize(last, false).is_some_and(|n| (n.abs() * F2DOT14_ONE).round() >= F2DOT14_ONE) {
                    continue;
                }
                // Where several external values give the master's, the drawing goes back from the outermost.
                let outer = |x: f64, y: f64| if side * (y - x) > 0.0 { y } else { x };
                let stands = a.map.pairs().iter().filter(|(_, d)| same(*d, last)).map(|(u, _)| *u).fold(a.map.to_user(last), outer);
                if side * (end - stands) <= 0.0 || same(end, stands) {
                    continue;
                }
                let (from, to) = (stands, end);
                let (stands, end) = (number(stands), number(end));
                let message = format!(
                    "the last master on the {axis} axis stands at {stands}, but the axis goes on to {end}: past {stands}, letters without a layer there gradually go back, and at {end} they look as they do at {start}, where the origin `{name}` stands; end the axis at {stands} {place}, or add a master at {end}",
                    axis = a.name,
                    start = number(a.external.default),
                    name = origin.label,
                    place = self.range_place(font, a.font_axis),
                );
                out.push(AxisFault { axis: a.font_axis, kind: AxisFaultKind::PastMasters, from, to, message });
            }
        }
        out
    }

    /// Where the person changes the range of font axis `i` where it reaches past the masters.
    fn range_place(&self, font: &Font, i: usize) -> &'static str {
        let Some(axis) = font.axes.get(i) else { return "in the font's Axis Mappings" };
        let own = self.setting.and_then(|s| font.instances.get(s)).and_then(|s| s.params.get(params::AXIS_MAPPINGS));
        // Where masters are left out nothing but a source holds an end.
        if self.masters_left_out {
            return VIRTUAL_MASTER_PLACE;
        }
        if self.narrowed.contains(&i) || axis.range.is_some() {
            return "in the designspace file, which states its range";
        }
        match own.and_then(glyphcraft_model::plist::Value::as_dict) {
            Some(maps) if maps.get(&axis.tag).is_some() => "in the Axis Mappings of the variable font setting",
            None if axes::mapping_parameter(font, &axis.tag).is_some_and(|p| !p.is_empty()) => "in the font's Axis Mappings",
            _ => VIRTUAL_MASTER_PLACE,
        }
    }

    /// This designspace with `sources`, given by master and place, as its masters: the axes span them, and the model
    /// starts from the first that reaches the others along each axis, else from the first.
    pub(crate) fn spanned_by<'s>(mut self, sources: impl Iterator<Item = (&'s str, &'s Location)>) -> Designspace {
        let master = |(index, (id, at)): (usize, (&str, &Location))| MasterInfo {
            id: id.into(),
            name: id.into(),
            label: id.into(),
            index,
            location: at.clone(),
        };
        self.masters = sources.enumerate().map(master).collect();
        self.virtual_masters.clear();
        for (k, axis) in self.axes.iter_mut().enumerate() {
            let values = || self.masters.iter().filter_map(|m| m.location.0.get(k).copied());
            let (low, high) = (values().fold(f64::INFINITY, f64::min), values().fold(f64::NEG_INFINITY, f64::max));
            if low <= high {
                let falls = axis.internal.minimum > axis.internal.maximum;
                let (minimum, maximum) = if falls { (high, low) } else { (low, high) };
                axis.internal = AxisRange { minimum, default: minimum, maximum };
            }
        }
        let start = self.masters.iter().position(|m| self.unreached_from(&m.location.0).is_none()).unwrap_or(0);
        if let Some(at) = self.masters.get(start).map(|m| m.location.0.clone()) {
            self.axes.iter_mut().zip(at).for_each(|(axis, v)| axis.internal.default = v);
            self.origin = Some(start);
        }
        self
    }

    /// The first axis, and the side of `o` on it ("below", "above"), where masters or virtual
    /// masters lie but none that differs from `o` on that axis alone.
    pub(crate) fn unreached_from(&self, o: &[f64]) -> Option<(&str, &'static str)> {
        let sources: Vec<&Location> = self.masters.iter().map(|m| &m.location).chain(self.virtual_masters.iter().map(|v| &v.location)).collect();
        for (k, a) in self.axes.iter().enumerate() {
            let Some(&ok) = o.get(k) else { continue };
            for (side, label) in [(-1.0, "below"), (1.0, "above")] {
                let (mut beyond, mut alone) = (false, false);
                for l in &sources {
                    let here = l.0.get(k).copied().unwrap_or(ok);
                    if same(here, ok) || a.sign() * (here - ok) * side <= 0.0 {
                        continue;
                    }
                    beyond = true;
                    alone |= l.0.iter().zip(o).enumerate().all(|(j, (v, w))| j == k || same(*v, *w));
                }
                if beyond && !alone {
                    return Some((&a.name, label));
                }
            }
        }
        None
    }
}

/// What moves the end of an axis that a virtual master holds ([`Designspace::range_place`]).
const VIRTUAL_MASTER_PLACE: &str = "by moving the Virtual Master that reaches past it";

/// Most names a message lists.
const MAX_LISTED: usize = 10;

/// `names` for a message.
fn listed(names: &[&str]) -> String {
    let shown = names.iter().take(MAX_LISTED).map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(MAX_LISTED) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// 1 in the 2.14 fixed numbers a font's regions are written in.
const F2DOT14_ONE: f64 = 16_384.0;

pub(crate) fn same(a: f64, b: f64) -> bool {
    (a - b).abs() <= SAME * (1.0 + a.abs().max(b.abs()))
}

/// `font` with only the masters a variable font setting keeps, and with its Axis Mappings; and the kept masters' indices.
fn setting_masters(font: &Font, setting: &glyphcraft_model::Instance, disabled: &[String]) -> Result<(Font, Vec<usize>), InterpError> {
    let is_disabled = |m: &Master| disabled.iter().any(|n| params::names_master(n, m));
    let keep: Vec<usize> = font.masters.iter().enumerate().filter(|(_, m)| !is_disabled(m)).map(|(i, _)| i).collect();
    if keep.is_empty() && !font.masters.is_empty() {
        return Err(InterpError::BadMasterSetup(format!("{} leaves no master", params::DISABLE_MASTERS)));
    }
    let mut lite = font.clone();
    if keep.len() != font.masters.len() {
        lite.masters = Arc::new(keep.iter().filter_map(|&i| font.masters.get(i).cloned()).collect());
        if let (Some(origin), None) = (axes::named_origin(font), axes::named_origin(&lite)) {
            return Err(InterpError::BadMasterSetup(format!(
                "{} leaves out the master `{}`, which the font names as its origin; keep it, or choose another origin",
                params::DISABLE_MASTERS,
                font.master_label(origin)
            )));
        }
    }
    if let Some(value) = setting.params.get(params::AXIS_MAPPINGS) {
        Arc::make_mut(&mut lite.info).params.set(params::AXIS_MAPPINGS, value.clone());
    }
    Ok((lite, keep))
}

/// The axes of `design`, made from `font`. One on which every master stands at one value has no extent there and no map; code
/// can still name its user values, so it gets the map and the range the font states for it.
fn stated_axes(font: &Font, design: Designspace) -> Vec<AxisInfo> {
    let mut axes = design.axes;
    for a in axes.iter_mut().filter(|a| a.internal.minimum == a.internal.maximum) {
        let origin = a.internal.default;
        let mut map = axes::mapping(font, a.font_axis);
        let usable = |(u, d): &(f64, f64)| [*u, *d].iter().all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE);
        if map.pairs().len() > MAX_MAPPING_POINTS || !monotonic(map.pairs()) || !map.pairs().iter().all(usable) {
            continue;
        }
        let user = map.to_user(origin);
        let stated = axes::range(font, a.font_axis);
        let ends = [map.minimum(), map.maximum(), stated.minimum, stated.maximum, user];
        let ends = ends.iter().copied().filter(|v| v.is_finite() && v.abs() <= MAX_COORDINATE);
        let (lowest, highest) = ends.fold((user, user), |(lo, hi), v| (lo.min(v), hi.max(v)));
        map.default = user;
        a.internal = AxisRange { minimum: map.to_design(lowest), default: origin, maximum: map.to_design(highest) };
        a.external = AxisRange { minimum: lowest, default: user, maximum: highest };
        a.map = map;
    }
    axes
}

/// Whether two lists hold the same axes, with the same ranges and maps.
fn same_axes(a: &[AxisInfo], b: &[AxisInfo]) -> bool {
    // A map that changes nothing can list any places.
    let same_map = |a: &AxisInfo, b: &AxisInfo| (a.map.is_identity() && b.map.is_identity()) || a.map.pairs() == b.map.pairs();
    let equal = |(a, b): (&AxisInfo, &AxisInfo)| a.font_axis == b.font_axis && a.internal == b.internal && a.external == b.external && same_map(a, b);
    a.len() == b.len() && a.iter().zip(b).all(equal)
}

/// The designspace of `font`, whose masters are the font's masters at `indices` (in order).
/// `origin` (an index into those masters) stands in for the origin the font declares.
fn build(font: &Font, indices: &[usize], origin: Option<usize>) -> Result<Designspace, InterpError> {
    if font.axes.len() > MAX_AXES {
        return Err(InterpError::LimitExceeded { what: "axes", limit: MAX_AXES });
    }
    if font.instances.len() > MAX_INSTANCES {
        return Err(InterpError::LimitExceeded { what: "instances", limit: MAX_INSTANCES });
    }
    let (virtual_entries, mut warnings) = params::usable_virtual_masters(font)?;
    if font.masters.len().saturating_add(virtual_entries.len()) > MAX_SOURCES {
        return Err(InterpError::LimitExceeded { what: "masters and virtual masters", limit: MAX_SOURCES });
    }
    let master_refs: Vec<&Master> = font.masters.iter().collect();
    let origin = match origin {
        Some(i) => Some(i),
        None => origin_index(font, &master_refs)?,
    };

    let mut masters = Vec::with_capacity(master_refs.len());
    for (n, m) in master_refs.iter().enumerate() {
        let values = (0..font.axes.len())
            .map(|i| coordinate(&m.location.in_order(&font.axes), i, || format!("coordinate {} of master `{}`", i + 1, font.master_label(m))))
            .collect::<Result<Vec<_>, _>>()?;
        masters.push(MasterInfo {
            id: m.id.clone(),
            name: m.name.clone(),
            label: font.master_label(m).to_string(),
            index: indices.get(n).copied().unwrap_or(n),
            location: Location(values),
        });
    }
    let origin_location = origin.and_then(|i| masters.get(i)).map(|m| m.location.0.clone());
    let default_at = |i: usize| origin_location.as_ref().and_then(|l| l.get(i).copied()).unwrap_or_else(|| axes::design_value(&[], i));

    let mut virtual_masters = Vec::with_capacity(virtual_entries.len());
    for (n, entry) in virtual_entries.iter().enumerate() {
        let mut values: Vec<f64> = (0..font.axes.len()).map(default_at).collect();
        for (name, v) in &entry.coordinates {
            // Coordinates of axes the font does not have are ignored, as the oracles do.
            if let Some(slot) = font.axes.iter().position(|a| &a.name == name).and_then(|i| values.get_mut(i)) {
                *slot = usable(*v, || format!("the {name} coordinate of virtual master {}", n + 1))?;
            }
        }
        virtual_masters.push(VirtualMasterInfo { name: format!("Virtual Master {}", n + 1), location: Location(values) });
    }

    let mut tags: Vec<String> = Vec::with_capacity(font.axes.len());
    let mut axis_infos = Vec::with_capacity(font.axes.len());
    let mut turned_maps = Vec::new();
    for (i, axis) in font.axes.iter().enumerate() {
        let tag = export_tag(&axis.tag)?;
        if tags.contains(&tag) {
            return Err(InterpError::DuplicateAxisTag(tag));
        }
        tags.push(tag.clone());
        let designs: Vec<f64> =
            masters.iter().map(|m| &m.location).chain(virtual_masters.iter().map(|v| &v.location)).filter_map(|l| l.0.get(i).copied()).collect();
        let info = axis_info(font, i, &tag, default_at(i), &designs, &mut warnings, &mut turned_maps)?;
        warnings.extend(info.falling_map_warning());
        axis_infos.push(info);
    }
    Ok(Designspace {
        axes: axis_infos,
        masters,
        virtual_masters,
        origin,
        setting: None,
        pinned: Vec::new(),
        narrowed: Vec::new(),
        masters_left_out: false,
        cut_ends: Vec::new(),
        unused: Vec::new(),
        turned_maps,
        warnings,
    })
}

/// The axis name the variable font writes (`fvar`, `STAT`): the English label name when the axis
/// has one; else, for an axis of a standard tag named by the lower-case keyword (`weight`,
/// `width`, `italic`, `slant`, `optical size`, `optical`), the standard name (`Weight`, `Width`, `Italic`,
/// `Slant`, `Optical Size`), as fontc and fontmake write it; else the axis's own name.
pub fn exported_axis_name(axis: &glyphcraft_model::Axis) -> String {
    let english = |language: &str| language.eq_ignore_ascii_case("en") || language.eq_ignore_ascii_case("en-US");
    if let Some(label) = axis.label_names.iter().find(|l| english(&l.language) && !l.name.is_empty()) {
        return label.name.clone();
    }
    let standard = match axis.tag.get(..4) {
        Some("wght") => "Weight",
        Some("wdth") => "Width",
        Some("ital") => "Italic",
        Some("slnt") => "Slant",
        Some("opsz") => "Optical Size",
        _ => return axis.name.clone(),
    };
    let keyword = |s: &str| s.to_ascii_lowercase().replace(['_', '-'], " ");
    let named = keyword(&axis.name);
    if named == keyword(standard) || (standard == "Optical Size" && named == "optical") { standard.to_string() } else { axis.name.clone() }
}

/// Axis `i` of `font`: its map, internal and external ranges. `origin` is the origin's internal
/// coordinate and `designs` the coordinates of every master and virtual master. A map that turns back is ignored, with a
/// warning and an entry in `turned_maps`.
fn axis_info(
    font: &Font,
    i: usize,
    tag: &str,
    origin: f64,
    designs: &[f64],
    warnings: &mut Vec<String>,
    turned_maps: &mut Vec<AxisFault>,
) -> Result<AxisInfo, InterpError> {
    let axis = font.axes.get(i).ok_or_else(|| InterpError::UnknownAxis(tag.to_string()))?;
    // The parameter's own size first: reading it into a map costs more than counting it.
    let raw_points = font
        .info
        .params
        .get(params::AXIS_MAPPINGS)
        .and_then(glyphcraft_model::plist::Value::as_dict)
        .and_then(|d| d.get(&axis.tag))
        .and_then(glyphcraft_model::plist::Value::as_dict)
        .map_or(0, |d| d.entries.len());
    if raw_points > MAX_MAPPING_POINTS {
        return Err(InterpError::LimitExceeded { what: "points in an axis mapping", limit: MAX_MAPPING_POINTS });
    }
    let mut map = axes::mapping(font, i);
    if map.pairs().len() > MAX_MAPPING_POINTS {
        return Err(InterpError::LimitExceeded { what: "points in an axis mapping", limit: MAX_MAPPING_POINTS });
    }
    for (u, d) in map.pairs() {
        usable(*u, || format!("the mapping of axis {}", axis.name))?;
        usable(*d, || format!("the mapping of axis {}", axis.name))?;
    }
    if let Some((a, b)) = turning_points(map.pairs()) {
        let name = exported_axis_name(axis);
        let stated = axes::mapping_parameter(font, &axis.tag).is_some_and(|p| !p.is_empty());
        let repair = if stated {
            "make the design values all rise or all fall in its Axis Mappings"
        } else {
            "correct the Axis Location or the class of the master or instance there, or set the font's Axis Mappings"
        };
        let message = format!(
            "the mapping of the {name} axis turns back: {} stands for {}, but {} for {}; {repair}",
            number(a.0),
            number(a.1),
            number(b.0),
            number(b.1)
        );
        turned_maps.push(AxisFault { axis: i, kind: AxisFaultKind::Mapping, from: a.0, to: b.0, message });
        warnings.push(format!("the mapping of axis {} neither rises nor falls throughout; it is ignored", axis.name));
        map = Mapping::new(vec![(origin, origin)], map.default);
    }
    // An explicit mapping, or a range the source states, sets the external range by its ends.
    let explicit_ends = match axis.range {
        Some(r) => Some((r.minimum, r.maximum)),
        None => axes::mapping_parameter(font, &axis.tag).filter(|p| !p.is_empty()).map(|_| (map.minimum(), map.maximum())),
    };
    let (first, last) = (map.pairs().first().map_or(origin, |p| p.1), map.pairs().last().map_or(origin, |p| p.1));
    let sign = if last < first { -1.0 } else { 1.0 };
    let mut oriented: Vec<f64> = designs.iter().map(|d| sign * d).collect();
    oriented.push(sign * origin);
    let lowest = |v: &[f64]| v.iter().copied().fold(f64::INFINITY, f64::min);
    let highest = |v: &[f64]| v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let still = same(lowest(&oriented), highest(&oriented));
    // An end of the table or of the stated range that goes on beyond the origin where no master stands is cut: every style
    // there would look like the default. One that goes on past another master stays, and no font is written (`goes_past`).
    let (low, high) = (designs.iter().copied().fold(origin, f64::min), designs.iter().copied().fold(origin, f64::max));
    let span = match (same(low, origin), same(high, origin)) {
        // No master moves on the axis: a range the source states is there for alternate layers and rules (below).
        (true, true) => (f64::NEG_INFINITY, f64::INFINITY),
        (below, above) => (if below { origin } else { f64::NEG_INFINITY }, if above { origin } else { f64::INFINITY }),
    };
    let explicit_ends = explicit_ends.map(|(umin, umax)| (axes::covered_end(&map, span, umin), axes::covered_end(&map, span, umax)));
    if let Some((umin, umax)) = explicit_ends {
        oriented.push(sign * map.to_design(umin));
        oriented.push(sign * map.to_design(umax));
    }
    let at_origin = |end: f64| end_at_origin(end, sign * origin);
    let (lo, hi) = (at_origin(lowest(&oriented)), at_origin(highest(&oriented)));
    // A range the source states holds although no master moves on the axis: alternate layers, rules
    // and cross-axis mappings may use it, and both oracles write it.
    let stated = axis.values.is_empty() && axis.range.is_some_and(|r| r.minimum < r.maximum);
    let degenerate = lo == hi || (still && !stated);
    let (imin, imax) = (sign * lo, sign * hi);
    if degenerate {
        // Every master at one value, and no range stated: no extent, and user and internal
        // coordinates are the same, as the oracles treat it.
        let range = AxisRange { minimum: origin, default: origin, maximum: origin };
        let map = Mapping::new(vec![(origin, origin)], origin);
        return Ok(AxisInfo {
            tag: tag.to_string(),
            name: exported_axis_name(axis),
            hidden: axis.hidden,
            internal: range,
            external: range,
            map,
            font_axis: i,
        });
    }
    let mut emin = map.to_user(imin);
    let mut emax = map.to_user(imax);
    if let Some((umin, umax)) = explicit_ends {
        // Taken from the mapping itself: reading a many-to-one map backwards loses its ends, or gives another user value
        // than the stated one for the same end.
        emin = if same(map.to_design(umin), imin) { umin } else { emin.min(umin) };
        emax = if same(map.to_design(umax), imax) { umax } else { emax.max(umax) };
    }
    usable(emin, || format!("the external minimum of axis {}", axis.name))?;
    usable(emax, || format!("the external maximum of axis {}", axis.name))?;
    // A setting's own map or origin can leave the stated default leading elsewhere.
    let stated = axis.range.map(|r| r.default).filter(|user| same(map.to_design(*user), origin));
    let edefault = user_default(&map, origin, [(emin, imin), (emax, imax)], stated);
    map.default = edefault;
    Ok(AxisInfo {
        tag: tag.to_string(),
        name: exported_axis_name(axis),
        hidden: axis.hidden,
        internal: AxisRange { minimum: imin, default: origin, maximum: imax },
        external: AxisRange { minimum: emin, default: edefault, maximum: emax },
        map,
        font_axis: i,
    })
}

/// `end`, the design value of an end of an axis or of a part of one, or `origin` where it is [`same`] as that. A map in rounded
/// numbers leads its end only nearly to the master there, and the difference would be a side of the axis with its two ends at one
/// user value.
pub(crate) fn end_at_origin(end: f64, origin: f64) -> f64 {
    if same(end, origin) { origin } else { end }
}

/// The default in user values of an axis, or of a part of one, whose origin stands at the design value `origin` and whose ends
/// are `ends`, as (user, design). Several user values can lead to the origin. Where the origin stands at an end, the default is
/// that end: `avar` maps the end to -1 or 1, so a side where nothing varies would be away from the default for every condition
/// on the axis. Else it is `stated`, a user value that leads to the origin, or without one what the map gives read backwards.
pub(crate) fn user_default(map: &Mapping, origin: f64, ends: [(f64, f64); 2], stated: Option<f64>) -> f64 {
    let at_end = ends.into_iter().find(|&(user, design)| same(design, origin) && same(map.to_design(user), origin));
    let [(lowest, _), (highest, _)] = ends;
    at_end.map_or_else(|| stated.unwrap_or_else(|| map.to_user(origin)).max(lowest).min(highest), |(user, _)| user)
}

/// The indices in `Font::instances` of the variable font settings, in order. A font without any
/// exports one variable font from the whole designspace (`variableFontSetting.defaultWhenNone`).
pub fn variable_settings(font: &Font) -> Vec<usize> {
    font.instances.iter().enumerate().filter(|(_, i)| i.kind.as_deref() == Some("variable")).map(|(n, _)| n).collect()
}

/// The axes that turn back in the variable fonts an export of `font` writes (of its variable font settings, else of the whole
/// designspace, one per value of its discrete axes), each reason once: what keeps those fonts from being written. A font
/// whose designspace cannot be built has none; the export refuses it for that.
pub fn axis_faults(font: &Font) -> Vec<AxisFault> {
    let settings = variable_settings(font);
    let spaces: Vec<Designspace> = if settings.is_empty() {
        let places = crate::regions::sub_space_locations(font).unwrap_or_default();
        places.iter().filter_map(|at| Designspace::for_discrete(font, at).ok()).collect()
    } else {
        let on = |i: &&usize| font.instances.get(**i).is_some_and(|setting| setting.exports);
        settings.iter().filter(on).take(MAX_INSTANCES).filter_map(|&i| Designspace::for_setting(font, i).ok()).collect()
    };
    let mut out: Vec<AxisFault> = Vec::new();
    for fault in spaces.iter().flat_map(|ds| ds.axis_faults(font)) {
        if !out.contains(&fault) {
            out.push(fault);
        }
    }
    out
}

/// The axes of `font`, as indices into `Font::axes` in order, that turn back in a variable font it exports: past the last
/// master the drawings go back to the origin's, or the axis's map does not keep one direction. [`axis_faults`] says why. For
/// static styles beyond the masters see [`crate::instance::instances_beyond_masters`].
pub fn axes_that_turn_back(font: &Font) -> Vec<usize> {
    let mut out: Vec<usize> = axis_faults(font).into_iter().map(|fault| fault.axis).collect();
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
pub(crate) mod tests {
    //! Expected values: the `fvar` axes and `avar` maps fontc 1.0.0 and fontmake 3.12.1 write
    //! for fontc's test sources of the same names, rebuilt here in code. Where GlyphCraft's origin
    //! (the first master) differs from theirs, the test also checks the values with the origin
    //! named, which are the oracles' own.
    use super::*;
    use crate::params::{self, AxisLocationEntry, VirtualMasterEntry};
    use glyphcraft_model::plist::{Dict, Str, Value};
    use glyphcraft_model::{Axis, Instance, Params, StyleClass};

    pub(crate) fn font(axes: &[(&str, &str)], masters: &[(&str, &[f64])]) -> Font {
        let mut f = Font::new("Interp");
        f.axes = axes.iter().map(|(n, t)| Axis { name: (*n).into(), tag: (*t).into(), ..Default::default() }).collect();
        let template = f.masters[0].clone();
        f.masters = Arc::new(
            masters
                .iter()
                .enumerate()
                .map(|(k, (name, loc))| Master {
                    id: format!("m{k}"),
                    name: (*name).into(),
                    location: PerAxis::as_read(loc.to_vec()),
                    ..template.clone()
                })
                .collect(),
        );
        f
    }

    pub(crate) fn edit_params(f: &mut Font, edit: impl FnOnce(&Params) -> Params) {
        let info = Arc::make_mut(&mut f.info);
        info.params = edit(&info.params);
    }

    fn set_origin(f: &mut Font, id: &str) {
        Arc::make_mut(&mut f.info).params.set(ORIGIN, Value::String(Str::new(id)));
    }

    /// Every way to take three of `values`, in order and with repeats.
    fn triples<T: Copy>(values: &[T]) -> Vec<[T; 3]> {
        let pairs: Vec<[T; 2]> = values.iter().flat_map(|a| values.iter().map(|b| [*a, *b])).collect();
        pairs.iter().flat_map(|[a, b]| values.iter().map(|c| [*a, *b, *c])).collect()
    }

    fn range(a: &AxisInfo) -> [(f64, f64, f64); 2] {
        [(a.internal.minimum, a.internal.default, a.internal.maximum), (a.external.minimum, a.external.default, a.external.maximum)]
    }

    fn assert_close(got: &[(f64, f64)], want: &[(f64, f64)]) {
        assert_eq!(got.len(), want.len(), "{got:?} against {want:?}");
        for (g, w) in got.iter().zip(want) {
            assert!((g.0 - w.0).abs() < 1e-9 && (g.1 - w.1).abs() < 1e-9, "{got:?} against {want:?}");
        }
    }

    fn named(name: &str, weight: f64, class: StyleClass) -> Instance {
        Instance { name: name.into(), location: PerAxis::as_read(vec![weight]), weight_class: Some(class), ..Default::default() }
    }

    #[test]
    fn standard_axes_written_in_lower_case_take_the_standard_name() {
        let axes = [("weight", "wght"), ("width", "wdth"), ("italic", "ital"), ("slant", "slnt"), ("optical", "opsz"), ("Cap Height", "CPHT")];
        let mut f = font(&axes, &[("Regular", &[0.0; 6]), ("Bold", &[1.0; 6])]);
        // A label name in English wins over the standard name.
        f.axes.edit()[1].label_names = vec![glyphcraft_model::LangName { language: "en".into(), name: "Breadth".into() }];
        f.axes.edit()[5].label_names = vec![glyphcraft_model::LangName { language: "en-US".into(), name: "Capitals".into() }];
        let ds = Designspace::new(&f).unwrap();
        let names: Vec<&str> = ds.axes().iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Weight", "Breadth", "Italic", "Slant", "Optical Size", "Capitals"]);
    }

    #[test]
    fn the_instances_map_the_axis_and_the_first_master_is_the_origin() {
        // WghtVar_Avar: masters at 300, 400, 700; the Medium instance (500) sits at 600.
        let mut f = font(&[("Weight", "wght")], &[("Light", &[300.0]), ("Regular", &[400.0]), ("Bold", &[700.0])]);
        let class = |n: &str| StyleClass::Name(n.into());
        f.instances = Arc::new(vec![
            named("Light", 300.0, class("Light")),
            named("Regular", 400.0, class("Regular")),
            named("Medium", 600.0, class("Medium")),
            named("Bold", 700.0, class("Bold")),
        ]);
        let ds = Designspace::new(&f).unwrap();
        assert_eq!(ds.origin().unwrap().name, "Light", "the handbook's origin: the first master");
        let wght = &ds.axes()[0];
        assert_eq!(range(wght), [(300.0, 300.0, 700.0), (300.0, 300.0, 700.0)]);
        assert_close(&ds.avar_map(0).unwrap(), &[(-1.0, -1.0), (0.0, 0.0), (0.25, 0.25), (0.5, 0.75), (1.0, 1.0)]);
        assert_eq!(ds.to_normalized(&Location(vec![700.0])).unwrap(), NormLocation(vec![1.0]));

        // With Regular named as the origin: the oracles' fvar and avar.
        set_origin(&mut f, "m1");
        let ds = Designspace::new(&f).unwrap();
        assert_eq!(range(&ds.axes()[0]), [(300.0, 400.0, 700.0), (300.0, 400.0, 700.0)]);
        assert_close(&ds.avar_map(0).unwrap(), &[(-1.0, -1.0), (0.0, 0.0), (1.0 / 3.0, 2.0 / 3.0), (1.0, 1.0)]);
        let medium = ds.instance_location(&f, 2).unwrap();
        assert_eq!(medium, Location(vec![600.0]));
        assert_eq!(ds.to_external(&medium).unwrap(), UserLocation(vec![500.0]));
        assert_eq!(ds.to_internal(&UserLocation(vec![500.0])).unwrap(), medium);
        let n = ds.to_normalized(&medium).unwrap().0[0];
        assert!((n - 2.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn axis_location_gives_the_external_coordinates() {
        // WghtVar_AxisLocation: masters at 0, 8 and 10 exposed as 400, 500 and 700; the SemiBold
        // instance at 8.5 exposed as 600.
        let mut f = font(&[("Weight", "wght")], &[("Regular", &[0.0]), ("Medium", &[8.0]), ("Bold", &[10.0])]);
        for (m, user) in Arc::make_mut(&mut f.masters).iter_mut().zip([400.0, 500.0, 700.0]) {
            m.params = params::set_axis_location(&m.params, &[AxisLocationEntry { axis: "Weight".into(), location: user }]).unwrap();
        }
        let mut semibold = named("SemiBold", 8.5, StyleClass::Number(600.0));
        semibold.params = params::set_axis_location(&semibold.params, &[AxisLocationEntry { axis: "Weight".into(), location: 600.0 }]).unwrap();
        f.instances = Arc::new(vec![named("SemiMedium", 4.0, StyleClass::Number(450.0)), semibold]);
        let ds = Designspace::new(&f).unwrap();
        assert_eq!(range(&ds.axes()[0]), [(0.0, 0.0, 10.0), (400.0, 400.0, 700.0)]);
        assert_close(&ds.avar_map(0).unwrap(), &[(-1.0, -1.0), (0.0, 0.0), (1.0 / 3.0, 0.8), (2.0 / 3.0, 0.85), (1.0, 1.0)]);
        assert_eq!(crate::mapping::convert(&ds, 0, 4.0, Space::Internal).unwrap(), 450.0);
        assert_eq!(crate::mapping::convert(&ds, 0, 600.0, Space::External).unwrap(), 8.5);
        assert!(crate::mapping::convert(&ds, 1, 600.0, Space::External).is_err());
        assert!(crate::mapping::convert(&ds, 0, f64::NAN, Space::External).is_err());
    }

    #[test]
    fn explicit_axis_mappings_reach_beyond_the_last_master_and_not_beyond_the_origin() {
        // AxisMappingsBeyondMasters: below the origin, where no master stands, the axis ends at the origin.
        let mut f = font(&[("Weight", "wght")], &[("Regular", &[80.0]), ("Bold", &[200.0])]);
        edit_params(&mut f, |p| params::set_axis_mappings(p, "wght", &[(300.0, 30.0), (400.0, 80.0), (700.0, 200.0), (900.0, 250.0)]).unwrap());
        let inst = |name: &str, w: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![w]), ..Default::default() };
        f.instances = Arc::new(vec![inst("Light", 30.0), inst("Black", 250.0), inst("Beyond", 260.0)]);
        let ds = Designspace::new(&f).unwrap();
        assert_eq!(range(&ds.axes()[0]), [(80.0, 80.0, 250.0), (400.0, 400.0, 900.0)]);
        assert_close(&ds.avar_map(0).unwrap(), &[(-1.0, -1.0), (0.0, 0.0), (0.6, 120.0 / 170.0), (1.0, 1.0)]);
        let bold = &ds.masters()[1].location;
        assert!((ds.to_normalized(bold).unwrap().0[0] - 120.0 / 170.0).abs() < 1e-12);
        assert_eq!(ds.classify(&Location(vec![250.0])), Placement::Inside);
        assert_eq!(ds.classify(&Location(vec![260.0])), Placement::Outside);
        assert_eq!(ds.classify(&Location(vec![250.0, 1.0])), Placement::Outside, "wrong length");
        assert_eq!(ds.named_instances(&f), vec![1], "an extrapolated instance is not named");
        assert!(ds.to_normalized(&Location(vec![f64::INFINITY])).is_err());
        assert!(ds.to_normalized(&Location(vec![])).is_err());
    }

    #[test]
    fn the_origin_parameter_names_a_master() {
        // CustomOrigin.
        let mut f = font(&[("Weight", "wght")], &[("Master 1", &[100.0]), ("Master 2", &[400.0])]);
        assert_eq!(range(&Designspace::new(&f).unwrap().axes()[0])[1], (100.0, 100.0, 400.0));
        set_origin(&mut f, "m1");
        let ds = Designspace::new(&f).unwrap();
        assert_eq!(ds.origin().unwrap().id, "m1");
        assert_eq!(range(&ds.axes()[0])[1], (100.0, 400.0, 400.0));
        assert_eq!(ds.avar_map(0), None, "an identity map needs no avar");
        set_origin(&mut f, "gone");
        assert!(matches!(Designspace::new(&f), Err(InterpError::BadMasterSetup(_))));
        // The older parameter names the master by name.
        Arc::make_mut(&mut f.info).params.remove(ORIGIN);
        Arc::make_mut(&mut f.info).params.set(ORIGIN_BY_NAME, Value::String(Str::new("Master 2")));
        assert_eq!(Designspace::new(&f).unwrap().origin().unwrap().id, "m1");
    }

    fn intermediate_layer_font() -> Font {
        let mut f = font(&[("Cap Height", "CPHT"), ("Weight", "wght")], &[("Regular", &[700.0, 400.0]), ("Black", &[700.0, 900.0])]);
        let vm = |cap: f64| VirtualMasterEntry { coordinates: vec![("Cap Height".into(), cap), ("Weight".into(), 400.0)] };
        edit_params(&mut f, |p| params::set_virtual_masters(p, &[vm(600.0), vm(800.0)]).unwrap());
        f
    }

    #[test]
    fn virtual_masters_extend_an_axis() {
        // IntermediateLayer: both masters at Cap Height 700, virtual masters at 600 and 800.
        let f = intermediate_layer_font();
        let ds = Designspace::new(&f).unwrap();
        assert_eq!(range(&ds.axes()[0]), [(600.0, 700.0, 800.0), (600.0, 700.0, 800.0)]);
        assert_eq!(range(&ds.axes()[1]), [(400.0, 400.0, 900.0), (400.0, 400.0, 900.0)]);
        assert_eq!((ds.avar_map(0), ds.avar_map(1)), (None, None));
        let locations: Vec<_> = ds.virtual_masters().iter().map(|v| v.location.0.clone()).collect();
        assert_eq!(locations, [[600.0, 400.0], [800.0, 400.0]]);
        assert_eq!(ds.origin_gap(), None);
    }

    #[test]
    fn disable_masters_drops_an_unused_axis() {
        let mut f =
            font(&[("Weight", "wght"), ("Width", "wdth")], &[("Thin", &[200.0, 100.0]), ("Black", &[900.0, 100.0]), ("Thin Narrow", &[200.0, 60.0])]);
        let setting = |names: &str| {
            let mut s = Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() };
            s.params.set(params::DISABLE_MASTERS, Value::String(Str::new(names)));
            s
        };
        let fixed = Instance {
            name: "Medium".into(),
            location: PerAxis::as_read(vec![500.0, 100.0]),
            weight_class: Some(StyleClass::Number(500.0)),
            ..Default::default()
        };
        f.instances = Arc::new(vec![setting("Thin Narrow"), fixed, setting("Thin, Black, Thin Narrow"), setting("Thin Narrow, Light")]);
        let ds = Designspace::for_setting(&f, 0).unwrap();
        assert_eq!(ds.setting(), Some(0));
        assert_eq!(ds.axes().iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["wght"]);
        assert_eq!(ds.axes()[0].font_axis, 0);
        assert_eq!(ds.masters().iter().map(|m| (m.index, m.location.0.clone())).collect::<Vec<_>>(), [(0, vec![200.0]), (1, vec![900.0])]);
        assert_eq!(ds.instance_location(&f, 1).unwrap(), Location(vec![500.0]));
        assert!(ds.warnings().is_empty());
        // The whole font keeps both axes.
        assert_eq!(Designspace::new(&f).unwrap().axes().len(), 2);
        assert_eq!(Designspace::for_setting(&f, 1), Err(InterpError::NotAVariableSetting(1)));
        assert_eq!(Designspace::for_setting(&f, 9), Err(InterpError::UnknownInstance(9)));
        assert!(matches!(Designspace::for_setting(&f, 2), Err(InterpError::BadMasterSetup(_))));
        assert_eq!(Designspace::for_setting(&f, 3).unwrap().warnings().len(), 1, "Light is not a master");

        // An id names its master as the name does; the ids here differ from the names.
        let id = f.masters[2].id.clone();
        assert_ne!(id, f.masters[2].name);
        f.instances = Arc::new(vec![setting(&id)]);
        let ds = Designspace::for_setting(&f, 0).unwrap();
        assert_eq!(ds.masters().iter().map(|m| m.index).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(ds.axes().iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["wght"]);
        assert!(ds.warnings().is_empty(), "{:?}", ds.warnings());

        // Virtual masters keep their axis.
        let mut g = intermediate_layer_font();
        g.instances = Arc::new(vec![setting("Black")]);
        let ds = Designspace::for_setting(&g, 0).unwrap();
        assert_eq!(ds.axes().iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["CPHT"]);
        assert_eq!(ds.virtual_masters().iter().map(|v| v.location.0.clone()).collect::<Vec<_>>(), [[600.0], [800.0]]);
    }

    /// Sets the Axis Mappings of wght as a source states them: `set_axis_mappings` takes no flat piece.
    fn set_map(f: &mut Font, map: &[(f64, f64)]) {
        let mut inner = Dict::new();
        for (user, design) in map {
            inner.insert(user.to_string(), glyphcraft_model::axes::number_value(*design).unwrap());
        }
        let mut outer = Dict::new();
        outer.insert("wght", Value::Dict(inner));
        Arc::make_mut(&mut f.info).params.set(params::AXIS_MAPPINGS, Value::Dict(outer));
    }

    /// Whatever the map, the origin, the stated range and the part of the axis a variable font takes, also where the masters
    /// stand only nearly at the design values of the map: the default leads to the origin, an end where the origin stands is the
    /// default, so that `avar` can map -1, 0 and 1 to themselves, the ends are the stated ones, and every master has a user value
    /// of the axis.
    #[test]
    fn a_default_on_a_flat_piece_of_the_map_leaves_no_side_on_which_nothing_varies() {
        let check = |ds: &Designspace, case: &dyn std::fmt::Debug| {
            let Some(a) = ds.axes().first() else { return };
            let (i, e) = (a.internal, a.external);
            assert!(same(a.map.to_design(e.default), i.default), "the default leads elsewhere: {e:?} {case:?}");
            assert_eq!(same(i.minimum, i.default), e.minimum == e.default, "the low side: {i:?} {e:?} {case:?}");
            assert_eq!(same(i.maximum, i.default), e.maximum == e.default, "the high side: {i:?} {e:?} {case:?}");
            let points = ds.avar_map(0).unwrap_or_default();
            assert!(points.iter().all(|(k, v)| ![-1.0, 0.0, 1.0].contains(k) || (k - v).abs() < 1e-6), "{points:?} {case:?}");
            assert!(points.windows(2).all(|w| w[0].1 <= w[1].1 + 1e-6), "{points:?} {case:?}");
            for m in ds.masters() {
                let (at, user) = (m.location.0[0], ds.to_external(&m.location).unwrap().0[0]);
                assert!((e.minimum..=e.maximum).contains(&user), "{at} stands at {user}, outside {e:?} {case:?}");
                assert!(!same(at, i.default) || user == e.default, "the origin stands at {user}, not at the default: {e:?} {case:?}");
            }
        };
        let rising: [&[(f64, f64)]; 4] = [
            &[(300.0, 633.333333), (500.0, 800.0), (700.0, 933.333333)],
            &[(300.0, 40.0), (400.0, 40.0), (800.0, 160.0)],
            &[(400.0, 40.0), (700.0, 160.0), (800.0, 160.0)],
            &[(100.0, 10.0), (200.0, 30.0), (300.0, 30.0), (400.0, 40.0)],
        ];
        let falling = rising.map(|m| m.iter().map(|(u, d)| (*u, 1000.0 - d)).collect::<Vec<_>>());
        let maps: Vec<Vec<(f64, f64)>> = rising.map(<[_]>::to_vec).into_iter().chain(falling).collect();
        // The masters at the design values of the map, or off them by less than counts as a difference.
        for (map, off) in maps.iter().flat_map(|m| [0.0, 4e-10, -4e-10].map(|off| (m, off))) {
            let mut masters: Vec<f64> = map.iter().map(|p| p.1 * (1.0 + off)).collect();
            masters.dedup();
            // Every point of the map, and one value inside its flat piece.
            let mut users: Vec<f64> = map.iter().map(|p| p.0).collect();
            users.extend(map.windows(2).filter(|w| w[0].1 == w[1].1).map(|w| (w[0].0 + w[1].0) / 2.0));
            let (first, last) = (map[0].0, map[map.len() - 1].0);
            let choices: Vec<Option<f64>> = std::iter::once(None).chain(users.iter().copied().map(Some)).collect();
            for origin in 0..masters.len() {
                let locations: Vec<[f64; 1]> = masters.iter().map(|d| [*d]).collect();
                let mut f = font(&[("Weight", "wght")], &locations.iter().map(|l| ("M", &l[..])).collect::<Vec<_>>());
                set_origin(&mut f, &format!("m{origin}"));
                set_map(&mut f, map);
                for [minimum, default, maximum] in triples(&users) {
                    if !(minimum <= default && default <= maximum && minimum < maximum) {
                        continue;
                    }
                    f.axes.edit()[0].range = Some(AxisRange { minimum, default, maximum });
                    let ds = Designspace::new(&f).unwrap();
                    let case = (map, off, origin, minimum, default, maximum);
                    check(&ds, &case);
                    let a = &ds.axes()[0];
                    if same(a.map.to_design(minimum), a.internal.minimum) {
                        assert_eq!(a.external.minimum, minimum, "{case:?}");
                    }
                    if same(a.map.to_design(maximum), a.internal.maximum) {
                        assert_eq!(a.external.maximum, maximum, "{case:?}");
                    }
                    if (minimum, maximum) != (first, last) {
                        continue;
                    }
                    for [minimum, default, maximum] in triples(&choices) {
                        let mut part = ds.clone();
                        // Refused where no master stands at the cut or at the default.
                        if part.restrict(&f, &[crate::regions::AxisLimit::Range { minimum, default, maximum }]).is_ok() {
                            check(&part, &(&case, minimum, default, maximum));
                        }
                    }
                }
            }
        }
        // The parts of a font whose files were refused, with the ranges they get.
        let part = |map: &[(f64, f64)], masters: &[&[f64]], origin: &str, [minimum, default, maximum]: [f64; 3], limit: [Option<f64>; 3]| {
            let mut f = font(&[("Weight", "wght")], &masters.iter().map(|l| ("M", *l)).collect::<Vec<_>>());
            set_origin(&mut f, origin);
            set_map(&mut f, map);
            f.axes.edit()[0].range = Some(AxisRange { minimum, default, maximum });
            let mut ds = Designspace::new(&f).unwrap();
            let [minimum, default, maximum] = limit;
            ds.restrict(&f, &[crate::regions::AxisLimit::Range { minimum, default, maximum }]).unwrap();
            range(&ds.axes()[0])[1]
        };
        let [_, _, _, middle] = rising;
        let three: [&[f64]; 3] = [&[10.0], &[30.0], &[40.0]];
        assert_eq!(part(middle, &three, "m1", [100.0, 300.0, 400.0], [Some(200.0), None, None]), (200.0, 200.0, 400.0));
        assert_eq!(part(middle, &three, "m1", [100.0, 200.0, 400.0], [None, None, Some(250.0)]), (100.0, 250.0, 250.0));
        let low = [(400.0, 40.0), (500.0, 40.0), (800.0, 160.0)];
        assert_eq!(part(&low, &[&[40.0], &[160.0]], "m0", [400.0, 500.0, 800.0], [None, Some(500.0), None]), (400.0, 400.0, 800.0));
        // A part that begins at a master only nearly at the map's design value. No master stands above it, so the font's
        // axis ends there, and so does the part.
        let long = [(200.0, 20.0), (900.0, 30.0), (1000.0, 40.0)];
        let near: [&[f64]; 2] = [&[20.0], &[30.000000001]];
        assert_eq!(part(&long, &near, "m1", [200.0, 900.0, 1000.0], [Some(900.0), None, Some(950.0)]), (900.0, 900.0, 900.0));

        // An ordinary map written with six decimals, the masters at the thirds themselves.
        let whole = |map: &[(f64, f64)], origin: &str, stated: Option<f64>| {
            let mut f = font(&[("Weight", "wght")], &[("Light", &[1900.0 / 3.0]), ("Bold", &[2800.0 / 3.0])]);
            set_origin(&mut f, origin);
            set_map(&mut f, map);
            f.axes.edit()[0].range = stated.map(|default| AxisRange { minimum: 300.0, default, maximum: 700.0 });
            let ds = Designspace::new(&f).unwrap();
            check(&ds, &(map, origin, stated));
            range(&ds.axes()[0])[1]
        };
        assert_eq!(whole(&[(300.0, 633.333333), (700.0, 933.333333)], "m0", Some(300.0)), (300.0, 300.0, 700.0));
        assert_eq!(whole(&[(300.0, 633.333333), (700.0, 933.333334)], "m1", None), (300.0, 700.0, 700.0));

        // The part of a second, discrete axis moves the origin to a master written with other decimals.
        let near = 40.000000016;
        let mut f = font(
            &[("Weight", "wght"), ("Italic", "ital")],
            &[("Light", &[40.0, 0.0]), ("Bold", &[160.0, 0.0]), ("Light Italic", &[near, 1.0]), ("Bold Italic", &[160.0, 1.0])],
        );
        set_origin(&mut f, "m0");
        set_map(&mut f, rising[1]);
        f.axes.edit()[0].range = Some(AxisRange { minimum: 350.0, default: 350.0, maximum: 800.0 });
        f.axes.edit()[1].values = vec![0.0, 1.0];
        let ds = Designspace::for_discrete(&f, &[near, 1.0]).unwrap();
        check(&ds, &"the italics");
        assert_eq!(range(&ds.axes()[0]), [(near, near, 160.0), (350.0, 350.0, 800.0)]);
        assert_eq!(ds.to_normalized(&ds.origin().unwrap().location).unwrap(), NormLocation(vec![0.0]));
    }

    /// A variable font setting that leaves out the masters `names`.
    fn leaving_out(names: &[&str]) -> Instance {
        let names: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
        let params = params::set_disabled_masters(&Params::default(), &names);
        Instance { name: "VF".into(), kind: Some("variable".into()), params, ..Default::default() }
    }

    /// Without some of its masters a variable font ends at those that are left, whatever the map or a stated range says. In
    /// between nothing moves: every master that is left keeps its user value, and `avar` leads there.
    #[test]
    fn an_axis_ends_at_the_masters_a_setting_keeps() {
        type Ends = (f64, f64, f64);
        const BENT: &[(f64, f64)] = &[(200.0, 20.0), (300.0, 60.0), (400.0, 80.0), (600.0, 150.0), (700.0, 200.0)];
        const FALLS: &[(f64, f64)] = &[(300.0, 200.0), (500.0, 150.0), (700.0, 80.0), (900.0, 20.0)];
        const FLAT: &[(f64, f64)] = &[(300.0, 40.0), (500.0, 90.0), (600.0, 90.0), (800.0, 160.0)];
        const FOUR: &[f64] = &[20.0, 80.0, 120.0, 200.0];
        // The user value of the master at 120, which is no point of the map.
        const OF_120: f64 = 400.0 + 200.0 * 40.0 / 70.0;
        // The map, the masters, the named origin, those left out, the stated range, and `fvar`.
        type Case = (&'static str, &'static [(f64, f64)], &'static [f64], Option<&'static str>, &'static [&'static str], Option<Ends>, Ends);
        let cases: [Case; 14] = [
            ("the lower end", BENT, FOUR, Some("m1"), &["m0"], None, (400.0, 400.0, 700.0)),
            ("the upper end, at no point of the map", BENT, FOUR, Some("m1"), &["m3"], None, (200.0, 400.0, OF_120)),
            ("both ends", BENT, FOUR, Some("m1"), &["m0", "m3"], None, (400.0, 400.0, OF_120)),
            ("two at the upper end, the origin is left there", BENT, FOUR, Some("m1"), &["m2", "m3"], None, (200.0, 400.0, 400.0)),
            ("a middle one", BENT, FOUR, Some("m1"), &["m2"], None, (200.0, 400.0, 700.0)),
            ("the default, which no parameter names", BENT, FOUR, None, &["m0"], None, (400.0, 400.0, 700.0)),
            ("a map past the masters on both sides", BENT, &[80.0, 120.0, 150.0], None, &["m1"], None, (400.0, 400.0, 600.0)),
            ("a falling map", FALLS, &[200.0, 80.0, 20.0], None, &["m2"], None, (300.0, 300.0, 700.0)),
            ("the low end of a falling map", FALLS, &[200.0, 80.0, 20.0], Some("m1"), &["m0"], None, (700.0, 700.0, 900.0)),
            ("up to a flat piece", FLAT, &[40.0, 90.0, 160.0], None, &["m2"], None, (300.0, 300.0, 600.0)),
            ("the origin on a flat piece at the upper end", FLAT, &[40.0, 90.0, 160.0], Some("m1"), &["m2"], None, (300.0, 500.0, 500.0)),
            ("the origin on a flat piece at the lower end", FLAT, &[40.0, 90.0, 160.0], Some("m1"), &["m0"], None, (500.0, 500.0, 800.0)),
            ("a stated range", &[], &[300.0, 400.0, 900.0], Some("m1"), &["m0"], Some((300.0, 400.0, 900.0)), (400.0, 400.0, 900.0)),
            ("neither map nor range", &[], &[200.0, 400.0, 700.0], Some("m1"), &["m2"], None, (200.0, 400.0, 400.0)),
        ];
        let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
        for (what, map, masters, origin, out, stated, want) in cases {
            let places: Vec<[f64; 1]> = masters.iter().map(|v| [*v]).collect();
            let mut f = font(&[("Weight", "wght")], &places.iter().map(|p| ("M", &p[..])).collect::<Vec<_>>());
            if let Some(origin) = origin {
                set_origin(&mut f, origin);
            }
            if !map.is_empty() {
                set_map(&mut f, map);
            }
            f.axes.edit()[0].range = stated.map(|(minimum, default, maximum)| AxisRange { minimum, default, maximum });
            let at = |design: f64| Instance { name: design.to_string(), location: PerAxis::as_read(vec![design]), ..Default::default() };
            f.instances = Arc::new(masters.iter().map(|v| at(*v)).chain([leaving_out(out)]).collect());
            let whole = Designspace::new(&f).unwrap();
            let ds = Designspace::for_setting(&f, masters.len()).unwrap();
            let a = &ds.axes()[0];
            let external = a.external;
            let found = [external.minimum, external.default, external.maximum];
            assert!(found.iter().zip([want.0, want.1, want.2]).all(|(x, y)| close(*x, y)), "{what}: {found:?}, not {want:?}");
            assert!(ds.axis_faults(&f).is_empty() && ds.warnings().iter().all(|w| w.contains("falls")), "{what}: {:?}", ds.warnings());
            // The instances at the masters that are left, and those between them.
            let (low, high) = a.internal_span();
            let named: Vec<usize> = (0..masters.len()).filter(|i| (low..=high).contains(&masters[*i])).collect();
            assert_eq!(ds.named_instances(&f), named, "{what}");
            let avar = ds.avar_map(0).unwrap_or_else(|| vec![(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)]);
            assert!([-1.0, 0.0, 1.0].iter().all(|end| avar.iter().any(|(k, v)| k == end && close(*v, *end))), "{what}: {avar:?}");
            for m in ds.masters() {
                let user = ds.to_external(&m.location).unwrap().0[0];
                assert!(close(user, whole.to_external(&m.location).unwrap().0[0]), "{what}: {} moved to {user}", m.id);
                let from = normalize_value(user, external.minimum, external.default, external.maximum, false).unwrap();
                let to = ds.to_normalized(&m.location).unwrap().0[0];
                assert!(close(axes::piecewise_linear_map(from, &avar), to), "{what}: avar leads {} from {from} past {to}", m.id);
                assert!((-1.0..=1.0).contains(&to), "{what}: {} at {to}", m.id);
            }
            // Every master in the font: the ends of the map or of the range stay.
            f.instances = Arc::new(masters.iter().map(|v| at(*v)).chain([leaving_out(&["Gone"])]).collect());
            assert_eq!(Designspace::for_setting(&f, masters.len()).unwrap().axes(), whole.axes(), "{what}");
        }
    }

    /// Where the map comes from Axis Location parameters, the axis ends at the ones of the masters that are left, also when an
    /// instance past them has one of its own.
    #[test]
    fn axis_locations_end_the_axis_at_the_masters_a_setting_keeps() {
        let mut f = font(&[("Weight", "wght")], &[("Regular", &[0.0]), ("Medium", &[8.0]), ("Bold", &[10.0])]);
        let placed = |p: &Params, user: f64| params::set_axis_location(p, &[AxisLocationEntry { axis: "Weight".into(), location: user }]).unwrap();
        for (m, user) in Arc::make_mut(&mut f.masters).iter_mut().zip([400.0, 500.0, 700.0]) {
            m.params = placed(&m.params, user);
        }
        let at = |v: f64, user: f64| Instance {
            name: v.to_string(),
            location: PerAxis::as_read(vec![v]),
            params: placed(&Params::default(), user),
            ..Default::default()
        };
        let settings = [leaving_out(&["Bold"]), leaving_out(&["Medium"]), leaving_out(&["Regular"])];
        f.instances = Arc::new([at(4.0, 450.0), at(8.5, 600.0), at(10.0, 700.0)].into_iter().chain(settings).collect());
        let found = |i: usize| {
            let ds = Designspace::for_setting(&f, i).unwrap();
            (range(&ds.axes()[0]), ds.named_instances(&f))
        };
        assert_eq!(found(3), ([(0.0, 0.0, 8.0), (400.0, 400.0, 500.0)], vec![0]));
        assert_eq!(found(4), ([(0.0, 0.0, 10.0), (400.0, 400.0, 700.0)], vec![0, 1, 2]));
        assert_eq!(found(5), ([(8.0, 8.0, 10.0), (500.0, 500.0, 700.0)], vec![1, 2]));
    }

    /// Each setting of a font ends where its own masters do, with its own map; an axis with a single place left goes, and the
    /// other keeps its map.
    #[test]
    fn each_setting_ends_at_its_own_masters_on_each_axis() {
        let masters: [(&str, &[f64]); 4] =
            [("Light", &[20.0, 100.0]), ("Regular", &[80.0, 100.0]), ("Bold", &[200.0, 100.0]), ("Regular Wide", &[80.0, 150.0])];
        let mut f = font(&[("Weight", "wght"), ("Width", "wdth")], &masters);
        set_origin(&mut f, "m1");
        set_map(&mut f, &[(200.0, 20.0), (400.0, 80.0), (700.0, 200.0)]);
        let mut own = leaving_out(&["Light"]);
        own.params = params::set_axis_mappings(&own.params, "wght", &[(100.0, 20.0), (300.0, 80.0), (900.0, 200.0)]).unwrap();
        let settings = [leaving_out(&["Light"]), leaving_out(&["Bold"]), leaving_out(&["Regular Wide"]), leaving_out(&["Light", "Bold"]), own];
        f.instances = Arc::new(settings.to_vec());
        let ranges = |i: usize| -> Vec<(String, (f64, f64, f64))> {
            Designspace::for_setting(&f, i).unwrap().axes().iter().map(|a| (a.tag.clone(), range(a)[1])).collect()
        };
        let (weight, width) = (|r| ("wght".to_string(), r), ("wdth".to_string(), (100.0, 100.0, 150.0)));
        assert_eq!(ranges(0), [weight((400.0, 400.0, 700.0)), width.clone()]);
        assert_eq!(ranges(1), [weight((200.0, 400.0, 400.0)), width.clone()]);
        assert_eq!(ranges(2), [weight((200.0, 400.0, 700.0))]);
        assert_eq!(ranges(3), std::slice::from_ref(&width));
        assert_eq!(ranges(4), [weight((300.0, 300.0, 900.0)), width]);
    }

    /// The part of one value of a discrete axis ends at its own masters, not at those of another value.
    #[test]
    fn a_part_of_a_discrete_axis_ends_at_the_masters_it_keeps() {
        let masters: [(&str, &[f64]); 6] = [
            ("Regular", &[80.0, 0.0]),
            ("Light", &[20.0, 0.0]),
            ("Bold", &[200.0, 0.0]),
            ("Italic", &[80.0, 1.0]),
            ("Light Italic", &[20.0, 1.0]),
            ("Bold Italic", &[200.0, 1.0]),
        ];
        let mut f = font(&[("Weight", "wght"), ("Italic", "ital")], &masters);
        f.axes.edit()[1].values = vec![0.0, 1.0];
        set_map(&mut f, &[(200.0, 20.0), (400.0, 80.0), (700.0, 200.0)]);
        let mut italic = leaving_out(&["Light"]);
        italic.location = PerAxis::as_read(vec![80.0, 1.0]);
        f.instances = Arc::new(vec![leaving_out(&["Light"]), italic]);
        let weight = |i: usize| range(&Designspace::for_setting(&f, i).unwrap().axes()[0])[1];
        assert_eq!((weight(0), weight(1)), ((400.0, 400.0, 700.0), (200.0, 400.0, 700.0)));
    }

    /// What does not end at the masters is told, with the master left out and the instances drawn as another.
    #[test]
    fn an_axis_that_cannot_end_at_the_masters_is_told() {
        let mut f = font(&[("Weight", "wght")], &[("Regular", &[80.0]), ("ExtraLight", &[20.0]), ("Bold", &[200.0])]);
        set_map(&mut f, &[(200.0, 20.0), (400.0, 80.0), (700.0, 200.0)]);
        let at = |name: &str, v: f64| Instance { name: name.into(), location: PerAxis::as_read(vec![v]), ..Default::default() };
        f.instances = Arc::new(vec![leaving_out(&["ExtraLight"]), at("Thin Style", 20.0), at("Light Style", 50.0), at("Bold Style", 200.0)]);
        let mut held = f.clone();
        let virtual_master = VirtualMasterEntry { coordinates: vec![("Weight".into(), 20.0)] };
        edit_params(&mut held, |p| params::set_virtual_masters(p, &[virtual_master]).unwrap());
        assert!(Designspace::for_setting(&f, 0).unwrap().warnings().is_empty());
        assert!(Designspace::new(&held).unwrap().warnings().is_empty());
        let ds = Designspace::for_setting(&held, 0).unwrap();
        assert_eq!(range(&ds.axes()[0])[1], (200.0, 400.0, 700.0));
        let [warning] = ds.warnings() else { panic!("{:?}", ds.warnings()) };
        for part in ["`ExtraLight`", "`Thin Style`, `Light Style`", "goes on to 200,", "past 400,"] {
            assert!(warning.contains(part), "no {part} in {warning}");
        }
        assert!(!warning.contains("Bold"), "{warning}");

        // The master the font names as its origin cannot go; an id would tell nobody which it is.
        set_origin(&mut f, "m1");
        let refused = Designspace::for_setting(&f, 0).unwrap_err().to_string();
        assert!(refused.contains("leaves out the master `ExtraLight`"), "{refused}");
    }

    /// Where a corner master holds the axis open without the master on the axis alone, the instances that go back to the origin are
    /// told.
    #[test]
    fn a_gap_that_a_master_left_out_leaves_is_told() {
        let masters: [(&str, &[f64]); 5] = [
            ("Regular", &[80.0, 100.0]),
            ("Light", &[20.0, 100.0]),
            ("Bold", &[200.0, 100.0]),
            ("Wide", &[80.0, 150.0]),
            ("Light Wide", &[20.0, 150.0]),
        ];
        let mut f = font(&[("Weight", "wght"), ("Width", "wdth")], &masters);
        let at = |name: &str, v: [f64; 2]| Instance { name: name.into(), location: PerAxis::as_read(v.to_vec()), ..Default::default() };
        let styles = [at("Thin Style", [20.0, 100.0]), at("Thin Wide Style", [20.0, 150.0]), at("Bold Style", [200.0, 100.0])];
        let settings = [leaving_out(&["Light"]), leaving_out(&["Light", "Light Wide"]), leaving_out(&["Bold"])];
        f.instances = Arc::new(settings.into_iter().chain(styles).collect());
        let ds = Designspace::for_setting(&f, 0).unwrap();
        let [warning] = ds.warnings() else { panic!("{:?}", ds.warnings()) };
        for part in ["`Light`,", "`Thin Style`:", "past 80 on the Weight axis alone", "the origin `Regular`"] {
            assert!(warning.contains(part), "no {part} in {warning}");
        }
        for i in [1, 2] {
            assert!(Designspace::for_setting(&f, i).unwrap().warnings().is_empty());
        }

        // A master further in draws up to its own place only; a virtual master draws nothing.
        let mut inner = f.clone();
        let mut half = f.masters[1].clone();
        (half.id, half.name, half.location) = ("half".into(), "SemiLight".into(), PerAxis::as_read(vec![50.0, 100.0]));
        Arc::make_mut(&mut inner.masters).push(half);
        let mut held = f.clone();
        let virtual_master = VirtualMasterEntry { coordinates: vec![("Weight".into(), 20.0)] };
        edit_params(&mut held, |p| params::set_virtual_masters(p, &[virtual_master]).unwrap());
        for (f, last) in [(&inner, "past 50 on"), (&held, "past 80 on")] {
            assert!(Designspace::new(f).unwrap().warnings().is_empty());
            let ds = Designspace::for_setting(f, 0).unwrap();
            let [warning] = ds.warnings() else { panic!("{:?}", ds.warnings()) };
            assert!(warning.contains(last) && warning.contains("`Light`,") && warning.contains("`Thin Style`:"), "{warning}");
        }
    }

    /// Only an end that has lost masters, or a part of the map, cuts off what lies past it.
    #[test]
    fn an_end_that_lost_nothing_cuts_nothing_off() {
        let four: [&[f64]; 4] = [&[20.0], &[80.0], &[120.0], &[200.0]];
        let mut f = font(&[("Weight", "wght")], &four.map(|p| ("M", p)));
        set_origin(&mut f, "m1");
        f.instances = Arc::new(vec![leaving_out(&["m2"]), leaving_out(&["m3"]), leaving_out(&["m0"])]);
        let past = |v: f64| if v < 0.0 { (None, Some(-v)) } else { (Some(v), None) };
        let cut = |f: &Font, i: usize| {
            let ds = Designspace::for_setting(f, i).unwrap();
            // Negative: at 10, a rule up to 10; positive: at 250, a rule from 250.
            [-10.0, 250.0].map(|v: f64| {
                let (min, max) = past(v);
                let rule = glyphcraft_model::AxisRule { min, max };
                let off = ds.is_cut_off(0, v.abs());
                assert_eq!(off, !ds.admits_rules(&[rule]), "{v}");
                assert_eq!(off, ds.is_past_cut(&Location(vec![v.abs()])), "{v}");
                off
            })
        };
        assert_eq!([0, 1, 2].map(|i| cut(&f, i)), [[false, false], [false, true], [true, false]]);
        // A place within the axis is never cut off, and one past the end by the default is, however near.
        let ds = Designspace::for_setting(&f, 2).unwrap();
        assert_eq!([70.0, 80.0, 100.0, 200.0].map(|v| ds.is_cut_off(0, v)), [true, false, false, false]);
        // A map past the masters on both sides, as soon as one is left out; also where it falls.
        set_map(&mut f, &[(100.0, 5.0), (400.0, 80.0), (900.0, 300.0)]);
        assert_eq!(cut(&f, 0), [true, true]);
        set_map(&mut f, &[(100.0, 200.0), (400.0, 80.0), (900.0, 20.0)]);
        assert_eq!([0, 1, 2].map(|i| cut(&f, i)), [[false, false], [false, true], [true, false]]);
    }

    /// A range of an alternate layer that lies past the masters that are left holds nowhere, and so does one on an axis that
    /// goes, unless it holds where the font stands.
    #[test]
    fn rules_past_the_masters_that_are_left_hold_nowhere() {
        let mut f = font(
            &[("Weight", "wght"), ("Width", "wdth")],
            &[("Regular", &[80.0, 100.0]), ("Light", &[20.0, 100.0]), ("Bold", &[200.0, 100.0]), ("Wide", &[80.0, 150.0])],
        );
        set_map(&mut f, &[(200.0, 20.0), (400.0, 80.0), (700.0, 200.0)]);
        f.instances = Arc::new(vec![leaving_out(&["Light", "Wide"]), leaving_out(&["Bold", "Wide"]), leaving_out(&["Light", "Bold"])]);
        let rule = |min: Option<f64>, max: Option<f64>| glyphcraft_model::AxisRule { min, max };
        let (open, below, above) = (rule(None, None), rule(None, Some(50.0)), rule(Some(150.0), None));
        let (narrow, wide) = (rule(None, Some(120.0)), rule(Some(120.0), None));
        let held = |i: usize| {
            let ds = Designspace::for_setting(&f, i).unwrap();
            [[below, open], [above, open], [open, narrow], [open, wide]].map(|rules| ds.admits_rules(&rules))
        };
        assert_eq!(held(0), [false, true, true, false]);
        assert_eq!(held(1), [true, false, true, false]);
        assert_eq!(held(2), [false, false, true, true]);
        assert!(Designspace::new(&f).unwrap().admits_rules(&[below, wide]));
    }

    #[test]
    fn a_setting_axis_mappings_replace_the_font_ones() {
        let mut f = font(&[("Weight", "wght")], &[("Regular", &[80.0]), ("Bold", &[200.0])]);
        edit_params(&mut f, |p| params::set_axis_mappings(p, "wght", &[(400.0, 80.0), (700.0, 200.0)]).unwrap());
        let mut s = Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() };
        s.params = params::set_axis_mappings(&s.params, "wght", &[(300.0, 80.0), (900.0, 200.0)]).unwrap();
        f.instances = Arc::new(vec![s]);
        assert_eq!(range(&Designspace::new(&f).unwrap().axes()[0])[1], (400.0, 400.0, 700.0));
        assert_eq!(range(&Designspace::for_setting(&f, 0).unwrap().axes()[0])[1], (300.0, 300.0, 900.0));
    }

    #[test]
    fn the_minimal_setup_is_checked_for_the_variable_origin() {
        // The handbook's example: Thin spans both axes, Black does not.
        let mut f =
            font(&[("Weight", "wght"), ("Width", "wdth")], &[("Thin Narrow", &[200.0, 60.0]), ("Thin", &[200.0, 100.0]), ("Black", &[900.0, 100.0])]);
        set_origin(&mut f, "m1");
        assert_eq!(Designspace::new(&f).unwrap().origin_gap(), None);
        set_origin(&mut f, "m2");
        let gap = Designspace::new(&f).unwrap().origin_gap().unwrap();
        assert!(gap.contains("the Width axis alone below the origin `Black`"), "{gap}");
        Arc::make_mut(&mut f.info).params.remove(ORIGIN);
        let gap = Designspace::new(&f).unwrap().origin_gap().unwrap();
        assert!(gap.contains("the Weight axis alone above the origin `Thin Narrow`"), "{gap}");
    }

    /// The ends of an axis past its masters, by the map or a stated range, are no gap of the origin. An end beyond the origin
    /// where no master stands is cut to the origin. A stated range
    /// holds also where no master moves; a map alone gives such an axis none, as in the oracles.
    #[test]
    fn an_axis_may_reach_past_its_masters() {
        type Points = &'static [(f64, f64)];
        type Ends = (f64, f64, f64);
        type Case = (&'static str, &'static [f64], Points, Option<Ends>, Ends);
        const MAP: Points = &[(300.0, 30.0), (400.0, 80.0), (700.0, 200.0), (900.0, 250.0)];
        let cases: [Case; 8] = [
            ("a map to both sides", &[80.0, 200.0], MAP, None, (400.0, 400.0, 900.0)),
            ("a map below", &[80.0, 200.0], &MAP[..3], None, (400.0, 400.0, 700.0)),
            ("a map above", &[80.0, 200.0], &MAP[1..], None, (400.0, 400.0, 900.0)),
            ("a range to both sides", &[400.0, 700.0], &[], Some((300.0, 400.0, 900.0)), (400.0, 400.0, 900.0)),
            ("a range below", &[400.0, 700.0], &[], Some((300.0, 400.0, 700.0)), (400.0, 400.0, 700.0)),
            ("a range above", &[400.0, 700.0], &[], Some((400.0, 400.0, 900.0)), (400.0, 400.0, 900.0)),
            ("a range where nothing moves", &[400.0, 400.0], &[], Some((300.0, 400.0, 900.0)), (300.0, 400.0, 900.0)),
            ("a map where nothing moves", &[80.0, 80.0], MAP, None, (80.0, 80.0, 80.0)),
        ];
        for (what, masters, map, stated, external) in cases {
            let mut f = font(&[("Weight", "wght")], &[("Regular", &masters[..1]), ("Bold", &masters[1..])]);
            if !map.is_empty() {
                edit_params(&mut f, |p| params::set_axis_mappings(p, "wght", map).unwrap());
            }
            f.axes.edit()[0].range = stated.map(|(minimum, default, maximum)| AxisRange { minimum, default, maximum });
            let ds = Designspace::new(&f).unwrap();
            assert_eq!(ds.origin_gap(), None, "{what}");
            assert_eq!(range(&ds.axes()[0])[1], external, "{what}");
        }
    }

    /// Past the last master the letters go back to the origin's: said for the side it happens on, from the value it
    /// begins at, with the place that sets the range.
    #[test]
    fn an_axis_that_goes_on_past_its_last_master_is_told() {
        type Points = &'static [(f64, f64)];
        type Told = Option<(f64, f64, f64, &'static str)>;
        type Stated = Option<(f64, f64, f64)>;
        const FONT: &str = "the font's Axis Mappings";
        const FILE: &str = "the designspace file";
        const MAP: Points = &[(300.0, 30.0), (400.0, 80.0), (700.0, 200.0), (900.0, 250.0)];
        const FLAT: Points = &[(400.0, 80.0), (700.0, 200.0), (900.0, 200.0)];
        const FLAT_FIRST: Points = &[(400.0, 80.0), (700.0, 200.0), (800.0, 200.0), (900.0, 250.0)];
        // The masters' values with the origin first, the map, the stated range; the last master, the end, the origin.
        let cases: [(&str, &[f64], Points, Stated, Told); 9] = [
            ("a map to both sides", &[80.0, 200.0], MAP, None, Some((700.0, 900.0, 400.0, FONT))),
            ("the same from the bold end", &[200.0, 80.0], MAP, None, Some((400.0, 300.0, 700.0, FONT))),
            ("a map below the origin", &[80.0, 200.0], &MAP[..3], None, None),
            ("a map that is flat past the master", &[80.0, 200.0], FLAT, None, None),
            ("a map that is flat at first", &[80.0, 200.0], FLAT_FIRST, None, Some((800.0, 900.0, 400.0, FONT))),
            ("a stated range", &[400.0, 700.0], &[], Some((300.0, 400.0, 900.0)), Some((700.0, 900.0, 400.0, FILE))),
            ("a stated range that ends at the masters", &[400.0, 700.0], &[], Some((400.0, 400.0, 700.0)), None),
            ("a stated range where nothing moves", &[400.0, 400.0], &[], Some((300.0, 400.0, 900.0)), None),
            ("the masters alone", &[400.0, 700.0], &[], None, None),
        ];
        let check = |what: &str, found: &[(usize, String)], told: Told| {
            assert_eq!(found.len(), usize::from(told.is_some()), "{what}: {found:?}");
            let (Some((axis, message)), Some((last, end, origin, place))) = (found.first(), told) else { return };
            assert_eq!(*axis, 0, "{what}");
            for part in [format!("stands at {last}, but the axis goes on to {end}:"), format!("they look as they do at {origin},"), place.to_string()]
            {
                assert!(message.contains(&part), "{what}: no `{part}` in {message}");
            }
        };
        for (what, masters, map, stated, told) in cases {
            let mut f = font(&[("Weight", "wght")], &[("Origin", &masters[..1]), ("Other", &masters[1..])]);
            if !map.is_empty() {
                // As a file states it: the commands refuse a flat map.
                let mut points = Dict::new();
                for (user, design) in map {
                    points.insert(user.to_string().as_str(), Value::Number(glyphcraft_model::plist::Number::int(*design as i64)));
                }
                let mut maps = Dict::new();
                maps.insert("wght", Value::Dict(points));
                Arc::make_mut(&mut f.info).params.set(params::AXIS_MAPPINGS, Value::Dict(maps));
            }
            f.axes.edit()[0].range = stated.map(|(minimum, default, maximum)| AxisRange { minimum, default, maximum });
            check(what, &Designspace::new(&f).unwrap().past_masters(&f), told);
        }

        // A virtual master draws nothing: the letters go back towards it.
        let mut f = font(&[("Weight", "wght")], &[("Regular", &[400.0]), ("Bold", &[700.0])]);
        edit_params(&mut f, |p| params::set_virtual_masters(p, &[VirtualMasterEntry { coordinates: vec![("Weight".into(), 900.0)] }]).unwrap());
        check("a virtual master", &Designspace::new(&f).unwrap().past_masters(&f), Some((700.0, 900.0, 400.0, "the Virtual Master")));

        // The mapping of a variable font setting stands in for the font's.
        let mut f = font(&[("Weight", "wght")], &[("Regular", &[80.0]), ("Bold", &[200.0])]);
        edit_params(&mut f, |p| params::set_axis_mappings(p, "wght", &MAP[1..3]).unwrap());
        let mut s = Instance { name: "VF".into(), kind: Some("variable".into()), ..Default::default() };
        s.params = params::set_axis_mappings(&s.params, "wght", MAP).unwrap();
        f.instances = Arc::new(vec![s]);
        check("the font", &Designspace::new(&f).unwrap().past_masters(&f), None);
        let own = Some((700.0, 900.0, 400.0, "the Axis Mappings of the variable font setting"));
        check("the setting", &Designspace::for_setting(&f, 0).unwrap().past_masters(&f), own);
    }

    /// What turns back in the fonts an export writes, by its axis, its kind and the user values.
    #[test]
    fn an_axis_turns_back_past_its_last_master_or_where_its_map_does() {
        type Points<'a> = &'a [(f64, f64)];
        let family = |masters: &[f64], map: Points| {
            let mut f = font(&[("Width", "wdth"), ("Weight", "wght")], &[]);
            let master = |(k, at): (usize, &f64)| Master {
                id: format!("m{k}"),
                name: format!("M{k}"),
                location: PerAxis::as_read(vec![100.0, *at]),
                ..Master::default()
            };
            f.masters = Arc::new(masters.iter().enumerate().map(master).collect());
            if !map.is_empty() {
                // As a file states it: the commands refuse a map that turns back.
                let mut points = Dict::new();
                for (user, design) in map {
                    points.insert(user.to_string().as_str(), axes::number_value(*design).unwrap());
                }
                let mut maps = Dict::new();
                maps.insert("wght", Value::Dict(points));
                Arc::make_mut(&mut f.info).params.set(params::AXIS_MAPPINGS, Value::Dict(maps));
            }
            f
        };
        let past = |from: f64, to: f64| Some((AxisFaultKind::PastMasters, from, to));
        let turned = |from: f64, to: f64| Some((AxisFaultKind::Mapping, from, to));
        type Case<'a> = (&'a str, &'a [f64], Points<'a>, Option<(AxisFaultKind, f64, f64)>);
        let cases: [Case; 9] = [
            ("no map", &[200.0, 400.0], &[], None),
            ("the last master was deleted", &[200.0, 400.0], &[(200.0, 200.0), (400.0, 400.0), (700.0, 710.0)], past(400.0, 700.0)),
            ("from the bold end", &[400.0, 200.0], &[(100.0, 100.0), (200.0, 200.0), (400.0, 400.0)], past(200.0, 100.0)),
            ("the end is a rounding away", &[200.0, 709.999], &[(200.0, 200.0), (700.0, 710.0)], None),
            ("a side of the origin without a master", &[200.0, 400.0], &[(100.0, 100.0), (200.0, 200.0), (400.0, 400.0)], None),
            ("a map that falls", &[80.0, 20.0], &[(300.0, 80.0), (500.0, 50.0), (900.0, 20.0)], None),
            ("a flat part", &[80.0, 200.0], &[(400.0, 80.0), (500.0, 80.0), (700.0, 200.0)], None),
            ("a map that dips", &[80.0, 200.0], &[(400.0, 80.0), (500.0, 150.0), (600.0, 120.0), (700.0, 200.0)], turned(500.0, 600.0)),
            ("a falling map that rises", &[200.0, 80.0], &[(400.0, 200.0), (500.0, 120.0), (600.0, 150.0), (700.0, 80.0)], turned(500.0, 600.0)),
        ];
        for (what, masters, map, expected) in cases {
            let f = family(masters, map);
            let faults = axis_faults(&f);
            assert_eq!(faults.first().map(|x| (x.kind, x.from, x.to)), expected, "{what}: {faults:?}");
            assert_eq!(axes_that_turn_back(&f), if expected.is_some() { vec![1] } else { Vec::new() }, "{what}");
            if let (Some(fault), Some((_, from, to))) = (faults.first(), expected) {
                let named = ["Weight".to_string(), from.to_string(), to.to_string()];
                assert!(named.iter().all(|part| fault.message.contains(part)), "{what}: {}", fault.message);
            }
        }

        // The variable font settings are what an export writes: one with a map of its own can be sound.
        let mut f = family(&[200.0, 400.0], &[(200.0, 200.0), (700.0, 710.0)]);
        let own = params::set_axis_mappings(&Params::default(), "wght", &[(200.0, 200.0), (400.0, 400.0)]).unwrap();
        f.instances = Arc::new(vec![Instance { name: "VF".into(), kind: Some("variable".into()), params: own, ..Default::default() }]);
        assert!(axes_that_turn_back(&f).is_empty());
        Arc::make_mut(&mut f.instances).push(Instance { name: "All".into(), kind: Some("variable".into()), ..Default::default() });
        assert_eq!(axes_that_turn_back(&f), [1]);
    }

    /// A UFO without a style name gives its master none: a warning calls it by its id, which in a designspace is the
    /// name of the source.
    #[test]
    fn a_warning_names_a_master_without_a_name_by_its_source() {
        let mut f = font(&[("Weight", "wght")], &[("", &[400.0]), ("", &[700.0])]);
        f.source.format = glyphcraft_model::SourceFormat::Designspace;
        f.axes.edit()[0].range = Some(AxisRange { minimum: 400.0, default: 400.0, maximum: 900.0 });
        let past = Designspace::new(&f).unwrap().past_masters(&f);
        assert!(past.len() == 1 && past[0].1.contains("where the origin `m0` stands"), "{past:?}");

        let mut f = font(&[("Weight", "wght"), ("Italic", "ital")], &[("", &[400.0, 0.0]), ("", &[100.0, 1.0])]);
        f.source.format = glyphcraft_model::SourceFormat::Designspace;
        let gap = Designspace::new(&f).unwrap().origin_gap().unwrap();
        assert!(gap.contains("below the origin `m0`:"), "{gap}");
    }

    #[test]
    fn a_falling_map_normalizes_with_the_external_axis() {
        let mut f = font(&[("Weight", "wght")], &[("Light", &[100.0]), ("Bold", &[50.0])]);
        let mut inner = Dict::new();
        inner.insert("300", Value::Number(glyphcraft_model::plist::Number::int(100)));
        inner.insert("700", Value::Number(glyphcraft_model::plist::Number::int(50)));
        let mut outer = Dict::new();
        outer.insert("wght", Value::Dict(inner));
        Arc::make_mut(&mut f.info).params.set(params::AXIS_MAPPINGS, Value::Dict(outer));
        let ds = Designspace::new(&f).unwrap();
        assert_eq!(range(&ds.axes()[0]), [(100.0, 100.0, 50.0), (300.0, 300.0, 700.0)]);
        assert_eq!(ds.to_normalized(&Location(vec![75.0])).unwrap(), NormLocation(vec![0.5]));
        assert_eq!(ds.classify(&Location(vec![60.0])), Placement::Inside);
        assert_eq!(ds.classify(&Location(vec![40.0])), Placement::Outside);
        assert_eq!(ds.avar_map(0), None);
        // Beyond the ends the internal value rises with the external one, which the warning says.
        let map = &ds.axes()[0].map;
        assert_eq!([200.0, 300.0, 700.0, 800.0].map(|user| map.to_design(user)), [0.0, 100.0, 50.0, 150.0]);
        let [warning] = ds.warnings() else { panic!("{:?}", ds.warnings()) };
        assert!(warning.contains("Weight falls from 100 to 50") && warning.contains("from 300 to 700"), "{warning}");

        // The same points rising, and an axis every master sits at one value of, warn of nothing.
        for at in [[50.0, 100.0], [100.0, 100.0]] {
            let mut f = font(&[("Weight", "wght")], &[("Light", &at[..1]), ("Bold", &at[1..])]);
            let (low, high) = if at[0] < at[1] { (50.0, 100.0) } else { (100.0, 50.0) };
            edit_params(&mut f, |p| params::set_axis_mappings(p, "wght", &[(300.0, low), (700.0, high)]).unwrap());
            assert!(Designspace::new(&f).unwrap().warnings().is_empty(), "{at:?}");
        }
    }

    #[test]
    fn an_oversized_axis_mapping_is_refused_before_it_is_read() {
        // Half a million points: reading them into a map first would take pairwise work.
        let mut f = font(&[("Weight", "wght")], &[("Light", &[100.0]), ("Bold", &[900.0])]);
        let entries = (0..500_000i64).map(|k| (Str::new(k.to_string()), Value::Number(glyphcraft_model::plist::Number::int(k)))).collect();
        let mut outer = Dict::new();
        outer.insert("wght", Value::Dict(Dict { entries, ..Default::default() }));
        Arc::make_mut(&mut f.info).params.set(params::AXIS_MAPPINGS, Value::Dict(outer));
        assert_eq!(Designspace::new(&f), Err(InterpError::LimitExceeded { what: "points in an axis mapping", limit: MAX_MAPPING_POINTS }));
    }

    #[test]
    fn a_map_that_turns_back_is_ignored_with_a_warning() {
        let mut f = font(&[("Weight", "wght")], &[("A", &[0.0]), ("B", &[20.0]), ("C", &[10.0])]);
        for (m, user) in Arc::make_mut(&mut f.masters).iter_mut().zip([300.0, 400.0, 500.0]) {
            m.params = params::set_axis_location(&m.params, &[AxisLocationEntry { axis: "Weight".into(), location: user }]).unwrap();
        }
        let ds = Designspace::new(&f).unwrap();
        assert_eq!(ds.warnings().len(), 1);
        assert_eq!(range(&ds.axes()[0]), [(0.0, 0.0, 20.0), (0.0, 0.0, 20.0)]);
    }

    #[test]
    fn tags_and_coordinates_are_checked() {
        assert_eq!(export_tag("wght").unwrap(), "wght");
        assert_eq!(export_tag("ab").unwrap(), "ab  ");
        assert_eq!(export_tag("wghtx").unwrap(), "wght");
        for bad in ["", " abc", "w\u{e9}ht", "a\tb"] {
            assert_eq!(export_tag(bad), Err(InterpError::BadAxisTag(bad.into())));
        }
        let f = font(&[("Weight", "wght"), ("Weight 2", "wght")], &[("A", &[1.0, 2.0])]);
        assert_eq!(Designspace::new(&f), Err(InterpError::DuplicateAxisTag("wght".into())));
        let f = font(&[("Weight", "wght")], &[("A", &[f64::NAN])]);
        assert!(matches!(Designspace::new(&f), Err(InterpError::BadNumber { .. })));
        let f = font(&[("Weight", "wght")], &[("A", &[2.0 * MAX_COORDINATE])]);
        assert!(matches!(Designspace::new(&f), Err(InterpError::BadNumber { .. })));
        let mut f = font(&[], &[("A", &[])]);
        f.axes = (0..=MAX_AXES).map(|i| Axis { name: format!("A{i}"), tag: format!("A{i:03}"), ..Default::default() }).collect();
        assert!(matches!(Designspace::new(&f), Err(InterpError::LimitExceeded { .. })));
    }
}
