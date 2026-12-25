//! A text from a file (From File… in the list of the texts). The side of the window keeps the path and reads the file
//! again when the window opens, and whenever one picks the file in the list.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use glyphcraft_engine::file_access::{self, Scope};
use serde_json::{Value, json};

use super::page::MAX_BLOCKS;
use super::texts::MAX_TEXT;
use crate::places::PlaceCx;
use crate::places::compare::DISK;
use crate::places::frame::work;
use crate::places::release::work::Running;

/// The endings of the files the window of the system offers.
pub const ENDINGS: [&str; 3] = ["txt", "text", "md"];
/// The most bytes of a file, and of its path as it is kept: the state of a place has room for 8 KB.
const MAX_FILE: usize = 1 << 20;
const MAX_PATH: usize = 4_096;

/// What came of reading a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Landed {
    /// Its text is there. `picked`: it is the file one just chose. Without `whole` only the beginning shows.
    There { picked: bool, whole: bool },
    /// The file one just chose cannot be taken, for this reason: what was there stays.
    Refused(String),
    /// The file of this name, whose text was to show again, cannot be read any more.
    Lost(String),
}

/// What the page takes of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contents {
    pub text: String,
    /// Nothing of it was left out.
    pub whole: bool,
}

/// A file to be read.
#[derive(Clone, Debug)]
struct Due {
    path: PathBuf,
    /// The scope of whoever chose it.
    scope: Scope,
    /// It takes the place of the file that is there, once its text is.
    picked: bool,
}

/// The file one chose last. It is read beside the window's work, for whoever chose it.
#[derive(Default)]
pub struct TextFile {
    path: Option<PathBuf>,
    scope: Scope,
    /// Its text as it was read last.
    read: Option<Contents>,
    due: Option<Due>,
    job: Option<(Due, Running<Result<Contents, String>>)>,
}

impl TextFile {
    /// Somebody chose the file at `path`.
    pub fn choose(&mut self, path: PathBuf) {
        self.job = None;
        self.due = Some(Due { path, scope: file_access::scope(), picked: true });
    }

    /// Takes the file at `path` from what is kept. It is the person's, whoever has it shown, but a request that may read it
    /// itself does.
    pub fn keep(&mut self, path: PathBuf) {
        let own = file_access::current().is_some() && file_access::check_read(&path).is_ok();
        self.scope = if own { file_access::scope() } else { Scope::PERSON };
        (self.path, self.read) = (Some(path), None);
        self.again();
    }

    /// The file is to be read again; until then its text stays.
    pub fn again(&mut self) {
        self.job = None;
        self.due = self.path.clone().map(|path| Due { path, scope: self.scope.clone(), picked: false });
    }

    /// Another text was chosen since: a file that is still being read does not take its place.
    pub fn let_go(&mut self) {
        let picked = |due: &Due| due.picked;
        if self.due.as_ref().or(self.job.as_ref().map(|(due, _)| due)).is_some_and(picked) {
            self.stay();
        }
    }

    /// The file of before stays, and is read if that was not done.
    fn stay(&mut self) {
        (self.due, self.job) = (None, None);
        if self.read.is_none() {
            self.again();
        }
    }

    /// Reads the file at `path` until what is given back is called with its text.
    #[cfg(test)]
    pub fn choose_slowly(&mut self, path: &str) -> impl FnOnce(Result<Contents, String>) + use<> {
        let (running, land) = Running::held();
        self.job = Some((Due { path: path.into(), scope: Scope::PERSON, picked: true }, running));
        land
    }

    /// Goes on with the reading; `shows`: the page is to have the text of the file. A file of the person's waits while a
    /// request confined to folders acted last: it is read once the person did something.
    pub fn step(&mut self, shows: bool, cx: &mut PlaceCx<'_>) -> Option<Landed> {
        if let Some((due, running)) = self.job.take() {
            let Some(out) = running.take() else {
                self.job = Some((due, running));
                return None;
            };
            return Some(self.land(due, out.and_then(|read| read)));
        }
        let due = self.due.take_if(|due| (shows || due.picked) && (due.scope.is_request() || file_access::current().is_none()))?;
        let path = due.path.clone();
        match due.scope.run(|| Running::start(cx, "read text", move |_, _| read(&path))) {
            Some(running) => self.job = Some((due, running)),
            None => self.due = Some(due),
        }
        None
    }

    fn land(&mut self, due: Due, out: Result<Contents, String>) -> Landed {
        let picked = due.picked;
        match out {
            Ok(contents) => {
                let whole = contents.whole;
                (self.path, self.scope, self.read) = (Some(due.path), due.scope, Some(contents));
                Landed::There { picked, whole }
            }
            Err(why) if picked => {
                self.stay();
                Landed::Refused(why)
            }
            Err(_) => {
                self.read = None;
                Landed::Lost(name(&due.path))
            }
        }
    }

    pub fn text(&self) -> Option<&str> {
        self.read.as_ref().map(|contents| contents.text.as_str())
    }

    pub fn name(&self) -> Option<String> {
        self.path.as_deref().map(name)
    }

    /// The path, as this computer keeps it.
    pub fn kept(&self) -> Value {
        json!(self.path.as_deref().and_then(Path::to_str))
    }
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy()).into_owned()
}

/// `text` as the path of a file.
pub fn path(text: &str) -> Result<PathBuf, String> {
    if !DISK {
        return Err("there are no files to open here".into());
    }
    let path = PathBuf::from(text);
    if work::written(text) > MAX_PATH || !path.is_absolute() {
        return Err(format!("`path` must be the whole path of a file, at most {MAX_PATH} bytes long"));
    }
    Ok(path)
}

/// The text of the file at `path`, as far as a page takes it.
pub fn read(path: &Path) -> Result<Contents, String> {
    file_access::check_read(path)?;
    let bad = |why: &str| format!("{}: {why}", name(path));
    // Reading a pipe would wait for whoever writes into it.
    if path.exists() && !path.is_file() {
        return Err(bad("this is not a file"));
    }
    let mut bytes = Vec::new();
    let most = u64::try_from(MAX_FILE).unwrap_or(u64::MAX).saturating_add(1);
    file_access::open(path).and_then(|file| file.take(most).read_to_end(&mut bytes)).map_err(|e| bad(&e.to_string()))?;
    if bytes.len() > MAX_FILE {
        return Err(bad("the file is larger than 1 MB"));
    }
    let text = decoded(&bytes).ok_or_else(|| bad("this is not a plain text file in UTF-8 or UTF-16"))?;
    let contents = plain(&text);
    if contents.text.is_empty() { Err(bad("the file has no text in it")) } else { Ok(contents) }
}

/// `bytes` as text: UTF-8, or UTF-16 with a byte order mark. `None` for anything else.
fn decoded(bytes: &[u8]) -> Option<String> {
    let text = if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        String::from_utf8(rest.to_vec()).ok()?
    } else if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        wide(rest, u16::from_le_bytes)?
    } else if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        wide(rest, u16::from_be_bytes)?
    } else {
        String::from_utf8(bytes.to_vec()).ok()?
    };
    // No text has this character; a file with it is something else.
    (!text.contains('\0')).then_some(text)
}

fn wide(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units = bytes.chunks_exact(2).filter_map(|pair| <[u8; 2]>::try_from(pair).ok()).map(unit);
    char::decode_utf16(units).collect::<Result<String, _>>().ok()
}

/// `text` with one kind of line end, without what stands for no letter (tabs and the like), as far as a page takes it.
fn plain(text: &str) -> Contents {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let line = |line: &str| line.trim_end().chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
    // A line of spaces parts two paragraphs as an empty one does.
    let text = text.split('\n').map(line).collect::<Vec<_>>().join("\n");
    let text = text.trim();
    let (text, all) = match text.char_indices().nth(MAX_TEXT) {
        Some((end, _)) => (text.get(..end).unwrap_or_default(), false),
        None => (text, true),
    };
    let paragraphs = text.split("\n\n").filter(|part| !part.trim().is_empty()).count();
    Contents { text: text.to_string(), whole: all && paragraphs <= MAX_BLOCKS }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_in_three_encodings_and_anything_else_is_refused() {
        let wide = |text: &str, bytes: fn(u16) -> [u8; 2]| text.encode_utf16().flat_map(bytes).collect::<Vec<u8>>();
        let text = "Été 𝒜\nnoh";
        for bytes in [
            text.as_bytes().to_vec(),
            format!("\u{feff}{text}").into_bytes(),
            wide(&format!("\u{feff}{text}"), u16::to_le_bytes),
            wide(&format!("\u{feff}{text}"), u16::to_be_bytes),
        ] {
            assert_eq!(decoded(&bytes).as_deref(), Some(text));
        }
        // Latin 1, UTF-16 without its mark, half a character, a file of zeros.
        let others = [b"\xC9t\xE9".to_vec(), wide("noh", u16::to_le_bytes), vec![0xFF, 0xFE, 0x41], vec![0xFF, 0xFE, 0x00, 0xD8], vec![0; 8]];
        for bytes in others {
            assert_eq!(decoded(&bytes), None, "{bytes:?}");
        }
    }

    #[test]
    fn a_long_text_ends_where_the_page_does() {
        assert_eq!(plain("\r\n noh\thon \r\n \t\r\nooo\r\n"), Contents { text: "noh hon\n\nooo".into(), whole: true });
        let long = plain(&"é".repeat(MAX_TEXT + 1));
        assert_eq!((long.text.chars().count(), long.whole), (MAX_TEXT, false));
        assert!(plain(&"o\n\n".repeat(MAX_BLOCKS)).whole && !plain(&"o\n\n".repeat(MAX_BLOCKS + 1)).whole);
        assert_eq!(plain(" \n\t").text, "");
    }
}
