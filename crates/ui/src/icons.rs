//! The icons of the app: the SVG set of [`set`], registered with craft, named by [`id`] in craft's controls, shown by
//! [`button`], and painted by [`paint`] where a place lays out its own row.
//!
//! The set is drawn on a grid of 16 units. An icon shows at craft's `size.icon.md`: 16 points in the interface size
//! Compact, where its edges land on whole pixels at 1x and 2x, and 18 in Comfortable. The tool rail shows icons in a box
//! of `size.icon.lg`, 20 and 22 points; [`boxed`] is the same drawing with a margin around it.

mod set;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

use craft::behavior::IconId;
use craft::ui::buttons::IconButton;
use craft::ui::contract::Props as _;
use craft::ui::primitives::{AppIcons, IconSpec, paint_icon, register_app_icons};
use craft::ui::runtime::env::{Direction, Env};
use craft::ui::style::{DataColor, GlyphRole};
use egui::{Color32, Painter, Pos2, Rect, Vec2, pos2};

use set::ICONS;

/// What each name's id starts with, which keeps the set apart from craft's own icons.
const PREFIX: &str = "gc-";
const BOXED_PREFIX: &str = "gc-boxed-";
const TURNED_PREFIX: &str = "gc-turned-";

/// The icons that point along the way one reads, or show the window or lines of text: from the right they are drawn the
/// other way around (docs/decisions/0011-interface-languages.md, "From the right").
const TURN: &[&str] = &[
    "becomes",
    "beside",
    "chevron-right",
    "line-add",
    "open-glyph",
    "pane-left",
    "pane-right",
    "setup",
    "sort",
    "view-lines",
    "view-list",
    "view-table",
];

/// The grid every document of the set is drawn on, and the same grid with a margin for the box of the tool rail.
const GRID: &str = "viewBox=\"0 0 16 16\"";
const BOXED_GRID: &str = "viewBox=\"-2 -2 20 20\"";

static SET: AppIcons = AppIcons::new("glyphcraft", None, ICONS);

/// The ids of a name: the drawing, the drawing in its box, and the drawing turned around where it is one of [`TURN`].
struct Ids {
    plain: &'static str,
    boxed: &'static str,
    turned: Option<&'static str>,
}

/// The document `text` of the set with its drawing the other way around.
fn turned_around(text: &str) -> Option<String> {
    let (head, rest) = text.split_once('>')?;
    let drawing = rest.trim_end().strip_suffix("</svg>")?;
    Some(format!("{head}><g transform=\"matrix(-1 0 0 1 16 0)\">{drawing}</g></svg>"))
}

/// The ids by name. The first call registers the set with craft; it is built once and kept for the life of the program.
fn ids() -> &'static HashMap<&'static str, Ids> {
    static IDS: OnceLock<HashMap<&'static str, Ids>> = OnceLock::new();
    IDS.get_or_init(|| {
        let mut ids = HashMap::with_capacity(ICONS.len());
        let mut boxes: Vec<(&'static str, &'static [u8])> = Vec::with_capacity(ICONS.len());
        let mut turns: Vec<(&'static str, &'static [u8])> = Vec::with_capacity(TURN.len());
        for &(plain, svg) in ICONS {
            let (Some(name), Ok(text)) = (plain.strip_prefix(PREFIX), std::str::from_utf8(svg)) else { continue };
            let boxed: &'static str = Box::leak(format!("{BOXED_PREFIX}{name}").into_boxed_str());
            let document: &'static [u8] = Box::leak(text.replacen(GRID, BOXED_GRID, 1).into_bytes().into_boxed_slice());
            boxes.push((boxed, document));
            let turned = TURN.contains(&name).then(|| turned_around(text)).flatten().map(|text| {
                let id: &'static str = Box::leak(format!("{TURNED_PREFIX}{name}").into_boxed_str());
                turns.push((id, Box::leak(text.into_bytes().into_boxed_slice())));
                id
            });
            ids.insert(name, Ids { plain, boxed, turned });
        }
        register_app_icons(&SET);
        register_app_icons(Box::leak(Box::new(AppIcons::new("glyphcraft-boxed", None, Box::leak(boxes.into_boxed_slice())))));
        register_app_icons(Box::leak(Box::new(AppIcons::new("glyphcraft-turned", None, Box::leak(turns.into_boxed_slice())))));
        ids
    })
}

/// Registers the set with craft, for what names an icon of it without asking here (`craft_ext::ui::menu::danger_icon`).
pub fn register() {
    ids();
}

/// The id of the icon `name`, for craft's controls. A name the set lacks gets an id no icon has, which fails a test.
pub fn id(name: &str) -> IconId {
    let known = ids().get(name).map(|ids| ids.plain);
    #[cfg(test)]
    assert!(known.is_some(), "no icon {name:?} in assets/icons");
    known.map_or_else(|| IconId::from(Cow::Owned(format!("{PREFIX}{name}"))), IconId::new)
}

/// [`id`] for the window as it reads: turned around from the right where the icon is one of [`TURN`].
pub fn id_as_read(name: &str) -> IconId {
    let turned = ids().get(name).and_then(|ids| ids.turned).filter(|_| crate::places::kit::way::from_right());
    turned.map_or_else(|| id(name), IconId::new)
}

/// The id of the icon `name` in the box of the tool rail.
fn boxed(name: &'static str) -> &'static str {
    ids().get(name).map_or(name, |ids| ids.boxed)
}

/// [`id`] of the icon in a box of 20 points, for craft's controls that fill their place with a drawing.
pub fn boxed_id(name: &'static str) -> IconId {
    IconId::new(boxed(name))
}

/// An icon button that shows the icon `name` at `size.icon.md`.
pub fn button(name: &str) -> IconButton<'static> {
    IconButton::new(id(name)).glyphs(GlyphRole::Tool)
}

/// Paints the icon `name` around `centre` in `colour`, `side` points high.
pub fn paint(painter: &Painter, centre: Pos2, name: &str, side: f32, colour: Color32) {
    let square = on_pixels(centre, side, painter.ctx().pixels_per_point());
    let env = Env::of_root(painter.ctx());
    paint_icon(painter, &env.tokens, Direction::Ltr, square, &IconSpec::svg(id_as_read(name)).data_color(DataColor::new(colour)));
}

/// The square of `side` points around `centre`, moved by less than a pixel so that it covers whole pixels: craft fits a
/// drawing into the whole pixels of its square, and one that starts between two pixels loses a row and a column.
fn on_pixels(centre: Pos2, side: f32, pixels: f32) -> Rect {
    let side = (side * pixels).round().max(1.0) / pixels;
    let corner = centre - Vec2::splat(side / 2.0);
    Rect::from_min_size(pos2((corner.x * pixels).round() / pixels, (corner.y * pixels).round() / pixels), Vec2::splat(side))
}

/// The id of the icon of the tool `id` (`glyphcraft_tools::TOOLS`), which the rail shows from the tool's command
/// (`CommandDef::with_icon`).
pub fn for_tool(id: &str) -> &'static str {
    boxed(match id {
        "select" => "tool-selection",
        "lasso" => "tool-lasso",
        "selectAllLayers" => "tool-select-weights",
        "convert" => "tool-convert",
        "hint" => "tool-hint",
        "draw" => "tool-pen",
        "pencil" => "tool-pencil",
        "pixel" => "tool-pixel",
        "rectangle" => "tool-rect",
        "ellipse" => "tool-ellipse",
        "text" => "tool-type",
        "hand" => "tool-hand",
        "zoom" => "tool-zoom",
        "erase" => "tool-erase",
        "knife" => "tool-knife",
        "rotate" => "tool-rotate",
        "scale" => "tool-scale",
        "measurement" => "tool-measure",
        "thickness" => "stems",
        "magnet" => "tool-magnet",
        "rapid" => "tool-rapid",
        "spiro" => "tool-spiro",
        "trueTypeInstructor" => "tool-hint",
        "higherOrderInterpolation" => "tool-hoi",
        "annotationSelect" => "note-select",
        "annotationText" => "tool-note",
        "annotationArrow" => "note-arrow",
        "annotationCircle" => "note-circle",
        "annotationPlus" => "plus",
        "annotationMinus" => "minus",
        _ => "more",
    })
}

#[cfg(test)]
mod tests {
    use craft::ui::primitives::has_icon;

    use super::*;

    /// Craft reads a document at its first use and only logs one it refuses, which then draws nothing.
    #[test]
    fn every_icon_can_be_drawn() {
        assert_eq!(ids().len(), ICONS.len(), "a name twice, or one without the prefix");
        for (name, ids) in ids() {
            assert!(has_icon(&IconId::new(ids.plain)), "{name}");
            assert!(has_icon(&IconId::new(ids.boxed)), "{name} in its box");
            assert_eq!(ids.turned.is_some(), TURN.contains(name), "{name}");
            assert!(ids.turned.is_none_or(|turned| has_icon(&IconId::new(turned))), "{name} the other way around");
        }
        assert!(TURN.iter().all(|name| ids().contains_key(name)));
        for (id, svg) in ICONS {
            assert!(std::str::from_utf8(svg).is_ok_and(|text| text.contains(GRID)), "{id} is not on the grid of 16");
        }
    }

    #[test]
    fn every_tool_has_an_icon_of_its_own() {
        let mut seen = std::collections::HashSet::new();
        for tool in glyphcraft_tools::tool::TOOLS {
            let icon = for_tool(tool.id);
            assert!(has_icon(&IconId::new(icon)), "{}: {icon}", tool.id);
            assert!(icon != boxed("more"), "{} has no icon", tool.id);
            // One button of the rail stands for both kinds of hints.
            if tool.id == "trueTypeInstructor" {
                continue;
            }
            assert!(seen.insert(icon), "{}: {icon} is another tool's", tool.id);
        }
    }

    #[test]
    fn an_icon_covers_whole_pixels_wherever_it_stands() {
        let whole = |v: f32| (v - v.round()).abs() < 1e-3;
        for pixels in [1.0, 1.25, 1.5, 2.0] {
            for centre in [pos2(20.0, 22.0), pos2(20.5, 22.25), pos2(7.3, 9.9)] {
                for side in [16.0, 18.0] {
                    let square = on_pixels(centre, side, pixels);
                    assert!([square.min.x, square.min.y, square.width()].into_iter().all(|v| whole(v * pixels)), "{centre:?} at {pixels}");
                    assert!((square.center() - centre).length() * pixels <= 1.5, "{centre:?} at {pixels}: {square:?}");
                }
            }
        }
    }
}
