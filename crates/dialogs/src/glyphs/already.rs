//! 23.2.2 Glyphs already there: one question for all of them.

use egui::{Align2, FontId, Label, RichText, Sense, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Cx, Look, Part, Ui, gap, size};
use glyphcraft_widgets::form;

use super::{add_glyphs, picture};

/// The height of one glyph of the list.
const ROW: f32 = 30.0;

pub struct Already;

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

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let answer = match button {
            "Replace" => Some("replace"),
            "Keep Existing" => Some("keep"),
            _ => None,
        };
        if let (Some(answer), Some(question)) = (answer, &cx.stand.question) {
            add_glyphs(cx, question.command, question.params.clone(), answer);
        }
        cx.desk(|_, stand| stand.question = None);
        true
    }
}
