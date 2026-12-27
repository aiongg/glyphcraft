//! 20.1.9 Transform: change the selection by exact numbers. With nothing selected the whole letter is changed, in the
//! Glyphs view every selected glyph. Each press of a button is one step of Undo.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Align, Layout, ScrollArea, Sense, vec2};
use glyphcraft_kit::controls::{fresh, icon_button, pick, words};
use glyphcraft_kit::engine::model::{Anchor, Shape};
use glyphcraft_kit::engine::view_state::TransformSettings;
use glyphcraft_kit::{Cx, Front, Look, Part, Tool, Ui, Value, gap, json, size};

use glyphcraft_widgets::fields::Num;

use crate::target::{Target, with};

/// The column of the names, and a field for a number.
const NAMES: f32 = 48.0;
const FIELD: f32 = 64.0;
/// The square of the nine points, and how far the direction buttons move in a new window.
const NINE: f32 = 36.0;
const STEP: f64 = 10.0;

const POINTS: [(&str, &str); 9] = [
    ("topLeft", "Top Left"),
    ("top", "Top"),
    ("topRight", "Top Right"),
    ("left", "Left"),
    ("center", "Center"),
    ("right", "Right"),
    ("bottomLeft", "Bottom Left"),
    ("bottom", "Bottom"),
    ("bottomRight", "Bottom Right"),
];

/// The other centers: the mode, the height for the mode `metrics`, and the name.
const CENTERS: [(&str, &str, &str); 7] = [
    ("box", "", "Selection"),
    ("metrics", "baseline", "Baseline"),
    ("metrics", "halfXHeight", "Half x-Height"),
    ("metrics", "xHeight", "x-Height"),
    ("metrics", "halfCapHeight", "Half Cap Height"),
    ("metrics", "capHeight", "Cap Height"),
    (CLICKED, "", "Clicked Point"),
];
const CLICKED: &str = "reference";
/// The tool whose click in the letter sets the center.
const PLACES: Tool = Tool::Rotate;

/// While the center is to be clicked in the letter.
struct Placing {
    /// The tool that comes back then.
    before: Tool,
    /// The point there was.
    old: Option<[f64; 2]>,
    /// The tool that places it is in hand.
    held: bool,
}

pub struct Transform {
    /// How far the direction buttons move, right and up.
    step: [f64; 2],
    /// The session's values for this panel, as they were after the last frame.
    settings: Rc<RefCell<TransformSettings>>,
    placing: Option<Placing>,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { step: [STEP, STEP], settings: Rc::default(), placing: None }
    }
}

/// Whether nothing but components is selected in the open letter.
fn only_components(cx: &Cx<'_>, target: &Target<'_>) -> bool {
    let (Target::Letter { layer, chosen: true, .. }, Some(tab)) = (target, cx.tab()) else { return false };
    let shapes = &tab.selection.shapes;
    !shapes.is_empty()
        && tab.selection.len() == shapes.len()
        && shapes.iter().all(|shape| matches!(layer.shapes.get(*shape), Some(Shape::Component(_))))
}

impl Part for Transform {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let target = Target::of(cx);
        let on = target.is_some();
        let settings = self.settings.borrow().clone();
        let origin = settings.origin_param();
        self.placed(cx, settings.point);
        // Runs a command of the engine on the target, about the chosen center; with ⌥ in every master.
        let every = ui.input(|input| input.modifiers.alt);
        let turn = |command: &'static str, more: Value| {
            if let Some(target) = &target {
                let more = if every { with(more, json!({"matchLayers": true})) } else { more };
                // An aligned component stays on its anchor.
                let more = with(more, json!({"origin": origin, "keepAlignment": only_components(cx, target)}));
                cx.run(command, with(target.params(cx), more));
            }
        };
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.add_space(gap::S);
            ui.spacing_mut().item_spacing = vec2(gap::XS, gap::S);
            row(ui, "Center", NINE, |ui| {
                nine_points(ui, cx, &origin);
                ui.add_space(gap::XS);
                self.center_menu(ui, cx, &origin, settings.point);
            });

            row(ui, "Right", size::CONTROL, |ui| {
                self.step[0] = Num::new("Move Right", self.step[0]).enabled(on).show(ui, FIELD).unwrap_or(self.step[0]);
                if icon_button(ui, "move-left", "Move Left", on) {
                    move_by(cx, target.as_ref(), every, -self.step[0], 0.0);
                }
                if icon_button(ui, "move-right", "Move Right", on) {
                    move_by(cx, target.as_ref(), every, self.step[0], 0.0);
                }
            });
            row(ui, "Up", size::CONTROL, |ui| {
                self.step[1] = Num::new("Move Up", self.step[1]).enabled(on).show(ui, FIELD).unwrap_or(self.step[1]);
                if icon_button(ui, "move-down", "Move Down", on) {
                    move_by(cx, target.as_ref(), every, 0.0, -self.step[1]);
                }
                if icon_button(ui, "move-up", "Move Up", on) {
                    move_by(cx, target.as_ref(), every, 0.0, self.step[1]);
                }
            });

            let [mut x, mut y] = settings.scale;
            let locked = settings.scale_locked;
            row(ui, "Scale", size::CONTROL, |ui| {
                if let Some(value) = Num::new("Scale Width", x).unit("%").enabled(on).show(ui, FIELD).filter(|value| *value != 0.0) {
                    x = value;
                    cx.run("transform.setSettings", json!({"scaleX": value}));
                }
                let (icon, tip) = if locked { ("lock", "Unlock Height") } else { ("lock-open", "Lock Height to Width") };
                if icon_button(ui, icon, tip, on) {
                    cx.run("transform.setScaleLock", json!({"locked": !locked}));
                }
                if let Some(value) = Num::new("Scale Height", if locked { x } else { y })
                    .unit("%")
                    .enabled(on && !locked)
                    .show(ui, FIELD)
                    .filter(|value| *value != 0.0)
                {
                    y = value;
                    cx.run("transform.setSettings", json!({"scaleY": value}));
                }
            });
            row(ui, "", size::CONTROL, |ui| {
                let y = if locked { x } else { y };
                if icon_button(ui, "scale-down", "Smaller", on) {
                    turn("transform.reverseScale", json!({"x": x, "y": y}));
                }
                if icon_button(ui, "scale-up", "Larger", on) {
                    turn("transform.scale", json!({"x": x, "y": y}));
                }
            });

            row(ui, "Rotate", size::CONTROL, |ui| {
                let mut angle = settings.rotate_angle;
                if let Some(value) = Num::new("Rotate Angle", angle).unit("°").enabled(on).show(ui, FIELD) {
                    angle = value;
                    cx.run("transform.setSettings", json!({"rotate": value}));
                }
                if icon_button(ui, "rotate-ccw", "Rotate Left", on) {
                    turn("transform.rotateCounterclockwise", json!({"angle": angle}));
                }
                if icon_button(ui, "rotate-cw", "Rotate Right", on) {
                    turn("transform.rotateClockwise", json!({"angle": angle}));
                }
            });
            row(ui, "Slant", size::CONTROL, |ui| {
                let mut angle = settings.slant_angle;
                if let Some(value) = Num::new("Slant Angle", angle).unit("°").enabled(on).show(ui, FIELD) {
                    angle = value;
                    cx.run("transform.setSettings", json!({"slant": value}));
                }
                if icon_button(ui, "slant-left", "Slant Left", on) {
                    turn("transform.slantLeft", json!({"angle": angle}));
                }
                if icon_button(ui, "slant-right", "Slant Right", on) {
                    turn("transform.slantRight", json!({"angle": angle}));
                }
            });
            row(ui, "Flip", size::CONTROL, |ui| {
                if icon_button(ui, "flip-horizontal", "Flip Horizontally", on) {
                    turn("transform.mirrorHorizontal", json!({}));
                }
                if icon_button(ui, "flip-vertical", "Flip Vertically", on) {
                    turn("transform.mirrorVertical", json!({}));
                }
            });
        });
        // Read after what was asked above, so a value entered now is seen in the next frame.
        let (seen, ctx) = (Rc::clone(&self.settings), ui.ctx().clone());
        cx.work(move |session, _, _| {
            let now = &session.tool_state().palette.transform;
            if *seen.borrow() != *now {
                seen.borrow_mut().clone_from(now);
                ctx.request_repaint();
            }
            None
        });
    }
}

impl Transform {
    /// Once the center is clicked, the tool one had before comes back; picking another tool gives the click up.
    fn placed(&mut self, cx: &Cx<'_>, point: Option<[f64; 2]>) {
        let Some(placing) = &mut self.placing else { return };
        if cx.tool() == PLACES {
            placing.held = true;
            if point != placing.old {
                let before = placing.before;
                self.placing = None;
                cx.desk(move |_, stand| stand.tool = before);
            }
        } else if placing.held {
            self.placing = None;
        }
    }

    fn center_menu(&mut self, ui: &mut Ui, cx: &Cx<'_>, origin: &Value, point: Option<[f64; 2]>) {
        let clickable = cx.tab().is_some_and(|tab| tab.open_letter().is_some());
        // Without a letter to click in, only a point clicked before can be the center.
        let centers = if point.is_some() || clickable { &CENTERS[..] } else { CENTERS.split_last().map_or(&CENTERS[..], |(_, rest)| rest) };
        let mode = origin["mode"].as_str().unwrap_or("box");
        let metric = origin["metric"].as_str().unwrap_or("");
        let now = centers.iter().position(|(m, h, _)| *m == mode && (mode != "metrics" || *h == metric)).unwrap_or(0);
        let mut names: Vec<String> = centers.iter().map(|(_, _, name)| (*name).to_owned()).collect();
        if clickable && mode == CLICKED {
            names.push("Click Another Point".to_owned());
        }
        let width = (ui.available_width() - gap::S).clamp(FIELD, 140.0);
        let Some(picked) = pick(ui, "Center", now, &names, width) else { return };
        match centers.get(picked) {
            Some((mode, metric, _)) if *mode != CLICKED || point.is_some() => {
                let mut params = json!({"mode": mode});
                if *mode == "metrics" {
                    params = with(params, json!({"metric": metric}));
                }
                cx.run("transform.setOrigin", params);
            }
            _ => self.place(cx, point),
        }
    }

    /// The next click in the letter is the center: a click with the Rotate tool, which is in hand until then.
    fn place(&mut self, cx: &Cx<'_>, old: Option<[f64; 2]>) {
        cx.say("Click the center in the letter");
        let now = cx.tool();
        // These two set the center with a click already.
        if matches!(now, Tool::Rotate | Tool::Scale) {
            return;
        }
        let before = if now == Tool::Text { Tool::Select } else { now };
        self.placing = Some(Placing { before, old, held: false });
        cx.desk(move |desk, stand| {
            stand.tool = PLACES;
            if now == Tool::Text
                && let Front::Tab(id) = stand.front
                && let Some(tab) = desk.tab_mut(id)
            {
                tab.leave_text();
            }
        });
    }
}

/// A row `height` high with its name at the left.
fn row(ui: &mut Ui, name: &str, height: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(height);
        ui.add_space(gap::S);
        let (rect, _) = ui.allocate_exact_size(vec2(NAMES, size::CONTROL), Sense::hover());
        words(ui, rect, name, Look::of(ui).quiet);
        add(ui);
    });
}

/// The nine points of the selection's box; the one that is the center is filled.
fn nine_points(ui: &mut Ui, cx: &Cx<'_>, origin: &Value) {
    let (square, _) = ui.allocate_exact_size(vec2(NINE, NINE), Sense::hover());
    let look = Look::of(ui);
    let cell = square.width() / 3.0;
    ui.painter().rect_stroke(square.shrink(cell / 2.0), 0.0, egui::Stroke::new(1.0, look.edge), egui::StrokeKind::Middle);
    let chosen = if origin["mode"] == "box" { origin["boxPoint"].as_str() } else { None };
    for (at, (point, name)) in POINTS.iter().enumerate() {
        let corner = square.min + vec2((at % 3) as f32, (at / 3) as f32) * cell;
        let rect = egui::Rect::from_min_size(corner, vec2(cell, cell));
        let response = ui.interact(rect, ui.scope_id().with(point), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *name));
        let on = chosen == Some(*point);
        let colour = if on {
            look.hold
        } else if response.hovered() {
            look.text
        } else {
            look.quiet
        };
        ui.painter().circle_filled(rect.center(), if on { 4.0 } else { 2.5 }, colour);
        if response.clicked() && fresh(ui) {
            cx.run("transform.setOrigin", json!({"mode": "box", "boxPoint": point}));
        }
        response.on_hover_text(*name);
    }
}

/// Moves the selection, the whole letter or every selected glyph; with `every` in all masters that match.
fn move_by(cx: &Cx<'_>, target: Option<&Target<'_>>, every: bool, dx: f64, dy: f64) {
    match target {
        Some(Target::Letter { layer, chosen, .. }) => {
            let Some(target) = target else { return };
            let mut params = with(target.params(cx), json!({"dx": dx, "dy": dy, "matchLayers": every}));
            if !chosen {
                let all = match &layer.info.background {
                    Some(back) if cx.in_background() => everything(&back.shapes, &back.anchors),
                    None if cx.in_background() => return,
                    _ => everything(&layer.shapes, &layer.anchors),
                };
                params = with(params, all);
            }
            cx.run("selection.move", params);
        }
        Some(Target::Glyphs { glyphs, master }) => {
            let (glyphs, master) = (glyphs.iter().cloned().collect::<Vec<_>>(), (*master).to_owned());
            cx.work(move |session, _, _| {
                let done = session.one_step("Move", |session| {
                    glyphs.iter().try_for_each(|glyph| {
                        let layer = session.font()?.glyph(glyph).and_then(|g| g.layers.iter().find(|l| l.id == master));
                        let Some(all) = layer.map(|layer| everything(&layer.shapes, &layer.anchors)) else { return Ok(()) };
                        if all == json!({"shapes": [], "anchors": []}) {
                            return Ok(());
                        }
                        let params = with(json!({"glyph": glyph, "layer": master, "dx": dx, "dy": dy, "matchLayers": every}), all);
                        session.execute("selection.move", &params).map(|_| ())
                    })
                });
                done.err().map(|error| error.to_string())
            });
        }
        None => {}
    }
}

/// Every shape and anchor of a drawing, as `selection.move` names them.
fn everything(shapes: &[Shape], anchors: &[Anchor]) -> Value {
    let shapes: Vec<usize> = (0..shapes.len()).collect();
    let anchors: Vec<&str> = anchors.iter().map(|anchor| anchor.name.as_str()).collect();
    json!({"shapes": shapes, "anchors": anchors})
}
