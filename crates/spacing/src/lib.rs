//! GlyphCraft spacing (L2): metrics keys, sidebearings, the out-of-sync scan, linked metrics and
//! kerning.
//! Pure functions over a [`glyphcraft_model::Font`]; no I/O. Behaviour notes:
//! `docs/spec/08-spacing-kerning.md` § 2.
//!
//! # Metrics keys ([`keys`])
//! A key is the text a sidebearing or width field holds instead of a number. [`parse_field`]
//! reads what a user typed (a plain number, a bare glyph name, `=…` or `==…`); [`parse_stored`]
//! reads a key as the model stores it (on the glyph for glyph-level keys, on the layer, without
//! `==`, for local ones). [`Key::display`] gives the field's text, [`Key::stored`] the stored
//! text. A glyph name inside a key is the longest leading part that names a glyph of the font,
//! so `=ka-deva/1.4` reads `ka-deva` even when `ka` exists.
//!
//! # Sidebearings ([`measure`])
//! [`metric`] measures LSB, RSB, TSB and BSB from the bounds of a layer's outline with its
//! components resolved, and gives the width, the vertical width and the vertical origin (the
//! stored values, else the master's ascender to descender and 0); [`sidebearings_at_height`] measures from the first
//! and last crossing of a horizontal line (the metrics beam). [`measure::measured_outline`] is
//! the outline they are measured on, slanted back in an italic master. An empty layer has no
//! sidebearings.
//!
//! # Side profiles ([`profile`])
//! The leftmost and rightmost ink of an outline sampled over a band, clipped to a depth, and the
//! white area, mean white and optical gap taken from them: the measures of auto-spacing and
//! auto-kerning. The module's own doc comment lists its API.
//!
//! # Shape classes ([`space_model`])
//! The sidebearing of a side from the control side it resembles most: the model behind the
//! optical method of auto-spacing.
//!
//! # Evaluation ([`eval`])
//! [`effective_key`] is the key that applies to one field of one layer (the layer's own key wins
//! over the glyph's). [`evaluate`] gives the value of that key, [`evaluate_key`] of any parsed
//! key in the same context. A key reads the referenced glyph's *current* metric; keys are not
//! live, so a chain settles when Update Metrics runs in [`update_order`]. The referenced layer is
//! the referenced glyph's layer with the same id, else its master layer of the same master
//! ([`referenced_layer`]). On an intermediate (brace) layer the `_with` variants
//! ([`evaluate_with`], [`scan_with`], [`SyncCache::update_with`], [`update_order_with`]) read the
//! referenced glyph at the layer's location instead: its layer there, else the glyph interpolated
//! there by a [`LayerAt`] the caller provides ([`reference`]).
//! Results round halves up. Errors ([`EvalError`]): a missing glyph (the key is unlinked),
//! division by zero, a chain that returns to its start or runs deeper than [`MAX_CHAIN`] steps,
//! and a result outside [`WIDTH_RANGE`] or [`SIDEBEARING_RANGE`].
//!
//! # Out of sync ([`sync`])
//! [`scan`] lists every key whose value differs from the layer's metric, every unlinked key and
//! every key that cannot be evaluated. [`SyncCache`] keeps that result across edits and
//! recomputes only the glyphs whose `Arc` changed and the glyphs whose keys read them (a reverse
//! index). [`update_order`] puts the metrics Update Metrics will set in dependency order.
//!
//! # Automatic alignment ([`aligned`])
//! A layer of components under automatic alignment takes its width and its left and right
//! sidebearings from its base components ([`derives_metrics`]). Keys in those fields do not apply
//! there, except the offsets `=+N` and `=-N` on a sidebearing, which alignment adds itself:
//! [`evaluate`] gives no value for them, the scan skips them and Update Metrics leaves them.
//!
//! # Linked metrics ([`link`])
//! [`metrics_source`] is the master whose widths and kerning a master shows, following the
//! *Link Metrics With First Master* and *Link Metrics With Master* parameters.
//!
//! # Kerning ([`kerning`])
//! Command sides and stored sides, the pair that applies to two glyphs with the step that
//! supplied it ([`kerning::KernIndex`]), lock states derived from the pairs, and kerning groups.
//! The module's own doc comment lists its API.
//!
//! # Kerning text ([`kerning_text`])
//! Our tab-separated format for one master's pairs, groups and metrics: [`kerning_text::write`]
//! and [`kerning_text::read`], with limits on hostile input; [`kerning_text::from_master`] takes
//! a master's pairs of one direction and their groups, [`kerning_text::from_master_all`] those of
//! every direction. The module doc describes the lines.
//!
//! The public API:
//! ```text
//! parse_field(text: &str, field: Field, exists: impl Fn(&str) -> bool) -> Result<Entry, KeyError>
//! parse_stored(text: &str, scope: Scope, field: Field, exists: impl Fn(&str) -> bool) -> Result<Key, KeyError>
//! Key::display(&self) -> String;  Key::stored(&self) -> String;  Key::glyph(&self) -> Option<&str>
//! metric(font: &Font, layer: &Layer, field: Field) -> Result<Option<f64>, EvalError>
//! sidebearings_at_height(font: &Font, layer: &Layer, y: f64) -> Result<Option<(f64, f64)>, EvalError>
//! measure::measured_outline(font: &Font, layer: &Layer) -> Result<BezPath, EvalError>
//! glyph_metric / glyph_sidebearings_at_height / measure::glyph_measured_outline: the same, given the layer's glyph too
//! outline_sidebearings(font: &Font, glyph: &Glyph, layer: &Layer, path: &BezPath) -> Result<Option<(f64, f64)>, EvalError>
//! measure::crossings(path: &BezPath, y: f64) -> Option<(f64, f64)>;  measure::slant_at(font: &Font, glyph: &Glyph, layer: &Layer, y: f64) -> f64
//! optical::white(profile: &SideProfile, line: f64, slope: f64) -> Option<Vec<f64>>;  optical::gap(right: &[f64], left: &[f64], rows: Range<usize>, least: f64, most: f64) -> Option<f64>
//! profile::profiles(outline: &BezPath, band: Band, step: f64) -> Result<(SideProfile, SideProfile), ProfileError>
//! effective_key<'a>(glyph: &'a Glyph, layer: &'a Layer, field: Field) -> Option<(Scope, &'a str)>
//! centres_in_width(font: &Font, glyph: &Glyph, layer: &Layer, field: Field) -> bool;  key_centres_in_width(glyph, layer, field, key: &Key) -> bool
//! evaluate(font: &Font, data: &GlyphData, glyph: &str, layer: &str, field: Field) -> Result<Option<f64>, EvalError>
//! evaluate_key(font: &Font, data: &GlyphData, glyph: &str, layer: &str, field: Field, key: &Key) -> Result<f64, EvalError>
//! evaluate_with / evaluate_key_with / scan_with / scan_glyph_with / update_order_with: the same, with interp: Option<&dyn LayerAt>
//! SyncCache::update_with(&mut self, font: &Arc<Font>, data: &GlyphData, interp: Option<&dyn LayerAt>)
//! reference<'a>(font: &Font, glyph: &'a Glyph, from: &Layer, interpolating: bool) -> Option<Referenced<'a>>
//! layer_location(font: &Font, layer: &Layer) -> Option<Vec<f64>>
//! scan(font: &Font, data: &GlyphData) -> Vec<Finding>;  scan_glyph(font: &Font, data: &GlyphData, glyph: &Glyph) -> Vec<Finding>
//! SyncCache::update(&mut self, font: &Arc<Font>, data: &GlyphData);  SyncCache::glyph(&self, name: &str) -> &[Finding]
//! SyncCache::all<'a>(&'a self, font: &'a Font) -> impl Iterator<Item = &'a Finding>
//! update_order(font: &Font, data: &GlyphData, slots: &[Slot]) -> Vec<Slot>
//! update_batches_with(font: &Font, data: &GlyphData, slots: &[Slot], interp: Option<&dyn LayerAt>) -> Vec<Vec<Slot>>
//! in_sync_with(font, data, interp, glyph: &Glyph, layer: &Layer, field: Field) -> Option<bool>
//! set::step(font, data, interp, slot: &Slot) -> Result<Option<Step>, String>;  Step::take(&self, font: &mut Font, slot: &Slot) -> Result<(), String>
//! followers::followed(stored: &Font, from: &Font, filled: Font, readers: &Readers, data, interp) -> Option<Font>
//! metrics_source<'a>(font: &'a Font, master: &str) -> Option<&'a Master>
//! derives_metrics(font: &Font, data: &GlyphData, glyph: &Glyph, layer: &Layer) -> bool;  derived_field(font, data, glyph, layer, field) -> bool
//! is_offset(key: &Key, field: Field) -> bool
//! kerning_text::read(text: &str) -> Result<KerningText, ReadError>
//! kerning_text::write(doc: &KerningText) -> Result<String, WriteError>
//! kerning_text::from_master(font: &Font, Direction, master: &str) -> KerningText
//! kerning_text::from_master_all(font: &Font, master: &str) -> KerningText
//! ```
#![forbid(unsafe_code)]

pub mod afm;
pub mod aligned;
pub mod eval;
pub mod fea_kern;
pub mod followers;
pub mod kerning;
pub mod kerning_text;
pub mod keys;
pub mod measure;
pub mod monospace;
pub mod optical;
pub mod pfm;
pub mod profile;
pub mod set;
pub mod space_model;
pub mod sync;

#[cfg(test)]
mod tests;

pub use aligned::{derived_field, derives_metrics, derives_metrics_with, is_offset};
pub use eval::{
    EXTRA_SYNC_THRESHOLD, EvalError, MAX_EXTRA_SYNC_THRESHOLD, SYNC_TOLERANCE, SYNC_TOLERANCE_WIDTH_AND_SIDE, centres_in_width, effective_key,
    evaluate, evaluate_key, evaluate_key_with, evaluate_with, key_centres_in_width,
};
pub use glyphcraft_model::link::{self, LINK_WITH_FIRST_MASTER, LINK_WITH_MASTER, metrics_source};
pub use keys::{Body, Entry, Key, KeyError, KeyErrorKind, Op, Operation, Scope, parse_field, parse_stored};
pub use measure::{glyph_metric, glyph_metrics, glyph_sidebearings_at_height, metric, outline_sidebearings, sidebearings_at_height};
pub use sync::{
    Finding, Problem, Slot, SyncCache, in_sync_with, scan, scan_glyph, scan_glyph_with, scan_with, update_batches_with, update_order,
    update_order_with,
};

use glyphcraft_model::{Font, Glyph, Layer, MetricsKeys};

/// Longest metrics key, in bytes.
pub const MAX_KEY_LEN: usize = 256;
/// Most references one key's chain may follow.
pub const MAX_CHAIN: usize = 32;
/// Largest number a key may hold (an operand, a constant or an `@` height), in absolute value.
pub const MAX_KEY_NUMBER: f64 = 1_000_000.0;
/// The values a width key may give.
pub use glyphcraft_components::undrawn::WIDTH_RANGE;
/// The values a sidebearing key may give.
pub const SIDEBEARING_RANGE: std::ops::RangeInclusive<f64> = -32_768.0..=32_767.0;

/// A metric a key can set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Left,
    Right,
    Width,
    Top,
    Bottom,
    /// The vertical width (the height of the vertical advance box).
    VertWidth,
    /// The vertical origin, measured down from the ascender.
    VertOrigin,
}

impl Field {
    pub const ALL: [Field; 7] = [Field::Left, Field::Right, Field::Width, Field::Top, Field::Bottom, Field::VertWidth, Field::VertOrigin];

    /// The other side: left and right, top and bottom. The widths and the vertical origin are
    /// their own.
    pub fn opposite(self) -> Field {
        match self {
            Field::Left => Field::Right,
            Field::Right => Field::Left,
            Field::Top => Field::Bottom,
            Field::Bottom => Field::Top,
            Field::Width | Field::VertWidth | Field::VertOrigin => self,
        }
    }

    /// The name used in parameters and in [`MetricsKeys::all`]: `left`, `right`, `width`, `top`,
    /// `bottom`, `vertWidth`, `vertOrigin`.
    pub fn name(self) -> &'static str {
        match self {
            Field::Left => "left",
            Field::Right => "right",
            Field::Width => "width",
            Field::Top => "top",
            Field::Bottom => "bottom",
            Field::VertWidth => "vertWidth",
            Field::VertOrigin => "vertOrigin",
        }
    }

    pub fn from_name(name: &str) -> Option<Field> {
        Field::ALL.into_iter().find(|f| f.name() == name)
    }

    /// The width a sidebearing is part of: the width for left and right, the vertical width for top and bottom.
    pub fn width_field(self) -> Option<Field> {
        match self {
            Field::Left | Field::Right => Some(Field::Width),
            Field::Top | Field::Bottom => Some(Field::VertWidth),
            Field::Width | Field::VertWidth | Field::VertOrigin => None,
        }
    }

    /// Left, right, top or bottom: a metric measured from the outline's bounds.
    pub fn is_sidebearing(self) -> bool {
        matches!(self, Field::Left | Field::Right | Field::Top | Field::Bottom)
    }

    /// The values a key may give in this field: [`WIDTH_RANGE`] for the two widths,
    /// [`SIDEBEARING_RANGE`] for the sidebearings and the vertical origin.
    pub fn range(self) -> std::ops::RangeInclusive<f64> {
        match self {
            Field::Width | Field::VertWidth => WIDTH_RANGE,
            Field::Left | Field::Right | Field::Top | Field::Bottom | Field::VertOrigin => SIDEBEARING_RANGE,
        }
    }

    /// The place of this field's key in `keys`.
    pub fn key_mut(self, keys: &mut MetricsKeys) -> &mut Option<String> {
        match self {
            Field::Left => &mut keys.left,
            Field::Right => &mut keys.right,
            Field::Width => &mut keys.width,
            Field::Top => &mut keys.top,
            Field::Bottom => &mut keys.bottom,
            Field::VertWidth => &mut keys.vert_width,
            Field::VertOrigin => &mut keys.vert_origin,
        }
    }

    /// This field's key in a set of keys.
    pub fn key_in(self, keys: &MetricsKeys) -> Option<&str> {
        match self {
            Field::Left => keys.left.as_deref(),
            Field::Right => keys.right.as_deref(),
            Field::Width => keys.width.as_deref(),
            Field::Top => keys.top.as_deref(),
            Field::Bottom => keys.bottom.as_deref(),
            Field::VertWidth => keys.vert_width.as_deref(),
            Field::VertOrigin => keys.vert_origin.as_deref(),
        }
    }
}

/// The layer of `glyph` a key on `from` reads when nothing interpolates: the layer with the same
/// id, else the master layer of `from`'s master.
pub fn referenced_layer<'a>(glyph: &'a Glyph, from: &Layer) -> Option<&'a Layer> {
    glyph.layers.iter().find(|l| l.id == from.id).or_else(|| glyph.layer(&from.master))
}

/// Gives a glyph's layer interpolated at a location, so that a key on an intermediate layer reads
/// the referenced glyph's metric at that place. The engine provides it; this crate does not
/// interpolate.
pub trait LayerAt {
    /// `glyph`'s layer at `location` (design coordinates, one per axis of the font in its order),
    /// interpolated from the glyph's sources; the reason when it cannot be.
    fn layer_at(&self, font: &Font, glyph: &Glyph, location: &[f64]) -> Result<Layer, String>;
}

/// Where an intermediate layer stands: its coordinates, a missing one taken from its master, one
/// per axis of the font. `None` for a master layer and every layer without coordinates.
pub fn layer_location(font: &Font, layer: &Layer) -> Option<Vec<f64>> {
    let coords = &layer.info.attrs.coordinates;
    if layer.is_master_layer() || coords.is_empty() || font.axes.is_empty() {
        return None;
    }
    let master = font.masters.iter().find(|m| m.id == layer.master);
    (0..font.axes.len())
        .map(|i| coords.at_place(&font.axes, i).or_else(|| master.and_then(|m| m.location.in_order(&font.axes).get(i).copied())))
        .collect()
}

/// What a key on one layer reads of a referenced glyph.
#[derive(Clone, Debug, PartialEq)]
pub enum Referenced<'a> {
    /// One of the glyph's layers.
    Layer(&'a Layer),
    /// The glyph interpolated at this location ([`layer_location`]).
    At(Vec<f64>),
}

/// The layer of `glyph` a key on `from` reads: the layer with the same id; on an intermediate
/// layer, when `interpolating`, the glyph's layer at the same location, else the glyph
/// interpolated there; otherwise the master layer of `from`'s master.
pub fn reference<'a>(font: &Font, glyph: &'a Glyph, from: &Layer, interpolating: bool) -> Option<Referenced<'a>> {
    if let Some(l) = glyph.layers.iter().find(|l| l.id == from.id) {
        return Some(Referenced::Layer(l));
    }
    if interpolating && let Some(at) = layer_location(font, from) {
        let same = glyph.layers.iter().find(|l| layer_location(font, l).as_ref() == Some(&at));
        return Some(same.map_or(Referenced::At(at), Referenced::Layer));
    }
    glyph.layer(&from.master).map(Referenced::Layer)
}

/// The master a key's `@master` part names: its name with spaces removed (keys ignore spaces), else
/// its id.
pub fn key_master<'a>(font: &'a Font, name: &str) -> Option<&'a glyphcraft_model::Master> {
    let squeezed = |t: &str| t.split_whitespace().collect::<String>();
    font.masters.iter().find(|m| squeezed(&m.name) == name).or_else(|| font.masters.iter().find(|m| m.id == name))
}

/// Rounds half up (toward positive infinity), as both reference compilers round kerning.
pub fn round_half_up(v: f64) -> f64 {
    (v + 0.5).floor()
}
