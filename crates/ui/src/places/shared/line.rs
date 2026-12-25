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
use crate::places::tokens::Look;

/// A letter in a line.
pub struct Placed {
    pub name: Arc<str>,
    pub letter: Rc<Drawn>,
    /// Where it begins, with the kerning before it.
    pub x: f64,
    /// The kerning before it.
    pub kern: f64,
    /// The glyph whose drawings do not blend, where the letter stands as the nearest master has it.
    pub instead: Option<Arc<str>>,
}

impl Placed {
    pub fn end(&self) -> f64 {
        self.x + self.letter.width
    }

    /// The colour it is drawn in on a line of `colour`: pale where another weight stands in for it.
    pub fn colour(&self, look: &Look, colour: Color32) -> Color32 {
        if self.instead.is_some() { look.pale } else { colour }
    }
}

/// The letters of a line, placed.
#[derive(Default)]
pub struct Line {
    pub letters: Vec<Placed>,
    pub width: f64,
}

impl Line {
    /// `names` at the weight of `view`; an empty line without one.
    pub fn of<N: AsRef<str>>(view: &View, names: &[N]) -> Line {
        view.weight().map(|weight| Line::at(view, weight, names)).unwrap_or_default()
    }

    /// `names` set at a place that need not stand in the row of weights.
    pub fn at<N: AsRef<str>>(view: &View, weight: &Weight, names: &[N]) -> Line {
        Line::kerned(view, weight, names, |left, right| view.kern_at(weight, left, right))
    }

    /// `names` at `weight`, with the kerning `kern` gives between two of them.
    pub fn kerned<N: AsRef<str>>(view: &View, weight: &Weight, names: &[N], kern: impl Fn(&str, &str) -> f64) -> Line {
        let mut line = Line { letters: Vec::with_capacity(names.len()), width: 0.0 };
        for name in names {
            let name = name.as_ref();
            let kern = line.letters.last().map_or(0.0, |before| kern(&before.name, name));
            let (letter, instead) = view.shown_at(weight, name);
            let x = line.width + kern;
            line.width = x + letter.width;
            line.letters.push(Placed { name: name.into(), letter, x, kern, instead });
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

    /// The line of the height `y` on a screen of `pixels` per point: its middle and its thickness. It lies outside the letters,
    /// on whole pixels as they do ([`Ink::letter`]): under those that stand on it at the baseline and below, over those that
    /// reach up to it above the baseline.
    pub fn height_line(&self, y: f64, pixels: f32) -> (f32, f32) {
        let pixels = if pixels.is_finite() && pixels > 0.0 { pixels } else { 1.0 };
        let whole = |at: f32| (at * pixels).round() / pixels;
        let edge = whole(whole(self.origin.y) - y as f32 * self.scale);
        let thick = pixels.round().max(1.0) / pixels;
        (if y > 0.0 { edge - thick / 2.0 } else { edge + thick / 2.0 }, thick)
    }

    pub fn x(&self, x: f64) -> f32 {
        self.origin.x + x as f32 * self.scale
    }

    /// Font units along the line at the point's `x`.
    pub fn units(&self, x: f32) -> f64 {
        if self.scale > 0.0 { f64::from((x - self.origin.x) / self.scale) } else { 0.0 }
    }

    /// Draws the letters of `line` in `colour`, pale those another weight stands in for.
    pub fn draw(&self, painter: &Painter, look: &Look, ink: &Ink, line: &Line, colour: Color32) {
        for placed in &line.letters {
            ink.letter(painter, &placed.letter, self.point(placed.x, 0.0), self.scale, placed.colour(look, colour));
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::super::doc::Doc;
    use super::super::store::Store;
    use super::*;
    use crate::places::testing::font;

    /// Bold's o lacks a corner that Regular's has, so Medium has none: it stands as Bold has it, in its room, and is the
    /// only one drawn pale.
    #[test]
    fn a_letter_that_does_not_blend_keeps_its_room_in_every_weight() {
        let mut s = font();
        s.edit("a corner less", |font| {
            let mut o = font.glyph_mut("o")?;
            if let Some(glyphcraft_model::Shape::Path(path)) = o.layers.get_mut(1).and_then(|l| l.shapes.first_mut()) {
                path.nodes.pop();
            }
            Ok(())
        })
        .unwrap();
        let view = View { doc: Doc::read(&mut s, None).unwrap(), weight: 0, store: Rc::new(Store::default()) };
        let rows = |view: &View| (0..3).map(|weight| Line::of(&view.at(weight), &["n", "o", "n"])).collect::<Vec<_>>();
        rows(&view);
        assert!(view.store.fulfil(&mut s));
        rows(&view);
        view.store.fulfil(&mut s);
        let rows = rows(&view);
        let instead: Vec<Vec<Option<&str>>> = rows.iter().map(|line| line.letters.iter().map(|l| l.instead.as_deref()).collect()).collect();
        assert_eq!(instead, [[None; 3], [None, Some("o"), None], [None; 3]]);
        let widths: Vec<Vec<f64>> = rows.iter().map(|line| line.letters.iter().map(|l| l.letter.width).collect()).collect();
        assert_eq!(widths, [[480.0, 490.0, 480.0], [510.0, 550.0, 510.0], [540.0, 550.0, 540.0]]);
        assert_eq!(rows[1].width, 1570.0);
        assert!(rows[1].letters[1].letter.bounds.is_some());
    }

    /// The line of a height touches the flat letters that end there and does not lie on them, wherever the line of text stands,
    /// at every zoom and on every screen.
    #[test]
    fn the_line_of_a_height_touches_the_letters_from_outside() {
        for pixels in [1.0f32, 1.25, 1.5, 2.0, 3.0] {
            for scale in [0.05f32, 0.143, 0.2145, 0.572, 3.0] {
                for part in 0..20u8 {
                    let stage = Stage { origin: pos2(10.0, 300.0 + f32::from(part) / 20.0), scale };
                    // Where the ink puts the baseline of a letter.
                    let base = (stage.origin.y * pixels).round() / pixels;
                    for height in [-200.0f64, 0.0, 500.0, 810.0] {
                        let end = base - height as f32 * scale;
                        let (middle, thick) = stage.height_line(height, pixels);
                        let near = if height > 0.0 { middle + thick / 2.0 } else { middle - thick / 2.0 };
                        let off = (near - end).abs() * pixels;
                        let most = if height == 0.0 { 0.01 } else { 0.51 };
                        assert!(off <= most, "{height} at {scale}, {pixels} pixels, {part}: {off} pixels off");
                        let on = near * pixels;
                        assert!((on - on.round()).abs() < 0.01, "on whole pixels");
                    }
                }
            }
        }
    }
}
