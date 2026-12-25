//! What is open inside the held letter: the original of a copy that stands in it, as an accent in é or a serif on n, edited where
//! the copy stands. The line goes on holding the letter, and its view stays the letter's; the canvas edits the original, which is what the
//! window shows as the letter of this side ([`Canvas::open_name`]).
//!
//! The state of the window says what is open ([`Part`](glyphcraft_window::part::Part)), and [`PartView`] how one looks at it. The
//! place is worked out anew in every pass ([`walk`]) and handed to the canvas with the glyph ([`Canvas::place_view`]). A copy in what is
//! open opens one level deeper, and Escape leads back level by level ([`Canvas::close_part`]). Which of the two ways a copy opens is
//! asked when it is opened and at each other weight, not while one draws ([`glyphcraft_window::part`]).
//!
//! A copy that is no picture of its original, such as a serif that is bent to a leaning stem, can't be drawn on where it stands. Its
//! original shows alone ([`Part::is_alone`](glyphcraft_window::part::Part::is_alone)): as it is drawn, with its origin at the node the
//! copy is on, and without the letters.
//!
//! | Module | Holds |
//! |---|---|
//! | [`around`] | the letter pale around what is open, or the hint of its stem under what shows alone, and coming near to what is open |
//! | [`bar`] | the bar over it: its name, how many glyphs use it, and the way back |

mod around;
mod bar;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{Point, Rect as Area};
use egui::Rect;
use glyphcraft_engine::components::placed::{At, attached_copies};
use glyphcraft_model::{Font, Glyph, Layer};
use glyphcraft_tools::{Item, Selection};
use glyphcraft_window::edit::{EditAct, Waits as Awaited};
pub use glyphcraft_window::part::PartAt;
use glyphcraft_window::part::{Attached, Part, walk};

use super::alone::Stood;
use super::eye::{Eye, ZOOM};
use super::texts::Spot;
use super::{Canvas, Edit, Opened, drawing, whole_glyph};
use crate::canvas::camera::Placed;
use crate::canvas::tools::apply;
use crate::places::PlaceCx;
use crate::places::shared::pan::Aim;
use crate::places::shared::stand::Stand;

/// The attachments of the drawings on the way, kept while the font is the same: for the place of one all those of its drawing are
/// fitted, and each pass asks for it several times.
#[derive(Default)]
struct Fits(RefCell<Option<Fitted>>);

struct Fitted {
    font: Arc<Font>,
    /// By the glyph and the id of the layer.
    layers: Vec<(String, String, Attached)>,
}

impl Fits {
    fn of(&self, font: &Arc<Font>, glyph: &Glyph, layer: &Layer) -> Attached {
        let Ok(mut kept) = self.0.try_borrow_mut() else { return Rc::new(attached_copies(font, layer)) };
        let kept = match &mut *kept {
            Some(kept) if Arc::ptr_eq(&kept.font, font) => kept,
            other => other.insert(Fitted { font: Arc::clone(font), layers: Vec::new() }),
        };
        if let Some((.., found)) = kept.layers.iter().find(|(name, id, _)| *name == glyph.name && *id == layer.id) {
            return Rc::clone(found);
        }
        let found = Rc::new(attached_copies(font, layer));
        kept.layers.push((glyph.name.clone(), layer.id.clone(), Rc::clone(&found)));
        found
    }
}

/// A view to go back to. The lines can be laid out anew while something is open, as when Undo takes another line spacing back, and the
/// same place on the canvas is another one of the text then. So it knows where the letter stood in it.
#[derive(Clone, Debug)]
struct Back {
    eye: Eye,
    letter: Option<Stood>,
    /// The letter was in sight.
    shows: bool,
}

/// How one looks at what is open inside the held letter.
#[derive(Default)]
pub(super) struct PartView {
    /// The view from before each level.
    backs: Vec<Back>,
    /// The place as the canvas had it last. It stays while a tool drags: with an anchor or an end node the place comes from, the
    /// glyph would run away from under the pointer, and halfway a serif may fit nowhere.
    still: Option<Placed>,
    fits: Fits,
    /// The letter around what is open in it, while the canvas draws that.
    around: Option<around::Around>,
    /// The glyphs that use what is open.
    users: Option<bar::Users>,
    /// Where the bar over it stands on the screen.
    bar: Option<Rect>,
    /// Where the bar stood whose cross closed a level last, and until when it goes on taking presses: the second click of a double
    /// one is on nothing that lay under it, nor on the bar of the level that is open now.
    closed: Option<(Rect, f64)>,
}

impl PartView {
    /// The paper has another place on the screen: the views to go back to move with it.
    pub fn shift(&mut self, moved: impl Fn(Eye) -> Eye) {
        for back in &mut self.backs {
            back.eye = moved(back.eye);
        }
    }
}

impl Canvas {
    pub(super) fn has_part(&self) -> bool {
        self.mine.part().is_some()
    }

    /// Whether what is open shows alone, or stands in a glyph that does. Where the canvas draws it, no letter shows
    /// ([`Canvas::shows_shape_alone`]).
    fn is_shape_alone(&self) -> bool {
        self.mine.part().is_some_and(Part::is_alone)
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
    pub(super) fn placed(&self, font: &Arc<Font>) -> Option<Placed> {
        let part = self.mine.part()?;
        let (line, letter) = self.held()?;
        let master = line.view.weight()?.drawn.as_deref()?;
        let walk = walk(part, font, &letter.name, master, &|glyph, layer| self.part_view.fits.of(font, glyph, layer));
        if walk.steps.len() != part.steps().len() {
            return None;
        }
        let glyph = walk.steps.last()?.base.to_string();
        Some(Placed { root: letter.name.to_string(), path: walk.steps.iter().map(|step| step.at).collect(), glyph, by: walk.by, hangs: walk.hangs })
    }

    /// Whether the line stands at the weight at which what is open was asked for last. There a copy that can't be fitted for the
    /// moment, as a shape that was emptied to be drawn again, keeps its last place.
    fn keeps_place(&self) -> bool {
        let drawn = self.held().and_then(|(line, _)| line.view.weight()?.drawn.as_deref());
        drawn.is_some() && drawn == self.mine.part().map(Part::asked)
    }

    /// Whether what is open has a place in the held letter now, or had one that is kept: through a drag that goes on, and through
    /// [`Canvas::keeps_place`].
    pub(super) fn has_place(&self, cx: &mut PlaceCx<'_>) -> bool {
        (self.part_view.still.is_some() && (cx.old_window().tools.changes() || self.keeps_place())) || self.placed(&cx.view.doc.font).is_some()
    }

    /// Tells today's canvas where the glyph it edits stands in the held letter, or that it is the letter itself.
    pub(super) fn place_view(&mut self, cx: &mut PlaceCx<'_>) {
        let still = self.part_view.still.take();
        let placed = match still {
            Some(still) if cx.old_window().tools.changes() => Some(still),
            still => self.placed(&cx.view.doc.font).or_else(|| still.filter(|_| self.keeps_place())),
        };
        self.part_view.still.clone_from(&placed);
        cx.old_window().view.placed = placed;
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

    /// Opens the original of a copy where the copy stands, or alone. In what is open already it is one level more, else it takes the
    /// place of that. `false`, with nothing changed, where the host is not here or has no such copy that opens so at this weight.
    fn open_part(&mut self, wanted: &PartAt, cx: &mut PlaceCx<'_>) -> bool {
        if !self.mine.can_open(wanted, &cx.view.doc.font, cx.view.doc.data.as_deref()) {
            return false;
        }
        let mut back = self.view_now();
        if self.open_name() != Some(&wanted.host) {
            // Another copy of the letter: from there one goes back to the letter as it was seen before the first.
            back = self.part_view.backs.first().cloned().unwrap_or(back);
            self.part_view.backs.clear();
        }
        self.part_view.backs.push(back);
        self.part_view.still = None;
        self.send(cx, EditAct::OpenPart(wanted.clone()));
        self.point_canvas(cx);
        self.come_near(cx);
        true
    }

    fn view_now(&self) -> Back {
        Back { eye: self.eye, letter: self.stood(), shows: self.glyph_shows() }
    }

    /// Looks at the canvas as in `back`, with the letter where it stood on the screen, at the same zoom. One glyph alone keeps its size
    /// there as well ([`Canvas::settle_alone`]). A letter that was in sight is so again, also on a paper that got smaller, and so is
    /// another one that is held in its place. `held`: the letter what closes was open in, where it stands now.
    fn look_back(&mut self, back: Back, held: Option<Stood>) {
        let mut eye = back.eye;
        let mut sees = back.shows;
        if let Some(was) = &back.letter {
            sees |= held.as_ref().is_some_and(|held| held.name != was.name);
            // Lines that were joined or broken in two have it at another place, and where another one is held its own place counts.
            let same = held.clone().filter(|held| held.name == was.name);
            let now = same.or_else(|| self.stood_at(was.spot)).or(held);
            if let Some(now) = now.filter(|now| (now.origin, now.scale) != (was.origin, was.scale)) {
                let zoom = if self.is_alone() { (eye.zoom * was.scale / now.scale).clamp(*ZOOM.start(), *ZOOM.end()) } else { eye.zoom };
                let at = now.origin - (was.origin - eye.at) * eye.zoom / zoom;
                if zoom.is_finite() && at.x.is_finite() && at.y.is_finite() {
                    (eye.zoom, eye.at) = (zoom, at);
                }
            }
        }
        self.frame(eye);
        if sees {
            self.keep_in_sight();
        }
    }

    /// So many `levels` are open now, in the letter `held`. Whatever closed the others, this is the only way the view hears of it: it is
    /// the one from before the first of them was opened, since what was open may have been so near that nothing else is in sight there.
    pub(super) fn close_to(&mut self, levels: usize, held: Option<Stood>) {
        if levels == 0 {
            self.part_view.still = None;
        }
        let Some(back) = self.part_view.backs.get(levels).cloned() else { return };
        self.part_view.backs.truncate(levels);
        self.part_view.still = None;
        self.look_back(back, held);
    }

    /// Holds a letter that was pressed. From a glyph that is open inside another one it goes on from here, with the letter under the
    /// pointer, and not from the view from before.
    pub(super) fn hold_pressed(&mut self, spot: Spot, cx: &mut PlaceCx<'_>) {
        if self.held_spot() != Some(spot) {
            self.part_view.backs.clear();
        }
        self.hold(spot, cx);
    }

    /// The place on the screen that the bar over what is open takes in this pass, with that of one that was just closed. No control
    /// of a line stands in it.
    pub(super) fn bar_place(&self) -> Option<Rect> {
        let closed = self.part_view.closed.map(|(bar, _)| bar);
        self.part_view.bar.into_iter().chain(closed).reduce(Rect::union)
    }

    /// Whether the bar would cover some of `rect`.
    pub(super) fn is_under_bar(&self, rect: Rect) -> bool {
        self.bar_place().is_some_and(|bar| bar.intersects(rect))
    }

    /// Goes back one level: the glyph over it is edited again, in the view from before, with the copy selected. `false` when
    /// nothing is open inside the held letter.
    pub(super) fn close_part(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let Some(step) = self.mine.part().map(|part| part.steps().last().cloned()) else { return false };
        self.act(cx, EditAct::ClosePart);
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

    /// Closes what is open inside the held letter, all levels at once, and edits the letter itself.
    pub(super) fn leave_part(&mut self, cx: &mut PlaceCx<'_>) {
        if self.has_part() {
            self.act(cx, EditAct::LeavePart);
            self.point_canvas(cx);
        }
    }

    /// Whether the held letter itself is in sight, as high as the font: its room in a line can be much higher.
    pub(super) fn glyph_shows(&self) -> bool {
        self.held().is_some_and(|(line, letter)| self.desk().intersects(self.on_screen(whole_glyph(line, letter))))
    }

    /// Brings the held letter into view where nothing of it shows; one alone comes to the middle.
    pub(super) fn keep_in_sight(&mut self) {
        if self.glyph_shows() || !self.desk().is_positive() {
            return;
        }
        if !self.is_apart() {
            self.reveal_held();
        } else if let Some(area) = self.held().map(|(line, letter)| whole_glyph(line, letter)) {
            let eye = self.centered(area, self.eye.zoom);
            self.frame(eye);
        }
    }

    /// Undo or Redo changed what is open: it shows already, in the held letter. A shape alone can reach far beyond that.
    pub(super) fn show_open(&mut self, cx: &PlaceCx<'_>) {
        let shows = self.open_area(cx).is_some_and(|area| self.desk().intersects(self.on_screen(area)));
        if !shows {
            self.keep_in_sight();
        }
    }

    /// A view in numbers is counted in the units of the glyph that is edited: `aim` in those of the held letter. `middle`: the point
    /// of the letter in the middle of the paper.
    pub(super) fn in_letter(&self, aim: Aim, middle: Point) -> Aim {
        let Some(by) = self.part_view.still.as_ref().filter(|_| self.has_part()).map(|still| still.by) else { return aim };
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
        let now = self.view_now();
        if let Some(back) = self.part_view.backs.first_mut() {
            *back = now;
            self.come_near(cx);
        }
    }
}

impl Edit {
    /// Opens the original of a copy inside its letter, with a tool that draws. A letter that has it and is not held is brought first.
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
