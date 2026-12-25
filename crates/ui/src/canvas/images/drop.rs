//! Image files dropped on the window (`image.dragAndDrop`, `fontView.image.dropOnCell`), placed as Glyph › Images › Add Image…
//! places them (`glyph.addImage`).
//!
//! | Where | One file | Several files |
//! |---|---|---|
//! | the canvas, while an Edit View tab shows ([`take`]) | the edited glyph's active layer, on the side being edited | the glyphs their names match, on the edited layer's master |
//! | the canvas, on an iColor or svg layer ([`layer_image`]) | that layer's image, for a file of the layer's kind (`layer.setIColorImage`, `layer.setSvgImage`) | as above |
//! | a Font View cell (`panels::font_view::grid`, [`cell_params`]) | that glyph's layer of Font View's master | the glyphs their names match, on Font View's master |
//!
//! On the web a dropped file has no path, only a name, and is not placed (its bytes would need the memory store).

use std::path::{Path, PathBuf};

use craft::ui::runtime::commands::CommandRef;
use glyphcraft_engine::assets::MAX_ADD_IMAGE_FILES;
use glyphcraft_engine::color::layers::{self as color_layers, ColorLayerKind};
use glyphcraft_engine::imagery::ImageFormat;
use glyphcraft_engine::model::LayerSide;
use serde_json::{Map, Value, json};

use crate::app::files::BITMAP_EXTENSIONS;
use crate::app::targets::between_masters;
use crate::app::{GlyphCraftApp, Msg};
use crate::canvas::tools;

/// Whether the file name says it is an image Add Image places.
pub fn is_image(name: &str) -> bool {
    ImageFormat::from_extension(name) != ImageFormat::Other
}

/// The absolute paths among `paths` that name images, at most [`MAX_ADD_IMAGE_FILES`].
fn image_paths<'a>(paths: impl Iterator<Item = &'a std::path::Path>) -> Vec<String> {
    paths
        .filter(|p| p.is_absolute() && p.file_name().and_then(|n| n.to_str()).is_some_and(is_image))
        .take(MAX_ADD_IMAGE_FILES)
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

const IMPORT_OUTLINES: &str = "file.importOutlines";
const ADD_IMAGE: &str = "glyph.addImage";

/// Whether the command `id` gets the layer that shows once its files are chosen ([`picked`]): it has no targets that say so.
pub fn takes_layer(id: &str) -> bool {
    [IMPORT_OUTLINES, ADD_IMAGE].contains(&id)
}

/// Takes the image files dropped on the canvas out of this frame's input and places them. Runs in `logic`, after the
/// font and extension files are taken; while Font View shows, the files are left for its cells.
pub fn take(app: &mut GlyphCraftApp, ctx: &egui::Context) {
    if app.font_view_shows() {
        return;
    }
    let canvas = app.view.canvas.rect;
    let paths: Vec<PathBuf> = ctx.input_mut(|i| {
        let over = i.pointer.hover_pos().is_none_or(|p| canvas.contains(p));
        if !over || !i.raw.dropped_files.iter().any(|f| f.path().file_name().and_then(|n| n.to_str()).is_some_and(is_image)) {
            return Vec::new();
        }
        let (ours, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut i.raw.dropped_files).into_iter().partition(|f| f.path().file_name().and_then(|n| n.to_str()).is_some_and(is_image));
        i.raw.dropped_files = rest;
        ours.iter().map(|f| f.path().to_path_buf()).collect()
    });
    place(app, &paths);
}

/// Places the image files `paths`, dropped on the canvas; says why not at a weight where no drawing is open.
pub fn place(app: &mut GlyphCraftApp, paths: &[PathBuf]) {
    if image_paths(paths.iter().map(PathBuf::as_path)).is_empty() {
        return;
    }
    if let Some(why) = between_masters(app, &CommandRef::new(ADD_IMAGE)) {
        app.status_failed = true;
        app.status = why;
        return;
    }
    if let Some((command, params)) = layer_image(app, paths) {
        app.sent.push(Msg::run(command, params));
    } else if let Some(params) = canvas_params(app, paths) {
        app.sent.push(Msg::run(ADD_IMAGE, params));
    }
}

/// The command that makes the one file of `paths` the image of the edited iColor or svg layer, which places it at the
/// layer's size; `None` on another layer, on the background, or for a file of another kind.
pub fn layer_image(app: &GlyphCraftApp, paths: &[PathBuf]) -> Option<(&'static str, Value)> {
    let files = image_paths(paths.iter().map(PathBuf::as_path));
    let [file] = files.as_slice() else { return None };
    let target = tools::target(&app.session, &app.view).filter(|t| t.side == LayerSide::Foreground)?;
    let layer = app.session.font().ok()?.glyph(&target.glyph)?.layers.iter().find(|l| l.id == target.layer)?;
    let extension = Path::new(file).extension()?.to_str()?.to_ascii_lowercase();
    let command = match color_layers::kind(layer)? {
        ColorLayerKind::IColor(_) if BITMAP_EXTENSIONS.contains(&extension.as_str()) => "layer.setIColorImage",
        ColorLayerKind::Svg if extension == "svg" => "layer.setSvgImage",
        _ => return None,
    };
    Some((command, json!({"glyph": target.glyph, "layer": target.layer, "path": file})))
}

/// The `glyph.addImage` parameters for `paths` dropped on the canvas; `None` without an image or an edited glyph.
pub fn canvas_params(app: &GlyphCraftApp, paths: &[PathBuf]) -> Option<Value> {
    let files = image_paths(paths.iter().map(PathBuf::as_path));
    let target = tools::target(&app.session, &app.view)?;
    let font = app.session.font().ok()?;
    let layer = tools::active_layer(font, &app.view)?;
    let mut m = Map::new();
    match files.as_slice() {
        [] => return None,
        [one] => {
            m.insert("files".into(), json!([one]));
            m.insert("glyphs".into(), json!([target.glyph]));
            m.insert("layer".into(), json!(target.layer));
            if target.side == LayerSide::Background {
                m.insert("side".into(), json!("background"));
            }
        }
        many => {
            m.insert("files".into(), json!(many));
            m.insert("layer".into(), json!(layer.master));
        }
    }
    Some(Value::Object(m))
}

/// The `glyph.addImage` parameters for `paths` dropped on the cell of `glyph`, Font View showing `master`; `None`
/// without an image.
pub fn cell_params(glyph: &str, master: &str, paths: &[PathBuf]) -> Option<Value> {
    let files = image_paths(paths.iter().map(PathBuf::as_path));
    match files.as_slice() {
        [] => None,
        [one] => Some(json!({"files": [one], "glyphs": [glyph], "layer": master})),
        many => Some(json!({"files": many, "layer": master})),
    }
}

/// The `file.importOutlines` parameters for the chosen `files`: one file goes into the glyph open in the canvas, whatever
/// the file is called, on the layer and the side being edited; several files, and one with no glyph open, go into the
/// glyphs their names match, on the current master.
fn outline_params(app: &GlyphCraftApp, files: &[Value]) -> Option<Value> {
    let font = app.session.font().ok()?;
    let open = app.targets_chosen() && !app.font_view_shows() && crate::places::frame::letter_open(app);
    let target = if open { tools::target(&app.session, &app.view) } else { None };
    let mut m = Map::new();
    m.insert("files".into(), json!(files));
    match (target, files) {
        (Some(target), [_]) => {
            m.insert("glyphs".into(), json!([target.glyph]));
            m.insert("layer".into(), json!(target.layer));
            if target.side == LayerSide::Background {
                m.insert("side".into(), json!("background"));
            }
        }
        _ => {
            m.insert("layer".into(), json!(crate::shell::masters::current_master(font, &app.view.layers)?.id));
        }
    }
    Some(Value::Object(m))
}

/// `command` as the file chooser answered it. File › Import › Outlines… gets the glyph and the layer ([`outline_params`]).
/// Glyph › Add Image… gets the glyphs and the layer, as files dropped on the window do: one file goes on the edited glyph,
/// or on every glyph selected in Font View; several files, and one with no glyph chosen, go on the glyphs their names
/// match. Any other command stays as it is, and so does one that names its glyphs or layer.
pub fn picked(app: &GlyphCraftApp, command: CommandRef) -> CommandRef {
    let given = command.params.as_object();
    if command.id == IMPORT_OUTLINES && given.is_some_and(|m| !m.contains_key("glyphs") && !m.contains_key("layer")) {
        let files = given.and_then(|m| m.get("files")).and_then(Value::as_array);
        let Some(Value::Object(targets)) = files.and_then(|files| outline_params(app, files)) else { return command };
        let mut params = given.cloned().unwrap_or_default();
        params.extend(targets);
        return CommandRef::with_params(command.id, Value::Object(params));
    }
    if command.id != ADD_IMAGE || given.is_none_or(|m| m.contains_key("glyphs") || m.contains_key("layer")) {
        return command;
    }
    let files = given.and_then(|m| m.get("files")).and_then(Value::as_array);
    let paths: Vec<PathBuf> = files.into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect();
    let params = if app.font_view_shows() {
        font_view_params(app, &app.view.font_view.selected, &paths)
    } else if app.targets_chosen() {
        canvas_params(app, &paths)
    } else {
        font_view_params(app, &[], &paths)
    };
    match params {
        Some(params) => CommandRef::with_params(command.id, params),
        None => command,
    }
}

/// The `glyph.addImage` parameters for `paths` chosen for the glyphs `selected` in Font View, or by their names for
/// none; `None` without an image.
fn font_view_params(app: &GlyphCraftApp, selected: &[String], paths: &[PathBuf]) -> Option<Value> {
    let files = image_paths(paths.iter().map(PathBuf::as_path));
    let font = app.session.font().ok()?;
    let master = &crate::shell::masters::current_master(font, &app.view.layers)?.id;
    let glyphs: Vec<&String> = selected.iter().filter(|name| font.glyph(name).is_some()).collect();
    match files.as_slice() {
        [] => None,
        [one] if !glyphs.is_empty() => Some(json!({"files": [one], "glyphs": glyphs, "layer": master})),
        many => Some(json!({"files": many, "layer": master})),
    }
}
