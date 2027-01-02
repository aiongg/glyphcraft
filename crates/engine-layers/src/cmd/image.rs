//! Image commands: add images to glyphs (one file, or many matched to glyph names), move, lock,
//! unlock and crop them, and report what they are. Files are read through the session's asset
//! store. `selection.move`, `edit.delete` and the Palette transformations reach the image through
//! their `image` flag and the helpers at the end of this file.
//!
//! Rows: `glyph.addImage`, `image.setTransform`, `image.lock`, `image.unlock`, `image.setOpacity`, `image.setCrop`,
//! `image.setCropToLayerBounds`, `image.resetCrop`, `image.addMask`, `image.setMask`, `image.deleteMask`, `image.getInfo`; the behaviour rows
//! `image.defaultPlacement`, `image.lockedNotSelectable` (commands), `image.supportedFormats`,
//! `image.directManipulation` (the `image` flag), `fontView.image.addImageSingle`,
//! `fontView.image.batchByFileName` and `fontView.image.caseSensitivity`.
//!
//! A PDF has no pixel size. Its first page's size in points stands in for one: Add Image places
//! it at one point per unit, and Edit View draws it at that size. [`decode_pixels`] draws the
//! page to pixels for commands that read an image's pixels.
//!
//! The image a command addresses is the layer's placed image (`side: "background"`: the
//! background's). Image shapes of the version 4 format are kept as read; these commands do not
//! address them. Crop rectangles are in image pixels from the image's bottom-left corner, the
//! space the image's transform maps into the glyph. The crop commands give a placed image a rectangular mask; the image of a
//! color or bitmap layer, which is exported, has a crop ([`Layer::exports_image`]).

pub use glyphcraft_engine_base::cmd::image::*;

use std::collections::HashMap;

use glyphcraft_color::AssetStore;
use glyphcraft_geom::{Point, Rect};
use glyphcraft_imagery::{self as imagery, ImageFormat};
use glyphcraft_model::{Extra, Font, Image, Layer, LayerSide, MAX_COORDINATE, Mask, Node, NodeKind, Path, Shape, Transform, metric};
use serde_json::{Map, Value, json};

use super::common::{in_range, locked_entry};
use super::*;
use crate::EngineError;
use crate::assets::MAX_ADD_IMAGE_FILES;
use crate::params::{Params, TargetKind, Targets};

/// The resolution of an image file that states none: one pixel per point.
pub const DEFAULT_PPI: f64 = 72.0;
/// Points per inch: Add Image maps one point of the image to one font unit.
const POINTS_PER_INCH: f64 = 72.0;
/// Most file names quoted in one message.
const MAX_LISTED: usize = 10;
/// Bytes of a file Add Image reads for its format, pixel size and resolution.
const HEADER_BYTES: usize = 1 << 20;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "glyph.addImage",
            "Add Image…",
            ["Glyph", "Images"],
            None,
            "{files: [path], page?: number (of a PDF, from 1), glyphs?: [names], layer?: id (default: the first master's layer), side?: \"foreground\" | \"background\"} place image files on glyph layers. With `glyphs`, give one file: it goes on each named glyph. Without `glyphs`, each file goes on the glyph named like the file without its extension (`Dje-cy.jpeg` on Dje-cy), case included; files with no such glyph change nothing and are listed. A relative path is relative to the document's folder (to the working directory for a document never saved); the document stores the path relative to its folder, absolute until its first save. The image sits at the layer origin, one point of the image (its stated resolution, else 72 pixels per inch) to one unit, and replaces the layer's image unless that one is locked. A locked glyph is skipped and its file is not read. PNG, JPEG, TIFF, a PSD's merged image and a page of a PDF are drawn; an SVG is kept as a reference. A PDF is placed at one point of its page to one unit, its page size in points standing for a pixel size. An image of a page that has adjustments gets them. At most 10,000 files → {placed: [{glyph, layer, file, path, format, pixelWidth, pixelHeight, scale: [x, y], replaced}], unmatched: [file], skipped: [{glyph, reason}]}",
            has_doc,
            add_image
        ).files(const { &[FileParam::read("files").from_document()] }),
        cmd!(
            "image.setTransform",
            "Set Image Transform",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", x?: number, y?: number, width?: number, height?: number, rotation?: degrees} set the image's position (its bottom-left corner before rotation), displayed size in font units (of the whole image; a mask does not change it) and rotation about its position, as the image Info box does; give at least one value. Width and height need the size of the image's file: its pixels, or the viewport of an SVG file. A locked image refuses it → {glyph, layer, image}",
            has_doc,
            set_transform
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.lock",
            "Lock Image",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\"} lock the layer's image: commands that move, scale, rotate or crop it refuse until it is unlocked → {glyph, layer, locked: true}",
            has_doc,
            lock
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.unlock",
            "Unlock Image",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\"} unlock the layer's image → {glyph, layer, locked: false}",
            has_doc,
            unlock
        )
        .targets(&[TargetKind::Layer])
        .context(&["canvas.image"]),
        cmd!(
            "image.setOpacity",
            "Set Image Opacity",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", opacity: percent, 0 to 100} set how strongly the layer's image is drawn; an image without one is drawn at 50. A locked image takes it too → {glyph, layer, image}",
            has_doc,
            set_opacity
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.setCrop",
            "Crop Image",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", rect: [x, y, width, height]} show only this part of the image, in image pixels from its bottom-left corner, in place of the mask it has; the rectangle must lie within the image when its file can be read. A locked image refuses it → {glyph, layer, image}",
            has_doc,
            set_crop
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.setCropToLayerBounds",
            "Set Crop to Layer Bounds",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\"} crop the image to the layer bounds: from 0 to the layer's width, from the master's descender to its ascender. Needs the image file's pixel size; refused when the image lies outside the bounds or is locked → {glyph, layer, image}",
            has_doc,
            set_crop_to_layer_bounds
        )
        .targets(&[TargetKind::Layer])
        .context(&["canvas.image"]),
        cmd!(
            "image.resetCrop",
            "Reset Crop",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\"} show the whole image again: its mask is deleted. A locked image refuses it → {glyph, layer, image}",
            has_doc,
            reset_crop
        )
        .targets(&[TargetKind::Layer])
        .context(&["canvas.image"]),
        cmd!(
            query "image.getInfo",
            "Get Image Info",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\"} the layer's image: its stored path, whether the file can be read and the file it names, its format and pixel size, position, displayed size, rotation, scale, slant, lock state, page, mask and adjustments (the first one applied first); `crop` is the rectangle a mask shows, null for any other mask and where the whole image shows; `image` is null when the layer has none. A transform with shear beyond slant gives `matrix` instead of the decomposed values → {glyph, layer, side, image: {path, resolved, file?, format, pixelWidth?, pixelHeight?, x, y, width?, height?, rotation?, scale?, slant?, matrix?, crop, mask: {hidden} | null, page?, adjustments: [{id, kind, hidden, onlyThis, black?, white?, angle?, tilt?}], locked, alpha?, problem?} | null}",
            has_doc,
            get_info
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            query "image.getTracedPage",
            "Get Traced Page",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\"} what the font keeps of the work on the page that the layer's image lies on, from the last time its letters were added (glyph.addTraced, file.tracePages); `page` is null when it keeps none. Places are shares of the width and the height of the scan, from the top left → {glyph, layer, side, page: {file, resolved, exists, page, position: {x, y} | null (the letter), glyphs: [names] (every glyph on this page), work: {kind, set? (the same on pages read together), angle?, invert?, threshold?, smallestDot?, lines?: [{x, y, typed, joined?: [[first, last]] (the letters of several characters, by their place in the text without spaces)}], changes?: [{x, y, change, toX?, toY?, name?, ink?: string (the pieces of ink it was made on: the middle, the width and the height of each; after a `|` those of the letter beside it)}], letters?: [{name, average, examples?}], outlines?}} | null}",
            has_doc,
            get_traced_page
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.addMask",
            "Add Mask",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\"} give the layer's image a mask, which shows the part inside it: a rectangle from 0 to the layer's width and from the master's descender to its ascender. Its paths are edited as those of the glyph are, with `side: \"mask\"` (`\"backgroundMask\"` for the image of the background). A locked image takes it too; refused when it has a mask → {glyph, layer, image}",
            has_doc,
            add_mask
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.setMask",
            "Set Mask",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\", hidden: bool} hide the mask of the layer's image, so that the whole image shows, or let it count again. A locked image takes it too → {glyph, layer, image}",
            has_doc,
            set_mask
        )
        .targets(&[TargetKind::Layer]),
        cmd!(
            "image.deleteMask",
            "Delete Mask",
            [],
            None,
            "{glyph: name, layer?: id, side?: \"foreground\" | \"background\"} delete the mask of the layer's image, so that the whole image shows. A locked image takes it too → {glyph, layer, image}",
            has_doc,
            delete_mask
        )
        .targets(&[TargetKind::Layer]),
    ]
}

/// The one layer a command addresses; target lists are refused.
pub(super) fn layer_targets(s: &Session, p: &Params) -> Result<Targets> {
    let mut t = Targets::parse(p)?;
    if t.has_lists() {
        return Err(p.bad("takes no target lists: it acts on the layer's image"));
    }
    t.layer = Some(t.layer_id(s.font()?)?);
    t.side = t.side.of_image();
    Ok(t)
}

/// Runs `f` on the addressed image as one undo step. A missing or locked image refuses it,
/// unless `even_locked`.
fn edit_image<T>(s: &mut Session, p: &Params, t: &Targets, label: &str, even_locked: bool, f: impl FnOnce(&mut Image) -> Result<T>) -> Result<T> {
    s.edit(label, |font| {
        t.edit_layer(font, |l| {
            let image = image_slot(l, t.side).as_mut().ok_or_else(|| no_image(p, t))?;
            if image.locked && !even_locked {
                return Err(locked(p, t));
            }
            f(image)
        })
    })
}

/// The size of the image file at `path`, as [`AssetStore::on_layer`] gives it ([`file_size`]): what the pointer tools need
/// to hit, scale and crop a placed image without a window.
pub fn file_pixel_size(s: &Session, path: Option<&str>) -> Option<(f64, f64)> {
    file_size(s, path)
}

/// The size of the addressed image's file, refused when it cannot be learnt.
fn pixel_size(s: &Session, p: &Params, t: &Targets, why: &str) -> Result<(f64, f64)> {
    let file = file_of(s, t)?;
    let page = current(s, p, t)?.page.unwrap_or(1);
    page_size(s, file.as_deref(), page).ok_or_else(|| {
        let found = probe_page(s.assets().as_ref(), file.as_deref(), page);
        let reason = found.problem.unwrap_or_else(|| "its file states no pixel size".into());
        p.bad(format!("{why} needs the image's pixel size: {reason}"))
    })
}

// ── transforms ──────────────────────────────────────────────────────────────────────────────────

/// A transform as position, scale, rotation (degrees) and slant (degrees), the way format
/// versions 3 and 4 store an image's.
#[derive(Clone, Copy)]
struct Parts {
    pos: (f64, f64),
    scale: (f64, f64),
    angle: f64,
    slant: (f64, f64),
}

impl Parts {
    /// `t` decomposed; `None` for a matrix with shear, which has no rotation-and-scale form.
    fn of(t: &Transform) -> Option<Parts> {
        match *t {
            Transform::Decomposed { pos, scale, angle, slant } => Some(Parts { pos, scale, angle, slant }),
            Transform::Matrix([a, b, c, d, dx, dy]) => {
                let sx = a.hypot(b);
                let size = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
                // The columns must be at right angles: rotation times scale.
                if sx.is_nan() || sx <= 0.0 || sx.is_infinite() || (a * c + b * d).abs() > 1e-9 * size * size {
                    return None;
                }
                let (across, up, angle) = (sx, (a * d - b * c) / sx, b.atan2(a).to_degrees());
                // A mirrored image can be read in two ways. The one that is turned less is meant: an image at 30° that was
                // flipped left to right is at -30°, and not at 150° and flipped top to bottom.
                let (scale, angle) =
                    if up < 0.0 && angle.abs() > 90.0 { ((-across, -up), angle - 180.0_f64.copysign(angle)) } else { ((across, up), angle) };
                Some(Parts { pos: (dx, dy), scale, angle, slant: (0.0, 0.0) })
            }
        }
    }

    fn transform(self) -> Transform {
        Transform::Decomposed { pos: self.pos, scale: self.scale, angle: self.angle, slant: self.slant }
    }

    fn valid(self) -> bool {
        let finite = [self.angle, self.slant.0, self.slant.1].iter().all(|v| v.is_finite());
        let scale = |v: f64| in_range(v) && v != 0.0;
        finite && in_range(self.pos.0) && in_range(self.pos.1) && scale(self.scale.0) && scale(self.scale.1)
    }
}

/// `magnitude` with the sign of `like`, so a mirrored image stays mirrored.
fn signed(magnitude: f64, like: f64) -> f64 {
    if like < 0.0 { -magnitude } else { magnitude }
}

// ── description ─────────────────────────────────────────────────────────────────────────────────

/// `file`: what [`file_of`] gives for `image`.
fn describe(s: &Session, image: &Image, file: Option<&str>) -> Value {
    let page = image.page.unwrap_or(1);
    let found = probe_page(s.assets().as_ref(), file, page);
    let mut m = Map::new();
    m.insert("path".into(), json!(image.path));
    m.insert("resolved".into(), json!(found.resolved));
    if let Some(file) = file.and_then(|f| s.asset_file(f)) {
        m.insert("file".into(), json!(file.to_string_lossy()));
    }
    m.insert("format".into(), json!(format_name(found.format)));
    if let Some((w, h)) = found.pixels {
        m.insert("pixelWidth".into(), json!(w));
        m.insert("pixelHeight".into(), json!(h));
    }
    match Parts::of(&image.transform) {
        Some(parts) => {
            m.insert("x".into(), json!(parts.pos.0));
            m.insert("y".into(), json!(parts.pos.1));
            if let Some((w, h)) = page_size(s, file, page) {
                m.insert("width".into(), json!(w * parts.scale.0.abs()));
                m.insert("height".into(), json!(h * parts.scale.1.abs()));
            }
            m.insert("rotation".into(), json!(parts.angle));
            m.insert("scale".into(), json!([parts.scale.0, parts.scale.1]));
            m.insert("slant".into(), json!([parts.slant.0, parts.slant.1]));
        }
        None => {
            let a = image.transform.affine().as_coeffs();
            let [_, _, _, _, x, y] = a;
            m.insert("x".into(), json!(x));
            m.insert("y".into(), json!(y));
            m.insert("matrix".into(), json!(a));
        }
    }
    m.insert("crop".into(), json!(image.stored_crop()));
    m.insert("mask".into(), image.mask.as_ref().map_or(Value::Null, |mask| json!({ "hidden": mask.hidden })));
    if let Some(page) = image.page {
        m.insert("page".into(), json!(page));
    }
    m.insert("adjustments".into(), s.font().map_or_else(|_| json!([]), |font| super::adjust::described(font, image).into()));
    m.insert("locked".into(), json!(image.locked));
    if let Some(alpha) = image.alpha {
        m.insert("alpha".into(), json!(alpha));
    }
    if let Some(problem) = found.problem {
        m.insert("problem".into(), json!(problem));
    }
    Value::Object(m)
}

/// The result of an editing command: the layer and the image after the edit.
fn edited(s: &Session, p: &Params, t: &Targets) -> Result<Value> {
    let image = current(s, p, t)?;
    Ok(json!({ "glyph": t.glyph, "layer": t.layer, "image": describe(s, image, file_of(s, t)?.as_deref()) }))
}

// ── commands ────────────────────────────────────────────────────────────────────────────────────

/// One file placed on one glyph.
struct Placement {
    glyph: String,
    file: String,
    image: Image,
    format: ImageFormat,
    pixels: Option<(u32, u32)>,
}

/// The file name without its folder and last extension (`Dje-cy.jpeg` → `Dje-cy`).
pub(super) fn glyph_name_of(file: &str) -> Option<&str> {
    let name = file.rsplit(['/', '\\']).next()?;
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name,
    };
    (!stem.is_empty()).then_some(stem)
}

fn listed(files: &[&str]) -> String {
    let mut out = files.iter().take(MAX_LISTED).map(|f| format!("`{f}`")).collect::<Vec<_>>().join(", ");
    if files.len() > MAX_LISTED {
        out.push_str(&format!(" and {} more", files.len() - MAX_LISTED));
    }
    out
}

fn add_image(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("glyph.addImage", p)?;
    let files = p.strings("files")?;
    if files.is_empty() {
        return Err(p.bad("`files` must name at least one file"));
    }
    if files.len() > MAX_ADD_IMAGE_FILES {
        return Err(p.bad(format!("`files` names {} files; at most {MAX_ADD_IMAGE_FILES} are placed at once", files.len())));
    }
    let side = match p.opt_str("side")? {
        None => LayerSide::Foreground,
        Some(v) => LayerSide::parse(v)
            .filter(|side| !side.is_mask())
            .ok_or_else(|| p.bad(format!("`side` must be \"foreground\" or \"background\", got \"{v}\"")))?,
    };
    let page = match p.opt_f64("page")? {
        None => 1,
        Some(v) if v >= 1.0 && v.fract() == 0.0 && v <= MAX_COORDINATE => v as u32,
        Some(v) => return Err(p.bad(format!("`page` must be the number of a page, from 1, got {v}"))),
    };
    let font = s.font()?;
    let layer = match p.opt_str("layer")? {
        Some(id) => id.to_string(),
        None => font.default_master()?.id.clone(),
    };

    // Which file goes on which glyph.
    let mut pairs: Vec<(String, &str)> = Vec::new();
    let mut unmatched: Vec<&str> = Vec::new();
    match p.opt_glyphs("glyphs", font)? {
        Some(glyphs) => {
            let [file] = files.as_slice() else {
                return Err(p.bad("with `glyphs`, give one file; without `glyphs`, several files are matched to glyphs by name"));
            };
            pairs.extend(glyphs.into_iter().map(|g| (g, *file)));
        }
        None => {
            let mut by_glyph: HashMap<&str, &str> = HashMap::with_capacity(files.len());
            for &file in &files {
                match glyph_name_of(file).filter(|name| font.glyph(name).is_some()) {
                    Some(name) => {
                        if let Some(first) = by_glyph.insert(name, file) {
                            return Err(p.bad(format!("`{first}` and `{file}` both name glyph `{name}`: give one file per glyph")));
                        }
                        pairs.push((name.to_string(), file));
                    }
                    None => unmatched.push(file),
                }
            }
            if pairs.is_empty() {
                return Err(p.bad(format!("no file is named after a glyph of the font: {}", listed(&unmatched))));
            }
        }
    }

    let mut skipped = Vec::new();
    pairs.retain(|(glyph, _)| {
        let held = font.glyph(glyph).is_some_and(|g| g.info.locked);
        if held {
            skipped.push(locked_entry(glyph));
        }
        !held
    });

    // Read every file before anything changes, so a bad file refuses the whole call. Each file
    // is read once, however many glyphs it goes on.
    let store = s.assets();
    let mut read: HashMap<&str, ReadImage> = HashMap::new();
    let mut placements = Vec::with_capacity(pairs.len());
    for (glyph, file) in pairs {
        let (image, format, pixels) = match read.get(file) {
            Some(known) => known.clone(),
            None => {
                let known = read_page(s, store.as_ref(), &p, file, page)?;
                read.insert(file, known.clone());
                known
            }
        };
        placements.push(Placement { glyph, file: file.to_string(), image, format, pixels });
    }

    let replaced = s.edit("Add Image", |font| {
        let mut replaced = Vec::with_capacity(placements.len());
        for place in &placements {
            let mut image = place.image.clone();
            if let Some(l) = font.glyph(&place.glyph).and_then(|glyph| glyph.layers.iter().find(|l| l.id == layer)) {
                super::adjust::join_page(font, l, &mut image);
            }
            let mut t = Targets::new("glyph.addImage", place.glyph.clone(), Some(layer.clone()));
            t.side = side;
            let had = t.edit_layer(font, |l| {
                let slot = image_slot(l, side);
                if slot.as_ref().is_some_and(|i| i.locked) {
                    return Err(locked(&p, &t));
                }
                Ok(slot.replace(image).is_some())
            })?;
            replaced.push(had);
        }
        Ok(replaced)
    })?;

    let placed: Vec<Value> = placements
        .iter()
        .zip(replaced)
        .map(|(place, replaced)| {
            let scale = Parts::of(&place.image.transform).map_or([1.0, 1.0], |q| [q.scale.0, q.scale.1]);
            json!({
                "glyph": place.glyph, "layer": layer, "file": place.file, "path": place.image.path,
                "format": format_name(place.format), "pixelWidth": place.pixels.map(|p| p.0), "pixelHeight": place.pixels.map(|p| p.1),
                "scale": scale, "replaced": replaced,
            })
        })
        .collect();
    Ok(json!({ "placed": placed, "unmatched": unmatched, "skipped": skipped }))
}

/// An image as Add Image places it, its format and its pixel size when known.
pub(super) type ReadImage = (Image, ImageFormat, Option<(u32, u32)>);

/// The image Add Image places for `file`, its format and pixel size. Its header is
/// looked for in the file's start ([`HEADER_BYTES`]), and in all of it when it lies beyond, as a TIFF's may.
pub(super) fn read_image(s: &Session, store: &dyn AssetStore, p: &Params, file: &str) -> Result<ReadImage> {
    read_page(s, store, p, file, 1)
}

/// [`read_image`] of page `page` of a PDF.
fn read_page(s: &Session, store: &dyn AssetStore, p: &Params, file: &str, page: u32) -> Result<ReadImage> {
    let stored = s.stored_image_path(file).ok_or_else(|| p.bad(format!("`{file}` is not a usable file path")))?;
    let mut bytes = store.read_head(&stored, HEADER_BYTES).map_err(|e| p.bad(e.to_string()))?;
    let cut = bytes.len() >= HEADER_BYTES;
    let mut info = imagery::sniff(&bytes);
    let tiff_without_resolution = matches!(&info, Ok(i) if i.format == ImageFormat::Tiff) && imagery::resolution(&bytes).is_none();
    // A PDF's page size is read from the whole file.
    let pdf = matches!(&info, Ok(i) if i.format == ImageFormat::Pdf);
    if cut && (info.is_err() || tiff_without_resolution || pdf) {
        bytes = store.read(&stored).map_err(|e| p.bad(e.to_string()))?;
        info = imagery::sniff(&bytes);
    }
    let info = info.map_err(|e| p.bad(format!("`{file}`: {e}")))?;
    if info.format == ImageFormat::Other {
        return Err(p.bad(format!("`{file}` is not a PNG, JPEG, TIFF, PDF, PSD or SVG file")));
    }
    // A PDF's own space is in points already.
    let (ppi_x, ppi_y) = match info.format {
        ImageFormat::Pdf => (POINTS_PER_INCH, POINTS_PER_INCH),
        _ => imagery::resolution(&bytes).unwrap_or((DEFAULT_PPI, DEFAULT_PPI)),
    };
    if page > 1 && info.format != ImageFormat::Pdf {
        return Err(p.bad(format!("`{file}` has one page only")));
    }
    let linked = s.link_facts(&stored).linked;
    let parts = Parts { pos: (0.0, 0.0), scale: (POINTS_PER_INCH / ppi_x, POINTS_PER_INCH / ppi_y), angle: 0.0, slant: (0.0, 0.0) };
    let mut image = Image {
        id: Default::default(),
        path: Some(stored),
        page: (page > 1).then_some(page),
        transform: parts.transform(),
        crop: None,
        alpha: None,
        locked: false,
        extra: Extra::new(),
        ..Image::default()
    };
    // By it a file that changes later is known.
    if let Some(linked) = linked {
        linked.keep(&mut image);
    }
    // A PDF whose page cannot be read is still placed, as a reference without a size.
    let pixels = match info.format {
        ImageFormat::Pdf if page > 1 => Some(pdf_page_size(&bytes, page).map_err(|e| p.bad(format!("`{file}`: {e}")))?),
        ImageFormat::Pdf => pdf_size(&bytes).ok(),
        _ => (info.width > 0 && info.height > 0).then_some((info.width, info.height)),
    };
    Ok((image, info.format, pixels))
}

fn set_transform(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.setTransform", p)?;
    let t = layer_targets(s, &p)?;
    let coordinate = |key: &str| -> Result<Option<f64>> {
        match p.opt_f64(key)? {
            Some(v) if !in_range(v) => Err(p.bad(format!("`{key}` must be within ±{MAX_COORDINATE}, got {v}"))),
            other => Ok(other),
        }
    };
    let size = |key: &str| -> Result<Option<f64>> {
        match p.opt_f64(key)? {
            Some(v) if v <= 0.0 || v > MAX_COORDINATE => Err(p.bad(format!("`{key}` must be more than 0 and at most {MAX_COORDINATE}, got {v}"))),
            other => Ok(other),
        }
    };
    let (x, y) = (coordinate("x")?, coordinate("y")?);
    let (width, height) = (size("width")?, size("height")?);
    // `+ 0.0` turns -0 into 0.
    let rotation = p.opt_f64("rotation")?.map(|r| r.rem_euclid(360.0) + 0.0);
    if x.is_none() && y.is_none() && width.is_none() && height.is_none() && rotation.is_none() {
        return Err(p.bad("give at least one of `x`, `y`, `width`, `height` or `rotation`"));
    }
    let image = current(s, &p, &t)?;
    if image.locked {
        return Err(locked(&p, &t));
    }
    let pixels = if width.is_none() && height.is_none() { None } else { Some(pixel_size(s, &p, &t, "setting the width or height")?) };
    let only_moves = width.is_none() && height.is_none() && rotation.is_none();
    edit_image(s, &p, &t, "Set Image Transform", false, |image| {
        // A matrix with shear can still be moved.
        if let (true, Transform::Matrix(mut m)) = (only_moves, image.transform) {
            if let Some(x) = x
                && let Some(dx) = m.get_mut(4)
            {
                *dx = x;
            }
            if let Some(y) = y
                && let Some(dy) = m.get_mut(5)
            {
                *dy = y;
            }
            image.place(Transform::Matrix(m));
            return Ok(());
        }
        let mut parts = Parts::of(&image.transform).ok_or_else(|| p.bad("the image is sheared: only `x` and `y` can be set"))?;
        if let Some(x) = x {
            parts.pos.0 = x;
        }
        if let Some(y) = y {
            parts.pos.1 = y;
        }
        if let (Some(w), Some((pw, _))) = (width, pixels) {
            parts.scale.0 = signed(w / pw, parts.scale.0);
        }
        if let (Some(h), Some((_, ph))) = (height, pixels) {
            parts.scale.1 = signed(h / ph, parts.scale.1);
        }
        if let Some(r) = rotation {
            parts.angle = r;
        }
        if !parts.valid() {
            return Err(p.bad(format!("the image would be scaled to 0 or beyond ±{MAX_COORDINATE}")));
        }
        image.place(parts.transform());
        Ok(())
    })?;
    edited(s, &p, &t)
}

fn set_locked(s: &mut Session, p: &Value, id: &'static str, label: &str, lock: bool) -> Result<Value> {
    let p = Params::new(id, p)?;
    let t = layer_targets(s, &p)?;
    edit_image(s, &p, &t, label, true, |image| {
        image.locked = lock;
        Ok(())
    })?;
    Ok(json!({ "glyph": t.glyph, "layer": t.layer, "locked": lock }))
}

fn lock(s: &mut Session, p: &Value) -> Result<Value> {
    set_locked(s, p, "image.lock", "Lock Image", true)
}

fn unlock(s: &mut Session, p: &Value) -> Result<Value> {
    set_locked(s, p, "image.unlock", "Unlock Image", false)
}

fn set_opacity(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.setOpacity", p)?;
    let t = layer_targets(s, &p)?;
    let opacity = p.opt_f64("opacity")?.ok_or_else(|| p.bad("`opacity` is missing"))?;
    if !(0.0..=100.0).contains(&opacity) {
        return Err(p.bad(format!("`opacity` must be from 0 to 100, got {opacity}")));
    }
    edit_image(s, &p, &t, "Set Image Opacity", true, |image| {
        image.alpha = Some(opacity);
        Ok(())
    })?;
    edited(s, &p, &t)
}

/// Shows only `crop` of the addressed image, or all of it: by its crop where it is exported, else by a mask.
fn show_part(s: &mut Session, p: &Params, t: &Targets, label: &str, crop: Option<[f64; 4]>) -> Result<()> {
    let exported = t.resolve(s.font()?)?.layer.exports_image();
    edit_image(s, p, t, label, false, |image| {
        let mask = match crop.filter(|_| !exported) {
            None => None,
            Some(crop) => Some(Mask::of_crop(crop, &image.transform).ok_or_else(|| p.bad("the image is placed so that nothing of it can be seen"))?),
        };
        (image.crop, image.mask) = (crop.filter(|_| exported), mask);
        Ok(())
    })
}

fn add_mask(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.addMask", p)?;
    let t = layer_targets(s, &p)?;
    let image = current(s, &p, &t)?;
    if image.mask.is_some() {
        return Err(p.bad("the image has a mask"));
    }
    let font = s.font()?;
    let layer = t.resolve(font)?.layer;
    if layer.exports_image() {
        return Err(p.bad("the image is a part of the exported glyph: image.setCrop shows a part of it"));
    }
    let Rect { x0, y0, mut x1, y1 } = super::adjust::letter_box(font, layer);
    // A mark has no width of its own.
    if x1 - x0 < 1.0 {
        x1 = x0 + f64::from(font.units_per_em) / 2.0;
    }
    if y1 <= y0 {
        return Err(p.bad("the ascender of the master is not above its descender"));
    }
    let nodes = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| Node::new(x, y, NodeKind::Line));
    edit_image(s, &p, &t, "Add Mask", true, |image| {
        image.mask = Some(Mask::new(vec![Shape::Path(Path::new(true, nodes.to_vec()))]));
        Ok(())
    })?;
    edited(s, &p, &t)
}

fn no_mask(p: &Params) -> EngineError {
    p.bad("the image has no mask")
}

fn set_mask(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.setMask", p)?;
    let t = layer_targets(s, &p)?;
    if p.get("hidden").is_none() {
        return Err(p.bad("`hidden` is missing"));
    }
    let hidden = p.bool_or("hidden", false)?;
    let label = if hidden { "Hide Mask" } else { "Show Mask" };
    edit_image(s, &p, &t, label, true, |image| {
        image.mask.as_mut().ok_or_else(|| no_mask(&p))?.hidden = hidden;
        Ok(())
    })?;
    edited(s, &p, &t)
}

fn delete_mask(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.deleteMask", p)?;
    let t = layer_targets(s, &p)?;
    edit_image(s, &p, &t, "Delete Mask", true, |image| image.mask.take().map(|_| ()).ok_or_else(|| no_mask(&p)))?;
    edited(s, &p, &t)
}

fn set_crop(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.setCrop", p)?;
    let t = layer_targets(s, &p)?;
    let rect = p.array("rect")?;
    let numbers: Vec<f64> = rect.iter().filter_map(Value::as_f64).filter(|v| v.is_finite()).collect();
    let ([x, y, w, h], 4) = (numbers.as_slice(), rect.len()) else {
        return Err(p.bad("`rect` must be [x, y, width, height], four finite numbers"));
    };
    let (x, y, mut w, mut h) = (*x, *y, *w, *h);
    if x < 0.0 || y < 0.0 || w <= 0.0 || h <= 0.0 || x + w > MAX_COORDINATE || y + h > MAX_COORDINATE {
        return Err(p.bad(format!("`rect` must start at 0 or more and have a width and height above 0, within {MAX_COORDINATE} pixels")));
    }
    let image = current(s, &p, &t)?;
    if image.locked {
        return Err(locked(&p, &t));
    }
    // A file that cannot be read keeps the rectangle as given.
    if let Some((pw, ph)) = page_size(s, file_of(s, &t)?.as_deref(), image.page.unwrap_or(1)) {
        // An SVG states its size in single precision: 12.7 reads as a hair less.
        let beyond = |from: f64, length: f64, size: f64| from >= size || from + length > size * (1.0 + 1e-6);
        if beyond(x, w, pw) || beyond(y, h, ph) {
            return Err(p.bad(format!("`rect` reaches beyond the image, which is {pw} × {ph} pixels")));
        }
        (w, h) = (w.min(pw - x), h.min(ph - y));
    }
    show_part(s, &p, &t, "Crop Image", Some([x, y, w, h]))?;
    edited(s, &p, &t)
}

/// The layer bounds, from 0 to the advance width and from the master's descender to its
/// ascender, in the image's pixel space and within the image.
fn layer_bounds_crop(font: &Font, layer: &Layer, image: &Image, (pw, ph): (f64, f64)) -> Option<[f64; 4]> {
    let master = font.master(&layer.master).ok()?;
    let upm = f64::from(font.units_per_em);
    let ascender = font.metric_pos(master, metric::ASCENDER, upm * 0.8);
    let descender = font.metric_pos(master, metric::DESCENDER, -upm * 0.2);
    let affine = image.transform.affine();
    let det = affine.determinant();
    if det.is_nan() || det.abs() <= f64::EPSILON {
        return None;
    }
    let to_pixels = affine.inverse();
    let [a, b, c, d] =
        [(0.0, descender), (layer.width, descender), (layer.width, ascender), (0.0, ascender)].map(|(x, y)| to_pixels * Point::new(x, y));
    let bounds = Rect::from_points(a, c).union_pt(b).union_pt(d);
    let crop = bounds.intersect(Rect::new(0.0, 0.0, pw, ph));
    let values = [crop.x0, crop.y0, crop.width(), crop.height()];
    (crop.width() > 0.0 && crop.height() > 0.0 && values.iter().all(|v| v.is_finite())).then_some(values)
}

fn set_crop_to_layer_bounds(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.setCropToLayerBounds", p)?;
    let t = layer_targets(s, &p)?;
    let image = current(s, &p, &t)?;
    if image.locked {
        return Err(locked(&p, &t));
    }
    let pixels = pixel_size(s, &p, &t, "cropping to the layer bounds")?;
    let font = s.font()?;
    let layer = t.resolve(font)?.layer;
    let crop = layer_bounds_crop(font, layer, image, pixels).ok_or_else(|| p.bad("the image lies outside the layer bounds"))?;
    show_part(s, &p, &t, "Set Crop to Layer Bounds", Some(crop))?;
    edited(s, &p, &t)
}

fn reset_crop(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.resetCrop", p)?;
    let t = layer_targets(s, &p)?;
    show_part(s, &p, &t, "Reset Crop", None)?;
    edited(s, &p, &t)
}

fn get_info(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.getInfo", p)?;
    let t = layer_targets(s, &p)?;
    let r = t.resolve(s.font()?)?;
    let file = file_of(s, &t)?;
    let image = image_of(r.layer, t.side).map(|i| describe(s, i, file.as_deref()));
    Ok(json!({ "glyph": t.glyph, "layer": t.layer, "side": t.side.as_str(), "image": image }))
}

fn get_traced_page(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("image.getTracedPage", p)?;
    let t = layer_targets(s, &p)?;
    let font = s.font()?;
    let r = t.resolve(font)?;
    let kept = image_of(r.layer, t.side).and_then(|image| crate::kept_pages::of_image(font, image));
    let page = kept.map(|(kept, at)| {
        let glyphs = crate::kept_pages::all(font).into_iter().find(|(own, _)| own.is_same(&kept)).map(|(_, glyphs)| glyphs).unwrap_or_default();
        let stored = s.stored_scan(&kept.file);
        let resolved = s.asset_file(&stored).map(|file| file.to_string_lossy().into_owned());
        json!({
            "file": kept.file, "resolved": resolved, "exists": s.assets().exists(&stored), "page": kept.page, "position": at,
            "glyphs": glyphs, "work": &*kept.work,
        })
    });
    Ok(json!({ "glyph": t.glyph, "layer": t.layer, "side": t.side.as_str(), "page": page }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placed_pdf_decodes_to_the_pixels_of_its_page() {
        let content = "0 0 0 rg 0 0 50 100 re f";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        ];
        let mut pdf = b"%PDF-1.5\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for o in offsets {
            pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());

        let d = decode_pixels(&pdf, imagery::MAX_PIXELS).unwrap();
        assert_eq!((d.image.width, d.image.height), (400, 400), "four pixels per point");
        assert_eq!(d.units_per_pixel, 0.25);
        let alpha = |x: usize, y: usize| d.image.pixels[(y * 400 + x) * 4 + 3];
        assert_eq!(alpha(100, 200), 255, "the left half is painted");
        assert_eq!(alpha(300, 200), 0, "the right half is transparent");

        // A smaller budget lowers the resolution.
        let d = decode_pixels(&pdf, 10_000).unwrap();
        assert!(d.image.width <= 100 && d.units_per_pixel >= 1.0, "{} pixels wide", d.image.width);
        // A PDF cut short is refused.
        assert!(decode_pixels(b"%PDF-1.5\n1 0 obj", imagery::MAX_PIXELS).is_err());
    }

    #[test]
    fn file_names_give_glyph_names() {
        assert_eq!(glyph_name_of("/scans/Dje-cy.jpeg"), Some("Dje-cy"));
        assert_eq!(glyph_name_of("A.alt.png"), Some("A.alt"));
        assert_eq!(glyph_name_of("C:\\scans\\a.PNG"), Some("a"));
        assert_eq!(glyph_name_of("noext"), Some("noext"));
        assert_eq!(glyph_name_of(".png"), Some(".png"));
        assert_eq!(glyph_name_of("folder/"), None);
    }

    #[test]
    fn matrices_decompose_into_rotation_and_scale() {
        let parts = Parts { pos: (10.0, -5.0), scale: (0.5, -2.0), angle: 30.0, slant: (0.0, 0.0) };
        let m = parts.transform().affine().as_coeffs();
        let back = Parts::of(&Transform::Matrix(m)).unwrap();
        assert!((back.angle - 30.0).abs() < 1e-9 && (back.scale.0 - 0.5).abs() < 1e-9 && (back.scale.1 + 2.0).abs() < 1e-9);
        assert_eq!(back.pos, (10.0, -5.0));
        // Flipped left to right, an image at 30° is at -30°.
        let flipped = Parts { scale: (-0.5, 2.0), angle: -30.0, ..parts };
        let back = Parts::of(&Transform::Matrix(flipped.transform().affine().as_coeffs())).unwrap();
        assert!((back.angle + 30.0).abs() < 1e-9 && (back.scale.0 + 0.5).abs() < 1e-9 && (back.scale.1 - 2.0).abs() < 1e-9);
        // Shear has no such form.
        assert!(Parts::of(&Transform::Matrix([1.0, 0.0, 0.5, 1.0, 0.0, 0.0])).is_none());
    }
}
