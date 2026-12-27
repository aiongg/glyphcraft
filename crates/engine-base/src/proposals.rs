//! What the app places as a proposal is marked To Review: the characters it builds from components. The mark is set in
//! the edit that builds them, so it is part of the same undo step.

use std::sync::Arc;

use glyphcraft_model::{Font, Glyph, Review, Shape, Transform};

/// The commands that build characters.
const BUILDING: [&str; 4] = ["font.buildFromConstructions", "glyph.addGlyphs", "glyph.createComposite", "glyph.createCompositeAllMasters"];

/// Whether what the command builds is a proposal.
pub fn proposes(command: &str) -> bool {
    BUILDING.contains(&command)
}

/// The components of every layer of the glyph, with where each is placed.
fn placed(g: &Glyph) -> Vec<(&str, &str, Transform)> {
    g.layers
        .iter()
        .flat_map(|layer| {
            layer.shapes.iter().filter_map(|shape| match shape {
                Shape::Component(c) => Some((layer.id.as_str(), c.glyph.as_str(), c.transform)),
                _ => None,
            })
        })
        .collect()
}

/// Marks To Review each glyph of `next` whose components are not those it had in `before`.
pub fn mark(next: &mut Font, before: &Font) {
    let built: Vec<String> = next
        .glyphs
        .iter()
        .filter_map(|g| {
            let was = before.glyph(&g.name);
            if was.is_some_and(|was| Arc::ptr_eq(was, g)) {
                return None;
            }
            let now = placed(g);
            let new = !now.is_empty() && was.is_none_or(|was| placed(was) != now);
            (new && g.info.review() != Some(Review::ToReview)).then(|| g.name.clone())
        })
        .collect();
    for name in built {
        if let Ok(mut g) = next.glyph_mut(&name) {
            g.info.set_review(Some(Review::ToReview));
        }
    }
}
