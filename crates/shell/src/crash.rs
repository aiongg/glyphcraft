//! 23.7.2 Report Crash: after Recover Work at the next start. The report goes nowhere by itself: Send Report opens the page
//! of the project where a person writes about a fault, with the text shown here in it, and they send it there.

use craft::ui::sections::{DialogRole, FooterButton};
use egui::{Label, OpenUrl, RichText, ScrollArea, Ui};
use glyphcraft_kit::engine::crash::Report;
use glyphcraft_kit::{Look, gap, size};

use crate::app::App;
use crate::asking::{Given, dialog, paragraph};

/// The most of a report that is sent, in characters: a page's address can hold no more.
const MOST: usize = 3000;
const HIGH: f32 = 220.0;

/// The report as it is shown and sent. The name of the person's own folder is left out of it.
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

/// `text` for the address of a page.
fn escaped(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let Some(report) = app.session.crash_pending().into_iter().next() else {
        app.services.crashed = false;
        return;
    };
    let text = words(&report);
    let buttons = vec![FooterButton::new("No", DialogRole::Other), FooterButton::new("Send Report", DialogRole::Other)];
    let given = dialog(ui, "Report Crash", buttons, |ui| {
        paragraph(ui, "The app ended by a fault the last time. This is what it noted:");
        ui.add_space(gap::S);
        ScrollArea::vertical().id_salt("report").max_height(HIGH).auto_shrink([false, true]).show(ui, |ui| {
            ui.add(Label::new(RichText::new(&text).monospace().size(size::SMALL).color(Look::of(ui).quiet)).wrap());
        });
        ui.add_space(gap::S);
        paragraph(
            ui,
            "Send Report opens a page in your browser with this text. Nothing is sent before you send it there, and you can change it. The page is public.",
        );
    });
    let discard = match given {
        Given::Nothing => return,
        Given::Closed => false,
        Given::Button(0) => true,
        Given::Button(_) => {
            let title = format!("Crash: {}", report.message.lines().next().unwrap_or_default().chars().take(80).collect::<String>());
            let page =
                format!("{}/issues/new?title={}&body={}", env!("CARGO_PKG_REPOSITORY"), escaped(&title), escaped(&format!("```\n{text}\n```")));
            app.ctx.open_url(OpenUrl::new_tab(page));
            true
        }
    };
    // One answer for all: the newest report says the most.
    if let Err(e) = app.session.crash_answer(None, discard) {
        app.window.say = format!("The report could not be removed: {e}");
    }
    app.services.crashed = false;
}
