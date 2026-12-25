//! The part Overlay of the large view (card K8): every member of the group over each other, at the side it shares.
//!
//! Only that side counts. The members stand with its outermost point at one place, in front of the zone that the engine
//! compares (`kerning.similarGlyphs`), and fade behind it. Where a member differs by more than groups from shapes allow, its
//! line is red. An italic glyph is measured slanted back, so its zone leans as it does.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use craft::behavior::kurbo::{BezPath, PathEl, Point};
use egui::{Align2, Color32, Pos2, Rect, Role, ScrollArea, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use glyphcraft_model::{Font, MAX_COORDINATE, metric};
use glyphcraft_spacing::measure::slant_at;
use serde_json::{Value, json};

use super::shapes::DEPTH;
use super::{Act, GroupWords, Page};
use crate::places::PlaceCx;
use crate::places::kit::{self, Way, number, say};
use crate::places::properties::p28_groups::{ALIKE, Both, Group, group_side};
use crate::places::shared::cell::{self, Cell};
use crate::places::shared::line::Side;
use crate::places::shared::store::{View, WeightKey};
use crate::places::tokens::{Look, bold, font, part};

/// The drawing as the card has it: its size, the em, where the baseline is, and where the edge of a left and of a right
/// side is. It is as large as the room allows.
const BOX: Vec2 = vec2(640.0, 390.0);
const EM: f32 = 380.0;
const BASE: f32 = 316.0;
const EDGE: [f32; 2] = [200.0, 440.0];
/// The colour of the zone, and of the filling of what is selected, in parts of the full one.
const ZONE: f32 = 0.18;
const FILLED: f32 = 0.14;
/// The widths of the lines of the members, of the selected ones and of what differs.
const LINES: [f32; 3] = [0.9, 1.6, 1.8];
/// How strong the lines are with few members and with more than [`FEW`], and what is left of that far behind the zone.
const STRONG: [f32; 2] = [0.8, 0.5];
const FEW: usize = 12;
const LEFT: f32 = 0.22;
/// How far from the edge they are at that, in parts of the em, and in how many steps they get there.
const FAR: f64 = 0.4;
const FADES: u8 = 10;
/// The parts a line is cut into for its colours, of the em, and how exactly curves are followed, in points.
const CUT: f64 = 0.01;
const EXACT: f64 = 0.1;
/// Most pieces one straight line is cut into.
const PIECES: f64 = 1_000.0;
/// Most members that are measured, and that are drawn.
const MEASURED: usize = 1_000;
const DRAWN: usize = 200;

/// The head and the cells of the differences, the size of the glyph in a cell, the height of its number and the room
/// between two cells.
const HEAD: f32 = 34.0;
const CELL: Vec2 = vec2(48.0, 58.0);
const GLYPH: f32 = 26.0;
const NUMBER: f32 = 20.0;
const GAP: f32 = 2.0;

/// The side of a glyph in a master: the outermost point, and the heights where it differs from that of the first one.
#[derive(Default)]
struct Edge {
    at: f64,
    beyond: Vec<[f64; 2]>,
}

/// A member with how far its side is from that of the first one; `None` where it cannot be measured.
struct Member {
    name: Arc<str>,
    difference: Option<f64>,
    edges: HashMap<String, Edge>,
}

/// The members, the largest difference first, and what they were measured for.
struct Found {
    font: Arc<Font>,
    side: Side,
    group: String,
    /// The glyph the others are compared with: the one the group goes by.
    lead: Option<Arc<str>>,
    members: Vec<Member>,
    /// How far inward the sides are compared, by master.
    depths: HashMap<String, f64>,
}

/// How a piece of a line is drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    /// So many steps on its way to the weakest.
    Fades(u8),
    Differs,
}

/// Pieces of an outline of one style each, in points from where the edge meets the baseline.
type Pieces = Vec<(Style, Vec<Vec2>)>;

/// The pieces of the members in their order, and what they were made for.
struct Lines {
    found: Rc<Found>,
    weight: WeightKey,
    drawn: Vec<u64>,
    scale: f32,
    pieces: Vec<Pieces>,
}

/// What the part keeps from pass to pass.
#[derive(Default)]
pub(super) struct State {
    found: Option<Rc<Found>>,
    lines: Option<Lines>,
}

/// How the side of a glyph stands in the drawing.
#[derive(Clone, Copy)]
struct Stand {
    side: Side,
    /// The outermost point, and how far the measuring line leans at the baseline and more with every unit of height.
    edge: f64,
    leans: [f64; 2],
}

impl Stand {
    fn lean(&self, y: f64) -> f64 {
        let [at, more] = self.leans;
        at + more * y
    }

    /// How far inward from the edge a point is.
    fn inward(&self, p: Point) -> f64 {
        let from = p.x - self.lean(p.y) - self.edge;
        if self.side == Side::Left { from } else { -from }
    }
}

/// `value` of each master as the weight of `view` has it; `None` where a master has none.
fn blended(view: &View, value: impl Fn(&str) -> Option<f64>) -> Option<f64> {
    let weight = view.weight()?;
    if weight.blend.is_empty() {
        return None;
    }
    weight.blend.iter().map(|(master, share)| Some(value(master)? * share)).sum()
}

/// How `member` stands at the weight of `view`. One without a measured side stands by its outermost point of all.
fn stand(view: &View, side: Side, member: &Member) -> Stand {
    let font = &view.doc.font;
    let layer = font.glyph(&member.name).and_then(|glyph| Some((glyph, glyph.layer(view.weight()?.nearest()?)?)));
    let lean = |y: f64| layer.map_or(0.0, |(glyph, layer)| slant_at(font, glyph, layer, y));
    let (at, up) = (lean(0.0), lean(1.0));
    match blended(view, |master| member.edges.get(master).map(|edge| edge.at)) {
        Some(edge) => Stand { side, edge, leans: [at, up - at] },
        None => {
            let bounds = view.get(&member.name).bounds;
            let edge = bounds.map_or(0.0, |bounds| if side == Side::Left { bounds.x0 } else { bounds.x1 });
            Stand { side, edge, leans: [0.0, 0.0] }
        }
    }
}

/// Measures the members `names` of `group`.
fn measure(cx: &mut PlaceCx<'_>, side: Side, group: &Group, names: &[Arc<str>]) -> Found {
    let doc = Rc::clone(&cx.view.doc);
    let mut found = Found {
        font: Arc::clone(&doc.font),
        side,
        group: group.name.clone(),
        lead: group.lead().cloned(),
        members: Vec::with_capacity(names.len()),
        depths: HashMap::new(),
    };
    let mut told: HashMap<String, (f64, HashMap<String, Edge>)> = HashMap::new();
    if let Some(lead) = group.lead() {
        let glyphs: Vec<&str> = names.iter().map(|name| &**name).take(MEASURED).collect();
        let params = json!({
            "glyph": &**lead, "side": group_side(side).name(), "maxDifference": MAX_COORDINATE,
            "limit": ALIKE * cx.view.em(), "glyphs": glyphs,
        });
        // A glyph that cannot be measured, as one without an outline, is like no other one.
        let reply = cx.query("kerning.similarGlyphs", &params).unwrap_or_default();
        let list = |value: &Value, key: &str| value.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
        let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_string);
        let units = |value: &Value, key: &str| value.get(key).and_then(Value::as_f64);
        let edges = |value: &Value| -> HashMap<String, Edge> {
            let one = |one: &Value| {
                let height = |ends: &Value| Some([ends.get(0)?.as_f64()?, ends.get(1)?.as_f64()?]);
                Some((text(one, "master")?, Edge { at: units(one, "edge")?, beyond: list(one, "beyond").iter().filter_map(height).collect() }))
            };
            list(value, "masters").iter().filter_map(one).collect()
        };
        let own = edges(&reply);
        found.depths = list(&reply, "masters").iter().filter_map(|one| Some((text(one, "master")?, units(one, "depth")?))).collect();
        if !own.is_empty() {
            told.insert(lead.to_string(), (0.0, own));
        }
        for one in list(&reply, "glyphs") {
            if let (Some(name), Some(difference)) = (text(&one, "glyph"), units(&one, "difference")) {
                told.insert(name, (difference, edges(&one)));
            }
        }
    }
    for name in names {
        let (difference, edges) = told.remove(&**name).map_or_else(Default::default, |(difference, edges)| (Some(difference), edges));
        found.members.push(Member { name: Arc::clone(name), difference, edges });
    }
    let far = |member: &Member| member.difference.unwrap_or(-1.0);
    found.members.sort_by(|a, b| far(b).total_cmp(&far(a)));
    found
}

/// Cuts `outline` into pieces: what differs, at the heights `beyond` and no further inward than `depth`, and the rest by how
/// far behind the zone it is.
fn cut(outline: &BezPath, stand: Stand, (depth, beyond): (f64, &[[f64; 2]]), (em, scale): (f64, f64)) -> Pieces {
    let style = |p: Point| {
        let inward = stand.inward(p);
        if inward <= depth && beyond.iter().any(|[bottom, top]| (*bottom..=*top).contains(&p.y)) {
            return Style::Differs;
        }
        let share = (inward - depth) / (FAR * em - depth).max(em * CUT);
        Style::Fades((share.clamp(0.0, 1.0) * f64::from(FADES)).round() as u8)
    };
    let point = |p: Point| vec2(((p.x - stand.edge) * scale) as f32, (-p.y * scale) as f32);
    let mut out: Pieces = Vec::new();
    let mut joins = false;
    let mut line = |a: Point, b: Point, joins: &mut bool| {
        // `clamp` keeps NaN, which would draw no piece at all.
        #[allow(clippy::manual_clamp)]
        let parts = ((b - a).hypot() / (em * CUT)).ceil().max(1.0).min(PIECES);
        for nth in 0..parts as usize {
            let (from, to) = (a.lerp(b, nth as f64 / parts), a.lerp(b, (nth + 1) as f64 / parts));
            let style = style(from.midpoint(to));
            match out.last_mut() {
                Some((last, points)) if *joins && *last == style => points.push(point(to)),
                _ => out.push((style, vec![point(from), point(to)])),
            }
            *joins = true;
        }
    };
    let (mut first, mut at) = (Point::ZERO, Point::ZERO);
    glyphcraft_geom::flatten(outline, EXACT / scale, |el| match el {
        PathEl::MoveTo(p) => {
            (first, at, joins) = (p, p, false);
        }
        PathEl::LineTo(p) => {
            line(at, p, &mut joins);
            at = p;
        }
        PathEl::ClosePath => {
            if at != first {
                line(at, first, &mut joins);
            }
            at = first;
        }
        _ => {}
    });
    out.retain(|(_, points)| points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    out
}

/// What the drawing is painted with.
struct Drawing<'a> {
    view: &'a View,
    painter: egui::Painter,
    look: &'a Look,
    /// Where the edge meets the baseline.
    origin: Pos2,
    scale: f32,
}

impl Drawing<'_> {
    /// The heights of the font, and the zone that is compared, `depth` units wide, where `lead` has its edge.
    fn ground(&self, room: Rect, lead: Stand, depth: f64) {
        let scale = f64::from(self.scale);
        let zone = [room.top(), room.bottom()].map(|y| {
            let lean = lead.lean(f64::from(self.origin.y - y) / scale);
            let inner = if lead.side == Side::Left { depth } else { -depth };
            [lean, lean + inner].map(|x| pos2(self.origin.x + (x * scale) as f32, y))
        });
        let [[a, b], [c, d]] = zone;
        self.painter.add(Shape::convex_polygon(vec![a, b, d, c], self.look.side.gamma_multiply(ZONE), Stroke::NONE));
        for height in [0.0, self.view.level(metric::X_HEIGHT, 0.5), self.view.level(metric::CAP_HEIGHT, 0.7)] {
            let y = self.origin.y - (height * scale) as f32;
            self.painter.hline(room.x_range(), y, Stroke::new(1.0, self.look.line));
        }
    }

    fn lines(&self, pieces: &[(Style, Vec<Vec2>)], wide: f32, colour: impl Fn(Style) -> Option<Color32>) {
        for (style, points) in pieces {
            if let Some(colour) = colour(*style) {
                let points = points.iter().map(|p| self.origin + *p).collect();
                self.painter.add(Shape::line(points, Stroke::new(wide, colour)));
            }
        }
    }
}

/// `colour` as strong as `style` leaves it; nothing of what differs, which is drawn over everything.
fn faded(colour: Color32, style: Style) -> Option<Color32> {
    match style {
        Style::Fades(step) => Some(colour.gamma_multiply(1.0 - (1.0 - LEFT) * f32::from(step) / f32::from(FADES))),
        Style::Differs => None,
    }
}

/// Draws the part over the whole room of `ui`. `page` has the group, the side and the selected glyphs.
pub(super) fn show(page: &mut Page, ui: &mut Ui, all: &Both, cx: &mut PlaceCx<'_>, words: &GroupWords) -> Option<Act> {
    let view = cx.view.clone();
    let group = page.group(all)?;
    let side = page.side;
    let same = |found: &Rc<Found>| {
        (found.side, found.group.as_str()) == (side, group.name.as_str()) && (Arc::ptr_eq(&found.font, &view.doc.font) || cx.changing())
    };
    let found = match page.overlay.found.as_ref().filter(|found| same(found)) {
        Some(found) => Rc::clone(found),
        None => {
            let names = page.names(all, &view);
            let found = Rc::new(measure(cx, side, group, &names));
            page.overlay.found = Some(Rc::clone(&found));
            found
        }
    };
    let whole = ui.max_rect();
    let low = (HEAD + CELL.y + part::M).min(whole.height() / 2.0);
    let (over, under) = whole.split_top_bottom_at_y(whole.bottom() - low);
    page.drawing(ui, over, (&view, &found), cx);
    page.differences(ui, under, &found, cx, words);
    None
}

/// `scroll` over the members of `group`, `wide` points wide, at its right end where they show for the first time or their number
/// changed.
fn from_the_end(ui: &Ui, scroll: ScrollArea, group: &str, wide: f32) -> ScrollArea {
    let key = ui.scope_id().with(("kerning group differences wide", group));
    let before = ui.data_mut(|d| d.get_temp::<f32>(key));
    if before == Some(wide) {
        return scroll;
    }
    ui.data_mut(|d| d.insert_temp(key, wide));
    scroll.horizontal_scroll_offset(wide - ui.available_width())
}

impl Page {
    /// The members over each other, in `room`.
    fn drawing(&mut self, ui: &Ui, room: Rect, (view, found): (&View, &Rc<Found>), cx: &PlaceCx<'_>) {
        let look = &Look::of(ui);
        let em = view.em();
        let fits = (room.width() / BOX.x).min(room.height() / BOX.y).max(0.05);
        let corner = room.center() - BOX * fits / 2.0;
        let [left, right] = EDGE;
        let edge = if self.side == Side::Left { left } else { right };
        let (origin, scale) = (corner + vec2(edge, BASE) * fits, EM * fits / em as f32);
        let depth = blended(view, |master| found.depths.get(master).copied()).unwrap_or(DEPTH * view.level(metric::X_HEIGHT, 0.5));
        let drawing = Drawing { view, painter: ui.painter_at(room), look, origin, scale };

        let shown = found.members.get(..found.members.len().min(DRAWN)).unwrap_or_default();
        let lead = found.members.iter().find(|member| Some(&member.name) == found.lead.as_ref());
        if let Some(lead) = lead.or_else(|| shown.first()) {
            drawing.ground(room, stand(view, self.side, lead), depth);
        }
        let glyphs: Vec<_> = shown.iter().map(|member| view.get(&member.name)).collect();
        let drawn: Vec<u64> = glyphs.iter().map(|glyph| glyph.id).collect();
        let kept = self.overlay.lines.take();
        let weight = view.key();
        let same = |lines: &Lines| Rc::ptr_eq(&lines.found, found) && lines.weight == weight && lines.drawn == drawn && lines.scale == scale;
        let lines = kept.filter(same).unwrap_or_else(|| {
            let nearest = view.weight().and_then(|weight| weight.nearest());
            let pieces = shown.iter().zip(&glyphs).map(|(member, glyph)| {
                let differs = member.difference.is_some_and(|far| far > ALIKE * em);
                let edge = nearest.and_then(|master| member.edges.get(master)).filter(|_| differs);
                let beyond = edge.map(|edge| edge.beyond.as_slice()).unwrap_or_default();
                cut(&glyph.outline, stand(view, self.side, member), (depth, beyond), (em, f64::from(scale)))
            });
            Lines { found: Rc::clone(found), weight: weight.clone(), drawn: drawn.clone(), scale, pieces: pieces.collect() }
        });

        let [thin, thick, thickest] = LINES;
        let [few, many] = STRONG;
        let quiet = look.between.gamma_multiply(if shown.len() > FEW { many } else { few });
        let (selected, others): (Vec<usize>, Vec<usize>) =
            (0..shown.len()).partition(|nth| shown.get(*nth).is_some_and(|member| self.glyphs.contains(&member.name)));
        let pieces = |nth: &usize| lines.pieces.get(*nth);
        for pieces in others.iter().filter_map(pieces) {
            drawing.lines(pieces, thin, |style| faded(quiet, style));
        }
        for nth in &selected {
            if let (Some(member), Some(glyph)) = (shown.get(*nth), glyphs.get(*nth)) {
                let at = pos2(origin.x - (stand(view, self.side, member).edge * f64::from(scale)) as f32, origin.y);
                cx.ink.letter(&drawing.painter, glyph, at, scale, look.hold.gamma_multiply(FILLED));
            }
        }
        for pieces in selected.iter().filter_map(pieces) {
            drawing.lines(pieces, thick, |style| faded(look.hold, style));
        }
        for pieces in &lines.pieces {
            drawing.lines(pieces, thickest, |style| (style == Style::Differs).then_some(look.bad));
        }
        self.overlay.lines = Some(lines);
    }

    /// The members with how far they are from the first one, in `room`. A press selects one.
    fn differences(&mut self, ui: &mut Ui, room: Rect, found: &Found, cx: &PlaceCx<'_>, words: &GroupWords) {
        let look = &Look::of(ui);
        let view = &cx.view;
        ui.painter().rect_filled(room, 0.0, look.pane);
        ui.painter().hline(room.x_range(), room.top() + 0.5, look.rule());
        let line = room.shrink2(vec2(part::SIDE, 0.0));
        let title = super::super::fill(words.difference_from.as_str(), "glyph", found.lead.as_deref().unwrap_or_default());
        let way = Way::of(line);
        say(ui, way.pos(pos2(line.left(), line.top() + HEAD / 2.0)), way.anchor(Align2::LEFT_CENTER), &title, bold(part::TEXT), look.text);

        let row = Rect::from_min_max(pos2(line.left(), line.top() + HEAD), line.max);
        let limit = ALIKE * view.em();
        let step = CELL.x + GAP;
        let mut pressed = None;
        // Turned here and once more by the part, it runs from the left in every language: what is wider than its room goes over
        // the right end, where egui scrolls to. The cells turn in it.
        let down = kit::way::layout(egui::Layout::top_down(egui::Align::Min));
        kit::part(ui, row, "kerning group differences", down, |ui| {
            kit::bare_scroll(ui);
            let scroll = ScrollArea::horizontal().id_salt(("kerning group differences", &found.group)).auto_shrink([false, false]);
            let mut wide = step * found.members.len() as f32;
            let scroll = if kit::way::from_right() {
                wide = wide.max(ui.available_width());
                from_the_end(ui, scroll, &found.group, wide)
            } else {
                scroll
            };
            scroll.show_viewport(ui, |ui, seen| {
                ui.set_width(wide);
                let corner = ui.max_rect().min;
                let way = Way::of(Rect::from_min_size(corner, vec2(wide, CELL.y)));
                let seen = Way::of(Rect::from_min_size(Pos2::ZERO, vec2(wide, CELL.y))).rect(seen);
                let first = (seen.left() / step).floor().max(0.0) as usize;
                let last = (seen.right() / step).ceil().max(0.0) as usize;
                for (nth, member) in found.members.iter().enumerate().take(last).skip(first) {
                    let rect = way.rect(Rect::from_min_size(corner + vec2(nth as f32 * step, 0.0), CELL));
                    let on = self.glyphs.contains(&member.name);
                    let response = ui.interact(rect, ui.scope_id().with(("difference", nth)), Sense::click());
                    response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &*member.name));
                    if on || response.hovered() {
                        ui.painter().rect_filled(rect, part::S, if on { look.soft } else { look.band });
                    }
                    let above = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - NUMBER)).shrink2(vec2(GAP, 0.0));
                    let stand = Cell { room: above, base: above.center().y + GLYPH * 0.35, scale: GLYPH / view.em() as f32 };
                    cell::letter(ui.painter(), look, view, cx.ink, &member.name, stand, look.ink);
                    let text = member.difference.map_or_else(|| "–".to_string(), |far| number(far.round()));
                    let (face, ink) = match member.difference {
                        Some(far) if far > limit => (bold(part::OVER_LIST), look.bad),
                        _ => (font(part::OVER_LIST), if on { look.hold } else { look.quiet }),
                    };
                    say(ui, pos2(rect.center().x, rect.bottom() - NUMBER / 2.0), Align2::CENTER_CENTER, &text, face, ink);
                    if response.on_hover_text(&*member.name).clicked() {
                        pressed = Some(Arc::clone(&member.name));
                    }
                }
            });
        });
        if let Some(name) = pressed {
            let names: Vec<Arc<str>> = found.members.iter().map(|member| Arc::clone(&member.name)).collect();
            self.press(&name, ui.input(|i| i.modifiers), &names);
        }
    }
}
