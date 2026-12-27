//! The title bar: the font in the middle, Font Info and the workspace at the end. The menus stand at its start, but not on
//! a Mac.

use craft::menu::MenuBarUi;
use craft::ui::contract::{BodyCx, ShowContainer as _, Trigger};
use craft::ui::menu::Menu;
use craft::ui::shell::{Title, TitleBar};
use egui::{Align, FontId, Id, Layout, Rect, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{icon_button, pick, words_in};
use glyphcraft_kit::{Cx, Look, gap, icons, size};

use crate::app::App;
use crate::menus;

/// From this many masters on they are one menu.
const MENU_FROM: usize = 6;
/// Before the name while the font has changes that aren't saved.
const UNSAVED: &str = "●";

pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    let workspace = app.window.workspace_name.clone();
    let menu = app.window.menu.clone();
    let rows = menus::nodes_of("window.workspace", &menu);
    let key = Id::unique(("title", app.window.id));
    app.draw(|part| {
        let cx = &part.cx;
        let name = cx.doc().map(|doc| if doc.modified() { format!("{UNSAVED} {}", doc.shown_name()) } else { doc.shown_name() }).unwrap_or_default();
        // The room between the menus and the end, as the last frame had it: a name that doesn't fit goes whole.
        let (from, to): (f32, f32) = ui.data(|data| data.get_temp(key)).unwrap_or((0.0, f32::INFINITY));
        let wide = ui.painter().layout_no_wrap(name.clone(), FontId::proportional(size::WORDS + 1.0), Look::of(ui).text).size().x;
        let name = if wide + 2.0 * gap::M < to - from { name } else { String::new() };
        let (mut from, mut to) = (from, to);
        let _ = TitleBar::new().title_when_native().show_titled(
            ui,
            Title::new(name),
            |ui, _| {
                from = ui.max_rect().left();
                if !cfg!(target_os = "macos") {
                    from = MenuBarUi::new(&menu).show(ui).titles.right();
                }
            },
            |ui, body| {
                if cx.doc().is_none() {
                    return;
                }
                // The end is only as high as what stands in it, at the top of the bar.
                let height = body.rect.height();
                ui.allocate_ui_with_layout(vec2(0.0, height), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_height(height);
                    to = ui.max_rect().left();
                    masters(ui, cx);
                    if icon_button(ui, "info", "Font Info", true) {
                        cx.open("22.1");
                    }
                    workspace_menu(ui, &workspace, &rows);
                });
            },
        );
        ui.data_mut(|data| data.insert_temp(key, (from, to)));
    });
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
