//! A rule drawn with the glyphs of the font: those before, what changes, those after, and what it becomes. Glyphs that
//! are read from right to left stand that way.

use std::sync::Arc;

use egui::{Align2, Color32, Painter, Rect, Ui, pos2};

use super::book::{Does, Part, Rule, Set};
use super::fill;
use super::words::RuleWords;
use crate::places::kit::text::say_on;
use crate::places::kit::{Way, lay_line, way};
use crate::places::proof::effects;
use crate::places::shared::ink::Ink;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, part, size};

/// The size of the letters of a rule.
const LETTERS: f32 = 24.0;
/// Letters drawn of a set, and of a choice of forms.
const FEW: usize = 3;
const FORMS: usize = 6;
/// Between two places of a rule, and between the letters of a set.
const SPACE: f32 = 12.0;
const CLOSE: f32 = 3.0;
/// How far the baseline lies under the middle of the room, in ems.
const MIDDLE: f32 = 0.35;

/// A set in the picture that can be opened.
pub struct Zone {
    pub rect: Rect,
    pub part: Part,
    pub at: usize,
}

/// Draws letters of one size on one painter.
pub struct Pen<'a> {
    pub painter: Painter,
    pub view: &'a View,
    pub ink: &'a Ink,
    pub look: &'a Look,
    pub size: f32,
}

impl Pen<'_> {
    /// Where glyphs begin that stand in `room` as one line, at the end of it where one begins to read. Turned they keep their
    /// order, which is that of the font, so their width must be known first: `draw` draws them unseen and gives it.
    pub fn begin(&self, room: Rect, draw: impl FnOnce(&Pen<'_>) -> f32) -> f32 {
        if !way::from_right() {
            return room.left();
        }
        let mut painter = self.painter.clone();
        painter.set_invisible();
        (room.right() - draw(&Pen { painter, ..*self })).max(room.left())
    }

    /// Words with their middle at the height `y`; returns how wide they are.
    fn words(&self, words: &str, x: f32, y: f32) -> f32 {
        say_on(&self.painter, pos2(x, y), Align2::LEFT_CENTER, words, font(size::SMALL), self.look.quiet).width()
    }

    /// One letter from `x` on, the middle of the row at `y`; returns how wide it is. One that shows nothing, like a space, is
    /// written by its name.
    fn letter(&self, name: &str, x: f32, y: f32, colour: Color32) -> f32 {
        let drawn = self.view.get(name);
        let Some(bounds) = drawn.bounds else { return self.words(name, x, y) };
        let scale = self.size / self.view.em() as f32;
        // A mark takes no room of its own in a text; here it stands alone.
        let alone = drawn.width <= 0.0;
        let shift = if alone { -bounds.x0 as f32 * scale } else { 0.0 };
        let width = if alone { bounds.width() as f32 } else { drawn.width as f32 } * scale;
        self.ink.letter(&self.painter, &drawn, pos2(x + shift, y + self.size * 0.33), scale, colour);
        width.min(self.size * 6.0)
    }

    /// The first `few` letters of a set and how many more there are.
    pub fn set(&self, set: &Set, (x, y): (f32, f32), few: usize, colour: Color32) -> f32 {
        if set.glyphs.is_empty() {
            return self.words(&set.says(), x, y);
        }
        let mut end = x;
        for name in set.glyphs.iter().take(few) {
            end += self.letter(name, end, y, colour) + CLOSE;
        }
        let more = set.count.saturating_sub(set.glyphs.len().min(few));
        if more > 0 {
            end += CLOSE + self.words(&format!("+{more}"), end + CLOSE, y) + CLOSE;
        }
        (end - CLOSE - x).max(0.0)
    }

    /// Several sets in `room`, one after the other as they are read.
    pub fn sets(&self, sets: &[Set], to_left: bool, room: Rect, few: usize, colour: Color32) {
        let mut each: Vec<&Set> = sets.iter().collect();
        if to_left {
            each.reverse();
        }
        let line = |pen: &Pen<'_>, mut x: f32| {
            for set in &each {
                x += pen.set(set, (x, room.center().y), few, colour) + SPACE;
            }
            x
        };
        line(self, self.begin(room, |pen| line(pen, 0.0) - SPACE));
    }
}

/// What the drawing of a rule needs of the window.
#[derive(Clone, Copy)]
pub struct With<'a> {
    pub view: &'a View,
    pub ink: &'a Ink,
    pub words: &'a RuleWords,
}

impl<'a> With<'a> {
    fn pen(self, ui: &Ui, rect: Rect) -> Pen<'a> {
        Pen {
            painter: ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)),
            view: self.view,
            ink: self.ink,
            look: Look::of(ui),
            size: LETTERS,
        }
    }

    /// Draws what `rule` looks at from the beginning of `rect` on: what stands before, what changes, what stands after. Gives
    /// where they end and the sets one can open.
    pub fn takes(self, ui: &Ui, rule: &Rule, rect: Rect) -> (f32, Vec<Zone>) {
        let (look, way) = (Look::of(ui), Way::of(rect));
        match rule.does {
            Does::Code => {
                lay_line(ui, rect.left_center(), &rule.text, font(part::TEXT), look.quiet, rect.width());
                return (way.x(rect.right()), Vec::new());
            }
            Does::Runs => {
                let says = fill(self.words.runs.as_str(), "name", rule.runs.as_deref().unwrap_or_default());
                lay_line(ui, rect.left_center(), &says, font(part::TEXT), look.text, rect.width());
                return (way.x(rect.right()), Vec::new());
            }
            _ => {}
        }
        let to_left = rule.to_left(&self.view.doc.order);
        let mut parts = [(Part::Before, look.quiet), (Part::Input, look.ink), (Part::After, look.quiet)];
        if to_left {
            parts.reverse();
        }
        let pen = self.pen(ui, rect);
        let line = |pen: &Pen<'_>, mut x: f32, zones: &mut Vec<Zone>| {
            for (part, colour) in parts {
                x = pen.part(rule, part, rect, (x, to_left), (FEW, colour), zones);
            }
            x
        };
        let mut zones = Vec::new();
        let from = pen.begin(rect, |pen| line(pen, 0.0, &mut Vec::new()) - SPACE);
        let to = line(&pen, from, &mut zones);
        (if way.turns() { from - SPACE } else { to }, zones)
    }

    /// Draws what `rule` makes of them from the beginning of `rect` on.
    pub fn gives(self, ui: &Ui, rule: &Rule, rect: Rect) -> Vec<Zone> {
        let look = Look::of(ui);
        let pen = self.pen(ui, rect);
        let said = match rule.does {
            Does::Not => self.words.stays.as_str(),
            Does::Gone => self.words.goes.as_str(),
            Does::Named => self.words.named.as_str(),
            Does::Moves => rule.amounts.as_str(),
            Does::Code | Does::Runs => return Vec::new(),
            Does::Form | Does::Join | Does::Split | Does::Choice => {
                let mut zones = Vec::new();
                let few = if rule.does == Does::Choice { FORMS } else { FEW };
                let to_left = rule.to_left(&self.view.doc.order);
                let line = |pen: &Pen<'_>, x: f32, zones: &mut Vec<Zone>| pen.part(rule, Part::Results, rect, (x, to_left), (few, look.ink), zones);
                line(&pen, pen.begin(rect, |pen| line(pen, 0.0, &mut Vec::new()) - SPACE), &mut zones);
                return zones;
            }
        };
        let y = rect.center().y;
        pen.words(said, pen.begin(rect, |pen| pen.words(said, 0.0, y)), y);
        Vec::new()
    }
}

impl Pen<'_> {
    /// One part of `rule` from `x` on; gives where it ends.
    fn part(
        &self,
        rule: &Rule,
        part: Part,
        rect: Rect,
        (mut x, to_left): (f32, bool),
        (few, colour): (usize, Color32),
        zones: &mut Vec<Zone>,
    ) -> f32 {
        let mut each: Vec<(usize, &Set)> = rule.part(part).iter().enumerate().collect();
        if to_left {
            each.reverse();
        }
        for (at, set) in each {
            let from = x;
            x += self.set(set, (x, rect.center().y), few, colour);
            if set.class.is_some() || set.count > 1 {
                let zone = Rect::from_min_max(pos2(from - CLOSE, rect.top()), pos2(x + CLOSE, rect.bottom()));
                zones.push(Zone { rect: zone.intersect(rect), part, at });
            }
            x += SPACE;
        }
        x
    }
}

/// The most glyphs of a picture in a list.
const PICTURED: usize = 3;

/// Draws the first of `names` in the middle of `rect`, `size` points per em or as small as they need to be.
pub fn small(ui: &Ui, rect: Rect, (view, ink): (&View, &Ink), names: &[Arc<str>], size: f32, colour: Color32) {
    if names.is_empty() || !ui.is_rect_visible(rect) {
        return;
    }
    let names = names.get(..PICTURED).unwrap_or(names);
    let em = view.em() as f32;
    let full = effects::width(view, names, size / em);
    let scale = size / em * (rect.width() / full.max(1.0)).min(1.0);
    let x = rect.center().x - effects::width(view, names, scale) / 2.0;
    effects::draw(ui.painter(), view, ink, names, (x, rect.center().y + MIDDLE * scale * em), scale, colour);
}
