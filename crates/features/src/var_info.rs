//! The variable font as the feature compiler sees it (M9.12): [`glyphcraft_fea::FeaVariations`]
//! over the font's axes (external ranges and their maps), the variable layout's masters and the
//! masters' number values.
//!
//! Rows: the `fea.var.*` rows of `spec/inventory/12b-feature-language.toml`,
//! `token.numberValue.variable`.
//!
//! Values over the masters' locations resolve through the layout's own model, so the code's
//! variable values and the generated kerning and marks get the same rounding and share one
//! variation store. A value over other locations (a scalar that names fewer or more locations)
//! gets a model of its own, cached by its set of locations.

use std::sync::Mutex;

use glyphcraft_fea::{Axis, FeaVariations, Location, Metric, Part};
use glyphcraft_model::Font;

use crate::FeatureError;
use crate::fea_variable::{FeatureAxes, FeatureAxis};
use crate::target::TargetValues;
use crate::var_layout::{VarLayout, VarMaster};

/// Most models built for values over other locations than the masters'; past it, each such
/// value builds its model again.
pub const MAX_CACHED_MODELS: usize = 64;

/// The location of a static font of a design with axes, for [`glyphcraft_fea::Instance`].
pub struct StaticLocation {
    variations: VariableFeatures,
    design: Vec<(glyphcraft_fea::Tag, f64)>,
}

/// Hashes the axes and the location: what a compile reads of them.
impl std::hash::Hash for StaticLocation {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        for (axis, (_, at)) in self.variations.axes.iter().zip(&self.design) {
            state.write(&axis.tag.to_be_bytes());
            let map = axis.mapping.iter().flat_map(|(user, design)| [*user, *design]);
            for v in [axis.min, axis.default, axis.max, *at].into_iter().chain(map) {
                state.write_u64(v.to_bits());
            }
            state.write_usize(axis.mapping.len());
        }
    }
}

impl StaticLocation {
    /// The design coordinates `location`, parallel to the axes of `axes` (a missing one is the
    /// axis origin). `None` without axes, or with axes a variable font cannot have.
    pub fn new(axes: &FeatureAxes, location: &[f64]) -> Option<Self> {
        if axes.axes.is_empty() {
            return None;
        }
        let variations = VariableFeatures::for_axes(axes).ok()?;
        let origins = axes.axes.iter().map(|a| a.internal.default);
        let design = variations
            .axes
            .iter()
            .zip(origins)
            .enumerate()
            .map(|(i, (axis, origin))| (axis.tag, location.get(i).copied().unwrap_or(origin)))
            .collect();
        Some(Self { variations, design })
    }

    /// The location `values`' target is made at.
    pub fn of_target(values: &dyn TargetValues) -> Option<Self> {
        Self::new(&values.feature_axes(), &values.location())
    }

    /// What a compile of the static font's code takes as its location.
    pub fn instance(&self) -> glyphcraft_fea::Instance<'_> {
        glyphcraft_fea::Instance { variations: &self.variations, design: &self.design }
    }
}

/// [`FeaVariations`] for a variable font compile.
pub struct VariableFeatures {
    axes: Vec<Axis>,
    locations: Vec<Location>,
    /// Per master in [`Self::locations`] order: the number values by name.
    numbers: Vec<Vec<(String, f64)>>,
    layout: VarLayout,
    models: Mutex<Vec<(Vec<Vec<f64>>, VarLayout)>>,
    part: Option<PartOfDesign>,
}

/// The design of which the variable font holds a part ([`crate::fea_variable::DesignPart`]).
struct PartOfDesign {
    designs: Vec<VariableFeatures>,
    pinned: Vec<(glyphcraft_fea::Tag, f64)>,
}

impl VariableFeatures {
    /// The variable font of `font` whose masters and axes `layout` holds, with the ranges `feature_axes` has for them. Refused:
    /// an axis of the layout the font does not have, a master the font does not have.
    pub fn new(font: &Font, layout: &VarLayout, feature_axes: &FeatureAxes) -> Result<Self, FeatureError> {
        let bad = |m: String| FeatureError::Unsupported(format!("the variable feature code cannot be compiled: {m}"));
        let axes = layout
            .axes()
            .iter()
            .map(|tag| {
                let text = tag.to_string();
                let a = feature_axes.axes.iter().find(|a| a.tag == text.trim_end()).ok_or_else(|| bad(format!("the font has no axis `{text}`")))?;
                Ok(Axis {
                    tag: *tag,
                    name: a.name.clone(),
                    min: a.external.minimum,
                    default: a.external.default,
                    max: a.external.maximum,
                    hidden: false,
                    mapping: a.map.clone(),
                })
            })
            .collect::<Result<Vec<_>, FeatureError>>()?;
        let mut locations = Vec::with_capacity(layout.masters().len());
        let mut numbers = Vec::with_capacity(layout.masters().len());
        for m in layout.masters() {
            let master = font.masters.iter().find(|x| x.id == m.id).ok_or_else(|| bad(format!("the font has no master `{}`", m.id)))?;
            locations.push(Location(layout.axes().iter().copied().zip(m.location.iter().copied()).filter(|(_, v)| *v != 0.0).collect()));
            // A master that stores fewer values than the font has names reads zero for the
            // others, as the static targets read them.
            numbers.push(
                font.numbers
                    .iter()
                    .enumerate()
                    .map(|(i, n)| (n.name.clone(), master.number_values.get(i).copied().filter(|v| v.is_finite()).unwrap_or(0.0)))
                    .collect(),
            );
        }
        let part = match &feature_axes.part {
            Some(part) => {
                let design = |axes: &Vec<FeatureAxis>| Self::for_axes(&FeatureAxes { axes: axes.clone(), ..FeatureAxes::default() });
                let pin = |(i, at): &(usize, f64)| Some((axis_tag(&feature_axes.axes.get(*i)?.tag)?, *at));
                Some(PartOfDesign {
                    designs: part.designs.iter().map(design).collect::<Result<_, _>>()?,
                    pinned: part.pinned.iter().filter_map(pin).collect(),
                })
            }
            None => None,
        };
        Ok(Self { axes, locations, numbers, layout: layout.clone(), models: Mutex::new(Vec::new()), part })
    }

    /// The axes of `axes` with the origin as the one master: what a static font made at one
    /// location of the design reads the code's variable values and condition sets with (each
    /// value through a model of its own locations; H.fea.1, P12.layout.1).
    pub fn for_axes(axes: &FeatureAxes) -> Result<Self, FeatureError> {
        let bad = |m: String| FeatureError::Unsupported(format!("the variable feature code cannot be compiled: {m}"));
        let list = axes
            .axes
            .iter()
            .map(|a| {
                let tag = axis_tag(&a.tag).ok_or_else(|| bad(format!("`{}` is not an axis tag", a.tag)))?;
                Ok(Axis {
                    tag,
                    name: a.name.clone(),
                    min: a.external.minimum,
                    default: a.external.default,
                    max: a.external.maximum,
                    hidden: false,
                    mapping: a.map.clone(),
                })
            })
            .collect::<Result<Vec<_>, FeatureError>>()?;
        let tags: Vec<glyphcraft_fea::Tag> = list.iter().map(|a| a.tag).collect();
        let origin = VarMaster { id: "origin".into(), location: vec![0.0; tags.len()] };
        let layout = VarLayout::new(tags, vec![origin])?;
        Ok(Self { axes: list, locations: vec![Location::default()], numbers: vec![Vec::new()], layout, models: Mutex::new(Vec::new()), part: None })
    }

    /// `location` as one coordinate per axis, in `fvar` order.
    fn coordinates(&self, location: &Location) -> Vec<f64> {
        self.layout.axes().iter().map(|t| location.0.iter().find(|(x, _)| x == t).map_or(0.0, |(_, v)| *v)).collect()
    }

    /// The value `values` give at each of `layout`'s masters, or `None` when one is missing.
    fn resolve_with(layout: &VarLayout, points: &[(Vec<f64>, f64)]) -> Result<Metric, String> {
        let column: Option<Vec<Vec<f64>>> =
            layout.masters().iter().map(|m| points.iter().find(|(l, _)| *l == m.location).map(|(_, v)| vec![*v])).collect();
        let column = column.ok_or("a location of the value is not a master's")?;
        let resolved = layout.resolve(&column).map_err(|e| e.to_string())?;
        resolved.first().map(|v| layout.metric(v)).ok_or_else(|| "the value has no locations".to_string())
    }
}

/// `tag` padded with spaces.
fn axis_tag(tag: &str) -> Option<glyphcraft_fea::Tag> {
    let mut bytes = [b' '; 4];
    for (to, from) in bytes.iter_mut().zip(tag.bytes()) {
        *to = from;
    }
    glyphcraft_fea::Tag::new_checked(&bytes).ok()
}

impl FeaVariations for VariableFeatures {
    fn axes(&self) -> &[Axis] {
        &self.axes
    }

    fn master_locations(&self) -> &[Location] {
        &self.locations
    }

    fn part(&self) -> Option<Part<'_>> {
        let part = self.part.as_ref()?;
        Some(Part { designs: part.designs.iter().map(|d| d as &dyn FeaVariations).collect(), pinned: &part.pinned })
    }

    fn number_value(&self, name: &str, location: &Location) -> Option<f64> {
        let index = self.locations.iter().position(|l| l == location)?;
        self.numbers.get(index)?.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
    }

    fn resolve(&self, values: &[(Location, f64)]) -> Result<Metric, String> {
        let mut points: Vec<(Vec<f64>, f64)> = Vec::with_capacity(values.len());
        for (location, value) in values {
            let coords = self.coordinates(location);
            if !value.is_finite() || coords.iter().any(|c| !c.is_finite() || !(-1.0..=1.0).contains(c)) {
                return Err("a variable value has a location outside the axes".into());
            }
            if !points.iter().any(|(l, _)| *l == coords) {
                points.push((coords, *value));
            }
        }
        let masters = self.layout.masters();
        if points.len() == masters.len() && masters.iter().all(|m| points.iter().any(|(l, _)| *l == m.location)) {
            return Self::resolve_with(&self.layout, &points);
        }
        // A model over the value's own locations, the origin first.
        let Some(origin) = points.iter().position(|(l, _)| l.iter().all(|c| *c == 0.0)) else {
            return Err("a variable value needs a value at the default location".into());
        };
        points.swap(0, origin);
        let key: Vec<Vec<f64>> = points.iter().map(|(l, _)| l.clone()).collect();
        let mut sorted_key = key.clone();
        sorted_key.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let cached = self.models.lock().ok().and_then(|models| models.iter().find(|(k, _)| *k == sorted_key).map(|(_, l)| l.clone()));
        let layout = match cached {
            Some(layout) => layout,
            None => {
                let masters = key.iter().enumerate().map(|(i, l)| VarMaster { id: format!("location {i}"), location: l.clone() }).collect();
                let layout = VarLayout::new(self.layout.axes().to_vec(), masters).map_err(|e| e.to_string())?;
                if let Ok(mut models) = self.models.lock()
                    && models.len() < MAX_CACHED_MODELS
                {
                    models.push((sorted_key, layout.clone()));
                }
                layout
            }
        };
        Self::resolve_with(&layout, &points)
    }
}
