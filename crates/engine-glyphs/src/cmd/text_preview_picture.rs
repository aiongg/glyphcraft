//! `textPreview.render`: a paragraph of Text Preview as a picture (rows `textPreview.render`,
//! `color.preview.textPreview`). The text is laid out as `textPreview.layout` lays it out ([`paragraph`]) and each
//! glyph is drawn from a compiled font: the document's master or static instance built as the export builds it
//! ([`crate::preview_font`]), or the font file given. The advances and the kerning are the document's, also where a
//! filter changes them.
//!
//! A location has no compiled font, and a document may not compile: those are drawn from the model's outlines without
//! colour, with a warning. A glyph the compiled font lacks, such as one that does not export, is drawn from its outline
//! too, without one.
//!
//! The picture holds the lines listed as far as they fit the renderer's limits; `nextLine` is where the next begins.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine as _;
use glyphcraft_geom::{Affine, BezPath, Point};
use glyphcraft_render::color::{ColorOptions, ColorRenderer, FrameBudget, GlyphRaster, Painted, composite};
use glyphcraft_render::{MAX_PIXELS, MAX_SIDE, Style, render_path};
use glyphcraft_textlayout::Direction;
use glyphcraft_textlayout::preview::Source;
use serde_json::{Value, json};
use skrifa::raw::{FontRef, TableProvider};

use super::preview::{PADDING, picture_size};
use super::preview_line::{Place, filled};
use super::stroke::OpenCorners;
use super::text_preview::{Paragraph, Shown, direction_name, paragraph};
use super::*;
use crate::params::Params;
use crate::preview_font::{DrawnFont, drawn_font};
use crate::preview_shapers::PreviewPlace;

/// Pixels per point.
const PIXELS_PER_POINT: std::ops::RangeInclusive<f64> = 0.25..=8.0;
const INK: [u8; 4] = [0, 0, 0, 255];
const PAPER: [u8; 4] = [255; 4];
/// Pixels of a colour glyph's image per pixel of an SVG picture.
const SVG_IMAGE_SCALE: f64 = 2.0;
/// Most bytes of images one SVG picture embeds; the colour glyphs after them are drawn as outlines.
const MAX_SVG_IMAGE_BYTES: usize = 8 << 20;
/// Most pixel operations the colour glyphs of one picture take; the ones after them are drawn as outlines.
const MAX_COLOR_WORK: u64 = 1 << 30;
/// Most pixels of colour glyphs laid over one PNG picture, eight times the largest picture; the ones after them are
/// drawn as outlines.
const MAX_LAID_PIXELS: u64 = 1 << 27;
/// Most outline segments one picture fills.
const MAX_SEGMENTS: usize = 4_000_000;
const TOO_MANY_LARGE: &str = "Some color glyphs are drawn as outlines: the picture holds too many large ones";
/// Most warnings one reply lists.
const MAX_WARNINGS: usize = 64;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "textPreview.render",
            "Render Text Preview",
            [],
            None,
            "{text: string (at most 1,000,000 characters), master?: id or name | instance?: name or index | location?: {axis tag: value} | font?: path of a compiled font file (one of them; default: the first master), face?: index (with `font`: a member of a collection, default 0), size?: points (4 to 1000, default 36), pixelsPerPoint?: number (0.25 to 8, default 1), lineLength?: number (default: 600 points at `size`), lineUnit?: \"units\" | \"em\" (thousandths of an em) | \"points\" (at `size`) (default \"units\"), direction?: \"default\" | \"ltr\" | \"rtl\" (default: the first letter's), orientation?: \"horizontal\" | \"vertical\", runs?: [{start, end, direction: \"ltr\" | \"rtl\"}] (character ranges with their own direction), features?: [tag, or -tag to switch a default off], script?: OpenType script tag, language?: OpenType language tag (`ROM`) or BCP 47 tag (`ro`), format?: \"png\" | \"svg\" (default \"png\"), color?: bool (default true; false draws every glyph as its outline), palette?: index (with `color`: a palette of the compiled font, default 0), firstLine?: number (default 0), lineCount?: number (default: as many as fit)} the text as a picture, black on white, laid out as `textPreview.layout` lays it out and drawn from the compiled font: the master or the static instance built as the export builds it, with its color tables, export switches, filters and Scale to UPM, an instance between masters from its own interpolated outlines, or the font file. A location, and a document that does not compile, are drawn from the document's outlines without color, with a warning. A character the font lacks leaves its room empty. `nextLine` is the line after the last one drawn → {format, width, height (pixels), scale: pixels per font unit, origin: [x, y] (the pixel at the layout's (0, 0)), direction, master, instance, file?: {path, face, family, style} (with `font`), compiled: bool (drawn from a compiled font), shaped, lineTotal, firstLine, nextLine, glyphs: number drawn, colorGlyphs: number of them drawn in color, warnings, png?: base64, svg?: string}",
            always,
            render
        )
        .files(const { &[FileParam::read("font")] }),
    ]
}

/// The font the paragraph is drawn from, or why there is none.
fn compiled_font(s: &mut Session, shown: &Shown) -> Result<std::result::Result<Arc<DrawnFont>, String>> {
    match shown {
        Shown::File(file) => Ok(Ok(Arc::clone(&file.drawn))),
        Shown::Place(Place::Master(m)) => drawn_font(s, &PreviewPlace::Master(m.clone())),
        Shown::Place(Place::Instance(i)) => drawn_font(s, &PreviewPlace::Instance(*i)),
        Shown::Place(Place::Location(_)) => Ok(Err("no font is compiled at a location".into())),
    }
}

/// How many palettes the font has; a font without colour still draws in palette 0.
fn palettes(font: &DrawnFont) -> usize {
    FontRef::new(&font.bytes).ok().and_then(|f| f.cpal().ok().map(|c| usize::from(c.num_palettes()))).unwrap_or(0).max(1)
}

/// What the lines from the paragraph's first one cover, in font units, y up.
struct Frame {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
    /// The line after the last one that fits.
    end: usize,
}

/// The lines that fit a picture at `scale` pixels per unit; the first one always counts.
fn frame(para: &Paragraph, scale: f64) -> Frame {
    let layout = &para.laid.layout;
    let height = if layout.line_height.is_finite() { layout.line_height.max(0.0) } else { 0.0 };
    let fits = |along: f64, across: f64| {
        let (w, h) = (along * scale + 2.0 * PADDING + 1.0, across * scale + 2.0 * PADDING + 1.0);
        w.max(h) <= f64::from(MAX_SIDE) && w * h <= MAX_PIXELS as f64
    };
    let first = para.lines.start;
    let (mut along, mut end) = (0.0f64, first);
    for l in para.lines.clone() {
        let length = para.length(l);
        let longer = if length.is_finite() { along.max(length) } else { along };
        if l > first && !fits(longer, height * ((l + 1 - first) as f64)) {
            break;
        }
        along = longer;
        end = l + 1;
    }
    let (from, to) = (first as f64 * height, end as f64 * height);
    match layout.direction {
        Direction::Vertical => {
            let edge = height / 2.0;
            Frame { left: edge - to, right: edge - from, top: 0.0, bottom: -along, end }
        }
        horizontal => {
            let (left, right) = if horizontal == Direction::Rtl { (-along, 0.0) } else { (0.0, along) };
            Frame { left, right, top: layout.ascender - from, bottom: layout.ascender - to, end }
        }
    }
}

/// The warnings of a picture: each once, at most [`MAX_WARNINGS`].
#[derive(Default)]
struct Warnings(Vec<String>);

impl Warnings {
    fn add(&mut self, text: String) {
        if self.0.len() < MAX_WARNINGS && !self.0.contains(&text) {
            self.0.push(text);
        }
    }
}

/// The pixels that may still be laid over a PNG picture. An SVG picture places its images without laying them.
struct LayRoom(u64);

impl LayRoom {
    /// Takes the pixels of an image, when there is room for them all.
    fn take(&mut self, width: u32, height: u32) -> bool {
        let left = self.0.checked_sub(u64::from(width) * u64::from(height));
        self.0 = left.unwrap_or(self.0);
        left.is_some()
    }
}

/// A colour glyph where it is drawn.
struct Colored {
    raster: Arc<GlyphRaster>,
    /// Its origin, in pixels.
    at: Point,
}

fn render(s: &mut Session, v: &Value) -> Result<Value> {
    let p = Params::new("textPreview.render", v)?;
    let svg = match p.opt_str("format")? {
        None | Some("png") => false,
        Some("svg") => true,
        Some(other) => return Err(p.bad(format!("`format` must be 'png' or 'svg', got '{}'", other.chars().take(16).collect::<String>()))),
    };
    let ratio = p.opt_f64("pixelsPerPoint")?.unwrap_or(1.0);
    if !PIXELS_PER_POINT.contains(&ratio) {
        return Err(p.bad("`pixelsPerPoint` must lie from 0.25 to 8"));
    }
    let color = p.bool_or("color", true)?;
    let para = paragraph(s, &p, color, false)?;
    let scale = para.size * ratio / para.units_per_em;
    let mut warnings = Warnings::default();
    if let Some(why) = para.message() {
        warnings.add(why);
    }

    let made = compiled_font(s, &para.shown)?;
    let mut renderer = match &made {
        Ok(font) => {
            if para.palette >= palettes(font) {
                return Err(p.bad(format!("the compiled font has no palette {}", para.palette)));
            }
            match ColorRenderer::new(Arc::clone(&font.bytes), &font.glyph_order) {
                Ok(renderer) => Some(renderer),
                Err(e) => {
                    warnings.add(format!("Drawn from the document's outlines, without color: {e}"));
                    None
                }
            }
        }
        Err(why) => {
            warnings.add(format!("Drawn from the document's outlines, without color: {why}"));
            None
        }
    };
    let compiled = renderer.is_some();
    // The text is laid out in the document's units; Scale to UPM gives the compiled font others.
    let to_layout = made.as_ref().ok().and_then(|font| font.units_per_em()).map_or(1.0, |upm| para.units_per_em / upm);

    let frame = frame(&para, scale);
    let (width, height) = ((frame.right - frame.left) * scale + 2.0 * PADDING, (frame.top - frame.bottom) * scale + 2.0 * PADDING);
    let (width, height) = picture_size(&p, width.ceil(), height.ceil())?;
    let origin = Point::new(PADDING - frame.left * scale, PADDING + frame.top * scale);
    let to_pixels = Affine::translate(origin.to_vec2()) * Affine::scale_non_uniform(scale, -scale);

    let drawn_scale = scale * to_layout;
    let options = ColorOptions {
        scale: if svg { drawn_scale * SVG_IMAGE_SCALE } else { drawn_scale },
        palette: u16::try_from(para.palette).unwrap_or(0),
        text_color: INK,
    };
    let mut budget = FrameBudget::new(MAX_COLOR_WORK);
    let corners = OpenCorners::of(&para.at.view);
    let cache = s.corner_cache.clone();
    let mut outlines: HashMap<&str, BezPath> = HashMap::new();
    let mut ink = BezPath::new();
    let mut segments = 0usize;
    let mut colored: Vec<Colored> = Vec::new();
    let mut glyphs = 0usize;
    // SVG: the bytes of the distinct images, and the glyphs whose image counts already.
    let mut images: HashMap<&str, bool> = HashMap::new();
    let mut image_bytes = 0usize;
    let mut lay_room = LayRoom(MAX_LAID_PIXELS);
    for d in para.drawn.iter().filter(|d| d.line < frame.end) {
        let name = match &d.source {
            Source::Glyph(name) => &**name,
            Source::Fallback(c) => {
                warnings.add(format!("no glyph has the character U+{:04X}", u32::from(*c)));
                continue;
            }
        };
        if !(d.x.is_finite() && d.y.is_finite()) {
            continue;
        }
        glyphs += 1;
        let gid = renderer.as_ref().and_then(|r| r.glyph_id(name));
        if let (true, Some(gid), Some(renderer)) = (color, gid, renderer.as_mut()) {
            match renderer.glyph(gid, &options, &mut budget) {
                Painted::Color(raster) => {
                    let image = &raster.image;
                    let room = if svg {
                        *images.entry(name).or_insert_with(|| {
                            let bytes = image.pixels.len();
                            let fits = image_bytes.saturating_add(bytes) <= MAX_SVG_IMAGE_BYTES;
                            image_bytes += if fits { bytes } else { 0 };
                            fits
                        })
                    } else {
                        lay_room.take(image.width, image.height)
                    };
                    if room {
                        for why in &raster.warnings {
                            warnings.add(format!("{name}: {why}"));
                        }
                        colored.push(Colored { raster, at: to_pixels * Point::new(d.x, d.y) });
                        continue;
                    }
                    warnings.add(if svg {
                        "Some color glyphs are drawn as outlines: their images are too large together for one SVG".into()
                    } else {
                        TOO_MANY_LARGE.into()
                    });
                }
                Painted::Plain => {}
                Painted::Refused(why) => warnings.add(format!("{name}: {why}")),
                Painted::Deferred => warnings.add(TOO_MANY_LARGE.into()),
            }
        }
        let outline = outlines.entry(name).or_insert_with(|| match (gid, renderer.as_ref()) {
            (Some(gid), Some(renderer)) => Affine::scale(to_layout) * renderer.outline(gid),
            _ => para
                .at
                .view
                .glyph(name)
                .and_then(|g| g.layer(&para.at.master))
                .map(|layer| filled(&para.at.view, &corners, &cache, name, layer))
                .unwrap_or_default(),
        });
        segments = segments.saturating_add(outline.elements().len());
        if segments > MAX_SEGMENTS {
            return Err(p.bad("the lines hold too many outline points to draw in one picture; ask for fewer lines"));
        }
        let place = Affine::translate((d.x, d.y));
        ink.extend(outline.elements().iter().map(|el| place * *el));
    }

    let (master, instance) = para.names();
    let layout = &para.laid.layout;
    let mut out = json!({
        "format": if svg { "svg" } else { "png" },
        "width": width,
        "height": height,
        "scale": scale,
        "origin": [origin.x, origin.y],
        "direction": direction_name(layout.direction),
        "master": master,
        "instance": instance,
        "compiled": compiled,
        "shaped": para.at.shaper.is_some(),
        "lineTotal": layout.lines.len(),
        "firstLine": para.lines.start,
        "nextLine": (frame.end < layout.lines.len()).then_some(frame.end),
        "glyphs": glyphs,
        "colorGlyphs": colored.len(),
        "warnings": warnings.0,
    });
    let (key, picture) = if svg {
        ("svg", svg_picture(ink, &colored, to_pixels, width, height).map_err(|e| p.bad(e))?)
    } else {
        let style = Style { ink: INK, background: PAPER, anti_alias: true };
        let mut image = render_path(&ink, to_pixels, width, height, &style).map_err(|e| p.bad(e.to_string()))?;
        for c in &colored {
            composite(&mut image, &c.raster, c.at.x.round() as i64, c.at.y.round() as i64);
        }
        ("png", encoded(&image.png().map_err(|e| p.bad(e.to_string()))?))
    };
    if let Some(map) = out.as_object_mut() {
        map.insert(key.into(), json!(picture));
        if let Shown::File(file) = &para.shown {
            map.insert("file".into(), file.json());
        }
    }
    Ok(out)
}

fn encoded(png: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(png)
}

/// The picture as SVG: the outlines as one path, and each distinct colour glyph as an image used where it stands.
fn svg_picture(mut ink: BezPath, colored: &[Colored], to_pixels: Affine, width: u32, height: u32) -> std::result::Result<String, String> {
    ink.apply_affine(to_pixels);
    let mut images = String::new();
    let mut uses = String::new();
    // The renderer keeps one sprite per glyph, but may draw it anew: sprites are told apart by their address, which
    // `colored` keeps alive.
    let mut ids: HashMap<*const GlyphRaster, usize> = HashMap::new();
    for c in colored {
        let next = ids.len();
        let id = match ids.entry(Arc::as_ptr(&c.raster)) {
            std::collections::hash_map::Entry::Occupied(known) => *known.get(),
            std::collections::hash_map::Entry::Vacant(free) => {
                let image = &c.raster.image;
                let png = encoded(&image.png().map_err(|e| e.to_string())?);
                let pixels = |v: f64| v / SVG_IMAGE_SCALE;
                images.push_str(&format!(
                    "<image id=\"g{next}\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" href=\"data:image/png;base64,{png}\"/>",
                    pixels(f64::from(c.raster.left)),
                    pixels(f64::from(c.raster.top)),
                    pixels(f64::from(image.width)),
                    pixels(f64::from(image.height)),
                ));
                *free.insert(next)
            }
        };
        uses.push_str(&format!("<use href=\"#g{id}\" x=\"{}\" y=\"{}\"/>", c.at.x, c.at.y));
    }
    let defs = if images.is_empty() { images } else { format!("<defs>{images}</defs>") };
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">{defs}<rect width=\"{width}\" height=\"{height}\" fill=\"#ffffff\"/><path d=\"{}\" fill=\"#000000\"/>{uses}</svg>",
        ink.to_svg()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_colour_glyphs_are_laid_up_to_a_limit() {
        // The largest sprites the renderer makes, one for each glyph of a long text.
        let side = 1448u32;
        assert!(u64::from(side) * u64::from(side) <= glyphcraft_render::color::MAX_GLYPH_PIXELS);
        let mut room = LayRoom(MAX_LAID_PIXELS);
        let laid = (0..5_000).filter(|_| room.take(side, side)).count();
        assert_eq!(laid, 64);
        assert!(room.take(40, 40), "a small one still has room");
        // Text of usual size is laid whole.
        let mut room = LayRoom(MAX_LAID_PIXELS);
        assert!((0..5_000).all(|_| room.take(100, 100)));
    }
}
