//! Colour layer commands: convert a layer to a palette, full-colour, iColor or svg layer, set its
//! palette index, size or file, and list a glyph's colour layers. A master layer is never
//! converted.
//!
//! Package M11.3 (`docs/plans/M11.md` § 4 › M11.3) fills [`specs`]; rows:
//! `layer.convertToColorPalette`, `layer.setColorPaletteIndex`, `layer.convertToIColor`,
//! `layer.setIColorSize`, `layer.setIColorImage`, `layer.convertToSvg`, `layer.setSvgImage`,
//! `layer.convertToColor`, `layer.listColorLayers`.
//!
//! - A colour layer carries its master layer's width: converting writes it, and a width change on
//!   the master layer follows through [`super::widths::color_layers_follow_master`].
//! - Image files are referenced, never embedded (`color.images.referencedNotEmbedded`): the layer
//!   stores the path, relative to the document's folder when the document has one.

use std::path::Path as FilePath;

use glyphcraft_color::MAX_PALETTE_ROWS;
use glyphcraft_color::layers::{self, ColorLayerKind, DEFAULT_ICOLOR_SIZE, ICOLOR_SIZES};
use glyphcraft_color::paint::worn_layer;
use glyphcraft_geom::{Point, Rect, Shape as _};
use glyphcraft_model::{Font, Image, Layer, LayerAttrs, MAX_COORDINATE, NodeKind, PaletteEntry, Shape, Transform, metric};
use serde_json::{Value, json};

use super::shared::check_path_text;
use super::*;
use crate::params::{Params, TargetKind};
use crate::stated_placement::Copies;

/// The file kinds an iColor layer references.
const BITMAP_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "tif", "tiff"];
const SVG_EXTENSIONS: [&str; 1] = ["svg"];

const LAYER_TARGET: &[TargetKind] = &[TargetKind::Layer];
const ROW_CONTEXT: &[&str] = &["layers.row"];

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "layer.convertToColorPalette",
            "Color Palette",
            [],
            None,
            "{glyph: name, layer: id (not a master layer), index?: int 0 to 65533 | \"*\" (the text color; default: the layer's index if it is a palette layer, else 0), add?: bool (default false)} make the layer a Color Palette layer that paints its outlines in one palette color; any other color kind it had is replaced and it takes its master layer's width. With `add`, `layer` may be any layer, also a master layer: it stays as it is, and a copy of it becomes a new color layer on top of its master's layers → {glyph, layer, master, kind: \"palette\", label, index, width}",
            has_doc,
            convert_to_palette
        )
        .targets(LAYER_TARGET)
        .context(ROW_CONTEXT),
        cmd!(
            "layer.setColorPaletteIndex",
            "Set Palette Color of Layer",
            [],
            None,
            "{glyph: name, layer: id (a Color Palette layer), index: int 0 to 65533 | \"*\" (the text color)} set which palette color the layer paints in → {glyph, layer, master, kind: \"palette\", label, index, width}",
            has_doc,
            set_palette_index
        )
        .targets(LAYER_TARGET),
        cmd!(
            "layer.convertToIColor",
            "iColor",
            [],
            None,
            "{glyph: name, layer: id (not a master layer), size?: int 1 to 4096 pixels per em (default: the layer's size if it is an iColor layer, else 128), add?: bool (default false), path?: string (its picture, as layer.setIColorImage takes it), fit?: bool (default false; with `path`, as layer.setIColorImage takes it)} make the layer an iColor layer, one bitmap at that size for the sbix table; any other color kind it had is replaced and it takes its master layer's width; a new size for an iColor layer scales its image as layer.setIColorSize does. With `add`, `layer` may be any layer, also a master layer: it stays as it is, and a new iColor layer without outlines goes on top of its master's layers → {glyph, layer, master, kind: \"iColor\", label, size, width, image?: stored path}",
            has_doc,
            convert_to_icolor
        ).files(const { &[FileParam::read("path").from_document()] })
        .targets(LAYER_TARGET)
        .context(ROW_CONTEXT),
        cmd!(
            "layer.setIColorSize",
            "Set iColor Size",
            [],
            None,
            "{glyph: name, layer: id (an iColor layer), size: int 1 to 4096 pixels per em} set the layer's pixel size; its image is scaled about its bottom-left corner so it stays at unitsPerEm ÷ size units per pixel, refused when that would scale it to 0 or beyond the coordinate limit → {glyph, layer, master, kind: \"iColor\", label, size, width}",
            has_doc,
            set_icolor_size
        )
        .targets(LAYER_TARGET),
        cmd!(
            "layer.setIColorImage",
            "Set iColor Image",
            [],
            None,
            "{glyph: name, layer: id (an iColor layer), path: string (a .png, .jpg, .jpeg, .tif or .tiff file), fit?: bool (default false)} reference the bitmap file as the layer's image, replacing any image it had; it is placed with its bottom-left corner at the bottom left of the master layer's path bounds (the origin when the master layer has no paths) at unitsPerEm ÷ size units per pixel. The file is not read. With `fit` it is: the layer gets the pixel size at which the image reaches from the baseline to the ascender, and its corner goes to the origin; a file that cannot be read is placed as without. A relative path is relative to the document's folder (to the working directory for a document never saved); the layer stores it relative to that folder, absolute until the first save → {glyph, layer, master, kind: \"iColor\", label, size, width, image: stored path}",
            has_doc,
            set_icolor_image
        ).files(const { &[FileParam::read("path").from_document()] })
        .targets(LAYER_TARGET),
        cmd!(
            "layer.convertToSvg",
            "svg",
            [],
            None,
            "{glyph: name, layer: id (not a master layer), add?: bool (default false), path?: string (its artwork, as layer.setSvgImage takes it), fit?: bool (default false; with `path`, as layer.setSvgImage takes it)} make the layer an svg layer, which holds one SVG file for the SVG table; any other color kind it had is replaced and it takes its master layer's width. With `add`, `layer` may be any layer, also a master layer: it stays as it is, and a new svg layer without outlines goes on top of its master's layers → {glyph, layer, master, kind: \"svg\", label, width, image?: stored path}",
            has_doc,
            convert_to_svg
        ).files(const { &[FileParam::read("path").from_document()] })
        .targets(LAYER_TARGET)
        .context(ROW_CONTEXT),
        cmd!(
            "layer.setSvgImage",
            "Set SVG Image",
            [],
            None,
            "{glyph: name, layer: id (an svg layer), path: string (an .svg file), fit?: bool (default false)} reference the SVG file as the layer's artwork, replacing any image it had; its viewBox is placed with the bottom-left corner at the layer origin, one SVG unit per font unit. The file is not read. With `fit` it is, and scaled to reach from the baseline to the ascender; a file that cannot be read is placed as without. A relative path is relative to the document's folder (to the working directory for a document never saved); the layer stores it relative to that folder, absolute until the first save → {glyph, layer, master, kind: \"svg\", label, width, image: stored path}",
            has_doc,
            set_svg_image
        ).files(const { &[FileParam::read("path").from_document()] })
        .targets(LAYER_TARGET),
        cmd!(
            "layer.convertToColor",
            "Color",
            [],
            None,
            "{glyph: name, layer: id (not a master layer), add?: bool (default false)} make the layer a full-color layer, on which each path carries its own fill, stroke or gradient; any other color kind it had is replaced and it takes its master layer's width. With `add`, `layer` may be any layer, also a master layer: it stays as it is, and a copy of it becomes a new full-color layer on top of its master's layers → {glyph, layer, master, kind: \"fullColor\", label, width}",
            has_doc,
            convert_to_color
        )
        .targets(LAYER_TARGET)
        .context(ROW_CONTEXT),
        cmd!(
            query "layer.listColorLayers",
            "List Color Layers",
            [],
            None,
            "{glyphs?: [names] (default: every glyph with a color layer), master?: id (default: every master)} each glyph's color layers by master, in paint order (the first is painted at the bottom) → {glyphs: [{glyph, layers: [{layer, master, kind: \"palette\" | \"fullColor\" | \"iColor\" | \"svg\", label, index?: int | \"*\", size?: int, width, image?: stored path (iColor and svg layers), exists?: bool (whether the image file can be found)}]}]}",
            has_doc,
            list_color_layers
        ),
    ]
}

// ---------- the commands ----------

fn convert_to_palette(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.convertToColorPalette", v)?;
    let index = palette_entry(&p)?;
    if p.bool_or("add", false)? {
        return add_layer(s, &p, ColorLayerKind::Palette(index.unwrap_or(PaletteEntry::Index(0))), |_, _| Ok(()));
    }
    edit_color_layer(s, &p, "Color Palette", |layer, master| {
        let entry = match (index, layers::kind(layer)) {
            (Some(entry), _) => entry,
            (None, Some(ColorLayerKind::Palette(entry))) => entry,
            (None, _) => PaletteEntry::Index(0),
        };
        convert(layer, master, ColorLayerKind::Palette(entry));
        Ok(())
    })
}

/// A new color layer of `kind` on top of those of the master of `layer`, as one undo step. One that is drawn begins as a
/// copy of `layer`, one that shows a file without outlines. `finish` gets the new layer last.
fn add_layer(s: &mut Session, p: &Params, kind: ColorLayerKind, finish: impl FnOnce(&mut Layer, &MasterInfo) -> Result<()>) -> Result<Value> {
    let glyph = p.str("glyph")?.to_string();
    let from = p.str("layer")?.to_string();
    let data = s.glyph_data()?;
    s.edit("Add Color Layer", |font: &mut Font| {
        let g = font.glyph(&glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
        crate::check_unlocked(g)?;
        let most = super::layers::MAX_LAYERS;
        if g.layers.len() >= most {
            return Err(p.bad(format!("glyph `{glyph}` has {} layers; at most {most} are allowed", g.layers.len())));
        }
        let source = g.layers.iter().find(|l| l.id == from).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{from}`")))?;
        let master = g.layer(&source.master).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no master layer for the master of `{from}`")))?;
        let mut layer = match kind {
            ColorLayerKind::Palette(_) | ColorLayerKind::FullColor => source.clone(),
            ColorLayerKind::IColor(_) | ColorLayerKind::Svg => Layer::new(source.master.clone(), master.width),
        };
        Copies::new(font, font, &data).place(&glyph, [source], &mut layer);
        layer.id = super::layers::new_layer_id(&format!("{from}/color/{}", g.layers.len()), |id| g.layers.iter().any(|l| l.id == id))
            .ok_or_else(|| p.bad("no free layer id"))?;
        layer.info.name = None;
        layer.info.attrs = layers::with_kind(&LayerAttrs::default(), Some(kind));
        layer.width = master.width;
        finish(&mut layer, &MasterInfo::of(master, font))?;
        let out = described(&glyph, &layer, layers::kind(&layer).unwrap_or(kind));
        let mut gm = font.glyph_mut(&glyph)?;
        let at = gm.layers.iter().rposition(|l| l.master == layer.master).map_or(gm.layers.len(), |i| i + 1);
        gm.layers.insert(at, layer);
        Ok(out)
    })
}

fn set_palette_index(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.setColorPaletteIndex", v)?;
    let entry = palette_entry(&p)?.ok_or_else(|| p.bad("`index` is required"))?;
    edit_color_layer(s, &p, "Set Palette Color of Layer", |layer, _| {
        expect_kind(&p, layer, "a Color Palette layer", |k| matches!(k, ColorLayerKind::Palette(_)))?;
        layer.info.attrs = layers::with_kind(&layer.info.attrs, Some(ColorLayerKind::Palette(entry)));
        Ok(())
    })
}

fn convert_to_icolor(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.convertToIColor", v)?;
    let size = icolor_size(&p)?;
    let picture = if given(&p, "path") { Some(Picture::read(s, &p, bitmap_path(s, &p)?)?) } else { None };
    if p.bool_or("add", false)? {
        let size = size.unwrap_or(DEFAULT_ICOLOR_SIZE);
        return add_layer(s, &p, ColorLayerKind::IColor(size), |layer, master| {
            place_bitmap(layer, master, size, picture);
            Ok(())
        });
    }
    edit_color_layer(s, &p, "iColor", |layer, master| {
        let size = match (size, layers::kind(layer)) {
            (Some(size), _) => size,
            (None, Some(ColorLayerKind::IColor(size))) if ICOLOR_SIZES.contains(&size) => size,
            (None, _) => DEFAULT_ICOLOR_SIZE,
        };
        resize_image(&p, layer, size)?;
        convert(layer, master, ColorLayerKind::IColor(size));
        place_bitmap(layer, master, size, picture);
        Ok(())
    })
}

fn set_icolor_size(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.setIColorSize", v)?;
    let size = icolor_size(&p)?.ok_or_else(|| p.bad("`size` is required"))?;
    edit_color_layer(s, &p, "Set iColor Size", |layer, _| {
        expect_kind(&p, layer, "an iColor layer", |k| matches!(k, ColorLayerKind::IColor(_)))?;
        resize_image(&p, layer, size)?;
        layer.info.attrs = layers::with_kind(&layer.info.attrs, Some(ColorLayerKind::IColor(size)));
        Ok(())
    })
}

/// Scales the image of an iColor layer about its bottom-left corner for the new size `size`, so it stays at
/// unitsPerEm ÷ size units per pixel. A layer that is not an iColor layer keeps its image as it is.
fn resize_image(p: &Params, layer: &mut Layer, size: u16) -> Result<()> {
    if let Some(ColorLayerKind::IColor(old)) = layers::kind(layer)
        && ICOLOR_SIZES.contains(&old)
        && old != size
        && let Some(image) = layer.info.image.as_ref()
    {
        let transform = rescale(image.transform, f64::from(old) / f64::from(size));
        if !scale_in_range(&transform) {
            return Err(p.bad(format!("at {size} pixels per em the image would be scaled to 0 or beyond ±{MAX_COORDINATE}")));
        }
        if let Some(image) = layer.info.image.as_mut() {
            image.transform = transform;
        }
    }
    Ok(())
}

fn set_icolor_image(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.setIColorImage", v)?;
    let picture = Picture::read(s, &p, bitmap_path(s, &p)?)?;
    edit_color_layer(s, &p, "Set iColor Image", |layer, master| {
        let kind = expect_kind(&p, layer, "an iColor layer", |k| matches!(k, ColorLayerKind::IColor(_)))?;
        let size = match kind {
            ColorLayerKind::IColor(size) if ICOLOR_SIZES.contains(&size) => size,
            _ => {
                return Err(p.bad(format!(
                    "layer `{}` has an iColor size outside {} to {}; set its size first",
                    layer.id,
                    ICOLOR_SIZES.start(),
                    ICOLOR_SIZES.end()
                )));
            }
        };
        place_bitmap(layer, master, size, Some(picture));
        Ok(())
    })
}

fn bitmap_path(s: &Session, p: &Params) -> Result<String> {
    file_path(s, p, &BITMAP_EXTENSIONS, "an iColor layer takes a PNG, JPEG or TIFF file")
}

/// The file a layer is to show.
struct Picture {
    path: String,
    /// The height of the picture in its own units, when it is to be fitted to the letters.
    fit: Option<f64>,
}

impl Picture {
    /// The file stored as `path`, read for its size when `fit` asks for it.
    fn read(s: &Session, p: &Params, path: String) -> Result<Picture> {
        let fit = if p.bool_or("fit", false)? { super::image::file_size(s, Some(&path)).map(|(_, height)| height) } else { None };
        Ok(Picture { path, fit })
    }
}

/// Puts `picture` on an iColor layer of `size`: its bottom-left corner at that of the master layer's paths, `size` pixels
/// to the em. A fitted one stands on the baseline at the origin and gives the layer the size at which it reaches the
/// ascender: a strike draws every image at its pixels per em, so no scale of the image itself would last. Without a
/// picture the layer keeps the image it has.
fn place_bitmap(layer: &mut Layer, master: &MasterInfo, size: u16, picture: Option<Picture>) {
    let Some(Picture { path, fit }) = picture else { return };
    let least = f64::from(*ICOLOR_SIZES.start());
    let most = f64::from(*ICOLOR_SIZES.end());
    let fitted = fit.map(|height| (master.units_per_em * height / master.ascender).round().clamp(least, most) as u16);
    let size = fitted.unwrap_or(size);
    if fitted.is_some() {
        layer.info.attrs = layers::with_kind(&layer.info.attrs, Some(ColorLayerKind::IColor(size)));
    }
    let origin = master.bounds.filter(|_| fitted.is_none()).map_or(Point::ZERO, |r| Point::new(r.x0, r.y0));
    let k = master.units_per_em / f64::from(size.max(1));
    let transform = Transform::Decomposed { pos: (origin.x, origin.y), scale: (k, k), angle: 0.0, slant: (0.0, 0.0) };
    layer.info.image = Some(Image { path: Some(path), transform, ..Image::default() });
}

fn svg_path(s: &Session, p: &Params) -> Result<String> {
    file_path(s, p, &SVG_EXTENSIONS, "an svg layer takes an SVG file")
}

/// Puts the SVG file `artwork` on a layer, a fitted one as high as the ascender; without one it keeps the image it has.
fn place_svg(layer: &mut Layer, master: &MasterInfo, artwork: Option<Picture>) {
    let Some(Picture { path, fit }) = artwork else { return };
    let mut image = Image { path: Some(path), ..Image::default() };
    if let Some(k) = fit.map(|height| master.ascender / height) {
        let transform = Transform::Decomposed { pos: (0.0, 0.0), scale: (k, k), angle: 0.0, slant: (0.0, 0.0) };
        if scale_in_range(&transform) {
            image.transform = transform;
        }
    }
    layer.info.image = Some(image);
}

fn convert_to_svg(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.convertToSvg", v)?;
    let artwork = if given(&p, "path") { Some(Picture::read(s, &p, svg_path(s, &p)?)?) } else { None };
    if p.bool_or("add", false)? {
        return add_layer(s, &p, ColorLayerKind::Svg, |layer, master| {
            place_svg(layer, master, artwork);
            Ok(())
        });
    }
    edit_color_layer(s, &p, "svg", |layer, master| {
        convert(layer, master, ColorLayerKind::Svg);
        place_svg(layer, master, artwork);
        Ok(())
    })
}

fn set_svg_image(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.setSvgImage", v)?;
    let artwork = Picture::read(s, &p, svg_path(s, &p)?)?;
    edit_color_layer(s, &p, "Set SVG Image", |layer, master| {
        expect_kind(&p, layer, "an svg layer", |k| matches!(k, ColorLayerKind::Svg))?;
        place_svg(layer, master, Some(artwork));
        Ok(())
    })
}

fn convert_to_color(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.convertToColor", v)?;
    if p.bool_or("add", false)? {
        // A composite's new drawing starts with the colours it shows: its components keep those of their glyphs, and
        // the rest is in the text colour.
        let font = s.font()?;
        let worn = font.glyph(p.str("glyph")?).zip(Some(p.str("layer")?)).and_then(|(g, from)| worn_layer(font, g, from, &mut Vec::new()));
        return add_layer(s, &p, ColorLayerKind::FullColor, |layer, _| {
            for (shape, worn) in layer.shapes.iter_mut().zip(worn.iter().flat_map(|w| &w.shapes)) {
                match (shape, worn) {
                    (Shape::Path(new), Shape::Path(old)) => new.info.attrs.fill_color = old.info.attrs.fill_color,
                    (Shape::Component(new), Shape::Component(old)) => new.info.attrs.fill_color = old.info.attrs.fill_color,
                    _ => {}
                }
            }
            Ok(())
        });
    }
    edit_color_layer(s, &p, "Color", |layer, master| {
        convert(layer, master, ColorLayerKind::FullColor);
        Ok(())
    })
}

fn list_color_layers(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("layer.listColorLayers", v)?;
    let assets = s.assets();
    let font = s.font()?;
    let master = match p.opt_str("master")? {
        Some(id) => Some(font.master(id)?.id.clone()),
        None => None,
    };
    let in_master = |l: &Layer| master.as_deref().is_none_or(|m| l.master == m);
    let names: Vec<String> = match p.opt_glyphs("glyphs", font)? {
        Some(names) => names,
        None => font.glyphs.iter().filter(|g| g.layers.iter().any(|l| in_master(l) && layers::kind(l).is_some())).map(|g| g.name.clone()).collect(),
    };
    let mut out = Vec::with_capacity(names.len());
    for name in &names {
        let glyph = font.glyph(name).ok_or_else(|| p.bad(format!("there is no glyph `{name}`")))?;
        let masters: Vec<&str> = font.masters.iter().map(|m| m.id.as_str()).filter(|m| master.as_deref().is_none_or(|w| w == *m)).collect();
        let mut found = Vec::new();
        for m in masters {
            for (layer, kind) in layers::color_layers(glyph, m) {
                let mut entry = layer_json(layer, kind);
                if matches!(kind, ColorLayerKind::IColor(_) | ColorLayerKind::Svg)
                    && let Some(path) = layer.info.image.as_ref().and_then(|i| i.path.as_deref())
                    && let Some(o) = entry.as_object_mut()
                {
                    o.insert("image".into(), json!(path));
                    o.insert("exists".into(), json!(assets.exists(&assets.on_layer(&layer.master, path))));
                }
                found.push(entry);
            }
        }
        out.push(json!({"glyph": name, "layers": found}));
    }
    Ok(json!({"glyphs": out}))
}

// ---------- shared steps ----------

/// What a colour layer command needs from the layer's master layer and the font.
struct MasterInfo {
    width: f64,
    /// The master layer's path bounds; `None` when it has no paths.
    bounds: Option<Rect>,
    units_per_em: f64,
    /// More than 0: a font whose ascender is not counts as one with four fifths of the em.
    ascender: f64,
}

impl MasterInfo {
    fn of(master: &Layer, font: &Font) -> MasterInfo {
        let units_per_em = f64::from(font.units_per_em).max(1.0);
        let ascender = font.master(&master.master).map_or(0.0, |m| font.metric_pos(m, metric::ASCENDER, 0.0));
        let ascender = if ascender.is_finite() && ascender > 0.0 { ascender } else { units_per_em * 0.8 };
        MasterInfo { width: master.width, bounds: path_bounds(master), units_per_em, ascender }
    }
}

/// Runs `f` on layer `layer` of glyph `glyph` as one undo step, after the checks every colour
/// layer command makes: the glyph exists and is not locked, the layer exists, is not a master
/// layer, and its master layer exists. Returns the layer as [`layer_json`] describes it.
fn edit_color_layer(s: &mut Session, p: &Params, label: &str, f: impl FnOnce(&mut Layer, &MasterInfo) -> Result<()>) -> Result<Value> {
    let glyph = p.str("glyph")?.to_string();
    let id = p.str("layer")?.to_string();
    s.edit(label, |font: &mut Font| {
        let g = font.glyph(&glyph).ok_or_else(|| p.bad(format!("there is no glyph `{glyph}`")))?;
        crate::check_unlocked(g)?;
        let layer = g.layers.iter().find(|l| l.id == id).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{id}`")))?;
        if layer.is_master_layer() {
            return Err(p.bad(format!("`{id}` is the master layer of `{glyph}`: only a layer that is not a master layer can be a color layer")));
        }
        let master = g.layer(&layer.master).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no master layer for the master of `{id}`")))?;
        let info = MasterInfo::of(master, font);
        let mut gm = font.glyph_mut(&glyph)?;
        let layer = gm.layers.iter_mut().find(|l| l.id == id).ok_or_else(|| p.bad(format!("glyph `{glyph}` has no layer `{id}`")))?;
        f(layer, &info)?;
        let kind = layers::kind(layer).ok_or_else(|| p.bad(format!("layer `{id}` is not a color layer")))?;
        Ok(described(&glyph, layer, kind))
    })
}

/// `layer` of `glyph` as [`layer_json`] describes it, with its glyph and the file it shows.
fn described(glyph: &str, layer: &Layer, kind: ColorLayerKind) -> Value {
    let mut out = layer_json(layer, kind);
    if let Some(o) = out.as_object_mut() {
        o.insert("glyph".into(), json!(glyph));
        if let Some(path) = layer.info.image.as_ref().and_then(|i| i.path.as_deref())
            && matches!(kind, ColorLayerKind::IColor(_) | ColorLayerKind::Svg)
        {
            o.insert("image".into(), json!(path));
        }
    }
    out
}

/// Makes `layer` a colour layer of `kind` with its master layer's width.
fn convert(layer: &mut Layer, master: &MasterInfo, kind: ColorLayerKind) {
    layer.info.attrs = layers::with_kind(&layer.info.attrs, Some(kind));
    layer.width = master.width;
}

/// The layer's colour kind when `ok` accepts it; otherwise an error saying what it must be.
fn expect_kind(p: &Params, layer: &Layer, what: &str, ok: impl Fn(&ColorLayerKind) -> bool) -> Result<ColorLayerKind> {
    match layers::kind(layer) {
        Some(k) if ok(&k) => Ok(k),
        Some(k) => Err(p.bad(format!("layer `{}` is a {} layer, not {what}", layer.id, layers::label(&k)))),
        None => Err(p.bad(format!("layer `{}` is not a color layer, not {what}", layer.id))),
    }
}

/// `index`: a palette row, or `"*"` for the text colour.
fn palette_entry(p: &Params) -> Result<Option<PaletteEntry>> {
    let last = i64::try_from(MAX_PALETTE_ROWS).unwrap_or(i64::MAX).saturating_sub(1);
    match p.get("index") {
        None => Ok(None),
        Some(Value::String(s)) if s == "*" => Ok(Some(PaletteEntry::Foreground)),
        Some(Value::String(s)) => Err(p.bad(format!("`index` must be a whole number from 0 to {last} or \"*\", got \"{s}\""))),
        Some(_) => {
            let n = p.opt_int("index", 0, last)?.ok_or_else(|| p.bad("`index` is required"))?;
            let n = u16::try_from(n).map_err(|_| p.bad(format!("`index` must be a whole number from 0 to {last} or \"*\"")))?;
            Ok(Some(PaletteEntry::Index(n)))
        }
    }
}

/// Whether parameter `name` has a value.
fn given(p: &Params, name: &str) -> bool {
    p.get(name).is_some_and(|v| !v.is_null())
}

/// `size`: pixels per em, within [`ICOLOR_SIZES`].
fn icolor_size(p: &Params) -> Result<Option<u16>> {
    let Some(n) = p.opt_int("size", i64::from(*ICOLOR_SIZES.start()), i64::from(*ICOLOR_SIZES.end()))? else { return Ok(None) };
    u16::try_from(n).map(Some).map_err(|_| p.bad("`size` is out of range"))
}

/// `path`: a file of one of `extensions`, as the layer stores it (see
/// `Session::stored_image_path`): relative to the document's folder in a saved document,
/// absolute in an unsaved one.
fn file_path(s: &Session, p: &Params, extensions: &[&str], what: &str) -> Result<String> {
    let path = p.str("path")?;
    if path.trim().is_empty() {
        return Err(p.bad("`path` is empty"));
    }
    check_path_text(p, "path", path)?;
    let ext = FilePath::new(path).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if !extensions.contains(&ext.as_str()) {
        return Err(p.bad(format!("`path` must name {}: {what}", extensions.iter().map(|e| format!(".{e}")).collect::<Vec<_>>().join(", "))));
    }
    s.stored_image_path(path).ok_or_else(|| p.bad(format!("`path` `{path}` is not a usable file path")))
}

/// The tight bounds of `layer`'s paths; `None` when it has none. A path of one node counts as
/// that point.
fn path_bounds(layer: &Layer) -> Option<Rect> {
    let mut out: Option<Rect> = None;
    for shape in &layer.shapes {
        let Shape::Path(path) = shape else { continue };
        let path = path.resolved();
        let on_curve = path.nodes.iter().filter(|n| n.kind != NodeKind::OffCurve).map(|n| Point::new(n.x, n.y));
        let mut boxes: Vec<Rect> = glyphcraft_geom::bounds(on_curve).into_iter().collect();
        if let Ok(bez) = path.to_bez() {
            boxes.extend(bez.segments().map(|seg| seg.bounding_box()));
        }
        for b in boxes {
            out = Some(out.map_or(b, |o| o.union(b)));
        }
    }
    out
}

/// `t` with its linear part scaled by `factor` and its translation kept, so the image grows or
/// shrinks about its own origin (its bottom-left corner).
fn rescale(t: Transform, factor: f64) -> Transform {
    match t {
        Transform::Decomposed { pos, scale, angle, slant } => {
            Transform::Decomposed { pos, scale: (scale.0 * factor, scale.1 * factor), angle, slant }
        }
        Transform::Matrix([a, b, c, d, dx, dy]) => Transform::Matrix([a * factor, b * factor, c * factor, d * factor, dx, dy]),
    }
}

/// Whether the linear part of `t` is finite, within ±[`MAX_COORDINATE`] and does not flatten the
/// image to nothing.
fn scale_in_range(t: &Transform) -> bool {
    let fits = |v: f64| v.is_finite() && v.abs() <= MAX_COORDINATE;
    match *t {
        Transform::Decomposed { scale: (x, y), .. } => fits(x) && fits(y) && x != 0.0 && y != 0.0,
        Transform::Matrix([a, b, c, d, _, _]) => [a, b, c, d].into_iter().all(fits) && a * d - b * c != 0.0,
    }
}

/// One colour layer as the commands report it.
fn layer_json(layer: &Layer, kind: ColorLayerKind) -> Value {
    let mut v = json!({
        "layer": layer.id,
        "master": layer.master,
        "kind": kind_name(&kind),
        "label": layers::label(&kind),
        "width": layer.width,
    });
    if let Some(o) = v.as_object_mut() {
        match kind {
            ColorLayerKind::Palette(PaletteEntry::Index(i)) => {
                o.insert("index".into(), json!(i));
            }
            ColorLayerKind::Palette(PaletteEntry::Foreground) => {
                o.insert("index".into(), json!("*"));
            }
            ColorLayerKind::IColor(size) => {
                o.insert("size".into(), json!(size));
            }
            ColorLayerKind::FullColor | ColorLayerKind::Svg => {}
        }
    }
    v
}

fn kind_name(kind: &ColorLayerKind) -> &'static str {
    match kind {
        ColorLayerKind::Palette(_) => "palette",
        ColorLayerKind::FullColor => "fullColor",
        ColorLayerKind::IColor(_) => "iColor",
        ColorLayerKind::Svg => "svg",
    }
}
