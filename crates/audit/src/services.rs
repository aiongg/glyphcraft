//! What a check cannot compute at L2 (`docs/plans/M12.md` § 3, "How L2 checks reach L3
//! services"). The engine implements [`AuditServices`] (`cmd/audit_services.rs`); every method
//! has a default that answers [`Unavailable`], and a check whose service is unavailable records
//! itself as skipped with the reason.

use std::collections::{BTreeMap, BTreeSet};

use glyphcraft_geom::Point;
use glyphcraft_model::{Font, Glyph, Layer};
use serde::Serialize;

use crate::Severity;
use crate::context::SourceMap;

/// Most compatibility issues one report holds.
pub const MAX_COMPAT_ISSUES: usize = 100_000;
/// Most glyphs one shaping request returns.
pub const MAX_SHAPED_GLYPHS: usize = 65_535;
/// Most glyphs the requests of one batch return together.
pub const MAX_BATCH_GLYPHS: usize = 4_000_000;
/// Largest pixels-per-em a raster request may ask for.
pub const MAX_RASTER_PPEM: u16 = 4_096;
/// Most messages one run of an external tool passes on; the rest are dropped.
pub const MAX_EXTERNAL_MESSAGES: usize = 10_000;
/// Most problems one validation of a source's files reports; the rest are dropped.
pub const MAX_SOURCE_FILE_ISSUES: usize = 10_000;

/// A service that could not answer, and why (the check's skip reason).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unavailable {
    pub reason: String,
}

impl Unavailable {
    pub fn new(reason: impl Into<String>) -> Self {
        Self { reason: reason.into() }
    }
}

/// One instance of a source compiled in memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledInstance {
    /// The instance name, or the variable font's family name.
    pub name: String,
    /// `ttf` or `otf`.
    pub format: &'static str,
    pub variable: bool,
    pub bytes: Vec<u8>,
    /// How the compiled font maps back to the source.
    pub map: SourceMap,
}

/// One table after a TTX dump and read back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundTripTable {
    /// Tag text (`OS/2`).
    pub tag: String,
    /// The table read back has the same bytes.
    pub identical: bool,
}

/// The result of a TTX round trip of a compiled font.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoundTrip {
    pub tables: Vec<RoundTripTable>,
    /// Why the dump or the read failed, when it did.
    pub error: Option<String>,
}

/// One problem of a font's designspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DesignspaceProblem {
    pub code: &'static str,
    pub message: String,
    /// The ids of the masters concerned.
    pub masters: Vec<String>,
    /// The name of the instance or variable font setting concerned.
    pub instance: Option<String>,
    /// The tag of the axis concerned.
    pub axis: Option<String>,
}

/// What to shape.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeRequest {
    pub text: String,
    /// ISO 15924 script code; `None` guesses from the text.
    pub script: Option<String>,
    /// BCP 47 language tag.
    pub language: Option<String>,
    /// `ltr`, `rtl`, `ttb`, `btt`, or `auto` to take it from the text; `None` is left to right.
    pub direction: Option<String>,
    /// Feature tag → its value: 0 off, 1 on, higher values pick an alternate.
    pub features: Vec<(String, u32)>,
    /// The location of a variable font, axis tag → user value.
    pub location: Vec<(String, f64)>,
}

/// One shaped glyph, in font units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShapedGlyph {
    pub glyph_id: u32,
    pub cluster: u32,
    pub x_advance: i32,
    pub y_advance: i32,
    pub x_offset: i32,
    pub y_offset: i32,
}

/// Most shaping test files one folder holds.
pub const MAX_SHAPING_FILES: usize = 256;
/// Most bytes of one shaping test file.
pub const MAX_SHAPING_FILE_BYTES: u64 = 4 << 20;
/// Most bytes of all the shaping test files of a run together.
pub const MAX_SHAPING_TOTAL_BYTES: u64 = 16 << 20;

/// One shaping test file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShapingTestFile {
    pub name: String,
    /// The text, or why it cannot be had.
    pub text: Result<String, String>,
}

/// What a project's glyph set file asks a font to have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphSetFile {
    /// Characters the font must map.
    pub code_points: Vec<u32>,
    /// Glyphs with no character of their own, which the font must have by name: the name listed
    /// and the name such a glyph is exported under. Either will do.
    pub names: Vec<(String, String)>,
}

/// What to rasterise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RasterRequest {
    pub glyph_id: u32,
    /// 1 to [`MAX_RASTER_PPEM`].
    pub ppem: u16,
    /// Apply the font's hints or instructions.
    pub hinted: bool,
}

/// A rasterised glyph: one coverage byte per pixel, rows top to bottom.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Raster {
    pub width: u32,
    pub height: u32,
    /// Pixel offset of the bitmap's left edge from the origin.
    pub left: i32,
    /// Pixel offset of the bitmap's top edge above the baseline.
    pub top: i32,
    pub coverage: Vec<u8>,
}

/// The kind of a structural incompatibility between two masters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CompatKind {
    /// The glyph has no layer for one master.
    MissingGlyph,
    /// The masters have different numbers of paths.
    PathCount,
    /// A path has different numbers of nodes.
    NodeCount,
    /// A node is of another kind in one master than in the other, or, without a node, a path is open in one of them only.
    NodeType,
    /// The components differ (count, order or base glyph).
    ComponentMismatch,
    /// The anchors differ (names or count).
    AnchorMismatch,
}

/// One structural incompatibility.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatIssue {
    pub glyph: String,
    /// The two master ids compared: the default master first.
    pub masters: [String; 2],
    pub kind: CompatKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<usize>,
    /// The values that differ, for the message (`3 paths against 4`).
    pub detail: String,
}

/// The master-compatibility report: M9's routine behind `interpolation.checkCompatibility`, or
/// the engine's plain structural comparison until M9 lands. Both the audit and that command read
/// this one type, so they cannot disagree.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompatibilityReport {
    pub default_master: String,
    /// At most [`MAX_COMPAT_ISSUES`].
    pub issues: Vec<CompatIssue>,
    /// Issues left out by the limit.
    pub truncated: usize,
    /// Per glyph, whether every master is compatible; glyphs left out had no issue.
    pub compatible: BTreeMap<String, bool>,
    /// The glyphs whose outlines match once `glyph.matchMasters` puts every layer in the order of its leader
    /// ([`crate::Leaders`]). Empty where the services can't tell.
    pub matchable: BTreeSet<String>,
}

/// An external program a check may hand a compiled font to. Each runs only when it is installed
/// and the run asks for it, and stops after 60 seconds (`docs/plans/M12.md` § 3, limits).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternalTool {
    /// A browser-style table sanitiser (`check.files.sanitiser`).
    Sanitiser,
    /// The validator the project value `validatorPath` names (`check.files.externalValidator`).
    Validator,
}

/// One message of an external tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalMessage {
    /// The tool's error is [`Severity::Fail`], its warning [`Severity::Warn`], anything milder
    /// [`Severity::Info`].
    pub severity: Severity,
    /// The tool's own message id, when it has one.
    pub id: Option<String>,
    pub message: String,
    /// The table the message is about (tag text).
    pub table: Option<String>,
    /// The glyph the message is about.
    pub glyph: Option<String>,
}

/// What is wrong with the files a source was read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceFileProblem {
    /// The designspace document cannot be parsed.
    DesignspaceUnreadable,
    /// The designspace document lists no sources.
    NoSources,
    /// A source the designspace document lists cannot be opened.
    SourceUnreadable,
    /// A UFO fails structural validation: a missing or malformed property list, layer contents
    /// that do not match the files on disk, or an invalid glyph file.
    UfoStructure,
}

/// One problem found when the files a source was read from are read again, strictly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFileIssue {
    pub problem: SourceFileProblem,
    /// The file, relative to the directory of the opened source (`Example-Bold.ufo/glyphs/a.glif`).
    pub file: String,
    pub message: String,
}

/// A name in the source's feature code that the compiler refuses, because no glyph of the source has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndefinedFeatureGlyph {
    pub glyph: String,
    /// `prefix`, `class` or `feature`.
    pub kind: &'static str,
    /// The entry's name, and its place in its group.
    pub entry: String,
    pub index: usize,
    /// The line of the entry's code, from 1, and the bytes: where the entry first names it.
    pub line: usize,
    pub span: std::ops::Range<usize>,
}

/// A component attached through its anchors to a glyph before it on the layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Attachment {
    /// Index in the layer's shape list.
    pub shape: usize,
    /// Where the component is.
    pub stored: Point,
    /// Where its anchor pair puts it.
    pub wanted: Point,
    /// The component is aligned horizontally only.
    pub horizontal: bool,
}

/// Where automatic alignment puts what is on one layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayerAlignment {
    /// The attached components automatic alignment applies to.
    pub attachments: Vec<Attachment>,
    /// The components aligned now, in shape order.
    pub aligned: Vec<usize>,
    /// The width the aligned components give the layer, when it follows them.
    pub width: Option<f64>,
    /// Aligned marks that found no anchor to attach to, left where they are.
    pub unattached: Vec<usize>,
}

/// The L3 services checks may ask for. Every method answers [`Unavailable`] unless the
/// implementer provides it.
pub trait AuditServices {
    /// Compiles each exporting instance of `font` (and its variable font, when it defines one) in
    /// memory.
    fn compile_instances(&self, font: &Font) -> Result<Vec<CompiledInstance>, Unavailable> {
        let _ = font;
        Err(Unavailable::new("compiling in memory is not available here"))
    }

    /// Dumps the compiled font to TTX and reads it back.
    fn ttx_round_trip(&self, bytes: &[u8]) -> Result<RoundTrip, Unavailable> {
        let _ = bytes;
        Err(Unavailable::new("the TTX round trip is not available here"))
    }

    /// Shapes text with the compiled font (at most [`MAX_SHAPED_GLYPHS`] glyphs).
    fn shape(&self, bytes: &[u8], request: &ShapeRequest) -> Result<Vec<ShapedGlyph>, Unavailable> {
        let _ = (bytes, request);
        Err(Unavailable::new("shaping is not available here"))
    }

    /// [`AuditServices::shape`] for each of `requests`, in their order. An implementer that reads
    /// the font once for all of them overrides it. Unavailable when one request cannot be shaped
    /// or they give more than [`MAX_BATCH_GLYPHS`] glyphs together.
    fn shape_all(&self, bytes: &[u8], requests: &[ShapeRequest]) -> Result<Vec<Vec<ShapedGlyph>>, Unavailable> {
        let mut total = 0usize;
        requests
            .iter()
            .map(|request| {
                let glyphs = self.shape(bytes, request)?;
                total = total.saturating_add(glyphs.len());
                if total > MAX_BATCH_GLYPHS {
                    return Err(Unavailable::new(format!("shaping gives more than {MAX_BATCH_GLYPHS} glyphs")));
                }
                Ok(glyphs)
            })
            .collect()
    }

    /// The shaping test files at `path`: the file itself, or the `.json` files directly in the
    /// folder, by name (at most [`MAX_SHAPING_FILES`], [`MAX_SHAPING_FILE_BYTES`] each and
    /// [`MAX_SHAPING_TOTAL_BYTES`] together). What cannot be read is an entry with the reason;
    /// Unavailable when files cannot be read at all here.
    fn shaping_tests(&self, path: &str) -> Result<Vec<ShapingTestFile>, Unavailable> {
        let _ = path;
        Err(Unavailable::new("shaping test files cannot be read here"))
    }

    /// The glyph set file at `path`: glyph names, `U+XXXX` lines or a name list.
    fn glyph_set_file(&self, path: &str) -> Result<GlyphSetFile, Unavailable> {
        let _ = path;
        Err(Unavailable::new("glyph set files cannot be read here"))
    }

    /// The master-compatibility report of `font`.
    fn compatibility(&self, font: &Font) -> Result<CompatibilityReport, Unavailable> {
        let _ = font;
        Err(Unavailable::new("the master-compatibility report is not available here"))
    }

    /// Rasterises one glyph of the compiled font.
    fn rasterise(&self, bytes: &[u8], request: &RasterRequest) -> Result<Raster, Unavailable> {
        let _ = (bytes, request);
        Err(Unavailable::new("rasterizing is not available here"))
    }

    /// The problems of the axes, masters, variable font settings and instances of `font`.
    fn designspace_problems(&self, font: &Font) -> Result<Vec<DesignspaceProblem>, Unavailable> {
        let _ = font;
        Err(Unavailable::new("the designspace cannot be read here"))
    }

    /// For each of `instances` (indexes into `Font::instances`), the axes (indexes into
    /// `Font::axes`) on which a static export extrapolates it: the test the export and the
    /// instance placement query make. Unavailable where the designspace cannot be read; the check
    /// then compares each coordinate with the masters' range on its axis.
    fn instances_beyond_masters(&self, font: &Font, instances: &[usize]) -> Result<Vec<Vec<usize>>, Unavailable> {
        let _ = (font, instances);
        Err(Unavailable::new("the designspace cannot be read here"))
    }

    /// Runs an external tool on the compiled font and returns its messages (at most
    /// [`MAX_EXTERNAL_MESSAGES`]). Unavailable when the tool is not installed or the run did not
    /// ask for it.
    fn run_external(&self, tool: ExternalTool, bytes: &[u8]) -> Result<Vec<ExternalMessage>, Unavailable> {
        let _ = bytes;
        Err(Unavailable::new(match tool {
            ExternalTool::Sanitiser => "no table sanitiser is installed or asked for",
            ExternalTool::Validator => "no external validator is installed or asked for",
        }))
    }

    /// The glyphs the enabled feature code of `font` names and the compiler refuses, because they do not exist or do not
    /// export, once for each name and entry. Unavailable when part of the code cannot be read.
    fn undefined_feature_glyphs(&self, font: &Font) -> Result<Vec<UndefinedFeatureGlyph>, Unavailable> {
        let _ = font;
        Err(Unavailable::new("the feature code cannot be read here"))
    }

    /// Where automatic alignment puts the components of `layer`, a layer of `glyph`.
    fn alignment(&self, font: &Font, glyph: &Glyph, layer: &Layer) -> Result<LayerAlignment, Unavailable> {
        let _ = (font, glyph, layer);
        Err(Unavailable::new("automatic alignment is not available here"))
    }

    /// The anchors the glyph data gives `glyph` on the layer `layer` (those Set Anchors adds), as the font names them:
    /// names with a leading underscore on a mark that attaches to other glyphs. `here`: the anchors the layer has; one of
    /// them that does the job of a default stands for it.
    fn default_anchors(&self, font: &Font, glyph: &str, layer: &str, here: &[String]) -> Result<Vec<String>, Unavailable> {
        let _ = (font, glyph, layer, here);
        Err(Unavailable::new("the default anchors are not available here"))
    }

    /// The names of the anchors `glyph` has on the layer `layer`, with those it takes over from
    /// its components.
    fn effective_anchors(&self, font: &Font, glyph: &str, layer: &str) -> Result<Vec<String>, Unavailable> {
        let _ = (font, glyph, layer);
        Err(Unavailable::new("the anchors a glyph takes over from its components are not available here"))
    }

    /// The metrics keys of `glyph` that are out of sync, unlinked or in error. Nothing interpolates here: a key on an
    /// intermediate layer reads a glyph without a drawing there on the layer's master. An implementer that interpolates
    /// overrides it.
    fn metrics_sync(&self, font: &Font, glyph: &Glyph) -> Vec<glyphcraft_spacing::Finding> {
        crate::data::glyphs::glyph_data().map(|data| glyphcraft_spacing::scan_glyph(font, data, glyph)).unwrap_or_default()
    }

    /// Reads the files `font` was opened from again, strictly, and lists what is wrong with them
    /// (at most [`MAX_SOURCE_FILE_ISSUES`]). Unavailable when the source has no files on disk.
    fn check_source_files(&self, font: &Font) -> Result<Vec<SourceFileIssue>, Unavailable> {
        let _ = font;
        Err(Unavailable::new("the source files cannot be read again here"))
    }

    /// Told how many of the `total` glyphs the glyph checks run on are done: 0 before the first,
    /// then after each. The checks stop when it answers false; the run is then of no use.
    fn glyphs_checked(&self, done: usize, total: usize) -> bool {
        let _ = (done, total);
        true
    }
}

/// No services at all: every check that needs one skips. For tests and for runs without an
/// engine.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoServices;

impl AuditServices for NoServices {}
