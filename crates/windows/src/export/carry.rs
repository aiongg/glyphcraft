//! Carrying an export out: every file of it, or none.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use glyphcraft_kit::engine::cmd::file_io::write_together;
use glyphcraft_kit::engine::{EngineError, Session};
use glyphcraft_kit::{Value, json, plain};

use super::choices::Choices;
use super::styles::{key_of, key_of_variable};

/// The start of the name of the folder for the fonts of a collection.
const ASIDE: &str = "glyphcraft-collection-";
/// The formats in the order they are listed in.
const ORDER: [&str; 6] = ["OTF", "TTF", "WOFF2", "WOFF", "OTC", "TTC"];

/// What the button starts.
#[derive(Clone)]
pub struct Job {
    pub what: What,
    pub folder: String,
    pub choices: Choices,
    /// The exported glyphs that have a character but no drawing.
    pub empty: Vec<String>,
}

#[derive(Clone)]
pub enum What {
    Fonts(Fonts),
    /// `file.exportFonts` with everything it needs; the fonts are only installed.
    Install(Value),
    /// One command that writes files, and its parameters.
    Files(&'static str, Value),
}

#[derive(Clone)]
pub struct Fonts {
    pub fixed: Vec<Value>,
    pub variable: Option<Value>,
    pub collection: bool,
    /// The files of each split font go into one.
    pub together: bool,
    /// Whether the static fonts are on the page for the web, and whether the variable ones are.
    pub web: [bool; 2],
    pub name_list: bool,
    pub family: String,
    /// The family and style of each instance, by its place in the font.
    pub names: Vec<String>,
}

/// A row of the result: what was written, and each file of it with its format and size.
pub struct Written {
    pub name: String,
    /// Its key among the words written in their own style.
    pub key: Option<String>,
    pub files: Vec<(String, u64)>,
}

/// Something that was left out, or that is to be known about what was written.
pub struct Said {
    /// The style or file it is about; empty for all of them.
    pub about: String,
    pub glyph: Option<String>,
    pub words: String,
    pub left_out: bool,
}

#[derive(Default)]
pub struct Done {
    pub folder: String,
    pub written: Vec<Written>,
    pub said: Vec<Said>,
    pub empty: Vec<String>,
    /// Every file, with its folder.
    pub paths: Vec<PathBuf>,
}

impl Done {
    pub fn count(&self) -> usize {
        self.written.iter().map(|one| one.files.len()).sum()
    }

    /// Says which glyphs the person left out.
    pub fn without(mut self, glyphs: &BTreeSet<String>) -> Done {
        let left_out = |name: &String| Said { about: String::new(), glyph: Some(name.clone()), words: String::new(), left_out: true };
        self.said.splice(0..0, glyphs.iter().map(left_out));
        self
    }

    fn say(&mut self, about: &str, words: &str) {
        if !self.said.iter().any(|one| one.words == words) {
            self.said.push(Said { about: about.to_owned(), glyph: None, words: words.to_owned(), left_out: false });
        }
    }

    /// Takes the fonts of a reply; without `files` only what is said about them.
    fn fonts(&mut self, reply: &Value, names: &[String], files: bool) {
        for font in list(reply, "fonts") {
            let own: Vec<(String, u64)> = list(font, "files").filter_map(|file| Some((format_of(word(file, "name")?), size_of(file)))).collect();
            let stem = || list(font, "files").next().and_then(|file| word(file, "name")).map(stem_of).unwrap_or_default();
            let (name, key) = if word(font, "tab") == Some("variable") {
                (stem(), key_of_variable(&stem()))
            } else {
                let at = font.get("instanceIndex").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok());
                (at.and_then(|at| names.get(at)).cloned().unwrap_or_else(stem), key_of(at))
            };
            // The font of one palette, and a file of a split font, is a row of its own, named as its files: the style's name alone
            // doesn't tell them apart.
            let (name, key) = match word(font, "palette").or_else(|| word(font, "family")) {
                Some(_) => (stem(), None),
                None => (name, Some(key)),
            };
            for warning in list(font, "warnings").filter_map(Value::as_str) {
                self.say(&name, warning);
            }
            if !files {
                continue;
            }
            self.paths.extend(list(font, "files").filter_map(|file| word(file, "path")).map(PathBuf::from));
            // A style in OTF and in TTF is one row.
            match self.written.iter_mut().find(|one| one.key == key && one.name == name) {
                Some(one) => one.files.extend(own),
                None => self.written.push(Written { name, key, files: own }),
            }
        }
        self.rest(reply);
    }

    fn rest(&mut self, reply: &Value) {
        for warning in list(reply, "warnings").filter_map(Value::as_str) {
            self.say("", warning);
        }
        for skipped in list(reply, "skipped") {
            let glyph = word(skipped, "glyph").map(str::to_owned);
            let about = skipped.as_str().or_else(|| word(skipped, "instance")).unwrap_or_default().to_owned();
            self.said.push(Said { about, glyph, words: word(skipped, "reason").unwrap_or_default().to_owned(), left_out: true });
        }
    }

    fn file(&mut self, path: &Path) {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let size = std::fs::metadata(path).map(|data| data.len()).unwrap_or(0);
        self.written.push(Written { name: stem_of(&name), key: None, files: vec![(format_of(&name), size)] });
        self.paths.push(path.to_owned());
    }
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value.get(key).and_then(Value::as_array).into_iter().flatten()
}

fn word<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn format_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, end)| end.to_uppercase()).unwrap_or_default()
}

fn stem_of(name: &str) -> String {
    let own = name.rsplit(['/', '\\']).next().unwrap_or(name);
    own.rsplit_once('.').map_or(own, |(stem, _)| stem).to_owned()
}

fn size_of(file: &Value) -> u64 {
    file.get("bytes").and_then(Value::as_u64).unwrap_or(0)
}

/// Runs the job. A run that fails leaves the files as they were; the error says so where it could not.
pub fn carry_out(session: &mut Session, job: Job) -> Result<Done, String> {
    let Job { what, folder, choices, empty } = job;
    let mut done = Done { folder: folder.clone(), empty, ..Done::default() };
    match what {
        What::Fonts(fonts) => {
            write_together(|| fonts_into(session, &fonts, &folder, &mut done)).map_err(|e| plain(&e))?;
        }
        What::Install(params) => {
            let reply = session.execute("file.exportFonts", &params).map_err(|e| plain(&e))?;
            done.fonts(&reply, &[], false);
        }
        What::Files(command, params) => {
            let reply = write_together(|| session.execute(command, &params)).map_err(|e| plain(&e))?;
            match reply.get("path").and_then(Value::as_str) {
                Some(path) => done.file(Path::new(path)),
                None => {
                    for file in list(&reply, "files") {
                        let Some(name) = word(file, "name") else { continue };
                        let glyph = word(file, "glyph").unwrap_or(name).to_owned();
                        done.written.push(Written { name: glyph, key: None, files: vec![(format_of(name), size_of(file))] });
                    }
                }
            }
            done.rest(&reply);
        }
    }
    let rank = |format: &str| ORDER.iter().position(|one| *one == format).unwrap_or(ORDER.len());
    done.written.iter_mut().for_each(|one| one.files.sort_by_key(|(format, _)| rank(format)));
    if let Some(warning) = choices.keep(session) {
        done.say("", &warning);
    }
    Ok(done)
}

/// Writes the fonts into `folder`, with what is made besides.
pub fn fonts_into(session: &mut Session, fonts: &Fonts, folder: &str, done: &mut Done) -> Result<(), EngineError> {
    // The single fonts of a collection are written aside and removed again.
    let aside = (fonts.collection || fonts.together).then(aside);
    let result = write_fonts(session, fonts, folder, aside.as_deref(), done);
    if let Some(aside) = &aside {
        let _ = std::fs::remove_dir_all(aside);
    }
    result
}

fn write_fonts(session: &mut Session, fonts: &Fonts, folder: &str, aside: Option<&Path>, done: &mut Done) -> Result<(), EngineError> {
    let mut paged: Vec<String> = Vec::new();
    let mut take = |reply: &Value| {
        for font in list(reply, "fonts") {
            let on = if word(font, "tab") == Some("variable") { fonts.web[1] && !fonts.together } else { fonts.web[0] && aside.is_none() };
            if on {
                paged.extend(list(font, "files").filter_map(|file| word(file, "path")).map(str::to_owned));
            }
        }
    };
    if let Some(aside) = aside {
        if !fonts.fixed.is_empty() {
            let params = json!({ "static": fonts.fixed, "destination": aside, "keptDestination": folder });
            let reply = session.execute("file.exportFonts", &params)?;
            done.fonts(&reply, &fonts.names, false);
            let packed = if fonts.collection {
                let files: Vec<&str> = list(&reply, "fonts").flat_map(|font| list(font, "files")).filter_map(|file| word(file, "path")).collect();
                pack(session, &files, folder, &fonts.family)?
            } else {
                pack_split(session, &reply, folder)?
            };
            packed.iter().for_each(|path| done.file(path));
        }
        if let Some(variable) = fonts.variable.as_ref().filter(|_| fonts.together) {
            let params = json!({ "variable": variable, "destination": aside, "keptDestination": folder });
            let reply = session.execute("file.exportFonts", &params)?;
            done.fonts(&reply, &fonts.names, false);
            pack_split(session, &reply, folder)?.iter().for_each(|path| done.file(path));
        } else if let Some(variable) = &fonts.variable {
            let reply = session.execute("file.exportFonts", &json!({ "variable": variable, "destination": folder }))?;
            done.fonts(&reply, &fonts.names, true);
            take(&reply);
        }
    } else {
        let mut params = json!({ "destination": folder });
        if let Some(params) = params.as_object_mut() {
            if !fonts.fixed.is_empty() {
                params.insert("static".to_owned(), json!(fonts.fixed));
            }
            if let Some(variable) = &fonts.variable {
                params.insert("variable".to_owned(), variable.clone());
            }
        }
        let reply = session.execute("file.exportFonts", &params)?;
        done.fonts(&reply, &fonts.names, true);
        take(&reply);
    }
    if !paged.is_empty() {
        let page = session.execute("file.exportWebPage", &json!({ "files": paged }))?;
        if let Some(path) = word(&page, "path") {
            done.file(Path::new(path));
        }
        done.rest(&page);
    }
    if fonts.name_list {
        let path = Path::new(folder).join(format!("{}.nam", file_stem(&fonts.family)));
        session.execute("font.exportNamelist", &json!({ "path": &path }))?;
        done.file(&path);
    }
    Ok(())
}

/// A folder of its own for files that are not kept.
fn aside() -> PathBuf {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let at = MADE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("{ASIDE}{}-{at}", std::process::id()))
}

/// One collection for the TrueType fonts of `files`, one for the PostScript fonts.
fn pack(session: &mut Session, files: &[&str], folder: &str, family: &str) -> Result<Vec<PathBuf>, EngineError> {
    let mut packed = Vec::new();
    for (end, collection) in [(".ttf", "ttc"), (".otf", "otc")] {
        let fonts: Vec<&&str> = files.iter().filter(|path| path.ends_with(end)).collect();
        if fonts.is_empty() {
            continue;
        }
        let output = Path::new(folder).join(format!("{}.{collection}", file_stem(family)));
        session.execute("collection.pack", &json!({ "fonts": fonts, "output": output }))?;
        packed.push(output);
    }
    Ok(packed)
}

/// One collection for the files of each split font in `reply`, named as its first file and in the same folder.
fn pack_split(session: &mut Session, reply: &Value, folder: &str) -> Result<Vec<PathBuf>, EngineError> {
    let mut sets: Vec<(Value, PathBuf, Vec<&str>)> = Vec::new();
    for font in list(reply, "fonts") {
        for file in list(font, "files") {
            let Some((name, path)) = word(file, "name").zip(word(file, "path")) else { continue };
            let end = if path.ends_with(".ttf") { "ttc" } else { "otc" };
            let of = json!([font.get("instanceIndex"), font.get("setting"), font.get("palette"), end]);
            match sets.iter_mut().find(|set| set.0 == of) {
                Some(set) => set.2.push(path),
                None => sets.push((of, Path::new(folder).join(name).with_extension(end), vec![path])),
            }
        }
    }
    let mut packed = Vec::new();
    for (_, output, fonts) in sets {
        if let Some(folder) = output.parent() {
            // Packing says it when there is no folder.
            let _ = std::fs::create_dir_all(folder);
        }
        session.execute("collection.pack", &json!({ "fonts": fonts, "output": output }))?;
        packed.push(output);
    }
    Ok(packed)
}

fn file_stem(family: &str) -> String {
    family.chars().map(|c| if c.is_alphanumeric() || c == '-' { c } else { '_' }).collect()
}
