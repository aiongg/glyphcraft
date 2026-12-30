//! Which file has which character: `characters.tsv`, written by `cargo fonts`. One line per file: its name, its length in
//! bytes, `han` when it has the forms of every Han language, else `-`, and its characters.

use std::path::{Path, PathBuf};

/// Where the fonts are, from the folder of the program: beside it, in a Mac's bundle, and in an installed Unix tree.
const PLACES: [&str; 3] = ["fonts", "../Resources/fonts", "../share/glyphcraft/fonts"];
const NAME: &str = "characters.tsv";
/// The most bytes of the table, of a font, and the most files.
const MOST: u64 = 4 << 20;
const MOST_OF_A_FONT: u64 = 64 << 20;
const MOST_FILES: usize = 1000;

pub struct Sheet {
    pub path: PathBuf,
    pub name: String,
    pub bytes: u64,
    pub han: bool,
    pub spans: Vec<(u32, u32)>,
}

#[derive(Default)]
pub struct Table {
    pub sheets: Vec<Sheet>,
    /// Every span with its file, in rising order.
    spans: Vec<(u32, u32, u16)>,
}

impl Table {
    /// The table of the folder that `GLYPHCRAFT_FONTS` names, else of the one beside the program, else of a person's own build.
    /// An empty one when there are no such fonts.
    pub fn find() -> Table {
        let named = std::env::var_os("GLYPHCRAFT_FONTS").filter(|folder| !folder.is_empty()).map(PathBuf::from);
        let beside = || {
            let program = std::env::current_exe().ok()?;
            let beside = program.parent()?;
            PLACES.iter().map(|place| beside.join(place)).find(|folder| folder.join(NAME).is_file())
        };
        let Some(folder) = named.or_else(beside).or_else(super::home::own) else { return Table::default() };
        let path = folder.join(NAME);
        let read = std::fs::metadata(&path).ok().filter(|facts| facts.len() <= MOST).and_then(|_| std::fs::read_to_string(&path).ok());
        read.map(|text| Table::of_text(&folder, &text)).unwrap_or_default()
    }

    fn of_text(folder: &Path, text: &str) -> Table {
        let sheets: Vec<Sheet> = text.lines().filter_map(|line| sheet(folder, line)).take(MOST_FILES).collect();
        let mut spans = Vec::new();
        for (at, sheet) in (0u16..).zip(&sheets) {
            spans.extend(sheet.spans.iter().map(|(from, to)| (*from, *to, at)));
        }
        spans.sort_unstable();
        Table { sheets, spans }
    }

    /// The place of the file with `character` in [`Table::sheets`].
    pub fn of(&self, character: char) -> Option<u16> {
        let code = u32::from(character);
        let after = self.spans.partition_point(|(from, _, _)| *from <= code);
        let (_, to, at) = self.spans.get(after.checked_sub(1)?)?;
        (code <= *to).then_some(*at)
    }
}

fn sheet(folder: &Path, line: &str) -> Option<Sheet> {
    let mut parts = line.split('\t');
    let (name, bytes, han, spans) = (parts.next()?, parts.next()?.parse().ok()?, parts.next()? == "han", parts.next()?);
    let plain = !name.is_empty() && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    let mut spans: Vec<(u32, u32)> = spans.split(' ').filter_map(span).collect();
    spans.sort_unstable();
    (plain && bytes <= MOST_OF_A_FONT).then(|| Sheet { path: folder.join(name), name: name.to_owned(), bytes, han, spans })
}

fn span(text: &str) -> Option<(u32, u32)> {
    let (from, to) = text.split_once('-').unwrap_or((text, text));
    let (from, to) = (u32::from_str_radix(from, 16).ok()?, u32::from_str_radix(to, 16).ok()?);
    (from <= to && to <= u32::from(char::MAX)).then_some((from, to))
}
