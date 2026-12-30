//! A copied color drawing: what `edit.copy` says of it beside the shapes, and `edit.pasteColorDrawing`, which gives
//! it to any number of glyphs.

use glyphcraft_color::layers::{self as color_layers, ColorLayerKind};
use glyphcraft_io_svg::clipboard::{self, Fragment, FragmentShape};
use glyphcraft_model::{Font, Glyph, Layer, LayerAttrs, PaletteEntry, Shape, ShapeAttrs};
use serde_json::{Map, Value, json};

use super::paste_scale::PasteScale;
use super::*;
use crate::params::Params;
use crate::stated_placement::Copies;

/// The key of a fragment that says it holds a color drawing:
/// `{kind: "full" | "text" | palette row, masters: {id: fragment text}}`.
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
    out.insert(KEY.into(), json!({"kind": value, "from": layer.master, "masters": masters}));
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
    to.shadow = paint.shadow.clone();
    to.shadow_in = paint.shadow_in.clone();
}

/// Paints every shape of `layer`.
fn repaint(layer: &mut Layer, paint: &ShapeAttrs) {
    for shape in &mut layer.shapes {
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
    Ok(Copied { kind, shapes, masters })
}

/// The paint that Colors Only puts on a glyph's own shape: where copied colors go onto shapes.
fn one_paint(p: &Params, copied: &Copied) -> Result<ShapeAttrs> {
    let mut paints: Vec<ShapeAttrs> = Vec::new();
    for paint in copied.shapes.iter().filter_map(attrs).map(paint_of) {
        if paint != ShapeAttrs::default() && !paints.contains(&paint) {
            paints.push(paint);
        }
    }
    match paints.as_slice() {
        [paint] => Ok(paint.clone()),
        [] => Err(p.bad("Colors Only: the copied drawing has no color")),
        _ => Err(p.bad("The copied drawing has several colors")),
    }
}

/// The drawings `glyph` is to get or have changed: for each master the whole new layer.
fn for_glyph(
    font: &Font,
    data: &glyphcraft_model::glyphdata::GlyphData,
    glyph: &Glyph,
    copied: &Copied,
    paint: Option<Option<&ShapeAttrs>>,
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
                    Copies::new(font, font, data).place(&glyph.name, [base], &mut layer);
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
            Some(Some(paint)) => repaint(&mut layer, paint),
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
    // `Some`: Colors Only, with the paint for a full-color drawing.
    let paint = match (colors_only, &copied.kind) {
        (false, _) => None,
        (true, ColorLayerKind::FullColor) => Some(Some(one_paint(&p, &copied)?)),
        (true, _) => Some(None),
    };
    let names = p.opt_glyphs("glyphs", font)?.filter(|names| !names.is_empty()).ok_or_else(|| p.bad("`glyphs` is required"))?;
    let data = s.glyph_data()?;
    s.edit("Paste", |font| {
        let (mut changed, mut skipped) = (Vec::new(), Vec::new());
        for name in &names {
            let Some(glyph) = font.glyph(name) else { continue };
            let made = crate::check_unlocked(glyph)
                .map_err(|e| e.to_string())
                .and_then(|()| for_glyph(font, &data, glyph, &copied, paint.as_ref().map(Option::as_ref)));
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
