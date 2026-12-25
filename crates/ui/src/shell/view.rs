//! Zoom, scrolling and the edited side of the layer. The View menu's display toggles are the engine's
//! (`super::switches`).
//!
//! The zoom value agents see is the size in screen points of 1000 font units (`zoom.valueMeaning`): 1000 is actual
//! size. Positions are in the edited glyph's font units. The canvas's own wheel, pinch and middle-button pan move the
//! same view: `ViewState::canvas` in the window with panels, that of the place in the window with places
//! (`places::Place::view`), which lends it to the canvas for each pass.

use craft::behavior::CanvasView;
use craft::behavior::kurbo::Point;
use craft::ui::runtime::commands::CommandRef;
use glyphcraft_model::LayerSide;
use glyphcraft_window::tabs::TabAct;
use serde_json::Value;

use super::commands::{Module, UiCommand};
use crate::app::GlyphCraftApp;
use crate::places::shared::pan::{Aim, Move, Off};

pub const MODULE: Module = Module { commands: COMMANDS, run };

/// One zoom step: ×√2.
pub const ZOOM_STEP: f64 = std::f64::consts::SQRT_2;
/// The zoom range in screen points per font unit: zoom values 50 to 64000.
pub const ZOOM_RANGE: std::ops::RangeInclusive<f64> = 0.05..=64.0;
/// Farthest a view centre may lie from the origin, in font units.
pub const MAX_SCROLL: f64 = 10_000_000.0;

const fn command(
    id: &'static str,
    label: &'static str,
    menu: &'static [&'static str],
    shortcut: Option<&'static str>,
    params: &'static str,
) -> UiCommand {
    UiCommand { id, label, menu, shortcut, params }
}

const COMMANDS: &[UiCommand] = &[
    command(
        "view.zoomIn",
        "Zoom In",
        &["View"],
        Some("Cmd+Plus"),
        "{} zoom in by one step (×√2); in the window with places, in the place that has the keys",
    ),
    command(
        "view.zoomOut",
        "Zoom Out",
        &["View"],
        Some("Cmd+Minus"),
        "{} zoom out by one step (÷√2); in the window with places, in the place that has the keys",
    ),
    command(
        "view.zoomToActiveLayer",
        "Zoom to Active Layer",
        &["View"],
        Some("Cmd+0"),
        "{} fit the descender-to-ascender span of the edited glyph in the window; in the window with places, back to the usual view of the place that has the keys; in Edit the held letter fills the canvas, and once more goes back to the view before",
    ),
    command(
        "view.fitAllLines",
        "Fit All Lines",
        &["View"],
        Some("Cmd+Shift+0"),
        "{} show all lines of the canvas in Edit; elsewhere as view.zoomToActiveLayer",
    ),
    command("view.zoomToActualSize", "Zoom to Actual Size", &["View"], Some("Cmd+Alt+0"), "{} one font unit per screen point (zoom 1000)"),
    command(
        "view.setZoom",
        "Set Zoom",
        &[],
        None,
        "{size: number, center?: [x, y]} set the zoom value (screen points per 1000 units, 50 to 64000); `center` is the font point to show at the window's center; in the window with places, on the canvas of Edit, which must show, and as far as that zooms (5 to 6400 % of a line's size)",
    ),
    command(
        "view.zoomToRect",
        "Zoom to Rectangle",
        &[],
        None,
        "{rect: [x, y, width, height]} zoom and scroll so this rectangle in font units fills the window; in the window with places, the canvas of Edit, which must show an open glyph",
    ),
    command(
        "view.scrollTo",
        "Scroll Canvas",
        &[],
        None,
        "{x?: number, y?: number, dx?: number, dy?: number} show font point (x, y) at the window's center, then move the content by (dx, dy) screen points (right and down); in the window with places, on the canvas of Edit, which must show, and for (x, y) an open glyph",
    ),
];

/// The parameters of one command, with errors that name it.
struct Args<'a> {
    id: &'a str,
    params: &'a Value,
}

impl Args<'_> {
    fn err(&self, message: impl std::fmt::Display) -> String {
        format!("{}: {message}", self.id)
    }

    /// `on` when given (a boolean), else the opposite of `current`.
    fn toggle(&self, current: bool) -> Result<bool, String> {
        match self.params.get("on") {
            None | Some(Value::Null) => Ok(!current),
            Some(Value::Bool(on)) => Ok(*on),
            Some(_) => Err(self.err("`on` must be true or false")),
        }
    }

    fn number(&self, key: &str) -> Result<Option<f64>, String> {
        match self.params.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v.as_f64().filter(|n| n.is_finite()).map(Some).ok_or_else(|| self.err(format!("`{key}` must be a number"))),
        }
    }

    fn numbers<const N: usize>(&self, key: &str) -> Result<Option<[f64; N]>, String> {
        let Some(v) = self.params.get(key).filter(|v| !v.is_null()) else { return Ok(None) };
        let bad = || self.err(format!("`{key}` must be a list of {N} numbers"));
        let list = v.as_array().filter(|a| a.len() == N).ok_or_else(bad)?;
        let mut out = [0.0; N];
        for (slot, item) in out.iter_mut().zip(list) {
            *slot = item.as_f64().filter(|n| n.is_finite()).ok_or_else(bad)?;
        }
        Ok(Some(out))
    }
}

pub(crate) fn run(app: &mut GlyphCraftApp, command: &CommandRef) -> Result<(), String> {
    let args = Args { id: &command.id, params: &command.params };
    if command.id == "path.editBackground" {
        let on = args.toggle(app.view.edits_background())?;
        if on != app.view.edits_background() {
            app.tab(TabAct::Side(if on { LayerSide::Background } else { LayerSide::Foreground }));
        }
        return Ok(());
    }
    let what = asked(&args)?;
    match crate::places::frame::view(app, what) {
        // Zoom In and the others of the menu do nothing in a place without a view to zoom, or without a letter.
        Some(Err(Off::NoView | Off::NoLetter)) if !matches!(what, Move::To(_)) => return Ok(()),
        Some(done) => return done.map_err(|why| args.err(why)),
        None => {}
    }
    let glyph = app.models.canvas.glyph.as_ref().ok_or_else(|| args.err("no glyph is open in the canvas"))?;
    let (top, span, width) = (glyph.ascender, (glyph.descender, glyph.ascender), glyph.width);
    let margin = app.models.canvas_tokens.fit_margin;
    let view = &mut app.view.canvas;
    match what {
        Move::In => view.zoom = clamped(view.zoom * ZOOM_STEP),
        Move::Out => view.zoom = clamped(view.zoom / ZOOM_STEP),
        Move::Actual => view.zoom = 1.0,
        Move::Back | Move::All => fit(view, [0.0, span.0, width.max(1.0), span.1 - span.0], top, margin),
        Move::To(aim) => turn(view, aim, top, margin),
    }
    Ok(())
}

/// What a view command asks for, its numbers checked.
fn asked(args: &Args<'_>) -> Result<Move, String> {
    Ok(match args.id {
        "view.zoomIn" => Move::In,
        "view.zoomOut" => Move::Out,
        "view.zoomToActiveLayer" => Move::Back,
        "view.fitAllLines" => Move::All,
        "view.zoomToActualSize" => Move::Actual,
        "view.setZoom" => {
            let size = args.number("size")?.ok_or_else(|| args.err("`size` (screen points per 1000 units) is required"))?;
            if size <= 0.0 {
                return Err(args.err("`size` must be more than 0"));
            }
            Move::To(Aim::Zoom { zoom: clamped(size / 1000.0), center: args.numbers("center")? })
        }
        "view.zoomToRect" => {
            let rect = args.numbers::<4>("rect")?.ok_or_else(|| args.err("`rect` ([x, y, width, height]) is required"))?;
            let [_, _, width, height] = rect;
            if width <= 0.0 || height <= 0.0 {
                return Err(args.err("`rect` must have a width and a height of more than 0"));
            }
            Move::To(Aim::Rect(rect))
        }
        "view.scrollTo" => {
            let (x, y, dx, dy) = (args.number("x")?, args.number("y")?, args.number("dx")?, args.number("dy")?);
            if x.is_none() && y.is_none() && dx.is_none() && dy.is_none() {
                return Err(args.err("give `x` and `y`, or `dx` and `dy`"));
            }
            Move::To(Aim::Scroll { x, y, by: [dx.unwrap_or(0.0), dy.unwrap_or(0.0)] })
        }
        other => return Err(format!("no view command `{other}`")),
    })
}

/// Turns `view` to what `aim` asks for. `top`: the font y at the top of its document, where font point `(x, y)` is
/// `(x, top - y)` (`canvas::camera`). `margin`: the share that stays free on every side of a rectangle.
pub(crate) fn turn(view: &mut CanvasView, aim: Aim, top: f64, margin: f64) {
    match aim {
        Aim::Zoom { zoom, center } => {
            view.zoom = clamped(zoom);
            if let Some([x, y]) = center {
                view.center = Point::new(scroll_limit(x), scroll_limit(top - y));
            }
        }
        Aim::Rect(rect) => fit(view, rect, top, margin),
        Aim::Scroll { x, y, by: [dx, dy] } => {
            // Edit zooms out further than a zoom value can be set.
            let z = if view.zoom.is_finite() && view.zoom > 0.0 { view.zoom } else { 1.0 };
            let cx = x.unwrap_or(view.center.x) - dx / z;
            let cy = y.map_or(view.center.y, |y| top - y) - dy / z;
            view.center = Point::new(scroll_limit(cx), scroll_limit(cy));
        }
    }
}

fn clamped(zoom: f64) -> f64 {
    if zoom.is_finite() { zoom.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end()) } else { 1.0 }
}

fn scroll_limit(v: f64) -> f64 {
    v.clamp(-MAX_SCROLL, MAX_SCROLL)
}

/// Zooms and scrolls `view` so the font rectangle `[x, y, width, height]` fills its rect, `margin` (a share) free on
/// every side. A view never shown has no rect yet: it keeps its zoom and only centres the rectangle.
pub(crate) fn fit(view: &mut CanvasView, [x, y, w, h]: [f64; 4], top: f64, margin: f64) {
    let room = 1.0 - 2.0 * margin.clamp(0.0, 0.45);
    let (rw, rh) = (f64::from(view.rect.width()), f64::from(view.rect.height()));
    if rw.is_finite() && rh.is_finite() && rw > 0.0 && rh > 0.0 {
        view.zoom = clamped((rw * room / w).min(rh * room / h));
    }
    view.center = Point::new(scroll_limit(x + w / 2.0), scroll_limit(top - (y + h / 2.0)));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Also of a view that is zoomed out further than a zoom value can be set.
    #[test]
    fn a_distance_is_in_points_at_every_zoom() {
        for zoom in [0.002, 0.05, 1.0, 64.0] {
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
            let mut view = CanvasView::new(rect, Point::new(300.0, 400.0), zoom);
            let before = view.to_screen(Point::new(100.0, 200.0));
            turn(&mut view, Aim::Scroll { x: None, y: None, by: [30.0, -20.0] }, 800.0, 0.08);
            let by = view.to_screen(Point::new(100.0, 200.0)) - before;
            assert!((by - egui::vec2(30.0, -20.0)).length() < 0.1 && view.zoom == zoom, "{zoom}: {by:?}");
        }
    }
}
