//! The part of a designspace one variable font covers: the sub-space of one value of every
//! discrete axis (an axis with `values`, which never interpolates), and the `<axis-subsets>` of a
//! `<variable-font>`, which pin an axis or narrow its range.
//!
//! The subsets are read from the designspace document the font keeps, as
//! [`crate::doc_rules`] reads its rules. Their meaning follows fontTools' `designspaceLib`
//! (`split.py`, `getVFUserRegion`; MIT, see `NOTICE`):
//! - an axis the element does not list is pinned at its default, as is one it names without
//!   bounds when the axis is discrete; an axis added since the document was read is covered whole,
//!   as the saved document lists it;
//! - `uservalue` pins the axis, and a pinned axis is not an axis of the variable font;
//! - `userminimum`, `userdefault` and `usermaximum` narrow the range.
//!
//! A variable font without the element covers every continuous axis. Masters outside the region
//! are no sources; a limit with sources beyond it and none on it would need a master that is
//! interpolated first, which is refused.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use glyphcraft_model::axes::{self, design_value, discrete_default};
use glyphcraft_model::plist::{Value, xml};
use glyphcraft_model::{Axis, AxisRule, Family, Font};

use crate::designspace::{Designspace, Location, end_at_origin, same, user_default, variable_settings};
use crate::params;
use crate::rules::RangeSet;
use crate::sources::{AlternateSet, GlyphSources, Source};
use crate::{InterpError, MAX_AXES, MAX_COORDINATE};

/// Most combinations of discrete axis values one font may have.
pub const MAX_SUBSPACES: usize = 256;

/// What a variable font takes of one axis, in user coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AxisLimit {
    /// The whole axis.
    #[default]
    Full,
    /// One value: the axis is pinned there and dropped.
    At(f64),
    /// A narrower range; a bound left out is the axis's own.
    Range { minimum: Option<f64>, default: Option<f64>, maximum: Option<f64> },
}

fn refused(message: String) -> InterpError {
    InterpError::BadMasterSetup(message)
}

/// Whether any axis of `font` is discrete.
pub fn has_discrete_axes(font: &Font) -> bool {
    font.axes.iter().any(|a| !a.values.is_empty())
}

/// The user-to-design map of each axis of a font, worked out when it is first asked for.
struct AxisMaps<'a> {
    font: &'a Font,
    maps: Vec<OnceCell<axes::Mapping>>,
}

impl<'a> AxisMaps<'a> {
    fn new(font: &'a Font) -> Self {
        Self { font, maps: font.axes.iter().map(|_| OnceCell::new()).collect() }
    }

    /// `None` for an axis the font does not have.
    fn get(&self, i: usize) -> Option<&axes::Mapping> {
        Some(self.maps.get(i)?.get_or_init(|| axes::mapping(self.font, i)))
    }
}

/// The value of discrete axis `i` at the design `location`; its default where the location does
/// not reach it. A value the axis does not list is refused.
fn discrete_value(maps: &AxisMaps, i: usize, axis: &Axis, location: &[f64]) -> Result<f64, InterpError> {
    let Some((&design, map)) = location.get(i).zip(maps.get(i)) else { return Ok(discrete_default(axis)) };
    let user = map.to_user(design);
    match axis.values.iter().copied().find(|v| same(*v, user) || same(map.to_design(*v), design)) {
        Some(v) => Ok(v),
        None => Err(unlisted(axis, user)),
    }
}

fn unlisted(axis: &Axis, value: f64) -> InterpError {
    let list = axis.values.iter().map(f64::to_string).collect::<Vec<_>>().join(", ");
    refused(format!("{value} is not a value of the discrete axis {}; its values are {list}", axis.name))
}

/// Every combination of the discrete axes' values, as `(font axis, user value)` pairs, the last
/// axis changing fastest (`itertools.product`). One empty combination for a font without
/// discrete axes.
pub fn discrete_combinations(font: &Font) -> Result<Vec<Vec<(usize, f64)>>, InterpError> {
    let mut out: Vec<Vec<(usize, f64)>> = vec![Vec::new()];
    for (i, axis) in font.axes.iter().enumerate().take(MAX_AXES) {
        if axis.values.is_empty() {
            continue;
        }
        if out.len().saturating_mul(axis.values.len()) > MAX_SUBSPACES {
            return Err(InterpError::LimitExceeded { what: "combinations of discrete axis values", limit: MAX_SUBSPACES });
        }
        out = out
            .iter()
            .flat_map(|have| {
                axis.values.iter().map(move |&v| {
                    let mut next = have.clone();
                    next.push((i, v));
                    next
                })
            })
            .collect();
    }
    Ok(out)
}

/// A design location (parallel to [`Font::axes`]) in each sub-space of the discrete axes, in
/// [`discrete_combinations`]' order: the discrete values, and each other axis's default. One
/// empty location for a font without discrete axes.
pub fn sub_space_locations(font: &Font) -> Result<Vec<Vec<f64>>, InterpError> {
    let combinations = discrete_combinations(font)?;
    if !has_discrete_axes(font) {
        return Ok(vec![Vec::new()]);
    }
    let maps: Vec<_> = (0..font.axes.len()).map(|i| axes::mapping(font, i)).collect();
    Ok(combinations
        .into_iter()
        .map(|values| {
            let mut location: Vec<f64> = maps.iter().map(|m| m.to_design(m.default)).collect();
            for (i, value) in values {
                if let (Some(slot), Some(map)) = (location.get_mut(i), maps.get(i)) {
                    *slot = map.to_design(value);
                }
            }
            location
        })
        .collect())
}

/// Whether two design locations (parallel to [`Font::axes`]) are at the same value of every
/// discrete axis, so what stands at them interpolates.
pub fn same_sub_space(font: &Font, a: &[f64], b: &[f64]) -> bool {
    axes::same_discrete_values(font, a, b)
}

/// `sources` and `location`, in the axes of the whole font, as the sub-space the location is in
/// sees them: that sub-space's designspace, the sources in it, and the location without the
/// discrete axes. `None` for a font without discrete axes.
pub(crate) fn in_sub_space(
    font: &Font,
    sources: &GlyphSources,
    location: &Location,
) -> Result<Option<(Designspace, GlyphSources, Location)>, InterpError> {
    if !has_discrete_axes(font) {
        return Ok(None);
    }
    let ds = Designspace::for_discrete(font, &location.0)?;
    let cut = |l: &Location| -> Option<Location> {
        let inside = l.0.len() == font.axes.len() && ds.pinned().iter().all(|&(i, p)| l.0.get(i).is_some_and(|v| same(*v, p)));
        inside.then(|| Location(ds.axes().iter().filter_map(|a| l.0.get(a.font_axis).copied()).collect()))
    };
    let list = |v: &[Source]| -> Vec<Source> { v.iter().filter_map(|s| Some(Source { location: cut(&s.location)?, ..s.clone() })).collect() };
    let alternates = sources
        .alternates
        .iter()
        .filter(|set| {
            ds.pinned().iter().all(|&(i, p)| set.ranges.axes.get(i).is_none_or(|r| r.min.is_none_or(|m| m <= p) && r.max.is_none_or(|m| p <= m)))
        })
        .map(|set| AlternateSet {
            ranges: RangeSet { axes: ds.axes().iter().map(|a| set.ranges.axes.get(a.font_axis).copied().unwrap_or_default()).collect() },
            coverage: set.coverage,
            sources: list(&set.sources),
        })
        .collect();
    let seen = GlyphSources {
        glyph: sources.glyph.clone(),
        main: list(&sources.main),
        alternates,
        missing_masters: sources.missing_masters.iter().filter(|id| ds.master(id).is_some()).cloned().collect(),
        inactive: list(&sources.inactive),
    };
    let at = cut(location).ok_or_else(|| refused("the location is not one of the designspace's".to_string()))?;
    Ok(Some((ds, seen, at)))
}

/// The limits that keep every discrete axis at its value in the design `location` and every
/// other axis whole.
pub(crate) fn discrete_limits(font: &Font, location: &[f64]) -> Result<Vec<AxisLimit>, InterpError> {
    limits_at(&AxisMaps::new(font), location)
}

/// [`discrete_limits`] with the maps of the axes at hand.
fn limits_at(maps: &AxisMaps, location: &[f64]) -> Result<Vec<AxisLimit>, InterpError> {
    let axes = maps.font.axes.iter().enumerate();
    axes.map(|(i, axis)| if axis.values.is_empty() { Ok(AxisLimit::Full) } else { discrete_value(maps, i, axis, location).map(AxisLimit::At) })
        .collect()
}

/// One `<axis-subset>`.
struct Subset {
    /// The font axis it names.
    axis: usize,
    value: Option<f64>,
    minimum: Option<f64>,
    default: Option<f64>,
    maximum: Option<f64>,
}

/// The designspace document `font` keeps.
pub(crate) fn kept_document(font: &Font) -> Option<xml::Document> {
    xml::parse(font.extra.get(Family::Designspace, "document").and_then(Value::as_str)?).ok()
}

/// The `<variable-font>` elements of a document, as the settings of a font look for theirs.
struct VariableFonts<'a> {
    elements: Vec<&'a xml::Element>,
    /// The first element of each name, an index into `elements`.
    by_name: HashMap<&'a str, usize>,
    /// The variable font settings of the font, as indexes of its instances (rising), and their names.
    settings: Vec<usize>,
    names: HashSet<&'a str>,
    /// The tag the document gives the first axis of each name.
    tags: HashMap<&'a str, Option<&'a str>>,
    /// The font's axes the document does not have.
    added: Vec<usize>,
}

impl<'a> VariableFonts<'a> {
    fn new(font: &'a Font, document: &'a xml::Document) -> Option<Self> {
        let elements: Vec<&xml::Element> = document.root.child("variable-fonts")?.elements().filter(|e| e.name() == "variable-font").collect();
        let mut by_name = HashMap::new();
        for (i, e) in elements.iter().enumerate() {
            if let Some(name) = e.attr("name") {
                by_name.entry(name).or_insert(i);
            }
        }
        let settings = variable_settings(font);
        let names = settings.iter().filter_map(|&s| font.instances.get(s)).map(|inst| inst.name.as_str()).collect();
        let axes = document.root.child("axes");
        let mut tags = HashMap::new();
        for e in axes.into_iter().flat_map(|axes| axes.elements()) {
            if let Some(name) = e.attr("name") {
                tags.entry(name).or_insert(e.attr("tag"));
            }
        }
        let stated: HashSet<&str> = axes.into_iter().flat_map(|axes| axes.elements()).filter_map(|e| e.attr("tag")).collect();
        let is_added = |a: &Axis| axes.is_some() && !tags.contains_key(a.name.as_str()) && !stated.contains(a.tag.as_str());
        let added = font.axes.iter().enumerate().filter(|(_, a)| is_added(a)).map(|(i, _)| i).collect();
        Some(Self { elements, by_name, settings, names, tags, added })
    }

    /// The `<axis-subsets>` of the `<variable-font>` of the setting at `setting`; `None` when there is no such element. It is
    /// the one of the setting's name, else the one at the setting's place among the settings, as the writer pairs them.
    fn subsets(&self, font: &Font, setting: usize) -> Result<Option<Vec<Subset>>, InterpError> {
        let Some(inst) = font.instances.get(setting) else { return Ok(None) };
        let at_place = self.settings.binary_search(&setting).ok().and_then(|p| self.elements.get(p).copied());
        let named = || self.by_name.get(inst.name.as_str()).and_then(|&i| self.elements.get(i).copied());
        let found = at_place.filter(|e| e.attr("name") == Some(inst.name.as_str())).or_else(named).or_else(|| {
            // A renamed setting keeps its place, unless the element there is another setting's. A
            // setting with a location is not one the document gave (`with_subspace_settings`).
            at_place.filter(|e| inst.location.is_empty() && e.attr("name").is_none_or(|name| !self.names.contains(name)))
        });
        let Some(subsets) = found.and_then(|e| e.child("axis-subsets")) else { return Ok(None) };

        // An axis renamed since the document was read is found by the tag the document gives its name.
        let axis_named = |name: &str| -> Option<usize> {
            font.axes.iter().position(|a| a.name == name).or_else(|| {
                let tag = self.tags.get(name).copied().flatten()?;
                font.axes.iter().position(|a| a.tag == tag)
            })
        };
        let mut out = Vec::new();
        for e in subsets.elements().filter(|e| e.name() == "axis-subset") {
            if out.len() >= MAX_AXES {
                return Err(InterpError::LimitExceeded { what: "axis subsets", limit: MAX_AXES });
            }
            let name = e.attr("name").unwrap_or("");
            let axis = axis_named(name)
                .ok_or_else(|| refused(format!("the variable font `{}` names the axis `{name}`, which the font does not have", inst.name)))?;
            let number = |attr: &str| -> Result<Option<f64>, InterpError> {
                let Some(t) = e.attr(attr) else { return Ok(None) };
                match t.trim().parse::<f64>() {
                    Ok(v) if v.is_finite() && v.abs() <= MAX_COORDINATE => Ok(Some(v)),
                    _ => Err(InterpError::BadNumber { what: format!("the {attr} `{t}` of the axis subset {name}") }),
                }
            };
            out.push(Subset {
                axis,
                value: number("uservalue")?,
                minimum: number("userminimum")?,
                default: number("userdefault")?,
                maximum: number("usermaximum")?,
            });
        }
        Ok(Some(out))
    }
}

/// What the variable font setting at `setting` takes of each axis of `font`; `None` when it
/// takes every axis whole.
pub(crate) fn setting_limits(font: &Font, setting: usize) -> Result<Option<Vec<AxisLimit>>, InterpError> {
    SettingLimits::new(font, kept_document(font).as_ref()).of(setting)
}

/// [`setting_limits`] for many settings of one font: its document and the maps of its axes are read once.
pub(crate) struct SettingLimits<'a> {
    maps: AxisMaps<'a>,
    fonts: Option<VariableFonts<'a>>,
}

impl<'a> SettingLimits<'a> {
    /// `document` is the font's [`kept_document`].
    pub(crate) fn new(font: &'a Font, document: Option<&'a xml::Document>) -> Self {
        Self { maps: AxisMaps::new(font), fonts: document.and_then(|document| VariableFonts::new(font, document)) }
    }

    pub(crate) fn of(&self, setting: usize) -> Result<Option<Vec<AxisLimit>>, InterpError> {
        let font = self.maps.font;
        let subsets = match &self.fonts {
            Some(fonts) => fonts.subsets(font, setting)?.map(|subsets| (subsets, &fonts.added)),
            None => None,
        };
        let Some((subsets, added)) = subsets else {
            let location = font.instances.get(setting).map(|i| i.location.in_order(&font.axes)).unwrap_or_default();
            return if has_discrete_axes(font) { limits_at(&self.maps, &location).map(Some) } else { Ok(None) };
        };
        let mut out = Vec::with_capacity(font.axes.len());
        for (i, axis) in font.axes.iter().enumerate() {
            let default = if axis.values.is_empty() {
                axis.range.map_or_else(|| self.maps.get(i).map_or(0.0, |map| map.default), |r| r.default)
            } else {
                discrete_default(axis)
            };
            let limit = match subsets.iter().find(|s| s.axis == i) {
                None if axis.values.is_empty() && added.contains(&i) => AxisLimit::Full,
                None => AxisLimit::At(default),
                Some(Subset { value: Some(v), .. }) => AxisLimit::At(*v),
                Some(s) if !axis.values.is_empty() => {
                    if s.minimum.is_some() || s.maximum.is_some() {
                        return Err(refused(format!("the axis {} is discrete: a variable font takes one of its values, not a range", axis.name)));
                    }
                    AxisLimit::At(default)
                }
                Some(s) if s.minimum.is_none() && s.default.is_none() && s.maximum.is_none() => AxisLimit::Full,
                Some(s) => AxisLimit::Range { minimum: s.minimum, default: s.default, maximum: s.maximum },
            };
            if let AxisLimit::At(v) = limit
                && !axis.values.is_empty()
                && !axis.values.iter().any(|x| same(*x, v))
            {
                return Err(unlisted(axis, v));
            }
            out.push(limit);
        }
        Ok(Some(out))
    }
}

/// What one axis keeps, in the axis's oriented design coordinates (rising with user values).
#[derive(Clone, Copy)]
enum Keep {
    All,
    /// The design value of a pinned axis.
    Point(f64),
    /// A narrowed range: design values at the new minimum, default and maximum, and the same
    /// three in user coordinates.
    Span {
        design: (f64, f64, f64),
        user: (f64, f64, f64),
    },
}

impl Designspace {
    /// The designspace of the sub-space `location` (design coordinates, parallel to
    /// [`Font::axes`]) is in: each discrete axis pinned at its value there, or at its default
    /// where the location does not reach it. [`Designspace::new`] for a font without discrete
    /// axes.
    pub fn for_discrete(font: &Font, location: &[f64]) -> Result<Designspace, InterpError> {
        let mut ds = Designspace::new(font)?;
        if has_discrete_axes(font) {
            ds.restrict(font, &discrete_limits(font, location)?)?;
        }
        Ok(ds)
    }

    /// The designspace static interpolation uses at the design `location`
    /// (`masters.originAutomaticForStatic`): [`Designspace::for_discrete`], except that where the
    /// declared origin leaves a gap ([`Designspace::origin_gap`]) the model is anchored at the first
    /// master that leaves none, if there is one. The second value is then
    /// the id of the declared origin, which stays the source of everything that does not
    /// interpolate.
    pub fn for_static(font: &Font, location: &[f64]) -> Result<(Designspace, Option<String>), InterpError> {
        let declared = Designspace::for_discrete(font, location)?;
        if declared.origin_gap().is_none() {
            return Ok((declared, None));
        }
        let Some(anchor) = declared.masters().iter().find(|m| declared.unreached_from(&m.location.0).is_none()).map(|m| m.index) else {
            return Ok((declared, None));
        };
        let mut anchored = Designspace::with_origin(font, anchor)?;
        if has_discrete_axes(font) {
            anchored.restrict(font, &discrete_limits(font, location)?)?;
        }
        // A virtual master takes the origin's value on the axes it leaves out, so it can stand elsewhere now.
        if anchored.origin_gap().is_some() {
            return Ok((declared, None));
        }
        let id = declared.origin().map(|m| m.id.clone());
        Ok((anchored, id))
    }

    /// Cuts the designspace down to `limits` (one per axis of `font`): masters and virtual
    /// masters outside are left out, pinned axes dropped and narrowed ones given their new range.
    /// The origin stays where it is when the region holds it, and otherwise moves to the master
    /// at the region's default.
    pub(crate) fn restrict(&mut self, font: &Font, limits: &[AxisLimit]) -> Result<(), InterpError> {
        let Some(origin) = self.origin().cloned() else { return Ok(()) };
        let mut keeps = Vec::with_capacity(self.axes.len());
        for (k, a) in self.axes.iter().enumerate() {
            let limit = limits.get(a.font_axis).copied().unwrap_or_default();
            let degenerate = same(a.internal.minimum, a.internal.maximum);
            keeps.push(match limit {
                AxisLimit::Full => Keep::All,
                // The axis's own map is the identity when every master sits at one value, so a
                // pinned value goes through the font's.
                AxisLimit::At(u) => Keep::Point(axes::mapping(font, a.font_axis).to_design(u)),
                AxisLimit::Range { .. } if degenerate => Keep::All,
                AxisLimit::Range { minimum, default, maximum } => {
                    let e = a.external;
                    let lo = minimum.unwrap_or(e.minimum).max(e.minimum);
                    let hi = maximum.unwrap_or(e.maximum).min(e.maximum);
                    if lo > hi {
                        return Err(refused(format!("the subset of the {} axis holds none of its range", a.name)));
                    }
                    let def = default.unwrap_or(e.default).max(lo).min(hi);
                    if same(lo, e.minimum) && same(hi, e.maximum) && same(def, e.default) {
                        Keep::All
                    } else {
                        let at = |u: f64, old: f64, design: f64| if same(u, old) { design } else { a.map.to_design(u) };
                        let design = (
                            at(lo, e.minimum, a.internal.minimum),
                            at(def, e.default, origin.location.0.get(k).copied().unwrap_or(a.internal.default)),
                            at(hi, e.maximum, a.internal.maximum),
                        );
                        Keep::Span { design, user: (lo, def, hi) }
                    }
                }
            });
        }

        // A virtual master that leaves a discrete axis out stands in every sub-space.
        let entries = params::usable_virtual_masters(font)?.0;
        for (v, entry) in self.virtual_masters.iter_mut().zip(&entries) {
            for ((slot, a), keep) in v.location.0.iter_mut().zip(&self.axes).zip(&keeps) {
                let stated = font.axes.get(a.font_axis).is_some_and(|x| entry.coordinates.iter().any(|(n, _)| n == &x.name));
                if let (Keep::Point(p), false) = (keep, stated) {
                    *slot = *p;
                }
            }
        }

        let signs: Vec<f64> = self.axes.iter().map(|a| if a.internal.minimum > a.internal.maximum { -1.0 } else { 1.0 }).collect();
        let sources: Vec<Vec<f64>> =
            self.masters.iter().map(|m| m.location.0.clone()).chain(self.virtual_masters.iter().map(|v| v.location.0.clone())).collect();
        let holds = |location: &[f64], k: usize| -> bool {
            let (Some(&v), Some(keep), Some(&s)) = (location.get(k), keeps.get(k), signs.get(k)) else { return false };
            match *keep {
                Keep::All => true,
                Keep::Point(p) => same(v, p),
                Keep::Span { design: (lo, _, hi), .. } => (s * lo..=s * hi).contains(&(s * v)) || same(v, lo) || same(v, hi),
            }
        };
        let admitted = |location: &[f64]| (0..keeps.len()).all(|k| holds(location, k));
        for (k, (a, keep)) in self.axes.iter().zip(&keeps).enumerate() {
            if let Keep::Point(p) = *keep
                && !sources.iter().any(|l| l.get(k).is_some_and(|v| same(*v, p)))
            {
                return Err(refused(format!("no master lies where the {} axis is pinned", a.name)));
            }
            let Keep::Span { design: (lo, _, hi), user } = *keep else { continue };
            let s = signs.get(k).copied().unwrap_or(1.0);
            for (limit, side, u) in [(lo, -1.0, user.0), (hi, 1.0, user.2)] {
                let others = |l: &[f64]| (0..keeps.len()).all(|j| j == k || holds(l, j));
                let cut = sources.iter().any(|l| others(l) && l.get(k).is_some_and(|v| s * (v - limit) * side > 0.0 && !same(*v, limit)));
                let held = sources.iter().any(|l| admitted(l) && l.get(k).is_some_and(|v| same(*v, limit)));
                if cut && !held {
                    return Err(refused(format!(
                        "the subset of the {} axis stops at {u}, where no master stands; masters are not interpolated there",
                        a.name
                    )));
                }
            }
        }

        let kept: Vec<_> = self.masters.iter().filter(|m| admitted(&m.location.0)).cloned().collect();
        // The origin's own coordinate where the region leaves an axis's default alone, else the
        // region's default.
        let at_default = |k: usize, moved_only: bool| -> Option<f64> {
            let own = origin.location.0.get(k).copied()?;
            let a = self.axes.get(k)?;
            Some(match *keeps.get(k)? {
                Keep::All if moved_only => own,
                Keep::All => a.internal.default,
                Keep::Point(p) => p,
                Keep::Span { design, user } => {
                    if moved_only && same(user.1, a.external.default) && holds(&origin.location.0, k) {
                        own
                    } else {
                        design.1
                    }
                }
            })
        };
        let stands =
            |location: &[f64], moved_only: bool| location.iter().enumerate().all(|(k, v)| at_default(k, moved_only).is_some_and(|t| same(*v, t)));
        let found = kept
            .iter()
            .position(|m| stands(&m.location.0, true))
            .or_else(|| kept.iter().position(|m| stands(&m.location.0, false)))
            .ok_or_else(|| refused("no master stands at the default of the variable font's part of the designspace".to_string()))?;
        let at = kept.get(found).map(|m| m.location.0.clone()).unwrap_or_default();

        self.virtual_masters.retain(|v| admitted(&v.location.0));
        self.masters = kept;
        self.origin = Some(found);
        for ((a, keep), &o) in self.axes.iter_mut().zip(&keeps).zip(&at) {
            match *keep {
                Keep::Point(p) => self.pinned.push((a.font_axis, p)),
                Keep::Span { design: (lo, def, hi), user: (ulo, udef, uhi) } => {
                    let (lo, hi) = (end_at_origin(lo, o), end_at_origin(hi, o));
                    let default = user_default(&a.map, o, [(ulo, lo), (uhi, hi)], same(o, def).then_some(udef));
                    // A part inside a flat piece of the map has one design value, so nothing varies between its ends.
                    let (ulo, uhi) = if same(lo, hi) { (default, default) } else { (ulo, uhi) };
                    a.internal = glyphcraft_model::AxisRange { minimum: lo, default: o, maximum: hi };
                    a.external = glyphcraft_model::AxisRange { minimum: ulo, default, maximum: uhi };
                    a.map.default = default;
                    self.narrowed.push(a.font_axis);
                }
                Keep::All => {
                    if o != a.internal.default && !same(a.internal.minimum, a.internal.maximum) {
                        let (lo, hi) = (end_at_origin(a.internal.minimum, o), end_at_origin(a.internal.maximum, o));
                        // A master nearly where the origin stood takes its place, and its user value.
                        let stated = same(o, a.internal.default).then_some(a.external.default);
                        let default = user_default(&a.map, o, [(a.external.minimum, lo), (a.external.maximum, hi)], stated);
                        a.internal = glyphcraft_model::AxisRange { minimum: lo, default: o, maximum: hi };
                        a.external.default = default;
                        a.map.default = default;
                    }
                }
            }
        }
        let flags: Vec<bool> = keeps.iter().map(|k| !matches!(k, Keep::Point(_))).collect();
        self.retain_axes(&flags);
        Ok(())
    }

    /// The pinned axes, as `(font axis, design value)`.
    pub fn pinned(&self) -> &[(usize, f64)] {
        &self.pinned
    }

    /// Whether something at `coordinate` (design values by font axis; `None` where it states
    /// none) belongs to this part of the designspace: on every pinned axis it states that axis's
    /// value, on every narrowed axis a value inside the range, and on every axis that went with the masters left out the
    /// origin's.
    pub fn admits(&self, coordinate: impl Fn(usize) -> Option<f64>) -> bool {
        self.pinned.iter().all(|&(i, p)| coordinate(i).is_none_or(|v| same(v, p)))
            && !self.is_on_dropped_axis(&coordinate)
            && self.axes.iter().filter(|a| self.narrowed.contains(&a.font_axis)).all(|a| coordinate(a.font_axis).is_none_or(|v| a.contains(v)))
    }

    /// Whether the design value `v` on font axis `i` lies past an end the axis has because masters are left out.
    pub fn is_cut_off(&self, i: usize, v: f64) -> bool {
        let past = |side: f64| self.axes.iter().any(|a| a.font_axis == i && !a.contains(v) && side * (v - a.internal.default) > 0.0);
        self.cut_ends.iter().any(|&(k, side)| k == i && past(side))
    }

    /// Whether something at `coordinate` (as for [`Designspace::admits`]) stands away from the origin on an axis that went with
    /// the masters left out: no place of this variable font is there.
    pub fn is_on_dropped_axis(&self, coordinate: impl Fn(usize) -> Option<f64>) -> bool {
        self.unused.iter().any(|&(i, o)| coordinate(i).is_some_and(|v| !same(v, o)))
    }

    /// Whether the location lies past such an end on any axis. Where the origin stands at the end its normalized value can
    /// still be within −1 and 1.
    pub fn is_past_cut(&self, location: &Location) -> bool {
        self.axes.iter().zip(&location.0).any(|(a, v)| self.is_cut_off(a.font_axis, *v))
    }

    /// Whether the design location of an instance is on every pinned axis's value.
    pub fn admits_location(&self, location: &[f64]) -> bool {
        self.pinned.iter().all(|&(i, p)| same(design_value(location, i), p))
    }

    /// Whether an alternate range (one rule per font axis, an empty bound open) reaches into
    /// this part of the designspace. Where masters are left out it must not lie wholly past an end the axis has because of
    /// that, nor away from the origin on an axis that is gone: it would hold for the last master, or everywhere.
    pub fn admits_rules(&self, rules: &[AxisRule]) -> bool {
        let reaches = |i: usize, lo: f64, hi: f64| {
            rules.get(i).is_none_or(|r| r.min.is_none_or(|m| m <= hi || same(m, hi)) && r.max.is_none_or(|m| m >= lo || same(m, lo)))
        };
        self.pinned.iter().chain(&self.unused).all(|&(i, p)| reaches(i, p, p))
            && self
                .axes
                .iter()
                .filter(|a| self.narrowed.contains(&a.font_axis))
                .all(|a| reaches(a.font_axis, a.internal.minimum.min(a.internal.maximum), a.internal.minimum.max(a.internal.maximum)))
            && self.cut_ends.iter().all(|&(i, side)| {
                self.axes.iter().find(|a| a.font_axis == i).is_none_or(|a| {
                    let (lo, hi) = a.internal_span();
                    if side < 0.0 { reaches(i, lo, f64::INFINITY) } else { reaches(i, f64::NEG_INFINITY, hi) }
                })
            })
    }
}
