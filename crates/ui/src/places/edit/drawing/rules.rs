//! Pulling a guide out of the rulers ([`shared`]) onto the paper.

use std::sync::Arc;

use craft::behavior::kurbo::Point as KPoint;
use craft::behavior::{Cursor, CursorPriority};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::cursor;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{CursorIcon, Key, Pos2, Rect, Sense, Ui, vec2};
use glyphcraft_geom::Point;
use glyphcraft_model::Shape;
use glyphcraft_tools::{GuideRef, GuideScope, Item, Rulers, Selection};
use serde_json::json;

use super::numbers::Edited;
use super::{Draw, DrawWords};
use crate::canvas::camera::Camera;
use crate::canvas::tools::tokens::ToolTokens;
use crate::canvas::tools::{Over, across_guide, apply};
use crate::places::shared::rulers as shared;
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, kit};

/// The angles of the guides the two rulers give: the top one's lie, the left one's stand.
const LIES: f64 = 0.0;
const STANDS: f64 = 90.0;

/// A guide on its way out of a ruler, from the press to the release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pull {
    angle: f64,
    /// The guides the letter had before.
    index: usize,
    at: At,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    /// On its ruler: there is no guide yet, or no more.
    Ruler,
    /// On the paper, in font units.
    Paper([f64; 2]),
    /// Put back with Escape while the button is still down.
    Back,
}

impl Draw {
    /// Draws both rulers where they show, whatever tool is on; a press on one pulls a guide for the letter `edited` onto the paper. Returns
    /// whether the pointer is theirs.
    ///
    /// They count in the units of the glyph that is edited, as Properties does, also where it is open inside a letter. A place that
    /// turns or slants it leaves no level numbers of its own: there they count in the letter's units and give no guide.
    pub(super) fn rulers(&mut self, ui: &Ui, room: Rect, cx: &mut PlaceCx<'_>, edited: Option<&Edited>) -> bool {
        if !cx.old_window().view.display.rulers {
            if self.guide.is_some() {
                self.put_back(cx);
                self.guide = None;
            }
            return false;
        }
        let app = cx.old_window();
        let camera = apply::camera(app);
        let along = camera.along();
        let counts = if along.is_some() { camera } else { camera.letter() };
        let rulers = shared::Rulers::new(room, counts.affine() * KPoint::ZERO, counts.scale());
        let rulers = along.map_or(rulers, |along| rulers.with_scale(along));
        rulers.paint(ui);
        let part = |rect: Rect, name: &str| ui.interact(rect, cx.slot.with(name), Sense::click_and_drag());
        let (corner, across, down) = (part(rulers.corner, "ruler corner"), part(rulers.top, "ruler top"), part(rulers.left, "ruler left"));
        let hovered = corner.hovered() || across.hovered() || down.hovered();
        let Some(edited) = edited.filter(|_| along.is_some()) else {
            // There is no letter a guide could go to, or the numbers are not those of the one that is edited.
            self.put_back(cx);
            self.guide = None;
            return hovered;
        };
        let across = across.on_hover_cursor(CursorIcon::ResizeVertical);
        let down = down.on_hover_cursor(CursorIcon::ResizeHorizontal);
        let edges = Rulers { left: f64::from(rulers.left.right()), top: f64::from(rulers.top.bottom()) };
        for (response, angle) in [(&across, LIES), (&down, STANDS)] {
            // The guide comes with the press; egui tells of a drag only some points later.
            if self.guide.is_none() && response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) {
                if !cx.old_window().view.display.guides {
                    cx.run("view.showGuides", json!({ "on": true }));
                }
                cx.begin(DrawWords::english().add_guide.as_str());
                let index = cx.old_window().models.canvas.glyph.as_ref().map_or(0, |g| g.layer.info.guides.len());
                self.guide = Some(Pull { angle, index, at: At::Ruler });
            }
        }
        let pulls = self.guide.is_some();
        self.pull(ui, room, edges, cx, edited, &camera);
        pulls || hovered
    }

    /// One pass of pulling a guide: it follows the pointer, is gone while it is on its ruler, and stays where the button
    /// is let go. Escape puts it back.
    fn pull(&mut self, ui: &Ui, room: Rect, edges: Rulers, cx: &mut PlaceCx<'_>, edited: &Edited, camera: &Camera) {
        let Some(mut pull) = self.guide else { return };
        let (pointer, down, free, escape) =
            ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_down(), i.modifiers.ctrl, i.key_pressed(Key::Escape)));
        if escape {
            self.put_back(cx);
        } else if let Some(at) = pointer.filter(|p| p.is_finite() && self.pulls()) {
            let font = camera.to_font(at);
            if edges.take(pull.angle, Point::new(f64::from(at.x), f64::from(at.y))) {
                if matches!(pull.at, At::Paper(_)) {
                    // The change starts over, without the guide.
                    cx.cancel();
                    cx.begin(DrawWords::english().add_guide.as_str());
                }
                pull.at = At::Ruler;
            } else if font.x.is_finite() && font.y.is_finite() {
                let (mut x, mut y) = (font.x.round(), font.y.round());
                if !free {
                    let ([across, up], nodes) = (camera.along().unwrap_or([camera.scale(); 2]), nodes(cx));
                    if pull.angle == LIES {
                        y = near(nodes.iter().map(|n| n.1), font.y, up.abs()).unwrap_or(y);
                    } else {
                        x = near(nodes.iter().map(|n| n.0), font.x, across.abs()).unwrap_or(x);
                    }
                }
                if pull.at != At::Paper([x, y]) {
                    let side = if cx.old_window().view.edits_background() { "background" } else { "foreground" };
                    let params = json!({
                        "glyph": &*cx.glyph, "layer": edited.layer, "side": side, "x": x, "y": y, "angle": pull.angle,
                    });
                    cx.preview(CommandRef::with_params("guide.add", params));
                }
                pull.at = At::Paper([x, y]);
                self.number(ui, room, at, if pull.angle == LIES { y } else { x });
            }
            self.guide = Some(pull);
            let icon = across_guide(pull.angle);
            cursor::request(ui.ctx(), Cursor::System(icon), CursorPriority::Drag);
        }
        if down {
            return;
        }
        match self.guide.take().map(|p| p.at) {
            Some(At::Paper(_)) => {
                cx.commit();
                let app = cx.old_window();
                if super::peeks::selects(app.tools.toolbox.base_id()) {
                    // The Delete key takes it out again. Another tool keeps what it works on.
                    let guide = GuideRef { scope: GuideScope::Local, index: pull.index };
                    app.select(Selection::from_items([Item::Guide(guide)]));
                }
            }
            Some(At::Ruler) => cx.cancel(),
            Some(At::Back) | None => {}
        }
    }

    /// Whether a guide is on its way out of a ruler.
    fn pulls(&self) -> bool {
        self.guide.is_some_and(|p| p.at != At::Back)
    }

    /// Escape while a guide is pulled: it is gone, and the drag does nothing more.
    pub(super) fn put_back(&mut self, cx: &mut PlaceCx<'_>) {
        if self.pulls() {
            cx.cancel();
        }
        if let Some(pull) = &mut self.guide {
            pull.at = At::Back;
        }
    }

    /// Where the pulled guide is, beside the pointer.
    fn number(&self, ui: &Ui, room: Rect, at: Pos2, value: f64) {
        let look = Look::of(ui);
        let painter = ui.painter().with_clip_rect(room);
        let galley = kit::lay(&painter, &kit::number(value), font(size::CAPTION), look.paper);
        let rect = Rect::from_min_size(at + vec2(gap::M, gap::M), galley.size() + vec2(2.0 * gap::XS, 2.0 * gap::XS));
        painter.rect_filled(rect, size::RADIUS_CHIP, look.text);
        painter.galley(rect.min + vec2(gap::XS, gap::XS), galley, look.paper);
    }

    /// A drag that starts on a locked guide, or on a part that stays where it is, moves nothing: says why, once a drag.
    pub(super) fn tell_locked(&mut self, ui: &Ui, room: Rect, cx: &mut PlaceCx<'_>) {
        let (down, drags, from) = ui.input(|i| (i.pointer.primary_down(), i.pointer.is_decidedly_dragging(), i.pointer.press_origin()));
        if !down {
            self.lock_told = false;
        } else if drags && !self.lock_told {
            self.lock_told = true;
            let locked = matches!(cx.old_window().tools.over, Over::Guide { locked: true, .. });
            if locked && !self.over && from.is_some_and(|p| room.contains(p)) {
                cx.say(Env::of(ui).words::<DrawWords>().guide_locked.as_str());
            } else if let Some(from) = from.filter(|p| !self.over && room.contains(*p)) {
                self.tell_part(from, cx);
            }
        }
    }
}

/// The guide of Cmd+G, for the letter that is edited: through its two selected nodes, else level at the pointer, or in the
/// middle of the paper when the pointer is not over it. Returns whether there is a letter a guide can go to.
pub(crate) fn add_guide(ui: &Ui, paper: Rect, cx: &mut PlaceCx<'_>) -> bool {
    let at = ui.input(|i| i.pointer.hover_pos()).filter(|at| paper.contains(*at)).unwrap_or_else(|| paper.center());
    let held = Arc::clone(&cx.glyph);
    let app = cx.old_window();
    let camera = apply::camera(app);
    // Where the letter is turned or slanted the canvas gives no level numbers, as at the rulers. With a tool that does not draw
    // the canvas may show another letter than the held one.
    let Some(glyph) = app.models.canvas.glyph.as_ref().filter(|glyph| glyph.name == *held && camera.along().is_some()) else { return false };
    let (layer, index) = (glyph.layer.id.clone(), glyph.layer.info.guides.len());
    let selected = app.view.selected().selection.points.clone();
    let on_curve = |&(shape, node): &(usize, usize)| match glyph.layer.shapes.get(shape) {
        Some(Shape::Path(path)) => path.nodes.get(node).is_some_and(|n| n.on_curve()),
        _ => false,
    };
    let through: Vec<(usize, usize)> = selected.into_iter().filter(on_curve).collect();
    let side = if app.view.edits_background() { "background" } else { "foreground" };
    let font = camera.to_font(at);
    let mut params = json!({ "glyph": &*cx.glyph, "layer": layer, "side": side });
    let place = match through.as_slice() {
        [a, b] => json!({ "throughPoints": [[a.0, a.1], [b.0, b.1]] }),
        _ if font.x.is_finite() && font.y.is_finite() => json!({ "x": font.x.round(), "y": font.y.round(), "angle": LIES }),
        _ => return false,
    };
    if let (Some(params), Some(place)) = (params.as_object_mut(), place.as_object()) {
        params.extend(place.clone());
    }
    if !cx.old_window().view.display.guides {
        cx.run("view.showGuides", json!({ "on": true }));
    }
    let guide = GuideRef { scope: GuideScope::Local, index };
    cx.edit_selecting(CommandRef::with_params("guide.add", params), Selection::from_items([Item::Guide(guide)]));
    true
}

/// The on-curve points of the letter on the canvas.
fn nodes(cx: &mut PlaceCx<'_>) -> Vec<(f64, f64)> {
    let Some(glyph) = cx.old_window().models.canvas.glyph.as_ref() else { return Vec::new() };
    let paths = glyph.layer.shapes.iter().filter_map(|s| if let Shape::Path(p) = s { Some(p) } else { None });
    paths.flat_map(|p| &p.nodes).filter(|n| n.on_curve()).map(|n| (n.x, n.y)).collect()
}

/// The one of `values` a guide at `to` snaps to.
fn near(values: impl Iterator<Item = f64>, to: f64, scale: f64) -> Option<f64> {
    let reach = f64::from(ToolTokens::standard().snap_distance);
    values.filter(|v| (v - to).abs() * scale <= reach).min_by(|a, b| (a - to).abs().total_cmp(&(b - to).abs()))
}
