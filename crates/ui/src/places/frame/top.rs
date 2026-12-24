//! The top bar: the font and its menu, the places, save, undo and redo, the panes, setups and search.

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use craft::ui::shell::TitleBar;
use egui::{Align, Align2, Layout, Rect, Ui, Vec2, pos2, vec2};

use super::{FrameWords, Places, fire, font_menu};
use crate::app::GlyphCraftApp;
use crate::places::kit::text::lay_in;
use crate::places::kit::{self, Icon, icon, press};
use crate::places::tokens::{Look, bold, font, gap, size};

/// With more places than this a narrow bar gives up air and the word Search.
const CROWDED: usize = 8;

pub fn show(ui: &mut Ui, places: &mut Places, app: &mut GlyphCraftApp) {
    // Lent to both ends of the bar, which run one after the other.
    let state = std::cell::RefCell::new((places, app));
    let _ = TitleBar::new().edge_pad(craft::ui::contract::Pad::None).show_fitted(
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

/// Lays one end of the bar out over the bar's whole height; craft's region is only as high as a control.
fn whole_height(ui: &mut Ui, bar: Rect, name: &str, add: impl FnOnce(&mut Ui)) {
    let left = ui.cursor().left();
    let room = Rect::from_min_max(pos2(left, bar.top()), pos2(bar.right().max(left), bar.top() + size::TOP));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Align::Center)).id_salt(name));
    child.set_clip_rect(room);
    child.spacing_mut().item_spacing = Vec2::ZERO;
    add(&mut child);
    let used = child.min_rect().width();
    ui.allocate_space(vec2(used, size::CONTROL));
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
    // The font's name opens every menu there is.
    let title = places.doc.as_ref().map_or_else(|| "GlyphCraft".to_string(), |d| d.title.clone());
    let name = lay_in(ui.painter(), &title, bold(size::TEXT), look.text, 176.0);
    let width = if narrow { (name.size().x + 32.0).clamp(104.0, 190.0) } else { 204.0 };
    let rect = ui.allocate_space(vec2(width, size::CONTROL)).1;
    let button = press(ui, rect, ui.scope_id().with("font"), words.font_menu.as_str(), true);
    if button.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    kit::controls::focus_ring(ui, &button, rect, look);
    let name = lay_in(ui.painter(), &title, bold(size::TEXT), look.text, width - 34.0);
    let end = rect.left() + gap::S + name.size().x;
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + gap::S, rect.center().y), name.size()).min, name, look.text);
    icon::paint(ui.painter(), Rect::from_center_size(pos2(end + 12.0, rect.center().y), Vec2::splat(16.0)), Icon::Down, size::ICON_SMALL, look.quiet);
    let was_open = places.font_menu;
    font_menu::show(ui, words.font_menu.as_str(), &button, &mut places.font_menu, app);
    if places.font_menu && !was_open {
        places.menus_open(app);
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
            let rect = Rect::from_min_size(pos2(ui.cursor().left(), ui.max_rect().center().y - size::CONTROL / 2.0), vec2(width, size::CONTROL));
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
    let rect = ui.allocate_space(vec2(28.0, size::CONTROL)).1;
    let more = press(ui, rect, ui.scope_id().with("more"), words.places.as_str(), true);
    if more.hovered() {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    icon::paint(ui.painter(), rect, Icon::Plus, size::ICON_SMALL, look.quiet);
    let choices: Vec<_> = super::super::PLACES
        .iter()
        .map(|d| craft::ui::contract::Entry::new(d.id, (d.title)(ui)).checked(shown.iter().any(|s| s.id == d.id)))
        .collect();
    let picked =
        craft::ui::menu::Menu::new(words.places.as_str().to_string()).opened_by(&more, craft::ui::contract::Trigger::Click).pick(ui, &choices).picked;
    if let Some(id) = picked {
        let on = !shown.iter().any(|s| s.id == id);
        // What the font asks for needs no note.
        let facts = places.doc.as_ref().map(|d| d.facts.clone()).unwrap_or_default();
        if super::super::def(id).is_some_and(|d| (d.shows)(&facts) == on) {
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
    let changing = app.session.interaction().is_some();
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
        let bare = places.window.bare;
        if kit::icon_button(ui, Icon::Panes, words.panes.as_str(), "\\", None, true).clicked() {
            places.window.bare = !bare;
        }
        setup_button(ui, places, &words);
        search_button(ui, places, &words, wide);
        ui.add_space(gap::S);
    });
}

fn setup_button(ui: &mut Ui, places: &mut Places, words: &FrameWords) {
    let look = Look::of(ui);
    let name = places.setup.clone().unwrap_or_else(|| words.setup.as_str().to_string());
    let galley = lay_in(ui.painter(), &name, font(size::TEXT), look.icon, 120.0);
    let rect = ui.allocate_space(vec2(galley.size().x + 54.0, size::CONTROL)).1.translate(vec2(gap::XS, 0.0));
    ui.add_space(gap::XS);
    let button = press(ui, rect, ui.scope_id().with("setup"), words.setup.as_str(), true);
    if button.hovered() || places.panel.open {
        ui.painter().rect_filled(rect, look.radius, look.hover);
    }
    let icon_at = |x: f32| Rect::from_center_size(pos2(x, rect.center().y), Vec2::splat(size::ICON_SMALL));
    icon::paint(ui.painter(), icon_at(rect.left() + 16.0), Icon::Setup, size::ICON_SMALL, look.icon);
    ui.painter().galley(Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + 30.0, rect.center().y), galley.size()).min, galley, look.icon);
    icon::paint(ui.painter(), icon_at(rect.right() - 14.0), Icon::Down, size::ICON_SMALL, look.icon);
    places.panel.under = rect;
    if button.clicked() {
        places.panel.open = !places.panel.open;
    }
}

fn search_button(ui: &mut Ui, places: &mut Places, words: &FrameWords, wide: f32) {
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
    let rect = ui.allocate_space(vec2(width, size::CONTROL)).1;
    let button = press(ui, rect, ui.scope_id().with("search"), words.search.as_str(), true);
    ui.painter().rect(rect, look.radius, look.pane, look.control_edge(button.hovered()), egui::StrokeKind::Outside);
    icon::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), Vec2::splat(16.0)),
        Icon::Find,
        size::ICON_SMALL,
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
        places.search.begin();
    }
}
