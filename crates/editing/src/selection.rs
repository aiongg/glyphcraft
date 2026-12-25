//! The targets a command gets from a selection ([`selection_targets`], defined in the engine) and the upkeep that keeps
//! a selection valid (`docs/spec/03a` § 6; decision 0004: commands take explicit targets).

use glyphcraft_engine::Session;
pub use glyphcraft_engine::selection_targets::{
    LayerParam, layer_param, selected_extra_nodes, selected_paths, selected_segments, selection_targets, takes_param,
};
use glyphcraft_tools::{Scene, Selection};

use crate::target::{EditTarget, SceneOptions, Target, resolve, scene};

/// Drops from `selection` and `focus` the addresses `scene` no longer has: after an edit, undo or redo.
pub fn retain_valid(scene: &Scene, selection: &mut Selection, focus: &mut Option<Vec<usize>>) {
    selection.retain_valid(scene);
    if let Some(focus) = focus.as_mut() {
        focus.retain(|&shape| scene.path(shape).is_some());
    }
}

/// Drops from `selection` what `scene` does not draw, with only the paths in `focus` showing their nodes.
pub fn retain_shown(scene: &mut Scene, selection: &mut Selection, focus: Option<&Vec<usize>>) {
    scene.focus = focus.cloned();
    selection.retain_shown(scene);
}

/// The active document and its revision: what a selection is checked against.
pub fn revision(session: &Session) -> Option<(u64, u64)> {
    session.active().map(|d| (d.id, d.revision))
}

/// Said when what a tool had drawn cannot be added, since the document it was drawn in no longer shows.
pub const NOT_ADDED: &str = "What the tool had drawn was not added: its font no longer shows";

/// A selection with what it belongs to, kept valid as the document and the edit target change.
#[derive(Clone, Debug, Default)]
pub struct KeptSelection {
    pub selection: Selection,
    /// The glyph, layer and side the selection belongs to.
    target: Option<Target>,
    /// The document revision the selection was last checked against.
    checked: Option<(u64, u64)>,
    /// What the scene showed at that check.
    shown: Option<SceneOptions>,
}

/// What a selection held when its target changed ([`KeptSelection::sync`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    /// The target the selection belonged to.
    pub target: Option<Target>,
    pub selection: Selection,
}

impl KeptSelection {
    /// The glyph, layer and side the selection belongs to; `None` before the first [`KeptSelection::sync`].
    pub fn target(&self) -> Option<&Target> {
        self.target.as_ref()
    }

    /// Makes the next [`KeptSelection::sync`] check the selection again: it was replaced by one nothing has checked.
    pub fn recheck(&mut self) {
        self.shown = None;
    }

    /// The document the selection was last checked in.
    pub fn document(&self) -> Option<u64> {
        self.checked.map(|(document, _)| document)
    }

    /// Brings the selection in line with `session` and `edit`. When `edit` resolves to another glyph, layer or side,
    /// the selection and `edit`'s focus are emptied and what the selection held is returned.
    /// When the active document's revision changed since the last call (an edit, undo or redo), the addresses that no
    /// longer resolve are dropped from the selection and the focus. What `options` hides leaves the selection too.
    pub fn sync(&mut self, session: &Session, edit: &mut EditTarget, options: SceneOptions) -> Option<Left> {
        let now = session.font().ok().and_then(|font| resolve(font, edit));
        let mut left = None;
        if now != self.target {
            let target = std::mem::replace(&mut self.target, now);
            left = Some(Left { target, selection: std::mem::take(&mut self.selection) });
            edit.focus = None;
        }
        let revision = revision(session);
        if revision != self.checked || self.shown != Some(options) {
            self.checked = revision;
            self.shown = Some(options);
            // The focus limits what the scene shows, not what exists: check against the unfocused scene.
            let mut focus = edit.focus.take();
            if let Ok(font) = session.font()
                && let Some(mut scene) = scene(font, session.glyph_data().ok().as_deref(), edit, options)
            {
                retain_valid(&scene, &mut self.selection, &mut focus);
                retain_shown(&mut scene, &mut self.selection, focus.as_ref());
            }
            edit.focus = focus;
        }
        left
    }
}
