//! The glyphs of a group that are selected or dragged, and what putting them into another one does. A drag ends on a row
//! of the list ([`super::list`]).

use std::sync::Arc;

use craft::ui::runtime::env::WordSet as _;
use craft_ext::ui::runtime::shown::passes;
use egui::{CursorIcon, Id, Key, LayerId, Modifiers, Order, Rect, Shape, Stroke, StrokeKind, Ui, Vec2, vec2};

use super::super::groups::{self, Families, Going};
use super::{GroupWords, Page};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::kit::say;
use crate::places::properties::p28_groups::{Pick, group_side, picture};
use crate::places::shared::store::View;
use crate::places::tokens::{Look, bold, part};

/// What hangs at the pointer: how far from it, its side, its corner and the size of its glyph, and the circle with the
/// number.
const FROM: Vec2 = vec2(8.0, 6.0);
const CARD: f32 = 44.0;
const CORNER: f32 = 7.0;
const GLYPH: f32 = 34.0;
const COUNT: f32 = 20.0;

/// Glyphs on their way to another group.
pub struct Dragged {
    /// The one under the pointer, and all that are dragged.
    held: Arc<str>,
    glyphs: Vec<Arc<str>>,
    /// The same with their accented forms.
    along: Going,
    /// Where they go when the button comes up here, and the pass that was found in.
    pub(super) onto: Option<(Pick, u64)>,
}

impl Page {
    /// `glyphs`, with their accented forms where those go along.
    pub(super) fn along(&mut self, view: &View, glyphs: &[Arc<str>]) -> Going {
        if !self.accents {
            return Going::alone(glyphs);
        }
        let font = &view.doc.font;
        let kept = self.families.take().filter(|(of, _)| Arc::ptr_eq(of, font));
        let (_, families) = self.families.insert(kept.unwrap_or_else(|| (Arc::clone(font), Families::read(&view.doc))));
        Going::with_forms(view, families, group_side(self.side), glyphs)
    }

    /// Puts the glyphs of `going` where `to` says, as the undo step `label`. The window names the forms that stay in another
    /// group than that.
    pub(super) fn put(&mut self, going: &Going, to: &Pick, label: &str, cx: &mut PlaceCx<'_>) {
        let side = group_side(self.side);
        let Some(change) = groups::moved(&cx.view, side, &going.glyphs, to, label) else { return };
        if *to == Pick::New
            && let Some(first) = going.glyphs.first()
        {
            self.want_after(first, cx);
        }
        self.glyphs.clear();
        let font = &cx.view.doc.font;
        let is_there =
            |name: &str| matches!(to, Pick::Into(into) if font.glyph(name).and_then(|glyph| side.of(&glyph.kern_groups)) == Some(into.as_str()));
        let stay: Vec<Arc<str>> = going.stay.iter().filter(|name| !is_there(name)).cloned().collect();
        change.make_without(stay, cx);
    }

    /// [`Page::put`] for `glyphs` and the accented forms that go along.
    pub(super) fn put_along(&mut self, glyphs: &[Arc<str>], to: &Pick, cx: &mut PlaceCx<'_>) {
        let words = GroupWords::english();
        let label = match to {
            Pick::New => &words.new_group,
            Pick::Out => &words.remove,
            Pick::Into(name) if self.shown() == Some(name.as_str()) => &words.add_glyph,
            Pick::Into(_) => &words.moved,
        };
        let going = self.along(&cx.view, glyphs);
        self.put(&going, to, label.as_str(), cx);
    }

    pub(super) fn put_selected(&mut self, to: &Pick, cx: &mut PlaceCx<'_>) {
        if !self.glyphs.is_empty() {
            let glyphs = self.glyphs.clone();
            self.put_along(&glyphs, to, cx);
        }
    }

    /// A press on the glyph `name` among `all`: Cmd takes it to the selected ones or from them, Shift selects up to it.
    pub(super) fn press(&mut self, name: &Arc<str>, mods: Modifiers, all: &[Arc<str>]) {
        let at = |name: &Arc<str>| all.iter().position(|other| other == name);
        if mods.command || mods.ctrl {
            match self.glyphs.iter().position(|other| other == name) {
                Some(nth) => {
                    self.glyphs.remove(nth);
                }
                None => self.glyphs.push(Arc::clone(name)),
            }
        } else if let Some((anchor, (from, to))) =
            self.glyphs.first().filter(|_| mods.shift).and_then(|first| Some((Arc::clone(first), (at(first)?, at(name)?))))
        {
            let range = all.get(from.min(to)..=from.max(to)).unwrap_or_default();
            let others = range.iter().filter(|other| **other != anchor).cloned();
            self.glyphs = std::iter::once(Arc::clone(&anchor)).chain(others).collect();
        } else if self.glyphs.as_slice() == std::slice::from_ref(name) {
            self.glyphs.clear();
        } else {
            self.glyphs = vec![Arc::clone(name)];
        }
    }

    /// A drag begins on the glyph `name`: with all selected ones when it is one of them.
    pub(super) fn drag(&mut self, name: &Arc<str>, view: &View) {
        let glyphs = if self.glyphs.contains(name) { self.glyphs.clone() } else { vec![Arc::clone(name)] };
        let along = self.along(view, &glyphs);
        self.dragged = Some(Dragged { held: Arc::clone(name), glyphs, along, onto: None });
    }

    /// Ends the drag when Escape was pressed or the button came up where no list was to take the glyphs.
    pub(super) fn end_drag(&mut self, ui: &Ui, cx: &PlaceCx<'_>) {
        if self.dragged.is_none() {
            return;
        }
        let (escape, up) = ui.input(|i| (i.key_pressed(Key::Escape), !i.pointer.any_down() && !i.pointer.any_released()));
        if escape {
            self.escaped = Some(cx.now());
        }
        if escape || up {
            self.dragged = None;
        }
    }

    /// Lets the dragged glyphs go where the pointer is once the button comes up, and draws them at the pointer until then.
    /// The list calls it after its rows.
    pub(super) fn drop_or_draw(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let Some(dragged) = &self.dragged else { return };
        let alone = ui.input(|i| i.modifiers.alt);
        if ui.input(|i| i.pointer.any_released()) {
            let onto = dragged.onto.as_ref().filter(|(_, pass)| *pass == passes(ui.ctx())).map(|(pick, _)| pick.clone());
            let Some(dragged) = self.dragged.take() else { return };
            if let Some(pick) = onto {
                let words = GroupWords::english();
                let label = if pick == Pick::New { &words.new_group } else { &words.moved };
                let going = if alone { Going::alone(&dragged.glyphs) } else { dragged.along };
                self.put(&going, &pick, label.as_str(), cx);
            }
            return;
        }
        dragged.draw(ui, cx, if alone { dragged.glyphs.len() } else { dragged.along.glyphs.len() });
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        ui.ctx().request_repaint();
    }
}

impl Dragged {
    fn draw(&self, ui: &mut Ui, cx: &PlaceCx<'_>, count: usize) {
        let Some(at) = ui.input(|i| i.pointer.latest_pos()) else { return };
        let look = Look::of(ui);
        let layer = LayerId::new(Order::Tooltip, Id::unique("kerning groups dragged"));
        let over = ui.ctx().content_rect();
        let mut above = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(over));
        above.set_clip_rect(over);
        let card = Rect::from_min_size(at + FROM, vec2(CARD, CARD));
        above.painter().rect(card, CORNER, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Outside);
        picture(&above, &cx.view, cx.ink, &self.held, (card, GLYPH));
        if count > 1 {
            let middle = card.right_top();
            above.painter().add(Shape::circle_filled(middle, COUNT / 2.0, look.hold));
            say(&above, middle, egui::Align2::CENTER_CENTER, &Tongue::of(ui).count(count), bold(part::OVER_LIST), look.on_hold);
        }
    }
}
