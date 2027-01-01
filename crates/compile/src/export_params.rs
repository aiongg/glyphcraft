//! Export-time parameters of the compiler stage (`docs/plans/M7.md` § 3 › Export-time
//! parameters): Export Glyphs, Keep Glyphs, Remove Glyphs, Rename Glyphs, Reencode Glyphs and Use
//! Arabic Presentation Form Unicodes, read from the resolved parameters (export over master over
//! font) and applied to the resolved glyphs right after the glyph data is filled in.
//!
//! The order:
//! 1. Rename Glyphs swaps names: the glyph called `old` is exported as `new` and the other way
//!    round. Code points and production names stay with the names; the drawing, the export flag,
//!    the kerning and the components that use either glyph follow the glyph, as fontmake swaps
//!    them. A `new` the font lacks renames `old` alone, with a warning.
//! 2. Export Glyphs sets the export flag of the glyphs it matches.
//! 3. Keep Glyphs, then Remove Glyphs, clear the export flag (`.notdef` and `space` are always
//!    kept). A removed glyph that a kept composite uses is left to preflight, which decomposes it;
//!    with a Remove Glyphs entry `export=0`, components of glyphs that do not export are dropped
//!    instead, as the handbook describes that query.
//! 4. Reencode Glyphs sets code points; a code point it gives one glyph is taken from any other.
//! 5. Use Arabic Presentation Form Unicodes gives each exported glyph without code points the
//!    presentation-form code point the built-in glyph database records for its name
//!    ([`crate::arabic_forms`]), unless another glyph has it.
//!
//! The lists after Rename Glyphs name glyphs as they are exported: the handbook replaces a glyph
//! by renaming it and then removing the alternate that holds the old drawing, and fontmake
//! applies Remove Glyphs to the renamed font too. What changed is returned as [`ExportEdits`],
//! which the kerning writers read so that pairs follow renamed glyphs and leave removed ones out.
//!
//! Values that cannot be used are reported as warnings and skipped; the values were checked when
//! a command set them, but a file may hold anything. A list's name patterns and queries are tested
//! against every glyph, at most [`MAX_PATTERN_TESTS`] times per list. The engine's stage (Filter, PreFilter, Scale
//! to UPM, linked sources, Export Folder) runs before resolving, in `engine/src/export_steps.rs`.
//!
//! The parameters that change how the font is written rather than which glyphs it holds are read
//! here too, each where its stage needs it: [`curve_error`], [`post_type`], [`keeps_glyph_order`],
//! [`vertical_table`], [`fractional_coordinates`], [`Web`], [`automatic_disabled`],
//! [`without_opentype`] and [`warn_aat`]. Save as
//! TrueType and Webfont Formats choose the files of an instance, so the engine reads them.
//!
//! Rows: `Export Glyphs`, `Keep Glyphs`, `Remove Glyphs`, `Rename Glyphs`, `Reencode Glyphs`,
//! `Use Arabic Presentation Form Unicodes` (M7.9); `Post Table Type`, `Remove post names for
//! webfonts`, `Webfont Only`, `TrueType Curve Error`, `TrueType Keep GlyphOrder`, `Export vmtx
//! Table`, `Grid Spacing`, `DisableAllAutomaticBehaviour`, `fontInfo.grid.fractionalCff` (M2.10);
//! `Export OpenType`, `Export AAT`, `Export morx Table` (P12.files.15); `isFixedPitch`
//! ([`fixed_pitch`], P12.files.14).

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use glyphcraft_features::assemble::MORX_PREFIX;
use glyphcraft_fontinfo::glyphset::{Entry, FlagKey, GlyphFacts, GlyphList, GlyphPattern, KernSide, MetricsSide, ReencodeList, RenameList};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::param_names::FIXED_PITCH;
use glyphcraft_model::{Family, Features, Font, Glyph, Layer, NodeKind, PaletteEntry, Params, Resolved, ResolvedGlyph, Shape, Target, param_flag};

use crate::CompileError;
use crate::info::{float, int};

const EXPORT_GLYPHS: &str = "Export Glyphs";
const KEEP_GLYPHS: &str = "Keep Glyphs";
const REMOVE_GLYPHS: &str = "Remove Glyphs";
const RENAME_GLYPHS: &str = "Rename Glyphs";
const REENCODE_GLYPHS: &str = "Reencode Glyphs";
const ARABIC_FORMS: &str = "Use Arabic Presentation Form Unicodes";

const POST_TABLE_TYPE: &str = "Post Table Type";
const REMOVE_POST_NAMES: &str = "Remove post names for webfonts";
const WEBFONT_ONLY: &str = "Webfont Only";
const CURVE_ERROR: &str = "TrueType Curve Error";
const KEEP_GLYPH_ORDER: &str = "TrueType Keep GlyphOrder";
const EXPORT_VMTX: &str = "Export vmtx Table";
const GRID_SPACING: &str = "Grid Spacing";
const EXPORT_OPENTYPE: &str = "Export OpenType";
/// The number value that sets the advance of a fixed-pitch export.
const MONOSPACE_NUMBER: &str = ".monospace";
/// Both ask for a `morx` table, which no export builds.
const AAT_SWITCHES: [&str; 2] = ["Export AAT", "Export morx Table"];
/// The parameter that turns automatic export steps off ([`automatic_disabled`]).
pub const DISABLE_AUTOMATIC: &str = "DisableAllAutomaticBehaviour";

/// The name IDs Webfont Only leaves out: what describes the font to its owner, not to a browser
/// (copyright, trademark, manufacturer, designer, the URLs and the licence).
const WEBFONT_DROPPED_NAMES: [u16; 8] = [0, 7, 8, 9, 11, 12, 13, 14];
/// The `OS/2` embedding bits Webfont Only writes: restricted licence embedding.
const WEBFONT_FS_TYPE: u16 = 0x0002;

/// Glyphs Keep Glyphs never drops.
const ALWAYS_KEPT: [&str; 2] = [".notdef", "space"];

/// Most names one warning lists.
const MAX_NAMED: usize = 10;

/// Most pattern and query tests one list makes: its non-exact lines times the glyphs. Exact names
/// are looked up, so they do not count. Past the cap, the lines that fit are used and the rest are
/// skipped with a warning.
pub const MAX_PATTERN_TESTS: usize = 4_000_000;

/// What the export parameters changed in the resolved glyph set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExportEdits {
    /// Source glyph name → the name it is exported under (both directions of a swap are listed).
    pub renamed: BTreeMap<String, String>,
    /// Source glyph names left out of the export by Keep or Remove Glyphs.
    pub removed: BTreeSet<String>,
    /// Palette entries whose shapes `Remove Glyphs` `colorIndex=N` lines take out of the colour
    /// layers ([`crate::color::remove_palette_entries`]).
    pub removed_colors: BTreeSet<u16>,
}

impl ExportEdits {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.renamed.is_empty() && self.removed.is_empty() && self.removed_colors.is_empty()
    }

    /// The name `source` is exported under, or `None` when it was removed.
    pub fn exported_name<'a>(&'a self, source: &'a str) -> Option<&'a str> {
        if self.removed.contains(source) {
            return None;
        }
        Some(self.renamed.get(source).map_or(source, String::as_str))
    }

    /// These edits for a source already renamed ([`renamed_source`]): its names are the exported ones.
    pub(crate) fn after_renaming(self) -> Self {
        let removed = self.removed.iter().map(|name| self.renamed.get(name).unwrap_or(name).clone()).collect();
        Self { renamed: BTreeMap::new(), removed, ..self }
    }

    /// The source name of the glyph exported as `exported`: the inverse of [`Self::renamed`].
    pub fn source_names(&self) -> HashMap<&str, &str> {
        self.renamed.iter().map(|(source, exported)| (exported.as_str(), source.as_str())).collect()
    }
}

/// Removes Keep Glyphs and Remove Glyphs from `resolved`'s parameters unless `subset` is on
/// (`compile.subsetOnExport`): the reference compiler's `--no-subset` builds every glyph whose
/// export flag is set and ignores both lists. Export Glyphs and the export flags still apply.
pub fn without_subset_lists(resolved: &mut Resolved, subset: bool) {
    if !subset {
        resolved.params.remove(KEEP_GLYPHS);
        resolved.params.remove(REMOVE_GLYPHS);
    }
}

/// Applies the glyph-set parameters of `resolved.params` to `resolved.glyphs`. `font` is the
/// source the glyphs were resolved from (`None` for a resolved font compiled on its own), for the
/// glyph facts a query reads that the resolved glyphs do not carry.
pub fn apply(font: Option<&Font>, resolved: &mut Resolved, warnings: &mut Vec<String>) -> Result<ExportEdits, CompileError> {
    let mut edits = ExportEdits::default();
    let lists = Lists::read(&resolved.params, warnings);
    if lists.is_empty() {
        return Ok(edits);
    }
    let sources: Vec<String> = resolved.glyphs.iter().map(|g| g.name.clone()).collect();
    let data: OnceCell<Option<GlyphData>> = OnceCell::new();
    let ctx = Context { font, master_ids: font.map(|f| f.masters.iter().map(|m| m.id.as_str()).collect()).unwrap_or_default(), data: &data };

    if let Some(list) = &lists.rename {
        rename(&mut resolved.glyphs, list, warnings);
        for (source, g) in sources.iter().zip(&resolved.glyphs) {
            if *source != g.name {
                edits.renamed.insert(source.clone(), g.name.clone());
            }
        }
        for g in &mut resolved.glyphs {
            for c in &mut g.components {
                if let Some(new) = edits.renamed.get(&c.base) {
                    c.base.clone_from(new);
                }
            }
        }
    }

    if let Some(list) = &lists.export {
        let matcher = Matcher::new(list, EXPORT_GLYPHS, resolved.glyphs.len(), warnings);
        let hits = matcher.hits(&ctx, &resolved.glyphs, &sources);
        for ((g, hit), source) in resolved.glyphs.iter_mut().zip(hits).zip(&sources) {
            g.export |= hit && ctx.elsewhere(source) != Some(Elsewhere::Whole);
        }
    }

    if lists.keep.is_some() && lists.remove.is_some() {
        warnings.push(format!("`{KEEP_GLYPHS}` and `{REMOVE_GLYPHS}` are both set: `{KEEP_GLYPHS}` was applied first, then `{REMOVE_GLYPHS}`"));
    }
    if let Some(list) = &lists.keep {
        let matcher = Matcher::new(list, KEEP_GLYPHS, resolved.glyphs.len(), warnings);
        let hits = matcher.hits(&ctx, &resolved.glyphs, &sources);
        for ((g, hit), source) in resolved.glyphs.iter_mut().zip(hits).zip(&sources) {
            if g.export && !hit && !ALWAYS_KEPT.contains(&g.name.as_str()) {
                g.export = false;
                edits.removed.insert(source.clone());
            }
        }
    }
    if let Some(list) = &lists.remove {
        let drops_unexported = list.patterns.iter().any(|p| matches!(p.entry(), Entry::Flag(FlagKey::Export, false)));
        let unexported: HashSet<String> =
            if drops_unexported { resolved.glyphs.iter().filter(|g| !g.export).map(|g| g.name.clone()).collect() } else { HashSet::new() };
        let matcher = Matcher::new(list, REMOVE_GLYPHS, resolved.glyphs.len(), warnings);
        edits.removed_colors.extend(matcher.colors.iter().copied());
        let hits = matcher.hits(&ctx, &resolved.glyphs, &sources);
        for ((g, hit), source) in resolved.glyphs.iter_mut().zip(hits).zip(&sources) {
            if hit && g.export {
                g.export = false;
                edits.removed.insert(source.clone());
            }
        }
        if !unexported.is_empty() {
            let mut dropped = 0usize;
            for g in resolved.glyphs.iter_mut().filter(|g| g.export) {
                let before = g.components.len();
                g.components.retain(|c| !unexported.contains(&c.base));
                dropped = dropped.saturating_add(before.saturating_sub(g.components.len()));
            }
            if dropped > 0 {
                warnings.push(format!(
                    "`{REMOVE_GLYPHS}` `export=0`: {dropped} {components} left out",
                    components = glyphcraft_model::noun(
                        dropped,
                        "component of a glyph that does not export was",
                        "components of glyphs that do not export were"
                    )
                ));
            }
        }
    }

    if let Some(list) = &lists.reencode {
        reencode(&mut resolved.glyphs, list, &|at| sources.get(at).is_some_and(|source| ctx.elsewhere(source).is_some()), warnings);
    }
    if lists.arabic_forms {
        arabic_forms(&mut resolved.glyphs, &data, &|at| sources.get(at).is_some_and(|source| ctx.elsewhere(source).is_some()), warnings);
    }
    Ok(edits)
}

/// `resolved` with Export Glyphs, Keep Glyphs and Remove Glyphs read and applied as the compile
/// applies them (Keep and Remove only with `options.subset`), and the source name of each of its
/// glyphs. `font` answers the queries that read the source. For checks that run before the compile,
/// such as those for incompatible glyphs. The lists' warnings are left to the compile, which
/// reports them.
pub(crate) fn exported_set(font: &Font, mut resolved: Resolved, options: &crate::Options) -> Result<(Vec<String>, Resolved), CompileError> {
    let mut warnings = Vec::new();
    crate::fill_glyph_data(&mut resolved, options, &mut warnings);
    crate::info::expand_tokens(Some(font), &mut resolved, &mut warnings);
    without_subset_lists(&mut resolved, options.subset);
    let sources: Vec<String> = resolved.glyphs.iter().map(|g| g.name.clone()).collect();
    apply(Some(font), &mut resolved, &mut warnings)?;
    Ok((sources, resolved))
}

/// The glyphs of a TrueType font exported from `font` at `target`, in its glyph order: the name each has there and its name
/// in `font`. They are the compile's own steps, without the glyphs it adds at the end: those of colour layers, and in a
/// variable font those of bracket layers and those split from glyphs with outlines and components. For text that
/// names glyphs by their index in the exported font. For a variable font setting they are those of its variable font.
pub fn exported_order(font: &Font, target: &Target, options: &crate::Options) -> Result<Vec<(String, String)>, CompileError> {
    let mut quiet = Vec::new();
    let plain = glyphcraft_model::alternates::in_plain_form(font);
    let filtered = crate::source_filters::apply(plain.as_ref().unwrap_or(font), &mut quiet)?;
    let setting = match target {
        Target::Instance(i) if filtered.instances.get(*i).is_some_and(|entry| entry.kind.is_some()) => Some(*i),
        _ => None,
    };
    let of_setting = crate::var::setting_font(&filtered, setting);
    let origin = match setting {
        Some(_) => crate::var::variable_designspace(&of_setting, setting)?.origin().map(|origin| Target::Master(origin.id.clone())),
        None => None,
    };
    let target = origin.as_ref().unwrap_or(target);
    let (source, prepared) = crate::sources_at(&of_setting, target, options, &mut quiet)?;
    let (names, mut exported) = exported_set(&source, crate::drawing::resolve(&prepared, target)?, options)?;
    let mut glyphs = std::mem::take(&mut exported.glyphs);
    let mut sources: HashMap<String, String> = HashMap::new();
    for (source, g) in names.into_iter().zip(&glyphs).filter(|(_, g)| g.export) {
        sources.entry(g.name.clone()).or_insert(source);
    }
    glyphs.retain(|g| g.export);
    let ordered = crate::order::final_order(glyphs, &exported, crate::Flavour::TrueType, &mut quiet)?;
    Ok(ordered
        .into_iter()
        .map(|g| {
            let source = sources.get(&g.name).unwrap_or(&g.name).clone();
            (g.name, source)
        })
        .collect())
}

fn on(params: &Params, name: &str) -> bool {
    params.get(name).and_then(param_flag) == Some(true)
}

/// Whether DisableAllAutomaticBehaviour is on: the export keeps the advance of non-spacing marks,
/// compiles automatic feature code as stored, passes no anchors on from components and does not
/// move the space glyph.
pub fn automatic_disabled(params: &Params) -> bool {
    on(params, DISABLE_AUTOMATIC)
}

/// Whether the glyph order follows TrueType Keep GlyphOrder, which fixes only the first two slots.
pub(crate) fn keeps_glyph_order(params: &Params) -> bool {
    on(params, KEEP_GLYPH_ORDER) && !automatic_disabled(params)
}

/// Export vmtx Table: `Some` forces or suppresses the vertical tables.
pub(crate) fn vertical_table(params: &Params) -> Option<bool> {
    params.get(EXPORT_VMTX).and_then(param_flag)
}

/// TrueType Curve Error: the cubic to quadratic tolerance in font units, at most one em.
pub(crate) fn curve_error(params: &Params, units_per_em: f64) -> Option<f64> {
    params.get(CURVE_ERROR).and_then(float).filter(|v| *v > 0.0).map(|v| v.min(units_per_em))
}

/// `isFixedPitch` as a side effect gives every glyph one advance: the master's `.monospace`
/// number value when it is positive, else the width of `space`. Outlines stay where they are.
/// Only the parameter spelled so does this, in a source other than a UFO: a UFO, and a compiled
/// font that was opened (which keeps `postscriptIsFixedPitch`), state their advances as they are.
pub(crate) fn fixed_pitch(font: Option<&Font>, resolved: &mut Resolved, warnings: &mut Vec<String>) {
    if glyphcraft_model::is_ufo_family(resolved.format) || !on(&resolved.params, FIXED_PITCH) {
        return;
    }
    let number = font.and_then(|f| {
        let number = f.numbers.iter().find(|n| n.name == MONOSPACE_NUMBER)?;
        f.master(&resolved.master).ok()?.number_values.on(number.id).copied()
    });
    let space = || resolved.glyphs.iter().find(|g| g.name == "space").map(|g| g.width);
    let Some(width) = number.filter(|w| *w > 0.0).or_else(space) else {
        warnings.push(format!("`{FIXED_PITCH}` did not change the widths: there is no `space` glyph and no `{MONOSPACE_NUMBER}` number"));
        return;
    };
    for g in &mut resolved.glyphs {
        g.width = width;
    }
}

/// Whether Export OpenType is off, which leaves out `GSUB`, `GPOS` and `GDEF`.
pub(crate) fn without_opentype(params: &Params) -> bool {
    params.get(EXPORT_OPENTYPE).and_then(param_flag) == Some(false)
}

/// Warns for each AAT parameter that is on: no `morx` table is built.
pub(crate) fn warn_aat(params: &Params, warnings: &mut Vec<String>) {
    for name in AAT_SWITCHES.into_iter().filter(|name| on(params, name)) {
        warnings.push(format!("`{name}` was not applied: AAT `morx` tables are not built"));
    }
}

/// Warns when `entries` holds a `morx` prefix, which the assembly leaves out, unless Export AAT
/// is off and so asks for that.
pub(crate) fn warn_morx_prefix(entries: &Features, params: &Params, warnings: &mut Vec<String>) {
    let held = entries.prefixes.iter().any(|e| !e.disabled && e.name == MORX_PREFIX && !e.code.trim().is_empty());
    if held && params.get(AAT_SWITCHES[0]).and_then(param_flag) != Some(false) {
        warnings.push(format!("the feature prefix `{MORX_PREFIX}` was left out: AAT `morx` tables are not built"));
    }
}

/// Post Table Type: 2 or 3. Any other value is reported and not applied.
pub(crate) fn post_type(params: &Params, warnings: &mut Vec<String>) -> Option<u8> {
    match int(params.get(POST_TABLE_TYPE)?) {
        Some(2) => Some(2),
        Some(3) => Some(3),
        _ => {
            warnings.push(format!("`{POST_TABLE_TYPE}` was not applied: it is 2 or 3"));
            None
        }
    }
}

/// Whether CFF coordinates keep hundredths of a unit: the Grid Spacing parameter, else the
/// source's grid spacing over its subdivision, is below 1 (`fontInfo.grid.fractionalCff`).
pub(crate) fn fractional_coordinates(source: Option<&Font>, params: &Params) -> bool {
    match params.get(GRID_SPACING).and_then(float).filter(|v| *v >= 0.0) {
        Some(step) => step < 1.0,
        None => source.is_some_and(|f| {
            let s = &f.info.settings;
            glyphcraft_geom::grid_step(s.grid_length.unwrap_or(1.0), s.grid_sub_division.unwrap_or(1.0)) < 1.0
        }),
    }
}

/// Whether the font of these parameters is not the same in a web container (WOFF, WOFF2) as in a
/// plain file, so each needs a compile of its own ([`crate::Options::web_container`]).
pub fn differs_by_container(params: &Params) -> bool {
    on(params, REMOVE_POST_NAMES) || on(params, WEBFONT_ONLY)
}

/// [`differs_by_container`] for any master or setting of `font`.
pub fn may_differ_by_container(font: &Font) -> bool {
    let masters = font.masters.iter().map(|m| &m.params);
    let instances = font.instances.iter().map(|i| &i.params);
    std::iter::once(&font.info.params).chain(masters).chain(instances).any(differs_by_container)
}

/// What the web font parameters leave out of one font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Web {
    /// No glyph names in `post`.
    pub no_post_names: bool,
    /// Webfont Only: no desktop-only data either.
    pub only: bool,
}

impl Web {
    /// Remove post names for webfonts applies in a web container; Webfont Only applies to every
    /// file of its font, with a warning on a plain one, which cannot be installed then.
    pub(crate) fn read(params: &Params, web_container: bool, warnings: &mut Vec<String>) -> Self {
        let only = on(params, WEBFONT_ONLY);
        if only && !web_container {
            warnings.push(format!("`{WEBFONT_ONLY}` is on: desktop data was left out of a font that is not in a web container"));
        }
        Self { no_post_names: only || (web_container && on(params, REMOVE_POST_NAMES)), only }
    }

    /// Whether the name record `id` is written.
    pub(crate) fn keeps_name(self, id: u16) -> bool {
        !(self.only && WEBFONT_DROPPED_NAMES.contains(&id))
    }

    /// The embedding bits it sets.
    pub(crate) fn fs_type(self) -> Option<u16> {
        self.only.then_some(WEBFONT_FS_TYPE)
    }
}

/// The glyph-set parameters of one export, read and parsed; a value that cannot be read is
/// reported and left out.
#[derive(Default)]
struct Lists {
    rename: Option<RenameList>,
    export: Option<GlyphList>,
    keep: Option<GlyphList>,
    remove: Option<GlyphList>,
    reencode: Option<ReencodeList>,
    arabic_forms: bool,
}

impl Lists {
    fn read(params: &Params, warnings: &mut Vec<String>) -> Self {
        let mut lists = Self::default();
        if params.is_empty() {
            return lists;
        }
        lists.rename = parsed(params, RENAME_GLYPHS, RenameList::parse, warnings);
        lists.export = parsed(params, EXPORT_GLYPHS, GlyphList::parse, warnings);
        lists.keep = parsed(params, KEEP_GLYPHS, GlyphList::parse, warnings);
        lists.remove = parsed(params, REMOVE_GLYPHS, GlyphList::parse, warnings);
        lists.reencode = parsed(params, REENCODE_GLYPHS, ReencodeList::parse, warnings);
        lists.arabic_forms = params.get(ARABIC_FORMS).and_then(glyphcraft_fontinfo::value::flag).unwrap_or(false);
        lists
    }

    fn is_empty(&self) -> bool {
        self.rename.is_none()
            && self.export.is_none()
            && self.keep.is_none()
            && self.remove.is_none()
            && self.reencode.is_none()
            && !self.arabic_forms
    }
}

fn parsed<T, E: std::fmt::Display>(params: &Params, name: &str, parse: impl Fn(&[&str]) -> Result<T, E>, warnings: &mut Vec<String>) -> Option<T> {
    let value = params.get(name)?;
    // A glyph list that a file holds twice is one list; of the other parameters the first counts.
    let values: Vec<_> = if name == KEEP_GLYPHS || name == REMOVE_GLYPHS { params.all(name).collect() } else { vec![value] };
    let mut lines = Vec::new();
    for value in values {
        match glyphcraft_fontinfo::value::lines(value) {
            Some(more) => lines.extend(more),
            None => warnings.push(format!("`{name}` was not applied: its value is not a list of text")),
        }
    }
    if lines.is_empty() && glyphcraft_fontinfo::value::lines(value).is_none() {
        return None;
    }
    match parse(lines.as_slice()) {
        Ok(list) => Some(list),
        Err(e) => {
            warnings.push(format!("`{name}` was not applied: {e}"));
            None
        }
    }
}

/// The pairs of names `params`' Rename Glyphs swaps; none when it cannot be read, which
/// [`apply`] reports.
pub(crate) fn rename_pairs(params: &Params) -> Vec<(String, String)> {
    parsed(params, RENAME_GLYPHS, RenameList::parse, &mut Vec::new()).map(|list| list.pairs).unwrap_or_default()
}

/// `font` with the Rename Glyphs of `params` (the resolved parameters of the export) applied to the
/// source itself, so that what is read from it by an exported glyph's name (hints, colour layers,
/// component flags, intermediate layers) is that glyph's: every reference to a glyph follows it,
/// while code points and production names stay with the names. A category `data` gives by the old
/// name is stored, as the drawing keeps it. The list stays in the parameters. `None` when nothing
/// is renamed.
pub(crate) fn renamed_source(font: &Font, params: &Params, data: Option<&GlyphData>, warnings: &mut Vec<String>) -> Option<Font> {
    let list = parsed(params, RENAME_GLYPHS, RenameList::parse, warnings)?;
    let mut names: Vec<ResolvedGlyph> = font
        .glyphs
        .iter()
        .map(|g| ResolvedGlyph {
            unicodes: g.unicodes.clone(),
            production_name: g.info.production.clone(),
            ..ResolvedGlyph::new(g.name.clone(), 0.0)
        })
        .collect();
    rename(&mut names, &list, warnings);
    let moved: Vec<(&Glyph, ResolvedGlyph)> = font.glyphs.iter().map(|g| &**g).zip(names).filter(|(old, new)| old.name != new.name).collect();
    if moved.is_empty() {
        return None;
    }
    let pairs: Vec<(String, String)> = moved.iter().map(|(old, new)| (old.name.clone(), new.name.clone())).collect();
    let mut out = font.clone();
    if let Err(e) = glyphcraft_model::rename_glyphs(&mut out, &pairs) {
        warnings.push(format!("`{RENAME_GLYPHS}`: hints, colors and other data kept by glyph name were not renamed: {e}"));
        return None;
    }
    // A variation sequence, like a code point, stays with the name.
    if out.info.variation_sequences != font.info.variation_sequences {
        std::sync::Arc::make_mut(&mut out.info).variation_sequences = font.info.variation_sequences.clone();
    }
    // An instance swaps the drawings of a designspace's rules before the names, so the rules follow the glyphs here, but for
    // a substitution between two glyphs that trade names: that one stays with the names.
    let rules = |f: &Font| f.extra.get(Family::Designspace, "document").cloned();
    if let Some(document) = rules(font).filter(|document| rules(&out).as_ref() != Some(document)) {
        std::sync::Arc::make_mut(&mut out.extra).insert(Family::Designspace, "document", document);
        let names: HashMap<&str, &str> = pairs.iter().map(|(old, new)| (old.as_str(), new.as_str())).collect();
        glyphcraft_model::rename_in_designspace(&mut out, &names);
    }
    let by_data = data.filter(|_| !glyphcraft_model::is_ufo_family(font.source.format));
    for (old, new) in moved {
        let Ok(mut g) = out.glyph_mut(&new.name) else { continue };
        g.unicodes = new.unicodes;
        g.info.production = new.production_name;
        if let Some(data) = by_data {
            let known = data.lookup(&old.name, &old.unicodes);
            if g.info.category.as_ref().is_none_or(String::is_empty) {
                g.info.category = known.category.map(|c| c.value.as_str().to_string());
            }
            if g.info.sub_category.as_ref().is_none_or(String::is_empty) {
                g.info.sub_category = known.sub_category.map(|c| c.value.as_str().to_string());
            }
        }
    }
    Some(out)
}

/// [`renamed_source`] for a font of several masters built around the master `origin`, whose
/// Rename Glyphs holds in every source; the parameter is taken out, so that no later stage swaps
/// the names back. `None` when nothing is renamed.
pub(crate) fn renamed_masters(font: &Font, origin: &str, options: &crate::Options, warnings: &mut Vec<String>) -> Result<Option<Font>, CompileError> {
    let listed = |p: &Params| p.get(RENAME_GLYPHS).is_some();
    if !listed(&font.info.params) && !font.masters.iter().any(|m| listed(&m.params)) {
        return Ok(None);
    }
    let bare = Font { glyphs: Default::default(), ..font.clone() };
    let params = bare.resolve(&Target::Master(origin.to_string()))?.params;
    let data = crate::compile_glyph_data(options);
    let Some(mut out) = renamed_source(font, &params, data.as_deref(), warnings) else { return Ok(None) };
    Arc::make_mut(&mut out.info).params.remove(RENAME_GLYPHS);
    for m in Arc::make_mut(&mut out.masters).iter_mut() {
        m.params.remove(RENAME_GLYPHS);
    }
    Ok(Some(out))
}

/// Swaps names pair by pair; later pairs see the names earlier pairs gave.
fn rename(glyphs: &mut [ResolvedGlyph], list: &RenameList, warnings: &mut Vec<String>) {
    let mut index: HashMap<String, usize> = HashMap::with_capacity(glyphs.len());
    for (i, g) in glyphs.iter().enumerate() {
        index.entry(g.name.clone()).or_insert(i);
    }
    let mut missing: Vec<&str> = Vec::new();
    let mut alone: Vec<String> = Vec::new();
    for (old, new) in &list.pairs {
        let Some(&i) = index.get(old) else {
            missing.push(old);
            continue;
        };
        match index.get(new).copied() {
            Some(j) if j == i => {}
            Some(j) => {
                if let Some((a, b)) = pair_mut(glyphs, i, j) {
                    std::mem::swap(&mut a.name, &mut b.name);
                    std::mem::swap(&mut a.unicodes, &mut b.unicodes);
                    std::mem::swap(&mut a.production_name, &mut b.production_name);
                    index.insert(old.clone(), j);
                    index.insert(new.clone(), i);
                }
            }
            None => {
                if let Some(g) = glyphs.get_mut(i) {
                    g.name.clone_from(new);
                    // The production name the old name had is not the new name's.
                    g.production_name = None;
                    index.remove(old);
                    index.insert(new.clone(), i);
                    alone.push(format!("`{old}` to `{new}`"));
                }
            }
        }
    }
    if !missing.is_empty() {
        warnings.push(format!("`{RENAME_GLYPHS}`: the font has no glyph called {}; those lines were skipped", listed(&missing)));
    }
    if !alone.is_empty() {
        let alone: Vec<&str> = alone.iter().map(String::as_str).collect();
        warnings.push(format!("`{RENAME_GLYPHS}`: no glyph had the new name, so the glyph was renamed without a swap: {}", listed(&alone)));
    }
}

/// Both elements, when `i` and `j` are two different indices of `v`.
fn pair_mut<T>(v: &mut [T], i: usize, j: usize) -> Option<(&mut T, &mut T)> {
    let (lo, hi) = (i.min(j), i.max(j));
    if lo == hi {
        return None;
    }
    let (left, right) = v.split_at_mut_checked(hi)?;
    Some((left.get_mut(lo)?, right.first_mut()?))
}

/// What one file of a split font ([`crate::split`]) has of a glyph that belongs to another file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Elsewhere {
    /// The glyph is not in this file: only the feature code and other glyphs name it. Export Glyphs doesn't switch it on.
    Whole,
    /// The glyph is here because others need it. Its characters are in the other file, so it gets none here.
    Characters,
}

const ELSEWHERE: &str = "splitElsewhere";

impl Elsewhere {
    /// Notes it in `glyph`, in the copy of the font that one file is made of.
    pub(crate) fn note(self, glyph: &mut Glyph) {
        let whole = self == Elsewhere::Whole;
        glyph.extra.insert(Family::Native, ELSEWHERE, glyphcraft_model::plist::Value::Bool(whole));
    }

    pub(crate) fn of(glyph: &Glyph) -> Option<Elsewhere> {
        let whole = glyph.extra.get(Family::Native, ELSEWHERE)?.as_bool()?;
        Some(if whole { Elsewhere::Whole } else { Elsewhere::Characters })
    }
}

/// The places of the glyphs of `font` that are not exported and that Export Glyphs of the font, of a master or of a setting
/// switches on.
pub(crate) fn switched_on(font: &Font) -> HashSet<usize> {
    let listed = |params: &Params| params.get(EXPORT_GLYPHS).is_some();
    let listing = listed(&font.info.params) || font.masters.iter().any(|m| listed(&m.params)) || font.instances.iter().any(|i| listed(&i.params));
    let mut out = HashSet::new();
    if !listing || font.glyphs.iter().all(|glyph| glyph.export) {
        return out;
    }
    let bare = Font { glyphs: Default::default(), ..font.clone() };
    let masters = font.masters.iter().map(|master| bare.resolve(&Target::Master(master.id.to_string())));
    let settings = font.instances.iter().enumerate().map(|(at, instance)| match instance.kind {
        None => bare.resolve(&Target::Instance(at)),
        Some(_) => {
            let bare = crate::var::setting_font(&bare, Some(at));
            bare.resolve(&bare.default_target()?)
        }
    });
    let mut seen: Vec<[Option<glyphcraft_model::plist::Value>; 2]> = Vec::new();
    for mut resolved in masters.chain(settings).flatten() {
        let lists = [RENAME_GLYPHS, EXPORT_GLYPHS].map(|name| resolved.params.get(name).cloned());
        if !listed(&resolved.params) || seen.contains(&lists) {
            continue;
        }
        seen.push(lists);
        resolved.glyphs = font
            .glyphs
            .iter()
            .map(|g| ResolvedGlyph {
                unicodes: g.unicodes.clone(),
                export: g.export,
                production_name: g.info.production.clone(),
                category: g.info.category.clone(),
                sub_category: g.info.sub_category.clone(),
                ..ResolvedGlyph::new(g.name.clone(), 0.0)
            })
            .collect();
        let Ok((_, switched)) = exported_set(font, resolved, &crate::Options { subset: false, ..crate::Options::default() }) else { continue };
        let on = font.glyphs.iter().zip(&switched.glyphs).enumerate().filter(|(_, (own, switched))| !own.export && switched.export);
        out.extend(on.map(|(at, _)| at));
    }
    out
}

/// Gives the code points of `list`, but none to a glyph whose characters are in another file ([`Elsewhere`]).
fn reencode(glyphs: &mut [ResolvedGlyph], list: &ReencodeList, elsewhere: &dyn Fn(usize) -> bool, warnings: &mut Vec<String>) {
    let index: HashMap<&str, usize> = glyphs.iter().enumerate().rev().map(|(i, g)| (g.name.as_str(), i)).collect();
    // The glyph each code point goes to (a later line wins), and each glyph's new code points.
    let mut claims: HashMap<u32, usize> = HashMap::new();
    let mut assigned: HashMap<usize, &[u32]> = HashMap::new();
    let mut missing: Vec<&str> = Vec::new();
    for (name, cps) in &list.entries {
        let Some(&i) = index.get(name.as_str()) else {
            missing.push(name);
            continue;
        };
        for cp in cps {
            claims.insert(*cp, i);
        }
        assigned.insert(i, cps.as_slice());
    }
    if !missing.is_empty() {
        warnings.push(format!("`{REENCODE_GLYPHS}`: the font has no glyph called {}; those lines were skipped", listed(&missing)));
    }
    for (i, g) in glyphs.iter_mut().enumerate() {
        if let Some(cps) = assigned.get(&i) {
            g.unicodes = if elsewhere(i) { Vec::new() } else { cps.to_vec() };
        }
        g.unicodes.retain(|cp| claims.get(cp).is_none_or(|owner| *owner == i));
    }
}

fn arabic_forms(glyphs: &mut [ResolvedGlyph], data: &OnceCell<Option<GlyphData>>, elsewhere: &dyn Fn(usize) -> bool, warnings: &mut Vec<String>) {
    let Some(data) = data.get_or_init(|| GlyphData::new().ok()) else {
        warnings.push(format!("`{ARABIC_FORMS}` was not applied: the glyph database could not be read"));
        return;
    };
    let mut used: HashSet<u32> = glyphs.iter().filter(|g| g.export).flat_map(|g| g.unicodes.iter().copied()).collect();
    for (_, g) in glyphs.iter_mut().enumerate().filter(|(at, g)| g.export && g.unicodes.is_empty() && !elsewhere(*at)) {
        if let Some(cp) = crate::arabic_forms::code_point(data, &g.name)
            && used.insert(cp)
        {
            g.unicodes.push(cp);
        }
    }
}

/// `names` for a message: the first few, then how many more.
pub(crate) fn listed(names: &[&str]) -> String {
    let shown: Vec<String> = names.iter().take(MAX_NAMED).map(|n| format!("`{n}`")).collect();
    match names.len().checked_sub(MAX_NAMED) {
        Some(more) if more > 0 => format!("{} and {more} more", shown.join(", ")),
        _ => shown.join(", "),
    }
}

/// A Remove, Keep or Export Glyphs list ready to match: plain names in a set, the rest in order.
struct Matcher<'a> {
    names: HashSet<&'a str>,
    others: Vec<&'a GlyphPattern>,
    /// The palette entries of `colorIndex=N` lines of a Remove Glyphs list: they remove shapes,
    /// not glyphs, so they match nothing here.
    colors: BTreeSet<u16>,
}

impl<'a> Matcher<'a> {
    fn new(list: &'a GlyphList, param: &str, glyphs: usize, warnings: &mut Vec<String>) -> Self {
        let mut names = HashSet::new();
        let mut others = Vec::new();
        let mut unknown: Vec<&str> = Vec::new();
        let mut colors: BTreeSet<u16> = BTreeSet::new();
        for p in &list.patterns {
            if let Some(name) = p.exact_name() {
                names.insert(name);
            } else if let Some(key) = p.unknown_key() {
                unknown.push(key);
            } else if param == REMOVE_GLYPHS
                && let Entry::ColorIndex(i) = p.entry()
            {
                colors.extend(u16::try_from(*i));
            } else {
                others.push(p);
            }
        }
        if !unknown.is_empty() {
            warnings.push(format!("`{param}`: unknown query keys match no glyph: {}", listed(&unknown)));
        }
        let fit = MAX_PATTERN_TESTS.checked_div(glyphs).unwrap_or(usize::MAX);
        if others.len() > fit {
            let skipped: Vec<&str> = others.get(fit..).unwrap_or_default().iter().map(|p| p.text()).collect();
            warnings.push(format!(
                "`{param}`: {} patterns and queries on {glyphs} glyphs pass the limit of {MAX_PATTERN_TESTS} tests, so the first {fit} were used and these skipped: {}",
                others.len(),
                listed(&skipped)
            ));
            others.truncate(fit);
        }
        Self { names, others, colors }
    }

    /// Whether each glyph matches.
    fn hits(&self, ctx: &Context, glyphs: &[ResolvedGlyph], sources: &[String]) -> Vec<bool> {
        glyphs
            .iter()
            .zip(sources)
            .map(|(g, source)| {
                if self.names.contains(g.name.as_str()) {
                    return true;
                }
                if self.others.is_empty() {
                    return false;
                }
                let facts = Facts::new(ctx, g, source);
                self.others.iter().any(|p| p.matches(&facts))
            })
            .collect()
    }
}

/// What the facts read besides the resolved glyph.
struct Context<'a> {
    font: Option<&'a Font>,
    master_ids: Vec<&'a str>,
    data: &'a OnceCell<Option<GlyphData>>,
}

impl Context<'_> {
    /// What the source glyph `name` has in another file of a split font.
    fn elsewhere(&self, name: &str) -> Option<Elsewhere> {
        self.font.and_then(|font| font.glyph(name)).and_then(|glyph| Elsewhere::of(glyph))
    }
}

/// One resolved glyph, with its source glyph (found by the name it had before renaming) for what
/// the resolved glyph does not carry.
struct Facts<'a> {
    ctx: &'a Context<'a>,
    glyph: &'a ResolvedGlyph,
    source_name: &'a str,
    source: Option<&'a Glyph>,
    script: OnceCell<Option<String>>,
    compatible: OnceCell<bool>,
}

impl<'a> Facts<'a> {
    fn new(ctx: &'a Context<'a>, glyph: &'a ResolvedGlyph, source_name: &'a str) -> Self {
        let source = ctx.font.and_then(|f| f.glyph(source_name)).map(std::sync::Arc::as_ref);
        Self { ctx, glyph, source_name, source, script: OnceCell::new(), compatible: OnceCell::new() }
    }

    fn layers(&self) -> &'a [Layer] {
        match self.source {
            Some(g) => &g.layers,
            None => &[],
        }
    }
}

impl GlyphFacts for Facts<'_> {
    fn name(&self) -> &str {
        &self.glyph.name
    }

    fn code_points(&self) -> &[u32] {
        &self.glyph.unicodes
    }

    fn note(&self) -> Option<&str> {
        self.source.map(|g| g.info.note.as_str()).filter(|n| !n.is_empty())
    }

    fn script(&self) -> Option<&str> {
        self.script
            .get_or_init(|| {
                if let Some(script) = self.source.and_then(|g| g.info.script.clone()) {
                    return Some(script);
                }
                let data = self.ctx.data.get_or_init(|| GlyphData::new().ok()).as_ref()?;
                let codes = self.source.map_or(self.glyph.unicodes.as_slice(), |g| g.unicodes.as_slice());
                data.lookup(self.source_name, codes).script.map(|s| s.value)
            })
            .as_deref()
    }

    fn category(&self) -> Option<&str> {
        self.glyph.category.as_deref()
    }

    fn sub_category(&self) -> Option<&str> {
        self.glyph.sub_category.as_deref()
    }

    fn production_name(&self) -> Option<&str> {
        self.glyph.production_name.as_deref()
    }

    fn metrics_key(&self, side: MetricsSide) -> Option<&str> {
        let keys = &self.source?.info.metrics_keys;
        match side {
            MetricsSide::Left => keys.left.as_deref(),
            MetricsSide::Right => keys.right.as_deref(),
            MetricsSide::Width => keys.width.as_deref(),
            MetricsSide::Top => keys.top.as_deref(),
            MetricsSide::Bottom => keys.bottom.as_deref(),
            MetricsSide::VertWidth => keys.vert_width.as_deref(),
        }
    }

    fn kerning_group(&self, side: KernSide) -> Option<&str> {
        let groups = &self.source?.kern_groups;
        match side {
            KernSide::Left => groups.left.as_deref(),
            KernSide::Right => groups.right.as_deref(),
            KernSide::Top => groups.top.as_deref(),
            KernSide::Bottom => groups.bottom.as_deref(),
        }
    }

    fn layer_count(&self) -> usize {
        if self.source.is_some() { self.layers().len() } else { 1 }
    }

    fn masters_compatible(&self) -> bool {
        *self
            .compatible
            .get_or_init(|| compatible(self.layers().iter().filter(|l| l.is_master_layer() && self.ctx.master_ids.contains(&l.id.as_str()))))
    }

    fn exports(&self) -> bool {
        self.glyph.export
    }

    fn uses_color_index(&self, index: i64) -> bool {
        let Ok(index) = u16::try_from(index) else { return false };
        self.layers().iter().any(|l| match l.info.attrs.color_palette {
            Some(PaletteEntry::Index(i)) => i == index,
            Some(PaletteEntry::Foreground) => index == u16::MAX,
            None => false,
        })
    }

    fn is_any_color_glyph(&self) -> bool {
        self.layers().iter().any(|l| {
            let a = &l.info.attrs;
            a.color_palette.is_some() || a.full_color || a.sbix_size.is_some() || a.svg
        })
    }

    fn is_apple_color_glyph(&self) -> bool {
        self.layers().iter().any(|l| l.info.attrs.sbix_size.is_some())
    }

    fn has_special_layers(&self) -> bool {
        self.layers().iter().any(|l| !l.info.attrs.coordinates.is_empty() || !l.info.attrs.axis_rules.is_empty())
    }
}

/// One shape or anchor of a layer, as far as interpolation cares.
#[derive(PartialEq)]
enum Part<'a> {
    Path(bool, Vec<NodeKind>),
    Component(&'a str),
    Other,
    Anchor(&'a str),
}

fn parts(layer: &Layer) -> Vec<Part<'_>> {
    let shapes = layer.shapes.iter().filter(|s| !matches!(s, Shape::Image(_))).map(|s| match s {
        Shape::Path(p) => Part::Path(p.closed, p.from_start().map(|n| n.kind).collect()),
        Shape::Component(c) => Part::Component(&c.glyph),
        _ => Part::Other,
    });
    shapes.chain(layer.anchors.iter().map(|a| Part::Anchor(&a.name))).collect()
}

/// Whether the master layers have the same shapes in the same order (each path the same node
/// kinds from its start node on, each component the same base) and the same anchors: the core of
/// the compatibility check (`glyphcraft_interp::compat`), without its scope of masters.
fn compatible<'a>(mut layers: impl Iterator<Item = &'a Layer>) -> bool {
    let Some(first) = layers.next() else { return true };
    let first = parts(first);
    layers.all(|l| parts(l) == first)
}

#[cfg(test)]
#[path = "export_params_tests.rs"]
mod tests;
