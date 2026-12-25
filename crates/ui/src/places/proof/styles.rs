//! The styles a page shows below each other: every one of the font, whatever its width, slant or size.

use std::collections::HashMap;
use std::rc::Rc;

use glyphcraft_engine::interp::Designspace;
use glyphcraft_model::axes;

use crate::places::kit::number;
use crate::places::shared::doc::Doc;
use crate::places::shared::stand::Stand;
use crate::places::shared::weights::{Scale, Weight, blend_at};
use crate::places::weights::family::{Family, same};

/// Most styles a page is set in.
const MOST: usize = 60;

/// The styles of a font.
#[derive(Default)]
pub struct All {
    /// The line the font starts from comes first, and the order does not depend on where the row of weights stands.
    pub list: Vec<Weight>,
    /// So many of the first are masters and instances. The others are places of the row that have no name of their own.
    pub named: usize,
    /// How many more the font has.
    pub left_out: usize,
}

/// The styles as they were read last, for a document and its row of weights: a row is another one when the drawings, the
/// axes or the instances of the font changed.
#[derive(Default)]
pub struct Styles(Option<(u64, Rc<Vec<Weight>>, Rc<All>)>);

impl Styles {
    pub fn of(&mut self, doc: &Doc, space: impl FnOnce() -> Option<std::sync::Arc<Designspace>>) -> Rc<All> {
        if let Some((id, row, all)) = &self.0
            && *id == doc.id
            && Rc::ptr_eq(row, &doc.weights)
        {
            return Rc::clone(all);
        }
        let all = Rc::new(read(doc, space().as_deref()));
        self.0 = Some((doc.id, Rc::clone(&doc.weights), Rc::clone(&all)));
        all
    }
}

/// The place of a style in the row of weights, if it stands there.
#[cfg(test)]
fn in_row(doc: &Doc, style: &Weight) -> Option<usize> {
    doc.weights.iter().position(|w| w.drawn == style.drawn && same(&w.location, &style.location))
}

/// Where a style stands on the axes.
pub fn stand(doc: &Doc, style: &Weight) -> Stand {
    style.stand().settled(&doc.font)
}

/// The place of the held style among `all`.
pub fn held(doc: &Doc, all: &All, weight: usize) -> Option<usize> {
    let held = doc.weights.get(weight)?;
    all.list.iter().position(|style| style.drawn == held.drawn && same(&style.location, &held.location))
}

fn read(doc: &Doc, space: Option<&Designspace>) -> All {
    // Without axes the drawings are the styles.
    if doc.font.axes.is_empty() {
        return All { list: doc.weights.to_vec(), named: doc.weights.len(), left_out: 0 };
    }
    let (mut list, mut named): (Vec<Weight>, usize) = (Vec::new(), 0);
    // What the row has calculated at a place of its own comes last.
    let of_font = Family::read(doc).styles.into_iter().map(|style| (style.weight, true));
    for (mut style, has_name) in of_font.chain(doc.weights.iter().cloned().map(|weight| (weight, false))) {
        if list.iter().any(|w| same(&w.location, &style.location)) {
            continue;
        }
        style.blend = match (&style.drawn, space) {
            (Some(id), _) => vec![(id.clone(), 1.0)],
            (None, Some(space)) => blend_at(&doc.font, space, &style.location),
            (None, None) => Vec::new(),
        };
        // One that cannot be made from the drawings is not shown.
        if !style.blend.is_empty() {
            list.push(style);
            named += usize::from(has_name);
        }
    }
    let left_out = list.len().saturating_sub(MOST);
    list.truncate(MOST);
    tell_apart(doc, &mut list);
    All { named: named.min(list.len()), list, left_out }
}

/// Styles of one name have their place on the other axes in it: `Bold · Width 75`.
fn tell_apart(doc: &Doc, list: &mut [Weight]) {
    let mut called: HashMap<String, usize> = HashMap::new();
    for style in list.iter() {
        *called.entry(style.name.clone()).or_default() += 1;
    }
    for style in list.iter_mut().filter(|style| called.get(&style.name).is_some_and(|count| *count > 1)) {
        let at = |scale: &Scale| {
            let v = scale.shown(axes::design_value(&style.location, scale.axis)).round();
            format!("{} {}", scale.name, number(v))
        };
        let place = doc.scales.iter().map(at).collect::<Vec<_>>().join(", ");
        if !place.is_empty() {
            style.name = format!("{} \u{b7} {place}", style.name);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_engine::interp_cache::SessionInterpExt as _;

    use super::*;
    use crate::places::shared::weights::Beside;
    use crate::places::testing::two_axes;

    #[test]
    fn styles_of_every_width_stand_in_one_order_and_alike_names_say_the_width() {
        let mut s = two_axes();
        s.edit("names", |font| {
            for master in Arc::make_mut(&mut font.masters) {
                master.name = master.name.replace("Narrow ", "");
            }
            Ok(())
        })
        .unwrap();
        let space = s.designspace().unwrap();
        for wide in [100.0, 75.0] {
            let doc = Doc::read_at(&mut s, None, &Beside::from([("wdth".to_string(), wide)])).unwrap();
            let all = read(&doc, Some(&space));
            let places: Vec<&str> = all.list.iter().map(|w| w.name.split_once(" \u{b7} ").map_or("", |(_, place)| place)).collect();
            assert_eq!(places, ["Breadth 100", "", "Breadth 100", "Breadth 75", "Breadth 75"], "Medium is there once");
            assert!(all.list.iter().all(|w| !w.blend.is_empty()) && all.left_out == 0);
            let row: Vec<bool> = all.list.iter().map(|w| in_row(&doc, w).is_some()).collect();
            assert_eq!(row, if wide > 80.0 { [true, true, true, false, false] } else { [false, false, false, true, true] });
        }
    }
}
