//! The glyphs that lines of text are shaped with in a font of more glyphs than one compiled font holds: those its
//! feature code, its kerning and its anchors speak of. Any other glyph looks the same before and after shaping, so a
//! line shows it as it is.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Bound;

use glyphcraft_model::glyphdata::GlyphData;
use glyphcraft_model::{Features, Font, Glyph, MAX_COMPILED_GLYPHS};

use crate::glyph_refs::{Kind, tokenize};
use crate::left_out::production_name;

/// Why a glyph is among them, the most needed first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Need {
    /// The code names it.
    Code,
    /// It has no character, or is what such a glyph is a form of.
    Form,
    /// It is kerned or has anchors.
    Placed,
    /// The code may mean it by other than its name.
    Any,
}

/// The names of those glyphs of `font`, with `features` as its code; `None` when one compiled font holds all its glyphs.
pub fn shaped_with(font: &Font, data: Option<&GlyphData>, features: &Features) -> Option<HashSet<String>> {
    let glyphs = font.glyphs.as_arcs();
    // One is `.notdef`, which a compiled font always has.
    let room = MAX_COMPILED_GLYPHS - 1;
    if glyphs.iter().filter(|g| g.export && g.name != ".notdef").count() <= room {
        return None;
    }
    let mut needs: Vec<Option<Need>> = vec![None; glyphs.len()];
    let mut need = |at: Option<usize>, why: Need| {
        if let Some(slot) = at.and_then(|at| needs.get_mut(at)) {
            *slot = Some(slot.map_or(why, |known| known.min(why)));
        }
    };
    let position = |name: &str| font.glyphs.position(name);

    let Named { words, unclear } = named(features);
    let mut ranges = Vec::new();
    let mut unknown: HashSet<&str> = HashSet::new();
    for word in words {
        match position(word) {
            Some(at) => need(Some(at), Need::Code),
            None => match word.split_once('-').filter(|(from, to)| from.len() == to.len() && from < to) {
                Some(range) => ranges.push(range),
                None => _ = unknown.insert(word),
            },
        }
    }
    if !ranges.is_empty() {
        let sorted: BTreeMap<&str, usize> = glyphs.iter().enumerate().map(|(at, g)| (g.name.as_str(), at)).collect();
        for (from, to) in ranges {
            for (name, at) in sorted.range::<str, _>((Bound::Included(from), Bound::Included(to))) {
                if name.len() == from.len() {
                    need(Some(*at), Need::Code);
                }
            }
        }
    }
    if !unknown.is_empty() {
        for (at, glyph) in glyphs.iter().enumerate() {
            if production_name(font, data, glyph).is_some_and(|name| unknown.contains(name.as_str())) {
                need(Some(at), Need::Code);
            }
        }
    }

    let kerned = kerned(font);
    for (at, glyph) in glyphs.iter().enumerate() {
        if glyph.unicodes.is_empty() {
            need(Some(at), Need::Form);
            let base = glyph.name.split_once('.').map_or(glyph.name.as_str(), |(base, _)| base);
            need(position(base), Need::Form);
            for part in base.split('_') {
                need(position(part), Need::Form);
            }
        }
        if kerned.contains(glyph.name.as_str()) || !glyph.kern_groups.is_empty() || has_anchors(glyph) {
            need(Some(at), Need::Placed);
        }
        if unclear {
            need(Some(at), Need::Any);
        }
    }

    let mut by_need: Vec<(Need, usize)> = needs
        .iter()
        .enumerate()
        .filter(|(at, _)| glyphs.get(*at).is_some_and(|g| g.export && g.name != ".notdef"))
        .filter_map(|(at, need)| Some(((*need)?, at)))
        .collect();
    by_need.sort_unstable();
    by_need.truncate(room);
    Some(by_need.into_iter().filter_map(|(_, at)| glyphs.get(at)).map(|g| g.name.clone()).collect())
}

/// What the code names.
struct Named<'a> {
    words: HashSet<&'a str>,
    /// It also means glyphs by a token, a CID or in a file of its own.
    unclear: bool,
}

fn named(features: &Features) -> Named<'_> {
    let mut out = Named { words: HashSet::new(), unclear: false };
    let entries = features.prefixes.iter().chain(&features.classes).chain(&features.features);
    for entry in entries.filter(|entry| !entry.disabled) {
        for token in tokenize(&entry.code) {
            let text = entry.code.get(token.start..token.end).unwrap_or_default();
            match token.kind {
                Kind::Token => out.unclear = true,
                Kind::Word => {
                    let word = text.strip_prefix('\\').unwrap_or(text);
                    let cid = word.len() < text.len() && word.starts_with(|c: char| c.is_ascii_digit());
                    out.unclear |= cid || word == "include";
                    out.words.insert(word);
                }
                _ => {}
            }
        }
    }
    out
}

fn has_anchors(glyph: &Glyph) -> bool {
    glyph.layers.iter().any(|layer| !layer.anchors.is_empty())
}

/// The sides of every kerning pair, glyphs and groups as they are stored.
fn kerned(font: &Font) -> HashSet<&str> {
    let kerning = &font.kerning;
    let firsts = [&kerning.ltr, &kerning.rtl, &kerning.vertical].into_iter().flat_map(|table| &table.0).flat_map(|master| &master.firsts);
    firsts.flat_map(|first| std::iter::once(first.first.as_str()).chain(first.seconds.iter().map(|(second, _)| second.as_str()))).collect()
}

#[cfg(test)]
mod tests {
    use glyphcraft_model::Snippet;

    use super::*;

    /// A line shows the wrong letter when a glyph of the code is not among them.
    #[test]
    fn a_font_past_the_limit_is_shaped_with_what_its_code_names() {
        let mut font = Font::new("Han");
        let mut add = |name: String, code: Option<u32>| {
            let mut glyph = Glyph::new(name);
            glyph.unicodes.extend(code);
            font.glyphs.push(glyph);
        };
        for code in 0x20000..0x20000 + MAX_COMPILED_GLYPHS as u32 {
            add(format!("u{code:X}"), Some(code));
        }
        for name in ["u20007.vert", "first", "second"] {
            add(name.into(), None);
        }
        let mut code = Snippet { name: "liga".into(), code: "sub u2FFF0 [u20100-u20102] by first;".into(), ..Snippet::default() };
        let features = |code: &Snippet| Features { features: vec![code.clone()], ..Features::default() };
        let kept = shaped_with(&font, None, &features(&code)).unwrap();
        let mut kept: Vec<&str> = kept.iter().map(String::as_str).collect();
        kept.sort_unstable();
        assert_eq!(kept, ["first", "second", "u20007", "u20007.vert", "u20100", "u20101", "u20102", "u2FFF0"]);

        code.code = "sub $[name like \"u2*\"] by first;".into();
        let kept = shaped_with(&font, None, &features(&code)).unwrap();
        assert_eq!(kept.len(), MAX_COMPILED_GLYPHS - 1);
        assert!(kept.contains("first") && kept.contains("second"));

        font.glyphs.retain(|g| !g.name.starts_with("u2000"));
        assert_eq!(shaped_with(&font, None, &features(&code)), None, "one compiled font holds them all");
    }
}
