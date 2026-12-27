//! What a person is asked before a file is opened or saved: which font of a collection (23.5.4), what another format would
//! lose (23.5.6), a file that changed outside. The engine knows the questions (`file.questions`); each answer brings the
//! parameters to go on with, until none is left. Then the command runs.

use craft::ui::contract::{Bind, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::sections::{DialogRole, FooterButton};
use egui::{RichText, ScrollArea, Ui};
use glyphcraft_kit::engine::io::SaveFormat;
use glyphcraft_kit::{Look, Value, controls, gap, json, size};

use crate::app::App;
use crate::files::Whose;

const WIDTH: f32 = 420.0;
const TALLEST: f32 = 320.0;
const OURS: &str = "Save in Our Format";
const SHAPES: &str = "Draw as Shapes";

/// A file command that waits for an answer.
pub struct Asking {
    whose: Whose,
    command: &'static str,
    question: Value,
    /// The fonts ticked in a collection.
    ticked: Vec<usize>,
    /// The smart parts are saved as shapes.
    shapes: bool,
}

pub(crate) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(crate) fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

impl Asking {
    fn kind(&self) -> &str {
        text(&self.question, "kind")
    }

    /// The parameters the answer `id` brings; `None` for one that stops.
    fn answer(&self, id: &str) -> Option<Value> {
        let answer = list(&self.question, "answers").iter().find(|answer| text(answer, "id") == id)?;
        answer.get("params").filter(|params| !params.is_null()).cloned()
    }

    fn title(&self) -> &'static str {
        match self.kind() {
            "collection" => "Which Font to Open",
            "losses" => "What Would Be Lost",
            "changedOnDisk" => "File Changed Outside",
            "newerVersion" => "File of a Newer Version",
            _ => "Feature Files",
        }
    }

    /// The buttons: what each says, its place, and the answer it gives.
    fn buttons(&self) -> Vec<(String, DialogRole, String)> {
        let own = |label: &str, role, id: &str| (label.to_owned(), role, id.to_owned());
        match self.kind() {
            "collection" => vec![own("Cancel", DialogRole::Cancel, "cancel"), own("Open", DialogRole::Accept, "open")],
            "losses" => vec![
                own("Save Anyway", DialogRole::Other, "proceed"),
                own("Cancel", DialogRole::Cancel, "cancel"),
                own(OURS, DialogRole::Accept, "ours"),
            ],
            _ => {
                let role = |id: &str, at: usize| match id {
                    "cancel" => DialogRole::Cancel,
                    _ if at == 0 => DialogRole::Accept,
                    _ => DialogRole::Other,
                };
                let answers = list(&self.question, "answers").iter().enumerate();
                answers.map(|(at, answer)| own(text(answer, "label"), role(text(answer, "id"), at), text(answer, "id"))).collect()
            }
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        let name = text(&self.question, "title").to_owned();
        match self.kind() {
            "collection" => {
                let names: Vec<String> = list(&self.question, "answers").iter().map(|answer| text(answer, "label").to_owned()).collect();
                let count = list(&self.question, "members").len();
                for (at, name) in names.iter().take(count).enumerate() {
                    // Two fonts of a collection can have the same name.
                    if let Some(on) = ui.push_id(at, |ui| controls::check(ui, name, self.ticked.contains(&at))).inner {
                        self.ticked.retain(|ticked| *ticked != at);
                        if on {
                            self.ticked.push(at);
                        }
                    }
                }
            }
            "losses" => {
                paragraph(ui, &format!("This format can’t keep everything in “{name}”:"));
                for loss in list(&self.question, "losses") {
                    paragraph(ui, &format!("•  {}", lost(loss)));
                }
                if self.question.get("smartComponents").and_then(Value::as_u64).unwrap_or(0) > 0
                    && let Some(on) = controls::check(ui, SHAPES, self.shapes)
                {
                    self.shapes = on;
                }
            }
            "changedOnDisk" => {
                paragraph(ui, &format!("Another app changed the file of “{name}” since it was opened. Saving replaces those changes."))
            }
            "newerVersion" => {
                paragraph(ui, &format!("“{name}” comes from a newer version of GlyphCraft. This version can’t save these parts of it:"));
                for key in list(&self.question, "keys").iter().filter_map(Value::as_str) {
                    paragraph(ui, &format!("•  {key}"));
                }
            }
            _ => {
                paragraph(ui, &format!("Feature files that “{name}” includes are not written yet:"));
                for file in list(&self.question, "includes") {
                    paragraph(ui, &format!("•  {}", text(file, "path")));
                }
            }
        }
    }
}

/// One line of what a format can't keep, in the words of the window, with the first letters it is about.
fn lost(loss: &Value) -> String {
    const FEW: usize = 3;
    let what = text(loss, "what");
    let words = if let Some(kept) = what.strip_suffix(", kept in the glyph lib, which other UFO tools ignore") {
        format!("{kept}, which other apps don’t read in a UFO")
    } else if what.starts_with("keys read from that format") {
        "data of another app, which this format has no place for".to_owned()
    } else {
        what.to_owned()
    };
    let glyphs: Vec<&str> = list(loss, "glyphs").iter().filter_map(Value::as_str).collect();
    let all = loss.get("glyphCount").and_then(Value::as_u64).map_or(glyphs.len(), |count| usize::try_from(count).unwrap_or(usize::MAX));
    let named = glyphs.iter().take(FEW).copied().collect::<Vec<_>>().join(", ");
    match all.saturating_sub(FEW) {
        _ if glyphs.is_empty() => words,
        0 => format!("{words}: {named}"),
        more => format!("{words}: {named} and {more} more"),
    }
}

pub(crate) fn paragraph(ui: &mut Ui, words: &str) {
    ui.label(RichText::new(words).size(size::WORDS).color(Look::of(ui).text));
    ui.add_space(gap::XS);
}

impl App {
    /// Opens or saves, after the questions the engine has about it.
    pub(crate) fn file_command(&mut self, whose: Whose, command: &'static str, params: Value) {
        let opens = command == "file.open";
        if !opens && !whose.font.is_some_and(|font| self.in_front(font)) {
            return self.after_save(whose.window, Err("The font can’t be saved now.".to_owned()));
        }
        if !opens && self.save_beside(whose, command, &params) {
            return;
        }
        let asked = self.session.query("file.questions", &json!({ "command": command, "params": params }));
        // What the engine can't ask about, the command itself refuses with a reason.
        let questions = asked.map(|reply| list(&reply, "questions").to_vec()).unwrap_or_default();
        if !questions.is_empty() {
            self.ask_about(whose, command, questions);
        } else if opens {
            self.open_with(command, &params);
        } else {
            let done = self.execute_on(whose.font, command, &params).map(|_| ());
            if done.is_err() {
                self.save_failed(whose.font);
            }
            self.after_save(whose.window, done);
        }
    }

    /// Asks the first of the `questions` the engine has about a file command; the answer runs it again.
    pub(crate) fn ask_about(&mut self, whose: Whose, command: &'static str, questions: Vec<Value>) {
        let asking = questions.into_iter().next().map(|question| Asking { whose, command, question, ticked: vec![0], shapes: false });
        self.asking.extend(asking);
    }

    fn answered(&mut self, asking: &Asking, button: &str) {
        let (whose, command) = (asking.whose, asking.command);
        match button {
            "open" => {
                let chosen = list(&asking.question, "answers").iter().enumerate().filter(|(at, _)| asking.ticked.contains(at));
                let chosen: Vec<Value> = chosen.filter_map(|(_, answer)| answer.get("params").filter(|params| !params.is_null()).cloned()).collect();
                for params in chosen {
                    self.file_command(whose, command, params);
                }
            }
            "ours" => self.ask_save(whose, Some(SaveFormat::Native)),
            button => {
                let shapes = asking.shapes.then(|| asking.answer("outlines")).flatten().filter(|_| button == "proceed");
                match shapes.or_else(|| asking.answer(button)) {
                    Some(params) => self.file_command(whose, command, params),
                    None => self.save_given_up(),
                }
            }
        }
    }
}

/// Shows the first question, in the window that asked; in the one in hand when that is gone.
pub fn show(ui: &mut Ui, app: &mut App) {
    let Some(window) = app.asking.first().map(|asking| asking.whose.window) else { return };
    if window != app.window.id && app.windows.order.contains(&window) {
        return;
    }
    let mut asking = app.asking.remove(0);
    let buttons = asking.buttons();
    let footer: Vec<FooterButton> = buttons.iter().map(|(label, role, _)| FooterButton::new(label.clone(), *role)).collect();
    let given = dialog(ui, asking.title(), footer, |ui| asking.show(ui));
    match given {
        Given::Button(at) => {
            if let Some((_, _, id)) = buttons.get(at) {
                app.answered(&asking, id);
            }
        }
        Given::Closed => app.save_given_up(),
        Given::Nothing => app.asking.insert(0, asking),
    }
}

/// What a person did with a question in this frame.
pub(crate) enum Given {
    Nothing,
    /// Pressed the button with this place among those given.
    Button(usize),
    Closed,
}

/// Asks something in a dialog of the usual width.
pub(crate) fn dialog(ui: &mut Ui, title: &str, buttons: Vec<FooterButton>, mut body: impl FnMut(&mut Ui)) -> Given {
    // Without a state of its own the dialog would remember that it was closed, and the next question would not show.
    let mut open = true;
    let shown = Dialog::new(title.to_owned()).opened(Bind::bound(&mut open)).buttons(buttons).show(ui, |ui, _| {
        ui.set_width(WIDTH);
        ScrollArea::vertical().max_height(TALLEST).auto_shrink([false, true]).show(ui, &mut body);
    });
    match shown.picked {
        Some(at) => Given::Button(at),
        None if shown.closed.is_some() => Given::Closed,
        None => Given::Nothing,
    }
}
