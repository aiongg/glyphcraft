//! 24.1 No font open: what a window shows until it has a font. New, Open and the fonts opened last, with a picture and when.

use craft::ui::primitives::{ThumbnailOptions, Thumbnails};
use craft::ui::shell::{StartAction, StartPlace, StartScreen};
use craft::ui::style::DataColor;
use egui::{RichText, Ui};
use glyphcraft_kit::engine::settings::MAX_RECENT_DOCUMENTS;
use glyphcraft_kit::{Look, gap, json, size, told};

use crate::app::App;
use crate::dock::{said, under_way};
use crate::recent::{self, Pictures, SHAPE};

/// How much larger than usual a card is: the name of a font file is long.
const CARD: f32 = 1.6;

pub fn show(ui: &mut Ui, app: &mut App) {
    let look = Look::of(ui);
    let full = ui.max_rect();
    let thumbnails = Thumbnails::in_context(ui.ctx(), "glyphcraft.recent", ThumbnailOptions::new());
    let files = app.recent.files.clone();
    let pictures = Pictures::new(&look, &app.recent);
    let fault = Some(&app.window.say).filter(|say| **say != app.openings.stopped).cloned().unwrap_or_default();
    let shown = StartScreen::column_with_recent_views(&mut app.recent.view, &files)
        .title("GlyphCraft")
        .new_label("New Font")
        .open_label("Open…")
        .recent_title("Recent Fonts")
        .max_recent(MAX_RECENT_DOCUMENTS)
        .now(recent::now())
        .picture_aspect(SHAPE.0, SHAPE.1)
        .card_zoom(CARD)
        .page_paper(DataColor::new(look.paper))
        .thumbnails(&thumbnails, &pictures)
        .section(StartPlace::BeforeRecent, |ui, _| {
            if !fault.is_empty() {
                ui.vertical_centered(|ui| ui.label(RichText::new(told(&fault)).size(size::WORDS).color(look.bad)));
            }
        })
        .show(ui);
    for action in shown.actions {
        match action {
            StartAction::New => app.run_row("file.new"),
            StartAction::Open => app.run_row("file.open"),
            StartAction::OpenRecent(path) => app.open_recent(&path),
            StartAction::RemoveRecent(path) => app.recent.remove(&mut app.session, &path),
            StartAction::ClearRecent => app.clear_recent(),
            StartAction::RevealRecent(path) => {
                if let Err(e) = craft::platform::open::reveal(&path) {
                    app.window.say = e;
                }
            }
            _ => {}
        }
    }
    let mut foot = full;
    if let Some(shown) = app.opening_shown(app.window.id) {
        let (stop, top) = under_way(ui, full, &shown);
        // What was said before stands above it.
        foot.max.y = top + size::foot() + gap::m() - gap::s();
        if stop {
            app.stop_opening(app.window.id);
        }
    }
    if app.window.say == app.openings.stopped {
        said(ui, foot, &mut app.window.say, None);
    }
}

impl App {
    pub(crate) fn open_recent(&mut self, path: &std::path::Path) {
        self.file_command(self.whose(), "file.open", json!({ "path": path }));
    }

    pub(crate) fn clear_recent(&mut self) {
        if let Err(e) = self.session.execute("file.openRecent", &json!({ "clear": true })) {
            self.window.say = e.to_string();
        }
    }
}
