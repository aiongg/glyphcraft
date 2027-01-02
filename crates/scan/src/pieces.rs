//! Pieces of ink found again by the boxes around them: a repair is made on the same ink, however the text is laid over it.
//!
//! For each box it is the piece that fits it best, cut at the sides of the box where it goes on. Other ink in the box stays with its
//! neighbours: the mark of `L’` lies in the box of the L. Where nothing fits, since the page is read with other settings, it is all
//! that lies mostly in the box.

use crate::letters::{Atom, Bits};

/// From this share on, which a box and a piece have in common of both together, the piece is the one that was in the box.
const FITS: f64 = 0.8;
/// What fits less than this is other ink: the piece that was in the box is missing.
const LEAST_FIT: f64 = 0.5;
/// So many pixels at a side of a box are no difference.
const SLACK: usize = 1;
/// What lies with more than this share of its pixels in a box comes whole.
pub(crate) const MOST_OF_A_PART: f64 = 0.7;

/// A box in whole pixels of the work page, without the column `x1` and the row `y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Area {
    pub fn of(bits: &Bits) -> Area {
        Area { x0: bits.x, y0: bits.y, x1: bits.x + bits.w, y1: bits.y + bits.h }
    }

    pub fn with(self, other: Area) -> Area {
        Area { x0: self.x0.min(other.x0), y0: self.y0.min(other.y0), x1: self.x1.max(other.x1), y1: self.y1.max(other.y1) }
    }

    fn size(self) -> f64 {
        self.x1.saturating_sub(self.x0) as f64 * self.y1.saturating_sub(self.y0) as f64
    }

    fn common(self, other: Area) -> f64 {
        Area { x0: self.x0.max(other.x0), y0: self.y0.max(other.y0), x1: self.x1.min(other.x1), y1: self.y1.min(other.y1) }.size()
    }

    /// What both have in common, as a share of both together.
    fn like(self, other: Area) -> f64 {
        let share = |a: Area| a.common(other) / (a.size() + other.size() - a.common(other)).max(1.0);
        let near = |a: usize, b: usize| if a.abs_diff(b) <= SLACK { b } else { a };
        let eased = Area { x0: near(self.x0, other.x0), y0: near(self.y0, other.y0), x1: near(self.x1, other.x1), y1: near(self.y1, other.y1) };
        // Of two the exact one is the better one.
        share(self).max(0.99 * share(eased))
    }

    fn has(self, (x, y): (usize, usize)) -> bool {
        (self.x0..self.x1).contains(&x) && (self.y0..self.y1).contains(&y)
    }
}

/// The columns of a piece that go with a box, and how well they fit it.
struct Part {
    like: f64,
    from: usize,
    to: usize,
}

/// `least`: a narrower rest beside the box is not cut off.
fn part(bits: &Bits, area: Area, least: usize) -> Option<Part> {
    let own = Area::of(bits);
    if own.common(area) == 0.0 {
        return None;
    }
    let from = if area.x0 >= own.x0 + least.max(1) { area.x0 } else { own.x0 };
    let to = if area.x1.saturating_add(least.max(1)) <= own.x1 { area.x1 } else { own.x1 };
    let around = if (from, to) == (own.x0, own.x1) {
        own
    } else {
        let pixels = bits.pixels().filter(|(x, _)| (from..to).contains(x));
        pixels.map(|(x, y)| Area { x0: x, y0: y, x1: x + 1, y1: y + 1 }).reduce(Area::with)?
    };
    Some(Part { like: around.like(area), from, to })
}

/// The pieces that lie mostly in a box, if they fill enough of it together; with how well they fit.
fn mostly_in<'a>(atoms: impl Iterator<Item = (usize, &'a Atom)>, area: Area) -> Option<(f64, Vec<usize>)> {
    let inside = |bits: &Bits| {
        let (mut own, mut all) = (0usize, 0usize);
        bits.pixels().for_each(|at| (own, all) = (own + usize::from(area.has(at)), all + 1));
        own as f64 > MOST_OF_A_PART * all as f64
    };
    let found: Vec<(usize, Area)> =
        atoms.map(|(i, a)| (i, &a.bits, Area::of(&a.bits))).filter(|(_, b, own)| own.common(area) > 0.0 && inside(b)).map(|a| (a.0, a.2)).collect();
    let like = found.iter().map(|a| a.1).reduce(Area::with)?.like(area);
    (like >= LEAST_FIT).then(|| (like, found.into_iter().map(|a| a.0).collect()))
}

/// How well the ink of a line fits a box; `None` when what was in the box is not there.
pub(crate) fn fit(atoms: &[Atom], area: Area, least: usize) -> Option<f64> {
    let best = atoms.iter().filter_map(|a| part(&a.bits, area, least)).map(|p| p.like).fold(0.0, f64::max);
    if best >= FITS {
        return Some(best);
    }
    mostly_in(atoms.iter().enumerate(), area).map(|m| m.0).into_iter().chain([best]).reduce(f64::max).filter(|like| *like >= LEAST_FIT)
}

/// The pieces of a line, where the ink in the boxes of each group is one piece. Gives also the place of each, `None` for a group whose
/// ink is not there.
pub(crate) fn gathered<const N: usize>(atoms: &[Atom], groups: [&[Area]; N], least: usize) -> (Vec<Atom>, [Option<usize>; N]) {
    let mut all: Vec<(Atom, Option<usize>)> = atoms.iter().map(|a| (a.clone(), None)).collect();
    for (group, areas) in groups.iter().enumerate() {
        for &area in *areas {
            let parts = all.iter().enumerate().filter(|(_, a)| a.1.is_none()).filter_map(|(i, a)| Some((i, part(&a.0.bits, area, least)?)));
            let best = parts.min_by(|a, b| b.1.like.total_cmp(&a.1.like));
            if !best.as_ref().is_some_and(|(_, p)| p.like >= FITS)
                && let Some((_, own)) = mostly_in(all.iter().enumerate().filter(|(_, a)| a.1.is_none()).map(|(i, a)| (i, &a.0)), area)
            {
                for i in own {
                    if let Some(a) = all.get_mut(i) {
                        a.1 = Some(group);
                    }
                }
            } else if let Some((i, p)) = best.filter(|(_, p)| p.like >= LEAST_FIT)
                && let Some((atom, _)) = all.get(i)
            {
                // What is left of the box, in it and right of it.
                let (before, rest) = match atom.cut_at(p.from) {
                    Some([before, rest]) => (Some(before), rest),
                    None => (None, atom.clone()),
                };
                let (own, after) = match rest.cut_at(p.to) {
                    Some([own, after]) => (own, Some(after)),
                    None => (rest, None),
                };
                let with = before.map(|a| (a, None)).into_iter().chain([(own, Some(group))]).chain(after.map(|a| (a, None)));
                all.splice(i..=i, with.collect::<Vec<_>>());
            }
        }
    }
    let mut out: Vec<Atom> = Vec::with_capacity(all.len());
    let mut places = [None; N];
    for (group, place) in places.iter_mut().enumerate() {
        let own: Vec<usize> = all.iter().enumerate().filter(|(_, a)| a.1 == Some(group)).map(|(i, _)| i).collect();
        let Some((&first, more)) = own.split_first() else { continue };
        if !more.is_empty()
            && let Some(bits) = Bits::joined(own.iter().filter_map(|i| all.get(*i)).map(|a| &a.0.bits))
            && let Some(a) = all.get_mut(first)
        {
            a.0.bits = bits;
            let mut i = 0..;
            all.retain(|_| i.next().is_none_or(|i| !more.contains(&i)));
        }
        *place = Some(group);
    }
    for (i, (atom, group)) in all.into_iter().enumerate() {
        if let Some(place) = group.and_then(|group| places.get_mut(group)) {
            *place = Some(i);
        }
        out.push(atom);
    }
    (out, places)
}
