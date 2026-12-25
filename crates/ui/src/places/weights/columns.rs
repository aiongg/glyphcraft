//! The columns of one letter: its drawings, the places where it alone is drawn, and calculated ones between them.

use std::rc::Rc;

use super::axis::{APART, Axis};
use crate::places::PlaceCx;
use crate::places::shared::weights::Weight;

/// Where a column's letter comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The drawing of a master.
    Drawn(String),
    /// A drawing of this letter alone, between the masters: its layer.
    Only(String),
    /// Calculated.
    Between,
}

/// A column.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub weight: Weight,
    /// Its place in the row of weights; `None` for a place the row does not show.
    pub row: Option<usize>,
    pub source: Source,
}

impl Column {
    /// The layer one changes here.
    pub fn layer(&self) -> Option<&str> {
        match &self.source {
            Source::Drawn(id) | Source::Only(id) => Some(id),
            Source::Between => None,
        }
    }

    /// Tells it from the other columns while the row changes.
    pub fn key(&self) -> String {
        self.layer().map_or_else(|| format!("at {}", self.weight.name), str::to_string)
    }
}

/// The columns to show, lightest first: with `all` one for every weight of the row, else the drawings and the weight
/// one holds. `place` is a place between the drawings that one looks at. `also`: masters, by their id, whose drawing shows even
/// when it lies beside the row, at another size or width.
pub fn of(cx: &PlaceCx<'_>, all: bool, place: Option<f64>, also: &[&str]) -> Vec<Column> {
    let doc = Rc::clone(&cx.view.doc);
    let glyph = doc.font.glyph(&cx.glyph);
    let axis = Axis::of(&doc);
    let mut single: Vec<(f64, String)> = match (&axis, glyph) {
        (Some(axis), Some(glyph)) => glyph.layers.iter().filter_map(|l| Some((axis.of_layer(&doc, l)?, l.id.clone()))).collect(),
        _ => Vec::new(),
    };
    let mut out: Vec<Column> = Vec::new();
    for (i, weight) in doc.weights.iter().enumerate() {
        let mut weight = weight.clone();
        let here = axis.as_ref().map(|a| a.value(&weight));
        let alone = here.and_then(|v| single.iter().position(|(at, _)| (at - v).abs() < APART));
        let source = match (weight.drawn.clone(), alone) {
            (Some(id), _) if glyph.is_some_and(|g| g.layer(&id).is_some()) => Source::Drawn(id),
            // A letter this master leaves out is made from the others.
            (Some(_), None) if !weight.location.is_empty() => {
                weight.drawn = None;
                Source::Between
            }
            (_, Some(at)) => {
                weight.drawn = None;
                Source::Only(single.swap_remove(at).1)
            }
            _ => Source::Between,
        };
        if all || i == cx.view.weight || source != Source::Between {
            out.push(Column { weight, row: Some(i), source });
        }
    }
    if let Some(axis) = &axis {
        out.extend(single.into_iter().map(|(v, id)| Column { weight: axis.weight(v), row: None, source: Source::Only(id) }));
        if let Some(v) = place.filter(|v| out.iter().all(|c| (axis.value(&c.weight) - v).abs() >= APART)) {
            out.push(Column { weight: axis.weight(v), row: None, source: Source::Between });
        }
        out.sort_by(|a, b| axis.value(&a.weight).total_cmp(&axis.value(&b.weight)));
    }
    for id in also {
        if out.iter().any(|c| c.layer() == Some(*id)) || glyph.is_none_or(|g| g.layer(id).is_none()) {
            continue;
        }
        let Ok(master) = doc.font.master(id) else { continue };
        let weight = Weight {
            name: doc.font.master_name(master).to_string(),
            location: master.location.in_order(&doc.font.axes).into_owned(),
            drawn: Some(master.id.clone()),
            along: 0.0,
            blend: vec![(master.id.clone(), 1.0)],
        };
        out.push(Column { weight, row: None, source: Source::Drawn(master.id.clone()) });
    }
    out
}
