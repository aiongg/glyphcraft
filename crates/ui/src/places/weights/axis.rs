//! Places on the axis of the row of weights.

use glyphcraft_model::{Layer, axes};
use serde_json::{Map, Value, json};

use crate::places::kit::number;
use crate::places::shared::doc::Doc;
use crate::places::shared::weights::Weight;

/// How far two places lie apart at least, in design units.
pub const APART: f64 = 1e-6;

/// The axis the row of weights stands on.
pub struct Axis {
    /// Its place among the font's axes.
    pub index: usize,
    /// The place the font starts from, on every axis.
    pub home: Vec<f64>,
    /// The lightest and the heaviest drawing.
    pub low: f64,
    pub high: f64,
    /// The drawings of the row: where they lie and their masters, lightest first.
    pub drawn: Vec<(f64, String)>,
    map: axes::Mapping,
}

impl Axis {
    /// `None` for a font without axes.
    pub fn of(doc: &Doc) -> Option<Axis> {
        let font = &doc.font;
        let index = font.axes.iter().position(|a| a.tag == "wght").or((!font.axes.is_empty()).then_some(0))?;
        let home = doc.weights.get(doc.start)?.location.clone();
        home.get(index)?;
        let mut drawn: Vec<(f64, String)> =
            doc.weights.iter().filter_map(|w| Some((w.location.get(index).copied()?, w.drawn.clone()?))).filter(|(v, _)| v.is_finite()).collect();
        drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (low, high) = (drawn.first()?.0, drawn.last()?.0);
        Some(Axis { index, home, low, high, drawn, map: axes::mapping(font, index) })
    }

    /// Where a weight lies.
    pub fn value(&self, weight: &Weight) -> f64 {
        weight.location.get(self.index).copied().unwrap_or_default()
    }

    /// The number a user of the font sees for the place `v`, and back.
    pub fn shown(&self, v: f64) -> f64 {
        self.map.to_user(v)
    }
    pub fn design(&self, shown: f64) -> f64 {
        self.map.to_design(shown)
    }

    /// Whether a place given on every axis lies on the row's line.
    pub fn on_row(&self, location: &[f64]) -> bool {
        self.home.iter().enumerate().all(|(i, home)| i == self.index || (axes::design_value(location, i) - home).abs() < APART)
    }

    /// The place `v` as a weight that nobody named.
    pub fn weight(&self, v: f64) -> Weight {
        let mut location = self.home.clone();
        if let Some(slot) = location.get_mut(self.index) {
            *slot = v;
        }
        let along = if self.high - self.low > APART { ((v - self.low) / (self.high - self.low)) as f32 } else { 0.0 };
        Weight { name: number(self.shown(v).round()), location, drawn: None, along, blend: self.blend(v) }
    }

    /// The drawings on either side of `v`, with their parts.
    fn blend(&self, v: f64) -> Vec<(String, f64)> {
        let below = self.drawn.iter().rev().find(|(at, _)| *at <= v + APART);
        let above = self.drawn.iter().find(|(at, _)| *at >= v - APART);
        match (below, above) {
            (Some(a), Some(b)) if b.0 - a.0 > APART => {
                let part = (v - a.0) / (b.0 - a.0);
                vec![(a.1.clone(), 1.0 - part), (b.1.clone(), part)]
            }
            (Some(one), _) | (None, Some(one)) => vec![(one.1.clone(), 1.0)],
            (None, None) => Vec::new(),
        }
    }

    /// Where a layer of one letter lies on the axis, when it is drawn at a place of its own in the row's line.
    pub fn of_layer(&self, doc: &Doc, layer: &Layer) -> Option<f64> {
        let own = &layer.info.attrs.coordinates;
        if layer.is_master_layer() || own.is_empty() || !layer.is_source_layer() || !layer.info.attrs.axis_rules.is_empty() {
            return None;
        }
        let master = doc.font.master(&layer.master).ok()?;
        let at = |i: usize| own.at_place(&doc.font.axes, i).unwrap_or_else(|| master.location.design(&doc.font.axes, i));
        let beside = self.home.iter().enumerate().any(|(i, home)| i != self.index && (at(i) - home).abs() > APART);
        (!beside).then(|| at(self.index)).filter(|v| v.is_finite())
    }
}

/// A weight's place as commands take it: by the tag of each axis.
pub fn location(doc: &Doc, weight: &Weight) -> Value {
    let pairs = doc.font.axes.iter().zip(&weight.location).map(|(axis, v)| (axis.tag.clone(), json!(v)));
    Value::Object(pairs.collect::<Map<String, Value>>())
}
