//! `font.reportMetrics` (M12.16; `glyphcraft_tables::metrics`).
//!
//! Whole-file commands follow [`super::file_io`]: paths in, the input never changed, the output
//! written atomically, a refusal on the web.
//!
//! The query reads a compiled font (TrueType, CFF, CFF2, WOFF, WOFF2 or one face of a
//! collection) or a source, which it compiles in memory first: the default master as a CFF font,
//! or a source with several masters as a CFF2 variable font, so cubic outlines are measured as
//! drawn. It returns the report as JSON. With `format` `text`, `csv` or `afm` the result
//! also holds that text; with `output` the text (or the JSON) is written to that file instead of
//! being returned in full. With `location` a variable font is first instantiated there.

use std::path::Path;

use serde_json::{Map, Value, json};

use glyphcraft_tables::instance::{AxisLimit, InstanceOptions};
use glyphcraft_tables::metrics::{self, MetricsOptions, MetricsReport, TextOptions};
use glyphcraft_tables::sfnt::{self, SfntFont};

use super::file_io::{self, OutputRequest};
use super::glyph_selector::{Lists, Roster, Rules};
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most numbers `fd` may list: a CFF2 font numbers its font dictionaries in 16 bits.
const MAX_FD_ITEMS: usize = 65_536;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.reportMetrics",
        "Report Metrics",
        [],
        None,
        "{font: path, face?: int|name, format?: \"text\"|\"json\"|\"csv\"|\"afm\", precision?: \"integer\"|\"real\", aggregateBbox?: bool, sidebearings?: bool, units?: \"font\"|1000, kerning?: bool, statistics?: bool, controlBox?: bool, fontOnly?: bool, glyphs?: selector, excludeGlyphs?: selector, fd?: [int], location?: {axis: number}, output?: path, noClobber?: bool} glyph metrics of a compiled font, or of a source compiled in memory (the default master as CFF; several masters as a CFF2 variable font), measured from its outlines: advance, exact bounding box, side bearings (with top and bottom ones, the vertical advance and origin for a font with vertical metrics), the font bounding box with the glyphs that set its edges, flattened kerning pairs and shape statistics (area, center of mass, variance, covariance, correlation, slant; area is negative for clockwise outer contours); a selector is a glyph-list string or a list of them → {unitsPerEm, units, glyphs: [{gid, name, unicode?, advance, bounds?, lsb?, rsb?, verticalAdvance?, verticalOrigin?, tsb?, bsb?, statistics?}], aggregate?, kerning?, fontStatistics?, warnings, text?, written?}",
        always,
        report_metrics
    ).files(const { &[FileParam::read("font"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files()]
}

fn report_metrics(_: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("font.reportMetrics", p)?;
    let path = p.str("font")?;
    let format = p.opt_str("format")?.unwrap_or("text");
    if !matches!(format, "text" | "json" | "csv" | "afm") {
        return Err(p.bad(format!("`format` must be \"text\", \"json\", \"csv\" or \"afm\", got \"{format}\"")));
    }
    let real = match p.opt_str("precision")?.unwrap_or("integer") {
        "integer" => false,
        "real" => true,
        other => return Err(p.bad(format!("`precision` must be \"integer\" or \"real\", got \"{other}\""))),
    };
    let per_1000 = match p.get("units") {
        None => false,
        Some(Value::String(s)) if s == "font" => false,
        Some(Value::String(s)) if s == "1000" => true,
        Some(v) if v.as_f64() == Some(1000.0) => true,
        Some(_) => return Err(p.bad("`units` must be \"font\" or 1000")),
    };
    let text = TextOptions {
        real,
        sidebearings: p.bool_or("sidebearings", false)?,
        aggregate_bbox: p.bool_or("aggregateBbox", false)?,
        font_only: p.bool_or("fontOnly", false)?,
    };
    let statistics = p.bool_or("statistics", false)?;
    let control_box = p.bool_or("controlBox", false)?;
    if (control_box || text.font_only) && !statistics {
        return Err(p.bad("`controlBox` and `fontOnly` need `statistics`"));
    }
    let fd = match p.opt_array("fd")? {
        None => Vec::new(),
        Some(items) if items.len() > MAX_FD_ITEMS => {
            return Err(p.bad(format!("`fd` holds {} numbers; at most {MAX_FD_ITEMS} are allowed", items.len())));
        }
        Some(items) => items
            .iter()
            .map(|v| v.as_u64().and_then(|n| u16::try_from(n).ok()).ok_or_else(|| p.bad("`fd` must be a list of font dictionary numbers")))
            .collect::<Result<Vec<_>>>()?,
    };
    let mut options = MetricsOptions { glyphs: None, fd, kerning: p.bool_or("kerning", false)?, statistics, control_box };
    let limits = location(&p)?;
    let output = OutputRequest::from_params(&p)?;
    if output.in_place || output.output_dir.is_some() {
        return Err(p.bad("the report is written with `output`; `inPlace` and `outputDir` do not apply"));
    }

    let font = match file_io::read_unless_folder(Path::new(path))? {
        Some(input) if input.kind.is_font() => read_face(&p, &input.bytes)?,
        Some(input) if input.kind == file_io::InputKind::Ttx => {
            return Err(p.bad(format!("{path} is TTX text; compile it with `ttx` before measuring it")));
        }
        _ => {
            if p.get("face").is_some_and(|v| !v.is_null()) {
                return Err(p.bad("`face` chooses a face of a compiled collection; a source has none"));
            }
            compile_source(Path::new(path))?
        }
    };
    let font = if limits.is_empty() {
        font
    } else {
        glyphcraft_tables::instance::instantiate(&font, &InstanceOptions { limits, ..InstanceOptions::default() })?
    };
    let lists = Lists::read(&p)?.without_empty();
    if !lists.is_none() {
        let roster = Roster::of_sfnt(metrics::reported_names(&font)?, &font, &lists.all())?;
        let picked = lists.choose(&p, &roster, Rules::REFUSE, |gid| gid == 0)?;
        options.glyphs = picked.map(|picked| picked.glyphs.into_iter().filter_map(|g| u32::try_from(g).ok()).collect());
    }
    let measured = metrics::report(&font, &options)?;
    let measured = if per_1000 { measured.rescaled(1000.0) } else { measured };

    let mut result = to_json(&measured, &text);
    let rendered = match format {
        "text" => Some(metrics::to_text(&measured, &text)),
        "csv" => Some(metrics::to_csv(&measured, &text)),
        "afm" => Some(metrics::to_afm(&measured, &text)),
        _ => None,
    };
    if let Some(out) = &output.output {
        let extension = match p.opt_str("format")? {
            None | Some("text") => "txt",
            Some(other) => other,
        };
        let out = &file_io::in_folder(out.clone(), Path::new(path), ".metrics", extension)?;
        let bytes = match &rendered {
            Some(t) => t.clone().into_bytes(),
            None => serde_json::to_vec_pretty(&result).map_err(|e| EngineError::Io(e.to_string()))?,
        };
        file_io::write_output(out, &bytes, &output)?;
        if let Some(obj) = result.as_object_mut() {
            obj.insert("written".into(), json!(out.display().to_string()));
        }
    } else if let (Some(t), Some(obj)) = (rendered, result.as_object_mut()) {
        obj.insert("text".into(), json!(t));
    }
    Ok(result)
}

/// The source at `path` compiled in memory: the default master as CFF, or the CFF2 variable font
/// of a source with several masters (its default instance is the default master).
#[cfg(not(target_arch = "wasm32"))]
fn compile_source(path: &Path) -> Result<SfntFont> {
    use glyphcraft_compile::var::{VarFlavour, VariableOptions, compile_variable};
    let (font, _) = crate::io::open(path, None)?;
    let options = super::compile::source_options(Some(path), &Default::default());
    let bytes = if font.masters.len() > 1 {
        compile_variable(&font, None, &options, &VariableOptions { flavour: VarFlavour::Cff2, ..VariableOptions::default() })?.compiled.bytes
    } else {
        glyphcraft_compile::compile(&font, &font.default_target()?, glyphcraft_compile::Flavour::Cff, &options)?.bytes
    };
    Ok(sfnt::read(&bytes, 0)?)
}

#[cfg(target_arch = "wasm32")]
fn compile_source(_: &Path) -> Result<SfntFont> {
    Err(EngineError::Unsupported("reading a source by path in the browser".into()))
}

/// `location` as pinned axes, by four-letter tag.
fn location(p: &Params<'_>) -> Result<Vec<(glyphcraft_tables::Tag, AxisLimit)>> {
    let Some(map) = p.opt_object("location")? else { return Ok(Vec::new()) };
    if map.len() > glyphcraft_tables::limits::MAX_AXES {
        return Err(p.bad(format!("`location` names more than {} axes", glyphcraft_tables::limits::MAX_AXES)));
    }
    map.iter()
        .map(|(axis, v)| {
            let value = v.as_f64().filter(|v| v.is_finite()).ok_or_else(|| p.bad(format!("`location.{axis}` must be a finite number")))?;
            let tag = sfnt::parse_tag(axis).map_err(|_| p.bad(format!("`{axis}` is not an axis tag")))?;
            Ok((tag, AxisLimit::Pin(value)))
        })
        .collect()
}

/// The face `face` names: its index, or its PostScript name.
fn read_face(p: &Params<'_>, bytes: &[u8]) -> Result<SfntFont> {
    match p.get("face") {
        None | Some(Value::Null) => file_io::input_font(bytes, 0),
        Some(Value::String(name)) => {
            let probe = MetricsOptions { glyphs: Some([0].into()), ..MetricsOptions::default() };
            for face in 0..file_io::input_face_count(bytes)? {
                let font = file_io::input_font(bytes, face)?;
                if metrics::report(&font, &probe).is_ok_and(|r| &r.info.postscript_name == name) {
                    return Ok(font);
                }
            }
            Err(p.bad(format!("the file has no face whose PostScript name is `{name}`")))
        }
        Some(v) => {
            let face = v.as_u64().and_then(|f| u32::try_from(f).ok()).ok_or_else(|| p.bad("`face` must be a face number or a PostScript name"))?;
            file_io::input_font(bytes, face)
        }
    }
}

fn to_json(r: &MetricsReport, o: &TextOptions) -> Value {
    let mut out = Map::new();
    out.insert("unitsPerEm".into(), json!(r.units_per_em));
    out.insert("units".into(), json!(r.units));
    if !o.font_only {
        let glyphs: Vec<Value> = r
            .glyphs
            .iter()
            .map(|g| {
                let mut row = Map::new();
                row.insert("gid".into(), json!(g.gid));
                row.insert("name".into(), json!(g.name));
                if let Some(u) = g.unicode {
                    row.insert("unicode".into(), json!(format!("U+{u:04X}")));
                }
                row.insert("advance".into(), json!(g.advance));
                if let Some(b) = g.bounds {
                    row.insert("bounds".into(), json!(b));
                }
                if o.sidebearings {
                    row.insert("lsb".into(), json!(g.left_side_bearing));
                    row.insert("rsb".into(), json!(g.right_side_bearing));
                    if let Some(v) = g.vertical {
                        row.insert("verticalAdvance".into(), json!(v.advance));
                        row.insert("verticalOrigin".into(), json!(v.origin));
                        row.insert("tsb".into(), json!(v.top_side_bearing));
                        row.insert("bsb".into(), json!(v.bottom_side_bearing));
                    }
                }
                if let Some(s) = g.statistics {
                    row.insert(
                        "statistics".into(),
                        json!({ "area": s.area, "mean": s.mean, "variance": s.variance, "stddev": s.stddev, "covariance": s.covariance, "correlation": s.correlation, "slant": s.slant }),
                    );
                }
                Value::Object(row)
            })
            .collect();
        out.insert("glyphs".into(), Value::Array(glyphs));
    }
    if o.aggregate_bbox
        && let Some(fb) = &r.font_bounds
    {
        out.insert("aggregate".into(), json!({ "bounds": fb.bounds, "gids": fb.gids, "glyphs": fb.names }));
    }
    if !r.kerning.is_empty() {
        let pairs: Vec<Value> = r.kerning.iter().map(|k| json!({ "left": k.left, "right": k.right, "value": k.value })).collect();
        out.insert("kerning".into(), Value::Array(pairs));
    }
    if let Some(f) = &r.font_statistics {
        out.insert(
            "fontStatistics".into(),
            json!({
                "weight": f.weight,
                "weightPerceptual": f.weight_perceptual,
                "width": f.width,
                "slant": f.slant,
                "slantAngle": f.slant_angle,
                "slantPerceptual": f.slant_perceptual,
                "slantPerceptualAngle": f.slant_perceptual_angle,
            }),
        );
    }
    out.insert("warnings".into(), json!(r.warnings));
    Value::Object(out)
}
