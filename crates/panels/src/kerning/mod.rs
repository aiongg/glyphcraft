//! 20.1.5 Kerning: every pair of the master in hand in one list, and the letters that touch. A click on a pair puts its
//! letters into the line; a second click opens every pair the row covers; a right click opens the row's menu (21.2.17).

mod collisions;
mod contexts;
mod line;
mod pairs;
mod spread;

use std::collections::HashMap;

use egui::{Color32, EventFilter, Id, Rect, Sense, Stroke, pos2, vec2};
use glyphcraft_kit::controls::{icon_button, icon_toggle, search};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::{Font, Glyph};
use glyphcraft_kit::menu::{menu_button, menu_row};
use glyphcraft_kit::state::Mode;
use glyphcraft_kit::{Cx, Look, Part, Ui, Way, gap, size, way};

pub(crate) use glyphcraft_kit::Dragged;

/// The height of a row with a pair, the room of its picture and of its number.
const ROW: f32 = 32.0;
const PICTURE: f32 = 46.0;
const VALUE: f32 = 46.0;
/// The room of the line between the search's buttons and the window of the groups.
const RULE: f32 = 5.0;

#[derive(Default)]
pub struct Kerning {
    typed: String,
    /// The letters that touch are listed, in place of the pairs.
    touching: bool,
    pairs: pairs::Pairs,
    contexts: contexts::Contexts,
    collisions: collisions::Collisions,
}

impl Part for Kerning {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        if cx.doc().is_none() || cx.master().is_none() {
            return;
        }
        ui.spacing_mut().item_spacing = vec2(gap::xs(), gap::s());
        self.pairs.follow(cx);
        self.head(ui, cx);
        if self.touching {
            let direction = self.pairs.direction(cx);
            self.collisions.show(ui, cx, direction, &self.typed);
        } else if cx.tab().is_some_and(|tab| tab.mode == Mode::Context) {
            self.contexts.show(ui, cx, &self.typed);
        } else {
            self.pairs.show(ui, cx, &self.typed);
        }
    }
}

impl Kerning {
    /// The search with its buttons.
    fn head(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        ui.horizontal(|ui| {
            // Wider buttons stand closer together, so that the search keeps the room for its words.
            let apart = (gap::xs() - (size::control() - 24.0)).max(0.0);
            ui.spacing_mut().item_spacing.x = apart;
            let buttons = 4.0 * (size::control() + apart) + RULE + apart;
            let width = (ui.available_width() - buttons).max(size::control());
            search(ui, "Find Pair", &mut self.typed, false, width);
            self.pairs.filter(ui, cx);
            if icon_toggle(ui, "pf-intersect", "Letters That Touch", self.touching) {
                self.touching = !self.touching;
            }
            let (rect, _) = ui.allocate_exact_size(vec2(RULE, size::control()), Sense::hover());
            ui.painter().vline(rect.center().x, rect.shrink(3.0).y_range(), Stroke::new(1.0, Look::of(ui).line));
            if icon_button(ui, "kern-groups", "Kerning Groups…", true) {
                let side = if self.pairs.direction(cx) == "vertical" { "bottom" } else { "left" };
                glyphcraft_widgets::kern_pairs::open_groups(cx, side, None);
            }
            menu_button(ui, "more", "Kerning Menu", true, |ui| menu(ui, cx));
        });
    }
}

/// The menu of the panel; its dialogs are those of area 23.
fn menu(ui: &mut Ui, cx: &Cx<'_>) {
    for (label, dialog) in [("Suggest Groups…", "23.3.4"), ("Auto Kern…", "23.3.5"), ("Clean Up…", "23.3.6"), ("Scale Kerning…", "23.3.10")] {
        if menu_row(ui, label, true) {
            cx.open(dialog);
        }
    }
}

/// A number as the list shows it, with a minus sign.
fn number(value: f64) -> String {
    glyphcraft_widgets::fields::trimmed(value, 1).replace('-', "−")
}

/// The keys a list takes itself while it has them.
const OWN_KEYS: EventFilter = EventFilter { tab: false, vertical_arrows: true, horizontal_arrows: true, escape: false };

/// Gives the keys to a list. What asks for them without its filter loses them in the same frame (`controls::free_keys`), and Copy
/// would then copy the open letter.
fn take_keys(ui: &Ui, keys: Id) {
    ui.memory_mut(|memory| memory.request_focus_with_filter(keys, OWN_KEYS));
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
        let row = row.shrink2(vec2(gap::s(), 0.0));
        let picture = row.with_max_x(row.left() + PICTURE);
        let value = row.with_min_x(row.right() - VALUE);
        let from = picture.right() + gap::xs();
        let width = ((value.left() - gap::xs() - from - gap::xs()) / 2.0).max(0.0);
        let left = Rect::from_min_size(pos2(from, row.top()), vec2(width, row.height()));
        let right = left.translate(vec2(width + gap::xs(), 0.0));
        Columns { picture, left, right, value }
    }

    /// The number as wide as it needs, and the room of the two sides shared by what their names need: what one side
    /// leaves free the other has.
    fn fit(mut self, needs: [f32; 3]) -> Columns {
        let [left, right, value] = needs;
        self.value.min.x = self.value.right() - value;
        let both = (self.value.left() - self.left.left() - 2.0 * gap::xs()).max(0.0);
        let width = if left + right <= both || left <= both / 2.0 {
            left
        } else if right <= both / 2.0 {
            both - right
        } else {
            both / 2.0
        };
        self.left.set_width(width);
        self.right.min.x = self.left.right() + gap::xs();
        self
    }

    /// Where they stand in `row` as the window reads. The two sides of the pair keep their order.
    fn turned(mut self, row: Rect) -> Columns {
        let way = Way::of(row);
        if way.turns() {
            // The left side then stands beside the number, which may need more room than it has in most fonts.
            self.right.max.x = self.right.right().min(self.value.left() - gap::xs());
        }
        let sides = Rect::from_x_y_ranges(self.left.left()..=self.right.right(), row.y_range());
        let moved = vec2(way.rect(sides).left() - sides.left(), 0.0);
        Columns { picture: way.rect(self.picture), left: self.left.translate(moved), right: self.right.translate(moved), value: way.rect(self.value) }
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

/// The letter each group is shown as, by the side of the pair: the member named like it, else the first.
struct Shown<'a>([HashMap<&'a str, &'a str>; 2]);

impl<'a> Shown<'a> {
    fn of(font: &'a Font, direction: &str) -> Shown<'a> {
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
        Shown(groups)
    }

    /// The glyph a side is shown as; `None` for a group without one.
    fn letter(&self, font: &Font, side: &str, at: usize) -> Option<String> {
        match side.strip_prefix('@') {
            Some(group) => self.0.get(at)?.get(group).map(|name| (*name).to_owned()),
            None => font.glyph(side).map(|glyph| glyph.name.to_string()),
        }
    }
}

/// Two letters to draw as they stand with `value` between them.
struct Letters<'a> {
    glyphs: [Option<&'a str>; 2],
    value: f64,
    direction: &'a str,
    ink: Color32,
    /// In the middle of the room, else at the edge where one begins to read.
    middle: bool,
}

/// The letters set in the font itself, `em` points to the em, smaller where they don't fit `room`.
fn picture(ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, room: Rect, em: f32, letters: &Letters<'_>) {
    if !ui.is_rect_visible(room) {
        return;
    }
    let width = |name: Option<&str>| {
        let glyph = name.and_then(|name| doc.font.glyph(name));
        glyph.and_then(|glyph| glyph.layers.iter().find(|layer| layer.id == master)).map_or(0.0, |layer| layer.width)
    };
    let [first, second] = letters.glyphs;
    if letters.direction == "vertical" {
        column(ui, cx, doc, master, room, em, letters);
        return;
    }
    let (left, right) = if letters.direction == "rtl" { (second, first) } else { (first, second) };
    let kern = letters.value;
    let total = width(left) + width(right) + kern;
    let units = f64::from(doc.font.units_per_em.max(1));
    let scale = (f64::from(em) / units).min(f64::from(room.width()) / total.max(1.0)) as f32;
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let start = if letters.middle {
        room.center().x - total as f32 * scale / 2.0
    } else if way::from_right() {
        room.right() - total as f32 * scale
    } else {
        room.left()
    };
    let baseline = room.center().y + em * 0.32;
    // Accents may reach a little beyond the room.
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room.expand(2.0)));
    if let Some(name) = left {
        cx.letters.paint(&painter, doc, name, master, pos2(start, baseline), scale, letters.ink);
    }
    if let Some(name) = right {
        let at = start + (width(left) + kern) as f32 * scale;
        cx.letters.paint(&painter, doc, name, master, pos2(at, baseline), scale, letters.ink);
    }
}

/// The two letters one below the other, as they stand in a column.
fn column(ui: &Ui, cx: &Cx<'_>, doc: &DocState, master: &str, room: Rect, em: f32, letters: &Letters<'_>) {
    let Some((top, bottom)) = doc.font.master(master).ok().map(|master| doc.font.column_em(master)) else { return };
    // Width, height and vertical origin of each.
    let stand = letters.glyphs.map(|name| {
        let layer = name.and_then(|name| doc.font.glyph(name)).and_then(|glyph| glyph.layer(master));
        let width = layer.map_or(0.0, |layer| layer.width);
        let height = layer.and_then(|layer| layer.info.vert_width).unwrap_or(top - bottom);
        (width, height, layer.and_then(|layer| layer.info.vert_origin).unwrap_or(0.0))
    });
    let total = stand[0].1 + stand[1].1 + letters.value;
    let units = f64::from(doc.font.units_per_em.max(1));
    let scale = (f64::from(em) / units).min(f64::from(room.height()) / total.max(1.0)) as f32;
    if !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let widest = stand[0].0.max(stand[1].0) as f32 * scale;
    let middle = if letters.middle { room.center().x } else { Way::of(room).x(room.left() + widest / 2.0) };
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(room.expand(2.0)));
    let mut y = room.center().y - total as f32 * scale / 2.0;
    for (name, (width, height, origin)) in letters.glyphs.into_iter().zip(stand) {
        if let Some(name) = name {
            let at = pos2(middle - width as f32 * scale / 2.0, y + (top - origin) as f32 * scale);
            cx.letters.paint(&painter, doc, name, master, at, scale, letters.ink);
        }
        y += (height + letters.value) as f32 * scale;
    }
}
