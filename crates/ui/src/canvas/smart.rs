//! Smart components on the canvas: the handles of the selected ones and the sizes their box knobs set
//! (`smart.handlesFromPropertyAnchors`, `smart.widthHeightFollowBoundingBox`).
//!
//! A handle is the anchor of a smart glyph's property, by the property's exact name, when it lies elsewhere at the two
//! ends of the property's range. [`SmartCache`] resolves handles and sizes (`glyphcraft_components::describe`, also
//! behind the `smart.describe` query) once per document revision and selection;
//! the Select tool gets them in its scene (`tools::apply`), and [`paint`] draws the handles as grey dots. Smart values
//! are set on the foreground, so the background's components have neither. A locked component has no handles.

use std::collections::BTreeSet;

use egui::Shape as Paint;
use glyphcraft_engine::Session;
pub use glyphcraft_engine::components::describe::any_smart;
use glyphcraft_engine::components::describe::{smart_handles, smart_sizes};
use glyphcraft_engine::model::LayerSide;
use glyphcraft_tools::{Selection, SmartHandle, SmartSize};

use super::layers::PaintCx;
use super::paint::screen;
use super::tools::tokens::ToolTokens;
use super::tools::{Target, active_layer, target};
use crate::app::ViewState;

/// What the handles and sizes were resolved from.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    doc: Option<(u64, u64)>,
    target: Target,
    shapes: BTreeSet<usize>,
    /// One component is selected and nothing else: the only selection whose box knobs set sizes.
    alone: bool,
}

/// The handles and sizes of the selected smart components, kept while what they come from stays the same.
#[derive(Clone, Debug, Default)]
pub struct SmartCache {
    key: Option<Key>,
    pub handles: Vec<SmartHandle>,
    pub sizes: Vec<SmartSize>,
}

impl SmartCache {
    /// Brings the handles and sizes up to date with the edited layer and `selection`.
    pub fn update(&mut self, session: &Session, view: &ViewState, selection: &Selection) {
        let key = match target(session, view) {
            Some(target) if target.side == LayerSide::Foreground && !selection.shapes.is_empty() => {
                Key { doc: session.active().map(|d| (d.id, d.revision)), target, shapes: selection.shapes.clone(), alone: selection.len() == 1 }
            }
            _ => {
                *self = SmartCache::default();
                return;
            }
        };
        if self.key.as_ref() == Some(&key) {
            return;
        }
        (self.handles, self.sizes) = match session.font() {
            Ok(font) => match active_layer(font, view) {
                Some(layer) => (smart_handles(font, layer, &key.shapes), if key.alone { smart_sizes(font, layer, &key.shapes) } else { Vec::new() }),
                None => Default::default(),
            },
            Err(_) => Default::default(),
        };
        self.key = Some(key);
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
