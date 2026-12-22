//! An `avar` slice as SVG (`variations.plotAvar`), after fontTools 4.69.1 `varLib.avar.plot`
//! (MIT; see `NOTICE`): for one input axis the curve of an output; for two, the output over the
//! inputs with boundaries and level curves, beside the image of the sample grid on two outputs.

use std::fmt::Write as _;

use super::analyze::{Boundary, ContourQuery, MAX_REPORT_WORK, Model, Slice, analysis};
use super::*;

/// Most level curves of one plot.
pub const MAX_LEVELS: usize = 32;
/// Most points of a plot grid: each is a shape or two in the drawing.
pub const MAX_PLOT_POINTS: usize = 16_384;

/// The level curves drawn when none are asked for.
const DEFAULT_LEVELS: usize = 5;

/// What to plot.
#[derive(Clone, Debug, PartialEq)]
pub struct AvarPlotOptions {
    /// One or two input axes.
    pub axes: Vec<Tag>,
    /// The output drawn; the first of `axes` when absent.
    pub output: Option<Tag>,
    /// Other inputs, user coordinates.
    pub at: Vec<(Tag, f64)>,
    pub samples: usize,
    /// Normalised output levels of the curves of a two-axis plot; five evenly spread ones when
    /// absent.
    pub levels: Option<Vec<f64>>,
}

const SIZE: f64 = 360.0;
const MARGIN: f64 = 60.0;

/// A blue-to-yellow ramp.
fn color(t: f64) -> String {
    let mix = |a: f64, b: f64| (a + (b - a) * t.clamp(0.0, 1.0)).round() as u8;
    format!("#{:02x}{:02x}{:02x}", mix(68.0, 253.0), mix(1.0, 231.0), mix(84.0, 37.0))
}

/// Maps `lo..hi` onto `from..to`; a flat range lands in the middle.
fn scale(v: f64, (lo, hi): (f64, f64), (from, to): (f64, f64)) -> f64 {
    if hi > lo { from + (v - lo) / (hi - lo) * (to - from) } else { (from + to) / 2.0 }
}

fn extent(values: impl Iterator<Item = f64>) -> (f64, f64) {
    let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    if lo < hi { (lo, hi) } else { (lo - 0.5, lo + 0.5) }
}

fn text(out: &mut String, x: f64, y: f64, content: &str) {
    let escaped = content.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let _ = writeln!(out, "<text x=\"{x:.1}\" y=\"{y:.1}\">{escaped}</text>");
}

fn frame(out: &mut String, left: f64, x: (f64, f64), y: (f64, f64), x_label: &str, y_label: &str) {
    let _ = writeln!(out, "<rect x=\"{left}\" y=\"{MARGIN}\" width=\"{SIZE}\" height=\"{SIZE}\" fill=\"none\" stroke=\"#444\"/>");
    let bottom = MARGIN + SIZE;
    let number = |v: f64| format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_string();
    text(out, left, bottom + 14.0, &number(x.0));
    text(out, left + SIZE - 30.0, bottom + 14.0, &number(x.1));
    text(out, left + SIZE / 2.0 - 60.0, bottom + 32.0, x_label);
    text(out, left - 44.0, bottom, &number(y.0));
    text(out, left - 44.0, MARGIN + 10.0, &number(y.1));
    text(out, left, MARGIN - 8.0, y_label);
}

/// The SVG of one slice of the font's `avar` mapping.
pub fn avar_plot(font: &SfntFont, options: &AvarPlotOptions) -> Result<String> {
    let model = Model::read(font)?;
    let slice = Slice::new(&model)?;
    let grid = slice.grid(&options.axes, &options.at, options.samples)?;
    let output_tag = options.output.or_else(|| options.axes.first().copied()).unwrap_or(*b"    ");
    let output = model.index_of(output_tag).ok_or_else(|| TablesError::BadOptions(format!("unknown output axis: {}", tag_str(output_tag))))?;
    if options.levels.as_ref().is_some_and(|l| l.len() > MAX_LEVELS) {
        return Err(TablesError::TooLarge { what: "the contour levels", limit: MAX_LEVELS });
    }
    // The grid is evaluated for the picture and once more for each level's curve.
    let points: usize = grid.values.iter().map(Vec::len).product();
    let passes = if grid.axes.len() == 2 { options.levels.as_ref().map_or(DEFAULT_LEVELS, Vec::len) + 1 } else { 1 };
    if points.saturating_mul(passes).saturating_mul(model.cost()) as u64 > MAX_REPORT_WORK {
        return Err(TablesError::TooLarge { what: "the work of an avar plot (lower samples or fewer levels)", limit: MAX_REPORT_WORK as usize });
    }
    let report = analysis(&slice)?;
    let name = |tag: Tag| tag_str(tag).trim_end().to_string();
    let mapped = |point: &[f64]| model.exact(&slice.location(&grid, point));
    let get = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
    let width = if grid.axes.len() == 2 { 2.0 * (SIZE + 2.0 * MARGIN) } else { SIZE + 2.0 * MARGIN };
    let height = SIZE + 2.0 * MARGIN;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\" font-family=\"sans-serif\" font-size=\"11\">"
    );
    let _ = writeln!(out, "<rect width=\"100%\" height=\"100%\" fill=\"#fff\"/>");
    let fixed = options.at.iter().map(|(t, v)| format!("{}={v}", name(*t))).collect::<Vec<_>>().join(", ");
    let rest = if fixed.is_empty() { "other inputs at default".to_string() } else { format!("{fixed}; other inputs at default") };
    let inputs = options.axes.iter().map(|&t| name(t)).collect::<Vec<_>>().join(" × ");
    text(&mut out, MARGIN, 20.0, &format!("avar: {inputs} → {} ({rest})", name(output_tag)));
    let (Some(xs), Some(&x_axis)) = (grid.values.first(), grid.axes.first()) else { return Ok(out) };
    let x_range = extent(xs.iter().copied());
    let x_tag = model.axes.get(x_axis).map_or(*b"    ", |a| a.tag);
    let px = |v: f64| scale(v, x_range, (MARGIN, MARGIN + SIZE));
    let bottom = MARGIN + SIZE;
    let (Some(ys), Some(&y_axis)) = (grid.values.get(1), grid.axes.get(1)) else {
        let values: Vec<f64> = xs.iter().map(|&x| get(&mapped(&[x]), output)).collect();
        let y_range = extent(values.iter().copied());
        for b in &report.boundaries {
            let (Boundary::Segment { axis, value } | Boundary::Region { axis, value, .. }) = b;
            if *axis == x_tag {
                let x = px(*value);
                let _ = writeln!(out, "<line class=\"boundary\" x1=\"{x:.2}\" y1=\"{MARGIN}\" x2=\"{x:.2}\" y2=\"{bottom}\" stroke=\"#bbb\"/>");
            }
        }
        let points =
            xs.iter().zip(&values).map(|(&x, &v)| format!("{:.2},{:.2}", px(x), scale(v, y_range, (bottom, MARGIN)))).collect::<Vec<_>>().join(" ");
        let _ = writeln!(out, "<polyline points=\"{points}\" fill=\"none\" stroke=\"#1f77b4\" stroke-width=\"1.5\"/>");
        frame(&mut out, MARGIN, x_range, y_range, &format!("{} input (user)", name(x_tag)), &format!("{} output (normalised)", name(output_tag)));
        out.push_str("</svg>\n");
        return Ok(out);
    };
    if xs.len().saturating_mul(ys.len()) > MAX_PLOT_POINTS {
        return Err(TablesError::TooLarge { what: "the points of a two-axis plot (lower samples)", limit: MAX_PLOT_POINTS });
    }
    let y_range = extent(ys.iter().copied());
    let y_tag = model.axes.get(y_axis).map_or(*b"    ", |a| a.tag);
    let py = |v: f64| scale(v, y_range, (bottom, MARGIN));
    let rows: Vec<Vec<Vec<f64>>> = ys.iter().map(|&y| xs.iter().map(|&x| mapped(&[x, y])).collect()).collect();
    let colors = extent(rows.iter().flatten().map(|p| get(p, output)));
    let shade = |v: f64| color(scale(v, colors, (0.0, 1.0)));
    for (j, y) in ys.windows(2).enumerate() {
        for (i, x) in xs.windows(2).enumerate() {
            let ([x0, x1], [y0, y1]) = (x, y) else { continue };
            let corners = [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)];
            let mean = corners.iter().filter_map(|&(a, b)| rows.get(b).and_then(|r| r.get(a))).map(|p| get(p, output)).sum::<f64>() / 4.0;
            let _ = writeln!(
                out,
                "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{}\"/>",
                px(*x0),
                py(*y1),
                px(*x1) - px(*x0) + 0.3,
                py(*y0) - py(*y1) + 0.3,
                shade(mean)
            );
        }
    }
    // A boundary of one axis spans the other where the region applies.
    for b in &report.boundaries {
        let (axis, value, ranges) = match b {
            Boundary::Segment { axis, value } => (*axis, *value, &[][..]),
            Boundary::Region { axis, value, ranges, .. } => (*axis, *value, ranges.as_slice()),
        };
        if axis != x_tag && axis != y_tag {
            continue;
        }
        let outside = ranges.iter().any(|(tag, intervals)| {
            *tag != x_tag && *tag != y_tag && {
                let here = options.at.iter().find(|a| a.0 == *tag).map(|a| a.1).or_else(|| model.index_of(*tag).map(|i| model.user(i, 0.0)));
                here.is_none_or(|v| !intervals.iter().any(|&(a, b)| a <= v && v <= b))
            }
        });
        if outside {
            continue;
        }
        let other = if axis == x_tag { (y_tag, y_range) } else { (x_tag, x_range) };
        let whole = [other.1];
        let spans = ranges.iter().find(|r| r.0 == other.0).map_or(&whole[..], |r| r.1.as_slice());
        for &(a, b) in spans {
            let (x1, y1, x2, y2) = if axis == x_tag { (px(value), py(a), px(value), py(b)) } else { (px(a), py(value), px(b), py(value)) };
            let _ = writeln!(
                out,
                "<line class=\"boundary\" x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\" stroke=\"#555\" stroke-opacity=\"0.5\"/>"
            );
        }
    }
    let levels = options.levels.clone().unwrap_or_else(|| (1..6).map(|k| colors.0 + (colors.1 - colors.0) * f64::from(k) / 6.0).collect());
    for level in levels {
        let query = ContourQuery { axes: options.axes.clone(), output: output_tag, level, at: options.at.clone(), samples: options.samples };
        let contour = slice.contour(&query)?;
        for [a, b] in &contour.lines {
            let _ = writeln!(
                out,
                "<line class=\"level\" x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#fff\" stroke-width=\"1.2\"/>",
                px(get(a, 0)),
                py(get(a, 1)),
                px(get(b, 0)),
                py(get(b, 1))
            );
        }
        if let Some([a, _]) = contour.lines.get(contour.lines.len() / 2) {
            text(&mut out, px(get(a, 0)), py(get(a, 1)), &format!("{level:.2}"));
        }
    }
    frame(&mut out, MARGIN, x_range, y_range, &format!("{} input (user)", name(x_tag)), &format!("{} input (user)", name(y_tag)));
    // The image of the sample grid on two outputs.
    let across = x_axis;
    let up = if output != x_axis { output } else { y_axis };
    let u_range = extent(rows.iter().flatten().map(|p| get(p, across)));
    let v_range = extent(rows.iter().flatten().map(|p| get(p, up)));
    let left = SIZE + 3.0 * MARGIN;
    let place = |p: &[f64]| (scale(get(p, across), u_range, (left, left + SIZE)), scale(get(p, up), v_range, (bottom, MARGIN)));
    for (j, row) in rows.iter().enumerate() {
        for (i, point) in row.iter().enumerate() {
            for next in [row.get(i + 1), rows.get(j + 1).and_then(|r| r.get(i))].into_iter().flatten() {
                let ((x1, y1), (x2, y2)) = (place(point), place(next));
                let tint = shade((get(point, output) + get(next, output)) / 2.0);
                let _ = writeln!(out, "<line x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\" stroke=\"{tint}\" stroke-width=\"0.7\"/>");
            }
        }
    }
    let up_tag = model.axes.get(up).map_or(*b"    ", |a| a.tag);
    frame(&mut out, left, u_range, v_range, &format!("{} output (normalised)", name(x_tag)), &format!("{} output (normalised)", name(up_tag)));
    out.push_str("</svg>\n");
    Ok(out)
}
