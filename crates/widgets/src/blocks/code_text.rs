//! Lines of code to read, on paper. Six are seen; more scroll. A line that is cut, or has a remark, says so under the pointer.

use egui::{Align2, Color32, FontId, Role, Sense, Ui, WidgetInfo, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Look, gap, own, size, told, way};

use super::{CUT, rows};

const SEEN: usize = 6;
const LINE: f32 = 20.0;

pub struct CodeText<'a> {
    name: &'a str,
    lines: &'a [String],
    remarks: &'a [String],
}

impl<'a> CodeText<'a> {
    /// `name` says what it is, to those who can't see it.
    pub fn new(name: &'a str, lines: &'a [String]) -> CodeText<'a> {
        CodeText { name, lines, remarks: &[] }
    }

    /// What the pointer over each line tells: sentences of the app, kept in English.
    pub fn remarks(self, remarks: &'a [String]) -> CodeText<'a> {
        CodeText { remarks, ..self }
    }

    pub fn show(self, ui: &mut Ui) {
        let count = self.lines.len();
        let seen = if count > SEEN { SEEN as f32 + CUT } else { count.max(1) as f32 };
        rows(ui, self.name, seen * LINE + 2.0 * gap::s(), gap::s(), LINE, count, |ui, at, rect| {
            let Some(text) = self.lines.get(at) else { return };
            let place = rect.shrink2(vec2(gap::m(), 0.0));
            let font = FontId::monospace(size::WORDS);
            let long = ui.painter().layout_no_wrap(text.clone(), font.clone(), Color32::PLACEHOLDER).size().x;
            // Code begins at the left in every language.
            way::as_it_is(|| words_in(ui, place, own(text), font, Look::of(ui).ink, Align2::LEFT_CENTER));
            let response = ui.interact(rect, ui.scope_id().with((self.name, at)), Sense::HOVER);
            response.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, text));
            let remark = self.remarks.get(at).filter(|remark| !remark.is_empty()).map(|remark| told(remark));
            let cut = Some(text.as_str()).filter(|_| long > place.width());
            let lines: Vec<&str> = cut.into_iter().chain(remark.as_deref()).collect();
            if !lines.is_empty() {
                response.on_hover_text(lines.join("\n"));
            }
        });
    }
}
