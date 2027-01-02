//! What the panel Dimensions (20.1.11) has on the canvas, while it is open: the cuts of the open letter with their
//! numbers, **+** beside a number of *Measure* to add its cut, and moving a cut by a new line across a stroke.

use egui::{Align2, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use glyphcraft_geom::Point;
use glyphcraft_kit::{Cx, Tool, Value, gap, json, plain, size, t};
use glyphcraft_tools::{Overlay, OverlayKind};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;

use crate::Page;
use crate::open::Open;

const PANEL: &str = "20.1.11";
/// The side of the button **+**.
const ADD: f32 = 18.0;

/// The line of Measure as it was when a cut began to move; `None` while none moves.
#[derive(Default)]
pub(crate) struct Moving(Option<Option<(Point, Point)>>);

/// A stretch of a stroke that *Measure* shows the thickness of: where its number stands and its two ends.
pub(crate) struct Stretch {
    pub place: Rect,
    pub from: Point,
    pub to: Point,
}

fn open_panel(page: &Page<'_>) -> bool {
    page.cx.stand.panels.contains(&PANEL)
}

pub(crate) fn marks(ui: &Ui, page: &Page<'_>, asked: &Asked) {
    let Some(open) = Open::of(page).filter(|open| open_panel(page) && open.layer.id == open.master.id) else { return };
    let question = json!({ "master": open.master.id, "script": page.cx.stand.dimensions.script });
    if page.cx.stand.dimensions.script.is_empty() {
        return;
    }
    let Some(answer) = asked.get(ui, page.cx, "dimensions.getCuts", &question) else { return };
    let glyphs = answer.get("glyphs").and_then(Value::as_array);
    let cuts = glyphs.and_then(|all| all.iter().find(|glyph| glyph["glyph"] == open.glyph.name.as_str())).and_then(|glyph| glyph["cuts"].as_array());
    let (painter, look) = (ui.painter(), &open.page.look);
    for cut in cuts.into_iter().flatten() {
        let Some(thickness) = cut.get("thickness").and_then(Value::as_f64) else { continue };
        let end = |key: &str| Some((cut.get(key)?.get(0)?.as_f64()?, cut.get(key)?.get(1)?.as_f64()?));
        let (Some(from), Some(to)) = (end("from"), end("to")) else { continue };
        let ends = [open.at(from.0, from.1), open.at(to.0, to.1)];
        painter.line_segment(ends, Stroke::new(2.6, look.text));
        // Above a level stroke, at the right of an upright one.
        let [a, b] = ends;
        let (at, align) = if (b.y - a.y).abs() > (b.x - a.x).abs() {
            (if a.y < b.y { a } else { b } - vec2(0.0, gap::s()), Align2::CENTER_BOTTOM)
        } else {
            (if a.x > b.x { a } else { b } + vec2(gap::s(), 0.0), Align2::LEFT_CENTER)
        };
        let galley = painter.layout_no_wrap(trimmed(thickness.round(), 0), FontId::proportional(size::SMALL), look.text);
        let place = align.anchor_size(at, galley.size());
        painter.rect_filled(place.expand2(vec2(2.0, 0.0)), size::RADIUS, look.paper.gamma_multiply(0.9));
        painter.galley(place.min, galley, look.text);
    }
}

fn ruler(overlays: &[Overlay]) -> Option<(Point, Point)> {
    overlays.iter().find_map(|overlay| match overlay {
        Overlay::Line { kind: OverlayKind::Ruler, from, to } => Some((*from, *to)),
        _ => None,
    })
}

/// The command that moves the cut in hand, or adds one, where the line from `from` to `to` crosses a stroke.
fn cut(cx: &Cx<'_>, glyph: String, master: String, from: Point, to: Point) {
    let script = cx.stand.dimensions.script.clone();
    let moving = cx.stand.dimensions.moving.as_ref().filter(|(of, _)| *of == glyph).map(|(_, cut)| *cut);
    let mut params = json!({ "glyph": glyph, "master": master, "script": script, "from": [from.x, from.y], "to": [to.x, to.y] });
    cx.work(move |session, _, stand| {
        let command = match (moving, params.as_object_mut()) {
            (Some(cut), Some(params)) => {
                params.insert("cut".to_owned(), cut.into());
                "dimensions.moveCut"
            }
            _ => "dimensions.addCut",
        };
        match session.execute(command, &params) {
            Ok(_) => {
                stand.dimensions.moving = None;
                None
            }
            Err(e) => Some(plain(&e)),
        }
    });
}

/// A line drawn with *Measure* puts the cut in hand there.
pub(crate) fn moves(ui: &Ui, page: &Page<'_>, held: &mut Moving, overlays: &[Overlay]) {
    if page.cx.stand.dimensions.moving.is_none() {
        held.0 = None;
        return;
    }
    if page.cx.tool() != Tool::Measure {
        held.0 = None;
        page.cx.desk(|_, stand| stand.dimensions.moving = None);
        return;
    }
    let now = ruler(overlays);
    let Some(before) = held.0 else {
        held.0 = Some(now);
        return;
    };
    let Some(open) = Open::of(page) else { return };
    if now != before
        && !ui.input(|input| input.pointer.any_down())
        && let Some((from, to)) = now
        && from != to
    {
        held.0 = Some(now);
        cut(page.cx, open.glyph.name.to_string(), open.master.id.clone(), from, to);
    }
}

/// **+** beside each number of *Measure* that is a stroke of the open letter.
pub(crate) fn add_buttons(ui: &Ui, page: &Page<'_>, stretches: &[Stretch]) {
    let Some(open) = Open::of(page).filter(|open| open_panel(page) && open.layer.id == open.master.id) else { return };
    let Some(doc) = page.cx.doc() else { return };
    let Some(outline) = page.cx.letters.outline(doc, &open.glyph.name, &open.layer.id) else { return };
    let (painter, look) = (ui.painter(), &open.page.look);
    for (at, stretch) in stretches.iter().enumerate() {
        let middle = stretch.from.midpoint(stretch.to);
        // The line also crosses the letters beside the open one.
        if !kurbo::Shape::contains(&*outline, kurbo::Point::new(middle.x, middle.y)) {
            continue;
        }
        let room = Rect::from_min_size(pos2(stretch.place.right() + gap::xs(), stretch.place.center().y - ADD / 2.0), vec2(ADD, ADD));
        // It takes the drag too, else the press would reach Measure below, whose new line takes the button away.
        let response = ui.interact(room, ui.scope_id().with(("add dimension", at)), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Add Dimension")));
        let ground = if response.hovered() { look.hover } else { look.paper };
        painter.rect(room, size::RADIUS, ground, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        let (center, ink) = (room.center(), Stroke::new(1.4, look.text));
        painter.hline(center.x - 4.0..=center.x + 4.0, center.y, ink);
        painter.vline(center.x, center.y - 4.0..=center.y + 4.0, ink);
        if response.clicked() {
            // Just past its two edges, so that the line crosses this stroke and no other.
            let along = (stretch.to - stretch.from).normalize() * 0.5;
            cut(page.cx, open.glyph.name.to_string(), open.master.id.clone(), stretch.from - along, stretch.to + along);
        }
    }
}
