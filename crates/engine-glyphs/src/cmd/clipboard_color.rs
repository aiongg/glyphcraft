//! A copied color drawing: what `edit.copy` says of it beside the shapes, and `edit.pasteColorDrawing`, which gives
//! it to any number of glyphs. Colors Only gives one color to the letter and one to its marks ([`Paints`]).

use std::collections::HashMap;

use glyphcraft_color::layers::{self as color_layers, ColorLayerKind};
use glyphcraft_components::compose::is_mark;
use glyphcraft_components::propagate::base_layer;
use glyphcraft_hinting::{RemapMode, RemapReport, remap_layer};
use glyphcraft_io_svg::clipboard::{self, Fragment, FragmentShape};
use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::kept_outline::is_kept;
use glyphcraft_model::{Component, Font, Glyph, Layer, LayerAttrs, MAX_COMPONENT_DEPTH, PaletteEntry, Shape, ShapeAttrs, nib};
use serde_json::{Map, Value, json};

use super::paste_scale::PasteScale;
use super::*;
use crate::params::Params;
use crate::stated_placement::{Copies, alignment_chosen};

/// The key of a fragment that says it holds a color drawing:
/// `{kind: "full" | "text" | palette row, from: master, glyph: name, masters: {id: fragment text}}`.
pub(super) const KEY: &str = "colorDrawing";
/// Most masters a copied color drawing brings.
const MAX_MASTERS: usize = 1_024;

/// Whether clipboard text is a copied color drawing.
pub(super) fn holds(text: &str) -> bool {
    text.contains("\"colorDrawing\"")
}

fn kind_value(kind: &ColorLayerKind) -> Option<Value> {
    match kind {
        ColorLayerKind::FullColor => Some(json!("full")),
        ColorLayerKind::Palette(PaletteEntry::Foreground) => Some(json!("text")),
        ColorLayerKind::Palette(PaletteEntry::Index(row)) => Some(json!(row)),
        _ => None,
    }
}

fn kind_of(value: &Value) -> Option<ColorLayerKind> {
    match value.as_str() {
        Some("full") => Some(ColorLayerKind::FullColor),
        Some("text") => Some(ColorLayerKind::Palette(PaletteEntry::Foreground)),
        Some(_) => None,
        None => value.as_u64().and_then(|row| u16::try_from(row).ok()).map(|row| ColorLayerKind::Palette(PaletteEntry::Index(row))),
    }
}

/// The drawing of `kind` that `glyph` has in `master`.
fn drawing_at<'g>(glyph: &'g Glyph, master: &str, kind: &ColorLayerKind) -> Option<&'g Layer> {
    glyph.layers.iter().find(|layer| layer.master == master && color_layers::kind(layer).as_ref() == Some(kind))
}

/// The copy `json` of the whole drawing on `layer`, saying that it is a color drawing when it is one, with what the
/// other masters draw in the same color.
pub(super) fn mark(font: &Font, glyph: &str, layer: &Layer, json: String) -> String {
    let Some(kind) = color_layers::kind(layer) else { return json };
    let (Some(value), Some(glyph)) = (kind_value(&kind), font.glyph(glyph)) else { return json };
    let Ok(Value::Object(mut out)) = serde_json::from_str::<Value>(&json) else { return json };
    let mut masters = Map::new();
    for master in font.masters.iter().take(MAX_MASTERS).filter(|master| master.id != layer.master) {
        let Some(other) = drawing_at(glyph, &master.id, &kind) else { continue };
        let shapes = other.shapes.iter().filter_map(FragmentShape::from_shape).collect();
        let fragment = Fragment { shapes, units_per_em: Some(font.units_per_em), ..Fragment::default() };
        if let Ok(text) = clipboard::encode(&fragment) {
            masters.insert(master.id.clone(), json!(text));
        }
    }
    out.insert(KEY.into(), json!({"kind": value, "from": layer.master, "glyph": glyph.name, "masters": masters}));
    let marked = Value::Object(out).to_string();
    // A paste reads no more than a fragment may be; without the other masters' drawings it is as large as before.
    if marked.len() > clipboard::MAX_FRAGMENT_BYTES { json } else { marked }
}

/// How a shape is painted.
fn attrs(shape: &Shape) -> Option<&ShapeAttrs> {
    match shape {
        Shape::Path(path) => Some(&path.info.attrs),
        Shape::Component(c) => Some(&c.info.attrs),
        _ => None,
    }
}

/// The paint of `of`, without what else is stated of a shape.
fn paint_of(of: &ShapeAttrs) -> ShapeAttrs {
    let mut paint = ShapeAttrs::default();
    give(&mut paint, of);
    paint
}

fn give(to: &mut ShapeAttrs, paint: &ShapeAttrs) {
    to.fill_color = paint.fill_color.clone();
    to.stroke_color = paint.stroke_color.clone();
    to.gradient = paint.gradient.clone();
    to.fill = paint.fill;
    to.stroke_width = paint.stroke_width.clone();
    to.stroke_height = paint.stroke_height.clone();
    to.stroke_pos = paint.stroke_pos.clone();
    to.line_cap_start = paint.line_cap_start;
    to.line_cap_end = paint.line_cap_end;
    to.line_join = paint.line_join;
    nib::set(to, nib::stored(paint));
    to.shadow = paint.shadow.clone();
    to.shadow_in = paint.shadow_in.clone();
}

/// The paints of Colors Only by class. `None`: the class stays as it is.
struct Paints {
    letter: Option<ShapeAttrs>,
    mark: Option<ShapeAttrs>,
}

impl Paints {
    fn of(&self, mark: bool) -> Option<&ShapeAttrs> {
        if mark { self.mark.as_ref() } else { self.letter.as_ref() }
    }
}

/// Which glyphs are marks and which letters are built with marks, each worked out once for all the glyphs of a paste.
struct Classes<'d> {
    data: &'d GlyphData,
    marks: HashMap<String, bool>,
    /// By master, then by glyph: whether the glyph, itself no mark, has a mark among its components, at any depth.
    marked: HashMap<String, HashMap<String, bool>>,
}

impl<'d> Classes<'d> {
    fn new(data: &'d GlyphData) -> Self {
        Self { data, marks: HashMap::new(), marked: HashMap::new() }
    }

    /// Spacing accents, of which older fonts build their letters, are marks in the glyph data as well.
    fn is_mark(&mut self, font: &Font, glyph: &str) -> bool {
        if let Some(known) = self.marks.get(glyph) {
            return *known;
        }
        let mark = is_mark(font, self.data, glyph);
        self.marks.insert(glyph.to_owned(), mark);
        mark
    }

    /// Whether the component `c` of `layer` is of a letter with marks in it. `depth`: how many components it is inside of.
    fn is_marked(&mut self, font: &Font, c: &Component, layer: &Layer, depth: usize) -> bool {
        // One that keeps its outlines is drawn as paths, which are the letter.
        if depth >= MAX_COMPONENT_DEPTH || self.is_mark(font, &c.glyph) || is_kept(font, c) {
            return false;
        }
        let master = c.info.master_id.as_deref().unwrap_or(&layer.master);
        if let Some(known) = self.marked.get(master).and_then(|glyphs| glyphs.get(&c.glyph)) {
            return *known;
        }
        // Known from here on, so that a glyph that uses itself comes to an end.
        self.marked.entry(master.to_owned()).or_default().insert(c.glyph.clone(), false);
        let from = font.glyph(&c.glyph).and_then(|base| base_layer(font, base, layer, c));
        let marked = from.is_some_and(|from| {
            from.shapes.iter().any(
                |shape| matches!(shape, Shape::Component(inner) if self.is_mark(font, &inner.glyph) || self.is_marked(font, inner, from, depth + 1)),
            )
        });
        self.marked.entry(master.to_owned()).or_default().insert(c.glyph.clone(), marked);
        marked
    }

    /// For each shape of `layer`, a drawing of `glyph`, whether it is a mark. With `apart`, components of letters with marks in
    /// them are replaced by what they are made of, in the same places. The hints of a new layer follow here (`new`), those of
    /// one that is there with the edit.
    fn of_shapes(&mut self, font: &Font, glyph: &str, layer: &mut Layer, apart: bool, new: bool) -> std::result::Result<Vec<bool>, String> {
        if self.is_mark(font, glyph) {
            return Ok(vec![true; layer.shapes.len()]);
        }
        let inside = apart && layer.shapes.iter().any(|shape| matches!(shape, Shape::Component(c) if self.is_marked(font, c, layer, 0)));
        if !inside {
            return Ok(layer.shapes.iter().map(|shape| matches!(shape, Shape::Component(c) if self.is_mark(font, &c.glyph))).collect());
        }
        let known = std::cell::RefCell::new(&mut *self);
        let made = super::decompose::decompose_to_marks(
            font,
            layer,
            |glyph| known.borrow_mut().is_mark(font, glyph),
            |c, layer| known.borrow_mut().is_marked(font, c, layer, 0),
        )?;
        let before = layer.clone();
        let (shapes, marks) = made.into_iter().unzip();
        layer.shapes = shapes;
        if new && let Some(moved) = remap_layer(&before, layer, glyph, RemapMode::Edit, &mut RemapReport::default()) {
            *layer = moved;
        }
        // The alignment noted for the shapes was that of other ones.
        alignment_chosen(layer);
        let placed = layer.clone();
        Copies::new(font, font, self.data).place(glyph, [&placed], layer);
        Ok(marks)
    }
}

/// Paints the shapes of `layer`, `marks` saying of each whether it is a mark.
fn repaint(layer: &mut Layer, paints: &Paints, marks: &[bool]) {
    for (shape, mark) in layer.shapes.iter_mut().zip(marks) {
        let Some(paint) = paints.of(*mark) else { continue };
        match shape {
            Shape::Path(path) if paint_of(&path.info.attrs) != *paint => give(&mut path.info.attrs, paint),
            Shape::Component(c) if paint_of(&c.info.attrs) != *paint => give(&mut c.info.attrs, paint),
            _ => {}
        }
    }
}

/// What is copied, read from the clipboard text.
struct Copied {
    kind: ColorLayerKind,
    /// The glyph whose drawing it is, when the text says so.
    glyph: Option<String>,
    /// The shapes for a master without its own among `masters`.
    shapes: Vec<Shape>,
    masters: Vec<(String, Vec<Shape>)>,
}

fn read(p: &Params, font: &Font, text: &str) -> Result<Copied> {
    let bad = |why: &str| p.bad(why.to_owned());
    let one = |text: &str| -> Result<Vec<Shape>> {
        let mut fragment = clipboard::decode(text).map_err(|e| p.bad(e.to_string()))?;
        if let Some(from) = fragment.glyphs_version {
            super::clipboard::keep_masks(&mut fragment.shapes, from, font);
        }
        if let Some(scale) = PasteScale::new(p, fragment.units_per_em, font)? {
            fragment = super::clipboard::scale_fragment(fragment, &scale).map_err(|e| super::paste_scale::refused(p, &e))?;
        }
        Ok(fragment.shapes.into_iter().map(FragmentShape::into_shape).collect())
    };
    // The shapes first: this also checks the size of the text.
    let shapes = one(text)?;
    let whole: Value = serde_json::from_str(text).map_err(|_| bad("the clipboard holds no color drawing"))?;
    let said = whole.get(KEY).ok_or_else(|| bad("the clipboard holds no color drawing"))?;
    let kind = said.get("kind").and_then(kind_of).ok_or_else(|| bad("the copied color drawing is of a kind that cannot be pasted"))?;
    let mut masters = Vec::new();
    for (id, text) in said.get("masters").and_then(Value::as_object).into_iter().flatten().take(MAX_MASTERS) {
        if let Some(text) = text.as_str() {
            masters.push((id.clone(), one(text)?));
        }
    }
    if shapes.is_empty() {
        return Err(bad("the copied color drawing is empty"));
    }
    let glyph = said.get("glyph").and_then(Value::as_str).map(str::to_owned);
    Ok(Copied { kind, glyph, shapes, masters })
}

/// The paints that Colors Only puts on a glyph's own shapes: where copied colors go onto shapes. A class the copied drawing
/// lacks gets the paint of the other one.
fn paints_of(p: &Params, font: &Font, copied: &Copied, classes: &mut Classes<'_>) -> Result<Paints> {
    let whole = copied.glyph.as_deref().is_some_and(|glyph| classes.is_mark(font, glyph));
    // Of the letter, then of the marks: the paints, when there are such shapes.
    let mut found: [Option<Vec<ShapeAttrs>>; 2] = [None, None];
    for shape in &copied.shapes {
        let Some(paint) = attrs(shape).map(paint_of) else { continue };
        let mark = whole || matches!(shape, Shape::Component(c) if classes.is_mark(font, &c.glyph));
        let [letter, marks] = &mut found;
        let paints = if mark { marks } else { letter }.get_or_insert_default();
        if paint != ShapeAttrs::default() && !paints.contains(&paint) {
            paints.push(paint);
        }
    }
    if found.iter().flatten().any(|paints| paints.len() > 1) {
        return Err(p.bad("The copied drawing has several colors"));
    }
    if found.iter().flatten().all(Vec::is_empty) {
        return Err(p.bad("Colors Only: the copied drawing has no color"));
    }
    let [letter, mark] = found.map(|paints| paints.map(|paints| paints.into_iter().next()));
    Ok(match (letter, mark) {
        (Some(letter), Some(mark)) => Paints { letter, mark },
        (letter, mark) => {
            let one = letter.or(mark).flatten();
            Paints { letter: one.clone(), mark: one }
        }
    })
}

/// The drawings `glyph` is to get or have changed: for each master the whole new layer.
fn for_glyph(
    font: &Font,
    classes: &mut Classes<'_>,
    glyph: &Glyph,
    copied: &Copied,
    paint: Option<Option<&Paints>>,
) -> std::result::Result<Vec<Layer>, String> {
    let mut out: Vec<Layer> = Vec::new();
    for master in font.masters.iter() {
        let Some(base) = glyph.layer(&master.id) else { continue };
        let there = drawing_at(glyph, &master.id, &copied.kind);
        let mut layer = match there {
            Some(layer) => layer.clone(),
            None => {
                // Colors Only: the drawing starts as the glyph's own shape. Else it starts empty.
                let mut layer = if paint.is_some() { base.clone() } else { Layer::new(master.id.clone(), base.width) };
                if paint.is_some() {
                    Copies::new(font, font, classes.data).place(&glyph.name, [base], &mut layer);
                }
                let taken = |id: &str| glyph.layers.iter().chain(&out).any(|l| l.id == id);
                let seed = format!("{}/color/{}", master.id, glyph.layers.len().saturating_add(out.len()));
                layer.id = crate::cmd::layers::new_layer_id(&seed, taken).ok_or("no free layer id")?;
                layer.master = master.id.clone();
                layer.info.name = None;
                layer.info.attrs = color_layers::with_kind(&LayerAttrs::default(), Some(copied.kind.clone()));
                layer.width = base.width;
                layer
            }
        };
        match paint {
            Some(Some(paints)) => {
                let marks = classes.of_shapes(font, &glyph.name, &mut layer, paints.letter != paints.mark, there.is_none())?;
                // Nothing here is of the class that gets a paint.
                if [false, true].iter().any(|mark| paints.of(*mark).is_none()) && !marks.iter().any(|mark| paints.of(*mark).is_some()) {
                    continue;
                }
                repaint(&mut layer, paints, &marks);
            }
            // A palette drawing has its color as a whole: one that is there has it already.
            Some(None) => {
                if there.is_some() {
                    continue;
                }
            }
            None => {
                let shapes = copied.masters.iter().find(|(id, _)| *id == master.id).map_or(&copied.shapes, |(_, shapes)| shapes);
                if shapes.iter().any(|shape| matches!(shape, Shape::Component(c) if c.glyph == glyph.name)) {
                    return Err("a glyph cannot be a component of itself".to_owned());
                }
                let mut shapes = shapes.clone();
                super::shared::name_copies(&layer.shapes, &mut shapes);
                layer.shapes.extend(shapes);
            }
        }
        layer.check_contents().map_err(|why| why.to_string())?;
        out.push(layer);
    }
    if glyph.layers.len().saturating_add(out.len()) > crate::cmd::layers::MAX_LAYERS {
        return Err("the glyph has too many layers".to_owned());
    }
    Ok(out)
}

pub(super) fn paste(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("edit.pasteColorDrawing", v)?;
    let text = p.str("json")?;
    let colors_only = p.bool_or("colorsOnly", false)?;
    let font = s.font()?;
    let copied = read(&p, font, text)?;
    let data = s.glyph_data()?;
    let mut classes = Classes::new(&data);
    // `Some`: Colors Only, with the paints for a full-color drawing.
    let paint = match (colors_only, &copied.kind) {
        (false, _) => None,
        (true, ColorLayerKind::FullColor) => Some(Some(paints_of(&p, font, &copied, &mut classes)?)),
        (true, _) => Some(None),
    };
    let names = p.opt_glyphs("glyphs", font)?.filter(|names| !names.is_empty()).ok_or_else(|| p.bad("`glyphs` is required"))?;
    s.edit("Paste", |font| {
        let (mut changed, mut skipped) = (Vec::new(), Vec::new());
        for name in &names {
            let Some(glyph) = font.glyph(name) else { continue };
            let made = crate::check_unlocked(glyph)
                .map_err(|e| e.to_string())
                .and_then(|()| for_glyph(font, &mut classes, glyph, &copied, paint.as_ref().map(Option::as_ref)));
            let layers = match made {
                Ok(layers) if layers.is_empty() => continue,
                Ok(layers) => layers,
                Err(reason) => {
                    skipped.push(json!({"glyph": name, "reason": reason}));
                    continue;
                }
            };
            let mut glyph = font.glyph_mut(name)?;
            for layer in layers {
                match glyph.layers.iter().position(|l| l.id == layer.id) {
                    Some(at) => {
                        if let Some(old) = glyph.layers.get_mut(at) {
                            *old = layer;
                        }
                    }
                    None => {
                        let at = glyph.layers.iter().rposition(|l| l.master == layer.master).map_or(glyph.layers.len(), |i| i.saturating_add(1));
                        glyph.layers.insert(at, layer);
                    }
                }
            }
            changed.push(name.clone());
        }
        if changed.is_empty()
            && let Some(reason) = skipped.first().and_then(|first| first.get("reason")).and_then(Value::as_str)
        {
            return Err(p.bad(reason.to_owned()));
        }
        Ok(json!({"glyphs": changed, "skipped": skipped}))
    })
}
