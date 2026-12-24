//! The icons of the new window: our own drawings on a 20 × 20 grid, one stroke of 1.4 (`docs/ui-places.md`).

use std::collections::HashMap;
use std::sync::OnceLock;

use craft::behavior::kurbo::{BezPath, PathEl, flatten};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};

/// The grid the paths are drawn on, and the stroke on it.
const GRID: f32 = 20.0;
const STROKE: f32 = 1.4;

/// An icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Plus,
    Down,
    Fold,
    Save,
    Undo,
    Redo,
    Panes,
    PaneLeft,
    PaneRight,
    Setup,
    Find,
    Beside,
    Below,
    Swap,
    Dots,
    Close,
    Gear,
    Dark,
    Check,
    Chain,
    Grid,
    Share,
}

/// The path of an icon, and the part of it that is filled.
fn path(icon: Icon) -> (&'static str, &'static str) {
    match icon {
        Icon::Plus => ("M10 4.5v11M4.5 10h11", ""),
        Icon::Down => ("M5.5 8l4.5 4.5L14.5 8", ""),
        Icon::Fold => ("M7 5.5l4.5 4.5L7 14.5", ""),
        Icon::Save => ("M4 3.5h9.5L16.5 6.5v10H4zM7 3.5v4h5v-4M6.5 16.5v-5h7v5", ""),
        Icon::Undo => ("M7 4L3.6 7.4L7 10.8M4 7.4h7.6a4.2 4.2 0 0 1 0 8.4H8", ""),
        Icon::Redo => ("M13 4l3.4 3.4L13 10.8M16 7.4H8.4a4.2 4.2 0 0 0 0 8.4H12", ""),
        Icon::Panes => ("M3 4h14v12H3zM7 4v12M13 4v12", ""),
        Icon::PaneLeft => ("M3 4h14v12H3z", "M3 4h4.5v12H3z"),
        Icon::PaneRight => ("M3 4h14v12H3z", "M12.5 4H17v12h-4.5z"),
        Icon::Setup => ("M3 4h14v12H3zM8 4v12M8 10h9", ""),
        Icon::Find => ("M13.8 8.8a5 5 0 1 1 -10 0a5 5 0 1 1 10 0zM12.6 12.6L17 17", ""),
        Icon::Beside => ("M3 4h14v12H3zM10 4v12", ""),
        Icon::Below => ("M3 4h14v12H3zM3 10h14", ""),
        Icon::Swap => ("M4 7h11M12 4l3 3l-3 3M16 13H5M8 10l-3 3l3 3", ""),
        Icon::Dots => (
            "",
            "M5.9 10a.9 .9 0 1 1 -1.8 0a.9 .9 0 1 1 1.8 0zM10.9 10a.9 .9 0 1 1 -1.8 0a.9 .9 0 1 1 1.8 0zM15.9 10a.9 .9 0 1 1 -1.8 0a.9 .9 0 1 1 1.8 0z",
        ),
        Icon::Close => ("M5 5l10 10M15 5L5 15", ""),
        Icon::Gear => ("M4 6h7M15 6h1M4 14h1M9 14h7M15 6a2 2 0 1 1 -4 0a2 2 0 1 1 4 0zM9 14a2 2 0 1 1 -4 0a2 2 0 1 1 4 0z", ""),
        Icon::Dark => ("M16.5 10a6.5 6.5 0 1 1 -13 0a6.5 6.5 0 1 1 13 0z", "M10 3.5a6.5 6.5 0 0 1 0 13z"),
        Icon::Check => ("M4.5 10.5l3.8 3.8L15.5 6.5", ""),
        Icon::Chain => ("M8.4 11.6l3.2-3.2M9 6.4l1.8-1.8a3.2 3.2 0 0 1 4.6 4.6L13.6 11M11 13.6l-1.8 1.8a3.2 3.2 0 0 1-4.6-4.6L6.4 9", ""),
        Icon::Grid => ("M3.5 3.5h5v5h-5zM11.5 3.5h5v5h-5zM3.5 11.5h5v5h-5zM11.5 11.5h5v5h-5z", ""),
        Icon::Share => ("M11 10a4 4 0 1 1 -8 0a4 4 0 1 1 8 0zM17 10a4 4 0 1 1 -8 0a4 4 0 1 1 8 0z", ""),
    }
}

/// A line of an icon, on the grid; closed when it ends where it begins.
struct Line {
    points: Vec<Pos2>,
    closed: bool,
}

struct Drawing {
    lines: Vec<Line>,
    fills: Vec<Vec<Pos2>>,
}

fn lines(path: &str) -> Vec<Line> {
    let Ok(path) = BezPath::from_svg(path) else { return Vec::new() };
    let mut out: Vec<Line> = Vec::new();
    flatten(&path, 0.02, |el| match el {
        PathEl::MoveTo(p) => out.push(Line { points: vec![pos2(p.x as f32, p.y as f32)], closed: false }),
        PathEl::LineTo(p) => {
            if let Some(line) = out.last_mut() {
                line.points.push(pos2(p.x as f32, p.y as f32));
            }
        }
        PathEl::ClosePath => {
            if let Some(line) = out.last_mut() {
                line.closed = true;
            }
        }
        _ => {}
    });
    out.retain(|line| line.points.len() > 1);
    out
}

fn drawing(icon: Icon) -> &'static Drawing {
    static DRAWINGS: OnceLock<std::sync::Mutex<HashMap<Icon, &'static Drawing>>> = OnceLock::new();
    let mut drawings = DRAWINGS.get_or_init(Default::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // One drawing per icon of the enum, kept for the life of the program.
    drawings.entry(icon).or_insert_with(|| {
        let (stroke, fill) = path(icon);
        Box::leak(Box::new(Drawing { lines: lines(stroke), fills: lines(fill).into_iter().map(|l| l.points).collect() }))
    })
}

/// Draws `icon` in the middle of `rect`, `size` points high.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, size: f32, colour: Color32) {
    let scale = size / GRID;
    let origin = rect.center() - egui::Vec2::splat(size / 2.0);
    let map = |p: &Pos2| origin + p.to_vec2() * scale;
    let stroke = Stroke::new(STROKE * scale, colour);
    let drawing = drawing(icon);
    for fill in &drawing.fills {
        painter.add(Shape::convex_polygon(fill.iter().map(map).collect(), colour, Stroke::NONE));
    }
    for line in &drawing.lines {
        let points: Vec<Pos2> = line.points.iter().map(map).collect();
        painter.add(if line.closed { Shape::closed_line(points, stroke) } else { Shape::line(points, stroke) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_path_can_be_read() {
        for icon in [
            Icon::Plus,
            Icon::Down,
            Icon::Fold,
            Icon::Save,
            Icon::Undo,
            Icon::Redo,
            Icon::Panes,
            Icon::PaneLeft,
            Icon::PaneRight,
            Icon::Setup,
            Icon::Find,
            Icon::Beside,
            Icon::Below,
            Icon::Swap,
            Icon::Dots,
            Icon::Close,
            Icon::Gear,
            Icon::Dark,
            Icon::Check,
            Icon::Chain,
            Icon::Grid,
            Icon::Share,
        ] {
            let d = drawing(icon);
            assert!(!(d.lines.is_empty() && d.fills.is_empty()), "{icon:?}");
        }
    }
}
