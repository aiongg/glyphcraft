//! The section "Corner" of nodes: sharp, round, with an ink trap, open or with a loop.
//!
//! What is selected is a corner node, or a node of a corner that was cut earlier, also by hand in another app
//! ([`corner_made`]). Another kind goes to every master that matches, since it adds points (`shell::every_master`), and leaves the whole corner
//! selected. The size of a corner goes to the drawing that shows, and to all with Edit All Masters.

use std::collections::BTreeSet;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::Ui;
use glyphcraft_engine::cmd::corner_helpers::{default_ink_trap_width, default_loop_size};
use glyphcraft_engine::cmd::corner_made::{self, CornerKind, MadeCorner};
use glyphcraft_model::{Layer, LayerSide};
use glyphcraft_tools::{Item, Selection};
use serde_json::{Value, json};

use super::hand::{Hand, batch, step};
use super::nodes::{NodeWords, is_still, matched, used_drawings};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::panel::{Number, Section, Segment, Slider, Turn, follow, one, segments};
use crate::places::kit::way::as_it_is;
use crate::shell::every_master::for_chosen;

/// A round corner begins with this part of the em as its radius.
const RADIUS: f64 = 0.04;
/// The largest size of a kind that has no end of its own, as a part of the em.
const FAR: f64 = 0.2;
/// Sizes this close are the same.
const CLOSE: f64 = 0.05;
/// Most nodes whose corners are looked for at each pass; of more the section does not show.
const MOST: usize = 50;

/// A node by its path.
type At = (usize, usize);

const KINDS: [CornerKind; 4] = [CornerKind::Round, CornerKind::InkTrap, CornerKind::Open, CornerKind::Loop];

fn icon(kind: CornerKind) -> Icon {
    match kind {
        CornerKind::Round => Icon::Round,
        CornerKind::InkTrap => Icon::Trap,
        CornerKind::Open => Icon::OpenCorner,
        CornerKind::Loop => Icon::Loop,
    }
}

fn name(kind: Option<CornerKind>, words: &NodeWords) -> &str {
    match kind {
        None => words.sharp.as_str(),
        Some(CornerKind::Round) => words.round.as_str(),
        Some(CornerKind::InkTrap) => words.trap.as_str(),
        Some(CornerKind::Open) => words.open_corner.as_str(),
        Some(CornerKind::Loop) => words.loop_corner.as_str(),
    }
}

/// The size a corner of `kind` begins with.
fn usual(kind: CornerKind, hand: &Hand) -> f64 {
    let font = hand.font();
    let master = hand.layer().and_then(|layer| font.master(&layer.master).or_else(|_| font.default_master()).ok());
    let size = match (kind, master) {
        (CornerKind::InkTrap, Some(master)) => default_ink_trap_width(font, master),
        (CornerKind::Open | CornerKind::Loop, Some(master)) => default_loop_size(font, master),
        _ => em(hand) * RADIUS,
    };
    size.round().max(1.0)
}

fn em(hand: &Hand) -> f64 {
    f64::from(hand.font().units_per_em.max(1))
}

/// What the node `at` of `layer` is as a corner: `Some(None)` for one that is sharp, `None` for no corner.
fn found(hand: &Hand, layer: &Layer, (shape, node): At) -> Option<Option<MadeCorner>> {
    let path = layer.path(shape)?;
    match corner_made::corner_at(hand.font(), path, node) {
        Some(made) => Some(Some(made)),
        None => corner_made::is_corner(path, node).then_some(None),
    }
}

/// Whether one of `nodes` is of a corner that was cut earlier.
pub(super) fn is_made(hand: &Hand, nodes: &[At]) -> bool {
    hand.side == LayerSide::Foreground
        && nodes.len() <= MOST
        && hand.layer().is_some_and(|layer| nodes.iter().any(|at| found(hand, layer, *at).flatten().is_some()))
}

/// What the section keeps from pass to pass.
#[derive(Default)]
pub(super) struct Corners {
    /// The sizes used last in the font with this id.
    used: (Option<u64>, Vec<(CornerKind, f64)>),
}

impl Corners {
    fn size(&mut self, kind: CornerKind, hand: &Hand) -> f64 {
        let font = Some(hand.doc.id);
        if self.used.0 != font {
            self.used = (font, Vec::new());
        }
        self.used.1.iter().find(|(used, _)| *used == kind).map_or_else(|| usual(kind, hand), |(_, size)| *size)
    }

    fn keep(&mut self, kind: CornerKind, size: f64) {
        self.used.1.retain(|(used, _)| *used != kind);
        self.used.1.push((kind, size));
    }

    /// The section for `nodes`; nothing where one of them is no corner. `only`: the masters a size goes to, where not all
    /// that are used between the masters take it.
    pub(super) fn show(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, hand: &Hand, nodes: &[At], only: Option<&[String]>) {
        if nodes.is_empty() || nodes.len() > MOST || hand.side != LayerSide::Foreground {
            return;
        }
        let Some(corners) = hand.layer().and_then(|layer| nodes.iter().map(|at| found(hand, layer, *at)).collect::<Option<Vec<_>>>()) else {
            return;
        };
        let words = Env::of(ui).words::<NodeWords>();
        let first = corners.first().and_then(Option::as_ref).map(|corner| corner.kind);
        // `None` in it is a sharp corner.
        let now: Option<Option<CornerKind>> = corners.iter().all(|corner| corner.as_ref().map(|corner| corner.kind) == first).then_some(first);
        let still = nodes.iter().any(|at| is_still(hand, *at));
        // The masters whose drawing has corners there too: they take the size.
        let able = |layer: &&Layer| layer.id == hand.layer_id || nodes.iter().all(|at| found(hand, layer, *at).is_some());
        let takers = only.map(<[String]>::to_vec).or_else(|| used_drawings(hand));
        let takes = |layer: &&Layer| takers.as_ref().is_none_or(|takers| takers.contains(&layer.id));
        let all: Vec<String> = matched(hand).into_iter().filter(able).filter(takes).map(|layer| layer.id.clone()).collect();
        Section::new("node.corner", words.corner_kinds.as_str()).show(ui, cx, |ui, cx| {
            let sharp = Segment::icon(None, Icon::Sharp, words.sharp.as_str()).off(still);
            let kinds = KINDS.map(|kind| Segment::icon(Some(kind), icon(kind), name(Some(kind), &words)).off(still));
            let segs: Vec<Segment<'_, Option<CornerKind>>> = std::iter::once(sharp).chain(kinds).collect();
            let rect = one(ui);
            // Pictures of a corner of the drawing, from left to right in every language.
            if let Some(kind) = as_it_is(|| segments(ui, rect, now, &segs)).filter(|kind| now != Some(*kind)) {
                let size = kind.map(|kind| self.size(kind, hand));
                let command = command(hand, std::slice::from_ref(&hand.layer_id), nodes, (kind, size));
                cx.edit_selecting(command, corners_after(hand, nodes, kind, size));
            } else if let Some(Some(kind)) = now {
                let to = if hand.all_masters { all.as_slice() } else { std::slice::from_ref(&hand.layer_id) };
                self.slider(ui, cx, hand, (nodes, &corners, kind), to, still, &words);
            }
        });
    }

    /// The one size of all `corners`.
    #[allow(clippy::too_many_arguments)]
    fn slider(
        &mut self,
        ui: &mut Ui,
        cx: &mut PlaceCx<'_>,
        hand: &Hand,
        (nodes, corners, kind): (&[At], &[Option<MadeCorner>], CornerKind),
        layers: &[String],
        still: bool,
        words: &NodeWords,
    ) {
        let mut sizes = corners.iter().flatten().map(|corner| corner.size);
        let first = sizes.next().flatten();
        let size = first.filter(|first| sizes.all(|size| size.is_some_and(|size| (size - first).abs() <= CLOSE)));
        let largest = corners
            .iter()
            .flatten()
            .filter_map(|corner| corner.largest)
            .fold(None, |most: Option<f64>, one| Some(most.map_or(one, |most| most.max(one))));
        // The end is measured through an angle: 200 may come as a little less.
        let most = largest.map_or(em(hand) * FAR, |most| (most + 1e-6).floor()).max(size.unwrap_or(0.0)).max(2.0);
        let number = Number::new(words.corner_size.as_str(), size).range(1.0..=most).off(still);
        let Some(turn) = Slider::new(number).usual(usual(kind, hand).min(most), words.reset.as_str()).show(ui) else { return };
        if let Turn::Put(size) | Turn::Done(size) = turn {
            self.keep(kind, size);
        }
        // The points keep their numbers, so the corners stay selected.
        follow(cx, name(Some(kind), &NodeWords::english()), turn, |size| for_chosen(command(hand, layers, nodes, (Some(kind), Some(size)))));
    }
}

/// Makes the corners at `nodes` of each of `layers` what it says.
fn command(hand: &Hand, layers: &[String], nodes: &[At], (kind, size): (Option<CornerKind>, Option<f64>)) -> CommandRef {
    let mut extra = json!({ "points": nodes.iter().map(|at| [at.0, at.1]).collect::<Vec<_>>(), "kind": kind.map_or("sharp", CornerKind::name) });
    if let (Some(size), Some(extra)) = (size, extra.as_object_mut()) {
        extra.insert("size".into(), json!(size));
    }
    let steps: Vec<Value> = layers.iter().map(|layer| step("path.setCorner", hand.on(layer, &extra))).collect();
    batch(name(kind, &NodeWords::english()), steps)
}

/// The corners at `nodes` as they are once [`command`] ran.
fn corners_after(hand: &Hand, nodes: &[At], kind: Option<CornerKind>, size: Option<f64>) -> Selection {
    let shapes: BTreeSet<usize> = nodes.iter().map(|at| at.0).collect();
    let mut items = Vec::new();
    for shape in shapes {
        let own: Vec<usize> = nodes.iter().filter(|at| at.0 == shape).map(|at| at.1).collect();
        let Some(path) = hand.path(shape) else { continue };
        let after = corner_made::nodes_after(hand.font(), path, own, kind, size.unwrap_or(1.0));
        items.extend(after.into_iter().map(|node| Item::Point(shape, node)));
    }
    Selection::from_items(items)
}
