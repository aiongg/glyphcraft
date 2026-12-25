//! The definitions of a font in their order: its axes, and what else its masters have a value for. This is the only place that says
//! which comes first.
//!
//! Every definition in a list has a number of its own ([`DefId`]) from the moment it is put there, also in a font that is just being
//! read. So a list is read as a slice, and changed through [`Defs::edit`] only, which gives a new one, or a copy, the next number.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Axis;
use crate::ids::number_in;

/// Which one of its document a definition is. The default is that of one no document has yet.
pub trait DefId: Copy + Debug + Default + Ord {
    /// What it is the number of.
    type Def: Def<Id = Self>;
    /// The most definitions a list is filled up for where a value names one far beyond the others.
    const MOST: usize;
    fn number(self) -> u32;
    fn of(number: u32) -> Self;
}

/// An entry of a list of the font that others name by its number.
pub trait Def: Clone + PartialEq {
    type Id: DefId;
    fn id(&self) -> Self::Id;
    fn set_id(&mut self, id: Self::Id);
}

/// The definitions of a font, each with its own number. Cloning copies a pointer.
#[derive(Debug)]
pub struct Defs<T> {
    list: Arc<Vec<T>>,
    /// The highest number one of this list has or had.
    highest: u32,
}

/// The axes of a font.
pub type Axes = Defs<Axis>;

/// The axes while they are changed ([`Defs::edit`]).
pub type AxesMut<'a> = DefsMut<'a, Axis>;

impl<T> Clone for Defs<T> {
    fn clone(&self) -> Self {
        Defs { list: Arc::clone(&self.list), highest: self.highest }
    }
}

impl<T> Default for Defs<T> {
    fn default() -> Self {
        Defs { list: Arc::default(), highest: 0 }
    }
}

impl<T> Defs<T> {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Whether `other` is the same list in memory, so that none of its definitions can differ.
    pub fn shares(&self, other: &Defs<T>) -> bool {
        Arc::ptr_eq(&self.list, &other.list)
    }

    /// The highest number one of this list has or had.
    pub(crate) fn highest(&self) -> u32 {
        self.highest
    }

    /// Lets the next one get a number above `number`.
    pub(crate) fn count_from(&mut self, number: u32) {
        self.highest = self.highest.max(number);
    }
}

impl<T: Def> Defs<T> {
    /// The list, to be changed as a whole or in part. A definition stays the one it is as long as it keeps its id; one without a
    /// number gets the next once the change is over, and so does a copy.
    pub fn edit(&mut self) -> DefsMut<'_, T> {
        DefsMut { before: Arc::clone(&self.list), defs: self }
    }

    /// Where the definition `id` stands.
    pub fn place(&self, id: T::Id) -> Option<usize> {
        self.list.iter().position(|def| def.id() == id)
    }

    /// Gives definitions other numbers. Only what takes the values along may do it, such as [`crate::Font::renumber_axes`].
    pub(crate) fn renumber(&mut self, numbers: &BTreeMap<T::Id, T::Id>) {
        for def in Arc::make_mut(&mut self.list) {
            if let Some(to) = numbers.get(&def.id()) {
                def.set_id(*to);
            }
            self.highest = self.highest.max(def.id().number());
        }
    }
}

impl<T> Deref for Defs<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.list
    }
}

/// Two lists are equal when their definitions say the same in the same order and are the same ones: a value means the same in both. A
/// list of another font has other numbers ([`crate::Font::with_ids_of`]).
impl<T: Def> PartialEq for Defs<T> {
    fn eq(&self, other: &Defs<T>) -> bool {
        self.shares(other) || self.list == other.list && self.list.iter().zip(other.list.iter()).all(|(a, b)| a.id() == b.id())
    }
}

impl<T: Def> From<Vec<T>> for Defs<T> {
    fn from(list: Vec<T>) -> Defs<T> {
        let mut defs = Defs { list: Arc::new(list), highest: 0 };
        number_in(&mut defs.list, None, &mut defs.highest);
        defs
    }
}

impl<T: Def> FromIterator<T> for Defs<T> {
    fn from_iter<I: IntoIterator<Item = T>>(defs: I) -> Defs<T> {
        defs.into_iter().collect::<Vec<T>>().into()
    }
}

impl<T: Serialize> Serialize for Defs<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.list.serialize(s)
    }
}

impl<'de, T: Def + Deserialize<'de>> Deserialize<'de> for Defs<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Defs<T>, D::Error> {
        Vec::<T>::deserialize(d).map(Defs::from)
    }
}

/// The definitions while they are changed ([`Defs::edit`]).
pub struct DefsMut<'a, T: Def> {
    defs: &'a mut Defs<T>,
    before: Arc<Vec<T>>,
}

impl<T: Def> Deref for DefsMut<'_, T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.defs.list
    }
}

impl<T: Def> DerefMut for DefsMut<'_, T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        Arc::make_mut(&mut self.defs.list)
    }
}

impl<T: Def> Drop for DefsMut<'_, T> {
    fn drop(&mut self) {
        number_in(&mut self.defs.list, Some(&self.before), &mut self.defs.highest);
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
}
