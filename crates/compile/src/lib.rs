//! GlyphCraft compiler (L3): source model → OpenType binary.
//!
//! Compiling runs in stages, each a function of its own that reads only what the stages before it
//! produced (`docs/spec/40-compile.md` § 1, `compile.pipelineStages`):
//!
//! | Stage | Where | What it does |
//! |---|---|---|
//! | Source filters | [`source_filters::apply`] | the transformations and the dotted circle a filter list asks for |
//! | Source preparation | [`prepare_source`] | caps, segments, brushes and corners fitted into their paths, then smart and pinned components drawn, as both reference compilers do when they load a source |
//! | Resolve | [`drawing::resolve`] | one master, or an instance at a master (an instance elsewhere first becomes a one-master font, [`sources_at`]), as the compiler reads it: glyphs, contours, components, metrics, names; strokes expanded and masks applied |
//! | Preflight | [`preflight`] | component cycles refused, missing components dropped, non-exported glyphs inlined and removed, code point conflicts refused |
//! | Glyph data | [`fill_glyph_data`] | production names and categories a glyph does not store, from the glyph database; non-spacing marks get no advance |
//! | Export parameters | [`export_params`] | Export, Keep, Remove, Rename and Reencode Glyphs and the Arabic presentation forms change the resolved glyphs; the renames and removals go to the kerning writers |
//! | Glyph order | [`order`] | the export order, `.notdef` first and drawn when the font has none, `space` second with TrueType Keep GlyphOrder, at most 65,535 glyphs |
//! | Component options | [`components_opt`] | decomposition and flattening the options, parameters and filter list ask for |
//! | Layout | [`layout`] (with `kern` and `marks`) | the feature code for the target (automatic entries regenerated, instance parameters, tokens) compiled with the generated kerning and mark attachment: `GSUB`, `GPOS`, `GDEF`; a compile error stops the export |
//! | Outline preparation | [`outline`] | decomposition (mixed glyphs, transforms beyond ±2, everything for CFF), overlap removal, cubic to quadratic, contour direction |
//! | Hinting (M10) | [`cff_hints`], [`tt_hints`], [`points`], [`gasp`] | CFF stem hints, masks and flex; `cvt `, `fpgm`, `prep` and glyph programs against the point map; `gasp` |
//! | Table builders and assembly | `build`, [`cff`], [`names`], [`kern_table`] | `glyf`/`loca` with composites, or `CFF ` (cubic outlines in their drawn direction, decomposed); `hmtx`, `hhea`, `maxp`, `head`, `cmap`, `OS/2`, `name`, `post` with production names, the layout tables, then the font file |
//! | Extras | [`extras`] | `meta` from the meta Table parameter, `VORG` for CFF with vertical metrics; after assembly, the stored tables of an opened compiled font and a stub `DSIG` when the options ask |
//!
//! The output is a **static font** of one master, with TrueType outlines ([`Flavour::TrueType`],
//! as fontc builds it) or CFF outlines ([`Flavour::Cff`], as fontmake builds it: `maxp` 0.5, `post`
//! 3.0, glyph names in the CFF charset, metrics from the charstrings' bounds). It is
//! deterministic: the same font and options give the same bytes. Rounding is half up everywhere
//! (OpenType rounding, `compile.rounding`): point coordinates when the glyph is written,
//! component offsets, advances.
//!
//! Variable fonts are built by [`var::compile_variable`], which runs the same stages for every
//! source and adds the variation tables.
//!
//! Everything handed to the table writer is validated first. `write-fonts` panics or overflows on
//! points more than 32,767 units apart, on more than 65,277 glyph names outside the standard set and
//! on oversized name strings; each has a limit and a test here. Work that grows with what
//! components multiply (decomposition, composite bounds) runs under a budget of
//! [`glyphcraft_model::MAX_OUTLINE_ELEMENTS`] per glyph.
//!
//! What each table must hold at parity, and which reference compilers define it, is specified in
//! `docs/spec/40-compile.md`. The plan for the rest of the
//! pipeline (layout, variations, CFF, hinting) is in `docs/decisions/0002-compile-pipeline.md`.
#![forbid(unsafe_code)]

pub mod arabic_forms;
pub mod automatic;
mod build;
pub mod cff;
pub mod cff_hints;
pub mod cid;
pub mod cmap;
pub mod color;
pub mod components_opt;
pub mod cubic;
pub mod device_tables;
pub mod drawing;
pub mod export_params;
pub mod exported;
pub mod extras;
pub mod followers;
pub mod gasp;
pub mod info;
pub mod information;
mod kern;
mod kern_ext;
pub mod kern_table;
pub mod layout;
pub mod layout_tables;
pub mod left_out;
pub mod live;
mod live_gpos;
pub mod lost_kerning;
mod lost_rules;
pub mod makeotf;
mod marks;
mod marks_located;
pub mod math;
pub mod names;
pub mod not_drawn;
pub mod order;
pub mod outline;
pub mod overlapping;
pub mod parallel;
pub mod plan;
pub mod points;
pub mod preflight;
pub mod preview;
pub use glyphcraft_model::ranges;
pub mod source_filters;
pub mod split;
pub mod thickness;
pub mod tt_hints;
mod ufo_anchors;
mod ufo_flags;
pub mod var;
pub mod without_faults;
pub mod woff_metadata;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, ModelError, Resolved, ResolvedGlyph, Target};
use write_fonts::types::Tag;

use crate::overlapping::OverlappingComponents;

pub use glyphcraft_geom::stop;
pub use marks::{PassedAnchors, token_values};
pub use outline::Flavour;
pub use ufo_anchors::keep_passed_anchors;

/// Largest coordinate, in font units, an outline point may have in a TrueType outline. `glyf`
/// stores each point as a 16-bit difference from the one before, so two points may be at most
/// 32,767 units apart. (`write-fonts` 0.54 overflows past that; found by this crate's tests.)
/// Component offsets are held to the same limit.
pub const MAX_TT_COORDINATE: f64 = 16_383.0;
/// Most points one TrueType glyph may have (`maxp.maxPoints` and contour end indices are 16-bit).
pub const MAX_TT_POINTS: usize = 65_535;
/// Most glyphs a font may have, `.notdef` included (glyph ids are 16-bit).
pub const MAX_FONT_GLYPHS: usize = glyphcraft_model::MAX_COMPILED_GLYPHS;
/// Most components one composite glyph may have (`maxp.maxComponentElements` is 16-bit).
pub const MAX_COMPONENTS: usize = 65_535;
/// Above this many glyphs the `post` table is written without names (format 3): format 2 can
/// index at most 65,277 names outside the standard set.
pub const MAX_POST_NAMES: usize = 65_000;

/// Most path elements and components that decomposition and inlining may create in one compile,
/// over all glyphs together. Components multiply what they reference, so without this a small
/// hostile source could ask for more memory than the machine has (an abort the panic guard cannot
/// catch). Ten million segments is several times what a fully decomposed CJK font needs.
pub const MAX_EXPANDED_ELEMENTS: usize = 10_000_000;

/// What decomposition and inlining may still create ([`MAX_EXPANDED_ELEMENTS`]).
#[derive(Debug)]
pub(crate) struct Expansion {
    left: usize,
}

impl Expansion {
    pub(crate) fn new(limit: usize) -> Self {
        Self { left: limit }
    }

    /// Takes `n` from what is left; an error naming `glyph` when that is not enough.
    pub(crate) fn take(&mut self, n: usize, glyph: &str) -> Result<(), CompileError> {
        self.left = self.left.checked_sub(n).ok_or_else(|| CompileError::Glyph {
            glyph: glyph.to_string(),
            message: format!("its components would take the font past {MAX_EXPANDED_ELEMENTS} decomposed outline segments"),
        })?;
        Ok(())
    }
}

/// The maximum error of the cubic to quadratic conversion, in em (`compile.cu2quTolerance`): 0.001,
/// as fontTools' cu2qu, fontmake and fontc use it.
pub const DEFAULT_CONVERSION_ERROR: f64 = 0.001;

#[derive(Debug, thiserror::Error)]
pub enum CompileError {
    /// The host asked the compile to stop ([`stop`]).
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("glyph `{glyph}`: {message}")]
    Glyph { glyph: String, message: String },
    #[error("U+{codepoint:04X} is mapped to both `{first}` and `{second}`")]
    DuplicateCodepoint { codepoint: u32, first: String, second: String },
    #[error(
        "the font would have {0} glyphs, `.notdef` included; one font file holds at most 65,535: leave some out with the Remove Glyphs parameter, or divide them over two instances"
    )]
    TooManyGlyphs(usize),
    #[error(
        "the font would have {0} glyph names of its own; an OpenType font with PostScript outlines holds at most {max}: set the ROS parameter, which makes a CID-keyed font without glyph names, or export with TrueType outlines",
        max = glyphcraft_cff::MAX_OWN_STRINGS
    )]
    TooManyNames(usize),
    #[error("cannot build the `{table}` table: {message}")]
    Table { table: &'static str, message: String },
    #[error("{0} outlines are not written yet")]
    Unsupported(&'static str),
    /// The feature code has errors, mapped to the entries that hold them; never empty.
    #[error("{}", glyphcraft_features::source_map::summary(.0))]
    Features(Vec<glyphcraft_features::EntryDiagnostic>),
    /// The designspace, the glyph sources or the compatibility check refused the font.
    #[error(transparent)]
    Interp(glyphcraft_interp::InterpError),
    #[error(transparent)]
    Color(#[from] glyphcraft_color::ColorError),
    /// The colour export of this target is refused (an instance between masters with colour
    /// layers, until variable colour lands); the message names the instance.
    #[error("{0}")]
    ColorRefused(String),
    /// Glyphs whose layers are not compatible, so no variable font can be made
    /// (`compatibility.exportBlocked`); the text names them.
    #[error("the layers of these glyphs do not match, so the variable font cannot be made: {0}")]
    Incompatible(String),
    /// Axes that turn back ([`glyphcraft_interp::Designspace::axis_faults`]), so that the variable font would show wrong
    /// drawings; never empty.
    #[error("{}", glyphcraft_interp::designspace::faults_text(.0))]
    AxisTurnsBack(Vec<glyphcraft_interp::AxisFault>),
    /// A stage or table builder whose package has not been written yet.
    #[error("{0} is not available yet")]
    NotYetImplemented(&'static str),
    /// The CID-keyed data or a CMap file cannot be used ([`cid`]); the text says why.
    #[error("{0}")]
    Cid(String),
}

impl From<glyphcraft_interp::InterpError> for CompileError {
    fn from(e: glyphcraft_interp::InterpError) -> Self {
        match e {
            glyphcraft_interp::InterpError::Cancelled => CompileError::Cancelled,
            e => CompileError::Interp(e),
        }
    }
}

/// Options of [`compile`].
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Creation and modification time, in seconds since the Unix epoch. The compiler never reads
    /// the clock; callers that want "now" pass it (the engine does, and honours `SOURCE_DATE_EPOCH`).
    pub timestamp: i64,
    /// The most a quadratic approximation may be from the cubic curve it replaces, in em (the
    /// distance is this times the units per em). `None`, or a value that is not a positive
    /// finite number: the source's TrueType Curve Error, else [`DEFAULT_CONVERSION_ERROR`].
    pub conversion_error: Option<f64>,
    /// Keep contours in the source's direction instead of reversing them for TrueType
    /// (`compile.reverseContourDirection`). A document opened from a TrueType font gets that font's
    /// direction either way ([`Options::keeps_direction`]).
    pub keep_direction: bool,
    /// Style name written to the `name` table. Empty: the resolved master's or instance's name.
    pub style_name: String,
    /// Merge each glyph's overlapping contours into one outline (`compile.removeOverlapsStatic`).
    pub remove_overlap: bool,
    /// How long overlap removal may take for one glyph before the glyph keeps its overlaps, with
    /// a warning. Not used in the browser, where there are no worker threads.
    pub overlap_time_limit: Duration,
    /// The glyph database that gives production names and categories. `None`: the built-in one.
    pub glyph_data: DataRef,
    /// The font has what is built on its left-out and missing drawings in its finished place already ([`followers::of`]): it is
    /// a few glyphs of a font that has. Off: the compile sees to that.
    pub followed: bool,
    /// Decomposition and flattening beyond what the source asks ([`components_opt`]).
    pub components: components_opt::ComponentOptions,
    /// Hinting at export ([`HintingOptions`]).
    pub hinting: HintingOptions,
    /// Where image and SVG files of colour layers are read from ([`color`]). `None`: no files,
    /// so a glyph whose image is needed is left out of its table, with a warning.
    pub assets: AssetsRef,
    /// Also write `CBDT` and `CBLC` from the iColor layers (`color.export.cbdtNotInReference`).
    pub cbdt: bool,
    /// Leave the layout tables out: no feature code, kerning or mark attachment, for fast
    /// outline-only builds (`compile.skipFeatures`).
    pub skip_features: bool,
    /// The folder the feature code's `include` statements read from: the source's folder.
    /// `None`: an include of a file on disk is an error.
    pub feature_dir: Option<std::path::PathBuf>,
    /// Which included files on disk may be read; `None` reads any (see
    /// [`glyphcraft_fea::VirtualFiles`]).
    pub include_check: Option<glyphcraft_fea::IncludeCheck>,
    /// Texts that stand for included files on disk: changed in the open document and not written.
    pub include_texts: glyphcraft_fea::IncludeTexts,
    /// The automatic feature code last written for a preview font, which the next one takes while it still holds
    /// ([`automatic`]). An export writes its own.
    pub automatic: automatic::AutomaticCode,
    /// For a preview font: the code of its master, where the caller has put it together already.
    pub assembled: layout::AssembledCode,
    /// Append `;GlyphCraft <version>` to a generated version string (name ID 5), as the reference
    /// app appends its own name; a versionString parameter is written as it is
    /// (`fontInfo.version.headAndNameId5`). Exports turn it on; the default leaves it off.
    pub version_stamp: bool,
    /// For a static instance compiled from its interpolated font ([`instance_feature_axes`]):
    /// the source's axes and masters and the instance's internal location, which the variable
    /// feature syntax (`(wght:700) 14`, `condition`) reads. The interpolated font has one
    /// master, so it no longer holds them. `None` reads them from the compiled font.
    pub feature_axes: Option<(glyphcraft_features::fea_variable::FeatureAxes, Vec<f64>)>,
    /// For a variable font and its masters: the glyphs made of alternate layers, by their parent
    /// ([`var::featvar::with_bracket_glyphs`]), which the variable compile fills. Empty otherwise.
    pub alternates: glyphcraft_features::Alternates,
    /// Move repeated charstring fragments of a `CFF ` or variable `CFF2` table into subroutines
    /// (`compile.cffSubroutinisation`), as fontmake does by default. `None`: on, unless the
    /// source's Disable Subroutines parameter is set. A table the subroutiniser refuses (one
    /// beyond its limits) is written without subroutines, with a warning.
    pub subroutinize: Option<bool>,
    /// What a project compile adds to the built font (`makeotf::finish`); `None` otherwise.
    pub project: Option<makeotf::Finish>,
    /// How TrueType curves are made (`compile.ttfCurveModes`): converted from cubic (the
    /// default), or written with the source's cubic curves, all or some of them.
    pub curves: outline::CurveMode,
    /// Leave out of TrueType glyphs every on-curve point exactly halfway between two off-curve
    /// points (`compile.dropImpliedOnCurves`; on by default, as fontc writes them). Off: only the
    /// points the conversion and the source's quadratic splines imply are left out. A variable
    /// font always leaves out the points that are implied in every source.
    pub drop_implied_on_curves: bool,
    /// Apply the Keep Glyphs and Remove Glyphs parameters (`compile.subsetOnExport`; on by
    /// default). Off builds every glyph whose export flag is set, as the reference compiler's
    /// `--no-subset` does.
    pub subset: bool,
    /// Add an empty `DSIG` table ([`makeotf::STUB_DSIG`]), for software that looks for one.
    pub stub_dsig: bool,
    /// Copy the tables a compiled font kept when it was opened ([`extras::stored_tables`]) into
    /// the build when the glyph order is still theirs (`roundtrip.binaryPassThroughTables`).
    pub pass_through_tables: bool,
    /// Embed the `CFF ` or `CFF2` table a compiled font had when it was opened, unchanged, in
    /// place of the one built from the model, while the glyph order is still the font's
    /// (makeotf's `-dr`).
    pub keep_outline_table: bool,
    /// Compute `hdmx`, `LTSH` and `VDMX` by running the font's TrueType programs at each size
    /// ([`device_tables`]); `None` writes none of them.
    pub device_tables: Option<device_tables::DeviceTableOptions>,
    /// The CMap files and Macintosh `cmap` ids of a CID-keyed CFF build ([`cid`]).
    pub cid: cid::CidOptions,
    /// Write an empty `GSUB` table when the layout stage gives none, for software that expects
    /// one (`--stub-gsub`). Not with the features skipped.
    pub stub_gsub: bool,
    /// How the charstrings of a static `CFF ` table are written.
    pub cff: CffOptions,
    /// Set `USE_MY_METRICS` on the component that gives a TrueType composite its advance
    /// (`compile.useMyMetrics`); false writes the flag on no component.
    pub use_my_metrics: bool,
    /// The `post` format of TrueType outlines (2 or 3), over the Post Table Type parameter.
    /// `None`: the parameter, else 2.
    pub post_format: Option<u8>,
    /// The font goes into a web container (WOFF or WOFF2), which Remove post names for webfonts
    /// and Webfont Only read ([`export_params::differs_by_container`]).
    pub web_container: bool,
    /// Add a `Debg` table that records, for each lookup of `GSUB` and `GPOS`, where its code is,
    /// its name and a feature that uses it (`compile.debugLookups`), as fontc's
    /// `--emit-lookup-debug-info` and feaLib's `-d` do. Not with the features skipped.
    pub debug_lookups: bool,
    /// Most threads the per-glyph stages run on ([`parallel`]); 1 does everything on the calling
    /// thread. 0 leaves the limit to [`parallel::with`] and [`parallel::set_default`]: every core
    /// when neither gave one. The font is the same whatever the number.
    pub threads: usize,
}

impl Options {
    /// Whether the contours of `font` are written in the direction they are drawn in. In a document
    /// opened from a TrueType font they are drawn the other way round than in that font, so there
    /// [`Self::keep_direction`] changes nothing: reversing them is what keeps the font's direction.
    pub(crate) fn keeps_direction(&self, font: Option<&Font>) -> bool {
        self.keep_direction && !font.is_some_and(|f| f.source.truetype_outlines)
    }

    /// The cubic to quadratic tolerance of `resolved`, in font units ([`Self::conversion_error`]).
    pub(crate) fn conversion_tolerance(&self, resolved: &Resolved) -> f64 {
        let upm = f64::from(resolved.units_per_em);
        match self.conversion_error.filter(|e| e.is_finite() && *e > 0.0) {
            Some(em) => upm * em,
            None => export_params::curve_error(&resolved.params, upm).unwrap_or(upm * DEFAULT_CONVERSION_ERROR),
        }
    }
}

/// Most subroutines one CFF index can hold, the largest [`CffOptions::max_subrs`].
pub const MAX_SUBRS_PER_INDEX: usize = glyphcraft_cff::subr::MAX_SUBRS_PER_INDEX;

/// How the charstrings of a static `CFF ` table are written ([`Options::cff`]);
/// `round_tolerance` applies to a variable font's `CFF2` too. A project compile keeps coordinates
/// to two decimals whatever `round_tolerance` says.
#[derive(Clone, Debug, PartialEq)]
pub struct CffOptions {
    /// Round a coordinate to an integer only when that moves it by at most this much
    /// (`compile.cffRoundTolerance`): 0.5 rounds every coordinate, 0 none. `None`: hundredths of
    /// a unit when the source's grid is finer than a unit (`fontInfo.grid.fractionalCff`), else
    /// 0.5.
    pub round_tolerance: Option<f64>,
    /// Write the specialised operators (`hlineto`, `vhcurveto`…), not only `rlineto` and
    /// `rrcurveto`.
    pub specialise: bool,
    /// Most subroutines in one index when the table is subroutinised.
    pub max_subrs: usize,
    /// Choose `defaultWidthX` and `nominalWidthX` so the widths take the fewest bytes, before the
    /// table is subroutinised.
    pub optimize_widths: bool,
    /// Add one warning per font listing the glyphs that draw an outline but have no stem hints
    /// ([`cff_hints::unhinted_warning`]); `CFF2` tables too.
    pub warn_unhinted: bool,
    /// Glyphs whose contours keep their line back to the start: interpolatable masters name the
    /// glyphs where one master's line has no length and another's does.
    pub keep_closing: HashSet<String>,
}

impl Default for CffOptions {
    fn default() -> Self {
        CffOptions {
            round_tolerance: None,
            specialise: true,
            max_subrs: glyphcraft_cff::subr::DEFAULT_MAX_SUBRS,
            optimize_widths: false,
            warn_unhinted: false,
            keep_closing: HashSet::new(),
        }
    }
}

/// The asset store a compile reads ([`Options::assets`]). Two are equal when they are the same
/// store.
#[derive(Clone, Default)]
pub struct AssetsRef(pub Option<Arc<dyn glyphcraft_color::AssetStore>>);

impl PartialEq for AssetsRef {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl std::fmt::Debug for AssetsRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "AssetsRef(store)" } else { "AssetsRef(none)" })
    }
}

/// What the compiler does about hints (`docs/plans/M10.md` § 3). The source's own settings
/// (Autohint, Export PostScript Hints, Export TrueType Hints…) are read from the font by
/// `glyphcraft_hinting::HintSettings`; these options are the export dialog's and the command's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HintingOptions {
    /// Autohint: PostScript glyphs without manual hints, every TrueType glyph (the export
    /// option; an instance's Autohint parameter overrides it).
    pub autohint: bool,
    /// Write no hints at all, whatever the source holds.
    pub strip: bool,
}

/// The glyph database a compile reads ([`Options::glyph_data`]). Two are equal when they are the
/// same database.
#[derive(Clone, Default)]
pub struct DataRef(pub Option<Arc<GlyphData>>);

impl PartialEq for DataRef {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

impl std::fmt::Debug for DataRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "DataRef(session)" } else { "DataRef(built-in)" })
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            timestamp: 0,
            conversion_error: None,
            keep_direction: false,
            style_name: String::new(),
            remove_overlap: true,
            overlap_time_limit: glyphcraft_pathops::TIME_LIMIT,
            glyph_data: DataRef::default(),
            followed: false,
            components: components_opt::ComponentOptions::default(),
            hinting: HintingOptions::default(),
            assets: AssetsRef::default(),
            cbdt: false,
            skip_features: false,
            feature_dir: None,
            include_check: None,
            include_texts: glyphcraft_fea::IncludeTexts::default(),
            automatic: automatic::AutomaticCode::default(),
            assembled: layout::AssembledCode::default(),
            version_stamp: false,
            feature_axes: None,
            alternates: glyphcraft_features::Alternates::new(),
            subroutinize: None,
            project: None,
            curves: outline::CurveMode::Cu2Qu,
            drop_implied_on_curves: true,
            subset: true,
            stub_dsig: false,
            pass_through_tables: false,
            keep_outline_table: false,
            device_tables: None,
            cid: cid::CidOptions::default(),
            stub_gsub: false,
            cff: CffOptions::default(),
            use_my_metrics: true,
            post_format: None,
            web_container: false,
            debug_lookups: false,
            threads: 0,
        }
    }
}

/// What a compile produced, besides the bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Compiled {
    pub bytes: Vec<u8>,
    /// Final glyph order (`.notdef` first), by source glyph name.
    pub glyph_order: Vec<String>,
    /// Things the user should know that did not stop the compile.
    pub warnings: Vec<String>,
    /// The feature code the layout stage compiled
    /// ([`layout::LayoutTables::assembled_code`]); `None` without code or with the features
    /// skipped.
    pub feature_code: Option<String>,
}

/// Compiles `font` at `target` (a master, or a static instance anywhere) to a static font.
pub fn compile(font: &Font, target: &Target, flavour: Flavour, options: &Options) -> Result<Compiled, CompileError> {
    parallel::with(options.threads, || compile_target(font, target, flavour, options))
}

fn compile_target(font: &Font, target: &Target, flavour: Flavour, options: &Options) -> Result<Compiled, CompileError> {
    font.check()?;
    color::check_instance(font, target)?;
    // A `[]` layer takes the place of its master layer, for the anchors as for the drawing.
    let plain = glyphcraft_model::alternates::in_plain_form(font);
    let font = plain.as_ref().unwrap_or(font);
    let mut notes = Vec::new();
    let filtered = source_filters::apply(font, &mut notes)?;
    let font: &Font = &filtered;
    let (source, prepared) = sources_at(font, target, options, &mut notes)?;
    let resolved = drawing::resolve(&prepared, target)?;
    let options = with_instance_feature_axes(options, font, target);
    let mut compiled = compile_resolved_from(&source, resolved, flavour, &options)?;
    notes.append(&mut compiled.warnings);
    compiled.warnings = notes;
    Ok(compiled)
}

/// `font` as the compile stages read it: corners, caps, segments, brushes, smart and pinned
/// components, and those whose strokes are not scaled with them, drawn into the paths ([`glyphcraft_model::smart_stuff::draw_smart_stuff`]). A corner,
/// cap, segment or brush that cannot be fitted is left out on every master, and a
/// smart component that cannot be drawn stays as it is, with a warning. A corner, cap, segment or
/// brush whose glyph does not exist is left out, with one warning per missing glyph. A font with none
/// is borrowed, not copied. A glyph drawn into others that lacks a master's drawing, or has it left out, gets one from its
/// other masters first ([`not_drawn`]). Callers of [`compile_resolved_from`] run [`source_filters::apply`] first,
/// resolve its result prepared, and pass its result.
pub fn prepare_source<'a>(font: &'a Font, warnings: &mut Vec<String>) -> Cow<'a, Font> {
    let Some(whole) = not_drawn::with_parts_drawn(font) else { return prepare_drawn(font, warnings) };
    let drawn = if let Cow::Owned(drawn) = prepare_drawn(&whole, warnings) { Some(drawn) } else { None };
    Cow::Owned(drawn.unwrap_or(whole))
}

/// Refuses more glyph names than a name-keyed `CFF ` table holds, before anything is drawn.
fn check_name_count(font: &Resolved, glyphs: &[ResolvedGlyph]) -> Result<(), CompileError> {
    if glyphs.len() <= glyphcraft_cff::MAX_OWN_STRINGS {
        return Ok(());
    }
    // The build of the names says what there is to say about them.
    let names: HashSet<String> = names::final_names(font, glyphs, &mut Vec::new()).into_iter().collect();
    let own = names.iter().filter(|n| !glyphcraft_cff::is_standard_string(n)).count();
    if own > glyphcraft_cff::MAX_OWN_STRINGS { Err(CompileError::TooManyNames(own)) } else { Ok(()) }
}

/// [`prepare_source`] of a font whose missing drawings are drawn.
pub(crate) fn prepare_drawn<'a>(font: &'a Font, warnings: &mut Vec<String>) -> Cow<'a, Font> {
    missing_attachment_glyphs(font, warnings);
    let (out, done) = glyphcraft_model::smart_stuff::draw_smart_stuff(font);
    warnings.extend(done.attachments.failed.into_iter().map(|e| format!("a corner, cap, segment component or brush was not fitted: {e}")));
    // One export prepares a source several times.
    for note in done.attachments.notes {
        if !warnings.contains(&note) {
            warnings.push(note);
        }
    }
    warnings.extend(done.smart.kept.into_iter().map(|e| format!("a smart component was written as a plain component: {e}")));
    warnings.extend(done.pinned.kept.into_iter().map(|e| format!("a pinned component was written from its glyph's own layer: {e}")));
    warnings.extend(done.restroked.kept.into_iter().map(|e| format!("a component with strokes was not drawn into its glyph: {e}")));
    out
}

/// Warns once for each corner, cap, segment or brush glyph that hints name and `font` lacks, with the
/// number of glyphs that use it. A glyph `warnings` already names is left out: one export prepares
/// a source several times. Layers that do not export (backups) and backgrounds are not read.
fn missing_attachment_glyphs(font: &Font, warnings: &mut Vec<String>) {
    // (kind, missing glyph) → the glyphs that use it, and the last one counted.
    let mut missing: BTreeMap<(&str, &str), (usize, usize)> = BTreeMap::new();
    for (i, g) in font.glyphs.iter().enumerate() {
        let layers = g.layers.iter().filter(|l| l.is_master_layer() || !l.info.attrs.is_empty());
        for (kind, name) in layers.flat_map(|l| &l.info.hints).filter_map(glyphcraft_model::attach::used_glyph) {
            if font.glyph(name).is_some() {
                continue;
            }
            let (count, last) = missing.entry((kind, name)).or_insert((0, usize::MAX));
            if *last != i {
                (*count, *last) = (count.saturating_add(1), i);
            }
        }
    }
    for ((kind, name), (count, _)) in missing {
        let head = format!("there is no {kind} glyph `{name}`:");
        if !warnings.iter().any(|w| w.starts_with(&head)) {
            let users = if count == 1 { "1 glyph that uses it was".to_string() } else { format!("{count} glyphs that use it were") };
            warnings.push(format!("{head} {users} written without it"));
        }
    }
}

/// `font` as stored and as prepared ([`prepare_source`]) for a compile at `target`: for a static
/// instance between or beyond the masters, or at a master where an alternate layer applies, both
/// are the font [`glyphcraft_interp::instance::instance_font`] makes at the instance, which
/// resolves at `target` like any instance at a master. The prepared font is interpolated after
/// corners and smart components are drawn into every master. A glyph that cannot be interpolated
/// refuses the instance only when the export with `options` needs it ([`left_out`]). At a master, a
/// glyph without a layer for it is interpolated alone ([`not_drawn`]).
pub fn sources_at<'a>(
    font: &'a Font,
    target: &Target,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Result<(Cow<'a, Font>, Cow<'a, Font>), CompileError> {
    sources_with(font, target, options, None, warnings)
}

/// [`sources_at`] for a caller that reads the drawing of the glyph `asked`, exported or not.
pub(crate) fn sources_with<'a>(
    font: &'a Font,
    target: &Target,
    options: &Options,
    asked: Option<&str>,
    warnings: &mut Vec<String>,
) -> Result<(Cow<'a, Font>, Cow<'a, Font>), CompileError> {
    let Some(index) = needs_instance_font(font, target) else {
        return Ok(match not_drawn::with_missing_drawn(font, target, options, warnings)? {
            Some(filled) => {
                let drawn = prepare_source(&filled, warnings).into_owned();
                (Cow::Owned(filled), Cow::Owned(drawn))
            }
            None => (Cow::Borrowed(font), prepare_source(font, warnings)),
        });
    };
    let followed = followers::for_compile(font, options);
    let font = followed.as_ref().unwrap_or(font);
    let prepared = prepare_source(font, warnings);
    let own = match &prepared {
        Cow::Borrowed(_) => None,
        Cow::Owned(p) => Some(p),
    };
    let (source, drawn) = left_out::instance_pair(font, own, index, options, asked, warnings)?;
    not_drawn::warn_static(font, &source, index, options, warnings);
    let drawn = drawn.unwrap_or_else(|| source.clone());
    Ok((Cow::Owned(source), Cow::Owned(drawn)))
}

/// The static instance `target` names when the compile must interpolate it: it lies away from
/// every master, it sets manual weights, InterpolationWeightY or Local Interpolation, it lies
/// at a master where some glyph's alternate layer applies, a designspace rule holds there, a
/// glyph has a source left out of interpolation, the instance has `public.fontInfo` overrides,
/// or it takes its source's OpenType class map.
pub fn needs_instance_font(font: &Font, target: &Target) -> Option<usize> {
    let Target::Instance(index) = *target else { return None };
    let inst = font.instances.get(index).filter(|i| i.kind.is_none())?;
    let place = inst.location.in_order(&font.axes);
    if font.master_at(&place).is_none()
        || glyphcraft_interp::instance::adjusts_interpolation(font, index)
        || glyphcraft_interp::sources::has_inactive(font)
        || glyphcraft_io_ufo::public_info::stated(font, index)
        || glyphcraft_interp::instance::source_categories(font, &place).is_some()
    {
        return Some(index);
    }
    // A designspace rule that holds at the instance swaps glyphs, which the instance font does.
    if glyphcraft_model::is_ufo_family(font.source.format)
        && glyphcraft_interp::doc_rules::document_rules(font)
            .is_some_and(|r| !glyphcraft_interp::doc_rules::swaps_at(&r, &place, |n| font.glyph(n).is_some()).is_empty())
    {
        return Some(index);
    }
    let has_alternates =
        font.glyphs.iter().any(|g| g.layers.iter().any(|l| l.info.attrs.axis_rules.values().any(|r| r.min.is_some() || r.max.is_some())));
    if !has_alternates {
        return None;
    }
    // A master layer with a range whose normal drawing is on a `[]` layer: the instance font holds
    // the drawing that applies.
    if font.glyphs.iter().any(|g| font.masters.iter().any(|m| glyphcraft_model::alternates::partner(g, &m.id).is_some())) {
        return Some(index);
    }
    let designspace = glyphcraft_interp::Designspace::new(font).ok()?;
    let location = designspace.instance_location(font, index).ok()?;
    font.glyphs
        .iter()
        .any(|g| {
            g.layers.iter().any(|l| {
                !l.info.attrs.axis_rules.is_empty()
                    && glyphcraft_interp::RangeSet::from_rules(&designspace, &l.info.attrs.axis_rules.in_order(&font.axes))
                        .is_ok_and(|r| r.axes.iter().any(|a| a.min.is_some() || a.max.is_some()) && r.contains(&location))
            })
        })
        .then_some(index)
}

/// [`Options::feature_axes`] for compiling `target` of `font` from its interpolated instance
/// font ([`needs_instance_font`]); `None` for any other target.
pub fn instance_feature_axes(font: &Font, target: &Target) -> Option<(glyphcraft_features::fea_variable::FeatureAxes, Vec<f64>)> {
    let index = needs_instance_font(font, target)?;
    let inst = font.instances.get(index)?;
    let location = (0..font.axes.len()).map(|i| inst.location.design(&font.axes, i)).collect();
    Some((glyphcraft_features::fea_variable::FeatureAxes::from_font(font), location))
}

/// `options` with [`Options::feature_axes`] set for `target` of `font` when it is compiled from
/// its interpolated instance font.
pub fn with_instance_feature_axes<'a>(options: &'a Options, font: &Font, target: &Target) -> Cow<'a, Options> {
    match instance_feature_axes(font, target) {
        Some(axes) => Cow::Owned(Options { feature_axes: Some(axes), ..options.clone() }),
        None => Cow::Borrowed(options),
    }
}

/// The instance font of the static instance at `index` as an export with `options` reads it
/// ([`sources_at`]), its notes added to `warnings`.
pub fn instance_source(font: &Font, index: usize, options: &Options, warnings: &mut Vec<String>) -> Result<Font, CompileError> {
    let followed = followers::for_compile(font, options);
    left_out::instance_pair(followed.as_ref().unwrap_or(font), None, index, options, None, warnings).map(|(source, _)| source)
}

/// The instance font of the static instance at `index`, its notes added to `warnings`, and the
/// glyphs that could not be interpolated
/// ([`glyphcraft_interp::instance::instance_font_with_stand_ins`]).
pub(crate) fn interpolated_source(
    font: &Font,
    index: usize,
    warnings: &mut Vec<String>,
) -> Result<(Font, Vec<glyphcraft_interp::instance::StandIn>), CompileError> {
    let options = glyphcraft_interp::instance::options_for(font, index)?;
    let differing = tt_hints::tt_count_note(font, index, &options);
    let staged = if differing.is_none() { tt_hints::with_tt_values(font) } else { None };
    warnings.extend(differing);
    let staged = staged.as_ref().unwrap_or(font);
    let (mut out, notes, stand_ins) = glyphcraft_interp::instance::instance_font_with_stand_ins(staged, index, &options)?;
    warnings.extend(notes);
    glyphcraft_io_ufo::public_info::apply(font, index, &mut out, Some(index), warnings);
    color::variable::interpolate_color_layers(font, index, &options, &mut out, warnings)?;
    tt_hints::finish_instance(font, index, &mut out, warnings);
    Ok((out, stand_ins))
}

/// The instance font of the static instance at `index` for a document or a master made from it,
/// interpolated as `options` say, and what the user should be told: it has the TrueType
/// instructions, TTFZones and TTFStems the instance exports with
/// (`hinting.tt.export.instanceValues`), whichever master weighs most in it, and its other hints
/// as they interpolate. The document holds every glyph, those Keep and Remove Glyphs leave out of an
/// export included, so any exporting glyph that cannot be interpolated is refused. `data` is the glyph data of the document,
/// the built-in data when absent.
pub fn hinted_instance_font(
    font: &Font,
    data: Option<&Arc<GlyphData>>,
    index: usize,
    options: &glyphcraft_interp::InterpOptions,
) -> Result<(Font, Vec<String>), glyphcraft_interp::InterpError> {
    hinted_instance(font, data, index, options, glyphcraft_interp::instance::instance_font_with_notes)
}

/// [`hinted_instance_font`] where a glyph that cannot be interpolated has no shapes instead of failing the font; it keeps the
/// width and the anchors of the nearest source. Gives the names of these glyphs too, in glyph order.
pub fn hinted_instance_font_with_gaps(
    font: &Font,
    data: Option<&Arc<GlyphData>>,
    index: usize,
    options: &glyphcraft_interp::InterpOptions,
) -> Result<(Font, Vec<String>, Vec<String>), glyphcraft_interp::InterpError> {
    let mut empty = Vec::new();
    let (out, notes) = hinted_instance(font, data, index, options, |font, index, options| {
        let (mut out, notes, stand_ins) = glyphcraft_interp::instance::instance_font_with_stand_ins(font, index, options)?;
        for stand_in in stand_ins {
            if let Some(mut glyph) = out.glyphs.get_mut(&stand_in.glyph) {
                glyph.layers.iter_mut().for_each(|layer| layer.shapes.clear());
            }
            empty.push(stand_in.glyph);
        }
        Ok((out, notes))
    })?;
    Ok((out, notes, empty))
}

fn hinted_instance(
    font: &Font,
    data: Option<&Arc<GlyphData>>,
    index: usize,
    options: &glyphcraft_interp::InterpOptions,
    interpolate: impl FnOnce(&Font, usize, &glyphcraft_interp::InterpOptions) -> Result<(Font, Vec<String>), glyphcraft_interp::InterpError>,
) -> Result<(Font, Vec<String>), glyphcraft_interp::InterpError> {
    let followed = followers::of(font, data);
    let font = followed.as_ref().unwrap_or(font);
    let differing = tt_hints::tt_count_note(font, index, options);
    let staged = if differing.is_none() { tt_hints::with_tt_values(font) } else { None };
    let mut notes: Vec<String> = differing.into_iter().collect();
    let (mut out, interpolated) = interpolate(staged.as_ref().unwrap_or(font), index, options)?;
    notes.extend(interpolated);
    tt_hints::finish_instance_source(font, index, &mut out, &mut notes);
    Ok((out, notes))
}

/// Compiles the first master of `font` to a static TrueType font.
pub fn compile_ttf(font: &Font, options: &Options) -> Result<Compiled, CompileError> {
    compile(font, &font.default_target()?, Flavour::TrueType, options)
}

/// The stages after resolving, on a resolved font, without kerning: the resolved font holds none.
pub fn compile_resolved(resolved: Resolved, flavour: Flavour, options: &Options) -> Result<Compiled, CompileError> {
    compile_stages(None, resolved, flavour, options)
}

/// The stages after resolving, on `resolved`, which was resolved from `font` after
/// [`prepare_source`]. `font` is the source as [`source_filters::apply`] leaves it: it gives the kerning, the feature settings
/// and the anchors that propagation passes on, which a smart component passes on only while it is
/// still a component.
pub fn compile_resolved_from(font: &Font, resolved: Resolved, flavour: Flavour, options: &Options) -> Result<Compiled, CompileError> {
    compile_stages(Some(font), resolved, flavour, options)
}

/// Tables and name records a variable compile adds to its origin's static tables. A name ID
/// below 256 replaces the static records of that ID.
#[derive(Clone, Debug, Default)]
pub(crate) struct Extra {
    pub tables: Vec<(Tag, Vec<u8>)>,
    /// The outlines keep their overlaps, as a variable font's do: every composite says so with `OVERLAP_COMPOUND`
    /// (`compile.overlapFlags`).
    pub overlap_compound: bool,
    /// `post.italicAngle` in place of the origin's: a variable font's slant axis default.
    pub post_italic_angle: Option<f64>,
    pub names: Vec<(u16, String)>,
    /// Records of [`Self::names`] in other languages: ID, Windows language id, text.
    pub localized_names: Vec<(u16, u16, String)>,
    /// The `CFF2` table of a CFF2 variable font, which replaces the static `CFF ` table.
    pub cff2: Option<glyphcraft_cff::cff2::Cff2Built>,
    /// The source's math data, written to `MATH` with the glyph boxes.
    pub math: Option<math::MathPlan>,
    /// A CID-keyed CFF build ([`cid::plan`]).
    pub cid: Option<cid::CidPlan>,
    /// The masters a variable TrueType font's `cvar` varies with, once its `cvt ` is known.
    pub cvar: Option<var::cvar::CvarMasters>,
    /// `CPAL`, built with the `name` table because its labels take IDs above the other names.
    pub cpal: Option<color::PendingCpal>,
}

/// The outline stage of a variable compile: given the origin's final glyphs, the outlines to
/// write and the variation tables. Static compiles have none.
/// Its fourth input is the compiled feature code: the `MVAR` values and the `vmtx` overrides its
/// table blocks set.
pub(crate) type VarStage<'a> = &'a mut dyn FnMut(
    &Resolved,
    &[ResolvedGlyph],
    &outline::Settings,
    &glyphcraft_fea::Compiled,
    &mut Vec<String>,
) -> Result<(Vec<outline::Prepared>, Extra), CompileError>;

fn compile_stages(font: Option<&Font>, resolved: Resolved, flavour: Flavour, options: &Options) -> Result<Compiled, CompileError> {
    let mut compiled = parallel::with(options.threads, || compile_stages_with(font, resolved, flavour, options, None, None))?;
    if let Some(finish) = &options.project {
        makeotf::finish(&mut compiled, finish)?;
    }
    Ok(compiled)
}

/// The glyphs of `resolved` as every compile stage before the outlines leaves them: glyph data,
/// tokens, export parameters, preflight, the final order and the component options.
pub(crate) fn glyph_stages(
    font: Option<&Font>,
    resolved: &mut Resolved,
    flavour: Flavour,
    options: &Options,
    warnings: &mut Vec<String>,
) -> Result<Vec<ResolvedGlyph>, CompileError> {
    fill_glyph_data(resolved, options, warnings);
    info::expand_tokens(font, resolved, warnings);
    export_params::without_subset_lists(resolved, options.subset);
    export_params::apply(font, resolved, warnings)?;
    export_params::fixed_pitch(font, resolved, warnings);
    let glyphs = preflight::run(std::mem::take(&mut resolved.glyphs), warnings)?;
    let glyphs = order::final_order(glyphs, resolved, flavour, warnings)?;
    let mut expansion = Expansion::new(MAX_EXPANDED_ELEMENTS);
    let components = tt_hints::component_options(font, resolved, flavour, options);
    components_opt::apply(font, resolved, glyphs, flavour, &components, &mut expansion, warnings)
}

pub(crate) fn compile_stages_with(
    font: Option<&Font>,
    mut resolved: Resolved,
    flavour: Flavour,
    options: &Options,
    var: Option<VarStage<'_>>,
    var_layout: Option<&layout::VariableLayout<'_>>,
) -> Result<Compiled, CompileError> {
    let mut warnings = std::mem::take(&mut resolved.notes);
    fill_glyph_data(&mut resolved, options, &mut warnings);
    info::expand_tokens(font, &mut resolved, &mut warnings);
    export_params::without_subset_lists(&mut resolved, options.subset);
    let edits = export_params::apply(font, &mut resolved, &mut warnings)?;
    export_params::warn_aat(&resolved.params, &mut warnings);
    export_params::fixed_pitch(font, &mut resolved, &mut warnings);
    // From here on the glyphs have their exported names, and so has the source.
    let data = font.filter(|_| !edits.renamed.is_empty()).and_then(|_| compile_glyph_data(options));
    let renamed = match font {
        Some(font) if !edits.renamed.is_empty() => export_params::renamed_source(font, &resolved.params, data.as_deref(), &mut Vec::new()),
        _ => None,
    };
    let (font, edits) = match &renamed {
        Some(font) => (Some(font), edits.after_renaming()),
        None => (font, edits),
    };
    check_stop()?;
    let glyphs = preflight::run(std::mem::take(&mut resolved.glyphs), &mut warnings)?;
    let keyed = font.filter(|_| flavour == Flavour::Cff && options.cid.keys != Some(false) && var.is_none());
    let (glyphs, synthesised_notdef) = cid::final_order(keyed, glyphs, &resolved, flavour, &mut warnings)?;
    let (glyphs, mut cid_plan) = match font {
        Some(font) if flavour == Flavour::Cff && var.is_none() => {
            cid::plan(font, &resolved.params, glyphs, &options.cid, options.project.is_some(), &|| compile_glyph_data(options), &mut warnings)?
        }
        _ => (glyphs, None),
    };
    if let (Some(plan), true) = (cid_plan.as_mut().filter(|p| p.converted()), options.project.is_some()) {
        // The converted font keeps the Mac Roman subtable of the name-keyed one.
        plan.without_mac();
    }
    preflight::check_cmap(&glyphs)?;
    if flavour == Flavour::Cff && var.is_none() && cid_plan.is_none() {
        check_name_count(&resolved, &glyphs)?;
    }
    let glyph_data = font.and_then(|_| compile_glyph_data(options));
    // A variable compile has drawn them out before it made glyphs of the layers.
    let colored = if var.is_some() { None } else { color::drawn_out(font, &glyphs, &mut warnings) };
    let color_font = colored.as_ref().or(font);
    let mut color_plan = if var.is_some() {
        color::variable_plan(
            color_font,
            &resolved.master,
            &glyphcraft_color::export::Switches { cbdt: options.cbdt, ..glyphcraft_color::export::Switches::from_params(&resolved.params) },
            var_layout.map_or(&[][..], |v| v.layout.masters()),
        )
    } else {
        color::plan(color_font, &resolved, options)
    };
    color::remove_palette_entries(&mut color_plan, &edits.removed_colors);
    let (glyphs, made) = color::append_layer_glyphs(color_font, &mut color_plan, &resolved, glyphs, &mut warnings)?;
    check_stop()?;
    let layout = layout_tables(font, glyph_data.as_deref(), &resolved, &glyphs, &edits, options, var_layout, &mut warnings)?;
    check_stop()?;
    let mut expansion = Expansion::new(MAX_EXPANDED_ELEMENTS);
    let components = tt_hints::component_options(font, &resolved, flavour, options);
    let glyphs = components_opt::apply(font, &resolved, glyphs, flavour, &components, &mut expansion, &mut warnings)?;
    let settings = outline::Settings {
        flavour,
        tolerance: options.conversion_tolerance(&resolved),
        keep_direction: options.keeps_direction(font),
        curves: options.curves,
        drop_implied: options.drop_implied_on_curves,
        max_expanded: expansion.left,
        remove_overlap: options.remove_overlap,
        overlapping: if var.is_some() { OverlappingComponents::Leave } else { OverlappingComponents::of(&resolved, flavour, options) },
        overlap_time_limit: options.overlap_time_limit,
        single_precision: flavour == Flavour::Cff && options.project.as_ref().is_some_and(|p| p.two_decimals),
    };
    let (outlines, mut extra, kern_table) = match var {
        Some(stage) => {
            let (outlines, extra) = stage(&resolved, &glyphs, &settings, &layout.compiled, &mut warnings)?;
            (outlines, extra, None)
        }
        None => {
            let filters = source_filters::OutlineFilters::of(font, &resolved.master, false);
            let held = font.map(|f| overlapping::held(f, &resolved, &glyphs, options)).unwrap_or_default();
            let outlines = outline::prepare_filtered(&glyphs, &settings, &filters, &held, &mut warnings)?;
            let kern_table = font.and_then(|font| kern_table::build(font, &resolved, &glyphs, flavour, &edits, &mut warnings));
            (outlines, Extra::default(), kern_table)
        }
    };
    check_stop()?;
    extra.math = math::plan(font, &resolved, &edits);
    extra.cid = cid_plan;
    let color_tables = color::build(color_font, &color_plan, &color::GlyphOrder::new(&glyphs, &made)?, options, &mut warnings)?;
    extra.cpal = color_tables.cpal;
    check_stop()?;
    let bytes = build::assemble(
        font,
        &resolved,
        &glyphs,
        &outlines,
        flavour,
        synthesised_notdef,
        &layout,
        kern_table.as_deref(),
        &color_tables.tables,
        &extra,
        options,
        &mut warnings,
    )?;
    let mut compiled = Compiled { bytes, glyph_order: glyphs.into_iter().map(|g| g.name).collect(), warnings, feature_code: layout.code.clone() };
    if let Some(plan) = &extra.cid {
        cid::finish(&mut compiled, plan)?;
    }
    if let Some(uvs) = &options.cid.uvs {
        cid::uvs::finish(&mut compiled, uvs, extra.cid.as_ref())?;
    } else if let Some(font) = font {
        cid::uvs::finish_source(&mut compiled, font)?;
    }
    extras::finish(font, &resolved.master, &mut compiled, options)?;
    Ok(compiled)
}

/// Stops the compile when the host asked it to: between stages and tables, and in the loops over a font's glyphs.
pub(crate) fn check_stop() -> Result<(), CompileError> {
    if stop::requested() { Err(CompileError::Cancelled) } else { Ok(()) }
}

/// The layout stage ([`layout::build`]), variable when `variable` gives the masters; nothing when
/// the options skip features.
#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_tables(
    font: Option<&Font>,
    data: Option<&GlyphData>,
    resolved: &Resolved,
    order: &[glyphcraft_model::ResolvedGlyph],
    edits: &export_params::ExportEdits,
    options: &Options,
    variable: Option<&layout::VariableLayout<'_>>,
    warnings: &mut Vec<String>,
) -> Result<layout::LayoutTables, CompileError> {
    // Said even without layout tables: a `kern` table can still carry the other kerning.
    if let Some(font) = font {
        let masters: Vec<&str> = match variable {
            Some(v) => v.layout.masters().iter().map(|m| m.id.as_str()).collect(),
            None => vec![resolved.master.as_str()],
        };
        kern::warn_contextual(font, &masters, !options.skip_features, warnings);
    }
    if options.skip_features {
        return Ok(layout::LayoutTables::default());
    }
    // The code's own name IDs start above the source's and a variable font's axis, instance and
    // `STAT` names (`compile.nameFeaOverrides`).
    let first_name_id = match font {
        Some(f) if !f.features.is_empty() || f.master(&resolved.master).is_ok_and(|m| has_own_features(f, m)) => {
            info::first_free_name_id(resolved, &options.style_name).max(variable.map_or(256, |v| v.first_name_id))
        }
        _ => 256,
    };
    let input = layout::LayoutInput {
        font,
        whole: None,
        data,
        resolved,
        order,
        edits,
        first_name_id,
        include_dir: options.feature_dir.as_deref(),
        include_check: options.include_check.as_ref(),
        include_texts: &options.include_texts,
        variable,
        feature_axes: options.feature_axes.as_ref(),
        alternates: &options.alternates,
        assembled: None,
    };
    // A project compile groups rules into lookups and writes the font revision as the reference's
    // feature compiler does.
    let layout_options = layout::LayoutOptions {
        lookup_per_rule_type: options.project.is_some(),
        revision: options.project.as_ref().map(makeotf::Finish::revision).unwrap_or_default(),
        debug_lookups: options.debug_lookups,
        ..Default::default()
    };
    let mut tables = layout::build(&input, &layout_options, warnings).map_err(|e| match e {
        CompileError::Features(found) => CompileError::Features(glyphcraft_features::left_out::one_per_name(found)),
        e => e,
    })?;
    if options.stub_gsub && tables.compiled.gsub.is_none() {
        tables.compiled.gsub = Some(STUB_GSUB.to_vec());
    }
    // The code still compiles: its errors stop the export and its table blocks apply.
    if export_params::without_opentype(&resolved.params) {
        tables.drop_opentype();
    }
    Ok(tables)
}

/// Whether `master` compiles a feature file of its own.
fn has_own_features(font: &Font, master: &glyphcraft_model::Master) -> bool {
    matches!(glyphcraft_features::per_master::master_code(font, master), glyphcraft_features::per_master::MasterCode::Own(code) if !code.is_empty())
}

/// An empty `GSUB` table, version 1.0: a script list, feature list and lookup list with no
/// records, each right after the header.
const STUB_GSUB: [u8; 16] = [0, 1, 0, 0, 0, 10, 0, 12, 0, 14, 0, 0, 0, 0, 0, 0];

/// Fills what the glyphs do not store from the glyph database ([`Resolved::apply_glyph_data`])
/// and gives non-spacing marks no advance (`compile.nonSpacingMarkWidth`), as fontc and glyphsLib
/// write them for the reference's format. DisableAllAutomaticBehaviour keeps the advances. A UFO's
/// advances are the ones its files state ([`glyphcraft_model::mark_widths`]). A built-in
/// database that cannot be read leaves the stored values alone, with a warning.
pub fn fill_glyph_data(resolved: &mut Resolved, options: &Options, warnings: &mut Vec<String>) {
    if glyphcraft_model::is_ufo_family(resolved.format) {
        for g in resolved.glyphs.iter_mut().filter(|g| g.no_advance) {
            g.width = 0.0;
        }
        return;
    }
    match &options.glyph_data.0 {
        Some(data) => resolved.apply_glyph_data(data),
        None => match GlyphData::new() {
            Ok(data) => resolved.apply_glyph_data(&data),
            Err(e) => warnings.push(format!("production names and categories come only from the glyphs: {e}")),
        },
    }
    if export_params::automatic_disabled(&resolved.params) {
        return;
    }
    for g in &mut resolved.glyphs {
        if is_non_spacing(g.category.as_deref(), g.sub_category.as_deref()) {
            g.width = 0.0;
        }
    }
}

fn is_non_spacing(category: Option<&str>, sub_category: Option<&str>) -> bool {
    category == Some("Mark") && sub_category == Some("Nonspacing")
}

/// Whether [`fill_glyph_data`] gives `g`, a glyph of `resolved` whose category it has filled, no advance.
pub(crate) fn loses_advance(resolved: &Resolved, g: &ResolvedGlyph) -> bool {
    if glyphcraft_model::is_ufo_family(resolved.format) {
        return g.no_advance;
    }
    !export_params::automatic_disabled(&resolved.params) && is_non_spacing(g.category.as_deref(), g.sub_category.as_deref())
}

/// [`loses_advance`] of a glyph of the source `font` when `master` is compiled.
pub(crate) fn source_loses_advance(font: &Font, master: &str, glyph: &glyphcraft_model::Glyph, options: &Options) -> bool {
    if glyphcraft_model::is_ufo_family(font.source.format) {
        let marks = glyphcraft_model::mark_widths::MarkWidths::of(font);
        return glyph.layer(master).is_some_and(|l| marks.is_zero(glyph, l));
    }
    let own = font.masters.iter().find(|m| m.id == master).map(|m| &m.params);
    let params = own.filter(|p| p.get(export_params::DISABLE_AUTOMATIC).is_some()).unwrap_or(&font.info.params);
    if export_params::automatic_disabled(params) {
        return false;
    }
    let found = compile_glyph_data(options).map(|d| d.lookup(&glyph.name, &glyph.unicodes));
    let found = found.as_ref();
    is_non_spacing(
        glyph.info.category.as_deref().or_else(|| found?.category.as_ref().map(|c| c.value.as_str())),
        glyph.info.sub_category.as_deref().or_else(|| found?.sub_category.as_ref().map(|c| c.value.as_str())),
    )
}

/// The glyph database the compile reads categories from: the options' (a document's custom glyph
/// data on top of the built-in one), else the built-in one; `None` when neither can be read.
pub(crate) fn compile_glyph_data(options: &Options) -> Option<Arc<GlyphData>> {
    options.glyph_data.0.clone().or_else(|| GlyphData::new().ok().map(Arc::new))
}

/// OpenType rounding: half up (`floor(v + 0.5)`), not half away from zero. A value that is not
/// finite is 0.
pub fn ot_round(v: f64) -> f64 {
    if v.is_finite() { (v + 0.5).floor() } else { 0.0 }
}

/// [`ot_round`] into the 16-bit signed range the tables store, saturating.
pub(crate) fn i16_of(v: f64) -> i16 {
    ot_round(v).clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
}

/// [`ot_round`] into the 16-bit unsigned range the tables store, saturating.
pub(crate) fn u16_of(v: f64) -> u16 {
    ot_round(v).clamp(0.0, f64::from(u16::MAX)) as u16
}

/// The advance a charstring states for a glyph `width` wide: the width, unless `hmtx` cannot hold
/// it, when it is what `hmtx` says.
pub(crate) fn charstring_advance(width: f64) -> f64 {
    let written = f64::from(u16_of(width));
    if ot_round(width) == written { width } else { written }
}

#[cfg(test)]
mod feature_writers_tests;
#[cfg(test)]
mod instance_names_tests;
#[cfg(test)]
mod localized_names_tests;
#[cfg(test)]
mod subr_export_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tt_hints_tests;
