//! Which masters of two fonts go together: one rule for Compare, `document.takeFrom`, From Font, Copy Groups from Font and
//! copied glyphs.
//!
//! Two masters stand at the same place when they have the same values on the axes both fonts have, in the numbers people see
//! ([`mapping`]): what a font calls its weight inside is its own affair. A master goes with the one of its name at its place,
//! else with the only one at its place. Where several fit, none does.
//!
//! A name that each font has once goes before the place, wherever the two stand: a font that states no numbers for people is
//! read by its inner ones, and there the 700 of a light master can be the 700 of a bold one.

use std::collections::{HashMap, HashSet};

use glyphcraft_model::axes::mapping;
use glyphcraft_model::{Font, Master};

use crate::other_font::EXACT;

/// A master as this rule sees it.
pub(crate) struct Stand {
    pub id: String,
    pub name: String,
    /// Its value on each axis of its font, in the numbers people see.
    pub at: Vec<f64>,
}

/// The masters of a font, and the tags of its axes.
pub(crate) struct Stands {
    pub tags: Vec<String>,
    pub masters: Vec<Stand>,
}

/// The place of each axis both fonts have, in the one and in the other.
type Shared = Vec<(usize, usize)>;

/// Where each of `masters` of `font` stands on its axes, in the numbers people see.
pub(crate) fn seen_places<'m>(font: &Font, masters: impl IntoIterator<Item = &'m Master>) -> Vec<Vec<f64>> {
    let maps: Vec<_> = (0..font.axes.len()).map(|i| mapping(font, i)).collect();
    let at = |master: &Master| maps.iter().enumerate().map(|(i, map)| map.to_user(master.location.design(&font.axes, i))).collect();
    masters.into_iter().map(at).collect()
}

impl Stands {
    pub fn of(font: &Font) -> Stands {
        let places = seen_places(font, font.masters.iter());
        let stand = |(master, at): (&Master, Vec<f64>)| Stand { id: master.id.clone(), name: font.master_name(master).to_string(), at };
        Stands { tags: font.axes.iter().map(|axis| axis.tag.clone()).collect(), masters: font.masters.iter().zip(places).map(stand).collect() }
    }

    fn shared(&self, there: &Stands) -> Shared {
        self.tags.iter().enumerate().filter_map(|(i, tag)| Some((i, there.tags.iter().position(|other| other == tag)?))).collect()
    }

    /// The one among these masters that `a`, one of another font, goes with by its place on the `shared` axes (its own first). `None` when
    /// none stands there, or several do and not exactly one of them has its name. In fonts without a common axis only the name says it.
    fn fit(&self, a: &Stand, shared: &[(usize, usize)]) -> Option<&Stand> {
        let there = || self.masters.iter().filter(move |b| same_place(a, b, shared));
        only(there().filter(|b| same_name(a, b))).or_else(|| only(there()).filter(|_| !shared.is_empty()))
    }
}

fn only<T>(mut found: impl Iterator<Item = T>) -> Option<T> {
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

fn same_name(a: &Stand, b: &Stand) -> bool {
    a.name.eq_ignore_ascii_case(&b.name)
}

fn same_place(a: &Stand, b: &Stand, shared: &[(usize, usize)]) -> bool {
    shared.iter().all(|(i, j)| a.at.get(*i).zip(b.at.get(*j)).is_some_and(|(p, q)| (p - q).abs() < EXACT))
}

/// The masters of the two fonts that go together, each once, in the order of `now`: the id here, the id there. Those alike in everything
/// first, in their order, then by a name each font has once, then by the place, where each is the only one for the other.
///
/// An id says something only when both are one document, where it comes first: fonts that have nothing to do with each other all begin at
/// `m01`.
pub(crate) fn masters_in_common(now: &Stands, then: &Stands, one_document: bool) -> Vec<(String, String)> {
    let shared = now.shared(then);
    let back: Shared = shared.iter().map(|(i, j)| (*j, *i)).collect();
    let axes_alike = now.tags == then.tags;
    let once = |a: &Stand, b: &Stand| {
        same_name(a, b) && now.masters.iter().filter(|x| same_name(x, b)).count() == 1 && then.masters.iter().filter(|x| same_name(a, x)).count() == 1
    };
    let mut used: HashSet<&str> = HashSet::new();
    let mut found: HashMap<&str, &str> = HashMap::new();
    for pass in usize::from(!one_document)..4 {
        for a in &now.masters {
            if found.contains_key(a.id.as_str()) {
                continue;
            }
            let free = |b: &&Stand| !used.contains(b.id.as_str());
            let b = match pass {
                0 => then.masters.iter().filter(free).find(|b| a.id == b.id),
                1 => then.masters.iter().filter(free).find(|b| axes_alike && same_name(a, b) && same_place(a, b, &shared)),
                2 => then.masters.iter().filter(free).find(|b| once(a, b)),
                _ => then.fit(a, &shared).filter(free).filter(|b| now.fit(b, &back).is_some_and(|one| one.id == a.id)),
            };
            if let Some(b) = b {
                used.insert(b.id.as_str());
                found.insert(a.id.as_str(), b.id.as_str());
            }
        }
    }
    now.masters.iter().filter_map(|a| found.get(a.id.as_str()).map(|b| (a.id.clone(), (*b).to_string()))).collect()
}

/// For each master of `now`, in its order, the one of `then` whose drawings and kerning it gets: the one it goes with
/// ([`masters_in_common`]), else the one it fits, which can serve several masters here. `None` where nothing says which: a person picks.
pub(crate) fn masters_for(now: &Stands, then: &Stands, common: &[(String, String)]) -> Vec<Option<String>> {
    let shared = now.shared(then);
    let own = |a: &Stand| common.iter().find(|(here, _)| *here == a.id).map(|(_, there)| there.clone());
    now.masters.iter().map(|a| own(a).or_else(|| then.fit(a, &shared).map(|b| b.id.clone()))).collect()
}

/// The master of `then` that the master `here` of `now` goes with ([`masters_for`]).
pub fn master_for(now: &Font, then: &Font, here: &str) -> Option<String> {
    let nth = now.masters.iter().position(|master| master.id == here)?;
    let (now, then) = (Stands::of(now), Stands::of(then));
    let common = masters_in_common(&now, &then, false);
    masters_for(&now, &then, &common).into_iter().nth(nth).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stands(tags: &[&str], masters: &[(&str, &[f64])]) -> Stands {
        let stand = |(nth, (name, at)): (usize, &(&str, &[f64]))| Stand { id: format!("m{nth}"), name: (*name).into(), at: at.to_vec() };
        Stands { tags: tags.iter().map(|tag| (*tag).into()).collect(), masters: masters.iter().enumerate().map(stand).collect() }
    }

    /// What each master of `now` goes with in `then`, by name; "" for none.
    fn found(now: &Stands, then: &Stands) -> Vec<String> {
        let name = |id: String| then.masters.iter().find(|m| m.id == id).unwrap().name.clone();
        let common = masters_in_common(now, then, false);
        masters_for(now, then, &common).into_iter().map(|id| id.map(name).unwrap_or_default()).collect()
    }

    #[test]
    fn a_master_goes_with_the_only_one_that_fits_on_the_axes_both_fonts_have() {
        let wide = || {
            let masters: [(&str, &[f64]); 4] =
                [("6pt Regular", &[6.0, 400.0]), ("6pt Bold", &[6.0, 700.0]), ("72pt Regular", &[72.0, 400.0]), ("72pt Black", &[72.0, 900.0])];
            stands(&["opsz", "wght"], &masters)
        };
        let narrow = stands(&["wght"], &[("Bold", &[700.0]), ("Regular", &[400.0])]);
        assert_eq!(found(&wide(), &narrow), ["Regular", "Bold", "Regular", ""], "one can serve several");
        assert_eq!(found(&narrow, &wide()), ["6pt Bold", ""], "two fit Regular, so none is chosen");
        let common = masters_in_common(&wide(), &narrow, false);
        assert_eq!(common, [("m1".to_string(), "m0".to_string())], "each once, and only where neither has another");

        // Of several at a place the name says which, and a name both have once also where the numbers mean something else.
        let twice = stands(&["opsz", "wght"], &[("Text", &[6.0, 400.0]), ("Regular", &[72.0, 400.0]), ("Bold", &[72.0, 400.0])]);
        assert_eq!(found(&narrow, &twice), ["Bold", "Regular"]);
        // Without a common axis the place says nothing.
        let slanted = stands(&["slnt"], &[("Regular", &[0.0]), ("Italic", &[-10.0])]);
        assert_eq!(found(&narrow, &slanted), ["", "Regular"]);
        assert_eq!(found(&narrow, &stands(&[], &[("Black", &[])])), ["", ""]);
        // Masters alike in everything go by their order.
        let twins = || stands(&["wght"], &[("Regular", &[400.0]), ("Regular", &[400.0])]);
        let pair = |id: &str| (id.to_string(), id.to_string());
        assert_eq!(masters_in_common(&twins(), &twins(), false), [pair("m0"), pair("m1")]);
    }
}
