//! What lies behind the open letter: the ground of its box, zones and heights, guides, the background and the other drawings
//! whose eye is open in Layers.

use std::sync::{Arc, OnceLock};

use egui::{Align2, Color32, FontId, Painter, Rect, Shape, Stroke, Vec2, pos2, vec2};
use glyphcraft_kit::engine::cmd::guide::{keep_in_scope, out_of_scope};
use glyphcraft_kit::engine::cmd::layer_display::canvas_outline;
use glyphcraft_kit::engine::model::glyphdata::GlyphData;
use glyphcraft_kit::engine::model::guide_follow::{Holder, placed_x};
use glyphcraft_kit::engine::model::shown_metrics::{ShownMetric, shown_metrics};
use glyphcraft_kit::engine::model::{Guide, Layer, LayerSide};
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{gap, icons, size};
use glyphcraft_tools::{GuideRef, GuideScope, Selection, side_view};
use kurbo::BezPath;

use crate::open::{Open, without};
use crate::{BACKGROUND, GUIDES, METRICS, lean, squares};

/// What is known of glyphs by their names and characters.
pub(crate) fn data() -> Option<&'static GlyphData> {
    static DATA: OnceLock<Option<GlyphData>> = OnceLock::new();
    DATA.get_or_init(|| GlyphData::new().ok()).as_ref()
}

/// The character a glyph of this name stands for.
pub(crate) fn character(name: &str) -> Option<char> {
    data()?.record(name).and_then(|record| record.unicode).and_then(char::from_u32)
}

/// From this height of the em on the heights say their numbers.
pub(crate) const ROOMY: f64 = 380.0;
/// The narrowest box, on the screen, that has room for those numbers.
pub(crate) const LEAST_BOX: f32 = 40.0;
/// A letter narrower than this, in parts of the em, has no box of its own.
const THIN: f64 = 0.1;
/// How far the lines of such a letter go to both sides of its origin at least, and at most, in parts of the em.
pub(crate) const BESIDE: f64 = 0.25;
const FARTHEST: f64 = 1.0;
/// The dot by which a guide is moved.
const DOT: f32 = 3.0;

/// Whether a letter this wide is without a box, as most accents are.
pub(crate) fn is_thin(width: f64, em: f64) -> bool {
    width.abs() < THIN * em
}

/// From where to where the lines of a drawing go: over its box, and where it has none, to both sides of the origin and past
/// its anchors and its `ink`, which is from left to right.
pub(crate) fn reach(layer: &Layer, ink: Option<(f64, f64)>, em: f64) -> (f64, f64) {
    if !is_thin(layer.width, em) {
        return (layer.width.min(0.0), layer.width.max(0.0));
    }
    let edges = ink.into_iter().flat_map(|(left, right)| [left, right]).chain(layer.anchors.iter().map(|anchor| anchor.x));
    let edges = edges.filter(|edge| edge.is_finite()).map(|edge| edge.clamp(-FARTHEST * em, FARTHEST * em));
    edges.fold((-BESIDE * em, BESIDE * em), |(left, right), edge| (left.min(edge), right.max(edge)))
}

/// The same for the open letter.
pub(crate) fn sides(open: &Open<'_>) -> (f64, f64) {
    let ink = open.outline().filter(|path| !path.elements().is_empty()).map(|path| kurbo::Shape::bounding_box(&*path));
    reach(&open.layer, ink.map(|ink| (ink.x0, ink.x1)), f64::from(open.doc.font.units_per_em))
}

/// Whether the open letter stands on another one, as an accent does: its heights are not those of the letter below.
fn stands_on_other(open: &Open<'_>) -> bool {
    // Accents are placed on their letters in lines only.
    !open.page.plan.flow.columns() && (open.origin.y - open.page.screen(0.0, open.row.baseline).y).abs() > 0.5
}

/// The heights of the letter, without the lines meant for other letters.
fn shown(open: &Open<'_>) -> Vec<ShownMetric> {
    let mut lines = shown_metrics(&open.doc.font, open.master, open.glyph, None);
    if lines.iter().any(|line| line.filter.is_some())
        && let Some(data) = data()
    {
        keep_in_scope(&mut lines, &open.doc.font, data, open.glyph, open.master);
    }
    lines
}

/// The highest of the letter's heights.
pub(crate) fn top(open: &Open<'_>) -> f64 {
    shown(open).iter().map(|metric| metric.y).fold(0.0, f64::max)
}

/// The lowest line of the letter.
pub(crate) fn bottom(open: &Open<'_>) -> f64 {
    shown_metrics(&open.doc.font, open.master, open.glyph, None).iter().map(|metric| metric.y).fold(0.0, f64::min)
}

/// The heights and the bands of the letter, for the marks of the nodes that touch them; none while they are hidden.
pub(crate) fn heights(open: &Open<'_>) -> (Vec<f64>, Vec<(f64, f64)>) {
    if !open.page.cx.is_on(METRICS) {
        return Default::default();
    }
    let heights = shown(open).iter().map(|metric| metric.y).collect();
    (heights, open.doc.font.alignment_zones(open.master).iter().map(|zone| (zone.pos, zone.pos + zone.size)).collect())
}

/// The ground of the box: from 0 to the width, from the lowest height to the highest. It lies under all letters. It is the paper
/// on the gray of the line, without a tint: one judges a drawing on it.
pub(crate) fn ground(painter: &Painter, open: &Open<'_>) {
    let heights = shown(open);
    let y = |pick: fn(f64, f64) -> f64| heights.iter().map(|metric| metric.y).reduce(pick);
    if let Some((low, high)) = y(f64::min).zip(y(f64::max)) {
        let width = open.layer.width;
        if open.shift(high) == open.shift(low) {
            painter.rect_filled(Rect::from_two_pos(open.boxed(0.0, high), open.boxed(width, low)), 0.0, open.page.look.paper);
        } else {
            let corners = vec![open.boxed(0.0, high), open.boxed(width, high), open.boxed(width, low), open.boxed(0.0, low)];
            painter.add(Shape::convex_polygon(corners, open.page.look.paper, Stroke::NONE));
        }
    }
}

pub(crate) fn paint(painter: &Painter, open: &Open<'_>, selection: &Selection) {
    let (cx, look) = (open.page.cx, &open.page.look);
    let font = &open.doc.font;
    let heights = shown(open);
    let thin = is_thin(open.layer.width, f64::from(font.units_per_em));
    let (left, right) = sides(open);
    let sides = open.at(left, 0.0).x..=open.at(right, 0.0).x;
    let roomy = open.page.em(open.row) > ROOMY && sides.end() - sides.start() >= LEAST_BOX;
    if cx.is_on(METRICS) && !(thin && stands_on_other(open)) {
        for zone in font.alignment_zones(open.master) {
            let (low, high) = (zone.pos, zone.pos + zone.size);
            if open.shift(high) == open.shift(low) {
                let band = Rect::from_two_pos(open.boxed(left, low), open.boxed(right, high));
                painter.rect_filled(band, 0.0, look.drawn.zone);
            } else {
                let corners = vec![open.boxed(left, high), open.boxed(right, high), open.boxed(right, low), open.boxed(left, low)];
                painter.add(Shape::convex_polygon(corners, look.drawn.zone, Stroke::NONE));
            }
        }
        let mut written: Vec<Rect> = Vec::new();
        for (i, metric) in heights.iter().enumerate() {
            let y = open.at(0.0, metric.y).y;
            let moved = (open.shift(metric.y) * open.scale) as f32;
            painter.hline(sides.start() + moved..=sides.end() + moved, y, Stroke::new(1.0, look.drawn.height));
            // The numbers of the heights only where there is room for them, and one for heights that are the same.
            let same = heights.iter().take(i).any(|other| other.y.round() == metric.y.round());
            if roomy && !same {
                let words = format!("{}", metric.y.round());
                // That of the highest one stands below its line: above it is the place of the bar that says what doesn't match.
                let highest = heights.iter().all(|other| other.y <= metric.y);
                let (at, side) = if highest { (y + 1.0, Align2::LEFT_TOP) } else { (y - 1.0, Align2::LEFT_BOTTOM) };
                let galley = painter.layout_no_wrap(words, FontId::proportional(size::SMALL), look.quiet);
                let mut place = side.anchor_size(pos2(*sides.start() + moved + gap::xs(), at), galley.size());
                // Where two lines are close, the number moves along its line, past the one that stands there.
                while let Some(other) = written.iter().find(|other| other.intersects(place)) {
                    place = place.translate(vec2(other.right() + gap::xs() - place.left(), 0.0));
                }
                written.push(place);
                painter.galley(place.min, galley, look.quiet);
            }
        }
        // Where there is no box, this line says where the letter begins and ends.
        let ends = |pick: fn(f64, f64) -> f64| heights.iter().map(|metric| metric.y).reduce(pick);
        if let Some((low, high)) = ends(f64::min).zip(ends(f64::max)) {
            let stroke = Stroke::new(1.0, look.drawn.height);
            if thin {
                painter.line_segment([open.boxed(0.0, high), open.boxed(0.0, low)], stroke);
            } else if open.lean.is_some() {
                // The sides of the box of an italic letter are drawn: they tell it from the slant.
                for x in [0.0, open.layer.width] {
                    painter.line_segment([open.boxed(x, high), open.boxed(x, low)], stroke);
                }
            }
            if !squares::shows(open) {
                let sides = [0.0, open.layer.width];
                lean::guides(painter, open, sides.get(..if thin { 1 } else { 2 }).unwrap_or_default(), (low, high));
            }
        }
    }
    if cx.is_on(GUIDES) {
        guides(painter, open, selection);
    }
    // Who works in the background sees the front behind it.
    let other = match open.side {
        LayerSide::Foreground if open.layer.is_background_layer() => cx.letters.outline(open.doc, &open.glyph.name, &open.master.id),
        LayerSide::Foreground => background(open, &open.layer.id).filter(|_| cx.is_on(BACKGROUND)),
        LayerSide::Background | LayerSide::Mask | LayerSide::BackgroundMask => cx.letters.outline(open.doc, &open.glyph.name, &open.layer.id),
    };
    // Behind a further background lies the one the letter holds itself, too.
    let held = Some(&open.master.id).filter(|_| open.layer.is_background_layer() && cx.is_on(BACKGROUND));
    let held = held.and_then(|master| background(open, master));
    // Behind a background the letter is a pale surface, so that no line of it is taken for one that is drawn.
    let letter = if cx.background_open() {
        if let Some(path) = &other {
            fill(painter, path, open.origin, open.scale as f32, look.ink.gamma_multiply(0.12));
        }
        None
    } else {
        other
    };
    for path in letter.into_iter().chain(held) {
        painter.extend(open.lines(&path, Stroke::new(1.0, look.drawn.background)));
    }
    // While all masters are changed, all of them are seen.
    let every = glyphcraft_kit::every_master_shown(painter.ctx());
    // A master is compared in every letter, a version only in its own, and a background lies behind the drawings of its place.
    let shown = |other: &Layer| {
        if other.is_background_layer() {
            other.info.visible && other.lies_behind(&open.master.id)
        } else if font.master(&other.id).is_ok() {
            every || cx.desk.compared.contains(&other.id)
        } else {
            other.info.visible
        }
    };
    for other in open.glyph.layers.iter().filter(|other| other.id != open.layer.id && shown(other)) {
        if let Some(path) = cx.letters.outline(open.doc, &open.glyph.name, &other.id) {
            let color = if other.is_background_layer() { look.drawn.background } else { look.drawn.layers };
            painter.extend(open.lines(&path, Stroke::new(1.0, color)));
        }
    }
    // And with them the anchors of the names that are selected, where each has them.
    let selected = cx.tab().map(|tab| &tab.selection.anchors).filter(|_| every);
    for other in open.glyph.layers.iter().filter(|other| other.id != open.layer.id && font.master(&other.id).is_ok()) {
        for anchor in other.anchors.iter().filter(|anchor| selected.is_some_and(|names| names.iter().any(|name| *name == anchor.name))) {
            painter.circle_filled(open.at(anchor.x, anchor.y), DOT, look.drawn.layers);
        }
    }
}

/// The outline of the background of the drawing `id`, without the shapes that are hidden.
fn background(open: &Open<'_>, id: &str) -> Option<Arc<BezPath>> {
    let (cx, hidden) = (open.page.cx, &open.page.cx.desk.hidden);
    let own = open.glyph.layers.iter().find(|layer| layer.id == id)?;
    let hides = own.info.background.as_ref().is_some_and(|held| held.shapes.iter().any(|shape| hidden.contains(&shape.id())));
    if !hides {
        return cx.letters.background(open.doc, &open.glyph.name, id);
    }
    let layer = without(side_view(own, LayerSide::Background).into_owned(), hidden);
    Some(Arc::new(canvas_outline(&open.doc.font, &layer)))
}

/// Those of the letter are blue, those of the master red. They end with the line one works in, unless the letter is large.
fn guides(painter: &Painter, open: &Open<'_>, selection: &Selection) {
    let (page, look) = (open.page, &open.page.look);
    let row = page.band(open.row.top, open.row.bottom);
    let room = if page.large() { page.room } else { page.room.intersect(row) };
    let painter = painter.with_clip_rect(painter.clip_rect().intersect(room));
    // A guide may be for some letters only.
    let limited = open.master.guides.iter().any(|guide| guide.filter.is_some());
    let data = if limited { data() } else { None };
    let hidden = data.map_or_else(Vec::new, |data| out_of_scope(&open.doc.font, data, open.glyph, open.master));
    let global = open.master.guides.iter().enumerate().filter(|(index, _)| !hidden.contains(index));
    let global = global.map(|(index, guide)| (GuideScope::Global, Holder::Master, look.drawn.font_guide, index, guide));
    let local = open.layer.info.guides.iter().enumerate().map(|(index, guide)| (GuideScope::Local, Holder::Layer, look.drawn.guide, index, guide));
    for (scope, holder, color, index, guide) in global.chain(local) {
        let chosen = selection.guides.contains(&GuideRef { scope, index });
        line(&painter, open, guide, placed_x(guide, holder, open.layer.width), color, chosen);
    }
}

fn line(painter: &Painter, open: &Open<'_>, guide: &Guide, x: f64, color: Color32, chosen: bool) {
    let at = open.at(x, guide.y);
    let (sin, cos) = (guide.angle.to_radians() as f32).sin_cos();
    let along = vec2(cos, -sin);
    let room = painter.clip_rect();
    // Long enough to cross the whole room, wherever its dot is.
    let reach = at.distance(room.center()) + room.size().length();
    if !(reach.is_finite() && reach < 1e6 && along.length() > 0.5) {
        return;
    }
    let color = if chosen { color } else { color.gamma_multiply(0.6) };
    painter.line_segment([at - along * reach, at + along * reach], Stroke::new(if chosen { 1.5 } else { 1.0 }, color));
    if guide.locked {
        painter.rect_filled(Rect::from_center_size(at, Vec2::splat(14.0)), 3.0, open.page.look.paper);
        icons::paint(painter, at, "lock", 12.0, color);
    } else if chosen {
        painter.circle_filled(at, DOT + 1.0, color);
    } else {
        painter.circle(at, DOT, open.page.look.paper, Stroke::new(1.0, color));
    }
    if let Some(name) = guide.name.as_deref().filter(|name| !name.is_empty()) {
        let name: String = name.chars().take(60).collect();
        painter.text(at + vec2(gap::s(), -2.0), Align2::LEFT_BOTTOM, name, FontId::proportional(size::SMALL), color);
    }
}
