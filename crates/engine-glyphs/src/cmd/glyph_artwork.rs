//! `font.glyphArtwork`: the colour drawings of many glyphs as data, as Font View cells and Edit View's tab draw them
//! (rows `color.preview.editViewOtherGlyphs`, `color.preview.paletteDrivesFontView`, `color.layered.masterColor`).
//!
//! The drawing itself is `crate::color_drawing`'s; this module writes it as SVG elements in font units.

use std::fmt::Write as _;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_geom::{Affine, Rect};
use glyphcraft_model::{Font, MAX_GLYPHS};
use glyphcraft_render::color::{artwork, artwork_svg};
use serde_json::{Value, json};

use super::glyph_outlines::{MAX_OUTLINES, followed_since, font_at, location_of, same_frame, unchanged};
use super::*;
use crate::color_drawing::{ColorFiles, Content, Mode, Source, Sources, cell_mode, content_from, data_key, has_color, mode, stamp};
use crate::interp_cache::SessionInterpExt as _;
use crate::params::Params;

/// Pixels per em of the images that stand for gradients SVG cannot hold.
const IMAGE_PIXELS_PER_EM: f64 = 256.0;
/// Most bytes of one glyph's SVG; a larger drawing is left out with a warning.
const MAX_GLYPH_SVG: usize = 8 << 20;
/// A page ends once its SVG passes this many bytes.
const MAX_PAGE_SVG: usize = 16 << 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "font.glyphArtwork",
        "Describe Glyph Artwork",
        [],
        None,
        "{glyphs?: [names] (default every glyph, in font order), from?: index into that list (default 0), count?: 1-2000 (default 2000), master?: id (default the first master; the drawings Font View cells show), layer?: {glyph, id} (instead of `master`: the glyph being edited and its shown layer; the drawings Edit View's tab shows, in that layer's color kind, nothing for a plain master layer of a font that is not layered), location?: {axis tag: internal coordinate} (not with `layer`; axes left out take the master's coordinate), dark?: bool (Master Color Dark where a master has one, and white as the text color), palette?: index from 0 (default 0), since?: revision} the color drawings of glyphs, paged; with `since` (the current revision or one in the undo or redo history), a glyph whose drawing inputs have not changed since then is listed as {name, unchanged: true} only (a color file changed on disk is not noticed); it compares two revisions of the font, so ask without it for a layer, master, location, palette or dark you have not asked for before. `svg` is a `g` element in font units with y up, its ids starting with the key; `kind` says what it is drawn from: \"paint\" (palette or gradient layers, or a layered font's masters), \"svg\" (an svg layer's paths and paints), \"bitmap\" (an iColor image), \"none\" (draw the outline, as `font.glyphOutlines` gives it). A page ends early when its drawings grow large → {revision, master, palette, dark, glyphs: [{name, width (null when missing), kind, svg, box: [xMin, yMin, xMax, yMax] | null, key: string | null (the same for the same drawing), missing, warnings}], next: index of the next page | null}",
        has_doc,
        glyph_artwork
    )]
}

/// One drawing as SVG elements in font units (y up), every id starting with `ids`; `upm` sets the pixels of the images
/// that stand for gradients.
pub(super) fn fragment(content: &Content, upm: f64, ids: &str) -> std::result::Result<(String, Rect), String> {
    match content {
        Content::Items(items) => {
            let frame = artwork::bounds(items).ok_or("the drawing is empty")?;
            let svg = artwork_svg::fragment(items, frame, IMAGE_PIXELS_PER_EM / upm.max(1.0), ids).map_err(|e| e.to_string())?;
            Ok((svg, frame))
        }
        Content::Bitmap { bitmap, place } => {
            let (w, h) = (f64::from(bitmap.image.width), f64::from(bitmap.image.height));
            let frame = place.transform_rect_bbox(Rect::new(0.0, 0.0, w, h));
            if ![frame.x0, frame.y0, frame.x1, frame.y1].iter().all(|v| v.is_finite()) {
                return Err("the image is not placed at finite coordinates".into());
            }
            let png = glyphcraft_imagery::to_png(&bitmap.image).map_err(|e| e.to_string())?;
            // An image's rows run downwards from its top left.
            let c = (*place * Affine::translate((0.0, h)) * Affine::scale_non_uniform(1.0, -1.0)).as_coeffs();
            let mut svg = String::new();
            let _ = write!(
                svg,
                r#"<g xmlns:xlink="http://www.w3.org/1999/xlink"><image width="{w}" height="{h}" preserveAspectRatio="none" transform="matrix({} {} {} {} {} {})" xlink:href="data:image/png;base64,{}"/></g>"#,
                c[0],
                c[1],
                c[2],
                c[3],
                c[4],
                c[5],
                base64::engine::general_purpose::STANDARD.encode(png)
            );
            Ok((svg, frame))
        }
    }
}

/// How the drawings of a font are asked for.
#[derive(PartialEq)]
struct Asked {
    mode: Option<Mode>,
    /// The edited glyph and its shown layer's id.
    shown: Option<(String, String)>,
}

/// The mode `font` draws in: Edit View's for the shown layer, else Font View's on `master`.
fn asked(font: &Font, shown: Option<&(String, String)>, master: &str, dark: bool) -> Asked {
    let mode = match shown {
        Some((name, id)) => {
            font.glyph(name).and_then(|g| Some((g, g.layers.iter().find(|l| l.id == *id)?))).and_then(|(g, l)| mode(font, g, l, dark))
        }
        None => Some(cell_mode(font, master, dark)),
    };
    Asked { mode, shown: shown.cloned() }
}

fn glyph_artwork(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("font.glyphArtwork", v)?;
    let since = p.opt_int("since", 0, i64::MAX)?.and_then(|r| u64::try_from(r).ok());
    let dark = p.bool_or("dark", false)?;
    let (font, revision, then) = {
        let doc = s.doc()?;
        let then = match since {
            Some(r) => Some(font_at(doc, r).ok_or_else(|| p.bad(format!("`since`: revision {r} is not in the document's undo history")))?),
            None => None,
        };
        (Arc::clone(&doc.font), doc.revision, then)
    };
    let names: Vec<String> = match p.opt_glyphs("glyphs", &font)? {
        Some(list) => list,
        None => font.glyphs.iter().map(|g| g.name.clone()).collect(),
    };
    let from = p.opt_int("from", 0, MAX_GLYPHS as i64)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    let count = p.opt_int("count", 1, MAX_OUTLINES as i64)?.and_then(|n| usize::try_from(n).ok()).unwrap_or(MAX_OUTLINES);
    let page: Vec<String> = names.iter().skip(from).take(count).cloned().collect();

    let shown = match p.opt_object("layer")? {
        None => None,
        Some(layer) => {
            if p.get("master").is_some() || p.get("location").is_some() {
                return Err(p.bad("`layer` sets the master: give no `master` and no `location`"));
            }
            let text = |key: &str| layer.get(key).and_then(Value::as_str).ok_or_else(|| p.bad(format!("`layer.{key}` must be a string")));
            let (name, id) = (text("glyph")?, text("id")?);
            let glyph =
                font.glyph(name).ok_or_else(|| p.bad(format!("`layer`: there is no glyph `{}`", name.chars().take(64).collect::<String>())))?;
            let found = glyph.layers.iter().find(|l| l.id == id);
            let found = found.ok_or_else(|| p.bad(format!("`layer`: glyph `{name}` has no layer `{}`", id.chars().take(64).collect::<String>())))?;
            Some(((name.to_string(), id.to_string()), found.master.clone()))
        }
    };
    let home = match &shown {
        Some((_, master)) => font.master(master).ok(),
        None => match p.opt_str("master")? {
            Some(id) => Some(font.masters.iter().find(|m| m.id == id).ok_or_else(|| p.bad(format!("there is no master `{id}`")))?),
            None => font.masters.first(),
        },
    }
    .ok_or_else(|| p.bad("the font has no master"))?;
    let home_id = home.id.clone();
    let shown = shown.map(|(layer, _)| layer);
    let palette = super::preview_line::palette(&p, &font, &home_id, true)?;
    let located = match p.opt_object("location")? {
        Some(map) => {
            let at = location_of(&p, &font, &home.location.in_order(&font.axes), map)?;
            let view = s.location_color_view(&at, &page).map_err(|e| e.refusing(|why| p.bad(format!("`location`: {why}"))))?;
            let id = view.masters.first().map(|m| m.id.clone()).ok_or_else(|| p.bad("`location` gave no layer"))?;
            Some((view, id))
        }
        None => None,
    };

    // A layered font draws its own masters wherever the location; colour layers are the view's.
    let mut want = asked(&font, shown.as_ref(), &home_id, dark);
    let layered = matches!(want.mode, Some(Mode::Layered { .. }));
    // Whether what every drawing depends on beyond the glyphs is as it was at `since`.
    let frame_same = then.as_ref().is_some_and(|t| {
        same_frame(&font, t)
            && font.units_per_em == t.units_per_em
            && stamp(&font, &home_id) == stamp(t, &home_id)
            && want == asked(t, shown.as_ref(), &home_id, dark)
    });
    let between = match &then {
        Some(then) if located.is_some() => followed_since(s, &p, &font, then)?,
        _ => None,
    };
    let (src, src_master): (&Font, &str) = match &located {
        Some((view, id)) if !layered => (view.as_ref(), id.as_str()),
        _ => (&font, home_id.as_str()),
    };
    if let Some(Mode::Layers { master, .. }) = &mut want.mode {
        *master = src_master.to_string();
    }

    let assets: Arc<dyn glyphcraft_color::AssetStore> = s.files_seen();
    let mut files = ColorFiles::default();
    let text = if dark { [1.0; 4] } else { crate::color_drawing::TEXT };
    let upm = f64::from(font.units_per_em.max(1));
    let mut glyphs = Vec::with_capacity(page.len());
    let mut bytes = 0usize;
    let mut done = 0usize;
    for name in &page {
        if bytes >= MAX_PAGE_SVG {
            break;
        }
        done += 1;
        if let Some(then) = &then
            && frame_same
            && unchanged(&font, then, name)
            && between.as_ref().is_none_or(|(now, then)| unchanged(now, then, name))
        {
            glyphs.push(json!({"name": name, "unchanged": true}));
            continue;
        }
        // Where the glyph stands: the view's when there is a location.
        let at = match &located {
            Some((view, id)) => view.glyph(name).and_then(|g| g.layer(id)),
            None => font.glyph(name).and_then(|g| g.layer(&home_id)),
        };
        let mut warnings: Vec<String> = Vec::new();
        let mut drawing = None;
        if let (Some(mode), Some(glyph)) = (&want.mode, src.glyph(name)) {
            let exact = match &want.shown {
                Some((edited, id)) if edited == name && matches!(mode, Mode::Layers { .. }) => glyph.layers.iter().find(|l| l.id == *id),
                _ => None,
            };
            if exact.is_some() || has_color(src, glyph, mode) {
                let mut sources = Sources { assets: assets.as_ref(), files: &mut files, text, palette };
                drawing = content_from(src, glyph, mode, exact, &mut sources).filter(|(_, c)| !c.is_empty());
                if drawing.is_none() && matches!(mode, Mode::Layers { .. }) {
                    warnings.push(format!("the color layers of `{name}` draw nothing: they are empty or their file cannot be read"));
                }
            }
        }
        let (mut kind, mut svg, mut bounds, mut key) = ("none", String::new(), Value::Null, Value::Null);
        if let Some((source, content)) = drawing {
            let id = data_key(&content);
            match fragment(&content, upm, &format!("k{id}-")) {
                Ok((drawn, r)) if drawn.len() <= MAX_GLYPH_SVG => {
                    kind = match source {
                        Source::Paint => "paint",
                        Source::Svg => "svg",
                        Source::Bitmap => "bitmap",
                    };
                    bytes = bytes.saturating_add(drawn.len());
                    (svg, bounds, key) = (drawn, json!([r.x0, r.y0, r.x1, r.y1]), json!(id));
                }
                Ok(_) => warnings.push(format!("the drawing of `{name}` is larger than {} MB and is left out", MAX_GLYPH_SVG >> 20)),
                Err(e) => warnings.push(format!("`{name}` is not drawn in color: {e}")),
            }
        }
        glyphs.push(json!({
            "name": name,
            "width": at.map(|l| l.width),
            "kind": kind,
            "svg": svg,
            "box": bounds,
            "key": key,
            "missing": at.is_none(),
            "warnings": warnings,
        }));
    }
    let end = from.saturating_add(done);
    let next = (end < names.len()).then_some(end);
    Ok(json!({"revision": revision, "master": home_id, "palette": palette, "dark": dark, "glyphs": glyphs, "next": next}))
}
