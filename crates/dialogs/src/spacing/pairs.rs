//! Kerning pairs in the lists of the dialogs.

use egui::{Align, Align2, Color32, FontId, Layout, Rect, Ui, UiBuilder, pos2, vec2};
use glyphcraft_kit::controls::{check_box, words_in};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Cx, Look, gap, size};
use glyphcraft_spacing::kerning::{Direction, KernIndex, Position, facing};
use glyphcraft_widgets::blocks::Side;
use glyphcraft_widgets::fields::trimmed;
use glyphcraft_widgets::kern_pairs;

/// The part of the height the em takes, and where the letters stand in it.
const EM: f32 = 0.8;
const FOOT: f32 = 0.74;
/// The room of a box to tick.
pub const TICK: f32 = 24.0;

/// The letter a side is shown with: of a group the one named like it, else the first.
pub fn letter(index: &KernIndex, direction: Direction, position: Position, side: &str) -> Option<String> {
    let Some(group) = side.strip_prefix('@') else { return Some(side.to_owned()) };
    let facing = facing(direction, position);
    index.members(facing, group).find(|name| *name == group).or_else(|| index.members(facing, group).next()).map(str::to_owned)
}

/// Two sides as the block with pairs shows them.
pub fn both(left: &str, right: &str) -> [Side; 2] {
    [Side::new(left), Side::new(right)]
}

/// Two letters, in the order they are read, and how they stand.
pub struct Picture<'a> {
    pub letters: [Option<&'a str>; 2],
    pub master: &'a str,
    pub right_to_left: bool,
    pub value: f64,
}

/// The two letters in `room` with their value between them.
pub fn picture(ui: &Ui, cx: &Cx<'_>, doc: &DocState, room: Rect, picture: &Picture<'_>, ink: Color32) {
    let [first, second] = picture.letters;
    let (left, right) = if picture.right_to_left { (second, first) } else { (first, second) };
    let width = |name: Option<&str>| doc.font.glyph(name?)?.layer(picture.master).map(|layer| layer.width);
    let (Some(one), Some(other)) = (width(left), width(right)) else { return };
    let between = one + picture.value;
    let scale = (room.height() * EM / f32::from(doc.font.units_per_em.max(1))).min(room.width() / (between + other).max(1.0) as f32);
    let start = room.center().x - (between + other) as f32 * scale / 2.0;
    let foot = room.top() + room.height() * FOOT;
    let painter = ui.painter().with_clip_rect(room.intersect(ui.clip_rect()));
    for (name, at) in [(left, 0.0), (right, between)] {
        if let Some(path) = name.and_then(|name| cx.letters.outline(doc, name, picture.master)) {
            fill(&painter, &path, pos2(start + at as f32 * scale, foot), scale, ink);
        }
    }
}

/// The names of the two sides beside each other, as in the panel Kerning.
pub fn sides(ui: &Ui, room: Rect, left: &str, right: &str) {
    let half = ((room.width() - gap::XS) / 2.0).max(0.0);
    let cell = Rect::from_min_size(room.min, vec2(half, room.height()));
    kern_pairs::side(ui, cell, left);
    kern_pairs::side(ui, cell.translate(vec2(half + gap::XS, 0.0)), right);
}

/// A box to tick at the left of `row`, which shows the `name` itself; says whether it was clicked.
pub fn tick(ui: &mut Ui, row: Rect, id: impl std::hash::Hash + std::fmt::Debug, name: &str, on: bool) -> bool {
    let place = row.with_max_x(row.left() + TICK);
    let mut cell = ui.new_child(UiBuilder::new().max_rect(place).id_salt(id).layout(Layout::left_to_right(Align::Center)));
    cell.set_clip_rect(place.intersect(ui.clip_rect()));
    check_box(&mut cell, name, on).is_some()
}

/// The height of a row with a change; the room of a pair, of what stands between it before and after, and of the numbers.
pub const ROW: f32 = 40.0;
const PICTURE: f32 = 78.0;
const ARROW: f32 = 20.0;
const VALUES: f32 = 92.0;

/// A pair whose value changes, `None` where it has none.
pub struct Change<'a> {
    pub letters: [Option<&'a str>; 2],
    pub master: &'a str,
    pub right_to_left: bool,
    pub was: Option<f64>,
    pub then: Option<f64>,
}

/// The pair before and after and its values at the right of `row`; gives the room left beside them.
pub fn change(ui: &Ui, cx: &Cx<'_>, doc: &DocState, row: Rect, change: &Change<'_>) -> Rect {
    let look = Look::of(ui);
    let words = FontId::proportional(size::WORDS);
    let (rest, values) = row.split_left_right_at_x(row.right() - VALUES);
    let (rest, pictures) = rest.split_left_right_at_x(rest.right() - PICTURE * 2.0 - ARROW);
    let before = pictures.with_max_x(pictures.left() + PICTURE);
    let after = pictures.with_min_x(pictures.right() - PICTURE);
    let shown = |value: Option<f64>| Picture {
        letters: change.letters,
        master: change.master,
        right_to_left: change.right_to_left,
        value: value.unwrap_or(0.0),
    };
    picture(ui, cx, doc, before, &shown(change.was), look.quiet);
    let between = Rect::from_x_y_ranges(before.right()..=after.left(), row.y_range());
    words_in(ui, between, "→", words.clone(), look.quiet, Align2::CENTER_CENTER);
    picture(ui, cx, doc, after, &shown(change.then), look.ink);
    let then = trimmed(change.then.unwrap_or(0.0), 1);
    let text = change.was.map_or_else(|| then.clone(), |was| format!("{} → {then}", trimmed(was, 1)));
    words_in(ui, values.with_max_x(values.right() - gap::S), &text, words, look.text, Align2::RIGHT_CENTER);
    rest
}

/// The name of the master with this id, where the font has several.
pub fn master_name<'a>(doc: &'a DocState, id: &str) -> &'a str {
    let several = doc.font.masters.len() > 1;
    doc.font.masters.iter().find(|master| several && master.id == id).map_or("", |master| master.name.as_str())
}
