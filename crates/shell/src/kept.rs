//! What comes back at the next start (12.1.6). The file `Arrangement.json` in the settings folder has what belongs to the app:
//! the workspaces, how the recent fonts are shown, and which fonts are open. A file in `Fonts` has the tabs of each font.
//! Both are kept in step while the app runs, so they are right after a crash too. Where the windows stand is craft's
//! (`window.json`).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use craft::ui::shell::RecentView;
use craft::window::restore::Store;
use craft_atomic::WriteOptions;
use glyphcraft_kit::engine::{DocState, TABS_KEY, TabsForFile};
use glyphcraft_kit::json;
use glyphcraft_state::{KeptDesk, Stand};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::app::App;
use crate::recent::mark;
use crate::workspaces::Workspaces;

const ARRANGEMENT: &str = "Arrangement.json";
const FONTS: &str = "Fonts";
const PLACES: &str = "window.json";
/// The setting that keeps the tabs in the font (11.9).
const KEEP_TABS: &str = "files.keepTabsWithFont";
/// The version these files are written in. A file of a newer one is left alone.
const VERSION: u32 = 1;
/// The largest file read.
const MAX_FILE: u64 = 16 * 1024 * 1024;
/// The most fonts whose tabs are kept, and the most that open at the start.
const MAX_FONTS: usize = 200;
const MAX_REOPENED: usize = 20;
/// How long after a frame it is looked at what changed.
const PAUSE: Duration = Duration::from_secs(2);
/// How long the end of the app waits for the files.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Default, Deserialize)]
#[serde(default)]
struct Arrangement {
    version: u32,
    workspaces: Workspaces,
    recent_view: RecentView,
    fonts: Vec<PathBuf>,
}

#[derive(Serialize)]
struct ArrangementNow<'a> {
    version: u32,
    workspaces: &'a Workspaces,
    recent_view: RecentView,
    /// The open fonts, the one in front last.
    fonts: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct FontFile {
    version: u32,
    font: String,
    desk: KeptDesk,
    /// The tabs the font carried when this was written. A font that carries others since was saved elsewhere, and its tabs
    /// count.
    font_tabs: Option<String>,
}

/// Writes files one after the other, away from the window.
struct Writer {
    jobs: Sender<Job>,
}

enum Job {
    Write(PathBuf, Vec<u8>),
    /// Answers once everything before it is written.
    Tell(Sender<()>),
}

impl Writer {
    fn start() -> Option<Writer> {
        let (jobs, todo) = channel();
        let work = move || {
            for job in todo {
                match job {
                    Job::Write(place, bytes) => {
                        let folder = place.parent().map_or(Ok(()), std::fs::create_dir_all);
                        if let Err(e) = folder.and_then(|()| WriteOptions::default().atomic_write(&place, &bytes)) {
                            log::warn!("{} is not written: {e}", place.display());
                        }
                    }
                    Job::Tell(done) => drop(done.send(())),
                }
            }
        };
        let started = std::thread::Builder::new().name("glyphcraft-kept".to_owned()).spawn(work);
        started.inspect_err(|e| log::warn!("the arrangement is not kept: {e}")).ok().map(|_| Writer { jobs })
    }

    fn write(&self, place: PathBuf, words: String) {
        let _ = self.jobs.send(Job::Write(place, words.into_bytes()));
    }

    fn wait(&self) {
        let (done, told) = channel();
        if self.jobs.send(Job::Tell(done)).is_ok() {
            let _ = told.recv_timeout(PATIENCE);
        }
    }
}

pub struct Kept {
    /// `None` keeps nothing.
    folder: Option<PathBuf>,
    writer: Option<Writer>,
    /// Where craft keeps the places of the windows.
    places: Arc<Mutex<Store>>,
    /// What `Arrangement.json` says; `None` when a newer version wrote it.
    written: Option<String>,
    /// What the file of each font says.
    desks: HashMap<PathBuf, (KeptDesk, Option<String>)>,
    due: Option<Instant>,
    /// The fonts of the last run that are still to be opened.
    reopening: VecDeque<PathBuf>,
    /// Those that are gone, by name.
    missing: Vec<String>,
    /// The font that was asked for meanwhile, and the last one that opened: one of them comes to the front.
    asked: Option<u64>,
    last: Option<u64>,
}

/// The bytes of a file that isn't too large.
fn bytes(place: &Path) -> Option<Vec<u8>> {
    (std::fs::metadata(place).ok()?.len() <= MAX_FILE).then(|| std::fs::read(place).ok()).flatten()
}

/// Reads a file of ours: what it says, or its version when that is newer than ours.
fn read<T: DeserializeOwned>(place: &Path) -> Result<Option<T>, u32> {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let Some(bytes) = bytes(place) else { return Ok(None) };
    match serde_json::from_slice::<Version>(&bytes) {
        Ok(Version { version }) if version > VERSION => return Err(version),
        _ => {}
    }
    match serde_json::from_slice(&bytes) {
        Ok(read) => Ok(Some(read)),
        Err(e) => {
            let aside = place.with_extension("broken.json");
            log::warn!("{} can't be read and is kept as {}: {e}", place.display(), aside.display());
            let _ = std::fs::rename(place, aside);
            Ok(None)
        }
    }
}

/// Keeps the files of the fonts used last, and the places of their windows.
fn tidy(fonts: &Path, places: &mut Store) {
    let files =
        std::fs::read_dir(fonts).into_iter().flatten().flatten().filter(|file| file.path().extension().is_some_and(|ending| ending == "json"));
    let mut files: Vec<_> = files.map(|file| (file.metadata().and_then(|about| about.modified()).ok(), file.path())).collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let old = files.split_off(files.len().min(MAX_FONTS));
    for (_, file) in old {
        let _ = std::fs::remove_file(file);
    }
    let kept: Vec<String> = files.iter().filter_map(|(_, file)| Some(format!("{PLACE_OF_FONT}{}", file.file_stem()?.to_str()?))).collect();
    let gone: Vec<String> =
        places.keys().filter(|key| key.starts_with(PLACE_OF_FONT) && !kept.iter().any(|kept| kept == key)).map(str::to_owned).collect();
    for key in gone {
        places.remove(&key);
    }
}

/// Where a font lies: its file, and for a member of a collection the number of the member behind the file, as in
/// `Fonts.ttc/#2`. Nothing can lie behind a file, so no other font has that place.
fn place_of(doc: &DocState) -> Option<PathBuf> {
    let path = doc.path.as_ref()?;
    Some(doc.collection_face().map_or_else(|| path.clone(), |face| path.join(format!("{MEMBER}{face}"))))
}

/// The file and the member that [`place_of`] put together.
fn file_and_member(place: &Path) -> (&Path, Option<u32>) {
    let member = || place.file_name()?.to_str()?.strip_prefix(MEMBER)?.parse().ok();
    match (member(), place.parent()) {
        (Some(face), Some(file)) if !place.exists() => (file, Some(face)),
        _ => (place, None),
    }
}

const MEMBER: &str = "#";

/// The names of the windows' places begin with this; the mark of the font's place follows.
const PLACE_OF_FONT: &str = "glyphcraft.font_";

impl Kept {
    /// Reads what the last run left in the settings folder.
    pub fn open(folder: Option<&Path>) -> (Kept, Workspaces, RecentView) {
        let (mut arrangement, newer) = match folder.map(|folder| read::<Arrangement>(&folder.join(ARRANGEMENT))) {
            Some(Ok(Some(arrangement))) => (arrangement, false),
            Some(Err(version)) => {
                log::warn!("the arrangement comes from a newer version ({version}) and is left as it is");
                (Arrangement::default(), true)
            }
            _ => (Arrangement::default(), false),
        };
        arrangement.workspaces.fit();
        let mut places = folder.map_or_else(Store::in_memory, |folder| Store::at(&folder.join(PLACES)));
        if let Some(folder) = folder {
            tidy(&folder.join(FONTS), &mut places);
        }
        let mut reopening = VecDeque::from(arrangement.fonts);
        reopening.truncate(MAX_REOPENED);
        let kept = Kept {
            folder: folder.map(Path::to_path_buf),
            writer: folder.and_then(|_| Writer::start()),
            places: Arc::new(Mutex::new(places)),
            written: (!newer).then(String::new),
            desks: HashMap::new(),
            due: None,
            reopening,
            missing: Vec::new(),
            asked: None,
            last: None,
        };
        (kept, arrangement.workspaces, arrangement.recent_view)
    }

    pub fn places(&self) -> Arc<Mutex<Store>> {
        Arc::clone(&self.places)
    }

    /// Whether a window had a place under this name in an earlier run.
    pub fn has_place(&self, key: &str) -> bool {
        self.places.lock().unwrap_or_else(PoisonError::into_inner).get(key).is_some()
    }

    fn file_of(&self, font: &Path) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join(FONTS).join(format!("{}.json", mark(font)?)))
    }

    fn write(&self, place: PathBuf, words: String) {
        if let Some(writer) = &self.writer {
            writer.write(place, words);
        }
    }

    /// The desk of the font at `path` ([`place_of`]) as it was left; `stand` gets what its window showed. `carried` are the
    /// tabs in the font, `has` says which glyphs it has now.
    pub fn desk(&mut self, path: &Path, carried: Option<&str>, stand: &mut Stand, has: impl Fn(&str) -> bool) -> Option<glyphcraft_state::Desk> {
        let local = match self.file_of(path).map(|file| read::<FontFile>(&file)) {
            Some(Ok(file)) => file,
            Some(Err(version)) => {
                log::warn!("the tabs of {} come from a newer version ({version})", path.display());
                None
            }
            None => None,
        };
        let seen = local.as_ref().and_then(|file| file.font_tabs.as_deref());
        let newer = carried.filter(|carried| local.is_none() || Some(*carried) != seen).and_then(KeptDesk::from_font);
        let desk = match (newer, local) {
            (Some(desk), _) => desk,
            (None, Some(file)) => {
                self.desks.insert(path.to_path_buf(), (file.desk.clone(), file.font_tabs));
                file.desk
            }
            (None, None) => return None,
        };
        Some(desk.again(stand, has))
    }
}

impl App {
    /// Keeps the files in step with the app; when it wants to look again.
    pub(crate) fn keep(&mut self) -> Option<Instant> {
        self.kept.folder.as_ref()?;
        let now = Instant::now();
        match self.kept.due {
            Some(due) if now < due => Some(due),
            Some(_) => {
                self.kept.due = None;
                self.keep_now();
                None
            }
            // Something was drawn, so something may be different soon.
            None => {
                self.kept.due = now.checked_add(PAUSE);
                self.kept.due
            }
        }
    }

    fn keep_now(&mut self) {
        self.note_workspaces();
        self.keep_arrangement();
        let fonts: Vec<u64> = self.session.documents().iter().map(|doc| doc.id).collect();
        for font in fonts {
            self.keep_font(font);
        }
    }

    /// Writes everything down before the app ends.
    pub(crate) fn keep_at_end(&mut self) {
        // It opens at the next start.
        if let Some(path) = self.openings.take_last_run() {
            self.kept.reopening.push_front(path);
        }
        self.keep_now();
        if let Some(writer) = &self.kept.writer {
            writer.wait();
        }
    }

    fn keep_arrangement(&mut self) {
        let Some(folder) = &self.kept.folder else { return };
        let front = self.window.font;
        let paths = |front_too: bool| {
            let docs = self.session.documents().iter().filter(move |doc| (Some(doc.id) == front) == front_too);
            docs.filter_map(|doc| place_of(doc)?.into_os_string().into_string().ok())
        };
        let waiting = self.kept.reopening.iter().filter_map(|path| path.to_str().map(str::to_owned));
        let fonts = paths(false).chain(waiting).chain(paths(true)).collect();
        let now = ArrangementNow { version: VERSION, workspaces: &self.workspaces, recent_view: self.recent.view, fonts };
        match serde_json::to_string(&now) {
            Ok(words) if self.kept.written.as_ref().is_some_and(|written| *written != words) => {
                self.kept.write(folder.join(ARRANGEMENT), words.clone());
                self.kept.written = Some(words);
            }
            Ok(_) => {}
            Err(e) => log::warn!("the arrangement is not kept: {e}"),
        }
    }

    /// Writes down the tabs of a font that has a file.
    pub(crate) fn keep_font(&mut self, font: u64) {
        let window = std::iter::once(&self.window).chain(&self.beside).find(|window| window.font == Some(font));
        let (Some(window), Some(desk)) = (window, self.desks.get(&font)) else { return };
        let Some(doc) = self.doc_of(font) else { return };
        let Some(path) = place_of(doc) else { return };
        let now = KeptDesk::of(desk, &window.stand, |name| doc.font.glyph(name).is_some());
        let carried = doc.font.info.user_data.get(TABS_KEY).and_then(|v| v.as_str()).map(str::to_owned);
        if self.kept.desks.get(&path).is_some_and(|(desk, font_tabs)| *desk == now && *font_tabs == carried) {
            return;
        }
        let Some(place) = self.kept.file_of(&path) else { return };
        let file = FontFile { version: VERSION, font: path.to_string_lossy().into_owned(), desk: now, font_tabs: carried };
        match serde_json::to_string(&file) {
            Ok(words) => self.kept.write(place, words),
            Err(e) => log::warn!("the tabs of {} are not kept: {e}", path.display()),
        }
        self.kept.desks.insert(path, (file.desk, file.font_tabs));
    }

    /// Leaves the tabs of each font with its document, where a save takes them from (11.9).
    pub(crate) fn hand_tabs(&mut self) {
        let keeps = self.session.settings().get_bool(KEEP_TABS) != Some(false);
        for doc in self.session.docs_mut() {
            let mut windows = std::iter::once(&self.window).chain(&self.beside);
            let (Some(window), Some(desk)) = (windows.find(|window| window.font == Some(doc.id)), self.desks.get(&doc.id)) else {
                continue;
            };
            let tabs = keeps.then(|| KeptDesk::of(desk, &window.stand, |name| doc.font.glyph(name).is_some()).for_font());
            doc.set_ext(TabsForFile(tabs.flatten()));
        }
    }

    /// Gives a font that was just opened its tabs again.
    pub(crate) fn give_desk(&mut self, font: u64) {
        if self.desks.contains_key(&font) {
            return;
        }
        let Some(doc) = self.doc_of(font) else { return };
        let Some(path) = place_of(doc) else { return };
        let glyphs = std::sync::Arc::clone(&doc.font);
        let Some(window) = std::iter::once(&mut self.window).chain(&mut self.beside).find(|window| window.font == Some(font)) else { return };
        let keeps = self.session.settings().get_bool(KEEP_TABS) != Some(false);
        let carried = glyphs.info.user_data.get(TABS_KEY).and_then(|v| v.as_str()).filter(|_| keeps);
        if let Some(desk) = self.kept.desk(&path, carried, &mut window.stand, |name| glyphs.glyph(name).is_some()) {
            self.desks.insert(font, desk);
        }
    }

    /// The name under which craft keeps the place of the window `id`: only the first window of a font has one.
    pub(crate) fn place_key(&self, id: u64) -> Option<String> {
        let font = self.window.font?;
        let windows = || std::iter::once(&self.window).chain(&self.beside);
        let first = self.windows.order.iter().find(|other| windows().any(|window| window.id == **other && window.font == Some(font)))?;
        (*first == id).then_some(())?;
        Some(format!("{PLACE_OF_FONT}{}", mark(&place_of(self.doc()?)?)?))
    }

    /// Somebody asked for the font that is open now, while those of the last run still open.
    pub(crate) fn asked_for_font(&mut self) {
        // One that is still being read says so when it is there.
        if self.openings.is_empty()
            && let Some(font) = self.session.active().map(|doc| doc.id)
        {
            self.asked_for(font);
        }
    }

    pub(crate) fn asked_for(&mut self, font: u64) {
        if !self.kept.reopening.is_empty() {
            self.kept.asked = Some(font);
        }
    }

    /// The font `font` of the last run is open again.
    pub(crate) fn reopened(&mut self, font: u64) {
        self.kept.last = Some(font);
        if self.kept.reopening.is_empty() {
            self.windows.called = self.kept.asked.take().or(self.kept.last);
        }
    }

    /// Opens the next of the fonts that were open when the last run ended, one in each frame, once no question waits.
    pub(crate) fn reopen_next(&mut self) {
        if self.waits() || !self.openings.is_empty() {
            return;
        }
        let Some(path) = self.kept.reopening.pop_front() else {
            let missing = std::mem::take(&mut self.kept.missing);
            if !missing.is_empty() {
                self.window.say = format!("No longer where it was: {}", missing.join(", "));
            }
            return;
        };
        let open = |app: &App| app.session.documents().iter().find(|doc| place_of(doc).as_deref() == Some(&path)).map(|doc| doc.id);
        if open(self).is_none() {
            let (file, face) = file_and_member(&path);
            if file.exists() {
                // A font that ends the app is not opened again at the next start.
                self.keep_arrangement();
                if let Some(writer) = &self.kept.writer {
                    writer.wait();
                }
                let called = self.windows.called;
                self.openings.for_last_run = Some(path.clone());
                self.file_command(
                    self.whose(),
                    "file.open",
                    face.map_or_else(|| json!({ "path": file }), |face| json!({ "path": file, "face": face })),
                );
                self.openings.for_last_run = None;
                self.windows.called = called;
            } else {
                self.kept.missing.push(file.file_name().unwrap_or(file.as_os_str()).to_string_lossy().into_owned());
            }
        }
        self.kept.last = open(self).or(self.kept.last);
        if self.kept.reopening.is_empty() && self.openings.is_empty() {
            self.windows.called = self.kept.asked.take().or(self.kept.last);
        }
        self.ctx.request_repaint();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_kit::engine::TABS_KEY;
    use glyphcraft_kit::json;
    use glyphcraft_model::plist::Value;

    use crate::app::App;

    /// A new app with the font at `path` open.
    fn opened(path: &std::path::Path) -> (App, u64) {
        let mut app = App::for_test();
        app.session.execute("file.open", &json!({"path": path.to_string_lossy()})).unwrap();
        app.settle();
        let font = app.session.active().unwrap().id;
        app.give_desk(font);
        (app, font)
    }

    fn names(app: &App, font: u64) -> Vec<String> {
        let tabs = app.desks.get(&font).map(|desk| desk.tabs().to_vec()).unwrap_or_default();
        tabs.iter().map(|tab| format!("{}:{}", tab.title(str::to_owned).unwrap_or_default(), tab.lines()[0].letters.join(" "))).collect()
    }

    #[test]
    fn tabs_come_back_with_the_font_and_a_broken_entry_opens_it_without() {
        let folder = std::env::temp_dir().join(format!("glyphcraft-tabs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for kind in ["glyphcraft", "glyphs", "ufo"] {
            let mut app = App::for_test();
            app.session.execute("file.new", &json!({})).unwrap();
            app.session.execute("glyph.addGlyphs", &json!({"text": "A B", "keepNames": true})).unwrap();
            app.settle();
            let font = app.session.active().unwrap().id;
            let desk = app.desks.entry(font).or_default();
            for (letter, name) in [("B", "second"), ("A", "first")] {
                let id = desk.add(vec![letter.to_owned()]).unwrap();
                desk.tab_mut(id).unwrap().rename(name);
            }
            let path = folder.join(format!("tabs.{kind}"));
            app.execute("file.saveAs", &json!({"path": path.to_string_lossy()})).unwrap();
            let (again, font) = opened(&path);
            assert_eq!(names(&again, font), ["second:B", "first:A"], "{kind}");
        }

        let mut app = App::for_test();
        app.session.execute("file.new", &json!({})).unwrap();
        let doc = app.session.doc_mut().unwrap();
        let info = Arc::make_mut(&mut Arc::make_mut(&mut doc.font).info);
        info.user_data.0.insert(TABS_KEY, Value::String("{broken".into()));
        let path = folder.join("broken.glyphcraft");
        app.session.execute("file.saveAs", &json!({"path": path.to_string_lossy()})).unwrap();
        let (again, font) = opened(&path);
        assert!(names(&again, font).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
