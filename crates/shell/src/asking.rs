//! What a person is asked before a file is opened or saved: which font of a collection (23.5.4), what another format would
//! lose (23.5.6), a file that changed outside. The engine knows the questions (`file.questions`); each answer brings the
//! parameters to go on with, until none is left. Then the command runs.

use egui::{RichText, ScrollArea, Ui};
use glyphcraft_kit::dialog::{Button, Dialog, Given, QUESTION, Role};
use glyphcraft_kit::engine::io::SaveFormat;
use glyphcraft_kit::{Asked, FontsInFile, Label, Look, Value, gap, json, ours, own, size, told, told_as};

use crate::app::App;
use crate::dialog::given;
use crate::files::Whose;

/// The width of a dialog with a list or a few sentences.
pub(crate) const WIDTH: f32 = 420.0;
const COLLECTION: f32 = 440.0;
const TALLEST: f32 = 320.0;
const OURS: &str = "Save as GlyphCraft";
/// The way on where a font has more masters than its format holds.
pub(crate) const SAVE_AS: &str = "Save As\u{2026}";

/// A file command that waits for an answer.
pub struct Asking {
    pub(crate) whose: Whose,
    command: &'static str,
    question: Value,
    /// The fonts of a collection, to tick.
    fonts: Option<Box<dyn FontsInFile>>,
    /// What stands in the question about what would be lost.
    body: Option<Box<dyn Asked>>,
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

    /// Whether it is about replacing the file of a recovered font, which no other app changed (23.7.1).
    fn recovered(&self, app: &App) -> bool {
        let font = self.question.get("document").and_then(Value::as_u64);
        font.and_then(|font| app.doc_of(font)).is_some_and(|doc| doc.recovered && doc.stamp_now() == doc.stamp)
    }

    fn dialog(&self, buttons: Vec<Button>, recovered: bool) -> Dialog {
        let name = text(&self.question, "title");
        match self.kind() {
            "collection" => {
                Dialog::new("collection", glyphcraft_kit::fill!("Fonts in {text}", text = text(&self.question, "file")), COLLECTION, buttons)
            }
            "losses" => {
                let format = match text(&self.question, "format") {
                    "ufo" => "UFO",
                    "ufoz" => "UFOZ",
                    "designspace" => "Designspace",
                    "glyphs" => ".glyphs",
                    "glyphspackage" => ".glyphspackage",
                    "glyphcraft" | "glyphcraftfolder" => ".glyphcraft",
                    _ => "This format",
                };
                Dialog::question("losses", glyphcraft_kit::fill!("{format} can’t keep everything", format = Label::from(format)), WIDTH, buttons)
            }
            "changedOnDisk" if recovered => {
                Dialog::question("changedOnDisk", glyphcraft_kit::fill!("Replace “{name}” with the recovered work?", name), QUESTION, buttons)
            }
            "changedOnDisk" => Dialog::question("changedOnDisk", glyphcraft_kit::fill!("“{name}” has changed on disk", name), QUESTION, buttons),
            "newerVersion" => Dialog::new("newerVersion", "File of a Newer Version", WIDTH, buttons),
            _ => Dialog::new("featureFiles", "Feature Files", WIDTH, buttons),
        }
    }

    /// The buttons, each with the answer it gives.
    fn buttons(&self) -> Vec<(Button, String)> {
        let own = |label: &str, role, id: &str| (Button::new(ours(label.to_owned()), role), id.to_owned());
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

    fn show(&mut self, ui: &mut Ui, app: &mut App) {
        let name = text(&self.question, "title").to_owned();
        match self.kind() {
            "collection" => {
                if let Some(fonts) = &mut self.fonts {
                    fonts.show(ui);
                }
            }
            "losses" => {
                if let Some(body) = &mut self.body {
                    app.with_cx(|cx| body.show(ui, cx));
                }
            }
            "changedOnDisk" if self.recovered(app) => paragraph(ui, "The file may hold work that the recovered font doesn’t have."),
            "changedOnDisk" => paragraph(ui, "Another app changed the file since it was opened. Saving replaces those changes."),
            "newerVersion" => {
                let words =
                    glyphcraft_kit::fill!("“{name}” comes from a newer version of GlyphCraft. This version can’t save these parts of it:", name);
                paragraph(ui, words);
                for key in list(&self.question, "keys").iter().filter_map(Value::as_str) {
                    paragraph(ui, own(format!("•  {key}")));
                }
            }
            _ => {
                paragraph(ui, glyphcraft_kit::fill!("Feature files that “{name}” includes are not written yet:", name));
                for file in list(&self.question, "includes") {
                    paragraph(ui, own(format!("•  {}", text(file, "include"))));
                }
            }
        }
    }
}

pub(crate) fn paragraph<'l>(ui: &mut Ui, words: impl Into<Label<'l>>) {
    ui.label(RichText::new(words.into().shown()).size(size::WORDS).color(Look::of(ui).text));
    ui.add_space(gap::xs());
}

impl App {
    /// Opens or saves, after the questions the engine has about it.
    pub(crate) fn file_command(&mut self, whose: Whose, command: &'static str, params: Value) {
        let opens = command == "file.open";
        if !opens && self.wait_to_save(whose, command, &params) {
            return;
        }
        if !opens && !whose.font.is_some_and(|font| self.in_front(font)) {
            return self.after_save(whose.window, Err("The font can’t be saved now.".to_owned()));
        }
        if !opens {
            self.hand_tabs();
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
            self.open_font(whose, &params);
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
            let kind = text(&question, "kind");
            let fonts = self.registry.fonts_in_file.filter(|_| kind == "collection").map(|make| make(&question));
            let body = self.registry.asked.filter(|_| kind == "losses").map(|make| make(&question));
            Asking { whose, command, question, fonts, body }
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
            "ours" => self.ask_save(whose, Some(SaveFormat::for_new())),
            button => {
                let shapes = asking
                    .body
                    .as_ref()
                    .is_some_and(|body| body.ticked())
                    .then(|| asking.answer("outlines"))
                    .flatten()
                    .filter(|_| button == "proceed");
                match shapes.or_else(|| asking.answer(button)) {
                    Some(params) => self.file_command(whose, command, params),
                    None => self.save_given_up(),
                }
            }
        }
    }
}

/// What failed, in the window it was about.
#[derive(Clone, Debug)]
pub(crate) struct Notice {
    window: u64,
    /// Stands over the words, which wrap under it. Without it they are the title, on one line.
    title: Option<String>,
    words: String,
    /// The font that can be saved in another format.
    save_as: Option<Whose>,
}

/// The most messages that wait to be closed.
const MOST_NOTICES: usize = 8;

impl App {
    /// Says why the font of `window` was not saved, until the person closes it.
    pub(crate) fn not_saved(&mut self, window: u64, words: String) {
        let font = self.window_mut(window).and_then(|window| window.font);
        let title = font.and_then(|font| self.doc_of(font)).map(|doc| format!("“{}” isn’t saved", doc.shown_name()));
        self.notice(window, title, words);
    }

    /// Says what failed, until the person closes it.
    pub(crate) fn notice(&mut self, window: u64, title: Option<String>, words: String) {
        if self.notices.len() < MOST_NOTICES && !self.notices.iter().any(|notice| notice.words == words) {
            let font = self.window_mut(window).and_then(|window| window.font);
            // The format is the fault then, so another one is the way on.
            let another = font.and_then(|font| self.too_many_for_ufo(font)).is_some_and(|why| words.contains(&why));
            self.notices.push(Notice { window, title, words, save_as: another.then_some(Whose { window, font }) });
        }
        self.ctx.request_repaint();
    }
}

/// Shows the first message that waits to be closed, in the window it was about.
pub fn show_notice(ui: &mut Ui, app: &mut App) {
    let Some(Notice { window, title, words, save_as }) = app.notices.first().cloned() else { return };
    if window != app.window.id && app.windows.order.contains(&window) {
        return;
    }
    let buttons = match save_as {
        Some(_) => vec![Button::cancel(), Button::action(SAVE_AS)],
        None => vec![Button::new("OK", Role::Action)],
    };
    let (title, body) = match title {
        Some(title) => (title, Some(words)),
        None => (words, None),
    };
    let asked = Dialog::question("notice", told_as(&title), QUESTION, buttons);
    let given = dialog(ui, &asked, |ui| {
        if let Some(body) = &body {
            paragraph(ui, told_as(body));
        }
    });
    if !matches!(given, Given::Nothing) {
        app.notices.remove(0);
        if let (Some(whose), Given::Button(1)) = (save_as, given) {
            app.ask_save(whose, None);
        }
        app.ctx.request_repaint();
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
    let asked = asking.dialog(buttons, asking.recovered(app));
    // The list of fonts scrolls by itself.
    let given = match asking.kind() {
        "collection" => crate::dialog::given(ui, &asked, &mut |ui| asking.show(ui, app)),
        _ => dialog(ui, &asked, |ui| asking.show(ui, app)),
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
