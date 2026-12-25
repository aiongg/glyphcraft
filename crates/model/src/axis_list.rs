//! The axes of a font in their order. This is the only place that says which axis comes first.
//!
//! Every axis in the list has a number of its own ([`AxisId`]) from the moment it is put there, also in a font that is just being
//! read. So the list is read as a slice, and changed through [`Axes::edit`] only, which gives a new axis, or a copy, the next
//! number.

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::ids::number_in;
use crate::{Axis, AxisId};

/// The axes of a font, each with its own number. Cloning copies a pointer.
#[derive(Clone, Debug, Default)]
pub struct Axes {
    list: Arc<Vec<Axis>>,
    /// The highest number an axis of this list has or had.
    highest: u32,
}

impl Axes {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The list, to be changed as a whole or in part. An axis stays the one it is as long as it keeps its [`Axis::id`]; one
    /// without a number gets the next once the change is over, and so does a copy.
    pub fn edit(&mut self) -> AxesMut<'_> {
        AxesMut { before: Arc::clone(&self.list), axes: self }
    }

    /// Whether `other` is the same list in memory, so that none of its axes can differ.
    pub fn shares(&self, other: &Axes) -> bool {
        Arc::ptr_eq(&self.list, &other.list)
    }

    /// Where the axis `id` stands.
    pub fn place(&self, id: AxisId) -> Option<usize> {
        self.list.iter().position(|axis| axis.id == id)
    }

    /// Takes the axes of another font, whose numbers say nothing here: one with the tag of an axis of this list is that axis, any
    /// other is new.
    pub fn take_from(&mut self, other: &[Axis]) {
        let mut own: Vec<(String, AxisId)> = self.list.iter().map(|axis| (axis.tag.clone(), axis.id)).collect();
        let taken = other.iter().map(|axis| {
            let known = own.iter().position(|(tag, _)| *tag == axis.tag).map(|i| own.remove(i).1);
            Axis { id: known.unwrap_or_default(), ..axis.clone() }
        });
        let taken = taken.collect();
        *self.edit() = taken;
    }

    /// The highest number an axis of this list has or had.
    pub(crate) fn highest(&self) -> u32 {
        self.highest
    }

    /// Gives axes other numbers, by pairs of the one it has and the one it gets.
    pub(crate) fn renumber(&mut self, pairs: &[(AxisId, AxisId)]) {
        if pairs.is_empty() {
            return;
        }
        for axis in Arc::make_mut(&mut self.list) {
            if let Some((_, to)) = pairs.iter().find(|(from, _)| *from == axis.id) {
                axis.id = *to;
            }
            self.highest = self.highest.max(axis.id.number());
        }
    }
}

impl Deref for Axes {
    type Target = [Axis];
    fn deref(&self) -> &[Axis] {
        &self.list
    }
}

/// Two lists are equal when their axes say the same in the same order, whichever numbers they have.
impl PartialEq for Axes {
    fn eq(&self, other: &Axes) -> bool {
        self.shares(other) || self.list == other.list
    }
}

impl From<Vec<Axis>> for Axes {
    fn from(list: Vec<Axis>) -> Axes {
        let mut axes = Axes { list: Arc::new(list), highest: 0 };
        number_in(&mut axes.list, None, &mut axes.highest);
        axes
    }
}

impl FromIterator<Axis> for Axes {
    fn from_iter<I: IntoIterator<Item = Axis>>(axes: I) -> Axes {
        axes.into_iter().collect::<Vec<Axis>>().into()
    }
}

impl Serialize for Axes {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.list.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Axes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Axes, D::Error> {
        Vec::<Axis>::deserialize(d).map(Axes::from)
    }
}

/// The axes while they are changed ([`Axes::edit`]).
pub struct AxesMut<'a> {
    axes: &'a mut Axes,
    before: Arc<Vec<Axis>>,
}

impl Deref for AxesMut<'_> {
    type Target = Vec<Axis>;
    fn deref(&self) -> &Vec<Axis> {
        &self.axes.list
    }
}

impl DerefMut for AxesMut<'_> {
    fn deref_mut(&mut self) -> &mut Vec<Axis> {
        Arc::make_mut(&mut self.axes.list)
    }
}

impl Drop for AxesMut<'_> {
    fn drop(&mut self) {
        number_in(&mut self.axes.list, Some(&self.before), &mut self.axes.highest);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    fn axis(tag: &str) -> Axis {
        Axis { name: tag.into(), tag: tag.into(), ..Axis::default() }
    }

    fn numbers(axes: &Axes) -> Vec<(&str, u32)> {
        axes.iter().map(|axis| (axis.tag.as_str(), axis.id.number())).collect()
    }

    #[test]
    fn an_axis_has_its_own_number_from_the_moment_it_is_in_the_list() {
        let mut axes = Axes::from(vec![axis("wght"), axis("wdth")]);
        assert_eq!(numbers(&axes), [("wght", 1), ("wdth", 2)]);
        let read: Axes = serde_json::from_str(&serde_json::to_string(&axes).unwrap()).unwrap();
        assert_eq!((numbers(&read), &read), (numbers(&axes), &axes));

        axes.edit().swap(0, 1);
        axes.edit()[0].tag = "WDTH".into();
        axes.edit().insert(0, axis("opsz"));
        assert_eq!(numbers(&axes), [("opsz", 3), ("WDTH", 2), ("wght", 1)]);
        // The number of one that is gone is not given again.
        axes.edit().remove(0);
        axes.edit().push(axis("slnt"));
        assert_eq!(numbers(&axes), [("WDTH", 2), ("wght", 1), ("slnt", 4)]);
        let copy = axes[1].clone();
        axes.edit().insert(0, copy);
        assert_eq!(numbers(&axes), [("wght", 1), ("WDTH", 2), ("wght", 5), ("slnt", 4)]);

        let before = axes.clone();
        assert_eq!(axes.edit().len(), 4);
        assert!(axes.shares(&before), "looking at it changes nothing");
    }

    #[test]
    fn the_axes_of_another_font_are_told_by_their_tags() {
        let mut axes = Axes::from(vec![axis("wght"), axis("wdth"), axis("twin"), axis("twin")]);
        let other = Axes::from(vec![axis("opsz"), axis("twin"), Axis { hidden: true, ..axis("wght") }, axis("twin"), axis("twin")]);
        axes.take_from(&other);
        assert_eq!(numbers(&axes), [("opsz", 5), ("twin", 3), ("wght", 1), ("twin", 4), ("twin", 6)]);
        assert_eq!(axes, other);
    }
}
