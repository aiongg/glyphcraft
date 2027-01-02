//! The views of the color tables: the glyphs in their colors and the palettes. A gradient is painted in its first color.

use skrifa::color::{Brush, ColorPainter, CompositeMode, Transform};
use skrifa::raw::TableProvider;
use skrifa::raw::types::BoundingBox;

use super::*;

/// The most layers painted for one glyph, and the most color glyphs.
const MOST_LAYERS: usize = 64;
const MOST_COLOR_GLYPHS: usize = 4_000;
/// The color of the text, for layers that take it.
const FOREGROUND: [u8; 4] = [0x1d, 0x1f, 0x22, 0xff];

fn palette(face: &Face<'_>, index: usize) -> Vec<[u8; 4]> {
    let Ok(cpal) = face.font.cpal() else { return Vec::new() };
    let entries = usize::from(cpal.num_palette_entries()).min(1_000);
    let Some(first) = cpal.color_record_indices().get(index).map(|at| usize::from(at.get())) else { return Vec::new() };
    let Some(Ok(records)) = cpal.color_records_array() else { return Vec::new() };
    records.iter().skip(first).take(entries).map(|record| [record.red(), record.green(), record.blue(), record.alpha()]).collect()
}

pub(super) fn palettes(face: &Face<'_>) -> std::result::Result<View, String> {
    let cpal = face.font.cpal().map_err(read_error)?;
    let mut view = View::new("rows");
    for index in 0..usize::from(cpal.num_palettes()).min(256) {
        let colors = palette(face, index);
        if !face.spend(colors.len()) {
            view.capped = true;
            break;
        }
        let name = format!("Palette {}", index + 1);
        view.push(name.clone(), name, "", Entry { colors, ..Entry::default() });
    }
    Ok(view)
}

/// Gathers the shapes a color glyph is painted with: each outline that clips, with the transform it is under, in the color
/// that fills it.
struct Layers<'f, 'a> {
    face: &'f Face<'a>,
    colors: Vec<[u8; 4]>,
    transforms: Vec<[f32; 6]>,
    clips: Vec<Option<(u32, [f32; 6])>>,
    placed: Vec<Placed>,
}

const SAME: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

impl Layers<'_, '_> {
    fn now(&self) -> [f32; 6] {
        self.transforms.last().copied().unwrap_or(SAME)
    }

    fn color(&self, index: u16, alpha: f32) -> [u8; 4] {
        let mut color = if index == 0xFFFF { FOREGROUND } else { self.colors.get(usize::from(index)).copied().unwrap_or(FOREGROUND) };
        color[3] = (f32::from(color[3]) * alpha.clamp(0.0, 1.0)) as u8;
        color
    }
}

/// `path` with every point mapped by the transform `[xx, yx, xy, yy, dx, dy]`.
fn mapped(path: &str, m: [f32; 6]) -> String {
    if m == SAME {
        return path.to_owned();
    }
    let [xx, yx, xy, yy, dx, dy] = m;
    let mut out = String::with_capacity(path.len());
    for part in path.split_inclusive(|c: char| c.is_ascii_uppercase()).flat_map(|part| {
        let split = part.find(|c: char| c.is_ascii_uppercase()).unwrap_or(part.len());
        let (numbers, letter) = part.split_at(split);
        [numbers, letter]
    }) {
        if part.starts_with(|c: char| c.is_ascii_uppercase()) {
            out.push_str(part);
            continue;
        }
        let numbers: Vec<f32> = part.split(' ').filter_map(|n| n.parse().ok()).collect();
        for (at, point) in numbers.chunks_exact(2).enumerate() {
            let &[x, y] = point else { continue };
            if at > 0 {
                out.push(' ');
            }
            out.push_str(&format!("{} {}", xx * x + xy * y + dx, yx * x + yy * y + dy));
        }
    }
    out
}

impl ColorPainter for Layers<'_, '_> {
    fn push_transform(&mut self, t: Transform) {
        let [a, b, c, d, e, f] = self.now();
        let next =
            [a * t.xx + c * t.yx, b * t.xx + d * t.yx, a * t.xy + c * t.yy, b * t.xy + d * t.yy, a * t.dx + c * t.dy + e, b * t.dx + d * t.dy + f];
        self.transforms.push(next);
    }

    fn pop_transform(&mut self) {
        self.transforms.pop();
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let now = self.now();
        self.clips.push(Some((glyph_id.to_u32(), now)));
    }

    fn push_clip_box(&mut self, _clip_box: BoundingBox<f32>) {
        self.clips.push(None);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        if self.placed.len() >= MOST_LAYERS || !self.face.spend(1) {
            return;
        }
        let color = match brush {
            Brush::Solid { palette_index, alpha } => self.color(palette_index, alpha),
            Brush::LinearGradient { color_stops, .. } | Brush::RadialGradient { color_stops, .. } | Brush::SweepGradient { color_stops, .. } => {
                color_stops.first().map_or(FOREGROUND, |stop| self.color(stop.palette_index, stop.alpha))
            }
        };
        let Some(&(gid, transform)) = self.clips.iter().rev().flatten().next() else { return };
        let path: Rc<str> = mapped(&self.face.drawn(gid).0, transform).into();
        self.placed.push(Placed { gid, x: 0.0, y: 0.0, paint: Some((color, path)) });
    }

    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
}

pub(super) fn glyphs(face: &Face<'_>) -> std::result::Result<View, String> {
    face.font.colr().map_err(read_error)?;
    let colors = palette(face, 0);
    let color_glyphs = face.font.color_glyphs();
    let mut view = View::new("tiles");
    for gid in 0..face.glyphs {
        if view.items.len() >= MOST_COLOR_GLYPHS || !face.spend(1) {
            view.capped = true;
            break;
        }
        let Some(glyph) = color_glyphs.get(GlyphId::new(gid)) else { continue };
        let mut layers = Layers { face, colors: colors.clone(), transforms: Vec::new(), clips: Vec::new(), placed: Vec::new() };
        // A glyph that cannot be painted to its end shows the layers it got.
        let _ = glyph.paint(LocationRef::default(), &mut layers);
        let name = face.name(gid);
        let sub = count_layers(layers.placed.len());
        let pic = Pic { glyphs: layers.placed, width: face.advance(gid), ..Pic::default() };
        view.push(name.clone(), name, "", Entry { sub, pics: vec![pic], ..Entry::default() });
    }
    Ok(view)
}

fn count_layers(n: usize) -> String {
    match n {
        1 => "1 layer".to_owned(),
        _ => format!("{n} layers"),
    }
}
