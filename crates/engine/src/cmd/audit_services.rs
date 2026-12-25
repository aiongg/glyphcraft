//! The engine's side of the audit services (`glyphcraft_audit::AuditServices`) and the three
//! shortcut commands that reproduce the reference tools with their own option sets
//! (`docs/spec/21-qa.md` § 6): `audit.checkOutlines`, `audit.checkInterpolation` and
//! `audit.compareFamily`. Each shortcut turns its options into one `audit.run` call.
//!
//! Services: the in-memory compile of a source's instances (as TrueType, and as CFF for the checks
//! that need it), with the source map that lets binary findings name source glyphs and Font Info
//! fields, and the master-compatibility report
//! (`glyphcraft_audit::structural_report`), the designspace problems, shaping through `glyphcraft_shaping`, and automatic
//! alignment and the default anchors (`glyphcraft_components`). The TTX
//! round trip and rasterising answer "not available", which makes the checks that need them skip
//! with the reason.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use glyphcraft_audit::run::MAX_SOURCE_INSTANCES;
use glyphcraft_audit::services::{
    Attachment, CompiledInstance, DesignspaceProblem, GlyphSetFile, LayerAlignment, MAX_BATCH_GLYPHS, MAX_SHAPED_GLYPHS, ShapeRequest, ShapedGlyph,
    ShapingTestFile, UndefinedFeatureGlyph,
};
use glyphcraft_audit::{AuditServices, CompatibilityReport, SourceMap, Unavailable};
use glyphcraft_compile::Flavour;
use glyphcraft_compile::var::VariableOptions;
use glyphcraft_compile::{DataRef, Options};
use glyphcraft_components::own_names::OwnNames;
use glyphcraft_components::{AnchorCache, align, default_anchors, propagate};
use glyphcraft_features::auto::{AutoContext, refresh};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Font, Glyph, GlyphTable, Layer, Target};
use glyphcraft_tables::outlines::{OutlineAction, OutlineOptions};
use serde_json::{Map, Value, json};

use super::file_io::{self, InputKind, OutputRequest};
use super::master_set;
use super::*;
use crate::params::Params;
use crate::{EngineError, work};

mod glyph_hash;
mod outline_cleanup;

/// The `format` of an instance compiled as TrueType.
const TRUETYPE_FORMAT: &str = "ttf";
/// What the note of a run says of a font that could not be made to be checked, after its name.
pub const NOT_COMPILED: &str = "could not be compiled";
/// The `format` of an instance compiled as CFF.
pub(super) const CFF_FORMAT: &str = "otf";

/// A font's glyphs, with the names of the anchors read from them.
type LastOwnNames = (GlyphTable, Arc<OwnNames>);

/// The services the engine gives the audit.
#[derive(Clone, Default)]
pub struct EngineServices {
    /// The glyph data of the font examined; `None` is the built-in database.
    data: Option<Arc<GlyphData>>,
    /// The folder a relative shaping test path starts from.
    base: Option<std::path::PathBuf>,
    /// The names of the anchors in the font examined last, with its glyphs as they were.
    own_names: Arc<Mutex<Option<LastOwnNames>>>,
}

fn unavailable(e: impl std::fmt::Display) -> Unavailable {
    Unavailable::new(e.to_string())
}

impl AuditServices for EngineServices {
    fn compile_instances(&self, font: &Font) -> std::result::Result<Vec<CompiledInstance>, Unavailable> {
        let (instances, notes) = self.compile_all(font, &super::compile::source_options(None, &Default::default()), &[Flavour::TrueType]);
        if instances.is_empty() {
            return Err(Unavailable::new(notes.first().cloned().unwrap_or_else(|| "the source has nothing to compile".into())));
        }
        Ok(instances)
    }

    fn compatibility(&self, font: &Font) -> std::result::Result<CompatibilityReport, Unavailable> {
        let mut report = glyphcraft_audit::structural_report(font);
        report.matchable = super::match_masters::matchable(font, report.compatible.keys().map(String::as_str));
        Ok(report)
    }

    fn glyphs_checked(&self, done: usize, total: usize) -> bool {
        if done == 0 {
            work::plan(total)
        } else {
            work::advance(1, "glyph checks")
        }
        !work::cancelled()
    }

    fn designspace_problems(&self, font: &Font) -> std::result::Result<Vec<DesignspaceProblem>, Unavailable> {
        let problems = glyphcraft_interp::problems::problems(font).into_iter().map(|p| DesignspaceProblem {
            code: p.code,
            message: p.message,
            masters: p.masters.iter().filter_map(|&i| font.masters.get(i)).map(|m| m.id.clone()).collect(),
            instance: p.instances.first().and_then(|&i| font.instances.get(i)).map(|i| i.name.clone()),
            axis: p.axis.and_then(|i| font.axes.get(i)).map(|a| a.tag.clone()),
        });
        Ok(problems.collect())
    }

    fn instances_beyond_masters(&self, font: &Font, instances: &[usize]) -> std::result::Result<Vec<Vec<usize>>, Unavailable> {
        Ok(glyphcraft_interp::instance::instances_beyond_masters(font, instances))
    }

    /// As the window and `spacing.listOutOfSyncMetrics` find them ([`crate::spacing_state`]).
    fn metrics_sync(&self, font: &Font, glyph: &Glyph) -> Vec<glyphcraft_spacing::Finding> {
        let interp = super::metrics_keys::KeyInterp::default();
        self.glyph_data().map(|data| glyphcraft_spacing::scan_glyph_with(font, &data, Some(&interp), glyph)).unwrap_or_default()
    }

    fn shape(&self, bytes: &[u8], request: &ShapeRequest) -> std::result::Result<Vec<ShapedGlyph>, Unavailable> {
        shape_compiled(bytes, request)
    }

    fn shape_all(&self, bytes: &[u8], requests: &[ShapeRequest]) -> std::result::Result<Vec<Vec<ShapedGlyph>>, Unavailable> {
        let font = shaping_font(bytes)?;
        let mut total = 0usize;
        // Requests for one location follow each other and share the font placed there, which
        // keeps its shaping plans.
        let mut placed: Option<(&[(String, f64)], glyphcraft_shaping::ShapingFont)> = None;
        requests
            .iter()
            .map(|request| {
                let at = request.location.as_slice();
                if !at.is_empty() && placed.as_ref().is_none_or(|(kept, _)| *kept != at) {
                    placed = Some((at, place(&font, at)?));
                }
                let font = placed.as_ref().filter(|_| !at.is_empty()).map_or(&font, |(_, placed)| placed);
                let glyphs = shape_at(font, request)?;
                total = total.saturating_add(glyphs.len());
                if total > MAX_BATCH_GLYPHS {
                    return Err(Unavailable::new(format!("shaping gives more than {MAX_BATCH_GLYPHS} glyphs")));
                }
                Ok(glyphs)
            })
            .collect()
    }

    fn shaping_tests(&self, path: &str) -> std::result::Result<Vec<ShapingTestFile>, Unavailable> {
        shaping_test_files(self.base.as_deref(), path)
    }

    fn undefined_feature_glyphs(&self, font: &Font) -> std::result::Result<Vec<UndefinedFeatureGlyph>, Unavailable> {
        let data = self.glyph_data()?;
        let read = |font: &Font| glyphcraft_features::glyph_refs::undefined_glyphs(font, &data).map_err(Unavailable::new);
        let mut found = read(font)?;
        // What stands in automatic code counts as the export writes it.
        if found.iter().any(|u| u.automatic)
            && glyphcraft_compile::layout::updates_features(&font.info.params)
            && !glyphcraft_model::is_ufo_family(font.source.format)
            && let Ok(cx) = AutoContext::from_font(font, &data, None)
            && let Ok(report) = refresh(&font.features, &cx)
        {
            found = read(&Font { features: Arc::new(report.features), ..font.clone() })?;
        }
        Ok(found
            .into_iter()
            .map(|u| UndefinedFeatureGlyph { glyph: u.name, kind: u.kind, entry: u.entry, index: u.index, line: u.line, span: u.span })
            .collect())
    }

    fn glyph_set_file(&self, path: &str) -> std::result::Result<GlyphSetFile, Unavailable> {
        let bytes = glyph_set_bytes(self.base.as_deref(), path)?;
        let listed = super::encodings::parse_glyph_set(&bytes).map_err(Unavailable::new)?;
        let data = self.glyph_data()?;
        let mut set = GlyphSetFile { code_points: listed.code_points, names: Vec::new() };
        for name in listed.names {
            let known = data.lookup(&name, &[]);
            match known.unicode {
                Some(u) => set.code_points.push(u.value),
                None => set.names.push((name, known.production_name.value)),
            }
        }
        Ok(set)
    }

    fn alignment(&self, font: &Font, glyph: &Glyph, layer: &Layer) -> std::result::Result<LayerAlignment, Unavailable> {
        let found = align::layer_alignment(font, glyph, layer, &mut AnchorCache::new(&*self.glyph_data()?)).map_err(unavailable)?;
        Ok(LayerAlignment {
            attachments: found
                .attachments
                .into_iter()
                .map(|a| Attachment { shape: a.shape, stored: a.stored, wanted: a.wanted, horizontal: a.horizontal })
                .collect(),
            aligned: found.aligned,
            width: found.width,
            unattached: found.unattached,
        })
    }

    fn default_anchors(&self, font: &Font, glyph: &str, layer: &str, here: &[String]) -> std::result::Result<Vec<String>, Unavailable> {
        let data = self.glyph_data()?;
        let own = self.own_names(font, &data);
        let here: Vec<&str> = here.iter().map(String::as_str).collect();
        Ok(default_anchors::font_anchor_names(font, &data, &own, glyph, layer, &here))
    }

    fn effective_anchors(&self, font: &Font, glyph: &str, layer: &str) -> std::result::Result<Vec<String>, Unavailable> {
        let data = self.glyph_data()?;
        let found = propagate::effective_anchors_with(font, Some(&*data), glyph, layer).map_err(unavailable)?;
        Ok(found.into_iter().map(|a| a.name).collect())
    }
}

/// A tag from text: at most four bytes, padded with spaces; `None` when empty, longer than four
/// bytes or not printable ASCII.
fn tag_of(text: &str) -> Option<glyphcraft_shaping::Tag> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 4 || !bytes.iter().all(|b| (0x20..=0x7e).contains(b)) {
        return None;
    }
    let mut out = [b' '; 4];
    for (slot, b) in out.iter_mut().zip(bytes) {
        *slot = *b;
    }
    Some(glyphcraft_shaping::Tag::new(&out))
}

/// Shapes `request` with a compiled font (no private-use map: every glyph the checks shape is
/// encoded), at its location when it is variable. Bad tags are refused with the reason; more
/// than [`MAX_SHAPED_GLYPHS`] output glyphs are cut there.
fn shape_compiled(bytes: &[u8], request: &ShapeRequest) -> std::result::Result<Vec<ShapedGlyph>, Unavailable> {
    let font = shaping_font(bytes)?;
    if request.location.is_empty() {
        return shape_at(&font, request);
    }
    shape_at(&place(&font, &request.location)?, request)
}

fn shaping_font(bytes: &[u8]) -> std::result::Result<glyphcraft_shaping::ShapingFont, Unavailable> {
    glyphcraft_shaping::ShapingFont::new(std::sync::Arc::from(bytes), &[]).map_err(|e| Unavailable::new(e.to_string()))
}

/// `font` at `location` (axis tags and user values).
fn place(font: &glyphcraft_shaping::ShapingFont, location: &[(String, f64)]) -> std::result::Result<glyphcraft_shaping::ShapingFont, Unavailable> {
    let mut at = Vec::new();
    for (axis, value) in location.iter().take(glyphcraft_shaping::MAX_LOCATION_AXES) {
        let tag = tag_of(axis).ok_or_else(|| Unavailable::new(format!("`{axis}` is not an axis tag")))?;
        at.push((tag, *value as f32));
    }
    Ok(font.at_location(&at))
}

/// Shapes `request` with `font`, which is at the request's location already.
fn shape_at(font: &glyphcraft_shaping::ShapingFont, request: &ShapeRequest) -> std::result::Result<Vec<ShapedGlyph>, Unavailable> {
    use glyphcraft_shaping::FeatureSetting;
    let unavailable = |e: glyphcraft_shaping::ShapeError| Unavailable::new(e.to_string());
    let script = match request.script.as_deref() {
        None => None,
        Some(s) => Some(tag_of(s).ok_or_else(|| Unavailable::new(format!("`{s}` is not a script code")))?),
    };
    let mut features = Vec::new();
    for (tag, value) in request.features.iter().take(glyphcraft_shaping::MAX_FEATURES) {
        let tag = tag_of(tag).ok_or_else(|| Unavailable::new(format!("`{tag}` is not a feature tag")))?;
        features.push(FeatureSetting { tag, value: *value, range: None });
    }
    let mut shape_request = glyphcraft_shaping::ShapeRequest::new(&request.text);
    shape_request.script = script;
    shape_request.language = request.language.as_deref().filter(|l| !l.is_empty());
    shape_request.features = &features;
    shape_request.direction = direction_of(request)?;
    let shaped = glyphcraft_shaping::shape(font, &shape_request).map_err(unavailable)?;
    Ok(shaped
        .into_iter()
        .take(MAX_SHAPED_GLYPHS)
        .map(|g| ShapedGlyph {
            glyph_id: u32::from(g.glyph),
            cluster: g.cluster,
            x_advance: g.x_advance,
            y_advance: g.y_advance,
            x_offset: g.x_offset,
            y_offset: g.y_offset,
        })
        .collect())
}

/// The direction a request asks for; `auto` takes that of the run the text starts with.
fn direction_of(request: &ShapeRequest) -> std::result::Result<glyphcraft_shaping::Direction, Unavailable> {
    use glyphcraft_shaping::Direction;
    Ok(match request.direction.as_deref().map(str::to_ascii_lowercase).as_deref() {
        None | Some("ltr") => Direction::LeftToRight,
        Some("rtl") => Direction::RightToLeft,
        Some("ttb") => Direction::TopToBottom,
        Some("btt") => Direction::BottomToTop,
        Some("auto") => glyphcraft_shaping::bidi::paragraph_runs(&request.text, None)
            .iter()
            .find(|r| r.range.start == 0)
            .map_or(Direction::LeftToRight, |r| r.direction),
        Some(other) => return Err(Unavailable::new(format!("`{other}` is not a direction (ltr, rtl, ttb, btt)"))),
    })
}

#[cfg(target_arch = "wasm32")]
fn glyph_set_bytes(_: Option<&std::path::Path>, _: &str) -> std::result::Result<Vec<u8>, Unavailable> {
    Err(Unavailable::new("glyph set files cannot be read in the browser"))
}

/// The bytes of the glyph set file at `path`, relative to `base`: a regular file inside the read
/// root, no longer than the list readers accept.
#[cfg(not(target_arch = "wasm32"))]
fn glyph_set_bytes(base: Option<&std::path::Path>, path: &str) -> std::result::Result<Vec<u8>, Unavailable> {
    use std::io::Read;

    let limit = super::encodings::MAX_FILE_BYTES;
    let given = std::path::Path::new(path);
    let full = match base {
        _ if given.is_absolute() => given.to_path_buf(),
        Some(base) => base.join(given),
        None => return Err(Unavailable::new("save the source first: the glyph set path is relative to it")),
    };
    crate::file_access::check_read(&full).map_err(Unavailable::new)?;
    if !std::fs::metadata(&full).map_err(unavailable)?.is_file() {
        return Err(Unavailable::new("it is not a file"));
    }
    let mut bytes = Vec::new();
    crate::file_access::open(&full).map_err(unavailable)?.take(limit as u64 + 1).read_to_end(&mut bytes).map_err(unavailable)?;
    if bytes.len() > limit {
        return Err(Unavailable::new(format!("it is longer than {limit} bytes")));
    }
    Ok(bytes)
}

#[cfg(target_arch = "wasm32")]
fn shaping_test_files(_: Option<&std::path::Path>, _: &str) -> std::result::Result<Vec<ShapingTestFile>, Unavailable> {
    Err(Unavailable::new("shaping test files cannot be read in the browser"))
}

#[cfg(not(target_arch = "wasm32"))]
fn shaping_test_files(base: Option<&std::path::Path>, path: &str) -> std::result::Result<Vec<ShapingTestFile>, Unavailable> {
    use glyphcraft_audit::services::{MAX_SHAPING_FILE_BYTES, MAX_SHAPING_FILES, MAX_SHAPING_TOTAL_BYTES};
    use std::io::Read;

    let given = std::path::Path::new(path);
    let full = match base {
        _ if given.is_absolute() => given.to_path_buf(),
        Some(base) => base.join(given),
        None => return Err(Unavailable::new("save the source first: the shaping test path is relative to it")),
    };
    let failed = |name: &str, why: String| ShapingTestFile { name: name.to_string(), text: Err(why) };
    if let Err(e) = crate::file_access::check_read(&full) {
        return Ok(vec![failed(path, e)]);
    }
    let mut files = Vec::new();
    let mut out = Vec::new();
    if full.is_dir() {
        let entries = match crate::file_access::read_dir(&full) {
            Ok(entries) => entries,
            Err(e) => return Ok(vec![failed(path, e.to_string())]),
        };
        for entry in entries.flatten().map(|e| e.path()) {
            if entry.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                files.push(entry);
            }
            if files.len() > MAX_SHAPING_FILES {
                out.push(failed(path, format!("it holds more than {MAX_SHAPING_FILES} test files")));
                files.truncate(MAX_SHAPING_FILES);
                break;
            }
        }
        files.sort();
    } else {
        files.push(full);
    }
    let mut total = 0u64;
    for file in files {
        let name = file.file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
        // Each file on its own: a link in the folder may lead outside the read root. Only a
        // regular file is opened, as a pipe or device would block or never end.
        let text = crate::file_access::check_read(&file)
            .and_then(|()| std::fs::metadata(&file).map_err(|e| e.to_string()))
            .and_then(|m| if m.is_file() { Ok(()) } else { Err("it is not a file".to_string()) })
            .and_then(|()| crate::file_access::open(&file).map_err(|e| e.to_string()))
            .and_then(|f| {
                let mut text = String::new();
                f.take(MAX_SHAPING_FILE_BYTES + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
                let size = text.len() as u64;
                total = total.saturating_add(size);
                if size > MAX_SHAPING_FILE_BYTES {
                    Err(format!("it is larger than {MAX_SHAPING_FILE_BYTES} bytes"))
                } else if total > MAX_SHAPING_TOTAL_BYTES {
                    Err(format!("the test files together are larger than {MAX_SHAPING_TOTAL_BYTES} bytes"))
                } else {
                    Ok(text)
                }
            });
        out.push(ShapingTestFile { name, text });
        if total > MAX_SHAPING_TOTAL_BYTES {
            break;
        }
    }
    Ok(out)
}

impl EngineServices {
    /// The services for a font whose glyph data is `data`.
    pub fn with_glyph_data(data: Option<Arc<GlyphData>>) -> Self {
        EngineServices { data, ..EngineServices::default() }
    }

    /// The services for a run whose first source or font is the file `path`.
    pub fn beside(path: Option<&str>) -> Self {
        let base = path.and_then(|p| std::path::Path::new(p).parent()).map(|p| if p.as_os_str().is_empty() { ".".into() } else { p.to_path_buf() });
        EngineServices { base, ..EngineServices::default() }
    }

    fn glyph_data(&self) -> std::result::Result<Arc<GlyphData>, Unavailable> {
        match &self.data {
            Some(data) => Ok(data.clone()),
            None => crate::glyph_data::builtin().map_err(unavailable),
        }
    }

    /// How `font` names the places of its marks; read once for the font.
    fn own_names(&self, font: &Font, data: &GlyphData) -> Arc<OwnNames> {
        let mut last = self.own_names.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((glyphs, own)) = last.as_ref()
            && std::ptr::eq(glyphs.as_arcs(), font.glyphs.as_arcs())
        {
            return Arc::clone(own);
        }
        let own = Arc::new(OwnNames::of(font, data));
        *last = Some((font.glyphs.clone(), Arc::clone(&own)));
        own
    }

    /// Compiles each exporting static instance of `font` with `options` (the default master when it has none),
    /// at most [`MAX_SOURCE_INSTANCES`], in each of `flavours`, and with TrueType also the variable
    /// font when the source has several masters: that of its first variable font setting, or the
    /// default one. Each is built as the export builds it, filters and Scale to UPM included.
    /// Returns what compiled, one flavour after the other, and one note per thing that did not.
    pub fn compile_all(&self, font: &Font, options: &Options, flavours: &[Flavour]) -> (Vec<CompiledInstance>, Vec<String>) {
        let mut out = Vec::new();
        let mut notes = Vec::new();
        let data = match self.glyph_data() {
            Ok(data) => data,
            Err(e) => {
                notes.push(format!("the source could not be compiled, so the binary checks skip it: {}", e.reason));
                return (out, notes);
            }
        };
        let options = Options { glyph_data: DataRef(Some(Arc::clone(&data))), ..options.clone() };
        let mut targets: Vec<(String, Target)> = font
            .instances
            .iter()
            .enumerate()
            .filter(|(_, i)| i.kind.is_none() && i.exports)
            .map(|(n, i)| (if i.name.is_empty() { format!("#{n}") } else { i.name.clone() }, Target::Instance(n)))
            .collect();
        if targets.is_empty()
            && let Ok(m) = font.default_master()
        {
            targets.push((m.name.clone(), Target::Master(m.id.clone())));
        }
        if targets.len() > MAX_SOURCE_INSTANCES {
            notes.push(format!("the source exports {} instances; the binary checks read the first {MAX_SOURCE_INSTANCES}", targets.len()));
            targets.truncate(MAX_SOURCE_INSTANCES);
        }
        for &flavour in flavours {
            let (format, readers) = match flavour {
                Flavour::TrueType => (TRUETYPE_FORMAT, "the binary checks"),
                Flavour::Cff => (CFF_FORMAT, "the checks of CFF fonts"),
            };
            for (name, target) in &targets {
                let params = match target {
                    Target::Instance(n) => font.instances.get(*n).map(|i| &i.params),
                    Target::Master(_) => None,
                };
                let job = super::compile::Job { label: name.clone(), source: "audit", target: target.clone() };
                match crate::export_steps::compile_exported(font, &job, flavour, &options, &data) {
                    Ok(c) => out.push(CompiledInstance {
                        name: name.clone(),
                        format,
                        variable: false,
                        bytes: c.bytes,
                        map: source_map(Some(name.clone()), params, c.glyph_order),
                    }),
                    Err(e) => notes.push(format!("the instance {name} {NOT_COMPILED}, so {readers} skip it: {e}")),
                }
            }
            if flavour != Flavour::TrueType || font.masters.len() < 2 {
                continue;
            }
            match compile_variable_exported(font, &options, &data) {
                Ok(v) => out.push(CompiledInstance {
                    name: v.file_stem.clone(),
                    format: TRUETYPE_FORMAT,
                    variable: true,
                    bytes: v.compiled.bytes,
                    map: source_map(None, None, v.compiled.glyph_order),
                }),
                Err(e) => notes.push(format!("the variable font {NOT_COMPILED}, so the binary checks skip it: {e}")),
            }
        }
        (out, notes)
    }
}

/// The TrueType variable font the export writes for `font`'s first variable font setting, or its
/// default one.
fn compile_variable_exported(font: &Font, options: &Options, data: &Arc<GlyphData>) -> Result<glyphcraft_compile::var::VariableFont> {
    // The filter strings of the command-backed filters need the command tables.
    crate::cmd::install()?;
    let own = glyphcraft_compile::var::with_subspace_settings(font)?;
    let font = own.as_ref().unwrap_or(font);
    let setting = glyphcraft_compile::var::variable_targets(font).first().copied().flatten();
    let ctx = crate::export_steps::StepContext { data };
    let prepared = crate::export_steps::prepare_variable(font, setting, &[], &ctx, &mut Vec::new())?;
    Ok(glyphcraft_compile::var::compile_variable(&prepared, setting, options, &VariableOptions::default())?)
}

/// Compiled fields and the source field or custom parameter that produces each
/// (`audit.scopeResolution`). Keys are `table.field`; name records are `name.<ID>`. Findings
/// without a field are looked up by `table[instance][axis]`, `table[instance]`, `table[axis]`,
/// then the table tag ([`SourceMap::locate`]). Values the compiler derives from the outlines
/// (`vhea.advanceHeightMax`, `maxp.numGlyphs`) have no row: there is no source field to change.
const SOURCE_FIELDS: &[(&str, &str)] = &[
    ("OS/2.usWinAscent", "master.customParameters.winAscent"),
    ("OS/2.usWinDescent", "master.customParameters.winDescent"),
    ("OS/2.sTypoAscender", "master.customParameters.typoAscender"),
    ("OS/2.sTypoDescender", "master.customParameters.typoDescender"),
    ("OS/2.sTypoLineGap", "master.customParameters.typoLineGap"),
    ("OS/2.sxHeight", "master.xHeight"),
    ("OS/2.sCapHeight", "master.capHeight"),
    ("OS/2.yStrikeoutSize", "master.customParameters.strikeoutSize"),
    ("OS/2.yStrikeoutPosition", "master.customParameters.strikeoutPosition"),
    ("OS/2.usWeightClass", "instance.weightClass"),
    ("OS/2.usWidthClass", "instance.widthClass"),
    ("OS/2.achVendID", "font.customParameters.vendorID"),
    ("OS/2.fsType", "font.customParameters.fsType"),
    ("OS/2.fsSelection", "instance.customParameters.fsSelection"),
    ("OS/2.ulCodePageRange1", "font.customParameters.codePageRanges"),
    ("OS/2.ulCodePageRange2", "font.customParameters.codePageRanges"),
    ("OS/2.ulUnicodeRange1", "font.customParameters.unicodeRanges"),
    ("OS/2.panose", "instance.customParameters.panose"),
    ("hhea.ascender", "master.customParameters.hheaAscender"),
    ("hhea.descender", "master.customParameters.hheaDescender"),
    ("hhea.lineGap", "master.customParameters.hheaLineGap"),
    ("head.unitsPerEm", "font.unitsPerEm"),
    ("head.fontRevision", "font.versionMajor"),
    ("post.italicAngle", "master.italicAngle"),
    ("post.underlinePosition", "font.customParameters.underlinePosition"),
    ("post.underlineThickness", "font.customParameters.underlineThickness"),
    ("post.isFixedPitch", "font.customParameters.isFixedPitch"),
    ("name.0", "font.copyrights"),
    ("name.1", "font.familyNames"),
    ("name.2", "instance.name"),
    ("name.3", "font.customParameters.uniqueID"),
    ("name.4", "instance.fullName"),
    ("name.5", "font.versionString"),
    ("name.6", "instance.postscriptFontName"),
    ("name.7", "font.trademarks"),
    ("name.8", "font.manufacturers"),
    ("name.9", "font.designers"),
    ("name.10", "font.descriptions"),
    ("name.11", "font.manufacturerURL"),
    ("name.12", "font.designerURL"),
    ("name.13", "font.licenses"),
    ("name.14", "font.licenseURL"),
    ("name.16", "instance.preferredFamilyNames"),
    ("name.17", "instance.preferredSubfamilyNames"),
    ("vhea.ascender", "master.customParameters.vheaVertAscender"),
    ("vhea.descender", "master.customParameters.vheaVertDescender"),
    ("vhea.lineGap", "master.customParameters.vheaVertLineGap"),
    ("vhea.caretSlopeRise", "font.customParameters.openTypeVheaCaretSlopeRise"),
    ("vhea.caretSlopeRun", "font.customParameters.openTypeVheaCaretSlopeRun"),
    ("vhea.caretOffset", "font.customParameters.openTypeVheaCaretOffset"),
    ("vmtx.advanceHeight", "layer.vertWidth"),
    ("vmtx.topSideBearing", "layer.vertOrigin"),
    ("fvar", "font.instances"),
    ("fvar[axis]", "font.axes"),
    ("fvar[instance]", "instance.name"),
    ("fvar[instance][axis]", "instance.axesValues"),
    ("STAT", "font.axes"),
    ("STAT[axis]", "font.axes"),
    ("gasp", "font.customParameters.gasp Table"),
    ("GDEF", "glyph.category"),
    ("GDEF.GlyphClassDef", "glyph.category"),
    ("GDEF.LigCaretList", "layer.anchors.caret_N"),
    ("CPAL", "font.customParameters.Color Palettes"),
    ("meta", "font.customParameters.meta Table"),
    ("BASE", "font.featurePrefixes"),
    ("maxp.maxFunctionDefs", "master.customParameters.fpgm Table Assembly"),
    ("maxp.maxInstructionDefs", "master.customParameters.fpgm Table Assembly"),
    ("maxp.maxStackElements", "master.customParameters.prep Table Assembly"),
    ("maxp.maxStorage", "master.customParameters.prep Table Assembly"),
    ("maxp.maxTwilightPoints", "master.customParameters.prep Table Assembly"),
    ("maxp.maxZones", "master.customParameters.prep Table Assembly"),
    ("maxp.maxSizeOfInstructions", "layer.hints"),
];

/// The source map of one compiled font: its instance, its glyph order by source glyph name and
/// [`SOURCE_FIELDS`]. A font or master custom parameter the compiled instance sets itself is
/// named on the instance, since the instance's value is the one compiled.
fn source_map(instance: Option<String>, params: Option<&glyphcraft_model::Params>, glyphs: Vec<String>) -> SourceMap {
    let own = |name: &str| params.is_some_and(|p| p.get(name).is_some());
    let fields = SOURCE_FIELDS
        .iter()
        .map(|(k, v)| {
            let param = v.strip_prefix("font.customParameters.").or_else(|| v.strip_prefix("master.customParameters."));
            let field = match param {
                Some(name) if own(name) => format!("instance.customParameters.{name}"),
                _ => (*v).to_string(),
            };
            ((*k).to_string(), field)
        })
        .collect();
    SourceMap { instance, glyphs, fields }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "audit.checkOutlines",
            "Check Outlines…",
            ["View", "Audit"],
            None,
            "{target?: \"document\" | path | [paths] (default the open document), glyphs?: [names, indexes, first-last ranges, /CID], glyphFile?: path, skipGlyphs?: [names], fix?: bool = false, minArea?: number = 25, tolerance?: number = 0, decimal?: bool = false, overlapChecks?: bool = true, basicChecks?: bool = true, keepContourOrder?: bool = true, keepOriginal?: \"backupLayer\" | \"none\" = \"backupLayer\", all?: bool = false, quiet?: bool = false, output?: path, outputDir?: path, inPlace?: bool, noClobber?: bool, dryRun?: bool} the classic outline audit: overlapping contours, contours that run the wrong way (a hole that fills in), coincident points, flat curves, collinear lines, tiny contours and glyphs without contours. With `fix` the open document's reported layers are repaired as one undo step (every repair, not only the safe ones); each layer the repair changed then has every point rounded half to even (to integers, or to three decimals with `decimal`), segments shorter than one unit merged into the point before them and, with keepContourOrder, its contours put back in the original order with their original start points where they can be matched. A run on the open document reuses the results of glyphs unchanged since the last run; `all` examines every glyph again. `skipGlyphs` leaves glyphs out of the selection (the glyphs whose hash audit.glyphHashes gave and a UFO's hash map kept from an earlier run). `quiet` leaves out the list of results and keeps the counts. With `fix` on a TrueType or CFF font file, `output`, `outputDir` or `inPlace` is needed; the reported glyphs are repaired on the outline table (coincident points, flat curves, collinear points, overlaps, tiny contours, then the first three again; keepContourOrder keeps the old contour order; a glyph whose only problem is a contour that runs the wrong way stays as it is, listed in `remaining`) and only that table and what depends on it are rewritten; keepOriginal and decimal do not apply. noClobber refuses to replace an existing output and dryRun writes nothing; both, like the output parameters, are for font files only. When no glyph changed, `output` or `outputDir` gets a copy of the input, and inPlace writes nothing (its `fix.output` is null). Repairing a variable font file is refused → the result document of audit.run on the input (without `results` when quiet), with `examined`: [glyph names the run covered, in font order] and `skipped`: [glyph names of the selection that `skipGlyphs` left out]; with `fix` also `fix` (the audit.fix result, or for a font file {output, changed: [glyph], failed: [{glyph, reason}], dryRun}), `cleanup`: [{glyph, layer, merged}] on the open document, and `remaining`: the same checks after the repair",
            always,
            check_outlines
        )
        .files(
            const {
                &[
                    FileParam::read("target").keywords(&["document"]),
                    FileParam::read("glyphFile"),
                    FileParam::write("output"),
                    FileParam::write("outputDir"),
                ]
            },
        )
        .writes_files(),
        cmd!(
            query "audit.glyphHashes",
            "Glyph Outline Hashes",
            [],
            None,
            "{} the outline hash of every glyph of the open document, as checkoutlinesufo keeps them in a UFO's hash map: from the advance width, the type and coordinates of the points and the components (with their base glyphs' data) of the master layers, as text, or its SHA-512 digest when the text has 128 characters or more. A glyph whose components cannot be followed has none → {hashes: {glyph: text}}",
            has_doc,
            glyph_hashes
        ),
        cmd!(
            query "audit.checkInterpolation",
            "Check Interpolation",
            [],
            None,
            "{target?: \"document\" | path | [paths] (default the open document; several paths are single-master fonts or sources taken as the masters in that order, matched by glyph name, each neighbor compared, each master named by its file stem), glyphs?: [names, indexes, ranges, /CID], masters?: [ids], tolerance?: number = 0.95 (10 or more is read as a percentage), kinkiness?: number = 0.5, ignoreMissing?: bool, showAll?: bool, graphOnly?: bool} the master-compatibility audit of a multi-master source, designspace or set of master files: missing glyphs, open paths, path, node and node-type mismatches, contour order, start points, kinks and thin interpolations, each master compared with its neighbor toward the default master. Results keep the problem-type order → the result document of audit.run with masterGraph: [{master, comparedWith}] (the pairs compared); with showAll, `glyphsWithoutProblems` lists the other glyphs of the selection. With graphOnly, which takes only `target`, no check runs → {masterGraph: [{master, name, comparedWith: id | null, location: {tag: value}}]}: every master after the one it is compared with, null for one a tree starts from, and where it sits from -1 to 1 around the default master (axes at 0 left out; an axis of listed values gives its design value; no location for a list of files)",
            always,
            check_interpolation
        )
        .files(const { &[FileParam::read("target").keywords(&["document"])] }),
        cmd!(
            query "audit.interpolationReport",
            "Interpolation Report",
            [],
            None,
            "{target?: \"document\" | path | [paths] (as for audit.checkInterpolation), glyphs?: [names, indexes, ranges, /CID], masters?: [ids], tolerance?: number = 0.95, kinkiness?: number = 0.5, ignoreMissing?: bool, pdf?: path, html?: path, format?: \"pdf\" | \"html\" = \"pdf\", noClobber?: bool} runs audit.checkInterpolation with the same parameters and draws the problems it finds: one page per glyph with problems, in font order, showing the two layers its first problem compares and their halfway interpolation side by side (points, handles, contour numbers at their start points, a ring around each point a problem names), then every problem of the glyph. The report goes to `pdf` and `html` when given, written once both are made, never over the audited file; without either, the file of `format` comes back as dataBase64. A font without problems gives a report that says so → {report: the audit.checkInterpolation result, glyphs: [{glyph, masters: [layer ids], problems}], pages, files: [{format, path}], dataBase64?}",
            always,
            interpolation_report
        )
        .files(const { &[FileParam::read("target").keywords(&["document"]), FileParam::write("pdf"), FileParam::write("html")] })
        .writes_files(),
        cmd!(
            query "audit.compareFamily",
            "Check Family",
            [],
            None,
            "{fonts?: [paths], directory?: path, singleTests?: [1-34], familyTests?: [1-21], tolerance?: number = 0, noHints?: bool, expectUrl?: text, expectVendor?: text, reports?: [\"menuNames\" | \"metrics\" | \"panose\" | \"featureLanguages\"]} the family audit of compiled fonts: the single-face and family checks behind the reference tool's numbered tests (all of them, or only the numbers given: naming tests of one kind runs none of the other kind unless its list names some too; a number whose checks are not built is listed in `warnings`), on fonts grouped by name ID 1 and by name ID 16. `tolerance` sets the `tolerance` threshold of the checks that have one; `noHints` leaves out the stem-hint checks; `expectUrl` and `expectVendor` are the foundry URL and vendor ID that test 6 compares with name ID 11 and OS/2.achVendID (the reference's CF_DEFAULT_URL and CF_DEFAULT_FOUNDRY_CODE); `reports` adds the named audit.report.* tables of the same fonts → the result document of audit.run, with `reports: {name: table}` when asked",
            always,
            compare_family
        )
        .files(const { &[FileParam::read("fonts"), FileParam::read("directory")] }),
    ]
}

/// A number parameter within `min..=max`.
fn number(p: &Params, key: &str, min: f64, max: f64) -> Result<Option<f64>> {
    match p.get(key) {
        None => Ok(None),
        Some(v) => match v.as_f64() {
            Some(n) if n.is_finite() && (min..=max).contains(&n) => Ok(Some(n)),
            _ => Err(p.bad(format!("`{key}` must be a number from {min} to {max}"))),
        },
    }
}

/// Copies the keys of `keys` present in the call into `out`.
fn pass(p: &Params, out: &mut Map<String, Value>, keys: &[&str]) {
    for k in keys {
        if let Some(v) = p.get(k) {
            out.insert((*k).to_string(), v.clone());
        }
    }
}

/// Registered ids among `ids`.
fn registered<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    ids.into_iter().filter(|id| glyphcraft_audit::find(id).is_some()).collect()
}

// ── audit.checkOutlines ─────────────────────────────────────────────────────────────────────────

const BASIC_CHECKS: [&str; 3] = ["check.outlines.coincidentPoints", "check.outlines.flatCurve", "check.outlines.collinearLines"];
const OVERLAP_CHECKS: [&str; 3] = ["check.outlines.overlap", PATH_DIRECTION, "check.outlines.tinyContour"];
/// A hole that runs the wrong way fills in wherever the font shows, as an overlap would.
const PATH_DIRECTION: &str = "check.outlines.pathDirection";
const EMPTY_GLYPHS: &str = "check.outlines.noContours";
/// `maxResults` of the shortcut commands: the reference checkers list every finding.
const ALL_FINDINGS: i64 = 1_000_000;

/// The `minArea` and `tolerance` of an `audit.checkOutlines` call.
fn outline_limits(p: &Params) -> Result<(f64, f64)> {
    Ok((number(p, "minArea", 0.0, 1_000_000.0)?.unwrap_or(25.0), number(p, "tolerance", 0.0, 100.0)?.unwrap_or(0.0)))
}

/// The `audit.run` parameters that check what `audit.checkOutlines` with the parameters `v` checks.
pub fn outline_run_params(v: &Value) -> Result<Map<String, Value>> {
    let p = Params::new("audit.checkOutlines", v)?;
    let (min_area, tolerance) = outline_limits(&p)?;
    let mut checks: Vec<&str> = Vec::new();
    if p.bool_or("basicChecks", true)? {
        checks.extend(BASIC_CHECKS);
    }
    if p.bool_or("overlapChecks", true)? {
        checks.extend(OVERLAP_CHECKS);
    }
    checks.push(EMPTY_GLYPHS);
    let mut q = Map::new();
    pass(&p, &mut q, &["target", "glyphs", "glyphFile", "skipGlyphs"]);
    q.insert("profile".into(), json!("strict"));
    q.insert("checks".into(), json!(checks));
    q.insert(
        "config".into(),
        json!({
            "check.outlines.flatCurve": {"tolerance": tolerance},
            "check.outlines.collinearLines": {"tolerance": tolerance, "maxAngle": 0.0},
            "check.outlines.tinyContour": {"minArea": min_area},
        }),
    );
    q.insert("maxResults".into(), json!(ALL_FINDINGS));
    if p.bool_or("all", false)? {
        q.insert("all".into(), json!(true));
    }
    Ok(q)
}

fn check_outlines(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.checkOutlines", v)?;
    let fix = p.bool_or("fix", false)?;
    let basic = p.bool_or("basicChecks", true)?;
    let overlap = p.bool_or("overlapChecks", true)?;
    let decimal = p.bool_or("decimal", false)?;
    let keep_order = p.bool_or("keepContourOrder", true)?;
    let quiet = p.bool_or("quiet", false)?;
    let (min_area, tolerance) = outline_limits(&p)?;
    let keep = p.opt_str("keepOriginal")?.unwrap_or("backupLayer");
    if !matches!(keep, "backupLayer" | "none") {
        return Err(p.bad("`keepOriginal` must be \"backupLayer\" or \"none\""));
    }
    let on_document =
        matches!(p.get("target"), None | Some(Value::String(_))) && p.get("target").and_then(Value::as_str).is_none_or(|t| t == "document");
    let font_file = p.get("target").and_then(Value::as_str).filter(|t| *t != "document" && super::audit::is_compiled_font(Path::new(t)));
    if fix && !on_document && font_file.is_none() {
        return Err(EngineError::Unsupported("fixing a source by path; open it, fix the open document and save it".into()));
    }
    // Where a repaired font file goes is settled before the checks run.
    let request = OutputRequest::from_params(&p)?;
    if fix && font_file.is_some() && !(request.in_place || request.output.is_some() || request.output_dir.is_some()) {
        return Err(p.bad("fixing a font file needs `output`, `outputDir` or `inPlace`"));
    }
    let (examined, skipped) = examined_glyphs(s, &p)?;
    let mut q = outline_run_params(v)?;
    let (checks, config) = (q.get("checks").cloned(), q.get("config").cloned());
    let mut report = s.execute("audit.run", &Value::Object(q.clone()))?;
    if fix && let Some(path) = font_file {
        let options = OutlineOptions {
            action: OutlineAction::Clean { overlaps: overlap, basic, keep_order },
            // The outline table's repairs turn no contour, and a union would close such a hole for good.
            glyphs: glyphs_with(&report, |check| check != PATH_DIRECTION),
            ignore_errors: true,
            min_area,
            tolerance: Some(tolerance),
            ..OutlineOptions::new(OutlineAction::RemoveOverlaps)
        };
        let (fixed, written) = repair_file(&p, Path::new(path), &request, &options)?;
        let remaining = match written {
            Some(output) => {
                q.insert("target".into(), json!(output));
                s.execute("audit.run", &Value::Object(q))?
            }
            None => report.clone(),
        };
        if let Some(o) = report.as_object_mut() {
            o.insert("fix".into(), fixed);
            o.insert("remaining".into(), remaining);
        }
    } else if fix {
        let mut f = Map::new();
        f.insert("profile".into(), json!("strict"));
        f.insert("checks".into(), json!(checks));
        f.insert("config".into(), json!(config));
        f.insert("safeOnly".into(), json!(false));
        f.insert("keepOriginal".into(), json!(keep));
        if p.get("glyphs").is_some() || p.get("glyphFile").is_some() || p.get("skipGlyphs").is_some() {
            let names = glyphs_of(&report);
            f.insert("glyphs".into(), json!(names));
        }
        let (fixed, cleanup) = s.one_step("Check Outlines", |s| {
            let before = s.doc()?.font.clone();
            let fixed = s.execute("audit.fix", &Value::Object(f))?;
            let cleanup = clean_up_fixed(s, &before, &fixed, decimal, keep_order)?;
            Ok((fixed, cleanup))
        })?;
        let remaining = s.execute("audit.run", &Value::Object(q))?;
        if let Some(o) = report.as_object_mut() {
            o.insert("fix".into(), fixed);
            o.insert("cleanup".into(), Value::Array(cleanup));
            o.insert("remaining".into(), remaining);
        }
    }
    // Quiet: the counts without a line per glyph, as the reference prints only its summary.
    if quiet && let Some(o) = report.as_object_mut() {
        o.remove("results");
        if let Some(Value::Object(remaining)) = o.get_mut("remaining") {
            remaining.remove("results");
        }
    }
    if let Some(o) = report.as_object_mut() {
        o.insert("examined".into(), json!(examined));
        o.insert("skipped".into(), json!(skipped));
    }
    Ok(report)
}

/// The glyphs an `audit.run` with this target and selection covers, in font order (those of
/// several fonts by name, in the order of the fonts), and the glyphs of the selection that
/// `skipGlyphs` leaves out. The selection is `glyphs` and `glyphFile`, read as `audit.run` reads
/// it: against the target's first font.
fn examined_glyphs(s: &Session, p: &Params) -> Result<(Vec<String>, Vec<String>)> {
    let fonts = super::audit::target_models(s, p)?;
    let mut ignored = Vec::new();
    let chosen = match fonts.first() {
        Some(first) => super::audit::selection_param(p, first, &mut ignored)?,
        None => None,
    };
    let skip: HashSet<&str> = p.opt_strings("skipGlyphs")?.unwrap_or_default().into_iter().collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let names = fonts.iter().flat_map(|f| f.glyphs.as_arcs()).map(|g| g.name.as_str());
    let selected = names.filter(|n| chosen.as_ref().is_none_or(|c| c.contains(*n)) && seen.insert(*n)).map(str::to_string);
    Ok(selected.partition(|n| !skip.contains(n.as_str())))
}

fn glyph_hashes(s: &mut Session, v: &Value) -> Result<Value> {
    let _ = Params::new("audit.glyphHashes", v)?;
    let font = s.font()?;
    let mut left = glyph_hash::MAX_FONT_TEXT;
    let hashes: Map<String, Value> =
        font.glyphs.as_arcs().iter().filter_map(|g| glyph_hash::glyph_hash(font, g, &mut left).map(|h| (g.name.clone(), Value::String(h)))).collect();
    Ok(json!({ "hashes": hashes }))
}

/// Repairs the glyphs `options` names in the font file at `input`. Returns what was done and, when a
/// repaired file was written, its path. An `output` or `outputDir` gets a copy of the input when no
/// glyph changed, as checkoutlinesufo copies its input to -o first: whoever reads it next finds a font.
fn repair_file(p: &Params, input: &Path, request: &OutputRequest, options: &OutlineOptions) -> Result<(Value, Option<PathBuf>)> {
    let dry_process = glyphcraft_format::output::dry_run();
    let dry = p.bool_or("dryRun", false)?;
    let read = file_io::read_input(input)?;
    if !matches!(read.kind, InputKind::TrueType | InputKind::Cff) {
        return Err(EngineError::Unsupported(format!("repairing the outlines of a {} file: convert it to a TTF or OTF first", read.kind.name())));
    }
    let output = file_io::output_path(input, request, "", None)?;
    let named = request.output.is_some() || request.output_dir.is_some();
    // An empty glyph list would select every glyph; nothing reported means nothing to repair.
    if options.glyphs.is_empty() {
        if named && !dry {
            file_io::write_output(&output, &read.bytes, request)?;
        }
        return Ok((json!({"output": named.then_some(&output), "changed": [], "failed": [], "dryRun": dry || dry_process}), None));
    }
    let font = crate::cmd::file_io::input_font(&read.bytes, 0)?;
    // A new charstring or outline would drop the glyph's variation data.
    if font.get(*b"fvar").is_some() {
        return Err(EngineError::Unsupported("repairing the outlines of a variable font: instantiate it first".into()));
    }
    // The report names glyphs as the checks do, the repair as the outline commands do.
    let names = super::audit_fix_binary::outline_names(&font)?;
    let commands: HashMap<&str, &str> = names.iter().map(|(check, command)| (check.as_str(), command.as_str())).collect();
    let checks: HashMap<&str, &str> = names.iter().map(|(check, command)| (command.as_str(), check.as_str())).collect();
    let renamed = |map: &HashMap<&str, &str>, name: &String| map.get(name.as_str()).map_or_else(|| name.clone(), |n| (*n).to_string());
    let options = OutlineOptions { glyphs: options.glyphs.iter().map(|g| renamed(&commands, g)).collect(), ..options.clone() };
    let repaired = glyphcraft_tables::outlines::repair_report(&font, &options)?;
    let failed: Vec<Value> = repaired.failed.iter().map(|f| json!({"glyph": renamed(&checks, &f.glyph), "reason": f.reason})).collect();
    let changed: Vec<String> = repaired.result.changed.iter().map(|g| renamed(&checks, g)).collect();
    let repair = !changed.is_empty();
    if repair && !dry {
        let bytes = glyphcraft_tables::write(&repaired.result.font, &glyphcraft_tables::WriteOptions::default())?;
        file_io::write_output(&output, &bytes, request)?;
    } else if named && !dry {
        file_io::write_output(&output, &read.bytes, request)?;
    }
    let result = json!({"output": (repair || named).then_some(&output), "changed": changed, "failed": failed, "dryRun": dry || dry_process});
    Ok((result, (repair && !dry && !dry_process).then_some(output)))
}

/// The reference's clean-up of each glyph its fix changed, on every layer audit.fix changed
/// (`fixed` is its result; `before` the font before it): see [`outline_cleanup`].
fn clean_up_fixed(s: &mut Session, before: &Font, fixed: &Value, decimal: bool, keep_order: bool) -> Result<Vec<Value>> {
    let mut layers: Vec<(&str, &str)> = Vec::new();
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    for a in fixed.get("applied").and_then(Value::as_array).into_iter().flatten() {
        if let (Some(g), Some(l)) = (a.get("glyph").and_then(Value::as_str), a.get("layer").and_then(Value::as_str))
            && seen.insert((g, l))
        {
            layers.push((g, l));
        }
    }
    s.edit("Check Outlines", |font| {
        let mut out = Vec::with_capacity(layers.len());
        for &(g, l) in &layers {
            let original = before.glyph(g).and_then(|x| x.layers.iter().find(|x| x.id == l));
            let Ok(mut glyph) = font.glyph_mut(g) else { continue };
            let Some(layer) = glyph.layers.iter_mut().find(|x| x.id == l) else { continue };
            let merged = outline_cleanup::clean_up(layer, original, decimal, keep_order);
            out.push(json!({"glyph": g, "layer": l, "merged": merged}));
        }
        Ok(out)
    })
}

/// The glyphs a result document's results name.
fn glyphs_of(report: &Value) -> Vec<String> {
    glyphs_with(report, |_| true)
}

/// The glyphs named by the results whose check `of` takes.
fn glyphs_with(report: &Value, of: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for r in report.get("results").and_then(Value::as_array).into_iter().flatten() {
        if let Some(g) = r.pointer("/location/glyph").and_then(Value::as_str)
            && !g.is_empty()
            && r.get("check").and_then(Value::as_str).is_some_and(&of)
            && seen.insert(g)
        {
            out.push(g.to_string());
        }
    }
    out
}

// ── audit.checkInterpolation ────────────────────────────────────────────────────────────────────

/// The reference's problem types, in its order, with the check of each.
const INTERPOLATION_ORDER: [&str; 9] = [
    "check.variations.glyphMissingInMaster",
    "check.variations.openPathInMaster",
    "check.variations.pathCount",
    "check.variations.nodeCount",
    "check.variations.nodeTypeMismatch",
    "check.variations.contourOrder",
    "check.variations.wrongStartPoint",
    "check.variations.kink",
    "check.variations.underweight",
];

fn check_interpolation(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.checkInterpolation", v)?;
    if matches!(p.get("target"), Some(Value::Array(_))) {
        return on_master_files(s, &p, v, check_interpolation);
    }
    if p.bool_or("graphOnly", false)? {
        return master_graph(s, &p);
    }
    let tolerance = number(&p, "tolerance", 0.0, 100.0)?.map(|t| if t >= 10.0 { t / 100.0 } else { t }).filter(|t| *t <= 1.0);
    if p.get("tolerance").is_some() && tolerance.is_none() {
        return Err(p.bad("`tolerance` must be from 0 to 1, or a percentage from 10 to 100"));
    }
    let kinkiness = number(&p, "kinkiness", 0.01, 10.0)?;
    let ignore_missing = p.bool_or("ignoreMissing", false)?;
    let show_all = p.bool_or("showAll", false)?;
    let checks = registered(INTERPOLATION_ORDER);
    let mut config = Map::new();
    for id in &checks {
        let Some(spec) = glyphcraft_audit::find(id) else { continue };
        let mut values = Map::new();
        if let (Some(t), Some(_)) = (tolerance, spec.threshold("tolerance")) {
            values.insert("tolerance".into(), json!(t));
        }
        if let (Some(k), Some(_)) = (kinkiness, spec.threshold("kinkiness")) {
            values.insert("kinkiness".into(), json!(k));
        }
        if ignore_missing && spec.threshold("ignoreMissing").is_some() {
            values.insert("ignoreMissing".into(), json!(1));
        }
        if !values.is_empty() {
            config.insert((*id).to_string(), Value::Object(values));
        }
    }
    let mut q = Map::new();
    pass(&p, &mut q, &["target", "glyphs", "masters"]);
    q.insert("profile".into(), json!("strict"));
    q.insert("checks".into(), json!(checks));
    q.insert("config".into(), Value::Object(config));
    q.insert("maxResults".into(), json!(ALL_FINDINGS));
    q.insert("includePassed".into(), json!(show_all));
    // Called directly, not as a command of its own, so that its progress is this command's.
    let mut report = super::audit::run(s, &Value::Object(q))?;
    if let Some(Value::Array(results)) = report.get_mut("results") {
        let rank = |r: &Value| {
            let check = r.get("check").and_then(Value::as_str).unwrap_or("");
            INTERPOLATION_ORDER.iter().position(|c| *c == check).unwrap_or(INTERPOLATION_ORDER.len())
        };
        results.sort_by_key(rank);
    }
    // A target that is no single font (a folder of fonts) has no pairs.
    let graph: Vec<Value> = report_font(s, &p)
        .map(|font| glyphcraft_audit::compared_masters(&font))
        .unwrap_or_default()
        .into_iter()
        .map(|(master, neighbour)| json!({"master": master, "comparedWith": neighbour}))
        .collect();
    if let Some(o) = report.as_object_mut() {
        o.insert("masterGraph".into(), json!(graph));
    }
    if show_all {
        let mut selection = Map::new();
        pass(&p, &mut selection, &["target", "glyphs"]);
        let selection = Value::Object(selection);
        let (names, _) = examined_glyphs(s, &Params::new("audit.checkInterpolation", &selection)?)?;
        let with: HashSet<String> = glyphs_of(&report).into_iter().collect();
        let without: Vec<String> = names.into_iter().filter(|n| !with.contains(n)).collect();
        if let Some(o) = report.as_object_mut() {
            o.insert("glyphsWithoutProblems".into(), json!(without));
        }
    }
    Ok(report)
}

/// `graphOnly`: the tree of masters the checks compare, without running one.
fn master_graph(s: &Session, p: &Params) -> Result<Value> {
    for key in ["glyphs", "masters", "tolerance", "kinkiness", "ignoreMissing", "showAll"] {
        if p.get(key).is_some() {
            return Err(p.bad(format!("`{key}` does not apply with `graphOnly`, which runs no check")));
        }
    }
    let font = report_font(s, p)?;
    let graph = glyphcraft_audit::master_graph(&font).ok_or_else(|| {
        p.bad(format!("the font has {} masters; the checks compare at most {}", font.masters.len(), glyphcraft_audit::MAX_COMPAT_MASTERS))
    })?;
    let graph: Vec<Value> = graph
        .into_iter()
        .map(|m| {
            let location: Map<String, Value> = m.location.into_iter().map(|(tag, v)| (tag, json!(v))).collect();
            json!({"master": m.id, "name": m.name, "comparedWith": m.compared_with, "location": location})
        })
        .collect();
    Ok(json!({"masterGraph": graph}))
}

/// Calls `run`, the function of the command `p` belongs to, with the parameters `v` on the master
/// files `target` lists: one path is that file, several are joined into a document of a session of
/// their own.
fn on_master_files(s: &mut Session, p: &Params, v: &Value, run: fn(&mut Session, &Value) -> Result<Value>) -> Result<Value> {
    let paths = p.strings("target")?;
    let mut params = v.as_object().cloned().unwrap_or_default();
    if let [one] = paths.as_slice() {
        params.insert("target".into(), json!(one));
        return run(s, &Value::Object(params));
    }
    master_set::check_count(p, paths.len())?;
    let fonts = paths.iter().map(|path| Ok(((*path).to_string(), master_set::open(path)?))).collect::<Result<Vec<_>>>()?;
    // The joined document has no path, so its report cannot say which files must stay.
    let places: HashSet<PathBuf> = paths.iter().map(|path| file_io::resolved(Path::new(path))).collect();
    for key in ["pdf", "html"] {
        if let Some(path) = p.get(key).and_then(Value::as_str).filter(|x| !x.is_empty())
            && places.contains(&file_io::resolved(Path::new(path)))
        {
            return Err(p.bad(format!("the report {path} would replace a master file it reports on: give another path")));
        }
    }
    let set = master_set::join(p, &fonts)?;
    let mut own = s.without_documents();
    own.push_document(set.font, None);
    params.remove("target");
    let mut result = run(&mut own, &Value::Object(params))?;
    // The files have no design locations, only their order.
    if p.bool_or("graphOnly", false)? {
        for master in result.get_mut("masterGraph").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(master) = master.as_object_mut() {
                master.remove("location");
            }
        }
    }
    // `audit.export` refuses to write the report over these.
    for at in ["/target", "/report/target"] {
        if let Some(target) = result.pointer_mut(at).and_then(Value::as_object_mut) {
            target.insert("masters".into(), json!(paths));
        }
    }
    Ok(result)
}

// ── audit.interpolationReport ───────────────────────────────────────────────────────────────────

/// The parameters audit.interpolationReport hands on to audit.checkInterpolation.
const CHECK_KEYS: [&str; 6] = ["target", "glyphs", "masters", "tolerance", "kinkiness", "ignoreMissing"];

fn interpolation_report(s: &mut Session, v: &Value) -> Result<Value> {
    use base64::Engine as _;
    let p = Params::new("audit.interpolationReport", v)?;
    if matches!(p.get("target"), Some(Value::Array(_))) {
        return on_master_files(s, &p, v, interpolation_report);
    }
    let pdf = p.opt_str("pdf")?.filter(|x| !x.is_empty()).map(std::path::PathBuf::from);
    let html = p.opt_str("html")?.filter(|x| !x.is_empty()).map(std::path::PathBuf::from);
    let format = match p.opt_str("format")?.unwrap_or("pdf") {
        "pdf" => glyphcraft_proof::ProofFormat::Pdf,
        "html" => glyphcraft_proof::ProofFormat::Html,
        other => return Err(p.bad(format!("`format` must be pdf or html, not {other}"))),
    };
    let req = super::file_io::OutputRequest { no_clobber: p.bool_or("noClobber", false)?, ..Default::default() };
    let mut q = Map::new();
    pass(&p, &mut q, &CHECK_KEYS);
    let report = check_interpolation(s, &Value::Object(q))?;
    let font = report_font(s, &p)?;
    let (pages, listed) = report_pages(&font, &report);
    let family = if font.family_name.is_empty() { "Untitled".to_string() } else { font.family_name.clone() };
    let doc = glyphcraft_proof::InterpolationReport { title: format!("Interpolation report: {family}"), glyphs: pages };
    let make = |f| glyphcraft_proof::write_interpolation_report(&doc, f);
    let mut out = Map::new();
    out.insert("glyphs".into(), Value::Array(listed));
    let mut files = Vec::new();
    if pdf.is_none() && html.is_none() {
        let made = make(format)?;
        out.insert("pages".into(), json!(made.pages));
        let bytes = made.files.into_iter().next().unwrap_or_default();
        out.insert("dataBase64".into(), json!(base64::engine::general_purpose::STANDARD.encode(bytes)));
    } else {
        let mut made = Vec::new();
        for (path, f, name) in [(&pdf, glyphcraft_proof::ProofFormat::Pdf, "pdf"), (&html, glyphcraft_proof::ProofFormat::Html, "html")] {
            if let Some(path) = path {
                let proof = make(f)?;
                out.insert("pages".into(), json!(proof.pages));
                made.push((path.clone(), name, proof.files.into_iter().next().unwrap_or_default()));
            }
        }
        // Both files are made before either is written, so a refusal leaves nothing behind.
        if let [(a, ..), (b, ..)] = made.as_slice()
            && super::file_io::output_key(a, false) == super::file_io::output_key(b, false)
        {
            return Err(p.bad("`pdf` and `html` name the same file"));
        }
        for (path, _, _) in &made {
            super::audit_reports::refuse_audited(&report, path)?;
            super::file_io::check_output(path, &req)?;
        }
        super::file_io::write_together(|| made.iter().try_for_each(|(path, _, bytes)| super::file_io::write_output(path, bytes, &req)))?;
        files.extend(made.iter().map(|(path, name, _)| json!({"format": name, "path": path})));
    }
    out.insert("files".into(), Value::Array(files));
    out.insert("report".into(), report);
    Ok(Value::Object(out))
}

/// The font the check ran on: the open document, or the file `target` names.
fn report_font(s: &Session, p: &Params) -> Result<Font> {
    match p.get("target").and_then(Value::as_str) {
        None | Some("document") => Ok(s.font()?.clone()),
        Some(path) => target_font(path),
    }
}

fn target_font(path: &str) -> Result<Font> {
    let path = std::path::Path::new(path);
    let (mut font, _) = crate::io::open(path, None)?;
    // The findings on a compiled font number its nodes in the order of the font's points.
    if super::audit::is_compiled_font(path) {
        crate::io::turn_truetype_contours(&mut font);
    }
    Ok(font)
}

/// The layer a finding names: by layer id, else the master layer of a master id.
fn report_layer<'g>(glyph: &'g Glyph, id: &str) -> Option<&'g Layer> {
    glyph.layers.iter().find(|l| l.id == id).or_else(|| glyph.layer(id))
}

fn layer_caption(font: &Font, glyph: &Glyph, id: &str) -> String {
    match report_layer(glyph, id) {
        Some(l) if l.is_master_layer() => font.master(&l.master).map(|m| m.name.clone()).unwrap_or_else(|_| l.id.clone()),
        Some(l) => l.info.name.clone().unwrap_or_else(|| l.id.clone()),
        None => font.master(id).map(|m| m.name.clone()).unwrap_or_else(|_| id.to_string()),
    }
}

/// A layer's outline with its components resolved, as report segments.
fn report_outline(font: &Font, layer: &Layer) -> Option<Vec<glyphcraft_proof::Segment>> {
    let bez = glyphcraft_render::layer_outline(font, layer).ok()?;
    Some(segments_of(bez.elements()))
}

fn segments_of(els: &[glyphcraft_geom::PathEl]) -> Vec<glyphcraft_proof::Segment> {
    use glyphcraft_geom::PathEl;
    use glyphcraft_proof::Segment;
    let pt = |p: glyphcraft_geom::Point| [p.x, p.y];
    els.iter()
        .map(|e| match *e {
            PathEl::MoveTo(p) => Segment::Move(pt(p)),
            PathEl::LineTo(p) => Segment::Line(pt(p)),
            PathEl::QuadTo(c, p) => Segment::Quad(pt(c), pt(p)),
            PathEl::CurveTo(a, b, p) => Segment::Cubic(pt(a), pt(b), pt(p)),
            PathEl::ClosePath => Segment::Close,
        })
        .collect()
}

/// The outline `t` of the way from `a` to `b`, point by point; `None` when the two do not have
/// the same elements in the same order.
fn lerp_outline(a: &[glyphcraft_proof::Segment], b: &[glyphcraft_proof::Segment], t: f64) -> Option<Vec<glyphcraft_proof::Segment>> {
    use glyphcraft_proof::Segment;
    if a.len() != b.len() {
        return None;
    }
    let l = |p: [f64; 2], q: [f64; 2]| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
    a.iter()
        .zip(b)
        .map(|pair| match pair {
            (Segment::Move(p), Segment::Move(q)) => Some(Segment::Move(l(*p, *q))),
            (Segment::Line(p), Segment::Line(q)) => Some(Segment::Line(l(*p, *q))),
            (Segment::Quad(c, p), Segment::Quad(d, q)) => Some(Segment::Quad(l(*c, *d), l(*p, *q))),
            (Segment::Cubic(c1, c2, p), Segment::Cubic(d1, d2, q)) => Some(Segment::Cubic(l(*c1, *d1), l(*c2, *d2), l(*p, *q))),
            (Segment::Close, Segment::Close) => Some(Segment::Close),
            _ => None,
        })
        .collect()
}

/// The positions, in font units, of the path nodes, as the outline has them, and spots a finding names on `layer`.
fn finding_points(layer: &Layer, location: &Value) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    for pair in location.get("points").and_then(Value::as_array).into_iter().flatten() {
        let index = |k: usize| pair.get(k).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
        let (Some(shape), Some(node)) = (index(0), index(1)) else { continue };
        if let Some(glyphcraft_model::Shape::Path(path)) = layer.shapes.get(shape)
            && let Some(n) = path.resolved().nodes.get(node)
        {
            out.push([n.x, n.y]);
        }
    }
    if let Some([x, y]) = location.get("point").and_then(Value::as_array).and_then(|a| Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])) {
        out.push([x, y]);
    }
    out
}

/// A finding's `location`, or null.
fn location(r: &Value) -> &Value {
    static NULL: Value = Value::Null;
    r.get("location").unwrap_or(&NULL)
}

/// One report page per glyph with findings, in font order, and the list the command returns.
fn report_pages(font: &Font, report: &Value) -> (Vec<glyphcraft_proof::ReportGlyph>, Vec<Value>) {
    use glyphcraft_proof::{ReportDrawing, ReportGlyph};
    let results: &[Value] = report.get("results").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    let mut by_glyph: std::collections::HashMap<&str, Vec<&Value>> = std::collections::HashMap::new();
    for r in results {
        if let Some(g) = location(r).get("glyph").and_then(Value::as_str) {
            by_glyph.entry(g).or_default().push(r);
        }
    }
    let mut pages = Vec::new();
    let mut listed = Vec::new();
    for glyph in font.glyphs.as_arcs().iter() {
        let Some(found) = by_glyph.get(glyph.name.as_str()) else { continue };
        let Some(first) = found.first() else { continue };
        let masters: Vec<String> =
            location(first).get("masters").and_then(Value::as_array).into_iter().flatten().filter_map(|m| m.as_str().map(str::to_string)).collect();
        let problems: Vec<String> = found.iter().filter_map(|r| r.get("message").and_then(Value::as_str).map(str::to_string)).collect();
        let mut drawings = Vec::new();
        let mut outlines = Vec::new();
        for id in masters.iter().take(2) {
            let layer = report_layer(glyph, id);
            let segments = layer.and_then(|l| report_outline(font, l));
            let mut highlights = Vec::new();
            if let Some(l) = layer {
                for r in found {
                    let loc = location(r);
                    if loc.get("layer").and_then(Value::as_str) == Some(l.id.as_str()) {
                        highlights.extend(finding_points(l, loc));
                    }
                }
            }
            let note = match (layer, &segments) {
                (None, _) => Some("The glyph has no layer for this master.".to_string()),
                (Some(_), None) => Some("The outline could not be drawn.".to_string()),
                (Some(_), Some(s)) if s.is_empty() => Some("The layer is empty.".to_string()),
                _ => None,
            };
            outlines.push(segments.clone());
            drawings.push(ReportDrawing { caption: layer_caption(font, glyph, id), segments: segments.unwrap_or_default(), note, highlights });
        }
        if drawings.is_empty() {
            drawings.push(ReportDrawing {
                caption: glyph.name.clone(),
                note: Some("The problem names no layers.".into()),
                ..ReportDrawing::default()
            });
        }
        if let [Some(a), Some(b)] = outlines.as_slice() {
            let halfway = lerp_outline(a, b, 0.5);
            let note = halfway.is_none().then(|| "These layers do not interpolate: their outlines do not match.".to_string());
            drawings.push(ReportDrawing { caption: "Halfway".into(), segments: halfway.unwrap_or_default(), note, highlights: Vec::new() });
        }
        let checks: Vec<&str> = found.iter().filter_map(|r| r.get("check").and_then(Value::as_str)).collect();
        listed.push(json!({"glyph": glyph.name, "masters": masters, "problems": checks}));
        pages.push(ReportGlyph { name: glyph.name.clone(), drawings, problems });
    }
    (pages, listed)
}

// ── audit.compareFamily ─────────────────────────────────────────────────────────────────────────

/// The reference's single-face tests and the checks behind each (`21-qa.md` § 6). Test 29 is
/// empty in the reference.
const SINGLE_TESTS: [(u8, &[&str]); 34] = [
    (1, &["check.names.menuNameLimits"]),
    (2, &["check.names.menuNameLimits"]),
    (3, &["check.names.fullNameStartsWithFamily"]),
    (4, &["check.names.versionString"]),
    (5, &["check.names.postScriptNameConsistency"]),
    (6, &["check.names.legalAndCredits"]),
    (7, &["check.tables.cffDeprecatedOperators"]),
    (8, &["check.names.subfamilyMatchesStyleBits"]),
    (9, &["check.tables.weightClassRange"]),
    (10, &["check.tables.weightClassRange", "check.hinting.forceBold"]),
    (11, &["check.tables.baseTable", "check.layout.validScriptTags"]),
    (12, &["check.metrics.italicAngle", "check.metrics.italicBitVsAngle"]),
    (13, &["check.metrics.monospaceFlags"]),
    (14, &["check.tables.fsSelection"]),
    (15, &["check.metrics.fontBBox"]),
    (
        16,
        &[
            "check.metrics.unitsPerEm",
            "check.metrics.typoMetricsVsEm",
            "check.metrics.hheaMatchesTypo",
            "check.metrics.winAscentDescent",
            "check.metrics.useTypoMetrics",
            "check.family.unitsPerEm",
        ],
    ),
    (17, &["check.metrics.tabularWidths"]),
    (18, &["check.tables.cffCharstringSize", "check.hinting.missingStemHints", "check.hinting.stemHintSanity"]),
    (19, &["check.glyphset.unicodeCmapMissing", "check.glyphset.doubleEncodedGlyphs"]),
    (20, &["check.names.whitespace"]),
    (21, &["check.names.whitespace"]),
    (22, &["check.metrics.ligatureWidths"]),
    (23, &["check.metrics.accentedWidths"]),
    (24, &["check.layout.sizeFeature"]),
    (25, &["check.tables.cffUniqueIds"]),
    (
        26,
        &[
            "check.glyphset.notdef",
            "check.glyphset.truetypeLeadingGlyphs",
            "check.glyphset.glyphNameBufferSize",
            "check.glyphset.productionNames",
            "check.metrics.tabularWidths",
            "check.metrics.fixedFractionWidths",
        ],
    ),
    (27, &["check.metrics.strikeoutAndScripts"]),
    (28, &["check.tables.codePageRanges"]),
    (29, &[]),
    (30, &["check.hinting.blueValuesCount"]),
    (31, &["check.hinting.blueValuesCount"]),
    (32, &["check.hinting.blueValuesOrder"]),
    (33, &["check.hinting.blueZoneSeparation", "check.hinting.zonesOverlapInSource"]),
    (34, &["check.hinting.blueZoneHeight"]),
];

/// The reference's family tests and the checks behind each.
const FAMILY_TESTS: [(u8, &[&str]); 21] = [
    (1, &["check.family.maxFourFontsPerFamilyName"]),
    (2, &["check.family.nameRecordSets"]),
    (3, &["check.family.consistentFamilyName"]),
    (4, &["check.family.sizeFeatureGroups"]),
    (5, &["check.family.uniqueStyleLinking"]),
    (6, &["check.family.styleLinkedGroupShape", "check.family.boldLinkWeights"]),
    (7, &["check.family.copyrightAndTrademark"]),
    (8, &["check.family.boldLinkWeights"]),
    (9, &["check.family.widthClass"]),
    (10, &["check.metrics.monospaceFlags", "check.family.panoseFamilyType"]),
    (11, &["check.family.macWindowsMenuNames"]),
    (
        12,
        &["check.layout.validScriptTags", "check.layout.validLanguageTags", "check.layout.defaultLanguageSystems", "check.family.layoutConsistency"],
    ),
    (13, &["check.family.wwsBit"]),
    (14, &["check.tables.fsType", "check.family.embeddingPermissions"]),
    (15, &["check.family.underlineConsistency"]),
    (16, &["check.family.glyphWidthRatio"]),
    (17, &["check.tables.os2Version"]),
    (18, &["check.hinting.blueValuesCount", "check.hinting.blueZonesOutsideBBox", "check.family.blueValueArraySizes"]),
    (19, &["check.family.familyBlues"]),
    (20, &["check.family.blueScaleAndShift"]),
    (21, &["check.family.blueScaleAndShift"]),
];

/// The stem-hint checks `noHints` leaves out.
const HINT_CHECKS: [&str; 2] = ["check.hinting.missingStemHints", "check.hinting.stemHintSanity"];

/// The tests of `table` that `key` numbers, each within the table. Without `key`: all of them,
/// or none when the list `other` names tests of the other kind.
fn tests<'t>(p: &Params, key: &str, other: &str, table: &'t [(u8, &'t [&'t str])]) -> Result<Vec<&'t (u8, &'t [&'t str])>> {
    let Some(list) = p.opt_array(key)? else {
        let other_named = p.opt_array(other)?.is_some_and(|l| !l.is_empty());
        return Ok(if other_named { Vec::new() } else { table.iter().collect() });
    };
    let max = table.len();
    let mut out = Vec::new();
    for v in list {
        let n = v.as_u64().filter(|n| (1..=max as u64).contains(n)).ok_or_else(|| p.bad(format!("`{key}` holds test numbers from 1 to {max}")))?;
        if let Some(entry) = table.iter().find(|(t, _)| u64::from(*t) == n)
            && !out.contains(&entry)
        {
            out.push(entry);
        }
    }
    Ok(out)
}

/// The reports `audit.compareFamily` can add (the reference's -rm, -rn, -rp and -rf), with the
/// command that makes each.
const REPORTS: [(&str, &str); 4] = [
    ("menuNames", "audit.report.menuNames"),
    ("metrics", "audit.report.metrics"),
    ("panose", "audit.report.panose"),
    ("featureLanguages", "audit.report.featureLanguages"),
];

fn compare_family(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("audit.compareFamily", v)?;
    let mut target: Vec<Value> = Vec::new();
    if let Some(fonts) = p.opt_strings("fonts")? {
        target.extend(fonts.into_iter().map(|f| json!(f)));
    }
    if let Some(dir) = p.opt_str("directory")? {
        target.push(json!(dir));
    }
    if target.is_empty() {
        return Err(p.bad("give `fonts` or `directory`"));
    }
    let tolerance = number(&p, "tolerance", 0.0, 10_000.0)?;
    let no_hints = p.bool_or("noHints", false)?;
    let mut wanted: Vec<&str> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for (kind, (n, ids)) in tests(&p, "singleTests", "familyTests", &SINGLE_TESTS)?
        .into_iter()
        .map(|t| ("single-face", t))
        .chain(tests(&p, "familyTests", "singleTests", &FAMILY_TESTS)?.into_iter().map(|t| ("family", t)))
    {
        let built = registered(ids.iter().copied());
        if built.is_empty() && !ids.is_empty() {
            missing.push(format!("{kind} test {n}"));
        }
        for id in built {
            if !(no_hints && HINT_CHECKS.contains(&id)) && !wanted.contains(&id) {
                wanted.push(id);
            }
        }
    }
    if wanted.is_empty() {
        return Err(p.bad("none of the tests asked for has a check built yet"));
    }
    let mut config = Map::new();
    if let Some(t) = tolerance {
        for id in &wanted {
            if let Some(th) = glyphcraft_audit::find(id).and_then(|c| c.threshold("tolerance")) {
                config.insert((*id).to_string(), json!({"tolerance": t.clamp(th.min, th.max)}));
            }
        }
    }
    let reports = match p.opt_strings("reports")? {
        None => Vec::new(),
        Some(list) => {
            if let Some(bad) = list.iter().find(|r| !REPORTS.iter().any(|(name, _)| *name == **r)) {
                let names: Vec<&str> = REPORTS.iter().map(|(n, _)| *n).collect();
                return Err(p.bad(format!("`reports`: `{bad}` is not one of {}", names.join(", "))));
            }
            list
        }
    };
    let mut values = Map::new();
    for (key, name) in [("expectUrl", "defaultUrl"), ("expectVendor", "vendorId")] {
        if let Some(v) = p.opt_str(key)? {
            values.insert(name.into(), json!(v));
        }
    }
    let q = json!({"target": target, "profile": "strict", "checks": wanted, "config": config, "values": values, "maxResults": ALL_FINDINGS});
    let mut report = s.execute("audit.run", &q)?;
    // The reference's -rm, -rn, -rp and -rf print their tables beside the test results.
    let mut tables = Map::new();
    for (name, command) in REPORTS.iter().filter(|(n, _)| reports.contains(n)) {
        let mut r = Map::new();
        pass(&p, &mut r, &["fonts", "directory"]);
        tables.insert((*name).to_string(), s.execute(command, &Value::Object(r))?);
    }
    if !tables.is_empty()
        && let Some(o) = report.as_object_mut()
    {
        o.insert("reports".into(), Value::Object(tables));
    }
    if !missing.is_empty()
        && let Some(o) = report.as_object_mut()
    {
        let note = format!("no check is built yet for {}", missing.join(", "));
        match o.get_mut("warnings") {
            Some(Value::Array(w)) => w.push(json!(note)),
            _ => {
                o.insert("warnings".into(), json!([note]));
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shaping service shapes text with a compiled font, applies the features asked for and
    /// refuses a bad tag with the reason, so the checks that shape skip instead of failing.
    #[test]
    fn the_shaping_service_shapes_with_the_features_asked_for() {
        let mut font = Font::new("Shaped");
        std::sync::Arc::make_mut(&mut font.features).features.push(glyphcraft_model::Snippet {
            name: "liga".into(),
            code: "sub f i by a;".into(),
            ..Default::default()
        });
        let master = font.masters.first().map(|m| m.id.clone()).unwrap_or_default();
        let compiled =
            glyphcraft_compile::compile(&font, &Target::Master(master), Flavour::TrueType, &glyphcraft_compile::Options::default()).unwrap();
        let gid = |name: &str| compiled.glyph_order.iter().position(|n| n == name).unwrap() as u32;
        let request = |features: Vec<(String, u32)>| ShapeRequest { text: "fi".into(), features, ..ShapeRequest::default() };

        let shaped = EngineServices::default().shape(&compiled.bytes, &request(vec![])).unwrap();
        assert_eq!(shaped.iter().map(|g| g.glyph_id).collect::<Vec<_>>(), [gid("a")], "liga is on by default");
        let off = EngineServices::default().shape(&compiled.bytes, &request(vec![("liga".into(), 0)])).unwrap();
        assert_eq!(off.iter().map(|g| g.glyph_id).collect::<Vec<_>>(), [gid("f"), gid("i")]);
        assert_eq!(off.get(1).map(|g| g.cluster), Some(1));
        assert!(EngineServices::default().shape(&compiled.bytes, &request(vec![("toolong".into(), 1)])).is_err());
        assert!(EngineServices::default().shape(b"not a font", &request(vec![])).is_err());
    }

    /// A fix that lists many steps cleans up each changed layer once, and finding the distinct
    /// layers stays linear in the number of steps (it compared each step with every layer
    /// before it, which hung on a large multi-master fix).
    #[test]
    fn a_fix_of_many_steps_cleans_each_layer_once() {
        let mut s = Session::with_document();
        let square = json!([{"x": 0.4, "y": 0.0}, {"x": 100.0, "y": 0.0}, {"x": 100.0, "y": 100.0}, {"x": 0.0, "y": 100.0}]);
        s.execute("path.addPath", &json!({"glyph": "A", "nodes": square})).unwrap();
        let before = s.doc().unwrap().font.clone();
        let master = before.default_master().unwrap().id.clone();
        let mut applied: Vec<Value> = (0..150_000).map(|i| json!({"glyph": format!("missing{i}"), "layer": master})).collect();
        applied.push(json!({"glyph": "A", "layer": master}));
        applied.push(json!({"glyph": "A", "layer": master}));
        let cleanup = clean_up_fixed(&mut s, &before, &json!({"applied": applied}), false, true).unwrap();
        assert_eq!(cleanup, [json!({"glyph": "A", "layer": master, "merged": 0})]);
        let font = &s.doc().unwrap().font;
        let layer = font.glyph("A").unwrap().layers.iter().find(|l| l.id == master).unwrap();
        let Some(glyphcraft_model::Shape::Path(path)) = layer.shapes.first() else { panic!("A keeps its path") };
        assert_eq!(path.nodes.first().map(|n| n.x), Some(0.0), "the changed layer is rounded");
    }
}
