//! What a person lets agents do in the open window: the file it is saved in, and the folders it gives. The window
//! writes the file; the command line tool reads it before each call.
//!
//! The settings, the launcher's switch, the default folder and the file by which the tool finds the window are the
//! suite's ([`suite`]). The shape of the file follows DesignCraft's.

use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

pub use craft_control::agents as suite;
use craft_control::agents::{AgentFolders, AgentSettings};
use glyphcraft_engine::file_access::{AutomationRoots, unguarded};
use serde_json::{Map, Value};

/// The id the launcher's list of apps names GlyphCraft by.
pub const LAUNCHER_ID: &str = "glyphcraft";
/// The name in messages and of the folder in Documents/ArtCraft/Agents.
pub const APP_NAME: &str = "GlyphCraft";
/// The file in the settings folder.
pub const FILE: &str = "agents.json";
/// The key of the person's consent. Everything else in the file is [`AgentSettings`].
pub const CONSENT: &str = "connectAgents";
/// Largest file read; it holds a few short values.
const MAX_BYTES: u64 = 64 << 10;

/// What is saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub settings: AgentSettings,
    /// The person lets agents use the window. Counts without the suite's `AI-MCP` flag; with it the launcher's switch does.
    pub consent: bool,
}

impl Saved {
    /// What is saved in the settings folder `dir`. A file that cannot be read is as none, a value that cannot be used
    /// resets only itself, and the consent is on only when it is saved as `true`.
    pub fn read(dir: &Path) -> Saved {
        let mut saved = Saved::default();
        for (key, value) in values(dir).unwrap_or_default() {
            if key == CONSENT {
                saved.consent = value == Value::Bool(true);
                continue;
            }
            let Ok(Value::Object(mut one)) = serde_json::to_value(&saved.settings) else { continue };
            if one.contains_key(&key) {
                one.insert(key, value);
                if let Ok(next) = serde_json::from_value(Value::Object(one)) {
                    saved.settings = next;
                }
            }
        }
        saved
    }

    /// Writes the file in `dir` in one step: a reader sees the old values or the new ones.
    pub fn write(&self, dir: &Path) -> Result<(), String> {
        let mut value = serde_json::to_value(&self.settings).map_err(|e| e.to_string())?;
        if let Some(map) = value.as_object_mut() {
            map.insert(CONSENT.into(), Value::Bool(self.consent));
        }
        let text = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        // The app's own file: no request names it, and no folder of agents holds it.
        unguarded(|| glyphcraft_engine::format::write_atomic(&dir.join(FILE), &text)).map_err(|e| e.to_string())
    }

    /// Whether agents may use the app by what is saved here and by the launcher.
    pub fn allows(&self) -> bool {
        self.settings.allow_agent_control && suite::agents_allowed(suite::mcp_flag(), suite::launcher_allows(LAUNCHER_ID), self.consent)
    }
}

fn values(dir: &Path) -> Option<Map<String, Value>> {
    let file = std::fs::File::open(dir.join(FILE)).ok()?;
    let mut text = String::new();
    file.take(MAX_BYTES + 1).read_to_string(&mut text).ok()?;
    if text.len() as u64 > MAX_BYTES {
        return None;
    }
    match serde_json::from_str(&text) {
        Ok(Value::Object(values)) => Some(values),
        _ => None,
    }
}

/// What agents with `folders` may open and save, and never the settings folder `dir`: what they may do is saved there.
/// Each folder has its whole path: a part of one would mean another folder in each program.
pub fn roots(folders: &AgentFolders, dir: Option<&Path>) -> Result<Arc<AutomationRoots>, String> {
    if let Some(part) = [&folders.read, &folders.write].into_iter().flatten().find(|folder| !folder.is_absolute()) {
        return Err(format!("the folder for agents `{}` is not a whole path", part.display()));
    }
    AutomationRoots::for_agents(folders.read.as_deref(), folders.write.as_deref(), dir)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_part_of_a_path_is_no_folder_for_agents() {
        let folders = |read: &str, write: &str| {
            let mut settings = AgentSettings::default();
            settings.read_root = read.into();
            settings.write_root = write.into();
            settings.folders_with(None)
        };
        let whole = std::env::temp_dir().to_string_lossy().into_owned();
        assert!(roots(&folders(&whole, &whole), None).is_ok());
        for (read, write) in [(".", whole.as_str()), (whole.as_str(), "fonts"), ("..", "..")] {
            assert!(roots(&folders(read, write), None).unwrap_err().contains("not a whole path"), "{read} {write}");
        }
    }

    #[test]
    fn a_damaged_file_never_lets_agents_in() {
        let dir = std::env::temp_dir().join(format!("glyphcraft-host-agents-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Saved::read(&dir), Saved::default(), "no file");
        let mut saved = Saved { consent: true, ..Saved::default() };
        saved.settings.control_port = 7990;
        saved.settings.write_root = "/fonts".into();
        saved.write(&dir).unwrap();
        assert_eq!(Saved::read(&dir), saved);
        let put = |text: &str| std::fs::write(dir.join(FILE), text).unwrap();
        put(r#"{"connectAgents": "true", "controlPort": "x", "readRoot": "/in", "unknown": 1}"#);
        let read = Saved::read(&dir);
        assert_eq!((read.consent, read.settings.control_port, read.settings.read_root.as_str()), (false, 0, "/in"));
        for text in ["", "[]", "{\"connectAgents\": true", &format!("{{\"connectAgents\": true, \"x\": \"{}\"}}", "x".repeat(70_000))] {
            put(text);
            assert_eq!(Saved::read(&dir), Saved::default());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
