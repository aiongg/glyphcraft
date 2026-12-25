//! The outline hash of a glyph, the value `check outlines` keeps per glyph so that a later run can
//! leave glyphs that did not change unexamined.
//!
//! Ported from AFDKO 5.0.1 (Apache License 2.0, Copyright 2015 Adobe): `buildGlyphHashValue` and
//! `_rd_val` in `ufotools.py` and `norm_float` in `otfautohint/glyphData.py`. The hash is built
//! from the advance width, the type and coordinates of every point of each contour with two or
//! more points, and for each component its base glyph's name, its six transform values and the
//! base glyph's own data; a text of 128 characters or more is replaced by its SHA-512 digest.

use sha2::{Digest, Sha512};

use glyphcraft_model::{Font, Glyph, Layer, NodeKind, Shape};

/// Deepest chain of components followed, as the reference allows.
const MAX_DEPTH: usize = 10;

/// Longest hash text built before the digest. A glyph whose components expand beyond it has no
/// hash and is examined every run.
const MAX_TEXT: usize = 1 << 22;

/// Longest hash text built for all glyphs of a font together. The glyphs past it have no hash.
pub(super) const MAX_FONT_TEXT: usize = 1 << 29;

/// The hash of `glyph` over its master layers, or `None` when a component cannot be followed (a
/// missing base glyph, a chain deeper than [`MAX_DEPTH`]) or the text is too long. `left` is what
/// remains of [`MAX_FONT_TEXT`].
pub(super) fn glyph_hash(font: &Font, glyph: &Glyph, left: &mut usize) -> Option<String> {
    let mut text = String::new();
    for layer in glyph.layers.iter().filter(|l| l.is_master_layer()) {
        let allowed = MAX_TEXT.min(*left);
        let mut budget = allowed;
        let done = layer_text(font, layer, layer.width, 0, &mut text, &mut budget);
        *left = left.saturating_sub(allowed.saturating_sub(budget));
        done?;
        text.push('|');
    }
    if text.len() >= 128 {
        let digest = Sha512::digest(text.as_bytes());
        return Some(digest.iter().map(|b| format!("{b:02x}")).collect());
    }
    Some(text)
}

/// Appends the data of `layer`, which the glyph's width `width` heads.
fn layer_text(font: &Font, layer: &Layer, width: f64, depth: usize, out: &mut String, budget: &mut usize) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    push(out, &format!("w{}", number(width)?), budget)?;
    for shape in &layer.shapes {
        match shape {
            Shape::Path(path) => {
                if path.nodes.len() < 2 {
                    continue;
                }
                for (i, node) in path.resolved().nodes.iter().enumerate() {
                    let kind = match node.kind {
                        NodeKind::OffCurve => "",
                        _ if i == 0 && !path.closed => "m",
                        NodeKind::Line => "l",
                        NodeKind::Curve => "c",
                        NodeKind::QCurve => "q",
                    };
                    push(out, &format!("{kind}{}{}", number(node.x)?, number(node.y)?), budget)?;
                }
            }
            Shape::Component(component) => {
                push(out, &format!("base:{}", component.glyph), budget)?;
                // The reference's order: xScale, xyScale, yxScale, yScale, xOffset, yOffset.
                for value in component.affine().as_coeffs() {
                    push(out, &number(value)?, budget)?;
                }
                let base = font.glyph(&component.glyph)?;
                let base_layer = base.layer(&layer.master).or_else(|| base.layers.iter().find(|l| l.is_master_layer()))?;
                layer_text(font, base_layer, width, depth.saturating_add(1), out, budget)?;
            }
            _ => {}
        }
    }
    Some(())
}

fn push(out: &mut String, piece: &str, budget: &mut usize) -> Option<()> {
    *budget = budget.checked_sub(piece.len())?;
    out.push_str(piece);
    Some(())
}

/// A coordinate as the reference writes it: rounded to four decimals, and as an integer when it
/// has none. `None` for a number that is not finite.
fn number(v: f64) -> Option<String> {
    if !v.is_finite() {
        return None;
    }
    let r = format!("{v:.4}").parse::<f64>().ok()?;
    Some(if r == 0.0 {
        "0".to_string()
    } else if r.fract() == 0.0 {
        format!("{r:.0}")
    } else {
        format!("{r}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyphcraft_model::{Component, Node, Path};

    fn square(x: f64) -> Shape {
        Shape::Path(Path::new(
            true,
            [(x, 0.0), (x + 10.0, 0.0), (x + 10.0, 10.0), (x, 10.0)].iter().map(|&(x, y)| Node::new(x, y, NodeKind::Line)).collect(),
        ))
    }

    /// A new font, which has a glyph `A`, with these shapes and this width in it.
    fn font_with(shapes: Vec<Shape>, width: f64) -> Font {
        let mut font = Font::new("T");
        {
            let mut glyph = font.glyph_mut("A").unwrap();
            let layer = glyph.layers.first_mut().unwrap();
            layer.shapes = shapes;
            layer.width = width;
        }
        font
    }

    #[test]
    fn numbers_are_written_as_the_reference_writes_them() {
        assert_eq!(number(100.0).as_deref(), Some("100"));
        assert_eq!(number(-0.00001).as_deref(), Some("0"));
        assert_eq!(number(12.34567).as_deref(), Some("12.3457"));
        assert_eq!(number(0.5).as_deref(), Some("0.5"));
        assert_eq!(number(f64::NAN), None);
    }

    #[test]
    fn the_text_lists_the_width_and_every_point() {
        let mut text = String::new();
        let font = font_with(vec![square(0.0)], 500.0);
        let Some(glyph) = font.glyph("A") else { panic!("no glyph") };
        let layer = glyph.layers.iter().find(|l| l.is_master_layer()).unwrap();
        let mut budget = MAX_TEXT;
        layer_text(&font, layer, 500.0, 0, &mut text, &mut budget).unwrap();
        assert_eq!(text, "w500l00l100l1010l010");
    }

    #[test]
    fn a_moved_point_or_a_changed_width_changes_the_hash() {
        let hash = |shapes, width| {
            let font = font_with(shapes, width);
            glyph_hash(&font, font.glyph("A").unwrap(), &mut { MAX_FONT_TEXT })
        };
        let base = hash(vec![square(0.0)], 500.0);
        assert!(base.is_some());
        assert_eq!(base, hash(vec![square(0.0)], 500.0));
        assert_ne!(base, hash(vec![square(1.0)], 500.0));
        assert_ne!(base, hash(vec![square(0.0)], 600.0));
        // A long text is replaced by its digest.
        let long = hash((0..10).map(|k| square(f64::from(k) * 100.0)).collect(), 500.0).unwrap();
        assert_eq!(long.len(), 128);
    }

    #[test]
    fn a_component_to_a_missing_glyph_has_no_hash() {
        let font = font_with(vec![Shape::Component(Component::new("nosuch", 0.0, 0.0))], 500.0);
        assert_eq!(glyph_hash(&font, font.glyph("A").unwrap(), &mut { MAX_FONT_TEXT }), None);
        // Nor does any glyph once the font's share is used up.
        let font = font_with(vec![square(0.0)], 500.0);
        assert_eq!(glyph_hash(&font, font.glyph("A").unwrap(), &mut 10), None);
    }
}
