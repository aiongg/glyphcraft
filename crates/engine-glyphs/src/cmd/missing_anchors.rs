//! Which anchors a typed accent lacks: `missingAnchors` of `textPreview.layout`.
//!
//! An accent stands on the letter before it, or on an accent of the same side between them, where the one has the anchor
//! `top` and the other `_top`. Without the pair a program puts it somewhere else, so the reply names the glyph and the anchor.

use std::collections::{BTreeSet, HashMap};

use glyphcraft_components::compose::is_mark;
use glyphcraft_components::default_anchors::default_anchor_names;
use glyphcraft_components::propagate::effective_anchors_with;
use glyphcraft_model::Font;
use glyphcraft_model::glyphdata::GlyphData;
use serde_json::{Value, json};

/// Most missing anchors one reply names.
const MAX_NAMED: usize = 100;

/// How many accents on one letter are looked at for the next one.
const MAX_STACKED: usize = 32;

/// The missing anchors in a text of `font`, seen in `master`: `[{glyph, anchor, mark, message}]`, each once. `lines` holds the
/// glyphs of each line in any order: the item of the text each came from, and whether it is a mark known to hang on a glyph.
pub(super) fn missing_anchors<'a>(font: &Font, data: &GlyphData, master: &str, lines: impl Iterator<Item = Vec<(usize, &'a str, bool)>>) -> Value {
    let mut marks: HashMap<&'a str, bool> = HashMap::new();
    let mut anchors: HashMap<&'a str, Vec<String>> = HashMap::new();
    let mut found: BTreeSet<(String, String, String)> = BTreeSet::new();
    for mut line in lines {
        for (_, name, _) in &line {
            marks
                .entry(name)
                .or_insert_with(|| is_mark(font, data, name) && default_anchor_names(font, data, name).iter().any(|a| a.starts_with('_')));
        }
        let mark = |name: &str| marks.get(name).copied().unwrap_or(false);
        // In the order of the text: a letter before its accents, which share its item.
        line.sort_by_key(|(item, name, _)| (*item, mark(name)));
        // The letter, and the accents on it so far.
        let mut stack: Vec<&'a str> = Vec::new();
        for (_, name, held) in line {
            if !mark(name) {
                stack = vec![name];
                continue;
            }
            if stack.is_empty() || found.len() >= MAX_NAMED {
                continue;
            }
            for glyph in stack.iter().copied().chain([name]) {
                anchors.entry(glyph).or_insert_with(|| {
                    let all = effective_anchors_with(font, Some(data), glyph, master).unwrap_or_default();
                    all.into_iter().map(|a| a.name).collect()
                });
            }
            let of = |glyph: &str| anchors.get(glyph).map(Vec::as_slice).unwrap_or_default();
            let attaches: Vec<&str> = of(name).iter().filter_map(|a| a.strip_prefix('_')).filter(|a| !a.is_empty()).collect();
            if held {
                // It stands already.
            } else if let Some(first) = attaches.first() {
                // The accent it would stand on: the last one of its side.
                let same_side = |glyph: &&str| of(glyph).iter().any(|a| a.strip_prefix('_').is_some_and(|a| attaches.contains(&a)));
                let under = stack.iter().skip(1).rev().copied().find(same_side).or(stack.first().copied());
                if let Some(under) = under.filter(|under| !attaches.iter().any(|at| of(under).iter().any(|a| offers(a, at)))) {
                    found.insert((under.to_string(), (*first).to_string(), name.to_string()));
                }
            } else if let Some(usual) = default_anchor_names(font, data, name).into_iter().find(|a| a.starts_with('_')) {
                found.insert((name.to_string(), usual, name.to_string()));
            }
            stack.push(name);
            if stack.len() > MAX_STACKED {
                stack.remove(1);
            }
        }
    }
    found
        .into_iter()
        .map(|(glyph, anchor, mark)| {
            let message = if glyph == mark {
                format!("{mark} has no anchor {anchor}, so it can’t stand on a letter.")
            } else {
                format!("{glyph} has no anchor {anchor}, so {mark} can’t stand on it.")
            };
            json!({ "glyph": glyph, "anchor": anchor, "mark": mark, "message": message })
        })
        .collect()
}

/// Whether the anchor `name` takes a mark that attaches at `at`: by that name, or as the place of one letter of a ligature
/// (`top_2`).
fn offers(name: &str, at: &str) -> bool {
    let number = |rest: &str| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
    name.strip_prefix(at).is_some_and(|rest| rest.is_empty() || rest.strip_prefix('_').is_some_and(number))
}
