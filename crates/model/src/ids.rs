//! The numbers that tell the axes and styles of an open font apart, and the shapes, nodes, guides, notes and hints of a layer
//! ([`shapes`]).
//!
//! The name of one, its place in the list and its values can all change, and another one can be equal to it. Its number stays,
//! through every edit and through undo, which brings the lists back as they were. A number belongs to the document and is in no
//! file: the axes and the styles of a font have the numbers 1, 2, 3 … when it is opened, and a new one gets the next. For the
//! axes the list itself sees to that ([`crate::Axes`]), for the styles [`Ids`] does.
//! [`Ids`] keeps count for the document and not for a state of its font, so that a number that was given is never given again, also
//! not once undo took the axis back that had it.
//!
//! [`Instance::id`] is something else: a name a file gives an entry, which is data like any other.

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use crate::{Axis, Font, Instance, Renamed};

mod shapes;

pub use shapes::{Before, Kept, guides_before, hints_before, master_guides_before};

/// Which axis of its document one is. The default is that of an axis no document has yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AxisId(u32);

impl AxisId {
    pub(crate) fn number(self) -> u32 {
        self.0
    }

    pub(crate) fn of(number: u32) -> AxisId {
        AxisId(number)
    }
}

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
    axis: u32,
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

    /// `font`, which was read by itself, with its axes numbered as in `states` of the document that counts here. An axis none of
    /// them has gets a number that was never given, also not to an axis undo took back, so that the font can become a state too.
    pub fn of_document<'a>(&self, font: &'a Font, states: &[&Font]) -> Cow<'a, Font> {
        font.with_ids_above(self.axis, states)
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
        self.style = font.instances.iter().map(|style| style.style_id.0).fold(self.style, u32::max);
        self.go_on_past_shapes(font, known);
    }

    /// Counts on from where `other` is, if that is further.
    pub fn go_on_from(&mut self, other: Ids) {
        self.axis = self.axis.max(other.axis);
        self.style = self.style.max(other.style);
        self.go_on_from_shapes(other);
    }
}

/// Has a number, 0 for none.
pub(crate) trait Numbered: Clone + PartialEq {
    fn number(&self) -> u32;
    fn set_number(&mut self, number: u32);
}

impl Numbered for Axis {
    fn number(&self) -> u32 {
        self.id.0
    }
    fn set_number(&mut self, number: u32) {
        self.id = AxisId(number);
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
