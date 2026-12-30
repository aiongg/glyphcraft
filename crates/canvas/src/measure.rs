//! The numbers of the Measure tool: along the line that was dragged, how thick each stem is and how wide each space, also
//! across several letters. They stand beside the line and never on each other. A guide that shows distances has the same
//! numbers, for the open letter.

use egui::{Align2, FontId, Pos2, Rect, Ui, Vec2, vec2};
use glyphcraft_geom::Point;
use glyphcraft_kit::{Look, Tool, Value, gap, json, size};
use glyphcraft_tools::{Overlay, OverlayKind};
use glyphcraft_widgets::Asked;
use glyphcraft_widgets::fields::trimmed;

use crate::Page;
use crate::dimensions::Stretch;
use crate::open::Open;

/// The most letters a line is measured across: what the engine takes.
const MOST: usize = 200;
/// The most numbers drawn.
const NUMBERS: usize = 300;
/// How often a number that would cover another moves on.
const TRIES: usize = 6;

pub(crate) fn paint(ui: &Ui, page: &Page<'_>, asked: &Asked, overlays: &[Overlay]) {
    let ruler = overlays.iter().find_map(|overlay| match overlay {
        Overlay::Line { kind: OverlayKind::Ruler, from, to } => Some((*from, *to)),
        _ => None,
    });
    let (Some((from, to)), Tool::Measure, Some(open)) = (ruler, page.cx.tool(), Open::of(page)) else { return };
    let Some(letter) = page.cx.tab().and_then(|tab| tab.open_place()).and_then(|place| page.plan.letter(place)).map(|(_, letter)| letter) else {
        return;
    };
    // The letters of the row that the line can touch, each at its place from the origin of the open one.
    let (left, right) = (from.x.min(to.x), from.x.max(to.x));
    let near = open.row.letters.iter().filter_map(|other| {
        let (x, wide) = ((other.x - letter.x) / open.row.scale, other.advance / open.row.scale);
        // An outline may reach over its sides.
        let over = f64::from(open.doc.font.units_per_em) / 2.0;
        (x - over <= right && x + wide + over >= left).then(|| json!({ "glyph": other.glyph, "layer": other.master, "x": x, "y": 0.0 }))
    });
    let question = json!({
        "glyph": open.glyph.name, "layer": open.layer.id, "side": open.side.as_str(), "from": [from.x, from.y], "to": [to.x, to.y],
        "placements": near.take(MOST).collect::<Vec<Value>>(),
    });
    let Some(answer) = asked.get(ui, page.cx, "measure.ruler", &question) else { return };
    let ends = [open.at(from.x, from.y), open.at(to.x, to.y)];
    let along = (ends[1] - ends[0]).normalized();
    let stretches = numbers(ui, (&|x, y| open.at(x, y), &page.look), &answer, along, Some((ends[1] + along * gap::l(), length(from, to))));
    crate::dimensions::add_buttons(ui, page, &stretches);
}

/// The length and the angle of the line.
pub(crate) fn length(from: Point, to: Point) -> String {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let mut angle = dy.atan2(dx).to_degrees();
    // The way the line was dragged doesn't matter.
    if angle > 90.0 {
        angle -= 180.0;
    } else if angle <= -90.0 {
        angle += 180.0;
    }
    format!("{}  {}°", trimmed(dx.hypot(dy), 1), trimmed(angle, 1))
}

/// The most guides whose distances show at once.
const GUIDES_MEASURED: usize = 8;

/// The distances between the outlines along each guide that shows them.
pub(crate) fn guides(ui: &Ui, page: &Page<'_>, asked: &mut Vec<Asked>) {
    let Some(open) = Open::of(page).filter(|_| page.cx.is_on(crate::GUIDES)) else { return };
    let own = open.layer.info.guides.iter().enumerate().map(|(index, guide)| ("local", index, guide));
    let all = open.master.guides.iter().enumerate().map(|(index, guide)| ("global", index, guide));
    let measured = own.chain(all).filter(|(_, _, guide)| guide.show_measurement).take(GUIDES_MEASURED);
    for (at, (scope, index, guide)) in measured.enumerate() {
        if asked.len() <= at {
            asked.push(Asked::default());
        }
        let question =
            json!({ "glyph": open.glyph.name, "layer": open.layer.id, "side": open.side.as_str(), "guide": { "scope": scope, "index": index } });
        let Some(answer) = asked.get(at).and_then(|asked| asked.get(ui, page.cx, "measure.ruler", &question)) else { continue };
        let (sin, cos) = (guide.angle.to_radians() as f32).sin_cos();
        numbers(ui, (&|x, y| open.at(x, y), &page.look), &answer, vec2(cos, -sin), None);
    }
}

/// The crossings of an answer of `measure.ruler` and the distances between them, beside a line that runs `along`. `end` is
/// what stands at its end.
pub(crate) fn numbers(
    ui: &Ui,
    (at, look): (&dyn Fn(f64, f64) -> Pos2, &Look),
    answer: &Value,
    along: Vec2,
    end: Option<(Pos2, String)>,
) -> Vec<Stretch> {
    // The numbers stand above the line, or at its right.
    let aside = if along.x.abs() > 0.3 { along.rot90() * -along.x.signum() } else { along.rot90() * -along.y.signum() };
    let aside = if aside.y > 0.0 && along.x.abs() > 0.3 { -aside } else { aside };
    let number = |of: &Value, key: &str| of.get(key).and_then(Value::as_f64);
    let list = |key: &str| answer.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let crossings: Vec<Pos2> = list("crossings").iter().filter_map(|point| Some(at(number(point, "x")?, number(point, "y")?))).collect();
    let painter = ui.painter();
    for at in &crossings {
        painter.circle_filled(*at, 2.5, look.hand);
    }
    let mut taken: Vec<Rect> = Vec::new();
    let mut stretches = Vec::new();
    let mut write = |at: Pos2, words: String, strong: bool, aside: Vec2| {
        let ink = if strong { look.text } else { look.quiet };
        let galley = painter.layout_no_wrap(words, FontId::proportional(size::SMALL), ink);
        let half = galley.size() / 2.0 + vec2(3.0, 1.0);
        // As far from the line as the words reach towards it.
        let mut center = at + aside * (gap::s() + half.x * aside.x.abs() + half.y * aside.y.abs());
        let mut place = Rect::from_center_size(center, half * 2.0);
        for _ in 0..TRIES {
            if !taken.iter().any(|other| other.intersects(place)) {
                break;
            }
            center += aside * (2.0 * half.y + 1.0);
            place = Rect::from_center_size(center, half * 2.0);
        }
        taken.push(place);
        painter.rect_filled(place, size::RADIUS, look.paper.gamma_multiply(0.9));
        painter.galley(Align2::CENTER_CENTER.anchor_size(center, galley.size()).min, galley, ink);
        place
    };
    for gap in list("gaps").iter().take(NUMBERS) {
        let end = |key: &str| gap.get(key).and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()).and_then(|at| crossings.get(at));
        let (Some(from), Some(to), Some(distance)) = (end("from"), end("to"), number(gap, "distance")) else { continue };
        let inside = gap.get("inside").and_then(Value::as_bool).unwrap_or(false);
        let place = write(*from + (*to - *from) / 2.0, trimmed(distance, 1), inside, aside);
        let glyph = |key: &str| {
            let at = gap.get(key).and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok())?;
            let crossing = list("crossings").get(at)?;
            Some(Point::new(number(crossing, "x")?, number(crossing, "y")?))
        };
        if inside && let (Some(from), Some(to)) = (glyph("from"), glyph("to")) {
            stretches.push(Stretch { place, from, to });
        }
    }
    if let Some((at, words)) = end {
        write(at, words, false, along);
    }
    stretches
}
