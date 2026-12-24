//! The section "Corner" of a node: sharp, round, with an ink trap, open or with a loop.
//!
//! A kind is tried on the corner as a change that stays open: another size or kind starts from the drawing as it was, and
//! Sharp takes it back. While it is open the form shows the corner as it was ([`Corners::tend`]), and the first thing done
//! elsewhere keeps it. The outline stores points and not how they came about: a corner made earlier can be made sharp again,
//! and has a size while its shape is still that of a round or an open corner
//! ([`corner_sizes`]). A corner goes to every master that matches, since it adds points.

use std::rc::Rc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Key, Modifiers, Order, Ui};
use glyphcraft_engine::cmd::corner_helpers::{default_ink_trap_width, default_loop_size};
use glyphcraft_engine::cmd::corner_sizes::{self, EarlierCorner};
use glyphcraft_engine::pathops::find_open_corners;
use glyphcraft_model::{Layer, LayerSide, Path};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::hand::{Hand, batch, step};
use super::nodes::{NodeWords, is_end, is_still, matched, node_of};
use crate::places::PlaceCx;
use crate::places::edit::Canvas;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Number, Section, Segment, Slider, Turn, follow, one, segments};

/// A round corner begins with this part of the em as its radius.
const RADIUS: f64 = 0.04;
/// The largest size of a kind that has no end of its own, as a part of the em.
const FAR: f64 = 0.2;
/// The sizes of an earlier corner in two masters are the same when they are this close: each is measured on points that
/// stand on the grid.
const CLOSE: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Round,
    Trap,
    Open,
    Loop,
}

const SHAPES: [Shape; 4] = [Shape::Round, Shape::Trap, Shape::Open, Shape::Loop];

impl Shape {
    fn icon(self) -> Icon {
        match self {
            Shape::Round => Icon::Round,
            Shape::Trap => Icon::Trap,
            Shape::Open => Icon::OpenCorner,
            Shape::Loop => Icon::Loop,
        }
    }

    fn name(self, words: &NodeWords) -> &str {
        match self {
            Shape::Round => words.round.as_str(),
            Shape::Trap => words.trap.as_str(),
            Shape::Open => words.open_corner.as_str(),
            Shape::Loop => words.loop_corner.as_str(),
        }
    }

    /// The command that makes it, and the name its size has there.
    fn command(self) -> (&'static str, &'static str) {
        match self {
            Shape::Round => ("filter.roundCorners", "radius"),
            Shape::Trap => ("path.makeInkTrap", "width"),
            Shape::Open => ("path.openCorner", "overlap"),
            Shape::Loop => ("path.loopCorner", "size"),
        }
    }

    /// The size from which on the corner `node` changes no more, for a kind that has one.
    fn end(self, path: &Path, node: usize) -> Option<f64> {
        match self {
            Shape::Round => corner_sizes::largest_radius(path, node),
            Shape::Trap => corner_sizes::largest_ink_trap(path, node),
            Shape::Open | Shape::Loop => None,
        }
    }

    /// The size it begins with.
    fn usual(self, hand: &Hand) -> f64 {
        let font = hand.font();
        let master = hand.layer().and_then(|layer| font.master(&layer.master).or_else(|_| font.default_master()).ok());
        let size = match (self, master) {
            (Shape::Trap, Some(master)) => default_ink_trap_width(font, master),
            (Shape::Open | Shape::Loop, Some(master)) => default_loop_size(font, master),
            _ => em(hand) * RADIUS,
        };
        size.round().max(1.0)
    }
}

fn em(hand: &Hand) -> f64 {
    f64::from(hand.font().units_per_em.max(1))
}

/// The largest size of a corner that ends at `end`, for one that is at `size` now.
fn most(end: Option<f64>, hand: &Hand, size: f64) -> f64 {
    // The end is measured through an angle: 200 may come as a little less.
    end.map_or(em(hand) * FAR, |end| (end + 1e-6).floor()).max(size).max(2.0)
}

/// The masters whose path `shape` takes the corner too, with the drawing that shows first.
fn layers(hand: &Hand) -> Vec<String> {
    matched(hand).iter().map(|layer| layer.id.clone()).collect()
}

/// A corner that is being made: the change is open.
struct Cut {
    /// The drawing as it was, with the corner selected.
    before: Rc<Hand>,
    layers: Vec<String>,
    at: (usize, usize),
    shape: Shape,
    size: f64,
    /// The size as the hand took hold of it.
    begun: f64,
}

impl Cut {
    fn end(&self, shape: Shape) -> Option<f64> {
        shape.end(self.before.path(self.at.0)?, self.at.1)
    }

    /// The whole change, from the drawing as it was.
    fn command(&self, words: &NodeWords) -> CommandRef {
        let (id, size) = self.shape.command();
        let extra = json!({ "points": [[self.at.0, self.at.1]], size: self.size });
        batch(self.shape.name(words), self.layers.iter().map(|layer| step(id, self.before.on(layer, &extra))).collect())
    }
}

/// A corner made earlier, one of whose ends is selected.
#[derive(Clone)]
struct Earlier {
    kind: Shape,
    path: usize,
    /// The ends of its arc or its short side.
    ends: (usize, usize),
    corner: EarlierCorner,
    /// The drawings that have it in the same size.
    layers: Vec<String>,
}

impl Earlier {
    fn of(hand: &Hand, kind: Shape, path: usize, ends: (usize, usize)) -> Option<Earlier> {
        let measured = |layer: &Layer| {
            let path = layer.path(path)?;
            match kind {
                Shape::Round => corner_sizes::earlier_round(hand.font(), path, ends.1),
                Shape::Open => corner_sizes::earlier_open(hand.font(), path, ends.0, ends.1),
                Shape::Trap | Shape::Loop => None,
            }
        };
        let corner = measured(hand.layer()?)?;
        let same = |other: EarlierCorner| other.node == corner.node && (other.size - corner.size).abs() <= CLOSE;
        let layers = matched(hand).into_iter().filter(|layer| measured(layer).is_some_and(same)).map(|layer| layer.id.clone()).collect();
        Some(Earlier { kind, path, ends, corner, layers })
    }

    /// The corner made sharp and cut again with `size`.
    fn command(&self, hand: &Hand, size: f64, words: &NodeWords) -> CommandRef {
        let (sharp, was) = match self.kind {
            Shape::Round => ("path.replaceWithCorner", json!({ "segments": [[self.path, self.ends.1]] })),
            _ => ("path.reconnectNodes", json!({ "points": [[self.path, self.ends.0], [self.path, self.ends.1]] })),
        };
        let (id, name) = self.kind.command();
        let again = json!({ "points": [[self.path, self.corner.node]], name: size });
        let steps: Vec<Value> = self.layers.iter().flat_map(|layer| [step(sharp, hand.on(layer, &was)), step(id, hand.on(layer, &again))]).collect();
        batch(self.kind.name(words), steps)
    }
}

/// What the selected node is as a corner.
enum Found {
    /// A corner that can take a kind.
    Sharp,
    /// An end of the short side of an open corner.
    Open(usize, usize),
    /// An end of the arc of a round corner.
    Round(Earlier),
    Nothing,
}

impl Found {
    fn of(hand: &Hand, (shape, node): (usize, usize)) -> Found {
        let Some((path, smooth)) = hand.path(shape).and_then(|path| Some((path, path.nodes.get(node)?.smooth))) else { return Found::Nothing };
        if hand.side != LayerSide::Foreground {
            return Found::Nothing;
        }
        let segs = path.segments();
        if smooth {
            let is_smooth = |n: usize| path.nodes.get(n).is_some_and(|n| n.smooth);
            let mut arcs = segs.iter().filter(|s| !s.is_line() && (s.start == node || s.end == node) && is_smooth(s.start) && is_smooth(s.end));
            return arcs.find_map(|s| Earlier::of(hand, Shape::Round, shape, (s.start, s.end))).map_or(Found::Nothing, Found::Round);
        }
        let corners = find_open_corners(path.closed, &segs);
        if let Some(short) = corners.iter().filter_map(|c| segs.get(c.mid)).find(|s| s.start == node || s.end == node) {
            return Found::Open(short.start, short.end);
        }
        if is_end(path, node) { Found::Nothing } else { Found::Sharp }
    }
}

/// What the section keeps from pass to pass.
#[derive(Default)]
pub(super) struct Corners {
    cut: Option<Cut>,
    /// The corner made earlier whose size is dragged, as it was, and the size it has now.
    resized: Option<(Earlier, f64)>,
    /// The sizes used last in the font with this id.
    used: (Option<u64>, Vec<(Shape, f64)>),
}

impl Corners {
    /// Nothing one can take back is open any more.
    pub(super) fn settle(&mut self) {
        self.cut = None;
        self.resized = None;
    }

    /// Whether a corner is being made, for which the form stays although nothing is selected. It ends once something else
    /// is selected or shows.
    pub(super) fn tend(&mut self, canvas: &Canvas, cx: &mut PlaceCx<'_>) -> bool {
        let Some(cut) = &self.cut else { return false };
        if !cx.changing() {
            self.cut = None;
            return false;
        }
        let before = Rc::clone(&cut.before);
        let same = Hand::of(Some(canvas), cx)
            .is_some_and(|now| now.glyph == before.glyph && now.layer_id == before.layer_id && now.side == before.side && now.selection.is_empty());
        if !same {
            cx.commit();
            self.cut = None;
        }
        same
    }

    /// The drawing as it was before the corner that is being made. A press outside the panel keeps the corner, Escape takes
    /// it back.
    pub(super) fn before(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) -> Option<Rc<Hand>> {
        let before = Rc::clone(&self.cut.as_ref()?.before);
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.take_back(cx);
        } else {
            let at = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
            let below = |at: egui::Pos2| ui.ctx().layer_id_at(at).is_none_or(|layer| layer.order == Order::Background);
            if at.is_some_and(|at| !ui.clip_rect().contains(at) && below(at)) {
                cx.commit();
                self.cut = None;
            }
        }
        Some(before)
    }

    /// The corner is as it was, and selected.
    fn take_back(&mut self, cx: &mut PlaceCx<'_>) {
        if let Some(cut) = self.cut.take() {
            cx.cancel();
            cx.old_window().tools.selection = Selection::from_items([Item::Point(cut.at.0, cut.at.1)]);
        }
    }

    fn size(&mut self, shape: Shape, hand: &Hand) -> f64 {
        let font = Some(hand.doc.id);
        if self.used.0 != font {
            self.used = (font, Vec::new());
        }
        self.used.1.iter().find(|(kind, _)| *kind == shape).map_or_else(|| shape.usual(hand), |(_, size)| *size)
    }

    fn keep(&mut self, shape: Shape, size: f64) {
        self.used.1.retain(|(kind, _)| *kind != shape);
        self.used.1.push((shape, size));
    }

    /// The section of the node that is selected in `hand`, the drawing as it was while a corner is being made. For a smooth
    /// node it shows only where that ends a round corner.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Rc<Hand>) {
        let Some(at) = node_of(hand) else { return };
        if !cx.changing() {
            self.resized = None;
        }
        let words = Env::of(ui).words::<NodeWords>();
        let found = if self.cut.is_some() { Found::Sharp } else { Found::of(hand, at) };
        let smooth = hand.path(at.0).and_then(|path| path.nodes.get(at.1)).is_some_and(|node| node.smooth);
        if smooth && self.resized.is_none() && !matches!(found, Found::Round(_)) {
            return;
        }
        // `None` in it is a sharp corner.
        let now: Option<Option<Shape>> = match (&self.cut, &self.resized, &found) {
            (Some(cut), ..) => Some(Some(cut.shape)),
            (_, Some((earlier, _)), _) => Some(Some(earlier.kind)),
            (.., Found::Sharp) => Some(None),
            (.., Found::Open(..)) => Some(Some(Shape::Open)),
            (.., Found::Round(_)) => Some(Some(Shape::Round)),
            (.., Found::Nothing) => None,
        };
        let still = is_still(hand, at);
        let free = !still && matches!(found, Found::Sharp);
        Section::new("node.corner", words.corner_kinds.as_str()).show(ui, cx, |ui, cx| {
            let sharp = Segment::icon(None, Icon::Sharp, words.sharp.as_str()).off(still || matches!(found, Found::Nothing));
            let kinds = SHAPES.map(|shape| Segment::icon(Some(shape), shape.icon(), shape.name(&words)).off(!free));
            let all: Vec<Segment<'_, Option<Shape>>> = std::iter::once(sharp).chain(kinds).collect();
            let rect = one(ui);
            match segments(ui, rect, now, &all) {
                Some(None) if self.cut.is_some() => self.take_back(cx),
                Some(None) => sharpen(cx, hand, at.0, &found, &words),
                Some(Some(shape)) => self.make(shape, cx, hand, at, &words),
                None if self.cut.is_some() => self.cut_size(ui, cx, &words),
                None => self.earlier_size(ui, cx, hand, (at.0, still), found, &words),
            }
        });
    }

    /// Tries `shape` on the corner `at`, or on the one that is being made.
    fn make(&mut self, shape: Shape, cx: &mut PlaceCx<'_>, hand: &Rc<Hand>, at: (usize, usize), words: &NodeWords) {
        let size = self.size(shape, hand);
        let fresh = self.cut.is_none();
        let before = Rc::clone(hand);
        let cut = self.cut.get_or_insert_with(|| Cut { layers: layers(hand), before, at, shape, size, begun: size });
        cut.shape = shape;
        cut.size = size.min(most(cut.end(shape), hand, 1.0));
        cut.begun = cut.size;
        if fresh {
            cx.begin(shape.name(words));
            // The points have other numbers now; the corner is selected again when the change is taken back.
            cx.old_window().tools.selection = Selection::new();
        }
        cx.preview(cut.command(words));
    }

    /// The size of the corner that is being made.
    fn cut_size(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, words: &NodeWords) {
        let Some(cut) = &mut self.cut else { return };
        let turn = slider(ui, words, cut.size, most(cut.end(cut.shape), &cut.before, cut.size), cut.shape.usual(&cut.before), false);
        match turn {
            None => return,
            Some(Turn::Begin) => {
                cut.begun = cut.size;
                return;
            }
            Some(Turn::To(size) | Turn::Done(size) | Turn::Put(size)) => cut.size = size,
            Some(Turn::Back) => cut.size = cut.begun,
        }
        cx.preview(cut.command(words));
        let (shape, size) = (cut.shape, cut.size);
        self.keep(shape, size);
    }

    /// The size of a corner made earlier. Its points keep their numbers, so its end stays selected.
    fn earlier_size(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, (path, still): (usize, bool), found: Found, words: &NodeWords) {
        let found = match found {
            Found::Round(earlier) => Some(earlier),
            Found::Open(start, end) => Earlier::of(hand, Shape::Open, path, (start, end)),
            Found::Sharp | Found::Nothing => None,
        };
        // While the size changes the drawing shows the new corner; the change starts from the old one.
        let now = self.resized.clone().or_else(|| {
            let earlier = found?;
            let size = earlier.corner.size;
            Some((earlier, size))
        });
        let Some((earlier, size)) = now else { return };
        let most = most(earlier.corner.largest, hand, size);
        let Some(turn) = slider(ui, words, size, most, earlier.kind.usual(hand), still) else { return };
        follow(cx, earlier.kind.name(words), turn, |size| earlier.command(hand, size, words));
        self.resized = match turn {
            Turn::Begin => Some((earlier, size)),
            Turn::To(size) => Some((earlier, size)),
            Turn::Done(_) | Turn::Put(_) | Turn::Back => None,
        };
    }
}

fn slider(ui: &mut Ui, words: &NodeWords, size: f64, most: f64, usual: f64, off: bool) -> Option<Turn<f64>> {
    let number = Number::new(words.corner_size.as_str(), Some(size)).range(1.0..=most).off(off);
    Slider::new(number).usual(usual.min(most), words.reset.as_str()).show(ui)
}

/// Makes an open or a round corner of the path `shape` sharp, in every master that has it.
fn sharpen(cx: &mut PlaceCx<'_>, hand: &Hand, shape: usize, found: &Found, words: &NodeWords) {
    let (id, extra, node) = match found {
        Found::Open(start, end) => {
            let node = Earlier::of(hand, Shape::Open, shape, (*start, *end)).map(|earlier| earlier.corner.node);
            ("path.eraseOpenCorners", json!({ "points": [[shape, start], [shape, end]] }), node)
        }
        Found::Round(earlier) => ("path.replaceWithCorner", json!({ "segments": [[shape, earlier.ends.1]] }), Some(earlier.corner.node)),
        Found::Sharp | Found::Nothing => return,
    };
    cx.edit(hand.each(words.sharp.as_str(), &matched(hand), id, &extra));
    cx.old_window().tools.selection = Selection::from_items(node.map(|node| Item::Point(shape, node)));
}
