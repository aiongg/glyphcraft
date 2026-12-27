//! 20.2.1 Glyph: its codes, tags and note, and the glyphs drawn like it. With several glyphs, a field they differ in says
//! so, and what is entered there counts for all of them.

use std::cell::RefCell;
use std::rc::Rc;

use glyphcraft_kit::controls::{button_if, icon_button};
use glyphcraft_kit::engine::model::{Font, Glyph};
use glyphcraft_kit::{Cx, Look, Ui, gap, json, plain, size};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::Line;
use glyphcraft_widgets::form::{note, refused, row, tall_row, warn};

use super::shared;

/// The lines of the note, and how many similar glyphs are shown for a side.
const NOTE_LINES: usize = 4;
const NAMED: usize = 24;
/// The side of the room of one of them.
const LETTER: f32 = 28.0;

#[derive(Default)]
pub struct Glyphs {
    /// The *i* beside the codes is on.
    named: bool,
    name: Asked,
    /// Why the last code entered was not taken, and for which glyphs.
    refused: Option<(Vec<String>, String)>,
    similar: Rc<RefCell<Option<Similar>>>,
}

/// The glyphs drawn like one, as they were found: those with a like left side and those with a like right side.
struct Similar {
    font: u64,
    glyph: String,
    sides: [Vec<String>; 2],
}

impl Glyphs {
    pub fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        let glyphs = chosen(cx, font);
        if glyphs.is_empty() {
            return;
        }
        let names: Vec<String> = glyphs.iter().map(|glyph| glyph.name.clone()).collect();
        // What is typed into a field is for these glyphs.
        let of = names.join(" ");
        self.codes(ui, cx, font, &glyphs, &names, &of);

        let tags = shared(glyphs.iter().map(|glyph| glyph.info.tags.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")));
        row(ui, "Tags", |ui| {
            let width = ui.available_width();
            if let Some(words) = Line::new("Tags", tags.as_deref()).of(&of).show(ui, width) {
                let new: Vec<&str> = words.split(',').map(str::trim).filter(|tag| !tag.is_empty()).collect();
                cx.enter(format!("tags of {of}"), "glyph.setTags", json!({"glyphs": names, "tags": new}));
            }
        });

        refused(ui, cx, &format!("tags of {of}"));

        let written = shared(glyphs.iter().map(|glyph| glyph.info.note.to_string()));
        let field = Line::new("Note", written.as_deref()).lines(NOTE_LINES).of(&of);
        tall_row(ui, "Note", field.height(), |ui| {
            let width = ui.available_width();
            if let Some(words) = field.show(ui, width) {
                cx.run("glyph.setNote", json!({"glyphs": names, "note": words}));
            }
        });

        if let [glyph] = glyphs.as_slice() {
            self.similar(ui, cx, &glyph.name);
        }
    }

    fn codes(&mut self, ui: &mut Ui, cx: &Cx<'_>, font: &Font, glyphs: &[&Glyph], names: &[String], of: &str) {
        let written = shared(glyphs.iter().map(|glyph| glyph.unicodes.iter().map(|code| format!("{code:04X}")).collect::<Vec<_>>().join(", ")));
        let one = written.as_deref().and_then(|words| words.split(", ").next()).filter(|code| !code.is_empty()).map(str::to_owned);
        row(ui, "Unicode", |ui| {
            let width = (ui.available_width() - size::CONTROL - gap::S).max(size::CONTROL);
            if let Some(words) = Line::new("Unicode", written.as_deref()).of(of).show(ui, width) {
                self.refused = None;
                match taken(font, names, &words) {
                    Some(why) => self.refused = Some((names.to_vec(), why)),
                    None => cx.enter(
                        format!("codes of {of}"),
                        "glyph.setUnicodes",
                        json!({"glyphs": names, "unicodes": split(&words).collect::<Vec<_>>()}),
                    ),
                }
            }
            if icon_button(ui, "info", "Character Name", one.is_some()) {
                self.named = !self.named;
            }
        });
        if let Some((_, why)) = self.refused.as_ref().filter(|(for_names, _)| for_names == names) {
            warn(ui, why);
        }
        refused(ui, cx, &format!("codes of {of}"));
        let Some(code) = one.filter(|_| self.named) else { return };
        let question = json!({"unicode": code});
        let answer = self.name.get(ui, cx, "glyphData.lookup", &question).filter(|answer| *answer.asked == question);
        if let Some(answer) = answer {
            let words = |key: &str| answer[key]["value"].as_str();
            let parts: Vec<&str> = ["description", "category", "subCategory"].into_iter().filter_map(words).collect();
            let text = if parts.is_empty() { "No name known".to_owned() } else { parts.join(" · ") };
            let quiet = Look::of(ui).quiet;
            note(ui, &text, quiet);
        }
    }

    /// The glyphs drawn like this one are looked for when asked: every letter is measured for it.
    fn similar(&mut self, ui: &mut Ui, cx: &Cx<'_>, glyph: &str) {
        let Some(font) = cx.doc().map(|doc| doc.id) else { return };
        let mut find = false;
        row(ui, "Similar Glyphs", |ui| find = button_if(ui, "Find", true));
        if find {
            let (cell, glyph) = (Rc::clone(&self.similar), glyph.to_owned());
            cx.work(move |session, _, _| {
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
                *cell.borrow_mut() = Some(Similar { font, glyph, sides });
                None
            });
        }
        let found = self.similar.borrow();
        let Some(found) = found.as_ref().filter(|found| found.font == font && found.glyph == glyph) else { return };
        for (names, side) in found.sides.iter().zip(["Left Side", "Right Side"]) {
            letters(ui, cx, side, names);
        }
        let mut all = vec![found.glyph.clone()];
        for name in found.sides.iter().flatten() {
            if !all.contains(name) {
                all.push(name.clone());
            }
        }
        row(ui, "", |ui| {
            if button_if(ui, "Make List Filter", all.len() > 1) {
                // In the font, as every filter a person makes.
                cx.run("fontView.addListFilter", json!({"name": format!("Similar to {}", found.glyph), "glyphs": all, "folder": "fontFilters"}));
                cx.say(format!("The list filter “Similar to {}” is in the sidebar", found.glyph));
            }
        });
    }
}

/// A heading and under it the glyphs as letters, each with its name under the pointer.
fn letters(ui: &mut Ui, cx: &Cx<'_>, heading: &str, names: &[String]) {
    let Some((doc, master)) = cx.doc().zip(cx.master()) else { return };
    let look = Look::of(ui);
    ui.label(egui::RichText::new(heading).color(look.quiet));
    if names.is_empty() {
        ui.label(egui::RichText::new("None").color(look.quiet));
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        for name in names {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(LETTER, LETTER), egui::Sense::hover());
            if ui.is_rect_visible(rect) {
                cx.letters.paint_in(ui.painter(), doc, name, master, rect, look.ink);
            }
            response.on_hover_text(name);
        }
    });
}

/// The glyphs worked in: the open letter, or those selected in the Glyphs view.
fn chosen<'a>(cx: &Cx<'a>, font: &'a Font) -> Vec<&'a Glyph> {
    match cx.tab() {
        Some(tab) => tab.open_letter().and_then(|name| font.glyph(name)).into_iter().map(|glyph| &**glyph).collect(),
        None => font.glyphs.iter().filter(|glyph| cx.stand.picked.contains(&glyph.name)).map(|glyph| &**glyph).collect(),
    }
}

/// Whether there is no glyph to show.
pub fn none(cx: &Cx<'_>) -> bool {
    cx.font().is_none_or(|font| chosen(cx, font).is_empty())
}

/// The codes as they were typed.
fn split(words: &str) -> impl Iterator<Item = &str> {
    words.split([',', ' ']).filter(|code| !code.is_empty())
}

/// Why the codes are not taken: one belongs to another glyph, or would belong to several. What is no code at all is left
/// for the engine to refuse.
fn taken(font: &Font, names: &[String], words: &str) -> Option<String> {
    let codes: Vec<u32> = split(words).filter_map(code).collect();
    if names.len() > 1 && !codes.is_empty() {
        return Some("A code can belong to one glyph only".to_owned());
    }
    codes.into_iter().find_map(|code| {
        let other = font.glyphs.iter().find(|glyph| !names.contains(&glyph.name) && glyph.unicodes.contains(&code))?;
        Some(format!("U+{code:04X} belongs to {}", other.name))
    })
}

/// A code as typed: hex digits, with or without `U+`.
fn code(words: &str) -> Option<u32> {
    let digits = words.strip_prefix("U+").or_else(|| words.strip_prefix("u+")).unwrap_or(words);
    u32::from_str_radix(digits, 16).ok()
}
