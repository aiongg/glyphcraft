//! The `GDEF` classes of a UFO's `public.openTypeCategories` (`docs/spec/30-source-formats.md`
//! § Glyph classification): the rules that class a font read from another format, and the
//! effective stated class of a font read from a UFO.
//!
//! The rules are glyphsLib's `_build_public_opentype_categories` (`builder/features.py`,
//! glyphsLib 6.15.0, Apache-2.0, see `NOTICE`), on each glyph's effective category and
//! subcategory (stored, else the glyph database's) and on the anchors of its layer for the
//! master:
//!
//! | Class | When |
//! |---|---|
//! | `ligature` | subcategory `Ligature` and an attaching anchor |
//! | `mark` | category `Mark`, subcategory `Nonspacing` or `Spacing Combining` |
//! | `base` | any other glyph with an attaching anchor |
//!
//! An attaching anchor is one whose name does not start with `_`. glyphsLib classifies after
//! propagating anchors into composites; here a layer without anchors of its own counts the
//! attaching anchors of its components' glyphs, however deep they are nested. A glyph none of the
//! rules picks gets no entry.
//!
//! Reading a UFO stores a class from its map on the glyph only where it differs from the rules'
//! class, so a font written from another format and read back states no classes it did not
//! state before. The map stays in the master's kept `lib.plist`. A glyph's effective class
//! ([`stated`]) is its stored class, else the rules' class where a kept map says that class: what
//! a UFO written from the font states.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use crate::glyphdata::GlyphData;
use crate::plist::{Dict, Value};
use crate::{Family, Font, Glyph, Master, Shape};

/// The key of the UFO lib's class map.
pub const OPENTYPE_CATEGORIES: &str = "public.openTypeCategories";
/// The kept UFO file that holds the map, in a master's [`crate::Extra`].
pub(crate) const LIB: &str = "lib.plist";

/// The class of each glyph the rules pick, for the master `master`.
pub fn rule_classes(font: &Font, master: &str, data: &GlyphData) -> HashMap<String, &'static str> {
    let mut out = HashMap::new();
    let attaching = attaching(font, master);
    for g in font.glyphs.iter() {
        let stated = |v: &Option<String>| v.as_deref().filter(|v| !v.is_empty()).map(str::to_string);
        let (mut category, mut sub_category) = (stated(&g.info.category), stated(&g.info.sub_category));
        if category.is_none() || sub_category.is_none() {
            let info = data.lookup(&g.name, &g.unicodes);
            category = category.or_else(|| info.category.map(|c| c.value.as_str().to_string()));
            sub_category = sub_category.or_else(|| info.sub_category.map(|c| c.value.as_str().to_string()));
        }
        let attaching = attaching.contains(g.name.as_str());
        let class = match (category.as_deref(), sub_category.as_deref()) {
            (_, Some("Ligature")) if attaching => "ligature",
            (Some("Mark"), Some("Nonspacing" | "Spacing Combining")) => "mark",
            _ if attaching => "base",
            _ => continue,
        };
        out.insert(g.name.clone(), class);
    }
    out
}

/// The class map of a kept UFO lib, from a master's [`crate::Extra`].
pub fn kept_map(extra: &crate::Extra) -> Option<&Dict> {
    extra.get(Family::Ufo, LIB).and_then(Value::as_dict).and_then(|lib| lib.get(OPENTYPE_CATEGORIES)).and_then(Value::as_dict)
}

/// The master whose classes the glyphs hold: the source they were read from
/// ([`crate::ufo_kept::default_source`]), without a record of it the font's origin
/// ([`crate::axes::origin`]).
pub fn read_source(font: &Font) -> Option<Cow<'_, Master>> {
    crate::ufo_kept::default_source(font).or_else(|| crate::axes::origin(font).map(Cow::Borrowed))
}

/// The effective stated class of each glyph of a font read from a UFO, for the master `master`:
/// the glyph's stored class, else the rules' class (`rules`, from [`rule_classes`]) where the
/// master's kept map or the default master's says that class. The glyphs hold the classes of one
/// source ([`read_source`]), so a master whose map says something else, as the default source of
/// another part of the discrete axes can, gives its own classes to the glyphs whose class was not
/// changed since the file was read.
pub fn stated(font: &Font, master: &str, rules: &HashMap<String, &'static str>) -> HashMap<String, String> {
    let says = |map: &Dict, glyph: &Glyph| map.get(&glyph.name).and_then(Value::as_str).map(str::to_string);
    let own = font.master(master).ok().and_then(|m| kept_map(&m.extra));
    let source = read_source(font);
    let read = source.as_deref().and_then(|m| kept_map(&m.extra));
    let other = own.filter(|m| !m.is_empty() && read != Some(*m));
    let maps: Vec<&Dict> = [own, font.default_master().ok().and_then(|m| kept_map(&m.extra))].into_iter().flatten().collect();
    let mut out = HashMap::new();
    for g in font.glyphs.iter() {
        let stored = g.info.opentype_category.clone();
        let as_read = || stored.is_none() || read.and_then(|m| says(m, g)) == stored;
        let class = match other.filter(|_| as_read()) {
            Some(map) => says(map, g),
            None => stored.or_else(|| {
                let class = rules.get(&g.name).copied()?;
                maps.iter().any(|m| says(m, g).as_deref() == Some(class)).then(|| class.to_string())
            }),
        };
        if let Some(class) = class {
            out.insert(g.name.clone(), class);
        }
    }
    out
}

/// The glyphs whose layer for `master` has an attaching anchor, or, without anchors of its own, a component of one of these
/// glyphs. It goes from the anchors to the glyphs that use them, so neither the depth of the nesting, nor a cycle, nor
/// the order of the glyphs makes a difference.
fn attaching<'f>(font: &'f Font, master: &str) -> HashSet<&'f str> {
    let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut next: Vec<&str> = Vec::new();
    for g in font.glyphs.iter() {
        let Some(layer) = g.layer(master) else { continue };
        if layer.anchors.is_empty() {
            for shape in &layer.shapes {
                if let Shape::Component(c) = shape {
                    users.entry(c.glyph.as_str()).or_default().push(g.name.as_str());
                }
            }
        } else if layer.anchors.iter().any(|a| !a.name.starts_with('_')) {
            next.push(g.name.as_str());
        }
    }
    let mut out = HashSet::new();
    while let Some(name) = next.pop() {
        if out.insert(name) {
            next.extend(users.remove(name).unwrap_or_default());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Anchor, Component, Layer};

    const M: &str = "m01";

    /// The glyphs in the order given, each with its components; those without any have the anchor `top`.
    fn font(glyphs: &[(String, Vec<String>)]) -> Font {
        let mut f = Font::new("Test");
        for (name, parts) in glyphs {
            let mut layer = Layer::new(M, 500.0);
            layer.shapes = parts.iter().map(|p| Shape::Component(Component::new(p.as_str(), 0.0, 0.0))).collect();
            if parts.is_empty() {
                layer.anchors.push(Anchor::new("top", 0.0, 700.0));
            }
            let mut g = Glyph::new(name.as_str());
            g.layers.push(layer);
            f.glyphs.push(g);
        }
        f
    }

    #[test]
    fn an_anchor_is_found_through_any_nesting_and_in_any_order_of_the_glyphs() {
        let mut chain: Vec<(String, Vec<String>)> = (0..40).map(|i| (format!("g{i}"), vec![format!("g{}", i + 1)])).collect();
        chain.push(("g40".into(), Vec::new()));
        // Two glyphs that use each other, and one of them the glyph with the anchor.
        let part = |name: &str, parts: &[&str]| (name.to_string(), parts.iter().map(|p| p.to_string()).collect::<Vec<_>>());
        let cycle = vec![part("A", &["B", "C"]), part("B", &["A"]), part("C", &[])];
        for mut glyphs in [chain, cycle] {
            for _ in 0..2 {
                assert_eq!(attaching(&font(&glyphs), M).len(), glyphs.len(), "{glyphs:?}");
                glyphs.reverse();
            }
            glyphs.rotate_left(1);
            assert_eq!(attaching(&font(&glyphs), M).len(), glyphs.len(), "{glyphs:?}");
        }
    }

    #[test]
    fn anchors_of_its_own_decide_and_a_missing_part_has_none() {
        let mut f = font(&[("mark".into(), vec!["base".into()]), ("base".into(), Vec::new()), ("alone".into(), vec!["gone".into()])]);
        if let Ok(mut g) = f.glyph_mut("mark")
            && let Some(layer) = g.layers.first_mut()
        {
            layer.anchors.push(Anchor::new("_top", 0.0, 700.0));
        }
        assert_eq!(attaching(&f, M), HashSet::from(["base"]));
    }
}
