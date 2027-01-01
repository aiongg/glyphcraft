//! The variable font compile (M9.5, with M9.6 to M9.8 and M9.13).
//!
//! [`compile_variable`] builds one variable font for a variable font setting, or for the whole
//! designspace when the font has none (`export.variableUsesSettingsOrDefault`):
//!
//! | Stage | Where | Package |
//! |---|---|---|
//! | Designspace and preflight | `glyphcraft_interp::Designspace::for_setting`, the compatibility check (`compatibility.exportBlocked`) | M9.5 |
//! | Strokes | [`strokes`]: a stroked glyph whose sources differ is drawn with the same points in all of them | M9.5 |
//! | Glyph order | the static order plus the alternate-layer glyphs ([`featvar::with_bracket_glyphs`]) | M9.5, M9.8 |
//! | Decomposition | [`decompose`]: inconsistent component transforms, the decomposition parameters | M9.5 |
//! | Outlines | [`glyf`]: cubic to quadratic across sources (or kept cubic, as the curve mode asks), `glyf` from the origin; [`gvar`] with phantom points, IUP and shared tuples | M9.5 |
//! | Interpolation curves | [`hoi`]: sources along the spans of glyphs whose nodes keep curves | M9.33 |
//! | Axes and names | [`fvar`], [`avar`], [`names`] | M9.6 |
//! | Metrics variations | [`hvar`] (`HVAR`, `VVAR`), [`mvar`] | M9.6, M9.38 |
//! | Style attributes | [`stat`] | M9.7 |
//! | Feature variations | [`featvar`]: alternate layers as `GSUB` feature variations, merged into the feature code's `GSUB` by the layout stage | M9.8 |
//! | Variable layout | `glyphcraft_features::var_layout`: kerning and marks with deltas | M9.9 |
//! | CFF2 | [`cff2`] | M9.13 |
//! | Interpolatable masters | [`interpolatable`]: the outline stage's result written as one font per master | M2.9 |
//! | Hinting variations | [`cvar`]: the masters' TrueType control values, once the table stage knows the `cvt ` | M10.19 |
//!
//! Contract: each table builder takes plain data ([`VarAxes`], per-glyph source outlines, per
//! master values as [`VarValue`]s, a name allocator), not the font, so it can be tested alone.
//! Building from the font is this module's job. Variable fonts always have TrueType outlines
//! unless the command line or `file.exportVariable` asks for CFF2. Instances outside the axis
//! ranges are left out of `fvar`. Ported code (fontc's `stat.rs`, its `gvar`, `HVAR`, `MVAR` and
//! `avar` assembly, fontTools' feature-variation overlay) carries its credit in the file header
//! and in `NOTICE`.

pub mod avar;
pub mod cff2;
pub mod cvar;
pub mod decompose;
pub mod featvar;
pub mod fvar;
pub mod glyf;
pub mod gvar;
pub mod hoi;
pub mod hvar;
pub mod interpolatable;
pub mod mvar;
pub mod names;
pub(crate) mod reduce;
pub mod stat;
pub(crate) mod strokes;

use std::collections::{HashMap, HashSet};

use glyphcraft_geom::BezPath;
use glyphcraft_model::master_lists::Stated;
use glyphcraft_model::param_names::{self, ParamKey};
use glyphcraft_model::pinned::is_redirected;
use glyphcraft_model::{Font, ResolvedGlyph, Shape, Target};
use write_fonts::tables::glyf::SimpleGlyph;
use write_fonts::types::{NameId, Tag};

use glyphcraft_features::fea_variable::FeatureAxes;
pub use glyphcraft_features::var_layout::VarValue;
use glyphcraft_features::var_layout::{VarLayout, VarMaster};
pub use glyphcraft_geom::variation::{Region, RegionAxis};

use crate::components_opt::SplitGlyphs;
use crate::outline::Prepared;
use crate::source_filters::OutlineFilters;
use crate::{CompileError, Compiled, Flavour, Options, ot_round};

/// Most glyphs one composite reaches through its components when its intermediate sources are
/// gathered.
const MAX_COMPONENT_CLOSURE: usize = 1024;

/// Which outlines a variable font gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VarFlavour {
    /// `glyf` and `gvar` (`variable.alwaysTrueTypeFlavour`): the export dialog's only choice.
    #[default]
    TrueType,
    /// `CFF2`, from the command line and `file.exportVariable` (M9.13).
    Cff2,
}

/// Options of [`compile_variable`] beyond the static compile's [`Options`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariableOptions {
    pub flavour: VarFlavour,
    /// Optimize `gvar` deltas with IUP; `None` follows the font's Optimize Variable Deltas
    /// parameter (on by default).
    pub optimize_deltas: Option<bool>,
}

/// One axis of a variable font, as `fvar` and `avar` hold it.
#[derive(Clone, Debug, PartialEq)]
pub struct VarAxis {
    pub tag: Tag,
    pub name: String,
    /// The name in other languages, as Windows language ids and texts.
    pub translations: names::Translations,
    /// Minimum, default and maximum in external (user) coordinates.
    pub min: f64,
    pub default: f64,
    pub max: f64,
    pub hidden: bool,
    /// The `avar` segment map: `(normalized external, normalized internal)` pairs including
    /// (−1, −1), (0, 0) and (1, 1); empty for identity.
    pub avar: Vec<(f64, f64)>,
}

/// The axes of a variable font, in `fvar` order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VarAxes {
    pub axes: Vec<VarAxis>,
}

impl VarAxes {
    /// The axes of `designspace`: tags, names, external ranges and normalized maps.
    pub fn from_designspace(designspace: &glyphcraft_interp::Designspace) -> Result<VarAxes, CompileError> {
        // M9.6
        let axes = designspace
            .axes()
            .iter()
            .enumerate()
            .map(|(k, a)| {
                let tag = Tag::new_checked(a.tag.as_bytes()).map_err(|_| glyphcraft_interp::InterpError::BadAxisTag(a.tag.clone()))?;
                let (min, default, max) = (a.external.minimum, a.external.default, a.external.maximum);
                if !(min.is_finite() && default.is_finite() && max.is_finite() && min <= default && default <= max) {
                    return Err(CompileError::Table { table: "fvar", message: format!("axis `{}` has no usable range", a.tag) });
                }
                let avar = avar::segment_map(designspace, k);
                Ok(VarAxis { tag, name: a.name.clone(), translations: Vec::new(), min, default, max, hidden: a.hidden, avar })
            })
            .collect::<Result<Vec<_>, CompileError>>()?;
        Ok(VarAxes { axes })
    }
}

/// A named instance of a variable font (`fvar`).
#[derive(Clone, Debug, PartialEq)]
pub struct VarInstance {
    /// The subfamily name.
    pub name: String,
    /// The style name in other languages.
    pub translations: names::Translations,
    pub postscript_name: Option<String>,
    /// External coordinates, parallel to [`VarAxes::axes`].
    pub coordinates: Vec<f64>,
}

/// A built variable font.
#[derive(Clone, Debug, PartialEq)]
pub struct VariableFont {
    pub compiled: Compiled,
    /// The variable font setting built (an index into `Font::instances`); `None` for the default
    /// font of the whole designspace.
    pub setting: Option<usize>,
    /// The file name without extension (Variable Font File Name, or the reference's default).
    pub file_stem: String,
}

/// `font` with a variable font setting per combination of its discrete axes' values, when it has
/// several and no setting of its own: designspaceLib's default variable fonts, named after the
/// family and the values (`Family-VF-ital0`). `None` when the font needs none.
pub fn with_subspace_settings(font: &Font) -> Result<Option<Font>, CompileError> {
    if !glyphcraft_interp::designspace::variable_settings(font).is_empty() {
        return Ok(None);
    }
    let combinations = glyphcraft_interp::regions::discrete_combinations(font)?;
    if combinations.len() < 2 {
        return Ok(None);
    }
    let maps: Vec<_> = (0..font.axes.len()).map(|i| glyphcraft_model::axes::mapping(font, i)).collect();
    let mut out = font.clone();
    let instances = std::sync::Arc::make_mut(&mut out.instances);
    for values in combinations {
        let mut location: Vec<f64> = maps.iter().map(|m| m.to_design(m.default)).collect();
        let mut suffix = String::from("VF");
        for (i, value) in values {
            if let (Some(slot), Some(map), Some(axis)) = (location.get_mut(i), maps.get(i), font.axes.get(i)) {
                *slot = map.to_design(value);
                suffix.push_str(&format!("-{}{value}", axis.tag));
            }
        }
        let mut setting = glyphcraft_model::Instance {
            name: suffix.clone(),
            location: font.axes.at(location),
            kind: Some("variable".into()),
            ..Default::default()
        };
        let file = format!("{}-{suffix}", font.family_name).replace(' ', "");
        setting.params.set(names::VARIABLE_FILE_NAME, glyphcraft_model::plist::Value::String(glyphcraft_model::plist::Str::new(file)));
        instances.push(setting);
    }
    Ok(Some(out))
}

/// The variable fonts `font` exports: each variable font setting that is not switched off, or one default font when there
/// is no setting.
pub fn variable_targets(font: &Font) -> Vec<Option<usize>> {
    let settings = glyphcraft_interp::designspace::variable_settings(font);
    if settings.is_empty() {
        return vec![None];
    }
    settings.into_iter().filter(|i| font.instances.get(*i).is_some_and(|setting| setting.exports)).map(Some).collect()
}

pub use reduce::MAX_INTERMEDIATE_LOCATIONS;

/// Most incompatible glyphs a refusal names.
const MAX_NAMED_GLYPHS: usize = 10;

/// Parameters of a variable font setting that the setting itself uses rather than passing on to
/// the font.
const SETTING_ONLY: &[&str] = &[
    glyphcraft_interp::params::DISABLE_MASTERS,
    glyphcraft_interp::params::AXIS_MAPPINGS,
    names::VARIABLE_FAMILY_NAME,
    names::VARIABLE_FILE_NAME,
    names::VARIABLE_STYLE_NAME,
    names::VARIABLE_SUBFAMILY_NAME,
    names::VARIABLE_POSTSCRIPT_NAME,
    names::VARIATIONS_POSTSCRIPT_PREFIX,
    names::FILE_NAME,
];

/// Properties of a variable font setting that stand in for the font's of the same key: the
/// names that are not the setting's own (family, style and PostScript names are read from the
/// setting by [`names::variable_names`]).
const SETTING_PROPERTIES: &[&str] = &[
    "copyrights",
    "trademarks",
    "manufacturers",
    "manufacturerURL",
    "designers",
    "designerURL",
    "descriptions",
    "licenses",
    "licenseURL",
    "preferredFamilyNames",
    "preferredSubfamilyNames",
    "compatibleFullNames",
    "sampleTexts",
    "WWSFamilyName",
    "WWSSubfamilyName",
    names::VARIATIONS_POSTSCRIPT_PREFIX,
];

/// `font` with the parameters and name properties of the variable font setting at `setting` in
/// place of the font's and the masters' own of the same name, in any spelling
/// (`variableFontSetting.wholeFontParameters`).
pub(crate) fn setting_font(font: &Font, setting: Option<usize>) -> std::borrow::Cow<'_, Font> {
    let Some(inst) = setting.and_then(|s| font.instances.get(s)) else { return std::borrow::Cow::Borrowed(font) };
    let passed: Vec<&glyphcraft_model::Param> = inst.params.0.iter().filter(|p| !p.disabled && !SETTING_ONLY.contains(&p.name.as_str())).collect();
    let properties: Vec<&glyphcraft_model::Property> = inst.properties.0.iter().filter(|p| SETTING_PROPERTIES.contains(&p.key.as_str())).collect();
    if passed.is_empty() && properties.is_empty() {
        return std::borrow::Cow::Borrowed(font);
    }
    let replaced: HashSet<ParamKey<'_>> = passed.iter().copied().map(param_names::key).collect();
    // The code pages of the setting take the place of the other bits too, as a master's do.
    let stated = Stated::of(replaced.iter().map(|(name, _)| &**name), false);
    let param_named = |p: &glyphcraft_model::Param| {
        let key = param_names::key(p);
        stated.covers(&key.0) || replaced.contains(&key)
    };
    let property_named = |p: &glyphcraft_model::Property| properties.iter().any(|q| q.key == p.key);
    let mut out = font.clone();
    let info = std::sync::Arc::make_mut(&mut out.info);
    info.params.0.retain(|p| !param_named(p));
    info.params.0.extend(passed.iter().map(|p| (*p).clone()));
    info.properties.0.retain(|p| !property_named(p));
    info.properties.0.extend(properties.iter().map(|p| (*p).clone()));
    // A master's parameter or name stands in for the font's in the master's own build; in the
    // variable font the setting's wins over it, or the origin master's `panose` would replace the
    // setting's.
    if font.masters.iter().any(|m| m.params.0.iter().any(param_named) || m.properties.0.iter().any(property_named)) {
        for master in std::sync::Arc::make_mut(&mut out.masters).iter_mut() {
            master.params.0.retain(|p| !param_named(p));
            master.properties.0.retain(|p| !property_named(p));
        }
    }
    std::borrow::Cow::Owned(out)
}

/// `options` for the variable font of `setting`: the setting's Autohint stands in for the export
/// option, as an instance's does in a static font. A value that is not on or off is reported.
pub(crate) fn setting_options(font: &Font, setting: Option<usize>, options: &Options, warnings: &mut Vec<String>) -> Options {
    let mut options = options.clone();
    let name = glyphcraft_hinting::settings::AUTOHINT;
    if let Some(value) = setting.and_then(|s| font.instances.get(s)).and_then(|inst| inst.params.get(name)) {
        match glyphcraft_model::param_flag(value) {
            Some(on) => options.hinting.autohint = on,
            None => warnings.push(format!("the {name} parameter was not used: its value is not on or off")),
        }
    }
    options
}

/// The `public.fontInfo` overrides of a variable font: the designspace's, then its setting's.
pub(crate) struct PublicInfo(Vec<glyphcraft_model::plist::Value>);

impl PublicInfo {
    /// Puts the overrides into `resolved`; gives the keys that were not applied, each once.
    pub(crate) fn apply(&self, resolved: &mut glyphcraft_model::Resolved) -> Vec<String> {
        let mut skipped: Vec<String> = Vec::new();
        for info in &self.0 {
            for key in glyphcraft_model::ufo_instance::apply_public_font_info(info, resolved, &[]) {
                if !skipped.contains(&key) {
                    skipped.push(key);
                }
            }
        }
        skipped
    }
}

/// The overrides of the variable font of `setting`, with the family and style names they state put
/// into `vnames`.
pub(crate) fn public_names(font: &Font, setting: Option<usize>, origin: &str, vnames: &mut names::VariableNames) -> Result<PublicInfo, CompileError> {
    use glyphcraft_model::ufo_instance::PUBLIC_FONT_INFO;
    let public = PublicInfo(
        [font.info.user_data.get(PUBLIC_FONT_INFO), setting.and_then(|s| font.instances.get(s)).and_then(|i| i.user_data.get(PUBLIC_FONT_INFO))]
            .into_iter()
            .flatten()
            .cloned()
            .collect(),
    );
    if !public.0.is_empty() {
        let bare = Font { glyphs: Default::default(), ..font.clone() };
        let mut resolved = crate::drawing::resolve(&bare, &Target::Master(origin.to_string()))?;
        resolved.family_name.clone_from(&vnames.family);
        resolved.style_name.clone_from(&vnames.style);
        public.apply(&mut resolved);
        vnames.family = resolved.family_name;
        vnames.style = resolved.style_name;
    }
    Ok(public)
}

/// One source of the variable font other than the origin: a master, or a location where some
/// glyph has an intermediate layer.
struct Source {
    /// The master, for a master source.
    master: Option<String>,
    /// Internal coordinates.
    location: glyphcraft_interp::Location,
    normalized: Vec<f64>,
    glyphs: Vec<ResolvedGlyph>,
    index: HashMap<String, usize>,
    /// The global metrics there (`MVAR` for a master source, the vertical metrics of glyphs that
    /// state none).
    metrics: crate::info::GlobalMetrics,
}

impl Source {
    fn glyph(&self, name: &str) -> Option<(usize, &ResolvedGlyph)> {
        let &i = self.index.get(name)?;
        Some((i, self.glyphs.get(i)?))
    }
}

/// The glyphs of `prepared` at `target` after every stage before the outlines, with the global
/// metrics there.
fn source_glyphs(
    font: &Font,
    prepared: &Font,
    target: &Target,
    flavour: Flavour,
    options: &Options,
) -> Result<(Vec<ResolvedGlyph>, crate::info::GlobalMetrics), CompileError> {
    let mut resolved = crate::drawing::resolve(prepared, target)?;
    // A glyph this source lacks is still one of the font: the origin's glyphs are ([`of_origin_layer`]).
    for g in &mut resolved.glyphs {
        g.export = prepared.glyph(&g.name).is_some_and(|p| p.export);
    }
    let glyphs = crate::glyph_stages(Some(font), &mut resolved, flavour, options, &mut Vec::new())?;
    Ok((glyphs, crate::info::derive(&resolved, &options.style_name, &mut Vec::new()).metrics))
}

/// Splits the mixed glyphs of every source alike ([`crate::components_opt::split_mixed`]) and sets
/// `options` so that the origin's compile splits the same ones. `sources` and `options` come with
/// the splitting off.
fn split_sources(
    font: &Font,
    prepared: &Font,
    designspace: &glyphcraft_interp::Designspace,
    origin: &str,
    glyph_sources: &HashMap<String, glyphcraft_interp::GlyphSources>,
    sources: &mut [Source],
    options: &mut Options,
) -> Result<SplitGlyphs, CompileError> {
    let (mut drawn, _) = source_glyphs(font, prepared, &Target::Master(origin.to_string()), Flavour::TrueType, options)?;
    options.components.keep_mixed = decompose::unsplit_mixed(prepared, designspace, glyph_sources, &drawn, sources);
    options.components.split_mixed = true;
    let split = |glyphs: &mut Vec<ResolvedGlyph>| {
        let mut expansion = crate::Expansion::new(crate::MAX_EXPANDED_ELEMENTS);
        crate::components_opt::split_mixed(font, origin, glyphs, &options.components, &mut expansion)
    };
    split(&mut drawn)?;
    for s in sources {
        split(&mut s.glyphs)?;
        s.index = s.glyphs.iter().enumerate().map(|(i, g)| (g.name.clone(), i)).collect();
    }
    Ok(SplitGlyphs::of(prepared, &drawn))
}

/// Reads one global metric.
type Metric = fn(&crate::info::GlobalMetrics) -> f64;

/// The `MVAR` value tags and the metric each one varies.
const MVAR_TAGS: [(&[u8; 4], Metric); 28] = [
    (b"cpht", |m| m.cap_height),
    (b"hasc", |m| m.typo_ascender),
    (b"hcla", |m| m.win_ascent),
    (b"hcld", |m| m.win_descent),
    (b"hcof", |m| m.caret_offset),
    (b"hcrn", |m| m.caret_slope_run),
    (b"hcrs", |m| m.caret_slope_rise),
    (b"hdsc", |m| m.typo_descender),
    (b"hlgp", |m| m.typo_line_gap),
    (b"sbxo", |m| m.subscript_x_offset),
    (b"sbxs", |m| m.subscript_x_size),
    (b"sbyo", |m| m.subscript_y_offset),
    (b"sbys", |m| m.subscript_y_size),
    (b"spxo", |m| m.superscript_x_offset),
    (b"spxs", |m| m.superscript_x_size),
    (b"spyo", |m| m.superscript_y_offset),
    (b"spys", |m| m.superscript_y_size),
    (b"stro", |m| m.strikeout_position),
    (b"strs", |m| m.strikeout_size),
    (b"undo", |m| m.underline_position),
    (b"unds", |m| m.underline_thickness),
    (b"vasc", |m| m.vhea_ascender),
    (b"vcof", |m| m.vhea_caret_offset),
    (b"vcrn", |m| m.vhea_caret_slope_run),
    (b"vcrs", |m| m.vhea_caret_slope_rise),
    (b"vdsc", |m| m.vhea_descender),
    (b"vlgp", |m| m.vhea_line_gap),
    (b"xhgt", |m| m.x_height),
];

/// Keeps the invisible open corners of the glyphs whose sources do not all have the same ones.
fn keep_uneven_corners(
    font: &Font,
    origin: &str,
    sources: &HashMap<String, glyphcraft_interp::GlyphSources>,
    options: &mut Options,
    notes: &mut Vec<String>,
) {
    let kept = crate::components_opt::uneven_open_corners(font, origin, sources.values(), &options.components);
    if !kept.is_empty() {
        let mut names: Vec<&str> = kept.iter().map(String::as_str).collect();
        names.sort_unstable();
        names.truncate(MAX_NAMED_GLYPHS);
        notes.push(format!("open corners were kept in glyphs whose masters do not all have the same ones: {}", names.join(", ")));
    }
    options.components.keep_open_corners = kept;
}

/// The `MVAR` values of the masters: the origin's metrics first, then each master source's, those that
/// give only their glyphs ([`Font::gives_only_glyphs`]) left out.
fn mvar_values(font: &Font, origin: &crate::info::GlobalMetrics, sources: &[Source]) -> Result<Vec<(Tag, VarValue)>, CompileError> {
    // Masters that share a location (or the origin's) give one value.
    let mut masters: Vec<(&[f64], &crate::info::GlobalMetrics)> = Vec::new();
    for s in sources {
        let Some(id) = &s.master else { continue };
        if font.masters.iter().any(|m| m.id == *id && font.gives_only_glyphs(m)) {
            continue;
        }
        if s.normalized.iter().any(|v| *v != 0.0) && !masters.iter().any(|(l, _)| *l == s.normalized.as_slice()) {
            masters.push((s.normalized.as_slice(), &s.metrics));
        }
    }
    let mut locations = vec![vec![0.0; sources.first().map_or(0, |s| s.normalized.len())]];
    locations.extend(masters.iter().map(|m| m.0.to_vec()));
    let mut models = gvar::Models::default();
    let bad = |e: String| CompileError::Table { table: "MVAR", message: e };
    let model = models.get(&locations).map_err(bad)?;
    let mut out = Vec::with_capacity(MVAR_TAGS.len());
    for (tag, get) in MVAR_TAGS {
        let mut values = vec![vec![ot_round(get(origin))]];
        values.extend(masters.iter().map(|m| vec![ot_round(get(m.1))]));
        let mut deltas = Vec::new();
        for (region, d) in gvar::region_deltas(model, &values).map_err(bad)? {
            let d = d.first().copied().unwrap_or(0.0);
            if !gvar::fits_i16(d) {
                return Err(bad(format!("a delta of {d} units for `{}` does not fit the table", String::from_utf8_lossy(tag))));
            }
            if d != 0.0 {
                deltas.push((region, d as i32));
            }
        }
        out.push((Tag::new(tag), VarValue { default: ot_round(get(origin)) as i32, deltas }));
    }
    Ok(out)
}

/// `font` interpolated at `location` (internal coordinates of `designspace`), as a font with one
/// master there. The glyphs in `left_out` (those Keep or Remove Glyphs leave out of the export)
/// are interpolated as glyphs that do not export, so incompatible layers give their nearest layer
/// instead of an error; their export flags are kept. A designspace's own rules do not apply: the
/// variable font switches those glyphs itself. Masters that are no sources of `designspace` (those
/// a setting disables, or outside its part of the axes) take no part.
fn font_at(
    font: &Font,
    designspace: &glyphcraft_interp::Designspace,
    location: &glyphcraft_interp::Location,
    left_out: &HashSet<String>,
) -> Result<Font, CompileError> {
    let origin =
        designspace.origin().and_then(|o| font.masters.get(o.index)).ok_or(CompileError::NotYetImplemented("a designspace without an origin"))?;
    let mut at = origin.location.in_order(&font.axes).into_owned();
    for (axis, v) in designspace.axes().iter().zip(&location.0) {
        if at.len() <= axis.font_axis {
            at.resize(axis.font_axis + 1, 0.0);
        }
        if let Some(slot) = at.get_mut(axis.font_axis) {
            *slot = *v;
        }
    }
    let mut probe = font.clone();
    if designspace.masters().len() < font.masters.len() {
        std::sync::Arc::make_mut(&mut probe.masters).retain(|m| designspace.master(&m.id).is_some());
        let id = glyphcraft_model::plist::Value::String(glyphcraft_model::plist::Str::new(origin.id.clone()));
        std::sync::Arc::make_mut(&mut probe.info).params.set(glyphcraft_model::axes::ORIGIN, id);
    }
    set_export(&mut probe, left_out, false);
    if font.extra.get(glyphcraft_model::Family::Designspace, "document").is_some() {
        std::sync::Arc::make_mut(&mut probe.extra).remove(glyphcraft_model::Family::Designspace, "document");
    }
    std::sync::Arc::make_mut(&mut probe.instances).push(glyphcraft_model::Instance {
        name: "intermediate".into(),
        location: font.axes.at(at),
        exports: false,
        ..Default::default()
    });
    let index = probe.instances.len() - 1;
    // The probe still states the whole range of an axis the variable font narrows, which its
    // masters no longer reach.
    let options = glyphcraft_interp::InterpOptions { keep_origin: true, ..glyphcraft_interp::instance::options_for(&probe, index)? };
    let mut at = glyphcraft_interp::instance::instance_font(&probe, index, &options)?;
    set_export(&mut at, left_out, true);
    Ok(at)
}

/// `font` with the glyphs that the origin lacks not exported, when the origin is a source that names a
/// layer ([`glyphcraft_model::Master::own_layer`]): the layer has the glyphs of the font, as in a
/// static build of that source. `None` when there is nothing to leave out.
fn of_origin_layer(font: &Font, origin: &str) -> Option<Font> {
    font.masters.iter().find(|m| m.id == origin)?.own_layer()?;
    let lacking: HashSet<String> = font.glyphs.iter().filter(|g| g.export && g.layer(origin).is_none()).map(|g| g.name.clone()).collect();
    if lacking.is_empty() {
        return None;
    }
    let mut out = font.clone();
    set_export(&mut out, &lacking, false);
    Some(out)
}

/// Sets the export flag of the glyphs of `font` named in `names`.
pub(crate) fn set_export(font: &mut Font, names: &HashSet<String>, export: bool) {
    for name in names {
        if let Ok(mut g) = font.glyph_mut(name) {
            g.export = export;
        }
    }
}

/// A glyph's vertical phantom points at one source: the y of its vertical origin and of the
/// bottom of its vertical advance, both 0 in a font without vertical metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Vertical {
    top: f64,
    bottom: f64,
}

impl Vertical {
    /// From a layer's own vertical width and origin, each falling back to `metrics`, with the
    /// values `vmtx` would write (`compile.verticalMetrics`).
    fn new(width: Option<f64>, origin: Option<f64>, metrics: &crate::info::GlobalMetrics) -> Vertical {
        let (top, bottom) = metrics.vertical_box(width, origin);
        Vertical { top, bottom }
    }
}

/// The feature code's `table vmtx` overrides (`fea.table.vmtx`), with the axis tags of the
/// normalised locations they are read at, in `fvar` order.
struct CodeVmtx<'a> {
    values: &'a glyphcraft_fea::VmtxValues,
    axes: &'a [Tag],
}

impl CodeVmtx<'_> {
    /// `base`, the vertical phantoms of glyph `i` at `location`, with the code's origin and
    /// advance for the glyph put in.
    fn vertical(&self, i: usize, base: Vertical, location: &[f64]) -> Vertical {
        let Some(id) = u16::try_from(i).ok().map(write_fonts::types::GlyphId16::new) else { return base };
        let (origin, advance) = (self.values.origins.get(&id), self.values.advances.get(&id));
        if origin.is_none() && advance.is_none() {
            return base;
        }
        let at: Vec<(Tag, f64)> = self.axes.iter().copied().zip(location.iter().copied()).collect();
        let top = origin.map_or(base.top, |m| f64::from(m.at(&at)));
        let height = advance.map_or(base.top - base.bottom, |m| f64::from(m.at(&at).max(0)));
        Vertical { top, bottom: top - height }
    }

    /// Puts the code's value of each glyph it sets into `values` (one per glyph, in glyph order).
    fn replace(&self, values: &mut [VarValue], code: &std::collections::BTreeMap<write_fonts::types::GlyphId16, glyphcraft_fea::Metric>) {
        for (id, metric) in code {
            if let Some(v) = values.get_mut(usize::from(id.to_u16())) {
                *v = mvar::code_value(metric, self.axes);
            }
        }
    }
}

/// The phantom points of a glyph of horizontal advance `advance`: left and right, top and bottom.
fn phantoms(advance: f64, vertical: Vertical) -> [(f64, f64); gvar::PHANTOM_POINTS] {
    [(0.0, 0.0), (ot_round(advance), 0.0), (0.0, vertical.top), (0.0, vertical.bottom)]
}

/// The phantom points at the end of a glyph's point list (zeros when it is too short).
fn phantoms_of(points: &[(f64, f64)]) -> [(f64, f64); gvar::PHANTOM_POINTS] {
    points.last_chunk().copied().unwrap_or_default()
}

/// The y of the vertical origin, which a CFF2 font keeps in `VORG` and `VVAR`.
fn vertical_origin(points: &[(f64, f64)]) -> f64 {
    let [_, _, top, _] = phantoms_of(points);
    top.1
}

fn vertical_advance(points: &[(f64, f64)]) -> f64 {
    let [_, _, top, bottom] = phantoms_of(points);
    top.1 - bottom.1
}

fn horizontal_advance(points: &[(f64, f64)]) -> f64 {
    let [_, right, _, _] = phantoms_of(points);
    right.0
}

/// The origin master's id, and the masters and axes feature code is compiled with, in the variable font of the whole
/// designspace: for checking the code on its own. Refused where [`compile_variable`] refuses the designspace, but not for an axis that
/// turns back, which has nothing to do with the code.
pub fn feature_layout(font: &Font) -> Result<(String, VarLayout, FeatureAxes), CompileError> {
    let designspace = glyphcraft_interp::Designspace::for_discrete(font, &[])?;
    if !designspace.axes().iter().any(|a| a.external.minimum < a.external.maximum) || source_count(&designspace) < 2 {
        return Err(CompileError::Table { table: "fvar", message: "a variable font needs two masters and an axis with a range".into() });
    }
    let origin = designspace.origin().cloned().ok_or(CompileError::NotYetImplemented("a designspace without an origin"))?;
    let axes: Vec<Tag> = VarAxes::from_designspace(&designspace)?.axes.into_iter().map(|a| a.tag).collect();
    let mut masters = vec![VarMaster { id: origin.id.clone(), location: vec![0.0; axes.len()] }];
    for m in designspace.masters().iter().filter(|m| m.id != origin.id) {
        masters.push(VarMaster { id: m.id.clone(), location: designspace.to_normalized(&m.location)?.0 });
    }
    let feature_axes = FeatureAxes::of_design(font, &designspace)?;
    let layout = VarLayout::new(axes, masters).map_err(|e| CompileError::Table { table: "GPOS", message: e.to_string() })?;
    Ok((origin.id, layout.in_part(feature_axes.part.is_some()), feature_axes))
}

/// Compiles the variable font of `setting` (an index into `Font::instances`; `None` for the
/// whole designspace). Refuses incompatible glyphs, a designspace without a usable origin, an axis
/// that turns back ([`turned_axes`]), and everything the static compile refuses.
pub fn compile_variable(font: &Font, setting: Option<usize>, options: &Options, var: &VariableOptions) -> Result<VariableFont, CompileError> {
    crate::parallel::with(options.threads, || variable_font(font, setting, options, var))
}

/// [`compile_variable`] under the thread limit of its options.
fn variable_font(font: &Font, setting: Option<usize>, options: &Options, var: &VariableOptions) -> Result<VariableFont, CompileError> {
    font.check()?;
    let flavour = if var.flavour == VarFlavour::Cff2 { Flavour::Cff } else { Flavour::TrueType };
    let mut notes: Vec<String> = Vec::new();
    let filtered = crate::source_filters::apply(font, &mut notes)?;
    let font = setting_font(&filtered, setting);
    let font: &Font = &font;
    let designspace = variable_designspace(font, setting)?;
    let faults = designspace.axis_faults(font);
    if !faults.is_empty() {
        return Err(CompileError::AxisTurnsBack(faults));
    }
    notes.extend(designspace.warnings().iter().cloned().chain(designspace.origin_gap()));
    let cross_axis = avar::cross_axis_mappings(font, &designspace, &mut notes);
    // Layers left out of interpolation are no sources of their glyph; where another glyph draws
    // it at that master, its interpolated drawing stands in, and what is built on it follows.
    crate::not_drawn::warn_variable(font, &designspace, options, &mut notes);
    let drawn = crate::followers::drawn_in(font, &designspace, options.glyph_data.0.as_ref())?;
    let font: &Font = drawn.as_ref().unwrap_or(font);
    let origin = designspace.origin().cloned().ok_or(CompileError::NotYetImplemented("a designspace without an origin"))?;
    let axis_count = u16::try_from(designspace.axes().len()).map_err(|_| CompileError::Table { table: "fvar", message: "too many axes".into() })?;
    let of_layer = of_origin_layer(font, &origin.id);
    let font: &Font = of_layer.as_ref().unwrap_or(font);

    let renamed = crate::export_params::renamed_masters(font, &origin.id, options, &mut notes)?;
    let font: &Font = renamed.as_ref().unwrap_or(font);
    let left_out = refuse_incompatible(font, &designspace, options)?;

    let mut options = setting_options(font, setting, options, &mut notes);
    options.remove_overlap = false;
    // A composite's advance can differ from its component's at another source, and the flag
    // would make glyf and gvar give the component's (`compile.useMyMetrics`).
    options.use_my_metrics = false;
    if options.glyph_data.0.is_none()
        && let Ok(data) = glyphcraft_model::glyphdata::GlyphData::new()
    {
        options.glyph_data = crate::DataRef(Some(std::sync::Arc::new(data)));
    }
    let mut vnames = names::variable_names(font, setting)?;
    let public = public_names(font, setting, &origin.id, &mut vnames)?;
    options.style_name.clone_from(&vnames.style);

    // Alternate layers: their glyphs join the font as glyphs of their own, and their ranges
    // become feature variations of the layout stage.
    let aligned = featvar::align_alternate_layers(font, &mut notes)?;
    let font: &Font = aligned.as_ref().unwrap_or(font);
    let alternates = featvar::AlternateRules::of(font, &designspace, &mut notes)?;
    let with_brackets = featvar::with_bracket_glyphs(font, &designspace)?;
    let font: &Font = match &with_brackets {
        Some((font, made)) => {
            options.alternates.clone_from(made);
            font
        }
        None => font,
    };

    // A component keeps the colours of a glyph that does not export.
    let colored = glyphcraft_color::inline::inline_left_out(font, &|name| font.glyph(name).is_some_and(|g| g.export), &mut notes);
    let font: &Font = colored.as_ref().unwrap_or(font);

    // Colour layer glyphs become glyphs of the font here, so they vary as any glyph does.
    let switches = glyphcraft_color::export::read_switches(font, &Target::Master(origin.id.clone())).unwrap_or_default();
    let split = crate::color::variable::split_layer_glyphs(font, &designspace, &switches, &options, &mut notes)?;
    let prepared = crate::prepare_drawn(split.as_ref().unwrap_or(font), &mut notes);
    let prepared: &Font = &prepared;
    let mut glyph_sources: HashMap<String, glyphcraft_interp::GlyphSources> = HashMap::new();
    for g in prepared.glyphs.iter() {
        crate::check_stop()?;
        glyph_sources.insert(g.name.clone(), glyphcraft_interp::GlyphSources::of(prepared, &designspace, &g.name)?);
    }

    keep_uneven_corners(prepared, &origin.id, &glyph_sources, &mut options, &mut notes);
    options.components.contour_orders = crate::source_filters::contour_orders(prepared, &origin.id)?;
    // Whether a mixed glyph can be split is known once every source is drawn (`split_sources`).
    let split_mixed = std::mem::take(&mut options.components.split_mixed) && flavour == Flavour::TrueType;

    // The sources besides the origin: the other masters, then each intermediate location.
    let mut sources: Vec<Source> = Vec::new();
    let mut add = |master: Option<String>,
                   location: glyphcraft_interp::Location,
                   (glyphs, metrics): (Vec<ResolvedGlyph>, crate::info::GlobalMetrics)|
     -> Result<(), CompileError> {
        let normalized = designspace.to_normalized(&location)?.0;
        let index = glyphs.iter().enumerate().map(|(i, g)| (g.name.clone(), i)).collect();
        sources.push(Source { master, location, normalized, glyphs, index, metrics });
        Ok(())
    };
    let samples = hoi::Samples::plan(prepared, &designspace, &glyph_sources, &mut notes)?;
    // At each location only the glyphs with a source there, and what they are drawn with.
    let places = reduce::places(&designspace, prepared.glyphs.iter().filter_map(|g| glyph_sources.get(&g.name)))?;
    let outside = places.iter().filter(|p| !p.inside);
    notes.extend(outside.map(|p| format!("intermediate layers at {:?} lie outside the axes of this variable font and were left out", p.location.0)));
    let layers = prepared.glyphs.iter().flat_map(|g| &g.layers).filter(|l| !l.is_master_layer() && designspace.master(&l.master).is_some());
    let dropped = layers.filter(|l| designspace.is_on_dropped_axis(|i| l.info.attrs.coordinates.at_place(&prepared.axes, i))).count();
    if dropped > 0 {
        notes.push(format!(
            "{dropped} {left}",
            left = glyphcraft_model::noun(
                dropped,
                "intermediate layer stands on an axis this variable font has not without the masters left out; it was left out too",
                "intermediate layers stand on axes this variable font has not without the masters left out; they were left out too"
            )
        ));
    }
    let mut drawn: Vec<(glyphcraft_interp::Location, Vec<String>)> =
        places.into_iter().filter(|p| p.inside).map(|p| (p.location, p.glyphs)).collect();
    let curved: Vec<glyphcraft_interp::Location> = samples.locations.iter().filter(|l| !drawn.iter().any(|(d, _)| d == *l)).cloned().collect();
    drawn.extend(curved.into_iter().map(|l| (l, Vec::new())));
    let mut reducer = reduce::Reducer::new(prepared);
    // The fonts the sources are drawn from: every master's first, then each location's own.
    let mut fonts = vec![prepared.clone()];
    let mut stroked: Vec<strokes::Drawn> =
        designspace.masters().iter().map(|m| strokes::Drawn { font: 0, master: m.id.clone(), label: m.label.clone() }).collect();
    let mut intermediate_locations = Vec::with_capacity(drawn.len());
    for (location, glyphs) in drawn {
        crate::check_stop()?;
        let reduced = reducer.reduced(glyphs.iter().map(String::as_str).chain(samples.drawn_at(&location)))?;
        let mut at = font_at(&reduced, &designspace, &location, &left_out)?;
        samples.place(&mut at, &location);
        let Target::Master(master) = at.default_target()? else {
            return Err(CompileError::NotYetImplemented("an intermediate source without a master"));
        };
        stroked.push(strokes::Drawn { font: fonts.len(), master, label: format!("the location {:?}", location.0) });
        fonts.push(at);
        intermediate_locations.push(location);
    }
    let expanded = strokes::expand_strokes(&mut fonts, &stroked, &strokes::drawn_glyphs(prepared, &left_out), &mut notes)?;
    // Stroke pieces cross at their corners; erasing those would not leave every source the same.
    options.components.keep_open_corners.extend(expanded);
    let mut fonts = fonts.into_iter();
    let expanded = fonts.next().ok_or(CompileError::NotYetImplemented("a designspace without sources"))?;
    for m in designspace.masters().iter().filter(|m| m.id != origin.id) {
        crate::check_stop()?;
        add(Some(m.id.clone()), m.location.clone(), source_glyphs(font, &expanded, &Target::Master(m.id.clone()), flavour, &options)?)?;
    }
    for ((at, location), drawn) in fonts.zip(intermediate_locations).zip(stroked.iter().skip(designspace.masters().len())) {
        crate::check_stop()?;
        add(None, location, source_glyphs(&at, &at, &Target::Master(drawn.master.clone()), flavour, &options)?)?;
    }

    let split = if split_mixed {
        split_sources(font, prepared, &designspace, &origin.id, &glyph_sources, &mut sources, &mut options)?
    } else {
        SplitGlyphs::default()
    };

    // The masters the generated kerning and mark positions vary with: the origin, then each
    // other master source.
    let layout_axes: Vec<Tag> = VarAxes::from_designspace(&designspace)?.axes.into_iter().map(|a| a.tag).collect();
    let feature_axes = FeatureAxes::of_design(font, &designspace)?;
    let mut layout_masters = vec![VarMaster { id: origin.id.clone(), location: vec![0.0; layout_axes.len()] }];
    layout_masters.extend(sources.iter().filter_map(|s| Some(VarMaster { id: s.master.clone()?, location: s.normalized.clone() })));
    // The locations of intermediate layers, where the anchors of the glyphs with a layer vary too.
    let places = || sources.iter().filter(|s| s.master.is_none());
    let mut prefix = String::from("intermediate ");
    while layout_masters.iter().any(|m| m.id.starts_with(&prefix)) {
        prefix.push(' ');
    }
    let intermediate = places().enumerate().map(|(k, s)| VarMaster { id: format!("{prefix}{k}"), location: s.normalized.clone() }).collect();
    let var_layout = VarLayout::new(layout_axes, layout_masters)
        .and_then(|l| l.with_intermediate(intermediate))
        .map_err(|e| CompileError::Table { table: "GPOS", message: e.to_string() })?
        .in_part(feature_axes.part.is_some());

    let mut resolved = crate::drawing::resolve(&expanded, &Target::Master(origin.id.clone()))?;
    vnames.apply(font, setting, &designspace, &mut resolved);
    notes.append(&mut vnames.warnings);
    // The overrides are laid over the finished font, as ufo2ft's `InfoCompiler` does (MIT): the
    // metrics vary as they do between the masters, whose own values the overrides do not touch.
    let own_metrics =
        if public.0.is_empty() { None } else { Some(source_glyphs(font, &expanded, &Target::Master(origin.id.clone()), flavour, &options)?.1) };
    notes.extend(crate::drawing::public_info_note(public.apply(&mut resolved)));
    let gvar_options = gvar::GvarOptions { optimize: var.optimize_deltas.unwrap_or_else(|| optimize_deltas(font)) };
    let static_names = static_names(&resolved, &options.style_name);
    // The axis, instance and `STAT` names take their IDs before the layout stage, so the feature
    // code's names start above them, as in fontc.
    let named = name_tables(font, &designspace, &VarAxes::from_designspace(&designspace)?, &vnames, static_names, &resolved)?;
    notes.extend(named.warnings.iter().cloned());
    let variable_layout = crate::layout::VariableLayout {
        layout: &var_layout,
        masters: sources
            .iter()
            .filter_map(|s| {
                Some(crate::layout::OtherMaster { id: s.master.as_deref()?, glyphs: s.glyphs.iter().map(|g| (g.name.as_str(), g)).collect() })
            })
            .collect(),
        designspace: &designspace,
        feature_axes: &feature_axes,
        glyph_sources: &glyph_sources,
        locations: places().map(|s| s.location.clone()).collect(),
        alternates: alternates.as_ref(),
        first_name_id: first_name_id_after(&named.names),
    };
    // The masters `cvar` varies with: each master source and its normalized location.
    let cvar_masters: Vec<(String, Vec<f64>)> = sources.iter().filter_map(|s| Some((s.master.clone()?, s.normalized.clone()))).collect();
    let ctx = Outlines {
        designspace: &designspace,
        prepared,
        origin: &origin.id,
        sources: &sources,
        glyph_sources: &glyph_sources,
        samples: &samples,
        split: &split,
        flavour,
        keep_implied: false,
    };
    let mut stage = |origin_resolved: &glyphcraft_model::Resolved,
                     glyphs: &[ResolvedGlyph],
                     settings: &crate::outline::Settings,
                     code: &glyphcraft_fea::Compiled,
                     warnings: &mut Vec<String>|
     -> Result<(Vec<Prepared>, crate::Extra), CompileError> {
        let programs = flavour == Flavour::TrueType && crate::tt_hints::compiles_glyph_programs(prepared, origin_resolved, &options);
        let own_programs = flavour == Flavour::TrueType && crate::tt_hints::writes_own_programs(prepared, origin_resolved, &options);
        let info = crate::info::derive(origin_resolved, &options.style_name, &mut Vec::new());
        let metrics = own_metrics.as_ref().unwrap_or(&info.metrics);
        let vertical = info.vertical.then_some(metrics);
        let axes = VarAxes::from_designspace(&designspace)?;
        let axis_tags: Vec<Tag> = axes.axes.iter().map(|a| a.tag).collect();
        let code_vmtx = CodeVmtx { values: &code.vmtx, axes: &axis_tags };
        let (outlines, per_glyph, cubic) =
            ctx.build(glyphs, settings, Programs { compiled: programs, own: own_programs }, vertical, Some(&code_vmtx), warnings)?;
        let mut extra =
            crate::Extra { overlap_compound: true, post_italic_angle: vnames.post_italic_angle(&designspace, origin_resolved), ..Default::default() };
        if flavour == Flavour::Cff {
            let masters = cff2::master_privates(prepared, origin_resolved, &sources, warnings)?;
            let ids: Vec<String> = designspace.masters().iter().map(|m| m.id.clone()).collect();
            let font_dicts = cff2::FontDicts::read(prepared, warnings);
            let hints = cff2::HintContext::new(prepared, &ids, &options.hinting, font_dicts.as_ref(), warnings)?;
            let fractional = crate::export_params::fractional_coordinates(Some(prepared), &origin_resolved.params);
            let rounding = cff2::Cff2Rounding::new(options.cff.round_tolerance, fractional);
            let upm = crate::info::declared_units_per_em(origin_resolved, &mut Vec::new());
            let cff2_font = cff2::cff2_font(axis_count, &cubic, &masters, upm, hints.as_ref(), font_dicts.as_ref(), rounding, warnings)?;
            let built = cff2::write(&cff2_font, warnings)?;
            if options.cff.warn_unhinted {
                let unhinted = |g: &glyphcraft_cff::cff2::Cff2Glyph| {
                    !g.path.is_empty() && (g.hints.as_ref().is_none_or(glyphcraft_cff::cff2::Cff2Hints::is_empty) || built.unhinted.contains(&g.name))
                };
                warnings.extend(crate::cff_hints::unhinted_warning(cff2_font.glyphs.iter().map(|g| (g.name.as_str(), unhinted(g)))));
            }
            extra.cff2 = Some(built);
        } else {
            let gvar = gvar::build_gvar(axis_count, &per_glyph, &gvar_options)?;
            extra.cvar = Some(cvar::CvarMasters { axis_count, origin: origin_resolved.master.clone(), masters: cvar_masters.clone() });
            extra.tables.push((
                Tag::new(b"gvar"),
                write_fonts::dump_table(&gvar).map_err(|e| CompileError::Table { table: "gvar", message: e.to_string() })?,
            ));
        }
        let advances = metric_values(&per_glyph, "HVAR", horizontal_advance)?;
        let NameTables { fvar, stat, names, localized, .. } = &named;
        let dump = |tag: &'static str, r: Result<Vec<u8>, write_fonts::error::Error>| {
            r.map_err(|e| CompileError::Table { table: tag, message: e.to_string() })
        };
        extra.tables.push((Tag::new(b"fvar"), dump("fvar", write_fonts::dump_table(fvar))?));
        // Cross-axis mappings make the table version 2; when they cannot be written, version 1
        // still is and the reason joins the warnings.
        let avar = match avar::build_avar_with(&axes, &cross_axis) {
            Ok(avar) => avar,
            Err(e) => {
                warnings.push(format!("the cross-axis mappings are left out of avar: {e}"));
                avar::build_avar(&axes)?
            }
        };
        if let Some(avar) = avar {
            extra.tables.push((Tag::new(b"avar"), dump("avar", write_fonts::dump_table(&avar))?));
        }
        if advances.iter().any(|a| !a.deltas.is_empty()) {
            extra.tables.push((Tag::new(b"HVAR"), dump("HVAR", write_fonts::dump_table(&hvar::build_hvar(axis_count, &advances)?))?));
        }
        if vertical.is_some() {
            let mut heights = metric_values(&per_glyph, "VVAR", vertical_advance)?;
            code_vmtx.replace(&mut heights, &code.vmtx.advances);
            let mut origins = (flavour == Flavour::Cff).then(|| metric_values(&per_glyph, "VVAR", vertical_origin)).transpose()?;
            if let Some(origins) = origins.as_mut() {
                code_vmtx.replace(origins, &code.vmtx.origins);
            }
            let vvar = hvar::build_vvar(axis_count, &heights, origins.as_deref())?;
            extra.tables.push((Tag::new(b"VVAR"), dump("VVAR", write_fonts::dump_table(&vvar))?));
        }
        let metrics = mvar::with_code_values(mvar_values(font, metrics, &sources)?, &code.metric_variations, &axis_tags);
        if let Some(mvar) = mvar::build_mvar(axis_count, &metrics)? {
            extra.tables.push((Tag::new(b"MVAR"), dump("MVAR", write_fonts::dump_table(&mvar))?));
        }
        if let Some(stat) = stat {
            extra.tables.push((Tag::new(b"STAT"), dump("STAT", write_fonts::dump_table(stat))?));
        }
        extra.names.clone_from(names);
        extra.localized_names.clone_from(localized);
        Ok((outlines, extra))
    };
    let mut compiled = crate::compile_stages_with(Some(font), resolved, flavour, &options, Some(&mut stage), Some(&variable_layout))?;
    notes.append(&mut compiled.warnings);
    compiled.warnings = notes;
    Ok(VariableFont { compiled, setting, file_stem: vnames.file_stem })
}

/// Preflight (`compatibility.exportBlocked`): every exported glyph, and every glyph one draws as a
/// component, is compatible in every master of `designspace`, or the compile is refused, naming the
/// glyphs. Gives the glyphs whose export
/// flag is set that Keep or Remove Glyphs leave out.
pub(crate) fn refuse_incompatible(
    font: &Font,
    designspace: &glyphcraft_interp::Designspace,
    options: &Options,
) -> Result<HashSet<String>, CompileError> {
    let output = Output::of(font, designspace, options)?;
    let named = |glyph: String| match crate::left_out::built_from(font, &glyph).filter(|_| !output.exported.contains(glyph.as_str())) {
        Some(user) => format!("{glyph} (left out, but {user} is built from it)"),
        None => glyph,
    };
    let mut incompatible: Vec<String> = incompatible(font, designspace, &output)?.into_iter().map(|(glyph, _)| named(glyph)).collect();
    if incompatible.is_empty() {
        return Ok(font.glyphs.iter().filter(|g| g.export && !output.exported.contains(&g.name)).map(|g| g.name.clone()).collect());
    }
    let count = incompatible.len();
    incompatible.truncate(MAX_NAMED_GLYPHS);
    let more = if count > MAX_NAMED_GLYPHS { format!(" and {} more", count - MAX_NAMED_GLYPHS) } else { String::new() };
    Err(CompileError::Incompatible(format!("{}{more}", incompatible.join(", "))))
}

/// The glyphs whose drawing reaches a variable font, read at its origin master.
struct Output {
    /// Those it exports after Export, Keep and Remove Glyphs: a glyph those lists leave out cannot
    /// block the export by itself, and one Export Glyphs adds is checked.
    exported: HashSet<String>,
    /// The exported glyphs and, at any depth, the glyphs their components draw.
    drawn: HashSet<String>,
}

impl Output {
    fn of(font: &Font, designspace: &glyphcraft_interp::Designspace, options: &Options) -> Result<Self, CompileError> {
        let target = match designspace.origin() {
            Some(origin) => Target::Master(origin.id.clone()),
            None => font.default_target()?,
        };
        let (names, edited) = crate::export_params::exported_set(font, font.resolve(&target)?, options)?;
        let exported: HashSet<String> = crate::left_out::exported(&names, &edited).collect();
        let drawn = crate::left_out::reached(&names, &edited, exported.iter().cloned().collect(), |name, bases| {
            let pinned = pinned_bases(font, name);
            bases.retain(|base| !pinned.contains(base.as_str()) && !is_smart(font, base));
        });
        Ok(Self { exported, drawn })
    }
}

/// The glyphs whose components in the glyph `name` are pinned to a layer. [`crate::prepare_source`]
/// writes these components, and smart ones ([`is_smart`]), as paths of each master, so what they
/// draw is compared as part of `name`.
fn pinned_bases<'a>(font: &'a Font, name: &str) -> HashSet<&'a str> {
    let layers = font.glyph(name).into_iter().flat_map(|g| &g.layers).filter(|l| !l.is_backup_layer());
    let components = layers.flat_map(|l| l.shapes.iter().map(move |s| (l, s)));
    components
        .filter_map(|(l, s)| match s {
            Shape::Component(c) if is_redirected(font, c, l) => Some(c.glyph.as_str()),
            _ => None,
        })
        .collect()
}

/// Whether the glyph `base` has smart settings.
fn is_smart(font: &Font, base: &str) -> bool {
    font.glyph(base).is_some_and(|g| !g.info.parts.is_empty())
}

/// The glyphs `output` draws whose shapes are not compatible in every master of `designspace`, each
/// with the differences found first. Anchors may differ: each varies over the layers that have it.
fn incompatible(
    font: &Font,
    designspace: &glyphcraft_interp::Designspace,
    output: &Output,
) -> Result<Vec<(String, Vec<glyphcraft_interp::Mismatch>)>, CompileError> {
    let scope = glyphcraft_interp::MasterPairs { masters: designspace.masters().iter().map(|m| m.id.clone()).collect(), indicators: true };
    let mut out = Vec::new();
    for g in font.glyphs.iter().filter(|g| output.drawn.contains(&g.name)) {
        let sources = glyphcraft_interp::GlyphSources::of(font, designspace, &g.name)?;
        let checked = glyphcraft_interp::compat::check_outlines(font, &sources, &scope);
        if !checked.ok {
            out.push((g.name.clone(), checked.first_mismatch));
        }
    }
    Ok(out)
}

/// The glyphs whose layers keep the variable font of `setting` (an index into
/// `Font::instances`; `None` for the whole designspace) from being made, each with the differences
/// found first: what [`compile_variable`] refuses the font for with the default options (Keep
/// and Remove Glyphs applied).
pub fn incompatible_glyphs(font: &Font, setting: Option<usize>) -> Result<Vec<(String, Vec<glyphcraft_interp::Mismatch>)>, CompileError> {
    in_designspace(font, setting, incompatible)
}

/// Refuses, as [`compile_variable`] does, the variable font of `setting` with more glyphs than one font file holds
/// (Keep and Remove Glyphs applied), `.notdef` counted. What the export makes itself, such as the shapes of color layers, is
/// not counted.
pub fn fits_in_one_file(font: &Font, setting: Option<usize>) -> Result<(), CompileError> {
    in_designspace(font, setting, |_, _, output| {
        let count = output.exported.len().saturating_add(usize::from(!output.exported.contains(crate::order::NOTDEF)));
        if count > crate::MAX_FONT_GLYPHS { Err(CompileError::TooManyGlyphs(count)) } else { Ok(()) }
    })
}

/// The axes of the variable font of `setting` that turn back, each with the reason
/// ([`glyphcraft_interp::Designspace::axis_faults`]): [`compile_variable`] refuses the font while there is one. Refused where
/// no designspace can be built.
pub fn turned_axes(font: &Font, setting: Option<usize>) -> Result<Vec<glyphcraft_interp::AxisFault>, CompileError> {
    let font = setting_font(font, setting);
    Ok(variable_designspace(&font, setting)?.axis_faults(&font))
}

/// The code points two glyphs of the variable font of `setting` share ([`crate::left_out::shared_codes`]):
/// [`compile_variable`] refuses the font while there is one. Refused where no designspace can be built.
pub fn shared_codes(font: &Font, setting: Option<usize>, options: &Options) -> Result<Vec<crate::preflight::SharedCode>, CompileError> {
    font.check()?;
    let font = setting_font(font, setting);
    let designspace = variable_designspace(&font, setting)?;
    let origin = designspace.origin().ok_or(CompileError::NotYetImplemented("a designspace without an origin"))?;
    crate::left_out::shared_codes(&font, font.resolve(&Target::Master(origin.id.clone()))?, options)
}

/// The paths that go astray between the drawings of the variable font of `setting`
/// ([`glyphcraft_interp::astray`]), of the glyphs it draws, in glyph order, with what
/// [`crate::prepare_source`] draws into them.
pub fn astray_paths(font: &Font, setting: Option<usize>) -> Result<Vec<glyphcraft_interp::astray::AstrayPath>, CompileError> {
    in_designspace(font, setting, |font, designspace, output| {
        let scope = glyphcraft_interp::MasterPairs { masters: designspace.masters().iter().map(|m| m.id.clone()).collect(), indicators: true };
        let mut out = Vec::new();
        let font: &Font = &crate::prepare_source(font, &mut Vec::new());
        for g in font.glyphs.iter().filter(|g| output.drawn.contains(&g.name)) {
            let sources = glyphcraft_interp::GlyphSources::of(font, designspace, &g.name)?;
            out.extend(glyphcraft_interp::astray::of_glyph(font, &sources, &scope));
        }
        Ok(out)
    })
}

/// The warning about the feature rules that the variable font of `setting` loses with the glyphs it
/// is made without, as [`compile_variable`] gives it: of the code the masters' feature files make together,
/// for the glyphs as Rename Glyphs calls them. `None` without such rules, or when the code does not
/// compile.
pub fn rules_left_out(font: &Font, setting: Option<usize>, options: &Options) -> Result<Option<String>, CompileError> {
    in_designspace(font, setting, |font, designspace, _| {
        let origin = designspace.origin().ok_or(CompileError::NotYetImplemented("a designspace without an origin"))?;
        let renamed = crate::export_params::renamed_masters(font, &origin.id, options, &mut Vec::new())?;
        let font: &Font = renamed.as_ref().unwrap_or(font);
        let output = Output::of(font, designspace, options)?;
        let mut resolved = font.resolve(&Target::Master(origin.id.clone()))?;
        let glyphs = std::mem::take(&mut resolved.glyphs).into_iter().filter(|g| output.exported.contains(&g.name)).collect();

        let axes: Vec<Tag> = VarAxes::from_designspace(designspace)?.axes.into_iter().map(|a| a.tag).collect();
        let mut masters = vec![VarMaster { id: origin.id.clone(), location: vec![0.0; axes.len()] }];
        for m in designspace.masters().iter().filter(|m| m.id != origin.id) {
            masters.push(VarMaster { id: m.id.clone(), location: designspace.to_normalized(&m.location)?.0 });
        }
        let feature_axes = FeatureAxes::of_design(font, designspace)?;
        let layout = VarLayout::new(axes, masters).map_err(|e| CompileError::Table { table: "GPOS", message: e.to_string() })?;
        let layout = layout.in_part(feature_axes.part.is_some());
        let variable = crate::layout::VariableLayout {
            layout: &layout,
            masters: Vec::new(),
            designspace,
            feature_axes: &feature_axes,
            glyph_sources: &HashMap::new(),
            locations: Vec::new(),
            alternates: None,
            first_name_id: 256,
        };
        Ok(crate::layout::rules_left_out_of(font, &resolved, glyphs, &variable, options))
    })
}

/// What `look` finds in the font the variable font of `setting` is made from, with its designspace
/// and the glyphs it draws.
fn in_designspace<T>(
    font: &Font,
    setting: Option<usize>,
    look: impl FnOnce(&Font, &glyphcraft_interp::Designspace, &Output) -> Result<T, CompileError>,
) -> Result<T, CompileError> {
    font.check()?;
    let font = setting_font(font, setting);
    let font: &Font = &font;
    let designspace = match setting {
        Some(s) => glyphcraft_interp::Designspace::for_setting(font, s)?,
        None => glyphcraft_interp::Designspace::for_discrete(font, &[])?,
    };
    // `look` asks for paths and places, which no glyph data changes.
    let drawn = crate::followers::drawn_in(font, &designspace, None)?;
    let font = drawn.as_ref().unwrap_or(font);
    look(font, &designspace, &Output::of(font, &designspace, &Options::default())?)
}

/// The masters and virtual masters of `designspace`: one master and a virtual master already
/// span an axis, whose outlines the glyphs' intermediate layers give (as fontc and fontmake
/// build it).
fn source_count(designspace: &glyphcraft_interp::Designspace) -> usize {
    designspace.masters().len() + designspace.virtual_masters().len()
}

/// The designspace of the variable font of `setting`, refused when no variable font can be built from it.
pub(crate) fn variable_designspace(font: &Font, setting: Option<usize>) -> Result<glyphcraft_interp::Designspace, CompileError> {
    let designspace = match setting {
        Some(s) => glyphcraft_interp::Designspace::for_setting(font, s)?,
        None => glyphcraft_interp::Designspace::for_discrete(font, &[])?,
    };
    if !designspace.axes().iter().any(|a| a.external.minimum < a.external.maximum) || source_count(&designspace) < 2 {
        return Err(CompileError::Table { table: "fvar", message: "a variable font needs two masters and an axis with a range".into() });
    }
    if designspace.origin().is_none() {
        return Err(glyphcraft_interp::InterpError::BadMasterSetup("the font has no masters".into()).into());
    }
    Ok(designspace)
}

/// The Windows names of the static tables of `resolved` in every language, their text as `resolved` holds it: `fvar` and `STAT` reuse
/// their IDs.
pub(crate) fn static_names(resolved: &glyphcraft_model::Resolved, style: &str) -> Vec<(NameId, u16, String)> {
    crate::info::derive(resolved, style, &mut Vec::new())
        .names
        .into_iter()
        .filter(|r| r.platform == 3)
        .map(|r| (NameId::new(r.id), r.language, r.text))
        .collect()
}

/// The tables of a variable font that name its instances and axis values, and what they were built from.
pub(crate) struct NameTables {
    pub fvar: write_fonts::tables::fvar::Fvar,
    pub stat: Option<write_fonts::tables::stat::Stat>,
    pub instances: Vec<VarInstance>,
    pub stat_input: Option<stat::StatInput>,
    /// The records they add to the `name` table ([`crate::info::add_names`]), with the font's own PostScript names.
    pub names: Vec<(u16, String)>,
    /// The records of those names in other languages: ID, Windows language id, text.
    pub localized: Vec<(u16, u16, String)>,
    /// Translations left out.
    pub warnings: Vec<String>,
}

pub(crate) fn name_tables(
    font: &Font,
    designspace: &glyphcraft_interp::Designspace,
    axes: &VarAxes,
    vnames: &names::VariableNames,
    static_names: Vec<(NameId, u16, String)>,
    resolved: &glyphcraft_model::Resolved,
) -> Result<NameTables, CompileError> {
    let mut warnings = Vec::new();
    let mut axes = axes.clone();
    for (axis, info) in axes.axes.iter_mut().zip(designspace.axes()) {
        if let Some(source) = font.axes.get(info.font_axis) {
            axis.translations = names::translations(&source.label_names, &mut warnings);
        }
    }
    let named = names::with_instance_names(font, &mut warnings);
    let font: &Font = &named;
    let instances = fvar::named_instances(font, designspace, &mut warnings)?;
    let (english, other): (Vec<_>, Vec<_>) = static_names.into_iter().partition(|(_, language, _)| *language == names::ENGLISH);
    let mut allocator = names::NameAllocator::with_static(english.into_iter().map(|(id, _, text)| (id, text)));
    allocator.add_static_translations(other);
    let fvar = fvar::build_fvar(&axes, &instances, &mut allocator)?;
    let stat_input = stat::stat_input(font, designspace)?;
    if let Some(input) = &stat_input {
        warnings.extend(input.warnings.iter().filter(|w| !warnings.contains(*w)).cloned().collect::<Vec<_>>());
    }
    let stat = stat_input.as_ref().map(|input| stat::build_stat(input, &mut allocator)).transpose()?;
    let mut names: Vec<(u16, String)> = allocator.records().iter().map(|(id, text)| (id.to_u16(), text.clone())).collect();
    // These two are added after the static records, so Prevent Name ID is applied here too; the
    // static records' pass has already warned about them.
    let prevented = crate::info::prevented_ids(resolved, &mut Vec::new());
    for (id, text) in [(6, &vnames.postscript_name), (25, &vnames.postscript_prefix)] {
        if let Some(text) = text.as_ref().filter(|_| !prevented.contains(&id)) {
            names.push((id, text.clone()));
        }
    }
    let localized = allocator.localized().iter().map(|(id, language, text)| (id.to_u16(), *language, text.clone())).collect();
    Ok(NameTables { fvar, stat, instances, stat_input, names, localized, warnings })
}

/// The first name ID above the font-specific IDs (256 and above) of `names`, else 256; never
/// above 32,767.
pub(crate) fn first_name_id_after(names: &[(u16, String)]) -> u16 {
    names
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| *id >= names::FIRST_FONT_NAME_ID)
        .max()
        .map_or(names::FIRST_FONT_NAME_ID, |id| id.saturating_add(1).min(names::LAST_FONT_NAME_ID))
}

/// Optimize Variable Deltas, or its second name; on unless one is off.
fn optimize_deltas(font: &Font) -> bool {
    const NAMES: [&str; 2] = ["Optimize Variable Deltas", "Variable Font Optimize Deltas"];
    font.info
        .params
        .0
        .iter()
        .filter(|p| !p.disabled && NAMES.contains(&p.name.as_str()))
        .filter_map(|p| glyphcraft_model::param_flag(&p.value))
        .all(|on| on)
}

/// The outlines to write, each glyph's points at its sources, and (CFF2 only) its cubic
/// sources.
type BuiltOutlines = (Vec<Prepared>, Vec<gvar::SourceOutlines>, Vec<cff2::CubicSources>);

/// What the outline stage of a variable compile reads.
struct Outlines<'a> {
    designspace: &'a glyphcraft_interp::Designspace,
    prepared: &'a Font,
    origin: &'a str,
    sources: &'a [Source],
    glyph_sources: &'a HashMap<String, glyphcraft_interp::GlyphSources>,
    samples: &'a hoi::Samples,
    /// The glyphs that hold the contours of mixed glyphs: each varies as the glyph it was split
    /// from does.
    split: &'a SplitGlyphs,
    /// `Cff` for a CFF2 font: every composite decomposed, cubic outlines kept.
    flavour: Flavour,
    /// Keep the on-curve points of the source that could be implied ([`interpolatable`]).
    keep_implied: bool,
}

impl Outlines<'_> {
    /// The glyph of the font that the final glyph `name` is drawn from.
    fn source_name<'n>(&'n self, name: &'n str) -> &'n str {
        self.split.source(name)
    }

    /// The layer source `slot` of glyph `name` is drawn from (0 the origin, k + 1 source k), for
    /// its hints.
    fn source_layer(&self, name: &str, slot: usize) -> Option<cff2::SourceLayer> {
        let Some(k) = slot.checked_sub(1) else { return Some(cff2::SourceLayer { master: self.origin.to_string(), intermediate: None }) };
        let s = self.sources.get(k)?;
        if let Some(m) = &s.master {
            return Some(cff2::SourceLayer { master: m.clone(), intermediate: None });
        }
        let found = self.glyph_sources.get(self.source_name(name))?.main.iter().find(|x| !x.is_master && x.location == s.location)?;
        Some(cff2::SourceLayer { master: found.master.clone(), intermediate: Some(found.layer_id.clone()) })
    }

    /// The points of glyph `name` at each of its sources, drawn as `contours`, in the order of its
    /// nodes, when it keeps a program that numbers them.
    fn in_node_order(&self, name: &str, contours: &[Vec<BezPath>]) -> Option<Vec<SimpleGlyph>> {
        let masters = std::iter::once(self.origin).chain(self.sources.iter().filter_map(|s| s.master.as_deref()));
        let layer = crate::tt_hints::own_program_layer(self.prepared, self.source_name(name), self.origin, masters)?;
        let orders = crate::points::node_orders(layer).filter(|orders| !orders.is_empty())?;
        contours.iter().map(|list| crate::points::in_node_order(list, &orders)).collect()
    }

    /// The global metrics of master `id` (`origin`'s are given).
    fn master_metrics<'m>(&'m self, id: &str, origin: &'m crate::info::GlobalMetrics) -> Option<&'m crate::info::GlobalMetrics> {
        if id == self.origin {
            return Some(origin);
        }
        self.sources.iter().find(|s| s.master.as_deref() == Some(id)).map(|s| &s.metrics)
    }

    /// The vertical phantom points of glyph `r` at source `slot` (0 the origin, whose metrics are
    /// `origin`; k + 1 source k). A layer without a vertical width or origin takes its master's
    /// metrics; so does an intermediate layer, as both oracles read it (an interpolated value
    /// would not be the layer's).
    fn vertical(&self, r: &ResolvedGlyph, slot: usize, origin: Option<&crate::info::GlobalMetrics>) -> Vertical {
        let Some(origin) = origin else { return Vertical::default() };
        let Some(source) = slot.checked_sub(1).and_then(|k| self.sources.get(k)) else {
            return Vertical::new(r.vert_width, r.vert_origin, origin);
        };
        if source.master.is_none()
            && let Some(cff2::SourceLayer { master, intermediate: Some(id) }) = self.source_layer(&r.name, slot)
            && let Some(layer) = self.prepared.glyph(self.source_name(&r.name)).and_then(|g| g.layers.iter().find(|l| l.id == id))
            && let Some(metrics) = self.master_metrics(&master, origin)
        {
            return Vertical::new(layer.info.vert_width, layer.info.vert_origin, metrics);
        }
        Vertical::new(r.vert_width, r.vert_origin, &source.metrics)
    }

    /// The sources besides the origin that `name` has a layer for (indices into `sources`).
    fn own_sources(&self, name: &str, warnings: &mut Vec<String>) -> Vec<usize> {
        let Some(gs) = self.glyph_sources.get(self.source_name(name)) else {
            // The `.notdef` the compile draws follows each master's vertical metrics, as fontc
            // and fontmake vary it.
            if name != ".notdef" {
                return Vec::new();
            }
            // Masters that share a location (or the origin's) give one source.
            let mut kept: Vec<usize> = Vec::new();
            for (k, o) in self.sources.iter().enumerate() {
                let distinct = o.normalized.iter().any(|v| *v != 0.0)
                    && !kept.iter().any(|&j| self.sources.get(j).is_some_and(|p| p.normalized == o.normalized));
                if o.master.is_some() && o.index.contains_key(name) && distinct {
                    kept.push(k);
                }
            }
            return kept;
        };
        if gs.missing_masters.iter().any(|m| m == self.origin) {
            if gs.main.iter().any(|s| s.is_master) && !self.split.contains(name) {
                warnings.push(format!("glyph `{name}` has no layer for the origin master, so it does not vary"));
            }
            return Vec::new();
        }
        gs.main
            .iter()
            .filter_map(|s| {
                if s.is_master && s.master == self.origin {
                    return None;
                }
                self.sources.iter().position(|o| {
                    if s.is_master { o.master.as_deref() == Some(s.master.as_str()) } else { o.master.is_none() && o.location == s.location }
                })
            })
            .filter(|&k| self.sources.get(k).is_some_and(|o| o.index.contains_key(name)))
            .collect()
    }

    /// The intermediate sources (indices into `sources`) at the locations of the intermediate
    /// layers of the glyphs `g` reaches through its components, nested ones included.
    fn component_sources<'a>(&self, g: &'a ResolvedGlyph, glyphs: &'a [ResolvedGlyph], index: &HashMap<&str, usize>) -> Vec<usize> {
        // Each name enters `todo` once, so the walk is linear in the components it reads.
        let mut seen: HashSet<&str> = HashSet::new();
        let mut todo: Vec<&str> = Vec::new();
        let visit = |components: &'a [glyphcraft_model::ResolvedComponent], seen: &mut HashSet<&'a str>, todo: &mut Vec<&'a str>| {
            for c in components {
                if seen.len() >= MAX_COMPONENT_CLOSURE {
                    return;
                }
                if seen.insert(c.base.as_str()) {
                    todo.push(c.base.as_str());
                }
            }
        };
        visit(&g.components, &mut seen, &mut todo);
        let mut out = Vec::new();
        while let Some(name) = todo.pop() {
            if let Some(gs) = self.glyph_sources.get(name) {
                for s in gs.main.iter().filter(|s| !s.is_master) {
                    if let Some(k) = self.sources.iter().position(|o| o.master.is_none() && o.location == s.location)
                        && !out.contains(&k)
                    {
                        out.push(k);
                    }
                }
            }
            if let Some(r) = index.get(name).and_then(|&j| glyphs.get(j)) {
                visit(&r.components, &mut seen, &mut todo);
            }
        }
        out.sort_unstable();
        out
    }

    /// The intermediate sources (indices into `sources`) at the locations of the intermediate
    /// layers of the glyphs that do not export and are inlined into `name` (its components at the
    /// origin, and their components while those do not export either). An exported component
    /// stays a component and varies on its own, so the walk stops there.
    fn inlined_sources(&self, name: &str) -> Vec<usize> {
        let name = self.source_name(name);
        let mut out = Vec::new();
        // Each name enters `todo` once, so the walk is linear in the components it reads.
        let mut seen: HashSet<&str> = HashSet::from([name]);
        let mut todo: Vec<&str> = vec![name];
        while let Some(current) = todo.pop() {
            let Some(layer) = self.prepared.glyph(current).and_then(|p| p.layer(self.origin)) else { continue };
            for shape in &layer.shapes {
                let glyphcraft_model::Shape::Component(c) = shape else { continue };
                let hidden = self.prepared.glyph(&c.glyph).is_some_and(|b| !b.export);
                if !hidden || seen.len() >= MAX_COMPONENT_CLOSURE || !seen.insert(c.glyph.as_str()) {
                    continue;
                }
                todo.push(c.glyph.as_str());
                let Some(gs) = self.glyph_sources.get(c.glyph.as_str()) else { continue };
                for s in gs.main.iter().filter(|s| !s.is_master) {
                    if let Some(k) = self.sources.iter().position(|o| o.master.is_none() && o.location == s.location)
                        && !out.contains(&k)
                    {
                        out.push(k);
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// The sources (indices into `sources`) that sample the interpolation curves `g` is drawn
    /// with: its own, and those of the glyphs its outline holds as contours. `decomposed`: its
    /// components are written as contours; a component that is not has its own sources.
    fn sample_sources(&self, g: &ResolvedGlyph, decomposed: bool) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        if self.samples.is_empty() {
            return out;
        }
        let referenced = |name: &str| !decomposed && g.components.iter().any(|c| c.base == name);
        // Each name enters `todo` once, so the walk is linear in the components it reads.
        let mut seen: HashSet<&str> = HashSet::from([self.source_name(&g.name)]);
        let mut todo: Vec<&str> = vec![self.source_name(&g.name)];
        while let Some(name) = todo.pop() {
            for location in self.samples.of(name) {
                if let Some(k) = self.sources.iter().position(|o| o.master.is_none() && o.location == *location)
                    && !out.contains(&k)
                {
                    out.push(k);
                }
            }
            let Some(layer) = self.prepared.glyph(name).and_then(|p| p.layer(self.origin)) else { continue };
            for shape in &layer.shapes {
                let glyphcraft_model::Shape::Component(c) = shape else { continue };
                if !referenced(&c.glyph) && seen.len() < MAX_COMPONENT_CLOSURE && seen.insert(c.glyph.as_str()) {
                    todo.push(c.glyph.as_str());
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// Per glyph of `glyphs` (`index` by name), whether it is drawn as contours instead of
    /// components, and the sources (indices into `sources`) it varies with besides the origin,
    /// those that only sample curves left out.
    fn varying(&self, glyphs: &[ResolvedGlyph], index: &HashMap<&str, usize>, warnings: &mut Vec<String>) -> (Vec<bool>, Vec<Vec<usize>>) {
        let mut own: Vec<Vec<usize>> = glyphs.iter().map(|g| self.own_sources(&g.name, warnings)).collect();
        let mut decompose = vec![false; glyphs.len()];
        for (i, g) in glyphs.iter().enumerate() {
            if g.components.is_empty() {
                continue;
            }
            let mut drawn: Vec<&ResolvedGlyph> = vec![g];
            drawn.extend(own.get(i).into_iter().flatten().filter_map(|&k| self.sources.get(k)?.glyph(&g.name).map(|(_, r)| r)));
            let model_reason = self.glyph_sources.get(&g.name).and_then(|gs| decompose::decompose_reason(self.prepared, self.designspace, gs));
            if let Some(slot) = decompose.get_mut(i) {
                *slot = drawn.iter().any(|r| crate::outline::must_decompose(r, self.flavour))
                    || decompose::inconsistent_transform(&drawn).is_some()
                    || model_reason.is_some();
            }
        }
        // A decomposed composite (every composite of CFF2) varies with its components'
        // intermediate layers too, as a kept composite does through its components. A kept
        // composite takes the intermediate layers of the glyphs inlined into it because they do
        // not export, as both oracles build it (fontc's NonExportWithBraceLayer tests).
        for (i, g) in glyphs.iter().enumerate() {
            let extra =
                if decompose.get(i).copied().unwrap_or(false) { self.component_sources(g, glyphs, index) } else { self.inlined_sources(&g.name) };
            let Some(list) = own.get_mut(i) else { continue };
            // A TrueType glyph without sources of its own does not vary, and gains none here.
            if self.flavour == Flavour::Cff || !list.is_empty() {
                for k in extra {
                    if !list.contains(&k) {
                        list.push(k);
                    }
                }
            }
            list.retain(|&k| self.sources.get(k).is_some_and(|s| s.index.contains_key(&g.name)));
        }
        (decompose, own)
    }

    /// The outline of each glyph of `glyphs` (the origin's final order) and its points at each of
    /// its sources; for CFF2 the points are the advances' phantoms only and the cubic outlines of
    /// each source come third. `programs`: what glyph programs the font gets. `vertical`:
    /// the origin's metrics, when the font has vertical metrics; `code` the feature code's
    /// vertical metrics, which then replace the glyphs' own.
    fn build<'g>(
        &self,
        glyphs: &'g [ResolvedGlyph],
        settings: &crate::outline::Settings,
        programs: Programs,
        vertical: Option<&crate::info::GlobalMetrics>,
        code: Option<&CodeVmtx<'_>>,
        warnings: &mut Vec<String>,
    ) -> Result<BuiltOutlines, CompileError> {
        let index: HashMap<&str, usize> = glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect();
        let (decompose, own) = self.varying(glyphs, &index, warnings);
        // Each source's flags, by name, for nested decomposition.
        let source_flags: Vec<Vec<bool>> = self
            .sources
            .iter()
            .map(|s| {
                s.glyphs
                    .iter()
                    .map(|g| match index.get(g.name.as_str()) {
                        Some(&i) => decompose.get(i).copied().unwrap_or(false),
                        None => crate::outline::must_decompose(g, self.flavour),
                    })
                    .collect()
            })
            .collect();
        let source_index: Vec<HashMap<&str, usize>> =
            self.sources.iter().map(|s| s.glyphs.iter().enumerate().map(|(i, g)| (g.name.as_str(), i)).collect()).collect();
        let mut memo: Vec<HashMap<usize, Vec<BezPath>>> = vec![HashMap::new(); self.sources.len() + 1];
        let mut expansion = crate::Expansion::new(settings.max_expanded);
        let filters = OutlineFilters::of(Some(self.prepared), self.origin, false);
        let origin_location = vec![0.0; self.designspace.axes().len()];

        // Decomposition shares one budget over the glyphs, so it runs first, in glyph order, up to
        // the first glyph it refuses; a glyph before that one may still fail to convert, and is
        // then the first.
        let keep_implied = self.keep_implied;
        let mut draw = |i: usize, g: &'g ResolvedGlyph| -> Result<Pending<'g>, CompileError> {
            let decomposed = decompose.get(i).copied().unwrap_or(false);
            let mut ks: Vec<usize> = own.get(i).cloned().unwrap_or_default();
            let own_count = ks.len();
            if own_count > 0 {
                for k in self.sample_sources(g, decomposed) {
                    if !ks.contains(&k) && self.sources.get(k).is_some_and(|s| s.index.contains_key(&g.name)) {
                        ks.push(k);
                    }
                }
            }
            let samples = ks.len().saturating_sub(own_count);
            let mut locations = vec![origin_location.clone()];
            let mut drawn: Vec<(usize, &ResolvedGlyph)> = vec![(i, g)];
            for &k in &ks {
                let Some(s) = self.sources.get(k) else { continue };
                if let Some(found) = s.glyph(&g.name) {
                    locations.push(s.normalized.clone());
                    drawn.push(found);
                }
            }
            // Per entry of `drawn`, which source it is: 0 the origin, k + 1 source k.
            let slots: Vec<usize> = std::iter::once(0).chain(ks.iter().map(|k| k + 1)).collect();
            let code = code.filter(|_| vertical.is_some());
            let ends: Vec<[(f64, f64); gvar::PHANTOM_POINTS]> = slots
                .iter()
                .zip(&drawn)
                .zip(&locations)
                .map(|((&slot, (_, r)), location)| {
                    let v = self.vertical(r, slot, vertical);
                    phantoms(r.width, code.map_or(v, |c| c.vertical(i, v, location)))
                })
                .collect();
            if !decomposed && !g.components.is_empty() {
                let outline = crate::outline::composite(g)?;
                let points = drawn
                    .iter()
                    .zip(&ends)
                    .map(|((_, r), end)| {
                        let mut ps: Vec<(f64, f64)> = r
                            .components
                            .iter()
                            .map(|c| {
                                let [.., x, y] = c.transform.as_coeffs();
                                (ot_round(x), ot_round(y))
                            })
                            .collect();
                        ps.extend(end);
                        ps
                    })
                    .collect();
                let sources = gvar::SourceOutlines { glyph: g.name.clone(), locations, points, contour_ends: Vec::new(), samples };
                return Ok(Pending::Done(outline, sources, None));
            }
            let mut contours: Vec<Vec<BezPath>> = Vec::with_capacity(drawn.len());
            for (&slot, &(j, r)) in slots.iter().zip(&drawn) {
                let list = if !decomposed {
                    r.contours.clone()
                } else if slot == 0 {
                    let m = memo.get_mut(0).ok_or(CompileError::NotYetImplemented("a decomposition memo"))?;
                    crate::outline::decomposed(glyphs, &index, &decompose, j, 0, m, &mut expansion)?
                } else {
                    let k = slot - 1;
                    let (Some(s), Some(idx), Some(flags), Some(m)) =
                        (self.sources.get(k), source_index.get(k), source_flags.get(k), memo.get_mut(slot))
                    else {
                        continue;
                    };
                    crate::outline::decomposed(&s.glyphs, idx, flags, j, 0, m, &mut expansion)?
                };
                contours.push(list);
            }
            if contours.len() != drawn.len() {
                return Err(CompileError::Glyph { glyph: g.name.clone(), message: "a source of the glyph could not be drawn".into() });
            }
            // The program a glyph was opened with numbers its nodes as they are.
            let in_order = if programs.own && !decomposed && !keep_implied { self.in_node_order(&g.name, &contours) } else { None };
            filters.run(&g.name, &mut contours);
            if self.flavour == Flavour::Cff {
                let points = ends.iter().map(|end| end.to_vec()).collect();
                let origin_path = contours.first().map(|list| {
                    let mut path = BezPath::new();
                    list.iter().for_each(|c| path.extend(c.clone()));
                    path
                });
                let outline = match origin_path {
                    Some(p) if !p.elements().is_empty() => Prepared::Simple(p),
                    _ => Prepared::Empty,
                };
                let sources = gvar::SourceOutlines { glyph: g.name.clone(), locations: locations.clone(), points, contour_ends: Vec::new(), samples };
                let layers = slots.iter().map(|&slot| self.source_layer(&g.name, slot)).collect();
                let cubic = cff2::CubicSources { glyph: g.name.clone(), locations, paths: contours, layers, samples };
                return Ok(Pending::Done(outline, sources, Some(cubic)));
            }
            if contours.iter().all(|c| c.iter().all(|p| p.elements().is_empty())) {
                let points = ends.iter().map(|end| end.to_vec()).collect();
                let sources = gvar::SourceOutlines { glyph: g.name.clone(), locations, points, contour_ends: Vec::new(), samples };
                return Ok(Pending::Done(Prepared::Empty, sources, None));
            }
            let far = |p: &glyphcraft_geom::Point| !(p.x.abs() <= crate::MAX_TT_COORDINATE && p.y.abs() <= crate::MAX_TT_COORDINATE);
            if contours.iter().flatten().any(|c| crate::outline::points(c).any(|p| far(&p))) {
                return Err(CompileError::Glyph {
                    glyph: g.name.clone(),
                    message: format!(
                        "a point lies more than {} units from the origin, further than a TrueType outline can store",
                        crate::MAX_TT_COORDINATE
                    ),
                });
            }
            if let Some(simples) = in_order {
                let (outline, sources) = with_sources(&g.name, simples, None, &locations, &ends, samples)?;
                return Ok(Pending::Done(outline, sources, None));
            }
            // A glyph whose TrueType instructions are compiled keeps the on-curve points its
            // nodes give, so the instructions find them ([`crate::points`]).
            let programmed = if !keep_implied && programs.compiled {
                crate::points::kept_nodes(self.prepared, self.source_name(&g.name), self.origin)
            } else {
                Vec::new()
            };
            Ok(Pending::Convert(Conversion { glyph: g, locations, contours, ends, samples, programmed }))
        };
        let mut pending = Vec::with_capacity(glyphs.len());
        let mut refused = None;
        for (i, g) in glyphs.iter().enumerate() {
            crate::check_stop()?;
            match draw(i, g) {
                Ok(p) => pending.push(p),
                Err(e) => {
                    refused = Some(e);
                    break;
                }
            }
        }
        let converted = crate::parallel::per_glyph(
            &pending,
            Pending::name,
            || (),
            |(), p, _| match p {
                Pending::Done(..) => Ok(None),
                Pending::Convert(c) => c.run(settings, keep_implied).map(Some),
            },
            warnings,
        )?;
        if let Some(e) = refused {
            return Err(e);
        }
        let mut outlines = Vec::with_capacity(glyphs.len());
        let mut per_glyph = Vec::with_capacity(glyphs.len());
        let mut cubic = Vec::new();
        for (p, converted) in pending.into_iter().zip(converted) {
            let (outline, sources) = match (p, converted) {
                (Pending::Done(outline, sources, curves), _) => {
                    cubic.extend(curves);
                    (outline, sources)
                }
                (Pending::Convert(_), Some(made)) => made,
                (Pending::Convert(c), None) => {
                    return Err(CompileError::Glyph { glyph: c.glyph.name.clone(), message: "its outline was not converted".into() });
                }
            };
            outlines.push(outline);
            per_glyph.push(sources);
        }
        Ok((outlines, per_glyph, cubic))
    }
}

/// A glyph of a variable font after decomposition.
enum Pending<'g> {
    /// Its outline, its points at its sources and, for CFF2, its cubic outlines.
    Done(Prepared, gvar::SourceOutlines, Option<cff2::CubicSources>),
    Convert(Conversion<'g>),
}

impl Pending<'_> {
    fn name(&self) -> &str {
        match self {
            Pending::Done(_, sources, _) => &sources.glyph,
            Pending::Convert(c) => &c.glyph.name,
        }
    }
}

/// A TrueType glyph whose sources are still to be converted to quadratic points.
struct Conversion<'g> {
    glyph: &'g ResolvedGlyph,
    locations: Vec<Vec<f64>>,
    /// Per source, the glyph's contours.
    contours: Vec<Vec<BezPath>>,
    /// Per source, the phantom points.
    ends: Vec<[(f64, f64); gvar::PHANTOM_POINTS]>,
    samples: usize,
    /// The on-curve points the glyph's TrueType instructions need.
    programmed: Vec<glyphcraft_geom::Point>,
}

impl Conversion<'_> {
    /// The origin's outline and the points of every source, the same number in each.
    fn run(&self, settings: &crate::outline::Settings, keep_implied: bool) -> Result<(Prepared, gvar::SourceOutlines), CompileError> {
        let Conversion { glyph: g, locations, contours, ends, samples, programmed } = self;
        if settings.curves == crate::outline::CurveMode::KeepQuad {
            crate::outline::refuse_cubic(&g.name, contours.iter().flatten())?;
        }
        let converted = glyf::converted_sources(&g.name, contours, settings.tolerance, settings.curves)?;
        let paths: Vec<BezPath> = converted
            .into_iter()
            .map(|list| {
                let mut path = BezPath::new();
                list.into_iter().for_each(|c| path.extend(c));
                if settings.keep_direction { path } else { path.reverse_subpaths() }
            })
            .collect();
        let has_cubic = paths.first().is_some_and(crate::cubic::has_cubic);
        let keep: Vec<glyphcraft_geom::Point> = if keep_implied {
            contours.iter().take(1).flatten().flat_map(crate::outline::on_curve_nodes).collect()
        } else if !has_cubic {
            programmed.clone()
        } else {
            Vec::new()
        };
        let incompatible = |why: String| CompileError::Glyph {
            glyph: g.name.clone(),
            message: format!("its sources cannot be written with the same points: {why}"),
        };
        // Which points are cubic control points, for a glyph with cubic curves.
        let mut cubic_points: Option<Vec<bool>> = None;
        let simples: Vec<SimpleGlyph> = if has_cubic {
            let mut made = crate::cubic::cubic_glyphs(&paths, &keep).ok_or_else(|| incompatible("their segments differ".into()))?;
            cubic_points = made.first_mut().map(|c| std::mem::take(&mut c.cubic));
            made.into_iter().map(|c| c.glyph).collect()
        } else {
            match Some(&keep).filter(|k| !k.is_empty()).and_then(|k| crate::points::interpolatable_glyphs(&paths, k)) {
                Some(s) => s,
                None => SimpleGlyph::interpolatable_glyphs_from_bezpaths(&paths).map_err(|e| incompatible(format!("{e:?}")))?,
            }
        };
        with_sources(&g.name, simples, cubic_points, locations, ends, *samples)
    }
}

/// The TrueType programs the glyphs of a variable font get.
#[derive(Clone, Copy, Default)]
struct Programs {
    /// Those compiled from the glyphs' instructions.
    compiled: bool,
    /// Those the glyphs were opened with.
    own: bool,
}

/// The outline of glyph `name` and its points at every source, from its points there (`simples`,
/// the origin first); `cubic_points` says which are cubic control points, for a glyph with cubic
/// curves.
fn with_sources(
    name: &str,
    mut simples: Vec<SimpleGlyph>,
    cubic_points: Option<Vec<bool>>,
    locations: &[Vec<f64>],
    ends: &[[(f64, f64); gvar::PHANTOM_POINTS]],
    samples: usize,
) -> Result<(Prepared, gvar::SourceOutlines), CompileError> {
    let count: usize = simples.first().map_or(0, |s| s.contours.iter().map(|c| c.len()).sum());
    if count > crate::MAX_TT_POINTS {
        return Err(CompileError::Glyph {
            glyph: name.to_string(),
            message: format!("the outline has {count} points; a TrueType glyph holds at most {}", crate::MAX_TT_POINTS),
        });
    }
    let mut contour_ends = Vec::new();
    if let Some(first) = simples.first() {
        let mut end = 0usize;
        for c in &first.contours {
            end += c.len();
            contour_ends.push(end.saturating_sub(1));
        }
    }
    let points = simples
        .iter()
        .zip(ends)
        .map(|(s, end)| {
            let mut ps: Vec<(f64, f64)> = s.contours.iter().flat_map(|c| c.iter().map(|p| (f64::from(p.x), f64::from(p.y)))).collect();
            ps.extend(end);
            ps
        })
        .collect();
    let mut origin = if simples.is_empty() { SimpleGlyph::default() } else { simples.swap_remove(0) };
    origin.overlaps = true;
    origin.recompute_bounding_box();
    let outline = match cubic_points {
        Some(cubic) => Prepared::Cubic(crate::cubic::CubicGlyph { glyph: origin, cubic }),
        None => Prepared::Points(origin),
    };
    Ok((outline, gvar::SourceOutlines { glyph: name.to_string(), locations: locations.to_vec(), points, contour_ends, samples }))
}

/// Each glyph's value `get` reads from the phantom points of its sources, with its deltas. The
/// sources that only sample the outline take no part.
fn metric_values(glyphs: &[gvar::SourceOutlines], table: &'static str, get: fn(&[(f64, f64)]) -> f64) -> Result<Vec<VarValue>, CompileError> {
    let mut models = gvar::Models::default();
    glyphs
        .iter()
        .map(|g| {
            let own = g.locations.len().saturating_sub(g.samples);
            let locations = g.locations.get(..own).unwrap_or(&g.locations);
            let values: Vec<Vec<f64>> = g.points.iter().take(own).map(|ps| vec![get(ps)]).collect();
            let default = values.first().and_then(|v| v.first()).copied().unwrap_or(0.0);
            let default = i32::try_from(default as i64).unwrap_or(0);
            if locations.len() < 2 {
                return Ok(VarValue { default, deltas: Vec::new() });
            }
            let bad = |e: String| CompileError::Table { table, message: format!("glyph `{}`: {e}", g.glyph) };
            let model = models.get(locations).map_err(bad)?;
            let mut deltas = Vec::new();
            for (region, d) in gvar::region_deltas(model, &values).map_err(bad)? {
                let d = d.first().copied().unwrap_or(0.0);
                if !gvar::fits_i16(d) {
                    return Err(bad(format!("a delta of {d} units does not fit the table")));
                }
                if d != 0.0 {
                    deltas.push((region, d as i32));
                }
            }
            Ok(VarValue { default, deltas })
        })
        .collect()
}

#[cfg(test)]
mod tests;
