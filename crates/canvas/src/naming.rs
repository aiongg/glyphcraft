//! 23.2.9 The name of an anchor, typed at its place: after *Add Anchor…*, or a double click on an anchor. Below the field stand
//! the names that do something, each with what it does. Return takes the name, Esc leaves everything as it was.

use egui::{Align2, FontId, Key, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_geom::Point;
use glyphcraft_kit::controls::{field_escape, fresh};
use glyphcraft_kit::engine::model::LayerSide;
use glyphcraft_kit::{gap, json, size};

use crate::hand::Held;
use crate::open::Open;
use crate::{Page, has_keys, sided};

const WIDTH: f32 = 300.0;
const ROW: f32 = 22.0;
const NAME: f32 = 84.0;
/// The most characters of a name.
const MOST: usize = 100;

/// The names that do something.
const NAMES: [(&str, &str); 12] = [
    ("top", "Accents above stand here"),
    ("bottom", "Accents below stand here"),
    ("ogonek", "The ogonek joins here"),
    ("center", "Strokes through the letter stand here"),
    ("topright", "The caron of d, l and t stands here"),
    ("_top", "In an accent: laid on top of the letter"),
    ("_bottom", "In an accent: laid on bottom of the letter"),
    ("entry", "The letter before joins here"),
    ("exit", "The next letter joins here"),
    ("caret_1", "The text cursor stops here in a ligature"),
    ("top_1", "Accents of a ligature's first letter"),
    ("top_2", "Accents of a ligature's second letter"),
];

/// A name that is being typed.
#[derive(Clone, Debug)]
pub(crate) struct Naming {
    glyph: String,
    layer: String,
    side: LayerSide,
    at: Point,
    /// The name before; `None` for a new anchor.
    was: Option<String>,
    text: String,
    /// The row the arrows chose.
    row: Option<usize>,
    begins: bool,
    /// The old name was marked, once.
    marked: bool,
}

impl Naming {
    pub fn add(glyph: &str, (layer, side): (&str, LayerSide), at: Point) -> Naming {
        Naming { glyph: glyph.to_owned(), layer: layer.to_owned(), side, at, was: None, text: String::new(), row: None, begins: true, marked: false }
    }

    pub fn rename(glyph: &str, layer: (&str, LayerSide), at: Point, name: String) -> Naming {
        Naming { was: Some(name.clone()), text: name, ..Naming::add(glyph, layer, at) }
    }
}

/// The field and its list; `true` while they have the keys.
pub(crate) fn show(ui: &mut Ui, page: &Page<'_>, held: &Held) -> bool {
    if !ui.is_enabled() {
        return held.borrow().naming.is_some();
    }
    let Some(mut naming) = held.borrow_mut().naming.take() else { return false };
    let Some(open) = Open::of(page).filter(|open| open.glyph.name == *naming.glyph && open.layer.id == naming.layer && open.side == naming.side)
    else {
        return false;
    };
    // Asked before the field is drawn, which takes the keys out of the input.
    let escape = fresh(ui) && field_escape(ui);
    let enter = fresh(ui) && ui.input(|input| input.key_pressed(Key::Enter));
    let look = &page.look;
    let taken = |name: &str| naming.was.as_deref() != Some(name) && open.layer.anchors.iter().any(|anchor| anchor.name == name);
    // While the old name stands unchanged, all names are offered.
    let typed = if naming.was.as_deref() == Some(naming.text.as_str()) { "" } else { naming.text.trim() };
    let rows: Vec<(&str, &str)> = NAMES.into_iter().filter(|(name, _)| name.contains(typed) && !taken(name)).collect();
    let bad = taken(naming.text.trim());
    let at = open.at(naming.at.x, naming.at.y);
    let height = size::CONTROL + ROW * (rows.len() as f32 + if bad { 1.0 } else { 0.0 }) + 3.0 * gap::S;
    // Beside the anchor, and always whole inside the page.
    let left = (at.x + 14.0).clamp(page.room.left(), (page.room.right() - WIDTH).max(page.room.left()));
    let top = (at.y - size::CONTROL).clamp(page.room.top(), (page.room.bottom() - height).max(page.room.top()));
    let sheet = Rect::from_min_size(pos2(left, top), vec2(WIDTH, height));
    let mut taken_name = None;
    let area = egui::Area::new(egui::Id::unique("canvas.anchor-name")).order(egui::Order::Foreground).fixed_pos(sheet.min).constrain(false);
    let shown = area.show(ui.ctx(), |ui| {
        let ground = ui.allocate_rect(sheet, Sense::click_and_drag());
        ui.painter().rect(sheet, 6.0, look.pane, look.rule(), egui::StrokeKind::Inside);
        let place = Rect::from_min_size(sheet.min + vec2(gap::S, gap::S), vec2(WIDTH - 2.0 * gap::S, size::CONTROL));
        let field = egui::TextEdit::singleline(&mut naming.text)
            .id(egui::Id::unique("canvas.anchor-name.field"))
            .font(FontId::proportional(size::WORDS))
            .background_color(look.paper)
            .text_color(look.text)
            .hint_text("Name of the anchor")
            // Tab takes a suggestion.
            .lock_focus(true)
            .char_limit(MOST);
        let field = ui.put(place, field);
        let mut y = place.bottom() + gap::S / 2.0;
        if bad {
            ui.painter().text(
                pos2(place.left(), y + ROW / 2.0),
                Align2::LEFT_CENTER,
                "This name is taken",
                FontId::proportional(size::SMALL),
                look.bad,
            );
            y += ROW;
        }
        for (index, (name, does)) in rows.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(sheet.left() + gap::S / 2.0, y), vec2(WIDTH - gap::S, ROW));
            let response = ui.interact(rect, ui.scope_id().with(("name", *name)), Sense::click_and_drag());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *name));
            if naming.row == Some(index) || response.hovered() {
                ui.painter().rect_filled(rect, 4.0, look.hover);
            }
            let font = |points| FontId::proportional(points);
            ui.painter().text(rect.left_center() + vec2(gap::S / 2.0, 0.0), Align2::LEFT_CENTER, *name, font(size::WORDS), look.text);
            let words = ui.painter().with_clip_rect(rect);
            words.text(rect.left_center() + vec2(NAME, 0.0), Align2::LEFT_CENTER, *does, font(size::SMALL), look.quiet);
            if response.clicked() {
                taken_name = Some((*name).to_owned());
            }
            y += ROW;
        }
        (field, ground)
    });
    let (field, _) = shown.inner;
    if !fresh(ui) {
        held.borrow_mut().naming = Some(naming);
        return true;
    }
    if naming.begins && !escape && !enter {
        naming.begins = !has_keys(&field);
        if naming.begins {
            field.request_focus();
            // The old name is marked, so that typing replaces it.
            if !std::mem::replace(&mut naming.marked, true) {
                mark(ui, field.id, 0, naming.text.chars().count());
            }
            ui.ctx().request_repaint();
        }
        held.borrow_mut().naming = Some(naming);
        return true;
    }
    let (down, up, tab, pressed, at) = ui.input(|input| {
        let key = |key| input.key_pressed(key);
        (key(Key::ArrowDown), key(Key::ArrowUp), key(Key::Tab), input.pointer.any_pressed(), input.pointer.interact_pos())
    });
    if field.changed() {
        naming.row = None;
    }
    // Tab writes the chosen suggestion, or the only one, into the field.
    let only = rows.first().filter(|_| rows.len() == 1);
    if tab && let Some((name, _)) = naming.row.and_then(|row| rows.get(row)).or(only) {
        naming.text = (*name).to_owned();
        naming.row = None;
        let end = naming.text.chars().count();
        mark(ui, field.id, end, end);
    }
    let last = rows.len().checked_sub(1);
    if down {
        naming.row = last.map(|last| naming.row.map_or(0, |row| row.saturating_add(1).min(last)));
    } else if up {
        naming.row = naming.row.and_then(|row| row.checked_sub(1));
    }
    if enter {
        let own = naming.row.and_then(|row| rows.get(row)).map_or(naming.text.trim(), |(name, _)| *name);
        if own.is_empty() || taken(own) {
            // Return leaves the field; it takes the keys back until the name is a good one.
            naming.begins = true;
        } else {
            taken_name = Some(own.to_owned());
        }
    }
    if let Some(name) = taken_name {
        field.surrender_focus();
        take(page, naming, &name);
        return true;
    }
    let elsewhere = pressed && at.is_none_or(|at| !sheet.contains(at));
    if elsewhere || escape {
        field.surrender_focus();
        held.borrow_mut().deaf = elsewhere;
        return true;
    }
    if field.lost_focus() {
        naming.begins = true;
        ui.ctx().request_repaint();
    }
    held.borrow_mut().naming = Some(naming);
    true
}

/// Marks a part of the text; without a length it is where the cursor stands.
pub(crate) fn mark(ui: &Ui, id: egui::Id, from: usize, to: usize) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
    state.store(ui.ctx(), id);
}

fn take(page: &Page<'_>, naming: Naming, name: &str) {
    let Naming { glyph, layer, side, at, was, .. } = naming;
    match was {
        Some(was) if was == name => {}
        Some(was) => page.cx.run("anchor.rename", sided(json!({ "glyph": glyph, "layer": layer, "anchor": was, "name": name }), side)),
        None => page.cx.run("anchor.add", sided(json!({ "glyph": glyph, "layer": layer, "name": name, "x": at.x, "y": at.y }), side)),
    }
}
