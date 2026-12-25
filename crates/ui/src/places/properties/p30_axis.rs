//! An axis (card P30, [`Thing::Axis`](super::Thing::Axis)): its name, its tag, its range in the numbers a user of the font
//! sees, and the map between those and the design units of the masters.

use std::rc::Rc;
use std::sync::Arc;

use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{PointerButton, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_engine::interp::reach;
use glyphcraft_model::{Axis, AxisId, Font, axes};
use serde_json::json;

use super::{Of, Thing};
use crate::places::PlaceCx;
use crate::places::kit::Icon;
use crate::places::kit::controls::focus_ring;
use crate::places::kit::lay_line;
use crate::places::kit::panel::{HeadIcon, IconButton, Kind, Number, Section, Text, Turn, follow, pair, row, switch, three, what};
use crate::places::kit::way::as_it_is;
use crate::places::tokens::{Look, font as face, part};
use crate::places::weights::{WeightsWords, ends};

craft::ui::words! {
    /// The words of the form of an axis.
    pub struct AxisWords {
        name: "glyphcraftAxisForm.name" = "Name";
        tag: "glyphcraftAxisForm.tag" = "Tag";
        show: "glyphcraftAxisForm.show" = "Show in apps";
        range: "glyphcraftAxisForm.range" = "Range";
        minimum: "glyphcraftAxisForm.minimum" = "Minimum";
        default: "glyphcraftAxisForm.default" = "Default";
        maximum: "glyphcraftAxisForm.maximum" = "Maximum";
        map: "glyphcraftAxisForm.map" = "Axis map";
        /// A point of the map, for assistive technology.
        point: template "glyphcraftAxisForm.point" = "Axis map {n}";
        add_point: "glyphcraftAxisForm.addPoint" = "Add Point";
        reset: "glyphcraftAxisForm.reset" = "Reset";
        /// The two numbers of the point that is selected: in the finished font, and on the axis of the masters.
        in_apps: "glyphcraftAxisForm.inApps" = "Value in apps";
        in_design: "glyphcraftAxisForm.designValue" = "Design value";
        delete_point: "glyphcraftAxisForm.deletePoint" = "Delete Point";
        /// The undo steps.
        change_range: "glyphcraftAxisForm.changeRange" = "Change Axis Range";
        change_map: "glyphcraftAxisForm.changeMap" = "Change Axis Map";
        reset_map: "glyphcraftAxisForm.resetMap" = "Reset Axis Map";
        tag_length: "glyphcraftAxisForm.tagLength" = "A tag has 4 characters";
        tag_used: template "glyphcraftAxisForm.tagUsed" = "Tag in use: {tag}";
        name_used: template "glyphcraftAxisForm.nameUsed" = "Name in use: {name}";
    }
}

/// The form shows. Until then the place shows what it did before.
pub const READY: bool = true;

/// How far two numbers of an axis lie apart at least.
const APART: f64 = 1e-6;
/// The usual tags behind the chevron.
const TAGS: [&str; 5] = ["wght", "wdth", "opsz", "ital", "slnt"];
/// The height of the map, the room inside its edge, a point's radius, and how near a press takes it.
const HIGH: f32 = 110.0;
const INSIDE: f32 = 12.0;
const POINT: f32 = 3.5;
const NEAR: f32 = 10.0;
/// The words over the three fields of the range.
const OVER: f32 = 18.0;

/// A point of the map: the number a user of the font sees, and the place in design units.
type Point = (f64, f64);

/// A drag, which is worked out from the font as it was when it began.
struct Drag {
    font: Arc<Font>,
    /// The point of the map that is dragged; `None` for a field.
    point: Option<usize>,
}

/// The point of a map that is selected, by its number in the finished font, which no other point of the map has.
struct Chosen {
    doc: u64,
    axis: AxisId,
    /// The number it had when no change was open.
    user: f64,
    /// The one that a change of this form gives it.
    next: Option<f64>,
}

/// What the form keeps from pass to pass.
#[derive(Default)]
pub struct Form {
    drag: Option<Drag>,
    chosen: Option<Chosen>,
}

/// The points of the axis as the commands on its map count them: its own, else those the font gives.
pub(super) fn points(font: &Font, index: usize, tag: &str) -> Vec<Point> {
    axes::mapping_parameter(font, tag).filter(|own| !own.is_empty()).unwrap_or_else(|| axes::mapping(font, index).into_pairs())
}

/// Has the place `design` of the axis be the number `v` in the finished font.
pub(super) fn stands_for(points: &[Point], tag: &str, design: f64, v: f64) -> CommandRef {
    match points.iter().position(|(_, at)| (at - design).abs() < APART) {
        Some(index) => set_point(tag, index, (v, design)),
        None => CommandRef::with_params("axisMappings.addPoint", json!({ "axis": tag, "internal": design, "external": v })),
    }
}

fn set_point(tag: &str, index: usize, (user, design): Point) -> CommandRef {
    CommandRef::with_params("axisMappings.setPoint", json!({ "axis": tag, "index": index, "internal": design, "external": user }))
}

/// `to` between the points beside the point `index`, whose numbers have to rise, and whose places have to go on the same way.
fn between(points: &[Point], index: usize, to: Point) -> Point {
    let (before, after) = (index.checked_sub(1).and_then(|i| points.get(i)), points.get(index + 1));
    let inside = |v: f64, a: Option<f64>, b: Option<f64>| {
        let (low, high) = match (a, b) {
            (Some(a), Some(b)) => (a.min(b), a.max(b)),
            _ => return v,
        };
        // Whole numbers where there is room for one.
        let step = ((high - low) / 3.0).min(1.0);
        v.max(low + step).min(high - step)
    };
    match (before, after) {
        (Some(a), Some(b)) => (inside(to.0, Some(a.0), Some(b.0)), inside(to.1, Some(a.1), Some(b.1))),
        // An end keeps its place, where the outermost master is; its number is that of the range.
        _ => {
            let own = points.get(index).copied().unwrap_or(to);
            let user = match (before, after) {
                (Some(a), None) => to.0.max(a.0 + 1.0),
                (None, Some(b)) => to.0.min(b.0 - 1.0),
                _ => to.0,
            };
            (user, own.1)
        }
    }
}

impl Form {
    pub fn show(&mut self, ui: &mut Ui, of: &mut Of<'_>, cx: &mut PlaceCx<'_>) {
        let Thing::Axis(index) = of.thing else { return };
        let index = *index;
        let doc = Rc::clone(&cx.view.doc);
        let font = &doc.font;
        let Some(axis) = font.axes.get(index) else { return };
        let words = Env::of(ui).words::<AxisWords>();
        if !cx.changing() && !ui.input(|i| i.pointer.primary_down()) {
            self.drag = None;
        }
        what(ui, Kind::Icon(Icon::Axis), &axis.name, &axis.tag, vec![]);

        let (name, tag, shows) = Section::bare(ui, "axis.name", |ui| {
            let rect = row(ui, words.name.as_str());
            let name = Text::new(words.name.as_str(), Some(&axis.name)).show(ui, rect);
            let rect = row(ui, words.tag.as_str());
            let tag = Text::new(words.tag.as_str(), Some(&axis.tag)).choices(&TAGS).show(ui, rect);
            (name, tag, switch(ui, words.show.as_str(), Some(!axis.hidden), false))
        });
        if let Some(name) = name {
            set_name(cx, &font.axes, index, name.trim(), &words);
        }
        if let Some(tag) = tag {
            set_tag(cx, &font.axes, index, &tag, &words);
        }
        if let Some(on) = shows {
            cx.run("font.axes.set", json!({ "axis": index, "hidden": !on }));
        }

        Section::new("axis.range", words.range.as_str()).show(ui, cx, |ui, cx| self.range(ui, cx, font, index, axis, &words));

        let all = points(font, index, &axis.tag);
        let chosen = self.settle(doc.id, axis.id, &all, cx.changing());
        let own = axes::mapping_parameter(font, &axis.tag).is_some_and(|own| !own.is_empty());
        let pressed = Section::new("axis.map", words.map.as_str())
            .icon(HeadIcon::new("add", Icon::Plus, words.add_point.as_str()).off(all.len() < 2))
            .icon(HeadIcon::new("reset", Icon::Reset, words.reset.as_str()).off(!own))
            .show(ui, cx, |ui, cx| self.map(ui, cx, font, index, &all, chosen, &words));
        match pressed {
            Some("add") => self.add_point(cx, axis, &all, chosen),
            Some("reset") => {
                self.chosen = None;
                // Without points of its own the axis has the map its masters and styles give.
                let first = json!({ "command": "axisMappings.removePoint", "params": { "axis": axis.tag, "index": 0 } });
                let steps = vec![first; all.len()];
                cx.run("command.batch", json!({ "label": AxisWords::english().reset_map.as_str(), "steps": steps }));
            }
            _ => {}
        }
    }

    /// Selects the point of the axis `axis` that has the number `user` in the finished font.
    fn choose(&mut self, doc: u64, axis: AxisId, user: f64) {
        self.chosen = Some(Chosen { doc, axis, user, next: None });
    }

    /// The point that is selected gets the number `user` from the change this form makes now.
    fn moves_to(&mut self, user: f64) {
        if let Some(one) = &mut self.chosen {
            one.next = Some(user);
        }
    }

    /// The place of the point that is selected among `all`, the map of the axis as it is now. One whose number is gone is selected
    /// no more, unless a change is open, which may bring it back.
    fn settle(&mut self, doc: u64, axis: AxisId, all: &[Point], changing: bool) -> Option<usize> {
        let mut one = self.chosen.take_if(|one| one.doc == doc && one.axis == axis)?;
        let at = |user: f64| all.iter().position(|point| (point.0 - user).abs() < APART);
        let nth = at(one.user).or_else(|| one.next.and_then(at));
        if !changing {
            one.user = all.get(nth?)?.0;
            one.next = None;
        }
        self.chosen = Some(one);
        nth
    }

    /// The font a drag began with, or the font as it is.
    fn begun(&mut self, turn: Turn<()>, font: &Arc<Font>) -> Arc<Font> {
        if turn == Turn::Begin {
            self.drag = Some(Drag { font: Arc::clone(font), point: None });
        }
        let begun = self.drag.as_ref().map_or_else(|| Arc::clone(font), |drag| Arc::clone(&drag.font));
        if matches!(turn, Turn::Done(()) | Turn::Put(()) | Turn::Back) {
            self.drag = None;
        }
        begun
    }

    /// The ends of the axis and the place the font starts from, in the numbers a user sees.
    fn range(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Arc<Font>, index: usize, axis: &Axis, words: &AxisWords) {
        let look = Look::of(ui);
        let range = axes::range(font, index);
        let names = [words.minimum.as_str(), words.default.as_str(), words.maximum.as_str()];
        let over = ui.allocate_space(vec2(ui.available_width(), OVER)).1;
        // In the order of the map under them.
        let rects = as_it_is(|| three(ui));
        // The default of a range that a file states does not come from the map, and a list of values has no range.
        let (listed, stated) = (!axis.values.is_empty(), axis.range.is_some());
        let single = range.maximum - range.minimum < APART;
        for (nth, ((name, value), rect)) in names.into_iter().zip([range.minimum, range.default, range.maximum]).zip(rects).enumerate() {
            lay_line(ui, pos2(rect.left(), over.center().y), name, face(part::TEXT), look.quiet, rect.width());
            let off = listed || if nth == 1 { stated } else { single };
            let Some(turn) = Number::new(name, Some(value)).off(off).show(ui, rect) else { continue };
            let begun = self.begun(turn.map(|_| ()), font);
            let english = AxisWords::english();
            let label = english.change_range.as_str();
            if nth == 1 {
                let all = points(&begun, index, &axis.tag);
                let Some(start) = axes::origin(&begun).or(begun.masters.first()) else { continue };
                let design = axes::design_value(&start.location, index);
                follow(cx, label, turn, |v| stands_for(&all, &axis.tag, design, v));
                continue;
            }
            // An end stops at the place the font starts from.
            let start = axes::range(&begun, index).default;
            let end = |v: f64| if nth == 0 { v.min(start) } else { v.max(start) };
            let key = if nth == 0 { "minimum" } else { "maximum" };
            follow(cx, label, turn, |v| CommandRef::with_params("font.axes.setEnds", json!({ "axis": index, key: end(v) })));
            if let Turn::Done(v) | Turn::Put(v) = turn {
                let mut next = Font::clone(&begun);
                let to = Some(end(v));
                let (minimum, maximum) = if nth == 0 { (to, None) } else { (None, to) };
                if let Ok(reach) = reach::set_ends(&mut next, index, minimum, maximum)
                    && !reach.off.is_empty()
                {
                    cx.say(ends::sentence(&next, &reach, &Env::of(ui).words::<WeightsWords>()));
                }
            }
        }
    }

    /// The map as a line: across the numbers a user sees, up the design units.
    #[expect(clippy::too_many_arguments, reason = "the axis with its map, and what is selected on it")]
    fn map(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, font: &Arc<Font>, index: usize, all: &[Point], chosen: Option<usize>, words: &AxisWords) {
        let look = Look::of(ui);
        let Some(axis) = font.axes.get(index) else { return };
        let rect = ui.allocate_space(vec2(ui.available_width(), HIGH)).1;
        let id = ui.scope_id().with("axis.map.points");
        let response = ui.interact(rect, id, Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, words.map.as_str()));
        ui.painter().rect(rect, look.radius_chip, look.paper, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        focus_ring(ui, &response, rect, look);

        // The ends stay as they were when a drag began, so that the points do not slide away under the pointer.
        let begun = self.drag.as_ref().filter(|drag| drag.point.is_some()).map(|drag| points(&drag.font, index, &axis.tag));
        let ends = Ends::of(begun.as_deref().unwrap_or(all), rect.shrink(INSIDE));
        let places: Vec<Pos2> = all.iter().map(|point| ends.at(*point)).collect();
        for two in places.windows(2) {
            if let [a, b] = two {
                ui.painter().line_segment([*a, *b], Stroke::new(1.5, look.hold));
            }
        }
        let doc = cx.view.doc.id;
        for (nth, at) in places.iter().enumerate() {
            let fill = if chosen == Some(nth) { look.hold } else { look.paper };
            ui.painter().circle(*at, POINT, fill, Stroke::new(1.5, look.hold));
            // What it is, for assistive technology and the control channel; the map takes the presses.
            let named = ui.interact(Rect::from_center_size(*at, Vec2::splat(2.0 * POINT)), id.with(nth), Sense::hover());
            let name = || words.point.fill(&[("n", &cx.app.tongue.count(nth + 1))]);
            named.widget_info(|| WidgetInfo::labeled(Role::Label, true, name()));
        }

        let near = |p: Pos2| {
            let far = |at: &Pos2| at.distance(p);
            let nearest = places.iter().enumerate().min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?;
            (far(nearest.1) < NEAR).then_some(nearest.0)
        };
        let press = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos());
        if response.clicked() {
            match response.interact_pointer_pos().and_then(near).and_then(|nth| all.get(nth)) {
                Some(point) => self.choose(doc, axis.id, point.0),
                None => self.chosen = None,
            }
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(nth) = press.and_then(near)
            && let Some(point) = all.get(nth)
        {
            self.choose(doc, axis.id, point.0);
            self.drag = Some(Drag { font: Arc::clone(font), point: Some(nth) });
            cx.begin(AxisWords::english().change_map.as_str());
        } else if let Some((nth, font)) = self.drag.as_ref().and_then(|drag| Some((drag.point?, Arc::clone(&drag.font)))) {
            self.drag_on(ui, cx, &response, &ends, index, axis, nth, font);
        }
        if let Some(nth) = chosen {
            self.point_fields(ui, cx, axis, all, nth, words);
        }
    }

    /// A point follows the pointer until the button is let go, or Escape puts it back.
    #[expect(clippy::too_many_arguments, reason = "the drag and where it stands")]
    fn drag_on(
        &mut self,
        ui: &Ui,
        cx: &mut PlaceCx<'_>,
        response: &egui::Response,
        ends: &Ends,
        index: usize,
        axis: &Axis,
        nth: usize,
        font: Arc<Font>,
    ) {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ui.ctx().stop_dragging();
            self.drag = None;
            cx.cancel();
            return;
        }
        if let Some(p) = response.interact_pointer_pos().filter(|_| response.dragged()) {
            let was = points(&font, index, &axis.tag);
            let (user, design) = ends.back(p);
            let to = between(&was, nth, (user.round(), design.round()));
            self.moves_to(to.0);
            cx.preview(set_point(&axis.tag, nth, to));
        }
        if response.drag_stopped() {
            self.drag = None;
            cx.commit();
        }
    }

    /// The numbers of the point that is selected.
    fn point_fields(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>, axis: &Axis, all: &[Point], nth: usize, words: &AxisWords) {
        let Some((user, design)) = all.get(nth).copied() else { return };
        let ([left, right], slot) = pair(ui);
        let to_user = Number::new(words.in_apps.as_str(), Some(user)).show(ui, left);
        let to_design = Number::new(words.in_design.as_str(), Some(design)).show(ui, right);
        if let Some(turn) = to_user {
            if let Turn::To(v) | Turn::Done(v) | Turn::Put(v) = turn {
                self.moves_to(v);
            }
            follow(cx, AxisWords::english().change_map.as_str(), turn, |v| set_point(&axis.tag, nth, (v, design)));
        }
        if let Some(turn) = to_design {
            follow(cx, AxisWords::english().change_map.as_str(), turn, |v| set_point(&axis.tag, nth, (user, v)));
        }
        if IconButton::new(Icon::Trash, words.delete_point.as_str()).off(all.len() < 3).show(ui, slot).clicked() {
            self.chosen = None;
            cx.run("axisMappings.removePoint", json!({ "axis": axis.tag, "index": nth }));
        }
    }

    /// A point halfway to the next one, on the line, so that nothing changes yet.
    fn add_point(&mut self, cx: &mut PlaceCx<'_>, axis: &Axis, all: &[Point], chosen: Option<usize>) {
        let wide = |i: usize| all.get(i).zip(all.get(i + 1)).map(|(a, b)| (b.1 - a.1).abs());
        let widest = (0..all.len()).filter_map(|i| Some((i, wide(i)?))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
        let Some(after) = chosen.filter(|i| wide(*i).is_some()).or(widest) else { return };
        let Some((a, b)) = all.get(after).zip(all.get(after + 1)) else { return };
        let half = (a.1 + b.1) / 2.0;
        let (low, high) = (a.1.min(b.1), a.1.max(b.1));
        let design = Some(half.round()).filter(|v| *v > low && *v < high).unwrap_or(half);
        // It lies on the line, which gives it its number.
        let user = a.0 + (b.0 - a.0) * (design - a.1) / (b.1 - a.1);
        self.choose(cx.view.doc.id, axis.id, user);
        cx.run("axisMappings.addPoint", json!({ "axis": axis.tag, "internal": design }));
    }
}

/// The two scales of the map: the numbers across, the design units up.
struct Ends {
    room: Rect,
    user: Point,
    design: Point,
}

impl Ends {
    fn of(points: &[Point], room: Rect) -> Ends {
        let ends = |of: fn(&Point) -> f64| {
            let (low, high) = points.iter().map(of).fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| (low.min(v), high.max(v)));
            if high - low >= APART {
                (low, high)
            } else if low.is_finite() {
                (low - 1.0, low + 1.0)
            } else {
                (0.0, 1.0)
            }
        };
        Ends { room, user: ends(|p| p.0), design: ends(|p| p.1) }
    }

    fn at(&self, (user, design): Point) -> Pos2 {
        let share = |v: f64, (low, high): Point| ((v - low) / (high - low)).clamp(0.0, 1.0) as f32;
        pos2(self.room.left() + share(user, self.user) * self.room.width(), self.room.bottom() - share(design, self.design) * self.room.height())
    }

    fn back(&self, p: Pos2) -> Point {
        let value = |share: f32, (low, high): Point| low + (high - low) * f64::from(share.clamp(0.0, 1.0));
        let across = (p.x - self.room.left()) / self.room.width().max(1.0);
        (value(across, self.user), value((self.room.bottom() - p.y) / self.room.height().max(1.0), self.design))
    }
}

/// Calls an axis `name`, unless another one is called that.
fn set_name(cx: &mut PlaceCx<'_>, list: &[Axis], axis: usize, name: &str, words: &AxisWords) {
    if name.is_empty() || list.get(axis).is_none_or(|a| a.name == name) {
        return;
    }
    if list.iter().any(|a| a.name == name) {
        cx.say(words.name_used.fill(&[("name", name)]));
        return;
    }
    cx.run("font.axes.set", json!({ "axis": axis, "name": name }));
}

/// Gives an axis the tag `tag`, unless it is none or another axis has it.
fn set_tag(cx: &mut PlaceCx<'_>, list: &[Axis], axis: usize, tag: &str, words: &AxisWords) {
    let printable = tag.chars().all(|c| (' '..='~').contains(&c));
    if tag.chars().count() != 4 || !printable || tag.starts_with(' ') {
        cx.say(words.tag_length.as_str());
        return;
    }
    // A shorter tag is written with spaces after it.
    if list.iter().enumerate().any(|(i, a)| i != axis && a.tag.trim_end() == tag.trim_end()) {
        cx.say(words.tag_used.fill(&[("tag", tag)]));
        return;
    }
    cx.run("font.axes.set", json!({ "axis": axis, "tag": tag }));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing)]

    use super::*;

    /// The trash can and the numbers under the map are for the point that is selected, whatever became of the map since.
    #[test]
    fn the_selected_point_goes_along_with_its_map() {
        let before: [Point; 3] = [(100.0, 0.0), (400.0, 400.0), (900.0, 1000.0)];
        let (weight, size) = (AxisId::default(), axis_of_a_font());
        let cases: [(usize, &[Point], Option<usize>); 7] = [
            (1, &before, Some(1)),
            // Its place on the axis is another one, alone or with all others.
            (1, &[(100.0, 10.0), (400.0, 420.0), (900.0, 990.0)], Some(1)),
            // One comes before it, and goes again with Undo.
            (1, &[(100.0, 0.0), (200.0, 150.0), (400.0, 400.0), (900.0, 1000.0)], Some(2)),
            (1, &[(400.0, 400.0), (900.0, 1000.0)], Some(0)),
            // It is gone, and another one has its place, or its place on the axis.
            (0, &[(400.0, 400.0), (900.0, 1000.0)], None),
            (1, &[(100.0, 0.0), (500.0, 400.0), (900.0, 1000.0)], None),
            (2, &[], None),
        ];
        for (nth, now, there) in cases {
            let mut form = Form::default();
            form.choose(1, weight, before[nth].0);
            assert_eq!(form.settle(1, weight, now, false), there, "{nth} in {now:?}");
            // One that is gone is selected no more when Undo brings it back.
            assert_eq!(form.settle(1, weight, &before, false), there.map(|_| nth), "{nth} in {now:?}, and back");
        }
        // This form moves it, in a drag that passes over other numbers.
        let moved = |user: f64| [(100.0, 0.0), (user, 420.0), (900.0, 1000.0)];
        for (end, there) in [(Some(600.0), 600.0), (None, 400.0)] {
            let mut form = Form::default();
            form.choose(1, weight, 400.0);
            for user in [500.0, 550.0] {
                form.moves_to(user);
                assert_eq!(form.settle(1, weight, &moved(user), true), Some(1), "at {user}");
            }
            // The button comes up at the last number, or Escape puts the point back.
            if let Some(user) = end {
                form.moves_to(user);
            }
            assert_eq!(form.settle(1, weight, &moved(there), false), Some(1), "{end:?}");
            assert_eq!(form.settle(1, weight, &moved(there), false), Some(1), "{end:?}, and it stays");
            assert_eq!(form.settle(1, weight, &moved(550.0), false), None, "{end:?}: the change is over");
        }
        // Another font, or another axis, with the same map: nothing is selected there.
        let mut form = Form::default();
        form.choose(1, weight, 400.0);
        for (doc, axis) in [(2, weight), (1, size)] {
            assert_eq!(form.settle(doc, axis, &before, false), None);
        }
        assert_eq!(form.settle(1, weight, &before, false), Some(1));
    }

    /// The number of an axis in an open font, which is not that of a new one.
    fn axis_of_a_font() -> AxisId {
        let mut font = Font::new("Map");
        font.axes = Arc::new(vec![Axis::default()]);
        glyphcraft_model::Ids::default().number(&mut font, None);
        font.axes.first().map(|axis| axis.id).unwrap_or_default()
    }
}
