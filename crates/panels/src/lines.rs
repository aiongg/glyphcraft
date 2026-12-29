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
    /// Where the letters of each line stand: one answer for each stretch between characters the font lacks.
    set: Vec<Vec<Asked>>,
}

impl Part for Lines {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(doc) = cx.doc() else { return };
        let Some(tab) = cx.tab().filter(|tab| !tab.is_empty()) else {
            ui.label(egui::RichText::new("Press T and type").color(Look::of(ui).quiet));
            return;
        };
        let lines = tab.lines();
        self.set.resize_with(lines.len(), Vec::new);
        let now = if cx.tool() == Tool::Text { tab.caret().line } else { tab.line_now() };
        ui.spacing_mut().item_spacing = vec2(0.0, gap::XS);
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, lines.len(), |ui, seen| {
            for at in seen {
                let Some((line, set)) = lines.get(at).zip(self.set.get_mut(at)) else { continue };
                let (rect, response) = list_row(ui, ("line", at), at == now, ROW);
                let look = Look::of(ui);
                let first = doc.font.masters.first().map(|master| master.id.as_str());
                let Some(master) = line.master.as_deref().filter(|id| doc.font.master(id).is_ok()).or(first) else { continue };
                let letters: Vec<&str> = line.letters.iter().take(MOST_LETTERS).map(String::as_str).collect();
                let picture = Rect::from_min_size(rect.min, vec2(rect.width(), PICTURE));
                let (script, language) = tab.features.language.clone().unzip();
                let direction = match tab.direction {
                    Direction::Automatic => None,
                    Direction::LeftToRight => Some("ltr"),
                    Direction::RightToLeft => Some("rtl"),
                };
                // The letters the font has, in stretches; each character it lacks stands as a box between two.
                let lacked = |name: &&str| doc.font.glyph(name).is_none();
                let mut parts = Vec::new();
                let mut from = 0;
                for (index, run) in letters.split(|name| lacked(name)).enumerate() {
                    if index > 0 {
                        parts.push(None);
                        from += 1;
                    }
                    if !run.is_empty() {
                        let masters: Vec<Option<&String>> =
                            (from..from + run.len()).map(|at| line.own.get(&at).filter(|id| doc.font.master(id).is_ok())).collect();
                        let mut question = json!({"glyphs": run, "master": master, "masters": masters, "target": "master",
                            "features": tab.features.on, "script": script, "language": language, "bidi": tab.direction == Direction::Automatic});
                        if let (Some(question), Some(direction)) = (question.as_object_mut(), direction) {
                            question.insert("direction".to_owned(), json!(direction));
                        }
                        parts.push(Some(question));
                    }
                    from += run.len();
                }
                set.resize_with(parts.len(), Asked::default);
                let answers: Vec<Option<_>> = parts
                    .iter()
                    .zip(set.iter())
                    .filter_map(|(part, set)| match part {
                        Some(question) => set.get(ui, cx, "preview.line", question).map(Some),
                        None => Some(None),
                    })
                    .collect();
                if !letters.is_empty() && answers.len() == parts.len() {
                    let parts: Vec<Option<&Value>> = answers.iter().map(|answer| answer.as_deref()).collect();
                    paint(ui, cx, doc, master, picture, &parts, tab.direction == Direction::RightToLeft);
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
/// `parts` are its stretches as they were typed; `None` is a character the font lacks.
fn paint(ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, room: Rect, parts: &[Option<&Value>], leftward: bool) {
    let upm = f32::from(doc.font.units_per_em.max(1));
    let full = room.height() / (upm * 1.35);
    let box_width = upm / 2.0;
    let wide = |part: &Option<&Value>| part.map_or(box_width, |answer| answer["extent"].get(1).and_then(Value::as_f64).unwrap_or(0.0) as f32);
    let length: f32 = parts.iter().map(wide).sum();
    let scale = (room.width() / length.max(1.0)).clamp(full * SHRINK, full);
    let baseline = room.top() + room.height() * 0.74;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
    let rtl = parts.iter().flatten().next().map_or(leftward, |answer| answer["direction"].as_str() == Some("rtl"));
    let mut from = if rtl { room.right() - length * scale } else { room.left() };
    let look = Look::of(ui);
    let ordered: Vec<&Option<&Value>> = if rtl { parts.iter().rev().collect() } else { parts.iter().collect() };
    for part in ordered {
        let start = from;
        from += wide(part) * scale;
        let Some(answer) = part else {
            let place = Rect::from_x_y_ranges(start..=from, baseline - upm * 0.6 * scale..=baseline).shrink2(vec2(1.0, 0.0));
            painter.rect_stroke(place, 1.0, (1.0, look.quiet), egui::StrokeKind::Inside);
            continue;
        };
        for item in answer["items"].as_array().into_iter().flatten() {
            let (Some(glyph), Some(x)) = (item["glyph"].as_str(), item["x"].as_f64()) else { continue };
            let left = start + x as f32 * scale;
            if left > room.right() {
                continue;
            }
            let at = pos2(left, baseline - item["y"].as_f64().unwrap_or(0.0) as f32 * scale);
            cx.letters.paint(&painter, doc, glyph, item["source"].as_str().unwrap_or(master), at, scale, look.ink);
        }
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
