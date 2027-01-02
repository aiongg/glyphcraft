//! Every value of a table as it stands in the file, as a tree; a second file has a column of its own.

use std::collections::BTreeSet;

use egui::{Align2, FontId, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::words_in;
use glyphcraft_kit::{Look, Value, Way, gap, icons, own, size, t, told};

use super::asked::Got;

const HIGH: f32 = 28.0;

pub fn show(ui: &mut Ui, got: Option<&Got>, find: &str, open: &mut BTreeSet<String>) {
    let look = Look::of(ui);
    let Some(got) = got else { return };
    let answer = match &got.answer {
        Ok(answer) => answer,
        Err(why) => {
            ui.add(egui::Label::new(RichText::new(told(why)).size(size::WORDS).color(look.warn)).wrap());
            return;
        }
    };
    if let Some(why) = answer.get("error").and_then(Value::as_str) {
        ui.add(egui::Label::new(RichText::new(told(why)).size(size::WORDS).color(look.warn)).truncate());
    }
    let two = got.params.get("other").is_some();
    let rows: Vec<&Value> = answer.get("rows").and_then(Value::as_array).into_iter().flatten().collect();
    if rows.is_empty() {
        let why = if !find.is_empty() {
            "Nothing found."
        } else if got.params.get("differing").and_then(Value::as_bool) == Some(true) {
            "Nothing differs."
        } else {
            "The bytes of this table have no names here."
        };
        ui.label(RichText::new(t(why)).size(size::WORDS).color(look.quiet));
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    ScrollArea::vertical().id_salt(("tree", got.params.get("table").and_then(Value::as_str))).auto_shrink(false).show_rows(
        ui,
        size::row(HIGH),
        rows.len(),
        |ui, seen| {
            for row in rows.iter().take(seen.end).skip(seen.start) {
                let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
                let flag = |key: &str| row.get(key).and_then(Value::as_bool) == Some(true);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(HIGH)), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text("name")));
                if response.hovered() {
                    ui.painter().rect_filled(rect, size::RADIUS, look.hover);
                }
                ui.painter().hline(rect.x_range(), rect.bottom(), look.rule());
                let depth = row.get("depth").and_then(Value::as_u64).unwrap_or(0).min(40) as f32;
                let way = Way::of(rect);
                let left = rect.left() + depth * gap::l();
                if flag("hasChildren") {
                    let arrow = if flag("open") { "chevron-down" } else { "chevron-right" };
                    icons::paint(ui.painter(), way.pos(pos2(left + size::ICON / 2.0, rect.center().y)), arrow, 12.0, look.icon);
                }
                let start = if flag("hasChildren") || depth > 0.0 { left + size::ICON + gap::xs() } else { left };
                let wide = rect.width();
                let value_at = (rect.left() + wide * if two { 0.34 } else { 0.4 }).max(start + 80.0);
                let other_at = rect.left() + wide * 0.67;
                let font = FontId::proportional(size::WORDS);
                let cell = |from: f32, to: f32| way.rect(Rect::from_min_max(pos2(from, rect.top()), pos2(to.max(from), rect.bottom())));
                let write = |ui: &Ui, place: Rect, words: &str, color| words_in(ui, place, own(words), font.clone(), color, Align2::LEFT_CENTER);
                write(ui, cell(start, value_at - gap::s()), text("name"), look.text);
                if two {
                    write(ui, cell(value_at, other_at - gap::s()), text("value"), look.text);
                    let differs = row.get("value") != row.get("other");
                    write(ui, cell(other_at, rect.right()), text("other"), if differs { look.bad } else { look.text });
                } else {
                    write(ui, cell(value_at, rect.right()), text("value"), look.text);
                }
                let response = if text("value").len() > 40 { response.on_hover_text(text("value")) } else { response };
                if response.clicked() && flag("hasChildren") {
                    let path = text("path");
                    if !open.remove(path) {
                        open.insert(path.to_owned());
                    }
                }
            }
        },
    );
}
