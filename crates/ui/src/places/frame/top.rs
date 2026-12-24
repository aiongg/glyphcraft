//! The row with the font's name, the places, save, undo and redo, the panes and search. It stands under the menus
//! ([`super::menu_bar`]), or is the window's title bar where the system has the menus.

use craft::ui::contract::Pad;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::shell::TitleBar;
use egui::{Align, Align2, Id, Layout, Rect, Ui, Vec2, pos2, vec2};

use super::{FrameWords, Places, fire, font_menu};
use crate::app::GlyphCraftApp;
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Icon, icon, press};
use crate::places::tokens::{Look, bold, font, gap, size};

/// With more places than this a narrow bar gives up air and the word Search.
const CROWDED: usize = 8;

/// The row as the window's title bar, with room for the system's buttons.
pub fn title_bar(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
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

/// Lays `add` out from the left of `room`, over the height of the row; the width it took.
fn in_room(ui: &mut Ui, room: Rect, name: &str, add: impl FnOnce(&mut Ui)) -> f32 {
    let room = Rect::from_min_size(room.min, vec2(room.width(), size::top()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Align::Center)).id_salt(name));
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
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + gap::S, rect.center().y), name.size()).min, name, look.text);
    if let Some(button) = &button {
        let arrow = Rect::from_center_size(pos2(end + 12.0, rect.center().y), Vec2::splat(16.0));
        icon::paint(ui.painter(), arrow, Icon::Down, size::icon(), look.quiet);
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
    nav(ui, places, app, &words, wide);
}

fn nav(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp, words: &FrameWords, wide: f32) {
    let look = Look::of(ui);
    let shown: Vec<_> = places.shown().collect();
    let crowded = wide <= size::NARROW && shown.len() > CROWDED;
    let side = if wide <= size::NARROWEST {
        7.0
    } else if crowded {
        6.0
    } else if wide <= size::NARROW {
        9.0
    } else {
        gap::M
    };
    let now = places.first.place;
    let mut go = None;
    for (i, d) in shown.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|i| shown.get(i)).and_then(|d| d.group);
        let after = shown.get(i + 1).and_then(|d| d.group);
        let title = (d.title)(ui);
        let grouped = d.group.is_some();
        let (opens, closes) = (grouped && before != d.group, grouped && after != d.group);
        ui.add_space(if opens {
            7.0
        } else if grouped {
            0.0
        } else {
            2.0
        });
        if grouped {
            // The band behind places that belong together.
            let width = kit::lay(ui.painter(), &title, font(size::TEXT), look.quiet).size().x + 2.0 * side;
            let rect = Rect::from_min_size(pos2(ui.cursor().left(), ui.max_rect().center().y - size::control() / 2.0), vec2(width, size::control()));
            let r = look.radius as u8;
            let corners = egui::CornerRadius {
                nw: if opens { r } else { 0 },
                sw: if opens { r } else { 0 },
                ne: if closes { r } else { 0 },
                se: if closes { r } else { 0 },
            };
            ui.painter().rect_filled(rect, corners, look.band);
        }
        if kit::nav_button(ui, &title, d.id, d.id == now, grouped, side).clicked() {
            go = Some(d.id);
        }
        if closes {
            ui.add_space(5.0);
        }
    }
    ui.add_space(2.0);
    let rect = ui.allocate_space(vec2(28.0, size::control())).1;
    let more = press(ui, rect, ui.scope_id().with("more"), words.places.as_str(), true);
    if more.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    icon::paint(ui.painter(), rect, Icon::Plus, size::icon(), look.quiet);
    let choices: Vec<_> = super::super::PLACES
        .iter()
        .map(|d| craft::ui::contract::Entry::new(d.id, (d.title)(ui)).checked(shown.iter().any(|s| s.id == d.id)))
        .collect();
    let picked = kit::picked(
        craft::ui::menu::Menu::new(words.places.as_str().to_string()).opened_by(&more, craft::ui::contract::Trigger::Click).pick(ui, &choices).picked,
        ui,
    );
    if let Some(id) = picked {
        let on = !shown.iter().any(|s| s.id == id);
        // What the bar does by itself needs no note.
        if super::super::def(id).is_some_and(|d| d.shows == on) {
            places.window.shown.remove(id);
        } else {
            places.window.shown.insert(id.to_string(), on);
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
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = gap::XS;
        let save = kit::icon_button(ui, Icon::Save, words.save.as_str(), "Ctrl S", None, doc.is_some());
        if modified {
            ui.painter().circle_filled(pos2(save.rect.right() - 7.5, save.rect.top() + 6.5), 3.5, look.unsaved);
        }
        if save.clicked() {
            fire(places, app, CommandRef::new("file.save"));
        }
        if kit::icon_button(ui, Icon::Undo, words.undo.as_str(), "Ctrl Z", None, can_undo || changing).clicked() {
            fire(places, app, CommandRef::new("edit.undo"));
        }
        if kit::icon_button(ui, Icon::Redo, words.redo.as_str(), "Ctrl Shift Z", None, can_redo).clicked() {
            fire(places, app, CommandRef::new("edit.redo"));
        }
        if kit::icon_button(ui, Icon::Panes, words.panes.as_str(), "\\", None, true).clicked() {
            places.show_panes(None);
        }
        search_button(ui, places, app, &words, wide);
        ui.add_space(gap::S);
    });
}

fn search_button(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp, words: &FrameWords, wide: f32) {
    let look = Look::of(ui);
    let crowded = wide <= size::NARROW && places.shown().count() > CROWDED;
    let named = !crowded;
    let word = kit::lay(ui.painter(), words.search.as_str(), font(size::TEXT), look.quiet);
    let key = kit::lay(ui.painter(), &kit::controls::shortcut(ui.ctx(), "Ctrl K"), font(size::CAPTION), look.quiet);
    let with_key = wide > size::NARROWEST && !crowded;
    let key_wide = key.size().x + 10.0;
    let width =
        if wide > size::NARROW { 176.0 } else { 30.0 + if named { word.size().x + 8.0 } else { 0.0 } + if with_key { key_wide + 6.0 } else { 0.0 } };
    ui.add_space(if wide > size::NARROW { gap::S } else { 0.0 });
    let rect = ui.allocate_space(vec2(width, size::control())).1;
    let button = press(ui, rect, ui.scope_id().with("search"), words.search.as_str(), true);
    ui.painter().rect(rect, look.radius, look.pane, look.control_edge(button.hovered()), egui::StrokeKind::Outside);
    icon::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0)),
        Icon::Find,
        size::icon(),
        look.quiet,
    );
    if named {
        ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + 32.0, rect.center().y), word.size()).min, word, look.quiet);
    }
    if with_key {
        let cap = Rect::from_min_size(pos2(rect.right() - 6.0 - key_wide, rect.center().y - 8.5), vec2(key_wide, 17.0));
        ui.painter().rect(cap, gap::XS, look.paper, look.control_edge(false), egui::StrokeKind::Inside);
        ui.painter().galley(Align2::CENTER_CENTER.anchor_size(cap.center(), key.size()).min, key, look.quiet);
    }
    if button.clicked() {
        places.menus_open(app);
        places.font_menu = false;
        places.search.begin();
    }
}
