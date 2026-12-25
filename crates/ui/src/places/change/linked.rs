//! What has to follow Auto Space: a glyph keeps the key that links its side to another one, such as `=n`, with the number it
//! had when the key was last applied.

use std::collections::{HashMap, HashSet};

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Shape};
use glyphcraft_spacing::keys::Body;
use glyphcraft_spacing::{Field, derives_metrics_with, effective_key, parse_stored};

/// What reads a glyph.
#[derive(Clone, Copy)]
enum Reader<'f> {
    /// A key of this glyph names it.
    Key(&'f str),
    /// This glyph has it as a component.
    Part(&'f str),
}

/// The glyphs with a key that reads, in `master`, what became different there from `before` to `after`, by itself or by way of
/// others, in the order of the font. A locked glyph and one that alignment places are left out. A key of another master that
/// reads this one is not looked for.
pub fn behind<'f>(before: &Font, after: &'f Font, data: Option<&GlyphData>, master: &str) -> Vec<&'f str> {
    let mut readers: HashMap<String, Vec<Reader<'f>>> = HashMap::new();
    let mut open: Vec<&'f str> = Vec::new();
    for glyph in after.glyphs.iter() {
        let Some(layer) = glyph.layer(master) else { continue };
        let name = glyph.name.as_str();
        if before.glyph(name).and_then(|old| old.layer(master)) != Some(layer) {
            open.push(name);
        }
        for field in [Field::Left, Field::Right, Field::Width] {
            let Some((scope, text)) = effective_key(glyph, layer, field) else { continue };
            let Ok(key) = parse_stored(text, scope, field, |n| after.glyph(n).is_some()) else { continue };
            let of = match key.body {
                Body::Name { name: of, .. } => of,
                Body::SelfMirror => name.to_string(),
                Body::Constant(_) | Body::Signed(_) => continue,
            };
            readers.entry(of).or_default().push(Reader::Key(name));
        }
        for shape in &layer.shapes {
            if let Shape::Component(part) = shape {
                readers.entry(part.glyph.clone()).or_default().push(Reader::Part(name));
            }
        }
    }
    if readers.is_empty() {
        return Vec::new();
    }
    let mut seen: HashSet<&str> = open.iter().copied().collect();
    let mut linked: HashSet<&str> = HashSet::new();
    while let Some(at) = open.pop() {
        for reader in readers.get(at).into_iter().flatten() {
            let (Reader::Key(name) | Reader::Part(name)) = *reader;
            if matches!(reader, Reader::Key(_)) {
                linked.insert(name);
            }
            if seen.insert(name) {
                open.push(name);
            }
        }
    }
    let placed = |glyph: &str| after.glyph(glyph).and_then(|g| Some(derives_metrics_with(after, data, g, g.layer(master)?))) == Some(true);
    let free = after.glyphs.iter().filter(|glyph| linked.contains(glyph.name.as_str()) && !glyph.info.locked);
    free.map(|glyph| glyph.name.as_str()).filter(|name| !placed(name)).collect()
}
