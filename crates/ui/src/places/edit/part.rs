//! What is open inside the held letter: the original of a copy that stands in it, as an accent in é, edited where the copy
//! stands. The line goes on holding the letter, and its view stays the letter's; the canvas edits the original, which is what the
//! window shows as the letter of this side ([`Canvas::open_name`]).
//!
//! [`Part`] says what is open and [`PartView`] how one looks at it. The place is worked out anew in every pass ([`walk`]) and
//! handed to the canvas with the glyph ([`Canvas::place_view`]). A copy in what is open opens one level deeper, and Escape leads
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
use glyphcraft_engine::components::placed::{At, PlacedCopy, copy_at, has_inverse};
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_tools::{Item, Selection};

use super::eye::Eye;
use super::{Canvas, Edit, Opened, drawing, letter_area};
use crate::canvas::camera::Placed;
use crate::canvas::tools::apply;
use crate::places::PlaceCx;
use crate::places::shared::pan::Aim;
use crate::places::shared::stand::Stand;

/// How many levels deep one can go: marks on marks on marks end long before.
const MAX_DEPTH: usize = 8;

/// A copy of a glyph that is asked for in place.
#[derive(Clone, Debug, PartialEq)]
pub struct PartAt {
    /// The glyph the copy is in: the held letter, what is open in it, or another letter, which is brought first.
    pub host: Arc<str>,
    /// The layer of `host`, by its id.
    pub layer: String,
    pub at: At,
    /// The original of the copy.
    pub base: Arc<str>,
}

/// One level: a copy in the glyph over it.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub at: At,
    /// The original, by which the copy is found where the order of the shapes is another one.
    pub base: Arc<str>,
}

impl Step {
    /// The copy in `layer`: at its place, else the only one there of the same original. `before`: the font before the change that
    /// is followed, which tells an original that has another name now from one that is gone.
    fn find(&self, font: &Font, layer: &Layer, before: Option<&Font>) -> Option<(At, PlacedCopy)> {
        let is = |copy: &PlacedCopy| *copy.glyph == *self.base;
        let here = copy_at(font, layer, self.at);
        if font.glyph(&self.base).is_none() {
            let renamed = |copy: &PlacedCopy| before.is_some_and(|before| before.glyph(&copy.glyph).is_none());
            return here.filter(renamed).map(|copy| (self.at, copy));
        }
        if let Some(copy) = here.filter(is) {
            return Some((self.at, copy));
        }
        let all: Vec<At> = match self.at {
            At::Shape(_) => (0..layer.shapes.len()).map(At::Shape).collect(),
            At::Hint(_) => (0..layer.info.hints.len()).map(At::Hint).collect(),
        };
        let mut same = all.into_iter().filter_map(|at| Some((at, copy_at(font, layer, at)?))).filter(|(_, copy)| is(copy));
        let only = same.next()?;
        same.next().is_none().then_some(only)
    }
}

/// What is open inside the held letter, from the copy in it on; the letter itself is what the line has. Plain data.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// A drawing of the letter other than the master's that the first copy is in. It counts while the line stands at its master.
    pub layer: Option<String>,
    /// Never empty.
    pub steps: Vec<Step>,
}

impl Part {
    /// The drawing of the letter `root` that the first copy is in, at the master `master`.
    fn layer_in<'f>(&self, root: &'f Glyph, master: &str) -> Option<&'f Layer> {
        let own = self.layer.as_deref().and_then(|id| root.layers.iter().find(|layer| layer.id == id && layer.master == master));
        own.or_else(|| root.layer(master))
    }
}

/// How one looks at a [`Part`]: no part of what is open.
#[derive(Default)]
pub(super) struct PartView {
    /// The view from before each level, to go back to.
    eyes: Vec<Eye>,
    /// The place as the canvas had it last. It stays while a tool drags: with an anchor the place comes from, the glyph would run
    /// away from under the pointer.
    still: Option<Affine>,
    /// A copy whose letter is still on its way.
    pub wanted: Option<PartAt>,
    /// The letter without what is open in it, while the canvas draws that.
    around: Option<around::Around>,
    /// The glyphs that use what is open.
    users: Option<bar::Users>,
    /// Where the bar over it stood on the screen in the last pass.
    bar: Option<egui::Rect>,
}

/// A glyph on the way, with the copy in it that is open.
struct Host<'f> {
    glyph: &'f Glyph,
    layer: &'f Layer,
    at: At,
    /// Its units to those of the letter.
    by: Affine,
}

/// The way from a letter through the copies of a [`Part`], as far as the font has them.
struct Walk<'f> {
    /// The letter, then each original that has a further one open in it.
    hosts: Vec<Host<'f>>,
    /// Those that were found, where they are now.
    steps: Vec<Step>,
    /// The units of the last original to those of the letter.
    by: Affine,
    /// The anchors of the last original that its place comes from.
    hangs: Vec<String>,
    /// It ended at a glyph without a drawing at the master, which says nothing about its copies.
    lacks: bool,
}

/// The drawing that a copy in `layer` shows of its original, which has copies of its own.
fn drawn<'f>(font: &'f Font, layer: &Layer, at: At, original: &str) -> Option<&'f Layer> {
    let original = font.glyph(original)?;
    let pinned = match at {
        At::Shape(shape) => match layer.shapes.get(shape)? {
            Shape::Component(component) => component.pinned_layer(original),
            _ => None,
        },
        At::Hint(_) => None,
    };
    pinned.or_else(|| original.layer(&layer.master))
}

fn walk<'f>(part: &Part, font: &'f Font, root: &str, master: &str, before: Option<&Font>) -> Walk<'f> {
    let (hosts, steps) = (Vec::with_capacity(part.steps.len()), Vec::with_capacity(part.steps.len()));
    let mut walk = Walk { hosts, steps, by: Affine::IDENTITY, hangs: Vec::new(), lacks: false };
    let mut host = font.glyph(root).and_then(|root| Some((&**root, part.layer_in(root, master)?)));
    for step in &part.steps {
        let Some((glyph, layer)) = host else {
            walk.lacks = true;
            break;
        };
        let Some((at, copy)) = step.find(font, layer, before) else { break };
        let by = walk.by * copy.by;
        // Several levels can shrink to nothing where each one alone does not.
        if !has_inverse(by) {
            break;
        }
        walk.hosts.push(Host { glyph, layer, at, by: walk.by });
        host = font.glyph(&copy.glyph).and_then(|original| Some((&**original, drawn(font, layer, at, &copy.glyph)?)));
        (walk.by, walk.hangs) = (by, copy.hangs);
        walk.steps.push(Step { at, base: Arc::from(copy.glyph) });
    }
    walk
}

impl Canvas {
    pub(super) fn has_part(&self) -> bool {
        self.part.is_some()
    }

    /// The glyph that is open inside the held letter: the one the canvas edits.
    pub fn open_name(&self) -> Option<&Arc<str>> {
        self.held_spot()?;
        self.part.as_ref()?.steps.last().map(|step| &step.base)
    }

    /// The glyph one works on: what is open inside the held letter, else that letter.
    pub fn edited_name(&self) -> Option<&Arc<str>> {
        self.open_name().or_else(|| self.held().map(|(_, letter)| &letter.name))
    }

    /// Where what is open stands in the held letter; `None` also between two drawings, and where one on the way has none.
    pub(super) fn placed(&self, font: &Font) -> Option<Placed> {
        let part = self.part.as_ref()?;
        let (line, letter) = self.held()?;
        let master = line.view.weight()?.drawn.as_deref()?;
        let walk = walk(part, font, &letter.name, master, None);
        if walk.steps.len() != part.steps.len() {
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
        app.tools.selection = Selection::new();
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
        let Some((line, letter)) = self.held() else { return false };
        let deeper = self.open_name() == Some(&wanted.host);
        if !deeper && letter.name != wanted.host {
            return false;
        }
        let own = line.view.weight().and_then(|weight| weight.drawn.as_deref()) != Some(wanted.layer.as_str());
        let mut part = match &self.part {
            Some(part) if deeper => part.clone(),
            _ => Part { layer: own.then(|| wanted.layer.clone()), steps: Vec::new() },
        };
        if part.steps.len() >= MAX_DEPTH {
            return false;
        }
        part.steps.push(Step { at: wanted.at, base: Arc::clone(&wanted.base) });
        let before = self.part.replace(part);
        if self.placed(&cx.view.doc.font).is_none() {
            self.part = before;
            return false;
        }
        let mut eye = self.eye;
        if !deeper {
            // Another copy of the letter: from there one goes back to the letter as it was seen before the first.
            eye = self.part_view.eyes.first().copied().unwrap_or(eye);
            self.part_view.eyes.clear();
        }
        self.part_view.eyes.push(eye);
        self.part_view.still = None;
        self.tell(cx);
        self.point_canvas(cx);
        self.come_near(cx);
        true
    }

    /// Whether a point of the screen is on the bar over what is open. It lies over the labels of the lines.
    pub(super) fn is_on_part_bar(&self, at: egui::Pos2) -> bool {
        self.has_part() && self.part_view.bar.is_some_and(|bar| bar.contains(at))
    }

    /// Goes back one level: the glyph over it is edited again, in the view from before, with the copy selected. `false` when
    /// nothing is open inside the held letter.
    pub(super) fn close_part(&mut self, cx: &mut PlaceCx<'_>) -> bool {
        let Some(part) = &mut self.part else { return false };
        let step = part.steps.pop();
        if part.steps.is_empty() {
            self.part = None;
        }
        self.part_view.still = None;
        if let Some(eye) = self.part_view.eyes.pop() {
            self.frame(eye);
        }
        self.tell(cx);
        self.point_canvas(cx);
        // The copy is no shape of the background, which the canvas may show. What is locked drops out of the selection in the next
        // pass, whoever selects it.
        let app = cx.old_window();
        app.tools.selection = Selection::from_items(step.filter(|_| !app.view.edit_background).map(|step| match step.at {
            At::Shape(shape) => Item::Shape(shape),
            At::Hint(hint) => Item::Hint(hint),
        }));
        true
    }

    /// Nothing is open inside the held letter any more. The view stays, and the canvas goes on in the next pass to what is held
    /// then; [`Canvas::leave_part`] takes it to the held letter at once.
    pub fn drop_part(&mut self) {
        self.part = None;
        self.part_view.eyes.clear();
        self.part_view.still = None;
    }

    /// Closes what is open inside the held letter, all levels at once, and edits the letter itself.
    pub(super) fn leave_part(&mut self, cx: &mut PlaceCx<'_>) {
        if self.part.is_some() {
            self.drop_part();
            self.tell(cx);
            self.point_canvas(cx);
        }
    }

    /// Follows a change of the font or of the weight: keeps the levels that are still there. Where a glyph on the way has no
    /// drawing, and between two drawings, all of them stay. `before`: as for [`Step::find`].
    pub(super) fn tend_part(&mut self, font: &Font, before: Option<&Font>) {
        let (Some(part), Some((line, letter))) = (&self.part, self.held()) else { return };
        let Some(master) = line.view.weight().and_then(|weight| weight.drawn.as_deref()) else { return };
        // The letter itself may have another name now, which the line shows in the next pass.
        let Some(root) = font.glyph(&letter.name) else { return };
        let walk = walk(part, font, &letter.name, master, before);
        if walk.lacks {
            return;
        }
        let layer = part.layer.clone().filter(|id| root.layers.iter().any(|layer| layer.id == *id && layer.master == master));
        if walk.steps.is_empty() {
            self.drop_part();
            return;
        }
        self.part_view.eyes.truncate(walk.steps.len());
        self.part = Some(Part { layer, steps: walk.steps });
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
        self.canvas.wait_no_more();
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
        self.canvas.part_view.wanted = Some(wanted);
        self.open_wanted(cx);
    }

    /// Opens the copy whose letter was on its way, once it is held.
    pub(super) fn open_wanted(&mut self, cx: &mut PlaceCx<'_>) {
        let Some(wanted) = self.canvas.part_view.wanted.take() else { return };
        if self.canvas.open_part(&wanted, cx) {
            return;
        }
        if self.canvas.whole {
            // The letter has no such copy here any more, or one goes no deeper: the original opens as a letter of its own.
            self.bring_letter(&wanted.base, cx);
        } else {
            self.canvas.part_view.wanted = Some(wanted);
        }
    }
}
