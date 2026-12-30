//! Composites placed on drawings that differ from the stored ones.
//!
//! Rows: `glyph.setSourceActive`, `components.liveUpdateFromBaseGlyph`.
//!
//! A finished font draws a master layer that is left out, or that is missing, from the other layers of its glyph. Automatic
//! alignment has stored in each composite what the stored drawing gave. [`Followers::place`] gives the composites the places
//! and the width that the other drawing gives them:
//! - Only a layer with a component that reads such a drawing, or a layer that follows one, is placed. That includes a layer
//!   between the masters whose base is interpolated there, since that reads the base's layers of all masters.
//! - A layer stays where the other drawing makes no difference to what alignment gives, also when it is not placed as
//!   alignment would place it.
//! - Letters in a row that are stored without the kerning between them stay without it.
//! - A locked glyph, a locked layer, and everything alignment does not place stay as they are.

use std::collections::{HashMap, HashSet};

use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::sources::is_inactive;
use glyphcraft_model::{Font, Glyph, Layer, Shape};

use crate::align::{align_layer_cached, align_layer_unkerned, alignment_off};
use crate::metrics::{affected_order, reads_a_layer};
use crate::propagate::AnchorCache;

/// Layers, by the place of their glyph in the font: their ids.
pub type LayerSet = HashMap<usize, HashSet<String>>;

pub fn holds(set: &LayerSet, glyph: usize, layer: &str) -> bool {
    set.get(&glyph).is_some_and(|ids| ids.contains(layer))
}

/// Places composites in a font whose glyphs stand in the order of the stored one.
pub struct Followers<'a> {
    stored: &'a Font,
    /// The anchors of the stored font, and those of the font in which the composites are placed.
    stored_anchors: AnchorCache,
    anchors: AnchorCache,
    /// The layers that are drawn from others of their glyph. They are read and never placed.
    drawn: &'a LayerSet,
    /// Every layer that is not as stored, or that shows one that is not.
    moved: LayerSet,
    /// The glyphs with a layer that is placed otherwise than stored.
    changed: HashSet<usize>,
}

impl<'a> Followers<'a> {
    pub fn new(stored: &'a Font, data: &GlyphData, drawn: &'a LayerSet) -> Self {
        Self { stored, stored_anchors: AnchorCache::new(data), anchors: AnchorCache::new(data), drawn, moved: drawn.clone(), changed: HashSet::new() }
    }

    /// Says that something else changed `layer` of the glyph at `glyph`, so that composites on it follow.
    pub fn note(&mut self, glyph: usize, layer: &str) {
        self.moved.entry(glyph).or_default().insert(layer.to_string());
        self.changed.insert(glyph);
    }

    pub fn changed(self) -> HashSet<usize> {
        self.changed
    }

    /// Places the composites on the glyphs `names` of `font`, and those on them, each after what it is made of. What cannot be
    /// placed stays as it is.
    pub fn place(&mut self, font: &mut Font, names: &[String]) {
        if alignment_off(font) {
            return;
        }
        for i in affected_order(font, names) {
            let Some(glyph) = font.glyphs.as_arcs().get(i).cloned() else { continue };
            let mut placed: Vec<(usize, Layer)> = Vec::new();
            for (k, layer) in glyph.layers.iter().enumerate() {
                let composite = layer.shapes.iter().any(|s| matches!(s, Shape::Component(_)));
                if !composite || layer.is_backup_layer() || is_inactive(layer) || holds(self.drawn, i, &layer.id) {
                    continue;
                }
                if !reads_a_layer(font, layer, |base, _, l| holds(&self.moved, base, &l.id)) {
                    continue;
                }
                // What a locked glyph passes on of its base changes all the same.
                self.moved.entry(i).or_default().insert(layer.id.clone());
                if !glyph.info.locked
                    && !layer.is_held()
                    && let Some(new) = self.placed(font, i, &glyph, layer)
                {
                    placed.push((k, new));
                }
            }
            if placed.is_empty() {
                continue;
            }
            self.changed.insert(i);
            if let Some(mut glyph) = font.glyphs.get_mut_at(i) {
                for (k, new) in placed {
                    if let Some(slot) = glyph.layers.get_mut(k) {
                        *slot = new;
                    }
                }
            }
        }
    }

    /// `layer` of `glyph`, which stands at `at`, as alignment places it in `font`; `None` where it stays.
    fn placed(&mut self, font: &Font, at: usize, glyph: &Glyph, layer: &Layer) -> Option<Layer> {
        let stored = self.stored.glyphs.as_arcs().get(at).and_then(|g| Some((g, g.layers.iter().find(|l| l.id == layer.id)?)));
        let before = stored.and_then(|(g, l)| align_layer_cached(self.stored, g, l, &mut self.stored_anchors).ok());
        // Alignment moves it by the kerning alone.
        let unkerned = matches!(before, Some(Some(_)))
            && stored.is_some_and(|(g, l)| matches!(align_layer_unkerned(self.stored, g, l, &mut self.stored_anchors), Ok(None)));
        let align = if unkerned { align_layer_unkerned } else { align_layer_cached };
        let new = align(font, glyph, layer, &mut self.anchors).ok().flatten()?;
        let same_as_before = !unkerned && stored.is_some_and(|(_, l)| l == layer) && matches!(&before, Some(Some(old)) if *old == new);
        (!same_as_before).then_some(new)
    }
}
