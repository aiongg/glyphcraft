//! What the places noted about the fonts by themselves, on its way into them.
//!
//! A place keeps its notes ([`Place::notes`]) while the font and the place are open. Every open font gets the notes of
//! every place of the window
//!
//! - before a command runs that can write a font ([`before_command`]), whichever font, place and side show then;
//! - when a place goes: its side, the arrangement it stood in ([`Places::leave`]), or the window ([`give`]).
//!
//! Two places can note under one name. Each reads the font as the one before it left it and adds its own, and all of them
//! are told what the font took ([`Place::noted`]).

use glyphcraft_engine::font_record;
use serde_json::Value;

use super::{Places, Slot};
use crate::app::notices::Told;
use crate::app::{GlyphCraftApp, plain_text};
use crate::places::Place;

craft::ui::words! {
    /// What is said of notes a font does not take.
    pub struct NotesWords {
        /// `{font}` is the name of the font, `{why}` the reason: the texts are too long, say.
        refused: template "glyphcraftNotes.refused" = "What you typed or looked at cannot be kept in {font}: {why}";
    }
}

/// The commands that write an open font to a file, or may do so on their way.
const WRITES: &[&str] = &["file.save", "file.saveAs", "file.close", "file.exportUfo", "file.exportWithModule"];
/// The commands that run others by name, which one cannot tell before.
const RUNS: &[&str] = &["script.run", "script.runText", "script.runActionSet", "script.rerunLast", "script.repeatLastAction", "dialog.confirm"];
const BATCH: &str = "command.batch";

/// Whether the command `id` can write a font. A batch can when one of its steps does; a batch in a batch is not looked
/// into.
fn can_write(id: &str, params: &Value) -> bool {
    let one = |id: &str| WRITES.contains(&id) || RUNS.contains(&id);
    let mut steps = params.get("steps").and_then(Value::as_array).into_iter().flatten();
    one(id) || (id == BATCH && steps.any(|step| step.get("command").and_then(Value::as_str).is_some_and(|id| one(id) || id == BATCH)))
}

/// Gives the open fonts what the places noted about them when the command `id`, which runs next, can write one. Returns
/// what [`give`] does.
pub(crate) fn before_command(app: &mut GlyphCraftApp, id: &str, params: &Value) -> Option<String> {
    can_write(id, params).then(|| give(app)).flatten()
}

/// Gives the open fonts what the places noted about them. A font that refuses is said in the status line; the words come
/// back for a caller whose own message would stand over them.
pub(crate) fn give(app: &mut GlyphCraftApp) -> Option<String> {
    let mut places = app.places.take()?;
    let refused = places.give_notes(app);
    app.places = Some(places);
    refused
}

impl Places {
    /// The places of `slot` go away. What they noted waits until the window has the app at hand.
    pub(super) fn leave(&mut self, slot: Slot) {
        self.leaving.push(slot);
    }

    /// Gives the fonts what places noted that went away since the last call.
    pub(in crate::places) fn give_left(&mut self, app: &mut GlyphCraftApp) {
        if !self.leaving.is_empty() {
            self.give_notes(app);
        }
    }

    fn give_notes(&mut self, app: &mut GlyphCraftApp) -> Option<String> {
        let mut refused = None;
        let slots = self.leaving.iter_mut().chain([&mut self.first]).chain(self.second.as_mut());
        let mut all: Vec<&mut Box<dyn Place>> = slots.flat_map(|slot| slot.made.values_mut()).collect();
        let fonts: Vec<u64> = app.session.documents().iter().map(|doc| doc.id).collect();
        for id in fonts {
            for at in 0..all.len() {
                let Some(doc) = app.session.documents().iter().find(|doc| doc.id == id) else { continue };
                let title = doc.title.clone();
                let notes = all.get_mut(at).map(|place| place.notes(doc)).unwrap_or_default();
                for (name, value) in notes {
                    let doc = app.session.documents().iter().find(|doc| doc.id == id);
                    let before = doc.and_then(|doc| font_record::get(&doc.font, name)).map(|(_, value)| value).unwrap_or_default();
                    match app.session.note_in_document(id, name, &value) {
                        Ok(_) => all.iter_mut().for_each(|place| place.noted(id, name, &before, &value)),
                        Err(error) => {
                            log::warn!("cannot keep `{name}` in the font: {error}");
                            let error = error.to_string();
                            refused = Told::of(&app.tongue, |t| {
                                let why =
                                    if t.is_english() { plain_text::message(&error).into_owned() } else { plain_text::refusal(t, &error, None) };
                                Some(t.words::<NotesWords>().refused.fill(&[("font", title.as_str()), ("why", why.as_str())]))
                            });
                        }
                    }
                }
            }
        }
        self.leaving.clear();
        let told = refused?;
        app.status.clone_from(&told.english);
        app.status_failed = true;
        let words = told.english.clone();
        app.told = Some(told);
        Some(words)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::can_write;

    #[test]
    fn notes_are_given_before_whatever_can_write_a_font() {
        let batch = |steps: &[&str]| json!({"steps": steps.iter().map(|id| json!({"command": id})).collect::<Vec<_>>()});
        for (id, params, writes) in [
            ("file.save", json!({}), true),
            ("file.close", json!({}), true),
            ("script.run", json!({}), true),
            ("spacing.setWidth", batch(&["file.save"]), false),
            ("command.batch", batch(&["spacing.setWidth", "file.saveAs"]), true),
            ("command.batch", batch(&["command.batch"]), true),
            ("command.batch", batch(&["spacing.setWidth"]), false),
            ("command.batch", json!(null), false),
        ] {
            assert_eq!(can_write(id, &params), writes, "{id} {params}");
        }
        let known = |id: &&&str| glyphcraft_engine::find_command(id).is_none();
        assert_eq!(super::WRITES.iter().chain(super::RUNS).find(known), None, "a command that is not there");
    }
}
