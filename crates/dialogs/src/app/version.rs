//! 23.7.3 New Version. The app looks for one when a person asks with Check for Updates…, and, unless that is turned off, by
//! itself when it starts, at most once a day. It sends nothing but the request for the list of versions.

use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use egui::{Label, RichText};
use glyphcraft_engine_core::settings::{CHECK_AUTOMATICALLY, LAST_CHECK, TEST_VERSIONS};
use glyphcraft_kit::engine::Session;
use glyphcraft_kit::updates::Answer;
use glyphcraft_kit::{Cx, Look, Part, Room, RowDef, Ui, Value, gap, json, own, size, t, told};
use glyphcraft_widgets::blocks::{app_head, note_rows};

const NEW_VERSION: &str = "23.7.3";
/// The list of the published versions, newest first.
const LIST: &str = "https://api.github.com/repos/aiongg/glyphcraft/releases?per_page=5";
/// The largest answer read, in bytes.
const MAX_ANSWER: usize = 1 << 20;
/// How often the window looks whether the answer is there.
const AGAIN: Duration = Duration::from_millis(200);
const NOTES: f32 = 260.0;
const HEAD: f32 = 60.0;
/// The most notes shown, and the most letters of one.
const MOST_NOTES: usize = 100;
const MOST_LETTERS: usize = 300;
/// The least time between two looks of the app by itself, in seconds.
const DAY: f64 = 86_400.0;

/// What the look at the start found, for the dialog it opens.
static FOUND: Mutex<Option<Version>> = Mutex::new(None);

pub const ROW: RowDef = RowDef::new("glyphcraft.check-for-updates", |cx| cx.open(NEW_VERSION));

struct Version {
    name: String,
    notes: Vec<String>,
    page: String,
}

enum Found {
    /// Not looked yet: which versions count is in the settings.
    Unasked,
    Looking(Receiver<Found>),
    New(Version),
    Newest,
    NoReleases,
    Failed(String),
}

pub struct NewVersion(Found);

impl Default for NewVersion {
    fn default() -> NewVersion {
        if let Some(version) = FOUND.lock().ok().and_then(|mut found| found.take()) {
            return NewVersion(Found::New(version));
        }
        NewVersion(Found::Unasked)
    }
}

/// The list of versions; a debug build reads the file `GLYPHCRAFT_RELEASES` names in its place, to try the dialog.
fn published() -> Result<Vec<u8>, String> {
    if cfg!(debug_assertions)
        && let Some(file) = std::env::var_os("GLYPHCRAFT_RELEASES")
    {
        return std::fs::read(file).map_err(|e| e.to_string());
    }
    glyphcraft_net::fetch(LIST, MAX_ANSWER, "en")
}

/// Looks now for a page that shows the answer itself. A newer version is kept for the window New Version.
pub fn answer(tests: bool) -> Answer {
    match look(tests) {
        Ok(Found::New(version)) => {
            if let Ok(mut found) = FOUND.lock() {
                *found = Some(version);
            }
            Answer::Newer
        }
        Ok(_) => Answer::UpToDate,
        Err(words) => Answer::Failed(words),
    }
}

/// Starts the look of the app's own in the background when it is due. It says nothing unless there is a newer version.
pub fn look_out(session: &mut Session, wake: Box<dyn Fn() + Send>) -> Option<Receiver<&'static str>> {
    let settings = session.settings();
    if settings.get_bool(CHECK_AUTOMATICALLY) != Some(true) {
        return None;
    }
    let last = settings.get(LAST_CHECK).ok().and_then(|value| value.as_f64()).unwrap_or(0.0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs_f64().floor();
    // A clock that was set back doesn't stop the looking.
    if (last..last + DAY).contains(&now) {
        return None;
    }
    if let Err(e) = session.execute("settings.set", &json!({ "id": LAST_CHECK, "value": now })) {
        log::warn!("keeping when the app looked for a new version: {e}");
    }
    let tests = session.settings().get_bool(TEST_VERSIONS) == Some(true);
    let (answer, answers) = channel();
    std::thread::spawn(move || {
        let Ok(Found::New(version)) = look(tests) else { return };
        if let Ok(mut found) = FOUND.lock() {
            *found = Some(version);
            // Nobody takes it when the app has ended.
            let _ = answer.send(NEW_VERSION);
            wake();
        }
    });
    Some(answers)
}

fn look(tests: bool) -> Result<Found, String> {
    let answer = published().inspect_err(|e| log::warn!("looking for a new version: {e}"));
    let answer = answer.map_err(|_| "The list of versions could not be read. Try again when the computer is online.".to_owned())?;
    let list: Value = serde_json::from_slice(&answer).map_err(|e| format!("The list of versions could not be read: {e}"))?;
    if list.as_array().is_some_and(Vec::is_empty) {
        return Ok(Found::NoReleases);
    }
    Ok(newest(&list, env!("CARGO_PKG_VERSION"), tests).map_or(Found::Newest, Found::New))
}

/// The newest version of `list` that is newer than `own`; test versions count when `tests`.
fn newest(list: &Value, own: &str, tests: bool) -> Option<Version> {
    let text = |version: &Value, key: &str| version.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let versions = list.as_array()?.iter().filter(|version| version.get("draft").and_then(Value::as_bool) != Some(true));
    let numbered = versions.filter_map(|version| Some((number(&text(version, "tag_name"))?, version)));
    let is_test = |number: [u64; 5], version: &Value| number[3] < 3 || version.get("prerelease").and_then(Value::as_bool) == Some(true);
    let counted = numbered.filter(|(number, version)| tests || !is_test(*number, version));
    let (found, version) = counted.max_by_key(|(number, _)| *number)?;
    (found > number(own)?).then(|| Version {
        name: text(version, "tag_name").trim_start_matches('v').to_owned(),
        notes: notes(&text(version, "body")),
        page: text(version, "html_url"),
    })
}

/// The lines of a description of a version, without the marks of its markup: headings and empty lines are left out.
fn notes(body: &str) -> Vec<String> {
    let lines = body.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    let plain = lines.map(|line| {
        let line = ["- ", "* ", "+ "].iter().find_map(|mark| line.strip_prefix(mark)).unwrap_or(line);
        line.replace("**", "").replace('`', "").chars().take(MOST_LETTERS).collect()
    });
    plain.take(MOST_NOTES).collect()
}

/// `v1.2.0-beta.3` as numbers in their order: 1, 2, 0, then alpha before beta before the version itself, then 3.
fn number(text: &str) -> Option<[u64; 5]> {
    let (main, before) = text.trim_start_matches('v').split_once('-').unwrap_or((text.trim_start_matches('v'), ""));
    let mut parts = main.split('.').map(|part| part.parse::<u64>().ok());
    let mut next = || parts.next().unwrap_or(Some(0));
    let (major, minor, patch) = (next()?, next()?, next()?);
    let (stage, count) = before.split_once('.').unwrap_or((before, "0"));
    let stage = match stage {
        "" => 3,
        "rc" => 2,
        "beta" => 1,
        _ => 0,
    };
    Some([major, minor, patch, stage, count.parse().unwrap_or(0)])
}

impl Part for NewVersion {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if let Found::Unasked = self.0 {
            let (answer, answers) = channel();
            cx.work(move |session, _, _| {
                let tests = session.settings().get_bool(TEST_VERSIONS) == Some(true);
                std::thread::spawn(move || {
                    // The dialog was closed when nobody takes the answer.
                    let _ = answer.send(look(tests).unwrap_or_else(Found::Failed));
                });
                None
            });
            self.0 = Found::Looking(answers);
        }
        if let Found::Looking(answers) = &self.0 {
            match answers.try_recv() {
                Ok(found) => self.0 = found,
                Err(_) => ui.ctx().request_repaint_after(AGAIN),
            }
        }
        let look = Look::of(ui);
        let mut say = |words: &str| ui.add(Label::new(RichText::new(words).size(size::WORDS).color(look.text)).wrap());
        match &self.0 {
            Found::Unasked | Found::Looking(_) => say(t("Looking for a new version…")),
            Found::Newest => say(glyphcraft_kit::fill!("You have the newest version, {version}.", version = env!("CARGO_PKG_VERSION")).shown()),
            Found::NoReleases => {
                say(glyphcraft_kit::fill!("There are no releases yet. You have version {version}.", version = env!("CARGO_PKG_VERSION")).shown())
            }
            Found::Failed(words) => say(&told(words)),
            Found::New(version) => {
                let here = glyphcraft_kit::fill!("You have {version}", version = env!("CARGO_PKG_VERSION"));
                app_head(ui, own(format!("GlyphCraft {}", version.name)), here, size::row(HEAD));
                ui.add_space(gap::m());
                note_rows(ui, &version.notes, NOTES);
                return;
            }
        };
    }

    fn room(&self) -> Room {
        // With a room of its own the window follows the answer, which comes later.
        Room::Size([400.0, 560.0])
    }

    fn label(&self, button: &str, _: &Cx<'_>) -> Option<glyphcraft_kit::Label<'static>> {
        match (button, &self.0) {
            ("Later", Found::Newest | Found::NoReleases | Found::Failed(_)) => Some(glyphcraft_kit::Label::from("Close")),
            ("Download", Found::New(_)) => None,
            ("Download", _) => Some(own("")),
            _ => None,
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Download" || matches!(self.0, Found::New(_))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        if let ("Download", Found::New(version)) = (button, &self.0) {
            cx.open_page(version.page.clone());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_kit::json;

    #[test]
    fn only_a_later_version_is_new() {
        let list = |tags: &[&str]| Value::Array(tags.iter().map(|tag| json!({ "tag_name": tag })).collect());
        let found = |tags: &[&str], own: &str| newest(&list(tags), own, true).map(|version| version.name);
        assert_eq!(found(&["v0.2.0", "v0.10.0", "v0.9.1"], "0.9.0").as_deref(), Some("0.10.0"));
        assert_eq!(found(&["v1.0.0-alpha.2"], "1.0.0-alpha.1").as_deref(), Some("1.0.0-alpha.2"));
        assert_eq!(found(&["v1.0.0"], "1.0.0-rc.1").as_deref(), Some("1.0.0"));
        assert_eq!(found(&["v1.0.0-beta.9", "nightly"], "1.0.0"), None);
        assert_eq!(found(&[], "1.0.0"), None);
        let released = newest(&list(&["v1.1.0", "v1.2.0-beta.1"]), "1.0.0", false);
        assert_eq!(released.map(|version| version.name).as_deref(), Some("1.1.0"));
    }
}
