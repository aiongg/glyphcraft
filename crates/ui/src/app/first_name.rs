//! A font nobody named takes the name of its file at its first save.
//!
//! The name is a step of its own in the history, made just before the save, so that the file has it. A save that fails
//! takes it back.

use std::path::Path;

use glyphcraft_engine::Session;
use serde_json::{Value, json};

use super::notices::Told;
use super::tongue::Tongue;

craft::ui::words! {
    /// What the bottom line says of it.
    pub struct FirstNameWords {
        called: template "glyphcraftFirstName.called" = "The font is called {name} now, like its file.";
    }
}

/// Names the font after the file the command `id` is about to save it in, when it was never saved and has no name of its
/// own. The name it got.
pub fn take(session: &mut Session, id: &str, params: &Value) -> Option<String> {
    if !matches!(id, "file.save" | "file.saveAs") {
        return None;
    }
    let path = params.get("path").and_then(Value::as_str)?;
    let doc = session.active().filter(|doc| doc.path.is_none())?;
    let family = doc.font.family_name.trim();
    if !family.is_empty() && !family.starts_with("Untitled") {
        return None;
    }
    let name = Path::new(path).file_stem()?.to_str()?.trim().to_string();
    if name.is_empty() || name == family {
        return None;
    }
    session.execute("font.info.set", &json!({"values": {"familyName": name}})).ok().map(|_| name)
}

/// What the bottom line says after the save that named the font `name`.
pub fn says(t: &Tongue, name: &str) -> Option<Told> {
    Told::of(t, |t| Some(t.words::<FirstNameWords>().called.fill(&[("name", name)])))
}

/// The save failed: the font has no name again.
pub fn give_back(session: &mut Session) {
    if let Err(error) = session.execute("edit.undo", &json!({})) {
        log::warn!("the font keeps the name of a file it was not saved in: {error}");
    }
}
