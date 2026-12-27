//! 1.3.9 and 12.1.7: the step Undo and Redo come to here ([`Whose`]). The engine keeps the one history and says what comes next.

use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::{Cx, Front, Value, Whose, json};

use crate::app::App;
use crate::rows::{REDO, UNDO};
use crate::window::Help;

/// Font Info, and the dialogs opened from it.
fn of_font_info(part: &str) -> bool {
    part == "22.1" || part.starts_with("23.4.")
}

#[derive(Clone, Debug, PartialEq)]
enum Way {
    /// A step of whom it is asked for.
    Own,
    /// The font's newest step, or the one taken back last, for the whole font: nothing else goes with it.
    Font,
    /// It can't be taken back alone, and other steps came after it. Its name.
    Refused(String),
}

/// The step that comes next.
#[derive(Clone, Debug)]
struct Next {
    step: u64,
    way: Way,
}

/// What Undo and Redo come to in a window, and what that was about: the font, the count of changes, and whose steps.
#[derive(Default)]
pub struct Steps {
    about: Option<(u64, u64, Whose)>,
    back: Option<Next>,
    forth: Option<Next>,
    /// The font's newest step that is not taken back, 0 for none.
    newest: u64,
}

impl Steps {
    fn of(&self, row: &str) -> Option<&Next> {
        if row == UNDO { self.back.as_ref() } else { self.forth.as_ref() }
    }

    /// The number of the font's step that `row` comes to.
    pub fn next(&self, row: &str) -> Option<u64> {
        self.of(row).map(|next| next.step)
    }
}

fn newest(doc: &DocState) -> u64 {
    doc.history.undo.iter().rev().find(|entry| entry.takes_back.is_none()).map_or(0, |entry| entry.step)
}

impl App {
    fn whose_steps(&self) -> Whose {
        if self.window.at_work.or(self.window.part_in_front).is_some_and(of_font_info) {
            return Whose::FontInfo;
        }
        self.read(|cx| cx.letter_with_steps().map(str::to_owned)).map_or(Whose::All, Whose::Letter)
    }

    /// Tells the engine the letter a change of the whole font, such as a kerning value, is made in.
    pub(crate) fn work_in_letter(&mut self) {
        let letter = match self.whose_steps() {
            Whose::Letter(letter) => Some(letter),
            Whose::FontInfo | Whose::All => None,
        };
        self.session.work_in(letter.as_deref());
    }

    /// The number of the font's newest step that is not taken back, 0 for none: what is typed now comes after it.
    pub(crate) fn font_step(&self) -> u64 {
        let steps = &self.window.steps;
        if steps.about.as_ref().is_some_and(|about| Some(about.0) == self.window.font && about.1 == self.changes) {
            return steps.newest;
        }
        self.doc().map_or(0, newest)
    }

    /// Asks the engine again what comes next, when the font changed or something else is in front. A drag doesn't count.
    pub(crate) fn note_steps(&mut self) {
        self.follow_changes();
        let Some(font) = self.window.font else { return };
        let about = (font, self.changes, self.whose_steps());
        if self.window.steps.about.as_ref() == Some(&about) {
            return;
        }
        let answer = self.session.query("edit.history", &about.2.with(json!({ "document": font, "limit": 1 }))).unwrap_or_else(|e| {
            log::error!("what Undo comes to: {e}");
            Value::Null
        });
        let own = |step: &Value| Some(Next { step: step.get("step")?.as_u64()?, way: Way::Own });
        let mut back = answer.get("next").and_then(|next| {
            let mut back = own(next)?;
            // Only with the changes of other letters.
            if answer.get("blocked").is_some_and(Value::is_object) {
                let label = next.get("label").and_then(Value::as_str).unwrap_or_default();
                let newest = next.get("newest").and_then(Value::as_bool) == Some(true);
                back.way = if newest { Way::Font } else { Way::Refused(label.to_owned()) };
            }
            Some(back)
        });
        let Some(doc) = self.doc() else { return };
        // Taken back for the whole font it stays with the others that Redo brings back; taken back alone it would end them.
        if let Some(back) = back.as_mut().filter(|_| !doc.history.redo.is_empty())
            && doc.history.undo.last().is_some_and(|last| last.step == back.step && about.2.alone(last))
        {
            back.way = Way::Font;
        }
        let font_redo = about.2.font_redo(doc).first().map(|entry| Next { step: entry.step, way: Way::Font });
        let forth = font_redo.or_else(|| answer.get("redo").and_then(|redo| own(redo.get(0)?)));
        let newest = answer.get("newest").map_or_else(|| newest(doc), |step| step.as_u64().unwrap_or(0));
        self.window.steps = Steps { about: Some(about), back, forth, newest };
    }

    /// Takes back or does again the step of the font that `row` comes to.
    pub(crate) fn font_step_by(&mut self, row: &str) {
        self.note_steps();
        let whose = self.window.steps.about.as_ref().map_or(Whose::All, |about| about.2.clone());
        let params = match self.window.steps.of(row).map(|next| &next.way) {
            Some(Way::Refused(label)) => {
                let words = match whose {
                    Whose::Letter(_) => format!("“{label}” changed this letter since. It is taken back in the Glyphs view."),
                    Whose::FontInfo | Whose::All => {
                        // The foot of the font's window, which can lie behind Font Info.
                        self.windows.to_front = Some(self.window.id);
                        format!("Other changes came after “{label}”. It is taken back in the Glyphs view.")
                    }
                };
                self.window.say.clone_from(&words);
                let then = |cx: &Cx<'_>| cx.desk(|_, stand| stand.front = Front::Glyphs);
                self.window.help = Some(Help { words, label: "Show Glyphs".to_owned(), then: Box::new(then) });
                return;
            }
            Some(Way::Font) => json!({}),
            Some(Way::Own) | None => whose.with(json!({})),
        };
        let command = if row == REDO { REDO } else { UNDO };
        if let Err(e) = self.execute(command, &params) {
            self.window.say = e;
        }
    }
}
