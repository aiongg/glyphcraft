//! Part of `cmd::file`: what more than one area uses of it.

#[cfg(not(target_arch = "wasm32"))]
use glyphcraft_model::SourceFormat;
use glyphcraft_model::{Font, Shape};

use super::*;
use crate::params::Params;

/// Gives the space of a new font the no-break space as well, unless another glyph has it. A text with one shows a box in a
/// font that lacks it.
pub fn both_spaces(font: &mut Font) -> Result<()> {
    let with = |code: u32| font.glyphs.iter().find(|g| g.unicodes.contains(&code)).map(|g| g.name.clone());
    if let (Some(space), None) = (with(0x20), with(0xA0)) {
        font.glyph_mut(&space)?.unicodes.push(0xA0);
    }
    Ok(())
}

/// What [`open`] said of the names it made one in `doc`, until the document is saved: for a command that opens a file, saves it and
/// gives an answer of its own.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub fn joined_names(doc: &crate::DocState) -> Vec<String> {
    let (_, names) = glyphcraft_io_glyphs::names_in(&doc.saved, &doc.saved);
    names.into_iter().map(|line| line.text).collect()
}

/// The UFO layer the AFDKO tools write corrected outlines to.
const PROCESSED_LAYER: &str = "com.adobe.type.processedglyphs"; // brand-ok: a layer name in UFO files

/// The UFO layer a `layer` or `writeLayer` parameter names: `processed` stands for
/// [`PROCESSED_LAYER`].
pub fn ufo_layer_name(name: &str) -> &str {
    if name == "processed" { PROCESSED_LAYER } else { name }
}

/// `font`, read from a UFO, with the outlines, anchors, advances and PostScript hints of its layer
/// `name` on the master layers of the glyphs that have it. The default layer's hints go with its
/// outline ([`glyphcraft_io_ufo::pskeys::copy_hints`]); `warnings` says for how many glyphs none
/// took their place.
pub fn with_layer(p: &Params, mut font: Font, name: &str, warnings: &mut Vec<String>) -> Result<Font> {
    if !matches!(
        font.source.format,
        glyphcraft_model::SourceFormat::Ufo | glyphcraft_model::SourceFormat::Ufoz | glyphcraft_model::SourceFormat::Designspace
    ) {
        return Err(p.bad("`layer` applies to a UFO, UFOZ or designspace"));
    }
    if name == "default" {
        return Ok(font);
    }
    let wanted = ufo_layer_name(name);
    let mut found = false;
    let mut unhinted = 0usize;
    for i in 0..font.glyphs.len() {
        let others: Vec<glyphcraft_model::Layer> = font
            .glyphs
            .as_arcs()
            .get(i)
            .map(|g| g.layers.iter().filter(|l| !l.is_master_layer() && l.info.name.as_deref() == Some(wanted)).cloned().collect())
            .unwrap_or_default();
        if others.is_empty() {
            continue;
        }
        let Some(mut glyph) = font.glyphs.get_mut_at(i) else { continue };
        let mut lost = false;
        for other in others {
            let Some(layer) = glyph.layers.iter_mut().find(|l| l.is_master_layer() && l.master == other.master) else { continue };
            lost |= glyphcraft_io_ufo::pskeys::copy_hints(layer, &other);
            layer.shapes = other.shapes;
            layer.anchors = other.anchors;
            layer.width = other.width;
            found = true;
        }
        unhinted += usize::from(lost);
    }
    if unhinted > 0 {
        warnings.push(format!(
            "the default layer's hints were left out of {unhinted} {glyphs}: they are for its outlines, and the layer `{wanted}` draws others and has no hints", glyphs = glyphcraft_model::noun(unhinted, "glyph", "glyphs")
        ));
    }
    if !found && name != "processed" {
        return Err(p.bad(format!("no glyph has a layer named `{wanted}`")));
    }
    Ok(font)
}

/// The files and UFOs the document wrote, or had as its own before a save, the newest first. A master taken out, saved
/// and brought back by undo gets its UFO back through them.
#[derive(Clone)]
pub struct KnownFiles(pub Vec<KnownFile>);

#[derive(Clone)]
pub struct KnownFile {
    /// As [`super::file_io::resolved`] gives it.
    pub path: std::path::PathBuf,
    /// What the document left there.
    pub stamp: Option<crate::io::Stamp>,
    /// The document's file it belonged to, as [`super::file_io::resolved`] gives it: a save under another name leaves it
    /// alone. `None` for one `file.exportUfo` wrote.
    pub of: Option<std::path::PathBuf>,
}

/// Hands what the documents `after` a command that failed know of the files it wrote to the documents `before` it, which
/// come back: the files stay, and the next save has to tell them from another program's.
pub fn keep_file_notes(after: &[crate::DocState], before: &mut [crate::DocState]) {
    for doc in before {
        let Some(failed) = after.iter().find(|d| d.id == doc.id) else { continue };
        if let Some(known) = failed.ext::<KnownFiles>() {
            doc.set_ext(known.clone());
        }
        doc.includes.keep_writes(&failed.includes, failed.path == doc.path);
        // Their names are relative to the document's folder.
        if failed.path == doc.path
            && let Some(ufos) = failed.ext::<crate::WrittenUfos>()
        {
            doc.set_ext(crate::WrittenUfos(ufos.0.clone()));
        }
    }
}
