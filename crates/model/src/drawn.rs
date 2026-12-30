//! Which glyphs count as drawn, for every *have/of* number.
//!
//! A glyph counts when each of its master layers holds something and every glyph it has as a component counts too. A
//! character for which nothing is drawn, such as the space, counts as it is.

use std::collections::{HashMap, HashSet};

use glyphcraft_glyphdata::is_blank;

use crate::{Font, Glyph, Shape};

/// Whether nothing is to be drawn for the glyph.
fn blank(glyph: &Glyph) -> bool {
    if !glyph.unicodes.is_empty() {
        return glyph.unicodes.iter().all(|code| is_blank(*code));
    }
    let name: &str = &glyph.name;
    matches!(name, ".null" | "NULL" | "CR" | "nonmarkingreturn") || matches!(name.split('.').next(), Some("space" | "nbspace"))
}

/// Whether the glyph holds something of its own on every master, a component counting as something.
fn filled(glyph: &Glyph) -> bool {
    // A color picture stands in a layer of its own, beside master layers that can be empty.
    let pictured = |layer: &&crate::Layer| {
        let attrs = &layer.info.attrs;
        let color = attrs.color_palette.is_some() || attrs.full_color;
        (color && !layer.shapes.is_empty()) || ((attrs.svg || attrs.sbix_size.is_some()) && layer.info.image.is_some())
    };
    let mut masters = glyph.layers.iter().filter(|layer| layer.is_master_layer()).peekable();
    let outlined = masters.peek().is_some() && masters.all(|layer| !layer.shapes.is_empty());
    outlined || glyph.layers.iter().filter(|layer| !layer.is_backup_layer()).any(|layer| pictured(&layer))
}

/// The names of the components of the glyph's master layers.
fn parts(glyph: &Glyph) -> HashSet<&str> {
    let shapes = glyph.layers.iter().filter(|layer| layer.is_master_layer()).flat_map(|layer| &layer.shapes);
    shapes.filter_map(|shape| if let Shape::Component(part) = shape { Some(part.glyph.as_str()) } else { None }).collect()
}

/// The names of the glyphs that count as drawn. A glyph that is made of itself does not.
pub fn drawn_glyphs(font: &Font) -> HashSet<&str> {
    let mut next: Vec<&str> = Vec::new();
    // By each glyph that waits: how many of its parts are not yet known to count.
    let mut waiting: HashMap<&str, usize> = HashMap::new();
    let mut used_in: HashMap<&str, Vec<&str>> = HashMap::new();
    for glyph in font.glyphs.iter() {
        let name: &str = &glyph.name;
        if blank(glyph) {
            next.push(name);
            continue;
        }
        if !filled(glyph) {
            continue;
        }
        let parts = parts(glyph);
        if parts.is_empty() {
            next.push(name);
            continue;
        }
        waiting.insert(name, parts.len());
        for part in parts {
            used_in.entry(part).or_default().push(name);
        }
    }
    let mut drawn = HashSet::new();
    while let Some(name) = next.pop() {
        drawn.insert(name);
        for user in used_in.remove(name).unwrap_or_default() {
            if let Some(left) = waiting.get_mut(user) {
                *left = left.saturating_sub(1);
                if *left == 0 {
                    next.push(user);
                }
            }
        }
    }
    drawn
}

/// What still has to be drawn for `names` to count: of each that does not, the glyphs at the bottom of its components
/// that hold nothing, or the glyph itself. Each once, in the order of `names`.
pub fn to_draw<'f>(font: &'f Font, names: impl IntoIterator<Item = &'f str>) -> Vec<&'f str> {
    let drawn = drawn_glyphs(font);
    let mut seen: HashSet<&str> = HashSet::new();
    let mut out = Vec::new();
    let mut next: Vec<&'f str> = names.into_iter().collect();
    next.reverse();
    while let Some(name) = next.pop() {
        if drawn.contains(name) || !seen.insert(name) {
            continue;
        }
        // A component that names no glyph is not one that can be drawn.
        let Some(glyph) = font.glyph(name) else { continue };
        let mut lacking: Vec<&str> = parts(glyph).into_iter().filter(|part| !drawn.contains(part) && font.glyph(part).is_some()).collect();
        if !filled(glyph) || lacking.is_empty() {
            out.push(name);
        } else {
            lacking.sort_unstable_by(|a, b| b.cmp(a));
            next.extend(lacking);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Component, Path};

    #[test]
    fn a_glyph_with_an_empty_part_does_not_count() {
        let mut font = Font::new("Test");
        for (name, codes) in [("space", vec![0x20]), ("a", vec![0x61]), ("acutecomb", vec![0x301]), ("aacute", vec![0xE1])] {
            font.add_glyph(name, codes, 500.0).unwrap();
        }
        font.glyph_mut("a").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        for part in ["a", "acutecomb"] {
            font.glyph_mut("aacute").unwrap().layers[0].shapes.push(Shape::Component(Component::new(part, 0.0, 0.0)));
        }
        let drawn = drawn_glyphs(&font);
        assert!(drawn.contains("space") && drawn.contains("a") && !drawn.contains("aacute"), "{drawn:?}");
        assert_eq!(to_draw(&font, ["space", "a", "aacute"]), ["acutecomb"]);
        font.glyph_mut("acutecomb").unwrap().layers[0].shapes.push(Shape::Path(Path::rect(0.0, 0.0, 10.0, 10.0)));
        assert!(drawn_glyphs(&font).contains("aacute"));
    }
}
