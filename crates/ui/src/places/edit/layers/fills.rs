//! How the paths of a full-color layer are painted, all of them together, for Properties of the layer (card P17). The
//! colors of single paths are in `edit/color`.
//!
//! A change goes to the same layer in every weight. The layer of the held weight says what the controls show.

use craft::behavior::kurbo::Shape as _;
use egui::{Mesh, Rect, Ui, pos2};
use glyphcraft_engine::color::Rgba;
use glyphcraft_engine::color::layers::{ColorLayerKind, kind};
use glyphcraft_engine::color::palette::FOREGROUND_INDEX;
use glyphcraft_model::{Color, ColorStop, Dimension, Glyph, GradientKind, Layer, Path, Shape, ShapeAttrs};
use serde_json::{Value, json};

use super::step;
use crate::canvas::color::swatch;
use crate::places::edit::color::{Here, Scheme};
use crate::places::tokens::Look;

/// The furthest a gradient reaches, in sizes of its path (the limit of the commands).
const FAR: f64 = 1000.0;

/// How far a part of a color can be off for being written in one byte, here and in the most opaque color beside it.
const WRITTEN: f64 = 1.01 / 255.0;

/// How paths are filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Solid,
    Linear,
    Radial,
}

impl Way {
    /// `None` for a gradient the card does not have.
    fn of(attrs: &ShapeAttrs) -> Option<Way> {
        match attrs.gradient.as_ref().map(|g| &g.kind) {
            None => Some(Way::Solid),
            Some(GradientKind::Linear { .. }) => Some(Way::Linear),
            Some(GradientKind::Radial { .. }) => Some(Way::Radial),
            Some(GradientKind::Conic { .. }) => None,
        }
    }

    /// The type of its gradient.
    fn gradient(self) -> Option<&'static str> {
        match self {
            Way::Solid => None,
            Way::Linear => Some("linear"),
            Way::Radial => Some("radial"),
        }
    }
}

/// The value all of `all` have.
fn shared<T: PartialEq>(mut all: impl Iterator<Item = T>) -> Option<T> {
    let first = all.next()?;
    all.all(|one| one == first).then_some(first)
}

fn alpha(color: &Color) -> f64 {
    match color {
        Color::Rgba([_, _, _, a]) => *a,
        Color::Palette { alpha, .. } => *alpha,
    }
}

fn with_alpha(color: Color, alpha: f64) -> Color {
    let alpha = alpha.clamp(0.0, 1.0);
    match color {
        Color::Rgba([r, g, b, _]) => Color::Rgba([r, g, b, alpha]),
        Color::Palette { index, .. } => Color::Palette { index, alpha },
    }
}

/// `color` as the commands take it.
fn written(color: Color) -> Value {
    match color {
        Color::Rgba(_) => json!(swatch::of_shape(&color, |_| None).unwrap_or_default().hex()),
        Color::Palette { index, alpha } => json!({ "palette": index, "alpha": alpha.clamp(0.0, 1.0) }),
    }
}

/// `color` as it shows, in the color of the text or of the palette.
fn seen(scheme: &Scheme, look: &Look, color: Color) -> Rgba {
    let row = |row: u16| {
        if row != FOREGROUND_INDEX {
            return scheme.row(row);
        }
        let [r, g, b, a] = look.ink.to_srgba_unmultiplied();
        Some(Rgba::new(r, g, b, a))
    };
    swatch::of_shape(&color, row).unwrap_or(Rgba::BLACK)
}

fn has_stroke(attrs: &ShapeAttrs) -> bool {
    matches!(attrs.stroke_width, Some(Dimension::Number(width)) if width > 0.0)
}

/// The color a path without a gradient is filled with; `None` for one that has only a stroke.
fn fill(attrs: &ShapeAttrs) -> Option<Color> {
    let plain = || (!has_stroke(attrs) || attrs.fill).then(|| Color::Rgba(swatch::PLAIN.to_f64()));
    attrs.fill_color.or_else(plain)
}

fn stroke(attrs: &ShapeAttrs) -> Option<Color> {
    has_stroke(attrs).then(|| attrs.stroke_color.unwrap_or(Color::Rgba(Rgba::BLACK.to_f64())))
}

/// How opaque the most opaque color of a path is.
fn opacity(attrs: &ShapeAttrs) -> f64 {
    let fills: Vec<Color> = match &attrs.gradient {
        Some(gradient) => gradient.stops.iter().map(|s| s.color).collect(),
        None => fill(attrs).into_iter().collect(),
    };
    fills.iter().chain(&stroke(attrs)).map(alpha).fold(0.0, f64::max)
}

/// A color and where it belongs: the path, what of it (the fill, a stop of its gradient or the stroke) and the place of the
/// stop.
type Part = ((usize, u8, f64), Color);

fn colors(layer: &Layer) -> Vec<Part> {
    let mut all = Vec::new();
    for (i, path) in paths(layer) {
        let attrs = &path.info.attrs;
        match &attrs.gradient {
            Some(gradient) => all.extend(gradient.stops.iter().map(|s| ((i, 1, s.offset.clamp(0.0, 1.0)), s.color))),
            None => all.extend(fill(attrs).map(|color| ((i, 0, 0.0), color))),
        }
        all.extend(stroke(attrs).map(|color| ((i, 2, 0.0), color)));
    }
    all
}

/// The layer of `strong` that `layer` is when it is made paler: the same colors, all less opaque by one factor, as near as
/// they are written.
fn paler<'a>(layer: &Layer, strong: &'a Glyph) -> Option<&'a Layer> {
    let from = strong.layers.iter().find(|l| l.id == layer.id)?;
    let (now, before) = (colors(layer), colors(from));
    let most = |all: &[Part]| all.iter().map(|(_, color)| alpha(color)).fold(0.0, f64::max);
    let (is, was) = (most(&now), most(&before));
    if now.len() != before.len() || was <= 0.0 || is > was + WRITTEN {
        return None;
    }
    let near = |a: f64, b: f64| (a - b).abs() <= WRITTEN;
    let hue = |a: &Color, b: &Color| match (a, b) {
        (Color::Rgba([r, g, b, _]), Color::Rgba([r2, g2, b2, _])) => near(*r, *r2) && near(*g, *g2) && near(*b, *b2),
        (Color::Palette { index: a, .. }, Color::Palette { index: b, .. }) => a == b,
        _ => false,
    };
    let same =
        |((at, a), (old, b)): (&Part, &Part)| (at.0, at.1) == (old.0, old.1) && near(at.2, old.2) && hue(a, b) && near(alpha(a), alpha(b) * is / was);
    now.iter().zip(&before).all(same).then_some(from)
}

/// The paths of `layer`, with their places among its shapes.
fn paths(layer: &Layer) -> impl Iterator<Item = (usize, &Path)> {
    layer.shapes.iter().enumerate().filter_map(|(i, shape)| match shape {
        Shape::Path(path) => Some((i, path)),
        _ => None,
    })
}

/// A linear gradient on its path: its middle and direction in font units, and the size of the path.
struct Line {
    middle: [f64; 2],
    along: [f64; 2],
    size: [f64; 2],
}

impl Line {
    fn of(path: &Path) -> Option<Line> {
        let GradientKind::Linear { start, end } = path.info.attrs.gradient.as_ref()?.kind else { return None };
        let bounds = path.to_bez().ok()?.bounding_box();
        let size = [bounds.width(), bounds.height()];
        if !size.iter().all(|s| s.is_finite() && *s > 0.0) {
            return None;
        }
        let middle = [f64::midpoint(start.x, end.x), f64::midpoint(start.y, end.y)];
        Some(Line { middle, along: [(end.x - start.x) * size[0], (end.y - start.y) * size[1]], size })
    }

    /// Above -180 and up to 180 degrees.
    fn angle(&self) -> f64 {
        let angle = self.along[1].atan2(self.along[0]).to_degrees();
        if angle <= -180.0 { 180.0 } else { angle }
    }

    /// How long a gradient at `angle` is that goes over the whole path.
    fn whole(&self, angle: f64) -> f64 {
        let (sin, cos) = angle.to_radians().sin_cos();
        self.size[0] * cos.abs() + self.size[1] * sin.abs()
    }

    /// Its start and end at `angle`, in sizes of the path. It keeps its middle, and as much of the path as it went over.
    fn turned(&self, angle: f64) -> [[f64; 2]; 2] {
        let long = self.along[0].hypot(self.along[1]);
        let part = if long > 0.0 { long / self.whole(self.angle()) } else { 1.0 };
        let half = self.whole(angle) * part / 2.0;
        let (sin, cos) = angle.to_radians().sin_cos();
        let by = [half * cos / self.size[0], half * sin / self.size[1]];
        let end = |sign: f64| [self.middle[0] + sign * by[0], self.middle[1] + sign * by[1]].map(|v| v.clamp(-FAR, FAR));
        [end(-1.0), end(1.0)]
    }
}

/// The paths of a full-color layer in every weight.
pub struct Fills<'a> {
    here: &'a Here,
    /// The layer of the held weight first.
    layers: Vec<&'a Layer>,
}

impl<'a> Fills<'a> {
    /// `None` for a layer of another kind, or one without paths.
    pub fn of(here: &'a Here, id: &str) -> Option<Fills<'a>> {
        let mut layers = here.kin(id);
        layers.retain(|layer| kind(layer) == Some(ColorLayerKind::FullColor) && paths(layer).next().is_some());
        layers.first().is_some_and(|layer| layer.id == id).then_some(Fills { here, layers })
    }

    /// The attributes of its paths at the held weight.
    fn shown(&self) -> impl Iterator<Item = &'a ShapeAttrs> {
        self.layers.first().copied().into_iter().flat_map(paths).map(|(_, path)| &path.info.attrs)
    }

    fn step(&self, layer: &Layer, shapes: &[usize], command: &str, mut params: Value) -> Value {
        if let Some(params) = params.as_object_mut() {
            params.insert("glyph".into(), json!(&*self.here.name));
            params.insert("layer".into(), json!(layer.id));
            params.insert("shapes".into(), json!(shapes));
        }
        step(command, params)
    }

    /// How its paths are filled; `None` when they differ.
    pub fn way(&self) -> Option<Way> {
        shared(self.shown().map(Way::of)).flatten()
    }

    /// The color of the palettes all its paths are filled with.
    pub fn row(&self) -> Option<u16> {
        let row = |attrs: &ShapeAttrs| match attrs.fill_color {
            Some(Color::Palette { index, .. }) if attrs.gradient.is_none() => Some(index),
            _ => None,
        };
        shared(self.shown().map(row)).flatten()
    }

    /// Fills the paths as `to` says. A new gradient goes from the color a path had to one beside it, and a path whose
    /// gradient goes gets the first of its colors that shows.
    pub fn turn(&self, to: Way, look: &Look) -> Vec<Value> {
        let mut steps = Vec::new();
        for layer in &self.layers {
            let with: Vec<usize> = paths(layer).filter(|(_, p)| p.info.attrs.gradient.is_some()).map(|(i, _)| i).collect();
            let Some(kind) = to.gradient() else {
                if !with.is_empty() {
                    steps.push(self.step(layer, &with, "attributes.removeGradient", json!({})));
                }
                for (i, path) in paths(layer) {
                    let Some(gradient) = &path.info.attrs.gradient else { continue };
                    let first = gradient.stops.iter().map(|s| s.color).find(|color| alpha(color) > 0.0);
                    let color = first.map_or_else(|| json!(swatch::PLAIN.hex()), written);
                    steps.push(self.step(layer, &[i], "attributes.setFillColor", json!({ "color": color })));
                }
                continue;
            };
            if !with.is_empty() {
                steps.push(self.step(layer, &with, "attributes.setGradientType", json!({ "type": kind })));
            }
            for (i, path) in paths(layer).filter(|(i, _)| !with.contains(i)) {
                let from = fill(&path.info.attrs).filter(|color| alpha(color) > 0.0).unwrap_or(Color::Rgba(swatch::PLAIN.to_f64()));
                let to = swatch::beside(seen(&self.here.scheme, look, from)).hex();
                let stops = json!([{ "offset": 0.0, "color": written(from) }, { "offset": 1.0, "color": to }]);
                steps.push(self.step(layer, &[i], "attributes.addGradient", json!({ "type": kind, "stops": stops })));
            }
        }
        steps
    }

    /// Fills the paths without a gradient with the color `row` of the palettes, as opaque as they are.
    pub fn color(&self, row: u16) -> Vec<Value> {
        let mut steps = Vec::new();
        for layer in &self.layers {
            for (i, path) in paths(layer).filter(|(_, p)| p.info.attrs.gradient.is_none()) {
                let now = fill(&path.info.attrs).map(|color| alpha(&color)).filter(|a| *a > 0.0).unwrap_or(1.0);
                let color = written(Color::Palette { index: row, alpha: now });
                steps.push(self.step(layer, &[i], "attributes.setFillColor", json!({ "color": color })));
            }
        }
        steps
    }

    /// How opaque the most opaque path is, 0 to 1.
    pub fn opacity(&self) -> f64 {
        self.shown().map(opacity).fold(0.0, f64::max)
    }

    /// Whether every layer is that of `strong` made paler.
    pub fn pales(&self, strong: &Glyph) -> bool {
        self.layers.iter().all(|layer| paler(layer, strong).is_some())
    }

    /// Makes the layer as opaque as `to`, 0 to 1: its colors keep their proportions, so what is paler than others stays paler.
    /// Near 0 the colors don't tell their proportions any more, so a layer that is one of `strong` made paler counts from
    /// that one.
    pub fn fade(&self, to: f64, strong: &Glyph) -> Vec<Value> {
        let mut steps = Vec::new();
        for layer in &self.layers {
            let layer = paler(layer, strong).unwrap_or(layer);
            let most = paths(layer).map(|(_, path)| opacity(&path.info.attrs)).fold(0.0, f64::max);
            let faded = |color: Color| with_alpha(color, if most > 0.0 { alpha(&color) / most * to } else { to });
            for (i, path) in paths(layer) {
                let attrs = &path.info.attrs;
                if let Some(gradient) = &attrs.gradient {
                    let stop = |s: &ColorStop| json!({ "offset": s.offset.clamp(0.0, 1.0), "color": written(faded(s.color)) });
                    let stops: Vec<Value> = gradient.stops.iter().map(stop).collect();
                    steps.push(self.step(layer, &[i], "attributes.setGradientStops", json!({ "stops": stops })));
                } else if let Some(color) = fill(attrs) {
                    steps.push(self.step(layer, &[i], "attributes.setFillColor", json!({ "color": written(faded(color)) })));
                }
                if let Some(color) = stroke(attrs) {
                    steps.push(self.step(layer, &[i], "attributes.setStrokeColor", json!({ "color": written(faded(color)) })));
                }
            }
        }
        steps
    }

    /// How thick the stroke of its paths is, 0 without one; `None` when they differ.
    pub fn thickness(&self) -> Option<f64> {
        let width = |attrs: &ShapeAttrs| match &attrs.stroke_width {
            None => Some(0.0),
            Some(Dimension::Number(width)) => Some(width.max(0.0)),
            Some(Dimension::Expression(_)) => None,
        };
        shared(self.shown().map(width)).flatten()
    }

    /// Makes the stroke of its paths as thick as `to`. A path that gets its first one stays filled, and the stroke is as
    /// opaque as the path.
    pub fn thicken(&self, to: f64) -> Vec<Value> {
        let mut steps = Vec::new();
        for layer in &self.layers {
            for (i, path) in paths(layer).filter(|(_, path)| to > 0.0 && !has_stroke(&path.info.attrs)) {
                let attrs = &path.info.attrs;
                // Without a color of its own a path with a stroke is not filled.
                if attrs.gradient.is_none()
                    && attrs.fill_color.is_none()
                    && let Some(color) = fill(attrs)
                {
                    steps.push(self.step(layer, &[i], "attributes.setFillColor", json!({ "color": written(color) })));
                }
                if attrs.stroke_color.is_none_or(|color| alpha(&color) <= 0.0) {
                    let share = Some(opacity(attrs)).filter(|share| *share > 0.0).unwrap_or(1.0);
                    let color = with_alpha(Color::Rgba(Rgba::BLACK.to_f64()), share);
                    steps.push(self.step(layer, &[i], "attributes.setStrokeColor", json!({ "color": written(color) })));
                }
            }
            let all: Vec<usize> = paths(layer).map(|(i, _)| i).collect();
            steps.push(self.step(layer, &all, "attributes.setStrokeWidth", json!({ "width": to })));
        }
        steps
    }

    /// Where its linear gradients go, in degrees counterclockwise from the right; `None` when they differ.
    pub fn angle(&self) -> Option<f64> {
        let paths = self.layers.first().copied().into_iter().flat_map(paths);
        shared(paths.filter_map(|(_, path)| Line::of(path)).map(|line| (line.angle() * 10.0).round() / 10.0))
    }

    /// Turns its linear gradients to `angle`.
    pub fn turn_to(&self, angle: f64) -> Vec<Value> {
        let mut steps = Vec::new();
        for layer in &self.layers {
            for (i, line) in paths(layer).filter_map(|(i, path)| Some((i, Line::of(path)?))) {
                let [start, end] = line.turned(angle);
                steps.push(self.step(layer, &[i], "attributes.setGradientPosition", json!({ "start": start, "end": end, "relative": true })));
            }
        }
        steps
    }

    /// Paints the colors of the first gradient into `rect`, from the left to the right.
    pub fn paint(&self, ui: &Ui, rect: Rect, look: &Look) {
        let Some(gradient) = self.shown().find_map(|attrs| attrs.gradient.as_ref()) else { return };
        let stops = || gradient.stops.iter().map(|s| (s.offset.clamp(0.0, 1.0) as f32, swatch::shade(seen(&self.here.scheme, look, s.color))));
        let (Some(first), Some(last)) = (stops().next(), stops().next_back()) else { return };
        let mut mesh = Mesh::default();
        for (nth, (offset, color)) in (0u32..).zip(std::iter::once((0.0, first.1)).chain(stops()).chain([(1.0, last.1)])) {
            let x = rect.left() + rect.width() * offset;
            mesh.colored_vertex(pos2(x, rect.top()), color);
            mesh.colored_vertex(pos2(x, rect.bottom()), color);
            if nth > 0 {
                let to = nth * 2;
                mesh.add_triangle(to - 2, to - 1, to);
                mesh.add_triangle(to - 1, to, to + 1);
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
    }
}
