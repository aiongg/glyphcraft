//! 23.2.9 The name of an anchor, typed at its place: after *Add Anchor…*, or a double click on an anchor. Below the field stand
//! the usual names, each with its place on a small letter. Return takes the name, Esc leaves everything as it was.

use std::sync::Arc;

use egui::{Align2, FontId, Key, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_geom::{BezPath, Point, Shape as _};
use glyphcraft_kit::controls::{field_escape, fresh};
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::model::{Font, LayerSide};
use glyphcraft_kit::{Way, fill, gap, json, size, t};
use glyphcraft_tools::side_view;

use crate::hand::Held;
use crate::open::Open;
use crate::{Page, has_keys, holds_for, sided};

const WIDTH: f32 = 170.0;
const ROW: f32 = 32.0;
const FIELD: f32 = 28.0;
/// The most rows that show at once; the others scroll.
const SHOWN: usize = 7;
/// The square of the small letter.
const PICTURE: f32 = 28.0;
/// The most characters of a name.
const MOST: usize = 100;
/// The name of a new anchor until another one is chosen.
const NEW: &str = "newAnchor";

/// The usual names, each with its place on a letter: from the left and from the top of its box.
const NAMES: [(&str, f32, f32); 15] = [
    ("top", 0.5, 0.0),
    ("topleft", 0.0, 0.0),
    ("topright", 1.0, 0.0),
    ("center", 0.5, 0.5),
    ("bottom", 0.5, 1.0),
    ("bottomright", 0.9, 1.0),
    ("ogonek", 0.9, 1.0),
    ("_top", 0.5, 0.2),
    ("_bottom", 0.5, 0.8),
    ("entry", 0.0, 0.85),
    ("exit", 1.0, 0.85),
    ("bottomleft", 0.0, 1.0),
    ("caret_1", 0.5, 0.85),
    ("top_1", 0.25, 0.0),
    ("top_2", 0.75, 0.0),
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
    /// What the field held when it opened: all names are offered until it says something else.
    first: String,
    /// The row the arrows chose.
    row: Option<usize>,
    begins: bool,
    /// The old name was marked, once.
    marked: bool,
}

impl Naming {
    pub fn add(glyph: &str, (layer, side): (&str, LayerSide), at: Point) -> Naming {
        let (glyph, layer) = (glyph.to_owned(), layer.to_owned());
        Naming { glyph, layer, side, at, was: None, text: String::new(), first: String::new(), row: None, begins: true, marked: false }
    }

    pub fn rename(glyph: &str, layer: (&str, LayerSide), at: Point, name: String) -> Naming {
        Naming { was: Some(name.clone()), text: name.clone(), first: name, ..Naming::add(glyph, layer, at) }
    }

    /// The field at the anchor `name` of this drawing; `None` when it has no such anchor.
    pub fn of(font: &Font, glyph: &str, (layer, side): (&str, LayerSide), name: &str) -> Option<Naming> {
        let own = font.glyph(glyph)?.layers.iter().find(|own| own.id == layer)?;
        let drawing = side_view(own, side);
        let anchor = drawing.anchors.iter().find(|anchor| anchor.name == name)?;
        Some(Naming::rename(glyph, (layer, side), Point::new(anchor.x, anchor.y), name.to_owned()))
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
    let anchors = match naming.side {
        LayerSide::Foreground => Some(&open.layer.anchors),
        LayerSide::Background => open.layer.info.background.as_ref().map(|behind| &behind.anchors),
        LayerSide::Mask | LayerSide::BackgroundMask => None,
    };
    let held_name = |name: &str| anchors.is_some_and(|anchors| anchors.iter().any(|anchor| anchor.name == name));
    let taken = |name: &str| naming.was.as_deref() != Some(name) && held_name(name);
    // A new anchor has a name from the start.
    if naming.was.is_none() && naming.first.is_empty() {
        let numbered = |n: u32| if n == 1 { NEW.to_owned() } else { format!("{NEW}_{n}") };
        naming.first = (1..1000).map(numbered).find(|name| !held_name(name)).unwrap_or_else(|| NEW.to_owned());
        naming.text = naming.first.clone();
    }
    let untouched = naming.text == naming.first;
    let typed = if untouched { "" } else { naming.text.trim() };
    let rows: Vec<(&str, f32, f32)> = NAMES.into_iter().filter(|(name, ..)| name.starts_with(typed) && !taken(name)).collect();
    let bad = taken(naming.text.trim());
    // The row Return takes: the chosen one, else the first of what was typed, and for a new anchor the first of all.
    let lit = naming.row.or_else(|| (!rows.is_empty() && !bad && (!untouched || naming.was.is_none())).then_some(0));
    let at = open.at(naming.at.x, naming.at.y);
    let head = FIELD + gap::xs() + if bad { ROW } else { 0.0 };
    let fitting = ((page.room.height() - head - 2.0 * gap::xs()) / ROW).floor().max(1.0);
    let list = ROW * (rows.len().min(SHOWN) as f32).min(fitting);
    let height = head + list + 2.0 * gap::xs();
    // Beside the anchor, and always whole inside the page.
    let left = (at.x + 14.0).clamp(page.room.left(), (page.room.right() - WIDTH).max(page.room.left()));
    let top = (at.y - size::control()).clamp(page.room.top(), (page.room.bottom() - height).max(page.room.top()));
    let sheet = Rect::from_min_size(pos2(left, top), vec2(WIDTH, height));
    // A new anchor shows at its place while it is named.
    if naming.was.is_none() {
        ui.painter().circle_filled(at, 4.0, look.bad);
    }
    let letter = page.cx.doc().map(|doc| (doc, doc.font.glyph("a").and_then(|_| page.cx.letters.outline(doc, "a", &open.master.id))));
    let arrows = ui.input(|input| input.key_pressed(Key::ArrowDown) || input.key_pressed(Key::ArrowUp));
    let mut taken_name = None;
    let area = egui::Area::new(egui::Id::unique("canvas.anchor-name")).order(egui::Order::Foreground).fixed_pos(sheet.min).constrain(false);
    let shown = area.show(ui.ctx(), |ui| {
        ui.allocate_rect(sheet, Sense::click_and_drag());
        ui.painter().rect(sheet, 8.0, look.paper, look.rule(), egui::StrokeKind::Inside);
        let place = Rect::from_min_size(sheet.min + vec2(gap::xs(), gap::xs()), vec2(WIDTH - 2.0 * gap::xs(), FIELD));
        let field = egui::TextEdit::singleline(&mut naming.text)
            .id(egui::Id::unique("canvas.anchor-name.field"))
            .font(FontId::proportional(size::WORDS))
            .background_color(look.paper)
            .text_color(look.text)
            .hint_text(t("Name of the anchor"))
            // Tab takes a suggestion.
            .lock_focus(true)
            .char_limit(MOST);
        ui.visuals_mut().selection.bg_fill = look.soft;
        ui.visuals_mut().selection.stroke.color = look.text;
        let field = ui.put(place, field);
        ui.painter().rect_stroke(place, 5.0, egui::Stroke::new(1.0, look.hold), egui::StrokeKind::Inside);
        let mut y = place.bottom() + gap::xs();
        if bad {
            let words = fill!("Already has an anchor {name}", name = naming.text.trim());
            let painter = ui.painter().with_clip_rect(sheet);
            let words = painter.layout(words.shown().to_owned(), FontId::proportional(size::SMALL), look.bad, place.width());
            let row = Rect::from_min_size(pos2(place.left(), y), vec2(place.width(), ROW));
            painter.galley(Way::of(row).anchor(Align2::LEFT_CENTER).align_size_within_rect(words.size(), row).min, words, look.bad);
            y += ROW;
        }
        let room = Rect::from_min_size(pos2(place.left(), y), vec2(place.width(), list));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(room));
        inner.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt("anchor-names").max_height(list).auto_shrink(false).show(&mut inner, |ui| {
            for (index, (name, from_left, from_top)) in rows.iter().enumerate() {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *name));
                if lit == Some(index) {
                    if arrows {
                        response.scroll_to_me(None);
                    }
                    ui.painter().rect_filled(rect, 5.0, look.hover);
                } else if response.hovered() {
                    ui.painter().rect_filled(rect, 5.0, look.hover.gamma_multiply(0.5));
                }
                let way = Way::of(rect);
                let square = Rect::from_center_size(pos2(rect.left() + gap::xs() + PICTURE / 2.0, rect.center().y), vec2(PICTURE, PICTURE));
                small_letter(
                    ui,
                    page,
                    way.rect(square),
                    letter.as_ref().and_then(|(doc, path)| Some((*doc, path.as_ref()?))),
                    &open.master.id,
                    (*from_left, *from_top),
                );
                let start = way.pos(pos2(square.right() + gap::s(), rect.center().y));
                ui.painter().text(start, way.anchor(Align2::LEFT_CENTER), *name, FontId::proportional(size::WORDS), look.text);
                if response.clicked() {
                    taken_name = Some((*name).to_owned());
                }
            }
        });
        field
    });
    let field = shown.inner;
    holds_for(&field, &naming.glyph);
    if !fresh(ui) {
        held.borrow_mut().naming = Some(naming);
        return true;
    }
    if naming.begins && !escape && !enter {
        naming.begins = !has_keys(&field);
        if naming.begins {
            field.request_focus();
            // The name is marked, so that typing replaces it.
            if !std::mem::replace(&mut naming.marked, true) {
                mark(ui, field.id, 0, naming.text.chars().count());
            }
            ui.ctx().request_repaint();
        }
        held.borrow_mut().naming = Some(naming);
        return true;
    }
    let (down, up, tab, pressed, pointer) = ui.input(|input| {
        let key = |key| input.key_pressed(key);
        (key(Key::ArrowDown), key(Key::ArrowUp), key(Key::Tab), input.pointer.any_pressed(), input.pointer.interact_pos())
    });
    if field.changed() {
        naming.row = None;
    }
    // Tab writes the lit suggestion into the field.
    if tab && let Some((name, ..)) = lit.and_then(|row| rows.get(row)) {
        naming.text = (*name).to_owned();
        naming.row = None;
        let end = naming.text.chars().count();
        mark(ui, field.id, end, end);
    }
    let last = rows.len().checked_sub(1);
    if down {
        naming.row = last.map(|last| lit.map_or(0, |row| row.saturating_add(1).min(last)));
        ui.ctx().request_repaint();
    } else if up {
        naming.row = last.map(|_| lit.map_or(0, |row| row.saturating_sub(1)));
        ui.ctx().request_repaint();
    }
    if enter {
        let own = lit.and_then(|row| rows.get(row)).map_or(naming.text.trim(), |(name, ..)| *name);
        if own.is_empty() || taken(own) {
            // Return leaves the field; it takes the keys back until the name is a good one.
            naming.begins = true;
        } else {
            taken_name = Some(own.to_owned());
        }
    }
    let elsewhere = pressed && pointer.is_none_or(|pointer| !sheet.contains(pointer));
    // A new anchor is there already: a click elsewhere keeps it, under what was typed if that is free.
    if elsewhere && taken_name.is_none() && naming.was.is_none() {
        let own = naming.text.trim();
        taken_name = Some(if own.is_empty() || taken(own) { naming.first.clone() } else { own.to_owned() });
    }
    if let Some(name) = taken_name {
        field.surrender_focus();
        glyphcraft_kit::give();
        held.borrow_mut().deaf = elsewhere;
        take(page, naming, &name);
        return true;
    }
    if elsewhere || escape {
        field.surrender_focus();
        glyphcraft_kit::give();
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

/// A small letter with a red dot where an anchor of a usual name sits. Without a letter a in the font: a pale n.
fn small_letter(ui: &Ui, page: &Page<'_>, square: Rect, letter: Option<(&DocState, &Arc<BezPath>)>, master: &str, (from_left, from_top): (f32, f32)) {
    let body = match letter {
        Some((doc, path)) => {
            let bounds = path.bounding_box();
            let high = bounds.height().max(bounds.width()).max(1.0);
            let scale = (f64::from(PICTURE - 8.0) / high) as f32;
            let left = square.center().x - (bounds.x0 + bounds.x1) as f32 / 2.0 * scale;
            let base = square.center().y + (bounds.y0 + bounds.y1) as f32 / 2.0 * scale;
            page.cx.letters.paint(ui.painter(), doc, "a", master, pos2(left, base), scale, page.look.quiet);
            let at = |x: f64, y: f64| pos2(left + x as f32 * scale, base - y as f32 * scale);
            Rect::from_two_pos(at(bounds.x0, bounds.y0), at(bounds.x1, bounds.y1))
        }
        None => {
            ui.painter().text(square.center(), Align2::CENTER_CENTER, "n", FontId::proportional(PICTURE - 6.0), page.look.quiet);
            Rect::from_center_size(square.center(), vec2(12.0, 14.0))
        }
    };
    ui.painter().circle_filled(body.lerp_inside(vec2(from_left, from_top)), 2.5, page.look.bad);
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
