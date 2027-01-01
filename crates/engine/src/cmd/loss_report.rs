//! `file.lossReport`: what a save or a UFO export would leave out, answered without writing
//! (`roundtrip.lossReport`, M1.20). The window asks about its `fresh` entries before a person's
//! Save, Save As and UFO export.

pub use glyphcraft_engine_base::cmd::loss_report::*;

use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use serde_json::json;

use super::*;
#[cfg(not(target_arch = "wasm32"))]
use crate::params::Params;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "file.lossReport",
        "Loss Report",
        [],
        None,
        "{format?: \"glyphcraft\"|\"glyphs\"|\"glyphspackage\"|\"ufo\"|\"ufoz\"|\"designspace\", version?: 2|3|4, smartComponents?: \"components\"|\"outlines\", exportUfo?: bool, productionNames?: bool, decomposeSmartStuff?: bool} what saving the document in this format would leave out, without writing anything: what file.save and file.saveAs return as losses, the smart components drawn (or not drawable) as outlines included. The format defaults to the one Save writes. exportUfo: the report of file.exportUfo instead (decomposeSmartStuff and productionNames as there: the glyphs that would keep their names because their production names are empty, break the naming rules, are taken or are used by feature code are listed without an export). privateData lists what a UFO holds only in glyph lib keys that other UFO tools ignore (corner components, caps, brushes, segments, smart components kept as components). fresh lists the entries of both that the document's file, as last saved, does not already leave out; it is empty when a save loses nothing new. A font of several masters has no report for a UFO or UFOZ, which cannot hold it. glyphs names the glyphs of an entry, at most 256; glyphCount says how many there are when there are more → {format, version?, losses: [{family, entries, what, items?, files?, glyphs?, glyphCount?}], privateData: [same], fresh: [same], smartComponents: number}",
        has_doc,
        report
    )]
}

#[cfg(not(target_arch = "wasm32"))]
fn report(s: &mut Session, p: &Value) -> Result<Value> {
    use crate::io::{self, SaveFormat};
    let p = Params::new("file.lossReport", p)?;
    let export = p.bool_or("exportUfo", false)?;
    let data = s.glyph_data()?;
    let assets = s.assets();
    let doc = s.doc()?;
    let own = SaveFormat::of_source(doc.file_format());
    let format = match (export, p.opt_str("format")?) {
        (true, _) => SaveFormat::Ufo,
        (false, Some(f)) => SaveFormat::parse(f).ok_or_else(|| {
            p.bad(format!("`format` must be \"glyphcraft\", \"glyphcraftfolder\", \"glyphs\", \"glyphspackage\", \"ufo\", \"ufoz\" or \"designspace\", got \"{f}\""))
        })?,
        (false, None) => own.ok_or_else(|| p.bad("this document is view-only: give the `format` to save it in"))?,
    };
    if !export {
        format.check_font(&doc.font)?;
    }
    let version = p.opt_int("version", 2, 4)?.map(|v| v as u32);
    let mut font = glyphcraft_model::Font::clone(&doc.font);
    let (version, left_out, outlines) = if export {
        (Some(3), super::file::parked_export_loss(doc).into_iter().collect(), p.bool_or("decomposeSmartStuff", true)?)
    } else {
        let images = super::file::Images { to: None, assets: assets.as_ref() };
        let prepared = super::file::prepare(&p, doc, &mut font, format, version, &images, false)?;
        (prepared.version, prepared.losses, super::file::smart_outlines(&p)?)
    };
    let outlines = outlines && format.is_ufo();
    let smart = if format.is_ufo() { super::format_warnings::smart_components(&font) } else { 0 };
    let choice = super::file::smart_choice(&font, outlines)?;
    let written = choice.drawn.as_ref().unwrap_or(&font);
    let losses_of = |font: &glyphcraft_model::Font| if export { io::export_losses(font) } else { io::save_losses(font, format) };
    let mut losses = losses_of(written);
    losses.extend(left_out);
    losses.extend(choice.dropped);
    if export && p.bool_or("productionNames", false)? {
        losses.extend(super::import_naming::production_copy(written, &data).1);
    }
    let private = if format.is_ufo() { super::format_warnings::private_features(written) } else { Vec::new() };
    // What the document's file lost when it was read or written is no news on the next save.
    let in_file = doc.path.is_some() && if export { own.is_some_and(SaveFormat::is_ufo) } else { own == Some(format) };
    let mut before = if in_file { losses_of(&doc.saved) } else { Vec::new() };
    if in_file && let Some(parked) = doc.ext::<io::ParkedFiles>() {
        before.push(parked.loss());
    }
    if in_file && !export {
        before.extend(doc.finished_losses(if format.is_ufo() { "ufo" } else { "glyphs" }));
    }
    let mut news: Vec<Value> = fresh(&before, &losses, true).into_iter().map(|f| f.entry).collect();
    let in_ufo = doc.path.is_some() && own.is_some_and(SaveFormat::is_ufo);
    let private_before = if in_ufo { super::format_warnings::private_features(&doc.saved) } else { Vec::new() };
    news.extend(fresh(&private_before, &private, true).into_iter().map(|f| f.entry));
    // The person's own choice, and what it keeps as components is in the private data.
    losses.extend(choice.losses);
    // Asked about by itself (`file.questions`), since the save needs `dropNewer` for it.
    if !export && format.is_native() {
        losses.extend(super::file::newer_loss(doc)?.map(|(entry, ..)| entry));
    }
    Ok(json!({
        "format": format.name(), "version": version, "losses": losses, "privateData": private, "fresh": news, "smartComponents": smart,
    }))
}

#[cfg(target_arch = "wasm32")]
fn report(_: &mut Session, _: &Value) -> Result<Value> {
    Err(crate::EngineError::Unsupported("the loss report in the browser, which writes no files by path".into()))
}
