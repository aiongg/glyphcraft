//! The fonts that are read, and what is still asked for. egui asks here for a font for each character its own fonts lack, on
//! the window's thread, and is answered at once.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use egui::{Context, FallbackRequest, FontData, FontFamily, FontInsert, FontPriority, FontProvider, InsertFontFamily};
use glyphcraft_engine::model::Font;
use skrifa::raw::TableProvider as _;
use skrifa::{FontRef, MetadataProvider as _};

use super::han::{self, Han};
use super::table::Table;
use super::{ALONE, Face, blank};

/// Fonts in memory beyond this are let go once nothing in view uses them.
const MOST: usize = 48 << 20;
/// How long the thread waits for further requests before it shows what it read: egui lays all text out anew each time.
const QUIET: Duration = Duration::from_millis(40);
const LONGEST: Duration = Duration::from_millis(150);
/// By then every window has drawn itself with the fonts it uses.
const SETTLED: Duration = Duration::from_secs(3);

/// A file, and for the one with the Han characters the language.
type Key = (u16, Option<Han>);

#[derive(Clone)]
struct Loaded {
    bytes: Arc<Vec<u8>>,
    space: bool,
}

enum Ask {
    File(Key),
    Installed(char),
}

#[derive(Default)]
struct State {
    /// `None` while a file is read.
    files: HashMap<Key, Option<Loaded>>,
    /// Files that are missing or damaged.
    broken: HashSet<u16>,
    /// What the installed fonts have for a character no file has: `None` while they are asked, `Some(None)` for nothing.
    installed: HashMap<char, Option<Option<FontInsert>>>,
    /// What was used since the fonts were last given to egui, and when that was.
    used: HashSet<Key>,
    given: Option<Instant>,
}

struct Shelf {
    /// The characters of the window's own font.
    own: HashSet<u32>,
    table: Table,
    state: Mutex<State>,
    /// The requests for the two threads. The one that asks for installed fonts waits until the system has listed them.
    files: Sender<Ask>,
    installed: Sender<Ask>,
    waiting: Mutex<Vec<Receiver<Ask>>>,
}

static SHELF: OnceLock<Arc<Shelf>> = OnceLock::new();

/// What a character is looked up in.
enum Found {
    File(Key, Loaded),
    Installed(FontInsert),
    /// The characters that wait for the same answer, with a name for them.
    Waiting(String, Vec<(u32, u32)>),
    Nowhere,
}

impl Shelf {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, character: char, language: impl FnOnce() -> Han) -> Found {
        let mut state = self.lock();
        let file = self.table.of(character).filter(|at| !state.broken.contains(at));
        if let Some((at, sheet)) = file.and_then(|at| Some((at, self.table.sheets.get(usize::from(at))?))) {
            let key = (at, sheet.han.then(language));
            state.used.insert(key);
            return match state.files.get(&key) {
                Some(Some(loaded)) => Found::File(key, loaded.clone()),
                asked => {
                    if asked.is_none() {
                        if self.files.send(Ask::File(key)).is_err() {
                            return Found::Nowhere;
                        }
                        state.files.insert(key, None);
                    }
                    Found::Waiting(format!("blank:{}", sheet.name), sheet.spans.clone())
                }
            };
        }
        match state.installed.get(&character) {
            Some(Some(Some(insert))) => Found::Installed(insert.clone()),
            Some(Some(None)) => Found::Nowhere,
            asked => {
                if asked.is_none() {
                    if self.installed.send(Ask::Installed(character)).is_err() {
                        return Found::Nowhere;
                    }
                    state.installed.insert(character, None);
                }
                let code = u32::from(character);
                Found::Waiting(format!("blank:{code:X}"), vec![(code, code)])
            }
        }
    }

    fn name(&self, (at, han): Key) -> Option<String> {
        let sheet = self.table.sheets.get(usize::from(at))?;
        let language = han.map(|han| String::from_utf8_lossy(han.tag()).trim_end().to_owned());
        Some(format!("script:{}:{}", sheet.name, language.unwrap_or_default()))
    }

    fn insert(&self, key: Key, loaded: &Loaded, family: &FontFamily) -> Option<FontInsert> {
        let bytes: Arc<dyn AsRef<[u8]> + Send + Sync> = Arc::<Vec<u8>>::clone(&loaded.bytes);
        Some(insert(&self.name(key)?, FontData::from_blob(bytes, 0), family))
    }

    /// Reads a file and checks it as a font from outside. egui ends the app at one it can't read.
    fn read(&self, (at, language): Key) -> Option<Loaded> {
        let sheet = self.table.sheets.get(usize::from(at))?;
        let size = std::fs::metadata(&sheet.path).ok()?.len();
        let mut bytes = (size == sheet.bytes).then(|| std::fs::read(&sheet.path).ok()).flatten()?;
        if let Some(language) = language {
            han::prefer(&mut bytes, language);
        }
        let font = FontRef::new(&bytes).ok()?;
        font.head().ok().zip(font.hhea().ok()).zip(font.maxp().ok()).zip(font.hmtx().ok())?;
        let characters = font.charmap();
        let (first, _) = sheet.spans.first()?;
        characters.map(*first)?;
        let space = characters.map(ALONE).is_some();
        Some(Loaded { bytes: Arc::new(bytes), space })
    }

    fn answer(&self, ask: &Ask) {
        match ask {
            Ask::File(key) => {
                let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.read(*key))).ok().flatten();
                let mut state = self.lock();
                match read {
                    Some(loaded) => _ = state.files.insert(*key, Some(loaded)),
                    None => {
                        let name = self.table.sheets.get(usize::from(key.0)).map(|sheet| sheet.path.display().to_string());
                        log::warn!("the font {} can’t be used", name.unwrap_or_default());
                        state.broken.insert(key.0);
                        state.files.remove(key);
                    }
                }
            }
            Ask::Installed(character) => {
                let text = character.to_string();
                let request = FallbackRequest { cluster: &text, family: &FontFamily::Proportional };
                let ask = || system()?.font_for(&request);
                let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(ask)).ok().flatten();
                self.lock().installed.insert(*character, Some(found));
            }
        }
    }

    /// Lets the fonts go that nothing in view uses, when there are too many.
    fn clear(&self) {
        let mut state = self.lock();
        let State { files, used, given, .. } = &mut *state;
        let size = |files: &HashMap<Key, Option<Loaded>>| files.values().flatten().map(|loaded| loaded.bytes.len()).sum::<usize>();
        if size(files) > MOST && given.is_none_or(|given| given.elapsed() > SETTLED) {
            files.retain(|key, loaded| loaded.is_none() || used.contains(key));
        }
        used.clear();
        *given = Some(Instant::now());
    }

    fn work(&self, asks: &Receiver<Ask>, ctx: &Context) {
        while let Ok(ask) = asks.recv() {
            let began = Instant::now();
            self.answer(&ask);
            loop {
                match asks.recv_timeout(QUIET.min(LONGEST.saturating_sub(began.elapsed()))) {
                    Ok(ask) => self.answer(&ask),
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            self.clear();
            // egui forgets its fonts then, and asks for each again; there are no rasterizers to lose.
            ctx.set_glyph_rasterizers(Vec::new());
        }
    }
}

/// The installed fonts. The first call waits until the system has listed them.
fn system() -> Option<Arc<dyn FontProvider>> {
    static SYSTEM: OnceLock<Option<Arc<dyn FontProvider>>> = OnceLock::new();
    SYSTEM.get_or_init(|| craft::ui::fonts::system_font_provider(&sys_locale::get_locale().unwrap_or_default())).clone()
}

fn insert(name: &str, data: FontData, family: &FontFamily) -> FontInsert {
    FontInsert::new(name, data, vec![InsertFontFamily { family: family.clone(), priority: FontPriority::Lowest }])
}

struct Provider(Arc<Shelf>);

impl FontProvider for Provider {
    fn fonts_for_family(&self, family: &FontFamily) -> Vec<FontInsert> {
        let FontFamily::Name(name) = family else { return Vec::new() };
        if !name.starts_with("script:") {
            return Vec::new();
        }
        let state = self.0.lock();
        let ready = state.files.iter().filter_map(|(key, loaded)| Some((*key, loaded.as_ref()?)));
        let mut ours = ready.filter(|(key, _)| self.0.name(*key).as_deref() == Some(&**name));
        ours.next().and_then(|(key, loaded)| self.0.insert(key, loaded, family)).into_iter().collect()
    }

    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let character = request.cluster.chars().next()?;
        match self.0.find(character, Han::of_app) {
            Found::File(key, loaded) => self.0.insert(key, &loaded, request.family),
            Found::Installed(insert) => Some(insert),
            Found::Waiting(name, spans) => Some(insert(&name, FontData::from_owned(blank::font(&spans)), request.family)),
            Found::Nowhere => None,
        }
    }
}

/// The fonts for every script, for egui to ask. `own` is the font the window is written in.
pub fn provider(own: Option<&[u8]>) -> Arc<dyn FontProvider> {
    let shelf = SHELF.get_or_init(|| {
        let own = own.and_then(|bytes| FontRef::new(bytes).ok()).map(|font| font.charmap().mappings().map(|(code, _)| code).collect());
        let ((files, first), (installed, second)) = (channel(), channel());
        let waiting = Mutex::new(vec![first, second]);
        Arc::new(Shelf { own: own.unwrap_or_default(), table: Table::find(), state: Mutex::default(), files, installed, waiting })
    });
    Arc::new(Provider(Arc::clone(shelf)))
}

/// Begins to read what is asked for, for the windows of `ctx`.
pub fn begin(ctx: &Context) {
    let Some(shelf) = SHELF.get() else { return };
    for asks in std::mem::take(&mut *shelf.waiting.lock().unwrap_or_else(PoisonError::into_inner)) {
        let (shelf, ctx) = (Arc::clone(shelf), ctx.clone());
        let begun = std::thread::Builder::new().name("fonts".to_owned()).spawn(move || shelf.work(&asks, &ctx));
        if let Err(why) = begun {
            log::warn!("the fonts for other scripts can’t be read: {why}");
        }
    }
}

fn language(font: Option<&Font>) -> Han {
    font.and_then(Han::of_font).unwrap_or_else(Han::of_app)
}

pub(super) fn face(character: char, font: Option<&Font>) -> Face {
    let Some(shelf) = SHELF.get().filter(|shelf| !shelf.own.contains(&u32::from(character))) else { return Face::Own };
    match shelf.find(character, || language(font)) {
        Found::File(key, loaded) => shelf.name(key).map_or(Face::Nowhere, |name| Face::File(FontFamily::Name(name.into()), loaded.space)),
        Found::Installed(_) => Face::Own,
        Found::Waiting(..) => Face::Waiting,
        Found::Nowhere => Face::Nowhere,
    }
}

pub(super) fn differs(text: &str, font: Option<&Font>) -> bool {
    let Some(shelf) = SHELF.get() else { return false };
    let han = |c: char| shelf.table.of(c).and_then(|at| shelf.table.sheets.get(usize::from(at))).is_some_and(|sheet| sheet.han);
    text.chars().any(|c| !shelf.own.contains(&u32::from(c)) && han(c)) && language(font) != Han::of_app()
}
