//! Letters that have no picture at a weight, because their drawings do not blend or because nobody drew them there: a sign
//! in their place, and the words that say which letters they are.

use std::sync::Arc;

use egui::{Color32, Painter, Rect, Stroke, StrokeKind, Vec2, pos2};

use super::ProofWords;
use crate::places::kit::{Icon, icon};
use crate::places::shared::doc::Doc;
use crate::places::shared::store::Lacks;
use crate::places::tokens::size;

/// The least room of a sign, how high it is, and what it leaves free at its sides, in ems.
const LEAST: f32 = 0.3;
const HIGH: f32 = 0.6;
const SIDE: f32 = 0.05;
/// The smallest picture that can still be recognized in it.
const SMALLEST: f32 = 8.0;
/// Most letters that are named, and most weights of each.
const LETTERS: usize = 6;
const WEIGHTS: usize = 4;

/// The letters without a picture among those that show, with their weights.
#[derive(Debug, Default)]
pub struct Lacking {
    blend: Vec<(String, Vec<String>)>,
    drawing: Vec<(String, Vec<String>)>,
}

impl Lacking {
    /// `name` has no picture at `weight`. Where a part of it is at fault, that part is the letter that is named.
    pub fn add(&mut self, doc: &Doc, name: &Arc<str>, why: &Lacks, weight: &str) {
        let (list, letter) = match why {
            Lacks::Blend(part) => (&mut self.blend, part),
            Lacks::Drawing => (&mut self.drawing, name),
        };
        note(list, doc.show(letter), weight);
    }

    /// What there is to say, a line for each reason.
    pub fn says(&self, words: &ProofWords) -> Vec<String> {
        let mut said = Vec::new();
        if !self.blend.is_empty() {
            said.push(words.no_blend.fill(&[("letters", named(&self.blend).as_str())]));
        }
        if !self.drawing.is_empty() {
            said.push(words.no_drawing.fill(&[("letters", named(&self.drawing).as_str())]));
        }
        said
    }
}

fn note(list: &mut Vec<(String, Vec<String>)>, letter: String, weight: &str) {
    match list.iter_mut().find(|(known, _)| *known == letter) {
        Some((_, weights)) if weights.iter().any(|known| known == weight) => {}
        Some((_, weights)) => weights.push(weight.to_string()),
        None => list.push((letter, vec![weight.to_string()])),
    }
}

/// `j (Light, Medium), q (Bold)`.
fn named(list: &[(String, Vec<String>)]) -> String {
    let some = |all: Vec<String>, most: usize| {
        let more = all.len() > most;
        let mut some = all.into_iter().take(most).collect::<Vec<_>>().join(", ");
        if more {
            some.push('…');
        }
        some
    };
    let one = |(letter, weights): &(String, Vec<String>)| format!("{letter} ({})", some(weights.clone(), WEIGHTS));
    some(list.iter().map(one).collect(), LETTERS)
}

/// How wide the sign of a letter is that has the room `wide`, in the unit of both.
pub fn width(wide: f32, em: f32) -> f32 {
    wide.max(em * LEAST)
}

/// The sign for a letter with its origin at `(x, y)` that has the room `wide`, at `em` points per em.
pub fn sign(painter: &Painter, (x, y): (f32, f32), wide: f32, em: f32, colour: Color32) {
    if !(x.is_finite() && y.is_finite() && em.is_finite() && em > 0.0) {
        return;
    }
    let side = em * SIDE;
    let rect = Rect::from_min_max(pos2(x + side, y - em * HIGH), pos2(x + width(wide, em) - side, y));
    painter.rect_stroke(rect, 1.0, Stroke::new(1.0, colour), StrokeKind::Inside);
    let picture = (rect.width().min(rect.height()) * 0.7).min(size::icon());
    if picture >= SMALLEST {
        icon::paint(painter, Rect::from_center_size(rect.center(), Vec2::splat(picture)), Icon::Warning, picture, colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_is_named_once_with_its_weights_and_long_lists_end() {
        let mut list = Vec::new();
        for (letter, weight) in [("j", "Light"), ("q", "Bold"), ("j", "Medium"), ("j", "Light")] {
            note(&mut list, letter.into(), weight);
        }
        assert_eq!(named(&list), "j (Light, Medium), q (Bold)");
        for weight in ["A", "B", "C"] {
            note(&mut list, "j".into(), weight);
        }
        for letter in ["a", "b", "c", "d", "e"] {
            note(&mut list, letter.into(), "Light");
        }
        assert_eq!(named(&list), "j (Light, Medium, A, B…), q (Bold), a (Light), b (Light), c (Light), d (Light)…");
    }
}
