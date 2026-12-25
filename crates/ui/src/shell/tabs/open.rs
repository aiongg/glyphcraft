//! What is open over the canvas, or half done with the pointer, when another font comes to the front.
//!
//! What was typed is entered into its own font, as by a click outside the field. A menu closes, and a drag ends without a
//! change. No drag has an interaction open then: the engine lets no font come to the front during one.

use crate::app::GlyphCraftApp;
use crate::app::context_menu::ContextMenus;
use crate::canvas::color::knobs::KnobDrag;
use crate::canvas::{anchor_editor, annotation_editor};
use crate::shell::space_center::drag::SpaceTool;

/// Ends what is open for the font `was`, which is no longer in front. What this posts is for that font, so it comes
/// before [`crate::app::front::changed`].
pub(super) fn end(app: &mut GlyphCraftApp, was: Option<u64>) {
    let (note, anchor) = (app.overlays.note.take(), app.overlays.anchor.take());
    if let Some(doc) = app.session.documents().iter().find(|doc| Some(doc.id) == was) {
        let revision = Some((doc.id, doc.revision));
        app.sent.extend(note.iter().flat_map(|note| annotation_editor::plan(note, revision)));
        app.sent.extend(anchor.as_ref().and_then(anchor_editor::leave));
    }
    app.context_menus = ContextMenus::default();
    app.knobs = KnobDrag::default();
    app.space_preview.tool = SpaceTool::default();
    let view = &mut app.view;
    view.layers.menu_row = None;
    view.hinting.drag = None;
    view.bitmap_editor.stroke = None;
    let font_view = &mut view.font_view;
    (font_view.draft, font_view.edit_cell, font_view.reveal) = (None, None, None);
}
