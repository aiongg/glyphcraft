//! What a drawing that is made from the one of another weight has to come out as: how thick its strokes are, its sides and
//! its width. The letters that are drawn in both weights say it, and of those the few that are most like it.
//!
//! In Oswald, Inter and Newsreader the counters give way as the strokes grow: a letter gets wider by less than its stems do.
//! So the letter is made narrower or wider first, and gets its strokes after that.

use glyphcraft_engine::stem_width;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_spacing::{Field, glyph_metric};

use crate::places::shared::doc::Doc;
use crate::places::shared::order::Kind;
use crate::places::shared::store::Drawn;

/// How many letters are measured, those of the nearest widths first.
const SAMPLE: usize = 60;
/// How many of them say how one measure changes: those that are nearest in it.
const MOST_ALIKE: usize = 5;
/// The least room between the strokes of a letter that has any, as a part of the em.
const WHITE: f64 = 0.05;
/// How much narrower or wider the room between the strokes can get. Between the weights of Oswald, Inter and Newsreader it
/// is 0.6 to 1.5; beyond that the letters say nothing of this one.
const SCALES: std::ops::RangeInclusive<f64> = 0.5..=1.6;
/// Two widths that are the same.
const SAME: f64 = 0.5;

/// The measures of a letter in one weight. The sides are measured along the slant, as the commands take them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    /// How thick its strokes are, `None` for one without strokes to measure.
    pub stem: Option<f64>,
    pub left: f64,
    pub right: f64,
    pub width: f64,
}

impl Room {
    /// `None` for a letter with nothing drawn.
    pub(super) fn of(font: &Font, glyph: &Glyph, id: &str) -> Option<Room> {
        let layer = glyph.layer(id)?;
        let side = |field| glyph_metric(font, glyph, layer, field).ok().flatten().filter(|v| v.is_finite());
        Some(Room { stem: stem(font, glyph, id), left: side(Field::Left)?, right: side(Field::Right)?, width: layer.width })
    }

    /// The room that is left between the strokes, with strokes of `stem`.
    fn white(&self, stem: f64) -> f64 {
        self.width - self.left - self.right - stem
    }
}

/// How thick the strokes of a letter are in one weight.
pub(super) fn stem(font: &Font, glyph: &Glyph, id: &str) -> Option<f64> {
    let em = f64::from(font.units_per_em.max(1));
    stem_width::usual(&Drawn::of(font, glyph, id).outline, em).map(|(_, width)| width).filter(|v| v.is_finite())
}

/// What a drawing comes out as, seen from the one it is made from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Aim {
    /// Its measures.
    pub to: Room,
    /// How much thicker its strokes are; less than nothing for thinner ones.
    pub thicker: f64,
    /// How much wider the room between its strokes is, as a factor.
    pub scale: f64,
    /// Whether the letters like it have one width, as figures in a table do: then it has that width to the unit.
    pub one_width: bool,
}

impl Aim {
    /// Whether the letters say something of this one: the room between its strokes changes by no more than it does in fonts,
    /// and strokes are left.
    pub(super) fn is_sane(&self) -> bool {
        SCALES.contains(&self.scale) && self.to.stem.is_none_or(|stem| stem >= 1.0) && self.to.width >= 0.0
    }

    /// How much thicker the strokes have to get once the drawing is scaled, which makes them thicker or thinner as well.
    pub(super) fn after_scale(&self) -> f64 {
        self.to.stem.map_or(self.thicker, |stem| stem - (stem - self.thicker) * self.scale)
    }
}

/// What the drawing `to` of `glyph` comes out as when it is made from its drawing `from`: by the letters of the same kind that
/// blend, else by any. `None` where none of them has a stroke to measure in both.
pub(super) fn aim(doc: &Doc, glyph: &Glyph, from: &str, to: &str) -> Option<Aim> {
    let font = &*doc.font;
    let own = Room::of(font, glyph, from)?;
    let kind = |name: &str| doc.order.entry(name).map(|e| e.kind.plain());
    let same = kind(&glyph.name);
    // The box of `.notdef` is no letter, and no weight changes it.
    let letter = |g: &&Glyph| g.name != glyph.name && !g.name.starts_with('.') && kind(&g.name) != Some(Kind::Mark);
    let blends = |g: &&Glyph| g.layer(from).zip(g.layer(to)).is_some_and(|(a, b)| alike(a, b));
    let all: Vec<&Glyph> = font.glyphs.iter().map(|g| &**g).filter(letter).filter(blends).collect();
    let near: Vec<&Glyph> = all.iter().copied().filter(|g| kind(&g.name) == same).collect();
    let both = |letters| by(&own, &measured(font, &own, letters, from, to), f64::from(font.units_per_em.max(1)));
    both(near).or_else(|| both(all))
}

/// Whether two drawings blend as far as their paths go, and are made of nothing else.
fn alike(a: &Layer, b: &Layer) -> bool {
    let same = |(a, b): (&Shape, &Shape)| match (a, b) {
        (Shape::Path(a), Shape::Path(b)) => a.same_structure(b),
        _ => false,
    };
    !a.shapes.is_empty() && a.shapes.len() == b.shapes.len() && a.shapes.iter().zip(&b.shapes).all(same)
}

/// The measures in both weights of those of `letters` that have strokes, at most [`SAMPLE`] of them.
fn measured(font: &Font, own: &Room, mut letters: Vec<&Glyph>, from: &str, to: &str) -> Vec<(Room, Room)> {
    let off = |g: &Glyph| g.layer(from).map_or(f64::MAX, |l| (l.width - own.width).abs());
    letters.sort_by(|a, b| off(a).total_cmp(&off(b)));
    letters.truncate(SAMPLE);
    let both = |g: &Glyph| Room::of(font, g, from).zip(Room::of(font, g, to)).filter(|(a, b)| a.stem.is_some() && b.stem.is_some());
    letters.into_iter().filter_map(both).collect()
}

/// What a letter that measures `own` comes out as, by the measures of others in both weights.
fn by(own: &Room, others: &[(Room, Room)], em: f64) -> Option<Aim> {
    let nearest = |of: fn(&Room) -> Option<f64>| -> Vec<&(Room, Room)> {
        // All are as near to a letter that lacks the measure.
        let off = |(a, _): &(Room, Room)| of(a).zip(of(own)).map_or(0.0, |(a, own)| (a - own).abs());
        let mut list: Vec<&(Room, Room)> = others.iter().collect();
        list.sort_by(|a, b| off(a).total_cmp(&off(b)));
        list.truncate(MOST_ALIKE);
        list
    };
    let change = |of: fn(&Room) -> Option<f64>| {
        let mut values: Vec<f64> = nearest(of).into_iter().filter_map(|(a, b)| Some(of(b)? - of(a)?)).collect();
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied()
    };
    let thicker = change(|r| r.stem)?;
    let to = Room {
        stem: own.stem.map(|stem| stem + thicker),
        left: own.left + change(|r| Some(r.left))?,
        right: own.right + change(|r| Some(r.right))?,
        width: own.width + change(|r| Some(r.width))?,
    };
    // A letter without room between its strokes, such as an l, gets wider by its strokes alone.
    let scale = match (own.stem, to.stem) {
        (Some(was), Some(stem)) if own.white(was) > em * WHITE => to.white(stem) / own.white(was),
        _ => 1.0,
    };
    let as_wide = nearest(|r| Some(r.width));
    let one_width =
        as_wide.len() == MOST_ALIKE && as_wide.iter().all(|(a, b)| (a.width - own.width).abs() < SAME && (b.width - to.width).abs() < SAME);
    Some(Aim { to, thicker, scale, one_width })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn room(stem: f64, left: f64, right: f64, width: f64) -> Room {
        Room { stem: Some(stem), left, right, width }
    }

    /// Oswald from its Regular to its Bold, rounded: h, n and u, then l and i, which have one stem, and o.
    fn oswald() -> Vec<(Room, Room)> {
        vec![
            (room(107.0, 54.0, 50.0, 439.0), room(163.0, 51.0, 47.0, 507.0)),
            (room(107.0, 50.0, 54.0, 439.0), room(163.0, 47.0, 51.0, 505.0)),
            (room(107.0, 43.0, 43.0, 432.0), room(161.0, 39.0, 39.0, 483.0)),
            (room(107.0, 54.0, 54.0, 215.0), room(163.0, 51.0, 51.0, 265.0)),
            (room(107.0, 54.0, 54.0, 216.0), room(163.0, 51.0, 50.0, 264.0)),
        ]
    }

    /// The counters give way: a b gets as thick as the others and wider by less than its two stems do.
    #[test]
    fn a_letter_gets_the_strokes_of_the_others_and_wider_by_less_than_they_take() {
        let aim = by(&room(107.0, 56.0, 43.0, 447.0), &oswald(), 1000.0).unwrap();
        assert_eq!((aim.thicker, aim.to.stem), (56.0, Some(163.0)));
        assert!((495.0..=515.0).contains(&aim.to.width), "{aim:?}");
        assert!(aim.is_sane() && (0.9..1.1).contains(&aim.scale), "{aim:?}");
        // What the scale did to the stem is made up for.
        assert!((107.0 * aim.scale + aim.after_scale() - 163.0).abs() < 1e-9);
    }

    /// Every measure goes by the letters that are like this one in it, so a light sign does not lose as much as a stem.
    #[test]
    fn the_letters_nearest_in_a_measure_say_how_it_changes() {
        let mut others: Vec<(Room, Room)> = (0..5).map(|_| (room(100.0, 50.0, 50.0, 500.0), room(40.0, 60.0, 60.0, 460.0))).collect();
        others.extend((0..5).map(|_| (room(50.0, 20.0, 20.0, 300.0), room(20.0, 24.0, 24.0, 280.0))));
        let aim = by(&room(48.0, 50.0, 22.0, 310.0), &others, 1000.0).unwrap();
        assert_eq!(aim.to, room(18.0, 60.0, 26.0, 290.0));
    }

    #[test]
    fn figures_of_one_width_keep_one_and_letters_that_differ_do_not_get_it() {
        let figures = |wide: f64| -> Vec<(Room, Room)> {
            (0..5).map(|i| (room(80.0, 40.0, 40.0 + f64::from(i), 500.0), room(140.0, 30.0, 30.0, wide + f64::from(i) * (wide - 540.0)))).collect()
        };
        let own = room(80.0, 45.0, 45.0, 500.0);
        let (one, several) = (by(&own, &figures(540.0), 1000.0).unwrap(), by(&own, &figures(541.0), 1000.0).unwrap());
        assert_eq!((one.one_width, one.to.width, several.one_width), (true, 540.0, false));
    }

    /// Letters that say a counter closes or doubles, or that no stroke is left, say nothing of this one.
    #[test]
    fn what_no_font_does_is_not_sane() {
        let own = room(100.0, 50.0, 50.0, 500.0);
        let after = |to: Room| by(&own, &[(own, to)], 1000.0).unwrap().is_sane();
        assert!(after(room(180.0, 40.0, 40.0, 560.0)));
        assert!(!after(room(400.0, 50.0, 50.0, 520.0)), "the counter closes");
        assert!(!after(room(100.0, 50.0, 50.0, 800.0)), "the counter doubles");
        assert!(!after(room(0.0, 50.0, 50.0, 400.0)), "no stroke is left");
        assert_eq!(by(&own, &[], 1000.0), None);
    }
}
