//! Device tables computed on fonts built here, checked against skrifa's hinted advances and
//! outlines.

use glyphcraft_model::{Font, Path, Shape};
use read_fonts::FontRef;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen, Target};
use skrifa::{GlyphId, MetadataProvider};

use super::*;
use crate::{Compiled, Flavour, Options, compile, compile_ttf};

/// A font whose `I` program moves the advance-width point one pixel right at every size, so its
/// hinted width is never its scaled width.
fn wide_i() -> Font {
    font(true)
}

fn font(program: bool) -> Font {
    let mut f = Font::new("Device Sans");
    let mut g = f.glyph_mut("I").unwrap();
    g.layers[0].width = 300.0;
    g.layers[0].shapes.push(Shape::Path(Path::rect(100.0, 0.0, 200.0, 700.0)));
    // Points 0 to 3 are the rectangle; 4 and 5 the origin and advance phantom points.
    if program {
        glyphcraft_hinting::imported::set_imported_program(&mut g.layers[0], "SVTCA[1]\nPUSHB[ ] 5 64\nSHPIX[ ]".into());
    }
    drop(g);
    let mut o = f.glyph_mut("o").unwrap();
    o.layers[0].shapes.push(Shape::Path(Path::rect(50.0, -10.0, 550.0, 510.0)));
    drop(o);
    f
}

fn with_tables(sizes: Option<Vec<u8>>) -> Options {
    Options {
        remove_overlap: false,
        skip_features: true,
        device_tables: Some(DeviceTableOptions { hdmx_sizes: sizes, ..DeviceTableOptions::default() }),
        ..Options::default()
    }
}

fn table<'a>(out: &'a Compiled, tag: &[u8; 4]) -> Option<&'a [u8]> {
    FontRef::new(&out.bytes).unwrap().table_data(Tag::new(tag)).map(|d| d.as_bytes())
}

fn gid(out: &Compiled, name: &str) -> usize {
    out.glyph_order.iter().position(|n| n == name).unwrap()
}

fn mono(font: &FontRef, ppem: u8) -> HintingInstance {
    let options = HintingOptions { engine: Engine::Interpreter, target: Target::Mono };
    HintingInstance::new(&font.outline_glyphs(), Size::new(f32::from(ppem)), LocationRef::default(), options).unwrap()
}

#[derive(Default)]
struct Points(Vec<f32>);
impl OutlinePen for Points {
    fn move_to(&mut self, _: f32, y: f32) {
        self.0.push(y);
    }
    fn line_to(&mut self, _: f32, y: f32) {
        self.0.push(y);
    }
    fn quad_to(&mut self, _: f32, cy: f32, _: f32, y: f32) {
        self.0.extend([cy, y]);
    }
    fn curve_to(&mut self, _: f32, cy0: f32, _: f32, cy1: f32, _: f32, y: f32) {
        self.0.extend([cy0, cy1, y]);
    }
    fn close(&mut self) {}
}

/// The smallest size from which round(0.3 p) + 1 pixels counts as linear for a 300-unit glyph.
fn expected_i_ltsh() -> u8 {
    let linear = |p: u8| {
        let exact = 0.3 * f64::from(p);
        let hinted = exact.round() + 1.0;
        p >= TOLERANCE_PPEM && (hinted - exact).abs() <= exact * TOLERANCE_PERCENT / 100.0
    };
    (1..=MAX_PPEM).rev().find(|p| !linear(*p)).map_or(1, |p| p + 1)
}

#[test]
fn hdmx_widths_are_the_hinted_advances() {
    let out = compile_ttf(&wide_i(), &with_tables(Some(vec![20, 9, 12, 12]))).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let glyphs = out.glyph_order.len();
    let hdmx = table(&out, b"hdmx").expect("an hdmx table");
    let record = (2 + glyphs).div_ceil(4) * 4;
    assert_eq!(hdmx[..4], [0, 0, 0, 3], "version 0, three sizes (sorted, the repeat dropped)");
    assert_eq!(u32::from_be_bytes(hdmx[4..8].try_into().unwrap()) as usize, record);
    assert_eq!(hdmx.len(), 8 + 3 * record);
    for (i, ppem) in [9u8, 12, 20].into_iter().enumerate() {
        let at = 8 + i * record;
        assert_eq!(hdmx[at], ppem);
        let instance = mono(&font, ppem);
        let outlines = font.outline_glyphs();
        let mut max = 0;
        for g in 0..glyphs {
            let glyph = outlines.get(GlyphId::new(g as u32)).unwrap();
            let advance = glyph.draw(DrawSettings::hinted(&instance, false), &mut Points::default()).unwrap().advance_width.unwrap();
            assert_eq!(f32::from(hdmx[at + 2 + g]), advance.round(), "glyph {} at {ppem}", out.glyph_order[g]);
            max = max.max(hdmx[at + 2 + g]);
        }
        assert_eq!(hdmx[at + 1], max);
        let i_width = hdmx[at + 2 + gid(&out, "I")];
        assert_eq!(f64::from(i_width), (0.3 * f64::from(ppem)).round() + 1.0, "the program widens I by a pixel");
    }
}

#[test]
fn ltsh_and_the_default_hdmx_sizes_follow_the_glyphs_that_do_not_scale_linearly() {
    let out = compile_ttf(&wide_i(), &with_tables(None)).unwrap();
    let glyphs = out.glyph_order.len();
    let ltsh = table(&out, b"LTSH").expect("an LTSH table");
    assert_eq!(ltsh[..4], [0, 0, (glyphs >> 8) as u8, glyphs as u8]);
    let expected = expected_i_ltsh();
    assert!(expected > TOLERANCE_PPEM, "{expected}");
    for (g, name) in out.glyph_order.iter().enumerate() {
        assert_eq!(ltsh[4 + g], if name == "I" { expected } else { 1 }, "{name}");
    }
    // Only I is not linear, so the hdmx sizes are those below its LTSH value where it is not.
    let hdmx = table(&out, b"hdmx").expect("an hdmx table");
    let count = usize::from(u16::from_be_bytes([hdmx[2], hdmx[3]]));
    let record = (2 + glyphs).div_ceil(4) * 4;
    let sizes: Vec<u8> = (0..count).map(|i| hdmx[8 + i * record]).collect();
    assert_eq!(sizes.first(), Some(&1));
    assert_eq!(sizes.last(), Some(&(expected - 1)));
    assert!(sizes.windows(2).all(|w| w[0] < w[1]));
    let head = FontRef::new(&out.bytes).unwrap().head().unwrap();
    assert_ne!(head.flags().bits() & (1 << 4), 0, "instructions may alter advance width");
}

#[test]
fn vdmx_holds_the_rounded_out_extremes_of_the_hinted_outlines() {
    let out = compile_ttf(&wide_i(), &with_tables(Some(vec![12]))).unwrap();
    let font = FontRef::new(&out.bytes).unwrap();
    let vdmx = table(&out, b"VDMX").expect("a VDMX table");
    let entries = usize::from(MAX_PPEM - VDMX_FIRST_PPEM) + 1;
    assert_eq!(vdmx[..12], [0, 1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 12], "version 1, one group, one ratio 0:0:0");
    assert_eq!(vdmx[12..16], [0, entries as u8, VDMX_FIRST_PPEM, MAX_PPEM]);
    assert_eq!(vdmx.len(), 16 + 6 * entries);
    let outlines = font.outline_glyphs();
    for ppem in [VDMX_FIRST_PPEM, 20, 37, MAX_PPEM] {
        let instance = mono(&font, ppem);
        let mut ys = Points::default();
        for g in 0..out.glyph_order.len() {
            outlines.get(GlyphId::new(g as u32)).unwrap().draw(DrawSettings::hinted(&instance, false), &mut ys).unwrap();
        }
        let hi = ys.0.iter().copied().fold(f32::MIN, f32::max).ceil() as i16;
        let lo = ys.0.iter().copied().fold(f32::MAX, f32::min).floor() as i16;
        let at = 16 + 6 * usize::from(ppem - VDMX_FIRST_PPEM);
        let field = |i: usize| i16::from_be_bytes([vdmx[at + i], vdmx[at + i + 1]]);
        assert_eq!((field(0), field(2), field(4)), (i16::from(ppem), hi, lo), "at {ppem}");
    }
    assert_eq!(&vdmx[16 + 6 * 12..16 + 6 * 12 + 4], &[0, 20, 0, 14], "20 PPM: I and .notdef reach 14 pixels");
}

#[test]
fn fonts_without_instructions_and_cff_fonts_get_no_device_tables() {
    let out = compile_ttf(&font(false), &with_tables(None)).unwrap();
    for tag in [b"hdmx", b"LTSH", b"VDMX"] {
        assert!(table(&out, tag).is_none());
    }
    assert!(out.warnings.iter().any(|w| w.contains("no TrueType instructions")), "{:?}", out.warnings);

    let out = compile(&wide_i(), &wide_i().default_target().unwrap(), Flavour::Cff, &with_tables(None)).unwrap();
    for tag in [b"hdmx", b"LTSH", b"VDMX"] {
        assert!(table(&out, tag).is_none());
    }
    assert!(!out.warnings.iter().any(|w| w.contains("hdmx")), "{:?}", out.warnings);

    let out = compile_ttf(&wide_i(), &Options { remove_overlap: false, skip_features: true, ..Options::default() }).unwrap();
    assert!(table(&out, b"LTSH").is_none(), "off by default");
}

#[test]
fn linearity_allows_two_percent_from_50_ppem() {
    assert!(is_linear(600.0, 1000.0, 10, 6));
    assert!(!is_linear(600.0, 1000.0, 10, 7));
    assert!(!is_linear(600.0, 1000.0, 49, 30), "29.4 is 2% off but below 50 PPM");
    assert!(is_linear(600.0, 1000.0, 100, 61), "61 is within 2% of 60");
    assert!(!is_linear(600.0, 1000.0, 100, 62));
}

#[test]
fn curve_extremes_count_toward_the_bounds() {
    let mut pen = YBounds::default();
    pen.move_to(0.0, 0.0);
    pen.quad_to(5.0, 10.0, 10.0, 0.0);
    assert_eq!(pen.y(), Some((5.0, 0.0)), "a quadratic arc peaks halfway to its control point");
    let mut pen = YBounds::default();
    pen.move_to(0.0, 0.0);
    pen.curve_to(0.0, -4.0, 10.0, -4.0, 10.0, 0.0);
    assert_eq!(pen.y(), Some((0.0, -3.0)));
    // A peak on a whole pixel stays on it: rounding outwards must not add one.
    let mut pen = YBounds::default();
    pen.move_to(0.0, 0.0);
    pen.quad_to(5.0, 94.5, 10.0, 6.75);
    assert_eq!(pen.y(), Some((49.0, 0.0)));
}
