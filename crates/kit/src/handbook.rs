//! 22.2.10 The handbook: web pages beside the program (`cargo handbook`), opened in the system's browser. Which panel, window
//! and dialog has which page stands in `docs/handbook/pages.toml`. Without the pages the app starts all the same, and
//! nothing that would open one is there.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use craft_ext::platform::open::Opener;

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
    Opener::system().open_page(&folder.join(format!("{page}.html")))
}

/// Every page in the order of the contents, as `cargo handbook` listed them: name, title and headings, with tabs between.
pub fn pages() -> &'static [Page] {
    static LIST: OnceLock<Vec<Page>> = OnceLock::new();
    LIST.get_or_init(|| {
        let Some(path) = folder().map(|folder| folder.join("headings.txt")) else { return Vec::new() };
        let read = std::fs::metadata(&path).ok().filter(|facts| facts.len() <= MOST).and_then(|_| std::fs::read_to_string(&path).ok());
        let line = |line: &str| {
            let mut words = line.split('\t').map(str::to_owned);
            Some(Page { name: words.next()?, title: words.next()?, headings: words.collect() })
        };
        read.unwrap_or_default().lines().filter_map(line).collect()
    })
}
