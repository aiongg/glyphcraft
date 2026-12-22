//! The outline, CFF, glyph-set and output options of `font.compile` and `font.compilePlan`
//! (M2.13): the new keys of the `outlines` group, the `cff` group, and the top-level keys that
//! choose the glyphs built, the `.notdef`, extra glyph data, production names, the version, the
//! `post` format, tables to leave out and raw table files.
//!
//! Three kinds of step, in build order:
//! - Compile options ([`OutputRequest::read`] sets them): open corners, the CFF rounding tolerance, operators,
//!   subroutine cap and widths, the report of glyphs without stem hints, `USE_MY_METRICS`, mixed
//!   glyphs split instead of decomposed, the autohint switch.
//! - A copy of the font before the build ([`OutputRequest::font`]): lines made curves where other
//!   masters have curves (`checkCompatibility: "fix"`), the glyph subset (every other
//!   glyph stops exporting, so the feature code is compiled against the reduced set, as the
//!   assembly leaves non-exporting glyphs out), a replaced `.notdef`, the production-name
//!   parameter, the TrueType autohinter's options and the bumped version.
//! - A rewrite of each static font's bytes ([`OutputRequest::rewrite`]): the `post` format, the
//!   tables left out, and the raw table files taken from the result.
//!
//! The options with no counterpart in GlyphCraft are refused with the reason ([`REFUSED`]).
//!
//! Rows: the `compile` options `--flatten-components`, `--decompose-components`,
//! `--decompose-transformed-components`, `--prefer-simple-glyphs`, `--erase-open-corners`,
//! `--propagate-anchors`, `--auto-use-my-metrics`, `--filter`, `--cff-round-tolerance`,
//! `--optimize-cff`, `--max-subrs`, `--optimize-widths`, `--cid-keyed`, `--production-names`,
//! `--post-format`, `--glyphs`, `--notdef`, `--glyph-data`, `--bump-version`, `--optimize-gvar`,
//! `--colr-layer-reuse`, `--exclude-table`, `--check-compatibility`, `--autohint`,
//! `--warn-unhinted`, `--tables`, `--warnings`; `compile.cffRoundTolerance`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Map, Value};

use glyphcraft_compile::{DataRef, Options};
use glyphcraft_components::propagate::PROPAGATE_ANCHORS_PARAM;
use glyphcraft_container::sfnt;
use glyphcraft_hinting::settings::TTF_AUTOHINT_OPTIONS;
use glyphcraft_model::glyphdata::{GlyphData, xml};
use glyphcraft_model::param_names::catalogue_name;
use glyphcraft_model::{DONT_USE_PRODUCTION_NAMES, Font, Shape, plist};
use glyphcraft_tables::Tag;

use crate::params::Params;
use crate::{EngineError, Result, Session};

/// The keys of the `outlines` group this module reads; `compile::outline_options` reads the rest.
pub(super) const OUTLINE_KEYS: [&str; 5] = ["preferSimpleGlyphs", "eraseOpenCorners", "propagateAnchors", "autoUseMyMetrics", "filters"];

/// The keys of the `cff` group.
const CFF_KEYS: [&str; 6] = ["roundTolerance", "optimize", "maxSubrs", "optimizeWidths", "cidKeyed", "warnUnhinted"];

/// The parameters of options with no counterpart, each with why it is refused.
const REFUSED: [(&str, &str); 9] = [
    ("masterFinder", "a compile draws the source's own masters; font.mergeMasters merges compiled masters"),
    ("sparseGlyphs", "a sparse master is a master layer that leaves glyphs out, read from the source itself"),
    (
        "roundInstances",
        "an instance's coordinates are rounded where the outlines are written, to whole units unless `cff.roundTolerance` or Grid Spacing 0 keeps decimals",
    ),
    ("emitDesignspace", "the build reads the source directly and writes no intermediate designspace"),
    ("ufoStructure", "the build writes no intermediate master or instance sources"),
    ("buildDir", "the build keeps nothing in a working folder"),
    ("emitDebug", "the build has no intermediate representation to write; `features.debugFile` writes the feature code"),
    ("keepMvar", "a compiled font is opened as a document and compiled again, so no MVAR is carried over"),
    ("designspace", "a compiled variable font is opened as a document with its axes; no separate designspace is read"),
];

/// Most files `glyphData` may name.
const MAX_GLYPH_DATA_FILES: usize = crate::glyph_data::MAX_FILES;

/// Tables by tag, each with its bytes.
type TableBytes = Vec<(Tag, Vec<u8>)>;
/// Most tags `excludeTables` or `tables` may hold.
const MAX_TAGS: usize = 64;
/// The tables a font cannot be read without, which `excludeTables` refuses.
const REQUIRED_TABLES: [&[u8; 4]; 8] = [b"head", b"maxp", b"hhea", b"hmtx", b"glyf", b"loca", b"CFF ", b"CFF2"];
/// The tables a variable font cannot be read without.
const VARIABLE_TABLES: [&[u8; 4]; 2] = [b"fvar", b"gvar"];
/// Most components followed from one glyph when the glyph subset is closed.
const MAX_CLOSURE_STEPS: usize = 1_000_000;
/// Most lines-to-curves repairs a build reports one by one.
const MAX_REPAIR_NOTES: usize = 1_000;
/// The step `--bump-version` takes without a value, in thousandths.
const DEFAULT_BUMP: u32 = 5;

/// How `--notdef` treats the source's `.notdef`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Notdef {
    /// Keep it; draw one when the source has none (also `allow-missing`).
    #[default]
    Auto,
    /// Draw a new one whatever the source holds.
    Replace,
}

/// How `bumpVersion` changes the version.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bump {
    /// Raise it by this many thousandths.
    By(u32),
    /// Set it to major, minor (thousandths).
    To(u16, u16),
}

/// The raw tables taken from one built font: its job, its format and the tables by tag.
pub(super) type RawTables = (super::compile::Job, glyphcraft_compile::Flavour, TableBytes);

/// What the M2.13 options ask for.
#[derive(Clone, Default)]
pub(super) struct OutputRequest {
    /// The glyphs to build (with their components and `.notdef`); `None` builds all.
    glyphs: Option<Vec<String>>,
    notdef: Notdef,
    /// Glyph data from the files `glyphData` names, on top of the document's.
    glyph_data: Option<Arc<GlyphData>>,
    /// `productionNames`; `None` keeps the source's setting.
    production_names: Option<bool>,
    /// `postFormat`: 2 or 3.
    post_format: Option<u8>,
    bump: Option<Bump>,
    exclude: Vec<Tag>,
    /// Tables written as raw files beside each font.
    tables: Vec<Tag>,
    /// `checkCompatibility: false`.
    no_compatibility_check: bool,
    /// `checkCompatibility: "fix"`.
    fix_compatibility: bool,
    /// The options `autohint` gives the TrueType autohinter, in place of the source's.
    autohint_options: Option<String>,
    /// `warnings: "none"`.
    quiet: bool,
    /// `outlines.filters`: filter strings run before the outlines are built.
    filters: Vec<String>,
    /// `outlines.propagateAnchors`.
    propagate_anchors: Option<bool>,
    /// What reading the options found that the build should report.
    notes: Vec<String>,
}

impl OutputRequest {
    /// Reads the options of `p` and sets the compile options they decide. `cff`: a font with CFF
    /// or CFF2 outlines is among the formats.
    pub(super) fn read(p: &Params, s: &Session, options: &mut Options, cff: bool) -> Result<Self> {
        for (key, reason) in REFUSED {
            if p.get(key).is_some_and(|v| !v.is_null()) {
                return Err(EngineError::Unsupported(format!("`{key}`: {reason}")));
            }
        }
        let mut out = OutputRequest::default();
        read_outlines(p, options, &mut out)?;
        read_cff(p, options)?;
        out.glyphs = p.opt_strings("glyphs")?.map(|names| names.into_iter().map(str::to_string).collect());
        if out.glyphs.as_ref().is_some_and(|g| g.len() > glyphcraft_model::MAX_GLYPHS) {
            return Err(p.bad(format!("`glyphs` holds at most {} names", glyphcraft_model::MAX_GLYPHS)));
        }
        out.notdef = match p.opt_str("notdef")? {
            None | Some("auto" | "allow-missing") => Notdef::Auto,
            Some("replace") => Notdef::Replace,
            Some(other) => return Err(p.bad(format!("`notdef` is \"auto\", \"replace\" or \"allow-missing\", got \"{other}\""))),
        };
        if let Some(files) = p.opt_strings("glyphData")? {
            out.glyph_data = Some(glyph_data(p, s, &files, &mut out.notes)?);
        }
        if let Some(data) = &out.glyph_data {
            options.glyph_data = DataRef(Some(data.clone()));
        }
        out.production_names = flag(p, "productionNames")?;
        out.post_format = match p.opt_int("postFormat", 2, 3)? {
            None => None,
            Some(n) => u8::try_from(n).ok(),
        };
        options.post_format = out.post_format;
        options.debug_lookups = flag(p, "debugLookups")?.unwrap_or(false);
        out.bump = bump(p)?;
        out.exclude = tags(p, "excludeTables")?;
        if let Some(tag) = out.exclude.iter().find(|t| REQUIRED_TABLES.contains(t)) {
            return Err(p.bad(format!("`excludeTables`: a font cannot be read without its {} table", tag_text(tag))));
        }
        out.tables = tags(p, "tables")?;
        if flag(p, "colrLayerReuse")?.is_some() {
            out.notes.push("`colrLayerReuse` changes nothing: no variable COLR table is built, so there are no layer runs to share".into());
        }
        match p.get("checkCompatibility") {
            None | Some(Value::Null | Value::Bool(true)) => {}
            Some(Value::Bool(false)) => out.no_compatibility_check = true,
            Some(Value::String(s)) if s == "fix" => out.fix_compatibility = true,
            Some(_) => return Err(p.bad("`checkCompatibility` is true, false or \"fix\"")),
        }
        match p.get("autohint") {
            None | Some(Value::Null) => {}
            Some(Value::Bool(on)) => options.hinting.autohint = *on,
            Some(Value::String(text)) => {
                options.hinting.autohint = true;
                if !text.trim().is_empty() {
                    glyphcraft_hinting::TtAutohintOptions::parse(text).map_err(|e| p.bad(format!("`autohint`: {e}")))?;
                    out.autohint_options = Some(text.clone());
                    if cff {
                        out.notes.push("`autohint`: the options are for the TrueType autohinter; the CFF fonts are autohinted without them".into());
                    }
                }
            }
            Some(_) => return Err(p.bad("`autohint` is true, false or the TrueType autohinter's options as text")),
        }
        out.quiet = match p.opt_str("warnings")? {
            None | Some("default" | "all") => false,
            Some("none") => true,
            Some(other) => return Err(p.bad(format!("`warnings` is \"default\", \"all\" or \"none\", got \"{other}\""))),
        };
        Ok(out)
    }

    /// The filter strings `outlines.filters` gives.
    pub(super) fn filters(&self) -> &[String] {
        &self.filters
    }

    /// Refuses what does not go with the rest of the request: variable formats, interpolatable
    /// `masters` and a `collection`.
    pub(super) fn check(&self, variable: bool, masters: bool, collection: bool) -> Result<()> {
        let rewrites = self.rewrites();
        if masters && rewrites {
            return Err(EngineError::Unsupported(
                "`postFormat`, `excludeTables` and `tables` with an interpolatable format: they rewrite finished fonts; build the other fonts in a separate command".into(),
            ));
        }
        if variable && let Some(tag) = self.exclude.iter().find(|t| VARIABLE_TABLES.contains(t)) {
            return Err(EngineError::Unsupported(format!(
                "`excludeTables`: a variable font cannot be read without its {} table; build static fonts in a separate command",
                tag_text(tag)
            )));
        }
        if (variable || masters) && self.no_compatibility_check {
            return Err(EngineError::Unsupported(
                "`checkCompatibility: false` with a variable or interpolatable format: such fonts cannot be built from incompatible glyphs".into(),
            ));
        }
        if collection && rewrites {
            return Err(EngineError::Unsupported(
                "`postFormat`, `excludeTables` and `tables` with a collection: they rewrite separate font files; leave out `collection`".into(),
            ));
        }
        Ok(())
    }

    /// Whether the static fonts' bytes are rewritten.
    pub(super) fn rewrites(&self) -> bool {
        self.post_format == Some(3) || !self.exclude.is_empty() || !self.tables.is_empty()
    }

    /// Whether raw table files are asked for.
    pub(super) fn wants_tables(&self) -> bool {
        !self.tables.is_empty()
    }

    /// `warnings: "none"`.
    pub(super) fn quiet(&self) -> bool {
        self.quiet
    }

    /// `font` with the repaired lines, the glyph subset, the `.notdef`, the production-name
    /// setting, the autohinter's options and the version applied; `None` when the request changes
    /// none of them.
    pub(super) fn font(&self, p: &Params, font: &Font, warnings: &mut Vec<String>) -> Result<Option<Font>> {
        warnings.extend(self.notes.iter().cloned());
        let filters = !self.filters.is_empty() || self.propagate_anchors.is_some();
        let changes = self.fix_compatibility || self.autohint_options.is_some();
        if self.glyphs.is_none() && self.notdef == Notdef::Auto && self.production_names.is_none() && self.bump.is_none() && !filters && !changes {
            return Ok(None);
        }
        let mut out = if self.fix_compatibility { with_lines_repaired(font, warnings)? } else { font.clone() };
        if let Some(text) = &self.autohint_options {
            // Those of a master or an instance would win over the font's.
            for master in Arc::make_mut(&mut out.masters).iter_mut() {
                master.params.remove(TTF_AUTOHINT_OPTIONS);
            }
            for instance in Arc::make_mut(&mut out.instances).iter_mut() {
                instance.params.remove(TTF_AUTOHINT_OPTIONS);
            }
            Arc::make_mut(&mut out.info).params.set(TTF_AUTOHINT_OPTIONS, plist::Value::String(plist::Str::new(text.as_str())));
        }
        if let Some(on) = self.propagate_anchors {
            let ufo = matches!(
                font.source.format,
                glyphcraft_model::SourceFormat::Ufo | glyphcraft_model::SourceFormat::Ufoz | glyphcraft_model::SourceFormat::Designspace
            );
            if on && ufo {
                warnings.push("`outlines.propagateAnchors`: a UFO propagates anchors where its filter list says so".into());
            }
            Arc::make_mut(&mut out.info).params.set(PROPAGATE_ANCHORS_PARAM, plist::Value::Bool(on));
        }
        for text in &self.filters {
            Arc::make_mut(&mut out.info).params.0.push(glyphcraft_model::Param::new("Filter", plist::Value::String(plist::Str::new(text.as_str()))));
        }
        if let Some(names) = &self.glyphs {
            let keep = closure(p, font, names)?;
            for i in 0..out.glyphs.len() {
                let Some(mut g) = out.glyphs.get_mut_at(i) else { continue };
                if g.export && !keep.contains(g.name.as_str()) {
                    g.export = false;
                }
            }
        }
        if self.notdef == Notdef::Replace {
            out.glyphs.remove(".notdef");
        }
        if let Some(on) = self.production_names {
            // A master's or an instance's own parameter would win over the font's. A project compile sets the
            // masters' itself: its glyph names come from the GlyphOrderAndAliasDB.
            let other = |p: &glyphcraft_model::Param| catalogue_name(&p.name) != DONT_USE_PRODUCTION_NAMES;
            for instance in Arc::make_mut(&mut out.instances).iter_mut() {
                instance.params.0.retain(other);
            }
            if !super::compile_project::requested(p) {
                for master in Arc::make_mut(&mut out.masters).iter_mut() {
                    master.params.0.retain(other);
                }
            }
            let info = Arc::make_mut(&mut out.info);
            info.params.0.retain(other);
            if on {
                info.settings.disables_nice_names = None;
            } else {
                info.params.set(DONT_USE_PRODUCTION_NAMES, plist::Value::Bool(true));
            }
        }
        if let Some(bump) = self.bump {
            // A project compile takes its version from the feature code's FontRevision.
            let in_code = super::compile_project::requested(p) && bump_font_revision(&mut out, bump, warnings);
            if !in_code {
                let (major, minor) = bumped(font.version_major, font.version_minor, bump);
                out.version_major = major;
                out.version_minor = minor;
            }
        }
        Ok(Some(out))
    }

    /// `bytes` (one static font) with the `post` format and the tables left out applied, and the
    /// raw tables `tables` asks for taken from the result. `warnings` gets the tables asked for
    /// that the font does not have.
    pub(super) fn rewrite(&self, bytes: Vec<u8>, warnings: &mut Vec<String>) -> Result<(Vec<u8>, TableBytes)> {
        if !self.rewrites() {
            return Ok((bytes, Vec::new()));
        }
        let parsed = sfnt::parse(&bytes).map_err(|e| EngineError::Internal(format!("reading the compiled font: {e}")))?;
        let mut post: Option<Vec<u8>> = None;
        if self.post_format == Some(3)
            && let Some(old) = parsed.get(*b"post")
        {
            post = Some(post_format_3(old)?);
        }
        for tag in &self.exclude {
            if parsed.get(*tag).is_none() {
                warnings.push(format!("`excludeTables`: the font has no {} table", tag_text(tag)));
            }
        }
        let tables: Vec<sfnt::Table<'_>> = parsed
            .tables
            .iter()
            .filter(|t| !self.exclude.contains(&t.tag))
            .map(|t| match (&post, &t.tag) {
                (Some(data), b"post") => sfnt::Table { tag: t.tag, data: data.as_slice() },
                _ => *t,
            })
            .collect();
        let mut raw = Vec::with_capacity(self.tables.len());
        for tag in &self.tables {
            match tables.iter().find(|t| t.tag == *tag) {
                Some(t) => raw.push((*tag, t.data.to_vec())),
                None => warnings.push(format!("`tables`: the font has no {} table to write", tag_text(tag))),
            }
        }
        if post.is_none() && self.exclude.is_empty() {
            return Ok((bytes, raw));
        }
        let rebuilt = sfnt::assemble(parsed.flavor, &tables).map_err(|e| EngineError::Internal(format!("rewriting the compiled font: {e}")))?;
        Ok((rebuilt, raw))
    }
}

/// `font` with the lines that are curves in other masters made curves
/// ([`glyphcraft_interp::repair`]), each repair reported in `warnings`, and the hints of the changed
/// layers on the nodes they were on. A font whose designspace cannot be read comes back as it is:
/// the build says what is wrong with it.
fn with_lines_repaired(font: &Font, warnings: &mut Vec<String>) -> Result<Font> {
    let Ok(designspace) = glyphcraft_interp::Designspace::new(font) else { return Ok(font.clone()) };
    let Some((repaired, repairs)) = glyphcraft_interp::repair::lines_to_curves(font, &designspace) else { return Ok(font.clone()) };
    warnings.extend(repairs.iter().take(MAX_REPAIR_NOTES).map(|r| r.describe(font)));
    if repairs.len() > MAX_REPAIR_NOTES {
        warnings.push(format!("lines of {} more shapes became curves, as other layers have them", repairs.len() - MAX_REPAIR_NOTES));
    }
    let (repaired, hints) =
        glyphcraft_hinting::remap_after_edit(font, repaired, glyphcraft_hinting::RemapMode::Edit, &glyphcraft_hinting::Renumbered::default())
            .map_err(|e| EngineError::Internal(format!("moving the hints of the repaired glyphs: {e}")))?;
    warnings.extend(hints.removed);
    Ok(repaired)
}

/// The text of `tag`, without its padding spaces (`CFF `, `cvt `).
pub(super) fn tag_text(tag: &Tag) -> String {
    String::from_utf8_lossy(tag).trim_end().to_string()
}

/// The name of the raw table file of `tag` for the font file `name`: its stem, a dot and the tag, with `_` for a
/// slash in the tag (`OS/2`), which would name a folder.
pub(super) fn raw_name(name: &str, tag: &Tag) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    };
    format!("{stem}.{}", tag_text(tag).replace(['/', '\\'], "_"))
}

/// The value at `key`: true, false or absent.
fn flag(p: &Params, key: &str) -> Result<Option<bool>> {
    match p.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(p.bad(format!("`{key}` must be true or false"))),
    }
}

/// The `true`/`false` at `key` of `group` (named `name` in messages).
fn group_flag(p: &Params, group: &Map<String, Value>, name: &str, key: &str) -> Result<Option<bool>> {
    match group.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(p.bad(format!("`{name}.{key}` must be true or false"))),
    }
}

/// The new keys of the `outlines` group.
fn read_outlines(p: &Params, options: &mut Options, out: &mut OutputRequest) -> Result<()> {
    let Some(group) = p.opt_object("outlines")? else { return Ok(()) };
    options.components.split_mixed = group_flag(p, group, "outlines", "preferSimpleGlyphs")? == Some(false);
    options.components.erase_open_corners = group_flag(p, group, "outlines", "eraseOpenCorners")?;
    out.propagate_anchors = group_flag(p, group, "outlines", "propagateAnchors")?;
    if let Some(list) = group.get("filters").filter(|v| !v.is_null()) {
        const MESSAGE: &str = "`outlines.filters` is a list of filter strings (a filter and its values, joined by semicolons)";
        let items = list.as_array().ok_or_else(|| p.bad(MESSAGE))?;
        if items.len() > glyphcraft_fontinfo::MAX_FILTER_STRINGS {
            return Err(p.bad(format!("`outlines.filters` holds at most {} filters", glyphcraft_fontinfo::MAX_FILTER_STRINGS)));
        }
        for item in items {
            let text = item.as_str().filter(|t| !t.trim().is_empty()).ok_or_else(|| p.bad(MESSAGE))?;
            out.filters.push(text.to_string());
        }
    }
    if let Some(on) = group_flag(p, group, "outlines", "autoUseMyMetrics")? {
        options.use_my_metrics = on;
    }
    Ok(())
}

/// The `cff` group.
fn read_cff(p: &Params, options: &mut Options) -> Result<()> {
    let Some(group) = p.opt_object("cff")? else { return Ok(()) };
    if let Some(key) = group.keys().find(|k| !CFF_KEYS.contains(&k.as_str())) {
        return Err(EngineError::Unsupported(format!("`cff.{key}`")));
    }
    if let Some(v) = group.get("roundTolerance").filter(|v| !v.is_null()) {
        let t = v.as_f64().filter(|t| t.is_finite() && (0.0..=0.5).contains(t));
        options.cff.round_tolerance = Some(t.ok_or_else(|| p.bad("`cff.roundTolerance` must be a number from 0 to 0.5"))?);
    }
    if let Some(v) = group.get("optimize").filter(|v| !v.is_null()) {
        let level = v.as_u64().filter(|n| *n <= 2).ok_or_else(|| p.bad("`cff.optimize` is 0, 1 or 2"))?;
        if level < 2 {
            if p.get("subroutinize").and_then(Value::as_bool) == Some(true) {
                return Err(p.bad("`cff.optimize` 0 and 1 write no subroutines: leave out `subroutinize: true`"));
            }
            options.subroutinize = Some(false);
        }
        options.cff.specialise = level > 0;
    }
    if let Some(v) = group.get("maxSubrs").filter(|v| !v.is_null()) {
        const LIMIT: u64 = glyphcraft_compile::MAX_SUBRS_PER_INDEX as u64;
        let n = v.as_u64().filter(|n| *n <= LIMIT).ok_or_else(|| p.bad(format!("`cff.maxSubrs` must be a whole number from 0 to {LIMIT}")))?;
        // 0 stands for the format's limit.
        options.cff.max_subrs =
            if n == 0 { glyphcraft_compile::MAX_SUBRS_PER_INDEX } else { usize::try_from(n).unwrap_or(glyphcraft_compile::MAX_SUBRS_PER_INDEX) };
    }
    if let Some(on) = group_flag(p, group, "cff", "optimizeWidths")? {
        options.cff.optimize_widths = on;
    }
    // `cidKeyed` is read with the CID-keyed parameters (`compile_cid`).
    if let Some(on) = group_flag(p, group, "cff", "warnUnhinted")? {
        options.cff.warn_unhinted = on;
    }
    Ok(())
}

/// `bumpVersion`: true (by 0.005), a whole number of thousandths (a number or its text), or the
/// version itself as `X.YYY`.
fn bump(p: &Params) -> Result<Option<Bump>> {
    const MESSAGE: &str = "`bumpVersion` is true, a whole number of thousandths from 1 to 65535, or a version written X.YYY";
    match p.get("bumpVersion") {
        None | Some(Value::Null | Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(Bump::By(DEFAULT_BUMP))),
        Some(Value::Number(n)) => match n.as_u64().and_then(|n| u16::try_from(n).ok()).filter(|n| *n > 0) {
            Some(n) => Ok(Some(Bump::By(u32::from(n)))),
            None => Err(p.bad(MESSAGE)),
        },
        Some(Value::String(s)) => parse_bump(s).ok_or_else(|| p.bad(format!("{MESSAGE}, got \"{s}\""))).map(Some),
        Some(_) => Err(p.bad(MESSAGE)),
    }
}

/// A `bumpVersion` text: `true`, `N` thousandths or `X.YYY`.
fn parse_bump(s: &str) -> Option<Bump> {
    let s = s.trim();
    if s == "true" {
        return Some(Bump::By(DEFAULT_BUMP));
    }
    match s.split_once('.') {
        None => s.parse::<u16>().ok().filter(|n| *n > 0).map(|n| Bump::By(u32::from(n))),
        Some((major, minor)) => {
            if minor.is_empty() || minor.len() > 3 || !minor.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let major = major.parse::<u16>().ok()?;
            // `1.5` is 1.500: the digits are thousandths, padded on the right.
            let padded = format!("{minor:0<3}");
            Some(Bump::To(major, padded.parse::<u16>().ok()?))
        }
    }
}

/// The version `major.minor` (minor in thousandths) after `bump`; the minor part carries into
/// the major one past 999, and the major one stops at its largest value.
fn bumped(major: u16, minor: u16, bump: Bump) -> (u16, u16) {
    match bump {
        Bump::To(major, minor) => (major, minor),
        Bump::By(step) => {
            let total = u32::from(major).saturating_mul(1000).saturating_add(u32::from(minor)).saturating_add(step);
            match u16::try_from(total / 1000) {
                Ok(major) => (major, u16::try_from(total % 1000).unwrap_or(0)),
                Err(_) => (u16::MAX, 999),
            }
        }
    }
}

/// Largest major version a `head` table's FontRevision holds.
const MAX_REVISION: u16 = 32_767;

/// Changes each `FontRevision` statement of the feature code by `bump`, as the reference's `-rev`
/// option does; `false` when the code has none. A version past [`MAX_REVISION`] is not written,
/// with a warning.
fn bump_font_revision(font: &mut Font, bump: Bump, warnings: &mut Vec<String>) -> bool {
    let stated = |s: &glyphcraft_model::Snippet| !s.disabled && font_revision(&s.code, 0).is_some();
    if !font.features.prefixes.iter().chain(&font.features.features).any(stated) {
        return false;
    }
    let features = Arc::make_mut(&mut font.features);
    for snippet in features.prefixes.iter_mut().chain(&mut features.features).filter(|s| !s.disabled) {
        let mut from = 0;
        while let Some((range, major, minor)) = font_revision(&snippet.code, from) {
            let (major, minor) = bumped(major, minor, bump);
            if major > MAX_REVISION || (major == MAX_REVISION && minor > 0) {
                warnings.push(format!("the version {major}.{minor:03} is above {MAX_REVISION}.000, the highest a font holds: it was left as it is"));
                return true;
            }
            let text = format!("{major}.{minor:03}");
            from = range.start + text.len();
            snippet.code.replace_range(range, &text);
        }
    }
    true
}

/// The first `FontRevision` number of `code` at or after byte `from` that is not in a comment:
/// where it stands, its major part and its decimals in thousandths.
fn font_revision(code: &str, from: usize) -> Option<(std::ops::Range<usize>, u16, u16)> {
    const KEYWORD: &str = "FontRevision";
    let mut at = from;
    loop {
        let found = at + code.get(at..)?.find(KEYWORD)?;
        at = found + KEYWORD.len();
        let line = code.get(..found)?.rsplit(['\n', '\r']).next().unwrap_or_default();
        let rest = code.get(at..)?;
        let number = rest.trim_start();
        if line.contains('#') || number.len() == rest.len() {
            continue;
        }
        let start = at + (rest.len() - number.len());
        let length = number.bytes().take_while(|b| b.is_ascii_digit() || *b == b'.').count();
        let Some((major, minor)) = number.get(..length)?.split_once('.') else { continue };
        let thousandths = minor.get(..3).map_or_else(|| format!("{minor:0<3}"), str::to_string);
        if let (Ok(major), Ok(minor)) = (major.parse(), thousandths.parse()) {
            return Some((start..start + length, major, minor));
        }
    }
}

/// The tags at `key`, each once.
fn tags(p: &Params, key: &str) -> Result<Vec<Tag>> {
    let Some(list) = p.opt_strings(key)? else { return Ok(Vec::new()) };
    if list.len() > MAX_TAGS {
        return Err(p.bad(format!("`{key}` holds at most {MAX_TAGS} tags")));
    }
    let mut out = Vec::with_capacity(list.len());
    for text in list {
        let tag = glyphcraft_tables::sfnt::parse_tag(text).map_err(|e| p.bad(format!("`{key}`: {e}")))?;
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    Ok(out)
}

/// The glyphs `names` keep: themselves, `.notdef`, and every glyph their components reach in any
/// layer. Each name must be a glyph of `font`.
fn closure(p: &Params, font: &Font, names: &[String]) -> Result<HashSet<String>> {
    let mut keep: HashSet<String> = HashSet::new();
    let mut todo: Vec<&str> = Vec::new();
    for name in names {
        if font.glyph(name).is_none() {
            return Err(p.bad(format!("`glyphs`: there is no glyph `{name}`")));
        }
        todo.push(name);
    }
    if font.glyph(".notdef").is_some() {
        todo.push(".notdef");
    }
    let mut steps = 0usize;
    while let Some(name) = todo.pop() {
        if !keep.insert(name.to_string()) {
            continue;
        }
        let Some(glyph) = font.glyph(name) else { continue };
        for layer in &glyph.layers {
            for shape in &layer.shapes {
                if let Shape::Component(c) = shape {
                    steps = steps.saturating_add(1);
                    if steps > MAX_CLOSURE_STEPS {
                        return Err(EngineError::Unsupported(format!("following more than {MAX_CLOSURE_STEPS} components for `glyphs`")));
                    }
                    if !keep.contains(c.glyph.as_str()) {
                        todo.push(c.glyph.as_str());
                    }
                }
            }
        }
    }
    Ok(keep)
}

/// `old` (a `post` table) as format 3: its header with the version changed and no glyph names.
fn post_format_3(old: &[u8]) -> Result<Vec<u8>> {
    const HEADER: usize = 32;
    let mut out = old.get(..HEADER).ok_or_else(|| EngineError::Internal("the compiled post table is too short".into()))?.to_vec();
    if let Some(version) = out.get_mut(..4) {
        version.copy_from_slice(&0x0003_0000u32.to_be_bytes());
    }
    Ok(out)
}

/// The glyph data with the files at `paths` on top of the document's (the user's files, then the
/// files beside the source unless the font turns them off). A file that cannot be read or parsed
/// stops the build, since it was asked for by name.
fn glyph_data(p: &Params, s: &Session, paths: &[&str], notes: &mut Vec<String>) -> Result<Arc<GlyphData>> {
    if paths.len() > MAX_GLYPH_DATA_FILES {
        return Err(p.bad(format!("`glyphData` names at most {MAX_GLYPH_DATA_FILES} files")));
    }
    let mut files: Vec<(String, Vec<u8>)> = Vec::with_capacity(paths.len());
    for path in paths {
        let path = PathBuf::from(path);
        crate::file_access::check_read(&path).map_err(|e| p.bad(format!("`glyphData`: {e}")))?;
        let input = super::file_io::read_input_up_to(&path, xml::MAX_FILE_BYTES)?;
        if input.bytes.len() > xml::MAX_FILE_BYTES {
            return Err(p.bad(format!("`glyphData`: {} is larger than {} bytes", path.display(), xml::MAX_FILE_BYTES)));
        }
        files.push((path.display().to_string(), input.bytes));
    }
    let named: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let mut problems = Vec::new();
    let parsed = crate::glyph_data::parse_files(&named, &mut problems);
    if parsed.len() < files.len() {
        return Err(p.bad(format!("`glyphData`: {}", problems.join("; "))));
    }
    notes.append(&mut problems);
    let doc = s.doc()?;
    let source: &[Vec<glyphcraft_model::glyphdata::Record>] =
        if crate::glyph_data::ignores_source_files(&doc.font) { &[] } else { doc.glyph_data.files.as_slice() };
    let mut problems = Vec::new();
    let merged = crate::glyph_data::merge(&[s.user_glyph_data.files.as_slice(), source, parsed.as_slice()], &mut problems);
    match merged {
        Some(data) if problems.is_empty() => Ok(data),
        _ => Err(p.bad(format!("`glyphData`: {}", problems.join("; ")))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_font_revision_is_found_outside_comments() {
        let code = "# FontRevision 9.000;\ntable head {\n\tFontRevision  1.02;\n} head;";
        let (range, major, minor) = font_revision(code, 0).unwrap();
        assert_eq!((code.get(range.clone()), major, minor), (Some("1.02"), 1, 20));
        assert_eq!(font_revision(code, range.end), None);
        for none in ["", "FontRevision", "FontRevision ;", "FontRevision 1;", "FontRevision1.0;", "FontRevision 1.2.3;", "FontRevision é"] {
            assert_eq!(font_revision(none, 0), None, "{none}");
        }
    }

    #[test]
    fn a_bumped_version_carries_into_the_major_part() {
        assert_eq!(bumped(1, 0, Bump::By(5)), (1, 5));
        assert_eq!(bumped(1, 998, Bump::By(5)), (2, 3));
        assert_eq!(bumped(u16::MAX, 999, Bump::By(5)), (u16::MAX, 999));
        assert_eq!(parse_bump("2.5"), Some(Bump::To(2, 500)));
        assert_eq!(parse_bump("2.050"), Some(Bump::To(2, 50)));
        assert_eq!(parse_bump("12"), Some(Bump::By(12)));
        assert_eq!(parse_bump("true"), Some(Bump::By(5)));
        for bad in ["", "0", "1.2345", "x.1", "1.", "-3"] {
            assert_eq!(parse_bump(bad), None, "{bad}");
        }
    }

    /// Nodes 2 and 3 of Thin's path move on by two when the line before them becomes a curve.
    #[test]
    #[allow(clippy::unwrap_used, clippy::indexing_slicing)]
    fn a_repaired_layer_keeps_its_hints_on_their_nodes() {
        use glyphcraft_hinting::{Edge, NodeRef, PsHint, PsHintKind, ps_hints, set_ps_hints};
        use glyphcraft_model::{Axis, Glyph, GlyphTable, Layer, Master, Node, NodeKind, Path, Shape};
        let layer = |master: &str, nodes: &[(f64, f64, NodeKind)]| {
            let mut l = Layer::new(master, 500.0);
            l.shapes.push(Shape::Path(Path::new(true, nodes.iter().map(|&(x, y, kind)| Node::new(x, y, kind)).collect())));
            l
        };
        let line = |x: f64, y: f64| (x, y, NodeKind::Line);
        let off = |x: f64, y: f64| (x, y, NodeKind::OffCurve);
        let mut thin = layer("thin", &[line(0.0, 0.0), line(300.0, 0.0), line(300.0, 700.0), line(0.0, 650.0)]);
        let stem = PsHint {
            horizontal: false,
            kind: PsHintKind::Stem,
            origin: Edge::Node(NodeRef { path: 0, node: 3 }),
            other: Some(Edge::Node(NodeRef { path: 0, node: 2 })),
            source: None,
        };
        set_ps_hints(&mut thin, &[stem]).unwrap();
        let black = layer(
            "black",
            &[line(0.0, 0.0), off(100.0, -20.0), off(200.0, -20.0), (400.0, 0.0, NodeKind::Curve), line(400.0, 700.0), line(0.0, 650.0)],
        );
        let mut font = Font::new("Fix");
        font.axes = Arc::new(vec![Axis { name: "Weight".into(), tag: "wght".into(), ..Axis::default() }]);
        let master = |id: &str, at: f64| Master { id: id.into(), name: id.into(), location: vec![at], ..Master::default() };
        font.masters = Arc::new(vec![master("thin", 100.0), master("black", 900.0)]);
        let mut a = Glyph::new("a");
        a.layers = vec![thin, black];
        font.glyphs = GlyphTable::from_glyphs(vec![Arc::new(a)]);

        let mut warnings = Vec::new();
        let fixed = with_lines_repaired(&font, &mut warnings).unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        let hints = ps_hints(&fixed.glyph("a").unwrap().layers[0]).unwrap();
        let (origin, other) = (hints[0].1.origin, hints[0].1.other);
        assert_eq!((origin, other), (Edge::Node(NodeRef { path: 0, node: 5 }), Some(Edge::Node(NodeRef { path: 0, node: 4 }))));
    }

    #[test]
    fn a_raw_table_file_takes_the_font_files_stem() {
        assert_eq!(raw_name("Font-Regular.ttf", b"CFF "), "Font-Regular.CFF");
        assert_eq!(raw_name("ttf/Font.otf", b"GPOS"), "ttf/Font.GPOS");
        assert_eq!(raw_name("noext", b"cvt "), "noext.cvt");
        assert_eq!(raw_name("ttf/Font.ttf", b"OS/2"), "ttf/Font.OS_2");
    }
}
