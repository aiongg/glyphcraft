//! Menus of a part: the one at a right click and the one under an icon button. A menu is its rows, each a
//! [`menu_row`] that answers `true` when it is picked, with a [`menu_line`] between groups.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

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
use crate::tongue::{Label, told};
use crate::way::Way;

/// The menu at a right click on `on`. `salt` tells the menus of the rows of a list apart.
pub fn context_menu<'l>(ui: &mut Ui, on: &Response, name: impl Into<Label<'l>>, mut rows: impl FnMut(&mut Ui)) {
    let name = name.into();
    // In the colors of the window, also over a page that stays light in a dark one.
    crate::theme::of_window(ui, |ui| {
        let _ = Menu::context(name.shown().to_owned(), on).id_salt(on.id).show(ui, |ui, _| rows(ui));
    });
}

/// The menu under something that is drawn and clicked but is no button, such as a note on the canvas.
pub fn menu_under<'l>(ui: &mut Ui, on: &Response, name: impl Into<Label<'l>>, mut rows: impl FnMut(&mut Ui)) {
    let name = name.into();
    crate::theme::of_window(ui, |ui| {
        let _ = Menu::new(name.shown().to_owned()).opened_by(on, Trigger::Click).show(ui, |ui, _| rows(ui));
    });
}

/// An icon button that opens a menu under it; `tip` names it.
pub fn menu_button<'l>(ui: &mut Ui, icon: &str, tip: impl Into<Label<'l>>, enabled: bool, mut rows: impl FnMut(&mut Ui)) {
    let tip = tip.into();
    let button = icon_control(ui, icon, &tip, enabled);
    let _ = Menu::new(tip.shown().to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// [`menu_button`] that is marked while `on`, as a filter that something is chosen in.
pub fn menu_button_on<'l>(ui: &mut Ui, icon: &str, tip: impl Into<Label<'l>>, on: bool, mut rows: impl FnMut(&mut Ui)) {
    let tip = tip.into();
    let button = icon_placed(ui, icon, &tip, true, Some(on));
    let _ = Menu::new(tip.shown().to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// A button that shows what is chosen, as a field with a menu does, and opens the menu of `rows` under it; `name` names it.
pub fn menu_words<'l, 'm>(ui: &mut Ui, name: impl Into<Label<'l>>, words: impl Into<Label<'m>>, width: f32, mut rows: impl FnMut(&mut Ui)) {
    let name = name.into();
    let (rect, button) = ui.allocate_exact_size(vec2(width, size::control()), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.shown()));
    let look = Look::of(ui);
    let ground = if button.hovered() { look.hover } else { look.paper };
    ui.painter().rect(rect, size::RADIUS, ground, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let way = Way::of(rect);
    let arrow = pos2(rect.right() - gap::s() - 4.0, rect.center().y);
    crate::icons::paint(ui.painter(), way.pos(arrow), "chevron-down", 12.0, look.icon);
    let room = Rect::from_min_max(pos2(rect.left() + gap::s(), rect.top()), pos2(arrow.x - gap::s(), rect.bottom()));
    crate::controls::words_in(ui, way.rect(room), words, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
    let button = button.on_hover_text(name.shown());
    let _ = Menu::new(name.shown().to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// [`menu_words`] with an icon before the words.
pub fn menu_icon_words<'l, 'm>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    icon: &str,
    words: impl Into<Label<'m>>,
    width: f32,
    on: bool,
    mut rows: impl FnMut(&mut Ui),
) {
    let name = name.into();
    let (rect, button) = ui.allocate_exact_size(vec2(width, size::control()), if on { Sense::click() } else { Sense::hover() });
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, name.shown()));
    let look = Look::of(ui);
    let ground = if on && button.hovered() { look.hover } else { look.paper };
    let (drawn, text) = if on { (look.icon, look.text) } else { (look.edge, look.quiet) };
    ui.painter().rect(rect, size::RADIUS, ground, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let way = Way::of(rect);
    let mark = pos2(rect.left() + gap::s() + size::ICON / 2.0, rect.center().y);
    crate::icons::paint(ui.painter(), way.pos(mark), icon, size::ICON, drawn);
    let arrow = pos2(rect.right() - gap::s() - 4.0, rect.center().y);
    crate::icons::paint(ui.painter(), way.pos(arrow), "chevron-down", 12.0, drawn);
    let room = Rect::from_min_max(pos2(mark.x + size::ICON / 2.0 + gap::s(), rect.top()), pos2(arrow.x - gap::s(), rect.bottom()));
    crate::controls::words_in(ui, way.rect(room), words, FontId::proportional(size::WORDS), text, Align2::LEFT_CENTER);
    let button = button.on_hover_text(name.shown());
    if on {
        let _ = Menu::new(name.shown().to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
    }
}

/// A row with an icon and a check mark while `on`; gray with `why` in its hint when `why` is given. `true` when picked.
pub fn menu_method<'l>(ui: &mut Ui, icon: &str, label: impl Into<Label<'l>>, on: bool, why: Option<&str>) -> bool {
    let label = label.into();
    let row = MenuItem::new(label.shown().to_owned()).icon(IconSpec::svg(crate::icons::id(icon))).check(on).enabled(why.is_none());
    match why {
        Some(why) => row.tooltip(told(why)).show(ui).ran,
        None => row.show(ui).ran,
    }
}

/// A row of a menu; `true` when it was picked.
pub fn menu_row<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, enabled: bool) -> bool {
    let label = label.into();
    MenuItem::new(label.shown().to_owned()).enabled(enabled).show(ui).ran
}

/// A row that says `why` under the pointer while it can't be picked; `true` when it was picked.
pub fn menu_row_why<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, enabled: bool, why: &str) -> bool {
    let label = label.into();
    let row = MenuItem::new(label.shown().to_owned());
    // Giving a reason also grays the row, so only a row that is off gets one.
    let row = match why {
        _ if enabled => row,
        "" => row.enabled(false),
        why => row.disabled_reason(told(why)),
    };
    row.show(ui).ran
}

/// A row with a check mark; `None` is the dash for some of several. `true` when it was picked.
pub fn menu_check<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, on: Option<bool>) -> bool {
    let label = label.into();
    let row = MenuItem::new(label.shown().to_owned());
    let row = match on {
        Some(on) => row.check(on),
        None => row.mixed(),
    };
    row.show(ui).ran
}

/// A row with a check mark while `on`, and a value at its end. `true` when it was picked.
pub fn menu_valued<'l, 'm>(ui: &mut Ui, label: impl Into<Label<'l>>, on: bool, value: impl Into<Label<'m>>) -> bool {
    let label = label.into();
    let value = value.into();
    MenuItem::new(label.shown().to_owned()).check(on).shortcut(value.shown().to_owned()).show(ui).ran
}

/// A row with the circle of a color label before its name, and a check mark beside it when `on`. `true` when picked.
pub fn menu_label<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, colour: Color32, on: bool) -> bool {
    let label = label.into();
    MenuItem::new(label.shown().to_owned()).icon(crate::labels::sign(colour)).check(on).show(ui).ran
}

/// A row with a filled letter before its name, such as an n in the style the row stands for, and a check mark when `on`.
/// The outline is in font units, `em` of them to the em; a row without one has no letter. `true` when it was picked.
pub fn menu_letter<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, on: bool, outline: Option<Arc<BezPath>>, em: f32) -> bool {
    let label = label.into();
    let row = MenuItem::new(label.shown().to_owned()).check(on);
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

/// How large a letter is painted, as a share of the height of a line.
fn paint_letter(painter: &egui::Painter, outline: &BezPath, room: Rect, em: f32, ink: egui::Color32) {
    let scale = room.height() * 1.2 / em.max(1.0);
    let bounds = outline.bounding_box();
    let middle = ((bounds.x0 + bounds.x1) / 2.0) as f32;
    let at = pos2(room.center().x - middle * scale, room.bottom() - room.height() * 0.2);
    crate::letters::fill(painter, outline, at, scale, ink);
}

/// A row with the letter before its name, for a menu `width` wide. `true` when picked.
pub fn menu_pictured<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, on: bool, outline: Option<Arc<BezPath>>, em: f32, width: f32) -> bool {
    let label = label.into();
    let row = MenuItem::new(label.shown().to_owned()).check(on);
    let Some(outline) = outline else { return row.show(ui).ran };
    let name = label.shown().to_owned();
    let face = FacePaint::new(Arc::as_ptr(&outline) as u64, move |cx, room| {
        let way = Way::of(room);
        let picture = Rect::from_min_size(room.min, vec2(room.height(), room.height()));
        paint_letter(&cx.painter, &outline, way.rect(picture), em, cx.ink());
        let at = pos2(picture.right() + gap::s(), room.center().y);
        cx.painter.text(way.pos(at), way.anchor(Align2::LEFT_CENTER), &name, FontId::proportional(size::WORDS), cx.ink());
    });
    // The check mark and the edges of the menu take the rest of the width.
    let ratio = (width - 3.0 * size::control()) / size::WORDS / 1.4;
    row.sample(ThumbAspect::from_ratio(ratio), face).sample_only().show(ui).ran
}

/// [`menu_words`] with the letter before the words.
pub fn menu_pictured_words<'l, 'm>(
    ui: &mut Ui,
    name: impl Into<Label<'l>>,
    words: impl Into<Label<'m>>,
    outline: Option<Arc<BezPath>>,
    em: f32,
    width: f32,
    mut rows: impl FnMut(&mut Ui),
) {
    let name = name.into();
    let (rect, button) = ui.allocate_exact_size(vec2(width, size::control()), Sense::click());
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.shown()));
    let look = Look::of(ui);
    let ground = if button.hovered() { look.hover } else { look.paper };
    ui.painter().rect(rect, size::RADIUS, ground, Stroke::new(1.0, look.edge), StrokeKind::Inside);
    let way = Way::of(rect);
    let arrow = pos2(rect.right() - gap::s() - 4.0, rect.center().y);
    crate::icons::paint(ui.painter(), way.pos(arrow), "chevron-down", 12.0, look.icon);
    let mut left = rect.left() + gap::s();
    if let Some(outline) = outline {
        let side = size::control() * 0.7;
        let picture = Rect::from_center_size(pos2(left + side / 2.0, rect.center().y), vec2(side, side));
        paint_letter(ui.painter(), &outline, way.rect(picture), em, look.text);
        left = picture.right() + gap::s();
    }
    let room = Rect::from_min_max(pos2(left, rect.top()), pos2(arrow.x - gap::s(), rect.bottom()));
    crate::controls::words_in(ui, way.rect(room), words, FontId::proportional(size::WORDS), look.text, Align2::LEFT_CENTER);
    let button = button.on_hover_text(name.shown());
    let _ = Menu::new(name.shown().to_owned()).opened_by(&button, Trigger::Click).show(ui, |ui, _| rows(ui));
}

/// A row with a small drawing after its name: lines in a square whose sides go from 0 to 1. `true` when it was picked.
pub fn menu_drawing<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, lines: Vec<Vec<Pos2>>) -> bool {
    let label = label.into();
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
    MenuItem::new(label.shown().to_owned()).sample(ThumbAspect::SQUARE, face).show(ui).ran
}

/// A row that opens the menu of the rows `add` draws.
pub fn submenu<'l>(ui: &mut Ui, label: impl Into<Label<'l>>, mut add: impl FnMut(&mut Ui)) {
    let label = label.into();
    let _ = Menu::submenu_row(ui, label.shown().to_owned(), |ui, _| add(ui));
}

/// A key as the list writes it, `⇧⌘Z`, in the words of this computer: `Ctrl+Shift+Z` off the Mac.
pub fn key_here(key: &str) -> String {
    let platform = craft::keymap::Platform::current();
    craft::keymap::Chord::parse(key).map_or_else(|_| key.to_owned(), |chord| chord.display(platform))
}

pub fn menu_line(ui: &mut Ui) {
    Divider::horizontal().show(ui);
}
