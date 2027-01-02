//! 20.1.6 Layers: one tree of the masters of the open letter, their shapes and their drawings. `tree` says which rows there are,
//! `rows` draws them and reads the pointer, `act` carries out what a person did, `foot` holds the buttons, `editor` the fields.

pub(crate) mod act;
mod editor;
mod foot;
mod matching;
mod menus;
mod rows;
mod swatch;
mod tree;

use std::collections::HashMap;

use egui::ScrollArea;
use glyphcraft_kit::engine::cmd::layers_rows::{LayerRow, panel_rows};
use glyphcraft_kit::engine::model::{Font, Glyph, Layer};
use glyphcraft_kit::{Cx, Label, Part, Ui, size};
use glyphcraft_widgets::Asked;

use editor::Editor;
use tree::{Filter, Key, Place, Sort};

pub(crate) use act::{batch, color_steps, show_drawing};
pub(crate) use rows::attached_icon;
pub(crate) use tree::{attached_shown, shape_shown};

/// The letters whose open and closed rows are kept.
const REMEMBERED: usize = 1000;

#[derive(Default)]
pub struct Layers {
    /// The glyph the rest is about; another one starts afresh.
    glyph: String,
    /// The rows a person opened or closed, for each letter.
    touched: HashMap<String, HashMap<Key, bool>>,
    /// The row that was clicked last: what **−** deletes.
    picked: Option<Key>,
    /// The shape that was clicked last, from which ⇧ selects.
    lead: Option<(Place, usize)>,
    editor: Option<Editor>,
    /// The frame in which the form at the foot was entered.
    entered: Option<u64>,
    filter: Filter,
    held: Option<rows::Held>,
    sweep: Option<rows::Sweep>,
    /// The shapes that were selected when the panel was drawn last, to find a selection made on the canvas.
    seen: Option<(Place, Vec<usize>)>,
    /// The panel itself selected something: its rows stay where they are.
    own: bool,
    matching: Asked,
    /// Why the shape of the selected row doesn't match the other masters.
    reason: Option<String>,
    /// How high the foot was when it was drawn last.
    foot: f32,
}

/// The glyph in hand, with what the rows need of it.
struct Here<'a> {
    font: &'a Font,
    glyph: &'a Glyph,
    rows: Vec<LayerRow>,
    /// The id of the master in hand.
    master: &'a str,
    /// The id of the layer of the drawing one works in: the master's, or the one opened under it.
    open: &'a str,
    /// The background of that drawing is worked on.
    background: bool,
    /// The mask of the picture there is worked on.
    mask: bool,
    /// The other shapes, while one path is open alone.
    alone: Option<std::collections::HashSet<glyphcraft_tools::ShapeId>>,
}

impl<'a> Here<'a> {
    fn of(cx: &Cx<'a>) -> Option<Here<'a>> {
        let font = cx.font()?;
        let glyph = font.glyph(cx.letter()?)?;
        let rows = panel_rows(font, std::slice::from_ref(&glyph.name));
        let alone = cx.tab().and_then(|tab| tab.alone()).map(|alone| alone.others.clone());
        Some(Here {
            font,
            glyph,
            rows,
            master: cx.master()?,
            open: cx.layer()?,
            background: !cx.side().of_image().is_outline(),
            mask: cx.in_mask(),
            alone,
        })
    }

    fn layer(&self, id: &str) -> Option<&'a Layer> {
        self.glyph.layers.iter().find(|layer| layer.id == id)
    }

    fn row(&self, id: &str) -> Option<&LayerRow> {
        self.rows.iter().find(|row| row.id == id)
    }

    /// The side of the drawing one works on.
    fn place(&self) -> Place {
        Place { layer: self.open.to_owned(), background: self.background, mask: self.mask }
    }

    /// What a drawing is for; `None` for a master's own.
    fn sort(&self, layer: &Layer) -> Option<Sort> {
        let attrs = &layer.info.attrs;
        Some(if layer.is_master_layer() {
            return None;
        } else if !attrs.coordinates.is_empty() {
            Sort::Between
        } else if !attrs.axis_rules.is_empty() {
            Sort::Alternate
        } else if !attrs.smart_poles.is_empty() {
            Sort::Axis
        } else if layer.is_background_layer() {
            Sort::Background
        } else if self.row(&layer.id).is_some_and(|row| row.color.is_some()) {
            Sort::Color
        } else {
            Sort::Version
        })
    }

    fn drawings<'s>(&'s self, sort: Sort) -> impl Iterator<Item = &'a Layer> + use<'a, 's> {
        self.glyph.layers.iter().filter(move |layer| self.sort(layer) == Some(sort))
    }

    /// Whether the drawing one works in belongs to the normal shape and not to an alternate one.
    fn set_is_normal(&self) -> bool {
        self.layer(self.open).is_none_or(|layer| layer.is_master_layer() || layer.info.attrs.axis_rules.is_empty())
    }

    fn name_of(&self, layer: &Layer) -> Label<'static> {
        tree::drawing_name(self.row(&layer.id), layer)
    }

    /// The end of a component's axis that a drawing is for, such as `Width 100`.
    fn end_of(&self, layer: &Layer) -> Option<String> {
        let ends = layer.info.attrs.smart_poles.iter().filter_map(|pole| {
            let axis = self.glyph.info.parts.iter().find(|part| part.name == pole.property)?;
            Some(format!("{} {}", axis.name, if pole.top { axis.top_value } else { axis.bottom_value }))
        });
        Some(ends.collect::<Vec<_>>().join(", ")).filter(|ends| !ends.is_empty())
    }
}

impl Layers {
    /// An adjustment is selected here, in a menu on the canvas, and let go by a click on the canvas: **−** deletes the one that is
    /// marked. While a mask is open it is about the mask.
    fn follow_adjustment(&mut self, cx: &Cx<'_>, here: &Here<'_>) {
        let now = cx.stand.adjustment.as_ref().filter(|one| one.of.glyph == here.glyph.name).and_then(|one| {
            let place = Place { background: one.of.background, ..Place::front(&one.of.layer) };
            let image = here.layer(&place.layer)?.image_on(place.side())?;
            here.font.scan_of(image)?.adjustment(one.id)?;
            (place == here.place()).then_some(Key::Adjustment(place, one.id))
        });
        if now.is_some() {
            self.picked = now;
            return;
        }
        if cx.stand.adjustment.is_some() {
            cx.desk(|_, stand| stand.adjustment = None);
        }
        if here.mask || matches!(self.picked, Some(Key::Adjustment(..))) {
            self.picked = None;
        }
    }
}

impl Part for Layers {
    fn show(&mut self, ui: &mut Ui, cx: &Cx<'_>) {
        let here = Here::of(cx);
        let name = here.as_ref().map_or("", |here| here.glyph.name.as_str());
        if self.glyph != name {
            self.glyph = name.to_owned();
            (self.picked, self.lead, self.editor, self.held, self.sweep, self.seen) = (None, None, None, None, None, None);
            self.entered = None;
        }
        if self.touched.len() > REMEMBERED {
            self.touched.clear();
        }
        if let Some(here) = &here {
            self.follow_adjustment(cx, here);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        let foot = self.foot.max(size::foot());
        let room = (ui.available_height() - foot).max(size::row(rows::ROW));
        ScrollArea::vertical().auto_shrink(false).max_height(room).min_scrolled_height(size::row(rows::ROW)).show(ui, |ui| match &here {
            Some(here) => rows::show(self, ui, cx, here),
            None => rows::masters_only(ui, cx),
        });
        let top = ui.cursor().top();
        foot::show(self, ui, cx, here.as_ref());
        let height = ui.cursor().top() - top;
        if (height - self.foot).abs() > 0.5 {
            self.foot = height;
            ui.ctx().request_repaint();
        }
    }
}
