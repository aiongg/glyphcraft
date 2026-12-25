//! A place on the axes of a font: what a line of Edit, or a side of the window, stands at.
//!
//! No axis is special here: a [`Stand`] has a value for each of them, the weight and any the designer made up alike. It is a
//! value by itself, unlike a place in the row of weights, which says something only beside its row
//! ([`super::store::View::weight`]).
//!
//! | Wish | Call |
//! |---|---|
//! | A place that can be shown, whatever was asked for | [`Stand::fitted`] |
//! | The same, held by the master that stands there | [`Stand::settled`] |
//! | The same place once the masters or axes changed | [`Stand::carried`] |
//! | The font as it is there | [`crate::places::PlaceCx::view_at`] |

use glyphcraft_model::{Axis, Font, Master, axes};

use super::weights::{APART, Weight};

/// A place on the axes. Two are equal when they are [`APART`] on no axis and have the same master.
#[derive(Clone, Debug, Default)]
pub struct Stand {
    /// A design value for each axis, in the order of the font. A font without axes has none.
    values: Vec<f64>,
    /// The master one stands at. It tells masters at one spot from each other, and is what one goes along with when that master
    /// moves.
    master: Option<String>,
}

impl PartialEq for Stand {
    fn eq(&self, other: &Stand) -> bool {
        self.master == other.master && same(&self.values, &other.values)
    }
}

/// Whether two places are one on every axis.
pub fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < APART)
}

/// Where a master of `font` stands, with a value for every axis.
pub fn values_of(font: &Font, master: &Master) -> Vec<f64> {
    (0..font.axes.len()).map(|i| master.location.design(&font.axes, i)).collect()
}

/// The master the font starts from.
fn origin(font: &Font) -> Option<&Master> {
    axes::origin(font).or(font.masters.first())
}

impl Stand {
    /// The place `values`, with `master` as the one that is asked for there. It may come from a file or a command:
    /// [`Stand::settled`] makes a place of the font of it.
    pub fn new(values: Vec<f64>, master: Option<String>) -> Stand {
        Stand { values, master }
    }

    /// Where a weight of the row stands.
    pub fn of(weight: &Weight) -> Stand {
        Stand { values: weight.location.clone(), master: weight.drawn.clone() }
    }

    /// Where a master is drawn; `None` for one the font lacks.
    pub fn at_master(font: &Font, id: &str) -> Option<Stand> {
        let master = font.master(id).ok()?;
        Some(Stand { values: values_of(font, master), master: Some(master.id.clone()) }.fitted(font))
    }

    /// Where the font starts from.
    pub fn home(font: &Font) -> Stand {
        origin(font).and_then(|master| Stand::at_master(font, &master.id)).unwrap_or_default()
    }

    /// The design value on each axis.
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    pub fn master(&self) -> Option<&str> {
        self.master.as_deref()
    }

    /// Whether two places are one on every axis, and no two masters at one spot are meant. One that was carried along to where a
    /// master stands names none ([`Stand::settled`]).
    pub fn meets(&self, other: &Stand) -> bool {
        let one = self.master.is_none() || other.master.is_none() || self.master == other.master;
        one && same(&self.values, &other.values)
    }

    /// The same place but for the value on the axis at the place `axis` of the font.
    pub fn with(&self, axis: usize, value: f64) -> Stand {
        let mut to = self.clone();
        if let Some(slot) = to.values.get_mut(axis) {
            *slot = value;
        }
        to
    }

    /// The nearest place that `font` can show: a value for each of its axes, inside those of its masters. A value that is
    /// missing or no number is where the font starts from. A master that is gone or stands elsewhere is left out; without axes,
    /// where only the master says anything, it is then the one the font starts from.
    pub fn fitted(mut self, font: &Font) -> Stand {
        let Some(origin) = origin(font) else { return Stand::default() };
        self.values.truncate(font.axes.len());
        for i in 0..font.axes.len() {
            let home = origin.location.design(&font.axes, i);
            let (low, high) = font.masters.iter().fold((home, home), |(low, high), master| {
                let v = master.location.design(&font.axes, i);
                (low.min(v), high.max(v))
            });
            let fit = |v: f64| if v.is_finite() { v.clamp(low, high) } else { home };
            match self.values.get_mut(i) {
                Some(v) => *v = fit(*v),
                None => self.values.push(home),
            }
        }
        let there = |id: &String| font.master(id).is_ok_and(|master| same(&values_of(font, master), &self.values));
        self.master = self.master.take().filter(there);
        if font.axes.is_empty() && self.master.is_none() {
            self.master = Some(origin.id.clone());
        }
        self
    }

    /// [`Stand::fitted`], held by the master that is drawn exactly there: the one that was asked for, else the first in the
    /// order of the font. For a place somebody goes to, and never for one that is carried along with a change of the font: a
    /// master that passes over a line does not take it along.
    pub fn settled(self, font: &Font) -> Stand {
        let mut to = self.fitted(font);
        if to.master.is_none() {
            to.master = font.masters.iter().find(|master| same(&values_of(font, master), &to.values)).map(|master| master.id.clone());
        }
        to
    }

    /// Where one stands once the masters or the axes went from those of `before` to those of `now`. At a master one goes along
    /// with it. Elsewhere the values stay, each with its axis whatever its place among the others is; on a new axis it is where
    /// the font starts from.
    pub fn carried(&self, before: &Font, now: &Font) -> Stand {
        if let Some(there) = self.master.as_ref().and_then(|id| Stand::at_master(now, id)) {
            return there;
        }
        let values = if before.axes.shares(&now.axes) {
            self.values.clone()
        } else {
            // Of several axes with one tag each goes by its number among them.
            let old = |(i, axis): (usize, &Axis)| {
                let nth = now.axes.iter().take(i).filter(|other| other.tag == axis.tag).count();
                let there = before.axes.iter().zip(&self.values).filter(|(other, _)| other.tag == axis.tag).nth(nth);
                // What is no number is fitted to where the font starts from.
                there.map_or(f64::NAN, |(_, v)| *v)
            };
            now.axes.iter().enumerate().map(old).collect()
        };
        Stand { values, master: None }.fitted(now)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use glyphcraft_model::PerAxis;
    use std::sync::Arc;

    use super::*;

    /// A font with these axes and a master at each of `places`, called `m0`, `m1` …; it starts from the first.
    fn font(tags: &[&str], places: &[&[f64]]) -> Font {
        let mut font = Font::new("Stands");
        font.axes = tags.iter().map(|tag| Axis { name: (*tag).into(), tag: (*tag).into(), ..Axis::default() }).collect();
        let one = font.masters.first().unwrap().clone();
        let masters = places.iter().enumerate().map(|(i, at)| Master { id: format!("m{i}"), location: PerAxis::as_read(at.to_vec()), ..one.clone() });
        font.masters = Arc::new(masters.collect());
        font
    }

    fn at(values: &[f64], master: Option<&str>) -> Stand {
        Stand::new(values.to_vec(), master.map(str::to_string))
    }

    #[test]
    fn a_place_is_one_the_font_can_show_on_every_axis() {
        // The axis GRAD has one value only, opsz none of its own drawings at a corner, and there is no weight.
        let font = font(&["opsz", "SOFT", "GRAD"], &[&[18.0, 0.0, 5.0], &[72.0, 0.0, 5.0], &[18.0, 100.0, 5.0]]);
        let cases: [(&[f64], [f64; 3]); 7] = [
            (&[30.0, 40.0, 5.0], [30.0, 40.0, 5.0]),
            (&[6.0, 400.0, 9.0], [18.0, 100.0, 5.0]),
            (&[f64::NAN, f64::INFINITY, f64::NEG_INFINITY], [18.0, 0.0, 5.0]),
            (&[72.0], [72.0, 0.0, 5.0]),
            (&[], [18.0, 0.0, 5.0]),
            (&[72.0, 100.0, 5.0], [72.0, 100.0, 5.0]),
            (&[30.0, 40.0, 5.0, 8.0], [30.0, 40.0, 5.0]),
        ];
        for (asked, there) in cases {
            assert_eq!(at(asked, None).fitted(&font), at(&there, None), "{asked:?}");
        }
        assert_eq!(Stand::home(&font), at(&[18.0, 0.0, 5.0], Some("m0")));
    }

    #[test]
    fn a_place_is_held_by_the_master_drawn_there_and_by_no_other() {
        let mut font = font(&["wght", "opsz"], &[&[400.0, 18.0], &[700.0, 18.0], &[700.0, 18.0], &[700.0, 72.0]]);
        // Two masters at one spot: the one that is asked for, else the first.
        assert_eq!(at(&[700.0, 18.0], None).settled(&font).master(), Some("m1"));
        assert_eq!(at(&[700.0, 18.0], Some("m2")).settled(&font).master(), Some("m2"));
        assert_ne!(at(&[700.0, 18.0], Some("m1")), at(&[700.0, 18.0], Some("m2")));
        // Typed or chosen, it is the same; elsewhere the one from before does not hold it any more.
        let regular = Stand::at_master(&font, "m0").unwrap();
        assert_eq!(regular.with(0, 700.0).settled(&font), at(&[700.0, 18.0], Some("m1")));
        assert_eq!(regular.with(0, 500.0).settled(&font), at(&[500.0, 18.0], None));
        assert_eq!(at(&[700.0, 18.0], Some("gone")).settled(&font).master(), Some("m1"));
        // Fitting alone takes no master.
        assert_eq!(at(&[700.0, 18.0], None).fitted(&font).master(), None);
        Arc::make_mut(&mut font.masters).clear();
        assert_eq!(at(&[700.0, 18.0], Some("m1")).settled(&font), Stand::default());
    }

    #[test]
    fn without_axes_only_the_master_counts() {
        let font = font(&[], &[&[], &[], &[]]);
        assert_eq!(at(&[], Some("m2")).settled(&font), at(&[], Some("m2")));
        assert_eq!(at(&[400.0], Some("m1")).fitted(&font), at(&[], Some("m1")));
        assert_eq!(at(&[], Some("gone")).fitted(&font), at(&[], Some("m0")), "where the font starts from");
        assert_eq!(at(&[], None).settled(&font), Stand::home(&font));
    }

    #[test]
    fn a_place_goes_along_with_its_master_and_stays_elsewhere() {
        let before = font(&["wght", "opsz"], &[&[400.0, 18.0], &[700.0, 18.0], &[400.0, 72.0]]);
        let now = |tags: &[&str], places: &[&[f64]]| font(tags, places);
        let bold = Stand::at_master(&before, "m1").unwrap();
        let between = at(&[500.0, 60.0], None);
        // Bold goes to 800, past nobody; what stands between stays.
        let heavier = now(&["wght", "opsz"], &[&[400.0, 18.0], &[800.0, 18.0], &[400.0, 72.0]]);
        assert_eq!(bold.carried(&before, &heavier), at(&[800.0, 18.0], Some("m1")));
        assert_eq!(between.carried(&before, &heavier), between);
        // A master that comes to stand where one is takes nobody along.
        let there = now(&["wght", "opsz"], &[&[400.0, 18.0], &[500.0, 60.0], &[400.0, 72.0]]);
        assert_eq!(between.carried(&before, &there), at(&[500.0, 60.0], None));
        // The axes in another order, a new one, and one that is gone.
        let turned = now(&["opsz", "wdth", "wght"], &[&[18.0, 100.0, 400.0], &[18.0, 100.0, 700.0], &[72.0, 50.0, 400.0]]);
        assert_eq!(between.carried(&before, &turned), at(&[60.0, 100.0, 500.0], None));
        let one = now(&["wght"], &[&[400.0], &[450.0]]);
        assert_eq!(between.carried(&before, &one), at(&[450.0], None));
        // The master is gone: the place stays, as far as the others reach.
        let mut less = now(&["wght", "opsz"], &[&[400.0, 18.0], &[700.0, 18.0], &[400.0, 72.0]]);
        Arc::make_mut(&mut less.masters).remove(1);
        assert_eq!(bold.carried(&before, &less), at(&[400.0, 18.0], None));
    }
}
