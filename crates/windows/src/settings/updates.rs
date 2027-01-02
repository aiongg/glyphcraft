//! The page Updates.

use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use egui::{Ui, vec2};
use glyphcraft_kit::controls::{button, words};
use glyphcraft_kit::updates::{Answer, look};
use glyphcraft_kit::{Cx, Look, Value, gap, own, size, told_as};

use super::{row, setting, switch};

/// 23.7.3 New Version.
const NEW_VERSION: &str = "23.7.3";
/// How often the page looks whether the answer is there.
const AGAIN: Duration = Duration::from_millis(200);

/// What Check Now came to, kept in English.
#[derive(Default)]
pub struct Check {
    waits: Option<Receiver<Answer>>,
    words: String,
}

impl Check {
    pub fn leave(&mut self) {
        *self = Check::default();
    }

    fn start(&mut self, tests: bool) {
        let Some(look) = look() else { return };
        let (answer, answers) = channel();
        std::thread::spawn(move || {
            // Nobody takes it when the page was left.
            let _ = answer.send(look(tests));
        });
        (self.waits, self.words) = (Some(answers), "Looking…".to_owned());
    }

    fn follow(&mut self, ui: &Ui, cx: &Cx<'_>) {
        let Some(waits) = &self.waits else { return };
        let Ok(answer) = waits.try_recv() else {
            ui.ctx().request_repaint_after(AGAIN);
            return;
        };
        self.waits = None;
        self.words = match answer {
            Answer::UpToDate => "GlyphCraft is up to date".to_owned(),
            Answer::Newer => {
                cx.open(NEW_VERSION);
                "There is a new version".to_owned()
            }
            Answer::Failed(words) => words,
        };
    }
}

pub fn show(ui: &mut Ui, cx: &Cx<'_>, all: &[Value], check: &mut Check) {
    ui.spacing_mut().item_spacing = vec2(10.0, gap::m());
    check.follow(ui, cx);
    let tests = setting(all, "updates.testVersions").and_then(|one| one.get("value")).and_then(Value::as_bool) == Some(true);
    row(ui, own("GlyphCraft"), size::control(), |ui| {
        let version = env!("CARGO_PKG_VERSION");
        let (font, ink) = (egui::FontId::proportional(size::WORDS), Look::of(ui).text);
        let wide = ui.fonts_mut(|fonts| fonts.layout_no_wrap(version.to_owned(), font, ink).size().x);
        let (rect, response) = ui.allocate_exact_size(vec2(wide.ceil() + gap::m(), size::control()), egui::Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, version));
        words(ui, rect, own(version), Look::of(ui).text);
        if button(ui, "Check Now") && check.waits.is_none() {
            check.start(tests);
        }
        if !check.words.is_empty() {
            let said = told_as(&check.words);
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::control()), egui::Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said.shown()));
            words(ui, rect, &said, Look::of(ui).quiet);
            response.on_hover_text(said.shown());
        }
    });
    row(ui, "", size::control(), |ui| switch(ui, cx, all, "Check Automatically", "updates.checkAutomatically"));
    row(ui, "", size::control(), |ui| switch(ui, cx, all, "Include Test Versions", "updates.testVersions"));
}
