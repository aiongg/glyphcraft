//! Copy, Cut and Paste of notes and of the picture behind the letter.
//!
//! `edit.copy` with `annotations` alone writes the notes as clipboard text, with `image: true` the picture: its file, its mask and
//! adjustments and how it is placed, not the file's content. `edit.paste` of that text adds the notes to the layer, or puts the picture behind it in the
//! place of the one that is there. In a font with other units per em both keep their size on the em.

use std::collections::{BTreeMap, HashSet};

use glyphcraft_model::{Annotation, Font, Image, Layer, LayerSide, MAX_ANNOTATIONS, ScanPage, Transform};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::common::in_range;
use super::image::{image_of, image_slot};
use super::*;
use crate::params::{Params, Targets};

/// The `format` of copied notes.
pub const NOTES_FORMAT: &str = "glyphcraft-notes";
/// The `format` of a copied picture.
pub const PICTURE_FORMAT: &str = "glyphcraft-picture";
const VERSION: u32 = 1;
/// Longest clipboard text read, in bytes.
const MAX_TEXT: usize = 1 << 20;
/// The longest path of a picture's file, in bytes.
const MAX_PATH: usize = 4096;
const KINDS: [&str; 5] = ["Text", "Arrow", "Circle", "Plus", "Minus"];

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Clip {
    format: String,
    version: u32,
    units_per_em: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    notes: Vec<Annotation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    picture: Option<Image>,
    /// The page the picture lies on, when that has adjustments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scan: Option<ScanPage>,
    /// The picture's file on disk, for a paste into a font in another folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    /// The checksum of the scan of `scan`, when the font holds it itself ([`Session::copied_paths`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, String>,
}

/// Whether the targets are notes and nothing else.
fn only_notes(t: &Targets) -> bool {
    !t.annotations.is_empty() && t.points.is_empty() && t.segments.is_empty() && t.shapes.is_empty() && t.anchors.is_empty() && t.guides.is_empty()
}

/// `edit.copy` of a picture or of notes; `None` when the parameters ask for neither.
pub(super) fn copy(s: &Session, p: &Params) -> Result<Option<Value>> {
    let picture = p.bool_or("image", false)?;
    if !picture && p.get("annotations").is_none() {
        return Ok(None);
    }
    let t = Targets::parse(p)?;
    if !picture && !only_notes(&t) {
        return Ok(None);
    }
    let font = s.font()?;
    let r = t.resolve(font)?;
    let mut clip = Clip {
        format: NOTES_FORMAT.into(),
        version: VERSION,
        units_per_em: font.units_per_em,
        notes: Vec::new(),
        picture: None,
        scan: None,
        file: None,
        files: BTreeMap::new(),
    };
    if picture {
        let image = image_of(r.layer, t.side).ok_or_else(|| super::image::no_image(p, &t))?;
        clip.format = PICTURE_FORMAT.into();
        let on: HashSet<&str> = image.scan.as_deref().into_iter().collect();
        clip.scan = s.copied_scans(font, &on).pop();
        clip.files = s.copied_paths(font, clip.scan.as_slice(), std::iter::empty());
        clip.file = super::image::file_of(s, &t)?.and_then(|stored| s.asset_file(&stored)).map(|file| file.to_string_lossy().into_owned());
        let mut carrier = Layer::new("", 0.0);
        carrier.info.image = Some(image.clone());
        crate::links::note_held(font, std::iter::once(&mut carrier));
        clip.picture = carrier.info.image.take();
    } else {
        clip.notes = t.annotations.iter().filter_map(|&at| r.parts.annotations.get(at).cloned()).collect();
    }
    let text = serde_json::to_string(&clip).map_err(|e| p.bad(e.to_string()))?;
    Ok(Some(json!({ "json": text })))
}

/// `edit.cut` of a picture or of notes: copied, then deleted as one step.
pub(super) fn cut(s: &mut Session, p: &Params) -> Result<Option<Value>> {
    let Some(mut out) = copy(s, p)? else { return Ok(None) };
    let t = Targets::parse(p)?;
    crate::check_unlocked(t.resolve(s.font()?)?.glyph)?;
    let mut targets = t.to_json();
    if let Some(map) = targets.as_object_mut()
        && p.bool_or("image", false)?
    {
        map.insert("image".into(), json!(true));
    }
    let deleted = s.one_step("Cut", |s| s.execute("edit.delete", &targets))?;
    if let (Some(out), Some(selection)) = (out.as_object_mut(), deleted.get("selection")) {
        out.insert("selection".into(), selection.clone());
    }
    Ok(Some(out))
}

/// Whether `text`, clipboard text, holds copied notes or a copied picture, and which.
pub(super) fn holds(text: &str) -> Option<&'static str> {
    #[derive(Deserialize)]
    struct Header {
        format: String,
    }
    let text = text.trim_start();
    if !text.starts_with('{') || !(text.contains(NOTES_FORMAT) || text.contains(PICTURE_FORMAT)) || text.len() > MAX_TEXT {
        return None;
    }
    match serde_json::from_str::<Header>(text).ok()?.format.as_str() {
        NOTES_FORMAT => Some("notes"),
        PICTURE_FORMAT => Some("picture"),
        _ => None,
    }
}

/// Everything a clipboard from elsewhere can get wrong.
fn decode(p: &Params, text: &str, to: u16) -> Result<Clip> {
    let mut clip: Clip = serde_json::from_str(text.trim_start()).map_err(|e| p.bad(format!("the clipboard cannot be read: {e}")))?;
    if clip.version > VERSION {
        return Err(p.bad(format!("the clipboard has version {}; this version reads up to {VERSION}", clip.version)));
    }
    let ratio = if p.bool_or("scale", true)? && clip.units_per_em > 0 { f64::from(to) / f64::from(clip.units_per_em) } else { 1.0 };
    for note in &mut clip.notes {
        (note.x, note.y, note.width) = (note.x * ratio, note.y * ratio, note.width * ratio);
        if !KINDS.contains(&note.kind.as_str())
            || ![note.x, note.y, note.width].into_iter().all(in_range)
            || note.width < 0.0
            || !note.angle.is_finite()
        {
            return Err(p.bad("the clipboard holds a note this font cannot take"));
        }
    }
    if let Some(picture) = &mut clip.picture {
        let placed = match picture.transform {
            Transform::Decomposed { pos, scale, angle, slant } => {
                Transform::Decomposed { pos: (pos.0 * ratio, pos.1 * ratio), scale: (scale.0 * ratio, scale.1 * ratio), angle, slant }
            }
            Transform::Matrix(m) => Transform::Matrix(m.map(|v| v * ratio)),
        };
        picture.place(placed);
        picture.locked = false;
        let fine = picture.transform.affine().as_coeffs().into_iter().all(in_range)
            && picture.crop.is_none_or(|crop| crop.into_iter().all(in_range))
            && picture.alpha.is_none_or(|alpha| (0.0..=100.0).contains(&alpha))
            && picture.path.as_ref().is_some_and(|path| !path.is_empty() && path.len() <= MAX_PATH);
        if !fine {
            return Err(p.bad("the clipboard holds a picture this font cannot take"));
        }
    }
    Ok(clip)
}

/// The path the font stores for a pasted picture: its own when that names the same file here, else one to the file it
/// came from.
fn stored_path(s: &Session, master: &str, path: &str, file: Option<&str>) -> Option<String> {
    let here = s.asset_file(&s.assets().on_layer(master, path));
    match file.filter(|file| file.len() <= MAX_PATH) {
        Some(file) if here.as_deref() != Some(std::path::Path::new(file)) => s.stored_image_path(file),
        _ => Some(path.to_owned()),
    }
}

/// `edit.paste` of copied notes or a copied picture; `None` when the clipboard text holds neither.
pub(super) fn paste(s: &mut Session, p: &Params) -> Result<Option<Value>> {
    let mut text = None;
    for key in ["json", "text"] {
        if let Some(found) = p.opt_str(key)?
            && holds(found).is_some()
        {
            text = Some(found);
            break;
        }
    }
    let Some(text) = text else { return Ok(None) };
    let mut t = Targets::parse(p)?;
    let font: &Font = s.font()?;
    let clip = decode(p, text, font.units_per_em)?;
    let layer = t.layer_id(font)?;
    t.layer = Some(layer.clone());
    let master = t.resolve(font)?.layer.master.clone();
    let mut selection = Targets::new(p.command(), t.glyph.clone(), Some(layer.clone())).to_json();
    let picture = match clip.picture {
        Some(mut image) => {
            let side: LayerSide = t.side;
            let now = image_of(t.resolve(s.font()?)?.layer, side);
            if now.is_some_and(|now| now.locked) {
                return Err(super::image::locked(p, &t));
            }
            let path = image.path.as_deref().and_then(|path| stored_path(s, &master, path, clip.file.as_deref()));
            image.path = Some(path.ok_or_else(|| p.bad("the picture's file cannot be used here"))?);
            image.id = Default::default();
            Some(image)
        }
        None => None,
    };
    // A file the font it was copied in holds itself comes along.
    let mut carrier = Layer::new("", 0.0);
    carrier.info.image = picture;
    let mut files = s.bring_packed(std::iter::once(&mut carrier));
    let mut pages: Vec<ScanPage> = clip.scan.into_iter().collect();
    s.bring_scans(&mut pages, &mut files, &clip.files, std::iter::once(&mut carrier));
    let picture = carrier.info.image.take();
    let earlier = s.state_with_resting(&pages);
    let (pasted, left) = s.edit("Paste", |font| {
        let pasted = t.edit_layer(font, |l| {
            if let Some(image) = picture {
                *image_slot(l, t.side) = Some(image);
                return Ok(Vec::new());
            }
            let before = l.info.annotations.len();
            if before.saturating_add(clip.notes.len()) > MAX_ANNOTATIONS {
                return Err(p.bad(format!("a layer holds at most {MAX_ANNOTATIONS} notes")));
            }
            l.info.annotations.extend(clip.notes);
            Ok((before..l.info.annotations.len()).collect())
        })?;
        font.take_scans(&pages);
        earlier.iter().for_each(|earlier| crate::kept_pages::bring_resting(font, earlier));
        Ok((pasted, crate::image_carry::settle(font, &files)))
    })?;
    if let Some(map) = selection.as_object_mut()
        && !pasted.is_empty()
    {
        map.insert("annotations".into(), json!(pasted));
    }
    let mut out = json!({ "glyph": t.glyph, "layer": layer, "selection": selection });
    super::glyph_set::warn(&mut out, left);
    Ok(Some(out))
}
