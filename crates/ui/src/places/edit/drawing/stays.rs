//! What a drag or an arrow cannot move says why, at the pointer or at the part: a component that an anchor holds, or that
//! is alone in its letter. A button there lets go of it in every weight.

use std::sync::Arc;

use craft::behavior::kurbo::{Point, Shape as _};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Area, Frame, Key, Margin, Order, Pos2, Rect, Ui, vec2};
use glyphcraft_engine::components::align::{Standing, standing};
use glyphcraft_model::{Font, Glyph, Layer, Shape};
use glyphcraft_tools::{Item, Key as ToolKey};
use serde_json::{Value, json};

use super::{Draw, DrawWords, peeks};
use crate::app::{GlyphCraftApp, Msg};
use crate::canvas::camera::Camera;
use crate::canvas::tools::{Over, ToolInput, active_layer};
use crate::places::tokens::{Look, font, gap, size};
use crate::places::{PlaceCx, kit};

/// A part that did not move.
#[derive(Clone, Debug, PartialEq)]
pub struct Stays {
    letter: Arc<str>,
    /// The id of the drawing, and the part's place among its shapes.
    layer: String,
    shape: usize,
    /// The anchor that holds it; `None` for a component alone in its letter.
    by: Option<String>,
    at: Pos2,
}

/// The one shape that is held, when nothing else is.
fn only(app: &GlyphCraftApp) -> Option<usize> {
    match app.tools.selection.items().as_slice() {
        [Item::Shape(shape)] => Some(*shape),
        _ => None,
    }
}

/// What keeps the unlocked component `shape` of `layer` where it is: the name of an anchor, or that it is alone.
fn keeper(font: &Font, glyph: &Glyph, layer: &Layer, shape: usize) -> Option<Option<String>> {
    if !matches!(layer.shapes.get(shape), Some(Shape::Component(part)) if !part.info.locked) {
        return None;
    }
    match standing(font, glyph, layer).ok()?.into_iter().find(|(i, _)| *i == shape)?.1 {
        Standing::Held(name) => Some(Some(name)),
        Standing::Alone => Some(None),
        Standing::Beside => None,
    }
}

/// Whether `msg` brings the tools an arrow that was pressed.
fn arrow(msg: &Msg) -> bool {
    matches!(msg, Msg::Tool(ToolInput::Key(ev)) if ev.pressed && matches!(ev.key, ToolKey::Left | ToolKey::Right | ToolKey::Up | ToolKey::Down))
}

impl Draw {
    /// Arrows the canvas read in this pass and that do not move the one part that is held: they go no further, and the
    /// reason shows at the part.
    pub(super) fn tell_arrows(&mut self, room: Rect, cx: &mut PlaceCx<'_>) {
        let letter = Arc::clone(&cx.focus.glyph);
        let app = cx.old_window();
        if !app.sent.iter().any(arrow) || app.view.edit_background {
            return;
        }
        let Some(shape) = only(app) else { return };
        let Ok(font) = app.session.font() else { return };
        let Some((glyph, layer)) = font.glyph(&letter).zip(active_layer(font, &app.view)) else { return };
        if glyph.info.locked {
            return;
        }
        let Some(by) = keeper(font, glyph, layer, shape) else { return };
        let camera = app.models.canvas.glyph.as_ref().map(|g| Camera::new(app.view.canvas, g.ascender));
        let part = if let Some(Shape::Component(part)) = layer.shapes.get(shape) { font.component_outline(part, &layer.master).ok() } else { None };
        let corner = part.filter(|p| !p.elements().is_empty()).zip(camera).map(|(outline, camera)| {
            let bounds = outline.bounding_box();
            camera.to_screen(Point::new(bounds.x1, bounds.y0))
        });
        let at = corner.filter(|p| p.is_finite()).unwrap_or_else(|| room.center());
        self.stays = Some(Stays { letter, layer: layer.id.clone(), shape, by, at });
        app.sent.retain(|msg| !arrow(msg));
    }

    /// A drag that began on a part at `at` and does not move it: remembers why.
    pub(super) fn tell_part(&mut self, at: Pos2, cx: &mut PlaceCx<'_>) {
        let letter = Arc::clone(&cx.focus.glyph);
        let app = cx.old_window();
        if !matches!(app.tools.over, Over::Thing { .. }) || app.tools.changes() || app.view.edit_background || !peeks::selects(app.view.tool) {
            return;
        }
        let Some(shape) = only(app) else { return };
        let Ok(font) = app.session.font() else { return };
        let Some((glyph, layer)) = font.glyph(&letter).zip(active_layer(font, &app.view)) else { return };
        if glyph.info.locked {
            return;
        }
        self.stays = keeper(font, glyph, layer, shape).map(|by| Stays { letter, layer: layer.id.clone(), shape, by, at });
    }

    /// Shows why a part did not move until something else is held or pressed. Returns whether the pointer is on it.
    pub(super) fn part_stays(&mut self, ui: &Ui, room: Rect, cx: &mut PlaceCx<'_>) -> bool {
        let Some(stays) = self.stays.clone() else { return false };
        let app = cx.old_window();
        let same = only(app) == Some(stays.shape)
            && app.session.font().is_ok_and(|font| active_layer(font, &app.view).is_some_and(|layer| layer.id == stays.layer))
            && *cx.focus.glyph == *stays.letter;
        if !same || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.stays = None;
            return false;
        }
        let words = Env::of(ui).words::<DrawWords>();
        let why = match &stays.by {
            Some(name) => words.held_by.fill(&[("name", name.as_str())]),
            None => words.placed.as_str().to_string(),
        };
        let area = Area::new(cx.slot.with("part stays")).order(Order::Foreground).fixed_pos(stays.at + vec2(gap::M, gap::M)).constrain_to(room);
        let shown = area.show(ui.ctx(), |ui| {
            // A layer of its own has the window's look, also over paper that is kept light.
            let look = Look::of(ui);
            let frame = Frame::new().fill(look.paper).stroke(look.control_edge(false)).corner_radius(look.radius_menu).inner_margin(Margin::same(8));
            frame
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(gap::S, 0.0);
                        // The box is as wide as this row, which goes from the left in every language; from the right its words come last.
                        let say = |ui: &mut Ui| _ = ui.label(egui::RichText::new(&why).font(font(size::TEXT)).color(look.text));
                        let turns = kit::way::from_right();
                        if !turns {
                            say(ui);
                        }
                        let pressed = kit::button(ui, words.move_freely.as_str(), false, true).clicked();
                        if turns {
                            say(ui);
                        }
                        pressed
                    })
                    .inner
                })
                .inner
        });
        let on_it = ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| shown.response.rect.contains(p));
        if shown.inner {
            self.stays = None;
            let steps = freeing(cx, &stays);
            cx.edit(CommandRef::with_params("command.batch", json!({ "label": DrawWords::english().move_freely.as_str(), "steps": steps })));
        } else if !on_it && ui.input(|i| i.pointer.any_pressed()) {
            self.stays = None;
        }
        on_it
    }
}

/// The steps that take the part out of automatic placing: in every weight from the drawing of one, else in its drawing.
fn freeing(cx: &PlaceCx<'_>, stays: &Stays) -> Vec<Value> {
    let font = &cx.view.doc.font;
    let Some(glyph) = font.glyph(&stays.letter) else { return Vec::new() };
    let Some(here) = glyph.layers.iter().find(|l| l.id == stays.layer) else { return Vec::new() };
    let base = |layer: &Layer| if let Some(Shape::Component(part)) = layer.shapes.get(stays.shape) { Some(part.glyph.clone()) } else { None };
    let name = base(here);
    let every = here.is_master_layer();
    let layers = glyph.layers.iter().filter(|l| l.id == here.id || (every && l.is_master_layer() && base(l) == name));
    let step = |layer: &Layer| {
        let params = json!({ "glyph": glyph.name, "layer": layer.id, "components": [stays.shape] });
        json!({ "command": "component.disableAutomaticAlignment", "params": params })
    };
    layers.map(step).collect()
}
