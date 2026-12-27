//! 20.1.5 Kerning: every pair and group of the master in hand, and the pairs that collide. A click on a pair puts its
//! letters into the line; a right click opens the row's menu (21.2.17). In the mode *Context Kerning* the list shows the
//! pairs that count only beside certain letters.

mod collisions;
mod contexts;
mod groups;
mod line;
mod pairs;

use std::collections::HashMap;

use egui::{Rect, pos2, vec2};
use glyphcraft_kit::controls::segments;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::{Font, Glyph};
use glyphcraft_kit::menu::{menu_button, menu_row};
use glyphcraft_kit::state::Mode;
use glyphcraft_kit::{Cx, Look, Part, Ui, gap, size};

/// Glyphs dragged from the panel Glyphs, or out of a group, to be put into a group.
pub struct Dragged(pub Vec<String>);

/// The height of a row with a pair, the room of its picture and of its number.
const ROW: f32 = 32.0;
const PICTURE: f32 = 52.0;
const VALUE: f32 = 46.0;

#[derive(Default)]
pub struct Kerning {
    page: usize,
    pairs: pairs::Pairs,
    contexts: contexts::Contexts,
    groups: groups::Groups,
    collisions: collisions::Collisions,
}

impl Part for Kerning {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() || cx.master().is_none() {
            return;
        }
        ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - size::CONTROL - gap::XS).max(size::CONTROL);
            if let Some(page) = segments(ui, "Kerning Page", self.page, &["Pairs", "Groups", "Collisions"], width) {
                self.page = page;
            }
            menu_button(ui, "more", "Kerning Menu", true, |ui| menu(ui, cx));
        });
        match self.page {
            0 if cx.tab().is_some_and(|tab| tab.mode == Mode::Context) => self.contexts.show(ui, cx),
            0 => self.pairs.show(ui, cx),
            1 => self.groups.show(ui, cx),
            _ => {
                let direction = self.pairs.direction(cx);
                self.collisions.show(ui, cx, direction);
            }
        }
    }
}

/// The menu of the panel; its dialogs are those of area 23.
fn menu(ui: &mut Ui, cx: &Cx<'_>) {
    for (label, dialog) in [("Suggest Groups…", "23.3.4"), ("Auto Kern…", "23.3.5"), ("Clean Up…", "23.3.6")] {
        if menu_row(ui, label, true) {
            cx.open(dialog);
        }
    }
}

/// The columns of a row: the picture of the pair, its two sides and a number.
struct Columns {
    picture: Rect,
    left: Rect,
    right: Rect,
    value: Rect,
}

impl Columns {
    fn of(row: Rect) -> Columns {
        let picture = row.with_max_x(row.left() + PICTURE);
        let value = row.with_min_x(row.right() - VALUE);
        let from = picture.right() + gap::S;
        let width = ((value.left() - gap::S - from - gap::XS) / 2.0).max(0.0);
        let left = Rect::from_min_size(pos2(from, row.top()), vec2(width, row.height()));
        let right = left.translate(vec2(width + gap::XS, 0.0));
        Columns { picture, left, right, value }
    }
}

/// The name of the group a glyph is in on the side that faces a pair; `first` is the side of the pair that is read first.
fn facing<'a>(glyph: &'a Glyph, direction: &str, first: bool) -> Option<&'a str> {
    let groups = &glyph.kern_groups;
    let side = match (direction, first) {
        ("ltr", true) | ("rtl", false) => &groups.right,
        ("ltr", false) | ("rtl", true) => &groups.left,
        (_, true) => &groups.bottom,
        (_, false) => &groups.top,
    };
    side.as_deref()
}

/// The letters the sides of pairs are shown as; for a group its member named like it, else the first.
struct Faces<'a> {
    font: &'a Font,
    groups: [HashMap<&'a str, &'a str>; 2],
}

impl<'a> Faces<'a> {
    fn of(font: &'a Font, direction: &str) -> Faces<'a> {
        let mut groups: [HashMap<&str, &str>; 2] = [HashMap::new(), HashMap::new()];
        for glyph in font.glyphs.iter() {
            for (first, shown) in [true, false].into_iter().zip(&mut groups) {
                let Some(group) = facing(glyph, direction, first) else { continue };
                if group == glyph.name {
                    shown.insert(group, &glyph.name);
                } else {
                    shown.entry(group).or_insert(&glyph.name);
                }
            }
        }
        Faces { font, groups }
    }

    /// The letter of a side as the commands spell it; `None` for a group without a glyph.
    fn letter(&self, side: &str, first: bool) -> Option<String> {
        let [firsts, seconds] = &self.groups;
        match side.strip_prefix('@') {
            Some(group) => if first { firsts } else { seconds }.get(group).map(|name| (*name).to_owned()),
            None => self.font.glyph(side).map(|glyph| glyph.name.clone()),
        }
    }
}

/// Two letters as they stand with `value` between them, set in the font itself, as large as fits `room`.
fn picture(ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, room: Rect, glyphs: [Option<&str>; 2], value: f64, direction: &str) {
    if !ui.is_rect_visible(room) {
        return;
    }
    let width = |name: Option<&str>| {
        let glyph = name.and_then(|name| doc.font.glyph(name));
        glyph.and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == master)).map_or(0.0, |layer| layer.width)
    };
    let [first, second] = glyphs;
    let (left, right) = if direction == "rtl" { (second, first) } else { (first, second) };
    let kern = if direction == "vertical" { 0.0 } else { value };
    let total = width(left) + width(right) + kern;
    let em = f64::from(doc.font.units_per_em.max(1));
    // Smaller than the row, so that the letters of two rows stand apart; accents may reach to its edge.
    let letters = room.shrink2(vec2(0.0, 4.0));
    let scale = (f64::from(letters.height()) / (em * 1.1)).min(f64::from(room.width()) / total.max(1.0)) as f32;
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let start = room.center().x - total as f32 * scale / 2.0;
    let baseline = letters.top() + letters.height() * 0.75;
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room));
    let ink = Look::of(ui).ink;
    if let Some(name) = left {
        cx.letters.paint(&painter, doc, name, master, pos2(start, baseline), scale, ink);
    }
    if let Some(name) = right {
        let at = start + (width(left) + kern) as f32 * scale;
        cx.letters.paint(&painter, doc, name, master, pos2(at, baseline), scale, ink);
    }
}
