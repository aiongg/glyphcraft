//! The dialogs of Glyphs: Add Glyphs ([`super::add`]), New Smart Set ([`super::rules`]) and Rename Glyphs
//! ([`super::rename`]). The dialogs of the kerning groups are shown by [`show`] as well. One is open at a time, in a window of its own where the app opens windows, else over the place.
//!
//! The body of a dialog may run twice in a pass, so it changes nothing but the texts of its fields and gives back what the
//! hand did.

use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
use craft::ui::dialog::Dialog;
use craft::ui::runtime::env::Env;
use craft::ui::runtime::overlay::CloseReason;
use egui::{Frame, Id, Margin, Rect, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::Value;

use super::add::Adding;
use super::rename::Renaming;
use super::rules::Smart;
use super::{Glyphs, GlyphsWords};
use crate::app::appearance::in_window;
use crate::app::plain_text;
use crate::app::tongue::Tongue;
use crate::dialogs::windows;
use crate::places::kit::panel::{Text, in_dialog_room};
use crate::places::kit::{self, Typed, Way};
use crate::places::tokens::{Look, font, part};
use crate::places::{Place, PlaceCx};

/// The dialog that is open.
pub(super) enum Open {
    Add(Box<Adding>),
    Smart(Box<Smart>),
    Rename(Box<Renaming>),
}

impl Open {
    /// Whether it asked for something and has no reply yet.
    fn waits(&self) -> bool {
        match self {
            Open::Add(adding) => adding.waits(),
            Open::Smart(smart) => smart.waits(),
            Open::Rename(renaming) => renaming.waits(),
        }
    }
}

/// Shows the dialog called `title`, kept under `id` and `wide` points wide inside. Gives what `body` gave, and whether its
/// cross or Escape closed it.
pub(crate) fn show<R>(ui: &mut Ui, id: &'static str, title: &str, wide: f32, body: impl FnMut(&mut Ui) -> R) -> (Option<R>, bool) {
    framed(ui, id, title, wide, false, body)
}

/// [`show`] for a dialog of the dialog stack, which no place hears the keys of: while it is the `top` one, it hears
/// Escape itself ([`windows::kit_escape`]).
pub(crate) fn show_stacked<R>(ui: &mut Ui, id: &'static str, title: &str, wide: f32, top: bool, body: impl FnMut(&mut Ui) -> R) -> (Option<R>, bool) {
    framed(ui, id, title, wide, top, body)
}

fn framed<R>(ui: &mut Ui, id: &'static str, title: &str, wide: f32, hears: bool, mut body: impl FnMut(&mut Ui) -> R) -> (Option<R>, bool) {
    in_window(ui, Id::unique(id), |ui| {
        let dialog = Dialog::new(title.to_string()).id_salt(id).opened(Bind::given(true)).roomy(true).title_rule(false);
        // The margin of the frame is for the title: the kit's body has its own, and the line above the buttons goes from edge
        // to edge.
        let margin = Env::of(ui).tokens.space.pad.roomy;
        let least = wide - 2.0 * margin;
        let mut dragged = false;
        let shown = windows::dialog(ui, id, dialog).show(ui, |ui, cx| {
            // A window of its own can be made wider.
            let own = windows::is_apart(ui) && !ui.is_sizing_pass() && ui.available_width().is_finite();
            ui.set_width(if own { ui.available_width().max(least) } else { least });
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let around = -margin as i8;
            // The room there is for the body, with the bottom margin, which the kit's body takes back.
            let high = (!ui.is_sizing_pass()).then(|| cx.rect.intersect(ui.clip_rect()).height() + margin);
            // craft's body scrolls, and clips at the margin that the kit's body takes back.
            let mut clip = ui.clip_rect();
            clip.min.x -= margin;
            clip.max += Vec2::splat(margin);
            ui.set_clip_rect(clip);
            let whole = Frame::new().outer_margin(Margin { left: around, right: around, top: 0, bottom: around });
            let (out, lacks) = in_dialog_room(ui, high, |ui| whole.show(ui, &mut body).inner);
            windows::fits_with(ui, cx, lacks);
            if hears {
                windows::kit_escape(ui, cx);
            }
            dragged = ui.input(|input| input.pointer.any_down());
            out
        });
        // An Escape during a drag is the drag's, also where craft hands it to the dialog.
        let closed = shown.output.closed.is_some_and(|why| !(dragged && why == CloseReason::Escape));
        (shown.inner, closed)
    })
}

/// A field that changes `text` as one types, for what a dialog shows at once. `take` asks the keyboard into it.
pub(super) fn live(ui: &mut Ui, rect: Rect, name: &str, text: &mut String, take: bool) -> Typed {
    Text::new(name, None).take(take).live(ui, rect, text)
}

/// A box on paper with an edge, for the rows or the glyphs a dialog shows.
pub(in crate::places) fn paper<R>(ui: &mut Ui, margin: i8, add: impl FnOnce(&mut Ui) -> R) -> R {
    let look = Look::of(ui);
    let frame = Frame::new().fill(look.paper).stroke(Stroke::new(1.0, look.edge)).corner_radius(look.radius).inner_margin(Margin::same(margin));
    let show = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui)
    };
    frame.show(ui, show).inner
}

/// Says why the engine did not do what the dialog asked for, in the language of the window.
pub(in crate::places) fn refusal(ui: &mut Ui, why: &str) {
    let look = Look::of(ui);
    let why = plain_text::refusal(&Tongue::of(ui), why, None);
    let wide = ui.available_width();
    let laid = kit::lay_lines(ui.painter(), &why, font(part::TEXT), look.bad, wide);
    let row = ui.allocate_space(vec2(wide.max(laid.size().x), laid.size().y)).1;
    let at = Way::of(row).rect(Rect::from_min_size(row.min, laid.size()));
    ui.painter().galley(at.min, laid, look.bad);
}

/// Writes `words` at the start of the bottom row whose top is `top`, beside its buttons.
pub(in crate::places) fn beside_buttons(ui: &Ui, top: f32, words: &str) {
    let row = ui.min_rect();
    let wide = row.width() / 2.0;
    let room = Rect::from_min_size(pos2(row.left() + part::DIALOG_SIDE, top), vec2(wide, part::dialog_foot()));
    let at = pos2(Way::of(row).rect(room).left(), top + part::dialog_foot() / 2.0);
    kit::lay_line(ui, at, words, font(part::TEXT), Look::of(ui).quiet, wide);
}

impl Glyphs {
    /// Shows the dialog that is open.
    pub(super) fn dialogs(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &GlyphsWords) {
        self.open = match self.open.take() {
            None => return,
            Some(Open::Add(adding)) => self.add_dialog(ui, adding, cx, words).map(Open::Add),
            Some(Open::Smart(smart)) => self.smart_dialog(ui, smart, cx, words).map(Open::Smart),
            Some(Open::Rename(renaming)) => Self::rename_dialog(ui, renaming, cx).map(Open::Rename),
        };
        if self.open.is_none() {
            ui.ctx().request_repaint();
        }
    }

    /// The reply to what a dialog asked for: it closes, or says why nothing happened.
    pub(super) fn dialog_answer(&mut self, out: &Result<Value, String>, cx: &mut PlaceCx<'_>) {
        // One that asked for nothing was opened after the one this answers was closed.
        if !self.open.as_ref().is_some_and(Open::waits) {
            return;
        }
        match (self.open.take(), out) {
            // It says what came and chooses it, as after a press on the plus of a missing glyph.
            (Some(Open::Add(_)), Ok(_)) => self.answer("made", out, cx),
            (Some(Open::Smart(_)), Ok(reply)) => self.smart_made(reply, cx),
            (Some(Open::Rename(_)), Ok(reply)) => self.names_changed(reply, cx),
            (Some(Open::Add(mut adding)), Err(why)) => {
                adding.refused(why);
                self.open = Some(Open::Add(adding));
            }
            (Some(Open::Smart(mut smart)), Err(why)) => {
                smart.refused(why);
                self.open = Some(Open::Smart(smart));
            }
            (Some(Open::Rename(mut renaming)), Err(why)) => {
                renaming.refused(why);
                self.open = Some(Open::Rename(renaming));
            }
            (open, _) => self.open = open,
        }
    }
}
