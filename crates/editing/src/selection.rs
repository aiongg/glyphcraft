//! The targets a command gets from a selection ([`selection_targets`], defined in the engine) and the upkeep that keeps
//! a selection valid (`docs/spec/03a` § 6; decision 0004: commands take explicit targets).

use glyphcraft_engine::Session;
use glyphcraft_engine::model::Font;
pub use glyphcraft_engine::selection_targets::{
    LayerParam, layer_param, selected_extra_nodes, selected_paths, selected_segments, selection_targets, takes_param,
};
use glyphcraft_tools::{Scene, Selection};
use serde_json::Value;

use crate::past::{Live, Past};
use crate::target::{EditTarget, SceneOptions, Target, resolve_active, scene};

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

/// The `selection` in a command's reply, when it is of `target`. A reply names no layer when the command was given none
/// and worked on the first master's. The reply of a batch has those of its steps: when one alone is of `target`, it is
/// that; of several each names a part only.
pub fn returned_selection(font: &Font, reply: &Value, target: &Target) -> Option<Selection> {
    let Some(selection) = reply.get("selection") else {
        let mut own = reply.get("results")?.as_array()?.iter().filter_map(|step| own_selection(font, step.get("selection")?, target));
        return own.next().filter(|_| own.next().is_none());
    };
    own_selection(font, selection, target)
}

fn own_selection(font: &Font, selection: &Value, target: &Target) -> Option<Selection> {
    let named = |key: &str| selection.get(key).and_then(Value::as_str);
    let same = named("glyph") == Some(target.glyph.as_str())
        && named("side").unwrap_or("foreground") == target.side.as_str()
        && named("layer").or_else(|| font.masters.first().map(|master| master.id.as_str())) == Some(target.layer.as_str());
    if same { Selection::from_reply(selection).ok() } else { None }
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
    /// The document, glyph, layer and side the selection belongs to.
    target: Option<Target>,
    /// The document revision the selection was last checked against.
    checked: Option<(u64, u64)>,
    /// What the scene showed at that check.
    shown: Option<SceneOptions>,
    /// What was selected around the undo steps.
    past: Past,
}

/// What a selection held when its target changed ([`KeptSelection::sync`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    /// The target the selection belonged to.
    pub target: Option<Target>,
    pub selection: Selection,
}

impl KeptSelection {
    /// The document, glyph, layer and side the selection belongs to; `None` before the first [`KeptSelection::sync`].
    pub fn target(&self) -> Option<&Target> {
        self.target.as_ref()
    }

    /// Makes the next [`KeptSelection::sync`] check the selection again: it was replaced by one nothing has checked.
    pub fn recheck(&mut self) {
        self.shown = None;
    }

    /// Brings the selection in line with `session` and `edit`. When `edit` resolves to another document, glyph, layer or side,
    /// the selection and `edit`'s focus are emptied and what the selection held is returned.
    /// After an edit both name the same things as before it, and after an undo or redo that changed the open letter what was
    /// selected there then ([`Past::follow`]). What the layer no longer has and what `options` hides leave the selection.
    pub fn sync(&mut self, session: &Session, edit: &mut EditTarget, options: SceneOptions) -> Option<Left> {
        let now = resolve_active(session, edit);
        let mut left = None;
        if now != self.target {
            let target = std::mem::replace(&mut self.target, now);
            left = Some(Left { target, selection: std::mem::take(&mut self.selection) });
            edit.focus = None;
        }
        self.follow(session, edit);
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
            self.past.checked(&Live { selection: &mut self.selection, focus: &mut edit.focus, image: &mut false });
        }
        left
    }

    /// Brings the selection in line with the font without checking it, before and after a command. Nothing happens when
    /// `edit` resolves to another target than the last [`KeptSelection::sync`] found.
    pub fn follow(&mut self, session: &Session, edit: &mut EditTarget) {
        let now = resolve_active(session, edit);
        if now != self.target {
            self.past.read_steps(session, None);
            return;
        }
        let live = Live { selection: &mut self.selection, focus: &mut edit.focus, image: &mut false };
        if self.past.follow(session, None, self.target.as_ref(), live) {
            self.recheck();
        }
    }

    /// Takes the selection a command returned for the drawing it made, `None` when it returned none.
    pub fn after_command(&mut self, session: &Session, edit: &mut EditTarget, selection: Option<Selection>) {
        if let Some(selection) = selection {
            self.past.expect_next(selection.clone());
            self.selection = selection;
        }
        self.follow(session, edit);
        self.past.accept();
        self.follow(session, edit);
    }
}
