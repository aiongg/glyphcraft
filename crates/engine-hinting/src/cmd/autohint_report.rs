//! The autohinter's read-only reports (`glyphcraft_autohint::report`, `glyphcraft_autohint::fontinfo`):
//! the stem widths and the zone positions the glyphs of a master suggest, and the zone-and-stem
//! sets the autohinter would use, with override sets from fontinfo text.
//!
//! Rows: `autohint.ps.reportStems`, `autohint.ps.reportZones`, `autohint.ps.listFdDicts`,
//! `autohint.ps.fontinfoOverrides*`.
//!
//! The reports run as otfautohint's report mode does: flex off, zones and stems not required,
//! `.notdef` left out. Each glyph is analysed as drawn in the master, components resolved, open
//! contours left out; one the overlap options select is analysed with its overlaps removed. A
//! glyph of an opened TrueType font is turned to the direction the autohinter reads.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use glyphcraft_autohint::fontinfo::{self, FontInfo};
use glyphcraft_autohint::report::{self, StemReport, ZoneReport};
use glyphcraft_autohint::{AutohintError, BlueValue, FdDict, HintInput, Options, StemSet, Zone, ZoneSet};
use glyphcraft_compile::cff_hints::overlap_free;
use glyphcraft_fontinfo::target;
use glyphcraft_geom::{BezPath, PathEl, Point, Shape as _};
use glyphcraft_hinting::HintSettings;
use glyphcraft_hinting::settings::DEFAULT_BLUE_FUZZ;
use glyphcraft_interp::{InterpError, instance};
use glyphcraft_model::{Font, SourceFormat};
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;

/// Standard stems read per direction, as the CFF Private dict holds them (StemSnapH/V).
const MAX_STEM_SNAP: usize = 12;
/// Most glyph names the sets of the instances list together ([`list_fd_dicts`]); an instance counts
/// as at least [`MIN_LISTED_NAMES`].
const MAX_LISTED_NAMES: usize = 1_000_000;
const MIN_LISTED_NAMES: usize = 256;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "autohint.ps.reportStems",
            "Report Stem Widths",
            [],
            None,
            "{glyphs?: [names] (default: every exporting glyph), excludeGlyphs?: [names], master?: id (default: the first master), includeCurved?: bool (count stems formed by curves too; default false), overlap?: \"auto\"|\"all\"|\"none\" (measure the outline with overlaps removed: auto for the glyphs in overlapGlyphs; default auto), overlapGlyphs?: [names], looseOverlapMapping?: bool (match the overlap-free outline to the original loosely)} the stem widths the autohinter finds, without hinting: per width (whole units) the number of stems and the glyphs that have it, most frequent first → {master, horizontal: [{width, count, glyphs}], vertical: [{width, count, glyphs}], skipped: [{glyph, reason}], warnings: [text] (alignment zones that cannot be used are left out; a direction with more than 12 standard stems uses the first 12, as a CFF font keeps them; a glyph measured with its overlaps because they could not be removed), text: the report as text}",
            has_doc,
            report_stems
        ),
        cmd!(
            query "autohint.ps.reportZones",
            "Report Alignment Zones",
            [],
            None,
            "{glyphs?: [names] (default: every exporting glyph), excludeGlyphs?: [names], master?: id (default: the first master), overlap?: \"auto\"|\"all\"|\"none\" (measure the outline with overlaps removed: auto for the glyphs in overlapGlyphs; default auto), overlapGlyphs?: [names], looseOverlapMapping?: bool (match the overlap-free outline to the original loosely)} the top and bottom edges the autohinter finds (each glyph's extent and its horizontal stems), without hinting: per position (whole units) how often it occurs and the glyphs; top edges highest first, bottom edges lowest first → {master, top: [{height, count, glyphs}], bottom: [{height, count, glyphs}], skipped: [{glyph, reason}], warnings: [text] (as for the stem report), text}",
            has_doc,
            report_zones
        ),
        cmd!(
            query "autohint.ps.listFdDicts",
            "List Hint Dictionaries",
            [],
            None,
            "{fontinfo?: text (override sets: FDDict and GlyphSet blocks), master?: id (default: the first master), allInstances?: bool (every master, then every static instance that exports, interpolated)} the zone-and-stem sets the autohinter uses and the glyphs each one hints; with override sets, glyphs no set takes get the font's set with its zones moved out of reach (`No Alignment Zones`) → {dicts: [{master (of an instance: instance, its name, and instanceIndex), name, fontName?, blueValues: [[bottom, top]], otherBlues, familyBlues, familyOtherBlues, blueFuzz, dominantH, dominantV, flexOK, languageGroup, vCounterChars, hCounterChars, glyphs, glyphCount}], final?: {the FinalFont set, same fields without glyphs}, warnings: [text] (a master with more than 12 standard stems in a direction: only the first 12 are used, as a CFF font keeps them; an instance that cannot be interpolated, or takes the zones of one master because the masters differ in their number; instances left out beyond 1,000,000 listed glyph names)}",
            has_doc,
            list_fd_dicts
        ),
    ]
}

fn master_id(p: &Params, font: &Font) -> Result<String> {
    Ok(match p.opt_str("master")? {
        Some(m) => font.master(m)?.id.clone(),
        None => font.default_master()?.id.clone(),
    })
}

/// A master's zones in the autohinter's form, split as the CFF Private dict splits them: a zone
/// at 0 or with a positive size is a BlueValues zone, any other an OtherBlues zone.
fn zone_set(settings: &HintSettings) -> ZoneSet {
    let split = |zones: &[glyphcraft_hinting::PsZone]| {
        let mut sorted: Vec<_> = zones.iter().filter(|z| z.position.is_finite() && z.size.is_finite()).collect();
        sorted.sort_by(|a, b| a.position.total_cmp(&b.position).then(a.size.total_cmp(&b.size)));
        let (mut blues, mut others) = (Vec::new(), Vec::new());
        for z in sorted {
            let zone = if z.size < 0.0 {
                Zone { bottom: z.position + z.size, top: z.position, is_bottom: true, name: String::new() }
            } else {
                Zone { bottom: z.position, top: z.position + z.size, is_bottom: false, name: String::new() }
            };
            if z.position == 0.0 || z.size > 0.0 { blues.push(zone) } else { others.push(zone) }
        }
        (blues, others)
    };
    let (blue_values, other_blues) = split(&settings.zones);
    let (family_blues, family_other_blues) = split(&settings.family_zones);
    ZoneSet { blue_values, other_blues, family_blues, family_other_blues, blue_fuzz: settings.blue_fuzz.unwrap_or(DEFAULT_BLUE_FUZZ) }
}

/// The font's set for `master` as otfautohint reads it from a font: zones and stems not
/// required (a direction without stems gets the em size), the em size and master name kept.
/// Also a warning, naming `place`, for each direction with more stems than [`MAX_STEM_SNAP`], whose
/// rest is not used. With `without_zones`, zones that cannot be used are left out, with a warning.
fn base_dict(p: &Params, font: &Font, master: &str, place: &str, without_zones: bool) -> Result<(FdDict, Vec<String>)> {
    let settings = HintSettings::for_master(font, master).map_err(|e| p.bad(e.to_string()))?;
    let upm = f64::from(font.units_per_em);
    let mut warnings = Vec::new();
    let mut stems = |list: &[f64], direction: &str| {
        let finite: Vec<f64> = list.iter().copied().filter(|v| v.is_finite()).collect();
        if finite.len() > MAX_STEM_SNAP {
            warnings.push(format!(
                "{place} has {} {direction} stems; a CFF font keeps at most {MAX_STEM_SNAP}, so only the first {MAX_STEM_SNAP} are used",
                finite.len()
            ));
        }
        finite.into_iter().take(MAX_STEM_SNAP).collect::<Vec<f64>>()
    };
    let stems = StemSet { h: stems(&settings.stems_h, "horizontal"), v: stems(&settings.stems_v, "vertical") };
    let name = font.master(master)?.name.clone();
    let mut dict = match FdDict::new(&name, &zone_set(&settings), &stems, Some(upm)) {
        // Strokes and heights are measured without zones too.
        Err(e @ AutohintError::BadZones(_)) if without_zones => {
            warnings.push(format!("measured without the alignment zones: {e}"));
            FdDict::new(&name, &ZoneSet::default(), &stems, Some(upm))
        }
        dict => dict,
    }
    .map_err(|e| p.bad(e.to_string()))?;
    dict.em_units = Some(upm);
    dict.font_name = Some(name);
    Ok((dict, warnings))
}

/// The closed contours of `path`, quadratic segments raised to cubics (the autohinter reads
/// cubic outlines only).
fn closed_cubic_contours(path: &BezPath) -> Vec<BezPath> {
    let mut out = Vec::new();
    let mut current: Vec<PathEl> = Vec::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) => {
                current.clear();
                current.push(PathEl::MoveTo(p));
                (start, last) = (p, p);
            }
            PathEl::LineTo(p) => {
                current.push(PathEl::LineTo(p));
                last = p;
            }
            PathEl::QuadTo(q, p) => {
                current.push(PathEl::CurveTo(last.lerp(q, 2.0 / 3.0), p.lerp(q, 2.0 / 3.0), p));
                last = p;
            }
            PathEl::CurveTo(a, b, p) => {
                current.push(PathEl::CurveTo(a, b, p));
                last = p;
            }
            PathEl::ClosePath => {
                if current.len() > 1 {
                    current.push(PathEl::ClosePath);
                    out.push(BezPath::from_vec(std::mem::take(&mut current)));
                }
                current.clear();
                last = start;
            }
        }
    }
    out
}

/// `contours` with the ink on the side the autohinter expects, inside counter-clockwise contours.
/// An outline may run clockwise around its ink, as a contour a compiled font has the wrong way
/// round does, and the space between two such edges is a counter to the autohinter, not a stem.
fn ink_inside(contours: Vec<BezPath>) -> Vec<BezPath> {
    if contours.iter().map(|c| c.area()).sum::<f64>() < 0.0 { contours.iter().map(BezPath::reverse_subpaths).collect() } else { contours }
}

/// The glyphs a report covers: those named, else every exporting glyph, in font order, less the
/// excluded ones.
fn glyph_list(p: &Params, font: &Font) -> Result<(Vec<String>, bool)> {
    let excluded: HashSet<&str> = p.opt_strings("excludeGlyphs")?.unwrap_or_default().into_iter().collect();
    let named = p.opt_glyphs("glyphs", font)?;
    let explicit = named.is_some();
    let list = named.unwrap_or_else(|| font.glyphs.iter().filter(|g| g.export).map(|g| g.name.clone()).collect());
    Ok((list.into_iter().filter(|g| !excluded.contains(&g.as_str())).collect(), explicit))
}

/// One glyph a report covers.
struct Measured {
    name: String,
    contours: Vec<BezPath>,
    /// The contours with their overlaps removed, for a glyph the options select that has some.
    free: Option<Vec<BezPath>>,
}

/// What the reports read: the master, each glyph's contours, and the glyphs left out with why.
struct Prepared {
    master: String,
    dict: FdDict,
    options: Options,
    glyphs: Vec<Measured>,
    skipped: Vec<Value>,
    warnings: Vec<String>,
}

fn prepare(p: &Params, font: &Font, include_curved: bool) -> Result<Prepared> {
    let master = master_id(p, font)?;
    let (names, explicit) = glyph_list(p, font)?;
    let overlap_forcing = match p.opt_str("overlap")? {
        None | Some("auto") => None,
        Some("all") => Some(true),
        Some("none") => Some(false),
        Some(other) => return Err(p.bad(format!("`overlap` is \"auto\", \"all\" or \"none\", not `{other}`"))),
    };
    let overlap_list: BTreeSet<String> = p.opt_strings("overlapGlyphs")?.unwrap_or_default().into_iter().map(str::to_string).collect();
    let (dict, mut warnings) = base_dict(p, font, &master, &format!("master `{master}`"), true)?;
    let options = Options {
        report_all_stems: include_curved,
        explicit_glyphs: explicit,
        overlap_forcing,
        overlap_list,
        loose_overlap_mapping: p.bool_or("looseOverlapMapping", false)?,
        ..Options::default()
    };
    let compiled = font.source.format == SourceFormat::Binary;
    let mut glyphs = Vec::with_capacity(names.len());
    let mut skipped = Vec::new();
    for name in names {
        crate::work::check()?;
        match font.outline(&name, &master) {
            Ok(path) => {
                let contours = closed_cubic_contours(&path);
                let contours = if compiled { ink_inside(contours) } else { contours };
                let wanted = options.overlap_forcing.unwrap_or_else(|| options.overlap_list.contains(&name));
                let free = if wanted {
                    overlap_free(&contours).unwrap_or_else(|why| {
                        warnings.push(format!("glyph `{name}`: measured with its overlaps, which could not be removed: {why}"));
                        None
                    })
                } else {
                    None
                };
                glyphs.push(Measured { name, contours, free });
            }
            Err(e) => skipped.push(json!({"glyph": name, "reason": e.to_string()})),
        }
    }
    Ok(Prepared { master, dict, options, glyphs, skipped, warnings })
}

impl Prepared {
    fn inputs(&self) -> Vec<HintInput<'_>> {
        self.glyphs
            .iter()
            .map(|g| HintInput { name: &g.name, contours: &g.contours, without_overlap: g.free.as_deref(), dict: &self.dict, options: &self.options })
            .collect()
    }
}

fn stem_rows(rows: &[report::StemRow]) -> Value {
    Value::Array(rows.iter().map(|r| json!({"width": r.width, "count": r.count, "glyphs": r.glyphs})).collect())
}

fn zone_rows(rows: &[report::ZoneRow]) -> Value {
    Value::Array(rows.iter().map(|r| json!({"height": r.position, "count": r.count, "glyphs": r.glyphs})).collect())
}

fn report_stems(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("autohint.ps.reportStems", p)?;
    let include_curved = p.bool_or("includeCurved", false)?;
    let mut prepared = prepare(&p, s.font()?, include_curved)?;
    let mut r: StemReport = report::report_stems(&prepared.inputs()).map_err(|e| p.bad(e.to_string()))?;
    prepared.warnings.append(&mut r.warnings);
    Ok(json!({
        "master": prepared.master,
        "horizontal": stem_rows(&r.h),
        "vertical": stem_rows(&r.v),
        "skipped": prepared.skipped,
        "warnings": prepared.warnings,
        "text": report::write_stem_report(&r),
    }))
}

fn report_zones(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("autohint.ps.reportZones", p)?;
    let mut prepared = prepare(&p, s.font()?, false)?;
    let mut r: ZoneReport = report::report_zones(&prepared.inputs()).map_err(|e| p.bad(e.to_string()))?;
    prepared.warnings.append(&mut r.warnings);
    Ok(json!({
        "master": prepared.master,
        "top": zone_rows(&r.top),
        "bottom": zone_rows(&r.bottom),
        "skipped": prepared.skipped,
        "warnings": prepared.warnings,
        "text": report::write_zone_report(&r),
    }))
}

fn pairs(list: &[BlueValue]) -> Value {
    Value::Array(list.iter().map(|z| json!([z.bottom, z.top])).collect())
}

fn dict_json(d: &FdDict) -> Value {
    json!({
        "name": d.dict_name,
        "fontName": d.font_name,
        "blueValues": pairs(&d.blue_pairs),
        "otherBlues": pairs(&d.other_blue_pairs),
        "familyBlues": pairs(&d.family_pairs),
        "familyOtherBlues": pairs(&d.other_family_pairs),
        "blueFuzz": d.blue_fuzz,
        "dominantH": d.dominant_h,
        "dominantV": d.dominant_v,
        "flexOK": d.flex_ok,
        "languageGroup": d.language_group,
        "vCounterChars": d.v_counter_chars,
        "hCounterChars": d.h_counter_chars,
    })
}

/// The font of static instance `index` as its masters interpolate, without glyphs: `bare` is the
/// document's font without them. Its one master has the zones and stems of the instance and its name.
/// Also what the interpolation has to say.
fn instance_settings(bare: &Font, index: usize, name: &str) -> std::result::Result<(Font, Vec<String>), InterpError> {
    let options = instance::options_for(bare, index)?;
    let (mut font, notes) = instance::instance_font_with_notes(bare, index, &options)?;
    if let Some(master) = Arc::make_mut(&mut font.masters).first_mut() {
        master.name = name.to_string();
    }
    Ok((font, notes))
}

/// The sets of one master or instance, gathered for [`list_fd_dicts`].
struct FdLists<'a> {
    /// The override sets' text.
    text: &'a str,
    names: Vec<String>,
    dicts: Vec<Value>,
    final_dict: Option<Value>,
    warnings: Vec<String>,
}

impl FdLists<'_> {
    /// Adds the sets of `font`'s master `master`; `place` says what it is in warnings and `at` in the
    /// entries.
    fn add(&mut self, p: &Params, font: &Font, master: &str, place: &str, at: &[(&str, Value)]) -> Result<()> {
        let entry = |d: &FdDict| {
            let mut entry = dict_json(d);
            if let Some(obj) = entry.as_object_mut() {
                obj.extend(at.iter().map(|(key, value)| ((*key).to_string(), value.clone())));
            }
            entry
        };
        let (base, cut) = base_dict(p, font, master, place, false)?;
        self.warnings.extend(cut);
        let upm = f64::from(font.units_per_em);
        // The extremes otfautohint takes for a source font: one em below the baseline, two above.
        let info: FontInfo = fontinfo::parse(self.text, &base, &self.names, 2.0 * upm, -upm).map_err(|e| p.bad(e.to_string()))?;
        let mut members: Vec<Vec<&String>> = vec![Vec::new(); info.dicts.len()];
        for name in &self.names {
            if let Some(list) = members.get_mut(info.glyph_dict.get(name).copied().unwrap_or(0)) {
                list.push(name);
            }
        }
        for (d, glyphs) in info.dicts.iter().zip(members) {
            let mut entry = entry(d);
            if let Some(obj) = entry.as_object_mut() {
                obj.insert("glyphCount".into(), json!(glyphs.len()));
                obj.insert("glyphs".into(), json!(glyphs));
            }
            self.dicts.push(entry);
        }
        if self.final_dict.is_none() {
            self.final_dict = info.final_dict.as_ref().map(entry);
        }
        Ok(())
    }
}

fn list_fd_dicts(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("autohint.ps.listFdDicts", p)?;
    let font = s.font()?;
    let all = p.bool_or("allInstances", false)?;
    let masters: Vec<String> = if all { font.masters.iter().map(|m| m.id.clone()).collect() } else { vec![master_id(&p, font)?] };
    let mut lists = FdLists {
        text: p.opt_str("fontinfo")?.unwrap_or(""),
        names: font.glyphs.iter().map(|g| g.name.clone()).collect(),
        dicts: Vec::new(),
        final_dict: None,
        warnings: Vec::new(),
    };
    for master in &masters {
        lists.add(&p, font, master, &format!("master `{master}`"), &[("master", json!(master))])?;
    }
    let exported: Vec<usize> =
        font.instances.iter().enumerate().filter(|(_, i)| all && i.kind.is_none() && i.exports).map(|(index, _)| index).collect();
    let room = MAX_LISTED_NAMES / lists.names.len().max(MIN_LISTED_NAMES);
    if exported.len() > room {
        lists.warnings.push(format!("{room} of the {} instances are listed: more would list over {MAX_LISTED_NAMES} glyph names", exported.len()));
    }
    // Zones and stems belong to the masters, so no glyph needs interpolating.
    let mut bare = font.clone();
    bare.glyphs.retain(|_| false);
    for index in exported.into_iter().take(room) {
        crate::work::check()?;
        let Some(inst) = font.instances.get(index) else { continue };
        let name = target::instance_name(inst);
        let place = format!("instance `{name}`");
        match instance_settings(&bare, index, name) {
            Ok((made, notes)) => {
                lists.warnings.extend(notes);
                let Some(master) = made.masters.first() else { continue };
                lists.add(&p, &made, &master.id, &place, &[("instance", json!(name)), ("instanceIndex", json!(index))])?;
            }
            Err(InterpError::Cancelled) => return Err(EngineError::Cancelled),
            Err(e) => lists.warnings.push(format!("{place} is not listed: {e}")),
        }
    }
    let mut out = json!({"dicts": lists.dicts, "warnings": lists.warnings});
    if let (Some(f), Some(obj)) = (lists.final_dict, out.as_object_mut()) {
        obj.insert("final".into(), f);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadratic_contours_are_raised_and_open_ones_dropped() {
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.quad_to((30.0, 60.0), (90.0, 0.0));
        path.close_path();
        path.move_to((200.0, 0.0));
        path.line_to((300.0, 0.0));
        let contours = closed_cubic_contours(&path);
        assert_eq!(contours.len(), 1, "the open contour is left out");
        let els = contours.first().map(|c| c.elements().to_vec()).unwrap_or_default();
        let Some(PathEl::CurveTo(a, b, c)) = els.get(1).copied() else { panic!("not a curve: {els:?}") };
        let near = |p: Point, x: f64, y: f64| (p.x - x).abs() < 1e-9 && (p.y - y).abs() < 1e-9;
        assert!(near(a, 20.0, 40.0) && near(b, 50.0, 40.0) && near(c, 90.0, 0.0), "{els:?}");
    }
}
