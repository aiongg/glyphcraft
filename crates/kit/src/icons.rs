//! The icons of the app: the SVG set of [`set`], registered with craft, named by [`id`] in craft's controls and painted by
//! [`paint`] where a part lays out its own row. The set is drawn on a grid of 16 units (`assets/icons`).

mod set;

use std::collections::HashMap;
use std::sync::OnceLock;

use craft::behavior::IconId;
use craft::ui::primitives::{AppIcons, IconSpec, paint_icon, register_app_icons};
use craft::ui::runtime::env::{Direction, Env};
use craft::ui::style::DataColor;
use egui::{Color32, Painter, Pos2, Rect, Vec2, pos2};
use glyphcraft_state::Tool;

use set::ICONS;

use crate::way::from_right;

/// What each name's id starts with, which keeps the set apart from craft's own icons.
const PREFIX: &str = "gc-";
const BOXED_PREFIX: &str = "gc-boxed-";
const TURNED_PREFIX: &str = "gc-turned-";

/// The icons that point to what comes next or back to what came before: they point the other way in a window that reads from the right.
const TURNS: [&str; 3] = ["chevron-right", "becomes", "move-left"];

/// The grid every document of the set is drawn on, and the same grid with a margin for the box of the row of tools.
const GRID: &str = "viewBox=\"0 0 16 16\"";
const BOXED_GRID: &str = "viewBox=\"-2 -2 20 20\"";

static SET: AppIcons = AppIcons::new("glyphcraft", None, ICONS);

/// The ids of a name: the drawing, the drawing in its box, and the drawing in a window that reads from the right.
struct Ids {
    plain: &'static str,
    boxed: &'static str,
    turned: &'static str,
}

/// The ids by name. The first call registers the set with craft; it is built once and kept for the life of the program.
fn ids() -> &'static HashMap<&'static str, Ids> {
    static IDS: OnceLock<HashMap<&'static str, Ids>> = OnceLock::new();
    IDS.get_or_init(|| {
        let mut ids = HashMap::with_capacity(ICONS.len());
        let mut boxes: Vec<(&'static str, &'static [u8])> = Vec::with_capacity(ICONS.len() + TURNS.len());
        for &(plain, svg) in ICONS {
            let (Some(name), Ok(text)) = (plain.strip_prefix(PREFIX), std::str::from_utf8(svg)) else { continue };
            let boxed: &'static str = Box::leak(format!("{BOXED_PREFIX}{name}").into_boxed_str());
            boxes.push((boxed, Box::leak(text.replacen(GRID, BOXED_GRID, 1).into_bytes().into_boxed_slice())));
            let mut turned = plain;
            if let Some((head, lines)) = text.split_once('>').filter(|_| TURNS.contains(&name)) {
                turned = Box::leak(format!("{TURNED_PREFIX}{name}").into_boxed_str());
                let lines = lines.replace("</svg>", "</g></svg>");
                boxes.push((turned, Box::leak(format!("{head}><g transform=\"matrix(-1 0 0 1 16 0)\">{lines}").into_bytes().into_boxed_slice())));
            }
            ids.insert(name, Ids { plain, boxed, turned });
        }
        register_app_icons(&SET);
        register_app_icons(Box::leak(Box::new(AppIcons::new("glyphcraft-boxed", None, Box::leak(boxes.into_boxed_slice())))));
        ids
    })
}

/// The id of the icon `name` (`assets/icons/<name>.svg`), for craft's controls.
pub fn id(name: &str) -> IconId {
    IconId::new(ids().get(name).map_or("", |ids| if from_right() { ids.turned } else { ids.plain }))
}

/// Paints the icon `name` around `centre` in `colour`, `side` points high.
pub fn paint(painter: &Painter, centre: Pos2, name: &str, side: f32, colour: Color32) {
    let square = on_pixels(centre, side, painter.ctx().pixels_per_point());
    let env = Env::of_root(painter.ctx());
    paint_icon(painter, &env.tokens, Direction::Ltr, square, &IconSpec::svg(id(name)).data_color(DataColor::new(colour)));
}

/// The square of `side` points around `centre`, moved by less than a pixel so that it covers whole pixels: craft fits a
/// drawing into the whole pixels of its square, and one that starts between two pixels loses a row and a column.
pub(crate) fn on_pixels(centre: Pos2, side: f32, pixels: f32) -> Rect {
    let side = (side * pixels).round().max(1.0) / pixels;
    let corner = centre - Vec2::splat(side / 2.0);
    Rect::from_min_size(pos2((corner.x * pixels).round() / pixels, (corner.y * pixels).round() / pixels), Vec2::splat(side))
}

/// The id of a tool's icon, in the box of the row of tools.
pub fn of_tool(tool: Tool) -> IconId {
    let name = match tool {
        Tool::Select => "tool-selection",
        Tool::Lasso => "tool-lasso",
        Tool::Pen => "tool-pen",
        Tool::Pencil => "tool-pencil",
        Tool::Rectangle => "tool-rect",
        Tool::Ellipse => "tool-ellipse",
        Tool::Knife => "tool-knife",
        Tool::Rotate => "tool-rotate",
        Tool::Scale => "tool-scale",
        Tool::Text => "tool-type",
        Tool::Measure => "tool-measure",
        Tool::Note => "tool-note",
        Tool::Hand => "tool-hand",
        Tool::Zoom => "tool-zoom",
    };
    IconId::new(ids().get(name).map_or("", |ids| ids.boxed))
}
