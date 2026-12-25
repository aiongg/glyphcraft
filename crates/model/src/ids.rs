//! The numbers that tell the axes, metrics, stems, numbers and styles of an open font apart, and the shapes, nodes, guides, notes and
//! hints of a layer ([`shapes`]).
//!
//! The name of one, its place in the list and its values can all change, and another one can be equal to it. Its number stays,
//! through every edit and through undo, which brings the lists back as they were. A number belongs to the document and is in no
//! file: each list of a font has the numbers 1, 2, 3 … when it is opened, and a new entry gets the next. The lists of definitions see
//! to that themselves ([`crate::Defs`]), for the styles [`Ids`] does.
//! [`Ids`] keeps count for the document and not for a state of its font, so that a number that was given is never given again, also
//! not once undo took the axis back that had it.
//!
//! [`Instance::id`] is something else: a name a file gives an entry, which is data like any other.

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_geom::variation::MAX_AXES;

use crate::axis_list::{Def, DefId};
use crate::by_master::{self, OfMasters};
use crate::{Axis, Defs, Font, Instance, Keyed, Master, MetricDef, MetricValue, NumberDef, Renamed, StemDef};

mod shapes;

pub use shapes::{Before, Kept, guides_before, hints_before, master_guides_before};

/// Which axis of its document one is. The default is that of an axis no document has yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AxisId(u32);

impl DefId for AxisId {
    type Def = Axis;
    const MOST: usize = MAX_AXES;
    fn number(self) -> u32 {
        self.0
    }
    fn of(number: u32) -> AxisId {
        AxisId(number)
    }
}

impl Def for Axis {
    type Id = AxisId;
    fn id(&self) -> AxisId {
        self.id
    }
    fn set_id(&mut self, id: AxisId) {
        self.id = id;
    }
}

/// The numbers of the definitions only the masters have values for: type, definition, value, and where font and master have them.
macro_rules! of_masters {
    ($(#[$doc:meta])* $id:ident, $def:ident, $value:ty, $defs:ident, $values:ident, $same:expr, $edited:expr) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $id(u32);

        impl DefId for $id {
            type Def = $def;
            const MOST: usize = MOST_DEFS;
            fn number(self) -> u32 {
                self.0
            }
            fn of(number: u32) -> $id {
                $id(number)
            }
        }

        impl Def for $def {
            type Id = $id;
            fn id(&self) -> $id {
                self.id
            }
            fn set_id(&mut self, id: $id) {
                self.id = id;
            }
        }

        impl OfMasters for $id {
            type Value = $value;
            fn defs(font: &Font) -> &Defs<$def> {
                &font.$defs
            }
            fn defs_mut(font: &mut Font) -> &mut Defs<$def> {
                &mut font.$defs
            }
            fn values(master: &Master) -> &Keyed<$id, $value> {
                &master.$values
            }
            fn values_mut(master: &mut Master) -> &mut Keyed<$id, $value> {
                &mut master.$values
            }
            fn same(one: &$def, other: &$def) -> bool {
                let same: fn(&$def, &$def) -> bool = $same;
                same(one, other)
            }
            fn edited(one: &$def, other: &$def) -> bool {
                let edited: fn(&$def, &$def) -> bool = $edited;
                edited(one, other)
            }
        }
    };
}

/// How far a list of values is filled up for one that names a definition far beyond the others. The commands make fewer: up to 10,000
/// numbers, and 256 of each of the others.
const MOST_DEFS: usize = 16_384;

of_masters!(
    /// Which metric of its document one is. The default is that of a metric no document has yet.
    MetricId,
    MetricDef,
    MetricValue,
    metrics,
    metric_values,
    |one, other| one.kind == other.kind && one.name == other.name && one.filter == other.filter,
    |one, other| one.kind == other.kind || one.name.is_some() && one.name == other.name
);

of_masters!(
    /// Which stem of its document one is. The default is that of a stem no document has yet.
    StemId,
    StemDef,
    f64,
    stems,
    stem_values,
    // Stems without a name are taken in their order.
    |one, other| one.name == other.name && (!one.name.is_empty() || one.horizontal == other.horizontal),
    |one, other| one.horizontal == other.horizontal
);

of_masters!(
    /// Which number of its document one is, a value with a name for feature code and metrics keys. The default is that of one no document
    /// has yet.
    NumberId,
    NumberDef,
    f64,
    numbers,
    number_values,
    |one, other| one.name == other.name,
    |_, _| true
);

/// Of how many styles with one name one is looked for ([`Ids::number_state`]).
const MOST_ALIKE: usize = 64;

/// Which style of its document one is. The default is that of a style no document has yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StyleId(u32);

/// Which path, component, placed image, raw shape, guide, note or hint this is: the open document that numbered it, and which of
/// that document. The default is that of one no document has yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShapeId {
    document: u32,
    number: u32,
}

impl ShapeId {
    /// That of a shape which was made anew and is none of those before it, whatever it looks like: it is given a number without
    /// looking for one that is gone, and so are its nodes.
    pub const ANEW: ShapeId = ShapeId { document: u32::MAX, number: 0 };

    pub fn is_none(self) -> bool {
        self == ShapeId::default()
    }
}

/// Which node of its layer one is, the layer's background included: two layers have the same numbers. The default is that of a node
/// no layer has yet. Three bytes, which a [`crate::Node`] has room for.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId([u8; 3]);

impl NodeId {
    /// The highest number there is.
    pub(crate) const LAST: u32 = 0x00FF_FFFF;

    pub fn is_none(self) -> bool {
        self == NodeId::default()
    }

    pub(crate) fn number(self) -> u32 {
        let [high, middle, low] = self.0;
        u32::from_be_bytes([0, high, middle, low])
    }

    /// The node with this number, none if it is higher than [`NodeId::LAST`].
    pub(crate) fn of(number: u32) -> NodeId {
        match number.to_be_bytes() {
            [0, high, middle, low] => NodeId([high, middle, low]),
            _ => NodeId::default(),
        }
    }
}

impl std::fmt::Debug for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NodeId({})", self.number())
    }
}

/// The highest numbers a document gave so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ids {
    pub(crate) axis: u32,
    pub(crate) metric: u32,
    pub(crate) stem: u32,
    pub(crate) number: u32,
    style: u32,
    /// Which of the documents opened so far this is.
    document: u32,
    shape: u32,
    /// The highest number a node has in any layer.
    node: u32,
}

impl Ids {
    /// Numbers `font`, which becomes a document. Where that is `alone` in its session, what it shares with a document of another
    /// session stays shared.
    pub fn of_opened(font: &mut Font, alone: bool) -> Ids {
        let mut ids = Ids::default();
        ids.number_lists(font, None);
        ids.open_shapes(font, alone);
        ids
    }

    /// Gives everything in `font` that has no number the next one, and every copy: what is copied brings the number of its
    /// original along. `before` is the font an edit began with, which tells the original from its copies, and `renames` are the
    /// glyphs the edit renamed.
    pub fn number(&mut self, font: &mut Font, before: &Font, renames: &[Renamed]) {
        self.number_with(font, before, renames, &HashSet::new());
    }

    /// [`Ids::number`] for an edit that put layers back as an earlier state of the document has them: `states`, each a glyph and a
    /// layer id. What such a layer holds keeps its number, also where `before` has lost it.
    pub fn number_with(&mut self, font: &mut Font, before: &Font, renames: &[Renamed], states: &HashSet<(String, String)>) {
        self.number_lists(font, Some(before));
        self.number_shapes(font, before, renames, states);
    }

    fn number_lists(&mut self, font: &mut Font, before: Option<&Font>) {
        self.number_axes(font, before);
        number_defs::<MetricId>(&mut self.metric, font, before);
        number_defs::<StemId>(&mut self.stem, font, before);
        number_defs::<NumberId>(&mut self.number, font, before);
        number_in(&mut font.instances, before.map(|font| &font.instances), &mut self.style);
    }

    /// The list of the axes numbered them already ([`crate::Axes`]), but it knows only the numbers of its own font. One that an
    /// earlier state of the document gave to an axis that undo took back is not given again.
    fn number_axes(&mut self, font: &mut Font, before: Option<&Font>) {
        let given = self.axis;
        // A file can have values that belong to no axis: a new axis must not take their number and so their value.
        font.axes.count_from(font.highest_axis_named(before).max(before.map_or(0, |before| before.axes.highest())));
        self.axis = self.axis.max(font.axes.highest());
        let Some(before) = before.filter(|before| !before.axes.shares(&font.axes)) else { return };
        let mut again = BTreeMap::new();
        for axis in font.axes.iter().filter(|axis| axis.id.0 <= given && before.axes.place(axis.id).is_none()) {
            self.axis = self.axis.saturating_add(1);
            again.insert(axis.id, AxisId(self.axis));
        }
        font.renumber_axes(&again);
    }

    /// `font`, which was read by itself, with its axes, metrics, stems and numbers numbered as in `states` of the document that counts here.
    /// One none of them has gets a number that was never given, also not to one undo took back, so that the font can become a state too.
    pub fn of_document<'a>(&self, font: &'a Font, states: &[&Font]) -> Cow<'a, Font> {
        font.with_ids_above(self, states)
    }

    /// Makes `font`, whose axes [`Ids::of_document`] numbered, a state of the document that is `known` as it is now. A style without
    /// a number is the one there that says the same, else the one with its name, else a new one. What a layer without numbers holds
    /// is looked for in the layer there.
    pub fn number_state(&mut self, font: &mut Font, known: &Font) {
        let nameless = |style: &Instance| style.style_id == StyleId::default();
        if font.instances.iter().any(nameless) {
            let mut taken: HashSet<StyleId> = font.instances.iter().map(|style| style.style_id).collect();
            let alike: [fn(&Instance, &Instance) -> bool; 2] = [|one, other| one == other, |one, other| one.name == other.name];
            for alike in alike {
                // The styles of one name in their order, so that a long list is gone through once.
                let mut there: HashMap<&str, Vec<&Instance>> = HashMap::new();
                for style in known.instances.iter().filter(|style| !taken.contains(&style.style_id)) {
                    there.entry(&style.name).or_default().push(style);
                }
                for style in Arc::make_mut(&mut font.instances).iter_mut().filter(|style| nameless(style)) {
                    let Some(rest) = there.get_mut(style.name.as_str()) else { continue };
                    if let Some(at) = rest.iter().take(MOST_ALIKE).position(|one| alike(style, one)) {
                        style.style_id = rest.remove(at).style_id;
                        taken.insert(style.style_id);
                    }
                }
            }
            number_in(&mut font.instances, None, &mut self.style);
        }
        self.number_state_shapes(font, known);
        self.go_on_past(font, known);
    }

    /// Counts on from the numbers of `font`, a state of the document that is `known` as it is now: none of them is given again.
    pub fn go_on_past(&mut self, font: &Font, known: &Font) {
        self.axis = self.axis.max(font.axes.highest()).max(font.highest_axis_named(None));
        self.metric = self.metric.max(font.metrics.highest()).max(by_master::highest_named::<MetricId>(font));
        self.stem = self.stem.max(font.stems.highest()).max(by_master::highest_named::<StemId>(font));
        self.number = self.number.max(font.numbers.highest()).max(by_master::highest_named::<NumberId>(font));
        self.style = font.instances.iter().map(|style| style.style_id.0).fold(self.style, u32::max);
        self.go_on_past_shapes(font, known);
    }

    /// Counts on from where `other` is, if that is further.
    pub fn go_on_from(&mut self, other: Ids) {
        self.axis = self.axis.max(other.axis);
        self.metric = self.metric.max(other.metric);
        self.stem = self.stem.max(other.stem);
        self.number = self.number.max(other.number);
        self.style = self.style.max(other.style);
        self.go_on_from_shapes(other);
    }
}

/// What [`Ids::number_axes`] does, for what only the masters have values for. `given` is the highest number the document gave.
fn number_defs<K: OfMasters>(given: &mut u32, font: &mut Font, before: Option<&Font>) {
    let first = *given;
    let named = by_master::highest_named::<K>(font).max(before.map_or(0, |before| K::defs(before).highest()));
    K::defs_mut(font).count_from(named);
    *given = first.max(K::defs(font).highest());
    let Some(before) = before.map(|before| K::defs(before)).filter(|before| !before.shares(K::defs(font))) else { return };
    let mut again = BTreeMap::new();
    for def in K::defs(font).iter().filter(|def| def.id().number() <= first && before.place(def.id()).is_none()) {
        *given = given.saturating_add(1);
        again.insert(def.id(), K::of(*given));
    }
    by_master::renumber(font, &again);
}

/// Has a number, 0 for none.
pub(crate) trait Numbered: Clone + PartialEq {
    fn number(&self) -> u32;
    fn set_number(&mut self, number: u32);
}

impl<T: Def> Numbered for T {
    fn number(&self) -> u32 {
        self.id().number()
    }
    fn set_number(&mut self, number: u32) {
        self.set_id(T::Id::of(number));
    }
}

impl Numbered for Instance {
    fn number(&self) -> u32 {
        self.style_id.0
    }
    fn set_number(&mut self, number: u32) {
        self.style_id = StyleId(number);
    }
}

/// Of several with one number it stays with the one that is as it was in `before`, else with the first.
pub(crate) fn number_in<T: Numbered>(now: &mut Arc<Vec<T>>, before: Option<&Arc<Vec<T>>>, highest: &mut u32) {
    if before.is_some_and(|before| Arc::ptr_eq(now, before)) {
        return;
    }
    let old: HashMap<u32, &T> = before.into_iter().flat_map(|list| list.iter()).map(|one| (one.number(), one)).collect();
    let mut owners: HashMap<u32, usize> = HashMap::with_capacity(now.len());
    let mut without = Vec::new();
    for (i, one) in now.iter().enumerate() {
        let number = one.number();
        *highest = number.max(*highest);
        if number == 0 {
            without.push(i);
            continue;
        }
        match owners.entry(number) {
            Entry::Vacant(free) => {
                free.insert(i);
            }
            Entry::Occupied(mut owner) => {
                let as_it_was = |nth: usize| now.get(nth).zip(old.get(&number)).is_some_and(|(one, old)| one == *old);
                let first = *owner.get();
                if as_it_was(i) && !as_it_was(first) {
                    owner.insert(i);
                    without.push(first);
                } else {
                    without.push(i);
                }
            }
        }
    }
    if without.is_empty() {
        return;
    }
    without.sort_unstable();
    let list = Arc::make_mut(now);
    for i in without {
        if let Some(one) = list.get_mut(i) {
            *highest = highest.saturating_add(1);
            one.set_number(*highest);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn style(name: &str) -> Instance {
        Instance { name: name.into(), ..Instance::default() }
    }

    fn numbers(font: &Font) -> Vec<u32> {
        font.instances.iter().map(|one| one.style_id.0).collect()
    }

    #[test]
    fn a_copy_gets_the_next_number_and_the_original_keeps_its_own() {
        let mut before = Font::new("Copies");
        before.instances = Arc::new(vec![style("Light"), style("Bold")]);
        let opened = Ids::of_opened(&mut before, false);
        assert_eq!(numbers(&before), [1, 2]);
        let (light, bold) = (before.instances[0].clone(), before.instances[1].clone());
        let copy = Instance { name: "Bold Copy".into(), ..bold.clone() };
        // The list after an edit, and its numbers.
        let cases = [
            (vec![light.clone(), bold.clone()], vec![1, 2]),
            (vec![bold.clone(), light.clone()], vec![2, 1]),
            // The copy after its original, before it, and one that has no other name.
            (vec![light.clone(), bold.clone(), copy.clone()], vec![1, 2, 3]),
            (vec![copy.clone(), light.clone(), bold.clone()], vec![3, 1, 2]),
            (vec![bold.clone(), bold.clone(), bold.clone()], vec![2, 3, 4]),
            // The original was changed in the same edit, or is gone: the first is taken for it.
            (vec![copy.clone(), style("Black"), copy.clone()], vec![2, 3, 4]),
        ];
        for (nth, (list, expected)) in cases.into_iter().enumerate() {
            let mut font = before.clone();
            font.instances = Arc::new(list.clone());
            let mut ids = opened;
            ids.number(&mut font, &before, &[]);
            assert_eq!(numbers(&font), expected, "case {nth}");
            assert_eq!(*font.instances, list, "case {nth}: nothing else changes");
        }
    }

    #[test]
    fn a_number_that_was_given_is_not_given_again() {
        let mut font = Font::new("Undo");
        font.instances = Arc::new(vec![style("Light")]);
        let mut ids = Ids::of_opened(&mut font, false);
        let before = font.clone();
        for expected in [2, 3] {
            // One is added, and undo takes it back.
            let mut next = before.clone();
            Arc::make_mut(&mut next.instances).push(style("Bold"));
            ids.number(&mut next, &before, &[]);
            assert_eq!(numbers(&next), [1, expected]);
        }
        // A count that began again, as each preview of a change does, goes on from the further one.
        let mut again = Ids::default();
        again.go_on_from(ids);
        assert_eq!(again, ids);
    }

    #[test]
    fn a_number_is_in_no_file_and_no_part_of_what_an_axis_or_a_style_says() {
        let mut font = Font::new("Files");
        font.axes = vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }].into();
        font.instances = Arc::new(vec![style("Light")]);
        let bare = serde_json::to_string(&font).unwrap();
        let without = font.clone();
        Ids::of_opened(&mut font, false);
        assert_eq!(serde_json::to_string(&font).unwrap(), bare);
        assert_ne!(font.instances[0].style_id, without.instances[0].style_id);
        assert_eq!(font, without);
        let other = Axis { hidden: true, ..font.axes[0].clone() };
        assert_ne!(other, font.axes[0]);
        let other = Instance { visible: false, ..font.instances[0].clone() };
        assert_ne!(other, font.instances[0]);
    }
}
