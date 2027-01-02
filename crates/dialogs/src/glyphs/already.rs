//! 23.2.2 Glyphs already there: one question for all of them.

use glyphcraft_kit::dialog::{PAD, QUESTION};
use glyphcraft_kit::{Cx, Label, Part, Room, Ui, own};
use glyphcraft_widgets::blocks::{Drawn, GlyphStrip, Sign, grouped};
use glyphcraft_widgets::copied_glyphs::{COMMAND, Existing, paste_with};

use super::{add_glyphs, sign};

#[derive(Default)]
pub struct Already {
    /// The glyphs of the question.
    signs: Vec<Sign>,
    /// The glyphs are pasted: there is one button more.
    pasted: bool,
}

fn pastes(cx: &Cx<'_>) -> bool {
    cx.stand.question.as_ref().is_some_and(|question| question.command == COMMAND)
}

impl Part for Already {
    fn title(&mut self, cx: &Cx<'_>) -> Option<Label<'static>> {
        self.pasted = pastes(cx);
        Some(match cx.stand.question.as_ref()?.names.len() {
            1 => Label::from("1 glyph already exists"),
            count => glyphcraft_kit::fill!("{count} glyphs already exist", count = grouped(count as u64)),
        })
    }

    fn room(&self) -> Room {
        Room::Wide(if self.pasted { QUESTION + PAD } else { QUESTION })
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some((question, font)) = cx.stand.question.as_ref().zip(cx.font()) else { return };
        if !self.signs.iter().map(|sign| &sign.name).eq(&question.names) {
            self.signs = question.names.iter().map(|name| sign(font, name, String::new())).collect();
        }
        GlyphStrip::new(&self.signs).show_large(ui, Drawn::of(cx));
    }

    /// The last button is the one on Return: *Keep*, and *Add Copy* when pasting. So the two change places then.
    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<Label<'static>> {
        match (button, pastes(cx)) {
            ("Add Copy", false) => Some(own("")),
            ("Add Copy", true) => Some(Label::from("Keep")),
            ("Keep", true) => Some(Label::from("Add Copy")),
            _ => None,
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let pastes = pastes(cx);
        let answer = match button {
            "Replace" => Some(Existing::Replace),
            "Add Copy" => Some(Existing::Keep),
            "Keep" if pastes => Some(Existing::Copy),
            "Keep" => Some(Existing::Keep),
            _ => None,
        };
        if let (Some(answer), Some(question)) = (answer, &cx.stand.question) {
            let params = question.params.clone();
            if pastes {
                cx.work(move |session, _, stand| paste_with(session, stand, &params, answer));
            } else {
                add_glyphs(cx, question.command, params, if answer == Existing::Replace { "replace" } else { "keep" });
            }
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}
