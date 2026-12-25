//! One value per axis: the place of a master or a style in the design space, that of an intermediate layer, the ranges of an
//! alternate one.
//!
//! A position says which axis each of its values belongs to ([`AxisId`]) and nothing about the order of the axes, which is
//! [`Font::axes`] alone. So putting the axes in another order changes no position. Whoever needs the values as a list, parallel to
//! the axes, asks for it with the axes at hand ([`Keyed::in_order`]), and makes a position from such a list with
//! [`Defs::at`].
//!
//! The numbers of the axes belong to one open document. A font that goes elsewhere takes others: 1, 2, 3 … in the order of its axes
//! to be written ([`Font::as_file`]), those of the other font to be compared with it or put into it ([`Font::with_ids_of`]).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::axis_list::{Def, DefId};
use crate::{Axes, Axis, AxisId, AxisRule, Defs, Font, Layer, LayerAttrs};

/// What a value for each of the definitions `K` says of one it leaves out, such as a position of an axis.
pub trait Missing<K>: Clone {
    /// The value it has for the definition that stands at `place`.
    fn missing(place: usize) -> Self;
}

/// A design coordinate: the reference's defaults, which go by the place of the axis.
impl Missing<AxisId> for f64 {
    fn missing(place: usize) -> f64 {
        if place < 2 { 100.0 } else { 0.0 }
    }
}

/// A coordinate of an intermediate layer: that of its master.
impl Missing<AxisId> for Option<f64> {
    fn missing(_: usize) -> Option<f64> {
        None
    }
}

/// A range of an alternate layer: open at both ends.
impl Missing<AxisId> for AxisRule {
    fn missing(_: usize) -> AxisRule {
        AxisRule::default()
    }
}

/// A value for each of some definitions of the font.
///
/// It may leave out some ([`Missing`]), and it may have values that belong to none, as a file can have more of them than definitions:
/// they are kept, and written back after the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Keyed<K, T> {
    /// Ascending, and as many as `values`.
    keys: Vec<K>,
    values: Vec<T>,
}

/// A value on each of some axes.
pub type PerAxis<T> = Keyed<AxisId, T>;

impl<K, T> Default for Keyed<K, T> {
    fn default() -> Self {
        Keyed { keys: Vec::new(), values: Vec::new() }
    }
}

impl<K: DefId, T> Keyed<K, T> {
    /// What a list in a file stands for, and one in a font that is being made: its definitions have the numbers 1, 2, 3 … in their
    /// order. For a font that is open there is [`Defs::at`].
    pub fn as_read(values: Vec<T>) -> Self {
        Keyed { keys: (1..).map(K::of).take(values.len()).collect(), values }
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// How many values there are, those that belong to no definition included.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// The values in no order that says anything.
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.values.iter()
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.values.clear();
    }

    /// The value for `key`, if there is one.
    pub fn on(&self, key: K) -> Option<&T> {
        self.keys.binary_search(&key).ok().and_then(|at| self.values.get(at))
    }

    pub fn set(&mut self, key: K, value: T) {
        match self.keys.binary_search(&key) {
            Ok(at) => {
                if let Some(old) = self.values.get_mut(at) {
                    *old = value;
                }
            }
            Err(at) => {
                self.keys.insert(at, key);
                self.values.insert(at, value);
            }
        }
    }

    /// Takes the value for `key` out.
    pub fn take(&mut self, key: K) -> Option<T> {
        let at = self.keys.binary_search(&key).ok()?;
        self.keys.remove(at);
        Some(self.values.remove(at))
    }

    fn from_pairs(mut pairs: Vec<(K, T)>) -> Self {
        pairs.sort_by_key(|(key, _)| *key);
        pairs.dedup_by_key(|(key, _)| *key);
        let (keys, values) = pairs.into_iter().unzip();
        Keyed { keys, values }
    }

    /// Whether some definition has another number in `numbers`.
    fn changes_in(&self, numbers: &Numbers<K>) -> bool {
        self.keys.iter().any(|key| numbers.get(key).is_some_and(|to| to != key))
    }

    fn renumber(&mut self, numbers: &Numbers<K>) {
        let old = std::mem::take(self);
        let pairs = old.keys.into_iter().zip(old.values);
        *self = Keyed::from_pairs(pairs.map(|(key, value)| (numbers.get(&key).copied().unwrap_or(key), value)).collect());
    }
}

impl<K: DefId, T: Missing<K>> Keyed<K, T> {
    /// The value for the definition at `place`, also where it is left out.
    pub fn at_place(&self, defs: &[K::Def], place: usize) -> T {
        defs.get(place).and_then(|def| self.on(def.id())).cloned().unwrap_or_else(|| T::missing(place))
    }

    /// Whether the numbers of the definitions are 1, 2, 3 …, so that the values are the list a file has.
    fn is_counted(&self) -> bool {
        self.keys.iter().zip(1..).all(|(key, number)| key.number() == number)
    }

    /// The values as a list parallel to `defs`. It ends at the last definition that has one, and one that is left out before that has the
    /// value this stands for; values that belong to no definition follow after all of them.
    pub fn in_order(&self, defs: &[K::Def]) -> Cow<'_, [T]> {
        // As long as nobody has reordered the definitions, which is nearly always, the values lie as they are asked for.
        if self.keys.iter().zip(defs).all(|(own, def)| *own == def.id()) {
            return Cow::Borrowed(&self.values);
        }
        let own = self.keys.iter().zip(&self.values);
        let loose: Vec<T> = own.filter(|(own, _)| defs.iter().all(|def| def.id() != **own)).map(|(_, value)| value.clone()).collect();
        let named = defs.iter().rposition(|def| self.on(def.id()).is_some()).map_or(0, |last| last + 1);
        let reach = if loose.is_empty() { named } else { defs.len() };
        let on_defs = defs.iter().take(reach).enumerate();
        let mut list: Vec<T> = on_defs.map(|(place, def)| self.on(def.id()).cloned().unwrap_or_else(|| T::missing(place))).collect();
        list.extend(loose);
        Cow::Owned(list)
    }

    /// The list by the numbers of the definitions: the way back from [`Keyed::as_read`]. It says what the values say only in a font
    /// numbered as a file is, so it is for [`write`] alone; whoever else needs a list has the definitions at hand ([`Keyed::in_order`]).
    fn as_written(&self) -> Cow<'_, [T]> {
        let place = |key: &K| usize::try_from(key.number()).unwrap_or(usize::MAX).saturating_sub(1);
        if self.keys.iter().enumerate().all(|(at, key)| place(key) == at) {
            return Cow::Borrowed(&self.values);
        }
        let mut list: Vec<T> = Vec::with_capacity(self.values.len());
        for (key, value) in self.keys.iter().zip(&self.values) {
            // Only a font nobody gave the numbers of a file has gaps wider than a list can be.
            while list.len() < place(key).min(K::MOST) {
                list.push(T::missing(list.len()));
            }
            list.push(value.clone());
        }
        Cow::Owned(list)
    }
}

/// How the values of a master, a style or a layer are written: by the numbers of the definitions, which are their places because a font is
/// always written as a file has it ([`Font::as_file`]). They can't be written by themselves: whoever gives them out as a list asks for
/// their order first ([`Keyed::in_order`]). A master, a style or a layer written without its font has to be numbered as it was read.
pub(crate) fn write<K: DefId, T: Missing<K> + Serialize, S: Serializer>(values: &Keyed<K, T>, s: S) -> Result<S::Ok, S::Error> {
    values.as_written().serialize(s)
}

impl<'de, K: DefId, T: Deserialize<'de>> Deserialize<'de> for Keyed<K, T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::<T>::deserialize(d).map(Keyed::as_read)
    }
}

impl PerAxis<f64> {
    /// The design coordinate on the axis at `place`, also where the position leaves it out or has a value that is no number.
    pub fn design(&self, axes: &[Axis], place: usize) -> f64 {
        let value = axes.get(place).and_then(|axis| self.on(axis.id)).copied();
        value.filter(|v| v.is_finite()).unwrap_or_else(|| <f64 as Missing<AxisId>>::missing(place))
    }
}

impl<D: Def> Defs<D> {
    /// These values, which are parallel to the definitions of this list, each for its own. What there is beyond the last one belongs to
    /// none.
    pub fn at<T>(&self, values: impl IntoIterator<Item = T>) -> Keyed<D::Id, T> {
        let beyond = (self.highest().saturating_add(1)..).map(D::Id::of);
        Keyed::from_pairs(self.iter().map(Def::id).chain(beyond).zip(values).collect())
    }
}

/// What a layer has for each axis. That it has something at all makes it a special layer, so a list never becomes empty by itself.
impl<T: Missing<AxisId> + PartialEq> PerAxis<T> {
    /// As a file has it, in the order of `axes`: a list from the first axis on, without what says nothing at its end.
    fn listed(&self, axes: &[Axis]) -> PerAxis<T> {
        let mut list = self.in_order(axes).into_owned();
        while list.len() > 1 && list.last().is_some_and(|last| *last == T::missing(list.len() - 1)) {
            list.pop();
        }
        PerAxis::as_read(list)
    }

    /// Takes the value on `gone` out, and what then says nothing at the end. Where nothing is left, an entry that says nothing stays, on
    /// the first of the axes `left`.
    fn give_up(&mut self, gone: AxisId, left: &[Axis]) {
        if self.take(gone).is_none() {
            return;
        }
        for (place, axis) in left.iter().enumerate().rev() {
            match self.on(axis.id) {
                Some(last) if *last == T::missing(place) => self.take(axis.id),
                Some(_) => break,
                None => continue,
            };
        }
        if self.is_empty() {
            self.set(left.first().map_or(gone, |axis| axis.id), T::missing(0));
        }
    }
}

/// A layer that goes somewhere without its font, as text on the clipboard does, says the order of its values by their numbers alone.
impl Layer {
    /// Numbers what the layer has per axis 1, 2, 3 … in the order of `axes`, those of its font.
    pub fn leave_axes(&mut self, axes: &[Axis]) {
        let attrs = &mut self.info.attrs;
        attrs.coordinates = PerAxis::as_read(attrs.coordinates.in_order(axes).into_owned());
        attrs.axis_rules = PerAxis::as_read(attrs.axis_rules.in_order(axes).into_owned());
    }

    /// The way back, onto `axes`: the first value belongs to the first of them, and so on.
    pub fn join_axes(&mut self, axes: &Axes) {
        let attrs = &mut self.info.attrs;
        attrs.coordinates = axes.at(attrs.coordinates.as_written().into_owned());
        attrs.axis_rules = axes.at(attrs.axis_rules.as_written().into_owned());
    }
}

impl Font {
    /// The axes a text names by their tags, for its layers to join ([`Layer::join_axes`]): an axis with the tag of one of this font is
    /// that axis, and any other is none of its axes.
    pub fn axes_by_tags(&self, tags: &[String]) -> Axes {
        let mut named = Font::new("");
        named.axes = tags.iter().map(|tag| Axis { tag: tag.clone(), ..Axis::default() }).collect();
        let mut axes = named.with_ids_of(&[self]).axes.clone();
        // What a layer has beyond the axes of the text must not come to belong to one here.
        axes.count_from(self.axes.highest().max(self.highest_axis_named(None)));
        axes
    }
}

/// The number each definition gets, by the one it has.
type Numbers<K = AxisId> = BTreeMap<K, K>;

/// The axes what a layer has per axis names.
fn named_by(attrs: &LayerAttrs) -> impl Iterator<Item = AxisId> {
    attrs.coordinates.keys.iter().chain(&attrs.axis_rules.keys).copied()
}

impl Font {
    /// Gives the axes other numbers, in the list and in every position.
    pub(crate) fn renumber_axes(&mut self, numbers: &Numbers) {
        if numbers.iter().all(|(from, to)| from == to) {
            return;
        }
        self.axes.renumber(numbers);
        if self.masters.iter().any(|m| m.location.changes_in(numbers)) {
            Arc::make_mut(&mut self.masters).iter_mut().for_each(|m| m.location.renumber(numbers));
        }
        if self.instances.iter().any(|style| style.location.changes_in(numbers)) {
            Arc::make_mut(&mut self.instances).iter_mut().for_each(|style| style.location.renumber(numbers));
        }
        let changes = |attrs: &LayerAttrs| attrs.coordinates.changes_in(numbers) || attrs.axis_rules.changes_in(numbers);
        self.change_layers(changes, |attrs| {
            attrs.coordinates.renumber(numbers);
            attrs.axis_rules.renumber(numbers);
        });
    }

    /// Changes what the layers have per axis, of those that need it. A glyph without such a layer stays shared.
    fn change_layers(&mut self, needs: impl Fn(&LayerAttrs) -> bool, change: impl Fn(&mut LayerAttrs)) {
        for i in 0..self.glyphs.len() {
            if self.glyphs.as_arcs().get(i).is_none_or(|glyph| !glyph.layers.iter().any(|layer| needs(&layer.info.attrs))) {
                continue;
            }
            if let Some(mut glyph) = self.glyphs.get_mut_at(i) {
                glyph.layers.iter_mut().filter(|layer| needs(&layer.info.attrs)).for_each(|layer| change(&mut layer.info.attrs));
            }
        }
    }

    /// The axes positions of masters and styles name, each as often as they do.
    fn axes_named(&self) -> impl Iterator<Item = AxisId> {
        let masters = self.masters.iter().flat_map(|m| &m.location.keys);
        masters.chain(self.instances.iter().flat_map(|style| &style.location.keys)).copied()
    }

    /// The highest number an axis is named by, in a position or in a layer. `counted` is an earlier state in which they were
    /// counted: a glyph that stands there as well isn't looked at again.
    pub(crate) fn highest_axis_named(&self, counted: Option<&Font>) -> u32 {
        let old = counted.map(|font| font.glyphs.as_arcs()).unwrap_or_default();
        let new = self.glyphs.as_arcs().iter().enumerate().filter(|(i, glyph)| old.get(*i).is_none_or(|old| !Arc::ptr_eq(old, glyph)));
        let layers = new.flat_map(|(_, glyph)| &glyph.layers).flat_map(|layer| named_by(&layer.info.attrs));
        self.axes_named().chain(layers).map(DefId::number).max().unwrap_or(0)
    }

    /// The numbers positions name that no axis has, ascending.
    fn loose_axes(&self) -> Vec<AxisId> {
        let layers = self.glyphs.iter().flat_map(|glyph| &glyph.layers).flat_map(|layer| named_by(&layer.info.attrs));
        let mut loose: Vec<AxisId> = self.axes_named().chain(layers).filter(|id| self.axes.place(*id).is_none()).collect();
        loose.sort_unstable();
        loose.dedup();
        loose
    }

    /// The font with its axes numbered 1, 2, 3 … as they stand now and every position a list from the first on, which is how a file
    /// has it and how it is read again. A font is serialized through it, every writer of a file format starts with it, and so does
    /// whoever compares an open font with one that was read by itself.
    pub fn as_file(&self) -> Cow<'_, Font> {
        let axes = || self.axes.iter().zip(1..).all(|(axis, number)| axis.id.number() == number);
        let positions = || self.masters.iter().map(|m| &m.location).chain(self.instances.iter().map(|s| &s.location)).all(PerAxis::is_counted);
        let layers = || {
            let mut layers = self.glyphs.iter().flat_map(|glyph| &glyph.layers).map(|layer| &layer.info.attrs);
            layers.all(|attrs| attrs.coordinates.is_counted() && attrs.axis_rules.is_counted())
        };
        if axes() && positions() && layers() {
            return Cow::Borrowed(self);
        }
        let mut font = self.clone();
        let listed = |position: &mut PerAxis<f64>| *position = PerAxis::as_read(position.in_order(&self.axes).into_owned());
        Arc::make_mut(&mut font.masters).iter_mut().for_each(|m| listed(&mut m.location));
        Arc::make_mut(&mut font.instances).iter_mut().for_each(|style| listed(&mut style.location));
        let needs =
            |attrs: &LayerAttrs| attrs.coordinates != attrs.coordinates.listed(&self.axes) || attrs.axis_rules != attrs.axis_rules.listed(&self.axes);
        font.change_layers(needs, |attrs| {
            attrs.coordinates = attrs.coordinates.listed(&self.axes);
            attrs.axis_rules = attrs.axis_rules.listed(&self.axes);
        });
        font.axes = self.axes.iter().map(|axis| Axis { id: AxisId::default(), ..axis.clone() }).collect();
        Cow::Owned(font)
    }

    /// The font with its axes numbered as in `others`, which are states of one document, so that its masters, styles and layers can
    /// be compared with theirs and put there. An axis with the tag of one of theirs is that axis, looked for in their order; any
    /// other gets a number none of them gave.
    pub fn with_ids_of(&self, others: &[&Font]) -> Cow<'_, Font> {
        self.with_ids_above(0, others)
    }

    /// [`Font::with_ids_of`], where the numbers up to `given` were given already, also those no font of `others` has.
    pub(crate) fn with_ids_above(&self, given: u32, others: &[&Font]) -> Cow<'_, Font> {
        let mut known: Vec<(&str, AxisId)> = others.iter().flat_map(|other| other.axes.iter()).map(|axis| (axis.tag.as_str(), axis.id)).collect();
        let taken: Vec<AxisId> = known.iter().map(|(_, id)| *id).collect();
        let mut highest = others.iter().map(|other| other.axes.highest().max(other.highest_axis_named(None))).fold(given, u32::max);
        let mut next = || {
            highest = highest.saturating_add(1);
            AxisId::of(highest)
        };
        let mut numbers = Numbers::new();
        for axis in self.axes.iter() {
            let there = known.iter().find(|(tag, _)| *tag == axis.tag).map(|(_, id)| *id);
            known.retain(|(_, id)| Some(*id) != there);
            numbers.insert(axis.id, there.unwrap_or_else(&mut next));
        }
        // A value that belongs to no axis on either side stays comparable: the first of them is the first there. It must not come to
        // belong to an axis there.
        let loose = self.loose_axes();
        let there = others.first().filter(|_| !loose.is_empty()).map(|other| other.loose_axes()).unwrap_or_default();
        for (nth, loose) in loose.into_iter().enumerate() {
            let free = |id: &AxisId| !taken.contains(id) && !numbers.values().any(|to| to == id);
            let to = there.get(nth).copied().filter(free).or(Some(loose).filter(free));
            numbers.insert(loose, to.unwrap_or_else(&mut next));
        }
        if numbers.iter().all(|(from, to)| from == to) {
            return Cow::Borrowed(self);
        }
        let mut font = self.clone();
        font.renumber_axes(&numbers);
        font.axes.count_from(highest);
        Cow::Owned(font)
    }

    /// The font, an earlier state of a document, for what goes from it into `now`, the document as it is: an axis that is there no
    /// longer, but for which one with the same tag came since, is that one.
    pub fn for_state(&self, now: &Font) -> Cow<'_, Font> {
        let mut numbers = Numbers::new();
        let mut came: Vec<&Axis> = now.axes.iter().filter(|axis| self.axes.place(axis.id).is_none()).collect();
        for axis in self.axes.iter().filter(|axis| now.axes.place(axis.id).is_none()) {
            if let Some(at) = came.iter().position(|one| one.tag == axis.tag) {
                numbers.insert(axis.id, came.remove(at).id);
            }
        }
        if numbers.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut font = self.clone();
        font.renumber_axes(&numbers);
        Cow::Owned(font)
    }

    /// Takes the values on `gone` out of every position and every layer: the axis is in the font no longer. An intermediate or
    /// alternate layer stays one.
    pub fn forget_axis(&mut self, gone: AxisId) {
        if self.masters.iter().any(|m| m.location.on(gone).is_some()) {
            Arc::make_mut(&mut self.masters).iter_mut().for_each(|m| {
                m.location.take(gone);
            });
        }
        if self.instances.iter().any(|style| style.location.on(gone).is_some()) {
            Arc::make_mut(&mut self.instances).iter_mut().for_each(|style| {
                style.location.take(gone);
            });
        }
        let axes = self.axes.clone();
        self.change_layers(
            |attrs| named_by(attrs).any(|axis| axis == gone),
            |attrs| {
                attrs.coordinates.give_up(gone, &axes);
                attrs.axis_rules.give_up(gone, &axes);
            },
        );
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use crate::{Glyph, GlyphTable, Instance, Master};

    fn axis(tag: &str) -> Axis {
        Axis { name: tag.into(), tag: tag.into(), ..Axis::default() }
    }

    /// A master and a style of these positions on the axes `tags`, with the numbers a font has that was just read.
    fn font(tags: &[&str], master: &[f64], style: &[f64]) -> Font {
        let mut font = Font::new("Places");
        font.axes = tags.iter().map(|tag| axis(tag)).collect();
        font.masters = Arc::new(vec![Master { id: "m".into(), location: font.axes.at(master.to_vec()), ..Master::default() }]);
        font.instances = Arc::new(vec![Instance { location: font.axes.at(style.to_vec()), ..Instance::default() }]);
        font
    }

    fn places(font: &Font) -> (Vec<f64>, Vec<f64>) {
        let list = |place: &PerAxis<f64>| place.in_order(&font.axes).into_owned();
        (list(&font.masters[0].location), list(&font.instances[0].location))
    }

    #[test]
    fn a_position_follows_its_axes_wherever_they_go() {
        let mut font = font(&["wght", "wdth", "opsz"], &[400.0, 75.0, 12.0], &[700.0]);
        let bare = font.masters.clone();
        font.axes.edit().rotate_right(1);
        assert_eq!(font.masters, bare, "the order is in the list of the axes alone");
        assert_eq!(font.axes.iter().map(|a| a.tag.as_str()).collect::<Vec<_>>(), ["opsz", "wght", "wdth"]);
        // The style leaves out two axes: the one before the last it names is written with what leaving it out says there.
        assert_eq!(places(&font), (vec![12.0, 400.0, 75.0], vec![100.0, 700.0]));
        font.axes.edit().insert(1, axis("slnt"));
        assert_eq!(places(&font).0, [12.0, 100.0, 400.0, 75.0]);
        let gone = font.axes.edit().remove(0).id;
        Arc::make_mut(&mut font.masters)[0].location.take(gone);
        assert_eq!(places(&font).0, [100.0, 400.0, 75.0]);
    }

    #[test]
    fn a_font_is_written_in_the_order_of_its_axes_and_read_again_the_same() {
        // Positions as long as the axes, shorter, empty, and longer.
        for (master, style) in [(vec![1.0, 2.0, 3.0], vec![4.0]), (vec![], vec![5.0, 6.0]), (vec![1.0, 2.0, 3.0, 8.0, 9.0], vec![4.0, 5.0, 6.0, 7.0])]
        {
            let read = font(&["wght", "wdth", "opsz"], &master, &style);
            assert!(matches!(read.as_file(), Cow::Borrowed(_)), "{master:?}: a font as it was read is as a file has it");
            let json = serde_json::to_value(&read).unwrap();
            let list = |v: &serde_json::Value| v.as_array().map_or(0, Vec::len);
            assert_eq!((list(&json["masters"][0]["location"]), list(&json["instances"][0]["location"])), (master.len(), style.len()));
            assert_eq!(serde_json::from_value::<Font>(json).unwrap(), read);

            let mut moved = read.clone();
            moved.axes.edit().swap(0, 2);
            let again: Font = serde_json::from_value(serde_json::to_value(&moved).unwrap()).unwrap();
            assert_eq!(places(&again), places(&moved), "{master:?}");
            assert_eq!(again, *moved.as_file());
            assert_ne!(again.axes, moved.axes, "the numbers of the two are not the same");
            // What the file had to fill in is told from what the open font leaves out; there is nothing of that in the longest.
            let whole = master.len() > 3;
            assert_eq!(*again.with_ids_of(&[&moved]) == moved, whole, "{master:?}");
        }
    }

    #[test]
    fn a_font_read_and_then_changed_is_written_with_the_right_values() {
        type Change = fn(&mut Font);
        let changes: [(&str, Change, &[&str], &[f64], &[f64]); 5] = [
            ("reordered", |f| f.axes.edit().rotate_right(1), &["opsz", "wght", "wdth"], &[12.0, 400.0, 75.0], &[8.0, 700.0, 90.0]),
            (
                "added in front",
                |f| {
                    f.axes.edit().insert(0, axis("slnt"));
                    let id = f.axes[0].id;
                    Arc::make_mut(&mut f.masters)[0].location.set(id, -5.0);
                    Arc::make_mut(&mut f.instances)[0].location.set(id, -9.0);
                },
                &["slnt", "wght", "wdth", "opsz"],
                &[-5.0, 400.0, 75.0, 12.0],
                &[-9.0, 700.0, 90.0, 8.0],
            ),
            (
                "the first removed",
                |f| {
                    let gone = f.axes.edit().remove(0).id;
                    f.forget_axis(gone);
                },
                &["wdth", "opsz"],
                &[75.0, 12.0],
                &[90.0, 8.0],
            ),
            (
                "one removed, one added, reordered",
                |f| {
                    let gone = f.axes.edit().remove(1).id;
                    f.forget_axis(gone);
                    f.axes.edit().push(axis("slnt"));
                    let id = f.axes[2].id;
                    Arc::make_mut(&mut f.masters)[0].location.set(id, -5.0);
                    Arc::make_mut(&mut f.instances)[0].location.set(id, -9.0);
                    f.axes.edit().reverse();
                },
                &["slnt", "opsz", "wght"],
                &[-5.0, 12.0, 400.0],
                &[-9.0, 8.0, 700.0],
            ),
            ("not changed", |_| {}, &["wght", "wdth", "opsz"], &[400.0, 75.0, 12.0], &[700.0, 90.0, 8.0]),
        ];
        let read = font(&["wght", "wdth", "opsz"], &[400.0, 75.0, 12.0], &[700.0, 90.0, 8.0]);
        let read: Font = serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
        for (what, change, tags, master, style) in changes {
            let mut font = read.clone();
            change(&mut font);
            let json = serde_json::to_value(&font).unwrap();
            let list = |v: &serde_json::Value| v.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect::<Vec<_>>();
            assert_eq!(json["axes"].as_array().unwrap().iter().map(|a| a["tag"].as_str().unwrap()).collect::<Vec<_>>(), tags, "{what}");
            assert_eq!((list(&json["masters"][0]["location"]), list(&json["instances"][0]["location"])), (master.to_vec(), style.to_vec()), "{what}");
        }
    }

    /// A font with the axes wght, wdth and opsz, as it is once opened, and a layer of a glyph for everything one can say per axis.
    fn layered() -> Font {
        let mut font = font(&["wght", "wdth", "opsz"], &[400.0, 75.0, 12.0], &[700.0, 90.0, 8.0]);
        let up_to = |max: f64| AxisRule { min: None, max: Some(max) };
        let between = |list: &[Option<f64>]| LayerAttrs { coordinates: PerAxis::as_read(list.to_vec()), ..LayerAttrs::default() };
        let all = [
            between(&[Some(500.0), None, Some(8.0)]),
            between(&[None, None, Some(12.0)]),
            between(&[None]),
            between(&[Some(1.0), Some(2.0), Some(3.0), Some(9.0)]),
            LayerAttrs { axis_rules: PerAxis::as_read(vec![AxisRule::default(), up_to(90.0)]), ..LayerAttrs::default() },
        ];
        let mut glyph = Glyph::new("special");
        for (n, attrs) in all.into_iter().enumerate() {
            let mut layer = Layer { id: format!("special-{n}"), ..Layer::new("m", 500.0) };
            layer.info.attrs = attrs;
            glyph.layers.push(layer);
        }
        font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(Glyph::new("plain")), Arc::new(glyph)]);
        let highest = font.highest_axis_named(None);
        font.axes.count_from(highest);
        font
    }

    /// What a file has for each layer of [`layered`]: its coordinates, or its ranges where it has none.
    fn written(font: &Font) -> Vec<serde_json::Value> {
        let json = serde_json::to_value(font).unwrap();
        let glyphs = json["glyphs"].as_array().unwrap();
        let layers = glyphs.iter().find(|glyph| glyph["name"] == "special").unwrap()["layers"].as_array().unwrap();
        let list = |attrs: &serde_json::Value| attrs.get("coordinates").or(attrs.get("axis_rules")).cloned().unwrap_or_default();
        layers.iter().map(|layer| list(&layer["info"]["attrs"])).collect()
    }

    /// An intermediate layer that says nothing more on any axis stays one, as does an alternate one: without an entry they would be
    /// layers of no kind.
    #[test]
    fn what_a_layer_says_goes_with_its_axes_and_it_stays_a_special_layer() {
        use serde_json::json;
        type Change = fn(&mut Font);
        fn remove(font: &mut Font, at: usize) {
            let gone = font.axes.edit().remove(at).id;
            font.forget_axis(gone);
        }
        let open = json!({});
        let narrow = json!({"max": 90.0});
        let cases: [(&str, Change, [serde_json::Value; 5]); 6] = [
            (
                "not changed",
                |_| {},
                [json!([500.0, null, 8.0]), json!([null, null, 12.0]), json!([null]), json!([1.0, 2.0, 3.0, 9.0]), json!([open, narrow])],
            ),
            (
                "the last removed",
                |font| remove(font, 2),
                [json!([500.0]), json!([null]), json!([null]), json!([1.0, 2.0, 9.0]), json!([open, narrow])],
            ),
            (
                "the first removed",
                |font| remove(font, 0),
                [json!([null, 8.0]), json!([null, 12.0]), json!([null]), json!([2.0, 3.0, 9.0]), json!([narrow])],
            ),
            ("all removed", |font| (0..3).for_each(|_| remove(font, 0)), [json!([null]), json!([null]), json!([null]), json!([9.0]), json!([open])]),
            (
                "reordered",
                |font| font.axes.edit().rotate_right(1),
                [json!([8.0, 500.0]), json!([12.0]), json!([null]), json!([3.0, 1.0, 2.0, 9.0]), json!([open, open, narrow])],
            ),
            (
                "added in front",
                |font| font.axes.edit().insert(0, axis("slnt")),
                [
                    json!([null, 500.0, null, 8.0]),
                    json!([null, null, null, 12.0]),
                    json!([null]),
                    json!([null, 1.0, 2.0, 3.0, 9.0]),
                    json!([open, open, narrow]),
                ],
            ),
        ];
        for (what, change, expected) in cases {
            let mut font = layered();
            let plain = font.glyphs.as_arcs()[0].clone();
            change(&mut font);
            assert_eq!(written(&font), expected, "{what}");
            let again: Font = serde_json::from_value(serde_json::to_value(&font).unwrap()).unwrap();
            assert_eq!(again, *font.as_file(), "{what}, read again");
            assert_eq!(written(&again), expected, "{what}, written again");
            assert!(Arc::ptr_eq(&plain, &font.glyphs.as_arcs()[0]), "{what}: a glyph without such a layer is not touched");
        }
    }

    #[test]
    fn a_layer_that_goes_as_text_says_the_same_when_it_comes_back() {
        let mut font = layered();
        font.axes.edit().rotate_right(1);
        let says = |layer: &Layer, axes: &Axes| -> Vec<(Option<f64>, AxisRule)> {
            let attrs = &layer.info.attrs;
            (0..axes.len()).map(|place| (attrs.coordinates.at_place(axes, place), attrs.axis_rules.at_place(axes, place))).collect()
        };
        let swapped = ["wdth", "XHGT", "opsz"].map(str::to_string);
        for layer in &font.glyphs.get("special").unwrap().layers {
            let mut gone = layer.clone();
            gone.leave_axes(&font.axes);
            let text = serde_json::to_string(&gone).unwrap();
            let mut back: Layer = serde_json::from_str(&text).unwrap();
            assert_eq!(back, gone, "the numbers are those a text has");
            back.join_axes(&font.axes);
            assert_eq!(says(&back, &font.axes), says(layer, &font.axes), "{text}");
        }
        // The text names its axes, in an order of its own, one of them unknown here, and says more than it names.
        let mut layer = Layer::new("m", 500.0);
        layer.info.attrs.coordinates = PerAxis::as_read(vec![Some(80.0), Some(5.0), Some(9.0), Some(7.0)]);
        let mut there = layer.clone();
        there.join_axes(&font.axes_by_tags(&swapped));
        let coordinates = |layer: &Layer| says(layer, &font.axes).into_iter().map(|(at, _)| at).collect::<Vec<_>>();
        assert_eq!(coordinates(&there), [Some(9.0), None, Some(80.0)]);
        assert_eq!(there.info.attrs.coordinates.len(), 4, "what belongs to none of our axes is kept");
        // The same where all the axes it names have the numbers they have here.
        let mut there = layer;
        let read = layered();
        there.join_axes(&read.axes_by_tags(&["wght".to_string()]));
        assert_eq!(there.info.attrs.coordinates.in_order(&read.axes).into_owned(), [Some(80.0), None, None, Some(5.0), Some(9.0), Some(7.0)]);
    }

    #[test]
    fn a_font_with_the_numbers_of_another_can_be_compared_with_it() {
        let ours = font(&["wght", "wdth"], &[400.0, 75.0], &[700.0, 100.0]);
        // The same axes in another order, with one we have not.
        let theirs = font(&["opsz", "wdth", "wght"], &[12.0, 75.0, 400.0], &[8.0, 100.0, 700.0]);
        let there = theirs.with_ids_of(&[&ours]);
        assert_eq!(places(&there), places(&theirs), "it says what it said");
        for (own, taken) in [(0, 2), (1, 1)] {
            let (own, taken) = (ours.axes[own].id, there.axes[taken].id);
            assert_eq!(own, taken);
            assert_eq!(ours.masters[0].location.on(own), there.masters[0].location.on(own));
        }
        assert!(ours.axes.place(there.axes[0].id).is_none());
        // A value that belongs to no axis there belongs to none here, although we have an axis by its number.
        let long = font(&["wght"], &[400.0, 5.0], &[]);
        let there = long.with_ids_of(&[&ours]);
        assert_eq!(there.masters[0].location.on(ours.axes[1].id), None);
        assert_eq!(places(&there).0, [400.0, 5.0]);
    }

    #[test]
    fn of_several_states_of_a_document_each_can_name_the_axis() {
        let base = font(&["wght", "wdth"], &[400.0, 75.0], &[]);
        // Since then the document got an axis and another tag for one; the file got an axis of its own and the same new one.
        let mut now = base.clone();
        now.axes.edit().push(axis("opsz"));
        now.axes.edit()[1].tag = "WDTH".into();
        let disk = font(&["slnt", "opsz", "wdth", "wght", "wght"], &[-5.0, 12.0, 75.0, 400.0, 1.0], &[]);
        let disk = disk.with_ids_of(&[&base, &now]);
        let numbers: Vec<u32> = disk.axes.iter().map(|axis| axis.id.number()).collect();
        assert_eq!(numbers, [4, 3, 2, 1, 5], "the second of two with one tag is another axis");
        assert_eq!(places(&disk).0, [-5.0, 12.0, 75.0, 400.0, 1.0]);
    }

    #[test]
    fn an_axis_that_goes_takes_its_values_along() {
        let mut font = font(&["wght", "wdth"], &[400.0, 75.0], &[700.0]);
        let (masters, gone) = (font.masters.clone(), font.axes[1].id);
        font.axes.edit().remove(1);
        assert_eq!(places(&font).0, [400.0, 75.0], "a value without an axis is kept");
        let styles = font.instances.clone();
        font.forget_axis(gone);
        assert_eq!(places(&font).0, [400.0]);
        assert_ne!(font.masters, masters);
        assert!(Arc::ptr_eq(&font.instances, &styles), "a list without such a value is not touched");
    }
}
