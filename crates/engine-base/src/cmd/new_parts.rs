//! What new glyphs come with: the parts a letter is built of and the font lacks ([`add_missing_parts`]), and the anchors and
//! the width of a combining mark ([`ready_marks`]). Add Glyphs, Generate, Add to Font, Import Outlines and Create Composite
//! take them from here. New Glyph adds a blank one.

use std::collections::{HashMap, HashSet};

use glyphcraft_components::ComponentsError;
use glyphcraft_components::compose::{components_for, composition_of, is_mark, twin_of};
use glyphcraft_components::default_anchors::{default_anchor_names, font_anchors};
use glyphcraft_components::first_places::moves_placed_parts;
use glyphcraft_components::own_names::OwnNames;
use glyphcraft_geom::segment::round_to_grid;
use glyphcraft_model::glyphdata::{GlyphData, SubCategory, validate};
use glyphcraft_model::{Font, MAX_GLYPHS, MAX_NAME_LEN, glyph_props, insert_by_sort_key};

use super::common::grid;
use super::glyph_set::fresh_glyph;
use super::widths::DEFAULT_LAYER_WIDTH;
use crate::Result;

/// How often the parts of new parts are looked for: a part may be built itself.
const MAX_ROUNDS: usize = 4;

/// Whether the glyph data knows `name`, or its name without the suffix, so that a glyph of it can be added.
fn known(data: &GlyphData, name: &str) -> bool {
    let (base, _) = data.split_suffix(name);
    name.len() <= MAX_NAME_LEN && validate(name, true).is_ok() && (data.record(name).is_some() || data.lookup(base, &[]).unicode.is_some())
}

/// Whether `name` is a letter with a mark on it. Ligatures and fractions are not: the figures and letters they are made of
/// are nothing one adds on the way. Nor are i and j, which are drawn themselves in a font without a dotless letter.
fn accented(font: &Font, data: &GlyphData, name: &str) -> bool {
    !matches!(data.split_suffix(name).0, "i" | "j")
        && composition_of(font, data, name).ok().flatten().is_some_and(|parts| parts.iter().skip(1).any(|part| is_mark(font, data, part)))
}

/// Adds the glyphs to `font` that the accented letters among `names` are built of and it lacks, such as the accent and the
/// dotless i of í: empty, with their code points and, for marks, their anchors. Nothing is added for a letter with a part
/// that nobody knows. Returns the parts added, in the order they are needed.
pub fn add_missing_parts(font: &mut Font, data: &GlyphData, names: &[String]) -> Result<Vec<String>> {
    let mut added: Vec<String> = Vec::new();
    let mut open: Vec<String> = names.to_vec();
    for _ in 0..MAX_ROUNDS {
        let mut new: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for name in &open {
            let Err(ComponentsError::MissingParts { missing, .. }) = components_for(font, data, name) else { continue };
            if missing.iter().all(|part| part != name && known(data, part)) && accented(font, data, name) {
                new.extend(missing.into_iter().filter(|part| seen.insert(part.clone())));
            }
        }
        if new.is_empty() || font.glyphs.len().saturating_add(new.len()) > MAX_GLYPHS {
            break;
        }
        let mut used: HashSet<u32> = font.glyphs.iter().flat_map(|g| g.unicodes.iter().copied()).collect();
        let mut glyphs = Vec::with_capacity(new.len());
        for name in &new {
            let code: Vec<u32> = data.lookup(name, &[]).unicode.map(|u| u.value).filter(|code| used.insert(*code)).into_iter().collect();
            glyphs.push(fresh_glyph(font, data, name, &code));
        }
        insert_by_sort_key(font, data, glyphs)?;
        added.extend(new.iter().cloned());
        open = new;
    }
    ready_marks(font, data, &added)?;
    Ok(added)
}

/// What comes of new glyphs before any is made ([`forecast`]).
pub struct Forecast {
    /// Those of them that are built from components.
    pub built: Vec<String>,
    /// The glyphs that are added because they are built of them.
    pub parts: Vec<String>,
}

/// What [`add_missing_parts`] adds for the glyphs `names`, which `font` lacks, and which of them are then built from
/// components.
pub fn forecast(font: &Font, data: &GlyphData, names: &[&str]) -> Forecast {
    font.glyphs.index_codes();
    let mut new: HashSet<String> = names.iter().map(|name| (*name).to_string()).collect();
    let parts_of = |name: &str| composition_of(font, data, name).ok().flatten();
    let mut parts: Vec<String> = Vec::new();
    let mut open: Vec<String> = names.iter().map(|name| (*name).to_string()).collect();
    for _ in 0..MAX_ROUNDS {
        let mut found: Vec<String> = Vec::new();
        for name in &open {
            let missing: Vec<String> =
                parts_of(name).into_iter().flatten().filter(|part| font.glyph(part).is_none() && !new.contains(part)).collect();
            if !missing.is_empty() && missing.iter().all(|part| part != name && known(data, part)) && accented(font, data, name) {
                found.extend(missing);
            }
        }
        found.retain(|part| new.insert(part.clone()));
        parts.extend(found.iter().cloned());
        if found.is_empty() || font.glyphs.len().saturating_add(new.len()) > MAX_GLYPHS {
            break;
        }
        open = found;
    }
    let there = |part: &String| font.glyph(part).is_some() || new.contains(part);
    let is_built = |name: &&&str| match parts_of(name) {
        Some(parts) => parts.iter().all(there),
        None => twin_of(font, data, name).is_some(),
    };
    Forecast { built: names.iter().filter(is_built).map(|name| (*name).to_string()).collect(), parts }
}

/// Whether `name` is a mark that is attached to a letter by an anchor, and takes no room beside it.
fn combines(font: &Font, data: &GlyphData, name: &str) -> bool {
    let sub_category = || font.glyph(name).and_then(|g| glyph_props(g, data, false).sub_category.value);
    is_mark(font, data, name)
        && sub_category().is_some_and(|s| s == SubCategory::Nonspacing.as_str())
        && default_anchor_names(font, data, name).iter().any(|anchor| anchor.starts_with('_'))
}

/// Whether the font says how wide a new layer on `master` is.
fn states_width(font: &Font, master: &str) -> bool {
    let of_master = font.masters.iter().find(|m| m.id == master).is_some_and(|m| m.params.all(DEFAULT_LAYER_WIDTH).next().is_some());
    of_master || font.info.params.all(DEFAULT_LAYER_WIDTH).next().is_some()
}

/// The masters in which most of the drawn combining marks of the font, those of `new` aside, have no width.
fn without_width(font: &Font, data: &GlyphData, new: &HashSet<&str>) -> HashSet<String> {
    // By master: how many marks have a width of 0, and how many there are.
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for glyph in font.glyphs.iter().filter(|g| !new.contains(g.name.as_str())) {
        let drawn = || glyph.layers.iter().filter(|l| l.is_master_layer() && !l.shapes.is_empty());
        if drawn().next().is_none() || !combines(font, data, &glyph.name) {
            continue;
        }
        for layer in drawn() {
            let (none, all) = counts.entry(layer.master.as_str()).or_default();
            *none += usize::from(layer.width == 0.0);
            *all += 1;
        }
    }
    counts.into_iter().filter(|(_, (none, all))| none * 2 > *all).map(|(master, _)| master.to_string()).collect()
}

/// Those of `names` that are combining marks and are not going to be built of other marks.
fn own_marks<'n>(font: &Font, data: &GlyphData, names: &'n [String]) -> Vec<&'n String> {
    names.iter().filter(|name| combines(font, data, name) && !matches!(components_for(font, data, name), Ok(Some(_)))).collect()
}

/// Readies the combining marks among `names`, glyphs just added to `font` or emptied: their width, then their anchors.
pub fn ready_marks(font: &mut Font, data: &GlyphData, names: &[String]) -> Result<()> {
    narrow_marks(font, data, names)?;
    anchor_marks(font, data, names)
}

/// Gives each combining mark of `names` the width 0 where it has no drawing and the other marks of the font have that width.
/// A font that states the width of new layers keeps it.
fn narrow_marks(font: &mut Font, data: &GlyphData, names: &[String]) -> Result<()> {
    let marks = own_marks(font, data, names);
    if marks.is_empty() {
        return Ok(());
    }
    let mut narrow = without_width(font, data, &names.iter().map(String::as_str).collect());
    narrow.retain(|master| !states_width(font, master));
    for name in marks.into_iter().filter(|_| !narrow.is_empty()) {
        let mut glyph = font.glyph_mut(name)?;
        for layer in glyph.layers.iter_mut().filter(|l| l.is_master_layer() && l.shapes.is_empty() && narrow.contains(&l.master)) {
            layer.width = 0.0;
        }
    }
    Ok(())
}

/// Gives each combining mark of `names` the default anchors it lacks on its master layers, by the names the font uses. None
/// gets any where they would move an accent that is placed in a letter already.
fn anchor_marks(font: &mut Font, data: &GlyphData, names: &[String]) -> Result<()> {
    let marks = own_marks(font, data, names);
    if marks.is_empty() {
        return Ok(());
    }
    let (own, step) = (OwnNames::of(font, data), grid(font));
    let mut next = font.clone();
    for name in &marks {
        let layers: Vec<String> =
            font.glyph(name).map(|g| g.layers.iter().filter(|l| l.is_master_layer()).map(|l| l.id.clone()).collect()).unwrap_or_default();
        for id in layers {
            // A glyph the defaults cannot be placed on stays without them.
            let Ok(anchors) = font_anchors(font, data, &own, name, &id) else { continue };
            let mut glyph = next.glyph_mut(name)?;
            if let Some(layer) = glyph.layers.iter_mut().find(|l| l.id == id) {
                layer.anchors.extend(anchors.into_iter().map(|mut anchor| {
                    (anchor.x, anchor.y) = (round_to_grid(anchor.x, step), round_to_grid(anchor.y, step));
                    anchor
                }));
            }
        }
    }
    let given: Vec<String> = marks.into_iter().cloned().collect();
    if !moves_placed_parts(font, data, &next, &given, "") {
        *font = next;
    }
    Ok(())
}
