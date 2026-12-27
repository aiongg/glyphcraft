//! Accents typed after a letter stand on it, anchor on anchor, as in the finished font.

use std::collections::HashSet;

use glyphcraft_components::propagate::{EffectiveAnchor, effective_anchors};
use glyphcraft_kit::engine::model::Font;

use crate::plan::Letter;

/// The most accents that are placed on one letter.
const MOST: usize = 32;

/// Puts the accents of a row on the letters before them. They take no room of their own. `marks` names the accents.
pub(crate) fn place(font: &Font, master: &str, marks: &HashSet<String>, scale: f64, letters: &mut [Letter]) {
    if !letters.iter().any(|letter| marks.contains(&letter.glyph)) {
        return;
    }
    let anchors = |glyph: &str| effective_anchors(font, glyph, master).unwrap_or_default();
    // What an accent can stand on: its place among `letters`, which part of a ligature it is, and its anchors.
    let mut under: Vec<(usize, usize, Vec<EffectiveAnchor>)> = Vec::new();
    for at in 0..letters.len() {
        let Some(letter) = letters.get(at).cloned() else { return };
        let own = anchors(&letter.glyph);
        if !marks.contains(&letter.glyph) || letter.part_of.is_some() {
            let drawn = letter.part_of.and_then(|first| letters.iter().position(|other| other.at.letter == first)).unwrap_or(at);
            let own = if drawn == at { own } else { letters.get(drawn).map(|first| anchors(&first.glyph)).unwrap_or_default() };
            under = vec![(drawn, at.saturating_sub(drawn), own)];
            continue;
        }
        // The accent before it is nearer than the letter.
        let found = under.iter().rev().find_map(|(on, part, theirs)| {
            own.iter().find_map(|mark| {
                let name = mark.name.strip_prefix('_')?;
                let numbered = format!("{name}_{}", part.saturating_add(1));
                let on_it = theirs.iter().find(|anchor| anchor.name == numbered).or_else(|| theirs.iter().find(|anchor| anchor.name == name))?;
                Some((*on, (on_it.x - mark.x) * scale, (on_it.y - mark.y) * scale))
            })
        });
        let Some((on, x, y)) = found else { continue };
        let Some((base_x, base_line)) = letters.get(on).map(|base| (base.x, base.baseline)) else { continue };
        // What follows moves up to the letter.
        let (left, right_to_left) = (letter.x, letter.right_to_left());
        for other in letters.iter_mut().filter(|other| if right_to_left { other.x < left } else { other.x > left }) {
            other.shift(if right_to_left { letter.advance } else { -letter.advance });
        }
        let edge = at.checked_sub(1).and_then(|before| letters.get(before)).map_or(left, |before| before.edges[1]);
        if let Some(mark) = letters.get_mut(at) {
            (mark.x, mark.baseline, mark.advance, mark.kern, mark.edges) = (base_x + x, base_line - y, 0.0, 0.0, [edge, edge]);
        }
        if under.len() < MOST {
            under.push((at, 0, own));
        }
    }
}
