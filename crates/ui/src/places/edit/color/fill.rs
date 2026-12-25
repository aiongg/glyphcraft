//! Fill and stroke of the shapes that are selected on a full-color layer. The handles of a gradient stand on the canvas
//! (`canvas::color::knobs`).
//!
//! A change goes to the same shapes of the layer in every weight. The first shape says what the controls show.

use craft::color_ui::ui::gradient::{GradientEditor, GradientStops, StopRef, StopRows, StopRules};
use craft::ui::contract::{Bind, Entry};
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, WordSet as _};
use egui::{Ui, vec2};
use glyphcraft_engine::color::Rgba;
use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind};
use glyphcraft_engine::color::palette::FOREGROUND_INDEX;
use glyphcraft_model::{Color, ColorStop, Dimension, GradientKind, Layer, Shape, ShapeAttrs};
use serde_json::{Value, json};

use super::popover::turn;
use super::{ColorWords, Colors, Here, Paint, Scheme, popover};
use crate::canvas::color::knobs::selected_paths;
use crate::canvas::color::swatch;
use crate::panels::attributes::{gradient_stops, rgba8};
use crate::places::PlaceCx;
use crate::places::edit::layers::{batch, step};
use crate::places::kit;
use crate::places::kit::panel::{Turn, follow};
use crate::places::tokens::{Look, gap, size};

/// Most stops of a gradient (the limit of the commands).
const STOPS: usize = 256;
/// The widest stroke a command takes.
const WIDEST: f64 = 10_000.0;
/// The widths of the choices and of the field.
const CHOICE: f32 = 110.0;
const FIELD: f32 = 56.0;

/// How a shape is filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    None,
    Solid,
    Linear,
    Round,
    Conic,
}

const FILLS: [Fill; 5] = [Fill::None, Fill::Solid, Fill::Linear, Fill::Round, Fill::Conic];

impl Fill {
    fn of(attrs: &ShapeAttrs) -> Fill {
        match (&attrs.gradient, &attrs.fill_color) {
            (Some(gradient), _) => match gradient.kind {
                GradientKind::Linear { .. } => Fill::Linear,
                GradientKind::Radial { .. } => Fill::Round,
                GradientKind::Conic { .. } => Fill::Conic,
            },
            (None, Some(color)) => {
                if clear(color) {
                    Fill::None
                } else {
                    Fill::Solid
                }
            }
            // A stroke fills only when it says so.
            (None, None) => {
                if width_of(attrs) > 0.0 && !attrs.fill {
                    Fill::None
                } else {
                    Fill::Solid
                }
            }
        }
    }

    /// The type of its gradient.
    fn gradient(self) -> Option<&'static str> {
        match self {
            Fill::None | Fill::Solid => None,
            Fill::Linear => Some("linear"),
            Fill::Round => Some("radial"),
            Fill::Conic => Some("conic"),
        }
    }

    fn name(self, words: &ColorWords) -> String {
        let name = match self {
            Fill::None => &words.none,
            Fill::Solid => &words.solid,
            Fill::Linear => &words.linear,
            Fill::Round => &words.round,
            Fill::Conic => &words.conic,
        };
        name.as_str().to_string()
    }
}

/// The stops of a gradient, and where and how the bar showed them.
pub struct Stops {
    of: Vec<ColorStop>,
    shown: Vec<(f64, [u8; 4])>,
}

/// Whether a color paints nothing.
fn clear(color: &Color) -> bool {
    match color {
        Color::Rgba([_, _, _, a]) => *a <= 0.0,
        Color::Palette { alpha, .. } => *alpha <= 0.0,
    }
}

/// The number a stroke's size or place is; one worked out from other numbers counts as none here.
fn number(value: &Option<Dimension>) -> f64 {
    match value {
        Some(Dimension::Number(n)) if n.is_finite() => *n,
        _ => 0.0,
    }
}

fn width_of(attrs: &ShapeAttrs) -> f64 {
    number(&attrs.stroke_width).max(0.0)
}

/// Whether `shape` of the layer is a path.
pub(super) fn has_path(layer: &Layer, shape: usize) -> bool {
    attrs_of(layer, shape).is_some()
}

fn attrs_of(layer: &Layer, shape: usize) -> Option<&ShapeAttrs> {
    match layer.shapes.get(shape) {
        Some(Shape::Path(path)) => Some(&path.info.attrs),
        _ => None,
    }
}

/// `color` as the commands take it.
fn written(color: &Color) -> Value {
    match color {
        Color::Rgba(_) => json!(swatch::of_shape(color, |_| None).unwrap_or_default().hex()),
        Color::Palette { index, alpha } => json!({ "palette": index, "alpha": alpha.clamp(0.0, 1.0) }),
    }
}

impl Paint {
    /// What a shape is painted in; `or` where it does not say.
    fn of_color(color: Option<&Color>, or: Rgba) -> Paint {
        match color {
            None => Paint::Own(or),
            Some(Color::Palette { index, .. }) if *index == FOREGROUND_INDEX => Paint::Text,
            Some(Color::Palette { index, .. }) => Paint::Row(*index),
            Some(color) => Paint::Own(swatch::of_shape(color, |_| None).unwrap_or(or)),
        }
    }

    /// As the commands of shapes take it.
    fn color(self) -> Value {
        match self {
            Paint::Text => json!({ "palette": FOREGROUND_INDEX }),
            Paint::Row(row) => json!({ "palette": row }),
            Paint::Own(c) => json!(c.hex()),
        }
    }
}

/// The selected shapes in one weight.
struct Shapes<'a> {
    here: &'a Here,
    layer: &'a Layer,
    shapes: &'a [usize],
}

impl Shapes<'_> {
    fn step(&self, command: &str, shapes: &[usize], extra: Value) -> Value {
        let mut params = json!({ "glyph": &*self.here.name, "layer": self.layer.id, "shapes": shapes });
        if let (Some(params), Value::Object(extra)) = (params.as_object_mut(), extra) {
            params.extend(extra);
        }
        step(command, params)
    }

    /// The shapes with a gradient, and those without one.
    fn parted(&self) -> (Vec<usize>, Vec<usize>) {
        self.shapes.iter().copied().partition(|i| attrs_of(self.layer, *i).is_some_and(|a| a.gradient.is_some()))
    }

    /// `command` for those of the shapes that have a gradient, or for the others.
    fn step_if(&self, gradient: bool, command: &str, extra: Value) -> Option<Value> {
        let (with, without) = self.parted();
        let shapes = if gradient { with } else { without };
        (!shapes.is_empty()).then(|| self.step(command, &shapes, extra))
    }

    /// Fills the shapes as `to` says. A new gradient goes from the color a shape had to one beside it.
    fn turn(&self, to: Fill, look: &Look) -> Vec<Value> {
        let (with, without) = self.parted();
        let mut steps = Vec::new();
        if let Some(kind) = to.gradient() {
            if !with.is_empty() {
                steps.push(self.step("attributes.setGradientType", &with, json!({ "type": kind })));
            }
            for shape in without {
                let had = attrs_of(self.layer, shape).filter(|a| Fill::of(a) == Fill::Solid).and_then(|a| a.fill_color.as_ref());
                let shows = had.map_or(swatch::PLAIN, |color| resolved(&self.here.scheme, look, color));
                let from = had.map_or_else(|| json!(swatch::PLAIN.hex()), written);
                let stops = json!([{ "offset": 0.0, "color": from }, { "offset": 1.0, "color": swatch::beside(shows).hex() }]);
                steps.push(self.step("attributes.addGradient", &[shape], json!({ "type": kind, "stops": stops })));
            }
            return steps;
        }
        if !with.is_empty() {
            steps.push(self.step("attributes.removeGradient", &with, json!({})));
        }
        if to == Fill::None {
            steps.push(self.step("attributes.removeFill", self.shapes, json!({})));
            return steps;
        }
        for shape in self.shapes {
            let Some(attrs) = attrs_of(self.layer, *shape) else { continue };
            let color = match &attrs.gradient {
                // The first color of the gradient that shows.
                Some(gradient) => gradient.stops.iter().find(|s| !clear(&s.color)).map(|s| written(&s.color)),
                None if Fill::of(attrs) == Fill::Solid => continue,
                None => None,
            };
            let color = color.unwrap_or_else(|| json!(swatch::PLAIN.hex()));
            steps.push(self.step("attributes.setFillColor", &[*shape], json!({ "color": color })));
        }
        steps
    }
}

/// The stops as the bar has them, which was given `old`. A stop whose color was not touched keeps its row of the palettes.
fn stops_of(old: &Stops, new: &GradientStops) -> Value {
    let stop = |s: &craft::color_ui::ui::gradient::ColorStop| {
        let before = s.tag.checked_sub(1).and_then(|i| usize::try_from(i).ok());
        let same = before.and_then(|i| old.shown.get(i)).is_some_and(|(_, color)| *color == rgba8(s.color));
        let color = match before.and_then(|i| old.of.get(i)).filter(|_| same) {
            Some(stop) => written(&stop.color),
            None => json!(swatch::of_srgba(s.color).hex()),
        };
        json!({ "offset": f64::from(s.location).clamp(0.0, 1.0), "color": color })
    };
    Value::Array(new.color.iter().take(STOPS).map(stop).collect())
}

/// `color` as it shows, in the text's color or the palette's.
fn resolved(scheme: &Scheme, look: &Look, color: &Color) -> Rgba {
    let text = || {
        let [r, g, b, a] = look.ink.to_srgba_unmultiplied();
        Rgba::new(r, g, b, a)
    };
    swatch::of_shape(color, |row| if row == FOREGROUND_INDEX { Some(text()) } else { scheme.row(row) }).unwrap_or(Rgba::BLACK)
}

impl Colors {
    /// The sections Fill and Stroke, while shapes of a full-color layer are selected.
    pub fn fill(&mut self, ui: &mut Ui, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let Some(here) = self.here(cx, look) else { return };
        if cx.old_window().view.edits_background() {
            return;
        }
        let Some(layer) = here.shown(cx).filter(|l| matches!(kinds::kind(l), Some(ColorLayerKind::FullColor))) else { return };
        let mut selected = selected_paths(&cx.old_window().view.selected().selection);
        selected.retain(|i| attrs_of(layer, *i).is_some());
        let Some(first) = selected.first().and_then(|i| attrs_of(layer, *i)) else { return };
        // The same shapes in the weights that have them.
        let kin: Vec<Shapes<'_>> = here
            .kin(&layer.id)
            .into_iter()
            .filter(|l| selected.iter().all(|i| attrs_of(l, *i).is_some()))
            .map(|layer| Shapes { here: &here, layer, shapes: &selected })
            .collect();
        let every = |command: &str, extra: &Value| -> Vec<Value> { kin.iter().map(|k| k.step(command, k.shapes, extra.clone())).collect() };
        let words = Env::of(ui).words::<ColorWords>();
        // The names of the steps.
        let steps = ColorWords::english();
        cx.section(ui, "edit.fill", words.fill.as_str(), None, false, |ui, cx| {
            let label = steps.fill.as_str();
            let now = Fill::of(first);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap::S, 0.0);
                if now == Fill::Solid {
                    let paint = Paint::of_color(first.fill_color.as_ref(), swatch::PLAIN);
                    let set = |paint: Paint| -> Vec<Value> {
                        let one = |k: &Shapes<'_>| k.step_if(false, "attributes.setFillColor", json!({ "color": paint.color() }));
                        kin.iter().filter_map(one).collect()
                    };
                    self.shape_color(ui, "fill", words.fill_color.as_str(), &here, paint, &set, cx);
                }
                let place = FILLS.iter().position(|f| *f == now).unwrap_or_default();
                let choices: Vec<Entry<usize>> = FILLS.iter().enumerate().map(|(i, f)| Entry::new(i, f.name(&words))).collect();
                if let Some(to) = kit::pick(ui, words.fill_kind.as_str(), &place, &choices, CHOICE).and_then(|to| FILLS.get(to)) {
                    batch(cx, label, kin.iter().flat_map(|k| k.turn(*to, look)).collect());
                }
            });
            if let Some(gradient) = &first.gradient {
                ui.add_space(gap::S);
                let bytes = |c: Rgba| [c.r, c.g, c.b, c.a];
                let shown: Vec<(f64, [u8; 4])> =
                    gradient.stops.iter().take(STOPS).map(|s| (s.offset, bytes(resolved(&here.scheme, look, &s.color)))).collect();
                let bar = GradientEditor::new(words.stops.clone(), Bind::given(gradient_stops(&shown)))
                    .rules(StopRules::new(StopRows::Combined).stops(2, STOPS))
                    .midpoints(false)
                    .fields(false)
                    .show(ui);
                // While a stop is dragged the font has the stops of the last pass, and the bar still counts from those at the
                // press.
                let kept = self.stops.take().filter(|_| cx.changing());
                let mut drags = kept.is_some();
                let old = kept.unwrap_or_else(|| Stops { of: gradient.stops.clone(), shown });
                let set = |stops: Value| {
                    let one = |k: &Shapes<'_>| k.step_if(true, "attributes.setGradientStops", json!({ "stops": stops }));
                    let all: Vec<Value> = kin.iter().filter_map(one).collect();
                    CommandRef::with_params("command.batch", json!({ "label": steps.stops.as_str(), "steps": all }))
                };
                for turn in bar.edit.events.iter().filter_map(|event| turn(event, |new: &GradientStops| stops_of(&old, new))) {
                    drags |= matches!(turn, Turn::Begin);
                    follow(cx, steps.stops.as_str(), turn, set);
                }
                self.stops = (drags && cx.changing()).then_some(old);
                if bar.color_requested.is_some() {
                    self.open = Some(("stop", String::new()));
                }
                if self.is_open("stop", "") {
                    // It goes along when another stop is chosen on the bar.
                    let at = if let Some(StopRef::Color(at)) = bar.selected { at } else { usize::MAX };
                    if let Some(stop) = gradient.stops.get(at) {
                        let paint = Paint::of_color(Some(&stop.color), Rgba::BLACK);
                        let set = |paint: Paint| -> Vec<Value> {
                            let one = |(i, s): (usize, &ColorStop)| {
                                let color = if i == at { paint.color() } else { written(&s.color) };
                                json!({ "offset": s.offset.clamp(0.0, 1.0), "color": color })
                            };
                            let stops: Vec<Value> = gradient.stops.iter().take(STOPS).enumerate().map(one).collect();
                            kin.iter().filter_map(|k| k.step_if(true, "attributes.setGradientStops", json!({ "stops": stops }))).collect()
                        };
                        self.choose(ui, &bar.edit.response, &here, paint, true, &set, cx);
                    } else {
                        self.open = None;
                    }
                }
            }
        });
        cx.section(ui, "edit.stroke", words.stroke.as_str(), None, false, |ui, cx| {
            let label = steps.stroke.as_str();
            let width = width_of(first);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap::S, 0.0);
                let paint = Paint::of_color(first.stroke_color.as_ref(), Rgba::BLACK);
                if width > 0.0 {
                    let set = |paint: Paint| every("attributes.setStrokeColor", &json!({ "color": paint.color() }));
                    self.shape_color(ui, "stroke", words.stroke_color.as_str(), &here, paint, &set, cx);
                }
                let room = ui.allocate_space(vec2(FIELD, size::control())).1;
                let typed = kit::typed_number(ui, room, cx.slot.with("strokeWidth"), words.stroke_width.as_str(), &kit::number(width), "", false);
                if let Some(entered) = typed.entered {
                    match entered.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite()) {
                        Some(v) => batch(cx, label, every("attributes.setStrokeWidth", &json!({ "width": v.clamp(0.0, WIDEST) }))),
                        None => cx.say(words.no_number.as_str()),
                    }
                }
                if width > 0.0 {
                    let places = [("center", &words.center), ("inside", &words.inside), ("outside", &words.outside)];
                    let at = number(&first.stroke_pos);
                    let now = if at < -0.5 { 1 } else { usize::from(at > 0.5) * 2 };
                    let choices: Vec<Entry<usize>> = places.iter().enumerate().map(|(i, (_, w))| Entry::new(i, w.as_str().to_string())).collect();
                    let picked = kit::pick(ui, words.stroke_place.as_str(), &now, &choices, CHOICE);
                    if let Some((place, _)) = picked.and_then(|to| places.get(to)) {
                        batch(cx, label, every("attributes.setStrokeAlignment", &json!({ "alignment": place })));
                    }
                }
            });
        });
    }

    /// The swatch of a shape's color, with its colors to choose from.
    #[allow(clippy::too_many_arguments)]
    fn shape_color(&mut self, ui: &mut Ui, what: &str, name: &str, here: &Here, now: Paint, set: &dyn Fn(Paint) -> Vec<Value>, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let swatch = popover::swatch(ui, name, here.scheme.shade(now, look.ink));
        if swatch.clicked() {
            self.toggle("shape", what);
        }
        if self.is_open("shape", what) {
            self.choose(ui, &swatch, here, now, true, set, cx);
        }
    }
}
