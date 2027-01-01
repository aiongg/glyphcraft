//! Compiled fonts read into the source model (L3): `file.open` on a `.ttf`, `.otf`, collection,
//! WOFF or WOFF2 file, and on a Type 1 font or bare CFF font program ([`type1`], [`bare_cff`]).
//!
//! Opening a compiled font is a reconstruction, not a load (`open.compiledIsLossy`): the result is
//! a document with the outlines, advance widths, code points, glyph names, vertical metrics and
//! names of the font. A static font opens with one master; a variable font (one with `fvar`)
//! opens with its axes and the mappings across them ([`cross_axis`]), masters, intermediate layers and named instances ([`variable`]), and the `GSUB` feature variations that switch glyphs as alternate layers ([`feature_variations`]). TrueType outlines stay quadratic and composite glyphs stay
//! components (`open.truetypeKeepsQuadratic`, `open.truetypeKeepsComponents`); CFF outlines come
//! back cubic, with the fractions of a unit their charstrings hold in a static font and in whole
//! units in a variable one. Pair kerning and kerning groups come back from the GPOS `kern` feature
//! (`gpos_kern`), mark, mark-to-mark and cursive attachment as anchors (`anchors`), and the rest
//! of the layout comes back as feature code ([`fea`]). Hinting comes back too: CFF stems, zones and stems ([`cff_hints`]), and
//! TrueType `cvt `, `fpgm`, `prep`, `gasp` and glyph programs ([`tt_hints`]). Colour palettes and
//! `COLR` glyphs come back as the `Color Palettes` parameter and colour layers ([`color`]), and
//! `EBLC`/`EBDT` (or `bloc`/`bdat`) bitmaps as the font's bitmap strikes ([`strikes`]). `MATH` comes back as
//! math data in user data and anchors ([`math`]), `meta` as the `meta Table` parameter ([`meta`]). Every other table is
//! not read, and [`Decompiled::warnings`] lists them. The glyph order is recorded in a `glyphOrder` custom parameter, so a later export keeps
//! the glyph ids (`open.recordsGlyphOrder`).
//!
//! Input is untrusted: every offset and size is checked, WOFF and WOFF2 data is decompressed only up
//! to the size its header states and at most [`MAX_SFNT`], and nothing here panics.
#![forbid(unsafe_code)]

/// The container crate, for callers that wrap fonts as well as open them.
pub use glyphcraft_container as container;
pub use glyphcraft_container::woff::WoffTable;
pub use glyphcraft_container::woff2::Woff2Directory;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod anchors;
pub mod bare_cff;
mod bitmap;
mod cbdt;
pub mod cff_hints;
pub mod charstrings;
pub mod cid;
pub mod color;
mod composite;
pub mod cross_axis;
pub mod fea;
pub mod feature_variations;
mod gpos_kern;
pub mod info;
mod kern_table;
pub mod math;
pub mod meta;
mod peaks;
mod sbix;
mod smooth;
pub mod strikes;
mod svg;
pub mod tt_hints;
pub mod type1;
pub mod variable;
mod vertical;
pub use anchors::MAX_ANCHOR_RULES;
pub use gpos_kern::{LegacyPairs, MAX_CLASS_RECORDS, MAX_KERN_PAIRS, legacy_pairs};

use glyphcraft_model::plist::{Array, Dict, Layout, Number, Str, Value};
use glyphcraft_model::{
    Component, Defs, Family, Font, Glyph, GlyphTable, Keyed, Layer, MAX_NAME_LEN, Master, MetricDef, MetricValue, Node, NodeKind, Params, Path,
    Shape, Source, SourceFormat, Transform, metric,
};
use skrifa::MetadataProvider;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::prelude::{LocationRef, Size};
use skrifa::raw::tables::glyf::Glyph as RawGlyph;
use skrifa::raw::types::{GlyphId, Tag};
use skrifa::raw::{FileRef, FontRef, TableProvider};
use skrifa::string::{LocalizedString, StringId};

/// Largest uncompressed font accepted, in bytes (WOFF and WOFF2 data is decompressed up to this).
pub use glyphcraft_container::MAX_SFNT;

#[derive(Debug, thiserror::Error)]
pub enum DecompileError {
    #[error("not a font this build can read: {0}")]
    Unreadable(String),
    #[error("the file is a collection of {count} fonts; choose one with `face` (0 to {last})", last = count.saturating_sub(1))]
    ChooseFace { count: u32 },
    #[error("the collection has no font number {face}")]
    NoSuchFace { face: u32 },
    #[error(transparent)]
    Model(#[from] glyphcraft_model::ModelError),
    /// A function whose package has not been written yet.
    #[error("{0} is not available yet")]
    NotYetImplemented(&'static str),
}

fn container(e: glyphcraft_container::Error) -> DecompileError {
    DecompileError::Unreadable(e.to_string())
}

/// The table directory of a WOFF 1 file, in directory order.
pub fn woff_directory(woff: &[u8]) -> Result<Vec<WoffTable>, DecompileError> {
    glyphcraft_container::woff::directory(woff).map_err(container)
}

/// The sfnt a WOFF 1 file wraps (`glyphcraft_container::woff::decode`).
pub fn woff_to_sfnt(woff: &[u8]) -> Result<Vec<u8>, DecompileError> {
    glyphcraft_container::woff::decode(woff).map(|u| u.sfnt).map_err(container)
}

/// The header and table directory of a WOFF2 file.
pub fn woff2_directory(woff2: &[u8]) -> Result<Woff2Directory, DecompileError> {
    glyphcraft_container::woff2::directory(woff2).map_err(container)
}

/// The sfnt (or collection) inside `bytes`: WOFF and WOFF2 files are unwrapped, anything else is
/// returned as it is (`glyphcraft_container::to_sfnt`).
pub fn to_sfnt(bytes: &[u8]) -> Result<std::borrow::Cow<'_, [u8]>, DecompileError> {
    glyphcraft_container::to_sfnt(bytes).map_err(container)
}

/// A document read from a compiled font, and what was left out.
pub struct Decompiled {
    pub font: Font,
    pub warnings: Vec<String>,
    /// The image files the font's layers refer to (colour bitmaps of `sbix` and `CBDT`, files made from the `SVG ` table), by the
    /// stored path in each layer's image. A document that keeps the font serves them from an
    /// asset store; saving the font to a source format writes them beside it.
    pub assets: glyphcraft_color::MemoryAssets,
    /// `None` when the font has no layout tables, or they don't go with its glyphs.
    pub layout: Option<ReadLayout>,
}

/// What the layout tables of the compiled font have to do with the document made from it.
#[derive(Clone, Debug, Default)]
pub struct ReadLayout {
    /// The names the glyphs had when the tables were read, by glyph id. Some may have left the document since.
    pub names: Vec<String>,
    /// The `GPOS` lookups the document's kerning and anchors give back.
    pub given_back: Vec<u16>,
}

/// The kind of compiled font `bytes` holds, from its first bytes; `None` for anything else.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if type1::is_type1(bytes) {
        return Some("Type 1");
    }
    if bare_cff::is_bare_cff(bytes) {
        return Some("bare CFF");
    }
    match bytes.get(..4)? {
        [0, 1, 0, 0] | b"true" => Some("TrueType"),
        b"OTTO" => Some("OpenType (CFF)"),
        b"ttcf" => Some("collection"),
        b"wOFF" => Some("WOFF"),
        b"wOF2" => Some("WOFF2"),
        _ => None,
    }
}

/// Reads a compiled font (a Type 1 font and a bare CFF font program too). `face` chooses a
/// member of a collection. TrueType contours run as in the font, outer ones clockwise; the engine
/// turns them round when it opens the font as a document.
pub fn decompile(bytes: &[u8], face: Option<u32>) -> Result<Decompiled, DecompileError> {
    if type1::is_type1(bytes) {
        return type1::decompile_type1(bytes).map(smoothed);
    }
    if bare_cff::is_bare_cff(bytes) {
        return bare_cff::decompile_cff(bytes).map(smoothed);
    }
    let unwrapped = to_sfnt(bytes)?;
    let bytes = unwrapped.as_ref();
    let bad = |e: skrifa::raw::ReadError| DecompileError::Unreadable(e.to_string());
    let font = match FileRef::new(bytes).map_err(bad)? {
        FileRef::Font(f) => f,
        FileRef::Collection(c) => {
            let count = c.len();
            // A collection of one font needs no choice.
            let face = face.or((count == 1).then_some(0)).ok_or(DecompileError::ChooseFace { count })?;
            c.get(face).map_err(|_| DecompileError::NoSuchFace { face })?
        }
    };
    let mut d = variable::read_any(&font)?;
    // Before anything that adds or removes glyphs: `MATH` names glyphs by their place in the font.
    math::import(&font, &mut d);
    meta::import(&font, &mut d);
    // Glyphs leave the document only after everything that reads the font by glyph id: the
    // bitmaps, the feature code and the anchors.
    let mut layer_glyphs = color::import(&font, &mut d);
    strikes::import(&font, &mut d);
    // The plan is made before the feature code, which leaves out what it turns into layers, and
    // carried out after it.
    let mut alternates = feature_variations::plan(&font, &d);
    fea::import(&font, &mut d, &mut alternates, &mut layer_glyphs);
    feature_variations::apply(alternates, &mut d);
    color::remove_layer_glyphs(&mut d.font, &layer_glyphs);
    anchors::keep_mark_widths(&mut d.font);
    Ok(smoothed(d))
}

fn smoothed(mut d: Decompiled) -> Decompiled {
    smooth::mark(&mut d.font);
    d
}

/// Reads the glyphs, names and metrics of the static font `sfnt` (one font, not in WOFF), without
/// its layout, colour, bitmap and `MATH` tables: glyph `i` of the result is glyph `i` of the font,
/// and the nodes of a TrueType glyph's paths are its points, in order. For tools that work on a
/// compiled font's own outlines and write it back; [`decompile`] opens a font for editing.
pub fn decompile_glyphs(sfnt: &[u8]) -> Result<Decompiled, DecompileError> {
    let font = FontRef::new(sfnt).map_err(|e| DecompileError::Unreadable(e.to_string()))?;
    read(&font)
}

/// The first of `ids` with an English string, else the first with any string: a typographic family
/// name that only another language has does not stand for the English family name.
fn english(font: &FontRef, ids: &[StringId]) -> Option<String> {
    let text = |s: Option<LocalizedString>| s.map(|s| s.to_string()).filter(|s| !s.trim().is_empty());
    let english = |s: &LocalizedString| s.language().is_some_and(|l| l.starts_with("en"));
    ids.iter()
        .find_map(|id| text(font.localized_strings(*id).find(english)))
        .or_else(|| ids.iter().find_map(|id| text(font.localized_strings(*id).next())))
}

/// A name the model accepts: control characters removed, at most [`MAX_NAME_LEN`] bytes.
fn clean_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > MAX_NAME_LEN {
            break;
        }
        out.push(c);
    }
    out
}

/// Bytes kept free for a `.N` suffix when a long name repeats: a dot and up to seven digits.
const SUFFIX_ROOM: usize = 8;

/// Makes glyph names unique: a repeated name gets `.1`, `.2`… The number search for one stem
/// continues where it stopped, so every repeat costs a bounded number of tries, and a stem too
/// long for its suffix is cut so the name stays within [`MAX_NAME_LEN`].
#[derive(Default)]
pub(crate) struct UniqueNames {
    seen: HashSet<String>,
    next: HashMap<String, usize>,
}

impl UniqueNames {
    /// `base` if it is new, else the first free `{stem}.{n}`.
    pub fn add(&mut self, base: String) -> String {
        if self.seen.insert(base.clone()) {
            return base;
        }
        // Long names share one stem, cut at a fixed length, so two names that differ only past
        // the cut draw numbers from the same counter.
        let stem = if base.len() + SUFFIX_ROOM > MAX_NAME_LEN { cut(&base, MAX_NAME_LEN - SUFFIX_ROOM).to_string() } else { base };
        let n = self.next.entry(stem.clone()).or_insert(1);
        loop {
            let suffix = format!(".{n}");
            let name = format!("{}{suffix}", cut(&stem, MAX_NAME_LEN.saturating_sub(suffix.len())));
            *n += 1;
            if self.seen.insert(name.clone()) {
                return name;
            }
        }
    }
}

/// The longest prefix of `s` of at most `max` bytes that ends on a character boundary.
fn cut(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    s.get(..end).unwrap_or_default()
}

const MASTER: &str = "m01";
/// The name of glyph 0.
const NOTDEF: &str = ".notdef";
/// The parameter that writes a legacy `kern` table beside `GPOS` (`glyphcraft_compile::kern_table`).
const EXPORT_KERN_TABLE: &str = "Export kern Table";

fn read(font: &FontRef) -> Result<Decompiled, DecompileError> {
    let mut warnings = Vec::new();
    let head = font.head().map_err(|e| DecompileError::Unreadable(format!("no readable head table: {e}")))?;
    let units_per_em = head.units_per_em();
    let metrics = font.metrics(Size::unscaled(), LocationRef::default());
    let glyph_metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let count = u32::from(font.maxp().map(|m| m.num_glyphs()).unwrap_or(0));
    if font.fvar().is_ok() {
        warnings.push("a variable font: only its default instance was read".to_string());
    }

    // Names, made unique where the font repeats one. Glyph 0 is the `.notdef` of a font that stores no name for it; under
    // another name a compile would add a second one, one glyph too many for a font that is full.
    let names = font.glyph_names();
    let mut unique = UniqueNames::default();
    let mut glyph_names = Vec::with_capacity(count as usize);
    for gid in 0..count {
        let name = names.get(GlyphId::new(gid)).filter(|n| gid > 0 || !n.is_synthesized());
        let base = name.map(|n| clean_name(n.as_str())).filter(|n| !n.trim().is_empty());
        glyph_names.push(unique.add(base.unwrap_or_else(|| if gid == 0 { NOTDEF.to_string() } else { format!("glyph{gid:05}") })));
    }

    let mut unicodes: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (cp, gid) in font.charmap().mappings() {
        unicodes.entry(gid.to_u32()).or_default().push(cp);
    }

    let (typo_ascender, typo_descender) =
        font.os2().ok().map_or((metrics.ascent, metrics.descent), |o| (f32::from(o.s_typo_ascender()), f32::from(o.s_typo_descender())));
    let vertical = vertical::Vertical::new(font, f64::from(typo_ascender), f64::from(typo_descender));
    let mut recovered = gpos_kern::read(font, &glyph_names, MASTER, &mut warnings);
    let gpos_kerning = !recovered.kerning.is_empty();
    // Shapers use the legacy table only when GPOS has no `kern` feature, whatever that feature holds.
    let legacy_kern = !gpos_kern::has_feature(font) && kern_table::read(font, &glyph_names, MASTER, &mut recovered.kerning, &mut warnings);

    charstrings::check(font, &[&[]], charstrings::MAX_CHARSTRING_WORK)?;
    let glyf = font.glyf().ok().zip(font.loca(None).ok());
    let outlines = font.outline_glyphs();
    // Every master of a variable font is read in whole units, the default one too.
    let postscript = charstrings::Outlines::new(font, units_per_em, font.fvar().is_ok());
    let mut skipped_anchored = 0usize;
    let mut points = glyf.as_ref().map(|(glyf, loca)| composite::Points::new(glyf, loca));
    let mut glyphs = Vec::with_capacity(glyph_names.len());
    for (gid, name) in (0..count).zip(&glyph_names) {
        let id = GlyphId::new(gid);
        let mut layer = Layer::new(MASTER, f64::from(glyph_metrics.advance_width(id).unwrap_or(0.0)));
        if let Some(v) = &vertical {
            let top = glyph_metrics.bounds(id).map_or(0.0, |b| f64::from(b.y_max).ceil());
            v.read_glyph(gid, top, &mut layer);
        }
        match &glyf {
            Some((glyf, loca)) => match loca.get(id, glyf) {
                Some(skrifa::raw::tables::loca::LocaGlyph::Glyph(RawGlyph::Simple(s))) => {
                    let points: Vec<_> = s.points().collect();
                    let mut start = 0usize;
                    for end in s.end_pts_of_contours() {
                        let end = usize::from(end.get());
                        if let Some(contour) = points.get(start..=end) {
                            layer.shapes.push(Shape::Path(truetype_contour(contour)));
                        }
                        start = end + 1;
                    }
                }
                Some(skrifa::raw::tables::loca::LocaGlyph::Glyph(RawGlyph::Composite(c))) => {
                    let offsets = points.as_mut().and_then(|points| points.offsets(id, &c)).unwrap_or_default();
                    for (comp, at) in c.components().zip(offsets) {
                        let Some((x, y)) = at else {
                            skipped_anchored += 1;
                            continue;
                        };
                        let Some(base) = glyph_names.get(comp.glyph.to_u32() as usize) else { continue };
                        let t = comp.transform;
                        let m = [t.xx.to_f64(), t.yx.to_f64(), t.xy.to_f64(), t.yy.to_f64(), x, y];
                        layer.shapes.push(Shape::Component(Component {
                            id: Default::default(),
                            glyph: base.clone(),
                            transform: Transform::Matrix(m),
                            info: Default::default(),
                            extra: Default::default(),
                        }));
                    }
                }
                _ => {}
            },
            None => {
                if let Some(paths) = postscript.as_ref().and_then(|p| p.draw(id, &[])) {
                    layer.shapes.extend(paths.into_iter().map(Shape::Path));
                } else if let Some(outline) = outlines.get(id) {
                    let mut pen = CubicPen::default();
                    if outline.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).is_ok() {
                        layer.shapes.extend(pen.finish().into_iter().map(Shape::Path));
                    }
                }
            }
        }
        // A contour the model cannot draw (a broken font) is left out rather than refusing the font.
        layer.shapes.retain(|s| !matches!(s, Shape::Path(p) if p.to_bez().is_err()));
        let mut g = Glyph::new(name.clone());
        g.unicodes = unicodes.remove(&gid).unwrap_or_default();
        g.kern_groups = recovered.groups.get_mut(gid as usize).map(std::mem::take).unwrap_or_default();
        g.layers.push(layer);
        glyphs.push(Arc::new(g));
    }
    if skipped_anchored > 0 {
        warnings.push(format!("components placed by point matching, whose points cannot be found, were left out ({skipped_anchored})"));
    }

    let family_name = english(font, &[StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME]).map(|s| clean_name(&s)).unwrap_or_default();
    let style =
        english(font, &[StringId::TYPOGRAPHIC_SUBFAMILY_NAME, StringId::SUBFAMILY_NAME]).map(|s| clean_name(&s)).unwrap_or_else(|| "Regular".into());
    let mut defs = vec![
        MetricDef::new(metric::ASCENDER),
        MetricDef::new(metric::CAP_HEIGHT),
        MetricDef::new(metric::X_HEIGHT),
        MetricDef::new(metric::BASELINE),
        MetricDef::new(metric::DESCENDER),
    ];
    // The typographic ascender and descender are the source's own in fonts that fontc and ufo2ft
    // build (hhea adds the line gap to the ascender there); without OS/2, the line metrics.
    let (ascent, descent) =
        font.os2().ok().map_or((metrics.ascent, metrics.descent), |o| (f32::from(o.s_typo_ascender()), f32::from(o.s_typo_descender())));
    let mut values = [ascent, metrics.cap_height.unwrap_or(0.0), metrics.x_height.unwrap_or(0.0), 0.0, descent]
        .map(|v| MetricValue { pos: f64::from(v), over: 0.0 })
        .to_vec();
    if metrics.italic_angle != 0.0 {
        defs.push(MetricDef::new(metric::ITALIC_ANGLE));
        // `post` counts counter-clockwise; the metric is positive for a slant to the right. Five
        // decimals are what a 16.16 number holds.
        values.push(MetricValue { pos: -(f64::from(metrics.italic_angle) * 1e5).round() / 1e5, over: 0.0 });
    }
    let revision = head.font_revision().to_f64();
    // Whole thousandths, so 1.9999 is 2.000 and not 1.1000.
    let thousandths = (revision * 1000.0).round().max(0.0);
    let version_major = (thousandths / 1000.0).floor().min(f64::from(u16::MAX)) as u16;
    let version_minor = (thousandths % 1000.0) as u16;

    // The glyph order, as the reference records it for an opened binary.
    let mut extra = glyphcraft_model::Extra::new();
    let mut param = Dict::new();
    param.insert("name", Value::String("glyphOrder".into()));
    param.insert(
        "value",
        Value::Array(Array {
            items: glyph_names.iter().map(|n| Value::String(Str::new(n.as_str()))).collect(),
            layout: Layout::Multiline,
            ..Default::default()
        }),
    );
    extra.push(
        Family::Glyphs,
        "customParameters",
        Value::Array(Array { items: vec![Value::Dict(param)], layout: Layout::Multiline, ..Default::default() }),
    );

    let read_tables: Vec<&str> = ["head", "hhea", "hmtx", "maxp", "cmap", "name", "post", "OS/2", "glyf", "loca", "CFF "]
        .into_iter()
        // The masters of a font with axes are read from it elsewhere.
        .chain(font.fvar().is_err().then_some("CFF2"))
        .chain(tt_hints::TABLES.iter().copied())
        .chain(color::TABLES.iter().copied())
        .chain(strikes::TABLES.iter().copied())
        .chain(vertical::TABLES.iter().copied())
        .chain(math::TABLES.iter().copied())
        .chain(meta::TABLES.iter().copied())
        .chain(legacy_kern.then_some("kern"))
        .collect();
    let mut left_out: Vec<String> = font
        .table_directory
        .table_records()
        .iter()
        .map(|r| r.tag())
        .filter(|t| !read_tables.iter().any(|r| Tag::new_checked(r.as_bytes()).ok() == Some(*t)))
        .map(|t| t.to_string().trim_end().to_string())
        .map(|t| if t == "GPOS" && gpos_kerning { "GPOS (all but pair kerning)".to_string() } else { t })
        .collect();
    left_out.sort();
    if !left_out.is_empty() {
        warnings.push(format!("tables not read: {}", left_out.join(", ")));
    }

    let basics = info::Basics {
        family: &family_name,
        style: &style,
        major: version_major,
        minor: version_minor,
        measures: info::Basis {
            units_per_em: f64::from(units_per_em),
            ascender: f64::from(ascent),
            descender: f64::from(descent),
            x_height: f64::from(metrics.x_height.unwrap_or(0.0)),
            italic_angle: f64::from(metrics.italic_angle),
        },
    };
    let mut info = info::read(font, &basics, &mut warnings);
    let master_params = Params(info::style_flags(font, &basics).into_iter().collect());
    if let Some(v) = &vertical {
        v.read_params(Arc::make_mut(&mut info));
    }
    if legacy_kern && glyf.is_some() {
        // An export writes the kerning to GPOS, and to a kern table again only when asked to.
        Arc::make_mut(&mut info).params.set(EXPORT_KERN_TABLE, Value::Number(Number::int(1)));
    }
    let sfnt: &FontRef = font;
    let mut font = Font {
        source: Source { format: SourceFormat::Binary, truetype_outlines: glyf.is_some(), ..Default::default() },
        family_name,
        units_per_em,
        version_major,
        version_minor,
        axes: Default::default(),
        metrics: defs.into(),
        stems: Defs::default(),
        numbers: Defs::default(),
        masters: Arc::new(vec![Master {
            id: MASTER.into(),
            name: style,
            metric_values: Keyed::as_read(values),
            params: master_params,
            ..Default::default()
        }]),
        instances: Arc::default(),
        glyphs: GlyphTable::from_glyphs(glyphs),
        info,
        kerning: Arc::new(recovered.kerning),
        features: Arc::default(),
        groups: Arc::default(),
        display_strings: Arc::default(),
        note: String::new(),
        files: Arc::default(),
        bitmap_strikes: Arc::default(),
        scans: Arc::default(),
        extra: Arc::new(extra),
    };
    font.check()?;
    cff_hints::import(sfnt, &mut font, &mut warnings)?;
    tt_hints::import(sfnt, &mut font, &mut warnings)?;
    Ok(Decompiled { font, warnings, assets: Default::default(), layout: None })
}

/// A TrueType contour as nodes, quadratic segments kept: an on-curve point ends a quadratic
/// segment when an off-curve point comes before it (cyclically), a line otherwise.
fn truetype_contour(points: &[skrifa::raw::tables::glyf::CurvePoint]) -> Path {
    let n = points.len();
    let nodes = points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let prev_off = points.get((i + n - 1) % n).is_some_and(|q| !q.on_curve);
            let kind = match (p.on_curve, prev_off) {
                (false, _) => NodeKind::OffCurve,
                (true, true) => NodeKind::QCurve,
                (true, false) => NodeKind::Line,
            };
            Node::new(f64::from(p.x), f64::from(p.y), kind)
        })
        .collect();
    Path::new(true, nodes)
}

/// A segment drawn by a pen: its off-curve points, its end point, and the kind of that end.
type Segment = (Vec<(f64, f64)>, (f64, f64), NodeKind);

/// Collects cubic outlines from a pen into closed paths in the model's node convention: the node
/// a closing segment ends on is the first node, with that segment's off-curve nodes last.
#[derive(Default)]
struct CubicPen {
    paths: Vec<Path>,
    start: Option<(f64, f64)>,
    /// Segments since the move.
    segments: Vec<Segment>,
}

/// The path of one contour. `closes`: the last segment comes back to the start and closes the path
/// on it. `None` for a single point.
fn contour(start: (f64, f64), mut segments: Vec<Segment>, closes: bool) -> Option<Path> {
    let closing = if closes { segments.pop() } else { None };
    let first_kind = closing.as_ref().map_or(NodeKind::Line, |(_, _, k)| *k);
    let mut nodes = vec![Node::new(start.0, start.1, first_kind)];
    for (offs, end, kind) in segments {
        nodes.extend(offs.into_iter().map(|(x, y)| Node::new(x, y, NodeKind::OffCurve)));
        nodes.push(Node::new(end.0, end.1, kind));
    }
    if let Some((offs, _, _)) = closing {
        nodes.extend(offs.into_iter().map(|(x, y)| Node::new(x, y, NodeKind::OffCurve)));
    }
    (nodes.len() > 1).then(|| Path::new(true, nodes))
}

impl CubicPen {
    fn start_at(&mut self, x: f64, y: f64) {
        self.flush();
        self.start = Some((x, y));
    }

    fn line(&mut self, x: f64, y: f64) {
        self.segments.push((Vec::new(), (x, y), NodeKind::Line));
    }

    /// A cubic segment: its two off-curve points and its end.
    fn curve(&mut self, [x1, y1, x2, y2, x, y]: [f64; 6]) {
        self.segments.push((vec![(x1, y1), (x2, y2)], (x, y), NodeKind::Curve));
    }

    fn flush(&mut self) {
        let Some(start) = self.start.take() else { return };
        let segments = std::mem::take(&mut self.segments);
        let closes = segments.last().is_some_and(|(_, end, _)| *end == start);
        self.paths.extend(contour(start, segments, closes));
    }

    fn finish(mut self) -> Vec<Path> {
        self.flush();
        self.paths
    }
}

impl OutlinePen for CubicPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start_at(f64::from(x), f64::from(y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.line(f64::from(x), f64::from(y));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.segments.push((vec![(f64::from(cx0), f64::from(cy0))], (f64::from(x), f64::from(y)), NodeKind::QCurve));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.curve([cx0, cy0, cx1, cy1, x, y].map(f64::from));
    }
    fn close(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
mod hostile_tests;
#[cfg(test)]
mod info_tests;
#[cfg(test)]
mod tests;
