//! 20.1.7 Lines: the lines of the tab, each as it reads in its master, with the master and the size under it. A click goes
//! there.

use egui::{Align2, FontId, Rect, ScrollArea, pos2, vec2};
use glyphcraft_kit::controls::{fresh, list_row, words_in};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::{Caret, Cx, Direction, Look, Part, Place, Tool, Ui, Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;

/// The height of a row, and that of its picture.
const ROW: f32 = 60.0;
const PICTURE: f32 = 42.0;
/// How much smaller a picture gets to show the whole of a long line, before its end is cut off.
const SHRINK: f32 = 0.6;
/// The most letters of a line that are pictured and named; a row has no room for more.
const MOST_LETTERS: usize = 60;

#[derive(Default)]
pub struct Lines {
    /// Where the letters of each line stand.
    set: Vec<Asked>,
}

impl Part for Lines {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        let Some(tab) = cx.tab().filter(|tab| !tab.is_empty()) else {
            ui.label(egui::RichText::new("Press T and type").color(Look::of(ui).quiet));
            return;
        };
        let lines = tab.lines();
        self.set.resize_with(lines.len(), Asked::default);
        let now = if cx.tool() == Tool::Text { tab.caret().line } else { tab.line_now() };
        ui.spacing_mut().item_spacing = vec2(0.0, gap::XS);
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, lines.len(), |ui, seen| {
            for at in seen {
                let Some((line, set)) = lines.get(at).zip(self.set.get(at)) else { continue };
                let (rect, response) = list_row(ui, ("line", at), at == now, ROW);
                let look = Look::of(ui);
                let first = doc.font.masters.first().map(|master| master.id.as_str());
                let Some(master) = line.master.as_deref().filter(|id| doc.font.master(id).is_ok()).or(first) else { continue };
                let letters: Vec<&str> = line.letters.iter().take(MOST_LETTERS).map(String::as_str).collect();
                let masters: Vec<Option<&String>> = (0..letters.len()).map(|at| line.own.get(&at).filter(|id| doc.font.master(id).is_ok())).collect();
                let picture = Rect::from_min_size(rect.min, vec2(rect.width(), PICTURE));
                let (script, language) = tab.features.language.clone().unzip();
                let mut question = json!({"glyphs": letters, "master": master, "masters": masters, "target": "master",
                    "features": tab.features.on, "script": script, "language": language, "bidi": tab.direction == Direction::Automatic});
                let direction = match tab.direction {
                    Direction::Automatic => None,
                    Direction::LeftToRight => Some("ltr"),
                    Direction::RightToLeft => Some("rtl"),
                };
                if let (Some(question), Some(direction)) = (question.as_object_mut(), direction) {
                    question.insert("direction".to_owned(), json!(direction));
                }
                if !letters.is_empty()
                    && let Some(answer) = set.get(ui, cx, "preview.line", &question)
                {
                    paint(ui, cx, doc, master, picture, &answer);
                }
                let under = rect.with_min_y(picture.bottom());
                let under = under.with_max_y(under.bottom() - gap::XS);
                let name = doc.font.master(master).map_or("", |master| master.name.as_str());
                let font = FontId::proportional(size::SMALL);
                words_in(ui, under.with_max_x(under.right() - gap::XL * 2.0), name, font.clone(), look.quiet, Align2::LEFT_CENTER);
                words_in(ui, under.with_min_x(under.right() - gap::XL * 2.0), &trimmed(line.size, 0), font, look.quiet, Align2::RIGHT_CENTER);
                let text: String = letters.iter().map(|letter| written(doc, letter)).collect();
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, at == now, &text));
                if response.clicked() && fresh(ui) {
                    cx.change_tab(move |tab| {
                        tab.open_at(Place { line: at, letter: 0 });
                        tab.set_caret(Caret { line: at, at: 0 });
                    });
                }
            }
        });
    }
}

/// The letters of a line as they stand, at the left of `room`; those of a line from right to left end at its right.
fn paint(ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, room: Rect, answer: &Value) {
    let upm = f32::from(doc.font.units_per_em.max(1));
    let full = room.height() / (upm * 1.35);
    let length = answer["extent"].get(1).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let scale = (room.width() / length.max(1.0)).clamp(full * SHRINK, full);
    let baseline = room.top() + room.height() * 0.74;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
    let right_to_left = answer["direction"].as_str() == Some("rtl");
    let start = if right_to_left { room.right() - length * scale } else { room.left() };
    let ink = Look::of(ui).ink;
    for item in answer["items"].as_array().into_iter().flatten() {
        let (Some(glyph), Some(x)) = (item["glyph"].as_str(), item["x"].as_f64()) else { continue };
        let left = start + x as f32 * scale;
        if left > room.right() {
            continue;
        }
        let at = pos2(left, baseline - item["y"].as_f64().unwrap_or(0.0) as f32 * scale);
        cx.letters.paint(&painter, doc, glyph, item["source"].as_str().unwrap_or(master), at, scale, ink);
    }
}

/// A letter as text: its character, or `/name` where it has none.
fn written(doc: &DocState, name: &str) -> String {
    let code = doc.font.glyph(name).and_then(|glyph| glyph.unicodes.first().copied());
    match code.and_then(char::from_u32).filter(|letter| !letter.is_control()) {
        Some(letter) => letter.to_string(),
        None => format!("/{name} "),
    }
}
