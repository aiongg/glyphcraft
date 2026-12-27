//! 23.7.2 Report Crash: after Recover Work at the next start. The report is shown and can be copied; the app sends nothing.

use craft::ui::sections::{DialogRole, FooterButton};
use egui::{Label, RichText, ScrollArea, Ui};
use glyphcraft_kit::engine::crash::Report;
use glyphcraft_kit::{Look, gap, size};

use crate::app::App;
use crate::asking::{Given, dialog, paragraph};

/// The most of a report that is shown and copied, in characters.
const MOST: usize = 3000;
const HIGH: f32 = 220.0;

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

pub fn show(ui: &mut Ui, app: &mut App) {
    let Some(report) = app.session.crash_pending().into_iter().next() else {
        app.services.crashed = false;
        return;
    };
    let text = words(&report);
    let buttons = vec![FooterButton::new("Delete Report", DialogRole::Other), FooterButton::new("Copy Report", DialogRole::Other)];
    let given = dialog(ui, "Report Crash", buttons, |ui| {
        paragraph(ui, "The app crashed the last time. This is the report:");
        ui.add_space(gap::S);
        ScrollArea::vertical().id_salt("report").max_height(HIGH).auto_shrink([false, true]).show(ui, |ui| {
            ui.add(Label::new(RichText::new(&text).monospace().size(size::SMALL).color(Look::of(ui).quiet)).wrap());
        });
        ui.add_space(gap::S);
        paragraph(ui, "The app sends nothing. The report stays on this computer until you delete it.");
    });
    let discard = match given {
        Given::Nothing => return,
        Given::Closed => false,
        Given::Button(0) => true,
        Given::Button(_) => {
            app.ctx.copy_text(text);
            return;
        }
    };
    // One answer for all: the newest report says the most.
    if let Err(e) = app.session.crash_answer(None, discard) {
        app.window.say = format!("The report could not be removed: {e}");
    }
    app.services.crashed = false;
}
