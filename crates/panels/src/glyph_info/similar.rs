//! The glyphs drawn like one, under the head of Glyph Info: a row for the left side and one for the right, and the sign that
//! makes a list filter of them.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Sense, vec2};
use glyphcraft_kit::controls::icon_button;
use glyphcraft_kit::{Cx, Look, Ui, json, plain, size};

use crate::head::tall_row;

/// How many are kept for a side.
const NAMED: usize = 24;
/// The room of a letter, and the height of its em.
const HIGH: f32 = 28.0;
const EM: f32 = 22.0;
const BETWEEN: f32 = 6.0;

#[derive(Default)]
pub struct Similar {
    /// The glyph they are shown for.
    open: Option<String>,
    found: Rc<RefCell<Option<Found>>>,
}

/// As they were found: those with a like left side and those with a like right side.
struct Found {
    font: u64,
    glyph: String,
    sides: [Vec<String>; 2],
}

impl Similar {
    pub fn is_open(&self, glyph: &str) -> bool {
        self.open.as_deref() == Some(glyph)
    }

    /// Opens or closes them. They are looked for when asked: every letter is measured for it.
    pub fn turn(&mut self, cx: &Cx<'_>, glyph: &str) {
        if self.is_open(glyph) {
            self.open = None;
            return;
        }
        self.open = Some(glyph.to_owned());
        let Some(font) = cx.doc().map(|doc| doc.id) else { return };
        let (cell, glyph) = (Rc::clone(&self.found), glyph.to_owned());
        cx.look(move |session, _, _| {
            let mut sides = [Vec::new(), Vec::new()];
            for (names, side) in sides.iter_mut().zip(["left", "right"]) {
                match session.query("kerning.similarGlyphs", &json!({"glyph": glyph, "side": side})) {
                    Ok(answer) => {
                        let found = answer["glyphs"].as_array().into_iter().flatten();
                        names.extend(found.filter_map(|row| row["glyph"].as_str().map(str::to_owned)).take(NAMED));
                    }
                    Err(e) => return Some(plain(&e)),
                }
            }
            *cell.borrow_mut() = Some(Found { font, glyph, sides });
            None
        });
    }

    /// `true` when they are shown for `glyph`.
    pub fn show(&self, ui: &mut Ui, cx: &Cx<'_>, glyph: &str) -> bool {
        let found = self.found.borrow();
        let font = cx.doc().map(|doc| doc.id);
        let Some(found) = found.as_ref().filter(|found| self.is_open(glyph) && found.glyph == glyph && Some(found.font) == font) else {
            return false;
        };
        let [left, right] = &found.sides;
        tall_row(ui, "side-left", "Left Side", HIGH, |ui| letters(ui, cx, left, 0.0));
        tall_row(ui, "side-right", "Right Side", HIGH, |ui| {
            letters(ui, cx, right, size::control());
            let mut all = vec![found.glyph.clone()];
            for name in found.sides.iter().flatten() {
                if !all.contains(name) {
                    all.push(name.clone());
                }
            }
            ui.add_space((ui.available_width() - size::control()).max(0.0));
            if icon_button(ui, "filter", "Make List Filter", all.len() > 1) {
                // In the font, as every filter a person makes.
                cx.run("fontView.addListFilter", json!({"name": format!("Similar to {}", found.glyph), "glyphs": all, "folder": "fontFilters"}));
                cx.say(format!("The list filter “Similar to {}” is in the sidebar", found.glyph));
            }
        });
        true
    }
}

/// As many of the letters as the row has room for, with `rest` points left free, each with its name under the pointer.
fn letters(ui: &mut Ui, cx: &Cx<'_>, names: &[String], rest: f32) {
    let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
    let look = Look::of(ui);
    ui.spacing_mut().item_spacing.x = 0.0;
    if names.is_empty() {
        let (place, _) = ui.allocate_exact_size(vec2(BETWEEN * 8.0, HIGH), Sense::hover());
        glyphcraft_kit::controls::words(ui, place.with_max_y(place.top() + size::control()), "None", look.quiet);
    }
    for name in names {
        let wide = cx.letters.drawn_width(doc, name, master, EM) + BETWEEN;
        if wide > ui.available_width() - rest {
            break;
        }
        let (rect, response) = ui.allocate_exact_size(vec2(wide, HIGH), Sense::hover());
        if ui.is_rect_visible(rect) {
            cx.letters.paint_middle(ui.painter(), doc, name, master, rect, EM, look.ink);
        }
        response.on_hover_text(name);
    }
}
