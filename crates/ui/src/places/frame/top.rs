//! The row with the font's name, the places, save, undo and redo, the panes and search. It stands under the menus
//! ([`super::menu_bar`]), or is the window's title bar where the system has the menus.

use craft::ui::contract::Pad;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::shell::TitleBar;
use egui::{Align, Align2, Id, Rect, Ui, Vec2, pos2, vec2};

use super::{FrameWords, Places, fire, font_menu};
use crate::app::GlyphCraftApp;
use crate::places::kit::text::{lay, lay_in};
use crate::places::kit::way::{self, Way};
use crate::places::kit::{self, Icon, icon, press};
use crate::places::tokens::{Look, bold, font, gap, size};

/// The row as the window's title bar, with room for the system's buttons.
pub fn title_bar(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    if places.strips() {
        // The system's buttons, and the room to drag the window by.
        let _ = TitleBar::new().edge_pad(Pad::None).show_fitted(ui, |_, _| {}, |_, _| {});
        return;
    }
    // Lent to both ends of the bar, which run one after the other.
    let state = std::cell::RefCell::new((places, app));
    let _ = TitleBar::new().edge_pad(Pad::None).show_fitted(
        ui,
        |ui, cx| {
            let (places, app) = &mut *state.borrow_mut();
            whole_height(ui, cx.rect, "leading", |ui| leading(ui, places, app));
        },
        |ui, cx| {
            let (places, app) = &mut *state.borrow_mut();
            whole_height(ui, cx.rect, "trailing", |ui| trailing(ui, places, app));
        },
    );
}

/// The row under the menus, in `bar`. Its end keeps its width, and the places are cut where it begins.
pub fn row(ui: &mut Ui, bar: Rect, places: &mut Places, app: &mut GlyphCraftApp) {
    let split = (bar.right() - places.top_end).max(bar.left());
    let (start, end) = bar.split_left_right_at_x(split);
    let (start, end) = (Way::of(bar).rect(start), Way::of(bar).rect(end));
    let _ = in_room(ui, start, "leading", |ui| leading(ui, places, app));
    let used = in_room(ui, end, "trailing", |ui| trailing(ui, places, app));
    if (used - places.top_end).abs() > 0.5 {
        places.top_end = used;
        ui.ctx().request_discard("the end of the row of the places has another width");
        ui.ctx().request_repaint();
    }
}

/// Lays one end of the title bar out over the bar's whole height; craft's region is only as high as a control.
fn whole_height(ui: &mut Ui, bar: Rect, name: &str, add: impl FnOnce(&mut Ui)) {
    // Not the cursor: in a line from the right it starts at minus infinity.
    let left = ui.available_rect_before_wrap().left();
    let used = in_room(ui, Rect::from_min_max(pos2(left, bar.top()), pos2(bar.right().max(left), bar.bottom())), name, add);
    ui.allocate_space(vec2(used, size::control()));
}

/// Lays `add` out from the start of `room`, over the height of the row; the width it took.
fn in_room(ui: &mut Ui, room: Rect, name: &str, add: impl FnOnce(&mut Ui)) -> f32 {
    let room = Rect::from_min_size(room.min, vec2(room.width(), size::top()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(way::from_start(Align::Center)).id_salt(name));
    child.set_clip_rect(room);
    child.spacing_mut().item_spacing = Vec2::ZERO;
    add(&mut child);
    child.min_rect().width()
}

/// The font's name as a button.
pub fn font_name() -> Id {
    Id::unique("places.fontName")
}

fn window_width(ui: &Ui) -> f32 {
    ui.ctx().content_rect().width()
}

fn leading(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    let words = Env::of(ui).words::<FrameWords>();
    let look = Look::of(ui);
    let wide = window_width(ui);
    let narrow = wide <= size::NARROW;
    ui.add_space(gap::S);
    let title = places.doc.as_ref().map_or_else(|| "GlyphCraft".to_string(), |d| d.title.clone());
    let name = lay_in(ui.painter(), &title, bold(size::TEXT), look.text, 176.0);
    let width = if narrow { (name.size().x + 32.0).clamp(104.0, 190.0) } else { 204.0 };
    let rect = ui.allocate_space(vec2(width, size::control())).1;
    // The name opens a menu, unless that would hold nothing: then it is plain words, and the bar can be dragged there.
    let button = font_menu::has_rows(app).then(|| press(ui, rect, font_name(), words.open_fonts.as_str(), true));
    if let Some(button) = &button {
        if button.hovered() {
            ui.painter().rect_filled(rect, look.radius, look.hover);
        }
        kit::controls::focus_ring(ui, button, rect, look);
    } else {
        let label = ui.interact(rect, ui.scope_id().with("font name"), egui::Sense::hover());
        label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &title));
    }
    let name = lay_in(ui.painter(), &title, bold(size::TEXT), look.text, width - 34.0);
    let end = rect.left() + gap::S + name.size().x;
    let way = Way::of(rect);
    let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + gap::S, rect.center().y), name.size()));
    kit::tell_cut(ui, at, &name, &title);
    ui.painter().galley(at.min, name, look.text);
    if let Some(button) = &button {
        let arrow = Rect::from_center_size(pos2(end + 12.0, rect.center().y), Vec2::splat(16.0));
        icon::paint(ui.painter(), way.rect(arrow), Icon::Down, size::icon(), look.quiet);
        let was_open = places.font_menu;
        font_menu::show(ui, words.open_fonts.as_str(), button, &mut places.font_menu, app);
        if places.font_menu && !was_open {
            // One who opened it with the name's own key stays at the name.
            places.leaves_name = ui.input(|i| i.pointer.any_released());
        }
    } else {
        places.font_menu = false;
    }
    ui.add_space(if narrow { gap::M } else { gap::XL });
    nav(ui, places, app, wide);
}

/// Before the name of each place.
const BETWEEN: f32 = 2.0;
/// The least room at each side of the name of a place.
const TIGHT: f32 = 3.0;

/// The room at each side of the names of `count` places that are `words` wide together: `usual`, or less where they would
/// not stand in `room`, as in a language with long words.
fn side_in(room: f32, words: f32, count: usize, usual: f32) -> f32 {
    let each = (room - words) / count.max(1) as f32;
    ((each - BETWEEN) / 2.0).clamp(TIGHT, usual.max(TIGHT))
}

fn nav(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp, wide: f32) {
    let shown: Vec<_> = places.shown().collect();
    let side = if wide <= size::NARROWEST {
        7.0
    } else if wide <= size::NARROW {
        9.0
    } else {
        gap::M
    };
    let titles: Vec<String> = shown.iter().map(|d| (d.title)(ui)).collect();
    let words: f32 = titles.iter().map(|title| lay(ui.painter(), title, font(size::TEXT), Look::of(ui).quiet).size().x).sum();
    let side = side_in(ui.available_width(), words, titles.len(), side);
    let now = places.first.place;
    let mut go = None;
    for (d, title) in shown.iter().zip(&titles) {
        ui.add_space(BETWEEN);
        if kit::nav_button(ui, title, d.id, d.id == now, side).clicked() {
            go = Some(d.id);
        }
    }
    if let Some(id) = go {
        places.go(app, false, id, &serde_json::Value::Null);
    }
}

fn trailing(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    let words = Env::of(ui).words::<FrameWords>();
    let look = Look::of(ui);
    let wide = window_width(ui);
    let doc = places.doc.clone();
    let (modified, can_undo, can_redo) = doc.as_ref().map_or((false, false, false), |d| (d.modified, d.can_undo, d.can_redo));
    let changing = app.session.interaction().is_some() || places.undoes();
    ui.with_layout(way::from_start(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::XS;
        let save = kit::icon_button(ui, Icon::Save, words.save.as_str(), "Ctrl S", None, doc.is_some());
        if modified {
            let at = Way::of(save.rect).pos(pos2(save.rect.right() - 7.5, save.rect.top() + 6.5));
            ui.painter().circle_filled(at, 3.5, look.unsaved);
        }
        if save.clicked() {
            fire(places, app, CommandRef::new("file.save"));
        }
        if kit::icon_button(ui, Icon::Undo, words.undo.as_str(), "Ctrl Z", None, can_undo || changing).clicked() {
            fire(places, app, CommandRef::new("edit.undo"));
        }
        if kit::icon_button(ui, Icon::Redo, words.redo.as_str(), "Ctrl Shift Z", None, can_redo || places.redoes()).clicked() {
            fire(places, app, CommandRef::new("edit.redo"));
        }
        // The row at the bottom has it where there is one.
        if super::foot_of(places).is_none() && kit::icon_button(ui, Icon::Panes, words.panes.as_str(), "F", None, true).clicked() {
            places.show_panes(None);
        }
        search_button(ui, places, app, &words, wide);
        ui.add_space(gap::S);
    });
}

fn search_button(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp, words: &FrameWords, wide: f32) {
    let look = Look::of(ui);
    let word = kit::lay(ui.painter(), words.search.as_str(), font(size::TEXT), look.quiet);
    let key = kit::lay(ui.painter(), &kit::controls::shortcut(ui.ctx(), "Ctrl K"), font(size::CAPTION), look.quiet);
    let with_key = wide > size::NARROWEST;
    let key_wide = key.size().x + 10.0;
    let width = if wide > size::NARROW { 176.0 } else { 30.0 + word.size().x + 8.0 + if with_key { key_wide + 6.0 } else { 0.0 } };
    ui.add_space(if wide > size::NARROW { gap::S } else { 0.0 });
    let rect = ui.allocate_space(vec2(width, size::control())).1;
    let button = press(ui, rect, ui.scope_id().with("search"), words.search.as_str(), true);
    ui.painter().rect(rect, look.radius, look.pane, look.control_edge(button.hovered()), egui::StrokeKind::Outside);
    let way = Way::of(rect);
    icon::paint(
        ui.painter(),
        way.rect(Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0))),
        Icon::Find,
        size::icon(),
        look.quiet,
    );
    let at = way.rect(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + 32.0, rect.center().y), word.size())).min;
    ui.painter().galley(at, word, look.quiet);
    if with_key {
        let cap = way.rect(Rect::from_min_size(pos2(rect.right() - 6.0 - key_wide, rect.center().y - 8.5), vec2(key_wide, 17.0)));
        ui.painter().rect(cap, gap::XS, look.paper, look.control_edge(false), egui::StrokeKind::Inside);
        ui.painter().galley(Align2::CENTER_CENTER.anchor_size(cap.center(), key.size()).min, key, look.quiet);
    }
    if button.clicked() {
        places.menus_open(app);
        places.font_menu = false;
        places.search.begin();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_of_the_places_stand_closer_before_the_last_one_is_cut() {
        // 8 names take 8 · (2 + 2 · side) and their words.
        for (room, words, side) in [(700.0, 500.0, 9.0), (600.0, 500.0, 5.25), (500.0, 500.0, TIGHT), (0.0, 500.0, TIGHT)] {
            assert_eq!(side_in(room, words, 8, 9.0), side, "{words} in {room}");
        }
        assert_eq!(side_in(700.0, 0.0, 0, 9.0), 9.0);
    }
}
