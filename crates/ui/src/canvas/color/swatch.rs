//! The colors of a font as swatches and pickers take them. They are the font's, not the window's: no theme changes them.

use craft::color_ui::ui::PickedColor;
use craft::theme::Srgba;
use egui::Color32;
use glyphcraft_engine::color::Rgba;
use glyphcraft_model::Color;

/// What new rows of a palette begin with, one after the other, so that a new color layer can be told from the last one.
const FIRST: [Rgba; 8] = [
    Rgba::new(0xe5, 0x48, 0x4d, 0xff),
    Rgba::new(0x3e, 0x8b, 0xff, 0xff),
    Rgba::new(0xf5, 0xb3, 0x01, 0xff),
    Rgba::new(0x30, 0xa4, 0x6c, 0xff),
    Rgba::new(0x8e, 0x4e, 0xc6, 0xff),
    Rgba::new(0xf7, 0x6b, 0x15, 0xff),
    Rgba::new(0x12, 0xa5, 0x94, 0xff),
    Rgba::new(0xe9, 0x3d, 0x82, 0xff),
];

/// The gray of a shape on a full-color layer that says nothing about its fill.
pub const PLAIN: Rgba = Rgba::new(0x80, 0x80, 0x80, 0xff);

/// What row `row` of a palette begins with.
pub fn first(row: usize) -> Rgba {
    FIRST.get(row % FIRST.len()).copied().unwrap_or(Rgba::BLACK)
}

/// A color that can be told from `c`, for the other end of a new gradient: halfway to white from a dark one, halfway to
/// black from a light one, as opaque as `c`. One that does not show gets an opaque one.
pub fn beside(c: Rgba) -> Rgba {
    let light = 299 * u32::from(c.r) + 587 * u32::from(c.g) + 114 * u32::from(c.b);
    let end = if light < 128_000 { 0xff } else { 0 };
    let half = |v: u8| u8::midpoint(v, end);
    Rgba::new(half(c.r), half(c.g), half(c.b), if c.a == 0 { 0xff } else { c.a })
}

pub fn shade(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
}

/// The text color as color drawings take it, for letters written in `ink`.
pub fn text(ink: Color32) -> [f32; 4] {
    ink.to_srgba_unmultiplied().map(|v| f32::from(v) / 255.0)
}

/// The tint that leaves a drawing `part` of its opacity, from 0 to 1.
pub fn faint(part: f32) -> Color32 {
    Color32::WHITE.gamma_multiply(part.clamp(0.0, 1.0))
}

pub fn picked(c: Rgba) -> PickedColor {
    let part = |v: u8| f32::from(v) / 255.0;
    PickedColor::rgb(Srgba::new(part(c.r), part(c.g), part(c.b), part(c.a)))
}

/// A component from 0 to 1 as a byte; one that is no number is 0.
fn byte(v: f64) -> u8 {
    if v.is_finite() { (v.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 }
}

pub fn of_srgba(c: Srgba) -> Rgba {
    let [r, g, b, a] = [c.r, c.g, c.b, c.a].map(|v| byte(f64::from(v)));
    Rgba::new(r, g, b, a)
}

/// `color` of a shape: `row` gives the colors of the palette that shows, the text color among them.
pub fn of_shape(color: &Color, row: impl Fn(u16) -> Option<Rgba>) -> Option<Rgba> {
    match color {
        Color::Rgba([r, g, b, a]) => Some(Rgba::new(byte(*r), byte(*g), byte(*b), byte(*a))),
        Color::Palette { index, alpha } => {
            let c = row(*index)?;
            Some(Rgba { a: byte(f64::from(c.a) / 255.0 * alpha), ..c })
        }
    }
}
