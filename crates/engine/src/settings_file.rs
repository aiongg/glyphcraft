//! The settings folder and the settings store in its `config.toml`, through the suite's settings library. The window
//! and the headless hosts (`glyphcraft-cli run`, `mcp --headless`) read and write the same files.
//!
//! | Platform | Folder |
//! |---|---|
//! | Linux and others | `$XDG_CONFIG_HOME/glyphcraft`, else `~/.config/glyphcraft` |
//! | macOS | `~/Library/Application Support/GlyphCraft` |
//! | Windows | `%APPDATA%\GlyphCraft` |
//!
//! `GLYPHCRAFT_SETTINGS_DIR`, or the CLI's `--settings-dir`, replaces the folder. Set but empty, it keeps the settings
//! in memory: nothing is read or written.
//!
//! `config.toml` starts with `schema_version` and holds the store of `settings.get` and `settings.set` in one
//! `[settings]` table, a key per setting id ([`crate::settings_text`]). The library writes it atomically, keeps the
//! previous version as `config.toml.bak`, and leaves comments and keys of other versions in place. A file that is not
//! TOML is kept as `config.broken-<time>.toml` and the backup takes its place; without a usable backup the defaults do.
//! The first start that finds no `config.toml` imports `settings.json`, the settings file of earlier versions, which is
//! left as it is. The folder's `Info/` holds the user's glyph data and groups files ([`Session::load_user_info`]); the
//! hosts also read the system-wide one ([`system_info_dir`]) under it.
//! Nothing here may stop the app or a host: a file that cannot be read is reported and the defaults are used.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use craft_settings::store::CONFIG_FILE;
use craft_settings::{
    DiskFiles, LegacyFile, LoadReport, Location, OpenOptions, SaveStatus, SectionError, Settings, SettingsFiles, SettingsStore, Source, document,
    recovery,
};
use serde::{Deserialize, Serialize};
use serde_json::Map;

use crate::extensions::{self, MODULES_FOLDER};
use crate::settings::{MAX_DEPTH, MAX_FILE_BYTES, Reserved, UserSettings};
use crate::settings_text::{from_toml, table};
use glyphcraft_engine_base::Session;

/// Replaces the settings folder; set but empty, the settings are kept in memory.
pub const DIR_VARIABLE: &str = "GLYPHCRAFT_SETTINGS_DIR";
/// The settings file of earlier versions.
pub const LEGACY_FILE: &str = "settings.json";
/// Largest `config.toml` read; its text can be longer than the same settings as JSON.
const MAX_CONFIG_BYTES: u64 = 2 * MAX_FILE_BYTES as u64;
/// What [`CappedFiles`] reads where the file is not UTF-8: not TOML either, so the store moves the file aside.
const NOT_TEXT: &str = "this file is not UTF-8 text";

/// Where the settings are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The settings folder.
    Dir(PathBuf),
    /// In memory, as an empty folder name asks.
    Memory,
    /// In memory, because the platform names no folder (no `HOME`).
    Unknown,
}

impl Place {
    /// The folder `given` names (a command-line option), else the one [`DIR_VARIABLE`] names, else the platform's.
    pub fn locate(given: Option<&OsStr>) -> Place {
        let variable = std::env::var_os(DIR_VARIABLE);
        match given.or(variable.as_deref()) {
            Some(dir) if dir.is_empty() => Place::Memory,
            Some(dir) => Place::Dir(PathBuf::from(dir)),
            None => platform_dir().map_or(Place::Unknown, Place::Dir),
        }
    }

    /// The folder, unless the settings are kept in memory.
    pub fn dir(&self) -> Option<&Path> {
        match self {
            Place::Dir(dir) => Some(dir),
            Place::Memory | Place::Unknown => None,
        }
    }
}

/// The platform's settings folder.
fn platform_dir() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return env("HOME").map(|h| h.join("Library").join("Application Support").join("GlyphCraft"));
    }
    if cfg!(windows) {
        return env("APPDATA").map(|d| d.join("GlyphCraft"));
    }
    env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config"))).map(|d| d.join("glyphcraft"))
}

/// The settings folder [`DIR_VARIABLE`] or the platform names, when the settings are not kept in memory.
pub fn settings_dir() -> Option<PathBuf> {
    Place::locate(None).dir().map(Path::to_path_buf)
}

/// Where the platform keeps the glyph data and groups files shared by every user.
pub fn system_info_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(PathBuf::from("/Library/Application Support/GlyphCraft/Info"));
    }
    if cfg!(windows) {
        return std::env::var_os("ProgramData").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("GlyphCraft").join("Info"));
    }
    Some(PathBuf::from("/usr/local/share/glyphcraft/Info"))
}

/// The settings folder of a session: reads the settings and the `Info` files into it, and writes the settings back
/// when they change.
pub struct SettingsFolder {
    place: Place,
    /// The system-wide `Info` folder; `None` reads none.
    system_info: Option<PathBuf>,
    writes: bool,
    /// The session's settings store; `None` until it is read.
    file: Option<SettingsFile>,
    /// The settings' revision when they were last read or taken.
    saved_revision: u64,
}

impl SettingsFolder {
    /// The folder at `place`; nothing is read until [`load`](Self::load).
    pub fn new(place: Place) -> SettingsFolder {
        SettingsFolder { place, system_info: None, writes: true, file: None, saved_revision: 0 }
    }

    /// Also reads the system-wide `Info` folder `dir` ([`system_info_dir`]), under the user's
    /// files. It is not read when the settings are kept in memory.
    pub fn with_system_info(mut self, dir: Option<PathBuf>) -> SettingsFolder {
        self.system_info = dir;
        self
    }

    /// The folder read but never written (a dry run).
    pub fn without_writes(mut self) -> SettingsFolder {
        self.writes = false;
        self
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    /// Reads the settings and the user's glyph data and groups into `session`; the problems found, one line each.
    pub fn load(&mut self, session: &mut Session) -> Vec<String> {
        let (file, settings, mut problems) = SettingsFile::open_with(self.place.dir(), self.writes);
        self.file = Some(file);
        *session.settings_mut() = settings;
        match &self.place {
            Place::Dir(dir) => problems.extend(session.load_info(self.system_info.as_deref(), dir)),
            Place::Memory => {}
            Place::Unknown => problems.push("no settings folder (HOME is not set): settings are not kept".to_string()),
        }
        self.saved_revision = session.settings().revision();
        problems
    }

    /// Takes the session's settings when they changed since the last read or call; [`tick`](Self::tick) writes them.
    pub fn take(&mut self, session: &Session) {
        let settings = session.settings();
        if !self.writes || settings.revision() == self.saved_revision {
            return;
        }
        self.saved_revision = settings.revision();
        if let Some(file) = self.file.as_mut() {
            file.take(settings);
        }
    }

    /// Writes what has been unchanged long enough; a failure as a message, and the time until there is more to write.
    pub fn tick(&mut self) -> (Option<String>, Option<Duration>) {
        self.file.as_mut().map(SettingsFile::tick).unwrap_or_default()
    }

    /// Writes what is not written yet; a failure as a message.
    pub fn flush(&mut self) -> Option<String> {
        self.file.as_mut().and_then(SettingsFile::flush)
    }
}

impl Drop for SettingsFolder {
    fn drop(&mut self) {
        // Hosts flush as they end; this is for one that ends another way. Nobody is left to tell.
        let _ = self.flush();
    }
}

/// Reads what a check run takes from the settings folder `dir` (`glyphcraft-cli check --settings-dir`): the user's audit
/// profiles with their default, and the modules of its Modules folder, each on or off as its switch there says. The
/// other settings and the `Info` files are left unread, and nothing is written. The problems found, one line each.
pub fn load_check_setup(session: &mut Session, dir: &Path) -> Vec<String> {
    let (_, settings, mut problems) = SettingsFile::open_with(Some(dir), false);
    let copied = settings.reserved::<serde_json::Value>(Reserved::AuditProfiles).and_then(|stored| match stored {
        Some(profiles) => session.settings_mut().set_reserved(Reserved::AuditProfiles, &profiles),
        None => Ok(()),
    });
    if let Err(e) = copied {
        problems.push(e.to_string());
    }
    let modules = dir.join(MODULES_FOLDER);
    let ext = session.extensions_mut();
    match extensions::read_switches(&modules) {
        Ok(switches) => ext.module_switches = switches,
        Err(e) => problems.push(format!("module switches: {e}")),
    }
    // Not `poll_modules`, which records the switches of new files in the folder.
    let (stamps, files) = extensions::read_modules_folder(&modules);
    let report = ext.sync_modules(files, stamps);
    problems.extend(report.failed.iter().map(|(file, e)| format!("module {file}: {e}")));
    problems.extend(report.new.iter().map(|id| format!("module {id} has not been turned on, so it does not run")));
    problems
}

/// What `config.toml` holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    settings: toml::Table,
}

impl Settings for Config {
    const APP_ID: &'static str = "glyphcraft";
    const SCHEMA_VERSION: u32 = 1;
}

/// The file system, with a limit on what is read, and so on what is written. Without `writes` (a dry run) nothing on
/// disk changes: no folder is made and every write fails.
#[derive(Clone, Copy)]
struct CappedFiles {
    writes: bool,
}

impl CappedFiles {
    /// Refuses a change on disk without `writes`.
    fn allowed(self) -> io::Result<()> {
        if self.writes { Ok(()) } else { Err(io::Error::other("this run writes nothing")) }
    }
}

impl SettingsFiles for CappedFiles {
    fn read_bytes(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        if let Ok(meta) = std::fs::metadata(path)
            && meta.len() > MAX_CONFIG_BYTES
        {
            return Err(io::Error::other(format!("{} bytes is over the limit of {MAX_CONFIG_BYTES}", meta.len())));
        }
        DiskFiles.read_bytes(path)
    }

    fn read(&self, path: &Path) -> io::Result<Option<String>> {
        Ok(self.read_bytes(path)?.map(|bytes| String::from_utf8(bytes).unwrap_or_else(|_| NOT_TEXT.to_string())))
    }

    fn write(&self, path: &Path, text: &str) -> io::Result<()> {
        self.allowed()?;
        if text.len() as u64 > MAX_CONFIG_BYTES {
            return Err(io::Error::other(format!("the settings take {} bytes, over the limit of {MAX_CONFIG_BYTES}", text.len())));
        }
        DiskFiles.write(path, text)
    }

    fn move_aside(&self, path: &Path) -> io::Result<PathBuf> {
        self.allowed()?;
        DiskFiles.move_aside(path)
    }

    fn write_backup(&self, path: &Path, text: &str) -> io::Result<()> {
        self.allowed()?;
        DiskFiles.write_backup(path, text)
    }

    // Without writes the folder counts as there and writable, so the settings in it are read as usual.
    fn create_dir(&self, dir: &Path) -> io::Result<()> {
        if self.writes { DiskFiles.create_dir(dir) } else { Ok(()) }
    }

    fn check_writable(&self, dir: &Path) -> io::Result<()> {
        if self.writes { DiskFiles.check_writable(dir) } else { Ok(()) }
    }
}

/// The open settings file.
pub struct SettingsFile {
    store: SettingsStore<Config>,
    /// The session's settings as they were last put in the store. Only what differs from them is put there again, so
    /// another window's changes to other settings stay.
    taken: toml::Table,
}

impl SettingsFile {
    /// Opens the settings in `dir`, or in memory without one: the store, the settings and the problems found, one line
    /// each.
    pub fn open(dir: Option<&Path>) -> (SettingsFile, UserSettings, Vec<String>) {
        Self::open_with(dir, true)
    }

    /// [`open`](Self::open); without `writes`, an imported `settings.json` is not written to `config.toml`.
    fn open_with(dir: Option<&Path>, writes: bool) -> (SettingsFile, UserSettings, Vec<String>) {
        let mut problems = Vec::new();
        let store = match dir {
            Some(dir) => open_in(dir, writes, &mut problems),
            None => SettingsStore::open(Location::Memory).0,
        };
        let mut entries = Map::new();
        for (id, value) in &store.get().settings {
            match from_toml(value, MAX_DEPTH + 1) {
                Some(value) => {
                    entries.insert(id.clone(), value);
                }
                None => problems.push(format!("{CONFIG_FILE}: the value of `{id}` cannot be read; the default is used")),
            }
        }
        let settings = match UserSettings::from_entries(&entries) {
            Ok((settings, dropped)) => {
                problems.extend(dropped.into_iter().map(|p| format!("{CONFIG_FILE}: {p}")));
                settings
            }
            Err(e) => {
                problems.push(format!("{CONFIG_FILE}: {e}; the default settings are used"));
                UserSettings::new()
            }
        };
        let taken = table(&settings);
        (SettingsFile { store, taken }, settings, problems)
    }

    /// Takes the settings that changed since the last call; [`tick`](Self::tick) writes them.
    pub fn take(&mut self, settings: &UserSettings) {
        let now = table(settings);
        let before = std::mem::replace(&mut self.taken, now);
        let now = &self.taken;
        self.store.update(|config| {
            for id in before.keys().filter(|id| !now.contains_key(id.as_str())) {
                config.settings.remove(id);
            }
            for (id, value) in now.iter().filter(|(id, value)| before.get(id.as_str()) != Some(*value)) {
                config.settings.insert(id.clone(), value.clone());
            }
        });
    }

    /// Writes what has been unchanged long enough; a failure as a message, and the time until there is more to write.
    pub fn tick(&mut self) -> (Option<String>, Option<Duration>) {
        let now = Instant::now();
        let tick = self.store.tick(now);
        let failed = match tick.status {
            SaveStatus::Failed(e) => Some(e.to_string()),
            SaveStatus::Idle | SaveStatus::Pending | SaveStatus::Saved => None,
        };
        (failed.or_else(|| self.moved_aside()), tick.next_deadline.map(|due| due.saturating_duration_since(now)))
    }

    /// Writes what is not written yet; a failure as a message.
    pub fn flush(&mut self) -> Option<String> {
        if !self.store.is_dirty() {
            return None;
        }
        let failed = self.store.flush().err().map(|e| e.to_string());
        failed.or_else(|| self.moved_aside())
    }

    /// The file another program damaged while the app ran.
    fn moved_aside(&mut self) -> Option<String> {
        let moved = self.store.take_moved_aside().pop()?;
        Some(format!("{CONFIG_FILE} was not a settings file any more; it was kept as {}", moved.display()))
    }
}

/// Opens the store in `dir`, recovering from a damaged file, with what went wrong in `problems`.
fn open_in(dir: &Path, writes: bool, problems: &mut Vec<String>) -> SettingsStore<Config> {
    let legacy = dir.join(LEGACY_FILE);
    let legacy_size = std::fs::metadata(&legacy).map(|m| m.len()).ok();
    let importable = legacy_size.is_some_and(|size| size <= MAX_FILE_BYTES as u64);
    let open = || {
        let files = if importable { vec![LegacyFile { paths: vec![legacy.clone()], parse: import }] } else { Vec::new() };
        let options = OpenOptions::new(Location::Dir(dir.to_path_buf())).legacy(files).files(Arc::new(CappedFiles { writes }));
        SettingsStore::<Config>::open_with(options)
    };
    let (mut store, mut report) = open();
    if let Some(moved) = report.broken_moved_to.take() {
        let path = dir.join(CONFIG_FILE);
        problems.push(format!("{}: not a settings file; it was kept as {}", path.display(), moved.display()));
        let restored = restore_backup(&path, CappedFiles { writes });
        (store, report) = open();
        problems.extend(restored.as_ref().err().cloned());
        problems.push(match (&restored, &report.source) {
            (Ok(backup), _) => format!("the settings of {} are used", backup.display()),
            (Err(_), Source::Legacy(from)) => format!("the settings of {} are used", from.display()),
            (Err(_), _) => "the default settings are used".to_string(),
        });
    }
    describe(dir, &report, problems);
    match &report.source {
        // Written at once, so later starts read `config.toml`.
        Source::Legacy(_) if writes => {
            if let Err(e) = store.flush() {
                problems.push(e.to_string());
            }
        }
        Source::Defaults if legacy_size.is_some() => problems.push(match read_legacy(&legacy) {
            Err(why) => format!("{}: {why}; it was not imported and stays as it is", legacy.display()),
            Ok(_) => format!("{}: it was not imported and stays as it is", legacy.display()),
        }),
        Source::Legacy(_) | Source::Defaults | Source::File => {}
    }
    store
}

/// Adds what the report says went wrong.
fn describe(dir: &Path, report: &LoadReport, problems: &mut Vec<String>) {
    problems.extend(report.section_errors.iter().map(|e| format!("{}: {}: {}; the default is used", dir.display(), e.section, e.message)));
    if let Some(why) = &report.read_only {
        problems.push(format!("the settings in {} are not saved: {why}", dir.display()));
    }
}

/// Puts the backup of the settings file at `path` in its place. The backup's path, or why it was not used.
fn restore_backup(path: &Path, files: CappedFiles) -> Result<PathBuf, String> {
    let backup = recovery::backup_path(path);
    let refused = |why: &str| format!("{}: {why}", backup.display());
    let text = files.read(&backup).map_err(|e| refused(&e.to_string()))?.ok_or_else(|| refused("there is no backup"))?;
    if text.trim().is_empty() || document::parse(&text).is_err() {
        return Err(refused("not a settings file"));
    }
    files.write(path, &text).map_err(|e| refused(&e.to_string()))?;
    Ok(backup)
}

/// The settings of `settings.json`.
fn import(files: &[craft_settings::migrate::LegacyInput<'_>]) -> Result<(Config, Vec<SectionError>), String> {
    let bytes = match files.first() {
        Some(Ok(Some(bytes))) => *bytes,
        Some(Err(e)) => return Err(e.to_string()),
        Some(Ok(None)) | None => return Err(format!("there is no {LEGACY_FILE}")),
    };
    let (settings, dropped) = UserSettings::from_json(bytes).map_err(|e| e.to_string())?;
    let dropped = dropped.into_iter().map(|message| SectionError { section: LEGACY_FILE.to_string(), message }).collect();
    Ok((Config { settings: table(&settings) }, dropped))
}

/// Why the `settings.json` at `path` cannot be imported, if it cannot.
fn read_legacy(path: &Path) -> Result<Config, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_FILE_BYTES as u64 {
        return Err(format!("{size} bytes is over the limit of {MAX_FILE_BYTES}"));
    }
    import(&[Ok(Some(&std::fs::read(path).map_err(|e| e.to_string())?))]).map(|(config, _)| config)
}

/// An empty settings folder, with its `Info` folder, for the test `tag`.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) fn test_folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glyphcraft-settings-folder-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Info")).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use serde_json::Value;

    use super::*;
    use crate::Session;

    const ID: &str = "appearance.displayUnicodeValue";

    /// The settings of `dir` after `change`, opened again.
    fn reopened(dir: &Path, change: impl FnOnce(&mut UserSettings)) -> UserSettings {
        let (mut file, mut settings, problems) = SettingsFile::open(Some(dir));
        assert_eq!(problems, Vec::<String>::new());
        change(&mut settings);
        file.take(&settings);
        assert_eq!(file.flush(), None);
        SettingsFile::open(Some(dir)).1
    }

    #[test]
    fn settings_json_is_imported_once_and_stays() {
        let dir = test_folder("import");
        let legacy = dir.join(LEGACY_FILE);
        let old = br#"{"version": 1, "settings": {"appearance.displayUnicodeValue": true, "from.a.newer.version": [null]}}"#;
        std::fs::write(&legacy, old).unwrap();
        let (_, settings, problems) = SettingsFile::open(Some(&dir));
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(settings.get_bool(ID), Some(true));
        let text = std::fs::read_to_string(dir.join(CONFIG_FILE)).unwrap();
        assert!(text.contains("[settings]") && text.contains("\"appearance.displayUnicodeValue\" = true"), "{text}");

        let settings = reopened(&dir, |s| s.set(ID, Value::Null).unwrap());
        assert_eq!(settings.get_bool(ID), Some(false), "a removed setting does not come back from settings.json");
        assert_eq!(settings.stored()["from.a.newer.version"], serde_json::json!([null]));
        assert_eq!(std::fs::read(&legacy).unwrap(), old, "the old file stays as it is");
    }

    #[test]
    fn an_unreadable_settings_json_is_reported_and_stays() {
        let dir = test_folder("bad-import");
        std::fs::write(dir.join(LEGACY_FILE), b"{\"version\": 1, \"settings\": [").unwrap();
        let (_, settings, problems) = SettingsFile::open(Some(&dir));
        assert!(problems.iter().any(|p| p.contains("not imported")), "{problems:?}");
        assert_eq!(settings, UserSettings::new());
        assert!(dir.join(LEGACY_FILE).exists());
    }

    #[test]
    fn a_config_too_large_to_read_back_is_not_written() {
        let dir = test_folder("large");
        let path = dir.join(CONFIG_FILE);
        let files = CappedFiles { writes: true };
        files.write(&path, "kept = 1\n").unwrap();
        assert!(files.write(&path, &"#".repeat(MAX_CONFIG_BYTES as usize + 1)).is_err());
        assert_eq!(files.read(&path).unwrap().as_deref(), Some("kept = 1\n"));
        assert!(CappedFiles { writes: false }.write(&path, "x = 1\n").is_err());
    }

    #[test]
    fn a_damaged_config_is_kept_aside_and_the_backup_is_used() {
        let dir = test_folder("damaged");
        // The second save makes the first one the backup.
        reopened(&dir, |s| s.set(ID, Value::Bool(true)).unwrap());
        reopened(&dir, |s| s.set("editing.leverRatio", Value::from(7)).unwrap());
        for bytes in [b"schema_version = [".as_slice(), b"\xff\xfe".as_slice()] {
            std::fs::write(dir.join(CONFIG_FILE), bytes).unwrap();
            let (_, settings, problems) = SettingsFile::open(Some(&dir));
            assert!(problems.iter().any(|p| p.contains("config.broken-")), "{problems:?}");
            assert_eq!(settings.get_bool(ID), Some(true), "{problems:?}");
        }
        std::fs::write(dir.join(CONFIG_FILE), b"]").unwrap();
        std::fs::write(dir.join("config.toml.bak"), b"]").unwrap();
        let (_, settings, problems) = SettingsFile::open(Some(&dir));
        assert!(problems.iter().any(|p| p.contains("the default settings are used")), "{problems:?}");
        assert_eq!(settings, UserSettings::new());
    }

    #[test]
    fn comments_unknown_keys_and_another_windows_settings_survive_a_save() {
        let dir = test_folder("merge");
        std::fs::write(dir.join(CONFIG_FILE), "# mine\nschema_version = 1\n\n[other]\nkept = 1\n\n[settings]\n\"editing.powerNudge\" = true\n")
            .unwrap();
        let (mut one, mut settings, _) = SettingsFile::open(Some(&dir));
        reopened(&dir, |s| s.set("editing.leverRatio", Value::from(7)).unwrap());
        settings.set(ID, Value::Bool(true)).unwrap();
        one.take(&settings);
        assert_eq!(one.flush(), None);
        let text = std::fs::read_to_string(dir.join(CONFIG_FILE)).unwrap();
        assert!(text.contains("# mine") && text.contains("kept = 1"), "{text}");
        let (_, settings, _) = SettingsFile::open(Some(&dir));
        assert_eq!(settings.get("editing.leverRatio").unwrap().as_f64(), Some(7.0));
        assert_eq!((settings.get_bool(ID), settings.get_bool("editing.powerNudge")), (Some(true), Some(true)));
    }

    #[test]
    fn a_folder_loads_settings_and_info_and_saves_only_on_change() {
        let dir = test_folder("load");
        std::fs::write(dir.join("Info/GlyphData.xml"), br#"<glyphData><glyph name="zz" unicode="E100" category="Symbol"/></glyphData>"#).unwrap();
        std::fs::write(dir.join("Info/Groups.plist"), "{languages = ({name = Mine; list = (a);});}").unwrap();
        let mut s = Session::new();
        let mut folder = SettingsFolder::new(Place::Dir(dir.clone()));
        assert_eq!(folder.load(&mut s), Vec::<String>::new());
        assert_eq!(s.glyph_data().unwrap().record("zz").map(|r| r.unicode), Some(Some(0xE100)));
        assert_eq!(s.user_groups().unwrap().languages.len(), 1);
        folder.take(&s);
        assert_eq!(folder.flush(), None);
        assert!(!dir.join(CONFIG_FILE).exists(), "nothing changed, nothing written");
        s.execute("settings.set", &serde_json::json!({"id": ID, "value": true})).unwrap();
        folder.take(&s);
        let (problem, wait) = folder.tick();
        assert!(problem.is_none() && wait.is_some(), "written once the settings rest");
        drop(folder);
        let mut again = Session::new();
        assert_eq!(SettingsFolder::new(Place::Dir(dir.clone())).load(&mut again), Vec::<String>::new());
        assert_eq!(again.settings().get_bool(ID), Some(true), "written as the folder closed");

        let mut dry = SettingsFolder::new(Place::Dir(dir.clone())).without_writes();
        dry.load(&mut again);
        again.execute("settings.set", &serde_json::json!({"id": ID, "value": false})).unwrap();
        dry.take(&again);
        assert_eq!(dry.flush(), None);
        assert_eq!(SettingsFile::open(Some(&dir)).1.get_bool(ID), Some(true), "a folder without writes writes nothing");
    }

    #[test]
    fn an_empty_folder_name_keeps_the_settings_in_memory() {
        assert_eq!(Place::locate(Some(OsStr::new(""))), Place::Memory);
        assert_eq!(Place::locate(Some(OsStr::new("/x"))), Place::Dir(PathBuf::from("/x")));
        let mut s = Session::new();
        let mut folder = SettingsFolder::new(Place::Memory);
        assert_eq!(folder.load(&mut s), Vec::<String>::new());
        s.execute("settings.set", &serde_json::json!({"id": ID, "value": true})).unwrap();
        folder.take(&s);
        assert_eq!(folder.flush(), None);
    }
}
