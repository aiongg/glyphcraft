//! Part of `cmd::glyph_set`: what more than one area uses of it.

use std::collections::HashMap;
use std::sync::Arc;

use glyphcraft_components::compose::take_class;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, GlyphTable, MAX_GLYPHS, ModelError, Shape, glyph_props};

use super::widths::new_glyph_layers;
use super::*;

/// An empty glyph with a layer for every master of `font`. A name that starts with an
/// underscore makes a helper glyph that does not export (`components.underscoreNameNotExported`).
pub fn fresh_glyph(font: &Font, data: &GlyphData, name: &str, code_points: &[u32]) -> Glyph {
    let mut g = Glyph::new(name);
    g.export = !(name.starts_with('_') || glyphcraft_model::glyphdata::han_parts::is_form(name));
    g.unicodes = code_points.to_vec();
    g.layers = new_glyph_layers(font, Some(data), name, code_points);
    g
}

/// Puts a copy of each glyph of `made`, an original and the free name of its copy, right after the original in the
/// glyph order, with everything but the code points. Each original is named once. A copy whose name says nothing has
/// the category and script of its original, or of what that is built of.
pub fn insert_copies(s: &mut Session, label: &str, made: &[(String, String)]) -> Result<()> {
    let data = s.glyph_data()?;
    s.edit(label, |font| put_copies(font, &data, made))
}

/// [`insert_copies`] as a part of an edit.
pub fn put_copies(font: &mut Font, data: &GlyphData, made: &[(String, String)]) -> Result<()> {
    if font.glyphs.len().saturating_add(made.len()) > MAX_GLYPHS {
        return Err(ModelError::TooManyGlyphs.into());
    }
    let names: HashMap<&str, &str> = made.iter().map(|(glyph, copy)| (glyph.as_str(), copy.as_str())).collect();
    let mut out = Vec::with_capacity(font.glyphs.len().saturating_add(made.len()));
    for g in font.glyphs.as_arcs() {
        out.push(Arc::clone(g));
        if let Some(name) = names.get(g.name.as_str()) {
            let mut copy = Glyph::clone(g);
            copy.name = (*name).to_string();
            copy.unicodes.clear();
            copy.file_name = None;
            let parts = match glyph_props(g, data, false).category.value {
                Some(_) => vec![g.name.clone()],
                None => parts_of(g),
            };
            take_class(font, data, &mut copy, &parts);
            out.push(Arc::new(copy));
        }
    }
    font.glyphs = GlyphTable::from_glyphs(out);
    glyphcraft_model::ufo_kept::copy_glyphs(font, made);
    Ok(())
}

/// The glyphs of the components on the first layer of `glyph`.
fn parts_of(glyph: &Glyph) -> Vec<String> {
    let shapes = glyph.layers.first().into_iter().flat_map(|layer| &layer.shapes);
    shapes.filter_map(|shape| if let Shape::Component(c) = shape { Some(c.glyph.to_string()) } else { None }).collect()
}
