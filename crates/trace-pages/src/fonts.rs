//! The fonts a page is compared with to name its letters: the typefaces of the app and the open font. This is the only
//! place that chooses them.

use std::sync::Arc;

use egui::Ui;
use egui::epaint::text::FontData;
use glyphcraft_geom::{BezPath, Shape as _};
use glyphcraft_kit::Cx;
use glyphcraft_scan::reading::Reading;
use glyphcraft_scan::scripts::Script;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider as _};

/// What the window has at hand; the outlines are drawn beside it.
#[derive(Clone, Default)]
pub struct Fonts {
    faces: Vec<Arc<FontData>>,
    /// The letters of the open font.
    own: Vec<(&'static str, Arc<BezPath>)>,
    own_height: f64,
}

/// The one character a font has a ligature under.
fn ligature(name: &str) -> Option<char> {
    Some(match name {
        "ff" => '\u{FB00}',
        "fi" => '\u{FB01}',
        "fl" => '\u{FB02}',
        "ffi" => '\u{FB03}',
        "ffl" => '\u{FB04}',
        _ => return None,
    })
}

fn code(name: &str) -> Option<char> {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(one), None) => Some(one),
        _ => ligature(name),
    }
}

impl Fonts {
    pub fn gather(ui: &Ui, cx: &Cx<'_>, script: Script) -> Fonts {
        let faces = ui.ctx().fonts(|fonts| fonts.definitions().font_data.values().map(Arc::clone).collect());
        let mut fonts = Fonts { faces, ..Fonts::default() };
        if let (Some(doc), Some(master)) = (cx.doc(), cx.master()) {
            let outline = |of: char| {
                let glyph = doc.font.glyphs.iter().find(|glyph| glyph.unicodes.contains(&u32::from(of)))?;
                cx.letters.outline(doc, &glyph.name, master).filter(|path| !path.elements().is_empty())
            };
            if let Some(measure) = outline(script.measure()) {
                fonts.own_height = measure.bounding_box().y1;
                fonts.own = script.letters().filter_map(|name| Some((name, outline(code(name)?)?))).collect();
            }
        }
        fonts
    }

    /// Gives the reading the letters of every font that has the script.
    pub fn hand_to(&self, reading: &mut Reading, script: Script) {
        let mut number = 0;
        for face in &self.faces {
            if let Some((height, letters)) = drawn(face, script) {
                reading.compare_with(number, height, letters);
                number += 1;
            }
        }
        if self.own_height > 0.0 {
            reading.compare_with(number, self.own_height, self.own.iter().map(|(name, path)| (*name, vec![path.as_ref().clone()])));
        }
    }
}

fn drawn(face: &FontData, script: Script) -> Option<(f64, Vec<(&'static str, Vec<BezPath>)>)> {
    let font = FontRef::from_index(face.font.as_ref().as_ref(), face.index).ok()?;
    let outlines = font.outline_glyphs();
    let letter = |of: char| {
        let mut pen = Pen::default();
        outlines.get(font.charmap().map(of)?)?.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).ok()?;
        (!pen.0.elements().is_empty()).then_some(pen.0)
    };
    let height = letter(script.measure())?.bounding_box().y1;
    let letters = script.letters().filter_map(|name| Some((name, vec![letter(code(name)?)?]))).collect();
    (height > 0.0).then_some((height, letters))
}

#[derive(Default)]
struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(cx), f64::from(cy)), (f64::from(x), f64::from(y)));
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.0.curve_to((f64::from(ax), f64::from(ay)), (f64::from(bx), f64::from(by)), (f64::from(x), f64::from(y)));
    }

    fn close(&mut self) {
        self.0.close_path();
    }
}
