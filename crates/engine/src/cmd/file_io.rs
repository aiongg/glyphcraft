//! File plumbing for the whole-file commands of M12 (row `cli.global.sourceOrBinary`): reading
//! an input path, recognising its kind by content, deciding the output path and writing it
//! atomically.
//!
//! Whole-file commands take paths (`{font: path, output?: path, outputDir?: path, inPlace?: bool,
//! noClobber?: bool, …}`), never change their input, and leave no output behind when they fail:
//! the result is built in memory and written in one atomic step at the end. In the browser every
//! path is in the memory store (`files.put`), which reading and writing go through; staging a
//! temporary file beside a target is refused there.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use glyphcraft_format::output;

use crate::params::Params;
use crate::{EngineError, Result};

/// Largest input file read, in bytes.
pub const MAX_INPUT: usize = glyphcraft_tables::limits::MAX_SFNT;

/// What an input file holds, recognised by its first bytes, never by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    /// A TrueType-flavoured sfnt.
    TrueType,
    /// A CFF-flavoured sfnt (`OTTO`).
    Cff,
    /// A font collection (`ttcf`).
    Collection,
    Woff,
    Woff2,
    /// TTX text: XML whose root element is `ttFont`.
    Ttx,
    /// Anything else (a source, feature code, a GOADB…); the command decides.
    Other,
}

impl InputKind {
    /// A compiled font the `tables` crate reads.
    pub fn is_font(self) -> bool {
        matches!(self, InputKind::TrueType | InputKind::Cff | InputKind::Collection | InputKind::Woff | InputKind::Woff2)
    }

    /// The name results and messages use.
    pub fn name(self) -> &'static str {
        match self {
            InputKind::TrueType => "ttf",
            InputKind::Cff => "otf",
            InputKind::Collection => "collection",
            InputKind::Woff => "woff",
            InputKind::Woff2 => "woff2",
            InputKind::Ttx => "ttx",
            InputKind::Other => "other",
        }
    }
}

/// The kind of `bytes`.
pub fn detect(bytes: &[u8]) -> InputKind {
    use glyphcraft_container::Kind;
    match glyphcraft_container::sniff(bytes) {
        Some(Kind::TrueType) => return InputKind::TrueType,
        Some(Kind::Cff) => return InputKind::Cff,
        Some(Kind::Collection) => return InputKind::Collection,
        Some(Kind::Woff) => return InputKind::Woff,
        Some(Kind::Woff2) => return InputKind::Woff2,
        None => {}
    }
    // The root element comes after the XML declaration and comments, within the first few
    // hundred bytes of any file `ttx` writes.
    let head = bytes.get(..bytes.len().min(1024)).unwrap_or_default();
    let text = String::from_utf8_lossy(head);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('<') && text.contains("<ttFont") { InputKind::Ttx } else { InputKind::Other }
}

/// Face `face` of the compiled font in the bytes of an input. A font that cannot be parsed is an
/// input error.
pub(crate) fn input_font(bytes: &[u8], face: u32) -> Result<glyphcraft_tables::SfntFont> {
    glyphcraft_tables::read(bytes, face).map_err(input_error)
}

/// The number of fonts in the bytes of an input: 1 unless it is a collection.
pub(crate) fn input_face_count(bytes: &[u8]) -> Result<u32> {
    glyphcraft_tables::sfnt::face_count(bytes).map_err(input_error)
}

/// What a table or container error met while reading an input means ([`EngineError::reading`]).
pub(crate) fn input_error(e: impl Into<glyphcraft_tables::TablesError>) -> EngineError {
    EngineError::Tables(e.into()).reading()
}

/// An input file read into memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub kind: InputKind,
}

/// Reads a regular file of at most [`MAX_INPUT`] bytes and recognises its kind.
pub fn read_input(path: &Path) -> Result<Input> {
    let input = read_input_up_to(path, MAX_INPUT)?;
    if input.bytes.len() > MAX_INPUT {
        return Err(EngineError::Input(format!("{} is larger than {MAX_INPUT} bytes", path.display())));
    }
    Ok(input)
}

/// [`read_input`] for a command that takes compiled fonts and sources: `None` when `path` is a
/// folder, which only a source (a UFO, a Glyphs package) can be.
pub fn read_unless_folder(path: &Path) -> Result<Option<Input>> {
    if crate::io::is_folder(path) { Ok(None) } else { read_input(path).map(Some) }
}

/// Reads at most `limit` + 1 bytes of a regular file (`limit` capped at [`MAX_INPUT`]), so the
/// caller can refuse a file over its own, smaller limit without reading all of it.
pub fn read_input_up_to(path: &Path, limit: usize) -> Result<Input> {
    use std::io::Read as _;
    if let Some(mut bytes) = output::held(path) {
        bytes.truncate(limit.min(MAX_INPUT).saturating_add(1));
        let kind = detect(&bytes);
        return Ok(Input { path: path.to_path_buf(), bytes, kind });
    }
    let meta = std::fs::metadata(path).map_err(|e| EngineError::Input(format!("cannot open {}: {e}", path.display())))?;
    if !meta.is_file() {
        return Err(EngineError::Input(format!("cannot open {}: it is not a regular file", path.display())));
    }
    let mut bytes = Vec::new();
    let limit = limit.min(MAX_INPUT) as u64;
    // At most one byte past the limit, whatever the file's size claims to be.
    crate::file_access::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| EngineError::Input(format!("cannot read {}: {e}", path.display())))?;
    let kind = detect(&bytes);
    Ok(Input { path: path.to_path_buf(), bytes, kind })
}

/// Where a whole-file command writes, from its parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputRequest {
    /// `output`: the exact output path.
    pub output: Option<PathBuf>,
    /// `outputDir`: the folder the derived name goes into.
    pub output_dir: Option<PathBuf>,
    /// `inPlace`: replace the input (atomically).
    pub in_place: bool,
    /// `noClobber`: refuse when the output exists.
    pub no_clobber: bool,
}

impl OutputRequest {
    /// Reads `output`, `outputDir`, `inPlace` and `noClobber`. `inPlace` with either of the
    /// others is refused.
    pub fn from_params(p: &Params<'_>) -> Result<Self> {
        let req = OutputRequest {
            output: p.opt_str("output")?.map(PathBuf::from),
            output_dir: p.opt_str("outputDir")?.map(PathBuf::from),
            in_place: p.bool_or("inPlace", false)?,
            no_clobber: p.bool_or("noClobber", false)?,
        };
        if req.in_place && (req.output.is_some() || req.output_dir.is_some()) {
            return Err(p.bad("`inPlace` cannot be combined with `output` or `outputDir`"));
        }
        if req.output.is_some() && req.output_dir.is_some() {
            return Err(p.bad("give `output` or `outputDir`, not both"));
        }
        Ok(req)
    }
}

/// The output path for `input`. Without `output` the name is the input's stem, then `suffix`
/// (`.subset`), then `extension` (or the input's own): `A.ttf` with `.subset` gives
/// `A.subset.ttf`, in `outputDir` or beside the input. An `output` that is a folder, and not a UFO
/// or a package, gets the file under that name. A derived path equal to the input is refused
/// unless `inPlace` is set.
pub fn output_path(input: &Path, req: &OutputRequest, suffix: &str, extension: Option<&str>) -> Result<PathBuf> {
    if req.in_place {
        return Ok(input.to_path_buf());
    }
    if let Some(folder) = req.output.as_ref().filter(|o| is_plain_folder(o)) {
        let into = OutputRequest { output: None, output_dir: Some(folder.clone()), ..req.clone() };
        return output_path(input, &into, suffix, extension);
    }
    if let Some(out) = &req.output {
        if resolved(out) == resolved(input) {
            return Err(EngineError::Io(format!("the output {} is the input: pass inPlace to replace it", out.display())));
        }
        return Ok(out.clone());
    }
    let stem = input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "output".into());
    let ext = extension.map(str::to_string).or_else(|| input.extension().map(|e| e.to_string_lossy().into_owned()));
    let name = match ext {
        Some(ext) if !ext.is_empty() => format!("{stem}{suffix}.{ext}"),
        _ => format!("{stem}{suffix}"),
    };
    let dir = req.output_dir.clone().or_else(|| input.parent().map(Path::to_path_buf)).unwrap_or_default();
    let path = dir.join(name);
    if resolved(&path) == resolved(input) {
        return Err(EngineError::Io(format!("the output {} would replace the input: give output, outputDir or inPlace", path.display())));
    }
    Ok(path)
}

/// `out` itself, or, when it is a folder, the file in it under the input's stem, `suffix` and
/// `extension` (row `cli.global.output`), for the commands whose only destination is `output`.
/// A name that lands on the input is refused.
pub fn in_folder(out: PathBuf, input: &Path, suffix: &str, extension: &str) -> Result<PathBuf> {
    if !is_plain_folder(&out) {
        return Ok(out);
    }
    let request = OutputRequest { output_dir: Some(out), ..OutputRequest::default() };
    output_path(input, &request, suffix, Some(extension))
}

/// Whether `path` is a folder that holds files, rather than a font stored as a folder.
fn is_plain_folder(path: &Path) -> bool {
    let font = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ufo") || e.eq_ignore_ascii_case("glyphspackage"));
    !font && crate::io::is_folder(path) && !output::exists(&path.join("metainfo.plist"))
}

/// The file names of the master UFOs the designspace at `path` lists, relative to its folder.
pub fn designspace_ufos(path: &Path) -> Result<Vec<String>> {
    let text = crate::file_access::read_to_string(path).map_err(|e| EngineError::Input(format!("cannot read {}: {e}", path.display())))?;
    glyphcraft_io_ufo::designspace::ufo_paths(&text).map_err(|e| EngineError::Input(format!("{}: {e}", path.display())))
}

/// Refuses to write the designspace `output` where its UFOs would replace those of the designspace
/// `input`: the copy names them as `input` does, each relative to its own folder. Any other input
/// has none to replace.
pub fn refuse_shared_ufos(input: &Path, output: &Path) -> Result<()> {
    if crate::io::SaveFormat::of_path(input) != Some(crate::io::SaveFormat::Designspace) {
        return Ok(());
    }
    let ufos = designspace_ufos(input)?;
    let (from, to) = (input.parent().unwrap_or(Path::new(".")), output.parent().unwrap_or(Path::new(".")));
    for ufo in &ufos {
        if resolved(&from.join(ufo)) == resolved(&to.join(ufo)) {
            return Err(EngineError::Io(format!("the output's UFO {ufo} would replace the input's: give an output in another folder, or inPlace")));
        }
    }
    Ok(())
}

/// Refuses `inPlace` on a collection of several fonts, for the commands that read one of them and
/// write a single font: the file would lose its other fonts.
pub fn check_in_place(input: &Input, req: &OutputRequest) -> Result<()> {
    // A WOFF2 file can hold a collection, which shows once it is unwrapped.
    if req.in_place && input.kind.is_font() && input_face_count(&glyphcraft_container::to_sfnt(&input.bytes).map_err(input_error)?)? > 1 {
        let shown = input.path.display();
        return Err(EngineError::Io(format!("{shown} is a collection: inPlace would replace all its fonts with one; give output or outputDir")));
    }
    Ok(())
}

/// `sfnt`, a command's result for `input`, as `inPlace` writes it back: in the WOFF or WOFF2
/// container the input has, with its metadata and private data, so the file keeps the form its name
/// says. Any other output is a plain font under a name of its own ([`plain_extension`]).
pub fn in_container(input: &Input, req: &OutputRequest, sfnt: Vec<u8>) -> Result<Vec<u8>> {
    use glyphcraft_container::{woff, woff2};
    match input.kind {
        InputKind::Woff if req.in_place => woff::encode(&sfnt, &extras(input.kind, &input.bytes)).map_err(|e| EngineError::Io(format!("WOFF: {e}"))),
        InputKind::Woff2 if req.in_place => {
            let options = woff2::Options { extras: extras(input.kind, &input.bytes), ..woff2::Options::default() };
            woff2::encode(&sfnt, &options).map_err(|e| EngineError::Io(format!("WOFF2: {e}")))
        }
        _ => Ok(sfnt),
    }
}

/// The extension of a plain font made from a file of `kind`: `None`, the input's own, for a plain
/// input; that of its outlines for one read out of a container or collection.
pub fn plain_extension(kind: InputKind, cff: bool) -> Option<&'static str> {
    match kind {
        InputKind::Woff | InputKind::Woff2 | InputKind::Collection => Some(if cff { "otf" } else { "ttf" }),
        _ => None,
    }
}

/// The version, metadata and private data of a WOFF or WOFF2 input, which a WOFF or WOFF2
/// output keeps; none for other inputs or when they cannot be read.
pub fn extras(kind: InputKind, bytes: &[u8]) -> glyphcraft_container::Extras {
    let none = glyphcraft_container::Extras::default();
    match kind {
        InputKind::Woff => glyphcraft_container::woff::decode(bytes).map_or(none, |u| glyphcraft_container::Extras {
            version: Some(u.version),
            metadata: u.metadata,
            private: u.private,
        }),
        InputKind::Woff2 => {
            let Ok(dir) = glyphcraft_container::woff2::directory(bytes) else { return none };
            let Ok((metadata, private)) = glyphcraft_container::woff2::extras(bytes, &dir) else { return none };
            glyphcraft_container::Extras { version: Some(dir.version), metadata, private }
        }
        _ => none,
    }
}

/// Writes `bytes` to `path` atomically, creating `outputDir` when it is missing. With
/// `noClobber`, an existing file is refused and left alone. When the write fails, the folders
/// this call created are removed again. Under automation roots `path` must lie in the write
/// root: a derived output beside the input, or the input itself with `inPlace`, is not a
/// parameter the command checks before it runs.
pub fn write_output(path: &Path, bytes: &[u8], req: &OutputRequest) -> Result<()> {
    check_output(path, req)?;
    let created = create_output_dir(req)?;
    let written = glyphcraft_format::write_atomic(path, bytes);
    if written.is_err() {
        remove_created(&created);
    }
    written?;
    Ok(())
}

/// Refuses an output file that is a folder, one outside the write root and, with `noClobber`, one
/// that exists. A command that writes several files asks this about every one of them before it
/// writes the first.
pub fn check_output(path: &Path, req: &OutputRequest) -> Result<()> {
    check_font_output(path, req)?;
    if crate::io::is_folder(path) {
        return Err(EngineError::Io(format!("cannot write {}: it is a folder", path.display())));
    }
    Ok(())
}

/// [`check_output`] for a font that can be a folder (a UFO, a `.glyphspackage`).
pub fn check_font_output(path: &Path, req: &OutputRequest) -> Result<()> {
    check_write(path)?;
    if req.no_clobber && !req.in_place && output::exists(path) {
        return Err(EngineError::Io(format!("{} exists and noClobber is set", path.display())));
    }
    Ok(())
}

/// Runs `write`, which writes several files that belong together. When it fails, the files it wrote,
/// created or removed on the disk are put back as they were and the folders it made are removed; the
/// error names any that could not be, and where its original is ([`glyphcraft_format::rollback`]).
///
/// What stays off the disk ([`output::diverted`]) is not taken back: a file written to a held place,
/// which in the browser is every file, keeps the new content, and what a dry run recorded stays
/// recorded.
pub fn write_together<T>(write: impl FnOnce() -> Result<T>) -> Result<T> {
    undone(glyphcraft_format::rollback::atomic(write))
}

/// Why a save failed ([`save_together`]).
pub(crate) struct FailedSave {
    /// Says also what became of the files that were in place already.
    pub error: EngineError,
    /// The files that could not be put back: what is there can be another program's.
    pub left: Vec<PathBuf>,
}

impl FailedSave {
    /// Those of `targets`, files and folders, that hold none of the files that were left.
    pub fn put_back(&self, targets: &[PathBuf]) -> Vec<PathBuf> {
        let left: Vec<PathBuf> = self.left.iter().map(|path| resolved(path)).collect();
        targets.iter().filter(|target| !left.iter().any(|path| path.starts_with(resolved(target)))).cloned().collect()
    }
}

/// [`write_together`] for the files of one save, whose error also says that those already in place were put back. With
/// `one_file` the save writes a single file, whole or not at all: one that is in place although its write failed, as when
/// only the flush of its folder did, stays, and the error says that it was saved.
pub(crate) fn save_together<T>(one_file: bool, write: impl FnOnce() -> Result<T>) -> std::result::Result<T, FailedSave> {
    if one_file {
        return write().map_err(|error| FailedSave { error, left: Vec::new() });
    }
    let (run, put) = glyphcraft_format::written::collect(|| glyphcraft_format::rollback::atomic(write));
    run.map_err(|(e, left)| {
        let error = if left.is_empty() && !matches!(e, EngineError::Cancelled) && put.files.iter().any(|file| !output::diverted(file)) {
            EngineError::Io(format!("{e}; the files this save had written already were put back as they were"))
        } else {
            naming(e, &left)
        };
        FailedSave { error, left: left.into_iter().map(|left| left.path).collect() }
    })
}

/// Creates the request's `outputDir` when it is missing. Answers the folders this call created,
/// deepest first, for [`remove_created`].
pub fn create_output_dir(req: &OutputRequest) -> Result<Vec<PathBuf>> {
    let Some(dir) = &req.output_dir else { return Ok(Vec::new()) };
    if req.in_place || dir.as_os_str().is_empty() {
        return Ok(Vec::new());
    }
    check_write(dir)?;
    let missing: Vec<PathBuf> = dir.ancestors().take_while(|a| !a.as_os_str().is_empty() && !output::exists(a)).map(Path::to_path_buf).collect();
    if let Err(e) = output::create_dir_all(dir) {
        remove_created(&missing);
        return Err(EngineError::Io(format!("cannot create {}: {e}", dir.display())));
    }
    Ok(missing)
}

/// The key under which two output paths that can name the same file meet: some file systems
/// ignore case.
pub fn same_file_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// What two outputs of one run have in common when they can be one file. With `in_place` each is an
/// input that exists under its own name, so names that differ only in case are two files; names a
/// command makes up are not told apart by case ([`same_file_key`]).
pub fn output_key(out: &Path, in_place: bool) -> PathBuf {
    let place = resolved(out);
    if in_place { place } else { same_file_key(&place).into() }
}

/// Notes `out` among the outputs of a command that names a file after each of its `what`. The
/// reason to refuse it when another of them goes to the same file ([`same_file_key`]).
pub fn claim_output(claimed: &mut HashSet<String>, out: &Path, what: &str) -> std::result::Result<(), String> {
    if claimed.insert(same_file_key(&resolved(out))) {
        return Ok(());
    }
    Err(format!("two {what} would both be written to {} (names that differ only in upper and lower case count as one file)", out.display()))
}

/// `path` made absolute, with its longest existing part canonicalized (links followed) and the
/// rest applied component by component, so that two spellings of one place compare equal.
pub fn resolved(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let parts: Vec<Component<'_>> = abs.components().collect();
    for k in (1..=parts.len()).rev() {
        let head: PathBuf = parts.iter().take(k).collect();
        if let Ok(mut out) = std::fs::canonicalize(&head) {
            for c in parts.iter().skip(k) {
                match c {
                    Component::ParentDir => {
                        out.pop();
                    }
                    Component::CurDir => {}
                    other => out.push(other),
                }
            }
            return out;
        }
    }
    abs
}

/// Removes the folders [`create_output_dir`] created, deepest first, stopping at the first that
/// is not empty or cannot be removed.
pub fn remove_created(dirs: &[PathBuf]) {
    for dir in dirs {
        if output::remove_dir(dir).is_err() {
            break;
        }
    }
}

/// [`crate::file_access::check_write`] as an engine error.
pub fn check_write(path: &Path) -> Result<()> {
    crate::file_access::check_write(path).map_err(|e| EngineError::Io(format!("refusing to write {}: {e}", path.display())))
}

/// An output written to a temporary file beside its target.
// The browser writes no files, so nothing builds one there.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub struct Staged {
    temp: PathBuf,
    /// The file the temporary replaces: the output, or the file it links to.
    target: PathBuf,
    /// A folder (a UFO), which replaces an existing one by being swapped in for it.
    folder: bool,
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
impl Staged {
    /// The temporary file or folder.
    pub fn temp(&self) -> &Path {
        &self.temp
    }
}

/// Writes `bytes` to a new temporary file beside `out` (beside the file it links to, for a
/// link), with the permissions of the file it will replace. Both the file replaced and the
/// temporary must pass the write check before anything is created.
#[cfg(not(target_arch = "wasm32"))]
pub fn stage(out: &Path, bytes: &[u8], n: usize) -> Result<Staged> {
    use std::io::Write as _;
    let io = |path: &Path, e: std::io::Error| EngineError::Io(format!("cannot write {}: {e}", path.display()));
    let target = if out.is_symlink() { std::fs::canonicalize(out).map_err(|e| io(out, e))? } else { out.to_path_buf() };
    if crate::io::is_folder(&target) {
        return Err(EngineError::Io(format!("cannot write {}: it is a folder", target.display())));
    }
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "instance".into());
    let temp = target.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
    // `out` was checked by the caller; a link may lead elsewhere, so check where the write lands.
    check_write(&target)?;
    check_write(&temp)?;
    if output::diverted(&target) {
        output::plan_write(&target, bytes)?;
        return Ok(Staged { temp, target, folder: false });
    }
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp).map_err(|e| io(&temp, e))?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = std::fs::remove_file(&temp);
        return Err(io(&temp, e));
    }
    if let Ok(meta) = std::fs::metadata(&target) {
        let _ = std::fs::set_permissions(&temp, meta.permissions());
    }
    Ok(Staged { temp, target, folder: false })
}

/// Most files one staged folder holds.
#[cfg(not(target_arch = "wasm32"))]
const MAX_FOLDER_FILES: usize = crate::io::MAX_PACKAGE_FILES;

/// Writes `files` (paths relative to the folder, `/`-separated) into a new temporary folder
/// beside `out` (beside the folder it links to, for a link). An existing `out` must be a folder
/// that `is_replaceable` accepts. Both the folder replaced and the temporary must pass the write
/// check before anything is created.
#[cfg(not(target_arch = "wasm32"))]
pub fn stage_folder(
    out: &Path,
    files: &std::collections::BTreeMap<String, Vec<u8>>,
    n: usize,
    is_replaceable: impl Fn(&Path) -> bool,
) -> Result<Staged> {
    let io = |path: &Path, e: std::io::Error| EngineError::Io(format!("cannot write {}: {e}", path.display()));
    let target = if out.is_symlink() { std::fs::canonicalize(out).map_err(|e| io(out, e))? } else { out.to_path_buf() };
    if output::exists(&target) && !(crate::io::is_folder(&target) && is_replaceable(&target)) {
        return Err(EngineError::Io(format!("cannot write {}: something that is not a UFO has that name", target.display())));
    }
    if files.len() > MAX_FOLDER_FILES {
        return Err(EngineError::Io(format!("cannot write {}: more than {MAX_FOLDER_FILES} files", target.display())));
    }
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "instance".into());
    let temp = target.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
    check_write(&target)?;
    check_write(&temp)?;
    if output::diverted(&target) {
        output::plan_folder(&target, files)?;
        return Ok(Staged { temp, target, folder: true });
    }
    std::fs::create_dir(&temp).map_err(|e| io(&temp, e))?;
    let staged = Staged { temp, target, folder: true };
    let written = write_tree(&staged.temp, &staged.target, files);
    match written {
        Ok(()) => Ok(staged),
        Err(e) => {
            discard(std::slice::from_ref(&staged));
            Err(e)
        }
    }
}

/// Writes `files` under `root`, a new folder that stands in for `target` in messages.
#[cfg(not(target_arch = "wasm32"))]
fn write_tree(root: &Path, target: &Path, files: &std::collections::BTreeMap<String, Vec<u8>>) -> Result<()> {
    let io = |path: &Path, e: std::io::Error| EngineError::Io(format!("cannot write {}: {e}", path.display()));
    for (rel, bytes) in files {
        let safe = !rel.is_empty() && !rel.starts_with('/') && !rel.contains('\\') && rel.split('/').all(|s| !s.is_empty() && s != "." && s != "..");
        if !safe {
            return Err(EngineError::Io(format!("cannot write {}: `{rel}` is not a path inside it", target.display())));
        }
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            output::create_dir_all(parent).map_err(|e| io(parent, e))?;
        }
        std::fs::write(&path, bytes).map_err(|e| io(&path, e))?;
    }
    Ok(())
}

/// Moves every staged output into place. If one cannot be moved, the ones after it are discarded and
/// those before it put back as they were ([`write_together`]).
#[cfg(not(target_arch = "wasm32"))]
pub fn commit(staged: &[Staged]) -> Result<()> {
    write_together(|| move_all(staged))
}

/// The error of a failed [`glyphcraft_format::rollback::atomic`] run, naming what was not put back.
fn undone<T>(run: std::result::Result<T, (EngineError, Vec<glyphcraft_format::rollback::Left>)>) -> Result<T> {
    run.map_err(|(e, left)| naming(e, &left))
}

fn naming(e: EngineError, left: &[glyphcraft_format::rollback::Left]) -> EngineError {
    if left.is_empty() { e } else { EngineError::Io(format!("{e}; {}", glyphcraft_format::rollback::names(left))) }
}

#[cfg(not(target_arch = "wasm32"))]
fn move_all(staged: &[Staged]) -> Result<()> {
    if let Some(e) = staged.iter().find_map(|s| output::check_clobber(&s.target).err()) {
        discard(staged);
        return Err(e.into());
    }
    for (i, s) in staged.iter().enumerate() {
        if output::diverted(&s.target) {
            continue;
        }
        if let Err(e) = output::put(&s.temp, &s.target) {
            discard(staged.get(i..).unwrap_or_default());
            return Err(EngineError::Io(format!("cannot write {}: {e}", s.target.display())));
        }
        glyphcraft_format::written::record(&s.target);
    }
    Ok(())
}

/// Removes the temporaries that are still there.
#[cfg(not(target_arch = "wasm32"))]
pub fn discard(staged: &[Staged]) {
    for s in staged {
        if output::diverted(&s.target) {
            output::unplan(&s.target);
        } else if s.folder {
            let _ = std::fs::remove_dir_all(&s.temp);
        } else {
            let _ = std::fs::remove_file(&s.temp);
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub fn stage(out: &Path, _: &[u8], _: usize) -> Result<Staged> {
    Err(EngineError::Unsupported(format!("writing {} in the browser", out.display())))
}

#[cfg(target_arch = "wasm32")]
pub fn commit(_: &[Staged]) -> Result<()> {
    Ok(())
}

#[cfg(target_arch = "wasm32")]
pub fn discard(_: &[Staged]) {}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    /// The error of a failed save says whether what it had written is back, and where the original is of what is not.
    #[test]
    fn a_failed_save_says_what_became_of_its_files() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-save-together-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in")).unwrap();
        let (old, new) = (dir.join("in/old"), dir.join("in/new"));
        std::fs::write(&old, "old").unwrap();
        let stop = || EngineError::Io("the third failed".into());
        let both = || -> Result<()> {
            glyphcraft_format::write_atomic(&old, b"changed")?;
            Ok(glyphcraft_format::write_atomic(&new, b"changed")?)
        };

        let failed = save_together(false, || both().and_then(|()| Err::<(), _>(stop()))).err().unwrap();
        assert!(failed.left.is_empty() && failed.error.to_string().ends_with("put back as they were"), "{}", failed.error);
        assert_eq!(std::fs::read(&old).unwrap(), b"old");
        assert!(!new.exists());

        let nothing = save_together(false, || Err::<(), _>(stop())).err().unwrap();
        assert!(nothing.left.is_empty());
        assert_eq!(nothing.error.to_string(), stop().to_string(), "nothing was written");

        let cancelled = save_together(false, || both().and_then(|()| Err::<(), _>(EngineError::Cancelled))).err().unwrap();
        assert!(cancelled.left.is_empty() && matches!(cancelled.error, EngineError::Cancelled));
        assert_eq!(std::fs::read(&old).unwrap(), b"old");

        // A single file that is in place although its write failed is the save.
        let one = save_together(true, || {
            glyphcraft_format::write_atomic(&new, b"changed")?;
            Err::<(), _>(stop())
        });
        assert_eq!(one.err().unwrap().error.to_string(), stop().to_string());
        assert_eq!(std::fs::read(&new).unwrap(), b"changed");
        std::fs::remove_file(&new).unwrap();

        // Another program writes one of them before the save fails.
        let failed = save_together(false, || {
            both()?;
            std::fs::write(&old, "another program's").unwrap();
            Err::<(), _>(stop())
        })
        .err()
        .unwrap();
        let error = failed.error.to_string();
        assert!(!new.exists(), "{error}");
        assert_eq!(failed.left, [old.clone()]);
        assert_eq!(failed.put_back(&[dir.join("in"), dir.join("other"), old.clone()]), [dir.join("other")]);
        assert_eq!(std::fs::read(&old).unwrap(), b"another program's");
        let kept = std::fs::read_dir(&dir).unwrap().chain(std::fs::read_dir(dir.join("in")).unwrap()).map(|e| e.unwrap().path());
        let kept: Vec<_> = kept.filter(|path| path.extension().is_some_and(|e| e == "old")).collect();
        let [kept] = kept.as_slice() else { panic!("{kept:?}") };
        assert_eq!(std::fs::read(kept).unwrap(), b"old");
        assert!(error.contains("could not be put back") && error.contains(&*kept.to_string_lossy()), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn output_names_and_no_clobber() {
        let input = Path::new("/fonts/A.ttf");
        let plain = OutputRequest::default();
        assert_eq!(output_path(input, &plain, ".subset", None).unwrap(), PathBuf::from("/fonts/A.subset.ttf"));
        assert_eq!(output_path(input, &plain, "", Some("woff2")).unwrap(), PathBuf::from("/fonts/A.woff2"));
        let dir = OutputRequest { output_dir: Some("/out".into()), ..OutputRequest::default() };
        assert_eq!(output_path(input, &dir, "", None).unwrap(), PathBuf::from("/out/A.ttf"));
        assert!(output_path(input, &plain, "", None).is_err(), "a derived name equal to the input is refused");
        let in_place = OutputRequest { in_place: true, ..OutputRequest::default() };
        assert_eq!(output_path(input, &in_place, ".subset", None).unwrap(), input);

        let tmp = std::env::temp_dir().join(format!("glyphcraft-file-io-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let target = tmp.join("B.ttf");
        std::fs::write(&target, b"old").unwrap();
        let keep = OutputRequest { no_clobber: true, ..OutputRequest::default() };
        assert!(write_output(&target, b"new", &keep).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"old", "a refused write changes nothing");
        write_output(&target, b"new", &OutputRequest::default()).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");

        // A write that fails removes the output folders it created, and only those.
        let made = tmp.join("made");
        let req = OutputRequest { output_dir: Some(made.join("deeper")), ..OutputRequest::default() };
        let blocked = made.join("deeper").join("missing").join("C.ttf");
        assert!(write_output(&blocked, b"x", &req).is_err());
        assert!(!made.exists(), "the folders the failed write created are gone");
        assert!(tmp.exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Two spellings of one existing folder that differ only in case are one place, whichever is asked about.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_place_has_the_case_it_is_stored_in() {
        let tmp = std::env::temp_dir().join(format!("glyphcraft-stored-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let stored = tmp.join("Test-Bold.ufo");
        std::fs::create_dir_all(&stored).unwrap();
        let other = tmp.join("TEST-bold.ufo");
        // A disk can also tell the two apart.
        if other.exists() {
            assert_eq!(resolved(&other), resolved(&stored));
            assert!(resolved(&other).ends_with("Test-Bold.ufo"));
            assert!(resolved(&other.join("new/A.glif")).ends_with("Test-Bold.ufo/new/A.glif"));
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn kinds_come_from_content() {
        assert_eq!(detect(b"OTTO\0\0"), InputKind::Cff);
        assert_eq!(detect(b"<?xml version=\"1.0\"?>\n<ttFont sfntVersion=\"OTTO\">"), InputKind::Ttx);
        assert_eq!(detect(b"languagesystem DFLT dflt;"), InputKind::Other);
    }
}
