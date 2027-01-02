//! One glyph of the panel Used In: the letter, what changes in it while something is dragged, and its own link.

use std::sync::Arc;

use egui::{Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use glyphcraft_geom::BezPath;
use glyphcraft_kit::engine::DocState;
use glyphcraft_kit::engine::cmd::same_change::Shown;
use glyphcraft_kit::engine::model::review::Review;
use glyphcraft_kit::engine::model::{Component, Font, Layer, Shape, metric};
use glyphcraft_kit::letters::fill;
use glyphcraft_kit::{Cx, Look, Ui, Way, size, t};

/// The sign of a cell's link or lock, and the room around it that takes a click.
const SIGN: f32 = 14.0;

pub struct Cell {
    pub name: String,
    /// The places of the component among the shapes of the glyph.
    pub parts: Vec<usize>,
    /// The open letter.
    pub open: bool,
    /// The link can reach it, so it has a link of its own.
    pub linked: bool,
    /// It doesn't show the form yet: its sign links it.
    pub take: bool,
}

pub enum Did {
    Open(String),
    /// Its link was clicked.
    Turn(String),
    /// The sign of one that waits was clicked.
    Take(String),
}

/// What all cells are drawn with.
pub struct Draws {
    pub master: String,
    /// The font before what is being dragged.
    pub rest: Option<Arc<Font>>,
    /// What the drag does to the other glyphs, before it is made.
    pub shown: Option<Shown>,
    pub held: bool,
    /// How low and how high the open letter and the component go: tall accents are in sight in every cell.
    pub reach: (f64, f64),
}

/// The lowest and the highest point of the glyphs `names`.
pub fn reach(cx: &Cx<'_>, doc: &DocState, names: &[&str], master: &str) -> (f64, f64) {
    let outlines = names.iter().filter_map(|name| cx.letters.outline(doc, name, master)).filter(|path| !path.elements().is_empty());
    outlines.fold((0.0, 0.0), |(low, high), path| {
        let bounds = glyphcraft_geom::Shape::bounding_box(&*path);
        (bounds.y0.min(low), bounds.y1.max(high))
    })
}

/// The letters of the font, all at one size and on one line: the height from descender to ascender, or further as `reach`
/// goes, and where the baseline lies in `room`.
fn frame(font: &Font, master: &str, room: Rect, reach: (f64, f64)) -> (f32, f32) {
    let em = f64::from(font.units_per_em);
    let found = font.master(master).ok();
    let at = |kind, usual: f64| found.and_then(|m| font.metric(m, kind)).map_or(usual, |value| value.pos);
    let (top, bottom) = (at(metric::ASCENDER, em * 0.8).max(reach.1), at(metric::DESCENDER, -em * 0.2).min(reach.0));
    let high = (top - bottom).max(em * 0.5) as f32;
    let scale = room.height() / high;
    (scale, room.bottom() + bottom as f32 * scale)
}

/// The glyph `name` alone, such as the component at the head.
pub fn alone(ui: &Ui, cx: &Cx<'_>, doc: &DocState, name: &str, master: &str, room: Rect) {
    let Some(path) = cx.letters.outline(doc, name, master) else { return };
    let width = doc.font.glyph(name).and_then(|glyph| glyph.layer(master)).map_or(0.0, |layer| layer.width);
    let (mut scale, baseline) = frame(&doc.font, master, room, (0.0, 0.0));
    let bounds = glyphcraft_geom::Shape::bounding_box(&*path);
    let mut at = pos2(room.center().x - width as f32 * scale / 2.0, baseline);
    // A mark has no width or stands above the letters: its drawing is put in the middle.
    if width <= 0.0 || at.y - bounds.y1 as f32 * scale < room.top() || at.y - bounds.y0 as f32 * scale > room.bottom() {
        let fits = (room.width() / bounds.width() as f32).min(room.height() / bounds.height() as f32);
        if fits.is_finite() {
            scale = scale.min(fits);
        }
        at = pos2(room.center().x - bounds.center().x as f32 * scale, room.center().y + bounds.center().y as f32 * scale);
    }
    fill(&ui.painter().with_clip_rect(room), &path, at, scale, Look::of(ui).ink);
}

fn component(layer: &Layer, at: usize) -> Option<&Component> {
    match layer.shapes.get(at) {
        Some(Shape::Component(own)) => Some(own),
        _ => None,
    }
}

/// The outlines of the components at `parts`, as `change` leaves them.
fn outlines(font: &Font, layer: &Layer, parts: &[usize], master: &str, change: Option<&Shown>) -> BezPath {
    let mut all = BezPath::new();
    for own in parts.iter().filter_map(|&at| component(layer, at)) {
        let changed = change.map(|change| change.on(own));
        if let Ok(path) = font.component_outline(changed.as_ref().unwrap_or(own), master) {
            all.extend(path);
        }
    }
    all
}

impl Cell {
    pub fn show(&self, ui: &mut Ui, cx: &Cx<'_>, draws: &Draws, rect: Rect) -> Option<Did> {
        let (doc, look) = (cx.doc()?, Look::of(ui));
        let glyph = doc.font.glyph(&self.name)?;
        let layer = glyph.layer(&draws.master)?;
        let out = self.linked && cx.stand.used_in.out.contains(&self.name);
        let locked = !self.open && (glyph.info.locked || self.parts.iter().any(|&at| component(layer, at).is_some_and(|own| own.info.locked)));
        let response = ui.interact(rect, ui.scope_id().with(&self.name), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &self.name));
        let ground = if self.open { look.soft } else { look.paper };
        ui.painter().rect(rect, size::RADIUS, ground, Stroke::new(1.0, look.line), StrokeKind::Inside);

        let room = rect.shrink2(vec2(2.0, rect.height() * 0.12));
        let (scale, baseline) = frame(&doc.font, &draws.master, room, draws.reach);
        let at = pos2(room.center().x - layer.width as f32 * scale / 2.0, baseline);
        let painter = ui.painter().with_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));

        // Before in gray and now in blue: what the drag will do to a linked glyph, or what it has done to this one.
        let will = draws.shown.as_ref().filter(|_| self.linked && !out && !locked);
        let before = match will {
            Some(_) => Some(outlines(&doc.font, layer, &self.parts, &draws.master, None)),
            None => draws.rest.as_ref().filter(|_| draws.held).and_then(|rest| {
                let layer = rest.glyph(&self.name)?.layer(&draws.master)?;
                Some(outlines(rest, layer, &self.parts, &draws.master, None))
            }),
        };
        let now = before.as_ref().map(|_| outlines(&doc.font, layer, &self.parts, &draws.master, will));
        match before.zip(now).filter(|(before, now)| before != now) {
            Some((before, now)) => {
                let mut rest = layer.clone();
                let mut place = 0;
                rest.shapes.retain(|_| {
                    let keep = !self.parts.contains(&place);
                    place += 1;
                    keep
                });
                fill(&painter, &before, at, scale, look.pale);
                fill(&painter, &doc.font.layer_outline_of(glyph, &rest).unwrap_or_default(), at, scale, look.ink);
                fill(&painter, &now, at, scale, look.hand);
            }
            None => {
                if let Some(path) = cx.letters.outline(doc, &self.name, &draws.master) {
                    fill(&painter, &path, at, scale, look.ink);
                }
            }
        }

        let corner = Way::of(rect).rect(Rect::from_min_size(rect.right_bottom() - vec2(SIGN + 3.0, SIGN + 3.0), vec2(SIGN, SIGN)));
        let over = ui.rect_contains_pointer(rect);
        let sign = match (locked, out || self.take) {
            (true, _) => Some(("lock", look.quiet)),
            (false, true) => Some(("link-broken", look.warn)),
            (false, false) => (self.linked && over).then_some(("link", look.quiet)),
        };
        let turns = (self.linked || self.take) && !locked && sign.is_some();
        if let Some((icon, color)) = sign {
            ui.painter().rect_filled(corner.expand(1.0), 3.0, ground);
            glyphcraft_kit::icons::paint(ui.painter(), corner.center(), icon, SIGN, color);
        }
        let on_sign = turns && response.interact_pointer_pos().is_some_and(|pointer| corner.expand(3.0).contains(pointer));
        let character = glyph.unicodes.first().copied().and_then(char::from_u32).filter(|c| !c.is_control() && !c.is_whitespace());
        let mut hint = character.map_or_else(|| self.name.clone(), |c| format!("{}  {c}", self.name));
        // Why the link leaves it as it is.
        let why = if locked {
            Some(t("Locked"))
        } else if (out || self.take) && glyph.info.review() == Some(Review::Reviewed) {
            Some(t("Reviewed"))
        } else {
            out.then(|| t("Left Out"))
        };
        if let Some(why) = why {
            hint = format!("{hint}  {why}");
        }
        let did = if response.clicked() && on_sign && self.take {
            Some(Did::Take(self.name.clone()))
        } else if response.clicked() && on_sign {
            Some(Did::Turn(self.name.clone()))
        } else if response.double_clicked() && !self.open {
            Some(Did::Open(self.name.clone()))
        } else {
            None
        };
        response.on_hover_text(hint);
        did
    }
}
