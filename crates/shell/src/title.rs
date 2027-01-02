//! The title bar: the font in the middle, Font Info and the workspace at the end. The menus stand at its start, but not on
//! a Mac.

use craft::ui::contract::{BodyCx, ShowContainer as _, Trigger};
use craft::ui::menu::Menu;
use craft::ui::shell::{Title, TitleBar};
use egui::{Align, FontId, Id, Sense, Ui, pos2, vec2};
use glyphcraft_kit::controls::{icon_button, words_in};
use glyphcraft_kit::times::timed;
use glyphcraft_kit::{Label, Look, Way, gap, icons, ours, own, size, t, way};

use crate::app::App;
use crate::menus;

/// Before the name while the font has changes that aren't saved.
const UNSAVED: &str = "●";

pub fn show(ui: &mut Ui, _: &mut BodyCx<'_>, app: &mut App) {
    // A workspace somebody saved has the name they gave it.
    let (id, name) = (&app.window.workspace_id, app.workspaces.name(&app.window.workspace_id));
    let saved = app.workspaces.own().any(|(own, _)| own == id);
    let workspace = if saved { own(name) } else { ours(name) }.whole();
    let menu = app.window.menu_shown.clone();
    let rows = menus::in_language_of_window(menus::nodes_of("window.workspace", &app.window.menu));
    let key = Id::unique(("title", app.window.id));
    app.draw(|part| {
        let cx = &part.cx;
        let name = cx.doc().map(|doc| if doc.modified() { format!("{UNSAVED} {}", doc.shown_name()) } else { doc.shown_name() }).unwrap_or_default();
        // The room between the menus and the end, as the last frame had it, counted from the start of the bar: a name that doesn't
        // fit goes whole.
        let (from, to): (f32, f32) = ui.data(|data| data.get_temp(key)).unwrap_or((0.0, f32::INFINITY));
        let wide = ui.painter().layout_no_wrap(name.clone(), FontId::proportional(size::WORDS + 1.0), Look::of(ui).text).size().x;
        let name = if wide + 2.0 * gap::m() < to - from { name } else { String::new() };
        let (mut from, mut to) = (from, to);
        let _ = TitleBar::new().title_when_native().show_titled(
            ui,
            Title::new(name),
            |ui, _| {
                from = if way::from_right() { -ui.max_rect().right() } else { ui.max_rect().left() };
                if !cfg!(target_os = "macos") {
                    from = timed("title: the menus", || crate::help::menu_bar(ui, &menu));
                }
            },
            |ui, body| {
                if cx.doc().is_none() {
                    return;
                }
                // The end is only as high as what stands in it, at the top of the bar.
                let height = body.rect.height();
                ui.allocate_ui_with_layout(vec2(0.0, height), way::from_start(Align::Center), |ui| {
                    ui.set_height(height);
                    to = if way::from_right() { -ui.max_rect().right() } else { ui.max_rect().left() };
                    if icon_button(ui, "info", "Font Info", true) {
                        cx.open("22.1");
                    }
                    timed("title: the workspace", || workspace_menu(ui, &workspace, &rows));
                });
            },
        );
        ui.data_mut(|data| data.insert_temp(key, (from, to)));
    });
}

fn workspace_menu(ui: &mut Ui, name: &Label<'_>, rows: &[craft::menu::Node]) {
    let look = Look::of(ui);
    let galley = ui.painter().layout_no_wrap(name.shown().to_owned(), FontId::proportional(size::WORDS), look.text);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 34.0, size::control()), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Workspace")));
    if response.hovered() {
        ui.painter().rect_filled(rect, size::RADIUS, look.hover);
    }
    words_in(ui, rect.shrink2(vec2(gap::s(), 0.0)), name, FontId::proportional(size::WORDS), look.text, egui::Align2::LEFT_CENTER);
    icons::paint(ui.painter(), Way::of(rect).pos(pos2(rect.right() - 12.0, rect.center().y)), "chevron-down", 12.0, look.quiet);
    let _ = Menu::new(t("Workspace")).opened_by(&response, Trigger::Click).show(ui, |ui, _| craft::menu::context::rows(ui, rows));
}
