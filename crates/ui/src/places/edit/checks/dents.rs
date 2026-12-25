//! Kinks between two drawings: a node that is smooth in both and makes a corner at the weights in between. The list has a
//! line for each, with the glyph and the two drawings, and a press on it goes to the place halfway, where the check found it.

use glyphcraft_model::{Font, Glyph, Layer, Shape, axes};
use serde_json::Value;

use crate::places::kit::number;
use crate::places::shared::doc::Doc;

/// The check that finds them.
pub const CHECK: &str = "check.variations.kink";
/// Most kinks kept of one glyph.
pub const MOST: usize = 20;

/// One kink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dent {
    /// The two drawings, by their layers.
    pub between: [String; 2],
    /// The shape and the node, as the second drawing counts them.
    node: Option<[usize; 2]>,
}

impl Dent {
    /// What a result of [`CHECK`] says of it.
    pub fn of(raw: &Value) -> Option<Dent> {
        let layer = |i: usize| -> Option<String> { Some(raw.pointer("/location/masters")?.get(i)?.as_str()?.to_string()) };
        let index = |i: usize| -> Option<usize> { usize::try_from(raw.pointer("/location/points/0")?.get(i)?.as_u64()?).ok() };
        Some(Dent { between: [layer(0)?, layer(1)?], node: index(0).zip(index(1)).map(|(shape, node)| [shape, node]) })
    }

    fn drawings<'g>(&self, glyph: &'g Glyph) -> Option<[&'g Layer; 2]> {
        let of = |id: &str| glyph.layers.iter().find(|l| l.id == id);
        let [a, b] = &self.between;
        Some([of(a)?, of(b)?])
    }

    /// The place halfway between the drawings, on every axis.
    pub fn place(&self, font: &Font, glyph: &Glyph) -> Option<Vec<f64>> {
        let at = |layer: &Layer| -> Option<Vec<f64>> {
            let master = font.master(&layer.master).ok()?;
            let own = |i: usize| layer.info.attrs.coordinates.at_place(&font.axes, i).filter(|_| !layer.is_master_layer());
            Some((0..font.axes.len()).map(|i| own(i).unwrap_or_else(|| master.location.design(&font.axes, i))).collect())
        };
        let [a, b] = self.drawings(glyph)?;
        let middle: Vec<f64> = at(a)?.iter().zip(at(b)?).map(|(a, b)| (a + b) / 2.0).collect();
        (!middle.is_empty() && middle.iter().all(|v| v.is_finite())).then_some(middle)
    }

    /// Where the node is at that place.
    pub fn at(&self, glyph: &Glyph) -> Option<(f64, f64)> {
        let ([a, b], [shape, node]) = (self.drawings(glyph)?, self.node?);
        let (Shape::Path(from), Shape::Path(to)) = (a.shapes.get(shape)?, b.shapes.get(shape)?) else { return None };
        let (here, there) = (from.nodes.get(to.counterpart(node, from)?)?, to.nodes.get(node)?);
        Some(((here.x + there.x) / 2.0, (here.y + there.y) / 2.0)).filter(|(x, y)| x.is_finite() && y.is_finite())
    }
}

/// What the drawing `id` is called: its weight in the row, its master, or the name or place of a drawing between those.
pub fn called(doc: &Doc, glyph: Option<&Glyph>, id: &str) -> String {
    let weight = doc.weights.iter().find(|w| w.drawn.as_deref() == Some(id)).map(|w| w.name.clone());
    let master = || doc.font.master(id).ok().map(|m| doc.font.master_name(m).to_string());
    let own = || {
        let layer = glyph?.layers.iter().find(|l| l.id == id)?;
        let place = || layer.info.attrs.coordinates.in_order(&doc.font.axes).iter().flatten().map(|v| number(*v)).collect::<Vec<_>>().join(", ");
        Some(layer.info.name.clone().filter(|name| !name.is_empty()).unwrap_or_else(place))
    };
    weight.or_else(master).or_else(own).unwrap_or_default()
}
