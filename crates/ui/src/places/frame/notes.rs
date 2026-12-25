//! What the places noted about the fonts by themselves, on its way into them.
//!
//! A place keeps its notes ([`crate::places::Place::notes`]) while the font and the place are open, and the state of the window has the texts of Edit.
//! Every open font gets the notes of every place of the window and the texts of each side
//!
//! - before a command runs that can write a font ([`before_command`]), whichever font, place and side show then;
//! - when a place goes: its side, the arrangement it stood in ([`Places::leave`]), or the window ([`give`]). The texts of a second
//!   side go into the fonts at once ([`give_second`]), for the state lets go of them.
//!
//! Two of them can note under one name. Each reads the font as the one before it left it and adds its own, and the texts of both sides
//! are told what the font took ([`EditAct::Noted`]).

use glyphcraft_engine::font_record;
use glyphcraft_window::Action;
use glyphcraft_window::edit::{Edit, EditAct};
use serde_json::Value;

use super::{Places, Slot};
use crate::app::notices::Told;
use crate::app::{GlyphCraftApp, plain_text};
use crate::places::edit::texts::RECORD;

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
        let fonts: Vec<u64> = app.session.documents().iter().map(|doc| doc.id).collect();
        for id in fonts {
            let slots = self.leaving.iter_mut().chain([&mut self.first]).chain(self.second.as_mut());
            for place in slots.flat_map(|slot| slot.made.values_mut()) {
                let Some(doc) = app.session.documents().iter().find(|doc| doc.id == id) else { continue };
                for (name, value) in place.notes(doc) {
                    refused = note(app, id, name, &value).or(refused);
                }
            }
            for second in [false, true] {
                refused = give_texts(app, id, second).or(refused);
            }
        }
        self.leaving.clear();
        refused.map(|told| say(app, told))
    }
}

/// Says in the status line that a font did not take something. Gives the words.
pub(super) fn say(app: &mut GlyphCraftApp, told: Told) -> String {
    app.status.clone_from(&told.english);
    app.status_failed = true;
    let words = told.english.clone();
    app.told = Some(told);
    words
}

/// Gives every open font the texts of Edit on a second side that is gone. Returns the fonts that do not take them, and what to say of
/// the last one.
pub(super) fn give_second(app: &mut GlyphCraftApp) -> (Vec<u64>, Option<Told>) {
    let fonts: Vec<u64> = app.session.documents().iter().map(|doc| doc.id).collect();
    let (mut refused, mut told) = (Vec::new(), None);
    for id in fonts {
        if let Some(why) = give_texts(app, id, true) {
            refused.push(id);
            told = Some(why);
        }
    }
    (refused, told)
}

/// Puts `value` under `name` into the font `id`. Gives what to say where the font does not take it.
fn note(app: &mut GlyphCraftApp, id: u64, name: &str, value: &Value) -> Option<Told> {
    let title = app.session.documents().iter().find(|doc| doc.id == id)?.title.clone();
    let error = app.session.note_in_document(id, name, value).err()?;
    log::warn!("cannot keep `{name}` in the font: {error}");
    let error = error.to_string();
    Told::of(&app.tongue, |t| {
        let why = if t.is_english() { plain_text::message(&error).into_owned() } else { plain_text::refusal(t, &error, None) };
        Some(t.words::<NotesWords>().refused.fill(&[("font", title.as_str()), ("why", why.as_str())]))
    })
}

/// Gives the font `id` the texts of Edit on one side, where the person changed something about them. The state has them whatever shows
/// there, and those of a side that is gone only where the font refused them ([`Action::Arranged`]).
fn give_texts(app: &mut GlyphCraftApp, id: u64, second: bool) -> Option<Told> {
    app.view.state.doc(id)?.desk(second).edit()?;
    // They are written with the names and places of the font as it is.
    app.hear();
    let doc = app.session.documents().iter().find(|doc| doc.id == id)?;
    let texts = app.view.state.doc(id)?.desk(second).edit().map(Edit::texts).filter(|texts| texts.is_changed())?;
    let before = font_record::get(&doc.font, RECORD).map(|(_, value)| value).unwrap_or_default();
    let now = texts.joined(&doc.font, &before);
    let refused = note(app, id, RECORD, &now);
    if refused.is_none() {
        for second in [false, true] {
            let act = EditAct::Noted { before: before.clone(), now: now.clone() };
            app.act(&Action::Edit { doc: id, second, act });
        }
    }
    refused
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
