//! GlyphCraft interpolation (L2): the designspace (axes, internal and external coordinates,
//! normalization, the origin, virtual masters, variable font settings), the sources each glyph
//! interpolates from, the compatibility check, interpolated layers and static instance fonts, and
//! the ranges and overlay of alternate layers. Pure functions over a [`glyphcraft_model::Font`];
//! no I/O. Plan: `docs/plans/M9.md` § 3 and § 4. Behaviour notes: `docs/spec/10-interpolation.md`;
//! rows in `spec/inventory/10-interpolation.toml`.
//!
//! | Module | Package | What it gives |
//! |---|---|---|
//! | [`designspace`] | M9.2 | axes, masters, virtual masters, the origin, coordinate conversion, settings |
//! | [`mapping`] | M9.2 | axis mapping edits and checks, converting a value between spaces |
//! | [`regions`] | P12.compile.3 | discrete axes' sub-spaces, variable fonts' axis subsets |
//! | [`params`] | M9.2 | reading and writing Axis Location, Axis Mappings, Virtual Master, Disable Masters |
//! | [`sources`] | M9.3 | a glyph's master, intermediate and alternate layers with their locations |
//! | [`places`] | UI.20 | the copied layers and new masters that stand where a glyph has a source already |
//! | [`compat`] | M9.3 | the compatibility check and its scope |
//! | [`missing`] | GL-1.585 | the styles a glyph has no picture for, and the nearest master |
//! | [`astray`] | UI.35 | paths that join and run opposite ways, or begin elsewhere and fold in between |
//! | [`repair`] | P12.cli.9 | lines made curves where the other sources of a glyph have curves |
//! | [`compat_view`] | H3.q.2 | the Master Compatibility view as data: placed layers, segment states, joining lines |
//! | [`rules`] | M9.3, M9.4 | alternate range sets, inclusive bounds |
//! | [`instance`] | M9.4 | interpolated layers, static instance fonts, master weights, a model cache |
//! | [`kern_groups`] | P12.tests.3 | the kerning groups of a UFO master that differ from the glyphs' |
//! | [`hoi`] | M9.29 | higher-order interpolation curves: positions, timing, the handles of a Point curve |
//! | [`overlay`] | M9.8 | non-overlapping feature-variation records from alternate boxes |
//! | [`labels`] | M9.16 | the brace and bracket labels of special layers |
//! | [`reach`] | R21.7 | the ends of the axes at the last masters, and the styles beyond them |
//!
//! Who calls what: the engine keeps one [`Designspace`] and one compatibility table per font
//! revision (`glyphcraft_engine::interp_cache`); commands use every module; the compiler reads
//! [`instance::instance_font`] for static instances and [`designspace`], [`sources`] and
//! [`overlay`] for variable fonts (`glyphcraft_compile::var`). The variation model itself is
//! `glyphcraft_geom::variation`.
//!
//! Limits are named in [`error`]; every function returns [`InterpError`] instead of panicking.
#![forbid(unsafe_code)]

pub mod astray;
pub mod compat;
pub mod compat_view;
pub mod designspace;
pub mod doc_rules;
pub mod error;
pub mod hoi;
pub mod instance;
pub mod kern_groups;
pub mod labels;
pub mod left_out;
pub mod mapping;
pub mod marks;
pub mod missing;
pub mod overlay;
pub mod params;
pub mod places;
pub mod problems;
pub mod reach;
pub mod regions;
pub mod repair;
pub mod rules;
pub mod sources;
mod stroke;

pub use compat::{AngleWarning, Compat, MasterPairs, Mismatch, MismatchKind};
pub use designspace::{
    AxisFault, AxisFaultKind, AxisInfo, Designspace, Location, MasterInfo, NormLocation, Placement, Space, UserLocation, VirtualMasterInfo,
    axes_that_turn_back, axis_faults,
};
pub use error::{
    ANGLE_WARNING_DEGREES, InterpError, MAX_AXES, MAX_CACHED_MODELS, MAX_COORDINATE, MAX_GENERATED_INSTANCES, MAX_GLYPHS, MAX_INSTANCES,
    MAX_KERN_PAIRS, MAX_LAYER_NUMBERS, MAX_MAPPING_POINTS, MAX_OVERLAY_RECORDS, MAX_OVERLAY_WORK, MAX_RANGE_SETS, MAX_SOURCES, MAX_VIRTUAL_MASTERS,
};
pub use instance::{InterpOptions, ModelCache, ModelKind};
pub use overlay::{AxisSpan, OverlayRecord, OverlayRule, RegionBox};
pub use rules::RangeSet;
pub use sources::{AlternateSet, GlyphSources, Source};

#[cfg(test)]
mod tests {
    use glyphcraft_model::{Font, Instance};

    use crate::designspace::variable_settings;

    #[test]
    fn variable_settings_are_the_instances_of_kind_variable() {
        let mut font = Font::new("Settings");
        let setting = Instance { kind: Some("variable".to_string()), ..Instance::default() };
        font.instances = std::sync::Arc::new(vec![Instance::default(), setting]);
        assert_eq!(variable_settings(&font), vec![1]);
    }
}
