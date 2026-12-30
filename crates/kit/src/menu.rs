//! Menus of a part: the one at a right click and the one under an icon button. A menu is its rows, each a
//! [`menu_row`] that answers `true` when it is picked, with a [`menu_line`] between groups.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

use craft::theme::Srgba;
use craft::ui::contract::{Props as _, Show as _, ShowContainer as _, Trigger};
use craft::ui::display::Divider;
use craft::ui::list::ThumbAspect;
use craft::ui::menu::{Menu, MenuItem};
use craft::ui::primitives::FacePaint;
use craft::ui::primitives::IconSpec;
use egui::{Align2, Color32, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use kurbo::{BezPath, Shape as _};

use crate::controls::{icon_control, icon_placed};
use crate::look::{Look, gap, size};

/// The menu at a right click on `on`. `salt` tells the menus of the rows of a list apart.
pub fn context_menu(ui: &mut Ui, on: &Response, name: &str, mut rows: impl FnMut(&mut Ui)) {
    // In the colors of the window, also over a page that stays light in a dark one.
    crate::theme::of_window(ui, |ui| {
        let _ = Menu::context(name.to_owned(), on).id_salt(on.id).show(ui, |ui, _| rows(ui));
    });
}

/// The menu under something that is drawn and clicked but is no button, such as a note on the canvas.
pub fn menu_under(ui: &mut Ui, on: &Response, name: &str, mut rows: impl FnMut(&mut Ui)) {
    crate::theme::of_window(ui, |ui| {
        let _ = Menu::new(name.to_owned()).opened_by(on, Trigger::Click).show(ui, |ui, _| rows(ui));
    });
}

/// An icon button that opens a menu under it; `tip` names it.
pub fn menu_button(ui: &mut Ui, icon: &str, tip: &str, enabled: bool, mut rows: impl FnMut(&mut Ui)) {
    let button = icon_control(ui, icon, tip, enabled);
    let _ = Menu::new(tip.to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// [`menu_button`] that is marked while `on`, as a filter that something is chosen in.
pub fn menu_button_on(ui: &mut Ui, icon: &str, tip: &str, on: bool, mut rows: impl FnMut(&mut Ui)) {
    let button = icon_placed(ui, icon, tip, true, Some(on));
    let _ = Menu::new(tip.to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// A button that shows what is chosen, as a field with a menu does, and opens the menu of `rows` under it; `name` names it.
pub fn menu_words(ui: &mut Ui, name: &str, words: &str, width: f32, mut rows: impl FnMut(&mut Ui)) {
    let (rect, button) = ui.allocate_exact_size(vec2(width, size::control()), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let look = Look::of(ui);
    let ground = if button.hovered() { look.hover } else { look.paper };
    ui.painter().rect(rect, size::RADIUS, ground, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let arrow = pos2(rect.right() - gap::s() - 4.0, rect.center().y);
    crate::icons::paint(ui.painter(), arrow, "chevron-down", 12.0, look.icon);
    let room = Rect::from_min_max(pos2(rect.left() + gap::s(), rect.top()), pos2(arrow.x - gap::s(), rect.bottom()));
    crate::controls::words_in(ui, room, words, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
    let button = button.on_hover_text(name);
    let _ = Menu::new(name.to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// [`menu_words`] with an icon before the words.
pub fn menu_icon_words(ui: &mut Ui, name: &str, icon: &str, words: &str, width: f32, mut rows: impl FnMut(&mut Ui)) {
    let (rect, button) = ui.allocate_exact_size(vec2(width, size::control()), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let look = Look::of(ui);
    let ground = if button.hovered() { look.hover } else { look.paper };
    ui.painter().rect(rect, size::RADIUS, ground, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let mark = pos2(rect.left() + gap::s() + size::ICON / 2.0, rect.center().y);
    crate::icons::paint(ui.painter(), mark, icon, size::ICON, look.icon);
    let arrow = pos2(rect.right() - gap::s() - 4.0, rect.center().y);
    crate::icons::paint(ui.painter(), arrow, "chevron-down", 12.0, look.icon);
    let room = Rect::from_min_max(pos2(mark.x + size::ICON / 2.0 + gap::s(), rect.top()), pos2(arrow.x - gap::s(), rect.bottom()));
    crate::controls::words_in(ui, room, words, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
    let button = button.on_hover_text(name);
    let _ = Menu::new(name.to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// A row with an icon and a check mark while `on`; gray with `why` in its hint when `why` is given. `true` when picked.
pub fn menu_method(ui: &mut Ui, icon: &str, label: &str, on: bool, why: Option<&str>) -> bool {
    let row = MenuItem::new(label.to_owned()).icon(IconSpec::svg(crate::icons::id(icon))).check(on).enabled(why.is_none());
    match why {
        Some(why) => row.tooltip(why.to_owned()).show(ui).ran,
        None => row.show(ui).ran,
    }
}

/// A row of a menu; `true` when it was picked.
pub fn menu_row(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    MenuItem::new(label.to_owned()).enabled(enabled).show(ui).ran
}

/// A row that says `why` under the pointer while it can't be picked; `true` when it was picked.
pub fn menu_row_why(ui: &mut Ui, label: &str, enabled: bool, why: &str) -> bool {
    let row = MenuItem::new(label.to_owned());
    // Giving a reason also grays the row, so only a row that is off gets one.
    let row = match why {
        _ if enabled => row,
        "" => row.enabled(false),
        why => row.disabled_reason(why.to_owned()),
    };
    row.show(ui).ran
}

/// A row with a check mark; `None` is the dash for some of several. `true` when it was picked.
pub fn menu_check(ui: &mut Ui, label: &str, on: Option<bool>) -> bool {
    let row = MenuItem::new(label.to_owned());
    let row = match on {
        Some(on) => row.check(on),
        None => row.mixed(),
    };
    row.show(ui).ran
}

/// A row with a check mark while `on`, and a value at its end. `true` when it was picked.
pub fn menu_valued(ui: &mut Ui, label: &str, on: bool, value: &str) -> bool {
    MenuItem::new(label.to_owned()).check(on).shortcut(value.to_owned()).show(ui).ran
}

/// A row with a color before its name, and a check mark over the color when `on`. `true` when it was picked.
pub fn menu_color(ui: &mut Ui, label: &str, colour: Color32, on: bool) -> bool {
    let [r, g, b, _] = colour.to_array().map(|part| f32::from(part) / 255.0);
    MenuItem::new(label.to_owned()).swatch(Srgba::rgb(r, g, b)).check(on).show(ui).ran
}

/// A row with a filled letter before its name, such as an n in the style the row stands for, and a check mark when `on`.
/// The outline is in font units, `em` of them to the em; a row without one has no letter. `true` when it was picked.
pub fn menu_letter(ui: &mut Ui, label: &str, on: bool, outline: Option<Arc<BezPath>>, em: f32) -> bool {
    let row = MenuItem::new(label.to_owned()).check(on);
    let Some(outline) = outline else { return row.show(ui).ran };
    let face = FacePaint::new(Arc::as_ptr(&outline) as u64, move |cx, room| {
        let scale = room.height() * 1.2 / em.max(1.0);
        let bounds = outline.bounding_box();
        let middle = ((bounds.x0 + bounds.x1) / 2.0) as f32;
        let at = pos2(room.center().x - middle * scale, room.bottom() - room.height() * 0.2);
        crate::letters::fill(&cx.painter, &outline, at, scale, cx.ink());
    });
    row.sample(ThumbAspect::SQUARE, face).show(ui).ran
}

/// A row with a small drawing after its name: lines in a square whose sides go from 0 to 1. `true` when it was picked.
pub fn menu_drawing(ui: &mut Ui, label: &str, lines: Vec<Vec<Pos2>>) -> bool {
    let mut key = DefaultHasher::new();
    for at in lines.iter().flatten() {
        (at.x.to_bits(), at.y.to_bits()).hash(&mut key);
    }
    let face = FacePaint::new(key.finish(), move |cx, room| {
        for line in &lines {
            let line = line.iter().map(|at| pos2(room.left() + at.x * room.width(), room.top() + at.y * room.height())).collect();
            cx.painter.line(line, Stroke::new(1.25, cx.ink()));
        }
    });
    MenuItem::new(label.to_owned()).sample(ThumbAspect::SQUARE, face).show(ui).ran
}

/// A row that opens the menu of the rows `add` draws.
pub fn submenu(ui: &mut Ui, label: &str, mut add: impl FnMut(&mut Ui)) {
    let _ = Menu::submenu_row(ui, label.to_owned(), |ui, _| add(ui));
}

/// A key as the list writes it, `⇧⌘Z`, in the words of this computer: `Ctrl+Shift+Z` off the Mac.
pub fn key_here(key: &str) -> String {
    let platform = craft::keymap::Platform::current();
    craft::keymap::Chord::parse(key).map_or_else(|_| key.to_owned(), |chord| chord.display(platform))
}

pub fn menu_line(ui: &mut Ui) {
    Divider::horizontal().show(ui);
}
