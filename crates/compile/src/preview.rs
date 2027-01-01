//! The layout-only font Edit View and Text Preview shape with (M8.19;
//! `docs/plans/M8.md` § 3, The preview font).
//!
//! Rows: `features.menuNeedsCompile` (the font the menu lists), `features.previewScope`,
//! `text.shaping`, `textPreview.shaping`.
//!
//! The font holds `head`, `maxp`, `cmap`, `hhea`, `hmtx`, `GDEF`, `GSUB`, `GPOS` (for
//! [`PreviewKind::Full`]) and `post`, built for one master. Glyphs without a code point get a
//! private-use code point of plane 15 or 16, kept in [`PreviewFont::private_use`] beside the
//! font, not in its `cmap`; `glyphcraft_shaping` reads them from there.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use glyphcraft_fea::{FeatureSummary, LookupOrigin};
use glyphcraft_features::params::apply_instance_params;
use glyphcraft_features::{EntryDiagnostic, stored_place};
use glyphcraft_model::{Font, Resolved, ResolvedGlyph, Target};
use write_fonts::FontBuilder;
use write_fonts::tables::head::Head;
use write_fonts::tables::hhea::Hhea;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::post::Post;
use write_fonts::types::{GlyphId, Tag, UfWord, Version16Dot16};

use crate::automatic::Written;
use crate::layout::{LayoutInput, LayoutOptions, LayoutTables, writes_anew};
use crate::{CompileError, Options};

/// First private-use code point of plane 15.
pub const PLANE_15_START: u32 = 0xF_0000;
/// Last private-use code point of plane 15.
pub const PLANE_15_END: u32 = 0xF_FFFD;
/// First private-use code point of plane 16.
pub const PLANE_16_START: u32 = 0x10_0000;
/// Last private-use code point of plane 16.
pub const PLANE_16_END: u32 = 0x10_FFFD;

/// Which layout tables the preview font has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreviewKind {
    /// `GSUB` only: Edit View, which positions with live kerning and anchors.
    GsubOnly,
    /// `GSUB` and `GPOS`, generated kerning and marks included: Text Preview.
    Full,
}

/// A compiled preview font.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewFont {
    pub bytes: Vec<u8>,
    /// The master it was built for.
    pub master: String,
    pub kind: PreviewKind,
    /// Glyph names in glyph-id order, `.notdef` first.
    pub glyph_order: Vec<String>,
    /// (private-use code point, glyph id) for each glyph without a code point.
    pub private_use: Vec<(u32, u16)>,
    /// The features of its `GSUB` and `GPOS`, for the Features menu.
    pub features: Vec<FeatureSummary>,
    /// The `GPOS` lookups that come from the kerning table and the cursive anchors, not from the code.
    pub generated: Vec<u16>,
    /// The compiler's warnings, mapped to the entries.
    pub diagnostics: Vec<EntryDiagnostic>,
}

/// The private-use code point given to the `index`-th unencoded glyph: plane 15 first, then
/// plane 16; `None` past both (131,068 glyphs, more than a font holds).
pub fn private_use_code_point(index: usize) -> Option<u32> {
    let index = u32::try_from(index).ok()?;
    let plane15 = PLANE_15_END - PLANE_15_START + 1;
    if index < plane15 {
        return Some(PLANE_15_START + index);
    }
    let rest = index - plane15;
    (rest <= PLANE_16_END - PLANE_16_START).then(|| PLANE_16_START + rest)
}

/// Builds the preview font of `master` with the default options: no glyph database of the
/// session, no folder for included files. Feature-code errors come back as
/// [`CompileError::Features`].
pub fn layout_font(font: &Font, master: &str, kind: PreviewKind) -> Result<PreviewFont, CompileError> {
    layout_font_with(font, master, kind, &Options::default())
}

/// Builds the preview font of `master`. Of `options`, the glyph database, the folder included
/// files are read from, the include check and the feature axes are used.
///
/// The glyphs go through the stages an export runs before its outlines (glyph data, export
/// parameters, preflight, the final order), so the preview font has the exported glyph set and
/// order; of a font with more glyphs than one compiled font holds it has those that shaping can change or move
/// ([`glyphcraft_features::large`]). The automatic feature code is written anew where an export does ([`crate::automatic`]), and
/// the diagnostics are placed in the entries as stored. The code is compiled with the generated
/// kerning and marks for [`PreviewKind::Full`] and their `GDEF` classes for both kinds (the classes
/// decide which glyphs a lookup skips).
pub fn layout_font_with(font: &Font, master: &str, kind: PreviewKind, options: &Options) -> Result<PreviewFont, CompileError> {
    font.master(master)?;
    let stages = Stages::run(font, &Target::Master(master.to_string()), options, kind == PreviewKind::Full)?;
    stages.font(master, kind)
}

/// Builds the `GSUB`-only preview font of the static instance at `instance`, as the previews shape
/// with: the features its parameters replace, rename or remove, and the glyphs it leaves out or
/// swaps, are as in the exported instance. Options as for [`layout_font_with`];
/// [`PreviewFont::master`] is empty.
pub fn instance_layout_font(font: &Font, instance: usize, options: &Options) -> Result<PreviewFont, CompileError> {
    instance_layout_font_of(font, instance, PreviewKind::GsubOnly, options)
}

/// [`instance_layout_font`] of either kind: [`PreviewKind::Full`] adds the instance's `GPOS`,
/// its kerning and marks generated at the instance.
pub fn instance_layout_font_of(font: &Font, instance: usize, kind: PreviewKind, options: &Options) -> Result<PreviewFont, CompileError> {
    let stages = Stages::run(font, &Target::Instance(instance), options, kind == PreviewKind::Full)?;
    stages.font("", kind)
}

/// Both preview fonts of one master from one compile of its feature code, with what the code
/// itself declares: what `font.features.compile` keeps and Text Preview shapes with.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewBuild {
    /// `GSUB` and `GPOS`, generated kerning and marks included: Text Preview's font.
    pub full: Arc<PreviewFont>,
    /// The same font without `GPOS`: Edit View's font. Its `GSUB` and `GDEF` are those of
    /// [`PreviewBuild::full`].
    pub gsub_only: Arc<PreviewFont>,
    /// The features of the code: every `GSUB` feature, and the `GPOS` features the code declares
    /// (not the generated kerning, marks and optical bounds alone).
    pub code_features: Vec<FeatureSummary>,
    /// The compiler's warnings, mapped to the entries.
    pub diagnostics: Vec<EntryDiagnostic>,
}

/// Builds both preview fonts of `master` with one compile of the feature code, `GPOS` included,
/// so its diagnostics cover the whole code. Options as for [`layout_font_with`].
pub fn layout_fonts_with(font: &Font, master: &str, options: &Options) -> Result<PreviewBuild, CompileError> {
    font.master(master)?;
    let stages = Stages::run(font, &Target::Master(master.to_string()), options, true)?;
    let full = stages.font(master, PreviewKind::Full)?;
    let gsub_only = stages.font(master, PreviewKind::GsubOnly)?;
    let declared = &stages.layout.declared;
    let code_features = full.features.iter().filter(|f| f.table == glyphcraft_fea::LayoutTable::Gsub || declared.contains(&f.tag)).cloned().collect();
    Ok(PreviewBuild { diagnostics: full.diagnostics.clone(), code_features, full: Arc::new(full), gsub_only: Arc::new(gsub_only) })
}

/// The glyphs of one master or instance after the export's glyph stages, and its compiled layout tables.
pub(crate) struct Stages {
    pub resolved: Resolved,
    pub glyphs: Vec<ResolvedGlyph>,
    pub glyph_order: Vec<String>,
    pub layout: LayoutTables,
    pub edits: crate::export_params::ExportEdits,
    /// The source's filters changed its glyphs.
    pub source_filtered: bool,
    /// The automatic code written anew, with the glyphs it was written for; `None`: the code is as stored.
    pub automatic: Option<(Vec<String>, Arc<Written>)>,
}

/// The glyphs of `font` (its source filters applied) at `target` as the export has them before their
/// final order, with the font they come from. At a master itself they are its own drawings, also those that are left out.
pub(crate) struct Prepared<'a> {
    pub source: Cow<'a, Font>,
    pub resolved: Resolved,
    pub glyphs: Vec<ResolvedGlyph>,
    pub edits: crate::export_params::ExportEdits,
    pub options: Options,
}

impl<'a> Prepared<'a> {
    pub fn new(font: &'a Font, target: &Target, options: &Options, warnings: &mut Vec<String>) -> Result<Self, CompileError> {
        let (source, prepared) = match target {
            // Beside the letters as the master has them: a drawing that is left out counts, with its width and its anchors,
            // and one that is missing is not made up. An exported font has a style's instead ([`crate::not_drawn`]).
            Target::Master(_) => (Cow::Borrowed(font), crate::prepare_drawn(font, warnings)),
            Target::Instance(_) => crate::sources_at(font, target, options, warnings)?,
        };
        let mut resolved = crate::drawing::resolve(&prepared, target)?;
        let options = crate::with_instance_feature_axes(options, font, target).into_owned();
        crate::fill_glyph_data(&mut resolved, &options, warnings);
        crate::info::expand_tokens(Some(&*source), &mut resolved, warnings);
        let edits = crate::export_params::apply(Some(&*source), &mut resolved, warnings)?;
        let glyphs = crate::preflight::run(std::mem::take(&mut resolved.glyphs), warnings)?;
        Ok(Self { source, resolved, glyphs, edits, options })
    }
}

impl Stages {
    pub(crate) fn run(font: &Font, target: &Target, options: &Options, gpos: bool) -> Result<Self, CompileError> {
        Self::run_with(font, target, options, LayoutOptions { gpos, debug_lookups: gpos, ..Default::default() })
    }

    pub(crate) fn run_with(font: &Font, target: &Target, options: &Options, layout_options: LayoutOptions) -> Result<Self, CompileError> {
        // The automatic code is written here, where the last one written may still hold.
        let layout_options = LayoutOptions { regenerate_automatic: false, ..layout_options };
        font.check()?;
        let mut warnings = Vec::new();
        let filtered = crate::source_filters::apply(font, &mut warnings)?;
        let source_filtered = matches!(filtered, Cow::Owned(_));
        let Prepared { source, resolved, glyphs, edits, options } = Prepared::new(&filtered, target, options, &mut warnings)?;
        let mut glyphs = crate::order::ordered(glyphs, &resolved, crate::Flavour::TrueType, &mut warnings);
        crate::preflight::check_cmap(&glyphs)?;
        let data = crate::compile_glyph_data(&options);
        let automatic = data.as_ref().filter(|_| writes_anew(&source.features, resolved.format, &resolved.params)).and_then(|data| {
            let names: Vec<String> = glyphs.iter().map(|g| g.name.clone()).collect();
            // The font of a master is the document's own.
            let own = matches!(target, Target::Master(_)) && !source_filtered;
            let automatic = if own { options.automatic.clone() } else { options.automatic.aside() };
            let written = automatic.written(&source, data, Some(&names))?;
            Some((names, written))
        });
        let stored = Arc::clone(&source.features);
        let source = match &automatic {
            Some((_, written)) => Cow::Owned(Font { features: Arc::clone(&written.features), ..source.into_owned() }),
            None => source,
        };
        if glyphs.len() > crate::MAX_FONT_GLYPHS
            && let Some(shaped) = glyphcraft_features::large::shaped_with(&source, data.as_deref(), &source.features)
        {
            let sources = edits.source_names();
            glyphs.retain(|g| g.name == crate::order::NOTDEF || shaped.contains(*sources.get(g.name.as_str()).unwrap_or(&g.name.as_str())));
        }
        if glyphs.len() > crate::MAX_FONT_GLYPHS {
            return Err(CompileError::TooManyGlyphs(glyphs.len()));
        }
        let input = LayoutInput {
            font: Some(&*source),
            whole: None,
            data: data.as_deref(),
            resolved: &resolved,
            order: &glyphs,
            edits: &edits,
            first_name_id: if source.features.is_empty() { 256 } else { crate::info::first_free_name_id(&resolved, &options.style_name) },
            include_dir: options.feature_dir.as_deref(),
            include_check: options.include_check.as_ref(),
            include_texts: &options.include_texts,
            variable: None,
            feature_axes: options.feature_axes.as_ref(),
            alternates: &options.alternates,
            // Put together for the document's own font.
            assembled: Some(&options.assembled).filter(|_| matches!(target, Target::Master(_)) && !source_filtered),
        };
        let placed = |found: Vec<EntryDiagnostic>| -> Vec<EntryDiagnostic> {
            let Some((_, written)) = automatic.as_ref().filter(|_| !found.is_empty()) else { return found };
            let made = apply_instance_params(&written.features, &resolved.params);
            let made = made.as_ref().unwrap_or(written.features.as_ref());
            found.into_iter().map(|d| stored_place(&stored, made, d)).collect()
        };
        let mut layout = crate::layout::build(&input, &layout_options, &mut warnings).map_err(|e| match e {
            CompileError::Features(found) => CompileError::Features(placed(found)),
            e => e,
        })?;
        layout.diagnostics = placed(std::mem::take(&mut layout.diagnostics));
        let sources = edits.source_names();
        let glyph_order = glyphs.iter().map(|g| sources.get(g.name.as_str()).map_or_else(|| g.name.clone(), |s| (*s).to_string())).collect();
        Ok(Self { resolved, glyphs, glyph_order, layout, edits, source_filtered, automatic })
    }

    /// [`PreviewFont::generated`]: the lookups of these features without a place in the code.
    fn generated(&self) -> Vec<u16> {
        const FEATURES: [&[u8; 4]; 4] = [b"kern", b"dist", b"vkrn", b"curs"];
        let origins = self.layout.compiled.lookup_debug.as_ref().map_or(&[][..], |debug| debug.gpos.as_slice());
        let made = |origin: &LookupOrigin| {
            origin.place.is_none()
                && origin.name.is_none()
                && origin.feature.is_some_and(|(_, _, tag)| FEATURES.iter().any(|known| tag.to_be_bytes() == **known))
        };
        (0..=u16::MAX).zip(origins).filter(|(_, origin)| made(origin)).map(|(index, _)| index).collect()
    }

    /// The preview font of `kind`. A `GsubOnly` font lists its `GSUB` features only.
    pub(crate) fn font(&self, master: &str, kind: PreviewKind) -> Result<PreviewFont, CompileError> {
        let (bytes, private_use) = tables(&self.resolved, &self.glyphs, kind, &self.layout)?;
        let features = self
            .layout
            .compiled
            .features
            .iter()
            .filter(|f| kind == PreviewKind::Full || f.table == glyphcraft_fea::LayoutTable::Gsub)
            .cloned()
            .collect();
        Ok(PreviewFont {
            bytes,
            master: master.to_string(),
            kind,
            glyph_order: self.glyph_order.clone(),
            private_use,
            features,
            generated: if kind == PreviewKind::Full { self.generated() } else { Vec::new() },
            diagnostics: self.layout.diagnostics.clone(),
        })
    }
}

fn table_error<E: std::fmt::Display>(table: &'static str) -> impl Fn(E) -> CompileError {
    move |e| CompileError::Table { table, message: e.to_string() }
}

/// The font file: the metrics tables a shaper reads, `cmap` with the glyphs' own code points
/// only, and the layout tables. Every glyph after `.notdef` without a code point gets the next
/// private-use code point no glyph has, returned beside the bytes.
/// The font's bytes and the private-use code points given to unencoded glyphs.
type PreviewBytes = (Vec<u8>, Vec<(u32, u16)>);

fn tables(resolved: &Resolved, glyphs: &[ResolvedGlyph], kind: PreviewKind, layout: &LayoutTables) -> Result<PreviewBytes, CompileError> {
    let count = u16::try_from(glyphs.len()).map_err(|_| CompileError::TooManyGlyphs(glyphs.len()))?;
    let mut mappings: Vec<(char, GlyphId)> = Vec::new();
    let mut code_points: BTreeSet<u32> = BTreeSet::new();
    for (gid, g) in (0..=u16::MAX).zip(glyphs) {
        for &cp in &g.unicodes {
            let Some(ch) = char::from_u32(cp) else { continue };
            if code_points.insert(cp) {
                mappings.push((ch, GlyphId::new(u32::from(gid))));
            }
        }
    }
    let mut private_use = Vec::new();
    let mut next = 0usize;
    for (gid, g) in (0..=u16::MAX).zip(glyphs).skip(1) {
        if g.unicodes.iter().any(|cp| char::from_u32(*cp).is_some()) {
            continue;
        }
        // `next` only grows, so all glyphs together try each private-use code point once.
        while let Some(cp) = private_use_code_point(next) {
            next += 1;
            if !code_points.contains(&cp) {
                private_use.push((cp, gid));
                break;
            }
        }
    }

    let metrics: Vec<LongMetric> = glyphs.iter().map(|g| LongMetric { advance: crate::u16_of(g.width), side_bearing: 0 }).collect();
    let advance_max = metrics.iter().map(|m| m.advance).max().unwrap_or(0);
    let mut builder = FontBuilder::new();
    let head = Head { units_per_em: resolved.units_per_em, ..Default::default() };
    let hhea = Hhea { advance_width_max: UfWord::new(advance_max), number_of_h_metrics: count, ..Default::default() };
    let maxp = Maxp { num_glyphs: count, ..Default::default() };
    let post = Post { version: Version16Dot16::VERSION_3_0, ..Default::default() };
    // A shaper reads every subtable it can hold.
    let cmap = crate::cmap::table(mappings, &mut Vec::new())?;
    builder.add_table(&head).map_err(table_error("head"))?;
    builder.add_table(&hhea).map_err(table_error("hhea"))?;
    builder.add_table(&maxp).map_err(table_error("maxp"))?;
    builder.add_table(&Hmtx::new(metrics, Vec::new())).map_err(table_error("hmtx"))?;
    builder.add_table(&cmap).map_err(table_error("cmap"))?;
    builder.add_table(&post).map_err(table_error("post"))?;
    let c = &layout.compiled;
    let gpos = if kind == PreviewKind::Full { c.gpos.as_deref() } else { None };
    for (tag, bytes) in [(b"GDEF", c.gdef.as_deref()), (b"GSUB", c.gsub.as_deref()), (b"GPOS", gpos)] {
        if let Some(bytes) = bytes {
            builder.add_raw(Tag::new(tag), bytes);
        }
    }
    Ok((builder.build(), private_use))
}

#[cfg(test)]
mod tests;
