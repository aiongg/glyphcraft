//! What a person is asked before a file is opened or saved: which font of a collection (23.5.4), what another format would
//! lose (23.5.6), a file that changed outside. The engine knows the questions (`file.questions`); each answer brings the
//! parameters to go on with, until none is left. Then the command runs.

use egui::{RichText, ScrollArea, Ui};
use glyphcraft_kit::dialog::{Button, Dialog, Given, QUESTION, Role};
use glyphcraft_kit::engine::io::SaveFormat;
use glyphcraft_kit::{FontsInFile, Look, Value, controls, gap, json, size};

use crate::app::App;
use crate::dialog::given;
use crate::files::Whose;

/// The width of a dialog with a list or a few sentences.
pub(crate) const WIDTH: f32 = 420.0;
const COLLECTION: f32 = 440.0;
const TALLEST: f32 = 320.0;
const OURS: &str = "Save in Our Format";
const SHAPES: &str = "Draw as Shapes";

/// A file command that waits for an answer.
pub struct Asking {
    whose: Whose,
    command: &'static str,
    question: Value,
    /// The fonts of a collection, to tick.
    fonts: Option<Box<dyn FontsInFile>>,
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

    fn dialog(&self, buttons: Vec<Button>) -> Dialog {
        let name = text(&self.question, "title");
        match self.kind() {
            "collection" => Dialog::new("collection", format!("Fonts in {}", text(&self.question, "file")), COLLECTION, buttons),
            "losses" => Dialog::question("losses", format!("This format can’t keep everything in “{name}”"), WIDTH, buttons),
            "changedOnDisk" => Dialog::question("changedOnDisk", format!("“{name}” has changed on disk"), QUESTION, buttons),
            "newerVersion" => Dialog::new("newerVersion", "File of a Newer Version", WIDTH, buttons),
            _ => Dialog::new("featureFiles", "Feature Files", WIDTH, buttons),
        }
    }

    /// The buttons, each with the answer it gives.
    fn buttons(&self) -> Vec<(Button, String)> {
        let own = |label: &str, role, id: &str| (Button::new(label, role), id.to_owned());
        match self.kind() {
            "collection" => {
                let mut buttons = vec![own("Cancel", Role::Cancel, "cancel"), own("Open", Role::Action, "open")];
                let none = self.fonts.as_ref().is_some_and(|fonts| fonts.taken().is_empty());
                if let Some((open, _)) = buttons.last_mut() {
                    open.ready = !none;
                }
                buttons
            }
            "losses" => {
                vec![own("Save Anyway", Role::Loses, "proceed"), own("Cancel", Role::Cancel, "cancel"), own(OURS, Role::Action, "ours")]
            }
            kind => {
                let on_disk = kind == "changedOnDisk";
                let role = |id: &str, at: usize| match id {
                    "cancel" if on_disk => Role::Action,
                    "cancel" => Role::Cancel,
                    _ if on_disk => Role::Loses,
                    _ if at == 0 => Role::Action,
                    _ => Role::Other,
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
                if let Some(fonts) = &mut self.fonts {
                    fonts.show(ui);
                }
            }
            "losses" => {
                for loss in list(&self.question, "losses") {
                    paragraph(ui, &format!("•  {}", lost(loss)));
                }
                if self.question.get("smartComponents").and_then(Value::as_u64).unwrap_or(0) > 0
                    && let Some(on) = controls::check(ui, SHAPES, self.shapes)
                {
                    self.shapes = on;
                }
            }
            "changedOnDisk" => paragraph(ui, "Another app changed the file since it was opened. Saving replaces those changes."),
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
        let asking = questions.into_iter().next().map(|question| {
            let collection = question.get("kind").and_then(Value::as_str) == Some("collection");
            let fonts = self.registry.fonts_in_file.filter(|_| collection).map(|make| make(&question));
            Asking { whose, command, question, fonts, shapes: false }
        });
        self.asking.extend(asking);
    }

    fn answered(&mut self, asking: &Asking, button: &str) {
        let (whose, command) = (asking.whose, asking.command);
        match button {
            "open" => {
                let taken = asking.fonts.as_ref().map_or_else(|| vec![0], |fonts| fonts.taken());
                let chosen = list(&asking.question, "answers").iter().enumerate().filter(|(at, _)| taken.contains(at));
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
    let (buttons, ids): (Vec<_>, Vec<_>) = asking.buttons().into_iter().unzip();
    let asked = asking.dialog(buttons);
    // The list of fonts scrolls by itself.
    let given = match asking.kind() {
        "collection" => crate::dialog::given(ui, &asked, &mut |ui| asking.show(ui)),
        _ => dialog(ui, &asked, |ui| asking.show(ui)),
    };
    match given {
        Given::Button(at) => {
            if let Some(id) = ids.get(at) {
                app.answered(&asking, id);
            }
        }
        Given::Closed => app.save_given_up(),
        Given::Nothing => app.asking.insert(0, asking),
    }
}

/// Shows a dialog or a question whose content scrolls when there is much of it.
pub(crate) fn dialog(ui: &mut Ui, asked: &Dialog, mut body: impl FnMut(&mut Ui)) -> Given {
    given(ui, asked, &mut |ui| {
        ScrollArea::vertical().max_height(TALLEST).auto_shrink([false, true]).show(ui, &mut body);
    })
}
