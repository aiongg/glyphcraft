//! Turning layers into colour layers from the Layers panel, and the image of an iColor or svg layer.
//!
//! | Control | Command |
//! |---|---|
//! | Colour Layer: Color, Color Palette, iColor, svg, on the selected rows that are no master layers | `layer.convertToColor`, `layer.convertToColorPalette`, `layer.convertToIColor`, `layer.convertToSvg` |
//! | Colour Layer, or the menu of an iColor or svg row: Choose Image… | `layer.setIColorImage`, `layer.setSvgImage`, whose file the app asks for (`app::files::PICKED`) |
//! | Colour Layer: Edit Palettes… | `colorPalette.edit` |
//! | Colour Layer: Show Attributes | `window.togglePanel` with `show` |
//!
//! The row menu offers the four kinds too, from the commands' own context.

use craft::ui::buttons::Button;
use craft::ui::contract::{Entry, Props as _, Show as _, Trigger};
use craft::ui::menu::Menu;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::{Env, Label};
use egui::Ui;
pub use glyphcraft_engine::cmd::layers_menu::COLOR_KINDS as KINDS;
use serde_json::json;

use super::{LayersWords, on_each};
use crate::app::Msg;
use crate::app::models::layers::{ColorEntry, LayerRow, LayersModel};
use crate::shell::dock::PanelId;

/// The menu value of Choose Image….
pub const CHOOSE_IMAGE: &str = "chooseImage";
/// The menu value of Edit Palettes….
const EDIT_PALETTES: &str = "editPalettes";
/// The menu value of Show Attributes.
const ATTRIBUTES: &str = "attributes";

craft::ui::words! {
    /// The words of the Colour Layer menu.
    pub struct ColorWords {
        /// The button and its menu.
        color_layer: "glyphcraftLayers.colorLayer" = "Colour Layer";
        /// Why the button is off.
        pick_backup: "glyphcraftLayers.pickBackup" = "Select a layer that is not a master layer: New Backup Layer adds one";
        full: "glyphcraftLayers.fullColor" = "Color";
        full_what: "glyphcraftLayers.fullColorWhat" = "Each path has its own fill, stroke or gradient";
        palette: "glyphcraftLayers.colorPalette" = "Color Palette";
        palette_what: "glyphcraftLayers.colorPaletteWhat" = "The whole layer has one colour of the font's palettes";
        icolor: "glyphcraftLayers.iColor" = "iColor";
        icolor_what: "glyphcraftLayers.iColorWhat" = "A PNG, JPEG or TIFF picture for one pixel size";
        svg: "glyphcraftLayers.svg" = "svg";
        svg_what: "glyphcraftLayers.svgWhat" = "The artwork of an SVG file";
        choose_image: "glyphcraftLayers.chooseImage" = "Choose Image…";
        attributes: "glyphcraftLayers.showAttributes" = "Show Attributes";
        attributes_what: "glyphcraftLayers.showAttributesWhat" = "The panel that sets the fill, stroke and gradient of selected paths";
        /// Why Choose Image is off.
        no_image_layer: "glyphcraftLayers.noImageLayer" = "Select one iColor or svg layer";
    }
}

/// The command that turns a layer into a layer of `row`'s colour kind; `None` for a layer without one.
fn kind_of(row: &LayerRow) -> Option<&'static str> {
    Some(match row.color.as_ref()? {
        ColorEntry::Full { .. } => "layer.convertToColor",
        ColorEntry::Palette { .. } => "layer.convertToColorPalette",
        ColorEntry::IColor { .. } => "layer.convertToIColor",
        ColorEntry::Svg { .. } => "layer.convertToSvg",
    })
}

/// The command that sets the image of `row`; `None` for a row that holds no image of its own.
fn image_command(row: &LayerRow) -> Option<&'static str> {
    match row.color.as_ref()? {
        ColorEntry::IColor { .. } => Some("layer.setIColorImage"),
        ColorEntry::Svg { .. } => Some("layer.setSvgImage"),
        ColorEntry::Full { .. } | ColorEntry::Palette { .. } => None,
    }
}

/// `command`, one of [`KINDS`], on those of `rows` that are no master layers.
pub fn convert(model: &LayersModel, rows: &[&LayerRow], command: &str) -> Option<Msg> {
    let layers: Vec<&LayerRow> = rows.iter().copied().filter(|r| !r.is_master()).collect();
    on_each(model, &layers, command, &json!({}))
}

/// Choose Image… for the menu of `row`; `None` when the row is no iColor or svg layer. An image belongs to one glyph.
pub fn image_entry(model: &LayersModel, row: &LayerRow, words: &ColorWords, layers: &LayersWords) -> Option<Entry<String>> {
    image_command(row)?;
    let entry = Entry::new(CHOOSE_IMAGE.to_string(), words.choose_image.clone());
    Some(if model.glyphs.len() == 1 { entry } else { entry.disabled_reason(layers.one_glyph.clone()) })
}

/// Sets the image of `row` in the panel's one glyph; without a path the app asks for the file.
pub fn choose_image(model: &LayersModel, row: &LayerRow) -> Option<Msg> {
    let [glyph] = model.glyphs.as_slice() else { return None };
    Some(Msg::run(image_command(row)?, json!({ "glyph": glyph, "layer": row.id })))
}

/// The Colour Layer button and its menu, on the `selected` rows.
pub fn button(ui: &mut Ui, model: &LayersModel, selected: &[&LayerRow], layers: &LayersWords, sent: &mut Vec<Msg>) {
    let words = Env::of(ui).words::<ColorWords>();
    let usable = selected.iter().any(|r| !r.is_master());
    let mut button = Button::new(words.color_layer.clone()).enabled(usable);
    if !usable {
        button = button.tooltip(words.pick_backup.clone());
    }
    let button = button.show(ui);
    if !usable {
        return;
    }
    let one = match selected {
        [row] => Some(*row),
        _ => None,
    };
    let current = one.and_then(kind_of);
    let kind = |id: &'static str, label: &Label, what: &Label| Entry::new(id, label.clone()).description(what.clone()).checked(current == Some(id));
    let image = Entry::new(CHOOSE_IMAGE, words.choose_image.clone());
    let image = match one.and_then(image_command) {
        None => image.disabled_reason(words.no_image_layer.clone()),
        Some(_) if model.glyphs.len() != 1 => image.disabled_reason(layers.one_glyph.clone()),
        Some(_) => image,
    };
    let entries: Vec<Entry<&'static str>> = vec![
        kind("layer.convertToColor", &words.full, &words.full_what),
        kind("layer.convertToColorPalette", &words.palette, &words.palette_what),
        kind("layer.convertToIColor", &words.icolor, &words.icolor_what),
        kind("layer.convertToSvg", &words.svg, &words.svg_what),
        Entry::separator(),
        image,
        Entry::new(EDIT_PALETTES, layers.edit_palettes.clone()),
        Entry::new(ATTRIBUTES, words.attributes.clone()).description(words.attributes_what.clone()),
    ];
    let menu = Menu::new(words.color_layer.clone()).id_salt("glyphcraftLayers.colorLayer").opened_by(&button.response, Trigger::Click);
    match menu.pick(ui, &entries).picked {
        Some(CHOOSE_IMAGE) => sent.extend(one.and_then(|row| choose_image(model, row))),
        Some(EDIT_PALETTES) => sent.push(Msg::Shell(CommandRef::new("colorPalette.edit"))),
        Some(ATTRIBUTES) => {
            let show = json!({ "panel": PanelId::Attributes.id(), "show": true });
            sent.push(Msg::Shell(CommandRef::with_params("window.togglePanel", show)));
        }
        Some(id) if current != Some(id) => sent.extend(convert(model, selected, id)),
        _ => {}
    }
}
