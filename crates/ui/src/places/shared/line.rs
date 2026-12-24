//! A line of letters with their kerning: the piece Marks, Proof and the pictures have in common, and the stage of Edit.
//!
//! [`Line::of`] places the letters, in font units from the line's start. [`Stage`] stands it on the paper: it turns
//! font units into points and back, draws the letters and says what a point hits.

use std::rc::Rc;
use std::sync::Arc;

use egui::{Color32, Painter, Pos2, pos2};

use super::ink::Ink;
use super::store::{Drawn, View};
use super::weights::Weight;

/// A letter in a line.
pub struct Placed {
    pub name: Arc<str>,
    pub letter: Rc<Drawn>,
    /// Where it begins, with the kerning before it.
    pub x: f64,
    /// The kerning before it.
    pub kern: f64,
}

impl Placed {
    pub fn end(&self) -> f64 {
        self.x + self.letter.width
    }
}

/// The letters of a line, placed.
#[derive(Default)]
pub struct Line {
    pub letters: Vec<Placed>,
    pub width: f64,
}

impl Line {
    pub fn of<N: AsRef<str>>(view: &View, names: &[N]) -> Line {
        let mut line = Line { letters: Vec::with_capacity(names.len()), width: 0.0 };
        for name in names {
            let name = name.as_ref();
            let kern = line.letters.last().map_or(0.0, |before| view.kern(&before.name, name));
            let letter = view.get(name);
            let x = line.width + kern;
            line.width = x + letter.width;
            line.letters.push(Placed { name: name.into(), letter, x, kern });
        }
        line
    }

    /// `names` set at a place that need not stand in the row of weights.
    pub fn at(view: &View, weight: &Weight, names: &[Arc<str>]) -> Line {
        let mut line = Line { letters: Vec::with_capacity(names.len()), width: 0.0 };
        for name in names {
            let kern = line.letters.last().map_or(0.0, |before| view.kern_at(weight, &before.name, name));
            let letter = view.letter_at(weight, name);
            let x = line.width + kern;
            line.width = x + letter.width;
            line.letters.push(Placed { name: Arc::clone(name), letter, x, kern });
        }
        line
    }
}

/// A letter with what stands on it: each glyph with its place, in font units from the start of the letter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cluster {
    pub glyphs: Vec<(Arc<str>, f64, f64)>,
    pub width: f64,
}

/// Which side of a letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Side {
        match self {
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }
}

/// A line on the paper: its start on the baseline, and points per font unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub origin: Pos2,
    pub scale: f32,
}

impl Stage {
    /// The point of the place `(x, y)` of the line, in font units with y up.
    pub fn point(&self, x: f64, y: f64) -> Pos2 {
        pos2(self.x(x), self.origin.y - y as f32 * self.scale)
    }

    pub fn x(&self, x: f64) -> f32 {
        self.origin.x + x as f32 * self.scale
    }

    /// Font units along the line at the point's `x`.
    pub fn units(&self, x: f32) -> f64 {
        if self.scale > 0.0 { f64::from((x - self.origin.x) / self.scale) } else { 0.0 }
    }

    pub fn draw(&self, painter: &Painter, ink: &Ink, line: &Line, colour: impl Fn(usize) -> Color32) {
        for (i, placed) in line.letters.iter().enumerate() {
            ink.letter(painter, &placed.letter, self.point(placed.x, 0.0), self.scale, colour(i));
        }
    }

    /// The letter whose advance holds the point's `x`, and the side it is nearer to.
    pub fn hit(&self, line: &Line, x: f32) -> Option<(usize, Side)> {
        let u = self.units(x);
        let i = line.letters.iter().position(|p| u >= p.x && u < p.end())?;
        let p = line.letters.get(i)?;
        Some((i, if u < p.x + p.letter.width / 2.0 { Side::Left } else { Side::Right }))
    }

    /// The edge of a letter within `reach` points of `x`, the nearest one: the letter and its side.
    pub fn edge(&self, line: &Line, x: f32, reach: f32, letters: impl Fn(usize) -> bool) -> Option<(usize, Side)> {
        let edges = line.letters.iter().enumerate().filter(|(i, _)| letters(*i)).flat_map(|(i, p)| [(i, Side::Left, p.x), (i, Side::Right, p.end())]);
        edges
            .map(|(i, side, at)| ((self.x(at) - x).abs(), i, side))
            .filter(|(d, ..)| *d <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, i, side)| (i, side))
    }
}
