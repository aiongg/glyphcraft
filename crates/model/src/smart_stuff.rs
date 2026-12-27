//! Everything the editor draws from a font's data, written into the paths: what the compile reads,
//! and what a UFO or designspace holds with its smart constructs as outlines.

use std::borrow::Cow;

use crate::attach::{AttachOutlines, insert_all, is_attachment};
use crate::corner::is_corner;
use crate::pinned::{PinnedOutlines, draw_pinned_components, is_redirected};
use crate::smart::{SmartOutlines, draw_smart_components};
use crate::stroke_scale::draw_restroked_components;
use crate::{Font, Shape};

/// What [`draw_smart_stuff`] did, stage by stage.
#[derive(Debug, Default)]
pub struct SmartStuff {
    pub attachments: AttachOutlines,
    pub smart: SmartOutlines,
    pub pinned: PinnedOutlines,
    pub restroked: PinnedOutlines,
}

/// `font` with its attachments fitted ([`fit_attachments`]), then its smart and pinned components
/// drawn ([`draw_components`]), the order in which both reference compilers apply them when they load a
/// source, and last those whose strokes are not scaled with them ([`draw_restroked_components`]).
/// Corners go first because a smart glyph's pole layers can hold corners. A font with
/// none of these is borrowed, not copied.
pub fn draw_smart_stuff(font: &Font) -> (Cow<'_, Font>, SmartStuff) {
    let (fitted, attachments) = fit_attachments(font);
    let (out, smart, pinned) = match fitted {
        Cow::Borrowed(font) => draw_components(font),
        Cow::Owned(fitted) => {
            let (drawn, smart, pinned) = draw_components(&fitted);
            let drawn = if let Cow::Owned(drawn) = drawn { Some(drawn) } else { None };
            (Cow::Owned(drawn.unwrap_or(fitted)), smart, pinned)
        }
    };
    let (restroked, report) = draw_restroked_components(&out);
    let restroked = if let Cow::Owned(font) = restroked { Some(font) } else { None };
    (restroked.map_or(out, Cow::Owned), SmartStuff { attachments, smart, pinned, restroked: report })
}

/// `font` with the cap, segment and brush components and then the corner components of every layer
/// fitted into its paths ([`insert_all`]); borrowed when there are none.
pub fn fit_attachments(font: &Font) -> (Cow<'_, Font>, AttachOutlines) {
    if !font.glyphs.iter().any(|g| g.layers.iter().any(|l| l.info.hints.iter().any(|h| is_attachment(h) || is_corner(h)))) {
        return (Cow::Borrowed(font), AttachOutlines::default());
    }
    let (fitted, report) = insert_all(font);
    (Cow::Owned(fitted), report)
}

/// `font` with every smart component drawn as outlines ([`draw_smart_components`]), then every
/// component pinned to another master or layer replaced by the paths it draws
/// ([`draw_pinned_components`]); borrowed when there are none. The other shapes stay as they are.
pub fn draw_components(font: &Font) -> (Cow<'_, Font>, SmartOutlines, PinnedOutlines) {
    let (mut smart, mut pinned_done) = (SmartOutlines::default(), PinnedOutlines::default());
    let mut out = Cow::Borrowed(font);
    if out.glyphs.iter().any(|g| !g.info.parts.is_empty()) {
        let (drawn, report) = draw_smart_components(&out);
        smart = report;
        out = Cow::Owned(drawn);
    }
    let pinned = |l: &crate::Layer| l.shapes.iter().any(|s| matches!(s, Shape::Component(c) if is_redirected(&out, c, l)));
    if out.glyphs.iter().any(|g| g.layers.iter().any(pinned)) {
        let (drawn, report) = draw_pinned_components(&out);
        pinned_done = report;
        out = Cow::Owned(drawn);
    }
    (out, smart, pinned_done)
}
