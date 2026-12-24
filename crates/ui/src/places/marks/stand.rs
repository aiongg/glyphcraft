//! One combination taken apart: each glyph where it stands, what holds each mark, what a move of one can mean, and which
//! letters of the font change with it. It reads the font and knows no page.

use std::collections::HashSet;
use std::sync::Arc;

use craft::behavior::kurbo::{Rect, Vec2};
use glyphcraft_engine::components::align;
use glyphcraft_model::{Font, Shape as Part};

use super::known::{Known, Spots, compose_by};
use super::shaped::{Hold, Shape};
use crate::places::shared::store::View;
use crate::places::shared::weights::Weight;

/// How many parts lie at most between a letter and the glyph an anchor of it comes from.
const DEPTH: usize = 8;
/// Most letters listed as changed.
const MAX_CHANGED: usize = 4_000;

/// What a move of a mark changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    /// The anchor of the letter: every mark that sits there moves on this letter.
    #[default]
    Letter,
    /// The anchor of the mark: this mark moves on every letter.
    Mark,
    /// The mark in this ready-made letter and nowhere else.
    Only,
}

/// The ready-made letter a glyph is a part of.
#[derive(Clone, Debug, PartialEq)]
pub struct Inside {
    pub glyph: Arc<str>,
    /// Its place among the shapes of that letter.
    pub index: usize,
    /// The font keeps it at the anchors.
    pub follows: bool,
}

/// A glyph of the combination and where its origin stands, in font units from the start of the combination.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub name: Arc<str>,
    pub dx: f64,
    pub dy: f64,
    pub inside: Option<Inside>,
    pub hold: Option<Hold>,
    /// A mark that needs a place on the letter and has none.
    pub loose: bool,
}

impl Piece {
    /// It sits on another glyph, so that it can be moved.
    pub fn is_mark(&self) -> bool {
        self.hold.is_some() || self.inside.as_ref().is_some_and(|i| i.index > 0)
    }

    /// The anchors say where it stands.
    pub fn follows(&self) -> bool {
        self.hold.is_some() && self.inside.as_ref().is_none_or(|i| i.follows)
    }

    /// It could follow the anchors and was placed by hand.
    pub fn by_hand(&self) -> bool {
        self.hold.is_some() && self.inside.as_ref().is_some_and(|i| !i.follows)
    }

    /// The box of what is drawn.
    pub fn bounds(&self, view: &View) -> Option<Rect> {
        view.get(&self.name).bounds.map(|b| b + Vec2::new(self.dx, self.dy))
    }

    /// The anchor a move goes to; `None` for [`Side::Only`] and for a glyph no anchor holds.
    pub fn point(&self, side: Side, spots: Spots<'_>) -> Option<Point> {
        let hold = self.hold.as_ref()?;
        match side {
            Side::Letter => Point::of(&hold.holder, &hold.at, spots),
            Side::Mark => Point::of(&hold.mark, &hold.by, spots),
            Side::Only => None,
        }
    }
}

/// An anchor, on the glyph it is drawn on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    pub glyph: Arc<str>,
    pub spot: Arc<str>,
}

impl Point {
    /// The anchor `spot` as `glyph` has it, followed to the part it comes from.
    fn of(glyph: &Arc<str>, spot: &Arc<str>, spots: Spots<'_>) -> Option<Point> {
        let mut glyph = Arc::clone(glyph);
        for _ in 0..DEPTH {
            let there = spots(&glyph).into_iter().find(|s| s.name == *spot)?;
            match there.from {
                None => return Some(Point { glyph, spot: Arc::clone(spot) }),
                Some(part) => glyph = part,
            }
        }
        None
    }
}

/// A combination at a weight.
#[derive(Clone, Debug, Default)]
pub struct Stand {
    pub pieces: Vec<Piece>,
    pub width: f64,
}

/// The parts of a ready-made letter with their places at a weight; `None` for one with an outline of its own, with a
/// part that is scaled or turned, or whose drawings differ in their parts.
fn placed(font: &Font, weight: &Weight, glyph: &str) -> Option<Vec<(Arc<str>, f64, f64)>> {
    let glyph = font.glyph(glyph)?;
    let mut out: Vec<(Arc<str>, f64, f64)> = Vec::new();
    for (i, (master, share)) in weight.blend.iter().filter(|(_, share)| share.abs() > 1e-4).enumerate() {
        let layer = glyph.layer(master)?;
        let mut here = Vec::with_capacity(layer.shapes.len());
        for shape in &layer.shapes {
            let Part::Component(c) = shape else { return None };
            let [a, b, k, d, x, y] = c.affine().as_coeffs();
            if (a - 1.0).abs() + b.abs() + k.abs() + (d - 1.0).abs() > 1e-6 {
                return None;
            }
            here.push((Arc::from(c.glyph.as_str()), x * share, y * share));
        }
        if i == 0 {
            out = here;
            continue;
        }
        if out.len() != here.len() || out.iter().zip(&here).any(|(a, b)| a.0 != b.0) {
            return None;
        }
        for (sum, one) in out.iter_mut().zip(here) {
            sum.1 += one.1;
            sum.2 += one.2;
        }
    }
    (out.len() > 1).then_some(out)
}

/// Whether the font keeps the part `index` of `glyph` at the anchors, in the drawing nearest to a weight.
fn kept(font: &Font, weight: &Weight, glyph: &str, index: usize) -> bool {
    let layer = weight.nearest().and_then(|id| font.glyph(glyph)?.layer(id));
    layer.is_some_and(|l| align::aligned_components(font, l).iter().any(|(i, _)| *i == index))
}

impl Stand {
    /// `shape` in the state of `font`, where `spots` gives the anchors of a glyph. A ready-made letter comes apart.
    pub fn of(shape: &Shape, known: &Known, font: &Font, weight: &Weight, spots: Spots<'_>) -> Stand {
        let laid = shape.lay_by(known, weight, spots);
        let mut out = Stand { pieces: Vec::with_capacity(laid.puts.len()), width: laid.width };
        for (put, loose) in laid.puts.iter().zip(shape.astray(known)) {
            let Some(parts) = placed(font, weight, &put.name) else {
                let hold = put.on.as_ref().and_then(|on| {
                    let holder = Arc::clone(&laid.puts.get(on.glyph)?.name);
                    Some(Hold { mark: Arc::clone(&put.name), by: Arc::clone(&on.by), holder, at: Arc::clone(&on.at) })
                });
                out.pieces.push(Piece { name: Arc::clone(&put.name), dx: put.dx, dy: put.dy, inside: None, hold, loose });
                continue;
            };
            let names: Vec<Arc<str>> = parts.iter().map(|(name, _, _)| Arc::clone(name)).collect();
            let held = compose_by(&names, spots).unwrap_or_default();
            for (index, (name, x, y)) in parts.into_iter().enumerate() {
                let hold = held.get(index).and_then(|p| p.on.as_ref()).and_then(|on| {
                    let holder = Arc::clone(names.get(on.glyph)?);
                    Some(Hold { mark: Arc::clone(&name), by: Arc::clone(&on.by), holder, at: Arc::clone(&on.at) })
                });
                let inside = Inside { glyph: Arc::clone(&put.name), index, follows: kept(font, weight, &put.name, index) };
                out.pieces.push(Piece { name, dx: put.dx + x, dy: put.dy + y, inside: Some(inside), hold, loose });
            }
        }
        out
    }

    /// The marks one can move, by their places in `pieces`.
    pub fn marks(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.pieces.iter().enumerate().filter(|(_, p)| p.is_mark()).map(|(i, _)| i)
    }

    /// The letter under the mark `index`: what holds it, or holds the mark it sits on. The marks of a letter read from right
    /// to left come before it, and some of them may sit on nothing.
    fn under(&self, index: usize) -> Option<&Piece> {
        let mut at = self.pieces.get(index)?;
        for _ in 0..self.pieces.len() {
            let Some(hold) = at.hold.as_ref().filter(|_| at.is_mark()) else { break };
            let Some(next) = self.pieces.iter().find(|p| p.name == hold.holder) else { break };
            at = next;
        }
        if at.is_mark() { self.pieces.iter().find(|p| !p.is_mark()) } else { Some(at) }
    }

    /// The box of everything drawn, without the marks that stand nowhere.
    pub fn bounds(&self, view: &View) -> Option<Rect> {
        self.pieces.iter().filter(|p| !p.loose).filter_map(|p| p.bounds(view)).reduce(|a, b| a.union(b))
    }

    /// How high the mark `index` stands, by its edge towards the letter, and how far its middle is from the letter's.
    pub fn numbers(&self, index: usize, view: &View) -> Option<(f64, f64)> {
        let letter = self.under(index)?.bounds(view)?;
        let mark = self.pieces.get(index)?.bounds(view)?;
        let under = mark.center().y < letter.center().y;
        Some((if under { mark.y1 } else { mark.y0 }, mark.center().x - letter.center().x))
    }
}

/// The ready-made letters of the font that change when `piece` is moved by `side`, in the order of the list.
pub fn changed(known: &Known, weight: &Weight, side: Side, piece: &Piece) -> Vec<Arc<str>> {
    let spots = |glyph: &str| known.spots(weight, glyph);
    let first: Vec<Arc<str>> = if side == Side::Only {
        piece.inside.iter().map(|i| Arc::clone(&i.glyph)).collect()
    } else {
        let Some(point) = piece.point(side, &spots) else { return Vec::new() };
        let by_it = |glyph: &Arc<str>| {
            let Some(names) = known.parts(glyph) else { return false };
            let Some(puts) = compose_by(&names, &spots) else { return false };
            puts.iter().enumerate().any(|(index, put)| {
                let Some(on) = &put.on else { return false };
                let there = match side {
                    Side::Mark => Point::of(&put.name, &on.by, &spots),
                    _ => names.get(on.glyph).and_then(|holder| Point::of(holder, &on.at, &spots)),
                };
                there.as_ref() == Some(&point) && kept(&known.font, weight, glyph, index)
            })
        };
        known.following(&point.glyph).into_iter().filter(by_it).collect()
    };
    // What is made of a letter that changes changes too.
    let mut seen: HashSet<Arc<str>> = HashSet::new();
    let mut out = Vec::new();
    for name in first {
        let more = known.following(&name);
        for one in std::iter::once(name).chain(more) {
            if out.len() < MAX_CHANGED && seen.insert(Arc::clone(&one)) {
                out.push(one);
            }
        }
    }
    out.sort_by_key(|n| known.order.at.get(n).copied());
    out
}
