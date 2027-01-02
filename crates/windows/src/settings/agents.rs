//! The page AI Agents: whether agents may use this window, in which folder, and what the command line tool does while the
//! app is closed. The window carries each change out and says what stands (`glyphcraft_kit::agents`).

use std::path::Path;

use egui::{CornerRadius, RichText, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::agents::{self, Change, Closed, Shown};
use glyphcraft_kit::controls::{button, check, longer, pick, words};
use glyphcraft_kit::{Cx, Label, Look, Way, fill, gap, icons, own, size, t, told};

use super::{NAMES, row};

const SWITCH: &str = "Let AI Agents Use This Window";
/// The widest the folder's frame and the list are; both give way in a narrow window.
const FOLDER: f32 = 255.0;
/// The room of Choose… in English and the space before it.
const CHOOSE: f32 = 90.0;
const LIST: f32 = 190.0;
/// The room the folder's frame needs with Choose… beside it.
const BESIDE: f32 = FOLDER + CHOOSE;
const CLOSED: [(&str, Closed); 3] = [("Start It", Closed::Start), ("Work Without a Window", Closed::Headless), ("Report an Error", Closed::Error)];

pub fn show(ui: &mut Ui, cx: &Cx<'_>) {
    ui.spacing_mut().item_spacing = vec2(10.0, gap::m());
    let Some(shown) = agents::shown(ui.ctx()) else { return };
    let ctx = ui.ctx().clone();
    row(ui, "", size::control(), |ui| {
        if shown.launcher_decides {
            ui.label(RichText::new(t("The ArtCraft Launcher decides whether AI agents may use the apps.")).size(size::WORDS));
        } else if let Some(on) = check(ui, SWITCH, shown.on) {
            agents::post(&ctx, Change::Allow(on));
        }
    });
    // Choose… stands below the folder where both don't fit on one line.
    let more = longer(ui, &["Choose…".into()]);
    let beside = ui.available_width() >= NAMES + BESIDE + more;
    let choose = |ui: &mut Ui| {
        if button(ui, "Choose…") {
            let ctx = ctx.clone();
            cx.pick_folder_then(t("Folder for AI Agents"), move |_, path| agents::post(&ctx, Change::Folder(path)));
        }
    };
    row(ui, "Folder", size::control(), |ui| {
        let room = if beside { ui.available_width() - CHOOSE - more } else { ui.available_width() };
        folder(ui, &shown, room);
        if beside {
            choose(ui);
        }
    });
    if !beside {
        row(ui, "", size::control(), choose);
    }
    row(ui, "App Closed", size::control(), |ui| {
        let now = CLOSED.iter().position(|(_, choice)| *choice == shown.closed).unwrap_or(0);
        let names: [Label<'_>; 3] = CLOSED.map(|(name, _)| name.into());
        let wide = ui.available_width().min(LIST + longer(ui, &names));
        if let Some((_, choice)) = pick(ui, "App Closed", now, &names, wide).and_then(|at| CLOSED.get(at)) {
            agents::post(&ctx, Change::Closed(*choice));
        }
    });
    if let Some(problem) = &shown.problem {
        ui.horizontal_top(|ui| {
            ui.allocate_exact_size(vec2(NAMES, size::control()), Sense::hover());
            ui.add(egui::Label::new(RichText::new(told(problem)).size(size::WORDS).color(Look::of(ui).bad)).wrap());
        });
    }
}

/// The folder in a frame, from the home folder on; the whole path under the pointer.
fn folder(ui: &mut Ui, shown: &Shown, wide: f32) {
    let look = Look::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(wide, size::control()), Sense::hover());
    let name: Label<'_> = shown.folder.as_deref().map_or_else(|| "None".into(), |folder| own(short(folder)));
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, fill!("Folder {name}", name).shown()));
    ui.painter().rect_stroke(rect, CornerRadius::from(size::RADIUS), look.rule(), StrokeKind::Inside);
    let mark = pos2(rect.left() + gap::s() + size::ICON / 2.0, rect.center().y);
    let way = Way::of(rect);
    icons::paint(ui.painter(), way.pos(mark), "folder", size::ICON, look.icon);
    let room = egui::Rect::from_min_max(pos2(mark.x + size::ICON / 2.0 + gap::s(), rect.top()), pos2(rect.right() - gap::s(), rect.bottom()));
    words(ui, way.rect(room), name, look.text);
    if let Some(path) = &shown.folder {
        response.on_hover_text(path.display().to_string());
    }
}

/// `Documents › Fonts` for a folder under the home folder, else the whole path.
fn short(path: &Path) -> String {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let under = home.and_then(|home| path.strip_prefix(home).ok()).filter(|rest| !rest.as_os_str().is_empty());
    match under {
        Some(rest) => rest.iter().map(|part| part.to_string_lossy()).collect::<Vec<_>>().join(" › "),
        None => path.display().to_string(),
    }
}
