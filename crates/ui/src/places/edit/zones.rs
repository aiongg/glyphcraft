//! The alignment zones of the line in use: the band from a height to its overshoot, and the bands of the zones that have no
//! height line.

use egui::{Color32, Painter, Rangef, Rect};
use glyphcraft_model::{Font, Master, MetricId, MetricValue, metric};

use super::super::shared::line::Stage;

/// A band that is less high on the screen would only make the height line look thicker.
const LEAST_HIGH: f32 = 2.0;

/// The strength of the bands beside that of the height lines.
const STRENGTH: f32 = 0.45;

/// Whether one of the masters of the blend has the height `id` of the font and another one does not.
pub fn lacked(font: &Font, blend: &[(String, f64)], id: MetricId) -> bool {
    let mut has = masters(font, blend).map(|(master, _)| master.metric_values.on(id).is_some());
    has.next().is_some_and(|first| has.any(|other| other != first))
}

fn masters<'a>(font: &'a Font, blend: &'a [(String, f64)]) -> impl Iterator<Item = (&'a Master, f64)> + 'a {
    blend.iter().filter(|(_, part)| *part != 0.0).filter_map(|(id, part)| Some((font.master(id).ok()?, *part)))
}

/// The bands at the blend, each from low to high in font units; those that overlap or touch are one.
pub fn bands(font: &Font, blend: &[(String, f64)]) -> Vec<(f64, f64)> {
    let parts: Vec<(&Master, f64)> = masters(font, blend).collect();
    // Position and size.
    let mut zones: Vec<(f64, f64)> = Vec::new();
    for def in font.metrics.iter() {
        if def.filter.is_some() || def.kind == metric::ITALIC_ANGLE || lacked(font, blend, def.id) {
            continue;
        }
        let sum = |of: fn(&MetricValue) -> f64| parts.iter().filter_map(|(m, part)| Some(of(m.metric_values.on(def.id)?) * part)).sum::<f64>();
        zones.push((sum(|v| v.pos), sum(|v| v.over)));
    }
    // The zones without a height line are blended one by one. Where the masters have different numbers of them, they are
    // those of the origin master, which Export keeps then.
    let origin = glyphcraft_model::axes::origin(font).map(|m| m.zones.as_slice()).unwrap_or_default();
    let count = match parts.as_slice() {
        [(drawn, _)] => drawn.zones.len(),
        _ => origin.len(),
    };
    if parts.iter().all(|(m, _)| m.zones.len() == count) {
        for nth in 0..count {
            let pos = parts.iter().filter_map(|(m, part)| Some(m.zones.get(nth)?.pos * part)).sum();
            let size = parts.iter().filter_map(|(m, part)| Some(m.zones.get(nth)?.size * part)).sum();
            zones.push((pos, size));
        }
    } else {
        zones.extend(origin.iter().map(|z| (z.pos, z.size)));
    }
    let mut bands: Vec<(f64, f64)> = zones
        .into_iter()
        .filter(|(pos, size)| *size != 0.0 && pos.is_finite() && (pos + size).is_finite())
        .map(|(pos, size)| (pos.min(pos + size), pos.max(pos + size)))
        .collect();
    bands.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(bands.len());
    for (low, high) in bands {
        match out.last_mut() {
            Some(last) if low <= last.1 => last.1 = last.1.max(high),
            _ => out.push((low, high)),
        }
    }
    out
}

/// Paints `bands` over `across`, in the color of the height lines, `lines`. A band begins on the pixel its height line
/// begins on ([`Stage::height_line`]).
pub fn paint(painter: &Painter, across: Rangef, stage: &Stage, bands: &[(f64, f64)], lines: Color32) {
    let pixels = painter.pixels_per_point();
    let pixels = if pixels.is_finite() && pixels > 0.0 { pixels } else { 1.0 };
    let whole = |at: f32| (at * pixels).round() / pixels;
    let at = |y: f64| whole(whole(stage.origin.y) - y as f32 * stage.scale);
    for (low, high) in bands {
        if (high - low) as f32 * stage.scale >= LEAST_HIGH {
            painter.rect_filled(Rect::from_x_y_ranges(across, at(*high)..=at(*low)), 0.0, lines.gamma_multiply(STRENGTH));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glyphcraft_model::{AlignmentZone, Keyed, MetricDef};

    use super::*;

    /// The values of a master: position and overshoot of its heights, position and size of its other zones.
    type Values<'a> = (&'a [(f64, f64)], &'a [(f64, f64)]);

    fn font(masters: &[Values<'_>]) -> Font {
        let mut font = Font::new("Zones");
        let heights = masters.iter().map(|(heights, _)| heights.len()).max().unwrap_or(0);
        font.metrics = (0..heights).map(|_| MetricDef::new(metric::BASELINE)).collect::<Vec<_>>().into();
        font.masters = Arc::new(
            masters
                .iter()
                .zip([("m01", "Regular"), ("m02", "Bold")])
                .map(|((heights, zones), (id, name))| Master {
                    id: id.into(),
                    name: name.into(),
                    metric_values: Keyed::as_read(heights.iter().map(|(pos, over)| MetricValue { pos: *pos, over: *over }).collect()),
                    zones: zones.iter().map(|(pos, size)| AlignmentZone { pos: *pos, size: *size }).collect(),
                    ..Default::default()
                })
                .collect(),
        );
        font
    }

    #[test]
    fn a_band_goes_from_its_height_by_its_size_at_every_blend() {
        let regular: &[(&str, f64)] = &[("m01", 1.0)];
        let bold: &[(&str, f64)] = &[("m02", 1.0)];
        let half: &[(&str, f64)] = &[("m01", 0.5), ("m02", 0.5)];
        let quarter: &[(&str, f64)] = &[("m01", 0.75), ("m02", 0.25)];
        let nan = f64::NAN;
        #[allow(clippy::type_complexity)]
        let cases: &[(&str, &[Values<'_>], &[(&str, f64)], &[(f64, f64)])] = &[
            ("size 0", &[(&[(500.0, 0.0)], &[(300.0, 0.0)])], regular, &[]),
            ("negative", &[(&[(0.0, -16.0)], &[])], regular, &[(-16.0, 0.0)]),
            ("positive", &[(&[(700.0, 16.0)], &[])], regular, &[(700.0, 716.0)]),
            ("overlap and touch", &[(&[(500.0, 20.0), (510.0, 20.0)], &[(530.0, 5.0)])], regular, &[(500.0, 535.0)]),
            ("sign changes, above 0", &[(&[(0.0, -10.0)], &[]), (&[(0.0, 30.0)], &[])], half, &[(0.0, 10.0)]),
            ("sign changes, at 0", &[(&[(0.0, -10.0)], &[]), (&[(0.0, 30.0)], &[])], quarter, &[]),
            ("height lacking", &[(&[(0.0, -10.0), (500.0, 10.0)], &[]), (&[(0.0, -10.0)], &[])], half, &[(-10.0, 0.0)]),
            ("zone without a line", &[(&[], &[(300.0, 10.0)]), (&[], &[(320.0, 20.0)])], half, &[(310.0, 325.0)]),
            ("numbers differ", &[(&[], &[(300.0, 10.0)]), (&[], &[(320.0, 20.0), (400.0, 5.0)])], half, &[(300.0, 310.0)]),
            (
                "a drawn master has its own",
                &[(&[], &[(300.0, 10.0)]), (&[], &[(320.0, 20.0), (400.0, 5.0)])],
                bold,
                &[(320.0, 340.0), (400.0, 405.0)],
            ),
            ("not a number", &[(&[(nan, 10.0), (500.0, nan)], &[(nan, 10.0), (300.0, f64::INFINITY)])], regular, &[]),
        ];
        for (name, masters, blend, want) in cases {
            let blend: Vec<(String, f64)> = blend.iter().map(|(id, part)| (id.to_string(), *part)).collect();
            assert_eq!(bands(&font(masters), &blend), *want, "{name}");
        }
    }
}
