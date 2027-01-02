//! Draws the rows of the tree and reads the pointer on them.

use std::sync::Arc;

use egui::{Align2, Color32, CursorIcon, FontId, Rect, Response, Sense, Stroke, StrokeKind, pos2, vec2};
use glyphcraft_kit::controls::{Face, font_as, fresh, list_row, name_in, rename_field, words_as, words_in};
use glyphcraft_kit::engine::links::is_inside;
use glyphcraft_kit::engine::model::attach::{is_brush, is_cap, is_segment};
use glyphcraft_kit::engine::model::{Hint, Image, Layer, Shape};
use glyphcraft_kit::menu::{context_menu, menu_line, menu_row};
use glyphcraft_kit::pointed::{self, Pointed};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Cx, Label, Look, Ui, Way, fill, gap, icons, json, own, size, t, told};
use glyphcraft_widgets::adjustments;
use glyphcraft_widgets::scans::Have;

use super::editor::Editor;
use super::matching;
use super::tree::{Key, Line, Place, Sort, What, day, lines};
use super::{Here, Layers, act, foot, menus, swatch};
use crate::picture;

pub(super) const ROW: f32 = picture::ROW;
/// The width of the columns of the eye and the lock.
const COLUMN: f32 = 22.0;
/// How far a row stands in from the one it is in.
const INDENT: f32 = 12.0;
const ARROW: f32 = 14.0;
/// The square that stands for the selection.
const SQUARE: f32 = 8.0;
/// The warning and the square of a color where two signs stand in the column of the lock.
const WARNING: f32 = 13.0;
const LITTLE: f32 = 10.0;

/// What is being dragged.
#[derive(Clone, Debug)]
pub(super) enum Held {
    Shapes(Place, Vec<usize>),
    /// A version and its master, which it can be dropped on.
    Version(String, String),
    /// A background: one that a drawing holds itself, or a layer.
    Background(Place),
    /// An adjustment of the picture there: its number, and its place among them.
    Adjustment(Place, u32, usize),
}

/// The pointer goes down a column and sets what it passes.
pub(super) struct Sweep {
    lock: bool,
    on: bool,
    keys: Vec<Key>,
}

/// Where what is dragged would land.
enum Landing {
    /// Before the shape with this place, counted from the back; with the edge of the row that shows it.
    Between(Place, usize, f32),
    Onto(Place),
    /// Among the backgrounds of one master: the master, the place in their list, and the edge of the row that shows it.
    Order(String, usize, f32),
    /// Below all rows, where the backgrounds of all masters are.
    Below,
    /// Among the adjustments of a picture: the place it gets, and the edge of the row that shows it.
    Step(usize, f32),
}

/// The first row while a component or a path is open alone: what is open, and the way back.
fn way_out(ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>) {
    let Some(tab) = cx.tab().filter(|tab| !tab.inside().is_empty() || tab.alone().is_some()) else { return };
    let glyph = &here.glyph.name;
    let words = own(tab.alone().map_or_else(|| glyph.to_string(), |alone| format!("{glyph} › {}", told(&alone.name))));
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, fill!("Leave {words}", words).shown()));
    let (look, way) = (Look::of(ui), Way::of(rect));
    ui.painter().rect_filled(rect, 0.0, if response.hovered() { look.hover } else { look.band });
    let arrow = pos2(rect.left() + gap::s() + size::ICON / 2.0, rect.center().y);
    icons::paint(ui.painter(), way.pos(arrow), "move-left", size::ICON, look.icon);
    words_as(ui, way.rect(rect.with_min_x(arrow.x + size::ICON / 2.0)), &words, Face::Bold, look.text);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, look.line));
    if response.on_hover_text(t("Back (Esc)")).clicked() {
        cx.change_tab(|tab| {
            tab.go_out();
        });
    }
}

/// The masters alone, while no letter is open.
pub(super) fn masters_only(ui: &mut Ui, cx: &Cx<'_>) {
    let Some(font) = cx.font() else { return };
    for master in font.masters.iter() {
        let chosen = cx.master() == Some(&master.id);
        let (rect, response) = list_row(ui, &master.id, chosen, size::row(ROW));
        words_as(ui, rect, own(&master.name), Face::Bold, Look::of(ui).text);
        if response.clicked() {
            let id = master.id.clone();
            cx.desk(move |desk, stand| desk.show_letter_master(stand, &id));
        }
        menus::master(ui, cx, None, &response, &master.id);
    }
}

pub(super) fn show(panel: &mut Layers, ui: &mut Ui, cx: &Cx<'_>, here: &Here<'_>) {
    let reveal = follow(panel, cx, here);
    let nothing = std::collections::HashMap::new();
    let lines = lines(here, panel.touched.get(&panel.glyph).unwrap_or(&nothing), panel.filter);
    let reasons = matching::reasons(panel, ui, cx, here);
    let selected = act::selected_shapes(cx, here);
    way_out(ui, cx, here);
    let (left, width, top) = (ui.max_rect().left(), ui.available_width(), ui.cursor().top());
    let mut landing = None;
    let mut reason = None;
    let mut toggled = None;
    let mut under = None;
    for (at, line) in lines.iter().enumerate() {
        let (rect, _) = ui.allocate_exact_size(vec2(width, size::row(ROW)), Sense::hover());
        if let (Some(reveal), Key::Shape(place, index)) = (reveal, &line.key)
            && *index == reveal
            && *place == here.place()
        {
            ui.scroll_to_rect(rect, None);
        }
        // What the pointer holds reads the places of all rows; the rest is for those that are seen.
        if panel.held.is_some() && landing.is_none() {
            landing = match &panel.held {
                Some(Held::Background(from)) => orders(ui, here, from, line, rect).or_else(|| lands(ui, here, line, rect)),
                Some(Held::Adjustment(place, _, from)) => steps(ui, place, *from, line, rect),
                _ => lands(ui, here, line, rect),
            };
        }
        if !ui.is_rect_visible(rect) {
            continue;
        }
        if let Key::Shape(place, shape) = &line.key
            && panel.held.is_none()
            && ui.rect_contains_pointer(rect)
        {
            under = Some(Pointed { glyph: here.glyph.name.to_string(), layer: place.layer.clone(), side: place.side(), shape: *shape });
        }
        let row = Row { cx, here, line, lines: &lines, rect, way: Way::of(rect), chosen: chosen(cx, here, line, panel.picked.as_ref()) };
        let wrong = reasons.get(&line.key);
        if row.chosen
            && let Some(wrong) = wrong
        {
            reason.get_or_insert_with(|| wrong.clone());
        }
        if row.show(panel, ui, wrong.map(String::as_str), &selected) {
            toggled = Some(at);
        }
        let look = Look::of(ui);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, look.line));
    }
    pointed::set(ui.ctx(), under);
    let bottom = top + size::row(ROW) * lines.len() as f32;
    let way = Way::of(Rect::from_x_y_ranges(left..=left + width, top..=bottom));
    // The rows without the columns of the eye and the lock.
    let tree = way.rect(Rect::from_x_y_ranges(left + COLUMN * 2.0..=left + width, top..=bottom)).x_range();
    let held = match &panel.held {
        Some(Held::Background(from)) => Some(act::carries(here, from, None, ui.input(|input| input.modifiers.alt))),
        _ => None,
    };
    // Where a background goes behind all masters: under the rows, and in a list that scrolls at the foot of what is seen.
    let strip = held.filter(|carries| *carries).map(|_| {
        let top = bottom.min(ui.clip_rect().bottom() - size::row(ROW));
        Rect::from_x_y_ranges(tree, top..=top + size::row(ROW))
    });
    // Room below the rows: to drop on, to right-click, and to scroll the last row out from under the bar of All Masters.
    let high = (ui.clip_rect().bottom() - ui.cursor().top()).max(2.0 * size::row(ROW));
    let (_, free) = ui.allocate_exact_size(vec2(width, high), Sense::click());
    if here.layer(here.master).is_some() {
        context_menu(ui, &free, menus::MENU, |ui| {
            if menu_row(ui, "Keep Version", true) {
                act::keep(cx, here, false);
            }
            menu_line(ui);
            foot::add(panel, ui, cx, here);
        });
    }
    // Shapes dropped there go to the back of their drawing.
    if let Some(Held::Shapes(from, _)) = &panel.held
        && landing.is_none()
        && ui.input(|input| input.pointer.latest_pos()).is_some_and(|at| at.y >= bottom && ui.clip_rect().contains(at))
    {
        landing = Some(Landing::Between(from.clone(), 0, bottom));
    }
    if held.is_some() {
        let at = ui.input(|input| input.pointer.latest_pos()).filter(|at| ui.clip_rect().contains(*at));
        let below = at.is_some_and(|at| at.y >= strip.map_or(bottom, |strip| strip.top()));
        if below {
            landing = Some(Landing::Below);
        }
    }
    if let Some(strip) = strip {
        let look = Look::of(ui);
        let lit = matches!(landing, Some(Landing::Below));
        ui.painter().rect_filled(strip, 0.0, look.paper);
        ui.painter().rect_stroke(strip, 0.0, Stroke::new(if lit { 2.0 } else { 1.0 }, if lit { look.hold } else { look.line }), StrokeKind::Inside);
        let words = if lit { look.text } else { look.quiet };
        ui.painter().text(strip.center(), egui::Align2::CENTER_CENTER, t("All Masters"), egui::FontId::proportional(size::SMALL), words);
    }
    for column in 1..=2_u8 {
        let x = way.x(left + COLUMN * f32::from(column) - 0.5);
        ui.painter().vline(x, top..=bottom, Stroke::new(1.0, Look::of(ui).line));
    }
    if panel.reason != reason {
        panel.reason = reason;
        ui.ctx().request_repaint();
    }
    if let Some(line) = toggled.and_then(|at| lines.get(at)) {
        panel.touched.entry(panel.glyph.clone()).or_default().insert(line.key.clone(), line.open != Some(true));
    }
    drag(panel, ui, cx, here, landing, tree);
    if panel.sweep.is_some() && !ui.input(|input| input.pointer.primary_down()) && fresh(ui) {
        if let Some(sweep) = panel.sweep.take() {
            let swept: Vec<&Line<'_>> = lines.iter().filter(|line| sweep.keys.contains(&line.key)).collect();
            act::set_column(cx, here, &swept, sweep.lock, sweep.on);
        }
    }
}

/// Opens the way to a shape that was selected on the canvas and gives its place in the drawing.
fn follow(panel: &mut Layers, cx: &Cx<'_>, here: &Here<'_>) -> Option<usize> {
    let now = (here.place(), act::selected_shapes(cx, here));
    let (own, before) = (std::mem::take(&mut panel.own), panel.seen.replace(now.clone()));
    // A selection on the canvas that a later click in the panel doesn't belong to.
    if own || before.is_none_or(|before| before == now) {
        return None;
    }
    let first = now.1.last().copied()?;
    panel.picked = None;
    let glyph = panel.glyph.clone();
    if let Some(touched) = panel.touched.get_mut(&glyph) {
        // What holds the drawing one works in is open unless a person closed it.
        let way = [
            Key::Layer(here.open.to_owned()),
            Key::Layer(here.master.to_owned()),
            Key::Versions(here.master.to_owned()),
            Key::Set(here.layer(here.open).map(|layer| super::tree::range_of(here, layer)).unwrap_or_default()),
        ];
        touched.retain(|key, open| *open || !way.contains(key));
        if here.background {
            touched.remove(&Key::Background(here.open.to_owned()));
        }
    }
    Some(first)
}

/// Whether the row is marked: what is selected, the drawing one works in while nothing is, and the row clicked last.
fn chosen(cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, picked: Option<&Key>) -> bool {
    let selection = cx.tab().map(|tab| &tab.selection);
    let current = line.place().is_some_and(|place| place == here.place());
    match (&line.key, selection) {
        (Key::Shape(_, index), Some(selection)) => current && act::is_selected(selection, *index, nodes(&line.what)),
        (Key::Attached(_, index), Some(selection)) => current && selection.hints.contains(index),
        (Key::Anchor(_, name), Some(selection)) => current && selection.anchors.contains(name),
        (Key::Layer(_) | Key::Background(_), Some(selection)) => {
            let other = picked.is_some_and(|picked| {
                matches!(picked, Key::Set(_) | Key::Versions(_) | Key::Anchors(_) | Key::Picture(_) | Key::Adjustment(..) | Key::Axis(_))
            });
            current && selection.is_empty() && !other
        }
        // The one whose mask is open.
        (Key::Picture(place), _) if here.mask => Place { mask: true, ..place.clone() } == here.place(),
        _ => picked == Some(&line.key),
    }
}

/// How many nodes the path of a row has.
pub(super) fn nodes(what: &What<'_>) -> usize {
    match what {
        What::Shape(Shape::Path(path)) => path.nodes.len(),
        _ => 0,
    }
}

/// What stands at the end of a row.
struct At<'a> {
    wrong: Option<&'a str>,
    /// The square of the selection, with what it drags.
    selected: Option<&'a [usize]>,
    colors: bool,
}

/// Places in a row are counted from the left, and `way` turns them where they are drawn or pressed.
struct Row<'r, 'a> {
    cx: &'r Cx<'r>,
    here: &'r Here<'a>,
    line: &'r Line<'a>,
    lines: &'r [Line<'a>],
    rect: Rect,
    way: Way,
    chosen: bool,
}

impl Row<'_, '_> {
    /// Draws the row; tells whether its arrow was clicked.
    fn show(&self, panel: &mut Layers, ui: &mut Ui, wrong: Option<&str>, selected: &[usize]) -> bool {
        let (line, rect, way) = (self.line, self.rect, self.way);
        let look = Look::of(ui);
        let id = ui.scope_id().with(&line.key);
        let body = ui.interact(way.rect(rect.with_min_x(rect.left() + COLUMN * 2.0)), id, Sense::click_and_drag());
        body.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, self.chosen, line.text.shown()));
        if self.chosen {
            ui.painter().rect_filled(rect, 0.0, look.chosen);
        } else {
            if line.apart {
                ui.painter().rect_filled(rect, 0.0, look.apart_ground());
            }
            if body.hovered() {
                ui.painter().rect_filled(rect, 0.0, look.hover.gamma_multiply(0.6));
            }
        }
        let column = Rect::from_min_size(rect.min, vec2(COLUMN, size::row(ROW)));
        let (eyes, locks) = (way.rect(column), way.rect(column.translate(vec2(COLUMN, 0.0))));
        self.column(panel, ui, eyes, false, false);
        let has = self.holds(selected);
        let colored = !swatch::of(self.cx, self.here, line, look.ink).is_empty();
        let marked = matches!(line.what, What::Master(_, Some(_))) && (wrong.is_some() || has || colored);
        let signs = self.column(panel, ui, locks, true, marked);

        let quiet = matches!(line.what, What::Master(_, None)) || self.hidden();
        let ink = if quiet {
            look.pale
        } else if line.apart && !self.of_picture() {
            look.apart
        } else {
            look.text
        };
        let mut left = rect.left() + COLUMN * 2.0 + gap::xs() + INDENT * f32::from(line.depth);
        let mut toggled = false;
        if let Some(open) = line.open {
            let arrow = way.rect(Rect::from_min_size(pos2(left, rect.top()), vec2(ARROW, size::row(ROW))));
            let press = ui.interact(arrow, id.with("arrow"), Sense::click());
            press.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t(if open { "Close" } else { "Open" })));
            icons::paint(ui.painter(), arrow.center(), if open { "chevron-down" } else { "chevron-right" }, 12.0, look.quiet);
            toggled = press.clicked() && fresh(ui);
        }
        left += ARROW;
        left = self.pictures(ui, left, ink);
        if let What::Picture(image) = line.what {
            left = self.mask(panel, ui, id, left, image);
        }
        // A master's signs stand in the column of the lock, so that its name keeps the room. Two fit there: the colors of
        // a master that has the other two as well stay at the right.
        let colors_move = signs && !(wrong.is_some() && has);
        if signs {
            self.signs(panel, ui, id, locks, wrong, has.then_some(selected), colors_move);
        }
        let at_right = At { wrong: wrong.filter(|_| !signs), selected: has.then_some(selected).filter(|_| !signs), colors: !colors_move };
        let right = self.right(panel, ui, id, left, &at_right);
        let room = Rect::from_min_max(pos2(left, rect.top()), pos2(right.max(left), rect.bottom()));
        self.name(panel, ui, room, ink);
        self.pointer(panel, ui, &body, (left, right));
        // A row without a drawing of its own opens with a click on it.
        toggled | (matches!(line.what, What::Versions | What::Anchors | What::Set(_)) && body.clicked() && fresh(ui))
    }

    fn hidden(&self) -> bool {
        match &self.line.what {
            What::Shape(shape) => self.cx.desk.hidden.contains(&shape.id()),
            What::Adjustment(one, _) => one.hidden,
            _ => false,
        }
    }

    fn of_picture(&self) -> bool {
        matches!(self.line.what, What::Picture(_) | What::Adjustment(..))
    }

    /// Where a small picture stands that begins at `left`, on the screen, and where the next thing begins.
    fn picture(&self, left: f32) -> (Rect, f32) {
        let square = picture::place(self.rect.with_min_x(left));
        (self.way.rect(square), square.right() + gap::s())
    }

    /// The mask of the picture, white on black; gives where the name begins. A click opens it, with ⇧ it is hidden.
    fn mask(&self, panel: &mut Layers, ui: &mut Ui, id: egui::Id, left: f32, image: &Image) -> f32 {
        let (Some(mask), Some(place)) = (&image.mask, self.line.place()) else { return left };
        let Some(layer) = self.here.layer(&place.layer) else { return left };
        let look = Look::of(ui);
        let (square, next) = self.picture(left);
        picture::paint_mask(ui, square, self.here.font, layer, image, look.edge);
        if mask.hidden {
            let (cross, line) = (square.shrink(3.0), Stroke::new(2.0, look.bad));
            ui.painter().line_segment([cross.left_top(), cross.right_bottom()], line);
            ui.painter().line_segment([cross.right_top(), cross.left_bottom()], line);
        }
        let open = Place { mask: true, ..place.clone() } == self.here.place();
        if open {
            ui.painter().rect_stroke(square, 0.0, Stroke::new(2.0, look.hold), StrokeKind::Outside);
        }
        // A press that moves a little is a drag for egui, and a long one without a frame in between is nothing. Both count
        // here, and don't take hold of the row.
        let press = ui.interact(square, id.with("mask"), Sense::click_and_drag());
        let down = id.with("mask is pressed");
        let was_down = ui.data(|data| data.get_temp(down)).unwrap_or(false);
        if fresh(ui) {
            ui.data_mut(|data| data.insert_temp(down, press.is_pointer_button_down_on()));
        }
        let let_go = was_down && ui.input(|input| input.pointer.primary_released()) && press.contains_pointer();
        press.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, t("Mask")));
        if (press.clicked() || let_go) && fresh(ui) {
            if ui.input(|input| input.modifiers.shift) {
                self.cx.run("image.setMask", act::at(self.here, &place, json!({"hidden": !mask.hidden})));
            } else {
                panel.own = true;
                panel.picked = None;
                adjustments::open_mask(self.cx, act::picture_at(self.here, &place));
            }
        }
        press.on_hover_text(t(if mask.hidden { "Mask (⇧ click: show)" } else { "Mask (⇧ click: hide)" }));
        next
    }

    /// The eye or the lock of the row.
    /// `true` when the cell of the lock is left to the signs of a master, which `marked` says it has.
    fn column(&self, panel: &mut Layers, ui: &mut Ui, cell: Rect, lock: bool, marked: bool) -> bool {
        let line = self.line;
        let look = Look::of(ui);
        let is = act::column(self.cx, self.here, line, lock);
        let Some(is) = is else {
            // The drawing whose anchors give way: that of the built-in background, or the master under a background layer.
            let under = if self.here.background {
                Some(self.here.open)
            } else {
                self.here.layer(self.here.open).filter(|layer| layer.is_background_layer()).map(|_| self.here.master)
            };
            if !lock && matches!(line.what, What::Anchors) && under.is_some_and(|id| line.place() == Some(Place::front(id))) {
                icons::paint(ui.painter(), cell.center(), "eye", size::ICON, look.pale);
                let over = ui.interact(cell, ui.scope_id().with((&line.key, lock)), Sense::hover());
                over.on_hover_text(t("Anchors aren't drawn while a background is edited"));
            }
            if !lock && act::is_seen(self.cx, self.here, line) {
                icons::paint(ui.painter(), cell.center(), "eye", size::ICON, look.icon);
            }
            return false;
        };
        let press = ui.interact(cell, ui.scope_id().with((&line.key, lock)), Sense::click_and_drag());
        let tip = t(match (lock, is) {
            (true, true) => "Unlock",
            (true, false) => "Lock",
            (false, true) => "Hide",
            (false, false) => "Show",
        });
        press.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, is, tip));
        if press.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_pressed()) && fresh(ui) {
            if ui.input(|input| input.modifiers.alt) {
                act::set_others(self.cx, self.here, self.lines, line, lock);
            } else {
                panel.sweep = Some(Sweep { lock, on: !is, keys: vec![line.key.clone()] });
            }
        }
        let mut shown = is;
        if let Some(sweep) = panel.sweep.as_mut().filter(|sweep| sweep.lock == lock) {
            let over = ui.input(|input| input.pointer.latest_pos()).is_some_and(|at| cell.y_range().contains(at.y));
            if over && is != sweep.on && !sweep.keys.contains(&line.key) {
                sweep.keys.push(line.key.clone());
            }
            if sweep.keys.contains(&line.key) {
                shown = sweep.on;
            }
        }
        // A locked master shows its lock there, and its signs stand at the right.
        let signs = marked && !shown;
        // What is off shows only under the pointer.
        let hovered = press.hovered();
        let paint = |icon: &str, color: Color32| icons::paint(ui.painter(), cell.center(), icon, size::ICON, color);
        match (lock, shown) {
            (true, true) => paint("lock", look.icon),
            (true, false) if hovered && !signs => paint("lock-open", look.pale),
            (false, true) => paint("eye", look.icon),
            (false, false) if hovered => paint("eye", look.pale),
            _ => {}
        }
        press.on_hover_text(tip);
        signs
    }

    /// The small picture and the sign before the name; gives where the name begins.
    fn pictures(&self, ui: &Ui, left: f32, ink: Color32) -> f32 {
        let (cx, here, line) = (self.cx, self.here, self.line);
        let look = Look::of(ui);
        let sign = |left: f32, icon: &str, color: Color32| {
            icons::paint(ui.painter(), self.way.pos(pos2(left + size::ICON / 2.0, self.rect.center().y)), icon, size::ICON, color);
            left + size::ICON + gap::xs() + 1.0
        };
        let glyph = |left: f32, layer: &Layer| {
            let (square, next) = self.picture(left);
            if !picture::paint_color(ui, cx, square, here.font.units_per_em, here.glyph, layer) {
                let color = if line.apart { look.quiet } else { look.ink };
                picture::paint_glyph(ui, cx, square, layer.width, &here.glyph.name, &layer.id, color);
            }
            next
        };
        let master = |left: f32, layer: &Layer| glyph(sign(left, "panel-layers", look.quiet), layer);
        match &line.what {
            // Several masters are in it: no picture of one.
            What::Set(_) => sign(left, "shapes", look.quiet),
            What::Master(_, None) => sign(left, "panel-layers", look.pale),
            What::Master(_, Some(layer)) => master(left, layer),
            What::Drawing(layer, sort) => match sort {
                Sort::Alternate => master(left, layer),
                Sort::Between => glyph(sign(left, "arrows-across", look.quiet), layer),
                Sort::Color => glyph(sign(left, "color-layer", look.quiet), layer),
                Sort::Axis => glyph(sign(left, "axis", look.quiet), layer),
                Sort::Background => glyph(sign(left, "background", look.apart), layer),
                Sort::Version => glyph(sign(left, "version", look.apart), layer),
            },
            What::Background(layer) => {
                let (square, next) = self.picture(sign(left, "background", look.apart));
                if let Some(outline) = cx.doc().and_then(|doc| cx.letters.background(doc, &here.glyph.name, &layer.id)) {
                    picture::paint(ui, square, here.font.units_per_em, layer.width, &outline, look.quiet);
                }
                next
            }
            What::Versions => sign(left, "version", look.apart),
            What::Anchors | What::Anchor => sign(left, "anchor", look.bad),
            What::Shape(shape) => {
                let (icon, color) = shape_icon(shape, &look);
                self.shape(ui, sign(left, icon, color), shape)
            }
            What::Attached(hint) => sign(left, attached_icon(hint), look.component),
            What::Picture(image) => {
                let (square, next) = self.picture(left);
                if let Some((layer, place)) = line.place().and_then(|place| Some((here.layer(&place.layer)?, place))) {
                    picture::paint_scan(ui, cx, square, &here.glyph.name, (layer, place.side()), image);
                }
                next
            }
            What::Adjustment(one, _) => sign(left, adjustments::sign(&one.kind).1, look.icon),
            What::Axis => sign(left, "axis", ink),
        }
    }

    /// A shape in ink over the rest of its drawing, which is pale.
    fn shape(&self, ui: &Ui, left: f32, shape: &Shape) -> f32 {
        let (cx, here, line) = (self.cx, self.here, self.line);
        let look = Look::of(ui);
        let (square, next) = self.picture(left);
        let Some((place, layer)) = line.place().and_then(|place| here.layer(&place.layer).map(|layer| (place, layer))) else { return next };
        let outline = match shape {
            Shape::Path(path) => path.to_bez().ok().map(Arc::new),
            Shape::Component(part) => {
                let base = cx.doc().and_then(|doc| cx.letters.outline(doc, &part.glyph, &layer.master));
                base.map(|base| Arc::new(part.affine() * (*base).clone()))
            }
            Shape::Image(_) | Shape::Raw(_) => None,
        };
        let em = here.font.units_per_em;
        match outline {
            Some(outline) => {
                if place.background {
                    if let Some(rest) = cx.doc().and_then(|doc| cx.letters.background(doc, &here.glyph.name, &layer.id)) {
                        picture::paint(ui, square, em, layer.width, &rest, look.edge);
                    }
                } else {
                    picture::paint_glyph(ui, cx, square, layer.width, &here.glyph.name, &layer.id, look.edge);
                }
                let ink = if line.apart || self.hidden() { look.quiet } else { look.ink };
                picture::paint(ui, square, em, layer.width, &outline, ink);
            }
            None => icons::paint(
                ui.painter(),
                square.center(),
                if matches!(shape, Shape::Image(_)) { "picture" } else { "shapes" },
                size::ICON,
                look.quiet,
            ),
        }
        next
    }

    /// Whether the row has the square that stands for what is selected.
    fn holds(&self, selected: &[usize]) -> bool {
        let current = self.line.place().is_some_and(|place| place == self.here.place());
        match &self.line.key {
            Key::Shape(..) => self.chosen,
            Key::Layer(_) | Key::Background(_) => current && !selected.is_empty(),
            _ => false,
        }
    }

    /// The square of the selection where it stands on the screen, which drags `selected` to another layer.
    fn square(&self, panel: &mut Layers, ui: &mut Ui, id: egui::Id, square: Rect, reach: f32, selected: &[usize]) {
        ui.painter().rect_filled(square, 1.0, Look::of(ui).hold);
        let grip = ui.interact(square.expand(reach), id.with("square"), Sense::click_and_drag());
        if grip.drag_started() && fresh(ui) {
            panel.held = Some(Held::Shapes(self.here.place(), selected.to_vec()));
        }
        grip.on_hover_cursor(CursorIcon::Grab).on_hover_text(t("Selection: drag it to another layer"));
    }

    /// The square of the selection, the warning and the number or range; gives where the room for the name ends.
    fn right(&self, panel: &mut Layers, ui: &mut Ui, id: egui::Id, start: f32, at: &At<'_>) -> f32 {
        let (line, rect, way) = (self.line, self.rect, self.way);
        let look = Look::of(ui);
        let mut right = rect.right() - gap::s();
        let has = at.selected.is_some();
        if let Some(selected) = at.selected {
            let square = Rect::from_center_size(pos2(right - SQUARE / 2.0, rect.center().y), vec2(SQUARE, SQUARE));
            self.square(panel, ui, id, way.rect(square), 5.0, selected);
            right = square.left() - gap::s();
        }
        let wrong = at.wrong;
        if let Some(wrong) = wrong {
            let sign = way.pos(pos2(right - size::ICON / 2.0, rect.center().y));
            icons::paint(ui.painter(), sign, "warning", size::ICON, look.warn);
            ui.interact(Rect::from_center_size(sign, vec2(size::ICON, size::row(ROW))), id.with("wrong"), Sense::hover()).on_hover_text(told(wrong));
            right -= size::ICON + gap::xs();
        }
        let colors = if at.colors { swatch::of(self.cx, self.here, line, look.ink) } else { Vec::new() };
        if !colors.is_empty() {
            // Beside the square of the selection the colors stand close, so that the name stays whole.
            if has {
                right += gap::xs();
            }
            let wide = swatch::SIDE + swatch::STEP * (colors.len() - 1) as f32;
            let room = Rect::from_min_size(pos2(right - wide, rect.center().y - swatch::SIDE / 2.0), vec2(wide, swatch::SIDE));
            self.colors(panel, ui, id, way.rect(room), way.rect(room).expand(3.0), &colors);
            right = room.left() - gap::xs();
        }
        if let What::Picture(image) = line.what
            && let Some(path) = &image.path
        {
            let lost = line.place().and_then(|place| picture::scan_of(ui, self.cx, self.here.layer(&place.layer)?, image));
            let lost = matches!(lost, Some(Have::Nothing));
            if lost || !is_inside(path) {
                let (icon, color) = if lost { ("link-broken", look.bad) } else { ("link", look.icon) };
                let sign = way.pos(pos2(right - size::ICON / 2.0, rect.center().y));
                icons::paint(ui.painter(), sign, icon, size::ICON, color);
                let over = ui.interact(Rect::from_center_size(sign, vec2(size::ICON, size::row(ROW))), id.with("link"), Sense::hover());
                let tip = if lost { fill!("Missing: {path}", path) } else { own(path) };
                over.on_hover_text(tip.shown());
                right -= size::ICON + gap::s();
            }
        }
        let mut note = Label::from(&line.note);
        // A version's date gives way to its name: first the year goes, then the date, which stays on the pointer.
        if let What::Drawing(layer, Sort::Version) = line.what
            && !note.is_empty()
        {
            let width = |text: &str, font: FontId| ui.painter().layout_no_wrap(text.to_owned(), font, look.quiet).size().x;
            let room = right - start - width(line.text.shown(), egui::TextStyle::Body.resolve(ui.style())) - gap::s() - 1.0;
            let fits = |text: &str| width(text, FontId::proportional(size::SMALL)) <= room;
            if !fits(note.shown()) {
                note = day(layer, false).filter(|short| fits(short.shown())).unwrap_or_else(|| own(""));
                ui.interact(rect, id.with("date"), Sense::hover()).on_hover_text(line.note.shown());
            }
        }
        if !note.is_empty() {
            let font = FontId::proportional(size::SMALL);
            // The name keeps half of the row.
            let least = rect.left() + rect.width() * 0.55;
            let color = if line.apart && !self.of_picture() { look.apart } else { look.quiet };
            let width = ui.painter().layout_no_wrap(note.shown().to_owned(), font.clone(), color).size().x.min(right - least);
            let pill = if matches!(line.what, What::Set(_)) { gap::xs() } else { 0.0 };
            let room = Rect::from_min_max(pos2(right - width - 1.0 - pill, rect.top()), pos2(right - pill, rect.bottom()));
            if pill > 0.0 {
                let ground = Rect::from_center_size(room.center(), vec2(room.width() + 2.0 * pill, size::SMALL + gap::s()));
                ui.painter().rect_filled(way.rect(ground), ground.height() / 2.0, look.band);
            }
            words_in(ui, way.rect(room), &note, font, color, Align2::RIGHT_CENTER);
            right = room.left() - gap::s();
        }
        right
    }

    /// The squares of the colors in `room`, over each other when there are several; a press in `takes` shows Color.
    fn colors(&self, panel: &mut Layers, ui: &mut Ui, id: egui::Id, room: Rect, takes: Rect, colors: &[swatch::Swatch]) {
        let side = room.height();
        let step = if colors.len() > 1 { (room.width() - side) / (colors.len() - 1) as f32 } else { 0.0 };
        let (way, mut at) = (Way::of(room), room.min);
        for color in colors {
            swatch::paint(ui, way.rect(Rect::from_min_size(at, vec2(side, side))), color);
            at.x += step;
        }
        let press = ui.interact(takes, id.with("color"), Sense::click());
        press.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, fill!("Color of {name}", name = self.line.text).shown()));
        if press.on_hover_text(t("Color")).clicked() && fresh(ui) {
            panel.own = true;
            panel.picked = Some(self.line.key.clone());
            act::show_color(panel, self.cx, self.here, self.line);
        }
    }

    /// The warning, the square of the selection and the colors in `cell`: one in the middle, two one above the other.
    #[allow(clippy::too_many_arguments)]
    fn signs(&self, panel: &mut Layers, ui: &mut Ui, id: egui::Id, cell: Rect, wrong: Option<&str>, selected: Option<&[usize]>, colored: bool) {
        let look = Look::of(ui);
        let colors = if colored { swatch::of(self.cx, self.here, self.line, look.ink) } else { Vec::new() };
        let count = usize::from(wrong.is_some()) + usize::from(selected.is_some()) + usize::from(!colors.is_empty());
        let both = count > 1;
        let (above, below) = if both { (cell.center().y - 5.0, cell.center().y + 8.0) } else { (cell.center().y, cell.center().y) };
        let middle = |y: f32| pos2(cell.center().x, y);
        if let Some(wrong) = wrong {
            let side = if both { WARNING } else { size::ICON };
            icons::paint(ui.painter(), middle(above), "warning", side, look.warn);
            // It takes clicks and drags, so that the hint under the pointer is its own and not that of the lock.
            let over = ui.interact(Rect::from_center_size(middle(above), vec2(side, side)), id.with("wrong"), Sense::click_and_drag());
            over.on_hover_text(told(wrong));
        }
        if let Some(selected) = selected {
            let at = if wrong.is_some() { below } else { above };
            let square = Rect::from_center_size(middle(at), vec2(SQUARE, SQUARE));
            self.square(panel, ui, id, square, 2.0, selected);
        }
        if !colors.is_empty() {
            let wide = (LITTLE + 5.0 * (colors.len() - 1) as f32).min(cell.width());
            let room = Rect::from_center_size(middle(below), vec2(wide, LITTLE));
            self.colors(panel, ui, id, room, room, &colors);
        }
    }

    fn name(&self, panel: &mut Layers, ui: &mut Ui, room: Rect, ink: Color32) {
        let place = self.way.rect(room);
        let renamed = |editor: &Editor| matches!(editor, Editor::Name { key, .. } if *key == self.line.key);
        if !panel.editor.as_ref().is_some_and(renamed) {
            let font = font_as(ui, self.line.face, size::WORDS);
            if self.line.face == Face::Plain {
                // Names of drawings often differ only at their ends.
                name_in(ui, place, self.line.text.shown(), font.clone(), ink, Align2::LEFT_CENTER);
            } else {
                words_as(ui, place, &self.line.text, self.line.face, ink);
            }
            // A name that is cut shows whole under the pointer.
            if ui.painter().layout_no_wrap(self.line.text.shown().to_owned(), font, ink).size().x > room.width() {
                ui.interact(place, ui.scope_id().with((&self.line.key, "name")), Sense::hover()).on_hover_text(self.line.text.shown());
            }
            return;
        }
        if let Some(Editor::Name { name, .. }) = &mut panel.editor
            && let Some(keep) = rename_field(ui, place, name)
            && let Some(editor) = panel.editor.take()
            && keep
        {
            editor.apply(self.cx, self.here);
        }
    }

    /// The last argument is where the name begins and ends: before it stands the picture, after it what is changed by itself.
    fn pointer(&self, panel: &mut Layers, ui: &mut Ui, body: &Response, (start, end): (f32, f32)) {
        let (cx, here, line) = (self.cx, self.here, self.line);
        if body.clicked() && fresh(ui) {
            let modifiers = ui.input(|input| input.modifiers);
            panel.own = true;
            act::click(panel, cx, here, line, modifiers);
            panel.picked = Some(line.key.clone());
        }
        if body.double_clicked() && fresh(ui) {
            let at = body.interact_pointer_pos().map_or(start, |at| self.way.x(at.x));
            if matches!(line.what, What::Shape(_)) && at < start {
                act::isolate(cx, here, line);
            } else if let Some(editor) = Editor::range_of(here, line).filter(|_| at > end).or_else(|| Editor::of(here, line)) {
                panel.editor = Some(editor);
            }
        }
        if body.drag_started_by(egui::PointerButton::Primary) && fresh(ui) {
            panel.held = match (&line.key, &line.what) {
                (Key::Shape(place, index), _) => {
                    let several = if self.chosen { act::selected_shapes(cx, here) } else { Vec::new() };
                    Some(Held::Shapes(place.clone(), if several.contains(index) { several } else { vec![*index] }))
                }
                (Key::Background(_), _) | (_, What::Drawing(_, Sort::Background)) => line.place().map(Held::Background),
                (Key::Adjustment(place, id), What::Adjustment(_, at)) => Some(Held::Adjustment(place.clone(), *id, *at)),
                (Key::Layer(id), What::Drawing(layer, Sort::Version)) => Some(Held::Version(id.clone(), layer.master.clone())),
                _ => None,
            };
        }
        menus::row(panel, ui, cx, here, line, body);
    }
}

/// The sign of what a shape is.
fn shape_icon(shape: &Shape, look: &Look) -> (&'static str, Color32) {
    let (mask, own) = match shape {
        Shape::Path(path) => (path.info.attrs.mask.is_some(), ("layer-path", look.quiet)),
        Shape::Component(part) => (part.info.attrs.mask.is_some(), ("part", look.component)),
        Shape::Image(_) => (false, ("picture", look.quiet)),
        Shape::Raw(_) => (false, ("shapes", look.quiet)),
    };
    if mask { ("mask", look.icon) } else { own }
}

pub(crate) fn attached_icon(hint: &Hint) -> &'static str {
    if is_cap(hint) {
        "cap-round"
    } else if is_brush(hint) {
        "stroke-width"
    } else if is_segment(hint) {
        "segment-curve"
    } else {
        "corner"
    }
}

/// The place among the backgrounds of its own master that the row `line` offers to the background `from`.
fn orders(ui: &Ui, here: &Here<'_>, from: &Place, line: &Line<'_>, rect: Rect) -> Option<Landing> {
    let at = ui.input(|input| input.pointer.latest_pos())?;
    if !rect.contains(at) || !ui.clip_rect().contains(at) || !matches!(line.what, What::Background(_) | What::Drawing(_, Sort::Background)) {
        return None;
    }
    let master = here.layer(&from.layer)?.master.clone();
    let list = act::backgrounds_of(here, &master);
    let place = |place: &Place| list.iter().position(|other| other == place);
    let (was, onto) = (place(from)?, place(&line.place()?)?);
    let below = at.y >= rect.center().y;
    let gap = onto + usize::from(below);
    let now = if gap > was { gap - 1 } else { gap };
    Some(if now == was { Landing::Onto(from.clone()) } else { Landing::Order(master, now, if below { rect.bottom() } else { rect.top() }) })
}

/// The place among the adjustments of the picture `place` that the row `line` offers to the one that is the `from`th. The last one
/// applied is listed first.
fn steps(ui: &Ui, place: &Place, from: usize, line: &Line<'_>, rect: Rect) -> Option<Landing> {
    let at = ui.input(|input| input.pointer.latest_pos())?;
    let (Key::Adjustment(own, _), What::Adjustment(_, onto)) = (&line.key, &line.what) else { return None };
    if own != place || !rect.contains(at) || !ui.clip_rect().contains(at) {
        return None;
    }
    // The gap it goes into, counted from the first one applied, and that without itself.
    let above = at.y < rect.center().y;
    let gap = onto + usize::from(above);
    let to = if gap > from { gap - 1 } else { gap };
    (to != from).then(|| Landing::Step(to, if above { rect.top() } else { rect.bottom() }))
}

/// Where in the row `line` the pointer is, for what it holds.
fn lands(ui: &Ui, here: &Here<'_>, line: &Line<'_>, rect: Rect) -> Option<Landing> {
    let at = ui.input(|input| input.pointer.latest_pos())?;
    if !rect.contains(at) || !ui.clip_rect().contains(at) {
        return None;
    }
    let place = line.place()?;
    // The drawing must be there.
    here.layer(&place.layer)?;
    match line.key {
        Key::Shape(_, index) if at.y < rect.center().y => Some(Landing::Between(place, index.saturating_add(1), rect.top())),
        Key::Shape(_, index) => Some(Landing::Between(place, index, rect.bottom())),
        Key::Layer(_) | Key::Background(_) => Some(Landing::Onto(place)),
        _ => None,
    }
}

/// Shows where what is held would land, and puts it there when the pointer lets go.
fn drag(panel: &mut Layers, ui: &Ui, cx: &Cx<'_>, here: &Here<'_>, landing: Option<Landing>, across: egui::Rangef) {
    let Some(held) = &panel.held else { return };
    let (released, down, copies) = ui.input(|input| (input.pointer.primary_released(), input.pointer.primary_down(), input.modifiers.alt));
    if row_drag_given_up(ui) {
        panel.held = None;
        return;
    }
    if !released {
        if !down {
            panel.held = None;
            return;
        }
        ui.ctx().set_cursor_icon(if copies { CursorIcon::Copy } else { CursorIcon::Grabbing });
        let look = Look::of(ui);
        let line = Stroke::new(2.0, look.hold);
        let onto = |ui: &Ui| {
            if let Some(at) = ui.input(|input| input.pointer.latest_pos()) {
                // The row under the pointer: all rows are equally high and begin at the top of the list.
                let top = ui.min_rect().top();
                let row = top + ((at.y - top) / size::row(ROW)).floor() * size::row(ROW);
                ui.painter().rect_stroke(Rect::from_x_y_ranges(across, row..=row + size::row(ROW)), 0.0, line, StrokeKind::Inside);
            }
        };
        match (&landing, held) {
            (Some(Landing::Between(_, _, y)), Held::Shapes(..)) | (Some(Landing::Order(_, _, y)), Held::Background(_)) if !copies => {
                ui.painter().hline(across, *y, line);
            }
            (Some(Landing::Step(_, y)), Held::Adjustment(..)) => {
                ui.painter().hline(across, *y, line);
            }
            (Some(Landing::Onto(place)), Held::Shapes(from, _)) if place != from || copies => onto(ui),
            (Some(Landing::Onto(place)), Held::Version(_, master)) if place.layer == *master && !place.background => onto(ui),
            (Some(Landing::Onto(place) | Landing::Between(place, ..)), Held::Background(from)) if act::carries(here, from, Some(place), copies) => {
                onto(ui);
            }
            _ => {}
        }
        return;
    }
    if !fresh(ui) {
        return;
    }
    let Some(held) = panel.held.take() else { return };
    panel.own = true;
    match (landing, held) {
        (Some(Landing::Between(to, at, _)), Held::Shapes(from, shapes)) => act::put(cx, here, from, shapes, to, Some(at), copies),
        (Some(Landing::Onto(to)), Held::Shapes(from, shapes)) if to != from || copies => act::put(cx, here, from, shapes, to, None, copies),
        (Some(Landing::Onto(place)), Held::Version(version, master)) if place.layer == master && !place.background => {
            act::use_as_master(cx, here, &version);
        }
        (Some(Landing::Onto(to) | Landing::Between(to, ..)), Held::Background(from)) => {
            if let Some(master) = act::put_background(cx, here, &from, Some(&to), copies) {
                if let Some(touched) = panel.touched.get_mut(&panel.glyph) {
                    touched.remove(&Key::Layer(master));
                }
                panel.picked = None;
            }
        }
        (Some(Landing::Order(master, at, _)), Held::Background(from)) if !copies => {
            act::order_background(cx, here, &from, &master, at);
            panel.picked = None;
        }
        (Some(Landing::Order(master, ..)), Held::Background(from)) => {
            act::put_background(cx, here, &from, Some(&Place::front(&master)), copies);
        }
        (Some(Landing::Step(to, _)), Held::Adjustment(place, id, _)) => {
            cx.run("image.moveAdjustment", act::at(here, &place, json!({"adjustment": id, "to": to})));
        }
        (Some(Landing::Below), Held::Background(from)) => {
            act::put_background(cx, here, &from, None, copies);
            panel.picked = None;
        }
        _ => {}
    }
}
