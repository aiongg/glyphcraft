//! 23.7.2 Report Crash: after Recover Work at the next start. The report is shown and can be copied, and the page where a
//! person writes about a fault can be opened. The app sends nothing, and the address of that page holds nothing of the report.

use egui::{Context, Label, OpenUrl, RichText, Sense, Ui, vec2};
use glyphcraft_kit::dialog::{Button, Dialog, Given, Role};
use glyphcraft_kit::engine::crash::{self, Report};
use glyphcraft_kit::{Look, gap, icons, size, t};
use glyphcraft_widgets::blocks::report_text;

use crate::app::App;
use crate::asking::dialog;

/// The most of a report that is shown and copied, in characters.
const MOST: usize = 3000;
const HIGH: f32 = 220.0;
const WIDE: f32 = 440.0;
/// The empty page for a new issue of the project.
const ISSUE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new");

/// The report as it is shown and copied. The name of the person's own folder is left out of it.
fn words(report: &Report) -> String {
    let mut text = format!("Version {}, {}\n{}\n", report.version, report.os, report.message);
    if !report.context.is_empty() {
        text.push_str(&format!("While running {}\n", report.context));
    }
    for part in [&report.location, &report.backtrace].into_iter().flatten() {
        text.push_str(part);
        text.push('\n');
    }
    if let Some(home) = std::env::home_dir().map(|home| home.to_string_lossy().into_owned()).filter(|home| home.len() > 1) {
        // A message that quotes a path has its backslashes twice.
        text = text.replace(&home.replace('\\', "\\\\"), "~").replace(&home, "~");
    }
    text.chars().take(MOST).collect()
}

/// What the window says once a report was copied from it.
pub const COPIED: &str = "The report is copied.";

/// Copies the report of the fault `name` just had. The next start doesn't ask about it again.
pub fn copy(ctx: &Context, name: &str, message: &str) {
    let folder = crash::folder();
    let written = folder.as_deref().and_then(|dir| crash::list(dir).into_iter().find(|report| report.context == name && report.message == message));
    ctx.copy_text(words(written.as_ref().unwrap_or(&Report::new(name, message, None, None))));
    if let (Some(dir), Some(report)) = (folder, written)
        && let Err(e) = crash::remove(&dir, &report.key)
    {
        log::warn!("the report {} stays: {e}", report.key);
    }
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let Some(report) = app.session.crash_pending().into_iter().next() else {
        app.services.crashed = false;
        return;
    };
    let text = words(&report);
    let buttons = vec![Button::new("Don’t Report", Role::Other), Button::action("Copy and Open GitHub")];
    let given = dialog(ui, &Dialog::new("crash", "Report Crash", WIDE, buttons), |ui| {
        report_text(ui, &text, HIGH);
        public(ui);
    });
    let discard = match given {
        Given::Nothing => return,
        Given::Closed => false,
        Given::Button(at) => {
            if at == 1 {
                app.ctx.copy_text(text);
                app.ctx.open_url(OpenUrl::new_tab(ISSUE));
            }
            true
        }
    };
    // One answer for all: the newest report says the most.
    if let Err(e) = app.session.crash_answer(None, discard) {
        app.window.say = format!("The report could not be removed: {e}");
    }
    app.services.crashed = false;
}

/// That what is written there is read by everybody.
fn public(ui: &mut Ui) {
    let quiet = Look::of(ui).quiet;
    ui.horizontal(|ui| {
        let (place, _) = ui.allocate_exact_size(vec2(size::ICON, size::ICON), Sense::hover());
        icons::paint(ui.painter(), place.center(), "globe", size::ICON, quiet);
        ui.add_space(gap::xs());
        ui.add(Label::new(RichText::new(t("Public on GitHub")).size(size::WORDS).color(quiet)));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_does_not_name_the_persons_folder() {
        let Some(home) = std::env::home_dir().map(|home| home.to_string_lossy().into_owned()).filter(|home| home.len() > 1) else { return };
        let message = format!("{home}/a.glyphcraft, {home:?}");
        let report = Report::new("file.save", &message, Some(format!("{home}/x.rs:1")), None);
        assert!(!words(&report).contains(home.trim_start_matches('/')));
    }
}
