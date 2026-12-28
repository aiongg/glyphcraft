//! 23.7.2 Report Crash: after Recover Work at the next start. The report is shown and can be copied, and the page where a
//! person writes about a fault can be opened. The app sends nothing, and the address of that page holds nothing of the report.

use egui::{Context, Label, OpenUrl, RichText, ScrollArea, Ui};
use glyphcraft_kit::dialog::{Button, Dialog, Given, Role};
use glyphcraft_kit::engine::crash::{self, Report};
use glyphcraft_kit::{Look, gap, size};

use crate::app::App;
use crate::asking::{WIDTH, dialog, paragraph};

/// The most of a report that is shown and copied, in characters.
const MOST: usize = 3000;
const HIGH: f32 = 220.0;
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
        text = text.replace(&home, "~");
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
    let copied = app.services.copied;
    let buttons = ["Delete Report", "Copy Report", "Open Issue Page"].map(|label| Button::new(label, Role::Other)).to_vec();
    let given = dialog(ui, &Dialog::new("crash", "Report Crash", WIDTH, buttons), |ui| {
        paragraph(ui, "The app had a fault the last time it ran. This is the report:");
        ui.add_space(gap::S);
        ScrollArea::vertical().id_salt("report").max_height(HIGH).auto_shrink([false, true]).show(ui, |ui| {
            ui.add(Label::new(RichText::new(&text).monospace().size(size::SMALL).color(Look::of(ui).quiet)).wrap());
        });
        ui.add_space(gap::S);
        paragraph(
            ui,
            if copied {
                "The report is copied. To tell us, open the issue page and paste it there."
            } else {
                "The app sends nothing. To tell us, copy the report and paste it into a new issue on GitHub."
            },
        );
        ui.add_space(gap::S);
        paragraph(ui, "Issues are public, and the report can contain the name of a file or font.");
    });
    let discard = match given {
        Given::Nothing => return,
        Given::Closed => false,
        Given::Button(0) => true,
        Given::Button(1) => {
            app.ctx.copy_text(text);
            app.services.copied = true;
            return;
        }
        Given::Button(_) => {
            app.ctx.open_url(OpenUrl::new_tab(ISSUE));
            return;
        }
    };
    // One answer for all: the newest report says the most.
    if let Err(e) = app.session.crash_answer(None, discard) {
        app.window.say = format!("The report could not be removed: {e}");
    }
    app.services.crashed = false;
}
