//! Everything the editor draws from a font's data, written into the paths: what the compile reads,
//! and what a UFO or designspace holds with its smart constructs as outlines.

use std::borrow::Cow;

use crate::attach::{AttachOutlines, insert_all, is_attachment};
use crate::corner::is_corner;
use crate::pinned::{PinnedOutlines, draw_pinned_components, is_redirected};
use crate::smart::{SmartOutlines, draw_smart_components};
use crate::{Font, Shape};

/// What [`draw_smart_stuff`] did, stage by stage.
#[derive(Debug, Default)]
pub struct SmartStuff {
    pub attachments: AttachOutlines,
    pub smart: SmartOutlines,
    pub pinned: PinnedOutlines,
}

/// `font` with the cap, segment and brush components and then the corner components of every layer
/// fitted into its paths ([`insert_all`]), then every smart component drawn as outlines
/// ([`draw_smart_components`]), the order in which both reference compilers apply them when they
/// load a source. Corners go first because a smart glyph's pole layers can hold corners. Last,
/// components pinned to another master or layer become the paths they draw
/// ([`draw_pinned_components`]). A font with none of these is borrowed, not copied.
pub fn draw_smart_stuff(font: &Font) -> (Cow<'_, Font>, SmartStuff) {
    let mut done = SmartStuff::default();
    let mut out = Cow::Borrowed(font);
    if font.glyphs.iter().any(|g| g.layers.iter().any(|l| l.info.hints.iter().any(|h| is_attachment(h) || is_corner(h)))) {
        let (fitted, report) = insert_all(&out);
        done.attachments = report;
        out = Cow::Owned(fitted);
    }
    if out.glyphs.iter().any(|g| !g.info.parts.is_empty()) {
        let (drawn, report) = draw_smart_components(&out);
        done.smart = report;
        out = Cow::Owned(drawn);
    }
    let pinned = |l: &crate::Layer| l.shapes.iter().any(|s| matches!(s, Shape::Component(c) if is_redirected(&out, c, l)));
    if out.glyphs.iter().any(|g| g.layers.iter().any(pinned)) {
        let (drawn, report) = draw_pinned_components(&out);
        done.pinned = report;
        out = Cow::Owned(drawn);
    }
    (out, done)
}
