//! The page Files: what opens without a font, how an opened font is taken, and where ttfautohint is.

use std::path::Path;

use egui::{CornerRadius, Rect, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use glyphcraft_kit::controls::{button, icon_button, longer, words};
use glyphcraft_kit::{Cx, FilePick, Label, Look, Value, Way, fill, gap, icons, json, own, size};

use super::{row, set, setting, switch, text};

const AUTOHINT: &str = "export.ttfAutohintBinary";
/// The widest the program's frame is, and the room of Choose… in English and the space before it.
const PROGRAM: f32 = 400.0;
const CHOOSE: f32 = 100.0;

pub fn show(ui: &mut Ui, cx: &Cx<'_>, all: &[Value]) {
    ui.spacing_mut().item_spacing = vec2(10.0, gap::m());
    row(ui, "No font open", size::control(), |ui| switch(ui, cx, all, "Show Start Window", "start.showAtLaunch"));
    row(ui, "Opened fonts", size::control(), |ui| {
        switch(ui, cx, all, "Keep Components in Place", "user.disableAutomaticAlignmentForImportedFiles");
    });
    row(ui, own("ttfautohint"), size::control(), |ui| {
        let path = setting(all, AUTOHINT).map_or("", |one| text(one, "value")).trim();
        let choose = CHOOSE + longer(ui, &["Choose…".into()]);
        program(ui, path, (ui.available_width() - choose - size::control()).min(PROGRAM));
        if button(ui, "Choose…") {
            let pick = FilePick { saves: false, title: "ttfautohint".to_owned(), kinds: Vec::new(), name: None };
            cx.pick_files(pick, |cx, paths| {
                if let Some(path) = paths.first() {
                    set(cx, AUTOHINT, json!(path.to_string_lossy()));
                }
            });
        }
        // Back to none, also from a program that is not there.
        if !path.is_empty() && icon_button(ui, "reset", "Reset ttfautohint", true) {
            set(cx, AUTOHINT, Value::Null);
        }
    });
}

/// The program in a frame, folder by folder, with the yellow sign where it can't be run.
fn program(ui: &mut Ui, path: &str, wide: f32) {
    let look = Look::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(wide, size::control()), Sense::hover());
    let name: Label<'_> = if path.is_empty() { "None".into() } else { own(folders(Path::new(path))) };
    let wrong = !path.is_empty() && !runs(Path::new(path));
    let said = if wrong { fill!("ttfautohint can't be run, {name}", name) } else { fill!("ttfautohint {name}", name) };
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, said.shown()));
    ui.painter().rect_stroke(rect, CornerRadius::from(size::RADIUS), look.rule(), StrokeKind::Inside);
    let mark = pos2(rect.left() + gap::s() + size::ICON / 2.0, rect.center().y);
    let way = Way::of(rect);
    icons::paint(ui.painter(), way.pos(mark), "code", size::ICON, look.icon);
    let mut right = rect.right() - gap::s();
    if wrong {
        icons::paint(ui.painter(), way.pos(pos2(right - size::ICON / 2.0, rect.center().y)), "warning", size::ICON, look.warn);
        right -= size::ICON + gap::s();
    }
    let room = Rect::from_min_max(pos2(mark.x + size::ICON / 2.0 + gap::s(), rect.top()), pos2(right, rect.bottom()));
    words(ui, way.rect(room), name, look.text);
    if !path.is_empty() {
        response.on_hover_text(path);
    }
}

/// `usr › local › bin › ttfautohint`, from the home folder on for a file under it.
fn folders(path: &Path) -> String {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let under = home.and_then(|home| path.strip_prefix(home).ok()).filter(|rest| !rest.as_os_str().is_empty());
    let parts = under.unwrap_or(path).components().filter(|part| !matches!(part, std::path::Component::RootDir));
    parts.map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join(" › ")
}

/// Whether there is a file at `path` that the computer runs.
fn runs(path: &Path) -> bool {
    let Ok(facts) = std::fs::metadata(path) else { return false };
    #[cfg(unix)]
    let allowed = std::os::unix::fs::PermissionsExt::mode(&facts.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let allowed = true;
    facts.is_file() && allowed
}
