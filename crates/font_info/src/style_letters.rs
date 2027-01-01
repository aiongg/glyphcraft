//! The letters of each style, for the list, the name box and the boxes of the styles. They are calculated again after each
//! change of the font.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use egui::Ui;
use glyphcraft_kit::engine::model::Font;
use glyphcraft_kit::letters::BezPath;
use glyphcraft_kit::{Cx, Value, json};

use crate::exports::is_static;
use crate::page;

/// The most styles whose letters are calculated, and the most letters of one.
const MOST_STYLES: usize = 400;
const MOST_LETTERS: usize = 32;

#[derive(Default)]
struct Style {
    /// Outline and advance, by the name of the glyph.
    glyphs: HashMap<String, (BezPath, f64)>,
}

/// The letters of the styles, by their places in the list of the font.
#[derive(Default)]
pub struct Letters {
    styles: HashMap<usize, Style>,
    /// The glyph that stands for a style in the list.
    letter: String,
}

impl Letters {
    /// The letter of the list.
    pub fn letter(&self, at: usize) -> Option<(&BezPath, f64)> {
        let (path, advance) = self.styles.get(&at)?.glyphs.get(&self.letter)?;
        Some((path, *advance))
    }

    /// `text` in the letters of a style; a letter the font lacks is left out. Nothing when none of them is drawn.
    pub fn word(&self, font: &Font, at: usize, text: &str) -> Vec<(&BezPath, f64)> {
        let Some(style) = self.styles.get(&at) else { return Vec::new() };
        let glyph = |letter: char| style.glyphs.get(font.encoded_glyph(u32::from(letter))?.name.as_str());
        // A letter the style doesn't draw: nothing, and the caller writes the name in the app's own font.
        let letters = || text.chars().take(MOST_LETTERS);
        if letters().any(|letter| !letter.is_whitespace() && glyph(letter).is_none_or(|(path, _)| path.elements().is_empty())) {
            return Vec::new();
        }
        letters().filter_map(glyph).map(|(path, advance)| (path, *advance)).collect()
    }
}

#[derive(Default)]
pub struct StyleLetters {
    of: Option<(u64, u64)>,
    letters: Rc<RefCell<Letters>>,
}

impl StyleLetters {
    pub fn get(&mut self, ui: &Ui, cx: &Cx<'_>, font: &Font) -> Rc<RefCell<Letters>> {
        let now = cx.doc().map(|doc| (doc.id, doc.revision));
        if self.of != now {
            self.of = now;
            let (letters, ctx) = (Rc::clone(&self.letters), ui.ctx().clone());
            let main = cx.doc().zip(page::main_master(font));
            let letter = main.and_then(|(doc, master)| page::letter_for(cx, doc, &master.id, "n")).unwrap_or("n").to_owned();
            let wanted: Vec<(usize, Vec<String>)> = font
                .instances
                .iter()
                .enumerate()
                .filter(|(_, instance)| is_static(instance))
                .take(MOST_STYLES)
                .map(|(at, instance)| {
                    let mut names = vec![letter.clone()];
                    for glyph in instance.name.chars().filter_map(|c| font.encoded_glyph(u32::from(c))) {
                        let name = glyph.name.as_str();
                        if names.len() < MOST_LETTERS && !names.iter().any(|other| other == name) {
                            names.push(name.to_owned());
                        }
                    }
                    (at, names)
                })
                .collect();
            cx.look(move |session, _, _| {
                let mut style = |names: &[String], at: usize| {
                    let answer = session.query("font.instance.preview", &json!({"instance": at, "glyphs": names})).ok()?;
                    let glyph = |glyph: &Value| {
                        let path = BezPath::from_svg(glyph.get("outline")?.as_str()?).ok()?;
                        Some((glyph.get("name")?.as_str()?.to_owned(), (path, glyph.get("advance")?.as_f64()?)))
                    };
                    Some(Style { glyphs: answer.get("glyphs")?.as_array()?.iter().filter_map(glyph).collect() })
                };
                let styles = wanted.iter().filter_map(|(at, names)| Some((*at, style(names, *at)?))).collect();
                *letters.borrow_mut() = Letters { styles, letter };
                ctx.request_repaint();
                None
            });
        }
        Rc::clone(&self.letters)
    }
}
