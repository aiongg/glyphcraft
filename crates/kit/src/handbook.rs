//! 22.2.10 The handbook: web pages beside the program (`cargo handbook`), opened in the system's browser. Which panel, window
//! and dialog has which page stands in `docs/handbook/pages.toml`. Without the pages the app starts all the same, and
//! nothing that would open one is there. The English pages lie in the folder itself and those of another language in a folder
//! of its code in there; a page that language has not opens in English.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use craft_ext::platform::open::Opener;

use crate::tongue;

const PAGES: &str = include_str!("../../../docs/handbook/pages.toml");
/// Where the pages are, from the folder of the program: beside it, in a Mac's bundle, and in an installed Unix tree.
const PLACES: [&str; 3] = ["handbook", "../Resources/handbook", "../share/glyphcraft/handbook"];
/// The most bytes of the list of headings that are read.
const MOST: u64 = 1 << 20;

/// A page with its title and its headings.
pub struct Page {
    pub name: String,
    pub title: String,
    pub headings: Vec<String>,
}

fn folder() -> Option<&'static Path> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    let found = FOLDER.get_or_init(|| {
        let program = std::env::current_exe().ok()?;
        let beside = program.parent()?;
        PLACES.iter().map(|place| beside.join(place)).find(|folder| folder.join("index.html").is_file())
    });
    found.as_deref()
}

/// Whether the pages are there.
pub fn there() -> bool {
    folder().is_some()
}

/// The page of the panel, window or dialog `id`, when it has one and the pages are there.
pub fn of(id: &str) -> Option<&'static str> {
    static TABLE: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    let table = TABLE.get_or_init(|| toml::from_str(PAGES).inspect_err(|e| log::error!("the pages of the handbook: {e}")).unwrap_or_default());
    table.get(id).map(String::as_str).filter(|_| there())
}

/// Opens a page in the browser. A whole page: the systems drop `#section` from the address of a file.
pub fn open(page: &str) -> Result<(), String> {
    let folder = folder().ok_or_else(|| "The handbook isn’t installed".to_owned())?;
    let file = format!("{page}.html");
    let translated = in_language(folder).map(|pages| pages.join(&file)).filter(|path| path.is_file());
    Opener::system().open_page(&translated.unwrap_or_else(|| folder.join(file)))
}

/// The folder of the pages in the language of the window, when there are any.
fn in_language(folder: &Path) -> Option<PathBuf> {
    let code = tongue::with(|tongue| (!tongue.is_english()).then(|| tongue.code().to_owned()))?;
    Some(folder.join(code)).filter(|pages| pages.join("headings.txt").is_file())
}

/// Every page in the order of the contents, as `cargo handbook` listed them, in the language of the window where it has pages.
pub fn pages() -> &'static [Page] {
    static LISTS: Mutex<BTreeMap<PathBuf, &'static [Page]>> = Mutex::new(BTreeMap::new());
    let Some(folder) = folder() else { return &[] };
    let folder = in_language(folder).unwrap_or_else(|| folder.to_owned());
    let mut lists = LISTS.lock().unwrap_or_else(PoisonError::into_inner);
    // Kept for as long as the program runs: there are no more lists than languages.
    lists.entry(folder).or_insert_with_key(|folder| Box::leak(read(&folder.join("headings.txt")).into_boxed_slice()))
}

/// A list of pages: a line for each with its name, title and headings, with tabs between.
fn read(path: &Path) -> Vec<Page> {
    let text = std::fs::metadata(path).ok().filter(|facts| facts.len() <= MOST).and_then(|_| std::fs::read_to_string(path).ok());
    let line = |line: &str| {
        let mut words = line.split('\t').map(str::to_owned);
        Some(Page { name: words.next()?, title: words.next()?, headings: words.collect() })
    };
    text.unwrap_or_default().lines().filter_map(line).collect()
}
