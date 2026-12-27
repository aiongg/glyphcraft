//! 23.2.2 Glyphs already there: one question for all of them.

use egui::{Align2, FontId, Label, RichText, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Cx, Look, Part, Ui, gap, size};
use glyphcraft_widgets::copied_glyphs::{COMMAND, Existing, paste_with};
use glyphcraft_widgets::form;

use super::{add_glyphs, picture};

/// The height of one glyph of the list.
const ROW: f32 = 30.0;

pub struct Already;

fn pastes(cx: &Cx<'_>) -> bool {
    cx.stand.question.as_ref().is_some_and(|question| question.command == COMMAND)
}

impl Part for Already {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(question) = &cx.stand.question else { return };
        let look = Look::of(ui);
        let head = match question.names.len() {
            1 => "This glyph is already in the font:".to_owned(),
            count => format!("These {count} glyphs are already in the font:"),
        };
        ui.add(Label::new(RichText::new(head).color(look.text)).wrap());
        ui.add_space(gap::S);
        let drawn = cx.doc().zip(cx.master());
        let (list, height) = form::listing(ui, ROW, question.names.len());
        list.show_rows(ui, height, question.names.len(), |ui, shown| {
            for name in question.names.get(shown).unwrap_or_default() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                let (place, rest) = rect.split_left_right_at_x(rect.left() + ROW);
                if let Some((doc, master)) = drawn {
                    let code = doc.font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied());
                    picture(ui, place, cx.letters, doc, name, master, code.and_then(char::from_u32));
                }
                let name_place = rest.shrink2(vec2(gap::S, 0.0));
                words_in(ui, name_place, name, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
            }
        });
    }

    /// The last button is the one on Return: *Keep Existing*, and *Add Copy* when pasting. So the two change places then.
    fn label(&self, button: &str, cx: &Cx<'_>) -> Option<String> {
        match (button, pastes(cx)) {
            ("Add Copy", false) => Some(String::new()),
            ("Add Copy", true) => Some("Keep Existing".to_owned()),
            ("Keep Existing", true) => Some("Add Copy".to_owned()),
            _ => None,
        }
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let pastes = pastes(cx);
        let answer = match button {
            "Replace" => Some(Existing::Replace),
            "Add Copy" => Some(Existing::Keep),
            "Keep Existing" if pastes => Some(Existing::Copy),
            "Keep Existing" => Some(Existing::Keep),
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
