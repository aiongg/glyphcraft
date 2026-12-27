//! 23.2.2 Glyphs already there: one question for all of them.

use egui::{Label, RichText, ScrollArea};
use glyphcraft_kit::{Cx, Look, Part, Ui, gap, size};

use super::add_glyphs;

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
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // A thousand names are enough to know what is meant; the rest is counted.
            let mut text = question.names.iter().take(1000).map(String::as_str).collect::<Vec<_>>().join(", ");
            if question.names.len() > 1000 {
                text.push_str(&format!(" and {} more", question.names.len() - 1000));
            }
            ui.add(Label::new(RichText::new(text).size(size::SMALL).color(look.quiet)).wrap());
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
