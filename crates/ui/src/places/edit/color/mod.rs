//! Colors in Edit: the color layer one draws on, the colors of the palettes where they are used, and letters painted in
//! them.
//!
//! | Module | Holds |
//! |---|---|
//! | [`paint`] | the color drawings of letters, kept while they stay the same |
//! | [`popover`] | the colors one chooses from and the picker, at the swatch that was pressed |
//! | [`fill`] | fill and stroke of the shapes on a full-color layer |
//! | [`files`] | layers that show an SVG file or a picture |
//! | [`place`] | where that file stands in the letter, and its size |
//! | [`lead`] | the ways to color from the right click, Properties and Search |
//!
//! A color layer stands in every weight, or the font does not build. So adding, removing, moving and recoloring one goes to
//! the layers at its place in every weight that has the same ones ([`Here::kin`]); [`gaps`] names the weights that
//! lack some. Pictures from files do not blend, so a weight may lack them.
//!
//! Which layer one draws on is what the window's canvas shows ([`Here::shown`]). It ends with the letter and the weight.

mod files;
mod fill;
mod lead;
pub mod paint;
mod place;
pub mod popover;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use craft::ui::contract::Entry;
use craft::ui::runtime::commands::CommandRef;
use craft::ui::runtime::env::Env;
use egui::{Color32, Painter, Response, Stroke, StrokeKind, Ui, vec2};
use glyphcraft_engine::color::layers::{self as kinds, ColorLayerKind};
use glyphcraft_engine::color::palette::{self, COLOR_PALETTES_PARAM, FOREGROUND_INDEX, PaletteInfo};
use glyphcraft_engine::color::{Palettes, Rgba};
use glyphcraft_model::{Color, Font, Glyph, Layer, Master, PaletteEntry, Shape, ShapeAttrs};
use serde_json::{Value, json};

use self::files::Asked;
use self::lead::Carry;
pub use self::lead::Lead;
use self::paint::{Art, Letters, Setting};
use self::popover::Pick;
use super::layers::{batch, step};
use crate::canvas::camera::Camera;
use crate::canvas::color::{ColorArt, paint as canvas_paint, swatch};
use crate::places::PlaceCx;
use crate::places::kit::panel::follow;
use crate::places::kit::{self, Icon};
use crate::places::shared::weights::Weight;
use crate::places::tokens::{Look, gap, size};
use crate::shell::masters;

craft::ui::words! {
    /// The words of colors in Edit.
    pub struct ColorWords {
        colors: "glyphcraftEditColor.colors" = "Color layers";
        add: "glyphcraftEditColor.add" = "Add color layer";
        add_full: "glyphcraftEditColor.addFull" = "Add full color";
        add_svg: "glyphcraftEditColor.addSvg" = "Add SVG…";
        add_picture: "glyphcraftEditColor.addPicture" = "Add picture…";
        new_layer: "glyphcraftEditColor.newLayer" = "New layer";
        /// The place of a file's picture, from the origin of the letter, and its size.
        file_x: "glyphcraftEditColor.fileX" = "X";
        file_y: "glyphcraftEditColor.fileY" = "Y";
        file_width: "glyphcraftEditColor.fileWidth" = "W";
        file_height: "glyphcraftEditColor.fileHeight" = "H";
        choose_file: "glyphcraftEditColor.chooseFile" = "Choose file";
        no_file: "glyphcraftEditColor.noFile" = "No file";
        /// The kinds of files, in the file window.
        svg_files: "glyphcraftEditColor.svgFiles" = "SVG";
        pictures: "glyphcraftEditColor.pictures" = "Pictures";
        picture_size: "glyphcraftEditColor.pictureSize" = "Picture size";
        pixels: "glyphcraftEditColor.pixels" = "px";
        no_window: "glyphcraftEditColor.noWindow" = "No file window here";
        remove: "glyphcraftEditColor.remove" = "Remove color layer";
        move_layer: "glyphcraftEditColor.moveLayer" = "Move color layer";
        add_missing: "glyphcraftEditColor.addMissing" = "Add missing layers";
        /// What one draws on: the letter's black drawing, or one of its color layers.
        drawn_on: "glyphcraftEditColor.drawnOn" = "Drawing on";
        drawing: "glyphcraftEditColor.drawing" = "Black drawing";
        layer: "glyphcraftEditColor.layer" = "Color {number}";
        text_color: "glyphcraftEditColor.textColor" = "Text color";
        full_color: "glyphcraftEditColor.fullColor" = "Full color";
        picture: "glyphcraftEditColor.picture" = "Picture {size}";
        svg: "glyphcraftEditColor.svg" = "SVG";
        layer_color: "glyphcraftEditColor.layerColor" = "Layer color";
        palette_color: "glyphcraftEditColor.paletteColor" = "Palette color {number}";
        new_color: "glyphcraftEditColor.newColor" = "New color";
        /// Beside the number of layers that change with a color.
        own_color: "glyphcraftEditColor.ownColor" = "Own color";
        change_color: "glyphcraftEditColor.changeColor" = "Change color";
        palette: "glyphcraftEditColor.palette" = "Palette {number}";
        copy_palette: "glyphcraftEditColor.copyPalette" = "Copy palette";
        dark_palette: "glyphcraftEditColor.darkPalette" = "Add dark palette";
        remove_palette: "glyphcraftEditColor.removePalette" = "Remove palette";
        fill: "glyphcraftEditColor.fill" = "Fill";
        fill_color: "glyphcraftEditColor.fillColor" = "Fill color";
        none: "glyphcraftEditColor.none" = "None";
        fill_kind: "glyphcraftEditColor.fillKind" = "Kind of fill";
        solid: "glyphcraftEditColor.solid" = "Solid";
        linear: "glyphcraftEditColor.linear" = "Linear";
        round: "glyphcraftEditColor.round" = "Round";
        conic: "glyphcraftEditColor.conic" = "Conic";
        /// Gives the selected shapes of a black drawing a color.
        color_shape: "glyphcraftEditColor.colorShape" = "Color shape";
        /// Adds the first color layer of a letter.
        color_letter: "glyphcraftEditColor.colorLetter" = "Color this glyph";
        stops: "glyphcraftEditColor.stops" = "Gradient colors";
        stroke: "glyphcraftEditColor.stroke" = "Stroke";
        stroke_color: "glyphcraftEditColor.strokeColor" = "Stroke color";
        stroke_width: "glyphcraftEditColor.strokeWidth" = "Stroke width";
        stroke_place: "glyphcraftEditColor.strokePlace" = "Stroke place";
        center: "glyphcraftEditColor.center" = "Center";
        inside: "glyphcraftEditColor.inside" = "Inside";
        outside: "glyphcraftEditColor.outside" = "Outside";
        no_number: "glyphcraftEditColor.noNumber" = "Not a number";
    }
}

/// How many passes an added color layer has to come.
const WAIT: u8 = 30;
/// Most palettes shown, and the colors shown of each.
const PALETTES: usize = 24;
const STRIP: usize = 6;
/// How much of the colors shows under the black drawing one works on.
const UNDER: f32 = 0.35;
/// The width of choosing what one draws on.
const CHOICE: f32 = 130.0;

/// What a layer or a shape is painted in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Text,
    /// A row of the palettes.
    Row(u16),
    /// A color of its own, which no palette has.
    Own(Rgba),
}

impl Paint {
    /// What a palette layer paints in; `None` for the other kinds.
    pub fn of_layer(kind: &ColorLayerKind) -> Option<Paint> {
        match kind {
            ColorLayerKind::Palette(PaletteEntry::Foreground) => Some(Paint::Text),
            ColorLayerKind::Palette(PaletteEntry::Index(row)) => Some(Paint::Row(*row)),
            _ => None,
        }
    }

    /// As `layer.setColorPaletteIndex` takes it; `None` for a color no palette has.
    fn index(self) -> Option<Value> {
        match self {
            Paint::Text => Some(json!("*")),
            Paint::Row(row) => Some(json!(row)),
            Paint::Own(_) => None,
        }
    }
}

/// The palettes that apply to the held weight, and the one that shows.
#[derive(Clone)]
pub struct Scheme {
    pub palettes: Rc<Palettes>,
    /// The names and backgrounds of the palettes, as many as the font states.
    pub info: Rc<[PaletteInfo]>,
    /// The names of the rows.
    pub names: Rc<[Option<String>]>,
    pub shown: usize,
    /// The weight, when it has palettes of its own.
    own: Option<String>,
}

impl Scheme {
    pub fn row(&self, row: u16) -> Option<Rgba> {
        self.palettes.get(self.shown, usize::from(row))
    }

    /// The color of `paint` as swatches show it.
    pub fn shade(&self, paint: Paint, ink: Color32) -> Option<Color32> {
        match paint {
            Paint::Text => Some(ink),
            Paint::Row(row) => self.row(row).map(swatch::shade),
            Paint::Own(c) => Some(swatch::shade(c)),
        }
    }

    /// `params` of a palette command, for the palettes that apply.
    pub fn params(&self, mut params: Value) -> Value {
        if let (Some(master), Some(params)) = (&self.own, params.as_object_mut()) {
            params.insert("master".into(), json!(master));
        }
        params
    }

    /// A new last row with one color for each palette, and its number.
    fn add_row(&self, color: impl Fn(usize) -> Rgba) -> Option<(Value, u16)> {
        let row = u16::try_from(self.palettes.rows()).ok()?;
        let colors: Vec<String> = (0..self.palettes.palettes().len().max(1)).map(|palette| color(palette).hex()).collect();
        Some((step("colorPalette.addColor", self.params(json!({ "colors": colors }))), row))
    }
}

/// The held letter at the held weight, which somebody drew.
#[derive(Clone)]
pub struct Here {
    pub font: Arc<Font>,
    pub name: Arc<str>,
    pub glyph: Arc<Glyph>,
    pub master: String,
    pub scheme: Scheme,
}

/// A weight that lacks color layers another one has.
pub struct Gap {
    pub master: String,
    pub weight: String,
    pub missing: usize,
    /// What adds them; nothing when the ones it has are of other kinds.
    pub steps: Vec<Value>,
}

/// Whether a weight has palettes of its own.
fn has_own(font: &Font, master: &str) -> bool {
    font.masters.iter().any(|m| m.id == master && m.params.get(COLOR_PALETTES_PARAM).is_some())
}

fn same_kind(a: &ColorLayerKind, b: &ColorLayerKind) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

/// Whether a color layer is drawn, and not a picture from a file.
fn is_drawn(kind: &ColorLayerKind) -> bool {
    matches!(kind, ColorLayerKind::Palette(_) | ColorLayerKind::FullColor)
}

/// The color layers of a glyph that are drawn.
fn drawn<'g>(glyph: &'g Glyph, master: &str) -> Vec<(&'g Layer, ColorLayerKind)> {
    let mut layers = kinds::color_layers(glyph, master);
    layers.retain(|(_, kind)| is_drawn(kind));
    layers
}

/// The color layers of a glyph that a layer of `kind` is counted among: the drawn ones, or the pictures of its sort.
fn sort_of<'g>(glyph: &'g Glyph, master: &str, kind: &ColorLayerKind) -> Vec<&'g Layer> {
    let same = |other: &ColorLayerKind| if is_drawn(kind) { is_drawn(other) } else { same_kind(kind, other) };
    kinds::color_layers(glyph, master).into_iter().filter(|(_, other)| same(other)).map(|(layer, _)| layer).collect()
}

/// Adds a color layer of `kind` to the weight `master` of the letter `name`, as a copy of its drawing.
fn copy(name: &str, master: &str, kind: &ColorLayerKind) -> Option<Value> {
    if let ColorLayerKind::FullColor = kind {
        return Some(step("layer.convertToColor", json!({ "glyph": name, "layer": master, "add": true })));
    }
    let index = Paint::of_layer(kind)?.index()?;
    Some(step("layer.convertToColorPalette", json!({ "glyph": name, "layer": master, "index": index, "add": true })))
}

/// The weights that lack color layers the fullest one has. Fonts whose weights do not blend need none alike.
pub fn gaps(font: &Font, glyph: &Glyph) -> Vec<Gap> {
    if font.axes.is_empty() {
        return Vec::new();
    }
    let has: Vec<(&Master, Vec<(&Layer, ColorLayerKind)>)> =
        font.masters.iter().filter(|m| glyph.layer(&m.id).is_some()).map(|m| (m, drawn(glyph, &m.id))).collect();
    let mut full: &[(&Layer, ColorLayerKind)] = &[];
    for (_, layers) in &has {
        if layers.len() > full.len() {
            full = layers;
        }
    }
    let gap = |(m, layers): &(&Master, Vec<(&Layer, ColorLayerKind)>)| {
        let alike = layers.iter().zip(full).all(|((_, a), (_, b))| same_kind(a, b));
        let lacks = full.get(layers.len()..).filter(|lacks| !lacks.is_empty())?;
        let steps = if alike { lacks.iter().filter_map(|(_, kind)| copy(&glyph.name, &m.id, kind)).collect() } else { Vec::new() };
        Some(Gap { master: m.id.clone(), weight: m.name.clone(), missing: lacks.len(), steps })
    };
    has.iter().filter_map(gap).collect()
}

impl Here {
    /// Its color layers, the one painted first at the front.
    pub fn layers(&self) -> Vec<(&Layer, ColorLayerKind)> {
        kinds::color_layers(&self.glyph, &self.master)
    }

    /// The ids of its color layers.
    fn ids(&self) -> HashSet<String> {
        self.layers().iter().map(|(l, _)| l.id.clone()).collect()
    }

    /// The layer one draws on.
    pub fn shown(&self, cx: &mut PlaceCx<'_>) -> Option<&Layer> {
        masters::shown_layer(&self.font, &cx.old_window().view.layers, &self.glyph)
    }

    /// The weights with the same drawn color layers as the held one, which comes first. Weights with palettes of their own go
    /// alone: the rows mean other colors there.
    fn in_step(&self) -> Vec<&str> {
        let mut out = vec![self.master.as_str()];
        if self.scheme.own.is_some() {
            return out;
        }
        let here = drawn(&self.glyph, &self.master);
        for m in self.font.masters.iter().filter(|m| m.id != self.master) {
            let there = drawn(&self.glyph, &m.id);
            let alike = there.len() == here.len() && there.iter().zip(&here).all(|((_, a), (_, b))| same_kind(a, b));
            if alike && self.glyph.layer(&m.id).is_some() && !has_own(&self.font, &m.id) {
                out.push(&m.id);
            }
        }
        out
    }

    /// The color layer `layer` and those at its place in the other weights.
    pub fn kin(&self, layer: &str) -> Vec<&Layer> {
        self.in_step().into_iter().filter_map(|master| self.twin(layer, master)).collect()
    }

    /// The color layer of the weight `master` at the place that `layer` has at the held one.
    fn twin(&self, layer: &str, master: &str) -> Option<&Layer> {
        let (_, kind) = self.layers().into_iter().find(|(l, _)| l.id == layer)?;
        let place = sort_of(&self.glyph, &self.master, &kind).iter().position(|l| l.id == layer)?;
        sort_of(&self.glyph, master, &kind).get(place).copied()
    }

    /// The first row of the palettes that no color layer of the letter paints in, or a new one with the step that makes it.
    fn free_row(&self) -> Option<(Option<Value>, u16)> {
        let used: Vec<Paint> = self.layers().iter().filter_map(|(_, kind)| Paint::of_layer(kind)).collect();
        let rows = u16::try_from(self.scheme.palettes.rows()).ok()?;
        if let Some(row) = (0..rows).find(|row| !used.contains(&Paint::Row(*row))) {
            return Some((None, row));
        }
        let (step, row) = self.scheme.add_row(|_| swatch::first(usize::from(rows)))?;
        Some((Some(step), row))
    }

    /// Puts the color layer `moved` where it stands in `order`, the ids of the held weight's color layers with the one on top
    /// first, in every weight.
    pub fn reorder(&self, order: &[String], moved: &str) -> Vec<Value> {
        let Some(at) = order.iter().position(|id| id == moved) else { return Vec::new() };
        // The row under it is painted right before it. Another weight may lack the picture that lies there.
        let (above, below) = (order.get(..at).unwrap_or_default(), order.get(at + 1..).unwrap_or_default());
        let to = |master: &str| {
            let moved = self.twin(moved, master)?.id.as_str();
            // `layers.reorder` counts among every drawing under the master one, versions too.
            let others = self.glyph.layers.iter().filter(|l| l.master == master && !l.is_master_layer() && l.id != moved);
            let others: Vec<&str> = others.map(|l| l.id.as_str()).collect();
            let place = |held: &String| {
                let twin = self.twin(held, master)?;
                others.iter().position(|o| *o == twin.id)
            };
            let to = below.iter().find_map(place).map(|i| i + 1).or_else(|| above.iter().rev().find_map(place))?;
            Some(step("layers.reorder", json!({ "glyph": &*self.name, "layer": moved, "toIndex": to })))
        };
        self.in_step().into_iter().filter_map(to).collect()
    }
}

/// What a color layer is called; `place` counts from the one painted first.
pub fn name_of(words: &ColorWords, place: usize, kind: &ColorLayerKind) -> String {
    match kind {
        ColorLayerKind::Palette(PaletteEntry::Foreground) => words.text_color.as_str().to_string(),
        ColorLayerKind::Palette(PaletteEntry::Index(_)) => words.layer.as_str().replace("{number}", &(place + 1).to_string()),
        ColorLayerKind::FullColor => words.full_color.as_str().to_string(),
        ColorLayerKind::IColor(size) => words.picture.as_str().replace("{size}", &size.to_string()),
        ColorLayerKind::Svg => words.svg.as_str().to_string(),
    }
}

/// The palette rows a color layer paints in, each once.
fn rows_of(layer: &Layer) -> Vec<u16> {
    fn colors(a: &ShapeAttrs) -> impl Iterator<Item = &Color> {
        let stops = a.gradient.iter().flat_map(|g| g.stops.iter().map(|s| &s.color));
        a.fill_color.iter().chain(a.stroke_color.iter()).chain(stops)
    }
    let mut out = Vec::new();
    match kinds::kind(layer) {
        Some(ColorLayerKind::Palette(PaletteEntry::Index(row))) => out.push(row),
        Some(ColorLayerKind::FullColor) => {
            for shape in &layer.shapes {
                let attrs = match shape {
                    Shape::Path(p) => &p.info.attrs,
                    Shape::Component(c) => &c.info.attrs,
                    _ => continue,
                };
                out.extend(colors(attrs).filter_map(|c| match c {
                    Color::Palette { index, .. } if *index != FOREGROUND_INDEX => Some(*index),
                    _ => None,
                }));
            }
            out.sort_unstable();
            out.dedup();
        }
        _ => {}
    }
    out
}

/// What a new color layer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum New {
    /// A copy of the drawing in a color of the palettes.
    Palette,
    /// A copy of the drawing whose shapes have fills of their own.
    Full,
    Svg,
    Picture,
}

/// The palettes of a weight as they were read.
struct Read {
    font: Arc<Font>,
    master: String,
    palettes: Rc<Palettes>,
    info: Rc<[PaletteInfo]>,
    names: Rc<[Option<String>]>,
    own: bool,
}

/// How often each palette row is used at a weight.
struct Users {
    font: Arc<Font>,
    master: String,
    rows: HashMap<u16, usize>,
}

/// The held letter in color, under its drawing.
pub struct Held {
    art: Arc<ColorArt>,
    /// One draws on a color layer.
    pub on: bool,
    strong: bool,
    ink: Color32,
}

impl Held {
    pub fn paint(&self, painter: &Painter, camera: &Camera) {
        let tint = swatch::faint(if self.strong { 1.0 } else { UNDER });
        canvas_paint::draw_tinted(painter, &self.art, camera.affine(), swatch::text(self.ink), tint);
    }
}

/// What Edit keeps about colors.
#[derive(Default)]
pub struct Colors {
    /// The palette the person chose; a later one than the font has stands for its last.
    wish: Option<usize>,
    /// The color layers that do not show under the held letter.
    hidden: HashSet<String>,
    /// The font, the letter and the weight of the last pass.
    told: Option<(u64, Arc<str>, usize)>,
    /// The color layers from before one was added, and the passes left to wait for it.
    fresh: Option<(HashSet<String>, u8)>,
    /// Where one is led in the next pass, and the selection that goes along.
    lead: Option<Lead>,
    carry: Option<Carry>,
    /// Somebody looked for the list of color layers: it shows without any until the next letter, and comes into view once.
    listed: bool,
    comes: bool,
    /// The file window that is open.
    asked: Option<Asked>,
    /// Where the file of the held letter's color layer stands.
    placed: Option<place::Placed>,
    /// The stops of the gradient before the drag that changes them.
    stops: Option<fill::Stops>,
    /// The popover that is open: where its swatch stands, and what it colors.
    open: Option<(&'static str, String)>,
    /// The text one works in is written in black.
    pub black: bool,
    read: Option<Read>,
    users: Option<Users>,
    art: Art,
}

impl Colors {
    /// Once in every pass, after the letter and the weight are known.
    pub fn pass(&mut self, ui: &Ui, cx: &mut PlaceCx<'_>) {
        let at = (cx.view.doc.id, Arc::clone(&cx.focus.glyph), cx.focus.weight);
        if self.told.as_ref() != Some(&at) {
            let same_font = self.told.as_ref().is_some_and(|(doc, ..)| *doc == at.0);
            if let Some((_, left, _)) = self.told.replace(at).filter(|_| same_font) {
                end(&left, cx);
            }
            self.hidden.clear();
            (self.open, self.fresh, self.carry, self.listed) = (None, None, None, false);
            if !same_font {
                self.wish = None;
            }
        }
        self.take_file(ui, cx);
        self.follow_lead(ui, cx);
        self.take_fresh(cx);
        self.take_carried(cx);
    }

    /// Goes to a color layer that was added, once it is there.
    fn take_fresh(&mut self, cx: &mut PlaceCx<'_>) {
        let Some((before, wait)) = self.fresh.take() else { return };
        let Some(master) = cx.view.weight().and_then(|w| w.drawn.clone()) else { return };
        let held = Arc::clone(&cx.focus.glyph);
        let new = cx.view.doc.font.glyph(&held).and_then(|glyph| {
            let layers = kinds::color_layers(glyph, &master);
            layers.iter().find(|(l, _)| !before.contains(&l.id)).map(|(l, _)| l.id.clone())
        });
        match new {
            Some(layer) => {
                cx.run("layers.select", json!({ "glyphs": [&*held], "layer": layer }));
                if let Some(carry) = &mut self.carry {
                    carry.to = Some(layer);
                }
            }
            None if wait > 0 => self.fresh = Some((before, wait - 1)),
            None => {}
        }
    }

    /// The held letter; `None` while its weight is one nobody drew.
    pub fn here(&mut self, cx: &PlaceCx<'_>, look: &Look) -> Option<Here> {
        let font = Arc::clone(&cx.view.doc.font);
        let master = cx.view.weight()?.drawn.clone()?;
        let name = Arc::clone(&cx.focus.glyph);
        let glyph = Arc::clone(font.glyph(&name)?);
        glyph.layer(&master)?;
        let scheme = self.scheme(&font, &master, look)?;
        Some(Here { font, name, glyph, master, scheme })
    }

    /// The palettes that apply to the weight `master`.
    fn scheme(&mut self, font: &Arc<Font>, master: &str, look: &Look) -> Option<Scheme> {
        if !self.read.as_ref().is_some_and(|r| Arc::ptr_eq(&r.font, font) && r.master == master) {
            let palettes = Rc::new(palette::read(font, Some(master)).unwrap_or_default());
            let stored = palette::stored(font, Some(master)).ok().flatten();
            let info = stored.map(palette::palette_info).unwrap_or_default().into();
            let names = stored.map(|value| palette::color_names(value, palettes.rows())).unwrap_or_default().into();
            self.read = Some(Read { font: Arc::clone(font), master: master.to_string(), palettes, info, names, own: has_own(font, master) });
        }
        let read = self.read.as_ref()?;
        let last = read.palettes.palettes().len().saturating_sub(1);
        let dark = || read.info.iter().position(|p| p.dark).filter(|_| look.dark);
        let shown = self.wish.or_else(dark).unwrap_or(0).min(last);
        let (palettes, info, names) = (Rc::clone(&read.palettes), Rc::clone(&read.info), Rc::clone(&read.names));
        Some(Scheme { palettes, info, names, shown, own: read.own.then(|| master.to_string()) })
    }

    /// The palettes at the held weight, whatever letter is held; between two drawings those of the nearer one.
    pub fn palettes_here(&mut self, cx: &PlaceCx<'_>, look: &Look) -> Option<Scheme> {
        let font = Arc::clone(&cx.view.doc.font);
        let nearest = cx.view.weight().and_then(|w| w.nearest().map(str::to_string));
        let master = nearest.or_else(|| font.masters.first().map(|m| m.id.clone()))?;
        self.scheme(&font, &master, look)
    }

    /// Shows the letters in the palette `palette`, or in the last one until the font has as many.
    pub fn show_palette(&mut self, palette: usize) {
        self.wish = Some(palette);
    }

    /// Whether a color layer is taken out of the picture.
    pub fn hides(&self, layer: &str) -> bool {
        self.hidden.contains(layer)
    }

    pub fn hide(&mut self, layer: String, hide: bool) {
        if hide {
            self.hidden.insert(layer);
        } else {
            self.hidden.remove(&layer);
        }
    }

    /// Adds a color layer and goes to it: a copy of the drawing, in a color the letter does not use yet or with fills of its
    /// shapes, or a file once it is chosen.
    pub fn add(&mut self, here: &Here, new: New, words: &ColorWords, cx: &mut PlaceCx<'_>) {
        let mut steps = Vec::new();
        let kind = match new {
            New::Svg | New::Picture => return self.ask_new(here, new == New::Svg, words, cx),
            New::Full => ColorLayerKind::FullColor,
            New::Palette => {
                let Some((row, index)) = here.free_row() else { return };
                steps.extend(row);
                ColorLayerKind::Palette(PaletteEntry::Index(index))
            }
        };
        steps.extend(here.in_step().into_iter().filter_map(|m| copy(&here.name, m, &kind)));
        self.expect(here.ids());
        batch(cx, words.add.as_str(), steps);
    }

    /// Goes to the color layer that comes beside those of `before`.
    fn expect(&mut self, before: HashSet<String>) {
        self.fresh = Some((before, WAIT));
    }

    /// Opens or closes the popover of a swatch.
    pub fn toggle(&mut self, at: &'static str, what: &str) {
        let now = self.is_open(at, what);
        self.open = (!now).then(|| (at, what.to_string()));
    }

    fn is_open(&self, at: &str, what: &str) -> bool {
        self.open.as_ref().is_some_and(|(a, w)| *a == at && w == what)
    }

    /// The popover of the swatch of a palette layer, while it is open.
    pub fn layer_popover(&mut self, ui: &mut Ui, opener: &Response, at: &'static str, layer: &str, here: &Here, cx: &mut PlaceCx<'_>) {
        if !self.is_open(at, layer) {
            return;
        }
        let now = here.layers().iter().find(|(l, _)| l.id == layer).and_then(|(_, kind)| Paint::of_layer(kind));
        let Some(now) = now else {
            self.open = None;
            return;
        };
        let kin: Vec<String> = here.kin(layer).iter().map(|l| l.id.clone()).collect();
        let set = |paint: Paint| -> Vec<Value> {
            let Some(index) = paint.index() else { return Vec::new() };
            let one = |id: &String| step("layer.setColorPaletteIndex", json!({ "glyph": &*here.name, "layer": id, "index": index }));
            kin.iter().map(one).collect()
        };
        self.choose(ui, opener, here, now, false, &set, cx);
    }

    /// Shows the colors to choose from at `opener`, and does what was pressed. `set` paints the thing in something else;
    /// `free` says that it can have a color no palette has.
    #[allow(clippy::too_many_arguments)]
    fn choose(
        &mut self,
        ui: &mut Ui,
        opener: &Response,
        here: &Here,
        now: Paint,
        free: bool,
        set: &dyn Fn(Paint) -> Vec<Value>,
        cx: &mut PlaceCx<'_>,
    ) {
        let words = Env::of(ui).words::<ColorWords>();
        let label = words.change_color.as_str();
        let shared = if let Paint::Row(row) = now { self.shared(here, row, cx) } else { 0 };
        let mut open = true;
        let picks = popover::show(ui, opener, &mut open, &here.scheme, now, shared);
        if !open {
            self.open = None;
        }
        let scheme = &here.scheme;
        // A new row with these colors, and the thing painted in it.
        let new = |cx: &mut PlaceCx<'_>, color: &dyn Fn(usize) -> Rgba| {
            if let Some((row, index)) = scheme.add_row(color) {
                let mut steps = vec![row];
                steps.extend(set(Paint::Row(index)));
                batch(cx, label, steps);
            }
        };
        for pick in picks {
            match (pick, now) {
                (Pick::Paint(paint), _) => batch(cx, label, set(paint)),
                (Pick::New, _) => new(cx, &|_| swatch::first(scheme.palettes.rows())),
                (Pick::Alone, Paint::Row(row)) if free => {
                    if let Some(c) = scheme.row(row) {
                        batch(cx, label, set(Paint::Own(c)));
                    }
                }
                (Pick::Alone, Paint::Row(row)) => new(cx, &|palette| scheme.palettes.get(palette, usize::from(row)).unwrap_or_default()),
                (Pick::Turn(turn), Paint::Row(row)) => {
                    let to = |c: Rgba| scheme.params(json!({ "palette": scheme.shown, "index": row, "color": c.hex() }));
                    follow(cx, label, turn, |c| CommandRef::with_params("colorPalette.setColor", to(c)));
                }
                (Pick::Turn(turn), Paint::Own(_)) => {
                    follow(cx, label, turn, |c| CommandRef::with_params("command.batch", json!({ "label": label, "steps": set(Paint::Own(c)) })));
                }
                _ => {}
            }
        }
    }

    /// How many color layers of the held weight paint in a row. While a change is open the number is the one from before.
    fn shared(&mut self, here: &Here, row: u16, cx: &PlaceCx<'_>) -> usize {
        let old = !self.users.as_ref().is_some_and(|u| Arc::ptr_eq(&u.font, &here.font) && u.master == here.master);
        if old && !(cx.changing() && self.users.is_some()) {
            let mut rows: HashMap<u16, usize> = HashMap::new();
            for layer in here.font.glyphs.iter().flat_map(|g| g.layers.iter()).filter(|l| l.master == here.master) {
                for row in rows_of(layer) {
                    *rows.entry(row).or_default() += 1;
                }
            }
            self.users = Some(Users { font: Arc::clone(&here.font), master: here.master.clone(), rows });
        }
        self.users.as_ref().and_then(|u| u.rows.get(&row).copied()).unwrap_or(0)
    }

    /// What one draws on, with its color: black or one of the color layers. Nothing for a letter without color.
    pub fn drawn_on(&mut self, ui: &mut Ui, at: &'static str, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let Some(here) = self.here(cx, look) else { return };
        let layers = here.layers();
        if layers.is_empty() {
            return;
        }
        let words = Env::of(ui).words::<ColorWords>();
        let Some(shown) = here.shown(cx).map(|l| l.id.clone()) else { return };
        // Another drawing, such as a saved version, is none of the choices.
        let on = layers.iter().position(|(l, _)| l.id == shown);
        let now = on.map(|i| i + 1).or((shown == here.master).then_some(0)).unwrap_or(usize::MAX);
        let paint = on.and_then(|i| layers.get(i)).map(|(_, kind)| Paint::of_layer(kind));
        match paint {
            Some(Some(paint)) => {
                let swatch = popover::swatch(ui, words.layer_color.as_str(), here.scheme.shade(paint, look.ink));
                if swatch.clicked() {
                    self.toggle(at, &shown);
                }
                self.layer_popover(ui, &swatch, at, &shown, &here, cx);
            }
            Some(None) => {}
            None => popover::still(ui, look.ink),
        }
        let mut choices = vec![Entry::new(0, words.drawing.as_str().to_string())];
        choices.extend(layers.iter().enumerate().map(|(i, (_, kind))| Entry::new(i + 1, name_of(&words, i, kind))));
        if let Some(to) = kit::pick(ui, words.drawn_on.as_str(), &now, &choices, CHOICE) {
            let layer = to.checked_sub(1).and_then(|i| layers.get(i)).map_or(here.master.clone(), |(l, _)| l.id.clone());
            cx.run("layers.select", json!({ "glyphs": [&*here.name], "layer": layer }));
        }
    }

    /// The palettes, of which one shows.
    pub fn palettes(&mut self, ui: &mut Ui, here: &Here, words: &ColorWords, cx: &mut PlaceCx<'_>) {
        let look = Look::of(ui);
        let scheme = &here.scheme;
        let count = scheme.palettes.palettes().len();
        if count == 0 {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap::XS, gap::XS);
            for (i, colors) in scheme.palettes.palettes().iter().enumerate().take(PALETTES) {
                let rect = ui.allocate_space(vec2(42.0, size::control())).1;
                let name = words.palette.as_str().replace("{number}", &(i + 1).to_string());
                let on = i == scheme.shown;
                let response = kit::press_on(ui, rect, ui.scope_id().with(("palette", i)), &name, true, on);
                let strip = rect.shrink2(vec2(5.0, 7.0));
                let cells = colors.len().clamp(1, STRIP);
                let wide = strip.width() / cells as f32;
                for (at, color) in colors.iter().enumerate().take(STRIP) {
                    let left = strip.left() + wide * at as f32;
                    let cell = egui::Rect::from_min_max(egui::pos2(left, strip.top()), egui::pos2(left + wide, strip.bottom()));
                    ui.painter().rect_filled(cell, 0.0, swatch::shade(*color));
                }
                ui.painter().rect_stroke(strip, 0.0, Stroke::new(1.0, look.edge), StrokeKind::Outside);
                if on {
                    ui.painter().rect_stroke(rect, look.radius_chip, Stroke::new(2.0, look.hold), StrokeKind::Inside);
                } else if response.hovered() {
                    ui.painter().rect_stroke(rect, look.radius_chip, look.control_edge(false), StrokeKind::Inside);
                }
                if response.on_hover_text(name).clicked() {
                    self.wish = Some(i);
                }
            }
            let shown = scheme.shown;
            if kit::icon_button(ui, Icon::Copy, words.copy_palette.as_str(), "", None, true).clicked() {
                self.wish = Some(count);
                cx.run("colorPalette.addPalette", scheme.params(json!({ "copyFrom": shown })));
            }
            if kit::icon_button(ui, Icon::Dark, words.dark_palette.as_str(), "", None, true).clicked() {
                self.wish = Some(count);
                cx.run("color.generateDarkPalette", scheme.params(json!({ "palette": shown })));
            }
            if count > 1 && kit::icon_button(ui, Icon::Close, words.remove_palette.as_str(), "", None, true).clicked() {
                self.wish = Some(shown.saturating_sub(1));
                cx.run("colorPalette.removePalette", scheme.params(json!({ "palette": shown })));
            }
        });
        ui.add_space(gap::S);
    }

    /// Gets ready to paint the letters of the texts in this pass.
    pub fn begin(&mut self, look: &Look, cx: &PlaceCx<'_>) {
        let font = Arc::clone(&cx.view.doc.font);
        // Between two drawings the palettes of the nearer one apply.
        let master = cx.view.weight().and_then(|w| w.nearest().map(str::to_string));
        let palette = master.and_then(|m| self.scheme(&font, &m, look)).map_or(0, |scheme| scheme.shown);
        self.art.begin(cx.view.doc.id, &cx.view.doc.font, Setting { palette, ink: look.ink, dark: look.dark });
    }

    /// The drawings of letters in color.
    pub fn art(&mut self) -> &mut Art {
        &mut self.art
    }

    /// The color drawings that were found at a weight in this pass.
    pub fn letters(&self, weight: &Weight) -> Option<&Letters> {
        self.art.at(weight)
    }

    /// What a color layer of the held letter draws by itself.
    pub fn alone(&mut self, here: &Here, layer: &Layer, look: &Look, cx: &mut PlaceCx<'_>) -> Option<Arc<ColorArt>> {
        self.begin(look, cx);
        let assets = cx.old_window().session.assets();
        self.art.alone(&here.glyph, &here.master, layer, assets.as_ref())
    }

    /// What is painted under the held letter while it is drawn: the colors in full on a color layer and while only the
    /// letters show (`clean`), pale on the black drawing.
    pub fn held(&mut self, look: &Look, clean: bool, cx: &mut PlaceCx<'_>) -> Option<Held> {
        let here = self.here(cx, look)?;
        let layer = here.shown(cx)?;
        let on = kinds::kind(layer).is_some();
        if !on && (self.black || !layer.is_master_layer()) {
            return None;
        }
        self.begin(look, cx);
        let assets = cx.old_window().session.assets();
        let art = self.art.held(&here.glyph, &here.master, layer, &self.hidden, assets.as_ref())?;
        Some(Held { art, on, strong: on || clean, ink: look.ink })
    }
}

/// The letter `left` shows its black drawing again, if one drew on a color layer of it.
fn end(left: &str, cx: &mut PlaceCx<'_>) {
    let font = Arc::clone(&cx.view.doc.font);
    let app = cx.old_window();
    let Some(layer) = app.view.layers.layers.get(left) else { return };
    let color = font.glyph(left).is_some_and(|g| g.layers.iter().any(|l| l.id == *layer && kinds::kind(l).is_some()));
    if color {
        app.view.layers.layers.remove(left);
        app.view_changed();
    }
}

#[cfg(test)]
mod tests;
