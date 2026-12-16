//! Smart components on the canvas: the handles of the selected ones and the sizes their box knobs set
//! (`smart.handlesFromPropertyAnchors`, `smart.widthHeightFollowBoundingBox`).
//!
//! A handle is the anchor of a smart glyph's property, by the property's exact name, when it lies elsewhere at the two
//! ends of the property's range. [`SmartCache`] (in `glyphcraft_editing`) resolves them; the Select tool gets them in
//! its scene (`tools::apply`), and [`paint`] draws the handles as grey dots.

use egui::Shape as Paint;
use glyphcraft_editing::SmartCache;
use glyphcraft_engine::Session;
pub use glyphcraft_engine::components::describe::any_smart;
use glyphcraft_tools::Selection;

use super::layers::PaintCx;
use super::paint::screen;
use super::tools::edit_target;
use super::tools::tokens::ToolTokens;
use crate::app::ViewState;

/// Brings `cache` up to date with the edited layer and `selection`.
pub fn update(cache: &mut SmartCache, session: &Session, view: &ViewState, selection: &Selection) {
    match session.font() {
        Ok(font) => cache.update(session, &edit_target(font, view, None), selection),
        Err(_) => *cache = SmartCache::default(),
    }
}

/// The paint layer of the smart handles.
pub fn paint(cx: &PaintCx<'_>) {
    cx.painter.extend(shapes(cx));
}

pub fn shapes(cx: &PaintCx<'_>) -> Vec<Paint> {
    let color = ToolTokens::standard().smart_handle;
    let radius = cx.tokens.anchor_size / 2.0;
    cx.tools.marks.handles.iter().filter_map(|p| screen(cx, [p.x, p.y])).map(|at| Paint::circle_filled(at, radius, color)).collect()
}
