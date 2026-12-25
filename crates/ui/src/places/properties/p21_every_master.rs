//! A node while Edit All Masters is on (card P21, [`Thing::EveryMaster`](super::Thing::EveryMaster)): where it stands in
//! each master, and which of them take what is changed here. A master whose drawing of the glyph is left out between masters
//! has no row and takes nothing; while that drawing is the one in hand, it alone takes the changes.

use std::collections::BTreeSet;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Align2, Rect, Ui, pos2, vec2};
use glyphcraft_engine::cmd::all_layers::{LayerMatch, layer_match};
use glyphcraft_engine::interp::sources::{left_out, used_with};
use glyphcraft_model::{Layer, LayerSide};
use serde_json::json;

use super::Of;
use super::corners::Corners;
use super::hand::Hand;
use super::nodes::{self, NodeWords, Nodes, matched, node_of};
use crate::app::tongue::Tongue;
use crate::places::PlaceCx;
use crate::places::edit::drawing::change_every;
use crate::places::kit::panel::{HeadIcon, MIXED, Number, Section, banner, check_at, follow, list, pair, salted};
use crate::places::kit::{self, Icon, Way, number};
use crate::places::tokens::{Look, font, part};

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// How wide the columns X and Y are.
const COLUMN: f32 = 52.0;
/// How near two values are that are the same, in font units.
const NEAR: f64 = 0.01;

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    nodes: Nodes,
    corners: Corners,
}

/// A master as its row shows it.
struct Line {
    id: String,
    name: String,
    /// Where the node stands in it; `None` for one whose drawing is another.
    at: Option<(f64, f64)>,
    on: bool,
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let words = Env::of(ui).words::<NodeWords>();
        let Some(hand) = Hand::of(of.canvas.as_deref(), cx) else { return };
        let Some(at) = node_of(&hand) else { return };
        let kept = &mut cx.old_window().view.unchecked_masters;
        if kept.0 != hand.glyph {
            *kept = (hand.glyph.clone(), BTreeSet::new());
        }
        let mut unchecked = kept.1.clone();
        let lines = lines(&hand, at, &unchecked);
        let chosen: Vec<&Line> = lines.iter().filter(|line| line.on).collect();
        let all = hand.font().masters.len();
        let head = if chosen.len() == all {
            words.all_masters.as_str().to_string()
        } else {
            words.some_masters.fill(&[("some", &Tongue::of(ui).count(chosen.len())), ("all", &Tongue::of(ui).count(all))])
        };
        let one = HeadIcon::new("one", Icon::Close, words.one_master.as_str()).key("Ctrl Shift E");
        if banner(ui, Icon::AllMasters, &head, vec![one]).is_some() {
            change_every(cx);
        }

        let smooth = hand.path(at.0).and_then(|path| path.nodes.get(at.1)).is_some_and(|node| node.smooth);
        nodes::head(ui, smooth);
        // With all that match the shell takes the change to them, to the drawings between the masters too.
        let some = lines.iter().any(|line| line.at.is_some() && !line.on);
        let ids: Vec<String> = chosen.iter().map(|line| line.id.clone()).collect();
        let to = if some { Some(ids.clone()) } else { used_drawings(&hand) };
        self.nodes.kind(ui, cx, &hand, at, (false, to.as_deref()));

        let common = |of: fn((f64, f64)) -> f64| {
            let mut values = chosen.iter().filter_map(|line| line.at).map(of);
            let first = values.next()?;
            values.all(|value| (value - first).abs() < NEAR).then_some(first)
        };
        let (x, y) = (common(|at| at.0), common(|at| at.1));
        let still = nodes::is_still(&hand, at);
        Section::new("node.position", words.position.as_str()).show(ui, cx, |ui, cx| {
            let ([left, right], _) = pair(ui);
            for (rect, name, letter, key, now) in [(left, &words.across, "X", "x", x), (right, &words.up, "Y", "y", y)] {
                let Some(turn) = Number::new(name.as_str(), now).letter(letter).off(still).show(ui, rect) else { continue };
                let extra = |to: f64| json!({ "points": [[at.0, at.1]], key: to });
                follow(cx, NodeWords::english().move_node.as_str(), turn, |to| {
                    if some || now.is_none() {
                        nodes::on_masters(&hand, NodeWords::english().move_node.as_str(), &ids, "selection.setPosition", &extra(to))
                    } else {
                        CommandRef::with_params("selection.setPosition", hand.own(&extra(to)))
                    }
                });
            }
        });
        self.corners.show(ui, cx, &hand, &[at], to.as_deref());
        let last = chosen.len() < 2;
        let mut turned = None;
        Section::new("node.masters", words.masters.as_str()).show(ui, cx, |ui, _| {
            turned = list(ui, |ui| {
                let columns = ui.allocate_space(vec2(ui.available_width(), part::over_list())).1;
                values(ui, columns, ["X", "Y"]);
                lines.iter().fold(None, |turned, line| row(ui, line, last).map(|on| (line.id.clone(), on)).or(turned))
            });
        });
        match turned {
            Some((id, true)) => {
                unchecked.remove(&id);
            }
            Some((id, false)) => {
                unchecked.insert(id);
            }
            None => {}
        }
        cx.old_window().view.unchecked_masters.1 = unchecked;
    }

    /// Before anything asks what is selected: see [`Properties::tend`](super::Properties::tend).
    pub(super) fn tend(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        self.nodes.tend(ui, cx);
    }
}

/// The drawings that match the one in hand and are used between masters with it; `None` while none of the glyph is left out.
fn used_drawings(hand: &Hand) -> Option<Vec<String>> {
    let (glyph, own) = (hand.glyph()?, hand.layer()?);
    let used = used_with(hand.font(), glyph, &own.id)?;
    let matches = |layer: &&Layer| !matches!(layer_match(layer, own, LayerSide::Foreground), LayerMatch::LeftAlone { .. });
    Some(glyph.layers.iter().filter(|layer| used.contains(&layer.id)).filter(matches).map(|layer| layer.id.clone()).collect())
}

fn lines(hand: &Hand, at: (usize, usize), unchecked: &BTreeSet<String>) -> Vec<Line> {
    let out = hand.glyph().map(|glyph| left_out(hand.font(), glyph)).unwrap_or_default();
    let alone = out.contains(&hand.layer_id.as_str());
    let mut matched = matched(hand);
    matched.retain(|layer| !alone || layer.id == hand.layer_id);
    let line = |master: &glyphcraft_model::Master| {
        let node = matched.iter().find(|layer| layer.id == master.id).and_then(|layer| layer.path(at.0)?.nodes.get(at.1));
        let on = node.is_some() && !unchecked.contains(&master.id);
        Line { id: master.id.clone(), name: master.name.clone(), at: node.map(|node| (node.x, node.y)), on }
    };
    let mut lines: Vec<Line> = hand.font().masters.iter().filter(|m| m.id == hand.layer_id || !out.contains(&m.id.as_str())).map(line).collect();
    // The one that was left can be gone from the font.
    if !lines.iter().any(|line| line.on)
        && let Some(own) = lines.iter_mut().find(|line| line.id == hand.layer_id)
    {
        own.on = own.at.is_some();
    }
    lines
}

/// The two values at the end of `rect`. Gives where they begin, counted from the left.
fn values(ui: &Ui, rect: Rect, [x, y]: [&str; 2]) -> f32 {
    let (quiet, way) = (Look::of(ui).quiet, Way::of(rect));
    for (text, right) in [(x, rect.right() - COLUMN), (y, rect.right())] {
        kit::say(ui, way.pos(pos2(right, rect.center().y)), way.anchor(Align2::RIGHT_CENTER), text, font(part::TEXT), quiet);
    }
    rect.right() - 2.0 * COLUMN
}

/// The row of a master. Gives what its check is to be. The `last` one that is checked stays.
fn row(ui: &mut Ui, line: &Line, last: bool) -> Option<bool> {
    let rect = ui.allocate_space(vec2(ui.available_width(), part::row())).1;
    let look = Look::of(ui);
    let square = Rect::from_min_size(rect.min, vec2(part::BOX, rect.height()));
    let way = Way::of(rect);
    let turned = salted(ui, &line.id, |ui| check_at(ui, way.rect(square), &line.name, Some(line.on), line.at.is_none() || (line.on && last)));
    let [x, y] = line.at.map_or_else(|| [MIXED.to_string(), MIXED.to_string()], |(x, y)| [number(x), number(y)]);
    let end = values(ui, rect, [&x, &y]);
    let left = square.right() + part::M;
    let colour = if line.at.is_some() { look.text } else { look.quiet };
    let name = way.rect(Rect::from_min_max(pos2(left, rect.top()), pos2(end, rect.bottom())));
    kit::lay_line(ui, name.left_center(), &line.name, font(part::TEXT), colour, name.width());
    turned
}
