//! The kinds a corner can have: sharp, round, with an ink trap, open or with a loop.
//!
//! A kind is tried on the held corners in every weight as a change that stays open: another size or kind starts from the
//! drawing as it was, and sharp takes it back. The first thing done elsewhere keeps it. The outline stores points and not
//! how they came about: a corner made earlier can be made sharp again, and has a size while its shape is still that of a
//! round or an open corner ([`corner_sizes`]).

use std::collections::BTreeSet;

use craft::ui::runtime::commands::CommandRef;
use egui::{Key, Modifiers, Order, Ui};
use glyphcraft_engine::cmd::corner_helpers::{default_ink_trap_width, default_loop_size};
use glyphcraft_engine::cmd::corner_sizes::{self, EarlierCorner};
use glyphcraft_engine::pathops::find_open_corners;
use glyphcraft_model::{Layer, LayerSide, Path};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::point::{Points, is_end};
use super::{Held, HeldWords, Here, batch, sign, signs, slider_row, step};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::tokens::gap;

/// Most points whose corners are looked at.
const MOST: usize = 64;
/// A round corner begins with this part of the em as its radius.
const RADIUS: f64 = 0.02;
/// The slider ends at this part of the em, or where the corner ends if that comes first; the field takes more.
const FAR: f64 = 0.15;
/// The sizes of an earlier corner in two weights are the same when they are this close: each is measured on points that
/// stand on the grid.
const CLOSE: f64 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Round,
    Trap,
    Open,
    Loop,
}

const KINDS: [Kind; 4] = [Kind::Round, Kind::Trap, Kind::Open, Kind::Loop];

impl Kind {
    fn icon(self) -> Icon {
        match self {
            Kind::Round => Icon::Round,
            Kind::Trap => Icon::Trap,
            Kind::Open => Icon::OpenCorner,
            Kind::Loop => Icon::Loop,
        }
    }

    fn name(self, words: &HeldWords) -> &str {
        match self {
            Kind::Round => words.round.as_str(),
            Kind::Trap => words.trap.as_str(),
            Kind::Open => words.open_corner.as_str(),
            Kind::Loop => words.loop_corner.as_str(),
        }
    }

    /// The command that makes it, and the name its size has there.
    fn command(self) -> (&'static str, &'static str) {
        match self {
            Kind::Round => ("filter.roundCorners", "radius"),
            Kind::Trap => ("path.makeInkTrap", "width"),
            Kind::Open => ("path.openCorner", "overlap"),
            Kind::Loop => ("path.loopCorner", "size"),
        }
    }

    /// The size from which on the corner `node` changes no more, for a kind that has one.
    fn end(self, path: &Path, node: usize) -> Option<f64> {
        match self {
            Kind::Round => corner_sizes::largest_radius(path, node),
            Kind::Trap => corner_sizes::largest_ink_trap(path, node),
            Kind::Open | Kind::Loop => None,
        }
    }
}

/// The sizes a corner can have that ends at `end`: those of the slider, and the largest of the field.
fn sizes(end: Option<f64>, em: f64) -> ((f64, f64), f64) {
    // The end is measured through an angle: 200 may come as a little less.
    let most = (end.unwrap_or(em) + 1e-6).floor().max(1.0);
    ((1.0, (em * FAR).min(most).max(2.0)), most)
}

/// The sizes used last in a font.
#[derive(Default)]
pub struct Sizes {
    font: Option<u64>,
    used: Vec<(Kind, f64)>,
}

impl Sizes {
    fn of(&mut self, kind: Kind, cx: &PlaceCx<'_>, here: &Here<'_>) -> f64 {
        let font = Some(cx.view.doc.id);
        if self.font != font {
            *self = Sizes { font, used: Vec::new() };
        }
        if let Some((_, size)) = self.used.iter().find(|(k, _)| *k == kind) {
            return *size;
        }
        let em = cx.view.em();
        let master = here.font.master(&here.layer.master).or_else(|_| here.font.default_master()).ok();
        let size = match (kind, master) {
            (Kind::Trap, Some(master)) => default_ink_trap_width(here.font, master),
            (Kind::Open | Kind::Loop, Some(master)) => default_loop_size(here.font, master),
            _ => em * RADIUS,
        };
        size.round().max(1.0)
    }

    fn keep(&mut self, kind: Kind, size: f64) {
        self.used.retain(|(k, _)| *k != kind);
        self.used.push((kind, size));
    }
}

/// Corners that are being made: the change is open.
pub struct Cut {
    glyph: String,
    layer: String,
    /// The drawings it goes to.
    layers: Vec<String>,
    points: Vec<(usize, usize)>,
    kind: Kind,
    size: f64,
    /// The sizes from which on the corners change no more, the largest of them for each kind that has one.
    ends: Vec<(Kind, f64)>,
}

/// A corner made earlier, held in one drawing.
#[derive(Clone)]
pub struct Earlier {
    kind: Kind,
    shape: usize,
    /// The ends of its arc or its short side.
    ends: (usize, usize),
    corner: EarlierCorner,
    /// The drawings that have it in the same size.
    layers: Vec<String>,
}

impl Earlier {
    /// The corner of `kind` that goes from `ends.0` to `ends.1` in the drawing that shows.
    fn of(here: &Here<'_>, kind: Kind, shape: usize, ends: (usize, usize)) -> Option<Earlier> {
        let measured = |layer: &Layer| {
            let path = layer.path(shape)?;
            match kind {
                Kind::Round => corner_sizes::earlier_round(here.font, path, ends.1),
                Kind::Open => corner_sizes::earlier_open(here.font, path, ends.0, ends.1),
                Kind::Trap | Kind::Loop => None,
            }
        };
        let corner = measured(here.layer)?;
        let same = |other: EarlierCorner| other.node == corner.node && (other.size - corner.size).abs() <= CLOSE;
        let layers = here.alike(&BTreeSet::from([shape]));
        let layers = layers.into_iter().filter(|layer| measured(layer).is_some_and(same)).map(|layer| layer.id.clone()).collect();
        Some(Earlier { kind, shape, ends, corner, layers })
    }

    /// The corner made sharp and cut again with `size`.
    fn command(&self, here: &Here<'_>, size: f64) -> CommandRef {
        let (sharp, was) = match self.kind {
            Kind::Round => ("path.replaceWithCorner", json!({ "segments": [[self.shape, self.ends.1]] })),
            _ => ("path.reconnectNodes", json!({ "points": [[self.shape, self.ends.0], [self.shape, self.ends.1]] })),
        };
        let (id, name) = self.kind.command();
        let again = json!({ "points": [[self.shape, self.corner.node]], name: size });
        let steps = self.layers.iter().flat_map(|layer| [step(sharp, here.on(layer, &was)), step(id, here.on(layer, &again))]).collect();
        batch(self.kind.name(here.words), steps)
    }
}

impl Cut {
    pub fn count(&self) -> usize {
        self.points.len()
    }

    /// The sizes of the kind that is being made, as [`sizes`] gives them.
    fn sizes(&self, em: f64) -> ((f64, f64), f64) {
        sizes(self.ends.iter().find(|(kind, _)| *kind == self.kind).map(|(_, end)| *end), em)
    }

    /// The whole change, from the drawing as it was.
    fn command(&self, words: &HeldWords) -> CommandRef {
        let (id, size) = self.kind.command();
        let points: Vec<[usize; 2]> = self.points.iter().map(|(shape, node)| [*shape, *node]).collect();
        let steps: Vec<Value> =
            self.layers.iter().map(|layer| step(id, json!({ "glyph": self.glyph, "layer": layer, "points": points, size: self.size }))).collect();
        batch(self.kind.name(words), steps)
    }
}

/// What the held points are as corners.
#[derive(Default)]
struct Found {
    /// Sharp corners that can take a kind.
    sharp: Vec<(usize, usize)>,
    /// The points of open corners, both ends of whose short side are held.
    open: Vec<(usize, usize)>,
    /// The one held curve, when it stands between two smooth points: a round corner, or what can become a corner.
    round: Vec<(usize, usize)>,
    /// The one corner that is held, when it was made earlier and still has a size.
    earlier: Option<Earlier>,
}

impl Found {
    fn of(here: &Here<'_>, points: &Points) -> Found {
        let mut out = Found::default();
        if here.side != LayerSide::Foreground || points.on.len() > MOST {
            return out;
        }
        let node = |path: &'_ Path, n: usize| path.nodes.get(n).map(|n| n.smooth);
        for (shape, n) in &points.on {
            if here.path(*shape).is_some_and(|path| node(path, *n) == Some(false) && !is_end(path, *n)) {
                out.sharp.push((*shape, *n));
            }
        }
        let mut looked = BTreeSet::new();
        for seg in points.segs.iter().filter(|s| s.whole) {
            let Some(path) = here.path(seg.shape) else { continue };
            match (node(path, seg.start), node(path, seg.end)) {
                (Some(true), Some(true)) if !seg.handles.is_empty() && points.one_segment().is_some() => {
                    out.round.push((seg.shape, seg.end));
                    out.earlier = Earlier::of(here, Kind::Round, seg.shape, (seg.start, seg.end));
                }
                (Some(false), Some(false)) if looked.insert(seg.shape) => {
                    let segs = path.segments();
                    let held = |n: usize| points.on.contains(&(seg.shape, n));
                    let corners = find_open_corners(path.closed, &segs);
                    let short = corners.iter().filter_map(|c| segs.get(c.mid)).filter(|s| held(s.start) && held(s.end));
                    out.open.extend(short.flat_map(|s| [(seg.shape, s.start), (seg.shape, s.end)]));
                }
                _ => {}
            }
        }
        if let [(shape, start), (_, end)] = *out.open.as_slice()
            && out.sharp.len() == 2
            && out.round.is_empty()
        {
            out.earlier = Earlier::of(here, Kind::Open, shape, (start, end));
        }
        out
    }

    fn is_empty(&self) -> bool {
        self.sharp.is_empty() && self.open.is_empty() && self.round.is_empty()
    }

    /// The kind that shows: `Some(None)` is sharp, `None` that they differ.
    fn kind(&self) -> Option<Option<Kind>> {
        let open = !self.open.is_empty() && self.sharp.iter().all(|p| self.open.contains(p));
        match (open, self.sharp.is_empty(), self.round.is_empty()) {
            (true, _, true) => Some(Some(Kind::Open)),
            (false, true, false) => Some(Some(Kind::Round)),
            (false, false, true) if self.open.is_empty() => Some(None),
            _ => None,
        }
    }
}

impl Held {
    /// Ends the open change once something else is held, or a press lands on the canvas or another panel. Escape takes it
    /// back.
    pub(super) fn follow(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>) {
        let Some(cut) = &self.cut else { return };
        let gone = cut.glyph != here.glyph.name || cut.layer != here.layer.id || here.side != LayerSide::Foreground;
        if !cx.changing() || gone || !here.selection.is_empty() {
            cx.commit();
            self.cut = None;
            return;
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.take_back(cx);
            return;
        }
        let at = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        let outside = |at: &egui::Pos2| !ui.clip_rect().contains(*at) && ui.ctx().layer_id_at(*at).is_none_or(|l| l.order == Order::Background);
        if at.as_ref().is_some_and(outside) {
            cx.commit();
            self.cut = None;
        }
    }

    /// The corners are as they were, and held.
    fn take_back(&mut self, cx: &mut PlaceCx<'_>) {
        if let Some(cut) = self.cut.take() {
            cx.cancel();
            cx.old_window().tools.selection = Selection::from_items(cut.points.iter().map(|(shape, node)| Item::Point(*shape, *node)));
        }
    }

    /// The row of kinds, and the size of the one that is being made.
    pub(super) fn corners(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, points: &Points) {
        let words = here.words;
        let found = if self.cut.is_some() { Found::default() } else { Found::of(here, points) };
        if self.cut.is_none() && found.is_empty() {
            return;
        }
        let now = self.cut.as_ref().map_or_else(|| found.kind(), |cut| Some(Some(cut.kind)));
        let free = self.cut.is_some() || (!found.sharp.is_empty() && found.open.is_empty());
        let mut picked: Option<Option<Kind>> = None;
        ui.add_space(gap::XS);
        signs(ui, |ui| {
            if sign(ui, Icon::Sharp, words.sharp.as_str(), Some(now == Some(None)), true) {
                picked = Some(None);
            }
            for kind in KINDS {
                if sign(ui, kind.icon(), kind.name(words), Some(now == Some(Some(kind))), free) {
                    picked = Some(Some(kind));
                }
            }
        });
        match picked {
            Some(None) if self.cut.is_some() => self.take_back(cx),
            Some(None) => sharpen(cx, here, &found),
            Some(Some(kind)) => self.make(kind, cx, here, &found),
            None => {}
        }
        if self.cut.is_none() && picked.is_none() {
            self.resize(ui, cx, here, found.earlier);
        }
        let Some(cut) = &mut self.cut else { return };
        ui.add_space(gap::XS);
        let (range, most) = cut.sizes(cx.view.em());
        let slid = slider_row(ui, cx, words.corner_size.as_str(), Some(cut.size), range, 1.0, here);
        if let Some(size) = slid.to {
            cut.size = size.clamp(1.0, most);
            self.sizes.keep(cut.kind, cut.size);
            cx.preview(cut.command(words));
        }
    }

    /// The size of a corner made earlier. Its points keep their numbers, so they stay held.
    fn resize(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, here: &Here<'_>, found: Option<Earlier>) {
        if !cx.changing() {
            self.resized = None;
        }
        // While the size changes the drawing shows the new corner; the change starts from the old one.
        let as_found = |earlier: Earlier| {
            let size = earlier.corner.size;
            (earlier, size)
        };
        let Some((earlier, now)) = self.resized.clone().or_else(|| found.map(as_found)) else { return };
        ui.add_space(gap::XS);
        let (range, most) = sizes(earlier.corner.largest, cx.view.em());
        let slid = slider_row(ui, cx, here.words.corner_size.as_str(), Some(now), range, 1.0, here);
        if let Some(size) = slid.to.map(|size| size.clamp(1.0, most)) {
            let command = earlier.command(here, size);
            if slid.done && !cx.changing() {
                cx.edit(command);
                return;
            }
            if !cx.changing() {
                cx.begin(earlier.kind.name(here.words));
            }
            cx.preview(command);
            self.resized = Some((earlier, size));
        }
        if slid.done {
            cx.commit();
            self.resized = None;
        }
    }

    /// Tries `kind` on the held corners, or on those that are being made.
    fn make(&mut self, kind: Kind, cx: &mut PlaceCx<'_>, here: &Here<'_>, found: &Found) {
        let size = self.sizes.of(kind, cx, here);
        if let Some(cut) = &mut self.cut {
            cut.kind = kind;
            cut.size = size.min(cut.sizes(cx.view.em()).1);
            cx.preview(cut.command(here.words));
            return;
        }
        if found.sharp.is_empty() {
            return;
        }
        let shapes: BTreeSet<usize> = found.sharp.iter().map(|(shape, _)| *shape).collect();
        let layers = here.alike(&shapes).iter().map(|layer| layer.id.clone()).collect();
        let (glyph, layer) = (here.glyph.name.clone(), here.layer.id.clone());
        let of = |kind: Kind| {
            let ends = found.sharp.iter().filter_map(|(shape, node)| kind.end(here.path(*shape)?, *node));
            ends.max_by(f64::total_cmp).map(|end| (kind, end))
        };
        let ends = KINDS.into_iter().filter_map(of).collect();
        let mut cut = Cut { glyph, layer, layers, points: found.sharp.clone(), kind, size, ends };
        cut.size = size.min(cut.sizes(cx.view.em()).1);
        cx.begin(kind.name(here.words));
        cx.preview(cut.command(here.words));
        // The points have other numbers now; they are held again when the change is taken back.
        cx.old_window().tools.selection = Selection::new();
        self.cut = Some(cut);
    }
}

/// Makes open and round corners sharp, in every weight.
fn sharpen(cx: &mut PlaceCx<'_>, here: &Here<'_>, found: &Found) {
    let shapes: BTreeSet<usize> = found.open.iter().chain(&found.round).map(|(shape, _)| *shape).collect();
    let layers = here.alike(&shapes);
    let list = |points: &[(usize, usize)]| points.iter().map(|(shape, node)| [*shape, *node]).collect::<Vec<_>>();
    let (id, extra) = if !found.open.is_empty() {
        ("path.eraseOpenCorners", json!({ "points": list(&found.open) }))
    } else if !found.round.is_empty() {
        ("path.replaceWithCorner", json!({ "segments": list(&found.round) }))
    } else {
        return;
    };
    cx.edit(here.each(here.words.sharp.as_str(), &layers, id, &extra));
}
