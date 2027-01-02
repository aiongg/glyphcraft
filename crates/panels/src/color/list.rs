//! The palettes as columns with their names above, the named colors as rows, or one palette as a grid. A click uses a
//! color, a double click changes it, and a drag takes it to the bar of a gradient.

use craft::ui::contract::{ShowContainer as _, Trigger};
use craft::ui::menu::Menu;
use egui::{Align2, FontId, Pos2, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_kit::controls::{Typed, field_in_place, fresh, icon_button, words_in};
use glyphcraft_kit::menu::{context_menu, menu_check, menu_line, menu_row};
use glyphcraft_kit::scrub::row_drag_given_up;
use glyphcraft_kit::{Cx, Label, Look, Value, Way, fill, gap, icons, json, own, size, t, way};
use glyphcraft_widgets::color_pick::{Name, Picker, Rgba, hex, paint_swatch};

use super::Palettes;
use super::front::Selected;

/// The row of the palettes' names, and a row of the list.
const HEAD: f32 = 34.0;
const ROW: f32 = 28.0;
/// The side of a swatch in the list, and in the grid the least of it and the space between two.
const SWATCH: f32 = 22.0;
const SMALL: f32 = 18.0;
const BETWEEN: f32 = 3.0;
/// The narrowest and widest column of a palette, and the room the names of the colors keep.
const COLUMN: f32 = 34.0;
const WIDEST: f32 = 110.0;
const NAMES: f32 = 62.0;
/// The arrow after the name of the palette that shows alone.
const ARROW: f32 = 12.0;
/// The most colors shown.
const MOST: usize = 500;
const BACKGROUNDS: [(&str, &str); 3] = [("any", "For Any Background"), ("light", "For Light Backgrounds"), ("dark", "For Dark Backgrounds")];

#[derive(Default)]
pub(super) struct List {
    pub grid: bool,
    /// The row that was clicked last.
    pub chosen: Option<usize>,
    /// The palette and row whose picker is open.
    picking: Option<(usize, usize)>,
    picker: Picker,
    /// The palette whose name is being typed.
    renaming: Option<(usize, String)>,
    /// How far the columns are moved towards where a row begins, where they don't all fit.
    across: f32,
    /// The palette that showed when the panel was drawn last, to bring a newly chosen one into view.
    showed: Option<usize>,
    /// The row that is dragged.
    dragged: Option<usize>,
    /// Where each row lies, where a dragged one can be let go.
    spots: Vec<(Rect, usize)>,
    /// A row just added, to bring into view once the font has it.
    reveal: Option<usize>,
}

/// What a person did that reaches beyond the list.
#[derive(Default)]
pub(super) struct Done {
    /// A color that was clicked.
    pub used: Option<usize>,
    /// A double click opened a color.
    pub opened: bool,
    /// A color that was let go, and where.
    pub dropped: Option<(Pos2, usize)>,
}

/// Where the columns lie.
struct Columns {
    /// Left edge and width of each, from the left of the list, not moved, as in a window that reads from the left.
    places: Vec<(f32, f32)>,
    /// The room they are seen in.
    seen: f32,
}

impl List {
    /// A color was added as `row`: it is chosen, seen, and its picker open in palette `at`.
    pub(super) fn add(&mut self, at: usize, row: usize) {
        (self.chosen, self.picking, self.reveal) = (Some(row), Some((at, row)), Some(row));
    }

    /// Draws the names of the palettes and the colors in `room` points of height. `used` is the color in front.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        palettes: &Palettes<'_>,
        (selected, used): (Option<&Selected>, Option<usize>),
        room: f32,
    ) -> Done {
        let mut done = Done::default();
        let top = ui.cursor().top();
        let marked = if selected.is_some() { used } else { self.chosen };
        self.spots.clear();
        if palettes.all.is_empty() {
            self.head_of_one(ui, cx, palettes);
        } else if self.grid {
            self.head_of_one(ui, cx, palettes);
            self.cells(ui, cx, palettes, marked, (top + room - ui.cursor().top()).max(0.0), &mut done);
        } else {
            let columns = self.columns(ui, palettes);
            self.heads(ui, cx, palettes, &columns);
            self.rows(ui, cx, palettes, marked, &columns, (top + room - ui.cursor().top()).max(0.0), &mut done);
        }
        // The foot stays at the bottom.
        ui.add_space((top + room - ui.cursor().top()).max(0.0));
        self.showed = Some(palettes.at);
        self.drag(ui, cx, palettes, &mut done);
        done
    }

    fn columns(&mut self, ui: &Ui, palettes: &Palettes<'_>) -> Columns {
        let font = FontId::proportional(size::WORDS);
        let mut left = gap::s();
        let places: Vec<(f32, f32)> = palettes
            .all
            .iter()
            .map(|palette| {
                let words = ui.fonts_mut(|fonts| fonts.layout_no_wrap(palette.name.shown().to_owned(), font.clone(), egui::Color32::WHITE)).size().x;
                let width = (words + 2.0 * gap::s()).clamp(COLUMN, WIDEST);
                let place = (left, width);
                left += width + 2.0;
                place
            })
            .collect();
        // The button at the end of the head keeps its room.
        let seen = left.min(ui.available_width() - NAMES.max(size::control() + gap::s())).max(COLUMN);
        if self.showed != Some(palettes.at)
            && let Some((at, width)) = places.get(palettes.at)
        {
            self.across = self.across.clamp(at + width - seen, (at - gap::s()).max(at + width - seen));
        }
        self.across = self.across.clamp(0.0, (left - seen).max(0.0));
        Columns { places, seen }
    }

    /// Moves the columns with the wheel while the pointer is over them.
    fn wheel(&mut self, ui: &Ui, area: Rect, columns: &Columns) {
        let whole = columns.places.last().map_or(0.0, |(at, width)| at + width + 2.0);
        if whole > columns.seen && ui.rect_contains_pointer(area) {
            let by = ui.input(|input| input.smooth_scroll_delta().x);
            let by = if way::from_right() { -by } else { by };
            self.across = (self.across - by).clamp(0.0, whole - columns.seen);
        }
    }

    fn heads(&mut self, ui: &mut Ui, cx: &Cx<'_>, palettes: &Palettes<'_>, columns: &Columns) {
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(HEAD)), Sense::hover());
        self.wheel(ui, area, columns);
        let (look, way) = (Look::of(ui), Way::of(area));
        let view = way.rect(Rect::from_min_size(area.min, vec2(columns.seen, size::row(HEAD))));
        let outer = ui.clip_rect();
        for (at, (palette, (left, width))) in palettes.all.iter().zip(&columns.places).enumerate() {
            let counted =
                Rect::from_min_size(pos2(area.left() + left - self.across, area.center().y - size::control() / 2.0), vec2(*width, size::control()));
            let rect = way.rect(counted);
            if !rect.intersects(view) {
                continue;
            }
            if let Some((renamed, words)) = &mut self.renaming
                && *renamed == at
            {
                let place = way.rect(Rect::from_min_size(counted.min, vec2(width.max(90.0), rect.height())));
                match field_in_place(ui, place, "Name of the Palette", words) {
                    Some(Typed::Left) => self.renaming = None,
                    Some(_) => {
                        cx.run("colorPalette.setPalette", palettes.to(json!({"palette": at, "name": words.trim()})));
                        self.renaming = None;
                    }
                    None => {}
                }
                continue;
            }
            ui.set_clip_rect(view.intersect(outer));
            let response = ui.interact(rect.intersect(view), ui.scope_id().with(("palette", at)), Sense::click());
            let on = at == palettes.at;
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, palette.name.shown()));
            if on {
                ui.painter().rect_filled(rect, size::RADIUS, look.chosen);
            } else if response.hovered() {
                ui.painter().rect_filled(rect, size::RADIUS, look.hover);
            }
            let color = if on { look.text } else { look.quiet };
            words_in(ui, rect.shrink2(vec2(gap::xs(), 0.0)), &palette.name, FontId::proportional(size::WORDS), color, Align2::CENTER_CENTER);
            ui.set_clip_rect(outer);
            self.head_acts(ui, cx, palettes, at, &response);
        }
        // Over the columns: the button keeps its place.
        let end = Rect::from_min_size(
            pos2(area.right() - size::control() - gap::xs(), area.center().y - size::control() / 2.0),
            vec2(size::control(), size::control()),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(way.rect(end)));
        if icon_button(&mut child, "plus", "Add Palette", true) {
            self.add_palette(cx, palettes);
        }
    }

    /// The head over the grid, and over no palette: the name of the one that shows, which opens the list of them.
    fn head_of_one(&mut self, ui: &mut Ui, cx: &Cx<'_>, palettes: &Palettes<'_>) {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), size::row(HEAD)), way::from_start(egui::Align::Center), |ui| {
            ui.add_space(gap::s());
            if let Some(shown) = palettes.all.get(palettes.at) {
                if let Some((at, words)) = &mut self.renaming {
                    let (rect, _) = ui.allocate_exact_size(vec2(120.0, size::control()), Sense::hover());
                    match field_in_place(ui, rect, "Name of the Palette", words) {
                        Some(Typed::Left) => self.renaming = None,
                        Some(_) => {
                            cx.run("colorPalette.setPalette", palettes.to(json!({"palette": at, "name": words.trim()})));
                            self.renaming = None;
                        }
                        None => {}
                    }
                } else {
                    let button = name_with_arrow(ui, &shown.name, ui.available_width() - size::control() - gap::m());
                    let _ = Menu::new(t("Palette").to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| {
                        for (at, palette) in palettes.all.iter().enumerate() {
                            if menu_check(ui, &palette.name, Some(at == palettes.at)) {
                                self.choose(cx, at);
                            }
                        }
                        menu_line(ui);
                        self.menu(ui, cx, palettes, palettes.at);
                    });
                }
            }
            ui.with_layout(way::from_end(egui::Align::Center), |ui| {
                ui.add_space(gap::xs());
                if icon_button(ui, "plus", "Add Palette", true) {
                    self.add_palette(cx, palettes);
                }
            });
        });
    }

    fn choose(&mut self, cx: &Cx<'_>, at: usize) {
        self.picking = None;
        cx.desk(move |_, stand| stand.color_palette = at);
    }

    fn add_palette(&mut self, cx: &Cx<'_>, palettes: &Palettes<'_>) {
        // With no palette yet there is none to copy.
        let params = if palettes.all.is_empty() { json!({}) } else { json!({"copyFrom": palettes.at}) };
        cx.run("colorPalette.addPalette", palettes.to(params));
        self.choose(cx, palettes.all.len());
    }

    /// A click chooses a palette, a double click renames it, the other button shows all it can do.
    fn head_acts(&mut self, ui: &mut Ui, cx: &Cx<'_>, palettes: &Palettes<'_>, at: usize, response: &Response) {
        if response.double_clicked() && fresh(ui) {
            self.renaming = palettes.all.get(at).map(|palette| (at, palette.name.english().to_owned()));
        } else if response.clicked() && fresh(ui) {
            self.choose(cx, at);
        }
        context_menu(ui, response, "Palette", |ui| self.menu(ui, cx, palettes, at));
    }

    pub(super) fn menu(&mut self, ui: &mut Ui, cx: &Cx<'_>, palettes: &Palettes<'_>, at: usize) {
        let count = palettes.all.len();
        let Some(palette) = palettes.all.get(at) else { return };
        let moved =
            |from: usize, to: usize| json!({"command": "colorPalette.movePalette", "params": palettes.to(json!({"palette": from, "to": to}))});
        // The palette that shows stays the one that shows.
        let follow = |from: usize, to: usize| {
            let shown = palettes.at;
            let now = if shown == from {
                to
            } else if shown == to {
                from
            } else {
                shown
            };
            cx.desk(move |_, stand| stand.color_palette = now);
        };
        if menu_row(ui, "Rename", true) {
            self.renaming = Some((at, palette.name.english().to_owned()));
        }
        if menu_row(ui, "Duplicate", true) {
            let add = json!({"command": "colorPalette.addPalette", "params": palettes.to(json!({"copyFrom": at}))});
            // The command copies the colors; the copy gets its name and background here.
            let mut like = palettes.to(json!({"palette": count, "name": format!("{} copy", palette.name.english())}));
            if let (Some(value), Some(map)) = (background(palette), like.as_object_mut()) {
                map.insert("background".to_owned(), Value::from(value));
            }
            let mut steps = vec![add, json!({"command": "colorPalette.setPalette", "params": like})];
            if at + 1 < count {
                steps.push(moved(count, at + 1));
            }
            cx.run("command.batch", json!({"label": "Duplicate Palette", "steps": steps}));
            self.choose(cx, at + 1);
        }
        // The columns stand from the right in a window that reads from there.
        let [back, on] = if way::from_right() { ["Move Right", "Move Left"] } else { ["Move Left", "Move Right"] };
        for (label, to) in [(back, at.checked_sub(1)), (on, Some(at + 1).filter(|to| *to < count))] {
            if menu_row(ui, label, to.is_some())
                && let Some(to) = to
            {
                cx.run("colorPalette.movePalette", palettes.to(json!({"palette": at, "to": to})));
                follow(at, to);
                self.picking = None;
            }
        }
        if menu_row(ui, "Delete", count > 1) {
            cx.run("colorPalette.removePalette", palettes.to(json!({"palette": at})));
            let shown = palettes.at;
            self.choose(cx, if shown > at { shown - 1 } else { shown.min(count.saturating_sub(2)) });
        }
        menu_line(ui);
        let now = background(palette);
        for (value, label) in BACKGROUNDS {
            if menu_check(ui, label, Some(Some(value) == now)) {
                cx.run("colorPalette.setPalette", palettes.to(json!({"palette": at, "background": value})));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, palettes: &Palettes<'_>, marked: Option<usize>, columns: &Columns, height: f32, done: &mut Done) {
        let count = palettes.all.first().map_or(0, |palette| palette.colors.len()).min(MOST);
        let mut scroll = ScrollArea::vertical().id_salt("colors").max_height(height).auto_shrink([false, true]);
        if let Some(row) = self.reveal.filter(|row| *row < count) {
            scroll = scroll.vertical_scroll_offset((size::row(ROW) * (row as f32 + 1.0) - height).max(0.0));
            self.reveal = None;
        }
        scroll.show_rows(ui, size::row(ROW), count, |ui, range| {
            for row in range {
                let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::row(ROW)), Sense::hover());
                self.wheel(ui, area, columns);
                self.spots.push((area.intersect(ui.clip_rect()), row));
                let (look, way) = (Look::of(ui), Way::of(area));
                let name = palettes.names.get(row).map(String::as_str).unwrap_or_default();
                let words =
                    Rect::from_min_max(pos2(area.left() + columns.seen + gap::s(), area.top()), pos2(area.right() - gap::xs(), area.bottom()));
                let words = way.rect(words);
                let label = color_label(name, row);
                let response = ui.interact(words, ui.scope_id().with(("name", row)), Sense::click_and_drag());
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, marked == Some(row), label.shown()));
                if marked == Some(row) {
                    ui.painter().rect_filled(area, 0.0, look.chosen);
                }
                words_in(ui, words, own(name), FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
                let response = if name.is_empty() { response } else { response.on_hover_text(name) };
                // The picker opens at the swatch.
                self.color_acts(ui, cx, palettes, (palettes.at, row), &response, false, done);
                let view = way.rect(Rect::from_min_size(area.min, vec2(columns.seen, size::row(ROW))));
                let outer = ui.clip_rect();
                for (at, (palette, (left, width))) in palettes.all.iter().zip(&columns.places).enumerate() {
                    let middle = pos2(area.left() + left - self.across + width / 2.0, area.center().y);
                    let rect = Rect::from_center_size(way.pos(middle), vec2(SWATCH, SWATCH));
                    let Some(color) = palette.colors.get(row).copied().filter(|_| rect.intersects(view)) else { continue };
                    ui.set_clip_rect(view.intersect(outer));
                    let response = ui.interact(rect.intersect(view), ui.scope_id().with(("swatch", at, row)), Sense::click_and_drag());
                    self.swatch(ui, rect, (at, row), color, false);
                    ui.set_clip_rect(outer);
                    let response = response.on_hover_text(format!("{}, {}", palette.name, hex(color)));
                    self.color_acts(ui, cx, palettes, (at, row), &response, true, done);
                }
            }
        });
    }

    /// One palette as squares.
    fn cells(&mut self, ui: &mut Ui, cx: &Cx<'_>, palettes: &Palettes<'_>, marked: Option<usize>, height: f32, done: &mut Done) {
        let Some(palette) = palettes.all.get(palettes.at) else { return };
        let count = palette.colors.len().min(MOST);
        ScrollArea::vertical().id_salt("grid").max_height(height).auto_shrink([false, true]).show(ui, |ui| {
            let width = ui.available_width() - 2.0 * gap::m();
            let across = ((width + BETWEEN) / (SMALL + BETWEEN)).floor().max(1.0);
            let side = (width - (across - 1.0) * BETWEEN) / across;
            let (across, step) = (across as usize, side + BETWEEN);
            let lines = count.div_ceil(across);
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), lines as f32 * step + BETWEEN), Sense::hover());
            let way = Way::of(area);
            for (row, color) in palette.colors.iter().take(count).enumerate() {
                let min = area.min + vec2(gap::m() + (row % across) as f32 * step, BETWEEN + (row / across) as f32 * step);
                let rect = way.rect(Rect::from_min_size(min, vec2(side, side)));
                if self.reveal == Some(row) {
                    ui.scroll_to_rect(rect, None);
                    self.reveal = None;
                }
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                self.spots.push((rect.expand(BETWEEN / 2.0).intersect(ui.clip_rect()), row));
                let response = ui.interact(rect, ui.scope_id().with(("cell", row)), Sense::click_and_drag());
                let name = palettes.names.get(row).map(String::as_str).unwrap_or_default();
                let label = color_label(name, row);
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, marked == Some(row), label.shown()));
                self.swatch(ui, rect, (palettes.at, row), *color, marked == Some(row));
                let tip = if name.is_empty() { hex(*color) } else { format!("{name}, {}", hex(*color)) };
                let response = response.on_hover_text(tip);
                self.color_acts(ui, cx, palettes, (palettes.at, row), &response, true, done);
            }
        });
    }

    fn swatch(&self, ui: &Ui, rect: Rect, at: (usize, usize), color: Rgba, marked: bool) {
        let look = Look::of(ui);
        let color = if self.picking == Some(at) { self.picker.painted(color) } else { color };
        paint_swatch(ui, rect, color);
        let (edge, kind) = if marked {
            (Stroke::new(2.0, look.text), StrokeKind::Outside)
        } else {
            (Stroke::new(1.0, look.quiet.gamma_multiply(0.4)), StrokeKind::Inside)
        };
        ui.painter().rect_stroke(rect, size::RADIUS, edge, kind);
    }

    /// A click uses the color, a double click changes it, a drag takes it along.
    #[allow(clippy::too_many_arguments)]
    fn color_acts(
        &mut self,
        ui: &mut Ui,
        cx: &Cx<'_>,
        palettes: &Palettes<'_>,
        (at, row): (usize, usize),
        response: &Response,
        picks: bool,
        done: &mut Done,
    ) {
        if response.double_clicked() && fresh(ui) {
            (self.picking, done.opened) = (Some((at, row)), true);
        } else if response.clicked() && fresh(ui) {
            self.chosen = Some(row);
            done.used = Some(row);
        }
        if response.drag_started() {
            self.dragged = Some(row);
        }
        context_menu(ui, response, "Color", |ui| {
            if menu_row(ui, "Change", true) {
                (self.chosen, self.picking) = (Some(row), Some((at, row)));
            }
            if menu_row(ui, "Delete", true) {
                cx.run("colorPalette.removeColor", palettes.to(json!({"index": row})));
                (self.chosen, self.picking) = (None, None);
            }
        });
        if !picks || self.picking != Some((at, row)) {
            return;
        }
        let Some(color) = palettes.all.get(at).and_then(|palette| palette.colors.get(row)).copied() else { return };
        let name = palettes.names.get(row).map(String::as_str).unwrap_or_default();
        let set = |color: Rgba| ("colorPalette.setColor", palettes.to(json!({"palette": at, "index": row, "color": hex(color)})));
        let rename = |name: &str| ("colorPalette.setColor", palettes.to(json!({"index": row, "name": name})));
        let mut open = true;
        self.picker.show_named(ui, cx, (response, &mut open), color, &set, Some(Name { now: name, set: &rename }));
        if !open {
            self.picking = None;
        }
    }

    /// The color under the pointer while it is dragged, and where it is let go.
    fn drag(&mut self, ui: &Ui, cx: &Cx<'_>, palettes: &Palettes<'_>, done: &mut Done) {
        let Some(row) = self.dragged else { return };
        if row_drag_given_up(ui) {
            self.dragged = None;
            return;
        }
        let (pointer, down) = ui.input(|input| (input.pointer.latest_pos(), input.pointer.any_down()));
        if let Some(pointer) = pointer {
            let over = self.spots.iter().find(|(spot, _)| spot.contains(pointer)).copied();
            if let Some((spot, to)) = over.filter(|&(_, to)| to != row) {
                // On another color of the list: it goes there.
                if down {
                    ui.painter().rect_stroke(spot, size::RADIUS, Stroke::new(2.0, Look::of(ui).hold), StrokeKind::Inside);
                } else {
                    cx.run("colorPalette.moveColor", palettes.to(json!({"index": row, "to": to})));
                    (self.chosen, self.picking) = (Some(to), None);
                }
            }
            if !down {
                done.dropped = over.is_none().then_some((pointer, row));
            } else if let Some(color) = palettes.all.get(palettes.at).and_then(|palette| palette.colors.get(row)) {
                let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dragged color")));
                let [r, g, b, a] = *color;
                let rect = Rect::from_center_size(pointer + vec2(10.0, 10.0), vec2(SWATCH, SWATCH));
                painter.rect_filled(rect, size::RADIUS, egui::Color32::from_rgba_unmultiplied(r, g, b, a));
            }
        }
        if !down {
            self.dragged = None;
        }
    }
}

/// The background a palette is for, as `setPalette` takes it; none for one that is marked for both.
fn background(palette: &super::Palette) -> Option<&'static str> {
    match (palette.light, palette.dark) {
        (true, false) => Some("light"),
        (false, true) => Some("dark"),
        (false, false) => Some("any"),
        (true, true) => None,
    }
}

/// What the color `row` is called: its name in the font, or its number.
fn color_label(name: &str, row: usize) -> Label<'_> {
    if name.is_empty() { fill!("Color {number}", number = row + 1) } else { own(name) }
}

/// The name of a palette as plain words with an arrow after them, the button of the list of palettes.
fn name_with_arrow(ui: &mut Ui, name: &Label<'_>, room: f32) -> Response {
    let look = Look::of(ui);
    let font = FontId::proportional(size::WORDS);
    let words = ui.fonts_mut(|fonts| fonts.layout_no_wrap(name.shown().to_owned(), font.clone(), look.text)).size().x;
    let width = (words + 3.0 * gap::s() + ARROW).min(room).max(size::control());
    let (rect, button) = ui.allocate_exact_size(vec2(width, size::control()), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Palette")));
    if button.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
    }
    let arrow = pos2(rect.right() - gap::s() - ARROW / 2.0, rect.center().y);
    let way = Way::of(rect);
    icons::paint(ui.painter(), way.pos(arrow), "chevron-down", ARROW, look.icon);
    let inside = Rect::from_min_max(pos2(rect.left() + gap::s(), rect.top()), pos2(arrow.x - ARROW / 2.0 - gap::s(), rect.bottom()));
    words_in(ui, way.rect(inside), name, font, look.text, Align2::LEFT_CENTER);
    button.on_hover_text(t("Palette"))
}
