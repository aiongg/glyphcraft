//! A rule drawn with the letters of the font: those before, what changes, those after, and what it becomes. Letters that
//! are read from right to left stand that way.

use egui::{Align2, Color32, Painter, Pos2, Rect, Ui, pos2};

use super::book::{Does, Part, Rule, Set};
use super::fill;
use super::words::RuleWords;
use crate::places::kit::lay_line;
use crate::places::kit::text::say_on;
use crate::places::shared::ink::Ink;
use crate::places::shared::store::View;
use crate::places::tokens::{Look, font, gap, size};

/// The size of the letters of a rule.
pub const LETTERS: f32 = 30.0;
/// Letters drawn of a set, and of a choice of forms.
const FEW: usize = 3;
const FORMS: usize = 6;
/// Between two places of a rule, and between the letters of a set.
const SPACE: f32 = 12.0;
const CLOSE: f32 = 3.0;
/// The room of the arrow.
const ARROW: f32 = 28.0;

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
            end += self.words(&format!("+{more}"), end + CLOSE, y) + CLOSE;
        }
        (end - CLOSE - x).max(0.0)
    }

    /// Several sets, one after the other as they are read; returns where they end.
    pub fn sets(&self, sets: &[Set], to_left: bool, (mut x, y): (f32, f32), few: usize, colour: Color32) -> f32 {
        let mut each: Vec<&Set> = sets.iter().collect();
        if to_left {
            each.reverse();
        }
        for set in each {
            x += self.set(set, (x, y), few, colour) + SPACE;
        }
        x
    }
}

/// Draws `rule` in `rect`; returns the sets one can open.
pub fn rule(ui: &Ui, view: &View, ink: &Ink, rule: &Rule, rect: Rect, words: &RuleWords) -> Vec<Zone> {
    let look = Look::of(ui);
    let y = rect.center().y;
    let mut zones = Vec::new();
    match rule.does {
        Does::Code => {
            lay_line(ui, rect.left_center(), &rule.text, font(size::TEXT), look.quiet, rect.width());
            return zones;
        }
        Does::Runs => {
            let says = fill(words.runs.as_str(), "name", rule.runs.as_deref().unwrap_or_default());
            lay_line(ui, rect.left_center(), &says, font(size::TEXT), look.text, rect.width());
            return zones;
        }
        _ => {}
    }
    let pen = Pen { painter: ui.painter().with_clip_rect(ui.clip_rect().intersect(rect)), view, ink, look, size: LETTERS };
    let to_left = rule.to_left(&view.doc.order);
    let mut x = rect.left();
    let mut draw = |part: Part, colour: Color32, few: usize, x: &mut f32| {
        let mut each: Vec<(usize, &Set)> = rule.part(part).iter().enumerate().collect();
        if to_left {
            each.reverse();
        }
        for (at, set) in each {
            let from = *x;
            *x += pen.set(set, (*x, y), few, colour);
            if set.class.is_some() || set.count > 1 {
                let zone = Rect::from_min_max(pos2(from - CLOSE, rect.top() + gap::XS), pos2(*x + CLOSE, rect.bottom() - gap::XS));
                zones.push(Zone { rect: zone.intersect(rect), part, at });
            }
            *x += SPACE;
        }
    };
    let mut parts = [(Part::Before, look.quiet), (Part::Input, look.ink), (Part::After, look.quiet)];
    if to_left {
        parts.reverse();
    }
    for (part, colour) in parts {
        draw(part, colour, FEW, &mut x);
    }
    let arrow = |x: &mut f32| {
        say_on(&pen.painter, Pos2::new(*x + ARROW / 2.0 - SPACE / 2.0, y), Align2::CENTER_CENTER, "→", font(size::TEXT), look.quiet);
        *x += ARROW;
    };
    let said = match rule.does {
        Does::Not => Some(words.stays.as_str()),
        Does::Gone => Some(words.goes.as_str()),
        Does::Named => Some(words.named.as_str()),
        Does::Moves => Some(rule.amounts.as_str()),
        _ => None,
    };
    if !matches!(rule.does, Does::Not | Does::Moves) {
        arrow(&mut x);
    }
    match said {
        Some(said) => {
            pen.words(said, x, y);
        }
        None => draw(Part::Results, look.hold, if rule.does == Does::Choice { FORMS } else { FEW }, &mut x),
    }
    zones
}
