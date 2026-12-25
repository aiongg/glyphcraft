//! Export Window Contents (M13.68). Row: `file.exportWindowContents`.
//!
//! The shell keeps its tabs, so the command takes a tab's contents as parameters: its text as a
//! display string, its master, the layers picked for its glyphs, its direction, kerning mode and
//! line width; with `features`, `script` or `language` it is shaped through the preview font, with `instance` it is
//! interpolated, and with `color` colour glyphs are drawn in colour. The text is laid out as Edit View lays it out
//! (`glyphcraft_textlayout::layout`) and drawn with the proof writers (`glyphcraft_proof::write_vector`; a PDF with
//! colour glyphs by the artwork writer, `export_profiles::placed_pdf`):
//!
//! - PDF: the glyphs filled black, like the preview of the text.
//! - SVG: the editing view, with each glyph in a light fill and a thin contour, and the edited
//!   glyphs' nodes, handles and guides (their own and their master's), and with `images` their placed images.
//!
//! The page spans every glyph's advance from the master's descender to its ascender, widened to
//! the outlines, with a tenth of the em around it. Guides are drawn across the page.
//!
//! Without a `size`, the master's or the font's `Point To Unit Ratio` sets the scale (that many
//! font units make one point, `clipboard_scale::ratio`), else one point per unit.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_fontinfo::target;
use glyphcraft_geom::{BezPath, PathEl, Point, Rect, Shape as _};
use glyphcraft_model::guide_follow::{Holder, placed};
use glyphcraft_model::{Font, Guide, Layer, Master, NodeKind, Shape, metric};
use glyphcraft_proof::{Mark, Segment, VectorArt, VectorFormat, VectorGlyph, VectorInk, VectorPage};
use glyphcraft_textlayout::{Direction, KerningMode, LENGTH_RANGE, Options, Shaping, Text};
use serde_json::{Value, json};

use super::export_profiles::{PlacedArt, placed_pdf};
use super::preview_line::{Features, features, palette, shaper_for};
use super::*;
use crate::EngineError;
use crate::color_drawing::{ColorFiles, Content, Held, Mode, Sources, cell_mode, content, has_color};
use crate::interp_cache::{SessionInterpExt as _, view_master_id};
use crate::params::Params;
use crate::prelude::*;
use crate::preview_shapers::PreviewPlace;

/// Longest display string, in bytes; the tab's item limit applies after it.
pub const MAX_TEXT_BYTES: usize = 1 << 20;
/// Allowed em sizes, in points.
pub const SIZE_RANGE: std::ops::RangeInclusive<f64> = 1.0..=10_000.0;
/// Most entries of `layers` and of `edited`.
const MAX_PICKS: usize = glyphcraft_textlayout::MAX_ITEMS;
/// The space left around the drawing, as a fraction of the em.
const MARGIN_EM: f64 = 0.1;
/// Most pixels a placed image is decoded to.
const MAX_IMAGE_PIXELS: u64 = 1 << 24;
/// Most bytes of placed images one SVG embeds; those past it are left out with a warning.
const MAX_IMAGE_BYTES: usize = 64 << 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "file.exportWindowContents",
            "Export Window Contents…",
            ["File", "Export"],
            None,
            "{text: string (the tab's text as a display string: characters, /name for a glyph by name, line breaks), format: \"pdf\"|\"svg\", master?: id or name (default: the first master), layers?: {glyph: layer id} (glyphs shown in another layer than their master's), direction?: \"ltr\"|\"rtl\"|\"ttb\" (default ltr), kerning?: \"none\"|\"kerning\"|\"locked\" (default kerning), lineWidth?: font units (where lines wrap, 1 to 1000000, default 10000), edited?: [item index] (SVG: the glyphs that show nodes, handles and guides; default every glyph), size?: points per em (1 to 10000, default the units per em divided by the master's or font's Point To Unit Ratio, else the units per em: one point per unit; scaled down so no side passes 14400 points), features?: [tags], script?: tag, language?: tag (any of the three shapes the text through the preview font), instance?: id|name|index (a static instance the tab shows; not with `master` or `layers`), color?: bool (color glyphs in color, as Font View cells draw them; a color layer picked in `layers` draws itself), palette?: index from 0 (with color), images?: bool (SVG: the placed images of the edited glyphs, behind the glyphs at their opacity and crop), path?: file} write what a tab shows as one vector page. The text is laid out as Edit View lays it out. PDF fills the glyphs black, like the preview; SVG draws the editing view: each glyph in a light fill with a thin contour (with `color`, a color glyph is its drawing in both formats instead), and on the edited glyphs their nodes (filled squares on the curve, open circles off it), handles, and guides (the layer's own and its master's) across the page. Open paths are not filled. The page spans every glyph's advance from the master's descender to its ascender, widened to the outlines, with a tenth of the em around it. Glyphs the font lacks take room and draw nothing. Without a path the file comes back as dataBase64 → {format, width, height (points), scale (points per unit), glyphs: [names drawn, in text order], warnings, bytes, path? | dataBase64?}",
            has_doc,
            export_window
        ).files(const { &[FileParam::write("path")] }).writes_files(),
    ]
}

/// Where the tab's text puts one glyph.
struct Drawn<'f> {
    name: &'f str,
    layer: &'f Layer,
    x: f64,
    y: f64,
    /// Its text item, for `edited`.
    item: usize,
}

fn export_window(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("file.exportWindowContents", v)?;
    let format = match p.str("format")? {
        "pdf" => VectorFormat::Pdf,
        "svg" => VectorFormat::Svg,
        other => return Err(p.bad(format!("`format` must be \"pdf\" or \"svg\", got \"{}\"", other.chars().take(64).collect::<String>()))),
    };
    let text = p.str("text")?;
    if text.is_empty() {
        return Err(p.bad("`text` is empty"));
    }
    if text.len() > MAX_TEXT_BYTES {
        return Err(p.bad(format!("`text` is longer than {MAX_TEXT_BYTES} bytes")));
    }
    let direction = match p.opt_str("direction")? {
        None | Some("ltr") => Direction::Ltr,
        Some("rtl") => Direction::Rtl,
        Some("ttb") => Direction::Vertical,
        Some(other) => {
            return Err(p.bad(format!("`direction` must be \"ltr\", \"rtl\" or \"ttb\", got \"{}\"", other.chars().take(64).collect::<String>())));
        }
    };
    let kerning = match p.opt_str("kerning")? {
        None => KerningMode::Kerning,
        Some(name) => KerningMode::from_name(name).ok_or_else(|| {
            p.bad(format!("`kerning` must be \"none\", \"kerning\" or \"locked\", got \"{}\"", name.chars().take(64).collect::<String>()))
        })?,
    };
    let line_width = p.opt_f64("lineWidth")?.unwrap_or(glyphcraft_textlayout::DEFAULT_LINE_WIDTH);
    if !LENGTH_RANGE.contains(&line_width) {
        return Err(p.bad(format!("`lineWidth` must be from {} to {} units", LENGTH_RANGE.start(), LENGTH_RANGE.end())));
    }
    let path = match p.opt_str("path")? {
        Some(path) if path.trim().is_empty() => return Err(p.bad("`path` is empty")),
        Some(path) => Some(PathBuf::from(path)),
        None => None,
    };
    let layers = layer_picks(&p)?;
    let asked = features(&p)?;
    let color = p.bool_or("color", false)?;
    let images = p.bool_or("images", false)?;
    let doc_font = Arc::clone(&s.doc()?.font);
    let instance = instance_of(&p, &doc_font)?;
    let index = if kerning.shows_kerning() && instance.is_none() { Some(s.kern_index()?) } else { None };
    // The master the text is read and coloured by; an instance is drawn from its own view's.
    let home = match p.opt_str("master")? {
        Some(m) => doc_font
            .masters
            .iter()
            .find(|x| x.id == m)
            .or_else(|| doc_font.masters.iter().find(|x| x.name == m))
            .ok_or_else(|| p.bad(format!("no master has the id or name `{m}`")))?,
        None => doc_font.masters.first().ok_or_else(|| p.bad("the font has no master"))?,
    };
    let palette = palette(&p, &doc_font, &home.id, color)?;
    let tab_text = Text::from_display_string(&doc_font, text).map_err(|e| p.bad(e.to_string()))?;
    let edited = edited_items(&p, tab_text.len())?;

    let mut warnings = Vec::new();
    let place = match instance {
        Some(i) => PreviewPlace::Instance(i),
        None => PreviewPlace::Master(home.id.clone()),
    };
    let shaper = match &asked {
        Some(f) => shaper_for(s, &place, f, &mut warnings)?,
        None => None,
    };
    let shaping = match (&shaper, &asked) {
        (Some(shaper), Some(Features { active, localized })) => Some(Shaping { shaper, active, localized: *localized }),
        _ => None,
    };
    let options =
        Options { direction, kerning, line_width, index: index.as_deref(), layers: Some(&layers), shaping, cursive: true, ..Default::default() };

    let (font, master_id) = match instance {
        None => (Arc::clone(&doc_font), home.id.clone()),
        Some(i) => {
            // The glyphs to interpolate: the text's own and the ones they shape to.
            let plain = Options { direction, line_width, shaping, ..Default::default() };
            let layout = glyphcraft_textlayout::layout(&doc_font, &home.id, &tab_text, &plain).map_err(|e| p.bad(e.to_string()))?;
            let mut seen = HashSet::new();
            let typed = (0..tab_text.len()).filter_map(|i| tab_text.item_glyph(i));
            let shaped = layout.placed.iter().flat_map(|g| g.glyph.as_deref().into_iter().chain(g.extra.iter().map(|(n, ..)| n.as_ref())));
            let names: Vec<String> = typed.chain(shaped).filter(|n| seen.insert(n.to_string())).map(str::to_string).collect();
            let view = if color { s.instance_color_view(i, &names) } else { s.instance_view(i, &names) }.map_err(|e| e.refusing(|why| p.bad(why)))?;
            (view, view_master_id(i))
        }
    };
    let font: &Font = &font;
    let master = font.masters.iter().find(|m| m.id == master_id).ok_or_else(|| p.bad("the font has no master"))?;
    let upm = f64::from(font.units_per_em.max(1));
    let size = match p.opt_f64("size")? {
        Some(size) if !SIZE_RANGE.contains(&size) => {
            return Err(p.bad(format!("`size` must be from {} to {} points per em", SIZE_RANGE.start(), SIZE_RANGE.end())));
        }
        Some(size) => size,
        // Point To Unit Ratio gives the font units in one point.
        None => super::clipboard_scale::ratio(font, &master.id).map_or(upm, |ratio| upm / ratio).clamp(*SIZE_RANGE.start(), *SIZE_RANGE.end()),
    };
    let layout = glyphcraft_textlayout::layout(font, &master.id, &tab_text, &options).map_err(|e| p.bad(e.to_string()))?;
    if let Some(error) = &layout.shaping_error {
        warnings.push(error.clone());
    }

    // What is drawn where, in font units.
    let mut drawn = Vec::new();
    for (item, placed) in layout.placed.iter().enumerate() {
        let first = placed.glyph.as_deref().map(|g| (g, placed.x, placed.y));
        for (name, x, y) in first.into_iter().chain(placed.extra.iter().map(|(g, x, y)| (g.as_ref(), *x, *y))) {
            if let Some((name, layer)) = shown_layer(font, master, &layers, name) {
                drawn.push(Drawn { name, layer, x, y, item });
            }
        }
    }

    // The colour drawing of each glyph that has one, by glyph and layer.
    let mut colors: HashMap<(&str, &str), Content> = HashMap::new();
    if color {
        // A layered font draws its own masters whatever the instance.
        let cells = match cell_mode(&doc_font, &home.id, false) {
            layered @ Mode::Layered { .. } => (doc_font.as_ref(), layered),
            Mode::Layers { kind, .. } => (font, Mode::Layers { master: master.id.clone(), kind }),
        };
        let assets: Arc<dyn glyphcraft_color::AssetStore> = s.files_seen();
        let mut files = ColorFiles::default();
        let mut held = Held::default();
        let mut looked_at = HashSet::new();
        let mut crowded = false;
        for d in &drawn {
            let key = (d.name, d.layer.id.as_str());
            if !looked_at.insert(key) {
                continue;
            }
            crate::work::check()?;
            let mut src = Sources { assets: assets.as_ref(), files: &mut files, text: crate::color_drawing::TEXT, palette };
            let found = if layers.get(d.name).is_some_and(|id| *id == d.layer.id) {
                // A colour layer picked for the glyph is drawn itself; another layer in black.
                glyphcraft_color::layers::kind(d.layer).and_then(|kind| {
                    let mode = Mode::Layers { master: master.id.clone(), kind };
                    content(font, font.glyph(d.name)?, &mode, Some(d.layer), &mut src)
                })
            } else {
                let (source, mode) = (cells.0, &cells.1);
                source.glyph(d.name).filter(|g| has_color(g, mode)).and_then(|g| content(source, g, mode, None, &mut src))
            };
            if let Some(found) = found.filter(|c| !c.is_empty()) {
                if held.take(&found) {
                    colors.insert(key, found);
                } else {
                    crowded = true;
                }
            }
        }
        if crowded {
            warnings.push("some color glyphs are drawn as outlines: the page's images are too large together".to_string());
        }
    }

    let mut outlines: HashMap<(&str, &str), Option<(usize, BezPath)>> = HashMap::new();
    let mut glyphs: Vec<VectorGlyph> = Vec::new();
    let ascender = font.metric_pos(master, metric::ASCENDER, upm * 0.8);
    let descender = font.metric_pos(master, metric::DESCENDER, -upm * 0.2);
    let (low, high) = (descender.min(ascender), descender.max(ascender));
    let mut frame: Option<Rect> = None;
    let mut widen = |r: Rect| frame = Some(frame.map_or(r, |f| f.union(r)));
    // Advances of the items that draw nothing (missing characters) still take room.
    for placed in &layout.placed {
        if placed.glyph.is_none() && placed.advance > 0.0 {
            widen(Rect::new(placed.x, placed.y + low, placed.x + placed.advance, placed.y + high));
        }
    }
    // The colour drawings as SVG, and where each reaches.
    let mut art: Vec<VectorArt> = Vec::new();
    let mut art_of: HashMap<(&str, &str), (usize, Rect)> = HashMap::new();
    if format == VectorFormat::Svg {
        for d in &drawn {
            let key = (d.name, d.layer.id.as_str());
            let Some(found) = colors.get(&key) else { continue };
            if art_of.contains_key(&key) {
                continue;
            }
            match super::glyph_artwork::fragment(found, upm, &format!("x{}-", art.len())) {
                Ok((svg, bounds)) => {
                    art_of.insert(key, (art.len(), bounds));
                    art.push(VectorArt { name: Some(d.name.to_string()), svg });
                }
                Err(e) => warnings.push(format!("glyph `{}` is not drawn in color: {e}", d.name)),
            }
        }
        colors.retain(|key, _| art_of.contains_key(key));
    }
    let pictures = if images && format == VectorFormat::Svg {
        placed_images(s, &drawn, edited.as_ref(), &mut art, &mut warnings)
    } else {
        if images {
            warnings.push("placed images are drawn in SVG only".to_string());
        }
        Vec::new()
    };
    for (_, d, reach) in &pictures {
        if let Some(d) = drawn.get(*d) {
            widen(Rect::new(d.x + reach.x0, d.y + reach.y0, d.x + reach.x1, d.y + reach.y1));
        }
    }
    for d in &drawn {
        let key = (d.name, d.layer.id.as_str());
        if let Some(b) = colors.get(&key).and_then(color_bounds) {
            widen(Rect::new(d.x + b.x0, d.y + b.y0, d.x + b.x1, d.y + b.y1));
        }
        if let Entry::Vacant(slot) = outlines.entry(key) {
            let entry = match glyphcraft_render::layer_outline(font, d.layer) {
                Ok(outline) => {
                    let outline = glyphcraft_render::closed_contours(&outline);
                    let index = glyphs.len();
                    glyphs.push(VectorGlyph { name: d.name.to_string(), segments: segments(&outline) });
                    Some((index, outline))
                }
                Err(e) => {
                    warnings.push(format!("glyph `{}` is not drawn: {e}", d.name));
                    None
                }
            };
            slot.insert(entry);
        }
        let width = if d.layer.width.is_finite() { d.layer.width.max(0.0) } else { 0.0 };
        widen(Rect::new(d.x, d.y + low, d.x + width, d.y + high));
        if let Some(Some((_, outline))) = outlines.get(&key)
            && !outline.elements().is_empty()
        {
            let b = outline.bounding_box();
            widen(Rect::new(d.x + b.x0, d.y + b.y0, d.x + b.x1, d.y + b.y1));
        }
    }
    let Some(frame) = frame else { return Err(p.bad("the text draws nothing")) };
    if ![frame.x0, frame.y0, frame.x1, frame.y1].iter().all(|v| v.is_finite()) {
        return Err(p.bad("the text has a coordinate or metric that is not a finite number"));
    }
    let frame = frame.inflate(upm * MARGIN_EM, upm * MARGIN_EM);
    let max_side = *glyphcraft_proof::VECTOR_PAGE_SIDE.end();
    let longest = frame.width().max(frame.height());
    let scale = if longest * size / upm > max_side { max_side / longest } else { size / upm };
    let page_w = (frame.width() * scale).clamp(1.0, max_side);
    let page_h = (frame.height() * scale).clamp(1.0, max_side);
    let to_page = |x: f64, y: f64| [(x - frame.x0) * scale, (frame.y1 - y) * scale];

    let mut marks = Marks::default();
    for (index, d, _) in &pictures {
        if let Some(d) = drawn.get(*d) {
            let [x, y] = to_page(d.x, d.y);
            marks.push(Mark::Art { art: *index, x, y })?;
        }
    }
    let mut names = Vec::with_capacity(drawn.len());
    for d in &drawn {
        names.push(d.name);
        let key = (d.name, d.layer.id.as_str());
        let [x, y] = to_page(d.x, d.y);
        if let Some((index, _)) = art_of.get(&key) {
            marks.push(Mark::Art { art: *index, x, y })?;
        } else if let Some(Some((glyph, _))) = outlines.get(&key) {
            marks.push(Mark::Glyph { glyph: *glyph, x, y })?;
        }
    }
    let outlined = format == VectorFormat::Svg;
    if outlined {
        let mut seen = HashSet::new();
        for d in drawn.iter().filter(|d| edited.as_ref().is_none_or(|e| e.contains(&d.item))) {
            let local = d.layer.info.guides.iter().map(|g| (Holder::Layer, g));
            for (holder, g) in local.chain(master.guides.iter().map(|g| (Holder::Master, g))) {
                if let Some((from, to)) = guide_line(&placed(g, holder, d.layer.width), |x, y| to_page(d.x + x, d.y + y), [page_w, page_h])
                    && seen.insert(key_of(from, to))
                {
                    marks.push(Mark::Line { from, to, ink: VectorInk::Guide })?;
                }
            }
        }
        for d in drawn.iter().filter(|d| edited.as_ref().is_none_or(|e| e.contains(&d.item))) {
            nodes(d.layer, |x, y| to_page(d.x + x, d.y + y), &mut marks)?;
        }
    }

    let page = VectorPage {
        title: if font.family_name.is_empty() { "Window".to_string() } else { font.family_name.clone() },
        size: [page_w, page_h],
        scale,
        outlined,
        glyphs,
        art,
        marks: marks.0,
    };
    let bytes = if format == VectorFormat::Pdf && !colors.is_empty() {
        let placed: Vec<(&str, [f64; 2], PlacedArt)> = drawn
            .iter()
            .filter_map(|d| {
                let key = (d.name, d.layer.id.as_str());
                let [x, y] = to_page(d.x, d.y);
                let art = match colors.get(&key) {
                    Some(Content::Items(items)) => PlacedArt::Items(items),
                    Some(Content::Bitmap { bitmap, place }) => PlacedArt::Bitmap { image: &bitmap.image, place: *place },
                    None => PlacedArt::Outline(outlines.get(&key)?.as_ref().map(|(_, outline)| outline)?),
                };
                Some((d.name, [x, page_h - y], art))
            })
            .collect();
        placed_pdf([page_w, page_h], scale, &placed).map_err(|e| p.bad(e))?
    } else {
        glyphcraft_proof::write_vector(&page, format)?
    };
    let extension = if format == VectorFormat::Pdf { "pdf" } else { "svg" };
    let mut out = json!({
        "format": extension,
        "width": page_w,
        "height": page_h,
        "scale": scale,
        "glyphs": names,
        "warnings": warnings,
        "bytes": bytes.len(),
    });
    if let Value::Object(m) = &mut out {
        match &path {
            Some(path) => {
                super::file_io::write_output(path, &bytes, &super::file_io::OutputRequest::default())?;
                m.insert("path".into(), json!(path.to_string_lossy()));
            }
            None => {
                m.insert("dataBase64".into(), json!(base64::engine::general_purpose::STANDARD.encode(&bytes)));
            }
        }
    }
    Ok(out)
}

/// `instance`: a static instance, which leaves no master and no layer to pick.
fn instance_of(p: &Params, font: &Font) -> Result<Option<usize>> {
    let Some(raw) = p.get("instance") else { return Ok(None) };
    if p.get("master").is_some() || p.get("layers").is_some() {
        return Err(p.bad("`instance` is drawn from its own master: give no `master` and no `layers`"));
    }
    let index = target::parse(raw).and_then(|r| target::instance(font, &r)).map_err(|e| p.bad(format!("`instance`: {e}")))?;
    if font.instances.get(index).is_some_and(|i| i.kind.as_deref() == Some("variable")) {
        return Err(p.bad(format!("instance {index} is a variable font setting, not a static instance")));
    }
    Ok(Some(index))
}

/// Where a colour drawing reaches around its glyph's origin.
fn color_bounds(content: &Content) -> Option<Rect> {
    let r = match content {
        Content::Items(items) => glyphcraft_render::color::artwork::bounds(items)?,
        Content::Bitmap { bitmap, place } => {
            place.transform_rect_bbox(Rect::new(0.0, 0.0, f64::from(bitmap.image.width), f64::from(bitmap.image.height)))
        }
    };
    [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite()).then_some(r)
}

/// The placed images of the edited glyphs' layers, added to `art`: for each placement the drawing, the index in `drawn`
/// and where it reaches around the origin. An iColor or svg layer's image is its colour drawing, not one of these.
fn placed_images(
    s: &mut Session,
    drawn: &[Drawn<'_>],
    edited: Option<&HashSet<usize>>,
    art: &mut Vec<VectorArt>,
    warnings: &mut Vec<String>,
) -> Vec<(usize, usize, Rect)> {
    use glyphcraft_color::ColorLayerKind;
    let assets = s.assets();
    let mut known: HashMap<(&str, &str), Option<(usize, Rect)>> = HashMap::new();
    let mut bytes = 0usize;
    let mut out = Vec::new();
    for (at, d) in drawn.iter().enumerate() {
        if edited.is_some_and(|e| !e.contains(&d.item)) {
            continue;
        }
        let found = known.entry((d.name, d.layer.id.as_str())).or_insert_with(|| {
            let kind = glyphcraft_color::layers::kind(d.layer);
            if matches!(kind, Some(ColorLayerKind::IColor(_) | ColorLayerKind::Svg)) {
                return None;
            }
            let image = d.layer.info.image.as_ref()?;
            let path = image.path.as_deref()?;
            let id = format!("i{}", art.len());
            match image_svg(assets.as_ref(), image, &assets.on_layer(&d.layer.master, path), &id) {
                Ok((svg, reach)) if bytes.saturating_add(svg.len()) <= MAX_IMAGE_BYTES => {
                    bytes += svg.len();
                    art.push(VectorArt { name: None, svg });
                    Some((art.len() - 1, reach))
                }
                Ok(_) => {
                    warnings.push(format!("the image of `{}` is left out: the images are too large together", d.name));
                    None
                }
                Err(e) => {
                    warnings.push(format!("the image of `{}` is not drawn: {e}", d.name));
                    None
                }
            }
        });
        if let Some((index, reach)) = found {
            out.push((*index, at, *reach));
        }
    }
    out
}

/// One placed image as SVG elements in font units (y up), with its crop and opacity, and where it reaches.
fn image_svg(
    assets: &dyn glyphcraft_color::AssetStore,
    image: &glyphcraft_model::Image,
    path: &str,
    id: &str,
) -> std::result::Result<(String, Rect), String> {
    let bytes = assets.read(path).map_err(|e| e.to_string())?;
    let pixels = glyphcraft_imagery::decode_rgba(&bytes, MAX_IMAGE_PIXELS).map_err(|e| e.to_string())?;
    let (w, h) = (f64::from(pixels.width), f64::from(pixels.height));
    let geom = glyphcraft_tools::image::ImageGeom::new(image, Some((w, h)));
    let shown = geom.visible().ok_or("its placement or crop leaves nothing to draw")?;
    let reach = geom.affine.transform_rect_bbox(shown);
    let c = geom.affine.as_coeffs();
    if !c.iter().chain(&[reach.x0, reach.y0, reach.x1, reach.y1]).all(|v| v.is_finite()) {
        return Err("it is not placed at finite coordinates".into());
    }
    // The opacity an image with none has on the canvas.
    let alpha = image.alpha.filter(|a| a.is_finite()).unwrap_or(50.0).clamp(0.0, 100.0) / 100.0;
    let png = base64::engine::general_purpose::STANDARD.encode(glyphcraft_imagery::to_png(&pixels).map_err(|e| e.to_string())?);
    let svg = format!(
        r#"<g xmlns:xlink="http://www.w3.org/1999/xlink" transform="matrix({} {} {} {} {} {})" opacity="{alpha}"><clipPath id="{id}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath><g clip-path="url(#{id})"><image width="{w}" height="{h}" preserveAspectRatio="none" transform="matrix(1 0 0 -1 0 {h})" xlink:href="data:image/png;base64,{png}"/></g></g>"#,
        c[0],
        c[1],
        c[2],
        c[3],
        c[4],
        c[5],
        shown.x0,
        shown.y0,
        shown.width(),
        shown.height(),
    );
    Ok((svg, reach))
}

/// `layers`: glyph name → layer id.
fn layer_picks(p: &Params) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    let Some(map) = p.opt_object("layers")? else { return Ok(out) };
    if map.len() > MAX_PICKS {
        return Err(p.bad(format!("`layers` names at most {MAX_PICKS} glyphs")));
    }
    for (glyph, layer) in map {
        let Some(id) = layer.as_str() else { return Err(p.bad(format!("`layers.{glyph}` must be a layer id"))) };
        out.insert(glyph.clone(), id.to_string());
    }
    Ok(out)
}

/// `edited`: item indices of the text; `None` when every glyph is edited.
fn edited_items(p: &Params, items: usize) -> Result<Option<HashSet<usize>>> {
    let Some(list) = p.opt_array("edited")? else { return Ok(None) };
    if list.len() > MAX_PICKS {
        return Err(p.bad(format!("`edited` lists at most {MAX_PICKS} items")));
    }
    let mut out = HashSet::with_capacity(list.len());
    for v in list {
        match v.as_u64().and_then(|i| usize::try_from(i).ok()) {
            Some(i) if i < items => {
                out.insert(i);
            }
            _ => return Err(p.bad(format!("`edited` holds item indices below {items}, not {v}"))),
        }
    }
    Ok(Some(out))
}

/// The layer a tab shows for `name`: the one `layers` picks when the glyph has it, else its
/// layer of the master. The UI's canvas picks it the same way.
fn shown_layer<'f>(font: &'f Font, master: &Master, layers: &BTreeMap<String, String>, name: &str) -> Option<(&'f str, &'f Layer)> {
    let glyph = font.glyph(name)?;
    let picked = layers.get(name).and_then(|id| glyph.layers.iter().find(|l| l.id == *id));
    picked.or_else(|| glyph.layer(&master.id)).map(|l| (glyph.name.as_str(), l))
}

/// `path` as the proof's writers take an outline.
pub(super) fn segments(path: &BezPath) -> Vec<Segment> {
    let xy = |p: Point| [p.x, p.y];
    path.elements()
        .iter()
        .map(|el| match *el {
            PathEl::MoveTo(p) => Segment::Move(xy(p)),
            PathEl::LineTo(p) => Segment::Line(xy(p)),
            PathEl::QuadTo(c, p) => Segment::Quad(xy(c), xy(p)),
            PathEl::CurveTo(a, b, p) => Segment::Cubic(xy(a), xy(b), xy(p)),
            PathEl::ClosePath => Segment::Close,
        })
        .collect()
}

/// The marks of the page, within the writers' limit.
#[derive(Default)]
struct Marks(Vec<Mark>);

impl Marks {
    fn push(&mut self, mark: Mark) -> Result<()> {
        if self.0.len() >= glyphcraft_proof::MAX_VECTOR_MARKS {
            return Err(EngineError::Unsupported(format!(
                "drawing more than {} glyphs, nodes, handles and guides on one page; export less text or fewer edited glyphs",
                glyphcraft_proof::MAX_VECTOR_MARKS
            )));
        }
        self.0.push(mark);
        Ok(())
    }
}

/// The nodes and handles of the layer's paths, where the outline has them; `at` turns font units around the glyph's origin
/// into page points. A handle joins a control point to the on-curve point next to it, and two
/// control points of a quadratic run to each other.
fn nodes(layer: &Layer, at: impl Fn(f64, f64) -> [f64; 2], marks: &mut Marks) -> Result<()> {
    for shape in &layer.shapes {
        let Shape::Path(path) = shape else { continue };
        let path = path.resolved();
        let ns = &path.nodes;
        let count = ns.len();
        let off = |i: usize| ns.get(i).is_some_and(|n| n.kind == NodeKind::OffCurve);
        // The first on-curve kind at or after each node, going round the path once.
        let mut run_ends: Vec<Option<NodeKind>> = vec![None; count];
        let mut end = None;
        for k in (0..count).rev().chain((0..count).rev()) {
            if let Some(n) = ns.get(k).filter(|n| n.kind != NodeKind::OffCurve) {
                end = Some(n.kind);
            }
            if let Some(slot) = run_ends.get_mut(k) {
                *slot = end;
            }
        }
        for (i, n) in ns.iter().enumerate() {
            let next = if i + 1 < count {
                Some(i + 1)
            } else if path.closed && count > 1 {
                Some(0)
            } else {
                None
            };
            let Some(j) = next else { continue };
            let Some(m) = ns.get(j) else { continue };
            let handle = match (off(i), off(j)) {
                (true, false) | (false, true) => true,
                // Two control points in a row: a handle only in a quadratic run (whose segment
                // ends in a qcurve node, or which has no on-curve node at all).
                (true, true) => run_ends.get(j).copied().flatten().is_none_or(|kind| kind == NodeKind::QCurve),
                (false, false) => false,
            };
            if handle {
                marks.push(Mark::Line { from: at(n.x, n.y), to: at(m.x, m.y), ink: VectorInk::Handle })?;
            }
        }
        for n in ns {
            marks.push(Mark::Node { at: at(n.x, n.y), on_curve: n.kind != NodeKind::OffCurve })?;
        }
    }
    Ok(())
}

/// The part of guide `g`, placed in its layer, inside a page of `size` points; `at` turns font units around the
/// glyph's origin into page points.
fn guide_line(g: &Guide, at: impl Fn(f64, f64) -> [f64; 2], size: [f64; 2]) -> Option<([f64; 2], [f64; 2])> {
    if ![g.x, g.y, g.angle].iter().all(|v| v.is_finite()) {
        return None;
    }
    let [px, py] = at(g.x, g.y);
    let rad = g.angle.to_radians();
    // Page y grows downwards, so the counter-clockwise angle turns the other way.
    let (dx, dy) = (rad.cos(), -rad.sin());
    let [w, h] = size;
    let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
    for (start, d, max) in [(px, dx, w), (py, dy, h)] {
        if d.abs() < 1e-12 {
            if !(0.0..=max).contains(&start) {
                return None;
            }
            continue;
        }
        let (a, b) = (-start / d, (max - start) / d);
        t0 = t0.max(a.min(b));
        t1 = t1.min(a.max(b));
    }
    if !(t0.is_finite() && t1.is_finite()) || t0 >= t1 {
        return None;
    }
    Some(([px + t0 * dx, py + t0 * dy], [px + t1 * dx, py + t1 * dy]))
}

/// A line rounded to a thousandth of a point, so a guide shown at the same place by several
/// glyphs is drawn once.
fn key_of(from: [f64; 2], to: [f64; 2]) -> [i64; 4] {
    let r = |v: f64| (v * 1000.0).round() as i64;
    let [a, b] = from;
    let [c, d] = to;
    [r(a), r(b), r(c), r(d)]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use super::*;

    fn guide(x: f64, y: f64, angle: f64) -> Guide {
        Guide { x, y, angle, ..Default::default() }
    }

    #[test]
    fn handles_of_a_long_contour_without_on_curve_points_take_linear_time() {
        use glyphcraft_model::{Node, Path};
        let nodes_in = (0..100_000i32).map(|i| Node::new(f64::from(i), 0.0, NodeKind::OffCurve)).collect();
        let mut layer = Layer::new("m01", 600.0);
        layer.shapes.push(Shape::Path(Path::new(true, nodes_in)));
        let mut marks = Marks::default();
        let start = std::time::Instant::now();
        nodes(&layer, |x, y| [x, y], &mut marks).unwrap();
        // A search round the contour for every point takes far longer.
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
        assert_eq!(marks.0.len(), 200_000, "a handle and a node for every point");
    }

    #[test]
    fn guides_cross_the_whole_page() {
        let id = |x: f64, y: f64| [x, 100.0 - y];
        // A horizontal guide at y = 40 runs from edge to edge.
        assert_eq!(guide_line(&guide(30.0, 40.0, 0.0), id, [200.0, 100.0]), Some(([0.0, 60.0], [200.0, 60.0])));
        // A vertical one, outside the page, is dropped.
        assert_eq!(guide_line(&guide(300.0, 0.0, 90.0), id, [200.0, 100.0]), None);
        // A diagonal through the page's centre meets two edges.
        let (from, to) = guide_line(&guide(100.0, 50.0, 45.0), id, [200.0, 100.0]).unwrap();
        assert!((from[0] - 50.0).abs() < 1e-9 && (from[1] - 100.0).abs() < 1e-9, "{from:?}");
        assert!((to[0] - 150.0).abs() < 1e-9 && to[1].abs() < 1e-9, "{to:?}");
        assert_eq!(guide_line(&guide(f64::NAN, 0.0, 0.0), id, [200.0, 100.0]), None);
    }
}
