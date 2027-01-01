//! The shape whose row the pointer is on in Layers, which the canvas marks.

use egui::{Context, Id};
use glyphcraft_engine::model::LayerSide;

#[derive(Clone, Debug, PartialEq)]
pub struct Pointed {
    pub glyph: String,
    pub layer: String,
    pub side: LayerSide,
    /// The place of the shape in its drawing.
    pub shape: usize,
}

fn key() -> Id {
    Id::unique("glyphcraft.pointed")
}

/// Said in every frame by who shows the rows.
pub fn set(ctx: &Context, now: Option<Pointed>) {
    let frame = ctx.cumulative_frame_nr();
    let before = ctx.data_mut(|data| {
        let before = data.get_temp::<(u64, Option<Pointed>)>(key());
        data.insert_temp(key(), (frame, now.clone()));
        before.and_then(|(_, pointed)| pointed)
    });
    if before != now {
        ctx.request_repaint();
    }
}

/// `None` once nobody says it any more, as when the panel was closed.
pub fn get(ctx: &Context) -> Option<Pointed> {
    let (frame, pointed) = ctx.data(|data| data.get_temp::<(u64, Option<Pointed>)>(key()))?;
    pointed.filter(|_| frame.saturating_add(1) >= ctx.cumulative_frame_nr())
}
