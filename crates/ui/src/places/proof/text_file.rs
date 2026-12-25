//! A text from a file (From File… in the list of the texts). The window keeps the path and reads the file again when it
//! opens, and whenever one picks the file in the list.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use glyphcraft_engine::file_access;
use serde_json::{Value, json};

use super::page::MAX_BLOCKS;
use super::texts::MAX_TEXT;
use crate::places::compare::DISK;

/// The endings of the files the window of the system offers.
pub const ENDINGS: [&str; 3] = ["txt", "text", "md"];
/// The most bytes of a file, and of its path.
const MAX_FILE: usize = 1 << 20;
const MAX_PATH: usize = 4_096;

/// What there is to say about the file that was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// Only its beginning shows.
    Long,
    /// The file of this name cannot be read.
    Lost(String),
}

/// What the page takes of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contents {
    pub text: String,
    /// Nothing of it was left out.
    pub whole: bool,
}

/// The file one chose last.
#[derive(Default)]
pub struct TextFile {
    path: Option<PathBuf>,
    /// Its text as it was read; `None` before that.
    read: Option<Contents>,
    news: Option<News>,
}

impl TextFile {
    pub fn choose(&mut self, path: PathBuf) {
        (self.path, self.read) = (Some(path), None);
    }

    /// The file is to be read again.
    pub fn again(&mut self) {
        self.read = None;
    }

    /// Reads the file, unless that was done. Whether its text is there.
    pub fn read_once(&mut self) -> bool {
        if self.read.is_none()
            && let Some(path) = &self.path
        {
            self.read = read(path).ok();
            self.news = match &self.read {
                Some(contents) => (!contents.whole).then_some(News::Long),
                None => self.name().map(News::Lost),
            };
        }
        self.read.is_some()
    }

    pub fn text(&self) -> Option<&str> {
        self.read.as_ref().map(|contents| contents.text.as_str())
    }

    pub fn name(&self) -> Option<String> {
        let path = self.path.as_ref()?;
        Some(path.file_name().map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy()).into_owned())
    }

    /// What there is to say, once.
    pub fn news(&mut self) -> Option<News> {
        self.news.take()
    }

    /// The path, as this computer keeps it.
    pub fn kept(&self) -> Value {
        json!(self.path.as_deref().and_then(Path::to_str))
    }
}

/// `text` as the path of a file.
pub fn path(text: &str) -> Result<PathBuf, String> {
    if !DISK {
        return Err("there are no files to open here".into());
    }
    let path = PathBuf::from(text);
    if text.len() > MAX_PATH || !path.is_absolute() {
        return Err(format!("`path` must be the whole path of a file, at most {MAX_PATH} bytes long"));
    }
    Ok(path)
}

/// The text of the file at `path`, as far as a page takes it.
pub fn read(path: &Path) -> Result<Contents, String> {
    file_access::check_read(path)?;
    let bad = |why: &str| format!("{}: {why}", path.display());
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
