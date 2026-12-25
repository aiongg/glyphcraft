//! What is open inside the held letter: the original of a copy that stands in it, as an accent in é or a serif on n, edited where
//! the copy stands. The line goes on holding the letter, and its view stays the letter's; the canvas edits the original, which is what the
//! window shows as the letter of this side ([`Canvas::open_name`]).
//!
//! [`Part`] says what is open and [`PartView`] how one looks at it. The place is worked out anew in every pass ([`walk`]) and
//! handed to the canvas with the glyph ([`Canvas::place_view`]). A copy in what is open opens one level deeper, and Escape leads
//! back level by level ([`Canvas::close_part`]).
//!
//! A copy that is no picture of its original, such as a serif that is bent to a leaning stem, can't be drawn on where it stands. Its
//! original shows alone: as it is drawn, with its origin at the node the copy is on ([`stands_alone`]), and without the letters.
//!
//! Which of the two it is ([`opens`]) is asked when a copy is opened and at each other weight, not while one draws: a serif whose
//! end is dragged off the stem would jump in one's hand. In between it stays as it is, also while it has no place.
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

use craft::behavior::kurbo::{Affine, Point, Rect as Area};
use egui::Rect;
use glyphcraft_engine::components::placed::{At, Opens, PlacedCopy, attached_copies, copy_at, has_inverse, opens, stands_alone};
use glyphcraft_engine::model::glyphdata::GlyphData;
use glyphcraft_model::attach::used_glyph;
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_tools::{Item, Selection};

use super::alone::Stood;
use super::eye::{Eye, ZOOM};
use super::texts::Spot;
use super::{Canvas, Edit, Opened, drawing, whole_glyph};
use crate::canvas::camera::Placed;
use crate::canvas::tools::apply;
use crate::places::PlaceCx;
use crate::places::shared::doc::Doc;
use crate::places::shared::pan::Aim;
use crate::places::shared::stand::Stand;

/// How many levels deep one can go: marks on marks on marks end long before.
const MAX_DEPTH: usize = 8;

/// A copy of a glyph whose original is asked for.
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
    /// The original, by which the copy is found where the order of the shapes or of the hints is another one.
    pub base: Arc<str>,
}

/// The original that the copy at `at` names, which may have no place.
fn named(layer: &Layer, at: At) -> Option<&str> {
    match at {
        At::Shape(shape) => match layer.shapes.get(shape)? {
            Shape::Component(component) => Some(component.glyph.as_str()),
            _ => None,
        },
        At::Hint(hint) => Some(used_glyph(layer.info.hints.get(hint)?)?.1),
    }
}

impl Step {
    /// Where the copy is in `layer`: at its place, else at that of the only one there of the same original. `before`: the font before
    /// the change that is followed, which tells an original that has another name now from one that is gone.
    fn find(&self, font: &Font, layer: &Layer, before: Option<&Font>) -> Option<At> {
        if font.glyph(&self.base).is_none() {
            let renamed = |name: &&str| font.glyph(name).is_some() && before.is_some_and(|before| before.glyph(name).is_none());
            return named(layer, self.at).filter(renamed).map(|_| self.at);
        }
        let is = |at: At| named(layer, at) == Some(&*self.base);
        if is(self.at) {
            return Some(self.at);
        }
        let all: Vec<At> = match self.at {
            At::Shape(_) => (0..layer.shapes.len()).map(At::Shape).collect(),
            At::Hint(_) => (0..layer.info.hints.len()).map(At::Hint).collect(),
        };
        let mut same = all.into_iter().filter(|at| is(*at));
        let only = same.next()?;
        same.next().is_none().then_some(only)
    }
}

/// The attachments of one drawing, each with its place.
type Attached = Rc<Vec<(At, PlacedCopy)>>;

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

/// A view to go back to. The lines can be laid out anew while something is open, as when Undo takes another line spacing back, and the
/// same place on the canvas is another one of the text then. So it knows where the letter stood in it.
#[derive(Clone, Debug)]
struct Back {
    eye: Eye,
    letter: Option<Stood>,
    /// The letter was in sight.
    shows: bool,
}

/// How one looks at a [`Part`]: no part of what is open.
#[derive(Default)]
pub(super) struct PartView {
    /// The view from before each level.
    backs: Vec<Back>,
    /// The place as the canvas had it last. It stays while a tool drags: with an anchor or an end node the place comes from, the
    /// glyph would run away from under the pointer, and halfway a serif may fit nowhere.
    still: Option<Placed>,
    /// The glyph data the window read last. A change of the font is told before the window reads it anew.
    data: Option<Arc<GlyphData>>,
    /// The master at which the levels were asked last how they open.
    asked: Option<String>,
    /// What each level answered: `true` for one that shows alone.
    alone: Vec<bool>,
    fits: Fits,
    /// A copy whose letter is still on its way.
    pub wanted: Option<PartAt>,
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
    /// It ended at a copy that is there and has no place, such as one that can't be fitted.
    unplaced: bool,
    /// Which of the steps show alone.
    alone: Vec<bool>,
}

/// How the copies on the way show.
#[derive(Clone, Copy)]
struct Asked<'a> {
    /// The levels that were asked before, as they answered: alone where it is `true`. They keep to that.
    kept: &'a [bool],
    /// For the others. Without it every copy counts as one of a glyph that has no place in text.
    data: Option<&'a GlyphData>,
}

/// An original as it shows on the way.
struct Shown {
    glyph: String,
    /// Its units to those of the letter.
    by: Affine,
    hangs: Vec<String>,
    alone: bool,
}

impl Asked<'_> {
    /// How the original of the copy that is open in `host` shows; `None` where it has no place, and for one that opens in the line.
    fn shows(self, font: &Arc<Font>, host: &Host<'_>, level: usize, fits: &Fits) -> Option<Shown> {
        let over = || {
            let copy = match host.at {
                At::Shape(_) => copy_at(font, host.layer, host.at)?,
                At::Hint(_) => fits.of(font, host.glyph, host.layer).iter().find(|(at, _)| *at == host.at)?.1.clone(),
            };
            // Several levels can shrink to nothing where each one alone does not.
            let by = host.by * copy.by;
            has_inverse(by).then_some(Shown { glyph: copy.glyph, by, hangs: copy.hangs, alone: false })
        };
        let alone = || {
            let copy = stands_alone(font, host.layer, host.at)?;
            let by = copy.by(host.by);
            has_inverse(by).then_some(Shown { glyph: copy.glyph, by, hangs: copy.hangs, alone: true })
        };
        match self.kept.get(level) {
            Some(false) => over(),
            Some(true) => alone(),
            None => match self.data.map_or(Opens::InPlace, |data| opens(font, data, host.layer, host.at)) {
                Opens::InPlace => over().or_else(alone),
                Opens::Alone => alone(),
                Opens::InLine => None,
            },
        }
    }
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

fn walk<'f>(part: &Part, font: &'f Arc<Font>, root: &str, master: &str, before: Option<&Font>, asked: Asked<'_>, fits: &Fits) -> Walk<'f> {
    let count = part.steps.len();
    let mut walk = Walk {
        hosts: Vec::with_capacity(count),
        steps: Vec::with_capacity(count),
        by: Affine::IDENTITY,
        hangs: Vec::new(),
        lacks: false,
        unplaced: false,
        alone: Vec::with_capacity(count),
    };
    let mut host = font.glyph(root).and_then(|root| Some((&**root, part.layer_in(root, master)?)));
    for (level, step) in part.steps.iter().enumerate() {
        let Some((glyph, layer)) = host else {
            walk.lacks = true;
            break;
        };
        let Some(at) = step.find(font, layer, before) else { break };
        let here = Host { glyph, layer, at, by: walk.by };
        let Some(shown) = asked.shows(font, &here, level, fits) else {
            walk.unplaced = named(layer, at) == Some(&*step.base);
            break;
        };
        host = font.glyph(&shown.glyph).and_then(|original| Some((&**original, drawn(font, layer, at, &shown.glyph)?)));
        walk.hosts.push(here);
        walk.alone.push(shown.alone);
        (walk.by, walk.hangs) = (shown.by, shown.hangs);
        walk.steps.push(Step { at, base: Arc::from(shown.glyph) });
    }
    walk
}

impl Canvas {
    pub(super) fn has_part(&self) -> bool {
        self.part.is_some()
    }

    /// Whether what is open shows alone, or stands in a glyph that does. Where the canvas draws it, no letter shows
    /// ([`Canvas::shows_shape_alone`]).
    fn is_shape_alone(&self) -> bool {
        self.has_part() && self.part_view.alone.contains(&true)
    }

    /// How the levels showed when they were asked last.
    fn kept(&self) -> Asked<'_> {
        Asked { kept: &self.part_view.alone, data: None }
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
    pub(super) fn placed(&self, font: &Arc<Font>) -> Option<Placed> {
        let part = self.part.as_ref()?;
        let (line, letter) = self.held()?;
        let master = line.view.weight()?.drawn.as_deref()?;
        let walk = walk(part, font, &letter.name, master, None, self.kept(), &self.part_view.fits);
        if walk.steps.len() != part.steps.len() {
            return None;
        }
        let glyph = walk.steps.last()?.base.to_string();
        Some(Placed { root: letter.name.to_string(), path: walk.steps.iter().map(|step| step.at).collect(), glyph, by: walk.by, hangs: walk.hangs })
    }

    /// Whether the line stands at the weight at which what is open was asked for last. There a copy that can't be fitted for the
    /// moment, as a shape that was emptied to be drawn again, keeps its last place.
    fn keeps_place(&self) -> bool {
        let drawn = self.held().and_then(|(line, _)| line.view.weight()?.drawn.as_deref());
        drawn.is_some() && drawn == self.part_view.asked.as_deref()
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
        app.tools.selection = Selection::new();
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
        let Some((line, letter)) = self.held() else { return false };
        let deeper = self.open_name() == Some(&wanted.host);
        if !deeper && letter.name != wanted.host {
            return false;
        }
        let master = line.view.weight().and_then(|weight| weight.drawn.clone());
        let own = master.as_deref() != Some(wanted.layer.as_str());
        let mut part = match &self.part {
            Some(part) if deeper => part.clone(),
            _ => Part { layer: own.then(|| wanted.layer.clone()), steps: Vec::new() },
        };
        if part.steps.len() >= MAX_DEPTH {
            return false;
        }
        part.steps.push(Step { at: wanted.at, base: Arc::clone(&wanted.base) });
        // The levels over it stay as they are.
        let kept = if deeper { self.part_view.alone.clone() } else { Vec::new() };
        let before = self.part.replace(part);
        let Some(alone) = self.opens_here(&kept, &cx.view.doc) else {
            self.part = before;
            return false;
        };
        self.part_view.alone = alone;
        let mut back = self.view_now();
        if !deeper {
            // Another copy of the letter: from there one goes back to the letter as it was seen before the first.
            back = self.part_view.backs.first().cloned().unwrap_or(back);
            self.part_view.backs.clear();
            self.part_view.asked = master;
        }
        self.part_view.backs.push(back);
        self.part_view.still = None;
        self.tell(cx);
        self.point_canvas(cx);
        self.come_near(cx);
        true
    }

    /// Which of the levels show alone at this weight, those in `kept` as they did; `None` where one doesn't open inside the letter.
    fn opens_here(&self, kept: &[bool], doc: &Doc) -> Option<Vec<bool>> {
        let (part, (line, letter)) = (self.part.as_ref()?, self.held()?);
        let master = line.view.weight()?.drawn.as_deref()?;
        let asked = Asked { kept, data: doc.data.as_deref() };
        let walk = walk(part, &doc.font, &letter.name, master, None, asked, &self.part_view.fits);
        (walk.steps.len() == part.steps.len()).then_some(walk.alone)
    }

    fn view_now(&self) -> Back {
        Back { eye: self.eye, letter: self.stood(), shows: self.glyph_shows() }
    }

    /// Looks at the canvas as in `back`, with the letter where it stood on the screen, at the same zoom. One glyph alone keeps its size
    /// there as well ([`Canvas::settle_alone`]). A letter that was in sight is so again, also on a paper that got smaller, and so is
    /// another one that is held in its place.
    fn look_back(&mut self, back: Back) {
        let (mut eye, held) = (back.eye, self.stood());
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

    /// Closes the levels from the first `levels` on. This is the only way one closes, whatever closes it: the view is the one from
    /// before the first of them was opened, since what was open may have been so near that nothing else is in sight there.
    fn close_to(&mut self, levels: usize) {
        let back = self.part_view.backs.get(levels).cloned();
        self.part_view.backs.truncate(levels);
        self.part_view.alone.truncate(levels);
        self.part_view.still = None;
        if levels == 0 {
            self.part = None;
        } else if let Some(part) = &mut self.part {
            part.steps.truncate(levels);
        }
        if let Some(back) = back {
            self.look_back(back);
        }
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
        let Some(part) = &self.part else { return false };
        let (step, levels) = (part.steps.last().cloned(), part.steps.len());
        self.close_to(levels.saturating_sub(1));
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

    /// Nothing is open inside the held letter any more, and the view is the one from before. The canvas goes on in the next pass to
    /// what is held then; [`Canvas::leave_part`] takes it to the held letter at once.
    pub fn drop_part(&mut self) {
        self.close_to(0);
    }

    /// As [`Canvas::drop_part`], before another letter is edited. That one may be the glyph that was open, by itself now.
    pub(super) fn give_way(&mut self, cx: &mut PlaceCx<'_>) {
        if self.has_part() {
            self.drop_part();
            cx.old_window().view.placed = None;
        }
    }

    /// Closes what is open inside the held letter, all levels at once, and edits the letter itself.
    pub(super) fn leave_part(&mut self, cx: &mut PlaceCx<'_>) {
        if self.part.is_some() {
            self.drop_part();
            self.tell(cx);
            self.point_canvas(cx);
        }
    }

    /// [`Canvas::follow_part`] in a pass, with the font as the window read it.
    pub(super) fn tend_part(&mut self, doc: &Doc, drags: bool) {
        self.part_view.data.clone_from(&doc.data);
        self.follow_part(&doc.font, None, drags);
    }

    /// Follows a change of the font or of the weight: keeps the levels that are still there. At another weight each is asked anew
    /// whether it opens in place or alone. Where a glyph on the way has no drawing, and between two drawings, all of them stay.
    /// `before`: as for [`Step::find`]. `drags`: a tool may be dragging, so a copy that has no place now may have one again in the
    /// next step.
    pub(super) fn follow_part(&mut self, font: &Arc<Font>, before: Option<&Font>, drags: bool) {
        let (Some(part), Some((line, letter))) = (&self.part, self.held()) else { return };
        let Some(master) = line.view.weight().and_then(|weight| weight.drawn.as_deref()) else { return };
        // The letter itself may have another name now, which the line shows in the next pass.
        let Some(root) = font.glyph(&letter.name) else { return };
        let same = self.part_view.asked.as_deref() == Some(master);
        let kept: &[bool] = if same { &self.part_view.alone } else { &[] };
        let asked = Asked { kept, data: self.part_view.data.as_deref() };
        let walk = walk(part, font, &letter.name, master, before, asked, &self.part_view.fits);
        // At the same weight the shape stays open while it has no place: what is drawn next goes into it, not into the letter.
        if walk.lacks || (walk.unplaced && (drags || same)) {
            return;
        }
        let now = (!same).then(|| master.to_string());
        let layer = part.layer.clone().filter(|id| root.layers.iter().any(|layer| layer.id == *id && layer.master == master));
        let (all, steps, alone) = (part.steps.len(), walk.steps, walk.alone);
        if now.is_some() {
            self.part_view.asked = now;
        }
        if steps.is_empty() {
            self.drop_part();
            return;
        }
        if steps.len() < all {
            self.close_to(steps.len());
        }
        self.part_view.alone = alone;
        self.part = Some(Part { layer, steps });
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
