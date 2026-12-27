//! The title bar: the font, its masters and the workspace. On a Mac this is the window's title bar; elsewhere the menus
//! stand in the title bar and this is the row below it.

use craft::menu::MenuBarUi;
use craft::ui::contract::{BodyCx, ShowContainer as _, Trigger};
use craft::ui::menu::Menu;
use craft::ui::shell::{Title, TitleBar};
use egui::{Align, FontId, Layout, Rect, RichText, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{icon_button, pick, words_in};
use glyphcraft_kit::{Cx, Look, gap, icons, list, size};

use crate::app::App;
use crate::menus;

/// From this many masters on they are one menu.
const MENU_FROM: usize = 6;
const HEIGHT: f32 = 34.0;

/// Whether the font has a row of its own below the title bar.
pub fn has_row() -> bool {
    !cfg!(target_os = "macos")
}

pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    if has_row() {
        let menu = &app.window.menu;
        let _ = TitleBar::new().show_titled(
            ui,
            Title::new(""),
            |ui, _| {
                MenuBarUi::new(menu).show(ui);
            },
            |_, _| {},
        );
        return;
    }
    let workspace = app.window.workspace_name.clone();
    let rows = menus::nodes_of("window.workspace", &app.window.menu);
    app.draw(|part| {
        let cx = &part.cx;
        let _ = TitleBar::new().show_titled(ui, Title::new(""), |ui, _| font(ui, cx), |ui, _| workspace_menu(ui, &workspace, &rows));
    });
}

pub fn show_row(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    let workspace = app.window.workspace_name.clone();
    let rows = menus::nodes_of("window.workspace", &app.window.menu);
    app.draw(|part| {
        let look = Look::of(ui);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, look.frame);
        let inner = rect.shrink2(vec2(gap::M, 0.0));
        let mut start = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
        font(&mut start, &part.cx);
        let mut end = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
        workspace_menu(&mut end, &workspace, &rows);
    });
}

/// The font's name, the dot of unsaved changes, the i and the masters.
fn font(ui: &mut Ui, cx: &Cx<'_>) {
    let Some(doc) = cx.doc() else { return };
    let look = Look::of(ui);
    ui.spacing_mut().item_spacing.x = gap::S;
    let name = RichText::new(doc.shown_name()).font(FontId::proportional(size::WORDS + 1.0)).strong().color(look.text);
    let info = list::rows().get("font.font-info").map_or("", |row| row.key.unwrap_or(""));
    if ui.add(egui::Label::new(name).sense(Sense::click())).on_hover_text(format!("Font Info  {info}")).clicked() {
        cx.open("22.1");
    }
    // Its room is always there, so that nothing moves with the first change.
    let (dot, _) = ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
    if doc.modified() {
        ui.painter().circle_filled(dot.center(), 3.0, look.quiet);
    }
    if icon_button(ui, "info", "Font Info", true) {
        cx.open("22.1");
    }
    ui.add_space(gap::M);
    masters(ui, cx);
}

/// A button for each master with its small n; a menu once there are many.
fn masters(ui: &mut Ui, cx: &Cx<'_>) {
    let Some(doc) = cx.doc() else { return };
    let look = Look::of(ui);
    let now = cx.master().unwrap_or("");
    let at = doc.font.masters.iter().position(|master| master.id == now).unwrap_or(0);
    let choose = |at: usize| {
        if let Some(master) = doc.font.masters.get(at) {
            let id = master.id.clone();
            cx.desk(move |desk, stand| desk.show_master(stand, &id));
        }
    };
    if doc.font.masters.len() >= MENU_FROM {
        let names: Vec<String> = doc.font.masters.iter().map(|master| master.name.clone()).collect();
        if let Some(at) = pick(ui, "Master", at, &names, 170.0) {
            choose(at);
        }
        return;
    }
    let width = 30.0 * doc.font.masters.len() as f32;
    let (track, _) = ui.allocate_exact_size(vec2(width, size::CONTROL), Sense::hover());
    ui.painter().rect_filled(track, size::RADIUS, look.hover);
    for (index, master) in doc.font.masters.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(track.left() + 30.0 * index as f32, track.top()), vec2(30.0, track.height()));
        let response = ui.interact(cell, ui.scope_id().with(("master", index)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, index == at, &master.name));
        if index == at {
            ui.painter().rect_filled(cell.shrink(2.0), size::RADIUS - 1.0, look.paper);
        }
        let colour = if index == at { look.ink } else { look.quiet };
        cx.letters.paint_in(ui.painter(), doc, "n", &master.id, cell.shrink(1.0), colour);
        let key = if index < 9 { format!("  ⌘{}", index.saturating_add(1)) } else { String::new() };
        if response.on_hover_text(format!("{}{key}", master.name)).clicked() {
            choose(index);
        }
    }
}

fn workspace_menu(ui: &mut Ui, name: &str, rows: &[craft::menu::Node]) {
    let look = Look::of(ui);
    let galley = ui.painter().layout_no_wrap(name.to_owned(), FontId::proportional(size::WORDS), look.text);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 34.0, size::CONTROL), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Workspace"));
    if response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
    }
    words_in(ui, rect.shrink2(vec2(gap::S, 0.0)), name, FontId::proportional(size::WORDS), look.text, egui::Align2::LEFT_CENTER);
    icons::paint(ui.painter(), pos2(rect.right() - 12.0, rect.center().y), "chevron-down", 12.0, look.quiet);
    let _ = Menu::new("Workspace").opened_by(&response, Trigger::Click).show(ui, |ui, _| craft::menu::context::rows(ui, rows));
}
