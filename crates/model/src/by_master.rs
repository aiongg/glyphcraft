//! The definitions only the masters have values for: the metrics, stems and numbers of a font.
//!
//! What [`crate::per_axis`] does for the axes, whose values styles and layers have as well, is here for these three at once: a value
//! belongs to its definition ([`Keyed`]) wherever that stands in its list, and the numbers of the definitions belong to one document.

use std::sync::Arc;

use crate::axis_list::{Def, DefId};
use crate::per_axis::Numbers;
use crate::{Defs, Font, Keyed, Master, Missing};

/// The number of a definition only the masters have values for.
pub trait OfMasters: DefId {
    type Value: Missing<Self>;
    fn defs(font: &Font) -> &Defs<Self::Def>;
    fn defs_mut(font: &mut Font) -> &mut Defs<Self::Def>;
    fn values(master: &Master) -> &Keyed<Self, Self::Value>;
    fn values_mut(master: &mut Master) -> &mut Keyed<Self, Self::Value>;
    /// Whether two definitions of fonts that don't share their numbers are the same one.
    fn same(one: &Self::Def, other: &Self::Def) -> bool;
    /// Whether one can be the other after somebody edited it where it stands, both lists being as long as each other.
    fn edited(one: &Self::Def, other: &Self::Def) -> bool;
}

/// Changes the values of the masters, if some master needs it.
fn change<K: OfMasters>(font: &mut Font, needs: impl Fn(&Keyed<K, K::Value>) -> bool, change: impl Fn(&mut Keyed<K, K::Value>)) {
    if font.masters.iter().any(|m| needs(K::values(m))) {
        Arc::make_mut(&mut font.masters).iter_mut().for_each(|m| change(K::values_mut(m)));
    }
}

/// The highest number a value of a master names.
pub(crate) fn highest_named<K: OfMasters>(font: &Font) -> u32 {
    font.masters.iter().filter_map(|m| K::values(m).keys().next_back()).map(|key| key.number()).max().unwrap_or(0)
}

/// The numbers values name that no definition has, ascending.
pub(crate) fn loose<K: OfMasters>(font: &Font) -> Vec<K> {
    let named = font.masters.iter().flat_map(|m| K::values(m).keys()).copied();
    let mut loose: Vec<K> = named.filter(|key| K::defs(font).place(*key).is_none()).collect();
    loose.sort_unstable();
    loose.dedup();
    loose
}

/// Whether the definitions have the numbers 1, 2, 3 … in their order and the values are lists of a file.
pub(crate) fn is_counted<K: OfMasters>(font: &Font) -> bool {
    K::defs(font).iter().zip(1..).all(|(def, number)| def.id().number() == number) && font.masters.iter().all(|m| K::values(m).is_counted())
}

/// Numbers the definitions 1, 2, 3 … as they stand now, and makes the values the lists a file has.
pub(crate) fn count<K: OfMasters>(font: &mut Font) {
    if is_counted::<K>(font) {
        return;
    }
    let defs = K::defs(font).clone();
    change::<K>(font, |_| true, |values| *values = Keyed::as_read(values.in_order(&defs).into_owned()));
    let bare = |def: &K::Def| {
        let mut def = def.clone();
        def.set_id(K::default());
        def
    };
    *K::defs_mut(font) = defs.iter().map(bare).collect();
}

/// Gives the definitions other numbers, in their list and in every master.
pub(crate) fn renumber<K: OfMasters>(font: &mut Font, numbers: &Numbers<K>) {
    if numbers.iter().all(|(from, to)| from == to) {
        return;
    }
    K::defs_mut(font).renumber(numbers);
    change::<K>(font, |values| values.changes_in(numbers), |values| values.renumber(numbers));
}

impl Font {
    /// Takes the values for `gone` out of every master: the definition is in the font no longer.
    pub fn forget<K: OfMasters>(&mut self, gone: K) {
        change::<K>(
            self,
            |values| values.on(gone).is_some(),
            |values| {
                values.take(gone);
            },
        );
    }

    /// [`Font::forget`] for what `before`, a state of this font, had and this one has not.
    pub fn forget_since<K: OfMasters>(&mut self, before: &Font) {
        let gone: Vec<K> = K::defs(before).iter().map(Def::id).filter(|id| K::defs(self).place(*id).is_none()).collect();
        gone.into_iter().for_each(|id| self.forget(id));
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::ids::{Ids, MetricId, NumberId, StemId};
    use crate::{MetricDef, MetricValue, NumberDef, StemDef};

    /// How the tests write one of the three kinds down: a definition by a name, a value by one number.
    struct Of<K: OfMasters> {
        def: fn(&str) -> K::Def,
        value: fn(f64) -> K::Value,
        number: fn(&K::Value) -> f64,
    }

    fn metric(name: &str) -> MetricDef {
        MetricDef { name: Some(name.into()), ..MetricDef::new("x-height") }
    }

    const METRICS: Of<MetricId> = Of { def: metric, value: |pos| MetricValue { pos, over: -pos }, number: |value| value.pos };
    const STEMS: Of<StemId> = Of { def: |name| StemDef { name: name.into(), ..StemDef::default() }, value: |width| width, number: |width| *width };
    const NUMBERS: Of<NumberId> =
        Of { def: |name| NumberDef { name: name.into(), ..NumberDef::default() }, value: |value| value, number: |value| *value };

    impl<K: OfMasters> Of<K> {
        /// A font as it is once opened: these definitions, and a master for each list of values.
        fn font(&self, names: &[&str], lists: &[&[f64]]) -> Font {
            let mut font = Font::new("Values");
            *K::defs_mut(&mut font) = names.iter().map(|name| (self.def)(name)).collect();
            let master = |(nth, list): (usize, &&[f64])| {
                let mut master = Master { id: format!("m{nth}"), ..Master::default() };
                *K::values_mut(&mut master) = K::defs(&font).at(list.iter().map(|v| (self.value)(*v)));
                master
            };
            let masters = lists.iter().enumerate().map(master).collect();
            font.masters = Arc::new(masters);
            Ids::default().number(&mut font, None);
            font
        }

        /// What each master says, in the order of the definitions.
        fn lists(&self, font: &Font) -> Vec<Vec<f64>> {
            font.masters.iter().map(|m| K::values(m).in_order(K::defs(font)).iter().map(self.number).collect()).collect()
        }

        fn change(&self, font: &mut Font, what: &str) {
            let mut other = self.font(&["x", "y"], &[&[70.0, 80.0]]);
            let remove = |font: &mut Font, at: usize| {
                let gone = K::defs_mut(font).edit().remove(at).id();
                font.forget(gone);
            };
            match what {
                "not changed" => {}
                "added in front" => K::defs_mut(font).edit().insert(0, (self.def)("d")),
                "the first removed" => remove(font, 0),
                "one renamed" => {
                    let id = K::defs(font)[1].id();
                    let mut defs = K::defs_mut(font).edit();
                    defs[1] = (self.def)("B");
                    defs[1].set_id(id);
                }
                "reordered" => K::defs_mut(font).edit().rotate_right(1),
                "one taken from another font" => {
                    // It has a number there that one has here as well.
                    let mut def = K::defs_mut(&mut other).edit().remove(1);
                    assert!(K::defs(font).place(def.id()).is_some());
                    def.set_id(K::default());
                    K::defs_mut(font).edit().push(def);
                    let id = K::defs(font)[3].id();
                    K::values_mut(&mut Arc::make_mut(&mut font.masters)[0]).set(id, (self.value)(80.0));
                }
                "the last removed and one added" => {
                    remove(font, 2);
                    K::defs_mut(font).edit().push((self.def)("d"));
                }
                _ => panic!("{what}"),
            }
        }

        fn follows_its_definition(&self) {
            // As many values as definitions, fewer, and more.
            let lists: [&[f64]; 3] = [&[1.0, 2.0, 3.0], &[4.0], &[5.0, 6.0, 7.0, 8.0]];
            let cases: [(&str, [&[f64]; 3]); 7] = [
                ("not changed", lists),
                ("added in front", [&[0.0, 1.0, 2.0, 3.0], &[0.0, 4.0], &[0.0, 5.0, 6.0, 7.0, 8.0]]),
                ("the first removed", [&[2.0, 3.0], &[], &[6.0, 7.0, 8.0]]),
                ("one renamed", lists),
                ("reordered", [&[3.0, 1.0, 2.0], &[0.0, 4.0], &[7.0, 5.0, 6.0, 8.0]]),
                ("one taken from another font", [&[1.0, 2.0, 3.0, 80.0], &[4.0], &[5.0, 6.0, 7.0, 0.0, 8.0]]),
                ("the last removed and one added", [&[1.0, 2.0], &[4.0], &[5.0, 6.0, 0.0, 8.0]]),
            ];
            let opened = self.font(&["a", "b", "c"], &lists);
            for (what, expected) in cases {
                let mut font = opened.clone();
                self.change(&mut font, what);
                assert_eq!(self.lists(&font), expected, "{what}");
                let read: Font = serde_json::from_value(serde_json::to_value(&font).unwrap()).unwrap();
                assert_eq!(self.lists(&read), expected, "{what}, written and read again");
                assert!(read == *font.as_file(), "{what}: the two say the same");
            }
        }

        fn is_known_in_another_font(&self) {
            let ours = self.font(&["a", "b"], &[&[1.0, 2.0]]);
            let id = |font: &Font, place: usize| K::defs(font)[place].id();
            // Edited where it stands, and one more in front, which is none of ours.
            let edited = self.font(&["a", "z"], &[&[1.0, 5.0]]);
            let there = edited.with_ids_of(&[&ours]);
            assert_eq!((id(&there, 0), id(&there, 1)), (id(&ours, 0), id(&ours, 1)));
            let longer = self.font(&["z", "a", "b"], &[&[5.0, 1.0, 2.0]]);
            let there = longer.with_ids_of(&[&ours]);
            assert_eq!((id(&there, 1), id(&there, 2)), (id(&ours, 0), id(&ours, 1)));
            assert!(K::defs(&ours).place(id(&there, 0)).is_none());
            assert_eq!(self.lists(&there), [[5.0, 1.0, 2.0]], "it says what it said");
        }

        fn has_a_number_of_its_own_after_undo(&self) {
            let mut before = self.font(&["a", "b"], &[&[1.0, 2.0]]);
            let mut ids = Ids::default();
            ids.number(&mut before, None);
            for expected in [3, 4] {
                // One is added with a value, and undo takes it back.
                let mut next = before.clone();
                K::defs_mut(&mut next).edit().push((self.def)("d"));
                let id = K::defs(&next)[2].id();
                K::values_mut(&mut Arc::make_mut(&mut next.masters)[0]).set(id, (self.value)(9.0));
                ids.number(&mut next, Some(&before));
                assert_eq!(K::defs(&next)[2].id().number(), expected);
                assert_eq!(self.lists(&next), [[1.0, 2.0, 9.0]], "the value goes along");
            }
        }

        fn written_back_is_no_change(&self) {
            let before = self.font(&["a", "b"], &[&[1.0, 2.0]]);
            let mut font = before.clone();
            let same = K::defs(&font)[1].clone();
            K::defs_mut(&mut font).edit()[1] = same;
            assert!(!K::defs(&font).shares(K::defs(&before)) && font.same_as(&before));
            assert!(self.font(&["a", "b"], &[&[1.0, 2.0]]).same_as(&before), "a font read by itself");
            K::defs_mut(&mut font).edit().swap(0, 1);
            assert!(!font.same_as(&before));
        }
    }

    #[test]
    fn a_definition_written_back_as_it_was_changes_nothing() {
        METRICS.written_back_is_no_change();
        STEMS.written_back_is_no_change();
        NUMBERS.written_back_is_no_change();
    }

    #[test]
    fn a_value_follows_its_definition_wherever_that_goes() {
        METRICS.follows_its_definition();
        STEMS.follows_its_definition();
        NUMBERS.follows_its_definition();
    }

    #[test]
    fn a_definition_is_the_same_one_in_another_font_when_it_was_only_edited() {
        METRICS.is_known_in_another_font();
        STEMS.is_known_in_another_font();
        NUMBERS.is_known_in_another_font();
    }

    #[test]
    fn a_number_undo_took_back_is_not_given_to_another_definition() {
        METRICS.has_a_number_of_its_own_after_undo();
        STEMS.has_a_number_of_its_own_after_undo();
        NUMBERS.has_a_number_of_its_own_after_undo();
    }
}
