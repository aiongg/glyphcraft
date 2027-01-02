//! GlyphCraft font source model (L1): pure data, no I/O, no UI.
//!
//! One [`Font`] holds font-wide information, metric definitions, its [`Master`]s and its
//! [`Glyph`]s. A glyph has a master layer per master and may have other layers; a layer holds
//! [`Shape`]s (paths and components), anchors and its advance width. The parts of a font are
//! shared with [`std::sync::Arc`], so a snapshot for undo costs a few pointers and an edit copies
//! only what it changes (see `glyphcraft-engine`).
//!
//! Every struct that maps to an object in a source file keeps what the model has no field for in
//! its [`Extra`], tagged by format family, so that keys we do not understand yet survive a load and
//! a save. `docs/spec/30-source-formats.md` § Recommended model is the outline the model grows
//! into; `docs/plans/M1.md` says in which order.
#![forbid(unsafe_code)]

mod address;
pub mod aligned_row;
pub mod alternates;
pub mod attach;
pub mod axes;
mod axis_list;
pub mod backgrounds;
mod by_master;
pub mod cid;
pub mod corner;
mod corner_fit;
mod corner_join;
pub mod curve_type;
mod designspace_names;
pub mod drawing;
pub mod drawn;
mod extra;
pub mod fc_keys;
pub mod feature_text;
mod features;
mod fitted_marks;
mod font;
mod glyph;
mod glyph_info;
mod glyph_props;
pub mod guide_data;
pub mod guide_follow;
pub mod hint_groups;
pub mod hint_place;
pub mod hoi;
pub mod ids;
mod info;
pub mod kept_outline;
mod kerning;
mod layer_info;
pub mod link;
pub mod mark_widths;
pub mod master_lists;
pub mod nib;
pub mod node_width;
mod noun;
mod order;
pub mod page_work;
pub mod paint;
pub mod pair_kerning;
pub mod param_names;
pub mod param_tables;
pub mod particles;
mod per_axis;
pub mod pinned;
mod props_cache;
pub mod ranges;
mod rare;
mod rename;
mod resolve;
pub mod review;
mod scan;
mod shape_info;
pub mod shown_metrics;
pub mod signature;
pub mod smart;
pub mod smart_stuff;
pub mod sources;
pub mod strike;
pub mod stroke_scale;
pub mod style_link;
pub mod super_smooth;
pub mod super_smooth_entry;
pub mod ufo_classes;
pub mod ufo_instance;
pub mod ufo_kept;
mod variation;
pub mod width_points;
pub mod windows_language;
pub mod zones;

pub use address::{LayerParts, LayerPartsMut, LayerSide};
pub use axis_list::{Axes, AxesMut, Defs, DefsMut};
pub use designspace_names::{RaisedRules, rename_in_designspace};
pub use extra::{Extra, ExtraEntry, Family};
pub use features::{Features, Group, Snippet};
pub use font::{
    AlignmentZone, Axis, AxisLabel, AxisRange, EXPORT_AS_STATIC, FileStore, Font, FontInfo, GlyphMut, GlyphTable, Guide, INCLUDE_IN_VARIABLE,
    Instance, LangName, LayoutTables, LocationLabel, MAX_LOCATION_LABELS, Master, MetricDef, MetricValue, NameParts, NumberDef, OpenedLayout,
    Settings, Source, SourceFormat, StemDef, StyleClass, StyleMapStated, metric, read_glyphs,
};
pub use glyph::{Anchor, Component, Glyph, HELD_KEY, Layer, Node, NodeKind, Path, RawShape, Shape, Transform};
pub use glyph_info::{ColorLabel, GlyphInfo, GlyphInfoBox, MetricsKeys, PartProperty};
pub use glyph_props::{GlyphProps, Prop, PropSource, data_props, glyph_props};
pub use glyphcraft_glyphdata as glyphdata;
pub use glyphcraft_plist as plist;
pub use hoi::{DEFAULT_HOI_TIME, Hoi, HoiAxis, HoiCenter, HoiCurve, HoiDirection, HoiTiming};
pub use ids::{AxisId, Before, Ids, Kept, MetricId, NodeId, NumberId, ShapeId, StemId, StyleId, guides_before, hints_before, master_guides_before};
pub use info::{
    AS_WRITTEN, DEFAULT_LANGUAGE, HINT_LISTS, LANGUAGES, Localized, Param, Params, Properties, Property, PropertyValue, UserData, hint_list,
    language_id, param_flag,
};
pub use kerning::{
    KernContext, KernFirst, KernGroups, KernPattern, KernTable, KernWrite, Kerning, MAX_CONTEXT_LETTERS, MAX_KERN_CONTEXTS, MasterKerning,
    glyphs_side, side_group, ufo_side,
};
pub use layer_info::{Annotation, AxisRule, Background, Hint, Image, LayerAttrs, LayerInfo, LayerInfoBox, PaletteEntry, SmartPole};
pub use noun::noun;
pub use order::{
    GLYPH_ORDER_PARAM, Placement, glyph_order, glyph_order_names, glyph_order_sections, insert_by_sort_key, insertion_index, is_section_header,
    keeps_alternates, place_by_sort_key, sort_key,
};
pub use page_work::{At, ChangeKind, Chosen, LetterChange, LineWork, OutlineNumbers, OutlineWork, OwnOutline, PageWork, Pieces, Writing, share};
pub use paint::{Color, ColorStop, Extend, Gradient, GradientKind, MAX_GRADIENT_STOPS, Shadow, add_range_stops, drop_range_stops};
pub use per_axis::{Keyed, Missing, PerAxis};
pub use props_cache::PropsCache;
pub use rare::{Rare, RareDefault};
pub use rename::{FILTERS_KEY, GlyphReference, RenameReport, Renamed, rename_glyphs, shown_name, with_renamed_references};
pub use resolve::{
    DONT_USE_PRODUCTION_NAMES, Metrics, ORIGIN_ANCHOR, OWN_LAYER, Resolved, ResolvedAxis, ResolvedComponent, ResolvedGlyph, StyleLinking, Target,
    blue_values, is_ufo_family, location_class, replaces_as_written, stated_class, strip_instance_info, user_class,
};
pub use review::Review;
pub use scan::{Adjustment, AdjustmentKind, MAX_ADJUSTMENTS, MAX_SCANS, MOST_TILT, Mask, PageOf, ScanPage, Traced, plain_path, written_once};
pub use shape_info::{
    Alignment, AnchorInfo, AnchorInfoBox, ComponentInfo, ComponentInfoBox, Dimension, NodeInfo, NodeInfoBox, Orientation, PathInfo, PathInfoBox,
    ShapeAttrs, SmartValue,
};
pub use strike::{BitmapReference, BitmapStrike, StrikeGlyph, StrikeProperty, StrikeValue};
pub use variation::{
    MAX_VARIATION_SEQUENCES, VARIATION_SEQUENCES_KEY, VariationSequence, effective_variation_sequences, is_variation_selector,
    variation_sequences_from_value, variation_sequences_to_value,
};

/// Smallest and largest units-per-em the OpenType `head` table allows.
pub const UPM_RANGE: std::ops::RangeInclusive<u16> = 16..=16384;
/// Most glyphs a font may hold while it is edited and in its source files: every ideograph of Unicode, with as many alternates.
pub const MAX_GLYPHS: usize = 1 << 18;
/// Most glyphs a compiled font holds, `.notdef` included: its tables have 16-bit glyph ids.
pub const MAX_COMPILED_GLYPHS: usize = 65_535;
/// How deep components may nest before a glyph counts as cyclic.
pub const MAX_COMPONENT_DEPTH: usize = 32;
/// Largest coordinate or advance, in font units, the model accepts. Far beyond any real font
/// (OpenType stores 16-bit coordinates); it exists so curve work on hostile input stays bounded.
pub const MAX_COORDINATE: f64 = 1_000_000.0;
/// Most path elements one resolved outline may have. Components can multiply an outline
/// exponentially (a glyph made of two copies of a glyph made of two copies…); this bounds the work.
/// As many shapes are looked at, nested ones included, so components that draw nothing are bounded too.
pub const MAX_OUTLINE_ELEMENTS: usize = 500_000;
/// Longest family, master or glyph name, in bytes.
pub const MAX_NAME_LEN: usize = 255;
/// Most code points one glyph may be mapped from.
pub const MAX_UNICODES: usize = 1024;
/// Most tags one glyph may have.
pub const MAX_GLYPH_TAGS: usize = 256;
/// Most properties one smart glyph may have.
pub const MAX_PART_PROPERTIES: usize = 64;
/// Most guides one layer (or its background) may have.
pub const MAX_LAYER_GUIDES: usize = 4096;
/// Most hints one layer (or its background) may have.
pub const MAX_LAYER_HINTS: usize = 4096;
/// Most annotations one layer (or its background) may have.
pub const MAX_ANNOTATIONS: usize = 1024;
/// Most axis values one layer's coordinates or axis rules may list.
pub const MAX_AXIS_VALUES: usize = 64;

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ModelError {
    #[error("glyph name is empty")]
    EmptyGlyphName,
    #[error("glyph `{0}` already exists")]
    DuplicateGlyph(String),
    #[error("no glyph named `{0}`")]
    NoSuchGlyph(String),
    #[error("no master `{0}`")]
    NoSuchMaster(String),
    #[error("the font has no master")]
    NoMaster,
    #[error("units per em must be between 16 and 16384, got {0}")]
    BadUnitsPerEm(u32),
    #[error("glyph `{glyph}`: {message}")]
    BadOutline { glyph: String, message: String },
    #[error(
        "the font would hold more than 65,535 glyphs, the most a font can have: leave glyphs out, or divide them over two sources and export two fonts"
    )]
    TooManyGlyphs,
    #[error("glyph `{0}`: components nest too deeply or refer to themselves")]
    ComponentCycle(String),
    #[error("glyph `{0}`: the outline with its components resolved has more than {MAX_OUTLINE_ELEMENTS} segments or components")]
    OutlineTooLarge(String),
    #[error("the {what} name {problem}")]
    BadName { what: &'static str, problem: String },
    #[error("two masters share the id `{0}`")]
    DuplicateMaster(String),
    #[error("master `{0}` has a metric that is not a number or is beyond ±{MAX_COORDINATE}")]
    BadMetric(String),
    #[error("glyph `{glyph}` has two layers with the id `{master}`")]
    DuplicateLayer { glyph: String, master: String },
    #[error("glyph `{glyph}`: {value:#X} is not a Unicode code point")]
    BadUnicode { glyph: String, value: u32 },
    #[error("glyph `{glyph}` is mapped from more than {MAX_UNICODES} code points")]
    TooManyUnicodes { glyph: String },
    #[error("glyph `{glyph}`: {message}")]
    BadGlyphInfo { glyph: String, message: String },
    #[error("{0}")]
    BadScan(String),
    #[error("glyph `{glyph}` layer `{layer}`: {message}")]
    BadLayerInfo { glyph: String, layer: String, message: String },
    #[error("there is no instance number {0}")]
    NoSuchInstance(usize),
    #[error("instance `{0}` describes a variable font, not a static one")]
    NotStatic(String),
    #[error("instance `{0}` lies between masters; it is interpolated before it is resolved")]
    BetweenMasters(String),
    #[error("a value of {0} is not a finite number")]
    NotFinite(String),
    #[error("bitmap strike {strike}: {message}")]
    BadStrike { strike: String, message: String },
}

/// A name is usable when it is not empty, not longer than [`MAX_NAME_LEN`] bytes and has no
/// control characters.
pub(crate) fn check_name(what: &'static str, name: &str) -> Result<(), ModelError> {
    let problem = if name.trim().is_empty() {
        "is empty"
    } else if name.len() > MAX_NAME_LEN {
        "is longer than 255 bytes"
    } else if name.chars().any(char::is_control) {
        "contains a control character"
    } else {
        return Ok(());
    };
    Err(ModelError::BadName { what, problem: problem.to_string() })
}

/// The family or master name a file states, as a font holds it: none for a name [`Font::check`] refuses, such as one of
/// blanks alone. A reader keeps what the file says beside it, so that saving leaves it there.
pub fn stated_name(text: &str) -> &str {
    if check_name("", text).is_ok() { text } else { "" }
}

pub(crate) fn in_range(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORDINATE
}

#[cfg(test)]
mod tests;
