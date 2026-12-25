//! Strokes, masks and shape order as the compiler reads them (`docs/spec/03a-edit-view-drawing.md`
//! §§ 17–18, `compositing.shapesCombineInOrder`): a layer's outline is its shapes taken in order,
//! each stroked path expanded to its stroke outline and each mask applied to the shapes before it
//! ([`glyphcraft_pathops::composite`]). The editor's canvas draws the same outline.
//!
//! A path's stroke and mask are drawing attributes ([`ShapeAttrs`]) stored as the source's format
//! version states them; [`stroke_style`] and [`mask_mode`] read them. The axis a forced
//! axis-aligned cap uses has no model field and no known key in the reference format: it is kept
//! as a native extra entry ([`CAP_AXIS_KEY`]).
//!
//! [`resolve`] is [`Font::resolve`] with that composite in place of the shapes of every layer
//! that has a stroke or a mask; the compiler's later stages (decomposition, overlap removal) see
//! only contours and components. It also gives the glyphs of a master with linked metrics the
//! advances of the master it follows ([`metrics_layer`]), and the resolved parameters the underline
//! position a UFO's lib states for `post` ([`POST_UNDERLINE_POSITION`]).

use std::borrow::Cow;
use std::collections::HashMap;

use glyphcraft_geom::{BezPath, PathEl, Point};
use glyphcraft_model::alternates::normal_layer;
use glyphcraft_model::attach::fitted_glyph;
use glyphcraft_model::plist::{Number, Value as Plist};
use glyphcraft_model::smart::{MAX_SMART_DRAWS_PER_LAYER, component_shapes};
use glyphcraft_model::{
    Component, Dimension, Family, Font, Glyph, Layer, LayerSide, MAX_COMPONENT_DEPTH, MAX_COORDINATE, MAX_OUTLINE_ELEMENTS, ModelError, Resolved,
    Shape, ShapeAttrs, Target, ufo_instance,
};
use glyphcraft_pathops::{Cap, CapAxis, Join, LayerShape, MaskMode, StrokeStyle, composite};

/// The native extra key that holds the axis a path's axis-aligned caps are forced to (`x` or
/// `y`); without it the cap picks the nearer axis.
pub const CAP_AXIS_KEY: &str = "lineCapAxis";

/// The native extra key that names a mask's mode (`subtract` or `intersect`) whatever the
/// document's `.glyphs` version. Version 3 has no intersecting mask, so a version 3 document
/// needs it to keep one; without it the stored `mask` value decides.
pub const MASK_MODE_KEY: &str = "maskMode";

/// A stroke size or position as a number. A stored expression that is not a plain number cannot
/// be evaluated yet.
fn number(d: &Option<Dimension>, what: &str) -> Result<Option<f64>, String> {
    match d {
        None => Ok(None),
        Some(Dimension::Number(n)) => Ok(Some(*n)),
        Some(Dimension::Expression(e)) => match e.trim().parse::<f64>() {
            Ok(n) if n.is_finite() => Ok(Some(n)),
            _ => Err(format!("the {what} `{e}` is an expression, which cannot be evaluated yet")),
        },
    }
}

/// The `.glyphs` format version whose conventions the font's mask values
/// follow. A font that did not come from a `.glyphs` file is written as version 3, so it follows
/// version 3.
pub fn format_version(font: &Font) -> u32 {
    font.source.glyphs_version.unwrap_or(3)
}

/// The axis a path's axis-aligned caps are forced to.
pub fn cap_axis(attrs: &ShapeAttrs) -> CapAxis {
    attrs.extra.get(Family::Native, CAP_AXIS_KEY).and_then(Plist::as_str).and_then(CapAxis::from_name).unwrap_or_default()
}

/// The stroke that `attrs` describe, or `None`
/// when there is no stroke width or it is 0 or less. Unknown join and cap codes read as miter
/// and butt.
pub fn stroke_style(attrs: &ShapeAttrs) -> Result<Option<StrokeStyle>, String> {
    let Some(width) = number(&attrs.stroke_width, "stroke width")? else { return Ok(None) };
    if width <= 0.0 {
        return Ok(None);
    }
    let height = number(&attrs.stroke_height, "stroke height")?.unwrap_or(width);
    // No stored position is a centred stroke in every format version.
    let position = number(&attrs.stroke_pos, "stroke position")?.unwrap_or(0.0);
    let cap = |code: Option<u8>| code.and_then(Cap::from_code).unwrap_or_default();
    Ok(Some(StrokeStyle {
        width,
        height,
        position,
        join: attrs.line_join.and_then(Join::from_code).unwrap_or_default(),
        cap_start: cap(attrs.line_cap_start),
        cap_end: cap(attrs.line_cap_end),
        cap_axis: cap_axis(attrs),
        fill: attrs.fill,
    }))
}

/// What a shape with `attrs` does as a mask, if it is one.
pub fn mask_mode(attrs: &ShapeAttrs, glyphs_version: u32) -> Option<MaskMode> {
    let mode = attrs.mask.and_then(|code| MaskMode::from_code(code, glyphs_version))?;
    match attrs.extra.get(Family::Native, MASK_MODE_KEY).and_then(Plist::as_str) {
        Some("intersect") => Some(MaskMode::Intersect),
        Some("subtract") => Some(MaskMode::Subtract),
        _ => Some(mode),
    }
}

/// Does any of `shapes` have a stroke or act as a mask? A stroke that cannot be read counts: the
/// composite reports it.
pub fn has_strokes_or_masks(shapes: &[Shape], glyphs_version: u32) -> bool {
    shapes.iter().any(|s| match s {
        Shape::Path(p) => {
            p.info.attrs.reverse_paths || mask_mode(&p.info.attrs, glyphs_version).is_some() || !matches!(stroke_style(&p.info.attrs), Ok(None))
        }
        Shape::Component(c) => mask_mode(&c.info.attrs, glyphs_version).is_some(),
        Shape::Image(_) | Shape::Raw(_) => false,
    })
}

/// The final outline of `layer`'s foreground: its shapes in order, each stroked path expanded to
/// its stroke outline, each mask applied to the shapes before it, components resolved on the
/// layer's master (their own strokes and masks applied). A layer without strokes or masks gives
/// its contours as they are. This is what the canvas draws in black and what export compiles
/// before overlap removal.
pub fn layer_outline(font: &Font, layer: &Layer) -> Result<Vec<BezPath>, String> {
    shapes_outline(font, layer.parts(LayerSide::Foreground).shapes, &layer.master)
}

/// [`layer_outline`] for a list of shapes on `master` (a layer's background, for one).
pub fn shapes_outline(font: &Font, shapes: &[Shape], master: &str) -> Result<Vec<BezPath>, String> {
    let mut composer = Composer { font, master, memo: HashMap::new(), budget: MAX_OUTLINE_ELEMENTS, trim: None, shown: None, settings: None };
    composer.shapes(shapes, 0, None)
}

/// [`layer_outline`] as the canvas draws the layer one edits: each component by its own settings, as
/// [`Font::component_outline`] reads them (the values of a smart component, the layer or the location it is pinned to).
/// A build applies those before it comes to [`layer_outline`].
pub fn drawn_outline(font: &Font, layer: &Layer) -> Result<Vec<BezPath>, String> {
    drawn_shapes(font, layer.parts(LayerSide::Foreground).shapes, &layer.master)
}

/// [`drawn_outline`] for a list of shapes on `master` (a layer's background, for one).
pub fn drawn_shapes(font: &Font, shapes: &[Shape], master: &str) -> Result<Vec<BezPath>, String> {
    let settings = Some(MAX_SMART_DRAWS_PER_LAYER);
    let mut composer = Composer { font, master, memo: HashMap::new(), budget: MAX_OUTLINE_ELEMENTS, trim: None, shown: None, settings };
    composer.shapes(shapes, 0, None)
}

/// The whole number of units a line needs to be away so that nothing which reaches `distance` crosses it. What is left of
/// the arithmetic of a curve is no part of a unit.
pub fn outward(distance: f64) -> f64 {
    (distance - 1e-6).ceil()
}

/// [`shown_layer_outline`] of `glyph`'s layer of `master`; empty when it has none.
pub fn shown_outline(font: &Font, glyph: &Glyph, master: &str) -> Result<BezPath, ModelError> {
    glyph.layer(master).map_or_else(|| Ok(BezPath::new()), |layer| shown_layer_outline(font, glyph, layer))
}

/// The outline of `layer` of `glyph` wherever a letter is shown: as [`Font::layer_outline_of`] reads it (corners and caps
/// fitted, smart components drawn), with the strokes, masks and reversed paths of the glyph and of its parts applied as in
/// a build. Paths whose strokes or masks cannot be applied show as they are.
pub fn shown_layer_outline(font: &Font, glyph: &Glyph, layer: &Layer) -> Result<BezPath, ModelError> {
    let mut shown = Shown { styled: HashMap::new(), smart_draws: MAX_SMART_DRAWS_PER_LAYER };
    if shown.styled_shapes(font, &layer.shapes, 0) {
        let mut composer = Composer {
            font,
            master: &layer.master,
            memo: HashMap::new(),
            budget: MAX_OUTLINE_ELEMENTS,
            trim: None,
            shown: Some(shown),
            settings: None,
        };
        if let Ok(parts) = composer.layer(&glyph.name, layer, &fitted(font, glyph, layer), 0) {
            return Ok(parts.into_iter().fold(BezPath::new(), |mut all, part| {
                all.extend(part);
                all
            }));
        }
    }
    font.layer_outline_of(glyph, layer)
}

/// The shapes of `layer` of `glyph` with its corner components, caps and other attachments fitted.
fn fitted<'a>(font: &Font, glyph: &Glyph, layer: &'a Layer) -> Cow<'a, [Shape]> {
    let at = glyph.layers.iter().position(|l| std::ptr::eq(l, layer));
    let shapes = at.filter(|_| !layer.info.hints.is_empty()).and_then(|at| fitted_glyph(font, glyph).into_iter().find(|(i, _)| *i == at));
    shapes.map_or(Cow::Borrowed(layer.shapes.as_slice()), |(_, shapes)| Cow::Owned(shapes))
}

/// What [`shown_layer_outline`] knows of the parts of a glyph.
struct Shown {
    /// Whether a glyph, or a part of it, has a stroke, a mask or a reversed path.
    styled: HashMap<String, bool>,
    /// The smart components that may still be drawn.
    smart_draws: usize,
}

impl Shown {
    fn styled_shapes(&mut self, font: &Font, shapes: &[Shape], depth: usize) -> bool {
        has_strokes_or_masks(shapes, format_version(font))
            || shapes.iter().any(|s| matches!(s, Shape::Component(c) if self.styled_glyph(font, &c.glyph, depth)))
    }

    fn styled_glyph(&mut self, font: &Font, name: &str, depth: usize) -> bool {
        if let Some(known) = self.styled.get(name) {
            return *known;
        }
        let Some(glyph) = font.glyph(name).filter(|_| depth < MAX_COMPONENT_DEPTH) else { return false };
        // A glyph that refers back to itself ends here.
        self.styled.insert(name.to_string(), false);
        let styled = glyph.layers.iter().any(|l| self.styled_shapes(font, &l.shapes, depth + 1));
        self.styled.insert(name.to_string(), styled);
        styled
    }
}

/// The contours of `path`, one by one.
fn contours(path: &BezPath) -> Vec<BezPath> {
    let mut out: Vec<BezPath> = Vec::new();
    for el in path.elements() {
        match out.last_mut().filter(|_| !matches!(el, PathEl::MoveTo(_))) {
            Some(contour) => contour.push(*el),
            None => out.push(BezPath::from_vec(vec![*el])),
        }
    }
    out
}

/// What [`trimmed_outline`] does to drawn paths: `(glyph, layer, shape, paths)` gives the paths to
/// use. `shape` is the index of the path in the layer that `paths` draws; `None` when `paths` is the
/// whole drawing of the layer, components included.
pub type Trim<'a> = dyn FnMut(&str, &Layer, Option<usize>, Vec<BezPath>) -> Vec<BezPath> + 'a;

/// [`drawn_outline`] of `layer` of `glyph`, with `trim` applied where a build trims contours: to
/// each path of a glyph compiled as paths and components, before a component places it, and to the
/// whole drawing of a glyph compiled as one composite (one with strokes, masks or reversed paths).
pub fn trimmed_outline(font: &Font, glyph: &str, layer: &Layer, trim: &mut Trim<'_>) -> Result<Vec<BezPath>, String> {
    let settings = Some(MAX_SMART_DRAWS_PER_LAYER);
    let mut composer =
        Composer { font, master: &layer.master, memo: HashMap::new(), budget: MAX_OUTLINE_ELEMENTS, trim: Some(trim), shown: None, settings };
    composer.layer(glyph, layer, layer.parts(LayerSide::Foreground).shapes, 0)
}

/// [`Font::resolve`] with each layer that has a stroke or a mask drawn as [`layer_outline`]: such
/// a glyph becomes contours only. A layer whose composite cannot be made keeps its shapes as they
/// are, with a note naming the glyph.
pub fn resolve(font: &Font, target: &Target) -> Result<Resolved, ModelError> {
    let version = format_version(font);
    let mut notes = Vec::new();
    let mut resolved = font.resolve_drawn(target, &mut |glyph: &Glyph, layer: &Layer| {
        if !has_strokes_or_masks(&layer.shapes, version) {
            return None;
        }
        match layer_outline(font, layer) {
            Ok(outline) => Some(Ok(outline)),
            Err(e) => {
                notes.push(format!("glyph `{}`: its strokes and masks were not applied ({e}); its paths were compiled as they are", glyph.name));
                None
            }
        }
    })?;
    resolved.notes.extend(notes);
    if let Target::Instance(index) = *target {
        public_instance_info(font, index, &mut resolved);
    }
    link_metrics(font, &mut resolved);
    public_underline(font, &mut resolved);
    Ok(resolved)
}

/// The lib key of the underline position in `post`, the top of the line, where
/// `postscriptUnderlinePosition`, its centre, is what `CFF ` holds. [`resolve`] passes it on as a
/// parameter of this name.
pub const POST_UNDERLINE_POSITION: &str = "public.openTypePostUnderlinePosition";
/// The underline thickness of a font that states none.
const UNDERLINE_THICKNESS: f64 = 50.0;
/// The underline position ufo2ft gives a UFO that states none, as a share of the em; the UFO
/// reader stores it.
const UFO_UNDERLINE_POSITION: f64 = -0.075;

/// Passes the drawn master's [`POST_UNDERLINE_POSITION`] on. A UFO that states no other position
/// gets its `CFF ` position from it, half a line lower (ufo2ft's `setupTable_CFF`, MIT License).
fn public_underline(font: &Font, resolved: &mut Resolved) {
    let Ok(master) = font.master(&resolved.master) else { return };
    let Some(top) = master.user_data.get(POST_UNDERLINE_POSITION).and_then(crate::info::float) else { return };
    let Some(value) = Number::float(top) else { return };
    let stated = resolved.params.get("underlinePosition").and_then(crate::info::float);
    let filled_in = stated.is_none_or(|v| (v - f64::from(resolved.units_per_em) * UFO_UNDERLINE_POSITION).abs() < 1e-6);
    if filled_in && ufo_instance::read_from_ufo(font, master) && !ufo_instance::file_has(master, "postscriptUnderlinePosition") {
        let thickness = resolved.params.get("underlineThickness").and_then(crate::info::float).unwrap_or(UNDERLINE_THICKNESS);
        if let Some(center) = Number::float(top - thickness / 2.0) {
            resolved.params.set("underlinePosition", Plist::Number(center));
        }
    }
    resolved.params.set(POST_UNDERLINE_POSITION, Plist::Number(value));
}

/// The `public.fontInfo` overrides of the static instance at `index` (ufo2ft's
/// `_generate_instance_info`): the designspace's, under the names the instance states itself, then
/// the instance's own over everything.
fn public_instance_info(font: &Font, index: usize, resolved: &mut Resolved) {
    use glyphcraft_model::ufo_instance::{PUBLIC_FONT_INFO, apply_public_font_info};
    let Some(inst) = font.instances.get(index).filter(|i| i.kind.is_none()) else { return };
    let mut skipped = Vec::new();
    if let Some(info) = font.info.user_data.get(PUBLIC_FONT_INFO) {
        let states = |property: &str, param: &str| inst.properties.get(property).is_some() || inst.params.get(param).is_some();
        let mut keep = Vec::new();
        for (key, property, param) in [
            ("familyName", "familyNames", "familyName"),
            ("postscriptFontName", "postscriptFontName", "postscriptFontName"),
            ("styleMapFamilyName", "styleMapFamilyNames", "styleMapFamilyName"),
            ("styleMapStyleName", "styleMapStyleNames", "styleMapStyleName"),
        ] {
            if states(property, param) {
                keep.push(key);
            }
        }
        if !inst.name.is_empty() || inst.properties.get("styleNames").is_some() {
            keep.push("styleName");
        }
        skipped.extend(apply_public_font_info(info, resolved, &keep));
    }
    if let Some(info) = inst.user_data.get(PUBLIC_FONT_INFO) {
        skipped.extend(apply_public_font_info(info, resolved, &[]));
    }
    resolved.notes.extend(public_info_note(skipped));
}

/// The warning about the `public.fontInfo` keys `skipped`, when there are any.
pub(crate) fn public_info_note(mut skipped: Vec<String>) -> Option<String> {
    skipped.truncate(20);
    (!skipped.is_empty()).then(|| format!("public.fontInfo keys that were not applied: {}", skipped.join(", ")))
}

/// The layer that gives `glyph` its advances in the master `master`, and the glyph's own there. The first is the glyph's layer
/// of the master that `master` takes its metrics from ([`glyphcraft_spacing::metrics_source`]), or its own when that master
/// has none for it. Both are the ones with the normal drawing ([`normal_layer`]), also in a font that is not in plain form.
fn advance_layers<'a>(font: &Font, glyph: &'a Glyph, master: &str) -> Option<(&'a Layer, &'a Layer)> {
    let own = normal_layer(glyph, master)?;
    let source = glyphcraft_spacing::metrics_source(font, master).and_then(|source| normal_layer(glyph, &source.id));
    Some((source.unwrap_or(own), own))
}

/// The layer whose width, vertical width and vertical origin a compile of `layer` uses. For a
/// master layer that is the one of the master it takes its metrics from, or the glyph's own where
/// that master has none for it, each the one with the normal drawing. Every other layer,
/// intermediate layers included, keeps its own (fontc `glyphs2fontir/src/source.rs`).
pub fn metrics_layer<'a>(font: &Font, glyph: &'a Glyph, layer: &'a Layer) -> &'a Layer {
    if !layer.is_master_layer() {
        return layer;
    }
    advance_layers(font, glyph, &layer.master).map_or(layer, |(source, _)| source)
}

/// The vertical width and the vertical origin a compile uses for `glyph` in the master `master`, where a layer states them:
/// those of its [`metrics_layer`], and the glyph's own for one that is not stated there, as fontc does.
pub fn stated_vertical(font: &Font, glyph: &Glyph, master: &str) -> (Option<f64>, Option<f64>) {
    let Some((source, own)) = advance_layers(font, glyph, master) else { return (None, None) };
    (source.info.vert_width.or(own.info.vert_width), source.info.vert_origin.or(own.info.vert_origin))
}

/// Gives each resolved glyph the width of its [`metrics_layer`] and its [`stated_vertical`] metrics.
fn link_metrics(font: &Font, resolved: &mut Resolved) {
    if glyphcraft_spacing::metrics_source(font, &resolved.master).is_none_or(|s| s.id == resolved.master) {
        return;
    }
    for out in &mut resolved.glyphs {
        let Some(glyph) = font.glyph(&out.name) else { continue };
        let Some(own) = glyph.layer(&resolved.master) else { continue };
        out.width = metrics_layer(font, glyph, own).width;
        (out.vert_width, out.vert_origin) = stated_vertical(font, glyph, &resolved.master);
    }
}

/// Resolves components once per base glyph and charges every outline it hands out against a
/// budget, so nested components cannot multiply the work.
struct Composer<'f, 't, 'd> {
    font: &'f Font,
    master: &'f str,
    memo: HashMap<String, Vec<BezPath>>,
    budget: usize,
    trim: Option<&'t mut Trim<'d>>,
    /// Set for a drawing on the screen, where the font's attachments and smart components are not yet part of its paths.
    shown: Option<Shown>,
    /// Set for the drawing of the layer one edits: components follow their own settings, and this many smart ones may
    /// still be drawn. Everything else is as in a build.
    settings: Option<usize>,
}

impl Composer<'_, '_, '_> {
    /// The drawing of `shapes`, those of `layer` of `glyph`, trimmed when there is a [`Trim`].
    fn layer(&mut self, glyph: &str, layer: &Layer, shapes: &[Shape], depth: usize) -> Result<Vec<BezPath>, String> {
        if self.trim.is_none() || !has_strokes_or_masks(shapes, format_version(self.font)) {
            return self.shapes(shapes, depth, Some((glyph, layer)));
        }
        // A composite takes its components as they are drawn and is trimmed as a whole.
        let mut whole = Composer {
            font: self.font,
            master: self.master,
            memo: HashMap::new(),
            budget: self.budget,
            trim: None,
            shown: None,
            settings: self.settings,
        };
        let drawn = whole.shapes(shapes, depth, None)?;
        self.budget = whole.budget;
        self.settings = whole.settings;
        Ok(match self.trim.as_mut() {
            Some(trim) => trim(glyph, layer, None, drawn),
            None => drawn,
        })
    }

    /// The drawing of `shapes`; `own` names the glyph and layer whose paths are trimmed one by one.
    fn shapes(&mut self, shapes: &[Shape], depth: usize, own: Option<(&str, &Layer)>) -> Result<Vec<BezPath>, String> {
        let version = format_version(self.font);
        let mut list = Vec::with_capacity(shapes.len());
        for (index, shape) in shapes.iter().enumerate() {
            let (outline, attrs, stroke) = match shape {
                Shape::Path(p) => {
                    let (mut outline, stroke) = crate::thickness::path_shape(p, stroke_style(&p.info.attrs)?)?;
                    if p.info.attrs.reverse_paths {
                        outline = outline.iter().map(BezPath::reverse_subpaths).collect();
                    }
                    if let (Some(trim), Some((glyph, layer))) = (self.trim.as_mut(), own) {
                        outline = trim(glyph, layer, Some(index), outline);
                    }
                    (outline, &p.info.attrs, stroke)
                }
                Shape::Component(c) => (self.component(c, depth)?, &c.info.attrs, None),
                Shape::Image(_) | Shape::Raw(_) => continue,
            };
            let elements: usize = outline.iter().map(|p| p.elements().len()).sum();
            self.budget = self.budget.checked_sub(elements).ok_or_else(|| format!("the outline has more than {MAX_OUTLINE_ELEMENTS} elements"))?;
            list.push(LayerShape { outline, stroke, mask: mask_mode(attrs, version) });
        }
        composite(&list).map_err(|e| e.to_string())
    }

    /// The drawing of `c` where its own settings make it another than its glyph's in this master, placed. `None` for
    /// every other component, and in a drawing that does not read them.
    fn by_settings(&mut self, c: &Component, depth: usize) -> Result<Option<Vec<BezPath>>, String> {
        let font = self.font;
        let Some(smart_draws) = &mut self.settings else { return Ok(None) };
        let Some(base) = font.glyph(&c.glyph) else { return Ok(None) };
        if let Ok(Some(shapes)) = component_shapes(font, c, self.master, smart_draws) {
            let drawn = self.shapes(&shapes, depth + 1, None)?;
            return Ok(Some(match (self.trim.as_mut(), base.layer(self.master)) {
                (Some(trim), Some(layer)) => trim(&c.glyph, layer, None, drawn),
                _ => drawn,
            }));
        }
        if c.location().is_none() && c.pinned_layer(base).is_none() {
            return Ok(None);
        }
        let drawn = font.component_outline(c, self.master).map_err(|e| e.to_string())?;
        // As below: a mirrored component keeps the direction of its contours.
        let turned = (c.affine().determinant() < 0.0) != c.is_reversed();
        Ok(Some(contours(&if turned { drawn.reverse_subpaths() } else { drawn })))
    }

    fn component(&mut self, c: &Component, depth: usize) -> Result<Vec<BezPath>, String> {
        if depth >= MAX_COMPONENT_DEPTH {
            return Err(format!("components nest more than {MAX_COMPONENT_DEPTH} deep (a component refers back to its own glyph?)"));
        }
        let affine = c.affine();
        if !affine.as_coeffs().iter().all(|v| v.is_finite()) {
            return Err("a component transform is not a number".into());
        }
        if let Some(shown) = &mut self.shown {
            if !shown.styled_glyph(self.font, &c.glyph, depth) {
                return self.font.component_outline(c, self.master).map(|part| contours(&part)).map_err(|e| e.to_string());
            }
            if let Ok(Some(shapes)) = component_shapes(self.font, c, self.master, &mut shown.smart_draws) {
                return self.shapes(&shapes, depth + 1, None);
            }
        }
        if let Some(drawn) = self.by_settings(c, depth)? {
            return Ok(drawn);
        }
        let base = match self.memo.get(&c.glyph) {
            Some(outline) => outline.clone(),
            None => {
                let font = self.font;
                let glyph = font.glyph(&c.glyph).ok_or_else(|| format!("a component refers to `{}`, which is not in the font", c.glyph))?;
                let outline = match glyph.layer(self.master) {
                    Some(layer) if self.shown.is_some() => self.layer(&c.glyph, layer, &fitted(font, glyph, layer), depth + 1)?,
                    Some(layer) => self.layer(&c.glyph, layer, &layer.shapes, depth + 1)?,
                    None => Vec::new(),
                };
                self.memo.insert(c.glyph.clone(), outline.clone());
                outline
            }
        };
        let mut out = Vec::with_capacity(base.len());
        for mut p in base {
            p.apply_affine(affine);
            if !within_limits(&p) {
                return Err(format!("a component of `{}` puts points beyond ±{MAX_COORDINATE}", c.glyph));
            }
            // A mirrored component keeps the direction of its contours, as in `preflight::transformed`.
            out.push(if (affine.determinant() < 0.0) != c.is_reversed() { p.reverse_subpaths() } else { p });
        }
        Ok(out)
    }
}

fn within_limits(p: &BezPath) -> bool {
    let ok = |q: &Point| q.is_finite() && q.x.abs() <= MAX_COORDINATE && q.y.abs() <= MAX_COORDINATE;
    p.elements().iter().all(|el| match el {
        PathEl::MoveTo(a) | PathEl::LineTo(a) => ok(a),
        PathEl::QuadTo(a, b) => ok(a) && ok(b),
        PathEl::CurveTo(a, b, c) => ok(a) && ok(b) && ok(c),
        PathEl::ClosePath => true,
    })
}
