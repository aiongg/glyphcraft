//! Undo and Redo show what they change: a letter that changed out of sight comes into view and is held.

use std::collections::HashSet;
use std::sync::Arc;

use craft::behavior::kurbo::Point;
use egui::Rect;
use glyphcraft_model::{Font, Renamed, rename_glyphs};
use glyphcraft_textlayout::Item;
use glyphcraft_window::edit::Edit as EditState;
use glyphcraft_window::part::Part;

use super::Canvas;
use super::texts::{Spot, TextId};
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
    in_line: Option<InLine>,
}

/// While the step waits for its line, whatever the person goes on with ends it.
struct InLine {
    hand: InHand,
    /// The last pass Edit showed its lines in.
    pass: u64,
}

/// What the person chose of the lines. The size of the texts and the name of the held letter are not among it: the window changes
/// those by itself.
struct InHand {
    held: Option<Spot>,
    line: Option<TextId>,
    whole_line: Option<TextId>,
    stand: Option<Stand>,
    /// The letters of that line: one that is picked takes the place of the held one, which leaves the spot.
    items: Vec<Item>,
    caret: Option<usize>,
    part: Option<Part>,
}

impl InHand {
    fn of(mine: &EditState) -> InHand {
        let items = mine.text().map(|text| &text.items);
        InHand {
            held: mine.held(),
            line: mine.in_use(),
            whole_line: mine.whole_line(),
            stand: mine.stand().cloned(),
            items: items.map(|items| items.items().to_vec()).unwrap_or_default(),
            caret: items.filter(|_| mine.types()).map(|items| items.cursor()),
            part: mine.part().cloned(),
        }
    }

    /// Whether the person still has this in hand, and asked for no other letter that is on its way.
    fn is_still(&self, mine: &EditState) -> bool {
        let now = InHand::of(mine);
        // The step itself can end the typing and close what was open.
        let caret = now.caret.is_none() || now.caret == self.caret;
        let part = now.part.is_none() || now.part == self.part;
        let same = (now.held, now.line, now.whole_line) == (self.held, self.line, self.whole_line);
        same && caret && part && now.stand == self.stand && now.items == self.items && mine.waits().is_none()
    }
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
        if self.undone.as_ref().is_none_or(|undone| undone.in_line.is_some()) {
            self.undone = Some(Undone { font: Arc::clone(&cx.view.doc.font), waits: 0, in_line: None });
        }
    }

    /// The step that is done again shows in a line, which has its new letters by now. `pass`: this one of the main window.
    pub fn undone_in_line(&mut self, pass: u64) {
        let hand = InHand::of(&self.mine);
        if let Some(undone) = &mut self.undone {
            undone.in_line = Some(InLine { hand, pass });
        }
    }

    /// Nothing is looked for any more once the person went on while the step waited for its line: with another letter, line or
    /// place on the axes, or in another view. Ask in every pass before the lines are laid out, which can hold another letter by
    /// itself.
    pub fn undone_waits(&mut self, pass: u64) {
        let Some(line) = self.undone.as_mut().and_then(|undone| undone.in_line.as_mut()) else { return };
        if pass.saturating_sub(line.pass) > 1 || !line.hand.is_still(&self.mine) {
            self.undone = None;
        } else {
            line.pass = pass;
        }
    }

    /// The person moved the view: a step that waits for its line does not move it back.
    pub fn looks_elsewhere(&mut self) {
        self.undone = self.undone.take().filter(|undone| undone.in_line.is_none());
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
        if undone.in_line.is_some() && !self.whole {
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
        let mut undone = Undone { font: Arc::clone(&s.doc().unwrap().font), waits: 0, in_line: None };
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
        let mut undone = Undone { font: before, waits: 0, in_line: None };
        let renamed = |from: &str, to: &str| Renamed { from: from.into(), to: to.into() };
        undone.rename(&[renamed("l", "o"), renamed("added", "added.x")]);
        assert!(changes(&undone.font, &s.doc().unwrap().font).is_empty());
    }
}
