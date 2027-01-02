//! The folder form of a native font, made for version control: one file per glyph, texts in real lines, and nothing in
//! the font that looking around in it changes.
//!
//! | File | What it holds |
//! |---|---|
//! | `font.glyphcraft` | everything that is in none of the others, as in a single file, with `"folder": true` at the top |
//! | `order.txt` | the glyph order, a name per line |
//! | `glyphs/*.json` | one glyph each, with all its layers |
//! | `kerning/*.json` | the pairs of one master, a pair per line |
//! | `features/*.fea` | the code of one feature, `@class` or `_prefix` |
//! | `scans/*.json` | what was done in Trace Pages with one page of a scan ([`glyphcraft_model::PageWork`]) |
//! | `notes.md` | the font's note |
//! | `strikes.json` | the bitmap strikes |
//! | `files/` | the files the font holds from a source of another format ([`Font::files`]) |
//! | `images/` | image files the font links to; not read here |
//! | `view.json` | what is no part of the font: open tabs, what is visible, when a glyph was changed last |
//! | `.gitignore` | leaves `view.json` out of Git |
//!
//! `font.glyphcraft` names the files of the kerning and the feature code. A glyph's file has the name [`glyph_files`] gives
//! it, but the reader goes by the name inside. `parts` in `font.glyphcraft` lists the files that are there only in some fonts,
//! so that one that is gone is missed. Every other file is nobody's business here: it is neither read, removed nor written
//! over ([`Texts`]).
//!
//! A disk or Git can spell a name otherwise than the main file, with other capitals or accents: a file is found by either.
//!
//! A string with line breaks is `{"lines": ["…", "…"]}` in the JSON files. A text of its own (`.fea`, `notes.md`) ends in a
//! line break the font does not have. One with carriage returns stays in the JSON, since Git may change those in a text.
//!
//! The functions here work on file contents by relative path; reading and writing the folder is the caller's job.

mod names;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use glyphcraft_geom::parallel::{Failure, map};
use glyphcraft_model::plist::Value as Plist;
use glyphcraft_model::{BitmapStrike, FileStore, Font, Glyph, GlyphTable, KernFirst, KernTable, MAX_GLYPHS, MasterKerning, PageWork};
use serde::de::{DeserializeOwned, Error as _, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use crate::unknown::{self, Budget};
use crate::{FOLDER_KEY, FORMAT, FormatError, HEADER, MAX_BYTES, VERSION, glyph_parts, layout};

pub use names::glyph_files;
use names::{Names, folded, portable};

/// The files of a font's folder: relative path (with `/`) → contents.
pub type Files = BTreeMap<String, Vec<u8>>;

/// The file that makes a folder a font.
pub const MAIN: &str = "font.glyphcraft";
/// The folder for image files that belong to the font.
pub const IMAGES: &str = "images";
/// Written into a new folder, and the user's from then on.
pub const IGNORE: (&str, &str) = (".gitignore", "view.json\n.DS_Store\n.*.craft_tmp\n");
/// Where a font carries the tabs of the window that shows it, in its user data.
pub const TABS_KEY: &str = "com.glyphcraft.tabs";

const ORDER: &str = "order.txt";
const NOTES: &str = "notes.md";
const STRIKES: &str = "strikes.json";
const VIEW: &str = "view.json";
const GLYPHS: &str = "glyphs/";
const KERNING: &str = "kerning/";
const FEATURES: &str = "features/";
const SCANS: &str = "scans/";
const HELD: &str = "files/";

/// The kerning tables, as the model and the files name them.
const TABLES: [&str; 3] = ["ltr", "rtl", "vertical"];
/// The lists of feature code, with what goes before the names of their files.
const SNIPPETS: [(&str, &str); 3] = [("prefixes", "_"), ("classes", "@"), ("features", "")];

/// The key in the main file under which the files stand that a font has only when it has something for them.
pub(crate) const PARTS_KEY: &str = "parts";
/// The key in a file of [`SCANS`] for the id of the page it is about.
const PAGE_KEY: &str = "id";
/// The key of a text in lines.
const LINES: &str = "lines";
/// Largest `font.glyphcraft`: it is made into a tree, which takes many times the memory of its text.
const MAX_MAIN: usize = 128 << 20;
/// Most files one warning names.
const MAX_NAMED: usize = 10;

/// Whether `head`, the first bytes of a file, are those of a font folder's main file.
pub fn is_main(head: &[u8]) -> bool {
    let text: Vec<u8> = head.iter().take(4096).copied().filter(|b| !b.is_ascii_whitespace()).collect();
    let has = |part: &[u8]| text.windows(part.len()).any(|at| at == part);
    has(b"\"format\":\"glyphcraft\"") && has(b"\"folder\":true")
}

/// Whether a file that starts with `head` is a native font in one file.
pub fn is_single(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(head);
    crate::is_compressed(head) || (is_native(text.trim_start_matches('\u{feff}').trim_start()) && !is_main(head))
}

/// Whether text that starts with `{` is a native file: JSON whose first key is a quoted string
/// followed by `:` and which names the `glyphcraft` format near the start.
pub fn is_native(body: &str) -> bool {
    let after = body.trim_start_matches('{').trim_start();
    let json_key = after.starts_with('"')
        && after.split_once('"').and_then(|(_, rest)| rest.split_once('"')).is_some_and(|(_, rest)| rest.trim_start().starts_with(':'));
    json_key && body.get(..body.len().min(4096)).unwrap_or(body).contains("\"glyphcraft\"")
}

/// Whether the file `path` of a font's folder is one the font is read from.
pub fn reads(path: &str) -> bool {
    let one = |folder: &str, ending: &str| {
        path.strip_prefix(folder).and_then(|name| name.strip_suffix(ending)).is_some_and(|stem| !stem.contains('/') && !stem.starts_with('.'))
    };
    let held = || path.strip_prefix(HELD).is_some_and(|rest| rest.split('/').all(|part| !part.starts_with('.')));
    [MAIN, ORDER, NOTES, STRIKES, VIEW].contains(&path)
        || one(GLYPHS, ".json")
        || one(KERNING, ".json")
        || one(SCANS, ".json")
        || one(FEATURES, ".fea")
        || held()
}

/// Whether [`read`] looks into the folder `path` in the font's own.
pub fn reads_in(path: &str) -> bool {
    [GLYPHS, KERNING, FEATURES, SCANS].iter().any(|folder| folder.trim_end_matches('/') == path) || format!("{path}/").starts_with(HELD)
}

/// Whether the file `path`, which is in the folder and which a save has nothing to write to, is one the font no longer has.
/// `texts` tells what is the font's among the kerning and the feature code there: a file the user put beside them stays.
pub fn is_stale(path: &str, texts: &Texts) -> bool {
    reads(path)
        && if path.starts_with(KERNING) || path.starts_with(FEATURES) {
            texts.own.contains(path)
        } else {
            path != MAIN && !texts.unread.contains_key(path)
        }
}

/// The folders of [`Texts`] in a font's.
pub const TEXT_FOLDERS: [&str; 2] = ["kerning", "features"];

/// The folder of the work on pages of scans.
pub const WORK_FOLDER: &str = "scans";

/// What is in the folders of the kerning and the feature code, by path. The names there come from masters and features, and
/// so may those a user gives to files.
#[derive(Default)]
pub struct Texts {
    /// The files the font's main file names, as the disk spells them.
    own: BTreeSet<String>,
    /// All others.
    users: BTreeSet<String>,
    /// The files of [`SCANS`] the font was opened without ([`Texts::with_work`]). They can hold an evening of work, so no save removes one
    /// or writes over it. Each with the id of its page, where that can be read.
    unread: BTreeMap<String, Option<String>>,
}

impl Texts {
    /// Tells apart what is `there`, in [`TEXT_FOLDERS`]. A `main` that cannot be read names none.
    pub fn new(main: &[u8], mut there: BTreeSet<String>) -> Texts {
        let named = main_font(main).map(|font| text_paths(&font)).unwrap_or_default();
        // A file the reader does not take, such as `liga.FEA`, is none of the font's: it would hold code nobody reads.
        let read = Spelled::new(there.iter().map(String::as_str).filter(|path| reads(path)));
        let own: BTreeSet<String> = read.meant(&named).into_values().map(str::to_string).collect();
        there.retain(|path| !own.contains(path));
        Texts { own, users: there, unread: BTreeMap::new() }
    }

    /// Notes which of `files`, those of [`SCANS`], the font is read without: they cannot be read, are of no page the `main` file has, or
    /// hold earlier work on a page than another one.
    pub fn with_work(mut self, main: &[u8], files: &Files) -> Texts {
        let font = main_font(main);
        let pages = font.as_ref().and_then(|font| font.get("scans")?.as_array()).map(Vec::as_slice).unwrap_or_default();
        let ids: HashSet<&str> = pages.iter().filter_map(|page| page.get("id")?.as_str()).collect();
        let Works { bad, earlier, .. } = Works::of(files, |id| ids.contains(id));
        self.unread = bad.into_iter().chain(earlier).map(|path| (path.clone(), page_of(files, &path))).collect();
        self
    }

    /// Names for the files of a save in `folder`.
    fn names(&self, folder: &'static str) -> TextNames<'_> {
        let of = |paths: &'_ BTreeSet<String>| paths.iter().filter_map(|path| path.strip_prefix(folder)).map(str::to_string).collect::<Vec<_>>();
        TextNames { names: Names::beside(of(&self.users).iter().map(String::as_str)), folder, own: Spelled::new(self.own.iter().map(String::as_str)) }
    }
}

/// Names for files of kerning or feature code. None is that of a user's file. One the font has there already keeps the
/// spelling it has on the disk, so that no save is about capitals alone.
struct TextNames<'a> {
    names: Names,
    folder: &'static str,
    own: Spelled<'a>,
}

impl TextNames<'_> {
    fn next(&mut self, prefix: &str, name: &str, ending: &str) -> String {
        let name = self.names.next(prefix, name, ending);
        let there = self.own.find(&format!("{}{name}", self.folder)).and_then(|path| path.strip_prefix(self.folder));
        there.map(str::to_string).unwrap_or(name)
    }
}

/// Files that are there, to be found by the name the font has for them.
struct Spelled<'a> {
    there: HashSet<&'a str>,
    /// By [`folded`] path; `None` where that is the path of several.
    folded: HashMap<String, Option<&'a str>>,
}

impl<'a> Spelled<'a> {
    fn new(there: impl Iterator<Item = &'a str>) -> Spelled<'a> {
        let there: HashSet<&str> = there.collect();
        let mut by_folded = HashMap::with_capacity(there.len());
        for path in &there {
            by_folded.entry(folded(path)).and_modify(|one| *one = None).or_insert(Some(*path));
        }
        Spelled { there, folded: by_folded }
    }

    /// The path of the file that is meant by `path`: that one, or else the only one a disk could take for it.
    fn find(&self, path: &str) -> Option<&'a str> {
        self.there.get(path).copied().or_else(|| self.folded.get(&folded(path)).copied().flatten())
    }

    /// [`Spelled::find`] for all of `paths`. Two different ones never mean the same file: that is the one it is named as, or
    /// the first.
    fn meant(&self, paths: &[String]) -> HashMap<String, &'a str> {
        let mut meant: HashMap<String, &str> = paths.iter().filter_map(|path| Some((path.clone(), *self.there.get(path.as_str())?))).collect();
        let mut taken: HashSet<&str> = meant.values().copied().collect();
        for path in paths {
            if !meant.contains_key(path)
                && let Some(there) = self.find(path).filter(|there| taken.insert(there))
            {
                meant.insert(path.clone(), there);
            }
        }
        meant
    }
}

/// The `font` of the main file `bytes`; `None` when it cannot be read.
fn main_font(bytes: &[u8]) -> Option<Value> {
    let bytes = without_mark(bytes);
    if bytes.len() > MAX_MAIN {
        return None;
    }
    let (header, _) = crate::header(bytes).ok()?;
    serde_json::from_str(header.0.get("font")?.get()).ok().map(joined)
}

/// `bytes` without the mark some editors put before a text.
fn without_mark(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
}

/// The files of kerning and feature code that `font`, the one of a main file, names, each once.
fn text_paths(font: &Value) -> Vec<String> {
    let kerning = TABLES.iter().filter_map(|table| kerning_files(font.get("kerning")?.get(*table)?)).flatten().map(|file| format!("{KERNING}{file}"));
    let lists = SNIPPETS.iter().filter_map(|(list, _)| font.get("features")?.get(*list)?.as_array()).flatten();
    let features = lists.filter(|item| item.get("code").is_none()).filter_map(|item| item.get("file")?.as_str());
    let mut seen = HashSet::new();
    kerning.chain(features.map(|file| format!("{FEATURES}{file}"))).filter(|path| seen.insert(path.clone())).collect()
}

/// The files that stand for `table` in a main file; `None` when it holds the pairs themselves.
fn kerning_files(table: &Value) -> Option<Vec<&str>> {
    table.as_array()?.iter().map(Value::as_str).collect()
}

// ── writing ────────────────────────────────────────────────────────────────────────────────────

fn encode(e: serde_json::Error) -> FormatError {
    FormatError::Encode(e.to_string())
}

/// The files on their way out, within [`MAX_BYTES`] in all, which is what a reader takes.
#[derive(Default)]
struct Out {
    files: Files,
    bytes: usize,
}

impl Out {
    fn put(&mut self, path: String, bytes: Vec<u8>) -> Result<(), FormatError> {
        self.bytes = self.bytes.saturating_add(bytes.len());
        if self.bytes > MAX_BYTES {
            return Err(FormatError::TooLarge(self.bytes));
        }
        match self.files.insert(path, bytes) {
            None => Ok(()),
            Some(_) => Err(FormatError::Encode("two parts of the font have the same file".into())),
        }
    }

    fn json(&mut self, path: String, value: &Value) -> Result<(), FormatError> {
        self.put(path, json_text(value).into_bytes())
    }
}

fn json_text(value: &Value) -> String {
    let mut text = String::new();
    layout::write(&mut text, value, 0);
    text.push('\n');
    text
}

/// Whether `text` comes back as it is from a text file that Git or an editor may have had.
fn is_plain_text(text: &str) -> bool {
    !text.is_empty() && !text.contains('\r') && !text.starts_with('\u{feff}')
}

/// Every file of `font`, which is assumed valid ([`Font::check`]), but for [`IGNORE`]. `texts` is what is in the folder they
/// go to: none takes the place of one of the user's.
pub fn write(font: &Font, texts: &Texts) -> Result<Files, FormatError> {
    let least = glyph_parts::least_size(font);
    if least > MAX_BYTES {
        return Err(FormatError::TooLarge(least));
    }
    let font = &*font.as_file();
    let mut out = Out::default();
    let view = View::of(font);
    if view != View::default() {
        out.json(VIEW.into(), &serde_json::to_value(&view).map_err(encode)?)?;
    }
    // The font without what goes to files of its own.
    let mut bare = font.clone();
    bare.glyphs = GlyphTable::default();
    View::take(&mut bare);
    if is_plain_text(&bare.note) {
        out.put(NOTES.into(), format!("{}\n", std::mem::take(&mut bare.note)).into_bytes())?;
    }
    if !bare.files.is_empty() {
        let (own, other) = portable(&bare.files.0);
        for (path, bytes) in own {
            out.put(format!("{HELD}{path}"), bytes.to_vec())?;
        }
        bare.files = Arc::new(FileStore(other));
    }
    if !bare.bitmap_strikes.is_empty() {
        out.json(STRIKES.into(), &serde_json::to_value(&*std::mem::take(&mut bare.bitmap_strikes)).map_err(encode)?)?;
    }
    write_scans(&mut bare, texts, &mut out)?;
    let optional = |path: &&String| *path == NOTES || *path == STRIKES || path.starts_with(HELD) || path.starts_with(SCANS);
    let parts: Vec<String> = out.files.keys().filter(optional).cloned().collect();
    let kerning = write_kerning(&mut bare, texts.names(KERNING), &mut out)?;
    let mut rest = glyph_parts::rest(&bare)?;
    let header = unknown::take_header(&mut rest);
    let Some(fields) = rest.as_object_mut() else { return Err(FormatError::Encode("the font is no object".into())) };
    fields.remove("glyphs");
    if !kerning.is_empty()
        && let Some(at) = fields.entry("kerning").or_insert_with(|| json!({})).as_object_mut()
    {
        at.extend(kerning);
    }
    if let Some(features) = fields.get_mut("features") {
        write_features(features, texts.names(FEATURES), &mut out)?;
    }
    write_glyphs(font, &mut out)?;
    let main = main_text(&header, parts, rest);
    if main.len() > MAX_MAIN {
        let mb = main.len() >> 20;
        return Err(FormatError::Encode(format!(
            "what the font holds beside its glyphs takes {mb} MB, too much for {MAIN}: save the font as a single file"
        )));
    }
    out.put(MAIN.into(), main.into_bytes())?;
    Ok(out.files)
}

fn main_text(header: &[(String, Value)], parts: Vec<String>, font: Value) -> String {
    let mut text = format!("{{\n  \"format\": \"{FORMAT}\",\n  \"version\": {VERSION},\n  \"{FOLDER_KEY}\": true,\n");
    for (key, value) in header.iter().filter(|(key, _)| !HEADER.contains(&key.as_str())) {
        layout::indent(&mut text, 1);
        layout::key(&mut text, key);
        layout::write(&mut text, &in_lines(value.clone()), 1);
        text.push_str(",\n");
    }
    if !parts.is_empty() {
        layout::indent(&mut text, 1);
        layout::key(&mut text, PARTS_KEY);
        layout::write(&mut text, &parts.into(), 1);
        text.push_str(",\n");
    }
    text.push_str("  \"font\": ");
    layout::write(&mut text, &in_lines(font), 1);
    text.push_str("\n}\n");
    text
}

/// Takes the work on pages of scans out of `font`, into a file for each page.
fn write_scans(font: &mut Font, texts: &Texts, out: &mut Out) -> Result<(), FormatError> {
    if font.scans.iter().all(|page| page.work.is_none()) {
        return Ok(());
    }
    // The work on a page is in one file, however many records the page has.
    font.scans = Arc::new(glyphcraft_model::written_once(&font.scans).map(std::borrow::Cow::into_owned).collect());
    let pages = Arc::make_mut(&mut font.scans);
    let ids: Vec<String> = pages.iter().filter(|page| page.work.is_some()).map(|page| page.id.clone()).collect();
    let files = glyph_files(&ids.iter().map(String::as_str).collect::<Vec<_>>());
    let works = pages.iter_mut().filter_map(|page| page.work.take());
    let taken: HashSet<String> = texts.unread.keys().map(|path| folded(path)).collect();
    for ((id, work), file) in ids.into_iter().zip(works).zip(files) {
        let mut value = serde_json::to_value(&*work).map_err(encode)?;
        if let Some(fields) = value.as_object_mut() {
            fields.insert(PAGE_KEY.into(), id.clone().into());
        }
        // After every file of this page that stays: whoever repairs one of them has not made it the later work.
        let number = |(path, page): (&String, &Option<String>)| match page {
            Some(page) => (*page == id).then(|| file_number(path, &id)),
            None => number_after(path, &file),
        };
        let first = texts.unread.iter().filter_map(number).max().map_or(1, |highest| highest + 1);
        let free = |path: &String| !taken.contains(&folded(path)) && !out.files.contains_key(path);
        let named = |n: u64| if n == 1 { format!("{SCANS}{file}.json") } else { format!("{SCANS}{file}.{n}.json") };
        let path = (first..).map(named).find(free).unwrap_or_default();
        out.json(path, &value)?;
    }
    Ok(())
}

/// The page and the work a file of [`SCANS`] holds.
fn page_work(files: &Files, path: &str) -> Option<(String, PageWork)> {
    let mut value: Value = serde_json::from_str(text(files, path).ok()??).ok()?;
    let Value::String(id) = value.as_object_mut()?.remove(PAGE_KEY)? else { return None };
    let work: PageWork = serde_json::from_value(value).ok()?;
    work.check().is_ok().then_some((id, work))
}

/// The id of the page a file of [`SCANS`] is of, whatever its work is.
fn page_of(files: &Files, path: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text(files, path).ok()??).ok()?;
    Some(value.get(PAGE_KEY)?.as_str()?.to_owned())
}

/// The files of [`SCANS`], told apart.
#[derive(Default)]
struct Works {
    /// By the id of the page.
    work: BTreeMap<String, PageWork>,
    /// Those that cannot be read or are of no page.
    bad: Vec<String>,
    /// Those of a page whose work another file has.
    earlier: Vec<String>,
}

impl Works {
    /// Of two files of one page the one with the higher number counts: a save gives it where it finds a file it cannot read, which somebody
    /// can have repaired since.
    fn of(files: &Files, is_page: impl Fn(&str) -> bool) -> Works {
        let mut out = Works::default();
        let mut of_page: BTreeMap<String, Vec<(u64, &String, PageWork)>> = BTreeMap::new();
        for path in files.keys().filter(|path| path.starts_with(SCANS)) {
            match page_work(files, path).filter(|(id, _)| is_page(id)) {
                Some((id, work)) => {
                    let number = file_number(path, &id);
                    of_page.entry(id).or_default().push((number, path, work));
                }
                None => out.bad.push(path.clone()),
            }
        }
        for (id, mut all) in of_page {
            all.sort_by_key(|(number, ..)| *number);
            if let Some((.., work)) = all.pop() {
                out.work.insert(id, work);
            }
            out.earlier.extend(all.into_iter().map(|(_, path, _)| path.clone()));
        }
        out
    }
}

/// The highest number in the name of a file of [`SCANS`]. A higher one is no number of ours.
const MAX_NUMBER: u64 = 1_000_000;

/// Which of the names [`write_scans`] gives files of the page `id` this one is, from 1; 0 for any other.
fn file_number(path: &str, id: &str) -> u64 {
    let of_name = glyph_files(&[id]).first().and_then(|name| number_after(path, name));
    // A page whose name differs from that of another one in its capitals alone has a longer one.
    let after_any = || path.strip_suffix(".json")?.rsplit_once('.')?.1.parse().ok().filter(|number| *number <= MAX_NUMBER);
    of_name.or_else(after_any).unwrap_or(0)
}

/// The number of a file of the page whose first one is `name`, from 1. `None` for a file of another page.
fn number_after(path: &str, name: &str) -> Option<u64> {
    let (stem, name) = (folded(path.strip_prefix(SCANS)?.strip_suffix(".json")?), folded(name));
    match stem.strip_prefix(name.as_str())? {
        "" => Some(1),
        rest => rest.strip_prefix('.')?.parse().ok().filter(|number| *number <= MAX_NUMBER),
    }
}

/// Puts the work of the files of [`SCANS`] on the pages of `font`. A file that cannot be read keeps no font from opening.
fn read_scans(font: &mut Font, files: &Files, report: &mut Report) {
    let Works { mut work, bad, earlier } = Works::of(files, |id| font.scans.iter().any(|page| page.id == id));
    if !work.is_empty() {
        for page in Arc::make_mut(&mut font.scans) {
            page.work = work.remove(&page.id).map(Arc::new).or_else(|| page.work.take());
        }
    }
    if !earlier.is_empty() {
        report.warnings.push(format!("a later file has the work in Trace Pages on the same page, so these are left out: {}", some_of(&earlier)));
    }
    if !bad.is_empty() {
        report
            .warnings
            .push(format!("what was done in Trace Pages is left out, since these files cannot be read or are of no page here: {}", some_of(&bad)));
    }
}

fn write_glyphs(font: &Font, out: &mut Out) -> Result<(), FormatError> {
    let glyphs = font.glyphs.as_arcs();
    let mut order = String::new();
    for g in glyphs {
        order.push_str(&g.name);
        order.push('\n');
    }
    out.put(ORDER.into(), order.into_bytes())?;
    let texts = map(glyphs, || (), |(), _, g| glyph_text(font, g)).map_err(|failure| match failure {
        Failure::Failed(e) => e,
        Failure::Cancelled => FormatError::Encode("the work was stopped".into()),
        Failure::Panicked { message, .. } => FormatError::Encode(message),
    })?;
    let names: Vec<&str> = glyphs.iter().map(|g| g.name.as_str()).collect();
    for (file, text) in glyph_files(&names).into_iter().zip(texts) {
        out.put(format!("{GLYPHS}{file}.json"), text.into_bytes())?;
    }
    Ok(())
}

fn glyph_text(font: &Font, glyph: &Glyph) -> Result<String, FormatError> {
    let mut value = unknown::to_value(glyph, |g| font.check_glyph(g).is_ok()).map_err(encode)?;
    let drop_info = |holder: &mut Value, key: &str| {
        let Some(holder) = holder.as_object_mut() else { return };
        if let Some(info) = holder.get_mut("info").and_then(Value::as_object_mut)
            && info.remove(key).is_some()
            && info.is_empty()
        {
            holder.remove("info");
        }
    };
    drop_info(&mut value, "last_change");
    for layer in value.get_mut("layers").and_then(Value::as_array_mut).into_iter().flatten() {
        drop_info(layer, "visible");
    }
    let text = json_text(&in_lines(value.clone()));
    // A reader makes no tree of a longer one, and lines need one.
    Ok(if text.len() > unknown::MAX_TREE { json_text(&value) } else { text })
}

/// Moves the pairs of `font` into a file per master; what the main file says of each table: its files, in the table's
/// order.
fn write_kerning(font: &mut Font, mut names: TextNames<'_>, out: &mut Out) -> Result<Map<String, Value>, FormatError> {
    let kerning = Arc::make_mut(&mut font.kerning);
    let tables = [&mut kerning.ltr, &mut kerning.rtl, &mut kerning.vertical].map(|table| KernTable::new(std::mem::take(table).0));
    // In the order of the masters, then those the font does not have.
    let mut masters: Vec<&str> = font.masters.iter().map(|m| m.id.as_str()).collect();
    let mut known: HashSet<&str> = masters.iter().copied().collect();
    masters.extend(tables.iter().flat_map(|table| &table.0).map(|m| m.master.as_str()).filter(|id| known.insert(id)));
    let mut files: HashMap<&str, String> = HashMap::new();
    for id in masters {
        let mut file = Map::new();
        for (key, table) in TABLES.iter().zip(&tables) {
            if let Some(pairs) = table.0.iter().find(|m| m.master == id) {
                file.insert((*key).into(), pair_list(pairs));
            }
        }
        if file.is_empty() {
            continue;
        }
        file.insert("master".into(), id.into());
        let called = font.masters.iter().find(|m| m.id == id).map(|m| m.name.as_str()).filter(|name| !name.is_empty()).unwrap_or(id);
        let name = names.next("", called, ".json");
        out.json(format!("{KERNING}{name}"), &Value::Object(file))?;
        files.insert(id, name);
    }
    let of = |table: &KernTable| table.0.iter().filter_map(|m| files.get(m.master.as_str())).cloned().map(Value::String).collect::<Vec<_>>();
    Ok(TABLES.iter().zip(&tables).filter(|(_, table)| !table.is_empty()).map(|(key, table)| ((*key).to_string(), of(table).into())).collect())
}

/// `["T", "n", -24]` for a pair, and `["T"]` for a first side without one.
fn pair_list(pairs: &MasterKerning) -> Value {
    let mut list = Vec::new();
    for first in &pairs.firsts {
        if first.seconds.is_empty() {
            list.push(json!([first.first]));
        }
        list.extend(first.seconds.iter().map(|(second, value)| json!([first.first, second, value])));
    }
    Value::Array(list)
}

/// Moves the code of `features`, as the font's JSON has it, into files; `file` stands for `code` then.
fn write_features(features: &mut Value, mut names: TextNames<'_>, out: &mut Out) -> Result<(), FormatError> {
    for (list, prefix) in SNIPPETS {
        for item in features.get_mut(list).and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            if item.contains_key("file") || !item.get("code").and_then(Value::as_str).is_some_and(is_plain_text) {
                continue;
            }
            let file = names.next(prefix, item.get("name").and_then(Value::as_str).unwrap_or_default(), ".fea");
            if let Some(Value::String(code)) = item.remove("code") {
                out.put(format!("{FEATURES}{file}"), format!("{code}\n").into_bytes())?;
            }
            item.insert("file".into(), file.into());
        }
    }
    Ok(())
}

/// `value` with every string that has line breaks as [`LINES`]. An object that looks like one is put into one.
fn in_lines(value: Value) -> Value {
    match value {
        Value::String(text) if text.contains('\n') => json!({ LINES: text.split('\n').collect::<Vec<_>>() }),
        Value::Array(items) => Value::Array(items.into_iter().map(in_lines).collect()),
        Value::Object(fields) => {
            let out = Value::Object(fields.into_iter().map(|(key, value)| (key, in_lines(value))).collect());
            if lines_of(&out).is_some_and(|inner| inner.is_object() || is_text_list(inner)) { json!({ LINES: out }) } else { out }
        }
        other => other,
    }
}

/// The value of [`LINES`] in an object that has nothing else.
fn lines_of(value: &Value) -> Option<&Value> {
    value.as_object().filter(|fields| fields.len() == 1)?.get(LINES)
}

fn is_text_list(value: &Value) -> bool {
    value.as_array().is_some_and(|items| items.iter().all(Value::is_string))
}

/// Takes back [`in_lines`].
fn joined(value: Value) -> Value {
    if let Some(inner) = lines_of(&value) {
        if is_text_list(inner) {
            let lines: Vec<&str> = inner.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            return Value::String(lines.join("\n"));
        }
        if let Value::Object(own) = inner {
            return Value::Object(own.clone().into_iter().map(|(key, value)| (key, joined(value))).collect());
        }
    }
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(joined).collect()),
        Value::Object(fields) => Value::Object(fields.into_iter().map(|(key, value)| (key, joined(value))).collect()),
        other => other,
    }
}

/// Every string in the main file `bytes` as the font has it, for one who looks for something in them. `None` when these are
/// the bytes of something else; an error when a part of it cannot be read, since a reader may get by without that part.
pub(crate) fn strings(bytes: &[u8]) -> Option<Result<Vec<String>, FormatError>> {
    let (header, _) = crate::header(without_mark(bytes)).ok().filter(|(header, _)| crate::is_folder_header(header))?;
    let mut strings = Vec::new();
    // One by one, as the reader takes them.
    for (key, value) in &header.0 {
        let mut left = match serde_json::from_str(value.get()) {
            Ok(value) => vec![joined(value)],
            Err(e) => return Some(Err(bad(MAIN, format!("{key}: {e}")))),
        };
        while let Some(value) = left.pop() {
            match value {
                Value::String(text) => strings.push(text),
                Value::Array(items) => left.extend(items),
                Value::Object(fields) => left.extend(fields.into_iter().map(|(_, value)| value)),
                _ => {}
            }
        }
    }
    Some(Ok(strings))
}

// ── what is no part of the font ────────────────────────────────────────────────────────────────

/// `view.json`. Without it, as in a fresh clone, the font opens as one that was never looked at.
#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct View {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    display_strings: Vec<String>,
    /// What the user data holds under [`TABS_KEY`].
    #[serde(skip_serializing_if = "Option::is_none")]
    tabs: Option<String>,
    /// The ids of the visible masters.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    masters: Vec<String>,
    /// The places of the hidden instances, which need not have ids.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    hidden_instances: Vec<usize>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    glyphs: BTreeMap<String, GlyphView>,
}

#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct GlyphView {
    #[serde(skip_serializing_if = "Option::is_none")]
    last_change: Option<String>,
    /// The ids of the visible layers.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    layers: Vec<String>,
}

impl View {
    fn of(font: &Font) -> View {
        let glyph = |g: &Glyph| GlyphView {
            last_change: g.info.last_change.clone(),
            layers: g.layers.iter().filter(|l| l.info.visible).map(|l| l.id.clone()).collect(),
        };
        View {
            display_strings: font.display_strings.to_vec(),
            tabs: font.info.user_data.get(TABS_KEY).and_then(tabs_text).map(str::to_string),
            masters: font.masters.iter().filter(|m| m.visible).map(|m| m.id.clone()).collect(),
            hidden_instances: font.instances.iter().enumerate().filter(|(_, i)| !i.visible).map(|(at, _)| at).collect(),
            glyphs: font.glyphs.iter().map(|g| (g.name.clone(), glyph(g))).filter(|(_, view)| *view != GlyphView::default()).collect(),
        }
    }

    /// Takes what [`View::of`] has out of `font`, whose glyphs are elsewhere.
    fn take(font: &mut Font) {
        font.display_strings = Arc::default();
        if font.info.user_data.get(TABS_KEY).and_then(tabs_text).is_some() {
            Arc::make_mut(&mut font.info).user_data.0.entries.retain(|(key, _)| key.as_str() != TABS_KEY);
        }
        if font.masters.iter().any(|m| m.visible) {
            Arc::make_mut(&mut font.masters).iter_mut().for_each(|m| m.visible = false);
        }
        if font.instances.iter().any(|i| !i.visible) {
            Arc::make_mut(&mut font.instances).iter_mut().for_each(|i| i.visible = true);
        }
    }

    /// Puts it into `font`, whose glyphs are elsewhere.
    fn apply(&self, font: &mut Font) {
        if !self.display_strings.is_empty() {
            font.display_strings = Arc::new(self.display_strings.clone());
        }
        if let Some(tabs) = &self.tabs {
            Arc::make_mut(&mut font.info).user_data.0.insert(TABS_KEY, Plist::String(tabs.as_str().into()));
        }
        let visible: HashSet<&str> = self.masters.iter().map(String::as_str).collect();
        if !visible.is_empty() {
            Arc::make_mut(&mut font.masters).iter_mut().filter(|m| visible.contains(m.id.as_str())).for_each(|m| m.visible = true);
        }
        for at in &self.hidden_instances {
            if let Some(instance) = Arc::make_mut(&mut font.instances).get_mut(*at) {
                instance.visible = false;
            }
        }
    }

    fn apply_to(&self, glyph: &mut Glyph) {
        let Some(view) = self.glyphs.get(&glyph.name) else { return };
        if view.last_change.is_some() {
            glyph.info.last_change.clone_from(&view.last_change);
        }
        for layer in glyph.layers.iter_mut().filter(|l| view.layers.contains(&l.id)) {
            layer.info.visible = true;
        }
    }
}

/// The tabs, when they are the text the window writes.
fn tabs_text(value: &Plist) -> Option<&str> {
    match value {
        Plist::String(text) => Some(text.as_str()),
        _ => None,
    }
}

// ── reading ────────────────────────────────────────────────────────────────────────────────────

fn bad(file: &str, why: impl fmt::Display) -> FormatError {
    FormatError::Part { file: file.to_string(), why: why.to_string() }
}

/// [`bad`] for the JSON `text`, which may be one Git left with both sides of a conflict.
fn bad_json(file: &str, text: &str, e: &serde_json::Error) -> FormatError {
    if text.lines().any(|line| line.starts_with("<<<<<<< ")) { bad(file, "it has the marks of a merge conflict") } else { bad(file, e) }
}

fn text<'a>(files: &'a Files, file: &str) -> Result<Option<&'a str>, FormatError> {
    let Some(bytes) = files.get(file) else { return Ok(None) };
    let text = std::str::from_utf8(bytes).map_err(|_| bad(file, "it is not UTF-8 text"))?;
    Ok(Some(text.strip_prefix('\u{feff}').unwrap_or(text)))
}

/// The font's text in a file that holds nothing else ([`is_plain_text`]).
fn plain_text(files: &Files, file: &str) -> Result<Option<String>, FormatError> {
    let Some(text) = text(files, file)? else { return Ok(None) };
    let text = if text.contains('\r') { text.replace("\r\n", "\n") } else { text.to_string() };
    Ok(Some(text.strip_suffix('\n').map(str::to_string).unwrap_or(text)))
}

/// Reads the JSON of a part without a place for keys this build does not know, and adds those to `lost`.
fn part<T: DeserializeOwned>(file: &str, json: &str, lost: &mut Vec<String>) -> Result<T, FormatError> {
    let mut d = serde_json::Deserializer::from_str(json);
    let mut skipped = 0usize;
    let read = serde_ignored::deserialize(&mut d, |path| {
        skipped = skipped.saturating_add(1);
        if skipped <= MAX_NAMED {
            lost.push(format!("{file}: {path}"));
        }
    });
    read.and_then(|item| d.end().map(|()| item)).map_err(|e| bad_json(file, json, &e))
}

/// What a person should know of the reading.
#[derive(Default)]
struct Report {
    warnings: Vec<String>,
    /// Keys that this build does not know and cannot keep.
    lost: Vec<String>,
    /// What the font should have and the folder has not.
    missing: Vec<String>,
}

/// The first of `names`, and how many more there are.
fn some_of(names: &[String]) -> String {
    let named = names.iter().take(MAX_NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(MAX_NAMED) {
        0 => named,
        more => format!("{named} and {more} more"),
    }
}

/// The start of the name of a glyph, for a warning.
fn short(name: &str) -> String {
    format!("`{}`", name.chars().take(60).collect::<String>())
}

/// The font of a folder's `files` (those [`reads`] answers yes to), and what a person should know of the reading. With
/// `newer`, a folder of a newer version is read as far as this build understands it, and its version given; such a font must
/// not be written over it.
pub fn read(files: &Files, newer: bool) -> Result<(Font, Vec<String>, Option<u32>), FormatError> {
    let main = text(files, MAIN)?.ok_or_else(|| FormatError::NotGlyphcraft(format!("the folder has no {MAIN}")))?;
    if main.len() > MAX_MAIN {
        return Err(bad(MAIN, format!("it takes {} MB, and at most {} MB are possible", main.len() >> 20, MAX_MAIN >> 20)));
    }
    let (header, version) = crate::header(main.as_bytes()).map_err(|e| match e {
        FormatError::NotGlyphcraft(_) if main.contains("\n<<<<<<< ") => bad(MAIN, "it has the marks of a merge conflict"),
        e => e,
    })?;
    if !crate::is_folder_header(&header) {
        return Err(FormatError::NotGlyphcraft(format!("{MAIN} is a font of its own, not the main file of a folder")));
    }
    let too_new = || FormatError::TooNew { found: version, supported: VERSION };
    if version > VERSION && !newer {
        return Err(too_new());
    }
    let (font, warnings) = read_parts(files, header).map_err(|e| if version > VERSION { too_new() } else { e })?;
    Ok((font, warnings, (version > VERSION).then_some(version)))
}

fn read_parts(files: &Files, mut header: crate::FileIn<'_>) -> Result<(Font, Vec<String>), FormatError> {
    let mut report = Report::default();
    let texts = files.keys().map(String::as_str).filter(|path| path.starts_with(KERNING) || path.starts_with(FEATURES));
    let spelled = Spelled::new(texts.clone());
    let raw = header.0.remove("font").ok_or_else(|| bad(MAIN, "it has no `font`"))?.get();
    let mut rest = joined(serde_json::from_str(raw).map_err(|e| bad_json(MAIN, raw, &e))?);
    let named = text_paths(&rest);
    let meant = spelled.meant(&named);
    report.missing.extend(named.into_iter().filter(|path| !meant.contains_key(path)));
    let fields = rest.as_object_mut().ok_or_else(|| bad(MAIN, "its `font` is not an object"))?;
    fields.insert("glyphs".into(), json!([]));
    if let Some(features) = fields.get_mut("features") {
        read_features(features, files, &meant)?;
    }
    let kerning = take_kerning_files(fields);
    let budget = Budget::new();
    let parsed = unknown::parse::<Font>(&rest.to_string(), &budget).map_err(|e| bad(MAIN, e))?;
    drop(rest);
    let mut font = parsed.item;
    report.lost.extend(parsed.lost);
    for (key, value) in header.0.iter().filter(|(key, _)| !HEADER.contains(&key.as_str())) {
        if value.get().len() > unknown::MAX_TREE {
            report.lost.push(key.clone());
            continue;
        }
        let value = joined(serde_json::from_str(value.get()).map_err(|e| bad_json(MAIN, value.get(), &e))?);
        unknown::keep_header(Arc::make_mut(&mut font.extra), key, value).map_err(|e| bad(MAIN, e))?;
    }
    read_kerning(&mut font, &kerning, files, &meant, &mut report.lost)?;
    if let Some(note) = plain_text(files, NOTES)?.filter(|note| !note.is_empty()) {
        font.note = note;
    }
    if let Some(json) = text(files, STRIKES)? {
        font.bitmap_strikes = Arc::new(part::<Vec<BitmapStrike>>(STRIKES, json, &mut report.lost)?);
    }
    report.warnings.extend(crate::work_lost(font.take_damaged_work().len()));
    read_scans(&mut font, files, &mut report);
    font.share_work();
    let held: Vec<_> = files.iter().filter_map(|(path, bytes)| Some((path.strip_prefix(HELD)?, bytes))).collect();
    if !held.is_empty() {
        Arc::make_mut(&mut font.files).0.extend(held.into_iter().map(|(path, bytes)| (path.to_string(), Arc::from(bytes.as_slice()))));
    }
    let parts = header.0.get(PARTS_KEY).and_then(|value| serde_json::from_str::<Vec<String>>(value.get()).ok()).unwrap_or_default();
    let held = Spelled::new(files.keys().map(String::as_str).filter(|path| path.starts_with(HELD)));
    report.missing.extend(parts.into_iter().filter(|path| !files.contains_key(path) && held.find(path).is_none()));
    let used: HashSet<&str> = meant.into_values().collect();
    let unused = unused_texts(&font, files, texts.filter(|path| !used.contains(path)));
    if !unused.is_empty() {
        report.warnings.push(format!("the font does not use these files, since {MAIN} does not name them: {}", some_of(&unused)));
    }
    let view = match text(files, VIEW).map(|text| text.map(serde_json::from_str::<View>)) {
        Ok(None) => View::default(),
        Ok(Some(Ok(view))) => view,
        // It is no part of the font.
        Ok(Some(Err(_))) | Err(_) => {
            report.warnings.push(format!("{VIEW} cannot be read: open tabs and what was visible are forgotten"));
            View::default()
        }
    };
    view.apply(&mut font);
    font.glyphs = GlyphTable::from_glyphs(read_glyphs(files, &view, &budget, &mut report)?);
    let Report { mut warnings, lost, missing } = report;
    if !missing.is_empty() {
        warnings.push(format!("the folder is not complete, and what these files hold is missing: {}", some_of(&missing)));
    }
    warnings.extend(unknown::lost_lines(lost));
    font.check()?;
    Ok((font, warnings))
}

/// Those of `others`, files of kerning and feature code that the main file does not name, that no code includes either: a
/// merge or a hand brought them in.
fn unused_texts<'f>(font: &Font, files: &'f Files, others: impl Iterator<Item = &'f str>) -> Vec<String> {
    let mut others: BTreeMap<&str, &str> = others.map(|path| (path.strip_prefix(FEATURES).unwrap_or(path), path)).collect();
    let spelled = Spelled::new(others.keys().copied());
    let lists = [&font.features.prefixes, &font.features.classes, &font.features.features];
    let mut code: Vec<&str> = lists.into_iter().flatten().map(|item| item.code.as_str()).collect();
    while let Some(text) = code.pop().filter(|_| !others.is_empty()) {
        // Each file leaves the list when it is found, and so is read once.
        let included = included_names(text).filter_map(|name| others.remove(spelled.find(name)?)).filter_map(|path| files.get(path));
        code.extend(included.filter_map(|bytes| std::str::from_utf8(bytes).ok()));
    }
    others.into_values().map(str::to_string).collect()
}

/// The names of the files that the feature code `code` includes, without their folders.
fn included_names(code: &str) -> impl Iterator<Item = &str> {
    let statements = code.split(')').filter_map(|part| part.rsplit_once('('));
    let paths = statements.filter(|(before, _)| before.trim_end().ends_with("include")).map(|(_, path)| path.trim());
    paths.filter_map(|path| path.rsplit(['/', '\\']).next())
}

/// Puts the code back where a single file has it. `meant` has the files that are there, by the path the main file means.
fn read_features(features: &mut Value, files: &Files, meant: &HashMap<String, &str>) -> Result<(), FormatError> {
    for (list, _) in SNIPPETS {
        for item in features.get_mut(list).and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            if item.contains_key("code") {
                continue;
            }
            let Some(Value::String(file)) = item.remove("file") else { continue };
            let there = meant.get(&format!("{FEATURES}{file}"));
            let code = there.map(|there| plain_text(files, there)).transpose()?.flatten();
            item.insert("code".into(), code.unwrap_or_default().into());
        }
    }
    Ok(())
}

/// Takes the names of the kerning files out of the font's JSON, by table.
fn take_kerning_files(fields: &mut Map<String, Value>) -> [Vec<String>; 3] {
    let Some(kerning) = fields.get_mut("kerning").and_then(Value::as_object_mut) else { return Default::default() };
    TABLES.map(|table| {
        let files: Option<Vec<String>> = kerning.get(table).and_then(kerning_files).map(|files| files.into_iter().map(str::to_string).collect());
        if files.is_some() {
            kerning.remove(table);
        }
        files.unwrap_or_default()
    })
}

/// A file of [`KERNING`].
#[derive(Deserialize)]
struct KerningFile {
    master: String,
    ltr: Option<Vec<Pair>>,
    rtl: Option<Vec<Pair>>,
    vertical: Option<Vec<Pair>>,
}

/// An item of [`pair_list`].
struct Pair(String, Option<(String, f64)>);

impl<'de> Deserialize<'de> for Pair {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Pair, D::Error> {
        struct Parts;
        impl<'de> Visitor<'de> for Parts {
            type Value = Pair;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a pair: two sides and a number")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Pair, A::Error> {
                let first = seq.next_element()?.ok_or_else(|| A::Error::invalid_length(0, &self))?;
                let Some(second) = seq.next_element()? else { return Ok(Pair(first, None)) };
                let value = seq.next_element()?.ok_or_else(|| A::Error::invalid_length(2, &self))?;
                if seq.next_element::<IgnoredAny>()?.is_some() {
                    return Err(A::Error::invalid_length(4, &self));
                }
                Ok(Pair(first, Some((second, value))))
            }
        }
        d.deserialize_seq(Parts)
    }
}

fn read_kerning(
    font: &mut Font,
    named: &[Vec<String>; 3],
    files: &Files,
    meant: &HashMap<String, &str>,
    lost: &mut Vec<String>,
) -> Result<(), FormatError> {
    let mut read: HashMap<&str, KerningFile> = HashMap::new();
    let mut seen = HashSet::new();
    for name in named.iter().flatten().filter(|name| seen.insert(name.as_str())) {
        let Some(there) = meant.get(&format!("{KERNING}{name}")) else { continue };
        if let Some(json) = text(files, there)? {
            read.insert(name, part(there, json, lost)?);
        }
    }
    let kerning = Arc::make_mut(&mut font.kerning);
    let tables = [&mut kerning.ltr, &mut kerning.rtl, &mut kerning.vertical];
    let take: [fn(&mut KerningFile) -> Option<Vec<Pair>>; 3] = [|f| f.ltr.take(), |f| f.rtl.take(), |f| f.vertical.take()];
    for ((table, take), named) in tables.into_iter().zip(take).zip(named) {
        let mut entries = std::mem::take(table).0;
        for name in named {
            let Some(file) = read.get_mut(name.as_str()) else { continue };
            let Some(pairs) = take(file) else { continue };
            let mut firsts: Vec<KernFirst> = Vec::new();
            for Pair(first, second) in pairs {
                match firsts.last_mut().filter(|last| last.first == first) {
                    Some(last) => last.seconds.extend(second),
                    None => firsts.push(KernFirst { first, seconds: second.into_iter().collect() }),
                }
            }
            entries.push(MasterKerning { master: file.master.clone(), firsts });
        }
        *table = KernTable::new(entries);
    }
    Ok(())
}

/// The glyphs in their order: as [`ORDER`] says, then those it leaves out, by file. A save that was stopped before it removed
/// the files the font no longer has leaves such glyphs, and glyphs that are in two files.
fn read_glyphs(files: &Files, view: &View, budget: &Budget, report: &mut Report) -> Result<Vec<Arc<Glyph>>, FormatError> {
    let paths: Vec<&String> = files.keys().filter(|path| path.starts_with(GLYPHS)).collect();
    if paths.len() > MAX_GLYPHS {
        return Err(FormatError::Invalid(glyphcraft_model::ModelError::TooManyGlyphs));
    }
    let read = map(
        &paths,
        || (),
        |(), _, path| {
            let json = text(files, path)?.unwrap_or_default();
            let mut parsed = glyph(json, budget).map_err(|e| bad_json(path, json, &e))?;
            view.apply_to(&mut parsed.item);
            Ok((Arc::new(parsed.item), parsed.lost))
        },
    );
    let read = read.map_err(|failure| match failure {
        Failure::Failed(e) => e,
        Failure::Cancelled => FormatError::Io("the work was stopped".into()),
        Failure::Panicked { message, .. } => FormatError::Io(message),
    })?;
    let mut seen = HashSet::new();
    let order = text(files, ORDER)?;
    let order: Option<Vec<&str>> = order.map(|order| order.lines().filter(|name| !name.trim().is_empty() && seen.insert(*name)).collect());
    let mut glyphs: Vec<Option<Arc<Glyph>>> = Vec::with_capacity(read.len());
    let mut places: HashMap<String, usize> = HashMap::with_capacity(read.len());
    // By name, the places of those that are in several files.
    let mut several: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, (glyph, keys)) in read.into_iter().enumerate() {
        report.lost.extend(keys.into_iter().map(|key| format!("glyphs.*.{key}")));
        if let Some(first) = places.get(&glyph.name) {
            several.entry(glyph.name.clone()).or_insert_with(|| vec![*first]).push(at);
        } else {
            places.insert(glyph.name.clone(), at);
        }
        glyphs.push(Some(glyph));
    }
    if !several.is_empty() {
        for (name, at) in own_files(&paths, &places, order.as_deref(), &several)? {
            for other in several.get(name).into_iter().flatten().filter(|other| **other != at) {
                glyphs.get_mut(*other).and_then(Option::take);
                let (own, other) = (paths.get(at).map_or("", |p| p.as_str()), paths.get(*other).map_or("", |p| p.as_str()));
                report.warnings.push(format!("the glyph {} is in two files: {own} is used and {other} is not", short(name)));
            }
            places.insert(name.to_string(), at);
        }
    }
    let mut ordered = Vec::with_capacity(glyphs.len());
    match &order {
        None => report.missing.push(ORDER.into()),
        Some(order) => {
            for name in order {
                match places.get(*name).and_then(|at| glyphs.get_mut(*at)).and_then(Option::take) {
                    Some(glyph) => ordered.push(glyph),
                    None => report.missing.push(format!("the glyph {}", short(name))),
                }
            }
        }
    }
    let rest: Vec<Arc<Glyph>> = glyphs.into_iter().flatten().collect();
    if order.is_some() && !rest.is_empty() {
        let names: Vec<String> = rest.iter().map(|glyph| short(&glyph.name)).collect();
        report.warnings.push(format!("{ORDER} does not name these glyphs, so they come last: {}", some_of(&names)));
    }
    ordered.extend(rest);
    Ok(ordered)
}

/// For each of the glyphs that are in `several` files, the place of the file a save gives it. `paths` are all files, `places`
/// those of every glyph.
fn own_files<'g>(
    paths: &[&String],
    places: &HashMap<String, usize>,
    order: Option<&[&str]>,
    several: &'g BTreeMap<String, Vec<usize>>,
) -> Result<Vec<(&'g str, usize)>, FormatError> {
    // The other glyphs count for a name, those the font no longer has do not.
    let mut names: BTreeSet<&str> = match order {
        Some(order) => order.iter().copied().filter(|name| places.contains_key(*name)).collect(),
        None => places.keys().map(String::as_str).collect(),
    };
    names.extend(several.keys().map(String::as_str));
    let names: Vec<&str> = names.into_iter().collect();
    let files: HashMap<&str, String> = names.iter().copied().zip(glyph_files(&names)).collect();
    let mut own = Vec::with_capacity(several.len());
    for (name, at) in several {
        let path = files.get(name.as_str()).map(|file| format!("{GLYPHS}{file}.json"));
        let path_at = |at: usize| paths.get(at).map_or("", |p| p.as_str());
        let exact = at.iter().copied().find(|at| Some(path_at(*at)) == path.as_deref());
        // A disk or Git may have spelled it otherwise.
        let alike = || at.iter().copied().find(|at| Some(folded(path_at(*at))) == path.as_deref().map(folded));
        match exact.or_else(alike) {
            Some(at) => own.push((name.as_str(), at)),
            None => {
                let (one, two) = (at.first().map_or("", |at| path_at(*at)), at.get(1).map_or("", |at| path_at(*at)));
                return Err(bad(two, format!("it holds the glyph {}, and so does {one}", short(name))));
            }
        }
    }
    Ok(own)
}

fn glyph(json: &str, budget: &Budget) -> Result<unknown::Parsed<Glyph>, serde_json::Error> {
    if json.len() > unknown::MAX_TREE || !json.contains("\"lines\"") {
        return unknown::parse(json, budget);
    }
    let whole = {
        let _alone = budget.alone(json.len());
        joined(serde_json::from_str(json)?).to_string()
    };
    unknown::parse(&whole, budget)
}

#[cfg(test)]
#[path = "folder/tests.rs"]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests;
