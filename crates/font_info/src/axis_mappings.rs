//! 23.4.1 Axis Mappings: for each axis the numbers of the font beside those users see, in a graph and as pairs.
//!
//! What is changed stays in the dialog until Apply, which writes all axes in one step of Undo.

use egui::{Ui, vec2};
use glyphcraft_interp::{mapping::check_points, params};
use glyphcraft_kit::engine::model::{Font, axes};
use glyphcraft_kit::{Cx, Part, Room, Value, all_own, gap, json, size};
use glyphcraft_widgets::blocks::{AxisMap, MapHand, MapPoint as Point, MapRows, Mapped, Tabs, map_rows_wide, warning};
use glyphcraft_widgets::form::room_for;

use crate::axes::SHOW_TABLE;

const MAPPINGS: &str = "Axis Mappings";
/// The room of the content, with the tabs of the axes over the graph.
fn room_needed() -> [f32; 2] {
    [500.0, GRAPH + size::control() + gap::l()]
}
const GRAPH: f32 = 236.0;

/// The points of an axis while the dialog is open.
struct Draft {
    tag: String,
    points: Vec<Point>,
    /// They follow from the masters and exports; the font has no mapping of its own for this axis.
    follows: bool,
    changed: bool,
}

#[derive(Default)]
pub struct AxisMappings {
    axis: usize,
    drafts: Vec<Draft>,
    hand: MapHand,
    /// The numbers entered last don't fit: the line would turn back.
    turned: bool,
    opened: bool,
}

impl Part for AxisMappings {
    fn room(&self) -> Room {
        Room::Size(room_needed())
    }

    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let Some(font) = cx.font() else { return };
        if !std::mem::replace(&mut self.opened, true)
            && let Some(question) = cx.stand.question.as_ref().filter(|question| question.command == SHOW_TABLE)
        {
            self.axis = question.params.get("axis").and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()).unwrap_or(0);
            cx.desk(|_, stand| stand.question = None);
        }
        self.axis = self.axis.min(font.axes.len().saturating_sub(1));
        let names: Vec<&str> = font.axes.iter().map(|axis| crate::axes::shown_name(&axis.tag, &axis.name)).collect();
        if let Some(chosen) = Tabs::new("Axis", &all_own(&names), self.axis).or_menu().show(ui) {
            (self.axis, self.hand, self.turned) = (chosen, MapHand::default(), false);
        }
        let Some(axis) = font.axes.get(self.axis) else { return };
        ui.add_space(gap::s());
        if !self.drafts.iter().any(|draft| draft.tag == axis.tag) {
            self.drafts.push(Draft::of(font, self.axis, &axis.tag));
        }
        let masters: Vec<f64> = font.masters.iter().map(|master| master.location.design(&font.axes, self.axis)).collect();
        let Some(at) = self.drafts.iter().position(|draft| draft.tag == axis.tag) else { return };
        let (points, follows) = (self.points(at), self.drafts.get(at).is_some_and(|draft| draft.follows));
        let height = room_for(ui, GRAPH);
        let did = ui.push_id(self.axis, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap::l();
                let room = vec2((ui.available_width() - map_rows_wide() - gap::l()).max(0.0), height);
                let graph = AxisMap::new(&points, &masters).show(ui, &mut self.hand, room);
                MapRows::new(&points).follows(follows).show(ui, &mut self.hand, height).or(graph)
            })
            .inner
        });
        if let Some(did) = did.inner {
            self.change(font, at, did);
            ui.ctx().request_repaint();
        }
    }

    fn options(&mut self, ui: &mut Ui, _: &Cx<'_>) {
        if self.turned {
            warning(ui, "Up all the way, or down all the way");
        }
    }

    fn ready(&self, button: &str, _: &Cx<'_>) -> bool {
        button != "Apply" || self.drafts.iter().any(|draft| draft.changed)
    }

    fn press(&mut self, button: &str, cx: &Cx<'_>) -> bool {
        let Some(font) = cx.font().filter(|_| button == "Apply" && self.drafts.iter().any(|draft| draft.changed)) else { return true };
        let mut all = match params::axis_mappings(font) {
            Ok(all) => all,
            Err(e) => {
                cx.say(glyphcraft_kit::sentence(&e.to_string()));
                return false;
            }
        };
        for draft in self.drafts.iter().filter(|draft| draft.changed) {
            all.retain(|(tag, _)| *tag != draft.tag);
            if !draft.follows {
                all.push((draft.tag.clone(), draft.points.clone()));
            }
        }
        let points = |points: &[Point]| Value::Object(points.iter().map(|(seen, inside)| (seen.to_string(), json!(inside))).collect());
        let value = Value::Object(all.iter().map(|(tag, list)| (tag.clone(), points(list))).collect());
        let had = font.info.params.get(MAPPINGS).is_some();
        let edit = if all.is_empty() { json!({"kind": "remove"}) } else { json!({"kind": "value", "value": value}) };
        if had || !all.is_empty() {
            cx.run("font.info.editRow", json!({"scope": "font", "row": {"kind": "param", "key": MAPPINGS}, "edit": edit}));
        }
        true
    }
}

impl Draft {
    fn of(font: &Font, axis: usize, tag: &str) -> Draft {
        let stored = params::axis_mappings(font).ok().and_then(|all| all.into_iter().find(|(known, _)| known == tag));
        match stored.filter(|(_, points)| !points.is_empty()) {
            Some((_, points)) => Draft { tag: tag.to_owned(), points, follows: false, changed: false },
            None => Draft { tag: tag.to_owned(), points: axes::mapping(font, axis).into_pairs(), follows: true, changed: false },
        }
    }
}

impl AxisMappings {
    fn change(&mut self, font: &Font, draft: usize, did: Mapped) {
        match did {
            Mapped::Added(inside) => self.add(draft, inside),
            Mapped::Removed(at) => self.remove(font, draft, at),
            Mapped::Moved(at, point) => {
                let mut points = self.points(draft);
                let Some(old) = points.get_mut(at) else { return };
                *old = point;
                // Where the line would turn back, a dragged point stays at the last place that fits.
                self.turned = !self.take(draft, points) && !self.hand.drags();
            }
        }
    }

    /// Takes new points for an axis; `false` when the line would turn back.
    fn take(&mut self, draft: usize, points: Vec<Point>) -> bool {
        let Some(draft) = self.drafts.get_mut(draft) else { return false };
        let fits = check_points(&draft.tag, &points).is_ok();
        if fits {
            *draft = Draft { tag: std::mem::take(&mut draft.tag), points, follows: false, changed: true };
        }
        fits
    }

    /// Adds a point on the line, so that nothing changes until it is moved.
    fn add(&mut self, draft: usize, inside: f64) {
        let mut points = self.points(draft);
        if points.iter().any(|point| point.1 == inside) {
            return;
        }
        let mut backwards: Vec<Point> = points.iter().map(|(seen, inside)| (*inside, *seen)).collect();
        backwards.sort_by(|a, b| a.0.total_cmp(&b.0));
        let seen = axes::piecewise_linear_map(inside, &backwards);
        points.push(((seen * 1000.0).round() / 1000.0, inside));
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.turned = !self.take(draft, points);
        if !self.turned {
            self.hand.chosen = self.points(draft).iter().position(|point| point.1 == inside);
        }
    }

    /// Takes a point away. After the last one the numbers follow from the masters and exports again.
    fn remove(&mut self, font: &Font, draft: usize, at: usize) {
        let mut points = self.points(draft);
        if at < points.len() {
            points.remove(at);
        }
        self.turned = false;
        self.hand.chosen = self.hand.chosen.filter(|_| !points.is_empty()).map(|chosen| chosen.min(points.len().saturating_sub(1)));
        if !points.is_empty() {
            self.take(draft, points);
            return;
        }
        let Some(old) = self.drafts.get_mut(draft) else { return };
        let Some(axis) = font.axes.iter().position(|axis| axis.tag == old.tag) else { return };
        let mut without = font.clone();
        if let Ok(rest) = params::set_axis_mappings(&font.info.params, &old.tag, &[]) {
            std::sync::Arc::make_mut(&mut without.info).params = rest;
        }
        *old = Draft { changed: true, ..Draft::of(&without, axis, &old.tag) };
    }

    fn points(&self, draft: usize) -> Vec<Point> {
        self.drafts.get(draft).map(|draft| draft.points.clone()).unwrap_or_default()
    }
}
