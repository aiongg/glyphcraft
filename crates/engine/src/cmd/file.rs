//! File menu: new, open, save, close and the UFO export. The font exports are in
//! `compile_export.rs`.
//!
//! Files are read and written through [`crate::io`]. In the browser every path is in the memory
//! store (`files.put`, `files.get`): the host puts a file there before `file.open` and takes a
//! saved one back after `file.save`.

pub use glyphcraft_engine_automation::cmd::file::*;

use std::sync::Arc;

use glyphcraft_io_ufo::ufo::FilesFrom;
#[cfg(not(target_arch = "wasm32"))]
use glyphcraft_model::SourceFormat;
use glyphcraft_model::{Font, Shape};
use serde_json::{Value, json};

use super::*;
use crate::EngineError;
use crate::params::Params;
use glyphcraft_engine_base::work;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "file.new",
            "New",
            ["File"],
            Some("Cmd+N"),
            "{familyName?: string, glyphs?: \"basic\" | \"letters\" | \"none\" (default basic)} a new untitled font with one Regular master and the starting glyph set: .notdef, space, A–Z, a–z, 0–9 and the punctuation and signs of a keyboard with curly quotes and dashes; with glyphs letters without figures and punctuation; with none only .notdef and space, for an icon set → {title, glyphs}",
            always,
            new
        ),
        cmd!(
            "file.open",
            "Open…",
            ["File"],
            Some("Cmd+O"),
            "{path: string, face?: number, faces?: [number], keepGlyphNames?: bool, layer?: string, module?: id, params?: object} open a font as a new document. A format module reads the file when `module` names one, or when the path's extension is one an installed format module opens (params: the module's parameters); its document opens view-only, is not renamed or aligned, and its Import Font and Import Master parameters are not read; the reply then has module. Otherwise the file is recognized by content: a .glyphcraft file, a .glyphs file (format versions 2 to 4), a .glyphspackage folder, a UFO folder (versions 2 and 3), a .designspace file with the UFOs it names (one document, a master per source), or a compiled font (TrueType, OpenType with CFF, a collection member chosen by face, WOFF, WOFF2). A compiled font opens view-only: save it with Save As to a source format. A collection of several fonts needs face (collection.list gives the members); each member opens as its own document, titled with its family and style. faces (two or more member numbers) opens those members as the masters of one document instead: the first is the default master, a Weight axis and a Width axis are made wherever the members OS/2 classes differ, kerning follows each member, and the OpenType features are the first member. Members must have the same units per em and glyphs with compatible outlines, and no two the same classes, or nothing opens. A UFOZ is saved back as a UFOZ. GlyphData*.xml files beside the source and in an Info folder beside it add to the glyph data for this document, unless the font's Ignore custom GlyphData file parameter is on. Opening moves no component and changes no width: in a UFO, a designspace or a compiled font, a composite that is where automatic alignment puts it (within half a unit) follows its bases from then on, one that alignment would only raise or lower is aligned horizontally only, and one that it would move sideways or make wider gets its alignment turned off (unaligned counts the glyphs of the last two kinds; a UFO gets that written only where opening the file again would not work it out); with the user setting user.disableAutomaticAlignmentForImportedFiles on, the font's Disable Automatic Alignment option is switched on too, unless it was switched off in GlyphCraft and saved with the font. A compiled font has its glyphs renamed to the nice names the glyph data gives their names (`uni0041` becomes `A`), keeping their places and code points (renamed counts them); a glyph whose name feature code or other text uses keeps it, with a warning. A UFO or designspace keeps its names, unless keepGlyphNames is false. keepGlyphNames (default for a compiled font: the user setting user.keepGlyphNamesFromImportedFiles) or the font's Use Custom Naming option keeps the file's names. layer reads another glyph layer of a UFO, UFOZ or designspace in place of the default one, for each glyph that has it (its outlines, anchors, advance and hints; where it draws another outline than the default layer and has no hints, the default layer's are left out, with a warning): the name of a UFO layer, default, or processed for the layer of processed glyphs that PostScript tools write beside it, which may be missing. warnings lists what reading the file left out (the tables of a compiled font that are not read, the parts of a source that could not be read) and the glyph data files that could not be used. A Type 1 font (.pfa or .pfb) also reads the kerning of the AFM file beside it (the same name with .afm), else of the PFM file (.pfm), into its default master as glyph pairs when the read roots allow that file; the file's widths are ignored, a file that cannot be read or whose pairs name glyphs the font lacks is told in warnings, and metricsFrom is its name. A .glyphcraftproject file opens as a project, as project.open does, with its reply → {title, path, format, version?, glyphs, masters, viewOnly, face?, unaligned, renamed, metricsFrom?, warnings}",
            always,
            open
        ).files(const { &[FileParam::read("path")] }),
        cmd!(
            "file.save",
            "Save",
            ["File"],
            Some("Cmd+S"),
            "{path?: string, force?: bool|\"path\"|\"changed\", document?: number, smartComponents?: \"components\"|\"outlines\", strict?: bool, layer?: string, dropNewer?: bool, includedFiles?: \"write\"|\"leave\", replaceIncluded?: [string]} write the document to its file in the format it was opened or last saved in (or to `path`, choosing the format from its extension: that of a format file.saveAs writes, or none for .glyphcraft's; another one is refused, and a finished font is made by file.exportStatic). Without `path` it refuses when the document's file was moved or deleted, unless force is true or \"changed\". smartComponents and dropNewer as in file.saveAs; layer (UFO, UFOZ and designspace): writes the master layers' outlines, anchors, widths and hints into the UFO layer of that name and nothing else; the document keeps its other changes and stays unsaved while it has any (`unsaved` in the reply). a document read from a newer format version is view-only, so it needs a path. strict: true refuses, writing nothing, when the format cannot hold part of the document (file.lossReport lists it); in the window, a person's Save asks first when the report has something the file did not already leave out, unless strict is given. document: the session id of the document meant, which the app passes when it asks to overwrite; refused when another document is active, and left out of the command log. Refuses when the file changed on disk since it was read (for a designspace: the document or any of its UFOs), unless force is true or \"changed\". With another path than the document's own it is a file.saveAs there. A designspace save writes no UFO but the document's own: where the name a new master's UFO would get, or that of one that shared a UFO and came to differ, is taken, it gets a new one in the same folder, made from the file's name and the master's (Copy-Bold.ufo, Copy-Bold-2.ufo), whatever force says, and ufosMade names it. force: \"changed\" or true replaces the document's own file and UFOs when they changed on disk; includedFiles: \"write\" writes the changed texts of included feature files too, as font.features.writeIncluded does; when one of them or the font is refused, nothing is written. Without it they stay unsaved. The reply names those that are (includedFilesUnsaved), and warnings says why one could not be written. replaceIncluded names those to write although they changed on disk since they were read here. A path in another folder takes the feature files the font includes along, each to the place it has beside the font and with its changes, whatever includedFiles says; the old files stay as they are. includedFilesBrought names those that are there then, includedFilesLeft those that are not, with why: a file outside the font's folder, one that cannot be read or written, or one whose place a different file has, which replaceIncluded names to replace it. The font is saved all the same. force: \"path\" is as in file.saveAs. Single files (a UFOZ among them) are written atomically; a package or UFO folder rewrites only changed files; a designspace writes its UFOs, then the document → {path, format, version?, bytes, filesWritten, filesRemoved, losses, ufosMade?: [string] (the UFO folders of a designspace that are new, relative to it), includedFilesWritten?, includedFilesUnsaved?, includedFilesBrought?, includedFilesLeft?: [{include, why}], stillTyped?: [name] (text that is typed in the window and not in the font, so not in the file), warnings?}",
            has_doc,
            save
        ).files(const { &[FileParam::write("path")] }).writes_files(),
        cmd!(
            "file.saveAs",
            "Save As…",
            ["File"],
            Some("Cmd+Shift+S"),
            "{path: string, format?: \"glyphcraft\"|\"glyphcraftfolder\"|\"glyphs\"|\"glyphspackage\"|\"ufo\"|\"ufoz\"|\"designspace\", version?: 2|3|4, compress?: bool, dropNewer?: bool, masterDir?: string, instanceDir?: string, familyName?: string, normalize?: bool, force?: bool|\"path\"|\"changed\", smartComponents?: \"components\"|\"outlines\", strict?: bool, layer?: string, includedFiles?: \"write\"|\"leave\", replaceIncluded?: [string]} write the document to a new file and make that its file; format defaults to the path's extension, version to the one the document has (3 for a new document; .glyphs has 2 to 4, UFO 2 and 3); another version converts the document, which then has that version, and losses lists what the version cannot hold. A single UFO holds one master; a UFOZ is a UFO in a ZIP archive, under a folder named after the file; a designspace writes a UFO per master beside it. masterDir and instanceDir (designspace): the folder, beside the designspace, the master UFOs and the instance UFOs go into (a UFO Filename parameter names an instance file; the instance default is its own folder name instance_ufos is replaced); familyName: the family name the document and the master file names take, and the style-linked families that instances state for the old name go along; normalize: write the document from the model, with generated master file names, not patched into the text it was read from. compress: gzip a .glyphcraft file (default: as it was opened; a document that has no .glyphcraft file of its own is compressed when it is larger than the setting files.compressNativeAbove, in bytes). dropNewer: a document read from a .glyphcraft file of a newer format version is view-only; writing it as .glyphcraft again drops the keys this build does not know and is refused until this is true. No save of such a document writes over a file of a newer version. smartComponents (UFO, UFOZ and designspace): \"components\" (default) keeps smart, corner, cap, segment, brush and pinned data in the glyphs and their lib; \"outlines\" draws all of them into the paths, as file.exportUfo's decomposeSmartStuff does; the document keeps them. losses lists what the format cannot hold; strict: true refuses instead, writing nothing. In the window a person's Save As asks first (file.lossReport), unless strict is given. Image files follow: those layers name in a UFO's images folder go into `<name> images/` beside a .glyphs, package or .glyphcraft file, and from a document or font that is not a UFO's, those layers name go into a UFO's images folder as PNG files; a file with other content is never replaced. A save over the document's own file refuses, as file.save does, when that file changed on disk. Under another name no file of the font it is a copy of changes: a designspace shares no UFO with it, and a UFO whose place is taken gets a new name in the same folder, made from the new file's name and the master's (Copy-Bold.ufo, Copy-Bold-2.ufo), whatever force says. A UFO of that font is refused as path. A designspace save refuses, naming the path and writing nothing, when the .designspace is one the document neither read nor wrote, or that changed since; force: \"path\" and true replace it, with the UFOs that it names and no other designspace beside them does; over the document's own file force is as in file.save. The other formats replace what is at path. includedFiles and replaceIncluded are as in file.save: a copy in the same folder includes the same feature files as the font it is made from, so includedFiles: \"write\" changes them for both. → {path, format, version?, bytes, filesWritten, filesRemoved, losses, ufosMade?: [string] (the UFO folders of a designspace that are new, relative to it), includedFilesWritten?, includedFilesUnsaved?, includedFilesBrought?, includedFilesLeft?: [{include, why}], stillTyped?: [name] (text that is typed in the window and not in the font, so not in the file), warnings?: [string]}",
            has_doc,
            save_as
        ).files(const { &[FileParam::write("path")] }).writes_files(),
        cmd!(
            "file.exportUfo",
            "Export UFO",
            [],
            None,
            "{destination: string, masters?: [string], productionNames?: bool, decomposeSmartStuff?: bool, strict?: bool, force?: bool} write each chosen master (default: all) as its own UFO 3 into the destination folder, named Family-Style.ufo. The document keeps its file and format. productionNames: write each glyph under its production name (its own, else the glyph data's), components, kerning, groups and the glyph order following; the document keeps its names; a glyph whose production name is taken or breaks the naming rules, or whose name feature code or other text uses, keeps its name and is listed in losses. decomposeSmartStuff (default true): draw corner, cap and segment components and brushes into the paths, smart components as outlines interpolated from the smart glyph's pole layers, and pinned components as paths; false keeps them all as data in the glyphs and their lib. losses counts each kind drawn and names what could not be. When the document or its font is not a UFO's, the image files layers name are written into each UFO's images folder as PNG files, never over another image. Refused, writing nothing, when an exported UFO would replace one of the document's own, or a file or UFO that this document did not export or that changed since; force: true replaces the latter. strict: true refuses, writing nothing, when a UFO cannot hold part of the font; in the window a person's export asks first (file.lossReport), unless strict is given → {files: [{path, master, filesWritten}], losses}",
            has_doc,
            export_ufo
        ).files(const { &[FileParam::write("destination")] }).writes_files(),
        cmd!(
            "file.openRecovered",
            "Open Recovered Document",
            [],
            None,
            "{path: string, original?: string, title?: string, format?: \"glyphcraft\"|\"glyphcraftfolder\"|\"glyphs\"|\"glyphspackage\"|\"ufo\"|\"ufoz\"|\"designspace\"|\"binary\", module?: id, params?: object, moduleSha256?: string} open the copy of unsaved work at path as a document with unsaved changes. original is the file it was opened from or last saved to: Save goes there, and is refused until it is forced, since the file may hold something else by now; what another program changes in it after that is told from the file as it is now. When original is open already, the copy opens without a file. format: the format original has, which Save writes whatever the copy's font was first read from (binary: view-only); without it the format comes from the file when that is a .glyphcraft file or of the font's own format, else from the extension of original. module, params and moduleSha256: the format module original was opened through, its parameters and the SHA-256 of its file; original is read through it again, now and by file.reviewExternalChanges, and the document is view-only as it was. A warning says when original cannot be read, as when the module is gone or turned off or refuses the parameters (the work opens all the same, and the file is compared with nothing), and when the module is not the same file any more. A copy of work on a file of a newer format version, or left by a newer version of the app, is view-only, as in file.open. The copy itself stays until the app removes it → {title, path, glyphs, document, warnings}",
            always,
            open_recovered
        ).files(const { &[FileParam::read("path"), FileParam::write("original")] }),
        cmd!(
            "file.close",
            "Close",
            ["File"],
            Some("Cmd+W"),
            "{discard?: bool | [document id]} close the active document; a document with unsaved changes needs discard: true, or a discard list that names its id (the documents app.closePlan asked about and the person gave up), unless the user setting user.useVersions is on and the document has a file: closing then saves it first (file.save, which keeps the file's earlier content as a version) and a failed save keeps the document open. Text that is only typed in the window counts as unsaved for a request and is never saved by closing: discard closes without it → {closed: title, discardedTyped?: [name]}",
            has_doc,
            close
        ),
    ]
}

fn new(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.new", p)?;
    let family = p.opt_str("familyName")?.unwrap_or("Untitled");
    if family.trim().is_empty() {
        return Err(p.bad("`familyName` must not be empty"));
    }
    let mut font = Font::new(family);
    match p.opt_str("glyphs")? {
        None | Some("basic") => basic_signs(s, &mut font)?,
        Some("letters") => {}
        Some("none") => {
            let letters: Vec<String> =
                font.glyphs.iter().map(|glyph| glyph.name.clone()).filter(|name| name != ".notdef" && name != "space").collect();
            for name in letters {
                font.remove_glyph(&name)?;
            }
        }
        Some(_) => return Err(p.bad("`glyphs` is basic, letters or none")),
    }
    both_spaces(&mut font)?;
    glyphcraft_engine_masters::cmd::font_fields::created_now(s, &mut font);
    s.add_document(font, None)?;
    let doc = s.doc()?;
    Ok(json!({ "title": doc.title, "glyphs": doc.font.glyphs.len() }))
}

/// The figures, punctuation and signs a new font starts with.
const BASIC_SIGNS: &str = "0123456789!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~‘’“”–—…•";

/// Adds an empty glyph for each of [`BASIC_SIGNS`] to a font that is just being made.
fn basic_signs(s: &Session, font: &mut Font) -> Result<()> {
    let data = s.glyph_data_without_document()?;
    let mut glyphs = Vec::new();
    for c in BASIC_SIGNS.chars() {
        let code = u32::from(c);
        let Some(record) = data.by_code_point(code) else { continue };
        let mut glyph = glyphcraft_model::Glyph::new(record.name.as_str());
        glyph.unicodes.push(code);
        glyph.layers = glyphcraft_engine_base::cmd::widths::new_glyph_layers(font, Some(&data), &glyph.name, &glyph.unicodes);
        glyphs.push(glyph);
    }
    glyphcraft_model::insert_by_sort_key(font, &data, glyphs)?;
    Ok(())
}

/// The setting: the size in bytes over which a new native file is written compressed; 0 is off.
const COMPRESS_ABOVE: &str = "files.compressNativeAbove";

/// The loss entry of a native save of `doc`, read from a newer file, for the keys only that version knows, with their
/// number, and whether the person accepted it for this document; `None` for a document from another file.
pub(super) fn newer_loss(doc: &crate::DocState) -> Result<Option<(Value, usize, crate::NewerFile)>> {
    let Some(newer) = doc.ext::<crate::NewerFile>().copied() else { return Ok(None) };
    let (_, dropped) = glyphcraft_format::without_unknown_keys(&doc.font)?;
    Ok((dropped > 0).then(|| (newer_entry(dropped), dropped, newer)))
}

fn newer_entry(dropped: usize) -> Value {
    json!({ "family": "native", "entries": dropped, "what": "keys only a newer format version knows" })
}

/// The font a native save of a document from a newer file writes: without the keys only that
/// version knows, which may not mean in this one what they meant there, and the loss entry for
/// them. Refused until `dropNewer` says so, once per document.
fn without_newer(p: &Params, newer: crate::NewerFile, font: &Font) -> Result<(Font, Option<Value>)> {
    let (bare, dropped) = glyphcraft_format::without_unknown_keys(font)?;
    if dropped > 0 && !newer.drop_accepted && !p.bool_or("dropNewer", false)? {
        return Err(p.bad(format!(
            "{}. Saving writes version {} and drops {dropped} {keys}",
            crate::io::newer_than_this(newer.version),
            glyphcraft_format::VERSION,
            keys = glyphcraft_model::noun(
                dropped,
                "key this build does not know; pass dropNewer: true to save without it",
                "keys this build does not know; pass dropNewer: true to save without them"
            )
        )));
    }
    let loss = (dropped > 0).then(|| newer_entry(dropped));
    Ok((bare, loss))
}

/// Whether writing `path` would overwrite, in the document's own file, something it has not read:
/// the file changed since it was read or written here, or the document was recovered from a copy. For a request that may
/// not know what became of the files it is always so.
pub(super) fn changed_since_read(doc: &crate::DocState, path: &std::path::Path) -> bool {
    if doc.path.as_deref() != Some(path) {
        return false;
    }
    if !doc.tells_of_files() {
        return true;
    }
    let now = doc.stamp_now();
    now.is_some() && (doc.recovered || now != doc.stamp)
}

/// `force` of `file.save` and `file.saveAs`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Force {
    /// Replace only what the document read or wrote.
    No,
    /// `"path"`: the file at the save's path too, and the UFOs the designspace there names.
    Path,
    /// `"changed"`: as `"path"`, and the document's own file and UFOs although another program changed them.
    Changed,
    /// `true`: everything the save writes, whatever is there.
    All,
}

impl Force {
    fn of(p: &Params) -> Result<Self> {
        match p.get("force") {
            None | Some(Value::Null | Value::Bool(false)) => Ok(Force::No),
            Some(Value::Bool(true)) => Ok(Force::All),
            Some(Value::String(what)) if what == "path" => Ok(Force::Path),
            Some(Value::String(what)) if what == "changed" => Ok(Force::Changed),
            Some(_) => Err(p.bad("`force` must be true, false, \"path\" or \"changed\"")),
        }
    }
}

/// The file of `doc` and its UFOs while they are as it read or wrote them last: what a save may
/// replace without asking. None for recovered work or once another program changed them; of a designspace that is
/// gone, the UFOs nothing was written to since. None for a request that may not know which of these it is.
fn unchanged_own_files(doc: &crate::DocState) -> Vec<std::path::PathBuf> {
    let now = doc.stamp_now();
    if !doc.tells_of_files() || doc.recovered || (now.is_some() && now != doc.stamp) {
        return Vec::new();
    }
    let mut own = crate::io::own_ufos(doc);
    if now.is_none()
        && let Some(read) = &doc.stamp
    {
        own.retain(|ufo| crate::io::stamp(ufo).is_none_or(|ufo| !ufo.newer_than(read)));
    }
    own.extend(doc.path.clone());
    own
}

/// Most files a document remembers.
const MAX_KNOWN: usize = 4_096;

/// Remembers `paths` as they are now: files of the font at `of`, or without it of an export.
fn remember_files(doc: &mut crate::DocState, paths: &[std::path::PathBuf], of: Option<&std::path::Path>) {
    let of = of.map(super::file_io::resolved);
    let mut seen = std::collections::BTreeSet::new();
    let mut files: Vec<KnownFile> = paths
        .iter()
        .map(|path| super::file_io::resolved(path))
        .filter(|path| seen.insert(path.clone()))
        .map(|path| KnownFile { stamp: crate::io::stamp(&path), path, of: of.clone() })
        .collect();
    let before = doc.ext::<KnownFiles>().map(|known| known.0.clone()).unwrap_or_default();
    files.extend(before.into_iter().filter(|known| !seen.contains(&known.path)));
    files.truncate(MAX_KNOWN);
    doc.set_ext(KnownFiles(files));
}

/// Most fonts a document remembers it was copied from.
const MAX_COPIED_FROM: usize = 64;

/// The files of the fonts the document was saved from under another name, the last first. No later save writes a UFO there
/// ([`crate::io::new_ufos`]).
#[derive(Clone, Default)]
struct CopiedFrom(Vec<CopiedFont>);

#[derive(Clone)]
struct CopiedFont {
    path: std::path::PathBuf,
    /// Its UFOs, with those it left behind when a master was taken out.
    files: Vec<std::path::PathBuf>,
}

impl CopiedFrom {
    /// Those of `doc`, with the font it has been until now when it is saved to `path` under another name. When `path` is
    /// one of them, that one is the document's own again.
    fn on_save(doc: &crate::DocState, path: &std::path::Path) -> Self {
        let mut fonts = doc.ext::<CopiedFrom>().cloned().unwrap_or_default().0;
        let another = |own: &&std::path::PathBuf| own.as_path() != path;
        if let Some(own) = doc.path.as_ref().filter(another) {
            let mut files = crate::io::own_ufos(doc);
            if !files.is_empty() {
                let of = super::file_io::resolved(own);
                let known = doc.ext::<KnownFiles>().map_or(&[][..], |known| known.0.as_slice());
                files.extend(known.iter().filter(|k| k.of.as_ref() == Some(&of)).map(|k| k.path.clone()));
                fonts.retain(|font| !crate::io::one_file(&font.path, own));
                fonts.insert(0, CopiedFont { path: own.clone(), files });
            }
        }
        fonts.retain(|font| !crate::io::one_file(&font.path, path));
        fonts.truncate(MAX_COPIED_FROM);
        CopiedFrom(fonts)
    }

    fn files(&self) -> Vec<std::path::PathBuf> {
        self.0.iter().flat_map(|font| font.files.iter().cloned()).collect()
    }
}

/// The remembered files nothing changed since: those an export wrote, and with `of` those of the font there.
fn unchanged_known_files(doc: &crate::DocState, of: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let known = doc.ext::<KnownFiles>().map_or(&[][..], |known| known.0.as_slice());
    let of = of.map(super::file_io::resolved);
    known.iter().filter(|k| (k.of.is_none() || k.of == of) && k.stamp == crate::io::stamp(&k.path)).map(|k| k.path.clone()).collect()
}

/// Those of `targets` a write may leave to the document when it fails halfway: where nothing is, and those in `own`.
fn not_of_others(targets: &[std::path::PathBuf], own: &[std::path::PathBuf]) -> Vec<std::path::PathBuf> {
    let others = crate::io::unread(targets, own);
    targets.iter().filter(|t| !others.contains(t)).cloned().collect()
}

/// Writes the tabs into the font's user data, or takes them out.
fn carry_tabs(font: &mut Font, tabs: Option<&str>) {
    let held = font.info.user_data.get(crate::TABS_KEY).and_then(|v| v.as_str());
    if held == tabs {
        return;
    }
    let user = &mut Arc::make_mut(&mut font.info).user_data.0;
    match tabs {
        Some(tabs) => drop(user.insert(crate::TABS_KEY, glyphcraft_model::plist::Value::String(tabs.into()))),
        None => user.entries.retain(|(key, _)| key.as_str() != crate::TABS_KEY),
    }
}

/// Writes the active document to `path` and makes that its file. `compress` says how a native file is stored, which the
/// document keeps. A document whose file could not be written stays as it was.
fn write_document(
    s: &mut Session,
    p: &Params,
    path: std::path::PathBuf,
    format: crate::io::SaveFormat,
    version: Option<u32>,
    compress: Option<bool>,
) -> Result<Value> {
    use crate::io;
    let outlines = smart_outlines(p)?;
    if outlines && !format.is_ufo() {
        return Err(p.bad("`smartComponents` applies to UFO, UFOZ and designspace files"));
    }
    format.check_font(&s.doc()?.font)?;
    let assets = s.assets();
    let data = s.glyph_data()?;
    let compress_above = s.settings().get(COMPRESS_ABOVE).ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    let doc = s.doc()?;
    // A save under another name leaves every file of the font it is a copy of as it is.
    let elsewhere = doc.path.as_deref() != Some(path.as_path());
    let copied_from = CopiedFrom::on_save(doc, &path);
    // Where writing is not allowed the save says that alone.
    if elsewhere && copied_from.files().iter().any(|ufo| io::one_file(ufo, &path)) && super::file_io::check_write(&path).is_ok() {
        return Err(p.bad(format!("{} is a part of the font this is a copy of: give another name", path.display())));
    }
    let newer = doc.ext::<crate::NewerFile>().copied();
    // Whatever name it is reached by, a file of a newer version is not written over.
    if newer.is_some()
        && let Some(version) = crate::file_access::unguarded(|| io::newer_version_at(&path))
    {
        return Err(p.bad(format!("{}: {}; save to another file", path.display(), io::newer_than_this(version))));
    }
    // Another program may have changed the file since it was read or last written here.
    let force = Force::of(p)?;
    let changed = changed_since_read(doc, &path);
    if matches!(force, Force::No | Force::Path) && changed {
        let why = if doc.recovered { " or holds something else than this recovered document" } else { "" };
        let what = if doc.tells_of_files() {
            format!("{} changed on disk since it was opened{why}", path.display())
        } else {
            format!("{} may have changed on disk: some of this font's files lie where this session is told nothing", path.display())
        };
        return Err(p.bad(format!("{what}; save elsewhere, or pass force: true to overwrite")));
    }
    let mut layer_report = None;
    let mut layered = None;
    let mut font = match p.opt_str("layer")? {
        Some(name) => {
            let (font, report) = with_written_layer(p, doc, name, format)?;
            layer_report = Some(report);
            layered = Some(with_layer_of(&doc.font, &font, name));
            font
        }
        None => Font::clone(&doc.font),
    };
    if let Some(compress) = compress {
        for font in std::iter::once(&mut font).chain(layered.as_mut()) {
            font.source.compressed = compress;
        }
    }
    if format == io::SaveFormat::Folder {
        for font in std::iter::once(&mut font).chain(layered.as_mut()) {
            font.source.compressed = false;
        }
    }
    if let Some(tabs) = doc.ext::<crate::TabsForFile>() {
        for font in std::iter::once(&mut font).chain(layered.as_mut()) {
            carry_tabs(font, tabs.0.as_deref());
        }
    }
    let mut warnings = super::designspace_layout::apply(p, &mut font, format)?;
    let (images_were, images_are) = (doc.image_base(), format.image_base(&path));
    // A UFO names its images by file name inside its own images folder, where `prepare` puts them.
    if !format.is_ufo() {
        crate::assets::rebase_image_paths(&mut font, images_were.as_deref(), &images_are);
    }
    let images = Images { to: Some(&images_are), assets: assets.as_ref() };
    let Prepared { version, losses: left_out, parked, mut writes, finished, mut pictures } =
        prepare(p, doc, &mut font, format, version, &images, true)?;
    // A picture that lay there before is another font's, unless this document put it there for the same file.
    if !format.is_ufo() {
        let earlier = doc.ext::<FinishedPictures>().filter(|_| !elsewhere);
        let own = |file: &std::path::PathBuf| {
            writes.iter().any(|(new, _)| new == file) || earlier.is_some_and(|earlier| earlier.0.iter().any(|(own, _)| own == file))
        };
        pictures.retain(|(file, _)| own(file));
    }
    let mut left_out = left_out;
    // The document goes on with everything it holds, as this format reads it, and is unsaved while
    // that is more than the file got.
    let mut unfinished = None;
    if let Some(own) = &mut layered {
        super::designspace_layout::apply(p, own, format)?;
        let before = own.clone();
        // No picture of it is written.
        let prepared = prepare(p, doc, own, format, version, &images, false)?;
        unfinished = Some((prepared.finished, before));
        // Both can hold the same images.
        for (file, bytes) in prepared.writes {
            match writes.iter().find(|(listed, _)| *listed == file) {
                None => writes.push((file, bytes)),
                Some((_, listed)) if *listed == bytes => {}
                Some(_) => return Err(p.bad(format!("two images would be saved as {}: give one of them another name", file.display()))),
            }
        }
    }
    // What stays outside the UFO's images folder keeps naming the same file.
    if format.is_ufo() {
        for font in std::iter::once(&mut font).chain(layered.as_mut()) {
            crate::assets::rebase_disk_images(font, images_were.as_deref(), &images_are);
        }
    }
    // So it does with its masks and adjustments, where the file got finished pictures.
    let rebased = |font: &Arc<Font>| crate::assets::rebased(Arc::clone(font), images_were.as_deref(), Some(&images_are), format.is_ufo());
    if let (Some(own), Some((finished, before))) = (&mut layered, unfinished) {
        if !finished.is_empty() {
            let before = Arc::new(before);
            *own = finished.undone(own, &before, &rebased(&before));
        }
    } else if !finished.is_empty() {
        layered = Some(finished.undone(&font, &doc.font, &rebased(&doc.font)));
    }
    let mut new_ufos = (format == io::SaveFormat::Designspace).then(|| {
        if elsewhere {
            io::new_ufos::NewUfos::of_copy(&path, &copied_from.files())
        } else {
            io::new_ufos::NewUfos::of_save(&path, &copied_from.files(), &unchanged_known_files(doc, Some(&path)), &io::own_ufos(doc))
        }
    });
    if let Some(names) = &mut new_ufos {
        names.rename_written(&mut font)?;
    }
    if format.is_native() {
        if let Some(newer) = newer {
            let (bare, loss) = without_newer(p, newer, &font)?;
            font = bare;
            left_out.extend(loss);
        }
        // A file keeps the state it had: only a document that has none of its own is measured.
        // `compress` decides over the setting.
        let has_file = doc.path.is_some() && doc.file_format() == glyphcraft_model::SourceFormat::Native;
        if format == io::SaveFormat::Native && compress_above > 0.0 && !has_file && !font.source.compressed && compress.is_none() {
            font.source.compressed = glyphcraft_format::larger_than(&font, compress_above as u64)?;
        }
    }
    let smart = smart_choice(&font, outlines)?;
    let written = smart.drawn.as_ref().unwrap_or(&font);
    if p.bool_or("strict", false)? {
        let mut losses = io::save_losses(written, format);
        losses.extend(left_out.iter().cloned());
        losses.extend(smart.dropped.iter().cloned());
        refuse_losses(p, format.name(), &losses)?;
    }
    // Making the texts is about a third of the work.
    let glyphs = written.glyphs.len();
    work::plan(glyphs);
    let mut save = work::or_cancelled(io::prepare_save(written, &data, &path, format))?;
    work::advance(glyphs, "Saving");
    save.take_images(&path, &mut writes);
    let kept = unchanged_own_files(doc);
    let mut own = unchanged_known_files(doc, Some(&path));
    if !elsewhere {
        own.extend(kept.iter().cloned());
        // The UFOs of a file that was never read here are those it names, no others.
        if force == Force::Changed && doc.stamp.is_some() {
            own.extend(io::own_ufos(doc));
        }
    }
    let replace = match force {
        Force::No => io::Replace::Own(&own),
        Force::Path | Force::Changed => io::Replace::Named(&own),
        Force::All => io::Replace::All,
    };
    save.check(&path, &replace)?;
    if let Some(names) = &mut new_ufos {
        names.check(&save.ufos())?;
        if let Some(own) = &mut layered {
            names.rename(own)?;
        }
    }
    let targets = save.targets(&path);
    let begun = not_of_others(&targets, &own);
    let version_note = keep_version(s, &path, written);
    // The images first: a document written without them would name files that are not there. All of it or nothing: the
    // font info of a package says how its glyph files are read, so a part of a save beside older files is another font.
    let mut carried = io::Created::default();
    let mut ufos = save.ufos();
    let folder = path.parent().unwrap_or(std::path::Path::new("."));
    let made: Vec<String> = ufos.iter().filter(|ufo| !io::occupied(&folder.join(ufo))).cloned().collect();
    let one_file = writes.is_empty() && save.is_one_file();
    let mut without_copy = None;
    let outcome = super::file_io::save_together(one_file, || {
        crate::image_carry::write(&writes, &mut carried)?;
        save.write_keeping(&path, &mut || {
            let to = elsewhere.then(|| crate::recovery::SaveTo {
                path: path.clone(),
                format: format.source(),
                font: Arc::new(layered.as_ref().unwrap_or(&font).clone()),
            });
            without_copy = s.recovery_before_save(to);
        })
    });
    let mut saved = match outcome {
        Ok(saved) => saved,
        Err(failed) => {
            carried.remove();
            s.recovery_save_failed();
            // Where not everything could be put back, some of the UFOs may be this save's: the next one asks before it
            // writes over them, as over the document's other files.
            let held = glyphcraft_format::output::diverted(&path);
            let stays = !failed.undone || held;
            let doc = s.doc_mut()?;
            if stays && doc.path.as_ref() == Some(&path) && !ufos.is_empty() {
                // One it did not get to is not the document's when another program makes it.
                let dir = path.parent().unwrap_or(std::path::Path::new("."));
                ufos.retain(|name| {
                    let ufo = dir.join(name);
                    begun.contains(&ufo) && io::occupied(&ufo)
                });
                ufos.extend_from_slice(doc.written_ufos());
                doc.set_ext(crate::WrittenUfos(ufos));
            }
            // What was put back is as the document knows it. Anything else there by now is another program's.
            if one_file || held {
                remember_files(doc, &begun, Some(&path));
            }
            return Err(failed.error);
        }
    };
    if let Some(why) = without_copy {
        warnings.push(format!("no safety copy could be made before the save: {why}"));
    }
    saved.losses.extend(left_out);
    saved.losses.extend(smart.dropped);
    saved.losses.extend(smart.losses);
    let font = Arc::new(font);
    let written = smart.drawn.map_or_else(|| Arc::clone(&font), Arc::new);
    let doc = s.doc_mut()?;
    super::external_changes::note_written(doc, written, format, saved.left, changed);
    let (id, old_path) = (doc.id, doc.path.replace(path.clone()));
    doc.title = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| doc.title.clone());
    let after = layered.filter(|own| !own.same_as(&font)).map_or_else(|| font.clone(), Arc::new);
    let before = std::mem::replace(&mut doc.font, Arc::clone(&after));
    doc.ids.go_on_past(&font, &before);
    let earlier = doc.remove_ext::<crate::scan_view::Whole>().filter(|_| layer_report.is_some());
    if let Some(whole) = crate::scan_view::Whole::after_save(earlier.as_deref(), &finished, &font, &after) {
        doc.set_ext(whole);
    }
    doc.set_saved(font);
    let unsaved = doc.modified();
    // The finished pictures of the save before have no use once the same file names others.
    let earlier = doc.remove_ext::<FinishedPictures>().filter(|_| !elsewhere);
    let unused: Vec<(std::path::PathBuf, String)> =
        earlier.iter().flat_map(|earlier| &earlier.0).filter(|(file, _)| pictures.iter().all(|(now, _)| now != file)).cloned().collect();
    if !pictures.is_empty() {
        doc.set_ext(FinishedPictures(pictures));
    }
    doc.set_ext(crate::WrittenUfos(ufos));
    doc.set_ext(copied_from);
    doc.set_file_format(format.source());
    if let Some(old) = old_path.as_deref().filter(|_| !kept.is_empty()) {
        remember_files(doc, &kept, Some(old));
    }
    remember_files(doc, &targets, Some(&path));
    if let Some(newer) = newer {
        doc.set_ext(crate::NewerFile { drop_accepted: newer.drop_accepted || format.is_native(), ..newer });
    }
    if let Some(parked) = parked {
        doc.set_ext(parked);
    }
    doc.recovered = false;
    doc.remove_ext::<crate::CollectionFace>();
    doc.remove_ext::<crate::OpenedThrough>();
    super::file_questions::report_saved(doc);
    s.note_file(id, before, after);
    // Undo steps carry their own folder (`HistoryEntry::path`). The starting font of a running
    // batch or interaction becomes an undo step under the new folder, so it is rewritten here.
    // The new names a copy's UFOs got go into the steps too, which else would name those of the original.
    let mut copy_names = new_ufos.filter(|_| elsewhere);
    let mut rename = |font: &mut Arc<Font>| {
        let Some(names) = &mut copy_names else { return };
        let mut renamed = Font::clone(font);
        // Without a free name the step keeps the old one, and the save that writes it looks for one again.
        if names.rename(&mut renamed).unwrap_or(false) {
            *font = Arc::new(renamed);
        }
    };
    if let Ok(doc) = s.doc_mut() {
        doc.history.undo.iter_mut().chain(doc.history.redo.iter_mut()).for_each(|step| rename(&mut step.font));
    }
    let mut rebase = |font: &mut Arc<Font>| {
        *font = crate::assets::rebased(Arc::clone(font), images_were.as_deref(), Some(&images_are), format.is_ufo());
        rename(font);
    };
    if let Some(batch) = s.batch.as_mut() {
        batch.before.iter_mut().filter(|b| b.doc == id).for_each(|b| rebase(&mut b.font));
    }
    if let Some(it) = s.interaction.as_mut().filter(|it| it.doc == id) {
        rebase(&mut it.before);
    }
    remember(s, &path);
    remove_pictures(s, &path, unused, format.is_ufo());
    let mut reply = json!({
        "path": path.to_string_lossy(), "format": format.name(), "version": version, "bytes": saved.bytes,
        "filesWritten": saved.files_written, "filesRemoved": saved.files_removed, "losses": saved.losses,
    });
    if let Some(map) = reply.as_object_mut().filter(|_| !made.is_empty()) {
        map.insert("ufosMade".into(), json!(made));
    }
    if let (Some(report), Some(map)) = (layer_report, reply.as_object_mut()) {
        map.insert("layer".into(), report);
        map.insert("unsaved".into(), unsaved.into());
    }
    if let (Some(note), Some(map)) = (version_note, reply.as_object_mut()) {
        map.insert("versionNotKept".into(), note.into());
    }
    Ok(super::style_links::with_warnings(reply, warnings))
}

/// The browser keeps no versions of files.
#[cfg(target_arch = "wasm32")]
fn keep_version(_: &Session, _: &std::path::Path, _: &Font) -> Option<String> {
    None
}

/// With `user.useVersions` on, keeps what the file at `path` holds before a save replaces it, unless the save writes
/// the same font. A failure does not stop the save: it comes back as the reason the version was not kept.
#[cfg(not(target_arch = "wasm32"))]
fn keep_version(s: &Session, path: &std::path::Path, next: &Font) -> Option<String> {
    let dir = s.versions_folder()?;
    if std::fs::symlink_metadata(path).is_err() {
        return None;
    }
    let own = s.active().filter(|doc| doc.path.as_deref() == Some(path));
    let through = own.and_then(|doc| doc.ext::<crate::OpenedThrough>());
    let (previous, _) = super::external_changes::read_original(s, path, through).ok()?;
    let data = crate::project::glyph_data_for(&s.user_glyph_data, &previous, path, &mut Vec::new()).ok()?;
    // The document's metrics and axes may have other numbers than those of a font just read.
    let (previous_read, next_read) = (crate::stated_placement::comparable(&previous, &data), crate::stated_placement::comparable(next, &data));
    if previous_read.as_file().same_as(&next_read.as_file()) {
        return None;
    }
    // What was on the disk goes into the app's own folder.
    crate::file_access::unguarded(|| crate::versions::keep(dir, path, &previous, &crate::versions::Limits::default())).err()
}

/// The font a save with `layer` writes: the document's file as it is on disk, its default layer
/// untouched, with the document's master layers (outlines, anchors, advance, hints) added to each
/// glyph as the UFO layer `name` (`processed` is the layer the PostScript tools write). A glyph of
/// the document the file does not have is left out. An autohinter's hints the file has on that layer
/// stay while the outline is the same, where the document has none and had none when it was opened
/// or last saved. Also answers `{name, glyphs, skipped}`.
fn with_written_layer(p: &Params, doc: &crate::DocState, name: &str, format: crate::io::SaveFormat) -> Result<(Font, Value)> {
    if !format.is_ufo() {
        return Err(p.bad("`layer` applies to UFO, UFOZ and designspace files"));
    }
    let source = doc.path.clone().ok_or_else(|| p.bad("`layer` needs a document read from a UFO file"))?;
    let mut native = false;
    let (mut font, _) = crate::io::open_source(&source, None, &mut native)?;
    if native || !glyphcraft_model::is_ufo_family(font.source.format) {
        return Err(p.bad("`layer` applies to a document read from a UFO, UFOZ or designspace"));
    }
    // It becomes the saved state of the document.
    let mut ids = doc.ids;
    font = ids.of_document(&font, &[&doc.saved, &doc.font]).into_owned();
    if name == "default" {
        return Err(p.bad("`layer` names a layer other than the default one, which a save writes anyway"));
    }
    let wanted = ufo_layer_name(name);
    if wanted.is_empty() || wanted.len() > MAX_LAYER_NAME || wanted.chars().any(char::is_control) {
        return Err(p.bad("`layer` is not a layer name"));
    }
    let (mut written, mut skipped) = (0usize, 0usize);
    for glyph in doc.font.glyphs.iter() {
        let Some(mut target) = font.glyphs.get_mut(&glyph.name) else {
            skipped += 1;
            continue;
        };
        for master in glyph.layers.iter().filter(|l| l.is_master_layer()) {
            let id = format!("{}#{wanted}", master.master);
            let mut layer = master.clone();
            layer.forget_ids();
            layer.id = id.clone();
            layer.info.name = Some(wanted.to_string());
            let at = target.layers.iter().position(|l| l.id == id);
            let had_hints = || doc.saved.glyph(&glyph.name).and_then(|g| g.layer(&master.master)).is_some_and(glyphcraft_hinting::ps::has_ps_hints);
            if let Some(old) = at.and_then(|i| target.layers.get(i)).filter(|_| !had_hints()) {
                glyphcraft_io_ufo::pskeys::take_autohint(&mut layer, old);
            }
            match at {
                Some(at) => {
                    if let Some(slot) = target.layers.get_mut(at) {
                        *slot = layer;
                    }
                }
                None => target.layers.push(layer),
            }
        }
        written += 1;
    }
    // The adjustments of the images it got.
    font.scans = Arc::clone(&doc.font.scans);
    ids.number_state(&mut font, &doc.font);
    Ok((font, json!({"name": wanted, "glyphs": written, "skipped": skipped})))
}

/// `own`, the document's font, with the layers `written`, the font a save with `layer` wrote, has
/// under the UFO layer `name`: a later save of the document then keeps them in the file.
fn with_layer_of(own: &Font, written: &Font, name: &str) -> Font {
    let suffix = format!("#{}", ufo_layer_name(name));
    let mut out = own.clone();
    for glyph in written.glyphs.iter() {
        let layers: Vec<_> = glyph.layers.iter().filter(|l| l.id.strip_suffix(&suffix) == Some(l.master.as_str())).cloned().collect();
        if layers.is_empty() {
            continue;
        }
        let Some(mut target) = out.glyphs.get_mut(&glyph.name) else { continue };
        for layer in layers {
            let at = target.layers.iter().position(|l| l.id == layer.id);
            match at.and_then(|at| target.layers.get_mut(at)) {
                Some(slot) => *slot = layer,
                None => target.layers.push(layer),
            }
        }
    }
    out
}

/// Longest UFO layer name a save writes, in bytes.
const MAX_LAYER_NAME: usize = 255;

/// The pictures of letters the last save made for masks and adjustments beside the file or in its UFOs, each with the checksum of its content.
struct FinishedPictures(Vec<(std::path::PathBuf, String)>);

/// Most fonts beside a file, and most bytes of them, that a save reads to learn whether they name one of its old pictures.
const MAX_BESIDE: usize = 8;
const MAX_BESIDE_BYTES: u64 = 100_000_000;

/// Removes `files`, finished pictures a save of the document to `path` before this one made, with the checksums of their contents. One
/// stays where another font may show it: fonts beside each other can have one folder for images, and an earlier version of this
/// one can come back. `in_ufo`: they lie in the UFO itself.
fn remove_pictures(s: &Session, path: &std::path::Path, mut files: Vec<(std::path::PathBuf, String)>, in_ufo: bool) {
    fn names(font: &Font) -> impl Iterator<Item = String> + '_ {
        let images = font.glyphs.iter().flat_map(|glyph| &glyph.layers).flat_map(crate::assets::images_of);
        images.filter_map(|image| Some(std::path::Path::new(image.path.as_deref()?).file_name()?.to_string_lossy().to_lowercase()))
    }
    let drop_named = |files: &mut Vec<(std::path::PathBuf, String)>, font: &Font| {
        if !files.is_empty() {
            let named: std::collections::HashSet<String> = names(font).collect();
            files.retain(|(file, _)| file.file_name().is_some_and(|name| !named.contains(&name.to_string_lossy().to_lowercase())));
        }
    };
    if files.is_empty() || (!in_ufo && s.versions_folder().is_some()) {
        return;
    }
    // Somebody may have placed one of them in a glyph by now.
    for doc in s.documents().iter().filter(|doc| !in_ufo || doc.path.as_deref() == Some(path)) {
        drop_named(&mut files, &doc.font);
    }
    if !in_ufo && !files.is_empty() {
        let Some(beside) = fonts_beside(path) else { return };
        for other in beside {
            let Ok((font, _)) = crate::io::open_source(&other, None, &mut false) else { return };
            drop_named(&mut files, &font);
        }
    }
    for (file, sum) in files {
        let same = crate::io::read_file(&file).is_ok_and(|held| crate::links::sum_of(&held) == sum);
        if same && super::file_io::check_write(&file).is_ok() {
            let _ = std::fs::remove_file(&file);
        }
    }
}

/// The other font files in the folder of `path`; `None` where they are too many or too large to be read, or cannot be listed.
fn fonts_beside(path: &std::path::Path) -> Option<Vec<std::path::PathBuf>> {
    const FONTS: &[&str] = &["glyphs", "glyphspackage", "glyphcraft", "glyphcraftfolder", "ufo", "ufoz", "designspace"];
    /// The bytes of a file, or of all files in a folder, as far as `most`.
    fn size(path: &std::path::Path, most: u64, depth: usize) -> Option<u64> {
        let meta = std::fs::symlink_metadata(path).ok()?;
        if !meta.is_dir() {
            return Some(meta.len());
        }
        let mut sum = 0u64;
        for entry in std::fs::read_dir(path).ok()? {
            let inside = if depth == 0 { return None } else { size(&entry.ok()?.path(), most, depth - 1)? };
            sum = sum.saturating_add(inside);
            if sum > most {
                break;
            }
        }
        Some(sum)
    }
    let folder = std::path::absolute(path).ok()?.parent()?.to_path_buf();
    let (mut found, mut bytes) = (Vec::new(), 0u64);
    for entry in std::fs::read_dir(folder).ok()? {
        let file = entry.ok()?.path();
        let font = file.extension().is_some_and(|ext| FONTS.iter().any(|font| ext.eq_ignore_ascii_case(font)));
        if font && file.file_name() != path.file_name() {
            bytes = bytes.saturating_add(size(&file, MAX_BESIDE_BYTES, 8)?);
            found.push(file);
        }
        if found.len() > MAX_BESIDE || bytes > MAX_BESIDE_BYTES {
            return None;
        }
    }
    Some(found)
}

/// What [`prepare`] did.
pub(super) struct Prepared {
    pub version: Option<u32>,
    /// The files the format has no place for.
    pub losses: Vec<Value>,
    /// The files it took out of the font, to keep with the document once it is saved.
    pub parked: Option<crate::io::ParkedFiles>,
    /// The image files to write beside the new file before it ([`crate::image_carry::write`]).
    pub writes: crate::image_carry::Writes,
    /// The images whose masks and adjustments the format has no place for.
    pub finished: crate::scan_view::Finished,
    /// Their pictures beside the new file or in its UFOs, written or there already, each with the checksum of its content.
    pub pictures: Vec<(std::path::PathBuf, String)>,
}

/// What [`prepare`] needs to carry image files.
pub(super) struct Images<'a> {
    /// The file the save writes; `None` for a report, which reads only image headers.
    pub to: Option<&'a std::path::Path>,
    /// The document's image files.
    pub assets: &'a dyn glyphcraft_color::AssetStore,
}

/// Makes `font`, a copy of `doc`'s, what a save in `format` writes: the version its format
/// family is written in (the one asked for, else the document's, else 3 for both) and the format it
/// is then read from, with the files beside its source where the format keeps them
/// ([`crate::io::place_files`]), the advances a UFO or designspace has ([`crate::io::keep_advances`]),
/// the variation sequences its glyph names stand for ([`crate::io::keep_sequences`]), the anchors
/// its composites get from their components ([`crate::io::keep_anchors`]) and the lists its masters state
/// ([`crate::io::keep_lists`]).
///
/// A `.glyphs` document written in another version than the one its kept values are in
/// ([`glyphcraft_model::Source::kept_version`]) has those converted ([`glyphcraft_io_glyphs::convert`]), and its masks and names go
/// by the new version ([`glyphcraft_io_glyphs::set_format_version`]); what has no form in it is left out and reported, and what
/// the app did not read is named. The UFO writer converts as it writes.
///
/// Image files follow the font ([`crate::image_carry`]): out of a UFO's `images/` folder beside a
/// `.glyphs`, package or native file, and into it from a font or a document that is not a UFO's.
/// Images placed in a UFO's document from files on disk go into its `images/` folder too. An image the font holds itself
/// ([`crate::links::PACKED`]) leaves it only once its file is in the UFO or among [`Prepared::writes`]; a single file keeps
/// those a layer names.
///
/// Where the format has no masks and adjustments, a letter that has some gets a finished picture ([`crate::scan_view::finish`]),
/// an empty one without `draw`.
pub(super) fn prepare(
    p: &Params,
    doc: &crate::DocState,
    font: &mut Font,
    format: crate::io::SaveFormat,
    version: Option<u32>,
    images: &Images<'_>,
    draw: bool,
) -> Result<Prepared> {
    use crate::io::SaveFormat;
    let pick = |have: Option<u32>, range: std::ops::RangeInclusive<u32>| -> Result<u32> {
        let want = version.or(have).unwrap_or(3);
        if !range.contains(&want) {
            return Err(p.bad(format!("`version` {want} does not exist for {}", format.name())));
        }
        Ok(want)
    };
    let mut converted = Vec::new();
    // Image shapes (version 4) become the layer image where the format has no image shapes. A UFO
    // keeps them, in GlyphCraft's lib key.
    let mut image_lines = Vec::new();
    // What the change of a `.glyphs` file's version costs.
    let mut version_lines = None;
    // Whether what the save writes is compared with the document.
    let mut compared = false;
    // A UFO's own image names stand as they are in a UFO.
    let from_elsewhere = !glyphcraft_model::is_ufo_family(font.source.format) || !glyphcraft_model::is_ufo_family(doc.file_format());
    let version = match format {
        SaveFormat::Folder | SaveFormat::Native => None,
        SaveFormat::Glyphs | SaveFormat::GlyphsPackage => {
            let v = pick(font.source.glyphs_version, 2..=4)?;
            let (current, kept) = (font.source.glyphs_version.unwrap_or(3), font.source.kept_version());
            let mut lines = glyphcraft_io_glyphs::set_format_version(font, v);
            // Of a document that has the version, two names alone can become one.
            let changed = kept != v || (current != v && !lines.is_empty());
            if changed {
                lines.extend(glyphcraft_io_glyphs::convert(font, kept));
            }
            if changed || !lines.is_empty() {
                version_lines = Some((if kept == v { current } else { kept }, v, lines));
            }
            if v < 4 {
                image_lines = glyphcraft_io_glyphs::images_to_layer_images(font);
            }
            compared = changed;
            Some(v)
        }
        SaveFormat::Ufo | SaveFormat::Ufoz | SaveFormat::Designspace => {
            let v = pick(font.source.ufo_version, 2..=3)?;
            let layer_sources = || {
                font.masters.iter().any(|m| m.extra.get(glyphcraft_model::Family::Designspace, "layer").is_some())
                    || glyphcraft_io_ufo::designspace::names_own_layers(font)
            };
            if v == 2 && format == SaveFormat::Designspace && layer_sources() {
                return Err(p.bad("a UFO 2 has no layers for the masters stored as layers of another UFO: save the designspace with version 3"));
            }
            if v == 2 && p.get("layer").is_some() {
                return Err(p.bad("`layer` needs a UFO 3: a UFO 2 has the default layer alone"));
            }
            font.source.ufo_version = Some(v);
            Some(v)
        }
    };
    if !image_lines.is_empty() {
        let what = "images among the shapes, which the format holds as the layer image";
        converted.push(serde_json::json!({ "family": "glyphs", "entries": image_lines.len(), "what": what, "items": image_lines }));
    }
    // The save wrote the paths of the images anew for its file, but not for a UFO.
    let told = images.to.filter(|_| !format.is_ufo());
    let finished =
        if format.is_native() { Default::default() } else { crate::scan_view::finish(font, images.assets, told, draw && images.to.is_some())? };
    converted.extend(finished.loss(if format.is_ufo() { "ufo" } else { "glyphs" }));
    let mut pictures = Vec::new();
    let packed = |key: &str| key.starts_with(crate::links::PACKED);
    let told_from = doc.image_base();
    let mut carried = if format.is_ufo() {
        // What the UFO does not take goes beside it, once that is known.
        crate::links::drop_packed(font, |_| true);
        crate::image_carry::Carried::default()
    } else {
        // A single file keeps those it holds.
        let carried = crate::image_carry::out_of_font(font, images.to, images.to, &|key, _| format != SaveFormat::Native || !packed(key))?;
        if format != SaveFormat::Native {
            crate::links::drop_packed(font, |key| carried.keys.contains(key));
            all_carried(p, font, &doc.font, images)?;
        }
        crate::links::drop_unnamed(font);
        carried
    };
    let main = |path: &std::path::Path| path.file_name().is_some_and(|name| name == glyphcraft_format::folder::MAIN);
    if let (SaveFormat::Native, Some(from), Some(to)) = (format, told_from.as_deref().filter(|from| main(from)), images.to) {
        let outside = crate::links::pack_folder(font, from, to);
        if !outside.is_empty() {
            let what = "images that stay in the folder of the font and are linked there";
            converted.push(serde_json::json!({ "family": "glyphcraft", "entries": outside.len(), "what": what, "items": outside }));
        }
    }
    if let Some(to) = images.to.filter(|_| !format.is_ufo()) {
        crate::own_pictures::carry(font, doc.image_base().as_deref(), to, &mut carried.writes)?;
        if !finished.is_empty() {
            pictures = crate::own_pictures::place_finished(font, &finished, to, &mut carried.writes)?;
        }
    }
    let kept = doc.ext::<crate::io::ParkedFiles>();
    let (mut losses, parked) = crate::io::place_files(font, format, kept);
    crate::io::keep_advances(font, format);
    crate::io::keep_heights(font, format);
    crate::io::keep_sequences(font, format);
    crate::io::keep_anchors(font, format);
    crate::io::keep_lists(font, format);
    if let Some((from, to, mut lines)) = version_lines {
        // After everything a save adds to the font: a version can lack a form for that too.
        if compared {
            lines.extend(crate::io::read_back_losses(font)?);
        }
        converted.splice(0..0, crate::io::version_loss(from, to, lines));
    }
    drop_carried(&mut losses, &carried.keys);
    losses.extend(converted);
    if !format.is_native() {
        font.source.format = format.source();
    }
    if format.is_ufo() {
        let designspace = format == SaveFormat::Designspace;
        // A UFOZ is one file: there is no folder whose images it could replace.
        let folder = |prefix: &str| match format {
            SaveFormat::Ufo => images.to.map(std::path::Path::to_path_buf),
            SaveFormat::Designspace => images.to.and_then(std::path::Path::parent).map(|d| d.join(prefix)),
            _ => None,
        };
        let to = crate::image_carry::IntoUfo {
            files: if designspace { FilesFrom::Designspace } else { FilesFrom::Single },
            only: None,
            folder: &folder,
            decode: images.to.is_some(),
            in_ufo: !from_elsewhere,
        };
        let made = crate::image_carry::into_ufo(font, &to, &finished.store(images.assets));
        if !made.is_empty() {
            Arc::make_mut(&mut font.files).0.extend(made);
        }
        // A UFOZ is written whole each time.
        let inside = match format {
            SaveFormat::Ufo => images.to,
            SaveFormat::Designspace => images.to.and_then(std::path::Path::parent),
            _ => None,
        };
        pictures = inside.map(|folder| finished.held(font, folder)).unwrap_or_default();
        let left: Vec<_> = still_packed(font, &doc.font).map(|(path, bytes)| (path.clone(), Arc::clone(bytes))).collect();
        if !left.is_empty() {
            Arc::make_mut(&mut font.files).0.extend(left);
            carried = crate::image_carry::out_of_font(font, images.to, told_from.as_deref(), &|key, _| packed(key))?;
            crate::links::drop_packed(font, |_| true);
            all_carried(p, font, &doc.font, images)?;
        }
    }
    // Files an earlier save parked are left out of this one too, unless it writes the file that
    // one wrote.
    let own = doc.path.is_some() && SaveFormat::of_source(doc.file_format()) == Some(format);
    if parked.is_none()
        && !own
        && let Some(kept) = kept.filter(|k| k.left_out_of(font.source.format))
    {
        losses.push(kept.loss());
    }
    Ok(Prepared { version, losses, parked, writes: carried.writes, finished, pictures })
}

/// The images of `font` that name a file `held` holds itself and this one doesn't.
fn still_packed<'f>(font: &Font, held: &'f Font) -> impl Iterator<Item = (&'f String, &'f Arc<[u8]>)> {
    let named: std::collections::BTreeSet<&str> = if crate::links::has_packed(&held.files) {
        let images = font.glyphs.iter().flat_map(|glyph| &glyph.layers).flat_map(crate::assets::images_of);
        images.filter_map(|image| image.path.as_deref()).filter(|path| path.starts_with(crate::links::PACKED)).collect()
    } else {
        Default::default()
    };
    let missing: Vec<_> =
        named.into_iter().filter(|path| !font.files.0.contains_key(*path)).filter_map(|path| held.files.0.get_key_value(path)).collect();
    missing.into_iter()
}

/// An error while an image the document holds has no place in what is written: the save would lose it. A report names none.
fn all_carried(p: &Params, font: &Font, held: &Font, images: &Images<'_>) -> Result<()> {
    if images.to.is_none() {
        return Ok(());
    }
    let inside = font.glyphs.iter().flat_map(|glyph| &glyph.layers).flat_map(crate::assets::images_of);
    let inside = inside.filter_map(|image| image.path.as_deref()).find(|path| crate::links::is_packed(&font.files, path)).map(str::to_owned);
    match inside.or_else(|| still_packed(font, held).next().map(|(path, _)| path.clone())) {
        Some(path) => Err(p.bad(format!("the image `{}` cannot be saved beside the font", path.trim_start_matches(crate::links::PACKED)))),
        None => Ok(()),
    }
}

/// Takes the files of `carried` out of the losses that list files left out, and the losses that
/// then list none.
fn drop_carried(losses: &mut Vec<Value>, carried: &std::collections::BTreeSet<String>) {
    if carried.is_empty() {
        return;
    }
    losses.retain_mut(|loss| {
        let Some(files) = loss.get_mut("files").and_then(Value::as_array_mut) else { return true };
        files.retain(|f| f.as_str().is_none_or(|f| !carried.contains(f)));
        let left = files.len();
        if let Some(loss) = loss.as_object_mut() {
            loss.insert("entries".into(), left.into());
        }
        left > 0
    });
}

/// The files parked with `doc` ([`crate::io::ParkedFiles`]) that its exported UFOs leave out and
/// its own file, when that is a UFO, does not already.
pub(super) fn parked_export_loss(doc: &crate::DocState) -> Option<Value> {
    let own_ufo = glyphcraft_model::is_ufo_family(doc.file_format());
    doc.ext::<crate::io::ParkedFiles>().filter(|k| !own_ufo && k.left_out_of(doc.font.source.format)).map(crate::io::ParkedFiles::loss)
}

/// `strict`: an error naming what a write in `format` would leave out, when it leaves anything out.
fn refuse_losses(p: &Params, format: &str, losses: &[Value]) -> Result<()> {
    if losses.is_empty() {
        return Ok(());
    }
    let named: Vec<&str> = losses.iter().filter_map(|l| l.get("what").and_then(Value::as_str)).take(MAX_NAMED_LOSSES).collect();
    Err(p.bad(format!("`strict`: {format} cannot hold part of this font, so nothing was written: {}", named.join("; "))))
}

/// Most losses the `strict` refusal names.
const MAX_NAMED_LOSSES: usize = 5;

/// `smartComponents`: whether a UFO or designspace write draws smart components as outlines.
pub(super) fn smart_outlines(p: &Params) -> Result<bool> {
    match p.opt_str("smartComponents")? {
        None | Some("components") => Ok(false),
        Some("outlines") => Ok(true),
        Some(other) => Err(p.bad(format!("`smartComponents` must be \"components\" or \"outlines\", got \"{other}\""))),
    }
}

/// A UFO or designspace write with its smart constructs drawn as outlines.
#[derive(Default)]
pub(super) struct SmartChoice {
    /// The font to write; `None` when the document's own is (nothing to draw, or not asked for).
    pub drawn: Option<Font>,
    /// What was drawn or stays as it was, for the losses: the person's own choice.
    pub losses: Vec<Value>,
    /// What the written outlines and their data no longer hold, which `strict` refuses.
    pub dropped: Vec<Value>,
}

/// With `outlines`, `font` with its corners, caps, segments, brushes, smart and pinned components
/// drawn into the paths, the other hints and the guide links kept on their nodes, and what that
/// did. The document keeps them.
pub(super) fn smart_choice(font: &Font, outlines: bool) -> Result<SmartChoice> {
    let mut choice = SmartChoice::default();
    if !outlines {
        return Ok(choice);
    }
    let (drawn, done, removed) = drawn_outlines(font)?;
    let loss = |entries: usize, what: String| json!({ "family": "glyphs", "entries": entries, "what": what });
    let listed = |items: &[String], what: &str| json!({ "family": "glyphs", "entries": items.len(), "what": what, "items": items });
    let kinds = [("corner", "corner components"), ("cap", "cap components"), ("segment", "segment components"), ("brush", "brushes")];
    for (kind, noun) in kinds {
        if let Some(&n) = done.attachments.fitted.get(kind) {
            choice.losses.push(loss(n, format!("{noun} written as outlines (the document keeps them)")));
        }
    }
    for (kind, report_drawn, kept) in [("smart", done.smart.drawn, &done.smart.kept), ("pinned", done.pinned.drawn, &done.pinned.kept)] {
        if report_drawn > 0 {
            choice.losses.push(loss(report_drawn, format!("{kind} components written as outlines (the document keeps them as components)")));
        }
        if !kept.is_empty() {
            choice.losses.push(listed(kept, &format!("{kind} components written as components because they cannot be drawn as outlines")));
        }
    }
    if !done.attachments.notes.is_empty() {
        choice.losses.push(listed(
            &done.attachments.notes,
            "brush glyphs drawn from their first closed path alone, and nodes with several corners drawn with the first",
        ));
    }
    if done.attachments.missing > 0 {
        let what = "corners, caps, segments or brushes left out because their glyph does not exist".to_string();
        choice.dropped.push(loss(done.attachments.missing, what));
    }
    if !done.attachments.failed.is_empty() {
        choice.dropped.push(listed(&done.attachments.failed, "corners, caps, segments or brushes not fitted into the outlines"));
    }
    if !removed.is_empty() {
        choice.dropped.push(listed(&removed, "hints and guide links whose nodes are not in the outlines"));
    }
    choice.drawn = drawn;
    Ok(choice)
}

/// `font` as [`glyphcraft_model::smart_stuff::draw_smart_stuff`] draws it (`None` when it has nothing
/// to draw), its references kept on their nodes ([`keep_references`]), what drawing did, and the
/// references that had to go. They are followed after each of the two stages: the first changes the
/// nodes of paths and the second puts paths between them, which together would hide where a path went.
fn drawn_outlines(font: &Font) -> Result<(Option<Font>, glyphcraft_model::smart_stuff::SmartStuff, Vec<String>)> {
    use std::borrow::Cow;

    use glyphcraft_model::smart_stuff::{SmartStuff, draw_components, fit_attachments};
    let mut removed = Vec::new();
    let mut keep = |from: &Font, drawn: Cow<'_, Font>| -> Result<Option<Font>> {
        let Cow::Owned(drawn) = drawn else { return Ok(None) };
        let (drawn, gone) = keep_references(from, drawn)?;
        removed.extend(gone);
        Ok(Some(drawn))
    };
    let (fitted, attachments) = fit_attachments(font);
    let fitted = keep(font, fitted)?;
    let from = fitted.as_ref().unwrap_or(font);
    let (drawn, smart, pinned) = draw_components(from);
    let drawn = keep(from, drawn)?;
    Ok((drawn.or(fitted), SmartStuff { attachments, smart, pinned, ..SmartStuff::default() }, removed))
}

/// `drawn`, made from `font` by fitting attachments or drawing components, with the references to
/// nodes that are left (stem hints, instructions, power-guide links) moved to where their nodes
/// went, and what had to go.
fn keep_references(font: &Font, mut drawn: Font) -> Result<(Font, Vec<String>)> {
    use glyphcraft_hinting::{RemapMode, RemapReport, remap_after_edit, remap_layer};
    let mut report = RemapReport::default();
    let mut edits = Vec::new();
    for (i, (was, now)) in font.glyphs.as_arcs().iter().zip(drawn.glyphs.as_arcs()).enumerate() {
        if Arc::ptr_eq(was, now) || was.name != now.name {
            continue;
        }
        for (li, (old, new)) in was.layers.iter().zip(&now.layers).enumerate() {
            // The attachments were taken off. In a font that is no document, whose hints have no ids, the upkeep below can't tell
            // which of the others is which then.
            if new.info.hints.is_empty() || old.info.hints == new.info.hints {
                continue;
            }
            let mut before = old.clone();
            before.info.hints.clone_from(&new.info.hints);
            if let Some(moved) = remap_layer(&before, new, &now.name, RemapMode::Edit, &mut report) {
                edits.push((i, li, moved));
            }
        }
    }
    for (i, li, layer) in edits {
        if let Some(mut g) = drawn.glyphs.get_mut_at(i)
            && let Some(slot) = g.layers.get_mut(li)
        {
            *slot = layer;
        }
    }
    let (mut drawn, rest) = remap_after_edit(font, drawn, &Default::default())
        .map_err(|e| EngineError::Disabled("file.exportUfo".into(), format!("the hints on the drawn outlines cannot be kept: {e}")))?;
    // The next stage knows what this one drew by its ids.
    for (i, was) in font.glyphs.as_arcs().iter().enumerate() {
        if drawn.glyphs.as_arcs().get(i).is_none_or(|now| Arc::ptr_eq(was, now)) {
            continue;
        }
        let Some(mut g) = drawn.glyphs.get_mut_at(i) else { continue };
        for (layer, was) in g.layers.iter_mut().zip(&was.layers) {
            layer.fill_ids(was);
        }
    }
    let mut removed = report.removed;
    removed.extend(rest.removed);
    Ok((drawn, removed))
}

/// `font` without its stray handles (`Path::stray_handles`), which UFO contours cannot hold,
/// hints kept on their nodes as when a node is deleted, and the loss that says so. `None` when the
/// font has none.
fn without_stray_handles(font: &Font) -> Result<(Option<Font>, Option<Value>)> {
    let stray = |shapes: &[Shape]| shapes.iter().any(|s| matches!(s, Shape::Path(p) if !p.stray_handles().is_empty()));
    let found: Vec<(usize, String)> = font
        .glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| g.layers.iter().any(|l| stray(&l.shapes) || l.info.background.as_ref().is_some_and(|b| stray(&b.shapes))))
        .map(|(i, g)| (i, g.name.to_string()))
        .collect();
    if found.is_empty() {
        return Ok((None, None));
    }
    let drop_from = |shapes: &mut [Shape]| {
        for shape in shapes {
            let Shape::Path(p) = shape else { continue };
            let handles = p.stray_handles();
            if handles.is_empty() {
                continue;
            }
            let mut index = 0usize;
            p.nodes.retain(|_| {
                let keep = handles.binary_search(&index).is_err();
                index += 1;
                keep
            });
        }
    };
    let mut out = font.clone();
    for &(i, _) in &found {
        let Some(mut g) = out.glyphs.get_mut_at(i) else { continue };
        for layer in g.layers.iter_mut() {
            drop_from(&mut layer.shapes);
            if layer.info.background.as_ref().is_some_and(|b| stray(&b.shapes))
                && let Some(background) = layer.info.background.as_mut()
            {
                drop_from(&mut background.shapes);
            }
        }
    }
    let (out, report) = glyphcraft_hinting::remap_after_edit(font, out, &Default::default())
        .map_err(|e| EngineError::Disabled("file.exportUfo".into(), format!("the hints on paths with stray off-curve nodes cannot be kept: {e}")))?;
    let mut items: Vec<String> = found.iter().map(|(_, name)| format!("glyph `{name}`")).collect();
    let entries = items.len();
    items.extend(report.removed);
    let loss = json!({ "family": "glyphs", "entries": entries, "what": "off-curve nodes before a line node left out (the document keeps them)", "items": items });
    Ok((Some(out), Some(loss)))
}

/// `path`, spelled as the document spells its own file when it names that file another way (`sub/../Font.glyphs`, a link),
/// so that a save there is checked and kept as a save of the document's own file. The main file of a font that is a folder
/// is that font.
pub(super) fn own_spelling(s: &Session, path: std::path::PathBuf) -> std::path::PathBuf {
    let path = crate::file_access::unguarded(|| crate::io::font_path(path));
    match s.active().and_then(|d| d.path.as_ref()) {
        Some(own) if crate::io::one_file(own, &path) => own.clone(),
        _ => path,
    }
}

/// Refuses a save whose `document` is another than the active one.
pub(crate) fn of_active(s: &Session, p: &Params) -> Result<()> {
    let Some(id) = p.opt_int("document", 0, i64::MAX)? else { return Ok(()) };
    let active = s.doc()?;
    if i64::try_from(active.id).ok() == Some(id) {
        return Ok(());
    }
    Err(p.bad(format!("document {id} is not the active document ({}): show it and save again", active.title)))
}

fn save(s: &mut Session, p: &Value) -> Result<Value> {
    let reply = crate::include_files::with_save(s, &Params::new("file.save", p)?, |s| save_font(s, p))?;
    still_typed(s, reply)
}

/// The `reply` of a save with the texts that the window alone has, which the file is without.
fn still_typed(s: &Session, reply: Value) -> Result<Value> {
    let typed = s.held_for(s.doc()?.id);
    Ok(crate::held_texts::told(reply, "stillTyped", typed))
}

fn save_font(s: &mut Session, p: &Value) -> Result<Value> {
    use crate::io::SaveFormat;
    let p = Params::new("file.save", p)?;
    of_active(s, &p)?;
    let (path, format) = match p.opt_str("path")? {
        Some(path) => {
            let path = own_spelling(s, std::path::PathBuf::from(path));
            let format = named_format(s.doc()?, &path).ok_or_else(|| {
                let ending = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let instead = if is_finished_font(&ending) { "; a finished font is made by exporting, not by saving" } else { "" };
                p.bad(format!(
                    "a document is not saved as .{ending}{instead}: give a path ending in .glyphcraft, .glyphs, .glyphspackage, .ufo, .ufoz or .designspace"
                ))
            })?;
            (path, format)
        }
        None => {
            let doc = s.doc()?;
            let path = doc.path.clone().ok_or_else(|| p.bad("the document has never been saved: give a `path`"))?;
            let format = SaveFormat::of_source(doc.file_format()).ok_or_else(|| match doc.ext::<crate::NewerFile>() {
                Some(newer) => p.bad(format!("{}; use Save As", crate::io::newer_than_this(newer.version))),
                None => EngineError::Unsupported("saving in the format this document was opened from; use Save As".into()),
            })?;
            if doc.file_is_gone() && matches!(Force::of(&p)?, Force::No | Force::Path) {
                return Err(p.bad(format!(
                    "{} is not there any more: it was moved or deleted. Give a `path` to save to, or pass force: true to write it there again",
                    path.display()
                )));
            }
            (path, format)
        }
    };
    write_document(s, &p, path, format, None, None)
}

/// The format `file.save` writes `doc` in at `path`: that of the document in its own file, else the one the name ends in, and
/// ours for a name without an ending. `None` for an ending of something else.
pub(super) fn named_format(doc: &crate::DocState, path: &std::path::Path) -> Option<crate::io::SaveFormat> {
    use crate::io::SaveFormat;
    let own = || SaveFormat::of_source(doc.file_format()).filter(|_| doc.path.as_deref() == Some(path));
    let plain = || path.extension().is_none().then_some(SaveFormat::Native);
    SaveFormat::named(path, doc.file_format()).or_else(own).or_else(plain)
}

/// Whether `ending` is that of a font that export makes.
fn is_finished_font(ending: &str) -> bool {
    ["ttf", "otf", "woff", "woff2", "ttc", "otc"].iter().any(|e| e.eq_ignore_ascii_case(ending))
}

fn save_as(s: &mut Session, p: &Value) -> Result<Value> {
    let reply = crate::include_files::with_save(s, &Params::new("file.saveAs", p)?, |s| save_font_as(s, p))?;
    still_typed(s, reply)
}

fn save_font_as(s: &mut Session, p: &Value) -> Result<Value> {
    use crate::io::SaveFormat;
    let p = Params::new("file.saveAs", p)?;
    let path = own_spelling(s, std::path::PathBuf::from(p.str("path")?));
    let format = match p.opt_str("format")? {
        Some(f) => SaveFormat::parse(f).ok_or_else(|| {
            p.bad(format!("`format` must be \"glyphcraft\", \"glyphcraftfolder\", \"glyphs\", \"glyphspackage\", \"ufo\", \"ufoz\" or \"designspace\", got \"{f}\""))
        })?,
        None => SaveFormat::named(&path, s.doc()?.file_format())
            .ok_or_else(|| p.bad("give a `format`, or a path ending in .glyphcraft, .glyphs, .glyphspackage, .ufo, .ufoz or .designspace"))?,
    };
    let version = p.opt_int("version", 2, 4)?.map(|v| v as u32);
    let compress = match p.get("compress") {
        None => None,
        Some(compress) => Some(compress.as_bool().ok_or_else(|| p.bad("`compress` must be true or false"))?),
    };
    if format != SaveFormat::Native && compress == Some(true) {
        return Err(p.bad("only a .glyphcraft file can be compressed, not a folder"));
    }
    write_document(s, &p, path, format, version, compress)
}

fn export_ufo(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.exportUfo", p)?;
    let destination = std::path::PathBuf::from(p.str("destination")?);
    let production = p.bool_or("productionNames", false)?;
    let outlines = p.bool_or("decomposeSmartStuff", true)?;
    let data = s.glyph_data()?;
    let assets = s.assets();
    let font = s.font()?;
    let masters: Vec<String> = match p.get("masters") {
        None => font.masters.iter().map(|m| m.id.clone()).collect(),
        Some(Value::Array(ids)) => {
            let mut out: Vec<String> = Vec::new();
            for id in ids {
                let id = id.as_str().ok_or_else(|| p.bad("`masters` must be a list of master ids"))?;
                font.master(id)?;
                if !out.iter().any(|o| o == id) {
                    out.push(id.to_string());
                }
            }
            out
        }
        Some(_) => return Err(p.bad("`masters` must be a list of master ids")),
    };
    if glyphcraft_format::output::held_file(&destination) || (destination.exists() && !destination.is_dir()) {
        return Err(p.bad(format!("{} is a file: give a folder", destination.display())));
    }
    let smart = smart_choice(font, outlines)?;
    let written = smart.drawn.as_ref().unwrap_or(font);
    let (cleaned, stray_loss) = without_stray_handles(written)?;
    let written = cleaned.as_ref().unwrap_or(written);
    let parked = parked_export_loss(s.doc()?);
    // Image files outside a UFO go into the UFOs.
    let in_ufo = glyphcraft_model::is_ufo_family(written.source.format) && glyphcraft_model::is_ufo_family(s.doc()?.file_format());
    let images = Some(crate::io::ImageFiles { assets: assets.as_ref(), in_ufo });
    let (named, name_losses) = if production { super::import_naming::production_copy(written, &data) } else { (written.clone(), Vec::new()) };
    if p.bool_or("strict", false)? {
        let mut losses = crate::io::export_losses_with(written, images);
        losses.extend(parked.clone());
        losses.extend(name_losses.clone());
        losses.extend(smart.dropped.iter().cloned());
        losses.extend(stray_loss.clone());
        refuse_losses(&p, "UFO", &losses)?;
    }
    // The document's own UFOs hold what an export leaves out (smart components, glyph names), and a
    // save has to find them as it left them.
    let targets = crate::io::export_ufo_paths(&named, &masters, &destination)?;
    let own: Vec<_> = crate::io::own_ufos(s.doc()?).iter().map(|u| super::file_io::resolved(u)).collect();
    if let Some(taken) = targets.iter().find(|t| own.contains(&super::file_io::resolved(t))) {
        return Err(p.bad(format!("{} is this document's own file: export into another folder, or save the document", taken.display())));
    }
    // An export replaces the UFOs an earlier one from this document wrote, while they are as it left them. Not those a
    // save wrote or the document was read from, which hold what an export leaves out.
    let kept = unchanged_known_files(s.doc()?, None);
    if !p.bool_or("force", false)? {
        crate::io::refuse_unread(&targets, &kept, crate::io::OR_FORCE)?;
    }
    let begun = not_of_others(&targets, &kept);
    let mut created = crate::io::Created::default();
    let outcome = super::file_io::save_together(false, || {
        created.folder(&destination)?;
        crate::io::export_ufos(&named, &data, &masters, &destination, images)
    });
    let mut exported = match outcome {
        Ok(exported) => exported,
        Err(failed) => {
            created.remove();
            // As after a save: on the disk the document knows its files as they were.
            if glyphcraft_format::output::diverted(&destination) {
                remember_files(s.doc_mut()?, &begun, None);
            }
            return Err(failed.error);
        }
    };
    remember_files(s.doc_mut()?, &targets, None);
    exported.losses.extend(parked);
    exported.losses.extend(smart.dropped);
    exported.losses.extend(smart.losses);
    exported.losses.extend(name_losses);
    exported.losses.extend(stray_loss);
    let files: Vec<Value> =
        exported.files.iter().map(|(path, master, n)| json!({ "path": path.to_string_lossy(), "master": master, "filesWritten": n })).collect();
    Ok(json!({ "files": files, "losses": exported.losses }))
}

/// The format of the file at `path` that the recovered `font` came from, for a copy that does not say: native when the
/// file, as `read`, is a native one; the font's own when the file has it too, whatever its name; else the one its
/// extension names. The file of a format module (`through`) has the font's own.
#[cfg(not(target_arch = "wasm32"))]
fn unrecorded_format(path: &std::path::Path, font: &Font, through: bool, read: Option<(&Font, bool)>) -> SourceFormat {
    let own = font.source.format;
    match read {
        Some((_, true)) => crate::io::native_format(path),
        Some((read, false)) if read.source.format == own => own,
        _ if through => own,
        _ => crate::io::SaveFormat::of_path(path).map_or(own, crate::io::SaveFormat::source),
    }
}

/// Longest title a recovered document takes, in characters.
#[cfg(not(target_arch = "wasm32"))]
const MAX_RECOVERED_TITLE: usize = 256;

#[cfg(not(target_arch = "wasm32"))]
fn open_recovered(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.openRecovered", p)?;
    let copy = std::path::PathBuf::from(p.str("path")?);
    let original = p.opt_str("original")?.filter(|text| !text.is_empty()).map(std::path::PathBuf::from);
    let title = p.opt_str("title")?.map(|t| t.chars().filter(|c| !c.is_control()).take(MAX_RECOVERED_TITLE).collect::<String>());
    let recorded = match p.opt_str("format")? {
        None => None,
        Some(name) => Some(crate::format_named(name).ok_or_else(|| p.bad(format!("`format`: unknown format `{name}`")))?),
    };
    let through = match p.opt_str("module")? {
        Some(module) => Some(crate::OpenedThrough {
            module: module.to_string(),
            params: p.opt_object("params")?.cloned().unwrap_or_default(),
            sha256: p.opt_str("moduleSha256")?.unwrap_or_default().to_string(),
        }),
        None if p.opt_object("params")?.is_some() || p.opt_str("moduleSha256")?.is_some() => {
            return Err(p.bad("`params` and `moduleSha256` belong to a `module`"));
        }
        None => None,
    };
    // The native reader checks the font it returns; anything else in the recovery folder is refused.
    let bytes = crate::io::read_file(&copy)?;
    // A copy a newer version of the app left is read as far as this build understands it.
    let (mut font, mut warnings, copy_version) = glyphcraft_format::load_any_version(&bytes)?;
    crate::recovery::put_back(&copy, &mut font, &mut warnings);
    if let Some(version) = copy_version {
        warnings.insert(0, format!("{}; it is view-only: Save As writes another file", crate::io::newer_than_this(version)));
    }
    let (font, names) = glyphcraft_io_glyphs::names_in(&font, &font);
    warnings.extend(names.into_iter().map(|line| line.text));
    let free = original.filter(|path| super::shared::find_open(s, path).is_none());
    let mut through = through.filter(|_| free.is_some());
    // Stamped before it is read, so a change made meanwhile shows. A file that cannot be read here is not compared with.
    let mut unread = None;
    let base = free.as_deref().and_then(|path| {
        let ufos = crate::io::named_ufo_files(path);
        let all = if ufos.is_empty() { font.source.format } else { SourceFormat::Designspace };
        let stamp_all = || crate::io::stamp_with(path, &font, all, &ufos);
        let stamp = stamp_all()?;
        match super::external_changes::read_original(s, path, through.as_ref()) {
            Ok((read, native)) => {
                let format = recorded.unwrap_or_else(|| unrecorded_format(path, &font, through.is_some(), Some((&read, native))));
                // The document looks at the files of the font that was read, which can name other UFOs than the copy.
                let unchanged = stamp_all().as_ref() == Some(&stamp);
                let stamp = crate::io::document_stamp(path, &read, format).filter(|_| unchanged).unwrap_or(stamp);
                Some((read, format, stamp))
            }
            Err(e) => {
                unread = Some(format!("{e}; the recovered work is not compared with that file"));
                None
            }
        }
    });
    warnings.extend(unread);
    if let Some(through) = &mut through {
        let installed = super::format_module::installed_sha256(s, &through.module);
        if !installed.is_empty() && !through.sha256.is_empty() && !installed.eq_ignore_ascii_case(&through.sha256) {
            warnings.push(format!("the format module {:?} is not the one the file was opened with, and may read it differently", through.module));
        }
        // The document goes on from what this module read.
        if base.is_some() {
            through.sha256 = installed;
        }
    }
    // Save writes the original's format: the copy is native whatever it was, and its font may be older than the file.
    let format = match (&base, recorded, &free) {
        (Some((_, format, _)), ..) => *format,
        (None, Some(recorded), _) => recorded,
        (None, None, Some(path)) => unrecorded_format(path, &font, through.is_some(), None),
        (None, None, None) => font.source.format,
    };
    let base = base.map(|(read, _, stamp)| (read, stamp));
    let glyph_data = match &free {
        Some(path) if crate::file_access::check_read(path).is_ok() => crate::glyph_data::source_files(path, &mut warnings),
        _ => Vec::new(),
    };
    let beside = free.clone().filter(|p| crate::file_access::check_read(p).is_ok());
    // The copy of work on a newer file holds that file's keys: it stays view-only, as it was. So does
    // a copy that is itself of a newer version.
    let newer = beside.as_deref().and_then(|p| crate::io::newer_version_at(p));
    s.push_recovered(font, free, format, base, title.filter(|t| !t.trim().is_empty()));
    if let Some(through) = through {
        s.doc_mut()?.set_ext(through);
    }
    if let Some(version) = newer.max(copy_version) {
        mark_newer(s.doc_mut()?, version);
    }
    if !glyph_data.is_empty() {
        let files: Vec<(&str, &[u8])> = glyph_data.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        warnings.extend(s.set_source_glyph_data(&files)?);
    }
    if let Some(path) = &beside {
        s.load_source_filters(path, &mut warnings)?;
    }
    super::file_questions::keep_warnings(s.doc_mut()?, &warnings);
    let doc = s.doc()?;
    Ok(json!({
        "title": doc.title, "path": doc.path.as_ref().map(|p| p.to_string_lossy()), "glyphs": doc.font.glyphs.len(), "document": doc.id, "warnings": warnings,
    }))
}

#[cfg(target_arch = "wasm32")]
fn open_recovered(_: &mut Session, _: &Value) -> Result<Value> {
    Err(EngineError::Unsupported("opening a file by path in the browser".into()))
}

/// Whether closing the active document saves it: the user setting `user.useVersions` is on and the document has a file.
fn saves_on_close(s: &Session) -> bool {
    cfg!(not(target_arch = "wasm32")) && s.settings().get_bool("user.useVersions").unwrap_or(false) && s.active().is_some_and(|d| d.path.is_some())
}

fn close(s: &mut Session, p: &Value) -> Result<Value> {
    let p = Params::new("file.close", p)?;
    let (modified, name, id) = {
        let doc = s.doc()?;
        (doc.modified(), doc.title.clone(), doc.id)
    };
    let discard = match p.get("discard") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Array(ids)) => ids.iter().any(|v| v.as_u64() == Some(id)),
        Some(_) => return Err(p.bad("`discard` is true, false or a list of document ids")),
    };
    let typed = s.held_for(id);
    if !typed.is_empty() && !discard {
        let changes = if modified { "unsaved changes and " } else { "" };
        let typed = typed.join(", ");
        return Err(p.bad(format!(
            "`{name}` has {changes}text that is typed in the window and not in the font yet ({typed}): pass discard: true to close without it"
        )));
    }
    if modified && !discard {
        crate::include_files::refuse_loss(s, &p)?;
        // With Use Versions on, closing a document that has a file saves it.
        if !saves_on_close(s) {
            return Err(p.bad(format!("`{name}` has unsaved changes: save it first, or pass discard: true")));
        }
        save(s, &json!({}))?;
    }
    let title = s.doc()?.title.clone();
    s.close_active()?;
    Ok(crate::held_texts::told(json!({ "closed": title }), "discardedTyped", typed))
}

#[cfg(test)]
mod stray_handle_tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    use glyphcraft_model::{Node, NodeKind, Path};

    use super::*;

    #[test]
    fn leaving_out_stray_handles_keeps_hints_on_their_nodes() {
        let mut font = Font::new("Stray");
        font.add_glyph("stray", Vec::new(), 600.0).unwrap();
        let n = |x, y, kind| Node::new(x, y, kind);
        let path = Path::new(
            true,
            vec![
                n(0.0, 0.0, NodeKind::Line),
                n(50.0, -20.0, NodeKind::OffCurve),
                n(100.0, 0.0, NodeKind::Line),
                n(100.0, 700.0, NodeKind::Line),
                n(0.0, 700.0, NodeKind::Line),
            ],
        );
        {
            let mut g = font.glyph_mut("stray").unwrap();
            let l = g.layer_mut("m01").unwrap();
            l.shapes = vec![Shape::Path(path)];
            let node = |i| Edge::Node(NodeRef::new(0, i));
            set_ps_hints(l, &[PsHint::stem(true, node(2), node(3))]).unwrap();
        }
        let (out, loss) = without_stray_handles(&font).unwrap();
        let out = out.unwrap();
        let layer = out.glyph("stray").unwrap().layer("m01").unwrap();
        let Shape::Path(p) = &layer.shapes[0] else { panic!("not a path") };
        assert_eq!(p.nodes.len(), 4);
        let edges: Vec<_> = ps_hints(layer).unwrap().into_iter().map(|(_, h)| (h.origin, h.other)).collect();
        let node = |i| Edge::Node(NodeRef::new(0, i));
        assert_eq!(edges, [(node(1), Some(node(2)))]);
        assert_eq!(loss.unwrap()["entries"], 1);
        // The document's font is untouched, and a font without stray handles is left alone.
        let Shape::Path(kept) = &font.glyph("stray").unwrap().layer("m01").unwrap().shapes[0] else { panic!("not a path") };
        assert_eq!(kept.nodes.len(), 5);
        assert!(without_stray_handles(&out).unwrap().0.is_none());
    }
}

#[cfg(test)]
mod refused_save_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::Session;

    /// A step of a script or a batch runs without the rollback of the command around it, so a refused Save As itself
    /// leaves the document as it was.
    #[test]
    fn a_refused_save_as_does_not_keep_compress() {
        let missing = std::env::temp_dir().join(format!("glyphcraft-refused-save-{}", std::process::id())).join("Font.glyphcraft");
        let mut s = Session::with_document();
        let before = s.doc().unwrap().font.clone();
        save_as(&mut s, &json!({ "path": missing, "compress": true })).unwrap_err();
        let doc = s.doc().unwrap();
        assert!(Arc::ptr_eq(&doc.font, &before) && !doc.font.source.compressed && !doc.saved.source.compressed);
        assert!(doc.path.is_none());
    }
}

#[cfg(test)]
mod drawn_reference_tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
    use glyphcraft_hinting::{Edge, NodeRef, PsHint, ps_hints, set_ps_hints};
    use glyphcraft_model::corner::CornerHint;
    use glyphcraft_model::{Component, Layer, Node, NodeKind, Path};

    use super::*;

    /// The places of the two nodes that the layer's one stem hint links.
    fn stem(layer: &Layer) -> Vec<(f64, f64)> {
        let paths: Vec<&Path> = layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None }).collect();
        let hints = ps_hints(layer).unwrap();
        let [(_, h)] = hints.as_slice() else { panic!("one stem: {hints:?}") };
        let at = |e: &Edge| {
            let Edge::Node(r) = e else { panic!("not on a node: {h:?}") };
            let n = &paths[r.path].nodes[r.node];
            (n.x, n.y)
        };
        vec![at(&h.origin), at(h.other.as_ref().unwrap())]
    }

    /// Fitted corners add nodes before the ones a stem hint links, and a pinned component drawn before a path adds paths:
    /// the stem stays where it was in each and in both together.
    #[test]
    fn stem_hints_stay_on_their_nodes_in_the_drawn_outlines() {
        let mut font = Font::new("Drawn");
        let mut bold = font.masters[0].clone();
        bold.id = "m02".into();
        Arc::make_mut(&mut font.masters).push(bold);
        for g in ["_corner.one", "base", "corner_host", "pin_host", "both_host"] {
            font.add_glyph(g, Vec::new(), 600.0).unwrap();
        }
        let points = [(0.0, 50.0), (-50.0, 50.0), (-50.0, 0.0), (25.0, 0.0)];
        let corner = Path::new(false, points.iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect());
        let mut pinned = Component::new("base", 0.0, 0.0);
        pinned.info.master_id = Some("m02".into());
        let host = || Shape::Path(Path::rect(100.0, 0.0, 400.0, 500.0));
        let drawings = [
            ("_corner.one", vec![Shape::Path(corner)]),
            ("base", vec![Shape::Path(Path::rect(0.0, 0.0, 50.0, 60.0)), Shape::Path(Path::rect(60.0, 0.0, 90.0, 70.0))]),
            ("corner_host", vec![host()]),
            ("pin_host", vec![Shape::Component(pinned.clone()), host()]),
            ("both_host", vec![Shape::Component(pinned), host()]),
        ];
        for (name, shapes) in drawings {
            for layer in &mut font.glyph_mut(name).unwrap().layers {
                layer.shapes.clone_from(&shapes);
                if name.ends_with("_host") {
                    let node = |i| Edge::Node(NodeRef::new(0, i));
                    set_ps_hints(layer, &[PsHint::stem(true, node(1), node(2))]).unwrap();
                }
                // On the first node of the host, which the file counts last.
                if let Some(shape) = ["corner_host", "both_host"].iter().position(|n| *n == name) {
                    layer.info.hints.push(CornerHint::new("_corner.one", shape, 3).to_hint());
                }
            }
        }
        let drawn = smart_choice(&font, true).unwrap().drawn.unwrap();
        for name in ["corner_host", "pin_host", "both_host"] {
            let layer = |f: &Font| f.glyph(name).unwrap().layer("m01").unwrap().clone();
            assert_ne!(layer(&drawn).shapes, layer(&font).shapes, "{name} is drawn");
            assert_eq!(stem(&layer(&font)), [(400.0, 0.0), (400.0, 500.0)]);
            assert_eq!(stem(&layer(&drawn)), [(400.0, 0.0), (400.0, 500.0)], "{name}");
        }
    }
}
