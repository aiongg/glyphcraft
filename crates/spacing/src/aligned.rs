//! Metrics of layers under automatic alignment (M6.15).
//!
//! Rows: `metricsKey.autoAlignedDisplay`, `metricsKey.autoAlignedOffset`,
//! `components.autoAlignMetricsOffsetKeys`, `components.autoAlignMetricsFromBase`.
//!
//! A layer that holds only components, the first of them set in the row of automatic alignment, takes
//! its width and its left and right sidebearings from the components in that row. The alignment lives in
//! `glyphcraft_components` (`align`, `metrics`), which says when a layer's width is derived: the categories
//! and the anchors of the components have a say in it.
//!
//! On such a layer the left, right and width keys do not set the metric:
//! - a left or right offset key (`=+18`, `=-12`) is applied by alignment itself, so it is in
//!   sync by construction;
//! - every other key in those three fields is ignored: [`crate::evaluate`] gives no value for it,
//!   the out-of-sync scan does not list it, and Update Metrics leaves the metric alone.
//!
//! The top and bottom sidebearings are not derived; their keys work as on any layer.
//!
//! Where the alignment of the first component is on but leaves it in its place, as a period, the metrics are the
//! designer's and keys apply, except an offset key: there is no derived value to add to, so it gives none. On a
//! layer whose first component has its alignment off `=+18` is the number 18.

use glyphcraft_components::align;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, Layer};

use crate::Field;
use crate::keys::{Body, Key};

/// The font-wide Disable Automatic Alignment option is on.
pub fn alignment_off(font: &Font) -> bool {
    font.info.settings.disables_automatic_alignment == Some(true)
}

/// Whether the width and the left and right sidebearings of `glyph`'s layer `layer` come from automatic
/// alignment: the font option is off, the layer holds no path (nor a drawn shape kept raw), and its first
/// component stands in the row ([`align::derives_width`]). `data` is the document's glyph data.
pub fn derives_metrics(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> bool {
    align::derives_width(font, data, glyph, layer)
}

/// [`derives_metrics`] by the built-in glyph data where the caller has none of a document.
pub fn derives_metrics_with(font: &Font, data: Option<&GlyphData>, glyph: &Glyph, layer: &Layer) -> bool {
    align::derives_width_with(font, data, glyph, layer)
}

/// The fields automatic alignment derives: left, right and width.
pub fn is_derived_field(field: Field) -> bool {
    matches!(field, Field::Left | Field::Right | Field::Width)
}

/// Whether `field` of `glyph`'s layer `layer` is set by automatic alignment rather than by a key or a number.
pub fn derived_field(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer, field: Field) -> bool {
    is_derived_field(field) && derives_metrics(font, data, glyph, layer)
}

/// Whether `key` is an offset that alignment applies in `field`: `=+N` or `=-N` (layer-local or
/// glyph-wide) in the left or right field, without `@`.
pub fn is_offset(key: &Key, field: Field) -> bool {
    matches!(key.body, Body::Signed(_)) && key.at.is_none() && matches!(field, Field::Left | Field::Right)
}

/// The amount of an offset key; `None` for any other key.
pub fn offset_amount(key: &Key, field: Field) -> Option<f64> {
    match key.body {
        Body::Signed(v) if is_offset(key, field) => Some(v),
        _ => None,
    }
}
