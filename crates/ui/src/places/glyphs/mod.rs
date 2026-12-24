//! Glyphs: today's glyph grid in the new frame, not redesigned (`docs/ui-places.md`).

use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Key, Response, Ui};
use serde_json::json;

use super::kit;
use super::tokens::gap;
use super::{Parts, Place, PlaceCx, PlaceDef, Press};
use crate::app::{GlyphCraftApp, Msg};
use crate::panels::font_view;

craft::ui::words! {
    /// The words of Glyphs.
    pub struct GlyphsWords {
        /// The place's name in the bar.
        title: "glyphcraftGlyphs.title" = "Glyphs";
    }
}

pub const DEF: PlaceDef = PlaceDef {
    id: "glyphs",
    title: |ui| Env::of(ui).words::<GlyphsWords>().title.as_str().to_string(),
    key: Some(Key::G),
    group: None,
    shows: |_| true,
    make: || Box::new(Glyphs::default()),
};

#[derive(Default)]
pub struct Glyphs {
    /// The grid was in front in the last pass: when it no longer is, the person opened a letter.
    showed: bool,
    /// The selected letter last seen.
    selected: Option<Arc<str>>,
    /// The master the grid was last told to draw.
    master: Option<String>,
}

impl Place for Glyphs {
    fn parts(&self, _: &PlaceCx<'_>) -> Parts {
        Parts { options: false, left: true, right: false, weights: false }
    }

    fn left(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let GlyphCraftApp { models, sent, .. } = cx.old_window();
        let inside = ui.max_rect().shrink2(egui::vec2(gap::S, gap::S));
        kit::part(ui, inside, "sidebar", egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(gap::S, gap::S);
            font_view::sidebar::show(ui, font_view::sidebar::Props { model: &models.sidebar, inspector: &models.inspector, sent });
        });
    }

    fn middle(&mut self, ui: &mut Ui, _: &Response, cx: &mut PlaceCx<'_>) {
        let active = cx.active;
        let master = cx.view.weight().and_then(|w| w.nearest()).map(str::to_string);
        let app = cx.old_window();
        // The cells draw the held weight, or the drawing nearest to it.
        if master.is_some() && self.master != master {
            if let Some(id) = &master {
                app.sent.push(Msg::Shell(CommandRef::with_params("view.selectMaster", json!({ "master": id }))));
            }
            self.master = master;
        }
        let shows = app.view.tabs.font_view_shows();
        if !shows && std::mem::take(&mut self.showed) {
            // The grid opened a letter: that is Draw's.
            let name = app.view.glyph.clone();
            if let Some(name) = name {
                cx.go(super::draw::DEF.id, json!({ "glyph": name }));
                return;
            }
        } else if !shows && active {
            app.sent.push(Msg::Shell(CommandRef::new("fontView.show")));
        }
        self.showed = shows;
        let lead: Option<Arc<str>> = app.view.font_view.selected.last().map(|n| n.as_str().into());
        let GlyphCraftApp { models, sent, .. } = app;
        font_view::show(ui, font_view::Props { model: &models.font_view, images: &models.cell_images, sent });
        if lead.is_some() && lead != self.selected {
            self.selected.clone_from(&lead);
            if let Some(name) = lead {
                cx.hold(&name);
            }
        }
    }

    fn key(&mut self, _: &Ui, press: Press, _: &mut PlaceCx<'_>) -> bool {
        // The grid has its own arrows and Return.
        !matches!(press.key, Key::D | Key::S | Key::K | Key::Backslash) && !press.mods.command
    }

    fn open(&mut self, _: &serde_json::Value, _: &mut PlaceCx<'_>) {
        self.showed = false;
        self.master = None;
    }

    fn uses_old_models(&self) -> bool {
        true
    }
}
