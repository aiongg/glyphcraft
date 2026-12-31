//! GlyphCraft components (L2): the reverse component index, anchor propagation, automatic
//! alignment and derived metrics, and composition from the glyph database and recipes.
//! Pure functions over a [`glyphcraft_model::Font`]; no I/O. Plan: `docs/plans/M6.md` § 3 and
//! § 4 (M6.1 to M6.3). Behaviour notes: `docs/spec/09-reusing-shapes.md`.
//!
//! | Module | Package | What it gives |
//! |---|---|---|
//! | [`index`] | M6.1 | glyph → glyphs that use it, dependency order, cycles |
//! | [`propagate`] | M6.1 | the effective anchors of a layer, the Propagate Anchors flag, a cache |
//! | [`align`] | M6.2 | which components are aligned and where they go |
//! | `row_kerning` | ALIGN.4 | the kerning between the letters that stand in a row, and the layers that follow a change of it |
//! | [`metrics`] | M6.2 | derived width and sidebearings, `=+N` / `=-N`, the engine's re-alignment hook |
//! | [`compose`] | M6.3 | the parts of a glyph name, a new composite glyph |
//! | [`build`] | 5.5 | characters and syllables built of components in places: what each source says, which drawing, where |
//! | `han`, `hangul` | 5.5 | what Han characters and Korean syllables consist of |
//! | [`recipe`] | M6.3 | recipe parsing and part roles |
//! | [`default_anchors`] | M6.3 | the anchors Set Anchors adds |
//! | [`own_names`] | BUILD.4 | the names a font gives the places of its marks, which Set Anchors goes by |
//! | [`first_places`] | UI.41 | default anchors for the parts of a letter that is built, and for a part once it is drawn |
//! | [`describe`] | H.comp.1 | what the Info box and the Smart Component controls show for components and attachments |
//! | [`construction`] | M13.17 | construction rules: a rules file read, and the glyphs it builds |
//! | [`undrawn`] | CANVAS.2 | the empty layer that stands in where a master lacks one, the nearest master with a drawing, the width of new layers |
//! | [`placed`] | CANVAS.2 | where a copy of a glyph stands in a layer, and whether its original opens in place |
//! | [`auto_layer`], [`expressions`] | M13.16 | automatic layers, anchor expressions, the engine hook [`expressions::follow_changes`] |
//!
//! Who calls what: the engine runs [`expressions::follow_changes`] (which ends in [`metrics::realign`]) after every font-changing command, inside
//! the same undo step. Commands use [`align`], [`compose`], [`recipe`] and [`default_anchors`].
//! The compiler reads [`propagate::effective_anchors_for_master`] and hands the result to the
//! mark writer in `glyphcraft-features` as plain data.
//!
//! Limits are named in [`error`]; every function returns [`ComponentsError`] instead of
//! panicking.
#![forbid(unsafe_code)]

pub mod align;
pub mod auto_layer;
pub mod build;
pub mod compose;
pub mod construction;
pub mod default_anchors;
pub mod describe;
pub mod dotted;
pub mod error;
pub mod expressions;
mod figures;
pub mod first_places;
pub mod followers;
pub mod forms;
mod han;
mod hangul;
pub mod index;
pub mod marks;
pub mod metrics;
pub mod own_names;
pub mod placed;
pub mod propagate;
pub mod recipe;
mod row_kerning;
pub mod same_box;
pub mod undrawn;

pub use align::{PIXEL_GLYPH, ROUND_PIXEL_GLYPH, is_painted_pixel, is_pixel_glyph};
pub use error::{
    ComponentsError, MAX_ALIGN_WORK, MAX_ANCHOR_NAME_LEN, MAX_COMPONENT_DEPTH, MAX_COMPOSE_GLYPHS, MAX_LAYER_ANCHORS, MAX_LAYER_COMPONENTS,
    MAX_RECIPE_BYTES, MAX_RECIPE_PARTS,
};
pub use index::{AttachmentIndex, AttachmentUser, ComponentIndex};
pub use propagate::{AnchorCache, AnchorSource, EffectiveAnchor};

#[cfg(test)]
mod align_tests;
#[cfg(test)]
mod auto_layer_tests;
#[cfg(test)]
mod brace_tests;
#[cfg(test)]
mod build_tests;
#[cfg(test)]
mod category_tests;
#[cfg(test)]
mod compose_tests;
#[cfg(test)]
mod construction_tests;
#[cfg(test)]
mod first_places_tests;
#[cfg(test)]
mod index_tests;
#[cfg(test)]
mod metrics_tests;
#[cfg(test)]
mod own_names_tests;
#[cfg(test)]
mod placed_tests;
#[cfg(test)]
mod propagate_tests;
#[cfg(test)]
mod recipe_tests;
#[cfg(test)]
mod row_kerning_tests;

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Font, GlyphTable};

    use crate::ComponentIndex;

    fn empty_font() -> Font {
        let mut font = Font::new("Empty");
        font.glyphs = GlyphTable::from_glyphs(Vec::new());
        font
    }

    #[test]
    fn the_index_of_an_empty_font_is_empty() {
        let index = ComponentIndex::new(&empty_font());
        assert!(index.is_empty());
        assert!(index.dependency_order().is_empty());
        assert!(index.cycles().is_empty());
    }
}
