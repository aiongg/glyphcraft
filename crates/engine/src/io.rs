//! Part of `io`: what no area uses of it.

pub(crate) mod new_ufos;

pub use glyphcraft_engine_base::io::*;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use glyphcraft_color::AssetStore;
use glyphcraft_engine_base::work;
use glyphcraft_io_ufo::ufo::FilesFrom;
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Family, Font, SourceFormat};
use serde_json::Value;

use crate::cmd::file_io::resolved;
use crate::{EngineError, Result};

/// Puts the variation sequences that glyph names stand for into the font's list when a document of
/// another format becomes a UFO or a designspace, where a name gives none. The caller then makes
/// `font` one of `format`.
pub(crate) fn keep_sequences(font: &mut Font, format: SaveFormat) {
    if !format.is_ufo() || glyphcraft_model::is_ufo_family(font.source.format) {
        return;
    }
    let all = glyphcraft_model::effective_variation_sequences(font);
    if all.iter().any(|(_, named)| *named) {
        Arc::make_mut(&mut font.info).variation_sequences = all.into_iter().map(|(s, _)| s).collect();
    }
}

/// Whether `a` and `b` are one file, also where the disk takes upper and lower case for the same. Two hard links to one
/// file are two: a save to one leaves the other as it is.
pub(crate) fn one_file(a: &Path, b: &Path) -> bool {
    let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let folder = |path: &Path| path.parent().map(resolved);
    resolved(a) == resolved(b) || (name(a) == name(b) && folder(a) == folder(b) && places(a).iter().any(|place| places(b).contains(place)))
}

/// What [`export_ufos`] wrote: each UFO's path, master and number of files written.
pub struct Exported {
    pub files: Vec<(PathBuf, String, usize)>,
    pub losses: Vec<Value>,
}

/// What [`export_ufos`] would leave out of `font`, worked out without writing, as [`save_losses`]
/// works it out for a save.
pub fn export_losses(font: &Font) -> Vec<Value> {
    export_losses_with(font, None)
}

/// The image files an export to UFO reads.
#[derive(Clone, Copy)]
pub struct ImageFiles<'a> {
    /// Where they are read.
    pub assets: &'a dyn AssetStore,
    /// The font is in the document of a UFO, whose bare image names are files of its own
    /// `images/` folder: only paths that name a folder are read.
    pub in_ufo: bool,
}

/// [`export_losses`] for an export that reads the image files `images` gives.
pub(crate) fn export_losses_with(font: &Font, images: Option<ImageFiles<'_>>) -> Vec<Value> {
    let mut font = font.clone();
    font.source.ufo_version = Some(3);
    // The store reads them all the same, and a UFO has its own place for images.
    crate::links::drop_packed(&mut font, |_| true);
    let finished = images.and_then(|images| crate::scan_view::finish(&mut font, images.assets, None, false, None).ok()).unwrap_or_default();
    let converted = ufo_images_as_png_by_header(&font, FilesFrom::PerMaster);
    let font = converted.as_ref().unwrap_or(&font);
    let mut losses = match images {
        Some(images) => export_report_with_images(font, ImageFiles { assets: &finished.store(images.assets), ..images }),
        None => export_loss_report(font),
    };
    losses.extend(finished.losses("ufo"));
    losses
}

/// [`export_loss_report`] with the image files the layers name counted as files of a UFO, so that
/// only those that cannot be read or decoded are losses. The files beside a source of another
/// kind are a loss all the same.
fn export_report_with_images(font: &Font, images: ImageFiles<'_>) -> Vec<Value> {
    let mut out = font.clone();
    let beside = (!out.files.is_empty() && !glyphcraft_model::is_ufo_family(out.source.format)).then(|| side_files(&out.files, out.source.format));
    if beside.is_some() {
        out.files = Default::default();
    }
    let folder = |_: &str| None;
    let to = crate::image_carry::IntoUfo { files: FilesFrom::PerMaster, only: None, folder: &folder, decode: true, in_ufo: images.in_ufo };
    let made = crate::image_carry::into_ufo(&mut out, &to, images.assets);
    if !made.is_empty() {
        if !glyphcraft_model::is_ufo_family(out.source.format) {
            out.source.format = SourceFormat::Ufo;
        }
        Arc::make_mut(&mut out.files).0.extend(made);
    }
    let mut losses = export_loss_report(&out);
    losses.extend(beside);
    losses
}

/// The losses of exporting `font`, as [`export_ufos`] has prepared it.
fn export_loss_report(font: &Font) -> Vec<Value> {
    let mut losses = losses(font, &[Family::Ufo]);
    losses.extend(ufo_layer_losses(font, false));
    if !font.files.is_empty() && !glyphcraft_model::is_ufo_family(font.source.format) {
        losses.push(side_files(&font.files, font.source.format));
    }
    losses.extend(ufo_info_losses(font, FilesFrom::PerMaster));
    losses.extend(ufo_strike_losses(font));
    losses
}

/// Writes each of `masters` as its own UFO 3 into the folder `destination`. With `images`, the
/// image files the master's layers name outside a UFO go into its `images/` folder
/// ([`crate::image_carry::into_ufo`]).
pub fn export_ufos(font: &Font, data: &GlyphData, masters: &[String], destination: &Path, images: Option<ImageFiles<'_>>) -> Result<Exported> {
    let mut font = crate::stated_placement::as_stated(font, data).unwrap_or_else(|| font.clone());
    font.source.ufo_version = Some(3);
    crate::links::drop_packed(&mut font, |_| true);
    keep_anchors(&mut font, SaveFormat::Ufo);
    keep_lists(&mut font, SaveFormat::Ufo);
    let finished = images.map(|images| crate::scan_view::finish(&mut font, images.assets, None, true, None)).transpose()?.unwrap_or_default();
    if let Some(converted) = ufo_images_as_png(&font, FilesFrom::PerMaster) {
        font = converted;
    }
    let with_finished = images.map(|images| finished.store(images.assets));
    let images = images.zip(with_finished.as_ref()).map(|(images, assets)| ImageFiles { assets, ..images });
    let mut losses = match images {
        Some(images) => export_report_with_images(&font, images),
        None => export_loss_report(&font),
    };
    losses.extend(finished.losses("ufo"));
    let paths = export_ufo_paths(&font, masters, destination)?;
    // Everything that can refuse one of them comes before the first is written.
    for path in &paths {
        check_ufo_target(path)?;
    }
    let strikes = ufo_strikes::files(&font).0;
    let mut ufos = Vec::with_capacity(paths.len());
    for (id, path) in masters.iter().zip(paths) {
        let mut one = font.clone();
        let carried = match images {
            Some(images) => {
                let folder = |_: &str| Some(path.clone());
                let to =
                    crate::image_carry::IntoUfo { files: FilesFrom::PerMaster, only: Some(id), folder: &folder, decode: true, in_ufo: images.in_ufo };
                crate::image_carry::into_ufo(&mut one, &to, images.assets)
            }
            None => Default::default(),
        };
        let mut ufo = work::or_cancelled(glyphcraft_io_ufo::ufo::write_one(&one, id).map_err(EngineError::from))?;
        ufo.extend(strikes.clone());
        for (key, bytes) in carried {
            if let Some(file) = key.rsplit('/').next() {
                ufo.insert(format!("images/{file}"), bytes.to_vec());
            }
        }
        ufos.push((path, id.clone(), ufo));
    }
    let mut places = Places::default();
    for (path, _, ufo) in &ufos {
        places.add(path, ufo)?;
    }
    let mut files = Vec::with_capacity(ufos.len());
    for (path, id, ufo) in ufos {
        let (written, ..) = work::or_cancelled(write_ufo(&path, &ufo))?;
        files.push((path, id, written));
    }
    Ok(Exported { files, losses })
}

/// Where [`export_ufos`] writes each of `masters`.
pub fn export_ufo_paths(font: &Font, masters: &[String], destination: &Path) -> Result<Vec<PathBuf>> {
    let mut taken = Vec::new();
    for id in masters {
        taken.push(glyphcraft_io_ufo::designspace::ufo_file_name(font, font.master(id)?, &taken));
    }
    Ok(taken.iter().map(|name| destination.join(name)).collect())
}

/// The UFO folders the file of `doc` consists of: the UFO it is, or those of its designspace, which
/// are also the ones the file on disk names. Of recovered work whose file could not be read, only those it states: a name
/// the writer would make may be that of another font's UFO.
pub(crate) fn own_ufos(doc: &crate::DocState) -> Vec<PathBuf> {
    let Some(path) = &doc.path else { return Vec::new() };
    match doc.file_format() {
        SourceFormat::Ufo => vec![path.clone()],
        SourceFormat::Designspace => {
            let mut ufos: Vec<PathBuf> = if doc.recovered && doc.stamp.is_none() {
                let dir = path.parent().unwrap_or(Path::new("."));
                let stated = doc.saved.masters.iter().filter_map(|m| glyphcraft_io_ufo::designspace::ufo_of(&doc.saved, m));
                stated.map(|name| dir.join(name)).collect()
            } else {
                designspace_ufos(path, &doc.saved, doc.written_ufos())
            };
            ufos.extend(named_ufos(path));
            ufos
        }
        _ => Vec::new(),
    }
}
