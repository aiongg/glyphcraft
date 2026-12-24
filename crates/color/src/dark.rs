//! A palette for dark backgrounds (M13.65), derived from a light one: every colour has at least the
//! contrast against dark paper that it had against white. A colour that has it stays as it is; a
//! darker one gets the least OKLab lightness that gives it, hue and alpha kept. So no colour gets
//! darker, and black becomes white. A colour the new lightness puts outside sRGB keeps its hue and
//! loses chroma until it fits, rather than having its channels clipped, which would shift the hue.
//!
//! Contrast is WCAG 2's ratio of relative luminances. It is taken of the opaque colour.
//!
//! Rows: `color.generateDarkPalette`.
//!
//! OKLab is Björn Ottosson's colour space ("A perceptual color space for image processing",
//! 2020); the matrices below are the published ones.

use crate::Rgba;

/// Steps of the chroma search for a colour outside sRGB; each halves the interval, so the
/// chroma lost is within 2⁻²⁰ of the least that fits.
const CHROMA_STEPS: usize = 20;
/// How far outside 0–1 a linear channel may fall and still count as inside sRGB (rounding).
const GAMUT_SLACK: f64 = 1e-6;

/// The dark paper colours are made for.
pub const DARK_PAPER: Rgba = Rgba::new(0x17, 0x19, 0x1b, 0xff);
const WHITE: Rgba = Rgba::new(0xff, 0xff, 0xff, 0xff);
/// Steps of the lightness search; each halves the interval.
const LIGHTNESS_STEPS: usize = 20;

/// The dark-background counterpart of every colour of `colours`, row for row.
pub fn dark_palette(colours: &[Rgba]) -> Vec<Rgba> {
    colours.iter().map(|c| dark_colour(*c)).collect()
}

/// `colour`, as much lighter as it takes to stand out from [`DARK_PAPER`] as it did from white; as
/// light as white where that is not enough.
pub fn dark_colour(colour: Rgba) -> Rgba {
    let wanted = contrast(colour, WHITE);
    if contrast(colour, DARK_PAPER) >= wanted {
        return colour;
    }
    let [l, a, b] = oklab(linear(colour));
    let at = |lightness: f64| of_oklab([lightness, a, b], colour.a);
    let (mut lo, mut hi) = (l, 1.0_f64);
    for _ in 0..LIGHTNESS_STEPS {
        let mid = (lo + hi) / 2.0;
        if contrast(at(mid), DARK_PAPER) >= wanted {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    at(hi)
}

/// How much `a` stands out from `b`, from 1 to 21.
pub fn contrast(a: Rgba, b: Rgba) -> f64 {
    let luminance = |c: Rgba| {
        let [r, g, b] = linear(c);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn linear(c: Rgba) -> [f64; 3] {
    [c.r, c.g, c.b].map(|v| to_linear(f64::from(v) / 255.0))
}

/// The colour at an OKLab place, with as much of its chroma as sRGB holds.
fn of_oklab([l, a, b]: [f64; 3], alpha: u8) -> Rgba {
    let linear = match in_gamut(linear_srgb([l, a, b])) {
        Some(rgb) => rgb,
        None => {
            // The grey of the same lightness always fits, so the search has a lower bound.
            let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
            for _ in 0..CHROMA_STEPS {
                let mid = (lo + hi) / 2.0;
                if in_gamut(linear_srgb([l, a * mid, b * mid])).is_some() {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            linear_srgb([l, a * lo, b * lo])
        }
    };
    let [r, g, b] = linear.map(|c| byte(from_linear(c.clamp(0.0, 1.0))));
    Rgba::new(r, g, b, alpha)
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(c: f64) -> f64 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// Linear sRGB to OKLab `[L, a, b]`.
fn oklab([r, g, b]: [f64; 3]) -> [f64; 3] {
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

/// OKLab `[L, a, b]` to linear sRGB, which may fall outside 0–1.
fn linear_srgb([l, a, b]: [f64; 3]) -> [f64; 3] {
    let l_ = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let m_ = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let s_ = (l - 0.089_484_177_5 * a - 1.291_485_548_0 * b).powi(3);
    [
        4.076_741_662_1 * l_ - 3.307_711_591_3 * m_ + 0.230_969_929_2 * s_,
        -1.268_438_004_6 * l_ + 2.609_757_401_1 * m_ - 0.341_319_396_5 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_614_7 * m_ + 1.707_614_701_0 * s_,
    ]
}

fn in_gamut(rgb: [f64; 3]) -> Option<[f64; 3]> {
    rgb.iter().all(|c| c.is_finite() && (-GAMUT_SLACK..=1.0 + GAMUT_SLACK).contains(c)).then_some(rgb)
}

/// A component from 0 to 1 as 0–255.
// Clamped to 0–255 and rounded, so the conversion is exact.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn byte(unit: f64) -> u8 {
    (unit * 255.0).round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hue(c: Rgba) -> f64 {
        let [_, a, b] = oklab(linear(c));
        b.atan2(a)
    }

    #[test]
    fn dark_colours_stand_out_as_they_did_on_white_and_none_gets_darker() {
        let rgb = |r, g, b| Rgba::new(r, g, b, 255);
        // The yellow of a smiley, white and a light grey stand out from dark paper by themselves.
        for c in [rgb(0xe5, 0xa5, 0x0a), rgb(255, 255, 255), Rgba::new(200, 200, 200, 90)] {
            assert_eq!(dark_colour(c), c);
        }
        assert_eq!(dark_colour(Rgba::new(0, 0, 0, 200)), Rgba::new(255, 255, 255, 200));
        // Dark and saturated ones, some of which lie outside sRGB at their new lightness.
        for c in [rgb(20, 30, 120), rgb(0, 0, 255), rgb(120, 0, 0), rgb(0, 90, 40), rgb(90, 90, 90), Rgba::new(70, 0, 110, 128)] {
            let d = dark_colour(c);
            assert_eq!(d.a, c.a);
            assert!(oklab(linear(d))[0] > oklab(linear(c))[0], "{c:?} → {d:?}");
            let most = contrast(WHITE, DARK_PAPER);
            assert!(contrast(d, DARK_PAPER) >= contrast(c, WHITE).min(most) - 0.05, "{c:?} → {d:?}");
            if c.r != c.g {
                assert!((hue(d) - hue(c)).abs() < 0.1, "{c:?} → {d:?}: hue {} against {}", hue(d), hue(c));
            }
        }
    }
}
