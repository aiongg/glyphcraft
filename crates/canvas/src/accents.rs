//! Accents stand on the letter before them, anchor on anchor, as in the finished font: those that were typed, and those the
//! features took off a letter. One without a fitting anchor stays where the compiled features put it, and so does one in a
//! font whose code places accents, unless its anchors or those under it moved after the compile: the code may place it too.

use std::collections::{BTreeSet, HashSet};

use glyphcraft_components::propagate::{EffectiveAnchor, effective_anchors};
use glyphcraft_kit::engine::model::Font;

use crate::plan::Letter;

/// The most accents that are placed on one letter.
const MOST: usize = 32;

/// A glyph of a row: its letter, and which of the further glyphs of that letter it is; `None` for the letter's own.
type Spot = (usize, Option<usize>);

/// Something an accent can stand on: where it is, which part of a ligature it is, and its anchors.
type Under = (Spot, usize, Vec<EffectiveAnchor>);

fn same(now: &[EffectiveAnchor], then: &[EffectiveAnchor]) -> bool {
    now.len() == then.len() && now.iter().zip(then).all(|(a, b)| a.name == b.name && a.x == b.x && a.y == b.y)
}

fn spot(letters: &[Letter], (at, more): Spot) -> Option<(f64, f64)> {
    let letter = letters.get(at)?;
    match more {
        None => Some((letter.x, letter.baseline)),
        Some(more) => letter.more.get(more).map(|more| (more.x, more.baseline)),
    }
}

/// Puts the accents of a row on the letters before them. They take no room of their own. `marks` names the accents, `typed`
/// the letters of the line as they were typed, and `apart` the places the features don't join; `placed` gives the font as it was compiled, for a master whose accents the
/// features have placed.
pub(crate) fn place<'a>(
    font: &Font,
    placed: impl Fn(&str) -> Option<&'a Font>,
    marks: &HashSet<String>,
    (typed, apart): (&[String], &BTreeSet<usize>),
    scale: f64,
    letters: &mut [Letter],
) {
    if !letters.iter().any(|letter| marks.contains(&letter.glyph) || letter.more.iter().any(|more| more.mark)) {
        return;
    }
    let anchors = |glyph: &str, master: &str| effective_anchors(font, glyph, master).unwrap_or_default();
    // Whether the features know the anchors of a glyph as they are now.
    let known = |glyph: &str, master: &str, now: &[EffectiveAnchor]| {
        placed(master).is_some_and(|then| effective_anchors(then, glyph, master).is_ok_and(|then| same(now, &then)))
    };
    let mut under: Vec<Under> = Vec::new();
    // The features know all of `under`.
    let mut all_known = false;
    for at in 0..letters.len() {
        let Some(letter) = letters.get(at).cloned() else { return };
        let own = anchors(&letter.glyph, &letter.master);
        let own_known = known(&letter.glyph, &letter.master, &own);
        if !marks.contains(&letter.glyph) || letter.part_of.is_some() {
            let drawn = letter.part_of.and_then(|first| letters.iter().position(|other| other.at.letter == first)).unwrap_or(at);
            let (own, own_known) = match letters.get(drawn).filter(|_| drawn != at) {
                Some(drawn) => {
                    let own = anchors(&drawn.glyph, &drawn.master);
                    let own_known = known(&drawn.glyph, &drawn.master, &own);
                    (own, own_known)
                }
                None => (own, own_known),
            };
            all_known = own_known;
            under = vec![((drawn, None), at.saturating_sub(drawn), own)];
        } else {
            // A letter that went into a ligature all but its accent: the accent is on that part of it.
            if let Some((_, part, _)) = under.first_mut()
                && typed.get(letter.at.letter).is_some_and(|typed| !marks.contains(typed))
            {
                *part = part.saturating_add(1);
            }
            let edge = at.checked_sub(1).and_then(|before| letters.get(before)).map(|before| before.edges[1]);
            // The features don't see what stands under an accent that was added apart from it.
            all_known &= own_known && !apart.contains(&letter.at.letter);
            match found(&under, &own, scale, letters).filter(|_| !all_known) {
                Some((x, baseline)) => {
                    // What follows moves up to the letter.
                    let (left, right_to_left) = (letter.x, letter.right_to_left());
                    for other in letters.iter_mut().filter(|other| if right_to_left { other.x < left } else { other.x > left }) {
                        other.shift(if right_to_left { letter.advance } else { -letter.advance });
                    }
                    if let Some(mark) = letters.get_mut(at) {
                        let edge = edge.unwrap_or(left);
                        (mark.x, mark.baseline, mark.advance, mark.kern, mark.edges) = (x, baseline, 0.0, 0.0, [edge, edge]);
                    }
                }
                // The features placed it.
                None if letter.advance == 0.0 => {
                    if let (Some(mark), Some(edge)) = (letters.get_mut(at), edge) {
                        mark.edges = [edge, edge];
                    }
                }
                None => {}
            }
            if under.len() < MOST {
                under.push(((at, None), 0, own));
            }
        }
        for (index, more) in letter.more.iter().enumerate() {
            let own = anchors(&more.glyph, &letter.master);
            let own_known = known(&more.glyph, &letter.master, &own);
            if !more.mark {
                all_known = own_known;
                under = vec![((at, Some(index)), 0, own)];
                continue;
            }
            all_known &= own_known;
            if let Some((x, baseline)) = found(&under, &own, scale, letters).filter(|_| !all_known)
                && let Some(more) = letters.get_mut(at).and_then(|letter| letter.more.get_mut(index))
            {
                (more.x, more.baseline) = (x, baseline);
            }
            if under.len() < MOST {
                under.push(((at, Some(index)), 0, own));
            }
        }
    }
}

/// Where an accent with the anchors `own` stands: on the accent before it rather than on the letter.
fn found(under: &[Under], own: &[EffectiveAnchor], scale: f64, letters: &[Letter]) -> Option<(f64, f64)> {
    let (on, x, y) = under.iter().rev().find_map(|(on, part, theirs)| {
        own.iter().find_map(|mark| {
            let name = mark.name.strip_prefix('_')?;
            let numbered = format!("{name}_{}", part.saturating_add(1));
            let on_it = theirs.iter().find(|anchor| anchor.name == numbered).or_else(|| theirs.iter().find(|anchor| anchor.name == name))?;
            Some((*on, (on_it.x - mark.x) * scale, (on_it.y - mark.y) * scale))
        })
    })?;
    let (base_x, baseline) = spot(letters, on)?;
    Some((base_x + x, baseline - y))
}

/// Why an accent typed after the letters `before` can't stand on them: a sentence that names the letter and the anchor it
/// lacks. `None` for a glyph that is no accent, and for one that finds its place.
pub(crate) fn unplaced(font: &Font, master: &str, before: &[String], accent: &str) -> Option<String> {
    let anchors = |glyph: &str| effective_anchors(font, glyph, master).unwrap_or_default();
    let own = anchors(accent);
    let wanted: Vec<&str> = own.iter().filter_map(|anchor| anchor.name.strip_prefix('_')).collect();
    if wanted.is_empty() {
        return None;
    }
    for letter in before.iter().rev().take(MOST) {
        let theirs = anchors(letter);
        // Parts of a ligature have numbers, such as `top_1`.
        let fits = |name: &str, wanted: &str| name.strip_prefix(wanted).is_some_and(|rest| rest.is_empty() || rest.starts_with('_'));
        if theirs.iter().any(|anchor| wanted.iter().any(|wanted| fits(&anchor.name, wanted))) {
            return None;
        }
        if !theirs.iter().any(|anchor| anchor.name.starts_with('_')) {
            return Some(format!("{letter} has no anchor {} for {accent}", wanted.join(" or ")));
        }
    }
    None
}
