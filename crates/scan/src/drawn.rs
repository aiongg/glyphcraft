//! What is taken of each letter, as the pictures its glyphs are traced from and that lie behind them.
//!
//! | Step | Function |
//! |---|---|
//! | The pen of all letters taken, for handwriting | [`pen`] |
//! | The average of a letter, or the examples taken, tidied | [`draw`] |
//! | The prints that can stand beside the average | [`best_prints`] |
//! | The room beside each letter on the pages | [`rooms`] |

use std::collections::BTreeMap;

use glyphcraft_geom::{Affine, BezPath, Point, Vec2};

use crate::average::{self, Example, MAX_PRINTS};
use crate::outline::Scale;
use crate::reading::{Behind, Cut, DOUBTFUL, Letter, Place, Reading, TYPE_PER_X};
use crate::threads::beside;
use crate::{Error, Kind, Picture, progress, tidy};

/// Examples are cut out at this x-height in pixels at least, and at most.
const LEAST_X: f64 = 40.0;
const MOST_X: f64 = 400.0;
/// Paper kept around the ink of a picture, in type heights.
const MARGIN: f64 = 0.06;
/// Ink from which on a pixel counts for the size of the picture.
const INKED: u8 = 8;
/// Of handwriting, one example is taken at the start and one more for each of so many, [`MOST_AT_START`] at the most.
const ONE_MORE_IN: usize = 10;
pub const MOST_AT_START: usize = 5;
/// So many prints, the surest, are compared for those that stand beside the average: more take longer.
const MOST_RANKED: usize = 24;
/// Gaps between letters wider than this, in x-heights, say nothing about the letters.
const WIDEST_GAP: f64 = 1.2;
/// So many neighbours of the usual kind are added to those a letter has: larger pulls rare letters more to the usual room.
const USUAL_NEIGHBOURS: usize = 2;
const ROUNDS: usize = 12;
/// The space, in x-heights, where no page has one, and the least.
const USUAL_SPACE: f64 = 0.55;
const LEAST_SPACE: f64 = 0.2;

/// What is taken of one letter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// A name of [`Reading::examples`].
    pub name: String,
    /// The average of all its examples is the first drawing. Print only.
    pub average: bool,
    /// The examples taken, in the order of the glyphs they become.
    pub examples: Vec<Place>,
}

/// The picture one drawing is made from.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub picture: Picture,
    /// The middle of the letter's width on the baseline, in pixels from the bottom left. It is `(0, 0)` of the outline.
    pub anchor: Point,
    pub type_px: f64,
    /// Where it was cut from its neighbours, in pixels from the bottom left.
    pub left_cut: Option<Point>,
    pub right_cut: Option<Point>,
    /// The scan under it: that of the example, or of the best one of an average.
    pub behind: Option<Behind>,
}

/// How the scan lies behind an outline, in the units of the outline.
#[derive(Clone, Debug, PartialEq)]
pub struct Lying {
    /// The number of the page.
    pub scan: usize,
    /// Where the lower left corner of the file lies, before the page is straightened around `pivot`.
    pub position: Point,
    /// Units for one unit of the file: a pixel, or a point of a PDF.
    pub scale: f64,
    pub pivot: Point,
    pub mask: BezPath,
}

impl Drawn {
    /// How the picture lies in a font whose small letters are `x_height` units high.
    pub fn scale(&self, x_height: f64) -> Scale {
        Scale { type_px: self.type_px, type_units: x_height * TYPE_PER_X, origin: self.anchor }
    }

    pub fn units_per_pixel(&self, x_height: f64) -> f64 {
        x_height * TYPE_PER_X / self.type_px
    }

    /// A place in the picture in the units of the outline.
    pub fn cut_in_units(&self, cut: Point, x_height: f64) -> Point {
        ((cut - self.anchor) * self.units_per_pixel(x_height)).to_point()
    }

    /// How its scan, which has the number `scan` in `reading`, lies behind the outline; a pixel of it is `unit` units of its file.
    /// The number in [`Drawn::behind`] is the one from when this was drawn: pages can have come and gone since.
    pub fn lying(&self, reading: &Reading, scan: usize, unit: f64, x_height: f64) -> Option<Lying> {
        let behind = self.behind.as_ref()?;
        let (_, high) = reading.size(scan)?;
        let to_units = Affine::scale(self.units_per_pixel(x_height)) * Affine::translate(-self.anchor.to_vec2());
        let place = to_units * behind.place;
        Some(Lying {
            scan,
            position: place * Point::new(0.0, f64::from(high)),
            scale: place.determinant().abs().sqrt() / unit,
            pivot: place * behind.pivot,
            mask: to_units * behind.mask.clone(),
        })
    }

    /// Without the paper far from the ink.
    pub(crate) fn trimmed(self) -> Result<Drawn, Error> {
        let (w, h) = (self.picture.width() as usize, self.picture.height() as usize);
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        for (y, row) in self.picture.ink().chunks(w.max(1)).enumerate() {
            let inked = |v: &u8| *v >= INKED;
            if let (Some(from), Some(to)) = (row.iter().position(inked), row.iter().rposition(inked)) {
                (x0, x1, y0, y1) = (x0.min(from), x1.max(to + 1), y0.min(y), y1.max(y + 1));
            }
        }
        if x1 <= x0 || y1 <= y0 {
            return Ok(self);
        }
        let margin = (MARGIN * self.type_px).ceil() as usize;
        let (x0, y0, x1, y1) = (x0.saturating_sub(margin), y0.saturating_sub(margin), (x1 + margin).min(w), (y1 + margin).min(h));
        let ink = self.picture.ink().chunks(w).skip(y0).take(y1 - y0).flat_map(|row| row.iter().skip(x0).take(x1 - x0).copied()).collect();
        let to = |p: Point| Point::new(p.x - x0 as f64, p.y - (h - y1) as f64);
        Ok(Drawn {
            picture: Picture::new((x1 - x0) as u32, (y1 - y0) as u32, ink)?,
            anchor: to(self.anchor),
            type_px: self.type_px,
            left_cut: self.left_cut.map(to),
            right_cut: self.right_cut.map(to),
            behind: self.behind.map(|behind| behind.moved(Affine::translate(-Vec2::new(x0 as f64, (h - y1) as f64)))),
        })
    }
}

fn example(cut: &Cut) -> Example<'_> {
    Example { picture: &cut.picture, anchor: cut.anchor, cut: cut.cut }
}

fn size(reading: &Reading) -> f64 {
    reading.x_height().clamp(LEAST_X, MOST_X)
}

/// The letters at `places`, cut out of their pages; without those that are on none.
fn cut_out(reading: &Reading, places: &[Place]) -> Vec<(Place, Cut)> {
    let x = size(reading);
    beside(places.len(), |n| places.get(n).and_then(|place| Some((*place, reading.cut(*place, x).ok()?)))).into_iter().flatten().collect()
}

/// The examples an average is made of: the surest first, those cut from a neighbour last.
pub fn prints(reading: &Reading, name: &str) -> Vec<Place> {
    let letters: BTreeMap<(usize, usize), &[Letter]> = reading.rows().map(|(s, l, letters, _)| ((s, l), letters)).collect();
    let mut all: Vec<(bool, f64, Place)> = reading
        .examples()
        .remove(name)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|place| {
            let letter = letters.get(&(place.0, place.1))?.get(place.2)?;
            Some((letter.doubt >= DOUBTFUL || letter.left_cut.is_some() || letter.right_cut.is_some(), letter.doubt, place))
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    all.into_iter().take(MAX_PRINTS).map(|(.., place)| place).collect()
}

/// The prints of a letter that can stand beside its average: nearest to it first, without broken, doubtful and cut ones,
/// `most` at the most.
pub fn best_prints(reading: &Reading, name: &str, most: usize, cancel: &dyn Fn() -> bool) -> Result<Vec<Place>, Error> {
    let mut places = prints(reading, name);
    places.truncate(MOST_RANKED);
    let cuts = cut_out(reading, &places);
    // The average of one print is that print.
    if most == 0 || cuts.len() < 2 {
        return Ok(Vec::new());
    }
    let examples: Vec<Example<'_>> = cuts.iter().map(|(_, cut)| example(cut)).collect();
    let type_px = cuts.first().map_or(1.0, |(_, cut)| cut.type_px);
    let ranked = average::ranked(&examples, type_px, Kind::Print, cancel)?;
    let whole = ranked.order.iter().take(ranked.clean).filter_map(|at| cuts.get(*at)).filter(|(_, cut)| !cut.cut);
    Ok(whole.map(|(place, _)| *place).take(most).collect())
}

/// Whether the letters of the handwriting are joined: most were cut from a neighbour.
pub fn joined(reading: &Reading) -> bool {
    let all = reading.rows().flat_map(|(_, _, letters, _)| letters).filter(|letter| !letter.name.is_empty());
    let (cut, count) =
        all.fold((0usize, 0usize), |(cut, count), letter| (cut + usize::from(letter.left_cut.is_some() || letter.right_cut.is_some()), count + 1));
    reading.kind() == Kind::Handwriting && 2 * cut > count
}

/// What is taken of a letter before a person chooses: of print the average, of handwriting the best examples, one and one
/// more for each [`ONE_MORE_IN`], `most` at the most. Examples of joined writing are cut on both sides where there are such.
pub fn at_start(reading: &Reading, name: &str, places: &[Place], most: usize, cancel: &dyn Fn() -> bool) -> Result<Choice, Error> {
    let print = reading.kind() == Kind::Print;
    if print {
        return Ok(Choice { name: name.to_owned(), average: true, examples: Vec::new() });
    }
    let letters: BTreeMap<(usize, usize), &[Letter]> = reading.rows().map(|(s, l, letters, _)| ((s, l), letters)).collect();
    let joined = joined(reading);
    let mut all: Vec<(bool, f64, Place)> = places
        .iter()
        .filter_map(|place| {
            let letter = letters.get(&(place.0, place.1))?.get(place.2)?;
            let cut = if joined {
                letter.left_cut.is_none() || letter.right_cut.is_none()
            } else {
                letter.left_cut.is_some() || letter.right_cut.is_some()
            };
            Some((letter.doubt >= DOUBTFUL || cut, letter.doubt, *place))
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let clean = all.iter().filter(|one| !one.0).count();
    let cuts: Vec<(Place, bool, Cut)> =
        all.iter().take(MAX_PRINTS).filter_map(|(unclean, _, place)| Some((*place, *unclean, reading.cut(*place, size(reading)).ok()?))).collect();
    let examples: Vec<Example<'_>> = cuts.iter().map(|(.., cut)| Example { cut: cut.cut && !joined, ..example(cut) }).collect();
    let type_px = cuts.first().map_or(1.0, |(.., cut)| cut.type_px);
    let ranked = average::ranked(&examples, type_px, Kind::Handwriting, cancel)?;
    let good = |at: usize| cuts.get(at).filter(|(_, unclean, _)| !unclean).map(|(place, ..)| *place);
    let mut chosen: Vec<Place> = ranked.order.iter().take(ranked.clean).filter_map(|at| good(*at)).collect();
    if chosen.is_empty() {
        chosen.extend(ranked.order.first().and_then(|at| cuts.get(*at)).map(|(place, ..)| *place));
    }
    chosen.truncate((1 + places.len() / ONE_MORE_IN).min(most).min(clean).max(1));
    Ok(Choice { name: name.to_owned(), average: false, examples: chosen })
}

/// The thickness of the pen is a whole number of these shares of the type height, so that one more example doesn't change every letter.
const PEN_STEPS: f64 = 500.0;

/// The usual thickness of the pen in all letters that are taken, for [`draw`]; `None` for print.
pub fn pen(reading: &Reading, choices: &[Choice], cancel: &dyn Fn() -> bool) -> Result<Option<f64>, Error> {
    if reading.kind() == Kind::Print {
        return Ok(None);
    }
    let mut all = Vec::new();
    for (i, choice) in choices.iter().enumerate() {
        if cancel() {
            return Err(Error::Cancelled);
        }
        progress::of(i, choices.len());
        let cuts: Vec<Cut> = choice.examples.iter().take(MAX_PRINTS).filter_map(|place| reading.cut(*place, size(reading)).ok()).collect();
        let Some(type_px) = cuts.first().map(|cut| cut.type_px) else { continue };
        let examples: Vec<Example<'_>> = cuts.iter().map(example).collect();
        all.extend(tidy::pen(&examples, type_px)?);
    }
    all.sort_by(f64::total_cmp);
    Ok(all.get(all.len() / 2).map(|pen| (pen * PEN_STEPS).round().max(1.0) / PEN_STEPS))
}

/// The pictures of the drawings of one letter: its average, then the examples taken. Handwriting is tidied toward the
/// thickness `pen`, each example by its amount in `tidied`, from 0 to 1.
pub fn draw(reading: &Reading, choice: &Choice, pen: Option<f64>, tidied: &[f64], cancel: &dyn Fn() -> bool) -> Result<Vec<Drawn>, Error> {
    if choice.examples.len() > MAX_PRINTS {
        return Err(Error::BadSetting("at most 64 examples of a letter are taken"));
    }
    let x = size(reading);
    let mut out = Vec::new();
    let print = reading.kind() == Kind::Print;
    if choice.average && print {
        let (places, cuts): (Vec<Place>, Vec<Cut>) = cut_out(reading, &prints(reading, &choice.name)).into_iter().unzip();
        let examples: Vec<Example<'_>> = cuts.iter().map(example).collect();
        let type_px = cuts.first().map_or(1.0, |cut| cut.type_px);
        let average = progress::part(0.0, 0.8, || average::average(&examples, type_px, cancel))?;
        let zoom = average.type_px / type_px;
        let side = |of: fn(&Cut) -> Option<Point>| {
            let own: Vec<Point> = cuts.iter().filter_map(|cut| Some((of(cut)? - cut.anchor).to_point())).collect();
            // A letter that is mostly not cut has no cut.
            let middle = |mut all: Vec<f64>| {
                all.sort_by(f64::total_cmp);
                all.get(all.len() / 2).copied()
            };
            let at = (2 * own.len() > cuts.len())
                .then(|| Some((middle(own.iter().map(|p| p.x).collect())?, middle(own.iter().map(|p| p.y).collect())?)))??;
            Some(Point::new(average.anchor.x + at.0 * zoom, average.anchor.y + at.1 * zoom))
        };
        let (left_cut, right_cut) = (side(|cut| cut.left_cut), side(|cut| cut.right_cut));
        let order = average.best_first();
        let whole = |at: &&usize| cuts.get(**at).is_some_and(|cut| !cut.cut);
        let best = order.iter().find(whole).or(order.first()).copied().unwrap_or(0);
        let behind = match (places.get(best), cuts.get(best), average.slid.get(best)) {
            (Some(place), Some(cut), Some(slid)) => {
                let on_canvas = Affine::translate(average.anchor.to_vec2() + *slid) * Affine::scale(zoom) * Affine::translate(-cut.anchor.to_vec2());
                Some(reading.behind(*place, cut, cancel)?.moved(on_canvas))
            }
            _ => None,
        };
        let (anchor, type_px) = (average.anchor, average.type_px);
        out.push(Drawn { picture: average.picture, anchor, type_px, left_cut, right_cut, behind }.trimmed()?);
    }
    let cuts = choice.examples.iter().map(|place| reading.cut(*place, x)).collect::<Result<Vec<Cut>, Error>>()?;
    let Some(type_px) = cuts.first().map(|cut| cut.type_px) else { return Ok(out) };
    if print {
        for (place, cut) in choice.examples.iter().zip(cuts) {
            let behind = Some(reading.behind(*place, &cut, cancel)?);
            let Cut { picture, anchor, type_px, left_cut, right_cut, .. } = cut;
            out.push(Drawn { picture, anchor, type_px, left_cut, right_cut, behind }.trimmed()?);
        }
        return Ok(out);
    }
    let examples: Vec<Example<'_>> = cuts.iter().map(example).collect();
    let tidied = tidy::tidy(&examples, type_px, pen, tidied, cancel)?;
    for ((own, cut), place) in tidied.into_iter().zip(&cuts).zip(&choice.examples) {
        let to = |p: Point| own.place * p;
        out.push(
            Drawn {
                picture: own.picture,
                anchor: own.anchor,
                type_px: own.type_px,
                left_cut: cut.left_cut.map(to),
                right_cut: cut.right_cut.map(to),
                behind: Some(reading.behind(*place, cut, cancel)?.moved(own.place)),
            }
            .trimmed()?,
        );
    }
    Ok(out)
}

/// The room beside the letters, as the pages have it, in x-heights.
#[derive(Clone, Debug)]
pub struct Rooms {
    own: BTreeMap<String, [f64; 2]>,
    usual: f64,
    space: f64,
}

impl Rooms {
    /// Left and right of a letter; the usual room for one the pages do not have.
    pub fn of(&self, name: &str) -> [f64; 2] {
        self.own.get(name).copied().unwrap_or([self.usual; 2])
    }

    /// The width of a space.
    pub fn space(&self) -> f64 {
        self.space
    }
}

fn middle(mut all: Vec<f64>) -> Option<f64> {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied()
}

/// A gap is the room right of one letter and left of the next. From all pairs of neighbours the share of each letter is
/// found: again and again what is left of its gaps once its neighbours have theirs.
pub fn rooms(reading: &Reading) -> Rooms {
    let names: BTreeMap<Place, String> = crate::forms::names(reading).into_iter().collect();
    let sizes = crate::forms::Sizes::of(reading);
    let (mut gaps, mut words): (Vec<(&str, &str, f64)>, Vec<f64>) = (Vec::new(), Vec::new());
    for (scan, line, letters, x) in reading.rows() {
        let x = (x / sizes.stretch(letters)).max(1e-9);
        for (k, (a, b)) in letters.iter().zip(letters.iter().skip(1)).enumerate() {
            let gap = (b.bounds.x0 - a.bounds.x1) / x;
            if b.space {
                words.push(gap);
            } else if let (Some(left), Some(right)) = (names.get(&(scan, line, k)), names.get(&(scan, line, k + 1)))
                && gap.abs() < WIDEST_GAP
            {
                gaps.push((left, right, gap));
            }
        }
    }
    let between = middle(gaps.iter().map(|g| g.2).collect()).unwrap_or(0.2);
    let usual = between / 2.0;
    let mut own: BTreeMap<&str, [f64; 2]> = gaps.iter().flat_map(|g| [g.0, g.1]).map(|name| (name, [usual; 2])).collect();
    for _ in 0..ROUNDS {
        let before = own.clone();
        for side in [0, 1] {
            let mut left_over: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
            for (a, b, gap) in &gaps {
                let (mine, other) = if side == 1 { (a, b) } else { (b, a) };
                let theirs = before.get(other).and_then(|room| room.get(1 - side)).copied().unwrap_or(usual);
                left_over.entry(mine).or_default().push(gap - theirs);
            }
            for (name, mut all) in left_over {
                all.extend([usual; USUAL_NEIGHBOURS]);
                if let (Some(room), Some(found)) = (own.get_mut(name).and_then(|room| room.get_mut(side)), middle(all)) {
                    // Both neighbors go half the way, so that a gap nothing else explains is shared.
                    *room = (*room + found) / 2.0;
                }
            }
        }
    }
    let space = middle(words).map_or(USUAL_SPACE, |word| word - between).max(LEAST_SPACE);
    Rooms { own: own.into_iter().map(|(name, room)| (name.to_owned(), room)).collect(), usual, space }
}
