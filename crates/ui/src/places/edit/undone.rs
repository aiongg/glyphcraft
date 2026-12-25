//! Undo and Redo show what they change: a letter that changed out of sight comes into view and is held.

use std::collections::HashSet;
use std::sync::Arc;

use craft::behavior::kurbo::Point;
use egui::Rect;
use glyphcraft_model::{Font, Renamed, rename_glyphs};

use super::Canvas;
use crate::places::PlaceCx;
use crate::places::shared::stand::Stand;
use crate::places::shared::store::View;

/// How many passes the font may take to change after a step was asked for.
const WAIT: u8 = 8;

/// The font from before a step of it that was asked for, until it has changed.
pub struct Undone {
    font: Arc<Font>,
    waits: u8,
    /// The step put a new glyph into a line again ([`super::ligature`]). It shows there once the font that has it is built.
    in_line: bool,
}

impl Undone {
    /// The step gave glyphs other names, which changes no drawing: the font from before gets them too.
    pub fn rename(&mut self, renames: &[Renamed]) {
        // One step can also add a glyph and rename it, or remove one whose name another takes.
        let known = renames.iter().filter(|renamed| self.font.glyphs.get(&renamed.from).is_some());
        let pairs: Vec<(String, String)> = known.map(|renamed| (renamed.from.clone(), renamed.to.clone())).collect();
        if pairs.is_empty() {
            return;
        }
        let from: HashSet<&str> = pairs.iter().map(|(from, _)| from.as_str()).collect();
        let to: HashSet<&str> = pairs.iter().map(|(_, to)| to.as_str()).collect();
        let mut font = Font::clone(&self.font);
        font.glyphs.retain(|glyph| from.contains(glyph.name.as_str()) || !to.contains(glyph.name.as_str()));
        if rename_glyphs(&mut font, &pairs).is_ok() {
            self.font = Arc::new(font);
        }
    }
}

/// A letter with drawings that a step changed.
pub struct Changed {
    pub name: Arc<str>,
    /// The masters these drawings belong to.
    masters: Vec<String>,
}

impl Changed {
    /// Whether the weight of `view` is made of one of these drawings.
    pub fn is_in(&self, view: &View) -> bool {
        view.weight().is_some_and(|weight| weight.sources().any(|id| self.masters.iter().any(|master| master == id)))
    }

    /// Where the first of these drawings stands.
    pub fn place(&self, font: &Font) -> Option<Stand> {
        self.masters.iter().find_map(|id| Stand::at_master(font, id))
    }
}

fn changes(before: &Font, now: &Font) -> Vec<Changed> {
    let mut out = Vec::new();
    for glyph in now.glyphs.iter() {
        let old = before.glyphs.get(&glyph.name);
        if old.is_some_and(|old| Arc::ptr_eq(old, glyph)) {
            continue;
        }
        let same = |id: &str| old.and_then(|old| old.layers.iter().find(|layer| layer.id == id));
        let masters: Vec<String> = glyph.layers.iter().filter(|layer| same(&layer.id) != Some(*layer)).map(|layer| layer.master.clone()).collect();
        if !masters.is_empty() {
            out.push(Changed { name: Arc::from(glyph.name.as_str()), masters });
        }
    }
    out
}

impl Canvas {
    /// A step of the font is taken back or done again.
    pub fn undoing(&mut self, cx: &PlaceCx<'_>) {
        // One that waits for a line only gives way to a newer step.
        if self.undone.as_ref().is_none_or(|undone| undone.in_line) {
            self.undone = Some(Undone { font: Arc::clone(&cx.view.doc.font), waits: 0, in_line: false });
        }
    }

    /// The step that is done again shows in a line.
    pub fn undone_in_line(&mut self) {
        if let Some(undone) = &mut self.undone {
            undone.in_line = true;
        }
    }

    /// The letter to bring once such a step is done; `None` while one of the drawings it changed shows on the paper.
    pub fn out_of_sight(&mut self, cx: &mut PlaceCx<'_>) -> Option<Changed> {
        let mut undone = self.undone.take()?;
        let now = Arc::clone(&cx.view.doc.font);
        if Arc::ptr_eq(&undone.font, &now) {
            undone.waits += 1;
            self.undone = Some(undone).filter(|undone| undone.waits < WAIT);
            return None;
        }
        // Until then the line has the letters from before, and the new glyph would be looked for elsewhere.
        if undone.in_line && !self.whole {
            self.undone = Some(undone);
            return None;
        }
        let mut changed = changes(&undone.font, &now);
        // What is open inside the held letter is in no line under its own name, and stays open.
        if let Some(open) = changed.iter().find(|change| self.open_name() == Some(&change.name)) {
            if !open.is_in(&cx.view)
                && let Some(to) = open.place(&now)
            {
                cx.move_to(to);
            }
            self.show_open(cx);
            return None;
        }
        if changed.is_empty() || self.shows(&changed) {
            return None;
        }
        let held = changed.iter().position(|change| change.name == cx.glyph).unwrap_or(0);
        Some(changed.swap_remove(held))
    }

    /// Whether the paper shows one of these drawings, or a letter made from one between two weights.
    fn shows(&self, changed: &[Changed]) -> bool {
        // Around a shape that shows alone no letter of the lines shows.
        if self.shows_shape_alone() {
            return false;
        }
        let desk = self.desk();
        let lines = self.laid.lines.get(self.laid.seen(&self.eye)).unwrap_or_default();
        let first = self.laid.seen(&self.eye).start;
        lines.iter().enumerate().any(|(l, line)| {
            let Some(weight) = line.view.weight() else { return false };
            let on_paper = |x: f64, width: f64| {
                let corner = |x: f64, y: f64| self.eye.to_screen(Point::new(line.left + x * line.scale, y));
                desk.intersects(Rect::from_two_pos(corner(x, line.top), corner(x + width, line.bottom)))
            };
            line.letters.iter().enumerate().any(|(i, letter)| {
                let change = changed.iter().find(|change| change.name == letter.name);
                change.is_some_and(|change| weight.sources().any(|id| change.masters.iter().any(|m| m == id)))
                    && on_paper(letter.x, letter.drawn.width)
                    && self.shows_letter(first + l, i)
            })
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use glyphcraft_engine::Session;
    use glyphcraft_model::{Component, Shape};
    use serde_json::json;

    use super::*;

    /// Neither the letter nor one made of it is drawn anew by another name.
    #[test]
    fn a_new_name_changes_no_drawing() {
        let mut s = Session::with_document();
        s.edit("a component", |font| {
            let mut glyph = font.glyph_mut("a")?;
            glyph.layers[0].shapes.push(Shape::Component(Component::new("l", 0.0, 0.0)));
            Ok(())
        })
        .unwrap();
        s.report_font_changes();
        let mut undone = Undone { font: Arc::clone(&s.doc().unwrap().font), waits: 0, in_line: false };
        s.execute("glyph.rename", &json!({"glyph": "l", "newName": "ell.x"})).unwrap();
        s.execute("anchor.add", &json!({"glyph": "c", "x": 0, "y": 0})).unwrap();
        for change in s.take_font_changes() {
            undone.rename(&change.renames);
        }
        let changed = changes(&undone.font, &s.doc().unwrap().font);
        assert_eq!(changed.iter().map(|change| &*change.name).collect::<Vec<_>>(), ["c"]);
    }

    /// Steps taken together: one glyph goes and another takes its name, and one is new and gets a name at once.
    #[test]
    fn a_name_that_was_taken_or_is_new_keeps_no_other_from_its_glyph() {
        let mut s = Session::with_document();
        s.edit("a drawing of its own", |font| {
            font.glyph_mut("l")?.layers[0].width = 123.0;
            Ok(())
        })
        .unwrap();
        let before = Arc::clone(&s.doc().unwrap().font);
        s.execute("glyph.removeGlyph", &json!({"glyphs": ["o"], "confirm": true})).unwrap();
        s.execute("glyph.rename", &json!({"glyph": "l", "newName": "o"})).unwrap();
        let mut undone = Undone { font: before, waits: 0, in_line: false };
        let renamed = |from: &str, to: &str| Renamed { from: from.into(), to: to.into() };
        undone.rename(&[renamed("l", "o"), renamed("added", "added.x")]);
        assert!(changes(&undone.font, &s.doc().unwrap().font).is_empty());
    }
}
