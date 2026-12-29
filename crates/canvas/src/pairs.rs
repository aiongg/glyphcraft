//! Help for spacing and kerning in the line at the text cursor: *Show Group Members*, the other letters of both groups pale over
//! the pair, and *Show Measurement Line*, the space from each side to the outline at one height.

use std::collections::BTreeMap;

use egui::{Align2, CursorIcon, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::metric::X_HEIGHT;
use glyphcraft_kit::engine::model::{Glyph, KernGroups};
use glyphcraft_kit::{Value, gap, json, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;

use crate::plan::{Letter, Row};
use crate::{GROUP_MEMBERS, MEASUREMENT_LINE, Page};

/// The most letters of a group drawn over each other.
const MEMBERS: usize = 40;

#[derive(Default)]
pub(crate) struct Level {
    asked: Asked,
    /// The height of the line in units, once it was dragged.
    at: Option<f64>,
}

/// The line of the tab one works in.
fn rows<'a>(page: &'a Page<'_>) -> impl Iterator<Item = &'a Row> {
    let line = page.cx.tab().map(|tab| tab.line_now());
    page.plan.rows.iter().filter(move |row| Some(row.line) == line)
}

/// The other letters of the group of the first letter at the cursor and of the second.
pub(crate) fn members(ui: &Ui, page: &Page<'_>) {
    let (cx, Some(doc), Some(tab)) = (page.cx, page.cx.doc(), page.cx.tab()) else { return };
    // Laid over the letters of a line only.
    if !cx.types_line() || !cx.is_on(GROUP_MEMBERS) || page.plan.flow.columns() {
        return;
    }
    let caret = tab.caret();
    let Some((_, row)) = page.plan.caret(caret.line, caret.at) else { return };
    let after = caret.at.saturating_sub(row.first);
    let first = after.checked_sub(1).and_then(|at| row.letters.get(at));
    let shade = page.look.hand.gamma_multiply(0.10);
    let scale = (row.scale * page.camera.scale) as f32;
    // The first letter's group is that of its right side; its members keep that side where the letter has it.
    let sides: [(_, fn(&KernGroups) -> Option<&String>, bool); 2] =
        [(first, |groups| groups.right.as_ref(), true), (row.letters.get(after), |groups| groups.left.as_ref(), false)];
    // Read from right to left, the first letter stands at the right.
    let sides = if page.plan.reads_left(caret.line, caret.at) {
        let [(first, right, ends), (second, left, starts)] = sides;
        [(second, right, ends), (first, left, starts)]
    } else {
        sides
    };
    for (letter, group, ends) in sides {
        let Some(letter) = letter else { continue };
        let Some(own) = doc.font.glyph(&letter.glyph).and_then(|glyph| group(&glyph.kern_groups)) else { continue };
        let of_group = |glyph: &&std::sync::Arc<Glyph>| glyph.name != *letter.glyph && group(&glyph.kern_groups) == Some(own);
        for member in doc.font.glyphs.iter().filter(of_group).take(MEMBERS) {
            let Some(width) = member.layers.iter().find(|layer| layer.id == letter.master).map(|layer| layer.width) else { continue };
            let x = if ends { letter.x + letter.advance - width * row.scale } else { letter.x };
            cx.letters.paint(ui.painter(), doc, &member.name, &letter.master, page.screen(x, letter.baseline), scale, shade);
        }
    }
}

fn x_height(doc: &DocState, master: &str) -> f64 {
    let value = doc.font.master(master).ok().and_then(|master| doc.font.metric(master, X_HEIGHT));
    value.map_or(f64::from(doc.font.units_per_em) / 2.0, |value| value.pos)
}

impl Level {
    /// The line can be dragged up and down.
    pub fn show(&mut self, ui: &mut Ui, page: &Page<'_>) {
        let (cx, Some(doc)) = (page.cx, page.cx.doc()) else { return };
        if !cx.types_line() || !cx.is_on(MEASUREMENT_LINE) || page.plan.flow.columns() {
            return;
        }
        let Some(first) = rows(page).next() else { return };
        let half = x_height(doc, &first.master) / 2.0;
        let height = self.at.unwrap_or(half);
        // The question is about one master: a letter that is shown in another gets no numbers.
        let asked = |letter: &&Letter| letter.master == first.master;
        let mut names: Vec<&str> = rows(page).flat_map(|row| row.letters.iter().filter(asked).map(|letter| letter.glyph.as_str())).collect();
        names.sort_unstable();
        names.dedup();
        names.retain(|name| doc.font.glyph(name).is_some());
        if names.is_empty() {
            return;
        }
        let question = json!({ "glyphs": names, "master": first.master, "y": height });
        let answer = self.asked.get(ui, cx, "measure.sidebearingsAtHeight", &question);
        let found = answer.as_ref().and_then(|answer| answer.get("glyphs")).and_then(Value::as_array);
        let side = |glyph: &Value, key: &str| glyph.get(key).and_then(Value::as_f64);
        let sides: BTreeMap<&str, [Option<f64>; 2]> = found
            .into_iter()
            .flatten()
            .filter_map(|glyph| Some((glyph.get("glyph")?.as_str()?, [side(glyph, "left"), side(glyph, "right")])))
            .collect();
        let small = FontId::proportional(size::SMALL);
        let look = &page.look;
        for (index, row) in rows(page).enumerate() {
            let scale = row.scale * page.camera.scale;
            let Some(start) = row.letters.first() else { continue };
            let ends = row.ends();
            let y = page.screen(0.0, start.baseline).y - (height * scale) as f32;
            let (left, right) = (page.screen(ends.0, 0.0).x, page.screen(ends.1, 0.0).x);
            let grip = Rect::from_x_y_ranges(left..=right, y - 4.0..=y + 4.0);
            let response =
                ui.interact(grip, ui.scope_id().with(("measurement line", index)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeVertical);
            if response.dragged() && scale > 0.0 {
                let up = f64::from(-response.drag_delta().y) / scale;
                self.at = Some((height + up).clamp(-f64::from(doc.font.units_per_em), 2.0 * f64::from(doc.font.units_per_em)));
            }
            ui.painter().hline(left..=right, y, Stroke::new(1.0, look.hand.gamma_multiply(0.5)));
            for letter in row.letters.iter().filter(asked) {
                let Some([before, after]) = sides.get(letter.glyph.as_str()) else { continue };
                let from = page.screen(letter.x, 0.0).x;
                let to = page.screen(letter.x + letter.advance, 0.0).x;
                if to < page.room.left() || from > page.room.right() || to - from < 30.0 {
                    continue;
                }
                let say = |space: Option<f64>, x: f32, way: f32, at: Align2| {
                    let Some(space) = space else { return };
                    let inner = x + way * (space * scale) as f32;
                    ui.painter().line_segment([pos2(x, y), pos2(inner, y)], Stroke::new(2.0, look.hand));
                    ui.painter().text(pos2(x, y) + vec2(way * 2.0, -gap::XS / 2.0), at, trimmed(space, 0), small.clone(), look.hand);
                };
                say(*before, from, 1.0, Align2::LEFT_BOTTOM);
                say(*after, to, -1.0, Align2::RIGHT_BOTTOM);
            }
        }
    }
}
