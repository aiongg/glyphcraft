//! Circled numbers and ready fractions, built from the figures of the font. Unicode decomposes them only for
//! compatibility, so the composition of letters ([`crate::compose`]) finds nothing for them.
//!
//! - A fraction is the figures of its numerator, `fraction` and the figures of its denominator, side by side. A
//!   numerator takes the `.numr` figures, else the superior ones, else `.sups`; a denominator `.dnom`, else the
//!   inferior ones, else `.sinf`, else `.subs`.
//! - A circled number is a circle with its figures in the middle: `_part.circle`, else the glyph of U+25EF or U+25CB; the figures `.numr`, else superior, else plain. The black circles are not built.
//!
//! All figures of one number come from the same set. A suffix of the name (`onehalf.sc`) is taken by each part that
//! has a glyph with it.

use glyphcraft_geom::{Rect, Shape as _};
use glyphcraft_glyphdata::GlyphData;
use glyphcraft_model::{Alignment, Component, Font, Glyph, Layer, Shape, Transform};

use crate::ComponentsError;
use crate::compose::{part_in, suffixed};

/// How much of the width and of the height of the circle the figures may take.
const ACROSS: f64 = 0.7;
const UPRIGHT: f64 = 0.6;

/// The circle a person draws for the purpose, and the circles of Unicode that serve without one.
const CIRCLE: &str = "_part.circle";
const CIRCLES: [u32; 2] = [0x25EF, 0x25CB];
const FRACTION_SLASH: u32 = 0x2044;

/// The superior and the inferior figures, 0 to 9.
const SUPERIOR: [u32; 10] = [0x2070, 0x00B9, 0x00B2, 0x00B3, 0x2074, 0x2075, 0x2076, 0x2077, 0x2078, 0x2079];
const INFERIOR: [u32; 10] = [0x2080, 0x2081, 0x2082, 0x2083, 0x2084, 0x2085, 0x2086, 0x2087, 0x2088, 0x2089];

/// What is built of figures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Built {
    /// A number from 0 to 50 in a circle.
    Circled(u32),
    /// Numerator and denominator; a denominator of 0 is none, as in U+215F, unless the numerator is 0 (U+2189 is 0/3).
    Fraction(u32, u32),
}

impl Built {
    /// What the code point `code` is, when it is built of figures.
    fn of(code: u32) -> Option<Built> {
        let fraction = |n, d| Some(Built::Fraction(n, d));
        match code {
            0x2460..=0x2473 => Some(Built::Circled(code - 0x2460 + 1)),
            0x24EA => Some(Built::Circled(0)),
            0x3251..=0x325F => Some(Built::Circled(code - 0x3251 + 21)),
            0x32B1..=0x32BF => Some(Built::Circled(code - 0x32B1 + 36)),
            0x00BC => fraction(1, 4),
            0x00BD => fraction(1, 2),
            0x00BE => fraction(3, 4),
            0x2150 => fraction(1, 7),
            0x2151 => fraction(1, 9),
            0x2152 => fraction(1, 10),
            0x2153 => fraction(1, 3),
            0x2154 => fraction(2, 3),
            0x2155 => fraction(1, 5),
            0x2156 => fraction(2, 5),
            0x2157 => fraction(3, 5),
            0x2158 => fraction(4, 5),
            0x2159 => fraction(1, 6),
            0x215A => fraction(5, 6),
            0x215B => fraction(1, 8),
            0x215C => fraction(3, 8),
            0x215D => fraction(5, 8),
            0x215E => fraction(7, 8),
            0x215F => fraction(1, 0),
            0x2189 => fraction(0, 3),
            _ => None,
        }
    }
}

/// What the glyph `name` stands for when it is built of figures, with the name and the suffix it was read as.
pub(crate) fn stands_for<'n>(font: &Font, data: &GlyphData, name: &'n str) -> Option<(Built, &'n str, Option<&'n str>)> {
    // `one.circled` is a name of its own, `onehalf.sc` a name with a suffix.
    let (base, suffix) = if data.contains_name(name) { (name, None) } else { data.split_suffix(name) };
    let own = if suffix.is_none() { font.glyph(name).map(|g| g.unicodes.clone()).unwrap_or_default() } else { Vec::new() };
    let code = data.lookup(base, &own).unicode?.value;
    Some((Built::of(code)?, base, suffix))
}

/// One way of naming the figures of a set, 0 to 9.
#[derive(Clone, Copy)]
enum Figures {
    Suffixed(&'static str),
    At(&'static [u32; 10]),
    Plain,
}

const NUMERATOR: [Figures; 3] = [Figures::Suffixed("numr"), Figures::At(&SUPERIOR), Figures::Suffixed("sups")];
const DENOMINATOR: [Figures; 4] = [Figures::Suffixed("dnom"), Figures::At(&INFERIOR), Figures::Suffixed("sinf"), Figures::Suffixed("subs")];
const IN_A_CIRCLE: [Figures; 3] = [Figures::Suffixed("numr"), Figures::At(&SUPERIOR), Figures::Plain];

impl Figures {
    fn name(self, data: &GlyphData, digit: u32) -> String {
        let figure = || data.nice_name(0x30 + digit);
        match self {
            Figures::Suffixed(suffix) => format!("{}.{suffix}", figure()),
            Figures::At(codes) => {
                let code = usize::try_from(digit).ok().and_then(|at| codes.get(at));
                code.map_or_else(figure, |code| data.nice_name(*code))
            }
            Figures::Plain => figure(),
        }
    }
}

fn digits(number: u32) -> Vec<u32> {
    if number < 10 { vec![number] } else { vec![number / 10, number % 10] }
}

/// The parts of `built` as glyphs of `font`, for the composite `name`. `lenient` gives the usual name of a part the font
/// lacks in place of refusing.
pub(crate) fn parts(
    font: &Font,
    data: &GlyphData,
    name: &str,
    suffix: Option<&str>,
    built: Built,
    lenient: bool,
) -> Result<Vec<String>, ComponentsError> {
    let find = |part: &str| {
        let with = suffix.and_then(|suffix| part_in(font, data, &suffixed(part, Some(suffix)), name));
        with.or_else(|| part_in(font, data, part, name))
    };
    let mut out = Vec::new();
    let mut missing = Vec::new();
    // The figures of `number` from the first set of `sets` that has them all; `usual` is what to report or assume.
    let mut number = |number: u32, sets: &[Figures], usual: Figures, out: &mut Vec<String>| {
        let digits = digits(number);
        let whole = sets.iter().find_map(|set| digits.iter().map(|d| find(&set.name(data, *d))).collect::<Option<Vec<String>>>());
        match whole {
            Some(found) => out.extend(found),
            None => {
                for d in digits {
                    let part = usual.name(data, d);
                    if find(&part).is_none() {
                        missing.push(part.clone());
                    }
                    out.push(find(&part).unwrap_or(part));
                }
            }
        }
    };
    let mut lacking = None;
    match built {
        Built::Circled(n) => {
            let circle = font.glyph(CIRCLE).map(|_| CIRCLE.to_string());
            match circle.or_else(|| CIRCLES.iter().find_map(|code| find(&data.nice_name(*code)))) {
                Some(circle) => out.push(circle),
                None => {
                    // The large circle is what gets reported: Add Glyphs knows it, `_part.circle` nobody does.
                    let usual = data.nice_name(0x25EF);
                    lacking = Some(usual.clone());
                    out.push(usual);
                }
            }
            number(n, &IN_A_CIRCLE, Figures::Plain, &mut out);
        }
        Built::Fraction(n, d) => {
            number(n, &NUMERATOR, Figures::Suffixed("numr"), &mut out);
            let slash = data.nice_name(FRACTION_SLASH);
            match find(&slash) {
                Some(found) => out.push(found),
                None => {
                    lacking = Some(slash.clone());
                    out.push(slash);
                }
            }
            if d > 0 {
                number(d, &DENOMINATOR, Figures::Suffixed("dnom"), &mut out);
            }
        }
    }
    missing.extend(lacking);
    missing.sort();
    missing.dedup();
    if !lenient && !missing.is_empty() {
        return Err(ComponentsError::MissingParts { glyph: name.to_string(), missing });
    }
    if out.iter().any(|part| part == name) {
        return Err(ComponentsError::Cycle(vec![name.to_string(), name.to_string()]));
    }
    Ok(out)
}

/// Whether `parts` are those of the circled number `name`, the circle first. Other parts a person chose for the name
/// stand side by side like any.
pub(crate) fn in_a_circle(font: &Font, data: &GlyphData, name: &str, parts: &[String]) -> bool {
    let is_circle =
        |part: &String| part == CIRCLE || CIRCLES.iter().any(|code| part_in(font, data, &data.nice_name(*code), name).as_ref() == Some(part));
    matches!(stands_for(font, data, name), Some((Built::Circled(_), ..))) && parts.len() >= 2 && parts.first().is_some_and(is_circle)
}

/// The box of the drawing of `name` in `master`; `None` without one.
fn drawn(font: &Font, name: &str, master: &str) -> Option<Rect> {
    let outline = font.outline(name, master).ok()?;
    if outline.elements().is_empty() {
        return None;
    }
    let ink = outline.bounding_box();
    [ink.x0, ink.y0, ink.x1, ink.y1].iter().all(|v| v.is_finite()).then_some(ink)
}

fn advance(font: &Font, name: &str, master: &str) -> f64 {
    let width = font.glyph(name).and_then(|g| g.layer(master)).map_or(0.0, |l| l.width);
    if width.is_finite() { width } else { 0.0 }
}

fn fixed(part: &str, transform: Transform) -> Shape {
    let mut component = Component::new(part, 0.0, 0.0);
    component.transform = transform;
    // The figures are placed by the circle, not by the letter before them.
    component.info.alignment = Alignment::Disabled;
    Shape::Component(component)
}

/// Puts `parts`, a circle and figures, on every master layer of `glyph`: the figures side by side in the middle of the
/// circle, made smaller where they would not fit, and the glyph as wide as the circle. The places are worked out once,
/// so a part without a drawing is refused: nothing would move the figures when it is drawn.
pub(crate) fn circle_around(font: &Font, mut glyph: Glyph, parts: &[String]) -> Result<Glyph, ComponentsError> {
    let Some((circle, figures)) = parts.split_first() else { return Ok(glyph) };
    let undrawn: Vec<&str> =
        parts.iter().filter(|part| font.masters.iter().any(|master| drawn(font, part, &master.id).is_none())).map(String::as_str).collect();
    if !undrawn.is_empty() {
        return Err(ComponentsError::BadRecipe(format!("`{}` is built once these are drawn in every master: {}", glyph.name, undrawn.join(", "))));
    }
    for master in font.masters.iter() {
        let width = advance(font, circle, &master.id);
        let (mut next, mut ink): (f64, Option<Rect>) = (0.0, None);
        let mut at = Vec::with_capacity(figures.len());
        for figure in figures {
            if let Some(own) = drawn(font, figure, &master.id) {
                let moved = Rect::new(own.x0 + next, own.y0, own.x1 + next, own.y1);
                ink = Some(ink.map_or(moved, |all| all.union(moved)));
            }
            at.push(next);
            next += advance(font, figure, &master.id);
        }
        // Drawings without an area leave the figures as they are, in the middle of the width.
        let (scale, dx, dy) = match (drawn(font, circle, &master.id), ink) {
            (Some(ring), Some(ink)) if ring.width() > 0.0 && ring.height() > 0.0 && ink.width() > 0.0 && ink.height() > 0.0 => {
                let scale = 1.0_f64.min(ACROSS * ring.width() / ink.width()).min(UPRIGHT * ring.height() / ink.height());
                (scale, ring.center().x - scale * ink.center().x, ring.center().y - scale * ink.center().y)
            }
            _ => (1.0, (width - next) / 2.0, 0.0),
        };
        let mut shapes = vec![fixed(circle, Transform::translate(0.0, 0.0))];
        for (figure, x) in figures.iter().zip(at) {
            let pos = ((dx + scale * x).round(), dy.round());
            shapes.push(fixed(figure, Transform::Decomposed { pos, scale: (scale, scale), angle: 0.0, slant: (0.0, 0.0) }));
        }
        match glyph.layer_mut(&master.id) {
            Some(layer) => {
                layer.shapes = shapes;
                layer.width = width;
            }
            None => {
                let mut layer = Layer::new(master.id.as_str(), width);
                layer.shapes = shapes;
                glyph.layers.push(layer);
            }
        }
    }
    Ok(glyph)
}
