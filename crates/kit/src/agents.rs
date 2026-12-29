//! What the page AI Agents and the window say to each other: the page shows [`Shown`] and posts a [`Change`], which the
//! window carries out before its next frame. Both stand in egui's memory, as the page knows nothing of the window.

use std::path::PathBuf;

use egui::{Context, Id};

/// What a command line tool does while the app is closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    Start,
    Headless,
    Error,
}

/// What agents may do, as the window knows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub on: bool,
    /// The ArtCraft Launcher has the switch.
    pub launcher_decides: bool,
    /// The folder agents save to; `None` while there is none.
    pub folder: Option<PathBuf>,
    pub closed: Closed,
    /// Why agents can't connect, or what could not be done.
    pub problem: Option<String>,
}

/// A change the person made on the page.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Allow(bool),
    /// The folder agents open from and save to.
    Folder(PathBuf),
    Closed(Closed),
}

fn shown_key() -> Id {
    Id::unique("glyphcraft.agents.shown")
}

fn changes_key() -> Id {
    Id::unique("glyphcraft.agents.changes")
}

pub fn show(ctx: &Context, shown: Shown) {
    ctx.data_mut(|data| data.insert_temp(shown_key(), shown));
}

pub fn shown(ctx: &Context) -> Option<Shown> {
    ctx.data(|data| data.get_temp(shown_key()))
}

pub fn post(ctx: &Context, change: Change) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Vec<Change>>(changes_key()).push(change));
    ctx.request_repaint();
}

/// The changes posted since the last call.
pub fn take(ctx: &Context) -> Vec<Change> {
    ctx.data_mut(|data| data.remove_temp::<Vec<Change>>(changes_key())).unwrap_or_default()
}
