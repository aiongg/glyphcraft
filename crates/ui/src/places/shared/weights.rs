//! The weights of a font as the row at the bottom shows them.
//!
//! A weight is a place on the font's weight axis (or on its first axis when it has no weight), with the other axes at
//! their default. The row has the font's instances there and the masters that are drawn there.

use glyphcraft_engine::interp::instance::master_weights;
use glyphcraft_engine::interp::{Designspace, InterpOptions, Location};
use glyphcraft_model::{Font, axes};

/// Most weights the row shows.
const MAX_WEIGHTS: usize = 40;
/// How far two places on an axis lie apart at least.
const APART: f64 = 1e-6;

/// One weight.
#[derive(Clone, Debug, PartialEq)]
pub struct Weight {
    pub name: String,
    /// Design coordinates, one per axis of the font.
    pub location: Vec<f64>,
    /// The master drawn at this weight; `None` for a weight that is made from its neighbours.
    pub drawn: Option<String>,
    /// Where it lies along the axis, 0 to 1.
    pub along: f32,
    /// The masters it blends out of, with their parts. A drawn weight is its master alone.
    pub blend: Vec<(String, f64)>,
}

impl Weight {
    /// The masters an edit at this weight goes to: those with a part in it.
    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.blend.iter().filter(|(_, part)| part.abs() > 1e-4).map(|(id, _)| id.as_str())
    }

    /// Where this weight stands in another state of the row: by its drawing, else its place on the axes, else its name.
    pub fn again(&self, row: &[Weight]) -> Option<usize> {
        let drawn = || self.drawn.as_ref().and_then(|id| row.iter().position(|w| w.drawn.as_ref() == Some(id)));
        let there = |w: &Weight| {
            let pairs = || w.location.iter().zip(&self.location);
            !w.location.is_empty() && w.location.len() == self.location.len() && pairs().all(|(a, b)| (a - b).abs() < APART)
        };
        drawn().or_else(|| row.iter().position(there)).or_else(|| row.iter().position(|w| w.name == self.name))
    }

    /// The master drawn here, or the one with the largest part in this weight.
    pub fn nearest(&self) -> Option<&str> {
        let most = self.blend.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        self.drawn.as_deref().or(most.map(|(id, _)| id.as_str()))
    }
}

/// The weights of `font`, lightest first, and the one the font starts from. A font without axes has one weight per
/// master.
pub fn of(font: &Font, designspace: Option<&Designspace>) -> (Vec<Weight>, usize) {
    let Some(origin) = axes::origin(font).or(font.masters.first()) else { return (Vec::new(), 0) };
    let axis = font.axes.iter().position(|a| a.tag == "wght").or((!font.axes.is_empty()).then_some(0));
    let Some(axis) = axis else {
        let one = |m: &glyphcraft_model::Master| Weight {
            name: font.master_name(m).to_string(),
            location: Vec::new(),
            drawn: Some(m.id.clone()),
            along: 0.0,
            blend: vec![(m.id.clone(), 1.0)],
        };
        let list: Vec<Weight> = font.masters.iter().take(MAX_WEIGHTS).map(one).collect();
        let start = font.masters.iter().position(|m| m.id == origin.id).unwrap_or(0).min(list.len().saturating_sub(1));
        return (spread(list), start);
    };
    let home: Vec<f64> = (0..font.axes.len()).map(|i| axes::design_value(&origin.location, i)).collect();
    let here = |location: &[f64]| home.iter().enumerate().all(|(i, h)| i == axis || (axes::design_value(location, i) - h).abs() < APART);
    let mut list: Vec<Weight> = Vec::new();
    let mut add = |name: &str, at: f64, drawn: Option<String>| {
        if !at.is_finite() {
            return;
        }
        if let Some(there) = list.iter_mut().find(|w| w.location.get(axis).is_some_and(|v| (v - at).abs() < APART)) {
            there.drawn = there.drawn.take().or(drawn);
            return;
        }
        if list.len() < MAX_WEIGHTS {
            let mut location = home.clone();
            if let Some(v) = location.get_mut(axis) {
                *v = at;
            }
            list.push(Weight { name: name.to_string(), location, drawn, along: 0.0, blend: Vec::new() });
        }
    };
    for instance in font.instances.iter().filter(|i| i.kind.is_none() && here(&i.location)) {
        add(&instance.name, axes::design_value(&instance.location, axis), None);
    }
    for master in font.masters.iter().filter(|m| here(&m.location)) {
        add(font.master_name(master), axes::design_value(&master.location, axis), Some(master.id.clone()));
    }
    let at = |w: &Weight| w.location.get(axis).copied().unwrap_or_default();
    list.sort_by(|a, b| at(a).total_cmp(&at(b)));
    let (low, high) = (list.first().map_or(0.0, at), list.last().map_or(0.0, at));
    for w in &mut list {
        w.along = if high - low > APART { ((at(w) - low) / (high - low)) as f32 } else { 0.0 };
        w.blend = match (&w.drawn, designspace) {
            (Some(id), _) => vec![(id.clone(), 1.0)],
            (None, Some(space)) => master_weights(space, &Location(w.location.clone()), &InterpOptions::default()).unwrap_or_default(),
            (None, None) => Vec::new(),
        };
    }
    // A weight that cannot be made from the masters is not offered.
    list.retain(|w| !w.blend.is_empty());
    let start = list.iter().position(|w| w.drawn.as_deref() == Some(origin.id.as_str())).unwrap_or(0);
    (list, start)
}

/// Spreads weights without an axis evenly.
fn spread(mut list: Vec<Weight>) -> Vec<Weight> {
    let last = list.len().saturating_sub(1).max(1) as f32;
    for (i, w) in list.iter_mut().enumerate() {
        w.along = i as f32 / last;
    }
    list
}
