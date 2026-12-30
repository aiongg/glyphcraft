//! `font.proof` (M12.35, M12.36, M12.78, M12.79; `glyphcraft_proof`).
//!
//! Whole-file commands follow [`super::file_io`]: paths in, the input never changed, the output
//! written atomically, a refusal on the web. Every proof is made in memory before the first file
//! is written, so a failure leaves nothing behind. The command changes no document, so it is not
//! journalled: replaying a session does not write proofs again.
//!
//! Built: every layout as PDF (one file) and SVG (one file per page), with `metrics`, `baseline`,
//! `hintGroups`, `black`, `show`, `hide`, `header`, `settings` and `panels`; `features` and
//! `sort: "lookup"` for the features layout; and the HTML specimen (any layout; it embeds the
//! font as WOFF2). `compare` makes one proof of all the fonts, named after the first. The other
//! options refuse with a message when the layout cannot use them. `listSettings` returns the drawing
//! settings instead of making a proof.
//!
//! `fonts` may name compiled fonts, Type 1 fonts, bare CFF tables and sources
//! ([`super::proof_input`]); a source is compiled as the document is.
//!
//! With `document` the proof shows the active document (M13.67): the master or instance compiled
//! in memory with TrueType outlines, without the layout tables for the layouts that read none.
//! The last build is kept, so a second proof of an unchanged document does not compile again.
//! Without `output` or `outputDir` the PDF or HTML file comes back as `dataBase64`. With `color` its PDF shows the
//! letters in their colors ([`super::proof_color`]). The layout `placed` prints pages the caller set
//! ([`super::proof_placed`]).

pub use glyphcraft_engine_base::cmd::proof::*;

pub use super::proof_placed::{MAX_PLACED, MAX_PLACED_SHEETS};

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_engine_base::cmd::view_export::segments;
use glyphcraft_model::Target;
use glyphcraft_proof::{
    GlyphDrawing, GlyphPage, GlyphSort, GlyphStems, Metrics, Panel, ProofFormat, ProofOptions, Selection, SettingValue, Sheet, Stem,
};
use serde_json::{Value, json};

use super::file_io::{self, InputKind, OutputRequest};
use super::glyph_selector::{Lists, Roster, Rules, wants_cids, wants_codes};
use super::proof_input::{self, Env, Read};
use super::proof_placed;
use super::*;
use crate::EngineError;
use crate::params::Params;

/// Most fonts one call proofs.
const MAX_FONTS: usize = 256;
/// Default glyphs per page of the palette layout, as the reference's overview proof.
const PALETTE_GLYPHS_PER_PAGE: usize = 156;
/// Default glyphs per page of the palette with outline pages, as the reference's linked palette.
const LINKED_GLYPHS_PER_PAGE: usize = 320;
/// Most hint-replacement groups `hintGroups` names (the charstring limit of stems).
const MAX_HINT_GROUPS: usize = 96;
/// Most drawing settings one call sets, in all and per panel.
const MAX_SETTINGS: usize = 256;
/// Default waterfall sizes, as the reference's waterfall proof.
const WATERFALL_SIZES: [f64; 12] = [36.0, 24.0, 20.0, 18.0, 16.0, 14.0, 12.0, 10.0, 9.0, 8.0, 7.0, 6.0];
/// The layouts that print numbers in `units`.
const UNIT_LAYOUTS: &[&str] = &["boxes", "hints", "digi", "synopsis", "vorg"];
/// Largest file `cidLayout` reads, in bytes, and most glyph items it holds.
const MAX_CID_LAYOUT: usize = 4 << 20;
/// Largest `units` value.
const MAX_UNITS: f64 = 100_000.0;
/// The layouts drawn in tiles, which read `metrics` and `baseline`.
const TILE_LAYOUTS: &[&str] = &["boxes", "hints", "digi"];
/// The layouts whose drawing elements `show` and `hide` switch.
const ELEMENT_LAYOUTS: &[&str] = &["boxes", "hints", "digi", "compare", "synopsis", "features", "cmap", "vorg", "text"];
/// Most elements `show` or `hide` names, and most feature tags of `features`.
const MAX_NAMES: usize = 256;
/// Most segments of the drawings one proof shows.
const MAX_DRAWN_SEGMENTS: usize = 2_000_000;
/// Longest `labelFont`.
const MAX_LABEL_FONT: usize = 16 << 20;
/// The layouts that read the layout tables (kerning or feature rules).
const SHAPED_LAYOUTS: &[&str] = &["waterfall", "text", "features", "feature-samples"];
const LAYOUTS: &[&str] = &[
    "palette",
    "outline",
    "palette+outline",
    "digi",
    "boxes",
    "hints",
    "waterfall",
    "compare",
    "synopsis",
    "features",
    "cmap",
    "vorg",
    "text",
    "feature-samples",
    "pair",
    "zones",
    "placed",
];

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.proof",
        "Make Proof Sheet",
        [],
        None,
        "{fonts: [path] (or document: true), document?: bool, master?: id|name, instance?: name, face?: int|name, layout: \"palette\"|\"outline\"|\"palette+outline\"|\"digi\"|\"boxes\"|\"hints\"|\"waterfall\"|\"compare\"|\"synopsis\"|\"features\"|\"cmap\"|\"vorg\"|\"text\"|\"feature-samples\"|\"pair\"|\"zones\"|\"placed\", format?: \"pdf\"|\"svg\"|\"html\", output?: path, outputDir?: path, noClobber?: bool, listSettings?: bool, glyphs?: selector, excludeGlyphs?: selector, glyphsPerPage?: int, size?: number, sizes?: [number], sort?: \"gid\"|\"name\"|\"unicode\"|\"lookup\", text?: string, features?: [tag]|\"*\", location?: {axis: number}, metrics?: \"h\"|\"v\"|\"both\", vertical?: bool, baseline?: number|\"BASE\", show?: [string], hide?: [string], pointLabels?: [\"index\"|\"type\"|\"position\"], hintGroups?: [int], panels?: [{index: int, show?: [string], hide?: [string], settings?: object}], cidLayout?: path, errorLog?: path, glyphNotes?: path, perSubtable?: bool, codes?: \"hex\"|\"decimal\", fitBbox?: [l, b, r, t], scale?: {x: number, y?: number}, units?: \"font\"|1000, precision?: int, glyphPage?: {filled?: bool, nodes?: bool, coordinates?: bool, anchors?: bool, metrics?: bool, names?: bool, drawn?: bool}, paltInKern?: bool, textFeatures?: [string], language?: string, runs?: [{text: string, size?: number, features?: [string], language?: string, font?: string, columns?: int}], labelFont?: base64, oneLine?: bool, placed?: {styles: [{master: id|name}|{location: [number]}], sheets: [{lines: [{style?: int, size: number, at: [x, y], middle?: bool, glyphs: [name], offsets: [number], raised?: [number]}], labels?: [{text: string (or widthOf: line, for the advance width of that line's first glyph), size: number, at: [x, y], middle?: bool}], boxes?: [[x, y, w, h]]}], filled?: bool (default true: black letters; false: a light fill and a thin contour), nodes?: bool (the nodes and handles of the letters), guides?: bool (their own guides and those of their master)}, black?: bool, color?: bool, header?: bool, foot?: string (a line at the foot of each page in place of the title line: this text and the page number), pageSize?: [w, h], margins?: [t, r, b, l], settings?: {name: value}, preset?: \"print\", paper?: \"letter\"|\"a4\"|\"a3\", landscape?: bool, pointSize?: number, selected?: [name]} proof sheets of compiled fonts, Type 1 fonts, bare CFF tables and sources, written next to each input as NAME.proof.svg (NAME.proof-001.svg … for several pages), .html or .pdf; format defaults to pdf; a selector is a glyph list as font.listGlyphs reads it, where a-b is also a range of two names; the HTML specimen embeds the font as WOFF2 and shows sample text, a waterfall, the character set, feature switches and axis stops; every layout is built as PDF and SVG, and HTML; compare makes one proof of every font, named after the first; metrics and baseline apply to boxes, hints and digi, hintGroups to hints, panels to digi, features (tags, or \"*\" for all; default all) and sort lookup to features; show and hide take drawing elements (em-box, bbox, advance, baseline, zones, hhints, vhints, points, handles, point-labels, contour-labels, center-marks, name, numeric-labels, sidebearings, hint-counts, path-counts, filled-thumbnail) for every layout but palette, outline, palette+outline and waterfall; header false leaves out the title line of each page; baseline \"BASE\" reads the em-box bottom from the font's BASE table; glyphPage (the outline layout, PDF and SVG) switches the parts of each page: filled (default false) the glyph filled, nodes (true) points and handles, coordinates (true) the numbers beside points, anchors (true) anchors with their names, metrics (true) the lines of the heights and sides, names (true) the name and measures under the glyph with its small copy, and drawn (false; document only) shows the drawing of a master in place of the compiled outline, which is where the anchors come from (an instance keeps the compiled outlines and has no anchors), textFeatures (tag, -tag to turn off, tag=n for alternate n) and language (BCP 47) shape the waterfall and text layouts (ligatures, alternates, marks and mixed-direction text are shaped; a line the shaper refuses is set by character with pair kerning), runs (instead of text) set text runs with their own size, features, language and font (the title of an open document, set from its default master, or the path of a compiled font; at most 8 fonts) on one flowing line set, and the text layout breaks lines at spaces and the other line break opportunities of UAX #14, cutting a word wider than the line anywhere, vertical and paltInKern (default true) apply to the text layout, units (\"font\" or units per em) to boxes, hints, digi, synopsis and vorg, fitBbox to outline and palette+outline, precision (decimal places of the path data, 0 to 6, default 3) to SVG proofs of every layout but waterfall, scale ({x, y?}) to every layout but waterfall and hints, margins ([top, right, bottom, left] points) and pointLabels (index, type, position) to PDF and SVG, cidLayout (a file with one page per line of glyph names, CIDs and CID ranges) to PDF and SVG of font files, errorLog (a file) leaves out glyphs the font lacks and lists them, adding errorLog and skipped to the result; settings take the names listSettings returns, with a number, true/false or [r, g, b] (parts from 0 to 1); document true proofs the active document instead of files: its master, or its static instance (by name, #n for an unnamed one), compiled in memory (default the default master), glyphs named as in the document, color true (PDF only, not with black) shows its filled glyphs in the colors of their color layers with the first palette, opaque plain colors as outlines and everything else as pictures of 300 pixels per inch, and without output or outputDir the PDF or HTML file is returned; a source file in fonts is compiled the same way, takes master, instance or location (not two of them), and its glyphs are selected by the names of the source; face is a number or a full or PostScript name of a face of a collection; glyphNotes (digi; a file of lines `glyph words x,y …`) prints the words under their glyph and marks the points on its left copy; perSubtable lists each cmap subtable on its own and codes picks hexadecimal (default) or decimal code points in the cmap layout; preset \"print\" makes the print dialog's pages of the document (document, format pdf, header on): layout is fontChart, glyphPerPage, glyphWaterfall or sampleText (default fontChart), glyphs a list of names, \"selected\" (the names of `selected`) or \"all\" (default: the selection for glyphPerPage and glyphWaterfall when `selected` has names, else every glyph), text the waterfall's and sample's text (default the characters of the named glyphs), pointSize 4 to 720 the sample's size (default 24), paper letter (default), a4 or a3, landscape, header, color, and master or instance (not both); layout \"placed\" (PDF of `document`, or with format svg one file for each sheet, cropped to its letters and without labels, boxes and foot; with placed, pageSize and color only) prints sheets whose lines are broken already: places are points from the top left of the sheet, at is the left end of a line's baseline (its middle with middle), offsets and raised say how far right and up of it each glyph has its origin, in font units, style is the place in styles (a master, or a location between masters in design coordinates, one per axis; default 0), labels are gray text in Helvetica, boxes gray frames, and a glyph without a drawing in its style leaves a frame; at most 1,000 styles, 500 sheets, and 250,000 glyphs, labels and boxes together → {proofs: [{font, format, layout, pages, files: [path], missing: [character] (those of `text` and `runs` that the font lacks, printed as .notdef; at most 200), dataBase64?}], warnings?: [string] (the glyphs preset \"print\" leaves out of a waterfall: those without a character, and those past 16,384 bytes of text)}, or with listSettings {settings: [{name, default, about}]}",
        always,
        proof
    ).files(const { &[FileParam::read("fonts"), FileParam::read("runs[].font").document(), FileParam::read("cidLayout"), FileParam::read("glyphNotes"), FileParam::write("errorLog"), FileParam::write("output"), FileParam::write("outputDir")] }).writes_files()]
}

/// The options that change how a layout draws or pages: each applies to the layouts that can use it.
struct Extras {
    margins: Option<[f64; 4]>,
    scale: Option<[f64; 2]>,
    units: Option<f64>,
    fit_bbox: Option<[f64; 4]>,
    vertical: bool,
    palt_in_kern: bool,
    /// `textFeatures`: tag and value for the waterfall and text layouts.
    shape_features: Vec<([u8; 4], u32)>,
    language: Option<String>,
    runs: Vec<glyphcraft_proof::TextRun>,
    /// `pointLabels` as the settings that switch the label parts.
    point_labels: Vec<(String, SettingValue)>,
    error_log: Option<PathBuf>,
    /// The glyph names of each page of `cidLayout`, one group per line of the file.
    cid_groups: Vec<Vec<String>>,
    glyph_notes: Vec<glyphcraft_proof::GlyphNote>,
    cmap_subtables: bool,
    decimal_codes: bool,
    precision: Option<u8>,
    glyph_page: GlyphPage,
    /// The pages of single glyphs show the document's drawings.
    drawn: bool,
    label_font: Option<Vec<u8>>,
    one_line: bool,
}

impl Extras {
    fn read(p: &Params<'_>, layout: &str, format: ProofFormat, document: bool, set: bool, run_fonts: &[RunFont]) -> Result<Extras> {
        let html = format == ProofFormat::Html;
        let only = |key: &str, ok: bool, what: &str| -> Result<()> {
            if p.get(key).is_some() && !ok { Err(p.bad(format!("`{key}` applies to {what}"))) } else { Ok(()) }
        };
        only("vertical", layout == "text" && !html, "the text layout")?;
        only("paltInKern", layout == "text" && !html, "the text layout")?;
        only("textFeatures", matches!(layout, "text" | "waterfall") && !html, "the waterfall and text layouts")?;
        only("language", matches!(layout, "text" | "waterfall") && !html, "the waterfall and text layouts")?;
        only("runs", layout == "text" && !html, "the text layout")?;
        only("oneLine", layout == "waterfall" && !html, "the waterfall layout")?;
        only("units", UNIT_LAYOUTS.contains(&layout) && !html, "the boxes, hints, digi, synopsis and vorg layouts")?;
        only("fitBbox", matches!(layout, "outline" | "palette+outline") && !html, "the outline and palette+outline layouts")?;
        only("scale", !html && !matches!(layout, "waterfall" | "hints"), "every layout but waterfall and hints, and not to HTML")?;
        only("margins", !html, "PDF and SVG proofs")?;
        only("pointLabels", !html, "PDF and SVG proofs")?;
        only("cidLayout", !html && !document && !set, "the proofs of font files that are not HTML or a compare set")?;
        only("glyphNotes", layout == "digi" && !html, "the digi layout")?;
        only("perSubtable", layout == "cmap" && !html, "the cmap layout")?;
        only("codes", layout == "cmap" && !html, "the cmap layout")?;
        // An SVG waterfall is text set in the embedded font: it has no path data.
        only("precision", format == ProofFormat::Svg && layout != "waterfall", "SVG proofs of every layout but waterfall")?;
        let precision = p.opt_int("precision", 0, i64::from(glyphcraft_proof::MAX_PRECISION))?.and_then(|n| u8::try_from(n).ok());
        let decimal_codes = match p.opt_str("codes")? {
            None | Some("hex") => false,
            Some("decimal") => true,
            Some(other) => return Err(p.bad(format!("`codes` is \"hex\" or \"decimal\", got \"{other}\""))),
        };
        let rect = |key: &str| -> Result<Option<[f64; 4]>> {
            let Some(list) = p.opt_array(key)? else { return Ok(None) };
            match list.iter().map(|v| v.as_f64().filter(|n| n.is_finite())).collect::<Option<Vec<f64>>>().as_deref() {
                Some(&[a, b, c, d]) => Ok(Some([a, b, c, d])),
                _ => Err(p.bad(format!("`{key}` must hold four finite numbers"))),
            }
        };
        let margins = rect("margins")?;
        if margins.is_some_and(|m| m.iter().any(|v| *v < 0.0)) {
            return Err(p.bad("`margins` are from 0: [top, right, bottom, left] in points"));
        }
        let fit_bbox = rect("fitBbox")?;
        if let Some([l, b, r, t]) = fit_bbox
            && (r <= l || t <= b)
        {
            return Err(p.bad("`fitBbox` must be [left, bottom, right, top] with right above left and top above bottom"));
        }
        let scale = match p.opt_object("scale")? {
            None => None,
            Some(map) => {
                let get = |k: &str| {
                    map.get(k).map(|v| v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| p.bad("`scale` holds finite numbers"))).transpose()
                };
                if let Some(extra) = map.keys().find(|k| !matches!(k.as_str(), "x" | "y")) {
                    return Err(p.bad(format!("`scale` has no `{extra}`: give x and y")));
                }
                let x = get("x")?.ok_or_else(|| p.bad("`scale` needs x"))?;
                let y = get("y")?.unwrap_or(x);
                let range = glyphcraft_proof::MIN_SCALE..=glyphcraft_proof::MAX_SCALE;
                if !range.contains(&x) || !range.contains(&y) {
                    return Err(p.bad(format!("`scale` factors are from {} to {}", range.start(), range.end())));
                }
                Some([x, y])
            }
        };
        let units = match p.get("units") {
            None => None,
            Some(Value::String(t)) if t == "font" => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(|n| n.is_finite() && *n >= 1.0 && *n <= MAX_UNITS)
                    .ok_or_else(|| p.bad(format!("`units` is \"font\" or a number of units per em from 1 to {MAX_UNITS}")))?,
            ),
        };
        let mut point_labels = Vec::new();
        if let Some(list) = p.opt_array("pointLabels")? {
            let parts: Vec<&str> =
                list.iter().map(|v| v.as_str()).collect::<Option<Vec<&str>>>().ok_or_else(|| p.bad("`pointLabels` holds names"))?;
            if let Some(bad) = parts.iter().find(|n| !matches!(**n, "index" | "type" | "position")) {
                return Err(p.bad(format!("`pointLabels` holds index, type or position, got \"{bad}\"")));
            }
            for (name, part) in [("pointLabel_doPointIndex", "index"), ("pointLabel_doPointType", "type"), ("pointLabel_doPosition", "position")] {
                point_labels.push((name.to_string(), SettingValue::Number(if parts.contains(&part) { 1.0 } else { 0.0 })));
            }
        }
        let shape_features = text_features(p)?;
        let language = p.opt_str("language")?.map(|t| language_tag(p, t)).transpose()?;
        let runs = text_runs(p, run_fonts)?;
        if !runs.is_empty() && p.get("text").is_some() {
            return Err(p.bad("give `text` or `runs`, not both"));
        }
        only("glyphPage", layout == "outline" && !html, "the outline layout")?;
        let (glyph_page, drawn) = glyph_page(p)?;
        if drawn && !document {
            return Err(p.bad("`glyphPage.drawn` applies to `document`"));
        }
        let error_log = p.opt_str("errorLog")?.map(PathBuf::from);
        let cid_groups = match p.opt_str("cidLayout")? {
            None => Vec::new(),
            Some(path) => {
                if p.get("glyphs").is_some() || p.get("excludeGlyphs").is_some() || p.get("sort").is_some() {
                    return Err(p.bad("`cidLayout` names the glyphs of each page: leave out `glyphs`, `excludeGlyphs` and `sort`"));
                }
                cid_layout(&file_io::read_input_up_to(Path::new(path), MAX_CID_LAYOUT)?.bytes)?
            }
        };
        Ok(Extras {
            margins,
            scale,
            units,
            fit_bbox,
            vertical: p.bool_or("vertical", false)?,
            palt_in_kern: p.bool_or("paltInKern", true)?,
            shape_features,
            language,
            runs,
            point_labels,
            error_log,
            cid_groups,
            glyph_notes: proof_input::glyph_notes(p)?,
            cmap_subtables: p.bool_or("perSubtable", false)?,
            decimal_codes,
            precision,
            glyph_page,
            drawn,
            label_font: label_font(p)?,
            one_line: p.bool_or("oneLine", false)?,
        })
    }
}

/// `glyphPage`: the parts of the pages with one glyph each, and whether they show the drawings.
fn glyph_page(p: &Params<'_>) -> Result<(GlyphPage, bool)> {
    let mut parts = GlyphPage::default();
    let mut drawn = false;
    let Some(map) = p.opt_object("glyphPage")? else { return Ok((parts, drawn)) };
    for (key, value) in map {
        let slot = match key.as_str() {
            "filled" => &mut parts.filled,
            "nodes" => &mut parts.nodes,
            "coordinates" => &mut parts.coordinates,
            "anchors" => &mut parts.anchors,
            "metrics" => &mut parts.metrics,
            "names" => &mut parts.names,
            "drawn" => &mut drawn,
            other => return Err(p.bad(format!("`glyphPage` has no `{other}`: give filled, nodes, coordinates, anchors, metrics, names, drawn"))),
        };
        *slot = value.as_bool().ok_or_else(|| p.bad(format!("`glyphPage.{key}` is true or false")))?;
    }
    Ok((parts, drawn))
}

/// The drawings of the master the proof shows, of `glyphs` (compiled names; empty is every glyph). None for an instance.
fn drawings(p: &Params<'_>, source: &Source, built: &Built, glyphs: &[String]) -> Result<Vec<GlyphDrawing>> {
    let (_, Target::Master(master)) = document_target(&source.font, p)? else { return Ok(Vec::new()) };
    let every;
    let glyphs = if glyphs.is_empty() {
        every = glyphcraft_proof::select_glyphs(&built.bytes, 0, &Selection::default())?;
        &every
    } else {
        glyphs
    };
    let mut segments_left = MAX_DRAWN_SEGMENTS;
    let mut out = Vec::with_capacity(glyphs.len());
    for (compiled, own) in glyphs.iter().zip(built.source_names(glyphs)) {
        let Some(glyph) = source.font.glyph(&own) else { continue };
        let Some(layer) = glyph.layer(&master) else { continue };
        // A glyph that cannot be drawn keeps its compiled outline.
        let Ok(path) = source.font.outline_of(glyph, &master) else { continue };
        let outline = segments(&path);
        segments_left = segments_left.checked_sub(outline.len()).ok_or_else(|| p.bad("the drawings have too many segments: select fewer glyphs"))?;
        let anchors = layer.anchors.iter().map(|anchor| (anchor.name.to_string(), [anchor.x, anchor.y])).collect();
        out.push(GlyphDrawing { glyph: compiled.clone(), outline, anchors });
    }
    Ok(out)
}

/// The stem hints of every glyph and the alignment zones of the master the proof shows; an instance shows the first
/// master's.
#[allow(clippy::type_complexity)]
fn hinted(p: &Params<'_>, source: &Source, built: &Built) -> Result<(Vec<GlyphStems>, Vec<[f64; 2]>)> {
    let master = match document_target(&source.font, p)? {
        (_, Target::Master(id)) => Some(id),
        _ => source.font.masters.first().map(|m| m.id.clone()),
    };
    let Some(master) = master else { return Ok(Default::default()) };
    let zones = source.font.master(&master).map(|m| m.zones.iter().map(|z| [z.pos, z.pos + z.size]).collect()).unwrap_or_default();
    let every = glyphcraft_proof::select_glyphs(&built.bytes, 0, &Selection::default())?;
    let mut stems = Vec::new();
    for (compiled, own) in every.iter().zip(built.source_names(&every)) {
        let Some(layer) = source.font.glyph(&own).and_then(|glyph| glyph.layer(&master)) else { continue };
        // A layer whose hints cannot be read shows none.
        let Ok(hints) = glyphcraft_hinting::ps_hints(layer) else { continue };
        let found: Vec<Stem> =
            hints.iter().filter_map(|(_, hint)| hint.edges(layer).ok().map(|(from, to)| Stem { horizontal: hint.horizontal, from, to })).collect();
        if !found.is_empty() {
            stems.push(GlyphStems { glyph: compiled.clone(), stems: found });
        }
    }
    Ok((stems, zones))
}

fn tag_of(tag: &str) -> Option<[u8; 4]> {
    let mut out = *b"    ";
    out.get_mut(..tag.len())?.copy_from_slice(tag.as_bytes());
    Some(out)
}

/// Longest text of the line at the foot, in bytes.
const MAX_FOOT: usize = 1_000;

/// `foot`: the text of the line at the foot of each page.
pub(super) fn foot_line(p: &Params<'_>) -> Result<Option<String>> {
    let text = p.opt_str("foot")?;
    if text.is_some_and(|text| text.len() > MAX_FOOT) {
        return Err(p.bad(format!("`foot` takes at most {MAX_FOOT} bytes")));
    }
    Ok(text.map(str::to_owned))
}

/// `labelFont`: the font the PDF draws labels with.
pub(super) fn label_font(p: &Params<'_>) -> Result<Option<Vec<u8>>> {
    let Some(text) = p.opt_str("labelFont")? else { return Ok(None) };
    if text.len() > MAX_LABEL_FONT {
        return Err(p.bad(format!("`labelFont` holds at most {} MB of base64", MAX_LABEL_FONT >> 20)));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(text).map_err(|e| p.bad(format!("`labelFont` is not base64: {e}")))?;
    Ok(Some(bytes))
}

/// The pages of a CID layout file: one page per line, holding glyph names, CIDs (`1234`) and CID
/// ranges (`100-120` or `100..120`) separated by white space or commas; `#` starts a comment and
/// blank lines are skipped. A CID is the glyph named `cid` and five digits, as a CID-keyed font's glyphs
/// are named.
fn cid_layout(bytes: &[u8]) -> Result<Vec<Vec<String>>> {
    let text = String::from_utf8_lossy(bytes);
    let bad = |what: String| EngineError::BadParams { command: "font.proof".into(), message: format!("cidLayout: {what}") };
    let cid = |n: u32| format!("cid{n:05}");
    let mut pages = Vec::new();
    let mut total = 0usize;
    for (number, line) in text.lines().enumerate() {
        let mut page: Vec<String> = Vec::new();
        for item in line.split('#').next().unwrap_or_default().split([' ', '\t', ',']).filter(|i| !i.is_empty()) {
            let number_of = |t: &str| t.parse::<u32>().ok().filter(|n| *n <= 65_535);
            let range = item.split_once("..").or_else(|| item.split_once('-')).and_then(|(a, b)| Some((number_of(a)?, number_of(b)?)));
            match (number_of(item), range) {
                (Some(n), _) => page.push(cid(n)),
                (None, Some((a, b))) if a <= b => page.extend((a..=b).map(cid)),
                (None, Some(_)) => return Err(bad(format!("line {}: the range `{item}` runs backwards", number + 1))),
                (None, None) => page.push(item.to_string()),
            }
            // Every glyph of a range counts, across the pages: each is held by name.
            if total.saturating_add(page.len()) > glyphcraft_proof::MAX_SHEET_GLYPHS {
                return Err(bad(format!("it names more than {} glyphs", glyphcraft_proof::MAX_SHEET_GLYPHS)));
            }
        }
        if !page.is_empty() {
            total += page.len();
            pages.push(page);
        }
    }
    if pages.is_empty() {
        return Err(bad("the file names no glyphs".into()));
    }
    Ok(pages)
}

/// A font of `fonts`, ready to draw: its compiled bytes, the face of a collection, and the build
/// it came from when it is a source.
struct FontInput {
    input: file_io::Input,
    face: u32,
    source: Option<Built>,
}

/// One proof made in memory, waiting to be written.
struct Made {
    font: String,
    format: &'static str,
    layout: String,
    pages: usize,
    files: Vec<(PathBuf, Vec<u8>)>,
    /// The characters of the text that the font lacks; the proof has `.notdef` for them.
    missing: Vec<String>,
}

/// Most characters a proof names as missing.
const MAX_MISSING: usize = 200;

/// The characters of `text` and of the `runs` in the proof's own font that the font in `bytes` has no glyph for, each once,
/// in the order of the text.
fn missing_characters(p: &Params<'_>, bytes: &[u8], face: u32) -> Vec<String> {
    use skrifa::MetadataProvider as _;
    let Ok(font) = skrifa::FontRef::from_index(bytes, face) else { return Vec::new() };
    let map = font.charmap();
    let runs = p.get("runs").and_then(Value::as_array).into_iter().flatten().filter(|run| run.get("font").is_none_or(Value::is_null));
    let texts = p.get("text").into_iter().chain(runs.filter_map(|run| run.get("text"))).filter_map(Value::as_str);
    let mut seen = std::collections::HashSet::new();
    // What draws nothing is no loss: controls, joiners, marks of direction, variation selectors.
    let silent =
        |c: char| c.is_control() || matches!(u32::from(c), 0xAD | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0xFE00..=0xFE0F | 0xFEFF);
    let lacks = |c: &char| !silent(*c) && map.map(*c).is_none_or(|glyph| glyph.to_u32() == 0);
    texts.flat_map(str::chars).filter(|c| seen.insert(*c)).filter(lacks).take(MAX_MISSING).map(String::from).collect()
}

fn proof(s: &mut Session, p: &Value) -> Result<Value> {
    let printed;
    let mut warnings = Vec::new();
    let p = if p.get("preset").is_some_and(|v| !v.is_null()) {
        (printed, warnings) = super::proof_print::translate(s.font()?, p)?;
        &printed
    } else {
        p
    };
    keeps_documents(s, p)?;
    if proof_placed::asked(p) {
        return placed(p, &Source::of(s)?);
    }
    let run_fonts = run_fonts_of(s, p)?;
    let env = Env::of(s);
    let mut result = proof_with(p, &run_fonts, Some(&env), &mut |p, shaped| {
        let source = Source::of(s)?;
        let built = source.build(s.slot_mut::<KeptBuild>(), p, shaped)?;
        Ok((built, source))
    })?;
    if let Some(reply) = result.as_object_mut().filter(|_| !warnings.is_empty()) {
        reply.insert("warnings".into(), json!(warnings));
    }
    Ok(result)
}

/// `font.proof` with the layout `placed`, of the document `source` is of.
fn placed(raw: &Value, source: &Source) -> Result<Value> {
    let p = Params::new("font.proof", raw)?;
    let pages = proof_placed::read(&p, raw, &source.font)?;
    let req = OutputRequest::from_params(&p)?;
    let svg = p.opt_str("format")? == Some("svg");
    let (format, kind) = if svg { (ProofFormat::Svg, "svg") } else { (ProofFormat::Pdf, "pdf") };
    let extra = Extras::read(&p, proof_placed::LAYOUT, format, true, false, &[])?;
    let files = pages.files(&p, source, p.bool_or("color", false)?, svg)?;
    let made = Made {
        font: pages.label(&source.font),
        format: kind,
        layout: proof_placed::LAYOUT.to_string(),
        pages: pages.count(),
        files: files.into_iter().map(|file| (PathBuf::new(), file)).collect(),
        // The caller gives glyphs, not characters.
        missing: Vec::new(),
    };
    answer_document(&p, made, &extra, &[], &req)
}

/// Answers with the proof of a document: writes its files, which have no paths yet, or without an output gives the first.
fn answer_document(p: &Params<'_>, mut made: Made, extra: &Extras, log: &[String], req: &OutputRequest) -> Result<Value> {
    if req.output.is_none() && req.output_dir.is_none() {
        let (_, data) = made.files.first().ok_or_else(|| EngineError::Io("the proof has no page".into()))?;
        let data = base64::engine::general_purpose::STANDARD.encode(data);
        let out = json!({ "font": made.font, "format": made.format, "layout": made.layout, "pages": made.pages, "files": [], "missing": made.missing, "dataBase64": data });
        let mut result = write_made(p, Vec::new(), extra, log, req)?;
        if let Value::Object(m) = &mut result {
            m.insert("proofs".into(), json!([out]));
        }
        return Ok(result);
    }
    let base = file_io::output_path(Path::new(&format!("{}.ttf", file_stem(&made.font))), req, ".proof", Some(made.format))?;
    let paths = page_paths(&base, made.files.len());
    for ((to, _), path) in made.files.iter_mut().zip(paths) {
        *to = path;
    }
    write_made(p, vec![made], extra, log, req)
}

/// Refuses an `output` or `errorLog` that is the file of an open document.
fn keeps_documents(s: &Session, p: &Value) -> Result<()> {
    for path in ["output", "errorLog"].iter().filter_map(|key| p.get(key)).filter_map(Value::as_str).map(Path::new) {
        let place = file_io::resolved(path);
        if s.documents().iter().filter_map(|d| d.path.as_deref()).any(|open| file_io::resolved(open) == place) {
            let message = format!("{} is the file of an open document: choose another output", path.display());
            return Err(EngineError::BadParams { command: "font.proof".into(), message });
        }
    }
    Ok(())
}

/// A font a text run names: an open document, compiled when the proof is made, or a font file read.
struct RunFont {
    name: String,
    source: RunSource,
}

enum RunSource {
    Document(Source),
    File(Vec<u8>),
}

impl RunFont {
    /// The compiled font: a document is compiled at its default master, with its layout tables.
    fn bytes(&self) -> Result<Vec<u8>> {
        match &self.source {
            RunSource::File(bytes) => Ok(bytes.clone()),
            RunSource::Document(source) => {
                let none = json!({});
                let p = Params::new("font.proof", &none)?;
                let built = source.build(&mut KeptBuild::default(), &p, true)?;
                Ok((*built.bytes).clone())
            }
        }
    }
}

/// The fonts the `runs` of `p` name, each once, in the order of first use: an open document
/// ([`crate::doc_ref`]), else a font file.
fn run_fonts_of(s: &Session, p: &Value) -> Result<Vec<RunFont>> {
    let bad = |message: String| EngineError::BadParams { command: "font.proof".into(), message };
    let mut names: Vec<&str> = Vec::new();
    for name in p.get("runs").and_then(Value::as_array).into_iter().flatten().filter_map(|r| r.get("font")).filter_map(Value::as_str) {
        if !names.contains(&name) {
            names.push(name);
            if names.len() > glyphcraft_proof::MAX_RUN_FONTS {
                return Err(bad(format!("the runs use at most {} fonts of their own", glyphcraft_proof::MAX_RUN_FONTS)));
            }
        }
    }
    names
        .into_iter()
        .map(|name| {
            let open = crate::doc_ref::find_text(s, name).map_err(|e| bad(format!("a run's font: {e}")))?;
            let source = match open.and_then(|id| s.documents().iter().find(|d| d.id == id)) {
                Some(doc) => RunSource::Document(Source::from_doc(s, doc)?),
                None => {
                    let input = file_io::read_input(Path::new(name))
                        .map_err(|e| bad(format!("the run font `{name}` is neither an open document nor a readable font file: {e}")))?;
                    if !input.kind.is_font() {
                        return Err(bad(format!("the run font `{name}` is not a compiled font")));
                    }
                    RunSource::File(input.bytes)
                }
            };
            Ok(RunFont { name: name.to_string(), source })
        })
        .collect()
}

/// Compiles the document a proof shows, with layout tables or without.
type Build<'a> = dyn FnMut(&Params<'_>, bool) -> Result<(Built, Source)> + 'a;

/// `font.proof` with the parameters `p`; `build` compiles the document it shows, with layout tables or without, and
/// gives what it was compiled from;
/// `run_fonts` are the fonts its runs name; `env` compiles the sources among `fonts`.
fn proof_with(p: &Value, run_fonts: &[RunFont], env: Option<&Env>, build: &mut Build<'_>) -> Result<Value> {
    let p = Params::new("font.proof", p)?;
    if p.bool_or("listSettings", false)? {
        let settings: Vec<Value> =
            glyphcraft_proof::SETTINGS.iter().map(|s| json!({ "name": s.name, "default": s.default, "about": s.about })).collect();
        return Ok(json!({ "settings": settings }));
    }
    let document = p.bool_or("document", false)?;
    if document {
        for key in ["fonts", "face"] {
            if p.get(key).is_some() {
                return Err(p.bad(format!("`document` proofs the open document: leave `{key}` out")));
            }
        }
    }
    let fonts = if document { Vec::new() } else { p.strings("fonts")? };
    if !document && (fonts.is_empty() || fonts.len() > MAX_FONTS) {
        return Err(p.bad(format!("`fonts` must name from 1 to {MAX_FONTS} files")));
    }
    // A face named by text is looked up in each file.
    let face_number = match p.get("face") {
        None | Some(Value::String(_)) => 0,
        Some(_) => p.opt_int("face", 0, i64::from(u16::MAX))?.unwrap_or(0) as u32,
    };
    let layout = p.str("layout")?;
    if !LAYOUTS.contains(&layout) {
        return Err(p.bad(format!("`layout` must be one of {}, got \"{layout}\"", LAYOUTS.join(", "))));
    }
    let (format, format_name, extension) = match p.opt_str("format")?.unwrap_or("pdf") {
        "pdf" => (ProofFormat::Pdf, "pdf", "pdf"),
        "svg" => (ProofFormat::Svg, "svg", "svg"),
        "html" => (ProofFormat::Html, "html", "html"),
        other => return Err(p.bad(format!("`format` must be \"pdf\", \"svg\" or \"html\", got \"{other}\""))),
    };
    let req = OutputRequest::from_params(&p)?;
    if req.in_place {
        return Err(p.bad("a proof never replaces its font: give `output` or `outputDir`"));
    }
    let set = matches!(layout, "compare" | "pair") && format != ProofFormat::Html;
    if req.output.is_some() && fonts.len() > 1 && !set {
        return Err(p.bad("`output` names one file: give `outputDir` for several fonts"));
    }
    let page_size = match p.opt_array("pageSize")? {
        None => ProofOptions::default().page_size,
        Some(a) => match a.as_slice() {
            [w, h] => [finite(&p, w, "pageSize")?, finite(&p, h, "pageSize")?],
            _ => return Err(p.bad("`pageSize` must be [width, height] in points")),
        },
    };
    let sheet = match (layout, format) {
        // The HTML specimen is one page whatever the layout; its sample comes from `text`.
        (_, ProofFormat::Html) => Sheet::Waterfall { text: p.opt_str("text")?.unwrap_or("").to_string() },
        ("palette", _) => Sheet::GlyphGrid,
        ("outline", _) => Sheet::GlyphPerPage,
        ("waterfall", _) => Sheet::Waterfall { text: p.opt_str("text")?.unwrap_or("").to_string() },
        ("palette+outline", _) => Sheet::GridWithOutlines,
        ("boxes", _) => Sheet::Boxes,
        ("hints", _) => Sheet::Hints,
        ("digi", _) => Sheet::Digi,
        ("compare", _) => Sheet::Compare,
        ("synopsis", _) => Sheet::Synopsis,
        ("features", _) => Sheet::Features { tags: feature_tags(&p)?, font_order: p.opt_str("sort")? == Some("lookup") },
        ("cmap", _) => Sheet::Cmap,
        ("vorg", _) => Sheet::Vorg,
        ("text", _) => Sheet::Text { text: p.opt_str("text")?.unwrap_or("").to_string() },
        ("feature-samples", _) => Sheet::FeatureSamples {
            names: glyphcraft_features::registry::all().iter().filter_map(|t| Some((tag_of(t.tag)?, t.name.to_string()))).collect(),
        },
        ("pair", _) => Sheet::Pair { text: p.opt_str("text")?.unwrap_or("").to_string() },
        ("zones", _) if document => Sheet::ZoneGlyphs,
        ("zones", _) => return Err(p.bad("the zones layout shows the open document: give `document: true`")),
        (other, _) => return Err(EngineError::Unsupported(format!("the `{other}` proof layout"))),
    };
    if p.get("features").is_some() && !matches!(sheet, Sheet::Features { .. }) {
        return Err(p.bad("`features` applies to the features layout"));
    }
    let elements = ELEMENT_LAYOUTS.contains(&layout) && format != ProofFormat::Html;
    for key in ["show", "hide"] {
        if p.get(key).is_some() && !elements {
            return Err(p.bad(format!("`{key}` applies to every layout but palette, outline, palette+outline and waterfall, and not to HTML")));
        }
    }
    let show = names(&p, p.get("show"), "show")?;
    let hide = names(&p, p.get("hide"), "hide")?;
    if p.get("header").is_some() && format == ProofFormat::Html {
        return Err(p.bad("`header` applies to PDF and SVG proofs"));
    }
    let header = p.bool_or("header", true)?;
    let foot = foot_line(&p)?;
    if foot.is_some() && format == ProofFormat::Html {
        return Err(p.bad("`foot` applies to PDF and SVG proofs"));
    }
    let tiles = TILE_LAYOUTS.contains(&layout) && format != ProofFormat::Html;
    for key in ["metrics", "baseline"] {
        if p.get(key).is_some() && !tiles {
            return Err(p.bad(format!("`{key}` applies to the boxes, hints and digi layouts")));
        }
    }
    if p.get("hintGroups").is_some() && layout != "hints" {
        return Err(p.bad("`hintGroups` applies to the hints layout"));
    }
    if p.get("panels").is_some() && layout != "digi" {
        return Err(p.bad("`panels` applies to the digi layout"));
    }
    let metrics = match p.opt_str("metrics")? {
        None => None,
        Some("h") => Some(Metrics::Horizontal),
        Some("v") => Some(Metrics::Vertical),
        Some("both") => Some(Metrics::Both),
        Some(other) => return Err(p.bad(format!("`metrics` must be \"h\", \"v\" or \"both\", got \"{other}\""))),
    };
    let baseline_from_base = matches!(p.get("baseline"), Some(Value::String(t)) if t.eq_ignore_ascii_case("base"));
    let baseline = if baseline_from_base { None } else { p.opt_f64("baseline")? };
    let hint_groups = match p.opt_array("hintGroups")? {
        None => Vec::new(),
        Some(list) if list.len() > MAX_HINT_GROUPS => return Err(p.bad(format!("`hintGroups` names at most {MAX_HINT_GROUPS} groups"))),
        Some(list) => list
            .iter()
            .map(|v| v.as_u64().filter(|n| *n < MAX_HINT_GROUPS as u64).map(|n| n as usize))
            .collect::<Option<Vec<usize>>>()
            .ok_or_else(|| p.bad(format!("`hintGroups` holds group numbers from 0 to {}", MAX_HINT_GROUPS - 1)))?,
    };
    let extra = Extras::read(&p, layout, format, document, set, run_fonts)?;
    let run_font_bytes =
        if extra.runs.iter().any(|r| r.font.is_some()) { run_fonts.iter().map(RunFont::bytes).collect::<Result<Vec<_>>>()? } else { Vec::new() };
    // The point label parts come first, so a `settings` entry for the same name wins.
    let mut settings_list = extra.point_labels.clone();
    if let Some(v) = p.get("settings") {
        settings_list.extend(settings(&p, v, "settings")?);
    }
    let settings = settings_list;
    let panels = panels(&p)?;
    let black = p.bool_or("black", false)?;
    let color = p.bool_or("color", false)?;
    if color && (!document || format != ProofFormat::Pdf) {
        return Err(p.bad("`color` applies to PDF proofs of `document`"));
    }
    if color && black {
        return Err(p.bad("give `black` or `color`, not both"));
    }
    let sizes = sizes(&p, &sheet, format, page_size)?;
    let per_page = tiles || (layout == "synopsis" && format != ProofFormat::Html);
    let glyphs_per_page = if per_page { p.opt_int("glyphsPerPage", 1, glyphcraft_proof::MAX_SHEET_GLYPHS as i64)?.map(|n| n as usize) } else { None };
    let location = location(&p)?;
    let sort = match p.opt_str("sort")?.unwrap_or("gid") {
        "gid" => GlyphSort::Gid,
        "name" => GlyphSort::Name,
        "unicode" => GlyphSort::Unicode,
        // The features layout keeps the rules in the font's order; the glyphs are read in glyph order.
        "lookup" if layout == "features" && format != ProofFormat::Html => GlyphSort::Gid,
        "lookup" => return Err(p.bad("`sort: \"lookup\"` applies to the features layout")),
        other => return Err(p.bad(format!("`sort` must be \"gid\", \"name\", \"unicode\" or \"lookup\", got \"{other}\""))),
    };
    let lists = Lists::read(&p)?.without_empty();
    let select = !lists.is_none() || sort != GlyphSort::Gid;
    // With `errorLog`, glyphs the font lacks are left out and listed in the log; without it they are refused.
    let lenient = extra.error_log.is_some();
    let mut log: Vec<String> = Vec::new();
    let rules = if lenient { Rules::WARN } else { Rules::REFUSE }.with_name_ranges();
    let pick = |label: &str, bytes: &[u8], face: u32, source: Option<&Built>, log: &mut Vec<String>| -> Result<Vec<String>> {
        let every = glyphcraft_proof::select_glyphs(bytes, face, &Selection::default())?;
        // A source's glyphs are chosen by its own names, or by those of the compiled font.
        let names = source.map_or_else(|| every.clone(), |built| built.source_names(&every));
        let all = lists.all();
        let roster = if wants_codes(&all) || wants_cids(&all) {
            Roster::of_sfnt(names, &glyphcraft_tables::read(bytes, face)?, &all)?
        } else {
            Roster::named(names)
        };
        let roster = roster.with_other_names(&every);
        let mut selection = Selection { glyphs: Vec::new(), sort };
        if let Some(picked) = lists.choose(&p, &roster, rules, |_| false)? {
            log.extend(picked.unknown.into_iter().map(|item| format!("{label}: no glyph `{item}`")));
            // Nothing left to show is not "show all".
            if picked.glyphs.is_empty() {
                return Err(p.bad("the selection leaves no glyph to show"));
            }
            selection.glyphs = picked.glyphs.iter().filter_map(|g| every.get(*g).cloned()).collect();
        }
        Ok(glyphcraft_proof::select_glyphs(bytes, face, &selection)?)
    };
    let groups_of = |label: &str, bytes: &[u8], face: u32, source: Option<&Built>, log: &mut Vec<String>| -> Result<Vec<Vec<String>>> {
        if !lenient {
            return Ok(extra.cid_groups.clone());
        }
        let mut out = Vec::new();
        for items in &extra.cid_groups {
            let items = source.map_or_else(|| items.clone(), |built| built.names_of(items.clone()));
            let (known, unknown) = glyphcraft_proof::known_glyphs(bytes, face, &items)?;
            log.extend(unknown.into_iter().map(|g| format!("{label}: no glyph `{g}`")));
            if !known.is_empty() {
                out.push(known);
            }
        }
        if out.is_empty() {
            return Err(p.bad("the layout file names no glyph the font has"));
        }
        Ok(out)
    };

    let options = |glyphs: Vec<String>, source: Option<&Built>| ProofOptions {
        format,
        sheets: vec![sheet.clone()],
        glyphs,
        page_size,
        sizes: sizes.clone(),
        // A source is already compiled at the location.
        location: if source.is_some() && !document { Vec::new() } else { location.clone() },
        glyphs_per_page,
        baseline,
        baseline_from_base,
        black,
        metrics,
        hint_groups: hint_groups.clone(),
        show: show.clone(),
        hide: hide.clone(),
        settings: settings.clone(),
        panels: panels.clone(),
        header,
        foot: foot.clone(),
        margins: extra.margins,
        scale: extra.scale,
        units: extra.units,
        fit_bbox: extra.fit_bbox,
        vertical: extra.vertical,
        palt_in_kern: extra.palt_in_kern,
        shape_features: extra.shape_features.clone(),
        language: extra.language.clone(),
        runs: extra.runs.clone(),
        run_fonts: run_font_bytes.clone(),
        page_groups: Vec::new(),
        cmap_subtables: extra.cmap_subtables,
        decimal_codes: extra.decimal_codes,
        precision: extra.precision,
        glyph_page: extra.glyph_page,
        drawings: Vec::new(),
        label_font: extra.label_font.clone(),
        one_line: extra.one_line,
        stems: Vec::new(),
        zones: Vec::new(),
        glyph_notes: match source {
            Some(built) => built.notes(&extra.glyph_notes),
            None => extra.glyph_notes.clone(),
        },
    };
    if document {
        if format == ProofFormat::Svg && req.output.is_none() && req.output_dir.is_none() {
            return Err(p.bad("an SVG proof is one file per page: give `output` or `outputDir`"));
        }
        let (built, source) = build(&p, SHAPED_LAYOUTS.contains(&layout) || format == ProofFormat::Html)?;
        let glyphs = if select { pick(&built.label, &built.bytes, 0, Some(&built), &mut log)? } else { Vec::new() };
        let bytes = if format == ProofFormat::Html { woff2(&built.bytes, 0, &built.label)? } else { built.bytes.to_vec() };
        let drawings = if extra.drawn { drawings(&p, &source, &built, &glyphs)? } else { Vec::new() };
        let (stems, zones) = if matches!(sheet, Sheet::ZoneGlyphs) { hinted(&p, &source, &built)? } else { Default::default() };
        let options = ProofOptions { drawings, stems, zones, ..options(glyphs, Some(&built)) };
        let proof = if color {
            glyphcraft_proof::proof_in_color(&bytes, 0, &options, &mut source.letters(&p, &built)?)?
        } else {
            glyphcraft_proof::proof(&bytes, 0, &options)?
        };
        let files = proof.files.into_iter().map(|file| (PathBuf::new(), file)).collect();
        let missing = missing_characters(&p, &built.bytes, 0);
        let made = Made { font: built.label.clone(), format: format_name, layout: layout.to_string(), pages: proof.pages, files, missing };
        return answer_document(&p, made, &extra, &log, &req);
    }
    let mut made: Vec<Made> = Vec::with_capacity(fonts.len());
    let reads = fonts.iter().map(|path| proof_input::read(path)).collect::<Result<Vec<_>>>()?;
    let sources = reads.iter().filter(|r| matches!(r, Read::Source(_))).count();
    for key in ["master", "instance"] {
        if p.get(key).is_some() {
            if sources != reads.len() {
                return Err(p.bad(format!("`{key}` applies to `document` and to sources")));
            }
            if !location.is_empty() {
                return Err(p.bad(format!("give `{key}` or `location`, not both")));
            }
        }
    }
    if p.get("face").is_some() && reads.iter().any(|r| !matches!(r, Read::Compiled(_))) {
        return Err(p.bad("`face` names a font of a collection"));
    }
    if set && !location.is_empty() && sources != 0 && sources != reads.len() {
        return Err(p.bad("`location` in a set of fonts needs every font to be a source, or none"));
    }
    let shaped = SHAPED_LAYOUTS.contains(&layout) || format == ProofFormat::Html;
    let mut inputs = Vec::with_capacity(fonts.len());
    for read in reads {
        inputs.push(match read {
            Read::Compiled(input) => {
                let face = match p.get("face") {
                    Some(Value::String(name)) => super::layout_file::face_by_name(&p, &input.bytes, name)?,
                    _ => face_number,
                };
                FontInput { input, face, source: None }
            }
            Read::PostScript(input) => FontInput { input: proof_input::postscript(input)?, face: 0, source: None },
            Read::Source(path) => {
                let env = env.ok_or_else(|| EngineError::Internal("a source proof needs the session".into()))?;
                let built = proof_input::compile(env, &p, &path, &location, shaped)?;
                let input = file_io::Input { path, bytes: built.bytes.to_vec(), kind: InputKind::TrueType };
                FontInput { input, face: 0, source: Some(built) }
            }
        });
    }
    if set {
        // One proof of the whole set, named after the first font; the selection is read on it.
        // Each face of a collection is taken out on its own, since names may pick different numbers.
        for f in inputs.iter_mut().filter(|f| f.face != 0) {
            let font = glyphcraft_tables::read(&f.input.bytes, f.face)?;
            f.input.bytes = glyphcraft_tables::write(&font, &glyphcraft_tables::WriteOptions::default())?;
            f.face = 0;
        }
        let (Some(first), Some(first_path)) = (inputs.first(), fonts.first()) else { return Err(p.bad("`fonts` is empty")) };
        let source = first.source.as_ref();
        let glyphs = if select { pick(first_path, &first.input.bytes, 0, source, &mut log)? } else { Vec::new() };
        let all: Vec<&[u8]> = inputs.iter().map(|f| f.input.bytes.as_slice()).collect();
        let proof = glyphcraft_proof::proof_set(&all, 0, &options(glyphs, source))?;
        let base = file_io::output_path(&first.input.path, &req, ".proof", Some(extension))?;
        let files = page_paths(&base, proof.files.len()).into_iter().zip(proof.files).collect();
        made.push(Made {
            font: first_path.to_string(),
            format: format_name,
            layout: layout.to_string(),
            pages: proof.pages,
            files,
            missing: missing_characters(&p, &first.input.bytes, 0),
        });
    }
    for (path, f) in fonts.iter().zip(&inputs).filter(|_| !set) {
        let (input, source) = (&f.input, f.source.as_ref());
        let (bytes, font_face) = if format == ProofFormat::Html { (as_woff2(input, f.face)?, 0) } else { (input.bytes.clone(), f.face) };
        let glyphs = if select { pick(path, &bytes, font_face, source, &mut log)? } else { Vec::new() };
        let mut page_groups = if extra.cid_groups.is_empty() { Vec::new() } else { groups_of(path, &bytes, font_face, source, &mut log)? };
        if let (Some(built), false) = (source, lenient) {
            page_groups = page_groups.into_iter().map(|g| built.names_of(g)).collect();
        }
        let proof = glyphcraft_proof::proof(&bytes, font_face, &ProofOptions { page_groups, ..options(glyphs, source) })?;
        let base = file_io::output_path(&input.path, &req, ".proof", Some(extension))?;
        let files = page_paths(&base, proof.files.len()).into_iter().zip(proof.files).collect();
        made.push(Made {
            font: path.to_string(),
            format: format_name,
            layout: layout.to_string(),
            pages: proof.pages,
            files,
            missing: missing_characters(&p, &input.bytes, f.face),
        });
    }
    write_made(&p, made, &extra, &log, &req)
}

/// The files the parameters name for reading, resolved.
fn files_read(p: &Params<'_>) -> Result<std::collections::HashSet<PathBuf>> {
    let mut out: Vec<&str> = p.opt_strings("fonts")?.unwrap_or_default();
    out.extend(p.opt_str("cidLayout")?);
    out.extend(p.opt_str("glyphNotes")?);
    out.extend(p.opt_array("runs")?.into_iter().flatten().filter_map(|r| r.get("font")).filter_map(Value::as_str));
    Ok(out.into_iter().map(|path| file_io::resolved(Path::new(path))).collect())
}

/// Writes the `errorLog` file and every proof, once none of them would replace another, a file the proof reads or a
/// file `noClobber` keeps, and adds the glyphs left out to the result.
fn write_made(p: &Params<'_>, made: Vec<Made>, extra: &Extras, log: &[String], req: &OutputRequest) -> Result<Value> {
    let read = files_read(p)?;
    let mut seen = std::collections::HashSet::new();
    for path in made.iter().flat_map(|m| &m.files).map(|(path, _)| path).chain(&extra.error_log) {
        let place = file_io::resolved(path);
        if read.contains(&place) {
            return Err(p.bad(format!("{} is a file the proof reads: choose another output", path.display())));
        }
        if !seen.insert(file_io::output_key(path, false)) {
            return Err(p.bad(format!("two files would both be written to {}: give `outputDir` or distinct file names", path.display())));
        }
        file_io::check_output(path, req)?;
    }
    let write = |path: &Path, bytes: &[u8]| -> Result<()> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty() && !d.exists()) {
            glyphcraft_format::output::create_dir_all(dir).map_err(|e| EngineError::Io(format!("cannot create {}: {e}", dir.display())))?;
        }
        file_io::write_output(path, bytes, req)
    };
    let proofs = file_io::write_together(|| {
        if let Some(path) = &extra.error_log {
            let mut text = log.join("\n");
            if !text.is_empty() {
                text.push('\n');
            }
            write(path, text.as_bytes())?;
        }
        let mut proofs = Vec::with_capacity(made.len());
        for m in &made {
            let mut written = Vec::with_capacity(m.files.len());
            for (path, bytes) in &m.files {
                write(path, bytes)?;
                written.push(path.display().to_string());
            }
            proofs.push(json!({ "font": m.font, "format": m.format, "layout": m.layout, "pages": m.pages, "files": written, "missing": m.missing }));
        }
        Ok(proofs)
    })?;
    let mut result = json!({ "proofs": proofs });
    if let (Some(path), Value::Object(m)) = (&extra.error_log, &mut result) {
        m.insert("errorLog".into(), json!(path.display().to_string()));
        m.insert("skipped".into(), json!(log));
    }
    Ok(result)
}

/// A `font.proof` of the active document that another thread can make, as the document is now.
pub struct DocumentProof {
    source: Source,
    kept: KeptBuild,
    params: Value,
    run_fonts: Vec<RunFont>,
    roots: Option<Arc<crate::file_access::AutomationRoots>>,
    /// The session's filter modules, which a Filter parameter may name.
    modules: Option<Arc<crate::extensions::ModuleSet>>,
}

/// The proof `font.proof` makes with `params`, which have `document` and no output. A master or instance the
/// document does not have is refused here.
pub fn document_proof(s: &mut Session, params: Value) -> Result<DocumentProof> {
    let source = Source::of(s)?;
    let p = Params::new("font.proof", &params)?;
    if !p.bool_or("document", false)? || p.get("output").is_some() || p.get("outputDir").is_some() {
        return Err(p.bad("only a proof of the document without an output is made apart"));
    }
    if proof_placed::asked(&params) {
        proof_placed::read(&p, &params, &source.font)?;
    } else {
        document_target(&source.font, &p)?;
    }
    keeps_documents(s, &params)?;
    let kept = s.slot_mut::<KeptBuild>().clone();
    let run_fonts = run_fonts_of(s, &params)?;
    let modules = crate::extensions::ModuleScope::modules_of(&s.extensions);
    Ok(DocumentProof { source, kept, params, run_fonts, roots: crate::file_access::current(), modules })
}

impl DocumentProof {
    /// What `font.proof` answers, and the build for [`keep_build`].
    pub fn run(mut self) -> (Result<Value>, KeptBuild) {
        let _modules = crate::extensions::ModuleScope::enter_set(self.modules.take());
        let (source, kept) = (&self.source, &mut self.kept);
        let made = crate::file_access::confine(self.roots.as_ref(), || {
            crate::guard::catch_panic(|| {
                if proof_placed::asked(&self.params) {
                    return placed(&self.params, source);
                }
                proof_with(&self.params, &self.run_fonts, None, &mut |p, shaped| Ok((source.build(kept, p, shaped)?, source.clone())))
            })
        });
        let made = made.unwrap_or_else(|panic| Err(EngineError::Internal(format!("the proof failed unexpectedly: {panic}"))));
        (made, self.kept)
    }
}

/// Keeps the build a [`DocumentProof`] made, so the next proof of the unchanged document does not compile it again.
pub fn keep_build(s: &mut Session, build: KeptBuild) {
    *s.slot_mut::<KeptBuild>() = build;
}

/// A file name made of `label`, without the characters file systems refuse.
fn file_stem(label: &str) -> String {
    let clean: String = label
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '.') { '-' } else { c })
        .take(64)
        .collect();
    if clean.trim().is_empty() { "Proof".to_string() } else { clean }
}

fn finite(p: &Params<'_>, v: &Value, key: &str) -> Result<f64> {
    v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| p.bad(format!("`{key}` must hold finite numbers")))
}

/// The point sizes: `sizes` for a waterfall (the reference's twelve by default), else one size
/// from `size`, `glyphsPerPage` or the palette's default count.
fn sizes(p: &Params<'_>, sheet: &Sheet, format: ProofFormat, page_size: [f64; 2]) -> Result<Vec<f64>> {
    if let Some(list) = p.opt_array("sizes")? {
        if list.len() > 64 {
            return Err(p.bad("`sizes` holds at most 64 sizes"));
        }
        return list.iter().map(|v| finite(p, v, "sizes")).collect();
    }
    if let Some(size) = p.opt_f64("size")? {
        return Ok(vec![size]);
    }
    if matches!(sheet, Sheet::Waterfall { .. }) || format == ProofFormat::Html {
        return Ok(WATERFALL_SIZES.to_vec());
    }
    let grid_default = match sheet {
        Sheet::GlyphGrid => PALETTE_GLYPHS_PER_PAGE,
        Sheet::GridWithOutlines => LINKED_GLYPHS_PER_PAGE,
        // The tile layouts take `glyphsPerPage` themselves; compare has its own default size.
        _ => return Ok(Vec::new()),
    };
    let n = p.opt_int("glyphsPerPage", 1, glyphcraft_proof::MAX_SHEET_GLYPHS as i64)?.map(|n| n as usize).unwrap_or(grid_default);
    Ok(vec![glyphcraft_proof::grid_size_for(page_size, n)?])
}

/// Drawing settings from an object of names and values: a number, true or false, `[r, g, b]`, or
/// text such as `"12"` or `"(0, 0.75, 0)"`.
fn settings(p: &Params<'_>, v: &Value, key: &str) -> Result<Vec<(String, SettingValue)>> {
    let Some(map) = v.as_object() else { return Err(p.bad(format!("`{key}` must be an object of setting names and values"))) };
    if map.len() > MAX_SETTINGS {
        return Err(p.bad(format!("`{key}` holds at most {MAX_SETTINGS} settings")));
    }
    map.iter()
        .map(|(name, value)| {
            let parsed = match value {
                Value::Bool(b) => Some(SettingValue::Number(if *b { 1.0 } else { 0.0 })),
                Value::Number(n) => n.as_f64().filter(|f| f.is_finite()).map(SettingValue::Number),
                Value::Array(parts) => match parts.iter().map(|x| x.as_f64().filter(|f| f.is_finite())).collect::<Option<Vec<f64>>>().as_deref() {
                    Some([r, g, b]) => Some(SettingValue::Rgb([*r, *g, *b])),
                    _ => None,
                },
                Value::String(text) => SettingValue::parse(text),
                _ => None,
            };
            let value = parsed.ok_or_else(|| p.bad(format!("setting `{name}` needs a number, true or false, or a color [r, g, b]")))?;
            Ok((name.clone(), value))
        })
        .collect()
}

/// `panels`: per copy of the digi layout, the elements it shows and hides and its settings.
fn panels(p: &Params<'_>) -> Result<Vec<Panel>> {
    let Some(list) = p.opt_array("panels")? else { return Ok(Vec::new()) };
    if list.len() > 2 {
        return Err(p.bad("`panels` describes at most the two copies of the digi layout"));
    }
    list.iter()
        .map(|panel| {
            let Some(obj) = panel.as_object() else { return Err(p.bad("each of `panels` is an object {index, show, hide, settings}")) };
            let index =
                obj.get("index").and_then(Value::as_u64).filter(|i| *i < 2).ok_or_else(|| p.bad("a panel's `index` is 0 (left) or 1 (right)"))?;
            let settings = match obj.get("settings") {
                None => Vec::new(),
                Some(v) => settings(p, v, "panels.settings")?,
            };
            let show = names(p, obj.get("show"), "panels.show")?;
            let hide = names(p, obj.get("hide"), "panels.hide")?;
            Ok(Panel { index: index as usize, show, hide, settings })
        })
        .collect()
}

/// A list of names: an array of strings, or one string of names separated by commas or spaces.
fn names(p: &Params<'_>, v: Option<&Value>, key: &str) -> Result<Vec<String>> {
    let items: Vec<String> = match v {
        None => Vec::new(),
        Some(Value::String(s)) => s.split([',', ' ']).filter(|s| !s.is_empty()).map(str::to_string).collect(),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| v.as_str().map(str::trim).map(str::to_string))
            .collect::<Option<Vec<String>>>()
            .ok_or_else(|| p.bad(format!("`{key}` holds names")))?,
        Some(_) => return Err(p.bad(format!("`{key}` must be a list of names"))),
    };
    if items.len() > MAX_NAMES {
        return Err(p.bad(format!("`{key}` holds at most {MAX_NAMES} names")));
    }
    Ok(items)
}

/// `textFeatures`: features to shape the text with, each `tag` (on), `-tag` (off) or `tag=n`
/// (value `n`, picking an alternate), at most 64.
fn text_features(p: &Params<'_>) -> Result<Vec<([u8; 4], u32)>> {
    let list = names(p, p.get("textFeatures"), "textFeatures")?;
    parse_features(p, &list)
}

fn parse_features(p: &Params<'_>, list: &[String]) -> Result<Vec<([u8; 4], u32)>> {
    if list.len() > 64 {
        return Err(p.bad("feature lists hold at most 64 features"));
    }
    list.iter()
        .map(|item| {
            let (off, rest) = item.strip_prefix('-').map_or((false, item.as_str()), |r| (true, r));
            let (name, value) = match rest.split_once('=') {
                Some((n, v)) => (n, v.parse::<u32>().ok().filter(|v| *v <= 1_000 && !off)),
                None => (rest, Some(u32::from(!off))),
            };
            let bytes = name.as_bytes();
            let (Some(value), true) = (value, !bytes.is_empty() && bytes.len() <= 4 && bytes.iter().all(|b| (0x20..0x7f).contains(b))) else {
                return Err(p.bad(format!("`{item}` is not a feature: give `tag`, `-tag` or `tag=n`")));
            };
            let mut tag = *b"    ";
            for (slot, b) in tag.iter_mut().zip(bytes) {
                *slot = *b;
            }
            Ok((tag, value))
        })
        .collect()
}

pub(super) fn language_tag(p: &Params<'_>, tag: &str) -> Result<String> {
    if !tag.is_empty() && tag.len() <= 35 && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        Ok(tag.to_string())
    } else {
        Err(p.bad("`language` is a BCP 47 tag such as `tr` or `sr-Latn`"))
    }
}

/// `runs`: objects `{text, size?, features?, language?, font?}` for the text layout; `font` is one of `fonts`.
fn text_runs(p: &Params<'_>, fonts: &[RunFont]) -> Result<Vec<glyphcraft_proof::TextRun>> {
    let Some(list) = p.opt_array("runs")? else { return Ok(Vec::new()) };
    if list.len() > glyphcraft_proof::MAX_RUNS {
        return Err(p.bad(format!("`runs` holds at most {} runs", glyphcraft_proof::MAX_RUNS)));
    }
    list.iter()
        .map(|v| {
            let obj = v.as_object().ok_or_else(|| p.bad("`runs` holds objects: {text, size?, features?, language?, font?}"))?;
            if let Some(extra) = obj.keys().find(|k| !matches!(k.as_str(), "text" | "size" | "features" | "language" | "font" | "columns")) {
                return Err(p.bad(format!("a run has no `{extra}`: give text, size, features, language, font, columns")));
            }
            let text = obj.get("text").and_then(Value::as_str).ok_or_else(|| p.bad("a run needs `text`"))?.to_string();
            let size = obj
                .get("size")
                .map(|s| s.as_f64().filter(|n| n.is_finite() && *n > 0.0).ok_or_else(|| p.bad("a run's `size` is a number of points")))
                .transpose()?;
            let features = match obj.get("features") {
                None => Vec::new(),
                Some(f) => {
                    let list: Vec<String> = match f {
                        Value::Array(a) => a
                            .iter()
                            .map(|x| x.as_str().map(str::to_string))
                            .collect::<Option<_>>()
                            .ok_or_else(|| p.bad("a run's `features` holds strings"))?,
                        _ => return Err(p.bad("a run's `features` is a list of `tag`, `-tag` or `tag=n`")),
                    };
                    parse_features(p, &list)?
                }
            };
            let language = obj
                .get("language")
                .map(|l| l.as_str().ok_or_else(|| p.bad("a run's `language` is text")).and_then(|t| language_tag(p, t)))
                .transpose()?;
            let font = match obj.get("font") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    let name = v.as_str().ok_or_else(|| p.bad("a run's `font` is the title of an open document or the path of a font file"))?;
                    Some(fonts.iter().position(|f| f.name == name).ok_or_else(|| p.bad(format!("a run's font `{name}` is not available")))?)
                }
            };
            let columns = obj
                .get("columns")
                .map(|c| c.as_u64().filter(|n| (1..=6).contains(n)).ok_or_else(|| p.bad("a run's `columns` is a whole number from 1 to 6")))
                .transpose()?
                .map_or(0, |n| n as usize);
            Ok(glyphcraft_proof::TextRun { text, size, features, language, font, columns })
        })
        .collect()
}

/// `features`: tags of one to four printable characters, or `"*"` (and by default) for every
/// feature of the font.
fn feature_tags(p: &Params<'_>) -> Result<Vec<[u8; 4]>> {
    let list = names(p, p.get("features"), "features")?;
    if list.iter().any(|t| t == "*") {
        return Ok(Vec::new());
    }
    list.iter()
        .map(|t| {
            let bytes = t.as_bytes();
            if bytes.is_empty() || bytes.len() > 4 || !bytes.iter().all(|b| (0x20..0x7f).contains(b)) {
                return Err(p.bad(format!("`{t}` is not a feature tag")));
            }
            let mut tag = *b"    ";
            for (slot, b) in tag.iter_mut().zip(bytes) {
                *slot = *b;
            }
            Ok(tag)
        })
        .collect()
}

fn location(p: &Params<'_>) -> Result<Vec<([u8; 4], f64)>> {
    let Some(map) = p.opt_object("location")? else { return Ok(Vec::new()) };
    if map.len() > glyphcraft_model::MAX_AXIS_VALUES {
        return Err(p.bad(format!("`location` holds at most {} axes", glyphcraft_model::MAX_AXIS_VALUES)));
    }
    map.iter()
        .map(|(axis, v)| {
            let bytes = axis.as_bytes();
            if bytes.is_empty() || bytes.len() > 4 || !bytes.iter().all(|b| (0x20..0x7f).contains(b)) {
                return Err(p.bad(format!("`{axis}` is not an axis tag")));
            }
            let mut tag = *b"    ";
            for (slot, b) in tag.iter_mut().zip(bytes) {
                *slot = *b;
            }
            Ok((tag, finite(p, v, "location")?))
        })
        .collect()
}

/// The font as WOFF2, for the HTML specimen: the input itself when it is WOFF2.
fn as_woff2(input: &file_io::Input, face: u32) -> Result<Vec<u8>> {
    if input.kind == InputKind::Woff2 {
        return Ok(input.bytes.clone());
    }
    woff2(&input.bytes, face, &input.path.display().to_string())
}

/// Face `face` of the font `bytes` as WOFF2; `name` is what a message calls the font.
fn woff2(bytes: &[u8], face: u32, name: &str) -> Result<Vec<u8>> {
    let font = glyphcraft_tables::read(bytes, face)?;
    let sfnt = glyphcraft_tables::write(&font, &glyphcraft_tables::WriteOptions::default())?;
    glyphcraft_container::woff2::encode(&sfnt, &glyphcraft_container::woff2::Options::default())
        .map_err(|e| EngineError::Io(format!("{name}: cannot wrap the font in WOFF2: {e}")))
}

/// The file of each page: `base` for one file, `stem-001.ext`, `stem-002.ext` … for several.
fn page_paths(base: &Path, count: usize) -> Vec<PathBuf> {
    if count <= 1 {
        return vec![base.to_path_buf()];
    }
    let width = count.to_string().len().max(3);
    let stem = base.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = base.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    (1..=count).map(|i| base.with_file_name(format!("{stem}-{i:0width$}.{ext}"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_engine::Session;

    /// A kept build stands while the files it was made from do, for the person and for a request confined to a folder apart.
    #[test]
    fn a_kept_build_follows_the_files_beside_the_document() {
        use crate::file_access::{AutomationRoots, confine};
        use crate::imagery::{Rgba8, to_png};
        const IMAGE: &str = "A 64.png";
        const RULES: &str = "../rules.fea";

        let outer = std::env::temp_dir().join(format!("glyphcraft-proof-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outer);
        let dir = outer.join("font");
        std::fs::create_dir_all(&dir).unwrap();
        let image = |step: usize| {
            let pixels = (0..64 * 64).flat_map(|i| [(i * step % 251) as u8, 0, 0, 255]).collect();
            std::fs::write(dir.join(IMAGE), to_png(&Rgba8 { width: 64, height: 64, pixels }).unwrap()).unwrap();
        };
        let rules = |text: &str| std::fs::write(dir.join(RULES), text).unwrap();
        image(0);
        rules("sub a by b;\n");
        let font = Session::with_document().font().unwrap().clone();
        let mut s = Session::new();
        s.add_document(font, Some(dir.join("Font.glyphcraft"))).unwrap();
        s.execute("font.features.addFeature", &json!({"tag": "liga", "code": format!("include({RULES});")})).unwrap();
        s.edit("icolor layer", |font| {
            let mut l = glyphcraft_model::Layer::new("m01", 600.0);
            l.id = "x1".into();
            font.glyph_mut("A")?.layers.push(l);
            Ok(())
        })
        .unwrap();
        s.execute("layer.convertToIColor", &json!({"glyph": "A", "layer": "x1", "size": 64})).unwrap();
        s.execute("layer.setIColorImage", &json!({"glyph": "A", "layer": "x1", "path": IMAGE})).unwrap();

        let none = json!({});
        let p = Params::new("font.proof", &none).unwrap();
        let build = |s: &mut Session, shaped: bool| build_document(s, &p, shaped).map(|built| built.bytes);
        // With layout tables or without, what changes, and whether the build still stands.
        let steps: [(bool, &dyn Fn(), bool); 6] = [
            (true, &|| {}, true),
            (true, &|| image(1), false),
            (true, &|| rules("sub a by b;\nsub b by c;\n"), false),
            (false, &|| {}, true),
            (false, &|| image(3), false),
            (false, &|| rules("sub a by c;\nsub b by c;\nsub c by d;\n"), true),
        ];
        for (at, (shaped, change, stands)) in steps.into_iter().enumerate() {
            let before = build(&mut s, shaped).unwrap();
            change();
            let after = build(&mut s, shaped).unwrap();
            assert_eq!(Arc::ptr_eq(&before, &after), stands, "step {at}");
            assert_eq!(before == after, stands, "step {at}: the font shows the change");
        }

        // The rules lie outside the folder the request may read.
        build(&mut s, true).unwrap();
        let roots = AutomationRoots::new(Some(&dir), Some(&dir)).unwrap();
        assert!(confine(roots.as_ref(), || build(&mut s, true)).is_err(), "the person's build was served");

        // Too large to follow: nothing tells whether a build with layout tables still stands.
        rules(&format!("{}sub a by b;\n", "# filler\n".repeat(600_000)));
        for (shaped, stands) in [(true, false), (false, true)] {
            let before = build(&mut s, shaped).unwrap();
            assert_eq!(Arc::ptr_eq(&before, &build(&mut s, shaped).unwrap()), stands, "with layout tables: {shaped}");
        }
        std::fs::remove_dir_all(&outer).unwrap();
    }

    /// The document's proof is compiled in memory, names its glyphs as the document does, comes back without a file and
    /// is not compiled again while the document stays as it is (M13.67).
    #[test]
    fn a_document_proof_is_built_in_memory_and_returned() {
        let mut s = Session::with_document();
        let rect = json!([{"x": 60.0, "y": 0.0}, {"x": 540.0, "y": 0.0}, {"x": 540.0, "y": 700.0}, {"x": 60.0, "y": 700.0}]);
        s.execute("path.addPath", &json!({"glyph": "A", "nodes": rect})).unwrap();
        s.execute("glyph.newGlyph", &json!({"name": "a-cy"})).unwrap();
        let one = s.execute("font.proof", &json!({"document": true, "layout": "outline", "glyphs": ["A"]})).unwrap();
        assert_eq!(one["proofs"][0]["pages"], 1);
        let data = base64::engine::general_purpose::STANDARD.decode(one["proofs"][0]["dataBase64"].as_str().unwrap()).unwrap();
        assert!(data.starts_with(b"%PDF-"));
        // The document's own name picks the glyph, whatever the compiled font calls it.
        let cyrillic = s.execute("font.proof", &json!({"document": true, "layout": "outline", "glyphs": ["A", "a-cy"]})).unwrap();
        assert_eq!(cyrillic["proofs"][0]["pages"], 2);

        let first = s.slot_mut::<KeptBuild>().0.get().map(|(k, b)| (k.clone(), b.bytes.clone())).unwrap();
        s.execute("font.proof", &json!({"document": true, "layout": "palette"})).unwrap();
        let again = s.slot_mut::<KeptBuild>().0.get().map(|(_, b)| b.bytes.clone()).unwrap();
        assert!(Arc::ptr_eq(&first.1, &again), "an unchanged document is not compiled again");
        s.execute("path.addPath", &json!({"glyph": "A", "nodes": rect})).unwrap();
        s.execute("font.proof", &json!({"document": true, "layout": "palette"})).unwrap();
        assert_ne!(s.slot_mut::<KeptBuild>().0.get().map(|(k, _)| k.1), Some(first.0.1), "an edit builds the document again");

        for (bad, why) in [
            (json!({"document": true, "fonts": ["a.ttf"], "layout": "palette"}), "fonts"),
            (json!({"document": true, "layout": "palette", "format": "svg"}), "per page"),
            (json!({"document": true, "layout": "palette", "master": "Nope"}), "no master"),
            (json!({"document": true, "layout": "palette", "instance": "Nope"}), "no static instance"),
            (json!({"fonts": ["a.ttf"], "layout": "palette", "master": "Regular"}), "cannot open"),
        ] {
            let e = s.execute("font.proof", &bad).unwrap_err().to_string();
            assert!(e.contains(why), "{bad}: {e}");
        }
        let e = Session::new().execute("font.proof", &json!({"document": true, "layout": "palette"})).unwrap_err();
        assert!(!e.to_string().is_empty(), "no document, no proof");
    }

    #[test]
    fn page_files_are_numbered_with_at_least_three_digits() {
        let base = Path::new("/out/A.proof.svg");
        assert_eq!(page_paths(base, 1), vec![PathBuf::from("/out/A.proof.svg")]);
        let many = page_paths(base, 2);
        assert_eq!(many, vec![PathBuf::from("/out/A.proof-001.svg"), PathBuf::from("/out/A.proof-002.svg")]);
        assert_eq!(page_paths(base, 1200).last(), Some(&PathBuf::from("/out/A.proof-1200.svg")));
    }
}
