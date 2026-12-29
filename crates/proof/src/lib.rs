//! GlyphCraft proof sheets (L3; rows `proof`, `font.proof`, format `proof-html`,
//! `proofing.webfontPreview`).
//!
//! [`proof`] lays a compiled font's glyphs out on pages and writes them as SVG (one document per
//! page), as one HTML page, or as PDF. Outlines come from skrifa at the requested location.
//!
//! - `page`: the sheets as pages of drawing items (glyph grid, one glyph per page with points and
//!   metrics, waterfall), independent of the file format.
//! - `svg`: one SVG document per page; glyphs as paths, waterfall text in the embedded font.
//! - `pdf`: one PDF document with every page (through `pdf-writer`); glyphs as paths, waterfall
//!   text as outlines placed by `cmap`, advances and pair kerning (`kern`).
//! - `color`: the letters of a PDF in the colors the caller gives ([`proof_in_color`]).
//! - `layouts`: the proof sheets ported from the reference proof script: the drawing settings
//!   ([`SETTINGS`]), glyph tiles with em boxes, hints, zones and point labels
//!   (`boxes`, `hints`, `digi`), the font-set comparison and the palette linked to outline pages;
//!   and the sheets of the reference table dumper: the glyph synopsis, the feature rules, the
//!   `cmap`, the vertical origins and a text set as outlines. [`ELEMENTS`] names the drawing
//!   elements `show` and `hide` switch.
//! - `vector`: one page of outlines the caller places, with lines and point markers, written by
//!   the SVG and PDF writers ([`write_vector`]); the window export uses it.
//! - `pages`: pages of letters, labels and frames the caller places, as one PDF ([`write_pages`]).
//! - `html`: the browser specimen with the font embedded (WOFF2 when the input is WOFF2), sample
//!   text, waterfall, character set, feature switches and axis stops; it carries no script.
//! - `web_page`: the page beside exported font files that links them ([`WebPage`]), with a short
//!   script of its own for the sliders of a variable font.
//!
//! - `interp_report`: the illustrated interpolation report ([`write_interpolation_report`]), one
//!   page per glyph with the compared layers and their halfway interpolation.
//!
//! [`select_glyphs`] puts a selection in its sort order, as the glyph names
//! [`ProofOptions::glyphs`] takes; [`grid_size_for`] turns a glyphs-per-page count into a
//! glyph size.
//!
//! Limits: at most [`MAX_PAGES`] pages and [`MAX_SHEET_GLYPHS`] glyphs per sheet set; outline
//! segments, sizes, waterfall text and lines are capped in the modules.
#![forbid(unsafe_code)]

mod color;
mod font;
mod glyph_page;
mod helvetica;
mod html;
mod interp_report;
mod kern;
mod layouts;
mod page;
mod pages;
mod pdf;
mod select;
mod shape;
mod svg;
mod text;
mod vector;
mod web_page;

pub use color::{ColorDrawing, ColorFill, ColorPicture, Colors};
pub use glyph_page::{GlyphDrawing, GlyphPage};
pub use interp_report::{InterpolationReport, MAX_REPORT_DRAWINGS, MAX_REPORT_PROBLEMS, ReportDrawing, ReportGlyph, write_interpolation_report};
pub use layouts::{ELEMENTS, MAX_SET_FONTS, Metrics, SETTINGS, Setting, SettingValue};
pub use page::grid_size_for;
pub use pages::{PageMark, PlacedLetter, PlacedPages, label_prints, write_page_svg, write_pages};
pub use select::{GlyphSort, Selection, known_glyphs, select_glyphs};
pub use vector::{
    MAX_VECTOR_GLYPHS, MAX_VECTOR_MARKS, MAX_VECTOR_SEGMENTS, Mark, Segment, VECTOR_PAGE_SIDE, VectorArt, VectorFormat, VectorGlyph, VectorInk,
    VectorPage, write_vector,
};
pub use web_page::{WebFeature, WebFont, WebPage, WebPageOptions, WebWords};

/// Most pages one proof writes.
pub const MAX_PAGES: usize = 10_000;
/// Smallest and largest `scale` factor.
pub const MIN_SCALE: f64 = 0.05;
pub const MAX_SCALE: f64 = 20.0;
/// Most glyphs one sheet set shows.
pub const MAX_SHEET_GLYPHS: usize = 65_535;
/// Most runs of the text sheet.
pub const MAX_RUNS: usize = 256;
/// Most fonts of its own that the runs of one text sheet name.
pub const MAX_RUN_FONTS: usize = 8;

/// The file format of a proof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProofFormat {
    /// One SVG document per page.
    #[default]
    Svg,
    /// One HTML page.
    Html,
    /// One PDF document.
    Pdf,
}

/// What a sheet shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sheet {
    /// Every selected glyph in a grid, with name and code point.
    GlyphGrid,
    /// Lines of sample text at each size.
    Waterfall { text: String },
    /// Each selected glyph alone on a page, with metrics lines.
    GlyphPerPage,
    /// A glyph grid whose cells link to one outline page per glyph, which follow the grid.
    GridWithOutlines,
    /// Filled glyphs in tiles with an advance-width box and centre marks.
    Boxes,
    /// Outlines in tiles with stem hints and alignment zones.
    Hints,
    /// Each glyph twice: in its em box, and as an outline with labelled points.
    Digi,
    /// One row per font of a font set, the glyphs of each index in one column.
    Compare,
    /// A dense table of glyphs by index: glyph id, advance, name and shape in each cell.
    Synopsis,
    /// The rules of `GSUB` and `GPOS` features, each drawn as its input and its result: one
    /// section per feature, one heading per lookup.
    Features {
        /// The feature tags to show, in this order; empty shows every feature of the font.
        tags: Vec<[u8; 4]>,
        /// Rules in the order the font stores them; otherwise each lookup's rules by glyph id.
        font_order: bool,
    },
    /// Each code point of `cmap` with its glyph, in code-point order.
    Cmap,
    /// Glyphs in their vertical em box with the vertical origin and advance (`VORG`, `vmtx`).
    Vorg,
    /// A text set as outlines with the font's advances and pair kerning; without text, the
    /// selected glyphs in order.
    Text { text: String },
    /// One row for each feature with a few of the glyphs it changes, before and after.
    FeatureSamples {
        /// What to call the features; one without a name here is called by its tag.
        names: Vec<([u8; 4], String)>,
    },
    /// The same words in the first two fonts of the set, in two columns, one row for each size.
    Pair { text: String },
    /// The glyphs with stem hints ([`ProofOptions::stems`]) or that reach into an alignment zone
    /// ([`ProofOptions::zones`]), with both drawn behind the letters.
    ZoneGlyphs,
}

/// One stem hint in font units: a horizontal stem goes from height `from` to `to`, a vertical one
/// from x `from` to `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stem {
    pub horizontal: bool,
    pub from: f64,
    pub to: f64,
}

/// The stem hints of one glyph, by its name in the compiled font.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphStems {
    pub glyph: String,
    pub stems: Vec<Stem>,
}

/// Changes for one copy of a layout that draws each glyph more than once (the digi layout):
/// elements to show and hide, then drawing settings, applied after the proof-wide ones.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Panel {
    /// The copy, numbered from 0 (left).
    pub index: usize,
    pub show: Vec<String>,
    pub hide: Vec<String>,
    pub settings: Vec<(String, SettingValue)>,
}

/// The note of one glyph on the digi layout.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GlyphNote {
    /// The glyph's name in the compiled font.
    pub glyph: String,
    /// Lines of words printed under the glyph.
    pub lines: Vec<String>,
    /// Points in font units marked on the drawing.
    pub points: Vec<[f64; 2]>,
}

/// One run of the text sheet: text with its own size, features and language. Runs follow each
/// other on a line and wrap together; a line feed in a run starts a new line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextRun {
    pub text: String,
    /// Point size; the proof's first size (48 by default) when `None`.
    pub size: Option<f64>,
    /// Features for this run, after the proof's `shape_features`.
    pub features: Vec<([u8; 4], u32)>,
    /// The BCP 47 language of this run; the proof's `language` when `None`.
    pub language: Option<String>,
    /// The run's own font: an index into [`ProofOptions::run_fonts`]; the proof's font when `None`.
    pub font: Option<usize>,
    /// Sets the run by itself in this many columns; 0 and 1 let it flow with the runs beside it.
    pub columns: usize,
}

/// The most decimal places [`ProofOptions::precision`] takes: outline coordinates are 32-bit
/// floats, which hold no more.
pub const MAX_PRECISION: u8 = 6;

/// What [`proof`] makes.
#[derive(Clone, Debug, PartialEq)]
pub struct ProofOptions {
    pub format: ProofFormat,
    pub sheets: Vec<Sheet>,
    /// Glyphs to show, by name, in the order shown; empty shows every glyph in glyph order.
    pub glyphs: Vec<String>,
    /// Page size in points, `[width, height]`; US Letter by default, as the reference proofs.
    pub page_size: [f64; 2],
    /// Point sizes for waterfalls and the grid cell height.
    pub sizes: Vec<f64>,
    /// The location of a variable font, by axis tag in user coordinates.
    pub location: Vec<([u8; 4], f64)>,
    /// Glyphs per page of the tile layouts when `sizes` is empty; each layout has its default.
    pub glyphs_per_page: Option<usize>,
    /// The y of the em box's bottom edge in font units, for the tile layouts; by default -120
    /// for a CID-keyed font and 0 otherwise.
    pub baseline: Option<f64>,
    /// Takes the baseline from the font's `BASE` table (the ideographic em-box bottom) instead
    /// of `baseline`; a font without one is refused.
    pub baseline_from_base: bool,
    /// Draw in black and grey only, for printing.
    pub black: bool,
    /// Which side bearings the tile layouts print; `None` keeps each layout's choice.
    pub metrics: Option<Metrics>,
    /// The hint-replacement groups the hints layout draws (zero-based); empty draws every stem.
    pub hint_groups: Vec<usize>,
    /// Drawing elements to turn on and off by name ([`ELEMENTS`]), after the layout's choices.
    pub show: Vec<String>,
    pub hide: Vec<String>,
    /// Drawing settings by name ([`SETTINGS`]), applied after `show` and `hide`.
    pub settings: Vec<(String, SettingValue)>,
    /// Changes for one copy of the digi layout (0 left, 1 right), applied after the others.
    pub panels: Vec<Panel>,
    /// Print the title line with the font name, sheet and page number on each page.
    pub header: bool,
    /// A line at the foot of each page, in place of the title line: this text at the left (a page of one glyph adds the
    /// glyph's name and code point) and the page number at the right.
    pub foot: Option<String>,
    /// Page margins in points, `[top, right, bottom, left]`; 36 on every side by default.
    pub margins: Option<[f64; 4]>,
    /// Stretches every glyph's drawing and advance by `[x, y]`.
    pub scale: Option<[f64; 2]>,
    /// The `cmap` sheet lists each subtable on its own, under a heading.
    pub cmap_subtables: bool,
    /// The `cmap` sheet prints code points in decimal instead of hexadecimal.
    pub decimal_codes: bool,
    /// Notes of the digi layout, printed with the glyph each names.
    pub glyph_notes: Vec<GlyphNote>,
    /// Prints metrics, coordinates and labels in this many units per em instead of the font's.
    pub units: Option<f64>,
    /// The font-unit rectangle `[left, bottom, right, top]` each page of the outline sheet shows.
    pub fit_bbox: Option<[f64; 4]>,
    /// Sets the text sheet top to bottom, in columns from the right.
    pub vertical: bool,
    /// The text sheet adds the `palt` advance changes of the left glyph to the pair kerning.
    pub palt_in_kern: bool,
    /// Features the waterfall and text sheets shape with, beyond the shaper's defaults for the
    /// script: tag and value (0 off, 1 on, higher an alternate).
    pub shape_features: Vec<([u8; 4], u32)>,
    /// The BCP 47 language of waterfall and text sheets, which picks the font's language system.
    pub language: Option<String>,
    /// Runs the text sheet sets in place of its `text` when not empty, each with its own size,
    /// features and language.
    pub runs: Vec<TextRun>,
    /// The compiled fonts runs name by index ([`TextRun::font`]), each at its default location;
    /// at most [`MAX_RUN_FONTS`].
    pub run_fonts: Vec<Vec<u8>>,
    /// One group of glyph names per page group, in order; a group starts on a new page. Replaces
    /// `glyphs` when not empty.
    pub page_groups: Vec<Vec<String>>,
    /// Decimal places of the path data in an SVG proof, at most [`MAX_PRECISION`]; `None` is
    /// three. The other formats do not read it.
    pub precision: Option<u8>,
    /// What the pages with one glyph each show.
    pub glyph_page: GlyphPage,
    /// Drawings those pages show in place of the compiled outlines.
    pub drawings: Vec<GlyphDrawing>,
    /// A font whose glyphs the PDF draws labels and titles with, as outlines; `None` sets them as
    /// text in Helvetica.
    pub label_font: Option<Vec<u8>>,
    /// The stems of [`Sheet::ZoneGlyphs`].
    pub stems: Vec<GlyphStems>,
    /// The alignment zones of [`Sheet::ZoneGlyphs`], each from one height to another in font units.
    pub zones: Vec<[f64; 2]>,
    /// The waterfall sets each line of the text once at each size, cut at the margin, in place of going on in further
    /// rows of all sizes.
    pub one_line: bool,
}

impl Default for ProofOptions {
    fn default() -> Self {
        Self {
            format: ProofFormat::Svg,
            sheets: vec![Sheet::GlyphGrid],
            glyphs: Vec::new(),
            page_size: [612.0, 792.0],
            sizes: vec![72.0],
            location: Vec::new(),
            glyphs_per_page: None,
            baseline: None,
            baseline_from_base: false,
            black: false,
            metrics: None,
            hint_groups: Vec::new(),
            show: Vec::new(),
            hide: Vec::new(),
            settings: Vec::new(),
            panels: Vec::new(),
            header: true,
            foot: None,
            margins: None,
            scale: None,
            cmap_subtables: false,
            decimal_codes: false,
            glyph_notes: Vec::new(),
            units: None,
            fit_bbox: None,
            vertical: false,
            palt_in_kern: true,
            shape_features: Vec::new(),
            language: None,
            runs: Vec::new(),
            run_fonts: Vec::new(),
            page_groups: Vec::new(),
            precision: None,
            glyph_page: GlyphPage::default(),
            drawings: Vec::new(),
            label_font: None,
            stems: Vec::new(),
            zones: Vec::new(),
            one_line: false,
        }
    }
}

/// The written proof: one file for HTML and PDF, one per page for SVG.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Proof {
    pub files: Vec<Vec<u8>>,
    pub pages: usize,
}

/// Why a proof was not made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProofError {
    /// The format's package has not landed yet.
    #[error("{0} proofs are not built yet")]
    NotBuilt(&'static str),
    /// The options ask for more than the limits allow, or name glyphs the font lacks.
    #[error("{0}")]
    BadOptions(String),
    /// The font could not be read.
    #[error(transparent)]
    Tables(#[from] glyphcraft_tables::TablesError),
}

/// Makes the proof of the compiled font `bytes` (face `face` of a collection).
pub fn proof(bytes: &[u8], face: u32, options: &ProofOptions) -> Result<Proof, ProofError> {
    proof_set(&[bytes], face, options)
}

/// Makes the proof of a font set: the [`Sheet::Compare`] sheet shows every font of `fonts`, the
/// other sheets and the HTML specimen show the first.
pub fn proof_set(fonts: &[&[u8]], face: u32, options: &ProofOptions) -> Result<Proof, ProofError> {
    make(fonts, face, options, None)
}

/// [`proof`] as a PDF whose filled glyphs have the colors `colors` gives; the runs with a font of their own
/// ([`TextRun::font`]) stay black, and so do the outline pages. The other formats are refused.
pub fn proof_in_color(bytes: &[u8], face: u32, options: &ProofOptions, colors: &mut dyn Colors) -> Result<Proof, ProofError> {
    if options.format != ProofFormat::Pdf {
        return Err(ProofError::BadOptions("only a PDF proof shows glyphs in color".into()));
    }
    make(&[bytes], face, options, Some(colors))
}

fn make(fonts: &[&[u8]], face: u32, options: &ProofOptions, colors: Option<&mut dyn Colors>) -> Result<Proof, ProofError> {
    if fonts.is_empty() || fonts.len() > MAX_SET_FONTS {
        return Err(ProofError::BadOptions(format!("a proof takes from 1 to {MAX_SET_FONTS} fonts")));
    }
    let mut loaded = Vec::with_capacity(fonts.len());
    for bytes in fonts {
        loaded.push(font::load(bytes, face)?);
    }
    let mut locations = Vec::with_capacity(loaded.len());
    for l in &loaded {
        locations.push(font::location(&font::font_ref(&l.sfnt)?, &options.location)?);
    }
    let mut faces = Vec::with_capacity(loaded.len());
    for (l, location) in loaded.iter().zip(&locations) {
        let mut face = font::Face::new(font::font_ref(&l.sfnt)?, location)?;
        if let Some(scale) = options.scale {
            if !scale.iter().all(|s| s.is_finite() && (MIN_SCALE..=MAX_SCALE).contains(s)) {
                return Err(ProofError::BadOptions(format!("scale must be from {MIN_SCALE} to {MAX_SCALE}")));
            }
            face.scale = scale;
        }
        face.sfnt = &l.sfnt;
        face.user_location = options.location.clone();
        faces.push(face);
    }
    let (Some(first), Some(face)) = (loaded.first(), faces.first()) else {
        return Err(ProofError::BadOptions("a proof needs a font".into()));
    };
    let gids = face.resolve(&options.glyphs)?;
    match options.format {
        ProofFormat::Html => Ok(Proof { files: vec![html::write(face, &gids, options, &first.embed, first.container)?], pages: 1 }),
        ProofFormat::Svg => {
            let decimals = options.precision.unwrap_or(text::DECIMALS);
            if decimals > MAX_PRECISION {
                return Err(ProofError::BadOptions(format!("precision is from 0 to {MAX_PRECISION}")));
            }
            let doc = page::layout(&faces, &gids, options, Some(embedded(first.embed.clone(), first.container, options)))?;
            let files = svg::write_rounded(&doc, decimals);
            Ok(Proof { pages: files.len(), files })
        }
        // The PDF draws waterfall text as outlines, so it embeds no font.
        ProofFormat::Pdf => {
            let doc = page::layout(&faces, &gids, options, None)?;
            Ok(Proof { pages: doc.pages.len(), files: vec![pdf::write(&doc, Some(face), Some(&shape::Shaper::new(face, options, false)), colors)?] })
        }
    }
}

fn embedded(bytes: Vec<u8>, container: font::Container, options: &ProofOptions) -> page::Embedded {
    let variation = options.location.iter().map(|(tag, v)| (String::from_utf8_lossy(tag).into_owned(), *v)).collect();
    let features = options.shape_features.iter().map(|(tag, v)| (String::from_utf8_lossy(tag).into_owned(), *v)).collect();
    page::Embedded { bytes, container, variation, features, language: options.language.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn junk_is_an_error_in_every_format() {
        for format in [ProofFormat::Svg, ProofFormat::Html, ProofFormat::Pdf] {
            let options = ProofOptions { format, ..ProofOptions::default() };
            assert!(proof(b"not a font at all", 0, &options).is_err());
        }
    }
}
