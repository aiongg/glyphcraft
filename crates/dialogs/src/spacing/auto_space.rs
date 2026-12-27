//! 23.3.3 Auto Space: a first proposal for the sides of all letters, taken from those of n, o, v, H, O and V.

use egui::{Align2, FontId, Sense, pos2, vec2};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Cx, Look, Part, Room, Ui, gap, json};
use glyphcraft_widgets::choose::radios;
use glyphcraft_widgets::fields::{Cursor, Num};
use glyphcraft_widgets::{acting, form};

use super::preview::{Preview, Wish, between, line_with};

/// The letters whose spacing the others take: for capitals and figures the last three.
const FOLLOWED: [&str; 6] = ["n", "o", "v", "H", "O", "V"];
/// Their row: its height, the part of it the em takes, and where they stand in it.
const HIGH: f32 = 44.0;
const EM: f32 = 0.7;
const FOOT: f32 = 0.74;

/// The field for the percentage, and how much of the em it can be.
const FIELD: f32 = 64.0;
const MOST: f64 = 100.0;

pub struct AutoSpace {
    every_master: bool,
    /// The same percentage of the em on both sides, in place of the letters to follow.
    same: bool,
    percent: f64,
    cursor: Cursor,
    preview: Preview,
}

impl Default for AutoSpace {
    fn default() -> AutoSpace {
        AutoSpace { every_master: false, same: false, percent: 5.0, cursor: Cursor::default(), preview: Preview::default() }
    }
}

fn is_drawn(cx: &Cx<'_>, doc: &DocState, letter: &str, master: &str) -> bool {
    cx.letters.outline(doc, letter, master).is_some_and(|path| !path.elements().is_empty())
}

/// The letters to follow as they stand beside each other now; those the font has no drawing of are pale.
fn followed(ui: &mut Ui, cx: &Cx<'_>) {
    let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
    let look = Look::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH), Sense::hover());
    let scale = HIGH * EM / f32::from(doc.font.units_per_em.max(1));
    let (mut x, foot) = (rect.left(), rect.top() + HIGH * FOOT);
    for (at, letter) in FOLLOWED.into_iter().enumerate() {
        if at == FOLLOWED.len() / 2 {
            x += gap::XL;
        }
        let layer = doc.font.glyph(letter).and_then(|glyph| glyph.layer(master));
        match (layer, cx.letters.outline(doc, letter, master)) {
            (Some(layer), Some(path)) if !path.elements().is_empty() => {
                fill(ui.painter(), &path, pos2(x, foot), scale, look.ink);
                x += layer.width as f32 * scale;
            }
            _ => {
                let place = ui.painter().text(pos2(x, foot), Align2::LEFT_BOTTOM, letter, FontId::proportional(HIGH * EM), look.pale);
                x = place.right() + gap::XS;
            }
        }
    }
}

impl AutoSpace {
    fn masters(&self, cx: &Cx<'_>) -> Vec<String> {
        match cx.font() {
            Some(font) if self.every_master => font.masters.iter().map(|master| master.id.clone()).collect(),
            _ => cx.master().map(str::to_owned).into_iter().collect(),
        }
    }

    fn wish(&self, cx: &Cx<'_>) -> Result<Wish, String> {
        let masters = self.masters(cx);
        let mut params =
            json!({ "masters": masters, "method": if self.same { "custom" } else { "optical" }, "keepComposites": true, "keepBuilt": true });
        if self.same {
            if !(-MOST..=MOST).contains(&self.percent) {
                return Err(format!("At most {MOST} %"));
            }
            if let Some(params) = params.as_object_mut() {
                params.insert("percentOfUpm".into(), json!(self.percent));
            }
        } else if let Some(doc) = cx.doc() {
            let without = masters.iter().find(|master| !FOLLOWED.iter().any(|letter| is_drawn(cx, doc, letter, master)));
            if let Some(master) = without.and_then(|id| doc.font.masters.iter().find(|master| master.id == *id)) {
                let place = if doc.font.masters.len() > 1 { format!(" in {}", master.name) } else { String::new() };
                return Err(format!("Draw and space n, o and v first{place}"));
            }
        }
        let chosen = acting::targets(cx);
        if let Some(params) = params.as_object_mut().filter(|_| !chosen.is_empty()) {
            params.insert("glyphs".into(), json!(chosen));
        }
        Ok(Wish { command: "spacing.autoSpace", params, listed: Vec::new(), masters })
    }
}

impl Part for AutoSpace {
    fn room(&self) -> Room {
        Room::Size([600.0, 560.0])
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        form::tall_row(ui, "Letters to follow", HIGH, |ui| followed(ui, cx));
        if cx.font().is_some_and(|font| font.masters.len() > 1) {
            form::row(ui, "Masters", |ui| {
                if let Some(at) = radios(ui, "Masters", usize::from(self.every_master), &["This Master", "All"]) {
                    self.every_master = at == 1;
                }
            });
        }
        form::row(ui, "Method", |ui| {
            if let Some(at) = radios(ui, "Method", usize::from(self.same), &["By These Letters", "Same Percentage"]) {
                self.same = at == 1;
                self.cursor = Cursor::default();
            }
            if self.same {
                let field = Num::new("Percentage", self.percent).unit("%").cursor(Some(self.cursor.clone()));
                if let Some(percent) = field.live(ui, FIELD) {
                    self.percent = percent;
                }
            }
        });
        match self.wish(cx) {
            Err(problem) => form::warn(ui, &problem),
            Ok(wish) => self.preview.show(ui, cx, &wish, |changes, master| {
                let Some(font) = cx.font() else { return Vec::new() };
                let own = line_with(cx, |letter| changes.letters_in(font, master).any(|one| one == letter));
                own.unwrap_or_else(|| between(font, changes.letters_in(font, master)))
            }),
        }
    }

    fn ready(&self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Space" || self.wish(cx).is_ok_and(|wish| self.preview.ready(cx, &wish))
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        button != "Space" || self.wish(cx).is_ok_and(|wish| self.preview.make(cx, wish))
    }
}
