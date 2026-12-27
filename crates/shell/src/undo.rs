//! 1.3.9 and 12.1.7: whose step Undo and Redo come to. An open letter has steps of its own, Font Info those of the font, and
//! the Glyphs view all of them. The engine keeps the one history and says what comes next for each.

use glyphcraft_kit::{Cx, Front, Value, json};

use crate::app::App;
use crate::rows::{REDO, UNDO};
use crate::window::Help;

/// The number of the window Font Info.
const FONT_INFO: &str = "22.1";

#[derive(Clone, Debug, PartialEq)]
enum Whose {
    Letter(String),
    /// The font without its letters.
    Info,
    All,
}

#[derive(Clone, Debug, PartialEq)]
enum Way {
    /// A step of whom it is asked for.
    Own,
    /// The font's newest step, or the one taken back last: nothing else goes with it.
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

impl App {
    fn whose_steps(&self) -> Whose {
        if self.window.part_in_front == Some(FONT_INFO) {
            return Whose::Info;
        }
        self.read(|cx| cx.letter_with_steps().map(str::to_owned)).map_or(Whose::All, Whose::Letter)
    }

    /// The letter a change of the whole font, such as a kerning value, is made in.
    pub(crate) fn letter_worked_in(&self) -> Option<String> {
        match self.whose_steps() {
            Whose::Letter(letter) => Some(letter),
            Whose::Info | Whose::All => None,
        }
    }

    /// Asks the engine again what comes next, when the font changed or something else is in front. A drag doesn't count.
    pub(crate) fn note_steps(&mut self) {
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
        let back = answer.get("next").and_then(|next| {
            let mut back = own(next)?;
            // Only with the changes of other letters.
            if answer.get("blocked").is_some_and(Value::is_object) {
                let label = next.get("label").and_then(Value::as_str).unwrap_or_default();
                let newest = next.get("newest").and_then(Value::as_bool) == Some(true);
                back.way = if newest { Way::Font } else { Way::Refused(label.to_owned()) };
            }
            Some(back)
        });
        let forth = answer.get("redo").and_then(|redo| own(redo.get(0)?)).or_else(|| {
            let step = self.read(|cx| cx.font_redo().map(|entry| entry.step))?;
            matches!(about.2, Whose::Letter(_)).then_some(Next { step, way: Way::Font })
        });
        self.window.steps = Steps { about: Some(about), back, forth };
    }

    /// Takes back or does again the step of the font that `row` comes to.
    pub(crate) fn font_step_by(&mut self, row: &str) {
        self.note_steps();
        let whose = self.window.steps.about.as_ref().map_or(Whose::All, |about| about.2.clone());
        let params = match self.window.steps.of(row).map(|next| &next.way) {
            Some(Way::Refused(label)) => {
                let words = match whose {
                    Whose::Letter(_) => format!("“{label}” changed this letter since. It is taken back in the Glyphs view."),
                    Whose::Info | Whose::All => format!("Other changes came after “{label}”. It is taken back in the Glyphs view."),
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

impl Whose {
    /// `params` for these steps.
    fn with(&self, mut params: Value) -> Value {
        if let Some(map) = params.as_object_mut() {
            match self {
                Whose::Letter(letter) => map.insert("glyph".to_owned(), json!(letter)),
                Whose::Info => map.insert("scope".to_owned(), json!("font")),
                Whose::All => None,
            };
        }
        params
    }
}
