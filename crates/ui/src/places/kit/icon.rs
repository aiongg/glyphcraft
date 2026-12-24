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
    Select,
    Pen,
    Pencil,
    Shapes,
    Ruler,
    Type,
    Hand,
    Stems,
    Behind,
    Weights,
    Opened,
    Picture,
    MirrorAcross,
    MirrorDown,
    Turn,
    AddPart,
    Share,
    Print,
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
        Icon::Print => ("M6 7V3h8v4M5.5 14H3V7h14v7h-2.5M6 11.5h8V17H6z", ""),
        Icon::Grid => ("M3.5 3.5h5v5h-5zM11.5 3.5h5v5h-5zM3.5 11.5h5v5h-5zM11.5 11.5h5v5h-5z", ""),
        Icon::Select => ("M5 3l10 7l-4.6 .9L8 15.5z", ""),
        Icon::Pen => (
            "M10 2.5l3.6 6.4c.4 .8 -.6 4.4 -1.6 5.6H8c-1 -1.2 -2 -4.8 -1.6 -5.6zM10 3v6M8 17.2h4M11.1 10a1.1 1.1 0 1 1 -2.2 0a1.1 1.1 0 1 1 2.2 0z",
            "",
        ),
        Icon::Pencil => ("M4 16l1 -3.8L13.5 3.7l2.8 2.8L7.8 15zM11.8 5.4l2.8 2.8", ""),
        Icon::Shapes => ("M7.7 12H3V3.5h8.5V7.7M16.9 12.3a4.6 4.6 0 1 1 -9.2 0a4.6 4.6 0 1 1 9.2 0z", ""),
        Icon::Ruler => ("M2.6 13.4L13.4 2.6l4 4L6.6 17.4zM6 10l1.6 1.6M8.6 7.4l2.3 2.3M11.3 4.8l1.6 1.6", ""),
        Icon::Type => ("M4 6V3.8h12V6M10 4v12.4M7.6 16.4h4.8", ""),
        Icon::Hand => (
            "M6.2 10V5.4a1.2 1.2 0 0 1 2.4 0V9V4a1.2 1.2 0 0 1 2.4 0v5v-4a1.2 1.2 0 0 1 2.4 0v5v-2.6a1.2 1.2 0 0 1 2.4 0V12c0 3 -1.8 5.4 -4.8 5.4c-2.5 0 -3.6 -1.2 -4.6 -3L4 11.2c-.6 -1.2 1 -2 1.7 -1z",
            "",
        ),
        Icon::Stems => ("M3 4v12M17 4v12M3.5 10h13M6 7.4L3.5 10L6 12.6M14 7.4l2.5 2.6l-2.5 2.6", ""),
        Icon::Behind => ("M8 3h9v9H8zM5.5 5.5H3V8M3 11v3.5h2.5M8.5 14.5H12V14", ""),
        Icon::Weights => ("M4 4v12", "M8.1 4h1.9v12h-1.9zM13.3 4h3.5v12h-3.5z"),
        Icon::Opened => ("M16.6 10a6.6 6.6 0 1 1 -13.2 0a6.6 6.6 0 1 1 13.2 0zM10 6v4.2l2.8 1.8", ""),
        Icon::Picture => ("M3 4h14v12H3zM3 13.5l4 -4l3.5 3.5l2 -2l4.5 4M14.1 7.6a1.3 1.3 0 1 1 -2.6 0a1.3 1.3 0 1 1 2.6 0z", ""),
        Icon::MirrorAcross => ("M10 3v2M10 7v2M10 11v2M10 15v2M8 5v10H3zM12 5v10h5z", ""),
        Icon::MirrorDown => ("M3 10h2M7 10h2M11 10h2M15 10h2M5 8h10V3zM5 12h10v5z", ""),
        Icon::Turn => ("M15.8 8A6.2 6.2 0 1 0 16 11.4M16 3.6V8h-4.4", ""),
        Icon::AddPart => ("M3 3.5h8v8H3zM14.5 10.5v7M11 14h7", ""),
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
            Icon::Select,
            Icon::Pen,
            Icon::Pencil,
            Icon::Shapes,
            Icon::Ruler,
            Icon::Type,
            Icon::Hand,
            Icon::Stems,
            Icon::Behind,
            Icon::Weights,
            Icon::Opened,
            Icon::Picture,
            Icon::MirrorAcross,
            Icon::MirrorDown,
            Icon::Turn,
            Icon::AddPart,
            Icon::Share,
            Icon::Print,
        ] {
            let d = drawing(icon);
            assert!(!(d.lines.is_empty() && d.fills.is_empty()), "{icon:?}");
        }
    }
}
