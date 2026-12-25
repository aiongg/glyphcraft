//! What a variable-font compile needs to know beyond the code ([`FeaVariations`], which
//! `glyphcraft_features::var_info` implements), and its adapter to fea-rs's `VariationInfo`.
//!
//! The adapter follows fontc's `FeaVariationInfo` (`fontbe/src/features.rs`, Apache-2.0, see
//! `NOTICE`): axes with a user-to-design converter, so fea-rs normalises condition sets and
//! variable values through the axis mapping; values resolved into a default plus deltas by the
//! implementation; number values asked for at every master location.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use fontdrasil::coords::{CoordConverter, DesignCoord, NormalizedCoord, NormalizedLocation, UserCoord};
use write_fonts_052::tables::variations::VariationRegion;
use write_fonts_052::types::F2Dot14;

use crate::lift::{Coordinate, Coordinates, Scalar, Unit};
use crate::{Diagnostic, MAX_AXES, MAX_DELTAS, MAX_LOCATIONS, Metric, Severity, Tag};

/// One axis of the variable font, in user coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub tag: Tag,
    pub name: String,
    pub min: f64,
    pub default: f64,
    pub max: f64,
    pub hidden: bool,
    /// The axis mapping as (user, design) pairs in increasing order; empty when design
    /// coordinates equal user coordinates.
    pub mapping: Vec<(f64, f64)>,
}

/// A point in the design space: a normalised coordinate (-1 to 1) per axis tag. Axes not listed
/// are at their default (0).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Location(pub Vec<(Tag, f64)>);

/// The variable font's axes, masters and number values, and the step that turns per-location
/// values into a default plus deltas. Implementations must give finite numbers and keep within
/// [`crate::MAX_AXES`] and [`crate::MAX_LOCATIONS`]; the compile checks both and refuses more.
/// `Sync`: the compile runs on its own thread.
pub trait FeaVariations: Sync {
    /// The axes in `fvar` order.
    fn axes(&self) -> &[Axis];

    /// The masters' locations, normalised.
    fn master_locations(&self) -> &[Location];

    /// The number value `name` at `location` (a master's location), or `None` when the font
    /// has no number of that name. fea-rs asks for each master location in turn.
    fn number_value(&self, name: &str, location: &Location) -> Option<f64>;

    /// One value per location (the masters', or the locations a `(axis=coord:value …)` scalar
    /// names) turned into the default location's value plus deltas, rounded to font units. An
    /// error is a message for the user (values that cannot be interpolated, a location outside
    /// the axes).
    fn resolve(&self, values: &[(Location, f64)]) -> Result<Metric, String>;

    /// The design the code is written for, where the font holds only a part of it.
    fn part(&self) -> Option<Part<'_>> {
        None
    }
}

/// The design of which a variable font holds a part. The code's variable values and condition sets mean the design; the font
/// gets of them what lies in its own axes.
pub struct Part<'a> {
    /// The axes of the design, those the font does not have among them. A value of the code can be meant in one of several
    /// designs (all masters, or those the font keeps): it is read in the first that can take it. Only their axes and
    /// [`FeaVariations::resolve`] are used.
    pub designs: Vec<&'a dyn FeaVariations>,
    /// The design's axes that the font does not have, each with the design coordinate it stands still at.
    pub pinned: &'a [(Tag, f64)],
}

/// A static font made at a location of a variable design: the design's axes, and the location
/// as a design coordinate per axis tag (axes not listed are at their default). The code's
/// variable values and `variation` blocks give the static font what the variable font has there.
#[derive(Clone, Copy)]
pub struct Instance<'a> {
    pub variations: &'a dyn FeaVariations,
    pub design: &'a [(Tag, f64)],
}

/// Why fea-rs could not resolve a variable value; the text reaches the user.
#[derive(Debug)]
pub(crate) struct VariationError(pub(crate) String);

impl std::fmt::Display for VariationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for VariationError {}

/// fea-rs's view of the variable font: the axes and masters of a [`FeaVariations`], or, for a
/// variable font compiled without one, the generated values' axis tags alone (fea-rs then
/// builds their deltas into the `GDEF` variation store, and any variable syntax in the code is
/// refused as unknown axes).
pub(crate) struct Info<'a> {
    tags: Vec<Tag>,
    axes: Vec<fontdrasil::types::Axis>,
    /// Per axis: its design values fall as its user values rise, so its converter counts them negated ([`fea_axis`]).
    falls: Vec<bool>,
    masters: Vec<NormalizedLocation>,
    source: Option<&'a dyn FeaVariations>,
    /// The designs and pinned axes of a [`Part`]; empty for a whole design.
    designs: Vec<Info<'a>>,
    pinned: &'a [(Tag, f64)],
}

/// What a font that holds a part of a design keeps of a condition of the design.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kept {
    /// It names no axis of the design, or a place past its range.
    Unknown,
    Nowhere,
    Everywhere,
    /// The user values between which it holds.
    Between(f64, f64),
}

impl<'a> Info<'a> {
    /// `None` for a static font. Refuses axes and masters beyond the limits, coordinates that are
    /// not finite and mappings that cannot be inverted.
    pub(crate) fn new(source: Option<&'a dyn FeaVariations>, generated_axes: &[Tag]) -> Result<Option<Self>, Diagnostic> {
        let refuse = |m: String| Diagnostic::request(Severity::Error, m);
        let Some(source) = source else {
            if generated_axes.is_empty() {
                return Ok(None);
            }
            if generated_axes.len() > MAX_AXES {
                return Err(refuse(format!("a variable font may have at most {MAX_AXES} axes")));
            }
            return Ok(Some(Self {
                tags: generated_axes.to_vec(),
                axes: Vec::new(),
                falls: Vec::new(),
                masters: Vec::new(),
                source: None,
                designs: Vec::new(),
                pinned: &[],
            }));
        };
        let given = source.axes();
        if given.is_empty() || given.len() > MAX_AXES {
            return Err(refuse(format!("a variable font needs between 1 and {MAX_AXES} axes")));
        }
        let mut tags = Vec::with_capacity(given.len());
        let mut axes = Vec::with_capacity(given.len());
        let mut falls = Vec::with_capacity(given.len());
        for axis in given {
            if tags.contains(&axis.tag) {
                return Err(refuse(format!("the axis `{}` is listed twice", axis.tag)));
            }
            tags.push(axis.tag);
            let (axis, down) = fea_axis(axis).map_err(|m| refuse(format!("the axis `{}` cannot be used: {m}", axis.tag)))?;
            axes.push(axis);
            falls.push(down);
        }
        let locations = source.master_locations();
        if locations.len() > MAX_LOCATIONS {
            return Err(refuse(format!("a variable font may have at most {MAX_LOCATIONS} masters")));
        }
        let masters = locations.iter().map(|l| normalized(&tags, l)).collect::<Result<Vec<_>, _>>().map_err(refuse)?;
        let (mut designs, mut pinned): (Vec<Self>, &[(Tag, f64)]) = (Vec::new(), &[]);
        if let Some(part) = source.part() {
            pinned = part.pinned;
            for design in part.designs {
                designs.extend(Self::new(Some(design), &[])?);
            }
        }
        Ok(Some(Self { tags, axes, falls, masters, source: Some(source), designs, pinned }))
    }

    /// The axis tags in `fvar` order.
    pub(crate) fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// Whether the font holds only a part of the design the code is written for ([`Part`]).
    pub(crate) fn is_part(&self) -> bool {
        !self.designs.is_empty()
    }

    fn axis_named(&self, tag: Tag) -> Option<&fontdrasil::types::Axis> {
        self.axes.iter().find(|a| a.tag == tag)
    }

    /// The first axis of the font that has a range, with its ends.
    pub(crate) fn ranged_axis(&self) -> Option<(Tag, f64, f64)> {
        self.axes.iter().map(|a| (a.tag, a.min.to_f64(), a.max.to_f64())).find(|(_, min, max)| min < max)
    }

    /// The design coordinate of the user value `user` on the axis `tag`.
    fn user_to_design(&self, tag: Tag, user: f64) -> Option<f64> {
        let axis = self.axis_named(tag)?;
        Some(self.converter_design(tag, UserCoord::new(user).to_design(&axis.converter).to_f64()))
    }

    /// What the font keeps of the condition that the axis `tag` lies between the user values `low` and `high` of the design. The
    /// design coordinates decide: an axis without a range in the font may count its user values otherwise.
    pub(crate) fn kept(&self, tag: Tag, low: f64, high: f64) -> Kept {
        let within = |a: &fontdrasil::types::Axis| low >= a.min.to_f64() && high <= a.max.to_f64();
        let Some(design) = self.designs.iter().find(|d| d.axis_named(tag).is_some_and(within)) else { return Kept::Unknown };
        if low > high {
            return Kept::Nowhere;
        }
        let own = self.axis_named(tag).map(|a| (a.min.to_f64(), a.max.to_f64()));
        let ends = match own {
            Some((min, max)) => self.user_to_design(tag, min).zip(self.user_to_design(tag, max)),
            None => self.pinned.iter().find(|(t, _)| *t == tag).map(|(_, at)| (*at, *at)),
        };
        let limits = design.user_to_design(tag, low).zip(design.user_to_design(tag, high));
        let (Some((first, last)), Some((from, to))) = (ends, limits) else { return Kept::Unknown };
        // Turned to rise with the user values.
        let falls = design.falls.iter().zip(&design.tags).any(|(f, t)| *t == tag && *f);
        let [first, last, from, to] = [first, last, from, to].map(|v| if falls { -v } else { v });
        let slack = 1e-9 * (1.0 + first.abs().max(last.abs()));
        if from > last + slack || to < first - slack {
            return Kept::Nowhere;
        }
        let (all_below, all_above) = (from <= first + slack, to >= last - slack);
        match own {
            Some((min, max)) if !(all_below && all_above) => Kept::Between(if all_below { min } else { low }, if all_above { max } else { high }),
            _ => Kept::Everywhere,
        }
    }

    /// The place of the font's normalized coordinate `n` on the axis `axis` in `design`, normalized there.
    fn in_design(&self, design: &Info, axis: &fontdrasil::types::Axis, n: f64) -> Option<f64> {
        let own = self.converter_design(axis.tag, NormalizedCoord::new(n).to_design(&axis.converter).to_f64());
        design.normalized_design(axis.tag, own)
    }

    /// The design coordinate `v` normalized, within -1 to 1.
    fn normalized_design(&self, tag: Tag, v: f64) -> Option<f64> {
        let axis = self.axis_named(tag)?;
        Some(DesignCoord::new(self.converter_design(tag, v)).to_normalized(&axis.converter).to_f64().clamp(-1.0, 1.0))
    }

    /// `scalar`, whose locations mean the design, over the font's own axes: its value at the ends and the default of every axis
    /// it varies on, and wherever it changes its slope between them, for axes it varies on together in every combination. The font
    /// interpolates between those as the design does, but for rounding. As it is for the font of a whole design, and where it is
    /// given in the font's coordinates.
    pub(crate) fn native<'s>(&self, scalar: &'s Scalar) -> Result<Cow<'s, Scalar>, String> {
        let own = scalar.values.iter().any(|(location, _)| location.iter().any(|c| c.unit == Unit::Font));
        if self.designs.is_empty() || own {
            return Ok(Cow::Borrowed(scalar));
        }
        let mut refused = None;
        let mut read = None;
        for design in &self.designs {
            match design.resolve_scalar(scalar) {
                Ok(metric) => {
                    read = Some((design, metric));
                    break;
                }
                Err(why) => refused = refused.or(Some(why)),
            }
        }
        let Some((design, metric)) = read else { return Err(refused.unwrap_or_default()) };

        // Where the design stands on the axes the font does not have.
        let still: Vec<(Tag, f64)> = self.pinned.iter().filter_map(|(tag, at)| Some((*tag, design.normalized_design(*tag, *at)?))).collect();
        // The axes of the font it varies on, each with the points where its slope can change.
        let mut varying: Vec<(&fontdrasil::types::Axis, Vec<f64>)> = Vec::new();
        for axis in &self.axes {
            let tents = || metric.deltas.iter().flat_map(|(region, _)| &region.0).filter(|a| a.axis == axis.tag && a.peak != 0.0);
            if tents().next().is_none() {
                continue;
            }
            let mut points = vec![0.0];
            points.extend((axis.min < axis.default).then_some(-1.0));
            points.extend((axis.max > axis.default).then_some(1.0));
            for v in tents().flat_map(|a| [a.start, a.peak, a.end]) {
                let Some(there) = design.axis_named(axis.tag) else { continue };
                let place = design.converter_design(axis.tag, NormalizedCoord::new(v).to_design(&there.converter).to_f64());
                let n = DesignCoord::new(self.converter_design(axis.tag, place)).to_normalized(&axis.converter).to_f2dot14().to_f64();
                if n.abs() < 1.0 && points.iter().all(|p| *p != n) && points.contains(&n.signum()) {
                    points.push(n);
                }
            }
            varying.push((axis, points));
        }
        // The axes that some region varies on together. The value is a sum over them, so axes that never meet need no location
        // that names both.
        let mut together: Vec<Vec<usize>> = Vec::with_capacity(metric.deltas.len());
        for (region, _) in &metric.deltas {
            let on = |(axis, points): &(&fontdrasil::types::Axis, Vec<f64>)| {
                points.len() > 1 && region.0.iter().any(|a| a.axis == axis.tag && a.peak != 0.0)
            };
            together.push(varying.iter().enumerate().filter_map(|(i, v)| on(v).then_some(i)).collect());
        }
        together.sort_unstable();
        together.dedup();
        let too_many = || format!("a variable value has more than {} locations in this part of the design", crate::lift::MAX_SCALAR_LOCATIONS);
        // The places: a point beside the default for some of the axes. The default stands first.
        let mut places: Vec<Vec<(usize, f64)>> = vec![Vec::new()];
        let mut seen: HashSet<Vec<(usize, u64)>> = HashSet::from([Vec::new()]);
        for axes in &together {
            let mut grid: Vec<Vec<(usize, f64)>> = vec![Vec::new()];
            for i in axes {
                let points = varying.get(*i).map(|(_, points)| points.as_slice()).unwrap_or_default();
                if grid.len().saturating_mul(points.len()) > crate::lift::MAX_SCALAR_LOCATIONS {
                    return Err(too_many());
                }
                let mut next = Vec::with_capacity(grid.len().saturating_mul(points.len()));
                for place in &grid {
                    for n in points {
                        let mut place = place.clone();
                        place.extend((*n != 0.0).then_some((*i, *n)));
                        next.push(place);
                    }
                }
                grid = next;
            }
            for place in grid {
                if seen.insert(place.iter().map(|(i, n)| (*i, n.to_bits())).collect()) {
                    places.push(place);
                }
            }
            if places.len() > crate::lift::MAX_SCALAR_LOCATIONS {
                return Err(too_many());
            }
        }
        let value = |place: Vec<(usize, f64)>| {
            let coordinate = |(i, n): &(usize, f64)| Some(Coordinate { tag: varying.get(*i)?.0.tag, value: *n, unit: Unit::Font, nudge: 0 });
            let location: Coordinates = place.iter().filter_map(coordinate).collect();
            // The place in the design, whose default can be another one.
            let mut there = still.clone();
            for (i, (axis, _)) in varying.iter().enumerate() {
                let n = place.iter().find(|(on, _)| *on == i).map_or(0.0, |(_, n)| *n);
                there.extend(self.in_design(design, axis, n).map(|v| (axis.tag, v)));
            }
            (location, metric.at(&there))
        };
        let mut values: Vec<(Coordinates, i16)> = places.into_iter().map(value).collect();
        if values.iter().all(|(_, v)| values.first().is_some_and(|(_, first)| first == v)) {
            values.truncate(1);
        }
        Ok(Cow::Owned(Scalar { values }))
    }

    /// The conditions of `block` as fea-rs writes them, without those on an axis the font does not have.
    pub(crate) fn block(&self, block: &crate::ConditionBlock) -> crate::overlap::Block {
        let mut regions: Vec<crate::overlap::Region> = Vec::with_capacity(block.regions.len());
        let mut known: HashMap<crate::overlap::Region, usize> = HashMap::new();
        // The index each region gets. Behind a region with the same conditions one never holds first.
        let mut places: Vec<Option<usize>> = Vec::with_capacity(block.regions.len());
        for ranges in &block.regions {
            let new = self.region(ranges).filter(|region| !known.contains_key(region));
            places.push(new.map(|region| {
                let at = regions.len();
                known.insert(region.clone(), at);
                regions.push(region);
                at
            }));
        }
        let place = |i: &usize| places.get(*i).copied().flatten();
        let languages = block.languages.iter().map(|l| (l.script, l.language, l.regions.iter().filter_map(place).collect())).collect();
        crate::overlap::Block { feature: block.feature, regions, languages }
    }

    fn region(&self, ranges: &[(Tag, f64, f64)]) -> Option<crate::overlap::Region> {
        let mut out = Vec::with_capacity(ranges.len());
        for (tag, min, max) in ranges {
            let index = self.tags.iter().position(|t| t == tag)?;
            let converter = &self.axes.get(index)?.converter;
            let bits = |v: f64| UserCoord::new(v).to_normalized(converter).to_f2dot14().to_bits();
            out.push((u16::try_from(index).ok()?, bits(*min), bits(*max)));
        }
        out.sort_unstable();
        Some(out)
    }

    fn source(&self) -> Result<&'a dyn FeaVariations, VariationError> {
        self.source.ok_or_else(|| VariationError("variable values need the font's axes".into()))
    }

    /// `location` as a coordinate per axis, in `fvar` order.
    pub(crate) fn coordinates(&self, location: &Location) -> Vec<F2Dot14> {
        let at = |tag: &Tag| location.0.iter().find(|(t, _)| t == tag).map_or(0.0, |(_, v)| *v);
        self.tags.iter().map(|tag| NormalizedCoord::new(at(tag)).to_f2dot14()).collect()
    }

    /// Whether an axis has design values that fall as its user values rise.
    pub(crate) fn any_falls(&self) -> bool {
        self.falls.contains(&true)
    }

    /// The design coordinate `v` of the axis `tag` as its converter, and so fea-rs, reads it.
    pub(crate) fn converter_design(&self, tag: Tag, v: f64) -> f64 {
        let down = self.tags.iter().zip(&self.falls).any(|(t, falls)| *t == tag && *falls);
        if down { -v } else { v }
    }

    /// `design` (a design coordinate per axis tag) normalised, a coordinate past the end of its
    /// axis moved to the end, as a variable font reads it; tags the font has no axis for and
    /// coordinates that are not finite are left out.
    pub(crate) fn normalize_design(&self, design: &[(Tag, f64)]) -> Location {
        let mut out = Vec::new();
        for axis in &self.axes {
            let Some((_, v)) = design.iter().find(|(t, v)| *t == axis.tag && v.is_finite()) else { continue };
            let n = DesignCoord::new(self.converter_design(axis.tag, *v)).to_normalized(&axis.converter).to_f64().clamp(-1.0, 1.0);
            if n != 0.0 {
                out.push((axis.tag, n));
            }
        }
        Location(out)
    }

    /// The normalised coordinate `c` stands for, its nudge counted on the F2Dot14 grid.
    pub(crate) fn normalize(&self, c: &Coordinate) -> Result<f64, String> {
        /// The steps of an F2Dot14 number in one unit.
        const STEPS: f64 = 16_384.0;
        let axis = self.axes.iter().find(|a| a.tag == c.tag).ok_or_else(|| format!("the font has no axis `{}`", c.tag))?;
        let n = match c.unit {
            Unit::User => UserCoord::new(c.value).to_normalized(&axis.converter),
            Unit::Design => DesignCoord::new(self.converter_design(c.tag, c.value)).to_normalized(&axis.converter),
            Unit::Normalized => NormalizedCoord::new(c.value),
            // Only written for a part of a design.
            Unit::Font if self.designs.is_empty() => return Err(format!("the coordinate on the axis `{}` has no known unit", c.tag)),
            Unit::Font => NormalizedCoord::new(c.value),
        }
        .to_f64();
        if c.nudge == 0 {
            return Ok(n);
        }
        let nudged = ((n * STEPS).round() + f64::from(c.nudge)) / STEPS;
        if !(-1.0..=1.0).contains(&nudged) {
            return Err(format!("a location on the axis `{}` is moved past the end of the axis", c.tag));
        }
        Ok(nudged)
    }

    /// A variable value as written, turned into a default plus deltas. Of two values at one
    /// location the later holds, as fea-rs reads the values it resolves itself.
    pub(crate) fn resolve_scalar(&self, scalar: &Scalar) -> Result<Metric, String> {
        let source = self.source().map_err(|e| e.0)?;
        let native = self.native(scalar)?;
        let scalar: &Scalar = &native;
        let mut values: Vec<(Location, f64)> = Vec::with_capacity(scalar.values.len());
        for (coordinates, value) in &scalar.values {
            let mut at = Vec::with_capacity(coordinates.len());
            for c in coordinates {
                let n = self.normalize(c)?;
                if n != 0.0 {
                    at.push((c.tag, n));
                }
            }
            at.sort_by_key(|(t, _)| self.tags.iter().position(|x| x == t));
            let at = Location(at);
            match values.iter_mut().find(|(l, _)| *l == at) {
                Some((_, v)) => *v = f64::from(*value),
                None => values.push((at, f64::from(*value))),
            }
        }
        let metric = source.resolve(&values)?;
        if metric.deltas.len() > MAX_DELTAS {
            return Err(format!("a variable value has more than {MAX_DELTAS} deltas"));
        }
        Ok(metric)
    }
}

/// The fea-rs axis of `axis`: its user range and a converter through its mapping, so that a user value normalises to what
/// the font's `fvar` and `avar` give for it. The converter puts the lowest design value at -1, which has to be the axis's
/// minimum: where the design values fall as the user values rise it has them negated, and the second value is true.
fn fea_axis(axis: &Axis) -> Result<(fontdrasil::types::Axis, bool), String> {
    let (min, default, max) = (axis.min, axis.default, axis.max);
    if ![min, default, max].iter().all(|v| v.is_finite()) || !(min <= default && default <= max) {
        return Err("its minimum, default and maximum are not in order".into());
    }
    let (converter, falls) = if axis.mapping.is_empty() {
        (CoordConverter::unmapped(UserCoord::new(min), UserCoord::new(default), UserCoord::new(max)), false)
    } else {
        if axis.mapping.len() > MAX_LOCATIONS || axis.mapping.iter().any(|(u, d)| !u.is_finite() || !d.is_finite()) {
            return Err("its mapping is not a list of finite points".into());
        }
        // The ends and the default are mapping points, and none lies outside: the design range is that of the axis.
        let mut points = axis.mapping.clone();
        for user in [min, default, max] {
            if !points.iter().any(|(u, _)| *u == user) {
                points.push((user, piecewise(&axis.mapping, user)));
            }
        }
        points.retain(|(u, _)| (min..=max).contains(u));
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        points.dedup_by(|a, b| a.0 == b.0);
        let default_idx = points.iter().position(|(u, _)| *u == default).unwrap_or(0);
        let falls = points.first().zip(points.last()).is_some_and(|(first, last)| last.1 < first.1);
        let origin = points.get(default_idx).map_or(0.0, |p| p.1);
        // A map in rounded numbers leads only nearly to the origin, and the difference would be a side of the axis.
        let design = |d: f64| if (d - origin).abs() <= 1e-9 * (1.0 + d.abs().max(origin.abs())) { origin } else { d };
        let turned = |d: f64| if falls { -design(d) } else { design(d) };
        let pairs = points.iter().map(|(u, d)| (UserCoord::new(*u), DesignCoord::new(turned(*d)))).collect();
        (CoordConverter::new(pairs, default_idx).map_err(|e| e.to_string())?, falls)
    };
    let axis = fontdrasil::types::Axis {
        name: axis.name.clone(),
        tag: axis.tag,
        min: UserCoord::new(min),
        default: UserCoord::new(default),
        max: UserCoord::new(max),
        hidden: axis.hidden,
        converter,
        localized_names: HashMap::new(),
    };
    Ok((axis, falls))
}

/// `x` through the piecewise linear map `points` (sorted by input), shifted by the nearest end's offset past the ends, as
/// fontTools' `piecewiseLinearMap` and fontdrasil's converters do.
fn piecewise(points: &[(f64, f64)], x: f64) -> f64 {
    let mut previous: Option<(f64, f64)> = None;
    for &(px, py) in points {
        if x <= px {
            return match previous {
                Some((qx, qy)) if px > qx => qy + (py - qy) * (x - qx) / (px - qx),
                _ => py + (x - px),
            };
        }
        previous = Some((px, py));
    }
    previous.map_or(x, |(px, py)| py + (x - px))
}

/// `location` with every axis of `tags` listed, in `tags` order.
fn normalized(tags: &[Tag], location: &Location) -> Result<NormalizedLocation, String> {
    let mut out = NormalizedLocation::new();
    for tag in tags {
        let value = location.0.iter().find(|(t, _)| t == tag).map_or(0.0, |(_, v)| *v);
        if !value.is_finite() || !(-1.0..=1.0).contains(&value) {
            return Err(format!("a master's location on `{tag}` is outside -1 to 1"));
        }
        out.insert(*tag, NormalizedCoord::new(value));
    }
    Ok(out)
}

impl fea_rs::compile::VariationInfo for Info<'_> {
    type Error = VariationError;

    fn axis_count(&self) -> u16 {
        u16::try_from(self.tags.len()).unwrap_or(u16::MAX)
    }

    fn axis(&self, tag: Tag) -> Option<(usize, &fontdrasil::types::Axis)> {
        self.axes.iter().enumerate().find(|(_, a)| a.tag == tag)
    }

    fn resolve_variable_metric(&self, locations: &HashMap<NormalizedLocation, i16>) -> Result<(i16, Vec<(VariationRegion, i16)>), VariationError> {
        let source = self.source()?;
        if locations.len() > MAX_LOCATIONS {
            return Err(VariationError(format!("a variable value may list at most {MAX_LOCATIONS} locations")));
        }
        let mut values: Vec<(Location, f64)> = locations
            .iter()
            .map(|(loc, v)| {
                let coords = self.tags.iter().filter_map(|t| Some((*t, loc.get(*t)?.to_f64()))).filter(|(_, c)| *c != 0.0).collect();
                (Location(coords), f64::from(*v))
            })
            .collect();
        // The map's order is random; the model's result must not depend on it.
        values.sort_by(|a, b| {
            let key = |l: &Location| self.tags.iter().map(|t| l.0.iter().find(|(x, _)| x == t).map_or(0.0, |(_, v)| *v)).collect::<Vec<_>>();
            key(&a.0).partial_cmp(&key(&b.0)).unwrap_or(std::cmp::Ordering::Equal)
        });
        let metric = source.resolve(&values).map_err(VariationError)?;
        if metric.deltas.len() > MAX_DELTAS {
            return Err(VariationError(format!("a variable value has more than {MAX_DELTAS} deltas")));
        }
        let deltas = match crate::provider::deltas(&metric, &self.tags) {
            Some(write_fonts_052::tables::layout::builders::DeviceOrDeltas::Deltas(d)) => d,
            _ => Vec::new(),
        };
        Ok((metric.default, deltas))
    }

    fn resolve_glyphs_number_value(&self, name: &str) -> Result<HashMap<NormalizedLocation, f64>, VariationError> {
        let source = self.source()?;
        let mut out = HashMap::with_capacity(self.masters.len());
        let mut known = false;
        for (location, master) in source.master_locations().iter().zip(&self.masters) {
            let value = source.number_value(name, location);
            known |= value.is_some();
            out.insert(master.clone(), value.filter(|v| v.is_finite()).unwrap_or(0.0));
        }
        if !known {
            return Err(VariationError(format!("the font has no number value `{name}`")));
        }
        Ok(out)
    }
}
