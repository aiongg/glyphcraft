//! The way back to the glyph one let go of. The window goes on naming it until another one is selected: Enter and every tool that
//! draws select it again, and until then Layers shows it pale, with a button.

use std::sync::Arc;

use craft::ui::runtime::env::Env;
use egui::{Align2, Rect, Ui, pos2, vec2};

use super::Canvas;
use super::texts::Spot;
use crate::places::PlaceCx;
use crate::places::kit::panel::{Button, one};
use crate::places::kit::text::lay_in;
use crate::places::tokens::{Look, font, gap, part, size};

craft::ui::words! {
    /// The words of the way back.
    pub struct AgainWords {
        /// `{glyph}` is the name of the glyph.
        edit: template "glyphcraftEditAgain.edit" = "Edit {glyph}";
        edit_glyph: "glyphcraftEditAgain.editGlyph" = "Edit Glyph";
    }
}

/// The buttons of the tools that work on the selected glyph and are of no use without one.
const DRAW: &[&str] = &["pen", "rapid", "spiro", "pencil", "thickness", "pixel", "shapes", "oval", "knife", "eraser", "convert", "hint"];
/// The height of the picture.
const PICTURE: f32 = 96.0;

/// Whether the tool behind `button` selects the last glyph again.
pub(super) fn draws(button: &str) -> bool {
    DRAW.contains(&button)
}

impl Canvas {
    /// The glyph that was selected last, while none is.
    pub fn last_glyph(&self, cx: &PlaceCx<'_>) -> Option<Arc<str>> {
        let name = &cx.glyph;
        (self.mine.held().is_none() && cx.view.doc.font.glyph(name).is_some()).then(|| Arc::clone(name))
    }

    /// Selects the last glyph again, where it was or else where a line has it; one that no line has any more gets a line.
    /// `false` when there is none, or one is selected.
    pub fn select_again(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let Some(name) = self.last_glyph(cx) else { return false };
        let is = |spot: &Spot| self.laid.find(*spot).and_then(|(l, i)| self.laid.lines.get(l)?.letters.get(i)).is_some_and(|l| l.name == name);
        let there = self.mine.was().filter(is);
        if let Some(spot) = there {
            self.hold(spot, cx);
            self.reveal_held();
        } else if !self.go(&name, cx) {
            self.offer_letter(&name, cx);
        }
        true
    }
}

/// The glyph `name` in Layers while nothing is selected. Whether one wants it back.
pub(super) fn panel(ui: &mut Ui, name: &Arc<str>, cx: &PlaceCx<'_>) -> bool {
    let look = Look::of(ui);
    let words = Env::of(ui).words::<AgainWords>();
    ui.add_space(gap::M);
    let room = ui.allocate_space(vec2(ui.available_width(), PICTURE)).1;
    let drawn = cx.view.get(name);
    let scale = room.height() / (cx.view.em() as f32 * 1.25);
    let scale = scale.min(room.width() / (drawn.width.max(1.0) as f32));
    let origin = pos2(room.center().x - drawn.width as f32 * scale / 2.0, room.top() + room.height() * 0.74);
    cx.ink.letter(&ui.painter().with_clip_rect(room.intersect(ui.clip_rect())), &drawn, origin, scale, look.pale);
    let line: Rect = one(ui);
    let laid = lay_in(ui.painter(), name, font(size::TEXT), look.quiet, line.width());
    ui.painter().galley(Align2::CENTER_CENTER.anchor_size(line.center(), laid.size()).min, laid, look.quiet);
    let button = words.edit.fill(&[("glyph", name)]);
    let rect = one(ui);
    let response = Button::new(&button).show(ui, Rect::from_center_size(rect.center(), vec2(rect.width(), part::field())));
    response.on_hover_text(format!("{} \u{21a9}", words.edit_glyph.as_str())).clicked()
}
