//! 20.1.9 Transform: change the selection by exact numbers. With nothing selected the whole letter is changed, in the
//! Glyphs view every selected glyph. Each press of a button is one step of Undo.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use egui::{Align, Layout, Rect, ScrollArea, Sense, Stroke, StrokeKind, vec2};
use glyphcraft_kit::controls::{check, fresh, icon_button, icon_toggle};
use glyphcraft_kit::engine::cmd::transform::MetricPoint;
use glyphcraft_kit::engine::model::{Anchor, Shape};
use glyphcraft_kit::engine::view_state::TransformSettings;
use glyphcraft_kit::menu::{menu_line, menu_valued, menu_words};
use glyphcraft_kit::{Cx, Front, Look, Part, Tool, Ui, Value, gap, json, size};

use glyphcraft_widgets::fields::{Num, above_zero, trimmed};

use crate::target::{Target, with};

/// How far the direction buttons move in a new window, and how far they slant up or down, in degrees.
const STEP: f64 = 10.0;
/// The square around the nine points and the side of what they lie in; a point and the chosen one.
const NINE: f32 = 58.0;
const APART: f32 = 22.0;
const POINT: f32 = 3.6;
const CHOSEN: f32 = 5.5;
/// The room at both sides, between the two columns, and the narrowest field.
const EDGE: f32 = 12.0;
const BETWEEN: f32 = 10.0;
const FIELD: f32 = 36.0;
/// The widest field of one column, and the width of the lock between the two scales.
const WIDEST: f32 = 96.0;
const LOCK: f32 = 18.0;
/// The narrowest menu of centers that still has the button for another click beside it.
const MENU: f32 = 140.0;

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

/// The heights of the font that can stay in place, from the top.
const HEIGHTS: [(MetricPoint, &str); 7] = [
    (MetricPoint::Ascender, "Ascender"),
    (MetricPoint::CapHeight, "Cap Height"),
    (MetricPoint::XHeight, "x-Height"),
    (MetricPoint::HalfCapHeight, "Half Cap Height"),
    (MetricPoint::HalfXHeight, "Half x-Height"),
    (MetricPoint::Baseline, "Baseline"),
    (MetricPoint::Descender, "Descender"),
];
const SELECTION: &str = "Selection";
const CLICKED_NAME: &str = "Clicked Point";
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

/// What a row of the menu of centers stands for.
#[derive(Clone, Copy)]
enum Center {
    Selection,
    Clicked,
    Height(MetricPoint),
}

pub struct Transform {
    /// How far the direction buttons move, right and up.
    step: [f64; 2],
    /// The angle of the buttons that slant up and down.
    rise: f64,
    /// Whether a change is made in all masters.
    all: bool,
    /// Whether the center was chosen here; until then the Glyphs view goes about the baseline.
    chosen: bool,
    /// Whether a scale in the Glyphs view changes the advance widths as well.
    wider: bool,
    /// The session's values for this panel, as they were after the last frame.
    settings: Rc<RefCell<TransformSettings>>,
    placing: Option<Placing>,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { step: [STEP, STEP], rise: STEP, all: false, chosen: false, wider: false, settings: Rc::default(), placing: None }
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
        // Letters seen side by side stand on the baseline, and stay there.
        let origin = match target {
            Some(Target::Glyphs { .. }) if !self.chosen => json!({"mode": "metrics", "metric": "baseline"}),
            _ => settings.origin_param(),
        };
        self.placed(cx, settings.point);
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(1.0, gap::S);
            let wide = (ui.available_width() - 2.0 * EDGE).max(0.0);
            ui.add_space(EDGE - gap::S);
            line(ui, NINE, |ui| {
                self.nine_points(ui, cx, &origin);
                ui.add_space(EDGE);
                ui.vertical(|ui| {
                    ui.set_width((wide - NINE - EDGE).max(FIELD));
                    self.above(ui, cx, &origin, settings.point, on);
                });
            });
            line(ui, 1.0 + gap::S, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(wide, 1.0), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, Look::of(ui).edge);
            });
            self.rows(ui, cx, &settings, &origin, target.as_ref(), wide);
            ui.add_space(EDGE);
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
    /// Whether what is pressed now changes all masters: the button, or ⌥.
    fn every(&self, ui: &Ui) -> bool {
        self.all || ui.input(|input| input.modifiers.alt)
    }

    /// Runs a command of the engine on the target, about the chosen center.
    fn turn(&self, ui: &Ui, cx: &Cx<'_>, target: Option<&Target<'_>>, origin: &Value, command: &'static str, more: Value) {
        let Some(target) = target else { return };
        let more = if self.every(ui) { with(more, json!({"matchLayers": true})) } else { more };
        // An aligned component stays on its anchor.
        let more = with(more, json!({"origin": origin, "keepAlignment": only_components(cx, target)}));
        cx.run(command, with(target.params(cx), more));
    }

    /// Right of the nine points: the menu of what stays in place, the two flips and the button for all masters.
    fn above(&mut self, ui: &mut Ui, cx: &Cx<'_>, origin: &Value, point: Option<[f64; 2]>, on: bool) {
        ui.spacing_mut().item_spacing = vec2(gap::XS, gap::XS);
        let clickable = cx.tab().is_some_and(|tab| tab.open_letter().is_some());
        let again = clickable && (self.placing.is_some() || origin["mode"] == CLICKED);
        let beside = ui.available_width() >= MENU + size::CONTROL;
        ui.horizontal(|ui| {
            self.center_menu(ui, cx, origin, point, again && beside);
            if again && beside {
                self.again(ui, cx, point);
            }
        });
        ui.horizontal(|ui| {
            let target = Target::of(cx);
            if icon_button(ui, "flip-horizontal", "Flip Horizontally", on) {
                self.turn(ui, cx, target.as_ref(), origin, "transform.mirrorHorizontal", json!({}));
            }
            if icon_button(ui, "flip-vertical", "Flip Vertically", on) {
                self.turn(ui, cx, target.as_ref(), origin, "transform.mirrorVertical", json!({}));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_toggle(ui, "weights", "All Masters", self.all) {
                    self.all = !self.all;
                }
                if again && !beside {
                    self.again(ui, cx, point);
                }
            });
        });
    }

    /// Move, slant, rotate and scale: each number between its two direction buttons.
    fn rows(&mut self, ui: &mut Ui, cx: &Cx<'_>, settings: &TransformSettings, origin: &Value, target: Option<&Target<'_>>, wide: f32) {
        let on = target.is_some();
        let buttons = 2.0 * (size::CONTROL + 1.0);
        // Two columns where both have room for a number, else one below the other.
        let two = wide >= 2.0 * (buttons + FIELD) + BETWEEN;
        let column = if two { (wide - BETWEEN) / 2.0 } else { wide };
        let field = (column - buttons).clamp(FIELD, WIDEST);
        let high = size::CONTROL;
        let pair = |ui: &mut Ui, one: &mut dyn FnMut(&mut Ui), other: &mut dyn FnMut(&mut Ui)| {
            let side = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
                ui.allocate_ui_with_layout(vec2(column, high), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(column);
                    add(ui);
                });
            };
            if two {
                line(ui, high, |ui| {
                    side(ui, one);
                    ui.add_space(BETWEEN - 1.0);
                    side(ui, other);
                });
            } else {
                line(ui, high, |ui| side(ui, one));
                line(ui, high, |ui| side(ui, other));
            }
        };

        let [mut right, mut up] = self.step;
        let every = self.every(ui);
        pair(
            ui,
            &mut |ui| {
                if icon_button(ui, "move-left", "Move Left", on) {
                    move_by(cx, target, every, -right, 0.0);
                }
                right = Num::new("Move Right", right)
                    .sign("X")
                    .tip("Distance to the side")
                    .centred()
                    .rest(2)
                    .enabled(on)
                    .show(ui, field)
                    .unwrap_or(right);
                if icon_button(ui, "move-right", "Move Right", on) {
                    move_by(cx, target, every, right, 0.0);
                }
            },
            &mut |ui| {
                if icon_button(ui, "move-down", "Move Down", on) {
                    move_by(cx, target, every, 0.0, -up);
                }
                up = Num::new("Move Up", up).sign("Y").tip("Distance up or down").centred().rest(2).enabled(on).show(ui, field).unwrap_or(up);
                if icon_button(ui, "move-up", "Move Up", on) {
                    move_by(cx, target, every, 0.0, up);
                }
            },
        );
        self.step = [right, up];

        let mut slant = settings.slant_angle;
        let mut rise = self.rise;
        pair(
            ui,
            &mut |ui| {
                if icon_button(ui, "slant-left", "Slant Left", on) {
                    self.turn(ui, cx, target, origin, "transform.slantLeft", json!({"angle": slant}));
                }
                if let Some(value) = Num::new("Slant Angle", slant).centred().unit("°").by_unit().enabled(on).show(ui, field) {
                    slant = value;
                    cx.run("transform.setSettings", json!({"slant": value}));
                }
                if icon_button(ui, "slant-right", "Slant Right", on) {
                    self.turn(ui, cx, target, origin, "transform.slantRight", json!({"angle": slant}));
                }
            },
            &mut |ui| {
                if icon_button(ui, "slant-down", "Slant Down", on) {
                    self.turn(ui, cx, target, origin, "transform.slantDown", json!({"angle": rise}));
                }
                rise = Num::new("Slant Up Angle", rise).centred().unit("°").by_unit().enabled(on).show(ui, field).unwrap_or(rise);
                if icon_button(ui, "slant-up", "Slant Up", on) {
                    self.turn(ui, cx, target, origin, "transform.slantUp", json!({"angle": rise}));
                }
            },
        );
        self.rise = rise;

        line(ui, high, |ui| {
            let mut angle = settings.rotate_angle;
            if icon_button(ui, "rotate-ccw", "Rotate Left", on) {
                self.turn(ui, cx, target, origin, "transform.rotateCounterclockwise", json!({"angle": angle}));
            }
            if let Some(value) = Num::new("Rotate Angle", angle).centred().unit("°").by_unit().enabled(on).show(ui, field) {
                angle = value;
                cx.run("transform.setSettings", json!({"rotate": value}));
            }
            if icon_button(ui, "rotate-cw", "Rotate Right", on) {
                self.turn(ui, cx, target, origin, "transform.rotateClockwise", json!({"angle": angle}));
            }
        });

        let [mut x, mut y] = settings.scale;
        let locked = settings.scale_locked;
        let field = ((wide - buttons - LOCK - 3.0) / 2.0).max(FIELD);
        line(ui, high, |ui| {
            let smaller = icon_button(ui, "scale-down", "Smaller", on);
            let entered = Num::new("Scale Width", x).centred().unit("\u{2009}%").by_unit().between(1.0, f64::MAX).enabled(on).show(ui, field);
            if let Some(value) = above_zero(cx, "Scale Width", entered) {
                x = value;
                cx.run("transform.setSettings", json!({"scaleX": value}));
            }
            self.lock(ui, cx, locked, on);
            let entered = Num::new("Scale Height", if locked { x } else { y })
                .centred()
                .unit("\u{2009}%")
                .by_unit()
                .between(1.0, f64::MAX)
                .enabled(on && !locked)
                .show(ui, field);
            if let Some(value) = above_zero(cx, "Scale Height", entered) {
                y = value;
                cx.run("transform.setSettings", json!({"scaleY": value}));
            }
            let larger = icon_button(ui, "scale-up", "Larger", on);
            // The button says which way it goes: 90 % and 110 % are both a size for either of them.
            let larger_by = |percent: f64| if percent > 0.0 && percent < 100.0 { 10_000.0 / percent } else { percent };
            let whole = matches!(target, Some(Target::Glyphs { .. }));
            let asked = json!({"x": larger_by(x), "y": larger_by(if locked { x } else { y }), "width": whole && self.wider});
            if smaller {
                self.turn(ui, cx, target, origin, "transform.reverseScale", asked.clone());
            }
            if larger {
                self.turn(ui, cx, target, origin, "transform.scale", asked);
            }
        });
        if matches!(target, Some(Target::Glyphs { .. })) {
            line(ui, high, |ui| {
                if let Some(wider) = check(ui, "Width too", self.wider) {
                    self.wider = wider;
                }
            });
        }
    }

    /// The narrow button between the two scales.
    fn lock(&self, ui: &mut Ui, cx: &Cx<'_>, locked: bool, on: bool) {
        let (icon, tip) = if locked { ("lock", "Unlock Height") } else { ("lock-open", "Lock Height to Width") };
        let (rect, response) = ui.allocate_exact_size(vec2(LOCK, size::CONTROL), if on { Sense::click() } else { Sense::hover() });
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, tip));
        let look = Look::of(ui);
        if on && response.hovered() {
            ui.painter().rect_filled(rect, size::RADIUS, look.hover);
        }
        glyphcraft_kit::icons::paint(ui.painter(), rect.center(), icon, size::ICON, if on { look.icon } else { look.edge });
        if on && response.clicked() && fresh(ui) {
            cx.run("transform.setScaleLock", json!({"locked": !locked}));
        }
        response.on_hover_text(tip);
    }

    /// The nine points of the selection's box. The one that stays in place is filled; all are pale while something else
    /// does.
    fn nine_points(&mut self, ui: &mut Ui, cx: &Cx<'_>, origin: &Value) {
        let (square, _) = ui.allocate_exact_size(vec2(NINE, NINE), Sense::hover());
        let look = Look::of(ui);
        let used = origin["mode"] == "box" && self.placing.is_none();
        let pale = |colour: egui::Color32| if used { colour } else { colour.gamma_multiply(0.35) };
        let frame = Rect::from_center_size(square.center(), vec2(2.0 * APART, 2.0 * APART));
        ui.painter().rect_stroke(frame, 0.0, Stroke::new(1.0, pale(look.quiet)), StrokeKind::Middle);
        let chosen = origin["boxPoint"].as_str().filter(|_| used);
        for (at, (point, name)) in POINTS.iter().enumerate() {
            let middle = square.center() + vec2((at % 3) as f32 - 1.0, (at / 3) as f32 - 1.0) * APART;
            let response = ui.interact(Rect::from_center_size(middle, vec2(APART, APART)), ui.scope_id().with(point), Sense::click());
            let on = chosen == Some(*point);
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *name));
            let colour = if on || response.hovered() { look.text } else { pale(look.quiet) };
            ui.painter().circle_filled(middle, if on { CHOSEN } else { POINT }, colour);
            if response.clicked() && fresh(ui) {
                self.placing = None;
                self.chosen = true;
                cx.run("transform.setOrigin", json!({"mode": "box", "boxPoint": point}));
            }
            response.on_hover_text(*name);
        }
    }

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

    /// The button that lets one click another point.
    fn again(&mut self, ui: &mut Ui, cx: &Cx<'_>, point: Option<[f64; 2]>) {
        if icon_toggle(ui, "origin-point", "Click Another Point", self.placing.is_some()) {
            self.place(cx, point);
        }
    }

    /// The menu of what stays in place, with the heights of the master and their values; `room` leaves room for a button
    /// beside it.
    fn center_menu(&mut self, ui: &mut Ui, cx: &Cx<'_>, origin: &Value, point: Option<[f64; 2]>, room: bool) {
        let clickable = cx.tab().is_some_and(|tab| tab.open_letter().is_some());
        let mode = if self.placing.is_some() { CLICKED } else { origin["mode"].as_str().unwrap_or("box") };
        let height = MetricPoint::parse(origin["metric"].as_str().unwrap_or("")).filter(|_| mode == "metrics");
        let shown = match height {
            Some(height) => HEIGHTS.iter().find(|(h, _)| *h == height).map_or(SELECTION, |(_, name)| *name),
            None if mode == CLICKED => CLICKED_NAME,
            None => SELECTION,
        };
        let width = ui.available_width() - if room { size::CONTROL + gap::XS } else { 0.0 };
        let master = cx.font().zip(cx.master()).and_then(|(font, id)| Some((font, font.masters.iter().find(|m| m.id == id)?)));
        let picked = Cell::new(None);
        menu_words(ui, "Center", shown, width.max(FIELD), |ui| {
            let selection = mode != CLICKED && height.is_none();
            if menu_valued(ui, SELECTION, selection, "") {
                picked.set(Some(Center::Selection));
            }
            // Without a letter to click in, only a point clicked before can be the center.
            if (point.is_some() || clickable) && menu_valued(ui, CLICKED_NAME, mode == CLICKED, "") {
                picked.set(Some(Center::Clicked));
            }
            menu_line(ui);
            for (metric, name) in HEIGHTS {
                let value = master.map(|(font, master)| trimmed(metric.height(font, master), 1).replace('-', "−")).unwrap_or_default();
                if menu_valued(ui, name, height == Some(metric), &value) {
                    picked.set(Some(Center::Height(metric)));
                }
            }
        });
        self.chosen |= picked.get().is_some();
        match picked.get() {
            Some(Center::Selection) => {
                self.placing = None;
                cx.run("transform.setOrigin", json!({"mode": "box"}));
            }
            Some(Center::Height(metric)) => {
                self.placing = None;
                cx.run("transform.setOrigin", json!({"mode": "metrics", "metric": metric.name()}));
            }
            Some(Center::Clicked) if point.is_some() => cx.run("transform.setOrigin", json!({"mode": CLICKED})),
            Some(Center::Clicked) => self.place(cx, point),
            None => {}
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

/// A row `height` high, in from the left edge.
fn line(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(height);
        ui.add_space(EDGE);
        add(ui);
    });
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
