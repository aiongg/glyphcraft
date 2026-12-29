//! The letters a filter changes without their being selected: those the selected ones are made of, and all that follow them.

use std::collections::{HashMap, HashSet};

use glyphcraft_kit::engine::model::{Font, Shape};
use glyphcraft_widgets::blocks::Sign;

/// The glyphs of `now` that look other than in `before` and are not among `selected`, in font order.
pub fn too(before: &Font, now: &Font, selected: &[String]) -> Vec<Sign> {
    let mut changed: HashSet<&str> = HashSet::new();
    for glyph in now.glyphs.iter() {
        if before.glyph(&glyph.name).is_some_and(|was| !std::ptr::eq(was, glyph) && was.layers != glyph.layers) {
            changed.insert(&glyph.name);
        }
    }
    if changed.is_empty() {
        return Vec::new();
    }
    // A glyph whose components show a changed one looks changed, also where nothing of its own is.
    let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
    for glyph in now.glyphs.iter() {
        for shape in glyph.layers.iter().flat_map(|layer| layer.shapes.iter()) {
            if let Shape::Component(part) = shape {
                users.entry(&part.glyph).or_default().push(&glyph.name);
            }
        }
    }
    let mut queue: Vec<&str> = changed.iter().copied().collect();
    while let Some(name) = queue.pop() {
        for user in users.get(name).into_iter().flatten() {
            if changed.insert(user) {
                queue.push(user);
            }
        }
    }
    for name in selected {
        changed.remove(name.as_str());
    }
    let shown = now.glyphs.iter().filter(|glyph| changed.contains(&*glyph.name));
    shown
        .map(|glyph| {
            let letter = glyph.unicodes.first().copied().and_then(char::from_u32).map(String::from).unwrap_or_default();
            Sign { letter, name: glyph.name.to_string(), there: true, ..Sign::default() }
        })
        .collect()
}
