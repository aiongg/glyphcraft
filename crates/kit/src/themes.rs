//! 12.2.12 The themes the window can be drawn in, as the Settings page shows them, and what the page asks for. The shell
//! keeps the library and the choice (`shell/themes`); it puts [`Themes`] where [`Themes::of`] finds it and takes what
//! [`ask`] left.

use std::sync::Arc;

use egui::{Color32, Context, Id};

use crate::look::Look;

/// One theme: its colors in light and in dark, `None` for a side it doesn't have.
#[derive(Clone, Debug)]
pub struct Tile {
    pub id: String,
    pub name: String,
    pub light: Option<Look>,
    pub dark: Option<Look>,
    /// It was added from a file, so it can be removed.
    pub added: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Themes {
    /// The app's own theme first.
    pub tiles: Arc<Vec<Tile>>,
    /// The chosen theme for light and for dark, by id.
    pub light: String,
    pub dark: String,
    /// A choice counts in all Craft apps.
    pub all_apps: bool,
    /// Whether the app's own theme is the one the window is drawn in, and the accent the theme it is drawn in has.
    pub own: bool,
    pub accent: Color32,
}

#[derive(Clone, Debug)]
pub enum ThemeAsk {
    Pick { id: String, dark: bool },
    Add,
    Remove(String),
    AllApps(bool),
}

fn shown_id() -> Id {
    Id::unique("themes of the window")
}

fn asked_id() -> Id {
    Id::unique("asked of the themes")
}

impl Themes {
    pub fn of(ctx: &Context) -> Themes {
        ctx.data(|data| data.get_temp(shown_id())).unwrap_or_default()
    }

    pub fn show_in(self, ctx: &Context) {
        ctx.data_mut(|data| data.insert_temp(shown_id(), self));
    }

    /// The colors of the chosen theme for light and for dark.
    pub fn chosen(&self) -> (Option<Look>, Option<Look>) {
        let tile = |id: &str| self.tiles.iter().find(|tile| tile.id == id);
        (tile(&self.light).and_then(|tile| tile.light), tile(&self.dark).and_then(|tile| tile.dark))
    }
}

pub fn ask(ctx: &Context, ask: ThemeAsk) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<ThemeAsk>>(asked_id()).push(ask));
    ctx.request_repaint();
}

/// What was asked since the last call.
pub fn take_asked(ctx: &Context) -> Vec<ThemeAsk> {
    ctx.data_mut(|data| data.remove_temp(asked_id())).unwrap_or_default()
}
