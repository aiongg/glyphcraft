//! File › Export › Metrics and File › Import › Metrics…: one master's spacing and kerning written
//! as kerning-text (`glyphcraft_spacing::kerning_text`) or AFM (`glyphcraft_spacing::afm`), and
//! read back from those files, from a font source or from another open document. Behaviour
//! notes: `docs/spec/07-import-export.md` § 1.4 and § 4.2.

pub use glyphcraft_engine_base::cmd::metrics_io::*;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::guide_follow::follow_width;
use glyphcraft_model::{Alignment, Font, Glyph, KernGroups, Layer, MetricsKeys, Shape, SourceFormat};
use glyphcraft_spacing::afm::{self, Afm};
use glyphcraft_spacing::fea_kern;
use glyphcraft_spacing::kerning::pairs::{self, NewPair};
use glyphcraft_spacing::kerning::{Direction, GroupSide, Position, Side, facing};
use glyphcraft_spacing::kerning_text::{self, KerningText, MetricsLine, VERT_ORIGIN_RANGE, VerticalMetricsLine};
use glyphcraft_spacing::{self as spacing, Entry, Field, SIDEBEARING_RANGE, Scope, WIDTH_RANGE, metrics_source, round_half_up};
use serde_json::{Map, Value, json};

use super::common::LOCKED;
use super::kerning_group_edits::{Along, keep_all_own_values};
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most glyphs, groups and keys one import lists by name; the counts are always complete.
const MAX_REPORTED: usize = 1000;
/// Longest file name `fileName` may give, in bytes.
const MAX_FILE_NAME: usize = 200;

/// A field, the key it gets (`None`: no key) and the scope of the key it shows now.
type KeyPlan = (Field, Option<(Scope, String)>, Option<Scope>);

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.exportMetrics",
            "Export Metrics",
            [],
            None,
            "{master?: id (default: the first master; the dialog gives the master the toolbar shows), format: \"metrics\"|\"afm\", direction?: \"ltr\"|\"rtl\"|\"vertical\"|\"all\" (metrics only, default ltr), links?: bool (metrics only, default false: write the metrics keys too), path?: file, destination?: folder, fileName?: name without extension (with destination; default Family-Master)} writes one master's spacing and kerning. metrics: kerning-text with the master's pairs of one direction, its kerning groups on the two sides facing that direction and a metrics line per glyph (LSB, RSB, width, with `links` also their keys), which file.importMetrics reads back. With direction all: the pairs of every direction that has some, the groups on all four sides. all and vertical also write a vertical metrics line (TSB, BSB, the vertical width and origin the layer stores, and their keys) for each glyph that stores a vertical width, a vertical origin or a vertical key. afm: every glyph's width and bounding box and every glyph pair the stored pairs cover with the value that applies to it, rounded half up; kerning groups and metrics keys cannot be written. A linked master gives the metrics and kerning of the master it follows. With path, or destination (the file is fileName plus .tsv or .afm), the file is written atomically; with neither, the text is returned → {master, format, direction?, directions?: those with a section, glyphs, verticalGlyphs? (vertical metrics lines), pairs, groups, bytes, path?, text?}",
            has_doc,
            export_metrics
        ).own_text(const { &["text"] }).files(const { &[FileParam::write("path"), FileParam::write("destination")] }).writes_files(),
        cmd!(
            "file.importMetrics",
            "Metrics…",
            ["File", "Import"],
            None,
            "{file?: path | text?: the contents of a kerning-text or AFM file | sourceDocument?: index|title|path|reference of another open document (exactly one of the three), master?: id (default: the first master), sourceMaster?: id or name of a master of a font source (default: its first master), importKerning?: bool (default true; refused for a .glyphs file or package, where it defaults to false), importKerningGroups?: bool (default true), importMetrics?: false|true|\"lsbAndWidth\"|\"rsbAndWidth\"|\"bothSidebearings\"|\"widthCentered\" (default false; true is lsbAndWidth; from a font source: the sidebearings and widths of its source master), keepAlignedComponents?: bool (default false: a composite aligned automatically whose imported metrics differ from what alignment derives, its offset keys from the file included, has alignment switched off for that layer's components so the values hold, and is listed in unaligned; true keeps it aligned with its derived metrics and lists it in skipped), glyphs?: [names] (metrics and groups of these glyphs only; empty or absent: every glyph)} imports spacing and kerning into one master as one undo step. A file is kerning-text, AFM, or a font source (.glyphs, .glyphspackage, UFO, designspace, .glyphcraft, a compiled font). Kerning replaces the master's pairs in each direction the source holds (kerning-text: each direction it names, left to right for pairs without one, none for a text with neither a direction line nor pairs; AFM: left to right; a font source: each direction its master has pairs in), with the values as given. Kerning groups: kerning-text sets each glyph's groups on the sides its group lines name (a glyph in no group line of such a side loses its group there); a font source copies the groups of the glyphs of the same name; AFM has none. Metrics: lsbAndWidth takes LSB and width (RSB follows), rsbAndWidth RSB and width (LSB follows), bothSidebearings both sidebearings (width follows), widthCentered the width with the outline centered (LSB rounded half up); a kerning-text that holds keys also sets the left, right and width keys as it gives them, and an empty key field removes the key that field shows. From a file without keys the glyphs keep theirs, but a key that no longer gives the imported value is removed and its glyph listed in unlinked. In every mode, a vertical metrics line of a kerning-text sets the layer's vertical width, vertical origin and, when the file holds keys, the four vertical keys as given, after the horizontal metrics; where the width or the origin is empty the layer keeps none of its own, unless BSB or TSB then differs from the line's, which sets the width or the origin that gives it. Glyphs without such a line keep their vertical metrics. Glyphs and groups the font lacks are listed. A locked glyph keeps its metrics and keys and is listed in skipped; its kerning and kerning groups are imported → {master, source, holds: {metrics, kerning, groups: bool, what an import can take from the source}, kerning?: {directions, pairs, unknownGlyphs, unknownGroups}, groups?: {glyphs, unknownGlyphs}, metrics?: {mode, glyphs, verticalGlyphs, keys, skipped: [{glyph, reason}], unaligned: [names], unlinked: [names], unknownGlyphs, badKeys: [{glyph, field, key, error}]}}",
            has_doc,
            import_metrics
        ).files(const { &[FileParam::read("file")] }),
        cmd!(
            "metrics.importKerning",
            "Kerning from Feature File…",
            ["File", "Import"],
            None,
            "{path?: file | text?: the feature code (exactly one of the two), format?: \"fea-kern\" (default), master?: id (default: the first master), importKerningGroups?: bool (default true)} reads the kerning of a feature file into one master as one undo step: what file.exportFeatures writes with format fea-kern, and the same shapes written by hand. Reads class definitions (`@name = [a b @other];`) and, in a `kern`, `dist` or `vkrn` feature (directly or in nested lookups), pair rules `pos a b 10;`, `enum pos @a b 10;` and `pos @a @b <10 0 10 0>;` (the value is the x advance; in `vkrn` it is the y advance, the last number of a value record, and the pairs are vertical); outside `vkrn` a lookup is right to left when it holds `lookupflag RightToLeft;` or its name holds `rtl`. A class becomes a kerning group on the side that faces the pair where the class stands in a rule, named without an `MMK_L_`, `MMK_R_`, `MMK_T_` or `MMK_B_` prefix; a class with such a prefix is a group also when no rule uses it. Pairs replace the master's pairs in each direction the file has rules for, with the values as given. Groups are set on the glyphs the classes list (a glyph in two classes of one side keeps the first); other glyphs keep their groups. Glyphs and groups the font lacks are listed. Rules it cannot turn into pairs (contextual, single adjustments, cursive and mark, inline classes, other features) are left out and counted in `skipped` → {master, format, kerning: {directions, pairs, unknownGlyphs, unknownGroups}, groups?: {glyphs, unknownGlyphs, overlaps}, skipped: [sentences]}",
            has_doc,
            import_kerning_features
        ).files(const { &[FileParam::read("path")] }),
    ]
}

fn clip(text: &str) -> String {
    text.chars().take(40).collect()
}

/// Pushes `name` to `list` once, while the list is short enough to report.
fn report(list: &mut Vec<String>, seen: &mut HashSet<String>, name: &str) {
    if list.len() < MAX_REPORTED && seen.insert(name.to_string()) {
        list.push(name.to_string());
    }
}

fn key_slot(keys: &mut MetricsKeys, field: Field) -> &mut Option<String> {
    field.key_mut(keys)
}

fn group_slot(groups: &mut KernGroups, side: GroupSide) -> &mut Option<String> {
    match side {
        GroupSide::Left => &mut groups.left,
        GroupSide::Right => &mut groups.right,
        GroupSide::Top => &mut groups.top,
        GroupSide::Bottom => &mut groups.bottom,
    }
}

// ---------- file.exportMetrics ----------

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Metrics,
    Afm,
}

impl Format {
    fn name(self) -> &'static str {
        match self {
            Format::Metrics => "metrics",
            Format::Afm => "afm",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Format::Metrics => "tsv",
            Format::Afm => "afm",
        }
    }
}

fn export_metrics(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportMetrics", v)?;
    let font = s.font()?;
    let master = super::shared::master(&p, font)?;
    let format = match p.str("format")? {
        "metrics" => Format::Metrics,
        "afm" => Format::Afm,
        other => return Err(p.bad(format!("`format` must be metrics or afm, got `{}`", clip(other)))),
    };
    // `None`: every direction.
    let direction = match p.opt_str("direction")? {
        None => Some(Direction::Ltr),
        Some("all") => None,
        Some(name) => Some(
            Direction::from_name(name)
                .ok_or_else(|| p.bad(format!("`direction` must be \"ltr\", \"rtl\", \"vertical\" or \"all\", got \"{}\"", clip(name))))?,
        ),
    };
    if format == Format::Afm && direction != Some(Direction::Ltr) {
        return Err(p.bad("AFM holds left-to-right kerning only: leave out `direction`, or export the metrics format"));
    }
    let mut sections = Vec::new();
    let mut vertical_glyphs = None;
    let (text, glyphs, pair_count, groups) = match format {
        Format::Metrics => {
            let mut doc = metrics_text(font, direction, &master);
            if !p.bool_or("links", false)? {
                without_keys(&mut doc);
            }
            let text = kerning_text::write(&doc).map_err(|e| p.bad(e.to_string()))?;
            sections.extend(doc.sections().map(|(d, _)| d.name()));
            vertical_glyphs = direction.is_none_or(|d| d == Direction::Vertical).then_some(doc.vertical_metrics.len());
            (text, doc.metrics.len(), doc.pair_count(), doc.groups.len())
        }
        Format::Afm => {
            let doc = afm::from_master(font, &master).map_err(|e| p.bad(e.to_string()))?;
            let text = afm::write(&doc).map_err(|e| p.bad(e.to_string()))?;
            (text, doc.chars.len(), doc.pairs.len(), 0)
        }
    };
    let mut out = json!({
        "master": master,
        "format": format.name(),
        "glyphs": glyphs,
        "pairs": pair_count,
        "groups": groups,
        "bytes": text.len(),
    });
    let Some(o) = out.as_object_mut() else { return Ok(out) };
    if format == Format::Metrics {
        o.insert("direction".into(), json!(direction.map_or("all", Direction::name)));
        o.insert("directions".into(), json!(sections));
    }
    if let Some(n) = vertical_glyphs {
        o.insert("verticalGlyphs".into(), json!(n));
    }
    match output_path(&p, font, &master, format)? {
        None => {
            o.insert("text".into(), json!(text));
        }
        Some(path) => {
            write_text(&path, &text)?;
            o.insert("path".into(), json!(path.to_string_lossy()));
        }
    }
    Ok(out)
}

/// The kerning-text of one master: its pairs of `direction` and the groups facing them (from
/// the master it follows, for a linked master), and a metrics line for every glyph with a layer
/// of that master. `None` is every direction. That and vertical add the vertical metrics lines.
fn metrics_text(font: &Font, direction: Option<Direction>, master: &str) -> KerningText {
    let source = metrics_source(font, master).map_or_else(|| master.to_string(), |m| m.id.clone());
    let mut doc = match direction {
        Some(d) => kerning_text::from_master(font, d, &source),
        None => kerning_text::from_master_all(font, &source),
    };
    let with_vertical = direction.is_none_or(|d| d == Direction::Vertical);
    doc.master = font.masters.iter().find(|m| m.id == master).map(|m| m.name.clone());
    for g in font.glyphs.iter() {
        let Some(layer) = g.layer(&source) else { continue };
        let side = |field: Field| {
            let measured = spacing::glyph_metric(font, g, layer, field).ok().flatten().filter(|v| v.is_finite() && SIDEBEARING_RANGE.contains(v));
            measured.map(without_noise)
        };
        doc.metrics.push(MetricsLine {
            glyph: g.name.clone(),
            lsb: side(Field::Left),
            rsb: side(Field::Right),
            width: Some(layer.width).filter(|w| w.is_finite() && WIDTH_RANGE.contains(w)),
            left_key: shown_key(font, g, layer, Field::Left),
            right_key: shown_key(font, g, layer, Field::Right),
            width_key: shown_key(font, g, layer, Field::Width),
        });
        if with_vertical {
            doc.vertical_metrics.extend(vertical_line(font, g, layer));
        }
    }
    doc
}

/// A measured value without the noise of its subtraction: 43 for 42.99999999999994. An import takes the two for the same
/// ([`SAME_SIDEBEARING`]).
fn without_noise(v: f64) -> f64 {
    let whole = (v * 1e6).round() / 1e6;
    // No minus before a zero.
    whole + 0.0
}

/// Whether a line of `doc` gives a metrics key.
fn has_keys(doc: &KerningText) -> bool {
    doc.metrics.iter().any(|m| m.left_key.is_some() || m.right_key.is_some() || m.width_key.is_some())
        || doc
            .vertical_metrics
            .iter()
            .any(|m| m.top_key.is_some() || m.bottom_key.is_some() || m.vert_width_key.is_some() || m.vert_origin_key.is_some())
}

fn without_keys(doc: &mut KerningText) {
    for m in &mut doc.metrics {
        (m.left_key, m.right_key, m.width_key) = (None, None, None);
    }
    for m in &mut doc.vertical_metrics {
        (m.top_key, m.bottom_key, m.vert_width_key, m.vert_origin_key) = (None, None, None, None);
    }
}

/// The vertical metrics line of `layer`; `None` when neither it nor its glyph stores any.
fn vertical_line(font: &Font, g: &Glyph, layer: &Layer) -> Option<VerticalMetricsLine> {
    let [top_key, bottom_key, vert_width_key, vert_origin_key] = VERTICAL_FIELDS.map(|field| shown_key(font, g, layer, field));
    let (width, origin) = (layer.info.vert_width, layer.info.vert_origin);
    let keyed = [&top_key, &bottom_key, &vert_width_key, &vert_origin_key].into_iter().any(|k| k.is_some());
    if width.is_none() && origin.is_none() && !keyed {
        return None;
    }
    let side = |field: Field| spacing::glyph_metric(font, g, layer, field).ok().flatten().filter(|v| v.is_finite() && SIDEBEARING_RANGE.contains(v));
    Some(VerticalMetricsLine {
        glyph: g.name.clone(),
        tsb: side(Field::Top).map(without_noise),
        bsb: side(Field::Bottom).map(without_noise),
        vert_width: width.filter(|w| WIDTH_RANGE.contains(w)),
        vert_origin: origin.filter(|o| VERT_ORIGIN_RANGE.contains(o)),
        top_key,
        bottom_key,
        vert_width_key,
        vert_origin_key,
    })
}

/// The key a metrics field of `layer` shows, as the field shows it (`=H`, `==n`).
fn shown_key(font: &Font, glyph: &Glyph, layer: &Layer, field: Field) -> Option<String> {
    super::metrics_keys::shown_key(font, glyph, layer, field).map(|(_, _, shown)| shown)
}

/// Where the export goes: `path`, or `destination` joined with `fileName` and the format's
/// extension; `None` returns the text.
fn output_path(p: &Params, font: &Font, master: &str, format: Format) -> Result<Option<PathBuf>> {
    let name = p.opt_str("fileName")?;
    match (p.opt_str("path")?, p.opt_str("destination")?) {
        (Some(_), Some(_)) => Err(p.bad("give `path` or `destination`, not both")),
        (Some(path), None) => {
            if name.is_some() {
                return Err(p.bad("`fileName` goes with `destination`; `path` names the file itself"));
            }
            if path.trim().is_empty() {
                return Err(p.bad("`path` is empty"));
            }
            Ok(Some(PathBuf::from(path)))
        }
        (None, Some(dir)) => {
            let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
                Some(n) => {
                    if n.len() > MAX_FILE_NAME || n.chars().any(|c| c.is_control() || matches!(c, '/' | '\\')) || n == "." || n == ".." {
                        return Err(p.bad(format!("`fileName` must be a file name of at most {MAX_FILE_NAME} bytes without / or \\")));
                    }
                    n.to_string()
                }
                None => default_file_name(font, master),
            };
            Ok(Some(PathBuf::from(dir).join(format!("{name}.{}", format.extension()))))
        }
        (None, None) => {
            if name.is_some() {
                return Err(p.bad("`fileName` goes with `destination`"));
            }
            Ok(None)
        }
    }
}

/// `Family-Master`, with characters file systems refuse replaced by `-`.
fn default_file_name(font: &Font, master: &str) -> String {
    let style = font.masters.iter().find(|m| m.id == master).map(|m| m.name.trim()).unwrap_or_default();
    let joined = [font.family_name.trim(), style].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("-");
    let clean: String = joined
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '-' } else { c })
        .take(MAX_FILE_NAME / 4)
        .collect();
    if clean.trim().is_empty() || clean.starts_with('.') { "Metrics".to_string() } else { clean }
}

// ---------- file.importMetrics ----------

/// What an import reads from.
enum Source {
    Text(KerningText),
    Afm(Afm),
    /// A font source; `glyphs_file` for a `.glyphs` file or package, whose kerning values are
    /// not imported.
    Font {
        font: Arc<Font>,
        glyphs_file: bool,
    },
}

impl Source {
    fn name(&self) -> &'static str {
        match self {
            Source::Text(_) => "kerning-text",
            Source::Afm(_) => "afm",
            Source::Font { .. } => "font",
        }
    }

    /// What an import can take from it; `master` is the master of a font source.
    fn holds(&self, master: Option<&str>) -> Value {
        let (metrics, kerning, groups) = match self {
            Source::Text(text) => {
                (!text.metrics.is_empty() || !text.vertical_metrics.is_empty(), text.sections().next().is_some(), !text.groups.is_empty())
            }
            Source::Afm(afm) => (!afm.chars.is_empty(), afm.states_kerning || !afm.pairs.is_empty(), false),
            Source::Font { font, glyphs_file } => {
                let master = master.unwrap_or_default();
                let shown = metrics_source(font, master).map_or(master, |own| own.id.as_str());
                let kerned = Direction::ALL.into_iter().any(|direction| !pairs::stored_pairs(font, direction, shown).is_empty());
                (true, !glyphs_file && kerned, font.glyphs.iter().any(|glyph| glyph.kern_groups != KernGroups::default()))
            }
        };
        json!({ "metrics": metrics, "kerning": kerning, "groups": groups })
    }
}

/// The four ways glyph metrics are applied.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    LsbAndWidth,
    RsbAndWidth,
    BothSidebearings,
    WidthCentered,
}

impl Mode {
    const ALL: [Mode; 4] = [Mode::LsbAndWidth, Mode::RsbAndWidth, Mode::BothSidebearings, Mode::WidthCentered];

    fn name(self) -> &'static str {
        match self {
            Mode::LsbAndWidth => "lsbAndWidth",
            Mode::RsbAndWidth => "rsbAndWidth",
            Mode::BothSidebearings => "bothSidebearings",
            Mode::WidthCentered => "widthCentered",
        }
    }
}

fn mode_param(p: &Params) -> Result<Option<Mode>> {
    match p.get("importMetrics") {
        None | Some(Value::Bool(false)) | Some(Value::Null) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(Mode::LsbAndWidth)),
        Some(Value::String(s)) => Mode::ALL.into_iter().find(|m| m.name() == s).map(Some).ok_or_else(|| {
            p.bad(format!("`importMetrics` must be false, lsbAndWidth, rsbAndWidth, bothSidebearings or widthCentered, got `{}`", clip(s)))
        }),
        Some(_) => Err(p.bad("`importMetrics` must be false or a mode name")),
    }
}

fn parse_text(p: &Params, key: &str, text: &str) -> Result<Source> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if afm::sniff(text) {
        afm::read(text).map(Source::Afm).map_err(|e| p.bad(format!("`{key}` (AFM): {e}")))
    } else {
        kerning_text::read(text).map(Source::Text).map_err(|e| p.bad(format!("`{key}` (kerning-text): {e}")))
    }
}

fn font_source(font: Arc<Font>) -> Source {
    let glyphs_file = matches!(font.source.format, SourceFormat::Glyphs | SourceFormat::GlyphsPackage);
    Source::Font { font, glyphs_file }
}

/// A file by its content: text that does not open like a `.glyphs` file, a native file or a
/// designspace (`{`, `<`) is AFM when it starts with `StartFontMetrics`, else kerning-text; a
/// folder or anything else is a font source. An AFM that is not UTF-8 is Latin-1, as older ones are.
fn read_file(p: &Params, path: &str) -> Result<Source> {
    let path = std::path::Path::new(path);
    if !crate::io::is_folder(path) {
        let bytes = crate::io::read_file(path)?;
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let body = text.trim_start_matches('\u{feff}').trim_start();
            if !body.starts_with('{') && !body.starts_with('<') {
                return parse_text(p, "file", text);
            }
        } else if bytes.trim_ascii_start().starts_with(b"StartFontMetrics") {
            return parse_text(p, "file", &bytes.iter().map(|&b| char::from(b)).collect::<String>());
        }
    }
    let (font, _) = crate::io::open(path, None)?;
    Ok(font_source(Arc::new(font)))
}

fn load_source(s: &Session, p: &Params) -> Result<Source> {
    let file = p.opt_str("file")?;
    let text = p.opt_str("text")?;
    let doc = p.get("sourceDocument");
    match (file, text, doc) {
        (Some(f), None, None) => read_file(p, f),
        (None, Some(t), None) => {
            // The larger of the two formats' limits; each reader checks its own.
            if t.len() > afm::MAX_TEXT_BYTES {
                return Err(p.bad(format!("`text` is {} bytes long; at most {} are allowed", t.len(), afm::MAX_TEXT_BYTES)));
            }
            parse_text(p, "text", t)
        }
        (None, None, Some(named)) => {
            let active = s.doc()?.id;
            let doc = s.documents().get(super::shared::document_index(s, p, "sourceDocument", named)?).ok_or(EngineError::NoDocument)?;
            if doc.id == active {
                return Err(p.bad("`sourceDocument` is the document the metrics go into; pick another open document"));
            }
            Ok(font_source(doc.font.clone()))
        }
        (None, None, None) => Err(p.bad("give `file`, `text` or `sourceDocument`")),
        _ => Err(p.bad("give only one of `file`, `text` and `sourceDocument`")),
    }
}

/// The master of a font source to import from: `sourceMaster` by id, then by name, else the
/// first master.
fn source_master(p: &Params, font: &Font) -> Result<String> {
    match p.opt_str("sourceMaster")? {
        Some(want) => font
            .masters
            .iter()
            .find(|m| m.id == want)
            .or_else(|| font.masters.iter().find(|m| m.name == want))
            .map(|m| m.id.clone())
            .ok_or_else(|| p.bad(format!("the source has no master `{}`", clip(want)))),
        None => font.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad("the source has no master")),
    }
}

fn import_metrics(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.importMetrics", v)?;
    let font = s.font()?;
    let master = super::shared::editable_master(&p, font)?;
    let scope: Option<HashSet<String>> = p.opt_glyphs("glyphs", font)?.filter(|g| !g.is_empty()).map(|g| g.into_iter().collect());
    let source = load_source(s, &p)?;
    let glyphs_file = matches!(source, Source::Font { glyphs_file: true, .. });
    let kerning = p.bool_or("importKerning", !glyphs_file)?;
    if kerning && glyphs_file {
        return Err(p.bad(
            "kerning values are not imported from a .glyphs file: import its kerning groups, or copy the pairs in the Kerning window and paste them",
        ));
    }
    let groups = p.bool_or("importKerningGroups", true)?;
    let mode = mode_param(&p)?;
    let keep = p.bool_or("keepAlignedComponents", false)?;
    if !kerning && !groups && mode.is_none() {
        return Err(p.bad("nothing to import: turn on importKerning, importKerningGroups or importMetrics"));
    }
    let src_master = match &source {
        Source::Font { font, .. } => Some(source_master(&p, font)?),
        _ => {
            if p.get("sourceMaster").is_some() {
                return Err(p.bad("`sourceMaster` is for a font source; a kerning-text or AFM file holds one master"));
            }
            None
        }
    };
    let plan = if kerning { kerning_plan(&p, &source, src_master.as_deref())? } else { Vec::new() };
    let data = s.glyph_data()?;
    let out = s.edit("Import Metrics", |font| {
        let mut out = Map::new();
        out.insert("master".into(), json!(master));
        out.insert("source".into(), json!(source.name()));
        out.insert("holds".into(), source.holds(src_master.as_deref()));
        let before = font.clone();
        if groups {
            out.insert("groups".into(), import_groups(font, &source, scope.as_ref())?);
        }
        if kerning {
            out.insert("kerning".into(), import_kerning(font, &master, &plan));
        }
        if groups {
            keep_all_own_values(p.command(), font, &before, &Along::Tables(&replaced(&master, &plan)))?;
        }
        if let Some(mode) = mode {
            out.insert("metrics".into(), import_glyph_metrics(font, &data, &master, &source, src_master.as_deref(), mode, scope.as_ref(), keep)?);
        }
        Ok(out)
    })?;
    Ok(Value::Object(out))
}

fn in_scope(scope: Option<&HashSet<String>>, name: &str) -> bool {
    scope.is_none_or(|s| s.contains(name))
}

// ── Kerning ────────────────────────────────────────────────────────────────────────────────────

/// The pairs to import, by direction, at most [`afm::MAX_PAIRS`] in all from AFM and
/// [`kerning_text::MAX_PAIRS`] from anything else.
fn kerning_plan(p: &Params, source: &Source, src_master: Option<&str>) -> Result<Vec<(Direction, Vec<NewPair>)>> {
    let plan = match source {
        // A text of metrics or groups alone says nothing about kerning: the master keeps its pairs.
        Source::Text(doc) if doc.direction.is_none() && doc.pairs.is_empty() => Vec::new(),
        Source::Text(doc) => doc.sections().map(|(d, pairs)| (d, pairs.to_vec())).collect(),
        // Metrics alone leave the kerning as it is; an empty kerning section empties it.
        Source::Afm(doc) if !doc.states_kerning && doc.pairs.is_empty() => Vec::new(),
        Source::Afm(doc) => {
            let pairs = doc
                .pairs
                .iter()
                // A glyph named `@…` would be stored as a group.
                .filter(|k| !k.left.starts_with('@') && !k.right.starts_with('@'))
                .map(|k| NewPair { left: Side::Glyph(k.left.clone()), right: Side::Glyph(k.right.clone()), value: k.value })
                .collect();
            vec![(Direction::Ltr, pairs)]
        }
        Source::Font { font, .. } => {
            let master = src_master.unwrap_or_default();
            let shown = metrics_source(font, master).map_or_else(|| master.to_string(), |m| m.id.clone());
            Direction::ALL
                .into_iter()
                .map(|d| {
                    let list: Vec<NewPair> =
                        pairs::stored_pairs(font, d, &shown).iter().map(|r| NewPair { left: r.left(), right: r.right(), value: r.value }).collect();
                    (d, list)
                })
                .filter(|(_, list)| !list.is_empty())
                .collect()
        }
    };
    let total: usize = plan.iter().map(|(_, l)| l.len()).sum();
    let limit = if matches!(source, Source::Afm(_)) { afm::MAX_PAIRS } else { kerning_text::MAX_PAIRS };
    if total > limit {
        return Err(p.bad(format!("the source holds {total} pairs; one import takes at most {limit}")));
    }
    Ok(plan)
}

/// Whether `plan` replaces the pairs of a master in a direction. Those that come along with groups were made for them.
fn replaced<'a>(master: &'a str, plan: &'a [(Direction, Vec<NewPair>)]) -> impl Fn(Direction, &str) -> bool + 'a {
    move |direction, id| id == master && plan.iter().any(|(d, _)| *d == direction)
}

/// Replaces `master`'s pairs in each direction of `plan`, keeping the place of its table.
fn import_kerning(font: &mut Font, master: &str, plan: &[(Direction, Vec<NewPair>)]) -> Value {
    let mut directions = Vec::new();
    let mut imported = 0usize;
    let (mut glyphs, mut groups, mut seen) = (Vec::new(), Vec::new(), HashSet::new());
    for (direction, list) in plan {
        let table = direction.table_mut(Arc::make_mut(&mut font.kerning));
        if let Some(m) = table.0.iter_mut().find(|m| m.master == master) {
            m.firsts.clear();
        }
        if !list.is_empty() {
            let paste = pairs::plan_paste(font, *direction, master, list);
            imported += paste.added.len();
            pairs::apply_paste(direction.table_mut(Arc::make_mut(&mut font.kerning)), *direction, master, list, &paste, false);
        }
        direction.table_mut(Arc::make_mut(&mut font.kerning)).0.retain(|m| m.master != master || !m.firsts.is_empty());
        directions.push(direction.name());
        unknown_sides(font, *direction, list, &mut glyphs, &mut groups, &mut seen);
    }
    json!({ "directions": directions, "pairs": imported, "unknownGlyphs": glyphs, "unknownGroups": groups })
}

/// The glyph sides the font has no glyph for, and the group sides no glyph of the font belongs
/// to on the side facing the pair.
fn unknown_sides(
    font: &Font,
    direction: Direction,
    list: &[NewPair],
    glyphs: &mut Vec<String>,
    groups: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let mut known: HashSet<(GroupSide, &str)> = HashSet::new();
    for g in font.glyphs.iter() {
        for side in GroupSide::ALL {
            if let Some(name) = side.of(&g.kern_groups) {
                known.insert((side, name));
            }
        }
    }
    for pair in list {
        for (side, position) in [(&pair.left, Position::First), (&pair.right, Position::Second)] {
            match side {
                Side::Glyph(name) if font.glyph(name).is_none() => report(glyphs, seen, &side.command()),
                Side::Group(name) if !known.contains(&(facing(direction, position), name.as_str())) => report(groups, seen, &side.command()),
                _ => {}
            }
        }
    }
}

// ── Kerning groups ─────────────────────────────────────────────────────────────────────────────

fn import_groups(font: &mut Font, source: &Source, scope: Option<&HashSet<String>>) -> Result<Value> {
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).filter(|n| in_scope(scope, n)).collect();
    let mut changed = 0usize;
    let (mut unknown, mut seen) = (Vec::new(), HashSet::new());
    match source {
        Source::Afm(_) => {}
        Source::Text(doc) => {
            // Only the sides the file has group lines for: a file of pairs alone leaves the groups.
            let mut sides = Vec::new();
            let mut wanted: HashMap<(GroupSide, &str), &str> = HashMap::new();
            for g in &doc.groups {
                if !sides.contains(&g.side) {
                    sides.push(g.side);
                }
                for m in &g.members {
                    wanted.insert((g.side, m.as_str()), g.name.as_str());
                    if font.glyph(m).is_none() {
                        report(&mut unknown, &mut seen, m);
                    }
                }
            }
            for name in &names {
                let Some(g) = font.glyph(name) else { continue };
                let mut next = g.kern_groups.clone();
                for side in &sides {
                    *group_slot(&mut next, *side) = wanted.get(&(*side, name.as_str())).map(|s| s.to_string());
                }
                if next != g.kern_groups {
                    font.glyph_mut(name)?.kern_groups = next;
                    changed += 1;
                }
            }
        }
        Source::Font { font: from, .. } => {
            let other = groups_from(font, from).filter(|(name, _)| in_scope(scope, name));
            let other: Vec<(String, KernGroups)> = other.map(|(name, groups)| (name.to_string(), groups.clone())).collect();
            for (name, groups) in other {
                font.glyph_mut(&name)?.kern_groups = groups;
                changed += 1;
            }
        }
    }
    Ok(json!({ "glyphs": changed, "unknownGlyphs": unknown }))
}

/// The glyphs of `font` whose kerning groups are not those of the glyph of the same name in `from`, each with the groups it
/// gets when they are copied from there.
pub fn groups_from<'a>(font: &'a Font, from: &'a Font) -> impl Iterator<Item = (&'a str, &'a KernGroups)> {
    font.glyphs.iter().filter_map(|g| {
        let theirs = &from.glyph(&g.name)?.kern_groups;
        (*theirs != g.kern_groups).then_some((g.name.as_str(), theirs))
    })
}

// ── Glyph metrics ──────────────────────────────────────────────────────────────────────────────

/// One glyph's metrics as the source gives them; `keys` (left, right, width) only from
/// kerning-text.
struct Wanted<'a> {
    glyph: &'a str,
    lsb: Option<f64>,
    rsb: Option<f64>,
    width: Option<f64>,
    keys: Option<[Option<&'a str>; 3]>,
}

/// The sidebearings and widths a font has in `master`, measured as those of the receiving font are. A glyph without a
/// drawing gives its width alone.
fn font_metrics<'a>(font: &'a Font, master: &str) -> Vec<Wanted<'a>> {
    let shown = metrics_source(font, master).map_or(master, |own| own.id.as_str());
    font.glyphs
        .iter()
        .filter_map(|g| {
            let layer = g.layers.iter().find(|l| l.id == shown)?;
            let side = |field| spacing::glyph_metric(font, g, layer, field).ok().flatten();
            Some(Wanted { glyph: g.name.as_str(), lsb: side(Field::Left), rsb: side(Field::Right), width: Some(layer.width), keys: None })
        })
        .collect()
}

const KEY_FIELDS: [Field; 3] = [Field::Left, Field::Right, Field::Width];

/// The fields of a vertical metrics line's keys, in its order.
const VERTICAL_FIELDS: [Field; 4] = [Field::Top, Field::Bottom, Field::VertWidth, Field::VertOrigin];

/// What the line's sidebearing may differ from the measured one by and still be the same.
const SAME_SIDEBEARING: f64 = 1e-6;

/// The shift of the layer's contents and its new width for one glyph: `lsb`, `rsb` and `width`
/// are the layer's now (`None` sidebearings: an empty layer).
fn plan_glyph(mode: Mode, want: &Wanted, lsb: Option<f64>, rsb: Option<f64>, width: f64) -> (f64, f64) {
    let outline = lsb.zip(rsb).map(|(l, r)| width - l - r);
    match mode {
        Mode::LsbAndWidth => {
            let dx = match (want.lsb, lsb) {
                (Some(target), Some(now)) => target - now,
                _ => 0.0,
            };
            (dx, want.width.unwrap_or(width + dx))
        }
        Mode::RsbAndWidth => {
            let w = want.width.unwrap_or(width);
            let dx = match (want.rsb, lsb, outline) {
                (Some(target), Some(l), Some(e)) => w - e - target - l,
                _ => 0.0,
            };
            (dx, w)
        }
        Mode::BothSidebearings => match (want.lsb, want.rsb, lsb, outline) {
            (Some(tl), Some(tr), Some(l), Some(e)) => (tl - l, tl + e + tr),
            _ => (0.0, if outline.is_none() { want.width.unwrap_or(width) } else { width }),
        },
        Mode::WidthCentered => {
            let w = want.width.unwrap_or(width);
            let dx = match (lsb, outline) {
                (Some(l), Some(e)) => round_half_up((w - e) / 2.0) - l,
                _ => 0.0,
            };
            (dx, w)
        }
    }
}

/// Applies the metrics `source` gives to layer `master` of each glyph. A composite aligned
/// automatically (`import.metricsBreaksAutoAlignment`) is first aligned with its new bases and the
/// file's keys; values that differ from that switch its components' alignment off, unless `keep`
/// (Keep Aligned Components), which leaves the glyph as it was. A locked glyph is skipped.
fn import_glyph_metrics(
    font: &mut Font,
    data: &GlyphData,
    master: &str,
    source: &Source,
    src_master: Option<&str>,
    mode: Mode,
    scope: Option<&HashSet<String>>,
    keep: bool,
) -> Result<Value> {
    let gives_keys = matches!(source, Source::Text(doc) if has_keys(doc));
    let wanted: Vec<Wanted> = match source {
        Source::Text(doc) => doc
            .metrics
            .iter()
            .map(|m| Wanted {
                glyph: &m.glyph,
                lsb: m.lsb,
                rsb: m.rsb,
                width: m.width,
                keys: gives_keys.then(|| [m.left_key.as_deref(), m.right_key.as_deref(), m.width_key.as_deref()]),
            })
            .collect(),
        Source::Afm(doc) => doc
            .chars
            .iter()
            .map(|c| {
                let sb = c.sidebearings();
                Wanted { glyph: &c.name, lsb: sb.map(|s| s.0), rsb: sb.map(|s| s.1), width: Some(c.width), keys: None }
            })
            .collect(),
        Source::Font { font, .. } => font_metrics(font, src_master.unwrap_or_default()),
    };
    let (mut unknown, mut seen) = (Vec::new(), HashSet::new());
    let mut skipped: Vec<Value> = Vec::new();
    let mut bad_keys: Vec<Value> = Vec::new();
    let (mut applied, mut keys_set) = (0usize, 0usize);
    // Composites measure their components, so their bases take their metrics first, and a
    // composite of composites comes after the composites it shows. A glyph listed twice takes
    // its last line.
    let mut last: HashMap<&str, &Wanted> = HashMap::new();
    let mut locked: HashSet<&str> = HashSet::new();
    let mut slots: Vec<spacing::Slot> = Vec::new();
    for want in &wanted {
        if !in_scope(scope, want.glyph) {
            continue;
        }
        if font.glyph(want.glyph).is_none() {
            report(&mut unknown, &mut seen, want.glyph);
            continue;
        }
        if font.glyph(want.glyph).is_some_and(|g| g.info.locked) {
            if locked.insert(want.glyph) {
                skip(&mut skipped, want.glyph, LOCKED.into());
            }
            continue;
        }
        if last.insert(want.glyph, want).is_none() {
            slots.push(spacing::Slot { glyph: want.glyph.to_string(), layer: master.to_string(), field: Field::Left });
        }
    }
    let afm_source = matches!(source, Source::Afm(_));
    let before = Font::clone(font);
    let mut unaligned: Vec<String> = Vec::new();
    for slot in spacing::update_order(font, data, &slots) {
        let Some(&want) = last.get(slot.glyph.as_str()) else { continue };
        let Some(g) = font.glyph(want.glyph) else { continue };
        let Some(layer) = g.layers.iter().find(|l| l.id == master) else {
            skip(&mut skipped, want.glyph, "the glyph has no layer for this master".into());
            continue;
        };
        // The keys: what each field gets (`Some(None)`: no key) and the key it shows now.
        let keys = match &want.keys {
            Some(texts) => key_plan(font, g, layer, KEY_FIELDS.into_iter().zip(texts.iter().copied()), &mut bad_keys),
            None => Vec::new(),
        };
        // A composite aligned automatically is compared with what alignment gives it once its
        // bases have their new metrics and its own keys are in (an offset key changes it).
        let original = g.clone();
        let aligned = spacing::derives_metrics(font, data, g, layer);
        if aligned {
            {
                let mut gm = font.glyph_mut(want.glyph)?;
                set_keys(&mut gm, master, &keys);
            }
            if let Some(realigned) = realigned(font, data, want.glyph, master)
                && let Some(l) = font.glyph_mut(want.glyph)?.layers.iter_mut().find(|l| l.id == master)
            {
                *l = realigned;
            }
        }
        let Some(g) = font.glyph(want.glyph) else { continue };
        let Some(layer) = g.layers.iter().find(|l| l.id == master) else { continue };
        // An AFM box is the upright outline's, as export writes it; the other sources give
        // sidebearings as measured, slanted back in an italic master.
        let measured = if afm_source {
            spacing::measure::upright_bounds(font, layer).map(|b| (b.map(|b| b.x0), b.map(|b| layer.width - b.x1)))
        } else {
            spacing::glyph_metric(font, g, layer, Field::Left).and_then(|l| Ok((l, spacing::glyph_metric(font, g, layer, Field::Right)?)))
        };
        let (lsb, rsb) = match measured {
            Ok(v) => v,
            Err(e) => {
                if aligned {
                    restore(font, &original)?;
                }
                skip(&mut skipped, want.glyph, e.to_string());
                continue;
            }
        };
        let (dx, width) = plan_glyph(mode, want, lsb, rsb, layer.width);
        let dx = if dx.abs() < SAME_SIDEBEARING { 0.0 } else { dx };
        let width = if (width - layer.width).abs() < SAME_SIDEBEARING { layer.width } else { width };
        if aligned {
            // Values that round to the derived ones leave alignment on.
            if dx.abs() < 0.5 && (width - layer.width).abs() < 0.5 {
                keys_set += keys.len();
                applied += 1;
                continue;
            }
            if keep {
                restore(font, &original)?;
                skip(&mut skipped, want.glyph, "the glyph is aligned automatically and Keep Aligned Components keeps its derived metrics".into());
                continue;
            }
        }
        if !WIDTH_RANGE.contains(&width) {
            if aligned {
                restore(font, &original)?;
            }
            skip(&mut skipped, want.glyph, format!("the width would be {width}, outside 0 to 65535"));
            continue;
        }
        let mut gm = font.glyph_mut(want.glyph)?;
        let Some(l) = gm.layers.iter_mut().find(|l| l.id == master) else { continue };
        let before = l.width + dx;
        if let Err(e) = super::shared::shift_with_right_edge(l, dx) {
            drop(gm);
            if aligned {
                restore(font, &original)?;
            }
            skip(&mut skipped, want.glyph, e);
            continue;
        }
        l.width = width;
        follow_width(l, before);
        if let Err(e) = super::shared::move_color_layers(&mut gm, master, dx, true) {
            drop(gm);
            restore(font, &original)?;
            skip(&mut skipped, want.glyph, e);
            continue;
        }
        let Some(l) = gm.layers.iter_mut().find(|l| l.id == master) else { continue };
        if aligned {
            // The imported values hold only with the layer's components placed by hand.
            for shape in &mut l.shapes {
                if let Shape::Component(c) = shape
                    && c.info.alignment != Alignment::Disabled
                {
                    c.info.alignment = Alignment::Disabled;
                }
            }
            unaligned.push(want.glyph.to_string());
        } else {
            set_keys(&mut gm, master, &keys);
        }
        keys_set += keys.len();
        applied += 1;
    }
    let mut vertical = 0usize;
    if let Source::Text(doc) = source {
        // After the horizontal metrics. No glyph's vertical box depends on another's, so the order
        // of the lines does not matter; a glyph listed twice takes its last line.
        let last: HashMap<&str, &VerticalMetricsLine> = doc.vertical_metrics.iter().map(|m| (m.glyph.as_str(), m)).collect();
        for want in &doc.vertical_metrics {
            if !in_scope(scope, &want.glyph) || !last.get(want.glyph.as_str()).is_some_and(|l| std::ptr::eq(*l, want)) {
                continue;
            }
            let Some(g) = font.glyph(&want.glyph) else {
                report(&mut unknown, &mut seen, &want.glyph);
                continue;
            };
            if g.info.locked {
                if locked.insert(want.glyph.as_str()) {
                    skip(&mut skipped, &want.glyph, LOCKED.into());
                }
                continue;
            }
            let Some(layer) = g.layers.iter().find(|l| l.id == master) else {
                skip(&mut skipped, &want.glyph, "the glyph has no layer for this master".into());
                continue;
            };
            let (origin, width) = match vertical_box(font, g, layer, want) {
                Ok(v) => v,
                Err(e) => {
                    skip(&mut skipped, &want.glyph, e);
                    continue;
                }
            };
            let texts = [&want.top_key, &want.bottom_key, &want.vert_width_key, &want.vert_origin_key].map(|k| k.as_deref());
            let keys = if gives_keys { key_plan(font, g, layer, VERTICAL_FIELDS.into_iter().zip(texts), &mut bad_keys) } else { Vec::new() };
            let mut gm = font.glyph_mut(&want.glyph)?;
            let Some(l) = gm.layers.iter_mut().find(|l| l.id == master) else { continue };
            if l.info.vert_origin != origin {
                l.info.vert_origin = origin;
            }
            if l.info.vert_width != width {
                l.info.vert_width = width;
            }
            set_keys(&mut gm, master, &keys);
            keys_set += keys.len();
            vertical += 1;
        }
    }
    let unlinked = if gives_keys {
        Vec::new()
    } else {
        let mut imported: HashSet<&str> = last.keys().copied().collect();
        if let Source::Text(doc) = source {
            imported.extend(doc.vertical_metrics.iter().map(|m| m.glyph.as_str()).filter(|name| in_scope(scope, name)));
        }
        drop_broken_links(font, data, &before, master, &imported, &unaligned)?
    };
    Ok(json!({
        "mode": mode.name(),
        "glyphs": applied,
        "verticalGlyphs": vertical,
        "keys": keys_set,
        "skipped": skipped,
        "unaligned": unaligned,
        "unlinked": unlinked,
        "unknownGlyphs": unknown,
        "badKeys": bad_keys,
    }))
}

/// Removes the keys on layer `master` of the glyphs of `imported` that no longer give the layer's metric, where they did in `before` or the metric is
/// another one than there, and all keys of the glyphs of `unaligned`, which counted from the alignment. Returns the names
/// of the glyphs that lost one.
fn drop_broken_links(
    font: &mut Font,
    data: &GlyphData,
    before: &Font,
    master: &str,
    imported: &HashSet<&str>,
    unaligned: &[String],
) -> Result<Vec<String>> {
    let unaligned: HashSet<&str> = unaligned.iter().map(String::as_str).collect();
    let mut broken: Vec<(String, Vec<KeyPlan>)> = Vec::new();
    for g in font.glyphs.iter().filter(|g| imported.contains(g.name.as_str()) && !g.info.locked) {
        let Some(layer) = g.layers.iter().find(|l| l.id == master) else { continue };
        let was = before.glyph(&g.name).and_then(|g| Some((g, g.layers.iter().find(|l| l.id == master)?)));
        let mut keys: Vec<KeyPlan> = Vec::new();
        for field in KEY_FIELDS.into_iter().chain(VERTICAL_FIELDS) {
            let Some((scope, _)) = spacing::effective_key(g, layer, field) else { continue };
            let goes = if unaligned.contains(g.name.as_str()) {
                KEY_FIELDS.contains(&field)
            } else {
                let value = |font: &Font, g: &Glyph, layer: &Layer| spacing::glyph_metric(font, g, layer, field).ok().flatten();
                let held = || {
                    was.is_none_or(|(old, old_layer)| {
                        let same = match (value(before, old, old_layer), value(font, g, layer)) {
                            (Some(a), Some(b)) => (a - b).abs() < SAME_SIDEBEARING,
                            (a, b) => a == b,
                        };
                        !same || spacing::in_sync_with(before, data, None, old, old_layer, field) == Some(true)
                    })
                };
                spacing::in_sync_with(font, data, None, g, layer, field) == Some(false) && held()
            };
            if goes {
                keys.push((field, None, Some(scope)));
            }
        }
        if !keys.is_empty() {
            broken.push((g.name.to_string(), keys));
        }
    }
    for (name, keys) in &broken {
        set_keys(&mut *font.glyph_mut(name)?, master, keys);
    }
    Ok(broken.into_iter().map(|(name, _)| name).collect())
}

fn skip(skipped: &mut Vec<Value>, glyph: &str, reason: String) {
    if skipped.len() < MAX_REPORTED {
        skipped.push(json!({ "glyph": glyph, "reason": reason }));
    }
}

/// What each field's key text (`None`: no key) does to `layer` of `g`. A text that is no key goes
/// to `bad_keys` and leaves its field's key alone.
fn key_plan<'a>(
    font: &Font,
    g: &Glyph,
    layer: &Layer,
    texts: impl Iterator<Item = (Field, Option<&'a str>)>,
    bad_keys: &mut Vec<Value>,
) -> Vec<KeyPlan> {
    let mut keys: Vec<KeyPlan> = Vec::new();
    for (field, text) in texts {
        let shown = spacing::effective_key(g, layer, field).map(|(scope, _)| scope);
        let new = match text {
            None => None,
            Some(t) => match spacing::parse_field(t, field, |n| font.glyph(n).is_some()) {
                Ok(Entry::Key(k)) => Some((k.scope, k.stored())),
                Ok(Entry::Number(_)) => None,
                Err(e) => {
                    if bad_keys.len() < MAX_REPORTED {
                        bad_keys.push(json!({ "glyph": g.name, "field": field.name(), "key": clip(t), "error": e.to_string() }));
                    }
                    continue;
                }
            },
        };
        keys.push((field, new, shown));
    }
    keys
}

/// The vertical origin and vertical width `layer` gets from `want`: those the line gives; for an
/// empty one, none of its own when the line's TSB (for the origin) or BSB (for the width) holds
/// that way or is empty too, else the value that gives that sidebearing. An empty layer has no
/// sidebearings to bring into place.
fn vertical_box(font: &Font, glyph: &Glyph, layer: &Layer, want: &VerticalMetricsLine) -> std::result::Result<(Option<f64>, Option<f64>), String> {
    let mut l = layer.clone();
    l.info.vert_origin = want.vert_origin;
    l.info.vert_width = want.vert_width;
    let metric = |l: &Layer, field: Field| spacing::glyph_metric(font, glyph, l, field).map_err(|e| e.to_string());
    if want.vert_origin.is_none()
        && let Some(target) = want.tsb
        && let Some(now) = metric(&l, Field::Top)?
        && (target - now).abs() > SAME_SIDEBEARING
    {
        // The origin is measured down from the ascender: a larger TSB is a higher top.
        let origin = now - target;
        if !VERT_ORIGIN_RANGE.contains(&origin) {
            return Err(format!("the vertical origin would be {origin}, outside {} to {}", VERT_ORIGIN_RANGE.start(), VERT_ORIGIN_RANGE.end()));
        }
        l.info.vert_origin = Some(origin);
    }
    if want.vert_width.is_none()
        && let Some(target) = want.bsb
        && let Some(now) = metric(&l, Field::Bottom)?
        && (target - now).abs() > SAME_SIDEBEARING
    {
        let width = metric(&l, Field::VertWidth)?.unwrap_or_default() + target - now;
        if !WIDTH_RANGE.contains(&width) {
            return Err(format!("the vertical width would be {width}, outside {} to {}", WIDTH_RANGE.start(), WIDTH_RANGE.end()));
        }
        l.info.vert_width = Some(width);
    }
    Ok((l.info.vert_origin, l.info.vert_width))
}

/// Stores the keys of `keys` on `glyph` and its layer `master`: a field's new key where it was
/// typed for (a glyph-wide key drops the layer's own, which would hide it), or no key, which
/// removes the key the field showed.
fn set_keys(glyph: &mut Glyph, master: &str, keys: &[KeyPlan]) {
    let Some(l) = glyph.layers.iter_mut().find(|l| l.id == master) else { return };
    for (field, new, shown) in keys {
        match new {
            Some((Scope::Local, stored)) => *key_slot(&mut l.info.metrics_keys, *field) = Some(stored.clone()),
            Some((Scope::Glyph, stored)) => {
                if *shown == Some(Scope::Local) {
                    *key_slot(&mut l.info.metrics_keys, *field) = None;
                }
                *key_slot(&mut glyph.info.metrics_keys, *field) = Some(stored.clone());
            }
            None => match shown {
                Some(Scope::Local) => *key_slot(&mut l.info.metrics_keys, *field) = None,
                Some(Scope::Glyph) => *key_slot(&mut glyph.info.metrics_keys, *field) = None,
                None => {}
            },
        }
    }
}

/// Puts glyph `original` back as it was before this import touched it.
fn restore(font: &mut Font, original: &Arc<Glyph>) -> Result<()> {
    let mut gm = font.glyph_mut(&original.name)?;
    let g: &mut Glyph = &mut gm;
    *g = Glyph::clone(original);
    Ok(())
}

// ---------- metrics.importKerning ----------

fn import_kerning_features(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("metrics.importKerning", v)?;
    match p.opt_str("format")? {
        None | Some("fea-kern") => {}
        Some(other) => return Err(p.bad(format!("`format` must be fea-kern, got `{}`", clip(other)))),
    }
    let font = s.font()?;
    let master = super::shared::editable_master(&p, font)?;
    let groups = p.bool_or("importKerningGroups", true)?;
    let doc = match (p.opt_str("path")?, p.opt_str("text")?) {
        (Some(path), None) => read_feature_file(&p, path)?,
        (None, Some(text)) => fea_kern::read(text).map_err(|e| p.bad(format!("`text`: {e}")))?,
        (None, None) => return Err(p.bad("give `path` or `text`")),
        _ => return Err(p.bad("give only one of `path` and `text`")),
    };
    let plan: Vec<(Direction, Vec<NewPair>)> = [(Direction::Ltr, &doc.ltr), (Direction::Rtl, &doc.rtl), (Direction::Vertical, &doc.vertical)]
        .into_iter()
        .filter(|(_, l)| !l.is_empty())
        .map(|(d, l)| (d, l.clone()))
        .collect();
    if plan.is_empty() && !(groups && !doc.groups.is_empty()) {
        return Err(p.bad("the feature code holds no kerning rules this command reads"));
    }
    let out = s.edit("Import Kerning from Feature Code", |font| {
        let mut out = Map::new();
        out.insert("master".into(), json!(master));
        out.insert("format".into(), json!("fea-kern"));
        let before = font.clone();
        if groups {
            out.insert("groups".into(), import_feature_groups(font, &doc.groups)?);
        }
        out.insert("kerning".into(), import_kerning(font, &master, &plan));
        if groups {
            keep_all_own_values(p.command(), font, &before, &Along::Tables(&replaced(&master, &plan)))?;
        }
        out.insert("skipped".into(), json!(doc.skipped));
        Ok(out)
    })?;
    Ok(Value::Object(out))
}

#[cfg(not(target_arch = "wasm32"))]
fn read_feature_file(p: &Params, path: &str) -> Result<fea_kern::FeaKern> {
    let bytes = crate::io::read_file(std::path::Path::new(path))?;
    let text = std::str::from_utf8(&bytes).map_err(|_| p.bad("`path` is not UTF-8 text"))?;
    fea_kern::read(text).map_err(|e| p.bad(format!("`path`: {e}")))
}

#[cfg(target_arch = "wasm32")]
fn read_feature_file(_: &Params, _: &str) -> Result<fea_kern::FeaKern> {
    Err(EngineError::Unsupported("reading a file by path in the browser; pass the file's contents as `text`".into()))
}

/// Sets each listed glyph's group on the side of its class; the first class of a side wins for a
/// glyph in several, and glyphs no class lists keep their groups.
fn import_feature_groups(font: &mut Font, lines: &[kerning_text::GroupLine]) -> Result<Value> {
    let mut wanted: HashMap<(GroupSide, &str), &str> = HashMap::new();
    let (mut unknown, mut seen) = (Vec::new(), HashSet::new());
    let mut overlaps = 0usize;
    for g in lines {
        for m in &g.members {
            if font.glyph(m).is_none() {
                report(&mut unknown, &mut seen, m);
            } else if let std::collections::hash_map::Entry::Vacant(e) = wanted.entry((g.side, m.as_str())) {
                e.insert(g.name.as_str());
            } else {
                overlaps += 1;
            }
        }
    }
    let names: Vec<String> = font.glyphs.iter().map(|g| g.name.clone()).collect();
    let mut changed = 0usize;
    for name in &names {
        let Some(g) = font.glyph(name) else { continue };
        let mut next = g.kern_groups.clone();
        for side in GroupSide::ALL {
            if let Some(group) = wanted.get(&(side, name.as_str())) {
                *group_slot(&mut next, side) = Some(group.to_string());
            }
        }
        if next != g.kern_groups {
            font.glyph_mut(name)?.kern_groups = next;
            changed += 1;
        }
    }
    Ok(json!({ "glyphs": changed, "unknownGlyphs": unknown, "overlaps": overlaps }))
}
