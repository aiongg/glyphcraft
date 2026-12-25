//! What is open inside the held letter: the original of a copy that stands in it, as an accent in é, edited where the copy
//! stands. The line goes on holding the letter, and its view stays the letter's; the canvas edits the original, which is what the
//! window shows as the letter of this side ([`Canvas::open_name`]).
//!
//! The state of the window says what is open ([`Part`](glyphcraft_window::part::Part)), and [`PartView`] how one looks at it. The
//! place is worked out anew in every pass ([`walk`]) and handed to the canvas with the glyph ([`Canvas::place_view`]). A copy in what is open opens one level deeper, and Escape leads
//! back level by level ([`Canvas::close_part`]).
//!
//! | Module | Holds |
//! |---|---|
//! | [`around`] | the letter pale around what is open, and coming near to that |
//! | [`bar`] | the bar over it: its name, how many glyphs use it, and the way back |

mod around;
mod bar;

use std::sync::Arc;

use craft::behavior::kurbo::{Affine, Point, Rect as Area};
use glyphcraft_engine::components::placed::At;
use glyphcraft_model::Font;
use glyphcraft_tools::{Item, Selection};
use glyphcraft_window::edit::{EditAct, Waits as Awaited};
pub use glyphcraft_window::part::PartAt;
use glyphcraft_window::part::walk;

use super::eye::Eye;
use super::{Canvas, Edit, Opened, drawing, letter_area};
use crate::canvas::camera::Placed;
use crate::canvas::tools::apply;
use crate::places::PlaceCx;
use crate::places::shared::pan::Aim;
use crate::places::shared::stand::Stand;

/// How one looks at what is open inside the held letter.
#[derive(Default)]
pub(super) struct PartView {
    /// The view from before each level, to go back to.
    eyes: Vec<Eye>,
    /// The place as the canvas had it last. It stays while a tool drags: with an anchor the place comes from, the glyph would run
    /// away from under the pointer.
    still: Option<Affine>,
    /// The letter without what is open in it, while the canvas draws that.
    around: Option<around::Around>,
    /// The glyphs that use what is open.
    users: Option<bar::Users>,
}

impl PartView {
    /// So many levels are open.
    pub fn keep(&mut self, levels: usize) {
        self.eyes.truncate(levels);
        if levels == 0 {
            self.still = None;
        }
    }
}

impl Canvas {
    pub(super) fn has_part(&self) -> bool {
        self.mine.part().is_some()
    }

    /// The glyph that is open inside the held letter: the one the canvas edits.
    pub fn open_name(&self) -> Option<&Arc<str>> {
        self.mine.part()?.glyph()
    }

    /// The glyph one works on: what is open inside the held letter, else that letter.
    pub fn edited_name(&self) -> Option<&Arc<str>> {
        self.open_name().or_else(|| self.held().map(|(_, letter)| &letter.name))
    }

    /// Where what is open stands in the held letter; `None` also between two drawings, and where one on the way has none.
    pub(super) fn placed(&self, font: &Font) -> Option<Placed> {
        let part = self.mine.part()?;
        let (line, letter) = self.held()?;
        let master = line.view.weight()?.drawn.as_deref()?;
        let walk = walk(part, font, &letter.name, master);
        if walk.steps.len() != part.steps().len() {
            return None;
        }
        let glyph = walk.steps.last()?.base.to_string();
        Some(Placed { root: letter.name.to_string(), path: walk.steps.iter().map(|step| step.at).collect(), glyph, by: walk.by, hangs: walk.hangs })
    }

    /// Tells today's canvas where the glyph it edits stands in the held letter, or that it is the letter itself.
    pub(super) fn place_view(&mut self, cx: &mut PlaceCx<'_>) {
        let mut placed = self.placed(&cx.view.doc.font);
        let app = cx.old_window();
        if app.tools.changes()
            && let (Some(placed), Some(still)) = (placed.as_mut(), self.part_view.still)
        {
            placed.by = still;
        }
        self.part_view.still = placed.as_ref().map(|placed| placed.by);
        app.view.placed = placed;
    }

    /// Points today's canvas at once at what is edited now, for the commands that follow in the same message. Nothing is selected
    /// in it.
    fn point_canvas(&mut self, cx: &mut PlaceCx<'_>) {
        let (glyph, master) = (Arc::clone(&cx.glyph), cx.view.weight().and_then(|weight| weight.drawn.clone()));
        crate::places::frame::point(cx.old_window(), &glyph, master.as_deref());
        drawing::show_alone(cx, &glyph);
        self.place_view(cx);
        let app = cx.old_window();
        apply::take_up(app);
        app.select(Selection::new());
        crate::places::frame::old_window::note(app);
    }

    /// Whether the copy is in the held letter, at the place that is asked for, or in what is open in it.
    fn has_host(&self, wanted: &PartAt) -> bool {
        let held = self.held().filter(|(line, _)| self.is_there(line));
        held.is_some_and(|(_, letter)| letter.name == wanted.host || self.open_name() == Some(&wanted.host))
    }

    /// Opens the original of a copy where the copy stands. In what is open already it is one level more, else it takes the place of
    /// that. `false`, with nothing changed, where the host is not here or has no such copy with a place at this weight.
    fn open_part(&mut self, wanted: &PartAt, cx: &mut PlaceCx<'_>) -> bool {
        if !self.mine.can_open(wanted, &cx.view.doc.font) {
            return false;
        }
        let eye = if self.open_name() == Some(&wanted.host) {
            self.eye
        } else {
            // Another copy of the letter: from there one goes back to the letter as it was seen before the first.
            let first = self.part_view.eyes.first().copied();
            self.part_view.eyes.clear();
            first.unwrap_or(self.eye)
        };
        self.part_view.eyes.push(eye);
        self.part_view.still = None;
        self.send(cx, EditAct::OpenPart(wanted.clone()));
        self.point_canvas(cx);
        self.come_near(cx);
        true
    }

    /// Goes back one level: the glyph over it is edited again, in the view from before, with the copy selected. `false` when
    /// nothing is open inside the held letter.
    pub(super) fn close_part(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let Some(step) = self.mine.part().map(|part| part.steps().last().cloned()) else { return false };
        let eye = self.part_view.eyes.last().copied();
        self.part_view.still = None;
        self.act(cx, EditAct::ClosePart);
        if let Some(eye) = eye {
            self.frame(eye);
        }
        self.point_canvas(cx);
        // The copy is no shape of the background, which the canvas may show. What is locked drops out of the selection in the next
        // pass, whoever selects it.
        let app = cx.old_window();
        let step = step.filter(|_| !app.view.edits_background());
        app.select(Selection::from_items(step.map(|step| match step.at {
            At::Shape(shape) => Item::Shape(shape),
            At::Hint(hint) => Item::Hint(hint),
        })));
        true
    }

    /// Closes what is open inside the held letter, all levels at once, and edits the letter itself. The view stays.
    pub(super) fn leave_part(&mut self, cx: &mut PlaceCx<'_>) {
        if self.has_part() {
            self.act(cx, EditAct::LeavePart);
            self.point_canvas(cx);
        }
    }

    /// Whether the held letter shows on the paper.
    fn held_shows(&self) -> bool {
        self.held().is_some_and(|(line, letter)| self.desk().intersects(self.on_screen(letter_area(line, letter))))
    }

    /// Undo or Redo changed what is open: it shows already, in the held letter.
    pub(super) fn show_open(&mut self) {
        if !self.held_shows() {
            self.reveal_held();
        }
    }

    /// A view in numbers is counted in the units of the glyph that is edited: `aim` in those of the held letter. `middle`: the point
    /// of the letter in the middle of the paper.
    pub(super) fn in_letter(&self, aim: Aim, middle: Point) -> Aim {
        let Some(by) = self.part_view.still.filter(|_| self.has_part()) else { return aim };
        match aim {
            Aim::Zoom { zoom, center } => {
                let center = center.map(|[x, y]| {
                    let at = by * Point::new(x, y);
                    [at.x, at.y]
                });
                // Points for a unit of the glyph that is open, which the place may make larger or smaller.
                Aim::Zoom { zoom: zoom / by.determinant().abs().sqrt(), center }
            }
            Aim::Rect([x, y, width, height]) if width > 0.0 && height > 0.0 => {
                let room = by.transform_rect_bbox(Area::new(x, y, x + width, y + height));
                Aim::Rect([room.x0, room.y0, room.width(), room.height()])
            }
            Aim::Scroll { x, y, by: pan } if x.is_some() || y.is_some() => {
                // One number alone moves along the glyph's own axis, which may be another one of the letter.
                let own = by.inverse() * middle;
                let at = by * Point::new(x.unwrap_or(own.x), y.unwrap_or(own.y));
                Aim::Scroll { x: Some(at.x), y: Some(at.y), by: pan }
            }
            _ => aim,
        }
    }

    /// A letter that was opened has its view now: that is the one to go back to from what is open in it.
    pub(super) fn came_whole(&mut self, cx: &PlaceCx<'_>) {
        if let Some(eye) = self.part_view.eyes.first_mut() {
            *eye = self.eye;
            self.come_near(cx);
        }
    }
}

impl Edit {
    /// Opens the original of a copy in place, with a tool that draws. A letter that has it and is not held is brought first.
    pub(super) fn open_part(&mut self, wanted: PartAt, cx: &mut PlaceCx<'_>) {
        self.canvas.wait_no_more(cx);
        self.canvas.turns.clear();
        // With Hint one works on the letter ([`Edit::choose`]).
        if !self.draws_letters() || self.button == "hint" {
            self.choose("select", cx);
        }
        let font = Arc::clone(&cx.view.doc.font);
        let drawing = font.glyph(&wanted.host).and_then(|host| host.layers.iter().find(|layer| layer.id == wanted.layer));
        self.canvas.aim = Some(drawing.and_then(|layer| Stand::at_master(&font, &layer.master)).unwrap_or_else(|| cx.stand()));
        if !self.canvas.has_host(&wanted) {
            self.bring_letter(&wanted.host, cx);
            self.canvas.opened = self.canvas.opened.or(Some(Opened::Large));
            self.canvas.opened_for = Some(Arc::clone(&wanted.host));
        }
        self.canvas.aim = None;
        self.canvas.act(cx, EditAct::Wait(Awaited::Part(wanted)));
        self.open_wanted(cx);
    }

    /// Opens the copy whose letter was on its way, once it is held.
    pub(super) fn open_wanted(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(Awaited::Part(wanted)) = self.canvas.mine.waits().cloned() else { return };
        if !self.canvas.open_part(&wanted, cx) && self.canvas.whole {
            // The letter has no such copy here any more, or one goes no deeper: the original opens as a letter of its own.
            self.canvas.take_wait(cx);
            self.bring_letter(&wanted.base, cx);
        }
    }
}
