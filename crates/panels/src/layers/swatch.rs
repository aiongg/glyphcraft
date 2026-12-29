//! 20.1.6 The colors of a color layer and of a shape in one, as squares in its row. A click opens Color with it selected.

use egui::{Color32, Rect, Stroke, StrokeKind, vec2};
use glyphcraft_kit::engine::cmd::layers_rows::ColorEntry;
use glyphcraft_kit::engine::color::paint::colr_glyph_target;
use glyphcraft_kit::engine::color::palette;
use glyphcraft_kit::engine::model::{Color, Layer, Shape};
use glyphcraft_kit::{Cx, Look, Ui};
use glyphcraft_widgets::color_pick::{Rgba, paint_swatch_cornered};

use super::Here;
use super::tree::{Line, Sort, What};
use crate::color::{paint_none, paint_ramp};

/// The side of a square.
pub(super) const SIDE: f32 = 14.0;
/// Its corners: nearly sharp, or so small a square reads as a disk.
const CORNER: f32 = 2.0;
/// From one square of a layer's row to the next: they lie over each other, so that the name keeps its room.
pub(super) const STEP: f32 = 8.0;
/// The most colors one layer's row shows.
const MOST: usize = 3;
/// The palette row that stands for the color of the text.
const TEXT: u16 = u16::MAX;

#[derive(Clone, PartialEq)]
pub(super) enum Swatch {
    None,
    One(Rgba),
    Ramp(Vec<(f32, Color32)>),
    Stroke(Rgba),
}

/// What the row of `line` shows; nothing for a row without colors of its own.
pub(super) fn of(cx: &Cx<'_>, here: &Here<'_>, line: &Line<'_>, ink: Color32) -> Vec<Swatch> {
    match &line.what {
        What::Drawing(layer, Sort::Color) | What::Master(_, Some(layer)) if layer.info.attrs.full_color => {
            let mut all = Vec::new();
            for shape in &layer.shapes {
                for swatch in of_shape(cx, here, layer, shape, ink) {
                    if all.len() < MOST && !all.contains(&swatch) {
                        all.push(swatch);
                    }
                }
            }
            if all.is_empty() {
                all.push(Swatch::None);
            }
            all
        }
        What::Drawing(layer, Sort::Color) => match here.row(&layer.id).and_then(|row| row.color.as_ref()) {
            Some(ColorEntry::Palette { current, palette, .. }) => {
                let color = current.and_then(|at| palette.get(usize::from(at)).copied());
                vec![Swatch::One(color.unwrap_or_else(|| ink.to_srgba_unmultiplied()))]
            }
            _ => Vec::new(),
        },
        What::Shape(shape) => {
            let layer = line.place().filter(|place| !place.background).and_then(|place| here.layer(&place.layer));
            layer.filter(|layer| layer.info.attrs.full_color).map(|layer| of_shape(cx, here, layer, shape, ink)).unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// The fill of a path or a component, and the stroke of a path that has one. Nothing for a component that keeps the colors
/// of its letter.
fn of_shape(cx: &Cx<'_>, here: &Here<'_>, layer: &Layer, shape: &Shape, ink: Color32) -> Vec<Swatch> {
    let attrs = match shape {
        Shape::Path(path) => &path.info.attrs,
        Shape::Component(own) if !colr_glyph_target(here.font, own, &layer.master) => &own.info.attrs,
        _ => return Vec::new(),
    };
    let palettes = palette::read(here.font, Some(&layer.master)).unwrap_or_default();
    let row = palettes.palette(cx.stand.color_palette).or_else(|| palettes.palette(0)).unwrap_or_default();
    let byte = |part: f64| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let rgba = |color: &Color| match *color {
        Color::Rgba([r, g, b, a]) => [byte(r), byte(g), byte(b), byte(a)],
        Color::Palette { index, alpha } => {
            let own = if index == TEXT { None } else { row.get(usize::from(index)) };
            let [r, g, b, a] = own.map_or_else(|| ink.to_srgba_unmultiplied(), |c| [c.r, c.g, c.b, c.a]);
            [r, g, b, byte(f64::from(a) / 255.0 * alpha)]
        }
    };
    let fill = match (&attrs.gradient, &attrs.fill_color) {
        (Some(gradient), _) => Swatch::Ramp(
            (gradient.stops.iter())
                .map(|stop| {
                    let [r, g, b, a] = rgba(&stop.color);
                    (stop.offset.clamp(0.0, 1.0) as f32, Color32::from_rgba_unmultiplied(r, g, b, a))
                })
                .collect(),
        ),
        (None, Some(color)) => Swatch::One(rgba(color)),
        (None, None) => Swatch::None,
    };
    let wide = matches!(shape, Shape::Path(_)) && attrs.stroke_width.as_ref().and_then(|width| width.number()).is_some_and(|width| width > 0.0);
    let stroke = attrs.stroke_color.as_ref().filter(|_| wide).map(|color| Swatch::Stroke(rgba(color)));
    // A path that is stroked and not filled shows its stroke alone.
    match stroke {
        Some(stroke) if fill == Swatch::None => vec![stroke],
        stroke => std::iter::once(fill).chain(stroke).collect(),
    }
}

pub(super) fn paint(ui: &Ui, rect: Rect, swatch: &Swatch) {
    let look = Look::of(ui);
    match swatch {
        Swatch::None => paint_none(ui, rect),
        Swatch::One(color) => paint_swatch_cornered(ui, rect, CORNER, *color),
        Swatch::Ramp(stops) => paint_ramp(ui.painter(), rect.shrink(1.0), CORNER - 1.0, stops),
        Swatch::Stroke(color) => {
            paint_swatch_cornered(ui, rect, CORNER, *color);
            let hole = Rect::from_center_size(rect.center(), rect.size() - vec2(8.0, 8.0));
            ui.painter().rect(hole, 1.0, look.pane, Stroke::new(1.0, look.edge), StrokeKind::Inside);
        }
    }
    ui.painter().rect_stroke(rect, CORNER, Stroke::new(1.0, look.quiet.gamma_multiply(0.5)), StrokeKind::Inside);
}
